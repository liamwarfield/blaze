//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java`,
//! the test that needs its own file system (Java's `createFileSystem` override). Tests 1 to 4
//! are in `blaze_build_config` tests/prepare_deps_of_targets_under_directory_function_test.rs
//! (on `BuildViewTestCase`, which has no file system seam); this one runs on the loading
//! harness, whose scratch takes a file system wrapper.

use std::collections::HashMap;
use std::sync::Arc;

use blaze_skyframe::SkyKey;
use blaze_vfs::{FileStatus, PathFragment, Root, RootedPath};
use indexmap::IndexSet;
use parking_lot::Mutex;

use crate::ignored_subdirectories::IgnoredSubdirectories;
use crate::prepare_deps::PrepareDepsOfTargetsUnderDirectoryKey;
use crate::recursive_pkg::ProcessPackageDirectoryException;
use crate::target_pattern_function::FilteringPolicy;
use crate::test_util::{Scratch, evaluate};
use crate::tests::package_loading_test_case::PackageLoadingTestCase;

/// Java's `injectedStats`: path string to the stat answered once for it.
type InjectedStats = Arc<Mutex<HashMap<String, FileStatus>>>;

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:62 PrepareDepsOfTargetsUnderDirectoryFunctionTest.createFileSystem
// PORT: Java overrides `statIfFound` only; the hook here answers every stat-based call
// (FaultInjectingFileSystem's `stat` hook), and, as in Java, an injected stat is used once.
// The delegate is an in-memory file system, as Java's (`super.createFileSystem()` of
// BuildViewTestCase): the inconsistency the test expects comes from its `getFastDigest` on a
// directory (InMemoryFileSystem.java:631, EISDIR at :638), which the Unix file system does not
// raise.
fn create_test_case(injected_stats: &InjectedStats) -> PackageLoadingTestCase {
    let hook = injected_stats.clone();
    let memory: blaze_vfs::FileSystemRef = Arc::new(
        blaze_vfs::in_memory_fs::InMemoryFileSystem::new(blaze_vfs::DigestHashFunction::Sha256),
    );
    let scratch = Scratch::in_memory(blaze_vfs::testing::FaultInjectingFileSystem::new(
        memory,
        blaze_vfs::testing::Hooks {
            stat: Some(Box::new(move |path, _follow| {
                hook.lock().remove(path).map(Ok)
            })),
            ..Default::default()
        },
    ));
    PackageLoadingTestCase::with_scratch(scratch)
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:76 PrepareDepsOfTargetsUnderDirectoryFunctionTest.checkNoInjectedStatsLeft
fn check_no_injected_stats_left(injected_stats: &InjectedStats) {
    assert!(
        injected_stats.lock().is_empty(),
        "FAILED: injected stats left: {:?}",
        injected_stats.lock().keys().collect::<Vec<_>>()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:87 PrepareDepsOfTargetsUnderDirectoryFunctionTest.createPrepDepsKey
// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:91 PrepareDepsOfTargetsUnderDirectoryFunctionTest.createPrepDepsKey
fn create_prep_deps_key(
    root: &blaze_vfs::Path,
    root_relative_path: &str,
) -> PrepareDepsOfTargetsUnderDirectoryKey {
    let rooted_path = RootedPath::to_rooted_path(
        Root::from_path(root.clone()),
        &PathFragment::create(root_relative_path),
    );
    PrepareDepsOfTargetsUnderDirectoryKey::key(
        blaze_cmdline::repository_name::MAIN.clone(),
        rooted_path,
        IgnoredSubdirectories::of(IndexSet::new(), Vec::new()),
        FilteringPolicy::NoFilter,
    )
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/PrepareDepsOfTargetsUnderDirectoryFunctionTest.java:315 PrepareDepsOfTargetsUnderDirectoryFunctionTest.testInconsistentFileSystemExceptionFailsWithProperError
#[test]
fn test_inconsistent_file_system_exception_fails_with_proper_error() {
    let injected_stats: InjectedStats = Arc::default();
    let t = create_test_case(&injected_stats);
    t.scratch_file("a/b/BUILD", &["sh_library(name='b')"]);
    let build_file = t.setup.workspace().get_relative_str("a/b/BUILD");
    let root_directory = t.setup.workspace().clone();
    let key = create_prep_deps_key(&root_directory, "a");
    // Inject a "file" stat for "a/b" directory to trigger a InconsistentFilesystemException.
    let build_file_stat = build_file.stat().expect("stat of a/b/BUILD");
    injected_stats.lock().insert(
        build_file
            .get_parent_directory()
            .expect("a/b")
            .get_path_string()
            .to_owned(),
        build_file_stat,
    );

    // getEvaluationResult(key): keepGoing false.
    let evaluator = t.setup.evaluator();
    let evaluation_result = evaluate(
        &evaluator,
        vec![SkyKey::new(key.clone())],
        /* keep_going= */ false,
        Arc::new(blaze_events::StoredEventHandler::new()),
    );

    let e = evaluation_result
        .get_error(&SkyKey::new(key))
        .and_then(|error| error.get_exception())
        .unwrap_or_else(|| panic!("FAILED: no exception: {evaluation_result:?}"));
    let ppde = e
        .downcast_ref::<ProcessPackageDirectoryException>()
        .unwrap_or_else(|| panic!("FAILED: not a ProcessPackageDirectoryException: {e:?}"));
    // hasCauseThat().isInstanceOf(InconsistentFilesystemException.class)
    assert!(
        ppde.get_cause().is_inconsistent_filesystem(),
        "FAILED: the cause is not an InconsistentFilesystemException: {:?}",
        ppde.get_cause()
    );

    check_no_injected_stats_left(&injected_stats);
}
