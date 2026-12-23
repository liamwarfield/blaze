//! Port of `src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java`: BUILD-level tests for `--trim_test_configuration`, on the in-process
//! runtime (see `analysis_common`).

mod analysis_common;

use std::sync::Arc;

use analysis_common::Fixture;
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_build_config::fragments::test_configuration::TEST_CONFIGURATION;
use blaze_skyframe::SkyKey;

/// `NATIVE_LIB_RULE`, given to the rule class provider by a test module (Java:
/// `setRulesAvailableInTests(NATIVE_LIB_RULE)`).
// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:49 TrimTestConfigurationTest.NATIVE_LIB_RULE
fn native_lib_rule() -> blaze_sky_top::testing::test_rule_class_provider::MockRule {
    use blaze_packages::attribute::TransitionFactory;
    use blaze_packages::native_rules::base_rule_classes::NativeBuildRule;
    use blaze_packages::types::{FileTypeSet, Type};
    use blaze_sky_top::testing::test_rule_class_provider::{MockRule, attribute};
    MockRule::new(|| {
        MockRule::ancestor(&[NativeBuildRule::CLASS]).define(
            "native_lib",
            vec![
                attribute("deps", Type::LabelList, |a| {
                    a.allowed_file_types(FileTypeSet::of(Vec::new()));
                }),
                attribute("exec_deps", Type::LabelList, |a| {
                    // ExecutionTransitionFactory.createFactory()
                    a.cfg(TransitionFactory::Exec { exec_group: None })
                        .allowed_file_types(FileTypeSet::of(Vec::new()));
                }),
            ],
        )
    })
}

/// The module that adds [`native_lib_rule`] to the server's rule class provider.
struct NativeLibRuleModule;

impl blaze_runtime::module::BlazeModule for NativeLibRuleModule {
    fn name(&self) -> &'static str {
        "TrimTestConfigurationTest.NativeLibRuleModule"
    }

    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:196 BlazeModule.initializeRuleClasses
    fn initialize_rule_classes(
        &self,
        builder: &mut blaze_sky_top::rule_class_providers::ConfiguredRuleClassProviderBuilder,
    ) {
        builder.add_rule_definition(native_lib_rule());
    }
}

/// `assertNumberOfConfigurationsOfTargets(keys, targetsWithCounts)`: for each label, how many of
/// the configured target keys have it.
// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:99 TrimTestConfigurationTest.assertNumberOfConfigurationsOfTargets

fn assert_number_of_configurations_of_targets(
    keys: &[SkyKey],
    targets_with_counts: &[(&str, usize)],
) {
    use blaze_analysis::configured_target_key::ConfiguredTargetKey;
    let actual_set: Vec<blaze_cmdline::Label> = keys
        .iter()
        .filter_map(|key| key.downcast::<ConfiguredTargetKey>())
        .map(|key| key.get_label().clone())
        .collect();
    let expected: Vec<(blaze_cmdline::Label, usize)> = targets_with_counts
        .iter()
        .map(|(label, count)| {
            (
                blaze_cmdline::Label::parse_canonical_unchecked(label),
                *count,
            )
        })
        .collect();
    let actual: Vec<(blaze_cmdline::Label, usize)> = expected
        .iter()
        .map(|(label, _)| {
            (
                label.clone(),
                actual_set.iter().filter(|l| *l == label).count(),
            )
        })
        .collect();
    assert_eq!(actual, expected);
}

/// The `@Before` method `setUp`.
///
/// PORT: Java's `setRulesAvailableInTests(NATIVE_LIB_RULE)` adds the native rule `native_lib`
/// (TrimTestConfigurationTest.java:49) to the rule class provider; here the fixture's runtime
/// has a test module that adds it in `initialize_rule_classes` (BlazeRuntime.java:1725).
// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:61 TrimTestConfigurationTest.setUp
fn set_up() -> Fixture {
    let mut t = Fixture::new_with_modules(vec![Arc::new(NativeLibRuleModule)]);
    // setRulesAvailableInTests ends with an update of no labels (AnalysisTestCase.java:693), which
    // evaluates the build-info key before the test's own updates.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:656 AnalysisTestCase.setRulesAvailableInTests
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:682 AnalysisTestCase.setRulesAndAspectsAvailableInTests
    update(&mut t, &[]);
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

/// `scratch.file("test/BUILD", ...)` with the diamond under `//test:suite` that seven of the tests
/// write (each Java test repeats the text).
fn write_diamond_build(t: &Fixture) {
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
            "    ],",
            ")",
            "",
            "starlark_test(",
            "    name = \"starlark_test\",",
            "    deps = [",
            "        \":native_dep\",",
            "        \":starlark_dep\",",
            "    ],",
            ")",
            "",
            "native_lib(",
            "    name = \"native_dep\",",
            "    deps = [",
            "        \"starlark_shared_dep\",",
            "        \":native_shared_dep\",",
            "    ],",
            ")",
            "",
            "starlark_lib(",
            "    name = \"starlark_dep\",",
            "    deps = [",
            "        \"starlark_shared_dep\",",
            "        \":native_shared_dep\",",
            "    ],",
            ")",
            "",
            "native_lib(",
            "    name = \"native_shared_dep\",",
            ")",
            "",
            "starlark_lib(",
            "    name = \"starlark_shared_dep\",",
            ")",
        ],
    );
}

