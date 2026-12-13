//! Port of `src/test/java/com/google/devtools/build/lib/rules/test/StarlarkTestingModuleTest.java`
//! (Starlark interaction with testing support; a `BuildViewTestCase`).

use blaze_analysis::configuredtargets::get_info;
use blaze_analysis::info::downcast_info;
use blaze_analysis::providers::run_environment_info::RunEnvironmentInfo;
use blaze_analysis::test::execution_info::{EXECUTION_INFO, ExecutionInfo};
use blaze_analysis::test::test_provider::TestProvider;
use blaze_analysis::test::test_runner_action::TestRunnerAction;
use blaze_packages::starlark_defs::builtin_providers::RUN_ENVIRONMENT_INFO;

use crate::testing::BuildViewTestCase;

/// The `examples/rule/BUILD`, `examples/rule/apple_rules.bzl` and `examples/apple_starlark/BUILD`
/// files every test writes; `bzl` is the body of `apple_rules.bzl`, `symbol` the rule it exports.
fn write_files(t: &mut BuildViewTestCase, bzl: &[&str], symbol: &str) {
    t.scratch.file("examples/rule/BUILD", &[]);
    t.scratch.file("examples/rule/apple_rules.bzl", bzl);
    let load = format!("load(\"//examples/rule:apple_rules.bzl\", \"{symbol}\")");
    let call = format!("{symbol}(");
    t.scratch.file(
        "examples/apple_starlark/BUILD",
        &[
            &load,
            "",
            "package(default_visibility = [\"//visibility:public\"])",
            "",
            &call,
            "    name = \"my_target\",",
            ")",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/test/StarlarkTestingModuleTest.java:33 StarlarkTestingModuleTest.testStarlarkRulePropagatesExecutionInfoProvider
#[test]
fn test_starlark_rule_propagates_execution_info_provider() {
    let mut t = BuildViewTestCase::new();
    write_files(
        &mut t,
        &[
            "def my_rule_impl(ctx):",
            "    exec_info = testing.ExecutionInfo({\"requires-darwin\": \"1\"})",
            "    return [exec_info]",
            "",
            "my_rule = rule(",
            "    implementation = my_rule_impl,",
            "    attrs = {},",
            ")",
        ],
        "my_rule",
    );

    let starlark_target = t
        .get_configured_target("//examples/apple_starlark:my_target")
        .expect("the configured target");
    let provider = get_info(&starlark_target, &EXECUTION_INFO.key()).expect("ExecutionInfo");
    let provider = downcast_info::<ExecutionInfo>(&provider).expect("ExecutionInfo");

    assert_eq!(
        provider
            .get_execution_info()
            .get("requires-darwin")
            .map(String::as_str),
        Some("1")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/test/StarlarkTestingModuleTest.java:66 StarlarkTestingModuleTest.testStarlarkRulePropagatesTestEnvironmentProvider
#[test]
fn test_starlark_rule_propagates_test_environment_provider() {
    let mut t = BuildViewTestCase::new();
    write_files(
        &mut t,
        &[
            "def my_rule_impl(ctx):",
            "    test_env = testing.TestEnvironment({\"XCODE_VERSION_OVERRIDE\": \"7.3.1\"})",
            "    return [test_env]",
            "",
            "my_rule = rule(",
            "    implementation = my_rule_impl,",
            "    attrs = {},",
            ")",
        ],
        "my_rule",
    );

    let starlark_target = t
        .get_configured_target("//examples/apple_starlark:my_target")
        .expect("the configured target");
    let provider =
        get_info(&starlark_target, &RUN_ENVIRONMENT_INFO.key()).expect("RunEnvironmentInfo");
    let provider = downcast_info::<RunEnvironmentInfo>(&provider).expect("RunEnvironmentInfo");

    assert_eq!(
        provider
            .get_environment()
            .get("XCODE_VERSION_OVERRIDE")
            .map(String::as_str),
        Some("7.3.1")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/test/StarlarkTestingModuleTest.java:99 StarlarkTestingModuleTest.testStarlarkRulePropagatesTestEnvironmentProviderWithInheritedEnv
#[test]
fn test_starlark_rule_propagates_test_environment_provider_with_inherited_env() {
    let mut t = BuildViewTestCase::new();
    write_files(
        &mut t,
        &[
            "def my_rule_impl(ctx):",
            "    test_env = testing.TestEnvironment(",
            "        {\"XCODE_VERSION_OVERRIDE\": \"7.3.1\"},",
            "        [",
            "            \"DEVELOPER_DIR\",",
            "            \"XCODE_VERSION_OVERRIDE\",",
            "        ],",
            "    )",
            "    return [test_env]",
            "",
            "my_rule = rule(",
            "    implementation = my_rule_impl,",
            "    attrs = {},",
            ")",
        ],
        "my_rule",
    );

    let starlark_target = t
        .get_configured_target("//examples/apple_starlark:my_target")
        .expect("the configured target");
    let provider =
        get_info(&starlark_target, &RUN_ENVIRONMENT_INFO.key()).expect("RunEnvironmentInfo");
    let provider = downcast_info::<RunEnvironmentInfo>(&provider).expect("RunEnvironmentInfo");

    assert_eq!(
        provider
            .get_environment()
            .get("XCODE_VERSION_OVERRIDE")
            .map(String::as_str),
        Some("7.3.1")
    );
    let inherited = provider.get_inherited_environment();
    assert!(
        inherited.iter().any(|e| e == "DEVELOPER_DIR"),
        "{inherited:?}"
    );
    assert!(
        inherited.iter().any(|e| e == "XCODE_VERSION_OVERRIDE"),
        "{inherited:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/test/StarlarkTestingModuleTest.java:141 StarlarkTestingModuleTest.testExecutionInfoProviderCanMarkTestAsLocal
#[test]
fn test_execution_info_provider_can_mark_test_as_local() {
    let mut t = BuildViewTestCase::new();
    write_files(
        &mut t,
        &[
            "def my_rule_test_impl(ctx):",
            "    exec_info = testing.ExecutionInfo({\"local\": \"\"})",
            "    ctx.actions.write(ctx.outputs.executable, \"\", True)",
            "    return [exec_info]",
            "",
            "my_rule_test = rule(",
            "    implementation = my_rule_test_impl,",
            "    test = True,",
            "    attrs = {},",
            ")",
        ],
        "my_rule_test",
    );

    let starlark_target = t
        .get_configured_target("//examples/apple_starlark:my_target")
        .expect("the configured target");
    let status = TestProvider::get_test_status_artifacts(&starlark_target)
        .into_iter()
        .next()
        .expect("a test status artifact");
    let action = t
        .get_generating_action(&status)
        .unwrap_or_else(|| panic!("no generating action of {status}"));
    let test_action = action
        .as_any()
        .downcast_ref::<TestRunnerAction>()
        .unwrap_or_else(|| {
            panic!(
                "ClassCastException: {} is not a TestRunnerAction",
                action.get_mnemonic()
            )
        });

    assert!(!test_action.get_test_properties().is_remotable());
}
