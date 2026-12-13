//! Conversions between the three forms of a repo rule or tag attribute value.
//!
//! - Starlark values (`Value`), as passed to and returned from Starlark;
//! - converted attribute values ([`AttrValue`], Java's "native" attribute value objects after
//!   `Type.convert`);
//! - [`AttributeValue`], the plain-data form `RepoSpec` / `AttributeValues` store (Java stores
//!   the Starlark objects `Attribute.valueToStarlark` returns).

use blaze_bzlmod_model::AttributeValue;
use blaze_packages::types::AttrValue;
use blaze_packages::types::conversion_exception::ForeignValue;
use blaze_starlark::label::LabelValue;
use starlark::values::Heap;
use starlark::values::Value;
use starlark::values::ValueLike;
use starlark::values::dict::AllocDict;
use starlark::values::dict::DictRef;
use starlark::values::list::AllocList;
use starlark::values::list::ListRef;
use starlark::values::tuple::TupleRef;

/// `AttributeValue::Other`'s type name for a Starlark `configuration_field` default
/// (`StarlarkLateBoundDefault`, which `Attribute.valueToStarlark` returns as it is).
pub const LATE_BOUND_DEFAULT_TYPE: &str = "LateBoundDefault";

/// The stored `StarlarkLateBoundDefault` of a repo rule or tag attribute whose default is a
/// `configuration_field` (oracle: `repr(ctx.attr._x)` is `<late-bound default>`, `type` is
/// `LateBoundDefault`). PORT: Java keeps the object itself; Blaze keeps what Starlark can see of
/// it (it has no fields or methods).
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkLateBoundDefault.java:121 StarlarkLateBoundDefault.repr
#[derive(
    Debug, starlark::any::ProvidesStaticType, starlark::values::NoSerialize, allocative::Allocative,
)]
pub struct StoredLateBoundDefault;

starlark::starlark_simple_value!(StoredLateBoundDefault);

impl std::fmt::Display for StoredLateBoundDefault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<late-bound default>")
    }
}

#[starlark::values::starlark_value(type = "LateBoundDefault")]
impl<'v> starlark::values::StarlarkValue<'v> for StoredLateBoundDefault {}

/// The Starlark object for a stored attribute value (Java: the stored object itself).
///
/// PORT: Java's lists here are immutable `StarlarkList`s and dicts immutable `Dict`s; Blaze
/// allocates ordinary (mutable) ones on the evaluation heap.
pub fn attribute_value_to_starlark<'v>(value: &AttributeValue, heap: Heap<'v>) -> Value<'v> {
    match value {
        AttributeValue::None => Value::new_none(),
        AttributeValue::Bool(b) => Value::new_bool(*b),
        AttributeValue::Int(i) => heap.alloc(*i),
        AttributeValue::String(s) => heap.alloc_str(s).to_value(),
        AttributeValue::Label(l) => heap.alloc(LabelValue(l.clone())),
        AttributeValue::List(items) => heap.alloc(AllocList(
            items.iter().map(|i| attribute_value_to_starlark(i, heap)),
        )),
        // A tag's tuple (`AttributeValues.create(kwargs)` keeps it).
        AttributeValue::Tuple(items) => heap.alloc(starlark::values::tuple::AllocTuple(
            items.iter().map(|i| attribute_value_to_starlark(i, heap)),
        )),
        AttributeValue::Dict(entries) => heap.alloc(AllocDict(entries.iter().map(|(k, v)| {
            (
                attribute_value_to_starlark(k, heap),
                attribute_value_to_starlark(v, heap),
            )
        }))),
        // A tag's range or set (`AttributeValues.create(kwargs)` keeps the RangeList or
        // StarlarkSet).
        AttributeValue::Range { start, stop, step } => {
            heap.alloc(starlark::values::range::Range::new(
                *start,
                *stop,
                std::num::NonZeroI32::new(*step).expect("a range's step is not 0"),
            ))
        }
        AttributeValue::Set(items) => starlark::values::set::alloc_set(
            heap,
            items.iter().map(|i| attribute_value_to_starlark(i, heap)),
        )
        .expect("the elements of a set are hashable"),
        // An int beyond 64 bits is an int again (its repr is its decimal digits).
        AttributeValue::Other { repr, type_name } if type_name == "int" => heap.alloc(
            repr.parse::<num_bigint::BigInt>()
                .expect("the repr of a Starlark int is its decimal digits"),
        ),
        AttributeValue::Other { type_name, .. } if type_name == LATE_BOUND_DEFAULT_TYPE => {
            heap.alloc(StoredLateBoundDefault)
        }
        // Any other value keeps its repr and type name, all a type check shows of it.
        AttributeValue::Other { repr, type_name } => heap.alloc(ForeignValue {
            repr: repr.clone(),
            type_name: type_name.clone(),
        }),
    }
}

