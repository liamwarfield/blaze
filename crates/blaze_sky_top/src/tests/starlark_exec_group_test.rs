//! Port of `src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java` (a
//! `BuildViewTestCase`): exec groups. Functionality related to rule context is tested in
//! `StarlarkRuleContextTest`.

use blaze_actions::ActionRef;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configuredtargets::target_value::StarlarkTarget;
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_build_config::fragments::platform_configuration::PlatformConfiguration;
use blaze_cmdline::Label;
use blaze_packages::rule_class::declared_exec_group::DEFAULT_EXEC_GROUP_NAME;
use indexmap::IndexMap;
use starlark::values::{Value, ValueLike};
use std::sync::Arc;

use crate::testing::BuildViewTestCase;
use crate::testing::analysis_mock::CONSTRAINTS_PACKAGE_ROOT;
use crate::testing::build_view_test_case::parse_label;

fn set_up() -> BuildViewTestCase {
    BuildViewTestCase::new()
}

/// `getConfiguredTarget(label)`, used as a non-null value (Java's next call on null throws).
fn configured_target(t: &mut BuildViewTestCase, label: &str) -> ConfiguredTarget {
    t.get_configured_target(label)
        .unwrap_or_else(|| panic!("NullPointerException: no configured target {label}"))
}

/// `((StructImpl) target.get(new StarlarkProvider.Key(keyForBuild(bzl), symbol))).getValue(name)`,
/// given to `f`. `key` is `(bzl label, exported symbol)`.
fn with_provider_field<R>(
    target: &ConfiguredTarget,
    key: (&str, &str),
    name: &str,
    f: impl for<'v> FnOnce(Value<'v>) -> R,
) -> R {
    let info = BuildViewTestCase::get_starlark_provider(target, key.0, key.1)
        .unwrap_or_else(|| panic!("NullPointerException: no {}%{}", key.0, key.1));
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

/// `(ConfiguredTarget) ((StructImpl) target.get(key)).getValue(name)`.
fn get_target_value(target: &ConfiguredTarget, key: (&str, &str), name: &str) -> ConfiguredTarget {
    with_provider_field(target, key, name, |v| {
        StarlarkTarget::configured_target_of(v)
            .unwrap_or_else(|| panic!("ClassCastException: {} is not a Target", v.get_type()))
            .clone()
    })
}

/// `(Label) ((StructImpl) target.get(key)).getValue(name)`.
fn get_label_value(target: &ConfiguredTarget, key: (&str, &str), name: &str) -> Label {
    with_provider_field(target, key, name, |v| {
        v.downcast_ref::<blaze_starlark::label::LabelValue>()
            .unwrap_or_else(|| panic!("ClassCastException: {v} is not a Label"))
            .label()
            .clone()
    })
}

/// `getConfiguration(ct)`, used as a non-null value.
fn get_configuration(
    t: &mut BuildViewTestCase,
    ct: &ConfiguredTarget,
) -> Arc<BuildConfigurationValue> {
    t.get_configuration(ct)
        .expect("NullPointerException: no configuration")
}

/// `config.getFragment(PlatformConfiguration.class).getTargetPlatform()`.
fn target_platform(config: &BuildConfigurationValue) -> Label {
    config
        .get_fragment::<PlatformConfiguration>()
        .expect("NullPointerException: no PlatformConfiguration")
        .get_target_platform()
        .clone()
}

/// `getGeneratingAction(target, outputName)`, used as a non-null value.
fn get_generating_action(
    t: &mut BuildViewTestCase,
    target: &ConfiguredTarget,
    output_name: &str,
) -> ActionRef {
    t.get_generating_action_for_output(target, output_name)
        .unwrap_or_else(|| panic!("NullPointerException: no generating action of {output_name}"))
}

/// `action.getExecutionPlatform().label()`.
fn execution_platform(action: &ActionRef) -> Label {
    action
        .get_execution_platform()
        .expect("NullPointerException: no execution platform")
        .label()
        .clone()
}

/// `getGeneratingAction(target, outputName).getOwner().getExecutionPlatform().label()`.
fn owner_execution_platform(
    t: &mut BuildViewTestCase,
    target: &ConfiguredTarget,
    output_name: &str,
) -> Label {
    get_generating_action(t, target, output_name)
        .get_owner()
        .get_execution_platform()
        .expect("NullPointerException: no execution platform")
        .label()
        .clone()
}

/// `getGeneratingAction(target, outputName).getOwner().getExecProperties()`.
fn owner_exec_properties(
    t: &mut BuildViewTestCase,
    target: &ConfiguredTarget,
    output_name: &str,
) -> IndexMap<String, String> {
    get_generating_action(t, target, output_name)
        .get_owner()
        .get_exec_properties()
        .clone()
}

/// Truth's `assertThat(map).containsExactly(k1, v1, ...)`: the same entries, in any order.
fn assert_contains_exactly_entries(actual: IndexMap<String, String>, expected: &[(&str, &str)]) {
    let matches = actual.len() == expected.len()
        && expected
            .iter()
            .all(|(k, v)| actual.get(*k).map(String::as_str) == Some(*v));
    assert!(
        matches,
        "expected to contain exactly: {expected:?}\nbut was: {actual:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:47 StarlarkExecGroupTest.createToolchainsAndPlatforms
fn create_toolchains_and_platforms(t: &mut BuildViewTestCase) {
    t.scratch.file(
        "rule/test_toolchain.bzl",
        &[r#"def _impl(ctx):
    return [platform_common.ToolchainInfo()]

test_toolchain = rule(
    implementation = _impl,
)
"#],
    );
    t.scratch.file(
        "rule/BUILD",
        &[r#"exports_files(["test_toolchain/bzl"])

toolchain_type(name = "toolchain_type_1")

toolchain_type(name = "toolchain_type_2")
"#],
    );
    t.scratch.file(
        "toolchain/BUILD",
        &[r#"load("//rule:test_toolchain.bzl", "test_toolchain")

test_toolchain(
    name = "foo",
)

toolchain(
    name = "foo_toolchain",
    exec_compatible_with = ["//platform:constraint_1"],
    target_compatible_with = ["//platform:constraint_1"],
    toolchain = ":foo",
    toolchain_type = "//rule:toolchain_type_1",
)

test_toolchain(
    name = "bar",
)

toolchain(
    name = "bar_toolchain",
    exec_compatible_with = ["//platform:constraint_2"],
    target_compatible_with = ["//platform:constraint_1"],
    toolchain = ":bar",
    toolchain_type = "//rule:toolchain_type_2",
)
"#],
    );
    t.scratch.overwrite_file(
        "platform/BUILD",
        &[r#"constraint_setting(name = "setting")

constraint_value(
    name = "constraint_1",
    constraint_setting = ":setting",
)

constraint_value(
    name = "constraint_2",
    constraint_setting = ":setting",
)

platform(
    name = "platform_1",
    constraint_values = [":constraint_1"],
)

platform(
    name = "platform_2",
    constraint_values = [":constraint_2"],
    exec_properties = {
        "watermelon.ripeness": "unripe",
        "watermelon.color": "red",
    },
)
"#],
    );
    t.use_configuration(&[
        "--extra_toolchains=//toolchain:foo_toolchain,//toolchain:bar_toolchain",
        "--platforms=//platform:platform_1",
        "--extra_execution_platforms=//platform:platform_1,//platform:platform_2",
    ]);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:134 StarlarkExecGroupTest.testDirectExecTransitionWithToolchains
#[test]
fn test_direct_exec_transition_with_toolchains() {
    let mut t = set_up();
    // toolchain_2 is available on platform_2, so exec transition also needs to be to platform_2
    create_toolchains_and_platforms(&mut t);
    t.scratch.file(
        "test/defs.bzl",
        &[r#"MyInfo = provider()

def _impl(ctx):
    return [MyInfo(dep = ctx.attr.dep)]

with_transition = rule(
    implementation = _impl,
    attrs = {
        "dep": attr.label(cfg = "exec"),
    },
    toolchains = ["//rule:toolchain_type_2"],
)

def _impl2(ctx):
    return []

simple_rule = rule(implementation = _impl2)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "simple_rule", "with_transition")

with_transition(
    name = "parent",
    dep = ":child",
)

simple_rule(name = "child")
"#],
    );
    let target = configured_target(&mut t, "//test:parent");
    let key = ("//test:defs.bzl", "MyInfo");
    let dep = get_configuration(&mut t, &get_target_value(&target, key, "dep"));
    assert_eq!(target_platform(&dep), parse_label("//platform:platform_2"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:183 StarlarkExecGroupTest.testIndirectExecTransitionWithToolchains
#[test]
fn test_indirect_exec_transition_with_toolchains() {
    let mut t = set_up();
    create_toolchains_and_platforms(&mut t);
    t.use_configuration(&[
        "--extra_toolchains=//toolchain:foo_toolchain,//toolchain:bar_toolchain",
        "--platforms=//platform:platform_1",
        "--extra_execution_platforms=//platform:platform_1,//platform:platform_2",
        "--incompatible_auto_exec_groups",
    ]);
    t.scratch.file(
        "test/defs.bzl",
        &[r#"MyInfo = provider()

def _impl_parent(ctx):
    output = ctx.actions.declare_file("parent.out")
    ctx.actions.run(
        executable = "",
        progress_message = "Test with AEG.",
        outputs = [output],
    )
    return [MyInfo(dep = ctx.attr.dep), DefaultInfo(files = depset([output]))]

parent_rule = rule(
    implementation = _impl_parent,
    attrs = {
        "dep": attr.label(),
        "_use_auto_exec_groups": attr.bool(default = True),
    },
    toolchains = ["//rule:toolchain_type_2"],
)

def _impl(ctx):
    return [MyInfo(dep = ctx.attr.dep)]

pass_thru = rule(
    implementation = _impl,
    attrs = {
        "dep": attr.label(cfg = "exec"),
    },
)

def _impl2(ctx):
    return []

simple_rule = rule(implementation = _impl2)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            r#"load("//test:defs.bzl", "parent_rule", "pass_thru", "simple_rule")

parent_rule(
    name = "parent",
    dep = ":passthru",
)

pass_thru(
    name = "passthru",
    dep = ":child",
)

simple_rule(name = "child")
"#,
        ],
    );
    let target = configured_target(&mut t, "//test:parent");
    let key = ("//test:defs.bzl", "MyInfo");
    let dep = get_target_value(&target, key, "dep");
    let passthru_dep_config = get_configuration(&mut t, &get_target_value(&dep, key, "dep"));
    // Action will be executed on '//platform:platform_1' platform.
    assert_eq!(
        owner_execution_platform(&mut t, &target, "test/parent.out"),
        target_platform(&passthru_dep_config)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:264 StarlarkExecGroupTest.testExecGroupTransition
#[test]
fn test_exec_group_transition() {
    let mut t = set_up();
    create_toolchains_and_platforms(&mut t);
    t.scratch.file(
        "test/defs.bzl",
        &[r#"MyInfo = provider()

def _impl(ctx):
    return [MyInfo(dep = ctx.attr.dep, exec_group_dep = ctx.attr.exec_group_dep)]

with_transition = rule(
    implementation = _impl,
    attrs = {
        "exec_group_dep": attr.label(cfg = config.exec("watermelon")),
        "dep": attr.label(cfg = "exec"),
    },
    exec_groups = {
        "watermelon": exec_group(toolchains = ["//rule:toolchain_type_2"]),
    },
    toolchains = ["//rule:toolchain_type_1"],
)

def _impl2(ctx):
    return []

simple_rule = rule(implementation = _impl2)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "simple_rule", "with_transition")

with_transition(
    name = "parent",
    dep = ":child",
    exec_group_dep = ":other-child",
)

simple_rule(name = "child")

simple_rule(name = "other-child")
"#],
    );
    let target = configured_target(&mut t, "//test:parent");
    let key = ("//test:defs.bzl", "MyInfo");
    let dep = get_configuration(&mut t, &get_target_value(&target, key, "dep"));
    let exec_group_dep =
        get_configuration(&mut t, &get_target_value(&target, key, "exec_group_dep"));
    assert_eq!(target_platform(&dep), parse_label("//platform:platform_1"));
    assert_eq!(
        target_platform(&exec_group_dep),
        parse_label("//platform:platform_2")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:324 StarlarkExecGroupTest.testInvalidExecGroupTransition
#[test]
fn test_invalid_exec_group_transition() {
    let mut t = set_up();
    t.scratch.file(
        "test/defs.bzl",
        &[r#"MyInfo = provider()

def _impl(ctx):
    return []

with_transition = rule(
    implementation = _impl,
    attrs = {
        "exec_group_dep": attr.label(cfg = config.exec("blueberry")),
    },
)

def _impl2(ctx):
    return []

simple_rule = rule(implementation = _impl2)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "simple_rule", "with_transition")

with_transition(
    name = "parent",
    exec_group_dep = ":child",
)

simple_rule(name = "child")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test:parent");
    t.assert_contains_event(
        "Attr 'exec_group_dep' declares a transition for non-existent exec group 'blueberry'",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:365 StarlarkExecGroupTest.testExecGroupActionHasExecGroupPlatform
#[test]
fn test_exec_group_action_has_exec_group_platform() {
    let mut t = set_up();
    create_toolchains_and_platforms(&mut t);
    write_rule_with_actions_and_watermelon_exec_group(&mut t);
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "with_actions")

with_actions(
    name = "papaya",
    output = "out.txt",
    watermelon_output = "watermelon_out.txt",
)
"#],
    );
    let target = configured_target(&mut t, "//test:papaya");
    assert_eq!(
        owner_execution_platform(&mut t, &target, "test/watermelon_out.txt"),
        parse_label("//platform:platform_2")
    );
    assert_eq!(
        owner_execution_platform(&mut t, &target, "test/out.txt"),
        parse_label("//platform:platform_1")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:395 StarlarkExecGroupTest.testActionDeclaresInvalidExecGroup
#[test]
fn test_action_declares_invalid_exec_group() {
    let mut t = set_up();
    create_toolchains_and_platforms(&mut t);
    t.scratch.file(
        "test/defs.bzl",
        &[r#"MyInfo = provider()

def _impl(ctx):
    watermelon_out_file = ctx.outputs.watermelon_output
    ctx.actions.run_shell(
        inputs = [],
        outputs = [watermelon_out_file],
        arguments = [watermelon_out_file.path],
        command = 'echo hello > "$1"',
        exec_group = "honeydew",
    )

with_actions = rule(
    implementation = _impl,
    attrs = {
        "watermelon_output": attr.output(),
    },
    exec_groups = {
        "watermelon": exec_group(toolchains = ["//rule:toolchain_type_2"]),
    },
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "with_actions")

with_actions(
    name = "papaya",
    watermelon_output = "watermelon_out.txt",
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test:papaya");
    t.assert_contains_event("Action declared for non-existent exec group 'honeydew'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:440 StarlarkExecGroupTest.ruleCannotNameExecGroupDefaultName
#[test]
fn rule_cannot_name_exec_group_default_name() {
    let mut t = set_up();
    create_toolchains_and_platforms(&mut t);
    t.scratch.file(
        "test/defs.bzl",
        &[
            "def _impl(ctx):",
            "  return []",
            "my_rule = rule(",
            "  implementation = _impl,",
            "  exec_groups = {",
            &[
                "    '",
                DEFAULT_EXEC_GROUP_NAME,
                "': exec_group(toolchains = ['//rule:toolchain_type_2']),",
            ]
            .concat(),
            "  },",
            ")",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "my_rule")

my_rule(name = "papaya")
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test:papaya");
    t.assert_contains_event(
        &[
            "Exec group name '",
            DEFAULT_EXEC_GROUP_NAME,
            "' is not a valid name",
        ]
        .concat(),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:468 StarlarkExecGroupTest.createAspectRuleWithExecGroup
fn create_aspect_rule_with_exec_group(t: &mut BuildViewTestCase, exec_group_name: &str) {
    t.scratch.file(
        "test/defs.bzl",
        &[
            "def _aspect_impl(target, ctx):",
            "    return []",
            "my_aspect = aspect(",
            "    implementation = _aspect_impl,",
            "    exec_groups = {",
            &[
                "        '",
                exec_group_name,
                "': exec_group(toolchains = ['//rule:toolchain_type_2']),",
            ]
            .concat(),
            "    },",
            "    toolchains = ['//rule:toolchain_type_1'],",
            ")",
            "def _rule_impl(ctx):",
            "    return []",
            "my_rule = rule(",
            "    implementation = _rule_impl,",
            "    attrs = {",
            "        'srcs': attr.label_list(aspects = [my_aspect])",
            "    },",
            ")",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:491 StarlarkExecGroupTest.aspectUsesExecGroup
#[test]
fn aspect_uses_exec_group() {
    let mut t = set_up();
    create_toolchains_and_platforms(&mut t);
    create_aspect_rule_with_exec_group(&mut t, "watermelon");
    t.scratch.file(
        "test/BUILD",
        &[r#"load(":defs.bzl", "my_rule")

filegroup(name = "banana")

my_rule(
    name = "papaya",
    srcs = [":banana"],
)
"#],
    );
    let configured_target = t.get_configured_target("//test:papaya");
    assert!(configured_target.is_some(), "expected not to be: null");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:513 StarlarkExecGroupTest.aspectCannotNameExecGroupDefaultName
#[test]
fn aspect_cannot_name_exec_group_default_name() {
    let mut t = set_up();
    create_toolchains_and_platforms(&mut t);
    create_aspect_rule_with_exec_group(&mut t, DEFAULT_EXEC_GROUP_NAME);
    t.scratch.file(
        "test/BUILD",
        &[r#"load(":defs.bzl", "my_rule")

filegroup(name = "banana")

my_rule(
    name = "papaya",
    srcs = [":banana"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test:papaya");
    t.assert_contains_event(
        &[
            "Exec group name '",
            DEFAULT_EXEC_GROUP_NAME,
            "' is not a valid name",
        ]
        .concat(),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:535 StarlarkExecGroupTest.writeRuleWithActionsAndWatermelonExecGroup
fn write_rule_with_actions_and_watermelon_exec_group(t: &mut BuildViewTestCase) {
    t.scratch.file(
        "test/defs.bzl",
        &[r#"MyInfo = provider()

def _impl(ctx):
    watermelon_out_file = ctx.outputs.watermelon_output
    ctx.actions.run_shell(
        inputs = [],
        outputs = [watermelon_out_file],
        arguments = [watermelon_out_file.path],
        command = 'echo hello > "$1"',
        exec_group = "watermelon",
    )
    out_file = ctx.outputs.output
    ctx.actions.run_shell(
        inputs = [],
        outputs = [out_file],
        arguments = [out_file.path],
        command = 'echo hello > "$1"',
    )

with_actions = rule(
    implementation = _impl,
    attrs = {
        "watermelon_output": attr.output(),
        "output": attr.output(),
    },
    exec_groups = {
        "watermelon": exec_group(toolchains = ["//rule:toolchain_type_2"]),
    },
    toolchains = ["//rule:toolchain_type_1"],
)
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:573 StarlarkExecGroupTest.testSetExecGroupExecProperty
#[test]
fn test_set_exec_group_exec_property() {
    let mut t = set_up();
    create_toolchains_and_platforms(&mut t);
    write_rule_with_actions_and_watermelon_exec_group(&mut t);
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "with_actions")

with_actions(
    name = "papaya",
    exec_properties = {
        "color": "orange",
        "ripeness": "ripe",
        "watermelon.color": "pink",
        "watermelon.season": "summer",
    },
    output = "out.txt",
    watermelon_output = "watermelon_out.txt",
)
"#],
    );
    let target = configured_target(&mut t, "//test:papaya");
    assert_contains_exactly_entries(
        owner_exec_properties(&mut t, &target, "test/watermelon_out.txt"),
        &[
            ("color", "pink"),
            ("season", "summer"),
            ("ripeness", "ripe"),
        ],
    );
    assert_contains_exactly_entries(
        owner_exec_properties(&mut t, &target, "test/out.txt"),
        &[("color", "orange"), ("ripeness", "ripe")],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:605 StarlarkExecGroupTest.testSetUnknownExecGroup
#[test]
fn test_set_unknown_exec_group() {
    let mut t = set_up();
    create_toolchains_and_platforms(&mut t);
    write_rule_with_actions_and_watermelon_exec_group(&mut t);
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "with_actions")

with_actions(
    name = "papaya",
    exec_properties = {
        "color": "orange",
        "watermelon.color": "pink",
        "blueberry.season": "summer",  # non-existent exec group
    },
    output = "out.txt",
    watermelon_output = "watermelon_out.txt",
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test:papaya");
    t.assert_contains_event("errors encountered while analyzing target '//test:papaya'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:632 StarlarkExecGroupTest.ruleInheritsPlatformExecGroupExecProperty
#[test]
fn rule_inherits_platform_exec_group_exec_property() {
    let mut t = set_up();
    create_toolchains_and_platforms(&mut t);
    write_rule_with_actions_and_watermelon_exec_group(&mut t);
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "with_actions")

with_actions(
    name = "papaya",
    output = "out.txt",
    watermelon_output = "watermelon_out.txt",
)
"#],
    );
    let target = configured_target(&mut t, "//test:papaya");
    assert_contains_exactly_entries(
        owner_exec_properties(&mut t, &target, "test/watermelon_out.txt"),
        &[("ripeness", "unripe"), ("color", "red")],
    );
    assert_contains_exactly_entries(owner_exec_properties(&mut t, &target, "test/out.txt"), &[]);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:658 StarlarkExecGroupTest.aspectInheritsPlatformExecGroupExecProperty
#[test]
fn aspect_inherits_platform_exec_group_exec_property() {
    let mut t = set_up();
    create_toolchains_and_platforms(&mut t);
    write_rule_with_actions_and_watermelon_exec_group(&mut t);
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "with_actions")

with_actions(
    name = "papaya",
    output = "out.txt",
    watermelon_output = "watermelon_out.txt",
)
"#],
    );
    let target = configured_target(&mut t, "//test:papaya");
    assert_contains_exactly_entries(
        owner_exec_properties(&mut t, &target, "test/watermelon_out.txt"),
        &[("ripeness", "unripe"), ("color", "red")],
    );
    assert_contains_exactly_entries(owner_exec_properties(&mut t, &target, "test/out.txt"), &[]);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:684 StarlarkExecGroupTest.ruleOverridePlatformExecGroupExecProperty
#[test]
fn rule_override_platform_exec_group_exec_property() {
    let mut t = set_up();
    create_toolchains_and_platforms(&mut t);
    write_rule_with_actions_and_watermelon_exec_group(&mut t);
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "with_actions")

with_actions(
    name = "papaya",
    exec_properties = {
        "watermelon.ripeness": "ripe",
        "ripeness": "unknown",
    },
    output = "out.txt",
    watermelon_output = "watermelon_out.txt",
)
"#],
    );
    let target = configured_target(&mut t, "//test:papaya");
    assert_contains_exactly_entries(
        owner_exec_properties(&mut t, &target, "test/watermelon_out.txt"),
        &[("ripeness", "ripe"), ("color", "red")],
    );
    assert_contains_exactly_entries(
        owner_exec_properties(&mut t, &target, "test/out.txt"),
        &[("ripeness", "unknown")],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:714 StarlarkExecGroupTest.testRuleExecGroup
#[test]
fn test_rule_exec_group() {
    let mut t = set_up();
    t.scratch.file(
        "rule/my_toolchain.bzl",
        &[r#"def _impl(ctx):
    return [platform_common.ToolchainInfo(label = ctx.label)]

my_toolchain = rule(
    implementation = _impl,
)
"#],
    );
    t.scratch.file(
        "rule/BUILD",
        &[r#"toolchain_type(name = "toolchain_type")
"#],
    );
    t.scratch.file(
        "toolchain/BUILD",
        &[&r#"load("//rule:my_toolchain.bzl", "my_toolchain")

my_toolchain(
    name = "target_target",
)

toolchain(
    name = "target_target_toolchain",
    exec_compatible_with = ["CONSTRAINTS_PACKAGE_ROOTos:linux"],
    target_compatible_with = ["CONSTRAINTS_PACKAGE_ROOTos:linux"],
    toolchain = ":target_target",
    toolchain_type = "//rule:toolchain_type",
)

my_toolchain(
    name = "exec_target",
)

toolchain(
    name = "exec_target_toolchain",
    exec_compatible_with = ["CONSTRAINTS_PACKAGE_ROOTos:macos"],
    target_compatible_with = ["CONSTRAINTS_PACKAGE_ROOTos:linux"],
    toolchain = ":exec_target",
    toolchain_type = "//rule:toolchain_type",
)
"#
        .replace("CONSTRAINTS_PACKAGE_ROOT", CONSTRAINTS_PACKAGE_ROOT)],
    );
    t.scratch.overwrite_file(
        "platform/BUILD",
        &[&r#"constraint_setting(
    name = "fast_cpu",
    default_constraint_value = ":no_fast_cpu",
)

constraint_value(
    name = "no_fast_cpu",
    constraint_setting = ":fast_cpu",
)

constraint_value(
    name = "has_fast_cpu",
    constraint_setting = ":fast_cpu",
)

constraint_setting(
    name = "gpu",
    default_constraint_value = ":no_gpu",
)

constraint_value(
    name = "no_gpu",
    constraint_setting = ":gpu",
)

constraint_value(
    name = "has_gpu",
    constraint_setting = ":gpu",
)

platform(
    name = "target_platform",
    constraint_values = [
        "CONSTRAINTS_PACKAGE_ROOTos:linux",
    ],
)

platform(
    name = "fast_cpu_platform",
    constraint_values = [
        "CONSTRAINTS_PACKAGE_ROOTos:macos",
        ":has_fast_cpu",
    ],
    exec_properties = {
        "require_fast_cpu": "true",
    },
)

platform(
    name = "gpu_platform",
    constraint_values = [
        "CONSTRAINTS_PACKAGE_ROOTos:linux",
        ":has_gpu",
    ],
    exec_properties = {
        "require_gpu": "true",
    },
)
"#
        .replace("CONSTRAINTS_PACKAGE_ROOT", CONSTRAINTS_PACKAGE_ROOT)],
    );
    t.scratch.file(
        "test/defs.bzl",
        &[r#"MyInfo = provider(fields = ["toolchain_label"])

def _impl(ctx):
    executable = ctx.actions.declare_file(ctx.label.name)
    ctx.actions.run_shell(
        outputs = [executable],
        command = "touch $1",
        arguments = [executable.path],
    )
    return [
        DefaultInfo(
            executable = executable,
        ),
        MyInfo(
            toolchain_label = ctx.toolchains["//rule:toolchain_type"].label,
        ),
    ]

my_cc_test = rule(
    implementation = _impl,
    test = True,
    toolchains = ["//rule:toolchain_type"],
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load("//test:defs.bzl", "my_cc_test")

my_cc_test(
    name = "my_test",
    exec_compatible_with = [
        "//platform:has_fast_cpu",
    ],
    exec_group_compatible_with = {
        "test": [
            "//platform:has_gpu",
        ],
    },
)
"#],
    );
    t.use_configuration(&["--extra_toolchains=//toolchain:target_target_toolchain,//toolchain:exec_target_toolchain", "--platforms=//platform:target_platform", "--extra_execution_platforms=//platform:target_platform,//platform:fast_cpu_platform,//platform:gpu_platform"]);
    let target = configured_target(&mut t, "//test:my_test");
    let key = ("//test:defs.bzl", "MyInfo");
    let toolchain_label = get_label_value(&target, key, "toolchain_label");
    assert_eq!(toolchain_label, parse_label("//toolchain:exec_target"));
    let compile_action = get_generating_action(&mut t, &target, "test/my_test");
    assert_eq!(
        execution_platform(&compile_action),
        parse_label("//platform:fast_cpu_platform")
    );
    assert_contains_exactly_entries(
        compile_action.get_exec_properties(),
        &[("require_fast_cpu", "true")],
    );
    let test_action = t
        .get_actions("//test:my_test")
        .into_iter()
        .find(|action| action.get_mnemonic() == "TestRunner")
        .expect("NoSuchElementException: No value present");
    assert_eq!(
        execution_platform(&test_action),
        parse_label("//platform:gpu_platform")
    );
    assert_contains_exactly_entries(
        test_action.get_exec_properties(),
        &[("require_gpu", "true")],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:899 StarlarkExecGroupTest.invalidExecGroupCompatibleWith
#[test]
fn invalid_exec_group_compatible_with() {
    let mut t = set_up();
    t.scratch.file(
        "test/defs.bzl",
        &[r#"def _impl(ctx):
    pass

my_rule = rule(
    implementation = _impl,
    exec_groups = {
        "my_group": exec_group(),
    },
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[&r#"load("//test:defs.bzl", "my_rule")

my_rule(
    name = "a",
    exec_group_compatible_with = {
        "my_grou": [
            "CONSTRAINTS_PACKAGE_ROOTos:linux",
        ],
    },
)
"#
        .replace("CONSTRAINTS_PACKAGE_ROOT", CONSTRAINTS_PACKAGE_ROOT)],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//test:a");
    t.assert_contains_event("Tried to set execution constraints for non-existent exec groups on //test:a: my_grou (did you mean 'my_group'?)");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/StarlarkExecGroupTest.java:938 StarlarkExecGroupTest.multipleExecGroups
#[test]
fn multiple_exec_groups() {
    let mut t = set_up();
    t.scratch.file(
        "test/defs.bzl",
        &[r#"def _impl(ctx):
    outs = []
    for i in range(1, 5):
        out = ctx.actions.declare_file(ctx.label.name + str(i))
        ctx.actions.run_shell(
            outputs = [out],
            command = "echo hello > $1",
            arguments = [out.path],
            exec_group = "exec" + str(i),
        )
        outs.append(out)
    return DefaultInfo(files = depset(outs))

my_rule = rule(
    implementation = _impl,
    exec_groups = {
        "exec1": exec_group(),
        "exec2": exec_group(),
        "exec3": exec_group(),
        "exec4": exec_group(),
    },
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[&r#"load("//test:defs.bzl", "my_rule")

platform(
    name = "linux_x86_64",
    constraint_values = [
        "CONSTRAINTS_PACKAGE_ROOTos:linux",
        "CONSTRAINTS_PACKAGE_ROOTcpu:x86_64",
    ],
)

platform(
    name = "linux_arm64",
    constraint_values = [
        "CONSTRAINTS_PACKAGE_ROOTos:linux",
        "CONSTRAINTS_PACKAGE_ROOTcpu:arm64",
    ],
)

platform(
    name = "macos_x86_64",
    constraint_values = [
        "CONSTRAINTS_PACKAGE_ROOTos:macos",
        "CONSTRAINTS_PACKAGE_ROOTcpu:x86_64",
    ],
)

platform(
    name = "macos_arm64",
    constraint_values = [
        "CONSTRAINTS_PACKAGE_ROOTos:macos",
        "CONSTRAINTS_PACKAGE_ROOTcpu:arm64",
    ],
)

my_rule(
    name = "a",
    exec_group_compatible_with = {
        "exec1": [
            "CONSTRAINTS_PACKAGE_ROOTos:linux",
            "CONSTRAINTS_PACKAGE_ROOTcpu:x86_64",
        ],
        "exec2": [
            "CONSTRAINTS_PACKAGE_ROOTos:linux",
            "CONSTRAINTS_PACKAGE_ROOTcpu:arm64",
        ],
        "exec3": [
            "CONSTRAINTS_PACKAGE_ROOTos:macos",
            "CONSTRAINTS_PACKAGE_ROOTcpu:x86_64",
        ],
        "exec4": [
            "CONSTRAINTS_PACKAGE_ROOTos:macos",
            "CONSTRAINTS_PACKAGE_ROOTcpu:arm64",
        ],
    },
)
"#
        .replace("CONSTRAINTS_PACKAGE_ROOT", CONSTRAINTS_PACKAGE_ROOT)],
    );
    t.use_configuration(&["--extra_execution_platforms=//test:linux_x86_64,//test:linux_arm64,//test:macos_x86_64,//test:macos_arm64"]);
    let target = configured_target(&mut t, "//test:a");
    let action1 = get_generating_action(&mut t, &target, "test/a1");
    assert_eq!(
        execution_platform(&action1),
        parse_label("//test:linux_x86_64")
    );
    let action2 = get_generating_action(&mut t, &target, "test/a2");
    assert_eq!(
        execution_platform(&action2),
        parse_label("//test:linux_arm64")
    );
    let action3 = get_generating_action(&mut t, &target, "test/a3");
    assert_eq!(
        execution_platform(&action3),
        parse_label("//test:macos_x86_64")
    );
    let action4 = get_generating_action(&mut t, &target, "test/a4");
    assert_eq!(
        execution_platform(&action4),
        parse_label("//test:macos_arm64")
    );
}
