//! Port of `RepoFileFunctionTest.defaultVisibility`
//! (`src/test/java/com/google/devtools/build/lib/skyframe/RepoFileFunctionTest.java`, a
//! `BuildViewTestCase`): the one method not in `repo_file_function_test.rs` next to this file.

use blaze_cmdline::label::Label;

use crate::testing::BuildViewTestCase;

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepoFileFunctionTest.java:33 RepoFileFunctionTest.defaultVisibility
#[test]
fn default_visibility() {
    let mut t = BuildViewTestCase::new();
    t.scratch
        .overwrite_file("REPO.bazel", &["repo(default_visibility=['//some:thing'])"]);
    t.scratch
        .overwrite_file("p/BUILD", &["filegroup(name = 't')"]);
    t.invalidate_packages();
    let target = t.get_target("//p:t").expect("the target //p:t");
    assert_eq!(
        target.get_visibility().get_declared_labels(),
        vec![Label::parse_canonical("//some:thing").expect("a canonical label")]
    );
}
