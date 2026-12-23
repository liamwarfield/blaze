//! Port of `src/test/java/com/google/devtools/build/lib/bazel/rules/java/JavaConfiguredTargetsTest.java`,
//! and an oracle test of the other branch of `BaseRuleClasses.EmptyRuleConfiguredTargetFactory`.
//!
//! The Java class is parameterized over three target platforms (linux-default, windows-default,
//! darwin-x86); the parameter is read only by its `useConfiguration` override
//! (`JavaTestUtil.setupPlatform`). A test that does not call `useConfiguration` runs once here
//! (the three Java runs are the same). A test that calls it is one Rust test per value, named
//! after the Java method with the value's name as a suffix (`_linux`, `_windows`, `_darwin`).

use blaze_actions::Artifact;
use blaze_actions::actions::action::CommandAction;
use blaze_actions::analysis::actions::spawn_action::SpawnAction;

use crate::testing::java_test_util::{get_jvm_flags_for_java_binary_executable, setup_platform};
use crate::testing::{BuildViewTestCase, get_executable};

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/java/JavaConfiguredTargetsTest.java:39 JavaConfiguredTargetsTest.PLATFORMS_PACKAGE_PATH
const PLATFORMS_PACKAGE_PATH: &str = "my/java/platforms";

/// `TestConstants.TOOLS_REPOSITORY` (`RepositoryName.BAZEL_TOOLS`, printed with its `@`).
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestConstants.java:119 TestConstants.TOOLS_REPOSITORY
const TOOLS_REPOSITORY: &str = "@bazel_tools";

/// One value of the class's `@Parameters` (`targetPlatform`, `targetOs`, `targetCpu`).
struct TargetPlatform {
    platform: &'static str,
    os: &'static str,
    cpu: &'static str,
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/java/JavaConfiguredTargetsTest.java:50 JavaConfiguredTargetsTest.platformParameters
const LINUX: TargetPlatform = TargetPlatform {
    platform: "linux-default",
    os: "linux",
    cpu: "x86_64",
};
const WINDOWS: TargetPlatform = TargetPlatform {
    platform: "windows-default",
    os: "windows",
    cpu: "x86_64",
};
const DARWIN: TargetPlatform = TargetPlatform {
    platform: "darwin-x86",
    os: "macos",
    cpu: "x86_64",
};

/// The class's `useConfiguration` override: the target platform set up, then given as
/// `--platforms` and `--extra_execution_platforms` after the given flags.
// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/java/JavaConfiguredTargetsTest.java:59 JavaConfiguredTargetsTest.useConfiguration
fn use_configuration(t: &mut BuildViewTestCase, target: &TargetPlatform, args: &[&str]) {
    setup_platform(
        &t.mock_tools_config,
        &t.scratch,
        PLATFORMS_PACKAGE_PATH,
        target.platform,
        target.os,
        target.cpu,
    );
    let platforms = format!("--platforms=//{PLATFORMS_PACKAGE_PATH}:{}", target.platform);
    let extra_execution_platforms = format!(
        "--extra_execution_platforms=//{PLATFORMS_PACKAGE_PATH}:{}",
        target.platform
    );
    let mut all: Vec<&str> = args.to_vec();
    all.push(&platforms);
    all.push(&extra_execution_platforms);
    t.use_configuration(&all);
}

/// `getGeneratingSpawnActionArgs(artifact)`: the arguments of `(SpawnAction)
/// getGeneratingAction(artifact)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1058 BuildViewTestCase.getGeneratingSpawnActionArgs
fn get_generating_spawn_action_args(t: &mut BuildViewTestCase, artifact: &Artifact) -> Vec<String> {
    let action = t
        .get_generating_action(artifact)
        .unwrap_or_else(|| panic!("NullPointerException: no generating action for {artifact:?}"));
    action
        .as_any()
        .downcast_ref::<SpawnAction>()
        .expect("ClassCastException: not a SpawnAction")
        .get_arguments()
        .unwrap_or_else(|e| panic!("{e}"))
}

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
fn test_resource_strip_prefix() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_binary")
java_binary(
    name = "bin",
    srcs = ["Foo.java"],
    main_class = "Foo",
    resource_strip_prefix = "a/path/to/strip",
    resources = ["path/to/strip/bar.props"],
)
"#],
    );

    let target = t.get_configured_target("//a:bin");

    assert!(target.is_some(), "expected a configured target for //a:bin");
    let target = target.unwrap();
    let bin_jar = t.get_bin_artifact("bin.jar", &target);
    let resource_jar_args = get_generating_spawn_action_args(&mut t, &bin_jar).join(" ");
    assert!(
        resource_jar_args.contains("--resources a/path/to/strip/bar.props:bar.props"),
        "{resource_jar_args}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/java/JavaConfiguredTargetsTest.java:104 JavaConfiguredTargetsTest.javaTestSetsSecurityManagerPropertyOnVersion17
fn java_test_sets_security_manager_property_on_version17(target: &TargetPlatform) {
    let mut t = BuildViewTestCase::new();
    let toolchain_type_line =
        format!("    toolchain_type = '{TOOLS_REPOSITORY}//tools/jdk:runtime_toolchain_type',");
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_java//java:defs.bzl', 'java_test', 'java_runtime')",
            "java_runtime(",
            "    name = 'jvm',",
            "    java = 'java_home/bin/java',",
            "    version = 17,",
            ")",
            "toolchain(",
            "    name = 'java_runtime_toolchain',",
            "    toolchain = ':jvm',",
            &toolchain_type_line,
            ")",
            "java_test(",
            "    name = 'test',",
            "    srcs = ['FooTest.java'],",
            "    test_class = 'FooTest',",
            ")",
        ],
    );
    use_configuration(
        &mut t,
        target,
        &["--extra_toolchains=//a:java_runtime_toolchain"],
    );
    let ct = t
        .get_configured_target("//a:test")
        .expect("NullPointerException: no configured target //a:test");
    let rule_context = t.get_rule_context(&ct);
    let executable = get_executable(&ct).expect("NullPointerException: no executable");
    let action = t
        .get_generating_action(&executable)
        .expect("NullPointerException: no generating action for the executable");
    let jvm_flags = get_jvm_flags_for_java_binary_executable(&rule_context, &action);
    assert!(
        jvm_flags.contains("-Djava.security.manager=allow"),
        "{jvm_flags}"
    );
}

#[test]
fn java_test_sets_security_manager_property_on_version17_linux() {
    java_test_sets_security_manager_property_on_version17(&LINUX);
}

#[test]
fn java_test_sets_security_manager_property_on_version17_windows() {
    java_test_sets_security_manager_property_on_version17(&WINDOWS);
}

#[test]
fn java_test_sets_security_manager_property_on_version17_darwin() {
    java_test_sets_security_manager_property_on_version17(&DARWIN);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/java/JavaConfiguredTargetsTest.java:133 JavaConfiguredTargetsTest.javaTestInvalidTestClassAtRootPackage
#[test]
fn java_test_invalid_test_class_at_root_package() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_test")
java_test(name = 'some_test', srcs = ['SomeTest.java'])
"#],
    );
    t.invalidate_packages();

    let error = assert_fail_fast(&mut t, "//:some_test");

    assert!(error.contains("cannot determine test class"), "{error}");
}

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
