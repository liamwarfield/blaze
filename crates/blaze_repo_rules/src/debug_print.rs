//! `SkyValue.debugPrint` (the Java `toString` that `blaze dump --skyframe=value` prints) of the
//! repository and bzlmod values of this crate whose Java text is deterministic. See
//! `blaze_skyframe::dump::dump_values`.

use std::sync::Once;

use blaze_query_engine::java_concurrent_hash_map::{JavaHashCode, java_internal_string_hash_code};
use blaze_skyframe::dump::register_to_string;

use blaze_bzlmod_model::java_to_string::{
    abridged_module, java_list, java_map, module_extension_usage,
};

use crate::bzlmod::repo_mapping_entries::ModuleExtensionRepoMappingEntriesValue;
use crate::bzlmod::single_extension_usages::SingleExtensionUsagesValue;

/// Registers this crate's values' `debugPrint` (once per process).
pub fn register_debug_prints() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        register_to_string::<ModuleExtensionRepoMappingEntriesValue>(
            module_extension_repo_mapping_entries_value_to_string,
        );
        register_to_string::<SingleExtensionUsagesValue>(single_extension_usages_value_to_string);
        register_to_string::<crate::repository::repo_definition::RepoDefinitionValue>(
            repo_definition_value_to_string,
        );
        // Java: com/google/devtools/build/lib/bazel/repository/RepositoryOptions.java:421 RequireRepoExtensionMetadataMode.toString
        blaze_skyframe::dump::register_precomputed_to_string::<
            crate::precomputed::RequireRepoExtensionMetadataMode,
        >(|m| m.to_string());
    });
}

/// A record: `ModuleExtensionRepoMappingEntriesValue[entries={..}, entriesHashCode=..,
/// moduleKey=..]`. `entriesHashCode` is `builtEntries.hashCode()` (the function stores it):
/// `ImmutableMap.hashCode`, the sum over the entries of `key.hashCode() ^ value.hashCode()`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleExtensionRepoMappingEntriesValue.java:32 ModuleExtensionRepoMappingEntriesValue
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleExtensionRepoMappingEntriesFunction.java:79 ModuleExtensionRepoMappingEntriesFunction.compute
fn module_extension_repo_mapping_entries_value_to_string(
    value: &ModuleExtensionRepoMappingEntriesValue,
) -> String {
    let entries: Vec<String> = value
        .entries
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    let entries_hash_code = value.entries.iter().fold(0i32, |h, (k, v)| {
        h.wrapping_add(java_internal_string_hash_code(k) ^ v.java_hash_code())
    });
    format!(
        "ModuleExtensionRepoMappingEntriesValue[entries={{{}}}, entriesHashCode={}, \
         moduleKey={}]",
        entries.join(", "),
        entries_hash_code,
        value.module_key
    )
}

/// An AutoValue: `SingleExtensionUsagesValue{extensionUsages={..}, extensionUniqueName=..,
/// abridgedModules=[..], repoMappings={..}, repoOverrides={..}}`; `RepositoryMapping.toString`
/// is `RepositoryMapping{entries=%s, contextRepo=%s}`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/SingleExtensionUsagesValue.java SingleExtensionUsagesValue
// Java: com/google/devtools/build/lib/cmdline/RepositoryMapping.java:78 RepositoryMapping.toString
fn single_extension_usages_value_to_string(v: &SingleExtensionUsagesValue) -> String {
    format!(
        "SingleExtensionUsagesValue{{extensionUsages={}, extensionUniqueName={}, \
         abridgedModules={}, repoMappings={}, repoOverrides={}}}",
        java_map(
            v.extension_usages
                .iter()
                .map(|(k, u)| (k.to_string(), module_extension_usage(u)))
        ),
        v.extension_unique_name,
        java_list(v.abridged_modules.iter().map(abridged_module)),
        java_map(v.repo_mappings.iter().map(|(k, m)| {
            (
                k.to_string(),
                format!(
                    "RepositoryMapping{{entries={}, contextRepo={}}}",
                    java_map(m.entries().iter().map(|(n, r)| (n.clone(), r.to_string()))),
                    m.context_repo()
                ),
            )
        })),
        java_map(
            v.repo_overrides
                .iter()
                .map(|(k, r)| (k.clone(), r.to_string()))
        )
    )
}

