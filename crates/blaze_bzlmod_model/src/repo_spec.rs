//! Ports of `AttributeValues`, `AttributeValuesAdapter`, `RepoRuleId`, `RepoSpec`,
//! `ArchiveRepoSpecBuilder`, `GitRepoSpecBuilder` and `LocalPathRepoSpecs`.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::LazyLock;

use blaze_cmdline::Label;
use blaze_util::string_encoding::{internal_to_unicode, unicode_to_internal};
use indexmap::IndexMap;

use crate::gson::{JsonValue, JsonWriter};

/// A Starlark attribute value of a repo rule or tag, as plain data. Java stores these as
/// Starlark values (`Starlark.NONE`, `Boolean`, `StarlarkInt`, `String`, `Label`, `StarlarkList`
/// or `Tuple`, `Dict`); this enum holds exactly the kinds `AttributeValuesAdapter` supports.
// PORT: StarlarkInt is arbitrary-precision in Java; lockfile serialization only supports values
// that fit an `int` (`toInt`), so i64 covers every value that can reach the lockfile.
#[derive(Debug, Clone)]
pub enum AttributeValue {
    None,
    Bool(bool),
    Int(i64),
    String(String),
    Label(Label),
    List(Vec<AttributeValue>),
    /// A Starlark `Tuple` (Java keeps it as a tuple until the lockfile turns it into a list:
    /// `AttributeValuesAdapter.serializeObject` writes any `Iterable` as an array and
    /// `deserializeObject` reads an array as a `StarlarkList`).
    Tuple(Vec<AttributeValue>),
    Dict(Vec<(AttributeValue, AttributeValue)>),
    /// A Starlark `range` of a tag (Java `RangeList`, which `AttributeValues.create(kwargs)` keeps
    /// as it is). It is a Java `Iterable`: `AttributeValuesAdapter.serializeObject` writes its
    /// ints as an array and a list type check takes its elements (oracle:
    /// `ext.t(il = range(3))` gives `il=[0, 1, 2]`, ~/.cache/blaze/work/server-5/tagtypes-oracle.txt).
    // Java: net/starlark/java/eval/RangeList.java:54 RangeList
    Range {
        start: i32,
        stop: i32,
        step: i32,
    },
    /// A Starlark `set` of a tag (Java `StarlarkSet`, an `Iterable` kept as it is), its elements
    /// in order (oracle: `ext.t(il = set([1, 2]))` gives `il=[1, 2]`).
    // Java: net/starlark/java/eval/StarlarkSet.java:152 StarlarkSet
    Set(Vec<AttributeValue>),
    /// Any other Starlark value, which Java's `AttributeValues.create(kwargs)` keeps as it is
    /// until a tag's type check rejects it (`TypeCheckedTag.create`): a float, a function, an
    /// extension or repo rule proxy, an int beyond 64 bits, ... Held as its `Starlark.repr` and `Starlark.type`, the
    /// two things the type check's error message (and `Starlark.repr` of the tag) show of it.
    // PORT: Java compares such values with their own `equals` (by value for floats, ints and
    // ints, by identity for functions); Blaze compares the repr and type name.
    Other {
        repr: String,
        type_name: String,
    },
}

/// Starlark `Dict.equals` (`Map.equals`): entry order does not matter.
fn dict_eq<K: PartialEq, V: PartialEq>(a: &[(K, V)], b: &[(K, V)]) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(k, v)| b.iter().any(|(k2, v2)| k == k2 && v == v2))
}

/// An order-independent hash of dict entries (Java `Map.hashCode` is a sum of entry hashes).
fn dict_hash<K: Hash, V: Hash, H: Hasher>(entries: &[(K, V)], state: &mut H) {
    let mut sum: u64 = 0;
    for (k, v) in entries {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        k.hash(&mut h);
        v.hash(&mut h);
        sum = sum.wrapping_add(h.finish());
    }
    entries.len().hash(state);
    sum.hash(state);
}

/// The ints of `range(start, stop, step)` (`RangeList`'s size and `get`, in 64-bit arithmetic).
// Java: net/starlark/java/eval/RangeList.java:61 RangeList.<init>
// Java: net/starlark/java/eval/RangeList.java:115 RangeList.get
pub fn range_ints(start: i32, stop: i32, step: i32) -> impl Iterator<Item = i32> {
    let (low, high, abs_step) = if step > 0 {
        (start as i64, stop as i64, step as i64)
    } else {
        (stop as i64, start as i64, -(step as i64))
    };
    let size = if low >= high {
        0
    } else {
        (high - low - 1) / abs_step + 1
    };
    (0..size).map(move |i| (start as i64 + i * step as i64) as i32)
}

/// The Java class of a tag value that `AttributeValues.create(kwargs)` keeps as it is and
/// `AttributeValuesAdapter` cannot write, by its Starlark type name; `None` for any other type,
/// which no value of `AttributeValues` has (see `AttributeValuesAdapter::serialize_object`). The
/// classes are rows of [`blaze_util::java_class`] (oracle,
/// ~/.cache/blaze/work/server-5/tagtypes-oracle-primed.txt and tagtypes-oracle-keys.txt).
// PORT: no Java counterpart (Java asks the object for its class).
pub fn other_value_java_class(type_name: &str) -> Option<&'static str> {
    use blaze_util::java_class::{Variant, binary_name};
    let variant = match type_name {
        "float"
        | "builtin_function_or_method"
        | "module_extension_proxy"
        | "TagCallable"
        | "repo_rule_proxy" => Variant::Any,
        // An int beyond 64 bits (an int that fits 64 bits is an `AttributeValue::Int`).
        "int" => Variant::Big,
        _ => return None,
    };
    Some(binary_name(type_name, variant).expect("a row of blaze_util::java_class"))
}

