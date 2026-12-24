//! A port of `java.util.concurrent.FutureTask`, the future of the executors' `submit`
//! (`ThreadPerTaskExecutor.ThreadBoundFuture`; `AbstractExecutorService.newTaskFor`).
//!
//! PORT: JDK class `FutureTask`, behaviour from its documented contract and from the JDK 25.0.1
//! source lines a comment names (src.zip, java/util/concurrent/FutureTask.java); not a port of
//! its structure. `run` runs the task once, unless the future is done; `cancel` succeeds only
//! on a future not done, and with `true` interrupts the running thread; `get` reports a
//! cancellation as such (a `CancellationException`, not wrapped) and a throw as an
//! `ExecutionException` over it.
//!
//! Also `Executors.callable(task)`, which both executors' `submit` of a `Runnable` goes through.
//!
//! Left out: the timed `get`, `runAndReset`, `done`, `set` and `setException` for subclasses
//! (no caller at the pin needs them on these futures).

use std::sync::Arc;

use parking_lot::Mutex;

use super::executor::Runnable;
use super::fork_join_pool::Callable;
use super::interruptible_wait::Monitor;
use super::throwable::Throwable;
use crate::thread_interrupt::{self, InterruptedException, ThreadInterrupt};

/// `Executors.callable(task)`, and `Executors.callable(task, null)`: a callable that runs `task`
/// and has no value (Java's `null`).
// Java (JDK 25.0.1): java.base java/util/concurrent/Executors.java:447 Executors.callable
// Java (JDK 25.0.1): java.base java/util/concurrent/Executors.java:434 Executors.callable
// Java (JDK 25.0.1): java.base java/util/concurrent/Executors.java:537 Executors.RunnableAdapter
pub fn callable(task: Runnable) -> Callable<()> {
    Box::new(move || task())
}

/// What [`FutureTask::get`] throws.
#[derive(Clone, Debug)]
pub enum FutureGetError {
    /// `InterruptedException`: the waiting thread was interrupted; its flag is cleared.
    Interrupted(InterruptedException),
    /// `CancellationException`: the task was cancelled.
    Cancellation,
    /// `ExecutionException` over what the task threw.
    Execution(Arc<Mutex<Throwable>>),
}

struct FutureState<T> {
    /// The task, until it runs.
    callable: Option<Callable<T>>,
    outcome: FutureOutcome<T>,
    /// `runner`: the thread running the task.
    runner: Option<ThreadInterrupt>,
}

enum FutureOutcome<T> {
    Pending,
    Normal(T),
    Thrown(Arc<Mutex<Throwable>>),
    Cancelled,
}

/// `java.util.concurrent.FutureTask`: a task whose outcome a caller waits for.
// PORT: JDK class FutureTask, behaviour from its documented contract; not a port of its source
pub struct FutureTask<T> {
    monitor: Arc<Monitor<FutureState<T>>>,
}

impl<T: Send + 'static> FutureTask<T> {
    /// `new FutureTask<>(callable)`.
    pub fn new(callable: Callable<T>) -> Arc<FutureTask<T>> {
        Arc::new(FutureTask {
            monitor: Monitor::new(FutureState {
                callable: Some(callable),
                outcome: FutureOutcome::Pending,
                runner: None,
            }),
        })
    }

    /// Runs the task unless the future is done (cancelled); its value or what it throws, an
    /// `Error` included, is the outcome, unless a cancel came first.
    // Java (JDK 25.0.1): java.base java/util/concurrent/FutureTask.java:318 FutureTask.run
    pub fn run(&self) {
        let callable = {
            let mut st = self.monitor.lock();
            if !matches!(st.outcome, FutureOutcome::Pending) {
                return;
            }
            st.runner = Some(ThreadInterrupt::current());
            st.callable.take().expect("a future's task runs once")
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(callable));
        let mut st = self.monitor.lock();
        st.runner = None;
        if matches!(st.outcome, FutureOutcome::Pending) {
            st.outcome = match result {
                Ok(value) => FutureOutcome::Normal(value),
                Err(payload) => {
                    FutureOutcome::Thrown(Arc::new(Mutex::new(Throwable::from_panic(payload))))
                }
            };
        }
        drop(st);
        self.monitor.signal_all();
    }

    /// `cancel(mayInterruptIfRunning)`: `false` if the task is done (completed or cancelled
    /// before); else the future is cancelled, its waiters wake, and with `true` the thread
    /// running the task is interrupted.
    // Java (JDK 25.0.1): java.base java/util/concurrent/FutureTask.java:166 FutureTask.cancel
    pub fn cancel(&self, may_interrupt_if_running: bool) -> bool {
        let mut st = self.monitor.lock();
        if !matches!(st.outcome, FutureOutcome::Pending) {
            return false;
        }
        st.outcome = FutureOutcome::Cancelled;
        let runner = if may_interrupt_if_running {
            st.runner.clone()
        } else {
            None
        };
        drop(st);
        if let Some(runner) = runner {
            runner.interrupt();
        }
        self.monitor.signal_all();
        true
    }

    /// `isDone()`.
    // Java (JDK 25.0.1): java.base java/util/concurrent/FutureTask.java:162 FutureTask.isDone
    pub fn is_done(&self) -> bool {
        !matches!(self.monitor.lock().outcome, FutureOutcome::Pending)
    }

    /// `isCancelled()`.
    // Java (JDK 25.0.1): java.base java/util/concurrent/FutureTask.java:158 FutureTask.isCancelled
    pub fn is_cancelled(&self) -> bool {
        matches!(self.monitor.lock().outcome, FutureOutcome::Cancelled)
    }

    /// `get()`: waits for the outcome. A done future answers even if the waiting thread is
    /// interrupted; else an interrupt before or during the wait ends it, the flag cleared.
    // Java (JDK 25.0.1): java.base java/util/concurrent/FutureTask.java:189 FutureTask.get
    // Java (JDK 25.0.1): java.base java/util/concurrent/FutureTask.java:457 FutureTask.awaitDone
    // Java (JDK 25.0.1): java.base java/util/concurrent/FutureTask.java:118 FutureTask.report
    pub fn get(&self) -> Result<T, FutureGetError>
    where
        T: Clone,
    {
        let mut st = self.monitor.lock();
        if matches!(st.outcome, FutureOutcome::Pending) {
            if thread_interrupt::interrupted() {
                return Err(FutureGetError::Interrupted(InterruptedException));
            }
            self.monitor
                .wait_while_interruptibly(
                    &mut st,
                    |st| matches!(st.outcome, FutureOutcome::Pending),
                    None,
                )
                .map_err(FutureGetError::Interrupted)?;
        }
        match &st.outcome {
            FutureOutcome::Normal(value) => Ok(value.clone()),
            FutureOutcome::Thrown(t) => Err(FutureGetError::Execution(Arc::clone(t))),
            FutureOutcome::Cancelled => Err(FutureGetError::Cancellation),
            FutureOutcome::Pending => {
                unreachable!("an untimed wait ends only when the future is done")
            }
        }
    }
}

impl FutureTask<()> {
    /// `new FutureTask<>(runnable, null)`: the future of a task with no value.
    // Java (JDK 25.0.1): java.base java/util/concurrent/FutureTask.java:153 FutureTask.<init>
    pub fn from_runnable(runnable: Runnable) -> Arc<FutureTask<()>> {
        FutureTask::new(callable(runnable))
    }
}
