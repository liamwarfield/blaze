//! Port of `src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java`,
//! in steps: the methods from `testDefinesAndMakeVariables` to
//! `testAdditionalCompilerInputsArePassedToCompileFromLocalDefines` (:160 to :2739), the whole
//! class.

use std::collections::{HashSet, VecDeque};

use blaze_actions::actions::action::CommandAction;
use blaze_actions::actions::artifact::Artifact;
use blaze_actions::analysis::actions::abstract_file_write_action::{
    AbstractFileWriteAction, FileWriteExecutionContext,
};
use blaze_actions::analysis::actions::file_write_action::FileWriteAction;
use blaze_actions::analysis::actions::parameter_file_write_action::ParameterFileWriteAction;
use blaze_actions::analysis::actions::spawn_action::SpawnAction;
use blaze_actions::rules::cpp::solib_symlink_action::MAX_FILENAME_LENGTH;
use blaze_analysis::configured_target::ConfiguredTarget;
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

use crate::testing::actions_test_util::create_context_for_file_write_action;
use crate::testing::build_view_test_case::{
    get_default_runfiles, get_files_to_build, get_first_artifact_ending_with, get_output_group,
};
use crate::testing::cpp::cc_linking_context::linker_input;
use crate::testing::cpp::{CcInfo, LibraryToLink, get_depset_artifacts};
use crate::testing::dummy_test_fragment::DUMMY_TEST_FRAGMENT;
use crate::testing::mock_cc_support::{BazelMockCcSupport, CcToolchainConfig};
use crate::testing::test_constants::TOOLS_REPOSITORY;
use crate::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, MakeVariableTesterRule, TestRuleClassProvider,
};
use crate::testing::{
    BuildViewTestCase, assert_contains_at_least_in_order, assert_contains_exactly,
    assert_contains_sublist, base_artifact_names,
};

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

/// `actionsTestUtil().findTransitivePrerequisitesOf(artifact, CppCompileAction.class)`: the
/// generating actions reached breadth-first from `artifact`, kept when they are
/// `CppCompileAction`s.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:724 ActionsTestUtil.findTransitivePrerequisitesOf
pub(crate) fn find_transitive_prerequisites_of(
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
    get_cpp_compile_action_of_target(t, &target)
}

/// `getCppCompileAction(target)`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:114 CcLibraryConfiguredTargetTest.getCppCompileAction
fn get_cpp_compile_action_of_target(
    t: &mut BuildViewTestCase,
    target: &ConfiguredTarget,
) -> blaze_actions::ActionRef {
    let files_to_build = get_files_to_build(target).to_list();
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
fn test_files_to_build() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[
            cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER,
            cpp_rule_classes::SUPPORTS_INTERFACE_SHARED_LIBRARIES,
        ]),
    );
    let platform = crate::testing::analysis_mock::PLATFORM_LABEL;
    t.use_configuration(&[
        &format!("--platforms={platform}"),
        "--experimental_platform_in_output_dir",
        &format!("--experimental_override_name_platform_in_output_dir={platform}=k8"),
    ]);
    let hello = get_target(&mut t, "//hello:hello");
    let cpu = "k8"; // CPU of the platform specified with --platforms
    let archive = t.get_bin_artifact("libhello.a", &hello);
    let impl_shared_object = t.get_bin_artifact("libhello.so", &hello);
    let impl_interface_shared_object = t.get_bin_artifact("libhello.ifso", &hello);
    let impl_shared_object_link =
        t.get_shared_artifact(&format!("_solib_{cpu}/libhello_Slibhello.so"), &hello);
    let impl_interface_shared_object_link =
        t.get_shared_artifact(&format!("_solib_{cpu}/libhello_Slibhello.ifso"), &hello);
    assert_artifacts_exactly(
        &get_files_to_build(&hello).to_list(),
        &[&archive, &impl_shared_object, &impl_interface_shared_object],
    );
    let cc_info = CcInfo::get(&hello).expect("NullPointerException: no CcInfo");
    assert_artifacts_exactly(
        &LibraryToLink::get_dynamic_libraries_for_linking(
            &cc_info.get_transitive_cc_native_libraries_for_tests(),
        ),
        &[&impl_interface_shared_object_link],
    );
    assert_artifacts_exactly(
        &cc_info
            .get_cc_linking_context()
            .get_dynamic_libraries_for_runtime(/* linking_statically= */ false),
        &[&impl_shared_object_link],
    );
}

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
fn test_files_to_build_with_interface_shared_objects() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[
            cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER,
            cpp_rule_classes::SUPPORTS_INTERFACE_SHARED_LIBRARIES,
        ]),
    );
    let platform = crate::testing::analysis_mock::PLATFORM_LABEL;
    t.use_configuration(&[
        &format!("--platforms={platform}"),
        "--experimental_platform_in_output_dir",
        &format!("--experimental_override_name_platform_in_output_dir={platform}=k8"),
    ]);
    let hello = get_target(&mut t, "//hello:hello");
    let cpu = "k8"; // CPU of the platform specified with --platforms
    let archive = t.get_bin_artifact("libhello.a", &hello);
    let shared_object = t.get_bin_artifact("libhello.ifso", &hello);
    let impl_shared_object = t.get_bin_artifact("libhello.so", &hello);
    let shared_object_link =
        t.get_shared_artifact(&format!("_solib_{cpu}/libhello_Slibhello.ifso"), &hello);
    let impl_shared_object_link =
        t.get_shared_artifact(&format!("_solib_{cpu}/libhello_Slibhello.so"), &hello);
    assert_artifacts_exactly(
        &get_files_to_build(&hello).to_list(),
        &[&archive, &shared_object, &impl_shared_object],
    );
    let cc_info = CcInfo::get(&hello).expect("NullPointerException: no CcInfo");
    assert_artifacts_exactly(
        &LibraryToLink::get_dynamic_libraries_for_linking(
            &cc_info.get_transitive_cc_native_libraries_for_tests(),
        ),
        &[&shared_object_link],
    );
    assert_artifacts_exactly(
        &cc_info
            .get_cc_linking_context()
            .get_dynamic_libraries_for_runtime(/* linking_statically= */ false),
        &[&impl_shared_object_link],
    );
}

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
    assert!(
        t.artifact_by_path(&files_to_build, &[".a", ".obj"])
            .is_some()
    );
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
fn test_compile_header_modules() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&["compile_header_modules"]),
    );
    t.use_configuration(&[&format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    )]);
    t.scratch.file(
        "module/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
package(features = ['header_modules'])
cc_library(
    name = 'a',
    srcs = ['a.h', 'a.cc'],
    deps = ['b']
)
cc_library(
    name = 'b',
    srcs = ['b.h'],
    textual_hdrs = ['t.h'],
)
"#],
    );
    let module_b = get_target(&mut t, "//module:b");
    let b_module_artifact = t.get_bin_artifact("_objs/b/b.pic.pcm", &module_b);
    let b_module_action = cpp_compile_action_of(&mut t, &b_module_artifact);
    let b_h = t.get_source_artifact("module/b.h");
    let t_h = t.get_source_artifact("module/t.h");
    assert_artifacts_exactly(
        &as_cpp_compile_action(&b_module_action).get_include_scanner_sources(),
        &[&b_h, &t_h],
    );
    let b_cppmap = t.get_genfiles_artifact("b.cppmap", &module_b);
    assert!(b_module_action.get_inputs().to_list().contains(&b_cppmap));

    let module_a = get_target(&mut t, "//module:a");
    let a_object_artifact = t.get_bin_artifact("_objs/a/a.pic.o", &module_a);
    let a_object_action = cpp_compile_action_of(&mut t, &a_object_artifact);
    let a_cc = t.get_source_artifact("module/a.cc");
    assert_artifacts_exactly(
        &as_cpp_compile_action(&a_object_action).get_include_scanner_sources(),
        &[&a_cc],
    );
    let b_pcm = t.get_bin_artifact("_objs/b/b.pic.pcm", &module_b);
    assert!(
        as_cpp_compile_action(&a_object_action)
            .get_cc_compilation_context()
            .get_transitive_modules(true)
            .to_list()
            .contains(&b_pcm)
    );
    let b_cppmap = t.get_genfiles_artifact("b.cppmap", &module_b);
    assert!(a_object_action.get_inputs().to_list().contains(&b_cppmap));
    t.assert_no_events();
}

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

/// `STL_CPPMAP`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:63 CcLibraryConfiguredTargetTest.STL_CPPMAP
const STL_CPPMAP: &str = "stl_cc_library.cppmap";
/// `CROSSTOOL_CPPMAP`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:64 CcLibraryConfiguredTargetTest.CROSSTOOL_CPPMAP
const CROSSTOOL_CPPMAP: &str = "crosstool.cppmap";

/// `getNonSystemModuleMaps(input)`: the module maps of `input` other than the STL and crosstool
/// ones.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:621 CcLibraryConfiguredTargetTest.getNonSystemModuleMaps
fn get_non_system_module_maps(input: &NestedSet<Artifact>) -> Vec<Artifact> {
    input
        .to_list()
        .iter()
        .filter(|a| {
            let path = a.get_exec_path();
            cpp_file_types::CPP_MODULE_MAP.matches_item(path)
                && !path.ends_with(&PathFragment::create(STL_CPPMAP))
                && !path.ends_with(&PathFragment::create(CROSSTOOL_CPPMAP))
        })
        .cloned()
        .collect()
}