/// The Java class of a dict key that is neither a string nor a label (`obj.getClass()`), from
/// [`blaze_util::java_class`].
fn dict_key_java_class(key: &AttributeValue) -> &'static str {
    use blaze_util::java_class::Variant;
    let java_class = |starlark_type: &str, variant: Variant| {
        blaze_util::java_class::binary_name(starlark_type, variant)
            .expect("a row of blaze_util::java_class")
    };
    match key {
        AttributeValue::None => java_class("NoneType", Variant::Any),
        AttributeValue::Bool(_) => java_class("bool", Variant::Any),
        // StarlarkInt.of(long): an Int32 when the value fits an int, else an Int64.
        // Java: net/starlark/java/eval/StarlarkInt.java:69 StarlarkInt.of
        AttributeValue::Int(i) if i32::try_from(*i).is_ok() => java_class("int", Variant::Int32),
        AttributeValue::Int(_) => java_class("int", Variant::Int64),
        // Java: net/starlark/java/eval/Tuple.java:58 Tuple.wrap (a SingletonTuple for one element)
        AttributeValue::Tuple(items) if items.len() == 1 => java_class("tuple", Variant::Len1),
        AttributeValue::Tuple(_) => java_class("tuple", Variant::LenOther),
        AttributeValue::Other { repr, type_name } => match other_value_java_class(type_name) {
            Some(class) => class,
            // No value of another type reaches AttributeValues. Its values come from three places:
            // RepoRule.instantiate (RepoRule.java:97-115: only explicitly given attributes, after
            // AttributeUtils.typeCheckAttrValues, so values of the attribute types), the raw kwargs
            // of a tag (ModuleFileGlobals.java:596) and the kwargs of archive_override and
            // git_override (:1107, :1152). The kwargs are values of MODULE.bazel's environment,
            // ModuleFileGlobals plus Starlark.UNIVERSE (StarlarkGlobalsImpl.java:129-133,
            // Starlark.java:112-119), in which DotBazelFileSyntaxChecker refuses `def` and
            // `lambda`; besides plain data, their types are the six `other_value_java_class` lists:
            // float, builtin_function_or_method, module_extension_proxy, TagCallable,
            // repo_rule_proxy and an int beyond 64 bits (blaze_bzlmod test
            // module_file_environment_types_test walks Blaze's environment).
            // Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:157 AttributeValuesAdapter.serializeObjToString
            None => unreachable!(
                "AttributeValuesAdapter.serializeObjToString (AttributeValuesAdapter.java:157): \
                 no value of type {type_name} ({repr}) reaches AttributeValues"
            ),
        },
        // Strings and labels are written; lists, dicts, sets and ranges are unhashable, so a
        // Starlark dict does not have them as keys (oracle: `{range(2): "a"}` fails in
        // MODULE.bazel with "unhashable type: 'range'").
        // Java: net/starlark/java/eval/Starlark.java:174 Starlark.checkHashable
        AttributeValue::String(_)
        | AttributeValue::Label(_)
        | AttributeValue::List(_)
        | AttributeValue::Dict(_)
        | AttributeValue::Range { .. }
        | AttributeValue::Set(_) => unreachable!("a dict key {key:?} of a tag value"),
    }
}

impl PartialEq for AttributeValue {
    fn eq(&self, other: &Self) -> bool {
        use AttributeValue::*;
        match (self, other) {
            (None, None) => true,
            (Bool(a), Bool(b)) => a == b,
            (Int(a), Int(b)) => a == b,
            (String(a), String(b)) => a == b,
            (Label(a), Label(b)) => a == b,
            (List(a), List(b)) => a == b,
            // Tuple.equals: only another Tuple (a list of the same items is not equal).
            (Tuple(a), Tuple(b)) => a == b,
            (Dict(a), Dict(b)) => dict_eq(a, b),
            // RangeList.equals: the same sequence.
            // Java: net/starlark/java/eval/RangeList.java:139 RangeList.equals
            (
                Range {
                    start: s1,
                    stop: e1,
                    step: p1,
                },
                Range {
                    start: s2,
                    stop: e2,
                    step: p2,
                },
            ) => range_ints(*s1, *e1, *p1).eq(range_ints(*s2, *e2, *p2)),
            // StarlarkSet.equals: Set.equals (the same elements in any order).
            // Java: net/starlark/java/eval/StarlarkSet.java:230 StarlarkSet.equals
            (Set(a), Set(b)) => a.len() == b.len() && a.iter().all(|x| b.contains(x)),
            (
                Other {
                    repr: a,
                    type_name: ta,
                },
                Other {
                    repr: b,
                    type_name: tb,
                },
            ) => a == b && ta == tb,
            _ => false,
        }
    }
}

