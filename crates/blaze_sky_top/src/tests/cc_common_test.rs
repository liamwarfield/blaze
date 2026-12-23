//! Port of `src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java`: every
//! `@Test` method the pin runs.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:56 CcCommonTest

use std::collections::HashSet;

use blaze_actions::ActionRef;
use blaze_actions::Artifact;
use blaze_actions::actions::action::Action;
use blaze_actions::actions::action::CommandAction;
use blaze_actions::analysis::actions::spawn_action::SpawnAction;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::info::downcast_info;
use blaze_analysis::providers::file_provider::RunfilesProvider;
use blaze_analysis::providers::output_group_info::{FILES_TO_COMPILE, TEMP_FILES};
use blaze_analysis::providers::run_environment_info::RunEnvironmentInfo;
use blaze_analysis::rule::analysis_utils;
use blaze_cc_features::cpp_action_names::CppActionNames;
use blaze_cc_features::cpp_rule_classes;
use blaze_cmdline::PackageIdentifier;
use blaze_cmdline::repository_name::MAIN;
use blaze_packages::starlark_defs::builtin_providers::RUN_ENVIRONMENT_INFO;
use blaze_rules::cpp::cpp_compile_action::CppCompileAction;
use blaze_rules::cpp::cpp_file_types;
use blaze_sky_loading::package_manager::NoSuchPackageOrInterrupted;
use blaze_vfs::{ModifiedFileSet, PathFragment, Root};

use super::cc_library_configured_target_test::find_transitive_prerequisites_of;
use crate::testing::analysis_mock::{CONSTRAINTS_PACKAGE_ROOT, PLATFORM_LABEL};
use crate::testing::build_view_test_case::{
    get_executable, get_files_to_build, get_output_group, pretty_artifact_names,
};
use crate::testing::cpp::CcInfo;
use crate::testing::mock_cc_support::{BazelMockCcSupport, CcToolchainConfig};
use crate::testing::mock_tools_config::MockToolsConfig;
use crate::testing::{BuildViewTestCase, assert_contains_exactly, base_artifact_names};

// Three methods are ignored by Java itself at the pin (`@Ignore`, b/484481656); they are
// `java-ignored` rows of docs/not-ported.md and have no stub here:
// CcCommonTest.testCcLibraryBadIncludesWarnedAndIgnored (:779),
// CcCommonTest.testCcLibraryUplevelIncludesWarned (:795), CcCommonTest.testIncludeAbsoluteHeaders
// (:1053).

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:58 CcCommonTest.STATIC_LIB
const STATIC_LIB: &str = "statically/libstatically.a";

/// The test case with the `@Before` method's files.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:61 CcCommonTest.createBuildFiles
fn set_up() -> BuildViewTestCase {
    let t = BuildViewTestCase::new();
    t.scratch.file(
        "empty/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(name = "emptylib")

cc_binary(name = "emptybinary")
"#],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "foo",
    srcs = ["foo.cc"],
)
"#],
    );
    t.scratch.file(
        "bar/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "bar",
    srcs = ["bar.cc"],
)
"#],
    );
    t
}

/// `ActionsTestUtil.baseNamesOf(artifacts)`: the base names joined by single spaces.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:563 ActionsTestUtil.baseNamesOf
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:571 ActionsTestUtil.baseNamesOf
fn base_names_of(artifacts: &[Artifact]) -> String {
    base_artifact_names(artifacts.iter()).join(" ")
}

/// Truth's `containsAtLeast(expected...)` without `inOrder`.
fn assert_contains_at_least(actual: &[String], expected: &[&str]) {
    for e in expected {
        assert!(
            actual.iter().any(|a| a == e),
            "expected to contain at least {expected:?}, missing {e:?}, in {actual:?}"
        );
    }
}

/// `(SpawnAction) action`.
fn as_spawn_action(action: &ActionRef) -> &SpawnAction {
    action
        .as_any()
        .downcast_ref::<SpawnAction>()
        .unwrap_or_else(|| {
            panic!(
                "ClassCastException: {} is not a SpawnAction",
                action.pretty_print()
            )
        })
}

/// `getConfiguredTarget(label)` that must give a target.
fn configured_target(t: &mut BuildViewTestCase, label: &str) -> ConfiguredTarget {
    t.get_configured_target(label)
        .unwrap_or_else(|| panic!("no configured target {label}"))
}

/// `scratchConfiguredTarget(packageName, ruleName, lines...)` that must give a target.
fn scratch_configured_target(
    t: &mut BuildViewTestCase,
    package_name: &str,
    rule_name: &str,
    lines: &[&str],
) -> ConfiguredTarget {
    t.scratch_configured_target(package_name, rule_name, lines)
        .unwrap_or_else(|| panic!("no configured target //{package_name}:{rule_name}"))
}

/// `CcInfo.get(target).getCcCompilationContext().getDefines()`.
fn defines_of(target: &ConfiguredTarget) -> Vec<String> {
    CcInfo::get(target)
        // Java: CcInfo.get returns null, then `.getCcCompilationContext()` dereferences it.
        .expect("NullPointerException: no CcInfo")
        .get_cc_compilation_context()
        .get_defines()
}