/// `setupPackagesForModuleTests(useHeaderModules)`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:825 CcLibraryConfiguredTargetTest.setupPackagesForModuleTests
fn setup_packages_for_module_tests(t: &BuildViewTestCase, use_header_modules: bool) {
    t.scratch.file(
        "module/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
package(features = ['header_modules'])
cc_library(
    name = 'b',
    srcs = ['b.h'],
    deps = ['//nomodule:a'],
)
cc_library(
    name = 'g',
    srcs = ['g.h', 'g.cc'],
    deps = ['//nomodule:c'],
)
cc_library(
    name = 'j',
    srcs = ['j.h', 'j.cc'],
    deps = ['//nomodule:c', '//nomodule:i'],
)
"#],
    );
    let package_line = format!(
        "package(features = ['-header_modules'{}])",
        if use_header_modules {
            ", 'use_header_modules'"
        } else {
            ""
        }
    );
    t.scratch.file(
        "nomodule/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            &package_line,
            "cc_library(",
            "    name = 'y',",
            "    srcs = ['y.h'],",
            ")",
            "cc_library(",
            "    name = 'z',",
            "    srcs = ['z.h'],",
            "    deps = [':y'],",
            ")",
            "cc_library(",
            "    name = 'a',",
            "    srcs = ['a.h'],",
            "    deps = [':z'],",
            ")",
            "cc_library(",
            "    name = 'c',",
            "    srcs = ['c.h', 'c.cc'],",
            "    deps = ['//module:b'],",
            ")",
            "cc_library(",
            "    name = 'd',",
            "    srcs = ['d.h', 'd.cc'],",
            "    deps = [':c'],",
            ")",
            "cc_library(",
            "    name = 'e',",
            "    srcs = ['e.h'],",
            "    deps = [':a'],",
            ")",
            "cc_library(",
            "    name = 'f',",
            "    srcs = ['f.h', 'f.cc'],",
            "    deps = [':e'],",
            ")",
            "cc_library(",
            "    name = 'h',",
            "    srcs = ['h.h', 'h.cc'],",
            "    deps = ['//module:g'],",
            ")",
            "cc_library(",
            "    name = 'i',",
            "    srcs = ['i.h', 'i.cc'],",
            "    deps = [':h'],",
            ")",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:900 CcLibraryConfiguredTargetTest.testCompileHeaderModulesTransitively
#[test]
fn test_compile_header_modules_transitively() {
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
    setup_packages_for_module_tests(&t, /* use_header_modules= */ false);

    // The //nomodule:f target only depends on non-module targets, thus it should be module-free.
    let nomodule_f = get_target(&mut t, "//nomodule:f");
    let nomodule_e = get_target(&mut t, "//nomodule:e");
    let f_pcm = t.get_bin_artifact("_objs/f/f.pic.pcm", &nomodule_f);
    assert!(t.get_generating_action(&f_pcm).is_none());
    let f_object_artifact = t.get_bin_artifact("_objs/f/f.pic.o", &nomodule_f);
    let f_object_action = cpp_compile_action_of(&mut t, &f_object_artifact);
    // Only the module map of f itself itself and the direct dependencies are needed.
    let f_cppmap = t.get_genfiles_artifact("f.cppmap", &nomodule_f);
    let e_cppmap = t.get_genfiles_artifact("e.cppmap", &nomodule_e);
    assert_artifacts_exactly(
        &get_non_system_module_maps(&f_object_action.get_inputs()),
        &[&f_cppmap, &e_cppmap],
    );
    assert!(get_header_modules(&f_object_action.get_inputs()).is_empty());
    let f_cc = t.get_source_artifact("nomodule/f.cc");
    let f_compile = as_cpp_compile_action(&f_object_action);
    assert_artifacts_exactly(&f_compile.get_include_scanner_sources(), &[&f_cc]);
    let options = f_compile
        .get_compiler_options()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"));
    assert!(get_header_module_flags(&options).is_empty());

    // The //nomodule:c target will get the header module for //module:b, which is a direct
    // dependency.
    let nomodule_c = get_target(&mut t, "//nomodule:c");
    let c_pcm = t.get_bin_artifact("_objs/c/c.pic.pcm", &nomodule_c);
    assert!(t.get_generating_action(&c_pcm).is_none());
    let c_object_artifact = t.get_bin_artifact("_objs/c/c.pic.o", &nomodule_c);
    let c_object_action = cpp_compile_action_of(&mut t, &c_object_artifact);
    let b_cppmap = t.get_genfiles_artifact_for_label("b.cppmap", "//module:b");
    let c_cppmap = t.get_genfiles_artifact("c.cppmap", &nomodule_c);
    assert_artifacts_exactly(
        &get_non_system_module_maps(&c_object_action.get_inputs()),
        &[&b_cppmap, &c_cppmap],
    );
    assert!(get_header_modules(&c_object_action.get_inputs()).is_empty());
    // All headers of transitive dependencies that are built as modules are needed as entry points
    // for include scanning.
    let c_cc = t.get_source_artifact("nomodule/c.cc");
    let c_compile = as_cpp_compile_action(&c_object_action);
    assert_artifacts_exactly(&c_compile.get_include_scanner_sources(), &[&c_cc]);
    assert_eq!(c_compile.get_main_include_scanner_source(), c_cc);
    let options = c_compile
        .get_compiler_options()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"));
    assert!(get_header_module_flags(&options).is_empty());

    // The //nomodule:d target depends on //module:b via one indirection (//nomodule:c).
    t.get_configured_target("//nomodule:d");
    let nomodule_d = get_target(&mut t, "//nomodule:d");
    let d_pcm = t.get_bin_artifact("_objs/d/d.pic.pcm", &nomodule_d);
    assert!(t.get_generating_action(&d_pcm).is_none());
    let nomodule_d = get_target(&mut t, "//nomodule:d");
    let d_object_artifact = t.get_bin_artifact("_objs/d/d.pic.o", &nomodule_d);
    let d_object_action = cpp_compile_action_of(&mut t, &d_object_artifact);
    // Module map 'c.cppmap' is needed because it is a direct dependency.
    let c_cppmap = t.get_genfiles_artifact_for_label("c.cppmap", "//nomodule:c");
    let d_cppmap = t.get_genfiles_artifact_for_label("d.cppmap", "//nomodule:d");
    assert_artifacts_exactly(
        &get_non_system_module_maps(&d_object_action.get_inputs()),
        &[&c_cppmap, &d_cppmap],
    );
    assert!(get_header_modules(&d_object_action.get_inputs()).is_empty());
    let d_cc = t.get_source_artifact("nomodule/d.cc");
    let d_compile = as_cpp_compile_action(&d_object_action);
    assert_artifacts_exactly(&d_compile.get_include_scanner_sources(), &[&d_cc]);
    let options = d_compile
        .get_compiler_options()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"));
    assert!(get_header_module_flags(&options).is_empty());

    // The //module:j target depends on //module:g via //nomodule:h and on //module:b via
    // both //module:g and //nomodule:c.
    let module_j = get_target(&mut t, "//module:j");
    let j_object_artifact = t.get_bin_artifact("_objs/j/j.pic.o", &module_j);
    let j_object_action = cpp_compile_action_of(&mut t, &j_object_artifact);
    let module_b = get_target(&mut t, "//module:b");
    let b_pcm = t.get_bin_artifact("_objs/b/b.pic.pcm", &module_b);
    let module_g = get_target(&mut t, "//module:g");
    let g_pcm = t.get_bin_artifact("_objs/g/g.pic.pcm", &module_g);
    let j_compile = as_cpp_compile_action(&j_object_action);
    assert_artifacts_exactly(
        &get_header_modules(
            j_compile
                .get_cc_compilation_context()
                .get_transitive_modules(true),
        ),
        &[&b_pcm, &g_pcm],
    );
    let j_cc = t.get_source_artifact("module/j.cc");
    assert_artifacts_exactly(&j_compile.get_include_scanner_sources(), &[&j_cc]);
    assert_eq!(j_compile.get_main_include_scanner_source(), j_cc);
    assert_artifacts_exactly(
        &get_header_modules(
            j_compile
                .get_cc_compilation_context()
                .get_transitive_modules(true),
        ),
        &[&b_pcm, &g_pcm],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:983 CcLibraryConfiguredTargetTest.testCompileUsingHeaderModulesTransitively
#[test]
fn test_compile_using_header_modules_transitively() {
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
    setup_packages_for_module_tests(&t, /* use_header_modules= */ true);
    t.invalidate_packages();

    let nomodule_f = get_target(&mut t, "//nomodule:f");
    let nomodule_f_again = get_target(&mut t, "//nomodule:f");
    let f_object_artifact = t.get_bin_artifact("_objs/f/f.pic.o", &nomodule_f_again);
    let f_object_action = cpp_compile_action_of(&mut t, &f_object_artifact);
    // Only the module map of f itself itself and the direct dependencies are needed.
    let f_cppmap = t.get_genfiles_artifact("f.cppmap", &nomodule_f);
    let e_cppmap = t.get_genfiles_artifact_for_label("e.cppmap", "//nomodule:e");
    assert_artifacts_exactly(
        &get_non_system_module_maps(&f_object_action.get_inputs()),
        &[&f_cppmap, &e_cppmap],
    );

    t.get_configured_target("//nomodule:c");
    let nomodule_c = get_target(&mut t, "//nomodule:c");
    let c_object_artifact = t.get_bin_artifact("_objs/c/c.pic.o", &nomodule_c);
    let c_object_action = cpp_compile_action_of(&mut t, &c_object_artifact);
    let b_cppmap = t.get_genfiles_artifact_for_label("b.cppmap", "//module:b");
    let c_cppmap = t.get_genfiles_artifact_for_label("c.cppmap", "//nomodule:c");
    assert_artifacts_exactly(
        &get_non_system_module_maps(&c_object_action.get_inputs()),
        &[&b_cppmap, &c_cppmap],
    );
    let module_b = get_target(&mut t, "//module:b");
    let b_pcm = t.get_bin_artifact("_objs/b/b.pic.pcm", &module_b);
    assert_artifacts_exactly(
        &get_header_modules(
            as_cpp_compile_action(&c_object_action)
                .get_cc_compilation_context()
                .get_transitive_modules(true),
        ),
        &[&b_pcm],
    );

    t.get_configured_target("//nomodule:d");
    let nomodule_d = get_target(&mut t, "//nomodule:d");
    let d_object_artifact = t.get_bin_artifact("_objs/d/d.pic.o", &nomodule_d);
    let d_object_action = cpp_compile_action_of(&mut t, &d_object_artifact);
    let c_cppmap = t.get_genfiles_artifact_for_label("c.cppmap", "//nomodule:c");
    let d_cppmap = t.get_genfiles_artifact_for_label("d.cppmap", "//nomodule:d");
    assert_artifacts_exactly(
        &get_non_system_module_maps(&d_object_action.get_inputs()),
        &[&c_cppmap, &d_cppmap],
    );
    let module_b = get_target(&mut t, "//module:b");
    let b_pcm = t.get_bin_artifact("_objs/b/b.pic.pcm", &module_b);
    assert_artifacts_exactly(
        &get_header_modules(
            as_cpp_compile_action(&d_object_action)
                .get_cc_compilation_context()
                .get_transitive_modules(true),
        ),
        &[&b_pcm],
    );
}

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

/// `writeSimpleCcLibrary()`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1027 CcLibraryConfiguredTargetTest.writeSimpleCcLibrary
fn write_simple_cc_library(t: &BuildViewTestCase) {
    t.scratch.file(
        "module/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = 'map',
    srcs = ['a.cc', 'a.h'],
)
"#],
    );
}

/// `assertNoCppModuleMapAction(label)`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:132 CcLibraryConfiguredTargetTest.assertNoCppModuleMapAction
fn assert_no_cpp_module_map_action(t: &mut BuildViewTestCase, label: &str) {
    let target = get_target(t, label);
    assert!(
        CcInfo::get(&target)
            .expect("NullPointerException: no CcInfo")
            .get_cc_compilation_context()
            .get_cpp_module_map()
            .is_none()
    );
}

/// `getCppModuleMapData(moduleMap)`: what the module map's file write action writes.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:123 CcLibraryConfiguredTargetTest.getCppModuleMapData
fn get_cpp_module_map_data(t: &mut BuildViewTestCase, module_map: &Artifact) -> String {
    let action = t
        .get_generating_action(module_map)
        .expect("NullPointerException: no generating action");
    // (AbstractFileWriteAction) getGeneratingAction(moduleMap): rules_cc writes the module map
    // with `actions.write` of an Args object, so the action is a ParameterFileWriteAction.
    let action: &dyn AbstractFileWriteAction = action
        .as_any()
        .downcast_ref::<ParameterFileWriteAction>()
        .map(|a| a as &dyn AbstractFileWriteAction)
        .or_else(|| {
            action
                .as_any()
                .downcast_ref::<FileWriteAction>()
                .map(|a| a as &dyn AbstractFileWriteAction)
        })
        .expect("ClassCastException: not an AbstractFileWriteAction");
    let action_context = create_context_for_file_write_action(t.event_handler());
    let mut output = Vec::new();
    action
        .new_deterministic_writer(Some(&action_context as &dyn FileWriteExecutionContext))
        .unwrap_or_else(|e| panic!("{e:?}"))
        .write_to(&mut output)
        .unwrap_or_else(|e| panic!("IOException: {e}"));
    String::from_utf8(output).expect("utf-8")
}

/// Java's `containsMatch("private textual header \".*module\\/a.h\"")`: some line holds
/// `private textual header "`, later `module/a`, one more character and `h"`.
///
/// PORT: written out by hand (the crate has no regex dependency); `.` stops at Java's line
/// terminators.
fn contains_private_textual_header_a_h(data: &str) -> bool {
    let prefix = "private textual header \"";
    data.match_indices(prefix).any(|(i, _)| {
        let rest = &data[i + prefix.len()..];
        let line = rest
            .split(|c| matches!(c, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}'))
            .next()
            .unwrap_or("");
        line.match_indices("module/a").any(|(j, m)| {
            let mut tail = line[j + m.len()..].chars();
            tail.next().is_some() && tail.as_str().starts_with("h\"")
        })
    })
}

/// Java's `doesNotContainMatch("(?<!(private textual )|(private ))header")` turned around: whether
/// some `header` is preceded by neither `private textual ` nor `private `.
///
/// PORT: written out by hand (the crate has no regex dependency): the negative look-behind
/// (both alternatives sit inside it) is checked at each occurrence of `header`.
fn has_header_without_private_prefix(data: &str) -> bool {
    data.match_indices("header").any(|(i, _)| {
        let before = &data[..i];
        !before.ends_with("private textual ") && !before.ends_with("private ")
    })
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1065 CcLibraryConfiguredTargetTest.testNoCppModuleMap
#[test]
fn test_no_cpp_module_map() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_features(&[cpp_rule_classes::NO_LEGACY_FEATURES, cpp_rule_classes::PIC])
            .with_action_configs(&[
                CppActionNames::CPP_COMPILE,
                CppActionNames::CPP_LINK_EXECUTABLE,
                CppActionNames::CPP_LINK_NODEPS_DYNAMIC_LIBRARY,
                CppActionNames::CPP_LINK_DYNAMIC_LIBRARY,
                CppActionNames::CPP_LINK_STATIC_LIBRARY,
            ]),
    );
    t.use_configuration(&[]);
    write_simple_cc_library(&t);
    assert_no_cpp_module_map_action(&mut t, "//module:map");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1084 CcLibraryConfiguredTargetTest.testCppModuleMap
#[test]
fn test_cpp_module_map() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::MODULE_MAPS]),
    );
    t.use_configuration(&[]);
    write_simple_cc_library(&t);

    let lib = get_target(&mut t, "//module:map");
    let module_map = CcInfo::get(&lib)
        .expect("NullPointerException: no CcInfo")
        .get_cc_compilation_context()
        .get_cpp_module_map()
        .cloned()
        .expect("NullPointerException: no module map");
    let module_map_data = get_cpp_module_map_data(&mut t, &module_map);
    assert!(
        module_map_data.contains("use \"crosstool\""),
        "{module_map_data}"
    );
    // containsMatch("private textual header \".*module\\/a.h\"")
    assert!(
        contains_private_textual_header_a_h(&module_map_data),
        "{module_map_data}"
    );
    // check there are no public headers: doesNotContainMatch("(?<!(private textual )|(private ))header")
    assert!(
        !has_header_without_private_prefix(&module_map_data),
        "{module_map_data}"
    );
}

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

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1131 CcLibraryConfiguredTargetTest.testDoNotCompileSourceFilesInHeaders
#[test]
fn test_do_not_compile_source_files_in_headers() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::PARSE_HEADERS]),
    );
    t.use_configuration(&["--features=parse_headers"]);
    let x = t
        .scratch_configured_target(
            "x",
            "x",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name = 'x', hdrs = ['x.cc'])",
            ],
        )
        .expect("NullPointerException: no configured target //x:x");
    let object = t.get_bin_artifact("_objs/x/x.o", &x);
    assert!(t.get_generating_action(&object).is_none());
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1148 CcLibraryConfiguredTargetTest.testProcessHeadersInDependencies
#[test]
fn test_process_headers_in_dependencies() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::PARSE_HEADERS]),
    );
    t.use_configuration(&[
        "--features=parse_headers",
        "--process_headers_in_dependencies",
    ]);
    let x = t
        .scratch_configured_target(
            "foo",
            "x",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name = 'x', deps = [':y'])",
                "cc_library(name = 'y', hdrs = ['y.h'])",
            ],
        )
        .expect("NullPointerException: no configured target //foo:x");
    assert_eq!(
        base_artifact_names(
            get_output_group(&x, output_group_info::HIDDEN_TOP_LEVEL)
                .to_list()
                .iter()
        )
        .join(" "),
        "y.h.processed"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1167 CcLibraryConfiguredTargetTest.testProcessHeadersInDependenciesOfBinaries
#[test]
fn test_process_headers_in_dependencies_of_binaries() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::PARSE_HEADERS]),
    );
    t.use_configuration(&[
        "--features=parse_headers",
        "--process_headers_in_dependencies",
    ]);
    let x = t
        .scratch_configured_target(
            "foo",
            "x",
            &[
                "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_binary(name = 'x', deps = [':y', ':z'])",
                "cc_library(name = 'y', hdrs = ['y.h'])",
                "cc_library(name = 'z', srcs = ['z.cc'])",
            ],
        )
        .expect("NullPointerException: no configured target //foo:x");
    let hidden_top_level = base_artifact_names(
        get_output_group(&x, output_group_info::HIDDEN_TOP_LEVEL)
            .to_list()
            .iter(),
    )
    .join(" ");
    assert!(
        !hidden_top_level.contains("y.h.processed"),
        "{hidden_top_level}"
    );
    assert!(!hidden_top_level.contains("z.pic.o"), "{hidden_top_level}");
    let validation = base_artifact_names(
        get_output_group(&x, output_group_info::VALIDATION)
            .to_list()
            .iter(),
    )
    .join(" ");
    assert!(validation.contains("y.h.processed"), "{validation}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1192 CcLibraryConfiguredTargetTest.testDoNotProcessHeadersInDependencies
#[test]
fn test_do_not_process_headers_in_dependencies() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::PARSE_HEADERS]),
    );
    t.use_configuration(&["--features=parse_headers"]);
    let x = t
        .scratch_configured_target(
            "foo",
            "x",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name = 'x', deps = [':y'])",
                "cc_library(name = 'y', hdrs = ['y.h'])",
            ],
        )
        .expect("NullPointerException: no configured target //foo:x");
    assert_eq!(
        base_artifact_names(
            get_output_group(&x, output_group_info::HIDDEN_TOP_LEVEL)
                .to_list()
                .iter()
        )
        .join(" "),
        ""
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1211 CcLibraryConfiguredTargetTest.testProcessHeadersInCompileOnlyMode
#[test]
fn test_process_headers_in_compile_only_mode() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::PARSE_HEADERS]),
    );
    t.use_configuration(&[
        "--features=parse_headers",
        "--process_headers_in_dependencies",
    ]);
    let y = t
        .scratch_configured_target(
            "foo",
            "y",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name = 'x', deps = [':y'])",
                "cc_library(name = 'y', hdrs = ['y.h'])",
            ],
        )
        .expect("NullPointerException: no configured target //foo:y");
    assert_eq!(
        base_artifact_names(
            get_output_group(&y, output_group_info::FILES_TO_COMPILE)
                .to_list()
                .iter()
        )
        .join(" "),
        "y.h.processed"
    );
}

