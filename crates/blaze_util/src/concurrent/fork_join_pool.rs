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
//!   which ships no source). Recorded on the oracle's JDK 25.0.2 with the pool
//!   `NamedForkJoinPool.newNamedPool` builds: ~/.cache/blaze/work/i3/java-concurrent-record/
//!   record-interrupt.txt (sha256 207a82d3…, scripts/java-concurrent-record), rows
//!   `leftoverInterrupt namedForkJoinPool(2)` `submitted-by-task-1` (false), `forked-by-task-1`
//!   (true) and `submitted-when-parked` (false).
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
//! - `shutdownNow` ([`ForkJoinPool::shutdown_now`]; JDK 25.0.1 src.zip, ForkJoinPool.java:4075,
//!   :2746 `tryTerminate`): the pool stops. `execute` from outside the pool is rejected as after
//!   `shutdown`; the workers other than the calling thread are interrupted; every queued task is
//!   taken out and cancelled, so a future of `submit` reports its cancellation; a worker takes no
//!   task after the stop, and an interruptible task it took before is cancelled instead of run;
//!   the pool terminates once its workers have ended. It returns an empty list, and does nothing
//!   on a terminated pool.
//!
//! Left out: `asyncMode` true (no caller passes it: `unreachable!`), `invoke`, the joins and
//! results of a forked task, the timed `get` (`submit`, `invokeAll` and the untimed `get` are
//! ported: [`ForkJoinPool::submit`], [`ForkJoinPool::invoke_all`], [`InterruptibleTask::get`]),
//! the common pool (no caller forks from a thread outside every pool: `unreachable!`), `close`,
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
//!
//! PORT: no Java counterpart (blocking engine, deleted in stage 7; restart plan r9 section 6,
//! state 1, steps 2 to 4, with errata 10 and 11): the parks with the continue flag
//! ([`managed_block_parked`]) and the resume tasks ([`ResumeTicket`]). Where Java's worker returns
//! from a function that found a dependency missing and goes on with its own deque, Blaze's
//! blocking frame parks; these give the parked worker's deque to the worker that takes its
//! place, newest first, and give the frame back a slot at the place where Java pushes the parent
//! again. Invariants: (4) a parked deque has at most one continuer, and a worker takes its own
//! deque first, then the deques it continues (the latest park first), then a submission, then
//! another deque's oldest task; (5) a lent slot runs one stack at a time and goes back to its
//! taker once, at the end of the task it was lent to or at the next park of that task's stack;
//! (6) each park ends once: by its resume, or by `end_block` (an abort, an interrupt, a dropped
//! resume), never both. Without the flag the take order is the one above without the second step.

use std::any::Any;
use std::cell::RefCell;
use std::collections::VecDeque;
#[cfg(any(test, feature = "testing"))]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex, MutexGuard, RwLock};

use super::executor::{Executor, ExecutorService, RejectedExecutionException, Runnable};
use super::interruptible_wait::Monitor;
use crate::thread_interrupt::{self, InterruptedException, ThreadInterrupt};

/// The JDK's documented default keep-alive time of a worker that finds no work.
const KEEP_ALIVE: Duration = Duration::from_secs(60);

/// How long a dormant thread waits for a worker to run before it ends, and how many threads of a
/// pool are dormant at most ([`Inner::next_start`]).
const DORMANT_KEEP_ALIVE: Duration = Duration::from_secs(2);
const MAX_DORMANT: usize = 64;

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
static NEXT_WORKER_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_TICKET_ID: AtomicU64 = AtomicU64::new(1);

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
    /// The resume of a parked frame: the worker that takes it lends its slot to the frame
    /// ([`ResumeTicket`]).
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7; restart plan r9 section 6,
    /// state 1, step 4).
    Resume(ResumeTask),
}

/// A worker's own deque: pushed and popped at the back by its worker, stolen at the front.
struct WorkQueue {
    tasks: Mutex<VecDeque<Task>>,
}

impl WorkQueue {
    fn new() -> Arc<WorkQueue> {
        Arc::new(WorkQueue {
            tasks: Mutex::new(VecDeque::new()),
        })
    }
}

/// The deque of a park with the continue flag, on the pool's stack of parked deques.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7; restart plan r9 section 6,
/// state 1, steps 2 and 3, N-32 as amended by erratum 10 E4).
struct ParkedDeque {
    /// The id of the park's ticket.
    ticket: u64,
    deque: Arc<WorkQueue>,
    /// The worker that parked (whose own deque this was at the park).
    owner: u64,
    /// The deque is no longer its owner's own deque (the owner ended, or took a new deque after
    /// a return on a lent slot): it stays in the pool's deques, for thieves, until it is empty.
    orphaned: bool,
    /// The worker that continues it.
    continuer: Option<u64>,
    /// The park this deque was passed to when its continuer parked: whoever continues that park
    /// continues this one too.
    passed_to: Option<u64>,
    /// The park is in progress. After a return on a lent slot the record stays until the deque
    /// is empty; after a return by `end_block` it is removed.
    block_active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RunState {
    Running,
    Shutdown,
    /// Stopped by [`ForkJoinPool::shutdown_now`] (the JDK's `STOP` bit); terminated next.
    Stop,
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
    /// Slots lent by the takers of resume tasks to parked frames ([`ResumeTicket`]). A taker
    /// stays counted in `blocked`, and its slot in `running` with the stack that runs on it, so
    /// a lending changes neither the worker limit nor the running count.
    lent_slots: usize,
    /// The deques of parks with the continue flag, the latest park last.
    parked: Vec<ParkedDeque>,
    /// The threads of the live workers, by worker id, for the interrupts of
    /// [`ForkJoinPool::shutdown_now`] (the owners of the worker queues, JDK 25.0.1 src.zip,
    /// ForkJoinPool.java:2848 `interruptAll`).
    worker_threads: Vec<(u64, std::thread::ThreadId, ThreadInterrupt)>,
    /// The dormant threads that no start of `starts` is meant for ([`Inner::next_start`]).
    dormant: usize,
    /// The workers to be run by dormant threads.
    starts: Vec<WorkerStart>,
}

/// What a thread needs to run a worker: its deque and its budget.
type WorkerStart = (Arc<WorkQueue>, Option<Arc<dyn SpareThreadBudget>>);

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
    /// Where the idle workers wait.
    work: Condvar,
    /// Where the threads that return from a block wait for a slot.
    slot: Condvar,
    /// Where the dormant threads wait for a worker to run.
    start: Condvar,
    terminated: Arc<Monitor<bool>>,
    /// Calls of `execute`, for the test that spies on them in Java.
    #[cfg(test)]
    execute_calls: AtomicUsize,
    #[cfg(test)]
    test_hooks: TestHooks,
    /// Makes the next thread start fail, as a thread factory that refuses a thread
    /// ([`ForkJoinPool::fail_next_worker_spawn_for_testing`]).
    #[cfg(any(test, feature = "testing"))]
    fail_next_spawn: AtomicBool,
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
    /// Runs on the next parked frame that finds its slot lent, before it takes the slot, with
    /// the pool's lock released.
    pub(crate) before_take_lent: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// Runs on the next taker that finds a resume pushed before its park began, before it
    /// waits for the park, with the pool's lock released.
    pub(crate) resume_before_park: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

thread_local! {
    /// The pool and the deque of the worker this thread is.
    static CURRENT_WORKER: RefCell<Option<(Arc<Inner>, Arc<WorkQueue>)>> =
        const { RefCell::new(None) };
    /// The pool whose slot this thread holds in a worker's place ([`WorkerSlot::hold`]).
    static HELD_SLOT: RefCell<Option<Arc<Inner>>> = const { RefCell::new(None) };
    /// This thread is inside [`managed_block`].
    static BLOCKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The stack this thread runs on: its own as a worker, or the worker's whose slot it holds
    /// as that worker ([`WorkerSlot::hold_as_worker`]).
    static STACK: RefCell<Option<Arc<StackState>>> = const { RefCell::new(None) };
}

/// The stack of a worker, shared with the threads that hold its slot as that worker.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7; restart plan r9 section 6,
/// state 1, N-28, and erratum 10 E2 and E4).
struct StackState {
    worker: u64,
    pool: Arc<Inner>,
    /// The worker's own deque (a new one after a return on a lent slot, N-32).
    own: Mutex<Arc<WorkQueue>>,
    /// The slot lent to the task this stack runs, if any. It belongs to the task, not to one
    /// thread of the stack (erratum 10 E2).
    lent: Mutex<Option<Lending>>,
}

/// A slot lent to a stack: the park's ticket, and the taker's deque, where the stack pushes
/// while it runs on the slot (the continuation of the task the taker took).
struct Lending {
    ticket: Arc<TicketInner>,
    taker_deque: Arc<WorkQueue>,
}

impl StackState {
    /// The deque the stack pushes onto: the taker's while it runs on a lent slot, else its own.
    fn push_deque(&self) -> Arc<WorkQueue> {
        if let Some(lending) = self.lent.lock().as_ref() {
            return Arc::clone(&lending.taker_deque);
        }
        Arc::clone(&self.own.lock())
    }
}

/// The deque the calling thread pushes onto for the pool `pool_id`: none when it runs on no
/// stack of that pool (its tasks are submissions).
fn current_push_target(pool_id: u64) -> Option<Arc<WorkQueue>> {
    STACK.with(|s| {
        s.borrow()
            .as_ref()
            .filter(|stack| stack.pool.id == pool_id)
            .map(|stack| stack.push_deque())
    })
}

/// The state of a park's ticket.
enum TicketState {
    /// Made by [`managed_block_parked_with`]; its park has not begun yet.
    BeforePark,
    /// Its resume task is queued, pushed before its park began: a taker waits for the park to
    /// begin, which turns this into `ResumePushed`.
    PushedBeforePark,
    /// Parked; no resume pushed.
    Waiting,
    /// Its resume task is queued.
    ResumePushed,
    /// A taker lent its slot, and waits for it; the deque is the taker's.
    Lent(Arc<WorkQueue>),
    /// The lent slot went back to its taker.
    Returned,
    /// The resume task was dropped unrun: the frame returns by `end_block`.
    Dropped,
    /// The wait ended another way: a resume pushed later does nothing.
    Ended,
}

struct TicketInner {
    id: u64,
    pool: Weak<Inner>,
    state: Mutex<TicketState>,
    /// Signalled at the changes of `state` a taker or the parked frame waits for; its waits are
    /// under the lock of the pool's state, which every such change holds.
    changed: Condvar,
}

/// The ticket of one park with the continue flag ([`managed_block_parked`]): the engine pushes
/// the park's resume with it, at the place where Java pushes the parent again.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7; restart plan r9 section 6,
/// state 1, step 4 and N-30). A ticket of a park that recorded nothing (a thread without a
/// worker's stack, or a park inside another block) is inert: its resume is never pushed, and the
/// park ends by `end_block` when its wait ends.
#[derive(Clone)]
pub struct ResumeTicket {
    inner: Option<Arc<TicketInner>>,
}

impl ResumeTicket {
    fn inert() -> ResumeTicket {
        ResumeTicket { inner: None }
    }

