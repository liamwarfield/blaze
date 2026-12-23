//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/RecursivePkgFunctionTest.java`.
//!
//! Java's `BuildViewTestCase` is used here for its scratch workspace, `setPackageOptions` and
//! the executor's evaluator; the loading test case gives the same (Bazel's rules, the workspace
//! as the package root).

use std::sync::Arc;

use blaze_skyframe::{EvaluationResult, Evaluator, SkyKey, WalkableGraph};
use blaze_vfs::{Path, PathFragment, Root, RootedPath};
use indexmap::IndexSet;

use crate::ignored_subdirectories::IgnoredSubdirectories;
use crate::recursive_pkg::{RecursivePkgKey, RecursivePkgValue};
use crate::test_util::evaluate;
use crate::tests::package_loading_test_case::PackageLoadingTestCase;

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RecursivePkgFunctionTest.java:46 RecursivePkgFunctionTest.buildRecursivePkgKey
fn build_recursive_pkg_key(
    root: &Path,
    root_relative_path: &str,
    excluded_paths: &[&str],
) -> RecursivePkgKey {
    let rooted_path = RootedPath::to_rooted_path(
        Root::from_path(root.clone()),
        &PathFragment::create(root_relative_path),
    );
    // IgnoredSubdirectories.of(excludedPaths): prefixes only.
    let prefixes: IndexSet<PathFragment> = excluded_paths
        .iter()
        .map(|p| PathFragment::create(p))
        .collect();
    RecursivePkgKey::key(
        blaze_cmdline::repository_name::MAIN.clone(),
        rooted_path,
        IgnoredSubdirectories::of(prefixes, Vec::new()),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RecursivePkgFunctionTest.java:53 RecursivePkgFunctionTest.buildRecursivePkgValue
// Java: src/test/java/com/google/devtools/build/lib/skyframe/RecursivePkgFunctionTest.java:58 RecursivePkgFunctionTest.buildRecursivePkgValue
fn build_recursive_pkg_value(
    evaluator: &Evaluator,
    root: &Path,
    root_relative_path: &str,
    excluded_paths: &[&str],
) -> Arc<RecursivePkgValue> {
    let key = build_recursive_pkg_key(root, root_relative_path, excluded_paths);
    get_evaluation_result(evaluator, &key)
        .get(&key)
        .expect("the RecursivePkgValue")
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RecursivePkgFunctionTest.java:65 RecursivePkgFunctionTest.getEvaluationResult
fn get_evaluation_result(evaluator: &Evaluator, key: &RecursivePkgKey) -> EvaluationResult {
    let result = evaluate(
        evaluator,
        vec![SkyKey::new(key.clone())],
        /* keep_going= */ false,
        Arc::new(blaze_events::StoredEventHandler::new()),
    );
    // Preconditions.checkState(!evaluationResult.hasError())
    assert!(!result.has_error(), "IllegalStateException: {result:?}");
    result
}

// Java: src/test/java/com/google/devtools/build/skyframe/WalkableGraphUtils.java:32 WalkableGraphUtils.exists
fn exists(key: &RecursivePkgKey, graph: &dyn WalkableGraph) -> bool {
    let key = SkyKey::new(key.clone());
    graph.get_value(&key).is_some() || graph.get_exception(&key).is_some() || graph.is_cycle(&key)
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RecursivePkgFunctionTest.java:79 RecursivePkgFunctionTest.testStartingAtBuildFile
#[test]
fn test_starting_at_build_file() {
    let t = PackageLoadingTestCase::new();
    t.scratch_file("a/b/c/BUILD", &[]);
    let root_directory = t.setup.workspace().clone();
    let evaluator = t.setup.evaluator();
    let value = build_recursive_pkg_value(&evaluator, &root_directory, "a/b/c/BUILD", &[]);
    assert!(value.get_packages().is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RecursivePkgFunctionTest.java:87 RecursivePkgFunctionTest.testPackagesUnderMultipleRoots
#[test]
fn test_packages_under_multiple_roots() {
    // PackageLoader doesn't support --package_path.
    // (Java: initializeSkyframeExecutor(/* doPackageLoadingChecks= */ false); the harness here
    // runs no package loading checks.)
    let mut t = PackageLoadingTestCase::new();

    let root_directory = t.setup.workspace().clone();
    let root1 = root_directory.get_relative_str("root1");
    let root2 = root_directory.get_relative_str("root2");
    t.scratch_file("root1/WORKSPACE", &[]);
    t.scratch_file("root2/WORKSPACE", &[]);
    t.scratch_file("root1/a/BUILD", &[]);
    t.scratch_file("root2/a/b/BUILD", &[]);
    // setPackageOptions("--package_path=root1:root2")
    t.set_package_options(|o| o.package_path = vec!["root1".to_owned(), "root2".to_owned()]);
    let evaluator = t.setup.evaluator();

    let value_for_root1 = build_recursive_pkg_value(&evaluator, &root1, "a", &[]);
    // getPackages().getSingleton()
    assert_eq!(value_for_root1.get_packages(), &["a".to_owned()]);

    let value_for_root2 = build_recursive_pkg_value(&evaluator, &root2, "a", &[]);
    assert_eq!(value_for_root2.get_packages(), &["a/b".to_owned()]);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RecursivePkgFunctionTest.java:108 RecursivePkgFunctionTest.testSubdirectoryExclusion
#[test]
fn test_subdirectory_exclusion() {
    // Given a package "a" with two packages below it, "a/b" and "a/c",
    let t = PackageLoadingTestCase::new();
    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/b/BUILD", &[]);
    t.scratch_file("a/c/BUILD", &[]);
    let root_directory = t.setup.workspace().clone();
    let evaluator = t.setup.evaluator();

    // When the top package is evaluated for recursive package values, and "a/b" is excluded,
    let key = build_recursive_pkg_key(&root_directory, "a", &["a/b"]);
    let evaluation_result = get_evaluation_result(&evaluator, &key);
    let value = evaluation_result.get(&key).expect("the RecursivePkgValue");

    // Then the package corresponding to "a/b" is not present in the result,
    assert!(!value.get_packages().contains(&"a/b".to_owned()));

    // And the "a" package and "a/c" package are.
    assert!(value.get_packages().contains(&"a".to_owned()));
    assert!(value.get_packages().contains(&"a/c".to_owned()));

    // Also, the computation graph does not contain a cached value for "a/b".
    // (Java: evaluationResult.getWalkableGraph(); the walkable graph is the evaluator, see
    // EvaluationResult's PORT note.)
    let graph: &dyn WalkableGraph = &evaluator;
    assert!(!exists(
        &build_recursive_pkg_key(&root_directory, "a/b", &[]),
        graph
    ));

    // And the computation graph does contain a cached value for "a/c" with the empty set excluded,
    // because that key was evaluated.
    assert!(exists(
        &build_recursive_pkg_key(&root_directory, "a/c", &[]),
        graph
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RecursivePkgFunctionTest.java:146 RecursivePkgFunctionTest.testExcludedSubdirectoryGettingPassedDown
#[test]
fn test_excluded_subdirectory_getting_passed_down() {
    // Given a package "a" with two packages below a directory below it, "a/b/c" and "a/b/d",
    let t = PackageLoadingTestCase::new();
    t.scratch_file("a/BUILD", &[]);
    t.scratch_file("a/b/c/BUILD", &[]);
    t.scratch_file("a/b/d/BUILD", &[]);
    let root_directory = t.setup.workspace().clone();
    let evaluator = t.setup.evaluator();

    // When the top package is evaluated for recursive package values, and "a/b/c" is excluded,
    let excluded_paths = ["a/b/c"];
    let key = build_recursive_pkg_key(&root_directory, "a", &excluded_paths);
    let evaluation_result = get_evaluation_result(&evaluator, &key);
    let value = evaluation_result.get(&key).expect("the RecursivePkgValue");

    // Then the package corresponding to the excluded subdirectory is not present in the result,
    assert!(!value.get_packages().contains(&"a/b/c".to_owned()));

    // And the top package and other subsubdirectory package are.
    assert!(value.get_packages().contains(&"a".to_owned()));
    assert!(value.get_packages().contains(&"a/b/d".to_owned()));

    // Also, the computation graph contains a cached value for "a/b" with "a/b/c" excluded, because
    // "a/b/c" does live underneath "a/b".
    let graph: &dyn WalkableGraph = &evaluator;
    assert!(exists(
        &build_recursive_pkg_key(&root_directory, "a/b", &excluded_paths),
        graph
    ));
}
