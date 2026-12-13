//! Port of `DebuggerSerializationTest`.
//!
//! Java: src/test/java/com/google/devtools/build/lib/starlarkdebug/server/DebuggerSerializationTest.java
//!
//! Java builds its inputs from Java collections; their counterparts here are what Blaze's debugger
//! meets: a depset, a Starlark dict (Java `Map`), a Java list ([`DebugObject::JavaList`], as
//! `Depset.getDebugAttributes` gives them), a Starlark set (Java `ImmutableSet`), and Starlark
//! values defined by the test.

use allocative::Allocative;
use blaze_collect::Order;
use blaze_protos::starlark_debugging::Value as ValueProto;
use blaze_starlark::depset::Depset;
use blaze_starlarkdebug::serialization::{
    DebugObject, ThreadObjectMap, get_children, get_value_proto,
};
use starlark::any::ProvidesStaticType;
use starlark::environment::{Methods, MethodsBuilder, MethodsStatic, Module};
use starlark::eval::Evaluator;
use starlark::starlark_module;
use starlark::values::dict::AllocDict;
use starlark::values::{Heap, NoSerialize, StarlarkValue, Value, starlark_value};

/// `dummyObjectMap` and the heap of the values under test.
struct Fixture<'v> {
    object_map: ThreadObjectMap<'v>,
    heap: Heap<'v>,
}

impl<'v> Fixture<'v> {
    fn new(heap: Heap<'v>) -> Fixture<'v> {
        Fixture {
            object_map: ThreadObjectMap::default(),
            heap,
        }
    }

    /// Returns the `Value` proto message corresponding to the given object and label. Subsequent
    /// calls may return values with different IDs.
    // Java: DebuggerSerializationTest.java:51 DebuggerSerializationTest.getValueProto
    fn get_value_proto(&mut self, label: &str, value: DebugObject<'v>) -> ValueProto {
        get_value_proto(&mut self.object_map, label, value)
    }

    fn value_proto(&mut self, label: &str, value: Value<'v>) -> ValueProto {
        self.get_value_proto(label, DebugObject::Value(value))
    }

    // Java: DebuggerSerializationTest.java:55 DebuggerSerializationTest.getChildren
    fn get_children(&mut self, value: &ValueProto) -> Vec<ValueProto> {
        match self.object_map.get_value(value.id) {
            Some(object) => get_children(&mut self.object_map, object, self.heap),
            None => Vec::new(),
        }
    }

    /// Type, description, and ID are implementation dependent.
    // Java: DebuggerSerializationTest.java:250 DebuggerSerializationTest.assertEqualIgnoringTypeDescriptionAndId
    fn assert_equal_ignoring_type_description_and_id(
        &mut self,
        value1: &ValueProto,
        value2: &ValueProto,
    ) {
        assert_eq!(value1.label, value2.label);
        let children1 = self.get_children(value1);
        let children2 = self.get_children(value2);
        assert_eq!(children1.len(), children2.len());
        for (c1, c2) in children1.iter().zip(&children2) {
            self.assert_equal_ignoring_type_description_and_id(c1, c2);
        }
    }
}

fn str_list<'v>(heap: Heap<'v>, items: &[&str]) -> DebugObject<'v> {
    DebugObject::JavaList(
        items
            .iter()
            .map(|s| DebugObject::Value(heap.alloc_str(s).to_value()))
            .collect(),
    )
}

fn int_list<'v>(heap: Heap<'v>, items: &[i32]) -> DebugObject<'v> {
    DebugObject::JavaList(
        items
            .iter()
            .map(|i| DebugObject::Value(heap.alloc(*i)))
            .collect(),
    )
}

// Java: DebuggerSerializationTest.java:243 DebuggerSerializationTest.assertTypeAndDescription
fn assert_type_and_description(value: Value, proto: &ValueProto) {
    assert_eq!(proto.r#type, value.get_type());
    assert_eq!(proto.description, value.to_repr());
}

fn clear_id(mut value: ValueProto) -> ValueProto {
    value.id = 0;
    value
}

fn depset<'v>(
    eval: &mut Evaluator<'v, '_, '_>,
    order: Order,
    direct: &[&str],
    transitive: &[Value<'v>],
) -> Value<'v> {
    let direct: Vec<Value> = direct
        .iter()
        .map(|s| eval.heap().alloc_str(s).to_value())
        .collect();
    Depset::from_direct_and_transitive(order, &direct, transitive, false, eval).unwrap()
}

