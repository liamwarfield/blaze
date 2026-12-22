//! `java.util.concurrent.ForkJoinPool`, and `ForkJoinTask.fork` / `ForkJoinTask.getPool`, as
//! far as Bazel's executor classes use them (`NamedForkJoinPool`, `ForkJoinQuiescingExecutor`,
//! `AbstractQueueVisitor.createWithExecutorService`, `MultiExecutorQueueVisitor`).
//!
//! PORT: JDK class `ForkJoinPool`, behaviour from its documented contract and from the order the
//! oracle shows; not a port of its source: the structure is Blaze's own. Where one behaviour was
//! checked against the JDK 25.0.1 source, the comment at that spot names the JDK lines. The
//! pool here:
//!
//! - Has up to `parallelism` worker threads, started when work arrives and no worker is idle,
//!   named by the pool's thread factory in the order they start. A worker that has found no
//!   work for the keep-alive time (60 seconds, the JDK's documented default) ends; a later task
//!   starts a new one.
//! - Each worker has its own deque. A task submitted by a worker of the pool, by `fork`
//!   (`ForkJoinTask.adapt(r).fork()`) or by `execute`, goes onto that worker's deque, and the
//!   worker takes its own tasks last in, first out (`asyncMode` false). A task submitted from
//!   any other thread goes onto the pool's submission queue, first in, first out. A worker runs
//!   its own tasks first, then takes a submission, then steals the oldest task of another
//!   worker. The order is the oracle's: with one thread, the last child submitted from a worker
//!   runs first, for `fork` (ForkJoinQuiescingExecutor) and for `execute` from a worker of the
//!   same pool (MultiExecutorQueueVisitor), and tasks submitted from outside run in submission
//!   order (probes `fork-order-default` and `fork-order-analysis` of 2026-12-13,
//!   ~/.cache/blaze/work/i3/0a/fork-order-report.md, scripts/skyframe/fork-order-probe). Which
//!   queue an idle worker of several looks at first is not observable at one thread.
//! - A worker clears its interrupt status at the start of a task given to `execute` and before it
//!   waits for work, not between forked tasks: an interrupt a forked task leaves on its thread is
//!   seen by the next forked task on that worker (JDK 25.0.1 src.zip, ForkJoinTask.java:1650
//!   `InterruptibleTask.exec`, ForkJoinPool.java:2098 `awaitWork`; the oracle's JDK is 25.0.2,
//!   which ships no source).
//! - A task given to `execute` that throws completes exceptionally and its throwable goes to the
//!   thread's uncaught exception handler, called on the worker itself; the worker goes on and runs
//!   the tasks left on its deque (JDK 25.0.1 src.zip, ForkJoinTask.java:1742-1763
//!   `RunnableExecuteAction.onAuxExceptionSet`, :507-518 `doExec`). Bazel's pools pass no handler
//!   of their own (NamedForkJoinPool.java:35-39), so the process-wide one runs, which halts the
//!   server. A forked task that throws completes exceptionally: nobody joins Bazel's forked
//!   tasks (ForkJoinQuiescingExecutor.java:82-83), so the throwable is dropped.
//! - `shutdown`: tasks already submitted, and tasks their workers submit, still run; `execute`
//!   from outside the pool is rejected with a `RejectedExecutionException` (message left empty:
//!   the JDK constructs it without one); once no task is queued or running the pool is
//!   terminated and its workers end. `awaitTermination`, `isShutdown`, `isTerminated`.
//!
//! Left out: `asyncMode` true (no caller passes it: `unreachable!`), `submit` / `invoke` / joins
//! and results, the common pool (no caller forks from a thread outside every pool:
//! `unreachable!`), `shutdownNow`, `close`,
//! `awaitQuiescence`, the statistics (`getStealCount`, ...), custom uncaught exception handlers,
//! `getParallelism` and the other accessors, saturation and minimum-runnable settings.
//!
//! PORT: no Java counterpart (blocking engine, deleted in stage 7): [`managed_block`], the
//! per-pool slots it frees, the [`SpareThreadBudget`] that bounds the pool's threads,
//! [`ForkJoinPool::ensure_worker_for_queued_tasks`], [`WorkerSlot`] (a thread that continues a
//! worker's stack holds that worker's slot), and the worker stack size of
//! [`ForkJoinWorkerThreadFactory::stack_size`]. Bazel's pool threads never block on a
//! dependency, so Bazel never calls `ForkJoinPool.managedBlock`; Blaze's blocking Skyframe engine
//! waits on its pool threads (docs/skyframe-restart.md section 1), and these keep a pool from
//! running fewer than `parallelism` tasks while some of its workers wait. They follow the
//! contract of `managedBlock`'s Javadoc (JDK 25.0.1, ForkJoinPool.java:4280), made exact:
//! at most `parallelism` threads run a task and are not blocked (the slots), a thread that
//! returns from a block waits for a slot, and the pool has at most `parallelism` workers plus one
//! per blocked thread. Every worker is reserved from the pool's budget while it lives: under the
//! budget's cap, except the pool's first worker and the workers started while a forced block is
//! in progress or at a forced request, which are reserved regardless of it.

