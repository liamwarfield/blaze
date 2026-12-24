//! A port of `java.util.concurrent.ThreadPoolExecutor`, with the factories that give its threads
//! their names.
//!
//! PORT: JDK class `ThreadPoolExecutor`, behaviour from its documented contract and, where a
//! comment names them, from the JDK 25.0.1 source lines (src.zip,
//! java/util/concurrent/ThreadPoolExecutor.java); not a port of its structure. Here:
//!
//! - `execute` (:1292): while fewer than `corePoolSize` threads count, a new thread is started
//!   for the task, even if others are idle; else, while the pool runs, the task is offered to the
//!   queue; else a thread is started for it while fewer than `maximumPoolSize` threads count;
//!   else it goes to the rejection handler (default `AbortPolicy`: a
//!   [`RejectedExecutionException`]), on the calling thread. A queue that refuses at once (a
//!   `SynchronousQueue` with no idle thread) makes a pool at its maximum hand the task to the
//!   handler, which a caller-runs handler runs in the caller.
//! - A thread runs its first task, then takes tasks from the queue: `take`, or `poll` with the
//!   keep-alive time while more than `corePoolSize` threads count or core threads may time out
//!   (`allowCoreThreadTimeOut`). A thread whose `poll` found nothing ends, unless it is the last
//!   one and tasks are queued (`getTask`, :988). A thread starts each task with its interrupt
//!   status clear, so an interrupt meant for the idle thread (see `shutdown`) does not reach the
//!   next task; an interrupt that arrives while a task runs is the task's.
//! - A task that throws ends its thread, which a new thread replaces, and the throwable goes to
//!   the thread's uncaught exception handler ([`crate::uncaught_exception`]), as in Java. A
//!   thread that ends otherwise is replaced if the pool runs and fewer threads count than it
//!   keeps (`processWorkerExit`, :943).
//! - `shutdown`: queued tasks still run, no new task is accepted, idle threads are interrupted
//!   so that they stop waiting for a task; once the queue is empty every thread ends and the
//!   pool is terminated. Each step toward termination (`tryTerminate`, :684-711) that finds
//!   threads still counting interrupts one idle thread (`interruptIdleWorkers` with `ONLY_ONE`,
//!   :746-766), so a thread left waiting for a task after the last one was taken is woken when
//!   another thread ends, and the wake passes on as each thread leaves.
//! - `shutdownNow` (:1368): no new task is accepted, every started thread is interrupted, the
//!   queued tasks are taken out and returned in queue order, a thread takes no task after it,
//!   and a task a thread starts after it starts with its interrupt set; once every thread has
//!   ended the pool is terminated.
//! - `setCorePoolSize` (:1503): a smaller size interrupts the idle threads, so that the ones
//!   above it end; a larger one starts threads for the queued tasks, at most one per task and
//!   per added core thread. `setMaximumPoolSize` (:1631): a smaller size than the threads that
//!   count interrupts the idle threads, which then end. Their argument checks throw the JDK's
//!   messages.
//! - `submit` (`AbstractExecutorService`, :122, :146): the task runs as a [`FutureTask`] given
//!   to `execute`; a rejection reaches the caller.
//! - `invokeAll` (`AbstractExecutorService`, :263): each task becomes a [`FutureTask`] that is
//!   listed before it goes to `execute`, then each listed future not yet done is waited for in
//!   list order; a rejection or an interrupt of the wait cancels every listed future, with an
//!   interrupt of its runner, and leaves.
//! - `Executors.newFixedThreadPool` (Executors.java:88, :151): a pool of a fixed size over an
//!   unbounded linked queue, with no keep-alive time.
//! - `allowCoreThreadTimeOut`, `awaitTermination`, `isShutdown`, `isTerminated`,
//!   `getActiveCount`, `getPoolSize`, `getCorePoolSize`, `getMaximumPoolSize`.
//!
//! Left out, with a Bazel caller at the pin: `getTaskCount`, on a pool of this class at
//! AsynchronousTreeDeleter.java:124; the timed `invokeAny`, at StarlarkWasmModule.java:131 on
//! `Executors.newSingleThreadExecutor` (:130).
//!
//! Left out, with no caller in Bazel at the pin, by a bare-name grep of com/google/devtools/build:
//! the keep-alive time's setter and getter, `getQueue`, `prestartCoreThread`,
//! `prestartAllCoreThreads`, `purge`, `getLargestPoolSize`, and the setters and getters of the
//! handler and the factory (no hit); `submit(Runnable, result)` and `remove` (no two-argument
//! `submit` and no `remove` on an executor); the `beforeExecute` / `afterExecute` / `terminated`
//! hooks (no class extends ThreadPoolExecutor; the `beforeExecute` and `afterExecute` hits are
//! methods of actions); the JDK's other rejection policies (no hit for `DiscardPolicy` or
//! `DiscardOldestPolicy`; `CallerRunsPolicy` only in a comment, ExecutorUtil.java:106, whose pool
//! passes a lambda).

