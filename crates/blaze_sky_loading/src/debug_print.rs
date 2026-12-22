//! `SkyValue.debugPrint` (the Java `toString` that `blaze dump --skyframe=value` prints) of the
//! loading values. See `blaze_skyframe::dump::dump_values`.
//!
//! A value whose Java class has no `toString` of its own prints `Object.toString`: the class
//! name and the hash code, which is the identity hash code unless the class overrides
//! `hashCode` (PORT: java-identity-hash for those).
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
        register_to_string::<crate::package_lookup::PackageLookupValue>(|v| {
            identity_to_string(package_lookup_value_class(v), v)
        });
        register_to_string::<crate::directory_listing::DirectoryListingValue>(|v| {
            use crate::directory_listing::DirectoryListingValue as D;
            let class = match v {
                D::Regular(_) => "com.google.devtools.build.lib.skyframe.DirectoryListingValue$RegularDirectoryListingValue",
                D::DifferentRealPath { .. } => "com.google.devtools.build.lib.skyframe.DirectoryListingValue$DifferentRealPathDirectoryListingValue",
            };
            identity_to_string(class, v)
        });
        register_to_string::<crate::bzl_load::BzlLoadValue>(|v| {
            identity_to_string("com.google.devtools.build.lib.skyframe.BzlLoadValue", v)
        });
        register_to_string::<crate::starlark_builtins::StarlarkBuiltinsValue>(|v| {
            identity_to_string("com.google.devtools.build.lib.skyframe.StarlarkBuiltinsValue", v)
        });
        register_to_string::<crate::target_pattern_function::TargetPatternValue>(|v| {
            identity_to_string("com.google.devtools.build.lib.skyframe.TargetPatternValue", v)
        });
        register_to_string::<crate::globs::GlobsValue>(globs_value_to_string);
        register_to_string::<crate::repo_file::RepoPackageArgsValue>(|v| {
            repo_package_args_value_to_string(v)
        });
        register_to_string::<RepositoryMappingValue>(repository_mapping_value_to_string);
        register_to_string::<RepoFileValue>(repo_file_value_to_string);
        // The query values (SkyQuery, genquery and the loading-phase traversals).
        register_to_string::<crate::prepare_deps::CollectPackagesUnderDirectoryValue>(
            collect_packages_under_directory_value_to_string,
        );
        register_to_string::<crate::transitive_traversal::TransitiveTraversalValue>(|v| {
            transitive_traversal_value_to_string(v.get_kind(), v.get_error_message(), v.get_providers())
        });
        // The singletons: Java's one INSTANCE prints one identity hash for every node.
        register_to_string::<crate::prepare_deps::CollectTargetsInPackageValue>(|_| {
            collect_targets_in_package_value_to_string()
        });
        register_to_string::<crate::prepare_deps::PrepareDepsOfTargetsUnderDirectoryValue>(|_| {
            prepare_deps_of_targets_under_directory_value_to_string()
        });
        // Object.toString with the class's own hashCode, 42.
        // Java: com/google/devtools/build/lib/skyframe/PrepareDepsOfPatternValue.java:60 PrepareDepsOfPatternValue.hashCode
        register_to_string::<crate::prepare_deps::PrepareDepsOfPatternValue>(|_| {
            prepare_deps_of_pattern_value_to_string()
        });
        // No toString of their own: Object.toString of each value.
        // Java: com/google/devtools/build/lib/skyframe/PrepareDepsOfPatternsValue.java:48 PrepareDepsOfPatternsValue
        register_to_string::<crate::prepare_deps::PrepareDepsOfPatternsValue>(|v| {
            identity_to_string("com.google.devtools.build.lib.skyframe.PrepareDepsOfPatternsValue", v)
        });
        // Java: com/google/devtools/build/lib/skyframe/RecursivePkgValue.java:37 RecursivePkgValue
        register_to_string::<crate::recursive_pkg::RecursivePkgValue>(|v| {
            identity_to_string("com.google.devtools.build.lib.skyframe.RecursivePkgValue", v)
        });
        register_to_string::<crate::transitive_target::TransitiveTargetValue>(|v| {
            identity_to_string(transitive_target_value_class(v.encountered_loading_error()), v)
        });
        // Java: com/google/devtools/build/lib/skyframe/ProjectValue.java:32 ProjectValue
        register_to_string::<crate::project_function::ProjectValue>(|v| {
            identity_to_string("com.google.devtools.build.lib.skyframe.ProjectValue", v)
        });
        register_to_string::<crate::bzl_compile::BzlCompileValue>(|v| {
            identity_to_string(bzl_compile_value_class(v), v)
        });
        register_to_string::<crate::recursive_pkg::PackageErrorMessageValue>(
            package_error_message_value_to_string,
        );
        register_to_string::<crate::file_chain_uniqueness::EmptySkyValue>(|_| {
            empty_sky_value_to_string()
        });
        register_to_string::<crate::globs::GlobValue>(glob_value_to_string);
        // Java: com/google/devtools/build/lib/skyframe/PackagePieceValue.java:74 PackagePieceValue.ForBuildFile.toString
        register_to_string::<crate::package_pieces::PackagePieceValueForBuildFile>(|v| {
            format!(
                "<PackagePieceValue.ForBuildFile name={}>",
                v.for_build_file.get_identifier().get_canonical_form_name()
            )
        });
        // Java: com/google/devtools/build/lib/skyframe/PackagePieceValue.java:94 PackagePieceValue.ForMacro.toString
        register_to_string::<crate::package_pieces::PackagePieceValueForMacro>(|v| {
            format!(
                "<PackagePieceValue.ForMacro name={} defined_by={}>",
                v.for_macro.get_identifier().get_canonical_form_name(),
                v.for_macro.get_canonical_form_defined_by()
            )
        });
        // Java records: `Name[component=value, ...]`, components in declaration order.
        register_to_string::<crate::package_pieces::MacroInstanceValue>(|v| {
            format!(
                "MacroInstanceValue[macroInstance={}]",
                macro_instance_to_string(&v.macro_instance)
            )
        });
        register_to_string::<crate::package_pieces::PackageDeclarationsValue>(
            package_declarations_value_to_string,
        );
        register_to_string::<crate::package_pieces::NonFinalizerPackagePiecesValue>(
            non_finalizer_package_pieces_value_to_string,
        );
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
        // The value of STARLARK_SEMANTICS (and bzlmod's).
        register_precomputed_to_string::<blaze_starlark::StarlarkSemantics>(
            starlark_semantics_to_string,
        );
        // AutoloadSymbols does not override toString: Object.toString.
        // Java: com/google/devtools/build/lib/packages/AutoloadSymbols.java:70 AutoloadSymbols
        register_precomputed_to_string::<blaze_packages::builtins::AutoloadSymbols>(|a| {
            blaze_util::java_class::object_to_string(
                "com.google.devtools.build.lib.packages.AutoloadSymbols",
                blaze_util::java_class::identity_hash_code(a),
            )
        });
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
                // ALL is an anonymous class without toString: Object.toString.
                L::All => blaze_util::java_class::object_to_string(
                    "com.google.devtools.build.lib.pkgcache.PackageOptions$LazyMacroExpansionPackages$1",
                    blaze_util::java_class::identity_hash_code(p),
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
        // `MoreObjects.toStringHelper(this).add("metadata", metadata)`.
        FileStateValue::RegularFileWithMetadata(m) => format!(
            "RegularFileStateValueWithMetadata{{metadata={}}}",
            m.get_metadata().java_to_string()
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
/// `Boolean` as `true`/`false`, `StarlarkInt` in decimal, `None` as `None`, the containers
/// (`StarlarkList`, `Tuple`, `Dict`, `StarlarkSet`) and floats as `Starlark.repr`, a builtin as
/// its name (a bound method too: `"".join` prints `join`), a `range` as a Java list. No other
/// value can be written in a REPO.bazel file (see the last arm).
fn java_to_string_of_starlark_value(v: starlark::values::Value) -> String {
    if let Some(s) = v.unpack_str() {
        s.to_owned()
    } else if let Some(b) = v.unpack_bool() {
        b.to_string()
    } else if v.is_none() {
        "None".to_owned()
    } else if matches!(
        v.get_type(),
        "int" | "list" | "tuple" | "dict" | "set" | "float"
    ) {
        // StarlarkInt.toString; StarlarkList, Tuple, Dict and StarlarkSet.toString are
        // Starlark.repr; StarlarkFloat.toString is format('g'), which is also its repr.
        // Java: net/starlark/java/eval/StarlarkFloat.java:51 StarlarkFloat.toString
        // Java: net/starlark/java/eval/StarlarkSet.java:225 StarlarkSet.toString
        v.to_repr()
    } else if v.get_type() == "builtin_function_or_method" {
        // BuiltinFunction.toString: the method name.
        // Java: net/starlark/java/eval/BuiltinFunction.java:206 BuiltinFunction.toString
        v.callable_name()
    } else if v.get_type() == "range" {
        // RangeList extends AbstractList: AbstractCollection.toString, its elements (ints) in
        // brackets (oracle: `repo(features = range(3))` prints `[0, 1, 2]`).
        // Java (JDK): java/util/AbstractCollection.java AbstractCollection.toString
        starlark::values::Heap::temp(|heap| {
            // SAFETY: only the lifetime changes, as in blaze_packages' `convert_on_temporary_heap`:
            // `v` is alive for the whole call, and the strings made keep no value of `heap`.
            let v = unsafe {
                std::mem::transmute::<starlark::values::Value<'_>, starlark::values::Value<'_>>(v)
            };
            let items: Vec<String> = v
                .iterate(heap)
                .map(|it| it.map(|e| e.to_repr()).collect())
                .unwrap_or_default();
            format!("[{}]", items.join(", "))
        })
    } else {
        // Invariant: a REPO.bazel file names only the Starlark universe and RepoFileGlobals'
        // two functions (StarlarkGlobalsImpl.java:136 getRepoToplevels), whose values and
        // results are the types above; the only other values Starlark makes, functions, cannot
        // be written there (DotBazelFileSyntaxChecker.java:120 `def`, :129 `lambda`; oracle,
        // `repo(features = lambda: 1)`: "functions may not be defined in REPO.bazel files.",
        // ~/.cache/blaze/work/config-cluster/repofile-probe/case1.err).
        unreachable!(
            "a package argument of type {} in RepoFileValue: a REPO.bazel file cannot make one \
             (StarlarkGlobalsImpl.java:136, DotBazelFileSyntaxChecker.java:120 and :129)",
            v.get_type()
        )
    }
}

#[cfg(test)]
mod repo_file_value_tests {
    use super::java_to_string_of_starlark_value;

    /// `Object.toString` of each kind of value a REPO.bazel file can pass to `repo()`. Oracle
    /// (Bazel 9.3.2, 2026-12-13, `dump --skyframe=value` after `repo(features = ["a"],
    /// default_deprecation = "".join, default_testonly = len, default_visibility = {}.get)`):
    /// `RepoFileValue[packageArgsMap={features=["a"], default_deprecation=join,
    /// default_testonly=len, default_visibility=get}, ignoredDirectories=[]]`
    /// (~/.cache/blaze/work/config-cluster/repofile-probe/case2-dump.txt); `range(3)` prints
    /// `[0, 1, 2]`.
    #[test]
    fn repo_arguments_print_their_java_to_string() {
        use starlark::environment::{Globals, Module};
        use starlark::eval::Evaluator;
        use starlark::syntax::{AstModule, Dialect};
        let cases = [
            ("[\"a\"]", "[\"a\"]"),
            ("\"\".join", "join"),
            ("len", "len"),
            ("{}.get", "get"),
            ("range(3)", "[0, 1, 2]"),
            ("\"s\"", "s"),
            ("True", "true"),
            ("None", "None"),
            ("7", "7"),
        ];
        let globals = Globals::standard();
        for (expr, expected) in cases {
            Module::with_temp_heap(|module| {
                let ast = AstModule::parse("t.bzl", format!("x = {expr}"), &Dialect::Extended)
                    .expect("parses");
                let mut eval = Evaluator::new(&module);
                eval.eval_module(ast, &globals).expect("evaluates");
                drop(eval);
                let x = module.get("x").expect("x");
                assert_eq!(java_to_string_of_starlark_value(x), expected, "{expr}");
            });
        }
    }
}

/// `StarlarkSemantics.toString()` of the semantics `BuildLanguageOptions.toStarlarkSemantics()`
/// builds: `StarlarkSemantics{k=v, ...}` over the keys whose value is not the key's default, in
/// the order of the keys' names (a `TreeMap`; a boolean key's name starts with `+` or `-`, its
/// default, which the printed name drops).
///
/// The table is `setFlags`' (generated from the Java at the pin: the key constants of
/// `BuildLanguageOptions` and `StarlarkSemantics`, and the option behind each). A typed key's
/// default is the option's (the key defaults equal them: `CommaSeparatedOptionSetConverter`
/// sorts and de-duplicates as the key defaults do, an `allowMultiple` option's default is the
/// empty list).
// Java: net/starlark/java/eval/StarlarkSemantics.java:233 StarlarkSemantics.toString
// Java: com/google/devtools/build/lib/packages/semantics/BuildLanguageOptions.java:997 BuildLanguageOptions.toStarlarkSemantics
fn starlark_semantics_to_string(s: &blaze_starlark::StarlarkSemantics) -> String {
    use blaze_starlark::semantics::Utf8EnforcementMode;
    let d = blaze_starlark::StarlarkSemantics::default();
    // List.toString().
    let list = |l: &[String]| format!("[{}]", l.join(", "));
    let utf8 = |m: Utf8EnforcementMode| {
        match m {
            Utf8EnforcementMode::Off => "OFF",
            Utf8EnforcementMode::Warning => "WARNING",
            Utf8EnforcementMode::Error => "ERROR",
        }
        .to_owned()
    };
    // Builder.setBool(name, value): kept when the value is not the prefix's default.
    let bools: [(&str, bool); 54] = [
        (
            "-incompatible_stop_exporting_language_modules",
            s.incompatible_stop_exporting_language_modules,
        ),
        (
            "+incompatible_allow_tags_propagation",
            s.incompatible_allow_tags_propagation,
        ),
        (
            "+incompatible_disable_autoloads_in_main_repo",
            s.incompatible_disable_autoloads_in_main_repo,
        ),
        (
            "-experimental_builtins_dummy",
            s.experimental_builtins_dummy,
        ),
        (
            "+experimental_bzl_visibility",
            s.experimental_bzl_visibility,
        ),
        ("-allow_experimental_loads", s.allow_experimental_loads),
        ("+check_bzl_visibility", s.check_bzl_visibility),
        (
            "-experimental_enable_android_migration_apis",
            s.experimental_enable_android_migration_apis,
        ),
        (
            "-experimental_single_package_toolchain_binding",
            s.experimental_single_package_toolchain_binding,
        ),
        (
            "+experimental_enable_first_class_macros",
            s.experimental_enable_first_class_macros,
        ),
        (
            "+experimental_enable_scl_dialect",
            s.experimental_enable_scl_dialect,
        ),
        (
            "-experimental_isolated_extension_usages",
            s.experimental_isolated_extension_usages,
        ),
        (
            "+incompatible_no_implicit_watch_label",
            s.incompatible_no_implicit_watch_label,
        ),
        (
            "-experimental_google_legacy_api",
            s.experimental_google_legacy_api,
        ),
        ("-experimental_platforms_api", s.experimental_platforms_api),
        (
            "-experimental_cc_shared_library",
            s.experimental_cc_shared_library,
        ),
        (
            "-experimental_repo_remote_exec",
            s.experimental_repo_remote_exec,
        ),
        (
            "-experimental_disable_external_package",
            s.experimental_disable_external_package,
        ),
        (
            "-experimental_sibling_repository_layout",
            s.experimental_sibling_repository_layout,
        ),
        (
            "+incompatible_always_check_depset_elements",
            s.incompatible_always_check_depset_elements,
        ),
        (
            "-incompatible_check_external_repo_source_dir_package_boundary",
            s.incompatible_check_external_repo_source_dir_package_boundary,
        ),
        (
            "+incompatible_disallow_empty_glob",
            s.incompatible_disallow_empty_glob,
        ),
        (
            "+incompatible_package_group_has_public_syntax",
            s.incompatible_package_group_has_public_syntax,
        ),
        (
            "+incompatible_fix_package_group_reporoot_syntax",
            s.incompatible_fix_package_group_reporoot_syntax,
        ),
        (
            "-incompatible_java_info_merge_runtime_module_flags",
            s.incompatible_java_info_merge_runtime_module_flags,
        ),
        (
            "+incompatible_no_attr_license",
            s.incompatible_no_attr_license,
        ),
        (
            "-incompatible_no_implicit_file_export",
            s.incompatible_no_implicit_file_export,
        ),
        (
            "-incompatible_no_rule_outputs_param",
            s.incompatible_no_rule_outputs_param,
        ),
        (
            "+incompatible_run_shell_command_string",
            s.incompatible_run_shell_command_string,
        ),
        ("-print_test_marker", s.internal_starlark_flag_test_canary),
        (
            "+incompatible_do_not_split_linking_cmdline",
            s.incompatible_do_not_split_linking_cmdline,
        ),
        (
            "-incompatible_use_cc_configure_from_rules",
            s.incompatible_use_cc_configure_from_rules_cc,
        ),
        (
            "+incompatible_unambiguous_label_stringification",
            s.incompatible_unambiguous_label_stringification,
        ),
        (
            "-incompatible_disable_starlark_host_transitions",
            s.incompatible_disable_starlark_host_transitions,
        ),
        (
            "+incompatible_disable_objc_library_transition",
            s.incompatible_disable_objc_library_transition,
        ),
        (
            "-add_go_exec_groups_to_binary_rules",
            s.add_go_exec_groups_to_binary_rules,
        ),
        (
            "+incompatible_fail_on_unknown_attributes",
            s.incompatible_fail_on_unknown_attributes,
        ),
        (
            "+incompatible_enable_proto_toolchain_resolution",
            s.incompatible_enable_proto_toolchain_resolution,
        ),
        (
            "-incompatible_disable_non_executable_java_binary",
            s.incompatible_disable_non_executable_java_binary,
        ),
        (
            "-incompatible_disable_target_default_provider_fields",
            s.incompatible_disable_target_default_provider_fields,
        ),
        (
            "+experimental_rule_extension_api",
            s.experimental_rule_extension_api,
        ),
        ("-experimental_dormant_deps", s.experimental_dormant_deps),
        (
            "+experimental_starlark_type_syntax",
            s.experimental_starlark_type_syntax,
        ),
        (
            "-experimental_starlark_type_checking",
            s.experimental_starlark_type_checking,
        ),
        (
            "+incompatible_enable_deprecated_label_apis",
            s.incompatible_enable_deprecated_label_apis,
        ),
        (
            "-incompatible_stop_exporting_build_file_path",
            s.incompatible_stop_exporting_build_file_path,
        ),
        (
            "+incompatible_disallow_ctx_resolve_tools",
            s.incompatible_disallow_ctx_resolve_tools,
        ),
        (
            "+incompatible_simplify_unconditional_selects_in_rule_attrs",
            s.incompatible_simplify_unconditional_selects_in_rule_attrs,
        ),
        (
            "+incompatible_locations_prefers_executable",
            s.incompatible_locations_prefers_executable,
        ),
        (
            "-incompatible_resolve_select_keys_eagerly",
            s.incompatible_resolve_select_keys_eagerly,
        ),
        (
            "+experimental_enable_starlark_set",
            s.experimental_enable_starlark_set,
        ),
        (
            "-internal_bazel_only_utf_8_byte_strings",
            s.internal_starlark_utf_8_byte_strings,
        ),
        (
            "-experimental_repository_ctx_execute_wasm",
            s.experimental_repository_ctx_execute_wasm,
        ),
        ("-force_starlark_stack_trace", s.force_starlark_stack_trace),
    ];
    let mut map: Vec<(String, String)> = bools
        .iter()
        .filter(|(name, value)| *value != name.starts_with('+'))
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    // Builder.set(key, value): kept when the value is not the key's default.
    let mut typed = |name: &str, value: String, default: String| {
        if value != default {
            map.push((name.to_owned(), value));
        }
    };
    typed(
        "experimental_builtins_bzl_path",
        s.experimental_builtins_bzl_path.clone(),
        d.experimental_builtins_bzl_path.clone(),
    );
    typed(
        "incompatible_autoload_externally",
        list(&s.incompatible_autoload_externally),
        list(&d.incompatible_autoload_externally),
    );
    typed(
        "repositories_without_autoloads",
        list(&s.repositories_without_autoloads),
        list(&d.repositories_without_autoloads),
    );
    typed(
        "experimental_builtins_injection_override",
        list(
            s.experimental_builtins_injection_override
                .as_deref()
                .unwrap_or_default(),
        ),
        list(&[]),
    );
    typed(
        "incompatible_enforce_starlark_utf8",
        utf8(s.incompatible_enforce_starlark_utf8),
        utf8(d.incompatible_enforce_starlark_utf8),
    );
    typed(
        "max_computation_steps",
        s.max_computation_steps.to_string(),
        d.max_computation_steps.to_string(),
    );
    typed(
        "nested_set_depth_limit",
        s.nested_set_depth_limit.to_string(),
        d.nested_set_depth_limit.to_string(),
    );
    typed(
        "incompatible_disable_transitions_on",
        list(&s.incompatible_disable_transitions_on),
        list(&d.incompatible_disable_transitions_on),
    );
    typed(
        "experimental_starlark_types",
        list(&s.experimental_starlark_types_allowed_paths),
        list(&d.experimental_starlark_types_allowed_paths),
    );
    // The TreeMap's order: the keys' names, with their prefixes.
    map.sort();
    let entries: Vec<String> = map
        .iter()
        .map(|(key, value)| {
            let key = key.strip_prefix(['+', '-']).unwrap_or(key);
            format!("{key}={value}")
        })
        .collect();
    format!("StarlarkSemantics{{{}}}", entries.join(", "))
}

#[cfg(test)]
mod starlark_semantics_tests {
    use super::starlark_semantics_to_string;

    /// The default semantics: the oracle's `dump --skyframe=value` of
    /// `PRECOMPUTED:starlark_semantics` without flags.
    #[test]
    fn default_semantics_print_as_java() {
        assert_eq!(
            starlark_semantics_to_string(&blaze_starlark::StarlarkSemantics::default()),
            "StarlarkSemantics{internal_bazel_only_utf_8_byte_strings=true}"
        );
    }

    /// Non-default flags: the oracle's `dump --skyframe=value` after a build with these flags
    /// (`+` keys before `-` keys before the typed ones, prefixes dropped).
    #[test]
    fn non_default_semantics_print_as_java() {
        let flags: std::collections::BTreeMap<String, String> = [
            ("incompatible_disallow_empty_glob", "false"),
            ("experimental_builtins_injection_override", "+a,-b"),
            ("nested_set_depth_limit", "7"),
            ("incompatible_enforce_starlark_utf8", "error"),
            ("experimental_starlark_types_allowed_paths", "//a,//b"),
            ("internal_starlark_utf_8_byte_strings", "false"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let semantics = blaze_starlark::StarlarkSemantics::from_flags(&flags).unwrap();
        assert_eq!(
            starlark_semantics_to_string(&semantics),
            "StarlarkSemantics{incompatible_disallow_empty_glob=false, \
             experimental_builtins_injection_override=[+a, -b], experimental_starlark_types=[//a, \
             //b], incompatible_enforce_starlark_utf8=ERROR, nested_set_depth_limit=7}"
        );
    }
}

/// The stand-in object of a Java singleton: [`blaze_util::java_class::identity_hash_code`] drops
/// the low four address bits, so each anchor takes its own 16 bytes (two one-byte statics side by
/// side would print one hash); the atomic keeps two anchors from being merged into one.
/// PORT: java-identity-hash: the JVM picks a singleton's identity hash per run; the anchor's
/// address-derived hash is fixed for the process and differs from the oracle's number.
#[repr(align(16))]
struct SingletonAnchor(#[allow(dead_code)] std::sync::atomic::AtomicU8);

/// `Object.toString` of the `CollectTargetsInPackageValue.INSTANCE` singleton: one identity hash
/// for every node (Rust makes a unit value per node, so a static stands for the one object).
// Java: com/google/devtools/build/lib/skyframe/CollectTargetsInPackageValue.java:30 CollectTargetsInPackageValue.INSTANCE
fn collect_targets_in_package_value_to_string() -> String {
    static INSTANCE: SingletonAnchor = SingletonAnchor(std::sync::atomic::AtomicU8::new(0));
    identity_to_string(
        "com.google.devtools.build.lib.skyframe.CollectTargetsInPackageValue",
        &INSTANCE,
    )
}

/// `Object.toString` of the `PrepareDepsOfTargetsUnderDirectoryValue.INSTANCE` singleton.
// Java: com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryValue.java:46 PrepareDepsOfTargetsUnderDirectoryValue.INSTANCE
fn prepare_deps_of_targets_under_directory_value_to_string() -> String {
    static INSTANCE: SingletonAnchor = SingletonAnchor(std::sync::atomic::AtomicU8::new(0));
    identity_to_string(
        "com.google.devtools.build.lib.skyframe.PrepareDepsOfTargetsUnderDirectoryValue",
        &INSTANCE,
    )
}

/// The Java class of a `TransitiveTargetValue`: the base class, or the subclass that
/// `unsuccessfulTransitiveLoading` makes.
// Java: com/google/devtools/build/lib/skyframe/TransitiveTargetValue.java:34 TransitiveTargetValue
// Java: com/google/devtools/build/lib/skyframe/TransitiveTargetValue.java:54 TransitiveTargetValue.UnsuccessfulTransitiveTargetValue
fn transitive_target_value_class(encountered_loading_error: bool) -> &'static str {
    if encountered_loading_error {
        "com.google.devtools.build.lib.skyframe.TransitiveTargetValue$UnsuccessfulTransitiveTargetValue"
    } else {
        "com.google.devtools.build.lib.skyframe.TransitiveTargetValue"
    }
}

/// `Object.toString` of `PrepareDepsOfPatternValue`, whose `hashCode` is 42.
// Java: com/google/devtools/build/lib/skyframe/PrepareDepsOfPatternValue.java:60 PrepareDepsOfPatternValue.hashCode
// Java (JDK): java/lang/Object.java Object.toString
fn prepare_deps_of_pattern_value_to_string() -> String {
    blaze_util::java_class::object_to_string(
        "com.google.devtools.build.lib.skyframe.PrepareDepsOfPatternValue",
        42,
    )
}

/// `MoreObjects.toStringHelper(this)` of the two subclasses: the simple class name, then the
/// fields; the map prints as `ImmutableMap.toString` (`{k=v, ...}`).
// Java: com/google/devtools/build/lib/skyframe/CollectPackagesUnderDirectoryValue.java:114 CollectPackagesUnderDirectoryValue.NoErrorCollectPackagesUnderDirectoryValue.toString
// Java: com/google/devtools/build/lib/skyframe/CollectPackagesUnderDirectoryValue.java:167 CollectPackagesUnderDirectoryValue.ErrorCollectPackagesUnderDirectoryValue.toString
fn collect_packages_under_directory_value_to_string(
    value: &crate::prepare_deps::CollectPackagesUnderDirectoryValue,
) -> String {
    let subdirectories = value
        .get_subdirectory_transitively_contains_packages_or_errors()
        .iter()
        .map(|(path, contains)| format!("{path}={contains}"))
        .collect::<Vec<_>>()
        .join(", ");
    match value.get_error_message() {
        None => format!(
            "NoErrorCollectPackagesUnderDirectoryValue{{isDirectoryPackage={}, \
             subdirectoryTransitivelyContainsPackagesOrErrors={{{subdirectories}}}}}",
            value.is_directory_package()
        ),
        Some(error_message) => format!(
            "ErrorCollectPackagesUnderDirectoryValue{{errorMessage={error_message}, \
             subdirectoryTransitivelyContainsPackagesOrErrors={{{subdirectories}}}}}"
        ),
    }
}

/// `MoreObjects.toStringHelper(this)` of the two subclasses.
// Java: com/google/devtools/build/lib/skyframe/TransitiveTraversalValue.java:172 TransitiveTraversalValue.TransitiveTraversalValueWithoutError.toString
// Java: com/google/devtools/build/lib/skyframe/TransitiveTraversalValue.java:201 TransitiveTraversalValue.TransitiveTraversalValueWithError.toString
fn transitive_traversal_value_to_string(
    kind: &str,
    error_message: Option<&str>,
    providers: &blaze_packages::rule_class::advertised_provider_set::AdvertisedProviderSet,
) -> String {
    match error_message {
        None => {
            format!("TransitiveTraversalValueWithoutError{{kind={kind}, providers={providers}}}")
        }
        Some(error) => format!("TransitiveTraversalValueWithError{{error={error}, kind={kind}}}"),
    }
}

/// `Object.toString()` of a value whose hash code is (or depends on) an identity hash code: the
/// class name and `System.identityHashCode`, whose stand-in is
/// [`blaze_util::java_class::identity_hash_code`] (PORT: java-identity-hash: Java assigns it
/// per object and per run; the address-derived value is fixed for the object's life and differs
/// between objects). PackageLookupValue's and DirectoryListingValue's own
/// `hashCode()` mix in enum hash codes (`BuildFileName`, `Dirent.Type`), which are identity hash
/// codes too; the oracle prints different hashes for the same values in two runs.
// Java (JDK): java/lang/Object.java Object.toString
fn identity_to_string<T>(class: &str, value: &T) -> String {
    blaze_util::java_class::object_to_string(
        class,
        blaze_util::java_class::identity_hash_code(value),
    )
}

/// The Java class of a `BzlCompileValue`: the subclass `Success` or `Failure` (neither overrides
/// `toString` or `hashCode`).
// Java: com/google/devtools/build/lib/skyframe/BzlCompileValue.java:63 BzlCompileValue.Success
// Java: com/google/devtools/build/lib/skyframe/BzlCompileValue.java:96 BzlCompileValue.Failure
fn bzl_compile_value_class(v: &crate::bzl_compile::BzlCompileValue) -> &'static str {
    use crate::bzl_compile::BzlCompileValue as B;
    match v {
        B::Success { .. } => "com.google.devtools.build.lib.skyframe.BzlCompileValue$Success",
        B::Failure { .. } => "com.google.devtools.build.lib.skyframe.BzlCompileValue$Failure",
    }
}

/// `Object.toString` of a `PackageErrorMessageValue`. `NO_ERROR_VALUE` and `ERROR_VALUE` are the
/// one objects of two anonymous classes (`$1`, `$2`): one identity hash each for every node.
/// `NoSuchPackageExceptionValue` hashes its message (`String.hashCode`).
// Java: com/google/devtools/build/lib/skyframe/PackageErrorMessageValue.java:109 PackageErrorMessageValue.NO_ERROR_VALUE
// Java: com/google/devtools/build/lib/skyframe/PackageErrorMessageValue.java:123 PackageErrorMessageValue.ERROR_VALUE
// Java: com/google/devtools/build/lib/skyframe/PackageErrorMessageValue.java:162 PackageErrorMessageValue.NoSuchPackageExceptionValue.hashCode
fn package_error_message_value_to_string(
    v: &crate::recursive_pkg::PackageErrorMessageValue,
) -> String {
    use crate::recursive_pkg::PackageErrorMessageValue as P;
    static NO_ERROR_VALUE: SingletonAnchor = SingletonAnchor(std::sync::atomic::AtomicU8::new(0));
    static ERROR_VALUE: SingletonAnchor = SingletonAnchor(std::sync::atomic::AtomicU8::new(0));
    match v {
        P::NoError => identity_to_string(
            "com.google.devtools.build.lib.skyframe.PackageErrorMessageValue$1",
            &NO_ERROR_VALUE,
        ),
        P::Error => identity_to_string(
            "com.google.devtools.build.lib.skyframe.PackageErrorMessageValue$2",
            &ERROR_VALUE,
        ),
        P::NoSuchPackageException(message) => blaze_util::java_class::object_to_string(
            "com.google.devtools.build.lib.skyframe.PackageErrorMessageValue$NoSuchPackageExceptionValue",
            blaze_util::profiler::java_hash_order::string_hash_code(message),
        ),
    }
}

/// `Object.toString` of the `EmptySkyValue.INSTANCE` singleton, which every function returning
/// it shares: one identity hash for every node.
// Java: com/google/devtools/build/skyframe/EmptySkyValue.java:24 EmptySkyValue.INSTANCE
fn empty_sky_value_to_string() -> String {
    static INSTANCE: SingletonAnchor = SingletonAnchor(std::sync::atomic::AtomicU8::new(0));
    identity_to_string(
        "com.google.devtools.build.skyframe.EmptySkyValue",
        &INSTANCE,
    )
}

/// `Object.toString` of a `GlobValueWithImmutableSet`, whose `hashCode` is its set's: the sum of
/// the matches' `PathFragment.hashCode` (the normalized path's `String.hashCode`; Guava's
/// `Sets.hashCodeImpl` adds with int overflow), so the text follows the matches, not the run.
// Java: com/google/devtools/build/lib/skyframe/GlobValueWithImmutableSet.java:58 GlobValueWithImmutableSet.hashCode
// Java: com/google/devtools/build/lib/vfs/PathFragment.java:501 PathFragment.hashCode
fn glob_value_to_string(v: &crate::globs::GlobValue) -> String {
    let hash_code = v.get_matches().iter().fold(0i32, |sum, path| {
        sum.wrapping_add(blaze_util::profiler::java_hash_order::string_hash_code(
            path.get_path_string(),
        ))
    });
    blaze_util::java_class::object_to_string(
        "com.google.devtools.build.lib.skyframe.GlobValueWithImmutableSet",
        hash_code,
    )
}

/// `Object.toString` of a `MacroInstance` (neither it nor `RuleOrMacroInstance` overrides
/// `toString`).
/// PORT: java-identity-hash: Java's `MacroInstance.hashCode` (:125) is a content hash over the
/// attribute values, the package metadata and declarations, the parent, the call stack and the
/// macro class; the identity hash stands in for it.
// Java: com/google/devtools/build/lib/packages/MacroInstance.java:46 MacroInstance
// Java: com/google/devtools/build/lib/packages/MacroInstance.java:125 MacroInstance.hashCode
fn macro_instance_to_string(m: &blaze_packages::macros::MacroInstance) -> String {
    identity_to_string("com.google.devtools.build.lib.packages.MacroInstance", m)
}

/// `Optional.toString`: `Optional[value]` or `Optional.empty`.
// Java (JDK): java/util/Optional.java Optional.toString
fn java_optional_string(o: &Option<String>) -> String {
    match o {
        Some(s) => format!("Optional[{s}]"),
        None => "Optional.empty".to_owned(),
    }
}

/// The record `Package.Metadata`'s `toString`: `Metadata[packageIdentifier=.., ...]`.
// Java: com/google/devtools/build/lib/packages/Package.java:1389 Package.Metadata
fn package_metadata_to_string(m: &blaze_packages::package::PackageMetadata) -> String {
    use blaze_packages::package::ConfigSettingVisibilityPolicy as P;
    // Enum.toString, or null.
    let policy = match m.config_setting_visibility_policy {
        None => "null",
        Some(P::LegacyOff) => "LEGACY_OFF",
        Some(P::DefaultPublic) => "DEFAULT_PUBLIC",
        Some(P::DefaultStandard) => "DEFAULT_STANDARD",
    };
    format!(
        "Metadata[packageIdentifier={}, buildFilename={}, buildFileLabel={}, workspaceName={}, \
         repositoryMapping={}, associatedModuleName={}, associatedModuleVersion={}, \
         configSettingVisibilityPolicy={}, succinctTargetNotFoundErrors={}, sourceRoot={}]",
        m.package_identifier,
        m.build_filename,
        m.build_file_label,
        m.workspace_name,
        m.repository_mapping,
        java_optional_string(&m.associated_module_name),
        java_optional_string(&m.associated_module_version),
        policy,
        m.succinct_target_not_found_errors,
        m.source_root
    )
}

/// A record: `PackageDeclarationsValue[metadata=Metadata[..], declarations=.., starlarkSemantics=..,
/// mainRepositoryMapping=..]`. The declarations of a package piece are the
/// `Package.Declarations.Builder` its `ForBuildFile` made (PackagePiece.java:199), which has no
/// `toString`: `Object.toString`.
/// PORT: java-identity-hash: `Declarations.hashCode` (Package.java:1587) is a content hash over the
/// package args, the make environment and the loads; the identity hash stands in for it.
// Java: com/google/devtools/build/lib/skyframe/PackageDeclarationsValue.java:39 PackageDeclarationsValue
// Java: com/google/devtools/build/lib/packages/Package.java:1714 Package.Declarations.Builder
fn package_declarations_value_to_string(
    v: &crate::package_pieces::PackageDeclarationsValue,
) -> String {
    format!(
        "PackageDeclarationsValue[metadata={}, declarations={}, starlarkSemantics={}, \
         mainRepositoryMapping={}]",
        package_metadata_to_string(&v.metadata),
        identity_to_string(
            "com.google.devtools.build.lib.packages.Package$Declarations$Builder",
            &*v.declarations
        ),
        starlark_semantics_to_string(&v.starlark_semantics),
        v.main_repository_mapping
    )
}

/// A record: `NonFinalizerPackagePiecesValue[packagePieces={..}, errorKeys=[..],
/// nameConflictBetweenPackagePiecesException=.., targets={..}, macroInstances={..},
/// starlarkSemantics=.., mainRepositoryMapping=..]`. Maps print as `ImmutableMap.toString` /
/// `ImmutableSortedMap.toString` (`{k=v, ..}`), lists as `[a, b]`; the exception is
/// `Throwable.toString` (`net.starlark.java.eval.EvalException: message`) or `null`.
// Java: com/google/devtools/build/lib/skyframe/NonFinalizerPackagePiecesValue.java:45 NonFinalizerPackagePiecesValue
// Java: com/google/devtools/build/lib/packages/PackagePiece.java:127 PackagePiece.toString
fn non_finalizer_package_pieces_value_to_string(
    v: &crate::package_pieces::NonFinalizerPackagePiecesValue,
) -> String {
    fn join(items: impl IntoIterator<Item = String>) -> String {
        items.into_iter().collect::<Vec<_>>().join(", ")
    }
    let exception = match &v.name_conflict_between_package_pieces_exception {
        Some(e) => format!("net.starlark.java.eval.EvalException: {}", e.message),
        None => "null".to_owned(),
    };
    format!(
        "NonFinalizerPackagePiecesValue[packagePieces={{{}}}, errorKeys=[{}], \
         nameConflictBetweenPackagePiecesException={}, targets={{{}}}, macroInstances={{{}}}, \
         starlarkSemantics={}, mainRepositoryMapping={}]",
        join(
            v.package_pieces
                .iter()
                .map(|(id, piece)| format!("{id}={piece}"))
        ),
        join(v.error_keys.iter().map(|id| id.to_string())),
        exception,
        join(v.targets.iter().map(|(name, t)| format!("{name}={t}"))),
        join(
            v.macro_instances
                .iter()
                .map(|(name, m)| format!("{name}={}", macro_instance_to_string(m)))
        ),
        starlark_semantics_to_string(&v.starlark_semantics),
        v.main_repository_mapping
    )
}

/// The Java class of a `PackageLookupValue`.
// Java: com/google/devtools/build/lib/skyframe/PackageLookupValue.java:47 PackageLookupValue
fn package_lookup_value_class(v: &crate::package_lookup::PackageLookupValue) -> &'static str {
    use crate::package_lookup::PackageLookupValue as P;
    match v {
        P::Success { .. } => {
            "com.google.devtools.build.lib.skyframe.PackageLookupValue$SuccessfulPackageLookupValue"
        }
        P::NoBuildFile => {
            "com.google.devtools.build.lib.skyframe.PackageLookupValue$NoBuildFilePackageLookupValue"
        }
        P::InvalidName { .. } => {
            "com.google.devtools.build.lib.skyframe.PackageLookupValue$InvalidNamePackageLookupValue"
        }
        P::IncorrectRepositoryReference { .. } => {
            "com.google.devtools.build.lib.skyframe.PackageLookupValue$IncorrectRepositoryReferencePackageLookupValue"
        }
        P::DeletedPackage => {
            "com.google.devtools.build.lib.skyframe.PackageLookupValue$DeletedPackageLookupValue"
        }
        P::NoRepository { .. } => {
            "com.google.devtools.build.lib.skyframe.PackageLookupValue$NoRepositoryPackageLookupValue"
        }
    }
}

/// `Object.toString()` of a `GlobsValue`, which overrides `hashCode()`: `matches.hashCode()`,
/// the sum of the matches' `PathFragment.hashCode()` (`normalizedPath.hashCode()`).
// Java: com/google/devtools/build/lib/skyframe/GlobsValue.java:60 GlobsValue.hashCode
// Java: com/google/devtools/build/lib/vfs/PathFragment.java:501 PathFragment.hashCode
fn globs_value_to_string(v: &crate::globs::GlobsValue) -> String {
    let hash = v
        .get_matches()
        .iter()
        .map(|p| {
            blaze_query_engine::java_concurrent_hash_map::java_internal_string_hash_code(
                p.get_path_string(),
            )
        })
        .fold(0i32, i32::wrapping_add);
    format!(
        "com.google.devtools.build.lib.skyframe.GlobsValue@{:x}",
        hash as u32
    )
}

/// `Object.toString()` of a `RepoPackageArgsValue`, which overrides `hashCode()`:
/// `packageArgs.hashCode()`, `PackageArgs`' AutoValue hash. A default visibility
/// (`RuleVisibility.hashCode` hashes `getClass()`) or a license with types (an `EnumSet`'s hash
/// sums the enum constants') makes Java's hash an identity hash code; the value then prints
/// [`blaze_util::java_class::identity_hash_code`].
// Java: com/google/devtools/build/lib/skyframe/RepoPackageArgsFunction.java:52 RepoPackageArgsValue.hashCode
// Java: com/google/devtools/build/lib/packages/PackageArgs.java:36 PackageArgs
fn repo_package_args_value_to_string(v: &crate::repo_file::RepoPackageArgsValue) -> String {
    use blaze_query_engine::java_concurrent_hash_map::{
        JavaHashCode, java_internal_string_hash_code,
    };
    const CLASS: &str =
        "com.google.devtools.build.lib.skyframe.RepoPackageArgsFunction$RepoPackageArgsValue";
    let args = v.get_package_args();
    if args.default_visibility().is_some()
        || args
            .license()
            .is_some_and(|l| !l.get_license_types().is_empty())
    {
        return identity_to_string(CLASS, v);
    }
    let string = |s: &str| java_internal_string_hash_code(s);
    // Set.hashCode(): the sum; List.hashCode(): 31 * h + e from 1.
    let label_set = |labels: &indexmap::IndexSet<blaze_cmdline::Label>| {
        labels
            .iter()
            .map(|l| l.java_hash_code())
            .fold(0i32, i32::wrapping_add)
    };
    let label_list = |labels: &[blaze_cmdline::Label]| {
        labels.iter().fold(1i32, |h, l| {
            h.wrapping_mul(31).wrapping_add(l.java_hash_code())
        })
    };
    let string_set = |set: &std::collections::BTreeSet<String>| {
        set.iter().map(|s| string(s)).fold(0i32, i32::wrapping_add)
    };
    // FeatureSet is a record: 31 * result + component hash, from 0.
    let features = args.features();
    let features_hash = string_set(&features.on)
        .wrapping_mul(31)
        .wrapping_add(string_set(&features.off));
    // License.hashCode(): licenseTypes.hashCode() * 43 + exceptions.hashCode() (no types here).
    let license_hash = args.license().map_or(0, |l| {
        l.get_exceptions()
            .iter()
            .map(|e| e.java_hash_code())
            .fold(0i32, i32::wrapping_add)
    });
    let fields = [
        0, // defaultVisibility: null (see above)
        args.default_test_only()
            .map_or(0, |b| if b { 1231 } else { 1237 }),
        args.default_deprecation().map_or(0, string),
        features_hash,
        license_hash,
        args.default_compatible_with().map_or(0, label_set),
        args.default_restricted_to().map_or(0, label_set),
        args.default_package_metadata().map_or(0, label_list),
        args.transitive_visibility()
            .map_or(0, |l| l.java_hash_code()),
        if args.is_default_hdrs_check_set() {
            string(args.get_default_hdrs_check())
        } else {
            0
        },
    ];
    // AutoValue: h = 1; then h *= 1000003; h ^= field.
    let hash = fields
        .into_iter()
        .fold(1i32, |h, f| h.wrapping_mul(1_000_003) ^ f);
    format!("{CLASS}@{:x}", hash as u32)
}

#[cfg(test)]
mod file_state_value_tests {
    use std::sync::Arc;

    use blaze_vfs::StatMetadata;

    use super::file_state_value_to_string;
    use crate::actions::file_state_value::{FileStateMetadata, FileStateValue};

    /// A remote file's metadata, printed as Java's `RemoteFileArtifactValue.toString`
    /// (blaze_exec's `FileArtifactValue` prints it so).
    #[derive(Debug)]
    struct RemoteMetadata;

    impl StatMetadata for RemoteMetadata {
        fn get_size(&self) -> i64 {
            3
        }
        fn get_digest(&self) -> Option<Vec<u8>> {
            Some(vec![0xab, 0xcd])
        }
        fn get_contents_proxy(&self) -> Option<(i64, i64, i64)> {
            None
        }
        fn eq_dyn(&self, other: &dyn StatMetadata) -> bool {
            other.as_any().is::<RemoteMetadata>()
        }
        fn hash_dyn(&self, _state: &mut dyn std::hash::Hasher) {}
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn java_to_string(&self) -> String {
            "RemoteFileArtifactValue{digest=abcd, size=3, locationIndex=0}".to_owned()
        }
    }

    /// `RegularFileStateValueWithMetadata.toString`: `toStringHelper(this).add("metadata", ...)`.
    // Java: com/google/devtools/build/lib/actions/FileStateValue.java:505 RegularFileStateValueWithMetadata.toString
    #[test]
    fn regular_file_with_metadata_prints_its_metadata() {
        let value = FileStateValue::RegularFileWithMetadata(FileStateMetadata::new(Arc::new(
            RemoteMetadata,
        )));
        assert_eq!(
            file_state_value_to_string(&value),
            "RegularFileStateValueWithMetadata{metadata=RemoteFileArtifactValue{digest=abcd, \
             size=3, locationIndex=0}}"
        );
    }
}

#[cfg(test)]
mod query_value_tests {
    use std::sync::Arc;

    use blaze_packages::rule_class::AdvertisedProviderSet;
    use blaze_vfs::{
        DigestHashFunction, FileSystemRef, InMemoryFileSystem, Path, PathFragment, Root, RootedPath,
    };
    use indexmap::IndexMap;

    use super::{
        collect_packages_under_directory_value_to_string,
        collect_targets_in_package_value_to_string, prepare_deps_of_pattern_value_to_string,
        prepare_deps_of_targets_under_directory_value_to_string, transitive_target_value_class,
        transitive_traversal_value_to_string,
    };
    use crate::prepare_deps::CollectPackagesUnderDirectoryValue;

    // The oracle's texts: Bazel 9.3.2, 2026-12-13, `dump --skyframe=value` after `query
    // 'deps(//dp/...)'`, `query 'deps(//dp:a)'` and `query --universe_scope=//dp/...
    // --order_output=no 'deps(//dp:a)'` (dp/BUILD: filegroup a over genrule b and //dp/sub:c;
    // dp/sub/BUILD: filegroup c over c.txt); ~/.cache/blaze/work/query-6/dp-oracle-1.dump, the
    // workspace path written as /workspace here.

    fn rooted(relative: &str) -> RootedPath {
        let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        RootedPath::to_rooted_path(
            Root::from_path(Path::create_from_str("/workspace", &fs)),
            &PathFragment::create(relative),
        )
    }

    /// dp-oracle-1.dump:65 and :998.
    #[test]
    fn no_error_collect_packages_under_directory_value_prints_as_java() {
        let leaf = CollectPackagesUnderDirectoryValue::of_no_error(true, IndexMap::new());
        assert_eq!(
            collect_packages_under_directory_value_to_string(&leaf),
            "NoErrorCollectPackagesUnderDirectoryValue{isDirectoryPackage=true, \
             subdirectoryTransitivelyContainsPackagesOrErrors={}}"
        );
        let mut subdirectories = IndexMap::new();
        subdirectories.insert(rooted("dp/sub"), true);
        let parent = CollectPackagesUnderDirectoryValue::of_no_error(true, subdirectories);
        assert_eq!(
            collect_packages_under_directory_value_to_string(&parent),
            "NoErrorCollectPackagesUnderDirectoryValue{isDirectoryPackage=true, \
             subdirectoryTransitivelyContainsPackagesOrErrors={[/workspace]/[dp/sub]=true}}"
        );
    }

    /// No oracle line: Java's dump stops at the first node in error (a NullPointerException,
    /// dump.rs's panic), which a failing package always makes. The text is the Java
    /// `toStringHelper` of CollectPackagesUnderDirectoryValue.java:167.
    #[test]
    fn error_collect_packages_under_directory_value_prints_as_java() {
        let mut subdirectories = IndexMap::new();
        subdirectories.insert(rooted("a/b"), false);
        let value = CollectPackagesUnderDirectoryValue::of_error("boom".to_owned(), subdirectories);
        assert_eq!(
            collect_packages_under_directory_value_to_string(&value),
            "ErrorCollectPackagesUnderDirectoryValue{errorMessage=boom, \
             subdirectoryTransitivelyContainsPackagesOrErrors={[/workspace]/[a/b]=false}}"
        );
    }

    /// dp-oracle-1.dump:1046 and :1466.
    #[test]
    fn transitive_traversal_value_without_error_prints_as_java() {
        let empty = AdvertisedProviderSet::empty();
        assert_eq!(
            transitive_traversal_value_to_string("filegroup rule", None, &empty),
            "TransitiveTraversalValueWithoutError{kind=filegroup rule, providers=allowed \
             built-in providers=[], allowed Starlark providers=[]}"
        );
        assert_eq!(
            transitive_traversal_value_to_string("source file", None, &empty),
            "TransitiveTraversalValueWithoutError{kind=source file, providers=allowed built-in \
             providers=[], allowed Starlark providers=[]}"
        );
    }

    /// No oracle line (a target in error is an error node too); the Java `toStringHelper` of
    /// TransitiveTraversalValue.java:201.
    #[test]
    fn transitive_traversal_value_with_error_prints_as_java() {
        assert_eq!(
            transitive_traversal_value_to_string(
                "genrule rule",
                Some("no such target"),
                &AdvertisedProviderSet::empty()
            ),
            "TransitiveTraversalValueWithError{error=no such target, kind=genrule rule}"
        );
    }

    /// dp2-prov-oracle-1.dump:116 (a `toolchain` rule): Java prints the builtin provider's Class
    /// object.
    #[test]
    fn transitive_traversal_value_with_builtin_providers_prints_as_java() {
        let providers = AdvertisedProviderSet::builder()
            .add_builtin("DeclaredToolchainInfo")
            .build();
        assert_eq!(
            transitive_traversal_value_to_string("toolchain rule", None, &providers),
            "TransitiveTraversalValueWithoutError{kind=toolchain rule, providers=allowed \
             built-in providers=[class \
             com.google.devtools.build.lib.analysis.platform.DeclaredToolchainInfo], allowed \
             Starlark providers=[]}"
        );
    }

    /// dp-oracle-1.dump:1010.
    #[test]
    fn prepare_deps_of_pattern_value_prints_its_hash_code_42() {
        assert_eq!(
            prepare_deps_of_pattern_value_to_string(),
            "com.google.devtools.build.lib.skyframe.PrepareDepsOfPatternValue@2a"
        );
    }

    /// dp-oracle-1.dump:554 and :1211 (one hash for both CollectTargetsInPackageValue nodes),
    /// :245 and :1490 (one for both PrepareDepsOfTargetsUnderDirectoryValue nodes).
    #[test]
    fn singleton_values_print_one_identity_hash() {
        let a = collect_targets_in_package_value_to_string();
        assert!(
            a.starts_with("com.google.devtools.build.lib.skyframe.CollectTargetsInPackageValue@")
        );
        assert_eq!(a, collect_targets_in_package_value_to_string());
        let b = prepare_deps_of_targets_under_directory_value_to_string();
        assert!(b.starts_with(
            "com.google.devtools.build.lib.skyframe.PrepareDepsOfTargetsUnderDirectoryValue@"
        ));
        assert_eq!(b, prepare_deps_of_targets_under_directory_value_to_string());
        assert_ne!(a.rsplit('@').next(), b.rsplit('@').next());
    }

    /// dp-oracle-1.dump:914 (the base class); the subclass's binary name from
    /// TransitiveTargetValue.java:54.
    #[test]
    fn transitive_target_value_class_names() {
        assert_eq!(
            transitive_target_value_class(false),
            "com.google.devtools.build.lib.skyframe.TransitiveTargetValue"
        );
        assert_eq!(
            transitive_target_value_class(true),
            "com.google.devtools.build.lib.skyframe.TransitiveTargetValue$UnsuccessfulTransitiveTargetValue"
        );
    }

    // PORT: no Java counterpart (the Java values print through Object.toString). The expected
    // hashes are Java's `String.hashCode` worked by hand ("a" 97, "b" 98, "x" 120).

    /// GlobValueWithImmutableSet.java:58: the set's hash code, the sum of the matches'.
    #[test]
    fn glob_value_prints_the_sum_of_its_matches_hash_codes() {
        let matches = ["a", "b"].into_iter().map(PathFragment::create).collect();
        assert_eq!(
            super::glob_value_to_string(&crate::globs::GlobValue::new(matches)),
            "com.google.devtools.build.lib.skyframe.GlobValueWithImmutableSet@c3"
        );
        assert_eq!(
            super::glob_value_to_string(&crate::globs::GlobValue::new(Default::default())),
            "com.google.devtools.build.lib.skyframe.GlobValueWithImmutableSet@0"
        );
    }

    /// PackageErrorMessageValue.java:109, :123 (two anonymous singletons) and :162 (the
    /// message's hash code).
    #[test]
    fn package_error_message_values_print_as_java() {
        use crate::recursive_pkg::PackageErrorMessageValue as P;
        let no_error = super::package_error_message_value_to_string(&P::NoError);
        assert!(
            no_error
                .starts_with("com.google.devtools.build.lib.skyframe.PackageErrorMessageValue$1@")
        );
        assert_eq!(
            no_error,
            super::package_error_message_value_to_string(&P::NoError)
        );
        let error = super::package_error_message_value_to_string(&P::Error);
        assert!(
            error.starts_with("com.google.devtools.build.lib.skyframe.PackageErrorMessageValue$2@")
        );
        assert_eq!(
            error,
            super::package_error_message_value_to_string(&P::Error)
        );
        assert_ne!(no_error.rsplit('@').next(), error.rsplit('@').next());
        assert_eq!(
            super::package_error_message_value_to_string(&P::NoSuchPackageException(
                "x".to_owned()
            )),
            "com.google.devtools.build.lib.skyframe.PackageErrorMessageValue$NoSuchPackageExceptionValue@78"
        );
    }

    /// EmptySkyValue.java:24: one object, one hash.
    #[test]
    fn empty_sky_value_prints_one_identity_hash() {
        let a = super::empty_sky_value_to_string();
        assert!(a.starts_with("com.google.devtools.build.skyframe.EmptySkyValue@"));
        assert_eq!(a, super::empty_sky_value_to_string());
    }

    /// Optional.toString (JDK).
    #[test]
    fn java_optional_string_prints_as_java() {
        assert_eq!(
            super::java_optional_string(&Some("m".to_owned())),
            "Optional[m]"
        );
        assert_eq!(super::java_optional_string(&None), "Optional.empty");
    }

    /// BzlCompileValue.java:63 and :96.
    #[test]
    fn bzl_compile_value_class_names() {
        let failure = crate::bzl_compile::BzlCompileValue::Failure {
            error_msg: "e".to_owned(),
            deferred: None,
        };
        assert_eq!(
            super::bzl_compile_value_class(&failure),
            "com.google.devtools.build.lib.skyframe.BzlCompileValue$Failure"
        );
    }
}