use std::any::Any;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex, RwLock};

use super::executor::{Executor, ExecutorService, RejectedExecutionException, Runnable};
use super::interruptible_wait::Monitor;
use crate::thread_interrupt::{self, InterruptedException};

/// The JDK's documented default keep-alive time of a worker that finds no work.
const KEEP_ALIVE: Duration = Duration::from_secs(60);

/// The largest parallelism the JDK accepts (`MAX_CAP`, documented as 32767).
const MAX_CAP: usize = 0x7fff;

/// `ForkJoinPool.ForkJoinWorkerThreadFactory`, as far as it names the workers of a pool.
// PORT: JDK class ForkJoinPool, behaviour from its documented contract; not a port of its source
pub trait ForkJoinWorkerThreadFactory: Send + Sync {
    /// The name of the next worker (`newThread(pool).getName()`).
    fn new_thread_name(&self) -> String;

    /// The stack size of the workers; `None` is the platform's default.
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7). The JVM sizes thread
    /// stacks with `-Xss` for the whole process, and a Java Skyframe function's frames are one
    /// function deep. Blaze's blocking engine computes dependencies on the requesting thread's
    /// stack and evaluates Starlark there, so its pools' workers need the evaluator's stack size.
    fn stack_size(&self) -> Option<usize> {
        None
    }
}

/// The bound on the workers of the pools that share it (see the module's PORT note).
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7). Invariant it keeps: the
/// threads of all pools sharing one budget are at most the budget's cap, except each pool's
/// first worker and the workers started for forced blocks or forced requests, which are reserved
/// regardless of the cap (`force_reserve`).
pub trait SpareThreadBudget: Send + Sync {
    /// Reserves one thread under the cap; false when the cap is reached.
    fn try_reserve(&self) -> bool;
    /// Reserves one thread regardless of the cap.
    fn force_reserve(&self);
    /// Gives back one reservation.
    fn release(&self);
}

static POOL_NUMBER: AtomicU64 = AtomicU64::new(1);
static NEXT_POOL_ID: AtomicU64 = AtomicU64::new(1);

/// `ForkJoinPool.defaultForkJoinWorkerThreadFactory`: workers named
/// `ForkJoinPool-<N>-worker-<M>`, `N` counting the pools made with it, `M` its workers, both
/// from 1.
// PORT: JDK class ForkJoinPool, behaviour from its documented contract; not a port of its source
pub struct DefaultForkJoinWorkerThreadFactory {
    pool_number: u64,
    worker_number: AtomicU64,
}

impl DefaultForkJoinWorkerThreadFactory {
    pub fn new() -> DefaultForkJoinWorkerThreadFactory {
        DefaultForkJoinWorkerThreadFactory {
            pool_number: POOL_NUMBER.fetch_add(1, Ordering::SeqCst),
            worker_number: AtomicU64::new(1),
        }
    }
}

impl Default for DefaultForkJoinWorkerThreadFactory {
    fn default() -> Self {
        DefaultForkJoinWorkerThreadFactory::new()
    }
}

impl ForkJoinWorkerThreadFactory for DefaultForkJoinWorkerThreadFactory {
    fn new_thread_name(&self) -> String {
        format!(
            "ForkJoinPool-{}-worker-{}",
            self.pool_number,
            self.worker_number.fetch_add(1, Ordering::SeqCst)
        )
    }
}

enum Task {
    /// Given to `execute`: a throwable goes to the thread's uncaught exception handler, and the
    /// worker goes on (`run_worker`).
    Executed(Runnable),
    /// `ForkJoinTask.adapt(r).fork()`: a throwable completes the task exceptionally.
    Forked(Runnable),
}

