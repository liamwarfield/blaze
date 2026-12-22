//! Port of `src/test/java/com/google/devtools/build/lib/runtime/commands/DumpCommandTest.java`.

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_runtime::commands::dump::WARNING_MESSAGE;

// Java: src/test/java/com/google/devtools/build/lib/runtime/commands/DumpCommandTest.java:50 DumpCommandTest.dump
fn dump(t: &mut BuildIntegrationTestCase, args: &[&str]) -> bool {
    let mut params = vec!["dump"];
    params.extend_from_slice(args);
    t.dispatch(&params).is_success()
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/commands/DumpCommandTest.java:56 DumpCommandTest.doesNotContainWarningInStdout
#[test]
fn does_not_contain_warning_in_stdout() {
    let mut t = BuildIntegrationTestCase::new();
    assert!(dump(&mut t, &["--skyframe", "count"]));
    assert!(t.out_err().err_as_latin1().contains(WARNING_MESSAGE));
    assert!(!t.out_err().out_as_latin1().contains(WARNING_MESSAGE));
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/commands/DumpCommandTest.java:63 DumpCommandTest.multiOptionSmoke
#[test]
fn multi_option_smoke() {
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "foo/BUILD",
        &["genrule(name = 'foo', outs = ['out'], cmd = 'touch $@')"],
    );
    t.add_options(&["--nobuild"]);
    let built = t.build_target(&["//foo:foo"]).is_success();
    assert!(built, "{}", t.out_err().err_as_latin1());
    assert!(
        dump(
            &mut t,
            &["--rule_classes", "--rules", "--skyframe", "summary"]
        ),
        "{}",
        t.out_err().err_as_latin1()
    );
    let out = t.out_err().out_as_latin1();
    assert!(out.contains("filegroup"), "{out}");
    assert!(out.contains("RULE"), "{out}");
    assert!(out.contains("Node count"), "{out}");
}

/// `PrecomputedValue.toString` prints the wrapped value's own `toString`
/// (PrecomputedValue.java:136); Blaze prints it through the printer registered for the value's
/// type, and `dump.rs` treats a type without one as unreachable. After a build (every crate's
/// functions and printers registered), each precomputed variable's type has a printer.
/// `blaze_build_config::skyframe`'s private `STARLARK_SEMANTICS` has the type of
/// `blaze_sky_loading`'s, checked here.
///
/// PORT: no Java counterpart (Java's `toString` needs no registration).
#[test]
fn every_precomputed_variable_has_a_printer() {
    fn has_printer<T: std::any::Any + Send + Sync>(
        _: &blaze_skyframe::precomputed::Precomputed<T>,
    ) -> bool {
        blaze_skyframe::dump::has_precomputed_to_string::<T>()
    }
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "foo/BUILD",
        &["genrule(name = 'foo', outs = ['out'], cmd = 'touch $@')"],
    );
    t.add_options(&["--nobuild"]);
    let built = t.build_target(&["//foo:foo"]).is_success();
    assert!(built, "{}", t.out_err().err_as_latin1());
    let checks = [
        (
            "blaze_sky_loading::precomputed::VENDOR_DIRECTORY",
            has_printer(&blaze_sky_loading::precomputed::VENDOR_DIRECTORY),
        ),
        (
            "blaze_sky_loading::precomputed::BUILD_ID",
            has_printer(&blaze_sky_loading::precomputed::BUILD_ID),
        ),
        (
            "blaze_sky_loading::precomputed::ACTION_ENV",
            has_printer(&blaze_sky_loading::precomputed::ACTION_ENV),
        ),
        (
            "blaze_sky_loading::precomputed::STARLARK_SEMANTICS",
            has_printer(&blaze_sky_loading::precomputed::STARLARK_SEMANTICS),
        ),
        (
            "blaze_sky_loading::precomputed::PATH_PACKAGE_LOCATOR",
            has_printer(&blaze_sky_loading::precomputed::PATH_PACKAGE_LOCATOR),
        ),
        (
            "blaze_sky_loading::precomputed::REPOSITORY_OVERRIDES",
            has_printer(&blaze_sky_loading::precomputed::REPOSITORY_OVERRIDES),
        ),
        (
            "blaze_sky_loading::precomputed::AUTOLOAD_SYMBOLS",
            has_printer(&blaze_sky_loading::precomputed::AUTOLOAD_SYMBOLS),
        ),
        (
            "blaze_sky_loading::precomputed::DEFAULT_VISIBILITY",
            has_printer(&blaze_sky_loading::precomputed::DEFAULT_VISIBILITY),
        ),
        (
            "blaze_sky_loading::precomputed::CONFIG_SETTING_VISIBILITY_POLICY",
            has_printer(&blaze_sky_loading::precomputed::CONFIG_SETTING_VISIBILITY_POLICY),
        ),
        (
            "blaze_sky_loading::precomputed::LAZY_MACRO_EXPANSION_PACKAGES",
            has_printer(&blaze_sky_loading::precomputed::LAZY_MACRO_EXPANSION_PACKAGES),
        ),
        (
            "blaze_bzlmod::skyframe::precomputed::STARLARK_SEMANTICS",
            has_printer(&blaze_bzlmod::skyframe::precomputed::STARLARK_SEMANTICS),
        ),
        (
            "blaze_bzlmod::skyframe::precomputed::REGISTRIES",
            has_printer(&blaze_bzlmod::skyframe::precomputed::REGISTRIES),
        ),
        (
            "blaze_bzlmod::skyframe::precomputed::IGNORE_DEV_DEPS",
            has_printer(&blaze_bzlmod::skyframe::precomputed::IGNORE_DEV_DEPS),
        ),
        (
            "blaze_bzlmod::skyframe::precomputed::MODULE_OVERRIDES",
            has_printer(&blaze_bzlmod::skyframe::precomputed::MODULE_OVERRIDES),
        ),
        (
            "blaze_bzlmod::skyframe::precomputed::INJECTED_REPOSITORIES",
            has_printer(&blaze_bzlmod::skyframe::precomputed::INJECTED_REPOSITORIES),
        ),
        (
            "blaze_bzlmod::skyframe::precomputed::CHECK_DIRECT_DEPENDENCIES",
            has_printer(&blaze_bzlmod::skyframe::precomputed::CHECK_DIRECT_DEPENDENCIES),
        ),
        (
            "blaze_bzlmod::skyframe::precomputed::BAZEL_COMPATIBILITY_MODE",
            has_printer(&blaze_bzlmod::skyframe::precomputed::BAZEL_COMPATIBILITY_MODE),
        ),
        (
            "blaze_bzlmod::skyframe::precomputed::ALLOWED_YANKED_VERSIONS",
            has_printer(&blaze_bzlmod::skyframe::precomputed::ALLOWED_YANKED_VERSIONS),
        ),
        (
            "blaze_bzlmod::skyframe::precomputed::LOCKFILE_MODE",
            has_printer(&blaze_bzlmod::skyframe::precomputed::LOCKFILE_MODE),
        ),
        (
            "blaze_bzlmod::skyframe::precomputed::MODULE_MIRRORS",
            has_printer(&blaze_bzlmod::skyframe::precomputed::MODULE_MIRRORS),
        ),
        (
            "blaze_bzlmod::skyframe::precomputed::LAST_INVALIDATION",
            has_printer(&blaze_bzlmod::skyframe::precomputed::LAST_INVALIDATION),
        ),
        (
            "blaze_bzlmod::skyframe::precomputed::VENDOR_DIRECTORY",
            has_printer(&blaze_bzlmod::skyframe::precomputed::VENDOR_DIRECTORY),
        ),
        (
            "blaze_repo_rules::precomputed::FETCH_DISABLED",
            has_printer(&blaze_repo_rules::precomputed::FETCH_DISABLED),
        ),
        (
            "blaze_repo_rules::precomputed::FORCE_FETCH",
            has_printer(&blaze_repo_rules::precomputed::FORCE_FETCH),
        ),
        (
            "blaze_repo_rules::precomputed::FORCE_FETCH_CONFIGURE",
            has_printer(&blaze_repo_rules::precomputed::FORCE_FETCH_CONFIGURE),
        ),
        (
            "blaze_repo_rules::precomputed::IS_VENDOR_COMMAND",
            has_printer(&blaze_repo_rules::precomputed::IS_VENDOR_COMMAND),
        ),
        (
            "blaze_repo_rules::precomputed::REQUIRE_REPO_EXTENSION_METADATA",
            has_printer(&blaze_repo_rules::precomputed::REQUIRE_REPO_EXTENSION_METADATA),
        ),
        (
            "blaze_repo_rules::precomputed::REMOTE_EXECUTION_ENABLED",
            has_printer(&blaze_repo_rules::precomputed::REMOTE_EXECUTION_ENABLED),
        ),
        (
            "blaze_build_config::skyframe::BASELINE_CONFIGURATION",
            has_printer(&blaze_build_config::skyframe::BASELINE_CONFIGURATION),
        ),
        (
            "blaze_build_config::skyframe::BASELINE_EXEC_CONFIGURATION",
            has_printer(&blaze_build_config::skyframe::BASELINE_EXEC_CONFIGURATION),
        ),
        (
            "blaze_analysis::coverage_report_value::COVERAGE_REPORT_ACTIONS",
            has_printer(&blaze_analysis::coverage_report_value::COVERAGE_REPORT_ACTIONS),
        ),
        (
            "blaze_sky_top::action_lookup_conflict_finding_function::ACTION_CONFLICTS",
            has_printer(&blaze_sky_top::action_lookup_conflict_finding_function::ACTION_CONFLICTS),
        ),
    ];
    let missing: Vec<&str> = checks
        .iter()
        .filter(|(_, has)| !has)
        .map(|(name, _)| *name)
        .collect();
    assert!(missing.is_empty(), "no printer for {missing:?}");
}

