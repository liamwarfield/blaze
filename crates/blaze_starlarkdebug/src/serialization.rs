//! Port of `DebuggerSerialization` and `ThreadObjectMap`: Starlark values as the debugger's
//! `Value` protos, and the paused thread's table of values with children.

use blaze_actions::analysis::starlark::starlark_custom_command_line::java_to_string;
use blaze_collect::Order;
use blaze_protos::starlark_debugging::Value as ValueProto;
use blaze_starlark::depset::{self, Depset};
use blaze_starlark::structs::StructureMarker;
use starlark::values::dict::DictRef;
use starlark::values::list::ListRef;
use starlark::values::tuple::TupleRef;
use starlark::values::{Heap, Value};

/// An object the debugger shows: a Starlark value, or one of the Java objects Bazel's debugger
/// meets on the way (an entry of a `Dict`'s entry set, the lists and nested sets of
/// `Depset.getDebugAttributes`).
#[derive(Clone)]
pub enum DebugObject<'v> {
    Value(Value<'v>),
    /// A `Map.Entry` of `Dict.entrySet()` (`Collections.unmodifiableMap(contents).entrySet()`).
    MapEntry(Value<'v>, Value<'v>),
    /// A `java.util.List` that is no Starlark list (`ImmutableList`).
    JavaList(Vec<DebugObject<'v>>),
    /// A `NestedSet` made of a depset's nested array (`NestedSet.getNonLeaves`): the depset
    /// node owning the array, and the parent's order.
    NestedSet(Value<'v>, Order),
}

/// A map of value IDs to their values, for the values a paused thread has shown the client.
/// Lives as long as the pause.
// Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadObjectMap.java:32 ThreadObjectMap
#[derive(Default)]
pub struct ThreadObjectMap<'v> {
    objects: Vec<DebugObject<'v>>,
}

impl<'v> ThreadObjectMap<'v> {
    /// Registers a value and returns its ID (IDs start at 1).
    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadObjectMap.java:43 ThreadObjectMap.registerValue
    pub fn register_value(&mut self, value: DebugObject<'v>) -> i64 {
        self.objects.push(value);
        self.objects.len() as i64
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/server/ThreadObjectMap.java:51 ThreadObjectMap.getValue
    pub fn get_value(&self, identifier: i64) -> Option<DebugObject<'v>> {
        usize::try_from(identifier)
            .ok()
            .and_then(|i| i.checked_sub(1))
            .and_then(|i| self.objects.get(i).cloned())
    }
}

/// `Class.getSimpleName()` of the entries of `Dict.entrySet()`: Java
/// `java.util.Collections$UnmodifiableMap$UnmodifiableEntrySet$UnmodifiableEntry` (Dict.java:721,
/// `Collections.unmodifiableMap(contents).entrySet()`), which `Starlark.classType` names by it.
const MAP_ENTRY_SIMPLE_NAME: &str = "UnmodifiableEntry";

/// `Class.getSimpleName()` of `com.google.devtools.build.lib.collect.nestedset.NestedSet` (no
/// `@StarlarkBuiltin`, not a `List` or `Map`).
const NESTED_SET_SIMPLE_NAME: &str = "NestedSet";

// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:562 NestedSet.MAX_ELEMENTS_TO_STRING
const MAX_ELEMENTS_TO_STRING: usize = 1_000_000;

// Java: com/google/devtools/build/lib/starlarkdebug/server/DebuggerSerialization.java:36 DebuggerSerialization.getValueProto
pub fn get_value_proto<'v>(
    object_map: &mut ThreadObjectMap<'v>,
    label: &str,
    value: DebugObject<'v>,
) -> ValueProto {
    // TODO(bazel-team): prune cycles, and provide a way to limit breadth/depth of children
    // reported.
    let has_children = has_children(&value);
    ValueProto {
        label: label.to_owned(),
        // TODO(bazel-team): omit type details for non-Starlark values
        r#type: type_of(&value),
        description: get_description(&value),
        has_children,
        id: if has_children {
            object_map.register_value(value)
        } else {
            0
        },
    }
}

/// `Starlark.type(value)`.
// Java: net/starlark/java/eval/Starlark.java:337 Starlark.classType
fn type_of(value: &DebugObject) -> String {
    match value {
        DebugObject::Value(v) => v.get_type().to_owned(),
        DebugObject::MapEntry(..) => MAP_ENTRY_SIMPLE_NAME.to_owned(),
        // Any class of java.util.List that isn't a Sequence.
        DebugObject::JavaList(_) => "List".to_owned(),
        DebugObject::NestedSet(..) => NESTED_SET_SIMPLE_NAME.to_owned(),
    }
}