/// A worker's own deque: pushed and popped at the back by its worker, stolen at the front.
struct WorkQueue {
    tasks: Mutex<VecDeque<Task>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RunState {
    Running,
    Shutdown,
    Terminated,
}

struct State {
    run_state: RunState,
    /// Workers started and not ended.
    live: usize,
    /// Workers waiting for work or for a slot.
    idle: usize,
    /// Threads that hold a slot: workers running a task and not blocked, and threads that
    /// continue a worker's stack in its place ([`WorkerSlot`]). At most `parallelism`.
    running: usize,
    /// Blocked threads that gave back their slot ([`managed_block`]).
    blocked: usize,
    /// Blocked threads that returned and wait for a slot; they take one before any worker
    /// starts a new task.
    returning: usize,
    /// Blocks in progress that must have a worker for the queued tasks whatever the budget's
    /// cap ([`managed_block`] with `force`).
    forced_blocks: usize,
}

struct Inner {
    id: u64,
    parallelism: usize,
    factory: Box<dyn ForkJoinWorkerThreadFactory>,
    /// The submission queue of tasks from threads outside the pool.
    submissions: Mutex<VecDeque<Task>>,
    workers: RwLock<Vec<Arc<WorkQueue>>>,
    /// Tasks in any queue of the pool.
    queued: AtomicUsize,
    /// The most workers live at once, the most threads blocked at once, and the worker starts
    /// the budget refused, since the pool was made ([`ForkJoinPool::measurements`]).
    ///
    /// PORT: no Java counterpart (measurement; restart plan erratum 10, E1).
    peak_live: AtomicUsize,
    peak_blocked: AtomicUsize,
    refused_starts: AtomicUsize,
    state: Mutex<State>,
    /// The bound on extra workers, set by the evaluation that uses the pool.
    budget: RwLock<Option<Arc<dyn SpareThreadBudget>>>,
    work: Condvar,
    terminated: Arc<Monitor<bool>>,
    /// Calls of `execute`, for the test that spies on them in Java.
    #[cfg(test)]
    execute_calls: AtomicUsize,
    #[cfg(test)]
    test_hooks: TestHooks,
}

/// Points where a test makes a worker fail or waits on it.
///
/// PORT: no Java counterpart (test-only).
#[cfg(test)]
#[derive(Default)]
pub(crate) struct TestHooks {
    /// The keep-alive of idle workers, when set (else [`KEEP_ALIVE`]).
    pub(crate) keep_alive: Mutex<Option<Duration>>,
    /// Makes the next worker that takes a task panic before it runs the task.
    pub(crate) panic_after_take: AtomicBool,
    /// Runs on the next worker that leaves, after it has decided to leave and before the pool
    /// stops counting it.
    pub(crate) before_deregister: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

thread_local! {
    /// The pool and the deque of the worker this thread is.
    static CURRENT_WORKER: RefCell<Option<(Arc<Inner>, Arc<WorkQueue>)>> =
        const { RefCell::new(None) };
    /// The pool whose slot this thread holds in a worker's place ([`WorkerSlot::hold`]).
    static HELD_SLOT: RefCell<Option<Arc<Inner>>> = const { RefCell::new(None) };
    /// This thread is inside [`managed_block`].
    static BLOCKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `java.util.concurrent.ForkJoinPool` (see the module's PORT note).
// PORT: JDK class ForkJoinPool, behaviour from its documented contract; not a port of its source
pub struct ForkJoinPool {
    inner: Arc<Inner>,
}

impl ForkJoinPool {
    /// `new ForkJoinPool()`: one slot per processor the system reports, and the default thread
    /// factory.
    pub fn new() -> ForkJoinPool {
        let processors = std::thread::available_parallelism().map_or(1, |n| n.get());
        ForkJoinPool::with_factory(
            processors.min(MAX_CAP),
            Box::new(DefaultForkJoinWorkerThreadFactory::new()),
            false,
        )
    }

    /// `new ForkJoinPool(parallelism, factory, null, asyncMode)`.
    pub fn with_factory(
        parallelism: usize,
        factory: Box<dyn ForkJoinWorkerThreadFactory>,
        async_mode: bool,
    ) -> ForkJoinPool {
        // The JDK's documented `IllegalArgumentException`.
        crate::check_argument!(parallelism > 0 && parallelism <= MAX_CAP);
        if async_mode {
            // Every caller passes false: `NamedForkJoinPool`'s constructor
            // (NamedForkJoinPool.java:39) and `ForkJoinPool::new` (the JDK's no-argument
            // constructor is not in async mode).
            unreachable!(
                "ForkJoinPool.<init>: asyncMode true (NamedForkJoinPool.java:39 passes false)"
            );
        }
        ForkJoinPool {
            inner: Arc::new(Inner {
                id: NEXT_POOL_ID.fetch_add(1, Ordering::SeqCst),
                parallelism,
                factory,
                submissions: Mutex::new(VecDeque::new()),
                workers: RwLock::new(Vec::new()),
                queued: AtomicUsize::new(0),
                peak_live: AtomicUsize::new(0),
                peak_blocked: AtomicUsize::new(0),
                refused_starts: AtomicUsize::new(0),
                state: Mutex::new(State {
                    run_state: RunState::Running,
                    live: 0,
                    idle: 0,
                    running: 0,
                    blocked: 0,
                    returning: 0,
                    forced_blocks: 0,
                }),
                budget: RwLock::new(None),
                work: Condvar::new(),
                terminated: Monitor::new(false),
                #[cfg(test)]
                execute_calls: AtomicUsize::new(0),
                #[cfg(test)]
                test_hooks: TestHooks::default(),
            }),
        }
    }

    /// `ForkJoinTask.getPool() == this`: whether the calling thread is a worker of this pool.
    pub fn is_current_worker_pool(&self) -> bool {
        CURRENT_WORKER.with(|c| {
            c.borrow()
                .as_ref()
                .is_some_and(|(pool, _)| pool.id == self.inner.id)
        })
    }

    #[cfg(test)]
    pub(crate) fn execute_calls_for_testing(&self) -> usize {
        self.inner.execute_calls.load(Ordering::SeqCst)
    }

    /// Sets the bound on this pool's threads: every worker is reserved from `budget` while it
    /// lives (see the module note).
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7; see the module note).
    pub fn set_spare_thread_budget(&self, budget: Arc<dyn SpareThreadBudget>) {
        *self.inner.budget.write() = Some(budget);
    }

    /// Starts a worker, whatever the budget's cap, if tasks are queued, no worker is idle, a
    /// slot is free and the pool is below its limit (`parallelism` plus its blocked threads).
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7). Invariant it keeps: when
    /// every thread of an evaluation is blocked and work is queued, the work gets a thread (the
    /// evaluation's quiescence rule; blaze_skyframe evaluator.rs `Activity`).
    pub fn ensure_worker_for_queued_tasks(&self) {
        let inner = &self.inner;
        let mut st = inner.state.lock();
        if inner.queued.load(Ordering::SeqCst) > 0
            && st.idle == 0
            && inner.slot_free(&st)
            && st.live < inner.worker_limit(&st)
            && st.run_state != RunState::Terminated
        {
            inner.add_worker(&mut st, true);
        }
    }

    /// The pool's measurements since it was made.
    ///
    /// PORT: no Java counterpart (measurement; restart plan erratum 10, E1).
    pub fn measurements(&self) -> PoolMeasurements {
        let inner = &self.inner;
        PoolMeasurements {
            parallelism: inner.parallelism,
            peak_live: inner.peak_live.load(Ordering::SeqCst),
            peak_blocked: inner.peak_blocked.load(Ordering::SeqCst),
            refused_starts: inner.refused_starts.load(Ordering::SeqCst),
        }
    }

    /// Workers started and not ended, and threads holding a slot or blocked (for tests).
    ///
    /// PORT: no Java counterpart; a test hook, public because blaze_skyframe's executor tests
    /// read it.
    pub fn thread_counts_for_testing(&self) -> (usize, usize, usize) {
        let st = self.inner.state.lock();
        (st.live, st.running, st.blocked)
    }

    #[cfg(test)]
    pub(crate) fn test_hooks(&self) -> &TestHooks {
        &self.inner.test_hooks
    }
}

impl Default for ForkJoinPool {
    fn default() -> Self {
        ForkJoinPool::new()
    }
}

/// A pool's measurements ([`ForkJoinPool::measurements`]).
///
/// PORT: no Java counterpart (measurement; restart plan erratum 10, E1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolMeasurements {
    pub parallelism: usize,
    /// The most workers live at once.
    pub peak_live: usize,
    /// The most threads blocked at once ([`managed_block`]).
    pub peak_blocked: usize,
    /// Worker starts the budget refused (a non-forced start at the budget's cap).
    pub refused_starts: usize,
}

/// The slot the calling thread runs on: its own as a worker of a pool, or the one it holds in a
/// worker's place. `None` on any other thread.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7; see the module note).
#[derive(Clone)]
pub struct WorkerSlot {
    pool: Arc<Inner>,
}

impl WorkerSlot {
    /// The calling thread's slot, if it has one.
    pub fn current() -> Option<WorkerSlot> {
        CURRENT_WORKER
            .with(|c| c.borrow().as_ref().map(|(pool, _)| Arc::clone(pool)))
            .or_else(|| HELD_SLOT.with(|h| h.borrow().clone()))
            .map(|pool| WorkerSlot { pool })
    }

