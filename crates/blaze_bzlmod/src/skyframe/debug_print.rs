//! `SkyValue.debugPrint` (the Java `toString` that `blaze dump --skyframe=value` prints) of the
//! bzlmod values whose Java text is deterministic. See `blaze_skyframe::dump::dump_values`.
//!
//! The `MODULE_FILE` value of a module from a registry, `BAZEL_MODULE_RESOLUTION` and `REGISTRY`
//! print the registry's identity hash code (`InterimModule.registry`; see
//! `java_to_string::interim_module`).

use std::sync::Once;

use blaze_bzlmod_model::java_to_string::{
    bazel_lock_file_value, facts, interim_module, java_list, java_map, java_optional,
    module_override, repo_spec, with_factors,
};
use blaze_bzlmod_model::lockfile::BazelLockFileValue;
use blaze_bzlmod_model::module::ModuleOverride;
use blaze_bzlmod_model::resolution::LockfileMode;
use blaze_bzlmod_model::resolution::{BazelCompatibilityMode, CheckDirectDepsMode};
use blaze_skyframe::dump::{register_precomputed_to_string, register_to_string};
use blaze_vfs::PathFragment;
use indexmap::IndexMap;

use super::keys::{ModuleFileValue, RepoSpecValue, SingleExtensionValue};

/// Registers the bzlmod values' `debugPrint` (once per process).
pub fn register_debug_prints() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        register_to_string::<RepoSpecValue>(repo_spec_value_to_string);
        register_to_string::<SingleExtensionValue>(single_extension_value_to_string);
        register_to_string::<BazelLockFileValue>(bazel_lock_file_value);
        register_to_string::<ModuleFileValue>(module_file_value_to_string);
        register_to_string::<blaze_bzlmod_model::dep_graph::BazelDepGraphValue>(
            blaze_bzlmod_model::java_to_string::bazel_dep_graph_value,
        );
        register_to_string::<blaze_bzlmod_model::resolution::BazelModuleResolutionValue>(
            blaze_bzlmod_model::java_to_string::bazel_module_resolution_value,
        );
        // The record's toString: `YankedVersionsValue[yankedVersions=Optional[{1.0=reason}]]`.
        // Java: com/google/devtools/build/lib/bazel/bzlmod/YankedVersionsValue.java:29 YankedVersionsValue
        register_to_string::<blaze_bzlmod_model::YankedVersionsValue>(|v| {
            format!(
                "YankedVersionsValue[yankedVersions={}]",
                java_optional(v.yanked_versions.as_ref().map(|m| {
                    java_map(
                        m.iter()
                            .map(|(version, reason)| (version.to_string(), reason.clone())),
                    )
                }))
            )
        });
        // The REGISTRY value: an IndexRegistry, which does not override toString
        // (Object.toString: the identity hash code, as in `interim_module`; PORT:
        // java-identity-hash, blaze_util::java_class::identity_hash_code).
        // Java: com/google/devtools/build/lib/bazel/bzlmod/IndexRegistry.java IndexRegistry
        register_to_string::<std::sync::Arc<dyn blaze_bzlmod_model::Registry>>(|r| {
            blaze_util::java_class::object_to_string(
                "com.google.devtools.build.lib.bazel.bzlmod.IndexRegistry",
                blaze_util::java_class::identity_hash_code(&**r),
            )
        });
        // The values of this crate's precomputed variables (`<BuildVariable ...>`).
        // Java: java/lang/Enum.java Enum.toString
        register_precomputed_to_string::<LockfileMode>(|m| {
            match m {
                LockfileMode::Off => "OFF",
                LockfileMode::Update => "UPDATE",
                LockfileMode::Refresh => "REFRESH",
                LockfileMode::Error => "ERROR",
            }
            .to_owned()
        });
        // The enum constants' names (`Enum.toString`).
        register_precomputed_to_string::<CheckDirectDepsMode>(|m| {
            match m {
                CheckDirectDepsMode::Off => "OFF",
                CheckDirectDepsMode::Warning => "WARNING",
                CheckDirectDepsMode::Error => "ERROR",
            }
            .to_owned()
        });
        register_precomputed_to_string::<BazelCompatibilityMode>(|m| {
            match m {
                BazelCompatibilityMode::Error => "ERROR",
                BazelCompatibilityMode::Warning => "WARNING",
                BazelCompatibilityMode::Off => "OFF",
            }
            .to_owned()
        });
        register_precomputed_to_string::<IndexMap<String, ModuleOverride>>(|m| {
            java_map(m.iter().map(|(k, o)| (k.clone(), module_override(o))))
        });
        // `ImmutableMap<String, PathFragment>` (INJECTED_REPOSITORIES; REPOSITORY_OVERRIDES of
        // blaze_repo_rules has the same Java and Rust types).
        register_precomputed_to_string::<IndexMap<String, PathFragment>>(|m| {
            java_map(m.iter().map(|(k, p)| (k.clone(), p.to_string())))
        });
    });
}

