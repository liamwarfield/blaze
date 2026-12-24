//! A port of `java.util.concurrent.ThreadPoolExecutor` limited to a constant thread count, with
//! the factories that give its threads their names.
//!
//! PORT: JDK class `ThreadPoolExecutor`, behaviour from its documented contract; not a port of
//! its source. Bazel's executor classes at the pin make it with `corePoolSize ==
//! maximumPoolSize` and an unbounded queue (`AbstractQueueVisitor.createExecutorService`, and
//! the tests of `AbstractQueueVisitor`), so that is the pool here:
//!
//! - `execute`: while fewer than `corePoolSize` threads were started, a new thread is started
//!   for the task, even if others are idle; after that the task is queued. After `shutdown` a
//!   task is rejected (the default `AbortPolicy`: a [`RejectedExecutionException`]).
//! - A thread runs its first task, then takes tasks from the queue (`take`). A thread starts
//!   each task with its interrupt status clear, so an interrupt meant for the idle thread (see
//!   `shutdown`) does not reach the next task; an interrupt that arrives while a task runs is
//!   the task's.
//! - A task that throws ends its thread, which a new thread replaces, and the throwable goes to
//!   the thread's uncaught exception handler ([`crate::uncaught_exception`]), as in Java.
//! - `shutdown`: queued tasks still run, no new task is accepted, idle threads are interrupted
//!   so that they stop waiting for a task; once the queue is empty every thread ends and the
//!   pool is terminated.
//! - `shutdownNow` (JDK 25.0.1 src.zip, ThreadPoolExecutor.java:1368): no new task is accepted,
//!   every started thread is interrupted, the queued tasks are taken out and returned in queue
//!   order, a thread takes no task after it, and a task a thread starts after it starts with its
//!   interrupt set; once every thread has ended the pool is terminated.
//! - `awaitTermination`, `isShutdown`, `isTerminated`, `getActiveCount`.
//!
//! Left out: `maximumPoolSize > corePoolSize` (no caller passes it: `unreachable!`), keep-alive
//! timeouts (they apply only to threads above the core size, or with `allowCoreThreadTimeOut`,
//! which Bazel does not set here), bounded queues, `prestartCoreThread`, the `beforeExecute` /
//! `afterExecute` / `terminated` hooks, the other rejection policies, and the statistics other
//! than `getActiveCount`.

use std::any::Any;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use super::blocking_queue::BlockingQueue;
use super::executor::{Executor, ExecutorService, RejectedExecutionException, Runnable};
use super::interruptible_wait::Monitor;
use crate::thread_interrupt::{self, InterruptedException, ThreadInterrupt};

/// `java.util.concurrent.ThreadFactory`, as far as it names the threads of a pool.
// PORT: JDK class ThreadFactory, behaviour from its documented contract; not a port of its source
pub trait ThreadFactory: Send + Sync {
    /// The name of the next thread (`newThread(r).getName()`).
    fn new_thread_name(&self) -> String;
}

/// `Executors.defaultThreadFactory()`: threads named `pool-<N>-thread-<M>`, where `N` counts
/// the factories made in the process and `M` the threads of this factory, both from 1.
// PORT: JDK class Executors, behaviour from its documented contract; not a port of its source
pub struct DefaultThreadFactory {
    pool_number: u64,
    thread_number: AtomicU64,
}

static POOL_NUMBER: AtomicU64 = AtomicU64::new(1);

impl DefaultThreadFactory {
    pub fn new() -> DefaultThreadFactory {
        DefaultThreadFactory {
            pool_number: POOL_NUMBER.fetch_add(1, Ordering::SeqCst),
            thread_number: AtomicU64::new(1),
        }
    }
}

impl Default for DefaultThreadFactory {
    fn default() -> Self {
        DefaultThreadFactory::new()
    }
}

impl ThreadFactory for DefaultThreadFactory {
    fn new_thread_name(&self) -> String {
        format!(
            "pool-{}-thread-{}",
            self.pool_number,
            self.thread_number.fetch_add(1, Ordering::SeqCst)
        )
    }
}

