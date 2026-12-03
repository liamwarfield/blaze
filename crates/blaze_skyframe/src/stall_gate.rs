//! The go-ahead of the execution-phase tasks of an evaluation with merged analysis and execution:
//! Java's `MultiExecutorQueueVisitor.executionPhaseTasksGoAhead` with its `queuedPendingGoAhead`
//! list.
//!
//! In Java, `NodeEntryVisitor` hands a `StallableSkykey`'s runnable to the executor with
//! `shouldStallAwaitingSignal`; while the go-ahead has not been given, the runnable is put in a
//! list instead of being run, and `launchQueuedUpExecutionPhaseTasks` (the
//! `AnalysisOperationWatcher`'s callback) runs the list.
//!
//! PORT: the blocking engine computes a dependency where Java enqueues it, so a stallable key's
//! computation waits on this gate instead of being queued. The waiting thread holds no compute
//! permit and hands the remaining roots to a new thread (see `Run::compute_claimed`), so the
//! analysis that decides the go-ahead never waits for a stalled computation. A queued runnable
//! that Java never runs (the evaluation stops first, or quiesces without the go-ahead) is a
//! waiter that is released without computing its node: [`StallGate::release_without_go_ahead`].
// Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:45 MultiExecutorQueueVisitor.executionPhaseTasksGoAhead
// Java: com/google/devtools/build/skyframe/StallableSkykey.java:17 StallableSkykey

use std::sync::Arc;
use std::time::Duration;

use parking_lot::{Condvar, Mutex};

use crate::SkyKey;

/// Where a [`StallGate`] stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StallGateState {
    /// No go-ahead yet: stallable computations wait.
    Closed,
    /// The go-ahead was given: stallable computations run.
    Open,
    /// The waiting computations are let go without running (Java: the queued runnables are
    /// never run).
    Released,
}

/// Called with each root of the evaluation once its evaluation returned.
pub type RootFinishedObserver = Box<dyn Fn(&SkyKey) + Send + Sync>;

/// See the module documentation.
pub struct StallGate {
    state: Mutex<StallGateState>,
    cv: Condvar,
    root_finished_observer: Mutex<Option<RootFinishedObserver>>,
}

impl StallGate {
    /// A closed gate: Java's `executionPhaseTasksGoAhead` starts false when the visitor has a
    /// separate pool for execution tasks.
    // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:51 MultiExecutorQueueVisitor.<init>
    pub fn new() -> Arc<StallGate> {
        Arc::new(StallGate {
            state: Mutex::new(StallGateState::Closed),
            cv: Condvar::new(),
            root_finished_observer: Mutex::new(None),
        })
    }

    /// Gives the go-ahead: the waiting stallable computations run, and later ones do not wait.
    // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:150 MultiExecutorQueueVisitor.launchQueuedUpExecutionPhaseTasks
    pub fn go_ahead(&self) {
        let mut state = self.state.lock();
        if *state == StallGateState::Closed {
            *state = StallGateState::Open;
        }
        self.cv.notify_all();
    }

    /// Lets the waiting stallable computations (and later ones) go without running: the
    /// evaluation can no longer give the go-ahead.
    pub fn release_without_go_ahead(&self) {
        let mut state = self.state.lock();
        if *state == StallGateState::Closed {
            *state = StallGateState::Released;
        }
        self.cv.notify_all();
    }

    pub fn state(&self) -> StallGateState {
        *self.state.lock()
    }

    /// Sets the observer the engine tells about each root whose evaluation returned.
    pub fn set_root_finished_observer(&self, observer: RootFinishedObserver) {
        *self.root_finished_observer.lock() = Some(observer);
    }

    pub(crate) fn root_evaluation_finished(&self, root: &SkyKey) {
        if let Some(observer) = &*self.root_finished_observer.lock() {
            observer(root);
        }
    }

    /// Waits until the gate is no longer closed or `timeout` passed; returns the state.
    pub(crate) fn wait(&self, timeout: Duration) -> StallGateState {
        let mut state = self.state.lock();
        if *state == StallGateState::Closed {
            self.cv.wait_for(&mut state, timeout);
        }
        *state
    }
}
