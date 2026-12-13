//! The action execution permit that `ActionExecutionFunction` holds for its execution block
//! (`acquireActionExecutionSemaphore` before `checkCacheAndExecuteIfNeeded`,
//! `releaseActionExecutionSemaphore` in its `finally`).
//!
//! PORT: Java's block never waits for another Skyframe node. A request for a dep that is not
//! done returns null; the function returns, the `finally` gives the permit back, and the restarted
//! function takes it again (ActionExecutionFunction.java:340, :366-368). A shared action whose
//! primary is not done depends on the primary's completion future and restarts the same way
//! (ActionExecutionState.java:115, :143-147). Blaze's evaluator does not restart: the request
//! waits in place, and so does the shared action. A permit held during such a wait can hang the
//! build (at `--jobs=1` the dep's action waits for the permit the requester holds). So the permit
//! is given back for the wait and taken again after it, at the points where Java's function
//! would return and start again:
//! - every Skyframe request of the block that waits, through the environment's fetch informees
//!   ([`ActionExecutionPermit::install_fetch_informees`]);
//! - the shared action's wait for its primary ([`ActionExecutionPermit::give_back`] and
//!   [`ActionExecutionPermit::take_again`] around it in `SkyframeActionExecutor::execute_action`).
//!
//! The guard is the one owner of the permit: dropping it gives back a permit it holds, and a
//! permit given back for a wait and not taken again is not given back a second time.
//!
//! This ends with stage 5 of the restart plan (docs/skyframe-restart.md section 4: execution,
//! `ACTION_EXECUTION` with `ActionExecutionState` and the shared action futures). From there the
//! restartable function returns at a missing dep and runs again, as Java's does, and takes the
//! permit once at :340 and gives it back once at :367. As with the CPU semaphore's hook (stage 3
//! there), the informees stay for the blocking mode until the deletion of stage 7.
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionFunction.java:340 ActionExecutionFunction.computeInternal
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionFunction.java:366 ActionExecutionFunction.computeInternal

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use blaze_skyframe::{Environment, Interrupted};

use crate::skyframe_action_executor::SkyframeActionExecutor;

/// The guard no longer holds the permit and does not take it again (the block ended).
const ENDED: u8 = 0;
/// The guard holds the permit.
const HELD: u8 = 1;
/// The permit was given back for a wait and is taken again after it.
const GIVEN_BACK: u8 = 2;

/// The permit of one execution block; see the module comment.
pub struct ActionExecutionPermit {
    shared: Arc<PermitState>,
}

struct PermitState {
    executor: Arc<SkyframeActionExecutor>,
    state: AtomicU8,
}

impl ActionExecutionPermit {
    /// `skyframeActionExecutor.acquireActionExecutionSemaphore()`: waits for a permit
    /// (uninterruptibly, as Java's acquire does).
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionFunction.java:340 ActionExecutionFunction.computeInternal
    pub(crate) fn acquire(executor: &Arc<SkyframeActionExecutor>) -> ActionExecutionPermit {
        executor.acquire_action_execution_semaphore();
        ActionExecutionPermit {
            shared: Arc::new(PermitState {
                executor: executor.clone(),
                state: AtomicU8::new(HELD),
            }),
        }
    }

    /// Makes every request of `env` that waits give the permit back before the wait and take it
    /// again after it. The informees do nothing once the block has ended (the guard is dropped).
    pub(crate) fn install_fetch_informees(&self, env: &mut Environment<'_>) {
        let (before, after) = (self.shared.clone(), self.shared.clone());
        env.set_fetch_informees(
            Box::new(move || {
                before.give_back();
                Ok(())
            }),
            Box::new(move || after.take_again()),
        );
    }

    /// Gives the permit back before a wait (Java's function returns here, and its `finally`
    /// releases the permit). Nothing when the permit is not held.
    pub fn give_back(&self) {
        self.shared.give_back();
    }