use std::any::Any;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use super::blocking_queue::BlockingQueue;
use super::executor::{Executor, ExecutorService, RejectedExecutionException, Runnable};
use super::fork_join_pool::Callable;
use super::future_task::{FutureGetError, FutureTask};
use super::interruptible_wait::Monitor;
use crate::thread_interrupt::{self, InterruptedException, ThreadInterrupt};

/// `java.util.concurrent.ThreadFactory`, as far as it names the threads of a pool.
// PORT: JDK class ThreadFactory, behaviour from its documented contract; not a port of its source
pub trait ThreadFactory: Send + Sync {
    /// The name of the next thread (`newThread(r).getName()`).
    fn new_thread_name(&self) -> String;

    /// Whether the factory's threads are virtual threads (`Thread.isVirtual()`): Blaze runs the
    /// work of such a thread on an OS thread marked as that virtual thread
    /// ([`crate::profiler::virtual_thread::run_as_virtual_thread`]).
    fn is_virtual(&self) -> bool {
        false
    }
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
/// 0) is named `String.format(format, n)`, so a format with no conversion names every thread
/// the same (record ~/.cache/blaze/work/i3/java-concurrent-record/names-2026-12-24/
/// record-names.txt, sha256 8c07264b…, lines 36-37).
///
/// PORT: the two forms Bazel passes at the pin are supported: one `%d` and no other `%`, and no
/// `%` at all (AsynchronousTreeDeleter.java:63). Any other form is unreachable (see `new`).
// PORT: Guava class ThreadFactoryBuilder, behaviour from its documented contract; not a port of its source
pub struct NameFormatThreadFactory {
    name_format: String,
    count: AtomicU64,
}

impl NameFormatThreadFactory {
    pub fn new(name_format: impl Into<String>) -> NameFormatThreadFactory {
        let name_format = name_format.into();
        let one_conversion =
            name_format.matches("%d").count() == 1 && !name_format.replace("%d", "").contains('%');
        if !one_conversion && name_format.contains('%') {
            // The 29 `setNameFormat` calls of src/main/java at the pin (grep) pass one `%d` and
            // no other `%`, or, once, no `%`:
            // - a name and " %d": AbstractQueueVisitor.java:161 (the pool name),
            //   ExecutorUtil.java:114 (executor_util.rs:58), LabelVisitor.java:256,
            //   BuildEventServiceModule.java:600 (with the transport's name; none has a `%`);
            // - a literal with one %d: BuildEventServiceUploader.java:143, FileTransport.java:76,
            //   SkyframeMemoryDumper.java:245, DynamicExecutionModule.java:88,
            //   BuildEventServiceModule.java:538, IncludeScanningModule.java:343,
            //   RemoteLeaseExtension.java:67, SkyQueryEnvironment.java:296,
            //   ParallelVisitorUtils.java:39, DiskCacheGarbageCollectorIdleTask.java:42,
            //   RemoteModule.java:201, IdleTaskManager.java:83, MemoryPressureListener.java:61,
            //   BlockWaitingModule.java:59, FilesystemValueChecker.java:237 and :667,
            //   GrpcServerImpl.java:367, PidFileWatcher.java:62, ArtifactConflictFinder.java:105,
            //   SandboxStash.java:88, IncrementalArtifactConflictFinder.java:95 and :102,
            //   IncrementalPackageRoots.java:119, TraversalInfoRootPackageExtractor.java:88;
            // - no `%`: AsynchronousTreeDeleter.java:63 ("tree-deleter").
            // The tree's callers, by a bare-name grep of `NameFormatThreadFactory` over crates/,
            // pass the same two forms: executor_util.rs:58 and abstract_queue_visitor.rs:300 (a
            // name and " %d"), `Visitor::new` in blaze_query's label_visitor.rs (a name and
            // " %d"), `IncludeScannerLifecycleManager::create_include_pool` in blaze_rules'
            // includescanning/mod.rs ("Include scanner %d").
            // Still refused here and accepted by Guava: one-argument formats such as `%s`, `%05d`
            // or one with `%%`. A format with two `%d` is refused by Guava too, at the builder:
            // `setNameFormat` formats the name once with 0 as its only argument
            // (ThreadFactoryBuilder.java:89-90), which fails for a second conversion.
            unreachable!(
                "ThreadFactoryBuilder.setNameFormat: a name format with a conversion other than \
                 one %d, which no caller at the pin passes: {name_format:?}"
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
        // With no conversion the count is not used: every thread gets the format's text.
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
    /// The JDK's worker count: threads started and not leaving. A thread stops counting when it
    /// decides to end (`get_task`), or when it dies (`worker_exit`).
    worker_count: usize,
    active: usize,
    /// Tasks that ran to their end, normally or by a throw (the JDK's `completedTaskCount` with
    /// the counts of the live workers added, ThreadPoolExecutor.java:950, :1098).
    completed_tasks: u64,
    allow_core_thread_time_out: bool,
    /// The sizes, under the pool's lock since their setters change them.
    core_pool_size: usize,
    maximum_pool_size: usize,
}

struct Pool {
    keep_alive: Duration,
    queue: Box<dyn BlockingQueue<Runnable>>,
    thread_factory: Box<dyn ThreadFactory>,
    handler: Box<dyn RejectedExecutionHandler>,
    state: Arc<Monitor<PoolState>>,
}

/// `java.util.concurrent.RejectedExecutionHandler`: what `execute` does with a task it neither
/// queues nor gives a thread, on the calling thread.
// PORT: JDK class RejectedExecutionHandler, behaviour from its documented contract; not a port of its source
pub trait RejectedExecutionHandler: Send + Sync {
    /// `rejectedExecution(r, executor)`.
    fn rejected_execution(&self, r: Runnable, executor: &ThreadPoolExecutor);
}

/// A handler written as a function, as Java's lambdas (`(r, e) -> r.run()`,
/// ExecutorUtil.java:115, IncludeScanningModule.java:344).
impl<F: Fn(Runnable, &ThreadPoolExecutor) + Send + Sync> RejectedExecutionHandler for F {
    fn rejected_execution(&self, r: Runnable, executor: &ThreadPoolExecutor) {
        self(r, executor)
    }
}

/// `ThreadPoolExecutor.AbortPolicy`, the default handler: throws a
/// [`RejectedExecutionException`].
// Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:2029 ThreadPoolExecutor.AbortPolicy.rejectedExecution
pub struct AbortPolicy;

impl RejectedExecutionHandler for AbortPolicy {
    /// The message is the JDK's: "Task <r> rejected from <executor>" (record
    /// ~/.cache/blaze/work/i3/java-concurrent-record/record.txt, sha256 9315013a…, lines 3-5).
    // PORT: text only: Java's two object strings are identities (the task's class and identity
    // hash, the pool's identity hash), which Blaze has none of; the task is written
    // `java.lang.Runnable` (a submitted task too, which Java writes as its `FutureTask`) and the
    // pool `java.util.concurrent.ThreadPoolExecutor` (see `ThreadPoolExecutor`'s `Display`).
    // The run state and the counts after it are the pool's.
    fn rejected_execution(&self, _r: Runnable, executor: &ThreadPoolExecutor) {
        std::panic::panic_any(RejectedExecutionException {
            message: format!("Task java.lang.Runnable rejected from {executor}"),
        })
    }
}

/// `Executors.newCachedThreadPool(threadFactory)`: a pool with no core threads and at most
/// `Integer.MAX_VALUE`, over a `SynchronousQueue`, whose threads end after sixty seconds without
/// a task: a task goes to an idle thread if one waits, else to a new thread.
// Java (JDK 25.0.1): java.base java/util/concurrent/Executors.java:227 Executors.newCachedThreadPool
pub fn new_cached_thread_pool(thread_factory: Box<dyn ThreadFactory>) -> ThreadPoolExecutor {
    ThreadPoolExecutor::with_thread_factory(
        0,
        i32::MAX as usize,
        Duration::from_secs(60),
        Box::new(super::synchronous_queue::SynchronousQueue::new()),
        thread_factory,
    )
}

/// `Executors.newFixedThreadPool(nThreads)`: `n_threads` core threads and the same maximum, no
/// keep-alive time, an unbounded
/// [`LinkedBlockingQueue`](super::blocking_queue::LinkedBlockingQueue) and the default thread
/// factory. A size of 0 fails in the constructor with the JDK's message
/// (record ~/.cache/blaze/work/i3/java-concurrent-record/r25-2026-12-24/record-r25.txt, sha256
/// 34b505e6…, line 47); a negative size cannot be written (`usize`, as the constructor's).
// Java (JDK 25.0.2): java.base java/util/concurrent/Executors.java:88 Executors.newFixedThreadPool
pub fn new_fixed_thread_pool(n_threads: usize) -> ThreadPoolExecutor {
    ThreadPoolExecutor::new(
        n_threads,
        n_threads,
        Duration::ZERO,
        Box::new(super::blocking_queue::LinkedBlockingQueue::new()),
    )
}

/// `Executors.newFixedThreadPool(nThreads, threadFactory)`: as [`new_fixed_thread_pool`], with
/// `thread_factory` naming the threads (record
/// ~/.cache/blaze/work/i3/java-concurrent-record/r25-2026-12-24/record-r25.txt, sha256 34b505e6…,
/// line 48).
// Java (JDK 25.0.2): java.base java/util/concurrent/Executors.java:151 Executors.newFixedThreadPool
pub fn new_fixed_thread_pool_with_factory(
    n_threads: usize,
    thread_factory: Box<dyn ThreadFactory>,
) -> ThreadPoolExecutor {
    ThreadPoolExecutor::with_thread_factory(
        n_threads,
        n_threads,
        Duration::ZERO,
        Box::new(super::blocking_queue::LinkedBlockingQueue::new()),
        thread_factory,
    )
}

/// `java.util.concurrent.ThreadPoolExecutor` (see the module's PORT note).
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
    /// threadFactory)`, with the default `AbortPolicy`.
    pub fn with_thread_factory(
        core_pool_size: usize,
        maximum_pool_size: usize,
        keep_alive_time: Duration,
        work_queue: Box<dyn BlockingQueue<Runnable>>,
        thread_factory: Box<dyn ThreadFactory>,
    ) -> ThreadPoolExecutor {
        ThreadPoolExecutor::with_handler(
            core_pool_size,
            maximum_pool_size,
            keep_alive_time,
            work_queue,
            thread_factory,
            Box::new(AbortPolicy),
        )
    }

    /// `new ThreadPoolExecutor(corePoolSize, maximumPoolSize, keepAliveTime, unit, workQueue,
    /// threadFactory, handler)`.
    pub fn with_handler(
        core_pool_size: usize,
        maximum_pool_size: usize,
        keep_alive_time: Duration,
        work_queue: Box<dyn BlockingQueue<Runnable>>,
        thread_factory: Box<dyn ThreadFactory>,
        handler: Box<dyn RejectedExecutionHandler>,
    ) -> ThreadPoolExecutor {
        // The JDK's checks, in its order and with its messages (ThreadPoolExecutor.java:1254-1262;
        // record ~/.cache/blaze/work/i3/java-concurrent-record/record-misc.txt, sha256 05dee4da…,
        // lines 23-24). The other two cannot be reached here: a size is a `usize`, never negative
        // (line 25), and the keep-alive time a `Duration` (line 26).
        crate::check_argument!(maximum_pool_size > 0, "maximumPoolSize must be positive");
        crate::check_argument!(
            maximum_pool_size >= core_pool_size,
            "maximumPoolSize must be greater than or equal to corePoolSize"
        );
        ThreadPoolExecutor {
            pool: Arc::new(Pool {
                keep_alive: keep_alive_time,
                queue: work_queue,
                thread_factory,
                handler,
                state: Monitor::new(PoolState {
                    run_state: RunState::Running,
                    workers: Vec::new(),
                    worker_count: 0,
                    active: 0,
                    completed_tasks: 0,
                    allow_core_thread_time_out: false,
                    core_pool_size,
                    maximum_pool_size,
                }),
            }),
        }
    }

    /// `allowCoreThreadTimeOut(value)`: whether core threads, too, end after the keep-alive
    /// time without a task. Turning it on interrupts the idle threads, so that they wait again
    /// with the keep-alive time.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:1609 ThreadPoolExecutor.allowCoreThreadTimeOut
    pub fn allow_core_thread_time_out(&self, value: bool) {
        // The message is the JDK's (record ~/.cache/blaze/work/i3/java-concurrent-record/
        // record.txt, sha256 9315013a…, line 2).
        crate::check_argument!(
            !(value && self.pool.keep_alive.is_zero()),
            "Core threads must have nonzero keep alive times"
        );
        let mut st = self.pool.state.lock();
        if value != st.allow_core_thread_time_out {
            st.allow_core_thread_time_out = value;
            if value {
                Pool::interrupt_idle_workers(&st);
            }
        }
    }

    /// `getCompletedTaskCount()`: the tasks that ran to their end, normally or by a throw.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:1853 ThreadPoolExecutor.getCompletedTaskCount
    pub fn get_completed_task_count(&self) -> u64 {
        self.pool.state.lock().completed_tasks
    }

    /// `getPoolSize()`: the threads of the pool, 0 once it is terminated.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:1771 ThreadPoolExecutor.getPoolSize
    pub fn get_pool_size(&self) -> usize {
        let st = self.pool.state.lock();
        if st.run_state == RunState::Terminated {
            0
        } else {
            st.workers.len()
        }
    }

    /// `getActiveCount()`: the threads running a task now.
    pub fn get_active_count(&self) -> usize {
        self.pool.state.lock().active
    }

    /// `setCorePoolSize(corePoolSize)`: with more threads than the new size the idle ones are
    /// interrupted, so that those above it end when their wait for a task times out; with a
    /// larger size, threads start for the queued tasks, at most one per added core thread and
    /// per queued task, until the queue is empty.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:1503 ThreadPoolExecutor.setCorePoolSize
    pub fn set_core_pool_size(&self, core_pool_size: i32) {
        // The messages are the JDK's (record ~/.cache/blaze/work/i3/java-concurrent-record/
        // record-direct.txt, sha256 ff644027…, lines 22 and 21).
        crate::check_argument!(core_pool_size >= 0, "corePoolSize must be non-negative");
        let core_pool_size = core_pool_size as usize;
        let maximum_pool_size = self.pool.state.lock().maximum_pool_size;
        crate::check_argument!(
            core_pool_size <= maximum_pool_size,
            "corePoolSize must be less than or equal to maximumPoolSize"
        );
        let pool = &self.pool;
        let mut st = pool.state.lock();
        let previous = st.core_pool_size;
        st.core_pool_size = core_pool_size;
        if st.worker_count > core_pool_size {
            Pool::interrupt_idle_workers(&st);
        } else if core_pool_size > previous {
            // :1514-1520.
            let mut k = (core_pool_size - previous).min(pool.queue.size());
            while k > 0 {
                k -= 1;
                if pool.add_worker(&mut st, None, true).is_err() || pool.queue.is_empty() {
                    break;
                }
            }
        }
    }

    /// `getCorePoolSize()`.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:1532 ThreadPoolExecutor.getCorePoolSize
    pub fn get_core_pool_size(&self) -> usize {
        self.pool.state.lock().core_pool_size
    }

    /// `setMaximumPoolSize(maximumPoolSize)`: with more threads than the new size the idle ones
    /// are interrupted, and those above it end.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:1631 ThreadPoolExecutor.setMaximumPoolSize
    pub fn set_maximum_pool_size(&self, maximum_pool_size: i32) {
        // The messages are the JDK's (record ~/.cache/blaze/work/i3/java-concurrent-record/
        // record-direct.txt, sha256 ff644027…, lines 20 and 19).
        crate::check_argument!(maximum_pool_size > 0, "maximumPoolSize must be positive");
        let maximum_pool_size = maximum_pool_size as usize;
        let core_pool_size = self.pool.state.lock().core_pool_size;
        crate::check_argument!(
            maximum_pool_size >= core_pool_size,
            "maximumPoolSize must be greater than or equal to corePoolSize"
        );
        let mut st = self.pool.state.lock();
        st.maximum_pool_size = maximum_pool_size;
        if st.worker_count > maximum_pool_size {
            Pool::interrupt_idle_workers(&st);
        }
    }

    /// `getMaximumPoolSize()`.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:1648 ThreadPoolExecutor.getMaximumPoolSize
    pub fn get_maximum_pool_size(&self) -> usize {
        self.pool.state.lock().maximum_pool_size
    }

    /// `submit(task)`: the task runs as a [`FutureTask`] given to `execute`, whose rejection
    /// reaches the caller.
    // Java (JDK 25.0.1): java.base java/util/concurrent/AbstractExecutorService.java:146 AbstractExecutorService.submit
    // Java (JDK 25.0.1): java.base java/util/concurrent/AbstractExecutorService.java:113 AbstractExecutorService.newTaskFor
    pub fn submit<T: Send + 'static>(&self, task: Callable<T>) -> Arc<FutureTask<T>> {
        self.execute_future(FutureTask::new(task))
    }

    /// `submit(task)` of a `Runnable`: its future has no value.
    // Java (JDK 25.0.1): java.base java/util/concurrent/AbstractExecutorService.java:122 AbstractExecutorService.submit
    // Java (JDK 25.0.1): java.base java/util/concurrent/AbstractExecutorService.java:98 AbstractExecutorService.newTaskFor
    pub fn submit_runnable(&self, task: Runnable) -> Arc<FutureTask<()>> {
        self.execute_future(FutureTask::from_runnable(task))
    }

    /// `invokeAll(tasks)`: the futures of the tasks, in their order, each done. A task that threw
    /// or was cancelled does not end the wait; its future holds the outcome (record
    /// ~/.cache/blaze/work/i3/java-concurrent-record/r25-2026-12-24/record-r25.txt, sha256
    /// 34b505e6…, lines 41-44). An interrupt of the waiting thread cancels every future, with an
    /// interrupt of its runner, and ends with `InterruptedException`, the flag cleared (line 45);
    /// a rejection cancels them the same way and leaves as the handler threw it (line 46).
    ///
    /// `T: Clone` is the bound of [`FutureTask::get`], which the wait calls; the value it returns
    /// is not used.
    // Java (JDK 25.0.2): java.base java/util/concurrent/AbstractExecutorService.java:263 AbstractExecutorService.invokeAll
    pub fn invoke_all<T: Clone + Send + 'static>(
        &self,
        tasks: Vec<Callable<T>>,
    ) -> Result<Vec<Arc<FutureTask<T>>>, InterruptedException> {
        let mut futures: Vec<Arc<FutureTask<T>>> = Vec::with_capacity(tasks.len());
        // Anything thrown while the futures are made and executed, or while they are waited for,
        // cancels every future listed so far and leaves (:281-284, `cancelAll` :336 and :341):
        // a rejection (a panic of `execute`) and the wait's InterruptedException. A future is
        // listed before `execute` sees it (:269-271), so a refused task's future is cancelled
        // too.
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for t in tasks {
                let f = FutureTask::new(t);
                futures.push(Arc::clone(&f));
                self.execute_future(f);
            }
            // In list order, a future not yet done is waited for; its cancellation or what its
            // task threw is not this call's to report (:273-279).
            for f in &futures {
                if !f.is_done() {
                    match f.get() {
                        Ok(_)
                        | Err(FutureGetError::Cancellation)
                        | Err(FutureGetError::Execution(_)) => {}
                        Err(FutureGetError::Interrupted(e)) => return Err(e),
                    }
                }
            }
            Ok(())
        }));
        match outcome {
            Ok(Ok(())) => Ok(futures),
            Ok(Err(e)) => {
                for f in &futures {
                    f.cancel(true);
                }
                Err(e)
            }
            Err(payload) => {
                for f in &futures {
                    f.cancel(true);
                }
                std::panic::resume_unwind(payload)
            }
        }
    }

    /// Gives `future` to `execute` and returns it: the end of each `submit`
    /// (AbstractExecutorService.java:125-126, :149-150).
    fn execute_future<T: Send + 'static>(&self, future: Arc<FutureTask<T>>) -> Arc<FutureTask<T>> {
        let run = Arc::clone(&future);
        self.execute(Box::new(move || run.run()));
        future
    }
}

