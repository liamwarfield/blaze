//! Port of `src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java`
//! (the four include-path cases; the rest of the class is not ported yet).
//!
//! PORT: the Java class overrides `createRuleClassProvider` with
//! `TestRuleClassProvider.addStandardRules` plus `DummyTestFragment` and `MakeVariableTesterRule`;
//! none of the four cases here uses the fragment or the rule, so they run on the harness's default
//! provider.

use std::collections::{HashSet, VecDeque};

use blaze_actions::actions::artifact::Artifact;
use blaze_rules::cpp::cpp_compile_action::CppCompileAction;

use crate::testing::BuildViewTestCase;
use crate::testing::build_view_test_case::get_files_to_build;

/// The `@Before` method `createFiles`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/CcLibraryConfiguredTargetTest.java:75 CcLibraryConfiguredTargetTest.createFiles
fn set_up() -> BuildViewTestCase {
    let t = BuildViewTestCase::new();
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
