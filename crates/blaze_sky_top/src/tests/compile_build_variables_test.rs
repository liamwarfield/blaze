//! Java's `CompileBuildVariablesTest`
//! (src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java), a
//! `BuildViewTestCase`: the build variables of the `CppCompileAction` of an analyzed `cc_binary`.

use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_cc_features::actions::NOOP;
use blaze_cc_features::cc_toolchain_variables::{CcToolchainVariables, CcToolchainVariablesRef};
use blaze_cc_features::compile_build_variables::CompileBuildVariables;
use blaze_cc_features::cpp_rule_classes;
use blaze_rules::cpp::cpp_compile_action::CppCompileAction;
use blaze_rules::cpp::lto_backend_action::LtoBackendAction;
use blaze_vfs::{ModifiedFileSet, PathFragment, Root};

use crate::testing::BuildViewTestCase;
use crate::testing::analysis_mock::{MockPlatformSupport, PLATFORM_LABEL};
use crate::testing::build_view_test_case::get_files_to_build;
use crate::testing::mock_cc_support::{BazelMockCcSupport, CcToolchainConfig};
use crate::testing::mock_tools_config::MockToolsConfig;

/// Name of the build variable for the sysroot path variable name.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:41 CompileBuildVariablesTest.SYSROOT_VARIABLE_NAME
const SYSROOT_VARIABLE_NAME: &str = "sysroot";

/// Name of the build variable for the minimum_os_version being targeted.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:44 CompileBuildVariablesTest.MINIMUM_OS_VERSION_VARIABLE_NAME
const MINIMUM_OS_VERSION_VARIABLE_NAME: &str = "minimum_os_version";

/// `analysisMock.isThisBazel()`: `BazelAnalysisMock` answers `true`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/mock/BazelAnalysisMock.java:883 BazelAnalysisMock.isThisBazel
const IS_THIS_BAZEL: bool = true;

/// `getMockCrosstoolLabel()`'s package: `addMockK8Platform` uses only
/// `crosstoolLabel.getSamePackageLabel(..)` (MockPlatformSupport.java:245), and the Rust helper
/// takes that package.
// Java: src/test/java/com/google/devtools/build/lib/packages/util/BazelMockCcSupport.java:213 BazelMockCcSupport.getMockCrosstoolLabel
const MOCK_CROSSTOOL_PACKAGE: &str = "@bazel_tools//tools/cpp";

fn cc_binary_bin(t: &BuildViewTestCase) {
    t.scratch.file(
        "x/BUILD",
        &[
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "cc_binary(name = 'bin', srcs = ['bin.cc'])",
        ],
    );
    t.scratch.file("x/bin.cc", &[]);
}

fn as_cpp_compile_action(action: &blaze_actions::ActionRef) -> &CppCompileAction {
    action
        .as_any()
        .downcast_ref::<CppCompileAction>()
        .expect("ClassCastException: CppCompileAction")
}

/// `getCppCompileAction(target, name)`: the generating action of the input, whose basename
/// starts with `name`, of the action that generates the single file to build.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:46 CompileBuildVariablesTest.getCppCompileAction
fn get_cpp_compile_action(
    t: &mut BuildViewTestCase,
    target: &ConfiguredTarget,
    name: &str,
) -> blaze_actions::ActionRef {
    let files_to_build = get_files_to_build(target);
    let link = t
        .get_generating_action(files_to_build.get_singleton())
        .expect("the generating action of the file to build");
    let input = link
        .get_inputs()
        .to_list()
        .iter()
        .find(|artifact| artifact.get_exec_path().get_base_name().starts_with(name))
        .cloned()
        .expect("NoSuchElementException: no input starting with the name");
    let action = t
        .get_generating_action(&input)
        .expect("the generating action of the input");
    as_cpp_compile_action(&action);
    action
}

/// Returns active build variables for a compile action of given type for given target.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:56 CompileBuildVariablesTest.getCompileBuildVariables
fn get_compile_build_variables(
    t: &mut BuildViewTestCase,
    label: &str,
    name: &str,
) -> CcToolchainVariablesRef {
    let target = t
        .get_configured_target(label)
        .expect("the configured target");
    let action = get_cpp_compile_action(t, &target, name);
    as_cpp_compile_action(&action)
        .get_compile_command_line()
        .get_variables()
        .clone()
}

