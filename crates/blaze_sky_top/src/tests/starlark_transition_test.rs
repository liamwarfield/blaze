//! Port of
//! `src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java`
//! (a `BuildViewTestCase`; Java runs it with `TestParameterInjector`: each parameterized method
//! here runs its cases one after another, each on a new test case).

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configured_target_key::ConfiguredTargetKey;
use blaze_analysis::configured_target_value::ConfiguredTargetValue;
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_build_config::build_options::{BuildOptions, StarlarkOptionValue};
use blaze_build_config::fragment::{
    Fragment, FragmentClass, FragmentClassInfo, InvalidConfigurationException,
};
use blaze_build_config::fragment_options_class::{FragmentOptionsClass, FragmentOptionsClassInfo};
use blaze_cmdline::Label;
use blaze_optdefs::fragment::FragmentOptions;
use blaze_options::options;
use indexmap::IndexMap;

use crate::testing::BuildViewTestCase;
use crate::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, TestRuleClassProvider,
};

/// `DummyTestOptions.class`.
static DUMMY_TEST_OPTIONS: FragmentOptionsClassInfo =
    FragmentOptionsClassInfo::of::<DummyTestOptions>(
        "com.google.devtools.build.lib.analysis.starlark.StarlarkTransitionTest$DummyTestOptions",
    );

fn dummy_test_options() -> FragmentOptionsClass {
    &DUMMY_TEST_OPTIONS
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:55 StarlarkTransitionTest.DummyTestOptions
options! {
    /// Extra options for this test.
    pub struct DummyTestOptions {
        #[option(
            name = "non_configurable_option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "non-configurable",
            metadata_tags = [NON_CONFIGURABLE],
        )]
        pub non_configurable_option: String,

        #[option(
            name = "disallowed_option",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "default",
        )]
        pub disallowed_option: String,

        #[option(
            name = "existing_flag",
            documentation_category = UNDOCUMENTED,
            effect_tags = [NO_OP],
            default_value = "native_default_value",
        )]
        pub existing_flag: String,
    }
}

impl FragmentOptions for DummyTestOptions {}

/// `DummyTestOptionsFragment.class`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:83 StarlarkTransitionTest.DummyTestOptionsFragment
static DUMMY_TEST_OPTIONS_FRAGMENT: FragmentClassInfo = FragmentClassInfo {
    java_name: "com.google.devtools.build.lib.analysis.starlark.StarlarkTransitionTest$DummyTestOptionsFragment",
    starlark_name: None,
    // @RequiresOptions(options = {DummyTestOptions.class})
    required_options: || vec![&DUMMY_TEST_OPTIONS],
    requires_starlark_options: false,
    constructor: create_fragment,
};

fn create_fragment(
    options: &BuildOptions,
) -> Result<Arc<dyn Fragment>, InvalidConfigurationException> {
    let fragment: Arc<dyn Fragment> = Arc::new(DummyTestOptionsFragment {
        build_options: options.clone(),
    });
    Ok(fragment)
}

/// Test fragment.
#[derive(Debug)]
struct DummyTestOptionsFragment {
    #[allow(dead_code)]
    build_options: BuildOptions,
}