/// `dumpValues` prints each value through its Java `toString` (AbstractInMemoryMemoizingEvaluator
/// .java:343); Blaze prints it through the printer registered for the value's type, and
/// `dump.rs` treats a type without one as unreachable. After a build (every crate's functions and
/// printers registered), each production value type (the `Key::Value` of every key outside the
/// test modules; ~/.cache/blaze/work/query-6/inventory/value-types.txt) has a printer.
///
/// Not listed, because no node of theirs is ever dumped:
/// - `TargetPatternErrorValue` and `PackageErrorValue`: their functions never return a value
///   (TargetPatternErrorFunction.java:33; PackageErrorFunction), as in Java;
/// - the `()` of `DUMMY_CYCLE_MARKER`: no function computes it, the key is only a cycle element
///   (ShortCircuitingCycleDetector.java:39);
/// - `CqueryTransitionResolverValue`: a Blaze-only node. The cquery output deletes its nodes
///   once it is done (blaze_cquery transitions_output_formatter_callback.rs, `close`, then an
///   evaluation of no roots); an interrupted or failed resolution only marks them
///   (`delete_computed_nodes`), and the mark is applied at the start of the next evaluation
///   (blaze_skyframe `Evaluator::delete`), which every later command's sync runs before a dump
///   walks the graph;
/// - `RuleContextForTestingValue`: the test harness's only;
/// - `blaze_skyframe::dump`'s own test types.
///
/// PORT: no Java counterpart (Java's `toString` needs no registration).
#[test]
fn every_value_type_has_a_printer() {
    fn has<T: std::any::Any + Send + Sync>() -> bool {
        blaze_skyframe::dump::has_to_string::<T>()
    }
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "foo/BUILD",
        &["genrule(name = 'foo', outs = ['out'], cmd = 'touch $@')"],
    );
    t.add_options(&["--nobuild"]);
    let built = t.build_target(&["//foo:foo"]).is_success();
    assert!(built, "{}", t.out_err().err_as_latin1());
    let checks = [
        ("blaze_sky_exec::action_execution_value::ActionExecutionValue", has::<blaze_sky_exec::action_execution_value::ActionExecutionValue>()),
        ("blaze_sky_top::action_lookup_conflict_finding_function::ActionLookupConflictFindingValue", has::<blaze_sky_top::action_lookup_conflict_finding_function::ActionLookupConflictFindingValue>()),
        ("blaze_sky_exec::artifact_function::ArtifactValue", has::<blaze_sky_exec::artifact_function::ArtifactValue>()),
        ("blaze_sky_exec::keys::ArtifactNestedSetValue", has::<blaze_sky_exec::keys::ArtifactNestedSetValue>()),
        ("blaze_analysis::aspect_value::AspectValue", has::<blaze_analysis::aspect_value::AspectValue>()),
        ("blaze_sky_exec::completion_function::AspectCompletionValue", has::<blaze_sky_exec::completion_function::AspectCompletionValue>()),
        ("std::sync::Arc<blaze_build_config::build_options::BuildOptions>", has::<std::sync::Arc<blaze_build_config::build_options::BuildOptions>>()),
        ("blaze_bzlmod_model::dep_graph::BazelDepGraphValue", has::<blaze_bzlmod_model::dep_graph::BazelDepGraphValue>()),
        ("blaze_repo_rules::bzlmod::bazel_fetch_all_function::BazelFetchAllValue", has::<blaze_repo_rules::bzlmod::bazel_fetch_all_function::BazelFetchAllValue>()),
        ("blaze_bzlmod_model::lockfile::BazelLockFileValue", has::<blaze_bzlmod_model::lockfile::BazelLockFileValue>()),
        ("blaze_bzlmod::inspector::BazelModuleInspectorValue", has::<blaze_bzlmod::inspector::BazelModuleInspectorValue>()),
        ("blaze_bzlmod_model::resolution::BazelModuleResolutionValue", has::<blaze_bzlmod_model::resolution::BazelModuleResolutionValue>()),
        ("blaze_bzlmod::skyframe::keys::BazelModTidyValue", has::<blaze_bzlmod::skyframe::keys::BazelModTidyValue>()),
        ("blaze_build_config::build_configuration_value::BuildConfigurationValue", has::<blaze_build_config::build_configuration_value::BuildConfigurationValue>()),
        ("blaze_build_config::build_configuration_key::BuildConfigurationKey", has::<blaze_build_config::build_configuration_key::BuildConfigurationKey>()),
        ("blaze_sky_exec::build_driver_function::BuildDriverValue", has::<blaze_sky_exec::build_driver_function::BuildDriverValue>()),
        ("blaze_build_config::build_options_scope_value::BuildOptionsScopeValue", has::<blaze_build_config::build_options_scope_value::BuildOptionsScopeValue>()),
        ("blaze_skyframe::precomputed::EnvironmentVariableValue", has::<blaze_skyframe::precomputed::EnvironmentVariableValue>()),
        ("blaze_sky_loading::prepare_deps::CollectPackagesUnderDirectoryValue", has::<blaze_sky_loading::prepare_deps::CollectPackagesUnderDirectoryValue>()),
        ("blaze_sky_loading::prepare_deps::CollectTargetsInPackageValue", has::<blaze_sky_loading::prepare_deps::CollectTargetsInPackageValue>()),
        ("blaze_analysis::configured_target_value::ConfiguredTargetValue", has::<blaze_analysis::configured_target_value::ConfiguredTargetValue>()),
        ("blaze_repo_rules::repository::directory_tree_digest::DirectoryTreeDigestValue", has::<blaze_repo_rules::repository::directory_tree_digest::DirectoryTreeDigestValue>()),
        ("blaze_skyframe::ErrorTransienceValue", has::<blaze_skyframe::ErrorTransienceValue>()),
        ("blaze_sky_analysis::flag_set_function::FlagSetValue", has::<blaze_sky_analysis::flag_set_function::FlagSetValue>()),
        ("blaze_rules::genquery::gen_query_package_provider::GenQueryScopeValue", has::<blaze_rules::genquery::gen_query_package_provider::GenQueryScopeValue>()),
        ("blaze_analysis::aspect_key_creator::LoadAspectsValue", has::<blaze_analysis::aspect_key_creator::LoadAspectsValue>()),
        ("blaze_repo_rules::bzlmod::repo_mapping_entries::ModuleExtensionRepoMappingEntriesValue", has::<blaze_repo_rules::bzlmod::repo_mapping_entries::ModuleExtensionRepoMappingEntriesValue>()),
        ("blaze_bzlmod::skyframe::keys::ModuleFileValue", has::<blaze_bzlmod::skyframe::keys::ModuleFileValue>()),
        ("blaze_sky_loading::recursive_pkg::PackageErrorMessageValue", has::<blaze_sky_loading::recursive_pkg::PackageErrorMessageValue>()),
        ("blaze_build_config::parsed_flags::ParsedFlagsValue", has::<blaze_build_config::parsed_flags::ParsedFlagsValue>()),
        ("blaze_build_config::platform::PlatformValue", has::<blaze_build_config::platform::PlatformValue>()),
        ("blaze_build_config::skyframe::PlatformMappingValue", has::<blaze_build_config::skyframe::PlatformMappingValue>()),
        ("blaze_skyframe::precomputed::PrecomputedValue", has::<blaze_skyframe::precomputed::PrecomputedValue>()),
        ("blaze_sky_loading::prepare_deps::PrepareDepsOfPatternValue", has::<blaze_sky_loading::prepare_deps::PrepareDepsOfPatternValue>()),
        ("blaze_sky_loading::prepare_deps::PrepareDepsOfPatternsValue", has::<blaze_sky_loading::prepare_deps::PrepareDepsOfPatternsValue>()),
        ("blaze_sky_loading::prepare_deps::PrepareDepsOfTargetsUnderDirectoryValue", has::<blaze_sky_loading::prepare_deps::PrepareDepsOfTargetsUnderDirectoryValue>()),
        ("blaze_sky_loading::project_function::ProjectValue", has::<blaze_sky_loading::project_function::ProjectValue>()),
        ("blaze_sky_loading::project_function::ProjectFilesLookupValue", has::<blaze_sky_loading::project_function::ProjectFilesLookupValue>()),
        ("blaze_sky_exec::recursive_filesystem_traversal_function::RecursiveFilesystemTraversalValue", has::<blaze_sky_exec::recursive_filesystem_traversal_function::RecursiveFilesystemTraversalValue>()),
        ("blaze_sky_loading::recursive_pkg::RecursivePkgValue", has::<blaze_sky_loading::recursive_pkg::RecursivePkgValue>()),
        ("blaze_sky_analysis::toolchains::registered_execution_platforms::RegisteredExecutionPlatformsValue", has::<blaze_sky_analysis::toolchains::registered_execution_platforms::RegisteredExecutionPlatformsValue>()),
        ("blaze_sky_analysis::toolchains::registered_toolchains::RegisteredToolchainsValue", has::<blaze_sky_analysis::toolchains::registered_toolchains::RegisteredToolchainsValue>()),
        ("std::sync::Arc<dyn blaze_bzlmod_model::Registry>", has::<std::sync::Arc<dyn blaze_bzlmod_model::Registry>>()),
        ("blaze_repo_rules::repository::repo_definition::RepoDefinitionValue", has::<blaze_repo_rules::repository::repo_definition::RepoDefinitionValue>()),
        ("blaze_bzlmod::skyframe::keys::RepoSpecValue", has::<blaze_bzlmod::skyframe::keys::RepoSpecValue>()),
        ("blaze_bzlmod::skyframe::keys::SingleExtensionValue", has::<blaze_bzlmod::skyframe::keys::SingleExtensionValue>()),
        ("blaze_repo_rules::bzlmod::single_extension_usages::SingleExtensionUsagesValue", has::<blaze_repo_rules::bzlmod::single_extension_usages::SingleExtensionUsagesValue>()),
        ("blaze_sky_analysis::toolchains::single_toolchain_resolution::SingleToolchainResolutionValue", has::<blaze_sky_analysis::toolchains::single_toolchain_resolution::SingleToolchainResolutionValue>()),
        ("blaze_analysis::config::starlark_transition::StarlarkBuildSettingsDetailsValue", has::<blaze_analysis::config::starlark_transition::StarlarkBuildSettingsDetailsValue>()),
        ("blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionValue", has::<blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionValue>()),
        ("blaze_sky_exec::completion_function::TargetCompletionValue", has::<blaze_sky_exec::completion_function::TargetCompletionValue>()),
        ("blaze_sky_top::target_pattern_phase::TargetPatternPhaseValue", has::<blaze_sky_top::target_pattern_phase::TargetPatternPhaseValue>()),
        ("blaze_sky_top::target_pattern_phase::TestExpansionValue", has::<blaze_sky_top::target_pattern_phase::TestExpansionValue>()),
        ("blaze_sky_exec::test_completion_function::TestCompletionValue", has::<blaze_sky_exec::test_completion_function::TestCompletionValue>()),
        ("blaze_sky_top::target_pattern_phase::TestsForTargetPatternValue", has::<blaze_sky_top::target_pattern_phase::TestsForTargetPatternValue>()),
        ("blaze_analysis::toolchains::unloaded_toolchain_context::UnloadedToolchainContextImpl", has::<blaze_analysis::toolchains::unloaded_toolchain_context::UnloadedToolchainContextImpl>()),
        ("blaze_analysis::aspect_key_creator::TopLevelAspectsValue", has::<blaze_analysis::aspect_key_creator::TopLevelAspectsValue>()),
        ("blaze_sky_loading::transitive_target::TransitiveTargetValue", has::<blaze_sky_loading::transitive_target::TransitiveTargetValue>()),
        ("blaze_sky_loading::transitive_traversal::TransitiveTraversalValue", has::<blaze_sky_loading::transitive_traversal::TransitiveTraversalValue>()),
        ("blaze_repo_rules::bzlmod::vendor_file_function::VendorFileValue", has::<blaze_repo_rules::bzlmod::vendor_file_function::VendorFileValue>()),
        ("blaze_bzlmod_model::registry::YankedVersionsValue", has::<blaze_bzlmod_model::registry::YankedVersionsValue>()),
        ("blaze_sky_loading::bzl_compile::BzlCompileValue", has::<blaze_sky_loading::bzl_compile::BzlCompileValue>()),
        ("blaze_sky_loading::bzl_load::BzlLoadValue", has::<blaze_sky_loading::bzl_load::BzlLoadValue>()),
        ("blaze_sky_loading::containing_package_lookup::ContainingPackageLookupValue", has::<blaze_sky_loading::containing_package_lookup::ContainingPackageLookupValue>()),
        ("blaze_sky_loading::directory_listing::DirectoryListingValue", has::<blaze_sky_loading::directory_listing::DirectoryListingValue>()),
        ("blaze_sky_loading::directory_listing::DirectoryListingStateValue", has::<blaze_sky_loading::directory_listing::DirectoryListingStateValue>()),
        ("blaze_sky_loading::package_pieces::PackagePieceValueForMacro", has::<blaze_sky_loading::package_pieces::PackagePieceValueForMacro>()),
        ("blaze_sky_loading::actions::file_value::FileValue", has::<blaze_sky_loading::actions::file_value::FileValue>()),
        ("blaze_sky_loading::actions::file_state_value::FileStateValue", has::<blaze_sky_loading::actions::file_state_value::FileStateValue>()),
        ("blaze_sky_loading::file_chain_uniqueness::EmptySkyValue", has::<blaze_sky_loading::file_chain_uniqueness::EmptySkyValue>()),
        ("blaze_sky_loading::globs::GlobValue", has::<blaze_sky_loading::globs::GlobValue>()),
        ("blaze_sky_loading::globs::GlobsValue", has::<blaze_sky_loading::globs::GlobsValue>()),
        ("blaze_sky_loading::ignored_subdirectories::IgnoredSubdirectoriesValue", has::<blaze_sky_loading::ignored_subdirectories::IgnoredSubdirectoriesValue>()),
        ("blaze_sky_loading::local_repository_lookup::LocalRepositoryLookupValue", has::<blaze_sky_loading::local_repository_lookup::LocalRepositoryLookupValue>()),
        ("blaze_sky_loading::package_pieces::MacroInstanceValue", has::<blaze_sky_loading::package_pieces::MacroInstanceValue>()),
        ("blaze_sky_loading::package_pieces::NonFinalizerPackagePiecesValue", has::<blaze_sky_loading::package_pieces::NonFinalizerPackagePiecesValue>()),
        ("blaze_sky_loading::package_function::PackageValue", has::<blaze_sky_loading::package_function::PackageValue>()),
        ("blaze_sky_loading::package_pieces::PackagePieceValueForBuildFile", has::<blaze_sky_loading::package_pieces::PackagePieceValueForBuildFile>()),
        ("blaze_sky_loading::package_pieces::PackageDeclarationsValue", has::<blaze_sky_loading::package_pieces::PackageDeclarationsValue>()),
        ("blaze_sky_loading::package_lookup::PackageLookupValue", has::<blaze_sky_loading::package_lookup::PackageLookupValue>()),
        ("blaze_sky_loading::repos::RepositoryDirectoryValue", has::<blaze_sky_loading::repos::RepositoryDirectoryValue>()),
        ("blaze_sky_loading::repos::RepositoryMappingValue", has::<blaze_sky_loading::repos::RepositoryMappingValue>()),
        ("blaze_sky_loading::repo_file::RepoFileValue", has::<blaze_sky_loading::repo_file::RepoFileValue>()),
        ("blaze_sky_loading::repo_file::RepoPackageArgsValue", has::<blaze_sky_loading::repo_file::RepoPackageArgsValue>()),
        ("blaze_sky_loading::starlark_builtins::StarlarkBuiltinsValue", has::<blaze_sky_loading::starlark_builtins::StarlarkBuiltinsValue>()),
        ("blaze_sky_loading::target_pattern_function::TargetPatternValue", has::<blaze_sky_loading::target_pattern_function::TargetPatternValue>()),
    ];
    let missing: Vec<&str> = checks
        .iter()
        .filter(|(_, has)| !has)
        .map(|(name, _)| *name)
        .collect();
    assert!(missing.is_empty(), "no printer for {missing:?}");
}

/// Not in the Java test class: `dump --memory` measures JVM objects (SkyframeMemoryDumper);
/// Blaze has none (ruled not applicable, root 2026-12-12, jdk-internal). The command fails as
/// Java's dumpSkyframeMemory failures do (SKYFRAME_MEMORY_DUMP_FAILED, exit code 7) instead of
/// crashing.
#[test]
fn memory_dump_fails_without_a_jvm_heap() {
    let mut t = BuildIntegrationTestCase::new();
    let result = t.dispatch(&["dump", "--memory=full,summary"]);
    assert!(!result.is_success());
    assert_eq!(result.get_exit_code().get_numeric_exit_code(), 7);
    assert!(
        t.out_err()
            .err_as_latin1()
            .contains("Cannot dump Skyframe memory: Blaze has no JVM heap to measure"),
        "{}",
        t.out_err().err_as_latin1()
    );
}