/// `update(labels...)`, which throws when loading or analysis fails.
fn update(t: &mut Fixture, labels: &[&str]) {
    t.update(labels)
        .unwrap_or_else(|()| panic!("update of {labels:?} failed"));
}

/// `LinkedHashSet.addAll`: appends the keys not yet in the set.
fn add_all(set: &mut Vec<SkyKey>, keys: Vec<SkyKey>) {
    for key in keys {
        if !set.contains(&key) {
            set.push(key);
        }
    }
}

/// The lookup keys of the configured targets of [`Fixture::get_skyframe_evaluated_target_keys`].
// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:369 TrimTestConfigurationTest.getEvaluatedTargetValueKeys
fn get_evaluated_target_value_keys(t: &Fixture) -> Vec<SkyKey> {
    use blaze_analysis::configured_target_key::ConfiguredTargetKey;
    use blaze_analysis::configured_target_value::ConfiguredTargetValue;
    let keys = t.get_skyframe_evaluated_target_keys();
    let evaluator = t.t.get_kept_evaluator().expect("a kept graph");
    let mut result = Vec::new();
    for key in keys {
        let value = evaluator
            .get_existing_value(&key)
            .unwrap_or_else(|| panic!("no value of {key:?}"))
            .downcast::<ConfiguredTargetValue>()
            .unwrap_or_else(|_| panic!("ClassCastException: the value of {key:?}"));
        let lookup_key = value
            .get_configured_target()
            .get_lookup_key()
            .as_any()
            .downcast_ref::<ConfiguredTargetKey>()
            .expect("a configured target's lookup key")
            .clone();
        add_all(&mut result, vec![SkyKey::new(lookup_key)]);
    }
    result
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:117 TrimTestConfigurationTest.flagOffDifferentTestOptions_ResultsInDifferentCTs
#[test]
fn flag_off_different_test_options_results_in_different_cts() {
    let mut t = set_up();
    write_diamond_build(&t);
    t.use_configuration(&[
        "--notrim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeA",
    ]);
    update(
        &mut t,
        &[
            "//test:suite",
            "//test:starlark_test",
            "//test:native_dep",
            "//test:starlark_dep",
            "//test:native_shared_dep",
            "//test:starlark_shared_dep",
        ],
    );
    let mut visited_targets = Vec::new();
    add_all(&mut visited_targets, t.get_skyframe_evaluated_target_keys());
    // The top-level targets are the ones in the diamond under //test:suite.
    assert_number_of_configurations_of_targets(
        &visited_targets,
        &[
            ("//test:suite", 1),
            ("//test:starlark_test", 1),
            ("//test:native_dep", 1),
            ("//test:starlark_dep", 1),
            ("//test:native_shared_dep", 1),
            ("//test:starlark_shared_dep", 1),
        ],
    );

    t.use_configuration(&[
        "--notrim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeB",
    ]);
    update(
        &mut t,
        &[
            "//test:suite",
            "//test:starlark_test",
            "//test:native_dep",
            "//test:starlark_dep",
            "//test:native_shared_dep",
            "//test:starlark_shared_dep",
        ],
    );
    add_all(&mut visited_targets, t.get_skyframe_evaluated_target_keys());
    // No overlap between the two runs: every target was built in a second version.
    assert_number_of_configurations_of_targets(
        &visited_targets,
        &[
            ("//test:suite", 2),
            ("//test:starlark_test", 2),
            ("//test:native_dep", 2),
            ("//test:starlark_dep", 2),
            ("//test:native_shared_dep", 2),
            ("//test:starlark_shared_dep", 2),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:210 TrimTestConfigurationTest.flagOffDifferentTestOptions_CacheCleared
#[test]
fn flag_off_different_test_options_cache_cleared() {
    let mut t = set_up();
    write_diamond_build(&t);
    t.use_configuration(&[
        "--notrim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeA",
    ]);
    update(&mut t, &["//test:suite"]);
    t.use_configuration(&[
        "--notrim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeB",
    ]);
    update(&mut t, &["//test:suite"]);
    t.use_configuration(&[
        "--notrim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeA",
    ]);
    update(&mut t, &["//test:suite"]);
    // No overlap between the first and third runs: every target was analyzed again.
    assert_number_of_configurations_of_targets(
        &t.get_skyframe_evaluated_target_keys(),
        &[
            ("//test:suite", 1),
            ("//test:starlark_test", 1),
            ("//test:native_dep", 1),
            ("//test:starlark_dep", 1),
            ("//test:native_shared_dep", 1),
            ("//test:starlark_shared_dep", 1),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:277 TrimTestConfigurationTest.flagOnDifferentTestOptions_SharesCTsForNonTestRules
#[test]
fn flag_on_different_test_options_shares_cts_for_non_test_rules() {
    let mut t = set_up();
    write_diamond_build(&t);
    t.use_configuration(&[
        "--trim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeA",
    ]);
    update(
        &mut t,
        &[
            "//test:suite",
            "//test:starlark_test",
            "//test:native_dep",
            "//test:starlark_dep",
            "//test:native_shared_dep",
            "//test:starlark_shared_dep",
        ],
    );
    let mut visited_target_keys = Vec::new();
    add_all(
        &mut visited_target_keys,
        get_evaluated_target_value_keys(&t),
    );
    // The top-level targets are the ones in the diamond under //test:suite.
    assert_number_of_configurations_of_targets(
        &visited_target_keys,
        &[
            ("//test:suite", 1),
            ("//test:starlark_test", 1),
            ("//test:native_dep", 1),
            ("//test:starlark_dep", 1),
            ("//test:native_shared_dep", 1),
            ("//test:starlark_shared_dep", 1),
        ],
    );

    t.use_configuration(&[
        "--trim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeB",
    ]);
    update(
        &mut t,
        &[
            "//test:suite",
            "//test:starlark_test",
            "//test:native_dep",
            "//test:starlark_dep",
            "//test:native_shared_dep",
            "//test:starlark_shared_dep",
        ],
    );
    add_all(
        &mut visited_target_keys,
        get_evaluated_target_value_keys(&t),
    );
    // The non-test rules matched between the two runs: only the test targets were built again.
    assert_number_of_configurations_of_targets(
        &visited_target_keys,
        &[
            ("//test:suite", 2),
            ("//test:starlark_test", 2),
            ("//test:native_dep", 1),
            ("//test:starlark_dep", 1),
            ("//test:native_shared_dep", 1),
            ("//test:starlark_shared_dep", 1),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:382 TrimTestConfigurationTest.flagOnDifferentTestOptions_CacheKeptBetweenRuns
#[test]
fn flag_on_different_test_options_cache_kept_between_runs() {
    let mut t = set_up();
    write_diamond_build(&t);
    t.use_configuration(&[
        "--trim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeA",
    ]);
    update(&mut t, &["//test:suite"]);
    t.use_configuration(&[
        "--trim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeB",
    ]);
    update(&mut t, &["//test:suite"]);
    // The non-test rules were cached from the last run and not analyzed again.
    assert_number_of_configurations_of_targets(
        &t.get_skyframe_evaluated_target_keys(),
        &[
            ("//test:native_dep", 0),
            ("//test:starlark_dep", 0),
            ("//test:native_shared_dep", 0),
            ("//test:starlark_shared_dep", 0),
        ],
    );
    t.use_configuration(&[
        "--trim_test_configuration",
        "--noexpand_test_suites",
        "--test_arg=TypeA",
    ]);
    update(&mut t, &["//test:suite"]);
    // The test rules were cached from the first run and not analyzed again.
    assert_number_of_configurations_of_targets(
        &t.get_skyframe_evaluated_target_keys(),
        &[("//test:suite", 0), ("//test:starlark_test", 0)],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:454 TrimTestConfigurationTest.flagOnDifferentNonTestOptions_CacheCleared
#[test]
fn flag_on_different_non_test_options_cache_cleared() {
    let mut t = set_up();
    write_diamond_build(&t);
    t.use_configuration(&[
        "--trim_test_configuration",
        "--noexpand_test_suites",
        "--define=Test=TypeA",
    ]);
    update(&mut t, &["//test:suite"]);
    t.use_configuration(&[
        "--trim_test_configuration",
        "--noexpand_test_suites",
        "--define=Test=TypeB",
    ]);
    update(&mut t, &["//test:suite"]);
    t.use_configuration(&[
        "--trim_test_configuration",
        "--noexpand_test_suites",
        "--define=Test=TypeA",
    ]);
    update(&mut t, &["//test:suite"]);
    // No overlap between the first and third runs: every target was analyzed again.
    assert_number_of_configurations_of_targets(
        &t.get_skyframe_evaluated_target_keys(),
        &[
            ("//test:suite", 1),
            ("//test:starlark_test", 1),
            ("//test:native_dep", 1),
            ("//test:starlark_dep", 1),
            ("//test:native_shared_dep", 1),
            ("//test:starlark_shared_dep", 1),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:521 TrimTestConfigurationTest.flagOffToOn_CacheCleared
#[test]
fn flag_off_to_on_cache_cleared() {
    let mut t = set_up();
    write_diamond_build(&t);
    t.use_configuration(&["--notrim_test_configuration", "--noexpand_test_suites"]);
    update(&mut t, &["//test:suite"]);
    t.use_configuration(&["--trim_test_configuration", "--noexpand_test_suites"]);
    update(&mut t, &["//test:suite"]);
    // No overlap between the two runs: every target was analyzed again.
    assert_number_of_configurations_of_targets(
        &t.get_skyframe_evaluated_target_keys(),
        &[
            ("//test:suite", 1),
            ("//test:starlark_test", 1),
            ("//test:native_dep", 1),
            ("//test:starlark_dep", 1),
            ("//test:native_shared_dep", 1),
            ("//test:starlark_shared_dep", 1),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:586 TrimTestConfigurationTest.flagOnToOff_CacheCleared
#[test]
fn flag_on_to_off_cache_cleared() {
    let mut t = set_up();
    write_diamond_build(&t);
    t.use_configuration(&["--trim_test_configuration", "--noexpand_test_suites"]);
    update(&mut t, &["//test:suite"]);
    t.use_configuration(&["--notrim_test_configuration", "--noexpand_test_suites"]);
    update(&mut t, &["//test:suite"]);
    // No overlap between the two runs: every target was analyzed again.
    assert_number_of_configurations_of_targets(
        &t.get_skyframe_evaluated_target_keys(),
        &[
            ("//test:suite", 1),
            ("//test:starlark_test", 1),
            ("//test:native_dep", 1),
            ("//test:starlark_dep", 1),
            ("//test:native_shared_dep", 1),
            ("//test:starlark_shared_dep", 1),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/test/TrimTestConfigurationTest.java:651 TrimTestConfigurationTest.flagOnDynamicConfigsNotrimExecDeps_AreNotAnalyzedAnyExtraTimes
#[test]
fn flag_on_dynamic_configs_notrim_exec_deps_are_not_analyzed_any_extra_times() {
    let mut t = set_up();
    t.write(
        "test/BUILD",
        &[
            "load(':lib.bzl', 'starlark_lib')",
            "load(':test.bzl', 'starlark_test')",
            "",
            "starlark_test(",
            "    name = 'starlark_outer_test',",
            "    exec_deps = [':starlark_test'],",
            "    deps = [':starlark_test'],",
            ")",
            "",
            "starlark_test(",
            "    name = 'starlark_test',",
            "    exec_deps = [':native_dep', ':starlark_dep'],",
            "    deps = [':native_dep', ':starlark_dep'],",
            ")",
            "",
            "native_lib(",
            "    name = 'native_dep',",
            "    exec_deps = [':native_shared_dep', 'starlark_shared_dep'],",
            "    deps = ['starlark_shared_dep', ':native_shared_dep'],",
            ")",
            "",
            "starlark_lib(",
            "    name = 'starlark_dep',",
            "    exec_deps = [':native_shared_dep', 'starlark_shared_dep'],",
            "    deps = ['starlark_shared_dep', ':native_shared_dep'],",
            ")",
            "",
            "native_lib(",
            "    name = 'native_shared_dep',",
            ")",
            "",
            "starlark_lib(",
            "    name = 'starlark_shared_dep',",
            ")",
        ],
    );
    t.use_configuration(&["--trim_test_configuration"]);
    update(
        &mut t,
        &[
            "//test:starlark_outer_test",
            "//test:starlark_test",
            "//test:native_dep",
            "//test:starlark_dep",
            "//test:native_shared_dep",
            "//test:starlark_shared_dep",
        ],
    );
    let mut visited_targets = Vec::new();
    add_all(&mut visited_targets, t.get_skyframe_evaluated_target_keys());
    assert_number_of_configurations_of_targets(
        &visited_targets,
        &[
            // Top-level and exec.
            ("//test:starlark_test", 2),
            // Target and exec.
            ("//test:native_dep", 2),
            ("//test:starlark_dep", 2),
            ("//test:native_shared_dep", 2),
            ("//test:starlark_shared_dep", 2),
        ],
    );
}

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
