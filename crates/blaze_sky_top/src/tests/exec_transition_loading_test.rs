//! Not a Java test: the provider of the Starlark exec transition comes from the BZL_LOAD value of
//! each request (StarlarkExecTransitionLoader.java:93 and :113: Java keeps no memo of providers),
//! so two analyses in one process with different builtins (`--experimental_builtins_bzl_path`)
//! apply their own exec transitions, and one analysis applies one transition to every exec
//! dependency.

use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configured_target_key::ConfiguredTargetKey;
use blaze_optdefs::fragment::core_options::CoreOptions;
use blaze_options::OptionScalar;
use blaze_skyframe::SkyKey;

use crate::testing::BuildViewTestCase;
use crate::testing::build_view_test_case::parse_label;

/// `test/BUILD`: two targets, each with one exec dependency.
fn write_targets(t: &BuildViewTestCase) {
    t.scratch.file(
        "test/lib.bzl",
        &[r#"my_rule = rule(
    implementation = lambda ctx: [],
    attrs = {"exec_deps": attr.label_list(cfg = "exec")},
)
"#],
    );
    t.scratch.file(
        "test/BUILD",
        &[r#"load(":lib.bzl", "my_rule")
my_rule(name = "a", exec_deps = [":child_a"])
my_rule(name = "b", exec_deps = [":child_b"])
my_rule(name = "child_a")
my_rule(name = "child_b")
"#],
    );
}

/// The configured target of the dependency `label` of `target` (its node's direct deps).
fn direct_prerequisite(
    t: &mut BuildViewTestCase,
    target: &ConfiguredTarget,
    label: &str,
) -> ConfiguredTarget {
    let label = parse_label(label);
    let key = SkyKey::new(
        ConfiguredTargetKey::builder()
            .set_label(target.get_label())
            .set_configuration_key(target.get_configuration_key())
            .build(),
    );
    let graph = t.skyframe_executor().get_walkable_graph();
    for dep in graph.get_direct_deps(&key) {
        let Some(dep_key) = dep.downcast::<ConfiguredTargetKey>() else {
            continue;
        };
        if dep_key.get_label() != &label {
            continue;
        }
        let value = crate::skyframe_executor::get_configured_target_value(&*graph, &dep)
            .expect("the dependency's value");
        return value.get_configured_target().clone();
    }
    panic!("no dependency {label:?}");
}

/// The `--compilation_mode` of the exec dependency `child` of `parent`.
fn exec_dep_compilation_mode(t: &mut BuildViewTestCase, parent: &str, child: &str) -> String {
    let parent = t.get_configured_target(parent).expect("the parent");
    let child = direct_prerequisite(t, &parent, child);
    let configuration = t.get_configuration(&child).expect("configuration");
    assert!(configuration.is_exec_configuration());
    configuration
        .get_options()
        .get::<CoreOptions>()
        .expect("NullPointerException: no CoreOptions")
        .compilation_mode
        .java_to_string()
}

#[test]
fn exec_transition_provider_follows_the_builtins_of_each_analysis() {
    // The default builtins: the exec transition sets --compilation_mode from
    // --host_compilation_mode (opt).
    let mut first = BuildViewTestCase::new();
    write_targets(&first);
    assert_eq!(
        exec_dep_compilation_mode(&mut first, "//test:a", "//test:child_a"),
        "opt"
    );
    assert_eq!(
        exec_dep_compilation_mode(&mut first, "//test:b", "//test:child_b"),
        "opt"
    );
    drop(first);

    // Other builtins in the same process, under the same --experimental_exec_config string.
    let mut second = BuildViewTestCase::new();
    second.set_build_language_options(&["--experimental_builtins_bzl_path=tools/builtins_staging"]);
    second.scratch.file(
        "tools/builtins_staging/exports.bzl",
        &["exported_toplevels = {}\nexported_rules = {}\nexported_to_java = {}\n"],
    );
    second.scratch.file(
        "tools/builtins_staging/common/builtin_exec_platforms.bzl",
        &[
            "_IS_EXEC = \"//command_line_option:is exec configuration\"",
            "_MODE = \"//command_line_option:compilation_mode\"",
            "bazel_exec_transition = _builtins.toplevel.exec_transition(",
            "    implementation = lambda settings, attr: {_IS_EXEC: True, _MODE: \"dbg\"},",
            "    inputs = [],",
            "    outputs = [_IS_EXEC, _MODE],",
            ")",
        ],
    );
    write_targets(&second);
    assert_eq!(
        exec_dep_compilation_mode(&mut second, "//test:a", "//test:child_a"),
        "dbg"
    );
    assert_eq!(
        exec_dep_compilation_mode(&mut second, "//test:b", "//test:child_b"),
        "dbg"
    );
}