    /// Whether the park recorded nothing, so that no resume can be pushed.
    pub fn is_inert(&self) -> bool {
        self.inner.is_none()
    }

    /// Pushes the park's resume task where the calling thread pushes its tasks: onto the deque of
    /// the stack it runs on, if that stack is of the park's pool, else as a submission to that
    /// pool, first in, first out. False when nothing was pushed: the ticket is inert, the wait
    /// ended another way first (the first end wins), or the pool takes no submission any more.
    pub fn push_resume(&self) -> bool {
        let Some(ticket) = &self.inner else {
            return false;
        };
        let Some(pool) = ticket.pool.upgrade() else {
            return false;
        };
        let target = current_push_target(pool.id);
        let mut st = pool.state.lock();
        {
            let mut state = ticket.state.lock();
            let next = match *state {
                TicketState::Waiting => TicketState::ResumePushed,
                TicketState::BeforePark => TicketState::PushedBeforePark,
                _ => return false,
            };
            if target.is_none() && st.run_state != RunState::Running {
                return false;
            }
            *state = next;
        }
        let task = Task::Resume(ResumeTask {
            ticket: Arc::clone(ticket),
            ran: false,
        });
        match target {
            Some(deque) => deque.tasks.lock().push_back(task),
            None => pool.submissions.lock().push_back(task),
        }
        pool.queued.fetch_add(1, Ordering::SeqCst);
        pool.signal_work_locked(&mut st);
        true
    }
}

/// A queued resume task. Dropped unrun (the pool cancels the deque of a worker that died), it
/// ends its park's wait so that the frame returns by `end_block`.
struct ResumeTask {
    ticket: Arc<TicketInner>,
    ran: bool,
}

impl Drop for ResumeTask {
    fn drop(&mut self) {
        if self.ran {
            return;
        }
        let Some(pool) = self.ticket.pool.upgrade() else {
            return;
        };
        let _st = pool.state.lock();
        let mut state = self.ticket.state.lock();
        if matches!(
            *state,
            TicketState::ResumePushed | TicketState::PushedBeforePark
        ) {
            *state = TicketState::Dropped;
            self.ticket.changed.notify_all();
        }
    }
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
                    lent_slots: 0,
                    parked: Vec::new(),
                    worker_threads: Vec::new(),
                    dormant: 0,
                    starts: Vec::new(),
                }),
                budget: RwLock::new(None),
                work: Condvar::new(),
                slot: Condvar::new(),
                start: Condvar::new(),
                terminated: Monitor::new(false),
                #[cfg(test)]
                execute_calls: AtomicUsize::new(0),
                #[cfg(test)]
                test_hooks: TestHooks::default(),
                #[cfg(any(test, feature = "testing"))]
                fail_next_spawn: AtomicBool::new(false),
            }),
        }
    }

    /// `ForkJoinTask.getPool() == this`: whether the calling thread is a worker of this pool.
    pub fn is_current_worker_pool(&self) -> bool {
        // A worker runs on its own stack; a thread that holds a worker's slot as that worker
        // (`WorkerSlot::hold_as_worker`) stands for it.
        STACK.with(|s| {
            s.borrow()
                .as_ref()
                .is_some_and(|stack| stack.pool.id == self.inner.id)
        })
    }

    /// Whether the calling thread is a worker thread of any pool, the thread-class test that
    /// picks `submit`'s adapter (ForkJoinPool.java:3211). A thread that stands for a worker
    /// ([`WorkerSlot::hold_as_worker`]) counts, as in [`ForkJoinPool::is_current_worker_pool`].
    fn is_current_thread_a_worker() -> bool {
        STACK.with(|s| s.borrow().is_some())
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
            && st.run_state < RunState::Stop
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

    /// The slots lent to parked frames and the parked deques on the pool's stack (for tests).
    ///
    /// PORT: no Java counterpart; a test hook, public because blaze_skyframe's executor tests
    /// read it.
    pub fn lent_and_parked_for_testing(&self) -> (usize, usize) {
        let st = self.inner.state.lock();
        (st.lent_slots, st.parked.len())
    }

    /// Makes the next worker start of this pool fail, as a thread factory that refuses a thread:
    /// the start panics with Java's `OutOfMemoryError` ("unable to create native thread").
    ///
    /// PORT: no Java counterpart; a test hook, public for blaze_skyframe's engine tests (the
    /// `testing` feature).
    #[cfg(any(test, feature = "testing"))]
    pub fn fail_next_worker_spawn_for_testing(&self) {
        self.inner.fail_next_spawn.store(true, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub(crate) fn test_hooks(&self) -> &TestHooks {
        &self.inner.test_hooks
    }

    /// Blocked threads that returned and wait for a slot (for tests).
    #[cfg(test)]
    pub(crate) fn returning_for_testing(&self) -> usize {
        self.inner.state.lock().returning
    }
}

impl Default for ForkJoinPool {
    fn default() -> Self {
        ForkJoinPool::new()
    }
}

/// What [`ForkJoinPool::submit`] and [`ForkJoinPool::invoke_all`] run: Java's `Callable`. It
/// throws by panicking (see the `throwable` module).
pub type Callable<T> = Box<dyn FnOnce() -> T + Send + 'static>;

impl ForkJoinPool {
    /// `submit(task)` from a thread that is not a worker of any pool: the callable as an
    /// interruptible task ([`InterruptibleTask`]), queued as `execute` queues a task (so after
    /// `shutdown` it is rejected the same way).
    // Java (JDK 25.0.2): java.base java/util/concurrent/ForkJoinPool.java:3208 ForkJoinPool.submit
    pub fn submit<T: Send + 'static>(&self, task: Callable<T>) -> Arc<InterruptibleTask<T>> {
        // PORT: skipped (dead-at-pin): every caller of submit(Callable) on a ForkJoinPool at the pin (ActionGraphProtoOutputFormatterCallback.java:163, SequencedSkyframeExecutor.java:605) runs on the command thread and makes the pool a few lines before (:159-160, :601-603), so none is a worker thread of any pool; Java gives a worker of any pool a ForkJoinTask.AdaptedCallable instead (ForkJoinPool.java:3211-3212), and pushes a worker of this pool's task onto its own queue (poolSubmit :2616-2617): ForkJoinPool.submit (from a worker of any pool)
        crate::check_state!(
            !Self::is_current_thread_a_worker(),
            "ForkJoinPool.submit called from a worker of a pool"
        );
        let f = InterruptibleTask::adapt(task);
        self.pool_submit(&f);
        f
    }

    /// `invokeAll(tasks)`: each callable as an interruptible task, all queued, then joined from
    /// the last to the first; the tasks, all done, in their order. If the joining thread is
    /// interrupted (or anything else is thrown), every task is cancelled with an interrupt of
    /// its runner and the exception leaves.
    // Java (JDK 25.0.2): java.base java/util/concurrent/ForkJoinPool.java:3387 ForkJoinPool.invokeAll
    // Java (JDK 25.0.2): java.base java/util/concurrent/ForkJoinPool.java:3365 ForkJoinPool.invokeAll
    pub fn invoke_all<T: Send + 'static>(
        &self,
        tasks: Vec<Callable<T>>,
    ) -> Result<Vec<Arc<InterruptibleTask<T>>>, InterruptedException> {
        // PORT: skipped (dead-at-pin): every caller of invokeAll on a ForkJoinPool at the pin (ActionGraphProtoOutputFormatterCallback.java:164, SequencedSkyframeExecutor.java:606) runs on the command thread and makes the pool a few lines before (:159-160, :601-603), so none is a worker thread of any pool; Java adapts every task as interruptible whatever the thread (ForkJoinPool.java:3371), pushes a worker of this pool's tasks onto its own queue (poolSubmit :2616-2617), and the join on a worker thread of any pool helps and compensates in its own pool (ForkJoinTask.java:488-491, :497-499): ForkJoinPool.invokeAll (from a worker of any pool)
        crate::check_state!(
            !Self::is_current_thread_a_worker(),
            "ForkJoinPool.invokeAll called from a worker of a pool"
        );
        let mut futures: Vec<Arc<InterruptibleTask<T>>> = Vec::with_capacity(tasks.len());
        // Whatever is thrown while the tasks are submitted or joined cancels every future made
        // so far, with an interrupt of its runner, and then leaves (:3379-3383): here a panic of
        // a submission (a rejection) and the join's InterruptedException.
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for t in tasks {
                let f = InterruptibleTask::adapt(t);
                futures.push(f.clone());
                self.pool_submit(&f);
            }
            for f in futures.iter().rev() {
                f.quietly_join_pool_invoke_all_task()?;
            }
            Ok::<(), InterruptedException>(())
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

    /// The pool's submission of a task, here from outside the pool: the task's run, queued as
    /// `execute` queues one.
    // Java (JDK 25.0.2): java.base java/util/concurrent/ForkJoinPool.java:2614 ForkJoinPool.poolSubmit
    fn pool_submit<T: Send + 'static>(&self, f: &Arc<InterruptibleTask<T>>) {
        // A queued task the pool drops without running it is cancelled, as the JDK's pool
        // cancels each task it takes out of a queue unrun (JDK 25.0.1 src.zip,
        // ForkJoinPool.java:2830 `cleanQueues` under `shutdownNow`, and `WorkQueue.cancelTasks`
        // at :1862, `deregisterWorker`, for the deque of a worker that died).
        let mut unrun = CancelUnrun(Some(f.clone()));
        self.execute(Box::new(move || {
            if let Some(f) = unrun.0.take() {
                f.run();
            }
        }));
    }
}