/// Guava's `new ThreadFactoryBuilder().setNameFormat(format).build()`: the `n`-th thread (from
/// 0) is named `String.format(format, n)`.
///
/// PORT: only the formats Bazel's executor classes pass are supported: one `%d`
/// (`AbstractQueueVisitor.createExecutorService`'s `poolName + " %d"`).
// PORT: Guava class ThreadFactoryBuilder, behaviour from its documented contract; not a port of its source
pub struct NameFormatThreadFactory {
    name_format: String,
    count: AtomicU64,
}

impl NameFormatThreadFactory {
    pub fn new(name_format: impl Into<String>) -> NameFormatThreadFactory {
        let name_format = name_format.into();
        if name_format.matches("%d").count() != 1 || name_format.replace("%d", "").contains('%') {
            // The only caller, `AbstractQueueVisitor::create_executor_service`, passes the pool
            // name and " %d" (AbstractQueueVisitor.java:161), and no pool name has a `%`.
            unreachable!(
                "ThreadFactoryBuilder.setNameFormat: a name format other than one %d \
                 (AbstractQueueVisitor.java:161 passes poolName + \" %d\"): {name_format:?}"
            );
        }
        NameFormatThreadFactory {
            name_format,
            count: AtomicU64::new(0),
        }
    }
}

