//! Starlark casting helpers for the C++ natives: Java's `Starlark.errorf`, `Sequence.cast`,
//! `Depset.cast`, `Dict.cast`, `CcModule.nullIfNone`, `Structure.getValue(name, type)` and the
//! `BuiltinRestriction` / `CcModule` access checks, with Java's error texts.
//!
//! PORT: `blaze_analysis::starlark::util` has crate-private copies of some of these; the C++
//! natives live in another crate, so they are ported here again from the same Java.

use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_actions::analysis::starlark::starlark_file::artifact_from_value;
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_collect::NestedSet;
use blaze_starlark::depset::Depset;
use blaze_starlark::structs::StarlarkInfo;
use indexmap::IndexMap;
use starlark::eval::Evaluator;
use starlark::values::ValueLike;
use starlark::values::dict::DictRef;
use starlark::values::list::ListRef;
use starlark::values::tuple::TupleRef;
use starlark::values::{Heap, Value};

use crate::starlark_java_class::ArtifactCast;

/// Java `Starlark.errorf(...)` / `new EvalException(msg)`.
pub fn errorf(msg: impl Into<String>) -> starlark::Error {
    let msg: String = msg.into();
    starlark::Error::new_other(anyhow::anyhow!("{msg}"))
}

/// Java `Starlark.type(x)` as Blaze spells Starlark type names.
pub fn starlark_type(x: Value) -> String {
    x.get_type().to_owned()
}

/// Java `x instanceof Sequence` (list, tuple, range).
pub fn is_sequence(v: Value) -> bool {
    matches!(v.get_type(), "list" | "tuple" | "range")
}

/// The elements of a list, tuple or range (Java `Sequence` iteration).
pub fn sequence_elements<'v>(v: Value<'v>, heap: Heap<'v>) -> starlark::Result<Vec<Value<'v>>> {
    if let Some(l) = ListRef::from_value(v) {
        return Ok(l.content().to_vec());
    }
    if let Some(t) = TupleRef::from_value(v) {
        return Ok(t.content().to_vec());
    }
    Ok(v.iterate(heap)?.collect())
}

/// `Sequence.cast(x, Artifact.class, what)`.
// Java: net/starlark/java/eval/Sequence.java:132 Sequence.cast
pub fn sequence_cast_artifacts<'v>(
    x: Value<'v>,
    what: &str,
    heap: Heap<'v>,
) -> starlark::Result<Vec<Artifact>> {
    if !is_sequence(x) {
        return Err(errorf(format!(
            "for {what}, got {}, want sequence",
            x.get_type()
        )));
    }
    let mut result = Vec::new();
    for (i, elem) in sequence_elements(x, heap)?.into_iter().enumerate() {
        match artifact_from_value(elem) {
            Some(a) => result.push(a),
            None => {
                return Err(errorf(format!(
                    "at index {i} of {what}, got element of type {}, want File",
                    elem.get_type()
                )));
            }
        }
    }
    Ok(result)
}

/// `Sequence.cast(x, String.class, what)`.
// Java: net/starlark/java/eval/Sequence.java:132 Sequence.cast
pub fn sequence_cast_strings<'v>(
    x: Value<'v>,
    what: &str,
    heap: Heap<'v>,
) -> starlark::Result<Vec<String>> {
    if !is_sequence(x) {
        return Err(errorf(format!(
            "for {what}, got {}, want sequence",
            x.get_type()
        )));
    }
    let mut result = Vec::new();
    for (i, elem) in sequence_elements(x, heap)?.into_iter().enumerate() {
        match elem.unpack_str() {
            Some(s) => result.push(s.to_owned()),
            None => {
                return Err(errorf(format!(
                    "at index {i} of {what}, got element of type {}, want string",
                    elem.get_type()
                )));
            }
        }
    }
    Ok(result)
}

/// `Depset.cast(x, Artifact.class, what)`: the depset's `NestedSet<Artifact>` with the same
/// structure.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:262 Depset.cast
pub fn depset_cast_artifacts(x: Value, what: &str) -> starlark::Result<NestedSet<Artifact>> {
    blaze_analysis::rule::depsets::depset_to_artifacts(x, what)
}

/// `Depset.noneableCast(x, Artifact.class, what)`: `None` for Starlark `None`.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:275 Depset.noneableCast
pub fn depset_noneable_cast_artifacts(
    x: Value,
    what: &str,
) -> starlark::Result<Option<NestedSet<Artifact>>> {
    if x.is_none() {
        return Ok(None);
    }
    depset_cast_artifacts(x, what).map(Some)
}

