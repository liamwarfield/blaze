//! A port of `Executors.newThreadPerTaskExecutor(ThreadFactory)`: an executor that starts one
//! thread for each task, and the factory `Thread.ofVirtual().name(...).factory()`.
//!
//! PORT: JDK class `ThreadPerTaskExecutor`, behaviour from its documented contract and from the
//! JDK 25.0.1 source lines a comment names (src.zip, java/util/concurrent/
//! ThreadPerTaskExecutor.java); not a port of its structure. Bazel's factories make virtual
//! threads; Blaze starts one OS thread per task (root's definition of rr2 step 1b), and a task
//! from a virtual-thread factory runs inside `run_as_virtual_thread` with the thread's name
//! (profiler/virtual_thread.rs), so that the profiler sees the virtual thread Java has. Here:
//!
//! - `execute` and `submit` start a thread for the task at once; after `shutdown` or
//!   `shutdownNow` they throw a `RejectedExecutionException` with no message (:84-88, :219-238).
//! - `shutdown` lets the running tasks end; `shutdownNow` also interrupts every thread that
//!   runs a task, and returns an empty list (:112-119, :131-141). The executor is terminated
//!   once it is shut down and its last thread has ended (:95-106, :207-214).
//! - `submit` gives back a [`FutureTask`] run by the task's own thread, so that `cancel(true)`
//!   interrupts that thread (`ThreadBoundFuture`, :304-328). `submit` of a `Runnable` is
//!   `submit` of `Executors.callable(task)` (:269; RemoteExecutionCache.java:269 calls it).
//!   A cancelled task's thread leaves the executor when the task's body returns, not at the
//!   cancel, so a shut-down executor terminates only then (:325-332, :207-213; with platform
//!   and with virtual threads in the record
//!   ~/.cache/blaze/work/i3/java-concurrent-record/names-2026-12-24/record-names.txt, sha256
//!   8c07264b…, lines 38-39).
//! - `close` shuts down and waits for termination; the first interrupt while it waits
//!   interrupts the threads, the wait goes on, and the interrupt is set again at the end
//!   (:166-191).
//! - A task given to `execute` that throws ends its thread; the thread leaves the executor
//!   first, then the throwable goes to the thread's uncaught exception handler (:289-296).
//!
//! Expected values come from the record ~/.cache/blaze/work/remote-9/jdk-thread-per-task/
//! record.txt (sha256 74dcfa7e…, scripts/jdk-thread-per-task-probe, the oracle's embedded JDK
//! 25.0.2), as each test names.
//!
//! Left out: `invokeAll`, `invokeAny`, `threads()`, `threadCount()`, `submit(Runnable, result)`
//! (no caller at the pin uses them on these executors).

use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::executor::{Executor, ExecutorService, RejectedExecutionException, Runnable};
use super::fork_join_pool::Callable;
use super::future_task::{FutureTask, callable};
use super::interruptible_wait::Monitor;
use super::thread_pool_executor::ThreadFactory;
use crate::thread_interrupt::{self, InterruptedException, ThreadInterrupt};

/// The factory of `Thread.ofVirtual().name(name).factory()` (every thread named `name`) or of
/// `Thread.ofVirtual().name(prefix, start).factory()` (the `n`-th thread, from 0, named
/// `prefix` followed by `start + n`). Its threads are virtual threads.
// Java (JDK 25.0.1): java.base java/lang/ThreadBuilders.java:310 ThreadBuilders.BaseThreadFactory.nextThreadName
// Java (JDK 25.0.1): java.base java/lang/ThreadBuilders.java:371 ThreadBuilders.VirtualThreadFactory
pub struct VirtualThreadFactory {
    name: String,
    /// The next counter value; `None` for a name without a counter.
    counter: Option<AtomicU64>,
}

impl VirtualThreadFactory {
    /// `name(name)`: every thread is named `name`.
    // Java (JDK 25.0.1): java.base java/lang/ThreadBuilders.java:79 ThreadBuilders.BaseThreadBuilder.setName
    pub fn named(name: impl Into<String>) -> VirtualThreadFactory {
        VirtualThreadFactory {
            name: name.into(),
            counter: None,
        }
    }

    /// `name(prefix, start)`: the threads are named `prefix` followed by `start`, `start + 1`,
    /// and so on. Java refuses a negative `start` (:86-87); the type refuses it here.
    // Java (JDK 25.0.1): java.base java/lang/ThreadBuilders.java:84 ThreadBuilders.BaseThreadBuilder.setName
    pub fn with_counter(prefix: impl Into<String>, start: u64) -> VirtualThreadFactory {
        VirtualThreadFactory {
            name: prefix.into(),
            counter: Some(AtomicU64::new(start)),
        }
    }
}

