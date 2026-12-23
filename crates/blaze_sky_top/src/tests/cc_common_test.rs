//! Port of `src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java`, in steps:
//! the methods from `testSameCcFileTwice` to `testStartEndLibThroughFeature` (:95 to :426).
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcCommonTest.java:56 CcCommonTest

use blaze_actions::ActionRef;
use blaze_actions::Artifact;
use blaze_actions::actions::action::Action;
use blaze_actions::actions::action::CommandAction;
use blaze_actions::analysis::actions::spawn_action::SpawnAction;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::providers::output_group_info::FILES_TO_COMPILE;
use blaze_cc_features::cpp_rule_classes;
use blaze_rules::cpp::cpp_compile_action::CppCompileAction;
use blaze_rules::cpp::cpp_file_types;

use crate::testing::analysis_mock::PLATFORM_LABEL;
use crate::testing::build_view_test_case::{get_executable, get_files_to_build, get_output_group};
use crate::testing::cpp::CcInfo;
use crate::testing::mock_cc_support::{BazelMockCcSupport, CcToolchainConfig};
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
