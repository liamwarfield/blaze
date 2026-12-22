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
        register_to_string::<crate::bzlmod::bazel_fetch_all_function::BazelFetchAllValue>(
            bazel_fetch_all_value_to_string,
        );
        register_to_string::<crate::repository::directory_tree_digest::DirectoryTreeDigestValue>(
            directory_tree_digest_value_to_string,
        );
        register_to_string::<crate::bzlmod::vendor_file_function::VendorFileValue>(
            vendor_file_value_to_string,
        );
        register_to_string::<crate::repository::repo_definition::RepoDefinitionValue>(
            repo_definition_value_to_string,
        );
        // Java: com/google/devtools/build/lib/bazel/repository/RepositoryOptions.java:421 RequireRepoExtensionMetadataMode.toString
        blaze_skyframe::dump::register_precomputed_to_string::<
            crate::precomputed::RequireRepoExtensionMetadataMode,
        >(|m| m.to_string());
    });
}

/// A record: `BazelFetchAllValue[reposToVendor=[@@a, @@b]]` (`RepositoryName.toString` is
/// `getNameWithAt`, the canonical `@@` form).
// Java: com/google/devtools/build/lib/bazel/bzlmod/BazelFetchAllValue.java:34 BazelFetchAllValue
// Java: com/google/devtools/build/lib/cmdline/RepositoryName.java:354 RepositoryName.toString
fn bazel_fetch_all_value_to_string(
    v: &crate::bzlmod::bazel_fetch_all_function::BazelFetchAllValue,
) -> String {
    format!(
        "BazelFetchAllValue[reposToVendor={}]",
        java_list(v.repos_to_vendor.iter().map(|r| r.to_string()))
    )
}

/// A record: `DirectoryTreeDigestValue[hexDigest=..]`.
// Java: com/google/devtools/build/lib/skyframe/DirectoryTreeDigestValue.java:28 DirectoryTreeDigestValue
fn directory_tree_digest_value_to_string(
    v: &crate::repository::directory_tree_digest::DirectoryTreeDigestValue,
) -> String {
    format!("DirectoryTreeDigestValue[hexDigest={}]", v.hex_digest)
}

/// A record: `VendorFileValue[ignoredRepos=[..], pinnedRepos=[..]]`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/VendorFileValue.java:27 VendorFileValue
fn vendor_file_value_to_string(v: &crate::bzlmod::vendor_file_function::VendorFileValue) -> String {
    format!(
        "VendorFileValue[ignoredRepos={}, pinnedRepos={}]",
        java_list(v.ignored_repos().iter().map(|r| r.to_string())),
        java_list(v.pinned_repos().iter().map(|r| r.to_string()))
    )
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
        // (starlark/repository_module.rs, module_extension_java_to_string). Oracle:
        // `impl=rule(...)`, `impl=<provider>`, `impl=print`
        // (~/.cache/blaze/work/server-5/lba/oracle.dump:476, :545, :548).
        return blaze_packages::starlark_defs::attr_module::java_object_to_string(f);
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

#[cfg(test)]
mod tests {
    use starlark::values::Heap;

    use super::starlark_function_to_string;

    fn repo(name: &str) -> blaze_cmdline::RepositoryName {
        blaze_cmdline::RepositoryName::create(name).unwrap()
    }

    // PORT: no Java counterpart (Java's records print themselves): the record form
    // `Name[component=value, ...]` with the components in declaration order.

    /// BazelFetchAllValue.java:34.
    #[test]
    fn bazel_fetch_all_value_prints_as_a_record() {
        let v = crate::bzlmod::bazel_fetch_all_function::BazelFetchAllValue {
            repos_to_vendor: vec![repo("a"), repo("b")],
        };
        assert_eq!(
            super::bazel_fetch_all_value_to_string(&v),
            "BazelFetchAllValue[reposToVendor=[@@a, @@b]]"
        );
    }

    /// DirectoryTreeDigestValue.java:28.
    #[test]
    fn directory_tree_digest_value_prints_as_a_record() {
        let v = crate::repository::directory_tree_digest::DirectoryTreeDigestValue {
            hex_digest: "0a1b".to_owned(),
        };
        assert_eq!(
            super::directory_tree_digest_value_to_string(&v),
            "DirectoryTreeDigestValue[hexDigest=0a1b]"
        );
    }

    /// VendorFileValue.java:27.
    #[test]
    fn vendor_file_value_prints_as_a_record() {
        let v =
            crate::bzlmod::vendor_file_function::VendorFileValue::create(vec![repo("i")], vec![]);
        assert_eq!(
            super::vendor_file_value_to_string(&v),
            "VendorFileValue[ignoredRepos=[@@i], pinnedRepos=[]]"
        );
    }

    // The oracle's `impl=print` (~/.cache/blaze/work/server-5/lba/oracle.dump:548) and a
    // callable without a toString port, which prints its repr (java_object_to_string).
    #[test]
    fn repo_rule_implementation_that_is_not_a_def() {
        let globals = starlark::environment::Globals::extended_by(&[
            starlark::environment::LibraryExtension::Print,
        ]);
        let print = globals
            .iter()
            .find(|(name, _)| *name == "print")
            .map(|(_, v)| v.to_value())
            .expect("print is a standard global");
        assert_eq!(starlark_function_to_string(print), "print");
        Heap::temp(|heap| {
            let list = heap.alloc(vec![1]);
            assert_eq!(starlark_function_to_string(list), "[1]");
        });
    }
}
