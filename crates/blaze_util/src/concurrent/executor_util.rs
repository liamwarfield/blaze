//! `ExecutorUtil` (src/main/java/com/google/devtools/build/lib/concurrent/ExecutorUtil.java):
//! its three shutdown methods and `newSlackPool`.
//!
//! PORT: `interruptibleShutdown` and `shutdownImpl` are also ported at their user in
//! blaze_runtime (bazel_modules.rs), over an executor of that crate, until that copy is removed
//! in favour of this one.

use std::time::Duration;

use super::executor::{ExecutorService, Runnable};
use super::synchronous_queue::SynchronousQueue;
use super::thread_pool_executor::{NameFormatThreadFactory, ThreadPoolExecutor};
use crate::thread_interrupt::InterruptedException;

/// `uninterruptibleShutdownNow(executor)`: stops the executor with `shutdownNow`, then waits for
/// it to terminate. An interrupt during the wait is noted and the wait goes on; true if there
/// was one.
// Java: com/google/devtools/build/lib/concurrent/ExecutorUtil.java:39 ExecutorUtil.uninterruptibleShutdownNow
pub fn uninterruptible_shutdown_now(executor: &dyn ExecutorService) -> bool {
    shutdown_impl(
        executor, /* shutdown_now_initially= */ true,
        /* shutdown_now_on_interrupt= */ false,
    )
}

/// `interruptibleShutdown(executor)`: shuts the executor down with `shutdown`, then waits for
/// it to terminate; an interrupt during the wait stops the executor with `shutdownNow`, and the
/// wait goes on. True if there was an interrupt.
// Java: com/google/devtools/build/lib/concurrent/ExecutorUtil.java:50 ExecutorUtil.interruptibleShutdown
pub fn interruptible_shutdown(executor: &dyn ExecutorService) -> bool {
    shutdown_impl(
        executor, /* shutdown_now_initially= */ false,
        /* shutdown_now_on_interrupt= */ true,
    )
}

/// `uninterruptibleShutdown(executor)`: shuts the executor down with `shutdown`, then waits for
/// it to terminate, so that every task ends normally; an interrupt during the wait is noted and
/// the wait goes on. True if there was an interrupt.
// Java: com/google/devtools/build/lib/concurrent/ExecutorUtil.java:65 ExecutorUtil.uninterruptibleShutdown
pub fn uninterruptible_shutdown(executor: &dyn ExecutorService) -> bool {
    shutdown_impl(
        executor, /* shutdown_now_initially= */ false,
        /* shutdown_now_on_interrupt= */ false,
    )
}

/// `newSlackPool(threads, name)`: a pool of at most `threads` threads named `name 0`,
/// `name 1`, ..., over a `SynchronousQueue`, whose threads end after three seconds without a
/// task (core threads too), and which runs a task it cannot hand to a thread in the caller.
// Java: com/google/devtools/build/lib/concurrent/ExecutorUtil.java:104 ExecutorUtil.newSlackPool
pub fn new_slack_pool(threads: usize, name: &str) -> ThreadPoolExecutor {
    let pool = ThreadPoolExecutor::with_handler(
        threads,
        threads,
        Duration::from_secs(3),
        Box::new(SynchronousQueue::new()),
        Box::new(NameFormatThreadFactory::new(format!("{name} %d"))),
        Box::new(|r: Runnable, _: &ThreadPoolExecutor| r()),
    );
    pool.allow_core_thread_time_out(true);
    pool
}

// Java: com/google/devtools/build/lib/concurrent/ExecutorUtil.java:69 ExecutorUtil.shutdownImpl
fn shutdown_impl(
    executor: &dyn ExecutorService,
    shutdown_now_initially: bool,
    shutdown_now_on_interrupt: bool,
) -> bool {
    crate::check_state!(!executor.is_shutdown());
    if shutdown_now_initially {
        executor.shutdown_now();
    } else {
        executor.shutdown();
    }
    let mut interrupted = false;
    loop {
        // `awaitTermination(Long.MAX_VALUE, SECONDS)`: no limit.
        match executor.await_termination(None) {
            Ok(_) => break,
            Err(InterruptedException) => {
                if shutdown_now_on_interrupt {
                    executor.shutdown_now();
                }
                interrupted = true;
            }
        }
    }
    interrupted
}
