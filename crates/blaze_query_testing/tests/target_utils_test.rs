//! The tests of Java's `TargetUtilsTest` and `TestTargetUtilsTest` that load BUILD files
//! (`PackageLoadingTestCase`). Blaze's `PackageLoadingTestCase` is private to blaze_sky_loading,
//! so they run on the `BuildViewTestCase` harness, which gives the same `scratch` and `getTarget`
//! over the same mock client (`//test_defs:foo_binary.bzl`, `//test_defs:foo_test.bzl`). The
//! tests that need no BUILD file stay in `crates/blaze_packages/src/target/target_utils.rs`.

use std::collections::{BTreeMap, BTreeSet};

use blaze_optdefs::common::test_size::TestSize;
use blaze_packages::target::Target;
use blaze_packages::target::target_utils::{get_execution_info, tag_filter};
use blaze_sky_top::target_pattern_phase::test_size_filter;
use blaze_sky_top::testing::build_view_test_case::BuildViewTestCase;

fn get_target(t: &mut BuildViewTestCase, label: &str) -> Target {
    t.get_target(label)
        .unwrap_or_else(|e| panic!("getTarget({label}) failed: {e:?}"))
}

fn tags(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

/// `TargetUtils.getExecutionInfo((Rule) target)`.
fn execution_info(target: &Target) -> BTreeMap<String, String> {
    get_execution_info(
        target
            .as_rule()
            .unwrap_or_else(|| panic!("ClassCastException: not a Rule")),
    )
}

/// `containsExactly(k1, v1, k2, v2, ...)`.
fn map(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
    entries
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:42 TargetUtilsTest.testFilterByTag
#[test]
fn test_filter_by_tag() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "tests/BUILD",
        &[r#"load("//test_defs:foo_binary.bzl", "foo_binary")
foo_binary(
    name = "tag1",
    srcs = ["sh.sh"],
    tags = ["tag1"],
)

foo_binary(
    name = "tag2",
    srcs = ["sh.sh"],
    tags = ["tag2"],
)

foo_binary(
    name = "tag1b",
    srcs = ["sh.sh"],
    tags = ["tag1"],
)
"#],
    );

    let tag1 = get_target(&mut t, "//tests:tag1");
    let tag2 = get_target(&mut t, "//tests:tag2");
    let tag1b = get_target(&mut t, "//tests:tag1b");

    let filter = tag_filter(&tags(&[]));
    assert!(filter(&tag1));
    assert!(filter(&tag2));
    assert!(filter(&tag1b));
    let filter = tag_filter(&tags(&["tag1", "tag2"]));
    assert!(filter(&tag1));
    assert!(filter(&tag2));
    assert!(filter(&tag1b));
    let filter = tag_filter(&tags(&["tag1"]));
    assert!(filter(&tag1));
    assert!(!filter(&tag2));
    assert!(filter(&tag1b));
    let filter = tag_filter(&tags(&["-tag2"]));
    assert!(filter(&tag1));
    assert!(!filter(&tag2));
    assert!(filter(&tag1b));
    // Applying same tag as positive and negative filter produces an empty
    // result because the negative filter is applied first and positive filter will
    // not match anything.
    let filter = tag_filter(&tags(&["tag2", "-tag2"]));
    assert!(!filter(&tag1));
    assert!(!filter(&tag2));
    assert!(!filter(&tag1b));
    let filter = tag_filter(&tags(&["tag2", "-tag1"]));
    assert!(!filter(&tag1));
    assert!(filter(&tag2));
    assert!(!filter(&tag1b));
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java:100 TargetUtilsTest.testExecutionInfo
#[test]
fn test_execution_info() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "tests/BUILD",
        &[r#"load("//test_defs:foo_binary.bzl", "foo_binary")
foo_binary(
    name = "tag1",
    srcs = ["sh.sh"],
    tags = [
        "no-cache",
        "supports-workers",
    ],
)

foo_binary(
    name = "tag2",
    srcs = ["sh.sh"],
    tags = ["disable-local-prefetch"],
)

foo_binary(
    name = "tag1b",
    srcs = ["sh.sh"],
    tags = [
        "cpu:4",
        "local",
    ],
)
"#],
    );

    let tag1 = get_target(&mut t, "//tests:tag1");
    let tag2 = get_target(&mut t, "//tests:tag2");
    let tag1b = get_target(&mut t, "//tests:tag1b");

    assert_eq!(
        execution_info(&tag1),
        map(&[("supports-workers", ""), ("no-cache", "")])
    );
    assert_eq!(
        execution_info(&tag2),
        map(&[("disable-local-prefetch", "")])
    );
    assert_eq!(execution_info(&tag1b), map(&[("local", ""), ("cpu:4", "")]));
}

/// `createTargets()` (`@Before` of TestTargetUtilsTest): the harness and `test1`, `test2`,
/// `test1b`, `suite`.
// Java: src/test/java/com/google/devtools/build/lib/packages/TestTargetUtilsTest.java:52 TestTargetUtilsTest.createTargets
fn create_targets() -> (BuildViewTestCase, Target, Target, Target, Target) {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "tests/BUILD",
        &[r#"load('//test_defs:foo_binary.bzl', 'foo_binary')
load('//test_defs:foo_test.bzl', 'foo_test')
foo_test(
    name = "small_test_1",
    size = "small",
    srcs = ["small_test_1.sh"],
    data = [":xUnit"],
    tags = ["tag1"],
)

foo_test(
    name = "small_test_2",
    size = "small",
    srcs = ["small_test_2.sh"],
    data = ["//testing/shbase:googletest.sh"],
    tags = ["tag2"],
)

foo_test(
    name = "large_test_1",
    size = "large",
    srcs = ["large_test_1.sh"],
    data = [
        ":xUnit",
        "//testing/shbase:googletest.sh",
    ],
    tags = ["tag1"],
)

foo_binary(
    name = "notest",
    srcs = ["notest.sh"],
)

filegroup(name = "xUnit")

test_suite(
    name = "smallTests",
    tags = ["small"],
)
"#],
    );

    let test1 = get_target(&mut t, "//tests:small_test_1");
    let test2 = get_target(&mut t, "//tests:small_test_2");
    let test1b = get_target(&mut t, "//tests:large_test_1");
    let suite = get_target(&mut t, "//tests:smallTests");
    (t, test1, test2, test1b, suite)
}

// Java: src/test/java/com/google/devtools/build/lib/packages/TestTargetUtilsTest.java:105 TestTargetUtilsTest.testFilterBySize
#[test]
fn test_filter_by_size() {
    let (_t, test1, test2, test1b, _suite) = create_targets();
    let sizes = BTreeSet::from([TestSize::SMALL, TestSize::LARGE]);
    let size_filter = test_size_filter(&sizes);
    assert!(size_filter(&test1));
    assert!(size_filter(&test2));
    assert!(size_filter(&test1b));
    let sizes = BTreeSet::from([TestSize::SMALL]);
    let size_filter = test_size_filter(&sizes);
    assert!(size_filter(&test1));
    assert!(size_filter(&test2));
    assert!(!size_filter(&test1b));
}