#[test]
fn test_simple_nested_set() {
    Module::with_temp_heap(|module| {
        let mut eval = Evaluator::new(&module);
        let set = depset(&mut eval, Order::STABLE_ORDER, &["a", "b"], &[]);
        let mut f = Fixture::new(module.heap());
        let value = f.value_proto("name", set);

        assert_type_and_description(set, &value);
        assert!(value.has_children);
        assert_eq!(value.label, "name");

        let child_values = f.get_children(&value);
        assert_eq!(
            child_values[0],
            ValueProto {
                label: "order".to_owned(),
                r#type: "string".to_owned(),
                description: "default".to_owned(),
                has_children: false,
                id: 0,
            }
        );
        let directs = f.get_value_proto("directs", str_list(module.heap(), &["a", "b"]));
        f.assert_equal_ignoring_type_description_and_id(&child_values[1], &directs);
        let transitives = f.get_value_proto("transitives", DebugObject::JavaList(Vec::new()));
        f.assert_equal_ignoring_type_description_and_id(&child_values[2], &transitives);
    });
}

#[test]
fn test_nested_set_with_nested_children() {
    Module::with_temp_heap(|module| {
        let mut eval = Evaluator::new(&module);
        let inner_nested_set = depset(&mut eval, Order::STABLE_ORDER, &["inner1", "inner2"], &[]);
        let outer_set = depset(
            &mut eval,
            Order::LINK_ORDER,
            &["a", "b"],
            &[inner_nested_set],
        );
        let mut f = Fixture::new(module.heap());
        let value = f.value_proto("name", outer_set);
        let child_values = f.get_children(&value);

        assert_type_and_description(outer_set, &value);
        assert_eq!(child_values.len(), 3);
        assert_eq!(
            child_values[0],
            ValueProto {
                label: "order".to_owned(),
                r#type: "string".to_owned(),
                description: "topological".to_owned(),
                has_children: false,
                id: 0,
            }
        );
        let directs = f.get_value_proto("directs", str_list(module.heap(), &["a", "b"]));
        f.assert_equal_ignoring_type_description_and_id(&child_values[1], &directs);
        // ImmutableList.of(innerNestedSet): a NestedSet, which has no children.
        let transitives = f.get_value_proto(
            "transitives",
            DebugObject::JavaList(vec![DebugObject::NestedSet(
                inner_nested_set,
                Order::LINK_ORDER,
            )]),
        );
        f.assert_equal_ignoring_type_description_and_id(&child_values[2], &transitives);
        // The NestedSet itself: its simple class name and its `toString()`; Java's getNonLeaves
        // gives the nested array the outer set's order, and `toList` reverses a LINK_ORDER
        // traversal (NestedSet.java:497).
        let nested = f.get_children(&child_values[2]);
        assert_eq!(
            nested,
            [ValueProto {
                label: "[0]".to_owned(),
                r#type: "NestedSet".to_owned(),
                description: "[inner2, inner1]".to_owned(),
                has_children: false,
                id: 0,
            }]
        );
    });
}

#[test]
fn test_simple_map() {
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let map = heap.alloc(AllocDict([("a", 1), ("b", 2)]));
        let mut f = Fixture::new(heap);
        let value = f.value_proto("name", map);
        let child_values = f.get_children(&value);

        assert_type_and_description(map, &value);
        assert_eq!(child_values.len(), 2);
        assert_eq!(child_values[0].label, "[0]");
        let expected = vec![
            f.value_proto("key", heap.alloc_str("a").to_value()),
            f.value_proto("value", heap.alloc(1)),
        ];
        assert_eq!(f.get_children(&child_values[0]), expected);
        assert_eq!(child_values[1].label, "[1]");
        let expected = vec![
            f.value_proto("key", heap.alloc_str("b").to_value()),
            f.value_proto("value", heap.alloc(2)),
        ];
        assert_eq!(f.get_children(&child_values[1]), expected);
        // Dict.entrySet() is Collections.unmodifiableMap(contents).entrySet() (oracle:
        // `[0]: UnmodifiableEntry = "a": 1`).
        assert_eq!(child_values[0].r#type, "UnmodifiableEntry");
        assert_eq!(child_values[0].description, "\"a\": 1");
    });
}

