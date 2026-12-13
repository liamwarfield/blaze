//! Port of `src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java`: BUILD-level tests for `--trim_test_configuration`, on the in-process
//! runtime (see `analysis_common`).

mod analysis_common;

use std::sync::Arc;

use analysis_common::Fixture;
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_build_config::fragments::test_configuration::TEST_CONFIGURATION;
use blaze_skyframe::SkyKey;

/// The `@Before` method `setUp`.
///
/// PORT: Java's `setRulesAvailableInTests(NATIVE_LIB_RULE)` adds the native rule `native_lib`
/// (TrimTestConfigurationTest.java:49) to the rule class provider; Blaze's runtime has no
/// `BlazeModule.initializeRuleClasses` hook (Java BlazeRuntime.java:1725) and builds its provider
/// with `BazelRuleClassProvider::create()`, so `native_lib` is missing and the tests that use it
/// are ignored. The tests here do not use it.
// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:61 TrimTestConfigurationTest.setUp
fn set_up() -> Fixture {
    let t = Fixture::new();
    t.write(
        "test/test.bzl",
        &[
            " ",
            "def _starlark_test_impl(ctx):",
            "    executable = ctx.actions.declare_file(ctx.label.name)",
            "    ctx.actions.write(executable, \"#!/bin/true\", is_executable = True)",
            "    return DefaultInfo(",
            "        executable = executable,",
            "    )",
            "",
            "starlark_test = rule(",
            "    implementation = _starlark_test_impl,",
            "    test = True,",
            "    executable = True,",
            "    attrs = {",
            "        \"deps\": attr.label_list(),",
            "        \"exec_deps\": attr.label_list(cfg = \"exec\"),",
            "    },",
            ")",
        ],
    );
    t.write(
        "test/lib.bzl",
        &[
            "def _starlark_lib_impl(ctx):",
            "    pass",
            "",
            "starlark_lib = rule(",
            "    implementation = _starlark_lib_impl,",
            "    attrs = {",
            "        \"deps\": attr.label_list(),",
            "        \"exec_deps\": attr.label_list(cfg = \"exec\"),",
            "    },",
            ")",
        ],
    );
    t
}

/// `getAnalysisResult().getTargetsToBuild()`: the top-level configured targets of the last
/// update.
///
/// PORT: Java's `AnalysisResult` is the in-process `BuildView.update` result; here the update is
/// a `build --nobuild` command, and its top-level targets are the ones its
/// `BuildResultListener` saw analyzed (`TopLevelTargetAnalyzedEvent`, posted for each target to
/// build).
fn targets_to_build(t: &Fixture) -> Vec<String> {
    t.t.get_build_result_listener()
        .get_analyzed_targets()
        .iter()
        .map(|ct| ct.get_label().to_string())
        .collect()
}