/// `getGeneratingCompileAction(packageRelativePath, owner)`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1296 CcLibraryConfiguredTargetTest.getGeneratingCompileAction
fn get_generating_compile_action(
    t: &mut BuildViewTestCase,
    package_relative_path: &str,
    owner: &ConfiguredTarget,
) -> blaze_actions::ActionRef {
    let artifact = t.get_bin_artifact(package_relative_path, owner);
    cpp_compile_action_of(t, &artifact)
}

/// The setup the three mnemonic cases share.
fn scratch_parse_headers_target(
    flags: &[&str],
    rule: &str,
) -> (BuildViewTestCase, ConfiguredTarget) {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::PARSE_HEADERS]),
    );
    t.use_configuration(flags);
    let x = t
        .scratch_configured_target(
            "foo",
            "x",
            &["load('@rules_cc//cc:cc_library.bzl', 'cc_library')", rule],
        )
        .expect("NullPointerException: no configured target //foo:x");
    (t, x)
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1230 CcLibraryConfiguredTargetTest.testSrcCompileActionMnemonic
#[test]
fn test_src_compile_action_mnemonic() {
    let (mut t, x) = scratch_parse_headers_target(
        &[
            "--features=parse_headers",
            "--process_headers_in_dependencies",
        ],
        "cc_library(name = 'x', srcs = ['a.cc'])",
    );
    assert_eq!(
        get_generating_compile_action(&mut t, "_objs/x/a.o", &x).get_mnemonic(),
        "CppCompile"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1249 CcLibraryConfiguredTargetTest.testHeaderCompileActionMnemonic
#[test]
fn test_header_compile_action_mnemonic() {
    let (mut t, x) = scratch_parse_headers_target(
        &[
            "--features=parse_headers",
            "--process_headers_in_dependencies",
        ],
        "cc_library(name = 'x', srcs = ['y.h'], hdrs = ['z.h'])",
    );
    assert_eq!(
        get_generating_compile_action(&mut t, "_objs/x/y.h.processed", &x).get_mnemonic(),
        "CppCompile"
    );
    assert_eq!(
        get_generating_compile_action(&mut t, "_objs/x/z.h.processed", &x).get_mnemonic(),
        "CppCompile"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1271 CcLibraryConfiguredTargetTest.testIncompatibleUseCppCompileHeaderMnemonic
#[test]
fn test_incompatible_use_cpp_compile_header_mnemonic() {
    let (mut t, x) = scratch_parse_headers_target(
        &[
            "--incompatible_use_cpp_compile_header_mnemonic",
            "--features=parse_headers",
            "--process_headers_in_dependencies",
        ],
        "cc_library(name = 'x', srcs = ['a.cc', 'y.h'], hdrs = ['z.h'])",
    );
    assert_eq!(
        get_generating_compile_action(&mut t, "_objs/x/a.o", &x).get_mnemonic(),
        "CppCompile"
    );
    assert_eq!(
        get_generating_compile_action(&mut t, "_objs/x/y.h.processed", &x).get_mnemonic(),
        "CppCompileHeader"
    );
    assert_eq!(
        get_generating_compile_action(&mut t, "_objs/x/z.h.processed", &x).get_mnemonic(),
        "CppCompileHeader"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1302 CcLibraryConfiguredTargetTest.testIncludePathOrder
#[test]
fn test_include_path_order() {
    let mut t = set_up();
    t.use_configuration(&["--incompatible_merge_genfiles_directory=false"]);
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_library(",
            "    name = 'bar',",
            "    includes = ['bar'],",
            ")",
            "cc_library(",
            "    name = 'foo',",
            "    srcs = ['foo.cc'],",
            "    includes = ['foo'],",
            "    deps = [':bar'],",
            ")",
        ],
    );
    let target = t
        .get_configured_target("//foo")
        .expect("NullPointerException: no configured target //foo");
    let action = get_cpp_compile_action_of_target(&mut t, &target);
    let configuration = t
        .get_configuration(&target)
        .expect("NullPointerException: no configuration");
    let genfiles_dir = configuration
        .get_genfiles_fragment(&blaze_cmdline::repository_name::MAIN)
        .to_string();
    let bin_dir = configuration
        .get_bin_fragment(&blaze_cmdline::repository_name::MAIN)
        .to_string();
    let options = as_cpp_compile_action(&action)
        .get_compiler_options()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"));
    // Local include paths come first.
    let expected = [
        "-Ifoo/foo".to_string(),
        format!("-I{genfiles_dir}/foo/foo"),
        format!("-I{bin_dir}/foo/foo"),
        "-Ifoo/bar".to_string(),
        format!("-I{genfiles_dir}/foo/bar"),
        format!("-I{bin_dir}/foo/bar"),
    ];
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_contains_sublist(&options, &expected);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1337 CcLibraryConfiguredTargetTest.testDefinesOrder
#[test]
fn test_defines_order() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_library(",
            "    name = 'bar',",
            "    defines = ['BAR'],",
            ")",
            "cc_library(",
            "    name = 'foo',",
            "    srcs = ['foo.cc'],",
            "    defines = ['FOO'],",
            "    deps = [':bar'],",
            ")",
        ],
    );
    let action = get_cpp_compile_action(&mut t, "//foo");
    let options = as_cpp_compile_action(&action)
        .get_compiler_options()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"));
    // Inherited defines come first.
    assert_contains_sublist(&options, &["-DBAR", "-DFOO"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1359 CcLibraryConfiguredTargetTest.testLocalDefinesNotPassedTransitively
#[test]
fn test_local_defines_not_passed_transitively() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_library(",
            "    name = 'bar',",
            "    defines = ['TRANSITIVE_BAR'],",
            "    local_defines = ['LOCAL_BAR'],",
            ")",
            "cc_library(",
            "    name = 'foo',",
            "    srcs = ['foo.cc'],",
            "    defines = ['TRANSITIVE_FOO'],",
            "    local_defines = ['LOCAL_FOO'],",
            "    deps = [':bar'],",
            ")",
        ],
    );
    let action = get_cpp_compile_action(&mut t, "//foo");
    let options = as_cpp_compile_action(&action)
        .get_compiler_options()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"));
    // Inherited defines come first.
    assert_contains_sublist(
        &options,
        &["-DTRANSITIVE_BAR", "-DTRANSITIVE_FOO", "-DLOCAL_FOO"],
    );
    assert!(!options.iter().any(|o| o == "-DLOCAL_BAR"), "{options:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1387 CcLibraryConfiguredTargetTest.testLinkOptsNotPassedToStaticLink
#[test]
fn test_link_opts_not_passed_to_static_link() {
    let mut t = set_up();
    t.scratch_configured_target(
        "foo",
        "foo",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(",
            "    name = 'foo',",
            "    srcs = ['foo.cc'],",
            "    linkopts = ['-shared'],",
            ")",
        ],
    );
}

/// `COMPILATION_MODE_FEATURES`: cc_toolchain_config.bzl provides the "dbg", "fastbuild" and
/// "opt" features when it is requested.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1401 CcLibraryConfiguredTargetTest.COMPILATION_MODE_FEATURES
const COMPILATION_MODE_FEATURES: &str = "compilation_mode_features";

/// `getCompilationModeFlags(flags...)`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1403 CcLibraryConfiguredTargetTest.getCompilationModeFlags
fn get_compilation_mode_flags(t: &mut BuildViewTestCase, flags: &[&str]) -> Vec<String> {
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_features(&[COMPILATION_MODE_FEATURES, cpp_rule_classes::SUPPORTS_PIC]),
    );
    t.use_configuration(flags);
    t.scratch.overwrite_file(
        "mode/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'a', srcs = ['a.cc'])",
        ],
    );
    t.get_configured_target("//mode:a");
    let a = get_target(t, "//mode:a");
    let object_artifact = t.get_bin_artifact("_objs/a/a.pic.o", &a);
    let action = cpp_compile_action_of(t, &object_artifact);
    as_cpp_compile_action(&action)
        .get_compiler_options()
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"))
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1422 CcLibraryConfiguredTargetTest.testCompilationModeFeatures
#[test]
fn test_compilation_mode_features() {
    let mut t = set_up();
    let platforms = format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    );
    for (extra, present, absent) in [
        (None, "-fastbuild", ["-opt", "-dbg"]),
        (
            Some("--compilation_mode=fastbuild"),
            "-fastbuild",
            ["-opt", "-dbg"],
        ),
        (
            Some("--compilation_mode=opt"),
            "-opt",
            ["-fastbuild", "-dbg"],
        ),
        (
            Some("--compilation_mode=dbg"),
            "-dbg",
            ["-fastbuild", "-opt"],
        ),
    ] {
        let mut args: Vec<&str> = vec![platforms.as_str()];
        args.extend(extra);
        let flags = get_compilation_mode_flags(&mut t, &args);
        assert!(
            flags.iter().any(|f| f == present),
            "{present} not in {flags:?}"
        );
        // containsNoneOf
        for flag in absent {
            assert!(!flags.iter().any(|f| f == flag), "{flag} in {flags:?}");
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1519 CcLibraryConfiguredTargetTest.alwaysAddStaticAndDynamicLibraryToFilesToBuildWhenBuilding
#[test]
fn always_add_static_and_dynamic_library_to_files_to_build_when_building() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[
            cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER,
            cpp_rule_classes::SUPPORTS_INTERFACE_SHARED_LIBRARIES,
        ]),
    );
    t.use_configuration(&[&format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    )]);
    let target = t
        .scratch_configured_target(
            "a",
            "b",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name = 'b', srcs = ['source.cc'])",
            ],
        )
        .expect("NullPointerException: no configured target //a:b");
    let files = get_files_to_build(&target).to_list();
    let strings: Vec<String> = t.artifacts_to_strings(files.iter()).into_iter().collect();
    assert_contains_exactly(
        &strings,
        &["bin a/libb.a", "bin a/libb.ifso", "bin a/libb.so"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1541 CcLibraryConfiguredTargetTest.addOnlyStaticLibraryToFilesToBuildWhenWrappingIffImplicitOutput
#[test]
fn add_only_static_library_to_files_to_build_when_wrapping_iff_implicit_output() {
    // This shared library has the same name as the archive generated by this rule, so it should
    // override said archive. However, said archive should still be put in files to build.
    let mut t = set_up();
    let target = t
        .scratch_configured_target_and_data(
            "a",
            "b",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name = 'b', srcs = ['libb.so'])",
            ],
        )
        .expect("NullPointerException: no configured target //a:b");
    // Java's `!analysisMock.isThisBazel()` branch is not taken: Bazel's mock says true
    // (BazelAnalysisMock.java:883).
    let files = get_files_to_build(target.get_configured_target()).to_list();
    let strings = t.artifacts_to_strings(files.iter());
    assert!(strings.is_empty(), "{strings:?}");
}

/// `librariesToLinkExcludingCxxRuntimes(target)`: the libraries of the target's linking context
/// whose static library (when it has one) is not under `third_party/stl`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1561 CcLibraryConfiguredTargetTest.librariesToLinkExcludingCxxRuntimes
fn libraries_to_link_excluding_cxx_runtimes(target: &ConfiguredTarget) -> Vec<LibraryToLink> {
    CcInfo::get(target)
        .expect("NullPointerException: no CcInfo")
        .get_cc_linking_context()
        .get_libraries()
        .to_list()
        .iter()
        .filter(|x| {
            // A LibraryToLink object doesn't have a path we can check.
            // We arbitrarily use its static library field to check against third_party/stl.
            match x.get_static_library() {
                None => true,
                Some(static_library) => !static_library
                    .get_root_relative_path()
                    .starts_with(&PathFragment::create("third_party/stl")),
            }
        })
        .cloned()
        .collect()
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1578 CcLibraryConfiguredTargetTest.addStaticLibraryToStaticSharedLinkParamsWhenBuilding
#[test]
fn add_static_library_to_static_shared_link_params_when_building() {
    let mut t = set_up();
    let target = t
        .scratch_configured_target(
            "a",
            "foo",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name = 'foo', srcs = ['foo.cc'])",
            ],
        )
        .expect("NullPointerException: no configured target //a:foo");
    let libraries = libraries_to_link_excluding_cxx_runtimes(&target);
    assert_eq!(libraries.len(), 1);
    let library = &libraries[0];
    // We may get either a static library or pic static library depending on platform.
    let library_to_use = library
        .get_pic_static_library()
        .or_else(|| library.get_static_library())
        .expect("assertThat(libraryToUse).isNotNull()");
    let strings = t.artifacts_to_strings([&library_to_use]);
    assert!(strings.contains("bin a/libfoo.a"), "{strings:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1599 CcLibraryConfiguredTargetTest.dontAddStaticLibraryToStaticSharedLinkParamsWhenWrappingSameLibraryIdentifier
#[test]
fn dont_add_static_library_to_static_shared_link_params_when_wrapping_same_library_identifier() {
    let mut t = set_up();
    let target = t
        .scratch_configured_target(
            "a",
            "foo",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name = 'foo', srcs = ['libfoo.so'])",
            ],
        )
        .expect("NullPointerException: no configured target //a:foo");
    let libraries = libraries_to_link_excluding_cxx_runtimes(&target);
    assert_eq!(libraries.len(), 1);
    let library = &libraries[0];
    assert!(library.get_static_library().is_none());
    // ImmutableList.of(null) throws, so the resolved symlink must be there.
    let resolved = library
        .get_resolved_symlink_dynamic_library()
        .expect("NullPointerException: no resolved symlink dynamic library");
    let strings = t.artifacts_to_strings([&resolved]);
    assert!(strings.contains("src a/libfoo.so"), "{strings:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1617 CcLibraryConfiguredTargetTest.onlyAddOneWrappedLibraryWithSameLibraryIdentifierToLibraries
#[test]
fn only_add_one_wrapped_library_with_same_library_identifier_to_libraries() {
    let mut t = set_up();
    let target = t
        .scratch_configured_target(
            "a",
            "foo",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name = 'foo', srcs = ['libfoo.lo', 'libfoo.so'])",
            ],
        )
        .expect("NullPointerException: no configured target //a:foo");
    assert_eq!(libraries_to_link_excluding_cxx_runtimes(&target).len(), 1);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1629 CcLibraryConfiguredTargetTest.testCcLinkParamsHasDynamicLibrariesForRuntime
#[test]
fn test_cc_link_params_has_dynamic_libraries_for_runtime() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[
            cpp_rule_classes::COPY_DYNAMIC_LIBRARIES_TO_BINARY,
            cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER,
        ]),
    );
    let platforms = format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    );
    t.use_configuration(&[
        platforms.as_str(),
        "--features=copy_dynamic_libraries_to_binary",
    ]);
    let target = t
        .scratch_configured_target(
            "a",
            "foo",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name = 'foo', srcs = ['foo.cc'])",
            ],
        )
        .expect("NullPointerException: no configured target //a:foo");
    let libraries = CcInfo::get(&target)
        .expect("NullPointerException: no CcInfo")
        .get_cc_linking_context()
        .get_dynamic_libraries_for_runtime(/* linking_statically= */ false);
    let strings = t.artifacts_to_strings(libraries.iter());
    assert!(!strings.contains("bin a/libfoo.ifso"), "{strings:?}");
    assert!(strings.contains("bin a/libfoo.so"), "{strings:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1656 CcLibraryConfiguredTargetTest.testCcLinkParamsHasDynamicLibrariesForRuntimeWithoutCopyFeature
#[test]
fn test_cc_link_params_has_dynamic_libraries_for_runtime_without_copy_feature() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER]),
    );
    let platforms = format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    );
    t.use_configuration(&[platforms.as_str()]);
    t.invalidate_packages();
    let target = t
        .scratch_configured_target(
            "a",
            "foo",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name = 'foo', srcs = ['foo.cc'])",
            ],
        )
        .expect("NullPointerException: no configured target //a:foo");
    let libraries = CcInfo::get(&target)
        .expect("NullPointerException: no CcInfo")
        .get_cc_linking_context()
        .get_dynamic_libraries_for_runtime(/* linking_statically= */ false);
    let strings = t.artifacts_to_strings(libraries.iter());
    assert!(
        !strings.contains("bin _solib_k8/liba_Slibfoo.ifso"),
        "{strings:?}"
    );
    assert!(
        strings.contains("bin _solib_k8/liba_Slibfoo.so"),
        "{strings:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1679 CcLibraryConfiguredTargetTest.testCcLinkParamsDoNotHaveDynamicLibrariesForRuntime
#[test]
fn test_cc_link_params_do_not_have_dynamic_libraries_for_runtime() {
    let mut t = set_up();
    let platforms = format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    );
    t.use_configuration(&[platforms.as_str()]);
    let target = t
        .scratch_configured_target(
            "a",
            "foo",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name = 'foo', srcs = ['foo.cc'], linkstatic=1)",
            ],
        )
        .expect("NullPointerException: no configured target //a:foo");
    let libraries = CcInfo::get(&target)
        .expect("NullPointerException: no CcInfo")
        .get_cc_linking_context()
        .get_dynamic_libraries_for_runtime(/* linking_statically= */ false);
    let strings = t.artifacts_to_strings(libraries.iter());
    assert!(strings.is_empty(), "{strings:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1695 CcLibraryConfiguredTargetTest.forbidBuildingAndWrappingSameLibraryIdentifier
#[test]
fn forbid_building_and_wrapping_same_library_identifier() {
    let mut t = set_up();
    let platforms = format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    );
    t.use_configuration(&[platforms.as_str()]);
    t.check_error(
        "a",
        "foo",
        "Can't put library with \
         identifier 'a/libfoo' into the srcs of a cc_library with the same name (foo) which \
         also contains other code or objects to link",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'foo', srcs = ['foo.cc', 'libfoo.lo'])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1708 CcLibraryConfiguredTargetTest.testProcessedHeadersWithPicSharedLibsAndNoPicBinaries
#[test]
fn test_processed_headers_with_pic_shared_libs_and_no_pic_binaries() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::PARSE_HEADERS]),
    );
    t.use_configuration(&["--features=parse_headers", "-c", "opt"]);
    // Should not crash
    t.scratch_configured_target(
        "a",
        "a",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='a', hdrs=['a.h'])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1724 CcLibraryConfiguredTargetTest.testAlwaysLinkAndDisableWholeArchiveError
