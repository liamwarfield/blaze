//! Blaze-only tests of the sync's `handleDiffs` (SkyframeExecutor.java:3774) when it stops early:
//! an interrupt pending when it starts and one that arrives while it runs, each taken by its next
//! interruptible point (the creation error `SyncInterrupted`), the uninterruptible evaluation of
//! the ignored subdirectories, and a Skyfocus refusal in the graph scan. Java has no test of these
//! paths; each expectation comes from the Java lines its test cites.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use blaze_sky_loading::actions::FileStateValue;
use blaze_sky_loading::diff_awareness::{
    BrokenDiffAwarenessException, DiffAwareness, DiffAwarenessFactory, DiffError, View,
};
use blaze_sky_loading::file_state::FileStateKey;
use blaze_sky_loading::ignored_subdirectories::IgnoredSubdirectories;
use blaze_skyframe::{SkyKey, SkyValue};
use blaze_vfs::{ModifiedFileSet, PathFragment, Root, RootedPath};
use parking_lot::Mutex;

use crate::skyfocus::SkyfocusState;
use crate::skyframe_executor::SkyframeExecutorCreationError;
use crate::testing::BuildViewTestCase;

/// The workspace file `path`.
fn workspace_file(t: &BuildViewTestCase, path: &str) -> RootedPath {
    RootedPath::to_rooted_path(
        Root::from_path(t.root_directory.clone()),
        &PathFragment::create(path),
    )
}

/// The `FileStateKey` of the workspace file `path`.
fn file_key(t: &BuildViewTestCase, path: &str) -> SkyKey {
    SkyKey::new(FileStateKey(workspace_file(t, path)))
}

/// The value of `key` in the graph of the test's executor; nothing is evaluated.
fn existing_value(t: &mut BuildViewTestCase, key: &SkyKey) -> SkyValue {
    t.skyframe_executor()
        .get_evaluator()
        .get_existing_value(key)
        .unwrap_or_else(|| panic!("no value for {key:?}"))
}

/// An interrupt pending when the sync starts outlasts the uninterruptible evaluation of the
/// ignored subdirectories (SkyframeExecutor.java:3789-3790, :2260-2279) and is taken by the next
/// interruptible point of `handleDiffs`, whose `InterruptedException` leaves it (:3776); the
/// creation fails with `SyncInterrupted`. With diff information for a path entry, as here, that
/// point is the pool wait of `handleDiffsWithCompleteDiffInformation` (:3827, :3935, :1660;
/// FileSystemValueCheckerInferringAncestors.java:206-210), before any invalidation is recorded.
/// With no path entry that has diff information, it is `applyInvalidation`'s evaluation (:3975,
/// :4098-4107). Either way the graph is kept, and the change the diff named is not lost.
#[test]
fn blaze_only_interrupt_pending_before_the_sync_fails_creation_and_keeps_graph() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file("a/BUILD", &[]);
    t.scratch.file("b/f.txt", &["old"]);
    t.sync_skyframe_executor();
    let a = file_key(&t, "a/BUILD");
    let b = file_key(&t, "b/f.txt");
    t.evaluate(&[a.clone(), b.clone()], /* keep_going= */ false);
    let a_before = existing_value(&mut t, &a);
    let b_before = existing_value(&mut t, &b);

    // The harness's diff awareness names the file in the next sync's complete diff, so the sync
    // has a change to handle.
    t.scratch.overwrite_file("b/f.txt", &["new content"]);
    let root = Root::from_path(t.root_directory.clone());
    t.invalidate_files_under_path_for_testing(
        ModifiedFileSet::builder()
            .modify(PathFragment::create("b/f.txt"))
            .build(),
        &root,
    );
    blaze_shell::thread_interrupt::interrupt_current();
    let error = t
        .try_sync_skyframe_executor()
        .expect_err("the sync was interrupted");
    assert!(
        matches!(error, SkyframeExecutorCreationError::SyncInterrupted),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "command interrupted while syncing package loading"
    );
    // The failed evaluation took the interrupt, as Java's InterruptedException clears the
    // thread's interrupt status.
    assert!(!blaze_shell::thread_interrupt::interrupted());

    t.sync_skyframe_executor();
    t.evaluate(&[a.clone(), b.clone()], false);
    assert!(
        Arc::ptr_eq(&a_before, &existing_value(&mut t, &a)),
        "the graph was not kept"
    );
    assert!(
        !Arc::ptr_eq(&b_before, &existing_value(&mut t, &b)),
        "the change to b/f.txt was lost"
    );
}