#[test]
fn test_nested_map() {
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let mut eval = Evaluator::new(&module);
        let globals = starlark::environment::Globals::extended_by(&[
            starlark::environment::LibraryExtension::SetType,
        ]);
        let set = eval
            .eval_module(
                starlark::syntax::AstModule::parse(
                    "t.bzl",
                    "set([\"a\", \"b\"])".to_owned(),
                    &starlark::syntax::Dialect::Extended,
                )
                .unwrap(),
                &globals,
            )
            .unwrap();
        let map = heap.alloc(AllocDict([("a", set)]));
        let mut f = Fixture::new(heap);
        let value = f.value_proto("name", map);
        let child_values = f.get_children(&value);

        assert_type_and_description(map, &value);
        assert_eq!(child_values.len(), 1);
        assert_eq!(child_values[0].label, "[0]");
        let children: Vec<ValueProto> = f
            .get_children(&child_values[0])
            .into_iter()
            .map(clear_id)
            .collect();
        let expected = vec![
            f.value_proto("key", heap.alloc_str("a").to_value()),
            clear_id(f.value_proto("value", set)),
        ];
        assert_eq!(children, expected);
    });
}

#[test]
fn test_simple_iterable() {
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let mut f = Fixture::new(heap);
        let value = f.get_value_proto("name", int_list(heap, &[1, 2]));
        let child_values = f.get_children(&value);

        // Starlark.type of an ImmutableList, and its repr.
        assert_eq!(value.r#type, "List");
        assert_eq!(value.description, "[1, 2]");
        assert_eq!(child_values.len(), 2);
        assert_eq!(child_values[0], f.value_proto("[0]", heap.alloc(1)));
        assert_eq!(child_values[1], f.value_proto("[1]", heap.alloc(2)));
    });
}

#[test]
fn test_nested_iterable() {
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let mut f = Fixture::new(heap);
        let value = f.get_value_proto("name", DebugObject::JavaList(vec![int_list(heap, &[1, 2])]));
        let child_values = f.get_children(&value);

        assert_eq!(value.r#type, "List");
        assert_eq!(value.description, "[[1, 2]]");
        assert_eq!(child_values.len(), 1);
        let expected = f.get_value_proto("[0]", int_list(heap, &[1, 2]));
        assert_eq!(clear_id(child_values[0].clone()), clear_id(expected));
    });
}

#[test]
#[ignore = "not applicable (root, 2026-12-04, serialization): no Java array reaches Blaze's debugger: no Starlark value is one (DebuggerSerialization.getArrayChildren has no counterpart)"]
fn test_simple_array() {}

#[test]
#[ignore = "not applicable (root, 2026-12-04, serialization): no Java array reaches Blaze's debugger: no Starlark value is one (DebuggerSerialization.getArrayChildren has no counterpart)"]
fn test_nested_array() {}

#[test]
fn test_unrecognized_object_or_starlark_primitive_has_no_children() {
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let mut f = Fixture::new(heap);
        assert!(!f.value_proto("name", heap.alloc(1)).has_children);
        assert!(
            !f.value_proto("name", heap.alloc_str("string").to_value())
                .has_children
        );
        // `new Object()`: the only Java objects that are no Starlark value Blaze's debugger meets
        // are its lists, map entries and nested sets; a nested set stands for it.
        let mut eval = Evaluator::new(&module);
        let set = depset(&mut eval, Order::STABLE_ORDER, &["a", "b"], &[]);
        assert!(
            !f.get_value_proto("name", DebugObject::NestedSet(set, Order::STABLE_ORDER))
                .has_children
        );
    });
}