#[test]
fn test_always_link_and_disable_whole_archive_error() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder()
            .with_features(&["disable_whole_archive_for_static_lib_configuration"]),
    );
    t.use_configuration(&["--features=disable_whole_archive_for_static_lib"]);
    // Should be fine.
    assert!(
        t.scratch_configured_target(
            "a",
            "a",
            &[
                "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
                "cc_library(name='a', hdrs=['a.h'], srcs=['a.cc'])",
            ],
        )
        .is_some()
    );
    // Should error out.
    t.remove_fail_fast_handler();
    t.scratch_configured_target(
        "b",
        "b",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='b', hdrs=['b.h'], srcs=['b.cc'], alwayslink=1)",
        ],
    );
    t.assert_contains_event(
        "alwayslink should not be True for a target with the disable_whole_archive_for_static_lib \
         feature enabled",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1754 CcLibraryConfiguredTargetTest.checkWarningEmptyLibrary
#[test]
fn check_warning_empty_library() {
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &[
            "package(features = ['header_modules'])",
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_library(",
            "    name = 'foo',",
            "    srcs = ['foo.o'],",
            ")",
        ],
    );
    t.get_configured_target("//a:foo");
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1770 CcLibraryConfiguredTargetTest.testLinkerInputsHasRightLabels
#[test]
fn test_linker_inputs_has_right_labels() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_library(",
            "    name = 'baz',",
            "    srcs = ['baz.cc'],",
            ")",
            "cc_library(",
            "    name = 'bar',",
            "    srcs = ['bar.cc'],",
            "    deps = [':baz'],",
            ")",
            "cc_library(",
            "    name = 'foo',",
            "    srcs = ['foo.cc'],",
            "    deps = [':bar'],",
            ")",
        ],
    );
    let target = t
        .get_configured_target("//foo")
        .expect("NullPointerException: no configured target //foo");
    let owners: Vec<String> = CcInfo::get(&target)
        .expect("NullPointerException: no CcInfo")
        .get_cc_linking_context()
        .get_linker_inputs()
        .iter()
        .map(|x| {
            linker_input::get_owner(x)
                .expect("NullPointerException: no owner")
                .to_string()
        })
        .filter(|x| !x.starts_with("//third_party/stl"))
        .collect();
    assert_eq!(owners, ["//foo:foo", "//foo:bar", "//foo:baz"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1801 CcLibraryConfiguredTargetTest.testPrecompiledFilesFromDifferentConfigs
#[test]
fn test_precompiled_files_from_different_configs() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "load(':example_transition.bzl', 'transitioned_file')",
            "genrule(",
            "   name = 'generated',",
            "   outs = ['libbar.so'],",
            "   cmd = 'echo foo > @',",
            ")",
            "transitioned_file(",
            "   name = 'transitioned_libbar',",
            "   src = 'generated',",
            ")",
            "cc_library(",
            "   name = 'foo',",
            "   srcs = [",
            "       'generated',",
            "       'transitioned_libbar',",
            "   ],",
            ")",
        ],
    );
    t.scratch.file(
        "foo/example_transition.bzl",
        &[
            "def _impl(settings, attr):",
            "    _ignore = (settings, attr)",
            "    return [",
            "        {'//command_line_option:foo': 'foo'},",
            "    ]",
            "cpu_transition = transition(",
            "    implementation = _impl,",
            "    inputs = [],",
            "    outputs = ['//command_line_option:foo'],",
            ")",
            "def _transitioned_file_impl(ctx):",
            "    return DefaultInfo(files = depset([ctx.file.src]))",
            "",
            "transitioned_file = rule(",
            "    implementation = _transitioned_file_impl,",
            "    attrs = {",
            "        'src': attr.label(",
            "            allow_single_file = True,",
            "            cfg = cpu_transition,",
            "        ),",
            "    },",
            ")",
        ],
    );
    overwrite_function_transition_allowlist(&t);
    t.check_error_for_label("//foo", "Trying to link twice");
}

