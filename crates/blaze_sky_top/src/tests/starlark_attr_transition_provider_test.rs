//! Port of `src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java`
//! (a `BuildViewTestCase`): Starlark attribute transitions (`StarlarkAttributeTransitionProvider`).

use std::sync::Arc;

use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configuredtargets::target_value::StarlarkTarget;
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_build_config::build_options::{BuildOptions, StarlarkOptionValue};
use blaze_build_config::output_path_mnemonic_computer::transition_directory_name_fragment;
use blaze_cmdline::Label;
use blaze_optdefs::fragment::core_options::CoreOptions;
use blaze_optdefs::fragment::cpp_options::CppOptions;
use blaze_optdefs::fragment::platform_options::PlatformOptions;
use blaze_options::{EnvVar, OptionScalar};
use indexmap::IndexMap;
use starlark::values::dict::DictRef;
use starlark::values::list::ListRef;
use starlark::values::{OwnedFrozenValue, Value};

use crate::testing::BuildViewTestCase;
use crate::testing::analysis_mock::{PLATFORM_LABEL, TOOLS_REPOSITORY_SCRATCH};
use crate::testing::build_view_test_case::LOADING_PHASE_THREADS;
use crate::testing::dummy_test_fragment::{
    DUMMY_TEST_FRAGMENT, DummyTestOptions, dummy_test_options,
};
use crate::testing::mock_cc_support::BazelMockCcSupport;
use crate::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, TestRuleClassProvider,
};

/// `createRuleClassProvider()` and `@Before setupMyInfo()`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:70 StarlarkAttrTransitionProviderTest.createRuleClassProvider
// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:78 StarlarkAttrTransitionProviderTest.setupMyInfo
fn set_up() -> BuildViewTestCase {
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    TestRuleClassProvider::add_standard_rules(&mut builder);
    builder.add_configuration_fragment(&DUMMY_TEST_FRAGMENT);
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());

    t.scratch
        .file("myinfo/myinfo.bzl", &["MyInfo = provider()"]);

    t.scratch.file("myinfo/BUILD", &[]);
    t
}

/// `getMyInfoFromTarget(configuredTarget)`: the `//myinfo:myinfo.bzl` `MyInfo` of the target.
// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:84 StarlarkAttrTransitionProviderTest.getMyInfoFromTarget
fn get_my_info_from_target(configured_target: &ConfiguredTarget) -> OwnedFrozenValue {
    BuildViewTestCase::get_starlark_provider(configured_target, "//myinfo:myinfo.bzl", "MyInfo")
        .expect("NullPointerException: no MyInfo")
}

/// `getMyInfoFromTarget(target).getValue(name)`, given to `f`.
fn with_my_info_field<R>(
    target: &ConfiguredTarget,
    name: &str,
    f: impl for<'v> FnOnce(Value<'v>) -> R,
) -> R {
    let info = get_my_info_from_target(target);
    starlark::values::Heap::temp(|heap| {
        // SAFETY: the value is used only while `info` (which keeps its frozen heap alive) lives.
        let value = unsafe { info.unchecked_frozen_value() }.to_value();
        let field = value
            .get_attr(name, heap)
            .unwrap_or_else(|e| panic!("{e}"))
            .unwrap_or_else(|| panic!("no field {name}"));
        f(field)
    })
}

/// A Starlark `Target` value as the configured target (the Java cast to `ConfiguredTarget`).
fn as_configured_target(v: Value<'_>) -> ConfiguredTarget {
    StarlarkTarget::configured_target_of(v)
        .unwrap_or_else(|| panic!("ClassCastException: {} is not a Target", v.get_type()))
        .clone()
}

/// `(List<ConfiguredTarget>) value`.
fn as_configured_target_list(v: Value<'_>) -> Vec<ConfiguredTarget> {
    ListRef::from_value(v)
        .unwrap_or_else(|| panic!("ClassCastException: {} is not a list", v.get_type()))
        .iter()
        .map(as_configured_target)
        .collect()
}

/// A dict key: `None` for `Starlark.NONE`, else the string.
fn as_key(v: Value<'_>) -> Option<String> {
    if v.is_none() {
        None
    } else {
        Some(
            v.unpack_str()
                .unwrap_or_else(|| panic!("ClassCastException: key {} is not a string", v))
                .to_owned(),
        )
    }
}

/// `(Map<Object, ConfiguredTarget>) getMyInfoFromTarget(target).getValue(name)`, in the dict's
/// order.
fn get_my_info_target_dict(
    target: &ConfiguredTarget,
    name: &str,
) -> IndexMap<Option<String>, ConfiguredTarget> {
    with_my_info_field(target, name, |v| {
        DictRef::from_value(v)
            .unwrap_or_else(|| panic!("ClassCastException: {} is not a dict", v.get_type()))
            .iter()
            .map(|(k, v)| (as_key(k), as_configured_target(v)))
            .collect()
    })
}

/// `(Dict<String, List<ConfiguredTarget>>) getMyInfoFromTarget(target).getValue(name)`.
fn get_my_info_target_list_dict(
    target: &ConfiguredTarget,
    name: &str,
) -> IndexMap<Option<String>, Vec<ConfiguredTarget>> {
    with_my_info_field(target, name, |v| {
        DictRef::from_value(v)
            .unwrap_or_else(|| panic!("ClassCastException: {} is not a dict", v.get_type()))
            .iter()
            .map(|(k, v)| (as_key(k), as_configured_target_list(v)))
            .collect()
    })
}

/// `(List<ConfiguredTarget>) getMyInfoFromTarget(target).getValue(name)`.
fn get_my_info_target_list(target: &ConfiguredTarget, name: &str) -> Vec<ConfiguredTarget> {
    with_my_info_field(target, name, as_configured_target_list)
}

/// `(ConfiguredTarget) getMyInfoFromTarget(target).getValue(name)`.
fn get_my_info_target(target: &ConfiguredTarget, name: &str) -> ConfiguredTarget {
    with_my_info_field(target, name, as_configured_target)
}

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

