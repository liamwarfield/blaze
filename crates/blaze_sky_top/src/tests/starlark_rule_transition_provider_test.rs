//! Port of `src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java`
//! (a `BuildViewTestCase`): Starlark rule transitions (`StarlarkRuleTransitionProvider`).

use std::sync::Arc;

use blaze_analysis::config::build_option_details::BuildOptionDetails;
use blaze_analysis::config::transitions::{RuleTransitionData, create_rule_transition};
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::providers::required_config_fragments_provider::RequiredConfigFragmentsProvider;
use blaze_analysis::required_fragments_util::add_required_fragments;
use blaze_analysis::rule::rule_error_consumer::AnalysisRootCauseEvent;
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_build_config::build_options::{BuildOptions, StarlarkOptionValue};
use blaze_build_config::fragment_options_class::{FragmentOptionsClass, TEST_OPTIONS};
use blaze_cmdline::Label;
use blaze_optdefs::fragment::cpp_options::CppOptions;
use blaze_optdefs::fragment::platform_options::PlatformOptions;
use indexmap::IndexMap;

use crate::testing::analysis_mock::{PLATFORM_LABEL, TOOLS_REPOSITORY_SCRATCH};
use crate::testing::dummy_test_fragment::{
    DUMMY_TEST_FRAGMENT, DummyTestOptions, UnreadableStringBox, dummy_test_options,
};
use crate::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, TestRuleClassProvider,
};
use crate::testing::{BuildViewTestCase, create_module_key};

/// `createRuleClassProvider()`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:58 StarlarkRuleTransitionProviderTest.createRuleClassProvider
fn set_up() -> BuildViewTestCase {
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    TestRuleClassProvider::add_standard_rules(&mut builder);
    builder.add_configuration_fragment(&DUMMY_TEST_FRAGMENT);
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());
    t
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:460 StarlarkRuleTransitionProviderTest.CUTE_ANIMAL_DEFAULT
const CUTE_ANIMAL_DEFAULT: &str = "cows produce more milk when they listen to soothing music";

/// `Iterables.getOnlyElement(list)`.
fn get_only_element<T>(list: Vec<T>) -> T {
    assert_eq!(
        list.len(),
        1,
        "IllegalArgumentException: expected one element"
    );
    list.into_iter().next().expect("one element")
}

/// `getConfiguredTarget(label)` whose result the Java test dereferences (null fails there).
fn configured_target(t: &mut BuildViewTestCase, label: &str) -> ConfiguredTarget {
    t.get_configured_target(label)
        .unwrap_or_else(|| panic!("NullPointerException: no configured target {label}"))
}

/// `getConfiguration(target)` whose result the Java test dereferences.
fn get_configuration(
    t: &mut BuildViewTestCase,
    target: &ConfiguredTarget,
) -> Arc<BuildConfigurationValue> {
    t.get_configuration(target)
        .expect("NullPointerException: no configuration")
}

/// `getConfiguration(target).getOptions().get(DummyTestOptions.class)`, given to `f`.
fn with_dummy_test_options<R>(
    t: &mut BuildViewTestCase,
    target: &ConfiguredTarget,
    f: impl FnOnce(&DummyTestOptions) -> R,
) -> R {
    let configuration = get_configuration(t, target);
    f(dummy_test_options_of(configuration.get_options()))
}

/// `options.get(DummyTestOptions.class)`.
///
/// PORT: `DummyTestOptions` is a test class, outside the registry `BuildOptions::get` reads; it
/// is looked up by its class object, as the query tests do.
fn dummy_test_options_of(options: &BuildOptions) -> &DummyTestOptions {
    options
        .get_dyn(dummy_test_options())
        .expect("NullPointerException: no DummyTestOptions")
        .as_any()
        .downcast_ref::<DummyTestOptions>()
        .expect("ClassCastException: not DummyTestOptions")
}

/// `getConfiguration(target).getOptions().get(PlatformOptions.class).platforms`.
fn get_platforms(t: &mut BuildViewTestCase, target: &ConfiguredTarget) -> Vec<Label> {
    let configuration = get_configuration(t, target);
    configuration
        .get_options()
        .get::<PlatformOptions>()
        .expect("NullPointerException: no PlatformOptions")
        .platforms
        .iter()
        .map(|p| p.get().clone())
        .collect()
}

/// `getConfiguration(getConfiguredTarget(label)).getOptions().getStarlarkOptions()`.
fn get_starlark_options(
    t: &mut BuildViewTestCase,
    label: &str,
) -> IndexMap<Label, StarlarkOptionValue> {
    let target = configured_target(t, label);
    get_configuration(t, &target)
        .get_options()
        .get_starlark_options()
        .clone()
}

/// Truth `assertThat(actual).containsExactly(expected...)`: the same elements with the same
/// multiplicity, in any order.
fn assert_contains_exactly<T: PartialEq + std::fmt::Debug>(actual: Vec<T>, expected: Vec<T>) {
    let mut remaining: Vec<&T> = actual.iter().collect();
    for e in &expected {
        let i = remaining
            .iter()
            .position(|a| *a == e)
            .unwrap_or_else(|| panic!("containsExactly: missing {e:?}; actual {actual:?}"));
        remaining.remove(i);
    }
    assert!(
        remaining.is_empty(),
        "containsExactly: unexpected {remaining:?}; expected {expected:?}"
    );
}

/// `BuildViewTestCase.trimConfiguration(original, exclude)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:777 BuildViewTestCase.trimConfiguration
fn trim_configuration(original: BuildOptions, exclude: &[FragmentOptionsClass]) -> BuildOptions {
    let mut trimmed = original.to_builder();
    for class in exclude {
        trimmed.remove_fragment_options(*class);
    }
    trimmed.build()
}

/// `BuildViewTestCase.assertConfigurationsEqual(config1, config2, excludeFragmentOptions)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:794 BuildViewTestCase.assertConfigurationsEqual
fn assert_configurations_equal(
    config1: &BuildConfigurationValue,
    config2: &BuildConfigurationValue,
    exclude_fragment_options: &[FragmentOptionsClass],
) {
    // BuildOptions and crosstool files determine a configuration's content. Within the context
    // of these tests only the former actually change.
    assert_eq!(
        trim_configuration(config2.clone_options(), exclude_fragment_options),
        trim_configuration(config1.clone_options(), exclude_fragment_options)
    );
}