impl Eq for AttributeValue {}

impl Hash for AttributeValue {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            AttributeValue::None => {}
            AttributeValue::Bool(b) => b.hash(state),
            AttributeValue::Int(i) => i.hash(state),
            AttributeValue::String(s) => s.hash(state),
            AttributeValue::Label(l) => l.hash(state),
            AttributeValue::List(l) => l.hash(state),
            AttributeValue::Tuple(t) => t.hash(state),
            AttributeValue::Dict(d) => dict_hash(d, state),
            AttributeValue::Range { start, stop, step } => {
                for i in range_ints(*start, *stop, *step) {
                    i.hash(state);
                }
            }
            // Order-independent, like Set.hashCode (a sum of the element hashes).
            AttributeValue::Set(items) => {
                let mut sum: u64 = 0;
                for x in items {
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    x.hash(&mut h);
                    sum = sum.wrapping_add(h.finish());
                }
                items.len().hash(state);
                sum.hash(state);
            }
            AttributeValue::Other { repr, type_name } => {
                repr.hash(state);
                type_name.hash(state);
            }
        }
    }
}

impl PartialEq for AttributeValues {
    // AutoValue equals of the wrapped Dict (Map.equals).
    fn eq(&self, other: &Self) -> bool {
        dict_eq(&self.attributes, &other.attributes)
    }
}

impl Eq for AttributeValues {}

impl Hash for AttributeValues {
    fn hash<H: Hasher>(&self, state: &mut H) {
        dict_hash(&self.attributes, state);
    }
}

impl AttributeValue {
    pub fn string(s: impl Into<String>) -> AttributeValue {
        AttributeValue::String(s.into())
    }

    pub fn string_list<S: Into<String>>(items: impl IntoIterator<Item = S>) -> AttributeValue {
        AttributeValue::List(
            items
                .into_iter()
                .map(|s| AttributeValue::String(s.into()))
                .collect(),
        )
    }

    pub fn string_dict<K: Into<String>, V: Into<String>>(
        items: impl IntoIterator<Item = (K, V)>,
    ) -> AttributeValue {
        AttributeValue::Dict(
            items
                .into_iter()
                .map(|(k, v)| {
                    (
                        AttributeValue::String(k.into()),
                        AttributeValue::String(v.into()),
                    )
                })
                .collect(),
        )
    }
}

/// Wrapper around a dictionary of attribute names and values. Port of `AttributeValues`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValues.java:30 AttributeValues
#[derive(Debug, Clone, Default)]
pub struct AttributeValues {
    attributes: Vec<(String, AttributeValue)>,
}

impl AttributeValues {
    /// Creates attribute values; a repeated name keeps its first position and its last value
    /// (Starlark `Dict.Builder`).
    // Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValues.java:34 AttributeValues.create
    pub fn create<K: Into<String>>(
        attribs: impl IntoIterator<Item = (K, AttributeValue)>,
    ) -> AttributeValues {
        let mut attributes: Vec<(String, AttributeValue)> = Vec::new();
        for (k, v) in attribs {
            let k = k.into();
            if let Some(slot) = attributes.iter_mut().find(|(n, _)| *n == k) {
                slot.1 = v;
            } else {
                attributes.push((k, v));
            }
        }
        AttributeValues { attributes }
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValues.java:36 AttributeValues.attributes
    pub fn attributes(&self) -> &[(String, AttributeValue)] {
        &self.attributes
    }

    pub fn get(&self, name: &str) -> Option<&AttributeValue> {
        self.attributes
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v)
    }
}

/// Port of `AttributeValuesAdapter`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:47 AttributeValuesAdapter
pub struct AttributeValuesAdapter;

// Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:142 AttributeValuesAdapter.STRING_ESCAPE_SEQUENCE
pub const STRING_ESCAPE_SEQUENCE: &str = "'";

