//! `java.util.concurrent.ForkJoinPool`, and `ForkJoinTask.fork` / `ForkJoinTask.getPool`, as
//! far as Bazel's executor classes use them (`NamedForkJoinPool`, `ForkJoinQuiescingExecutor`,
//! `AbstractQueueVisitor.createWithExecutorService`, `MultiExecutorQueueVisitor`).
//!
//! PORT: JDK class `ForkJoinPool`, behaviour from its documented contract and from the order the
//! oracle shows; not a port of its source. The pool here:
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
//! - A worker starts each task with its interrupt status clear, so an interrupt meant for an
//!   earlier task does not reach the next one; an interrupt that arrives while a task runs is
//!   that task's.
//! - A task given to `execute` that throws ends its worker, as an exception propagated out of
//!   the worker; the throwable goes to the thread's uncaught exception handler (Bazel's pools pass
//!   no handler of their own, NamedForkJoinPool.java:35-39), the tasks left on that worker's deque
//!   are cancelled (never run), and a new worker is started if work remains. A forked task that
//!   throws completes exceptionally: nobody joins Bazel's forked tasks
//!   (ForkJoinQuiescingExecutor.java:82-83), so the throwable is dropped.
//! - `shutdown`: tasks already submitted, and tasks their workers submit, still run; `execute`
//!   from outside the pool is rejected with a `RejectedExecutionException` (message left empty:
//!   the JDK constructs it without one); once no task is queued or running the pool is
//!   terminated and its workers end. `awaitTermination`, `isShutdown`, `isTerminated`.
//!
//! Left out: `asyncMode` true (`unported!`), `submit` / `invoke` / joins and results, the common
//! pool (`fork` from a thread outside every pool is `unported!`), `shutdownNow`, `close`,
//! `awaitQuiescence`, managed blocking, the statistics (`getStealCount`, ...), custom uncaught
//! exception handlers, `getParallelism` and the other accessors, saturation and
//! minimum-runnable settings.

use std::any::Any;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;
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
    /// Given to `execute`: a throwable ends the worker.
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
    /// Workers waiting for work that no `signal_work` has woken yet.
    idle: usize,
    /// Wake-ups given by `signal_work` that no waiting worker has taken yet.
    signals: usize,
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
    /// Workers running a task or looking for one.
    active: AtomicUsize,
    state: Mutex<State>,
    work: Condvar,
    terminated: Arc<Monitor<bool>>,
    /// Calls of `execute`, for the test that spies on them in Java.
    #[cfg(test)]
    execute_calls: AtomicUsize,
}

thread_local! {
    /// The pool and the deque of the worker this thread is.
    static CURRENT_WORKER: RefCell<Option<(Arc<Inner>, Arc<WorkQueue>)>> =
        const { RefCell::new(None) };
}

/// `java.util.concurrent.ForkJoinPool` (see the module's PORT note).
// PORT: JDK class ForkJoinPool, behaviour from its documented contract; not a port of its source
pub struct ForkJoinPool {
    inner: Arc<Inner>,
}

