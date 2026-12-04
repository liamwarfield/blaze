//! Port of src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java
//! on the in-process multi-command fixture (`BuildIntegrationTestCase`).
//!
//! PORT: Java's test drives one `SequencedSkyframeExecutor` directly. Blaze builds an executor per
//! command and keeps the graph between commands (blaze_sky_top `incremental`), so:
//! - `sync(labels)` (`TransitivePackageLoader.preloadTransitiveTargets`, loading only) is a
//!   `query 'deps(...)'` command with `--lockfile_mode=off`, which loads the same targets and
//!   writes no file (Java's sync runs no command, so no lockfile is written);
//! - `invalidateFilesUnderPathForTesting` followed by `sync` is the next command, whose sync
//!   checks the files of the kept graph;
//! - `skyframeExecutor.getEvaluator()` is the kept graph (`get_kept_evaluator`);
//! - the fixture's main module cannot load `@rules_python`, so the tests' `py_binary` targets are
//!   `filegroup`s with the same sources and globs (the assertions are about file and directory
//!   nodes, not the rule).
//!
//! Not ported yet (each needs the executor's own methods or a mock action graph that the
//! fixture does not offer): testClearAnalysisCache, the four sync_* tests,
//! testSetDeletedPackages, testDependencyOnPotentialSubpackages,
//! testSkyframePackageManagerGetBuildFileForPackage, testPackageFunctionHandlesExceptionFromDependencies,
//! testInterruptLoadedTarget, testNoActionConflictWithInvalidatedTarget,
//! testGetPackageUsesListener, the shared-action tests, interruptDoesntSuppressErrorOutput,
//! noEventStorageForNonIncrementalBuild, analysisEventsNotStoredInExecution, the catastrophe and
//! keep-going exit code tests, inputDiscoveryMessageDoesntLinger, rewindingPrerequisites.

use std::collections::HashMap;
use std::sync::Arc;

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_sky_loading::directory_listing::DirectoryListingStateKey;
use blaze_sky_loading::file_state::FileStateKey;
use blaze_sky_loading::filesystem_value_checker::{
    FilesystemValueChecker, create_basic_filesystem_dirtiness_checker,
};
use blaze_skyframe::{SkyKey, SkyValue};
use blaze_util::io::timestamp_granularity_monitor::TimestampGranularityMonitor;
use blaze_vfs::{FileSystemExt, PathFragment, Root, RootedPath};

/// `BlazeClock.instance()`.
struct SystemClock;

impl blaze_util::profiler::Clock for SystemClock {
    fn current_time_millis(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    }
    fn nano_time(&self) -> i64 {
        self.current_time_millis() * 1_000_000
    }
}

