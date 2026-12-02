//! `SkyValue.debugPrint` (the Java `toString` that `blaze dump --skyframe=value` prints) of the
//! loading values whose Java text is deterministic. See `blaze_skyframe::dump::dump_values`.
//!
//! Not registered here, because Java prints an identity hash code (`Object.toString`):
//! - `PACKAGE_LOOKUP` (`SuccessfulPackageLookupValue`, `NoBuildFilePackageLookupValue`,
//!   `DeletedPackageLookupValue` do not override `toString`);
//! - `BZL_LOAD`, `BZL_COMPILE`, `STARLARK_BUILTINS`, `GLOBS`, `REPO_PACKAGE_ARGS`,
//!   `DIRECTORY_LISTING` (no `toString` of their own).
//!

use std::sync::Once;

use blaze_skyframe::dump::{register_precomputed_to_string, register_to_string};

use crate::actions::{FileStateValue, FileValue};
use crate::containing_package_lookup::ContainingPackageLookupValue;
use crate::directory_listing::DirectoryListingStateValue;
use crate::ignored_subdirectories::IgnoredSubdirectoriesValue;
use crate::local_repository_lookup::LocalRepositoryLookupValue;
use crate::package_function::PackageValue;
use crate::project_function::ProjectFilesLookupValue;
use crate::repo_file::RepoFileValue;
use crate::repos::{RepositoryDirectoryValue, RepositoryMappingValue};

/// Registers the loading values' `debugPrint` (once per process).
pub fn register_debug_prints() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        register_to_string::<PackageValue>(package_value_to_string);
        register_to_string::<LocalRepositoryLookupValue>(local_repository_lookup_value_to_string);
        register_to_string::<ContainingPackageLookupValue>(
            containing_package_lookup_value_to_string,
        );
        register_to_string::<DirectoryListingStateValue>(directory_listing_state_value_to_string);
        register_to_string::<IgnoredSubdirectoriesValue>(ignored_subdirectories_value_to_string);
        register_to_string::<FileStateValue>(file_state_value_to_string);
        register_to_string::<FileValue>(file_value_to_string);
        register_to_string::<RepositoryDirectoryValue>(repository_directory_value_to_string);
        register_to_string::<ProjectFilesLookupValue>(project_files_lookup_value_to_string);
        register_to_string::<RepositoryMappingValue>(repository_mapping_value_to_string);
        register_to_string::<RepoFileValue>(repo_file_value_to_string);
        // The values of this crate's precomputed variables (`<BuildVariable ...>`).
        // Java: com/google/devtools/build/lib/packages/RuleVisibility.java:101 RuleVisibility.PRIVATE.toString
        register_precomputed_to_string::<blaze_packages::package::RuleVisibility>(|v| {
            v.to_string()
        });
        // Java: java/lang/Enum.java Enum.toString
        register_precomputed_to_string::<blaze_packages::package::ConfigSettingVisibilityPolicy>(
            |p| {
                use blaze_packages::package::ConfigSettingVisibilityPolicy as P;
                match p {
                    P::LegacyOff => "LEGACY_OFF",
                    P::DefaultPublic => "DEFAULT_PUBLIC",
                    P::DefaultStandard => "DEFAULT_STANDARD",
                }
                .to_owned()
            },
        );
        // Java: com/google/devtools/build/lib/pkgcache/PathPackageLocator.java:132 PathPackageLocator.toString
        register_precomputed_to_string::<crate::pkgcache::PathPackageLocator>(|l| l.to_string());
        // Java: com/google/devtools/build/lib/pkgcache/PackageOptions.java:340 PackageOptions.LazyMacroExpansionPackagesSet.toString
        register_precomputed_to_string::<crate::precomputed::LazyMacroExpansionPackages>(|p| {
            use crate::precomputed::LazyMacroExpansionPackages as L;
            match p {
                L::Set(ids) => format!(
                    "LazyMacroExpansionPackages[[{}]]",
                    ids.iter()
                        .map(|id| id.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                // ALL is an anonymous class without toString: an identity hash code.
                L::All => blaze_util::unported!(
                    "LazyMacroExpansionPackages.ALL.toString",
                    "Object.toString (an identity hash code)"
                ),
            }
        });
    });
}

// Java: com/google/devtools/build/lib/skyframe/PackageValue.java:56 PackageValue.toString
fn package_value_to_string(value: &PackageValue) -> String {
    format!("<PackageValue name={}>", value.get_package().get_name())
}

