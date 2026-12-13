//! Port of `src/test/java/com/google/devtools/build/lib/bazel/rules/java/JavaConfiguredTargetsTest.java`,
//! and an oracle test of the other branch of `BaseRuleClasses.EmptyRuleConfiguredTargetFactory`.
//!
//! PORT: the Java class is parameterized over three target platforms (linux-default,
//! windows-default, darwin-x86) through its `useConfiguration` override
//! (`JavaTestUtil.setupPlatform`); the harness has no such setup, so each test runs once in the
//! default configuration. The two ported tests assert a rule error that does not depend on the
//! platform.

use crate::testing::BuildViewTestCase;

/// `assertThrows(AssertionError.class, () -> getConfiguredTarget(label))`: the fail-fast
/// handler's message.
fn assert_fail_fast(t: &mut BuildViewTestCase, label: &str) -> String {
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        t.get_configured_target(label);
    }))
    .expect_err("expected an AssertionError (an error event with the fail-fast handler)");
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/java/JavaConfiguredTargetsTest.java:81 JavaConfiguredTargetsTest.testResourceStripPrefix
#[test]
#[ignore = "not ported yet: java_binary analysis through @rules_java (getGeneratingSpawnActionArgs of the resource jar)"]
fn test_resource_strip_prefix() {}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/java/JavaConfiguredTargetsTest.java:104 JavaConfiguredTargetsTest.javaTestSetsSecurityManagerPropertyOnVersion17
#[test]
#[ignore = "not ported yet: JavaTestUtil.getJvmFlagsForJavaBinaryExecutable (java_test launcher flags)"]
fn java_test_sets_security_manager_property_on_version17() {}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/java/JavaConfiguredTargetsTest.java:133 JavaConfiguredTargetsTest.javaTestInvalidTestClassAtRootPackage
#[test]
#[ignore = "not ported yet: java_test analysis through @rules_java (the test class check)"]
fn java_test_invalid_test_class_at_root_package() {}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/java/JavaConfiguredTargetsTest.java:149 JavaConfiguredTargetsTest.nativeJavaRuleReportsMissingLoad
#[test]
fn native_java_rule_reports_missing_load() {
    let mut t = BuildViewTestCase::new();
    t.scratch
        .file("foo/BUILD", &["java_library(name = 'foo')\n"]);

    let error = assert_fail_fast(&mut t, "//foo");

    let expected = "The java_library rule has been removed, add the following to your \
                    BUILD/bzl file:\n\nload(\"@rules_java//java:java_library.bzl\", \
                    \"java_library\")\n";
    assert!(error.contains(expected), "{error}");
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/java/JavaConfiguredTargetsTest.java:169 JavaConfiguredTargetsTest.nativeJavaToolchainRuleReportsMissingLoad
#[test]
fn native_java_toolchain_rule_reports_missing_load() {
    let mut t = BuildViewTestCase::new();
    t.scratch
        .file("foo/BUILD", &["java_toolchain(name = 'foo')\n"]);

    let error = assert_fail_fast(&mut t, "//foo");

    let expected = "The java_toolchain rule has been removed, add the following to your \
                    BUILD/bzl file:\n\nload(\"@rules_java//java/toolchains:java_toolchain.bzl\", \
                    \"java_toolchain\")\n";
    assert!(error.contains(expected), "{error}");
}

/// The branch of `EmptyRuleConfiguredTargetFactory.create` for a rule class without
/// `$bzl_load_label`. Bazel's builtins replace every such rule (cc_*, objc_*) in BUILD files with
/// a loading-time `fail()` (`exported_rules` of builtins_bzl/bazel/exports.bzl), so the native rule
/// is reached only with other builtins: here `--experimental_builtins_bzl_path` names a builtins
/// root whose `exports.bzl` exports nothing (plus the exec transition the configuration needs).
/// Oracle (Bazel 9.3.2 with the pinned builtins_bzl minus "cc_library" in `_REMOVED_RULES`,
/// ~/.cache/blaze/work/debugger-fix/probe-pa/a5c.txt):
/// `ERROR: <ws>/a5c/BUILD:1:11: in cc_library rule //a5c:c: Rule 'cc_library' is unimplemented.`
// PORT: no Java counterpart (an oracle test).
// Java: com/google/devtools/build/lib/analysis/BaseRuleClasses.java:496 BaseRuleClasses.EmptyRuleConfiguredTargetFactory.create
#[test]
fn native_rule_without_bzl_load_label_reports_unimplemented() {
    let mut t = BuildViewTestCase::new();
    t.set_build_language_options(&["--experimental_builtins_bzl_path=tools/builtins_staging"]);
    t.scratch.file(
        "tools/builtins_staging/exports.bzl",
        &["exported_toplevels = {}\nexported_rules = {}\nexported_to_java = {}\n"],
    );
    // The exec transition `--experimental_exec_config` names by default
    // (`@_builtins//:common/builtin_exec_platforms.bzl%bazel_exec_transition`); this one only
    // marks the exec configuration (as `_core_options` of the real one does), which is enough for
    // a target without dependencies.
    t.scratch.file(
        "tools/builtins_staging/common/builtin_exec_platforms.bzl",
        &[
            "_IS_EXEC = \"//command_line_option:is exec configuration\"",
            "bazel_exec_transition = _builtins.toplevel.exec_transition(",
            "    implementation = lambda settings, attr: {_IS_EXEC: True},",
            "    inputs = [],",
            "    outputs = [_IS_EXEC],",
            ")",
        ],
    );
    t.scratch.file("a5c/BUILD", &["cc_library(name = \"c\")\n"]);

    let event = t.check_error_for_label(
        "//a5c:c",
        "in cc_library rule //a5c:c: Rule 'cc_library' is unimplemented.",
    );
    assert_eq!(
        event.get_message(),
        "in cc_library rule //a5c:c: Rule 'cc_library' is unimplemented."
    );
}