    /// Takes the permit again after a wait that [`ActionExecutionPermit::give_back`] preceded
    /// (Java's restarted function acquires it at :340). Nothing when it was not given back.
    ///
    /// An interrupted thread does not take it again and gets `Err(Interrupted)`: Java's
    /// interrupted evaluator runs no restarted function (`AbstractQueueVisitor.blockNewActions`,
    /// checked before each task). Once the wait for the permit has begun, an interrupt does not
    /// end it, as `acquireUninterruptibly` does not; the interrupt status stays set for the next
    /// check.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:429 AbstractQueueVisitor.WrappedRunnable.run
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:489 AbstractQueueVisitor.blockNewActions
    // Java: com/google/devtools/build/lib/skyframe/SkyframeActionExecutor.java:692 SkyframeActionExecutor.acquireActionExecutionSemaphore
    pub fn take_again(&self) -> Result<(), Interrupted> {
        self.shared.take_again()
    }
}

impl PermitState {
    fn give_back(&self) {
        if self
            .state
            .compare_exchange(HELD, GIVEN_BACK, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            self.executor.release_action_execution_semaphore();
        }
    }

    fn take_again(&self) -> Result<(), Interrupted> {
        if self.state.load(Ordering::SeqCst) != GIVEN_BACK {
            return Ok(());
        }
        if blaze_shell::ThreadInterrupt::current().is_interrupted() {
            return Err(Interrupted);
        }
        self.executor.acquire_action_execution_semaphore();
        let previous = self.state.swap(HELD, Ordering::SeqCst);
        assert_eq!(
            previous, GIVEN_BACK,
            "the permit of an execution block is used by its own thread only"
        );
        Ok(())
    }
}

