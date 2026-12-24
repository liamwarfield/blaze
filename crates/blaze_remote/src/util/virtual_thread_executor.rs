//! The executor Bazel's remote package builds with
//! `Executors.newThreadPerTaskExecutor(Thread.ofVirtual().name(prefix, 0).factory())` (wrapped
//! in `MoreExecutors.listeningDecorator` at most sites), for the async tasks of this crate.
//!
//! PORT: JDK class ThreadPerTaskExecutor, behaviour from its documented contract and from the
//! record `~/.cache/blaze/work/remote-9/jdk-thread-per-task/record.txt` (sha256
//! 74dcfa7e3045ee828b68887a96e1cc1ad7fe0dd354c0b3a3fbfa8e9c0dbbbc71,
//! scripts/jdk-thread-per-task-probe); not a port of its source. This is the async counterpart:
//! a task is a future of this crate, not a thread. The thread form, for the synchronous crates and
//! for `RemoteExecutionService.backgroundTaskExecutor` (remote_execution_service.rs, whose task
//! blocks), is blaze_util's.
//!
//! What the record and the contract give, and the port keeps:
//! - each task is a thread of its own, named `<prefix><n>` with `n` counting from 0 per executor
//!   (record, `names counter`); a rejected task takes no number;
//! - after `shutdown` or `shutdownNow` a new task is rejected with a
//!   `RejectedExecutionException` that has no message (record, every `reject` line, plain and
//!   decorated, `submit` and `execute` alike);
//! - `shutdown` lets the running tasks finish; `shutdownNow` interrupts them: a task blocked in a
//!   wait ends with an `InterruptedException`, which the submitter's future fails with (record,
//!   `sleep`);
//! - `awaitTermination` returns once the executor is shut down and every task has ended
//!   (record, `await`).
//!
//! PORT: Java starts the thread at `submit`, and the task runs whether or not anyone waits for
//! it. Here the task is the future `submit` gives back: it is counted from `submit` on, it runs
//! while its caller polls it, and dropping it ends the task (it stops being counted). The
//! interrupt of `shutdown_now` is the abort of the future at its next poll: the future fails
//! with [`errors::interrupted`] wherever it waits (the Java task's blocking points are cited by
//! each caller). Each poll runs as the virtual thread of the task's name
//! (`run_as_virtual_thread`), whose per-thread profiler state starts afresh at each poll.

use std::collections::HashMap;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};

use futures::future::{AbortHandle, AbortRegistration, Abortable};
use parking_lot::{Condvar, Mutex};

use crate::common::errors;

/// A thread-per-task executor of async tasks.
pub struct VirtualThreadExecutor {
    /// The name prefix of the factory (`Thread.ofVirtual().name(prefix, 0)`).
    prefix: &'static str,
    /// The counter of the factory: the number of the next task's name.
    next_thread: AtomicU64,
    state: Mutex<State>,
    /// Signalled when the last running task ends after a shutdown, and at the shutdown itself.
    terminated: Condvar,
}

struct State {
    /// `isShutdown()`.
    shutdown: bool,
    /// The running tasks, by number, with the handle that cancels each.
    running: HashMap<u64, AbortHandle>,
}

/// The `RejectedExecutionException` of a task submitted after a shutdown: unchecked, and
/// without a message.
fn rejected_execution_exception() -> io::Error {
    crate::authandtls::google_json::runtime_exception_without_message(
        "java.util.concurrent.RejectedExecutionException",
    )
}

impl VirtualThreadExecutor {
    /// `Executors.newThreadPerTaskExecutor(Thread.ofVirtual().name(prefix, 0).factory())`.
    pub fn new(prefix: &'static str) -> Arc<VirtualThreadExecutor> {
        Arc::new(VirtualThreadExecutor {
            prefix,
            next_thread: AtomicU64::new(0),
            state: Mutex::new(State {
                shutdown: false,
                running: HashMap::new(),
            }),
            terminated: Condvar::new(),
        })
    }