// Java: com/google/devtools/build/lib/skyframe/LocalRepositoryLookupValue.java:126 LocalRepositoryLookupValue.MainRepositoryLookupValue.toString
// Java: com/google/devtools/build/lib/skyframe/LocalRepositoryLookupValue.java:169 LocalRepositoryLookupValue.SuccessfulLocalRepositoryLookupValue.toString
// Java: com/google/devtools/build/lib/skyframe/LocalRepositoryLookupValue.java:209 LocalRepositoryLookupValue.NotFoundLocalRepositoryLookupValue.toString
fn local_repository_lookup_value_to_string(value: &LocalRepositoryLookupValue) -> String {
    match value {
        LocalRepositoryLookupValue::MainRepository => "MainRepositoryLookupValue".to_owned(),
        LocalRepositoryLookupValue::Successful {
            repository_name, ..
        } => format!("SuccessfulLocalRepositoryLookupValue({repository_name})"),
        LocalRepositoryLookupValue::NotFound => "NotFoundLocalRepositoryLookupValue".to_owned(),
    }
}

// Java: com/google/devtools/build/lib/skyframe/ContainingPackageLookupValue.java:174 ContainingPackageLookupValue.NoContainingPackage.toString
// Java: com/google/devtools/build/lib/skyframe/ContainingPackageLookupValue.java:228 ContainingPackageLookupValue.ContainingPackage.toString
fn containing_package_lookup_value_to_string(value: &ContainingPackageLookupValue) -> String {
    match value {
        // getClass().getName(): the binary name of the nested class.
        ContainingPackageLookupValue::NoContainingPackage { .. } => {
            "com.google.devtools.build.lib.skyframe.ContainingPackageLookupValue$NoContainingPackage"
                .to_owned()
        }
        // MoreObjects.toStringHelper(this): the simple class name.
        ContainingPackageLookupValue::ContainingPackage {
            containing_package,
            containing_package_root,
        } => format!(
            "ContainingPackage{{containingPackage={containing_package}, \
             containingPackageRoot={containing_package_root}}}"
        ),
    }
}

// Java: com/google/devtools/build/lib/skyframe/DirectoryListingStateValue.java:110 DirectoryListingStateValue.toString
fn directory_listing_state_value_to_string(value: &DirectoryListingStateValue) -> String {
    // Iterables.toString: "[" + elements joined by ", " + "]".
    let dirents: Vec<String> = value.get_dirents().iter().map(|d| d.to_string()).collect();
    format!(
        "DirectoryListingStateValue{{dirents=[{}]}}",
        dirents.join(", ")
    )
}

// Java: com/google/devtools/build/lib/skyframe/IgnoredSubdirectoriesValue.java:82 IgnoredSubdirectoriesValue.toString
fn ignored_subdirectories_value_to_string(value: &IgnoredSubdirectoriesValue) -> String {
    // Java: com/google/devtools/build/lib/cmdline/IgnoredSubdirectories.java:205 IgnoredSubdirectories.toString
    format!("{:?}", value.as_ignored_subdirectories())
}

/// The Java `toString` of a [`FileStateValue`], failing loudly where Java's text holds a
/// `FileArtifactValue` text that is not ported.
// Java: com/google/devtools/build/lib/actions/FileStateValue.java:294 FileStateValue.toString
fn file_state_value_to_string(value: &FileStateValue) -> String {
    match value {
        // Java: com/google/devtools/build/lib/actions/FileStateValue.java:505 RegularFileStateValueWithMetadata.toString
        FileStateValue::RegularFileWithMetadata(_) => blaze_util::unported!(
            "FileStateValue.RegularFileStateValueWithMetadata.toString",
            "the toString of the FileArtifactValue"
        ),
        // The other variants' Display is Java's toString (prettyPrint, or toStringHelper for
        // RegularFileStateValueWithDigest and RegularFileStateValueWithContentsProxy).
        _ => value.to_string(),
    }
}

// Java: com/google/devtools/build/lib/actions/FileValue.java:226 FileValue
fn file_value_to_string(value: &FileValue) -> String {
    // Every variant prints its real FileStateValue; check it as file_state_value_to_string does.
    file_state_value_to_string(value.real_file_state_value());
    value.to_string()
}

