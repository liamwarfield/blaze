//! Port of `SkyfocusIntegrationTest` onto the multi-command fixture.
//!
//! Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java
//!
//! `getSkyframeExecutor().getSkyfocusState()` is the server's state
//! (`SkyframeIncrementalState::skyfocus`); a Java `buildTarget` that throws is a command whose
//! result is a failure with that message. Java's `events` are cleared by every command
//! (`BlazeRuntimeWrapper.beforeCommand`); here [`build_target`] clears them.

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_cmdline::Label;
use blaze_sky_top::skyfocus::{ActiveDirectoriesType, SkyfocusState};
use std::collections::BTreeSet;
use std::sync::Arc;

/// `setupOptions()` with `addOptions("--experimental_enable_skyfocus")`.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:34 SkyfocusIntegrationTest.setupOptions
fn setup_options(t: &mut BuildIntegrationTestCase) {
    t.setup_options();
    t.add_options(&["--experimental_enable_skyfocus"]);
}

fn set_up() -> BuildIntegrationTestCase {
    let mut t = BuildIntegrationTestCase::new();
    t.add_options(&["--experimental_enable_skyfocus"]);
    t
}

/// `getSkyframeExecutor().getSkyfocusState()`.
fn state(t: &BuildIntegrationTestCase) -> SkyfocusState {
    t.get_blaze_workspace()
        .get_incremental_state()
        .skyfocus()
        .state
        .clone()
}

fn active_directories_strings(t: &BuildIntegrationTestCase) -> BTreeSet<String> {
    state(t)
        .active_directories_strings()
        .into_iter()
        .filter(|s| s != "MODULE.bazel.lock")
        .collect()
}

/// `getSkyfocusState().activeDirectories().size()`, without the lockfiles.
///
/// PORT: user-defined active directories always add `MODULE.bazel.lock` of the workspace and
/// of the output base when their FILE_STATE nodes are in the graph
/// (`SkyfocusExecutor.prepareActiveDirectories`). Java's fixture has mock tools without module
/// extensions, so nothing reads the lockfiles and the nodes are not there; this fixture uses the
/// install base's `@bazel_tools`, whose module extensions read both
/// (`SingleExtensionEvalFunction`), as the oracle does (its focused builds count them among the
/// leafs). The assertions leave them out.
fn active_directories_count(t: &BuildIntegrationTestCase) -> usize {
    state(t)
        .active_directories
        .iter()
        .filter(|k| k.argument().get_root_relative_path().get_path_string() != "MODULE.bazel.lock")
        .count()
}

fn strings(s: &[&str]) -> BTreeSet<String> {
    s.iter().map(|s| s.to_string()).collect()
}

fn labels(s: &[&str]) -> BTreeSet<String> {
    s.iter()
        .map(|l| Label::parse_canonical_unchecked(l).to_string())
        .collect()
}

fn focused_target_labels(t: &BuildIntegrationTestCase) -> BTreeSet<String> {
    state(t)
        .focused_target_labels
        .iter()
        .map(|l| l.to_string())
        .collect()
}

/// `buildTarget(targets)` that must succeed (`events` cleared first, as each Java command does).
fn build_target(t: &mut BuildIntegrationTestCase, targets: &[&str]) {
    t.clear_events();
    let result = t.build_target(targets).clone();
    assert!(
        result.get_exit_code() == blaze_util::exit_code::ExitCode::SUCCESS,
        "build of {targets:?} failed: {:?}",
        result.get_failure_detail()
    );
}

/// `assertThrows(..., () -> buildTarget(targets))`: the failure's message.
fn build_target_fails(t: &mut BuildIntegrationTestCase, targets: &[&str]) -> String {
    t.clear_events();
    let result = t.build_target(targets).clone();
    assert!(
        result.get_exit_code() != blaze_util::exit_code::ExitCode::SUCCESS,
        "build of {targets:?} succeeded"
    );
    result
        .get_failure_detail()
        .map(|d| d.message.clone())
        .unwrap_or_default()
}

/// `assertContents(expectedContents, target)`.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1046 BuildIntegrationTestCase.assertContents
fn assert_contents(t: &BuildIntegrationTestCase, expected_contents: &str, target: &str) {
    let artifacts = t.get_artifacts(target);
    assert_eq!(artifacts.len(), 1, "{target}");
    let path = artifacts[0].get_path();
    let bytes = std::fs::read(path.get_path_string()).expect("read the output");
    let actual: String = bytes.iter().map(|b| *b as char).collect();
    assert_eq!(actual.trim(), expected_contents);
}

fn has_event(t: &BuildIntegrationTestCase, text: &str) -> bool {
    t.events().iter().any(|e| e.get_message().contains(text))
}

const ONE_SRC: &str = r#"genrule(
    name = "target",
    srcs = ["x.txt"],
    outs = ["out"],
    cmd = "cat $< > $@",
)"#;

const ONE_SRC_SRCS: &str = r#"genrule(
    name = "target",
    srcs = ["x.txt"],
    outs = ["out"],
    cmd = "cat $(SRCS) > $@",
)"#;