/// The future of a queued submission, cancelled (`cancel(false)`) if its task is dropped before
/// it runs.
// Java (JDK 25.0.1): java.base java/util/concurrent/ForkJoinPool.java:2830 ForkJoinPool.cleanQueues
struct CancelUnrun<T: Send + 'static>(Option<Arc<InterruptibleTask<T>>>);

impl<T: Send + 'static> Drop for CancelUnrun<T> {
    fn drop(&mut self) {
        if let Some(f) = self.0.take() {
            f.cancel(false);
        }
    }
}

/// The outcome of an [`InterruptibleTask`] as `get` reports it: Java's `ExecutionException`
/// over the task's exception, or over a `CancellationException` (an `InterruptibleTask` wraps
/// that one too, ForkJoinTask.java:543-546).
#[derive(Clone, Debug)]
pub struct ExecutionException {
    /// `getCause()`.
    pub cause: ExecutionCause,
}

/// The cause of an [`ExecutionException`].
///
/// PORT: when the task threw on another thread, Java's `getCause()` is a new instance of the
/// thrown exception's class that wraps the original, made by reflection (ForkJoinTask.java:545-566,
/// JDK 25.0.2); Rust cannot make one, so the cause is the original. `Throwables.getRootCause`, the
/// only reader at the pin (ActionGraphProtoOutputFormatterCallback.java:171,
/// SequencedSkyframeExecutor.java:613), finds the same exception either way.
#[derive(Clone, Debug)]
pub enum ExecutionCause {
    /// `java.util.concurrent.CancellationException`.
    Cancellation,
    /// What the task threw (the payload of its panic).
    Thrown(Arc<Mutex<super::throwable::Throwable>>),
}

/// What `Future.get` throws.
#[derive(Clone, Debug)]
pub enum GetError {
    /// The waiting thread was interrupted.
    Interrupted(InterruptedException),
    /// The task completed abnormally.
    Execution(ExecutionException),
}

/// The state of an [`InterruptibleTask`]: Java's `status`, its result or exception, and
/// `runner`.
struct TaskState<T> {
    /// `callable`, until the task runs.
    callable: Option<Callable<T>>,
    outcome: TaskOutcome<T>,
    /// `runner`: the thread running the callable.
    runner: Option<ThreadInterrupt>,
}

enum TaskOutcome<T> {
    Pending,
    Normal(T),
    Thrown(Arc<Mutex<super::throwable::Throwable>>),
    Cancelled,
}

/// `ForkJoinTask.adaptInterruptible(callable)`: an `AdaptedInterruptibleCallable`, the future
/// [`ForkJoinPool::submit`] and [`ForkJoinPool::invoke_all`] give back. Its run records the
/// running thread, so that `cancel(true)` interrupts it; a caller waiting in `get` never runs
/// the task itself (`setNoUserHelp`, ForkJoinTask.java:1646).
// Java (JDK 25.0.2): java.base java/util/concurrent/ForkJoinTask.java:1705 ForkJoinTask.AdaptedInterruptibleCallable
// Java (JDK 25.0.2): java.base java/util/concurrent/ForkJoinTask.java:1642 ForkJoinTask.InterruptibleTask
pub struct InterruptibleTask<T> {
    monitor: Arc<Monitor<TaskState<T>>>,
}

