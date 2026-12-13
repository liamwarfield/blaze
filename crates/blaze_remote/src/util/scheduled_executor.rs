//! `java.util.concurrent.ScheduledExecutorService` as the remote package uses it: one-shot tasks
//! after a delay, each with a `ScheduledFuture` that cancels it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// A scheduled task (`Runnable`).
pub type ScheduledTask = Box<dyn FnOnce() + Send + 'static>;

/// `ScheduledFuture<?>`: the handle of a scheduled task.
// Java: java/util/concurrent/ScheduledFuture.java ScheduledFuture
pub trait ScheduledFuture: Send + Sync {
    /// `cancel(mayInterruptIfRunning)`: the task will not run if it has not started; returns
    /// whether it was cancelled by this call.
    fn cancel(&self, may_interrupt_if_running: bool) -> bool;
}

/// `ScheduledExecutorService.schedule(command, delay, NANOSECONDS)`.
// Java: java/util/concurrent/ScheduledExecutorService.java ScheduledExecutorService
pub trait ScheduledExecutorService: Send + Sync {
    /// Schedules `command` to run after `delay_nanos` (a non-positive delay runs it at once).
    /// `Err` is the `RuntimeException` the executor throws (its message), for example the
    /// `RejectedExecutionException` of one that was shut down.
    fn schedule(
        &self,
        command: ScheduledTask,
        delay_nanos: i64,
    ) -> Result<Arc<dyn ScheduledFuture>, String>;
}

/// `System::nanoTime` as a `LongSupplier`.
pub type NanoTime = Arc<dyn Fn() -> i64 + Send + Sync>;

/// `System.nanoTime()`: nanoseconds from an arbitrary origin, monotonic.
// Java: java/lang/System.java System.nanoTime
pub fn system_nano_time() -> NanoTime {
    static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    Arc::new(|| {
        ORIGIN
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_nanos() as i64
    })
}

/// The scheduler of production code: a timer task on the crate's runtime.
///
/// PORT: Java's `retryScheduler` (`Executors.newScheduledThreadPool(1)`) runs its tasks on its
/// own thread; here a task runs on a thread of the crate's runtime after a tokio timer.
#[derive(Debug, Clone, Copy, Default)]
pub struct RuntimeScheduledExecutorService;

struct RuntimeScheduledFuture {
    cancelled: Arc<AtomicBool>,
    handle: tokio::task::AbortHandle,
}

impl ScheduledFuture for RuntimeScheduledFuture {
    fn cancel(&self, _may_interrupt_if_running: bool) -> bool {
        let first = !self.cancelled.swap(true, Ordering::SeqCst);
        self.handle.abort();
        first
    }
}

impl ScheduledExecutorService for RuntimeScheduledExecutorService {
    fn schedule(
        &self,
        command: ScheduledTask,
        delay_nanos: i64,
    ) -> Result<Arc<dyn ScheduledFuture>, String> {
        let cancelled = Arc::new(AtomicBool::new(false));
        let task_cancelled = cancelled.clone();
        let handle = crate::runtime::runtime().spawn(async move {
            tokio::time::sleep(Duration::from_nanos(delay_nanos.max(0) as u64)).await;
            if !task_cancelled.load(Ordering::SeqCst) {
                command();
            }
        });
        Ok(Arc::new(RuntimeScheduledFuture {
            cancelled,
            handle: handle.abort_handle(),
        }))
    }
}
