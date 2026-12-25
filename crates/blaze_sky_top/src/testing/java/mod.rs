//! The test-side Java provider wrappers, ports of the classes Bazel 9 keeps under
//! `src/test/java/com/google/devtools/build/lib/rules/java/`: `JavaInfo` (with
//! `EMPTY_JAVA_INFO_FOR_TESTING`) and the parts it unwraps from a rules_java `JavaInfo` struct.
//!
//! PORT: Java's `JavaInfo` is a `NativeInfo` (a Starlark value) holding the parts; the wrapper
//! here is a plain Rust value, never handed to Starlark. Its Starlark-facing getters that return
//! `Depset.of(type, set)` return the `NestedSet` itself. The serialization codecs
//! (`JavaInfoValueSharingCodec`, `JavaInfoCodec`, `@AutoCodec`, `@SerializationConstant`) are not
//! ported: Blaze has no Skyframe serialization.
//!
//! The parts are read from the struct inside one temporary heap (the struct is frozen; every
//! value read from it is frozen too). A part that keeps a Starlark value (`CcInfo`) keeps it as
//! an `OwnedFrozenValue` sharing the struct's frozen heap.

use blaze_actions::Artifact;
use blaze_actions::analysis::starlark::starlark_file::artifact_from_value;
use blaze_collect::NestedSet;
use blaze_starlark::depset::Depset;
use starlark::values::list::ListRef;
use starlark::values::tuple::TupleRef;
use starlark::values::{FrozenValue, Heap, OwnedFrozenValue, Value};

pub mod buildjar_options_parser;
pub mod java_cc_info_provider;
pub mod java_compilation_args_provider;
pub mod java_compilation_info_provider;
pub mod java_compile_action_test_helper;
pub mod java_gen_jars_provider;
pub mod java_info;
pub mod java_module_flags_provider;
pub mod java_rule_output_jars_provider;
pub mod java_source_jars_provider;

pub use java_cc_info_provider::JavaCcInfoProvider;
pub use java_compilation_args_provider::JavaCompilationArgsProvider;
pub use java_compilation_info_provider::JavaCompilationInfoProvider;
pub use java_gen_jars_provider::JavaGenJarsProvider;
pub use java_info::{EMPTY_JAVA_INFO_FOR_TESTING, JavaInfo, JavaInfoInternalProvider};
pub use java_module_flags_provider::JavaModuleFlagsProvider;
pub use java_rule_output_jars_provider::JavaRuleOutputJarsProvider;
pub use java_source_jars_provider::JavaSourceJarsProvider;

/// The exceptions the wrappers throw while unwrapping a struct, by Java class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JavaWrapError {
    /// `net.starlark.java.eval.EvalException` and its message.
    Eval(String),
    /// `Depset.TypeException` and its message.
    Type(String),
    /// `RuleErrorException` and its message.
    RuleError(String),
}

impl JavaWrapError {
    /// `Throwable.toString()`: the class name, then `: ` and the message.
    pub fn to_java_string(&self) -> String {
        match self {
            JavaWrapError::Eval(m) => format!("net.starlark.java.eval.EvalException: {m}"),
            JavaWrapError::Type(m) => {
                format!("com.google.devtools.build.lib.collect.nestedset.Depset$TypeException: {m}")
            }
            JavaWrapError::RuleError(m) => {
                format!("com.google.devtools.build.lib.packages.RuleErrorException: {m}")
            }
        }
    }

    /// The exception's message.
    pub fn message(&self) -> &str {
        match self {
            JavaWrapError::Eval(m) | JavaWrapError::Type(m) | JavaWrapError::RuleError(m) => m,
        }
    }
}

impl From<starlark::Error> for JavaWrapError {
    fn from(e: starlark::Error) -> Self {
        JavaWrapError::Eval(e.to_string())
    }
}

/// The frozen value held by `owned`.
fn frozen(owned: &OwnedFrozenValue) -> FrozenValue {
    // SAFETY: the value is used only while `owned` (which keeps its frozen heap alive) lives,
    // and a value kept from it is kept as an `OwnedFrozenValue` sharing that heap.
    unsafe { owned.unchecked_frozen_value() }
}

/// `owner`'s heap holding `v`, a value read from `owner` (so frozen).
fn owned_from(owner: &OwnedFrozenValue, v: Value<'_>) -> OwnedFrozenValue {
    let f = v
        .unpack_frozen()
        .expect("a value read from a frozen struct is frozen");
    owner.map(|_| f)
}

/// `StructImpl.getValue(key)`: the field's value, `None` (Java `null`) when there is none.
// Java: com/google/devtools/build/lib/packages/StarlarkInfo.java:57 StarlarkInfo.getValue
fn get_value<'v>(info: Value<'v>, key: &str, heap: Heap<'v>) -> Option<Value<'v>> {
    blaze_rules::java::starlark_info_wrapper::struct_get_value(info, key, heap)
}

/// `StructImpl.getValue(key, type)`'s failed cast: "for <key> field, got <type>, want <want>".
// Java: com/google/devtools/build/lib/packages/StructImpl.java:49 StructImpl.getValue
fn field_cast_error(key: &str, got: Value<'_>, want: &str) -> JavaWrapError {
    JavaWrapError::Eval(format!(
        "for {key} field, got {}, want {want}",
        got.get_type()
    ))
}

