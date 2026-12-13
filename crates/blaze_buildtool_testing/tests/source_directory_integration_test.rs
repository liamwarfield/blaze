//! Port of `SourceDirectoryIntegrationTest`
//! (src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java):
//! source directories as inputs of actions.
//!
//! PORT: Java asserts the class of the exception `buildTarget` throws; here the command's exit
//! code. Java overwrites MODULE.bazel with the `ext` module only; here the fixture's
//! `bazel_dep(name = "platforms")` line is kept, since the fixture's `--platforms=@platforms//host`
//! needs it (see `BuildIntegrationTestCase::new`).

use blaze_buildtool_testing::BuildIntegrationTestCase;

/// `Files.write(path, ISO_8859_1 content)`.
fn write_iso_latin1(path: &std::path::Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

/// The fixture with the class's `@Before setUpGenrule`: `//foo` consumes the source directory
/// `foo/dir` and is built once.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:48 SourceDirectoryIntegrationTest.setUpGenrule
fn set_up() -> BuildIntegrationTestCase {
    let mut t = BuildIntegrationTestCase::new();
    // Java: additionalEventsToCollect() (SourceDirectoryIntegrationTest.java:44): FINISH.
    t.set_additional_events_to_collect(&[blaze_events::EventKind::Finish]);
    t.write(
        "foo/BUILD",
        &[
            "genrule(",
            "    name = \"foo\",",
            "    srcs = [\"dir\"],",
            "    outs = [\"foo.out\"],",
            "    cmd = \"touch $@\",",
            ")",
        ],
    );
    let source_dir = t.get_workspace().join("foo/dir");
    std::fs::create_dir_all(&source_dir).unwrap();
    write_iso_latin1(&source_dir.join("file1"), "content");
    write_iso_latin1(&source_dir.join("file2"), "content");
    write_iso_latin1(&source_dir.join("file3"), "other content");
    std::os::unix::fs::symlink("file3", source_dir.join("symlink")).unwrap();
    std::os::unix::fs::symlink("does_not_exist", source_dir.join("dangling_symlink")).unwrap();

    let sub_dir = source_dir.join("subdir");
    std::fs::create_dir(&sub_dir).unwrap();
    write_iso_latin1(&sub_dir.join("file1"), "content");
    write_iso_latin1(&sub_dir.join("file2"), "content");
    write_iso_latin1(&sub_dir.join("file3"), "other content");
    std::os::unix::fs::symlink("file3", sub_dir.join("symlink")).unwrap();
    std::os::unix::fs::symlink("does_not_exist", sub_dir.join("dangling_symlink")).unwrap();

    std::fs::create_dir(sub_dir.join("nested")).unwrap();
    std::fs::create_dir(sub_dir.join("nested2")).unwrap();
    std::fs::create_dir(sub_dir.join("nested_non_empty")).unwrap();
    write_iso_latin1(&sub_dir.join("nested_non_empty/file1"), "content");

    let result = t.build_target(&["//foo"]);
    assert!(
        result.is_success(),
        "build //foo failed: {:?}",
        result.get_exit_code()
    );
    // assertContainsEvent(events.collector(), GENRULE_EVENT).
    t.assert_contains_event(GENRULE_EVENT);

    t.clear_events();
    t
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:333 SourceDirectoryIntegrationTest.setUpCrossingExternalRepoPackageBoundary
fn set_up_crossing_external_repo_package_boundary(t: &BuildIntegrationTestCase) {
    t.write(
        "MODULE.bazel",
        &[
            // PORT: kept from the fixture (see the file comment).
            "bazel_dep(name = \"platforms\", version = \"1.0.0\")",
            "bazel_dep(name = \"ext\")",
            "local_path_override(",
            "    module_name = \"ext\",",
            "    path = \"ext\",",
            ")",
        ],
    );
    t.write("ext/MODULE.bazel", &["module(name = 'ext')"]);
    t.write(
        "ext/BUILD",
        &[
            "filegroup(",
            "    name = \"dir\",",
            "    srcs = [\"data\"],",
            "    visibility = [\"//visibility:public\"],",
            ")",
        ],
    );
    // The presence of this BUILD file makes ext's `data/sub` a package, so the `data` source
    // directory
    // crosses a package boundary.
    t.write("ext/data/sub/BUILD", &[]);
    write_iso_latin1(&t.get_workspace().join("ext/data/top"), "content");

    t.write(
        "BUILD",
        &[
            "genrule(",
            "    name = \"consume\",",
            "    srcs = [\"@ext//:dir\"],",
            "    outs = [\"consume.out\"],",
            "    cmd = \"touch $@\",",
            ")",
        ],
    );
}

/// With --incompatible_check_external_repo_source_dir_package_boundary, a source directory in an
/// external repository that crosses a package boundary into a sub-package of that same repository
/// fails the build, just like in the main repository.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:308 SourceDirectoryIntegrationTest.crossingExternalRepoPackageBoundary_withFlag_fails
#[test]
fn crossing_external_repo_package_boundary_with_flag_fails() {
    let mut t = set_up();
    set_up_crossing_external_repo_package_boundary(&t);
    t.add_options(&["--incompatible_check_external_repo_source_dir_package_boundary"]);

    let result = t.build_target(&["//:consume"]);
    assert!(!result.is_success(), "build //:consume succeeded");
    t.assert_contains_event("crosses package boundary into package rooted at data/sub");
}

/// Without --incompatible_check_external_repo_source_dir_package_boundary (the default), the same
/// package boundary crossing inside an external repository is not detected and the build succeeds.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:324 SourceDirectoryIntegrationTest.crossingExternalRepoPackageBoundary_withoutFlag_doesNotFail
#[test]
fn crossing_external_repo_package_boundary_without_flag_does_not_fail() {
    let mut t = set_up();
    set_up_crossing_external_repo_package_boundary(&t);

    let result = t.build_target(&["//:consume"]);
    assert!(
        result.is_success(),
        "build //:consume failed: {:?}",
        result.get_exit_code()
    );
}

const GENRULE_EVENT: &str = "Executing genrule //foo:foo";

fn source_dir(t: &BuildIntegrationTestCase) -> std::path::PathBuf {
    t.get_workspace().join("foo/dir")
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:373 SourceDirectoryIntegrationTest.assertInvalidatedByBuild
fn assert_invalidated_by_build(t: &mut BuildIntegrationTestCase) {
    let result = t.build_target(&["//foo"]);
    assert!(
        result.is_success(),
        "build //foo failed: {:?}",
        result.get_exit_code()
    );
    t.assert_contains_event(GENRULE_EVENT);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:378 SourceDirectoryIntegrationTest.assertNotInvalidatedByBuild
fn assert_not_invalidated_by_build(t: &mut BuildIntegrationTestCase) {
    let result = t.build_target(&["//foo"]);
    assert!(
        result.is_success(),
        "build //foo failed: {:?}",
        result.get_exit_code()
    );
    t.assert_does_not_contain_event(GENRULE_EVENT);
}

/// `FileSystemUtils.touchFile(path)`: the modification time set to now (the file created if
/// absent); also `setLastModifiedTime(Path.NOW_SENTINEL_TIME)`.
fn touch_file(path: &std::path::Path) {
    if !path.exists() {
        std::fs::File::create(path).unwrap();
        return;
    }
    std::fs::File::open(path)
        .unwrap()
        .set_modified(std::time::SystemTime::now())
        .unwrap();
}

/// `FileSystemUtils.createEmptyFile(path)`.
fn create_empty_file(path: &std::path::Path) {
    std::fs::File::create(path).unwrap();
}

fn delete(path: &std::path::Path) {
    if path.is_dir() && !path.is_symlink() {
        std::fs::remove_dir(path).unwrap();
    } else {
        std::fs::remove_file(path).unwrap();
    }
}

fn symlink(target: impl AsRef<std::path::Path>, link: &std::path::Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:93 SourceDirectoryIntegrationTest.nothingModified_doesNotInvalidateAction
#[test]
fn nothing_modified_does_not_invalidate_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    assert_not_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:98 SourceDirectoryIntegrationTest.touched_doesNotInvalidateAction
#[test]
fn touched_does_not_invalidate_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    touch_file(&d);
    assert_not_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:104 SourceDirectoryIntegrationTest.topLevelFileTouched_doesNotInvalidateAction
#[test]
fn top_level_file_touched_does_not_invalidate_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    touch_file(&d.join("file1"));
    assert_not_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:110 SourceDirectoryIntegrationTest.topLevelDirTouched_doesNotInvalidateAction
#[test]
fn top_level_dir_touched_does_not_invalidate_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    touch_file(&d.join("subdir"));
    assert_not_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:116 SourceDirectoryIntegrationTest.nestedFileTouched_doesNotInvalidateAction
#[test]
fn nested_file_touched_does_not_invalidate_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    touch_file(&d.join("subdir/file1"));
    assert_not_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:122 SourceDirectoryIntegrationTest.nestedDirTouched_doesNotInvalidateAction
#[test]
fn nested_dir_touched_does_not_invalidate_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    touch_file(&d.join("subdir/nested"));
    assert_not_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:128 SourceDirectoryIntegrationTest.topLevelFileDeleted_invalidatesAction
#[test]
fn top_level_file_deleted_invalidates_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    delete(&d.join("file1"));
    assert_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:134 SourceDirectoryIntegrationTest.nestedFileDeleted_invalidatesAction
#[test]
fn nested_file_deleted_invalidates_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    delete(&d.join("subdir/file1"));
    assert_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:140 SourceDirectoryIntegrationTest.topLevelFileModified_invalidatesAction
#[test]
fn top_level_file_modified_invalidates_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    write_iso_latin1(&d.join("file1"), "modified content");
    assert_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:146 SourceDirectoryIntegrationTest.nestedFileModified_invalidatesAction
#[test]
fn nested_file_modified_invalidates_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    write_iso_latin1(&d.join("subdir/file1"), "modified content");
    assert_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:152 SourceDirectoryIntegrationTest.topLevelFileAdded_invalidatesAction
#[test]
fn top_level_file_added_invalidates_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    write_iso_latin1(&d.join("new_file"), "modified content");
    assert_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:158 SourceDirectoryIntegrationTest.nestedFileAdded_invalidatesAction
#[test]
fn nested_file_added_invalidates_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    write_iso_latin1(&d.join("subdir/new_file"), "modified content");
    assert_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:164 SourceDirectoryIntegrationTest.emptyDirAdded_invalidatesAction
#[test]
fn empty_dir_added_invalidates_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    std::fs::create_dir(d.join("subdir/nested3")).unwrap();
    assert_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:170 SourceDirectoryIntegrationTest.emptyDirDeleted_invalidatesAction
#[test]
fn empty_dir_deleted_invalidates_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    delete(&d.join("subdir/nested"));
    assert_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:176 SourceDirectoryIntegrationTest.emptyDirReplacedWithEmptyFile_invalidatesAction
#[test]
fn empty_dir_replaced_with_empty_file_invalidates_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    let dir = d.join("subdir/nested");
    delete(&dir);
    create_empty_file(&dir);
    assert_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:184 SourceDirectoryIntegrationTest.fileAddedToEmptyDir_invalidatesAction
#[test]
fn file_added_to_empty_dir_invalidates_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    create_empty_file(&d.join("subdir/nested/file1"));
    assert_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:190 SourceDirectoryIntegrationTest.fileReplacedByIdenticalSymlink_doesNotInvalidateAction
#[test]
fn file_replaced_by_identical_symlink_does_not_invalidate_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    let file = d.join("file1");
    delete(&file);
    symlink(d.join("file2"), &file);
    assert_not_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:198 SourceDirectoryIntegrationTest.fileReplacedByDifferentSymlink_invalidatesAction
#[test]
fn file_replaced_by_different_symlink_invalidates_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    let file = d.join("file1");
    delete(&file);
    symlink(d.join("file3"), &file);
    assert_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:215 SourceDirectoryIntegrationTest.emptyDirReplacedWithDifferentSymlink_invalidatesAction
#[test]
fn empty_dir_replaced_with_different_symlink_invalidates_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    let dir = d.join("subdir/nested2");
    delete(&dir);
    symlink("nested_non_empty", &dir);
    assert_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:223 SourceDirectoryIntegrationTest.danglingSymlinkModified_invalidatesAction
#[test]
fn dangling_symlink_modified_invalidates_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    // FileSystemUtils.ensureSymbolicLink: replaces the link's target.
    let link = d.join("dangling_symlink");
    delete(&link);
    symlink("still_does_not_exist", &link);
    assert_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:230 SourceDirectoryIntegrationTest.danglingSymlinkReplacedWithFile_invalidatesAction
#[test]
fn dangling_symlink_replaced_with_file_invalidates_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    let dangling_symlink = d.join("dangling_symlink");
    let target = std::fs::read_link(&dangling_symlink).unwrap();
    delete(&dangling_symlink);
    write_iso_latin1(&dangling_symlink, target.to_str().unwrap());
    assert_invalidated_by_build(&mut t);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:239 SourceDirectoryIntegrationTest.crossingPackageBoundary_fails
#[test]
fn crossing_package_boundary_fails() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    create_empty_file(&d.join("subdir/BUILD"));
    let result = t.build_target(&["//foo"]);
    assert!(!result.is_success(), "build //foo succeeded");
    t.assert_contains_event(
        "Directory artifact foo/dir crosses package boundary into package rooted at foo/dir/subdir",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:248 SourceDirectoryIntegrationTest.infiniteSymlinkExpansion_fails
#[test]
fn infinite_symlink_expansion_fails() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    let dir = d.join("subdir/nested2");
    delete(&dir);
    symlink("..", &dir);
    let result = t.build_target(&["//foo"]);
    assert!(!result.is_success(), "build //foo succeeded");
    t.assert_contains_event("infinite symlink expansion detected");
    t.assert_contains_event("foo/dir/subdir/nested2");
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:259 SourceDirectoryIntegrationTest.crossingRepoPackageCollision_doesNotFail
#[test]
fn crossing_repo_package_collision_does_not_fail() {
    let mut t = set_up();
    let d = source_dir(&t);
    let _ = &d;
    // AnalysisMock.get().isThisBazel() is true.
    t.write("tools/docker/BUILD", &[]);
    t.write(
        "MODULE.bazel",
        &[
            // PORT: kept from the fixture (see the file comment).
            "bazel_dep(name = \"platforms\", version = \"1.0.0\")",
            "bazel_dep(name = \"ext\")",
            "local_path_override(",
            "    module_name = \"ext\",",
            "    path = \"ext\",",
            ")",
        ],
    );
    t.write("ext/MODULE.bazel", &["module(name = 'ext')"]);
    t.write(
        "ext/BUILD",
        &[
            "filegroup(",
            "    name = \"dir\",",
            "    srcs = [\"tools\"],",
            "    visibility = [\"//visibility:public\"],",
            ")",
        ],
    );
    let ext_source_dir = t.get_workspace().join("ext/tools");
    std::fs::create_dir_all(ext_source_dir.join("docker")).unwrap();
    write_iso_latin1(&ext_source_dir.join("docker/data"), "content");
    t.write(
        "BUILD",
        &[
            "genrule(",
            "    name = \"consume\",",
            "    srcs = [\"@ext//:dir\"],",
            "    outs = [\"consume.out\"],",
            "    cmd = \"touch $@\",",
            ")",
        ],
    );
    let result = t.build_target(&["//:consume"]);
    assert!(
        result.is_success(),
        "build //:consume failed: {:?}",
        result.get_exit_code()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java:207 SourceDirectoryIntegrationTest.emptyDirReplacedWithIdenticalSymlink_doesNotInvalidateAction
#[test]
#[ignore = "ignored in Java: @Ignore TODO(#25834)"]
fn empty_dir_replaced_with_identical_symlink_does_not_invalidate_action() {
    let mut t = set_up();
    let d = source_dir(&t);
    let dir = d.join("subdir/nested2");
    delete(&dir);
    symlink("nested", &dir);
    assert_not_invalidated_by_build(&mut t);
}