// Java: com/google/devtools/build/lib/starlarkdebug/server/DebuggerSerialization.java:49 DebuggerSerialization.getDescription
fn get_description(value: &DebugObject) -> String {
    match value {
        DebugObject::Value(v) => match v.unpack_str() {
            Some(s) => s.to_owned(),
            None => v.to_repr(),
        },
        _ => repr(value),
    }
}

/// `Starlark.repr` (Java `Printer.repr`) of an object.
// Java: net/starlark/java/eval/Printer.java:165 Printer.repr
fn repr(value: &DebugObject) -> String {
    match value {
        DebugObject::Value(v) => v.to_repr(),
        DebugObject::MapEntry(k, v) => format!("{}: {}", k.to_repr(), v.to_repr()),
        DebugObject::JavaList(elements) => {
            let items: Vec<String> = elements.iter().map(repr).collect();
            format!("[{}]", items.join(", "))
        }
        // All other non-Starlark Java values: `toString()`.
        DebugObject::NestedSet(owner, order) => nested_set_to_string(*owner, *order),
    }
}

/// `NestedSet.toString()` of a set made of a nested array (never a singleton): its elements'
/// `toString()` as `ImmutableList.toString()` prints them.
// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:565 NestedSet.toString
fn nested_set_to_string(owner: Value, order: Order) -> String {
    let elems = match depset::nested_set_of_array_to_list(owner, order) {
        Ok(elems) => elems,
        // An unhashable element cannot be in a depset.
        Err(e) => unreachable!("NestedSet.toList of a depset's array: {e}"),
    };
    let join = |elems: &[Value]| -> String {
        let items: Vec<String> = elems.iter().map(|e| java_to_string(*e)).collect();
        format!("[{}]", items.join(", "))
    };
    if elems.len() <= MAX_ELEMENTS_TO_STRING {
        return join(&elems);
    }
    format!(
        "{} (truncated, full size {})",
        join(&elems[..MAX_ELEMENTS_TO_STRING]),
        elems.len()
    )
}

/// The elements of an `Iterable` value (list, tuple, set, range), or `None`.
fn iterable_elements<'v>(v: Value<'v>, heap: Heap<'v>) -> Option<Vec<Value<'v>>> {
    if let Some(l) = ListRef::from_value(v) {
        return Some(l.content().to_vec());
    }
    if let Some(t) = TupleRef::from_value(v) {
        return Some(t.content().to_vec());
    }
    if matches!(v.get_type(), "set" | "range") {
        return v.iterate(heap).ok().map(|it| it.collect());
    }
    None
}

/// Whether the value is a Java `Iterable` that is empty (`set` and `range` checked by length).
fn is_empty_iterable(v: Value) -> Option<bool> {
    if let Some(l) = ListRef::from_value(v) {
        return Some(l.is_empty());
    }
    if let Some(t) = TupleRef::from_value(v) {
        return Some(t.len() == 0);
    }
    if matches!(v.get_type(), "set" | "range") {
        return v.length().ok().map(|n| n == 0);
    }
    None
}

// Java: com/google/devtools/build/lib/starlarkdebug/server/DebuggerSerialization.java:56 DebuggerSerialization.hasChildren
fn has_children(value: &DebugObject) -> bool {
    let v = match value {
        DebugObject::MapEntry(..) => return true,
        DebugObject::JavaList(elements) => return !elements.is_empty(),
        // Not a Map, Iterable, array or StarlarkValue.
        DebugObject::NestedSet(..) => return false,
        DebugObject::Value(v) => *v,
    };
    if let Some(d) = DictRef::from_value(v) {
        return !d.is_empty();
    }
    if let Some(empty) = is_empty_iterable(v) {
        return !empty;
    }
    // A depset is a Debug.ValueWithDebugAttributes. String and Boolean are no StarlarkValues;
    // StarlarkInt has no children; every other value (None, float, functions, structs, ...) is
    // a StarlarkValue.
    !matches!(v.get_type(), "string" | "bool" | "int")
}

// Java: com/google/devtools/build/lib/starlarkdebug/server/DebuggerSerialization.java:84 DebuggerSerialization.getChildren
pub fn get_children<'v>(
    object_map: &mut ThreadObjectMap<'v>,
    value: DebugObject<'v>,
    heap: Heap<'v>,
) -> Vec<ValueProto> {
    let v = match value {
        // Java: com/google/devtools/build/lib/starlarkdebug/server/DebuggerSerialization.java:152 DebuggerSerialization.getChildren
        DebugObject::MapEntry(key, value) => {
            return vec![
                get_value_proto(object_map, "key", DebugObject::Value(key)),
                get_value_proto(object_map, "value", DebugObject::Value(value)),
            ];
        }
        DebugObject::JavaList(elements) => return get_iterable_children(object_map, elements),
        DebugObject::NestedSet(..) => return Vec::new(),
        DebugObject::Value(v) => v,
    };
    // getChildren(objectMap, map.entrySet()): an Iterable of entries. The entry set of a
    // key-tracking dict (`ctx.var`) records every key.
    starlark::values::dict::dict_record_all_keys_accessed(v);
    if let Some(d) = DictRef::from_value(v) {
        let entries: Vec<DebugObject<'v>> = d
            .iter()
            .map(|(k, val)| DebugObject::MapEntry(k, val))
            .collect();
        drop(d);
        return get_iterable_children(object_map, entries);
    }
    if let Some(elements) = iterable_elements(v, heap) {
        return get_iterable_children(
            object_map,
            elements.into_iter().map(DebugObject::Value).collect(),
        );
    }
    if matches!(v.get_type(), "string" | "bool" | "int") {
        return Vec::new();
    }
    if let Some(d) = Depset::from_value(v) {
        return get_debug_attributes(object_map, d, heap);
    }
    if v.request_value::<StructureMarker>().is_some() {
        return get_structure_children(object_map, v, heap);
    }
    get_starlark_value_children(object_map, v, heap)
}