impl ThreadFactory for VirtualThreadFactory {
    fn new_thread_name(&self) -> String {
        match &self.counter {
            Some(counter) => format!("{}{}", self.name, counter.fetch_add(1, Ordering::SeqCst)),
            None => self.name.clone(),
        }
    }

    fn is_virtual(&self) -> bool {
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RunState {
    Running,
    Shutdown,
    Terminated,
}

/// A thread of the executor, from its start until its task has ended.
enum Slot {
    /// Started, not yet running: whether an interrupt (`shutdownNow`) came meanwhile. Java's
    /// `Thread.interrupt` of a started thread sets its status at once.
    Starting { interrupted: bool },
    /// Running its task.
    Running(ThreadInterrupt),
}

struct State {
    run_state: RunState,
    threads: HashMap<u64, Slot>,
    next_id: u64,
}

struct Inner {
    factory: Box<dyn ThreadFactory>,
    state: Arc<Monitor<State>>,
}

/// `Executors.newThreadPerTaskExecutor(threadFactory)`.
// Java (JDK 25.0.1): java.base java/util/concurrent/Executors.java:248 Executors.newThreadPerTaskExecutor
pub fn new_thread_per_task_executor(
    thread_factory: Box<dyn ThreadFactory>,
) -> ThreadPerTaskExecutor {
    ThreadPerTaskExecutor {
        inner: Arc::new(Inner {
            factory: thread_factory,
            state: Monitor::new(State {
                run_state: RunState::Running,
                threads: HashMap::new(),
                next_id: 0,
            }),
        }),
    }
}

/// `java.util.concurrent.ThreadPerTaskExecutor` (see the module's PORT note).
// PORT: JDK class ThreadPerTaskExecutor, behaviour from its documented contract; not a port of its source
pub struct ThreadPerTaskExecutor {
    inner: Arc<Inner>,
}

/// The panic of a rejection: `new RejectedExecutionException()`, whose message is null (the
/// record's `reject` rows: `[null]`).
fn reject() -> ! {
    std::panic::panic_any(RejectedExecutionException {
        message: String::new(),
    })
}

impl Inner {
    /// Adds a thread for `body` and starts it, unless the executor is shut down.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPerTaskExecutor.java:219 ThreadPerTaskExecutor.start
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPerTaskExecutor.java:84 ThreadPerTaskExecutor.ensureNotShutdown
    fn start(self: &Arc<Inner>, body: Box<dyn FnOnce() + Send + 'static>) {
        let id = {
            let mut st = self.state.lock();
            if st.run_state != RunState::Running {
                drop(st);
                reject();
            }
            let id = st.next_id;
            st.next_id += 1;
            st.threads.insert(id, Slot::Starting { interrupted: false });
            id
        };
        let name = self.factory.new_thread_name();
        let is_virtual = self.factory.is_virtual();
        let inner = Arc::clone(self);
        let thread_name = name.clone();
        let spawned = std::thread::Builder::new().name(name).spawn(move || {
            if is_virtual {
                crate::profiler::virtual_thread::run_as_virtual_thread(&thread_name, || {
                    inner.run_thread(id, body)
                })
            } else {
                inner.run_thread(id, body)
            }
        });
        if let Err(e) = spawned {
            // Java's `Thread.start` failure is an `OutOfMemoryError` thrown to the caller; the
            // thread leaves the executor first (:229-233).
            self.task_complete(id);
            std::panic::panic_any(super::throwable::JavaError {
                class_name: "java.lang.OutOfMemoryError".to_string(),
                message: Some(format!("unable to create native thread: {e}")),
            });
        }
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPerTaskExecutor.java:289 ThreadPerTaskExecutor.TaskRunner.run
    fn run_thread(&self, id: u64, body: Box<dyn FnOnce() + Send + 'static>) {
        {
            let mut st = self.state.lock();
            let interrupted = matches!(
                st.threads.get(&id),
                Some(Slot::Starting { interrupted: true })
            );
            st.threads
                .insert(id, Slot::Running(ThreadInterrupt::current()));
            if interrupted {
                thread_interrupt::interrupt_current();
            }
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body));
        // The thread leaves the executor however the task ended (:292-294), before its
        // throwable reaches the uncaught exception handler.
        self.task_complete(id);
        if let Err(payload) = result {
            crate::uncaught_exception::handle_uncaught_exception(
                &*payload,
                crate::uncaught_exception::CrashContextKind::Halt,
            );
        }
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPerTaskExecutor.java:207 ThreadPerTaskExecutor.taskComplete
    fn task_complete(&self, id: u64) {
        let mut st = self.state.lock();
        st.threads.remove(&id);
        if st.run_state == RunState::Shutdown {
            self.try_terminate(&mut st);
        }
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPerTaskExecutor.java:95 ThreadPerTaskExecutor.tryTerminate
    fn try_terminate(&self, st: &mut State) {
        if st.run_state == RunState::Shutdown && st.threads.is_empty() {
            st.run_state = RunState::Terminated;
            self.state.signal_all();
        }
    }

    /// Shuts down a running executor (and terminates it if no thread runs a task); with
    /// `interrupt_threads`, interrupts every thread that runs a task.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPerTaskExecutor.java:112 ThreadPerTaskExecutor.tryShutdownAndTerminate
    fn try_shutdown_and_terminate(&self, interrupt_threads: bool) {
        let mut to_interrupt = Vec::new();
        {
            let mut st = self.state.lock();
            if st.run_state == RunState::Running {
                st.run_state = RunState::Shutdown;
                self.try_terminate(&mut st);
            }
            if interrupt_threads {
                for slot in st.threads.values_mut() {
                    match slot {
                        Slot::Starting { interrupted } => *interrupted = true,
                        Slot::Running(interrupt) => to_interrupt.push(interrupt.clone()),
                    }
                }
            }
        }
        for interrupt in to_interrupt {
            interrupt.interrupt();
        }
    }
}

impl ThreadPerTaskExecutor {
    /// `submit(task)`: starts a thread that runs `task` as a [`FutureTask`]; the future
    /// interrupts that thread on `cancel(true)`.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPerTaskExecutor.java:259 ThreadPerTaskExecutor.submit
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPerTaskExecutor.java:304 ThreadPerTaskExecutor.ThreadBoundFuture
    pub fn submit<T: Send + 'static>(&self, task: Callable<T>) -> Arc<FutureTask<T>> {
        let future = FutureTask::new(task);
        let run = Arc::clone(&future);
        self.inner.start(Box::new(move || run.run()));
        future
    }

    /// `submit(task)` of a `Runnable`: [`submit`](Self::submit) of `Executors.callable(task)`.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPerTaskExecutor.java:269 ThreadPerTaskExecutor.submit
    pub fn submit_runnable(&self, task: Runnable) -> Arc<FutureTask<()>> {
        self.submit(callable(task))
    }

    /// `close()`: shuts down and waits until the executor is terminated. The first interrupt
    /// of the waiting thread interrupts the executor's threads; the wait goes on, and the
    /// interrupt is set again once it is over.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPerTaskExecutor.java:188 ThreadPerTaskExecutor.close
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPerTaskExecutor.java:166 ThreadPerTaskExecutor.awaitTermination
    pub fn close(&self) {
        if self.is_terminated() {
            return;
        }
        self.inner.try_shutdown_and_terminate(false);
        let mut interrupted = false;
        loop {
            match self.await_termination(None) {
                Ok(true) => break,
                Ok(false) => {}
                Err(InterruptedException) => {
                    if !interrupted {
                        self.inner.try_shutdown_and_terminate(true);
                        interrupted = true;
                    }
                }
            }
        }
        if interrupted {
            thread_interrupt::interrupt_current();
        }
    }
}

impl Executor for ThreadPerTaskExecutor {
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPerTaskExecutor.java:254 ThreadPerTaskExecutor.execute
    fn execute(&self, command: Runnable) {
        self.inner.start(command);
    }
}

impl ExecutorService for ThreadPerTaskExecutor {
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPerTaskExecutor.java:131 ThreadPerTaskExecutor.shutdown
    fn shutdown(&self) {
        if !self.is_shutdown() {
            self.inner.try_shutdown_and_terminate(false);
        }
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPerTaskExecutor.java:137 ThreadPerTaskExecutor.shutdownNow
    fn shutdown_now(&self) -> Vec<Runnable> {
        if !self.is_terminated() {
            self.inner.try_shutdown_and_terminate(true);
        }
        Vec::new()
    }

    fn is_shutdown(&self) -> bool {
        self.inner.state.lock().run_state >= RunState::Shutdown
    }

    fn is_terminated(&self) -> bool {
        self.inner.state.lock().run_state == RunState::Terminated
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPerTaskExecutor.java:154 ThreadPerTaskExecutor.awaitTermination
    fn await_termination(&self, timeout: Option<Duration>) -> Result<bool, InterruptedException> {
        let deadline = timeout.and_then(|t| Instant::now().checked_add(t));
        let mut st = self.inner.state.lock();
        if st.run_state == RunState::Terminated {
            return Ok(true);
        }
        self.inner.state.wait_while_interruptibly(
            &mut st,
            |st| st.run_state != RunState::Terminated,
            deadline,
        )
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
