//! Ports of the `TargetUtilsTest` cases that load BUILD files (the class under test,
//! `TargetUtils`, is blaze_packages' `target::target_utils`; its pure cases run there).
//!
//! Java: src/test/java/com/google/devtools/build/lib/packages/TargetUtilsTest.java (a
//! `PackageLoadingTestCase`).

use std::collections::BTreeMap;

use blaze_packages::target::target_utils;

use crate::tests::package_loading_test_case::PackageLoadingTestCase;

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|s| (*s).to_owned()).collect()
}

// Java: TargetUtilsTest.testFilterByTag
#[test]
fn test_filter_by_tag() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "tests/BUILD",
        &[
            "load(\"//test_defs:foo_binary.bzl\", \"foo_binary\")",
            "foo_binary(",
            "    name = \"tag1\",",
            "    srcs = [\"sh.sh\"],",
            "    tags = [\"tag1\"],",
            ")",
            "",
            "foo_binary(",
            "    name = \"tag2\",",
            "    srcs = [\"sh.sh\"],",
            "    tags = [\"tag2\"],",
            ")",
            "",
            "foo_binary(",
            "    name = \"tag1b\",",
            "    srcs = [\"sh.sh\"],",
            "    tags = [\"tag1\"],",
            ")",
        ],
    );
    let pkg = t.get_package_without_errors("tests");
    let tag1 = pkg.target("tag1");
    let tag2 = pkg.target("tag2");
    let tag1b = pkg.target("tag1b");

    let tag_filter = target_utils::tag_filter(&strings(&[]));
    assert!(tag_filter(tag1));
    assert!(tag_filter(tag2));
    assert!(tag_filter(tag1b));
    let tag_filter = target_utils::tag_filter(&strings(&["tag1", "tag2"]));
    assert!(tag_filter(tag1));
    assert!(tag_filter(tag2));
    assert!(tag_filter(tag1b));
    let tag_filter = target_utils::tag_filter(&strings(&["tag1"]));
    assert!(tag_filter(tag1));
    assert!(!tag_filter(tag2));
    assert!(tag_filter(tag1b));
    let tag_filter = target_utils::tag_filter(&strings(&["-tag2"]));
    assert!(tag_filter(tag1));
    assert!(!tag_filter(tag2));
    assert!(tag_filter(tag1b));
    // Applying same tag as positive and negative filter produces an empty
    // result because the negative filter is applied first and positive filter will
    // not match anything.
    let tag_filter = target_utils::tag_filter(&strings(&["tag2", "-tag2"]));
    assert!(!tag_filter(tag1));
    assert!(!tag_filter(tag2));
    assert!(!tag_filter(tag1b));
    let tag_filter = target_utils::tag_filter(&strings(&["tag2", "-tag1"]));
    assert!(!tag_filter(tag1));
    assert!(tag_filter(tag2));
    assert!(!tag_filter(tag1b));
}

// Java: TargetUtilsTest.testExecutionInfo
#[test]
fn test_execution_info() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file(
        "tests/BUILD",
        &[
            "load(\"//test_defs:foo_binary.bzl\", \"foo_binary\")",
            "foo_binary(",
            "    name = \"tag1\",",
            "    srcs = [\"sh.sh\"],",
            "    tags = [",
            "        \"no-cache\",",
            "        \"supports-workers\",",
            "    ],",
            ")",
            "",
            "foo_binary(",
            "    name = \"tag2\",",
            "    srcs = [\"sh.sh\"],",
            "    tags = [\"disable-local-prefetch\"],",
            ")",
            "",
            "foo_binary(",
            "    name = \"tag1b\",",
            "    srcs = [\"sh.sh\"],",
            "    tags = [",
            "        \"cpu:4\",",
            "        \"local\",",
            "    ],",
            ")",
        ],
    );
    let pkg = t.get_package_without_errors("tests");
    let exec_info = |name: &str| target_utils::get_execution_info(pkg.rule(name));
    let expect = |entries: &[&str]| -> BTreeMap<String, String> {
        entries
            .iter()
            .map(|k| ((*k).to_owned(), String::new()))
            .collect()
    };
    // containsExactly: the entries, in any order.
    assert_eq!(exec_info("tag1"), expect(&["supports-workers", "no-cache"]));
    assert_eq!(exec_info("tag2"), expect(&["disable-local-prefetch"]));
    assert_eq!(exec_info("tag1b"), expect(&["local", "cpu:4"]));
}