/// `Depset.getSet(Artifact.class)` of a value known to be a depset, as Java's `TypeException`
/// message on failure.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:207 Depset.getSet
pub fn depset_get_set_artifacts(x: Value) -> Result<NestedSet<Artifact>, String> {
    let d = Depset::from_value(x).expect("depset");
    if !d.is_empty() && d.element_type() != "File" {
        return Err(format!(
            "got a depset of '{}', expected a depset of 'File'",
            d.element_type()
        ));
    }
    blaze_analysis::rule::depsets::depset_to_nested_set_shared(
        x,
        d,
        &mut |v: Value| -> starlark::Result<Artifact> {
            artifact_from_value(v).ok_or_else(|| errorf("depset element is not a File"))
        },
    )
    .map_err(|e| e.to_string())
}

/// `Depset.getSet(String.class)` of a value known to be a depset.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:207 Depset.getSet
pub fn depset_get_set_strings(x: Value) -> Result<NestedSet<String>, String> {
    let d = Depset::from_value(x).expect("depset");
    if !d.is_empty() && d.element_type() != "string" {
        return Err(format!(
            "got a depset of '{}', expected a depset of 'string'",
            d.element_type()
        ));
    }
    blaze_analysis::rule::depsets::depset_to_nested_set_shared(
        x,
        d,
        &mut |v: Value| -> starlark::Result<String> {
            v.unpack_str()
                .map(str::to_owned)
                .ok_or_else(|| errorf("depset element is not a string"))
        },
    )
    .map_err(|e| e.to_string())
}

/// `Dict.cast(x, String.class, String.class, what)`, keeping the dict's order.
// Java: net/starlark/java/eval/Dict.java:659 Dict.cast
pub fn dict_cast_string_string(x: Value, what: &str) -> starlark::Result<IndexMap<String, String>> {
    // A key-tracking dict (`ctx.var`) records every key: Java Dict.cast: `entrySet()`.
    starlark::values::dict::dict_record_all_keys_accessed(x);
    let Some(dict) = DictRef::from_value(x) else {
        return Err(errorf(format!(
            "got {} for '{what}', want dict",
            x.get_type()
        )));
    };
    let mut result = IndexMap::new();
    for (k, v) in dict.iter() {
        let Some(ks) = k.unpack_str() else {
            return Err(errorf(format!(
                "got dict<{}, {}> for '{what}', want dict<string, string>",
                k.get_type(),
                v.get_type()
            )));
        };
        let Some(vs) = v.unpack_str() else {
            return Err(errorf(format!(
                "got dict<{}, {}> for '{what}', want dict<string, string>",
                k.get_type(),
                v.get_type()
            )));
        };
        result.insert(ks.to_owned(), vs.to_owned());
    }
    Ok(result)
}

/// `Dict.cast(x, String.class, Object.class, what)`, keeping the dict's order
/// (`Starlark.classType(Object.class)` is "unknown").
// Java: net/starlark/java/eval/Dict.java:659 Dict.cast
pub fn dict_cast_string_object<'v>(
    x: Value<'v>,
    what: &str,
) -> starlark::Result<Vec<(String, Value<'v>)>> {
    // A key-tracking dict (`ctx.var`) records every key: Java Dict.cast: `entrySet()`.
    starlark::values::dict::dict_record_all_keys_accessed(x);
    let Some(dict) = DictRef::from_value(x) else {
        return Err(errorf(format!(
            "got {} for '{what}', want dict",
            x.get_type()
        )));
    };
    let mut result = Vec::new();
    for (k, v) in dict.iter() {
        let Some(ks) = k.unpack_str() else {
            return Err(errorf(format!(
                "got dict<{}, {}> for '{what}', want dict<string, unknown>",
                k.get_type(),
                v.get_type()
            )));
        };
        result.push((ks.to_owned(), v));
    }
    Ok(result)
}

/// `CcModule.nullIfNone(object, type)`: `None` for Starlark `None`, else `type.cast(object)`
/// ([`ArtifactCast::cast`]: the artifact, or the crash of a `ClassCastException`).
// Java: com/google/devtools/build/lib/rules/cpp/CcModule.java:185 CcModule.nullIfNone
pub fn null_if_none(x: Value, to: ArtifactCast) -> Option<Artifact> {
    if x.is_none() {
        return None;
    }
    Some(to.cast(x))
}

/// The `Artifact` of a `File` value, or Java's parameter type error.
pub fn artifact_param(x: Value, function: &str, param: &str) -> starlark::Result<Artifact> {
    artifact_from_value(x).ok_or_else(|| {
        errorf(format!(
            "in call to {function}(), parameter '{param}' got value of type '{}', want 'File'",
            x.get_type()
        ))
    })
}