/// `handleDiffs` evaluates the ignored subdirectories through `evaluateSkyKeys` (:3789-3790),
/// which runs the evaluation under `callUninterruptibly` (:2260-2279): a pending interrupt neither
/// fails the sync nor discards the graph, and the thread is interrupted again once the evaluation
/// returned.
///
/// The sync's `Ok` comes from the cited lines only for that evaluation. Java's sync goes on to the
/// graph scan with the interrupt pending (`fsvc.getDirtyKeys`, :4027-4030), and the scan throws
/// `InterruptedException` when its shutdown is interrupted (FilesystemValueChecker.java:726-727).
/// Blaze's scan has no such interrupt point yet; when it is ported, this test changes.
#[test]
fn blaze_only_ignored_subdirectories_evaluation_does_not_take_the_interrupt() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file("a/BUILD", &[]);
    t.scratch.file("c/g.txt", &["c"]);
    t.sync_skyframe_executor();
    let a = file_key(&t, "a/BUILD");
    t.evaluate(&[a.clone()], false);
    let a_before = existing_value(&mut t, &a);
    // Something for the next evaluation, the ignored subdirectories', to apply first.
    let c = workspace_file(&t, "c/g.txt");
    let value = FileStateValue::create(&c).expect("FileStateValue.create");
    t.skyframe_executor()
        .get_evaluator()
        .inject(FileStateKey(c), value);

    blaze_shell::thread_interrupt::interrupt_current();
    let result = t.try_sync_skyframe_executor();
    let interrupted_after = blaze_shell::thread_interrupt::interrupted();
    if let Err(error) = result {
        panic!("the ignored subdirectories' evaluation took the interrupt: {error:?}");
    }
    // Uninterruptibles.callUninterruptibly sets the interrupt again; this test consumes it.
    t.skyframe_executor().get_evaluator().clear_interrupt();
    assert!(interrupted_after, "the interrupt was not set again");
    assert!(
        Arc::ptr_eq(&a_before, &existing_value(&mut t, &a)),
        "the graph was not kept"
    );
}

/// A view of [`CountingDiffAwareness`]: its number.
struct CountingView(u32);

impl std::fmt::Display for CountingView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CountingView({})", self.0)
    }
}

impl View for CountingView {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// A diff awareness without diff information (every diff is EVERYTHING_MODIFIED) that records
/// the views each diff was asked between. The baseline the manager passes is the view of the last
/// diff marked processed (`DiffAwarenessManager.ProcessableModifiedFileSet.markProcessed`).
struct CountingDiffAwareness {
    next_view: u32,
    asked: Arc<Mutex<Vec<(Option<u32>, u32)>>>,
}

impl DiffAwareness for CountingDiffAwareness {
    fn get_current_view(
        &mut self,
        _options: &blaze_optdefs::command::local_diff_awareness::LocalDiffAwarenessOptions,
    ) -> Result<Arc<dyn View>, BrokenDiffAwarenessException> {
        self.next_view += 1;
        Ok(Arc::new(CountingView(self.next_view)))
    }

    fn get_diff(
        &mut self,
        old_view: Option<&Arc<dyn View>>,
        new_view: &Arc<dyn View>,
    ) -> Result<ModifiedFileSet, DiffError> {
        let number = |view: &Arc<dyn View>| {
            view.as_any()
                .downcast_ref::<CountingView>()
                .expect("a view of this diff awareness")
                .0
        };
        self.asked
            .lock()
            .push((old_view.map(number), number(new_view)));
        Ok(ModifiedFileSet::EVERYTHING_MODIFIED)
    }