/// The `tools/allowlists/function_transition_allowlist/BUILD` text that
/// `testPrecompiledFilesFromDifferentConfigs` and `prepareCustomTransition` both write.
fn overwrite_function_transition_allowlist(t: &BuildViewTestCase) {
    t.scratch.overwrite_file(
        "tools/allowlists/function_transition_allowlist/BUILD",
        &[
            "package_group(",
            "    name = 'function_transition_allowlist',",
            "    packages = ['//...'],",
            ")",
            "filegroup(",
            "    name = 'srcs',",
            "    srcs = glob(['**']),",
            "    visibility = ['//tools/allowlists:__pkg__'],",
            ")",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1867 CcLibraryConfiguredTargetTest.testImplicitOutputsWhitelistOnWhitelist
#[test]
fn test_implicit_outputs_whitelist_on_whitelist() {
    let _t = set_up();
    // `if (analysisMock.isThisBazel()) return;`: Bazel's mock says true
    // (BazelAnalysisMock.java:883), so the rest of the Java method does not run.
}

/// `prepareCustomTransition()`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1897 CcLibraryConfiguredTargetTest.prepareCustomTransition
fn prepare_custom_transition(t: &BuildViewTestCase) {
    t.scratch.file(
        "transition/custom_transition.bzl",
        &[
            "load(\"@rules_cc//cc/common:cc_info.bzl\", \"CcInfo\")",
            "load('@rules_cc//cc/common:cc_common.bzl', 'cc_common')",
            "def _custom_transition_impl(settings, attr):",
            "    _ignore = settings, attr",
            "",
            "    return {'//command_line_option:copt': ['-DFLAG']}",
            "",
            "custom_transition = transition(",
            "    implementation = _custom_transition_impl,",
            "    inputs = [],",
            "    outputs = ['//command_line_option:copt'],",
            ")",
            "",
            "def _apply_custom_transition_impl(ctx):",
            "    cc_infos = []",
            "    for dep in ctx.attr.deps:",
            "        cc_infos.append(dep[CcInfo])",
            "    merged_cc_info = cc_common.merge_cc_infos(cc_infos = cc_infos)",
            "    return merged_cc_info",
            "",
            "apply_custom_transition = rule(",
            "    implementation = _apply_custom_transition_impl,",
            "    attrs = {",
            "        'deps': attr.label_list(cfg = custom_transition),",
            "    },",
            ")",
        ],
    );
    overwrite_function_transition_allowlist(t);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1943 CcLibraryConfiguredTargetTest.testDynamicLinkTwiceAfterTransition
#[test]
fn test_dynamic_link_twice_after_transition() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[
            cpp_rule_classes::COPY_DYNAMIC_LIBRARIES_TO_BINARY,
            cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER,
        ]),
    );

    prepare_custom_transition(&t);

    t.scratch.file(
        "transition/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "load(':custom_transition.bzl', 'apply_custom_transition')",
            "cc_binary(",
            "    name = 'main',",
            "    srcs = ['main.cc'],",
            "    linkstatic = 0,",
            "    deps = [",
            "        'dep1',",
            "        'dep2',",
            "    ],",
            ")",
            "",
            "apply_custom_transition(",
            "    name = 'dep1',",
            "    deps = [",
            "        ':dep2',",
            "    ],",
            ")",
            "",
            "cc_library(",
            "    name = 'dep2',",
            "    srcs = ['test.cc'],",
            "    hdrs = ['test.h'],",
            ")",
        ],
    );

    t.check_error_for_label("//transition:main", "built in a different configuration");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:1989 CcLibraryConfiguredTargetTest.testDynamicLinkUniqueAfterTransition
#[test]
fn test_dynamic_link_unique_after_transition() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[
            cpp_rule_classes::COPY_DYNAMIC_LIBRARIES_TO_BINARY,
            cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER,
        ]),
    );

    prepare_custom_transition(&t);

    t.scratch.file(
        "transition/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "load(':custom_transition.bzl', 'apply_custom_transition')",
            "cc_binary(",
            "    name = 'main',",
            "    srcs = ['main.cc'],",
            "    linkstatic = 0,",
            "    deps = [",
            "        'dep1',",
            "        'dep3',",
            "    ],",
            ")",
            "apply_custom_transition(",
            "    name = 'dep1',",
            "    deps = [",
            "        ':dep2',",
            "    ],",
            ")",
            "cc_library(",
            "    name = 'dep2',",
            "    srcs = ['test.cc'],",
            "    hdrs = ['test.h'],",
            ")",
            "cc_library(",
            "    name = 'dep3',",
            "    srcs = ['other_test.cc'],",
            "    hdrs = ['other_test.h'],",
            ")",
        ],
    );

    t.get_configured_target("//transition:main");
    t.assert_no_events();
}

