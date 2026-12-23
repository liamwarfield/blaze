//! The test-side wrappers of the C++ providers, ports of
//! `src/test/java/com/google/devtools/build/lib/rules/cpp/{CcInfo,CcLinkingContext,LibraryToLink}.java`
//! (Bazel 9 keeps these unwrapping helpers for the rules_cc Starlark providers under src/test).
//!
//! PORT: Java holds the `StarlarkInfo` itself; a wrapper here holds the frozen value as an
//! [`OwnedFrozenValue`] (which keeps its frozen heap alive), and a field read returns the field's
//! value sharing that heap.

use blaze_actions::Artifact;
use blaze_actions::analysis::starlark::starlark_file::artifact_from_value;
use blaze_starlark::depset::Depset;
use blaze_starlark::structs::StarlarkInfo;
use starlark::values::{FrozenValue, OwnedFrozenValue, Value};

pub mod cc_info;
pub mod cc_linking_context;
pub mod library_to_link;

pub use cc_info::CcInfo;
pub use cc_linking_context::CcLinkingContext;
pub use library_to_link::LibraryToLink;

/// The frozen value held by `owned`.
fn frozen(owned: &OwnedFrozenValue) -> FrozenValue {
    // SAFETY: the value is used only while `owned` (which keeps its frozen heap alive) lives,
    // and every value read from it is returned as an `OwnedFrozenValue` sharing that heap.
    unsafe { owned.unchecked_frozen_value() }
}

/// `(StarlarkInfo) value`.
fn check_starlark_info(value: &OwnedFrozenValue) {
    let v = frozen(value).to_value();
    if StarlarkInfo::from_value(v).is_none() {
        panic!(
            "java.lang.ClassCastException: {} is not a StarlarkInfo",
            v.get_type()
        );
    }
}

/// `StructImpl.getValue(key)` of a `StarlarkInfo`: the field's value, or `None` (Java `null`)
/// when the field is not set.
// Java: com/google/devtools/build/lib/packages/StarlarkInfo.java StarlarkInfo.getValue
fn get_value(info: &OwnedFrozenValue, key: &str) -> Option<OwnedFrozenValue> {
    let v = frozen(info).to_value();
    let field = StarlarkInfo::from_value(v)
        .unwrap_or_else(|| {
            panic!(
                "java.lang.ClassCastException: {} is not a StarlarkInfo",
                v.get_type()
            )
        })
        .get_field(key)?;
    let field = field
        .unpack_frozen()
        .expect("a field of a frozen StarlarkInfo is frozen");
    Some(info.map(|_| field))
}

/// `value.getValue(key, StarlarkInfo.class)`: `None` for an unset field; the cast's
/// `EvalException` ("for <key> field, got <type>, want struct") as `Err`.
// Java: com/google/devtools/build/lib/packages/StructImpl.java:49 StructImpl.getValue
fn get_starlark_info_value(
    info: &OwnedFrozenValue,
    key: &str,
) -> Result<Option<OwnedFrozenValue>, String> {
    let Some(value) = get_value(info, key) else {
        return Ok(None);
    };
    let v = frozen(&value).to_value();
    if StarlarkInfo::from_value(v).is_none() {
        // Java: Starlark.classType(StarlarkInfo.class) is the name of StructApi's
        // @StarlarkBuiltin, "struct".
        return Err(format!(
            "for {key} field, got {}, want struct",
            v.get_type()
        ));
    }
    Ok(Some(value))
}

/// `value instanceof Artifact artifact ? artifact : null` for the field `key`.
fn artifact_or_null(info: &OwnedFrozenValue, key: &str) -> Option<Artifact> {
    get_value(info, key).and_then(|v| artifact_from_value(frozen(&v).to_value()))
}

/// The elements of a list value (Java `(List<?>) value`, read element by element).
fn list_elements(owner: &OwnedFrozenValue, v: Value<'_>, what: &str) -> Vec<OwnedFrozenValue> {
    let elements: Vec<Value<'_>> =
        if let Some(list) = starlark::values::list::ListRef::from_value(v) {
            list.iter().collect()
        } else if let Some(tuple) = starlark::values::tuple::TupleRef::from_value(v) {
            tuple.iter().collect()
        } else {
            panic!(
                "java.lang.ClassCastException: {what}: {} is not a List",
                v.get_type()
            )
        };
    elements
        .into_iter()
        .map(|e| {
            let e = e
                .unpack_frozen()
                .expect("an element of a frozen list is frozen");
            owner.map(|_| e)
        })
        .collect()
}

/// `Depset.cast(value, StarlarkInfo.class, what).toList()`, the `EvalException` as `Err`.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:262 Depset.cast
fn depset_cast_starlark_info(
    value: &OwnedFrozenValue,
    what: &str,
) -> Result<Vec<OwnedFrozenValue>, String> {
    let v = frozen(value).to_value();
    let Some(depset) = Depset::from_value(v) else {
        return Err(format!(
            "for {what}, got {}, want a depset of struct",
            v.get_type()
        ));
    };
    let elements = depset.to_list().map_err(|e| e.to_string())?;
    // Java: Depset.getSet(type) (Depset.java:207): a non-empty depset whose element type is not
    // StarlarkInfo throws TypeException.
    if elements
        .iter()
        .any(|e| StarlarkInfo::from_value(*e).is_none())
    {
        return Err(format!(
            "for '{what}', got a depset of '{}', expected a depset of 'struct'",
            depset.element_type()
        ));
    }
    Ok(elements
        .into_iter()
        .map(|e| {
            let e = e
                .unpack_frozen()
                .expect("an element of a frozen depset is frozen");
            value.map(|_| e)
        })
        .collect())
}

/// `info.getValue(key, Depset.class).toList(Artifact.class)`: the artifacts of a depset field of a
/// provider struct (for example the `files` of `CcInfo.getCcDebugInfoContext()`). An unset field
/// is Java's `null`, which `toList` dereferences; the cast's `EvalException` and the element
/// check's `TypeException` fail the test.
///
/// PORT: Java checks the depset's element type once (`ElementType.canBeCastTo`); a depset's
/// elements share one type, so checking each element gives the same answer.
// Java: com/google/devtools/build/lib/packages/StructImpl.java:49 StructImpl.getValue
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:237 Depset.toList
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:207 Depset.getSet
pub fn get_depset_artifacts(info: &OwnedFrozenValue, key: &str) -> Vec<Artifact> {
    let value = get_value(info, key).unwrap_or_else(|| panic!("java.lang.NullPointerException"));
    let v = frozen(&value).to_value();
    let Some(depset) = Depset::from_value(v) else {
        // Starlark.classType(Depset.class) is "depset".
        panic!(
            "net.starlark.java.eval.EvalException: for {key} field, got {}, want depset",
            v.get_type()
        );
    };
    let elements = depset
        .to_list()
        .unwrap_or_else(|e| panic!("net.starlark.java.eval.EvalException: {e}"));
    // Starlark.classType(Artifact.class) is "File".
    if elements.iter().any(|e| artifact_from_value(*e).is_none()) {
        panic!(
            "TypeException: got a depset of '{}', expected a depset of 'File'",
            depset.element_type()
        );
    }
    elements
        .into_iter()
        .map(|e| artifact_from_value(e).expect("checked above"))
        .collect()
}