/// `Starlark.repr` of a stored attribute value (Java calls it on the stored Starlark object).
// Java: net/starlark/java/eval/Starlark.java:530 Starlark.repr
pub fn starlark_repr(value: &AttributeValue) -> String {
    starlark::environment::Module::with_temp_heap(|module| {
        attribute_value_to_starlark(value, module.heap()).to_repr()
    })
}

/// A Starlark value as stored data, deep-copying containers (Java
/// `ModuleExtensionEvalStarlarkThreadContext.deepCloneAttrValue`). Fails with Java's message
/// for values that cannot be attribute values.
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleExtensionEvalStarlarkThreadContext.java:158 ModuleExtensionEvalStarlarkThreadContext.deepCloneAttrValue
pub fn starlark_to_attribute_value(x: Value<'_>) -> Result<AttributeValue, String> {
    starlark_to_attribute_value_in(x, None)
}

/// [`starlark_to_attribute_value`] with the heap of the value's evaluator, which iterates a
/// `range` (a Java `Iterable`, cloned as a list of its ints).
pub fn starlark_to_attribute_value_with_heap<'v>(
    x: Value<'v>,
    heap: Heap<'v>,
) -> Result<AttributeValue, String> {
    starlark_to_attribute_value_in(x, Some(heap))
}

fn starlark_to_attribute_value_in<'v>(
    x: Value<'v>,
    heap: Option<Heap<'v>>,
) -> Result<AttributeValue, String> {
    if x.is_none() {
        return Ok(AttributeValue::None);
    }
    if let Some(b) = x.unpack_bool() {
        return Ok(AttributeValue::Bool(b));
    }
    if let Some(i) = x.unpack_i32() {
        return Ok(AttributeValue::Int(i as i64));
    }
    if let Some(s) = x.unpack_str() {
        return Ok(AttributeValue::String(s.to_owned()));
    }
    if let Some(l) = x.downcast_ref::<LabelValue>() {
        return Ok(AttributeValue::Label(l.0.clone()));
    }
    // Mutable Starlark values have to be cloned deeply.
    if let Some(dict) = DictRef::from_value(x) {
        let mut entries = Vec::with_capacity(dict.len());
        for (k, v) in dict.iter() {
            entries.push((
                starlark_to_attribute_value_in(k, heap)?,
                starlark_to_attribute_value_in(v, heap)?,
            ));
        }
        return Ok(AttributeValue::Dict(entries));
    }
    if let Some(list) = ListRef::from_value(x) {
        return Ok(AttributeValue::List(
            list.iter()
                .map(|v| starlark_to_attribute_value_in(v, heap))
                .collect::<Result<_, _>>()?,
        ));
    }
    // `x instanceof Iterable`: a tuple is cloned as a list (`StarlarkList.immutableCopyOf`).
    if let Some(tuple) = TupleRef::from_value(x) {
        return Ok(AttributeValue::List(
            tuple
                .iter()
                .map(|v| starlark_to_attribute_value_in(v, heap))
                .collect::<Result<_, _>>()?,
        ));
    }
    // `x instanceof Iterable`: a set and a range are cloned as lists too.
    if let Some(set) = starlark::values::set::SetRef::from_value(x) {
        return Ok(AttributeValue::List(
            set.iter()
                .map(|v| starlark_to_attribute_value_in(v, heap))
                .collect::<Result<_, _>>()?,
        ));
    }
    if x.get_type() == "range"
        && let Some(heap) = heap
    {
        let items = x.iterate(heap).map_err(|e| e.to_string())?;
        return Ok(AttributeValue::List(
            items
                .map(|v| starlark_to_attribute_value_in(v, Some(heap)))
                .collect::<Result<_, _>>()?,
        ));
    }
    if x.get_type() == "int" {
        // Java StarlarkInt is arbitrary-precision; values outside i32 are kept as i64 when they
        // fit (AttributeValue::Int), and wider ones as their repr (AttributeValue::Other).
        if let Ok(s) = x.to_str().parse::<i64>() {
            return Ok(AttributeValue::Int(s));
        }
        return Ok(AttributeValue::Other {
            repr: x.to_repr(),
            type_name: "int".to_owned(),
        });
    }
    Err(format!(
        "unexpected Starlark value: {} (of type {})",
        x.to_repr(),
        x.get_type()
    ))
}