    /// `submit(task)`: the task's outcome. After a shutdown the outcome is a
    /// `RejectedExecutionException` (Java throws it from `submit`; see the callers for where it
    /// ends). A task cancelled by [`VirtualThreadExecutor::shutdown_now`] fails with
    /// [`errors::interrupted`].
    pub fn submit<'a, T: 'a, F>(
        self: &Arc<Self>,
        task: F,
    ) -> impl Future<Output = io::Result<T>> + Send + use<'a, T, F>
    where
        F: Future<Output = io::Result<T>> + Send + 'a,
    {
        let registered = self.register();
        async move {
            let (running, registration) = registered?;
            let task = MarkedAsVirtualThread {
                name: running.name.clone(),
                task: Box::pin(task),
            };
            let outcome = match Abortable::new(task, registration).await {
                Ok(outcome) => outcome,
                Err(_aborted) => Err(errors::interrupted()),
            };
            drop(running);
            outcome
        }
    }

    /// Counts a new task, or rejects it after a shutdown.
    fn register(self: &Arc<Self>) -> io::Result<(RunningTask, AbortRegistration)> {
        let mut state = self.state.lock();
        if state.shutdown {
            return Err(rejected_execution_exception());
        }
        let number = self.next_thread.fetch_add(1, Ordering::SeqCst);
        let (handle, registration) = AbortHandle::new_pair();
        state.running.insert(number, handle);
        Ok((
            RunningTask {
                executor: self.clone(),
                number,
                name: format!("{}{number}", self.prefix),
            },
            registration,
        ))
    }

    /// `shutdown()`: running tasks go on; new ones are rejected.
    pub fn shutdown(&self) {
        let mut state = self.state.lock();
        state.shutdown = true;
        if state.running.is_empty() {
            self.terminated.notify_all();
        }
    }

    /// `shutdownNow()`: new tasks are rejected, and every running task is cancelled.
    pub fn shutdown_now(&self) {
        let mut state = self.state.lock();
        state.shutdown = true;
        for handle in state.running.values() {
            handle.abort();
        }
        if state.running.is_empty() {
            self.terminated.notify_all();
        }
    }

    /// `isShutdown()`.
    pub fn is_shutdown(&self) -> bool {
        self.state.lock().shutdown
    }

    /// `isTerminated()`: shut down, and no task is running.
    pub fn is_terminated(&self) -> bool {
        let state = self.state.lock();
        state.shutdown && state.running.is_empty()
    }

    /// `awaitTermination(Long.MAX_VALUE, NANOSECONDS)`: waits until the executor is shut down and
    /// no task is running. An interrupt of the waiting thread (`blaze_shell::thread_interrupt`)
    /// ends the wait with [`errors::interrupted`].
    pub fn await_termination(&self) -> io::Result<()> {
        let mut state = self.state.lock();
        while !(state.shutdown && state.running.is_empty()) {
            if blaze_shell::thread_interrupt::interrupted() {
                return Err(errors::interrupted());
            }
            // PORT: bounded, so that an interrupt (which cannot signal this condition variable)
            // is seen.
            self.terminated
                .wait_for(&mut state, std::time::Duration::from_millis(50));
        }
        Ok(())
    }
}

/// A counted task: dropping it (the task ended, or its future was dropped) stops the count.
struct RunningTask {
    executor: Arc<VirtualThreadExecutor>,
    number: u64,
    name: String,
}

impl Drop for RunningTask {
    fn drop(&mut self) {
        let mut state = self.executor.state.lock();
        state.running.remove(&self.number);
        if state.shutdown && state.running.is_empty() {
            self.executor.terminated.notify_all();
        }
    }
}

/// Polls `task` as the virtual thread `name`.
struct MarkedAsVirtualThread<'a, T> {
    name: String,
    task: Pin<Box<dyn Future<Output = io::Result<T>> + Send + 'a>>,
}

