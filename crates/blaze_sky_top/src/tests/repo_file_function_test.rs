//! Port of the analysis tests of
//! `src/test/java/com/google/devtools/build/lib/skyframe/RepoFileFunctionTest.java` (a
//! `BuildViewTestCase`). The tests that only load packages are in
//! `crates/blaze_sky_loading/src/tests/repo_file_function_test.rs`.

use blaze_packages::attribute::AttributeMap;
use blaze_packages::types::AttrValue;
use blaze_packages::types::type_::Type;

use crate::testing::BuildViewTestCase;
use crate::testing::fake_registry::create_module_key;

/// `getRuleContext(getConfiguredTarget(label)).attributes().get("deprecation", Type.STRING)`.
fn deprecation(t: &mut BuildViewTestCase, label: &str) -> Option<AttrValue> {
    let target = t
        .get_configured_target(label)
        .unwrap_or_else(|| panic!("the configured target {label}"));
    t.get_rule_context(&target)
        .attributes()
        .get("deprecation", Type::String)
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepoFileFunctionTest.java:43 RepoFileFunctionTest.repoFileInTheMainRepo
#[test]
fn repo_file_in_the_main_repo() {
    let mut t = BuildViewTestCase::new();
    t.scratch.overwrite_file(
        "REPO.bazel",
        &["repo(default_deprecation='EVERYTHING IS DEPRECATED')"],
    );
    t.scratch
        .overwrite_file("abc/def/BUILD", &["filegroup(name='what')"]);
    t.invalidate_packages();
    assert_eq!(
        deprecation(&mut t, "//abc/def:what"),
        Some(AttrValue::String("EVERYTHING IS DEPRECATED".to_string()))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepoFileFunctionTest.java:55 RepoFileFunctionTest.repoFileInAnExternalRepo
#[test]
fn repo_file_in_an_external_repo() {
    let mut t = BuildViewTestCase::new();
    t.scratch
        .overwrite_file("MODULE.bazel", &["bazel_dep(name='foo',version='1.0')"]);
    t.scratch
        .overwrite_file("abc/def/BUILD", &["filegroup(name='what')"]);
    t.registry().add_module(
        &create_module_key("foo", "1.0"),
        &["module(name='foo',version='1.0')"],
    );
    let module_file = |t: &BuildViewTestCase, path: &str| {
        t.module_root
            .get_relative(&blaze_vfs::PathFragment::create(path))
            .get_path_string()
            .to_string()
    };
    t.scratch.overwrite_file(
        &module_file(&t, "foo+1.0/REPO.bazel"),
        &["repo(default_deprecation='EVERYTHING IS DEPRECATED')"],
    );
    t.scratch.overwrite_file(
        &module_file(&t, "foo+1.0/abc/def/BUILD"),
        &["filegroup(name='what')"],
    );

    t.invalidate_packages();

    assert_eq!(deprecation(&mut t, "//abc/def:what"), None);
    assert_eq!(
        deprecation(&mut t, "@@foo+//abc/def:what"),
        Some(AttrValue::String("EVERYTHING IS DEPRECATED".to_string()))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RepoFileFunctionTest.java:98 RepoFileFunctionTest.featureMerger
#[test]
fn feature_merger() {
    let mut t = BuildViewTestCase::new();
    t.scratch
        .overwrite_file("REPO.bazel", &["repo(features=['a', 'b', 'c', '-d'])"]);
    t.scratch.overwrite_file(
        "abc/def/BUILD",
        &[
            "package(features = [",
            r#"    "-a","#,
            r#"    "-b","#,
            r#"    "d","#,
            "])",
            "",
            "filegroup(",
            r#"    name = "what","#,
            r#"    features = ["b"],"#,
            ")",
        ],
    );
    t.invalidate_packages();
    let target = t
        .get_configured_target("//abc/def:what")
        .expect("the configured target");
    let rule_context = t.get_rule_context(&target);
    // containsExactly (any order)
    let features: Vec<&str> = rule_context
        .get_features()
        .iter()
        .map(String::as_str)
        .collect();
    assert_eq!(features, ["b", "c", "d"]);
    let disabled: Vec<&str> = rule_context
        .get_disabled_features()
        .iter()
        .map(String::as_str)
        .collect();
    assert_eq!(disabled, ["a"]);
}