// b/162180592
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2040 CcLibraryConfiguredTargetTest.testSameSymlinkedLibraryDoesNotGiveDuplicateError
#[test]
fn test_same_symlinked_library_does_not_give_duplicate_error() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[
            cpp_rule_classes::COPY_DYNAMIC_LIBRARIES_TO_BINARY,
            cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER,
        ]),
    );

    t.scratch.file(
        "transition/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_binary(",
            "    name = 'main',",
            "    srcs = ['main.cc'],",
            "    deps = [",
            "        'dep1',",
            "        'dep2',",
            "    ],",
            ")",
            "cc_binary(",
            "    name = 'libshared.so',",
            "    srcs = ['shared.cc'],",
            "    linkshared = 1,",
            ")",
            "cc_library(",
            "    name = 'dep1',",
            "    srcs = ['test.cc', 'libshared.so'],",
            "    hdrs = ['test.h'],",
            ")",
            "cc_library(",
            "    name = 'dep2',",
            "    srcs = ['other_test.cc', 'libshared.so'],",
            "    hdrs = ['other_test.h'],",
            ")",
        ],
    );

    t.get_configured_target("//transition:main");
    t.assert_no_events();
}

/// `pathfragmentsToStrings(pathFragments)`: each fragment's `toString`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1432 BuildViewTestCase.pathfragmentsToStrings
// PORT: a module-local copy because the harness has no port of it yet; it moves into
// build_view_test_case.rs with the next harness diff.
fn pathfragments_to_strings(path_fragments: &[PathFragment]) -> Vec<String> {
    path_fragments.iter().map(|p| p.to_string()).collect()
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2085 CcLibraryConfiguredTargetTest.testImplementationDepsCompilationContextIsNotPropagated
#[test]
fn test_implementation_deps_compilation_context_is_not_propagated() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_binary(",
            "    name = 'bin',",
            "    srcs = ['bin.cc'],",
            "    deps = ['lib'],",
            ")",
            "cc_library(",
            "    name = 'lib',",
            "    srcs = ['lib.cc'],",
            "    deps = ['public_dep'],",
            ")",
            "cc_library(",
            "    name = 'public_dep',",
            "    srcs = ['public_dep.cc'],",
            "    includes = ['public_dep'],",
            "    hdrs = ['public_dep.h'],",
            "    implementation_deps = ['implementation_dep'],",
            "    deps = ['interface_dep'],",
            ")",
            "cc_library(",
            "    name = 'interface_dep',",
            "    srcs = ['interface_dep.cc'],",
            "    includes = ['interface_dep'],",
            "    hdrs = ['interface_dep.h'],",
            ")",
            "cc_library(",
            "    name = 'implementation_dep',",
            "    srcs = ['implementation_dep.cc'],",
            "    includes = ['implementation_dep'],",
            "    hdrs = ['implementation_dep.h'],",
            ")",
        ],
    );

    let lib_action = get_cpp_compile_action(&mut t, "//foo:lib");
    let lib_compilation_context = as_cpp_compile_action(&lib_action).get_cc_compilation_context();
    let declared = t.artifacts_to_strings(
        lib_compilation_context
            .get_declared_include_srcs()
            .to_list()
            .iter(),
    );
    assert!(declared.contains("src foo/public_dep.h"), "{declared:?}");
    assert!(declared.contains("src foo/interface_dep.h"), "{declared:?}");
    assert!(
        !declared.contains("src foo/implementation_dep.h"),
        "{declared:?}"
    );

    let include_dirs = pathfragments_to_strings(&lib_compilation_context.get_include_dirs());
    assert!(
        include_dirs.iter().any(|d| d == "foo/public_dep"),
        "{include_dirs:?}"
    );
    assert!(
        include_dirs.iter().any(|d| d == "foo/interface_dep"),
        "{include_dirs:?}"
    );
    assert!(
        !include_dirs.iter().any(|d| d == "foo/implementation_dep"),
        "{include_dirs:?}"
    );
    let system_include_dirs =
        pathfragments_to_strings(&lib_compilation_context.get_system_include_dirs());
    assert!(
        !system_include_dirs
            .iter()
            .any(|d| d == "foo/implementation_dep"),
        "{system_include_dirs:?}"
    );

    let public_dep_action = get_cpp_compile_action(&mut t, "//foo:public_dep");
    let public_dep_compilation_context =
        as_cpp_compile_action(&public_dep_action).get_cc_compilation_context();
    let declared = t.artifacts_to_strings(
        public_dep_compilation_context
            .get_declared_include_srcs()
            .to_list()
            .iter(),
    );
    let include_dirs = pathfragments_to_strings(&public_dep_compilation_context.get_include_dirs());
    assert!(declared.contains("src foo/interface_dep.h"), "{declared:?}");
    assert!(
        include_dirs.iter().any(|d| d == "foo/interface_dep"),
        "{include_dirs:?}"
    );
    assert!(
        declared.contains("src foo/implementation_dep.h"),
        "{declared:?}"
    );
    assert!(
        include_dirs.iter().any(|d| d == "foo/implementation_dep"),
        "{include_dirs:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2154 CcLibraryConfiguredTargetTest.testImplementationDepsLinkingContextIsPropagated
#[test]
fn test_implementation_deps_linking_context_is_propagated() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_binary(",
            "    name = 'bin',",
            "    srcs = ['bin.cc'],",
            "    deps = ['lib'],",
            ")",
            "cc_library(",
            "    name = 'lib',",
            "    srcs = ['lib.cc'],",
            "    deps = ['public_dep'],",
            ")",
            "cc_library(",
            "    name = 'public_dep',",
            "    srcs = ['public_dep.cc'],",
            "    hdrs = ['public_dep.h'],",
            "    implementation_deps = ['implementation_dep'],",
            "    deps = ['interface_dep'],",
            ")",
            "cc_library(",
            "    name = 'interface_dep',",
            "    srcs = ['interface_dep.cc'],",
            "    hdrs = ['interface_dep.h'],",
            ")",
            "cc_library(",
            "    name = 'implementation_dep',",
            "    srcs = ['implementation_dep.cc'],",
            "    hdrs = ['implementation_dep.h'],",
            ")",
        ],
    );

    let lib = t
        .get_configured_target("//foo:lib")
        .expect("NullPointerException: no configured target //foo:lib");
    let libraries = CcInfo::get(&lib)
        .expect("NullPointerException: no CcInfo")
        .get_cc_linking_context()
        .get_static_mode_params_for_executable_libraries();
    let strings = t.artifacts_to_strings(libraries.iter());
    assert!(strings.contains("bin foo/libpublic_dep.a"), "{strings:?}");
    assert!(
        strings.contains("bin foo/libimplementation_dep.a"),
        "{strings:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2201 CcLibraryConfiguredTargetTest.testImplementationDepsDebugContextIsPropagated
#[test]
fn test_implementation_deps_debug_context_is_propagated() {
    let mut t = set_up();
    t.use_configuration(&["--fission=yes", "--features=per_object_debug_info"]);
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_binary(",
            "    name = 'bin',",
            "    srcs = ['bin.cc'],",
            "    deps = ['lib'],",
            ")",
            "cc_library(",
            "    name = 'lib',",
            "    srcs = ['lib.cc'],",
            "    deps = ['public_dep'],",
            ")",
            "cc_library(",
            "    name = 'public_dep',",
            "    srcs = ['public_dep.cc'],",
            "    hdrs = ['public_dep.h'],",
            "    implementation_deps = ['implementation_dep'],",
            "    deps = ['interface_dep'],",
            ")",
            "cc_library(",
            "    name = 'interface_dep',",
            "    srcs = ['interface_dep.cc'],",
            "    hdrs = ['interface_dep.h'],",
            ")",
            "cc_library(",
            "    name = 'implementation_dep',",
            "    srcs = ['implementation_dep.cc'],",
            "    hdrs = ['implementation_dep.h'],",
            ")",
        ],
    );

    let lib = get_target(&mut t, "//foo:lib");
    let debug_info_context = CcInfo::get(&lib)
        .expect("NullPointerException: no CcInfo")
        .get_cc_debug_info_context()
        .expect("NullPointerException: no debug info context");
    let file_names: Vec<String> = get_depset_artifacts(&debug_info_context, "files")
        .iter()
        .map(|a| a.get_filename().to_string())
        .collect();
    assert!(
        file_names.iter().any(|n| n == "public_dep.dwo"),
        "{file_names:?}"
    );
    assert!(
        file_names.iter().any(|n| n == "implementation_dep.dwo"),
        "{file_names:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2259 CcLibraryConfiguredTargetTest.testImplementationDepsRunfilesArePropagated
#[test]
fn test_implementation_deps_runfiles_are_propagated() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_binary(",
            "    name = 'bin',",
            "    srcs = ['bin.cc'],",
            "    deps = ['lib'],",
            ")",
            "cc_library(",
            "    name = 'lib',",
            "    srcs = ['lib.cc'],",
            "    deps = ['public_dep'],",
            ")",
            "cc_library(",
            "    name = 'public_dep',",
            "    srcs = ['public_dep.cc'],",
            "    hdrs = ['public_dep.h'],",
            "    implementation_deps = ['implementation_dep'],",
            "    deps = ['interface_dep'],",
            ")",
            "cc_library(",
            "    name = 'interface_dep',",
            "    data = ['data/interface.txt'],",
            ")",
            "cc_library(",
            "    name = 'implementation_dep',",
            "    data = ['data/implementation.txt'],",
            ")",
        ],
    );

    let lib = get_target(&mut t, "//foo:bin");
    let runfiles = get_default_runfiles(&lib).get_all_artifacts().to_list();
    let strings = t.artifacts_to_strings(runfiles.iter());
    assert!(
        strings.contains("src foo/data/interface.txt"),
        "{strings:?}"
    );
    assert!(
        strings.contains("src foo/data/implementation.txt"),
        "{strings:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2300 CcLibraryConfiguredTargetTest.testImplementationDepsConfigurationHostSucceeds
#[test]
fn test_implementation_deps_configuration_host_succeeds() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_library(",
            "    name = 'public_dep',",
            "    srcs = ['public_dep.cc'],",
            "    hdrs = ['public_dep.h'],",
            "    implementation_deps = ['implementation_dep'],",
            ")",
            "cc_library(",
            "    name = 'implementation_dep',",
            "    srcs = ['implementation_dep.cc'],",
            "    hdrs = ['implementation_dep.h'],",
            ")",
        ],
    );

    assert!(t.get_exec_configured_target("//foo:public_dep").is_some());
    t.assert_does_not_contain_event("requires --experimental_cc_implementation_deps");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2324 CcLibraryConfiguredTargetTest.testImplementationDepsSucceedsWithoutFlag
#[test]
fn test_implementation_deps_succeeds_without_flag() {
    // `if (!analysisMock.isThisBazel()) return;`: Bazel's mock says true
    // (BazelAnalysisMock.java:883), so the method runs.
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_library(",
            "    name = 'lib',",
            "    srcs = ['lib.cc'],",
            "    implementation_deps = ['implementation_dep'],",
            ")",
            "cc_library(",
            "    name = 'implementation_dep',",
            "    srcs = ['implementation_dep.cc'],",
            "    hdrs = ['implementation_dep.h'],",
            ")",
        ],
    );
    assert!(t.get_configured_target("//foo:lib").is_some());
    t.assert_does_not_contain_event("requires --experimental_cc_implementation_deps");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2349 CcLibraryConfiguredTargetTest.testImplementationDepsNotInAllowlistThrowsError
#[test]
fn test_implementation_deps_not_in_allowlist_throws_error() {
    let _t = set_up();
    // `if (analysisMock.isThisBazel()) return;` (in OSS usage is controlled only by a flag and
    // not an allowlist): Bazel's mock says true (BazelAnalysisMock.java:883), so the rest of the
    // Java method does not run.
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2383 CcLibraryConfiguredTargetTest.testCcLibraryProducesEmptyArchive
#[test]
fn test_cc_library_produces_empty_archive() {
    let _t = set_up();
    // `if (analysisMock.isThisBazel()) return;`: Bazel's mock says true
    // (BazelAnalysisMock.java:883), so the rest of the Java method does not run.
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2400 CcLibraryConfiguredTargetTest.testRpathIsNotAddedWhenThereAreNoSoDeps
#[test]
fn test_rpath_is_not_added_when_there_are_no_so_deps() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER]),
    );

    prepare_custom_transition(&t);

    t.scratch.file(
        "BUILD",
        &[
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(",
            "    name = 'malloc',",
            "    srcs = ['malloc.cc'],",
            "    linkstatic = 1,",
            ")",
            "cc_library(name = 'empty_lib')",
            "cc_binary(",
            "    name = 'main',",
            "    srcs = ['main.cc'],",
            "    malloc = ':malloc',",
            "    link_extra_lib = ':empty_lib',",
            "    linkstatic = 0,",
            ")",
        ],
    );

    let main = get_target(&mut t, "//:main");
    let main_bin = t.get_bin_artifact("main", &main);
    let arguments = spawn_action_arguments(&mut t, &main_bin).join(" ");
    assert!(!arguments.contains("-Xlinker -rpath"), "{arguments}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2434 CcLibraryConfiguredTargetTest.testRpathAndLinkPathsWithoutTransitions
#[test]
fn test_rpath_and_link_paths_without_transitions() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER]),
    );

    prepare_custom_transition(&t);
    let platforms = format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    );
    let override_name = format!(
        "--experimental_override_name_platform_in_output_dir={}=k8",
        crate::testing::analysis_mock::PLATFORM_LABEL
    );
    t.use_configuration(&[
        platforms.as_str(),
        "--compilation_mode=fastbuild",
        "--experimental_platform_in_output_dir",
        override_name.as_str(),
    ]);

    t.scratch.file(
        "no-transition/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_binary(",
            "    name = 'main',",
            "    srcs = ['main.cc'],",
            "    linkstatic = 0,",
            "    deps = ['dep1'],",
            ")",
            "",
            "cc_library(",
            "    name = 'dep1',",
            "    srcs = ['test.cc'],",
            "    hdrs = ['test.h'],",
            ")",
        ],
    );

    let main = get_target(&mut t, "//no-transition:main");
    let main_bin = t.get_bin_artifact("main", &main);
    let link_argv = spawn_action_arguments(&mut t, &main_bin);
    assert_contains_at_least_in_order(
        &link_argv,
        &["-Xlinker", "-rpath", "-Xlinker", "$ORIGIN/../_solib_k8/"],
    );
    // ruleClassProvider.getRunfilesPrefix()
    let runfiles_prefix = t
        .skyframe_executor()
        .get_rule_class_provider()
        .get_runfiles_prefix()
        .expect("a runfiles prefix")
        .to_string();
    let runfiles_rpath = format!("$ORIGIN/main.runfiles/{runfiles_prefix}/_solib_k8/");
    assert_contains_at_least_in_order(
        &link_argv,
        &["-Xlinker", "-rpath", "-Xlinker", runfiles_rpath.as_str()],
    );
    let joined = link_argv.join(" ");
    let product_name = crate::testing::analysis_mock::PRODUCT_NAME;
    let solib_dir = format!("-L{product_name}-out/k8-fastbuild/bin/_solib_k8");
    assert!(link_argv.iter().any(|a| *a == solib_dir), "{link_argv:?}");
    assert!(
        link_argv.iter().any(|a| a == "-lno-transition_Slibdep1"),
        "{link_argv:?}"
    );
    assert!(
        !joined.contains("-Xlinker -rpath -Xlinker $ORIGIN/../_solib_k8/../../../k8-fastbuild-ST-"),
        "{joined}"
    );
    assert!(
        !joined.contains(&format!("-L{product_name}-out/k8-fastbuild-ST-")),
        "{joined}"
    );
    assert!(!joined.contains("-lST-"), "{joined}");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2494 CcLibraryConfiguredTargetTest.testRpathRootIsAddedEvenWithTransitionedDepsOnly