/// The stored form of a converted attribute value: Java `Attribute.valueToStarlark(nativeValue)`.
// Java: com/google/devtools/build/lib/packages/Attribute.java:2442 Attribute.valueToStarlark
pub fn attr_value_to_attribute_value(value: Option<&AttrValue>) -> AttributeValue {
    let Some(value) = value else {
        // Starlark.fromJava(null) is None.
        return AttributeValue::None;
    };
    let s = |s: &String| AttributeValue::String(s.clone());
    let l = |l: &blaze_cmdline::Label| AttributeValue::Label(l.clone());
    match value {
        AttrValue::Int(i) => AttributeValue::Int(*i as i64),
        AttrValue::String(v) => s(v),
        AttrValue::Bool(b) => AttributeValue::Bool(*b),
        AttrValue::Label(v) => l(v),
        AttrValue::StringList(v) => AttributeValue::List(v.iter().map(s).collect()),
        // Until Starlark gains a set data type, shallow-convert Java sets to Starlark lists.
        AttrValue::StringSet(v) => AttributeValue::List(v.iter().map(s).collect()),
        AttrValue::IntList(v) => {
            AttributeValue::List(v.iter().map(|i| AttributeValue::Int(*i as i64)).collect())
        }
        AttrValue::LabelList(v) => AttributeValue::List(v.iter().map(l).collect()),
        AttrValue::StringDict(m) => {
            AttributeValue::Dict(m.iter().map(|(k, v)| (s(k), s(v))).collect())
        }
        AttrValue::StringListDict(m) => AttributeValue::Dict(
            m.iter()
                .map(|(k, v)| (s(k), AttributeValue::List(v.iter().map(s).collect())))
                .collect(),
        ),
        AttrValue::LabelDictUnary(m) => {
            AttributeValue::Dict(m.iter().map(|(k, v)| (s(k), l(v))).collect())
        }
        AttrValue::LabelKeyedStringDict(m) => {
            AttributeValue::Dict(m.iter().map(|(k, v)| (l(k), s(v))).collect())
        }
        AttrValue::LabelListDict(m) => AttributeValue::Dict(
            m.iter()
                .map(|(k, v)| (s(k), AttributeValue::List(v.iter().map(l).collect())))
                .collect(),
        ),
        // Convert TriState to integer (same as in query output and native.existing_rules())
        AttrValue::TriState(t) => AttributeValue::Int(t.to_int() as i64),
        AttrValue::WideInt(i) => AttributeValue::Other {
            repr: i.to_string(),
            type_name: "int".to_owned(),
        },
        // The default of a repo rule or tag attribute: a `configuration_field` default is a
        // StarlarkLateBoundDefault, a StarlarkValue, returned as it is (oracle: the repo rule
        // sees `<late-bound default>`).
        AttrValue::LateBound(late_bound)
            if late_bound
                .get_resolver_name()
                .is_some_and(|name| name.starts_with("configuration_field:")) =>
        {
            AttributeValue::Other {
                repr: "<late-bound default>".to_owned(),
                type_name: LATE_BOUND_DEFAULT_TYPE.to_owned(),
            }
        }
        // A function default is no StarlarkValue: Starlark.fromJava throws, and Bazel crashes
        // (oracle: "Unrecoverable error while evaluating node 'SINGLE_EXTENSION_EVAL:...'",
        // exit 37).
        // Java: net/starlark/java/eval/Starlark.java:220 Starlark.fromJava
        AttrValue::StarlarkComputedDefaultTemplate(_) => panic!(
            "net.starlark.java.eval.Starlark$InvalidStarlarkValueException: invalid Starlark \
             value: class com.google.devtools.build.lib.packages.Attribute$StarlarkComputedDefaultTemplate"
        ),
        // A materializer's default (MaterializingDefault) is no StarlarkValue either.
        // Java: net/starlark/java/eval/Starlark.java:220 Starlark.fromJava
        AttrValue::Materializer(_) => panic!(
            "net.starlark.java.eval.Starlark$InvalidStarlarkValueException: invalid Starlark \
             value: class com.google.devtools.build.lib.packages.MaterializingDefault"
        ),
        // A repo rule's or tag class's attributes are made by the attr module only: no license
        // type, no native computed or late-bound default, never an element of `values` as a
        // value; and select() is refused when the call's arguments are converted (oracle,
        // ~/.cache/blaze/work/server-5/reposelect-oracle.txt: "Error in repository_rule:
        // unexpected Starlark value: select(...) (of type select)").
        AttrValue::License(_)
        | AttrValue::SelectorList(_)
        | AttrValue::ComputedDefault(_)
        | AttrValue::LateBound(_)
        | AttrValue::StarlarkObject(_) => unreachable!(
            "attribute value {value:?} in a repo rule or tag: its attributes come from the attr \
             module"
        ),
    }
}