    fn name(&self) -> &'static str {
        "counting"
    }

    fn close(&mut self) {}
}

/// The factory of [`CountingDiffAwareness`], for the workspace root only.
struct CountingDiffAwarenessFactory {
    workspace: Root,
    asked: Arc<Mutex<Vec<(Option<u32>, u32)>>>,
}

impl DiffAwarenessFactory for CountingDiffAwarenessFactory {
    fn maybe_create(
        &self,
        path_entry: &Root,
        _ignored_paths: &IgnoredSubdirectories,
        _options: &blaze_optdefs::command::local_diff_awareness::LocalDiffAwarenessOptions,
    ) -> Option<Box<dyn DiffAwareness>> {
        if *path_entry != self.workspace {
            return None;
        }
        Some(Box::new(CountingDiffAwareness {
            next_view: 0,
            asked: self.asked.clone(),
        }))
    }
}

/// A Skyfocus refusal in the graph scan of `handleDiffsWithMissingDiffInformation`
/// (SkyframeExecutor.java:4037-4040: `handleChangedFiles`, whose `handleSkyfocusVerificationSet`
/// at :4136 throws) leaves before the entries without diff information are marked processed
/// (:4082-4085): the next sync asks its diff from the same baseline view again.
#[test]
fn blaze_only_skyfocus_refusal_in_graph_scan_leaves_entries_unprocessed() {
    let mut t = BuildViewTestCase::new();
    let asked = Arc::new(Mutex::new(Vec::new()));
    t.initialize_skyframe_executor(vec![Arc::new(CountingDiffAwarenessFactory {
        workspace: Root::from_path(t.root_directory.clone()),
        asked: asked.clone(),
    })]);
    t.scratch.file("c/f.txt", &["old"]);
    t.sync_skyframe_executor();
    let c = file_key(&t, "c/f.txt");
    t.evaluate(&[c.clone()], false);
    {
        let mut skyfocus = t.incremental_state().skyfocus();
        skyfocus.state.enabled = true;
        skyfocus.state.verification_set.insert(c.clone());
    }

    t.scratch.overwrite_file("c/f.txt", &["new content"]);
    let error = t
        .try_sync_skyframe_executor()
        .expect_err("the changed file is in the verification set");
    assert!(
        matches!(error, SkyframeExecutorCreationError::Skyfocus(_)),
        "{error:?}"
    );

    t.incremental_state().skyfocus().state = SkyfocusState::disabled();
    t.sync_skyframe_executor();
    assert_eq!(
        *asked.lock(),
        vec![(None, 1), (Some(1), 2), (Some(1), 3)],
        "(baseline view, new view) of each diff"
    );
}

/// A diff awareness with diff information for one file: the first diff is EVERYTHING_MODIFIED, a
/// diff from the first view names `changed`, and a later one names nothing. While `interrupt` is
/// set, the diff that names `changed` also interrupts the calling thread, as a cancel of the
/// command that arrives while the diff is taken.
struct InterruptingDiffAwareness {
    next_view: u32,
    changed: PathFragment,
    interrupt: Arc<AtomicBool>,
}

impl DiffAwareness for InterruptingDiffAwareness {
    fn get_current_view(
        &mut self,
        _options: &blaze_optdefs::command::local_diff_awareness::LocalDiffAwarenessOptions,
    ) -> Result<Arc<dyn View>, BrokenDiffAwarenessException> {
        self.next_view += 1;
        Ok(Arc::new(CountingView(self.next_view)))
    }

    fn get_diff(
        &mut self,
        old_view: Option<&Arc<dyn View>>,
        _new_view: &Arc<dyn View>,
    ) -> Result<ModifiedFileSet, DiffError> {
        let old = old_view.map(|view| {
            view.as_any()
                .downcast_ref::<CountingView>()
                .expect("a view of this diff awareness")
                .0
        });
        match old {
            None => Ok(ModifiedFileSet::EVERYTHING_MODIFIED),
            Some(1) => {
                if self.interrupt.swap(false, Ordering::SeqCst) {
                    blaze_shell::thread_interrupt::interrupt_current();
                }
                Ok(ModifiedFileSet::builder()
                    .modify(self.changed.clone())
                    .build())
            }
            Some(_) => Ok(ModifiedFileSet::nothing_modified()),
        }
    }