    /// Runs `f` on the calling thread (not a worker of any pool) as the holder of this slot: a
    /// thread that continues the stack of the thread that owned the slot, which waits for it
    /// meanwhile without giving the slot back. Its blocks ([`managed_block`]) give back this
    /// slot. Tasks it submits come from outside the pool.
    ///
    /// Invariant it keeps: the slot has one running holder at a time, so the pool's running
    /// threads stay at most `parallelism`.
    pub fn hold<T>(&self, f: impl FnOnce() -> T) -> T {
        struct Reset(Option<Arc<Inner>>);
        impl Drop for Reset {
            fn drop(&mut self) {
                let previous = self.0.take();
                HELD_SLOT.with(|h| *h.borrow_mut() = previous);
            }
        }
        let previous = HELD_SLOT.with(|h| h.borrow_mut().replace(Arc::clone(&self.pool)));
        let _reset = Reset(previous);
        f()
    }
}

/// `ForkJoinTask.adapt(runnable).fork()` on a worker thread: the task goes onto the calling
/// worker's own deque.
// PORT: JDK class ForkJoinTask, behaviour from its documented contract; not a port of its source
pub fn fork(runnable: Runnable) {
    let current = CURRENT_WORKER.with(|c| c.borrow().clone());
    match current {
        Some((pool, queue)) => pool.push_own(&queue, Task::Forked(runnable)),
        // The only caller, `ForkJoinQuiescingExecutor::execute_wrapped_runnable`, forks only on
        // a worker of the executor's own pool (ForkJoinQuiescingExecutor.java:81-83).
        None => unreachable!(
            "ForkJoinTask.fork from a thread outside every pool (the common pool); \
             ForkJoinQuiescingExecutor.java:81-83 forks only on a worker of its pool"
        ),
    }
}

/// Runs `f`, which blocks, after giving back the calling thread's slot, and takes a slot again
/// afterwards (waiting for one). While it blocks, its pool may start one more worker for the
/// queued tasks: under the pool's [`SpareThreadBudget`], or whatever its cap when `force`. On a
/// thread with no slot, or inside another `managed_block`, `f` just runs.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7; see the module note).
/// Invariants it keeps, which the engine relies on: (1) the pool's threads that run a task and
/// are not blocked stay at most `parallelism`; (2) its live workers stay at most `parallelism`
/// plus its blocked threads; (3) a block gives its slot back before it waits for anything, so
/// blocked threads cannot hold up the queued tasks they leave behind.
pub fn managed_block<T>(force: bool, f: impl FnOnce() -> T) -> T {
    if BLOCKED.with(|b| b.get()) {
        return f();
    }
    let Some(slot) = WorkerSlot::current() else {
        return f();
    };
    let pool = slot.pool;
    pool.begin_block(force);
    BLOCKED.with(|b| b.set(true));
    struct End<'a> {
        pool: &'a Arc<Inner>,
        force: bool,
    }
    impl Drop for End<'_> {
        fn drop(&mut self) {
            BLOCKED.with(|b| b.set(false));
            self.pool.end_block(self.force);
        }
    }
    let _end = End { pool: &pool, force };
    f()
}