impl<T: Send + 'static> InterruptibleTask<T> {
    // Java (JDK 25.0.2): java.base java/util/concurrent/ForkJoinTask.java:1468 ForkJoinTask.adaptInterruptible
    fn adapt(callable: Callable<T>) -> Arc<InterruptibleTask<T>> {
        Arc::new(InterruptibleTask {
            monitor: Monitor::new(TaskState {
                callable: Some(callable),
                outcome: TaskOutcome::Pending,
                runner: None,
            }),
        })
    }

    /// Runs the callable on the calling worker, unless the task is already done (cancelled);
    /// whatever it throws becomes the task's exception, `Error`s included. On a worker of a pool
    /// that is stopping ([`ForkJoinPool::shutdown_now`]) the task is cancelled instead, with an
    /// interrupt of its runner, the calling thread.
    // Java (JDK 25.0.2): java.base java/util/concurrent/ForkJoinTask.java:507 ForkJoinTask.doExec
    // Java (JDK 25.0.2): java.base java/util/concurrent/ForkJoinTask.java:1649 ForkJoinTask.InterruptibleTask.exec
    fn run(&self) {
        {
            let mut st = self.monitor.lock();
            // doExec: only a task not yet done runs (:508).
            if !matches!(st.outcome, TaskOutcome::Pending) {
                return;
            }
            // The flag is cleared and this thread recorded as the runner (:1650-1651).
            thread_interrupt::interrupted();
            st.runner = Some(ThreadInterrupt::current());
        }
        // A worker thread whose pool is stopping cancels the task, which interrupts this thread as
        // its runner, and does not run it (JDK 25.0.1 src.zip, ForkJoinTask.java:1653-1655). The
        // pool's state is read with the task's lock released: no pool lock is taken under it.
        let stopping = CURRENT_WORKER.with(|c| {
            c.borrow()
                .as_ref()
                .is_some_and(|(pool, _)| pool.state.lock().run_state == RunState::Stop)
        });
        if stopping {
            self.cancel(true);
            self.monitor.lock().runner = None;
            return;
        }
        let callable = {
            let mut st = self.monitor.lock();
            // The callable runs only if the task is still not done; the runner is forgotten
            // however the run ends (JDK 25.0.1 src.zip, ForkJoinTask.java:1658, :1666).
            if !matches!(st.outcome, TaskOutcome::Pending) {
                st.runner = None;
                return;
            }
            st.callable.take().expect("an interruptible task runs once")
        };
        // The callable's value is the result; whatever it throws, an Error included, is the
        // task's exception (:1657-1661, :511-513).
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(callable));
        let mut st = self.monitor.lock();
        // The runner is forgotten when the run ends, however it ends (:1665).
        st.runner = None;
        // A cancel that came first stays the outcome (setDone and trySetThrown leave a done
        // status alone, :339-345, :358).
        if matches!(st.outcome, TaskOutcome::Pending) {
            st.outcome = match result {
                Ok(value) => TaskOutcome::Normal(value),
                Err(payload) => TaskOutcome::Thrown(Arc::new(Mutex::new(
                    super::throwable::Throwable::from_panic(payload),
                ))),
            };
        }
        drop(st);
        self.monitor.signal_all();
    }

    /// `cancel(mayInterruptIfRunning)`: marks the task cancelled unless it is done, wakes its
    /// waiters, and with `true` interrupts the thread running it. `true` if the task is now
    /// cancelled (also when it already was), `false` if it had completed.
    // Java (JDK 25.0.2): java.base java/util/concurrent/ForkJoinTask.java:1684 ForkJoinTask.InterruptibleTask.cancel
    // Java (JDK 25.0.2): java.base java/util/concurrent/ForkJoinTask.java:1672 ForkJoinTask.InterruptibleTask.interruptIfRunning
    // Java (JDK 25.0.2): java.base java/util/concurrent/ForkJoinTask.java:339 ForkJoinTask.trySetCancelled
    pub fn cancel(&self, may_interrupt_if_running: bool) -> bool {
        let mut st = self.monitor.lock();
        match st.outcome {
            TaskOutcome::Pending => {}
            // A task cancelled before answers true (:1687).
            TaskOutcome::Cancelled => return true,
            TaskOutcome::Normal(_) | TaskOutcome::Thrown(_) => return false,
        }
        st.outcome = TaskOutcome::Cancelled;
        let runner = st.runner.clone();
        drop(st);
        self.monitor.signal_all();
        if may_interrupt_if_running && let Some(runner) = runner {
            runner.interrupt();
        }
        true
    }

    /// Runs the task on the calling thread, as a worker that took it runs it (for tests).
    #[cfg(test)]
    pub(crate) fn run_for_testing(&self) {
        self.run();
    }

    /// `isDone()`.
    pub fn is_done(&self) -> bool {
        !matches!(self.monitor.lock().outcome, TaskOutcome::Pending)
    }

    /// `isCancelled()`.
    pub fn is_cancelled(&self) -> bool {
        matches!(self.monitor.lock().outcome, TaskOutcome::Cancelled)
    }

    /// `get()`: waits for the task; its value, or an [`ExecutionException`] over what it threw or
    /// over its cancellation. A waiting thread that is interrupted (before the wait, if the task
    /// is not done, or during it) gets [`GetError::Interrupted`], its flag cleared.
    // Java (JDK 25.0.2): java.base java/util/concurrent/ForkJoinTask.java:1011 ForkJoinTask.get
    // Java (JDK 25.0.2): java.base java/util/concurrent/ForkJoinTask.java:537 ForkJoinTask.getException
    pub fn get(&self) -> Result<T, GetError>
    where
        T: Clone,
    {
        // PORT: skipped (dead-at-pin): every caller of get on these futures at the pin (ActionGraphProtoOutputFormatterCallback.java:166 and :170, SequencedSkyframeExecutor.java:608 and :612) runs on the command thread, so none is a worker thread of any pool; Java's wait on a worker thread helps and compensates in that worker's pool (ForkJoinTask.awaitDone, ForkJoinTask.java:488-491, :497-499), where this wait on the task's monitor would hold the worker's slot: ForkJoinTask.get (from a worker of any pool)
        crate::check_state!(
            !ForkJoinPool::is_current_thread_a_worker(),
            "ForkJoinTask.get called from a worker of a pool"
        );
        let mut st = self.monitor.lock();
        if matches!(st.outcome, TaskOutcome::Pending) {
            // An interrupt already set ends the call; else the wait is interruptible
            // (:1015-1016).
            if thread_interrupt::interrupted() {
                return Err(GetError::Interrupted(InterruptedException));
            }
            self.monitor
                .wait_while_interruptibly(
                    &mut st,
                    |st| matches!(st.outcome, TaskOutcome::Pending),
                    None,
                )
                .map_err(GetError::Interrupted)?;
        }
        match &st.outcome {
            TaskOutcome::Normal(value) => Ok(value.clone()),
            TaskOutcome::Thrown(t) => Err(GetError::Execution(ExecutionException {
                cause: ExecutionCause::Thrown(t.clone()),
            })),
            TaskOutcome::Cancelled => Err(GetError::Execution(ExecutionException {
                cause: ExecutionCause::Cancellation,
            })),
            TaskOutcome::Pending => unreachable!("the wait ends only when the task is done"),
        }
    }

    /// `quietlyJoinPoolInvokeAllTask(0L)`: waits for the task without reporting its outcome;
    /// `Err` if the waiting thread is interrupted before the wait (the task not done) or during
    /// it.
    // Java (JDK 25.0.2): java.base java/util/concurrent/ForkJoinTask.java:1122 ForkJoinTask.quietlyJoinPoolInvokeAllTask
    fn quietly_join_pool_invoke_all_task(&self) -> Result<(), InterruptedException> {
        let mut st = self.monitor.lock();
        if matches!(st.outcome, TaskOutcome::Pending) {
            if thread_interrupt::interrupted() {
                return Err(InterruptedException);
            }
            self.monitor.wait_while_interruptibly(
                &mut st,
                |st| matches!(st.outcome, TaskOutcome::Pending),
                None,
            )?;
        }
        Ok(())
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
    /// The stack the calling thread ran on, if any: a worker's own, or the one it held as that
    /// worker.
    stack: Option<Arc<StackState>>,
}

impl WorkerSlot {
    /// The calling thread's slot, if it has one.
    pub fn current() -> Option<WorkerSlot> {
        let stack = STACK.with(|s| s.borrow().clone());
        CURRENT_WORKER
            .with(|c| c.borrow().as_ref().map(|(pool, _)| Arc::clone(pool)))
            .or_else(|| HELD_SLOT.with(|h| h.borrow().clone()))
            .map(|pool| WorkerSlot { pool, stack })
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

    /// [`WorkerSlot::hold`], with the calling thread standing for the worker whose slot it holds
    /// for the whole of `f`: its pushes go onto that worker's deque (or onto the taker's while
    /// the slot is lent to the worker's task), it counts as a worker of the pool, and a park with
    /// the continue flag records that worker's deque. A thread started by such a thread passes
    /// the same identity on. On a slot taken from a thread with no worker's stack, this is
    /// [`WorkerSlot::hold`].
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7; restart plan r9 section 6,
    /// state 1, N-28, and erratum 10 E4). Invariant: the thread is not a second worker, so the
    /// pool's counts do not change; the worker under it, joined, takes no task.
    pub fn hold_as_worker<T>(&self, f: impl FnOnce() -> T) -> T {
        let Some(stack) = &self.stack else {
            return self.hold(f);
        };
        struct Reset(Option<Arc<StackState>>);
        impl Drop for Reset {
            fn drop(&mut self) {
                let previous = self.0.take();
                STACK.with(|s| *s.borrow_mut() = previous);
            }
        }
        let previous = STACK.with(|s| s.borrow_mut().replace(Arc::clone(stack)));
        let _reset = Reset(previous);
        self.hold(f)
    }
}

/// `ForkJoinTask.adapt(runnable).fork()` on a worker thread: the task goes onto the calling
/// worker's own deque.
// PORT: JDK class ForkJoinTask, behaviour from its documented contract; not a port of its source
pub fn fork(runnable: Runnable) {
    // A worker's stack, or the stack of the worker a thread stands for (`hold_as_worker`); the
    // deque is the taker's while the stack runs on a lent slot.
    let current = STACK.with(|s| s.borrow().clone());
    match current {
        Some(stack) => stack
            .pool
            .push_own(&stack.push_deque(), Task::Forked(runnable)),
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
/// PORT: no Java counterpart (blocking engine, deleted in stage 7; see the module note). It also
/// stands for the JDK's `ForkJoinPool.managedBlock` under the untimed waits of the queue and the
/// stack (blocking_queue.rs, `Elements::wait_untimed`), so stage 7 keeps it or a reduced form.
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
    let stack = slot.stack;
    pool.begin_block(force, stack.as_deref(), None);
    BLOCKED.with(|b| b.set(true));
    let _end = EndBlock {
        pool: &pool,
        force,
        stack: stack.as_deref(),
        ticket: None,
    };
    f()
}

/// Ends a block when dropped, however `f` leaves.
struct EndBlock<'a> {
    pool: &'a Arc<Inner>,
    force: bool,
    stack: Option<&'a StackState>,
    ticket: Option<&'a Arc<TicketInner>>,
}

impl Drop for EndBlock<'_> {
    fn drop(&mut self) {
        BLOCKED.with(|b| b.set(false));
        self.pool.end_block(self.force, self.stack, self.ticket);
    }
}