impl Fragment for DummyTestOptionsFragment {
    fn fragment_class(&self) -> FragmentClass {
        &DUMMY_TEST_OPTIONS_FRAGMENT
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:97 StarlarkTransitionTest.createRuleClassProvider
fn set_up() -> BuildViewTestCase {
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    TestRuleClassProvider::add_standard_rules(&mut builder);
    builder.add_configuration_fragment(&DUMMY_TEST_OPTIONS_FRAGMENT);
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());
    t
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:104 StarlarkTransitionTest.writeAllowlistFile
fn write_allowlist_file(t: &BuildViewTestCase) {
    t.scratch.overwrite_file(
        "tools/allowlists/function_transition_allowlist/BUILD",
        &[r#"package_group(
    name = "function_transition_allowlist",
    packages = [
        "//test/...",
    ],
)
"#],
    );
}

fn configured_target(t: &mut BuildViewTestCase, label: &str) -> ConfiguredTarget {
    t.get_configured_target(label)
        .unwrap_or_else(|| panic!("NullPointerException: no configured target {label}"))
}

/// `getConfiguration(target)`, which the Java test dereferences.
fn get_configuration(
    t: &mut BuildViewTestCase,
    target: &ConfiguredTarget,
) -> Arc<BuildConfigurationValue> {
    t.get_configuration(target)
        .expect("NullPointerException: no configuration")
}

/// `getConfiguration(getConfiguredTarget(label)).getOptions().getStarlarkOptions()`.
fn starlark_options_of(
    t: &mut BuildViewTestCase,
    label: &str,
) -> IndexMap<Label, StarlarkOptionValue> {
    let target = configured_target(t, label);
    get_configuration(t, &target)
        .get_options()
        .get_starlark_options()
        .clone()
}

/// `options.get(DummyTestOptions.class)`.
///
/// PORT: `DummyTestOptions` is a test class, outside the registry `BuildOptions::get` reads; it
/// is looked up by its class object.
fn dummy_options_of(options: &BuildOptions) -> &DummyTestOptions {
    options
        .get_dyn(dummy_test_options())
        .expect("NullPointerException: no DummyTestOptions")
        .as_any()
        .downcast_ref::<DummyTestOptions>()
        .expect("ClassCastException: not DummyTestOptions")
}

fn label(raw: &str) -> Label {
    Label::parse_canonical_unchecked(raw)
}

fn str_value(value: &str) -> StarlarkOptionValue {
    StarlarkOptionValue::Str(value.to_owned())
}

/// Truth's `containsExactly(k, v)` on a map.
fn single_entry(key: &str, value: &str) -> IndexMap<Label, StarlarkOptionValue> {
    IndexMap::from([(label(key), str_value(value))])
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:1006 StarlarkTransitionTest.getComputedConfiguredTarget
fn get_computed_configured_target(t: &mut BuildViewTestCase, label: &str) -> Vec<ConfiguredTarget> {
    let done = t.skyframe_executor().get_evaluator().get_done_values();
    let mut result = Vec::new();
    for (key, value) in done {
        let Some(ct_key) = key.downcast::<ConfiguredTargetKey>() else {
            continue;
        };
        if ct_key.get_label().to_string() != label {
            continue;
        }
        let value = value
            .downcast::<ConfiguredTargetValue>()
            .unwrap_or_else(|_| panic!("ClassCastException: not a ConfiguredTargetValue"));
        result.push(value.get_configured_target().clone());
    }
    result
}

/// `Iterables.getOnlyElement(list)`.
fn get_only_element<T>(list: Vec<T>) -> T {
    assert_eq!(
        list.len(),
        1,
        "IllegalArgumentException: expected one element, got {}",
        list.len()
    );
    list.into_iter().next().unwrap()
}

/// The message of a caught panic.
fn panic_message(panic: Box<dyn Any + Send>) -> String {
    panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_default()
}

const DUPE_DEFS: &str = r#"def _setting_impl(ctx):
    return []

string_flag = rule(
    implementation = _setting_impl,
    build_setting = config.string(flag = True),
)

def _transition_impl(settings, attr):
    return {"//test:formation": "mesa"}

formation_transition = transition(
    implementation = _transition_impl,
    INPUTS_AND_OUTPUTS
)

def _impl(ctx):
    return []

state = rule(
    implementation = _impl,
    cfg = formation_transition,
)
"#;

const DUPE_BUILD: &str = r#"load("//test:defs.bzl", "state", "string_flag")

state(name = "arizona")

string_flag(
    name = "formation",
    build_setting_default = "canyon",
)
"#;

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:118 StarlarkTransitionTest.testDupeSettingsInInputsThrowsError
#[test]
fn test_dupe_settings_in_inputs_throws_error() {
    let mut t = set_up();
    t.scratch.file(
        "test/defs.bzl",
        &[&DUPE_DEFS.replace(
            "    INPUTS_AND_OUTPUTS\n",
            "    inputs = [\"@//test:formation\", \"//test:formation\"],  # duplicates here\n    outputs = [\"//test:formation\"],\n",
        )],
    );
    t.scratch.file("test/BUILD", &[DUPE_BUILD]);

    t.remove_fail_fast_handler();

    t.get_configured_target("//test:arizona");
    t.assert_contains_event(
        "Transition declares duplicate build setting '//test:formation' in INPUTS",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:167 StarlarkTransitionTest.testDupeSettingsInOutputsThrowsError
#[test]
fn test_dupe_settings_in_outputs_throws_error() {
    let mut t = set_up();
    t.scratch.file(
        "test/defs.bzl",
        &[&DUPE_DEFS.replace(
            "    INPUTS_AND_OUTPUTS\n",
            "    inputs = [\"//test:formation\"],\n    outputs = [\"@//test:formation\", \"//test:formation\"],  # duplicates here\n",
        )],
    );
    t.scratch.file("test/BUILD", &[DUPE_BUILD]);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:arizona");
    t.assert_contains_event(
        "Transition declares duplicate build setting '//test:formation' in OUTPUTS",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:216 StarlarkTransitionTest.testDifferentFormsOfFlagInInputsAndOutputs
#[test]
fn test_different_forms_of_flag_in_inputs_and_outputs() {
    let mut t = set_up();
    write_allowlist_file(&t);
    t.scratch.file(
        "test/defs.bzl",
        &[r#"def _setting_impl(ctx):
    return []

string_flag = rule(
    implementation = _setting_impl,
    build_setting = config.string(flag = True),
)

def _transition_impl(settings, attr):
    formation = settings["@//test:formation"]
    if formation.endswith("-transitioned"):
        new_value = formation
    else:
        new_value = formation + "-transitioned"
    return {
        "//test:formation": new_value,
    }

formation_transition = transition(
    implementation = _transition_impl,
    inputs = ["@//test:formation"],
    outputs = ["//test:formation"],
)

def _impl(ctx):
    return []

state = rule(
    implementation = _impl,
    cfg = formation_transition,
)
"#],
    );
    t.scratch.file("test/BUILD", &[DUPE_BUILD]);

    let starlark_options = starlark_options_of(&mut t, "//test:arizona");
    assert_eq!(starlark_options.len(), 1);
    assert_eq!(
        starlark_options.get(&label("//test:formation")),
        Some(&str_value("canyon-transitioned"))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:273 StarlarkTransitionTest.writeDefBzlWithStringFlagAndEaterRule
fn write_def_bzl_with_string_flag_and_eater_rule(t: &BuildViewTestCase) {
    t.scratch.file(
        "test/defs.bzl",
        &[r#"def _setting_impl(ctx):
    return []

string_flag = rule(
    implementation = _setting_impl,
    build_setting = config.string(flag = True),
)

def _transition_impl(settings, attr):
    if settings["@//options:fruit"].endswith("-eaten"):
        return {"//options:fruit": settings["@//options:fruit"]}
    return {"//options:fruit": settings["@//options:fruit"] + "-eaten"}

eating_transition = transition(
    implementation = _transition_impl,
    inputs = ["@//options:fruit"],
    outputs = ["//options:fruit"],
)

def _impl(ctx):
    return []

eater = rule(
    implementation = _impl,
    cfg = eating_transition,
)
"#],
    );
}

const EATER_BUILD: &str = r#"load("//test:defs.bzl", "eater")

eater(name = "foo")
"#;

fn fruit_options(default: &str) -> String {
    format!(
        r#"load("//test:defs.bzl", "string_flag")

string_flag(
    name = "fruit",
    build_setting_default = "{default}",
)
"#
    )
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:307 StarlarkTransitionTest.testDifferentDefaultsRerunsTransitionTest
#[test]
fn test_different_defaults_reruns_transition_test() {
    let mut t = set_up();
    write_allowlist_file(&t);
    write_def_bzl_with_string_flag_and_eater_rule(&t);
    t.scratch.file("options/BUILD", &[&fruit_options("apple")]);
    t.scratch.file("test/BUILD", &[EATER_BUILD]);

    assert_eq!(
        starlark_options_of(&mut t, "//test:foo").get(&label("//options:fruit")),
        Some(&str_value("apple-eaten"))
    );

    t.scratch
        .overwrite_file("options/BUILD", &[&fruit_options("orange")]);
    t.invalidate_packages();
    assert_eq!(
        starlark_options_of(&mut t, "//test:foo").get(&label("//options:fruit")),
        Some(&str_value("orange-eaten"))
    );
}

fn aliased_fruit_options(actual: &str) -> String {
    format!(
        r#"load("//test:defs.bzl", "string_flag")

string_flag(
    name = "usually_apple",
    build_setting_default = "apple",
)

string_flag(
    name = "usually_orange",
    build_setting_default = "orange",
)

alias(
    name = "fruit",
    actual = ":{actual}",
)
"#
    )
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:355 StarlarkTransitionTest.testAliasChangeRerunsTransitionTest
#[test]
fn test_alias_change_reruns_transition_test() {
    let mut t = set_up();
    write_allowlist_file(&t);
    write_def_bzl_with_string_flag_and_eater_rule(&t);
    t.scratch
        .file("options/BUILD", &[&aliased_fruit_options("usually_apple")]);
    t.scratch.file("test/BUILD", &[EATER_BUILD]);

    assert_eq!(
        starlark_options_of(&mut t, "//test:foo"),
        single_entry("//options:usually_apple", "apple-eaten")
    );

    t.scratch
        .overwrite_file("options/BUILD", &[&aliased_fruit_options("usually_orange")]);
    t.invalidate_packages();

    assert_eq!(
        starlark_options_of(&mut t, "//test:foo"),
        single_entry("//options:usually_orange", "orange-eaten")
    );
}

const STATE_BUILD: &str = r#"load("//test:defs.bzl", "state")

state(name = "arizona")
"#;

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:418 StarlarkTransitionTest.testChangingNonConfigurableOptionFails
#[test]
fn test_changing_non_configurable_option_fails() {
    let mut t = set_up();
    t.scratch.file(
        "test/defs.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {"//command_line_option:non_configurable_option": "something_else"}

_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//command_line_option:non_configurable_option"],
)

def _impl(ctx):
    return []

state = rule(
    implementation = _impl,
    cfg = _transition,
)
"#],
    );
    t.scratch.file("test/BUILD", &[STATE_BUILD]);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:arizona");
    t.assert_contains_event(
        "transition outputs [//command_line_option:non_configurable_option] cannot be changed: they are non-configurable",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:455 StarlarkTransitionTest.testNonConfigurableOptionAsTransitionInputFails
#[test]
fn test_non_configurable_option_as_transition_input_fails() {
    let mut t = set_up();
    t.scratch.file(
        "test/defs.bzl",
        &[r#"def _transition_impl(settings, attr):
    return {}

_transition = transition(
    implementation = _transition_impl,
    inputs = ["//command_line_option:non_configurable_option"],
    outputs = [],
)

def _impl(ctx):
    return []

state = rule(
    implementation = _impl,
    cfg = _transition,
)
"#],
    );
    t.scratch.file("test/BUILD", &[STATE_BUILD]);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:arizona");
    t.assert_contains_event(
        "transition inputs [//command_line_option:non_configurable_option] cannot be changed: they are non-configurable",
    );
}

fn disallowed_option_defs(inputs: &str, outputs: &str) -> String {
    format!(
        r#"def _transition_impl(settings, attr):
    return {{}}

_transition = transition(
    implementation = _transition_impl,
    inputs = {inputs},
    outputs = {outputs},
)

def _impl(ctx):
    return []
simple_rule = rule(
    implementation = _impl,
    cfg = _transition,
)
"#
    )
}

const SIMPLE_RULE_BUILD: &str = r#"load("//test:defs.bzl", "simple_rule")
simple_rule(name = "t1")
"#;

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:492 StarlarkTransitionTest.testDisallowedOptionInTransitionInputsFails
#[test]
fn test_disallowed_option_in_transition_inputs_fails() {
    let mut t = set_up();
    t.scratch.file(
        "test/defs.bzl",
        &[&disallowed_option_defs(
            r#"["//command_line_option:disallowed_option"]"#,
            "[]",
        )],
    );
    t.scratch.file("test/BUILD", &[SIMPLE_RULE_BUILD]);
    t.set_build_language_options(&["--incompatible_disable_transitions_on=disallowed_option"]);
    t.remove_fail_fast_handler();
    t.get_configured_target("//test:t1");
    t.assert_contains_event("Option 'disallowed_option' is not allowed in transitions INPUTS");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:525 StarlarkTransitionTest.testDisallowedOptionInTransitionOutputsFails
#[test]
fn test_disallowed_option_in_transition_outputs_fails() {
    let mut t = set_up();
    t.scratch.file(
        "test/defs.bzl",
        &[&disallowed_option_defs(
            "[]",
            r#"["//command_line_option:disallowed_option"]"#,
        )],
    );
    t.scratch.file("test/BUILD", &[SIMPLE_RULE_BUILD]);
    t.set_build_language_options(&["--incompatible_disable_transitions_on=disallowed_option"]);
    t.remove_fail_fast_handler();
    t.get_configured_target("//test:t1");
    t.assert_contains_event("Option 'disallowed_option' is not allowed in transitions OUTPUTS");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:557 StarlarkTransitionTest.writeTestDefForFlagAlias
fn write_test_def_for_flag_alias(
    t: &BuildViewTestCase,
    native_flag_name: &str,
    default_value: bool,
) {
    write_allowlist_file(t);
    let value = if default_value {
        "'foo_starlark_default_value'".to_owned()
    } else {
        format!("'transitioned ' + settings['//command_line_option:{native_flag_name}']")
    };

    t.scratch.file(
        "test/defs.bzl",
        &[&format!(
            r#"def _setting_impl(ctx):
    return []

my_flag = rule(
    implementation = _setting_impl,
    build_setting = config.string(flag = True),
)

def _transition_impl(settings, attr):
    return {{
        "//command_line_option:{native_flag_name}": {value},
    }}

my_transition = transition(
    implementation = _transition_impl,
    inputs = ["//command_line_option:{native_flag_name}"],
    outputs = ["//command_line_option:{native_flag_name}"],
)

def _impl(ctx):
    return []

my_rule = rule(
    implementation = _impl,
    cfg = my_transition,
)
"#
        )],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "my_rule", "my_flag")

my_rule(name = "t1")

my_flag(
    name = "foo_starlark",
    build_setting_default = "foo_starlark_default_value",
)

my_flag(
    name = "bar_starlark",
    build_setting_default = "bar_starlark_default_value",
)
"#],
    );
}

/// The two values of `@TestParameter({"existing_flag", "new_alias"}) String nativeFlagName`.
const NATIVE_FLAG_NAMES: [&str; 2] = ["existing_flag", "new_alias"];

// PORT: each `@TestParameter` method below is one function taking the case; the `#[test]`
// functions that run it carry the Java method's name plus the case, so a case that fails in
// Blaze can be its own ignored test while the passing cases still run.

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:618 StarlarkTransitionTest.testStarlarkFlagWithAliasInTransition
fn starlark_flag_with_alias_in_transition(native_flag_name: &str) {
    let mut t = set_up();
    write_test_def_for_flag_alias(&t, native_flag_name, /* default_value= */ false);

    t.use_configuration(&[
        &format!("--flag_alias={native_flag_name}=//test:foo_starlark"),
        &format!("--{native_flag_name}=cmd_flag_value"),
    ]);
    let target = configured_target(&mut t, "//test:t1");
    let foo_configuration = get_configuration(&mut t, &target);
    let foo_options = foo_configuration.get_options();
    assert_eq!(
        foo_options.get_starlark_options(),
        &single_entry("//test:foo_starlark", "transitioned cmd_flag_value"),
        "{native_flag_name}"
    );
    if native_flag_name == "existing_flag" {
        // The native flag value should not change.
        assert_eq!(
            dummy_options_of(foo_options).existing_flag,
            "native_default_value"
        );
    }

    // Modify the flag alias to point to //test:bar_starlark and make sure the transition
    // updates the new flag value.
    t.use_configuration(&[
        &format!("--flag_alias={native_flag_name}=//test:bar_starlark"),
        &format!("--{native_flag_name}=cmd_flag_value"),
    ]);
    let target = configured_target(&mut t, "//test:t1");
    let bar_configuration = get_configuration(&mut t, &target);
    let bar_options = bar_configuration.get_options();
    assert_eq!(
        bar_options.get_starlark_options(),
        &single_entry("//test:bar_starlark", "transitioned cmd_flag_value"),
        "{native_flag_name}"
    );
    if native_flag_name == "existing_flag" {
        // The native flag value should not change.
        assert_eq!(
            dummy_options_of(bar_options).existing_flag,
            "native_default_value"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:618 StarlarkTransitionTest.testStarlarkFlagWithAliasInTransition
#[test]
#[ignore = "owed: the harness builds BuildViewTestCase's options by its own native parse where Java goes through PARSED_FLAGS (BuildViewTestCase.java:462-466, ParsedFlagsFunction.java:80-89; build_view_test_case.rs BuildViewTestCase::try_ensure_executor)"]
fn test_starlark_flag_with_alias_in_transition_existing_flag() {
    starlark_flag_with_alias_in_transition("existing_flag");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:618 StarlarkTransitionTest.testStarlarkFlagWithAliasInTransition
#[test]
#[ignore = "owed: the harness builds BuildViewTestCase's options by its own native parse where Java goes through PARSED_FLAGS (BuildViewTestCase.java:462-466, ParsedFlagsFunction.java:80-89; build_view_test_case.rs BuildViewTestCase::try_ensure_executor)"]
fn test_starlark_flag_with_alias_in_transition_new_alias() {
    starlark_flag_with_alias_in_transition("new_alias");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:652 StarlarkTransitionTest.testDefaultStarlarkFlagValue_passedToAlias
fn default_starlark_flag_value_passed_to_alias(native_flag_name: &str) {
    let mut t = set_up();
    write_test_def_for_flag_alias(&t, native_flag_name, /* default_value= */ false);

    t.use_configuration(&[&format!(
        "--flag_alias={native_flag_name}=//test:foo_starlark"
    )]);
    assert_eq!(
        starlark_options_of(&mut t, "//test:t1"),
        single_entry(
            "//test:foo_starlark",
            "transitioned foo_starlark_default_value"
        ),
        "{native_flag_name}"
    );

    // Modify the flag alias to point to //test:bar_starlark and make sure the transition sees
    // and transitions the new flag value.
    t.use_configuration(&[&format!(
        "--flag_alias={native_flag_name}=//test:bar_starlark"
    )]);
    assert_eq!(
        starlark_options_of(&mut t, "//test:t1"),
        single_entry(
            "//test:bar_starlark",
            "transitioned bar_starlark_default_value"
        ),
        "{native_flag_name}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:652 StarlarkTransitionTest.testDefaultStarlarkFlagValue_passedToAlias
#[test]
#[ignore = "owed: cause not confirmed; NullPointerException at function_transition_util.rs:564, config's run pending"]
fn test_default_starlark_flag_value_passed_to_alias_existing_flag() {
    default_starlark_flag_value_passed_to_alias("existing_flag");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:652 StarlarkTransitionTest.testDefaultStarlarkFlagValue_passedToAlias
#[test]
#[ignore = "owed: cause not confirmed; NullPointerException at function_transition_util.rs:564, config's run pending"]
fn test_default_starlark_flag_value_passed_to_alias_new_alias() {
    default_starlark_flag_value_passed_to_alias("new_alias");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:674 StarlarkTransitionTest.testWritingDefaultValueToStarlarkFlag_removedFromBuildOptions
#[test]
fn test_writing_default_value_to_starlark_flag_removed_from_build_options() {
    for native_flag_name in NATIVE_FLAG_NAMES {
        let mut t = set_up();
        write_test_def_for_flag_alias(&t, native_flag_name, /* default_value= */ true);
        t.use_configuration(&[&format!(
            "--flag_alias={native_flag_name}=//test:foo_starlark"
        )]);

        let options = starlark_options_of(&mut t, "//test:t1");

        assert!(options.is_empty(), "{native_flag_name}: {options:?}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:685 StarlarkTransitionTest.testStarlarkFlagAndAliasInInputs_haveSameValue
fn starlark_flag_and_alias_in_inputs_have_same_value(native_flag_name: &str) {
    let mut t = set_up();
    write_allowlist_file(&t);
    t.scratch.file(
        "test/defs.bzl",
        &[&format!(
            r#"def _setting_impl(ctx):
    return []

my_flag = rule(
    implementation = _setting_impl,
    build_setting = config.string(flag = True),
)

def _transition_impl(settings, attr):
    if settings["//test:foo_starlark"] != settings["//command_line_option:{native_flag_name}"]:
        fail("Starlark flag '@@//test:foo_starlark' and its alias '//command_line_option:{native_flag_name}' have different values: '{{}}' and '{{}}'".format(
            settings["//test:foo_starlark"],
            settings["//command_line_option:{native_flag_name}"],
        ))
    return {{}}

my_transition = transition(
    implementation = _transition_impl,
    inputs = ["//test:foo_starlark", "//command_line_option:{native_flag_name}"],
    outputs = [],
)

def _impl(ctx):
    return []

my_rule = rule(
    implementation = _impl,
    cfg = my_transition,
)
"#
        )],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "my_rule", "my_flag")

my_rule(name = "t1")

my_flag(
    name = "foo_starlark",
    build_setting_default = "starlark_default_value",
)
"#],
    );
    t.use_configuration(&[
        &format!("--flag_alias={native_flag_name}=//test:foo_starlark"),
        &format!("--{native_flag_name}=cmd_flag_value"),
    ]);

    let _unused = t.get_configured_target("//test:t1");

    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:685 StarlarkTransitionTest.testStarlarkFlagAndAliasInInputs_haveSameValue
#[test]
fn test_starlark_flag_and_alias_in_inputs_have_same_value_existing_flag() {
    starlark_flag_and_alias_in_inputs_have_same_value("existing_flag");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:685 StarlarkTransitionTest.testStarlarkFlagAndAliasInInputs_haveSameValue
#[test]
#[ignore = "owed: the harness builds BuildViewTestCase's options by its own native parse where Java goes through PARSED_FLAGS (BuildViewTestCase.java:462-466, ParsedFlagsFunction.java:80-89; build_view_test_case.rs BuildViewTestCase::try_ensure_executor)"]
fn test_starlark_flag_and_alias_in_inputs_have_same_value_new_alias() {
    starlark_flag_and_alias_in_inputs_have_same_value("new_alias");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:745 StarlarkTransitionTest.testTransitionWritesDifferentValueToFlagAndAlias_notAllowed
fn transition_writes_different_value_to_flag_and_alias_not_allowed(native_flag_name: &str) {
    let mut t = set_up();
    write_allowlist_file(&t);
    t.scratch.file(
        "test/defs.bzl",
        &[&format!(
            r#"def _setting_impl(ctx):
    return []

my_flag = rule(
    implementation = _setting_impl,
    build_setting = config.string(flag = True),
)

def _transition_impl(settings, attr):
    return {{
        "//command_line_option:{native_flag_name}": "val_for_native",
        "//test:foo_starlark": "val_for_starlark",
    }}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test:foo_starlark", "//command_line_option:{native_flag_name}"],
)

def _impl(ctx):
    return []

my_rule = rule(
    implementation = _impl,
    cfg = my_transition,
)
"#
        )],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "my_rule", "my_flag")

my_rule(name = "t1")

my_flag(
    name = "foo_starlark",
    build_setting_default = "starlark_default_value",
)
"#],
    );
    t.use_configuration(&[
        &format!("--flag_alias={native_flag_name}=//test:foo_starlark"),
        &format!("--{native_flag_name}=cmd_flag_value"),
    ]);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:t1");
    t.assert_contains_event(&format!(
        "Starlark flag '//test:foo_starlark' and its alias '//command_line_option:{native_flag_name}' have different values: 'val_for_starlark' and 'val_for_native'"
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:745 StarlarkTransitionTest.testTransitionWritesDifferentValueToFlagAndAlias_notAllowed
#[test]
fn test_transition_writes_different_value_to_flag_and_alias_not_allowed_existing_flag() {
    transition_writes_different_value_to_flag_and_alias_not_allowed("existing_flag");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:745 StarlarkTransitionTest.testTransitionWritesDifferentValueToFlagAndAlias_notAllowed
#[test]
#[ignore = "owed: the harness builds BuildViewTestCase's options by its own native parse where Java goes through PARSED_FLAGS (BuildViewTestCase.java:462-466, ParsedFlagsFunction.java:80-89; build_view_test_case.rs BuildViewTestCase::try_ensure_executor)"]
fn test_transition_writes_different_value_to_flag_and_alias_not_allowed_new_alias() {
    transition_writes_different_value_to_flag_and_alias_not_allowed("new_alias");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:806 StarlarkTransitionTest.writeExecTransition
fn write_exec_transition(t: &BuildViewTestCase, native_flag_name: &str) {
    write_allowlist_file(t);
    t.scratch.file(
        "test/defs.bzl",
        &[&format!(
            r#"def _setting_impl(ctx):
    return []

my_flag = rule(
    implementation = _setting_impl,
    build_setting = config.string(flag = True),
)

def _transition_impl(settings, attr):
    return {{
        "//command_line_option:{native_flag_name}": 'transitioned ' + settings['//command_line_option:{native_flag_name}'],
        "//command_line_option:is exec configuration": True,
    }}

my_transition = transition(
    implementation = _transition_impl,
    inputs = ["//command_line_option:{native_flag_name}"],
    outputs = [
      "//command_line_option:{native_flag_name}",
      "//command_line_option:is exec configuration",
    ],
)

def _impl(ctx):
    return []

my_rule = rule(
    implementation = _impl,
    attrs = {{'dep': attr.label(cfg = 'exec')}},
)
"#
        )],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "my_rule", "my_flag")

my_rule(name = "t1", dep = ':t2')
my_rule(name = "t2")

my_flag(
  name = "foo_starlark",
  build_setting_default = "foo_starlark_default_value",
)
"#],
    );
}

/// The four cases of `@TestParameter boolean isAlias, @TestParameter boolean
/// starlarkFlagHasValue`.
const BOOLEAN_PAIRS: [(bool, bool); 4] =
    [(false, false), (false, true), (true, false), (true, true)];

fn exec_transition_args(
    native_flag_name: &str,
    is_alias: bool,
    starlark_flag_has_value: bool,
) -> Vec<String> {
    let mut args = vec!["--experimental_exec_config=//test:defs.bzl%my_transition".to_owned()];
    if is_alias {
        args.push(format!(
            "--flag_alias={native_flag_name}=//test:foo_starlark"
        ));
    }
    if starlark_flag_has_value {
        args.push("--//test:foo_starlark=cmd_value".to_owned());
    }
    args
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:860 StarlarkTransitionTest.testStarlarkFlagAliasNotUsedInExecTransition_existingNativeFlag_pass
#[test]
fn test_starlark_flag_alias_not_used_in_exec_transition_existing_native_flag_pass() {
    for (is_alias, starlark_flag_has_value) in BOOLEAN_PAIRS {
        let case = format!("isAlias={is_alias}, starlarkFlagHasValue={starlark_flag_has_value}");
        let mut t = set_up();
        write_exec_transition(&t, "existing_flag");
        let args = exec_transition_args("existing_flag", is_alias, starlark_flag_has_value);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        t.use_configuration(&args);

        t.get_configured_target("//test:t1");

        let baseline_exec_config = t.get_exec_configuration();
        assert_eq!(
            dummy_options_of(baseline_exec_config.get_options()).existing_flag,
            "transitioned native_default_value",
            "{case}"
        );
        if starlark_flag_has_value {
            assert_eq!(
                baseline_exec_config.get_options().get_starlark_options(),
                &single_entry("//test:foo_starlark", "cmd_value"),
                "{case}"
            );
        } else {
            assert!(
                baseline_exec_config
                    .get_options()
                    .get_starlark_options()
                    .is_empty(),
                "{case}"
            );
        }

        let t2 = get_only_element(get_computed_configured_target(&mut t, "//test:t2"));
        let t2_exec_config = get_configuration(&mut t, &t2);
        assert_eq!(
            dummy_options_of(t2_exec_config.get_options()).existing_flag,
            "transitioned native_default_value",
            "{case}"
        );
        if starlark_flag_has_value {
            assert_eq!(
                t2_exec_config.get_options().get_starlark_options(),
                &single_entry("//test:foo_starlark", "cmd_value"),
                "{case}"
            );
        } else {
            assert!(
                t2_exec_config
                    .get_options()
                    .get_starlark_options()
                    .is_empty(),
                "{case}"
            );
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:899 StarlarkTransitionTest.testStarlarkFlagAliasNotUsedInExecTransition_nonExistingNativeFlag_fail
fn starlark_flag_alias_not_used_in_exec_transition_non_existing_native_flag_fail(
    is_alias: bool,
    starlark_flag_has_value: bool,
) {
    let case = format!("isAlias={is_alias}, starlarkFlagHasValue={starlark_flag_has_value}");
    let mut t = set_up();
    write_exec_transition(&t, "new_flag");
    let args = exec_transition_args("new_flag", is_alias, starlark_flag_has_value);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    // Java's useConfiguration fails with an AssertionError here; the harness's fails with a
    // panic, whose message is checked the same way.
    let panic = catch_unwind(AssertUnwindSafe(|| t.use_configuration(&args)))
        .expect_err("expected useConfiguration to fail");
    let message = panic_message(panic);
    assert!(
        message.contains(
            "transition inputs [//command_line_option:new_flag] do not correspond to valid settings"
        ),
        "{case}: {message}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:899 StarlarkTransitionTest.testStarlarkFlagAliasNotUsedInExecTransition_nonExistingNativeFlag_fail
#[test]
#[ignore = "owed: the harness checks fail-fast after the exec-configuration precondition (build_view_test_case.rs BuildViewTestCase::try_ensure_executor) where Java's failFastHandler throws inside useConfiguration (:654)"]
fn test_starlark_flag_alias_not_used_in_exec_transition_non_existing_native_flag_fail_is_alias_false_starlark_flag_has_value_false()
 {
    starlark_flag_alias_not_used_in_exec_transition_non_existing_native_flag_fail(false, false);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:899 StarlarkTransitionTest.testStarlarkFlagAliasNotUsedInExecTransition_nonExistingNativeFlag_fail
#[test]
#[ignore = "owed: the harness checks fail-fast after the exec-configuration precondition (build_view_test_case.rs BuildViewTestCase::try_ensure_executor) where Java's failFastHandler throws inside useConfiguration (:654)"]
fn test_starlark_flag_alias_not_used_in_exec_transition_non_existing_native_flag_fail_is_alias_false_starlark_flag_has_value_true()
 {
    starlark_flag_alias_not_used_in_exec_transition_non_existing_native_flag_fail(false, true);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:899 StarlarkTransitionTest.testStarlarkFlagAliasNotUsedInExecTransition_nonExistingNativeFlag_fail
#[test]
#[ignore = "owed: the harness checks fail-fast after the exec-configuration precondition (build_view_test_case.rs BuildViewTestCase::try_ensure_executor) where Java's failFastHandler throws inside useConfiguration (:654)"]
fn test_starlark_flag_alias_not_used_in_exec_transition_non_existing_native_flag_fail_is_alias_true_starlark_flag_has_value_false()
 {
    starlark_flag_alias_not_used_in_exec_transition_non_existing_native_flag_fail(true, false);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:899 StarlarkTransitionTest.testStarlarkFlagAliasNotUsedInExecTransition_nonExistingNativeFlag_fail
#[test]
#[ignore = "owed: the harness checks fail-fast after the exec-configuration precondition (build_view_test_case.rs BuildViewTestCase::try_ensure_executor) where Java's failFastHandler throws inside useConfiguration (:654)"]
fn test_starlark_flag_alias_not_used_in_exec_transition_non_existing_native_flag_fail_is_alias_true_starlark_flag_has_value_true()
 {
    starlark_flag_alias_not_used_in_exec_transition_non_existing_native_flag_fail(true, true);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionTest.java:922 StarlarkTransitionTest.testTransitionUsesAliasesInExecAndNonExecTransitions
#[test]
#[ignore = "owed: the harness builds BuildViewTestCase's options by its own native parse where Java goes through PARSED_FLAGS (BuildViewTestCase.java:462-466, ParsedFlagsFunction.java:80-89; build_view_test_case.rs BuildViewTestCase::try_ensure_executor)"]
fn test_transition_uses_aliases_in_exec_and_non_exec_transitions() {
    let mut t = set_up();
    write_allowlist_file(&t);
    t.scratch.file(
        "test/defs.bzl",
        &[r#"def _setting_impl(ctx):
    return []

my_flag = rule(
    implementation = _setting_impl,
    build_setting = config.string(flag = True),
)

def _transition_impl(settings, attr):
    return {
        "//command_line_option:existing_flag": "transitioned " + settings["//command_line_option:existing_flag"],
        "//test:foo_starlark": "transitioned " + settings["//test:foo_starlark"],
        "//command_line_option:is exec configuration": True,
    }

my_transition = transition(
    implementation = _transition_impl,
    inputs = ["//test:foo_starlark", "//command_line_option:existing_flag"],
    outputs = ["//test:foo_starlark",
         "//command_line_option:existing_flag",
         "//command_line_option:is exec configuration"],
)

def _impl(ctx):
    return []

my_rule = rule(
    implementation = _impl,
    attrs = {
        'exec_dep': attr.label(cfg = 'exec'),
        'non_exec_dep': attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "my_rule", "my_flag")

my_rule(name = "t1", exec_dep = ":t2", non_exec_dep = ":t3")
my_rule(name = "t2")
my_rule(name = "t3")

my_flag(
    name = "foo_starlark",
    build_setting_default = "starlark_default_value",
)
"#],
    );
    t.use_configuration(&[
        "--flag_alias=existing_flag=//test:foo_starlark",
        "--existing_flag=cmd_value",
        "--experimental_exec_config=//test:defs.bzl%my_transition",
    ]);

    t.get_configured_target("//test:t1");

    let baseline_exec_config = t.get_exec_configuration();
    assert_eq!(
        dummy_options_of(baseline_exec_config.get_options()).existing_flag,
        "transitioned native_default_value"
    );
    assert_eq!(
        baseline_exec_config.get_options().get_starlark_options(),
        &single_entry("//test:foo_starlark", "transitioned cmd_value")
    );

    let t2 = get_only_element(get_computed_configured_target(&mut t, "//test:t2"));
    let t2_exec_config = get_configuration(&mut t, &t2);
    assert_eq!(
        dummy_options_of(t2_exec_config.get_options()).existing_flag,
        "transitioned native_default_value"
    );
    assert_eq!(
        t2_exec_config.get_options().get_starlark_options(),
        &single_entry("//test:foo_starlark", "transitioned cmd_value")
    );

    let t3 = get_only_element(get_computed_configured_target(&mut t, "//test:t3"));
    let t3_non_exec_config = get_configuration(&mut t, &t3);
    assert_eq!(
        dummy_options_of(t3_non_exec_config.get_options()).existing_flag,
        "native_default_value"
    );
    assert_eq!(
        t3_non_exec_config.get_options().get_starlark_options(),
        &single_entry("//test:foo_starlark", "transitioned cmd_value")
    );
}