/// The records of `RepoDefinitionValue`: `NotFound[]`, `RepoOverride[repoPath=..]`,
/// `Found[repoDefinition=RepoDefinition[repoRule=RepoRule[..], attrValues=.., name=..,
/// originalName=..]]`.
// Java: com/google/devtools/build/lib/bazel/repository/RepoDefinitionValue.java:52 RepoDefinitionValue
// Java: com/google/devtools/build/lib/bazel/repository/RepoDefinition.java:31 RepoDefinition
fn repo_definition_value_to_string(
    v: &crate::repository::repo_definition::RepoDefinitionValue,
) -> String {
    use crate::repository::repo_definition::RepoDefinitionValue as V;
    match v {
        V::NotFound => "NotFound[]".to_owned(),
        // Path.toString().
        V::RepoOverride(path) => format!("RepoOverride[repoPath={}]", path.get_path_string()),
        V::Found(d) => format!(
            "Found[repoDefinition=RepoDefinition[repoRule={}, attrValues={}, name={}, \
             originalName={}]]",
            repo_rule_to_string(&d.repo_rule),
            blaze_bzlmod_model::java_to_string::attribute_values(&d.attr_values),
            d.name,
            d.original_name.as_deref().unwrap_or("null")
        ),
    }
}

/// The record `RepoRule[id=.., transitiveBzlDigest=.., recordedRepoMappingEntries=.., impl=..,
/// doc=.., attributes=[..], attributeIndices={..}, local=.., configure=.., remotable=..,
/// environ=[..]]`.
// Java: com/google/devtools/build/lib/bazel/repository/RepoRule.java:54 RepoRule
fn repo_rule_to_string(r: &crate::repository::repo_rule::RepoRule) -> String {
    use blaze_bzlmod_model::java_to_string::{java_list, java_map, java_optional};
    // ImmutableTable.toString(): rowMap(), the rows by first appearance.
    let mut rows: indexmap::IndexMap<String, Vec<(String, String)>> = indexmap::IndexMap::new();
    for (from, apparent, canonical) in &r.recorded_repo_mapping_entries {
        rows.entry(from.to_string())
            .or_default()
            .push((apparent.clone(), canonical.to_string()));
    }
    let entries = java_map(
        rows.into_iter()
            .map(|(from, cells)| (from, java_map(cells))),
    );
    format!(
        "RepoRule[id={}, transitiveBzlDigest={}, recordedRepoMappingEntries={}, impl={}, doc={}, \
         attributes={}, attributeIndices={}, local={}, configure={}, remotable={}, environ={}]",
        r.id,
        byte_string_to_string(&r.transitive_bzl_digest),
        entries,
        starlark_function_to_string(r.get_impl().value()),
        java_optional(r.doc.clone()),
        java_list(r.attributes.iter().map(|a| a.to_string())),
        java_map(
            r.attribute_indices
                .iter()
                .map(|(k, i)| (k.clone(), i.to_string()))
        ),
        r.local,
        r.configure,
        r.remotable,
        java_list(r.environ.iter().cloned())
    )
}

/// `ByteString.toString()`: `<ByteString@<identity hash> size=<n> contents="<escaped>">`, the
/// contents escaped by `TextFormatEscaper.escapeBytes` and, above 50 bytes, cut to 47 and
/// followed by `...`. The identity hash is Java's per object and per run; Blaze derives it from
/// the bytes' address (PORT: java-identity-hash, `blaze_util::java_class::identity_hash_code`).
// Java: com/google/protobuf/ByteString.java ByteString.toString
fn byte_string_to_string(bytes: &[u8]) -> String {
    let identity_hash = blaze_util::java_class::identity_hash_code(bytes) as u32;
    let contents = if bytes.len() <= 50 {
        blaze_protos::text_format::escape_bytes(bytes)
    } else {
        format!(
            "{}...",
            blaze_protos::text_format::escape_bytes(&bytes[..47])
        )
    };
    format!(
        "<ByteString@{identity_hash:x} size={} contents=\"{contents}\">",
        bytes.len()
    )
}

/// `StarlarkFunction.toString()`: the name and the parameter names, `name(a, b)`.
// Java: net/starlark/java/eval/StarlarkFunction.java:238 StarlarkFunction.toString
fn starlark_function_to_string(f: starlark::values::Value<'_>) -> String {
    let (Some(name), Some(params)) = (
        starlark::eval::DefModule::def_name(f),
        starlark::eval::DefModule::def_parameters(f),
    ) else {
        // A builtin (`implementation = print`): BuiltinFunction.toString is its method name.
        // Java: net/starlark/java/eval/BuiltinFunction.java:206 BuiltinFunction.toString
        if f.get_type() == "builtin_function_or_method" {
            return f.callable_name();
        }
        // Another callable (a provider, a rule, a repository rule, a macro, a subrule): its
        // class's own toString, as for a module extension's implementation
        // (starlark/repository_module.rs, module_extension_java_to_string).
        if let Some(s) = blaze_packages::starlark_defs::attr_module::java_to_string_of_value(f)
            .or_else(|| blaze_starlark::java_object::java_to_string(f))
        {
            return s;
        }
        blaze_util::unported!(
            "StarlarkCallable.toString",
            "a repository rule implementation that is not a function: {}",
            f
        );
    };
    format!(
        "{name}({})",
        params
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    )
}
