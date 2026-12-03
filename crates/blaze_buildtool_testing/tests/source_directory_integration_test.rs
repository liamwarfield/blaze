//! Port of `SourceDirectoryIntegrationTest`
//! (src/test/java/com/google/devtools/build/lib/skyframe/SourceDirectoryIntegrationTest.java):
//! source directories as inputs of actions.
//!
//! Ported so far: the two cases of `--incompatible_check_external_repo_source_dir_package_boundary`
//! (read by `RecursiveFilesystemTraversalFunction`, blaze_sky_exec). The class's other cases are
//! ignored below, names kept.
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
    // assertContainsEvent(events.collector(), GENRULE_EVENT): the collector also keeps FINISH
    // events (additionalEventsToCollect), so any kind matches.
    assert!(
        t.events()
            .iter()
            .any(|e| e.get_message().contains("Executing genrule //foo:foo")),
        "no event \"Executing genrule //foo:foo\""
    );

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

macro_rules! not_ported {
    ($($name:ident),* $(,)?) => {
        $(
            #[test]
            #[ignore = "not ported yet: only the external-repository package boundary cases are"]
            fn $name() {}
        )*
    };
}

// The class's other cases (Java names in snake_case).
not_ported!(
    nothing_modified_does_not_invalidate_action,
    touched_does_not_invalidate_action,
    top_level_file_touched_does_not_invalidate_action,
    top_level_dir_touched_does_not_invalidate_action,
    nested_file_touched_does_not_invalidate_action,
    nested_dir_touched_does_not_invalidate_action,
    top_level_file_deleted_invalidates_action,
    nested_file_deleted_invalidates_action,
    top_level_file_modified_invalidates_action,
    nested_file_modified_invalidates_action,
    top_level_file_added_invalidates_action,
    nested_file_added_invalidates_action,
    empty_dir_added_invalidates_action,
    empty_dir_deleted_invalidates_action,
    empty_dir_replaced_with_empty_file_invalidates_action,
    file_added_to_empty_dir_invalidates_action,
    file_replaced_by_identical_symlink_does_not_invalidate_action,
    file_replaced_by_different_symlink_invalidates_action,
    empty_dir_replaced_with_different_symlink_invalidates_action,
    dangling_symlink_modified_invalidates_action,
    dangling_symlink_replaced_with_file_invalidates_action,
    crossing_package_boundary_fails,
    infinite_symlink_expansion_fails,
    crossing_repo_package_collision_does_not_fail,
);

// Java: @Ignore("TODO(#25834)") at the pin.
#[test]
#[ignore = "@Ignore(\"TODO(#25834)\") in Java at the pin"]
fn empty_dir_replaced_with_identical_symlink_does_not_invalidate_action() {}