/// A struct-like value (`StarlarkInfo`, Java `Structure`), or Java's parameter type error.
pub fn struct_param<'v>(
    x: Value<'v>,
    function: &str,
    param: &str,
    want: &str,
) -> starlark::Result<&'v StarlarkInfo<'v>> {
    StarlarkInfo::from_value(x).ok_or_else(|| {
        errorf(format!(
            "in call to {function}(), parameter '{param}' got value of type '{}', want '{want}'",
            x.get_type()
        ))
    })
}

/// The `BuildConfigurationValue` behind a `configuration` value (Java
/// `(BuildConfigurationValue) x`).
pub fn configuration_param(
    x: Value,
    function: &str,
    param: &str,
) -> starlark::Result<Arc<BuildConfigurationValue>> {
    x.downcast_ref::<blaze_analysis::starlark::starlark_configuration::StarlarkConfiguration>()
        .map(|c| c.0.clone())
        .ok_or_else(|| {
            errorf(format!(
                "in call to {function}(), parameter '{param}' got value of type '{}', want \
                 'configuration'",
                x.get_type()
            ))
        })
}

/// Java `Structure.getValue(name, type)`'s cast failure message.
// Java: com/google/devtools/build/lib/packages/StructImpl.java:49 StructImpl.getValue
pub fn field_type_error(field: &str, got: Value, want: &str) -> starlark::Error {
    errorf(format!(
        "for {field} field, got {}, want {want}",
        got.get_type()
    ))
}

// -------------------------------------------------------------------------------------------
// Access checks

/// Java `BuiltinRestriction.INTERNAL_STARLARK_API_ALLOWLIST` as `(apparent repo name, package
/// prefix)` entries.
// Java: com/google/devtools/build/lib/packages/BuiltinRestriction.java:36 BuiltinRestriction.INTERNAL_STARLARK_API_ALLOWLIST
// PORT: same table as `blaze_analysis::starlark::util::INTERNAL_STARLARK_API_ALLOWLIST`
// (crate-private there).
const INTERNAL_STARLARK_API_ALLOWLIST: &[(&str, &str)] = &[
    // Testing
    ("", "test"),
    ("", "bazel_internal/test_rules"),
    // BuildInfo
    ("", "tools/build_defs/build_info"),
    ("bazel_tools", "tools/build_defs/build_info"),
    // Android rules
    ("", "bazel_internal/test_rules/cc"),
    ("", "tools/build_defs/android"),
    ("", "third_party/bazel_rules/rules_android"),
    ("rules_android", ""),
    ("build_bazel_rules_android", ""),
    // Apple rules
    ("", "third_party/apple_crosstool"),
    ("", "third_party/cpptoolchains/portable_llvm/build_defs"),
    ("", "third_party/bazel_rules/rules_apple"),
    ("rules_apple", ""),
    ("build_bazel_rules_apple", ""),
    // Cc rules
    ("", "third_party/bazel_rules/rules_cc"),
    ("", "tools/build_defs/cc"),
    ("rules_cc", ""),
    // Java rules
    ("", "third_party/bazel_rules/rules_java/java"),
    ("rules_java", "java"),
    // Rust rules
    ("", "third_party/bazel_rules/rules_rust/rust/private"),
    ("", "third_party/crubit"),
    ("rules_rust", "rust/private"),
    // CUDA rules
    ("", "third_party/gpus/cuda"),
    // Packaging rules
    ("", "tools/build_defs/packaging"),
    // Go rules
    ("", "tools/build_defs/go"),
    // Proto rules
    ("", "third_party/protobuf"),
    ("protobuf", ""),
    ("com_google_protobuf", ""),
    // Shell rules
    ("rules_shell", ""),
];

/// `CcModule.checkPrivateStarlarkificationAllowlist(thread)`, i.e.
/// `BuiltinRestriction.failIfCalledOutsideDefaultAllowlist(thread)`.
// Java: com/google/devtools/build/lib/rules/cpp/CcModule.java:189 CcModule.checkPrivateStarlarkificationAllowlist
// Java: com/google/devtools/build/lib/packages/BuiltinRestriction.java:181 BuiltinRestriction.failIfCalledOutsideDefaultAllowlist
pub fn check_private_starlarkification_allowlist(eval: &Evaluator) -> starlark::Result<()> {
    blaze_packages::starlark_defs::rule_class_functions::fail_if_called_outside_allowlist(
        eval,
        INTERNAL_STARLARK_API_ALLOWLIST,
    )
}

