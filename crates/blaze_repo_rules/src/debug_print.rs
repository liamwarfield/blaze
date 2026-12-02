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
