//! A port of Guava's `MoreExecutors.newDirectExecutorService()`: an executor service that runs
//! each task on the thread that calls `execute`.
//!
//! PORT: Guava class `DirectExecutorService`, behaviour from its documented contract and from
//! the Guava 33.5.0-jre lines a comment names; not a port of its source. Here:
//!
//! - `execute` runs the task in the caller and counts it as running while it runs; what the task
//!   throws reaches the caller, and the task no longer counts (:49-57).
//! - After `shutdown` (or `shutdownNow`, which is `shutdown` and returns an empty list, :76-80),
//!   `execute` throws a `RejectedExecutionException` (:112-119).
//! - The executor is terminated once it is shut down and no task runs (:83-87); `awaitTermination`
//!   waits for that, up to its time limit (:90-107).
//!
//! Expected values and texts come from the record
//! ~/.cache/blaze/work/i3/java-concurrent-record/record-direct.txt (sha256 ff644027…,
//! scripts/java-concurrent-record, with the install base's A-server.jar), lines 14-18.
//!
//! Left out: the `ListeningExecutorService` methods (`submit` and its listenable futures). Bazel
//! reaches them at the pin: RecursivePackageProviderBackedTargetPatternResolver.java:220 hands a
//! direct executor service to findTargetsBeneathDirectoryAsyncImpl, whose `submit` call is at
//! :311 (IncludeScanningModule.java:351, the other caller, needs `execute` only). They come with
//! the one listenable future of row 7, as row 30 of ~/.cache/blaze/work/i3/REMAINING.md; until
//! then blaze_sky_loading target_pattern_function.rs runs that path inline.

use std::any::Any;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::executor::{Executor, ExecutorService, RejectedExecutionException, Runnable};
use super::interruptible_wait::Monitor;
use crate::thread_interrupt::InterruptedException;

struct State {
    running_tasks: usize,
    shutdown: bool,
}

/// `MoreExecutors.newDirectExecutorService()`.
// Java (Guava 33.5.0-jre): com/google/common/util/concurrent/MoreExecutors.java:328 MoreExecutors.newDirectExecutorService
pub fn new_direct_executor_service() -> DirectExecutorService {
    DirectExecutorService {
        state: Monitor::new(State {
            running_tasks: 0,
            shutdown: false,
        }),
    }
}

/// `com.google.common.util.concurrent.DirectExecutorService` (see the module's PORT note).
// PORT: Guava class DirectExecutorService, behaviour from its documented contract; not a port of its source
pub struct DirectExecutorService {
    state: Arc<Monitor<State>>,
}

impl DirectExecutorService {
    /// Counts a task as running, unless the executor is shut down.
    // Java (Guava 33.5.0-jre): com/google/common/util/concurrent/DirectExecutorService.java:112 DirectExecutorService.startTask
    fn start_task(&self) {
        let mut st = self.state.lock();
        if st.shutdown {
            drop(st);
            // The message is Guava's (record-direct.txt lines 14 and 16).
            std::panic::panic_any(RejectedExecutionException {
                message: "Executor already shutdown".to_string(),
            });
        }
        st.running_tasks += 1;
    }

    /// The task no longer counts; the last one wakes the waiters for termination.
    // Java (Guava 33.5.0-jre): com/google/common/util/concurrent/DirectExecutorService.java:122 DirectExecutorService.endTask
    fn end_task(&self) {
        let mut st = self.state.lock();
        st.running_tasks -= 1;
        if st.running_tasks == 0 {
            self.state.signal_all();
        }
    }
}

impl Executor for DirectExecutorService {
    // Java (Guava 33.5.0-jre): com/google/common/util/concurrent/DirectExecutorService.java:49 DirectExecutorService.execute
    fn execute(&self, command: Runnable) {
        self.start_task();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(command));
        self.end_task();
        if let Err(payload) = result {
            std::panic::resume_unwind(payload);
        }
    }
}

impl ExecutorService for DirectExecutorService {
    // Java (Guava 33.5.0-jre): com/google/common/util/concurrent/DirectExecutorService.java:66 DirectExecutorService.shutdown
    fn shutdown(&self) {
        let mut st = self.state.lock();
        st.shutdown = true;
        if st.running_tasks == 0 {
            self.state.signal_all();
        }
    }

    // Java (Guava 33.5.0-jre): com/google/common/util/concurrent/DirectExecutorService.java:77 DirectExecutorService.shutdownNow
    fn shutdown_now(&self) -> Vec<Runnable> {
        self.shutdown();
        Vec::new()
    }

    // Java (Guava 33.5.0-jre): com/google/common/util/concurrent/DirectExecutorService.java:59 DirectExecutorService.isShutdown
    fn is_shutdown(&self) -> bool {
        self.state.lock().shutdown
    }

    // Java (Guava 33.5.0-jre): com/google/common/util/concurrent/DirectExecutorService.java:83 DirectExecutorService.isTerminated
    fn is_terminated(&self) -> bool {
        let st = self.state.lock();
        st.shutdown && st.running_tasks == 0
    }

    // Java (Guava 33.5.0-jre): com/google/common/util/concurrent/DirectExecutorService.java:90 DirectExecutorService.awaitTermination
    fn await_termination(&self, timeout: Option<Duration>) -> Result<bool, InterruptedException> {
        let deadline = timeout.and_then(|t| Instant::now().checked_add(t));
        let mut st = self.state.lock();
        // :94-97: a terminated executor answers true and a used-up time limit false before any
        // wait; only the wait sees an interrupt.
        if st.shutdown && st.running_tasks == 0 {
            return Ok(true);
        }
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return Ok(false);
        }
        self.state.wait_while_interruptibly(
            &mut st,
            |st| !(st.shutdown && st.running_tasks == 0),
            deadline,
        )
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