/// `skyframeActionExecutor.releaseActionExecutionSemaphore()` in the `finally` of the block: a
/// permit the guard holds goes back; one given back for a wait is not given back again.
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionFunction.java:367 ActionExecutionFunction.computeInternal
impl Drop for ActionExecutionPermit {
    fn drop(&mut self) {
        if self.shared.state.swap(ENDED, Ordering::SeqCst) == HELD {
            self.shared.executor.release_action_execution_semaphore();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use blaze_events::StoredEventHandler;
    use blaze_vfs::{DigestHashFunction, FileSystemExt, UnixFileSystem};
    use indexmap::IndexMap;

    use super::ActionExecutionPermit;
    use crate::skyframe_action_executor::{
        ActionCacheSetup, ActionContexts, OutputPermissions, SkyframeActionExecutor,
        SkyframeActionExecutorConfig,
    };

    /// An executor prepared with `--jobs=1` (one permit).
    fn one_job_executor(dir: &tempfile::TempDir) -> Arc<SkyframeActionExecutor> {
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        let base = fs.get_path(dir.path().to_str().unwrap());
        let executor = SkyframeActionExecutor::new_unprepared(SkyframeActionExecutorConfig {
            exec_root: base.get_child("execroot"),
            action_out_dir: base.get_child("action_outs"),
            external_directory: base.get_child("external"),
            reporter: Arc::new(StoredEventHandler::new()),
            contexts: ActionContexts::default(),
            client_env: IndexMap::new(),
            keep_going: false,
            verbose_failures: false,
            output_permissions: OutputPermissions::READONLY,
        })
        .with_jobs(1);
        executor.prepare_for_execution(ActionContexts::default(), ActionCacheSetup::disabled());
        Arc::new(executor)
    }

    /// An interrupted thread does not take the permit again: Java's interrupted evaluator does not
    /// run the restarted function (AbstractQueueVisitor.java:429, :489-492), so its acquire at
    /// ActionExecutionFunction.java:340 never happens. The guard then gives nothing back.
    #[test]
    fn interrupted_thread_does_not_take_the_permit_again() {
        let dir = tempfile::tempdir().unwrap();
        let executor = one_job_executor(&dir);
        let permit = ActionExecutionPermit::acquire(&executor);
        permit.give_back();
        assert_eq!(executor.active_actions_for_testing(), 0);
        blaze_shell::ThreadInterrupt::current().interrupt();
        let result = permit.take_again();
        // Thread.interrupted(): leave the test thread clean.
        let was_interrupted = blaze_shell::thread_interrupt::interrupted();
        assert!(result.is_err(), "take_again of an interrupted thread");
        assert!(was_interrupted, "the interrupt status is not consumed");
        assert_eq!(executor.active_actions_for_testing(), 0);
        drop(permit);
        assert_eq!(executor.active_actions_for_testing(), 0);
    }

    /// An interrupt that arrives while the thread waits for the permit does not end the wait:
    /// Java's acquire is `acquireUninterruptibly` (SkyframeActionExecutor.java:692-696,
    /// ActionConcurrencyMeter.java:135-137), which keeps waiting and returns with the interrupt
    /// status set.
    #[test]
    fn interrupt_while_waiting_for_the_permit_does_not_end_the_wait() {
        let dir = tempfile::tempdir().unwrap();
        let executor = one_job_executor(&dir);
        let returned = Arc::new(AtomicBool::new(false));
        let (interrupt_tx, interrupt_rx) = std::sync::mpsc::channel();
        let (given_back_tx, given_back_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let waiter = {
            let (executor, returned) = (executor.clone(), returned.clone());
            std::thread::spawn(move || {
                interrupt_tx
                    .send(blaze_shell::ThreadInterrupt::current())
                    .unwrap();
                let permit = ActionExecutionPermit::acquire(&executor);
                permit.give_back();
                given_back_tx.send(()).unwrap();
                go_rx.recv().unwrap();
                let result = permit.take_again();
                returned.store(true, Ordering::SeqCst);
                let still_interrupted = blaze_shell::ThreadInterrupt::current().is_interrupted();
                let held = executor.active_actions_for_testing();
                drop(permit);
                (result.is_ok(), still_interrupted, held)
            })
        };
        let waiter_interrupt = interrupt_rx.recv().unwrap();
        given_back_rx.recv().unwrap();
        // Another block takes the only permit.
        executor.acquire_action_execution_semaphore();
        go_tx.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        waiter_interrupt.interrupt();
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            !returned.load(Ordering::SeqCst),
            "the interrupt ended the wait for the permit"
        );
        executor.release_action_execution_semaphore();
        let (ok, still_interrupted, held) = waiter.join().unwrap();
        assert!(ok, "the wait ends with the permit taken");
        assert!(still_interrupted, "the interrupt status stays set");
        assert_eq!(held, 1);
        assert_eq!(executor.active_actions_for_testing(), 0);
    }

    /// The dep's evaluation ends without the "after" informee (a panic in it skips the rest of
    /// the request): the permit was given back, so dropping the guard gives nothing back again.
    #[test]
    fn permit_given_back_and_not_taken_again_is_not_given_back_twice() {
        let dir = tempfile::tempdir().unwrap();
        let executor = one_job_executor(&dir);
        let permit = ActionExecutionPermit::acquire(&executor);
        permit.give_back();
        permit.give_back();
        // Another block runs with the permit meanwhile.
        executor.acquire_action_execution_semaphore();
        drop(permit);
        assert_eq!(executor.active_actions_for_testing(), 1);
        executor.release_action_execution_semaphore();
        assert_eq!(executor.active_actions_for_testing(), 0);
    }

    /// After the block (the guard dropped), the informees left in the environment do nothing:
    /// `give_back` and `take_again` of an ended guard neither release nor acquire.
    #[test]
    fn ended_permit_neither_gives_back_nor_takes_again() {
        let dir = tempfile::tempdir().unwrap();
        let executor = one_job_executor(&dir);
        let permit = ActionExecutionPermit::acquire(&executor);
        let shared = permit.shared.clone();
        drop(permit);
        assert_eq!(executor.active_actions_for_testing(), 0);
        shared.give_back();
        assert!(shared.take_again().is_ok());
        assert_eq!(executor.active_actions_for_testing(), 0);
    }
}