/// Truth `assertContainsEvent(Pattern.compile(prefix + "\\S*" + suffix))`: an event whose
/// `toString()` has `prefix`, then a run of non-whitespace characters, then `suffix`
/// (`Matcher.find`).
///
/// PORT: blaze_sky_top has no regex dependency; this matches exactly that pattern shape.
fn assert_contains_event_with_non_space_run(t: &BuildViewTestCase, prefix: &str, suffix: &str) {
    let description = format!("{prefix}\\S*{suffix}");
    t.assert_contains_event_matching(&description, |message| {
        message.match_indices(prefix).any(|(i, _)| {
            let rest = &message[i + prefix.len()..];
            let run = rest.find(char::is_whitespace).unwrap_or(rest.len());
            rest.char_indices()
                .map(|(k, _)| k)
                .chain(std::iter::once(rest.len()))
                .take_while(|&k| k <= run)
                .any(|k| rest[k..].starts_with(suffix))
        })
    });
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:66 StarlarkRuleTransitionProviderTest.testBadReturnTypeFromTransition
#[test]
fn test_bad_return_type_from_transition() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return "cpu=k8"

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    // var collector = new AnalysisRootCauseCollector(); eventBus.register(collector):
    // PORT: the test case's event bus records every posted event (`t.event_bus`).
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event("transition function returned string, want dict or list of dicts");
    // Verifies that the AnalysisRootCauseEvent has a no associated configuration. In this case,
    // the error occurs during a transition, so no configuration has been determined.
    let root_cause = get_only_element(t.event_bus.get::<AnalysisRootCauseEvent>());
    // getConfigurations() is empty exactly when the configuration is unavailable (Java
    // AnalysisRootCauseEvent.java:115, `configuration == null`).
    assert!(
        root_cause.configuration.is_none(),
        "{:?}",
        root_cause.configuration
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:107 StarlarkRuleTransitionProviderTest.testOutputOnlyTransition
#[test]
fn test_output_only_transition() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return {"//command_line_option:foo": "post-transition"}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.use_configuration(&["--foo=pre-transition"]);
    let configuration = {
        let target = configured_target(&mut t, "//test");
        get_configuration(&mut t, &target)
    };
    assert_eq!(
        dummy_test_options_of(configuration.get_options()).foo,
        "post-transition"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:143 StarlarkRuleTransitionProviderTest.testInputAndOutputTransition
#[test]
fn test_input_and_output_transition() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    foo = settings["//command_line_option:foo"].replace("pre", "post")
    return {
        "//command_line_option:foo": foo,
    }

my_transition = transition(
    implementation = _impl,
    inputs = ["//command_line_option:foo"],
    outputs = ["//command_line_option:foo"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.use_configuration(&["--foo=pre-transition"]);
    let configuration = {
        let target = configured_target(&mut t, "//test");
        get_configuration(&mut t, &target)
    };
    assert_eq!(
        dummy_test_options_of(configuration.get_options()).foo,
        "post-transition"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:183 StarlarkRuleTransitionProviderTest.testBuildSettingCannotTransition
#[test]
fn test_build_setting_cannot_transition() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return {"//command_line_option:foo": "post-transition"}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

def _impl(ctx):
    return []

my_rule = rule(
    implementation = _impl,
    cfg = my_transition,
    build_setting = config.string(),
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event(
        "Build setting rules cannot use the `cfg` param to apply transitions to themselves",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:225 StarlarkRuleTransitionProviderTest.testBadCfgInput
#[test]
fn test_bad_cfg_input() {
    let mut t = set_up();
    t.scratch.file(
        "test/rules.bzl",
        &["my_rule = rule(implementation = lambda ctx: [], cfg = 'my_transition')"],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event(
        "`cfg` must be set to a transition object initialized by the transition() function.",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:243 StarlarkRuleTransitionProviderTest.testMultipleReturnConfigs
#[test]
fn test_multiple_return_configs() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return [
        {"//command_line_option:foo": "split_one"},
        {"//command_line_option:foo": "split_two"},
    ]

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event(
        "Rule transition only allowed to return a single transitioned configuration.",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:281 StarlarkRuleTransitionProviderTest.testCanDoBadStuffWithParameterizedTransitionsAndSelects
#[test]
fn test_can_do_bad_stuff_with_parameterized_transitions_and_selects() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    if (attr.my_configurable_attr):
        return {"//command_line_option:foo": "true"}
    else:
        return {"//command_line_option:foo": "false"}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

def _impl(ctx):
    return []

my_rule = rule(
    implementation = _impl,
    cfg = my_transition,
    attrs = {
        "my_configurable_attr": attr.bool(default = False),
    },
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(
    name = "test",
    my_configurable_attr = select({
        "//conditions:default": False,
        ":true-config": True,
    }),
)

config_setting(
    name = "true-config",
    values = {"foo": "true"},
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event("No attribute 'my_configurable_attr'. Either this attribute does not exist for this rule or the attribute was not resolved because it is set by a select that reads flags the transition may set.");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:342 StarlarkRuleTransitionProviderTest.testTransitionReadsInvalidConfiguredAttribute
#[test]
fn test_transition_reads_invalid_configured_attribute() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    if (hasattr(attr, "my_configurable_attr")):
        return {"//command_line_option:bool": "true"}
    else:
        return {"//command_line_option:bool": "false"}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:bool"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")
def _impl(ctx):
    return []

my_rule = rule(
    implementation = _impl,
    cfg = my_transition,
    attrs = {
        "my_configurable_attr": attr.bool(default = False),
    },
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

# Both of these can be true at once.
config_setting(
    name = 'dup1',
    values = {'compilation_mode': 'opt'},
)
config_setting(
    name = 'dup2',
    values = {'define': 'foo=bar'},
)

my_rule(
    name = "test",
    # This select has an error, so the transition should not see the attribute.
    my_configurable_attr = select({
        ":dup1": True,
        ":dup2": False,
        "//conditions:default": False,
    }),
)
"#],
    );
    t.use_configuration(&["-c", "opt", "--define", "foo=bar"]);
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    // The error is from rule analysis, not from the transition.
    t.assert_contains_event("Illegal ambiguous match on configurable attribute");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:407 StarlarkRuleTransitionProviderTest.testLabelTypedAttrReturnsLabelNotDep
#[test]
fn test_label_typed_attr_returns_label_not_dep() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    if attr.dict_attr[Label("//test:key")] == "value":
        return {"//command_line_option:foo": "post-transition"}
    else:
        return {"//command_line_option:foo": "uh-oh"}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

def _impl(ctx):
    return []

my_rule = rule(
    implementation = _impl,
    cfg = my_transition,
    attrs = {
        "dict_attr": attr.label_keyed_string_dict(),
    },
)
simple_rule = rule(_impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule", "simple_rule")

my_rule(
    name = "test",
    dict_attr = {":key": "value"},
)

simple_rule(name = "key")
"#],
    );
    t.use_configuration(&["--foo=pre-transition"]);
    let configuration = {
        let target = configured_target(&mut t, "//test");
        get_configuration(&mut t, &target)
    };
    assert_eq!(
        dummy_test_options_of(configuration.get_options()).foo,
        "post-transition"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:463 StarlarkRuleTransitionProviderTest.writeRulesBuildSettingsAndBUILDforBuildSettingTransitionTests
fn write_rules_build_settings_and_buildfor_build_setting_transition_tests(
    t: &mut BuildViewTestCase,
) {
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/build_settings.bzl",
        &[r#"def _impl(ctx):
    return []

string_flag = rule(implementation = _impl, build_setting = config.string(flag = True))
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:rules.bzl', 'my_rule')",
            "load('//test:build_settings.bzl', 'string_flag')",
            "my_rule(name = 'test')",
            "string_flag(",
            "  name = 'cute-animal-fact',",
            ["  build_setting_default = '", CUTE_ANIMAL_DEFAULT, "',"]
                .concat()
                .as_str(),
            ")",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:493 StarlarkRuleTransitionProviderTest.testTransitionOnBuildSetting_fromDefault
#[test]
fn test_transition_on_build_setting_from_default() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//test:cute-animal-fact": "puffins mate for life"}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test:cute-animal-fact"],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    let configuration = {
        let target = configured_target(&mut t, "//test");
        get_configuration(&mut t, &target)
    };
    assert_eq!(
        configuration
            .get_options()
            .get_starlark_options()
            .get(&Label::parse_canonical_unchecked("//test:cute-animal-fact")),
        Some(&StarlarkOptionValue::Str(
            "puffins mate for life".to_owned()
        ))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:518 StarlarkRuleTransitionProviderTest.testTransitionOnBuildSetting_fromCommandLine
#[test]
fn test_transition_on_build_setting_from_command_line() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//test:cute-animal-fact": "puffins_mate_for_life"}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test:cute-animal-fact"],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    t.use_configuration(&["--//test:cute-animal-fact=cats_cant_taste_sugar"]);
    let configuration = {
        let target = configured_target(&mut t, "//test");
        get_configuration(&mut t, &target)
    };
    assert_eq!(
        configuration
            .get_options()
            .get_starlark_options()
            .get(&Label::parse_canonical_unchecked("//test:cute-animal-fact")),
        Some(&StarlarkOptionValue::Str(
            "puffins_mate_for_life".to_owned()
        ))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:545 StarlarkRuleTransitionProviderTest.testTransitionOnBuildSetting_badValue
#[test]
fn test_transition_on_build_setting_bad_value() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//test:cute-animal-fact": 24}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test:cute-animal-fact"],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    t.use_configuration(&["--//test:cute-animal-fact=cats_cant_taste_sugar"]);
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event(
        "expected value of type 'string' for //test:cute-animal-fact, but got 24 (int)",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:569 StarlarkRuleTransitionProviderTest.testTransitionOnBuildSetting_noSuchTarget
#[test]
fn test_transition_on_build_setting_no_such_target() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//test:i-am-not-real": "imaginary-friend"}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test:i-am-not-real"],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event("no such target '//test:i-am-not-real': target 'i-am-not-real' not declared in package 'test'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:592 StarlarkRuleTransitionProviderTest.testTransitionOnBuildSetting_noSuchPackage
#[test]
fn test_transition_on_build_setting_no_such_package() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//i-am-not-real": "imaginary-friend"}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//i-am-not-real"],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event(
        "no such package 'i-am-not-real': BUILD file not found in any of the following directories",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:615 StarlarkRuleTransitionProviderTest.testTransitionOnBuildSetting_notABuildSetting
#[test]
fn test_transition_on_build_setting_not_abuild_setting() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//test:cute-animal-fact": "puffins mate for life"}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test:cute-animal-fact"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/build_settings.bzl",
        &[r#"def _impl(ctx):
    return []

non_build_setting = rule(implementation = _impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:build_settings.bzl", "non_build_setting")
load("//test:rules.bzl", "my_rule")

my_rule(name = "test")

non_build_setting(name = "cute-animal-fact")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event(
        "attempting to transition on '//test:cute-animal-fact' which is not a build setting",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:661 StarlarkRuleTransitionProviderTest.testTransitionOnBuildSetting_dontStoreDefault
#[test]
fn test_transition_on_build_setting_dont_store_default() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[
            "def _transition_impl(settings, attr):",
            [
                "  return {'//test:cute-animal-fact': '",
                CUTE_ANIMAL_DEFAULT,
                "'}",
            ]
            .concat()
            .as_str(),
            "my_transition = transition(",
            "  implementation = _transition_impl,",
            "  inputs = [],",
            "  outputs = ['//test:cute-animal-fact']",
            ")",
        ],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    t.use_configuration(&["--//test:cute-animal-fact=cats_cant_taste_sugar"]);
    let configuration = {
        let target = configured_target(&mut t, "//test");
        get_configuration(&mut t, &target)
    };
    assert!(
        !configuration
            .get_options()
            .get_starlark_options()
            .contains_key(&Label::parse_canonical_unchecked("//test:cute-animal-fact"))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:681 StarlarkRuleTransitionProviderTest.testTransitionOnBuildSetting_readingUnreadableBuildSetting
#[test]
fn test_transition_on_build_setting_reading_unreadable_build_setting() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    old_value = settings["//command_line_option:unreadable_by_starlark"]
    fail("This line should be unreachable.")

my_transition = transition(
    implementation = _transition_impl,
    inputs = ["//command_line_option:unreadable_by_starlark"],
    outputs = ["//command_line_option:unreadable_by_starlark"],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    assert_contains_event_with_non_space_run(
        &t,
        "test/transitions.bzl:1:5: before calling _transition_impl: Input build setting //command_line_option:unreadable_by_starlark is of type class ",
        "UnreadableStringBox, which is unreadable in Starlark. Please submit a feature request.",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:708 StarlarkRuleTransitionProviderTest.testTransitionOnBuildSetting_writingUnreadableBuildSetting
#[test]
fn test_transition_on_build_setting_writing_unreadable_build_setting() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {
        "//command_line_option:unreadable_by_starlark": "post-transition",
    }

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//command_line_option:unreadable_by_starlark"],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    t.use_configuration(&["--unreadable_by_starlark=pre-transition"]);
    let configuration = {
        let target = configured_target(&mut t, "//test");
        get_configuration(&mut t, &target)
    };
    assert_eq!(
        dummy_test_options_of(configuration.get_options()).unreadable_by_starlark,
        UnreadableStringBox::create("post-transition")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:733 StarlarkRuleTransitionProviderTest.testTransitionReadsBuildSetting_fromDefault
#[test]
fn test_transition_reads_build_setting_from_default() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    new_value = settings["//test:cute-animal-fact"].replace("cows", "platypuses")
    return {"//test:cute-animal-fact": new_value}

my_transition = transition(
    implementation = _transition_impl,
    inputs = ["//test:cute-animal-fact"],
    outputs = ["//test:cute-animal-fact"],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    let configuration = {
        let target = configured_target(&mut t, "//test");
        get_configuration(&mut t, &target)
    };
    assert_eq!(
        configuration
            .get_options()
            .get_starlark_options()
            .get(&Label::parse_canonical_unchecked("//test:cute-animal-fact")),
        Some(&StarlarkOptionValue::Str(
            "platypuses produce more milk when they listen to soothing music".to_owned()
        ))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:759 StarlarkRuleTransitionProviderTest.testTransitionReadsBuildSetting_fromCommandLine
#[test]
fn test_transition_reads_build_setting_from_command_line() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    now_true = settings["//test:cute-animal-fact"].replace("FALSE", "TRUE")
    return {"//test:cute-animal-fact": now_true}

my_transition = transition(
    implementation = _transition_impl,
    inputs = ["//test:cute-animal-fact"],
    outputs = ["//test:cute-animal-fact"],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    t.use_configuration(&["--//test:cute-animal-fact=rats_are_ticklish_FALSE"]);
    let configuration = {
        let target = configured_target(&mut t, "//test");
        get_configuration(&mut t, &target)
    };
    assert_eq!(
        configuration
            .get_options()
            .get_starlark_options()
            .get(&Label::parse_canonical_unchecked("//test:cute-animal-fact")),
        Some(&StarlarkOptionValue::Str(
            "rats_are_ticklish_TRUE".to_owned()
        ))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:787 StarlarkRuleTransitionProviderTest.testTransitionReadsBuildSetting_notABuildSetting
#[test]
fn test_transition_reads_build_setting_not_abuild_setting() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//test:cute-animal-fact": "puffins mate for life"}

my_transition = transition(
    implementation = _transition_impl,
    inputs = ["//test:cute-animal-fact"],
    outputs = ["//test:cute-animal-fact"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/build_settings.bzl",
        &[r#"def _impl(ctx):
    return []

non_build_setting = rule(implementation = _impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:build_settings.bzl", "non_build_setting")
load("//test:rules.bzl", "my_rule")

my_rule(name = "test")

non_build_setting(name = "cute-animal-fact")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event(
        "attempting to transition on '//test:cute-animal-fact' which is not a build setting",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:833 StarlarkRuleTransitionProviderTest.testTransitionReadsBuildSetting_noSuchTarget
#[test]
fn test_transition_reads_build_setting_no_such_target() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//test:cute-animal-fact": settings["//test:cute-animal-fact"] + " <- TRUE"}

my_transition = transition(
    implementation = _transition_impl,
    inputs = ["//test:i-am-not-real"],
    outputs = ["//test:cute-animal-fact"],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event("no such target '//test:i-am-not-real': target 'i-am-not-real' not declared in package 'test'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:856 StarlarkRuleTransitionProviderTest.testAliasedBuildSetting
#[test]
fn test_aliased_build_setting() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//test:fact": "puffins_mate_for_life"}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test:fact"],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    t.scratch.overwrite_file(
        "test/BUILD",
        &[
            "load('//test:rules.bzl', 'my_rule')",
            "load('//test:build_settings.bzl', 'string_flag')",
            "my_rule(name = 'test')",
            "alias(name = 'fact', actual = ':cute-animal-fact')",
            "string_flag(",
            "  name = 'cute-animal-fact',",
            ["  build_setting_default = '", CUTE_ANIMAL_DEFAULT, "',"]
                .concat()
                .as_str(),
            ")",
        ],
    );
    t.use_configuration(&["--//test:cute-animal-fact=rats_are_ticklish"]);
    let starlark_options = get_starlark_options(&mut t, "//test");
    assert_eq!(
        starlark_options.get(&Label::parse_canonical_unchecked("//test:cute-animal-fact")),
        Some(&StarlarkOptionValue::Str(
            "puffins_mate_for_life".to_owned()
        ))
    );
    assert!(!starlark_options.contains_key(&Label::parse_canonical_unchecked("//test:fact")));
    assert_contains_exactly(
        starlark_options.keys().cloned().collect(),
        vec![Label::parse_canonical_unchecked("//test:cute-animal-fact")],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:893 StarlarkRuleTransitionProviderTest.testAliasedBuildSetting_chainedAliases
#[test]
fn test_aliased_build_setting_chained_aliases() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//test:fact": "puffins_mate_for_life"}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test:fact"],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    t.scratch.overwrite_file(
        "test/BUILD",
        &[
            "load('//test:rules.bzl', 'my_rule')",
            "load('//test:build_settings.bzl', 'string_flag')",
            "my_rule(name = 'test')",
            "alias(name = 'fact', actual = ':alias2')",
            "alias(name = 'alias2', actual = ':cute-animal-fact')",
            "string_flag(",
            "  name = 'cute-animal-fact',",
            ["  build_setting_default = '", CUTE_ANIMAL_DEFAULT, "',"]
                .concat()
                .as_str(),
            ")",
        ],
    );
    t.use_configuration(&["--//test:cute-animal-fact=rats_are_ticklish"]);
    let configuration = {
        let target = configured_target(&mut t, "//test");
        get_configuration(&mut t, &target)
    };
    assert_eq!(
        configuration
            .get_options()
            .get_starlark_options()
            .get(&Label::parse_canonical_unchecked("//test:cute-animal-fact")),
        Some(&StarlarkOptionValue::Str(
            "puffins_mate_for_life".to_owned()
        ))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:931 StarlarkRuleTransitionProviderTest.testAliasedBuildSetting_configuredActualValue
#[test]
fn test_aliased_build_setting_configured_actual_value() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//test:fact": "puffins mate for life"}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test:fact"],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    t.scratch.overwrite_file(
        "test/BUILD",
        &[
            "load('//test:rules.bzl', 'my_rule')",
            "load('//test:build_settings.bzl', 'string_flag')",
            "my_rule(name = 'test')",
            "alias(",
            "  name = 'fact',",
            "  actual = select({",
            "    '//conditions:default': ':cute-animal-fact',",
            "    ':true-config': 'other-cute-animal-fact',",
            "  })",
            ")",
            "config_setting(",
            "  name = 'true-config',",
            "  values = {'foo': 'true'},",
            ")",
            "string_flag(",
            "  name = 'cute-animal-fact',",
            ["  build_setting_default = '", CUTE_ANIMAL_DEFAULT, "',"]
                .concat()
                .as_str(),
            ")",
            "string_flag(",
            "  name = 'other-cute-animal-fact',",
            ["  build_setting_default = '", CUTE_ANIMAL_DEFAULT, "',"]
                .concat()
                .as_str(),
            ")",
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event("attempting to transition on aliased build setting '//test:fact', the actual value of which uses select().");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:978 StarlarkRuleTransitionProviderTest.testAliasedBuildSetting_cyclicalAliases
#[test]
fn test_aliased_build_setting_cyclical_aliases() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//test:alias1": "puffins mate for life"}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test:alias1"],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    t.scratch.overwrite_file(
        "test/BUILD",
        &[r#"load("//test:build_settings.bzl", "string_flag")
load("//test:rules.bzl", "my_rule")

my_rule(name = "test")

alias(
    name = "alias1",
    actual = ":alias2",
)

alias(
    name = "alias2",
    actual = ":alias1",
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event(
        "Dependency cycle involving '//test:alias1' detected in aliased build settings",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1018 StarlarkRuleTransitionProviderTest.testAliasedBuildSetting_setAliasAndActual
#[test]
fn test_aliased_build_setting_set_alias_and_actual() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {
        "//test:alias": "puffins mate for life",
        "//test:actual": "cats cannot taste sugar",
    }

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = [
        "//test:alias",
        "//test:actual",
    ],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    t.scratch.overwrite_file(
        "test/BUILD",
        &[
            "load('//test:rules.bzl', 'my_rule')",
            "load('//test:build_settings.bzl', 'string_flag')",
            "my_rule(name = 'test')",
            "alias(name = 'alias', actual = ':actual')",
            "string_flag(",
            "  name = 'actual',",
            ["  build_setting_default = '", CUTE_ANIMAL_DEFAULT, "',"]
                .concat()
                .as_str(),
            ")",
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event(
        "Dependency cycle involving '//test:actual' detected in aliased build settings",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1056 StarlarkRuleTransitionProviderTest.testAliasedBuildSetting_outputReturnMismatch
#[test]
fn test_aliased_build_setting_output_return_mismatch() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {
        "//test:actual": "cats cannot taste sugar",
    }

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = [
        "//test:alias",
    ],
)
"#],
    );
    write_rules_build_settings_and_buildfor_build_setting_transition_tests(&mut t);
    t.scratch.overwrite_file(
        "test/BUILD",
        &[
            "load('//test:rules.bzl', 'my_rule')",
            "load('//test:build_settings.bzl', 'string_flag')",
            "my_rule(name = 'test')",
            "alias(name = 'alias', actual = ':actual')",
            "string_flag(",
            "  name = 'actual',",
            ["  build_setting_default = '", CUTE_ANIMAL_DEFAULT, "',"]
                .concat()
                .as_str(),
            ")",
        ],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event("transition function returned undeclared output '//test:actual'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1091 StarlarkRuleTransitionProviderTest.testOneParamTransitionFunctionApiFails
#[test]
fn test_one_param_transition_function_api_fails() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings):
    return {"//command_line_option:foo": "post-transition"}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event("_impl() accepts no more than 1 positional argument but got 2");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1125 StarlarkRuleTransitionProviderTest.testCannotTransitionOnExperimentalFlag
#[test]
fn test_cannot_transition_on_experimental_flag() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return {"//command_line_option:experimental_something_something": True}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:experimental_something_something"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event("Cannot transition on --experimental_* or --incompatible_* options");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1159 StarlarkRuleTransitionProviderTest.testAnalysisTestsCanTransitionOnExperimentalFlag
#[test]
fn test_analysis_tests_can_transition_on_experimental_flag() {
    let mut t = set_up();
    t.scratch.file(
        "test/analysis_test.bzl",
        &[r#"def make_test(name, target, settings):
  testing.analysis_test(
    name,
    lambda ctx: None,
    attrs = {
      "target" : attr.label(
        default = target,
        cfg = analysis_test_transition(settings = settings)
      )
    },
  )

"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:analysis_test.bzl", "make_test")
filegroup(name = "foo")
make_test(name = "test", target = ":foo", settings = {
  "//command_line_option:experimental_something_something": True
})
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_does_not_contain_event(
        "Cannot transition on --experimental_* or --incompatible_* options",
    );
    t.assert_contains_event("transition outputs [//command_line_option:experimental_something_something] do not correspond to valid settings");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1195 StarlarkRuleTransitionProviderTest.testTransitionIsCheckedAgainstDefaultAllowlist
#[test]
fn test_transition_is_checked_against_default_allowlist() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        [
            TOOLS_REPOSITORY_SCRATCH,
            "tools/allowlists/function_transition_allowlist/BUILD",
        ]
        .concat()
        .as_str(),
        &[
            "package_group(",
            "    name = 'function_transition_allowlist',",
            "    packages = [],",
            ")",
        ],
    );
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return {"//command_line_option:foo": "post-transition"}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

def _impl(ctx):
    return []

my_rule = rule(
    implementation = _impl,
    cfg = my_transition,
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.use_configuration(&["--foo=pre-transition"]);
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event("Non-allowlisted use of Starlark transition");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1244 StarlarkRuleTransitionProviderTest.testNoNullOptionValues
#[test]
fn test_no_null_option_values() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    if settings["//command_line_option:nullable_option"] == None:
        return {"//command_line_option:foo": "post-transition"}
    else:
        return {"//command_line_option:foo": settings["//command_line_option:foo"]}

my_transition = transition(
    implementation = _impl,
    inputs = [
        "//command_line_option:foo",
        "//command_line_option:nullable_option",
    ],
    outputs = ["//command_line_option:foo"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.use_configuration(&["--nullable_option=", "--foo=pre-transition"]);
    let configuration = {
        let target = configured_target(&mut t, "//test");
        get_configuration(&mut t, &target)
    };
    assert_eq!(
        dummy_test_options_of(configuration.get_options()).foo,
        "post-transition"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1286 StarlarkRuleTransitionProviderTest.testAllowlistOnRuleNotTargets
#[test]
fn test_allowlist_on_rule_not_targets() {
    let mut t = set_up();
    // allowlists //test/...
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return {"//command_line_option:foo": "post-transition"}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "neverland/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.scratch.file("test/BUILD", &[]);
    t.use_configuration(&["--foo=pre-transition"]);
    let configuration = {
        let target = configured_target(&mut t, "//neverland:test");
        get_configuration(&mut t, &target)
    };
    assert_eq!(
        dummy_test_options_of(configuration.get_options()).foo,
        "post-transition"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1326 StarlarkRuleTransitionProviderTest.testAllowlistOnTargetsStillWorks
#[test]
fn test_allowlist_on_targets_still_works() {
    let mut t = set_up();
    // allowlists //test/...
    t.scratch.file(
        "neverland/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return {"//command_line_option:foo": "post-transition"}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)
"#],
    );
    t.scratch.file(
        "neverland/rules.bzl",
        &[r#"load("//neverland:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//neverland:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.scratch.file("neverland/BUILD", &[]);
    t.use_configuration(&["--foo=pre-transition"]);
    let configuration = {
        let target = configured_target(&mut t, "//test");
        get_configuration(&mut t, &target)
    };
    assert_eq!(
        dummy_test_options_of(configuration.get_options()).foo,
        "post-transition"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1371 StarlarkRuleTransitionProviderTest.noopReturnValues
#[test]
fn noop_return_values() {
    // PORT: @TestParameters({"{returnLine: 'return []', returnLine: 'return {}', returnLine:
    // 'return None', returnLine: 'pass',}"}): one YAML map that names returnLine four times.
    // The four values are run in turn, each in a fresh test case (Java: a fresh instance per
    // parameter set). DOUBT: with SnakeYAML's default for duplicate keys only the last value,
    // 'pass', would run in Java, so three of the four runs here may be Blaze's extra (the
    // TestParameterInjector jar is not on this machine to confirm).
    for return_line in ["return []", "return {}", "return None", "pass"] {
        let mut t = set_up();
        noop_return_values_case(&mut t, return_line);
    }
}

fn noop_return_values_case(t: &mut BuildViewTestCase, return_line: &str) {
    t.scratch.file(
        "test/transitions.bzl",
        &[
            "def _impl(settings, attr):",
            ["  ", return_line].concat().as_str(),
            "my_transition = transition(implementation = _impl, inputs = [],",
            "  outputs = ['//command_line_option:foo'])",
        ],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    // --trim_test_configuration means only the top-level configuration has TestOptions.
    let target = configured_target(t, "//test");
    let configuration = get_configuration(t, &target);
    let target_config = t.get_target_configuration();
    assert_configurations_equal(&configuration, &target_config, &[&TEST_OPTIONS]);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1400 StarlarkRuleTransitionProviderTest.composingTransitionReportsAllStarlarkErrors
#[test]
fn composing_transition_reports_all_starlark_errors() {
    let mut t = set_up();
    t.scratch.file(
        "test/build_settings.bzl",
        &[r#"def _impl(ctx):
    return []

string_flag = rule(implementation = _impl, build_setting = config.string(flag = True))
"#],
    );
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _attr_impl(settings, attr):
    return {"//test:attr_transition_output_flag1": "not default"}

attr_transition = transition(
    implementation = _attr_impl,
    inputs = [],
    outputs = [
        "//test:attr_transition_output_flag1",
        "//test:attr_transition_output_flag2",
    ],
)

def _self_impl(settings, attr):
    return {"//test:self_transition_output_flag1": "not default"}

self_transition = transition(
    implementation = _self_impl,
    inputs = [],
    outputs = [
        "//test:self_transition_output_flag1",
        "//test:self_transition_output_flag2",
    ],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[
            r#"load("//test:transitions.bzl", "attr_transition", "self_transition")

def _impl(ctx):
    return []

rule_with_attr_transition = rule(
    implementation = _impl,
    attrs = {
        "deps": attr.label_list(cfg = attr_transition),
    },
)
rule_with_self_transition = rule(
    implementation = _impl,
    cfg = self_transition,
)
"#,
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:build_settings.bzl", "string_flag")
load("//test:rules.bzl", "rule_with_attr_transition", "rule_with_self_transition")

string_flag(
    name = "attr_transition_output_flag1",
    build_setting_default = "",
)

string_flag(
    name = "attr_transition_output_flag2",
    build_setting_default = "",
)

string_flag(
    name = "self_transition_output_flag1",
    build_setting_default = "",
)

string_flag(
    name = "self_transition_output_flag2",
    build_setting_default = "",
)

rule_with_attr_transition(
    name = "buildme",
    deps = [":adep"],
)

rule_with_self_transition(name = "adep")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test:buildme");
    t.assert_contains_event("transition outputs [//test:attr_transition_output_flag2] were not defined by transition function");
    // While _self_impl is in error as it does not define //test:self_transition_output_flag2,
    // evaluation stops at the faulty _attr_impl definition so it does not cause an error.
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1499 StarlarkRuleTransitionProviderTest.testTransitionOnDefine
#[test]
fn test_transition_on_define() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return {"//command_line_option:define": "chonky=true"}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:define"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event(
        "Starlark transition on --define not supported - try using build settings",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1533 StarlarkRuleTransitionProviderTest.successfulTypeConversionOfNativeListOption
#[test]
fn successful_type_conversion_of_native_list_option() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return {"//command_line_option:platforms": ["//test:my_platform"]}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:platforms"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

platform(name = "my_platform")

my_rule(name = "test")
"#],
    );
    t.get_configured_target("//test");
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1568 StarlarkRuleTransitionProviderTest.successfulTypeConversionOfNativeListOption_unambiguousLabels
#[test]
fn successful_type_conversion_of_native_list_option_unambiguous_labels() {
    let mut t = set_up();
    t.set_build_language_options(&["--incompatible_unambiguous_label_stringification"]);
    t.scratch
        .overwrite_file("MODULE.bazel", &["bazel_dep(name='rules_x',version='1.0')"]);
    t.registry().add_module(
        &create_module_key("rules_x", "1.0"),
        &["module(name='rules_x', version='1.0')"],
    );
    t.scratch.file("modules/rules_x+1.0/REPO.bazel", &[]);
    t.scratch.file("modules/rules_x+1.0/BUILD", &[]);
    t.scratch.file(
        "modules/rules_x+1.0/defs.bzl",
        &[r#"def _tr_impl(settings, attr):
    return {"//command_line_option:platforms": [Label("@@//test:my_platform")]}

my_transition = transition(
    implementation = _tr_impl,
    inputs = [],
    outputs = ["//command_line_option:platforms"],
)
my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("@rules_x//:defs.bzl", "my_rule")

platform(name = "my_platform")

my_rule(name = "test")
"#],
    );
    t.invalidate_packages();
    t.get_configured_target("//test");
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1607 StarlarkRuleTransitionProviderTest.testSetBooleanNativeOptionWithStarlarkBoolean
#[test]
fn test_set_boolean_native_option_with_starlark_boolean() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return {"//command_line_option:bool": True}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:bool"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.use_configuration(&["--bool=false"]);
    let ct = configured_target(&mut t, "//test");
    t.assert_no_events();
    assert!(with_dummy_test_options(&mut t, &ct, |o| o.bool));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1642 StarlarkRuleTransitionProviderTest.testSetBooleanNativeOptionWithItself
#[test]
fn test_set_boolean_native_option_with_itself() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return {"//command_line_option:bool": settings["//command_line_option:bool"]}

my_transition = transition(
    implementation = _impl,
    inputs = ["//command_line_option:bool"],
    outputs = ["//command_line_option:bool"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.use_configuration(&["--bool=false"]);
    let ct = configured_target(&mut t, "//test");
    t.assert_no_events();
    assert!(!with_dummy_test_options(&mut t, &ct, |o| o.bool));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1676 StarlarkRuleTransitionProviderTest.failedTypeConversionOfNativeListOption
#[test]
fn failed_type_conversion_of_native_list_option() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return {"//command_line_option:platforms": ["this is not a valid label::"]}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:platforms"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

platform(name = "my_platform")

my_rule(name = "test")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event("invalid target name ':': target names may not contain ':'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1712 StarlarkRuleTransitionProviderTest.successfulTypeConversionOfNativeListOptionEmptyList
#[test]
fn successful_type_conversion_of_native_list_option_empty_list() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return {"//command_line_option:fission": []}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:fission"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

platform(name = "my_platform")

my_rule(name = "test")
"#],
    );
    let ct = configured_target(&mut t, "//test");
    t.assert_no_events();
    let configuration = get_configuration(&mut t, &ct);
    assert!(
        configuration
            .get_options()
            .get::<CppOptions>()
            .expect("NullPointerException: no CppOptions")
            .fission_modes
            .is_empty()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1748 StarlarkRuleTransitionProviderTest.failedTypeConversionOfNativeListOptionNone
#[test]
fn failed_type_conversion_of_native_list_option_none() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return {"//command_line_option:copt": None}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:copt"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event("'None' value not allowed for List-type option 'copt'. Please use '[]' instead if trying to set option to empty value.");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1784 StarlarkRuleTransitionProviderTest.starlarkPatchTransitionRequiredFragments
#[test]
fn starlark_patch_transition_required_fragments() {
    let mut t = set_up();
    // All Starlark rule transitions are patch transitions, while all Starlark attribute transitions
    // are split transitions.
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    # --copt is a C++ option.
    return {"//command_line_option:copt": []}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:copt"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

platform(name = "my_platform")

my_rule(name = "test")
"#],
    );
    let ct = t
        .get_configured_target_and_data("//test")
        .expect("NullPointerException: no configured target //test");
    t.assert_no_events();
    let test_target = ct
        .get_target()
        .as_rule()
        .expect("ClassCastException: not a Rule")
        .clone();
    // PORT: Java passes null configConditions; the Rust data holds an empty map.
    let rule_transition = create_rule_transition(
        test_target.get_rule_class_object().get_transition_factory(),
        &RuleTransitionData::create(
            test_target.clone(),
            Arc::new(IndexMap::new()),
            String::new(),
        ),
    );
    let mut required_fragments = RequiredConfigFragmentsProvider::builder();
    // ct.getConfiguration().getBuildOptionDetails()
    let option_details = BuildOptionDetails::for_options(
        ct.get_configuration()
            .expect("NullPointerException: no configuration")
            .get_options(),
    );
    add_required_fragments(&rule_transition, &mut required_fragments, &option_details);
    // PORT: the provider names options classes by their simple name.
    assert_contains_exactly(
        required_fragments
            .build()
            .options_classes()
            .iter()
            .cloned()
            .collect(),
        vec!["CppOptions".to_owned()],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1839 StarlarkRuleTransitionProviderTest.invalidMnemonicFromDepTransition
#[test]
fn invalid_mnemonic_from_dep_transition() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _impl(settings, attr):
    return {"//command_line_option:cpu": "//bad:cpu"}

my_transition = transition(
    implementation = _impl,
    inputs = [],
    outputs = ["//command_line_option:cpu"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "bottom")

genrule(
    name = "test",
    srcs = [":bottom"],
    outs = ["out"],
    cmd = "touch $@",
)
"#],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//test:test").is_none());
    t.assert_contains_event("'//bad:cpu' is invalid as part of a path: must not contain /");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1879 StarlarkRuleTransitionProviderTest.testTransitionOnAllowMultiplesBuildSettingRequiresList
#[test]
fn test_transition_on_allow_multiples_build_setting_requires_list() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//test:cute-animal-fact": "puffins mate for life"}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test:cute-animal-fact"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/build_settings.bzl",
        &[r#"def _impl(ctx):
    return []

string_flag = rule(
    implementation = _impl,
    build_setting = config.string(flag = True, allow_multiple = True),
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:build_settings.bzl", "string_flag")
load("//test:rules.bzl", "my_rule")

my_rule(name = "test")

string_flag(
    name = "cute-animal-fact",
    build_setting_default = "cats can't taste sugar",
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test");
    t.assert_contains_event("'//test:cute-animal-fact' allows multiple values and must be set in transition using a starlark list instead of single value");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1932 StarlarkRuleTransitionProviderTest.testTransitionOnAllowMultiplesBuildSetting
#[test]
fn test_transition_on_allow_multiples_build_setting() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//test:cute-animal-fact": ["puffins mate for life"]}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test:cute-animal-fact"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/build_settings.bzl",
        &[r#"def _impl(ctx):
    return []

string_flag = rule(
    implementation = _impl,
    build_setting = config.string(flag = True, allow_multiple = True),
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:build_settings.bzl", "string_flag")
load("//test:rules.bzl", "my_rule")

my_rule(name = "test")

string_flag(
    name = "cute-animal-fact",
    build_setting_default = "cats can't taste sugar",
)
"#],
    );
    let starlark_options = get_starlark_options(&mut t, "//test");
    t.assert_no_events();
    let value = starlark_options.get(&Label::parse_canonical_unchecked("//test:cute-animal-fact"));
    let Some(StarlarkOptionValue::List(list)) = value else {
        panic!("ClassCastException: {value:?} is not a List");
    };
    assert!(
        list.is_java_list(),
        "ClassCastException: {list:?} is not a List"
    );
    assert_contains_exactly(
        list.items().to_vec(),
        vec![StarlarkOptionValue::Str("puffins mate for life".to_owned())],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:1986 StarlarkRuleTransitionProviderTest.testTransitionOnAllowMultiplesBuildSettingAlwaysSeesListValue
#[test]
fn test_transition_on_allow_multiples_build_setting_always_sees_list_value() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    setting_type = type(settings["//test:multiple_flag"])
    if setting_type != type([]):
        fail("Expected setting to be a list, got %s" % setting_type)
    return {}

my_transition = transition(
    implementation = _transition_impl,
    inputs = ["//test:multiple_flag"],
    outputs = ["//test:multiple_flag"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/build_settings.bzl",
        &[r#"def _impl(ctx):
    return []

string_flag = rule(
    implementation = _impl,
    build_setting = config.string(flag = True, allow_multiple = True),
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:build_settings.bzl", "string_flag")
load("//test:rules.bzl", "my_rule")

my_rule(name = "test")

string_flag(
    name = "multiple_flag",
    build_setting_default = "",
)
"#],
    );
    // Starlark option at is default value.
    t.get_configured_target("//test");
    t.use_configuration(&["--//test:multiple_flag=foo"]);
    t.get_configured_target("//test");
    t.use_configuration(&["--//test:multiple_flag=foo,bar"]);
    t.get_configured_target("//test");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:2049 StarlarkRuleTransitionProviderTest.testImplicitPlatformsChange
#[test]
fn test_implicit_platforms_change() {
    let mut t = set_up();
    t.scratch.file(
        "platforms/BUILD",
        &["platform(name = 'my_platform', constraint_values = [])"],
    );
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//command_line_option:cpu": "ppc"}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//command_line_option:cpu"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.use_configuration(&["--platforms=//platforms:my_platform"]);
    // When --platforms is empty and no platform mapping triggers, PlatformMappingValue sets
    // --platforms to PlatformOptions.computeTargetPlatform(), which defaults to the host.
    let target = configured_target(&mut t, "//test:test");
    assert_contains_exactly(
        get_platforms(&mut t, &target),
        vec![Label::parse_canonical_unchecked(PLATFORM_LABEL)],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:2090 StarlarkRuleTransitionProviderTest.testExplicitPlatformsChange
#[test]
fn test_explicit_platforms_change() {
    let mut t = set_up();
    t.scratch.file(
        "platforms/BUILD",
        &[r#"platform(
    name = "my_platform",
    constraint_values = [],
)

platform(
    name = "my_other_platform",
    constraint_values = [],
)
"#],
    );
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {
        "//command_line_option:cpu": "ppc",
        "//command_line_option:platforms": ["//platforms:my_other_platform"],
    }

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = [
        "//command_line_option:cpu",
        "//command_line_option:platforms",
    ],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.use_configuration(&["--platforms=//platforms:my_platform"]);
    let target = configured_target(&mut t, "//test:test");
    assert_contains_exactly(
        get_platforms(&mut t, &target),
        vec![Label::parse_canonical_unchecked(
            "//platforms:my_other_platform",
        )],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:2148 StarlarkRuleTransitionProviderTest.testNoPlatformChange
#[test]
fn test_no_platform_change() {
    let mut t = set_up();
    t.scratch.file(
        "platforms/BUILD",
        &["platform(name = 'my_platform', constraint_values = [])"],
    );
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {
        "//command_line_option:foo": "blah",
    }

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = [
        "//command_line_option:foo",
    ],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//test:transitions.bzl", "my_transition")

my_rule = rule(implementation = lambda ctx: [], cfg = my_transition)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule")

my_rule(name = "test")
"#],
    );
    t.use_configuration(&["--platforms=//platforms:my_platform"]);
    let target = configured_target(&mut t, "//test:test");
    assert_contains_exactly(
        get_platforms(&mut t, &target),
        vec![Label::parse_canonical_unchecked("//platforms:my_platform")],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkRuleTransitionProviderTest.java:2191 StarlarkRuleTransitionProviderTest.testTransitionsStillTriggerWhenOnlyRuleAttributesChange
#[test]
#[ignore = "waits on invalidateFilesUnderPathForTesting and a kept executor in BuildViewTestCase (analysis thread)"]
#[allow(unreachable_code)] // the statements after the unported! call stay, in the Java order
fn test_transitions_still_trigger_when_only_rule_attributes_change() {
    let mut t = set_up();
    t.scratch.file(
        "test/defs.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {
        "//command_line_option:foo": attr.my_attr,
    }

_my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = [
        "//command_line_option:foo",
    ],
)

def _rule_impl(ctx):
    return []

my_rule = rule(
    implementation = _rule_impl,
    cfg = _my_transition,
    attrs = {
        "my_attr": attr.string(),
    },
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "my_rule")

my_rule(
    name = "buildme",
    my_attr = "first build",
)
"#],
    );
    let target = configured_target(&mut t, "//test:buildme");
    assert_eq!(
        with_dummy_test_options(&mut t, &target, |o| o.foo.clone()),
        "first build"
    );
    t.scratch.overwrite_file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "my_rule")

my_rule(
    name = "buildme",
    my_attr = "second build",
)
"#],
    );
    // skyframeExecutor.invalidateFilesUnderPathForTesting(reporter,
    //     ModifiedFileSet.builder().modify(PathFragment.create("test/BUILD")).build(),
    //     Root.fromPath(rootDirectory));
    blaze_util::unported!("SkyframeExecutor.invalidateFilesUnderPathForTesting");
    let target = configured_target(&mut t, "//test:buildme");
    assert_eq!(
        with_dummy_test_options(&mut t, &target, |o| o.foo.clone()),
        "second build"
    );
}
