//! Port of `src/test/java/com/google/devtools/build/lib/rules/java/JavaTestUtil.java`: helpers
//! for the Java rule tests (the mock `java_toolchain` package and a target platform).

use blaze_actions::ActionRef;
use blaze_actions::actions::action::CommandAction;
use blaze_actions::analysis::actions::spawn_action::SpawnAction;
use blaze_actions::analysis::actions::template_expansion_action::TemplateExpansionAction;
use blaze_analysis::platform::{ConstraintSettingInfo, ConstraintValueInfo};
use blaze_analysis::rule::rule_context::RuleContext;
use blaze_cmdline::Label;

use crate::testing::mock_cc_support::BazelMockCcSupport;
use crate::testing::mock_tools_config::MockToolsConfig;
use crate::testing::scratch::Scratch;

/// `TestConstants.TOOLS_REPOSITORY` (`RepositoryName.BAZEL_TOOLS`, printed with its `@`).
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestConstants.java:119 TestConstants.TOOLS_REPOSITORY
const TOOLS_REPOSITORY: &str = "@bazel_tools";

// Java: src/test/java/com/google/devtools/build/lib/testutil/TestConstants.java:173 TestConstants.CONSTRAINTS_PACKAGE_ROOT
const CONSTRAINTS_PACKAGE_ROOT: &str = "@platforms//";

/// Writes BUILD file for java toolchain to scratch.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaTestUtil.java:38 JavaTestUtil.writeBuildFileForJavaToolchain
pub fn write_build_file_for_java_toolchain(scratch: &Scratch) {
    scratch.file("java/com/google/test/turbine_canary_deploy.jar", &[]);
    scratch.file("java/com/google/test/turbine_graal", &[]);
    scratch.file("java/com/google/test/tzdata.jar", &[]);
    let toolchain_type =
        format!("    toolchain_type = '{TOOLS_REPOSITORY}//tools/jdk:toolchain_type',");
    scratch.overwrite_file(
        "java/com/google/test/BUILD",
        &[
            "load('@rules_java//java:defs.bzl', 'java_runtime', 'java_toolchain')",
            "java_toolchain(name = 'toolchain',",
            "    source_version = '6',",
            "    target_version = '6',",
            "    bootclasspath = ['rt.jar'],",
            "    xlint = ['toto'],",
            "    javacopts =['-Xmaxerrs 500'],",
            "    compatible_javacopts = {",
            "        'appengine': ['-XDappengineCompatible'],",
            "        'android': ['-XDandroidCompatible'],",
            "    },",
            "    tools = [':javac_canary.jar'],",
            "    javabuilder = [':JavaBuilder_deploy.jar'],",
            "    jacocorunner = ':jacocorunner.jar',",
            "    header_compiler = [':turbine_canary_deploy.jar'],",
            "    header_compiler_direct = [':turbine_graal'],",
            "    singlejar = ['singlejar'],",
            "    ijar = ['ijar'],",
            "    genclass = ['GenClass_deploy.jar'],",
            "    timezone_data = 'tzdata.jar',",
            "    java_runtime = ':jvm-k8'",
            ")",
            "java_runtime(",
            "    name = 'jvm-k8',",
            "    srcs = [",
            "        'k8/a', ",
            "        'k8/b',",
            "    ], ",
            "    java_home = 'k8',",
            ")",
            "toolchain(",
            "    name = 'java_toolchain',",
            "    toolchain = ':toolchain',",
            &toolchain_type,
            ")",
        ],
    );
}

/// Writes `<package_path>/BUILD` with a platform `platform` of the given OS and CPU constraints,
/// and sets up the mock C++ toolchain config for `cpu`.
///
/// PORT: Java takes the `AnalysisMock` and calls `analysisMock.ccSupport()`; the Bazel mock's
/// C++ support is `BazelMockCcSupport` (`BazelAnalysisMock.ccSupport`), called directly here as
/// the harness's other callers of `setupCcToolchainConfigForCpu` do.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaTestUtil.java:82 JavaTestUtil.setupPlatform
pub fn setup_platform(
    mock_tools_config: &MockToolsConfig,
    scratch: &Scratch,
    package_path: &str,
    platform: &str,
    os: &str,
    cpu: &str,
) {
    let name = format!("  name = '{platform}',");
    let os_constraint = format!("    '{CONSTRAINTS_PACKAGE_ROOT}os:{os}',");
    let cpu_constraint = format!("    '{CONSTRAINTS_PACKAGE_ROOT}cpu:{cpu}',");
    scratch.overwrite_file(
        &format!("{package_path}/BUILD"),
        &[
            "platform(",
            &name,
            "  constraint_values = [",
            &os_constraint,
            &cpu_constraint,
            "  ]",
            ")",
        ],
    );
    BazelMockCcSupport.setup_cc_toolchain_config_for_cpu(mock_tools_config, &[cpu]);
}

/// The JVM flags of a `java_binary` executable: the tab-separated `jvm_flags=` arguments of the
/// launcher's `SpawnAction` on Windows, else the `%jvm_flags%` substitution of the stub template.
// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaTestUtil.java:103 JavaTestUtil.getJvmFlagsForJavaBinaryExecutable
pub fn get_jvm_flags_for_java_binary_executable(
    rule_context: &RuleContext,
    action: &ActionRef,
) -> String {
    if rule_context.target_platform_has_constraint(&get_windows_constraint_value()) {
        let spawn_action = action
            .as_any()
            .downcast_ref::<SpawnAction>()
            .expect("ClassCastException: not a SpawnAction");
        spawn_action
            .get_arguments()
            .unwrap_or_else(|e| panic!("{e:?}"))
            .iter()
            .filter(|a| a.starts_with("jvm_flags="))
            .flat_map(|a| a["jvm_flags=".len()..].split('\t').map(str::to_owned))
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        let template_action = action
            .as_any()
            .downcast_ref::<TemplateExpansionAction>()
            .expect("ClassCastException: not a TemplateExpansionAction");
        // Java: MoreCollectors.onlyElement().
        let mut matching = template_action
            .get_substitutions()
            .iter()
            .filter(|s| s.get_key() == "%jvm_flags%");
        let only = matching
            .next()
            .unwrap_or_else(|| panic!("java.util.NoSuchElementException"));
        if matching.next().is_some() {
            panic!("java.lang.IllegalArgumentException: expected one element but was: <...>");
        }
        only.get_value()
            .unwrap_or_else(|e| panic!("net.starlark.java.eval.EvalException: {e}"))
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/java/JavaTestUtil.java:120 JavaTestUtil.getWindowsConstraintValue
fn get_windows_constraint_value() -> ConstraintValueInfo {
    let os_constraints_package = format!("{CONSTRAINTS_PACKAGE_ROOT}os");
    ConstraintValueInfo::create(
        ConstraintSettingInfo::create(
            Label::create(&os_constraints_package, "os").unwrap_or_else(|e| panic!("{e}")),
        ),
        Label::create(&os_constraints_package, "windows").unwrap_or_else(|e| panic!("{e}")),
    )
}
