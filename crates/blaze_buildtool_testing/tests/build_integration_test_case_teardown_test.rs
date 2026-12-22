//! The teardown of `BuildIntegrationTestCase`: `cleanUp` deletes the test root with
//! `testRoot.deleteTreesBelow()` (BuildIntegrationTestCase.java:440), which also empties
//! directories a build left read-only. Blaze's own test (no JUnit class at the pin checks the
//! teardown).
//!
//! Before (13:57-14:05 on 2026-12-13, root's count): the harness left its temporary root behind
//! whenever a build wrote a tree artifact, whose directory is read-only after the build
//! (`OutputPermissions.READONLY`); `TempDir`'s removal stopped at it without an error, and
//! /tmp ran out of inodes.

use std::os::unix::fs::PermissionsExt;

use blaze_buildtool_testing::BuildIntegrationTestCase;

/// A build writes a tree artifact (read-only afterwards); once the case is dropped its root is
/// gone.
#[test]
fn dropped_case_leaves_no_test_root_after_a_read_only_tree_artifact() {
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "tr/defs.bzl",
        &[
            "def _impl(ctx):",
            "    d = ctx.actions.declare_directory(ctx.label.name + \".d\")",
            "    ctx.actions.run_shell(",
            "        outputs = [d],",
            "        command = \"mkdir -p $1/sub && echo a > $1/sub/a\",",
            "        arguments = [d.path],",
            "    )",
            "    return [DefaultInfo(files = depset([d]))]",
            "",
            "tree = rule(_impl)",
        ],
    );
    t.write(
        "tr/BUILD",
        &["load(':defs.bzl', 'tree')", "", "tree(name = 't')"],
    );
    let result = t.build_target(&["//tr:t"]).clone();
    assert!(
        result.is_success(),
        "the build fails: {:?}",
        result.get_failure_detail().map(|d| &d.message)
    );
    let tree = t.get_output_path().join("k8-fastbuild/bin/tr/t.d");
    let mode = std::fs::metadata(&tree)
        .unwrap_or_else(|e| panic!("{}: {e}", tree.display()))
        .permissions()
        .mode();
    assert_eq!(
        mode & 0o222,
        0,
        "the tree artifact {} is read-only after the build (mode {mode:o})",
        tree.display()
    );
    let root = t
        .get_workspace()
        .parent()
        .expect("the workspace is below the test root")
        .to_path_buf();
    drop(t);
    assert!(
        !root.exists(),
        "the test root {} is left after the case is dropped",
        root.display()
    );
}
