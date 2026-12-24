//! `ExecutorUtil` (src/main/java/com/google/devtools/build/lib/concurrent/ExecutorUtil.java), as
//! far as its callers in Blaze use it: `uninterruptibleShutdownNow`.
//!
//! PORT: `interruptibleShutdown` and `shutdownImpl` are also ported at their user in
//! blaze_runtime (bazel_modules.rs), over an executor of that crate; `uninterruptibleShutdown`
//! and `newSlackPool` keep their lines in concurrent.rs.

use super::executor::ExecutorService;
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
