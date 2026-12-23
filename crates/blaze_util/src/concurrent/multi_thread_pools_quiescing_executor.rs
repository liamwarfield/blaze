//! Port of `MultiThreadPoolsQuiescingExecutor`: an executor that can execute tasks in multiple
//! independent thread pools.

use super::executor::Runnable;
use super::quiescing_executor::QuiescingExecutor;

/// The types of thread pools to use.
// Java: com/google/devtools/build/lib/concurrent/MultiThreadPoolsQuiescingExecutor.java:19 MultiThreadPoolsQuiescingExecutor.ThreadPoolType
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThreadPoolType {
    /// Suitable for CPU-heavy tasks. Ideally the number of threads is close to the machine's
    /// number of cores.
    CpuHeavy,
    /// Reserved for execution-phase tasks.
    ExecutionPhase,
    Regular,
}

/// An executor that can execute tasks in multiple independent thread pools.
///
/// PORT: Java overloads `execute`; here the two forms that take a pool type are
/// [`MultiThreadPoolsQuiescingExecutor::execute_in_pool`] and
/// [`MultiThreadPoolsQuiescingExecutor::execute_in`], beside [`super::executor::Executor::execute`].
// Java: com/google/devtools/build/lib/concurrent/MultiThreadPoolsQuiescingExecutor.java:17 MultiThreadPoolsQuiescingExecutor
pub trait MultiThreadPoolsQuiescingExecutor: QuiescingExecutor {
    /// Execute the runnable, taking into consideration the preferred thread pool type.
    ///
    /// WARNING: it is the developer's responsibility to check that the appropriate thread pool is
    /// present.
    ///
    /// `should_stall_awaiting_signal`: whether the execution of the runnable should be stalled.
    /// No-op if the go ahead signal is already given.
    // Java: com/google/devtools/build/lib/concurrent/MultiThreadPoolsQuiescingExecutor.java:37 MultiThreadPoolsQuiescingExecutor.execute
    fn execute_in_pool(
        &self,
        runnable: Runnable,
        thread_pool_type: ThreadPoolType,
        should_stall_awaiting_signal: bool,
    );

    /// [`execute_in_pool`](Self::execute_in_pool), calling `on_stall` if it holds `runnable`
    /// until the go-ahead, before it queues it: under the lock that
    /// [`launch_queued_up_execution_phase_tasks`](Self::launch_queued_up_execution_phase_tasks)
    /// and [`take_stalled_runnables_for_drop`](Self::take_stalled_runnables_for_drop) take, so
    /// before the runnable can be launched or taken. The default reports nothing: an executor
    /// that holds runnables back overrides it (else the caller counts such a runnable as queued,
    /// and waits for it).
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7). Skyframe's evaluator
    /// keeps an account of its tasks and counts one that waits for the go-ahead apart
    /// (blaze_skyframe evaluator.rs `Run::task_stalled`; review of 58a, P14-3).
    fn execute_in_pool_noting_stall(
        &self,
        runnable: Runnable,
        thread_pool_type: ThreadPoolType,
        should_stall_awaiting_signal: bool,
        on_stall: &mut dyn FnMut(),
    ) {
        let _ = on_stall;
        self.execute_in_pool(runnable, thread_pool_type, should_stall_awaiting_signal);
    }

    /// `execute(runnable, threadPoolType)`: not stalled.
    // Java: com/google/devtools/build/lib/concurrent/MultiThreadPoolsQuiescingExecutor.java:39 MultiThreadPoolsQuiescingExecutor.execute
    fn execute_in(&self, runnable: Runnable, thread_pool_type: ThreadPoolType) {
        self.execute_in_pool(
            runnable,
            thread_pool_type,
            /* should_stall_awaiting_signal= */ false,
        );
    }

    /// Begin executing execution phase tasks.
    ///
    /// The execution phase tasks sent to this executor will be queued up until this method is
    /// called. This is called exactly once per build.
    ///
    /// Skymeld-only.
    // Java: com/google/devtools/build/lib/concurrent/MultiThreadPoolsQuiescingExecutor.java:51 MultiThreadPoolsQuiescingExecutor.launchQueuedUpExecutionPhaseTasks
    fn launch_queued_up_execution_phase_tasks(&self);

    /// Only true when in Skymeld mode.
    // Java: com/google/devtools/build/lib/concurrent/MultiThreadPoolsQuiescingExecutor.java:54 MultiThreadPoolsQuiescingExecutor.hasSeparatePoolForExecutionTasks
    fn has_separate_pool_for_execution_tasks(&self) -> bool;

    /// Takes the runnables stalled until the go-ahead out of the executor, without giving the
    /// go-ahead: later stalled runnables are still held. The caller drops them unrun. Empty once
    /// the go-ahead was given (the runnables were launched), and for an executor that stalls
    /// nothing.
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7; restart plan erratum 14).
    /// Java leaves a runnable that never gets the go-ahead in its list, unrun, when the
    /// evaluation ends; the engine counts its stalled tasks until they end
    /// (blaze_skyframe evaluator.rs `CountedTask`), so it drops them at the evaluation's
    /// quiescence.
    fn take_stalled_runnables_for_drop(&self) -> Vec<Runnable> {
        Vec::new()
    }
}