/// `info.getValue(key, Depset.class)`: `None` for an unset field.
fn get_depset_value<'v>(
    info: Value<'v>,
    key: &str,
    heap: Heap<'v>,
) -> Result<Option<Value<'v>>, JavaWrapError> {
    match get_value(info, key, heap) {
        None => Ok(None),
        // Java: Starlark.classType(Depset.class) is "depset".
        Some(v) if Depset::from_value(v).is_none() => Err(field_cast_error(key, v, "depset")),
        Some(v) => Ok(Some(v)),
    }
}

/// `info.getValue(key, Boolean.class)`: `None` for an unset field.
fn get_bool_value<'v>(
    info: Value<'v>,
    key: &str,
    heap: Heap<'v>,
) -> Result<Option<bool>, JavaWrapError> {
    match get_value(info, key, heap) {
        None => Ok(None),
        Some(v) => match v.unpack_bool() {
            Some(b) => Ok(Some(b)),
            // Java: Starlark.classType(Boolean.class) is "bool".
            None => Err(field_cast_error(key, v, "bool")),
        },
    }
}

/// `depset.getSet(Artifact.class)` of a depset value: a non-empty depset of other elements
/// throws `TypeException`.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:207 Depset.getSet
fn depset_get_set_artifacts(v: Value<'_>) -> Result<NestedSet<Artifact>, JavaWrapError> {
    let depset = Depset::from_value(v).expect("a depset");
    let are_files = depset.map_elements(|e| artifact_from_value(e).is_some())?;
    if are_files.contains(&false) {
        // Java: Starlark.classType(Artifact.class) is FileApi's @StarlarkBuiltin, "File".
        return Err(JavaWrapError::Type(format!(
            "got a depset of '{}', expected a depset of 'File'",
            depset.element_type()
        )));
    }
    Ok(blaze_analysis::rule::depsets::depset_to_artifacts(v, "")?)
}

/// `depset.getSet(String.class)` of a depset value.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:207 Depset.getSet
fn depset_get_set_strings(v: Value<'_>) -> Result<NestedSet<String>, JavaWrapError> {
    let depset = Depset::from_value(v).expect("a depset");
    let are_strings = depset.map_elements(|e| e.unpack_str().is_some())?;
    if are_strings.contains(&false) {
        return Err(JavaWrapError::Type(format!(
            "got a depset of '{}', expected a depset of 'string'",
            depset.element_type()
        )));
    }
    Ok(blaze_analysis::rule::depsets::depset_to_strings(v, "")?)
}

/// `Depset.cast(x, Artifact.class, what)`; `x` `None` (Java `null`) is not a depset.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:262 Depset.cast
fn depset_cast_artifacts(
    x: Option<Value<'_>>,
    what: &str,
) -> Result<NestedSet<Artifact>, JavaWrapError> {
    let Some(x) = x else {
        // Java: Starlark.type(null) in the message throws a NullPointerException.
        panic!("java.lang.NullPointerException");
    };
    Ok(blaze_analysis::rule::depsets::depset_to_artifacts(x, what)?)
}

/// `Depset.cast(x, String.class, what)`.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:262 Depset.cast
fn depset_cast_strings(
    x: Option<Value<'_>>,
    what: &str,
) -> Result<NestedSet<String>, JavaWrapError> {
    let Some(x) = x else {
        panic!("java.lang.NullPointerException");
    };
    Ok(blaze_analysis::rule::depsets::depset_to_strings(x, what)?)
}

/// The elements of a `Sequence` (list or tuple), or `None` when `v` is not one.
fn sequence_elements<'v>(v: Value<'v>) -> Option<Vec<Value<'v>>> {
    if let Some(l) = ListRef::from_value(v) {
        return Some(l.content().to_vec());
    }
    if let Some(t) = TupleRef::from_value(v) {
        return Some(t.content().to_vec());
    }
    None
}

/// `Sequence.cast(x, type, what)`: `class_type` names the element type in the error,
/// `is_elem` is the `isAssignableFrom` check.
// Java: net/starlark/java/eval/Sequence.java:132 Sequence.cast
fn sequence_cast<'v>(
    x: Option<Value<'v>>,
    class_type: &str,
    is_elem: impl Fn(Value<'v>) -> bool,
    what: &str,
) -> Result<Vec<Value<'v>>, JavaWrapError> {
    // Java: Preconditions.checkNotNull(x).
    let x = x.unwrap_or_else(|| panic!("java.lang.NullPointerException"));
    let Some(elements) = sequence_elements(x) else {
        return Err(JavaWrapError::Eval(format!(
            "for {what}, got {}, want sequence",
            x.get_type()
        )));
    };
    for (i, elem) in elements.iter().enumerate() {
        if !is_elem(*elem) {
            return Err(JavaWrapError::Eval(format!(
                "at index {i} of {what}, got element of type {}, want {class_type}",
                elem.get_type()
            )));
        }
    }
    Ok(elements)
}

/// `Sequence.cast(x, Artifact.class, what)` as artifacts.
fn sequence_cast_artifacts(
    x: Option<Value<'_>>,
    what: &str,
) -> Result<Vec<Artifact>, JavaWrapError> {
    Ok(
        sequence_cast(x, "File", |e| artifact_from_value(e).is_some(), what)?
            .into_iter()
            .map(|e| artifact_from_value(e).expect("checked"))
            .collect(),
    )
}

/// `Sequence.cast(x, String.class, what)` as strings.
fn sequence_cast_strings(x: Option<Value<'_>>, what: &str) -> Result<Vec<String>, JavaWrapError> {
    Ok(
        sequence_cast(x, "string", |e| e.unpack_str().is_some(), what)?
            .into_iter()
            .map(|e| e.unpack_str().expect("checked").to_owned())
            .collect(),
    )
}