impl AttributeValuesAdapter {
    // Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:52 AttributeValuesAdapter.write
    pub fn write(out: &mut JsonWriter, attribute_values: &AttributeValues) {
        out.begin_object();
        for (key, value) in attribute_values.attributes() {
            // The attribute name is written as is (Java does not convert it either).
            out.name(key);
            // gson.toJson(JsonElement, out) with a default Gson: nulls in objects are dropped.
            out.json_value_with_gson_defaults(&Self::serialize_object(value));
        }
        out.end_object();
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:62 AttributeValuesAdapter.read
    pub fn read(json: &JsonValue) -> Result<AttributeValues, String> {
        let JsonValue::Object(members) = json else {
            return Err(format!("Not a JSON Object: {}", json_to_string(json)));
        };
        Ok(AttributeValues::create(
            members
                .iter()
                // The attribute name is kept as is (Java does not convert it either).
                .map(|(k, v)| Ok((k.clone(), Self::deserialize_object(v)?)))
                .collect::<Result<Vec<_>, String>>()?,
        ))
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:77 AttributeValuesAdapter.serializeObject
    pub fn serialize_object(obj: &AttributeValue) -> JsonValue {
        match obj {
            AttributeValue::None => JsonValue::Null,
            AttributeValue::Bool(b) => JsonValue::Bool(*b),
            AttributeValue::Int(i) => {
                if *i < i32::MIN as i64 || *i > i32::MAX as i64 {
                    // `"..." + e`: EvalException.toString is its message when it has no call
                    // stack (EvalException.java:135).
                    panic!(
                        "IllegalArgumentException: Unable to parse StarlarkInt to Integer: \
                         got {i} for serialization into the lockfile, want value in signed \
                         32-bit range"
                    );
                }
                JsonValue::Number(i.to_string())
            }
            AttributeValue::String(_) | AttributeValue::Label(_) => {
                JsonValue::String(Self::serialize_obj_to_string(obj))
            }
            AttributeValue::Dict(entries) => JsonValue::Object(entries.iter().fold(
                Vec::<(String, JsonValue)>::new(),
                |mut acc, (k, v)| {
                    // JsonObject.add replaces an existing member in place.
                    let key = Self::serialize_obj_to_string(k);
                    let value = Self::serialize_object(v);
                    if let Some(slot) = acc.iter_mut().find(|(n, _)| *n == key) {
                        slot.1 = value;
                    } else {
                        acc.push((key, value));
                    }
                    acc
                },
            )),
            // "ListType supports any kind of Iterable, including Tuples and StarlarkLists. All of
            // them are converted to an equivalent StarlarkList during deserialization."
            AttributeValue::List(items) | AttributeValue::Tuple(items) => {
                JsonValue::Array(items.iter().map(Self::serialize_object).collect())
            }
            // RangeList and StarlarkSet are Iterables.
            AttributeValue::Range { start, stop, step } => JsonValue::Array(
                range_ints(*start, *stop, *step)
                    .map(|i| JsonValue::Number(i.to_string()))
                    .collect(),
            ),
            AttributeValue::Set(items) => {
                JsonValue::Array(items.iter().map(Self::serialize_object).collect())
            }
            // A StarlarkInt beyond 64 bits fails toInt like one beyond 32 bits.
            AttributeValue::Other { repr, type_name } if type_name == "int" => panic!(
                "IllegalArgumentException: Unable to parse StarlarkInt to Integer: \
                 got {repr} for serialization into the lockfile, want value in signed 32-bit range"
            ),
            // `"Unsupported type: " + obj.getClass()`. The usages of an extension (its tags' raw
            // values) are hashed before the tags are type-checked when the lockfile already has
            // an entry for the extension (SingleExtensionEvalFunction.java:360), so a float, a
            // function or a proxy reaches it there: Bazel crashes, exit 37 (oracle,
            // ~/.cache/blaze/work/server-5/tagtypes-oracle-primed.txt).
            // Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:105 AttributeValuesAdapter.serializeObject
            AttributeValue::Other { repr, type_name } => match other_value_java_class(type_name) {
                Some(class) => panic!("IllegalArgumentException: Unsupported type: class {class}"),
                // No value of another type reaches AttributeValues. Its values come from three
                // places: RepoRule.instantiate (RepoRule.java:97-115: only explicitly given
                // attributes, after AttributeUtils.typeCheckAttrValues, so values of the attribute
                // types), the raw kwargs of a tag (ModuleFileGlobals.java:596) and the kwargs of
                // archive_override and git_override (:1107, :1152). The kwargs are values of
                // MODULE.bazel's environment, ModuleFileGlobals plus Starlark.UNIVERSE
                // (StarlarkGlobalsImpl.java:129-133, Starlark.java:112-119), in which
                // DotBazelFileSyntaxChecker refuses `def` and `lambda`; besides plain data, their
                // types are the six `other_value_java_class` lists: float,
                // builtin_function_or_method, module_extension_proxy, TagCallable, repo_rule_proxy
                // and an int beyond 64 bits (blaze_bzlmod test module_file_environment_types_test
                // walks Blaze's environment).
                None => unreachable!(
                    "AttributeValuesAdapter.serializeObject (AttributeValuesAdapter.java:105): \
                     no value of type {type_name} ({repr}) reaches AttributeValues"
                ),
            },
        }
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:109 AttributeValuesAdapter.deserializeObject
    pub fn deserialize_object(json: &JsonValue) -> Result<AttributeValue, String> {
        Ok(match json {
            JsonValue::Null => AttributeValue::None,
            JsonValue::Bool(b) => AttributeValue::Bool(*b),
            JsonValue::Number(n) => AttributeValue::Int(json_number_get_as_int(n)? as i64),
            JsonValue::String(s) => Self::deserialize_string_to_object(s),
            JsonValue::Object(members) => AttributeValue::Dict(
                members
                    .iter()
                    .map(|(k, v)| {
                        Ok((
                            Self::deserialize_string_to_object(k),
                            Self::deserialize_object(v)?,
                        ))
                    })
                    .collect::<Result<Vec<_>, String>>()?,
            ),
            JsonValue::Array(items) => AttributeValue::List(
                items
                    .iter()
                    .map(Self::deserialize_object)
                    .collect::<Result<Vec<_>, String>>()?,
            ),
        })
    }

    /// Serializes a Label or String (internal strings) to a Unicode JSON string. A string that
    /// looks like a label is escaped so it can be told apart from a label when deserializing.
    // Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:152 AttributeValuesAdapter.serializeObjToString
    fn serialize_obj_to_string(obj: &AttributeValue) -> String {
        match obj {
            AttributeValue::Label(label) => {
                let label_string = label.get_unambiguous_canonical_form();
                blaze_util::check_state!(label_string.starts_with("@@"));
                // Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:156 AttributeValuesAdapter.serializeObjToString
                internal_to_unicode(&label_string).into_owned()
            }
            AttributeValue::String(string) => {
                if string.starts_with("@@")
                    || (string.starts_with(STRING_ESCAPE_SEQUENCE)
                        && string.ends_with(STRING_ESCAPE_SEQUENCE))
                {
                    // Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:165 AttributeValuesAdapter.serializeObjToString
                    internal_to_unicode(&format!(
                        "{STRING_ESCAPE_SEQUENCE}{string}{STRING_ESCAPE_SEQUENCE}"
                    ))
                    .into_owned()
                } else {
                    // Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:167 AttributeValuesAdapter.serializeObjToString
                    internal_to_unicode(string).into_owned()
                }
            }
            // `(String) obj` for a dict key of another kind (oracle, tagtypes-oracle-keys.txt).
            // Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:158 AttributeValuesAdapter.serializeObjToString
            other => panic!(
                "ClassCastException: {}",
                blaze_util::java_class::class_cast_exception_message(
                    dict_key_java_class(other),
                    "java.lang.String"
                )
            ),
        }
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:177 AttributeValuesAdapter.deserializeStringToObject
    fn deserialize_string_to_object(unicode_value: &str) -> AttributeValue {
        // Java: com/google/devtools/build/lib/bazel/bzlmod/AttributeValuesAdapter.java:178 AttributeValuesAdapter.deserializeStringToObject
        let value = unicode_to_internal(unicode_value);
        let value: &str = &value;
        // A string represents a label if and only if it starts with "@@".
        if value.starts_with("@@") {
            return AttributeValue::Label(Label::parse_canonical_unchecked(value));
        }
        // Strings that start and end with the escape sequence always require one layer to be
        // stripped.
        if value.starts_with(STRING_ESCAPE_SEQUENCE) && value.ends_with(STRING_ESCAPE_SEQUENCE) {
            // PORT: Java substring(1, len-1) throws for the single-character string "'".
            let n = STRING_ESCAPE_SEQUENCE.len();
            if value.len() < 2 * n {
                panic!("StringIndexOutOfBoundsException: begin 1, end 0, length 1");
            }
            return AttributeValue::String(value[n..value.len() - n].to_string());
        }
        AttributeValue::String(value.to_string())
    }
}

/// `JsonPrimitive.getAsInt()` on a parsed number (`LazilyParsedNumber.intValue`).
pub(crate) fn json_number_get_as_int(n: &str) -> Result<i32, String> {
    if let Ok(i) = n.parse::<i32>() {
        return Ok(i);
    }
    if let Ok(l) = n.parse::<i64>() {
        return Ok(l as i32);
    }
    big_decimal_int_value(n).ok_or_else(|| format!("NumberFormatException: {n}"))
}

/// `new BigDecimal(n).intValue()`: the integer part (fraction dropped toward zero), its low 32
/// bits (`BigInteger.intValue`). Computed modulo 2^32 over the decimal digits, so any exponent
/// is exact (`10^k` is 0 modulo 2^32 for `k >= 32`). `None` where `BigDecimal` rejects `n`.
// Java (Gson): com/google/gson/internal/LazilyParsedNumber.java LazilyParsedNumber.intValue
// Java (JDK): java/math/BigDecimal.java BigDecimal.intValue
fn big_decimal_int_value(n: &str) -> Option<i32> {
    let (negative, rest) = match n.as_bytes().first()? {
        b'-' => (true, &n[1..]),
        b'+' => (false, &n[1..]),
        _ => (false, n),
    };
    let (mantissa, exponent) = match rest.find(['e', 'E']) {
        Some(i) => (&rest[..i], rest[i + 1..].parse::<i64>().ok()?),
        None => (rest, 0),
    };
    let (int_digits, frac_digits) = match mantissa.find('.') {
        Some(i) => (&mantissa[..i], &mantissa[i + 1..]),
        None => (mantissa, ""),
    };
    if int_digits.is_empty() && frac_digits.is_empty()
        || !int_digits
            .bytes()
            .chain(frac_digits.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    // The unscaled digits and the position of the decimal point among them.
    let digits: Vec<u8> = int_digits
        .bytes()
        .chain(frac_digits.bytes())
        .map(|b| b - b'0')
        .collect();
    let point = int_digits.len() as i64 + exponent;
    let mut r: u32 = 0;
    for (i, d) in digits.iter().enumerate() {
        if (i as i64) >= point {
            break;
        }
        r = r.wrapping_mul(10).wrapping_add(u32::from(*d));
    }
    // Zeros after the digits, up to the point; 10^32 is 0 modulo 2^32.
    let zeros = point - digits.len() as i64;
    for _ in 0..zeros.clamp(0, 32) {
        r = r.wrapping_mul(10);
    }
    Some(if negative { r.wrapping_neg() } else { r } as i32)
}

/// Compact JSON of a value (`JsonElement.toString`), for error messages.
pub(crate) fn json_to_string(json: &JsonValue) -> String {
    let mut w = JsonWriter::new(false);
    w.set_serialize_nulls(true);
    w.json_value(json);
    w.into_string()
}

/// Identifies a repo rule. Port of `RepoRuleId`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/RepoRuleId.java:30 RepoRuleId
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepoRuleId {
    /// The label pointing to the .bzl file defining the repo rule. `None` only for ids read from
    /// a lockfile entry without `%` (Java's null).
    bzl_file_label: Option<Label>,
    rule_name: String,
}

impl RepoRuleId {
    // PORT: the AutoBuilder is `new` / `new_nullable` (a lockfile id may lack the .bzl label).
    // Java: com/google/devtools/build/lib/bazel/bzlmod/RepoRuleId.java:36 RepoRuleId.builder
    // Java: com/google/devtools/build/lib/bazel/bzlmod/RepoRuleId.java:47 RepoRuleId.Builder.bzlFileLabel
    // Java: com/google/devtools/build/lib/bazel/bzlmod/RepoRuleId.java:51 RepoRuleId.Builder.ruleName
    // PORT: skipped, no Rust caller copies or half-builds an id: RepoRuleId.toBuilder, RepoRuleId.Builder.isRuleNameSet
    pub fn new(bzl_file_label: Label, rule_name: impl Into<String>) -> RepoRuleId {
        RepoRuleId {
            bzl_file_label: Some(bzl_file_label),
            rule_name: rule_name.into(),
        }
    }

    pub(crate) fn new_nullable(
        bzl_file_label: Option<Label>,
        rule_name: impl Into<String>,
    ) -> RepoRuleId {
        RepoRuleId {
            bzl_file_label,
            rule_name: rule_name.into(),
        }
    }

    pub fn bzl_file_label(&self) -> Option<&Label> {
        self.bzl_file_label.as_ref()
    }

    pub fn rule_name(&self) -> &str {
        &self.rule_name
    }
}

impl fmt::Display for RepoRuleId {
    // Java: com/google/devtools/build/lib/bazel/bzlmod/RepoRuleId.java:32 RepoRuleId.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(label) = &self.bzl_file_label else {
            panic!("NullPointerException: RepoRuleId.bzlFileLabel is null");
        };
        write!(
            f,
            "{}%{}",
            label.get_unambiguous_canonical_form(),
            self.rule_name
        )
    }
}

/// Information about a repo definition: the repo rule and all its attributes (except `name`).
/// Port of `RepoSpec`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/RepoSpec.java:29 RepoSpec
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepoSpec {
    /// `None` only for specs read from a malformed lockfile (Java's null).
    repo_rule_id: Option<RepoRuleId>,
    attributes: AttributeValues,
}

impl RepoSpec {
    pub fn new(repo_rule_id: RepoRuleId, attributes: AttributeValues) -> RepoSpec {
        RepoSpec {
            repo_rule_id: Some(repo_rule_id),
            attributes,
        }
    }

    pub fn new_nullable(repo_rule_id: Option<RepoRuleId>, attributes: AttributeValues) -> RepoSpec {
        RepoSpec {
            repo_rule_id,
            attributes,
        }
    }

    pub fn repo_rule_id(&self) -> Option<&RepoRuleId> {
        self.repo_rule_id.as_ref()
    }

    pub fn attributes(&self) -> &AttributeValues {
        &self.attributes
    }
}

/// `ArchiveRepoSpecBuilder.HTTP_ARCHIVE`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/ArchiveRepoSpecBuilder.java:35 ArchiveRepoSpecBuilder.HTTP_ARCHIVE
pub static HTTP_ARCHIVE: LazyLock<RepoRuleId> = LazyLock::new(|| {
    RepoRuleId::new(
        Label::parse_canonical_unchecked("@@bazel_tools//tools/build_defs/repo:http.bzl"),
        "http_archive",
    )
});

/// `GitRepoSpecBuilder.GIT_REPOSITORY`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:33 GitRepoSpecBuilder.GIT_REPOSITORY
pub static GIT_REPOSITORY: LazyLock<RepoRuleId> = LazyLock::new(|| {
    RepoRuleId::new(
        Label::parse_canonical_unchecked("@@bazel_tools//tools/build_defs/repo:git.bzl"),
        "git_repository",
    )
});

// PORT: skipped, the private constructor of a static-only class: LocalPathRepoSpecs.<init>
/// `LocalPathRepoSpecs.LOCAL_REPOSITORY`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/LocalPathRepoSpecs.java:27 LocalPathRepoSpecs.LOCAL_REPOSITORY
pub static LOCAL_REPOSITORY: LazyLock<RepoRuleId> = LazyLock::new(|| {
    RepoRuleId::new(
        Label::parse_canonical_unchecked("@@bazel_tools//tools/build_defs/repo:local.bzl"),
        "local_repository",
    )
});

/// A remote file with its integrity and URLs (`ArchiveRepoSpecBuilder.RemoteFile`).
// Java: com/google/devtools/build/lib/bazel/bzlmod/ArchiveRepoSpecBuilder.java:113 ArchiveRepoSpecBuilder.RemoteFile
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    pub integrity: String,
    pub urls: Vec<String>,
}

impl RemoteFile {
    pub fn new(integrity: impl Into<String>, urls: Vec<String>) -> RemoteFile {
        RemoteFile {
            integrity: integrity.into(),
            urls,
        }
    }
}

/// Builder for a `RepoSpec` of `http_archive`. Port of `ArchiveRepoSpecBuilder`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/ArchiveRepoSpecBuilder.java:33 ArchiveRepoSpecBuilder
#[derive(Debug, Default)]
pub struct ArchiveRepoSpecBuilder {
    attrs: Vec<(String, AttributeValue)>,
}

impl ArchiveRepoSpecBuilder {
    pub fn new() -> Self {
        ArchiveRepoSpecBuilder::default()
    }

    fn put(&mut self, name: &str, value: AttributeValue) -> &mut Self {
        self.attrs.push((name.to_string(), value));
        self
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/ArchiveRepoSpecBuilder.java:45 ArchiveRepoSpecBuilder.setUrls
    pub fn set_urls(&mut self, urls: Vec<String>) -> &mut Self {
        self.put("urls", AttributeValue::string_list(urls))
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/ArchiveRepoSpecBuilder.java:51 ArchiveRepoSpecBuilder.setIntegrity
    pub fn set_integrity(&mut self, integrity: &str) -> &mut Self {
        self.put("integrity", AttributeValue::string(integrity))
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/ArchiveRepoSpecBuilder.java:57 ArchiveRepoSpecBuilder.setStripPrefix
    pub fn set_strip_prefix(&mut self, strip_prefix: &str) -> &mut Self {
        self.put("strip_prefix", AttributeValue::string(strip_prefix))
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/ArchiveRepoSpecBuilder.java:63 ArchiveRepoSpecBuilder.setPatches
    pub fn set_patches(&mut self, patches: Vec<Label>) -> &mut Self {
        self.put(
            "patches",
            AttributeValue::List(patches.into_iter().map(AttributeValue::Label).collect()),
        )
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/ArchiveRepoSpecBuilder.java:69 ArchiveRepoSpecBuilder.setRemotePatches
    pub fn set_remote_patches(&mut self, remote_patches: IndexMap<String, String>) -> &mut Self {
        self.put(
            "remote_patches",
            AttributeValue::string_dict(remote_patches),
        )
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/ArchiveRepoSpecBuilder.java:75 ArchiveRepoSpecBuilder.setOverlay
    pub fn set_overlay(&mut self, overlay: IndexMap<String, RemoteFile>) -> &mut Self {
        let remote_files = AttributeValue::Dict(
            overlay
                .iter()
                .map(|(k, rf)| {
                    (
                        AttributeValue::string(k.clone()),
                        AttributeValue::string_list(rf.urls.clone()),
                    )
                })
                .collect(),
        );
        let remote_files_integrity = AttributeValue::Dict(
            overlay
                .iter()
                .map(|(k, rf)| {
                    (
                        AttributeValue::string(k.clone()),
                        AttributeValue::string(rf.integrity.clone()),
                    )
                })
                .collect(),
        );
        self.put("remote_file_urls", remote_files);
        self.put("remote_file_integrity", remote_files_integrity)
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/ArchiveRepoSpecBuilder.java:84 ArchiveRepoSpecBuilder.setRemoteModuleFile
    pub fn set_remote_module_file(&mut self, remote_module_file: RemoteFile) -> &mut Self {
        self.put(
            "remote_module_file_urls",
            AttributeValue::string_list(remote_module_file.urls),
        );
        self.put(
            "remote_module_file_integrity",
            AttributeValue::String(remote_module_file.integrity),
        )
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/ArchiveRepoSpecBuilder.java:92 ArchiveRepoSpecBuilder.setRemotePatchStrip
    pub fn set_remote_patch_strip(&mut self, remote_patch_strip: i32) -> &mut Self {
        self.put(
            "remote_patch_strip",
            AttributeValue::Int(remote_patch_strip as i64),
        )
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/ArchiveRepoSpecBuilder.java:98 ArchiveRepoSpecBuilder.setArchiveType
    pub fn set_archive_type(&mut self, archive_type: Option<&str>) -> &mut Self {
        if let Some(t) = archive_type.filter(|t| !t.is_empty()) {
            self.put("type", AttributeValue::string(t));
        }
        self
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/ArchiveRepoSpecBuilder.java:106 ArchiveRepoSpecBuilder.build
    pub fn build(&self) -> RepoSpec {
        RepoSpec::new(
            HTTP_ARCHIVE.clone(),
            AttributeValues::create(self.attrs.clone()),
        )
    }
}

/// Builder for a `RepoSpec` of `git_repository`. Port of `GitRepoSpecBuilder`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:31 GitRepoSpecBuilder
#[derive(Debug, Default)]
pub struct GitRepoSpecBuilder {
    attrs: Vec<(String, AttributeValue)>,
}

impl GitRepoSpecBuilder {
    pub fn new() -> Self {
        GitRepoSpecBuilder::default()
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:104 GitRepoSpecBuilder.setAttr
    fn set_attr_str(&mut self, name: &str, value: Option<&str>) -> &mut Self {
        if let Some(v) = value.filter(|v| !v.is_empty()) {
            self.attrs
                .push((name.to_string(), AttributeValue::string(v)));
        }
        self
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:112 GitRepoSpecBuilder.setAttr
    fn set_attr_bool(&mut self, name: &str, value: bool) -> &mut Self {
        self.attrs
            .push((name.to_string(), AttributeValue::Bool(value)));
        self
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:118 GitRepoSpecBuilder.setAttr
    fn set_attr_list(&mut self, name: &str, value: &[String]) -> &mut Self {
        if !value.is_empty() {
            self.attrs.push((
                name.to_string(),
                AttributeValue::string_list(value.iter().cloned()),
            ));
        }
        self
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:126 GitRepoSpecBuilder.setAttr
    fn set_attr_map(&mut self, name: &str, value: &IndexMap<String, String>) -> &mut Self {
        if !value.is_empty() {
            self.attrs.push((
                name.to_string(),
                AttributeValue::string_dict(value.iter().map(|(k, v)| (k.clone(), v.clone()))),
            ));
        }
        self
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:134 GitRepoSpecBuilder.setAttr
    fn set_attr_int(&mut self, name: &str, value: i32) -> &mut Self {
        self.attrs
            .push((name.to_string(), AttributeValue::Int(value as i64)));
        self
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:43 GitRepoSpecBuilder.setRemote
    pub fn set_remote(&mut self, remote_repo_url: Option<&str>) -> &mut Self {
        self.set_attr_str("remote", remote_repo_url)
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:48 GitRepoSpecBuilder.setCommit
    pub fn set_commit(&mut self, git_commit_hash: Option<&str>) -> &mut Self {
        self.set_attr_str("commit", git_commit_hash)
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:53 GitRepoSpecBuilder.setShallowSince
    pub fn set_shallow_since(&mut self, shallow_since: Option<&str>) -> &mut Self {
        self.set_attr_str("shallow_since", shallow_since)
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:58 GitRepoSpecBuilder.setTag
    pub fn set_tag(&mut self, tag: Option<&str>) -> &mut Self {
        self.set_attr_str("tag", tag)
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:63 GitRepoSpecBuilder.setInitSubmodules
    pub fn set_init_submodules(&mut self, init_submodules: bool) -> &mut Self {
        self.set_attr_bool("init_submodules", init_submodules);
        self.set_attr_bool("recursive_init_submodules", init_submodules)
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:70 GitRepoSpecBuilder.setVerbose
    pub fn set_verbose(&mut self, verbose: bool) -> &mut Self {
        self.set_attr_bool("verbose", verbose)
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:75 GitRepoSpecBuilder.setStripPrefix
    pub fn set_strip_prefix(&mut self, strip_prefix: Option<&str>) -> &mut Self {
        self.set_attr_str("strip_prefix", strip_prefix)
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:80 GitRepoSpecBuilder.setRemotePatches
    pub fn set_remote_patches(&mut self, remote_patches: &IndexMap<String, String>) -> &mut Self {
        self.set_attr_map("remote_patches", remote_patches)
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:85 GitRepoSpecBuilder.setRemoteModuleFile
    pub fn set_remote_module_file(&mut self, remote_module_file: &RemoteFile) -> &mut Self {
        self.set_attr_list("remote_module_file_urls", &remote_module_file.urls);
        self.set_attr_str(
            "remote_module_file_integrity",
            Some(&remote_module_file.integrity),
        )
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:93 GitRepoSpecBuilder.setRemotePatchStrip
    pub fn set_remote_patch_strip(&mut self, remote_patch_strip: i32) -> &mut Self {
        self.set_attr_int("remote_patch_strip", remote_patch_strip)
    }

    // Java: com/google/devtools/build/lib/bazel/bzlmod/GitRepoSpecBuilder.java:98 GitRepoSpecBuilder.build
    pub fn build(&self) -> RepoSpec {
        RepoSpec::new(
            GIT_REPOSITORY.clone(),
            AttributeValues::create(self.attrs.clone()),
        )
    }
}

/// Port of `LocalPathRepoSpecs.create`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/LocalPathRepoSpecs.java:33 LocalPathRepoSpecs.create
pub fn local_path_repo_spec(path: &str) -> RepoSpec {
    RepoSpec::new(
        LOCAL_REPOSITORY.clone(),
        AttributeValues::create([("path", AttributeValue::string(path))]),
    )
}

#[cfg(test)]
mod big_decimal_tests {
    use super::*;

    #[test]
    fn big_decimal_int_value_is_javas() {
        assert_eq!(big_decimal_int_value("1.9"), Some(1));
        assert_eq!(big_decimal_int_value("-1.9"), Some(-1));
        assert_eq!(big_decimal_int_value("1e3"), Some(1000));
        assert_eq!(big_decimal_int_value("12.5E-1"), Some(1));
        // 2^32 + 5 -> 5; 10^40 -> 0 (low 32 bits).
        assert_eq!(big_decimal_int_value("4294967301"), Some(5));
        assert_eq!(big_decimal_int_value("1e40"), Some(0));
        // 2^63 -> 0; 2^31 -> i32::MIN.
        assert_eq!(big_decimal_int_value("9223372036854775808.0"), Some(0));
        assert_eq!(big_decimal_int_value("2147483648.7"), Some(i32::MIN));
        assert_eq!(big_decimal_int_value("abc"), None);
    }
}