/// `getConfiguration(ct)`: the configuration of the configured target.
///
/// PORT: Java evaluates the configuration key; here its done node is read from the graph the last
/// update kept (the update evaluated it).
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:564 AnalysisTestCase.getConfiguration
fn get_configuration(t: &Fixture, label: &str) -> Arc<BuildConfigurationValue> {
    let ct = t.get_configured_target(label);
    let key = ct
        .get_configuration_key()
        .expect("a configured target with a configuration");
    let evaluator = t.t.get_kept_evaluator().expect("a kept graph");
    evaluator
        .get_existing_value(&SkyKey::new(key.clone()))
        .expect("the configuration's node")
        .downcast::<BuildConfigurationValue>()
        .unwrap_or_else(|_| panic!("not a BuildConfigurationValue"))
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:117 TrimTestConfigurationTest.flagOffDifferentTestOptions_ResultsInDifferentCTs
#[test]
#[ignore = "blocked: the test's BUILD uses native_lib, the native rule Java adds with setRulesAvailableInTests (TrimTestConfigurationTest.java:49); Blaze's runtime has no BlazeModule.initializeRuleClasses hook (Java BlazeRuntime.java:1725) and always uses BazelRuleClassProvider::create(); also needs getSkyframeEvaluatedTargetKeys (BuildViewForTesting.java:146)"]
fn flag_off_different_test_options_results_in_different_cts() {}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:210 TrimTestConfigurationTest.flagOffDifferentTestOptions_CacheCleared
#[test]
#[ignore = "blocked: the test's BUILD uses native_lib, the native rule Java adds with setRulesAvailableInTests (TrimTestConfigurationTest.java:49); Blaze's runtime has no BlazeModule.initializeRuleClasses hook (Java BlazeRuntime.java:1725) and always uses BazelRuleClassProvider::create(); also needs getSkyframeEvaluatedTargetKeys (BuildViewForTesting.java:146)"]
fn flag_off_different_test_options_cache_cleared() {}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:277 TrimTestConfigurationTest.flagOnDifferentTestOptions_SharesCTsForNonTestRules
#[test]
#[ignore = "blocked: the test's BUILD uses native_lib, the native rule Java adds with setRulesAvailableInTests (TrimTestConfigurationTest.java:49); Blaze's runtime has no BlazeModule.initializeRuleClasses hook (Java BlazeRuntime.java:1725) and always uses BazelRuleClassProvider::create(); also needs getSkyframeEvaluatedTargetKeys (BuildViewForTesting.java:146)"]
fn flag_on_different_test_options_shares_cts_for_non_test_rules() {}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:382 TrimTestConfigurationTest.flagOnDifferentTestOptions_CacheKeptBetweenRuns
#[test]
#[ignore = "blocked: the test's BUILD uses native_lib, the native rule Java adds with setRulesAvailableInTests (TrimTestConfigurationTest.java:49); Blaze's runtime has no BlazeModule.initializeRuleClasses hook (Java BlazeRuntime.java:1725) and always uses BazelRuleClassProvider::create(); also needs getSkyframeEvaluatedTargetKeys (BuildViewForTesting.java:146)"]
fn flag_on_different_test_options_cache_kept_between_runs() {}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:454 TrimTestConfigurationTest.flagOnDifferentNonTestOptions_CacheCleared
#[test]
#[ignore = "blocked: the test's BUILD uses native_lib, the native rule Java adds with setRulesAvailableInTests (TrimTestConfigurationTest.java:49); Blaze's runtime has no BlazeModule.initializeRuleClasses hook (Java BlazeRuntime.java:1725) and always uses BazelRuleClassProvider::create(); also needs getSkyframeEvaluatedTargetKeys (BuildViewForTesting.java:146)"]
fn flag_on_different_non_test_options_cache_cleared() {}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:521 TrimTestConfigurationTest.flagOffToOn_CacheCleared
#[test]
#[ignore = "blocked: the test's BUILD uses native_lib, the native rule Java adds with setRulesAvailableInTests (TrimTestConfigurationTest.java:49); Blaze's runtime has no BlazeModule.initializeRuleClasses hook (Java BlazeRuntime.java:1725) and always uses BazelRuleClassProvider::create(); also needs getSkyframeEvaluatedTargetKeys (BuildViewForTesting.java:146)"]
fn flag_off_to_on_cache_cleared() {}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:586 TrimTestConfigurationTest.flagOnToOff_CacheCleared
#[test]
#[ignore = "blocked: the test's BUILD uses native_lib, the native rule Java adds with setRulesAvailableInTests (TrimTestConfigurationTest.java:49); Blaze's runtime has no BlazeModule.initializeRuleClasses hook (Java BlazeRuntime.java:1725) and always uses BazelRuleClassProvider::create(); also needs getSkyframeEvaluatedTargetKeys (BuildViewForTesting.java:146)"]
fn flag_on_to_off_cache_cleared() {}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:651 TrimTestConfigurationTest.flagOnDynamicConfigsNotrimExecDeps_AreNotAnalyzedAnyExtraTimes
#[test]
#[ignore = "blocked: the test's BUILD uses native_lib, the native rule Java adds with setRulesAvailableInTests (TrimTestConfigurationTest.java:49); Blaze's runtime has no BlazeModule.initializeRuleClasses hook (Java BlazeRuntime.java:1725) and always uses BazelRuleClassProvider::create(); also needs getSkyframeEvaluatedTargetKeys (BuildViewForTesting.java:146)"]
fn flag_on_dynamic_configs_notrim_exec_deps_are_not_analyzed_any_extra_times() {}

/// The `test/BUILD` of the two config_setting tests.
fn write_config_setting_build(t: &Fixture) {
    t.write(
        "test/BUILD",
        &[
            "load(\":lib.bzl\", \"starlark_lib\")",
            "load(\":test.bzl\", \"starlark_test\")",
            "",
            "config_setting(",
            "    name = \"test_mode\",",
            "    values = {\"test_arg\": \"TypeA\"},",
            ")",
            "",
            "starlark_test(",
            "    name = \"starlark_test\",",
            "    deps = select({",
            "        \":test_mode\": [\":starlark_shared_dep\"],",
            "        \"//conditions:default\": [],",
            "    }),",
            ")",
            "",
            "starlark_lib(",
            "    name = \"starlark_dep\",",
            "    deps = select({",
            "        \":test_mode\": [\":starlark_shared_dep\"],",
            "        \"//conditions:default\": [],",
            "    }),",
            ")",
            "",
            "starlark_lib(",
            "    name = \"starlark_shared_dep\",",
            ")",
        ],
    );
}

/// The `test/BUILD` of the tests with a testonly library depending on a test.
fn write_lib_with_test_dep_build(t: &Fixture) {
    t.write(
        "test/BUILD",
        &[
            "load(\":lib.bzl\", \"starlark_lib\")",
            "load(\":test.bzl\", \"starlark_test\")",
            "",
            "starlark_lib(",
            "    name = \"starlark_dep\",",
            "    testonly = 1,",
            "    deps = [\":starlark_test\"],",
            ")",
            "",
            "starlark_test(",
            "    name = \"starlark_test\",",
            ")",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:736 TrimTestConfigurationTest.flagOffConfigSetting_CanInspectTestOptions
#[test]
fn flag_off_config_setting_can_inspect_test_options() {
    let mut t = set_up();
    write_config_setting_build(&t);
    t.use_configuration(&[
        "--notrim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeA",
    ]);
    t.update(&[
        "//test:test_mode",
        "//test:starlark_test",
        "//test:starlark_dep",
    ])
    .expect("update");
    // All 3 targets (top level, under a test, under a non-test) should successfully analyze.
    assert_eq!(targets_to_build(&t).len(), 3, "{:?}", targets_to_build(&t));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:775 TrimTestConfigurationTest.flagOnConfigSetting_skipsTryingToInspectTestOptions
#[test]
fn flag_on_config_setting_skips_trying_to_inspect_test_options() {
    let mut t = set_up();
    write_config_setting_build(&t);
    t.use_configuration(&[
        "--trim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeA",
    ]);
    t.update(&["//test:starlark_dep"]).expect("update");
    assert_eq!(targets_to_build(&t).len(), 1, "{:?}", targets_to_build(&t));

    t.update(&["//test:test_mode", "//test:starlark_test"])
        .expect("update");
    // When reached through only test targets (top level, under a test) analysis should succeed
    assert_eq!(targets_to_build(&t).len(), 2, "{:?}", targets_to_build(&t));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:817 TrimTestConfigurationTest.flagOffNonTestTargetWithTestDependencies_IsPermitted
#[test]
fn flag_off_non_test_target_with_test_dependencies_is_permitted() {
    let mut t = set_up();
    write_lib_with_test_dep_build(&t);
    t.use_configuration(&[
        "--notrim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeA",
    ]);
    t.update(&["//test:starlark_dep"]).expect("update");
    assert!(!targets_to_build(&t).is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:840 TrimTestConfigurationTest.flagOnNonTestTargetWithTestDependencies_IsPermitted
#[test]
fn flag_on_non_test_target_with_test_dependencies_is_permitted() {
    let mut t = set_up();
    // reporter.removeHandler(failFastHandler): error events do not fail the test by themselves.
    write_lib_with_test_dep_build(&t);
    t.use_configuration(&[
        "--trim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeA",
    ]);
    t.update(&["//test:starlark_dep"]).expect("update");
    assert!(!targets_to_build(&t).is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:864 TrimTestConfigurationTest.flagOnNonTestTargetWithTestSuiteDependencies_IsPermitted
#[test]
fn flag_on_non_test_target_with_test_suite_dependencies_is_permitted() {
    let mut t = set_up();
    t.write(
        "test/BUILD",
        &[
            "load(\":lib.bzl\", \"starlark_lib\")",
            "load(\":test.bzl\", \"starlark_test\")",
            "",
            "starlark_lib(",
            "    name = \"starlark_dep\",",
            "    testonly = 1,",
            "    deps = [\":a_test_suite\"],",
            ")",
            "",
            "starlark_test(",
            "    name = \"starlark_test\",",
            ")",
            "",
            "test_suite(",
            "    name = \"a_test_suite\",",
            "    tests = [\":starlark_test\"],",
            ")",
        ],
    );
    t.use_configuration(&[
        "--trim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeA",
    ]);
    t.update(&["//test:starlark_dep"]).expect("update");
    assert!(!targets_to_build(&t).is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:893 TrimTestConfigurationTest.flagOnNonTestTargetWithJavaTestDependencies_IsPermitted
#[test]
#[ignore = "needs AnalysisMock's builtin modules in the integration harness, or @remote_java_tools; root 2026-12-12 (the analysis_common workspace has no @rules_java: No repository visible as '@rules_java' from main repository)"]
fn flag_on_non_test_target_with_java_test_dependencies_is_permitted() {
    let mut t = set_up();
    t.write(
        "test/BUILD",
        &[
            "load(\"@rules_java//java:defs.bzl\", \"java_test\")",
            "load(\":lib.bzl\", \"starlark_lib\")",
            "",
            "starlark_lib(",
            "    name = \"starlark_dep\",",
            "    testonly = 1,",
            "    deps = [\":JavaTest\"],",
            ")",
            "",
            "java_test(",
            "    name = \"JavaTest\",",
            "    srcs = [\"JavaTest.java\"],",
            "    test_class = \"test.JavaTest\",",
            ")",
        ],
    );
    t.use_configuration(&[
        "--trim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeA",
        "--experimental_google_legacy_api",
    ]);
    t.update(&["//test:starlark_dep"]).expect("update");
    assert!(!targets_to_build(&t).is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:923 TrimTestConfigurationTest.flagOnTestSuiteWithTestDependencies_CanBeAnalyzed
#[test]
fn flag_on_test_suite_with_test_dependencies_can_be_analyzed() {
    let mut t = set_up();
    t.write(
        "test/BUILD",
        &[
            "load(\":lib.bzl\", \"starlark_lib\")",
            "load(\":test.bzl\", \"starlark_test\")",
            "",
            "test_suite(",
            "    name = \"suite\",",
            "    tests = [",
            "        \":starlark_test\",",
            "        \":suite_2\",",
            "    ],",
            ")",
            "",
            "test_suite(",
            "    name = \"suite_2\",",
            "    tests = [",
            "        \":starlark_test_2\",",
            "        \":starlark_test_3\",",
            "    ],",
            ")",
            "",
            "starlark_test(",
            "    name = \"starlark_test\",",
            ")",
            "",
            "starlark_test(",
            "    name = \"starlark_test_2\",",
            ")",
            "",
            "starlark_test(",
            "    name = \"starlark_test_3\",",
            ")",
        ],
    );
    t.use_configuration(&[
        "--trim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeA",
    ]);
    t.update(&["//test:suite", "//test:suite_2"])
        .expect("update");
    assert_eq!(targets_to_build(&t).len(), 2, "{:?}", targets_to_build(&t));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:964 TrimTestConfigurationTest.flagOnNonTestTargetWithTestDependencies_isTrimmed
#[test]
fn flag_on_non_test_target_with_test_dependencies_is_trimmed() {
    let mut t = set_up();
    write_lib_with_test_dep_build(&t);
    t.use_configuration(&[
        "--trim_test_configuration",
        "--noexperimental_retain_test_configuration_across_testonly",
    ]);
    t.update(&["//test:starlark_dep"]).expect("update");
    assert!(!get_configuration(&t, "//test:starlark_dep").has_fragment(&TEST_CONFIGURATION));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:989 TrimTestConfigurationTest.flagOnNonTestTargetWithTestDependencies_isNotTrimmedWithExperimentalFlag
#[test]
fn flag_on_non_test_target_with_test_dependencies_is_not_trimmed_with_experimental_flag() {
    let mut t = set_up();
    write_lib_with_test_dep_build(&t);
    t.use_configuration(&[
        "--trim_test_configuration",
        "--experimental_retain_test_configuration_across_testonly",
    ]);
    t.update(&["//test:starlark_dep"]).expect("update");
    assert!(get_configuration(&t, "//test:starlark_dep").has_fragment(&TEST_CONFIGURATION));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:1015 TrimTestConfigurationTest.flagOnNonTestTargetWithMagicTransitiveConfigs_isNotTrimmed
#[test]
fn flag_on_non_test_target_with_magic_transitive_configs_is_not_trimmed() {
    let mut t = set_up();
    t.write(
        "test/BUILD",
        &[
            "load(\":lib.bzl\", \"starlark_lib\")",
            "load(\":test.bzl\", \"starlark_test\")",
            "",
            "starlark_lib(",
            "    name = \"starlark_dep\",",
            "    testonly = 1,",
            "    transitive_configs = [\"//command_line_option/fragment:test\"],",
            "    deps = [],",
            ")",
        ],
    );
    t.use_configuration(&["--trim_test_configuration"]);
    t.update(&["//test:starlark_dep"]).expect("update");
    assert!(get_configuration(&t, "//test:starlark_dep").has_fragment(&TEST_CONFIGURATION));
}