/// `rootDirectory`: the workspace on the runtime's file system (paths compare by file system).
fn root_directory(t: &BuildIntegrationTestCase) -> Root {
    let fs = t.get_runtime().get_file_system();
    Root::from_path(fs.get_path(t.get_workspace().to_str().unwrap()))
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:672 SequencedSkyframeExecutorTest.dirtyValues
fn dirty_values(t: &BuildIntegrationTestCase) -> Vec<SkyKey> {
    let evaluator = t.get_kept_evaluator().expect("a kept graph");
    let values: HashMap<SkyKey, SkyValue> = evaluator.get_values();
    let diff = FilesystemValueChecker::new(
        Some(Arc::new(TimestampGranularityMonitor::new(Arc::new(
            SystemClock,
        )))),
        /* num_threads= */ 20,
    )
    .get_dirty_keys(&values, &create_basic_filesystem_dirtiness_checker());
    diff.changed_keys_without_new_values()
        .iter()
        .cloned()
        .chain(diff.changed_keys_with_new_values().keys().cloned())
        .collect()
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:688 SequencedSkyframeExecutorTest.sync
fn sync(t: &mut BuildIntegrationTestCase, labels: &[&str]) {
    let expression = labels
        .iter()
        .map(|l| format!("deps({l})"))
        .collect::<Vec<_>>()
        .join(" + ");
    // `dispatch` with the fixture's options that `query` accepts (package, loading, repository
    // and UI options): the others are build options, which `query` rejects.
    let mut args: Vec<String> = vec!["query".to_owned()];
    args.extend(
        t.get_options()
            .iter()
            .filter(|o| {
                [
                    "--default_visibility=",
                    "--incompatible_autoload_externally=",
                    "--repository_cache=",
                    "--color=",
                    "--curses=",
                ]
                .iter()
                .any(|p| o.starts_with(p))
            })
            .cloned(),
    );
    // Java's `sync` runs no command, so nothing writes MODULE.bazel.lock (a command's
    // `BazelLockFileModule.afterCommand` would, and its file node would then be dirty).
    args.push("--lockfile_mode=off".to_owned());
    args.push(expression);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = t.dispatch(&args);
    assert!(result.is_success(), "{}", t.out_err().err_as_latin1());
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:256 SequencedSkyframeExecutorTest.testChangeFile
#[test]
fn test_change_file() {
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "python/hello/BUILD",
        &["filegroup(name = 'hello', srcs = ['hello.py'])"],
    );
    // A dummy file that is never changed.
    t.write(
        "misc/BUILD",
        &["filegroup(name = 'misc', srcs = ['hello.sh'])"],
    );

    sync(&mut t, &["//python/hello:hello", "//misc:misc"]);

    // No changes yet.
    assert_eq!(dirty_values(&t), Vec::<SkyKey>::new());

    // Make a change.
    std::thread::sleep(std::time::Duration::from_millis(10));
    t.write(
        "python/hello/BUILD",
        &["filegroup(name = 'hello', srcs = ['something_else.py'])"],
    );
    assert_eq!(
        dirty_values(&t),
        vec![SkyKey::new(FileStateKey::key(RootedPath::to_rooted_path(
            root_directory(&t),
            &PathFragment::create("python/hello/BUILD"),
        )))]
    );

    // The method will continue returning the value until we invalidate it and re-evaluate.
    assert_eq!(dirty_values(&t).len(), 1);
    sync(&mut t, &["//python/hello:hello"]);
    assert_eq!(dirty_values(&t), Vec::<SkyKey>::new());
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:317 SequencedSkyframeExecutorTest.testChangeDirectory
#[test]
fn test_change_directory() {
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "python/hello/BUILD",
        &["filegroup(name = 'hello', srcs = ['hello.py'], data = glob(['*.txt']))"],
    );
    t.write("python/hello/foo.txt", &["foo"]);
    // A dummy directory that is not changed.
    t.write(
        "misc/BUILD",
        &["filegroup(name = 'misc', srcs = ['other.py'], data = glob(['*.txt'], allow_empty = True))"],
    );

    sync(&mut t, &["//python/hello:hello", "//misc:misc"]);

    // No changes yet.
    assert_eq!(dirty_values(&t), Vec::<SkyKey>::new());

    // Make a change.
    t.write("python/hello/bar.txt", &["bar"]);
    assert_eq!(
        dirty_values(&t),
        vec![SkyKey::new(DirectoryListingStateKey::key(
            RootedPath::to_rooted_path(root_directory(&t), &PathFragment::create("python/hello"))
        ))]
    );

    // The method will continue returning the value until we invalidate it and re-evaluate.
    assert_eq!(dirty_values(&t).len(), 1);
    sync(&mut t, &["//python/hello:hello"]);
    assert_eq!(dirty_values(&t), Vec::<SkyKey>::new());
}

// Regression for b/13328517. clearAnalysisCache() method is call when --discard_analysis_cache
// is used. This saves about 10% of the memory during execution.
// PORT: Java gets the configured target with `getConfiguredTargetForTesting` and clears the
// executor's graph; here a `cquery` analyzes it on the kept graph, whose value is read
// and cleared with the free function behind `SkyframeExecutor::clear_analysis_cache`.
// `GcFinalization.awaitClear(ref)` is the weak reference of the `Arc` inside the configured
// target becoming dead.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:297 SequencedSkyframeExecutorTest.testClearAnalysisCache
#[test]
fn test_clear_analysis_cache() {
    use blaze_analysis::configured_target::ConfiguredTarget;
    use blaze_analysis::configured_target_value::ConfiguredTargetValue;
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "discard/BUILD",
        &["genrule(name='x', srcs=['input'], outs=['out'], cmd='false')"],
    );
    t.write("discard/input", &["foo"]);
    // `cquery` analyzes without a build result listener (the fixture keeps the last build's,
    // which would hold the analyzed target).
    let analyzed = t.run_command("cquery", &["//discard:x"]).is_success();
    assert!(analyzed, "{}", t.out_err().err_as_latin1());

    let evaluator = t.get_kept_evaluator().expect("a kept graph");
    let reference = {
        let mut found = None;
        for (key, value) in evaluator.get_done_values() {
            if key.function_name().0 != "CONFIGURED_TARGET" {
                continue;
            }
            let Some(ct_value) = value.downcast_ref::<ConfiguredTargetValue>() else {
                continue;
            };
            let configured_target = ct_value.get_configured_target();
            if configured_target.get_label().to_string() == "//discard:x"
                && let ConfiguredTarget::Rule(rule) = &configured_target
            {
                found = Some(std::sync::Arc::downgrade(rule));
            }
        }
        found.expect("the configured target of //discard:x")
    };
    assert!(reference.upgrade().is_some());
    // Allow all values to be cleared by passing in empty set of top-level values, since we're
    // not actually building.
    blaze_sky_top::skyframe_executor::clear_analysis_cache(&evaluator, &[], &[], true);
    let cleared_values = evaluator
        .get_done_values()
        .values()
        .filter(|v| {
            v.downcast_ref::<ConfiguredTargetValue>()
                .is_some_and(|v| v.is_cleared())
        })
        .count();
    // The fixture keeps the last command's `BuildResultListener` (Java's test has none: it
    // analyzes without a command), which holds the analyzed target; the next command replaces
    // it. `version` neither analyzes nor touches the graph (which this test must not hold while
    // a command runs).
    drop(evaluator);
    t.dispatch(&["version"]);
    assert!(
        reference.upgrade().is_none(),
        "the configured target is still alive: {} strong references ({cleared_values} cleared \
         values)",
        reference.strong_count()
    );
}
