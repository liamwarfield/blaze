//! Port of `src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java`,
//! in steps: the methods from `testDefinesAndMakeVariables` to
//! `testAllowDuplicateNonCompiledSources` (:160 to :1119) and the four include-path cases
//! (:1448 to :1502); the rest of the class is not ported yet.

use std::collections::{HashSet, VecDeque};

use blaze_actions::actions::action::CommandAction;
use blaze_actions::actions::artifact::Artifact;
use blaze_actions::analysis::actions::spawn_action::SpawnAction;
use blaze_analysis::info::downcast_info;
use blaze_analysis::providers::output_group_info;
use blaze_analysis::test::instrumented_files_info::InstrumentedFilesInfo;
use blaze_cc_features::artifact_category::ArtifactCategory;
use blaze_cc_features::cpp_action_names::CppActionNames;
use blaze_cc_features::cpp_rule_classes;
use blaze_cc_features::link::LinkTargetType;
use blaze_collect::NestedSet;
use blaze_packages::attribute::string_util::join_english_list_single_quoted;
use blaze_packages::starlark_defs::builtin_providers::INSTRUMENTED_FILES_INFO;
use blaze_packages::types::file_type::FileType;
use blaze_rules::cpp::cpp_compile_action::CppCompileAction;
use blaze_rules::cpp::cpp_file_types;
use blaze_vfs::PathFragment;

use crate::testing::build_view_test_case::{get_files_to_build, get_output_group};
use crate::testing::cpp::CcInfo;
use crate::testing::cpp::cc_linking_context::linker_input;
use crate::testing::dummy_test_fragment::DUMMY_TEST_FRAGMENT;
use crate::testing::mock_cc_support::{BazelMockCcSupport, CcToolchainConfig};
use crate::testing::test_constants::TOOLS_REPOSITORY;
use crate::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, MakeVariableTesterRule, TestRuleClassProvider,
};
use crate::testing::{BuildViewTestCase, assert_contains_exactly, base_artifact_names};

/// `MockCcSupport.STATIC_LINK_TWEAKED_ARTIFACT_NAME_PATTERN`.
// Java: src/test/java/com/google/devtools/build/lib/packages/util/MockCcSupport.java:86 MockCcSupport.STATIC_LINK_TWEAKED_ARTIFACT_NAME_PATTERN
const STATIC_LINK_TWEAKED_ARTIFACT_NAME_PATTERN: &[&str] = &["static_library", "lib", ".lib"];

/// `MockCcSupport.STATIC_LINK_AS_DOT_A_ARTIFACT_NAME_PATTERN`.
// Java: src/test/java/com/google/devtools/build/lib/packages/util/MockCcSupport.java:89 MockCcSupport.STATIC_LINK_AS_DOT_A_ARTIFACT_NAME_PATTERN
const STATIC_LINK_AS_DOT_A_ARTIFACT_NAME_PATTERN: &[&str] = &["static_library", "lib", ".a"];

/// `MockCcSupport.HEADER_MODULES_FEATURES`.
// Java: src/test/java/com/google/devtools/build/lib/packages/util/MockCcSupport.java:60 MockCcSupport.HEADER_MODULES_FEATURES
const HEADER_MODULES_FEATURES: &str = "header_modules_feature_configuration";

/// The class's rule class provider (`createRuleClassProvider`) and the `@Before` method
/// `createFiles`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:66 CcLibraryConfiguredTargetTest.createRuleClassProvider
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:75 CcLibraryConfiguredTargetTest.createFiles
fn set_up() -> BuildViewTestCase {
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    TestRuleClassProvider::add_standard_rules(&mut builder);
    builder.add_configuration_fragment(&DUMMY_TEST_FRAGMENT);
    builder.add_rule_definition(MakeVariableTesterRule);
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());
    t.scratch.file(
        "hello/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_library(",
            "  name = 'hello',",
            "  srcs = ['hello.cc'],",
            ")",
            "cc_library(",
            "  name = 'hello_static',",
            "  srcs = ['hello.cc'],",
            "  linkstatic = 1,",
            ")",
            "cc_library(",
            "  name = 'hello_alwayslink',",
            "  srcs = ['hello.cc'],",
            "  alwayslink = 1,",
            ")",
            "cc_binary(",
            "  name = 'hello_bin',",
            "  srcs = ['hello_main.cc'],",
            ")",
        ],
    );
    t.scratch.file(
        "hello/hello.cc",
        &[
            "#include <stdio.h>",
            "int hello_world() { printf(\"Hello, world!\\n\"); }",
        ],
    );
    t.scratch.file(
        "hello/hello_main.cc",
        &[
            "#include <stdio.h>",
            "int main() { printf(\"Hello, world!\\n\"); }",
        ],
    );
    t
}

/// `ActionsTestUtil.getFirstArtifactEndingWith(artifacts, suffix)`.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:791 ActionsTestUtil.getFirstArtifactEndingWith
fn get_first_artifact_ending_with(artifacts: &[Artifact], suffix: &str) -> Option<Artifact> {
    artifacts
        .iter()
        .find(|a| a.get_exec_path().get_path_string().ends_with(suffix))
        .cloned()
}