#[test]
fn test_rpath_root_is_added_even_with_transitioned_deps_only() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER]),
    );

    prepare_custom_transition(&t);
    let platforms = format!(
        "--platforms={}",
        crate::testing::analysis_mock::PLATFORM_LABEL
    );
    let override_name = format!(
        "--experimental_override_name_platform_in_output_dir={}=k8",
        crate::testing::analysis_mock::PLATFORM_LABEL
    );
    t.use_configuration(&[
        platforms.as_str(),
        "--compilation_mode=fastbuild",
        "--experimental_platform_in_output_dir",
        override_name.as_str(),
    ]);

    t.scratch.file(
        "transition/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "load(':custom_transition.bzl', 'apply_custom_transition')",
            "cc_library(",
            "    name = 'malloc',",
            "    srcs = ['malloc.cc'],",
            "    linkstatic = 1,",
            ")",
            "cc_library(name = 'empty_lib')",
            "cc_binary(",
            "    name = 'main',",
            "    srcs = ['main.cc'],",
            "    linkstatic = 0,",
            "    malloc = ':malloc',",
            "    link_extra_lib = ':empty_lib',",
            "    deps = ['dep1'],",
            ")",
            "",
            "apply_custom_transition(",
            "    name = 'dep1',",
            "    deps = [",
            "        ':dep2',':dep3',",
            "    ],",
            ")",
            "",
            "cc_library(",
            "    name = 'dep2',",
            "    srcs = ['test.cc'],",
            "    hdrs = ['test.h'],",
            ")",
            "cc_library(",
            "    name = 'dep3',",
            "    srcs = ['test3.cc'],",
            "    hdrs = ['test3.h'],",
            ")",
        ],
    );

    let main = get_target(&mut t, "//transition:main");
    let main_bin = t.get_bin_artifact("main", &main);
    let link_argv = spawn_action_arguments(&mut t, &main_bin);
    assert_contains_at_least_in_order(
        &link_argv,
        &["-Xlinker", "-rpath", "-Xlinker", "$ORIGIN/../_solib_k8/"],
    );
    // ruleClassProvider.getRunfilesPrefix()
    let runfiles_prefix = t
        .skyframe_executor()
        .get_rule_class_provider()
        .get_runfiles_prefix()
        .expect("a runfiles prefix")
        .to_string();
    let runfiles_rpath = format!("$ORIGIN/main.runfiles/{runfiles_prefix}/_solib_k8/");
    assert_contains_at_least_in_order(
        &link_argv,
        &["-Xlinker", "-rpath", "-Xlinker", runfiles_rpath.as_str()],
    );
    let joined = link_argv.join(" ");
    let product_name = crate::testing::analysis_mock::PRODUCT_NAME;
    assert!(
        joined.contains("-Xlinker -rpath -Xlinker $ORIGIN/../../../k8-fastbuild-ST-"),
        "{joined}"
    );
    assert!(
        joined.contains(&format!("-L{product_name}-out/k8-fastbuild-ST-")),
        "{joined}"
    );
    assert!(
        contains_match_lst_hex_transition_slibdep2(&joined),
        "{joined}"
    );
    assert!(
        !joined.contains(&format!("-L{product_name}-out/k8-fastbuild/bin/_solib_k8")),
        "{joined}"
    );
    assert!(!joined.contains("-ltransition_Slibdep2"), "{joined}");
}