fn user_compile_flags(variables: &CcToolchainVariables) -> Vec<String> {
    CcToolchainVariables::to_string_list(
        variables,
        CompileBuildVariables::USER_COMPILE_FLAGS.get_variable_name(),
        &NOOP,
    )
    .expect("ExpansionException")
}

/// Truth's `containsAtLeastElementsIn(expected).inOrder()`.
fn assert_contains_at_least_in_order(actual: &[String], expected: &[&str]) {
    let mut rest = actual.iter();
    for e in expected {
        assert!(
            rest.any(|a| a == e),
            "{actual:?} does not contain {expected:?} in order"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:64 CompileBuildVariablesTest.testPresenceOfBasicVariables
#[test]
fn test_presence_of_basic_variables() {
    let mut t = BuildViewTestCase::new();
    cc_binary_bin(&t);

    let variables = get_compile_build_variables(&mut t, "//x:bin", "bin");

    let source_file = variables
        .get_string_variable(
            CompileBuildVariables::SOURCE_FILE.get_variable_name(),
            &NOOP,
        )
        .expect("ExpansionException");
    assert!(source_file.contains("x/bin.cc"), "{source_file}");
    let output_file = variables
        .get_string_variable(
            CompileBuildVariables::OUTPUT_FILE.get_variable_name(),
            &NOOP,
        )
        .expect("ExpansionException");
    assert!(output_file.contains("_objs/bin/bin"), "{output_file}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:84 CompileBuildVariablesTest.testPresenceOfConfigurationCompileFlags
#[test]
fn test_presence_of_configuration_compile_flags() {
    let mut t = BuildViewTestCase::new();
    t.use_configuration(&["--copt=-foo"]);

    t.scratch.file(
        "x/BUILD",
        &[
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "cc_binary(name = 'bin', srcs = ['bin.cc'], copts = ['-bar'],)",
        ],
    );
    t.scratch.file("x/bin.cc", &[]);

    let variables = get_compile_build_variables(&mut t, "//x:bin", "bin");

    let user_copts = user_compile_flags(&variables);
    assert_contains_at_least_in_order(&user_copts, &["-foo", "-bar"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:104 CompileBuildVariablesTest.testPresenceOfUserCompileFlags
#[test]
fn test_presence_of_user_compile_flags() {
    let mut t = BuildViewTestCase::new();
    t.use_configuration(&[]);

    t.scratch.file(
        "x/BUILD",
        &[
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "cc_binary(name = 'bin', srcs = ['bin.cc'], copts = ['-foo'])",
        ],
    );
    t.scratch.file("x/bin.cc", &[]);

    let variables = get_compile_build_variables(&mut t, "//x:bin", "bin");

    let copts = user_compile_flags(&variables);
    assert!(copts.iter().any(|c| c == "-foo"), "{copts:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:122 CompileBuildVariablesTest.testPresenceOfConlyFlags
#[test]
fn test_presence_of_conly_flags() {
    let mut t = BuildViewTestCase::new();
    t.use_configuration(&[
        "--conlyopt=-foo",
        "--cxxopt=-not-passed",
        "--per_file_copt=//x:bin@-per-file",
    ]);

    t.scratch.file(
        "x/BUILD",
        &[
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "cc_binary(name = 'bin', srcs = ['bin.c'], copts = ['-bar'], conlyopts = ['-baz'], cxxopts = ['-not-passed'])",
        ],
    );
    t.scratch.file("x/bin.c", &[]);

    let variables = get_compile_build_variables(&mut t, "//x:bin", "bin");

    let copts = user_compile_flags(&variables);
    assert_eq!(copts, ["-foo", "-bar", "-baz", "-per-file"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:144 CompileBuildVariablesTest.testCxxFlagsOrder
#[test]
fn test_cxx_flags_order() {
    let mut t = BuildViewTestCase::new();
    t.use_configuration(&[
        "--cxxopt=-foo",
        "--conlyopt=-not-passed",
        "--per_file_copt=//x:bin@-per-file",
    ]);

    t.scratch.file(
        "x/BUILD",
        &[
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "cc_binary(name = 'bin', srcs = ['bin.cc'], copts = ['-bar'], cxxopts = ['-baz'], conlyopts = ['-not-passed'])",
        ],
    );
    t.scratch.file("x/bin.cc", &[]);

    let variables = get_compile_build_variables(&mut t, "//x:bin", "bin");

    let copts = user_compile_flags(&variables);
    assert_eq!(copts, ["-foo", "-bar", "-baz", "-per-file"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:166 CompileBuildVariablesTest.testPerFileCoptsAreInUserCompileFlags
#[test]
fn test_per_file_copts_are_in_user_compile_flags() {
    let mut t = BuildViewTestCase::new();
    cc_binary_bin(&t);
    t.use_configuration(&[
        "--per_file_copt=//x:bin@-foo",
        "--per_file_copt=//x:bar\\.cc@-bar",
        "--host_per_file_copt=//x:bin@-baz",
    ]);

    let variables = get_compile_build_variables(&mut t, "//x:bin", "bin");

    let copts = user_compile_flags(&variables);
    assert_eq!(copts, ["-foo"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:186 CompileBuildVariablesTest.testHostPerFileCoptsAreInUserCompileFlags
#[test]
fn test_host_per_file_copts_are_in_user_compile_flags() {
    let mut t = BuildViewTestCase::new();
    cc_binary_bin(&t);
    t.use_configuration(&[
        "--host_per_file_copt=//x:bin@-foo",
        "--host_per_file_copt=//x:bar\\.cc@-bar",
        "--per_file_copt=//x:bin@-baz",
    ]);

    let exec = t.get_exec_configuration();
    let target = t
        .get_configured_target_in("//x:bin", Some(&exec))
        .expect("the configured target");
    let action = get_cpp_compile_action(&mut t, &target, "bin");
    let variables = as_cpp_compile_action(&action)
        .get_compile_command_line()
        .get_variables()
        .clone();

    let copts = user_compile_flags(&variables);
    assert!(copts.iter().any(|c| c == "-foo"), "{copts:?}");
    assert!(!copts.iter().any(|c| c == "-bar"), "{copts:?}");
    assert!(!copts.iter().any(|c| c == "-baz"), "{copts:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:210 CompileBuildVariablesTest.testPresenceOfSysrootBuildVariable
#[test]
fn test_presence_of_sysroot_build_variable() {
    let mut t = BuildViewTestCase::new();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_sysroot("/usr/local/custom-sysroot"),
    );
    t.use_configuration(&[]);

    cc_binary_bin(&t);

    let variables = get_compile_build_variables(&mut t, "//x:bin", "bin");

    assert_eq!(
        variables
            .get_string_variable(SYSROOT_VARIABLE_NAME, &NOOP)
            .expect("ExpansionException"),
        "/usr/local/custom-sysroot"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:230 CompileBuildVariablesTest.testTargetSysrootWithoutPlatforms
#[test]
fn test_target_sysroot_without_platforms() {
    let mut t = BuildViewTestCase::new();
    t.use_configuration(&[
        "--grte_top=//target_libc",
        "--host_grte_top=//host_libc",
        "--noincompatible_enable_cc_toolchain_resolution",
    ]);

    cc_binary_bin(&t);
    t.scratch
        .file("target_libc/BUILD", &["filegroup(name = 'everything')"]);
    t.scratch
        .file("host_libc/BUILD", &["filegroup(name = 'everything')"]);

    let variables = get_compile_build_variables(&mut t, "//x:bin", "bin");

    assert_eq!(
        variables
            .get_string_variable(SYSROOT_VARIABLE_NAME, &NOOP)
            .expect("ExpansionException"),
        "target_libc"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:251 CompileBuildVariablesTest.testTargetSysrootWithPlatforms
#[test]
fn test_target_sysroot_with_platforms() {
    let mut t = BuildViewTestCase::new();
    MockPlatformSupport::add_mock_k8_platform(&t.mock_tools_config, MOCK_CROSSTOOL_PACKAGE);
    t.use_configuration(&[
        "--experimental_platforms=//mock_platform:mock-k8-platform",
        "--extra_toolchains=//mock_platform:toolchain_cc-compiler-k8",
        "--incompatible_enable_cc_toolchain_resolution",
        "--grte_top=//target_libc",
        "--host_grte_top=//host_libc",
    ]);

    cc_binary_bin(&t);
    t.scratch
        .file("target_libc/BUILD", &["filegroup(name = 'everything')"]);
    t.scratch
        .file("host_libc/BUILD", &["filegroup(name = 'everything')"]);

    let variables = get_compile_build_variables(&mut t, "//x:bin", "bin");

    assert_eq!(
        variables
            .get_string_variable(SYSROOT_VARIABLE_NAME, &NOOP)
            .expect("ExpansionException"),
        "target_libc"
    );
}

/// The four fission cases' setup: the mock toolchain with `features`, then `--fission=yes`
/// plus `extra_options`, and `//x:bin`.
fn fission_set_up(features: &[&str], extra_options: &[&str]) -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(features),
    );
    let mut options = vec!["--fission=yes"];
    options.extend_from_slice(extra_options);
    t.use_configuration(&options);

    cc_binary_bin(&t);
    t
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:276 CompileBuildVariablesTest.testPresenceOfPerObjectDebugFileBuildVariable
#[test]
fn test_presence_of_per_object_debug_file_build_variable() {
    let mut t = fission_set_up(&[cpp_rule_classes::PER_OBJECT_DEBUG_INFO], &[]);

    let variables = get_compile_build_variables(&mut t, "//x:bin", "bin");

    // isNotNull: the variable is set (getStringVariable throws when it is not).
    variables
        .get_string_variable(
            CompileBuildVariables::PER_OBJECT_DEBUG_INFO_FILE.get_variable_name(),
            &NOOP,
        )
        .expect("ExpansionException");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:300 CompileBuildVariablesTest.testPresenceOfIsUsingFissionVariable
#[test]
fn test_presence_of_is_using_fission_variable() {
    let mut t = fission_set_up(&[cpp_rule_classes::PER_OBJECT_DEBUG_INFO], &[]);

    let variables = get_compile_build_variables(&mut t, "//x:bin", "bin");

    variables
        .get_string_variable(
            CompileBuildVariables::IS_USING_FISSION.get_variable_name(),
            &NOOP,
        )
        .expect("ExpansionException");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:323 CompileBuildVariablesTest.testPresenceOfIsUsingFissionAndPerDebugObjectFileVariablesWithThinlto
#[test]
fn test_presence_of_is_using_fission_and_per_debug_object_file_variables_with_thinlto() {
    let mut t = fission_set_up(
        &[
            "fission_flags_for_lto_backend",
            cpp_rule_classes::PER_OBJECT_DEBUG_INFO,
            cpp_rule_classes::SUPPORTS_START_END_LIB,
            cpp_rule_classes::THIN_LTO,
        ],
        &["--features=thin_lto"],
    );

    // `target.getActions()` of the RuleConfiguredTarget.
    let actions = t.get_actions("//x:bin");
    let backend_action = actions
        .iter()
        .find(|a| a.get_mnemonic() == "CcLtoBackendCompile")
        .expect("NoSuchElementException: no CcLtoBackendCompile")
        .as_any()
        .downcast_ref::<LtoBackendAction>()
        .expect("ClassCastException: LtoBackendAction");
    let bitcode_action = as_cpp_compile_action(
        actions
            .iter()
            .find(|a| a.get_mnemonic() == "CppCompile")
            .expect("NoSuchElementException: no CppCompile"),
    );

    // We don't pass per_object_debug_info_file to bitcode compiles
    let bitcode_variables = bitcode_action.get_compile_command_line().get_variables();
    assert!(
        bitcode_variables.is_available(CompileBuildVariables::IS_USING_FISSION.get_variable_name())
    );
    assert!(
        !bitcode_variables
            .is_available(CompileBuildVariables::PER_OBJECT_DEBUG_INFO_FILE.get_variable_name())
    );

    // We do pass per_object_debug_info_file to backend compiles
    let arguments = blaze_actions::CommandAction::get_arguments(backend_action)
        .expect("CommandLineExpansionException");
    assert!(
        arguments
            .iter()
            .any(|a| a == "-<PER_OBJECT_DEBUG_INFO_FILE>"),
        "{arguments:?}"
    );
    assert!(
        arguments.iter().any(|a| a == "-<IS_USING_FISSION>"),
        "{arguments:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:377 CompileBuildVariablesTest.testPresenceOfPerObjectDebugFileBuildVariableUsingLegacyFields
#[test]
fn test_presence_of_per_object_debug_file_build_variable_using_legacy_fields() {
    let mut t = fission_set_up(&[cpp_rule_classes::PER_OBJECT_DEBUG_INFO], &[]);

    let variables = get_compile_build_variables(&mut t, "//x:bin", "bin");

    variables
        .get_string_variable(
            CompileBuildVariables::PER_OBJECT_DEBUG_INFO_FILE.get_variable_name(),
            &NOOP,
        )
        .expect("ExpansionException");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:401 CompileBuildVariablesTest.testPresenceOfMinOsVersionBuildVariable
#[test]
fn test_presence_of_min_os_version_build_variable() {
    let mut t = BuildViewTestCase::new();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&["min_os_version_flag"]),
    );
    t.use_configuration(&["--minimum_os_version=6"]);
    cc_binary_bin(&t);

    let variables = get_compile_build_variables(&mut t, "//x:bin", "bin");
    assert_eq!(
        variables
            .get_string_variable(MINIMUM_OS_VERSION_VARIABLE_NAME, &NOOP)
            .expect("ExpansionException"),
        "6"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:419 CompileBuildVariablesTest.testExternalIncludePathsVariable
#[test]
fn test_external_include_paths_variable() {
    let mut t = BuildViewTestCase::new();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::EXTERNAL_INCLUDE_PATHS]),
    );
    let platforms = format!("--platforms={PLATFORM_LABEL}");
    let override_name =
        format!("--experimental_override_name_platform_in_output_dir={PLATFORM_LABEL}=k8");
    t.use_configuration(&[
        "--features=external_include_paths",
        &platforms,
        "--experimental_platform_in_output_dir",
        &override_name,
    ]);
    // PORT: Java's `/foo` is on the test's in-memory file system; Blaze's tests use the real one,
    // so the repository is `foo` next to the workspace, in the test's own directory (as in
    // starlark_types_test.rs).
    let foo = t
        .root_directory
        .get_parent_directory()
        .expect("the workspace has a parent")
        .get_child("foo")
        .get_path_string()
        .to_owned();
    let override_line = format!("local_path_override(module_name = 'pkg', path = '{foo}')");
    t.scratch.append_file(
        "MODULE.bazel",
        &["bazel_dep(name = 'pkg')", override_line.as_str()],
    );
    let root = Root::from_path(t.root_directory.clone());
    t.invalidate_files_under_path_for_testing(
        ModifiedFileSet::builder()
            .modify(PathFragment::create("MODULE.bazel"))
            .build(),
        &root,
    );

    t.scratch
        .file(&format!("{foo}/MODULE.bazel"), &["module(name = 'pkg')"]);
    BazelMockCcSupport.setup(&MockToolsConfig::new(t.scratch.resolve(&foo)));
    t.scratch.file(
        &format!("{foo}/third_party/BUILD"),
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_library(",
            "    name = \"foo\",",
            "    hdrs = [\"foo.hpp\"],",
            ")",
            "",
            "cc_library(",
            "    name = \"foo2\",",
            "    hdrs = [\"foo.hpp\"],",
            "    include_prefix = \"prf\",",
            ")",
        ],
    );
    t.scratch.file(
        "x/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_library(",
            "    name = \"bar\",",
            "    hdrs = [\"bar.hpp\"],",
            ")",
            "",
            "cc_binary(",
            "    name = \"bin\",",
            "    srcs = [\"bin.cc\"],",
            "    deps = [",
            "        \"bar\",",
            "        \"@pkg//third_party:foo\",",
            "        \"@pkg//third_party:foo2\",",
            "    ],",
            ")",
        ],
    );

    let variables = get_compile_build_variables(&mut t, "//x:bin", "bin");

    let mut entries = vec![
        "/k8-fastbuild/bin/external/pkg+/third_party/_virtual_includes/foo2",
        "external/pkg+",
        "/k8-fastbuild/bin/external/pkg+",
    ];
    if IS_THIS_BAZEL {
        entries.extend([
            "external/bazel_tools",
            "/k8-fastbuild/bin/external/bazel_tools",
        ]);
    }

    let mut actual: Vec<String> = CcToolchainVariables::to_string_list(
        &variables,
        CompileBuildVariables::EXTERNAL_INCLUDE_PATHS.get_variable_name(),
        &NOOP,
    )
    .expect("ExpansionException")
    .iter()
    .map(|x| remove_out_directory(x))
    .collect();
    // containsExactlyElementsIn, order free.
    actual.sort();
    let mut expected: Vec<String> = entries.iter().map(|e| e.to_string()).collect();
    expected.sort();
    assert_eq!(actual, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CompileBuildVariablesTest.java:503 CompileBuildVariablesTest.removeOutDirectory
fn remove_out_directory(s: &str) -> String {
    s.replace("blaze-out", "").replace("bazel-out", "")
}