/// `actionsTestUtil().findTransitivePrerequisitesOf(artifact, CppCompileAction.class)`: the
/// generating actions reached breadth-first from `artifact`, kept when they are
/// `CppCompileAction`s.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:724 ActionsTestUtil.findTransitivePrerequisitesOf
fn find_transitive_prerequisites_of(
    t: &mut BuildViewTestCase,
    artifact: Artifact,
) -> Vec<blaze_actions::ActionRef> {
    let mut actions = Vec::new();
    let mut visited: HashSet<Artifact> = HashSet::new();
    let mut to_visit: VecDeque<Artifact> = VecDeque::new();
    to_visit.push_back(artifact);
    while let Some(current) = to_visit.pop_front() {
        if !visited.insert(current.clone()) {
            continue;
        }
        if let Some(generating_action) = t.get_generating_action(&current) {
            to_visit.extend(generating_action.get_inputs().to_list().iter().cloned());
            if generating_action
                .as_any()
                .downcast_ref::<CppCompileAction>()
                .is_some()
            {
                actions.push(generating_action);
            }
        }
    }
    actions
}

/// `getCppCompileAction(label)`: the first `CppCompileAction` behind the `.a` file to build.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:110 CcLibraryConfiguredTargetTest.getCppCompileAction
fn get_cpp_compile_action(t: &mut BuildViewTestCase, label: &str) -> blaze_actions::ActionRef {
    let target = t
        .get_configured_target(label)
        .expect("the configured target");
    let files_to_build = get_files_to_build(&target).to_list();
    let archive = get_first_artifact_ending_with(&files_to_build, ".a")
        .expect("NullPointerException: no artifact ending with .a");
    let compilation_steps = find_transitive_prerequisites_of(t, archive);
    compilation_steps
        .into_iter()
        .next()
        .expect("IndexOutOfBoundsException: no CppCompileAction")
}