/// [`managed_block`] with the continue flag: the calling worker's deque is recorded as parked
/// until the block ends (and after a return on a lent slot, until the deque is empty), so that
/// the worker that takes the slot back continues it from its newest end. `f` gets the park's
/// ticket: a resume pushed with it ([`ResumeTicket::push_resume`]) ends the park on the slot its
/// taker lends, without waiting for a free one; a wait that ends otherwise returns by the usual
/// wait for a slot. On a thread with no worker's stack (a slot held with [`WorkerSlot::hold`]),
/// this is [`managed_block`] with an inert ticket; on a thread with no slot, or inside another
/// block, `f` just runs with an inert ticket.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7; restart plan r9 section 6,
/// state 1, steps 2 to 4, N-28 to N-32; erratum 10 E2 and E4; erratum 11 F1 to F5). Java's frame
/// does not wait: its function returns, and its worker goes on with its own deque; the parent is
/// pushed again by the commit of its last dependency. Invariants: those of [`managed_block`],
/// and (4) to (6) of the module note.
pub fn managed_block_parked<T>(force: bool, f: impl FnOnce(&ResumeTicket) -> T) -> T {
    if BLOCKED.with(|b| b.get()) {
        return f(&ResumeTicket::inert());
    }
    let Some(slot) = WorkerSlot::current() else {
        return f(&ResumeTicket::inert());
    };
    let Some(stack) = slot.stack else {
        return managed_block(force, || f(&ResumeTicket::inert()));
    };
    let pool = slot.pool;
    let ticket = Arc::new(TicketInner {
        id: NEXT_TICKET_ID.fetch_add(1, Ordering::SeqCst),
        pool: Arc::downgrade(&pool),
        state: Mutex::new(TicketState::Waiting),
        changed: Condvar::new(),
    });
    pool.begin_block(force, Some(&stack), Some(&ticket));
    BLOCKED.with(|b| b.set(true));
    let _end = EndBlock {
        pool: &pool,
        force,
        stack: Some(&stack),
        ticket: Some(&ticket),
    };
    f(&ResumeTicket {
        inner: Some(Arc::clone(&ticket)),
    })
}

/// [`managed_block_parked`], with `before` run first, while the calling thread still holds its
/// slot and runs: it gets the park's ticket, and a resume it pushes with it goes where the
/// thread pushes now, in the order of its other pushes, before any continuer can take from the
/// deque. A taker that finds such a resume before the park has begun waits for the park to
/// begin. If `before` panics, the ticket ends (a resume it pushed does nothing) and no park
/// begins. Where [`managed_block_parked`] gives an inert ticket, `before` and `f` get one too.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7; restart plan r9 section 6,
/// N-29, and erratum 10 E3): Java pushes the inline parent at its place among the reverse deps
/// of the commit (ParallelEvaluatorContext.java:120-127); here the stack that would return into
/// that parent parks after its resume is pushed at that place.
pub fn managed_block_parked_with<B, T>(
    force: bool,
    before: impl FnOnce(&ResumeTicket) -> B,
    f: impl FnOnce(&ResumeTicket, B) -> T,
) -> T {
    let slot = if BLOCKED.with(|b| b.get()) {
        None
    } else {
        WorkerSlot::current()
    };
    let Some(slot) = slot else {
        let ticket = ResumeTicket::inert();
        let b = before(&ticket);
        return f(&ticket, b);
    };
    let Some(stack) = slot.stack else {
        let ticket = ResumeTicket::inert();
        let b = before(&ticket);
        return managed_block(force, || f(&ticket, b));
    };
    let pool = slot.pool;
    let ticket = Arc::new(TicketInner {
        id: NEXT_TICKET_ID.fetch_add(1, Ordering::SeqCst),
        pool: Arc::downgrade(&pool),
        state: Mutex::new(TicketState::BeforePark),
        changed: Condvar::new(),
    });
    let handle = ResumeTicket {
        inner: Some(Arc::clone(&ticket)),
    };
    let b = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| before(&handle))) {
        Ok(b) => b,
        Err(payload) => {
            let st = pool.state.lock();
            *ticket.state.lock() = TicketState::Ended;
            ticket.changed.notify_all();
            drop(st);
            std::panic::resume_unwind(payload);
        }
    };
    pool.begin_block(force, Some(&stack), Some(&ticket));
    BLOCKED.with(|b| b.set(true));
    let _end = EndBlock {
        pool: &pool,
        force,
        stack: Some(&stack),
        ticket: Some(&ticket),
    };
    f(&handle, b)
}

fn pop_oldest(tasks: &mut VecDeque<Task>) -> Option<Task> {
    let task = tasks.pop_front();
    give_back_room(tasks);
    task
}

fn pop_newest(tasks: &mut VecDeque<Task>) -> Option<Task> {
    let task = tasks.pop_back();
    give_back_room(tasks);
    task
}