impl Pool {
    /// Starts a thread for `first`, with the pool's lock held, unless the run state or the
    /// thread count (below `corePoolSize` with `core`, else below `maximumPoolSize`) forbids it;
    /// then `first` comes back.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:847 ThreadPoolExecutor.addWorker
    fn add_worker(
        self: &Arc<Pool>,
        st: &mut PoolState,
        first: Option<Runnable>,
        core: bool,
    ) -> Result<(), Option<Runnable>> {
        // After `shutdown` only a thread with no task of its own for a queue that is not empty;
        // after `shutdownNow` none (:851-855).
        if st.run_state >= RunState::Shutdown
            && (st.run_state >= RunState::Stop || first.is_some() || self.queue.is_empty())
        {
            return Err(first);
        }
        let limit = if core {
            st.core_pool_size
        } else {
            st.maximum_pool_size
        };
        if st.worker_count >= limit {
            return Err(first);
        }
        st.worker_count += 1;
        let worker = Arc::new(Worker {
            running: Mutex::new(()),
            interrupt: OnceLock::new(),
        });
        st.workers.push(Arc::clone(&worker));
        let pool = Arc::clone(self);
        let name = self.thread_factory.new_thread_name();
        let spawned = std::thread::Builder::new()
            .name(name)
            .spawn(move || pool.run_worker(worker, first));
        if let Err(e) = spawned {
            // Java's `Thread.start` failure is an `OutOfMemoryError` thrown by `execute`; the
            // thread stops counting first (`addWorkerFailed`).
            st.workers.pop();
            st.worker_count -= 1;
            self.try_terminate(st);
            std::panic::panic_any(super::throwable::JavaError {
                class_name: "java.lang.OutOfMemoryError".to_string(),
                message: Some(format!("unable to create native thread: {e}")),
            });
        }
        Ok(())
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
            {
                let mut st = self.state.lock();
                st.active -= 1;
                // Counted however the task ended (:1098, in the `finally`).
                st.completed_tasks += 1;
            }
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

    /// Takes a task from the queue; `None` when the thread is to end: the queue is drained after
    /// `shutdown`, at once after `shutdownNow`, or its `poll` with the keep-alive time found
    /// nothing (and it is not the last thread with tasks queued). A thread that ends stops
    /// counting here.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:988 ThreadPoolExecutor.getTask
    fn get_task(&self) -> Option<Runnable> {
        let mut timed_out = false;
        loop {
            let timed = {
                let mut st = self.state.lock();
                // :995-999.
                if st.run_state >= RunState::Stop
                    || (st.run_state >= RunState::Shutdown && self.queue.is_empty())
                {
                    st.worker_count -= 1;
                    return None;
                }
                let count = st.worker_count;
                // :1004.
                let timed = st.allow_core_thread_time_out || count > st.core_pool_size;
                // :1006-1011.
                if (count > st.maximum_pool_size || (timed && timed_out))
                    && (count > 1 || self.queue.is_empty())
                {
                    st.worker_count -= 1;
                    return None;
                }
                timed
            };
            // :1013-1022.
            let polled = if timed {
                self.queue.poll_timeout(self.keep_alive)
            } else {
                self.queue.take().map(Some)
            };
            match polled {
                Ok(Some(task)) => return Some(task),
                Ok(None) => timed_out = true,
                // Interrupted while idle (by `shutdown`, `shutdownNow` or
                // `allowCoreThreadTimeOut`): look at the state again.
                Err(InterruptedException) => timed_out = false,
            }
        }
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:943 ThreadPoolExecutor.processWorkerExit
    fn worker_exit(self: &Arc<Pool>, worker: &Arc<Worker>, abruptly: bool) {
        let mut st = self.state.lock();
        // A thread that died of a task's throwable had not stopped counting (:944-945).
        if abruptly {
            st.worker_count -= 1;
        }
        st.workers.retain(|w| !Arc::ptr_eq(w, worker));
        self.try_terminate(&mut st);
        // Below the stop, a thread that died is replaced, and so is one that ended while fewer
        // threads count than the pool keeps: its core size, or none when core threads time out
        // (one while tasks are queued) (:958-968).
        if st.run_state < RunState::Stop {
            if !abruptly {
                let mut min = if st.allow_core_thread_time_out {
                    0
                } else {
                    st.core_pool_size
                };
                if min == 0 && !self.queue.is_empty() {
                    min = 1;
                }
                if st.worker_count >= min {
                    return;
                }
            }
            let _ = self.add_worker(&mut st, None, false);
        }
    }

    /// Interrupts the threads that run no task, with the pool's lock held. A thread whose
    /// `running` lock is free runs no task, and cannot start one while the lock is held here.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:746 ThreadPoolExecutor.interruptIdleWorkers
    fn interrupt_idle_workers(st: &PoolState) {
        for worker in &st.workers {
            if let Some(_idle) = worker.running.try_lock()
                && let Some(interrupt) = worker.interrupt.get()
            {
                interrupt.interrupt();
            }
        }
    }

    /// Terminates a pool with no thread counting that is shut down with an empty queue, or
    /// stopped. While threads still count, it interrupts one idle thread instead, so that a
    /// thread waiting for a task looks at the state again; its exit comes back here.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:684 ThreadPoolExecutor.tryTerminate
    fn try_terminate(&self, st: &mut PoolState) {
        let queue_done = st.run_state == RunState::Stop
            || (st.run_state == RunState::Shutdown && self.queue.is_empty());
        if !queue_done {
            return;
        }
        if st.worker_count != 0 {
            // :691-693, `interruptIdleWorkers` (:746-766) with `ONLY_ONE` (:775): only the first
            // worker is looked at (:750-761), and interrupted if it is not interrupted already
            // and runs no task.
            // PORT: Java's workers are a `HashSet`, whose first element has no defined order;
            // here the first is the earliest started of the live threads.
            if let Some(worker) = st.workers.first()
                && let Some(interrupt) = worker.interrupt.get()
                && !interrupt.is_interrupted()
                && let Some(_idle) = worker.running.try_lock()
            {
                interrupt.interrupt();
            }
            return;
        }
        st.run_state = RunState::Terminated;
        self.state.signal_all();
    }
}

/// `toString()`: the run state and the counts of the pool, read under its lock.
// Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:1873 ThreadPoolExecutor.toString
// PORT: text only: Java starts with `Object.toString()`, the class name and the identity hash;
// Blaze writes the class name alone (see `AbortPolicy`). Shape from the record
// ~/.cache/blaze/work/i3/java-concurrent-record/record.txt (sha256 9315013a…, lines 3-5).
impl std::fmt::Display for ThreadPoolExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (run_state, pool_size, active, completed) = {
            let st = self.pool.state.lock();
            let run_state = match st.run_state {
                RunState::Running => "Running",
                RunState::Terminated => "Terminated",
                RunState::Shutdown | RunState::Stop => "Shutting down",
            };
            (run_state, st.workers.len(), st.active, st.completed_tasks)
        };
        write!(
            f,
            "java.util.concurrent.ThreadPoolExecutor[{run_state}, pool size = {pool_size}, \
             active threads = {active}, queued tasks = {}, completed tasks = {completed}]",
            self.pool.queue.size()
        )
    }
}