    fn name(&self) -> &'static str {
        "interrupting"
    }

    fn close(&mut self) {}
}

/// The factory of [`InterruptingDiffAwareness`], for the workspace root only.
struct InterruptingDiffAwarenessFactory {
    workspace: Root,
    changed: PathFragment,
    interrupt: Arc<AtomicBool>,
}

impl DiffAwarenessFactory for InterruptingDiffAwarenessFactory {
    fn maybe_create(
        &self,
        path_entry: &Root,
        _ignored_paths: &IgnoredSubdirectories,
        _options: &blaze_optdefs::command::local_diff_awareness::LocalDiffAwarenessOptions,
    ) -> Option<Box<dyn DiffAwareness>> {
        if *path_entry != self.workspace {
            return None;
        }
        Some(Box::new(InterruptingDiffAwareness {
            next_view: 0,
            changed: self.changed.clone(),
            interrupt: self.interrupt.clone(),
        }))
    }
}

/// An interrupt of the command thread that arrives while `handleDiffs` runs, after the ignored
/// subdirectories were evaluated (here while the diff is taken, SkyframeExecutor.java:3808-3810),
/// is taken by the next interruptible point of `handleDiffs`, whose `InterruptedException` leaves
/// it (:3776); the creation fails with `SyncInterrupted`. With diff information for a path entry,
/// as here, that point is the pool wait of `handleDiffsWithCompleteDiffInformation` (:3827, :3935,
/// :1660; FileSystemValueCheckerInferringAncestors.java:206-210), before any invalidation is
/// recorded. With no path entry that has diff information, it is `applyInvalidation`'s evaluation
/// (:3975, :4098-4107). Either way the graph is kept, and the change the diff named is not lost.
#[test]
fn blaze_only_interrupt_during_handle_diffs_fails_the_sync_and_loses_no_change() {
    let mut t = BuildViewTestCase::new();
    let interrupt = Arc::new(AtomicBool::new(false));
    t.initialize_skyframe_executor(vec![Arc::new(InterruptingDiffAwarenessFactory {
        workspace: Root::from_path(t.root_directory.clone()),
        changed: PathFragment::create("b/f.txt"),
        interrupt: interrupt.clone(),
    })]);
    t.scratch.file("a/BUILD", &[]);
    t.scratch.file("b/f.txt", &["old"]);
    t.sync_skyframe_executor();
    let a = file_key(&t, "a/BUILD");
    let b = file_key(&t, "b/f.txt");
    t.evaluate(&[a.clone(), b.clone()], /* keep_going= */ false);
    let a_before = existing_value(&mut t, &a);
    let b_before = existing_value(&mut t, &b);

    t.scratch.overwrite_file("b/f.txt", &["new content"]);
    interrupt.store(true, Ordering::SeqCst);
    let error = t
        .try_sync_skyframe_executor()
        .expect_err("the interrupt failed the sync");
    assert!(
        !interrupt.load(Ordering::SeqCst),
        "the diff awareness was not asked for the diff that interrupts"
    );
    assert!(
        matches!(error, SkyframeExecutorCreationError::SyncInterrupted),
        "{error:?}"
    );
    // The failed evaluation took the interrupt, as Java's InterruptedException clears the
    // thread's interrupt status.
    assert!(!blaze_shell::thread_interrupt::interrupted());

    t.sync_skyframe_executor();
    t.evaluate(&[a.clone(), b.clone()], false);
    assert!(
        Arc::ptr_eq(&a_before, &existing_value(&mut t, &a)),
        "the graph was not kept"
    );
    assert!(
        !Arc::ptr_eq(&b_before, &existing_value(&mut t, &b)),
        "the change to b/f.txt was lost"
    );
}
