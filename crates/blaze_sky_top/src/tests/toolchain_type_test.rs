//! Port of `src/test/java/com/google/devtools/build/lib/rules/ToolchainTypeTest.java`.

// Java: src/test/java/com/google/devtools/build/lib/rules/ToolchainTypeTest.java:30 ToolchainTypeTest

use blaze_actions::actions::action::CommandAction;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_rules::cpp::cpp_compile_action::CppCompileAction;

use crate::testing::BuildViewTestCase;
use crate::testing::mock_cc_support::EMPTY_CC_TOOLCHAIN;
use crate::testing::scratch_attribute_writer::ScratchAttributeWriter;
use crate::testing::test_constants::TOOLS_REPOSITORY;

/// `(CppCompileAction) getGeneratingAction(getBinArtifact(path, target))`, then its
/// `getArguments()`.
fn compile_arguments(
    t: &mut BuildViewTestCase,
    path: &str,
    target: &ConfiguredTarget,
) -> Vec<String> {
    let artifact = t.get_bin_artifact(path, target);
    let action = t
        .get_generating_action(&artifact)
        .unwrap_or_else(|| panic!("no generating action for {path}"));
    let compile_action = action
        .as_any()
        .downcast_ref::<CppCompileAction>()
        .expect("ClassCastException: CppCompileAction");
    compile_action
        .get_arguments()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"))
}

// Java: src/test/java/com/google/devtools/build/lib/rules/ToolchainTypeTest.java:33 ToolchainTypeTest.testCcTargetsDependOnCcToolchainAutomatically
#[test]
fn test_cc_targets_depend_on_cc_toolchain_automatically() {
    let mut t = BuildViewTestCase::new();
    let toolchain_type_line =
        format!("   toolchain_type = '{TOOLS_REPOSITORY}//tools/cpp:toolchain_type',");
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_cc//cc/toolchains:cc_toolchain.bzl', 'cc_toolchain')",
            "load(':cc_toolchain_config.bzl', 'cc_toolchain_config')",
            "filegroup(",
            "   name='empty')",
            "package(default_visibility=['//visibility:public'])",
            "constraint_setting(name = 'mock_setting')",
            "constraint_value(name = 'mock_value', constraint_setting = ':mock_setting')",
            "platform(",
            "   name = 'mock-platform',",
            "   constraint_values = [':mock_value'],",
            ")",
            "cc_toolchain(",
            "    name = 'b',",
            "    all_files = ':empty',",
            "    ar_files = ':empty',",
            "    as_files = ':empty',",
            "    compiler_files = ':empty',",
            "    dwp_files = ':empty',",
            "    linker_files = ':empty',",
            "    strip_files = ':empty',",
            "    objcopy_files = ':empty',",
            "    toolchain_config = ':toolchain_config',",
            ")",
            "cc_toolchain_config(name = 'toolchain_config')",
            "toolchain(",
            "   name = 'toolchain_b',",
            &toolchain_type_line,
            "   toolchain = ':b',",
            "   target_compatible_with = [':mock_value'],",
            ")",
        ],
    );

    t.scratch
        .file("a/cc_toolchain_config.bzl", &[EMPTY_CC_TOOLCHAIN]);
    t.use_configuration(&[
        "--incompatible_enable_cc_toolchain_resolution",
        "--experimental_platforms=//a:mock-platform",
        "--extra_toolchains=//a:toolchain_b",
    ]);

    // For cc_library, cc_binary and cc_test, $(TARGET_CPU) must be a valid Make variable.
    let cclibrary = ScratchAttributeWriter::from_label_string(
        "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
        "cc_library",
        "//cclib",
    )
    .set_list("srcs", &["a.cc"])
    .set_list("copts", &["foobar-$(ABI)"])
    .write(&mut t)
    .expect("//cclib");
    let arguments = compile_arguments(&mut t, "_objs/cclib/a.o", &cclibrary);
    assert!(
        arguments
            .iter()
            .any(|a| a == "foobar-mock-abi-version-for-k8"),
        "{arguments:?}"
    );

    let ccbinary = ScratchAttributeWriter::from_label_string(
        "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
        "cc_binary",
        "//ccbin",
    )
    .set_list("srcs", &["a.cc"])
    .set_list("copts", &["foobar-$(ABI)"])
    .write(&mut t)
    .expect("//ccbin");
    let arguments = compile_arguments(&mut t, "_objs/ccbin/a.o", &ccbinary);
    assert!(
        arguments
            .iter()
            .any(|a| a == "foobar-mock-abi-version-for-k8"),
        "{arguments:?}"
    );

    let cctest = ScratchAttributeWriter::from_label_string(
        "load('@rules_cc//cc:cc_test.bzl', 'cc_test')",
        "cc_test",
        "//cctest",
    )
    .set_list("srcs", &["a.cc"])
    .set_list("copts", &["foobar-$(ABI)"])
    .write(&mut t)
    .expect("//cctest");
    let arguments = compile_arguments(&mut t, "_objs/cctest/a.o", &cctest);
    assert!(
        arguments
            .iter()
            .any(|a| a == "foobar-mock-abi-version-for-k8"),
        "{arguments:?}"
    );
}