/// A record: `RepoSpecValue[repoSpec=.., registryFileHashes={..}]`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/RepoSpecValue.java:28 RepoSpecValue
fn repo_spec_value_to_string(v: &RepoSpecValue) -> String {
    format!(
        "RepoSpecValue[repoSpec={}, registryFileHashes={}]",
        repo_spec(&v.repo_spec),
        java_map(
            v.registry_file_hashes
                .iter()
                .map(|(k, c)| (k.clone(), java_optional(c.as_ref().map(|c| c.to_string()))))
        )
    )
}

/// A record: `SingleExtensionValue[generatedRepoSpecs={..}, canonicalRepoNameToInternalNames={..},
/// lockFileInfo=Optional.., fixup=Optional.., facts=.., factsVersion=..]` (the value of both
/// SINGLE_EXTENSION and SINGLE_EXTENSION_EVAL).
// Java: com/google/devtools/build/lib/bazel/bzlmod/SingleExtensionValue.java:48 SingleExtensionValue
fn single_extension_value_to_string(v: &SingleExtensionValue) -> String {
    format!(
        "SingleExtensionValue[generatedRepoSpecs={}, canonicalRepoNameToInternalNames={}, \
         lockFileInfo={}, fixup={}, facts={}, factsVersion={}]",
        java_map(
            v.generated_repo_specs
                .iter()
                .map(|(k, s)| (k.clone(), repo_spec(s)))
        ),
        java_map(
            v.canonical_repo_name_to_internal_names
                .iter()
                .map(|(k, n)| (k.to_string(), n.clone()))
        ),
        java_optional(v.lock_file_info.as_ref().map(with_factors)),
        java_optional(v.fixup.as_ref().map(root_module_file_fixup)),
        facts(&v.facts),
        v.facts_version
    )
}

/// A record: `RootModuleFileFixup[moduleFilePathToBuildozerCommands={path=[cmd, ..], ..},
/// usage=ModuleExtensionUsage{..}, warning=<Event.toString>]` (the multimap prints each key with
/// the list of its values).
// Java: com/google/devtools/build/lib/bazel/bzlmod/RootModuleFileFixup.java:33 RootModuleFileFixup
fn root_module_file_fixup(f: &super::keys::RootModuleFileFixup) -> String {
    format!(
        "RootModuleFileFixup[moduleFilePathToBuildozerCommands={}, usage={}, warning={}]",
        java_map(
            f.module_file_path_to_buildozer_commands
                .iter()
                .map(|(path, commands)| (path.to_string(), java_list(commands.iter().cloned())))
        ),
        blaze_bzlmod_model::java_to_string::module_extension_usage(&f.usage),
        f.warning
    )
}

/// `RootModuleFileValue[module=.., overrides={..}, nonRegistryOverrideCanonicalRepoToModuleName={..},
/// nonRegistryOverrideModuleToRepoName={..}, moduleFilePaths=[..]]`; a non-root module's value
/// prints its registry's identity hash code (see the module docs).
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleFileValue.java:68 ModuleFileValue.RootModuleFileValue
fn module_file_value_to_string(v: &ModuleFileValue) -> String {
    match v {
        ModuleFileValue::Root(r) => format!(
            "RootModuleFileValue[module={}, overrides={}, \
             nonRegistryOverrideCanonicalRepoToModuleName={}, \
             nonRegistryOverrideModuleToRepoName={}, moduleFilePaths={}]",
            interim_module(&r.module),
            java_map(
                r.overrides
                    .iter()
                    .map(|(k, o)| (k.clone(), module_override(o)))
            ),
            java_map(
                r.non_registry_override_canonical_repo_to_module_name
                    .iter()
                    .map(|(k, n)| (k.to_string(), n.clone()))
            ),
            java_map(
                r.non_registry_override_module_to_repo_name
                    .iter()
                    .map(|(k, n)| (k.clone(), n.clone()))
            ),
            java_list(r.module_file_paths.iter().map(|p| p.to_string()))
        ),
        // A record: `NonRootModuleFileValue[module=.., registryFileHashes={..}]`; a module from a
        // registry prints the registry's identity hash code (see `interim_module`).
        // Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleFileValue.java:50 ModuleFileValue.NonRootModuleFileValue
        ModuleFileValue::NonRoot(n) => format!(
            "NonRootModuleFileValue[module={}, registryFileHashes={}]",
            interim_module(&n.module),
            java_map(
                n.registry_file_hashes
                    .iter()
                    .map(|(k, c)| (k.clone(), java_optional(c.as_ref().map(|c| c.to_string()))))
            )
        ),
    }
}
