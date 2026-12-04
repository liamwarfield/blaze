//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/RuleContextTest.java` (a
//! `ToolchainTestCase`).
//!
//! PORT (mock rule): `mock_toolchain_rule` is a native `MockRule` of Java's
//! `TestRuleClassProvider` (`MockToolchainRule`: requires the `PlatformConfiguration` fragment and
//! the toolchain type `//toolchain:test_toolchain`). Blaze's fixture uses Bazel's rule class
//! provider, so it is a Starlark rule with the same toolchain type, loaded by the BUILD prelude
//! (`//tools/build_rules:prelude_bazel`) so that `x/BUILD` uses it as Java's does. The test
//! reads only the rule context's resolved toolchains, which do not depend on the rule's kind.

use crate::tests::toolchain_test_case::{ToolchainTestCase, assert_has_toolchain_type, label};

/// The Starlark `mock_toolchain_rule` (see the module comment).
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:212 TestRuleClassProvider.MockToolchainRule
fn use_mock_toolchain_rule(t: &ToolchainTestCase) {
    t.scratch.overwrite_file("mock_rules/BUILD", &[]);
    t.scratch.overwrite_file(
        "mock_rules/mock_toolchain_rule.bzl",
        &[
            "def _impl(ctx):",
            "  return",
            "mock_toolchain_rule = rule(",
            "  implementation = _impl,",
            "  fragments = ['platform'],",
            "  toolchains = ['//toolchain:test_toolchain'],",
            ")",
        ],
    );
    t.scratch.overwrite_file("tools/build_rules/BUILD", &[]);
    t.scratch.overwrite_file(
        "tools/build_rules/prelude_bazel",
        &["load('@@//mock_rules:mock_toolchain_rule.bzl', 'mock_toolchain_rule')"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RuleContextTest.java:32 RuleContextTest.testToolchains
#[test]
fn test_toolchains() {
    let mut t = ToolchainTestCase::new();
    use_mock_toolchain_rule(&t);
    // mockToolsConfig.create("x/BUILD", ...): the workspace's x/BUILD.
    t.scratch
        .file("x/BUILD", &["mock_toolchain_rule(name='x')"]);
    t.use_configuration(&[
        "--host_platform=//platforms:linux",
        "--platforms=//platforms:mac",
    ]);
    let ct = t.get_configured_target("//x").expect("configured target");
    let rule_context = t.get_rule_context(&ct);
    let toolchain_context = rule_context
        .get_toolchain_context()
        .expect("getToolchainContext");
    {
        use blaze_analysis::toolchains::ToolchainContext;
        assert!(
            toolchain_context
                .resolved_toolchain_labels()
                .contains(&label("//toolchain:toolchain_1_impl")),
            "{:?}",
            toolchain_context.resolved_toolchain_labels()
        );
    }
    assert_has_toolchain_type(toolchain_context, &label("//toolchain:test_toolchain"));
    let toolchain = rule_context
        .get_toolchain_info(&label("//toolchain:test_toolchain"))
        .expect("ToolchainInfo");
    let info =
        blaze_analysis::platform::toolchain_info::ToolchainInfo::from_value(toolchain.value())
            .expect("ClassCastException: ToolchainInfo");
    assert_eq!(
        info.get_value("data").and_then(|v| v.unpack_str()),
        Some("foo")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RuleContextTest.java:46 RuleContextTest.testTargetPlatformHasConstraint_mac
#[test]
fn test_target_platform_has_constraint_mac() {
    let mut t = ToolchainTestCase::new();
    t.scratch.file("a/BUILD", &["filegroup(name = 'a')"]);
    t.use_configuration(&["--platforms=//platforms:mac"]);
    let ct = t.get_configured_target("//a").expect("configured target");
    let rule_context = t.get_rule_context(&ct);
    assert!(rule_context.target_platform_has_constraint(&t.mac_constraint));
    assert!(!rule_context.target_platform_has_constraint(&t.linux_constraint));
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RuleContextTest.java:55 RuleContextTest.testTargetPlatformHasConstraint_linux
#[test]
fn test_target_platform_has_constraint_linux() {
    let mut t = ToolchainTestCase::new();
    t.scratch.file("a/BUILD", &["filegroup(name = 'a')"]);
    t.use_configuration(&["--platforms=//platforms:linux"]);
    let ct = t.get_configured_target("//a").expect("configured target");
    let rule_context = t.get_rule_context(&ct);
    assert!(!rule_context.target_platform_has_constraint(&t.mac_constraint));
    assert!(rule_context.target_platform_has_constraint(&t.linux_constraint));
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RuleContextTest.java:64 RuleContextTest.testTestonlyToolchain_allowed
#[test]
fn test_testonly_toolchain_allowed() {
    let mut t = ToolchainTestCase::new();
    create_testonly_toolchain(&mut t);
    t.scratch.file(
        "p0/BUILD",
        &[
            r#"load("//foo:rule_def.bzl", "foo_rule")"#,
            "",
            "foo_rule(",
            r#"    name = "p0","#,
            "    testonly = True,",
            ")",
        ],
    );
    // This should succeed.
    t.get_configured_target("//p0:p0");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RuleContextTest.java:82 RuleContextTest.testTestonlyToolchain_invalid
#[test]
fn test_testonly_toolchain_invalid() {
    let mut t = ToolchainTestCase::new();
    create_testonly_toolchain(&mut t);
    t.check_error(
        "p0",
        "p0",
        // error:
        "non-test target '//p0:p0' depends on testonly target",
        // build file:
        &[
            "load('//foo:rule_def.bzl', 'foo_rule')",
            "foo_rule(",
            "    name = 'p0',",
            "    testonly = False,", // False is the default, we set it here for clarity.
            ")",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RuleContextTest.java:98 RuleContextTest.createTestonlyToolchain
fn create_testonly_toolchain(t: &mut ToolchainTestCase) {
    // Define a custom rule with a testonly toolchain.
    t.scratch.file(
        "foo/toolchain_def.bzl",
        &[
            "def _impl(ctx):",
            "    return [platform_common.ToolchainInfo()]",
            "",
            "foo_toolchain = rule(",
            "    implementation = _impl,",
            "    attrs = {},",
            ")",
        ],
    );
    t.scratch.file(
        "foo/rule_def.bzl",
        &[
            "def _impl(ctx):",
            "    pass",
            "",
            "foo_rule = rule(",
            "    implementation = _impl,",
            r#"    toolchains = ["//foo:toolchain_type"],"#,
            ")",
        ],
    );
    t.scratch
        .file("foo/BUILD", &["toolchain_type(name = 'toolchain_type')"]);
    // Create an instance of the toolchain.
    t.scratch.file(
        "bar/BUILD",
        &[
            r#"load("//foo:toolchain_def.bzl", "foo_toolchain")"#,
            "",
            "toolchain(",
            r#"    name = "foo_toolchain_impl","#,
            r#"    toolchain = ":foo_toolchain_def","#,
            r#"    toolchain_type = "//foo:toolchain_type","#,
            ")",
            "",
            "foo_toolchain(",
            r#"    name = "foo_toolchain_def","#,
            "    testonly = True,",
            ")",
        ],
    );
    t.use_configuration(&["--extra_toolchains=//bar:all"]);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RuleContextTest.java:145 RuleContextTest.testToolchainTypeVisibilityIsEnforced
#[test]
fn test_toolchain_type_visibility_is_enforced() {
    let mut t = ToolchainTestCase::new();
    t.scratch.file(
        "private/BUILD",
        &[
            "toolchain_type(",
            "    name = 'private_toolchain_type',",
            "    visibility = ['//private:__pkg__'],",
            ")",
        ],
    );
    t.check_error(
        "other_pkg",
        "my_toolchain",
        "target '//private:private_toolchain_type' is not visible from\n\
         target '//other_pkg:my_toolchain'",
        &[
            "toolchain(",
            "    name = 'my_toolchain',",
            "    toolchain_type = '//private:private_toolchain_type',",
            "    toolchain = ':impl',",
            ")",
            "filegroup(name = 'impl')",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RuleContextTest.java:169 RuleContextTest.testPrivateToolchainImplementationCanResolveAnywhere
#[test]
fn test_private_toolchain_implementation_can_resolve_anywhere() {
    let mut t = ToolchainTestCase::new();
    t.scratch.file(
        "private/BUILD",
        &[
            "load('//private:toolchain_def.bzl', 'foo_toolchain')",
            "toolchain_type(name = 'type', visibility = ['//visibility:public'])",
            "foo_toolchain(name = 'impl', visibility = ['//visibility:private'])",
            "toolchain(name = 'toolchain',",
            "    toolchain_type = ':type',",
            "    toolchain = ':impl',",
            "    visibility = ['//visibility:public'],",
            ")",
        ],
    );
    t.scratch.file(
        "private/toolchain_def.bzl",
        &[
            "def _impl(ctx):",
            "    return [platform_common.ToolchainInfo()]",
            "foo_toolchain = rule(",
            "    implementation = _impl,",
            "    attrs = {},",
            ")",
        ],
    );
    t.scratch.file(
        "other_pkg/rule.bzl",
        &[
            "def _impl(ctx):",
            "    return []",
            "my_rule = rule(",
            "    implementation = _impl,",
            "    toolchains = ['//private:type'],",
            ")",
        ],
    );
    t.scratch.file(
        "other_pkg/BUILD",
        &["load(':rule.bzl', 'my_rule')", "my_rule(name = 'target')"],
    );
    t.use_configuration(&["--extra_toolchains=//private:toolchain"]);
    // getConfiguredTarget with the fail-fast handler: no error.
    t.get_configured_target("//other_pkg:target");
}