impl Executor for ThreadPoolExecutor {
    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:1292 ThreadPoolExecutor.execute
    fn execute(&self, command: Runnable) {
        let pool = &self.pool;
        let mut st = pool.state.lock();
        let mut command = Some(command);
        // A core thread for the task (:1310-1314).
        if st.worker_count < st.core_pool_size {
            match pool.add_worker(&mut st, command.take(), true) {
                Ok(()) => return,
                Err(back) => command = back,
            }
        }
        let mut command = command.expect("a refused start gives its task back");
        // Offered to the queue while the pool runs (:1315-1320). The pool's lock is held, so
        // the run state the JDK reads again after the offer is the one read here; a queue with
        // no thread left gets one.
        if st.run_state == RunState::Running {
            match pool.queue.offer_or_return(command) {
                Ok(()) => {
                    if st.worker_count == 0 {
                        let _ = pool.add_worker(&mut st, None, false);
                    }
                    return;
                }
                Err(back) => command = back,
            }
        }
        // A thread below the maximum for it, else the handler, on this thread without the
        // pool's lock (:1321-1322).
        if let Err(back) = pool.add_worker(&mut st, Some(command), false) {
            drop(st);
            let command = back.expect("a refused start gives its task back");
            pool.handler.rejected_execution(command, self);
        }
    }
}