/// `target.getConfigurationKey().getOptions().get(DummyTestOptions.class)`, given to `f`.
fn with_key_dummy_test_options<R>(
    target: &ConfiguredTarget,
    f: impl FnOnce(&DummyTestOptions) -> R,
) -> R {
    let key = target
        .get_configuration_key()
        .expect("NullPointerException: no configuration key");
    f(dummy_test_options_of(key.get_options()))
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

/// `target.getConfigurationKey().getOptions().get(CppOptions.class).coptList`.
fn key_copt_list(target: &ConfiguredTarget) -> Vec<String> {
    let key = target
        .get_configuration_key()
        .expect("NullPointerException: no configuration key");
    key.get_options()
        .get::<CppOptions>()
        .expect("NullPointerException: no CppOptions")
        .copt_list
        .clone()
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

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1524 StarlarkAttrTransitionProviderTest.getCoreOptions
fn get_compilation_mode(t: &mut BuildViewTestCase, target: &ConfiguredTarget) -> String {
    let configuration = get_configuration(t, target);
    configuration
        .get_options()
        .get::<CoreOptions>()
        .expect("NullPointerException: no CoreOptions")
        .compilation_mode
        .java_to_string()
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1528 StarlarkAttrTransitionProviderTest.getStarlarkOptions
fn get_starlark_options(
    t: &mut BuildViewTestCase,
    target: &ConfiguredTarget,
) -> IndexMap<Label, StarlarkOptionValue> {
    get_configuration(t, target)
        .get_options()
        .get_starlark_options()
        .clone()
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1532 StarlarkAttrTransitionProviderTest.getStarlarkOption
fn get_starlark_option(
    t: &mut BuildViewTestCase,
    target: &ConfiguredTarget,
    abs_name: &str,
) -> Option<StarlarkOptionValue> {
    get_starlark_options(t, target)
        .get(&Label::parse_canonical_unchecked(abs_name))
        .cloned()
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1536 StarlarkAttrTransitionProviderTest.getMnemonic
fn get_mnemonic(t: &mut BuildViewTestCase, target: &ConfiguredTarget) -> String {
    get_configuration(t, target).get_mnemonic().to_owned()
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

/// Truth `assertThat(actual).endsWith(suffix)`.
fn assert_ends_with(actual: &str, suffix: &str) {
    assert!(
        actual.ends_with(suffix),
        "expected {actual:?} to end with {suffix:?}"
    );
}

/// Truth `assertThat(actual).contains(part)`.
fn assert_contains(actual: &str, part: &str) {
    assert!(
        actual.contains(part),
        "expected {actual:?} to contain {part:?}"
    );
}

/// Truth `assertThat(actual).doesNotContain(part)`.
fn assert_does_not_contain(actual: &str, part: &str) {
    assert!(
        !actual.contains(part),
        "expected {actual:?} not to contain {part:?}"
    );
}

/// `BazelMockAndroidSupport.setupNdk(mockToolsConfig)`.
// Java: src/test/java/com/google/devtools/build/lib/packages/util/BazelMockAndroidSupport.java:29 BazelMockAndroidSupport.setupNdk
fn setup_ndk(t: &mut BuildViewTestCase) {
    crate::testing::mock_cc_support::BazelMockAndroidSupport::setup_ndk(&t.mock_tools_config);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:92 StarlarkAttrTransitionProviderTest.writeBasicTestFiles
fn write_basic_test_files(t: &mut BuildViewTestCase) {
    BazelMockCcSupport.setup_cc_toolchain_config_for_cpu(&t.mock_tools_config, &["armeabi-v7a"]);
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def transition_func(settings, attr):
    return [
        {"//command_line_option:cpu": "k8"},
        {"//command_line_option:cpu": "armeabi-v7a"},
    ]

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = ["//command_line_option:cpu"],
)

def impl(ctx):
    return MyInfo(
        attr_deps = ctx.split_attr.deps,
        attr_dep = ctx.split_attr.dep,
    )

my_rule = rule(
    implementation = impl,
    attrs = {
        "deps": attr.label_list(cfg = my_transition),
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
    deps = [
        ":main1",
        ":main2",
    ],
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)

cc_binary(
    name = "main2",
    srcs = ["main2.c"],
)
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:154 StarlarkAttrTransitionProviderTest.testStarlarkSplitTransitionSplitAttr
#[test]
fn test_starlark_split_transition_split_attr() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def transition_func(settings, attr):
    return {
        "amsterdam": {"//command_line_option:foo": "stroopwafel"},
        "paris": {"//command_line_option:foo": "crepe"},
    }

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)

def _impl(ctx):
    return MyInfo(split_attr_dep = ctx.split_attr.dep)

my_rule = rule(
    implementation = _impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)

def _s_impl_e(ctx):
    return []

simple_rule = rule(_s_impl_e)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[
            r#"load("//test/starlark:rules.bzl", "my_rule", "simple_rule")

my_rule(
    name = "test",
    dep = ":dep",
)

simple_rule(name = "dep")
"#,
        ],
    );
    let target = configured_target(&mut t, "//test/starlark:test");
    let split_attr = get_my_info_target_dict(&target, "split_attr_dep");
    assert_contains_exactly(
        split_attr.keys().cloned().collect(),
        vec![Some("amsterdam".to_owned()), Some("paris".to_owned())],
    );
    let ct = split_attr[&Some("amsterdam".to_owned())].clone();
    assert_eq!(
        with_dummy_test_options(&mut t, &ct, |o| o.foo.clone()),
        "stroopwafel"
    );
    let ct = split_attr[&Some("paris".to_owned())].clone();
    assert_eq!(
        with_dummy_test_options(&mut t, &ct, |o| o.foo.clone()),
        "crepe"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:219 StarlarkAttrTransitionProviderTest.testStarlarkListSplitTransitionSplitAttr
#[test]
fn test_starlark_list_split_transition_split_attr() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def transition_func(settings, attr):
    return [
        {"//command_line_option:foo": "stroopwafel"},
        {"//command_line_option:foo": "crepe"},
    ]

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)

def _impl(ctx):
    return MyInfo(split_attr_dep = ctx.split_attr.dep)

my_rule = rule(
    implementation = _impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)

def _s_impl_e(ctx):
    return []

simple_rule = rule(_s_impl_e)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[
            r#"load("//test/starlark:rules.bzl", "my_rule", "simple_rule")

my_rule(
    name = "test",
    dep = ":dep",
)

simple_rule(name = "dep")
"#,
        ],
    );
    let target = configured_target(&mut t, "//test/starlark:test");
    let split_attr = get_my_info_target_dict(&target, "split_attr_dep");
    assert_contains_exactly(
        split_attr.keys().cloned().collect(),
        vec![Some("0".to_owned()), Some("1".to_owned())],
    );
    let ct = split_attr[&Some("0".to_owned())].clone();
    assert_eq!(
        with_dummy_test_options(&mut t, &ct, |o| o.foo.clone()),
        "stroopwafel"
    );
    let ct = split_attr[&Some("1".to_owned())].clone();
    assert_eq!(
        with_dummy_test_options(&mut t, &ct, |o| o.foo.clone()),
        "crepe"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:279 StarlarkAttrTransitionProviderTest.testStarlarkPatchTransitionSplitAttr
#[test]
fn test_starlark_patch_transition_split_attr() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def transition_func(settings, attr):
    return {"//command_line_option:foo": "stroopwafel"}

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)

def _impl(ctx):
    return MyInfo(split_attr_dep = ctx.split_attr.dep)

my_rule = rule(
    implementation = _impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)

def _s_impl_e(ctx):
    return []

simple_rule = rule(_s_impl_e)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[
            r#"load("//test/starlark:rules.bzl", "my_rule", "simple_rule")

my_rule(
    name = "test",
    dep = ":dep",
)

simple_rule(name = "dep")
"#,
        ],
    );
    let target = configured_target(&mut t, "//test/starlark:test");
    let split_attr = get_my_info_target_dict(&target, "split_attr_dep");
    assert_contains_exactly(split_attr.keys().cloned().collect(), vec![None]);
    let ct = split_attr[&None].clone();
    assert_eq!(
        with_dummy_test_options(&mut t, &ct, |o| o.foo.clone()),
        "stroopwafel"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:338 StarlarkAttrTransitionProviderTest.testStarlarkConfigSplitAttr
#[test]
fn test_starlark_config_split_attr() {
    let mut t = set_up();
    // This is a customized test case for b/152078818, where a starlark transition that takes a
    // starlark config as input caused a failure when no custom values were provided for the config.
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def _build_setting_impl(ctx):
    return []

string_flag = rule(
    implementation = _build_setting_impl,
    build_setting = config.string(flag = True),
)

def transition_func(settings, attr):
    return {"amsterdam": {"//command_line_option:foo": "stroopwafel"}}

my_transition = transition(
    implementation = transition_func,
    inputs = ["//test/starlark:custom_arg"],
    outputs = ["//command_line_option:foo"],
)

def _impl(ctx):
    return MyInfo(split_attr_dep = ctx.split_attr.dep)

my_rule = rule(
    implementation = _impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)

def _s_impl_e(ctx):
    return []

simple_rule = rule(_s_impl_e)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[
            r#"load("//test/starlark:rules.bzl", "my_rule", "simple_rule", "string_flag")

string_flag(
    name = "custom_arg",
    build_setting_default = "ski",
)

my_rule(
    name = "test",
    dep = ":dep",
)

simple_rule(name = "dep")
"#,
        ],
    );
    // Run the analysis phase with the default options, i.e. no custom flags first.
    t.get_configured_target("//test/starlark:test");
    // b/152078818 was unique in that an error was hidden until the next run due to how event replay
    // was done. Test it by supplying a value to the starlark config, which should trigger the
    // analysis phase again.
    t.use_configuration(&["--//test/starlark:custom_arg=snowboard"]);
    t.get_configured_target("//test/starlark:test");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:413 StarlarkAttrTransitionProviderTest.testStarlarkSplitTransitionSplitAttrSingleUnchanged
#[test]
fn test_starlark_split_transition_split_attr_single_unchanged() {
    let mut t = set_up();
    t.use_configuration(&["--foo=stroopwafel"]);
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def transition_func(settings, attr):
    return {
        "amsterdam": {"//command_line_option:foo": "stroopwafel"},
    }

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)

def _impl(ctx):
    return MyInfo(split_attr_dep = ctx.split_attr.dep)

my_rule = rule(
    implementation = _impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)

def _s_impl_e(ctx):
    return []

simple_rule = rule(_s_impl_e)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[
            r#"load("//test/starlark:rules.bzl", "my_rule", "simple_rule")

my_rule(
    name = "test",
    dep = ":dep",
)

simple_rule(name = "dep")
"#,
        ],
    );
    let target = configured_target(&mut t, "//test/starlark:test");
    let split_attr = get_my_info_target_dict(&target, "split_attr_dep");
    assert_contains_exactly(
        split_attr.keys().cloned().collect(),
        vec![Some("amsterdam".to_owned())],
    );
    let ct = split_attr[&Some("amsterdam".to_owned())].clone();
    assert_eq!(
        with_dummy_test_options(&mut t, &ct, |o| o.foo.clone()),
        "stroopwafel"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:475 StarlarkAttrTransitionProviderTest.testFunctionSplitTransitionCheckAttrDeps
#[test]
fn test_function_split_transition_check_attr_deps() {
    let mut t = set_up();
    write_basic_test_files(&mut t);
    let target = configured_target(&mut t, "//test/starlark:test");
    test_split_transition_check_attr_deps(&mut t, &target);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:481 StarlarkAttrTransitionProviderTest.testFunctionSplitTransitionCheckAttrDep
#[test]
fn test_function_split_transition_check_attr_dep() {
    let mut t = set_up();
    write_basic_test_files(&mut t);
    let target = configured_target(&mut t, "//test/starlark:test");
    test_split_transition_check_attr_dep(&mut t, &target);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:487 StarlarkAttrTransitionProviderTest.testNullTransitionAttributeWithMissingSkyframeDep
#[test]
fn test_null_transition_attribute_with_missing_skyframe_dep() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def transition_func(settings, attr):
    return {"//test/starlark/nested:flag": True}

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = ["//test/starlark/nested:flag"],
)

def _impl(ctx):
    return MyInfo(data = ctx.attr.data)

my_rule = rule(
    implementation = _impl,
    attrs = {
        "data": attr.label_list(cfg = my_transition, allow_files = True, default = []),
    },
)

def _basic_impl(ctx):
    return []

bool_flag = rule(
    implementation = _basic_impl,
    build_setting = config.bool(flag = True),
)
"#],
    );
    t.scratch.file(
        "test/starlark/nested/BUILD",
        &[r#"load("//test/starlark:rules.bzl", "bool_flag")

bool_flag(
    name = "flag",
    build_setting_default = False,
)
"#],
    );
    t.scratch
        .file("test/starlark/some_file.txt", &["Random content"]);
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:rules.bzl", "my_rule")

my_rule(
    name = "test",
    data = ["some_file.txt"],
)
"#],
    );
    assert!(t.get_configured_target("//test/starlark:test").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:547 StarlarkAttrTransitionProviderTest.testTargetAndRuleNotInAllowlist
#[test]
fn test_target_and_rule_not_in_allowlist() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        &format!("{TOOLS_REPOSITORY_SCRATCH}tools/allowlists/function_transition_allowlist/BUILD"),
        &[
            "package_group(",
            "    name = 'function_transition_allowlist',",
            "    packages = [",
            "        '//test/...',",
            "    ],",
            ")",
        ],
    );
    BazelMockCcSupport.setup_cc_toolchain_config_for_cpu(&t.mock_tools_config, &["armeabi-v7a"]);
    t.scratch.file(
        "not_allowlisted/my_rule.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def transition_func(settings, attr):
    return [
        {"//command_line_option:cpu": "k8"},
        {"//command_line_option:cpu": "armeabi-v7a"},
    ]

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = ["//command_line_option:cpu"],
)

def impl(ctx):
    return MyInfo(
        attr_deps = ctx.attr.deps,
        attr_dep = ctx.attr.dep,
    )

my_rule = rule(
    implementation = impl,
    attrs = {
        "deps": attr.label_list(cfg = my_transition),
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "not_allowlisted/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("//not_allowlisted:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main",
)

cc_binary(
    name = "main",
    srcs = ["main.c"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//not_allowlisted:test");
    t.assert_contains_event("Non-allowlisted use of Starlark transition");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:611 StarlarkAttrTransitionProviderTest.testSplitTransitionCheckAttrDeps
fn test_split_transition_check_attr_deps(t: &mut BuildViewTestCase, target: &ConfiguredTarget) {
    let attr_deps = get_my_info_target_list_dict(target, "attr_deps");
    assert_eq!(attr_deps.len(), 2);
    // ListMultimap<String, Object> attrDepsMap: cpu -> target, for every dep.
    let mut attr_deps_map: IndexMap<String, usize> = IndexMap::new();
    for ct in attr_deps.values().flatten() {
        let cpu = get_configuration(t, ct).get_cpu().to_owned();
        *attr_deps_map.entry(cpu).or_default() += 1;
    }
    assert_eq!(attr_deps_map.get("k8").copied().unwrap_or(0), 2);
    assert_eq!(attr_deps_map.get("armeabi-v7a").copied().unwrap_or(0), 2);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:625 StarlarkAttrTransitionProviderTest.testSplitTransitionCheckAttrDep
fn test_split_transition_check_attr_dep(t: &mut BuildViewTestCase, target: &ConfiguredTarget) {
    // Check that even though my_rule.dep is defined as a single label, ctx.attr.dep is still a list
    // with multiple ConfiguredTarget objects because of the two different CPUs.
    let attr_dep = get_my_info_target_dict(target, "attr_dep");
    assert_eq!(attr_dep.len(), 2);
    let mut attr_dep_map: IndexMap<String, usize> = IndexMap::new();
    for ct in attr_dep.values() {
        let cpu = get_configuration(t, ct).get_cpu().to_owned();
        *attr_dep_map.entry(cpu).or_default() += 1;
    }
    assert_eq!(attr_dep_map.get("k8").copied().unwrap_or(0), 1);
    assert_eq!(attr_dep_map.get("armeabi-v7a").copied().unwrap_or(0), 1);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:640 StarlarkAttrTransitionProviderTest.writeReadSettingsTestFiles
fn write_read_settings_test_files(t: &mut BuildViewTestCase) {
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def _flag_impl(ctx):
    pass

string_flag = rule(
    implementation = _flag_impl,
    build_setting = config.string(flag = True),
)

string_list_flag = rule(
    implementation = _flag_impl,
    build_setting = config.string_list(flag = True),
)

def transition_func(settings, attr):
    transitions = []
    for val in settings["//test/starlark:source"]:
        transitions.append({"//test/starlark:dest": val})
    return transitions

my_transition = transition(
    implementation = transition_func,
    inputs = ["//test/starlark:source"],
    outputs = ["//test/starlark:dest"],
)

def impl(ctx):
    return MyInfo(attr_dep = ctx.split_attr.dep)

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("//test/starlark:my_rule.bzl", "my_rule", "string_list_flag", "string_flag")

string_list_flag(
    name = "source",
    build_setting_default = [],
)

string_flag(
    name = "dest",
    build_setting_default = "",
)

my_rule(
    name = "test",
    dep = ":main",
)

cc_binary(
    name = "main",
    srcs = ["main.c"],
)
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:711 StarlarkAttrTransitionProviderTest.testReadSettingsSplitDepAttrDep
#[test]
fn test_read_settings_split_dep_attr_dep() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_for_cpu(&t.mock_tools_config, &["armeabi-v7a"]);
    write_read_settings_test_files(&mut t);
    t.use_configuration(&["--//test/starlark:source=first,second"]);
    let target = configured_target(&mut t, "//test/starlark:test");
    let split_dep = get_my_info_target_dict(&target, "attr_dep");
    assert_eq!(split_dep.len(), 2);
    let mut values: Vec<StarlarkOptionValue> = Vec::new();
    for ct in split_dep.values() {
        let value = get_configuration(&mut t, ct)
            .get_options()
            .get_starlark_options()
            .get(&Label::parse_canonical_unchecked("//test/starlark:dest"))
            .cloned()
            .expect("ClassCastException: null");
        if !values.contains(&value) {
            values.push(value);
        }
    }
    assert_contains_exactly(
        values,
        vec![
            StarlarkOptionValue::Str("first".to_owned()),
            StarlarkOptionValue::Str("second".to_owned()),
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:736 StarlarkAttrTransitionProviderTest.writeOptionConversionTestFiles
fn write_option_conversion_test_files(t: &mut BuildViewTestCase) {
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def transition_func(settings, attr):
    return {
        "//command_line_option:cpu": "armeabi-v7a",
        "//command_line_option:dynamic_mode": "off",
    }

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = [
        "//command_line_option:cpu",
        "//command_line_option:dynamic_mode",
    ],
)

def impl(ctx):
    return MyInfo(attr_dep = ctx.attr.dep)

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:my_rule.bzl", "my_rule")
load("@rules_cc//cc:cc_binary.bzl", "cc_binary")

my_rule(
    name = "test",
    dep = ":main",
)

cc_binary(
    name = "main",
    srcs = ["main.c"],
)
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:787 StarlarkAttrTransitionProviderTest.testOptionConversionCpu
#[test]
fn test_option_conversion_cpu() {
    let mut t = set_up();
    write_option_conversion_test_files(&mut t);
    setup_ndk(&mut t);
    // cc_binary needs this
    let target = configured_target(&mut t, "//test/starlark:test");
    let dep = get_my_info_target_list(&target, "attr_dep");
    assert_eq!(dep.len(), 1);
    let only = get_only_element(dep);
    assert_eq!(get_configuration(&mut t, &only).get_cpu(), "armeabi-v7a");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:800 StarlarkAttrTransitionProviderTest.writeReadAndPassthroughOptionsTestFiles
fn write_read_and_passthrough_options_test_files(t: &mut BuildViewTestCase) {
    t.scratch.file(
        "test/skylark/my_rule.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

settings_under_test = {
    "//command_line_option:cpu": "armeabi-v7a",
    "//command_line_option:compilation_mode": "dbg",
    "//command_line_option:platform_suffix": "my-platform-suffix",
}

def set_options_transition_func(settings, attr):
    return settings_under_test

def passthrough_transition_func(settings, attr):
    # All values in this test should be possible to copy within Starlark.
    ret = dict(settings)

    # All values in this test should be possible to read within Starlark.
    # This does not mean that it is possible to set a string value for all settings,
    # e.g. //command_line_option:bazes should be set to a list of strings.
    for key, expected_value in settings_under_test.items():
        if str(ret[key]) != expected_value:
            fail("%s did not pass through, got %r expected %r" %
                 (key, str(ret[key]), expected_value))
    ret["//command_line_option:bazes"] = ["ok"]
    return ret

my_set_options_transition = transition(
    implementation = set_options_transition_func,
    inputs = [],
    outputs = settings_under_test.keys(),
)
my_passthrough_transition = transition(
    implementation = passthrough_transition_func,
    inputs = settings_under_test.keys(),
    outputs = ["//command_line_option:bazes"] + settings_under_test.keys(),
)

def impl(ctx):
    return MyInfo(attr_dep = ctx.attr.dep)

my_set_options_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_set_options_transition),
    },
)
my_passthrough_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_passthrough_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/skylark/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("//test/skylark:my_rule.bzl", "my_passthrough_rule", "my_set_options_rule")

my_set_options_rule(
    name = "top",
    dep = ":test",
)

my_passthrough_rule(
    name = "test",
    dep = ":main",
)

cc_binary(
    name = "main",
    srcs = ["main.c"],
)
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:881 StarlarkAttrTransitionProviderTest.testCompilationModeReadableInStarlarkTransitions
#[test]
fn test_compilation_mode_readable_in_starlark_transitions() {
    let mut t = set_up();
    write_read_and_passthrough_options_test_files(&mut t);
    setup_ndk(&mut t);
    // cc_binary needs this
    let top_target = configured_target(&mut t, "//test/skylark:top");
    let top_dep = get_my_info_target_list(&top_target, "attr_dep");
    assert_eq!(top_dep.len(), 1);
    let test_target = get_only_element(top_dep);
    let test_dep = get_my_info_target_list(&test_target, "attr_dep");
    assert_eq!(test_dep.len(), 1);
    let main_target = get_only_element(test_dep);
    assert_contains_exactly(
        with_dummy_test_options(&mut t, &main_target, |o| o.bazes.clone()),
        vec!["ok".to_owned()],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:902 StarlarkAttrTransitionProviderTest.testUndeclaredOptionKey
#[test]
fn test_undeclared_option_key() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"def transition_func(settings, attr):
    return {"//command_line_option:cpu": "k8"}

my_transition = transition(implementation = transition_func, inputs = [], outputs = [])

def impl(ctx):
    return []

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:test");
    t.assert_contains_event(
        "transition function returned undeclared output '//command_line_option:cpu'",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:945 StarlarkAttrTransitionProviderTest.testDeclaredOutputNotReturned
#[test]
fn test_declared_output_not_returned() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"def transition_func(settings, attr):
    return {"//command_line_option:cpu": "k8"}

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = [
        "//command_line_option:cpu",
        "//command_line_option:host_cpu",
    ],
)

def impl(ctx):
    return []

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:test");
    t.assert_contains_event("transition outputs [//command_line_option:host_cpu] were not defined by transition function");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:996 StarlarkAttrTransitionProviderTest.testSettingsContainOnlyInputs
#[test]
fn test_settings_contain_only_inputs() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"def transition_func(settings, attr):
    if (len(settings) != 2 or
        (not settings["//command_line_option:host_cpu"]) or
        (not settings["//command_line_option:cpu"])):
        fail()
    return {"//command_line_option:cpu": "k8"}

my_transition = transition(
    implementation = transition_func,
    inputs = [
        "//command_line_option:host_cpu",
        "//command_line_option:cpu",
    ],
    outputs = ["//command_line_option:cpu"],
)

def impl(ctx):
    return []

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    assert!(t.get_configured_target("//test/starlark:test").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1048 StarlarkAttrTransitionProviderTest.testInvalidInputKey
#[test]
fn test_invalid_input_key() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"def transition_func(settings, attr):
    return {"//command_line_option:cpu": "k8"}

my_transition = transition(
    implementation = transition_func,
    inputs = ["cpu"],
    outputs = ["//command_line_option:cpu"],
)

def impl(ctx):
    return []

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:test");
    t.assert_contains_event("invalid transition input 'cpu'. If this is intended as a native option, it must begin with //command_line_option:");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1096 StarlarkAttrTransitionProviderTest.testInvalidNativeOptionInput
#[test]
fn test_invalid_native_option_input() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"def transition_func(settings, attr):
    return {"//command_line_option:cpu": "k8"}

my_transition = transition(
    implementation = transition_func,
    inputs = ["//command_line_option:foop", "//command_line_option:barp"],
    outputs = ["//command_line_option:cpu"],
)

def impl(ctx):
    return []

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:test");
    t.assert_contains_event("transition inputs [//command_line_option:barp, //command_line_option:foop] do not correspond to valid settings");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1144 StarlarkAttrTransitionProviderTest.testInvalidNativeOptionOutput
#[test]
fn test_invalid_native_option_output() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"def transition_func(settings, attr):
    return {"//command_line_option:foobarbaz": "k8"}

my_transition = transition(
    implementation = transition_func,
    inputs = ["//command_line_option:cpu"],
    outputs = ["//command_line_option:foobarbaz"],
)

def impl(ctx):
    return []

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:test");
    t.assert_contains_event(
        "transition outputs [//command_line_option:foobarbaz] do not correspond to valid settings",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1192 StarlarkAttrTransitionProviderTest.testBannedNativeOptionOutput
#[test]
fn test_banned_native_option_output() {
    let mut t = set_up();
    // Just picked an arbitrary incompatible_ flag; however, could be any flag
    // besides incompatible_enable_cc_toolchain_resolution (and might not even need to be real).
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"def transition_func(settings, attr):
    return {"//command_line_option:incompatible_merge_genfiles_directory": True}

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = ["//command_line_option:incompatible_merge_genfiles_directory"],
)

def impl(ctx):
    return []

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:test");
    t.assert_contains_event("Invalid transition output '//command_line_option:incompatible_merge_genfiles_directory'. Cannot transition on --experimental_* or --incompatible_* options");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1242 StarlarkAttrTransitionProviderTest.testInvalidOutputKey
#[test]
fn test_invalid_output_key() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"def transition_func(settings, attr):
    return {"cpu": "k8"}

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = ["cpu"],
)

def impl(ctx):
    return []

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:test");
    t.assert_contains_event("invalid transition output 'cpu'. If this is intended as a native option, it must begin with //command_line_option:");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1290 StarlarkAttrTransitionProviderTest.testInvalidOptionValue
#[test]
fn test_invalid_option_value() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"def transition_func(settings, attr):
    return {"//command_line_option:cpu": 1}

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = ["//command_line_option:cpu"],
)

def impl(ctx):
    return []

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:test");
    t.assert_contains_event("Invalid value type for option 'cpu'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1336 StarlarkAttrTransitionProviderTest.testDuplicateOutputs
#[test]
fn test_duplicate_outputs() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"def transition_func(settings, attr):
    return {"//command_line_option:cpu": 1}

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = [
        "//command_line_option:cpu",
        "//command_line_option:foo",
        "//command_line_option:cpu",
    ],
)

def impl(ctx):
    return []

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:test");
    t.assert_contains_event("duplicate transition output '//command_line_option:cpu'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1386 StarlarkAttrTransitionProviderTest.testInvalidNativeOptionOutput_analysisTest
#[test]
fn test_invalid_native_option_output_analysis_test() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"my_transition = analysis_test_transition(
    settings = {"//command_line_option:foobarbaz": "k8"},
)

def impl(ctx):
    return []

my_rule_test = rule(
    implementation = impl,
    analysis_test = True,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:my_rule.bzl", "my_rule_test")

my_rule_test(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:test");
    t.assert_contains_event(
        "transition outputs [//command_line_option:foobarbaz] do not correspond to valid settings",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1430 StarlarkAttrTransitionProviderTest.testInvalidOutputKey_analysisTest
#[test]
fn test_invalid_output_key_analysis_test() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"my_transition = analysis_test_transition(
    settings = {"cpu": "k8"},
)

def impl(ctx):
    return []

my_rule_test = rule(
    implementation = impl,
    analysis_test = True,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:my_rule.bzl", "my_rule_test")

my_rule_test(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:test");
    t.assert_contains_event("invalid transition output 'cpu'. If this is intended as a native option, it must begin with //command_line_option:");
}

/// Blaze's own test (no Java counterpart): an `analysis_test_transition` that sets a native
/// option to a `range`. AnalysisTestTransition.changedSettings
/// (StarlarkDefinedConfigTransition.java:312) hands the dict's Starlark values to the same
/// FunctionTransitionUtil code as a function transition. `--bytecode_optimizers` keeps the map
/// as it is (FunctionTransitionUtil.java:678-681 and :724-725), and the checksum hashes the
/// map's `toString` (BuildOptions.java:189, OptionsBase.java:111). RangeList does not override
/// `toString` (RangeList.java:54), so it prints the way a Java collection does, `[0, 1, 2]`.
/// The options the transition makes must therefore be the ones made from the String
/// `"[0, 1, 2]"` and differ from the ones made from the String `"range(3)"`. For a function
/// transition the oracle shows this (blaze_build_config tests/oracle_configurations_test.rs
/// bytecode_optimizers_transition_checksums: `range` and `strl` give the same checksum, `strr`
/// another). The test compares the options' checksums and builds no configuration from them:
/// JavaConfiguration's constructor casts each map value to a Label (JavaConfiguration.java:105),
/// so creating that configuration crashes, in the oracle too (exit 37 in that probe).
#[test]
fn analysis_test_transition_range_setting_prints_as_java_collection() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "t/rules.bzl",
        &[r#"def _impl(ctx):
    return []

def _make(value):
    return rule(
        implementation = _impl,
        analysis_test = True,
        attrs = {
            "dep": attr.label(cfg = analysis_test_transition(
                settings = {"//command_line_option:bytecode_optimizers": {"Opt": value}},
            )),
        },
    )

range_test = _make(range(3))
strl_test = _make("[0, 1, 2]")
strr_test = _make("range(3)")
"#],
    );
    t.scratch.file(
        "t/BUILD",
        &[
            r#"load("//t:rules.bzl", "range_test", "strl_test", "strr_test")

range_test(name = "range_test", dep = ":d")

strl_test(name = "strl_test", dep = ":d")

strr_test(name = "strr_test", dep = ":d")

filegroup(name = "d")
"#,
        ],
    );
    let from = t.get_target_configuration();
    let semantics = Arc::new(blaze_starlark::StarlarkSemantics::default());
    // The checksum of the options the `dep` attribute's transition makes from the target
    // configuration's.
    let mut transitioned_checksum = |name: &str| {
        let target = t
            .get_target(&format!("//t:{name}"))
            .unwrap_or_else(|e| panic!("//t:{name}: {e:?}"));
        let blaze_packages::target::Target::Rule(rule) = &target else {
            panic!("//t:{name} is not a rule");
        };
        let attributes =
            blaze_analysis::config::configured_attribute_mapper::ConfiguredAttributeMapper::of(
                rule.clone(),
                Arc::new(IndexMap::new()),
                &from,
            );
        let transition = blaze_analysis::config::transitions::create_attribute_transition(
            rule.get_attribute_definition("dep")
                .expect("NullPointerException: no attribute dep")
                .get_transition_factory(),
            &blaze_analysis::config::transitions::AttributeTransitionData {
                attributes: Some(&attributes),
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("TransitionCreationException: {}", e.0));
        let handler = t.event_handler();
        let outputs = transition
            .apply_arc(from.get_options(), &*handler, &semantics)
            .unwrap_or_else(|_| panic!("//t:{name}: interrupted"));
        t.assert_no_events();
        assert_eq!(outputs.len(), 1, "//t:{name}");
        outputs.values().next().unwrap().checksum().to_owned()
    };
    let range = transitioned_checksum("range_test");
    let strl = transitioned_checksum("strl_test");
    let strr = transitioned_checksum("strr_test");
    assert_eq!(range, strl);
    assert_ne!(range, strr);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1473 StarlarkAttrTransitionProviderTest.writeBuildSettingsBzl
fn write_build_settings_bzl(t: &mut BuildViewTestCase) {
    t.scratch.file(
        "test/starlark/build_settings.bzl",
        &[r#"BuildSettingInfo = provider(fields = ["value"])

def _impl(ctx):
    return [BuildSettingInfo(value = ctx.build_setting_value)]

int_flag = rule(implementation = _impl, build_setting = config.int(flag = True))
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1486 StarlarkAttrTransitionProviderTest.writeRulesWithAttrTransitionBzl
fn write_rules_with_attr_transition_bzl(t: &mut BuildViewTestCase) {
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")
load("//test/starlark:build_settings.bzl", "BuildSettingInfo")

def _transition_impl(settings, attr):
    return {"//test/starlark:the-answer": 42}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test/starlark:the-answer"],
)

def _rule_impl(ctx):
    return MyInfo(dep = ctx.attr.dep)

my_rule = rule(
    implementation = _rule_impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)

def _dep_rule_impl(ctx):
    return [BuildSettingInfo(value = ctx.attr.fact[BuildSettingInfo].value)]

dep_rule_impl = rule(
    implementation = _dep_rule_impl,
    attrs = {
        "fact": attr.label(default = "//test/starlark:the-answer"),
    },
)
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1541 StarlarkAttrTransitionProviderTest.testTransitionOnBuildSetting_fromDefault
#[test]
fn test_transition_on_build_setting_from_default() {
    let mut t = set_up();
    write_build_settings_bzl(&mut t);
    write_rules_with_attr_transition_bzl(&mut t);
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:build_settings.bzl", "int_flag")
load("//test/starlark:rules.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":dep",
)

my_rule(name = "dep")

int_flag(
    name = "the-answer",
    build_setting_default = 0,
)
"#],
    );
    let dep = get_only_element(get_my_info_target_list(
        &configured_target(&mut t, "//test/starlark:test"),
        "dep",
    ));
    assert_eq!(
        get_starlark_option(&mut t, &dep, "//test/starlark:the-answer"),
        Some(StarlarkOptionValue::Int(42))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1577 StarlarkAttrTransitionProviderTest.testTransitionOnBuildSetting_fromCommandLine
#[test]
fn test_transition_on_build_setting_from_command_line() {
    let mut t = set_up();
    write_build_settings_bzl(&mut t);
    write_rules_with_attr_transition_bzl(&mut t);
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:build_settings.bzl", "int_flag")
load("//test/starlark:rules.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":dep",
)

my_rule(name = "dep")

int_flag(
    name = "the-answer",
    build_setting_default = 0,
)
"#],
    );
    t.use_configuration(&["--//test/starlark:the-answer=7"]);
    let test = configured_target(&mut t, "//test/starlark:test");
    assert_eq!(
        get_starlark_option(&mut t, &test, "//test/starlark:the-answer"),
        Some(StarlarkOptionValue::Int(7))
    );
    let dep = get_only_element(get_my_info_target_list(&test, "dep"));
    assert_eq!(
        get_starlark_option(&mut t, &dep, "//test/starlark:the-answer"),
        Some(StarlarkOptionValue::Int(42))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1621 StarlarkAttrTransitionProviderTest.testTransitionBackToStarlarkDefaultOK
#[test]
fn test_transition_back_to_starlark_default_ok() {
    let mut t = set_up();
    write_build_settings_bzl(&mut t);
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def _transition_impl(settings, attr):
    return {
        "//test/starlark:the-answer": attr.answer_for_dep,
        "//test/starlark:did-transition": 1,
    }

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test/starlark:the-answer", "//test/starlark:did-transition"],
)

def _rule_impl(ctx):
    return MyInfo(dep = ctx.attr.dep)

my_rule = rule(
    implementation = _rule_impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
        "answer_for_dep": attr.int(),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:build_settings.bzl", "int_flag")
load("//test/starlark:rules.bzl", "my_rule")

my_rule(
    name = "test",
    answer_for_dep = 0,
    dep = ":dep1",
)

my_rule(
    name = "dep1",
    answer_for_dep = 42,
    dep = ":dep2",
)

my_rule(
    name = "dep2",
    answer_for_dep = 0,
    dep = ":dep3",
)

my_rule(name = "dep3")

int_flag(
    name = "the-answer",
    build_setting_default = 0,
)

int_flag(
    name = "did-transition",
    build_setting_default = 0,
)
"#],
    );
    t.use_configuration(&["--cpu=FOO"]);
    let test = configured_target(&mut t, "//test/starlark:test");
    // '//test/starlark:did-transition ensures ST-hash is 'turned on' since :test has no ST-hash
    // and thus will trivially have a unique getMnemonic
    let dep1 = get_only_element(get_my_info_target_list(&test, "dep"));
    let dep2 = get_only_element(get_my_info_target_list(&dep1, "dep"));
    let dep3 = get_only_element(get_my_info_target_list(&dep2, "dep"));
    // These must be true
    assert_ne!(get_mnemonic(&mut t, &dep1), get_mnemonic(&mut t, &dep2));
    assert_ne!(get_mnemonic(&mut t, &dep2), get_mnemonic(&mut t, &dep3));
    assert_eq!(get_mnemonic(&mut t, &dep1), get_mnemonic(&mut t, &dep3));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1718 StarlarkAttrTransitionProviderTest.testTransitionOnBuildSetting_onlyTransitionsAffectsDirectory
#[test]
fn test_transition_on_build_setting_only_transitions_affects_directory() {
    let mut t = set_up();
    write_build_settings_bzl(&mut t);
    write_rules_with_attr_transition_bzl(&mut t);
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:build_settings.bzl", "int_flag")
load("//test/starlark:rules.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":dep",
)

my_rule(name = "dep")

int_flag(
    name = "the-answer",
    build_setting_default = 0,
)

int_flag(
    name = "cmd-line-option",
    build_setting_default = 0,
)
"#],
    );
    t.use_configuration(&[
        "--//test/starlark:cmd-line-option=100",
        "--compilation_mode=opt",
    ]);
    let test = configured_target(&mut t, "//test/starlark:test");
    let dep = get_only_element(get_my_info_target_list(&test, "dep"));
    // Assert starlark option set via transition.
    assert_eq!(
        get_starlark_option(&mut t, &dep, "//test/starlark:the-answer"),
        Some(StarlarkOptionValue::Int(42))
    );
    // Assert starlark option set via command line.
    assert_eq!(
        get_starlark_option(&mut t, &dep, "//test/starlark:cmd-line-option"),
        Some(StarlarkOptionValue::Int(100))
    );
    // Assert native option set via command line.
    assert_eq!(get_compilation_mode(&mut t, &dep), "opt");
    // Assert that transitionDirectoryNameFragment is only affected by options
    // set via transitions. Not by native or starlark options set via command line,
    // never touched by any transition.
    assert_ends_with(
        &get_mnemonic(&mut t, &dep),
        &transition_directory_name_fragment(&["//test/starlark:the-answer=42".to_owned()]),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1774 StarlarkAttrTransitionProviderTest.testTransitionOnCompilationMode_hasNoHash
#[test]
fn test_transition_on_compilation_mode_has_no_hash() {
    let mut t = set_up();
    write_build_settings_bzl(&mut t);
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def _transition_impl(settings, attr):
    return {
        "//command_line_option:compilation_mode": attr.cmode_for_dep,
    }

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//command_line_option:compilation_mode"],
)

def _rule_impl(ctx):
    return MyInfo(dep = ctx.attr.dep)

my_rule = rule(
    implementation = _rule_impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
        "cmode_for_dep": attr.string(),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:build_settings.bzl", "int_flag")
load("//test/starlark:rules.bzl", "my_rule")

my_rule(
    name = "test",
    cmode_for_dep = "opt",
    dep = ":dep1",
)

my_rule(
    name = "dep1",
    cmode_for_dep = "fastbuild",
    dep = ":dep2",
)

my_rule(name = "dep2")
"#],
    );
    t.use_configuration(&["--compilation_mode=fastbuild"]);
    let test = configured_target(&mut t, "//test/starlark:test");
    let dep1 = get_only_element(get_my_info_target_list(&test, "dep"));
    let dep2 = get_only_element(get_my_info_target_list(&dep1, "dep"));
    // Assert transitionDirectoryNameFragment is empty for all configurations
    assert_does_not_contain(&get_mnemonic(&mut t, &test), &"-ST-");
    assert_does_not_contain(&get_mnemonic(&mut t, &dep1), &"-ST-");
    assert_does_not_contain(&get_mnemonic(&mut t, &dep2), &"-ST-");
    // test and dep1 should have different configurations b/c compilation_mode changed
    assert_ne!(
        get_configuration(&mut t, &test),
        get_configuration(&mut t, &dep1)
    );
    // test and dep2 should have identical configurations
    assert_eq!(
        get_configuration(&mut t, &test),
        get_configuration(&mut t, &dep2)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1849 StarlarkAttrTransitionProviderTest.writeFilesWithMultipleNativeOptionTransitions
fn write_files_with_multiple_native_option_transitions(t: &mut BuildViewTestCase) {
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _foo_impl(settings, attr):
    return {"//command_line_option:foo": "foosball"}

foo_transition = transition(
    implementation = _foo_impl,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)

def _bar_impl(settings, attr):
    return {"//command_line_option:bar": "barsball"}

bar_transition = transition(
    implementation = _bar_impl,
    inputs = [],
    outputs = ["//command_line_option:bar"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")
load("//test:transitions.bzl", "bar_transition", "foo_transition")

def _impl(ctx):
    return MyInfo(dep = ctx.attr.dep)

my_rule = rule(
    implementation = _impl,
    cfg = foo_transition,
    attrs = {
        "dep": attr.label(cfg = bar_transition),
    },
)

def _basic_impl(ctx):
    return []

simple = rule(_basic_impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule", "simple")

my_rule(
    name = "test",
    dep = ":dep",
)

simple(name = "dep")
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1908 StarlarkAttrTransitionProviderTest.testOutputDirHash_multipleNativeOptionTransitions_diffNaming
#[test]
fn test_output_dir_hash_multiple_native_option_transitions_diff_naming() {
    let mut t = set_up();
    write_files_with_multiple_native_option_transitions(&mut t);
    t.use_configuration(&["--experimental_output_directory_naming_scheme=diff_against_baseline"]);
    let test = configured_target(&mut t, "//test");
    let dep = get_only_element(get_my_info_target_list(&test, "dep"));
    assert_ends_with(
        &get_mnemonic(&mut t, &test),
        &transition_directory_name_fragment(&["//command_line_option:foo=foosball".to_owned()]),
    );
    assert_ends_with(
        &get_mnemonic(&mut t, &dep),
        &transition_directory_name_fragment(&[
            "//command_line_option:bar=barsball".to_owned(),
            "//command_line_option:foo=foosball".to_owned(),
        ]),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1932 StarlarkAttrTransitionProviderTest.testOutputDirHash_onlyExec_diffDynamic
#[test]
fn test_output_dir_hash_only_exec_diff_dynamic() {
    let mut t = set_up();
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def _impl(ctx):
    return MyInfo(dep = ctx.attr.dep)

my_rule = rule(
    implementation = _impl,
    attrs = {
        "dep": attr.label(cfg = "exec"),
    },
)

def _basic_impl(ctx):
    return []

simple = rule(_basic_impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule", "simple")

my_rule(
    name = "test",
    dep = ":dep",
)

simple(name = "dep")
"#],
    );
    t.use_configuration(&[
        "--experimental_output_directory_naming_scheme=diff_against_dynamic_baseline",
    ]);
    let test = configured_target(&mut t, "//test");
    let dep = get_my_info_target(&test, "dep");
    assert_does_not_contain(&get_mnemonic(&mut t, &test), &"-ST-");
    // Until platforms is EXPLICIT_IN_OUTPUT_PATH, it will change here as well.
    // But, nothing else should be different.
    assert_ends_with(&get_mnemonic(&mut t, &dep), &"-exec");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:1979 StarlarkAttrTransitionProviderTest.testOutputDirHash_starlarkRevertedByExec_diffDynamic
#[test]
fn test_output_dir_hash_starlark_reverted_by_exec_diff_dynamic() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _some_impl(settings, attr):
    return {"//command_line_option:copt": ["set_by_test_target"]}

some_transition = transition(
    implementation = _some_impl,
    inputs = [],
    outputs = ["//command_line_option:copt"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")
load("//test:transitions.bzl", "some_transition")

def _impl(ctx):
    return MyInfo(dep = ctx.attr.dep)

my_rule = rule(
    implementation = _impl,
    cfg = some_transition,
    attrs = {
        "dep": attr.label(cfg = "exec"),
    },
)

def _basic_impl(ctx):
    return []

simple = rule(_basic_impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule", "simple")

my_rule(
    name = "test",
    dep = ":dep",
)

simple(name = "dep")
"#],
    );
    t.use_configuration(&[
        "--experimental_output_directory_naming_scheme=diff_against_dynamic_baseline",
        "--copt=toplevel_copt",
    ]);
    let test = configured_target(&mut t, "//test");
    let dep = get_my_info_target(&test, "dep");
    assert_ends_with(
        &get_mnemonic(&mut t, &test),
        &transition_directory_name_fragment(&[
            "//command_line_option:copt=[set_by_test_target]".to_owned()
        ]),
    );
    // Sanity check: the exec-configured value is indeed unique vs. both the target-transitioned
    // value and the top-level config.
    assert_ne!(key_copt_list(&test), key_copt_list(&dep));
    let target_configuration = t.get_target_configuration();
    assert_ne!(
        target_configuration
            .get_options()
            .get::<CppOptions>()
            .expect("NullPointerException: no CppOptions")
            .copt_list,
        key_copt_list(&dep)
    );
    assert_ends_with(&get_mnemonic(&mut t, &dep), &"-exec");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:2050 StarlarkAttrTransitionProviderTest.testOutputDirHash_noop_changeToSameState
#[test]
fn test_output_dir_hash_noop_change_to_same_state() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _bar_impl(settings, attr):
    return {"//test:bar": "barsball"}

bar_transition = transition(
    implementation = _bar_impl,
    inputs = [],
    outputs = ["//test:bar"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")
load("//test:transitions.bzl", "bar_transition")

def _impl(ctx):
    return MyInfo(dep = ctx.attr.dep)

my_rule = rule(
    implementation = _impl,
    cfg = bar_transition,
    attrs = {
        "dep": attr.label(cfg = bar_transition),
    },
)

def _basic_impl(ctx):
    return []

string_flag = rule(
    implementation = _basic_impl,
    build_setting = config.string(flag = True),
)
simple = rule(_basic_impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            r#"load("//test:rules.bzl", "my_rule", "simple", "string_flag")

my_rule(
    name = "test",
    dep = ":dep",
)

simple(name = "dep")

string_flag(
    name = "bar",
    build_setting_default = "",
)
"#,
        ],
    );
    let test = configured_target(&mut t, "//test");
    let dep = get_only_element(get_my_info_target_list(&test, "dep"));
    assert_eq!(get_mnemonic(&mut t, &test), get_mnemonic(&mut t, &dep));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:2118 StarlarkAttrTransitionProviderTest.testOutputDirHash_noop_emptyReturns
#[test]
fn test_output_dir_hash_noop_empty_returns() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _bar_impl(settings, attr):
    return {}

bar_transition = transition(
    implementation = _bar_impl,
    inputs = [],
    outputs = [],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")
load("//test:transitions.bzl", "bar_transition")

def _impl(ctx):
    return MyInfo(dep = ctx.attr.dep)

my_rule = rule(
    implementation = _impl,
    cfg = bar_transition,
    attrs = {
        "dep": attr.label(cfg = bar_transition),
    },
)

def _basic_impl(ctx):
    return []

simple = rule(_basic_impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule", "simple")

my_rule(
    name = "test",
    dep = ":dep",
)

simple(name = "dep")
"#],
    );
    let test = configured_target(&mut t, "//test");
    let dep = get_only_element(get_my_info_target_list(&test, "dep"));
    assert_eq!(get_mnemonic(&mut t, &test), get_mnemonic(&mut t, &dep));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:2189 StarlarkAttrTransitionProviderTest.testOutputDirHash_multipleStarlarkOptionTransitions_backToDefaultCommandLine
#[test]
fn test_output_dir_hash_multiple_starlark_option_transitions_back_to_default_command_line() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _foo_two_impl(settings, attr):
    return {"//test:foo": "foosballerina"}

foo_two_transition = transition(
    implementation = _foo_two_impl,
    inputs = [],
    outputs = ["//test:foo"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")
load("//test:transitions.bzl", "foo_two_transition")

def _impl(ctx):
    return MyInfo(dep = ctx.attr.dep)

my_rule = rule(
    implementation = _impl,
    attrs = {
        "dep": attr.label(cfg = foo_two_transition),
    },
)

def _basic_impl(ctx):
    return []

string_flag = rule(
    implementation = _basic_impl,
    build_setting = config.string(flag = True),
)
simple = rule(_basic_impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            r#"load("//test:rules.bzl", "my_rule", "simple", "string_flag")

my_rule(
    name = "test",
    dep = ":dep",
)

simple(name = "dep")

string_flag(
    name = "foo",
    build_setting_default = "foosballerina",
)
"#,
        ],
    );
    t.use_configuration(&["--//test:foo=foosball"]);
    let dep = get_only_element(get_my_info_target_list(
        &configured_target(&mut t, "//test"),
        "dep",
    ));
    assert_contains(&get_mnemonic(&mut t, &dep), &"-ST-");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:2260 StarlarkAttrTransitionProviderTest.testOutputDirHash_starlarkOption_differentBoolRepresentationsNotEquals
#[test]
fn test_output_dir_hash_starlark_option_different_bool_representations_not_equals() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _foo_impl(settings, attr):
    return {"//test:foo": 1}

foo_transition = transition(
    implementation = _foo_impl,
    inputs = [],
    outputs = ["//test:foo"],
)

def _foo_two_impl(settings, attr):
    return {"//test:foo": True}

foo_two_transition = transition(
    implementation = _foo_two_impl,
    inputs = [],
    outputs = ["//test:foo"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")
load("//test:transitions.bzl", "foo_transition", "foo_two_transition")

def _impl(ctx):
    return MyInfo(dep = ctx.attr.dep)

my_rule = rule(
    implementation = _impl,
    cfg = foo_transition,
    attrs = {
        "dep": attr.label(cfg = foo_two_transition),
    },
)

def _basic_impl(ctx):
    return []

bool_flag = rule(
    implementation = _basic_impl,
    build_setting = config.bool(flag = True),
)
simple = rule(_basic_impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            r#"load("//test:rules.bzl", "bool_flag", "my_rule", "simple")

my_rule(
    name = "test",
    dep = ":dep",
)

simple(name = "dep")

bool_flag(
    name = "foo",
    build_setting_default = False,
)
"#,
        ],
    );
    let test = configured_target(&mut t, "//test");
    let dep = get_only_element(get_my_info_target_list(&test, "dep"));
    assert_ends_with(
        &get_mnemonic(&mut t, &test),
        &transition_directory_name_fragment(&["//test:foo=1".to_owned()]),
    );
    assert_ends_with(
        &get_mnemonic(&mut t, &dep),
        &transition_directory_name_fragment(&["//test:foo=true".to_owned()]),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:2345 StarlarkAttrTransitionProviderTest.testOutputDirHash_nativeOption_differentBoolRepresentationsEquals
#[test]
fn test_output_dir_hash_native_option_different_bool_representations_equals() {
    let mut t = set_up();
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _bool_impl(settings, attr):
    return {"//command_line_option:bool": "1"}

bool_transition = transition(
    implementation = _bool_impl,
    inputs = [],
    outputs = ["//command_line_option:bool"],
)

def _bool_two_impl(settings, attr):
    return {"//command_line_option:bool": "true"}

bool_two_transition = transition(
    implementation = _bool_two_impl,
    inputs = [],
    outputs = ["//command_line_option:bool"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")
load("//test:transitions.bzl", "bool_transition", "bool_two_transition")

def _impl(ctx):
    return MyInfo(dep = ctx.attr.dep)

my_rule = rule(
    implementation = _impl,
    cfg = bool_transition,
    attrs = {
        "dep": attr.label(cfg = bool_two_transition),
    },
)

def _basic_impl(ctx):
    return []

simple = rule(_basic_impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:rules.bzl", "my_rule", "simple")

my_rule(
    name = "test",
    dep = ":dep",
)

simple(name = "dep")
"#],
    );
    let test = configured_target(&mut t, "//test");
    let dep = get_only_element(get_my_info_target_list(&test, "dep"));
    assert_eq!(get_mnemonic(&mut t, &test), get_mnemonic(&mut t, &dep));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:2412 StarlarkAttrTransitionProviderTest.writeFilesWithMultipleStarlarkTransitions
fn write_files_with_multiple_starlark_transitions(t: &mut BuildViewTestCase) {
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _foo_impl(settings, attr):
    return {"//test:foo": "foosball"}

foo_transition = transition(
    implementation = _foo_impl,
    inputs = [],
    outputs = ["//test:foo"],
)

def _bar_impl(settings, attr):
    return {"//test:bar": "barsball"}

bar_transition = transition(
    implementation = _bar_impl,
    inputs = [],
    outputs = ["//test:bar"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")
load("//test:transitions.bzl", "bar_transition", "foo_transition")

def _impl(ctx):
    return MyInfo(dep = ctx.attr.dep)

my_rule = rule(
    implementation = _impl,
    cfg = foo_transition,
    attrs = {
        "dep": attr.label(cfg = bar_transition),
    },
)

def _basic_impl(ctx):
    return []

string_flag = rule(
    implementation = _basic_impl,
    build_setting = config.string(flag = True),
)
simple = rule(_basic_impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            r#"load("//test:rules.bzl", "my_rule", "simple", "string_flag")

my_rule(
    name = "test",
    dep = ":dep",
)

simple(name = "dep")

string_flag(
    name = "foo",
    build_setting_default = "",
)

string_flag(
    name = "bar",
    build_setting_default = "",
)
"#,
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:2485 StarlarkAttrTransitionProviderTest.testOutputDirHash_multipleStarlarkTransitions_diffNaming
#[test]
fn test_output_dir_hash_multiple_starlark_transitions_diff_naming() {
    let mut t = set_up();
    write_files_with_multiple_starlark_transitions(&mut t);
    t.use_configuration(&["--experimental_output_directory_naming_scheme=diff_against_baseline"]);
    let test = configured_target(&mut t, "//test");
    let dep = get_only_element(get_my_info_target_list(&test, "dep"));
    assert_ends_with(
        &get_mnemonic(&mut t, &test),
        &transition_directory_name_fragment(&["//test:foo=foosball".to_owned()]),
    );
    assert_ends_with(
        &get_mnemonic(&mut t, &dep),
        &transition_directory_name_fragment(&[
            "//test:bar=barsball".to_owned(),
            "//test:foo=foosball".to_owned(),
        ]),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:2506 StarlarkAttrTransitionProviderTest.writeFilesWithMultipleMixedTransitions
fn write_files_with_multiple_mixed_transitions(t: &mut BuildViewTestCase) {
    t.scratch.file(
        "test/transitions.bzl",
        &[r#"def _foo_impl(settings, attr):
    return {"//command_line_option:foo": "foosball"}

foo_transition = transition(
    implementation = _foo_impl,
    inputs = [],
    outputs = ["//command_line_option:foo"],
)

def _bar_impl(settings, attr):
    return {"//command_line_option:bar": "barsball"}

bar_transition = transition(
    implementation = _bar_impl,
    inputs = [],
    outputs = ["//command_line_option:bar"],
)

def _zee_impl(settings, attr):
    return {"//test:zee": "zeesball"}

zee_transition = transition(
    implementation = _zee_impl,
    inputs = [],
    outputs = ["//test:zee"],
)

def _xan_impl(settings, attr):
    return {"//test:xan": "xansball"}

xan_transition = transition(
    implementation = _xan_impl,
    inputs = [],
    outputs = ["//test:xan"],
)
"#],
    );
    t.scratch.file(
        "test/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")
load(
    "//test:transitions.bzl",
    "bar_transition",
    "foo_transition",
    "xan_transition",
    "zee_transition",
)

def _impl_a(ctx):
    return MyInfo(dep = ctx.attr.dep)

my_rule_a = rule(
    implementation = _impl_a,
    cfg = foo_transition,  # transition #1
    attrs = {
        # transition #2
        "dep": attr.label(cfg = zee_transition),
    },
)

def _impl_b(ctx):
    return MyInfo(dep = ctx.attr.dep)

my_rule_b = rule(
    implementation = _impl_b,
    cfg = bar_transition,  # transition #3
    attrs = {
        # transition #4
        "dep": attr.label(cfg = xan_transition),
    },
)

def _basic_impl(ctx):
    return []

string_flag = rule(
    implementation = _basic_impl,
    build_setting = config.string(flag = True),
)
simple = rule(_basic_impl)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            r#"load("//test:rules.bzl", "my_rule_a", "my_rule_b", "simple", "string_flag")

my_rule_a(
    name = "top",
    dep = ":middle",
)

my_rule_b(
    name = "middle",
    dep = "bottom",
)

simple(name = "bottom")

string_flag(
    name = "zee",
    build_setting_default = "",
)

string_flag(
    name = "xan",
    build_setting_default = "",
)
"#,
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:2621 StarlarkAttrTransitionProviderTest.testOutputDirHash_multipleMixedTransitions_diffNaming
#[test]
fn test_output_dir_hash_multiple_mixed_transitions_diff_naming() {
    let mut t = set_up();
    write_files_with_multiple_mixed_transitions(&mut t);
    // test:top (foo_transition)
    t.use_configuration(&["--experimental_output_directory_naming_scheme=diff_against_baseline"]);
    let top = configured_target(&mut t, "//test:top");
    assert!(get_starlark_options(&mut t, &top).is_empty());
    assert_ends_with(
        &get_mnemonic(&mut t, &top),
        &transition_directory_name_fragment(&["//command_line_option:foo=foosball".to_owned()]),
    );
    // test:middle (foo_transition, zee_transition, bar_transition)
    let middle = get_only_element(get_my_info_target_list(&top, "dep"));
    assert_contains_exactly(
        get_starlark_options(&mut t, &middle).into_iter().collect(),
        vec![(
            Label::parse_canonical_unchecked("//test:zee"),
            StarlarkOptionValue::Str("zeesball".to_owned()),
        )],
    );
    assert_ends_with(
        &get_mnemonic(&mut t, &middle),
        &transition_directory_name_fragment(&[
            "//command_line_option:bar=barsball".to_owned(),
            "//command_line_option:foo=foosball".to_owned(),
            "//test:zee=zeesball".to_owned(),
        ]),
    );
    // test:bottom (foo_transition, zee_transition, bar_transition, xan_transition)
    let bottom = get_only_element(get_my_info_target_list(&middle, "dep"));
    assert_contains_exactly(
        get_starlark_options(&mut t, &bottom).into_iter().collect(),
        vec![
            (
                Label::parse_canonical_unchecked("//test:zee"),
                StarlarkOptionValue::Str("zeesball".to_owned()),
            ),
            (
                Label::parse_canonical_unchecked("//test:xan"),
                StarlarkOptionValue::Str("xansball".to_owned()),
            ),
        ],
    );
    assert_ends_with(
        &get_mnemonic(&mut t, &bottom),
        &transition_directory_name_fragment(&[
            "//command_line_option:bar=barsball".to_owned(),
            "//command_line_option:foo=foosball".to_owned(),
            "//test:xan=xansball".to_owned(),
            "//test:zee=zeesball".to_owned(),
        ]),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:2670 StarlarkAttrTransitionProviderTest.testTransitionOnBuildSetting_badValue
#[test]
fn test_transition_on_build_setting_bad_value() {
    let mut t = set_up();
    write_build_settings_bzl(&mut t);
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")
load("//test/starlark:build_settings.bzl", "BuildSettingInfo")

def _transition_impl(settings, attr):
    return {"//test/starlark:the-answer": "What do you get if you multiply six by nine?"}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test/starlark:the-answer"],
)

def _rule_impl(ctx):
    return MyInfo(dep = ctx.attr.dep)

my_rule = rule(
    implementation = _rule_impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)

def _dep_rule_impl(ctx):
    return [BuildSettingInfo(value = ctx.attr.fact[BuildSettingInfo].value)]

dep_rule_impl = rule(
    implementation = _dep_rule_impl,
    attrs = {
        "fact": attr.label(default = "//test/starlark:the-answer"),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:build_settings.bzl", "int_flag")
load("//test/starlark:rules.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":dep",
)

my_rule(name = "dep")

int_flag(
    name = "the-answer",
    build_setting_default = 0,
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:test");
    t.assert_contains_event(r#"expected value of type 'int' for //test/starlark:the-answer, but got "What do you get if you multiply six by nine?" (string)"#);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:2735 StarlarkAttrTransitionProviderTest.testTransitionOnBuildSetting_noSuchTarget
#[test]
fn test_transition_on_build_setting_no_such_target() {
    let mut t = set_up();
    write_rules_with_attr_transition_bzl(&mut t);
    // Still need to write this file in order not to rewrite rules.bzl file (has loads from this
    // file)
    write_build_settings_bzl(&mut t);
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:rules.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":dep",
)

my_rule(name = "dep")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:test");
    t.assert_contains_event(
        "no such target '//test/starlark:the-answer': target 'the-answer' not declared in package",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:2761 StarlarkAttrTransitionProviderTest.testTransitionOnBuildSetting_notABuildSetting
#[test]
fn test_transition_on_build_setting_not_abuild_setting() {
    let mut t = set_up();
    write_rules_with_attr_transition_bzl(&mut t);
    t.scratch.file(
        "test/starlark/build_settings.bzl",
        &[r#"BuildSettingInfo = provider(fields = ["value"])

def _impl(ctx):
    return [BuildSettingInfo(value = ctx.build_setting_value)]

int_flag = rule(implementation = _impl)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("//test/starlark:build_settings.bzl", "int_flag")
load("//test/starlark:rules.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":dep",
)

my_rule(name = "dep")

int_flag(name = "the-answer")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test/starlark:test");
    t.assert_contains_event(
        "attempting to transition on '//test/starlark:the-answer' which is not a build setting",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:2803 StarlarkAttrTransitionProviderTest.testBuildSettingTransitionsWorkWithExecTransitions
#[test]
fn test_build_setting_transitions_work_with_exec_transitions() {
    let mut t = set_up();
    // This setup creates an int_flag_reading_rule whose output is the value of an int_flag (which
    // guarantees actions in configurations with different Starlark flag values are different). It
    // then makes this a genrule exec tool (so it applies after an exec transition). And finally
    // creates a build_setting_changing_rule that changes the int_flag's value and depends on the
    // genrule. So building the genrule at both the top-level and under the
    // build_setting_changing_rule triggers the test scenario.
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"BuildSettingInfo = provider(fields = ["value"])

def _impl(ctx):
    return [BuildSettingInfo(value = ctx.build_setting_value)]

int_flag = rule(implementation = _impl, build_setting = config.int())

def _transition_impl(settings, attr):
    return {"//test/starlark:the-answer": 42}

my_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = ["//test/starlark:the-answer"],
)

def _int_impl(ctx):
    value = ctx.attr._int_dep[BuildSettingInfo].value
    ctx.actions.write(ctx.outputs.out, str(value))

int_flag_reading_rule = rule(
    implementation = _int_impl,
    attrs = {
        "_int_dep": attr.label(default = "//test/starlark:the-answer"),
        "out": attr.output(),
    },
)

def _rule_impl(ctx):
    pass

build_setting_changing_rule = rule(
    implementation = _rule_impl,
    attrs = {
        "dep": attr.label(cfg = my_transition, allow_single_file = True),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load(
    "//test/starlark:rules.bzl",
    "build_setting_changing_rule",
    "int_flag",
    "int_flag_reading_rule",
)

int_flag(
    name = "the-answer",
    build_setting_default = 0,
)

genrule(
    name = "with_exec_tool",
    srcs = [],
    outs = ["with_exec_tool.out"],
    cmd = "echo hi > $@",
    tools = [":int_reader"],
)

int_flag_reading_rule(
    name = "int_reader",
    out = "int_reader.out",
)

build_setting_changing_rule(
    name = "transitioner",
    dep = ":with_exec_tool",
)
"#],
    );
    // Note: calling getConfiguredTarget for each target doesn't activate conflict detection.
    t.update_targets(
        &[
            "//test/starlark:transitioner",
            "//test/starlark:with_exec_tool.out",
        ],
        &[],
        /* keep_going= */ false,
        LOADING_PHASE_THREADS,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:2895 StarlarkAttrTransitionProviderTest.starlarkSplitTransitionRequiredFragments
#[test]
fn starlark_split_transition_required_fragments() {
    let mut t = set_up();
    // All Starlark rule transitions are patch transitions, while all Starlark attribute transitions
    // are split transitions.
    t.scratch.file(
        "test/my_rule.bzl",
        &[r#"load("//myinfo:myinfo.bzl", "MyInfo")

def transition_func(settings, attr):
    return [
        # --copt is a C++ option.
        {"//command_line_option:copt": []},
    ]

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = ["//command_line_option:copt"],
)

def impl(ctx):
    return []

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
load("//test:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":dep",
)

cc_library(
    name = "dep",
    srcs = ["dep.c"],
)
"#],
    );
    let ct = t
        .get_configured_target_and_data("//test")
        .expect("NullPointerException: no configured target //test");
    t.assert_no_events();
    let attributes = ct.get_attribute_mapper_for_testing();
    let attr_transition = blaze_analysis::config::transitions::create_attribute_transition(
        blaze_packages::attribute::attribute_map::AttributeMap::get_attribute_definition(
            &attributes,
            "dep",
        )
        .expect("NullPointerException: no attribute dep")
        .get_transition_factory(),
        &blaze_analysis::config::transitions::AttributeTransitionData {
            attributes: Some(&attributes),
            ..Default::default()
        },
    )
    .unwrap_or_else(|e| panic!("TransitionCreationException: {}", e.0));
    let mut required_fragments =
        blaze_analysis::providers::required_config_fragments_provider::RequiredConfigFragmentsProvider::builder();
    // Java `getBuildOptionDetails()` of the configuration.
    let option_details =
        blaze_analysis::config::build_option_details::BuildOptionDetails::for_options(
            ct.get_configuration()
                .expect("NullPointerException: //test has no configuration")
                .get_options(),
        );
    blaze_analysis::required_fragments_util::add_required_fragments(
        &attr_transition,
        &mut required_fragments,
        &option_details,
    );
    // containsExactly(CppOptions.class); Blaze names options classes by simple name.
    assert_eq!(
        required_fragments
            .build()
            .options_classes()
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["CppOptions"]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:2961 StarlarkAttrTransitionProviderTest.testNoOpTransitionLeavesSameConfigNative
fn test_no_op_transition_leaves_same_config_native(t: &mut BuildViewTestCase, direct_read: bool) {
    let output_value = if direct_read {
        "settings['//command_line_option:foo']"
    } else {
        "'frisbee'"
    };
    let inputs = if direct_read {
        "['//command_line_option:foo']"
    } else {
        "[]"
    };

    t.scratch.file(
        "test/defs.bzl",
        &[
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _transition_impl(settings, attr):",
            &format!("  return {{'//command_line_option:foo': {output_value}}}"),
            "my_transition = transition(",
            "  implementation = _transition_impl,",
            &format!("  inputs = {inputs},"),
            "  outputs = ['//command_line_option:foo'],",
            ")",
            "def _impl(ctx):",
            "  return MyInfo(dep = ctx.attr.dep)",
            "my_rule = rule(",
            "  implementation = _impl,",
            "  attrs = {",
            "    'dep': attr.label(cfg = my_transition),",
            "  })",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":dep",
)

my_rule(name = "dep")
"#],
    );

    t.use_configuration(&["--foo=frisbee"]);
    let test = configured_target(t, "//test");

    let dep = get_only_element(get_my_info_target_list(&test, "dep"));
    assert_eq!(get_mnemonic(t, &test), get_mnemonic(t, &dep));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3006 StarlarkAttrTransitionProviderTest.testNoOpTransitionLeavesSameConfig_native_directRead
#[test]
fn test_no_op_transition_leaves_same_config_native_direct_read() {
    let mut t = set_up();
    test_no_op_transition_leaves_same_config_native(&mut t, true);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3011 StarlarkAttrTransitionProviderTest.testNoOpTransitionLeavesSameConfig_native_setToSame
#[test]
fn test_no_op_transition_leaves_same_config_native_set_to_same() {
    let mut t = set_up();
    test_no_op_transition_leaves_same_config_native(&mut t, false);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3022 StarlarkAttrTransitionProviderTest.testNoOpTransitionLeavesSameConfig_starlark
fn test_no_op_transition_leaves_same_config_starlark(
    t: &mut BuildViewTestCase,
    direct_read: bool,
    set_to_default: bool,
) {
    let output_value = if direct_read {
        "settings['//test:flag']"
    } else {
        "'frisbee'"
    };
    let inputs = if direct_read { "['//test:flag']" } else { "[]" };
    let build_settings_default = if set_to_default {
        "frisbee"
    } else {
        "waterpolo"
    };

    t.scratch.file(
        "test/defs.bzl",
        &[
            "load('//myinfo:myinfo.bzl', 'MyInfo')",
            "def _flag_impl(ctx):",
            "  return []",
            "my_flag = rule(",
            "  implementation = _flag_impl,",
            "  build_setting = config.string(flag = True)",
            ")",
            "def _transition_impl(settings, attr):",
            &format!("  return {{'//test:flag': {output_value}}}"),
            "my_transition = transition(",
            "  implementation = _transition_impl,",
            &format!("  inputs = {inputs},"),
            "  outputs = ['//test:flag'],",
            ")",
            "def _impl(ctx):",
            "  return MyInfo(dep = ctx.attr.dep)",
            "my_rule = rule(",
            "  implementation = _impl,",
            "  attrs = {",
            "    'dep': attr.label(cfg = my_transition),",
            "  })",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load('//test:defs.bzl', 'my_rule', 'my_flag')",
            "my_rule(name = 'test', dep = ':dep')",
            "my_rule(name = 'dep')",
            &format!("my_flag(name = 'flag', build_setting_default = '{build_settings_default}')"),
        ],
    );

    // TODO(blaze-configurability-team): There is a bug in BuildViewTestCase that it does not audit
    //   these Starlark options at all (i.e. check they are the right type or that values at default
    //   are unset/set to null rather than explicitly set to the default.
    if build_settings_default != "frisbee" {
        t.use_configuration(&["--//test:flag=frisbee"]);
    }
    let test = configured_target(t, "//test");

    let dep = get_only_element(get_my_info_target_list(&test, "dep"));
    assert_eq!(get_mnemonic(t, &test), get_mnemonic(t, &dep));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3074 StarlarkAttrTransitionProviderTest.testNoOpTransitionLeavesSameConfig_starlark_directRead
#[test]
fn test_no_op_transition_leaves_same_config_starlark_direct_read() {
    let mut t = set_up();
    test_no_op_transition_leaves_same_config_starlark(&mut t, true, false);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3079 StarlarkAttrTransitionProviderTest.testNoOpTransitionLeavesSameConfig_starlark_setToSame
#[test]
fn test_no_op_transition_leaves_same_config_starlark_set_to_same() {
    let mut t = set_up();
    test_no_op_transition_leaves_same_config_starlark(&mut t, false, false);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3084 StarlarkAttrTransitionProviderTest.testNoOpTransitionLeavesSameConfig_starlark_setToDefault
#[test]
fn test_no_op_transition_leaves_same_config_starlark_set_to_default() {
    let mut t = set_up();
    test_no_op_transition_leaves_same_config_starlark(&mut t, false, true);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3089 StarlarkAttrTransitionProviderTest.testOptionConversionDynamicMode
#[test]
fn test_option_conversion_dynamic_mode() {
    // The test case still runs @Before (setupMyInfo).
    let _t = set_up();
    // TODO(waltl): check that dynamic_mode is parsed properly.
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3094 StarlarkAttrTransitionProviderTest.testOptionConversionCrosstoolTop
#[test]
fn test_option_conversion_crosstool_top() {
    // The test case still runs @Before (setupMyInfo).
    let _t = set_up();
    // TODO(waltl): check that crosstool_top is parsed properly.
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3103 StarlarkAttrTransitionProviderTest.testImplicitPlatformsChange
#[test]
fn test_implicit_platforms_change() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_for_cpu(&t.mock_tools_config, &["armeabi-v7a"]);
    t.scratch.file(
        "platforms/BUILD",
        &["platform(name = 'my_platform', constraint_values = [])"],
    );
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"def transition_func(settings, attr):
    return {"//command_line_option:cpu": "armeabi-v7a"}

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = ["//command_line_option:cpu"],
)

def impl(ctx):
    return []

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    t.use_configuration(&["--platforms=//platforms:my_platform"]);
    let target = configured_target(&mut t, "//test/starlark:test");
    let dep = t
        .get_direct_prerequisite(&target, "//test/starlark:main1")
        .expect("NullPointerException: no such prerequisite");
    // When --platforms is empty and no platform mapping triggers, PlatformMappingValue sets
    // --platforms to PlatformOptions.computeTargetPlatform(), which defaults to the host.
    // When --platforms is empty and no platform mapping triggers, PlatformMappingValue sets
    // --platforms to PlatformOptions.computeTargetPlatform(), which defaults to the host.
    assert_contains_exactly(
        get_platforms(&mut t, &dep),
        vec![Label::parse_canonical_unchecked(PLATFORM_LABEL)],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3155 StarlarkAttrTransitionProviderTest.testExplicitPlatformsChange
#[test]
fn test_explicit_platforms_change() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_for_cpu(&t.mock_tools_config, &["armeabi-v7a"]);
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
        "test/starlark/my_rule.bzl",
        &[r#"def transition_func(settings, attr):
    return {
        "//command_line_option:cpu": "armeabi-v7a",
        "//command_line_option:platforms": ["//platforms:my_other_platform"],
    }

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = [
        "//command_line_option:cpu",
        "//command_line_option:platforms",
    ],
)

def impl(ctx):
    return []

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    t.use_configuration(&["--platforms=//platforms:my_platform"]);
    let target = configured_target(&mut t, "//test/starlark:test");
    let dep = t
        .get_direct_prerequisite(&target, "//test/starlark:main1")
        .expect("NullPointerException: no such prerequisite");
    assert_contains_exactly(
        get_platforms(&mut t, &dep),
        vec![Label::parse_canonical_unchecked(
            "//platforms:my_other_platform",
        )],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3224 StarlarkAttrTransitionProviderTest.testNoPlatformChange
#[test]
fn test_no_platform_change() {
    let mut t = set_up();
    t.scratch.file(
        "platforms/BUILD",
        &[
            "platform(name = 'my_platform',",
            &format!("    parents = ['{PLATFORM_LABEL}'],"),
            "    constraint_values = [],",
            ")",
        ],
    );
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"def transition_func(settings, attr):
    return {
        "//command_line_option:foo": "blah",
    }

my_transition = transition(
    implementation = transition_func,
    inputs = [],
    outputs = [
        "//command_line_option:foo",
    ],
)

def impl(ctx):
    return []

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    t.use_configuration(&["--platforms=//platforms:my_platform"]);
    let target = configured_target(&mut t, "//test/starlark:test");
    let dep = t
        .get_direct_prerequisite(&target, "//test/starlark:main1")
        .expect("NullPointerException: no such prerequisite");
    assert_contains_exactly(
        get_platforms(&mut t, &dep),
        vec![Label::parse_canonical_unchecked("//platforms:my_platform")],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3286 StarlarkAttrTransitionProviderTest.testCpuNoOpChangeIsFullyNoOp
#[test]
fn test_cpu_no_op_change_is_fully_no_op() {
    let mut t = set_up();
    t.scratch.file(
        "platforms/BUILD",
        &[
            "platform(name = 'my_platform',",
            &format!("    parents = ['{PLATFORM_LABEL}'],"),
            "    constraint_values = [],",
            ")",
        ],
    );
    t.scratch.file(
        "test/starlark/my_rule.bzl",
        &[r#"def transition_func(settings, attr):
    # Leave --cpu unchanged, but still trigger the full transition logic that would be
    # bypassed by returning {}.
    return settings

my_transition = transition(
    implementation = transition_func,
    inputs = [
        "//command_line_option:cpu",
    ],
    outputs = [
        "//command_line_option:cpu",
    ],
)

def impl(ctx):
    return []

my_rule = rule(
    implementation = impl,
    attrs = {
        "dep": attr.label(cfg = my_transition),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("//test/starlark:my_rule.bzl", "my_rule")

my_rule(
    name = "test",
    dep = ":main1",
)

cc_binary(
    name = "main1",
    srcs = ["main1.c"],
)
"#],
    );
    let top_level = configured_target(&mut t, "//test/starlark:test");
    let target = configured_target(&mut t, "//test/starlark:test");
    let dep = t
        .get_direct_prerequisite(&target, "//test/starlark:main1")
        .expect("NullPointerException: no such prerequisite");
    assert_eq!(
        get_configuration(&mut t, &dep).get_options(),
        get_configuration(&mut t, &top_level).get_options()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3346 StarlarkAttrTransitionProviderTest.testEffectiveNoopTransitionTrimsInputBuildSettings
#[test]
fn test_effective_noop_transition_trims_input_build_settings() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"def _string_impl(ctx):
    return []

string_flag = rule(
    implementation = _string_impl,
    build_setting = config.string(flag = True),
)

def _no_op_transition_impl(settings, attr):
    return {
        "//test/starlark:input_and_output": settings["//test/starlark:input_and_output"],
        "//test/starlark:output_only": "output_only_default",
    }

_no_op_transition = transition(
    implementation = _no_op_transition_impl,
    inputs = [
        "//test/starlark:input_only",
        "//test/starlark:input_and_output",
    ],
    outputs = [
        "//test/starlark:input_and_output",
        "//test/starlark:output_only",
    ],
)

def _apply_transition_impl(ctx):
    ctx.actions.symlink(
        output = ctx.outputs.out,
        target_file = ctx.file.target,
    )
    return [DefaultInfo(executable = ctx.outputs.out)]

apply_transition = rule(
    implementation = _apply_transition_impl,
    attrs = {
        "target": attr.label(
            cfg = _no_op_transition,
            allow_single_file = True,
        ),
        "out": attr.output(),
    },
    executable = False,
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("//test/starlark:rules.bzl", "apply_transition", "string_flag")

string_flag(
    name = "input_only",
    build_setting_default = "input_only_default",
)

string_flag(
    name = "input_and_output",
    build_setting_default = "input_and_output_default",
)

string_flag(
    name = "output_only",
    build_setting_default = "output_only_default",
)

cc_binary(
    name = "main",
    srcs = ["main.cc"],
)

apply_transition(
    name = "transitioned_main",
    out = "main_out",
    target = ":main",
)
"#],
    );
    t.update_targets(
        &["//test/starlark:main", "//test/starlark:transitioned_main"],
        &[],
        /* keep_going= */ false,
        LOADING_PHASE_THREADS,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3438 StarlarkAttrTransitionProviderTest.testExplicitNoopTransitionTrimsInputBuildSettings
#[test]
fn test_explicit_noop_transition_trims_input_build_settings() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"def _string_impl(ctx):
    return []

string_flag = rule(
    implementation = _string_impl,
    build_setting = config.string(flag = True),
)

def _no_op_transition_impl(settings, attr):
    return {}

_no_op_transition = transition(
    implementation = _no_op_transition_impl,
    inputs = [
        "//test/starlark:input_only",
        "//test/starlark:input_and_output",
    ],
    outputs = [
        "//test/starlark:input_and_output",
        "//test/starlark:output_only",
    ],
)

def _apply_transition_impl(ctx):
    ctx.actions.symlink(
        output = ctx.outputs.out,
        target_file = ctx.file.target,
    )
    return [DefaultInfo(executable = ctx.outputs.out)]

apply_transition = rule(
    implementation = _apply_transition_impl,
    attrs = {
        "target": attr.label(
            cfg = _no_op_transition,
            allow_single_file = True,
        ),
        "out": attr.output(),
    },
    executable = False,
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("//test/starlark:rules.bzl", "apply_transition", "string_flag")

string_flag(
    name = "input_only",
    build_setting_default = "input_only_default",
)

string_flag(
    name = "input_and_output",
    build_setting_default = "input_and_output_default",
)

string_flag(
    name = "output_only",
    build_setting_default = "output_only_default",
)

cc_binary(
    name = "main",
    srcs = ["main.cc"],
)

apply_transition(
    name = "transitioned_main",
    out = "main_out",
    target = ":main",
)
"#],
    );
    t.update_targets(
        &["//test/starlark:main", "//test/starlark:transitioned_main"],
        &[],
        /* keep_going= */ false,
        LOADING_PHASE_THREADS,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3527 StarlarkAttrTransitionProviderTest.testTransitionPreservesAllowMultipleDefault
#[test]
fn test_transition_preserves_allow_multiple_default() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"P = provider(fields = ["value"])

def _s_impl(ctx):
    return [P(value = ctx.build_setting_value)]

def _t_impl(settings, attr):
    if "foo" in settings["//test/starlark:a"]:
        return {"//test/starlark:b": ["bar"]}
    else:
        return {"//test/starlark:b": ["baz"]}

def _r_impl(ctx):
    pass

s = rule(
    implementation = _s_impl,
    build_setting = config.string(allow_multiple = True, flag = True),
)
t = transition(
    implementation = _t_impl,
    inputs = ["//test/starlark:a"],
    outputs = ["//test/starlark:b"],
)
r = rule(
    implementation = _r_impl,
    attrs = {
        "setting": attr.label(cfg = t),
    },
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load(":rules.bzl", "r", "s")

s(
    name = "a",
    build_setting_default = "",
)

s(
    name = "b",
    build_setting_default = "",
)

r(
    name = "c",
    setting = ":b",
)
"#],
    );
    t.update_targets(
        &["//test/starlark:c"],
        &[],
        /* keep_going= */ false,
        LOADING_PHASE_THREADS,
    )
    .unwrap_or_else(|e| panic!("{e:?}"));
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3591 StarlarkAttrTransitionProviderTest.allowMultipleNativeOptionWithEnvVarConverter
#[test]
fn allow_multiple_native_option_with_env_var_converter() {
    let mut t = set_up();
    // Added to support --action_env and --host_action_env.
    t.scratch.file(
        "test/rules.bzl",
        &[
            "def _t_impl(settings, attr):",
            "    return {",
            "        '//command_line_option:allow_multiple_with_env_vars_converter':",
            "        ['a=1', 'b=2', 'c'] }",
            "t = transition(",
            "    implementation = _t_impl,",
            "    inputs = [],",
            "    outputs = ['//command_line_option:allow_multiple_with_env_vars_converter'],",
            ")",
            "r = rule(",
            "    implementation = lambda ctx: [],",
            "    attrs = {",
            "        'dep': attr.label(cfg = t),",
            "    },",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load(":rules.bzl", "r")

r(name = "dep")

r(
    name = "c",
    dep = ":dep",
)
"#],
    );
    // See CoreOptions.actionEnvironment for this option's parsing semantics.
    let c = configured_target(&mut t, "//test:c");
    let dep = t
        .get_direct_prerequisite(&c, "//test:dep")
        .expect("NullPointerException: no such prerequisite");
    assert_contains_exactly(
        with_key_dummy_test_options(&dep, |o| o.allow_multiple_with_env_vars_converter.clone()),
        vec![
            EnvVar::Set {
                name: "a".to_owned(),
                value: "1".to_owned(),
            },
            EnvVar::Set {
                name: "b".to_owned(),
                value: "2".to_owned(),
            },
            EnvVar::Inherit {
                name: "c".to_owned(),
            },
        ],
    );
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3638 StarlarkAttrTransitionProviderTest.allowMultipleNativeOptionWithEnvVarPassTopLevel
#[test]
fn allow_multiple_native_option_with_env_var_pass_top_level() {
    let mut t = set_up();
    // Check that Starlark transitions faithfully propagate inputs from the top-level command line.
    // In other words String -> Java type -> Starlark type -> Java type stays consistent.
    //
    // Added to support --action_env and --host_action_env.
    t.scratch.file(
        "test/rules.bzl",
        &[
            "def _t_impl(settings, attr):",
            "    return {",
            "        '//command_line_option:allow_multiple_with_env_vars_converter':",
            "        settings['//command_line_option:allow_multiple_with_env_vars_converter']",
            "    }",
            "t = transition(",
            "    implementation = _t_impl,",
            "    inputs = ['//command_line_option:allow_multiple_with_env_vars_converter'],",
            "    outputs = ['//command_line_option:allow_multiple_with_env_vars_converter'],",
            ")",
            "r = rule(",
            "    implementation = lambda ctx: [],",
            "    attrs = {",
            "        'dep': attr.label(cfg = t),",
            "    },",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load(":rules.bzl", "r")

r(name = "dep")

r(
    name = "c",
    dep = ":dep",
)
"#],
    );
    t.use_configuration(&[
        "--allow_multiple_with_env_vars_converter=a=1",
        "--allow_multiple_with_env_vars_converter=b=2",
        "--allow_multiple_with_env_vars_converter=a=2",
        "--allow_multiple_with_env_vars_converter=c",
    ]);
    let parent_ct = configured_target(&mut t, "//test:c");
    let dep_ct = t
        .get_direct_prerequisite(&parent_ct, "//test:dep")
        .expect("NullPointerException: no such prerequisite");
    assert_eq!(
        with_key_dummy_test_options(&parent_ct, |o| o
            .allow_multiple_with_env_vars_converter
            .clone()),
        with_key_dummy_test_options(&dep_ct, |o| o
            .allow_multiple_with_env_vars_converter
            .clone())
    );
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3698 StarlarkAttrTransitionProviderTest.allowMultipleNativeOptionWithListConverter
#[test]
fn allow_multiple_native_option_with_list_converter() {
    let mut t = set_up();
    // See allowMultiple definition in Option.java for a list-returning converter means.
    t.scratch.file("test/rules.bzl", &["def _t_impl(settings, attr):", "    return { '//command_line_option:allow_multiple_with_list_converter': ['foo,bar', 'baz'] }", "t = transition(", "    implementation = _t_impl,", "    inputs = [],", "    outputs = ['//command_line_option:allow_multiple_with_list_converter'],", ")", "r = rule(", "    implementation = lambda ctx: [],", "    attrs = {", "        'dep': attr.label(cfg = t),", "    },", ")"]);
    t.scratch.file(
        "test/BUILD",
        &[r#"load(":rules.bzl", "r")

r(name = "dep")

r(
    name = "c",
    dep = ":dep",
)
"#],
    );
    let c = configured_target(&mut t, "//test:c");
    let dep = t
        .get_direct_prerequisite(&c, "//test:dep")
        .expect("NullPointerException: no such prerequisite");
    assert_contains_exactly(
        with_key_dummy_test_options(&dep, |o| o.allow_multiple_with_list_converter.clone()),
        vec!["foo".to_owned(), "bar".to_owned(), "baz".to_owned()],
    );
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkAttrTransitionProviderTest.java:3740 StarlarkAttrTransitionProviderTest.testTransitionPreservesNonDefaultInputOnlySetting
#[test]
fn test_transition_preserves_non_default_input_only_setting() {
    let mut t = set_up();
    t.scratch.file(
        "test/starlark/rules.bzl",
        &[r#"def _string_impl(ctx):
    return []

string_flag = rule(
    implementation = _string_impl,
    build_setting = config.string(flag = True),
)

def _transition_impl(settings, attr):
    return {
        "//test/starlark:output_only": settings["//test/starlark:input_only"],
    }

_transition = transition(
    implementation = _transition_impl,
    inputs = [
        "//test/starlark:input_only",
    ],
    outputs = [
        "//test/starlark:output_only",
    ],
)

def _apply_transition_impl(ctx):
    ctx.actions.symlink(
        output = ctx.outputs.out,
        target_file = ctx.file.target,
    )
    return [DefaultInfo(executable = ctx.outputs.out)]

apply_transition = rule(
    implementation = _apply_transition_impl,
    attrs = {
        "target": attr.label(
            cfg = _transition,
            allow_single_file = True,
        ),
        "out": attr.output(),
    },
    executable = False,
)
"#],
    );
    t.scratch.file(
        "test/starlark/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("//test/starlark:rules.bzl", "apply_transition", "string_flag")

string_flag(
    name = "input_only",
    build_setting_default = "input_only_default",
)

string_flag(
    name = "output_only",
    build_setting_default = "output_only_default",
)

cc_binary(
    name = "main",
    srcs = ["main.cc"],
)

apply_transition(
    name = "transitioned_main",
    out = "main_out",
    target = ":main",
)
"#],
    );
    t.use_configuration(&["--//test/starlark:input_only=not_the_default"]);
    let input_only_setting = Label::parse_canonical_unchecked("//test/starlark:input_only");
    let target = configured_target(&mut t, "//test/starlark:transitioned_main");
    let transitioned_dep = t
        .get_direct_prerequisite(&target, "//test/starlark:main")
        .expect("NullPointerException: no such prerequisite");
    assert_eq!(
        get_starlark_options(&mut t, &transitioned_dep)
            .get(&input_only_setting)
            .cloned(),
        Some(StarlarkOptionValue::Str("not_the_default".to_owned()))
    );
}