/// Records: `Success[root=..., excludeFromVendoring=...]`, `Failure[errorMsg=...]`.
// Java: com/google/devtools/build/lib/rules/repository/RepositoryDirectoryValue.java:59 RepositoryDirectoryValue.Success
// Java: com/google/devtools/build/lib/rules/repository/RepositoryDirectoryValue.java:68 RepositoryDirectoryValue.Failure
fn repository_directory_value_to_string(value: &RepositoryDirectoryValue) -> String {
    match value {
        RepositoryDirectoryValue::Success {
            root,
            exclude_from_vendoring,
        } => format!("Success[root={root}, excludeFromVendoring={exclude_from_vendoring}]"),
        RepositoryDirectoryValue::Failure { error_msg } => format!("Failure[errorMsg={error_msg}]"),
    }
}

/// `Object.toString` (the class does not override it) with the class's own `hashCode`:
/// `Objects.hashCode(projectFiles)`, the list hash of the labels' `hashCode`s.
// Java: com/google/devtools/build/lib/skyframe/ProjectFilesLookupValue.java:89 ProjectFilesLookupValue.hashCode
fn project_files_lookup_value_to_string(value: &ProjectFilesLookupValue) -> String {
    use blaze_query_engine::java_concurrent_hash_map::JavaHashCode;
    // List.hashCode: 31 * h + e.hashCode(), starting at 1.
    let hash = value.get_project_files().iter().fold(1i32, |h, label| {
        h.wrapping_mul(31).wrapping_add(label.java_hash_code())
    });
    format!(
        "com.google.devtools.build.lib.skyframe.ProjectFilesLookupValue@{:x}",
        hash as u32
    )
}

/// A record: `RepositoryMappingValue[repositoryMapping=..., associatedModuleName=Optional[..],
/// associatedModuleVersion=Optional[..]]`; `RepositoryMapping.toString` is
/// `RepositoryMapping{entries=%s, contextRepo=%s}`.
// Java: com/google/devtools/build/lib/skyframe/RepositoryMappingValue.java:47 RepositoryMappingValue
// Java: com/google/devtools/build/lib/cmdline/RepositoryMapping.java:78 RepositoryMapping.toString
fn repository_mapping_value_to_string(value: &RepositoryMappingValue) -> String {
    let mapping = match value.repository_mapping() {
        None => "null".to_owned(),
        Some(m) => {
            let entries: Vec<String> = m
                .entries()
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            format!(
                "RepositoryMapping{{entries={{{}}}, contextRepo={}}}",
                entries.join(", "),
                m.context_repo()
            )
        }
    };
    // Optional.toString; Version.toString is the normalized version.
    let optional = |v: Option<&str>| match v {
        Some(v) => format!("Optional[{v}]"),
        None => "Optional.empty".to_owned(),
    };
    format!(
        "RepositoryMappingValue[repositoryMapping={mapping}, associatedModuleName={}, \
         associatedModuleVersion={}]",
        optional(value.associated_module_name()),
        optional(value.associated_module_version())
    )
}

/// A record: `RepoFileValue[packageArgsMap={..}, ignoredDirectories=[..]]`. The map's values
/// are the Starlark values of `repo(**kwargs)`, printed with their Java `toString`.
// Java: com/google/devtools/build/lib/skyframe/RepoFileValue.java:29 RepoFileValue
fn repo_file_value_to_string(value: &RepoFileValue) -> String {
    let mut entries: Vec<String> = Vec::new();
    if let Some(map) = value.package_args_map() {
        let dict = starlark::values::dict::DictRef::from_value(map.value())
            .expect("the package args are a dict");
        for (k, v) in dict.iter() {
            entries.push(format!(
                "{}={}",
                k.unpack_str().expect("a string key"),
                java_to_string_of_starlark_value(v)
            ));
        }
    }
    format!(
        "RepoFileValue[packageArgsMap={{{}}}, ignoredDirectories=[{}]]",
        entries.join(", "),
        value.ignored_directories().join(", ")
    )
}

/// `Object.toString` of a Starlark value held in a Java collection: a `String` itself, a
/// `Boolean` as `true`/`false`, `StarlarkInt` in decimal, `None` as `None`, and the containers
/// (`StarlarkList`, `Tuple`, `Dict`), whose `toString` is `Starlark.repr`.
fn java_to_string_of_starlark_value(v: starlark::values::Value) -> String {
    if let Some(s) = v.unpack_str() {
        s.to_owned()
    } else if let Some(b) = v.unpack_bool() {
        b.to_string()
    } else if v.is_none() {
        "None".to_owned()
    } else if matches!(v.get_type(), "int" | "list" | "tuple" | "dict") {
        v.to_repr()
    } else {
        blaze_util::unported!(
            "Object.toString",
            "a package argument of type {} in RepoFileValue",
            v.get_type()
        )
    }
}