impl ExecutorService for ThreadPoolExecutor {
    fn shutdown(&self) {
        let pool = &self.pool;
        let mut st = pool.state.lock();
        if st.run_state == RunState::Running {
            st.run_state = RunState::Shutdown;
        }
        // Interrupt the idle threads so that they stop waiting for a task.
        Pool::interrupt_idle_workers(&st);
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
        // PORT: the interrupts are sent once the pool's lock is released, where Java sends them
        // under it: an interrupt runs the target's listeners on this thread, and the listener of
        // a task's wait may take a lock this thread holds (the pool's own, for a task waiting in
        // `await_termination`). The run state is `Stop` before the lock is released, so a thread
        // that looks at it meanwhile ends, and a task started meanwhile starts interrupted
        // (`run_worker`).
        let started: Vec<ThreadInterrupt> = st
            .workers
            .iter()
            .filter_map(|worker| worker.interrupt.get().cloned())
            .collect();
        // The queued tasks are taken out, in queue order, and returned (:1375).
        let mut tasks = Vec::new();
        pool.queue.drain_to(&mut tasks);
        pool.try_terminate(&mut st);
        drop(st);
        for interrupt in started {
            interrupt.interrupt();
        }
        tasks
    }

    fn is_shutdown(&self) -> bool {
        self.pool.state.lock().run_state >= RunState::Shutdown
    }

    fn is_terminated(&self) -> bool {
        self.pool.state.lock().run_state == RunState::Terminated
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/ThreadPoolExecutor.java:1412 ThreadPoolExecutor.awaitTermination
    fn await_termination(&self, timeout: Option<Duration>) -> Result<bool, InterruptedException> {
        let deadline = timeout.and_then(|t| Instant::now().checked_add(t));
        let mut st = self.pool.state.lock();
        // :1418-1420: a terminated pool answers true and a used-up time limit false before any
        // wait; only the wait sees an interrupt.
        if st.run_state == RunState::Terminated {
            return Ok(true);
        }
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return Ok(false);
        }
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