/// `DummyType`: a value whose one struct field `bool` is True.
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
struct DummyType;

impl std::fmt::Display for DummyType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DummyType")
    }
}

#[starlark_value(type = "DummyType")]
impl<'v> StarlarkValue<'v> for DummyType {
    fn get_methods() -> Option<&'static Methods> {
        static RES: MethodsStatic = MethodsStatic::new("DummyType", dummy_type_methods);
        Some(RES.methods())
    }
}

#[starlark_module]
fn dummy_type_methods(builder: &mut MethodsBuilder) {
    /// Returns True
    #[starlark(attribute)]
    fn bool<'v>(this: Value<'v>) -> anyhow::Result<bool> {
        let _ = this;
        Ok(true)
    }
}

#[test]
fn test_starlark_value() {
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let dummy = heap.alloc_simple(DummyType);
        let mut f = Fixture::new(heap);
        let value = f.value_proto("name", dummy);
        assert_type_and_description(dummy, &value);
        assert_eq!(
            f.get_children(&value),
            [f.value_proto("bool", heap.alloc(true))]
        );
    });
}

/// `DummyTypeWithException`: `invalid` throws.
#[derive(Debug, ProvidesStaticType, NoSerialize, Allocative)]
struct DummyTypeWithException;

impl std::fmt::Display for DummyTypeWithException {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DummyTypeWithException")
    }
}

#[starlark_value(type = "DummyTypeWithException")]
impl<'v> StarlarkValue<'v> for DummyTypeWithException {
    fn get_methods() -> Option<&'static Methods> {
        static RES: MethodsStatic =
            MethodsStatic::new("DummyTypeWithException", dummy_type_with_exception_methods);
        Some(RES.methods())
    }
}

#[starlark_module]
fn dummy_type_with_exception_methods(builder: &mut MethodsBuilder) {
    /// Returns True
    #[starlark(attribute)]
    fn bool<'v>(this: Value<'v>) -> anyhow::Result<bool> {
        let _ = this;
        Ok(true)
    }

    /// Throws exception!
    #[starlark(attribute)]
    fn invalid<'v>(this: Value<'v>) -> anyhow::Result<bool> {
        let _ = this;
        Err(anyhow::anyhow!("IllegalArgumentException"))
    }
}

#[test]
fn test_skip_starlark_callable_throwing_exception() {
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let dummy = heap.alloc_simple(DummyTypeWithException);
        let mut f = Fixture::new(heap);
        let value = f.value_proto("name", dummy);
        assert_type_and_description(dummy, &value);
        assert_eq!(
            f.get_children(&value),
            [f.value_proto("bool", heap.alloc(true))]
        );
    });
}

/// Not a Java test: `NestedSet.toString()` of floats is `StarlarkFloat.toString`, Java's
/// `format(v, 'g')` (oracle, scenario "followup" of scripts/starlark-debug/e2e:
/// `transitives: List = [[0.1, 1e+100], [+inf, 2.0]]`).
#[test]
fn nested_set_of_floats() {
    Module::with_temp_heap(|module| {
        let heap = module.heap();
        let mut eval = Evaluator::new(&module);
        let mut floats = |items: &[f64]| -> Value {
            let direct: Vec<Value> = items
                .iter()
                .map(|f| {
                    eval.heap()
                        .alloc(starlark::values::float::StarlarkFloat(*f))
                })
                .collect();
            Depset::from_direct_and_transitive(Order::STABLE_ORDER, &direct, &[], false, &mut eval)
                .unwrap()
        };
        let a = floats(&[0.1, 1e100]);
        let b = floats(&[f64::INFINITY, 2.0]);
        let mut f = Fixture::new(heap);
        let transitives = f.get_value_proto(
            "transitives",
            DebugObject::JavaList(vec![
                DebugObject::NestedSet(a, Order::STABLE_ORDER),
                DebugObject::NestedSet(b, Order::STABLE_ORDER),
            ]),
        );
        assert_eq!(transitives.description, "[[0.1, 1e+100], [+inf, 2.0]]");
    });
}
