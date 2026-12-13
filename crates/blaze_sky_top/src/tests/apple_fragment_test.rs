//! Port of `src/test/java/com/google/devtools/build/lib/rules/apple/AppleFragmentTest.java`
//! (the Starlark interface of the Apple fragment).

use blaze_starlark::structs::StarlarkInfo;

use crate::testing::BuildViewTestCase;
use crate::testing::analysis_mock::CONSTRAINTS_PACKAGE_ROOT;

/// The `@Before` method `setup`.
// Java: src/test/java/com/google/devtools/build/lib/rules/apple/AppleFragmentTest.java:37 AppleFragmentTest.setup
fn set_up() -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "rules.bzl",
        &[
            "MyInfo = provider()",
            "",
            "def _my_binary_impl(ctx):",
            "    out = ctx.actions.declare_file(ctx.label.name)",
            "    ctx.actions.write(out, \"\")",
            "    return [",
            "        DefaultInfo(executable = out),",
            "        MyInfo(",
            "            exec_cpu = ctx.fragments.apple.single_arch_cpu,",
            "        ),",
            "    ]",
            "",
            "my_binary = rule(",
            "    fragments = [\"apple\"],",
            "    implementation = _my_binary_impl,",
            ")",
            "",
            "def _my_rule_impl(ctx):",
            "    return ctx.attr._tool[MyInfo]",
            "",
            "my_rule = rule(",
            "    _my_rule_impl,",
            "    attrs = {",
            "        \"_tool\": attr.label(",
            "            cfg = \"exec\",",
            "            executable = True,",
            "            default = (\"//:bin\"),",
            "        ),",
            "    },",
            ")",
        ],
    );
    let cpu = format!("        '{CONSTRAINTS_PACKAGE_ROOT}cpu:aarch64',");
    let os = format!("        '{CONSTRAINTS_PACKAGE_ROOT}os:osx',");
    t.scratch.file(
        "BUILD",
        &[
            "load(':rules.bzl', 'my_binary', 'my_rule')",
            "my_binary(name = 'bin')",
            "my_rule(name = 'a')",
            "platform(",
            "    name = 'macos_arm64',",
            "    constraint_values = [",
            &cpu,
            &os,
            "    ],",
            ")",
        ],
    );
    // Java writes "/workspace/platform_mappings": `/workspace` is the test's root directory.
    t.scratch.file(
        "platform_mappings",
        &["platforms:", "  //:macos_arm64", "    --macos_cpus=arm64"],
    );
    // invalidatePackages(false)
    t.invalidate_packages();
    t
}

// Java: src/test/java/com/google/devtools/build/lib/rules/apple/AppleFragmentTest.java:95 AppleFragmentTest.appleFragmentSingleArchCpuOnExtraExecPlatform
#[test]
fn apple_fragment_single_arch_cpu_on_extra_exec_platform() {
    let mut t = set_up();
    // Test that ctx.fragments.apple.single_arch_cpu returns the execution
    // platform's cpu in a tool's rule context.
    t.use_configuration(&["--extra_execution_platforms=//:macos_arm64"]);
    let configured_target = t
        .get_configured_target("//:a")
        .expect("the configured target");
    let my_info =
        BuildViewTestCase::get_starlark_provider(&configured_target, "//:rules.bzl", "MyInfo")
            .expect("NullPointerException: no MyInfo");
    let my_info =
        StarlarkInfo::from_value(my_info.value()).expect("ClassCastException: StructImpl");
    let exec_cpu = my_info.get_field("exec_cpu").expect("exec_cpu");
    assert_eq!(exec_cpu.unpack_str(), Some("arm64"));
}