/// Frees most of the room of a queue that is nearly empty again: an evaluation queues up to
/// millions of tasks at its start.
///
/// PORT: no Java counterpart (memory).
fn give_back_room(tasks: &mut VecDeque<Task>) {
    let capacity = tasks.capacity();
    if capacity > 4096 && tasks.len() < capacity / 8 {
        tasks.shrink_to(capacity / 4);
    }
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

    /// Wakes the threads that can go on in the state `st`: a returning thread that can take a
    /// slot, the idle workers beyond the limit (they end), or an idle worker for a queued task.
    /// Every change of the state that can let one of them go on calls it. One thread is woken
    /// for one slot: whoever takes it calls this again (or `signal_work_locked`), so the next
    /// one follows. Any idle worker can take any task (`take`).
    fn wake(&self, st: &State) {
        if st.returning > 0
            && st.running < self.parallelism
            && st.live < self.parallelism + st.blocked
        {
            self.slot.notify_one();
        }
        if st.idle == 0 {
            return;
        }
        if st.run_state != RunState::Running {
            self.work.notify_all();
            return;
        }
        let beyond_limit = st.live.saturating_sub(self.worker_limit(st));
        if beyond_limit > 0 {
            for _ in 0..beyond_limit.min(st.idle) {
                self.work.notify_one();
            }
        } else if self.queued.load(Ordering::SeqCst) > 0 && self.slot_free(st) {
            self.work.notify_one();
        }
    }

    /// Wakes every thread that waits for the pool's state (a change of `run_state`).
    fn wake_all(&self) {
        self.work.notify_all();
        self.slot.notify_all();
        self.start.notify_all();
    }

    /// Wakes the idle workers, or starts one if none is idle, a slot is free and the pool is
    /// below its worker limit.
    fn signal_work(self: &Arc<Inner>) {
        let mut st = self.state.lock();
        self.signal_work_locked(&mut st);
    }

    fn signal_work_locked(self: &Arc<Inner>, st: &mut State) {
        // A stopping pool starts no worker (JDK 25.0.1 src.zip, ForkJoinPool.java:1751
        // `createWorker`).
        if st.idle > 0 {
            self.wake(st);
        } else if self.slot_free(st)
            && st.live < self.worker_limit(st)
            && st.run_state < RunState::Stop
        {
            let force = st.forced_blocks > 0;
            self.add_worker(st, force);
        }
    }

    /// A thread with a slot is about to block: it gives the slot back, which raises the pool's
    /// worker limit by one, and starts a worker for the queued tasks if one is needed. On a slot
    /// lent to its stack's task, the slot goes back to its taker instead, and the counts stay
    /// (the taker leaves `blocked` as the thread enters it). With a ticket (the continue flag),
    /// the stack's own deque is recorded as parked, and the deques its worker continues are
    /// passed to that park (on a lent slot nothing is recorded: the stack's pushes are on the
    /// taker's deque, which the taker continues as its own).
    ///
    /// A thread that cannot start leaves the counts as they were before the block began, and the
    /// failure goes on to the caller as the crash it is (restart plan r9 N-33, erratum 10 E4:
    /// the crash path of the engine's `compute_on_fresh_thread`, a failed `Thread.start` being an
    /// `OutOfMemoryError` in Java).
    fn begin_block(
        self: &Arc<Inner>,
        force: bool,
        stack: Option<&StackState>,
        ticket: Option<&Arc<TicketInner>>,
    ) {
        let mut st = self.state.lock();
        // A ticket of `managed_block_parked_with`: its park begins now.
        let mut made_before = false;
        if let Some(ticket) = ticket {
            let mut state = ticket.state.lock();
            match *state {
                TicketState::BeforePark => {
                    *state = TicketState::Waiting;
                    made_before = true;
                }
                TicketState::PushedBeforePark => {
                    *state = TicketState::ResumePushed;
                    made_before = true;
                    ticket.changed.notify_all();
                }
                _ => {}
            }
        }
        let lending = stack.and_then(|stack| stack.lent.lock().take());
        let gave_back = match &lending {
            Some(lending) => {
                // PORT: no Java counterpart (erratum 10 E2): a park of the task's stack gives the
                // lent slot back to its taker, once.
                st.lent_slots -= 1;
                *lending.ticket.state.lock() = TicketState::Returned;
                lending.ticket.changed.notify_all();
                true
            }
            None => {
                st.running -= 1;
                st.blocked += 1;
                self.peak_blocked.fetch_max(st.blocked, Ordering::SeqCst);
                false
            }
        };
        if force {
            st.forced_blocks += 1;
        }
        let mut recorded = false;
        if let (Some(stack), Some(ticket), false) = (stack, ticket, gave_back) {
            let deque = Arc::clone(&stack.own.lock());
            for record in st.parked.iter_mut() {
                if record.continuer == Some(stack.worker) {
                    record.continuer = None;
                    record.passed_to = Some(ticket.id);
                }
            }
            st.parked.push(ParkedDeque {
                ticket: ticket.id,
                deque,
                owner: stack.worker,
                orphaned: false,
                continuer: None,
                passed_to: None,
                block_active: true,
            });
            recorded = true;
        }
        if st.returning > 0 {
            self.wake(&st);
        }
        if self.queued.load(Ordering::SeqCst) > 0 {
            let started = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.signal_work_locked(&mut st)
            }));
            if let Err(payload) = started {
                // The counts as before the block began.
                if recorded {
                    let ticket_id = ticket.expect("recorded with a ticket").id;
                    st.parked.pop();
                    let worker = stack.expect("recorded with a stack").worker;
                    for record in st.parked.iter_mut() {
                        if record.passed_to == Some(ticket_id) {
                            record.passed_to = None;
                            record.continuer = Some(worker);
                        }
                    }
                }
                if force {
                    st.forced_blocks -= 1;
                }
                // No park began: a resume pushed before it does nothing.
                if made_before {
                    let ticket = ticket.expect("made before with a ticket");
                    *ticket.state.lock() = TicketState::Ended;
                    ticket.changed.notify_all();
                }
                match lending {
                    Some(lending) => {
                        // Lent again: nobody saw the give-back, which needs the state's lock.
                        st.lent_slots += 1;
                        *lending.ticket.state.lock() =
                            TicketState::Lent(Arc::clone(&lending.taker_deque));
                        *stack.expect("a lending has a stack").lent.lock() = Some(lending);
                    }
                    None => {
                        st.running += 1;
                        st.blocked -= 1;
                    }
                }
                drop(st);
                std::panic::resume_unwind(payload);
            }
        }
    }

    /// A blocked thread returns: it waits for a slot (before any worker starts a new task) and
    /// takes it. A worker beyond the lowered limit ends when it next looks for a task. With a
    /// ticket (the continue flag): a resume that is queued is waited for, and a slot lent by its
    /// taker is taken without a wait for a free one; else (no resume pushed, or the resume was
    /// dropped) the park ends here, a resume pushed later does nothing, and the thread waits for a
    /// slot as above. After a return by the wait for a slot, the park's record is removed, and so
    /// is a record of the stack's own deque (the thread goes on with its own deque, which no
    /// continuer may take from).
    fn end_block(
        self: &Arc<Inner>,
        force: bool,
        stack: Option<&StackState>,
        ticket: Option<&Arc<TicketInner>>,
    ) {
        let mut st = self.state.lock();
        if let (Some(stack), Some(ticket)) = (stack, ticket) {
            loop {
                let next = {
                    let mut state = ticket.state.lock();
                    let next = match &*state {
                        TicketState::ResumePushed => Some(None),
                        TicketState::Lent(deque) => Some(Some(Arc::clone(deque))),
                        TicketState::Waiting | TicketState::Dropped => None,
                        TicketState::Returned | TicketState::Ended => {
                            unreachable!("a park's ticket ended twice")
                        }
                        TicketState::BeforePark | TicketState::PushedBeforePark => {
                            unreachable!("a park's ticket ends before its park began")
                        }
                    };
                    if next.is_none() {
                        *state = TicketState::Ended;
                    }
                    next
                };
                let Some(taker_deque) = next else {
                    break;
                };
                let Some(taker_deque) = taker_deque else {
                    ticket.changed.wait(&mut st);
                    continue;
                };
                #[cfg(test)]
                if let Some(hook) = self.test_hooks.before_take_lent.lock().take() {
                    MutexGuard::unlocked(&mut st, hook);
                }
                // The lent slot: the frame runs on it, counted as the taker was (`running`),
                // and the taker is counted in `blocked` as the frame was.
                if force {
                    st.forced_blocks -= 1;
                }
                if let Some(record) = st.parked.iter_mut().find(|r| r.ticket == ticket.id) {
                    record.block_active = false;
                }
                self.prune_parked(&mut st);
                *stack.lent.lock() = Some(Lending {
                    ticket: Arc::clone(ticket),
                    taker_deque,
                });
                return;
            }
        }
        self.end_block_wait_for_slot(&mut st, force);
        if let Some(stack) = stack {
            let own = Arc::clone(&stack.own.lock());
            let ended: Vec<u64> = st
                .parked
                .iter()
                .filter(|r| ticket.is_some_and(|t| r.ticket == t.id) || Arc::ptr_eq(&r.deque, &own))
                .map(|r| r.ticket)
                .collect();
            for id in ended {
                self.remove_parked(&mut st, id, true);
            }
        }
    }

    /// The wait for a slot of a returning blocked thread, with the state's lock held.
    fn end_block_wait_for_slot(self: &Arc<Inner>, st: &mut MutexGuard<'_, State>, force: bool) {
        st.returning += 1;
        // An idle worker now beyond the lowered limit ends.
        self.wake(st);
        // A slot, and no more live workers than the limit once this thread is no longer
        // blocked: the worker started in its place ends first.
        while st.running >= self.parallelism || st.live > self.parallelism + st.blocked - 1 {
            self.slot.wait(st);
        }
        st.returning -= 1;
        st.running += 1;
        st.blocked -= 1;
        if force {
            st.forced_blocks -= 1;
        }
        // Wakes the next returning thread, a worker for queued tasks, or an idle worker that is
        // now beyond the limit (it ends).
        self.wake(st);
    }

    /// Removes a park's record. The deques passed to it go back to the worker whose park it was
    /// (which continued them before it parked) when `give_back`, else lose their continuer. An
    /// orphaned deque leaves the pool's deques.
    fn remove_parked(&self, st: &mut State, ticket: u64, give_back: bool) {
        let Some(index) = st.parked.iter().position(|r| r.ticket == ticket) else {
            return;
        };
        let record = st.parked.remove(index);
        let back_to = give_back.then_some(record.owner);
        for other in st.parked.iter_mut() {
            if other.passed_to == Some(ticket) {
                other.passed_to = None;
                other.continuer = back_to;
            }
        }
        if record.orphaned {
            self.workers
                .write()
                .retain(|q| !Arc::ptr_eq(q, &record.deque));
        }
    }

    /// Removes the records whose park is over and whose deque is empty.
    fn prune_parked(&self, st: &mut State) {
        let done: Vec<u64> = st
            .parked
            .iter()
            .filter(|r| !r.block_active && r.deque.tasks.lock().is_empty())
            .map(|r| r.ticket)
            .collect();
        for ticket in done {
            self.remove_parked(st, ticket, false);
        }
    }

    /// The taker of a resume task lends its slot to the parked frame, wakes it, and waits for the
    /// slot to come back. A resume whose park already ended does nothing. The wait ignores the
    /// interrupt flag, as `end_block`'s does: an interrupt is the frame's to see.
    fn run_resume(self: &Arc<Inner>, ticket: &Arc<TicketInner>, taker_deque: Arc<WorkQueue>) {
        let mut st = self.state.lock();
        // A resume pushed before its park began: the parking thread is between its pushes and
        // `begin_block`, which it reaches without waiting for anything.
        while matches!(*ticket.state.lock(), TicketState::PushedBeforePark) {
            #[cfg(test)]
            if let Some(hook) = self.test_hooks.resume_before_park.lock().take() {
                MutexGuard::unlocked(&mut st, hook);
                continue;
            }
            ticket.changed.wait(&mut st);
        }
        {
            let mut state = ticket.state.lock();
            if !matches!(*state, TicketState::ResumePushed) {
                return;
            }
            *state = TicketState::Lent(taker_deque);
        }
        st.lent_slots += 1;
        ticket.changed.notify_all();
        while matches!(*ticket.state.lock(), TicketState::Lent(_)) {
            ticket.changed.wait(&mut st);
        }
    }

    /// The end of a task on a stack: a slot lent to the task goes back to its taker (unless a
    /// park gave it back already), else the thread gives back its own slot. Returns whether a
    /// lent slot went back.
    fn end_task_slot(&self, st: &mut State, stack: &StackState) -> bool {
        match stack.lent.lock().take() {
            Some(lending) => {
                // PORT: no Java counterpart (erratum 10 E2): the slot stays counted in
                // `running`, now the taker's, and the taker leaves `blocked`.
                st.lent_slots -= 1;
                st.blocked -= 1;
                *lending.ticket.state.lock() = TicketState::Returned;
                lending.ticket.changed.notify_all();
                true
            }
            None => {
                st.running -= 1;
                false
            }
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
        let queue = WorkQueue::new();
        self.workers.write().push(Arc::clone(&queue));
        st.live += 1;
        self.peak_live.fetch_max(st.live, Ordering::SeqCst);
        #[cfg(any(test, feature = "testing"))]
        let refused = self.fail_next_spawn.swap(false, Ordering::SeqCst);
        #[cfg(not(any(test, feature = "testing")))]
        let refused = false;
        if st.dormant > 0 && !refused {
            st.dormant -= 1;
            st.starts.push((queue, budget));
            self.start.notify_one();
            return;
        }
        let name = self.factory.new_thread_name();
        let pool = Arc::clone(self);
        let worker_queue = Arc::clone(&queue);
        let mut builder = std::thread::Builder::new().name(name);
        if let Some(stack_size) = self.factory.stack_size() {
            builder = builder.stack_size(stack_size);
        }
        let worker_budget = budget.clone();
        let spawned = if refused {
            Err(std::io::Error::other(
                "the thread factory refused the thread",
            ))
        } else {
            builder.spawn(move || pool.run_workers((worker_queue, worker_budget)))
        };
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

    /// A thread's body: the worker it was started for, then the workers it is given while it is
    /// dormant ([`Inner::next_start`]).
    fn run_workers(self: Arc<Inner>, first: WorkerStart) {
        let mut next = Some(first);
        while let Some((queue, budget)) = next {
            if !Arc::clone(&self).run_worker(queue, budget) {
                return;
            }
            next = self.next_start();
        }
    }

    /// Waits, dormant, for a worker to run; none when none comes for a while, when enough threads
    /// are dormant, or when the pool shuts down.
    ///
    /// PORT: no Java counterpart (performance; blocking engine, deleted in stage 7). A worker that
    /// was started in place of a blocked thread ends when that thread returns, and an evaluation
    /// blocks thousands of times a second: its thread is kept for the next one. Its worker has
    /// ended for the pool: it is not counted as live and has given its reservation back.
    fn next_start(&self) -> Option<WorkerStart> {
        let mut st = self.state.lock();
        if st.run_state != RunState::Running || st.dormant >= MAX_DORMANT {
            return None;
        }
        thread_interrupt::interrupted();
        st.dormant += 1;
        let deadline = Instant::now() + DORMANT_KEEP_ALIVE;
        loop {
            if let Some(start) = st.starts.pop() {
                return Some(start);
            }
            if st.run_state != RunState::Running
                || self.start.wait_until(&mut st, deadline).timed_out() && st.starts.is_empty()
            {
                st.dormant -= 1;
                return None;
            }
        }
    }

    /// A worker's body: its loop, then its exit. Returns whether its thread may run another.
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
    ) -> bool {
        let mut reserved = Reserved(budget);
        CURRENT_WORKER.with(|c| *c.borrow_mut() = Some((Arc::clone(&self), Arc::clone(&queue))));
        let stack = Arc::new(StackState {
            worker: NEXT_WORKER_ID.fetch_add(1, Ordering::SeqCst),
            pool: Arc::clone(&self),
            own: Mutex::new(queue),
            lent: Mutex::new(None),
        });
        STACK.with(|s| *s.borrow_mut() = Some(Arc::clone(&stack)));
        self.state.lock().worker_threads.push((
            stack.worker,
            std::thread::current().id(),
            ThreadInterrupt::current(),
        ));
        let mut slot_held = false;
        let mut counted_out = false;
        let uncaught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.work_loop(&stack, &mut slot_held, &mut reserved, &mut counted_out)
        }))
        .err();
        if slot_held {
            // The loop failed between taking a task and giving its slot back: the slot is given
            // back here (`deregisterWorker` lowers the pool's count of active workers too).
            let mut st = self.state.lock();
            self.end_task_slot(&mut st, &stack);
            self.wake(&st);
        }
        self.worker_exit(&stack, uncaught.is_some(), &mut reserved, counted_out);
        if let Some(payload) = uncaught {
            crate::uncaught_exception::handle_uncaught_exception(
                &*payload,
                crate::uncaught_exception::CrashContextKind::Halt,
            );
            return false;
        }
        true
    }

    /// The worker's loop: takes and runs tasks until the worker is to end. `slot_held` is true
    /// while the worker holds a slot for a task it took.
    fn work_loop(
        self: &Arc<Inner>,
        stack: &Arc<StackState>,
        slot_held: &mut bool,
        reserved: &mut Reserved,
        counted_out: &mut bool,
    ) {
        let mut steal_from = 0usize;
        loop {
            let task = {
                let mut st = self.state.lock();
                loop {
                    // A stopping pool: the worker ends before it takes another task (JDK 25.0.1
                    // src.zip, ForkJoinPool.java:1982 `runWorker`).
                    if st.run_state == RunState::Stop {
                        return;
                    }
                    // A spare beyond the limit (its block has ended) ends here.
                    if st.live > self.worker_limit(&st) {
                        return;
                    }
                    if self.slot_free(&st)
                        && let Some(task) = self.take(&mut st, stack, &mut steal_from)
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
                Task::Resume(mut resume) => {
                    resume.ran = true;
                    let ticket = Arc::clone(&resume.ticket);
                    let taker_deque = Arc::clone(&stack.own.lock());
                    let pool = Arc::clone(self);
                    let run: Runnable = Box::new(move || pool.run_resume(&ticket, taker_deque));
                    (false, run)
                }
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
                let gave_back = self.end_task_slot(&mut st, stack);
                *slot_held = false;
                self.wake(&st);
                self.try_terminate(&mut st);
                if gave_back && st.live > self.worker_limit(&st) {
                    // PORT: no Java counterpart (restart plan r9 N-32): after a return on a lent
                    // slot, a thread beyond the lowered limit ends, with no deque of its own to
                    // hand on. It stops counting as live under the lock of the give-back, so that
                    // the taker, which goes on with its own deque, is never the one that finds
                    // itself beyond the limit. Its reservation goes back first, as at every exit.
                    reserved.release_now();
                    st.live -= 1;
                    *counted_out = true;
                    return;
                }
                if gave_back {
                    // PORT: no Java counterpart (restart plan r9 N-32): within the limit, the
                    // thread goes on as a worker with a new, empty deque; its former deque stays
                    // on the stack of parked deques until it is empty.
                    let own = Arc::clone(&stack.own.lock());
                    if let Some(record) = st.parked.iter_mut().find(|r| Arc::ptr_eq(&r.deque, &own))
                    {
                        record.orphaned = true;
                        let queue = WorkQueue::new();
                        self.workers.write().push(Arc::clone(&queue));
                        *stack.own.lock() = Arc::clone(&queue);
                        CURRENT_WORKER.with(|c| {
                            *c.borrow_mut() = Some((Arc::clone(self), queue));
                        });
                    }
                }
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

    /// The worker's next task, with the state's lock held: its own newest, else the newest of the
    /// parked deques it continues (the latest park first; a worker whose own deque is empty
    /// becomes the continuer of the latest park that has none and has tasks), else the oldest
    /// submission, else the oldest task of another deque.
    fn take(&self, st: &mut State, stack: &StackState, steal_from: &mut usize) -> Option<Task> {
        let own = Arc::clone(&stack.own.lock());
        let task = pop_newest(&mut own.tasks.lock());
        let task = task
            .or_else(|| self.take_parked(st, stack.worker))
            .or_else(|| pop_oldest(&mut self.submissions.lock()))
            .or_else(|| {
                let workers = self.workers.read();
                let n = workers.len();
                (0..n).find_map(|i| {
                    let victim = &workers[(*steal_from + i) % n];
                    if Arc::ptr_eq(victim, &own) {
                        return None;
                    }
                    let stolen = pop_oldest(&mut victim.tasks.lock());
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

    /// The newest task of the parked deques `worker` continues, the latest park first; if none
    /// has a task, `worker` becomes the continuer of the latest park without one whose deques
    /// (its own and those passed to it) have a task, and takes from them.
    ///
    /// PORT: no Java counterpart (restart plan r9 section 6, state 1, step 3).
    fn take_parked(&self, st: &mut State, worker: u64) -> Option<Task> {
        if st.parked.is_empty() {
            return None;
        }
        self.prune_parked(st);
        let newest_continued = |st: &State| {
            st.parked
                .iter()
                .rev()
                .filter(|r| r.continuer == Some(worker))
                .find_map(|r| pop_newest(&mut r.deque.tasks.lock()))
        };
        if let Some(task) = newest_continued(&*st) {
            return Some(task);
        }
        let has_tasks = |st: &State, ticket: u64| {
            st.parked.iter().any(|r| {
                (r.ticket == ticket || r.passed_to == Some(ticket))
                    && !r.deque.tasks.lock().is_empty()
            })
        };
        let view: &State = &*st;
        let claimed = view
            .parked
            .iter()
            .rev()
            .filter(|r| r.continuer.is_none() && r.passed_to.is_none())
            .map(|r| r.ticket)
            .find(|&ticket| has_tasks(view, ticket))?;
        for record in st.parked.iter_mut() {
            if record.ticket == claimed || record.passed_to == Some(claimed) {
                record.continuer = Some(worker);
                record.passed_to = None;
            }
        }
        newest_continued(&*st)
    }

    /// Ends a worker: its reservation is given back before it stops counting as live, so that a
    /// pool seen terminated has given back every reservation of its workers.
    fn worker_exit(
        self: &Arc<Inner>,
        stack: &Arc<StackState>,
        abruptly: bool,
        reserved: &mut Reserved,
        counted_out: bool,
    ) {
        CURRENT_WORKER.with(|c| *c.borrow_mut() = None);
        STACK.with(|s| *s.borrow_mut() = None);
        reserved.release_now();
        let queue = Arc::clone(&stack.own.lock());
        let mut cancelled = VecDeque::new();
        {
            let mut st = self.state.lock();
            if let Some(record) = st.parked.iter_mut().find(|r| Arc::ptr_eq(&r.deque, &queue)) {
                // PORT: no Java counterpart (restart plan r9 N-32): a thread that ends after a
                // return on a lent slot has no deque of its own to hand on; its former deque
                // stays on the stack of parked deques with its tasks.
                record.orphaned = true;
            } else {
                self.workers.write().retain(|q| !Arc::ptr_eq(q, &queue));
                let left = std::mem::take(&mut *queue.tasks.lock());
                if abruptly || st.run_state == RunState::Stop {
                    // The tasks left on the deque of a worker that died are cancelled (only its
                    // own deque: the parked deques it continued keep theirs); so are they under a
                    // stop, with every other queue below.
                    if !left.is_empty() {
                        self.queued.fetch_sub(left.len(), Ordering::SeqCst);
                    }
                    cancelled = left;
                } else if !left.is_empty() {
                    // PORT: no Java counterpart (blocking engine, deleted in stage 7). A worker
                    // beyond the pool's limit (`run_worker`) may end with tasks on its deque; they
                    // stay queued for the other workers: on top of the latest parked deque it
                    // continues, oldest first, so that the newest stays newest (restart plan r9
                    // section 6, state 1, "Hand-on"), else as submissions. Invariant: every task
                    // the pool accepts is run, except when the thread that holds it dies or the
                    // pool stops ([`ForkJoinPool::shutdown_now`]).
                    let worker = stack.worker;
                    match st.parked.iter().rev().find(|r| r.continuer == Some(worker)) {
                        Some(record) => record.deque.tasks.lock().extend(left),
                        None => self.submissions.lock().extend(left),
                    }
                }
            }
            // The parked deques it continued keep their tasks and lose their continuer.
            for record in st.parked.iter_mut() {
                if record.continuer == Some(stack.worker) {
                    record.continuer = None;
                }
            }
            // Under a stop every queue is cleaned again as a worker leaves (JDK 25.0.1 src.zip,
            // ForkJoinPool.java:1859 `deregisterWorker` calls `tryTerminate`, :2776-2780 cleans).
            // Invariant: a task pushed after the stop is pushed by a thread on the stack of a live
            // worker (submissions are rejected), so the cleaning at that worker's exit takes it.
            if st.run_state == RunState::Stop {
                self.take_all_queued(&mut cancelled);
            }
        }
        // Dropped without the state's lock: a resume task's drop takes it.
        drop(cancelled);
        #[cfg(test)]
        if let Some(hook) = self.test_hooks.before_deregister.lock().take() {
            hook();
        }
        let mut st = self.state.lock();
        st.worker_threads
            .retain(|(worker, _, _)| *worker != stack.worker);
        if !counted_out {
            st.live -= 1;
        }
        // A returning thread may wait for this worker to end.
        self.wake(&st);
        // PORT: JDK class ForkJoinPool, `deregisterWorker`, which ends with `signalWork` (a worker
        // woken, or started in place of the one that left) unless the pool terminates; behaviour
        // from its documented contract, not a port of its source (JDK 25.0.1 src.zip:
        // ForkJoinPool.java:1859-1863; the oracle's JDK is 25.0.2, which ships no source), and
        // gives no signal under a stop (:1859). Every exit, abrupt or not: a task queued while
        // this worker was leaving (it had found nothing queued, and the signal of that task saw
        // it still live and started no worker) is not left without a worker.
        if self.queued.load(Ordering::SeqCst) > 0 && st.run_state < RunState::Stop {
            // A thread that cannot start here is outside `run_worker`'s catch: the failure goes
            // to the same handler (restart plan r9 N-33, erratum 10 E4).
            let started = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.signal_work_locked(&mut st)
            }));
            if let Err(payload) = started {
                self.try_terminate(&mut st);
                drop(st);
                crate::uncaught_exception::handle_uncaught_exception(
                    &*payload,
                    crate::uncaught_exception::CrashContextKind::Halt,
                );
                return;
            }
        }
        self.try_terminate(&mut st);
    }

    /// Takes every task out of the submission queue and the deques (parked deques included),
    /// with the state's lock held, into `out`. The caller drops them after it releases the lock
    /// (a resume task's drop takes it); a dropped task is cancelled.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ForkJoinPool.java:2812 ForkJoinPool.cleanQueues
    fn take_all_queued(&self, out: &mut VecDeque<Task>) {
        let before = out.len();
        out.extend(self.submissions.lock().drain(..));
        for queue in self.workers.read().iter() {
            out.extend(queue.tasks.lock().drain(..));
        }
        let taken = out.len() - before;
        if taken > 0 {
            self.queued.fetch_sub(taken, Ordering::SeqCst);
        }
    }

    /// Terminates a shut-down or stopped pool with no task queued or running and no worker left,
    /// with the state's lock held (the JDK's pool terminates once its worker count is zero).
    fn try_terminate(&self, st: &mut State) {
        if matches!(st.run_state, RunState::Shutdown | RunState::Stop)
            && self.queued.load(Ordering::SeqCst) == 0
            && st.running == 0
            && st.blocked == 0
            && st.live == 0
        {
            st.run_state = RunState::Terminated;
            self.wake_all();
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
        // A worker of this pool pushes onto its own deque (the taker's while its stack runs on a
        // lent slot); so does a thread that holds a worker's slot as that worker.
        let own = current_push_target(inner.id);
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
        self.inner.wake_all();
        self.inner.try_terminate(&mut st);
    }

    /// `shutdownNow()`: stops the pool (see the module note) and returns an empty list. The
    /// first call on a pool that is not terminated interrupts its workers but the calling
    /// thread; every call before termination takes out and cancels the queued tasks.
    ///
    /// PORT: a thread that holds a worker's slot in its place ([`WorkerSlot::hold`]) is not a
    /// worker and is not interrupted, and a thread blocked in [`managed_block`] returns when its
    /// wait ends, where the JDK's `managedBlock` throws `InterruptedException` under a stop
    /// (ForkJoinPool.java:4322-4323); both belong to the blocking engine (no Java counterpart),
    /// which never stops a pool.
    // Java (JDK 25.0.1): java.base java/util/concurrent/ForkJoinPool.java:4075 ForkJoinPool.shutdownNow
    // Java (JDK 25.0.1): java.base java/util/concurrent/ForkJoinPool.java:2746 ForkJoinPool.tryTerminate
    // Java (JDK 25.0.1): java.base java/util/concurrent/ForkJoinPool.java:2848 ForkJoinPool.interruptAll
    fn shutdown_now(&self) -> Vec<Runnable> {
        let inner = &self.inner;
        let mut cancelled = VecDeque::new();
        let mut to_interrupt = Vec::new();
        {
            let mut st = inner.state.lock();
            // A terminated pool: no effect (:2748-2749).
            if st.run_state == RunState::Terminated {
                return Vec::new();
            }
            // The first stop interrupts every worker but the calling thread (:2752-2758).
            if st.run_state != RunState::Stop {
                st.run_state = RunState::Stop;
                let current = std::thread::current().id();
                to_interrupt = st
                    .worker_threads
                    .iter()
                    .filter(|(_, thread, _)| *thread != current)
                    .map(|(_, _, interrupt)| interrupt.clone())
                    .collect();
            }
            // Idle workers and threads waiting for a slot look again (`releaseWaiters`, :2773),
            // and the queued tasks are taken out (`cleanQueues`, :2778).
            inner.wake_all();
            inner.take_all_queued(&mut cancelled);
        }
        for interrupt in to_interrupt {
            interrupt.interrupt();
        }
        // Dropped without the state's lock (a resume task's drop takes it).
        drop(cancelled);
        let mut st = inner.state.lock();
        inner.try_terminate(&mut st);
        Vec::new()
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