/// The body the four cases share: `verifyActionIncludePaths(getSystemIncludeDirs(), false)`;
/// if it throws, the message is `expected` (Java's `try`/`catch` passes when nothing is thrown).
fn check_include_paths(copts: &str, expected: &str) {
    let mut t = set_up();
    let rule = format!("cc_library(name='a', srcs=['a.cc'], copts=['{copts}'])");
    t.scratch_rule(
        "root",
        "a",
        &["load('@rules_cc//cc:cc_library.bzl', 'cc_library')", &rule],
    );
    let action = get_cpp_compile_action(&mut t, "//root:a");
    let compile_action = action
        .as_any()
        .downcast_ref::<CppCompileAction>()
        .expect("ClassCastException: CppCompileAction");
    let system_include_dirs = compile_action
        .get_system_include_dirs()
        .expect("CommandLineExpansionException");
    if let Err(exception) = compile_action.verify_action_include_paths(&system_include_dirs, false)
    {
        assert_eq!(exception.get_message(), expected);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1448 CcLibraryConfiguredTargetTest.testIncludePathsOutsideExecutionRoot
#[test]
fn test_include_paths_outside_execution_root() {
    check_include_paths(
        "-Id/../../somewhere",
        "The include path '../somewhere' references a path outside of the execution root.",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1466 CcLibraryConfiguredTargetTest.testAbsoluteIncludePathsOutsideExecutionRoot
#[test]
fn test_absolute_include_paths_outside_execution_root() {
    check_include_paths(
        "-I/somewhere",
        "The include path '/somewhere' references a path outside of the execution root.",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1484 CcLibraryConfiguredTargetTest.testSystemIncludePathsOutsideExecutionRoot
#[test]
fn test_system_include_paths_outside_execution_root() {
    check_include_paths(
        "-isystem../system",
        "The include path '../system' references a path outside of the execution root.",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1502 CcLibraryConfiguredTargetTest.testAbsoluteSystemIncludePathsOutsideExecutionRoot
#[test]
fn test_absolute_system_include_paths_outside_execution_root() {
    check_include_paths(
        "-isystem/system",
        "The include path '/system' references a path outside of the execution root.",
    );
}

/// `getConfiguredTarget(label)`; Java's callers dereference the result, so a missing target is a
/// `NullPointerException`.
fn get_target(
    t: &mut BuildViewTestCase,
    label: &str,
) -> blaze_analysis::configured_target::ConfiguredTarget {
    t.get_configured_target(label)
        .unwrap_or_else(|| panic!("NullPointerException: no configured target {label}"))
}

/// `FileType.filter(artifacts, fileType)`.
fn filter_artifacts(artifacts: &[Artifact], file_type: &FileType) -> Vec<Artifact> {
    FileType::filter_types(artifacts.iter().cloned(), std::slice::from_ref(file_type))
}

/// `artifactByPath(artifacts, suffixes...)`: the first artifact ending with the first suffix, then
/// the first input of its generating action ending with the next suffix, and so on.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:2289 BuildViewTestCase.artifactByPath
fn artifact_by_path(
    t: &mut BuildViewTestCase,
    artifacts: &[Artifact],
    suffixes: &[&str],
) -> Option<Artifact> {
    let mut artifacts = artifacts.to_vec();
    let mut artifact = get_first_artifact_ending_with(&artifacts, suffixes[0]);
    let mut action: Option<blaze_actions::ActionRef> = None;
    for suffix in &suffixes[1..] {
        let Some(current) = artifact else {
            match &action {
                None => panic!(
                    "IllegalStateException: No suffix {} among artifacts: {:?}",
                    suffixes[0],
                    base_artifact_names(artifacts.iter())
                ),
                Some(action) => panic!(
                    "IllegalStateException: No suffix {suffix} among inputs of action {}: {:?}",
                    action.describe(),
                    base_artifact_names(artifacts.iter())
                ),
            }
        };
        let generating_action = t
            .get_generating_action(&current)
            .expect("NullPointerException: no generating action");
        artifacts = generating_action.get_inputs().to_list().to_vec();
        action = Some(generating_action);
        artifact = get_first_artifact_ending_with(&artifacts, suffix);
    }
    artifact
}

/// `(SpawnAction) getGeneratingAction(artifact)`, then `action.getArguments()`.
fn spawn_action_arguments(t: &mut BuildViewTestCase, artifact: &Artifact) -> Vec<String> {
    let action = t
        .get_generating_action(artifact)
        .expect("NullPointerException: no generating action");
    let spawn_action = action
        .as_any()
        .downcast_ref::<SpawnAction>()
        .expect("ClassCastException: SpawnAction");
    CommandAction::get_arguments(spawn_action)
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"))
}

/// The body of the six `testWrong...ArtifactNamePattern` cases.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:137 CcLibraryConfiguredTargetTest.checkWrongExtensionInArtifactNamePattern
fn check_wrong_extension_in_artifact_name_pattern(
    category_name: &str,
    correct_extensions: &[&str],
) {
    let mut t = set_up();
    t.remove_fail_fast_handler();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_features(&[
                cpp_rule_classes::COPY_DYNAMIC_LIBRARIES_TO_BINARY,
                cpp_rule_classes::TARGETS_WINDOWS,
            ])
            .with_artifact_name_patterns(&[&[category_name, "", ".wrong_ext"]]),
    );
    t.use_configuration(&[]);
    t.get_configured_target(&format!(
        "{TOOLS_REPOSITORY}//tools/cpp:current_cc_toolchain"
    ));
    t.assert_contains_event(&format!(
        "Unrecognized file extension '.wrong_ext', allowed extensions are {}, please check \
         artifact_name_pattern configuration for {} in your rule.",
        join_english_list_single_quoted(correct_extensions),
        category_name
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:160 CcLibraryConfiguredTargetTest.testDefinesAndMakeVariables
#[test]
fn test_defines_and_make_variables() {
    let mut t = set_up();
    let l = t
        .scratch_configured_target(
            "a",
            "l",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name='l', srcs=['l.cc'], defines=['V=$(FOO)'], toolchains=[':v'])",
                "make_variable_tester(name='v', variables={'FOO': 'BAR'})",
            ],
        )
        .expect("NullPointerException: no configured target //a:l");
    let defines = CcInfo::get(&l)
        .expect("NullPointerException: no CcInfo")
        .get_cc_compilation_context()
        .get_defines();
    assert!(defines.iter().any(|d| d == "V=BAR"), "{defines:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:172 CcLibraryConfiguredTargetTest.testLocalDefinesAndMakeVariables
#[test]
fn test_local_defines_and_make_variables() {
    let mut t = set_up();
    let l = t
        .scratch_configured_target(
            "a",
            "l",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name='l', srcs=['l.cc'], local_defines=['V=$(FOO)'], toolchains=[':v'])",
                "make_variable_tester(name='v', variables={'FOO': 'BAR'})",
            ],
        )
        .expect("NullPointerException: no configured target //a:l");
    let defines = CcInfo::get(&l)
        .expect("NullPointerException: no CcInfo")
        .get_cc_compilation_context()
        .get_non_transitive_defines();
    assert!(defines.iter().any(|d| d == "V=BAR"), "{defines:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:184 CcLibraryConfiguredTargetTest.testMisconfiguredCrosstoolRaisesErrorWhenLinking
#[test]
fn test_misconfigured_crosstool_raises_error_when_linking() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_features(&[cpp_rule_classes::NO_LEGACY_FEATURES, cpp_rule_classes::PIC])
            .with_action_configs(&[CppActionNames::CPP_COMPILE]),
    );
    t.use_configuration(&[]);
    t.check_error(
        "test",
        "test",
        "Expected action_config for 'c++-link-static-library' to be configured",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'test', srcs = ['test.cc'])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:203 CcLibraryConfiguredTargetTest.testMisconfiguredCrosstoolRaisesErrorWhenCompiling
#[test]
fn test_misconfigured_crosstool_raises_error_when_compiling() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_features(&[cpp_rule_classes::NO_LEGACY_FEATURES, cpp_rule_classes::PIC])
            .with_action_configs(&[CppActionNames::CPP_LINK_STATIC_LIBRARY]),
    );
    t.use_configuration(&[]);
    t.check_error(
        "test",
        "test",
        "Expected action_config for 'c++-compile' to be configured",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'test', srcs = ['test.cc'])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:222 CcLibraryConfiguredTargetTest.testFilesToBuild
#[test]
#[ignore = "needs BuildViewTestCase.getSharedArtifact (BuildViewTestCase.java:1693), which the harness does not have yet"]
fn test_files_to_build() {}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:260 CcLibraryConfiguredTargetTest.testFilesToBuildWithoutDSO
#[test]
fn test_files_to_build_without_dso() {
    let mut t = set_up();
    // A toolchain that cannot build '.so' files.
    let platform = crate::testing::analysis_mock::PLATFORM_LABEL;
    t.use_configuration(&[
        &format!("--platforms={platform}"),
        &format!("--host_platform={platform}"),
    ]);
    let hello = get_target(&mut t, "//hello:hello");
    let archive = t.get_bin_artifact("libhello.a", &hello);
    assert_eq!(get_files_to_build(&hello).to_list().to_vec(), vec![archive]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:271 CcLibraryConfiguredTargetTest.testFilesToBuildWithInterfaceSharedObjects
#[test]
#[ignore = "needs BuildViewTestCase.getSharedArtifact (BuildViewTestCase.java:1693), which the harness does not have yet"]
fn test_files_to_build_with_interface_shared_objects() {}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:309 CcLibraryConfiguredTargetTest.testFilesToBuildWithSaveFeatureState
#[test]
fn test_files_to_build_with_save_feature_state() {
    let mut t = set_up();
    t.use_configuration(&["--experimental_save_feature_state"]);
    let hello = get_target(&mut t, "//hello:hello");
    let archive = t.get_bin_artifact("libhello.a", &hello);
    assert_eq!(get_files_to_build(&hello).to_list().to_vec(), vec![archive]);
    let names = base_artifact_names(
        get_output_group(&hello, output_group_info::DEFAULT)
            .to_list()
            .iter(),
    );
    assert!(
        names.iter().any(|n| n == "hello_feature_state.txt"),
        "{names:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:319 CcLibraryConfiguredTargetTest.testEmptyLinkopts
#[test]
fn test_empty_linkopts() {
    let mut t = set_up();
    let hello = get_target(&mut t, "//hello:hello");
    let linker_inputs = CcInfo::get(&hello)
        .expect("NullPointerException: no CcInfo")
        .get_cc_linking_context()
        .get_linker_inputs();
    assert!(
        linker_inputs
            .iter()
            .all(|li| linker_input::get_user_link_flags(li).is_empty())
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:328 CcLibraryConfiguredTargetTest.testSoName
#[test]
fn test_so_name() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[
            cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER,
            cpp_rule_classes::SUPPORTS_INTERFACE_SHARED_LIBRARIES,
        ]),
    );
    // Without interface shared libraries.
    t.use_configuration(&["--nointerface_shared_objects"]);
    let hello = get_target(&mut t, "//hello:hello");
    let shared_objects = filter_artifacts(
        &get_files_to_build(&hello).to_list(),
        &cpp_file_types::SHARED_LIBRARY,
    );
    // getOnlyElement
    assert_eq!(shared_objects.len(), 1, "{shared_objects:?}");
    for option in spawn_action_arguments(&mut t, &shared_objects[0]) {
        assert!(!option.contains("-Wl,-soname"), "{option}");
    }

    // With interface shared libraries.
    t.use_configuration(&["--interface_shared_objects"]);
    t.use_configuration(&[&format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    )]);
    let hello = get_target(&mut t, "//hello:hello");
    let shared_object = filter_artifacts(
        &get_files_to_build(&hello).to_list(),
        &cpp_file_types::SHARED_LIBRARY,
    )
    .into_iter()
    .next()
    .expect("NoSuchElementException: no shared library");
    let arguments = spawn_action_arguments(&mut t, &shared_object);
    assert!(
        arguments
            .iter()
            .any(|a| a == "-Wl,-soname=libhello_Slibhello.so"),
        "{arguments:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:361 CcLibraryConfiguredTargetTest.testLinkActionCanConsumeArtifactExtensions
#[test]
fn test_link_action_can_consume_artifact_extensions() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_artifact_name_patterns(&[STATIC_LINK_TWEAKED_ARTIFACT_NAME_PATTERN]),
    );
    t.use_configuration(&[&format!(
        "--features={}",
        LinkTargetType::STATIC_LIBRARY.get_action_name()
    )]);
    let hello = get_target(&mut t, "//hello:hello");
    let archive = filter_artifacts(
        &get_files_to_build(&hello).to_list(),
        &FileType::of(&[".lib"]),
    )
    .into_iter()
    .next()
    .expect("NoSuchElementException: no .lib artifact");
    let arguments = spawn_action_arguments(&mut t, &archive);
    assert!(
        arguments
            .iter()
            .any(|a| a == archive.get_exec_path_string()),
        "{arguments:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:379 CcLibraryConfiguredTargetTest.testObjectFileNamesCanBeSpecifiedInToolchain
#[test]
fn test_object_file_names_can_be_specified_in_toolchain() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_artifact_name_patterns(&[&["object_file", "", ".obj"]]),
    );
    t.use_configuration(&[]);
    let hello = get_target(&mut t, "//hello:hello");
    let files_to_build = get_files_to_build(&hello).to_list().to_vec();
    assert!(artifact_by_path(&mut t, &files_to_build, &[".a", ".obj"]).is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:393 CcLibraryConfiguredTargetTest.testWindowsFileNamePatternsCanBeSpecifiedInToolchain
#[test]
fn test_windows_file_name_patterns_can_be_specified_in_toolchain() {
    // Java returns early unless `AnalysisMock.get().isThisBazel()`; Bazel's mock says true
    // (BazelAnalysisMock.java:883).
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_features(&[
                cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER,
                cpp_rule_classes::COPY_DYNAMIC_LIBRARIES_TO_BINARY,
                cpp_rule_classes::SUPPORTS_INTERFACE_SHARED_LIBRARIES,
                cpp_rule_classes::TARGETS_WINDOWS,
            ])
            .with_artifact_name_patterns(&[
                &["object_file", "", ".obj"],
                &["static_library", "", ".lib"],
                &["alwayslink_static_library", "", ".lo.lib"],
                &["executable", "", ".exe"],
                &["dynamic_library", "", ".dll"],
                &["interface_library", "", ".if.lib"],
            ]),
    );
    t.use_configuration(&[]);

    let hello = get_target(&mut t, "//hello:hello");
    let hello_for_obj = get_target(&mut t, "//hello:hello");
    let hello_obj = t.get_bin_artifact("_objs/hello/hello.obj", &hello_for_obj);
    let hello_obj_action = t
        .get_generating_action(&hello_obj)
        .expect("assertThat(helloObjAction).isNotNull()");
    assert!(
        hello_obj_action
            .as_any()
            .downcast_ref::<CppCompileAction>()
            .is_some(),
        "ClassCastException: CppCompileAction"
    );

    let hello_lib = filter_artifacts(
        &get_files_to_build(&hello).to_list(),
        &cpp_file_types::ARCHIVE,
    )
    .into_iter()
    .next()
    .expect("NoSuchElementException: no archive");
    assert!(
        hello_lib.get_exec_path_string().ends_with("hello.lib"),
        "{}",
        hello_lib.get_exec_path_string()
    );

    let hello_always_link = get_target(&mut t, "//hello:hello_alwayslink");
    let hello_lib_always_link = filter_artifacts(
        &get_files_to_build(&hello_always_link).to_list(),
        &cpp_file_types::ALWAYS_LINK_LIBRARY,
    )
    .into_iter()
    .next()
    .expect("NoSuchElementException: no alwayslink library");
    assert!(
        hello_lib_always_link
            .get_exec_path_string()
            .ends_with("hello_alwayslink.lo.lib"),
        "{}",
        hello_lib_always_link.get_exec_path_string()
    );

    let hello_bin = get_target(&mut t, "//hello:hello_bin");
    let hello_bin_exe = get_files_to_build(&hello_bin).to_list()[0].clone();
    assert!(
        hello_bin_exe
            .get_exec_path_string()
            .ends_with("hello_bin.exe"),
        "{}",
        hello_bin_exe.get_exec_path_string()
    );

    let dynamic_library = get_output_group(&hello, "dynamic_library").to_list();
    let strings: Vec<String> = t
        .artifacts_to_strings(dynamic_library.iter())
        .into_iter()
        .collect();
    assert_contains_exactly(
        &strings,
        &["bin hello/hello_5e918d2.dll", "bin hello/hello.if.lib"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:442 CcLibraryConfiguredTargetTest.testWrongObjectFileArtifactNamePattern
#[test]
fn test_wrong_object_file_artifact_name_pattern() {
    check_wrong_extension_in_artifact_name_pattern(
        "object_file",
        ArtifactCategory::OBJECT_FILE.get_allowed_extensions(),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:448 CcLibraryConfiguredTargetTest.testWrongStaticLibraryArtifactNamePattern
#[test]
fn test_wrong_static_library_artifact_name_pattern() {
    check_wrong_extension_in_artifact_name_pattern(
        "static_library",
        ArtifactCategory::STATIC_LIBRARY.get_allowed_extensions(),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:454 CcLibraryConfiguredTargetTest.testWrongAlwayslinkStaticLibraryArtifactNamePattern
#[test]
fn test_wrong_alwayslink_static_library_artifact_name_pattern() {
    check_wrong_extension_in_artifact_name_pattern(
        "alwayslink_static_library",
        ArtifactCategory::ALWAYSLINK_STATIC_LIBRARY.get_allowed_extensions(),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:461 CcLibraryConfiguredTargetTest.testWrongExecutableArtifactNamePattern
#[test]
fn test_wrong_executable_artifact_name_pattern() {
    check_wrong_extension_in_artifact_name_pattern(
        "executable",
        ArtifactCategory::EXECUTABLE.get_allowed_extensions(),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:467 CcLibraryConfiguredTargetTest.testWrongDynamicLibraryArtifactNamePattern
#[test]
fn test_wrong_dynamic_library_artifact_name_pattern() {
    check_wrong_extension_in_artifact_name_pattern(
        "dynamic_library",
        ArtifactCategory::DYNAMIC_LIBRARY.get_allowed_extensions(),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:473 CcLibraryConfiguredTargetTest.testWrongInterfaceLibraryArtifactNamePattern
#[test]
fn test_wrong_interface_library_artifact_name_pattern() {
    check_wrong_extension_in_artifact_name_pattern(
        "interface_library",
        ArtifactCategory::INTERFACE_LIBRARY.get_allowed_extensions(),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:479 CcLibraryConfiguredTargetTest.testArtifactSelectionBaseNameTemplating
#[test]
fn test_artifact_selection_base_name_templating() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_artifact_name_patterns(&[STATIC_LINK_AS_DOT_A_ARTIFACT_NAME_PATTERN]),
    );
    t.use_configuration(&[&format!(
        "--features={}",
        LinkTargetType::STATIC_LIBRARY.get_action_name()
    )]);
    let hello = get_target(&mut t, "//hello:hello");
    let archive = filter_artifacts(
        &get_files_to_build(&hello).to_list(),
        &cpp_file_types::ARCHIVE,
    )
    .into_iter()
    .next()
    .expect("NoSuchElementException: no archive");
    assert!(
        archive.get_exec_path_string().ends_with("libhello.a"),
        "{}",
        archive.get_exec_path_string()
    );
}

/// `getHeaderModules(input)`: the header module artifacts of `input`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:633 CcLibraryConfiguredTargetTest.getHeaderModules
fn get_header_modules(input: &NestedSet<Artifact>) -> Vec<Artifact> {
    input
        .to_list()
        .iter()
        .filter(|artifact| cpp_file_types::CPP_MODULE.matches_item(artifact.get_exec_path()))
        .cloned()
        .collect()
}

/// `getHeaderModuleFlags(input)`: the base names of the flags of `input` that name a header
/// module.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:639 CcLibraryConfiguredTargetTest.getHeaderModuleFlags
fn get_header_module_flags(input: &[String]) -> Vec<String> {
    let mut names = Vec::new();
    for flag in input {
        if cpp_file_types::CPP_MODULE.apply(flag) {
            names.push(PathFragment::create(flag).get_base_name().to_string());
        }
    }
    names
}

/// `(CppCompileAction) getGeneratingAction(artifact)`, the action kept as the `ActionRef`.
fn cpp_compile_action_of(
    t: &mut BuildViewTestCase,
    artifact: &Artifact,
) -> blaze_actions::ActionRef {
    let action = t
        .get_generating_action(artifact)
        .expect("NullPointerException: no generating action");
    assert!(
        action.as_any().downcast_ref::<CppCompileAction>().is_some(),
        "ClassCastException: CppCompileAction"
    );
    action
}

/// The `CppCompileAction` behind an `ActionRef` from [`cpp_compile_action_of`].
fn as_cpp_compile_action(action: &blaze_actions::ActionRef) -> &CppCompileAction {
    action
        .as_any()
        .downcast_ref::<CppCompileAction>()
        .expect("ClassCastException: CppCompileAction")
}

/// `assertThat(artifacts).containsExactly(expected...)`, compared by exec path.
fn assert_artifacts_exactly(actual: &[Artifact], expected: &[&Artifact]) {
    let actual: Vec<String> = actual
        .iter()
        .map(|a| a.get_exec_path_string().to_string())
        .collect();
    let expected: Vec<&str> = expected.iter().map(|a| a.get_exec_path_string()).collect();
    assert_contains_exactly(&actual, &expected);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:495 CcLibraryConfiguredTargetTest.testArtifactsToAlwaysBuild
#[test]
fn test_artifacts_to_always_build() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[
            cpp_rule_classes::SUPPORTS_PIC,
            cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER,
        ]),
    );
    t.use_configuration(&[&format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    )]);
    // ArtifactsToAlwaysBuild should apply both for static libraries.
    let hello_static = get_target(&mut t, "//hello:hello_static");
    let hidden = get_output_group(&hello_static, output_group_info::HIDDEN_TOP_LEVEL).to_list();
    let strings: Vec<String> = t.artifacts_to_strings(hidden.iter()).into_iter().collect();
    assert_contains_exactly(&strings, &["bin hello/_objs/hello_static/hello.pic.o"]);
    let impl_shared_object = t.get_bin_artifact("libhello_static.so", &hello_static);
    assert!(
        !get_files_to_build(&hello_static)
            .to_list()
            .contains(&impl_shared_object)
    );

    // And for shared libraries.
    let hello = get_target(&mut t, "//hello:hello");
    let hidden = get_output_group(&hello_static, output_group_info::HIDDEN_TOP_LEVEL).to_list();
    let strings: Vec<String> = t.artifacts_to_strings(hidden.iter()).into_iter().collect();
    assert_contains_exactly(&strings, &["bin hello/_objs/hello_static/hello.pic.o"]);
    let impl_shared_object = t.get_bin_artifact("libhello.so", &hello);
    assert!(
        get_files_to_build(&hello)
            .to_list()
            .contains(&impl_shared_object)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:519 CcLibraryConfiguredTargetTest.testTransitiveArtifactsToAlwaysBuildStatic
#[test]
fn test_transitive_artifacts_to_always_build_static() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::SUPPORTS_PIC]),
    );
    t.use_configuration(&[&format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    )]);
    let x = t
        .scratch_configured_target(
            "foo",
            "x",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name = 'x', srcs = ['x.cc'], deps = [':y'], linkstatic = 1)",
                "cc_library(name = 'y', srcs = ['y.cc'], deps = [':z'])",
                "cc_library(name = 'z', srcs = ['z.cc'])",
            ],
        )
        .expect("NullPointerException: no configured target //foo:x");
    let hidden = get_output_group(&x, output_group_info::HIDDEN_TOP_LEVEL).to_list();
    let strings: Vec<String> = t.artifacts_to_strings(hidden.iter()).into_iter().collect();
    assert_contains_exactly(
        &strings,
        &[
            "bin foo/_objs/x/x.pic.o",
            "bin foo/_objs/y/y.pic.o",
            "bin foo/_objs/z/z.pic.o",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:540 CcLibraryConfiguredTargetTest.testBuildHeaderModulesAsPrerequisites
#[test]
fn test_build_header_modules_as_prerequisites() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_features(&[HEADER_MODULES_FEATURES, cpp_rule_classes::SUPPORTS_PIC]),
    );
    t.use_configuration(&[&format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    )]);
    let x = t
        .scratch_configured_target(
            "foo",
            "x",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "package(features = ['header_modules'])",
                "cc_library(name = 'x', srcs = ['x.cc'], deps = [':y'])",
                "cc_library(name = 'y', hdrs = ['y.h'])",
            ],
        )
        .expect("NullPointerException: no configured target //foo:x");
    let names = base_artifact_names(
        get_output_group(&x, output_group_info::COMPILATION_PREREQUISITES)
            .to_list()
            .iter(),
    );
    // containsAtLeast
    for expected in [
        "y.h",
        "y.cppmap",
        "crosstool.cppmap",
        "x.cppmap",
        "y.pic.pcm",
        "x.cc",
    ] {
        assert!(
            names.iter().any(|n| n == expected),
            "{expected} not in {names:?}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:563 CcLibraryConfiguredTargetTest.testCodeCoverage
#[test]
fn test_code_coverage() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_features(&[HEADER_MODULES_FEATURES, cpp_rule_classes::SUPPORTS_PIC]),
    );
    t.use_configuration(&[
        &format!(
            "--platforms={}",
            crate::testing::analysis_mock::PLATFORM_LABEL
        ),
        "--collect_code_coverage",
    ]);
    let x = t
        .scratch_configured_target(
            "foo",
            "x",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "package(features = ['header_modules'])",
                "cc_library(name = 'x', srcs = ['x.cc'])",
            ],
        )
        .expect("NullPointerException: no configured target //foo:x");
    // x.get(InstrumentedFilesInfo.STARLARK_CONSTRUCTOR)
    let info = x
        .get(&INSTRUMENTED_FILES_INFO.key())
        .expect("NullPointerException: no InstrumentedFilesInfo");
    let info = downcast_info::<InstrumentedFilesInfo>(&info)
        .expect("ClassCastException: not an InstrumentedFilesInfo");
    let names = base_artifact_names(info.get_instrumentation_metadata_files().to_list().iter());
    assert_contains_exactly(&names, &["x.pic.gcno"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:586 CcLibraryConfiguredTargetTest.testDisablingHeaderModulesWhenDependingOnModuleBuildTransitively
#[test]
fn test_disabling_header_modules_when_depending_on_module_build_transitively() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[HEADER_MODULES_FEATURES]),
    );
    t.use_configuration(&[]);
    t.scratch.file(
        "module/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
package(features = ['header_modules'])
cc_library(
    name = 'module',
    srcs = ['a.cc', 'a.h'],
)
"#],
    );
    t.scratch.file(
        "nomodule/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
package(features = ['-header_modules'])
cc_library(
    name = 'nomodule',
    srcs = ['a.cc', 'a.h'],
    deps = ['//module']
)
"#],
    );
    let module_action = get_cpp_compile_action(&mut t, "//module:module");
    let options = as_cpp_compile_action(&module_action)
        .get_compiler_options()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"));
    assert!(
        options.iter().any(|o| o == "module_name://module:module"),
        "{options:?}"
    );
    let no_module_action = get_cpp_compile_action(&mut t, "//nomodule:nomodule");
    let options = as_cpp_compile_action(&no_module_action)
        .get_compiler_options()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"));
    assert!(
        !options.iter().any(|o| o == "module_name://module:module"),
        "{options:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:650 CcLibraryConfiguredTargetTest.testCompileHeaderModules
#[test]
#[ignore = "needs BuildViewTestCase.getGenfilesArtifact (BuildViewTestCase.java:1632), which the harness does not have yet"]
fn test_compile_header_modules() {}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:693 CcLibraryConfiguredTargetTest.testModuleUpperBoundsWithoutIncludeScanning
#[test]
fn test_module_upper_bounds_without_include_scanning() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_features(&[HEADER_MODULES_FEATURES, cpp_rule_classes::SUPPORTS_PIC]),
    );
    t.use_configuration(&[&format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    )]);
    t.scratch.file(
        "module/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
package(features = ['header_modules', 'use_header_modules'])
cc_library(
    name = 'a',
    srcs = ['a.h'],
)
cc_library(
    name = 'b',
    srcs = ['b.h'],
    deps = [':a'],
)
cc_library(
    name = 'c',
    srcs = ['c.cc'],
    deps = [':b'],
)
"#],
    );
    let module_a = get_target(&mut t, "//module:a");
    let a_module_artifact = t.get_bin_artifact("_objs/a/a.pic.pcm", &module_a);
    let module_b = get_target(&mut t, "//module:b");
    let b_module_artifact = t.get_bin_artifact("_objs/b/b.pic.pcm", &module_b);

    // Without include scanning, all transitive modules are inputs to the object compile, but only
    // the modules of direct dependencies are passed to the compiler as top-level modules.
    let module_c = get_target(&mut t, "//module:c");
    let c_object_artifact = t.get_bin_artifact("_objs/c/c.pic.o", &module_c);
    let c_object_action = cpp_compile_action_of(&mut t, &c_object_artifact);
    assert_artifacts_exactly(
        &get_header_modules(&c_object_action.get_inputs()),
        &[&a_module_artifact, &b_module_artifact],
    );
    let arguments = CommandAction::get_arguments(as_cpp_compile_action(&c_object_action))
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"));
    assert_contains_exactly(&get_header_module_flags(&arguments), &["b.pic.pcm"]);

    // The same holds for the module compile of b, which additionally advertises all transitive
    // modules as discovered modules for use by dependent actions.
    let b_module_action = cpp_compile_action_of(&mut t, &b_module_artifact);
    assert_artifacts_exactly(
        &get_header_modules(&b_module_action.get_inputs()),
        &[&a_module_artifact],
    );
    assert_artifacts_exactly(
        &as_cpp_compile_action(&b_module_action)
            .get_discovered_modules()
            .to_list(),
        &[&a_module_artifact],
    );
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:743 CcLibraryConfiguredTargetTest.testModuleCodegenInputsWithoutIncludeScanning
#[test]
fn test_module_codegen_inputs_without_include_scanning() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[HEADER_MODULES_FEATURES]),
    );
    t.use_configuration(&[&format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    )]);
    t.scratch.file(
        "module/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
package(features = ['header_modules', 'use_header_modules', 'header_module_codegen'])
cc_library(
    name = 'a',
    srcs = ['a.h'],
)
cc_library(
    name = 'b',
    srcs = ['b.h'],
    deps = [':a'],
)
"#],
    );
    let module_a = get_target(&mut t, "//module:a");
    let a_module_artifact = t.get_bin_artifact("_objs/a/a.pcm", &module_a);

    // Compiling b's module file to an object file loads the module file, which in turn loads the
    // module files it imports, so those are inputs even though the source of the codegen action is
    // not itself compiled with header modules.
    let module_b = get_target(&mut t, "//module:b");
    let b_module_object_artifact = t.get_bin_artifact("_objs/b/b.pcm.o", &module_b);
    let b_module_codegen_action = cpp_compile_action_of(&mut t, &b_module_object_artifact);
    assert!(get_header_modules(&b_module_codegen_action.get_inputs()).contains(&a_module_artifact));
    t.assert_no_events();
}

/// `setupPackagesForSourcesWithSameBaseNameTests()`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:778 CcLibraryConfiguredTargetTest.setupPackagesForSourcesWithSameBaseNameTests
fn setup_packages_for_sources_with_same_base_name_tests(t: &BuildViewTestCase) {
    t.scratch.file(
        "foo/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = 'lib',
    srcs = ['a.cc', 'subpkg1/b.cc', 'subpkg1/a.c', '//bar:srcs', 'subpkg2/A.c'],
)
"#],
    );
    t.scratch
        .file("bar/BUILD", &["filegroup(name = 'srcs', srcs = ['a.cpp'])"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:792 CcLibraryConfiguredTargetTest.testContainingSourcesWithSameBaseName
#[test]
fn test_containing_sources_with_same_base_name() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::SUPPORTS_PIC]),
    );
    t.use_configuration(&[&format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    )]);
    setup_packages_for_sources_with_same_base_name_tests(&t);
    t.get_configured_target("//foo:lib");
    let lib = get_target(&mut t, "//foo:lib");
    let a0 = t.get_bin_artifact("_objs/lib/0/a.pic.o", &lib);
    let a1 = t.get_bin_artifact("_objs/lib/1/a.pic.o", &lib);
    let a2 = t.get_bin_artifact("_objs/lib/2/a.pic.o", &lib);
    let a3 = t.get_bin_artifact("_objs/lib/3/A.pic.o", &lib);
    let b = t.get_bin_artifact("_objs/lib/b.pic.o", &lib);

    for (object, source) in [
        (&a0, "foo/a.cc"),
        (&a1, "foo/subpkg1/a.c"),
        (&a2, "bar/a.cpp"),
        (&a3, "foo/subpkg2/A.c"),
        (&b, "foo/subpkg1/b.cc"),
    ] {
        // assertThat(getGeneratingAction(object)).isNotNull()
        assert!(
            t.get_generating_action(object).is_some(),
            "no generating action for {}",
            object.get_exec_path_string()
        );
        let action = t.get_generating_action(object).expect("checked above");
        let source = t.get_source_artifact(source);
        assert!(action.get_inputs().to_list().contains(&source));
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:900 CcLibraryConfiguredTargetTest.testCompileHeaderModulesTransitively
#[test]
#[ignore = "needs BuildViewTestCase.getGenfilesArtifact (BuildViewTestCase.java:1615, :1632), which the harness does not have yet"]
fn test_compile_header_modules_transitively() {}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:983 CcLibraryConfiguredTargetTest.testCompileUsingHeaderModulesTransitively
#[test]
#[ignore = "needs BuildViewTestCase.getGenfilesArtifact (BuildViewTestCase.java:1615, :1632), which the harness does not have yet"]
fn test_compile_using_header_modules_transitively() {}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1040 CcLibraryConfiguredTargetTest.testToolchainWithoutPicForNoPicCompilation
#[test]
fn test_toolchain_without_pic_for_no_pic_compilation() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_features(&[cpp_rule_classes::NO_LEGACY_FEATURES])
            .with_action_configs(&[
                CppActionNames::CPP_COMPILE,
                CppActionNames::CPP_LINK_EXECUTABLE,
                CppActionNames::CPP_LINK_NODEPS_DYNAMIC_LIBRARY,
                CppActionNames::CPP_LINK_DYNAMIC_LIBRARY,
                CppActionNames::CPP_LINK_STATIC_LIBRARY,
                CppActionNames::STRIP,
            ]),
    );
    t.use_configuration(&["--features=-supports_pic"]);
    t.scratch_configured_target(
        "a",
        "a",
        &[
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_binary(name='a', srcs=['a.cc'], deps=[':b'])",
            "cc_library(name='b', srcs=['b.cc'])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1065 CcLibraryConfiguredTargetTest.testNoCppModuleMap
#[test]
#[ignore = "needs CcCompilationContext.getCppModuleMap (CcCompilationContext.java:546), which blaze_rules' cc_compilation_context.rs does not expose"]
fn test_no_cpp_module_map() {}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1084 CcLibraryConfiguredTargetTest.testCppModuleMap
#[test]
#[ignore = "needs CcCompilationContext.getCppModuleMap (CcCompilationContext.java:546), which blaze_rules' cc_compilation_context.rs does not expose, and ActionsTestUtil.createContextForFileWriteAction (ActionsTestUtil.java:182), which the harness does not have"]
fn test_cpp_module_map() {}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1106 CcLibraryConfiguredTargetTest.testFilesToBuildWithPrecompiledStaticLibrary
#[test]
fn test_files_to_build_with_precompiled_static_library() {
    let mut t = set_up();
    let hello = t
        .scratch_configured_target(
            "precompiled",
            "library",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name = 'library', ",
                "           srcs = ['missing.a'])",
            ],
        )
        .expect("NullPointerException: no configured target //precompiled:library");
    let files = get_files_to_build(&hello).to_list();
    let strings = t.artifacts_to_strings(files.iter());
    assert!(
        !strings.contains("src precompiled/missing.a"),
        "{strings:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1119 CcLibraryConfiguredTargetTest.testAllowDuplicateNonCompiledSources
#[test]
fn test_allow_duplicate_non_compiled_sources() {
    let mut t = set_up();
    let x = t.scratch_configured_target(
        "x",
        "x",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "filegroup(name = 'xso', srcs = ['x.so'])",
            "cc_library(name = 'x', srcs = ['x.so', ':xso'])",
        ],
    );
    assert!(x.is_some());
}
