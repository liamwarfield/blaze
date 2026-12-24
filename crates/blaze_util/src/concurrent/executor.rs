//! The executor interfaces of `java.util.concurrent` that the classes of this module use.
//!
//! PORT: JDK interfaces `Executor` and `ExecutorService` and class
//! `RejectedExecutionException`, behaviour from their documented contract; not a port of their
//! source. Only the methods Bazel's executor classes at the pin call are here: `execute`,
//! `shutdown`, `shutdownNow`, `isShutdown`, `isTerminated`, `awaitTermination`. Left out:
//! `submit`, `invokeAll`, `invokeAny`, `close`.
//!
//! A Java `Runnable` throws an unchecked throwable by a Rust panic (see [`super::throwable`]),
//! and so does `execute` when it rejects a task: it panics with a
//! [`RejectedExecutionException`] payload, which a caller catches with `catch_unwind` and finds
//! again with [`super::throwable::Throwable::downcast_ref`].

use std::any::Any;
use std::fmt;
use std::time::Duration;

use crate::thread_interrupt::InterruptedException;

/// `java.lang.Runnable`: a task, run once.
pub type Runnable = Box<dyn FnOnce() + Send + 'static>;

/// `java.util.concurrent.Executor`.
// PORT: JDK class Executor, behaviour from its documented contract; not a port of its source
pub trait Executor: Send + Sync {
    /// `execute(command)`: hands `command` over to be run later, on a thread the executor
    /// chooses. An executor that refuses it panics with a [`RejectedExecutionException`].
    fn execute(&self, command: Runnable);
}

/// `java.util.concurrent.ExecutorService`, as far as Bazel's executor classes use it.
// PORT: JDK class ExecutorService, behaviour from its documented contract; not a port of its source
pub trait ExecutorService: Executor {
    /// `shutdown()`: tasks submitted before run, no new task is accepted; does not wait.
    fn shutdown(&self);

    /// `shutdownNow()`: no new task is accepted, the threads running tasks are interrupted, and
    /// the tasks not yet started are taken out of the queue; does not wait. What it returns is
    /// the implementation's: a `ThreadPoolExecutor` returns the tasks it took out, a
    /// `ForkJoinPool` cancels them and returns none.
    fn shutdown_now(&self) -> Vec<Runnable>;

    /// `isShutdown()`.
    fn is_shutdown(&self) -> bool;

    /// `isTerminated()`: shut down, and every task has completed.
    fn is_terminated(&self) -> bool;

    /// `awaitTermination(timeout, unit)`: blocks until every task has completed after a
    /// shutdown, the timeout passes (`Ok(false)`), or the thread is interrupted (`Err`). `None`
    /// waits without a limit (Bazel's `Integer.MAX_VALUE` seconds).
    fn await_termination(&self, timeout: Option<Duration>) -> Result<bool, InterruptedException>;

    /// `executorService instanceof ForkJoinPool` (`AbstractQueueVisitor.createWithExecutorService`).
    fn is_fork_join_pool(&self) -> bool {
        false
    }

    /// The service itself, for a caller that needs its concrete class.
    fn as_any(&self) -> &dyn Any;
}

/// `java.util.concurrent.RejectedExecutionException`: the payload of the panic of an
/// [`Executor::execute`] that rejects its task.
// PORT: JDK class RejectedExecutionException, behaviour from its documented contract; not a port of its source
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RejectedExecutionException {
    /// `getMessage()`.
    pub message: String,
}

impl fmt::Display for RejectedExecutionException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "java.util.concurrent.RejectedExecutionException: {}",
            self.message
        )
    }
}