/// `assertThat(s).containsMatch("-lST-[0-9a-f]+_transition_Slibdep2")`: some occurrence of
/// `-lST-` is followed by one or more of `[0-9a-f]` and then `_transition_Slibdep2`.
///
/// PORT: written out by hand; blaze_sky_top has no regex dependency.
fn contains_match_lst_hex_transition_slibdep2(s: &str) -> bool {
    s.match_indices("-lST-").any(|(i, m)| {
        let rest = &s[i + m.len()..];
        let hex = rest
            .bytes()
            .take_while(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
            .count();
        // `[0-9a-f]+` backtracks, but `_` is not in the class, so the longest run is the only
        // candidate.
        hex > 0 && rest[hex..].starts_with("_transition_Slibdep2")
    })
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2580 CcLibraryConfiguredTargetTest.testWindowsCcLibrariesNoDepsDynamicLibrariesDoNotLinkstamp
#[test]
fn test_windows_cc_libraries_no_deps_dynamic_libraries_do_not_linkstamp() {
    let mut t = set_up();
    t.scratch.overwrite_file(
        "hello/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_library(",
            "  name = 'hello',",
            "  srcs = ['hello.cc'],",
            "  deps = ['linkstamp']",
            ")",
            "cc_library(",
            "  name = 'linkstamp',",
            "  linkstamp = 'linkstamp.cc',",
            ")",
        ],
    );
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[
            cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER,
            cpp_rule_classes::TARGETS_WINDOWS,
            cpp_rule_classes::COPY_DYNAMIC_LIBRARIES_TO_BINARY,
        ]),
    );
    let hello = get_target(&mut t, "//hello:hello");
    let linker_inputs = CcInfo::get(&hello)
        .expect("NullPointerException: no CcInfo")
        .get_cc_linking_context()
        .get_linker_inputs();
    let shared_object = linker_input::get_libraries(&linker_inputs[0])[0]
        .get_dynamic_library()
        .expect("NullPointerException: no dynamic library");
    let action = t
        .get_generating_action(&shared_object)
        .expect("NullPointerException: no generating action");
    assert!(
        action.as_any().downcast_ref::<SpawnAction>().is_some(),
        "ClassCastException: SpawnAction"
    );
    let inputs = action.get_inputs().to_list();
    let strings = t.artifacts_to_strings(inputs.iter());
    assert!(
        !strings.contains("bin hello/_objs/bin/hello/linkstamp.o"),
        "{strings:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2616 CcLibraryConfiguredTargetTest.testReallyLongSolibLink
#[test]
fn test_really_long_solib_link() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config_with(
        &t.mock_tools_config,
        CcToolchainConfig::builder().with_features(&[cpp_rule_classes::SUPPORTS_DYNAMIC_LINKER]),
    );

    let longpath = "this/is/a/really/really/really/really/really/really/really/really/really/really/\
                    really/really/really/really/really/really/really/really/really/really/really/\
                    really/really/long/path/that/generates/really/long/solib/link/file";
    t.scratch.file(
        &format!("{longpath}/BUILD"),
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(",
            "    name = 'lib',",
            "    srcs = ['lib.cc'],",
            "    linkstatic = 0,",
            ")",
        ],
    );

    let lib = get_target(&mut t, &format!("//{longpath}:lib"));
    let libraries = CcInfo::get(&lib)
        .expect("NullPointerException: no CcInfo")
        .get_cc_linking_context()
        .get_dynamic_libraries_for_runtime(/* linking_statically= */ false);
    let library_base_names = base_artifact_names(libraries.iter());
    for base_name in &library_base_names {
        // Java's String.length() counts UTF-16 units; the names here are ASCII.
        assert!(
            base_name.encode_utf16().count() < MAX_FILENAME_LENGTH + 1,
            "{base_name}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2648 CcLibraryConfiguredTargetTest.testLinkerInputAlwaysAddedEvenIfEmpty
#[test]
fn test_linker_input_always_added_even_if_empty() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config(&t.mock_tools_config);
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_library(",
            "    name = 'lib',",
            ")",
        ],
    );
    let lib = get_target(&mut t, "//foo:lib");
    let owners: Vec<String> = CcInfo::get(&lib)
        .expect("NullPointerException: no CcInfo")
        .get_cc_linking_context()
        .get_linker_inputs()
        .iter()
        .map(|x| {
            linker_input::get_owner(x)
                .expect("NullPointerException: no owner")
                .to_string()
        })
        .filter(|x| !x.starts_with("//third_party/stl"))
        .collect();
    assert_eq!(owners, ["//foo:lib"]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2671 CcLibraryConfiguredTargetTest.testDataDepRunfilesArePropagated
#[test]
fn test_data_dep_runfiles_are_propagated() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config(&t.mock_tools_config);
    t.scratch.file(
        "foo/data_dep.bzl",
        &[
            "def _my_data_dep_impl(ctx):",
            "    return [",
            "       DefaultInfo(",
            "        runfiles = ctx.runfiles(",
            "             root_symlinks = { ctx.attr.dst: ctx.files.src[0] },",
            "       ),",
            "     )",
            "   ]",
            "my_data_dep = rule(",
            "   implementation = _my_data_dep_impl,",
            "   attrs = {",
            "     'src': attr.label(mandatory = True, allow_single_file = True),",
            "     'dst': attr.string(mandatory = True),",
            "   },",
            " )",
        ],
    );
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "load(':data_dep.bzl', 'my_data_dep')",
            "my_data_dep(",
            "    name = 'data_dep',",
            "    src = ':file.txt',",
            "    dst = 'data/file.txt',",
            ")",
            "cc_library(",
            "    name = 'lib',",
            "    data = [':data_dep'],",
            ")",
        ],
    );

    let lib = get_target(&mut t, "//foo:lib");
    let runfiles = get_default_runfiles(&lib).get_all_artifacts().to_list();
    let strings: Vec<String> = t
        .artifacts_to_strings(runfiles.iter())
        .into_iter()
        .collect();
    assert_contains_exactly(&strings, &["src foo/file.txt"]);
}

/// The body of the two `testAdditionalCompilerInputsArePassedToCompile...` cases: the compile
/// action of `foo/hello.cc` has `foo/compiler_input.txt` among its inputs and `expected_argument`
/// among its arguments.
fn check_additional_compiler_inputs(t: &mut BuildViewTestCase, expected_argument: &str) {
    t.scratch.file("foo/compiler_input.txt", &["hello world!"]);

    let lib = get_target(t, "//foo:foo");
    let artifact = t.get_bin_artifact("_objs/foo/hello.o", &lib);
    let action = cpp_compile_action_of(t, &artifact);
    let compiler_input = t.get_source_artifact("foo/compiler_input.txt");
    assert!(
        action.get_inputs().to_list().contains(&compiler_input),
        "{:?}",
        action.get_inputs().to_list()
    );
    let arguments = CommandAction::get_arguments(as_cpp_compile_action(&action))
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"));
    assert!(
        arguments.iter().any(|a| a == expected_argument),
        "{arguments:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2716 CcLibraryConfiguredTargetTest.testAdditionalCompilerInputsArePassedToCompile
#[test]
fn test_additional_compiler_inputs_are_passed_to_compile() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config(&t.mock_tools_config);
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_library(",
            "    name = 'foo',",
            "    srcs = ['hello.cc'],",
            "    copts = ['$(location compiler_input.txt)'],",
            "    additional_compiler_inputs = ['compiler_input.txt'],",
            ")",
        ],
    );
    check_additional_compiler_inputs(&mut t, "foo/compiler_input.txt");
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:2739 CcLibraryConfiguredTargetTest.testAdditionalCompilerInputsArePassedToCompileFromLocalDefines
#[test]
fn test_additional_compiler_inputs_are_passed_to_compile_from_local_defines() {
    let mut t = set_up();
    BazelMockCcSupport.setup_cc_toolchain_config(&t.mock_tools_config);
    t.scratch.file(
        "foo/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_library(",
            "    name = 'foo',",
            "    srcs = ['hello.cc'],",
            "    local_defines = ['FOO=$(location compiler_input.txt)'],",
            "    additional_compiler_inputs = ['compiler_input.txt'],",
            ")",
        ],
    );
    check_additional_compiler_inputs(&mut t, "-DFOO=foo/compiler_input.txt");
}