/// `CcModule.isCalledFromStarlarkCcCommon(thread)`.
// Java: com/google/devtools/build/lib/rules/cpp/CcModule.java:202 CcModule.isCalledFromStarlarkCcCommon
pub fn is_called_from_starlark_cc_common(eval: &Evaluator) -> starlark::Result<()> {
    let module = blaze_analysis::rule::builtin_restriction::of_innermost_bzl_or_throw(eval);
    blaze_cc_features::cc_module::is_called_from_starlark_cc_common(
        &module.label().get_canonical_form(),
    )
    .map_err(|e| errorf(e.message))
}

/// Java `BuiltinRestriction.AllowlistEntry.allows`.
// Java: com/google/devtools/build/lib/packages/BuiltinRestriction.java:124 BuiltinRestriction.AllowlistEntry.allows
// PORT: same logic as `blaze_packages::builtins::stubs::allowlist_entry_allows` (crate-private
// there), which `cc_internal.check_private_api` used while loading.
pub fn allowlist_entry_allows(
    apparent_repo_name: &str,
    package_prefix: &str,
    label: &blaze_cmdline::Label,
    repo_mapping: &blaze_cmdline::RepositoryMapping,
) -> bool {
    // Java: com/google/devtools/build/lib/packages/BuiltinRestriction.java:129 BuiltinRestriction.AllowlistEntry.reposMatch
    let given_name = label.get_repository();
    let repos_match = if given_name.is_main() {
        // The main repository may be one of the allowlisted rulesets, in which case we need to
        // fall back to interpreting allowedName as the apparent repo name.
        apparent_repo_name == blaze_cmdline::repository_name::MAIN.get_name()
            || repo_mapping.get(apparent_repo_name).is_main()
    } else if *given_name == *blaze_cmdline::repository_name::BAZEL_TOOLS {
        apparent_repo_name == blaze_cmdline::repository_name::BAZEL_TOOLS.get_name()
    } else {
        // allowedName is a module name and givenName is a real canonical repo name, so it
        // belongs to any version of that module if and only if it contains <allowedName>+ as a
        // prefix.
        given_name.is_of_module(apparent_repo_name)
    };
    repos_match
        && label
            .get_package_fragment()
            .starts_with(&blaze_vfs::PathFragment::create(package_prefix))
}

// -------------------------------------------------------------------------------------------
// Java HashMap iteration order

/// Java `String.hashCode()`: the polynomial over the UTF-16 units; for an internal string (tags
/// and other BUILD-file strings) over its Latin-1 chars (analysis review R2-5).
// Java: java/lang/String.java String.hashCode
pub fn java_string_hash_code(s: &str) -> i32 {
    let mut h: i32 = 0;
    for unit in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(i32::from(unit));
    }
    h
}

