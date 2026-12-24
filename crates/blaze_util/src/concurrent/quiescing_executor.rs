//! `QuiescingExecutor`: an executor that can wait until every task submitted to it, including
//! the tasks those tasks submit, is complete.
// Java: com/google/devtools/build/lib/concurrent/QuiescingExecutor.java:40 QuiescingExecutor

use std::sync::Arc;

use super::count_down_latch::CountDownLatch;
use super::executor::{Executor, ExecutorService};
use super::listenable_future::ListenableFuture;
use super::multi_thread_pools_quiescing_executor::MultiThreadPoolsQuiescingExecutor;
use crate::thread_interrupt::InterruptedException;

/// QuiescingExecutor is an [`Executor`] which supports waiting until all submitted tasks are
/// complete. This is useful when tasks may submit additional tasks.
///
/// QuiescingExecutor supports interruption. If the main thread is interrupted, tasks will no
/// longer be started, and [`QuiescingExecutor::await_quiescence`] returns
/// `Err(InterruptedException)`.
///
/// PORT: a throwable of a worker (Java's unchecked exception) is thrown again in the waiting
/// thread as a panic with the same payload ([`super::throwable`]).
// Java: com/google/devtools/build/lib/concurrent/QuiescingExecutor.java:40 QuiescingExecutor
pub trait QuiescingExecutor: Executor {
    /// Waits for all tasks to complete. If the executor owns its own executor service, the
    /// service will also be shut down.
    ///
    /// Throws (the same) unchecked exception if any worker thread failed unexpectedly. If the
    /// main thread is interrupted and a worker also throws an unchecked exception, the unchecked
    /// exception is rethrown, since it may indicate a programming bug. If callers handle the
    /// unchecked exception, they may check the interrupted bit to see if the pool was
    /// interrupted.
    ///
    /// `interrupt_workers`: if true, interrupt worker threads if main thread gets an interrupt.
    /// If false, just wait for them to terminate normally.
    // Java: com/google/devtools/build/lib/concurrent/QuiescingExecutor.java:54 QuiescingExecutor.awaitQuiescence
    fn await_quiescence(&self, interrupt_workers: bool) -> Result<(), InterruptedException>;

    /// Similar to [`QuiescingExecutor::await_quiescence`], but without shutting down the
    /// executor service.
    // Java: com/google/devtools/build/lib/concurrent/QuiescingExecutor.java:62 QuiescingExecutor.awaitQuiescenceWithoutShutdown
    fn await_quiescence_without_shutdown(
        &self,
        interrupt_workers: bool,
    ) -> Result<(), InterruptedException>;

    /// Prevent quiescence of the executor until the given future is completed. If the executor
    /// is interrupted, then the executor will call [`ListenableFuture::cancel`] with a parameter
    /// of `true`.
    // Java: com/google/devtools/build/lib/concurrent/QuiescingExecutor.java:69 QuiescingExecutor.dependOnFuture
    fn depend_on_future(
        &self,
        future: Arc<dyn ListenableFuture>,
    ) -> Result<(), InterruptedException>;

    /// Get latch that is released if a task throws an exception. Used only in tests.
    // Java: com/google/devtools/build/lib/concurrent/QuiescingExecutor.java:73 QuiescingExecutor.getExceptionLatchForTestingOnly
    fn get_exception_latch_for_testing_only(&self) -> Arc<CountDownLatch>;

    /// Get latch that is released if a task is interrupted. Used only in tests.
    // Java: com/google/devtools/build/lib/concurrent/QuiescingExecutor.java:77 QuiescingExecutor.getInterruptionLatchForTestingOnly
    fn get_interruption_latch_for_testing_only(&self) -> Arc<CountDownLatch>;

    /// `blockNewActions()`: whether a task started now returns without running.
    ///
    /// PORT: Java's method is `protected` in `AbstractQueueVisitor`, read only by its own tasks
    /// before they run (AbstractQueueVisitor.java:429-433). Blaze's Skyframe engine (blocking
    /// engine, deleted in stage 7) computes keys inline, outside the visitor's tasks, so it
    /// reads the visitor's answer through this trait to start no computation that Java's
    /// visitor would not run (engine re-check 2 of 2026-12-13, N3; root's ruling).
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:489 AbstractQueueVisitor.blockNewActions
    fn block_new_actions(&self) -> bool;

    /// Whether the visitor has recorded a catastrophe (a runnable it could not hand on,
    /// `recordError`), the field `awaitQuiescence` reads on entry and throws.
    ///
    /// PORT: Java's field is private to `AbstractQueueVisitor` (AbstractQueueVisitor.java:71),
    /// read only by its own waits (:264, :289, :611). Blaze's Skyframe engine (blocking engine,
    /// deleted in stage 7) waits for its own count of tasks before it waits on the visitor, and
    /// reads the field once when that wait starts, to tell a catastrophe recorded before the wait
    /// (Java throws at once, :264-266) from one recorded during it (Java waits for the other
    /// tasks, :270, and throws at :611).
    fn has_catastrophe(&self) -> bool;

    /// `this instanceof MultiThreadPoolsQuiescingExecutor`: this executor as one, if it is one.
    ///
    /// PORT: Java tests the class (NodeEntryVisitor.java:244-245); a trait object answers here.
    fn as_multi_thread_pools(&self) -> Option<&dyn MultiThreadPoolsQuiescingExecutor> {
        None
    }

    /// The executor services this executor runs its tasks on.
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7). Blaze's Skyframe engine
    /// sets the thread budget of each fork-join pool of an evaluation
    /// (`ForkJoinPool::set_spare_thread_budget`).
    fn executor_services(&self) -> Vec<Arc<dyn ExecutorService>> {
        Vec::new()
    }
}