/// `CcInfo.get(target).getCcLinkingContext().getDynamicLibrariesForRuntime(false).isEmpty()`.
fn has_no_dynamic_libraries_for_runtime(target: &ConfiguredTarget) -> bool {
    CcInfo::get(target)
        .expect("NullPointerException: no CcInfo")
        .get_cc_linking_context()
        .get_dynamic_libraries_for_runtime(/* linking_statically= */ false)
        .is_empty()
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:95 CcCommonTest.testSameCcFileTwice
#[test]
fn test_same_cc_file_twice() {
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "a",
    srcs = [
        "a1",
        "a2",
    ],
)

filegroup(
    name = "a1",
    srcs = ["a.cc"],
)

filegroup(
    name = "a2",
    srcs = ["a.cc"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//a:a");
    t.assert_contains_event("Artifact 'a/a.cc' is duplicated");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:124 CcCommonTest.testSameHeaderFileTwice
#[test]
fn test_same_header_file_twice() {
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
package(features = ["parse_headers"])

cc_library(
    name = "a",
    srcs = [
        "a.cc",
        "a1",
        "a2",
    ],
)

filegroup(
    name = "a1",
    srcs = ["a.h"],
)

filegroup(
    name = "a2",
    srcs = ["a.h"],
)
"#],
    );
    t.remove_fail_fast_handler();
    t.get_configured_target("//a:a");
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:156 CcCommonTest.testEmptyLibrary
#[test]
fn test_empty_library() {
    let mut t = set_up();
    let emptylib = configured_target(&mut t, "//empty:emptylib");
    // An empty library gets a .a but no .so (a .so costs startup time at run time).
    assert!(has_no_dynamic_libraries_for_runtime(&emptylib));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:170 CcCommonTest.testEmptyBinary
#[test]
fn test_empty_binary() {
    let mut t = set_up();
    let emptybin = configured_target(&mut t, "//empty:emptybinary");
    assert_eq!(
        base_names_of(&get_files_to_build(&emptybin).to_list()),
        "emptybinary"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:176 CcCommonTest.getCopts
fn get_copts(t: &mut BuildViewTestCase, target: &str) -> Vec<String> {
    let c_lib = configured_target(t, target);
    let object = get_output_group(&c_lib, FILES_TO_COMPILE)
        .get_singleton()
        .clone();
    let action = t
        .get_generating_action(&object)
        .expect("a generating action");
    let compile_action = action
        .as_any()
        .downcast_ref::<CppCompileAction>()
        .expect("ClassCastException: CppCompileAction");
    compile_action
        .get_compiler_options()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"))
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:184 CcCommonTest.testCopts
#[test]
fn test_copts() {
    let mut t = set_up();
    t.scratch.file(
        "copts/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "c_lib",
    srcs = ["foo.cc"],
    copts = [
        "-Wmy-warning",
        "-frun-faster",
    ],
)
"#],
    );
    assert_contains_at_least(
        &get_copts(&mut t, "//copts:c_lib"),
        &["-Wmy-warning", "-frun-faster"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:202 CcCommonTest.testCoptsTokenization
#[test]
fn test_copts_tokenization() {
    let mut t = set_up();
    t.scratch.file(
        "copts/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "c_lib",
    srcs = ["foo.cc"],
    copts = ["-Wmy-warning -frun-faster"],
)
"#],
    );
    let copts = get_copts(&mut t, "//copts:c_lib");
    assert_contains_at_least(&copts, &["-Wmy-warning", "-frun-faster"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:218 CcCommonTest.testCoptsNoTokenization
#[test]
fn test_copts_no_tokenization() {
    let mut t = set_up();
    t.scratch.file(
        "copts/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
package(features = ["no_copts_tokenization"])

cc_library(
    name = "c_lib",
    srcs = ["foo.cc"],
    copts = ["-Wmy-warning -frun-faster"],
)
"#],
    );
    let copts = get_copts(&mut t, "//copts:c_lib");
    assert_contains_at_least(&copts, &["-Wmy-warning -frun-faster"]);
}

/// `.a` files in `cc_library` srcs when linking dynamically: an `.a` without an `.so` is linked
/// in; with both, only the `.so`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:242 CcCommonTest.testArchiveInCcLibrarySrcs
#[test]
fn test_archive_in_cc_library_srcs() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER]),
    );
    t.use_configuration(&[&format!("--platforms={PLATFORM_LABEL}")]);
    let archive_in_srcs_test = scratch_configured_target(
        &mut t,
        "archive_in_srcs",
        "archive_in_srcs_test",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "load('@rules_cc//cc:cc_test.bzl', 'cc_test')",
            "cc_test(name = 'archive_in_srcs_test',",
            "           srcs = ['archive_in_srcs_test.cc'],",
            "           deps = [':archive_in_srcs_lib'],",
            "           linkstatic = 0,)",
            "cc_library(name = 'archive_in_srcs_lib',",
            "           srcs = ['libstatic.a', 'libboth.a', 'libboth.so'])",
        ],
    );
    let artifact_names =
        base_artifact_names(get_linker_inputs(&mut t, &archive_in_srcs_test).iter());
    assert_contains_at_least(&artifact_names, &["libboth.so", "libstatic.a"]);
    assert!(
        !artifact_names.iter().any(|n| n == "libboth.a"),
        "{artifact_names:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:266 CcCommonTest.getLinkerInputs
fn get_linker_inputs(t: &mut BuildViewTestCase, target: &ConfiguredTarget) -> Vec<Artifact> {
    let executable = get_executable(target).expect("NullPointerException: no executable");
    let action = t
        .get_generating_action(&executable)
        .expect("a generating action");
    as_spawn_action(&action).get_inputs().to_list().to_vec()
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:273 CcCommonTest.testDylibLibrarySuffixIsStripped
#[test]
fn test_dylib_library_suffix_is_stripped() {
    let mut t = set_up();
    let archive_in_srcs_test = scratch_configured_target(
        &mut t,
        "archive_in_src_darwin",
        "archive_in_srcs",
        &[
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "cc_binary(name = 'archive_in_srcs',",
            "    srcs = ['libarchive.34.dylib'])",
        ],
    );
    let executable = get_executable(&archive_in_srcs_test).expect("NullPointerException");
    let action = t
        .get_generating_action(&executable)
        .expect("a generating action");
    let arguments = as_spawn_action(&action)
        .get_arguments()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"));
    assert!(
        arguments.iter().any(|a| a == "-larchive.34"),
        "{arguments:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:288 CcCommonTest.testLinkStaticStatically
#[test]
fn test_link_static_statically() {
    let mut t = set_up();
    let statically = scratch_configured_target(
        &mut t,
        "statically",
        "statically",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'statically',",
            "           srcs = ['statically.cc'],",
            "           linkstatic=1)",
        ],
    );
    assert!(has_no_dynamic_libraries_for_runtime(&statically));
    let statically_dot_a = get_files_to_build(&statically).get_singleton().clone();
    let action = t
        .get_generating_action(&statically_dot_a)
        .expect("a generating action");
    assert_eq!(action.get_mnemonic(), "CppArchive");
    let dot_a_path = statically_dot_a.get_exec_path();
    assert!(
        dot_a_path.get_path_string().ends_with(STATIC_LIB),
        "{}",
        dot_a_path.get_path_string()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:310 CcCommonTest.testIsolatedDefines
#[test]
fn test_isolated_defines() {
    let mut t = set_up();
    let isolated_defines = scratch_configured_target(
        &mut t,
        "isolated_defines",
        "defineslib",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'defineslib',",
            "           srcs = ['defines.cc'],",
            "           defines = ['FOO', 'BAR'])",
        ],
    );
    assert_eq!(defines_of(&isolated_defines), vec!["FOO", "BAR"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:325 CcCommonTest.testExpandedDefinesAgainstDeps
#[test]
fn test_expanded_defines_against_deps() {
    let mut t = set_up();
    let expanded_defines = scratch_configured_target(
        &mut t,
        "expanded_defines",
        "expand_deps",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'expand_deps',",
            "           srcs = ['defines.cc'],",
            "           deps = ['//foo'],",
            "           defines = ['FOO=$(location //foo)'])",
        ],
    );
    let bin_fragment = t.get_rule_context(&expanded_defines).get_bin_fragment();
    let expected = format!("FOO={}/foo/libfoo.a", bin_fragment.get_path_string());
    assert_contains_exactly(&defines_of(&expanded_defines), &[&expected]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:341 CcCommonTest.testExpandedDefinesAgainstSrcs
#[test]
fn test_expanded_defines_against_srcs() {
    let mut t = set_up();
    let expanded_defines = scratch_configured_target(
        &mut t,
        "expanded_defines",
        "expand_srcs",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'expand_srcs',",
            "           srcs = ['defines.cc'],",
            "           defines = ['FOO=$(location defines.cc)'])",
        ],
    );
    assert_contains_exactly(
        &defines_of(&expanded_defines),
        &["FOO=expanded_defines/defines.cc"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:355 CcCommonTest.testExpandedDefinesAgainstData
#[test]
fn test_expanded_defines_against_data() {
    let mut t = set_up();
    t.scratch.file(
        "data/BUILD",
        &["filegroup(name = 'data', srcs = ['data.txt'])"],
    );
    let expanded_defines = scratch_configured_target(
        &mut t,
        "expanded_defines",
        "expand_srcs",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'expand_srcs',",
            "           srcs = ['defines.cc'],",
            "           data = ['//data'],",
            "           defines = ['FOO=$(location //data)'])",
        ],
    );
    assert_contains_exactly(&defines_of(&expanded_defines), &["FOO=data/data.txt"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:371 CcCommonTest.testExpandedDefinesDuplicateTargets
#[test]
fn test_expanded_defines_duplicate_targets() {
    let mut t = set_up();
    t.scratch.file(
        "data/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'a', srcs = ['foo.cc'])",
        ],
    );
    let expanded_defines = scratch_configured_target(
        &mut t,
        "expanded_defines",
        "expand_srcs",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'expand_srcs',",
            "           srcs = ['defines.cc'],",
            "           data = ['//data:a'],",
            "           deps = ['//data:a'],",
            "           defines = ['FOO=$(location //data:a)'])",
        ],
    );
    let dep = configured_target(&mut t, "//data:a");
    let dep_path = get_files_to_build(&dep)
        .get_singleton()
        .get_exec_path_string()
        .to_string();
    let expected = format!("FOO={dep_path}");
    assert_contains_exactly(&defines_of(&expanded_defines), &[&expected]);
}

/// The body of `testStartEndLib` and `testStartEndLibThroughFeature`, which differ only in
/// reaching the mock support through `getAnalysisMock()` or `AnalysisMock.get()` and in the
/// second's assertion message.
fn check_start_end_lib(with_message: bool) {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::SUPPORTS_START_END_LIB]),
    );
    t.use_configuration(&["--start_end_lib"]);
    t.scratch.file(
        "test/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "lib",
    srcs = ["lib.c"],
)

cc_binary(
    name = "bin",
    srcs = ["bin.c"],
)
"#],
    );
    let target = configured_target(&mut t, "//test:bin");
    let executable = get_executable(&target).expect("NullPointerException: no executable");
    let action = t
        .get_generating_action(&executable)
        .expect("a generating action");
    for input in as_spawn_action(&action).get_inputs().to_list().iter() {
        let name = input.get_filename();
        let not_an_archive =
            !cpp_file_types::ARCHIVE.apply(name) && !cpp_file_types::PIC_ARCHIVE.apply(name);
        if with_message {
            assert!(not_an_archive, "Expect '{name}' not to be an archive");
        } else {
            assert!(not_an_archive);
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:393 CcCommonTest.testStartEndLib
#[test]
fn test_start_end_lib() {
    check_start_end_lib(false);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:426 CcCommonTest.testStartEndLibThroughFeature
#[test]
fn test_start_end_lib_through_feature() {
    check_start_end_lib(true);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:460 CcCommonTest.testTempsWithDifferentExtensions
#[test]
fn test_temps_with_different_extensions() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::SUPPORTS_PIC]),
    );
    t.invalidate_packages();
    t.use_configuration(&[&format!("--platforms={PLATFORM_LABEL}"), "--save_temps"]);
    t.scratch.file(
        "ananas/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "ananas",
    srcs = [
        "1.c",
        "2.cc",
        "3.cpp",
        "4.S",
        "5.h",
        "6.hpp",
        "7.inc",
        "8.inl",
        "9.tlh",
        "A.tli",
    ],
)
"#],
    );

    let ananas = configured_target(&mut t, "//ananas:ananas");
    let temps = base_artifact_names(get_output_group(&ananas, TEMP_FILES).to_list().iter());
    assert_contains_exactly(
        &temps,
        &[
            "1.pic.i", "1.pic.s", "2.pic.ii", "2.pic.s", "3.pic.ii", "3.pic.s",
        ],
    );
}

/// `assertTempsForTarget(testTarget).containsExactly(expected...)`: the base names of the
/// `TEMP_FILES` output group of `test_target` built with `--save_temps`, checked under the
/// message `k8`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:502 CcCommonTest.assertTempsForTarget
fn assert_temps_for_target(t: &mut BuildViewTestCase, test_target: &str, expected: &[&str]) {
    t.use_configuration(&["--save_temps"]);
    let target = t.get_configured_target(test_target);
    assert!(target.is_some(), "expected not to be null");
    let target = target.unwrap();

    let temps = base_artifact_names(get_output_group(&target, TEMP_FILES).to_list().iter());

    let mut actual_sorted: Vec<&str> = temps.iter().map(String::as_str).collect();
    let mut expected_sorted = expected.to_vec();
    actual_sorted.sort();
    expected_sorted.sort();
    assert_eq!(
        actual_sorted, expected_sorted,
        "k8: containsExactly({expected:?}) of {temps:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:515 CcCommonTest.testTempsForCcWithPic
#[test]
fn test_temps_for_cc_with_pic() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::SUPPORTS_PIC]),
    );
    t.invalidate_packages();
    assert_temps_for_target(&mut t, "//foo:foo", &["foo.pic.ii", "foo.pic.s"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:525 CcCommonTest.testTempsForCcWithoutPic
#[test]
fn test_temps_for_cc_without_pic() {
    let mut t = set_up();
    assert_temps_for_target(&mut t, "//foo:foo", &["foo.ii", "foo.s"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:530 CcCommonTest.testTempsForCWithPic
#[test]
fn test_temps_for_c_with_pic() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::SUPPORTS_PIC]),
    );
    t.invalidate_packages();
    t.use_configuration(&[]);

    t.scratch.file(
        "csrc/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='csrc', srcs=['foo.c'])",
        ],
    );
    assert_temps_for_target(&mut t, "//csrc:csrc", &["foo.pic.i", "foo.pic.s"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:546 CcCommonTest.testTempsForCWithoutPic
#[test]
fn test_temps_for_c_without_pic() {
    let mut t = set_up();
    t.scratch.file(
        "csrc/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='csrc', srcs=['foo.c'])",
        ],
    );
    assert_temps_for_target(&mut t, "//csrc:csrc", &["foo.i", "foo.s"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:555 CcCommonTest.testAlwaysLinkYieldsLo
#[test]
fn test_always_link_yields_lo() {
    let mut t = set_up();
    let always_link = scratch_configured_target(
        &mut t,
        "always_link",
        "always_link",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'always_link',",
            "           alwayslink = 1,",
            "           srcs = ['always_link.cc'])",
        ],
    );
    let names = base_names_of(&get_files_to_build(&always_link).to_list());
    assert!(names.contains("libalways_link.lo"), "{names:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:568 CcCommonTest.testPicModeAssembly
#[test]
fn test_pic_mode_assembly() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_features(&[cpp_rule_classes::SUPPORTS_PIC, cpp_rule_classes::PIC]),
    );
    t.invalidate_packages();
    t.use_configuration(&[&format!("--platforms={PLATFORM_LABEL}")]);
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='preprocess', srcs=['preprocess.S'])",
        ],
    );
    let action = get_cpp_compile_action(&mut t, "//a:preprocess");
    let compile_action = action
        .as_any()
        .downcast_ref::<CppCompileAction>()
        .expect("ClassCastException: CppCompileAction");
    let argv = compile_action
        .get_arguments()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"));
    assert!(argv.iter().any(|a| a == "-fPIC"), "{argv:?}");
}

/// `getCppCompileAction(label)`: the first `CppCompileAction` behind the first file to build.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:585 CcCommonTest.getCppCompileAction
fn get_cpp_compile_action(t: &mut BuildViewTestCase, label: &str) -> ActionRef {
    let target = configured_target(t, label);
    let first = get_files_to_build(&target)
        .to_list()
        .first()
        .cloned()
        .expect("IndexOutOfBoundsException: no file to build");
    let compilation_steps = find_transitive_prerequisites_of(t, first);
    compilation_steps
        .into_iter()
        .next()
        .expect("IndexOutOfBoundsException: no CppCompileAction")
}

/// `assertThat(actual).containsExactlyElementsIn(expected)` for path lists (any order, the same
/// number of each).
fn assert_paths_contain_exactly(actual: &[PathFragment], expected: &[PathFragment]) {
    let mut a: Vec<String> = actual
        .iter()
        .map(|p| p.get_path_string().to_string())
        .collect();
    let mut e: Vec<String> = expected
        .iter()
        .map(|p| p.get_path_string().to_string())
        .collect();
    a.sort();
    e.sort();
    assert_eq!(a, e, "containsExactlyElementsIn");
}

/// `CcInfo.get(target).getCcCompilationContext()`.
fn compilation_context_of(
    target: &ConfiguredTarget,
) -> blaze_rules::cpp::cc_compilation_context::CcCompilationContext {
    CcInfo::get(target)
        .expect("NullPointerException: no CcInfo")
        .get_cc_compilation_context()
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:595 CcCommonTest.testIsolatedIncludes
#[test]
fn test_isolated_includes() {
    let mut t = set_up();
    // The (immediate) effect of declaring the includes attribute on a cc_library.
    t.scratch.file(
        "bang/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "bang",
    srcs = ["bang.cc"],
    includes = ["bang_includes"],
)
"#],
    );

    let foo = configured_target(&mut t, "//bang:bang");

    let includes_root = "bang/bang_includes";
    let include_dirs = compilation_context_of(&foo).get_include_dirs();
    let expected = [
        PathFragment::create(includes_root),
        t.get_target_configuration()
            .get_genfiles_fragment(&MAIN)
            .get_relative_str(includes_root),
    ];
    for e in &expected {
        assert!(
            include_dirs.contains(e),
            "containsAtLeast: missing {e:?} in {include_dirs:?}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:620 CcCommonTest.testDisabledGenfilesDontShowUpInSystemIncludePaths
#[test]
fn test_disabled_genfiles_dont_show_up_in_system_include_paths() {
    let mut t = set_up();
    t.scratch.file(
        "bang/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "bang",
    srcs = ["bang.cc"],
    includes = ["bang_includes"],
)
"#],
    );
    let includes_root = "bang/bang_includes";

    t.use_configuration(&["--noincompatible_merge_genfiles_directory"]);
    let foo = configured_target(&mut t, "//bang:bang");
    let genfiles_dir = t
        .get_target_configuration()
        .get_genfiles_fragment(&MAIN)
        .get_relative_str(includes_root);
    let include_dirs = compilation_context_of(&foo).get_include_dirs();
    assert!(
        include_dirs.contains(&genfiles_dir),
        "{genfiles_dir:?} in {include_dirs:?}"
    );

    t.use_configuration(&["--incompatible_merge_genfiles_directory"]);
    let foo = configured_target(&mut t, "//bang:bang");
    let include_dirs = compilation_context_of(&foo).get_include_dirs();
    assert!(
        !include_dirs.contains(&genfiles_dir),
        "{genfiles_dir:?} not in {include_dirs:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:646 CcCommonTest.testUseIsystemForIncludes
#[test]
fn test_use_isystem_for_includes() {
    let mut t = set_up();
    // The effect of using `-isystem` for include paths.
    t.use_configuration(&[
        "--incompatible_merge_genfiles_directory=false",
        "--features=system_include_paths",
    ]);
    t.scratch.file(
        "no_includes/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "no_includes",
    srcs = ["no_includes.cc"],
)
"#],
    );
    let no_includes = configured_target(&mut t, "//no_includes:no_includes");

    t.scratch.file(
        "bang/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "bang",
    srcs = ["bang.cc"],
    includes = ["bang_includes"],
    features = ["system_include_paths"],
)
"#],
    );

    let foo = configured_target(&mut t, "//bang:bang");

    let includes_root = "bang/bang_includes";
    let target_config = t.get_target_configuration();
    let mut expected = compilation_context_of(&no_includes).get_system_include_dirs();
    expected.push(PathFragment::create(includes_root));
    expected.push(
        target_config
            .get_genfiles_fragment(&MAIN)
            .get_relative_str(includes_root),
    );
    expected.push(
        target_config
            .get_bin_fragment(&MAIN)
            .get_relative_str(includes_root),
    );
    assert_paths_contain_exactly(
        &compilation_context_of(&foo).get_system_include_dirs(),
        &expected,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:688 CcCommonTest.testUseIForIncludes
#[test]
fn test_use_i_for_includes() {
    let mut t = set_up();
    // Includes use -I without the alternative feature (system_include_paths).
    t.use_configuration(&["--incompatible_merge_genfiles_directory=false"]);
    t.scratch.file(
        "no_includes/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "no_includes",
    srcs = ["no_includes.cc"],
)
"#],
    );
    let no_includes = configured_target(&mut t, "//no_includes:no_includes");

    t.scratch.file(
        "bang/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "bang",
    srcs = ["bang.cc"],
    includes = ["bang_includes"],
)
"#],
    );

    let foo = configured_target(&mut t, "//bang:bang");

    let includes_root = "bang/bang_includes";
    let target_config = t.get_target_configuration();
    let mut expected = compilation_context_of(&no_includes).get_include_dirs();
    expected.push(PathFragment::create(includes_root));
    expected.push(
        target_config
            .get_genfiles_fragment(&MAIN)
            .get_relative_str(includes_root),
    );
    expected.push(
        target_config
            .get_bin_fragment(&MAIN)
            .get_relative_str(includes_root),
    );
    assert_paths_contain_exactly(&compilation_context_of(&foo).get_include_dirs(), &expected);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:728 CcCommonTest.testCcTestDisallowsAlwaysLink
#[test]
fn test_cc_test_disallows_always_link() {
    let mut t = set_up();
    t.scratch.file(
        "cc/common/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
load("@rules_cc//cc:cc_test.bzl", "cc_test")
cc_library(
    name = "lib1",
    srcs = ["foo1.cc"],
    deps = ["//left"],
)

cc_test(
    name = "testlib",
    deps = [":lib1"],
    alwayslink = 1,
)
"#],
    );
    t.remove_fail_fast_handler();
    let reporter = t.event_handler();
    let result = t.skyframe_executor().get_package_manager().get_package(
        reporter,
        &PackageIdentifier::create_in_main_repo_str("cc/common"),
    );
    match result {
        Ok(_) => {}
        Err(NoSuchPackageOrInterrupted::NoSuchPackage(_)) => panic!("NoSuchPackageException"),
        Err(NoSuchPackageOrInterrupted::Interrupted) => panic!("InterruptedException"),
    }
    t.assert_contains_event(
        "//cc/common:testlib: no such attribute 'alwayslink' in 'cc_test' rule",
    );
}

/// `collectRunfiles(target)`: the artifacts of the default runfiles, none without a
/// `RunfilesProvider`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1836 BuildViewTestCase.collectRunfiles
fn collect_runfiles(target: &ConfiguredTarget) -> Vec<Artifact> {
    match target.get_provider::<RunfilesProvider>() {
        Some(runfiles_provider) => runfiles_provider
            .get_default_runfiles()
            .get_all_artifacts()
            .to_list()
            .to_vec(),
        None => Vec::new(),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:753 CcCommonTest.testCcTestBuiltWithFissionHasDwp
#[test]
fn test_cc_test_built_with_fission_has_dwp() {
    let mut t = set_up();
    // cc_tests built statically and with Fission have the .dwp file in their runfiles.
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::PER_OBJECT_DEBUG_INFO]),
    );
    t.use_configuration(&[
        &format!("--platforms={PLATFORM_LABEL}"),
        "--build_test_dwp",
        "--dynamic_mode=off",
        "--fission=yes",
    ]);
    let target = scratch_configured_target(
        &mut t,
        "mypackage",
        "mytest",
        &[
            "load('@rules_cc//cc:cc_test.bzl', 'cc_test')",
            "cc_test(name = 'mytest', srcs = ['mytest.cc'])",
        ],
    );

    let runfiles = collect_runfiles(&target);
    let names = base_artifact_names(runfiles.iter());
    assert!(names.iter().any(|n| n == "mytest.dwp"), "{names:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:812 CcCommonTest.testCcLibraryThirdPartyIncludesNotWarned
#[test]
fn test_cc_library_third_party_includes_not_warned() {
    let mut t = set_up();
    t.event_collector.clear();
    let target = t.scratch_configured_target(
        "third_party/pkg",
        "lib",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "licenses(['unencumbered'])",
            "cc_library(name = 'lib',",
            "           srcs = ['foo.cc'],",
            "           includes = ['./'])",
        ],
    );
    assert!(!BuildViewTestCase::has_errors(target.as_ref()));
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:828 CcCommonTest.testCcLibraryExternalIncludesNotWarned
#[test]
fn test_cc_library_external_includes_not_warned() {
    let mut t = set_up();
    t.event_collector.clear();
    // PORT: Java's `/foo` is on the test's in-memory file system; Blaze's tests use the real one,
    // so the repository is `foo` next to the workspace, in the test's own directory (as in
    // compile_build_variables_test.rs).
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
        .resolve(&format!("{foo}/bar"))
        .create_directory_and_parents()
        .expect("IOException");
    t.scratch
        .file(&format!("{foo}/MODULE.bazel"), &["module(name = 'pkg')"]);
    BazelMockCcSupport.setup(&MockToolsConfig::new(t.scratch.resolve(&foo)));
    t.scratch.file(
        &format!("{foo}/bar/BUILD"),
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "lib",
    srcs = ["foo.cc"],
    includes = ["./"],
)
"#],
    );
    let target_config = t.get_target_configuration();
    let target = t.get_configured_target_in("@@pkg+//bar:lib", Some(&target_config));
    assert!(!BuildViewTestCase::has_errors(target.as_ref()));
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:859 CcCommonTest.testCcLibraryRootIncludesError
#[test]
fn test_cc_library_root_includes_error() {
    let mut t = set_up();
    t.check_error(
        "third_party/root",
        "lib",
        // message:
        "attribute includes: '../..' resolves to the workspace root, which would allow this rule \
         and all of its transitive dependents to include any file in your workspace. Please \
         include only what you need",
        // build file:
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "licenses(['unencumbered'])",
            "cc_library(name = 'lib',",
            "           srcs = ['foo.cc'],",
            "           includes = ['../..'])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:876 CcCommonTest.testStaticallyLinkedBinaryNeedsSharedObject
#[test]
fn test_statically_linked_binary_needs_shared_object() {
    let mut t = set_up();
    t.scratch.file(
        "third_party/sophos/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
licenses(["notice"])

cc_library(
    name = "savi",
    srcs = ["lib/libsavi.so"],
)
"#],
    );
    let wrapsophos = scratch_configured_target(
        &mut t,
        "quality/malware/support",
        "wrapsophos",
        &[
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'sophosengine',",
            "           srcs = [ 'sophosengine.cc' ],",
            "           deps = [ '//third_party/sophos:savi' ])",
            "cc_binary(name = 'wrapsophos',",
            "          srcs = [ 'wrapsophos.cc' ],",
            "          deps = [ ':sophosengine' ],",
            "          linkstatic=1)",
        ],
    );

    let artifact_names = base_artifact_names(get_linker_inputs(&mut t, &wrapsophos).iter());
    assert!(
        artifact_names.iter().any(|n| n == "libsavi.so"),
        "{artifact_names:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:907 CcCommonTest.testExpandLabelInLinkoptsAgainstSrc
#[test]
fn test_expand_label_in_linkopts_against_src() {
    let mut t = set_up();
    t.scratch.file(
        "coolthing/BUILD",
        &[r#"genrule(
    name = "build-that",
    srcs = ["foo"],
    outs = ["nicelib.a"],
    cmd = "cat  $< > $@",
)
"#],
    );
    // In reality the linkopts might contain several externally-provided '.a' files with cyclic
    // dependencies amongst them; here it suffices that one label in linkopts was resolved.
    t.scratch.file(
        "myapp/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
cc_binary(
    name = "myapp",
    srcs = ["//coolthing:nicelib.a"],
    linkopts = ["//coolthing:nicelib.a"],
)
"#],
    );
    let the_lib = configured_target(&mut t, "//coolthing:build-that");
    let the_app = configured_target(&mut t, "//myapp:myapp");
    // No warnings about the linkopt.
    t.assert_no_events();
    // The binary depends on the static lib.
    let link_action = t
        .get_generating_action(get_files_to_build(&the_app).get_singleton())
        .expect("a generating action");
    let inputs: HashSet<Artifact> = link_action.get_inputs().to_list().iter().cloned().collect();
    for file in get_files_to_build(&the_lib).to_list().iter() {
        assert!(
            inputs.contains(file),
            "containsAtLeastElementsIn: missing {}",
            file.get_exec_path_string()
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:942 CcCommonTest.testCcLibraryWithDashStaticOnDarwin
#[test]
fn test_cc_library_with_dash_static_on_darwin() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_for_cpu(&t.mock_tools_config, &["darwin_x86_64"]);
    t.mock_tools_config.create(
        "platforms/BUILD",
        &[
            "platform(",
            "  name = 'darwin_x86_64',",
            "  constraint_values = [",
            &format!("    '{CONSTRAINTS_PACKAGE_ROOT}os:macos',"),
            &format!("    '{CONSTRAINTS_PACKAGE_ROOT}cpu:x86_64',"),
            "  ],",
            ")",
        ],
    );
    t.use_configuration(&["--platforms=//platforms:darwin_x86_64"]);

    t.check_error(
        "badlib",
        "lib_with_dash_static",
        // message:
        "in linkopts attribute of cc_library rule @@//badlib:lib_with_dash_static: Apple builds \
         do not support statically linked binaries",
        // build file:
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'lib_with_dash_static',",
            "   srcs = [ 'ok.cc' ],",
            "   linkopts = [ '-static' ])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:969 CcCommonTest.testStampTests_enabled
#[test]
fn test_stamp_tests_enabled() {
    let mut t = set_up();
    write_stamp_test_files(&t);

    t.use_configuration(&["--stamp"]);
    assert_stamping(&mut t, false, "//test:a");
    assert_stamping(&mut t, false, "//test:b");
    assert_stamping(&mut t, true, "//test:c");
    assert_stamping(&mut t, true, "//test:d");
    assert_stamping(&mut t, false, "//test:e");
    assert_stamping(&mut t, true, "//test:f");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:982 CcCommonTest.testStampTests_disabled
#[test]
fn test_stamp_tests_disabled() {
    let mut t = set_up();
    write_stamp_test_files(&t);

    t.use_configuration(&["--nostamp"]);
    assert_stamping(&mut t, false, "//test:a");
    assert_stamping(&mut t, false, "//test:b");
    assert_stamping(&mut t, true, "//test:c");
    assert_stamping(&mut t, false, "//test:d");
    assert_stamping(&mut t, false, "//test:e");
    assert_stamping(&mut t, true, "//test:f");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:994 CcCommonTest.writeStampTestFiles
fn write_stamp_test_files(t: &BuildViewTestCase) {
    t.scratch.file(
        "test/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("@rules_cc//cc:cc_test.bzl", "cc_test")
cc_test(
    name = "a",
    srcs = ["a.cc"],
)

cc_test(
    name = "b",
    srcs = ["b.cc"],
    stamp = 0,
)

cc_test(
    name = "c",
    srcs = ["c.cc"],
    stamp = 1,
)

cc_binary(
    name = "d",
    srcs = ["d.cc"],
)

cc_binary(
    name = "e",
    srcs = ["e.cc"],
    stamp = 0,
)

cc_binary(
    name = "f",
    srcs = ["f.cc"],
    stamp = 1,
)
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1036 CcCommonTest.assertStamping
fn assert_stamping(t: &mut BuildViewTestCase, enabled: bool, label: &str) {
    let target = configured_target(t, label);
    let rule_context = t.get_rule_context(&target);
    assert_eq!(
        analysis_utils::is_stamping_enabled(&rule_context),
        enabled,
        "{label}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1042 CcCommonTest.testIncludeRelativeHeadersAboveExecRoot
#[test]
fn test_include_relative_headers_above_exec_root() {
    let mut t = set_up();
    t.check_error(
        "test",
        "bad_relative_include",
        "Path references a path above the execution root.",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='bad_relative_include', srcs=[], includes=['../..'])",
        ],
    );
}

/// Shared libraries of the form "libfoo.so.1.2" are permitted within "srcs".
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1064 CcCommonTest.testVersionedSharedLibrarySupport
#[test]
fn test_versioned_shared_library_support() {
    let mut t = set_up();
    let target = scratch_configured_target(
        &mut t,
        "mypackage",
        "mybinary",
        &[
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_binary(name = 'mybinary',",
            "           srcs = ['mybinary.cc'],",
            "           deps = [':mylib'])",
            "cc_library(name = 'mylib',",
            "           srcs = ['libshared.so', 'libshared.so.1.1', 'foo.cc'])",
        ],
    );
    let artifact_names = base_artifact_names(get_linker_inputs(&mut t, &target).iter());
    assert_contains_at_least(&artifact_names, &["libshared.so", "libshared.so.1.1"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1081 CcCommonTest.testLibraryInHdrs
#[test]
fn test_library_in_hdrs() {
    let mut t = set_up();
    scratch_configured_target(
        &mut t,
        "a",
        "a",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='a', srcs=['a.cc'], hdrs=[':b'])",
            "cc_library(name='b', srcs=['b.cc'])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1091 CcCommonTest.testExpandedLinkopts
#[test]
fn test_expanded_linkopts() {
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
genrule(
    name = "linker",
    outs = ["a.lds"],
    cmd = "generate",
)

cc_binary(
    name = "bin",
    srcs = ["b.cc"],
    linkopts = ["-Wl,@$(location a.lds)"],
    deps = ["a.lds"],
)
"#],
    );
    let target = configured_target(&mut t, "//a:bin");
    let action = t
        .get_generating_action(get_files_to_build(&target).get_singleton())
        .expect("a generating action");
    let arguments = as_spawn_action(&action)
        .get_arguments()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"));
    let expected = format!(
        "-Wl,@{}/a/a.lds",
        t.get_target_configuration()
            .get_genfiles_directory(&MAIN)
            .get_exec_path()
            .get_path_string()
    );
    assert!(arguments.contains(&expected), "{expected} in {arguments:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1122 CcCommonTest.testExpandedEnv
#[test]
fn test_expanded_env() {
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_cc//cc:cc_test.bzl", "cc_test")
genrule(
    name = "linker",
    outs = ["a.lds"],
    cmd = "generate",
)

cc_test(
    name = "bin_test",
    srcs = ["b.cc"],
    env = {"SOME_KEY": "-Wl,@$(location a.lds)"},
    deps = ["a.lds"],
)
"#],
    );
    let starlark_target = configured_target(&mut t, "//a:bin_test");
    let provider = starlark_target
        .get(&RUN_ENVIRONMENT_INFO.key())
        .expect("NullPointerException: RunEnvironmentInfo");
    let provider = downcast_info::<RunEnvironmentInfo>(&provider)
        .expect("ClassCastException: not a RunEnvironmentInfo");
    let environment = provider.get_environment();
    assert_eq!(
        environment.get("SOME_KEY").map(String::as_str),
        Some("-Wl,@a/a.lds"),
        "containsEntry in {environment:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1146 CcCommonTest.testProvidesLinkerScriptToLinkAction
#[test]
fn test_provides_linker_script_to_link_action() {
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
cc_binary(
    name = "bin",
    srcs = ["b.cc"],
    linkopts = ["-Wl,@$(location a.lds)"],
    deps = ["a.lds"],
)
"#],
    );
    let target = configured_target(&mut t, "//a:bin");
    let action = t
        .get_generating_action(get_files_to_build(&target).get_singleton())
        .expect("a generating action");
    let link_inputs = as_spawn_action(&action).get_inputs().to_list();
    let names = base_artifact_names(link_inputs.iter());
    assert!(names.iter().any(|n| n == "a.lds"), "{names:?}");
}

/// `ActionsTestUtil.prettyArtifactNames(ccCompilationContext.getDeclaredIncludeSrcs())`.
fn declared_include_srcs_names(target: &ConfiguredTarget) -> Vec<String> {
    let context = compilation_context_of(target);
    pretty_artifact_names(context.get_declared_include_srcs().to_list().iter())
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1165 CcCommonTest.testIncludeManglingSmoke
#[test]
fn test_include_mangling_smoke() {
    let mut t = set_up();
    t.scratch.file(
        "third_party/a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
licenses(["notice"])

cc_library(
    name = "a",
    hdrs = ["v1/b/c.h"],
    include_prefix = "lib",
    strip_include_prefix = "v1",
)
"#],
    );

    let lib = configured_target(&mut t, "//third_party/a");
    assert_contains_exactly(
        &declared_include_srcs_names(&lib),
        &[
            "third_party/a/_virtual_includes/a/lib/b/c.h",
            "third_party/a/v1/b/c.h",
        ],
    );
    let expected = t
        .get_target_configuration()
        .get_bin_fragment(&MAIN)
        .get_relative_str("third_party/a/_virtual_includes/a");
    assert_paths_contain_exactly(
        &compilation_context_of(&lib).get_include_dirs(),
        &[expected],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1192 CcCommonTest.testIncludeManglingSmokeWithShortendVirtualIncludes
#[test]
fn test_include_mangling_smoke_with_shortend_virtual_includes() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::SHORTEN_VIRTUAL_INCLUDES]),
    );
    t.scratch.file(
        "third_party/a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
licenses(["notice"])

cc_library(
    name = "a",
    hdrs = ["v1/b/c.h"],
    include_prefix = "lib",
    strip_include_prefix = "v1",
)
"#],
    );

    let lib = configured_target(&mut t, "//third_party/a");
    assert_contains_exactly(
        &declared_include_srcs_names(&lib),
        &[
            "_virtual_includes/207132b2/lib/b/c.h",
            "third_party/a/v1/b/c.h",
        ],
    );
    let expected = t
        .get_target_configuration()
        .get_bin_fragment(&MAIN)
        .get_relative_str("_virtual_includes/207132b2");
    assert_paths_contain_exactly(
        &compilation_context_of(&lib).get_include_dirs(),
        &[expected],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1224 CcCommonTest.testUpLevelReferencesInIncludeMangling
#[test]
fn test_up_level_references_in_include_mangling() {
    let mut t = set_up();
    t.scratch.file(
        "third_party/a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
licenses(["notice"])

cc_library(
    name = "sip",
    srcs = ["a.h"],
    strip_include_prefix = "a/../b",
)

cc_library(
    name = "ip",
    srcs = ["a.h"],
    include_prefix = "a/../b",
)

cc_library(
    name = "ipa",
    srcs = ["a.h"],
    include_prefix = "/foo",
)
"#],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//third_party/a:sip");
    t.assert_contains_event("should not contain uplevel references");

    t.event_collector.clear();
    t.get_configured_target("//third_party/a:ip");
    t.assert_contains_event("should not contain uplevel references");

    t.event_collector.clear();
    t.get_configured_target("//third_party/a:ipa");
    t.assert_contains_event("should be a relative path");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1264 CcCommonTest.testAbsoluteAndRelativeStripPrefix
#[test]
fn test_absolute_and_relative_strip_prefix() {
    let mut t = set_up();
    t.scratch.file(
        "third_party/a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
licenses(["notice"])

cc_library(
    name = "relative",
    hdrs = ["v1/b.h"],
    strip_include_prefix = "v1",
)

cc_library(
    name = "absolute",
    hdrs = ["v1/b.h"],
    strip_include_prefix = "/third_party",
)
"#],
    );

    let relative = configured_target(&mut t, "//third_party/a:relative");
    let absolute = configured_target(&mut t, "//third_party/a:absolute");

    assert_contains_exactly(
        &declared_include_srcs_names(&relative),
        &[
            "third_party/a/_virtual_includes/relative/b.h",
            "third_party/a/v1/b.h",
        ],
    );
    assert_contains_exactly(
        &declared_include_srcs_names(&absolute),
        &[
            "third_party/a/_virtual_includes/absolute/a/v1/b.h",
            "third_party/a/v1/b.h",
        ],
    );
}

/// `AnalysisMock.get().isThisBazel()`: `BazelAnalysisMock` answers `true`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/mock/BazelAnalysisMock.java:883 BazelAnalysisMock.isThisBazel
const IS_THIS_BAZEL: bool = true;

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1297 CcCommonTest.testEmptyPackageStripPrefix
#[test]
fn test_empty_package_strip_prefix() {
    if !IS_THIS_BAZEL {
        return;
    }
    let mut t = set_up();
    t.scratch.file(
        "BUILD",
        &[
            "licenses(['notice'])",
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='a', hdrs=['b.h'], strip_include_prefix=None)",
        ],
    );
    let a = configured_target(&mut t, "//:a");
    assert_contains_exactly(&declared_include_srcs_names(&a), &["b.h"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1313 CcCommonTest.testDotPackageStripPrefix
#[test]
fn test_dot_package_strip_prefix() {
    if !IS_THIS_BAZEL {
        return;
    }
    let mut t = set_up();
    t.scratch.file(
        "BUILD",
        &[
            "licenses(['notice'])",
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='a', hdrs=['b.h'], strip_include_prefix='.')",
        ],
    );
    let a = configured_target(&mut t, "//:a");
    assert_contains_exactly(
        &declared_include_srcs_names(&a),
        &["_virtual_includes/a/b.h", "b.h"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1329 CcCommonTest.testArtifactNotUnderStripPrefix
#[test]
fn test_artifact_not_under_strip_prefix() {
    let mut t = set_up();
    t.scratch.file(
        "third_party/a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
licenses(["notice"])

cc_library(
    name = "a",
    hdrs = ["v1/b.h"],
    strip_include_prefix = "v2",
)
"#],
    );

    t.remove_fail_fast_handler();
    t.get_configured_target("//third_party/a:a");
    t.assert_contains_event(
        "header 'third_party/a/v1/b.h' is not under the specified strip prefix 'third_party/a/v2'",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1350 CcCommonTest.testSymlinkActionIsRegisteredWhenIncludePrefixDoesntChangePath
#[test]
fn test_symlink_action_is_registered_when_include_prefix_doesnt_change_path() {
    let mut t = set_up();
    t.scratch.file(
        "third_party/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
licenses(["notice"])

cc_library(
    name = "a",
    hdrs = ["a.h"],
    include_prefix = "third_party",
)
"#],
    );

    let a = configured_target(&mut t, "//third_party:a");
    assert_contains_exactly(
        &declared_include_srcs_names(&a),
        &[
            "third_party/_virtual_includes/a/third_party/a.h",
            "third_party/a.h",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1371 CcCommonTest.testConfigureFeaturesDoesntCrashOnCollidingFeaturesExceptionButReportsRuleErrorCleanly
#[test]
fn test_configure_features_doesnt_crash_on_colliding_features_exception_but_reports_rule_error_cleanly()
 {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&["same_symbol_provided_configuration"]),
    );
    t.use_configuration(&["--features=a1", "--features=a2"]);

    t.scratch.file(
        "x/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'foo', srcs = ['a.cc'])",
        ],
    );
    t.scratch.file("x/a.cc", &[]);

    t.get_configured_target("//x:foo");
    t.assert_contains_event("Symbol a is provided by all of the following features: a1 a2");
}

/// `((RuleConfiguredTarget) getConfiguredTarget(label)).getActions()`, mapped to the file names of
/// their primary outputs (the body the PIC tests share).
fn primary_output_names_of_actions(t: &mut BuildViewTestCase, label: &str) -> Vec<String> {
    let target = configured_target(t, label);
    let ConfiguredTarget::Rule(cc_library) = &target else {
        panic!("ClassCastException: not a RuleConfiguredTarget");
    };
    cc_library
        .get_actions()
        .iter()
        .map(|action| action.get_primary_output().get_filename().to_string())
        .collect()
}

/// The toolchain the PIC tests configure: `withFeatures(features).withActionConfigs(
/// CPP_LINK_STATIC_LIBRARY, CPP_COMPILE, CPP_LINK_NODEPS_DYNAMIC_LIBRARY)`.
fn setup_pic_toolchain(t: &BuildViewTestCase, features: &[&str], action_configs: &[&str]) {
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_features(features)
            .with_action_configs(action_configs),
    );
}

/// `x/BUILD` with `cc_library(name = 'foo', srcs = ['a.cc'])`, and `x/a.cc`.
fn write_x_foo(t: &BuildViewTestCase) {
    t.scratch.file(
        "x/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'foo', srcs = ['a.cc'])",
        ],
    );
    t.scratch.file("x/a.cc", &[]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1393 CcCommonTest.testSupportsPicFeatureResultsInPICObjectGenerated
#[test]
fn test_supports_pic_feature_results_in_pic_object_generated() {
    let mut t = set_up();
    setup_pic_toolchain(
        &t,
        &[
            cpp_rule_classes::NO_LEGACY_FEATURES,
            cpp_rule_classes::SUPPORTS_PIC,
        ],
        &[
            CppActionNames::CPP_LINK_STATIC_LIBRARY,
            CppActionNames::CPP_COMPILE,
            CppActionNames::CPP_LINK_NODEPS_DYNAMIC_LIBRARY,
        ],
    );
    t.use_configuration(&[&format!("--platforms={PLATFORM_LABEL}")]);
    write_x_foo(&t);

    let outputs = primary_output_names_of_actions(&mut t, "//x:foo");
    assert!(outputs.iter().any(|o| o == "a.pic.o"), "{outputs:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1423 CcCommonTest.testWhenSupportsPicDisabledPICObjectAreNotGenerated
#[test]
fn test_when_supports_pic_disabled_pic_object_are_not_generated() {
    let mut t = set_up();
    setup_pic_toolchain(
        &t,
        &[cpp_rule_classes::NO_LEGACY_FEATURES],
        &[
            CppActionNames::CPP_LINK_STATIC_LIBRARY,
            CppActionNames::CPP_COMPILE,
            CppActionNames::CPP_LINK_NODEPS_DYNAMIC_LIBRARY,
        ],
    );
    t.use_configuration(&["--features=-supports_pic"]);
    write_x_foo(&t);

    let outputs = primary_output_names_of_actions(&mut t, "//x:foo");
    assert!(!outputs.iter().any(|o| o == "a.pic.o"), "{outputs:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1453 CcCommonTest.testWhenSupportsPicDisabledButForcePicSetPICAreGenerated
#[test]
fn test_when_supports_pic_disabled_but_force_pic_set_pic_are_generated() {
    let mut t = set_up();
    setup_pic_toolchain(
        &t,
        &[
            cpp_rule_classes::NO_LEGACY_FEATURES,
            cpp_rule_classes::SUPPORTS_PIC,
        ],
        &[
            CppActionNames::CPP_LINK_STATIC_LIBRARY,
            CppActionNames::CPP_COMPILE,
            CppActionNames::CPP_LINK_NODEPS_DYNAMIC_LIBRARY,
        ],
    );
    t.use_configuration(&["--force_pic", &format!("--platforms={PLATFORM_LABEL}")]);
    write_x_foo(&t);

    let outputs = primary_output_names_of_actions(&mut t, "//x:foo");
    assert!(outputs.iter().any(|o| o == "a.pic.o"), "{outputs:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1483 CcCommonTest.testPreferPicForOptBinaryFeature
#[test]
fn test_prefer_pic_for_opt_binary_feature() {
    let mut t = set_up();
    setup_pic_toolchain(
        &t,
        &[
            cpp_rule_classes::NO_LEGACY_FEATURES,
            cpp_rule_classes::SUPPORTS_PIC,
            cpp_rule_classes::PREFER_PIC_FOR_OPT_BINARIES,
        ],
        &[
            CppActionNames::CPP_LINK_STATIC_LIBRARY,
            CppActionNames::CPP_COMPILE,
            CppActionNames::CPP_LINK_NODEPS_DYNAMIC_LIBRARY,
        ],
    );
    t.use_configuration(&[
        &format!("--platforms={PLATFORM_LABEL}"),
        "--compilation_mode=opt",
    ]);
    write_x_foo(&t);

    let outputs = primary_output_names_of_actions(&mut t, "//x:foo");
    assert!(!outputs.iter().any(|o| o == "a.o"), "{outputs:?}");
    assert!(outputs.iter().any(|o| o == "a.pic.o"), "{outputs:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1517 CcCommonTest.testPreferPicForOptBinaryFeatureNeedsPicSupport
#[test]
fn test_prefer_pic_for_opt_binary_feature_needs_pic_support() {
    let mut t = set_up();
    setup_pic_toolchain(
        &t,
        &[
            cpp_rule_classes::NO_LEGACY_FEATURES,
            cpp_rule_classes::PREFER_PIC_FOR_OPT_BINARIES,
        ],
        &[
            CppActionNames::CPP_LINK_STATIC_LIBRARY,
            CppActionNames::CPP_COMPILE,
            CppActionNames::CPP_LINK_NODEPS_DYNAMIC_LIBRARY,
        ],
    );
    t.use_configuration(&[
        &format!("--platforms={PLATFORM_LABEL}"),
        "--compilation_mode=opt",
    ]);
    write_x_foo(&t);

    let outputs = primary_output_names_of_actions(&mut t, "//x:foo");
    assert!(!outputs.iter().any(|o| o == "a.pic.o"), "{outputs:?}");
    assert!(outputs.iter().any(|o| o == "a.o"), "{outputs:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1549 CcCommonTest.testWhenSupportsPicNotPresentAndForcePicPassedIsError
#[test]
fn test_when_supports_pic_not_present_and_force_pic_passed_is_error() {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    setup_pic_toolchain(
        &t,
        &[cpp_rule_classes::NO_LEGACY_FEATURES],
        &[
            CppActionNames::CPP_LINK_STATIC_LIBRARY,
            CppActionNames::CPP_LINK_NODEPS_DYNAMIC_LIBRARY,
            CppActionNames::CPP_COMPILE,
        ],
    );
    t.use_configuration(&["--force_pic", "--features=-supports_pic"]);
    write_x_foo(&t);

    t.get_configured_target("//x:foo");
    t.assert_contains_event(
        "PIC compilation is requested but the toolchain does not support it (feature named \
         'supports_pic' is not enabled",
    );
}

/// The compile action of `//a:foo` (`cc_library(name='foo', srcs=['foo.cc'])`) with the
/// `compiler_param_file` feature, the platform and its output directory name `k8` (the setup
/// `testCompilationParameterFile` and `testCppCompileActionArgvIgnoreParamFile` share).
fn compile_action_with_param_file(t: &mut BuildViewTestCase) -> ActionRef {
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::COMPILER_PARAM_FILE]),
    );
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='foo', srcs=['foo.cc'])",
        ],
    );
    t.use_configuration(&[
        &format!("--platforms={PLATFORM_LABEL}"),
        "--experimental_platform_in_output_dir",
        &format!("--experimental_override_name_platform_in_output_dir={PLATFORM_LABEL}=k8"),
    ]);
    get_cpp_compile_action(t, "//a:foo")
}

/// `(CppCompileAction) action`.
fn as_cpp_compile_action(action: &ActionRef) -> &CppCompileAction {
    action
        .as_any()
        .downcast_ref::<CppCompileAction>()
        .expect("ClassCastException: CppCompileAction")
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1576 CcCommonTest.testCompilationParameterFile
#[test]
fn test_compilation_parameter_file() {
    let mut t = set_up();
    let action = compile_action_with_param_file(&mut t);
    let arguments: Vec<String> = as_cpp_compile_action(&action)
        .get_arguments()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"))
        .iter()
        .map(|x| remove_out_directory(x))
        .collect();
    assert_contains_exactly(
        &arguments,
        &[
            "/usr/bin/mock-gcc",
            "@/k8-fastbuild/bin/a/_objs/foo/foo.o.params",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1601 CcCommonTest.testCppCompileActionArgvIgnoreParamFile
#[test]
fn test_cpp_compile_action_argv_ignore_param_file() {
    let mut t = set_up();
    let action = compile_action_with_param_file(&mut t);
    let argv: Vec<String> = as_cpp_compile_action(&action)
        .get_starlark_argv()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"))
        .iter()
        .map(|x| remove_out_directory(x))
        .collect();
    assert!(argv.iter().any(|a| a == "/usr/bin/mock-gcc"), "{argv:?}");
    assert!(argv.iter().any(|a| a == "-o"), "{argv:?}");
    assert!(
        argv.iter()
            .any(|a| a == "/k8-fastbuild/bin/a/_objs/foo/foo.o"),
        "{argv:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1628 CcCommonTest.testClangClParameters
#[test]
fn test_clang_cl_parameters() {
    if !IS_THIS_BAZEL {
        return;
    }
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[
            cpp_rule_classes::TARGETS_WINDOWS,
            cpp_rule_classes::COPY_DYNAMIC_LIBRARIES_TO_BINARY,
        ]),
    );
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "foo",
    srcs = ["foo.cc"],
    copts = [
        "/imsvc",
        "SYSTEM_INCLUDE_1",
        "-imsvcSYSTEM_INCLUDE_2",
        "/ISTANDARD_INCLUDE",
        "/FI",
        "forced_include_1",
        "-FIforced_include_2",
    ],
)
"#],
    );
    let action = get_cpp_compile_action(&mut t, "//a:foo");
    let cpp_compile_action = as_cpp_compile_action(&action);

    let system_include_1 = PathFragment::create("SYSTEM_INCLUDE_1");
    let system_include_2 = PathFragment::create("SYSTEM_INCLUDE_2");
    let standard_include = PathFragment::create("STANDARD_INCLUDE");

    let system_include_dirs = cpp_compile_action
        .get_system_include_dirs()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"));
    assert!(
        system_include_dirs.contains(&system_include_1),
        "{system_include_dirs:?}"
    );
    assert!(
        system_include_dirs.contains(&system_include_2),
        "{system_include_dirs:?}"
    );
    assert!(
        !system_include_dirs.contains(&standard_include),
        "{system_include_dirs:?}"
    );

    let include_dirs = cpp_compile_action.get_include_dirs();
    assert!(
        !include_dirs.contains(&system_include_1),
        "{include_dirs:?}"
    );
    assert!(
        !include_dirs.contains(&system_include_2),
        "{include_dirs:?}"
    );
    assert!(include_dirs.contains(&standard_include), "{include_dirs:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1674 CcCommonTest.testCcLibraryLoadedThroughMacro
#[test]
fn test_cc_library_loaded_through_macro() {
    let mut t = set_up();
    setup_test_cc_library_loaded_through_macro(&t, /* load_macro= */ true);
    assert!(t.get_configured_target("//a:a").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1680 CcCommonTest.setupTestCcLibraryLoadedThroughMacro
fn setup_test_cc_library_loaded_through_macro(t: &BuildViewTestCase, load_macro: bool) {
    t.scratch.file(
        "a/BUILD",
        &[
            &BazelMockCcSupport.get_macro_load_statement(load_macro, &["cc_library"]),
            "cc_library(name='a', srcs=['a.cc'])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1688 CcCommonTest.testFdoProfileLoadedThroughMacro
#[test]
fn test_fdo_profile_loaded_through_macro() {
    let mut t = set_up();
    setuptest_fdo_profile_loaded_through_macro(&t, /* load_macro= */ true);
    assert!(t.get_configured_target("//a:a").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1694 CcCommonTest.setuptestFdoProfileLoadedThroughMacro
fn setuptest_fdo_profile_loaded_through_macro(t: &BuildViewTestCase, load_macro: bool) {
    t.scratch.file(
        "a/BUILD",
        &[
            &BazelMockCcSupport.get_macro_load_statement(load_macro, &["fdo_profile"]),
            "fdo_profile(name='a', profile='profile.xfdo')",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1702 CcCommonTest.testFdoPrefetchHintsLoadedThroughMacro
#[test]
fn test_fdo_prefetch_hints_loaded_through_macro() {
    let mut t = set_up();
    setup_test_fdo_prefetch_hints_loaded_through_macro(&t, /* load_macro= */ true);
    assert!(t.get_configured_target("//a:a").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1708 CcCommonTest.setupTestFdoPrefetchHintsLoadedThroughMacro
fn setup_test_fdo_prefetch_hints_loaded_through_macro(t: &BuildViewTestCase, load_macro: bool) {
    t.scratch.file(
        "a/BUILD",
        &[
            &BazelMockCcSupport.get_macro_load_statement(load_macro, &["fdo_prefetch_hints"]),
            "fdo_prefetch_hints(",
            "    name = 'a',",
            "    profile = 'profile.afdo',",
            ")",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1718 CcCommonTest.removeOutDirectory
fn remove_out_directory(s: &str) -> String {
    s.replace("blaze-out", "").replace("bazel-out", "")
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1723 CcCommonTest.testNoCoptsDisabled
#[test]
fn test_no_copts_disabled() {
    if IS_THIS_BAZEL {
        return;
    }
    let mut t = set_up();
    t.remove_fail_fast_handler();
    t.scratch.file(
        "x/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'foo', srcs = ['a.cc'], nocopts = 'abc')",
        ],
    );
    t.use_configuration(&["--incompatible_disable_nocopts"]);
    t.get_configured_target("//x:foo");
    t.assert_contains_event(
        "This attribute was removed. See https://github.com/bazelbuild/bazel/issues/8706 for \
         details.",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1740 CcCommonTest.testLinkExtra
#[test]
fn test_link_extra() {
    let mut t = set_up();
    let target = scratch_configured_target(
        &mut t,
        "mypackage",
        "mybinary",
        &[
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "cc_binary(name = 'mybinary',",
            "          srcs = ['mybinary.cc'])",
        ],
    );
    let artifact_names = base_artifact_names(get_linker_inputs(&mut t, &target).iter());
    assert!(
        artifact_names.iter().any(|n| n == "liblink_extra_lib.a"),
        "{artifact_names:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1753 CcCommonTest.testNoLinkExtra
#[test]
fn test_no_link_extra() {
    let mut t = set_up();
    let target = scratch_configured_target(
        &mut t,
        "mypackage",
        "mybinary",
        &[
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'empty_lib')",
            "cc_binary(name = 'mybinary',",
            "          srcs = ['mybinary.cc'],",
            "          link_extra_lib = ':empty_lib')",
        ],
    );
    let artifact_names = base_artifact_names(get_linker_inputs(&mut t, &target).iter());
    assert!(
        !artifact_names.iter().any(|n| n == "liblink_extra_lib.a"),
        "{artifact_names:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:1769 CcCommonTest.testGenerateLinkMap
#[test]
fn test_generate_link_map() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_features(&[cpp_rule_classes::GENERATE_LINKMAP_FEATURE_NAME]),
    );
    let generate_link_map_test = scratch_configured_target(
        &mut t,
        "generate_linkmap",
        "generate_linkmap_test",
        &[
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "cc_binary(name = 'generate_linkmap_test',",
            "          features = ['generate_linkmap'],",
            "          srcs = ['generate_linkmap_test.cc'],",
            "          )",
        ],
    );
    let temps = base_artifact_names(
        get_output_group(&generate_link_map_test, "linkmap")
            .to_list()
            .iter(),
    );
    assert_contains_exactly(&temps, &["generate_linkmap_test.map"]);
}