impl Inner {
    fn push_own(self: &Arc<Inner>, queue: &Arc<WorkQueue>, task: Task) {
        queue.tasks.lock().push_back(task);
        self.queued.fetch_add(1, Ordering::SeqCst);
        self.signal_work();
    }

    /// The most workers the pool may have now: `parallelism`, plus one per blocked thread.
    ///
    /// A returning blocked thread no longer counts: the worker it was replaced by ends before
    /// it takes its slot back (`end_block`), so that the live workers never exceed
    /// `parallelism` plus the blocked threads.
    fn worker_limit(&self, st: &State) -> usize {
        self.parallelism + st.blocked - st.returning
    }

    /// Whether a free slot is there for a new task: fewer than `parallelism` threads hold one,
    /// and no returning blocked thread waits for one.
    fn slot_free(&self, st: &State) -> bool {
        st.returning == 0 && st.running < self.parallelism
    }

    /// Wakes the idle workers, or starts one if none is idle, a slot is free and the pool is
    /// below its worker limit.
    fn signal_work(self: &Arc<Inner>) {
        let mut st = self.state.lock();
        self.signal_work_locked(&mut st);
    }

    fn signal_work_locked(self: &Arc<Inner>, st: &mut State) {
        if st.idle > 0 {
            self.work.notify_all();
        } else if self.slot_free(st)
            && st.live < self.worker_limit(st)
            && st.run_state != RunState::Terminated
        {
            let force = st.forced_blocks > 0;
            self.add_worker(st, force);
        }
    }

    /// A thread with a slot is about to block: it gives the slot back, which raises the pool's
    /// worker limit by one, and starts a worker for the queued tasks if one is needed.
    fn begin_block(self: &Arc<Inner>, force: bool) {
        let mut st = self.state.lock();
        st.running -= 1;
        st.blocked += 1;
        self.peak_blocked.fetch_max(st.blocked, Ordering::SeqCst);
        if force {
            st.forced_blocks += 1;
        }
        if st.returning > 0 {
            self.work.notify_all();
        }
        if self.queued.load(Ordering::SeqCst) > 0 {
            self.signal_work_locked(&mut st);
        }
    }

    /// A blocked thread returns: it waits for a slot (before any worker starts a new task) and
    /// takes it. A worker beyond the lowered limit ends when it next looks for a task.
    fn end_block(self: &Arc<Inner>, force: bool) {
        let mut st = self.state.lock();
        st.returning += 1;
        // An idle worker now beyond the lowered limit ends.
        self.work.notify_all();
        // A slot, and no more live workers than the limit once this thread is no longer
        // blocked: the worker started in its place ends first.
        while st.running >= self.parallelism || st.live > self.parallelism + st.blocked - 1 {
            self.work.wait(&mut st);
        }
        st.returning -= 1;
        st.running += 1;
        st.blocked -= 1;
        if force {
            st.forced_blocks -= 1;
        }
        // Wakes the returning threads, the workers for queued tasks, and an idle worker that is
        // now beyond the limit (it ends).
        if st.returning > 0
            || self.queued.load(Ordering::SeqCst) > 0
            || st.live > self.worker_limit(&st)
        {
            self.work.notify_all();
        }
    }