/// The iteration order of a `java.util.HashMap<String, V>` created with `new HashMap<>()`
/// after `put`ting `keys` in order (a put of a present key changes nothing): the shared port of
/// `HashMap` (`blaze_util::java_hash_map`, tree bins included). The keys' `String.hashCode()` is
/// [`java_string_hash_code`]'s (UTF-16 units; an internal string's Latin-1 chars).
// PORT: java-hash-order.
// Java: java/util/HashMap.java HashMap.putVal
pub fn java_hash_map_order<K: AsRef<str> + Clone>(keys: &[K]) -> Vec<K> {
    let mut table: blaze_util::java_hash_map::JavaHashTable<
        blaze_util::java_hash_map::JavaStringKey,
        K,
    > = blaze_util::java_hash_map::JavaHashTable::new();
    for key in keys {
        let string_key = blaze_util::java_hash_map::JavaStringKey(key.as_ref().to_owned());
        if !table.contains_key(&string_key) {
            table.put(string_key, key.clone());
        }
    }
    table.iter().map(|(_, k)| k.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `nullIfNone` of `None` is null; of an int it is `Class.cast`'s crash, whose text is the
    /// line of record 2c0fefdd (r1-class-cast-v2/record.txt), case cast-starlark-int-to-artifact.
    #[test]
    fn null_if_none_casts_what_is_not_none() {
        assert!(null_if_none(Value::new_none(), ArtifactCast::Artifact).is_none());
        starlark::environment::Module::with_temp_heap(|module| {
            let one = module.heap().alloc(1);
            let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                null_if_none(one, ArtifactCast::Artifact)
            }))
            .unwrap_err();
            assert_eq!(
                crate::starlark_java_class::tests::panic_message(payload),
                "ClassCastException: Cannot cast net.starlark.java.eval.StarlarkInt$Int32 to \
                 com.google.devtools.build.lib.actions.Artifact"
            );
        });
    }

    #[test]
    fn java_string_hash_code_matches_java() {
        // "abc".hashCode() == 96354, "".hashCode() == 0.
        assert_eq!(java_string_hash_code("abc"), 96354);
        assert_eq!(java_string_hash_code(""), 0);
        // "no-remote".hashCode() (Java) == -724727342.
        assert_eq!(java_string_hash_code("no-remote"), -724727342);
        // The internal string of "é" is "\u00c3\u00a9": 0xC3 * 31 + 0xA9 (Java String.hashCode).
        let i = |s: &[u8]| blaze_util::string_encoding::latin1_decode(s).into_owned();
        assert_eq!(
            java_string_hash_code(&i("\u{e9}".as_bytes())),
            195 * 31 + 169
        );
        // "🐷" is F0 9F 90 B7; a raw byte FF is one char.
        assert_eq!(
            java_string_hash_code(&i("\u{1F437}".as_bytes())),
            ((0xF0 * 31 + 0x9F) * 31 + 0x90) * 31 + 0xB7
        );
        assert_eq!(java_string_hash_code(&i(b"\xff")), 0xFF);
    }

    #[test]
    fn java_hash_map_order_single_key() {
        assert_eq!(java_hash_map_order(&["local"]), vec!["local"]);
    }

    // The expected orders below are `new HashMap<String, String>()` key sets printed by the JDK
    // (OpenJDK, a `java` single-file program) after `put`ting the keys in the given order.

    /// Keys of one bucket keep their insertion order.
    #[test]
    fn java_hash_map_order_same_bucket_keeps_insertion_order() {
        assert_eq!(
            java_hash_map_order(&["no-remote-exec", "no-remote"]),
            vec!["no-remote-exec", "no-remote"]
        );
        assert_eq!(
            java_hash_map_order(&["no-remote", "no-remote-exec"]),
            vec!["no-remote", "no-remote-exec"]
        );
        assert_eq!(
            java_hash_map_order(&["no-sandbox", "no-asan"]),
            vec!["no-sandbox", "no-asan"]
        );
    }

    #[test]
    fn java_hash_map_order_different_buckets() {
        assert_eq!(
            java_hash_map_order(&["no-sandbox", "requires-network"]),
            vec!["requires-network", "no-sandbox"]
        );
    }

    #[test]
    fn java_hash_map_order_duplicate_keys() {
        assert_eq!(
            java_hash_map_order(&["no-remote-exec", "no-remote", "no-remote-exec"]),
            vec!["no-remote-exec", "no-remote"]
        );
    }

    /// More than 12 keys: the table is resized to 32 buckets.
    #[test]
    fn java_hash_map_order_after_resize() {
        assert_eq!(
            java_hash_map_order(&[
                "no-a", "no-b", "no-c", "no-d", "no-e", "no-f", "no-g", "no-h", "no-i", "no-j",
                "no-k", "no-l", "no-m", "no-n", "no-o", "no-p", "no-q",
            ]),
            vec![
                "no-c", "no-b", "no-a", "no-g", "no-f", "no-e", "no-d", "no-k", "no-j", "no-i",
                "no-h", "no-o", "no-n", "no-m", "no-l", "no-q", "no-p",
            ]
        );
        assert_eq!(
            java_hash_map_order(&[
                "requires-x",
                "no-cache",
                "supports-workers",
                "block-network",
                "no-remote",
                "local",
                "cpu:4",
                "no-sandbox",
                "disable-foo",
                "no-remote-exec",
                "requires-gpu",
                "no-remote-cache",
                "resources:x:1",
                "no-a",
            ]),
            vec![
                "requires-gpu",
                "no-sandbox",
                "supports-workers",
                "cpu:4",
                "no-a",
                "no-cache",
                "requires-x",
                "no-remote-cache",
                "local",
                "no-remote-exec",
                "block-network",
                "disable-foo",
                "resources:x:1",
                "no-remote",
            ]
        );
    }

    /// Nine keys of one bucket of the 16-bucket table: `treeifyBin` resizes instead of
    /// treeifying.
    #[test]
    fn java_hash_map_order_treeify_bin_resizes_small_table() {
        assert_eq!(
            java_hash_map_order(&[
                "no-17", "no-28", "no-39", "no-100", "no-111", "no-122", "no-133", "no-144",
                "no-155",
            ]),
            vec![
                "no-100", "no-111", "no-122", "no-133", "no-144", "no-155", "no-17", "no-28",
                "no-39",
            ]
        );
    }
}
