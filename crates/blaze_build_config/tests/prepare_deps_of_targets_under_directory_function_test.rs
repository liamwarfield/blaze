//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java`
//! (a `BuildViewTestCase`), tests 1 to 4.
//!
//! `testInconsistentFileSystemExceptionFailsWithProperError` needs the test's own file system
//! (Java's `createFileSystem` override, a `DelegateFileSystem` that injects one stat), which
//! `BuildViewTestCase` has no seam for; it is ported on the loading harness, which has one:
//! `blaze_sky_loading` src/tests/prepare_deps_of_targets_under_directory_function_test.rs.

use blaze_cmdline::Label;
use blaze_cmdline::repository_name::MAIN;
use blaze_sky_loading::ignored_subdirectories::IgnoredSubdirectories;
use blaze_sky_loading::prepare_deps::{
    CollectPackagesUnderDirectoryKey, PrepareDepsOfTargetsUnderDirectoryKey,
};
use blaze_sky_loading::target_pattern_function::FilteringPolicy;
use blaze_sky_loading::transitive_traversal::TransitiveTraversalKey;
use blaze_sky_top::testing::build_view_test_case::BuildViewTestCase;
use blaze_skyframe::{EvaluationResult, SkyKey, WalkableGraph};
use blaze_vfs::{Path, PathFragment, Root, RootedPath};
use indexmap::IndexSet;

fn ignored(excluded_paths: &[&str]) -> IgnoredSubdirectories {
    // IgnoredSubdirectories.of(excludedPaths): prefixes only.
    let prefixes: IndexSet<PathFragment> = excluded_paths
        .iter()
        .map(|p| PathFragment::create(p))
        .collect();
    IgnoredSubdirectories::of(prefixes, Vec::new())
}