    /// Starts a worker, with the state's lock held, if the budget reserves it: regardless of
    /// its cap for the pool's first worker or when `force`, else under the cap.
    fn add_worker(self: &Arc<Inner>, st: &mut State, force: bool) {
        let budget = self.budget.read().clone();
        if let Some(budget) = &budget {
            if force || st.live == 0 {
                budget.force_reserve();
            } else if !budget.try_reserve() {
                self.refused_starts.fetch_add(1, Ordering::SeqCst);
                return;
            }
        }
        let queue = Arc::new(WorkQueue {
            tasks: Mutex::new(VecDeque::new()),
        });
        self.workers.write().push(Arc::clone(&queue));
        st.live += 1;
        self.peak_live.fetch_max(st.live, Ordering::SeqCst);
        let name = self.factory.new_thread_name();
        let pool = Arc::clone(self);
        let worker_queue = Arc::clone(&queue);
        let mut builder = std::thread::Builder::new().name(name);
        if let Some(stack_size) = self.factory.stack_size() {
            builder = builder.stack_size(stack_size);
        }
        let worker_budget = budget.clone();
        let spawned = builder.spawn(move || pool.run_worker(worker_queue, worker_budget));
        if let Err(e) = spawned {
            self.workers.write().retain(|q| !Arc::ptr_eq(q, &queue));
            st.live -= 1;
            if let Some(budget) = &budget {
                budget.release();
            }
            // Java's `Thread.start` failure is an `OutOfMemoryError`.
            std::panic::panic_any(super::throwable::JavaError {
                class_name: "java.lang.OutOfMemoryError".to_string(),
                message: Some(format!("unable to create native thread: {e}")),
            });
        }
    }

