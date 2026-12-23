//! Port of `src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java`.

use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::info::downcast_info;
use blaze_analysis::test::instrumented_files_info::InstrumentedFilesInfo;
use blaze_build_config::fragments::cpp_configuration::CppConfigurationTool;
use blaze_packages::starlark_defs::builtin_providers::INSTRUMENTED_FILES_INFO;
use blaze_rules::cpp::cc_toolchain_provider::{self, CcToolchainProvider};
use blaze_starlark::eval::{EvalOptions, call_frozen, frozen_into};
use blaze_starlark::structs::StarlarkInfo;
use blaze_starlark::thread::{CollectingEvents, Phase};
use blaze_starlark::{StarlarkSemantics, ThreadContext};
use indexmap::IndexMap;
use starlark::values::OwnedFrozenValue;
use starlark::values::dict::DictRef;

use crate::testing::BuildViewTestCase;
use crate::testing::analysis_mock::PLATFORM_LABEL;
use crate::testing::mock_cc_support::{BazelMockCcSupport, CcToolchainConfig, EMPTY_CC_TOOLCHAIN};
use crate::testing::test_constants::TOOLS_REPOSITORY;
use crate::testing::test_deps::test_deps;

/// `CppRuleClasses.SUPPORTS_PIC` (CppRuleClasses.java:102).
const SUPPORTS_PIC: &str = "supports_pic";
/// `CppRuleClasses.STATIC_LINK_CPP_RUNTIMES` (CppRuleClasses.java:210).
const STATIC_LINK_CPP_RUNTIMES: &str = "static_link_cpp_runtimes";
/// `CppRuleClasses.SUPPORTS_DYNAMIC_LINKER` (CppRuleClasses.java:281).
const SUPPORTS_DYNAMIC_LINKER: &str = "supports_dynamic_linker";

/// `ResourceLoader.readFromResources("com/google/devtools/build/lib/analysis/mock/cc_toolchain_config.bzl")`.
fn mock_cc_toolchain_config_bzl() -> String {
    let deps = test_deps();
    deps.read_resource(&deps.resource(
        "src/test/java/com/google/devtools/build/lib/analysis/mock/cc_toolchain_config.bzl",
    ))
}

/// `CcToolchainProvider.getFromTarget(target)`, wrapped (see `get_from_target`'s PORT line).
fn cc_toolchain_provider_value(target: &ConfiguredTarget) -> OwnedFrozenValue {
    cc_toolchain_provider::get_from_target(target)
        .unwrap_or_else(|e| panic!("RuleErrorException: {e}"))
        .unwrap_or_else(|| panic!("NullPointerException: no CcToolchainInfo"))
}

/// `target.get(InstrumentedFilesInfo.STARLARK_CONSTRUCTOR)`.
fn instrumented_files_info(t: &mut BuildViewTestCase, label: &str) -> OwnedFrozenValue {
    t.get_configured_target(label)
        .unwrap_or_else(|| panic!("NullPointerException: {label}"))
        .get(&INSTRUMENTED_FILES_INFO.key())
        .unwrap_or_else(|| panic!("NullPointerException: no InstrumentedFilesInfo on {label}"))
}

fn as_instrumented(info: &OwnedFrozenValue) -> &InstrumentedFilesInfo {
    downcast_info::<InstrumentedFilesInfo>(info)
        .expect("ClassCastException: not an InstrumentedFilesInfo")
}