impl ThreadFactory for NameFormatThreadFactory {
    fn new_thread_name(&self) -> String {
        let n = self.count.fetch_add(1, Ordering::SeqCst);
        self.name_format.replacen("%d", &n.to_string(), 1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RunState {
    Running,
    Shutdown,
    /// After `shutdownNow` (the JDK's `STOP`).
    Stop,
    Terminated,
}

/// One thread of the pool.
struct Worker {
    /// Held while the thread runs a task: a thread whose lock can be taken is idle.
    running: Mutex<()>,
    /// The thread's interrupt status, set when the thread starts.
    interrupt: OnceLock<ThreadInterrupt>,
}

struct PoolState {
    run_state: RunState,
    workers: Vec<Arc<Worker>>,
    /// Threads ever started (`execute` starts one while this is below the core size).
    started: usize,
    active: usize,
}

struct Pool {
    core_pool_size: usize,
    queue: Box<dyn BlockingQueue<Runnable>>,
    thread_factory: Box<dyn ThreadFactory>,
    state: Arc<Monitor<PoolState>>,
}

/// `java.util.concurrent.ThreadPoolExecutor`, fixed size (see the module's PORT note).
// PORT: JDK class ThreadPoolExecutor, behaviour from its documented contract; not a port of its source
pub struct ThreadPoolExecutor {
    pool: Arc<Pool>,
}

impl ThreadPoolExecutor {
    /// `new ThreadPoolExecutor(corePoolSize, maximumPoolSize, keepAliveTime, unit, workQueue)`,
    /// with `Executors.defaultThreadFactory()`.
    pub fn new(
        core_pool_size: usize,
        maximum_pool_size: usize,
        keep_alive_time: Duration,
        work_queue: Box<dyn BlockingQueue<Runnable>>,
    ) -> ThreadPoolExecutor {
        ThreadPoolExecutor::with_thread_factory(
            core_pool_size,
            maximum_pool_size,
            keep_alive_time,
            work_queue,
            Box::new(DefaultThreadFactory::new()),
        )
    }

    /// `new ThreadPoolExecutor(corePoolSize, maximumPoolSize, keepAliveTime, unit, workQueue,
    /// threadFactory)`.
    pub fn with_thread_factory(
        core_pool_size: usize,
        maximum_pool_size: usize,
        _keep_alive_time: Duration,
        work_queue: Box<dyn BlockingQueue<Runnable>>,
        thread_factory: Box<dyn ThreadFactory>,
    ) -> ThreadPoolExecutor {
        // The JDK's own argument checks (its documented `IllegalArgumentException`).
        crate::check_argument!(maximum_pool_size > 0 && maximum_pool_size >= core_pool_size);
        if maximum_pool_size != core_pool_size {
            // The only caller outside tests, `AbstractQueueVisitor::create_executor_service`,
            // passes the parallelism as both sizes (AbstractQueueVisitor.java:154-156); the
            // tests pass equal sizes too. blaze_remote has an executor of its own.
            unreachable!(
                "ThreadPoolExecutor.<init>: maximumPoolSize {maximum_pool_size} above \
                 corePoolSize {core_pool_size} (AbstractQueueVisitor.java:154-156 passes equal \
                 sizes)"
            );
        }
        ThreadPoolExecutor {
            pool: Arc::new(Pool {
                core_pool_size,
                queue: work_queue,
                thread_factory,
                state: Monitor::new(PoolState {
                    run_state: RunState::Running,
                    workers: Vec::new(),
                    started: 0,
                    active: 0,
                }),
            }),
        }
    }

    /// `getActiveCount()`: the threads running a task now.
    pub fn get_active_count(&self) -> usize {
        self.pool.state.lock().active
    }
}

impl Pool {
    fn reject(&self) -> ! {
        std::panic::panic_any(RejectedExecutionException {
            message: format!(
                "Task rejected from a ThreadPoolExecutor that is shut down (pool size {})",
                self.core_pool_size
            ),
        })
    }

    /// Starts a thread for `first`, with the pool's lock held.
    fn add_worker(self: &Arc<Pool>, st: &mut PoolState, first: Option<Runnable>) {
        let worker = Arc::new(Worker {
            running: Mutex::new(()),
            interrupt: OnceLock::new(),
        });
        st.workers.push(Arc::clone(&worker));
        st.started += 1;
        let pool = Arc::clone(self);
        let name = self.thread_factory.new_thread_name();
        let spawned = std::thread::Builder::new()
            .name(name)
            .spawn(move || pool.run_worker(worker, first));
        if let Err(e) = spawned {
            // Java's `Thread.start` failure is an `OutOfMemoryError` thrown by `execute`.
            st.workers.pop();
            std::panic::panic_any(super::throwable::JavaError {
                class_name: "java.lang.OutOfMemoryError".to_string(),
                message: Some(format!("unable to create native thread: {e}")),
            });
        }
    }

    fn run_worker(self: Arc<Pool>, worker: Arc<Worker>, first: Option<Runnable>) {
        let _ = worker.interrupt.set(ThreadInterrupt::current());
        let mut next = first;
        loop {
            let task = match next.take() {
                Some(task) => task,
                None => match self.get_task() {
                    Some(task) => task,
                    None => break,
                },
            };
            let running = worker.running.lock();
            // An interrupt of the idle thread is not the task's; under a stop the task starts
            // with the interrupt set. The state is read after the clear, so that a stop during
            // the clear is not lost (JDK 25.0.1 src.zip, ThreadPoolExecutor.java:1082-1086
            // `runWorker`).
            thread_interrupt::interrupted();
            {
                let mut st = self.state.lock();
                if st.run_state >= RunState::Stop {
                    thread_interrupt::interrupt_current();
                }
                st.active += 1;
            }
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task));
            self.state.lock().active -= 1;
            drop(running);
            if let Err(payload) = result {
                self.worker_exit(&worker, true);
                crate::uncaught_exception::handle_uncaught_exception(
                    &*payload,
                    crate::uncaught_exception::CrashContextKind::Halt,
                );
                return;
            }
        }
        self.worker_exit(&worker, false);
    }

    /// Takes a task from the queue; `None` when the queue is drained after `shutdown`, and at
    /// once after `shutdownNow` (JDK 25.0.1 src.zip, ThreadPoolExecutor.java:995-996 `getTask`).
    fn get_task(&self) -> Option<Runnable> {
        loop {
            let run_state = self.state.lock().run_state;
            if run_state >= RunState::Stop
                || (run_state >= RunState::Shutdown && self.queue.is_empty())
            {
                return None;
            }
            match self.queue.take() {
                Ok(task) => return Some(task),
                // Interrupted while idle (by `shutdown`): look at the state again.
                Err(InterruptedException) => continue,
            }
        }
    }

    fn worker_exit(self: &Arc<Pool>, worker: &Arc<Worker>, abruptly: bool) {
        let mut st = self.state.lock();
        st.workers.retain(|w| !Arc::ptr_eq(w, worker));
        if abruptly && st.run_state == RunState::Running {
            // A thread that died of a task's throwable is replaced.
            self.add_worker(&mut st, None);
        } else if abruptly && st.run_state == RunState::Shutdown && !self.queue.is_empty() {
            self.add_worker(&mut st, None);
        }
        self.try_terminate(&mut st);
    }

    /// Terminates a pool with no thread left that is shut down with an empty queue, or stopped
    /// (JDK 25.0.1 src.zip, ThreadPoolExecutor.java:687-691 `tryTerminate`).
    fn try_terminate(&self, st: &mut PoolState) {
        let queue_done = st.run_state == RunState::Stop
            || (st.run_state == RunState::Shutdown && self.queue.is_empty());
        if queue_done && st.workers.is_empty() {
            st.run_state = RunState::Terminated;
            self.state.signal_all();
        }
    }
}

impl Executor for ThreadPoolExecutor {
    fn execute(&self, command: Runnable) {
        let pool = &self.pool;
        let mut st = pool.state.lock();
        if st.run_state != RunState::Running {
            drop(st);
            pool.reject();
        }
        if st.started < pool.core_pool_size {
            pool.add_worker(&mut st, Some(command));
            return;
        }
        // Queued with the pool's lock held, so `shutdown` comes before (the task is rejected
        // above) or after (the task is queued, and runs).
        let offered = pool.queue.offer(command);
        crate::check_state!(offered, "an unbounded work queue refused a task");
    }
}

impl ExecutorService for ThreadPoolExecutor {
    fn shutdown(&self) {
        let pool = &self.pool;
        let mut st = pool.state.lock();
        if st.run_state == RunState::Running {
            st.run_state = RunState::Shutdown;
        }
        // Interrupt the idle threads so that they stop waiting for a task. A thread whose
        // `running` lock is free runs no task, and cannot start one while the lock is held here.
        for worker in &st.workers {
            if let Some(_idle) = worker.running.try_lock()
                && let Some(interrupt) = worker.interrupt.get()
            {
                interrupt.interrupt();
            }
        }
        pool.try_terminate(&mut st);
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:1368 ThreadPoolExecutor.shutdownNow
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:723 ThreadPoolExecutor.interruptWorkers
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:804 ThreadPoolExecutor.drainQueue
    fn shutdown_now(&self) -> Vec<Runnable> {
        let pool = &self.pool;
        let mut st = pool.state.lock();
        // The state only moves forward (`advanceRunState`, :1373, :664).
        if st.run_state < RunState::Stop {
            st.run_state = RunState::Stop;
        }
        // Every started thread is interrupted, whether it runs a task or waits for one (:1374).
        for worker in &st.workers {
            if let Some(interrupt) = worker.interrupt.get() {
                interrupt.interrupt();
            }
        }
        // The queued tasks are taken out, in queue order, and returned (:1375).
        let mut tasks = Vec::new();
        pool.queue.drain_to(&mut tasks);
        pool.try_terminate(&mut st);
        tasks
    }

    fn is_shutdown(&self) -> bool {
        self.pool.state.lock().run_state >= RunState::Shutdown
    }

    fn is_terminated(&self) -> bool {
        self.pool.state.lock().run_state == RunState::Terminated
    }

    fn await_termination(&self, timeout: Option<Duration>) -> Result<bool, InterruptedException> {
        let deadline = timeout.and_then(|t| Instant::now().checked_add(t));
        let mut st = self.pool.state.lock();
        self.pool.state.wait_while_interruptibly(
            &mut st,
            |st| st.run_state != RunState::Terminated,
            deadline,
        )
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