// Java: com/google/devtools/build/lib/starlarkdebug/server/DebuggerSerialization.java:159 DebuggerSerialization.getChildren
fn get_iterable_children<'v>(
    object_map: &mut ThreadObjectMap<'v>,
    elements: Vec<DebugObject<'v>>,
) -> Vec<ValueProto> {
    elements
        .into_iter()
        .enumerate()
        .map(|(i, e)| get_value_proto(object_map, &format!("[{i}]"), e))
        .collect()
}

/// The attributes of `Depset.getDebugAttributes`: `order` (a Java string), `directs` and
/// `transitives` (Java lists).
// Java: com/google/devtools/build/lib/starlarkdebug/server/DebuggerSerialization.java:168 DebuggerSerialization.getDebugAttributes
fn get_debug_attributes<'v>(
    object_map: &mut ThreadObjectMap<'v>,
    depset: &Depset<'v>,
    heap: Heap<'v>,
) -> Vec<ValueProto> {
    let (order_name, directs, transitives) = depset.debug_attributes(heap);
    let order = depset.order();
    vec![
        get_value_proto(
            object_map,
            "order",
            DebugObject::Value(heap.alloc_str(order_name).to_value()),
        ),
        get_value_proto(
            object_map,
            "directs",
            DebugObject::JavaList(directs.into_iter().map(DebugObject::Value).collect()),
        ),
        get_value_proto(
            object_map,
            "transitives",
            DebugObject::JavaList(
                transitives
                    .into_iter()
                    .map(|t| DebugObject::NestedSet(t, order))
                    .collect(),
            ),
        ),
    ]
}

/// The fields of a `Structure` (`getFieldNames()`, sorted), with their values.
///
/// starlark-rust lists a value's methods among its attributes (`dir`); a method is no field of a
/// `Structure` (`to_json`, `to_proto`, the methods of a `NativeInfo`). An attribute is left out
/// when its value is a method bound to this value; a field that holds a function (`struct(f =
/// len)`) is a field.
// Java: com/google/devtools/build/lib/starlarkdebug/server/DebuggerSerialization.java:111 DebuggerSerialization.getChildren
fn get_structure_children<'v>(
    object_map: &mut ThreadObjectMap<'v>,
    v: Value<'v>,
    heap: Heap<'v>,
) -> Vec<ValueProto> {
    let mut names: Vec<String> = v.dir_attr();
    names.sort();
    let mut children = Vec::new();
    for key in names {
        // Errors are silently ignored.
        let Some(value) = v.get_attr(&key, heap).ok().flatten() else {
            continue;
        };
        if is_method_of(value, &key, v) {
            continue;
        }
        children.push(get_value_proto(object_map, &key, DebugObject::Value(value)));
    }
    children
}

/// Whether `value` is the method `name` bound to `of` (its repr is `<built-in method NAME of
/// TYPE value>`, starlark patch 0009).
fn is_method_of(value: Value, name: &str, of: Value) -> bool {
    value.get_type() == "builtin_function_or_method"
        && value.to_repr() == format!("<built-in method {name} of {} value>", of.get_type())
}

/// `Starlark.dir(value)` and `Starlark.getattr` of each name (methods included).
// Java: com/google/devtools/build/lib/starlarkdebug/server/DebuggerSerialization.java:127 DebuggerSerialization.getChildren
fn get_starlark_value_children<'v>(
    object_map: &mut ThreadObjectMap<'v>,
    v: Value<'v>,
    heap: Heap<'v>,
) -> Vec<ValueProto> {
    let mut names = v.dir_attr();
    names.sort();
    let mut children = Vec::new();
    for name in names {
        // getattr errors are ignored (Java catches EvalException).
        if let Some(value) = v.get_attr(&name, heap).ok().flatten() {
            children.push(get_value_proto(
                object_map,
                &name,
                DebugObject::Value(value),
            ));
        }
    }
    children
}