fn exec_paths(artifacts: &[Artifact]) -> Vec<String> {
    let mut paths: Vec<String> = artifacts
        .iter()
        .map(|a| a.get_exec_path_string().to_owned())
        .collect();
    paths.sort();
    paths
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java:48 CcToolchainProviderTest.testStarlarkCallables
#[test]
fn test_starlark_callables() {
    let mut t = BuildViewTestCase::new();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[SUPPORTS_PIC]),
    );
    t.use_configuration(&["--force_pic", &format!("--platforms={PLATFORM_LABEL}")]);
    t.scratch.file(
        "test/rule.bzl",
        &[r#"load('@rules_cc//cc/common:cc_common.bzl', 'cc_common')
MyInfo = provider()

def _impl(ctx):
    provider = ctx.attr._cc_toolchain[cc_common.CcToolchainInfo]
    feature_configuration = cc_common.configure_features(
        ctx = ctx,
        cc_toolchain = provider,
    )
    return MyInfo(
        dirs = provider.built_in_include_directories,
        sysroot = provider.sysroot,
        cpu = provider.cpu,
        ar_executable = provider.ar_executable,
        use_pic_for_dynamic_libraries = provider.needs_pic_for_dynamic_libraries(
            feature_configuration = feature_configuration,
        ),
    )

my_rule = rule(
    _impl,
    attrs = {"_cc_toolchain": attr.label(default = Label("//test:toolchain"))},
    fragments = ["cpp"],
)
"#],
    );

    t.scratch.file(
        "test/BUILD",
        &[
            r#"load("@rules_cc//cc/toolchains:cc_toolchain_alias.bzl", "cc_toolchain_alias")
load(":rule.bzl", "my_rule")

cc_toolchain_alias(name = "toolchain")

my_rule(name = "target")
"#,
        ],
    );

    let ct = t
        .get_configured_target("//test:target")
        .expect("//test:target");
    let info =
        BuildViewTestCase::get_starlark_provider(&ct, "//test:rule.bzl", "MyInfo").expect("MyInfo");
    let info_value = info.value();
    let info = StarlarkInfo::from_value(info_value).expect("ClassCastException: StructImpl");
    let field = |name: &str| {
        info.get_field(name)
            .unwrap_or_else(|| panic!("no field {name}"))
    };

    let ar_executable = field("ar_executable")
        .unpack_str()
        .expect("ClassCastException: String");
    assert!(
        ar_executable.ends_with("/usr/bin/mock-ar"),
        "{ar_executable}"
    );

    assert_eq!(field("cpu").unpack_str(), Some("k8"));

    assert_eq!(field("sysroot").unpack_str(), Some("/usr/grte/v1"));

    let use_pic_for_dynamic_libraries = field("use_pic_for_dynamic_libraries")
        .unpack_bool()
        .expect("ClassCastException: Boolean");
    assert!(use_pic_for_dynamic_libraries);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java:110 CcToolchainProviderTest.testToolchainAndSuiteDifferentPackages
#[test]
fn test_toolchain_and_suite_different_packages() {
    let mut t = BuildViewTestCase::new();
    t.scratch
        .file("suite/BUILD", &["filegroup(name = 'empty')"]);
    t.scratch.file(
        "toolchain/BUILD",
        &[
            r#"load("@rules_cc//cc/toolchains:cc_toolchain.bzl", "cc_toolchain")
load(":cc_toolchain_config.bzl", "cc_toolchain_config")

cc_toolchain(
    name = "toolchain",
    all_files = ":empty",
    ar_files = ":empty",
    as_files = ":empty",
    compiler_files = ":empty",
    dwp_files = ":empty",
    linker_files = ":empty",
    objcopy_files = ":empty",
    strip_files = ":empty",
    toolchain_config = ":banana_config",
    toolchain_identifier = "banana",
)

cc_toolchain_config(name = "banana_config")
"#,
        ],
    );

    t.scratch.append_file("tools/cpp/BUILD", &[""]);
    // Java: ResourceLoader.readFromResources(TestConstants.RULES_CC_REPOSITORY_EXECROOT +
    // "cc/cc_toolchain_config_lib.bzl"): the file of the real rules_cc.
    let deps = test_deps();
    let config_lib = deps.read_resource(
        &deps
            .repository("rules_cc")
            .join("cc/cc_toolchain_config_lib.bzl"),
    );
    t.scratch
        .overwrite_file("tools/cpp/cc_toolchain_config_lib.bzl", &[&config_lib]);
    t.scratch.file(
        "toolchain/cc_toolchain_config.bzl",
        &[
            r#"load("//tools/cpp:cc_toolchain_config_lib.bzl", "tool_path")
load('@rules_cc//cc/common:cc_common.bzl', 'cc_common')
load("@rules_cc//cc/toolchains:cc_toolchain_config_info.bzl", "CcToolchainConfigInfo")

def _impl(ctx):
    return cc_common.create_cc_toolchain_config_info(
        ctx = ctx,
        features = [],
        action_configs = [],
        artifact_name_patterns = [],
        cxx_builtin_include_directories = [],
        toolchain_identifier = "toolchain",
        host_system_name = "host",
        target_system_name = "target",
        target_cpu = "cpu",
        target_libc = "libc",
        compiler = "compiler",
        abi_libc_version = "abi_libc",
        abi_version = "banana",
        tool_paths = [
            tool_path(name = "ar", path = "some/ar"),
            tool_path(name = "cpp", path = "some/cpp"),
            tool_path(name = "gcc", path = "some/gcc"),
            tool_path(name = "gcov", path = "some/gcov"),
            tool_path(name = "gcovtool", path = "some/gcovtool"),
            tool_path(name = "ld", path = "some/ld"),
            tool_path(name = "nm", path = "some/nm"),
            tool_path(name = "objcopy", path = "some/objcopy"),
            tool_path(name = "objdump", path = "some/objdump"),
            tool_path(name = "strip", path = "some/strip"),
            tool_path(name = "dwp", path = "some/dwp"),
        ],
        cc_target_os = "os",
        builtin_sysroot = "sysroot",
    )

cc_toolchain_config = rule(
    implementation = _impl,
    attrs = {},
    provides = [CcToolchainConfigInfo],
    fragments = ["cpp"],
)
"#,
        ],
    );

    let target = t.get_configured_target("//toolchain").expect("//toolchain");
    let value = cc_toolchain_provider_value(&target);
    let toolchain_provider =
        CcToolchainProvider::wrap(value.value()).unwrap_or_else(|e| panic!("{e}"));

    let label = toolchain_provider
        .get_cc_toolchain_label()
        .unwrap_or_else(|e| panic!("EvalException: {e}"));
    let identifier = toolchain_provider
        .get_toolchain_identifier()
        .unwrap_or_else(|e| panic!("EvalException: {e}"));
    assert_eq!(
        cc_toolchain_provider::get_tool_path_string(
            &toolchain_provider
                .get_tool_paths()
                .unwrap_or_else(|e| panic!("EvalException: {e}")),
            CppConfigurationTool::CPP,
            label.as_ref(),
            identifier.as_deref(),
        )
        .unwrap_or_else(|e| panic!("EvalException: {e}")),
        "toolchain/some/cpp"
    );
}

/// The toolchain's global make variables, from rules_cc's
/// `cc_helper.get_toolchain_global_make_variables` called with the provider value.
///
/// PORT: Java calls the function on a transient thread of default semantics
/// (`StarlarkThread.createTransient`); here `blaze_starlark::eval::call_frozen` calls it in a
/// fresh evaluator with a `ThreadContext` of default semantics, and the provider value is
/// brought in with `frozen_into`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java:199 CcToolchainProviderTest.getMakeVariables
fn get_make_variables(
    t: &mut BuildViewTestCase,
    cc_toolchain_provider: &OwnedFrozenValue,
) -> IndexMap<String, String> {
    t.scratch.overwrite_file(
        "bazel_testing/fake_test_utils/util.bzl",
        &[r#"load("@rules_cc//cc/common:cc_helper.bzl", "cc_helper")
FuncInfo = provider()
def _impl(ctx):
  return [FuncInfo(func = cc_helper.get_toolchain_global_make_variables)]
func_exporting_rule = rule(_impl)
"#],
    );
    t.scratch.overwrite_file(
        "bazel_testing/fake_test_utils/BUILD",
        &[r#"load(":util.bzl", "func_exporting_rule")
func_exporting_rule(name = "func_rule")
"#],
    );
    let func_rule = t
        .get_configured_target("//bazel_testing/fake_test_utils:func_rule")
        .expect("//bazel_testing/fake_test_utils:func_rule");
    let func_info = BuildViewTestCase::get_starlark_provider(
        &func_rule,
        "//bazel_testing/fake_test_utils:util.bzl",
        "FuncInfo",
    )
    .expect("FuncInfo");
    // Java: getValue("func", StarlarkCallable.class).
    let get_make_variables = func_info.map(|info| {
        StarlarkInfo::from_value(info.to_value())
            .and_then(|s| s.get_field("func"))
            .and_then(|f| f.unpack_frozen())
            .expect("FuncInfo.func")
    });

    let thread = ThreadContext::new(
        Phase::Other,
        Arc::new(StarlarkSemantics::default()),
        Arc::new(CollectingEvents::default()),
    );
    call_frozen(
        &get_make_variables,
        &thread,
        &EvalOptions::default(),
        |module| (vec![frozen_into(module, cc_toolchain_provider)], vec![]),
        |make_vars_dict, _, _| {
            // Java: Dict.cast(makeVarsDict, String.class, String.class, "make_vars_for_test").
            let dict = DictRef::from_value(make_vars_dict).expect("ClassCastException: Dict");
            Ok(dict
                .iter()
                .map(|(k, v)| {
                    (
                        k.unpack_str().expect("make_vars_for_test key").to_owned(),
                        v.unpack_str().expect("make_vars_for_test value").to_owned(),
                    )
                })
                .collect())
        },
    )
    .unwrap_or_else(|e| panic!("EvalException: {}", e.message))
}

/// The `cc_toolchain` `//a:b` of the gcov and coverage tests, followed by `extra` lines.
fn a_build_with_toolchain_b(header: &[&str], config_rule: &str, extra: &[&str]) -> Vec<String> {
    let mut lines: Vec<String> = header.iter().map(|s| s.to_string()).collect();
    for line in [
        "filegroup(",
        "   name='empty')",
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
        "    toolchain_identifier = 'banana',",
        "    toolchain_config = ':k8-compiler_config',",
        ")",
    ] {
        lines.push(line.to_owned());
    }
    lines.push(config_rule.to_owned());
    lines.extend(extra.iter().map(|s| s.to_string()));
    lines
}

fn file_lines(t: &BuildViewTestCase, path: &str, lines: &[String]) {
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    t.scratch.file(path, &lines);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java:235 CcToolchainProviderTest.testGcovToolNotDefined
#[test]
fn test_gcov_tool_not_defined() {
    let mut t = BuildViewTestCase::new();
    // Crosstool with gcov-tool
    let config_rule = CcToolchainConfig::builder()
        .with_tool_paths(&[
            ("gcc", "path-to-gcc-tool"),
            ("ar", "ar"),
            ("cpp", "cpp"),
            ("gcov", "gcov"),
            ("ld", "ld"),
            ("nm", "nm"),
            ("objdump", "objdump"),
            ("strip", "strip"),
        ])
        .build()
        .get_cc_toolchain_config_rule();
    file_lines(
        &t,
        "a/BUILD",
        &a_build_with_toolchain_b(
            &[
                "load('@rules_cc//cc/toolchains:cc_toolchain.bzl', 'cc_toolchain')",
                "load(':cc_toolchain_config.bzl', 'cc_toolchain_config')",
            ],
            &config_rule,
            &[],
        ),
    );
    BazelMockCcSupport
        .setup_cc_toolchain_config_with(&t.mock_tools_config, CcToolchainConfig::builder());
    t.mock_tools_config.create(
        "a/cc_toolchain_config.bzl",
        &[&mock_cc_toolchain_config_bzl()],
    );
    let target = t.get_configured_target("//a:b").expect("//a:b");
    let cc_toolchain_provider = cc_toolchain_provider_value(&target);
    assert!(!get_make_variables(&mut t, &cc_toolchain_provider).contains_key("GCOVTOOL"));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java:279 CcToolchainProviderTest.testGcovToolDefined
#[test]
fn test_gcov_tool_defined() {
    let mut t = BuildViewTestCase::new();
    // Crosstool with gcov-tool
    let config_rule = CcToolchainConfig::builder()
        .with_tool_paths(&[
            ("gcc", "path-to-gcc-tool"),
            ("gcov-tool", "path-to-gcov-tool"),
            ("ar", "ar"),
            ("cpp", "cpp"),
            ("gcov", "gcov"),
            ("ld", "ld"),
            ("nm", "nm"),
            ("objdump", "objdump"),
            ("strip", "strip"),
        ])
        .build()
        .get_cc_toolchain_config_rule();
    file_lines(
        &t,
        "a/BUILD",
        &a_build_with_toolchain_b(
            &[
                "load('@rules_cc//cc/toolchains:cc_toolchain.bzl', 'cc_toolchain')",
                "load(':cc_toolchain_config.bzl', 'cc_toolchain_config')",
            ],
            &config_rule,
            &[],
        ),
    );
    BazelMockCcSupport
        .setup_cc_toolchain_config_with(&t.mock_tools_config, CcToolchainConfig::builder());
    t.mock_tools_config.create(
        "a/cc_toolchain_config.bzl",
        &[&mock_cc_toolchain_config_bzl()],
    );
    t.use_configuration(&[
        &format!("--platforms={PLATFORM_LABEL}"),
        &format!("--host_platform={PLATFORM_LABEL}"),
    ]);
    let target = t.get_configured_target("//a:b").expect("//a:b");
    let cc_toolchain_provider = cc_toolchain_provider_value(&target);
    assert!(get_make_variables(&mut t, &cc_toolchain_provider).contains_key("GCOVTOOL"));
}

/// The `a/BUILD` of the coverage tests: `//a:b` and a `cc_library` `//a:lib` using it.
fn coverage_a_build(t: &BuildViewTestCase, config_rule: &str) {
    file_lines(
        t,
        "a/BUILD",
        &a_build_with_toolchain_b(
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "load('@rules_cc//cc/toolchains:cc_toolchain.bzl', 'cc_toolchain')",
                "load(':cc_toolchain_config.bzl', 'cc_toolchain_config')",
            ],
            config_rule,
            &[
                "cc_library(",
                "    name = 'lib',",
                "    toolchains = [':b'],",
                ")",
            ],
        ),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java:327 CcToolchainProviderTest.testGcovNotDefined
#[test]
fn test_gcov_not_defined() {
    let mut t = BuildViewTestCase::new();
    let cc_toolchain_config_builder = CcToolchainConfig::builder().with_tool_paths(&[
        ("gcc", "path-to-gcc-tool"),
        ("gcov-tool", "path-to-gcov-tool"),
        ("ar", "ar"),
        ("cpp", "cpp"),
        // No path for gcov
        ("ld", "ld"),
        ("nm", "nm"),
        ("objdump", "objdump"),
        ("strip", "strip"),
    ]);
    coverage_a_build(
        &t,
        &cc_toolchain_config_builder
            .clone()
            .build()
            .get_cc_toolchain_config_rule(),
    );
    BazelMockCcSupport
        .setup_cc_toolchain_config_with(&t.mock_tools_config, cc_toolchain_config_builder);
    t.mock_tools_config.create(
        "a/cc_toolchain_config.bzl",
        &[&mock_cc_toolchain_config_bzl()],
    );
    t.use_configuration(&[
        "--collect_code_coverage",
        "--instrumentation_filter=//a[:/]",
    ]);
    let info = instrumented_files_info(&mut t, "//a:lib");
    let instrumented_files_info = as_instrumented(&info);

    assert!(
        !instrumented_files_info
            .get_coverage_environment()
            .contains_key("COVERAGE_GCOV_PATH")
    );
}

// regression test for b/319501294
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java:380 CcToolchainProviderTest.testEmptyCoverageFilesDefaultsToAllFiles
#[test]
fn test_empty_coverage_files_defaults_to_all_files() {
    let mut t = BuildViewTestCase::new();
    let cc_toolchain_config_builder = CcToolchainConfig::builder();
    let config_rule = cc_toolchain_config_builder
        .clone()
        .build()
        .get_cc_toolchain_config_rule();
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "load('@rules_cc//cc/toolchains:cc_toolchain.bzl', 'cc_toolchain')",
            "load(':cc_toolchain_config.bzl', 'cc_toolchain_config')",
            "filegroup(name='empty')",
            "filegroup(name='my_files', srcs = ['file1', 'file2'])",
            "cc_toolchain(",
            "    name = 'b',",
            "    all_files = ':my_files',",
            "    ar_files = ':empty',",
            "    as_files = ':empty',",
            "    compiler_files = ':empty',",
            "    dwp_files = ':empty',",
            "    linker_files = ':empty',",
            "    strip_files = ':empty',",
            "    objcopy_files = ':empty',",
            "    toolchain_identifier = 'banana',",
            "    toolchain_config = ':k8-compiler_config',",
            ")",
            &config_rule,
            "cc_library(",
            "    name = 'lib',",
            "    toolchains = [':b'],",
            ")",
        ],
    );
    BazelMockCcSupport
        .setup_cc_toolchain_config_with(&t.mock_tools_config, cc_toolchain_config_builder);
    t.mock_tools_config.create(
        "a/cc_toolchain_config.bzl",
        &[&mock_cc_toolchain_config_bzl()],
    );

    let target = t.get_configured_target("//a:b").expect("//a:b");
    let value = cc_toolchain_provider_value(&target);
    let provider = CcToolchainProvider::wrap(value.value()).unwrap_or_else(|e| panic!("{e}"));

    let coverage_files = provider
        .get_coverage_files()
        .unwrap_or_else(|e| panic!("EvalException: {e}"));
    let mut strings: Vec<String> = t
        .artifacts_to_strings(coverage_files.to_list().iter())
        .into_iter()
        .collect();
    strings.sort();
    assert_eq!(strings, ["src a/file1", "src a/file2"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java:420 CcToolchainProviderTest.testLlvmCoverageToolsDefined
#[test]
fn test_llvm_coverage_tools_defined() {
    let mut t = BuildViewTestCase::new();
    let cc_toolchain_config_builder = CcToolchainConfig::builder().with_tool_paths(&[
        ("gcc", "path-to-gcc-tool"),
        ("gcov-tool", "path-to-gcov-tool"),
        ("ar", "ar"),
        ("cpp", "cpp"),
        ("ld", "ld"),
        ("llvm-cov", "path-to-llvm-cov"),
        ("llvm-profdata", "path-to-llvm-profdata"),
        ("nm", "nm"),
        ("objdump", "objdump"),
        ("strip", "strip"),
    ]);
    coverage_a_build(
        &t,
        &cc_toolchain_config_builder
            .clone()
            .build()
            .get_cc_toolchain_config_rule(),
    );
    BazelMockCcSupport
        .setup_cc_toolchain_config_with(&t.mock_tools_config, cc_toolchain_config_builder);
    t.mock_tools_config.create(
        "a/cc_toolchain_config.bzl",
        &[&mock_cc_toolchain_config_bzl()],
    );
    t.use_configuration(&[
        "--collect_code_coverage",
        "--instrumentation_filter=//a[:/]",
    ]);

    let info = instrumented_files_info(&mut t, "//a:lib");
    let coverage_env = as_instrumented(&info).get_coverage_environment();

    assert!(coverage_env.contains_key("LLVM_COV"));
    assert!(!coverage_env["LLVM_COV"].is_empty());
    assert!(coverage_env.contains_key("LLVM_PROFDATA"));
    assert!(!coverage_env["LLVM_PROFDATA"].is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java:478 CcToolchainProviderTest.testLlvmCoverageToolsNotDefined
#[test]
fn test_llvm_coverage_tools_not_defined() {
    let mut t = BuildViewTestCase::new();
    let cc_toolchain_config_builder = CcToolchainConfig::builder().with_tool_paths(&[
        ("gcc", "path-to-gcc-tool"),
        ("gcov-tool", "path-to-gcov-tool"),
        ("ar", "ar"),
        ("cpp", "cpp"),
        // No paths for llvm-cov, llvm-profdata
        ("ld", "ld"),
        ("nm", "nm"),
        ("objdump", "objdump"),
        ("strip", "strip"),
    ]);
    coverage_a_build(
        &t,
        &cc_toolchain_config_builder
            .clone()
            .build()
            .get_cc_toolchain_config_rule(),
    );
    BazelMockCcSupport
        .setup_cc_toolchain_config_with(&t.mock_tools_config, cc_toolchain_config_builder);
    t.mock_tools_config.create(
        "a/cc_toolchain_config.bzl",
        &[&mock_cc_toolchain_config_bzl()],
    );
    t.use_configuration(&[
        "--collect_code_coverage",
        "--instrumentation_filter=//a[:/]",
    ]);

    let info = instrumented_files_info(&mut t, "//a:lib");
    let coverage_env = as_instrumented(&info).get_coverage_environment();

    assert!(!coverage_env.contains_key("LLVM_COV"));
    assert!(!coverage_env.contains_key("LLVM_PROFDATA"));
}

const ALIAS_AND_LIB_BUILD: &str = r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
load("@rules_cc//cc/toolchains:cc_toolchain_alias.bzl", "cc_toolchain_alias")
cc_toolchain_alias(name = "toolchain")

cc_library(
    name = "lib",
)
"#;

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java:533 CcToolchainProviderTest.testEnableCoveragePropagatesSupportFiles
#[test]
fn test_enable_coverage_propagates_support_files() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file("a/BUILD", &[ALIAS_AND_LIB_BUILD]);
    t.use_configuration(&[
        "--collect_code_coverage",
        "--instrumentation_filter=//a[:/]",
    ]);

    let toolchain = t
        .get_configured_target("//a:toolchain")
        .expect("//a:toolchain");
    let value = cc_toolchain_provider_value(&toolchain);
    let cc_toolchain_provider =
        CcToolchainProvider::wrap(value.value()).unwrap_or_else(|e| panic!("{e}"));
    let info = instrumented_files_info(&mut t, "//a:lib");
    let support_files = as_instrumented(&info)
        .get_coverage_support_files()
        .to_list();

    assert!(!support_files.is_empty());
    let coverage_files = cc_toolchain_provider
        .get_coverage_files()
        .unwrap_or_else(|e| panic!("EvalException: {e}"))
        .to_list();
    // Java: containsExactlyElementsIn (any order).
    assert_eq!(exec_paths(&support_files), exec_paths(&coverage_files));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java:558 CcToolchainProviderTest.testDisableCoverageDoesNotPropagateSupportFiles
#[test]
fn test_disable_coverage_does_not_propagate_support_files() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file("a/BUILD", &[ALIAS_AND_LIB_BUILD]);

    let info = instrumented_files_info(&mut t, "//a:lib");

    assert!(
        as_instrumented(&info)
            .get_coverage_support_files()
            .to_list()
            .is_empty()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java:578 CcToolchainProviderTest.testConfigWithMissingToolDefs
#[test]
fn test_config_with_missing_tool_defs() {
    let mut t = BuildViewTestCase::new();
    let config_rule = CcToolchainConfig::builder()
        .with_tool_paths(&[
            ("gcc", "path-to-gcc-tool"),
            ("ar", "ar"),
            ("cpp", "cpp"),
            ("gcov", "gcov"),
            ("ld", "ld"),
            ("nm", "nm"),
            ("objdump", "objdump"),
            // ("strip", "strip")
        ])
        .build()
        .get_cc_toolchain_config_rule();
    file_lines(
        &t,
        "a/BUILD",
        &a_build_with_toolchain_b(
            &[
                "load('@rules_cc//cc/toolchains:cc_toolchain.bzl', 'cc_toolchain')",
                "load(':cc_toolchain_config.bzl', 'cc_toolchain_config')",
            ],
            &config_rule,
            &[],
        ),
    );
    BazelMockCcSupport
        .setup_cc_toolchain_config_with(&t.mock_tools_config, CcToolchainConfig::builder());
    t.mock_tools_config.create(
        "a/cc_toolchain_config.bzl",
        &[&mock_cc_toolchain_config_bzl()],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//a:b");
    t.assert_contains_event("Tool path for 'strip' is missing");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java:622 CcToolchainProviderTest.testRuntimeLibsAttributesAreNotObligatory
#[test]
fn test_runtime_libs_attributes_are_not_obligatory() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "a/BUILD",
        &[
            r#"load("@rules_cc//cc/toolchains:cc_toolchain.bzl", "cc_toolchain")
load(":cc_toolchain_config.bzl", "cc_toolchain_config")

filegroup(name = "empty")

cc_toolchain(
    name = "b",
    all_files = ":empty",
    ar_files = ":empty",
    as_files = ":empty",
    compiler_files = ":empty",
    dwp_files = ":empty",
    linker_files = ":empty",
    objcopy_files = ":empty",
    strip_files = ":empty",
    toolchain_config = ":banana_config",
    toolchain_identifier = "banana",
)

cc_toolchain_config(name = "banana_config")
"#,
        ],
    );
    t.scratch
        .file("a/cc_toolchain_config.bzl", &[EMPTY_CC_TOOLCHAIN]);
    BazelMockCcSupport
        .setup_cc_toolchain_config_with(&t.mock_tools_config, CcToolchainConfig::builder());
    t.remove_fail_fast_handler();
    t.get_configured_target("//a:b");
    t.assert_no_events();
}

/// The `a/BUILD` of the two embedded-runtimes tests.
fn embedded_runtimes_a_build(
    t: &BuildViewTestCase,
    loads: &[&str],
    extra_toolchain_attrs: &[&str],
    features: &[&str],
) {
    let mut lines: Vec<String> = loads.iter().map(|s| s.to_string()).collect();
    for line in [
        "filegroup(name = 'empty')",
        "cc_binary(name = 'main', srcs = [ 'main.cc' ],)",
        "cc_binary(name = 'test', linkstatic = 0, srcs = [ 'test.cc' ],)",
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
    ] {
        lines.push(line.to_owned());
    }
    lines.extend(extra_toolchain_attrs.iter().map(|s| s.to_string()));
    for line in [
        "    toolchain_identifier = 'banana',",
        "    toolchain_config = ':k8-compiler_config',",
        ")",
    ] {
        lines.push(line.to_owned());
    }
    lines.push(
        CcToolchainConfig::builder()
            .with_features(features)
            .build()
            .get_cc_toolchain_config_rule(),
    );
    lines.push("toolchain(".to_owned());
    lines.push("  name = 'cc-toolchain-b',".to_owned());
    lines.push(format!(
        "  toolchain_type = '{TOOLS_REPOSITORY}//tools/cpp:toolchain_type',"
    ));
    for line in [
        "  toolchain = ':b',",
        "  target_compatible_with = [],",
        "  exec_compatible_with = [],",
        ")",
    ] {
        lines.push(line.to_owned());
    }
    file_lines(t, "a/BUILD", &lines);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java:655 CcToolchainProviderTest.testWhenStaticRuntimeLibAttributeMandatoryWhenSupportsEmbeddedRuntimes
#[test]
fn test_when_static_runtime_lib_attribute_mandatory_when_supports_embedded_runtimes() {
    let mut t = BuildViewTestCase::new();
    embedded_runtimes_a_build(
        &t,
        &[
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "load('@rules_cc//cc/toolchains:cc_toolchain.bzl', 'cc_toolchain')",
            "load(':cc_toolchain_config.bzl', 'cc_toolchain_config')",
        ],
        &[],
        &[STATIC_LINK_CPP_RUNTIMES],
    );
    BazelMockCcSupport
        .setup_cc_toolchain_config_with(&t.mock_tools_config, CcToolchainConfig::builder());
    t.mock_tools_config.create(
        "a/cc_toolchain_config.bzl",
        &[&mock_cc_toolchain_config_bzl()],
    );
    t.remove_fail_fast_handler();
    t.use_configuration(&[
        "--extra_toolchains=//a:cc-toolchain-b",
        &format!("--platforms={PLATFORM_LABEL}"),
        &format!("--host_platform={PLATFORM_LABEL}"),
    ]);
    assert!(t.get_configured_target("//a:main").is_none());
    t.assert_contains_event(
        "Toolchain supports embedded runtimes, but didn't provide static_runtime_lib attribute.",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcToolchainProviderTest.java:705 CcToolchainProviderTest.testWhenDynamicRuntimeLibAttributeMandatoryWhenSupportsEmbeddedRuntimes
#[test]
fn test_when_dynamic_runtime_lib_attribute_mandatory_when_supports_embedded_runtimes() {
    let mut t = BuildViewTestCase::new();
    embedded_runtimes_a_build(
        &t,
        &[
            "load(':cc_toolchain_config.bzl', 'cc_toolchain_config')",
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "load('@rules_cc//cc/toolchains:cc_toolchain.bzl', 'cc_toolchain')",
        ],
        &["    static_runtime_lib = ':empty',"],
        &[STATIC_LINK_CPP_RUNTIMES, SUPPORTS_DYNAMIC_LINKER],
    );
    BazelMockCcSupport
        .setup_cc_toolchain_config_with(&t.mock_tools_config, CcToolchainConfig::builder());
    t.mock_tools_config.create(
        "a/cc_toolchain_config.bzl",
        &[&mock_cc_toolchain_config_bzl()],
    );
    t.remove_fail_fast_handler();
    t.use_configuration(&[
        "--extra_toolchains=//a:cc-toolchain-b",
        &format!("--platforms={PLATFORM_LABEL}"),
        &format!("--host_platform={PLATFORM_LABEL}"),
        "--dynamic_mode=fully",
    ]);
    assert!(t.get_configured_target("//a:test").is_none());
    t.assert_contains_event(
        "Toolchain supports embedded runtimes, but didn't provide dynamic_runtime_lib attribute.",
    );
}
