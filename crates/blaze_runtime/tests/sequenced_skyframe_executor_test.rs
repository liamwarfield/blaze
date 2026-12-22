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
//!   nodes, not the rule); likewise `cc_library` (only the packages' existence is checked);
//! - `skyframeExecutor.getPackageManager()` and `setDeletedPackages` are the server's
//!   (`SkyframeIncrementalState`), between commands; its package manager exists once a command
//!   has run, so those tests first run one on a package they do not otherwise use.
//!
//! The other Java tests are placeholders at the end of the file, each ignored with what it
//! needs (the executor's own methods or a mock action graph that the fixture does not offer).

use std::collections::HashMap;
use std::sync::Arc;

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_cmdline::PackageIdentifier;
use blaze_events::{EventCollector, EventKind, ExtendedEventHandler, Reporter, StoredEventHandler};
use blaze_sky_loading::directory_listing::DirectoryListingStateKey;
use blaze_sky_loading::file_state::FileStateKey;
use blaze_sky_loading::filesystem_value_checker::{
    FilesystemValueChecker, create_basic_filesystem_dirtiness_checker,
};
use blaze_sky_loading::package_manager::{
    CachingPackageLocator, NoSuchPackageOrInterrupted, SkyframePackageManager,
};
use blaze_skyframe::{SkyKey, SkyValue};
use blaze_util::io::timestamp_granularity_monitor::TimestampGranularityMonitor;
use blaze_vfs::{FileSystemExt, ModifiedFileSet, PathFragment, Root, RootedPath};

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
    // and UI options, the override of `@bazel_tools` among them): the others are build options,
    // which `query` rejects.
    let mut args: Vec<String> = vec!["query".to_owned()];
    args.extend(
        t.get_options()
            .iter()
            .filter(|o| {
                [
                    "--default_visibility=",
                    "--incompatible_autoload_externally=",
                    "--repository_cache=",
                    "--override_repository=",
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

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:359 SequencedSkyframeExecutorTest.sync_onlyExternalFileChanged_reportsAffectedFile
#[test]
#[ignore = "needs SequencedSkyframeExecutor's diff seams on one executor: initializeSkyframeExecutor with a DiffAwareness.Factory list, injectable().inject, externalFilesHelper.getAndNoteFileType, handleDiffsForTesting and getDifferencerForTesting().getDiff (blaze_sky_top has none of them)"]
fn sync_only_external_file_changed_reports_affected_file() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:381 SequencedSkyframeExecutorTest.sync_nothingChangedWithExternalFile_reportsNoExternalKeysInDiff
#[test]
#[ignore = "needs SequencedSkyframeExecutor's diff seams on one executor: initializeSkyframeExecutor with a DiffAwareness.Factory list, injectable().inject, externalFilesHelper.getAndNoteFileType, handleDiffsForTesting and getDifferencerForTesting().getDiff (blaze_sky_top has none of them)"]
fn sync_nothing_changed_with_external_file_reports_no_external_keys_in_diff() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:403 SequencedSkyframeExecutorTest.sync_onlyExternalListingChanged_reportsAffectedListing
#[test]
#[ignore = "needs SequencedSkyframeExecutor's diff seams on one executor: initializeSkyframeExecutor with a DiffAwareness.Factory list, injectable().inject, externalFilesHelper.getAndNoteFileType, handleDiffsForTesting and getDifferencerForTesting().getDiff (blaze_sky_top has none of them)"]
fn sync_only_external_listing_changed_reports_affected_listing() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:433 SequencedSkyframeExecutorTest.sync_nothingChangedWithExternalListing_reportsNoExternalKeysInDiff
#[test]
#[ignore = "needs SequencedSkyframeExecutor's diff seams on one executor: initializeSkyframeExecutor with a DiffAwareness.Factory list, injectable().inject, externalFilesHelper.getAndNoteFileType, handleDiffsForTesting and getDifferencerForTesting().getDiff (blaze_sky_top has none of them)"]
fn sync_nothing_changed_with_external_listing_reports_no_external_keys_in_diff() {}

/// `skyframeExecutor.getPackageManager()`: the package manager over the server's graph, which
/// exists once a command has run (see the module comment).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1590 SkyframeExecutor.getPackageManager
fn package_manager(t: &BuildIntegrationTestCase) -> Arc<SkyframePackageManager> {
    t.get_runtime()
        .get_workspace()
        .get_incremental_state()
        .get_package_manager()
        .expect("a command has run")
}

/// A first command, so that the server has a graph and a package manager.
fn first_command(t: &mut BuildIntegrationTestCase) {
    t.write("first/BUILD", &["filegroup(name = 'first')"]);
    sync(t, &["//first:first"]);
}

fn pkg(name: &str) -> PackageIdentifier {
    PackageIdentifier::create_in_main_repo_str(name)
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:492 SequencedSkyframeExecutorTest.testSetDeletedPackages
#[test]
fn test_set_deleted_packages() {
    let mut t = BuildIntegrationTestCase::new();
    first_command(&mut t);
    // NullEventHandler.INSTANCE: the events are not read.
    let event_handler: Arc<dyn ExtendedEventHandler> = Arc::new(StoredEventHandler::new());
    t.write(
        "foo/bar/BUILD",
        &["filegroup(name = 'bar', srcs = ['bar.h'])"],
    );
    t.write(
        "foo/baz/BUILD",
        &["filegroup(name = 'baz', srcs = ['baz.h'])"],
    );

    assert!(package_manager(&t).is_package(&event_handler, &pkg("foo/bar")));
    assert!(
        package_manager(&t)
            .get_build_file_for_package(&pkg("foo/bar"))
            .is_some()
    );
    assert!(package_manager(&t).is_package(&event_handler, &pkg("foo/baz")));
    assert!(
        package_manager(&t)
            .get_build_file_for_package(&pkg("foo/baz"))
            .is_some()
    );
    assert!(!package_manager(&t).is_package(&event_handler, &pkg("not/a/package")));
    assert!(
        package_manager(&t)
            .get_build_file_for_package(&pkg("not/a/package"))
            .is_none()
    );

    package_manager(&t)
        .get_package(event_handler.clone(), &pkg("foo/bar"))
        .expect("foo/bar");
    package_manager(&t)
        .get_package(event_handler.clone(), &pkg("foo/baz"))
        .expect("foo/baz");

    // non-existent package was incorrectly thought to exist
    assert!(matches!(
        package_manager(&t).get_package(event_handler.clone(), &pkg("not/a/package")),
        Err(NoSuchPackageOrInterrupted::NoSuchPackage(_))
    ));

    t.get_runtime()
        .get_workspace()
        .get_incremental_state()
        .set_deleted_packages([pkg("foo/bar")]);

    assert!(!package_manager(&t).is_package(&event_handler, &pkg("foo/bar")));
    assert!(
        package_manager(&t)
            .get_build_file_for_package(&pkg("foo/bar"))
            .is_none()
    );
    // deleted package was incorrectly thought to exist
    assert!(matches!(
        package_manager(&t).get_package(event_handler.clone(), &pkg("foo/bar")),
        Err(NoSuchPackageOrInterrupted::NoSuchPackage(_))
    ));
    assert!(package_manager(&t).is_package(&event_handler, &pkg("foo/baz")));
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:577 SequencedSkyframeExecutorTest.testDependencyOnPotentialSubpackages
#[test]
fn test_dependency_on_potential_subpackages() {
    let mut t = BuildIntegrationTestCase::new();
    first_command(&mut t);
    // NullEventHandler.INSTANCE: the events are not read.
    let event_handler: Arc<dyn ExtendedEventHandler> = Arc::new(StoredEventHandler::new());
    t.write(
        "x/BUILD",
        &[
            "filegroup(",
            "    name = \"x\",",
            "    srcs = [\"//x:y/z\"],",
            ")",
            "",
            "filegroup(name = \"y/z\")",
        ],
    );

    let pkg_before = package_manager(&t)
        .get_package(event_handler.clone(), &pkg("x"))
        .expect("x");
    assert!(!pkg_before.contains_errors());

    t.write("x/y/BUILD", &["filegroup(name = 'z')"]);
    let modified_files = ModifiedFileSet::builder()
        .modify(PathFragment::create("x"))
        .modify(PathFragment::create("x/y"))
        .modify(PathFragment::create("x/y/BUILD"))
        .build();
    let tsgm = Arc::new(TimestampGranularityMonitor::new(Arc::new(SystemClock)));
    let incremental_state = t
        .get_runtime()
        .get_workspace()
        .get_incremental_state()
        .clone();
    incremental_state
        .invalidate_files_under_path_for_testing(&tsgm, &modified_files, &root_directory(&t))
        .expect("invalidateFilesUnderPathForTesting");

    // The package lookup for "x" should now fail because it's invalid.
    assert!(
        package_manager(&t)
            .get_package(event_handler.clone(), &pkg("x"))
            .expect("x")
            .contains_errors()
    );

    std::fs::remove_file(t.get_workspace().join("x/y/BUILD")).unwrap();
    incremental_state
        .invalidate_files_under_path_for_testing(&tsgm, &modified_files, &root_directory(&t))
        .expect("invalidateFilesUnderPathForTesting");

    // The package lookup for "x" should now succeed again.
    let pkg_after = package_manager(&t)
        .get_package(event_handler.clone(), &pkg("x"))
        .expect("x");
    assert!(!pkg_after.contains_errors());
    assert!(!Arc::ptr_eq(&pkg_after, &pkg_before));
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:629 SequencedSkyframeExecutorTest.testSkyframePackageManagerGetBuildFileForPackage
#[test]
fn test_skyframe_package_manager_get_build_file_for_package() {
    let mut t = BuildIntegrationTestCase::new();
    first_command(&mut t);
    let skyframe_package_manager = package_manager(&t);

    t.write("nobuildfile/foo.txt", &[]);
    t.write("deletedpackage/BUILD", &[]);
    t.get_runtime()
        .get_workspace()
        .get_incremental_state()
        .set_deleted_packages([pkg("deletedpackage")]);
    t.write("invalidpackagename.42/BUILD", &[]);
    let everything_good_build_file_path = t.write("everythinggood/BUILD", &[]);

    assert!(
        skyframe_package_manager
            .get_build_file_for_package(&pkg("nobuildfile"))
            .is_none()
    );
    assert!(
        skyframe_package_manager
            .get_build_file_for_package(&pkg("deletedpackage"))
            .is_none()
    );
    let fs = t.get_runtime().get_file_system();
    assert_eq!(
        skyframe_package_manager.get_build_file_for_package(&pkg("everythinggood")),
        Some(fs.get_path(everything_good_build_file_path.to_str().unwrap()))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:657 SequencedSkyframeExecutorTest.testPackageFunctionHandlesExceptionFromDependencies
#[test]
fn test_package_function_handles_exception_from_dependencies() {
    use std::os::unix::fs::PermissionsExt;
    let mut t = BuildIntegrationTestCase::new();
    first_command(&mut t);
    // `reporter` with the fail-fast handler removed: errors are expected.
    let reporter: Arc<dyn ExtendedEventHandler> = Arc::new(StoredEventHandler::new());
    let bad_dir_path = t.get_workspace().join("bad/dir");
    std::fs::create_dir_all(&bad_dir_path).unwrap();
    // This will cause an IOException when trying to compute the glob, which is required to load
    // the package.
    let mode = std::fs::metadata(&bad_dir_path)
        .unwrap()
        .permissions()
        .mode();
    std::fs::set_permissions(
        &bad_dir_path,
        std::fs::Permissions::from_mode(mode & !0o444),
    )
    .unwrap();
    t.write("bad/BUILD", &["filegroup(name='fg', srcs=glob(['**']))"]);
    let result = package_manager(&t).get_package(reporter, &pkg("bad"));
    // Readable again, so that the fixture can delete its workspace.
    std::fs::set_permissions(&bad_dir_path, std::fs::Permissions::from_mode(mode)).unwrap();
    assert!(
        matches!(result, Err(NoSuchPackageOrInterrupted::NoSuchPackage(_))),
        "{:?}",
        result.map(|p| p.contains_errors())
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:702 SequencedSkyframeExecutorTest.testInterruptLoadedTarget
#[test]
#[ignore = "needs LoadedPackageProvider.getLoadedTarget on the test's executor, called with the thread's interrupt flag set and then again without it"]
fn test_interrupt_loaded_target() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:729 SequencedSkyframeExecutorTest.testNoActionConflictWithInvalidatedTarget
#[test]
#[ignore = "needs getConfiguredTargetAndDataForTesting and handleAnalysisInvalidatingChange on one executor, and @rules_cc in the fixture"]
fn test_no_action_conflict_with_invalidated_target() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:775 SequencedSkyframeExecutorTest.testGetPackageUsesListener
#[test]
fn test_get_package_uses_listener() {
    let mut t = BuildIntegrationTestCase::new();
    first_command(&mut t);
    t.write("pkg/BUILD", &["thisisanerror"]);
    let custom_event_collector = Arc::new(EventCollector::with_mask(EventKind::ERRORS));
    // new Reporter(new EventBus(), customEventCollector): a bus nothing subscribes to.
    let reporter: Arc<dyn ExtendedEventHandler> =
        Reporter::with_handlers(None, [custom_event_collector.clone() as _]);
    let pkg = package_manager(&t)
        .get_package(reporter, &pkg("pkg"))
        .expect("pkg");
    assert!(pkg.contains_errors());
    // MoreAsserts.assertContainsEvent
    assert!(
        custom_event_collector.iter().any(|e| e
            .get_message()
            .contains("name 'thisisanerror' is not defined")),
        "{:?}",
        custom_event_collector
            .iter()
            .map(|e| e.get_message().into_owned())
            .collect::<Vec<_>>()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:848 SequencedSkyframeExecutorTest.testSharedActionsNoOutputs
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them)"]
fn test_shared_actions_no_outputs() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:912 SequencedSkyframeExecutorTest.testSharedActionsRacing
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, with TrackingAwaiter)"]
fn test_shared_actions_racing() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:1025 SequencedSkyframeExecutorTest.testThreeSharedActionsRacing
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, with TrackingAwaiter)"]
fn test_three_shared_actions_racing() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:1188 SequencedSkyframeExecutorTest.sharedActionsWithTree
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, with tree artifacts)"]
fn shared_actions_with_tree() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:1291 SequencedSkyframeExecutorTest.sharedActionTemplate
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, with an ActionTemplate)"]
fn shared_action_template() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:1497 SequencedSkyframeExecutorTest.incrementalSharedActions
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, with TrackingAwaiter)"]
fn incremental_shared_actions() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:1610 SequencedSkyframeExecutorTest.interruptDoesntSuppressErrorOutput
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, with TrackingAwaiter)"]
fn interrupt_doesnt_suppress_error_output() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:1706 SequencedSkyframeExecutorTest.noEventStorageForNonIncrementalBuild
#[test]
#[ignore = "needs extraSkyFunctions on the test's executor (a SkyFunction that emits a stored event) and setActive/decideKeepIncrementalState called directly"]
fn no_event_storage_for_non_incremental_build() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:1759 SequencedSkyframeExecutorTest.analysisEventsNotStoredInExecution
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, and setEventBus to collect the build's events)"]
fn analysis_events_not_stored_in_execution() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:2035 SequencedSkyframeExecutorTest.testCatastropheInNoKeepGoing
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, and setEventBus to collect the build's events)"]
fn test_catastrophe_in_no_keep_going() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:2041 SequencedSkyframeExecutorTest.testCatastrophicBuild
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, and setEventBus to collect the build's events)"]
fn test_catastrophic_build() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:2051 SequencedSkyframeExecutorTest.testTransitiveCatastropheHaltsBuild
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, and setEventBus to collect the build's events)"]
fn test_transitive_catastrophe_halts_build() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:2166 SequencedSkyframeExecutorTest.testCatastropheAndNonCatastropheInCompletion
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, and setEventBus to collect the build's events)"]
fn test_catastrophe_and_non_catastrophe_in_completion() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:2296 SequencedSkyframeExecutorTest.testCatastrophicBuildWithoutEdges
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, and setEventBus to collect the build's events, after setActive/decideKeepIncrementalState called directly)"]
fn test_catastrophic_build_without_edges() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:2311 SequencedSkyframeExecutorTest.testCatastropheReportingWithError
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, and setEventBus to collect the build's events)"]
fn test_catastrophe_reporting_with_error() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:2439 SequencedSkyframeExecutorTest.testKeepGoingExitCodeWithUserError
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, and setEventBus to collect the build's events)"]
fn test_keep_going_exit_code_with_user_error() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:2525 SequencedSkyframeExecutorTest.testKeepGoingExitCodeWithUserAndInfrastructureError
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, and setEventBus to collect the build's events)"]
fn test_keep_going_exit_code_with_user_and_infrastructure_error() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:2624 SequencedSkyframeExecutorTest.inputDiscoveryMessageDoesntLinger
#[test]
#[ignore = "needs a mock action graph on the executor: an injected ActionLookupValue of DummyActions, setActionOutputRoot, setActionExecutionProgressReportingObjects, prepareBuildingForTestingOnly and buildArtifacts (blaze_sky_top has none of them, and setEventBus to collect the build's events)"]
fn input_discovery_message_doesnt_linger() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:2694 SequencedSkyframeExecutorTest.rewindingPrerequisites
#[test]
#[ignore = "needs setActive/decideKeepIncrementalState and sync called directly on the executor, for both values of the test parameter trackIncrementalState"]
fn rewinding_prerequisites() {}