const X_AND_Y: &str = r#"genrule(
    name = "target",
    srcs = ["x.txt", "y.txt"],
    outs = ["out"],
    cmd = "cat $(SRCS) > $@",
)"#;

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:41 SkyfocusIntegrationTest.cquery_doesNotTriggerSkyfocus
#[test]
fn cquery_does_not_trigger_skyfocus() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write("hello/BUILD", &[ONE_SRC]);
    // runtimeWrapper.newCommand(CqueryCommand.class); buildTarget("//hello/...")
    let result = t.run_command("cquery", &["//hello/..."]).clone();
    assert_eq!(
        result.get_exit_code(),
        blaze_util::exit_code::ExitCode::SUCCESS
    );
    assert!(active_directories_strings(&t).is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:60 SkyfocusIntegrationTest.activeDirectories_canBeUsedWithBuildCommandAndNoTargets
#[test]
fn active_directories_can_be_used_with_build_command_and_no_targets() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write("hello/BUILD", &[ONE_SRC]);
    build_target(&mut t, &[]);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:77 SkyfocusIntegrationTest.activeDirectories_canBeUsedWithBuildCommandWithTargets
#[test]
fn active_directories_can_be_used_with_build_command_with_targets() {
    let mut t = set_up();
    t.add_options(&["--experimental_active_directories=hello/x.txt"]);
    t.write("hello/x.txt", &["x"]);
    t.write("hello/BUILD", &[ONE_SRC]);
    build_target(&mut t, &["//hello/..."]);
    assert_eq!(focused_target_labels(&t), labels(&["//hello:target"]));
    assert_eq!(active_directories_strings(&t), strings(&["hello/x.txt"]));
    assert_eq!(
        state(&t).active_directories_type,
        ActiveDirectoriesType::UserDefined
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:101 SkyfocusIntegrationTest.activeDirectories_canBeAutomaticallyDerivedUsingTopLevelTargetPackage
#[test]
fn active_directories_can_be_automatically_derived_using_top_level_target_package() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write("hello/world/y.txt", &["y"]);
    t.write(
        "hello/BUILD",
        &[r#"genrule(
    name = "target",
    srcs = ["x.txt", "world/y.txt"],
    outs = ["out"],
    cmd = "cat $(location x.txt) $(location world/y.txt) > $@",
)"#],
    );
    build_target(&mut t, &["//hello/..."]);
    t.assert_contains_event("automatically deriving active directories");
    assert_eq!(
        active_directories_strings(&t),
        strings(&[
            "hello",
            "hello/BUILD",
            "hello/x.txt",
            "hello/world",
            "hello/world/y.txt"
        ])
    );
    assert!(!state(&t).verification_set.is_empty());
    assert_eq!(
        state(&t).active_directories_type,
        ActiveDirectoriesType::Derived
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:126 SkyfocusIntegrationTest.activeDirectories_canBeAutomaticallyDerivedUsingProjectFile
#[test]
fn active_directories_can_be_automatically_derived_using_project_file() {
    let mut t = set_up();
    t.write_project_scl_definition(
        "test/project_proto.scl",
        /* also_write_build_file= */ true,
    );
    t.add_options(&["--experimental_enable_scl_dialect"]);

    t.write("hello/x.txt", &["x"]);
    t.write("hello/world/y.txt", &["y"]);
    t.write(
        "hello/BUILD",
        &[r#"genrule(
    name = "target",
    srcs = ["x.txt", "world/y.txt", "//somewhere/else:files"],
    outs = ["out"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );

    // Files under //somewhere/else will be included because of this PROJECT.scl file.
    t.write(
        "hello/PROJECT.scl",
        &[r#"load("//test:project_proto.scl", "project_pb2")
project = project_pb2.Project.create(
  project_directories = [ "hello", "somewhere/else", "not/used" ],
)"#],
    );

    t.write("somewhere/else/file.txt", &["some content"]);
    t.write(
        "somewhere/else/BUILD",
        &[r#"filegroup(name = "files", srcs = ["file.txt"])"#],
    );

    // Even though the PROJECT.scl file specified //not/used, this is not a dependency of
    // the focused target, hence it's not part of the active directories.
    t.write("not/used/BUILD", &[]);

    build_target(&mut t, &["//hello:target"]);
    t.assert_contains_event("automatically deriving active directories");
    assert_eq!(
        active_directories_strings(&t),
        strings(&[
            "hello",
            "hello/PROJECT.scl",
            "hello/BUILD",
            "hello/x.txt",
            "hello/world",
            "hello/world/y.txt",
            "somewhere/else",
            "somewhere/else/BUILD",
            "somewhere/else/file.txt",
        ])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:180 SkyfocusIntegrationTest.activeDirectories_ignoresTopLevelPackageDirectoriesWhenUsingProjectFile
#[test]
fn active_directories_ignores_top_level_package_directories_when_using_project_file() {
    let mut t = set_up();
    t.write_project_scl_definition(
        "test/project_proto.scl",
        /* also_write_build_file= */ true,
    );
    t.add_options(&["--experimental_enable_scl_dialect"]);

    t.write("hello/x.txt", &["x"]);
    t.write(
        "hello/BUILD",
        &[r#"genrule(
    name = "target",
    srcs = ["x.txt", "//somewhere/else:files"],
    outs = ["out"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );
    t.write(
        "hello/PROJECT.scl",
        &[r#"load("//test:project_proto.scl", "project_pb2")
project = project_pb2.Project.create(
  project_directories = ["somewhere/else"],
)"#],
    );
    t.write("somewhere/else/file.txt", &["some content"]);
    t.write(
        "somewhere/else/BUILD",
        &[r#"filegroup(name = "files", srcs = ["file.txt"])"#],
    );

    build_target(&mut t, &["//hello:target"]);
    t.assert_contains_event("automatically deriving active directories");
    assert_eq!(
        active_directories_strings(&t),
        strings(&[
            "somewhere/else",
            "somewhere/else/BUILD",
            "somewhere/else/file.txt",
        ])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:218 SkyfocusIntegrationTest.activeDirectories_projectFileCanHandleExcludedDirectories
#[test]
fn active_directories_project_file_can_handle_excluded_directories() {
    let mut t = set_up();
    t.write_project_scl_definition(
        "test/project_proto.scl",
        /* also_write_build_file= */ true,
    );
    t.add_options(&["--experimental_enable_scl_dialect"]);

    t.write("hello/x.txt", &["x"]);
    t.write("hello/world/y.txt", &["y"]);
    t.write("hello/world/again/z.txt", &["z"]);
    t.write(
        "hello/BUILD",
        &[r#"genrule(
    name = "target",
    srcs = ["x.txt", "world/y.txt", "world/again/z.txt", "//somewhere/else:files"],
    outs = ["out"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );

    t.write(
        "hello/PROJECT.scl",
        &[r#"load("//test:project_proto.scl", "project_pb2")
project = project_pb2.Project.create(
  project_directories = [
      "hello", # included
      "-hello/world", # excluded
      "hello/world/again", # included
      "-somewhere/else", # excluded
  ],
)"#],
    );

    t.write("somewhere/else/file.txt", &["some content"]);
    t.write(
        "somewhere/else/BUILD",
        &[r#"filegroup(name = "files", srcs = ["file.txt"])"#],
    );

    build_target(&mut t, &["//hello:target"]);
    t.assert_contains_event("automatically deriving active directories");
    assert_eq!(
        active_directories_strings(&t),
        strings(&[
            "hello",
            "hello/PROJECT.scl",
            "hello/BUILD",
            "hello/x.txt",
            "hello/world/again",
            "hello/world/again/z.txt",
        ])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:270 SkyfocusIntegrationTest.activeDirectories_skyfocusDoesNotRunIfDerivedActiveDirectoriesIsUnchanged
#[test]
fn active_directories_skyfocus_does_not_run_if_derived_active_directories_is_unchanged() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write("hello/BUILD", &[ONE_SRC_SRCS]);
    build_target(&mut t, &["//hello:target"]);
    t.assert_contains_event("automatically deriving active directories");
    assert_eq!(
        active_directories_strings(&t),
        strings(&["hello", "hello/BUILD", "hello/x.txt"])
    );
    t.assert_contains_event("Focusing on");
    build_target(&mut t, &["//hello:target"]);
    assert_eq!(
        active_directories_strings(&t),
        strings(&["hello", "hello/BUILD", "hello/x.txt"])
    );
    t.assert_does_not_contain_event("Focusing on");
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:299 SkyfocusIntegrationTest.activeDirectories_derivedActiveDirectoriesCanBeOverwrittenByUserDefinedactiveDirectories
#[test]
fn active_directories_derived_active_directories_can_be_overwritten_by_user_defined_active_directories()
 {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write("hello/BUILD", &[ONE_SRC]);
    build_target(&mut t, &["//hello/..."]);
    assert_eq!(focused_target_labels(&t), labels(&["//hello:target"]));
    assert_eq!(
        active_directories_strings(&t),
        strings(&["hello", "hello/BUILD", "hello/x.txt"])
    );
    assert_eq!(
        state(&t).active_directories_type,
        ActiveDirectoriesType::Derived
    );
    t.add_options(&["--experimental_active_directories=hello/x.txt"]);
    build_target(&mut t, &["//hello/..."]);
    assert_eq!(active_directories_strings(&t), strings(&["hello/x.txt"]));
    assert_eq!(
        state(&t).active_directories_type,
        ActiveDirectoriesType::UserDefined
    );
    t.reset_options();
    setup_options(&mut t);
    build_target(&mut t, &["//hello/..."]);
    assert_eq!(active_directories_strings(&t), strings(&["hello/x.txt"]));
    assert_eq!(
        state(&t).active_directories_type,
        ActiveDirectoriesType::UserDefined
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:339 SkyfocusIntegrationTest.activeDirectories_isRetainedAcrossInvocations
#[test]
fn active_directories_is_retained_across_invocations() {
    let mut t = set_up();
    t.add_options(&["--experimental_active_directories=hello/x.txt"]);
    t.write("hello/x.txt", &["x"]);
    t.write("hello/BUILD", &[ONE_SRC]);
    build_target(&mut t, &["//hello/..."]);
    assert_eq!(focused_target_labels(&t), labels(&["//hello:target"]));
    assert_eq!(active_directories_strings(&t), strings(&["hello/x.txt"]));
    t.reset_options();
    setup_options(&mut t);
    build_target(&mut t, &["//hello/..."]);
    assert_eq!(focused_target_labels(&t), labels(&["//hello:target"]));
    assert_eq!(active_directories_strings(&t), strings(&["hello/x.txt"]));
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:370 SkyfocusIntegrationTest.activeDirectories_derivedActiveDirectoriesChangesWhenTargetHasNewDependency
#[test]
fn active_directories_derived_active_directories_changes_when_target_has_new_dependency() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write("hello/BUILD", &[ONE_SRC]);
    build_target(&mut t, &["//hello:target"]);
    t.assert_contains_event("automatically deriving active directories");
    assert_eq!(
        active_directories_strings(&t),
        strings(&["hello", "hello/BUILD", "hello/x.txt"])
    );
    assert_contents(&t, "x", "//hello:target");
    t.write("hello/BUILD", &[X_AND_Y]);
    t.write("hello/y.txt", &["y"]);
    build_target(&mut t, &["//hello:target"]);
    assert_eq!(
        active_directories_strings(&t),
        strings(&["hello", "hello/BUILD", "hello/x.txt", "hello/y.txt"])
    );
    assert_contents(&t, "x\ny", "//hello:target");
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:412 SkyfocusIntegrationTest.activeDirectories_derivedActiveDirectoriesChangesWhenTargetHasNewGlobDependency
#[test]
fn active_directories_derived_active_directories_changes_when_target_has_new_glob_dependency() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write(
        "hello/BUILD",
        &[r#"genrule(
    name = "target",
    srcs = glob(["*.txt"]),
    outs = ["out"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );
    build_target(&mut t, &["//hello:target"]);
    assert_eq!(
        active_directories_strings(&t),
        strings(&["hello", "hello/BUILD", "hello/x.txt"])
    );
    assert_contents(&t, "x", "//hello:target");
    t.write("hello/y.txt", &["y"]);
    build_target(&mut t, &["//hello:target"]);
    assert_eq!(
        active_directories_strings(&t),
        strings(&["hello", "hello/BUILD", "hello/x.txt", "hello/y.txt"])
    );
    assert_contents(&t, "x\ny", "//hello:target");
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:441 SkyfocusIntegrationTest.activeDirectories_derivedActiveDirectoriesChangesWhenPackageHasANewTarget
#[test]
fn active_directories_derived_active_directories_changes_when_package_has_a_new_target() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write("hello/BUILD", &[ONE_SRC]);
    build_target(&mut t, &["//hello:all"]);
    assert_eq!(
        active_directories_strings(&t),
        strings(&["hello", "hello/BUILD", "hello/x.txt"])
    );
    assert_eq!(focused_target_labels(&t), labels(&["//hello:target"]));
    t.write(
        "hello/BUILD",
        &[
            ONE_SRC,
            r#"genrule(
    name = "target2",
    srcs = ["y.txt"],
    outs = ["out2"],
    cmd = "cat $< > $@",
)"#,
        ],
    );
    t.write("hello/y.txt", &["y"]);
    build_target(&mut t, &["//hello:all"]);
    t.assert_contains_event("automatically deriving active directories");
    assert_eq!(
        active_directories_strings(&t),
        strings(&["hello", "hello/BUILD", "hello/x.txt", "hello/y.txt"])
    );
    assert_eq!(
        focused_target_labels(&t),
        labels(&["//hello:target", "//hello:target2"])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:493 SkyfocusIntegrationTest.activeDirectories_canBeAutomaticallyDerivedWithoutSkymeld
#[test]
fn active_directories_can_be_automatically_derived_without_skymeld() {
    let mut t = set_up();
    t.add_options(&["--noexperimental_merged_skyframe_analysis_execution"]);
    t.write("hello/x.txt", &["x"]);
    t.write("hello/world/y.txt", &["y"]);
    t.write(
        "hello/BUILD",
        &[r#"genrule(
    name = "target",
    srcs = ["x.txt", "world/y.txt"],
    outs = ["out"],
    cmd = "cat $(location x.txt) $(location world/y.txt) > $@",
)"#],
    );
    build_target(&mut t, &["//hello/..."]);
    t.assert_contains_event("automatically deriving active directories");
    assert_eq!(focused_target_labels(&t), labels(&["//hello:target"]));
    assert_eq!(
        active_directories_strings(&t),
        strings(&[
            "hello",
            "hello/BUILD",
            "hello/x.txt",
            "hello/world",
            "hello/world/y.txt"
        ])
    );
    assert!(!state(&t).verification_set.is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:518 SkyfocusIntegrationTest.activeDirectories_derivationDoesNotIncludeFilesInSubpackage
#[test]
fn active_directories_derivation_does_not_include_files_in_subpackage() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write("hello/BUILD", &[ONE_SRC]);
    t.write("hello/world/y.txt", &["y"]);
    t.write("hello/world/BUILD", &[""]);
    build_target(&mut t, &["//hello:target"]);
    t.assert_contains_event("automatically deriving active directories");
    assert_eq!(
        active_directories_strings(&t),
        strings(&["hello", "hello/BUILD", "hello/x.txt"])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:541 SkyfocusIntegrationTest.activeDirectories_canBeAutomaticallyDerivedUsingMultipleTopLevelTargetPackages
#[test]
fn active_directories_can_be_automatically_derived_using_multiple_top_level_target_packages() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write("hello/BUILD", &[ONE_SRC]);
    t.write("hello/world/y.txt", &["y"]);
    t.write(
        "hello/world/BUILD",
        &[r#"genrule(
    name = "target",
    srcs = ["y.txt"],
    outs = ["out"],
    cmd = "cat $< > $@",
)"#],
    );
    build_target(&mut t, &["//hello/..."]);
    t.assert_contains_event("automatically deriving active directories");
    assert_eq!(
        focused_target_labels(&t),
        labels(&["//hello:target", "//hello/world:target"])
    );
    assert_eq!(
        active_directories_strings(&t),
        strings(&[
            "hello",
            "hello/BUILD",
            "hello/x.txt",
            "hello/world",
            "hello/world/BUILD",
            "hello/world/y.txt"
        ])
    );
    assert!(!state(&t).verification_set.is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:586 SkyfocusIntegrationTest.activeDirectories_shouldBeDerivedAndRetainedByTopLevelTarget
#[test]
fn active_directories_should_be_derived_and_retained_by_top_level_target() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write("hello/BUILD", &[ONE_SRC]);
    t.write("world/y.txt", &["y"]);
    t.write(
        "world/BUILD",
        &[r#"genrule(
    name = "target",
    srcs = ["y.txt"],
    outs = ["out"],
    cmd = "cat $< > $@",
)"#],
    );
    build_target(&mut t, &["//hello/..."]);
    assert_eq!(focused_target_labels(&t), labels(&["//hello:target"]));
    assert_eq!(
        active_directories_strings(&t),
        strings(&["hello", "hello/BUILD", "hello/x.txt"])
    );
    t.assert_contains_event("automatically deriving active directories");
    t.assert_contains_event("Focusing on");
    assert!(!state(&t).verification_set.is_empty());
    build_target(&mut t, &["//world/..."]);
    assert_eq!(
        focused_target_labels(&t),
        labels(&["//hello:target", "//world:target"])
    );
    t.assert_contains_event("automatically deriving active directories");
    t.assert_contains_event("Focusing on");
    assert_eq!(
        active_directories_strings(&t),
        strings(&[
            "hello",
            "hello/BUILD",
            "hello/x.txt",
            "world",
            "world/BUILD",
            "world/y.txt"
        ])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:637 SkyfocusIntegrationTest.activeDirectories_derivedactiveDirectoriesBuildsForTargetThenRdep
#[test]
fn active_directories_derived_active_directories_builds_for_target_then_rdep() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write(
        "hello/BUILD",
        &[r#"genrule(
    name = "target",
    srcs = ["x.txt", "//hello/world:dep"],
    outs = ["out"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );
    t.write("hello/world/y.txt", &["y"]);
    t.write(
        "hello/world/BUILD",
        &[r#"genrule(
    name = "dep",
    srcs = ["y.txt"],
    outs = ["dep.txt"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );
    build_target(&mut t, &["//hello/world:dep"]);
    t.assert_contains_event("Focusing on");
    assert_eq!(
        active_directories_strings(&t),
        strings(&["hello/world", "hello/world/BUILD", "hello/world/y.txt"])
    );
    build_target(&mut t, &["//hello:target"]);
    t.assert_contains_event("Focusing on");
    assert_eq!(
        active_directories_strings(&t),
        strings(&[
            "hello/world",
            "hello/world/BUILD",
            "hello/world/y.txt",
            "hello",
            "hello/BUILD",
            "hello/x.txt"
        ])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:681 SkyfocusIntegrationTest.activeDirectories_sharedDepBetweenTwoTopLevelTargetsIsKept
#[test]
fn active_directories_shared_dep_between_two_top_level_targets_is_kept() {
    // A -> C
    // B -> C
    // Building A drops CT(C) but keeps CT(C/in.txt); building B then leaves A's nodes alone.
    let mut t = set_up();
    t.write("A/in.txt", &["A"]);
    t.write(
        "A/BUILD",
        &[r#"genrule(
    name = "A",
    srcs = ["in.txt", "//C:C.txt"],
    outs = ["A"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );
    t.write("B/in.txt", &["B"]);
    t.write(
        "B/BUILD",
        &[r#"genrule(
    name = "B",
    srcs = ["in.txt", "//C:C.txt"],
    outs = ["B"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );
    t.write("C/in.txt", &["C"]);
    t.write(
        "C/BUILD",
        &[r#"genrule(
    name = "C",
    srcs = ["in.txt"],
    outs = ["C.txt"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );

    build_target(&mut t, &["//A"]);

    assert_contains_at_least(&t, &["//A:in.txt", "//A:A", "//C:C.txt"]);
    assert!(t.get_existing_configured_target("//C").is_none());

    build_target(&mut t, &["//B"]);

    assert_contains_at_least(
        &t,
        &[
            "//A:in.txt", // nodes from the previous build are still kept
            "//A:A",
            "//B:in.txt",
            "//B:B",
            "//C:C.txt",
        ],
    );
    assert!(t.get_existing_configured_target("//C").is_none());

    assert_eq!(
        active_directories_strings(&t),
        strings(&["A", "A/BUILD", "A/in.txt", "B", "B/BUILD", "B/in.txt"])
    );
}

/// `assertThat(getAllConfiguredTargets()).containsAtLeast(getConfiguredTarget(t), ...)`. Java's
/// configured targets compare by identity; here, the same `Arc`.
fn assert_contains_at_least(t: &BuildIntegrationTestCase, targets: &[&str]) {
    use blaze_analysis::configured_target::ConfiguredTarget as Ct;
    fn same(a: &Ct, b: &Ct) -> bool {
        match (a, b) {
            (Ct::Rule(x), Ct::Rule(y)) => Arc::ptr_eq(x, y),
            (Ct::InputFile(x), Ct::InputFile(y)) => Arc::ptr_eq(x, y),
            (Ct::OutputFile(x), Ct::OutputFile(y)) => Arc::ptr_eq(x, y),
            (Ct::PackageGroup(x), Ct::PackageGroup(y)) => Arc::ptr_eq(x, y),
            (Ct::EnvironmentGroup(x), Ct::EnvironmentGroup(y)) => Arc::ptr_eq(x, y),
            (Ct::Alias(x), Ct::Alias(y)) => Arc::ptr_eq(x, y),
            (Ct::Merged(x), Ct::Merged(y)) => Arc::ptr_eq(x, y),
            _ => false,
        }
    }
    let all = t.get_all_configured_targets();
    for target in targets {
        let ct = t
            .get_configured_target(target)
            .unwrap_or_else(|| panic!("{target} has no configured target in the kept graph"));
        assert!(
            all.iter().any(|c| same(c, &ct)),
            "{target} is not among the configured targets of the kept graph"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:752 SkyfocusIntegrationTest.activeDirectories_configChangesAreHandledWithDerivedactiveDirectories
#[test]
fn active_directories_config_changes_are_handled_with_derived_active_directories() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write("hello/y.txt", &["y"]);
    t.write("hello/BUILD", &[X_AND_Y]);
    build_target(&mut t, &["//hello/..."]);
    assert_contents(&t, "x\ny", "//hello:target");
    t.add_options(&[
        "--compilation_mode=opt",
        "--experimental_frontier_violation_check=warn",
    ]);
    build_target(&mut t, &["//hello/..."]);
    t.assert_contains_event("detected changes to the build configuration");
    t.assert_contains_event("will be discarding the analysis cache");
    t.assert_contains_event("Focusing on");
    assert_eq!(
        active_directories_strings(&t),
        strings(&["hello", "hello/BUILD", "hello/x.txt", "hello/y.txt"])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:780 SkyfocusIntegrationTest.activeDirectories_configChangesAreHandledWithExplicitactiveDirectories
#[test]
fn active_directories_config_changes_are_handled_with_explicit_active_directories() {
    let mut t = set_up();
    t.add_options(&["--experimental_active_directories=hello/x.txt"]);
    t.write("hello/x.txt", &["x"]);
    t.write("hello/y.txt", &["y"]);
    t.write("hello/BUILD", &[X_AND_Y]);
    build_target(&mut t, &["//hello/..."]);
    assert_contents(&t, "x\ny", "//hello:target");
    t.add_options(&[
        "--compilation_mode=opt",
        "--experimental_frontier_violation_check=warn",
    ]);
    build_target(&mut t, &["//hello/..."]);
    t.assert_contains_event("detected changes to the build configuration");
    t.assert_contains_event("will be discarding the analysis cache");
    t.assert_contains_event("Focusing on");
    assert_eq!(active_directories_strings(&t), strings(&["hello/x.txt"]));
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:809 SkyfocusIntegrationTest.activeDirectories_configChangesAreHandledStrictly
#[test]
fn active_directories_config_changes_are_handled_strictly() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write("hello/y.txt", &["y"]);
    t.write("hello/BUILD", &[X_AND_Y]);
    build_target(&mut t, &["//hello/..."]);
    t.add_options(&["--compilation_mode=opt"]);
    let message = build_target_fails(&mut t, &["//hello/..."]);
    assert!(
        message.contains("detected changes to the build configuration"),
        "{message}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:832 SkyfocusIntegrationTest.activeDirectories_withFiles_correctlyRebuilds
#[test]
fn active_directories_with_files_correctly_rebuilds() {
    let mut t = set_up();
    t.add_options(&["--experimental_active_directories=hello/x.txt"]);
    t.write("hello/x.txt", &["x"]);
    t.write("hello/y.txt", &["y"]);
    t.write("hello/BUILD", &[X_AND_Y]);
    build_target(&mut t, &["//hello/..."]);
    assert_contents(&t, "x\ny", "//hello:target");
    t.write("hello/x.txt", &["x2"]);
    build_target(&mut t, &["//hello/..."]);
    assert_contents(&t, "x2\ny", "//hello:target");
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:856 SkyfocusIntegrationTest.activeDirectories_withDirs_correctlyRebuilds
#[test]
fn active_directories_with_dirs_correctly_rebuilds() {
    // Setting directories in the active directories works: FILE_STATE:[dir] -> FILE:[dir] ->
    // FILE:[dir/BUILD], FILE:[dir/file.txt] are rdep edges, so the files under a directory are
    // kept with it.
    let mut t = set_up();
    t.add_options(&["--experimental_active_directories=hello"]);
    t.write("hello/x.txt", &["x"]);
    t.write("hello/y.txt", &["y"]);
    t.write("hello/BUILD", &[X_AND_Y]);
    build_target(&mut t, &["//hello/..."]);
    assert_contents(&t, "x\ny", "//hello:target");
    t.write("hello/x.txt", &["x2"]);
    build_target(&mut t, &["//hello/..."]);
    assert_contents(&t, "x2\ny", "//hello:target");
    t.write(
        "hello/BUILD",
        &[r#"genrule(
    name = "y_only",
    srcs = ["y.txt"],
    outs = ["out"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );
    build_target(&mut t, &["//hello/..."]);
    assert_contents(&t, "y", "//hello:y_only");
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:909 SkyfocusIntegrationTest.activeDirectories_nestedDirs_correctlyRebuilds
#[test]
fn active_directories_nested_dirs_correctly_rebuilds() {
    let mut t = set_up();
    t.add_options(&["--experimental_active_directories=hello"]);
    t.write("hello/x.txt", &["x"]);
    t.write(
        "hello/BUILD",
        &[r#"genrule(
    name = "target",
    srcs = ["x.txt", "//hello/world:target"],
    outs = ["out"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );
    t.write("hello/world/y.txt", &["y"]);
    t.write(
        "hello/world/BUILD",
        &[r#"genrule(
    name = "target",
    srcs = ["y.txt"],
    outs = ["out"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );
    build_target(&mut t, &["//hello/..."]);
    assert_contents(&t, "x\ny", "//hello:target");
    t.write("hello/x.txt", &["x2"]);
    build_target(&mut t, &["//hello/..."]);
    assert_contents(&t, "x2\ny", "//hello:target");
    t.write("hello/world/y.txt", &["y2"]);
    build_target(&mut t, &["//hello/..."]);
    assert_contents(&t, "x2\ny2", "//hello:target");
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:950 SkyfocusIntegrationTest.newNonFocusedTargets_canBeBuilt
#[test]
fn new_non_focused_targets_can_be_built() {
    let mut t = set_up();
    t.add_options(&["--experimental_active_directories=hello/x.txt"]);
    t.write("hello/x.txt", &["x"]);
    t.write(
        "hello/BUILD",
        &[r#"genrule(
    name = "g",
    srcs = ["x.txt"],
    outs = ["g.txt"],
    cmd = "cat $(SRCS) > $@",
)
genrule(
    name = "g2",
    srcs = ["x.txt"],
    outs = ["g2.txt"],
    cmd = "cat $(SRCS) > $@",
)
genrule(
    name = "g3",
    outs = ["g3.txt"],
    cmd = "touch $@",
)"#],
    );
    build_target(&mut t, &["//hello:g"]);
    t.write("hello/x.txt", &["x2"]);
    build_target(&mut t, &["//hello:g"]);
    build_target(&mut t, &["//hello:g2"]);
    build_target(&mut t, &["//hello:g3"]);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:982 SkyfocusIntegrationTest.skyfocus_doesNotRun_forUnsuccessfulBuilds
#[test]
fn skyfocus_does_not_run_for_unsuccessful_builds() {
    let mut t = set_up();
    t.add_options(&["--experimental_active_directories=hello/x.txt"]);
    t.write("hello/x.txt", &["x"]);
    t.write("hello/BUILD", &["genrule(\n  # error\n)"]);
    let message = build_target_fails(&mut t, &["//hello/..."]);
    assert!(
        message.contains("Package 'hello' contains errors"),
        "{message}"
    );
    assert!(state(&t).enabled);
    assert!(state(&t).verification_set.is_empty());
}

/// `editingNonActiveDirectories_*`: the build after the edit fails with the Skyfocus message
/// naming `changed`; with `widened` active directories it succeeds and prints `contents`.
fn editing_non_active_directories_fails(
    t: &mut BuildIntegrationTestCase,
    active: &str,
    edit: (&str, &str),
    changed: &str,
    widened: &str,
    contents: &str,
) {
    t.add_options(&[&format!("--experimental_active_directories={active}")]);
    build_target(t, &["//hello/..."]);
    assert_eq!(active_directories_count(t), 1);
    t.write(edit.0, &[edit.1]);
    let message = build_target_fails(t, &["//hello/..."]);
    assert!(
        message.contains("detected changes outside of the active directories"),
        "{message}"
    );
    assert!(message.contains(changed), "{message}");
    t.add_options(&[&format!("--experimental_active_directories={widened}")]);
    build_target(t, &["//hello/..."]);
    assert_contents(t, contents, "//hello:target");
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:1002 SkyfocusIntegrationTest.editingNonActiveDirectories_inSameDir_failsTheBuild
#[test]
fn editing_non_active_directories_in_same_dir_fails_the_build() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write("hello/y.txt", &["y"]);
    t.write("hello/BUILD", &[X_AND_Y]);
    editing_non_active_directories_fails(
        &mut t,
        "hello/x.txt",
        ("hello/y.txt", "y2"),
        "hello/y.txt",
        "hello/x.txt,hello/y.txt",
        "x\ny2",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:1033 SkyfocusIntegrationTest.editingNonActiveDirectories_throughDep_failsTheBuild
#[test]
fn editing_non_active_directories_through_dep_fails_the_build() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write("hello/y.txt", &["y"]);
    t.write(
        "hello/BUILD",
        &[r#"genrule(
    name = "dep",
    srcs = ["x.txt"],
    outs = ["dep.txt"],
    cmd = "cat $(SRCS) > $@",
)
genrule(
    name = "target",
    srcs = ["dep.txt", "y.txt"],
    outs = ["out"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );
    editing_non_active_directories_fails(
        &mut t,
        "hello/y.txt",
        ("hello/x.txt", "x2"),
        "hello/x.txt",
        "hello/x.txt,hello/y.txt",
        "x2\ny",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:1070 SkyfocusIntegrationTest.editingNonActiveDirectories_inSiblingDir_failsTheBuild
#[test]
fn editing_non_active_directories_in_sibling_dir_fails_the_build() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write(
        "hello/BUILD",
        &[r#"genrule(
    name = "target",
    srcs = ["x.txt", "//world:target"],
    outs = ["out"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );
    t.write("world/y.txt", &["y"]);
    t.write(
        "world/BUILD",
        &[r#"genrule(
    name = "target",
    srcs = ["y.txt"],
    outs = ["out"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );
    editing_non_active_directories_fails(
        &mut t,
        "hello/x.txt",
        ("world/y.txt", "y2"),
        "world/y.txt",
        "hello/x.txt,world/y.txt",
        "x\ny2",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:1112 SkyfocusIntegrationTest.editingNonActiveDirectories_inParentDir_failsTheBuild
#[test]
fn editing_non_active_directories_in_parent_dir_fails_the_build() {
    let mut t = set_up();
    t.write("hello/x.txt", &["x"]);
    t.write(
        "hello/BUILD",
        &[r#"genrule(
    name = "target",
    srcs = ["x.txt", "//hello/world:target"],
    outs = ["out"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );
    t.write("hello/world/y.txt", &["y"]);
    t.write(
        "hello/world/BUILD",
        &[r#"genrule(
    name = "target",
    srcs = ["y.txt"],
    outs = ["out"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );
    editing_non_active_directories_fails(
        &mut t,
        "hello/world",
        ("hello/x.txt", "x2"),
        "hello/x.txt",
        "hello",
        "x2\ny",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:1154 SkyfocusIntegrationTest.activeDirectories_reduced_withoutReanalysis
#[test]
fn active_directories_reduced_without_reanalysis() {
    let mut t = set_up();
    t.add_options(&["--experimental_active_directories=hello/x.txt,hello/y.txt"]);
    t.write("hello/x.txt", &["x"]);
    t.write("hello/y.txt", &["y"]);
    t.write("hello/BUILD", &[X_AND_Y]);
    build_target(&mut t, &["//hello/..."]);
    assert_eq!(active_directories_count(&t), 2);
    t.reset_options();
    setup_options(&mut t);
    t.add_options(&["--experimental_active_directories=hello/x.txt"]);
    t.write("hello/x.txt", &["x2"]);
    build_target(&mut t, &["//hello/..."]);
    assert!(!has_event(&t, "discarding analysis cache"));
    assert_contents(&t, "x2\ny", "//hello:target");
    assert_eq!(active_directories_count(&t), 1);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:1184 SkyfocusIntegrationTest.activeDirectories_expanded_withReanalysis
#[test]
fn active_directories_expanded_with_reanalysis() {
    let mut t = set_up();
    t.add_options(&["--experimental_active_directories=hello/x.txt"]);
    t.write("hello/x.txt", &["x"]);
    t.write("hello/y.txt", &["y"]);
    t.write("hello/BUILD", &[X_AND_Y]);
    build_target(&mut t, &["//hello/..."]);
    assert_eq!(active_directories_count(&t), 1);
    t.reset_options();
    setup_options(&mut t);
    t.add_options(&["--experimental_active_directories=hello/x.txt,hello/y.txt"]);
    t.write("hello/x.txt", &["x2"]);
    build_target(&mut t, &["//hello/..."]);
    t.assert_contains_event("discarding analysis cache");
    assert_contents(&t, "x2\ny", "//hello:target");
    assert_eq!(active_directories_count(&t), 2);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkyfocusIntegrationTest.java:1214 SkyfocusIntegrationTest.actionCache_canBeNull
#[test]
fn action_cache_can_be_null() {
    let mut t = set_up();
    t.add_options(&["--nouse_action_cache"]);
    t.write("hello/x.txt", &["x"]);
    t.write("hello/BUILD", &[ONE_SRC]);
    // does not crash.
    build_target(&mut t, &["//hello/..."]);
    assert_eq!(
        active_directories_strings(&t),
        strings(&["hello", "hello/BUILD", "hello/x.txt"])
    );
}

/// The failure of a build refused by `handleSkyfocusVerificationSet`: exit 2, Skyfocus
/// `NON_ACTIVE_DIRECTORIES_CHANGE`, Java's message naming `changed` (absolute paths, sorted).
fn assert_refused(t: &mut BuildIntegrationTestCase, targets: &[&str], changed: &[&str]) {
    let workspace = t.get_workspace().display().to_string();
    let changed: Vec<String> = changed
        .iter()
        .map(|path| format!("{workspace}/{path}"))
        .collect();
    assert_refused_naming(t, targets, &changed);
}

/// [`assert_refused`] with the changed files' absolute paths.
fn assert_refused_naming(t: &mut BuildIntegrationTestCase, targets: &[&str], changed: &[String]) {
    t.clear_events();
    let result = t.build_target(targets).clone();
    assert_eq!(result.get_exit_code().get_numeric_exit_code(), 2);
    let detail = result.get_failure_detail().expect("a failure detail");
    match detail.category.as_ref() {
        Some(blaze_protos::failure_details::failure_detail::Category::Skyfocus(s)) => assert_eq!(
            s.code,
            blaze_protos::failure_details::skyfocus::Code::NonActiveDirectoriesChange as i32
        ),
        other => panic!("not a Skyfocus failure: {other:?}"),
    }
    let mut expected = "Skyfocus detected changes outside of the active directories. These \
                        files/directories must be added to the active directories.\n"
        .to_owned();
    for path in changed {
        expected.push_str(&format!("{path}\n"));
    }
    assert_eq!(detail.message, expected);
}

// Review 2026-12-03 depres-skyfocus, P2-1: after a frontier violation every later command finds
// the same difference and is refused until `clean`, as the oracle does
// (`~/.cache/blaze/work/review-depres-skyfocus/run-sf2.sh`, records `out-oracle/sf2`: exit 0,
// then 2, 2, 2, 2 naming only `pkg/x.txt` (an edit of `top/in.txt`, inside, and of `pkg/y.txt`,
// outside the build, add nothing), then after `clean` exit 0 with "Focusing on").
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4136 SkyframeExecutor.handleChangedFiles
#[test]
fn frontier_violation_is_refused_until_clean() {
    let mut t = set_up();
    t.add_options(&["--experimental_active_directories=top,top/BUILD,top/in.txt"]);
    t.write("pkg/BUILD", &["exports_files(['x.txt', 'y.txt'])"]);
    t.write("pkg/x.txt", &["x"]);
    t.write("pkg/y.txt", &["y"]);
    t.write("top/in.txt", &["in"]);
    t.write(
        "top/BUILD",
        &[r#"genrule(
    name = "top",
    srcs = ["in.txt", "//pkg:x.txt"],
    outs = ["top.out"],
    cmd = "cat $(SRCS) > $@",
)"#],
    );
    build_target(&mut t, &["//top:top"]);
    assert!(has_event(&t, "Focusing on"));
    let focused = state(&t);
    assert!(!focused.verification_set.is_empty());

    t.write("pkg/x.txt", &["x", "x edit A"]);
    for _ in 0..3 {
        assert_refused(&mut t, &["//top:top"], &["pkg/x.txt"]);
        // The kept graph and the Skyfocus state are as before the command.
        assert_eq!(state(&t).active_directories, focused.active_directories);
        assert_eq!(state(&t).verification_set, focused.verification_set);
    }

    t.write("top/in.txt", &["in", "in edit A"]);
    assert_refused(&mut t, &["//top:top"], &["pkg/x.txt"]);

    t.write("pkg/y.txt", &["y", "y edit A"]);
    t.write("pkg/x.txt", &["x", "x edit A", "x edit B"]);
    assert_refused(&mut t, &["//top:top"], &["pkg/x.txt"]);

    t.run_command("clean", &[]);
    build_target(&mut t, &["//top:top"]);
    assert!(has_event(&t, "Focusing on"));
    assert_contents(&t, "in\nin edit A\nx\nx edit A\nx edit B", "//top:top");
}

// docs/not-ported.md, 2026-12-04: `--experimental_skyfocus_dump_post_gc_stats` reports the JVM
// heap (SkyframeExecutor.java:4700, :4787). Blaze accepts it, warns once and focuses as without
// it; the metric lines of `--experimental_skyfocus_dump_keys` stay, the `Heap` line is left out.
#[test]
fn dump_post_gc_stats_warns_and_focuses() {
    let mut t = set_up();
    t.add_options(&[
        "--experimental_active_directories=hello",
        "--experimental_skyfocus_dump_post_gc_stats",
        "--experimental_skyfocus_dump_keys=count",
    ]);
    t.write("hello/x.txt", &["x"]);
    t.write("hello/BUILD", &[ONE_SRC]);
    build_target(&mut t, &["//hello/..."]);
    let warning = "--experimental_skyfocus_dump_post_gc_stats has no effect in Blaze: it reports \
                   the JVM heap after a garbage collection";
    assert_eq!(
        t.events()
            .iter()
            .filter(|e| e.get_message() == warning)
            .count(),
        1
    );
    assert!(has_event(&t, "Focusing on"));
    assert!(has_event(&t, "Node count: "));
    assert!(!has_event(&t, "Heap: "));
    assert!(state(&t).enabled);
}

// Review 2026-12-04 rechecks-55, R3-1: the files of a generated repository (here a test-defined
// repository rule's `data.bzl` under `<output base>/external/`, loaded by the focused package) are
// in the verification set, so an edit of one after a focused build is refused, and the next build
// (which fetches the repository again) succeeds. Oracle (`~/.cache/blaze/work/exec-6/sf-gen/probe.sh`,
// 2026-12-13; `data.bzl` is in the verification set of `keys.txt`): exit 2 naming the file, then
// exit 0, in 4 of 5 runs, the 2 on new output roots included; the first run gave exit 0 after the
// edit and was not reproduced.
// PORT: Blaze's own test (no Java counterpart); the reviewer's case used the real @platforms
// host_platform repository, which the harness's mock @platforms does not have.
// Java: com/google/devtools/build/lib/skyframe/SkyframeFocuser.java:254 SkyframeFocuser.SkyfocusNodeVisitor.maybeCollectVerificationSet
#[test]
fn editing_a_generated_repository_file_fails_the_build() {
    let mut t = set_up();
    t.add_options(&["--experimental_active_directories=hello,hello/BUILD,hello/x.txt"]);
    // scratch.appendFile("MODULE.bazel", ...): the mock's MODULE.bazel lines stay.
    {
        use std::io::Write;
        let mut module = std::fs::OpenOptions::new()
            .append(true)
            .open(t.get_workspace().join("MODULE.bazel"))
            .unwrap();
        module
            .write_all(
                b"gen_repo = use_repo_rule(\"//gen:repo.bzl\", \"gen_repo\")\n\
                  gen_repo(name = \"gen\")\n",
            )
            .unwrap();
    }
    t.write("gen/BUILD", &[]);
    t.write(
        "gen/repo.bzl",
        &[
            "def _impl(rctx):",
            "    rctx.file(\"BUILD\", \"exports_files([\\\"data.bzl\\\"])\\n\")",
            "    rctx.file(\"data.bzl\", \"X = 1\\n\")",
            "",
            "gen_repo = repository_rule(implementation = _impl)",
        ],
    );
    t.write("hello/x.txt", &["x"]);
    t.write(
        "hello/BUILD",
        &["load(\"@gen//:data.bzl\", \"X\")", "", ONE_SRC],
    );
    build_target(&mut t, &["//hello/..."]);
    let data = t.get_output_base().join("external/+gen_repo+gen/data.bzl");
    let original = std::fs::read(&data).expect("the generated repository");
    assert!(
        state(&t)
            .verification_set
            .iter()
            .any(|k| format!("{k:?}").contains("+gen_repo+gen")),
        "the generated repository's files are in the verification set"
    );
    let mut edited = original.clone();
    edited.extend_from_slice(b"# edit E\n");
    std::fs::write(&data, &edited).unwrap();
    assert_refused_naming(&mut t, &["//hello/..."], &[data.display().to_string()]);
    build_target(&mut t, &["//hello/..."]);
}
