//! Port of `src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java`
//! (`transition.and_then`).

use std::collections::BTreeSet;
use std::sync::Arc;

use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_build_config::build_options::BuildOptions;

use crate::testing::BuildViewTestCase;
use crate::testing::dummy_test_fragment::{
    DUMMY_TEST_FRAGMENT, DummyTestOptions, dummy_test_options,
};
use crate::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, TestRuleClassProvider,
};

/// `createRuleClassProvider()`: the standard test rules and `DummyTestFragment`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:35 StarlarkTransitionCompositionTest.createRuleClassProvider
fn set_up() -> BuildViewTestCase {
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    TestRuleClassProvider::add_standard_rules(&mut builder);
    builder.add_configuration_fragment(&DUMMY_TEST_FRAGMENT);
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());
    t
}

/// `getConfiguration(target)`.
fn get_configuration(
    t: &mut BuildViewTestCase,
    target: &ConfiguredTarget,
) -> Arc<BuildConfigurationValue> {
    t.get_configuration(target)
        .expect("NullPointerException: no configuration")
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

/// `optionsOf(target)`: its `--foo` and `--bar`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:107 StarlarkTransitionCompositionTest.optionsOf
fn foo_bar_of(t: &mut BuildViewTestCase, target: &ConfiguredTarget) -> (String, String) {
    let configuration = get_configuration(t, target);
    let options = dummy_test_options_of(configuration.get_options());
    (options.foo.clone(), options.bar.clone())
}

/// `getConfiguration(target).isExecConfiguration()`.
fn is_exec_configuration(t: &mut BuildViewTestCase, target: &ConfiguredTarget) -> bool {
    get_configuration(t, target).is_exec_configuration()
}

/// `getConfiguredTarget(label)`.
fn configured_target(t: &mut BuildViewTestCase, label: &str) -> ConfiguredTarget {
    t.get_configured_target(label)
        .unwrap_or_else(|| panic!("NullPointerException: no configured target {label}"))
}

/// `getDirectPrerequisite(getConfiguredTarget("//test:test"), "//test:dep")`.
fn dep_of_test(t: &mut BuildViewTestCase) -> ConfiguredTarget {
    let test = configured_target(t, "//test:test");
    t.get_direct_prerequisite(&test, "//test:dep")
        .expect("NullPointerException: no //test:dep prerequisite")
}

const TRANSITIONS: &[&str] = &[
    r#"def _set_foo_impl(settings, attr):"#,
    r#"    return {"//command_line_option:foo": "foo_set"}"#,
    r#""#,
    r#"set_foo = transition("#,
    r#"    implementation = _set_foo_impl,"#,
    r#"    inputs = [],"#,
    r#"    outputs = ["//command_line_option:foo"],"#,
    r#")"#,
    r#""#,
    r#"def _set_bar_impl(settings, attr):"#,
    r#"    return {"//command_line_option:bar": "bar_set"}"#,
    r#""#,
    r#"set_bar = transition("#,
    r#"    implementation = _set_bar_impl,"#,
    r#"    inputs = [],"#,
    r#"    outputs = ["//command_line_option:bar"],"#,
    r#")"#,
    r#""#,
    r#"def _foo_to_bar_impl(settings, attr):"#,
    r#"    return {"#,
    r#"        "//command_line_option:bar": settings["//command_line_option:foo"] + "_to_bar","#,
    r#"    }"#,
    r#""#,
    r#"foo_to_bar = transition("#,
    r#"    implementation = _foo_to_bar_impl,"#,
    r#"    inputs = ["//command_line_option:foo"],"#,
    r#"    outputs = ["//command_line_option:bar"],"#,
    r#")"#,
    r#""#,
    r#"def _split_foo_impl(settings, attr):"#,
    r#"    return {"#,
    r#"        "a": {"//command_line_option:foo": "a"},"#,
    r#"        "b": {"//command_line_option:foo": "b"},"#,
    r#"    }"#,
    r#""#,
    r#"split_foo = transition("#,
    r#"    implementation = _split_foo_impl,"#,
    r#"    inputs = [],"#,
    r#"    outputs = ["//command_line_option:foo"],"#,
    r#")"#,
    r#""#,
    r#"def _split_bar_impl(settings, attr):"#,
    r#"    return {"#,
    r#"        "x": {"//command_line_option:bar": "x"},"#,
    r#"        "y": {"//command_line_option:bar": "y"},"#,
    r#"    }"#,
    r#""#,
    r#"split_bar = transition("#,
    r#"    implementation = _split_bar_impl,"#,
    r#"    inputs = [],"#,
    r#"    outputs = ["//command_line_option:bar"],"#,
    r#")"#,
    r#""#,
];

const RULE_SS_RULES: &[&str] = &[
    r#"load("//test:transitions.bzl", "foo_to_bar", "set_foo")"#,
    r#""#,
    r#"my_rule = rule("#,
    r#"    implementation = lambda ctx: [],"#,
    r#"    cfg = set_foo.and_then(foo_to_bar),"#,
    r#")"#,
    r#""#,
];

const RULE_SS_BUILD: &[&str] = &[
    r#"load("//test:rules.bzl", "my_rule")"#,
    r#""#,
    r#"my_rule(name = "test")"#,
    r#""#,
];

const SPLIT_RULES: &[&str] = &[
    r#"load("//test:transitions.bzl", "split_bar", "split_foo")"#,
    r#""#,
    r#"my_rule = rule("#,
    r#"    implementation = lambda ctx: [],"#,
    r#"    attrs = {"deps": attr.label_list(cfg = split_foo.and_then(split_bar))},"#,
    r#")"#,
    r#""#,
    r#"simple = rule(implementation = lambda ctx: [])"#,
    r#""#,
];

const SPLIT_BUILD: &[&str] = &[
    r#"load("//test:rules.bzl", "my_rule", "simple")"#,
    r#""#,
    r#"my_rule(name = "test", deps = [":dep"])"#,
    r#""#,
    r#"simple(name = "dep")"#,
    r#""#,
];

const EXEC_EXEC_RULES: &[&str] = &[
    r#"bad_transition = config.exec().and_then(config.exec())"#,
    r#""#,
    r#"my_rule = rule("#,
    r#"    implementation = lambda ctx: [],"#,
    r#"    attrs = {"dep": attr.label(cfg = bad_transition)},"#,
    r#")"#,
    r#""#,
];

const EXEC_EXEC_BUILD: &[&str] = &[
    r#"load("//test:rules.bzl", "my_rule")"#,
    r#""#,
    r#"my_rule(name = "test", dep = ":dep")"#,
    r#""#,
    r#"filegroup(name = "dep")"#,
    r#""#,
];

const RULE_EXEC_RULES: &[&str] = &[
    r#"load("//test:transitions.bzl", "set_foo")"#,
    r#""#,
    r#"my_rule = rule("#,
    r#"    implementation = lambda ctx: [],"#,
    r#"    cfg = set_foo.and_then(config.exec()),"#,
    r#")"#,
    r#""#,
];

const RULE_EXEC_BUILD: &[&str] = &[
    r#"load("//test:rules.bzl", "my_rule")"#,
    r#""#,
    r#"my_rule(name = "test")"#,
    r#""#,
];

const ATTR_RULES: &[&str] = &[
    r#"load("//test:transitions.bzl", "foo_to_bar", "set_bar", "set_foo")"#,
    r#""#,
    r#"my_rule = rule("#,
    r#"    implementation = lambda ctx: [],"#,
    r#"    attrs = {"dep": attr.label(cfg = %s)},"#,
    r#")"#,
    r#""#,
    r#"simple = rule(implementation = lambda ctx: [])"#,
    r#""#,
];

const ATTR_BUILD: &[&str] = &[
    r#"load("//test:rules.bzl", "my_rule", "simple")"#,
    r#""#,
    r#"my_rule(name = "test", dep = ":dep")"#,
    r#""#,
    r#"simple(name = "dep")"#,
    r#""#,
];

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:48 StarlarkTransitionCompositionTest.writeTransitions
fn write_transitions(t: &mut BuildViewTestCase) {
    t.scratch.file("test/transitions.bzl", TRANSITIONS);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:317 StarlarkTransitionCompositionTest.writeRuleWithAttributeTransition
fn write_rule_with_attribute_transition(t: &mut BuildViewTestCase, composed_transition: &str) {
    write_transitions(t);
    let rules: Vec<String> = ATTR_RULES
        .iter()
        .map(|l| l.replace("%s", composed_transition))
        .collect();
    let rules: Vec<&str> = rules.iter().map(String::as_str).collect();
    t.scratch.file("test/rules.bzl", &rules);
    t.scratch.file("test/BUILD", ATTR_BUILD);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:112 StarlarkTransitionCompositionTest.ruleTransition_starlarkThenStarlark
#[test]
fn rule_transition_starlark_then_starlark() {
    let mut t = set_up();
    write_transitions(&mut t);
    t.scratch.file("test/rules.bzl", RULE_SS_RULES);
    t.scratch.file("test/BUILD", RULE_SS_BUILD);

    let test = configured_target(&mut t, "//test:test");

    let (foo, bar) = foo_bar_of(&mut t, &test);
    assert_eq!(foo, "foo_set");
    assert_eq!(bar, "foo_set_to_bar");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:139 StarlarkTransitionCompositionTest.attributeTransition_starlarkThenStarlark
#[test]
fn attribute_transition_starlark_then_starlark() {
    let mut t = set_up();
    write_rule_with_attribute_transition(&mut t, "set_foo.and_then(foo_to_bar)");

    let dep = dep_of_test(&mut t);

    let (foo, bar) = foo_bar_of(&mut t, &dep);
    assert_eq!(foo, "foo_set");
    assert_eq!(bar, "foo_set_to_bar");
    assert!(!is_exec_configuration(&mut t, &dep));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:150 StarlarkTransitionCompositionTest.attributeTransition_starlarkThenExec
#[test]
fn attribute_transition_starlark_then_exec() {
    let mut t = set_up();
    write_rule_with_attribute_transition(&mut t, "set_foo.and_then(config.exec())");

    let dep = dep_of_test(&mut t);

    assert!(is_exec_configuration(&mut t, &dep));
    // set_foo runs before the exec transition, which resets --foo back to its default.
    assert!(foo_bar_of(&mut t, &dep).0.is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:161 StarlarkTransitionCompositionTest.attributeTransition_execThenStarlark
#[test]
fn attribute_transition_exec_then_starlark() {
    let mut t = set_up();
    write_rule_with_attribute_transition(&mut t, "config.exec().and_then(set_foo)");

    let dep = dep_of_test(&mut t);

    // set_foo runs after the exec transition, so its effect is visible.
    assert_eq!(foo_bar_of(&mut t, &dep).0, "foo_set");
    assert!(is_exec_configuration(&mut t, &dep));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:172 StarlarkTransitionCompositionTest.attributeTransition_starlarkThenExecThenStarlark
#[test]
fn attribute_transition_starlark_then_exec_then_starlark() {
    let mut t = set_up();
    write_rule_with_attribute_transition(
        &mut t,
        "set_foo.and_then(config.exec()).and_then(set_bar)",
    );

    let dep = dep_of_test(&mut t);

    let (foo, bar) = foo_bar_of(&mut t, &dep);
    assert_eq!(bar, "bar_set");
    assert!(is_exec_configuration(&mut t, &dep));
    // set_foo runs before the exec transition, which resets --foo back to its default.
    assert!(foo.is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:184 StarlarkTransitionCompositionTest.attributeTransition_starlarkThenStarlarkThenExec
#[test]
fn attribute_transition_starlark_then_starlark_then_exec() {
    let mut t = set_up();
    write_rule_with_attribute_transition(
        &mut t,
        "set_foo.and_then(set_bar).and_then(config.exec())",
    );

    let dep = dep_of_test(&mut t);

    assert!(is_exec_configuration(&mut t, &dep));
    // Both Starlark transitions run before the exec transition, which resets --foo and --bar.
    let (foo, bar) = foo_bar_of(&mut t, &dep);
    assert!(foo.is_empty());
    assert!(bar.is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:196 StarlarkTransitionCompositionTest.attributeTransition_execThenStarlarkThenStarlark
#[test]
fn attribute_transition_exec_then_starlark_then_starlark() {
    let mut t = set_up();
    write_rule_with_attribute_transition(
        &mut t,
        "config.exec().and_then(set_foo).and_then(foo_to_bar)",
    );

    let dep = dep_of_test(&mut t);

    // Both Starlark transitions run after the exec transition, and foo_to_bar reads set_foo's
    // output.
    let (foo, bar) = foo_bar_of(&mut t, &dep);
    assert_eq!(foo, "foo_set");
    assert_eq!(bar, "foo_set_to_bar");
    assert!(is_exec_configuration(&mut t, &dep));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:209 StarlarkTransitionCompositionTest.attributeTransition_splitComposedWithSplit
#[test]
fn attribute_transition_split_composed_with_split() {
    let mut t = set_up();
    write_transitions(&mut t);
    t.scratch.file("test/rules.bzl", SPLIT_RULES);
    t.scratch.file("test/BUILD", SPLIT_BUILD);

    let test = configured_target(&mut t, "//test:test");

    let mut combos = BTreeSet::new();
    for ct in t.get_direct_prerequisites(&test) {
        if ct.get_label().to_string() == "//test:dep" {
            let (foo, bar) = foo_bar_of(&mut t, &ct);
            combos.insert(format!("{foo},{bar}"));
        }
    }

    // containsExactly of an ImmutableSet: the same elements.
    let expected: BTreeSet<String> = ["a,x", "a,y", "b,x", "b,y"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    assert_eq!(combos, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:245 StarlarkTransitionCompositionTest.noOpTransitionComposition
#[test]
fn no_op_transition_composition() {
    let mut t = set_up();
    // config.target() is a no-op and may be freely composed even alongside the exec transition.
    write_rule_with_attribute_transition(
        &mut t,
        "config.target().and_then(set_foo).and_then(config.exec())",
    );

    let dep = dep_of_test(&mut t);

    assert!(is_exec_configuration(&mut t, &dep));
    // set_foo runs before the exec transition, which resets --foo back to its default.
    assert!(foo_bar_of(&mut t, &dep).0.is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:257 StarlarkTransitionCompositionTest.execComposedWithExec_fails
#[test]
fn exec_composed_with_exec_fails() {
    let mut t = set_up();
    write_transitions(&mut t);
    t.scratch.file("test/rules.bzl", EXEC_EXEC_RULES);
    t.scratch.file("test/BUILD", EXEC_EXEC_BUILD);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:test");

    t.assert_contains_event("can't compose two exec transitions");
    // The error reports both the use site (the `cfg=` attribute) and the original `.and_then`
    // call site, so users can find the offending composition even when it is defined in a
    // different .bzl file.
    t.assert_contains_event("attrs = {\"dep\": attr.label(cfg = bad_transition)},");
    let expected = t.ws("composed at /workspace/test/rules.bzl:1:");
    t.assert_contains_event(&expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:291 StarlarkTransitionCompositionTest.execInRuleTransition_fails
#[test]
fn exec_in_rule_transition_fails() {
    let mut t = set_up();
    write_transitions(&mut t);
    t.scratch.file("test/rules.bzl", RULE_EXEC_RULES);
    t.scratch.file("test/BUILD", RULE_EXEC_BUILD);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:test");

    t.assert_contains_event("can only be used as an attribute transition");
}