    /// A worker thread's body: its loop, then its exit.
    ///
    /// PORT: JDK class ForkJoinWorkerThread, `run`: whatever the worker's loop throws, outside the
    /// tasks it runs too, ends the worker through `ForkJoinPool.deregisterWorker` (which cancels
    /// the tasks left on its queue and starts a worker in its place) and then reaches the thread's
    /// uncaught-exception handler; behaviour from its documented contract, not a port of its
    /// source (JDK 25.0.1 src.zip: ForkJoinWorkerThread.java:179-201 `run`,
    /// ForkJoinPool.java:1833-1866 `deregisterWorker`; the oracle's JDK is 25.0.2, which ships no
    /// source). A panic that ended the thread without that would leave the pool counting a worker
    /// that is gone, and the visitor counting the task the worker had taken: a hang, silent. A
    /// task given to `execute` that throws does not end the worker (see `work_loop`).
    fn run_worker(
        self: Arc<Inner>,
        queue: Arc<WorkQueue>,
        budget: Option<Arc<dyn SpareThreadBudget>>,
    ) {
        let mut reserved = Reserved(budget);
        CURRENT_WORKER.with(|c| *c.borrow_mut() = Some((Arc::clone(&self), Arc::clone(&queue))));
        let mut slot_held = false;
        let uncaught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.work_loop(&queue, &mut slot_held)
        }))
        .err();
        if slot_held {
            // The loop failed between taking a task and giving its slot back: the slot is given
            // back here (`deregisterWorker` lowers the pool's count of active workers too).
            let mut st = self.state.lock();
            st.running -= 1;
            if st.returning > 0 {
                self.work.notify_all();
            }
        }
        self.worker_exit(&queue, uncaught.is_some(), &mut reserved);
        if let Some(payload) = uncaught {
            crate::uncaught_exception::handle_uncaught_exception(
                &*payload,
                crate::uncaught_exception::CrashContextKind::Halt,
            );
        }
    }

    /// The worker's loop: takes and runs tasks until the worker is to end. `slot_held` is true
    /// while the worker holds a slot for a task it took.
    fn work_loop(self: &Arc<Inner>, queue: &Arc<WorkQueue>, slot_held: &mut bool) {
        let mut steal_from = 0usize;
        loop {
            let task = {
                let mut st = self.state.lock();
                loop {
                    // A spare beyond the limit (its block has ended) ends here.
                    if st.live > self.worker_limit(&st) {
                        return;
                    }
                    if self.slot_free(&st)
                        && let Some(task) = self.take(queue, &mut steal_from)
                    {
                        st.running += 1;
                        *slot_held = true;
                        // PORT: JDK class ForkJoinPool, the signal a worker gives when it takes a
                        // task and tasks are still queued (`ForkJoinPool.scan`, which calls
                        // `signalWork` when the queue it took from is not empty); not a port of its
                        // source (JDK 25.0.1 src.zip: ForkJoinPool.java:2018, which signals less
                        // often for forked tasks; this signals whenever a task is queued, which
                        // changes how many threads run, never which tasks run; the oracle's JDK is
                        // 25.0.2, which ships no source). Another worker for the queued tasks
                        // (woken, or started below the limit), so that they run on up to
                        // `parallelism` threads although the running tasks may wait without a
                        // block: a signal at a push that only wakes idle workers would leave the
                        // rest of a burst without a thread. A task that waits without a block (an
                        // action in its spawn wait) holds one of the pool's threads, in Java too:
                        // the evaluator's pool has `parallelism` (`--jobs`) threads
                        // (AbstractInMemoryMemoizingEvaluator.java:118, :170-176).
                        if self.queued.load(Ordering::SeqCst) > 0 {
                            self.signal_work_locked(&mut st);
                        }
                        #[cfg(test)]
                        if self
                            .test_hooks
                            .panic_after_take
                            .swap(false, Ordering::SeqCst)
                        {
                            panic!("a failure injected after a take");
                        }
                        break task;
                    }
                    // A shut-down pool with nothing queued: the worker ends (the pool terminates
                    // when its last worker has ended, `try_terminate`).
                    if self.queued.load(Ordering::SeqCst) == 0 && st.run_state != RunState::Running
                    {
                        return;
                    }
                    // PORT: JDK class ForkJoinPool, the worker clears its interrupt status before
                    // it parks (JDK 25.0.1 src.zip: ForkJoinPool.java:2098 `awaitWork`);
                    // behaviour from its documented contract, not a port of its source.
                    thread_interrupt::interrupted();
                    st.idle += 1;
                    let timed_out = self.work.wait_for(&mut st, self.keep_alive()).timed_out();
                    st.idle -= 1;
                    if timed_out
                        && self.queued.load(Ordering::SeqCst) == 0
                        && st.run_state == RunState::Running
                    {
                        return;
                    }
                }
            };
            let (executed, runnable) = match task {
                Task::Executed(r) => (true, r),
                Task::Forked(r) => (false, r),
            };
            // PORT: JDK class ForkJoinTask, a task given to `execute` clears the worker's interrupt
            // status when it starts, a forked task does not (JDK 25.0.1 src.zip:
            // ForkJoinTask.java:1650 `InterruptibleTask.exec`; `ForkJoinTask.adapt(r).fork()`
            // makes an `AdaptedRunnableAction`, which does not clear); behaviour from its
            // documented contract, not a port of its source.
            if executed {
                thread_interrupt::interrupted();
            }
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(runnable));
            {
                let mut st = self.state.lock();
                st.running -= 1;
                *slot_held = false;
                if st.returning > 0 || self.queued.load(Ordering::SeqCst) > 0 {
                    self.work.notify_all();
                }
                self.try_terminate(&mut st);
            }
            // PORT: JDK class ForkJoinTask, a task given to `execute` that throws completes
            // exceptionally and calls the thread's uncaught exception handler on the worker, which
            // ignores what the handler throws and goes on (JDK 25.0.1 src.zip:
            // ForkJoinTask.java:1742-1763 `RunnableExecuteAction.onAuxExceptionSet`, :507-518
            // `doExec`); behaviour from its documented contract, not a port of its source.
            if let Err(payload) = result
                && executed
            {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    crate::uncaught_exception::handle_uncaught_exception(
                        &*payload,
                        crate::uncaught_exception::CrashContextKind::Halt,
                    );
                }));
            }
        }
    }

    /// How long an idle worker waits for a task before it ends.
    fn keep_alive(&self) -> Duration {
        #[cfg(test)]
        if let Some(keep_alive) = *self.test_hooks.keep_alive.lock() {
            return keep_alive;
        }
        KEEP_ALIVE
    }

    /// The worker's next task: its own newest, else the oldest submission, else the oldest task
    /// of another worker.
    fn take(&self, own: &Arc<WorkQueue>, steal_from: &mut usize) -> Option<Task> {
        let task = own.tasks.lock().pop_back();
        let task = task
            .or_else(|| self.submissions.lock().pop_front())
            .or_else(|| {
                let workers = self.workers.read();
                let n = workers.len();
                (0..n).find_map(|i| {
                    let victim = &workers[(*steal_from + i) % n];
                    if Arc::ptr_eq(victim, own) {
                        return None;
                    }
                    let stolen = victim.tasks.lock().pop_front();
                    if stolen.is_some() {
                        *steal_from = (*steal_from + i + 1) % n;
                    }
                    stolen
                })
            });
        if task.is_some() {
            self.queued.fetch_sub(1, Ordering::SeqCst);
        }
        task
    }

    /// Ends a worker: its reservation is given back before it stops counting as live, so that a
    /// pool seen terminated has given back every reservation of its workers.
    fn worker_exit(
        self: &Arc<Inner>,
        queue: &Arc<WorkQueue>,
        abruptly: bool,
        reserved: &mut Reserved,
    ) {
        CURRENT_WORKER.with(|c| *c.borrow_mut() = None);
        reserved.release_now();
        self.workers.write().retain(|q| !Arc::ptr_eq(q, queue));
        let left = std::mem::take(&mut *queue.tasks.lock());
        let handed_on = !abruptly && !left.is_empty();
        if abruptly {
            // The tasks left on the deque of a worker that died are cancelled.
            if !left.is_empty() {
                self.queued.fetch_sub(left.len(), Ordering::SeqCst);
            }
            drop(left);
        } else if handed_on {
            // PORT: no Java counterpart (blocking engine, deleted in stage 7). A worker beyond
            // the pool's limit (`run_worker`) may end with tasks on its deque; they stay queued,
            // as submissions, for the other workers. Invariant: every task the pool accepts is
            // run, except when the thread that holds it dies (`shutdownNow`, which drops queued
            // tasks, is not ported).
            self.submissions.lock().extend(left);
        }
        #[cfg(test)]
        if let Some(hook) = self.test_hooks.before_deregister.lock().take() {
            hook();
        }
        let mut st = self.state.lock();
        st.live -= 1;
        // A returning thread may wait for this worker to end.
        if st.returning > 0 {
            self.work.notify_all();
        }
        // PORT: JDK class ForkJoinPool, `deregisterWorker`, which ends with `signalWork` (a worker
        // woken, or started in place of the one that left) unless the pool terminates; behaviour
        // from its documented contract, not a port of its source (JDK 25.0.1 src.zip:
        // ForkJoinPool.java:1859-1863; the oracle's JDK is 25.0.2, which ships no source).
        // Every exit, abrupt or not: a task queued while this worker was leaving (it had found
        // nothing queued, and the signal of that task saw it still live and started no worker)
        // is not left without a worker.
        if self.queued.load(Ordering::SeqCst) > 0 && st.run_state != RunState::Terminated {
            self.signal_work_locked(&mut st);
        }
        self.try_terminate(&mut st);
    }

    /// Terminates a shut-down pool with no task queued or running and no worker left, with the
    /// state's lock held (the JDK's pool terminates once its worker count is zero).
    fn try_terminate(&self, st: &mut State) {
        if st.run_state == RunState::Shutdown
            && self.queued.load(Ordering::SeqCst) == 0
            && st.running == 0
            && st.blocked == 0
            && st.live == 0
        {
            st.run_state = RunState::Terminated;
            self.work.notify_all();
            *self.terminated.lock() = true;
            self.terminated.signal_all();
        }
    }
}

