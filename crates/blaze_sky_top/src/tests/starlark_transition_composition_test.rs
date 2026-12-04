//! Port of `src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java`
//! (`transition.and_then`).
//!
//! PORT: Java's test rule class provider adds `DummyTestFragment` (the `--foo` and `--bar`
//! options the transitions set); Blaze's `BuildViewTestCase` has no test fragments, so the cases
//! that read those options are ignored. The behaviour they check (order of application, exec in a
//! chain, split cross product) is compared with the oracle on real options
//! (`~/.cache/blaze/work/ea-8/compose-run.sh`).

use crate::testing::BuildViewTestCase;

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

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:112 StarlarkTransitionCompositionTest.ruleTransitionStarlarkThenStarlark
#[test]
#[ignore = "needs DummyTestFragment (--foo, --bar) in the test rule class provider"]
fn rule_transition_starlark_then_starlark() {
    // PORT: the case reads DummyTestOptions' --foo/--bar of the configured targets.
    let _ = (RULE_SS_RULES, RULE_SS_BUILD, SPLIT_RULES, SPLIT_BUILD);
    let _ = write_rule_with_attribute_transition;
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:139 StarlarkTransitionCompositionTest.attributeTransitionStarlarkThenStarlark
#[test]
#[ignore = "needs DummyTestFragment (--foo, --bar) in the test rule class provider"]
fn attribute_transition_starlark_then_starlark() {
    // PORT: the case reads DummyTestOptions' --foo/--bar of the configured targets.
    let _ = (RULE_SS_RULES, RULE_SS_BUILD, SPLIT_RULES, SPLIT_BUILD);
    let _ = write_rule_with_attribute_transition;
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:150 StarlarkTransitionCompositionTest.attributeTransitionStarlarkThenExec
#[test]
#[ignore = "needs DummyTestFragment (--foo, --bar) in the test rule class provider"]
fn attribute_transition_starlark_then_exec() {
    // PORT: the case reads DummyTestOptions' --foo/--bar of the configured targets.
    let _ = (RULE_SS_RULES, RULE_SS_BUILD, SPLIT_RULES, SPLIT_BUILD);
    let _ = write_rule_with_attribute_transition;
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:161 StarlarkTransitionCompositionTest.attributeTransitionExecThenStarlark
#[test]
#[ignore = "needs DummyTestFragment (--foo, --bar) in the test rule class provider"]
fn attribute_transition_exec_then_starlark() {
    // PORT: the case reads DummyTestOptions' --foo/--bar of the configured targets.
    let _ = (RULE_SS_RULES, RULE_SS_BUILD, SPLIT_RULES, SPLIT_BUILD);
    let _ = write_rule_with_attribute_transition;
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:172 StarlarkTransitionCompositionTest.attributeTransitionStarlarkThenExecThenStarlark
#[test]
#[ignore = "needs DummyTestFragment (--foo, --bar) in the test rule class provider"]
fn attribute_transition_starlark_then_exec_then_starlark() {
    // PORT: the case reads DummyTestOptions' --foo/--bar of the configured targets.
    let _ = (RULE_SS_RULES, RULE_SS_BUILD, SPLIT_RULES, SPLIT_BUILD);
    let _ = write_rule_with_attribute_transition;
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:184 StarlarkTransitionCompositionTest.attributeTransitionStarlarkThenStarlarkThenExec
#[test]
#[ignore = "needs DummyTestFragment (--foo, --bar) in the test rule class provider"]
fn attribute_transition_starlark_then_starlark_then_exec() {
    // PORT: the case reads DummyTestOptions' --foo/--bar of the configured targets.
    let _ = (RULE_SS_RULES, RULE_SS_BUILD, SPLIT_RULES, SPLIT_BUILD);
    let _ = write_rule_with_attribute_transition;
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:196 StarlarkTransitionCompositionTest.attributeTransitionExecThenStarlarkThenStarlark
#[test]
#[ignore = "needs DummyTestFragment (--foo, --bar) in the test rule class provider"]
fn attribute_transition_exec_then_starlark_then_starlark() {
    // PORT: the case reads DummyTestOptions' --foo/--bar of the configured targets.
    let _ = (RULE_SS_RULES, RULE_SS_BUILD, SPLIT_RULES, SPLIT_BUILD);
    let _ = write_rule_with_attribute_transition;
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:209 StarlarkTransitionCompositionTest.attributeTransitionSplitComposedWithSplit
#[test]
#[ignore = "needs DummyTestFragment (--foo, --bar) in the test rule class provider"]
fn attribute_transition_split_composed_with_split() {
    // PORT: the case reads DummyTestOptions' --foo/--bar of the configured targets.
    let _ = (RULE_SS_RULES, RULE_SS_BUILD, SPLIT_RULES, SPLIT_BUILD);
    let _ = write_rule_with_attribute_transition;
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:245 StarlarkTransitionCompositionTest.noOpTransitionComposition
#[test]
#[ignore = "needs DummyTestFragment (--foo, --bar) in the test rule class provider"]
fn no_op_transition_composition() {
    // PORT: the case reads DummyTestOptions' --foo/--bar of the configured targets.
    let _ = (RULE_SS_RULES, RULE_SS_BUILD, SPLIT_RULES, SPLIT_BUILD);
    let _ = write_rule_with_attribute_transition;
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/starlark/StarlarkTransitionCompositionTest.java:257 StarlarkTransitionCompositionTest.execComposedWithExec_fails
#[test]
fn exec_composed_with_exec_fails() {
    let mut t = BuildViewTestCase::new();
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
    let mut t = BuildViewTestCase::new();
    write_transitions(&mut t);
    t.scratch.file("test/rules.bzl", RULE_EXEC_RULES);
    t.scratch.file("test/BUILD", RULE_EXEC_BUILD);

    t.remove_fail_fast_handler();
    t.get_configured_target("//test:test");

    t.assert_contains_event("can only be used as an attribute transition");
}