impl<T> Future for MarkedAsVirtualThread<'_, T> {
    type Output = io::Result<T>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        blaze_util::profiler::virtual_thread::run_as_virtual_thread(&this.name, || {
            this.task.as_mut().poll(cx)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A future that stays pending until `release` is set (polled again by its waker).
    struct Gate {
        released: Arc<std::sync::atomic::AtomicBool>,
    }

    impl Future for Gate {
        type Output = ();

        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            if self.released.load(Ordering::SeqCst) {
                Poll::Ready(())
            } else {
                // Polled again soon: the tests release from another thread.
                let waker = cx.waker().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    waker.wake();
                });
                Poll::Pending
            }
        }
    }

    /// Not in the Java tests: the tasks run as the threads `<prefix>0`, `<prefix>1`, ... (record
    /// line `names counter`).
    #[test]
    fn blaze_only_tasks_are_named_with_a_counter_from_zero() {
        let executor = VirtualThreadExecutor::new("probe-");
        let name = || async { Ok(blaze_util::profiler::virtual_thread::current_name().unwrap()) };
        let names: Vec<String> = (0..3)
            .map(|_| crate::runtime::block_on(executor.submit(name())).unwrap())
            .collect();
        assert_eq!(names, ["probe-0", "probe-1", "probe-2"]);
    }

    /// Not in the Java tests: a task submitted after `shutdown` or `shutdownNow` is rejected with
    /// a `RejectedExecutionException` without a message (record, the `reject` lines: its
    /// `toString()` is the class alone).
    #[test]
    fn blaze_only_tasks_after_shutdown_are_rejected() {
        for now in [false, true] {
            let executor = VirtualThreadExecutor::new("probe-");
            if now {
                executor.shutdown_now();
            } else {
                executor.shutdown();
            }
            let e = crate::runtime::block_on(executor.submit(async { Ok(()) })).unwrap_err();
            assert_eq!(
                errors::unchecked_exception_to_string(&e).as_deref(),
                Some("java.util.concurrent.RejectedExecutionException")
            );
            assert!(executor.is_terminated());
        }
    }

    /// Not in the Java tests: `shutdown` lets a running task finish; the executor terminates when
    /// it ends (record, `await`: false while it runs, true after).
    #[test]
    fn blaze_only_shutdown_lets_running_tasks_finish() {
        let executor = VirtualThreadExecutor::new("probe-");
        let released = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gate = Gate {
            released: released.clone(),
        };
        let task = executor.submit(async move {
            gate.await;
            Ok(7)
        });
        executor.shutdown();
        assert!(executor.is_shutdown());
        assert!(!executor.is_terminated());
        released.store(true, Ordering::SeqCst);
        assert_eq!(crate::runtime::block_on(task).unwrap(), 7);
        assert!(executor.is_terminated());
        executor.await_termination().unwrap();
    }

    /// Not in the Java tests: `shutdownNow` cancels a running task, whose future fails with an
    /// interruption (record, `sleep`: the submitter's future fails with the task's
    /// `InterruptedException`).
    #[test]
    fn blaze_only_shutdown_now_cancels_running_tasks() {
        let executor = VirtualThreadExecutor::new("probe-");
        let task = executor.submit(async {
            futures::future::pending::<()>().await;
            Ok(())
        });
        let mut task = Box::pin(task);
        crate::runtime::block_on(async {
            assert!(futures::poll!(task.as_mut()).is_pending());
        });
        executor.shutdown_now();
        let e = crate::runtime::block_on(task).unwrap_err();
        assert!(errors::is_interrupted(&e), "{e:?}");
        assert!(executor.is_terminated());
    }

    /// Not in the Java tests: `awaitTermination` waits for a running task after the shutdown,
    /// and returns once it has ended.
    #[test]
    fn blaze_only_await_termination_waits_for_running_tasks() {
        let executor = VirtualThreadExecutor::new("probe-");
        let released = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gate = Gate {
            released: released.clone(),
        };
        let task = executor.submit(async move {
            gate.await;
            Ok(())
        });
        let runner = std::thread::spawn(move || crate::runtime::block_on(task));
        executor.shutdown();
        let waiter = {
            let executor = executor.clone();
            std::thread::spawn(move || executor.await_termination())
        };
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!waiter.is_finished());
        released.store(true, Ordering::SeqCst);
        runner.join().unwrap().unwrap();
        waiter.join().unwrap().unwrap();
    }

    /// Not in the Java tests: a task whose future is dropped stops being counted, so it does not
    /// hold up termination (see the PORT note of the module).
    #[test]
    fn blaze_only_dropped_task_is_not_waited_for() {
        let executor = VirtualThreadExecutor::new("probe-");
        let task = executor.submit(async { Ok(()) });
        executor.shutdown();
        assert!(!executor.is_terminated());
        drop(task);
        assert!(executor.is_terminated());
        executor.await_termination().unwrap();
    }
}