/// A worker's reservation from its pool's [`SpareThreadBudget`], given back once however the
/// worker ends.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7; see the module note).
struct Reserved(Option<Arc<dyn SpareThreadBudget>>);

impl Reserved {
    fn release_now(&mut self) {
        if let Some(budget) = self.0.take() {
            budget.release();
        }
    }
}

impl Drop for Reserved {
    fn drop(&mut self) {
        self.release_now();
    }
}

impl Executor for ForkJoinPool {
    fn execute(&self, command: Runnable) {
        #[cfg(test)]
        self.inner.execute_calls.fetch_add(1, Ordering::SeqCst);
        let inner = &self.inner;
        let own = CURRENT_WORKER.with(|c| {
            c.borrow()
                .as_ref()
                .filter(|(pool, _)| pool.id == inner.id)
                .map(|(_, queue)| Arc::clone(queue))
        });
        if let Some(queue) = own {
            inner.push_own(&queue, Task::Executed(command));
            return;
        }
        {
            // Queued under the state's lock, so `shutdown` comes before (the task is rejected)
            // or after (the task is queued, and runs).
            let st = inner.state.lock();
            if st.run_state != RunState::Running {
                drop(st);
                std::panic::panic_any(RejectedExecutionException {
                    message: String::new(),
                });
            }
            inner.submissions.lock().push_back(Task::Executed(command));
            inner.queued.fetch_add(1, Ordering::SeqCst);
        }
        inner.signal_work();
    }
}

impl ExecutorService for ForkJoinPool {
    fn shutdown(&self) {
        let mut st = self.inner.state.lock();
        if st.run_state == RunState::Running {
            st.run_state = RunState::Shutdown;
        }
        // Idle workers look again: they end once the pool terminates.
        self.inner.work.notify_all();
        self.inner.try_terminate(&mut st);
    }

    fn is_shutdown(&self) -> bool {
        self.inner.state.lock().run_state >= RunState::Shutdown
    }

    fn is_terminated(&self) -> bool {
        self.inner.state.lock().run_state == RunState::Terminated
    }

    fn await_termination(&self, timeout: Option<Duration>) -> Result<bool, InterruptedException> {
        let deadline = timeout.and_then(|t| Instant::now().checked_add(t));
        let terminated = &self.inner.terminated;
        let mut done = terminated.lock();
        terminated.wait_while_interruptibly(&mut done, |done| !*done, deadline)
    }

    fn is_fork_join_pool(&self) -> bool {
        true
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
