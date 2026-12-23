//! The go-ahead of the execution-phase tasks of an evaluation with merged analysis and execution:
//! Java's `MultiExecutorQueueVisitor.executionPhaseTasksGoAhead` with its `queuedPendingGoAhead`
//! list.
//!
//! In Java, `NodeEntryVisitor` hands a `StallableSkykey`'s runnable to the executor with
//! `shouldStallAwaitingSignal`; while the go-ahead has not been given, the runnable is put in a
//! list instead of being run, and `launchQueuedUpExecutionPhaseTasks` (the
//! `AnalysisOperationWatcher`'s callback) runs the list.
//!
//! PORT: a stallable key's task that the engine hands to the executor (a key handed to the
//! execution pool, a batch's slot, a stallable root, a restartable key's node task) is queued as
//! in Java, counted as stalled, and dropped unrun when the evaluation is quiescent without the
//! go-ahead (restart plan erratum 14). The blocking engine computes some dependencies where Java
//! enqueues them, so a stallable key that a thread claims inline waits on this gate instead of
//! being queued. The waiting thread holds no compute permit and has the evaluating thread start a
//! root worker for the remaining roots (see `Run::stall_until_go_ahead`), so the analysis that
//! decides the go-ahead never waits for a stalled computation. A queued runnable
//! that Java never runs (the evaluation stops first, or quiesces without the go-ahead) is a
//! waiter that is released without computing its node: [`StallGate::release_without_go_ahead`].
// Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:45 MultiExecutorQueueVisitor.executionPhaseTasksGoAhead
// Java: com/google/devtools/build/skyframe/StallableSkykey.java:17 StallableSkykey

use std::sync::Arc;
use std::time::Duration;

use parking_lot::{Condvar, Mutex};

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

/// See the module documentation.
pub struct StallGate {
    state: Mutex<StallGateState>,
    cv: Condvar,
    /// Test hook: this gate's watchdog (see `Run::stall_until_go_ahead`).
    #[cfg(test)]
    pub(crate) watchdog_for_testing: Mutex<Option<Duration>>,
    /// Test hook: the quiescence release is not made (the state the watchdog guards against).
    #[cfg(test)]
    pub(crate) release_disabled_for_testing: std::sync::atomic::AtomicBool,
}

impl StallGate {
    /// A closed gate: Java's `executionPhaseTasksGoAhead` starts false when the visitor has a
    /// separate pool for execution tasks.
    // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:51 MultiExecutorQueueVisitor.<init>
    pub fn new() -> Arc<StallGate> {
        Arc::new(StallGate {
            state: Mutex::new(StallGateState::Closed),
            cv: Condvar::new(),
            #[cfg(test)]
            watchdog_for_testing: Mutex::new(None),
            #[cfg(test)]
            release_disabled_for_testing: std::sync::atomic::AtomicBool::new(false),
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

    /// Waits until the gate is no longer closed or `timeout` passed; returns the state.
    pub(crate) fn wait(&self, timeout: Duration) -> StallGateState {
        let mut state = self.state.lock();
        if *state == StallGateState::Closed {
            self.cv.wait_for(&mut state, timeout);
        }
        *state
    }
}
