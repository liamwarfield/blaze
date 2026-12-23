//! Port of `FilesystemValueCheckerTest.testPropagatesRuntimeExceptions`.
//!
//! Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java.
//! The other tests of the class are in `src/tests/filesystem_value_checker_test.rs`.
//!
//! Keep this binary at this one test: it sets a panic hook, and the hook is process-wide.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use blaze_sky_loading::actions::FileStateValue;
use blaze_sky_loading::file_state::FileStateKey;
use blaze_sky_loading::filesystem_value_checker::{
    FilesystemValueChecker, ImmutableBatchDirtyResult, create_basic_filesystem_dirtiness_checker,
};
use blaze_skyframe::{SkyKey, SkyValue};
use blaze_vfs::testing::{FaultInjectingFileSystem, Hooks};
use blaze_vfs::{
    DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem, PathFragment, Root,
    RootedPath,
};

// Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:122 FilesystemValueCheckerTest.FSVC_THREADS_FOR_TEST
const FSVC_THREADS_FOR_TEST: usize = 200;

// Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1943 FilesystemValueCheckerTest.assertEmptyDiff
fn assert_empty_diff(diff: &ImmutableBatchDirtyResult) {
    assert!(diff.changed_keys_without_new_values().is_empty());
    assert!(diff.changed_keys_with_new_values().is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/FilesystemValueCheckerTest.java:1910 FilesystemValueCheckerTest.testPropagatesRuntimeExceptions
#[test]
fn test_propagates_runtime_exceptions() {
    // Java MockFileSystem (:218): an InMemoryFileSystem whose statIfFound throws
    // RuntimeException("bork") while statThrowsRuntimeException is set (:231-235).
    let stat_throws_runtime_exception = Arc::new(AtomicBool::new(false));
    let flag = stat_throws_runtime_exception.clone();
    let fs: FileSystemRef = FaultInjectingFileSystem::new(
        Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256)),
        Hooks {
            stat: Some(Box::new(move |_path, _follow| {
                if flag.load(Ordering::SeqCst) {
                    panic!("bork");
                }
                None
            })),
            ..Default::default()
        },
    );
    // Java setUp (:282-283).
    let pkg_root = fs.get_path("/testroot");
    pkg_root.create_directory_and_parents().unwrap();

    let rooted_path =
        RootedPath::to_rooted_path(Root::from_path(pkg_root), &PathFragment::create("foo"));
    // PORT: Java evaluates FileValue.key(foo) on its test evaluator and hands the checker
    // evaluator.getValues(). That evaluator's setup lives in this crate's cfg(test) helpers, out of
    // reach of an integration test, so the map is built by hand with the one FileStateValue the
    // basic dirtiness checker looks at, computed as FileStateFunction computes it.
    let file_state_value = FileStateValue::create_with_syscall_cache(
        &rooted_path,
        &*blaze_vfs::syscall_cache::no_cache(),
        None,
    )
    .unwrap();
    let mut values: HashMap<SkyKey, SkyValue> = HashMap::new();
    values.insert(
        SkyKey::new(FileStateKey::key(rooted_path)),
        Arc::new(file_state_value) as SkyValue,
    );

    // Java's default uncaught-exception handler keeps the first throwable (:1916-1922).
    let uncaught: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let uncaught_in_hook = uncaught.clone();
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let mut first = uncaught_in_hook.lock().unwrap();
        if first.is_none() {
            *first = Some(
                info.payload()
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "<payload is not a &str>".to_string()),
            );
        }
        drop(first);
        previous_hook(info);
    }));

    let checker = FilesystemValueChecker::new(/* tsgm= */ None, FSVC_THREADS_FOR_TEST);
    let dirtiness_checker = create_basic_filesystem_dirtiness_checker();

    assert_empty_diff(&checker.get_dirty_keys(&values, &dirtiness_checker));

    stat_throws_runtime_exception.store(true, Ordering::SeqCst);
    // PORT: in Java the worker's RuntimeException goes to the uncaught-exception handler of its
    // pool thread and getDirtyKeys returns (FilesystemValueChecker.java:233-235, :283). Here the
    // workers run in a thread scope, so the worker's panic reaches the handler (the panic hook)
    // and then leaves the scope on the caller: getDirtyKeys does not return.
    let returned = catch_unwind(AssertUnwindSafe(|| {
        checker.get_dirty_keys(&values, &dirtiness_checker)
    }));
    let _ = std::panic::take_hook();
    assert!(returned.is_err());

    // Java: the handler saw a RuntimeException with message "bork"; the Rust stand-in for the
    // exception's class is a panic whose payload is a string slice.
    let thrown = uncaught.lock().unwrap().clone();
    assert_eq!(thrown.as_deref(), Some("bork"));
}