impl ForkJoinPool {
    /// `new ForkJoinPool()`: parallelism of the number of available processors, the default
    /// thread factory.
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
            crate::unported!("ForkJoinPool.<init>", "asyncMode true");
        }
        ForkJoinPool {
            inner: Arc::new(Inner {
                id: NEXT_POOL_ID.fetch_add(1, Ordering::SeqCst),
                parallelism,
                factory,
                submissions: Mutex::new(VecDeque::new()),
                workers: RwLock::new(Vec::new()),
                queued: AtomicUsize::new(0),
                active: AtomicUsize::new(0),
                state: Mutex::new(State {
                    run_state: RunState::Running,
                    live: 0,
                    idle: 0,
                    signals: 0,
                }),
                work: Condvar::new(),
                terminated: Monitor::new(false),
                #[cfg(test)]
                execute_calls: AtomicUsize::new(0),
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
}

impl Default for ForkJoinPool {
    fn default() -> Self {
        ForkJoinPool::new()
    }
}

/// `ForkJoinTask.adapt(runnable).fork()` on a worker thread: the task goes onto the calling
/// worker's own deque.
// PORT: JDK class ForkJoinTask, behaviour from its documented contract; not a port of its source
pub fn fork(runnable: Runnable) {
    let current = CURRENT_WORKER.with(|c| c.borrow().clone());
    match current {
        Some((pool, queue)) => pool.push_own(&queue, Task::Forked(runnable)),
        None => crate::unported!(
            "ForkJoinTask.fork",
            "a fork from a thread outside every pool (the common pool)"
        ),
    }
}

impl Inner {
    fn push_own(self: &Arc<Inner>, queue: &Arc<WorkQueue>, task: Task) {
        queue.tasks.lock().push_back(task);
        self.queued.fetch_add(1, Ordering::SeqCst);
        self.signal_work();
    }

    /// Wakes an idle worker, or starts one if none is idle and fewer than `parallelism` live.
    fn signal_work(self: &Arc<Inner>) {
        let mut st = self.state.lock();
        if st.idle > 0 {
            st.idle -= 1;
            st.signals += 1;
            self.work.notify_one();
        } else if st.live < self.parallelism && st.run_state != RunState::Terminated {
            self.add_worker(&mut st);
        }
    }

    /// Starts a worker, with the state's lock held.
    fn add_worker(self: &Arc<Inner>, st: &mut State) {
        let queue = Arc::new(WorkQueue {
            tasks: Mutex::new(VecDeque::new()),
        });
        self.workers.write().push(Arc::clone(&queue));
        st.live += 1;
        let name = self.factory.new_thread_name();
        let pool = Arc::clone(self);
        let worker_queue = Arc::clone(&queue);
        let spawned = std::thread::Builder::new()
            .name(name)
            .spawn(move || pool.run_worker(worker_queue));
        if let Err(e) = spawned {
            self.workers.write().retain(|q| !Arc::ptr_eq(q, &queue));
            st.live -= 1;
            // Java's `Thread.start` failure is an `OutOfMemoryError`.
            std::panic::panic_any(super::throwable::JavaError {
                class_name: "java.lang.OutOfMemoryError".to_string(),
                message: Some(format!("unable to create native thread: {e}")),
            });
        }
    }

    fn run_worker(self: Arc<Inner>, queue: Arc<WorkQueue>) {
        CURRENT_WORKER.with(|c| *c.borrow_mut() = Some((Arc::clone(&self), Arc::clone(&queue))));
        let mut steal_from = 0usize;
        loop {
            self.active.fetch_add(1, Ordering::SeqCst);
            if let Some(task) = self.take(&queue, &mut steal_from) {
                // An interrupt meant for an earlier task is not this one's.
                thread_interrupt::interrupted();
                let (executed, runnable) = match task {
                    Task::Executed(r) => (true, r),
                    Task::Forked(r) => (false, r),
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(runnable));
                self.active.fetch_sub(1, Ordering::SeqCst);
                if let Err(payload) = result
                    && executed
                {
                    self.worker_exit(&queue, true);
                    crate::uncaught_exception::handle_uncaught_exception(
                        &*payload,
                        crate::uncaught_exception::CrashContextKind::Halt,
                    );
                    return;
                }
                continue;
            }
            self.active.fetch_sub(1, Ordering::SeqCst);
            let mut st = self.state.lock();
            if self.queued.load(Ordering::SeqCst) > 0 {
                continue;
            }
            self.try_terminate(&mut st);
            if st.run_state == RunState::Terminated {
                drop(st);
                self.worker_exit(&queue, false);
                return;
            }
            st.idle += 1;
            let timed_out = self.work.wait_for(&mut st, KEEP_ALIVE).timed_out();
            if st.signals > 0 {
                st.signals -= 1;
            } else {
                st.idle -= 1;
            }
            if timed_out
                && self.queued.load(Ordering::SeqCst) == 0
                && st.run_state == RunState::Running
            {
                drop(st);
                self.worker_exit(&queue, false);
                return;
            }
        }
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

    fn worker_exit(self: &Arc<Inner>, queue: &Arc<WorkQueue>, abruptly: bool) {
        CURRENT_WORKER.with(|c| *c.borrow_mut() = None);
        self.workers.write().retain(|q| !Arc::ptr_eq(q, queue));
        // The tasks left on the deque of a worker that died are cancelled.
        let left = std::mem::take(&mut *queue.tasks.lock());
        if !left.is_empty() {
            self.queued.fetch_sub(left.len(), Ordering::SeqCst);
        }
        drop(left);
        let mut st = self.state.lock();
        st.live -= 1;
        if abruptly && self.queued.load(Ordering::SeqCst) > 0 {
            drop(st);
            self.signal_work();
            st = self.state.lock();
        }
        self.try_terminate(&mut st);
    }

    /// Terminates a shut-down pool with no task queued or running, with the state's lock held.
    fn try_terminate(&self, st: &mut State) {
        if st.run_state == RunState::Shutdown
            && self.queued.load(Ordering::SeqCst) == 0
            && self.active.load(Ordering::SeqCst) == 0
        {
            st.run_state = RunState::Terminated;
            self.work.notify_all();
            *self.terminated.lock() = true;
            self.terminated.signal_all();
        }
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