fn rooted(root: &Path, root_relative_path: &str) -> RootedPath {
    RootedPath::to_rooted_path(
        Root::from_path(root.clone()),
        &PathFragment::create(root_relative_path),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:80 PrepareDepsOfTargetsUnderDirectoryFunctionTest.createCollectPackagesKey
fn create_collect_packages_key(
    root: &Path,
    root_relative_path: &str,
    excluded_paths: &[&str],
) -> CollectPackagesUnderDirectoryKey {
    CollectPackagesUnderDirectoryKey::key(
        MAIN.clone(),
        rooted(root, root_relative_path),
        ignored(excluded_paths),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:87 PrepareDepsOfTargetsUnderDirectoryFunctionTest.createPrepDepsKey
// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:91 PrepareDepsOfTargetsUnderDirectoryFunctionTest.createPrepDepsKey
// (PrepareDepsOfTargetsUnderDirectoryValue.key without a policy is NO_FILTER,
// PrepareDepsOfTargetsUnderDirectoryValue.java:55.)
fn create_prep_deps_key(
    root: &Path,
    root_relative_path: &str,
    excluded_paths: &[&str],
) -> PrepareDepsOfTargetsUnderDirectoryKey {
    create_prep_deps_key_with_policy(
        root,
        root_relative_path,
        ignored(excluded_paths),
        FilteringPolicy::NoFilter,
    )
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:98 PrepareDepsOfTargetsUnderDirectoryFunctionTest.createPrepDepsKey
fn create_prep_deps_key_with_policy(
    root: &Path,
    root_relative_path: &str,
    excluded_paths: IgnoredSubdirectories,
    filtering_policy: FilteringPolicy,
) -> PrepareDepsOfTargetsUnderDirectoryKey {
    PrepareDepsOfTargetsUnderDirectoryKey::key(
        MAIN.clone(),
        rooted(root, root_relative_path),
        excluded_paths,
        filtering_policy,
    )
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:108 PrepareDepsOfTargetsUnderDirectoryFunctionTest.getAndCheckEvaluationResult
fn get_and_check_evaluation_result(t: &mut BuildViewTestCase, keys: &[SkyKey]) -> EvaluationResult {
    let evaluation_result = get_evaluation_result(t, keys);
    // assertThatEvaluationResult(evaluationResult).hasNoError()
    assert!(
        !evaluation_result.has_error(),
        "FAILED: hasNoError: {evaluation_result:?}"
    );
    evaluation_result
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:116 PrepareDepsOfTargetsUnderDirectoryFunctionTest.getEvaluationResult
fn get_evaluation_result(t: &mut BuildViewTestCase, keys: &[SkyKey]) -> EvaluationResult {
    t.evaluate(keys, /* keep_going= */ false)
}

// Java: src/test/java/com/google/devtools/build/skyframe/WalkableGraphUtils.java:32 WalkableGraphUtils.exists
fn exists(key: &SkyKey, graph: &dyn WalkableGraph) -> bool {
    graph.get_value(key).is_some() || graph.get_exception(key).is_some() || graph.is_cycle(key)
}

fn tt_key(package: &str, name: &str) -> SkyKey {
    // Label.create("@//a", "a")
    SkyKey::new(TransitiveTraversalKey::key(
        Label::parse_canonical_unchecked(&format!("{package}:{name}")),
    ))
}

/// The value of a COLLECT_PACKAGES_UNDER_DIRECTORY key in the graph.
fn collect_value(
    graph: &dyn WalkableGraph,
    key: &CollectPackagesUnderDirectoryKey,
) -> std::sync::Arc<blaze_sky_loading::prepare_deps::CollectPackagesUnderDirectoryValue> {
    graph
        .get_value(&SkyKey::new(key.clone()))
        .unwrap_or_else(|| panic!("NullPointerException: {key:?}"))
        .downcast()
        .unwrap_or_else(|_| panic!("ClassCastException: {key:?}"))
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:128 PrepareDepsOfTargetsUnderDirectoryFunctionTest.testTransitiveLoading
#[test]
fn test_transitive_loading() {
    let mut t = BuildViewTestCase::new();
    // Given a package "a" with a genrule "a" that depends on a target in package "b",
    create_packages(&t);

    // When package "a" is evaluated,
    let root_directory = t.root_directory.clone();
    let key = create_prep_deps_key(&root_directory, "a", &[]);
    get_and_check_evaluation_result(&mut t, &[SkyKey::new(key)]);
    // (Java: evaluationResult.getWalkableGraph(); the walkable graph is the evaluator, see
    // EvaluationResult's PORT note.)
    let evaluator = t.get_evaluator();
    let graph: &dyn WalkableGraph = &*evaluator;

    // Then the TransitiveTraversalValue for "@//a:a" is evaluated,
    let aa_key = tt_key("@//a", "a");
    assert!(exists(&aa_key, graph));

    // And that TransitiveTraversalValue depends on "@//b:b.txt".
    let deps_of_aa = graph.get_direct_deps(&aa_key);
    let b_txt_key = tt_key("@//b", "b.txt");
    assert!(deps_of_aa.contains(&b_txt_key), "{deps_of_aa:?}");

    // And the TransitiveTraversalValue for "b:b.txt" is evaluated.
    assert!(exists(&b_txt_key, graph));
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:152 PrepareDepsOfTargetsUnderDirectoryFunctionTest.testTargetFilterSensitivity
#[test]
fn test_target_filter_sensitivity() {
    let mut t = BuildViewTestCase::new();
    // Given a package "a" with a genrule "a" that depends on a target in package "b", and a test
    // rule "aTest",
    create_packages(&t);

    // When package "a" is evaluated under a test-only filtering policy,
    let root_directory = t.root_directory.clone();
    let key = create_prep_deps_key_with_policy(
        &root_directory,
        "a",
        IgnoredSubdirectories::empty(),
        FilteringPolicy::FilterTests,
    );
    get_and_check_evaluation_result(&mut t, &[SkyKey::new(key)]);
    let evaluator = t.get_evaluator();
    let graph: &dyn WalkableGraph = &*evaluator;

    // Then the TransitiveTraversalValue for "@//a:a" is not evaluated,
    let aa_key = tt_key("@//a", "a");
    assert!(!exists(&aa_key, graph));

    // But the TransitiveTraversalValue for "@//a:aTest" is.
    let aa_test_key = tt_key("@//a", "aTest");
    assert!(exists(&aa_test_key, graph));
}

/// Creates a package "a" with a genrule "a" that depends on a target in a created package "b",
/// and a test rule "aTest".
// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:180 PrepareDepsOfTargetsUnderDirectoryFunctionTest.createPackages
fn create_packages(t: &BuildViewTestCase) {
    t.scratch.file(
        "a/BUILD",
        &[
            "load('//test_defs:foo_test.bzl', 'foo_test')",
            "genrule(",
            "    name = \"a\",",
            "    srcs = [\"//b:b.txt\"],",
            "    outs = [\"a.out\"],",
            "    cmd = \"\",",
            ")",
            "",
            "foo_test(",
            "    name = \"aTest\",",
            "    size = \"small\",",
            "    srcs = [\"aTest.sh\"],",
            ")",
        ],
    );
    t.scratch.file("b/BUILD", &["exports_files(['b.txt'])"]);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:203 PrepareDepsOfTargetsUnderDirectoryFunctionTest.testSubdirectoryExclusion
#[test]
fn test_subdirectory_exclusion() {
    let mut t = BuildViewTestCase::new();
    // Given a package "a" with two packages below it, "a/b" and "a/c",
    t.scratch.file("a/BUILD", &[]);
    t.scratch.file("a/b/BUILD", &[]);
    t.scratch.file("a/c/BUILD", &[]);
    let root_directory = t.root_directory.clone();

    // When the top package is evaluated via PrepareDepsOfTargetsUnderDirectoryValue with "a/b"
    // excluded,
    let excluded_path_fragment = "a/b";
    let key = create_prep_deps_key(&root_directory, "a", &[excluded_path_fragment]);
    let collectkey = create_collect_packages_key(&root_directory, "a", &[excluded_path_fragment]);
    get_and_check_evaluation_result(&mut t, &[SkyKey::new(key), SkyKey::new(collectkey)]);
    let evaluator = t.get_evaluator();
    let graph: &dyn WalkableGraph = &*evaluator;
    let value = collect_value(
        graph,
        &create_collect_packages_key(&root_directory, "a", &[excluded_path_fragment]),
    );

    // Then the value reports that "a" is a package,
    assert!(value.is_directory_package());

    // And only the subdirectory corresponding to "a/c" is present in the result,
    let subdirs = value.get_subdirectory_transitively_contains_packages_or_errors();
    assert_eq!(subdirs.len(), 1, "IllegalArgumentException: {subdirs:?}");
    let (only_subdir, contains) = subdirs.get_index(0).expect("one entry");
    assert_eq!(
        only_subdir.get_root_relative_path(),
        &PathFragment::create("a/c")
    );

    // And the "a/c" subdirectory reports a package under it.
    assert!(*contains);

    // Also, the computation graph does not contain a cached value for "a/b".
    assert!(!exists(
        &SkyKey::new(create_prep_deps_key(
            &root_directory,
            excluded_path_fragment,
            &[]
        )),
        graph
    ));

    // And the computation graph does contain a cached value for "a/c" with the empty set excluded,
    // because that key was evaluated.
    assert!(exists(
        &SkyKey::new(create_prep_deps_key(&root_directory, "a/c", &[])),
        graph
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:258 PrepareDepsOfTargetsUnderDirectoryFunctionTest.testExcludedSubdirectoryGettingPassedDown
#[test]
fn test_excluded_subdirectory_getting_passed_down() {
    let mut t = BuildViewTestCase::new();
    // Given a package "a", and a package below it in "a/b/c", and a non-BUILD file below it in
    // "a/b/d",
    t.scratch.file("a/BUILD", &[]);
    t.scratch.file("a/b/c/BUILD", &[]);
    t.scratch.file("a/b/d/helloworld", &[]);
    let root_directory = t.root_directory.clone();

    // When the top package is evaluated for recursive package values, and "a/b/c" is excluded,
    let excluded_paths = ["a/b/c"];
    let key = create_prep_deps_key(&root_directory, "a", &excluded_paths);
    let collect_key = create_collect_packages_key(&root_directory, "a", &excluded_paths);
    get_and_check_evaluation_result(&mut t, &[SkyKey::new(key), SkyKey::new(collect_key)]);
    let evaluator = t.get_evaluator();
    let graph: &dyn WalkableGraph = &*evaluator;
    let value = collect_value(
        graph,
        &create_collect_packages_key(&root_directory, "a", &excluded_paths),
    );

    // Then the value reports that "a" is a package,
    assert!(value.is_directory_package());

    // And the subdirectory corresponding to "a/b" is present in the result,
    let subdirs = value.get_subdirectory_transitively_contains_packages_or_errors();
    assert_eq!(subdirs.len(), 1, "IllegalArgumentException: {subdirs:?}");
    let (only_subdir, contains) = subdirs.get_index(0).expect("one entry");
    assert_eq!(
        only_subdir.get_root_relative_path(),
        &PathFragment::create("a/b")
    );

    // And the "a/b" subdirectory does not report a package under it (because it got excluded).
    assert!(!*contains);

    // Also, the computation graph contains a cached value for "a/b" with "a/b/c" excluded, because
    // "a/b/c" does live underneath "a/b".
    let ab_key = create_collect_packages_key(&root_directory, "a/b", &excluded_paths);
    assert!(exists(&SkyKey::new(ab_key.clone()), graph));
    let ab_value = collect_value(graph, &ab_key);

    // And that value says that "a/b" is not a package,
    assert!(!ab_value.is_directory_package());

    // And only the subdirectory "a/b/d" is present in that value,
    let ab_subdirs = ab_value.get_subdirectory_transitively_contains_packages_or_errors();
    assert_eq!(
        ab_subdirs.len(),
        1,
        "IllegalArgumentException: {ab_subdirs:?}"
    );
    let (abd, abd_contains) = ab_subdirs.get_index(0).expect("one entry");
    assert_eq!(abd.get_root_relative_path(), &PathFragment::create("a/b/d"));

    // And no package is under "a/b/d".
    assert!(!*abd_contains);
}
