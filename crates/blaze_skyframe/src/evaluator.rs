//! The evaluator: ports of `MemoizingEvaluator` / `AbstractInMemoryMemoizingEvaluator`,
//! `ParallelEvaluator` and `AbstractParallelEvaluator`, reshaped for blocking evaluation (see the
//! crate docs).

use crate::differencer::{
    Delta, Diff, Differencer, Injectable, RecordingDifferencer, SequencedRecordingDifferencer,
};
use crate::environment::{
    BubbleErrorInfo, DeferredDep, EnvState, Environment, PendingDep, StateCache,
};
use crate::evaluation_result::EvaluationResult;
use crate::event_filter::EventFilter;
use crate::graph_inconsistency_receiver::{GraphInconsistencyReceiver, Inconsistency};
use crate::graph_listener::Context;
use crate::in_memory_graph::InMemoryGraphImpl;
use crate::in_memory_graph::OutcomeWait;
pub(crate) use crate::in_memory_graph::{DoneEntry, DoneKind, Node, NodeRef};
use crate::invalidation::{DeletingInvalidationState, EagerInvalidator, InvalidationState};
use crate::node_entry::{DependencyState, DirtyType, LifecycleState, NodeEntry};
use crate::node_entry_visitor::{NodeEntryVisitor, Route};
use crate::parallel_evaluator_error_classifier::ParallelEvaluatorErrorClassifier;
use crate::progress::{
    DirtyAndInflightTrackingProgressReceiver, EvaluationProgressReceiver, EvaluationState,
    InflightTrackingProgressReceiver, NodeState,
};
use crate::reset::Reset;
use crate::reverse_deps_utility::java_list;
use crate::simple_cycle_detector::SimpleCycleDetector;
use crate::value_with_metadata::{MetadataView, StoredReportable, ValueWithMetadata};
use crate::version::{IntVersion, Version};
use crate::{
    ComputeError, ComputeResult, ErrorInfo, GroupedDeps, Interrupted, Key, SkyFunction,
    SkyFunctionException, SkyFunctionName, SkyKey, SkyValue, typed,
};
use blaze_collect::{NestedSet, NestedSetNode, NestedSetVisitor, NestedSetVisitorVisitedState};
use blaze_events::{Event, EventHandler, EventKind, ExtendedEventHandler, Postable, Reportable};
use blaze_shell::ThreadInterrupt;
use blaze_util::concurrent::abstract_queue_visitor::{
    AbstractQueueVisitor, ExceptionHandlingMode, RefusalHook, with_refusal_hook,
};
use blaze_util::concurrent::executor::Runnable;
use blaze_util::concurrent::fork_join_pool::{
    ForkJoinPool, ResumeTicket, SpareThreadBudget, WorkerSlot, managed_block, managed_block_parked,
    managed_block_parked_with,
};
use blaze_util::concurrent::multi_thread_pools_quiescing_executor::ThreadPoolType;
use blaze_util::concurrent::named_fork_join_pool::new_named_pool_with_stack_size;
use blaze_util::concurrent::quiescing_executor::QuiescingExecutor;
use blaze_util::profiler::{Profiler, ProfilerTask};
use blaze_util::{FastHashMap, FastHashSet, check_argument, check_state};
use indexmap::{IndexMap, IndexSet};
use parking_lot::{Condvar, Mutex};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::thread::{Scope, ScopedJoinHandle, ThreadId};
use std::time::Duration;

thread_local! {
    /// Number of keys this thread is computing inline (its compute stack depth).
    static DEPTH: Cell<usize> = const { Cell::new(0) };
    /// The inline depth of the stack this thread continues (the threads below it, joined, of a
    /// fresh thread past the inline depth): with `DEPTH`, the depth of the task's whole stack.
    ///
    /// PORT: no Java counterpart (measurement; restart plan erratum 10, E1).
    static DEPTH_BELOW: Cell<usize> = const { Cell::new(0) };
    /// The pool of a multi-pool executor whose worker runs this thread's task, with the address
    /// of the task's run ([`PoolScope`]); `None` on any other thread.
    static POOL: Cell<Option<(usize, ThreadPoolType)>> = const { Cell::new(None) };
    /// The keys this thread computes, outermost first: its stack in the wait graph
    /// ([`WaitGraph::stacks`]), read without the graph's lock.
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7; restart plan r9 :949-962,
    /// N-29).
    static FRAMES: RefCell<Vec<SkyKey>> = const { RefCell::new(Vec::new()) };
    /// On a fresh thread past the inline depth ([`Run::compute_on_fresh_thread`]): the key of
    /// the frame, on the thread below, that requested this thread's bottom frame.
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7; N-29).
    static INLINE_PARENT_BELOW: RefCell<Option<SkyKey>> = const { RefCell::new(None) };
    /// The commit of a key this thread computes inline pushed something after its inline
    /// parent's place: the key, and the pushes that go after the parent's resume
    /// ([`Run::return_to_inline_parent_by_resume`]).
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7; N-29).
    static INLINE_RETURN_BY_RESUME: RefCell<Option<(SkyKey, Vec<SignalPush>)>> =
        const { RefCell::new(None) };
}

/// What a commit's signal loop pushes for a parent it made ready, in the loop's order: the
/// node task of a restartable parent, the resume of a parked blocking frame, or the place of
/// the inline parent that the committing stack returns into.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7; restart plan r9 :949-962,
/// N-29, and erratum 10 E3). Java enqueues each ready parent in that order
/// (ParallelEvaluatorContext.java:120-127).
enum SignalPush {
    Enqueue(SkyKey),
    Resume(ResumeTicket),
    InlineParent,
}

/// The calling thread's stack is parked as a frame while this lives (`Run::parked_frames`).
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7; N-31).
struct ParkedFrame<'r, 'a> {
    run: &'r Run<'a>,
    entered: bool,
}

impl<'r, 'a> ParkedFrame<'r, 'a> {
    fn enter(run: &'r Run<'a>) -> Self {
        let entered = run.parked_frames.lock().insert(std::thread::current().id());
        ParkedFrame { run, entered }
    }
}

impl Drop for ParkedFrame<'_, '_> {
    fn drop(&mut self) {
        if self.entered {
            self.run
                .parked_frames
                .lock()
                .remove(&std::thread::current().id());
        }
    }
}

/// The frame that requested `key` when the calling thread computes `key` inline, `key` being
/// its newest frame: the frame below it, or, for the bottom frame of a fresh thread, the
/// requesting frame on the thread below. `None` when `key` is not the thread's newest frame or
/// is the bottom frame of a task.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7; N-29).
fn inline_parent_of(key: &SkyKey) -> Option<SkyKey> {
    FRAMES.with(|f| {
        let f = f.borrow();
        let (newest, below) = f.split_last()?;
        if newest != key {
            return None;
        }
        match below.last() {
            Some(parent) => Some(parent.clone()),
            None => INLINE_PARENT_BELOW.with(|p| p.borrow().clone()),
        }
    })
}

/// The pool a task of a run runs in, set on its thread for the task's duration
/// ([`Run::compute_claimed_dep`] reads it).
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7). Java runs every key on a
/// thread of the pool `NodeEntryVisitor.innerEnqueueEvaluation` chose for it; the blocking engine
/// computes a claimed dep on the thread that asks for it, which is that pool's thread only when
/// the requester's pool is the dep's.
struct PoolScope(Option<(usize, ThreadPoolType)>);

impl PoolScope {
    fn enter(run: &Run<'_>, route: Route) -> PoolScope {
        let here = match route {
            Route::Pool {
                thread_pool_type, ..
            } => Some((run as *const Run<'_> as usize, thread_pool_type)),
            Route::Executor => None,
        };
        PoolScope(POOL.with(|p| p.replace(here)))
    }
}

impl Drop for PoolScope {
    fn drop(&mut self) {
        POOL.with(|p| p.set(self.0));
    }
}

/// The key of the [`ErrorTransienceValue`] node: every node with a directly transient error
/// depends on it, and [`Evaluator::invalidate_transient_errors`] re-evaluates its dependents.
// Java: com/google/devtools/build/skyframe/ErrorTransienceValue.java:27 ErrorTransienceValue.KEY
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ErrorTransienceKey;

impl fmt::Debug for ErrorTransienceKey {
    // Java: com/google/devtools/build/skyframe/ErrorTransienceValue.java:40 KEY.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ErrorTransienceValue.KEY")
    }
}

impl Key for ErrorTransienceKey {
    type Value = ErrorTransienceValue;
    // Java: com/google/devtools/build/skyframe/ErrorTransienceValue.java:24 FUNCTION_NAME
    const FUNCTION: SkyFunctionName = SkyFunctionName("ERROR_TRANSIENCE");
    // Java: com/google/devtools/build/skyframe/ErrorTransienceValue.java:25 SkyFunctionName.createNonHermetic("ERROR_TRANSIENCE")
    const HERMETICITY: crate::FunctionHermeticity = crate::FunctionHermeticity::Nonhermetic;
}

/// A value that represents "error transience", i.e. anything which may have caused an unexpected
/// failure.
// Java: com/google/devtools/build/skyframe/ErrorTransienceValue.java:22 ErrorTransienceValue
// PORT: skipped, a value is compared only through its key's `Key::values_equal`, which is false for ErrorTransienceKey (the trait's default): the value is never equal to anything, itself included, as Java's equals says; no code hashes values (Java's hashCode throws): ErrorTransienceValue.hashCode, ErrorTransienceValue.equals
#[derive(Debug)]
pub struct ErrorTransienceValue;

/// `ErrorTransienceValue.KEY` as a [`SkyKey`].
pub static ERROR_TRANSIENCE_KEY: LazyLock<SkyKey> =
    LazyLock::new(|| SkyKey::new(ErrorTransienceKey));

/// The more severe of two ways undone deps ended (interrupted, then aborted, then in a cycle), as
/// a node whose deps ended in several ways ends.
fn worse_undone_kind(a: Option<DoneKind>, b: DoneKind) -> DoneKind {
    match (a, b) {
        (Some(DoneKind::Interrupted), _) | (_, DoneKind::Interrupted) => DoneKind::Interrupted,
        (Some(DoneKind::Aborted), _) | (_, DoneKind::Aborted) => DoneKind::Aborted,
        _ => b,
    }
}

/// The live evaluator threads of an [`Evaluator`] and their peak: the count the thread cap
/// (`EvaluationContext::max_threads`) bounds. Pool workers are counted while they live (see
/// [`RunBudget`]), the fresh threads of deep keys and of error bubbling while they run.
#[derive(Default)]
struct EvaluatorThreads {
    live: AtomicUsize,
    peak: AtomicUsize,
    /// The deepest inline computation seen so far, across fresh threads (`DEPTH_BELOW`).
    ///
    /// PORT: no Java counterpart (measurement; restart plan erratum 10, E1).
    inline_depth_peak: AtomicUsize,
    /// The fresh threads started so far past the inline depth (`Run::compute_on_fresh_thread`).
    ///
    /// PORT: no Java counterpart (measurement; restart plan erratum 10, E1).
    fresh_threads_started: AtomicUsize,
}

impl EvaluatorThreads {
    /// Reserves up to `wanted` threads under `cap`; returns how many were reserved.
    fn reserve(&self, wanted: usize, cap: usize) -> usize {
        let mut cur = self.live.load(Ordering::SeqCst);
        loop {
            let take = wanted.min(cap.saturating_sub(cur));
            if take == 0 {
                return 0;
            }
            match self
                .live
                .compare_exchange(cur, cur + take, Ordering::SeqCst, Ordering::SeqCst)
            {
                Ok(_) => {
                    self.peak.fetch_max(cur + take, Ordering::SeqCst);
                    return take;
                }
                Err(actual) => cur = actual,
            }
        }
    }

    /// Reserves `n` threads regardless of the cap (threads the engine cannot do without).
    fn force_reserve(&self, n: usize) {
        let now = self.live.fetch_add(n, Ordering::SeqCst) + n;
        self.peak.fetch_max(now, Ordering::SeqCst);
    }

    fn release(&self, n: usize) {
        self.live.fetch_sub(n, Ordering::SeqCst);
    }
}

/// An evaluation's thread budget for the workers of its executor's fork-join pools: the
/// evaluator's live threads, under the evaluation's `max_threads`.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7). Invariant it keeps (with
/// `fork_join_pool`'s): the evaluator's live threads stay at most `max_threads`, except each
/// pool's first worker, the workers started for a forced block (a stalled key's wait) or a
/// forced request (`Run::act`, when every thread of the evaluation waits and work is queued),
/// and the fresh threads of deep keys, which are reserved regardless of the cap.
struct RunBudget {
    threads: Arc<EvaluatorThreads>,
    cap: usize,
}

impl SpareThreadBudget for RunBudget {
    fn try_reserve(&self) -> bool {
        self.threads.reserve(1, self.cap) == 1
    }
    fn force_reserve(&self) {
        self.threads.force_reserve(1);
    }
    fn release(&self) {
        self.threads.release(1);
    }
}

/// In this crate's test binary, a panic that escapes a pool worker's task aborts the binary with
/// the panic's message instead of leaving the worker dead and its evaluation waiting for ever
/// (the server's handler halts the server). Installed once, and only if no handler is set: a
/// test that installs its own keeps it. The message is written to the process's stderr
/// directly, past the test harness's output capture.
// PORT: test stand-in for the server's uncaught-exception handler (blaze_server uncaught_exception.rs); no Java counterpart in the evaluator
#[cfg(test)]
fn install_test_crash_handler() {
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| {
        if blaze_util::uncaught_exception::get_default_uncaught_exception_handler().is_some() {
            return;
        }
        blaze_util::uncaught_exception::set_default_uncaught_exception_handler(Arc::new(
            |message, kind| {
                use std::io::Write as _;
                let thread = std::thread::current();
                let _ = writeln!(
                    std::io::stderr().lock(),
                    "uncaught exception ({kind:?}) in thread \"{}\": {message}",
                    thread.name().unwrap_or("<unnamed>")
                );
                std::process::abort();
            },
        ));
    });
}

/// A run's address for its tasks, which its executor takes as `'static` closures.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7). SAFETY of its uses: a
/// counted task ends, or is dropped unrun, before `Run::evaluate_roots` returns (it waits for
/// `outstanding` to be 0), and the run outlives `evaluate_roots`. A stalled task (one handed
/// on with the stall flag, held in the executor's stall queue until the go-ahead) is counted
/// too (restart plan erratum 14): it is launched by the go-ahead and runs, or it is dropped
/// unrun at the evaluation's quiescence ([`Run::release_if_quiescent`]), so it ends before
/// `evaluate_roots` returns either way.
#[derive(Clone, Copy)]
struct RunPtr(*const Run<'static>);

// SAFETY: see the type; `Run` is shared by every thread of the evaluation.
unsafe impl Send for RunPtr {}

impl RunPtr {
    fn new(run: &Run<'_>) -> RunPtr {
        RunPtr(run as *const Run<'_> as *const Run<'static>)
    }

    /// SAFETY: only within the bounds of the type's note.
    unsafe fn get<'a>(self) -> &'a Run<'a> {
        unsafe { &*(self.0 as *const Run<'a>) }
    }
}

/// The flags of a thread's wait for a node ([`Parked::Node`]).
#[derive(Default)]
struct NodeWait {
    /// Set (under the node's lock, or once the wait closed a cycle) when the waiter has its
    /// answer: its condition stays met whatever happens to the node before the waiter unparks.
    seen: AtomicBool,
    /// Another thread asks the waiter to look for a cycle now ([`Run::nudge_cycle_waiter`]).
    check_cycle: AtomicBool,
}

/// How many keys of the wait graph a thread looks at for a cycle before it waits for a node. A
/// graph larger than that is searched only once the wait has lasted [`CYCLE_CHECK_AFTER`].
///
/// PORT: no Java counterpart (performance; blocking engine, deleted in stage 7). The search runs
/// under the wait graph's one lock, and with hundreds of threads waiting it reaches most of the
/// graph. A wait that closes a cycle never ends by itself, so a later search finds it as well.
pub(crate) const EAGER_CYCLE_CHECK_KEYS: usize = 32;

/// How long a wait for a node lasts before its thread searches the whole wait graph for a cycle;
/// each later search waits twice as long, up to [`CYCLE_CHECK_AT_MOST_AFTER`].
const CYCLE_CHECK_AFTER: Duration = Duration::from_secs(1);
const CYCLE_CHECK_AT_MOST_AFTER: Duration = Duration::from_secs(16);

/// What a search of the wait graph found ([`Run::find_cycle`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CycleSearch {
    Cycle,
    NoCycle,
    /// The search looked at as many keys as it may and found no cycle among them.
    GaveUp,
}

/// What a parked thread of an evaluation with a stall gate waits for (see [`Activity`]).
enum Parked {
    /// A stallable computation waiting for the gate's go-ahead.
    Gate,
    /// A thread waiting for the outcome of a node another thread of the evaluation computes;
    /// its `seen` flag is set (under the node's lock) once the waiter has the outcome, so that its
    /// condition stays met although a new claim or a dirtying resets the node's outcome before
    /// the waiter unparks.
    Node(NodeRef, SkyKey, Arc<NodeWait>),
    /// A thread joining work it handed on: the count of what is not finished (the fresh thread
    /// of a deep key; the keys of a batch that a task of the batch took).
    Join(Arc<std::sync::atomic::AtomicUsize>),
    /// A batch's requester joining the slots it handed to tasks: met once every slot is
    /// finished, or once a slot's task was dropped and the requester takes the slot over
    /// ([`BatchGuard::join`]).
    Batch(Arc<Batch>),
    /// A blocking frame parked on deps of which one at least is restartable (restart plan r9
    /// section 6, state 1; [`Run::park_for_outcomes`]): met once every one has an outcome or
    /// is released ([`Run::released`]).
    Outcomes(Vec<(SkyKey, NodeRef)>),
}

/// The exact quiescence of an evaluation (Java: the evaluation's `AbstractQueueVisitor` has no
/// task left, or none but the stalled ones in `queuedPendingGoAhead`): the activity account of
/// restart plan r9 section 6, state 4, kept in every evaluation, for the stall gate's release and
/// the cycle release ([`Run::release_if_quiescent`]; erratum 13, docs/skyframe-restart-r13.md,
/// maps r9's five inputs and r10's four lines to these data).
///
/// `running` counts the threads of this evaluation that are not parked: a pool thread running
/// one of the evaluation's tasks (a root task, a batch key's task), or a fresh thread for a deep
/// key, from its start to its end, outside the three waits of [`Parked`]. `queued` counts the
/// evaluation's tasks handed to its executor and not started (a stalled task is counted under
/// `stalled` instead, see below); it is counted before the task is handed on, so before
/// the task that hands it on can end (P3-3 of docs/skyframe-restart.md, section 6, state 4). A
/// thread that waits for a pool slot after a wait counts as running. Every transition (hand-on,
/// start, end, park, unpark) is made under this one lock. The evaluation is quiescent when
/// `running` and `queued` are 0, no root is left in a root queue (with a root left, the last
/// park handed on a root task, which counts as queued), and no parked thread's condition is met
/// (the gate is closed, the node has no outcome and its waiter has seen none, a joined thread
/// still runs): then no thread can do anything until the go-ahead, which only a running thread
/// could give. A thread whose condition was met but that has not yet taken its slot back is
/// still parked with its condition met, so it keeps the evaluation from being quiescent: the
/// state is decided by data under the lock, never by time.
#[derive(Default)]
struct Activity {
    running: usize,
    /// The evaluation's counted tasks handed to its executor and not started.
    queued: usize,
    /// The evaluation's counted tasks that its executor holds until the go-ahead and that have
    /// not started (restart plan erratum 14): held in the stall queue, or launched by the
    /// go-ahead and not started yet. A task is counted here when the executor says it holds it
    /// ([`Run::task_stalled`]), not by its key: a task handed on with the stall flag that the
    /// executor does not hold (an executor without an execution pool,
    /// lib/concurrent/MultiExecutorQueueVisitor.java:65, :102) is a queued task (review of 58a,
    /// P14-3). With the gate open, such a task was launched, or is being launched by the running
    /// thread that gave the go-ahead (the gate first, then the launch, SkyframeBuildView.java:722),
    /// and will start, so the evaluation is not quiescent. With the gate closed, no launch has
    /// begun and every such task is still in the stall queue, so the evaluation is quiescent as
    /// Java's is (its visitor counts a stalled runnable only from the launch,
    /// lib/concurrent/MultiExecutorQueueVisitor.java:100-111, AbstractQueueVisitor.java:321-341),
    /// and the quiescence drops them unrun ([`Run::release_if_quiescent`]). With the gate
    /// released, or with no gate (a broken invariant, see [`Run::task_stalled`]), the same holds
    /// for the tasks still in the stall queue; one that a later launch handed to its pool starts
    /// whatever the quiescence read, and nothing is released for it (step 1 drops only what the
    /// stall queue holds and never reaches the cycle release while a task is stalled).
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7). Java's `remainingTasks`
    /// does not hold a stalled runnable before its launch; here it is counted from its hand-on,
    /// under this separate count, which the quiescence rule reads as above, so the evaluation is
    /// quiescent exactly when Java's is.
    stalled: usize,
    /// The parked threads by token: the thread and what it waits for.
    parked: HashMap<u64, (ThreadId, Parked)>,
    next_token: u64,
}

/// Ends a thread's account in [`Activity`] however the thread ends.
struct ThreadExit<'a, 'e> {
    run: &'a Run<'e>,
    join: Option<Arc<std::sync::atomic::AtomicUsize>>,
}

impl Drop for ThreadExit<'_, '_> {
    fn drop(&mut self) {
        self.run.thread_exited(self.join.as_deref());
    }
}

/// A counted task of an evaluation (see [`Run::count_task`]): it ends its account however it
/// ends, also when its executor drops it without running it.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7). Java's evaluating thread
/// waits for its executor's task count (`AbstractQueueVisitor.remainingTasks`); here it also
/// waits for this count, which bounds the tasks' use of the run (`RunPtr`).
struct CountedTask {
    run: RunPtr,
    started: bool,
    /// For a task handed on with the stall flag: set when its executor holds it until the
    /// go-ahead ([`Run::task_stalled`]); it is counted under `Activity::stalled` from then on
    /// until it starts. `None` for every other task.
    stalled: Option<Arc<AtomicBool>>,
}

impl CountedTask {
    /// Whether the executor holds (or held) this task until the go-ahead.
    fn is_stalled(&self) -> bool {
        self.stalled
            .as_ref()
            .is_some_and(|stalled| stalled.load(Ordering::SeqCst))
    }
}

impl Drop for CountedTask {
    fn drop(&mut self) {
        // SAFETY: the run outlives its counted tasks; see `RunPtr`.
        let run = unsafe { self.run.get() };
        if self.started {
            run.thread_exited(None);
        } else {
            run.task_dropped(self.is_stalled());
        }
        // Last: the evaluating thread may return once the count is 0.
        run.task_ended();
    }
}

/// Whether `route` hands a task on with the stall flag (`should_stall_awaiting_signal`).
fn is_stall_route(route: Route) -> bool {
    matches!(
        route,
        Route::Pool {
            should_stall_awaiting_signal: true,
            ..
        }
    )
}

/// What [`Run::wake_if_stuck`] found the evaluation needs, carried out by [`Run::apply`] once
/// the activity lock is released.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7).
#[derive(Default)]
struct Wake {
    /// A root task for the root queue at this index (already counted).
    root_task: Option<usize>,
    /// A worker for each pool with queued tasks, whatever the thread cap.
    ensure_workers: bool,
    /// The stalled tasks are taken from the executor and dropped unrun (the quiescence's step 1,
    /// [`Run::release_if_quiescent`]; restart plan erratum 14).
    drop_stalled: bool,
}

enum WaitKeys {
    One(SkyKey),
    Many(FastHashSet<SkyKey>),
}

#[derive(Default)]
struct WaitGraph {
    /// Keys each thread is computing, outermost first.
    stacks: FastHashMap<ThreadId, Vec<SkyKey>>,
    /// Reverse index of `stacks`: each key currently on a thread's stack -> `(owner, index)`.
    ///
    /// PORT: no Java counterpart (performance, d52c52e1). Cycle detection finds the thread that
    /// computes a key here instead of scanning every stack; it is kept with `stacks` (pushed and
    /// popped with it, cleared in `unregister_thread`).
    key_owners: FastHashMap<SkyKey, (ThreadId, usize)>,
    /// Waits of each thread, innermost last. `(frames, keys)`: the wait was made while the
    /// thread's stack had `frames` entries, so it blocks the keys at stack index `< frames`
    /// (the frame that waited and its ancestors), not frames pushed later.
    waiting: FastHashMap<ThreadId, Vec<(usize, WaitKeys)>>,
}

impl WaitGraph {
    /// Whether `thread` is inside a dependency wait (from the wait's record to its removal) and no
    /// frame was pushed since: its innermost wait was made by the frame on top of its stack. That
    /// span also covers engine code before the block, between a batch's inline slots and after
    /// the wake.
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7).
    fn blocked_in_dep_wait(&self, thread: ThreadId) -> bool {
        self.waiting
            .get(&thread)
            .and_then(|waits| waits.last())
            .is_some_and(|(frames, _)| *frames == self.stacks.get(&thread).map_or(0, Vec::len))
    }
}

/// Keeps track of nested set visitation and warnings for purposes of deduplication.
///
/// PORT: Java's `seenNodes` holds raw `NestedSet` nodes (`Object[]` by identity, elements by
/// `equals`); here they are [`NestedSetNode`]s, which compare the same way.
// Java: com/google/devtools/build/skyframe/EmittedEventState.java:29 EmittedEventState
#[derive(Default)]
pub struct EmittedEventState {
    seen_nodes: Mutex<HashSet<NestedSetNode<StoredReportable>>>,
    seen_warnings: Mutex<HashSet<Event>>,
}

impl EmittedEventState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears the seen nodes and warnings.
    // Java: com/google/devtools/build/skyframe/EmittedEventState.java:35 EmittedEventState.clear
    pub fn clear(&self) {
        self.seen_nodes.lock().clear();
        self.seen_warnings.lock().clear();
    }

    // Java: com/google/devtools/build/skyframe/EmittedEventState.java:44 EmittedEventState.needToVisit
    pub(crate) fn need_to_visit(&self, node: &NestedSetNode<StoredReportable>) -> bool {
        self.seen_nodes.lock().insert(node.clone())
    }

    /// Returns `true` if the given warning was not seen before.
    // Java: com/google/devtools/build/skyframe/EmittedEventState.java:46 EmittedEventState.addWarning
    pub(crate) fn add_warning(&self, warning: &Event) -> bool {
        check_argument!(
            warning.get_kind() == EventKind::Warning,
            "Not a warning: {:?}",
            warning
        );
        self.seen_warnings.lock().insert(warning.clone())
    }
}

impl NestedSetVisitorVisitedState<StoredReportable> for &EmittedEventState {
    fn need_to_visit(&mut self, node: &NestedSetNode<StoredReportable>) -> bool {
        EmittedEventState::need_to_visit(self, node)
    }
}

struct NoopEventHandler;

impl EventHandler for NoopEventHandler {
    fn handle(&self, _event: &Event) {}
    fn as_extended_event_handler(&self) -> Option<&dyn ExtendedEventHandler> {
        Some(self)
    }
}

impl ExtendedEventHandler for NoopEventHandler {
    fn post(&self, _obj: Arc<dyn Postable>) {}
}

/// Settings for one evaluation.
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:30 EvaluationContext
#[derive(Clone)]
// PORT: the getters and the builder are the public fields and struct-literal construction.
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:63 EvaluationContext.getParallelism
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:71 EvaluationContext.getKeepGoing
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:75 EvaluationContext.getEventHandler
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:87 EvaluationContext.storeExactCycles
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:127 EvaluationContext.detectCycles
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:131 EvaluationContext.builder
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:135 EvaluationContext.newBuilder
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:153 EvaluationContext.Builder.<init>
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:155 EvaluationContext.Builder.copyFrom
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:171 EvaluationContext.Builder.setParallelism
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:183 EvaluationContext.Builder.setKeepGoing
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:189 EvaluationContext.Builder.setEventHandler
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:215 EvaluationContext.Builder.setStoreExactCycles
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:221 EvaluationContext.Builder.setDetectCycles
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:227 EvaluationContext.Builder.build
// PORT: skipped, the context is built as a struct literal (`EvaluationContext::executor` is the field): EvaluationContext.Builder.setExecutor
// PORT: skipped, flags only the parallel evaluator's state dropping and Skymeld scheduling read (not observable in output): EvaluationContext.isExecutionPhase, EvaluationContext.mergingSkyframeAnalysisExecutionPhases, EvaluationContext.Builder.setExecutionPhase, EvaluationContext.Builder.setMergingSkyframeAnalysisExecutionPhases
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:123 EvaluationContext.getUnnecessaryTemporaryStateDropperReceiver
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:209 EvaluationContext.Builder.setUnnecessaryTemporaryStateDropperReceiver
// PORT: skipped, partial reevaluation is not ported (stage 0b of docs/skyframe-restart.md): NodeEntryVisitor.PartialReevaluationRunnableMaker.make, NodeEntryVisitor.enqueuePartialReevaluation, NodeEntryVisitor.getMailbox
// PORT: ported elsewhere, in evaluator.rs (`Run::resolve`, for a future that completed after the evaluation stopped; the re-run it enqueues never starts there; its listener on a pending future comes with stage 0b-3): NodeEntryVisitor.registerExternalDeps
// PORT: skipped, the blocking engine has no Evaluate runnable to make (stage 0b): ParallelEvaluatorContext.RunnableMaker.make
// PORT: ported elsewhere, in evaluator.rs (the flag `Run::aborting`, read in `Run::enqueue_evaluation`): NodeEntryVisitor.shouldPreventNewEvaluations
// PORT: ported elsewhere, in evaluator.rs (`Run::note_crash` keeps the first crash, `Run::propagate_crash_if_any` rethrows it; without the "Crashes detected: " error event of AbstractParallelEvaluator.java:923-927): NodeEntryVisitor.noteCrash, NodeEntryVisitor.getCrashes
// PORT: ported elsewhere, in evaluator.rs (`Run::exception_latch_released_for_testing`): NodeEntryVisitor.getExceptionLatchForTestingOnly
// PORT: skipped, accessors of the evaluation's context, whose fields the code reads directly (`Run` and `EvaluationContext` in this file): ParallelEvaluatorContext.getGraph, ParallelEvaluatorContext.getMinimalVersion, ParallelEvaluatorContext.getVisitor, ParallelEvaluatorContext.getProgressReceiver, ParallelEvaluatorContext.getEmittedEventState
// PORT: skipped, (as above): ParallelEvaluatorContext.getReplayingNestedSetEventVisitor, ParallelEvaluatorContext.getReporter, ParallelEvaluatorContext.getSkyFunctions, ParallelEvaluatorContext.getStoredEventFilter, ParallelEvaluatorContext.getErrorInfoManager
// PORT: skipped, the receiver holds only the reporter, so `report_stored` (this file) takes the reporter as an argument: ParallelEvaluatorContext.NestedSetEventReceiver.<init>
// PORT: ported elsewhere, in evaluator.rs (`Run::state_cache`, which the evaluation's environments read): ParallelEvaluatorContext.stateCache
// PORT: skipped, an error or an interrupt ends the evaluation through Result values (`SchedulerError`), not a thrown scheduler exception: SchedulerException.ofInterruption, SchedulerException.getFailedValue, SchedulerException.getErrorInfo, SchedulerException.getRdepsToBubbleUpTo
// PORT: skipped, a private constructor of a static-only class (graph_traversing_helper.rs holds the functions): GraphTraversingHelper.<init>
// PORT: skipped, constructors without behaviour (a unit struct, and a function in place of the runnable; short_circuiting_cycle_detector.rs): ShortCircuitingCycleDetector.<init>, ShortCircuitingCycleDetector.MarkCycle.<init>
pub struct EvaluationContext {
    pub keep_going: bool,
    /// Whether the evaluation keeps going past an error of a given key: Java's
    /// `Predicate<SkyKey> keepGoing` argument of the `ParallelEvaluator` constructor, which tests
    /// pass and which `AbstractInMemoryMemoizingEvaluator.getKeepGoingPredicate` (an override
    /// hook) makes from `keep_going` otherwise. `None`: `keep_going` for every key.
    ///
    /// PORT: Blaze makes no `ParallelEvaluator` of its own; the context carries the argument.
    pub keep_going_predicate: Option<KeepGoingPredicate>,
    pub parallelism: usize,
    /// Where events reported through `Environment::listener` go.
    pub event_handler: Arc<dyn ExtendedEventHandler>,
    /// Java default true. When false, cycles are reported without details.
    pub store_exact_cycles: bool,
    /// Java default true. When false, `ShortCircuitingCycleDetector` runs instead of
    /// `SimpleCycleDetector`.
    pub detect_cycles: bool,
    /// PORT: Blaze only. Stack size of evaluator threads. Starlark evaluation is stack hungry;
    /// the memory is reserved, not committed.
    pub thread_stack_size: usize,
    /// PORT: Blaze only. Cap on live evaluator threads in the process. A batch request beyond it
    /// is evaluated inline, sequentially.
    pub max_threads: usize,
    /// PORT: Blaze only. A key that would be computed deeper than this many inline frames on one
    /// thread is computed on a fresh thread.
    pub max_inline_depth: usize,
    /// Java: the evaluation's executor has a separate pool for execution tasks (merged analysis
    /// and execution), whose stallable keys wait for the go-ahead (see
    /// [`crate::stall_gate`]). `None`: nothing stalls.
    pub stall_gate: Option<Arc<crate::stall_gate::StallGate>>,
    /// Java: `EvaluationContext.getExecutor()`: the executor the evaluation runs on. `None`:
    /// `AbstractQueueVisitor.create("skyframe-evaluator-memoizing", parallelism, ...)` per
    /// evaluation (AbstractInMemoryMemoizingEvaluator.java:170-176), whose workers have
    /// `thread_stack_size`.
    // Java: com/google/devtools/build/skyframe/EvaluationContext.java:67 EvaluationContext.getExecutor
    pub executor: Option<Arc<dyn QuiescingExecutor>>,
    /// Java: `EvaluationContext.getUnnecessaryTemporaryStateDropperReceiver()`; default
    /// `UnnecessaryTemporaryStateDropperReceiver.NULL`.
    pub unnecessary_temporary_state_dropper_receiver:
        Arc<dyn UnnecessaryTemporaryStateDropperReceiver>,
}

/// A per-key keep_going predicate ([`EvaluationContext::keep_going_predicate`]).
pub type KeepGoingPredicate = Arc<dyn Fn(&SkyKey) -> bool + Send + Sync>;

/// The evaluation's keep_going predicate: the context's, or else the one of its flag.
#[derive(Clone)]
pub(crate) struct KeepGoing {
    predicate: Option<KeepGoingPredicate>,
    flag: bool,
}

impl KeepGoing {
    /// Java: `AbstractInMemoryMemoizingEvaluator.getKeepGoingPredicate(evaluationContext)`,
    /// `alwaysTrue()` or `alwaysFalse()` from the flag, unless the context carries a predicate.
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:201 AbstractInMemoryMemoizingEvaluator.getKeepGoingPredicate
    pub(crate) fn of(ctx: &EvaluationContext) -> Self {
        KeepGoing {
            predicate: ctx.keep_going_predicate.clone(),
            flag: ctx.keep_going,
        }
    }

    /// Java: `keepGoing.test(key)`.
    pub(crate) fn test(&self, key: &SkyKey) -> bool {
        match &self.predicate {
            Some(predicate) => predicate(key),
            None => self.flag,
        }
    }
}

/// Drops the evaluation's temporary state that is not needed for its correctness (the
/// `SkyKeyComputeState` objects). It may shorten an evaluation that is short of memory because
/// of that state; otherwise it will likely lengthen it.
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:99 EvaluationContext.UnnecessaryTemporaryStateDropper
pub trait UnnecessaryTemporaryStateDropper: Send + Sync {
    /// PORT: Java's `drop`; renamed because a method call `.drop()` on an `Arc` is refused as an
    /// explicit destructor call (E0040).
    // Java: com/google/devtools/build/skyframe/EvaluationContext.java:101 EvaluationContext.UnnecessaryTemporaryStateDropper.drop
    fn drop_state(&self);
}

/// Receives the [`UnnecessaryTemporaryStateDropper`] of each evaluation.
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:108 EvaluationContext.UnnecessaryTemporaryStateDropperReceiver
pub trait UnnecessaryTemporaryStateDropperReceiver: Send + Sync {
    // Java: com/google/devtools/build/skyframe/EvaluationContext.java:118 EvaluationContext.UnnecessaryTemporaryStateDropperReceiver.onEvaluationStarted
    fn on_evaluation_started(&self, dropper: Arc<dyn UnnecessaryTemporaryStateDropper>);
    // Java: com/google/devtools/build/skyframe/EvaluationContext.java:120 EvaluationContext.UnnecessaryTemporaryStateDropperReceiver.onEvaluationFinished
    fn on_evaluation_finished(&self);
}

/// Java: `UnnecessaryTemporaryStateDropperReceiver.NULL`, which ignores both calls.
// Java: com/google/devtools/build/skyframe/EvaluationContext.java:109 EvaluationContext.UnnecessaryTemporaryStateDropperReceiver.NULL
pub struct NullUnnecessaryTemporaryStateDropperReceiver;

impl UnnecessaryTemporaryStateDropperReceiver for NullUnnecessaryTemporaryStateDropperReceiver {
    // Java: com/google/devtools/build/skyframe/EvaluationContext.java:112 EvaluationContext.UnnecessaryTemporaryStateDropperReceiver.NULL.onEvaluationStarted
    fn on_evaluation_started(&self, _dropper: Arc<dyn UnnecessaryTemporaryStateDropper>) {}
    // Java: com/google/devtools/build/skyframe/EvaluationContext.java:115 EvaluationContext.UnnecessaryTemporaryStateDropperReceiver.NULL.onEvaluationFinished
    fn on_evaluation_finished(&self) {}
}

/// The dropper of one evaluation: Java's `() -> evaluatorContext.stateCache().invalidateAll()`.
// Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:691 ParallelEvaluator.eval
struct StateCacheDropper(Arc<StateCache>);

impl UnnecessaryTemporaryStateDropper for StateCacheDropper {
    fn drop_state(&self) {
        self.0.invalidate_all();
    }
}

/// Tells the receiver that the evaluation is finished when it is dropped: Java's `finally`, which
/// runs also when the evaluation panics.
struct EvaluationFinished<'a>(&'a dyn UnnecessaryTemporaryStateDropperReceiver);

impl Drop for EvaluationFinished<'_> {
    fn drop(&mut self) {
        self.0.on_evaluation_finished();
    }
}

impl Default for EvaluationContext {
    fn default() -> Self {
        static DEFAULT_PARALLELISM: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let parallelism = *DEFAULT_PARALLELISM.get_or_init(|| {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
        });
        EvaluationContext {
            keep_going: false,
            keep_going_predicate: None,
            parallelism,
            event_handler: Arc::new(NoopEventHandler),
            store_exact_cycles: true,
            detect_cycles: true,
            thread_stack_size: 256 << 20,
            max_threads: 512,
            max_inline_depth: 32,
            stall_gate: None,
            executor: None,
            unnecessary_temporary_state_dropper_receiver: Arc::new(
                NullUnnecessaryTemporaryStateDropperReceiver,
            ),
        }
    }
}

impl fmt::Debug for EvaluationContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EvaluationContext")
            .field("keep_going", &self.keep_going)
            .field("keep_going_predicate", &self.keep_going_predicate.is_some())
            .field("parallelism", &self.parallelism)
            .field("store_exact_cycles", &self.store_exact_cycles)
            .field("detect_cycles", &self.detect_cycles)
            .field("thread_stack_size", &self.thread_stack_size)
            .field("max_threads", &self.max_threads)
            .field("max_inline_depth", &self.max_inline_depth)
            .field("stall_gate", &self.stall_gate.as_ref().map(|g| g.state()))
            .field("executor", &self.executor.is_some())
            .finish_non_exhaustive()
    }
}

/// The state `AbstractInMemoryMemoizingEvaluator` keeps between evaluations: the differencer and
/// what is to be deleted, dirtied and injected at the start of the next one.
// Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:60 AbstractInMemoryMemoizingEvaluator
struct IncrementalState {
    // State related to invalidation and deletion.
    values_to_delete: IndexSet<SkyKey>,
    values_to_dirty: IndexSet<SkyKey>,
    values_to_inject: IndexMap<SkyKey, Delta>,
    deleter_state: DeletingInvalidationState,
    differencer: SequencedRecordingDifferencer,
    // Values that the caller explicitly specified are assumed to be changed -- they will be
    // re-evaluated even if none of their children are changed.
    invalidator_state: InvalidationState,
    /// Null until the first incremental evaluation completes. Always null when not keeping
    /// edges.
    last_graph_version: Option<IntVersion>,
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:94 AbstractInMemoryMemoizingEvaluator.latestTopLevelEvaluations
    pub(crate) latest_top_level_evaluations: IndexSet<SkyKey>,
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:96 AbstractInMemoryMemoizingEvaluator.rememberTopLevelEvaluations
    pub(crate) remember_top_level_evaluations: bool,
}

/// The memoizing evaluator: functions and the graph.
// Java: com/google/devtools/build/skyframe/InMemoryMemoizingEvaluator.java:38 InMemoryMemoizingEvaluator
pub struct Evaluator {
    functions: FastHashMap<SkyFunctionName, Arc<dyn SkyFunction>>,
    /// The functions evaluated in the restartable mode ([`EvaluatorBuilder::restartable`]).
    restartable: FastHashSet<SkyFunctionName>,
    pub(crate) graph: InMemoryGraphImpl,
    /// Whether to store edges in the graph. Can be false to save memory, in which case
    /// incremental builds are not possible, and all evaluations will be at `Version.constant`.
    pub(crate) keep_edges: bool,
    pub(crate) progress_receiver: DirtyAndInflightTrackingProgressReceiver,
    /// The statistics of `InMemoryMemoizingEvaluator.ProgressReceiver` (kept across
    /// [`EvaluatorBuilder::build_reusing`], as the Java evaluator's receiver).
    evaluation_stats: Arc<crate::evaluation_stats::EvaluationStatsCounters>,
    /// Whether the caller gave a progress receiver (`progress_receiver` then forwards to it).
    has_user_progress_receiver: bool,
    event_filter: Arc<dyn EventFilter>,
    /// Java: `ParallelEvaluatorContext.getGraphInconsistencyReceiver()` (the command's receiver,
    /// `SequencedSkyframeExecutor.inconsistencyReceiver`'s delegate).
    graph_inconsistency_receiver: Arc<dyn GraphInconsistencyReceiver>,
    incremental: Mutex<IncrementalState>,
    waits: Mutex<WaitGraph>,
    client: Arc<dyn Any + Send + Sync>,
    computed: AtomicU64,
    /// The keys computed while [`Evaluator::start_recording_computed_keys`] is on.
    recorded_computed_keys: Mutex<Option<Vec<SkyKey>>>,
    evaluating: AtomicBool,
    interrupted: Arc<AtomicBool>,
    /// Java: `AbstractQueueVisitor.jobs`: the threads running a function, with the number of
    /// functions each runs (a thread computes dependencies inline), for
    /// [`Evaluator::interrupt_in_flight_tasks`].
    jobs: Mutex<HashMap<ThreadId, (ThreadInterrupt, usize)>>,
    /// The thread that runs the invalidation of an evaluation, while it does.
    ///
    /// PORT: no Java counterpart. Java interrupts the thread that calls `evaluate`, and its
    /// invalidators leave their wait (`awaitQuiescence`) on that thread's interrupt
    /// (AbstractInMemoryMemoizingEvaluator.java:150, :481-489). [`Evaluator::interrupt`] stands for
    /// that interrupt and may come from another thread, so it interrupts this thread too.
    invalidating_thread: Mutex<Option<ThreadInterrupt>>,
    threads: Arc<EvaluatorThreads>,
    pub(crate) emitted_event_state: EmittedEventState,
    /// Test hook: `Some(n)` lets `n` more fresh threads (deep keys, error bubbling) start, then
    /// every spawn fails. Pool workers are not counted.
    #[cfg(test)]
    pub(crate) spawns_before_failure_for_testing: Mutex<Option<usize>>,
    /// Test hook (review S1-1 of 2026-12-12): the last batch helper of a chunk sleeps this long
    /// between counting itself done and notifying the requester.
    #[cfg(test)]
    pub(crate) batch_completion_delay_for_testing: Mutex<Option<Duration>>,
    /// Test hooks (review O-1 of 2026-12-12): called by the thread that computed a claimed key,
    /// between its commit and its publication, and after its publication.
    #[cfg(test)]
    pub(crate) before_publish_for_testing: Mutex<Option<PublishHookForTesting>>,
    #[cfg(test)]
    pub(crate) after_publish_for_testing: Mutex<Option<PublishHookForTesting>>,
    /// Test hook: called by the evaluating thread before it hands on each root task (with the
    /// route's index, "root task") and when it begins to wait for the tasks ("wait", 0).
    #[cfg(test)]
    pub(crate) run_stage_for_testing: Mutex<Option<RunStageHookForTesting>>,
    /// Test hook: the releases made at quiescence, in order ("gate", "cycle";
    /// `Run::release_if_quiescent`).
    #[cfg(test)]
    pub(crate) releases_for_testing: Mutex<Vec<&'static str>>,
    /// Test hook: a state-1 park of this requester makes the cycle release at once, quiescent or
    /// not (the false quiescence the no-cycle check guards against, erratum 13 section 5).
    #[cfg(test)]
    pub(crate) force_cycle_release_for_testing: Mutex<Option<SkyKey>>,
    /// Test hook: error bubbling picks the alphabetically first reverse dep, as Java tests get
    /// with `DeterministicHelper.DeterministicProcessableGraph`.
    #[cfg(test)]
    pub(crate) deterministic_for_testing: AtomicBool,
}

/// Builder for an [`Evaluator`].
#[derive(Clone)]
pub struct EvaluatorBuilder {
    functions: FastHashMap<SkyFunctionName, Arc<dyn SkyFunction>>,
    injected: Vec<(SkyKey, SkyValue)>,
    client: Arc<dyn Any + Send + Sync>,
    keep_edges: bool,
    progress_receiver: Option<Arc<dyn EvaluationProgressReceiver>>,
    event_filter: Arc<dyn EventFilter>,
    graph_inconsistency_receiver: Arc<dyn GraphInconsistencyReceiver>,
    /// See [`EvaluatorBuilder::restartable`].
    restartable: FastHashSet<SkyFunctionName>,
}

impl Default for EvaluatorBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl EvaluatorBuilder {
    pub fn new() -> Self {
        EvaluatorBuilder {
            functions: FastHashMap::default(),
            injected: vec![],
            client: Arc::new(()),
            keep_edges: true,
            progress_receiver: None,
            event_filter: Arc::new(<dyn EventFilter>::NO_STORAGE),
            graph_inconsistency_receiver: Arc::new(crate::graph_inconsistency_receiver::Throwing),
            restartable: FastHashSet::default(),
        }
    }
    /// Evaluates the keys of the function `name` as Java does: a request of a dep that is not
    /// done reads it as missing and evaluates nothing, and when the function returns `None` the
    /// engine registers the run's new deps, enqueues the ones that need scheduling, and runs the
    /// function again from the top once every dep has signalled the node (the crate docs,
    /// "Restartable mode").
    ///
    /// PORT: no Java counterpart (restart plan, revision 9, section 3: the mode flag by
    /// SkyFunction). Every Java function is restartable; the engine runs a function blocking
    /// until its stage makes it restartable, and the flag goes in stage 7 when every function
    /// is. In stage 0b only test functions set it: while any temporary `unported!` site of the
    /// mode is open, `grep -rn '\.restartable(' crates --include=*.rs` finds no call outside
    /// `crates/blaze_skyframe/src/tests/` (root's ruling of 2026-12-22; review A-7).
    #[doc(hidden)]
    pub fn restartable(mut self, name: SkyFunctionName) -> Self {
        self.restartable.insert(name);
        self
    }
    /// The receiver of graph inconsistencies (Java's `GraphInconsistencyReceiver`, default
    /// `THROWING`). Java's `SequencedSkyframeExecutor` picks one per command
    /// (`getGraphInconsistencyReceiverForCommand`); Blaze builds an evaluator per command.
    pub fn graph_inconsistency_receiver(
        mut self,
        receiver: Arc<dyn GraphInconsistencyReceiver>,
    ) -> Self {
        self.graph_inconsistency_receiver = receiver;
        self
    }
    /// Registers the function for `name`. Panics on duplicates.
    pub fn function(mut self, name: SkyFunctionName, f: impl SkyFunction) -> Self {
        let prev = self.functions.insert(name, Arc::new(f));
        assert!(prev.is_none(), "duplicate SkyFunction {name}");
        self
    }
    /// Registers a typed function for key type `K`.
    pub fn typed_function<K, F>(self, f: F) -> Self
    where
        K: Key,
        F: Fn(&K, &mut Environment<'_>) -> Result<Option<K::Value>, ComputeError>
            + Send
            + Sync
            + 'static,
    {
        self.function(K::FUNCTION, typed::<K, F>(f))
    }
    /// Injects a precomputed value. Java: `PrecomputedValue` / `Injectable.inject`.
    ///
    /// PORT: the value is in the graph when [`EvaluatorBuilder::build`] returns; Java records it
    /// in the differencer and injects it at the start of the first `evaluate`.
    pub fn inject<K: Key>(mut self, key: K, value: K::Value) -> Self {
        self.injected.push((SkyKey::new(key), Arc::new(value)));
        self
    }

    /// Whether [`EvaluatorBuilder::inject`] was given a value for `key`. Lets a crate inject the
    /// default of a precomputed value it reads that another crate may already have injected
    /// (Java injects every precomputed value of the server's modules, so it is always present).
    pub fn has_injected(&self, key: &SkyKey) -> bool {
        self.injected.iter().any(|(k, _)| k == key)
    }
    /// Sets the client context functions can read with [`Environment::client`].
    pub fn client<T: Any + Send + Sync>(mut self, client: Arc<T>) -> Self {
        self.client = client;
        self
    }
    /// Whether to store edges in the graph (Java's `keepEdges`, default true). Without edges no
    /// incremental evaluation is possible: every evaluation is at `Version.constant()`.
    pub fn keep_edges(mut self, keep_edges: bool) -> Self {
        self.keep_edges = keep_edges;
        self
    }
    /// The receiver of evaluation progress (Java's `EvaluationProgressReceiver`, default
    /// `NULL`). The evaluator wraps it in a `DirtyAndInflightTrackingProgressReceiver`.
    pub fn progress_receiver(mut self, receiver: Arc<dyn EvaluationProgressReceiver>) -> Self {
        self.progress_receiver = Some(receiver);
        self
    }
    /// Which events nodes store for replay (Java's `EventFilter`). The default,
    /// `EventFilter::NO_STORAGE`, stores none: a node's events are reported when it commits (or
    /// is re-run in error bubbling) and never replayed.
    pub fn event_filter(mut self, event_filter: Arc<dyn EventFilter>) -> Self {
        self.event_filter = event_filter;
        self
    }
    // Java: com/google/devtools/build/skyframe/InMemoryMemoizingEvaluator.java:159 InMemoryMemoizingEvaluator.<init>
    pub fn build(self) -> Evaluator {
        let has_user_progress_receiver = self.progress_receiver.is_some();
        let receiver = self
            .progress_receiver
            .unwrap_or_else(|| Arc::new(crate::progress::NULL));
        let evaluation_stats =
            Arc::new(crate::evaluation_stats::EvaluationStatsCounters::default());
        let receiver: Arc<dyn EvaluationProgressReceiver> =
            Arc::new(crate::evaluation_stats::StatsCollectingProgressReceiver {
                stats: evaluation_stats.clone(),
                inner: receiver,
            });
        let ev = Evaluator {
            evaluation_stats,
            functions: self.functions,
            restartable: self.restartable,
            graph: InMemoryGraphImpl::new(self.keep_edges),
            keep_edges: self.keep_edges,
            // Java's InMemoryMemoizingEvaluator.ProgressReceiver also collects the statistics for
            // postLoggingStats: here `StatsCollectingProgressReceiver` (above) does.
            progress_receiver: DirtyAndInflightTrackingProgressReceiver::new(receiver),
            has_user_progress_receiver,
            event_filter: self.event_filter,
            graph_inconsistency_receiver: self.graph_inconsistency_receiver,
            incremental: Mutex::new(IncrementalState {
                values_to_delete: IndexSet::new(),
                values_to_dirty: IndexSet::new(),
                values_to_inject: IndexMap::new(),
                deleter_state: DeletingInvalidationState::new(),
                differencer: SequencedRecordingDifferencer::new(),
                invalidator_state: InvalidationState::dirtying(),
                last_graph_version: None,
                latest_top_level_evaluations: IndexSet::new(),
                remember_top_level_evaluations: false,
            }),
            waits: Mutex::new(WaitGraph::default()),
            client: self.client,
            computed: AtomicU64::new(0),
            recorded_computed_keys: Mutex::new(None),
            evaluating: AtomicBool::new(false),
            interrupted: Arc::new(AtomicBool::new(false)),
            jobs: Mutex::new(HashMap::new()),
            invalidating_thread: Mutex::new(None),
            threads: Arc::new(EvaluatorThreads::default()),
            emitted_event_state: EmittedEventState::default(),
            #[cfg(test)]
            spawns_before_failure_for_testing: Mutex::new(None),
            #[cfg(test)]
            batch_completion_delay_for_testing: Mutex::new(None),
            #[cfg(test)]
            before_publish_for_testing: Mutex::new(None),
            #[cfg(test)]
            after_publish_for_testing: Mutex::new(None),
            #[cfg(test)]
            run_stage_for_testing: Mutex::new(None),
            #[cfg(test)]
            releases_for_testing: Mutex::new(vec![]),
            #[cfg(test)]
            force_cycle_release_for_testing: Mutex::new(None),
            #[cfg(test)]
            deterministic_for_testing: AtomicBool::new(false),
        };
        // PORT: Java's differencer would inject these at the start of the first evaluation, at
        // its graph version; they are injected now, at that version.
        if !self.injected.is_empty() {
            let first_version = ev.get_next_graph_version(None);
            let map: IndexMap<SkyKey, Delta> = self
                .injected
                .into_iter()
                .map(|(k, v)| (k, Delta::just_new(v)))
                .collect();
            ev.inject_values_into_graph(&map, first_version);
        }
        ev
    }

    /// Builds an evaluator with this builder's functions, client, progress receiver and event
    /// filter over the graph of `previous`: its nodes, versions, pending invalidations, dirty and
    /// in-flight sets and emitted event state. The values given to [`EvaluatorBuilder::inject`]
    /// are recorded in the differencer and applied at the start of the next `evaluate`, where an
    /// injection of a value equal to the node's is pruned (Java: `PrecomputedValue.set` on the
    /// executor's `injectable()` once per command, `pruneInjectedValues`).
    ///
    /// PORT: Blaze-only. Java's `SkyframeExecutor` outlives a command: its functions read the
    /// command's inputs through precomputed values and cells. Blaze builds the functions of an
    /// executor per command (they capture the command's inputs), so the graph of a kept
    /// evaluator moves into the next command's evaluator. Whoever calls this has proved that the
    /// new functions compute, for every node it keeps, what the old ones computed, or invalidated
    /// or deleted the nodes for which that does not hold (blaze_sky_top `incremental`).
    pub fn build_reusing(self, previous: Evaluator) -> Evaluator {
        check_state!(
            !previous.evaluating.load(Ordering::SeqCst),
            "the previous evaluator is evaluating"
        );
        check_argument!(
            previous.keep_edges == self.keep_edges,
            "keep_edges differs: {} -> {}",
            previous.keep_edges,
            self.keep_edges
        );
        let has_user_progress_receiver = self.progress_receiver.is_some();
        let receiver = self
            .progress_receiver
            .unwrap_or_else(|| Arc::new(crate::progress::NULL));
        let Evaluator {
            graph,
            keep_edges,
            progress_receiver,
            evaluation_stats,
            incremental,
            emitted_event_state,
            ..
        } = previous;
        let receiver: Arc<dyn EvaluationProgressReceiver> =
            Arc::new(crate::evaluation_stats::StatsCollectingProgressReceiver {
                stats: evaluation_stats.clone(),
                inner: receiver,
            });
        let ev = Evaluator {
            evaluation_stats,
            functions: self.functions,
            restartable: self.restartable,
            graph,
            keep_edges,
            progress_receiver: progress_receiver.with_receiver(receiver),
            has_user_progress_receiver,
            event_filter: self.event_filter,
            graph_inconsistency_receiver: self.graph_inconsistency_receiver,
            incremental,
            waits: Mutex::new(WaitGraph::default()),
            client: self.client,
            computed: AtomicU64::new(0),
            recorded_computed_keys: Mutex::new(None),
            evaluating: AtomicBool::new(false),
            interrupted: Arc::new(AtomicBool::new(false)),
            jobs: Mutex::new(HashMap::new()),
            invalidating_thread: Mutex::new(None),
            threads: Arc::new(EvaluatorThreads::default()),
            emitted_event_state,
            #[cfg(test)]
            spawns_before_failure_for_testing: Mutex::new(None),
            #[cfg(test)]
            batch_completion_delay_for_testing: Mutex::new(None),
            #[cfg(test)]
            before_publish_for_testing: Mutex::new(None),
            #[cfg(test)]
            after_publish_for_testing: Mutex::new(None),
            #[cfg(test)]
            run_stage_for_testing: Mutex::new(None),
            #[cfg(test)]
            releases_for_testing: Mutex::new(vec![]),
            #[cfg(test)]
            force_cycle_release_for_testing: Mutex::new(None),
            #[cfg(test)]
            deterministic_for_testing: AtomicBool::new(false),
        };
        {
            let mut inc = ev.incremental.lock();
            for (k, v) in self.injected {
                inc.differencer.inject(k, Delta::just_new(v));
            }
        }
        ev
    }
}

impl Evaluator {
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:238 AbstractInMemoryMemoizingEvaluator.skyfocusSupported
    pub fn skyfocus_supported(&self) -> bool {
        true
    }

    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:233 AbstractInMemoryMemoizingEvaluator.rememberTopLevelEvaluations
    pub fn remember_top_level_evaluations(&self, remember: bool) {
        self.incremental.lock().remember_top_level_evaluations = remember;
    }

    /// `getLatestTopLevelEvaluations()`, in the order the keys were first evaluated (Java: a
    /// `HashSet`).
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:505 AbstractInMemoryMemoizingEvaluator.getLatestTopLevelEvaluations
    pub fn get_latest_top_level_evaluations(&self) -> IndexSet<SkyKey> {
        self.incremental.lock().latest_top_level_evaluations.clone()
    }

    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:510 AbstractInMemoryMemoizingEvaluator.cleanupLatestTopLevelEvaluations
    pub fn cleanup_latest_top_level_evaluations(&self) {
        self.incremental.lock().latest_top_level_evaluations = IndexSet::new();
    }

    /// `getInMemoryGraph()`, as a handle that outlives this evaluator's ownership of the graph.
    // Java: com/google/devtools/build/skyframe/InMemoryMemoizingEvaluator.java:196 InMemoryMemoizingEvaluator.getInMemoryGraph
    pub fn in_memory_graph_handle(&self) -> crate::in_memory_graph::InMemoryGraphHandle {
        self.graph.handle()
    }

    /// Number of functions computed so far.
    /// `postLoggingStats(eventHandler)`: the `SkyframeGraphStatsEvent` (graph size and the
    /// evaluation statistics since the last call, which resets them). Returned instead of
    /// posted: the caller posts it where Java's `SkyframeExecutor.notifyCommandComplete` does.
    // Java: com/google/devtools/build/skyframe/InMemoryMemoizingEvaluator.java:184 InMemoryMemoizingEvaluator.postLoggingStats
    pub fn post_logging_stats(&self) -> crate::evaluation_stats::SkyframeGraphStatsEvent {
        let evaluation_stats = self.evaluation_stats.aggregate_and_reset();
        crate::evaluation_stats::SkyframeGraphStatsEvent {
            // graph.valuesSize(): nodeMap.size()
            graph_size: self.graph.values_size() as i32,
            evaluation_stats,
        }
    }

    /// Removes the evaluation statistics (`postLoggingStats`) gathered for `function` since the
    /// last [`Evaluator::post_logging_stats`].
    ///
    /// PORT: not a Bazel method. For a Blaze-only function that computes on Skyframe what Java
    /// computes outside it (cquery's CQUERY_TRANSITION_RESOLVER, decisions.md), so that the
    /// per-function statistics are Java's.
    pub fn remove_evaluation_stats_of(&self, function: crate::SkyFunctionName) {
        self.evaluation_stats.remove_function(function);
    }

    /// Starts recording the keys of the functions computed from now on (each `compute` call),
    /// replacing an earlier recording.
    ///
    /// PORT: not a Bazel method, like [`Evaluator::remove_evaluation_stats_of`]: cquery's
    /// CQUERY_TRANSITION_RESOLVER removes what its evaluation computed that Java computes outside
    /// Skyframe.
    pub fn start_recording_computed_keys(&self) {
        *self.recorded_computed_keys.lock() = Some(Vec::new());
    }

    /// Stops recording and returns the keys computed since
    /// [`Evaluator::start_recording_computed_keys`], in order, a key once per `compute` call.
    pub fn take_recorded_computed_keys(&self) -> Vec<SkyKey> {
        self.recorded_computed_keys
            .lock()
            .take()
            .unwrap_or_default()
    }

    /// A copy of the evaluation statistics gathered since the last
    /// [`Evaluator::post_logging_stats`], for [`Evaluator::restore_evaluation_stats`].
    ///
    /// PORT: not a Bazel method (see [`Evaluator::start_recording_computed_keys`]).
    pub fn evaluation_stats_snapshot(&self) -> crate::evaluation_stats::EvaluationStatsSnapshot {
        self.evaluation_stats.snapshot()
    }

    /// Puts back the evaluation statistics of `snapshot`, forgetting what was counted since.
    pub fn restore_evaluation_stats(
        &self,
        snapshot: crate::evaluation_stats::EvaluationStatsSnapshot,
    ) {
        self.evaluation_stats.restore(snapshot);
    }

    pub fn computed_count(&self) -> u64 {
        self.computed.load(Ordering::Relaxed)
    }

    /// Interrupts the current evaluation, or the next one if none runs, until
    /// [`Evaluator::clear_interrupt`] or until an evaluation ends interrupted (which consumes the
    /// interrupt, see [`Evaluator::evaluate`]): dependency requests return `Err(Interrupted)` and
    /// `evaluate` returns `Err(Interrupted)`.
    /// The threads running functions are interrupted as well (their
    /// `blaze_shell::ThreadInterrupt`), so blocking work such as a spawn waiting for its child
    /// stops too.
    /// Java: `Thread.interrupt()` of the thread calling `evaluate`, which then leaves
    /// `awaitQuiescence` and interrupts the workers (`AbstractQueueVisitor.awaitTermination`).
    pub fn interrupt(&self) {
        self.interrupted.store(true, Ordering::SeqCst);
        self.interrupt_in_flight_tasks(None);
        let invalidating = self.invalidating_thread.lock().clone();
        if let Some(thread) = invalidating {
            thread.interrupt();
        }
    }

    /// Java: `Thread.interrupted()` (clears the interrupt status).
    pub fn clear_interrupt(&self) {
        self.interrupted.store(false, Ordering::SeqCst);
    }

    /// The interrupt flag, for a signal handler to set. Setting it has the effect of
    /// [`Evaluator::interrupt`]: a running evaluation notices it within
    /// [`IN_FLIGHT_INTERRUPT_POLL`] and interrupts its in-flight work.
    pub fn interrupt_flag(&self) -> Arc<AtomicBool> {
        self.interrupted.clone()
    }

    /// Number of live evaluator threads.
    pub fn live_threads(&self) -> usize {
        self.threads.live.load(Ordering::SeqCst)
    }

    /// The highest number of live evaluator threads seen so far.
    pub fn peak_threads(&self) -> usize {
        self.threads.peak.load(Ordering::SeqCst)
    }

    /// The deepest inline computation seen so far: the most keys computed one inside another
    /// on one task's stack, counted across the fresh threads that continue it.
    ///
    /// PORT: no Java counterpart (measurement; restart plan erratum 10, E1).
    pub fn peak_inline_depth(&self) -> usize {
        self.threads.inline_depth_peak.load(Ordering::SeqCst)
    }

    /// The fresh threads started so far past the inline depth (`max_inline_depth`).
    ///
    /// PORT: no Java counterpart (measurement; restart plan erratum 10, E1).
    pub fn fresh_threads_started(&self) -> usize {
        self.threads.fresh_threads_started.load(Ordering::SeqCst)
    }

    /// One server-log record of the measurements, at the end of each evaluation. Each value
    /// is the highest since this evaluator was made (an evaluator made again within one build
    /// starts from 0), so a gate reads the highest of the clean build's records.
    ///
    /// PORT: no Java counterpart (measurement; restart plan erratum 10, E1). The record is not
    /// an output the oracle judges; Java's server log has no such line.
    /// With the evaluation's executor, the record also holds each of its fork-join pools (in
    /// `executor_services` order): `parallelism:peak_live/peak_blocked/refused_starts`, each
    /// since the pool was made.
    fn log_measurements(&self, executor: Option<&Arc<dyn QuiescingExecutor>>) {
        let pools: Vec<String> = executor
            .map(|executor| executor.executor_services())
            .unwrap_or_default()
            .iter()
            .filter_map(|service| service.as_any().downcast_ref::<ForkJoinPool>())
            .map(|pool| {
                let m = pool.measurements();
                format!(
                    "{}:{}/{}/{}",
                    m.parallelism, m.peak_live, m.peak_blocked, m.refused_starts
                )
            })
            .collect();
        blaze_util::server_logger::info(
            "blaze_skyframe::evaluator::Evaluator",
            "evaluate",
            &format!(
                "PORT measurement: peak_threads={} peak_inline_depth={} \
                 fresh_threads_started={} pools=[{}]",
                self.peak_threads(),
                self.peak_inline_depth(),
                self.fresh_threads_started(),
                pools.join(" ")
            ),
        );
    }

    pub(crate) fn client(&self) -> &Arc<dyn Any + Send + Sync> {
        &self.client
    }

    pub(crate) fn event_filter(&self) -> &dyn EventFilter {
        &*self.event_filter
    }

    /// The state of the replayed and reported events: clear it to have stored events replayed
    /// again (Java tests: `tester.resetPlayedEvents()`).
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:88 AbstractInMemoryMemoizingEvaluator.emittedEventState
    pub fn emitted_event_state(&self) -> &EmittedEventState {
        &self.emitted_event_state
    }

    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:495 AbstractInMemoryMemoizingEvaluator.getNextGraphVersion
    fn get_next_graph_version(&self, last_graph_version: Option<IntVersion>) -> Version {
        if !self.keep_edges {
            Version::constant()
        } else {
            match last_graph_version {
                None => IntVersion::of(0).into(),
                Some(v) => v.next().into(),
            }
        }
    }

    /// Evaluates `roots` (in parallel) and returns their values and errors.
    ///
    /// An interrupted evaluation returns `Err(Interrupted)` with the calling thread's interrupt
    /// status clear, and the evaluator's flag (its mirror, [`Evaluator::interrupt`]) clear too:
    /// Java's evaluation ends in `AbstractQueueVisitor.awaitTermination`, which consumes the
    /// status (`Thread.interrupted()`) before it throws `InterruptedException`, so the caller's
    /// cleanup after an interrupted evaluation runs uninterrupted.
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:118 AbstractInMemoryMemoizingEvaluator.evaluate
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:588 AbstractQueueVisitor.awaitTermination
    pub fn evaluate(
        &self,
        roots: &[SkyKey],
        ctx: &EvaluationContext,
    ) -> Result<EvaluationResult, Interrupted> {
        #[cfg(test)]
        install_test_crash_handler();
        let result = self.evaluate_until_termination(roots, ctx);
        self.log_measurements(ctx.executor.as_ref());
        if result.is_err() {
            blaze_shell::thread_interrupt::interrupted();
            self.interrupted.store(false, Ordering::SeqCst);
        }
        result
    }

    /// [`Evaluator::evaluate`] up to the consumption of the interrupt status.
    fn evaluate_until_termination(
        &self,
        roots: &[SkyKey],
        ctx: &EvaluationContext,
    ) -> Result<EvaluationResult, Interrupted> {
        // NOTE: Performance critical code. See bug "Null build performance parity".
        let graph_version = self.get_next_graph_version(self.incremental.lock().last_graph_version);
        // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:227 setAndCheckEvaluateState
        check_state!(
            !self.evaluating.swap(true, Ordering::SeqCst),
            "Re-entrant evaluation for request: {:?}",
            roots
        );
        struct Finally<'a> {
            ev: &'a Evaluator,
            graph_version: Version,
        }
        impl Drop for Finally<'_> {
            fn drop(&mut self) {
                if self.ev.keep_edges {
                    let Version::Int(v) = self.graph_version else {
                        unreachable!("graph versions are IntVersions when keeping edges")
                    };
                    self.ev.incremental.lock().last_graph_version = Some(v);
                }
                self.ev.evaluating.store(false, Ordering::SeqCst);
            }
        }
        let _finally = Finally {
            ev: self,
            graph_version,
        };

        {
            let mut inc = self.incremental.lock();
            let inc = &mut *inc;
            // Only remember roots for Skyfocus if we're tracking incremental states by keeping
            // edges.
            if self.keep_edges && inc.remember_top_level_evaluations {
                // Remember the top level evaluation of the build invocation for post-build
                // consumption.
                inc.latest_top_level_evaluations
                    .extend(roots.iter().cloned());
            }
            // Mark for removal any nodes from the previous evaluation that were still inflight
            // or were rewound but did not complete successfully. When the invalidator runs, it
            // will delete the reverse transitive closure.
            inc.values_to_delete
                .extend(self.progress_receiver.get_and_clear_inflight_keys());
            inc.values_to_delete.extend(
                self.progress_receiver
                    .get_and_clear_unsuccessfully_rewound_keys(),
            );
            // The RecordingDifferencer implementation is not quite working as it should be at
            // this point. It clears the internal data structures after getDiff is called and will
            // not return diffs for historical versions. This makes the following code sensitive
            // to interrupts. Ideally we would simply not update lastGraphVersion if an interrupt
            // occurs.
            let diff = inc
                .differencer
                .get_diff(inc.last_graph_version.map(Version::from), graph_version);
            if !diff.is_empty()
                || !inc.values_to_inject.is_empty()
                || !inc.values_to_delete.is_empty()
            {
                for (k, d) in diff.changed_keys_with_new_values() {
                    inc.values_to_inject.insert(k.clone(), d.clone());
                }
                inc.values_to_dirty
                    .extend(diff.changed_keys_without_new_values().iter().cloned());
                self.prune_injected_values(inc);
                let inject_keys: Vec<SkyKey> = inc.values_to_inject.keys().cloned().collect();
                inc.values_to_dirty.extend(inject_keys);

                // Java's invalidators wait for their visitor (`awaitQuiescence`), which throws
                // `InterruptedException` for a pending interrupt; `injectValues` is then not
                // reached and the values to inject are kept for the next evaluation. The
                // evaluator's flag is the mirror of the calling thread's interrupt
                // ([`Evaluator::interrupt`]), so a flag set before the invalidation is the
                // thread's pending interrupt, and one set during it reaches the thread through
                // `invalidating_thread`.
                // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:481 AbstractInMemoryMemoizingEvaluator.performInvalidation
                let invalidated = {
                    *self.invalidating_thread.lock() = Some(ThreadInterrupt::current());
                    struct Clear<'a>(&'a Mutex<Option<ThreadInterrupt>>);
                    impl Drop for Clear<'_> {
                        fn drop(&mut self) {
                            *self.0.lock() = None;
                        }
                    }
                    let _clear = Clear(&self.invalidating_thread);
                    if self.interrupted.load(Ordering::SeqCst) {
                        blaze_shell::thread_interrupt::interrupt_current();
                    }
                    self.perform_invalidation(inc)
                };
                if invalidated.is_err() || self.interrupted.load(Ordering::SeqCst) {
                    return Err(Interrupted);
                }
                self.inject_values(inc, graph_version);
            }
        }
        // Java has no interrupt check between here and `ParallelEvaluator.eval`: when every root
        // is done (or a cached error stops a no-keep-going evaluation) the result is returned
        // even with an interrupt pending; otherwise the evaluation sees the interrupt
        // (`wait_for_completion_and_construct_result`).
        // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:156 AbstractInMemoryMemoizingEvaluator.evaluate
        let _c = Profiler::instance().profile(ProfilerTask::INFO, "ParallelEvaluator.eval");
        // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:641 ParallelEvaluator.eval
        let run = Run::new(self, ctx, graph_version);
        run.eval(roots)
    }

    /// Removes entries in `values_to_inject` whose values are equal to the present values in the
    /// graph.
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:432 AbstractInMemoryMemoizingEvaluator.pruneInjectedValues
    fn prune_injected_values(&self, inc: &mut IncrementalState) {
        let mut to_remove: Vec<SkyKey> = vec![];
        for (key, delta) in &inc.values_to_inject {
            let new_value = &delta.new_value;
            let Some(prev_entry) = self.graph.get_if_present(key) else {
                continue;
            };
            let state = prev_entry.lock();
            if !state.entry.is_done() {
                continue;
            }
            // PORT: max transitive source versions are not ported; both are null.
            let new_mtsv = delta.new_max_transitive_source_version;
            let old_mtsv = state.entry.get_max_transitive_source_version();
            if self.keep_edges {
                if !state.entry.has_at_least_one_dep() {
                    // Java: newValue.equals(prevEntry.getValue()). PORT: SkyValue equality is the
                    // key's (Key::values_equal, docs/decisions.md D10).
                    let equal = state
                        .entry
                        .get_value()
                        .is_some_and(|prev| key.argument().dyn_values_equal(&prev, new_value));
                    if equal
                        && !inc.values_to_dirty.contains(key)
                        && !inc.values_to_delete.contains(key)
                        && new_mtsv == old_mtsv
                    {
                        to_remove.push(key.clone());
                    }
                } else {
                    // Rare situation of an injected dep that depends on another node. Usually the
                    // dep is the error transience node. When working with external repositories,
                    // it can also be an external workspace file. Don't bother injecting it, just
                    // invalidate it. We'll wastefully evaluate the node freshly during
                    // evaluation, but this happens very rarely.
                    inc.values_to_dirty.insert(key.clone());
                    to_remove.push(key.clone());
                }
            } else {
                // No incrementality. Just delete the old value from the graph. The new value is
                // about to be injected.
                drop(state);
                self.graph.remove(key);
            }
        }
        for key in to_remove {
            inc.values_to_inject.shift_remove(&key);
        }
    }

    /// Injects values in `values_to_inject` into the graph.
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:468 AbstractInMemoryMemoizingEvaluator.injectValues
    fn inject_values(&self, inc: &mut IncrementalState, version: Version) {
        if inc.values_to_inject.is_empty() {
            return;
        }
        self.inject_values_into_graph(&inc.values_to_inject, version);
        // Start with a new map to avoid bloat since clear() does not downsize the map.
        inc.values_to_inject = IndexMap::new();
    }

    // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:599 ParallelEvaluator.injectValues
    fn inject_values_into_graph(&self, injection_map: &IndexMap<SkyKey, Delta>, version: Version) {
        let prev_node_entries = self.graph.create_if_absent_batch(injection_map.keys());
        for ((key, delta), node) in injection_map.iter().zip(prev_node_entries) {
            let value = delta.new_value.clone();
            {
                let mut state = node.lock();
                let prev_entry = &mut state.entry;
                let new_state = prev_entry.add_reverse_dep_and_check_if_done(None);
                check_state!(
                    new_state != DependencyState::AlreadyEvaluating,
                    "{:?} {:?}",
                    key,
                    prev_entry
                );
                if prev_entry.is_dirty() {
                    // Get the node in the state where it is able to accept a value.
                    check_state!(
                        new_state == DependencyState::NeedsScheduling,
                        "{:?} {:?}",
                        key,
                        prev_entry
                    );
                    // If there was a node in the graph before, check that the previous node has
                    // no dependencies. Overwriting a value with deps with an injected value
                    // (which is by definition deps-free) needs a little additional bookkeeping
                    // (removing reverse deps from the dependencies), but more importantly it's
                    // something that we want to avoid, because it indicates confusion of input
                    // values and derived values.
                    check_state!(
                        prev_entry.no_deps_last_build(),
                        "existing entry for {:?} has deps: {:?}",
                        key,
                        prev_entry
                    );
                }
                prev_entry.mark_rebuilding();
                let max_transitive_source_version = delta.new_max_transitive_source_version;
                prev_entry.set_value(
                    ValueWithMetadata::normal(
                        Some(value),
                        None,
                        crate::value_with_metadata::no_events(),
                    ),
                    version,
                    max_transitive_source_version,
                );
                state.refresh_snapshot();
                state.set_outcome_from_snapshot();
            }
            // Now that this key's injected value is set, it is no longer dirty.
            self.progress_receiver.injected(key);
        }
    }

    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:480 AbstractInMemoryMemoizingEvaluator.performInvalidation
    fn perform_invalidation(
        &self,
        inc: &mut IncrementalState,
    ) -> Result<(), blaze_shell::InterruptedException> {
        let values_to_delete = std::mem::take(&mut inc.values_to_delete);
        EagerInvalidator::delete(
            &self.graph,
            values_to_delete,
            &self.progress_receiver,
            &mut inc.deleter_state,
            self.keep_edges,
        )?;
        // Note that clearing the valuesToDelete would not do an internal resizing. Therefore, if
        // any build has a large set of dirty values, subsequent operations (even clearing) will
        // be slower. Instead, just start afresh with a new LinkedHashSet.
        let values_to_dirty = std::mem::take(&mut inc.values_to_dirty);
        EagerInvalidator::invalidate(
            &self.graph,
            values_to_dirty,
            &self.progress_receiver,
            &mut inc.invalidator_state,
        )
    }

    /// Marks for deletion, at the start of the next evaluation, every node for which `predicate`
    /// is true (it gets the key and the node's value; `None` for a node in error without a
    /// value) and every node that is not done, with their reverse transitive closure.
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:212 AbstractInMemoryMemoizingEvaluator.delete
    pub fn delete(&self, delete_predicate: impl Fn(&SkyKey, Option<&SkyValue>) -> bool) {
        let mut to_delete: Vec<SkyKey> = vec![];
        self.graph.parallel_for_each(|key, node| {
            let state = node.lock();
            // Java: e.isDirty() || deletePredicate.test(e.getKey(), e.getValue()).
            if state.entry.is_dirty() || delete_predicate(key, state.entry.get_value().as_ref()) {
                to_delete.push(key.clone());
            }
        });
        self.incremental.lock().values_to_delete.extend(to_delete);
    }

    /// For test harnesses only: marks for deletion, at the start of the next evaluation, only the
    /// nodes for which `predicate` is true, with their reverse transitive closure. The predicate
    /// gets the key and the node's value: `None` for a node that is not done (Java's `getValue`
    /// asks for a done node) or in error without a value.
    ///
    /// PORT: Blaze only. A harness keeps nodes of its own that Java does not have and drops them
    /// at the end of each command (the analysis harness's `RULE_CONTEXT_FOR_TESTING`; Java builds
    /// the rule context outside Skyframe, BuildViewForTesting.java:318-347). [`Evaluator::delete`]
    /// would also delete every dirty node (Java's `e.isDirty() || ...`,
    /// AbstractInMemoryMemoizingEvaluator.java:219), so a node Java keeps dirty, and change-prunes
    /// at its next evaluation, would be built again from scratch with a new version. `delete`
    /// stays Java's for every product caller. Compiled only for this crate's tests and with the
    /// `testing` feature, which only test harnesses turn on.
    #[cfg(any(test, feature = "testing"))]
    pub fn delete_matching_for_testing(
        &self,
        predicate: impl Fn(&SkyKey, Option<&SkyValue>) -> bool,
    ) {
        let mut to_delete: Vec<SkyKey> = vec![];
        self.graph.parallel_for_each(|key, node| {
            let state = node.lock();
            let value = if state.entry.is_done() {
                state.entry.get_value()
            } else {
                None
            };
            if predicate(key, value.as_ref()) {
                to_delete.push(key.clone());
            }
        });
        self.incremental.lock().values_to_delete.extend(to_delete);
    }

    /// The changes recorded since the last evaluation started, taken from the differencer: the
    /// keys marked changed ([`Evaluator::invalidate`], `invalidate_transient_errors`) and the
    /// injected keys with their new values ([`Evaluator::inject`]). As Java's `getDiff`, it
    /// consumes them: the differencer is empty afterwards, and the next evaluation applies only
    /// what is recorded after this call.
    ///
    /// Java's test helper reads `getDifferencerForTesting().getDiff(null, ...)`, which returns an
    /// `ImmutableDiff`: the list of invalidated keys (`changedKeysWithoutNewValues`) and the map of
    /// injected keys to their `Delta` (`changedKeysWithNewValues`); the differencer clears itself
    /// in that call. This returns the same two parts, each delta reduced to its new value.
    ///
    /// PORT: Java hands out the executor's differencer; this testing seam returns its diff
    /// instead, so the crate's `Delta` stays private. Compiled only for this crate's tests and
    /// with the `testing` feature, which only test harnesses turn on.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:239 SequencedSkyframeExecutor.getDifferencerForTesting
    // Java: com/google/devtools/build/skyframe/SequencedRecordingDifferencer.java:41 SequencedRecordingDifferencer.getDiff
    #[cfg(any(test, feature = "testing"))]
    pub fn get_recorded_diff_for_testing(&self) -> (Vec<SkyKey>, IndexMap<SkyKey, SkyValue>) {
        let diff = self
            .incremental
            .lock()
            .differencer
            .get_diff(None, Version::minimal());
        let invalidated = diff.changed_keys_without_new_values().to_vec();
        let injected = diff
            .changed_keys_with_new_values()
            .iter()
            .map(|(key, delta)| (key.clone(), delta.new_value.clone()))
            .collect();
        (invalidated, injected)
    }

    /// Whether an evaluation has run on this graph (Java's `lastGraphVersion != null`).
    ///
    /// PORT: Java's evaluator lives with the server, so `deleteDirty` always finds one; a Blaze
    /// executor's new graph may have none yet (a command that failed before evaluating).
    pub fn has_evaluated(&self) -> bool {
        self.incremental.lock().last_graph_version.is_some()
    }

    /// Marks for deletion, at the start of the next evaluation, the dirty nodes that were not
    /// evaluated since they were dirtied and whose version is at most the last graph version
    /// minus `version_age_limit`.
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:243 AbstractInMemoryMemoizingEvaluator.deleteDirty
    pub fn delete_dirty(&self, version_age_limit: i64) {
        check_argument!(version_age_limit >= 0, "{}", version_age_limit);
        let mut inc = self.incremental.lock();
        let last = check_not_null!(inc.last_graph_version);
        let threshold: Version = IntVersion::of(last.get_val() - version_age_limit).into();
        let to_delete: Vec<SkyKey> = self
            .progress_receiver
            .get_unenqueued_dirty_keys()
            .into_iter()
            .filter(|sky_key| {
                let node = check_not_null!(self.graph.get_if_present(sky_key), "{:?}", sky_key);
                let state = node.lock();
                check_state!(state.entry.is_dirty(), "{:?}", sky_key);
                state.entry.get_version().at_most(&threshold)
            })
            .collect();
        inc.values_to_delete.extend(to_delete);
    }

    /// Marks `keys` changed: at the start of the next evaluation they and their reverse
    /// transitive closure are dirtied. Java: `RecordingDifferencer.invalidate`.
    // Java: com/google/devtools/build/skyframe/SequencedRecordingDifferencer.java:48 SequencedRecordingDifferencer.invalidate
    pub fn invalidate(&self, keys: impl IntoIterator<Item = SkyKey>) {
        self.incremental.lock().differencer.invalidate(keys);
    }

    /// The values of every node: done values and the last built values of dirty nodes.
    ///
    /// PORT: without the nodes that have no value (see [`Evaluator::get_values_or_null`], Java's
    /// map, which its callers are to move to).
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:258 AbstractInMemoryMemoizingEvaluator.getValues
    pub fn get_values(&self) -> HashMap<SkyKey, SkyValue> {
        self.graph.get_values().into_iter().collect()
    }

    /// Java's `getValues()`: every node of the graph with its done value or the last built
    /// value of a dirty node, and `None` for a node that has none (an error without a value, a
    /// node in flight or never evaluated), whose key Java's map holds with a null value.
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:258 AbstractInMemoryMemoizingEvaluator.getValues
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:248 InMemoryGraphImpl.getValues
    pub fn get_values_or_null(&self) -> HashMap<SkyKey, Option<SkyValue>> {
        self.graph.get_values_or_null().into_iter().collect()
    }

    /// `getInMemoryGraph().parallelForEach(e -> { if (!e.isDone()) return; if (f(e)) graph
    /// .remove(e.getKey()); })`: calls `f` with the key and value (`None` for an error without a
    /// value) of every done node and removes
    /// the node from the graph when `f` returns true, without touching its edges (as
    /// `SkyframeExecutor.discardPreExecutionCache`, whose only caller this is: a removed node's
    /// reverse dependencies still name it, and the next evaluation's deletions clean up).
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:266 InMemoryGraphImpl.parallelForEach
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:103 InMemoryGraphImpl.remove
    pub fn for_each_done_node_removing(
        &self,
        mut f: impl FnMut(&SkyKey, Option<&SkyValue>) -> bool,
    ) {
        let mut to_remove: Vec<SkyKey> = Vec::new();
        self.graph.parallel_for_each(|key, node| {
            let value = {
                let state = node.lock();
                if !state.entry.is_done() {
                    return;
                }
                state.entry.get_value()
            };
            if f(key, value.as_ref()) {
                to_remove.push(key.clone());
            }
        });
        for key in to_remove {
            self.graph.remove(&key);
        }
    }

    /// The values of the done nodes.
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:263 AbstractInMemoryMemoizingEvaluator.getDoneValues
    pub fn get_done_values(&self) -> HashMap<SkyKey, SkyValue> {
        self.graph.get_done_values().into_iter().collect()
    }

    /// Returns the value of a done node (also one that has an error with a value).
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:272 AbstractInMemoryMemoizingEvaluator.getExistingValue
    pub fn get_existing_value(&self, key: &SkyKey) -> Option<SkyValue> {
        self.committed_entry(key).and_then(|e| e.value.clone())
    }

    /// `getInMemoryGraph().getIfPresent(key).toValue()`: the value of a done node, or the last
    /// built value of a dirty one (for the diff checkers that compare with the file system).
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryNodeEntry.java:137 AbstractInMemoryNodeEntry.toValue
    pub fn get_node_value_for_diff(&self, key: &SkyKey) -> Option<SkyValue> {
        self.graph
            .get_if_present(key)
            .and_then(|n| n.lock().entry.to_value())
    }

    /// The node of `key` in the graph, in whatever state it is (done, dirty, evaluating), or
    /// `None` when the graph has no node for `key`. Reading it adds no edge to the graph.
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:288 AbstractInMemoryMemoizingEvaluator.getExistingEntryAtCurrentlyEvaluatingVersion
    pub fn get_existing_entry_at_currently_evaluating_version(
        &self,
        key: &SkyKey,
    ) -> Option<ExistingEntry> {
        self.graph
            .get_if_present(key)
            .map(|node| ExistingEntry { node })
    }

    /// The keys of every node in the graph (Java `getInMemoryGraph().parallelForEach(entry ->
    /// entry.getKey())`).
    pub fn get_all_keys(&self) -> Vec<SkyKey> {
        self.graph
            .get_all_node_entries()
            .into_iter()
            .map(|(k, _)| k)
            .collect()
    }

    /// `getInMemoryGraph().getIfPresent(key).getLifecycleState()`, `None` when the graph has no
    /// node for `key`.
    // Java: com/google/devtools/build/skyframe/NodeEntry.java:484 NodeEntry.getLifecycleState
    pub fn get_lifecycle_state_for_testing(
        &self,
        key: &SkyKey,
    ) -> Option<crate::node_entry::LifecycleState> {
        self.graph
            .get_if_present(key)
            .map(|n| n.lock().entry.get_lifecycle_state())
    }

    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:281 AbstractInMemoryMemoizingEvaluator.getExistingErrorForTesting
    pub fn get_existing_error_for_testing(&self, key: &SkyKey) -> Option<ErrorInfo> {
        self.committed_entry(key)
            .and_then(|e| e.error.as_deref().cloned())
    }

    /// All keys in the graph, done or not.
    // Java: com/google/devtools/build/skyframe/WalkableGraph.java:106 WalkableGraph.getAllKeysForTesting
    pub fn get_all_keys_for_testing(&self) -> Vec<SkyKey> {
        self.graph
            .get_all_node_entries()
            .into_iter()
            .map(|(k, _)| k)
            .collect()
    }

    /// Every node of the graph for tests (Java `getInMemoryGraph().getAllNodeEntries()`), with
    /// whether it is done, its value when done (`None` for an error) and its version (the
    /// version at which its value last changed). The graph's locks are not held while `f` runs.
    // Java: com/google/devtools/build/skyframe/InMemoryGraph.java:84 InMemoryGraph.getAllNodeEntries
    // Java: com/google/devtools/build/skyframe/NodeEntry.java:140 NodeEntry.isDone
    // Java: com/google/devtools/build/skyframe/NodeEntry.java:230 NodeEntry.getValue
    // Java: com/google/devtools/build/skyframe/NodeEntry.java:462 NodeEntry.getVersion
    pub fn for_each_node_entry_for_testing(
        &self,
        mut f: impl FnMut(&SkyKey, bool, Option<SkyValue>, Version),
    ) {
        for (key, node) in self.graph.get_all_node_entries() {
            let (done, value, version) = {
                let node = node.lock();
                let done = node.entry.is_done();
                let value = if done { node.entry.get_value() } else { None };
                (done, value, node.entry.get_version())
            };
            f(&key, done, value, version);
        }
    }

    /// Done values of all committed nodes whose function name equals `function`, avoiding
    /// cloning unrelated keys from the graph.
    pub fn get_done_values_of_function(
        &self,
        function: SkyFunctionName,
    ) -> Vec<(SkyKey, SkyValue)> {
        self.graph.get_done_values_of_function(function)
    }

    /// Visits every committed done node that has a value without cloning keys or performing
    /// per-key shard lookups. The callback must not re-enter the graph.
    pub fn for_each_done_value(&self, f: impl FnMut(&SkyKey, &SkyValue)) {
        self.graph.for_each_done_value(f);
    }

    /// Injects a value: at the start of the next evaluation the node for `key` gets `value` and
    /// the nodes that depend on it are dirtied, unless the value equals the node's
    /// ([`Key::values_equal`]). Java: `Injectable.inject` on the evaluator's differencer.
    // Java: com/google/devtools/build/skyframe/SequencedRecordingDifferencer.java:58 SequencedRecordingDifferencer.inject
    pub fn inject<K: Key>(&self, key: K, value: K::Value) {
        self.inject_dyn(SkyKey::new(key), Arc::new(value));
    }

    /// Untyped [`Evaluator::inject`].
    pub fn inject_dyn(&self, key: SkyKey, value: SkyValue) {
        self.incremental
            .lock()
            .differencer
            .inject(key, Delta::just_new(value));
    }

    /// Re-evaluates, on the next `evaluate`, every node whose error was transient, and their
    /// dependents. Bazel does this at the start of every command.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:475 SequencedSkyframeExecutor.invalidateTransientErrors
    // Java: com/google/devtools/build/skyframe/RecordingDifferencer.java:33 RecordingDifferencer.invalidateTransientErrors
    pub fn invalidate_transient_errors(&self) {
        self.incremental
            .lock()
            .differencer
            .invalidate_transient_errors();
    }

    /// The snapshot or this evaluation's outcome of `key`.
    pub(crate) fn done_entry(&self, key: &SkyKey) -> Option<Arc<DoneEntry>> {
        self.graph.get_if_present(key).and_then(|n| n.done_entry())
    }

    /// Java: `evaluatorContext.getGraphInconsistencyReceiver()`.
    pub(crate) fn graph_inconsistency_receiver(&self) -> &dyn GraphInconsistencyReceiver {
        &*self.graph_inconsistency_receiver
    }

    /// The entry of `key` if it is done in the graph (Java `NodeEntry.isDone()`).
    pub(crate) fn committed_entry(&self, key: &SkyKey) -> Option<Arc<DoneEntry>> {
        self.graph.get_if_present(key).and_then(|n| n.snapshot())
    }

    pub(crate) fn node(&self, key: &SkyKey) -> Option<NodeRef> {
        self.graph.get_if_present(key)
    }

    /// Test hook: with [`Evaluator::deterministic_for_testing`], the reverse deps that `setValue`
    /// and `markClean` return are in alphabetical order, as Java tests get them from
    /// `DeterministicHelper.DeterministicNodeEntry`.
    // Java: src/test/java/com/google/devtools/build/skyframe/DeterministicHelper.java:146 DeterministicNodeEntry.setValue
    #[cfg(test)]
    pub(crate) fn deterministic_rdeps(&self, rdeps: IndexSet<SkyKey>) -> IndexSet<SkyKey> {
        if !self.deterministic_for_testing.load(Ordering::SeqCst) {
            return rdeps;
        }
        // Java: DeterministicHelper.ALPHABETICAL_SKYKEY_COMPARATOR
        let mut rdeps = rdeps;
        rdeps.sort_by(|a, b| {
            (format!("{:?}", a.argument()), a.function_name().0)
                .cmp(&(format!("{:?}", b.argument()), b.function_name().0))
        });
        rdeps
    }

    /// Test hook: [`Evaluator::deterministic_rdeps`] for `markClean`.
    // Java: src/test/java/com/google/devtools/build/skyframe/DeterministicHelper.java:155 DeterministicNodeEntry.markClean
    #[cfg(test)]
    pub(crate) fn deterministic_mark_clean(
        &self,
        r: crate::node_entry::NodeValueAndRdepsToSignal,
    ) -> crate::node_entry::NodeValueAndRdepsToSignal {
        crate::node_entry::NodeValueAndRdepsToSignal::new(
            r.get_value().clone(),
            self.deterministic_rdeps(r.get_rdeps_to_signal().clone()),
        )
    }

    fn is_done(&self, key: &SkyKey) -> bool {
        self.committed_entry(key).is_some()
    }

    /// Whether `key`'s function runs in the restartable mode ([`EvaluatorBuilder::restartable`]).
    ///
    /// PORT: no Java counterpart (the mode flag, deleted in stage 7).
    pub(crate) fn is_restartable(&self, key: &SkyKey) -> bool {
        !self.restartable.is_empty() && self.restartable.contains(&key.function_name())
    }

    /// Reserves `n` threads regardless of the cap (threads the engine cannot do without).
    fn force_reserve_threads(&self, n: usize) {
        self.threads.force_reserve(n);
    }

    fn release_threads(&self, n: usize) {
        self.threads.release(n);
    }

    /// Whether the thread computing `key` is blocked in a dependency wait now (see
    /// `WaitGraph::blocked_in_dep_wait`).
    #[cfg(test)]
    pub(crate) fn blocked_in_dep_wait_for_testing(&self, key: &SkyKey) -> bool {
        let w = self.waits.lock();
        w.key_owners
            .get(key)
            .is_some_and(|&(owner, _)| w.blocked_in_dep_wait(owner))
    }

    /// The thread the wait graph's index names as computing `key`.
    #[cfg(test)]
    pub(crate) fn key_owner_for_testing(&self, key: &SkyKey) -> Option<ThreadId> {
        self.waits
            .lock()
            .key_owners
            .get(key)
            .map(|&(owner, _)| owner)
    }

    fn unregister_thread(&self) {
        let mut w = self.waits.lock();
        let id = std::thread::current().id();
        if let Some(stack) = w.stacks.remove(&id) {
            for k in stack {
                // Only this thread's own entry (review O-1 of 2026-12-12).
                if w.key_owners.get(&k).is_some_and(|&(owner, _)| owner == id) {
                    w.key_owners.remove(&k);
                }
            }
        }
        w.waiting.remove(&id);
    }

    /// Records the current thread as running a function until the guard is dropped.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:446 AbstractQueueVisitor.addJob
    fn add_job(&self) -> JobGuard<'_> {
        let id = std::thread::current().id();
        self.jobs
            .lock()
            .entry(id)
            .or_insert_with(|| (ThreadInterrupt::current(), 0))
            .1 += 1;
        JobGuard { ev: self, id }
    }

    /// Interrupts every thread that runs a function, except the current one. With
    /// `skip_dep_waits` (the stop of a failed evaluation, `Run::stop_in_flight_jobs`, which passes
    /// its run's `parked_frames`), a thread blocked in a dependency wait, or whose stack is parked
    /// as a frame ([`ParkedFrame`]: the state-1 park of `park_for_outcomes`, the wait for a parked
    /// owner, the return to an inline parent by resume), is left alone.
    ///
    /// PORT: a function blocked in a dependency wait is, in Java, a function that has returned
    /// null for that dep and is not running (blocking engine until stage 7; see `Run::wait_for`
    /// on the frame that goes on after the stop). Java's stop interrupts its workers, which run
    /// no such function, so nothing reaches it; the frame then ends as Java's run did, by its
    /// null return, and counts as a parent in error bubbling (ParallelEvaluator.java:290-345). An
    /// external interrupt (`Evaluator::interrupt`) still interrupts every thread: its waits then
    /// end the run with `Interrupted`, as today. No interrupt is cleared here; the skipped thread
    /// was never interrupted. A parked stack runs no function either: its top frame's function
    /// waits for an outcome or has returned, as Java's run that returned null for the dep, or
    /// whose node was committed, before its parent's re-run was enqueued
    /// (ParallelEvaluatorContext.java:120-127). Not covered: a thread interrupted for the frame
    /// on top keeps the interrupt when that frame returns to its requester on the same thread;
    /// the requester's code may read it.
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:643 AbstractQueueVisitor.interruptInFlightTasks
    fn interrupt_in_flight_tasks(&self, skip_dep_waits: Option<&Mutex<HashSet<ThreadId>>>) {
        let this_thread = std::thread::current().id();
        let mut threads: Vec<(ThreadId, ThreadInterrupt)> = self
            .jobs
            .lock()
            .iter()
            .filter(|(id, _)| **id != this_thread)
            .map(|(id, (thread, _))| (*id, thread.clone()))
            .collect();
        if let Some(parked_frames) = skip_dep_waits {
            {
                let w = self.waits.lock();
                threads.retain(|(id, _)| !w.blocked_in_dep_wait(*id));
            }
            // Taken alone, after `waits` is released.
            let parked = parked_frames.lock();
            threads.retain(|(id, _)| !parked.contains(id));
        }
        let threads: Vec<ThreadInterrupt> = threads.into_iter().map(|(_, t)| t).collect();
        // Outside the lock: an interrupt runs the thread's listeners.
        for thread in threads {
            thread.interrupt();
        }
    }
}

/// Removes a job recorded by [`Evaluator::add_job`].
struct JobGuard<'e> {
    ev: &'e Evaluator,
    id: ThreadId,
}

impl Drop for JobGuard<'_> {
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:450 AbstractQueueVisitor.removeJob
    fn drop(&mut self) {
        let mut jobs = self.ev.jobs.lock();
        if let Some(entry) = jobs.get_mut(&self.id) {
            entry.1 -= 1;
            if entry.1 == 0 {
                jobs.remove(&self.id);
            }
        }
    }
}

/// How often the thread that called [`Evaluator::evaluate`] checks the interrupt flag that
/// [`Evaluator::interrupt_flag`] hands out while the evaluation runs.
///
/// PORT: Java's evaluating thread waits in `awaitQuiescence` and is woken by its own
/// `Thread.interrupt()`; the flag here is a plain `AtomicBool` that a signal handler may set, so
/// the waiting thread polls it.
pub const IN_FLIGHT_INTERRUPT_POLL: Duration = Duration::from_millis(20);

/// Test hook: a thread woken from waiting on a node of this function sleeps this long before it
/// takes its pool slot back (the stall gate's quiescence must not take it for parked).
#[cfg(test)]
pub(crate) static WAKE_DELAY_FOR_TESTING: Mutex<Option<(SkyFunctionName, Duration)>> =
    Mutex::new(None);

/// Test hook: the stall gate's watchdog (ten minutes otherwise), so that a test's timeout
/// shows the activity of a hung evaluation.
#[cfg(test)]
pub(crate) static WATCHDOG_FOR_TESTING: Mutex<Option<Duration>> = Mutex::new(None);

/// Test hook: the activity of each evaluation with a stall gate after its last transition (see
/// [`Activity`]), keyed by the run's address; removed when the run's roots are evaluated.
#[cfg(test)]
pub(crate) static ACTIVITY_FOR_TESTING: Mutex<std::collections::BTreeMap<usize, String>> =
    Mutex::new(std::collections::BTreeMap::new());

#[cfg(test)]
fn wake_delay_for_testing(key: &SkyKey) -> Option<Duration> {
    let hook = *WAKE_DELAY_FOR_TESTING.lock();
    hook.filter(|(function, _)| key.function_name() == *function)
        .map(|(_, delay)| delay)
}

/// The keys of a batch handed to tasks ([`Run::eval_batch`]): one slot each, taken by the one
/// thread that evaluates it (a task, or the requester).
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7).
struct Batch {
    /// The requester's `eval_one`, its lifetime erased for the executor's `'static` tasks.
    /// SAFETY: it is called only by the thread that took a slot, and the requester's frame,
    /// which owns it, does not return (nor unwind past it) before every slot is taken and
    /// finished (`BatchGuard`); a task that finds its slot taken does not touch it.
    eval_one: *const (dyn Fn(usize) -> Requested + Sync + 'static),
    /// The key index of each slot.
    indices: Vec<usize>,
    taken: Vec<AtomicBool>,
    results: Vec<Mutex<Option<Requested>>>,
    /// The slots not finished: the requester's join count (`Parked::Join`).
    remaining: Arc<AtomicUsize>,
    mu: Mutex<()>,
    cv: Condvar,
    /// The first panic of a slot's evaluation, rethrown by the requester.
    panic: Mutex<Option<Box<dyn Any + Send>>>,
    /// The slots whose task was dropped before it finished them (the executor refused the
    /// task, the visitor let it die unrun, or it failed between taking its slot and running
    /// it), each with whether the task had taken it: the requester takes them over.
    dropped: Mutex<Vec<(usize, bool)>>,
    /// Whether the executor holds the task of a slot until the go-ahead: the requester's park
    /// then asks for a root task ([`Run::park_as`]).
    stalled_slots: AtomicBool,
    #[cfg(test)]
    completion_delay: Option<Duration>,
}

// SAFETY: `eval_one` is `Sync` and called only within the bounds of its note.
unsafe impl Send for Batch {}
unsafe impl Sync for Batch {}

impl Batch {
    /// Takes `slot` for the calling thread; false if another thread took it.
    fn take(&self, slot: usize) -> bool {
        !self.taken[slot].swap(true, Ordering::SeqCst)
    }

    /// Evaluates the key of `slot`, which the calling thread took.
    fn run_slot(&self, slot: usize) {
        let index = self.indices[slot];
        // SAFETY: see `eval_one`.
        let eval_one = unsafe { &*self.eval_one };
        match catch_unwind(AssertUnwindSafe(|| eval_one(index))) {
            Ok(r) => *self.results[slot].lock() = Some(r),
            Err(p) => {
                self.panic.lock().get_or_insert(p);
            }
        }
        self.finish_slot();
    }

    /// The task of `slot` was dropped without finishing it (`taken`: it had taken the slot):
    /// the requester finishes the slot ([`BatchGuard::join`]) without evaluating its key.
    fn slot_task_dropped(&self, slot: usize, taken: bool) {
        self.dropped.lock().push((slot, taken));
        let _g = self.mu.lock();
        self.cv.notify_all();
    }

    /// Whether a slot's task was dropped and the requester has not taken the slot over yet.
    fn has_dropped(&self) -> bool {
        !self.dropped.lock().is_empty()
    }

    /// Whether the task of `slot` was dropped and the requester has not finished the slot yet.
    fn was_dropped(&self, slot: usize) -> bool {
        self.dropped.lock().iter().any(|&(s, _)| s == slot)
    }

    /// Finishes `slot`, which the calling thread took, without evaluating its key: the key reads
    /// as aborted, the entry an evaluation gets when no new evaluation may start.
    ///
    /// Java: nobody evaluates the key of a task the visitor refused or let die. A refused task
    /// is the visitor's error (AbstractQueueVisitor.java:332-339, :382-396), a task started once
    /// the visitor blocks new actions returns without running (:429-433), and the parent, never
    /// signalled, is not run again; the evaluating thread's wait throws the error (:586).
    /// PORT: Blaze's requester is a blocked frame that must return, so the slot gets the
    /// aborted entry (as `Run::compute_claimed_now` gives once evaluations are prevented).
    fn abort_slot(&self, slot: usize) {
        *self.results[slot].lock() = Some(Requested {
            entry: Arc::new(DoneEntry::undone(DoneKind::Aborted)),
            was_done: false,
        });
        self.finish_slot();
    }

    /// A taken slot is finished: the last one wakes the requester.
    fn finish_slot(&self) {
        if self.remaining.fetch_sub(1, Ordering::SeqCst) == 1 {
            #[cfg(test)]
            if let Some(delay) = self.completion_delay {
                std::thread::sleep(delay);
            }
            let _g = self.mu.lock();
            self.cv.notify_all();
        }
    }
}

/// The requester's side of a [`Batch`]: it waits for the batch's slots, also on unwind, after
/// taking the ones no thread took (finished without evaluating them).
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7).
struct BatchGuard<'a, 'e> {
    run: &'a Run<'e>,
    batch: &'a Arc<Batch>,
}

impl BatchGuard<'_, '_> {
    fn wait(&self) {
        // On unwind: the slots no thread took are finished here, unevaluated.
        for slot in 0..self.batch.taken.len() {
            if self.batch.take(slot) {
                self.batch.finish_slot();
            }
        }
        self.join();
    }

    /// Waits until every slot is finished. The slots left to tasks of another pool are
    /// evaluated there; a slot whose task was dropped before it finished the slot
    /// ([`SlotTask`]) is finished here, its key not evaluated ([`Batch::abort_slot`]).
    fn join(&self) {
        loop {
            let dropped = std::mem::take(&mut *self.batch.dropped.lock());
            for (slot, taken) in dropped {
                if taken || self.batch.take(slot) {
                    self.batch.abort_slot(slot);
                }
            }
            if self.batch.remaining.load(Ordering::SeqCst) == 0 {
                return;
            }
            // With a slot's task held until the go-ahead, this park asks for a root task, as a
            // park at the gate does (review of 58a, P14-1).
            let token = self.run.park_as(
                Parked::Batch(self.batch.clone()),
                self.batch.stalled_slots.load(Ordering::SeqCst),
            );
            managed_block(false, || {
                let mut g = self.batch.mu.lock();
                while self.batch.remaining.load(Ordering::SeqCst) > 0 && !self.batch.has_dropped() {
                    self.batch.cv.wait(&mut g);
                }
            });
            self.run.unpark(token);
        }
    }
}

/// A task's hold on one slot of a [`Batch`]: dropped before it finished the slot (the task was
/// dropped unrun, or failed between taking the slot and running it), it hands the slot back to
/// the requester, whose join would otherwise wait for it forever (engine re-check 2 of
/// 2026-12-13, N3).
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7). Java's parent waits on no
/// task: a child's task the executor refuses or lets die leaves the parent unsignalled and the
/// evaluation ends with the visitor's error (AbstractQueueVisitor.java:332-339).
struct SlotTask {
    batch: Arc<Batch>,
    slot: usize,
    /// The task holds the slot (taken by it, or handed to it taken).
    taken: bool,
    /// Nothing is left to hand back: the slot is finished, or another thread took it.
    done: bool,
}

impl SlotTask {
    fn new(batch: Arc<Batch>, slot: usize, taken: bool) -> SlotTask {
        SlotTask {
            batch,
            slot,
            taken,
            done: false,
        }
    }

    /// Takes the slot unless the task holds it already; false if another thread took it.
    fn take(&mut self) -> bool {
        if !self.taken {
            if !self.batch.take(self.slot) {
                self.done = true;
                return false;
            }
            self.taken = true;
        }
        true
    }

    /// Evaluates the slot, which this task holds; `run_slot` finishes it whatever its
    /// evaluation does.
    fn run(mut self) {
        debug_assert!(self.taken);
        self.done = true;
        self.batch.run_slot(self.slot);
    }
}

impl Drop for SlotTask {
    fn drop(&mut self) {
        if !self.done {
            self.batch.slot_task_dropped(self.slot, self.taken);
        }
    }
}

impl Drop for BatchGuard<'_, '_> {
    fn drop(&mut self) {
        // After `wait` it returns at once.
        self.wait();
    }
}

/// A claimed key handed to a task of its own pool, and its requester's wait
/// ([`Run::compute_in_pool`]).
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7).
struct HandOff {
    outcome: Mutex<Option<HandedOff>>,
    cv: Condvar,
    /// 1 until the task finished or was dropped: the requester's join count (`Parked::Join`).
    pending: Arc<AtomicUsize>,
}

enum HandedOff {
    /// The task computed the key (or its computation panicked).
    Computed(std::thread::Result<Arc<DoneEntry>>),
    /// The executor dropped the task without running it.
    Dropped,
}

impl HandOff {
    /// Before the task ends (its account in the activity is closed after this), so that the
    /// requester's park condition is met when the task's thread stops running.
    fn finish(&self, outcome: HandedOff) {
        let mut g = self.outcome.lock();
        *g = Some(outcome);
        self.pending.store(0, Ordering::SeqCst);
        self.cv.notify_all();
    }

    fn wait(&self) -> HandedOff {
        let mut g = self.outcome.lock();
        loop {
            if let Some(outcome) = g.take() {
                return outcome;
            }
            self.cv.wait(&mut g);
        }
    }
}

/// The task's side of a [`HandOff`]: it reports `Dropped` if the task is dropped unrun.
struct HandOffSender(Option<Arc<HandOff>>);

impl HandOffSender {
    fn send(mut self, outcome: HandedOff) {
        if let Some(hand_off) = self.0.take() {
            hand_off.finish(outcome);
        }
    }
}

impl Drop for HandOffSender {
    fn drop(&mut self) {
        if let Some(hand_off) = self.0.take() {
            hand_off.finish(HandedOff::Dropped);
        }
    }
}

/// What a function returned, after interrupts are sorted out.
enum Ret {
    Value(SkyValue),
    Null,
    Threw(SkyFunctionException),
    /// The function stopped with `Interrupted` because the evaluation is aborting (Java
    /// interrupts in-flight work once it fails fast), or because its visitor blocks new actions
    /// (`Environment::depend_on_future`).
    Abandoned,
}

/// Java: `AbstractParallelEvaluator.DirtyOutcome`, with the outcome of a node that is
/// `ALREADY_PROCESSED` (done, or not finishing in this evaluation).
enum DirtyOutcome {
    AlreadyProcessed(Arc<DoneEntry>),
    NeedsEvaluation,
}

/// The node that requests a dep: its key, its node, and the deps of its last build that it has
/// not re-registered for yet (Java's `oldDeps`: a request for one of them re-registers with
/// `checkIfDoneForDirtyReverseDep`).
pub(crate) struct Requester<'a> {
    pub(crate) key: &'a SkyKey,
    pub(crate) node: &'a NodeRef,
    pub(crate) old_deps: &'a IndexSet<SkyKey>,
}

/// Which of Java's two registrations of a function's new deps a registration is. They look a dep
/// up in the graph differently, which matters for a dep that left the graph since the function
/// read it (a node `--heuristically_drop_nodes` dropped; [`Run::graph_node_for_registration`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DepRegistration {
    /// The function returned a value or an error:
    /// `maybeHandleRegisteringNewlyDiscoveredDepsForDoneEntry`
    /// (AbstractParallelEvaluator.java:966).
    ReturnedValueOrError,
    /// The function returned null (missing deps): Evaluate.run
    /// (AbstractParallelEvaluator.java:726-770).
    ///
    /// PORT: also Blaze's blocking request (`Environment`'s requests), which registers the deps
    /// requested so far before it waits for a dep that is not done: it is Blaze's early form of
    /// the registration Java makes when the function returns null at that request.
    ReturnedNull,
}

/// A test hook around the publication of a claimed key (`Evaluator::before_publish_for_testing`).
#[cfg(test)]
pub(crate) type PublishHookForTesting = Arc<dyn Fn(&Evaluator, &SkyKey) + Send + Sync>;
#[cfg(test)]
pub(crate) type RunStageHookForTesting = Arc<dyn Fn(&'static str, usize) + Send + Sync>;

/// State of one `evaluate` call. Java: `ParallelEvaluatorContext` plus the visitor's
/// error/abort state.
/// A node entry handed out by [`Evaluator::get_existing_entry_at_currently_evaluating_version`].
///
/// PORT: Java hands out the `InMemoryNodeEntry` itself. Here the entry lives under its node's
/// lock, so the handle holds the node and offers the entry's reads that ported callers make:
/// `toValue` (ActionExecutionFunction.lookupInput, ActionExecutionFunction.java:1134-1141).
pub struct ExistingEntry {
    node: NodeRef,
}

impl ExistingEntry {
    /// The node's value: its value when it is done (`None` for an error without a value); for a
    /// node that is not done, the value of its last build (a dirty or rewound node built before:
    /// the value of another version); `None` for a node that has never been built.
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryNodeEntry.java:137 AbstractInMemoryNodeEntry.toValue
    pub fn to_value(&self) -> Option<SkyValue> {
        self.node.lock().entry.to_value()
    }
}

impl fmt::Debug for ExistingEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ExistingEntry")
            .field(&self.node.lock().entry)
            .finish()
    }
}

pub(crate) struct Run<'e> {
    pub(crate) ev: &'e Evaluator,
    pub(crate) ctx: &'e EvaluationContext,
    /// Java: `ParallelEvaluatorContext.getGraphVersion()`.
    pub(crate) graph_version: Version,
    /// Java: `ParallelEvaluatorContext.getVisitor()`: the evaluation's executor with Java's choice
    /// of pool per key, made when the roots are handed to it ([`Run::evaluate_roots`]).
    visitor: std::sync::OnceLock<NodeEntryVisitor>,
    /// Java: `NodeEntryVisitor.preventNewEvaluations` (first error without keep_going, or a
    /// catastrophe, or a crash).
    pub(crate) aborting: AtomicBool,
    /// The visitor had recorded a catastrophe (a task it could not hand on) when the evaluating
    /// thread began to wait for the tasks ([`Run::wait_for_tasks`]): Java's `awaitQuiescence`
    /// throws it at once there (AbstractQueueVisitor.java:264-266).
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7). Java's evaluating thread
    /// returns at once and lets the running tasks run on; Blaze's waits for its started tasks
    /// (`RunPtr`), and this bounds that wait: from then on no new evaluation starts (read by
    /// [`Run::visitor_blocks_new_actions`]), and a counted task that starts ends unrun
    /// ([`Run::submit_counted`]).
    catastrophe_before_wait: AtomicBool,
    saw_interrupt: AtomicBool,
    /// The in-flight work was interrupted because the evaluation stops (first error without
    /// keep_going, catastrophe, crash).
    jobs_stopped: AtomicBool,
    /// The in-flight work was interrupted because the evaluation was interrupted.
    interrupt_delivered: AtomicBool,
    /// The roots no root task has taken yet (and whether each was done before the evaluation),
    /// one queue per route, in the order of the roots.
    root_queues: Mutex<Vec<(Route, VecDeque<(SkyKey, bool)>)>>,
    /// The evaluation's exact quiescence (see [`Activity`]): the stall gate's release and the
    /// cycle release.
    activity: Mutex<Activity>,
    /// The number of nodes whose computation ended in this evaluation (the stall gate's
    /// quiescence test, see [`Run::stall_until_go_ahead`]).
    completions: std::sync::atomic::AtomicU64,
    /// The evaluation's counted tasks handed to its executor and not ended (see
    /// [`CountedTask`]), for the evaluating thread to wait on.
    outstanding: Mutex<usize>,
    tasks_done: Condvar,
    /// The deps that were not done when a node that asked for them committed (a function that
    /// threw although a dep was missing). See [`Run::never_evaluated`].
    undone_deps_of_committed: Mutex<Vec<SkyKey>>,
    crash: Mutex<Option<Box<dyn Any + Send>>>,
    /// The failure that stopped the evaluation: Java's first `SchedulerException.ofError`, which
    /// `waitForCompletion` rethrows. Lock order: this, then a node's lock.
    failure: Mutex<Option<SchedulerError>>,
    /// PORT: blocking engine (review NEW-1 of 2026-12-12). For each node marked clean with an
    /// error in this evaluation without keep_going, the reverse deps it did not signal: Java
    /// returns or throws before `signalParentsAndEnqueueIfReady` on that path
    /// (AbstractParallelEvaluator.java:365-370), and so does [`Run::maybe_handle_dirty_node`]. A
    /// requester that registered with such a node at its request and takes that registration
    /// back ([`Run::remove_undone_newly_requested_deps`]) has no signal of it to take back. A
    /// requester that registers after the mark finds the node done and is signalled at its
    /// registration, and is not in the set (the mark and the registration both hold the node's
    /// lock, and the set is the mark's own list of reverse deps). Filled before the node's outcome
    /// is published; the take-back reads it after it has waited for that outcome. Java needs no
    /// such record: its requester registers only after its function returns, and takes back
    /// nothing but its own sets (SkyFunctionEnvironment.java:854). Lock order: a node's lock,
    /// then this.
    unsignalled_rdeps: Mutex<HashMap<SkyKey, HashSet<SkyKey>>>,
    /// The tickets of the blocking frames parked on restartable deps, by the frame's node
    /// (restart plan r9 section 6, state 1, step 4): the commit that makes the node ready pushes
    /// the park's resume ([`Run::signal_parents_and_enqueue_if_ready`]). Lock order: a node's
    /// lock, then this.
    parked_tickets: Mutex<HashMap<SkyKey, ResumeTicket>>,
    /// The number of entries of `parked_tickets`, changed under its lock: a commit takes that
    /// lock only when some ticket is recorded (review A-6 of 2026-12-22).
    parked_ticket_count: AtomicUsize,
    /// The threads whose stack is parked as a frame (a state-1 park, a wait for a key whose
    /// owner is such a frame, an inline parent's return by resume): a wait for a key such a
    /// thread owns cannot end without a resume (restart plan r9 :963-972, N-31). A leaf lock.
    parked_frames: Mutex<HashSet<ThreadId>>,
    /// The nodes the parked threads waited for when the evaluation was found quiescent with
    /// threads parked (restart plan r9 section 6, state 4, step 2, the cycle release; erratum
    /// 13): a wait for one of them ends without its outcome and answers [`DoneKind::InCycle`]
    /// ([`Run::released_answer`]). Filled under the activity lock. A leaf lock: it is taken under
    /// the activity lock or a node's lock, and nothing is locked under it.
    released: Mutex<HashSet<SkyKey>>,
    /// Whether this evaluation made a cycle release: the cycle detector must then find a cycle
    /// (erratum 13 section 5, [`Run::construct_result`]).
    cycle_release: AtomicBool,
    /// Java: `AbstractParallelEvaluator.stateCache`, the evaluation's compute states
    /// ([`Environment::get_state`]). In an `Arc` for the evaluation's
    /// [`UnnecessaryTemporaryStateDropper`], which its receiver may keep.
    pub(crate) state_cache: Arc<StateCache>,
    /// Java: `ParallelEvaluatorContext.keepGoing`, the predicate ([`Run::keep_going`]).
    pub(crate) keep_going_predicate: KeepGoing,
}

/// Java: `SchedulerException.ofError(errorInfo, failedValue, rdepsToBubbleUpTo)`.
// Java: com/google/devtools/build/skyframe/SchedulerException.java:21 SchedulerException
#[derive(Debug)]
struct SchedulerError {
    error_info: Arc<ErrorInfo>,
    failed_value: SkyKey,
    rdeps_to_bubble_up_to: Vec<SkyKey>,
}

/// What a dependency request found.
pub(crate) struct Requested {
    pub(crate) entry: Arc<DoneEntry>,
    /// The node was done when it was asked for (Java: `graph.get` during `compute` returns its
    /// value, or `addReverseDepAndCheckIfDone` returns `DONE`). False when the request computed
    /// it or waited for it (Java: `compute` got null, returned null, and the node waits to be
    /// restarted when the dep is done).
    pub(crate) was_done: bool,
}

/// What [`Run::eval_dep_step`] did with a key.
enum DepStep {
    /// The request's answer, as [`Run::eval_dep`] gives it.
    Requested(Requested),
    /// A key of a batch over restartable keys, registered and enqueued, to be waited for.
    Wait(SkyKey, NodeRef),
}

/// Java's `checkState` for a Guava lenient format with more arguments than `%s` placeholders:
/// the extra ones are appended in square brackets.
fn lenient_extra(extra: &[&dyn fmt::Debug]) -> String {
    let parts: Vec<String> = extra.iter().map(|a| format!("{a:?}")).collect();
    format!(" [{}]", parts.join(", "))
}

impl<'e> Run<'e> {
    fn new(ev: &'e Evaluator, ctx: &'e EvaluationContext, graph_version: Version) -> Self {
        Run {
            ev,
            ctx,
            graph_version,
            visitor: std::sync::OnceLock::new(),
            aborting: AtomicBool::new(false),
            catastrophe_before_wait: AtomicBool::new(false),
            saw_interrupt: AtomicBool::new(false),
            jobs_stopped: AtomicBool::new(false),
            interrupt_delivered: AtomicBool::new(false),
            root_queues: Mutex::new(vec![]),
            activity: Mutex::new(Activity::default()),
            completions: std::sync::atomic::AtomicU64::new(0),
            outstanding: Mutex::new(0),
            tasks_done: Condvar::new(),
            undone_deps_of_committed: Mutex::new(vec![]),
            crash: Mutex::new(None),
            failure: Mutex::new(None),
            unsignalled_rdeps: Mutex::new(HashMap::new()),
            parked_tickets: Mutex::new(HashMap::new()),
            parked_ticket_count: AtomicUsize::new(0),
            parked_frames: Mutex::new(HashSet::new()),
            released: Mutex::new(HashSet::new()),
            cycle_release: AtomicBool::new(false),
            state_cache: Arc::new(StateCache::default()),
            keep_going_predicate: KeepGoing::of(ctx),
        }
    }

    /// Whether the evaluation keeps going past an error of `key`.
    // Java: com/google/devtools/build/skyframe/ParallelEvaluatorContext.java:144 ParallelEvaluatorContext.keepGoing
    pub(crate) fn keep_going(&self, key: &SkyKey) -> bool {
        self.keep_going_predicate.test(key)
    }

    fn progress(&self) -> &DirtyAndInflightTrackingProgressReceiver {
        &self.ev.progress_receiver
    }

    /// Evaluates a set of values.
    // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:641 ParallelEvaluator.eval
    fn eval(&self, roots: &[SkyKey]) -> Result<EvaluationResult, Interrupted> {
        let roots: Vec<SkyKey> = if roots.len() <= 1 {
            roots.to_vec()
        } else {
            let mut seen = HashSet::with_capacity(roots.len());
            roots
                .iter()
                .filter(|k| seen.insert((*k).clone()))
                .cloned()
                .collect()
        };
        // Java: graph.getBatch(null, Reason.PRE_OR_POST_EVALUATION, skyKeySet)
        if self.ev.graph.listeners_for_testing.is_installed() {
            for key in &roots {
                self.ev.graph.listeners_for_testing.notify(
                    key,
                    crate::graph_listener::EventType::GetBatch,
                    crate::graph_listener::Order::Before,
                    Context::Reason(crate::graph_listener::Reason::PreOrPostEvaluation),
                );
            }
        }
        let done_before_evaluation: Vec<Option<Arc<DoneEntry>>> =
            roots.iter().map(|k| self.ev.committed_entry(k)).collect();

        // Optimization: if all required node values are already present in the cache, return them
        // directly without launching the heavy machinery, spawning threads, etc.
        // Inform progressReceiver that these nodes are done to be consistent with the main code
        // path.
        if done_before_evaluation.iter().all(Option::is_some) {
            for (key, entry) in roots.iter().zip(&done_before_evaluation) {
                self.inform_progress_receiver_that_value_is_done(
                    key,
                    entry.as_ref().expect("all done"),
                );
            }
            // Note that the 'catastrophe' parameter doesn't really matter here (it's only used
            // for checking).
            return Ok(self.construct_result(&roots, None, /* catastrophe= */ false));
        }

        // PORT: Java collects the cached error keys in a HashSet; they are kept in the order of
        // the roots.
        let mut cached_error_keys: Vec<SkyKey> = vec![];
        for (key, entry) in roots.iter().zip(&done_before_evaluation) {
            // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:670 ParallelEvaluator.eval
            if !self.keep_going(key)
                && let Some(entry) = entry
                && entry.error.is_some()
            {
                self.inform_progress_receiver_that_value_is_done(key, entry);
                cached_error_keys.push(key.clone());
            }
        }
        // Errors, even cached ones, should halt evaluations not in keepGoing mode.
        if !cached_error_keys.is_empty() {
            // Note that the 'catastrophe' parameter doesn't really matter here (it's only used
            // for checking).
            return Ok(self.construct_result(
                &cached_error_keys,
                None,
                /* catastrophe= */ false,
            ));
        }

        // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:690 ParallelEvaluator.eval
        let receiver = &*self.ctx.unnecessary_temporary_state_dropper_receiver;
        receiver.on_evaluation_started(Arc::new(StateCacheDropper(self.state_cache.clone())));
        let _finished = EvaluationFinished(receiver);
        // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:692 ParallelEvaluator.eval
        let _c = Profiler::instance()
            .profile(ProfilerTask::SKYFRAME_EVAL, "Parallel Evaluator evaluation");
        self.do_mutating_evaluation(&roots, &done_before_evaluation)
    }

    // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:135 ParallelEvaluator.doMutatingEvaluation
    fn do_mutating_evaluation(
        &self,
        roots: &[SkyKey],
        done_before_evaluation: &[Option<Arc<DoneEntry>>],
    ) -> Result<EvaluationResult, Interrupted> {
        self.inject_error_transience_value();
        self.evaluate_roots(roots, done_before_evaluation);
        self.wait_for_completion_and_construct_result(roots)
    }

    // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:187 ParallelEvaluator.injectErrorTransienceValue
    fn inject_error_transience_value(&self) {
        // We unconditionally add the ErrorTransienceValue here, to ensure that it will be
        // created, and in the graph, by the time that it is needed. Creating it on demand in a
        // parallel context sets up a race condition, because there is no way to atomically create
        // a node and set its value.
        let error_transience_entry = self.ev.graph.create_if_absent(&ERROR_TRANSIENCE_KEY);
        let done = error_transience_entry.lock().entry.is_done();
        if !done {
            let map: IndexMap<SkyKey, Delta> = IndexMap::from([(
                ERROR_TRANSIENCE_KEY.clone(),
                Delta::just_new(Arc::new(ErrorTransienceValue)),
            )]);
            self.ev.inject_values_into_graph(&map, self.graph_version);
        }
    }

    // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:206 ParallelEvaluator.waitForCompletionAndConstructResult
    fn wait_for_completion_and_construct_result(
        &self,
        roots: &[SkyKey],
    ) -> Result<EvaluationResult, Interrupted> {
        self.propagate_crash_if_any();
        if self.saw_interrupt.load(Ordering::SeqCst) || self.ev.interrupted.load(Ordering::SeqCst) {
            return Err(Interrupted);
        }
        let mut bubble_error_info: Option<BubbleErrorInfo> = None;
        let mut catastrophe = false;
        let failure = self.failure.lock().take();
        if let Some(e) = failure {
            bubble_error_info = self.bubble_error_up_on_evaluator_thread(&e, roots);
            self.propagate_crash_if_any();
            // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:219 ParallelEvaluator.waitForCompletionAndConstructResult
            if self.keep_going(&e.failed_value) {
                check_state!(
                    e.error_info.is_catastrophic(),
                    "Scheduler exception only thrown for catastrophe in keep_going evaluation: \
                     {:?}",
                    e
                );
                catastrophe = true;
            }
        }
        Ok(self.construct_result(roots, bubble_error_info.as_ref(), catastrophe))
    }

    // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:96 ParallelEvaluator.informProgressReceiverThatValueIsDone
    fn inform_progress_receiver_that_value_is_done(&self, key: &SkyKey, entry: &DoneEntry) {
        check_state!(entry.is_done(), "{:?}", entry);
        let value = entry.value.as_ref();
        let value_version = entry.version;
        check_state!(
            value_version.at_most(&self.graph_version),
            "{:?} should be at most {:?} in the version partial ordering",
            value_version,
            self.graph_version
        );

        self.replay(&entry.get_events());
        let error = entry.error.as_deref();

        // For most nodes we do not inform the progress receiver if they were already done when
        // we retrieve them, but top-level nodes are presumably of more interest.
        // If valueVersion is not equal to graphVersion, it must be less than it (by the
        // Preconditions check above), and so the node is clean.
        let changed = value_version == self.graph_version;
        self.progress().evaluated(
            key,
            EvaluationState::get(value, changed),
            if changed { value } else { None },
            if changed { error } else { None },
            None,
        );
    }

    /// Java: `AbstractQueueVisitor.getExceptionLatchForTestingOnly()` is released: the visitor
    /// has caught the exception that stops the evaluation (the failed node is done by then).
    #[cfg(test)]
    pub(crate) fn exception_latch_released_for_testing(&self) -> bool {
        self.failure.lock().is_some() || self.crash.lock().is_some()
    }

    /// Java: `propagateEvaluatorContextCrashIfAny` / the visitor rethrowing a crash.
    fn propagate_crash_if_any(&self) {
        let crash = self.crash.lock().take();
        if let Some(payload) = crash {
            resume_unwind(payload);
        }
    }

    /// Records a crash of the evaluation: stops new work; `evaluate` rethrows the first one.
    fn note_crash(&self, payload: Box<dyn Any + Send>) {
        self.crash.lock().get_or_insert(payload);
        self.aborting.store(true, Ordering::SeqCst);
        self.stop_in_flight_jobs();
    }

    /// Java: `NodeEntryVisitor.preventNewEvaluations()`: true for the caller that set it.
    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:190 NodeEntryVisitor.preventNewEvaluations
    fn prevent_new_evaluations(&self) -> bool {
        self.aborting
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    /// The evaluation stops (`jobsMustBeStopped`): the evaluating thread leaves
    /// `awaitQuiescence` and interrupts the threads that still run functions
    /// (`awaitTermination(interruptWorkers = true)`). Called once `aborting` is set and the
    /// failure is recorded; a function that starts later sees `aborting` (Java:
    /// `blockNewActions`, checked after `addJob`).
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:593 AbstractQueueVisitor.reallyAwaitTermination
    fn stop_in_flight_jobs(&self) {
        if !self.jobs_stopped.swap(true, Ordering::SeqCst) {
            self.ev.interrupt_in_flight_tasks(Some(&self.parked_frames));
        }
    }

    /// Starts a fresh evaluator thread (a deep key's, error bubbling's). An error (the OS refuses
    /// another thread) is returned, never thrown: a claimed node must be finished on every path,
    /// or its waiters sleep forever.
    fn spawn<'scope, T: Send + 'scope>(
        &self,
        scope: &'scope Scope<'scope, '_>,
        f: impl FnOnce() -> T + Send + 'scope,
    ) -> std::io::Result<ScopedJoinHandle<'scope, T>> {
        #[cfg(test)]
        if let Some(left) = &mut *self.ev.spawns_before_failure_for_testing.lock() {
            if *left == 0 {
                return Err(std::io::Error::other("injected spawn failure"));
            }
            *left -= 1;
        }
        self.spawn_builder().spawn_scoped(scope, f)
    }

    fn parallelism(&self) -> usize {
        self.ctx.parallelism.max(1)
    }

    fn spawn_builder(&self) -> std::thread::Builder {
        std::thread::Builder::new()
            .name("skyframe-evaluator".to_string())
            .stack_size(self.ctx.thread_stack_size)
    }

    /// Hands the roots to the evaluation's executor and waits until every task of the evaluation
    /// has ended. A root that is done is reported to the progress receiver if it was done before
    /// the evaluation (Java's loop over the roots in `doMutatingEvaluation`).
    ///
    /// The executor is the context's (`EvaluationContext::executor`), or Java's default
    /// `AbstractQueueVisitor.create("skyframe-evaluator-memoizing", parallelism,
    /// ParallelEvaluatorErrorClassifier.instance())` made for this evaluation
    /// (AbstractInMemoryMemoizingEvaluator.java:170-176), whose workers have the context's
    /// `thread_stack_size`.
    ///
    /// PORT: blocking engine (deleted in stage 7). Java enqueues one runnable per root
    /// (ParallelEvaluator.java:141-163). Here the roots wait in one queue per route (the pool
    /// Java's `innerEnqueueEvaluation` would choose for the root, [`NodeEntryVisitor::route`]),
    /// and up to `parallelism` root tasks per route take them one after the other: a root task
    /// that waits holds its thread, and more root tasks would take the threads (under the thread
    /// cap) that the batches of the threads at work need (review R5-1). Invariant: every root is
    /// taken by one root task, and while roots are left a thread of the evaluation runs or a root
    /// task is queued ([`Run::wake_if_stuck`]).
    // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:141 ParallelEvaluator.doMutatingEvaluation
    fn evaluate_roots(&self, roots: &[SkyKey], done_before_evaluation: &[Option<Arc<DoneEntry>>]) {
        let executor: Arc<dyn QuiescingExecutor> = match &self.ctx.executor {
            Some(executor) => executor.clone(),
            // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:118 AbstractInMemoryMemoizingEvaluator.evaluate
            None => Arc::new(AbstractQueueVisitor::create_with_executor_service(
                new_named_pool_with_stack_size(
                    "skyframe-evaluator-memoizing",
                    self.parallelism(),
                    self.ctx.thread_stack_size,
                ),
                // Not actually used (AbstractQueueVisitor.create).
                ExceptionHandlingMode::KeepGoing,
                Arc::new(ParallelEvaluatorErrorClassifier::instance()),
            )),
        };
        // PORT: no Java counterpart (blocking engine, deleted in stage 7). The evaluator's thread
        // cap bounds the workers of every pool of the executor (see `RunBudget`).
        let budget: Arc<dyn SpareThreadBudget> = Arc::new(RunBudget {
            threads: self.ev.threads.clone(),
            cap: self.ctx.max_threads,
        });
        for service in executor.executor_services() {
            if let Some(pool) = service.as_any().downcast_ref::<ForkJoinPool>() {
                pool.set_spare_thread_budget(budget.clone());
            }
        }
        let visitor = self.visitor.get_or_init(|| NodeEntryVisitor::new(executor));
        // The run's entry of the activity map goes when the roots are done, also when the
        // visitor's wait rethrows a catastrophe.
        #[cfg(test)]
        struct ForgetActivity(usize);
        #[cfg(test)]
        impl Drop for ForgetActivity {
            fn drop(&mut self) {
                ACTIVITY_FOR_TESTING.lock().remove(&self.0);
            }
        }
        #[cfg(test)]
        let _forget_activity = ForgetActivity(self as *const Run<'_> as usize);
        if roots.iter().any(|k| self.ev.is_restartable(k)) {
            self.enqueue_roots_one_task_each(visitor, roots, done_before_evaluation);
            self.wait_for_tasks();
            if visitor.wait_for_completion().is_err() {
                self.saw_interrupt.store(true, Ordering::SeqCst);
            }
            return;
        }
        let mut queues: Vec<(Route, VecDeque<(SkyKey, bool)>)> = vec![];
        let mut stalled_roots: Vec<(SkyKey, Route, bool)> = vec![];
        for (key, done) in roots.iter().zip(done_before_evaluation) {
            let route = visitor.route(key);
            if is_stall_route(route) {
                // Java hands a stallable root's runnable on with the stall flag, as any key's
                // (ParallelEvaluator.java:141-147 enqueues each root;
                // NodeEntryVisitor.java:256-259): its own counted stalled task, not a root queue.
                // Java's step for each root (ParallelEvaluator.java:145-156: the null reverse
                // dep, a runnable only for NEEDS_SCHEDULING, a done root reported at once) is
                // taken on this thread by `submit_stalled_root` (review of 58b, A-15).
                stalled_roots.push((key.clone(), route, done.is_some()));
                continue;
            }
            match queues.iter_mut().find(|(r, _)| *r == route) {
                Some((_, queue)) => queue.push_back((key.clone(), done.is_some())),
                None => queues.push((route, VecDeque::from([(key.clone(), done.is_some())]))),
            }
        }
        // PORT: Java enqueues one task per root (ParallelEvaluator.java:141-147). Here at most
        // `parallelism()` root tasks per route drain a queue of that route's roots; for the
        // merged evaluation that bound is `--jobs` also for the regular pool, whose size is
        // `--loading_phase_threads`. Thread use only (review 2026-12-13-engine-diff-57i F12):
        // the drain takes the roots in queue order whatever the number of tasks. One task per
        // root comes with stage 7, when the root queues go.
        let launches: Vec<(usize, usize)> = queues
            .iter()
            .enumerate()
            .map(|(i, (_, queue))| (i, queue.len().min(self.parallelism())))
            .collect();
        *self.root_queues.lock() = queues;
        // PORT: no Java counterpart (erratum 14, as erratum 13's K-6): with a stalled root, the
        // evaluating thread is a running thread of the activity account while it hands the roots
        // on, so that its end is a transition at which a quiescence (every root stalled, no
        // go-ahead) is seen.
        let hands_on_stalled = !stalled_roots.is_empty();
        if hands_on_stalled {
            self.thread_started();
        }
        for (route_index, count) in launches {
            for _ in 0..count {
                #[cfg(test)]
                self.run_stage_for_testing("root task", route_index);
                self.count_task();
                self.submit_root_task(route_index);
            }
        }
        for (key, route, done_before) in stalled_roots {
            self.submit_stalled_root(key, route, done_before);
        }
        if hands_on_stalled {
            self.thread_exited(None);
        }
        self.wait_for_tasks();
        // Java: ParallelEvaluator.waitForCompletionAndConstructResult: visitor.waitForCompletion().
        // Every counted task has ended; this joins the executor (and shuts down a pool it owns).
        if visitor.wait_for_completion().is_err() {
            self.saw_interrupt.store(true, Ordering::SeqCst);
        }
    }

    /// The roots of an evaluation with a restartable root, one task each, in root order (restart
    /// plan, revision 9, state 1, "Roots", N-19): the evaluating thread, which is not a worker of
    /// any pool, hands each restartable root that needs scheduling to its pool as a node task
    /// ([`Run::enqueue_restartable_root`]), and each blocking root to a root task that takes
    /// that root only, so that the pools take the roots first in, first out in Java's one
    /// order.
    ///
    /// PORT: blocking engine (deleted in stage 7, when every root is a node task). The root task
    /// of a blocking root is today's, with a queue of one root.
    // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:141 ParallelEvaluator.doMutatingEvaluation
    fn enqueue_roots_one_task_each(
        &self,
        visitor: &NodeEntryVisitor,
        roots: &[SkyKey],
        done_before_evaluation: &[Option<Arc<DoneEntry>>],
    ) {
        enum RootTask {
            Restartable(SkyKey, bool),
            Blocking(usize),
            Stalled(SkyKey, Route, bool),
        }
        let mut queues: Vec<(Route, VecDeque<(SkyKey, bool)>)> = vec![];
        let mut tasks: Vec<RootTask> = Vec::with_capacity(roots.len());
        for (key, done) in roots.iter().zip(done_before_evaluation) {
            let route = visitor.route(key);
            if self.ev.is_restartable(key) {
                // A stallable one is handed on with the stall flag by `submit_node_task`.
                tasks.push(RootTask::Restartable(key.clone(), done.is_some()));
            } else if is_stall_route(route) {
                // As in `evaluate_roots`.
                tasks.push(RootTask::Stalled(key.clone(), route, done.is_some()));
            } else {
                queues.push((route, VecDeque::from([(key.clone(), done.is_some())])));
                tasks.push(RootTask::Blocking(queues.len() - 1));
            }
        }
        *self.root_queues.lock() = queues;
        // PORT: no Java counterpart (erratum 13): the evaluating thread is a running thread of
        // the activity account while it hands the roots on, so that the evaluation is not seen
        // quiescent before its last restartable root is registered (those roots wait in no root
        // queue). Java's visitor counts each root's task before the next is submitted, and its
        // functions do not wait.
        self.thread_started();
        for task in tasks {
            match task {
                RootTask::Restartable(key, done_before) => {
                    self.enqueue_restartable_root(&key, done_before)
                }
                RootTask::Blocking(route_index) => {
                    self.count_task();
                    self.submit_root_task(route_index);
                }
                RootTask::Stalled(key, route, done_before) => {
                    self.submit_stalled_root(key, route, done_before)
                }
            }
        }
        self.thread_exited(None);
    }

    /// Calls the evaluator's test hook `run_stage_for_testing`, with no lock held.
    #[cfg(test)]
    fn run_stage_for_testing(&self, stage: &'static str, index: usize) {
        let hook = self.ev.run_stage_for_testing.lock().clone();
        if let Some(hook) = hook {
            hook(stage, index);
        }
    }

    /// Waits until every counted task of the evaluation has ended. Java: the evaluating thread
    /// waits in `awaitQuiescence`; its interrupt makes it interrupt the workers
    /// (AbstractQueueVisitor.awaitQuiescence / awaitTermination).
    ///
    /// A catastrophe the visitor recorded before this wait begins (a task it could not hand on,
    /// AbstractQueueVisitor.java:382-395) is Java's case of :264-266, `awaitQuiescence` throwing
    /// at once: here the wait is then bounded ([`Run::catastrophe_before_wait`]) and the started
    /// tasks are waited for; the rethrow is the visitor's own wait's, after this one. One recorded
    /// during the wait is Java's case of :270 and :611: nothing is stopped, the refused task
    /// alone has left the count (its refusal hook, [`Run::submit_counted`]), and the visitor
    /// rethrows it once every other task has ended.
    fn wait_for_tasks(&self) {
        // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:264 AbstractQueueVisitor.awaitQuiescence
        if self
            .visitor
            .get()
            .is_some_and(|visitor| visitor.executor().has_catastrophe())
        {
            self.catastrophe_before_wait.store(true, Ordering::SeqCst);
        }
        #[cfg(test)]
        self.run_stage_for_testing("wait", 0);
        let mut outstanding = self.outstanding.lock();
        while *outstanding > 0 {
            self.tasks_done
                .wait_for(&mut outstanding, IN_FLIGHT_INTERRUPT_POLL);
            if *outstanding > 0
                && self.ev.interrupted.load(Ordering::SeqCst)
                && !self.interrupt_delivered.swap(true, Ordering::SeqCst)
            {
                drop(outstanding);
                // `None`: this is the evaluating thread's interrupt (`ev.interrupted`), Java's
                // `setInterrupted` (AbstractQueueVisitor.java:277-281) and then the unfiltered
                // `interruptInFlightTasks` of `reallyAwaitTermination` (:596-597): every job
                // thread, in a dependency wait or not. Only the stop of a failed evaluation skips
                // dependency waits and parked stacks.
                self.ev.interrupt_in_flight_tasks(None);
                outstanding = self.outstanding.lock();
            }
        }
    }

    /// Counts a task about to be handed to the executor (before the thread that hands it on can
    /// end): queued in the activity, outstanding for the evaluating thread.
    fn count_task(&self) {
        self.activity.lock().queued += 1;
        *self.outstanding.lock() += 1;
    }

    /// Hands the executor a counted task (see [`Run::count_task`]) that runs `body` on this run,
    /// and returns whether the executor holds it until the go-ahead. A task handed on with the
    /// stall flag (`route`) is counted as queued until the executor says it holds it
    /// ([`Run::task_stalled`]), so that the account follows what the executor did with the task
    /// and not its key (review of 58a, P14-3): an executor without an execution pool runs it at
    /// once (lib/concurrent/MultiExecutorQueueVisitor.java:65, :102).
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7). A panic of `body` is the
    /// evaluation's crash (rethrown by `evaluate`), as a function's is.
    ///
    /// A task the executor refuses (a worker that cannot start, AbstractQueueVisitor.java:332-337)
    /// is dropped unrun by the hand-off's refusal hook, on the refusing thread, before the
    /// hand-off returns: its count ends as a dropped task's (`CountedTask`, `SlotTask` and
    /// `HandOffSender` close their accounts), the port of `recordError`'s decrement for that one
    /// task (:393), and the runnable left in the pool's queue holds nothing of the run. Java
    /// leaves the task in the queue, where a worker of the same pool that starts later may still
    /// run it after its evaluation; Blaze does not run it then, because its run may be gone
    /// (`RunPtr`). If a live worker took the runnable before the hook ran, the hook finds the task
    /// gone and does nothing: the task runs and ends its count itself, once (Java counts that
    /// task down twice, at :393 and when its `WrappedRunnable` ends, :421 and :444).
    fn submit_counted<B: FnOnce(&Run<'_>) + Send + 'static>(&self, route: Route, body: B) -> bool {
        /// Fields drop in order: a body dropped unrun (its [`SlotTask`] hands its slot back)
        /// is dropped before the task's count ends, so the requester's park condition is met
        /// before the task stops counting as queued.
        struct Pending<B> {
            body: B,
            task: CountedTask,
        }
        let stalled = is_stall_route(route).then(|| Arc::new(AtomicBool::new(false)));
        let pending = Pending {
            body,
            task: CountedTask {
                run: RunPtr::new(self),
                started: false,
                stalled: stalled.clone(),
            },
        };
        // The task, taken once: by the runnable when it starts, or by the refusal hook.
        let pending = Arc::new(Mutex::new(Some(pending)));
        let refusal_hook: RefusalHook = {
            let pending = Arc::clone(&pending);
            Box::new(move || {
                // Dropped unrun here, fields in order (the run is alive: the task's count has not
                // ended).
                let refused = pending.lock().take();
                drop(refused);
            })
        };
        let runnable: Runnable = Box::new(move || {
            let Some(pending) = pending.lock().take() else {
                // Refused: the hook dropped the task, and its run may be gone.
                return;
            };
            // SAFETY: a counted task; see `RunPtr`.
            let run = unsafe { pending.task.run.get() };
            if run.catastrophe_before_wait.load(Ordering::SeqCst) {
                // Dropped unrun, fields in order: the wait is bounded (see the field).
                drop(pending);
                return;
            }
            let Pending { body, mut task } = pending;
            let held = task.is_stalled();
            run.task_started(held);
            task.started = true;
            // A task its executor held until the go-ahead is launched on the execution-phase
            // pool, whatever its route (MultiExecutorQueueVisitor.java:150-158, :154; review of
            // 58a, P14-4).
            let scope = if held {
                Route::Pool {
                    thread_pool_type: ThreadPoolType::ExecutionPhase,
                    should_stall_awaiting_signal: false,
                }
            } else {
                route
            };
            let _pool = PoolScope::enter(run, scope);
            if let Err(payload) = catch_unwind(AssertUnwindSafe(|| body(run))) {
                run.note_crash(payload);
            }
            drop(task);
        });
        let visitor = self
            .visitor
            .get()
            .expect("tasks are handed on once the roots are");
        with_refusal_hook(refusal_hook, || match &stalled {
            Some(flag) => {
                visitor.execute_noting_stall(route, runnable, &mut || self.task_stalled(flag))
            }
            None => visitor.execute(route, runnable),
        });
        stalled.is_some_and(|flag| flag.load(Ordering::SeqCst))
    }

    /// A stallable root: Java's handling of a root by the evaluating thread
    /// (ParallelEvaluator.java:145-156), as for a restartable root
    /// ([`Run::enqueue_restartable_root`]). It becomes a reverse dep of nothing
    /// (`addReverseDepAndCheckIfDone(null)`):
    /// - DONE: no task; it is reported to the progress receiver if it was done before the
    ///   evaluation.
    /// - ALREADY_EVALUATING (a dep of an earlier root): no task.
    /// - NEEDS_SCHEDULING: it is claimed, enqueued (in flight) and marked claimed-not-started
    ///   under its lock, as the blocking engine schedules a dep it registered
    ///   (`register_done_deps`), and handed to its own counted task with the stall flag: held
    ///   until the go-ahead, then it evaluates the root unless a thread took the claim first
    ///   ([`Run::take_unstarted_claim`]); dropped unrun if the evaluation is quiescent without the
    ///   go-ahead, the root then in flight and not evaluated, as Java's runnable that is never
    ///   launched leaves it. When the evaluation already prevents new evaluations, the enqueue
    ///   records the root with `enqueue_after_error` and no task is handed on (Java's
    ///   `enqueueEvaluation` returns there, NodeEntryVisitor.java:234-238).
    ///
    /// A thread that needs the root before its task runs takes the claim and evaluates it
    /// (`eval_dep`, `eval_undone_dep`); once the evaluation prevents new evaluations or its
    /// visitor blocks new actions, that evaluation computes nothing and the root reads as aborted
    /// (`compute_claimed_now`), as a dep enqueued after an error reads in Java (its runnable never
    /// starts and the requester sees it not done).
    // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:145 ParallelEvaluator.doMutatingEvaluation
    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:243 NodeEntryVisitor.innerEnqueueEvaluation
    fn submit_stalled_root(&self, key: SkyKey, route: Route, done_before: bool) {
        let (key, node) = self.ev.graph.create_if_absent_canonical(&key);
        notify_graph_listener!(self.ev.graph, &key, AddReverseDep, Before, Context::Null);
        let mut state = node.lock();
        let dependency_state = state.entry.add_reverse_dep_and_check_if_done(None);
        match dependency_state {
            DependencyState::Done => {
                drop(state);
                notify_graph_listener!(self.ev.graph, &key, AddReverseDep, After, Context::Null);
                // Scheduling above starts concurrent evaluation, so a key that is a dependency of
                // an earlier key may have become done while this loop was running. Avoid
                // reporting it twice.
                if done_before && let Some(entry) = node.snapshot() {
                    self.inform_progress_receiver_that_value_is_done(&key, &entry);
                }
            }
            DependencyState::AlreadyEvaluating => {
                drop(state);
                notify_graph_listener!(self.ev.graph, &key, AddReverseDep, After, Context::Null);
            }
            DependencyState::NeedsScheduling => {
                // PORT: blocking engine. Claimed under the lock that answered, enqueued (in
                // flight) before the claim can be taken, and left unstarted, so that a thread
                // that needs the root before its held task runs evaluates it instead of waiting
                // on a claim that no thread is evaluating.
                state.claim();
                let submit = self.enqueue_progress(&key);
                state.set_claimed_not_started(true);
                drop(state);
                notify_graph_listener!(self.ev.graph, &key, AddReverseDep, After, Context::Null);
                if !submit {
                    return;
                }
                self.count_task();
                self.submit_counted(route, move |run| {
                    let taken = run.take_unstarted_claim(&mut node.lock());
                    if taken {
                        run.compute_claimed_dep(&key, &node);
                    }
                    run.ev.unregister_thread();
                });
            }
        }
    }

    /// Hands the executor a root task (already counted) that takes the roots of the queue at
    /// `route_index`.
    fn submit_root_task(&self, route_index: usize) {
        let route = self.root_queues.lock()[route_index].0;
        self.submit_counted(route, move |run| {
            run.drain_root_queue(route_index);
            run.ev.unregister_thread();
        });
    }

    /// A counted task starts on a thread of the executor (queued until now).
    fn task_started(&self, stalled: bool) {
        let mut activity = self.activity.lock();
        if stalled {
            activity.stalled -= 1;
        } else {
            activity.queued -= 1;
        }
        activity.running += 1;
        #[cfg(test)]
        self.snapshot_activity_for_testing(&activity, "started");
    }

    /// The executor holds a counted task handed on with the stall flag until the go-ahead
    /// (`flag` is the task's): it is counted as stalled from now on. Called by the executor
    /// before it queues the task, under the lock that its launch and
    /// `take_stalled_runnables_for_drop` take, so before the task can start or be dropped. Lock
    /// order: the executor's stall queue, then the activity.
    ///
    /// Invariant (review of 58a, P14-2): an evaluation whose executor holds a task until the
    /// go-ahead has a stall gate. The product sets the two together (blaze_sky_top
    /// skyframe_build_view.rs, the merged evaluation's context, and its go-ahead callback gives
    /// the gate's go-ahead before the launch). Broken, it is the evaluation's crash, with the
    /// text below: the quiescence then drops the held tasks as without the go-ahead
    /// ([`Run::release_if_quiescent`]), so the evaluation ends and `evaluate` rethrows it, where
    /// the account would otherwise wait for them for ever.
    fn task_stalled(&self, flag: &AtomicBool) {
        if self.ctx.stall_gate.is_none() {
            self.note_crash(Box::new(
                "the executor held a task until the go-ahead in an evaluation without a stall gate"
                    .to_owned(),
            ));
        }
        let mut activity = self.activity.lock();
        activity.queued -= 1;
        activity.stalled += 1;
        flag.store(true, Ordering::SeqCst);
        #[cfg(test)]
        self.snapshot_activity_for_testing(&activity, "stalled");
    }

    /// A counted task was dropped without running (its executor refused it, or the quiescence
    /// dropped it from the stall queue).
    fn task_dropped(&self, stalled: bool) {
        let wake = {
            let mut activity = self.activity.lock();
            if stalled {
                activity.stalled -= 1;
            } else {
                activity.queued -= 1;
            }
            let mut wake = self.wake_if_stuck(&mut activity, false);
            wake.drop_stalled = self.release_if_quiescent(&activity);
            wake
        };
        self.apply(wake);
    }

    /// A counted task has ended: the evaluating thread may return once none is left. Nothing of
    /// this run is touched after the count is lowered.
    fn task_ended(&self) {
        let mut outstanding = self.outstanding.lock();
        *outstanding -= 1;
        if *outstanding == 0 {
            self.tasks_done.notify_all();
        }
    }

    /// A thread of this evaluation was started (counted before it is spawned): a deep key's
    /// fresh thread.
    fn thread_started(&self) {
        self.activity.lock().running += 1;
    }

    /// A thread of this evaluation ended (or could not be spawned), or a task ended on its
    /// thread; `join` is the count of the thread's joiner.
    fn thread_exited(&self, join: Option<&std::sync::atomic::AtomicUsize>) {
        let wake = {
            let mut activity = self.activity.lock();
            activity.running = activity.running.saturating_sub(1);
            if let Some(join) = join {
                join.fetch_sub(1, Ordering::SeqCst);
            }
            let mut wake = self.wake_if_stuck(&mut activity, false);
            wake.drop_stalled = self.release_if_quiescent(&activity);
            #[cfg(test)]
            self.snapshot_activity_for_testing(&activity, "exited");
            wake
        };
        self.apply(wake);
    }

    /// This thread parks in `parked` (it gives back its pool slot from now on, or passed it on
    /// to the fresh thread it joins). A park at the gate serves the roots ([`Run::park_as`]).
    fn park(&self, parked: Parked) -> u64 {
        let at_gate = matches!(parked, Parked::Gate);
        self.park_as(parked, at_gate)
    }

    /// [`Run::park`]. With roots left that no root task has taken, a park that `serves_roots`
    /// has a root task queued for them: a stalled key's thread at the gate, and a thread that
    /// waits for a task its executor holds until the go-ahead (a hand-off or a batch slot,
    /// restart plan erratum 14; review of 58a, P14-1). So the analysis of the other roots, whose
    /// conclusion gives the go-ahead, goes on beside it. Any other park does so only when it
    /// leaves no thread running (Java: a thread whose function asks for a key that is not done
    /// returns and takes a queued root; here a parked thread frees none, and the roots must not
    /// wait for a thread that never comes). "Leaves no thread running" is exact: no thread runs
    /// and no parked thread's condition is met (the rule of the quiescence release, see
    /// [`Activity`]), so a thread about to run again does not cause a request.
    fn park_as(&self, parked: Parked, serves_roots: bool) -> u64 {
        let (token, wake) = {
            let mut activity = self.activity.lock();
            activity.running = activity.running.saturating_sub(1);
            let token = activity.next_token;
            activity.next_token += 1;
            activity
                .parked
                .insert(token, (std::thread::current().id(), parked));
            let mut wake = self.wake_if_stuck(&mut activity, serves_roots);
            wake.drop_stalled = self.release_if_quiescent(&activity);
            #[cfg(test)]
            self.snapshot_activity_for_testing(&activity, "parked");
            (token, wake)
        };
        self.apply(wake);
        token
    }

    /// What the evaluation needs when a thread stops running (`activity` is this run's, locked
    /// by the caller): when no thread runs and no parked thread's condition is met (or the
    /// thread parks in a park that `serves_roots`, see [`Run::park_as`]), a root task for the
    /// roots left, counted here; when no thread runs and counted tasks are queued, a worker for
    /// them whatever the thread cap.
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7). Invariant it keeps: the
    /// evaluation is never left with every thread parked on conditions only a queued task or a
    /// root no task has taken could meet.
    fn wake_if_stuck(&self, activity: &mut Activity, serves_roots: bool) -> Wake {
        // Only for a stall gate, as before the account was kept in every evaluation (erratum 13,
        // K-1): the root task and the worker serve the stalled roots (N-14).
        if self.ctx.stall_gate.is_none() {
            return Wake::default();
        }
        let stuck = activity.running == 0 && !self.some_parked_condition_met(activity);
        let mut wake = Wake::default();
        // No root task once the wait is bounded: it would end unrun at its start
        // ([`Run::catastrophe_before_wait`]).
        if (serves_roots || stuck) && !self.catastrophe_before_wait.load(Ordering::SeqCst) {
            // Lock order: the activity, then the root queues, then the outstanding count.
            let left = self
                .root_queues
                .lock()
                .iter()
                .position(|(_, queue)| !queue.is_empty());
            if let Some(route_index) = left {
                // Counted as queued from now on, so that the evaluation is not quiescent before
                // the task has started and taken the roots.
                activity.queued += 1;
                *self.outstanding.lock() += 1;
                wake.root_task = Some(route_index);
            }
        }
        // A stalled task launched by the go-ahead waits in its pool like a queued one (erratum
        // 14); one still in the stall queue makes the request a no-op.
        if stuck && (activity.queued > 0 || activity.stalled > 0) {
            wake.ensure_workers = true;
        }
        wake
    }

    /// Carries out a [`Wake`], with no lock held.
    fn apply(&self, wake: Wake) {
        if let Some(route_index) = wake.root_task {
            self.submit_root_task(route_index);
        }
        if wake.ensure_workers
            && let Some(visitor) = self.visitor.get()
        {
            for service in visitor.executor().executor_services() {
                if let Some(pool) = service.as_any().downcast_ref::<ForkJoinPool>() {
                    pool.ensure_worker_for_queued_tasks();
                }
            }
        }
        if wake.drop_stalled
            && let Some(visitor) = self.visitor.get()
            && let Some(executor) = visitor.executor().as_multi_thread_pools()
        {
            // Dropped here, with no lock held: each task's destructors close its account
            // (`CountedTask::drop`, `HandOffSender::drop`, `SlotTask::drop`).
            drop(executor.take_stalled_runnables_for_drop());
        }
    }

    /// This thread, parked with `token`, runs again (it holds its slot again).
    fn unpark(&self, token: u64) {
        let mut activity = self.activity.lock();
        activity.parked.remove(&token);
        activity.running += 1;
        #[cfg(test)]
        self.snapshot_activity_for_testing(&activity, "unparked");
    }

    /// What a quiescent evaluation releases (see [`Activity`]), in the order of restart plan r9
    /// section 6, state 4: (1) with a thread parked at the stall gate, the gate's waiters,
    /// without the go-ahead; (2) else, with a thread parked and the evaluation neither aborting
    /// nor interrupted, the waits of the parked threads ([`Run::release_cycle`]). A released
    /// gate meets its waiters' condition, so the cycle release can only come at a later
    /// quiescence. Called under the activity lock at every transition that lowers `running` or
    /// `queued` or adds a park. Lock order: activity, then the root queues, the gate's state, a
    /// node's lock.
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7; restart plan r9 section
    /// 6, state 4, and erratum 13). Java's evaluation at quiescence has no thread waiting: its
    /// functions have returned null, and the cycle detector runs (ParallelEvaluator.java:553-567).
    ///
    /// Returns whether the stalled tasks are to be dropped: step 1 with stalled tasks (restart
    /// plan erratum 14). They are taken from the executor and dropped by [`Run::apply`], with no
    /// lock held, since their destructors take the activity lock. Step 1 does not wait for an
    /// abort or an interrupt: an evaluation that stops with stalled tasks drops them at its
    /// quiescence, so that its counted tasks end ([`Run::wait_for_tasks`]).
    fn release_if_quiescent(&self, activity: &Activity) -> bool {
        #[cfg(test)]
        if self
            .ctx
            .stall_gate
            .as_ref()
            .is_some_and(|gate| gate.release_disabled_for_testing.load(Ordering::SeqCst))
        {
            return false;
        }
        if activity.running != 0 || activity.queued != 0 || self.roots_left() > 0 {
            return false;
        }
        // A stalled task with the gate open was launched by the go-ahead, or is being launched
        // by a running thread, and will start (`Activity::stalled`).
        if activity.stalled > 0 && self.stall_gate_open() {
            return false;
        }
        if self.some_parked_condition_met(activity) {
            return false;
        }
        let gate_park = activity
            .parked
            .values()
            .any(|(_, parked)| matches!(parked, Parked::Gate));
        if gate_park || activity.stalled > 0 {
            // Step 1: Java's runnables that wait for a go-ahead that can no longer come are never
            // run. A thread parked at the gate exists only with a gate, and stalled tasks with
            // the gate open were ruled out above, so the gate is not open (or there is none: the
            // crash of `Run::task_stalled`, whose held tasks are dropped here all the same).
            if let Some(gate) = &self.ctx.stall_gate
                && gate.state() == crate::stall_gate::StallGateState::Closed
            {
                gate.release_without_go_ahead();
                #[cfg(test)]
                self.ev.releases_for_testing.lock().push("gate");
            }
            return activity.stalled > 0;
        }
        // Also when the evaluation stops: a wait that closes a cycle ends by the search only.
        if activity.parked.is_empty()
            || self.nudge_cycle_waiter(activity)
            || self.aborting.load(Ordering::SeqCst)
            || self.ev.interrupted.load(Ordering::SeqCst)
        {
            return false;
        }
        self.release_cycle(activity);
        false
    }

    /// Asks a parked thread whose wait for a node closes a cycle of the wait graph to look for
    /// it now, the one that parked last first; false when no wait does. `activity` is locked by
    /// the caller. Lock order: the activity, then the wait graph, then a node's lock.
    ///
    /// PORT: no Java counterpart (performance; blocking engine, deleted in stage 7). A wait that
    /// gave up its first search ([`EAGER_CYCLE_CHECK_KEYS`]) would find the cycle later by
    /// itself; at a quiescence it is found at once, so that only the waits that no search can
    /// end are left to [`Run::release_cycle`].
    fn nudge_cycle_waiter(&self, activity: &Activity) -> bool {
        let mut waits: Vec<_> = activity
            .parked
            .iter()
            .filter_map(|(token, (thread, parked))| match parked {
                Parked::Node(node, _, wait) => Some((*token, *thread, node, wait)),
                _ => None,
            })
            .collect();
        waits.sort_by_key(|&(token, ..)| std::cmp::Reverse(token));
        let found = {
            let w = self.ev.waits.lock();
            waits
                .into_iter()
                .find(|&(_, t, ..)| Self::find_cycle(&w, t, usize::MAX) == CycleSearch::Cycle)
        };
        let Some((_, _, node, wait)) = found else {
            return false;
        };
        wait.check_cycle.store(true, Ordering::SeqCst);
        node.wake_waiters();
        true
    }

    /// Whether the evaluation's stall gate gave the go-ahead: its stalled tasks were launched,
    /// or are being launched by the thread that gave it, and will start (`Activity::stalled`).
    /// False without a gate (see [`Run::task_stalled`]).
    fn stall_gate_open(&self) -> bool {
        self.ctx
            .stall_gate
            .as_ref()
            .is_some_and(|gate| gate.state() == crate::stall_gate::StallGateState::Open)
    }

    /// The cycle release (restart plan r9 section 6, state 4, step 2; erratum 13): the evaluation
    /// is quiescent with threads parked, so the nodes they wait for get no outcome: they are in
    /// or under a cycle through the parked frames (r9, "Why a quiescent evaluation with undone
    /// roots holds a cycle"). Each node a parked thread waits for and that has no outcome goes
    /// into [`Run::released`], and its waiters are woken: their waits answer
    /// [`DoneKind::InCycle`], the frames return or unwind with their nodes undone, and the cycle
    /// detector reports the cycle once no task is left (`construct_result`). Other work goes on
    /// as before. `activity` is locked by the caller.
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7). r9 has new requests of an
    /// undone dep compute nothing after the release; here they are evaluated as usual, and only
    /// the waits for the released nodes end (erratum 13, K-5): a dep registered and never
    /// evaluated would be an undone node with no cycle beneath it, which the detector rejects
    /// (SimpleCycleDetector.java:155 calling :402-404), where Java's function would have requested it
    /// before returning and it would have been evaluated.
    fn release_cycle(&self, activity: &Activity) {
        let mut waited: Vec<(SkyKey, NodeRef)> = vec![];
        for (_, parked) in activity.parked.values() {
            match parked {
                Parked::Node(node, key, _) => waited.push((key.clone(), node.clone())),
                Parked::Outcomes(waits) => waited.extend(waits.iter().cloned()),
                Parked::Gate | Parked::Join(_) | Parked::Batch(_) => {}
            }
        }
        waited.retain(|(_, node)| !node.lock().has_outcome());
        if waited.is_empty() {
            return;
        }
        self.cycle_release.store(true, Ordering::SeqCst);
        self.released
            .lock()
            .extend(waited.iter().map(|(key, _)| key.clone()));
        #[cfg(test)]
        self.ev.releases_for_testing.lock().push("cycle");
        // After the set is filled: a waiter reads it under its node's lock, so it sees the key or
        // is already waiting when woken.
        for (_, node) in &waited {
            node.wake_waiters();
        }
    }

    /// Whether the cycle release ended the waits for `key` ([`Run::released`]).
    fn is_released(&self, key: &SkyKey) -> bool {
        self.cycle_release.load(Ordering::SeqCst) && self.released.lock().contains(key)
    }

    /// The answer of a wait for `node` that the cycle release ended: the answer of the wait graph
    /// for a dep in a cycle ([`Run::wait_for`]): its outcome if it has one, else
    /// [`DoneKind::InCycle`], with `requester` recorded as a requester whose request closed a
    /// cycle through the node.
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7; erratum 13, K-4).
    fn released_answer(
        &self,
        key: &SkyKey,
        node: &NodeRef,
        requester: Option<&SkyKey>,
    ) -> Arc<DoneEntry> {
        let mut state = node.lock();
        if let Some(outcome) = state.outcome_entry() {
            return outcome;
        }
        check_state!(
            !state.entry.is_done(),
            "a node released at quiescence is done without an outcome: {:?} {:?}",
            key,
            state.entry
        );
        if let Some(requester) = requester {
            state.push_cycle_rdep(requester.clone());
        }
        Arc::new(DoneEntry::undone(DoneKind::InCycle))
    }

    /// The roots no root task has taken yet.
    fn roots_left(&self) -> usize {
        self.root_queues
            .lock()
            .iter()
            .map(|(_, queue)| queue.len())
            .sum()
    }

    /// Whether a parked thread's condition is met (the gate is not closed, the node has an
    /// outcome or no owner, or its waiter has seen one, a joined thread or batch has ended):
    /// that thread runs again without any other thread's help. `activity` is locked by the
    /// caller.
    fn some_parked_condition_met(&self, activity: &Activity) -> bool {
        use crate::stall_gate::StallGateState;
        activity.parked.values().any(|(_, parked)| match parked {
            Parked::Gate => self
                .ctx
                .stall_gate
                .as_ref()
                .is_some_and(|gate| gate.state() != StallGateState::Closed),
            // The waiter's own exit conditions (`Node::wait_for_outcome_noting`): an outcome, or no
            // owner (released without an outcome, review N-3 of 2026-12-12).
            Parked::Node(node, key, wait) => {
                let state = node.lock();
                wait.seen.load(Ordering::SeqCst)
                    || wait.check_cycle.load(Ordering::SeqCst)
                    || state.has_outcome()
                    || state.owner().is_none()
                    || self.is_released(key)
            }
            Parked::Join(running) => running.load(Ordering::SeqCst) == 0,
            Parked::Batch(batch) => {
                batch.remaining.load(Ordering::SeqCst) == 0 || batch.has_dropped()
            }
            Parked::Outcomes(waits) => waits
                .iter()
                .all(|(key, node)| node.lock().has_outcome() || self.is_released(key)),
        })
    }

    /// The activity of this evaluation for the stall gate's watchdog.
    fn describe_activity(&self) -> String {
        let activity = self.activity.lock();
        self.describe(&activity)
    }

    /// `activity` (locked by the caller) as text: the running and queued counts, the roots left,
    /// the gate's state and each parked thread with what it waits for.
    fn describe(&self, activity: &Activity) -> String {
        let mut parked: Vec<(u64, String)> = activity
            .parked
            .iter()
            .map(|(token, (thread, p))| {
                let what = match p {
                    Parked::Gate => "gate".to_owned(),
                    Parked::Node(node, key, wait) => {
                        // One guard: the node's mutex is not reentrant.
                        let state = node.lock();
                        format!(
                            "node {key:?} (outcome: {}, seen: {}, owner: {:?})",
                            state.has_outcome(),
                            wait.seen.load(Ordering::SeqCst),
                            state.owner()
                        )
                    }
                    Parked::Join(running) => {
                        format!("join ({} running)", running.load(Ordering::SeqCst))
                    }
                    Parked::Batch(batch) => format!(
                        "batch join ({} unfinished, {} dropped)",
                        batch.remaining.load(Ordering::SeqCst),
                        batch.dropped.lock().len()
                    ),
                    Parked::Outcomes(waits) => format!(
                        "outcomes ({} of {} without one)",
                        waits
                            .iter()
                            .filter(|(_, n)| !n.lock().has_outcome())
                            .count(),
                        waits.len()
                    ),
                };
                (*token, format!("#{token} {thread:?}: {what}"))
            })
            .collect();
        parked.sort();
        format!(
            "running {}, queued {}, stalled {}, roots left {}, outstanding tasks {:?}, gate {:?}, \
             parked {:?}",
            activity.running,
            activity.queued,
            activity.stalled,
            self.roots_left(),
            // `try_lock`: a diagnostic, it must not wait while the activity lock is held.
            self.outstanding.try_lock().map(|o| *o),
            self.ctx.stall_gate.as_ref().map(|g| g.state()),
            parked.into_iter().map(|(_, s)| s).collect::<Vec<_>>()
        )
    }

    /// Test hook: the activity after each transition, by run ([`ACTIVITY_FOR_TESTING`]).
    #[cfg(test)]
    fn snapshot_activity_for_testing(&self, activity: &Activity, transition: &str) {
        let text = format!(
            "after {transition} by {:?}: {}",
            std::thread::current().id(),
            self.describe(activity)
        );
        ACTIVITY_FOR_TESTING
            .lock()
            .insert(self as *const Run<'_> as usize, text);
    }

    /// Evaluates the roots of the queue at `route_index` that no root task has taken yet, one
    /// after the other, on this thread.
    fn drain_root_queue(&self, route_index: usize) {
        loop {
            let Some((k, done_before)) = self.root_queues.lock()[route_index].1.pop_front() else {
                break;
            };
            self.evaluate_root(&k, done_before);
        }
    }

    /// Evaluates the root `k` on this thread; `done_before`: it was done before the evaluation.
    fn evaluate_root(&self, k: &SkyKey, done_before: bool) {
        let r = self.eval_dep(k, None);
        // Scheduling above starts concurrent evaluation, so a key that is a dependency of
        // an earlier key may have become done while this loop was running. Avoid reporting
        // it twice.
        if r.was_done && r.entry.is_done() && done_before {
            self.inform_progress_receiver_that_value_is_done(k, &r.entry);
        }
    }

    /// Java: a stallable key's runnable waits in `queuedPendingGoAhead` until the go-ahead.
    /// Called by the thread that claimed `key`, before it computes it; returns whether it may
    /// compute it (false: the gate let it go without the go-ahead, or the evaluation stops).
    ///
    /// PORT: blocking engine (see [`crate::stall_gate`]). The thread gives back its pool slot
    /// while it waits, in a forced block (`managed_block(true, ..)`: its pool starts a worker for
    /// the queued tasks whatever the thread cap), and when roots are left that no root task has
    /// taken, its park has a root task queued for them ([`Run::wake_if_stuck`]): the analysis of
    /// the other roots, whose conclusion gives the go-ahead, must not wait for this thread.
    // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:101 MultiExecutorQueueVisitor.execute
    fn stall_until_go_ahead<T>(
        &self,
        gate: &crate::stall_gate::StallGate,
        compute: impl FnOnce(bool) -> T,
    ) -> T {
        use crate::stall_gate::StallGateState;
        if gate.state() == StallGateState::Open {
            return compute(true);
        }
        // Java's evaluation quiesces when nothing but the queued stallable runnables is
        // left: they never run (no analysis can conclude any more, so no go-ahead comes) and
        // the evaluation ends with their parents not done. Here the waiters are let go
        // without running when the evaluation is quiescent ([`Activity`], decided at the
        // transitions, never by time). (Example: a server's second build with the same
        // `--invocation_id`: `BUILD_ID` is unchanged, so a dirty BuildDriverKey is checked
        // dep by dep without running its function, reaches a dirty completion key, and no
        // driver posts the analysis conclusion that gives the go-ahead.) The wait wakes up
        // at intervals only to see an abort or an interrupt, and, as a watchdog, crashes the
        // evaluation if for ten minutes no thread ran and no node finished while it is not
        // quiescent.
        // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:101 MultiExecutorQueueVisitor.execute
        #[cfg(not(test))]
        let watchdog: std::time::Duration = std::time::Duration::from_secs(600);
        #[cfg(test)]
        let watchdog: std::time::Duration = gate
            .watchdog_for_testing
            .lock()
            .or(*WATCHDOG_FOR_TESTING.lock())
            .unwrap_or(Duration::from_secs(600));
        let token = self.park(Parked::Gate);
        let mut last_completions = self.completions.load(Ordering::SeqCst);
        let mut last_progress = std::time::Instant::now();
        // PORT: no Java counterpart (blocking engine, deleted in stage 7). Invariant: a stalled
        // key's wait never holds a pool slot, and its pool may start a worker beyond the thread
        // cap, so the work that gives the go-ahead always has a thread.
        let state = managed_block(true, || {
            loop {
                let state = gate.wait(IN_FLIGHT_INTERRUPT_POLL);
                if state != StallGateState::Closed
                    || self.aborting.load(Ordering::SeqCst)
                    || self.ev.interrupted.load(Ordering::SeqCst)
                {
                    break state;
                }
                // Progress: a node finished, or a thread of the evaluation runs (a node that takes
                // longer than the watchdog's time is a valid build; review round 5, R5-4). The
                // watchdog fires only when no thread has run and nothing finished for its whole time
                // although the evaluation is not quiescent, which the exact rule rules out.
                let completions = self.completions.load(Ordering::SeqCst);
                if completions != last_completions || self.activity.lock().running > 0 {
                    last_completions = completions;
                    last_progress = std::time::Instant::now();
                } else if last_progress.elapsed() > watchdog {
                    // A crash of the evaluation (rethrown by `evaluate`, as a function's crash is),
                    // not a panic of this thread: the key still gets an outcome below (`Aborted`),
                    // so that the threads waiting for it wake up and the evaluation ends.
                    self.note_crash(Box::new(format!(
                        "stall gate: no progress for {watchdog:?} although the evaluation is not \
                     quiescent: {}",
                        self.describe_activity()
                    )));
                    break StallGateState::Released;
                }
            }
        });
        self.unpark(token);
        compute(state == StallGateState::Open)
    }

    /// Computes or waits for `key` on the current thread, and tells
    /// whether the key was done when it was asked for. `requester` is the node whose function
    /// asked for `key` (`None` for a top-level key): it is registered as a reverse dep of `key`
    /// (Java: `enqueueChild`), and signals itself if `key` is done (Java: `signalDep` on
    /// `DONE`).
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:171 Evaluate.enqueueChild
    pub(crate) fn eval_dep(&self, key: &SkyKey, requester: Option<&Requester<'_>>) -> Requested {
        match self.eval_dep_step(key, requester, false) {
            DepStep::Requested(requested) => requested,
            DepStep::Wait(..) => {
                unreachable!("only a batch's registration leaves a dep to wait for")
            }
        }
    }

    /// [`Run::eval_dep`], or with `batch` the registration of one key of a batch over
    /// restartable keys ([`Run::eval_restartable_batch`]): a key that is not done and has no
    /// outcome is enqueued (a blocking one claimed and left unstarted, as a restartable node's
    /// registration does) and returned to be waited for, with the batch's other keys, by one
    /// park.
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:171 Evaluate.enqueueChild
    fn eval_dep_step(
        &self,
        key: &SkyKey,
        requester: Option<&Requester<'_>>,
        batch: bool,
    ) -> DepStep {
        let (canon_key, node) = match requester {
            // A dep of the requester's last build must be in the graph (deletion takes the
            // reverse transitive closure). Reached from the dirty check (Java's
            // `handleKnownChildrenForDirtyNode`); an old dep re-requested by the function was
            // already looked up in `Environment::lookup`, which fails with Java's commit-time
            // text.
            // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:394 Evaluate.handleKnownChildrenForDirtyNode
            Some(r) if r.old_deps.contains(key) => {
                check_not_null!(
                    self.ev.graph.get_if_present_canonical(key),
                    "Dirty parent had missing child (child={:?}, parent={:?} {:?})",
                    key,
                    r.key,
                    r.node.lock().entry
                )
            }
            _ => self.ev.graph.create_if_absent_canonical(key),
        };
        let key = &canon_key;
        // The event of the call below for the graph listener of tests (Java's
        // NotifyingNodeEntry), computed only when one is installed.
        let listened =
            self.ev
                .graph
                .listeners_for_testing
                .is_installed()
                .then(|| match requester {
                    Some(r) if r.old_deps.contains(key) => (
                        crate::graph_listener::EventType::CheckIfDone,
                        Context::Key(r.key.clone()),
                    ),
                    Some(r) => (
                        crate::graph_listener::EventType::AddReverseDep,
                        Context::Key(r.key.clone()),
                    ),
                    None => (
                        crate::graph_listener::EventType::AddReverseDep,
                        Context::Null,
                    ),
                });
        if let Some((listened_call, listened_context)) = &listened {
            self.ev.graph.listeners_for_testing.notify(
                key,
                *listened_call,
                crate::graph_listener::Order::Before,
                listened_context.clone(),
            );
        }
        let mut state = node.lock();
        let dependency_state = match requester {
            None => state.entry.add_reverse_dep_and_check_if_done(None),
            Some(r) if r.old_deps.contains(key) => state
                .entry
                .check_if_done_for_dirty_reverse_dep(r.key.clone()),
            Some(r) => state
                .entry
                .add_reverse_dep_and_check_if_done(Some(r.key.clone())),
        };
        // The AFTER event for the graph listener of tests, once the node's lock is released.
        let notify_after = || {
            if let Some((listened_call, listened_context)) = &listened {
                self.ev.graph.listeners_for_testing.notify(
                    key,
                    *listened_call,
                    crate::graph_listener::Order::After,
                    listened_context.clone(),
                )
            }
        };
        if dependency_state != DependencyState::Done && self.ev.is_restartable(key) {
            // PORT: blocking engine (deleted in stage 7; restart plan r9 section 6, state 1): a
            // blocking request of a restartable node that is not done enqueues it, as Java's
            // registration does (`enqueueChild`, NEEDS_SCHEDULING), and parks until it has an
            // outcome, where Java's function returns null.
            let submit =
                dependency_state == DependencyState::NeedsScheduling && self.enqueue_progress(key);
            drop(state);
            notify_after();
            if submit {
                self.submit_node_task(key);
            }
            if batch {
                return DepStep::Wait(key.clone(), node);
            }
            let entry = self
                .park_for_outcomes(&[(key.clone(), node)], requester)
                .pop()
                .expect("one entry per key");
            return DepStep::Requested(Requested {
                entry,
                was_done: false,
            });
        }
        match dependency_state {
            DependencyState::Done => {
                let snapshot = state.snapshot().expect("done entry has a snapshot");
                drop(state);
                notify_after();
                if let Some(r) = requester {
                    notify_graph_listener!(
                        self.ev.graph,
                        r.key,
                        Signal,
                        Before,
                        Context::Key(key.clone())
                    );
                    let mut parent = r.node.lock();
                    parent.entry.signal_dep(snapshot.version, Some(key));
                    drop(parent);
                    notify_graph_listener!(
                        self.ev.graph,
                        r.key,
                        Signal,
                        After,
                        Context::Key(key.clone())
                    );
                }
                DepStep::Requested(Requested {
                    entry: snapshot,
                    was_done: true,
                })
            }
            DependencyState::NeedsScheduling if batch => {
                // Pushed with the batch's restartable keys, in batch order (restart plan r9
                // section 6, state 1: a blocking batch over restartable keys).
                let submit = self.schedule_child_under_lock(key, &mut state);
                drop(state);
                notify_after();
                if submit {
                    self.submit_node_task(key);
                }
                DepStep::Wait(key.clone(), node)
            }
            DependencyState::NeedsScheduling => {
                state.claim();
                drop(state);
                notify_after();
                self.enqueue_evaluation(key);
                let entry = self.compute_claimed_dep(key, &node);
                DepStep::Requested(Requested {
                    entry,
                    was_done: false,
                })
            }
            DependencyState::AlreadyEvaluating if batch => {
                if let Some(outcome) = state.outcome_entry() {
                    drop(state);
                    notify_after();
                    return DepStep::Requested(Requested {
                        entry: outcome,
                        was_done: false,
                    });
                }
                // Its owner evaluates it, or the task of another registration's unstarted claim.
                check_state!(
                    state.owner().is_some(),
                    "node in flight from an earlier evaluation: {:?} {:?}",
                    key,
                    state.entry
                );
                drop(state);
                notify_after();
                DepStep::Wait(key.clone(), node)
            }
            DependencyState::AlreadyEvaluating => {
                if self.take_unstarted_claim(&mut state) {
                    drop(state);
                    notify_after();
                    // The registration that claimed it enqueued it (`register_done_deps`).
                    let entry = self.compute_claimed_dep(key, &node);
                    return DepStep::Requested(Requested {
                        entry,
                        was_done: false,
                    });
                }
                if let Some(outcome) = state.outcome_entry() {
                    drop(state);
                    notify_after();
                    // It ended in this evaluation without finishing.
                    return DepStep::Requested(Requested {
                        entry: outcome,
                        was_done: false,
                    });
                }
                check_state!(
                    state.owner().is_some(),
                    "node in flight from an earlier evaluation: {:?} {:?}",
                    key,
                    state.entry
                );
                drop(state);
                notify_after();
                let entry = self.wait_for(
                    key,
                    &node,
                    requester.map(|r| r.key),
                    requester.map(|r| r.node),
                );
                if entry.kind == DoneKind::Rewound && requester.is_none() {
                    // Rewound after its commit, and nothing evaluates it: a root is requested
                    // anew now. A requester reads it as `DoneKind::Rewound` says: a function as
                    // a missing value (`Environment`'s requests), a dirty check as the signal of
                    // the commit (`maybe_handle_dirty_node`).
                    return DepStep::Requested(self.eval_dep(key, None));
                }
                DepStep::Requested(Requested {
                    entry,
                    was_done: false,
                })
            }
        }
    }

    /// Parks a blocking frame until each of `waits` has an outcome in this evaluation, or the
    /// evaluation aborts or is interrupted: the wait of restart plan r9 section 6, state 1. The
    /// deps were registered with the requester (it is their reverse dep) and enqueued. The park
    /// gives the slot back, forced and with the continue flag ([`managed_block_parked`]), so
    /// that the worker in its place continues this worker's deque; the commit that makes the
    /// requester's node ready pushes the park's resume
    /// ([`Run::signal_parents_and_enqueue_if_ready`]), and the frame goes on on the slot its
    /// taker lends. A wait that ends otherwise returns by the wait for a free slot. The entry of
    /// a dep whose wait ended without an outcome is undone (aborted or interrupted), or rewound
    /// for a blocking dep that lost its owner without one (as [`Run::wait_for`] answers).
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7): Java's function returns
    /// null, and the node runs again when its last dep signals it
    /// (ParallelEvaluatorContext.java:120-127).
    fn park_for_outcomes(
        &self,
        waits: &[(SkyKey, NodeRef)],
        requester: Option<&Requester<'_>>,
    ) -> Vec<Arc<DoneEntry>> {
        let token = self.park(Parked::Outcomes(waits.to_vec()));
        #[cfg(test)]
        if requester
            .is_some_and(|r| self.ev.force_cycle_release_for_testing.lock().as_ref() == Some(r.key))
        {
            let activity = self.activity.lock();
            self.release_cycle(&activity);
        }
        let _frame = ParkedFrame::enter(self);
        // The requester's lock is held until the park's ticket is recorded: a commit that
        // signals the requester takes that lock first, so it finds the ticket (step 4). Lock
        // order: a node's lock, then the pool's state (the pool locks no node).
        let requester_key = requester.map(|r| r.key);
        let requester_state = requester.map(|r| (r.key, r.node.lock()));
        let entries = managed_block_parked(true, move |ticket| {
            if let Some((requester_key, state)) = requester_state {
                // A node whose deps have all signalled is not resumed by a commit: the frame
                // returns by the wait for a slot once their outcomes are published.
                if !ticket.is_inert() && state.entry.has_unsignaled_deps() {
                    self.record_ticket(requester_key, ticket);
                }
                drop(state);
            }
            waits
                .iter()
                .map(|(key, node)| self.wait_for_state1_outcome(key, node, requester_key))
                .collect::<Vec<_>>()
        });
        if let Some(r) = requester {
            self.drop_ticket(r.key);
        }
        self.unpark(token);
        entries
    }

    /// Records a parked frame's ticket under its node (`parked_tickets`).
    fn record_ticket(&self, key: &SkyKey, ticket: &ResumeTicket) {
        let mut tickets = self.parked_tickets.lock();
        if tickets.insert(key.clone(), ticket.clone()).is_none() {
            self.parked_ticket_count.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// Takes the ticket recorded under `key`, if any; takes no lock when none is recorded.
    fn take_ticket(&self, key: &SkyKey) -> Option<ResumeTicket> {
        if self.parked_ticket_count.load(Ordering::SeqCst) == 0 {
            return None;
        }
        let mut tickets = self.parked_tickets.lock();
        let ticket = tickets.remove(key);
        if ticket.is_some() {
            self.parked_ticket_count.fetch_sub(1, Ordering::SeqCst);
        }
        ticket
    }

    /// Forgets the ticket recorded under `key` once its park is over.
    fn drop_ticket(&self, key: &SkyKey) {
        self.take_ticket(key);
    }

    /// The wait of one dep of a state-1 park ([`Run::park_for_outcomes`]): its outcome, or an
    /// undone entry once the evaluation aborts or is interrupted. A restartable node between
    /// runs has no owner by design, so for it "no owner" does not end the wait (restart plan r9
    /// section 6, state 1, the wait condition); for a blocking dep it does, as in
    /// [`Node::wait_for_outcome_noting`]. A wait the cycle release ends answers as
    /// [`Run::released_answer`] does.
    fn wait_for_state1_outcome(
        &self,
        key: &SkyKey,
        node: &NodeRef,
        requester: Option<&SkyKey>,
    ) -> Arc<DoneEntry> {
        let stop = || {
            self.aborting.load(Ordering::SeqCst)
                || self.ev.interrupted.load(Ordering::SeqCst)
                || self.is_released(key)
        };
        let owner_none_ends = !self.ev.is_restartable(key);
        match node.wait_for_outcome_or_stop(owner_none_ends, &stop, IN_FLIGHT_INTERRUPT_POLL) {
            OutcomeWait::Outcome(entry) => entry,
            OutcomeWait::NoOwner => Arc::new(DoneEntry::undone(DoneKind::Rewound)),
            OutcomeWait::Stopped => {
                if self.ev.interrupted.load(Ordering::SeqCst) {
                    self.saw_interrupt.store(true, Ordering::SeqCst);
                    Arc::new(DoneEntry::undone(DoneKind::Interrupted))
                } else if self.aborting.load(Ordering::SeqCst) {
                    Arc::new(DoneEntry::undone(DoneKind::Aborted))
                } else {
                    self.released_answer(key, node, requester)
                }
            }
            OutcomeWait::CheckCycle => unreachable!("only `wait_for_outcome_noting` asks for it"),
        }
    }

    /// A blocking batch with at least one restartable key that is not done (restart plan r9
    /// section 6, state 1, "A blocking batch over restartable keys"): the done keys are
    /// registered first, in order; then every other key is registered and enqueued in batch
    /// order (a restartable key as its node task, a blocking key claimed unstarted with its
    /// task; each on the pool Java chooses for it), and the requester parks once for all of
    /// them ([`Run::park_for_outcomes`]).
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7): Java's function returns
    /// null and its registration enqueues the children in that order
    /// (AbstractParallelEvaluator.java:762-771).
    fn eval_restartable_batch(
        &self,
        keys: &[SkyKey],
        pending: Vec<usize>,
        requester: Option<&Requester<'_>>,
    ) -> Vec<Requested> {
        let mut results: Vec<Option<Requested>> = keys.iter().map(|_| None).collect();
        let mut p_idx = 0;
        for (i, r) in results.iter_mut().enumerate() {
            if pending.get(p_idx) == Some(&i) {
                p_idx += 1;
            } else {
                *r = Some(self.eval_dep(&keys[i], requester));
            }
        }
        // The wait graph learns that this frame waits for the batch before any key is enqueued,
        // so that a task of a blocking key that asks for a key on this thread's stack sees the
        // cycle (as `eval_batch` records it). A record that closes a cycle at once: each key is
        // requested on its own instead, where each wait detects its own cycle.
        let me = std::thread::current().id();
        let closes_cycle = {
            let set: FastHashSet<SkyKey> = pending.iter().map(|&i| keys[i].clone()).collect();
            let mut w = self.ev.waits.lock();
            let frames = w.stacks.get(&me).map_or(0, Vec::len);
            w.waiting
                .entry(me)
                .or_default()
                .push((frames, WaitKeys::Many(set)));
            let found = Self::find_cycle(&w, me, usize::MAX) == CycleSearch::Cycle;
            if found && let Some(v) = w.waiting.get_mut(&me) {
                v.pop();
            }
            found
        };
        if closes_cycle {
            for &i in &pending {
                results[i] = Some(self.eval_dep(&keys[i], requester));
            }
            return results.into_iter().map(|r| r.expect("filled")).collect();
        }
        let mut waits: Vec<(usize, SkyKey, NodeRef)> = vec![];
        for &i in &pending {
            match self.eval_dep_step(&keys[i], requester, true) {
                DepStep::Requested(requested) => results[i] = Some(requested),
                DepStep::Wait(key, node) => waits.push((i, key, node)),
            }
        }
        let to_wait: Vec<(SkyKey, NodeRef)> = waits
            .iter()
            .map(|(_, key, node)| (key.clone(), node.clone()))
            .collect();
        let entries = if to_wait.is_empty() {
            vec![]
        } else {
            self.park_for_outcomes(&to_wait, requester)
        };
        if let Some(v) = self.ev.waits.lock().waiting.get_mut(&me) {
            v.pop();
        }
        for ((i, _, _), entry) in waits.into_iter().zip(entries) {
            results[i] = Some(Requested {
                entry,
                was_done: false,
            });
        }
        results.into_iter().map(|r| r.expect("filled")).collect()
    }

    /// Java: `NodeEntryVisitor.enqueueEvaluation`'s progress bookkeeping.
    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:233 NodeEntryVisitor.innerEnqueueEvaluation
    fn enqueue_evaluation(&self, key: &SkyKey) {
        self.enqueue_progress(key);
    }

    /// [`Run::enqueue_evaluation`]: false when the evaluation prevents new evaluations (Java
    /// returns there without handing the runnable to its executor).
    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:233 NodeEntryVisitor.innerEnqueueEvaluation
    fn enqueue_progress(&self, key: &SkyKey) -> bool {
        if self.aborting.load(Ordering::SeqCst) {
            // If an error happens in nokeep_going mode, we still want to mark these nodes as
            // inflight, otherwise cleanup will not happen properly.
            self.progress().enqueue_after_error(key);
            return false;
        }
        self.progress().enqueueing(key);
        true
    }

    /// Java's `NodeEntryVisitor.enqueueEvaluation(key, ...)` in the restartable mode: the
    /// progress receiver is told, and the key's task ([`Run::run_node_task`]) goes to the pool
    /// Java chooses for the key, unless the evaluation prevents new evaluations.
    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:233 NodeEntryVisitor.innerEnqueueEvaluation
    fn enqueue_node_task(&self, key: &SkyKey) {
        if self.enqueue_progress(key) {
            self.submit_node_task(key);
        }
    }

    /// Hands `key`'s task to its pool, counted ([`Run::count_task`]) before it is handed on.
    /// Called once the progress receiver was told ([`Run::enqueue_progress`]). A stallable key's
    /// task is handed on with the stall flag (NodeEntryVisitor.java:256-259): held until the
    /// go-ahead (MultiExecutorQueueVisitor.java:100-111), or dropped unrun at a quiescence
    /// without it, the node then left in flight as Java's never-launched runnable leaves it.
    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:243 NodeEntryVisitor.innerEnqueueEvaluation
    fn submit_node_task(&self, key: &SkyKey) {
        let route = self
            .visitor
            .get()
            .expect("tasks are handed on once the roots are")
            .route(key);
        self.count_task();
        let key = key.clone();
        self.submit_counted(route, move |run| {
            run.run_node_task(&key);
            run.ev.unregister_thread();
        });
    }

    /// The task of a key enqueued in the restartable mode: a restartable node's run
    /// ([`Run::evaluate_restartable`]), or the computation of a blocking key that a
    /// restartable node's registration claimed and left unstarted.
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:415 Evaluate.run
    fn run_node_task(&self, key: &SkyKey) {
        // Java: a task that starts once the visitor blocks new actions returns unrun
        // (AbstractQueueVisitor.java:429-433); the node stays in flight.
        if self.aborting.load(Ordering::SeqCst) || self.visitor_blocks_new_actions() {
            return;
        }
        // Java: graph.get(null, Reason.EVALUATION, skyKey); a missing node is only expected for
        // a key that supports partial reevaluation (AbstractParallelEvaluator.java:418-422).
        let node = check_not_null!(self.ev.graph.get_if_present(key), "{:?}", key);
        if !self.ev.is_restartable(key) {
            // PORT: blocking engine (deleted in stage 7). The registration that enqueued this
            // blocking key claimed it unstarted (`schedule_child_under_lock`): whoever needs it
            // first evaluates it (`take_unstarted_claim`), this task if nobody did.
            let mut state = node.lock();
            if self.take_unstarted_claim(&mut state) {
                drop(state);
                self.compute_claimed(key, &node);
            }
            return;
        }
        // Java: WrappedRunnable.run: addJob, then blockNewActions, so that a thread racing to
        // interrupt the in-flight work either finds this job or this job sees the abort.
        let _job = self.ev.add_job();
        if self.ev.interrupted.load(Ordering::SeqCst) {
            self.saw_interrupt.store(true, Ordering::SeqCst);
            return;
        }
        if self.aborting.load(Ordering::SeqCst) || self.visitor_blocks_new_actions() {
            return;
        }
        if let Err(payload) =
            catch_unwind(AssertUnwindSafe(|| self.evaluate_restartable(key, &node)))
        {
            // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:548 Evaluate.run
            // Programmer error (most likely NPE or a failed precondition in a SkyFunction).
            // Output some context together with the exception.
            let reverse_deps: Vec<SkyKey> = {
                let state = node.lock();
                if state.entry.is_done() {
                    vec![]
                } else {
                    state
                        .entry
                        .get_in_progress_reverse_deps()
                        .into_iter()
                        .collect()
                }
            };
            let msg = prepare_crash_message(key, &reverse_deps);
            self.note_crash(wrap_crash(msg, payload));
        }
        self.completions.fetch_add(1, Ordering::SeqCst);
    }

    /// One run of a restartable node: Java's `Evaluate.run`. The function's requests only read
    /// the graph (the restartable branch of `Environment`'s lookups); after it returns, its new
    /// deps are registered in Java's order ([`Run::resolve`],
    /// [`Run::register_deps_after_restartable_run`]) and the node runs again when the last of
    /// them signals it ([`Run::signal_parents_and_enqueue_if_ready`]).
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:415 Evaluate.run
    fn evaluate_restartable(&self, key: &SkyKey, node: &NodeRef) {
        // Java: graph.get(null, Reason.EVALUATION, skyKey), which the notifying graph of tests
        // reports as EVALUATE (NotifyingHelper.java:89-90).
        notify_graph_listener!(self.ev.graph, key, Evaluate, Before, Context::Entry);
        // PORT: Java's `!nodeEntry.isReadyToEvaluate()` check is for partial reevaluation (not
        // ported): a restartable node is enqueued ready. The test hook still sees the call.
        notify_graph_listener!(self.ev.graph, key, IsReady, Before, Context::Entry);
        // A dirty restartable node checks its old deps in Java's form: each group's deps are
        // enqueued and the node returns, and the last dep's signal enqueues it again
        // (`maybe_handle_dirty_node`, `handle_known_children_for_dirty_node`).
        let dirty_outcome = {
            let _state = StateGuard::new(self.progress(), key, NodeState::CheckDirty);
            let outcome = self.maybe_handle_dirty_node(key, node);
            if let DirtyOutcome::AlreadyProcessed(_) = &outcome
                && self.get_lifecycle_state(key, node) == LifecycleState::Done
            {
                self.progress().change_pruned(key);
            }
            outcome
        };
        if let DirtyOutcome::AlreadyProcessed(_) = dirty_outcome {
            return;
        }
        // Java's `oldDeps`, with the deps registered before a reset (see `evaluate_node_once`).
        let old_deps: IndexSet<SkyKey> = {
            let mut state = node.lock();
            let mut old_deps = state.entry.get_all_remaining_dirty_direct_deps();
            old_deps.extend(state.entry.get_reset_direct_deps());
            old_deps
        };
        let function = self.function_for(key, node);
        let env = {
            let _state = StateGuard::new(self.progress(), key, NodeState::InitializingEnvironment);
            let previously_requested_deps = node.lock().entry.get_temporary_direct_deps().clone();
            match Environment::create(
                self,
                key,
                node,
                &*function,
                previously_requested_deps,
                old_deps,
            ) {
                Ok(env) => env,
                Err(_undone_previously_requested_deps) => {
                    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:448 Evaluate.run
                    self.handle_undone_previously_requested_dep(key, node);
                    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:799 Evaluate.handleUndonePreviouslyRequestedDep
                    self.enqueue_node_task(key);
                    return;
                }
            }
        };
        let mut env = env;
        self.ev.computed.fetch_add(1, Ordering::Relaxed);
        if let Some(recorded) = &mut *self.ev.recorded_computed_keys.lock() {
            recorded.push(key.clone());
        }
        let r = {
            // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:466 Evaluate.run
            let _s = Profiler::instance().profile(ProfilerTask::SKYFUNCTION, key.function_name().0);
            let _state = StateGuard::new(self.progress(), key, NodeState::Compute);
            function.compute(key, &mut env)
        };
        // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:569 Evaluate.run
        if let Ok(Some(value)) = &r
            && let Some(reset) = value.downcast_ref::<Reset>()
        {
            drop(env);
            if node.lock().entry.has_unsignaled_deps() {
                // This is a partial reevaluation. It is not safe to reset the node because a dep
                // may be racing to signal it.
                return;
            }
            self.dirty_rewind_graph_and_reset_entry(key, node, reset);
            self.state_cache.invalidate(key);
            // PORT: Java's `cancelExternalDeps(env)` has nothing to cancel here: every future
            // of the run is done (`Environment::depend_on_future` waits for it, or records it
            // only once it is done).
            // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:578 Evaluate.run
            self.enqueue_node_task(key);
            return;
        }
        let outcome = self.resolve(key, node, env, r);
        // PORT: blocking engine (deleted in stage 7): a commit is published, after its signals
        // (`signal_parents_and_enqueue_if_ready` in `resolve`), for the blocking requesters that
        // read a node's outcome. A run that ends otherwise publishes nothing: the node is
        // between runs, or stays in flight.
        if outcome.is_done() {
            node.publish_outcome(outcome);
        }
    }

    /// Registers a restartable node's new deps after its function returned `None` (in
    /// keep_going also: threw with values missing) without a child error: Java's
    /// `Evaluate.run` from `env.addTemporaryDirectDepsTo(nodeEntry)` on. A dep that needs
    /// scheduling is enqueued, and the node is enqueued again when the last of its deps signals
    /// it, possibly by a dep found done here (`enqueueChild`). Nothing of the node is touched
    /// after the last registration: another thread may already run it again.
    ///
    /// Returns the commit's snapshot when the run requested no new dep (the node is built from
    /// its children's errors), else an undone entry that is not published.
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:693 Evaluate.run
    fn register_deps_after_restartable_run(
        &self,
        key: &SkyKey,
        node: &NodeRef,
        mut st: EnvState,
        listener: crate::environment::EnvListener<'_>,
    ) -> Arc<DoneEntry> {
        // Add all the newly requested dependencies to the temporary direct deps. Note that
        // newDirectDeps does not contain any elements in common with the already existing
        // temporary direct deps.
        // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:696 Evaluate.run
        let new_deps = std::mem::take(&mut st.new_deps);
        let group_sizes = std::mem::take(&mut st.new_dep_group_sizes);
        {
            let mut state = node.lock();
            let mut it = new_deps.iter();
            for &size in &group_sizes {
                let group: Vec<SkyKey> = it.by_ref().take(size).map(|d| d.key.clone()).collect();
                state.entry.add_temporary_direct_dep_group(group);
            }
        }
        // If the key does not support partial reevaluation and there were no newly requested
        // dependencies, then at least one of them was in error or there is a bug in the
        // SkyFunction implementation. The environment has collected its errors, so we just order
        // it to be built.
        // PORT: Java's `externalDeps == null` holds: in a restartable function
        // `Environment::depend_on_future` waits for its future within the run, or ends with
        // `Interrupted` (stage 0b-3 brings external deps to the restartable mode).
        // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:703 Evaluate.run
        if new_deps.is_empty() {
            check_state!(
                !st.child_error_infos.is_empty(),
                "Evaluation of SkyKey failed and no dependencies were requested: {:?} {:?}",
                key,
                node.lock().entry
            );
            // If the child error was catastrophic, committing this parent to the graph is not
            // necessary, but since we don't do error bubbling in catastrophes, it doesn't violate
            // any invariants either.
            let events = listener.report_events_for_commit(node, &st.requested);
            let (reverse_deps, snapshot) = self.commit_and_get_parents(
                key,
                node,
                None,
                None,
                &st.child_error_infos,
                events,
                &st.old_deps,
            );
            self.signal_parents_and_enqueue_if_ready(key, &reverse_deps, snapshot.version);
            return snapshot;
        }
        // We want to split apart the dependencies that existed for this node the last time we did
        // an evaluation and those that were introduced in this evaluation. To be clear, the prefix
        // "newDeps" refers to newly discovered this time around after a SkyFunction#compute call
        // and not to be confused with the oldDeps variable which refers to the last evaluation,
        // i.e. a prior call to ParallelEvaluator#eval.
        // Java's `oldDeps` are the deps of the last build only; the environment's `old_deps`
        // also hold the deps registered before a reset (see `evaluate_node_once`), which Java
        // keeps apart (`resetDeps` below). The node is between its run and this registration,
        // so its remaining dirty deps are those its run started with.
        // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:731 Evaluate.run
        let old_deps: IndexSet<SkyKey> = node.lock().entry.get_all_remaining_dirty_direct_deps();
        check_state!(
            old_deps.iter().all(|k| st.old_deps.contains(k)),
            "{:?}: deps of the last build {:?} not among the run's old deps {:?}",
            key,
            old_deps,
            st.old_deps
        );
        let (
            new_deps_that_were_in_the_last_evaluation,
            new_deps_that_werent_in_the_last_evaluation,
        ): (Vec<_>, Vec<_>) = new_deps
            .into_iter()
            .partition(|d| old_deps.contains(&d.key));
        // Java: graph.createIfAbsentBatchAsync(skyKey, Reason.RDEP_ADDITION,
        // newDepsThatWerentInTheLastEvaluation).
        let new_nodes: Vec<(SkyKey, NodeRef)> = new_deps_that_werent_in_the_last_evaluation
            .into_iter()
            .map(|d| match d.node {
                // The node the request read, if it is still the graph's: a node that left the
                // graph since (`--heuristically_drop_nodes`) is created anew without a note, as
                // Java's `createIfAbsentBatch` does at this point (DepRegistration::ReturnedNull,
                // `Run::graph_node_for_registration`).
                Some(n)
                    if self
                        .ev
                        .graph
                        .get_if_present(&d.key)
                        .is_some_and(|in_graph| NodeRef::ptr_eq(&in_graph, &n)) =>
                {
                    (d.key, n)
                }
                _ => self.ev.graph.create_if_absent_canonical(&d.key),
            })
            .collect();
        let reset_deps: HashSet<SkyKey> = node
            .lock()
            .entry
            .get_reset_direct_deps()
            .into_iter()
            .collect();
        // Due to multi-threading, either the following call to handleKnownChildrenForDirtyNode or
        // the enqueueChild loop may cause the current node to be re-enqueued (and evaluated) if
        // all new children of this node are already done. Therefore, the rest of this method
        // cannot assume that the node is dirty.
        // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:753 Evaluate.run
        let known: Vec<SkyKey> = new_deps_that_were_in_the_last_evaluation
            .into_iter()
            .map(|d| d.key)
            .collect();
        self.handle_known_children_for_dirty_node(
            key, node, &known, /* enqueue_parent_if_ready= */ true,
        );
        // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:761 Evaluate.run
        for (dep_key, dep_node) in &new_nodes {
            self.enqueue_child(
                key,
                node,
                dep_key,
                dep_node,
                /* dep_already_exists= */ reset_deps.contains(dep_key),
                /* enqueue_parent_if_ready= */ true,
            );
        }
        // Do not put any code here! Any code here can race with a re-evaluation of this same node
        // in another thread.
        Arc::new(DoneEntry::awaiting_deps(DoneKind::Pending))
    }

    /// Notes the reverse dep from the restartable node `key` to `child`, then signals the node
    /// if the child is done (and enqueues the node if that made it ready) or enqueues the child
    /// if it needs scheduling. Returns whether the node was signalled and is ready.
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:171 Evaluate.enqueueChild
    fn enqueue_child(
        &self,
        key: &SkyKey,
        node: &NodeRef,
        child: &SkyKey,
        child_node: &NodeRef,
        dep_already_exists: bool,
        enqueue_parent_if_ready: bool,
    ) -> bool {
        check_state!(!node.is_done(), "{:?} {:?}", key, node.lock().entry);
        let listened_call = self.ev.graph.listeners_for_testing.is_installed().then(|| {
            if dep_already_exists {
                crate::graph_listener::EventType::CheckIfDone
            } else {
                crate::graph_listener::EventType::AddReverseDep
            }
        });
        if let Some(listened_call) = listened_call {
            self.ev.graph.listeners_for_testing.notify(
                child,
                listened_call,
                crate::graph_listener::Order::Before,
                Context::Key(key.clone()),
            );
        }
        let mut child_state = child_node.lock();
        let dependency_state = if dep_already_exists {
            child_state
                .entry
                .check_if_done_for_dirty_reverse_dep(key.clone())
        } else {
            child_state
                .entry
                .add_reverse_dep_and_check_if_done(Some(key.clone()))
        };
        let (child_version, submit) = match dependency_state {
            DependencyState::Done => (Some(child_state.entry.get_version()), false),
            DependencyState::AlreadyEvaluating => (None, false),
            DependencyState::NeedsScheduling => (
                None,
                self.schedule_child_under_lock(child, &mut child_state),
            ),
        };
        drop(child_state);
        if let Some(listened_call) = listened_call {
            self.ev.graph.listeners_for_testing.notify(
                child,
                listened_call,
                crate::graph_listener::Order::After,
                Context::Key(key.clone()),
            );
        }
        if submit {
            self.submit_node_task(child);
        }
        let Some(version) = child_version else {
            return false;
        };
        notify_graph_listener!(
            self.ev.graph,
            key,
            Signal,
            Before,
            Context::Key(child.clone())
        );
        let ready = node.lock().entry.signal_dep(version, Some(child));
        notify_graph_listener!(
            self.ev.graph,
            key,
            Signal,
            After,
            Context::Key(child.clone())
        );
        if ready && enqueue_parent_if_ready {
            // Java: evaluatorContext.getVisitor().enqueueEvaluation(skyKey, child).
            self.enqueue_node_task(key);
        }
        // PORT: the branch for a key that supports partial reevaluation (a dep seen not done by
        // the run and done now enqueues the parent) goes with partial reevaluation in the
        // evaluator, stage 0b-3; no restartable key supports it before then.
        ready
    }

    /// Re-registers the restartable node `key` with each of its deps of the last build in
    /// `known_children` (`enqueue_child` with the dep already existing). Returns whether the
    /// node was signalled and is ready.
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:390 Evaluate.handleKnownChildrenForDirtyNode
    fn handle_known_children_for_dirty_node(
        &self,
        key: &SkyKey,
        node: &NodeRef,
        known_children: &[SkyKey],
        enqueue_parent_if_ready: bool,
    ) -> bool {
        // Java: graph.getBatch(skyKey, Reason.ENQUEUING_CHILD, knownChildren), read before the
        // loop.
        let old_children: Vec<Option<NodeRef>> = known_children
            .iter()
            .map(|k| self.ev.graph.get_if_present(k))
            .collect();
        let mut parent_is_signalled_and_ready = false;
        for (direct_dep, direct_dep_entry) in known_children.iter().zip(old_children) {
            let direct_dep_entry = check_not_null!(
                direct_dep_entry,
                "Dirty parent had missing child (child={:?}, parent={:?} {:?})",
                direct_dep,
                key,
                node.lock().entry
            );
            parent_is_signalled_and_ready |= self.enqueue_child(
                key,
                node,
                direct_dep,
                &direct_dep_entry,
                /* dep_already_exists= */ true,
                enqueue_parent_if_ready,
            );
        }
        parent_is_signalled_and_ready
    }

    /// For a dep that answered `NEEDS_SCHEDULING` to a restartable node's registration, under
    /// the dep's lock that answered: tells the progress receiver that the dep is enqueued, and
    /// returns whether its task must be handed on ([`Run::submit_node_task`]) once the lock is
    /// released. A blocking dep is also claimed and marked unstarted, as `register_done_deps`
    /// does: whoever needs it first evaluates it (`take_unstarted_claim`), its task if nobody
    /// did.
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:213 Evaluate.enqueueChild
    fn schedule_child_under_lock(
        &self,
        child: &SkyKey,
        child_state: &mut crate::in_memory_graph::NodeState,
    ) -> bool {
        if self.ev.is_restartable(child) {
            return self.enqueue_progress(child);
        }
        // PORT: blocking engine (deleted in stage 7): the claim makes the blocking dep's
        // computation one thread's. It is enqueued (in flight) before the claim can be taken, or
        // another thread could finish the dep first and leave a done node in flight, which the
        // next evaluation deletes.
        child_state.claim();
        let submit = self.enqueue_progress(child);
        child_state.set_claimed_not_started(true);
        submit
    }

    /// A restartable root: Java's handling of a root by the evaluating thread. It becomes a
    /// reverse dep of nothing (`addReverseDepAndCheckIfDone(null)`), and is enqueued if it needs
    /// scheduling. A root that is done is reported to the progress receiver if it was done
    /// before the evaluation.
    // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:141 ParallelEvaluator.doMutatingEvaluation
    fn enqueue_restartable_root(&self, key: &SkyKey, done_before_evaluation: bool) {
        let (key, node) = self.ev.graph.create_if_absent_canonical(key);
        notify_graph_listener!(self.ev.graph, &key, AddReverseDep, Before, Context::Null);
        let dependency_state = node.lock().entry.add_reverse_dep_and_check_if_done(None);
        notify_graph_listener!(self.ev.graph, &key, AddReverseDep, After, Context::Null);
        match dependency_state {
            DependencyState::NeedsScheduling => self.enqueue_node_task(&key),
            DependencyState::Done => {
                // Scheduling above starts concurrent evaluation, so a key that is a dependency of
                // an earlier key may have become done while this loop was running. Avoid
                // reporting it twice.
                if done_before_evaluation && let Some(entry) = node.snapshot() {
                    self.inform_progress_receiver_that_value_is_done(&key, &entry);
                }
            }
            DependencyState::AlreadyEvaluating => {}
        }
    }

    /// Computes a key this thread claimed on a new thread, so that inline recursion depth stays
    /// bounded. The pool slot this thread holds passes to the new thread while this one waits.
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7; Java's stack does not
    /// grow with the depth of the graph). Invariant: the slot has one running holder at a time
    /// ([`WorkerSlot::hold`]): the new thread continues this thread's stack, and gives the slot
    /// back when it blocks.
    fn compute_on_fresh_thread(&self, key: &SkyKey, node: &NodeRef) -> Arc<DoneEntry> {
        let me = std::thread::current().id();
        {
            let mut w = self.ev.waits.lock();
            let frames = w.stacks.get(&me).map_or(0, Vec::len);
            w.waiting
                .entry(me)
                .or_default()
                .push((frames, WaitKeys::One(key.clone())));
        }
        self.ev.force_reserve_threads(1);
        let child_running = Arc::new(std::sync::atomic::AtomicUsize::new(1));
        self.thread_started();
        let slot = WorkerSlot::current();
        // It holds this thread's slot, so it runs in this thread's pool.
        let pool = POOL.with(Cell::get);
        // PORT: no Java counterpart (measurement; restart plan erratum 10, E1).
        let below = DEPTH_BELOW.with(Cell::get) + DEPTH.with(Cell::get);
        // PORT: no Java counterpart (blocking engine, deleted in stage 7; N-29): the frame that
        // requested `key`, its inline parent.
        let inline_parent = FRAMES
            .with(|f| f.borrow().last().cloned())
            .or_else(|| INLINE_PARENT_BELOW.with(|p| p.borrow().clone()));
        let r = std::thread::scope(|scope| {
            let join = child_running.clone();
            let slot = slot.as_ref();
            let spawned = self.spawn(scope, move || {
                POOL.with(|p| p.set(pool));
                DEPTH_BELOW.with(|b| b.set(below));
                INLINE_PARENT_BELOW.with(|p| *p.borrow_mut() = inline_parent);
                let _exit = ThreadExit {
                    run: self,
                    join: Some(join),
                };
                // The thread stands for the worker whose slot it holds (restart plan r9 :919-948,
                // N-28; erratum 10 E4): its pushes go on that worker's deque, and its parks
                // record it.
                let r = match slot {
                    Some(slot) => slot.hold_as_worker(|| self.compute_claimed(key, node)),
                    None => self.compute_claimed(key, node),
                };
                self.ev.unregister_thread();
                r
            });
            match spawned {
                Ok(h) => {
                    // PORT: no Java counterpart (measurement; restart plan erratum 10, E1).
                    self.ev
                        .threads
                        .fresh_threads_started
                        .fetch_add(1, Ordering::SeqCst);
                    // The slot passed to the new thread; this one waits for it (not a block: it
                    // has no slot to give back).
                    let token = self.park(Parked::Join(child_running.clone()));
                    let r = h.join().unwrap_or_else(|p| resume_unwind(p));
                    self.unpark(token);
                    r
                }
                Err(e) => {
                    self.thread_exited(Some(&child_running));
                    // The key is claimed: finish it, or its waiters never wake. Java dies of an
                    // OutOfMemoryError ("unable to create native thread") here; crash likewise.
                    self.note_crash(Box::new(format!(
                        "OutOfMemoryError: unable to create evaluator thread for {key:?}: {e}"
                    )));
                    let outcome = Arc::new(DoneEntry::undone(DoneKind::Aborted));
                    node.publish_outcome(outcome.clone());
                    outcome
                }
            }
        });
        self.ev.release_threads(1);
        if let Some(v) = self.ev.waits.lock().waiting.get_mut(&me) {
            v.pop();
        }
        r
    }

    /// Computes a dep this thread claimed: on a task of the dep's own pool when this thread runs
    /// a task of another pool of the executor ([`Run::compute_in_pool`]); otherwise here, or on
    /// a fresh thread past the inline depth ([`Run::compute_on_fresh_thread`]).
    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:243 NodeEntryVisitor.innerEnqueueEvaluation
    fn compute_claimed_dep(&self, key: &SkyKey, node: &NodeRef) -> Arc<DoneEntry> {
        if let Some(route) = self.foreign_pool(key) {
            return self.compute_in_pool(key, node, route);
        }
        if DEPTH.with(Cell::get) >= self.ctx.max_inline_depth {
            self.compute_on_fresh_thread(key, node)
        } else {
            self.compute_claimed(key, node)
        }
    }

    /// The execution pool's route when `key` is an execution-phase key of a multi-pool executor
    /// with an execution pool and this thread runs a task of this run in another of its pools;
    /// `None` when this thread computes `key` itself.
    ///
    /// PORT: Java enqueues every key to the pool `NodeEntryVisitor.innerEnqueueEvaluation`
    /// chooses (NodeEntryVisitor.java:243-259: CPU-heavy keys to the CPU-heavy pool,
    /// execution-phase keys to the execution pool, the rest to the regular pool). Here only the
    /// execution-phase keys asked for from another pool go to their pool (engine re-check of
    /// 57j, N2: their order at one execution thread, and the action lanes). Not done: a key of
    /// the regular or CPU-heavy pool asked for from another pool is computed by its requester,
    /// as the blocking engine does for every dep; it goes to its pool when its function becomes
    /// restartable (docs/skyframe-restart.md section 4: stage 2 for loading keys, stage 3 for
    /// CPU-heavy configured targets, stage 6 for the rest), and the inline computation is
    /// deleted in stage 7. The reason: a
    /// hand-off parks the requester, and the worker its pool starts in its place takes the
    /// oldest task of the requester's deque (`fork_join_pool.rs` `take`), where Java's worker,
    /// which does not wait, goes on with its newest (review N-11 of the plan's revision 5). That
    /// would turn round the order at one thread of every batch above such a key, the action
    /// batches of an execution thread whose actions ask for a source file included.
    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:243 NodeEntryVisitor.innerEnqueueEvaluation
    fn foreign_pool(&self, key: &SkyKey) -> Option<Route> {
        let (run, here) = POOL.with(Cell::get)?;
        if run != self as *const Run<'_> as usize || here == ThreadPoolType::ExecutionPhase {
            return None;
        }
        match self.visitor.get()?.route(key) {
            // A stallable key's task keeps Java's stall flag: it waits in the stall queue without
            // a thread until the go-ahead (restart plan erratum 14).
            route @ Route::Pool {
                thread_pool_type: ThreadPoolType::ExecutionPhase,
                ..
            } => Some(route),
            _ => None,
        }
    }

    /// The evaluation's executor: the one its tasks go to, whose quiescence ends the evaluation.
    // Java: com/google/devtools/build/skyframe/ParallelEvaluatorContext.java:184 ParallelEvaluatorContext.getExecutor
    pub(crate) fn get_executor(&self) -> Arc<dyn QuiescingExecutor> {
        self.visitor
            .get()
            .expect("the evaluation's visitor is set before any function runs")
            .executor()
            .clone()
    }

    /// Computes a key this thread claimed on a counted task of the key's own pool, and waits for
    /// it. If the executor dropped the task without running it, nobody computes the key: its
    /// claim ends aborted (engine re-check 2 of 2026-12-13, N3). Java: a task the visitor refused
    /// is the visitor's error (AbstractQueueVisitor.java:332-339, :382-396), a task started once
    /// the visitor blocks new actions returns unrun (:429-433), and the evaluating thread's wait
    /// throws the error (:586).
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7). Java enqueues every key
    /// to its pool (`NodeEntryVisitor.innerEnqueueEvaluation`), so a pool's parallelism bounds
    /// the keys that run on it: `--jobs` bounds the actions of a merged build
    /// (QuiescingExecutorsImpl.getMergedAnalysisAndExecutionExecutor gives the execution-phase
    /// keys a pool of `executionParallelism` threads, the regular keys one of
    /// `analysisParallelism`). Inline, a dep would run on its requester's pool instead. As
    /// [`Run::compute_on_fresh_thread`], the task continues this thread's stack (its wait is in
    /// the wait-for graph); unlike it, this thread gives back its slot while it waits (a block:
    /// the task holds a slot of its own pool). Liveness: the task's pool starts a worker for it
    /// whatever the thread cap (as a fresh thread is reserved regardless of the cap), unless a
    /// worker is idle or the pool's slots are taken by threads that run. A stallable key's task
    /// waits in the stall queue until the go-ahead, without a thread (restart plan erratum 14;
    /// Java: MultiExecutorQueueVisitor.java:100-111); dropped unrun at a quiescence without the
    /// go-ahead, it gives [`HandedOff::Dropped`] and the key ends aborted, as a stalled key the
    /// gate lets go does.
    fn compute_in_pool(&self, key: &SkyKey, node: &NodeRef, route: Route) -> Arc<DoneEntry> {
        let me = std::thread::current().id();
        {
            let mut w = self.ev.waits.lock();
            let frames = w.stacks.get(&me).map_or(0, Vec::len);
            w.waiting
                .entry(me)
                .or_default()
                .push((frames, WaitKeys::One(key.clone())));
        }
        let hand_off = Arc::new(HandOff {
            outcome: Mutex::new(None),
            cv: Condvar::new(),
            pending: Arc::new(AtomicUsize::new(1)),
        });
        let sender = HandOffSender(Some(hand_off.clone()));
        let task_key = key.clone();
        let task_node = node.clone();
        self.count_task();
        let stalled = self.submit_counted(route, move |run| {
            let sender = sender;
            let r = catch_unwind(AssertUnwindSafe(|| {
                run.compute_claimed(&task_key, &task_node)
            }));
            run.ev.unregister_thread();
            sender.send(HandedOff::Computed(r));
        });
        self.apply(Wake {
            root_task: None,
            ensure_workers: true,
            drop_stalled: false,
        });
        // A task held until the go-ahead: this park asks for a root task, as a park at the gate
        // does (review of 58a, P14-1).
        let token = self.park_as(Parked::Join(hand_off.pending.clone()), stalled);
        let outcome = managed_block(false, || hand_off.wait());
        self.unpark(token);
        if let Some(v) = self.ev.waits.lock().waiting.get_mut(&me) {
            v.pop();
        }
        match outcome {
            HandedOff::Computed(Ok(entry)) => entry,
            HandedOff::Computed(Err(payload)) => resume_unwind(payload),
            HandedOff::Dropped => {
                // The key is claimed: finish it, or its waiters never wake (as for a fresh
                // thread that cannot start, `Run::compute_on_fresh_thread`).
                let outcome = Arc::new(DoneEntry::undone(DoneKind::Aborted));
                node.publish_outcome(outcome.clone());
                outcome
            }
        }
    }

    fn compute_claimed(&self, key: &SkyKey, node: &NodeRef) -> Arc<DoneEntry> {
        let me = std::thread::current().id();
        let generation;
        {
            let mut w = self.ev.waits.lock();
            // The claiming thread may have handed the key to this thread (depth guard).
            let mut state = node.lock();
            state.set_owner(Some(me));
            // Read under the claim: nothing claims the node again before it is committed and
            // rewound (review O-2 of 2026-12-12).
            generation = state.claim_generation();
            drop(state);
            let stack = w.stacks.entry(me).or_default();
            let idx = stack.len();
            stack.push(key.clone());
            w.key_owners.insert(key.clone(), (me, idx));
            FRAMES.with(|f| f.borrow_mut().push(key.clone()));
        }
        // Java: WrappedRunnable.run: addJob, then blockNewActions, so that a thread racing to
        // interrupt the in-flight work either finds this job or this job sees the abort.
        let job = self.ev.add_job();
        let compute = |may_compute: bool| -> Arc<DoneEntry> {
            self.compute_claimed_now(key, node, may_compute)
        };
        let outcome: Arc<DoneEntry> = match &self.ctx.stall_gate {
            Some(gate) if key.is_stallable() => self.stall_until_go_ahead(gate, compute),
            _ => compute(true),
        };
        #[cfg(test)]
        if let Some(hook) = self.ev.before_publish_for_testing.lock().clone() {
            hook(self.ev, key);
        }
        drop(job);
        {
            let mut w = self.ev.waits.lock();
            FRAMES.with(|f| f.borrow_mut().pop());
            if let Some(s) = w.stacks.get_mut(&me)
                && let Some(popped) = s.pop()
                // A node rewound after this thread committed it may be another thread's claim by
                // now, with its own index entry (review O-1 of 2026-12-12).
                && w.key_owners.get(&popped).is_some_and(|&(owner, _)| owner == me)
            {
                w.key_owners.remove(&popped);
            }
        }
        // `outcome` is still what this thread returns to its requester: Java signalled the
        // parents of the commit with it before any rewind.
        let publish = || node.publish_outcome_of_claim(me, generation, outcome.clone());
        match INLINE_RETURN_BY_RESUME.with(|r| r.borrow_mut().take()) {
            None => publish(),
            Some((committed, after)) => {
                check_state!(
                    &committed == key,
                    "an inline return by resume of {:?} in the computation of {:?}",
                    committed,
                    key
                );
                self.return_to_inline_parent_by_resume(after, publish);
            }
        }
        #[cfg(test)]
        if let Some(hook) = self.ev.after_publish_for_testing.lock().clone() {
            hook(self.ev, key);
        }
        self.completions.fetch_add(1, Ordering::SeqCst);
        outcome
    }

    /// The commit of a key computed inline pushed a task or a resume after its inline parent's
    /// place (`after`, in the signal loop's order): the stack does not return into the parent at
    /// once. It pushes its own resume at the parent's place and then `after`, publishes the key's
    /// outcome (`publish`), and parks, forced and with the continue flag; it goes on (returns into
    /// the parent) when that resume is taken. Java pushes the parent and then those parents, and
    /// its worker pops them newest first. Every push comes before the publication, as in the
    /// signal loop, so a frame that the outcome wakes finds its resume pushed; and before the
    /// park, so no continuer takes from the deque between them.
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7; restart plan r9 :949-962,
    /// N-29, and erratum 10 E3). On a thread with no worker's stack the ticket is inert, nothing
    /// is parked and the stack returns into the parent after the pushes (the order of today).
    // Java: com/google/devtools/build/skyframe/ParallelEvaluatorContext.java:120 ParallelEvaluatorContext.signalParentsAndEnqueueIfReady
    fn return_to_inline_parent_by_resume(&self, after: Vec<SignalPush>, publish: impl FnOnce()) {
        let _frame = ParkedFrame::enter(self);
        managed_block_parked_with(
            true,
            |ticket| {
                ticket.push_resume();
                for push in after {
                    self.perform_signal_push(push);
                }
                publish();
            },
            |_, ()| (),
        );
    }

    /// Pushes one of a signal loop's pushes ([`SignalPush`]).
    fn perform_signal_push(&self, push: SignalPush) {
        match push {
            SignalPush::Enqueue(parent) => self.enqueue_node_task(&parent),
            SignalPush::Resume(ticket) => {
                ticket.push_resume();
            }
            SignalPush::InlineParent => {}
        }
    }

    /// Java: `AbstractQueueVisitor.blockNewActions()` of the evaluation's visitor, which a task
    /// reads before it runs its evaluation (AbstractQueueVisitor.java:429-433).
    ///
    /// PORT: the engine's inline computations (blocking engine, deleted in stage 7) do not pass
    /// through the visitor, so the computation of a claimed key reads it here. It also answers
    /// true once a catastrophe recorded before the evaluating thread's wait bounds the wait
    /// ([`Run::catastrophe_before_wait`]; no Java counterpart).
    pub(crate) fn visitor_blocks_new_actions(&self) -> bool {
        self.catastrophe_before_wait.load(Ordering::SeqCst)
            || self
                .visitor
                .get()
                .is_some_and(|visitor| visitor.executor().block_new_actions())
    }

    /// The computation of a key this thread claimed: `may_compute` false is a stallable key
    /// that the stall gate let go without the go-ahead (Java: its queued runnable never runs; the
    /// node stays in flight, as with an aborted evaluation).
    fn compute_claimed_now(
        &self,
        key: &SkyKey,
        node: &NodeRef,
        may_compute: bool,
    ) -> Arc<DoneEntry> {
        if self.ev.interrupted.load(Ordering::SeqCst) {
            self.saw_interrupt.store(true, Ordering::SeqCst);
            Arc::new(DoneEntry::undone(DoneKind::Interrupted))
        } else if self.aborting.load(Ordering::SeqCst)
            || !may_compute
            || self.visitor_blocks_new_actions()
        {
            // Java: no new evaluations start once the visitor prevents them, nor once it blocks
            // new actions (a task started then returns unrun, AbstractQueueVisitor.java:429-433).
            Arc::new(DoneEntry::undone(DoneKind::Aborted))
        } else {
            let depth = DEPTH.with(|d| {
                d.set(d.get() + 1);
                d.get()
            });
            // PORT: no Java counterpart (measurement; restart plan erratum 10, E1).
            self.ev
                .threads
                .inline_depth_peak
                .fetch_max(DEPTH_BELOW.with(Cell::get) + depth, Ordering::SeqCst);
            let r = catch_unwind(AssertUnwindSafe(|| self.evaluate_node(key, node)));
            DEPTH.with(|d| d.set(d.get() - 1));
            match r {
                Ok(e) => e,
                Err(payload) => {
                    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:548 Evaluate.run
                    // Programmer error (most likely NPE or a failed precondition in a
                    // SkyFunction). Output some context together with the exception.
                    // Stop new work, let waiters finish, and rethrow from `evaluate`.
                    let reverse_deps: Vec<SkyKey> = {
                        let state = node.lock();
                        if state.entry.is_done() {
                            vec![]
                        } else {
                            state
                                .entry
                                .get_in_progress_reverse_deps()
                                .into_iter()
                                .collect()
                        }
                    };
                    let msg = prepare_crash_message(key, &reverse_deps);
                    self.note_crash(wrap_crash(msg, payload));
                    Arc::new(DoneEntry::undone(DoneKind::Aborted))
                }
            }
        }
    }

    fn function_for(&self, key: &SkyKey, node: &Node) -> Arc<dyn SkyFunction> {
        let function_name = key.function_name();
        // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:457
        let Some(function) = self.ev.functions.get(&function_name).cloned() else {
            let entry = format!("{:?}", node.lock().entry);
            panic!(
                "NullPointerException: Unable to find SkyFunction '{function_name}' for node with \
                 key {key:?}, {entry}"
            );
        };
        function
    }

    /// An action that evaluates a value: the owning thread's run of a node it claimed.
    ///
    /// PORT: blocking engine. Where Java re-enqueues the node (`enqueueEvaluation(skyKey, null)`
    /// after a `Reset`, an undone previously requested dep, or an undone dep found while
    /// registering the deps of a done function), the claiming thread runs it again here.
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:415 Evaluate.run
    fn evaluate_node(&self, key: &SkyKey, node: &NodeRef) -> Arc<DoneEntry> {
        loop {
            if let Some(outcome) = self.evaluate_node_once(key, node) {
                return outcome;
            }
            // An undone dep found at the registration of this node's deps ended undone: it will
            // not signal the node (see `NodeState::undone_dep`).
            if let Some(kind) = node.lock().take_undone_dep() {
                if kind == DoneKind::Interrupted {
                    self.saw_interrupt.store(true, Ordering::SeqCst);
                }
                return Arc::new(DoneEntry::awaiting_deps(kind));
            }
            if self.ev.interrupted.load(Ordering::SeqCst) {
                self.saw_interrupt.store(true, Ordering::SeqCst);
                return Arc::new(DoneEntry::undone(DoneKind::Interrupted));
            }
            if self.aborting.load(Ordering::SeqCst) {
                // Java: the visitor accepts no new evaluation once it prevents them; the node
                // stays in flight.
                self.enqueue_evaluation(key);
                return Arc::new(DoneEntry::undone(DoneKind::Aborted));
            }
            // Java: evaluatorContext.getVisitor().enqueueEvaluation(skyKey, null).
            self.enqueue_evaluation(key);
        }
    }

    /// One run of [`Run::evaluate_node`]: `None` when the node must run again.
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:415 Evaluate.run
    fn evaluate_node_once(&self, key: &SkyKey, node: &NodeRef) -> Option<Arc<DoneEntry>> {
        // PORT: Java's `!nodeEntry.isReadyToEvaluate()` check is for partial reevaluation (not
        // ported): a node is claimed here once, ready. The test hook still sees the call.
        notify_graph_listener!(self.ev.graph, key, IsReady, Before, Context::Entry);
        let dirty_outcome = {
            let _state = StateGuard::new(self.progress(), key, NodeState::CheckDirty);
            let outcome = self.maybe_handle_dirty_node(key, node);
            if let DirtyOutcome::AlreadyProcessed(_) = &outcome
                && self.get_lifecycle_state(key, node) == LifecycleState::Done
            {
                self.progress().change_pruned(key);
            }
            outcome
        };
        if let DirtyOutcome::AlreadyProcessed(outcome) = dirty_outcome {
            return Some(outcome);
        }

        // PORT: Java keeps the deps registered before a reset (`getResetDirectDeps`) apart from
        // `oldDeps` and unites them where it registers new deps (`alreadyRegisteredDeps`:
        // `enqueueChild` with `depAlreadyExists`, `maybeHandleRegisteringNewlyDiscoveredDeps
        // ForDoneEntry`) and where it commits (`depsToRemove`); the environment's `old_deps`
        // serve exactly those, so they hold both. (Java's child-error edge of a no-keep-going
        // failure is added with `addReverseDepAndCheckIfDone` for a reset dep; here with
        // `checkIfDoneForDirtyReverseDep`, as for an old dep.)
        let old_deps: IndexSet<SkyKey> = {
            let mut state = node.lock();
            let mut old_deps = state.entry.get_all_remaining_dirty_direct_deps();
            old_deps.extend(state.entry.get_reset_direct_deps());
            old_deps
        };
        let function = self.function_for(key, node);
        let mut env = {
            let _state = StateGuard::new(self.progress(), key, NodeState::InitializingEnvironment);
            let previously_requested_deps = {
                let mut state = node.lock();
                let deps = state.entry.get_temporary_direct_deps();
                if deps.is_empty() {
                    GroupedDeps::new()
                } else {
                    deps.clone()
                }
            };
            match Environment::create(
                self,
                key,
                node,
                &*function,
                previously_requested_deps,
                old_deps,
            ) {
                Ok(env) => env,
                Err(_undone_previously_requested_deps) => {
                    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:448 Evaluate.run
                    self.handle_undone_previously_requested_dep(key, node);
                    return None;
                }
            }
        };
        self.ev.computed.fetch_add(1, Ordering::Relaxed);
        if let Some(recorded) = &mut *self.ev.recorded_computed_keys.lock() {
            recorded.push(key.clone());
        }
        let r = {
            // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:466 Evaluate.run
            let _s = Profiler::instance().profile(ProfilerTask::SKYFUNCTION, key.function_name().0);
            let _state = StateGuard::new(self.progress(), key, NodeState::Compute);
            function.compute(key, &mut env)
        };

        // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:569 Evaluate.run
        if let Ok(Some(value)) = &r
            && let Some(reset) = value.downcast_ref::<Reset>()
        {
            // PORT: the deps the function requested since it last blocked (`pending`) were never
            // registered; like Java's newly requested deps of a run that returns a Reset, they
            // are dropped. The deps it deferred and did not complete (`lookup_deferring`) were
            // registered at the request, and have not all signalled: their registrations are
            // taken back first, as Java never registers them (review D-3). A claim nobody started
            // stays unstarted, so the re-run's request of the dep (or another node's) evaluates
            // it: the evaluation goes on, and an ending outcome would end the dep in it.
            if env.has_deferred() {
                let (mut st, _values_missing, _listener) = env.into_parts();
                self.remove_undone_newly_requested_deps(key, node, &mut st, true);
            } else {
                drop(env);
            }
            if node.lock().entry.has_unsignaled_deps() {
                // PORT: Java's case is a partial reevaluation (not ported). Here a dep the
                // function waited for ended undone (the evaluation stops): the node stays in
                // flight, as Java's does when the visitor accepts no new evaluation.
                return Some(Arc::new(DoneEntry::undone(DoneKind::Aborted)));
            }
            self.dirty_rewind_graph_and_reset_entry(key, node, reset);
            // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:576 Evaluate.run
            self.state_cache.invalidate(key);
            // PORT: Java's `cancelExternalDeps(env)` has nothing to cancel here: every future
            // of the run is done (`Environment::depend_on_future` waits for it, or records it
            // only once it is done).
            return None;
        }

        if node.lock().restart_requested() {
            // PORT: the key's compute state is kept here (no `state_cache.invalidate`), also when
            // the discarded run returned a value or threw: this run stands for Java's run that
            // read the rewound dep as missing and returned null there, after which Java keeps the
            // state; it invalidates a key's state only on an exception
            // (AbstractParallelEvaluator.java:480), `Reset` (:576), commit (:605) and an undone
            // previously requested dep (:797), and every state when error bubbling starts
            // (ParallelEvaluator.java:295).
            // A dep registered while the function ran was found undone (rewound): the thread that
            // registered it evaluated it, and it signalled this node; or the function read a dep
            // `Rewound`, which signalled it before it was rewound, and nothing evaluated it again
            // (the next run's prefetch finds it undone and resets the node; review S4-a of
            // 2026-12-12). The run is discarded and the function runs again (Java: the node is not committed, and is re-enqueued when the
            // dep signals it). The deps requested since the function last blocked are registered
            // first, as Java registers a function's new deps before it finds an undone one.
            let (mut st, _values_missing, _listener) = env.into_parts();
            let requester = Requester {
                key,
                node,
                old_deps: &st.old_deps,
            };
            // Deps the function deferred and did not complete were registered at the request,
            // as Java registers a run's not-done deps when it returns; Java runs the node again
            // only when every dep it registered with has signalled it. They are evaluated (or
            // waited for) first, or the next run's `batch_prefetch` finds one not done and
            // resets the node while it has not signalled (review F-4 of 2026-12-04). The
            // function has returned: no fetch informee runs.
            // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:267 IncrementalInMemoryNodeEntry.signalDep
            let deferred = std::mem::take(&mut st.deferred);
            if !deferred.is_empty() {
                let _ = self.eval_registered_deps(&deferred, &requester);
            }
            self.register_pending_deps(
                &requester,
                &mut st.pending,
                &mut st.pending_group_sizes,
                DepRegistration::ReturnedNull,
            );
            let mut state = node.lock();
            state.set_restart_requested(false);
            if state.entry.has_unsignaled_deps() {
                // A dep the node registered with ended undone and never signals it, so the node
                // does not run again: Java re-enqueues a node only when every dep it registered
                // with has signalled it (ParallelEvaluatorContext.java:124-127), and the node
                // stays in flight.
                if deferred.is_empty() {
                    // A dep the function requested ended in a cycle (or the evaluation stops)
                    // beside the rewound one (review N-5 of 2026-12-12): the node ends as a node
                    // whose function returned null with such a dep (`resolve`), and the cycle
                    // detector reports it.
                    // The kind of an undone dep found at a registration comes first, as in
                    // `evaluate_node`; then the kinds of the deps the function requested, as in
                    // `resolve` (review S4 of 2026-12-12, 57c).
                    let kind = if let Some(kind) = state.take_undone_dep() {
                        kind
                    } else if st.interrupted_dep {
                        DoneKind::Interrupted
                    } else if st.aborted_dep || !st.in_cycle_dep {
                        DoneKind::Aborted
                    } else {
                        DoneKind::InCycle
                    };
                    // An interrupted dep gives `awaiting_deps(Interrupted)` here and
                    // `undone(Interrupted)` in `resolve` (review S4 of 2026-12-13, 57d): this
                    // node's function returned null and registered its deps, which Java does
                    // (`enqueueChild`), where `resolve` covers every way a function ends. They
                    // differ only in `awaits_deps`, which only error bubbling reads
                    // (`bubble_error_up`), and an interrupted outcome sets `saw_interrupt`, so
                    // the evaluation ends with `Interrupted` before any bubbling
                    // (`wait_for_completion_and_construct_result`), as Java's
                    // `propagateInterruption` comes before `bubbleErrorUp`
                    // (ParallelEvaluator.java:210-218).
                    if kind == DoneKind::Interrupted {
                        self.saw_interrupt.store(true, Ordering::SeqCst);
                    }
                    return Some(Arc::new(DoneEntry::awaiting_deps(kind)));
                }
                // A deferred dep ended undone (the evaluation stops), as in the `Reset` case
                // above.
                return Some(Arc::new(DoneEntry::undone(DoneKind::Aborted)));
            }
            return None;
        }

        // The end of a function that deferred deps (`Environment::lookup_deferring`) and did not
        // complete them: in Java its run ended with them not done, which only an error without
        // keep_going ends without a restart.
        let deferred = env.deferred_deps();
        if !deferred.is_empty() {
            let keys: Vec<&SkyKey> = deferred.iter().map(|(k, _)| k).collect();
            match &r {
                Ok(Some(_)) => check_state!(
                    false,
                    "Evaluation of {:?} returned a value while the deps it deferred were not \
                     completed (Environment::complete_deferred): {:?}",
                    key,
                    keys
                ),
                // Java: null with a child error and no keep_going fails the evaluation with that
                // error and enqueues nothing (AbstractParallelEvaluator.java:625-684).
                Ok(None) => check_state!(
                    env.has_dep_error_key(),
                    "Evaluation of {:?} returned null while the deps it deferred were not \
                     completed and no dep is in error: Java restarts it when they are done; \
                     call Environment::complete_deferred first: {:?}",
                    key,
                    keys
                ),
                // Java does not let a function complete with a thrown error while values are
                // missing in keep_going, but restarts it (AbstractParallelEvaluator.java:482-487).
                // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:487 Evaluate.run
                Err(ComputeError::Exception(_)) => check_state!(
                    !self.keep_going(key),
                    "Evaluation of {:?} threw with keep_going while the deps it deferred were not \
                     completed: Java restarts it when they are done; complete them before \
                     throwing: {:?}",
                    key,
                    keys
                ),
                Err(ComputeError::Interrupted(_)) => {}
            }
        }
        let outcome = self.resolve(key, node, env, r);
        {
            let mut state = node.lock();
            if state.restart_requested() && !state.entry.is_done() {
                // An undone dep found while the function's deps were registered at commit
                // (`maybeHandleRegisteringNewlyDiscoveredDepsForDoneEntry`): nothing was
                // committed. The run again takes the unstarted claims of deferred deps.
                state.set_restart_requested(false);
                return None;
            }
            state.set_restart_requested(false);
            state.set_undone_dep(None);
        }
        if !deferred.is_empty() {
            let kind = if self.ev.interrupted.load(Ordering::SeqCst) {
                DoneKind::Interrupted
            } else {
                DoneKind::Aborted
            };
            self.release_deferred_claims(&deferred, kind);
        }
        Some(outcome)
    }

    /// If a previously requested dep is no longer done, restart this node from scratch.
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:795 Evaluate.handleUndonePreviouslyRequestedDep
    fn handle_undone_previously_requested_dep(&self, key: &SkyKey, node: &NodeRef) {
        // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:797 Evaluate.handleUndonePreviouslyRequestedDep
        self.state_cache.invalidate(key);
        self.reset_entry(key, node);
    }

    /// Resets `entry`, and the other nodes specified by `restart.rewind_graph()` will be marked
    /// changed via postorder DFS.
    ///
    /// `restart.rewind_graph()` must contain `key`.
    ///
    /// Nodes must be marked changed via postorder DFS. To see why, suppose we have this graph:
    ///
    /// ```text
    ///   FailedNode   SomeOtherRdepOfR1
    ///       |       /
    ///       |  -----
    ///       | /
    ///       R1
    ///       |
    ///       R2
    /// ```
    ///
    /// Suppose FailedNode (FN) fails and requires that R1 and R2 must be dirtied and run again.
    /// Suppose they aren't dirtied via postorder DFS, so R1 is dirtied first.
    ///
    /// Then, the evaluation thread working on dirtying these nodes is suspended.
    ///
    /// On a separate evaluation thread, SomeOtherRdepOfR1 requests R1. R1 is scheduled for
    /// evaluation, checks its dep R2, and because R2 is done, R1 completes without scheduling R2
    /// for evaluation.
    ///
    /// Then, the evaluation thread working on dirtying these nodes continues its work. It dirties
    /// R2 and schedules FN for evaluation.
    ///
    /// When FN next evaluates, it requests R1, and because R1 is done, R2 is not scheduled for
    /// evaluation, contrary to FN's expectations.
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:872 AbstractParallelEvaluator.dirtyRewindGraphAndResetEntry
    fn dirty_rewind_graph_and_reset_entry(&self, key: &SkyKey, node: &NodeRef, restart: &Reset) {
        let rewind_graph = restart.rewind_graph();
        check_state!(
            rewind_graph.contains(key),
            "Rewind graph missing evaluating key {:?}: {:?}",
            key,
            rewind_graph
        );

        let children_to_restart: Vec<SkyKey> = rewind_graph
            .depth_first_post_order(key)
            .into_iter()
            .filter(|k| k != key)
            .collect();
        if !children_to_restart.is_empty() {
            self.ev
                .graph_inconsistency_receiver()
                .note_inconsistency_and_maybe_throw(
                    key,
                    Some(&children_to_restart),
                    Inconsistency::ParentForceRebuildOfChild,
                );

            // getBatch(key, Reason.REWINDING, childrenToRestart): Java's notifying graph of tests
            // tells its listener GET_BATCH for every key first; then the in-memory graph creates
            // the children it lacks (createIfAbsentBatch, unnotified), e.g. the key of an action
            // template, which no function requests but the rewind graph names as the generating
            // action of its tree artifact. Marking a new entry dirty is a no-op.
            // Java: src/test/java/com/google/devtools/build/skyframe/NotifyingHelper.java:106 NotifyingHelper.NotifyingProcessableGraph.getBatch
            for child_to_restart in &children_to_restart {
                notify_graph_listener!(
                    self.ev.graph,
                    child_to_restart,
                    GetBatch,
                    Before,
                    Context::Reason(crate::graph_listener::Reason::Rewinding)
                );
            }
            // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:155 InMemoryGraphImpl.getBatch
            let children: Vec<NodeRef> = children_to_restart
                .iter()
                .map(|k| self.ev.graph.create_if_absent_unnotified(k))
                .collect();
            for (child_to_restart, child_entry) in children_to_restart.iter().zip(children) {
                let child_entry = check_not_null!(
                    Some(child_entry),
                    "Missing child for rewinding: {:?} (parent={:?})",
                    child_to_restart,
                    key
                );
                // Java's NotifyingNodeEntry.markDirty tells the graph listeners before and after.
                // Java: src/test/java/com/google/devtools/build/skyframe/NotifyingHelper.java:300 NotifyingHelper.NotifyingNodeEntry.markDirty
                notify_graph_listener!(
                    self.ev.graph,
                    child_to_restart,
                    MarkDirty,
                    Before,
                    Context::DirtyType(DirtyType::Rewind)
                );
                let marked = {
                    let mut state = child_entry.lock();
                    let marked = state.entry.mark_dirty(DirtyType::Rewind);
                    // Review EV-3: only a done node that was actually dirtied loses its snapshot;
                    // a rewind of a node that is not done (or done with an error) is a no-op and
                    // keeps the node's outcome of this evaluation.
                    if marked.is_some() {
                        state.refresh_snapshot();
                    }
                    marked
                };
                notify_graph_listener!(
                    self.ev.graph,
                    child_to_restart,
                    MarkDirty,
                    After,
                    Context::MarkDirtyAfter(crate::graph_listener::MarkDirtyAfterContext {
                        dirty_type: DirtyType::Rewind,
                        actually_dirtied: marked.is_some(),
                    })
                );
                if marked.is_some() {
                    self.progress().dirtied(child_to_restart, DirtyType::Rewind);
                }
            }
        }

        self.reset_entry(key, node);
    }

    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:915 AbstractParallelEvaluator.resetEntry
    fn reset_entry(&self, key: &SkyKey, node: &NodeRef) {
        self.ev
            .graph_inconsistency_receiver()
            .note_inconsistency_and_maybe_throw(key, None, Inconsistency::ResetRequested);
        node.lock().entry.reset_evaluation_from_scratch();
    }

    /// `nodeEntry.getLifecycleState()`, with the test hook's events.
    #[cfg_attr(not(test), allow(unused_variables))]
    fn get_lifecycle_state(&self, sky_key: &SkyKey, node: &Node) -> LifecycleState {
        notify_graph_listener!(
            self.ev.graph,
            sky_key,
            GetLifecycleState,
            Before,
            Context::Entry
        );
        let lifecycle_state = node.lock().entry.get_lifecycle_state();
        notify_graph_listener!(
            self.ev.graph,
            sky_key,
            GetLifecycleState,
            After,
            Context::LifecycleState(lifecycle_state)
        );
        lifecycle_state
    }

    /// Returns true if this depGroup consists of the error transience value and the error
    /// transience value is newer than the entry, meaning that the entry must be re-evaluated.
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:221 Evaluate.invalidatedByErrorTransience
    fn invalidated_by_error_transience(
        &self,
        dep_group: &[SkyKey],
        entry_version: Version,
    ) -> bool {
        dep_group.len() == 1
            && dep_group[0] == *ERROR_TRANSIENCE_KEY
            && !self
                .ev
                .graph
                .get_if_present(&ERROR_TRANSIENCE_KEY)
                .expect("ErrorTransienceValue.KEY is in the graph")
                .lock()
                .entry
                .get_version()
                .at_most(&entry_version)
    }

    /// PORT: where Java enqueues the deps of a group that are not done and returns (the node is
    /// re-enqueued when the last one signals), the group is evaluated here with the code path of
    /// a function's requests; a dep that is not done afterwards never will be in this
    /// evaluation, and the node ends with that dep's kind (still dirty, in flight).
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:233 Evaluate.maybeHandleDirtyNode
    fn maybe_handle_dirty_node(&self, sky_key: &SkyKey, node: &NodeRef) -> DirtyOutcome {
        while self.get_lifecycle_state(sky_key, node) == LifecycleState::CheckDependencies {
            // Evaluating a dirty node for the first time, and checking its children to see if any
            // of them have changed. Note that there must be dirty children for this to happen.

            // Check the children group by group -- we don't want to evaluate a value that is no
            // longer needed because an earlier dependency changed. For example, //foo:foo depends
            // on target //bar:bar and is built. Then foo/BUILD is modified to remove the
            // dependence on bar, and bar/BUILD is deleted. Reloading //bar:bar would incorrectly
            // throw an exception. To avoid this, we must reload foo/BUILD first, at which point
            // we will discover that it has changed, and re-evaluate target //foo:foo from
            // scratch. On the other hand, when an action requests all of its inputs, we can
            // safely check all of them in parallel on a subsequent build. So we allow checking an
            // entire group in parallel here, if the node builder requested a group last build.
            // Note: every dep returned here must either have this node re-registered for it
            // (using checkIfDoneForDirtyReverseDep) and be registered as a direct dep of this
            // node, or have its reverse dep on this node removed. Failing to do either one of
            // these would result in a graph inconsistency, where the child had a reverse dep on
            // this node, but this node had no kind of dependency on the child.
            let (direct_deps_to_check, entry_version) = {
                let mut state = node.lock();
                let deps = state.entry.get_next_dirty_direct_deps();
                (deps, state.entry.get_version())
            };

            if self.invalidated_by_error_transience(&direct_deps_to_check, entry_version) {
                // If this dep is the ErrorTransienceValue and the ErrorTransienceValue has been
                // updated then we need to force a rebuild. We would like to just signal the entry
                // as usual, but we can't, because then the ErrorTransienceValue would remain as a
                // dep, which would be incorrect if, for instance, the value re-evaluated to a
                // non-error.
                node.lock().entry.force_rebuild();
                notify_graph_listener!(
                    self.ev.graph,
                    &ERROR_TRANSIENCE_KEY,
                    RemoveReverseDep,
                    Before,
                    Context::Key(sky_key.clone())
                );
                self.ev
                    .graph
                    .get_if_present(&ERROR_TRANSIENCE_KEY)
                    .expect("ErrorTransienceValue.KEY is in the graph")
                    .lock()
                    .entry
                    .remove_reverse_dep(sky_key.clone());
                notify_graph_listener!(
                    self.ev.graph,
                    &ERROR_TRANSIENCE_KEY,
                    RemoveReverseDep,
                    After,
                    Context::Key(sky_key.clone())
                );
                return DirtyOutcome::NeedsEvaluation;
            }
            // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:264 Evaluate.maybeHandleDirtyNode
            if !self.keep_going(sky_key) {
                // This check ensures that we maintain the invariant that if a node with an error
                // is reached during a no-keep-going build, none of its currently building parents
                // finishes building. If the child isn't done building yet, it will detect on its
                // own that it has an error (see the VERIFIED_CLEAN case below). On the other
                // hand, if it is done, then it is the parent's responsibility to notice that,
                // which we do here. We check the deps for errors so that we don't continue
                // building this node if it has a child error.
                let entries_to_check: Vec<NodeRef> = direct_deps_to_check
                    .iter()
                    .map(|k| {
                        self.ev
                            .graph
                            .get_if_present(k)
                            .unwrap_or_else(|| panic!("NullPointerException: {k:?}"))
                    })
                    .collect();
                for (key_to_check, node_entry_to_check) in
                    direct_deps_to_check.iter().zip(&entries_to_check)
                {
                    let maybe_error_info = {
                        let state = node_entry_to_check.lock();
                        // Java: getValueMaybeWithMetadata() (null: not done), then
                        // ValueWithMetadata.getMaybeErrorInfo.
                        let value = state.entry.get_value_maybe_with_metadata();
                        match value.map(ValueWithMetadata::view) {
                            Some(MetadataView::ErrorInfoValue(d)) => d.error_info.clone(),
                            _ => continue,
                        }
                    };
                    // This child has an error. We add a dep from this node to it and throw an
                    // exception coming from it.
                    node.lock()
                        .entry
                        .add_singleton_temporary_direct_dep(key_to_check.clone());
                    notify_graph_listener!(
                        self.ev.graph,
                        key_to_check,
                        CheckIfDone,
                        Before,
                        Context::Key(sky_key.clone())
                    );
                    node_entry_to_check
                        .lock()
                        .entry
                        .check_if_done_for_dirty_reverse_dep(sky_key.clone());
                    notify_graph_listener!(
                        self.ev.graph,
                        key_to_check,
                        CheckIfDone,
                        After,
                        Context::Key(sky_key.clone())
                    );
                    // Perform the necessary bookkeeping for any deps that are not being used.
                    for (dep_key, dep_node) in direct_deps_to_check.iter().zip(&entries_to_check) {
                        if dep_key != key_to_check {
                            notify_graph_listener!(
                                self.ev.graph,
                                dep_key,
                                RemoveReverseDep,
                                Before,
                                Context::Key(sky_key.clone())
                            );
                            dep_node.lock().entry.remove_reverse_dep(sky_key.clone());
                            notify_graph_listener!(
                                self.ev.graph,
                                dep_key,
                                RemoveReverseDep,
                                After,
                                Context::Key(sky_key.clone())
                            );
                        }
                    }
                    if !self.prevent_new_evaluations() {
                        // An error was already thrown in the evaluator. Don't do anything here.
                        return DirtyOutcome::AlreadyProcessed(Arc::new(DoneEntry::undone(
                            DoneKind::Aborted,
                        )));
                    }
                    // Java: throw SchedulerException.ofError(maybeErrorInfo, keyToCheck,
                    // ImmutableSet.of(skyKey)).
                    self.failure.lock().get_or_insert_with(|| SchedulerError {
                        error_info: maybe_error_info,
                        failed_value: key_to_check.clone(),
                        rdeps_to_bubble_up_to: vec![sky_key.clone()],
                    });
                    self.stop_in_flight_jobs();
                    return DirtyOutcome::AlreadyProcessed(Arc::new(DoneEntry::awaiting_deps(
                        DoneKind::Aborted,
                    )));
                }
            }
            // It is safe to add these deps back to the node -- even if one of them has changed,
            // the contract of pruning is that the node will request these deps again when it
            // rebuilds. We must add these deps before enqueuing them, so that the node knows that
            // it depends on them. If one of these deps is the error transience node, the check we
            // did above in #invalidatedByErrorTransience means that the error transience node is
            // not newer than this node, so we are going to mark it clean (since the error
            // transience node is always the last dep).
            node.lock()
                .entry
                .add_temporary_direct_dep_group(direct_deps_to_check.clone());
            // PORT: graph.analyzeDepsDoneness is DepsReport.NO_INFORMATION for the in-memory
            // graph: no dep is signalled with the minimal version.
            if self.ev.is_restartable(sky_key) {
                // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:337 Evaluate.maybeHandleDirtyNode
                let parent_is_signalled_and_ready = self.handle_known_children_for_dirty_node(
                    sky_key,
                    node,
                    &direct_deps_to_check,
                    /* enqueue_parent_if_ready= */ false,
                );
                // Java: getVisitor().shouldPreventNewEvaluations() (`Run::aborting`).
                if !parent_is_signalled_and_ready || self.aborting.load(Ordering::SeqCst) {
                    // The node is enqueued again by the last signal of its deps. Nothing
                    // publishes this entry (`evaluate_restartable` returns).
                    return DirtyOutcome::AlreadyProcessed(Arc::new(DoneEntry::awaiting_deps(
                        DoneKind::Pending,
                    )));
                }
                // If we're here, then we may proceed to the rest of the method and continue
                // processing the node intra-thread.
                continue;
            }
            // PORT: blocking engine (deleted in stage 7): a blocking node evaluates the group's
            // deps on this thread instead of enqueueing them.
            // Java: handleKnownChildrenForDirtyNode (enqueueChild with depAlreadyExists = true).
            let all_old: IndexSet<SkyKey> = direct_deps_to_check.iter().cloned().collect();
            let requester = Requester {
                key: sky_key,
                node,
                old_deps: &all_old,
            };
            let results = self.eval_keys(&direct_deps_to_check, Some(&requester));
            let mut kind: Option<DoneKind> = None;
            for r in results {
                let entry = self.entry_seen_in_normal_evaluation(r);
                // A dep rewound after its commit signalled this node at the commit: the check
                // goes on, as Java's signalled node does without reading the dep again
                // (ParallelEvaluatorContext.java:124, AbstractParallelEvaluator.java:425-431;
                // review N-2 of 2026-12-12).
                if entry.is_undone_view() && entry.kind != DoneKind::Rewound {
                    kind = Some(match (kind, entry.kind) {
                        (Some(DoneKind::Interrupted), _) | (_, DoneKind::Interrupted) => {
                            DoneKind::Interrupted
                        }
                        (Some(DoneKind::Aborted), _) | (_, DoneKind::Aborted) => DoneKind::Aborted,
                        _ => DoneKind::InCycle,
                    });
                }
            }
            if kind == Some(DoneKind::Interrupted) {
                self.saw_interrupt.store(true, Ordering::SeqCst);
                return DirtyOutcome::AlreadyProcessed(Arc::new(DoneEntry::undone(
                    DoneKind::Interrupted,
                )));
            }
            if let Some(kind) = kind {
                // The node waits for a dep that will not signal in this evaluation.
                return DirtyOutcome::AlreadyProcessed(Arc::new(DoneEntry::awaiting_deps(kind)));
            }
            if self.aborting.load(Ordering::SeqCst) {
                return DirtyOutcome::AlreadyProcessed(Arc::new(DoneEntry::awaiting_deps(
                    DoneKind::Aborted,
                )));
            }
            // If we're here, then we may proceed to the rest of the method and continue
            // processing the node intra-thread.
            notify_graph_listener!(self.ev.graph, sky_key, IsReady, Before, Context::Entry);
            let ready = node.lock().entry.is_ready_to_evaluate();
            check_state!(
                ready,
                "Dirty node not ready after its deps signalled: {:?} {:?}",
                sky_key,
                node.lock().entry
            );
        }
        let lifecycle_state = self.get_lifecycle_state(sky_key, node);
        match lifecycle_state {
            LifecycleState::VerifiedClean => {
                // No child has a changed value. This node can be marked done and its parents
                // signaled without any re-evaluation.
                notify_graph_listener!(self.ev.graph, sky_key, MarkClean, Before, Context::Entry);
                let (node_value_and_rdeps, error, version) = {
                    let mut state = node.lock();
                    let r = state.entry.mark_clean();
                    state.refresh_snapshot();
                    let error = state.entry.get_error_info().cloned();
                    // The test of AbstractParallelEvaluator.java:364 below.
                    if self.keep_going(sky_key) || error.is_none() {
                        // The parents are signalled below (review OPEN-1 of 2026-12-12).
                        state.note_signalling_commit();
                    }
                    (r, error, state.entry.get_version())
                };
                notify_graph_listener!(self.ev.graph, sky_key, MarkClean, After, Context::Entry);
                #[cfg(test)]
                let node_value_and_rdeps = self.ev.deterministic_mark_clean(node_value_and_rdeps);
                let r_deps_to_signal = node_value_and_rdeps.get_rdeps_to_signal();
                let value_maybe_with_metadata = node_value_and_rdeps.get_value();
                // Replay events once change-pruned.
                self.replay(&ValueWithMetadata::get_events(value_maybe_with_metadata));
                // Tell the receiver that the value was not actually changed this run.
                self.progress().evaluated(
                    sky_key,
                    EvaluationState::get(value_maybe_with_metadata.get_value().as_ref(), false),
                    None,
                    None,
                    None,
                );
                let snapshot = node.snapshot().expect("marked clean");
                // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:364 Evaluate.maybeHandleDirtyNode
                if !self.keep_going(sky_key) && error.is_some() {
                    // Both returns below signal no parent, as in Java. Recorded before the
                    // outcome is published, for the take-back of a parent that registered with
                    // this node at its request (review NEW-1 of 2026-12-12).
                    self.unsignalled_rdeps
                        .lock()
                        .insert(sky_key.clone(), r_deps_to_signal.iter().cloned().collect());
                    if !self.prevent_new_evaluations() {
                        return DirtyOutcome::AlreadyProcessed(snapshot);
                    }
                    // Java: throw SchedulerException.ofError(nodeEntry.getErrorInfo(), skyKey,
                    // rDepsToSignal).
                    self.failure.lock().get_or_insert_with(|| SchedulerError {
                        error_info: snapshot.error.clone().expect("checked above"),
                        failed_value: sky_key.clone(),
                        rdeps_to_bubble_up_to: r_deps_to_signal.iter().cloned().collect(),
                    });
                    self.stop_in_flight_jobs();
                    return DirtyOutcome::AlreadyProcessed(snapshot);
                }
                self.signal_parents_and_enqueue_if_ready(sky_key, r_deps_to_signal, version);
                DirtyOutcome::AlreadyProcessed(snapshot)
            }
            LifecycleState::NeedsRebuilding => {
                node.lock().entry.mark_rebuilding();
                DirtyOutcome::NeedsEvaluation
            }
            LifecycleState::Rebuilding => DirtyOutcome::NeedsEvaluation,
            _ => {
                let entry = format!("{:?}", node.lock().entry);
                panic!("IllegalStateException: key: {sky_key:?}, entry: {entry}")
            }
        }
    }

    /// What a dependency request shows to a function in normal evaluation.
    ///
    /// PORT: a dep that was not done when it was asked for, and is done now that the node's
    /// re-run could no longer start in Java, looks not done. In Java the function got null for it
    /// and its run went on to its end with that null (AbstractSkyFunctionEnvironment.java:33
    /// getValue, :101-103 valuesMissing); the node waits to be run again when the dep
    /// signals it, and that run never starts once the visitor prevents new evaluations (the
    /// enqueue is dropped, NodeEntryVisitor.java:234-238) or blocks new actions (the task returns
    /// unrun, AbstractQueueVisitor.java:429-433; blockNewActions is an interrupt, or an unhandled
    /// throwable with FAIL_FAST, :489-491): the node stays unfinished whatever the dep became.
    /// Here the function was blocked in the request and resumes its only run, so the result is
    /// withheld from that run, and what the run does after the request is what Java's run did
    /// after the null (restart plan erratum 15). In particular the parents that were waiting for
    /// the node whose exception stopped the evaluation do not see that error in normal
    /// evaluation (with keep_going they otherwise would); they are re-run in error bubbling.
    /// After an interrupt the dep reads interrupted, so that the node ends as an interrupted
    /// node does (`resolve`), in the order `compute_claimed_now` reads these states.
    ///
    /// A dep that was done when asked for is shown as it is: Java's running function reads it
    /// the same way ("there is a race-like opportunity for the error to be used, either by an
    /// in-flight computation or by a future computation").
    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:234 NodeEntryVisitor.innerEnqueueEvaluation
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:429 AbstractQueueVisitor.WrappedRunnable.run
    pub(crate) fn entry_seen_in_normal_evaluation(&self, requested: Requested) -> Arc<DoneEntry> {
        if !requested.was_done && requested.entry.is_done() {
            if self.ev.interrupted.load(Ordering::SeqCst) {
                return Arc::new(DoneEntry::undone(DoneKind::Interrupted));
            }
            if self.aborting.load(Ordering::SeqCst) || self.visitor_blocks_new_actions() {
                return Arc::new(DoneEntry::undone(DoneKind::Aborted));
            }
        }
        requested.entry
    }

    /// Registers the deps requested by the function that have not been registered yet (Java:
    /// `env.addTemporaryDirectDepsTo(entry)` and `enqueueChild` for each, or
    /// `maybeHandleRegisteringNewlyDiscoveredDepsForDoneEntry`): adds their groups to the
    /// entry's temporary direct deps, registers the node as a reverse dep of each (they are all
    /// done) and signals the node with each one's version. Returns whether the last signal made
    /// the node ready (Java: `DEP_DONE_SELF_SIGNALLED`).
    ///
    /// PORT: Java registers a function's new deps when the function returns (null, a value or an
    /// error); a request that blocks registers them before it waits (see
    /// [`Environment`]'s requests), so this registers only those requested since then.
    pub(crate) fn register_pending_deps(
        &self,
        requester: &Requester<'_>,
        pending: &mut Vec<PendingDep>,
        pending_group_sizes: &mut Vec<usize>,
        registration: DepRegistration,
    ) -> bool {
        if pending.is_empty() {
            return false;
        }
        {
            let mut state = requester.node.lock();
            let mut it = pending.iter();
            for &size in pending_group_sizes.iter() {
                let group: Vec<SkyKey> = it.by_ref().take(size).map(|p| p.key.clone()).collect();
                state.entry.add_temporary_direct_dep_group(group);
            }
        }
        let self_signalled = self.register_done_deps(requester, pending, registration);
        pending.clear();
        pending_group_sizes.clear();
        self_signalled
    }

    /// Registers the node as a reverse dep of each of `deps`, which are done, and signals the
    /// node with each one's version (Java: `enqueueChild` / `maybeHandleUndoneDepForDoneEntry`
    /// on `DONE`). Returns whether the last signal made the node ready.
    pub(crate) fn register_done_deps(
        &self,
        requester: &Requester<'_>,
        deps: &[PendingDep],
        registration: DepRegistration,
    ) -> bool {
        self.register_done_deps_noting_undone(requester, deps, registration)
            .0
    }

    /// The graph's node of `dep` for its registration with `requester`: the node the request read
    /// if it is still the graph's, another if the key's node was replaced, and for a key whose
    /// node left the graph since the request (`--heuristically_drop_nodes`,
    /// `InMemoryGraph::remove`) what Java does when its lookup at the registration finds none:
    /// - [`DepRegistration::ReturnedValueOrError`]: a dep the node registered earlier
    ///   (Java's `previouslyRegisteredNewDeps`, the new deps among `oldDeps` and `resetDeps`,
    ///   AbstractParallelEvaluator.java:986-1004, here `requester.old_deps`) must be there
    ///   (`checkNotNull`, :1022-1027); any other is noted as `ALREADY_DECLARED_CHILD_MISSING` and
    ///   created anew (`getOrRecreateDepEntry`, :1077-1091). The new node answers
    ///   `NEEDS_SCHEDULING`, so the dep is evaluated again and the node runs again.
    /// - [`DepRegistration::ReturnedNull`]: a dep of the last evaluation (Java's
    ///   `newDepsThatWereInTheLastEvaluation`, :735-741, the node's remaining dirty deps) must be
    ///   there (`handleKnownChildrenForDirtyNode`, :394-400); any other is created anew without a
    ///   note (`createIfAbsentBatchAsync`, :745-746).
    ///
    /// PORT: Java's lookups at the registration go through the graph listener of tests
    /// (`GET_BATCH` for each dep, AbstractParallelEvaluator.java:1008, :1018); this lookup does
    /// not tell the listener, as Blaze's requests already did when they read the deps. A node
    /// created anew tells it `CREATE_IF_ABSENT`, as Java's `createIfAbsentBatch` does.
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:1077 AbstractParallelEvaluator.getOrRecreateDepEntry
    fn graph_node_for_registration(
        &self,
        requester: &Requester<'_>,
        dep: &PendingDep,
        registration: DepRegistration,
    ) -> NodeRef {
        if let Some(node) = self.ev.graph.get_if_present(&dep.key) {
            return node;
        }
        match registration {
            DepRegistration::ReturnedValueOrError => {
                let previously_registered_deps = requester.old_deps;
                if previously_registered_deps.contains(&dep.key) {
                    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:1022 AbstractParallelEvaluator.maybeHandleRegisteringNewlyDiscoveredDepsForDoneEntry
                    panic!(
                        "NullPointerException: Missing already declared dep {:?} (parent={:?})",
                        dep.key, requester.key
                    );
                }
                self.ev
                    .graph_inconsistency_receiver()
                    .note_inconsistency_and_maybe_throw(
                        requester.key,
                        Some(std::slice::from_ref(&dep.key)),
                        Inconsistency::AlreadyDeclaredChildMissing,
                    );
            }
            DepRegistration::ReturnedNull => {
                let deps_of_last_evaluation = requester
                    .node
                    .lock()
                    .entry
                    .get_all_remaining_dirty_direct_deps();
                if deps_of_last_evaluation.contains(&dep.key) {
                    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:394 Evaluate.handleKnownChildrenForDirtyNode
                    let state = requester.node.lock();
                    panic!(
                        "NullPointerException: Dirty parent had missing child (child={:?}, \
                         parent={:?} {:?})",
                        dep.key, requester.key, state.entry
                    );
                }
            }
        }
        // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:1090 AbstractParallelEvaluator.getOrRecreateDepEntry
        self.ev.graph.create_if_absent_canonical(&dep.key).1
    }

    /// [`Run::register_done_deps`], and whether a dep was found not done (Java's
    /// `dirtyDepFound`, AbstractParallelEvaluator.java:1015-1056).
    ///
    /// The deps the node already had are registered first, then the others, each in the order
    /// of `deps`. Which deps the node already had depends on the registration:
    /// - [`DepRegistration::ReturnedValueOrError`]: Java's `previouslyRegisteredNewDeps`, the
    ///   deps among `oldDeps` and `resetDeps` (AbstractParallelEvaluator.java:986-1004, here
    ///   `requester.old_deps`), registered in the loop of :1020-1040 before the others in the
    ///   loop of :1042-1056;
    /// - [`DepRegistration::ReturnedNull`]: Java's `oldDeps` alone, the node's remaining dirty
    ///   deps (`getAllRemainingDirtyDirectDeps`, :436, :731-741), registered by
    ///   `handleKnownChildrenForDirtyNode` (:754-759) before the loop over the others (:761-771),
    ///   where a reset dep keeps its place.
    ///
    /// A dep that is done signals the node right after its own registration, before the next
    /// dep is registered (`maybeHandleUndoneDepForDoneEntry`, :1117-1120; `enqueueChild`,
    /// :192-196). A dep found not done does not signal it.
    fn register_done_deps_noting_undone(
        &self,
        requester: &Requester<'_>,
        deps: &[PendingDep],
        registration: DepRegistration,
    ) -> (bool, bool) {
        if deps.is_empty() {
            return (false, false);
        }
        let is_old: Vec<bool> = match registration {
            DepRegistration::ReturnedValueOrError => deps
                .iter()
                .map(|dep| requester.old_deps.contains(&dep.key))
                .collect(),
            DepRegistration::ReturnedNull => {
                let deps_of_last_evaluation = requester
                    .node
                    .lock()
                    .entry
                    .get_all_remaining_dirty_direct_deps();
                deps.iter()
                    .map(|dep| deps_of_last_evaluation.contains(&dep.key))
                    .collect()
            }
        };
        let order = (0..deps.len())
            .filter(|&i| is_old[i])
            .chain((0..deps.len()).filter(|&i| !is_old[i]));
        // The graph's node of each dep now, which is not the node the request read if that one
        // left the graph since (Java looks the deps up when it registers them).
        let resolved: Vec<PendingDep> = order
            .map(|i| PendingDep {
                key: deps[i].key.clone(),
                node: self.graph_node_for_registration(requester, &deps[i], registration),
            })
            .collect();
        let pending = &resolved[..];
        let restartable_requester = self.ev.is_restartable(requester.key);
        let mut self_signalled = false;
        // Deps found undone, with what registering the node with them answered.
        let mut undone: Vec<(&PendingDep, DependencyState)> = Vec::new();
        for dep in pending.iter() {
            let listened_call = self.ev.graph.listeners_for_testing.is_installed().then(|| {
                if requester.old_deps.contains(&dep.key) {
                    crate::graph_listener::EventType::CheckIfDone
                } else {
                    crate::graph_listener::EventType::AddReverseDep
                }
            });
            if let Some(listened_call) = listened_call {
                self.ev.graph.listeners_for_testing.notify(
                    &dep.key,
                    listened_call,
                    crate::graph_listener::Order::Before,
                    Context::Key(requester.key.clone()),
                );
            }
            let mut dep_state = dep.node.lock();
            let tri_state = if requester.old_deps.contains(&dep.key) {
                dep_state
                    .entry
                    .check_if_done_for_dirty_reverse_dep(requester.key.clone())
            } else {
                dep_state
                    .entry
                    .add_reverse_dep_and_check_if_done(Some(requester.key.clone()))
            };
            if tri_state != DependencyState::Done {
                let mut submit = false;
                if tri_state == DependencyState::NeedsScheduling
                    && (restartable_requester || self.ev.is_restartable(&dep.key))
                {
                    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:1129 AbstractParallelEvaluator.maybeHandleUndoneDepForDoneEntry
                    // A restartable node waits for nothing: the dep is enqueued, and the node
                    // runs again when its undone deps signal it. A restartable dep of a blocking
                    // node is enqueued unclaimed too, and waited for by a park (restart plan r9
                    // section 6, state 1; below).
                    submit = self.schedule_child_under_lock(&dep.key, &mut dep_state);
                } else if tri_state == DependencyState::NeedsScheduling {
                    // PORT: blocking engine. The registration made this thread the one to
                    // schedule the dep (Java enqueues it at once and waits for nothing): claim it
                    // under the lock that answered, as `eval_dep` does, and mark the claim
                    // unstarted, so that whoever needs the dep before `eval_undone_dep` below
                    // runs for it (this thread, while it evaluates an earlier undone dep, or
                    // another one) evaluates it (`take_unstarted_claim`) instead of waiting on a
                    // claim that no thread is evaluating.
                    dep_state.claim();
                    // Java: evaluatorContext.getVisitor().enqueueEvaluation(depKey, null)
                    // (AbstractParallelEvaluator.java:1130): enqueued (in flight) before the claim
                    // can be taken, or another thread could finish the dep first and leave a done
                    // node in flight, which the next evaluation deletes.
                    self.enqueue_evaluation(&dep.key);
                    dep_state.set_claimed_not_started(true);
                }
                drop(dep_state);
                // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:1115 AbstractParallelEvaluator.maybeHandleUndoneDepForDoneEntry
                // The dep may have transitioned from done to dirty (rewound) between when the
                // function read it and now. Notify the graph inconsistency receiver so that we
                // can crash if that's unexpected. Only after a value or an error: after a null
                // return Java registers the dep with `enqueueChild`
                // (AbstractParallelEvaluator.java:763, :402), which enqueues it if it needs
                // scheduling and notes nothing.
                if registration == DepRegistration::ReturnedValueOrError {
                    self.ev
                        .graph_inconsistency_receiver()
                        .note_inconsistency_and_maybe_throw(
                            requester.key,
                            Some(std::slice::from_ref(&dep.key)),
                            Inconsistency::BuildingParentFoundUndoneChild,
                        );
                }
                if submit {
                    self.submit_node_task(&dep.key);
                }
                undone.push((dep, tri_state));
                if let Some(listened_call) = listened_call {
                    self.ev.graph.listeners_for_testing.notify(
                        &dep.key,
                        listened_call,
                        crate::graph_listener::Order::After,
                        Context::Key(requester.key.clone()),
                    );
                }
                continue;
            }
            let version = dep_state.entry.get_version();
            drop(dep_state);
            if let Some(listened_call) = listened_call {
                self.ev.graph.listeners_for_testing.notify(
                    &dep.key,
                    listened_call,
                    crate::graph_listener::Order::After,
                    Context::Key(requester.key.clone()),
                );
            }
            notify_graph_listener!(
                self.ev.graph,
                requester.key,
                Signal,
                Before,
                Context::Key(dep.key.clone())
            );
            if requester
                .node
                .lock()
                .entry
                .signal_dep(version, Some(&dep.key))
            {
                self_signalled = true;
            }
            notify_graph_listener!(
                self.ev.graph,
                requester.key,
                Signal,
                After,
                Context::Key(dep.key.clone())
            );
        }
        if !undone.is_empty() && restartable_requester {
            // Java: DEP_NOT_DONE; the caller commits only if a signal made the node ready
            // (AbstractParallelEvaluator.java:1059-1067).
            return (self_signalled, true);
        }
        if !undone.is_empty() {
            // Java: DEP_NOT_DONE. The node is not committed; a dep that needs scheduling is
            // enqueued, and the node runs again when its undone deps signal it.
            // PORT: blocking engine: this thread evaluates (or waits for) each undone dep now,
            // which signals the node when it is done, and the node's thread runs its function
            // again (`NodeState::restart_requested`).
            requester.node.lock().set_restart_requested(true);
            let mut undone_kind: Option<DoneKind> = None;
            let mut restartable_undone: Vec<(SkyKey, NodeRef)> = vec![];
            for (dep, dependency_state) in undone {
                if self.ev.is_restartable(&dep.key) {
                    restartable_undone.push((dep.key.clone(), dep.node.clone()));
                    continue;
                }
                if let Some(kind) =
                    self.eval_undone_dep(&dep.key, &dep.node, dependency_state, requester)
                {
                    undone_kind = Some(worse_undone_kind(undone_kind, kind));
                }
            }
            if !restartable_undone.is_empty() {
                // PORT: blocking engine (deleted in stage 7; restart plan r9 section 6, state 1):
                // the restartable deps, enqueued above, are waited for by one park.
                for entry in self.park_for_outcomes(&restartable_undone, Some(requester)) {
                    if entry.is_undone_view() {
                        undone_kind = Some(worse_undone_kind(undone_kind, entry.kind));
                    }
                }
            }
            if let Some(kind) = undone_kind {
                let mut state = requester.node.lock();
                let merged = worse_undone_kind(state.undone_dep(), kind);
                state.set_undone_dep(Some(merged));
            }
            return (false, true);
        }
        (self_signalled, false)
    }

    /// Takes the claim of a node that `register_done_deps` claimed and that nobody has started to
    /// evaluate (`NodeState::claimed_not_started`): the calling thread becomes its owner and must
    /// evaluate it. `false` if the node is no such claim (its owner is evaluating it, or it has an
    /// outcome).
    ///
    /// PORT: blocking engine. Java enqueues a dep that needs scheduling at once
    /// (`maybeHandleUndoneDepForDoneEntry`, AbstractParallelEvaluator.java:1130) and no thread
    /// waits for the evaluation of another; here the first thread that needs the dep evaluates
    /// it, so that no thread blocks on a claim no thread evaluates (the claiming thread itself
    /// included, when an earlier undone dep needs it), and every awaited node has an owner whose
    /// stack holds it, as `wait_for`'s cycle detection needs.
    fn take_unstarted_claim(&self, state: &mut crate::in_memory_graph::NodeState) -> bool {
        if !state.claimed_not_started() {
            return false;
        }
        // Claimed while still marked unstarted: the claim continues the registering thread's,
        // which never publishes, and supersedes nothing (`NodeState::claim`).
        state.claim();
        state.set_claimed_not_started(false);
        true
    }

    /// Evaluates or waits for `key`, which the node `requester` was just registered with and
    /// which answered `dependency_state` (`NEEDS_SCHEDULING` or `ALREADY_EVALUATING`): the
    /// steps of [`Run::eval_dep`] after the registration.
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:1115 AbstractParallelEvaluator.maybeHandleUndoneDepForDoneEntry
    fn eval_undone_dep(
        &self,
        key: &SkyKey,
        node: &NodeRef,
        dependency_state: DependencyState,
        requester: &Requester<'_>,
    ) -> Option<DoneKind> {
        let undone_kind = |entry: Arc<DoneEntry>| entry.is_undone_view().then_some(entry.kind);
        let mut state = node.lock();
        match dependency_state {
            // `register_done_deps` claimed a dep that needs scheduling (and enqueued it) and left
            // the claim unstarted. If it still is, this thread evaluates the dep now. A dep that
            // answered ALREADY_EVALUATING may hold another registration's unstarted claim: this
            // thread evaluates it as well.
            DependencyState::NeedsScheduling | DependencyState::AlreadyEvaluating
                if self.take_unstarted_claim(&mut state) =>
            {
                drop(state);
                undone_kind(self.compute_claimed_dep(key, node))
            }
            DependencyState::NeedsScheduling | DependencyState::AlreadyEvaluating => {
                // The answer of the registration can be out of date by now (this thread may have
                // evaluated earlier undone deps inline): the dep has an outcome (done, or ended
                // in this evaluation), or a thread owns it and is evaluating it, and this thread
                // waits for it like any requester; or it has neither, because it finished and was
                // dirtied again (rewound) since the answer, and nothing evaluates it now. Then
                // there is nothing to wait for: the node runs again (`restart_requested`), and its
                // next request of the dep registers anew (`eval_dep`).
                // PORT: blocking engine. Java enqueues the dep at the registration and consults
                // nothing later (AbstractParallelEvaluator.java:1127-1131); the requester is
                // signalled when the dep is done.
                if let Some(outcome) = state.outcome_entry() {
                    return undone_kind(outcome);
                }
                if state.owner().is_none() {
                    return None;
                }
                drop(state);
                let outcome = self.wait_for(key, node, Some(requester.key), Some(requester.node));
                if outcome.kind == DoneKind::Rewound {
                    // Rewound after its commit while this thread waited: as above.
                    return None;
                }
                undone_kind(outcome)
            }
            DependencyState::Done => unreachable!("an undone dep"),
        }
    }

    /// Releases the claims that registering deferred deps took (`register_deferred_deps`) and
    /// that nobody started: the node ends in flight with `kind` as its outcome, as a node Java
    /// enqueued and whose evaluation never ran because the evaluation stopped first (an error
    /// without keep_going, an interrupt). A claim another thread took is that thread's.
    fn release_deferred_claims(&self, deferred: &[(SkyKey, NodeRef)], kind: DoneKind) {
        for (_key, dep_node) in deferred {
            let mut state = dep_node.lock();
            if self.take_unstarted_claim(&mut state) {
                drop(state);
                dep_node.publish_outcome(Arc::new(DoneEntry::undone(kind)));
                self.completions.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    /// Removes from the node the deps the function requested that were not done when it read
    /// them (Java: `SkyFunctionEnvironment.removeUndoneNewlyRequestedDeps`). The set is what the
    /// function saw at the request (its `requested` entries), never the deps' doneness now: Java
    /// removes every dep that was `NULL_MARKER` when read, and does not look at it again.
    ///
    /// PORT: Java never registered such a dep (it removes it before registering); a request here
    /// registered it (see [`Environment`]'s requests, `lookup_deferring`), so the registration is
    /// taken back as if it had never been made: the dep leaves the node's temporary direct deps,
    /// the node leaves the dep's reverse deps (for a dep of the last build, `commitAndGetParents`
    /// does that, as in Java), and a signal the dep gave the node no longer counts. Per dep:
    /// - a claim nobody started (a deferred dep): it never signalled the node; only the node's
    ///   registration is taken back (see below);
    /// - a dep another thread evaluates and has not committed: the reverse dep is taken back under
    ///   the dep's lock, so its commit, which reads its reverse deps under that lock, does not
    ///   signal the node (for a dep of the last build, the `CHECK` the registration added is
    ///   taken back instead, and the reverse dep of the last build stays);
    /// - a dep that is done (committed, now or before the registration): its outcome is waited
    ///   for, which is published after its signals, and its one signal is taken back; except a
    ///   dep marked clean with an error in this evaluation without keep_going while the node was
    ///   registered with it: that path signals no parent (AbstractParallelEvaluator.java:365-370;
    ///   [`Run::unsignalled_rdeps`]), so there is no signal to take back (review NEW-1 of
    ///   2026-12-12);
    /// - a dep that is not done now but signalled the node before it was rewound (read
    ///   `Rewound`, done at the registration, or committed under the claim the node registered
    ///   under, [`DeferredDep::generation`]): that claim's signals are waited for, and its one
    ///   signal is taken back (review OPEN-1 of 2026-12-12).
    ///
    /// Returns the deps taken back (for [`Run::never_evaluated`], if the node commits).
    ///
    /// With `only_deferred`, only the deps the function deferred and did not complete
    /// (`Environment::lookup_deferring`): Java never registered them, as its function returned
    /// null with a child error before they were enqueued (AbstractParallelEvaluator.java:625-684),
    /// or returned a `Reset` (AbstractParallelEvaluator.java:569-579).
    ///
    /// A claim nobody started is not released: only the node's
    /// registration is taken back (its reverse dep, or for a dep of the last build the `CHECK`
    /// it added), and the claim stays for the next request of the dep, which evaluates it
    /// (`take_unstarted_claim`): the node's next run, after a `Reset` or a rewound dep, or
    /// another node's request. A node that ends instead releases its deferred claims in
    /// `evaluate_node_once` (`release_deferred_claims`), once it knows that it does not run
    /// again (review F-2 of 2026-12-04). After a `Reset` a claim nothing requests stays in
    /// flight, like the released claims of an ending evaluation, and the next evaluation deletes
    /// it.
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:853 SkyFunctionEnvironment.removeUndoneNewlyRequestedDeps
    fn remove_undone_newly_requested_deps(
        &self,
        sky_key: &SkyKey,
        node: &NodeRef,
        st: &mut EnvState,
        only_deferred: bool,
    ) -> HashSet<SkyKey> {
        let undone: Vec<(SkyKey, DoneKind)> = {
            let requested = st.requested.lock();
            st.deps
                .get_all_elements_as_iterable()
                .filter_map(|k| {
                    requested
                        .get(k)
                        .filter(|e| {
                            e.is_undone_view() && (!only_deferred || e.kind == DoneKind::Pending)
                        })
                        .map(|e| (k.clone(), e.kind))
                })
                .collect()
        };
        if undone.is_empty() {
            return HashSet::new();
        }
        // How the node registered with each dep it deferred and did not complete: whether the dep
        // was done then (and signalled the node then), and under which claim of the dep
        // (`NodeState::claim_generation`). A dep with a `Pending` entry is one of these.
        let registrations: HashMap<&SkyKey, (bool, u16)> = st
            .deferred
            .iter()
            .map(|d| (&d.key, (d.registered_done, d.generation)))
            .collect();
        let mut removed: HashSet<SkyKey> = HashSet::new();
        let mut signals_to_take_back = 0usize;
        for (dep, kind) in &undone {
            removed.insert(dep.clone());
            let Some(dep_node) = self.ev.graph.get_if_present(dep) else {
                continue;
            };
            let old = st.old_deps.contains(dep);
            let registration = registrations.get(dep).copied();
            let mut dep_state = dep_node.lock();
            // Whether a dep that is not done now signalled the node before (review OPEN-1 of
            // 2026-12-12): read `Rewound` (it signalled, then was rewound, before the node read
            // it); done when the node registered with it; or committed under the claim the node
            // registered under, and rewound since: then a later claim superseded that one
            // (another generation; only a rewind of a committed node lets a node be claimed
            // again), or that claim published and nobody claimed the dep again (no owner and no
            // outcome), or it has not published yet (`committed_generation`). Its commit
            // returned the node among its parents, as the node registered under that claim, and
            // it signals all of them before it publishes. A claim that ended without a commit
            // leaves an outcome and never signals.
            let signalled_before_rewind = !dep_state.entry.is_done()
                && (*kind == DoneKind::Rewound
                    || registration.is_some_and(|(registered_done, generation)| {
                        registered_done
                            || dep_state.claim_generation() != generation
                            || (!dep_state.has_outcome()
                                && (dep_state.owner().is_none()
                                    || dep_state.committed_generation() == Some(generation)))
                    }));
            if signalled_before_rewind {
                // Wait until that claim's signals are sent, then take one back. A dep of the last
                // build keeps its reverse dep (the commit consolidated this registration's
                // `CHECK`, or the registration found it done and added none).
                if let Some((false, generation)) = registration {
                    drop(dep_state);
                    dep_node.wait_for_signals_of_claim(generation);
                    dep_state = dep_node.lock();
                }
                signals_to_take_back += 1;
                if !old && (dep_state.entry.keeps_edges() || !dep_state.entry.is_done()) {
                    dep_state.entry.remove_reverse_dep(sky_key.clone());
                }
                continue;
            }
            if dep_state.claimed_not_started() {
                // Left for the next request of the dep; it never signalled the node. A dep of the
                // last build loses the `CHECK` this registration added, or the next request's
                // `CHECK` would be a second one (review F-3 of 2026-12-04).
                if old {
                    // A claim nobody started is not done, so it holds this registration's CHECK.
                    check_state!(
                        dep_state.entry.take_back_check(sky_key),
                        "No CHECK of {:?} on the unstarted claim {:?}",
                        sky_key,
                        dep
                    );
                } else {
                    dep_state.entry.remove_reverse_dep(sky_key.clone());
                }
                continue;
            }
            let committed_or_ended = dep_state.entry.is_done() || dep_state.has_outcome();
            if !committed_or_ended && !old {
                // Not committed: its commit will not see this node.
                dep_state.entry.remove_reverse_dep(sky_key.clone());
                continue;
            }
            if !committed_or_ended && dep_state.owner().is_none() {
                // Nothing evaluates it, and it never signalled the node (see above).
                continue;
            }
            if !committed_or_ended && dep_state.entry.take_back_check(sky_key) {
                // A dep of the last build another thread evaluates, not committed: its commit,
                // which consolidates the operations under this lock, no longer finds this
                // registration and does not signal the node; the reverse dep of the last build
                // stays, as in Java, which never registered the dep. No wait for the dep's end
                // (review F-7 of 2026-12-04).
                continue;
            }
            // Committed, or ended, or a dep of the last build that another thread evaluates and
            // whose registration added no CHECK (it was done then, and rewound since): wait until
            // its signals are sent. The
            // owner publishes the outcome after them; a dep done before this evaluation has no
            // owner and no outcome, and signalled the node when it registered.
            let in_flight = !dep_state.has_outcome() && dep_state.owner().is_some();
            drop(dep_state);
            if in_flight {
                let _ = self.wait_for(dep, &dep_node, Some(sky_key), None);
            }
            // A claim that a later one superseded may still be signalling (review O-2 of
            // 2026-12-12); the later claim's outcome may already be published.
            let generation = dep_node.lock().claim_generation();
            dep_node.wait_for_signals_of_claim(generation);
            let mut dep_state = dep_node.lock();
            if dep_state.entry.is_done() {
                // It signalled the node once (at its commit or its mark as clean, or at the
                // registration), unless it was marked clean with an error without keep_going
                // while the node was registered with it, which signals no parent (review NEW-1
                // of 2026-12-12).
                let signalled = !self
                    .unsignalled_rdeps
                    .lock()
                    .get(dep)
                    .is_some_and(|rdeps| rdeps.contains(sky_key));
                if signalled {
                    signals_to_take_back += 1;
                }
            }
            // A done entry without edges keeps no reverse deps: its `setValue` dropped them with
            // its building state, and its `removeReverseDep` requires that state (review F-1 of
            // 2026-12-04).
            // Java: com/google/devtools/build/skyframe/NonIncrementalInMemoryNodeEntry.java:62 NonIncrementalInMemoryNodeEntry.setValue
            // Java: com/google/devtools/build/skyframe/NonIncrementalInMemoryNodeEntry.java:175 NonIncrementalInMemoryNodeEntry.removeReverseDep
            if !old && (dep_state.entry.keeps_edges() || !dep_state.entry.is_done()) {
                dep_state.entry.remove_reverse_dep(sky_key.clone());
            }
        }
        {
            let mut state = node.lock();
            state.entry.remove_unfinished_deps(&removed);
            for _ in 0..signals_to_take_back {
                state.entry.forget_signal_of_taken_back_dep();
            }
        }
        st.deps.remove(&removed);
        removed
    }

    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:966 AbstractParallelEvaluator.maybeHandleRegisteringNewlyDiscoveredDepsForDoneEntry
    ///
    /// PORT: Java's first step, `if (!keepGoing) env.removeUndoneNewlyRequestedDeps()`, is
    /// [`Run::remove_undone_newly_requested_deps`], called by the caller first.
    fn maybe_handle_registering_newly_discovered_deps_for_done_entry(
        &self,
        sky_key: &SkyKey,
        node: &NodeRef,
        st: &mut EnvState,
    ) -> bool {
        if st.pending.is_empty() {
            return false;
        }
        let requester = Requester {
            key: sky_key,
            node,
            old_deps: &st.old_deps,
        };
        let (self_signalled, dirty_dep_found) = if self.ev.is_restartable(sky_key) {
            // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:983 AbstractParallelEvaluator.maybeHandleRegisteringNewlyDiscoveredDepsForDoneEntry
            {
                let mut state = node.lock();
                let mut it = st.pending.iter();
                for &size in &st.pending_group_sizes {
                    let group: Vec<SkyKey> =
                        it.by_ref().take(size).map(|p| p.key.clone()).collect();
                    state.entry.add_temporary_direct_dep_group(group);
                }
            }
            let r = self.register_done_deps_noting_undone(
                &requester,
                &st.pending,
                DepRegistration::ReturnedValueOrError,
            );
            st.pending.clear();
            st.pending_group_sizes.clear();
            r
        } else {
            let self_signalled = self.register_pending_deps(
                &requester,
                &mut st.pending,
                &mut st.pending_group_sizes,
                DepRegistration::ReturnedValueOrError,
            );
            (self_signalled, node.lock().restart_requested())
        };
        check_state!(
            self_signalled || dirty_dep_found,
            "{:?} {:?}",
            sky_key,
            node.lock().entry
        );
        !self_signalled
    }

    /// Decides how a node finishes from what its function returned and what it saw of its deps.
    /// Ports the part of `AbstractParallelEvaluator.Evaluate.run` after `compute` returns.
    ///
    /// PORT: where Java enqueues the not-done deps and restarts the function when they are done,
    /// the deps here were computed by the requests themselves. A dep that is still not done
    /// afterwards (the evaluation is aborting, it is in a cycle, it was interrupted) never will
    /// be in this evaluation, and neither will this node: it ends "undone", in flight with the
    /// deps it registered, which is the in-flight `NodeEntry` Java leaves behind for error
    /// bubbling, cycle detection and deletion at the next evaluation.
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:473 Evaluate.run
    fn resolve(
        &self,
        key: &SkyKey,
        node: &NodeRef,
        env: Environment<'_>,
        r: ComputeResult,
    ) -> Arc<DoneEntry> {
        // Java reads `keepGoing(skyKey)` at each use below.
        let keep_going = self.keep_going(key);
        let external_deps = env.external_deps();
        let (mut st, values_missing, listener) = env.into_parts();
        // The restartable mode: the run's requests registered nothing (`EnvState::new_deps`).
        let restartable = self.ev.is_restartable(key);
        let ret = match r {
            Ok(Some(v)) => Ret::Value(v),
            Ok(None) => Ret::Null,
            Err(ComputeError::Exception(e)) => Ret::Threw(e),
            Err(ComputeError::Interrupted(_)) => {
                // Stopped because the evaluation stopped without an interrupt: it failed, or its
                // visitor blocks new actions (an unhandled throwable with FAIL_FAST,
                // AbstractQueueVisitor.java:489-491), where Java's evaluation ends with that
                // throwable, not with an interruption (`Environment::depend_on_future`).
                if self.ev.interrupted.load(Ordering::SeqCst)
                    || !(self.aborting.load(Ordering::SeqCst) || self.visitor_blocks_new_actions())
                {
                    self.saw_interrupt.store(true, Ordering::SeqCst);
                    return Arc::new(DoneEntry::undone(DoneKind::Interrupted));
                }
                Ret::Abandoned
            }
        };
        if matches!(ret, Ret::Threw(_)) {
            // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:480 Evaluate.run
            self.state_cache.invalidate(key);
        }
        if st.interrupted_dep {
            self.saw_interrupt.store(true, Ordering::SeqCst);
            return Arc::new(DoneEntry::undone(DoneKind::Interrupted));
        }

        // In keep-going mode, we do not let SkyFunctions complete with a thrown error if they
        // have missing deps. Instead, we wait until their deps are done and restart the
        // SkyFunction, so we can have a definitive error and definitive graph structure, thus
        // avoiding non-determinism. It's completely reasonable for SkyFunctions to throw eagerly
        // because they do not know if they are in keep-going mode.
        // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:487 Evaluate.run
        if let Ret::Threw(builder_exception) = &ret
            && (!keep_going || !values_missing)
        {
            if restartable {
                // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:974 AbstractParallelEvaluator.maybeHandleRegisteringNewlyDiscoveredDepsForDoneEntry
                // Without keep_going the deps that were not done leave the run's new deps
                // (`removeUndoneNewlyRequestedDeps`); the others are registered below as the
                // done deps of a blocking run are.
                st.new_deps_to_pending(!keep_going);
            }
            // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:512 Evaluate.run
            let should_fail_fast = !keep_going || builder_exception.is_catastrophic();
            if should_fail_fast && self.aborting.load(Ordering::SeqCst) {
                // PORT: not the first error. Java registers the function's new deps
                // (maybeHandleRegisteringNewlyDiscoveredDepsForDoneEntry, which first drops those
                // that were not done) and then finds that the evaluation already failed. Here
                // the deps that were not done were registered by the requests that waited for
                // them, and the registrations stay: in Java this function would have thrown
                // before such a dep was evaluated, and been the first error; error bubbling goes
                // through this node instead (`Run::bubble_error_up`). The done deps are
                // registered as in Java.
                let requester = Requester {
                    key,
                    node,
                    old_deps: &st.old_deps,
                };
                self.register_pending_deps(
                    &requester,
                    &mut st.pending,
                    &mut st.pending_group_sizes,
                    DepRegistration::ReturnedValueOrError,
                );
                return Arc::new(DoneEntry::undone(DoneKind::Aborted));
            }
            // PORT: `nodeEntry.hasUnsignaledDeps()` is only true with partial reevaluation.
            // Unstarted claims stay: `maybe_handle_registering_newly_discovered_deps_for_done_entry`
            // may still find a rewound dep and make the node run again, and the run takes them;
            // otherwise `evaluate_node_once` releases them after this (review F-2 of 2026-12-04).
            // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:496 Evaluate.run
            // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:974 AbstractParallelEvaluator.maybeHandleRegisteringNewlyDiscoveredDepsForDoneEntry
            let taken_back = if !keep_going && values_missing && !restartable {
                self.remove_undone_newly_requested_deps(key, node, &mut st, false)
            } else {
                HashSet::new()
            };
            if self
                .maybe_handle_registering_newly_discovered_deps_for_done_entry(key, node, &mut st)
            {
                // A newly requested dep transitioned from done to dirty before this node
                // finished (another node's rewind graph named it). It is not safe to set the
                // error because the now-dirty dep has not signaled this node.
                // PORT: blocking engine. `register_done_deps` evaluated the dep and set
                // `restart_requested`, so `evaluate_node_once` discards this outcome and runs the
                // function again (Java returns, and the dep's signal re-enqueues the node); a
                // dep that ended undone ends the node the same way (`undone_dep`).
                return Arc::new(DoneEntry::undone(DoneKind::Aborted));
            }
            if should_fail_fast {
                // After we commit this error to the graph but before the doMutatingEvaluation
                // call completes with the error there is a race-like opportunity for the error to
                // be used, either by an in-flight computation or by a future computation.
                if !self.prevent_new_evaluations() {
                    // This is not the first error encountered, so we ignore it so that we can
                    // terminate with the first error.
                    return Arc::new(DoneEntry::undone(DoneKind::Aborted));
                } else {
                    // PORT: the record's exception is the SkyFunctionException's cause (Blaze's
                    // exception carries no Java subclass name, which Java prints first, e.g.
                    // `...RepositoryFunctionException: <cause>`), without the stack frames.
                    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:522 AbstractParallelEvaluator.Evaluate.run
                    blaze_util::server_logger::warning(
                        "com.google.devtools.build.skyframe.AbstractParallelEvaluator$Evaluate",
                        "run",
                        &format!("Aborting evaluation while evaluating {:?}", key),
                        Some(&builder_exception.cause.to_string()),
                    );
                }
            }
            self.undone_deps_of_committed.lock().extend(taken_back);
            // Java: isAnyDirectDepErrorTransitivelyTransient ||
            // isAnyNewlyRequestedDepErrorTransitivelyTransient
            let is_transitively_transient = builder_exception.is_transient()
                || st.requested.lock().values().any(|e| {
                    e.error
                        .as_ref()
                        .is_some_and(|e| e.is_transitively_transient())
                });
            let error_info =
                ErrorInfo::from_exception(builder_exception, is_transitively_transient);
            // The failure is recorded before any waiter can see the node done
            // (`entry_seen_in_normal_evaluation`). Lock order: failure, then nodes.
            let failure = should_fail_fast.then(|| self.failure.lock());
            self.set_error(key, node, &error_info, &st.old_deps);
            let events = listener.report_events_for_commit(node, &st.requested);
            let (rdeps_to_bubble_up_to, snapshot) = self.commit_and_get_parents(
                key,
                node,
                None,
                Some(error_info),
                &[],
                events,
                &st.old_deps,
            );
            if let Some(mut failure) = failure {
                self.signal_parents_on_abort(key, &rdeps_to_bubble_up_to, snapshot.version);
                // PORT: without the requesters whose request closed a cycle through this node.
                // They are below it: in Java they would have been evaluated only after this
                // node's function returned null, and then it could not have committed. (Reached
                // by a function that throws although a dep is missing; Java commits that error
                // without ever evaluating what is below.)
                let cycle_rdeps = node.lock().cycle_rdeps_vec();
                failure.get_or_insert_with(|| SchedulerError {
                    error_info: snapshot.error.clone().expect("fail fast with an error"),
                    failed_value: key.clone(),
                    rdeps_to_bubble_up_to: rdeps_to_bubble_up_to
                        .iter()
                        .filter(|k| !cycle_rdeps.contains(k))
                        .cloned()
                        .collect(),
                });
                drop(failure);
                self.stop_in_flight_jobs();
                return snapshot;
            }
            self.signal_parents_and_enqueue_if_ready(key, &rdeps_to_bubble_up_to, snapshot.version);
            return snapshot;
        }

        if let Ret::Value(value) = ret {
            // PORT: `nodeEntry.hasUnsignaledDeps()` is only true with partial reevaluation.
            check_state!(
                !values_missing,
                "Evaluation of {:?} returned non-null value but requested dependencies that \
                 weren't computed yet (one of {:?}), NodeEntry: {:?}",
                key,
                st.deps,
                node.lock().entry
            );
            if restartable {
                st.new_deps_to_pending(false);
            }
            // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:605 Evaluate.run
            self.state_cache.invalidate(key);
            let _state = StateGuard::new(self.progress(), key, NodeState::Commit);
            // We don't expect any unfinished deps in a keep-going build. (Values are not missing
            // here, checked above.)
            if self
                .maybe_handle_registering_newly_discovered_deps_for_done_entry(key, node, &mut st)
            {
                // A newly requested dep transitioned from done to dirty before this node
                // finished. This node will be signalled again, and so we should return.
                return Arc::new(DoneEntry::undone(DoneKind::Aborted));
            }
            let events = listener.report_events_for_commit(node, &st.requested);
            let (reverse_deps, snapshot) = self.commit_and_get_parents(
                key,
                node,
                Some(value),
                None,
                &st.child_error_infos,
                events,
                &st.old_deps,
            );
            self.signal_parents_and_enqueue_if_ready(key, &reverse_deps, snapshot.version);
            return snapshot;
        }

        // The function stopped with `Interrupted` because the evaluation is aborting (or its
        // visitor blocks new actions, see `Ret::Abandoned`). Java: the
        // InterruptedException leaves the node as it was: nothing is committed, nothing is
        // registered with its deps (SchedulerException.ofInterruption).
        if matches!(ret, Ret::Abandoned) {
            return Arc::new(DoneEntry::undone(DoneKind::Aborted));
        }
        // From here on the function returned null (in keep_going also: threw with deps missing).

        if restartable {
            if st.dep_error.is_none() {
                return self.register_deps_after_restartable_run(key, node, st, listener);
            }
            // The child in error is among the run's new deps if this run requested it (Java's
            // `newDeps.contains(childErrorKey)`, AbstractParallelEvaluator.java:640); only its
            // edge is added below.
            st.new_deps_to_pending(true);
        }
        if let Some((child_error_key, child_error_info)) = st.dep_error.clone() {
            // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:628 Evaluate.run
            check_state!(
                !keep_going,
                "{:?} {:?} {:?}",
                key,
                node.lock().entry,
                child_error_key
            );
            // Deps the function deferred and did not complete: Java's function returned null
            // before they were enqueued, and they are never registered (`newDeps` are added
            // only on the path below this one). Take their registrations back.
            if !st.deferred.is_empty() {
                // Unstarted claims stay until `evaluate_node_once` releases them, after the node
                // knows whether it runs again (review F-2 of 2026-12-04).
                let taken_back = self.remove_undone_newly_requested_deps(key, node, &mut st, true);
                self.undone_deps_of_committed.lock().extend(taken_back);
            }
            // We encountered a child error in noKeepGoing mode, so we want to fail fast. But we
            // first need to add the edge between the current node and the child error it
            // requested so that error bubbling can occur. Note that this edge will subsequently
            // be removed during graph cleaning (since the current node will never be committed to
            // the graph).
            if let Some(i) = st.pending.iter().position(|p| p.key == child_error_key) {
                // Add this dep if it was just requested. In certain rare race conditions (see
                // MemoizingEvaluatorTest.cachedErrorCausesRestart) this dep may have already been
                // requested.
                let child_error_entry = st.pending[i].node.clone();
                node.lock()
                    .entry
                    .add_singleton_temporary_direct_dep(child_error_key.clone());
                let listened_call = self.ev.graph.listeners_for_testing.is_installed().then(|| {
                    if st.old_deps.contains(&child_error_key) {
                        crate::graph_listener::EventType::CheckIfDone
                    } else {
                        crate::graph_listener::EventType::AddReverseDep
                    }
                });
                if let Some(listened_call) = listened_call {
                    self.ev.graph.listeners_for_testing.notify(
                        &child_error_key,
                        listened_call,
                        crate::graph_listener::Order::Before,
                        Context::Key(key.clone()),
                    );
                }
                let child_error_state = {
                    let mut state = child_error_entry.lock();
                    if st.old_deps.contains(&child_error_key) {
                        state.entry.check_if_done_for_dirty_reverse_dep(key.clone())
                    } else {
                        state
                            .entry
                            .add_reverse_dep_and_check_if_done(Some(key.clone()))
                    }
                };
                if let Some(listened_call) = listened_call {
                    self.ev.graph.listeners_for_testing.notify(
                        &child_error_key,
                        listened_call,
                        crate::graph_listener::Order::After,
                        Context::Key(key.clone()),
                    );
                }
                if child_error_state != DependencyState::Done {
                    // The child in error may have transitioned from done to dirty between when
                    // this node discovered the error and now. Notify the graph inconsistency
                    // receiver so that we can crash if that's unexpected. The child is not
                    // enqueued: the evaluation is about to stop.
                    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:657 AbstractParallelEvaluator.Evaluate.run
                    self.ev
                        .graph_inconsistency_receiver()
                        .note_inconsistency_and_maybe_throw(
                            key,
                            Some(std::slice::from_ref(&child_error_key)),
                            Inconsistency::BuildingParentFoundUndoneChild,
                        );
                }
            }
            self.prevent_new_evaluations();
            // Java: throw SchedulerException.ofError(childErrorInfo, childErrorKey,
            // ImmutableSet.of(skyKey)); the visitor keeps the first exception thrown.
            self.failure.lock().get_or_insert_with(|| SchedulerError {
                error_info: child_error_info.clone(),
                failed_value: child_error_key.clone(),
                rdeps_to_bubble_up_to: vec![key.clone()],
            });
            self.stop_in_flight_jobs();
            return Arc::new(DoneEntry::awaiting_deps(DoneKind::Aborted));
        }

        // Add all the newly requested dependencies to the temporary direct deps. Note that
        // newDirectDeps does not contain any elements in common with the already existing
        // temporary direct deps.
        {
            let requester = Requester {
                key,
                node,
                old_deps: &st.old_deps,
            };
            self.register_pending_deps(
                &requester,
                &mut st.pending,
                &mut st.pending_group_sizes,
                DepRegistration::ReturnedNull,
            );
        }
        if node.lock().restart_requested() {
            // A dep found undone (rewound) when registered: the node runs again
            // (`evaluate_node`).
            return Arc::new(DoneEntry::undone(DoneKind::Aborted));
        }

        // If there are external deps, we register that fact on the NodeEntry before we enqueue
        // child nodes in order to prevent the current node from being re-enqueued between here
        // and the call to registerExternalDeps below.
        // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:722 Evaluate.run
        // PORT: the blocking engine records an external dep only for a future that completed
        // after the evaluation failed or its visitor blocked new actions
        // (`Environment::depend_on_future`, step A-4b of the restart plan, erratum 15 section 3):
        // the node is not run again in this evaluation and stays in flight, awaiting its deps.
        if let Some(external_deps) = external_deps {
            let ready = {
                let mut state = node.lock();
                state.entry.add_external_dep();
                // Java: `registerExternalDeps` (:777): when every future is complete the node is
                // signalled and, if that makes it ready, enqueued; the enqueue is dropped, as the
                // evaluation prevents new evaluations or its visitor blocks new actions
                // (NodeEntryVisitor.java:234-238; AbstractQueueVisitor.java:429-433). Only its
                // progress bookkeeping remains (`enqueue_progress`).
                // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:152 NodeEntryVisitor.registerExternalDeps
                if external_deps.iter().all(|future| future.is_done()) {
                    let version = state.entry.get_version();
                    state.entry.signal_dep(version, None)
                } else {
                    false
                }
            };
            if ready {
                self.enqueue_progress(key);
            }
            // Nothing of the loop Java runs between :722 and :777 (the enqueue of the run's new
            // deps) is owed here: the run's deps were evaluated by its requests and the last ones
            // registered just above (`register_pending_deps`; see this function's doc), and no
            // enqueue starts once new evaluations are prevented (NodeEntryVisitor.java:234-238).
            // The kind follows the rule below: a dep aborted, else one in a cycle; with neither it
            // is `Aborted`, the port's own kind (Java has none) for a node the stopped evaluation
            // left in flight. `InCycle` without a dep in a cycle would send the cycle detector
            // after a cycle that does not exist (review condition A-10).
            let kind = if st.in_cycle_dep && !st.aborted_dep {
                DoneKind::InCycle
            } else {
                DoneKind::Aborted
            };
            return Arc::new(DoneEntry::awaiting_deps(kind));
        }

        // Java enqueues the deps that are not done and returns; the node is restarted when they
        // are. Here a dep that is not done after it was requested never will be.
        if st.aborted_dep || st.in_cycle_dep {
            let kind = if st.aborted_dep {
                DoneKind::Aborted
            } else {
                DoneKind::InCycle
            };
            return Arc::new(DoneEntry::awaiting_deps(kind));
        }

        // PORT: every dep the function requested is done; Java restarts the function, which
        // requests no new dep and returns null again (`newDeps.isEmpty()`). The blocking engine
        // does not run it again.
        // If there were no newly requested dependencies, then at least one of them was in error
        // or there is a bug in the SkyFunction implementation. The environment has collected its
        // errors, so we just order it to be built.
        check_state!(
            !st.child_error_infos.is_empty(),
            "Evaluation of SkyKey failed and no dependencies were requested: {:?} {:?}",
            key,
            node.lock().entry
        );
        // If the child error was catastrophic, committing this parent to the graph is not
        // necessary, but since we don't do error bubbling in catastrophes, it doesn't violate any
        // invariants either.
        let events = listener.report_events_for_commit(node, &st.requested);
        let (reverse_deps, snapshot) = self.commit_and_get_parents(
            key,
            node,
            None,
            None,
            &st.child_error_infos,
            events,
            &st.old_deps,
        );
        self.signal_parents_and_enqueue_if_ready(key, &reverse_deps, snapshot.version);
        snapshot
    }

    /// Set this node to be in error. The node's value must not have already been set. However,
    /// all dependencies of this node *must* already have been registered, since this method may
    /// register a dependence on the error transience node, which should always be the last dep.
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:423 SkyFunctionEnvironment.setError
    pub(crate) fn set_error(
        &self,
        sky_key: &SkyKey,
        node: &NodeRef,
        error_info: &ErrorInfo,
        old_deps: &IndexSet<SkyKey>,
    ) {
        if error_info.is_directly_transient() {
            let error_transience_node = check_not_null!(
                self.ev.graph.get_if_present(&ERROR_TRANSIENCE_KEY),
                "Null error value? {:?}",
                sky_key
            );
            let listened_call = self.ev.graph.listeners_for_testing.is_installed().then(|| {
                if old_deps.contains(&*ERROR_TRANSIENCE_KEY) {
                    crate::graph_listener::EventType::CheckIfDone
                } else {
                    crate::graph_listener::EventType::AddReverseDep
                }
            });
            if let Some(listened_call) = listened_call {
                self.ev.graph.listeners_for_testing.notify(
                    &ERROR_TRANSIENCE_KEY,
                    listened_call,
                    crate::graph_listener::Order::Before,
                    Context::Key(sky_key.clone()),
                );
            }
            let tri_state = {
                let mut state = error_transience_node.lock();
                if old_deps.contains(&*ERROR_TRANSIENCE_KEY) {
                    state
                        .entry
                        .check_if_done_for_dirty_reverse_dep(sky_key.clone())
                } else {
                    state
                        .entry
                        .add_reverse_dep_and_check_if_done(Some(sky_key.clone()))
                }
            };
            if let Some(listened_call) = listened_call {
                self.ev.graph.listeners_for_testing.notify(
                    &ERROR_TRANSIENCE_KEY,
                    listened_call,
                    crate::graph_listener::Order::After,
                    Context::Key(sky_key.clone()),
                );
            }
            check_state!(
                tri_state == DependencyState::Done,
                "{:?} {:?} {:?}",
                sky_key,
                tri_state,
                error_info
            );
            notify_graph_listener!(
                self.ev.graph,
                sky_key,
                Signal,
                Before,
                Context::Key(ERROR_TRANSIENCE_KEY.clone())
            );
            let mut state = node.lock();
            state
                .entry
                .add_singleton_temporary_direct_dep(ERROR_TRANSIENCE_KEY.clone());
            state
                .entry
                .signal_dep(self.graph_version, Some(&ERROR_TRANSIENCE_KEY));
            drop(state);
            notify_graph_listener!(
                self.ev.graph,
                sky_key,
                Signal,
                After,
                Context::Key(ERROR_TRANSIENCE_KEY.clone())
            );
        }
    }

    /// Applies the change to the graph (mostly) atomically and returns parents to potentially
    /// signal and enqueue, with the node's new snapshot.
    ///
    /// `error_info` is the error set with `setError`, if any; `events` is what
    /// `reportEventsAndGetEventsToStore` returned (the caller calls it first: it reads only the
    /// environment and the node's deps, as `getErrorInfoToUse` does).
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:916 SkyFunctionEnvironment.commitAndGetParents
    pub(crate) fn commit_and_get_parents(
        &self,
        sky_key: &SkyKey,
        node: &NodeRef,
        value: Option<SkyValue>,
        error_info: Option<ErrorInfo>,
        child_error_infos: &[Arc<ErrorInfo>],
        events: NestedSet<StoredReportable>,
        old_deps: &IndexSet<SkyKey>,
    ) -> (IndexSet<SkyKey>, Arc<DoneEntry>) {
        // Construct the definitive error info, if there is one.
        let error_info = match error_info {
            Some(e) => Some(e),
            // Java: com/google/devtools/build/skyframe/ErrorInfoManager.java:31 ErrorInfoManager.getErrorInfoToUse
            // Java: com/google/devtools/build/skyframe/ErrorInfoManager.java:42 ErrorInfoManager.UseChildErrorInfoIfNecessary.<init>
            // Java: com/google/devtools/build/skyframe/ErrorInfoManager.java:55 UseChildErrorInfoIfNecessary.getErrorInfoToUse
            None if child_error_infos.is_empty() => None,
            None => {
                let error_info =
                    ErrorInfo::from_child_errors(sky_key, child_error_infos.iter().map(|e| &**e));
                Some(if value.is_some() {
                    ErrorInfo::with_value(&error_info)
                } else {
                    error_info
                })
            }
        };

        // We have the following implications:
        // errorInfo == null => value != null => enqueueParents.
        // All these implications are strict:
        // (1) errorInfo != null && value != null happens for values with recoverable errors.
        // (2) value == null && enqueueParents happens for values that are found to have errors
        // during a --keep_going build.
        let value_with_metadata = match &value {
            None => {
                let error_info = check_not_null!(error_info.clone(), "{:?}", sky_key);
                ValueWithMetadata::error(error_info, events)
            }
            Some(v) => ValueWithMetadata::normal(Some(v.clone()), error_info.clone(), events),
        };
        let (deps_to_remove, deps_for_receiver) = {
            let mut state = node.lock();
            let temporary_direct_deps = state.entry.get_temporary_direct_deps();
            let deps_for_receiver = self
                .ev
                .has_user_progress_receiver
                .then(|| temporary_direct_deps.clone());
            // `old_deps` is the union of the old deps and the reset deps (getResetDirectDeps),
            // taken where the node starts evaluating (see `evaluate_node`).
            let deps_to_remove: Vec<SkyKey> = if old_deps.is_empty() {
                vec![]
            } else {
                // Remove the rdep on this entry for each of 1) its old deps from a prior
                // evaluation that are no longer direct deps and 2) reset deps that were not
                // requested again post-restart.
                let temporary_set = temporary_direct_deps.to_set();
                old_deps
                    .iter()
                    .filter(|k| !temporary_set.contains(*k))
                    .cloned()
                    .collect()
            };
            (deps_to_remove, deps_for_receiver)
        };
        for key in &deps_to_remove {
            let old_dep_entry = check_not_null!(self.ev.graph.get_if_present(key), "{:?}", key);
            notify_graph_listener!(
                self.ev.graph,
                key,
                RemoveReverseDep,
                Before,
                Context::Key(sky_key.clone())
            );
            old_dep_entry
                .lock()
                .entry
                .remove_reverse_dep(sky_key.clone());
            notify_graph_listener!(
                self.ev.graph,
                key,
                RemoveReverseDep,
                After,
                Context::Key(sky_key.clone())
            );
        }

        // If this entry is dirty, setValue may not actually change it, if it determines that the
        // data being written now is the same as the data already present in the entry. We detect
        // this case by comparing versions before and after setting the value.
        notify_graph_listener!(
            self.ev.graph,
            sky_key,
            SetValue,
            Before,
            Context::Value(value.clone())
        );
        let (reverse_deps, snapshot, changed) = {
            let mut state = node.lock();
            let previous_version = state.entry.get_version();
            let reverse_deps = state
                .entry
                .set_value(value_with_metadata, self.graph_version, None);
            let current_version = state.entry.get_version();
            state.refresh_snapshot();
            if state.owner().is_some() {
                // A claim's commit: its caller signals the parents it returns (review OPEN-1 of
                // 2026-12-12). The cycle detectors commit after the threads ended.
                state.note_signalling_commit();
            }
            (
                reverse_deps,
                state.snapshot().expect("set_value made the node done"),
                current_version != previous_version,
            )
        };
        notify_graph_listener!(
            self.ev.graph,
            sky_key,
            SetValue,
            After,
            Context::Value(value.clone())
        );
        #[cfg(test)]
        let reverse_deps = self.ev.deterministic_rdeps(reverse_deps);

        // Tell the receiver that this value was built. If currentVersion.equals(evaluationVersion),
        // it was evaluated this run, and so was changed. Otherwise, it is less than
        // evaluationVersion, by the Preconditions check above, and was not actually changed this
        // run -- when it was written above, its version stayed below this update's version, so
        // its value remains the same.
        self.progress().evaluated(
            sky_key,
            EvaluationState::get(value.as_ref(), changed),
            if changed { value.as_ref() } else { None },
            if changed { error_info.as_ref() } else { None },
            // PORT: the deps are only copied for a receiver the caller gave; the receiver the
            // evaluator wraps by default ignores them.
            Some(deps_for_receiver.as_ref().unwrap_or(&GroupedDeps::new())),
        );

        (reverse_deps, snapshot)
    }

    /// Java: `ParallelEvaluatorContext.signalParentsAndEnqueueIfReady`.
    ///
    /// PORT: a restartable parent that the signal made ready is enqueued, as in Java. A blocking
    /// parent is blocked in its request for this node and wakes up when its outcome is published
    /// (after this), which is Java's re-enqueueing (blocking engine, deleted in stage 7).
    // Java: com/google/devtools/build/skyframe/ParallelEvaluatorContext.java:120 ParallelEvaluatorContext.signalParentsAndEnqueueIfReady
    fn signal_parents_and_enqueue_if_ready(
        &self,
        sky_key: &SkyKey,
        parents: &IndexSet<SkyKey>,
        version: Version,
    ) {
        // PORT: no Java counterpart (blocking engine, deleted in stage 7; restart plan r9
        // :949-962, N-29, erratum 10 E3): when this thread computes `sky_key` inline, the pushes
        // are kept in order, with the inline parent's place, and made at the end of the loop
        // (`finish_inline_signals`). Java pushes each parent as its signal makes it ready
        // (ParallelEvaluatorContext.java:125-127); this differs at more than one thread in that
        // no parent is pushed before every parent is signalled, and another thread that makes
        // the last signal of a later parent can push it before this loop pushes an earlier one.
        // Neither gives a run order Java cannot give (restart plan erratum 12, G1):
        // - both pushes on deques of workers of the parent's pool: two deques, each run by its
        //   own thread, so Java gives both orders by timing;
        // - a push submitted from a thread outside the parent's pool: Java's pools are JDK
        //   fork-join pools (QuiescingExecutorsImpl.java:132-165), where a submitting thread's
        //   queue is chosen by its own probe and a worker scans the queues from a random start
        //   (JDK 25.0.1 src.zip: ForkJoinPool.java:2569-2626, :1975-1986), so two submissions
        //   from two threads run in either order, whichever came first;
        // - one of each: two queues in Java as here, both orders by timing.
        let inline_parent = inline_parent_of(sky_key);
        let mut pushes: Option<Vec<SignalPush>> = inline_parent.as_ref().map(|_| Vec::new());
        for parent in parents {
            let entry = check_not_null!(self.ev.graph.get_if_present(parent), "{:?}", parent);
            notify_graph_listener!(
                self.ev.graph,
                parent,
                Signal,
                Before,
                Context::Key(sky_key.clone())
            );
            let evaluation_required = entry.lock().entry.signal_dep(version, Some(sky_key));
            notify_graph_listener!(
                self.ev.graph,
                parent,
                Signal,
                After,
                Context::Key(sky_key.clone())
            );
            // PORT: Java's `|| parent.supportsPartialReevaluation()` is for partial reevaluation
            // (not ported in the evaluator).
            if evaluation_required && self.ev.is_restartable(parent) {
                match &mut pushes {
                    Some(pushes) => pushes.push(SignalPush::Enqueue(parent.clone())),
                    None => self.enqueue_node_task(parent),
                }
            } else if evaluation_required && inline_parent.as_ref() == Some(parent) {
                // The stack returns into it: no frame of it is parked.
                if let Some(pushes) = &mut pushes {
                    pushes.push(SignalPush::InlineParent);
                }
            } else if evaluation_required {
                // PORT: blocking engine (deleted in stage 7; restart plan r9 section 6, state 1,
                // step 4): a blocking frame parked on its node's deps goes on where Java enqueues
                // the parent again, by the park's resume, pushed here at the parent's place
                // among the reverse deps. None once evaluations are prevented, as Java's
                // `enqueueEvaluation` drops the enqueue (NodeEntryVisitor.java:232-238): the frame
                // returns by the wait for a free slot.
                let ticket = self.take_ticket(parent);
                if let Some(ticket) = ticket
                    && !self.aborting.load(Ordering::SeqCst)
                {
                    match &mut pushes {
                        Some(pushes) => pushes.push(SignalPush::Resume(ticket)),
                        None => {
                            ticket.push_resume();
                        }
                    }
                }
            }
        }
        if let Some(pushes) = pushes {
            self.finish_inline_signals(sky_key, pushes);
        }
    }

    /// The end of the signal loop of a key this thread computes inline: the pushes before the
    /// inline parent's place are made now; if any comes after it, those are left to
    /// [`Run::return_to_inline_parent_by_resume`] at the key's publication, else
    /// they are made now too and the stack returns into the parent at once (Java would run the
    /// parent next). Once evaluations are prevented, everything is made now: Java's
    /// `enqueueEvaluation` drops the parent's enqueue (NodeEntryVisitor.java:232-238).
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7; N-29, erratum 10 E3).
    fn finish_inline_signals(&self, sky_key: &SkyKey, mut pushes: Vec<SignalPush>) {
        let place = pushes
            .iter()
            .position(|p| matches!(p, SignalPush::InlineParent));
        let after = match place {
            Some(i) if i + 1 < pushes.len() && !self.aborting.load(Ordering::SeqCst) => {
                let after = pushes.split_off(i + 1);
                pushes.pop();
                Some(after)
            }
            _ => None,
        };
        for push in pushes {
            self.perform_signal_push(push);
        }
        if let Some(after) = after {
            INLINE_RETURN_BY_RESUME.with(|r| {
                let previous = r.borrow_mut().replace((sky_key.clone(), after));
                check_state!(
                    previous.is_none(),
                    "two inline returns by resume pending at the commit of {:?}",
                    sky_key
                );
            });
        }
    }

    // Java: com/google/devtools/build/skyframe/ParallelEvaluatorContext.java:108 ParallelEvaluatorContext.signalParentsOnAbort
    pub(crate) fn signal_parents_on_abort(
        &self,
        sky_key: &SkyKey,
        parents: &IndexSet<SkyKey>,
        version: Version,
    ) {
        for parent in parents {
            let entry = check_not_null!(self.ev.graph.get_if_present(parent), "{:?}", parent);
            let mut state = entry.lock();
            if !state.entry.is_done() {
                // In cycles, we can have parents that are already done.
                // Test hook: the BEFORE event is emitted under the parent's lock here (the
                // doneness check and the signal are one step).
                notify_graph_listener!(
                    self.ev.graph,
                    parent,
                    Signal,
                    Before,
                    Context::Key(sky_key.clone())
                );
                state.entry.signal_dep(version, Some(sky_key));
                drop(state);
                notify_graph_listener!(
                    self.ev.graph,
                    parent,
                    Signal,
                    After,
                    Context::Key(sky_key.clone())
                );
            }
        }
    }

    /// Java: `replay(transitiveEvents)`: reports the events not reported yet.
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:833 AbstractParallelEvaluator.replay
    pub(crate) fn replay(&self, transitive_events: &NestedSet<StoredReportable>) {
        // Replaying actions is done on a small number of nodes, but potentially over a large
        // dependency graph. Under those conditions, using the regular NestedSet flattening with
        // .toList() is more efficient than using NestedSetVisitor's custom traversal logic.
        if transitive_events.is_empty() {
            return;
        }
        let reporter = &*self.ctx.event_handler;
        let list = transitive_events.to_list();
        NestedSetVisitor::new(
            |e: &StoredReportable| report_stored(e, reporter),
            &self.ev.emitted_event_state,
        )
        .visit_collection(list.iter());
    }

    /// Java: `getReplayingNestedSetEventVisitor().visit(events)`.
    // Java: com/google/devtools/build/skyframe/ParallelEvaluatorContext.java:91 ParallelEvaluatorContext.replayingNestedSetEventVisitor
    pub(crate) fn replay_visit(&self, events: &NestedSet<StoredReportable>) {
        let reporter = &*self.ctx.event_handler;
        NestedSetVisitor::new(
            |e: &StoredReportable| report_stored(e, reporter),
            &self.ev.emitted_event_state,
        )
        .visit(events);
    }

    /// Blocks until `node` has an outcome in this evaluation, detecting cycles first. Returns an
    /// "in cycle" entry when waiting would close a cycle, and a [`DoneKind::Rewound`] entry when
    /// the node was rewound after its commit and nothing evaluates it now
    /// (`Node::wait_for_outcome_noting`).
    ///
    /// With `resumed_with`, the requester's node: the wait is a park, forced and with the
    /// continue flag, whose resume the owner's commit pushes at the requester's place among its
    /// reverse deps (restart plan r9 :963-972, N-31). Its other ends (the node rewound, a dropped
    /// hand-off, an abort) return by the wait for a slot. Without: the slot is given back while
    /// blocked (`managed_block(false, ..)`).
    fn wait_for(
        &self,
        key: &SkyKey,
        node: &NodeRef,
        requester: Option<&SkyKey>,
        resumed_with: Option<&NodeRef>,
    ) -> Arc<DoneEntry> {
        let me = std::thread::current().id();
        if let Some(answer) =
            self.record_wait_unless_in_cycle(me, key, node, requester, EAGER_CYCLE_CHECK_KEYS)
        {
            return answer;
        }
        // Whether the wait graph has this wait (a wait that closed a cycle has left it).
        let recorded = Cell::new(true);
        let flags = Arc::new(NodeWait::default());
        let token = self.park(Parked::Node(node.clone(), key.clone(), flags.clone()));
        let recorded_ref = &recorded;
        let wait = move || {
            let stop = || self.is_released(key);
            let mut check_after = CYCLE_CHECK_AFTER;
            let result = loop {
                match node.wait_for_outcome_noting(
                    &flags.seen,
                    &stop,
                    &flags.check_cycle,
                    check_after,
                ) {
                    OutcomeWait::Outcome(entry) => break entry,
                    OutcomeWait::NoOwner => {
                        break Arc::new(DoneEntry::undone(DoneKind::Rewound));
                    }
                    OutcomeWait::Stopped => break self.released_answer(key, node, requester),
                    OutcomeWait::CheckCycle => {
                        check_after = (check_after * 2).min(CYCLE_CHECK_AT_MOST_AFTER);
                        let closes_cycle = {
                            let mut w = self.ev.waits.lock();
                            let found = Self::find_cycle(&w, me, usize::MAX) == CycleSearch::Cycle;
                            if found {
                                // The waiter has its answer: this is no longer a parked thread
                                // that waits for another (set before the graph shows the wait
                                // gone).
                                flags.seen.store(true, Ordering::SeqCst);
                                if let Some(v) = w.waiting.get_mut(&me) {
                                    v.pop();
                                }
                            }
                            found
                        };
                        flags.check_cycle.store(false, Ordering::SeqCst);
                        if closes_cycle {
                            recorded_ref.set(false);
                            match self.in_cycle_answer(node, requester) {
                                Some(answer) => break answer,
                                None => {
                                    // Done, its owner is signalling its parents: wait on.
                                    self.record_wait(me, key);
                                    recorded_ref.set(true);
                                }
                            }
                        }
                    }
                }
            };
            #[cfg(test)]
            if let Some(delay) = wake_delay_for_testing(key) {
                std::thread::sleep(delay);
            }
            result
        };
        // PORT: no Java counterpart (blocking engine, deleted in stage 7; Java's node is
        // re-enqueued when its dep signals it, ParallelEvaluatorContext.java:120-127).
        // Restart plan r9 :963-972 (N-31): the owner is a parked frame, which goes on only by a
        // resume, so this wait does not end by its owner running (I1).
        let owner_parked = node
            .lock()
            .owner()
            .is_some_and(|owner| self.parked_frames.lock().contains(&owner));
        let result = match (requester, resumed_with) {
            (Some(requester), Some(requester_node)) if owner_parked => {
                // The wait takes the continue flag and is forced, and its resume is pushed by
                // the owner's commit at the requester's place. It is a parked thread of the
                // activity account (`Parked::Node`, review A-2 of 2026-12-22; erratum 13, r10's
                // N-31 line). The requester's lock is held until the ticket is recorded: the
                // commit that signals the requester takes that lock first, so it finds the
                // ticket (lock order: a node's lock, then the pool's state).
                let _frame = ParkedFrame::enter(self);
                let state = requester_node.lock();
                let result = managed_block_parked(true, move |ticket| {
                    // A requester whose deps have all signalled is not resumed by a commit: it
                    // returns by the wait for a slot once the outcome is published.
                    if !ticket.is_inert() && state.entry.has_unsignaled_deps() {
                        self.record_ticket(requester, ticket);
                    }
                    drop(state);
                    wait()
                });
                self.drop_ticket(requester);
                result
            }
            // Invariant (I1): the node waited for is computed by a running thread, never by a
            // task that has not started (an unstarted claim is taken over by its requester,
            // `take_unstarted_claim`), so the wait ends without this slot; except a key its
            // claimer handed to a task of the key's own pool (`compute_in_pool`), which that pool
            // starts a worker for. If the owner parks later, its park is forced and its stack
            // goes on by its resume.
            // PORT: the plan forces every such wait and resumes it at the requester's place
            // (r9 :963-972); here only a wait on a parked frame is, so that the thread cap
            // (`EvaluationContext::max_threads`, until stage 7) holds for the others, which
            // return by the wait for a slot as before 0b.
            _ => managed_block(false, wait),
        };
        // PORT: the woken frame goes on with its function also when the evaluation stopped
        // meanwhile (no keep_going, first error; a crash; an interrupt; also after a state-1
        // park, `Run::park_for_outcomes`). What it runs then is Java's run that read the dep as
        // null and went on to its end: the request shows the dep missing
        // (`Run::entry_seen_in_normal_evaluation`), and the run's events and posts not stored
        // for replay reach the reporter as that Java run's do. Java's re-run with the dep's value
        // never starts then (NodeEntryVisitor.java:234-238, AbstractQueueVisitor.java:429-433)
        // and has no counterpart here (restart plan erratum 15). Deviation of the blocking engine
        // until stage 7: the rest of the run executes after the deps it waited for were
        // evaluated, where Java's ran before, so a key it requests then that only those
        // evaluations made done reads done here and not done in Java's run (erratum 15, section
        // 4); a key not done then computes nothing (`compute_claimed_now`).
        self.unpark(token);
        if recorded.get()
            && let Some(v) = self.ev.waits.lock().waiting.get_mut(&me)
        {
            v.pop();
        }
        result
    }

    /// Records in the wait graph that the calling thread, `me`, waits for `key`.
    fn record_wait(&self, me: ThreadId, key: &SkyKey) {
        let mut w = self.ev.waits.lock();
        let frames = w.stacks.get(&me).map_or(0, Vec::len);
        w.waiting
            .entry(me)
            .or_default()
            .push((frames, WaitKeys::One(key.clone())));
    }

    /// Records the wait of the calling thread, `me`, for `node` ([`Run::record_wait`]), unless a
    /// search of at most `keys` keys finds that it closes a cycle: then its answer.
    fn record_wait_unless_in_cycle(
        &self,
        me: ThreadId,
        key: &SkyKey,
        node: &NodeRef,
        requester: Option<&SkyKey>,
        keys: usize,
    ) -> Option<Arc<DoneEntry>> {
        {
            let mut w = self.ev.waits.lock();
            let frames = w.stacks.get(&me).map_or(0, Vec::len);
            w.waiting
                .entry(me)
                .or_default()
                .push((frames, WaitKeys::One(key.clone())));
            if Self::find_cycle(&w, me, keys) != CycleSearch::Cycle {
                return None;
            }
            if let Some(v) = w.waiting.get_mut(&me) {
                v.pop();
            }
        }
        let answer = self.in_cycle_answer(node, requester);
        if answer.is_none() {
            // Done, its owner is signalling its parents: wait for the outcome.
            self.record_wait(me, key);
        }
        answer
    }

    /// The answer of a wait for `node` that closes a cycle: its outcome if it has one, an "in
    /// cycle" entry, with `requester` recorded as a requester whose request closed a cycle
    /// through the node, or `None` for a node that is done and has no outcome yet.
    fn in_cycle_answer(
        &self,
        node: &NodeRef,
        requester: Option<&SkyKey>,
    ) -> Option<Arc<DoneEntry>> {
        let mut state = node.lock();
        if let Some(outcome) = state.outcome_entry() {
            return Some(outcome);
        }
        if state.entry.is_done() {
            return None;
        }
        if let Some(requester) = requester {
            state.push_cycle_rdep(requester.clone());
        }
        Some(Arc::new(DoneEntry::undone(DoneKind::InCycle)))
    }

    /// Walks the wait-for graph from `me`, looking at `keys` keys at most. Finds a cycle if the
    /// walk returns to `me`.
    fn find_cycle(w: &WaitGraph, me: ThreadId, keys: usize) -> CycleSearch {
        // Walk (thread, stack index) states: "the key at this index of this thread's stack
        // cannot finish until the thread's waits that block that index finish".
        struct Search<'a> {
            w: &'a WaitGraph,
            me: ThreadId,
            /// The lowest stack index of each thread the walk has reached: the waits that block
            /// it are all the waits that block a higher one, and more.
            reached: FastHashMap<ThreadId, usize>,
            keys_left: usize,
        }
        impl Search<'_> {
            /// The walk goes on through `key`.
            fn key(&mut self, key: &SkyKey) -> CycleSearch {
                if self.keys_left == 0 {
                    return CycleSearch::GaveUp;
                }
                self.keys_left -= 1;
                match self.w.key_owners.get(key) {
                    None => CycleSearch::NoCycle,
                    Some(&(owner, index)) => self.owner(owner, index),
                }
            }

            fn owner(&mut self, owner: ThreadId, index: usize) -> CycleSearch {
                if owner == self.me {
                    return CycleSearch::Cycle;
                }
                if self.reached.get(&owner).is_some_and(|&i| i <= index) {
                    return CycleSearch::NoCycle;
                }
                self.reached.insert(owner, index);
                self.waits_of(owner, index)
            }

            fn waits_of(&mut self, t: ThreadId, index: usize) -> CycleSearch {
                let w = self.w;
                let Some(waits) = w.waiting.get(&t) else {
                    return CycleSearch::NoCycle;
                };
                for (frames, keys) in waits {
                    if *frames <= index {
                        continue; // made by a frame pushed after `index`: does not block it
                    }
                    match keys {
                        WaitKeys::One(k) => {
                            let found = self.key(k);
                            if found != CycleSearch::NoCycle {
                                return found;
                            }
                        }
                        WaitKeys::Many(set) if set.len() <= w.key_owners.len() => {
                            for k in set {
                                let found = self.key(k);
                                if found != CycleSearch::NoCycle {
                                    return found;
                                }
                            }
                        }
                        WaitKeys::Many(set) => {
                            for k in w.key_owners.keys().filter(|k| set.contains(k)) {
                                let found = self.key(k);
                                if found != CycleSearch::NoCycle {
                                    return found;
                                }
                            }
                        }
                    }
                }
                CycleSearch::NoCycle
            }
        }
        let Some(my_stack) = w.stacks.get(&me).filter(|s| !s.is_empty()) else {
            return CycleSearch::NoCycle; // nothing on this thread can be awaited by others
        };
        Search {
            w,
            me,
            reached: FastHashMap::default(),
            keys_left: keys,
        }
        .waits_of(me, my_stack.len() - 1)
    }

    /// Registers the node `requester` with deps that were not done when its function requested
    /// them with `Environment::lookup_deferring`, without evaluating them: the node becomes a
    /// reverse dep of each, a dep that is done by now signals it, and a dep that needs scheduling
    /// is claimed by this thread and left unstarted (any thread that needs it first evaluates it,
    /// `take_unstarted_claim`). Returns the deps in the order of `deps`, each with the graph's
    /// node the node was registered with, whether it was done (and signalled the node here), and
    /// the generation of the dep's claim the node registered under
    /// ([`DeferredDep::generation`]).
    ///
    /// Each dep's node is looked up in the graph for its registration
    /// ([`Run::graph_node_for_registration`] with [`DepRegistration::ReturnedNull`]), as Java
    /// gets the nodes when it registers them: a new dep whose node left the graph since the
    /// request read it is created anew (`createIfAbsentBatchAsync`,
    /// AbstractParallelEvaluator.java:744-746), and a missing dep of the last build fails
    /// (`handleKnownChildrenForDirtyNode`, :394-400).
    ///
    /// The deps the node had in its last build are registered first, then the others, each in the
    /// order of `deps` (Java registers after the run: `handleKnownChildrenForDirtyNode` for the old
    /// deps, AbstractParallelEvaluator.java:754-759, then the loop over the new ones, :761-771).
    /// The deps of the last build are Java's `oldDeps` alone (`getAllRemainingDirtyDirectDeps`,
    /// :436, :731-741): a dep registered before a reset keeps its place among the others, though
    /// it is registered as a dep the node already has (`depAlreadyExists` from `resetDeps`, :768).
    /// A dep that is done signals the node right after its own registration, before the next dep
    /// is registered (`enqueueChild`, :192-196).
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:171 Evaluate.enqueueChild
    pub(crate) fn register_deferred_deps(
        &self,
        requester: &Requester<'_>,
        deps: &[PendingDep],
    ) -> Vec<DeferredDep> {
        let nodes: Vec<NodeRef> = deps
            .iter()
            .map(|dep| {
                self.graph_node_for_registration(requester, dep, DepRegistration::ReturnedNull)
            })
            .collect();
        let mut registered_done: Vec<(bool, u16)> = vec![(false, 0); deps.len()];
        let deps_of_last_evaluation = requester
            .node
            .lock()
            .entry
            .get_all_remaining_dirty_direct_deps();
        let is_old = |dep: &PendingDep| deps_of_last_evaluation.contains(&dep.key);
        let order = (0..deps.len())
            .filter(|&i| is_old(&deps[i]))
            .chain((0..deps.len()).filter(|&i| !is_old(&deps[i])));
        for i in order {
            let dep = &deps[i];
            let listened_call = self.ev.graph.listeners_for_testing.is_installed().then(|| {
                if requester.old_deps.contains(&dep.key) {
                    crate::graph_listener::EventType::CheckIfDone
                } else {
                    crate::graph_listener::EventType::AddReverseDep
                }
            });
            if let Some(listened_call) = listened_call {
                self.ev.graph.listeners_for_testing.notify(
                    &dep.key,
                    listened_call,
                    crate::graph_listener::Order::Before,
                    Context::Key(requester.key.clone()),
                );
            }
            let mut dep_state = nodes[i].lock();
            let dependency_state = if requester.old_deps.contains(&dep.key) {
                dep_state
                    .entry
                    .check_if_done_for_dirty_reverse_dep(requester.key.clone())
            } else {
                dep_state
                    .entry
                    .add_reverse_dep_and_check_if_done(Some(requester.key.clone()))
            };
            // A blocking function's deferring lookup of a restartable dep is the blocking
            // request of state 1 (restart plan r9 section 6, state 8): `Environment` hands such
            // deps to `eval_keys`, never here.
            check_state!(
                dependency_state == DependencyState::Done || !self.ev.is_restartable(&dep.key),
                "a deferred restartable dep that is not done: {:?} (requester {:?})",
                dep.key,
                requester.key
            );
            // The claim the node registers under (review OPEN-1 of 2026-12-12).
            let mut done_version: Option<Version> = None;
            let generation = match dependency_state {
                DependencyState::Done => {
                    done_version = Some(dep_state.entry.get_version());
                    let generation = dep_state.claim_generation();
                    drop(dep_state);
                    generation
                }
                DependencyState::NeedsScheduling => {
                    dep_state.claim();
                    // Java: evaluatorContext.getVisitor().enqueueEvaluation(child, skyKey), before
                    // anything can run the child. Here the claim is takeable once the lock is
                    // released, so the dep is enqueued (in flight) first: enqueued after another
                    // thread took and finished it, it would stay in flight although done, and the
                    // next evaluation would delete it with everything above it.
                    self.enqueue_evaluation(&dep.key);
                    dep_state.set_claimed_not_started(true);
                    let generation = dep_state.claim_generation();
                    drop(dep_state);
                    generation
                }
                DependencyState::AlreadyEvaluating => {
                    let generation = dep_state.claim_generation();
                    drop(dep_state);
                    generation
                }
            };
            registered_done[i] = (dependency_state == DependencyState::Done, generation);
            if let Some(listened_call) = listened_call {
                self.ev.graph.listeners_for_testing.notify(
                    &dep.key,
                    listened_call,
                    crate::graph_listener::Order::After,
                    Context::Key(requester.key.clone()),
                );
            }
            if let Some(version) = done_version {
                notify_graph_listener!(
                    self.ev.graph,
                    requester.key,
                    Signal,
                    Before,
                    Context::Key(dep.key.clone())
                );
                requester
                    .node
                    .lock()
                    .entry
                    .signal_dep(version, Some(&dep.key));
                notify_graph_listener!(
                    self.ev.graph,
                    requester.key,
                    Signal,
                    After,
                    Context::Key(dep.key.clone())
                );
            }
        }
        deps.iter()
            .zip(nodes)
            .zip(registered_done)
            .map(|((dep, node), (registered_done, generation))| DeferredDep {
                key: dep.key.clone(),
                node,
                registered_done,
                generation,
            })
            .collect()
    }

    /// Evaluates (or waits for) deps that [`Run::register_deferred_deps`] registered the node
    /// `requester` with: the restart of a function that deferred them. A dep done by now is
    /// read; an unstarted claim is taken and evaluated; a dep another thread evaluates is waited
    /// for. A dep with none of these (it finished and was rewound since) has nothing evaluating
    /// it: it reads as [`DoneKind::Rewound`] and the node's function runs again
    /// (`restart_requested`).
    pub(crate) fn eval_registered_deps(
        &self,
        deferred: &[DeferredDep],
        requester: &Requester<'_>,
    ) -> Vec<Requested> {
        let eval_one = |i: usize| self.eval_registered_dep(&deferred[i], requester);
        if deferred.len() <= 1 {
            return (0..deferred.len()).map(eval_one).collect();
        }
        let keys: Vec<SkyKey> = deferred.iter().map(|d| d.key.clone()).collect();
        let pending: Vec<usize> = (0..deferred.len())
            .filter(|&i| !deferred[i].node.is_done())
            .collect();
        self.eval_batch(&keys, pending, &eval_one)
    }

    fn eval_registered_dep(&self, d: &DeferredDep, requester: &Requester<'_>) -> Requested {
        let mut state = d.node.lock();
        // Java's function got null for the dep: it was not done when asked for (`was_done`
        // false). A dep done at the registration signalled the node then. Any other dep
        // signals the node after it committed, and its done snapshot is visible before that
        // signal: the restart waits for the dep's outcome, which is published after its signals
        // (Java's node runs again only when every dep it registered with has signalled it).
        if d.registered_done
            && let Some(snapshot) = state.snapshot()
        {
            return Requested {
                entry: snapshot,
                was_done: false,
            };
        }
        if self.take_unstarted_claim(&mut state) {
            drop(state);
            let entry = self.compute_claimed_dep(&d.key, &d.node);
            return Requested {
                entry,
                was_done: false,
            };
        }
        if let Some(outcome) = state.outcome_entry() {
            return Requested {
                entry: outcome,
                was_done: false,
            };
        }
        if state.owner().is_some() {
            drop(state);
            let entry = self.wait_for(&d.key, &d.node, Some(requester.key), Some(requester.node));
            if entry.kind == DoneKind::Rewound {
                // Rewound after its commit while this thread waited: as below.
                requester.node.lock().set_restart_requested(true);
            }
            return Requested {
                entry,
                was_done: false,
            };
        }
        // No owner and no outcome: done before this evaluation claimed it, which only a dep
        // done at the registration is; or rewound since it finished.
        if let Some(snapshot) = state.snapshot() {
            return Requested {
                entry: snapshot,
                was_done: false,
            };
        }
        drop(state);
        requester.node.lock().set_restart_requested(true);
        Requested {
            entry: Arc::new(DoneEntry::undone(DoneKind::Rewound)),
            was_done: false,
        }
    }

    /// A function's blocking request of deps that were not done when it asked for them: `deps`
    /// in the request's order, with the nodes the request read. The node is registered with all
    /// of them first, as a deferring request registers it ([`Run::register_deferred_deps`]), and
    /// then they are evaluated or waited for ([`Run::eval_registered_deps`]). On that path a dep
    /// that turned done before the registration reads as not done when asked for (`was_done`
    /// false): Java's run got null for it, and the dep only signals the node at the registration
    /// (AbstractParallelEvaluator.java:192-196). The two branches that go to [`Run::eval_keys`]
    /// (below) answer `was_done` true for such a dep, unlike Java.
    ///
    /// PORT: blocking engine. Java's function returns null, and its deps are registered after the
    /// run: the old ones, then the new ones in request order, each new one enqueued right after
    /// its own registration (AbstractParallelEvaluator.java:744-771, `enqueueChild` :172). Here
    /// the function waits for its deps, so the registration comes before the wait, and none of
    /// this request's own tasks starts before the node is registered with every dep of the
    /// request. Another node's request can take a dep's unstarted claim as soon as that dep's
    /// registration releases its lock, as Java's workers can run a child once it is enqueued
    /// (AbstractParallelEvaluator.java:211-213). A single dep, and a request with a restartable
    /// dep (the blocking request of restart plan r9 section 6, state 1), go to
    /// [`Run::eval_keys`], which registers the node with each dep when that dep's slot runs.
    pub(crate) fn eval_requested_deps(
        &self,
        deps: Vec<PendingDep>,
        requester: &Requester<'_>,
    ) -> Vec<Requested> {
        if deps.len() <= 1 || deps.iter().any(|dep| self.ev.is_restartable(&dep.key)) {
            let keys: Vec<SkyKey> = deps.into_iter().map(|dep| dep.key).collect();
            return self.eval_keys(&keys, Some(requester));
        }
        let deferred = self.register_deferred_deps(requester, &deps);
        self.eval_registered_deps(&deferred, requester)
    }

    /// Computes several keys, handing the ones not done to the evaluation's executor, one task
    /// each. `requester` as in [`Run::eval_dep`].
    pub(crate) fn eval_keys(
        &self,
        keys: &[SkyKey],
        requester: Option<&Requester<'_>>,
    ) -> Vec<Requested> {
        let eval_one = |i: usize| self.eval_dep(&keys[i], requester);
        if keys.len() <= 1 {
            return (0..keys.len()).map(eval_one).collect();
        }
        // Already-done keys need no task.
        let pending: Vec<usize> = (0..keys.len())
            .filter(|&i| !self.ev.is_done(&keys[i]))
            .collect();
        if self.visitor.get().is_some() && pending.iter().any(|&i| self.ev.is_restartable(&keys[i]))
        {
            return self.eval_restartable_batch(keys, pending, requester);
        }
        self.eval_batch(keys, pending, &eval_one)
    }

    /// The parallel part of [`Run::eval_keys`] and [`Run::eval_registered_deps`]: `eval_one(i)`
    /// evaluates (or waits for) `keys[i]` for the requester; `pending` are the indices of the
    /// keys that were not done, the others are handled first, on this thread, in order.
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7). Java's function returns
    /// with values missing and each missing dep is enqueued (`enqueueChild`); here the function
    /// waits for its deps. This thread hands every pending key to the executor as a task, on the
    /// pool Java would choose for the key ([`NodeEntryVisitor::route`]). Of the keys of this
    /// thread's own pool it then takes the ones no task has started, last to first (the
    /// worker's own queue pops last in, first out). An execution-phase key, when this thread
    /// is not of the execution pool, is left to the execution pool, as Java enqueues it there
    /// (NodeEntryVisitor.java:243-260; see [`Run::foreign_pool`] for the keys that are not):
    /// its task takes it, for a stallable key once the go-ahead launches the task from the stall
    /// queue. Then this
    /// thread waits for the rest. Invariants: each key of the batch is evaluated (or waited for)
    /// once, by the one thread that took its slot; a task that finds its slot taken does
    /// nothing; this thread waits only for tasks that have started or that wait for a worker of
    /// another pool, which it makes sure of (`Wake::ensure_workers`); and the wait ends without
    /// this thread's slot, which it gives back (`managed_block`).
    fn eval_batch(
        &self,
        keys: &[SkyKey],
        pending: Vec<usize>,
        eval_one: &(dyn Fn(usize) -> Requested + Sync),
    ) -> Vec<Requested> {
        let mut results: Vec<Option<Requested>> = keys.iter().map(|_| None).collect();
        let Some(visitor) = self.visitor.get().filter(|_| pending.len() > 1) else {
            for (i, r) in results.iter_mut().enumerate() {
                *r = Some(eval_one(i));
            }
            return results.into_iter().map(|r| r.expect("filled")).collect();
        };
        // Done keys are registered (and signal the requester) on this thread, in order.
        // `pending` is strictly sorted ascending, so a cursor scans in O(N) rather than O(N^2).
        let mut p_idx = 0;
        for (i, r) in results.iter_mut().enumerate() {
            if pending.get(p_idx) == Some(&i) {
                p_idx += 1;
            } else {
                *r = Some(eval_one(i));
            }
        }
        let me = std::thread::current().id();
        // Every key of the batch goes to a task, the first one too: Java forks each dep's task
        // onto the requesting worker's own queue, which that worker pops last-in-first-out
        // (NamedForkJoinPool.java:35-39 `asyncMode= false`; JDK 25.0.1 src.zip:
        // ForkJoinPool.java:2920-2925), so at one thread the batch
        // runs from its last key to its first (review F2 of 2026-12-13).
        let rest: Vec<usize> = pending.clone();
        // The parent depends on every key of the batch from now on: record that before any task
        // starts, so a task that asks for a key on this thread's stack sees the cycle. Recording
        // the batch can itself close a cycle (a batch key already in progress that waits on this
        // thread, or is on its stack); a task waiting on such a key could not see it. Then
        // evaluate the batch inline, where each wait detects its own cycle.
        let closes_cycle = {
            let rest_set: FastHashSet<SkyKey> = rest.iter().map(|&i| keys[i].clone()).collect();
            let mut w = self.ev.waits.lock();
            let frames = w.stacks.get(&me).map_or(0, Vec::len);
            w.waiting
                .entry(me)
                .or_default()
                .push((frames, WaitKeys::Many(rest_set)));
            let found = Self::find_cycle(&w, me, usize::MAX) == CycleSearch::Cycle;
            if found && let Some(v) = w.waiting.get_mut(&me) {
                v.pop();
            }
            found
        };
        if closes_cycle {
            for &i in &pending {
                results[i] = Some(eval_one(i));
            }
            return results.into_iter().map(|r| r.expect("filled")).collect();
        }
        let batch = Arc::new(Batch {
            // SAFETY of the lifetime erasure: see `Batch::eval_one`.
            eval_one: unsafe {
                std::mem::transmute::<
                    *const (dyn Fn(usize) -> Requested + Sync + '_),
                    *const (dyn Fn(usize) -> Requested + Sync + 'static),
                >(eval_one as *const _)
            },
            indices: rest.clone(),
            taken: rest.iter().map(|_| AtomicBool::new(false)).collect(),
            results: rest.iter().map(|_| Mutex::new(None)).collect(),
            remaining: Arc::new(AtomicUsize::new(rest.len())),
            mu: Mutex::new(()),
            cv: Condvar::new(),
            panic: Mutex::new(None),
            dropped: Mutex::new(Vec::new()),
            stalled_slots: AtomicBool::new(false),
            #[cfg(test)]
            completion_delay: *self.ev.batch_completion_delay_for_testing.lock(),
        });
        // Whatever happens below (also a panic of this thread's evaluation), no task evaluates
        // a key of the batch after this frame has returned.
        let guard = BatchGuard {
            run: self,
            batch: &batch,
        };
        for (slot, &i) in rest.iter().enumerate() {
            let route = visitor.route(&keys[i]);
            let mut task = SlotTask::new(batch.clone(), slot, false);
            // Java's stall queue holds a stallable key's task until the go-ahead
            // (NodeEntryVisitor.java:256-259, MultiExecutorQueueVisitor.java:100-111); it is
            // counted as stalled once the executor holds it (restart plan erratum 14), launched
            // in the slots' order (:150-158), or dropped unrun at a quiescence without the
            // go-ahead, when the requester finishes its slot as aborted ([`BatchGuard::join`]).
            self.count_task();
            let stalled = self.submit_counted(route, move |run| {
                if task.take() {
                    task.run();
                    run.ev.unregister_thread();
                }
            });
            if stalled {
                batch.stalled_slots.store(true, Ordering::SeqCst);
            }
        }
        // Execution-phase keys asked for from another pool run on the execution pool (Java
        // enqueues them there, NodeEntryVisitor.java:243-260; `foreign_pool`): not here. A
        // stallable one's task waits in the stall queue (above).
        let foreign: Vec<Option<Route>> =
            rest.iter().map(|&i| self.foreign_pool(&keys[i])).collect();
        let left_to_another_pool = foreign.iter().any(Option::is_some);
        if left_to_another_pool {
            self.apply(Wake {
                root_task: None,
                ensure_workers: true,
                drop_stalled: false,
            });
        }
        // The keys of this thread's pool no task has started, last to first, as the worker's own
        // queue pops (the tasks that other workers take start first to last). A slot whose task
        // was dropped (its executor refused it as it was handed on) is not evaluated here: the
        // join finishes it aborted, as Java never runs a refused runnable
        // (AbstractQueueVisitor.java:332-337; [`Batch::abort_slot`]).
        for slot in (0..rest.len()).rev() {
            if foreign[slot].is_none() && !batch.was_dropped(slot) && batch.take(slot) {
                batch.run_slot(slot);
            }
        }
        guard.join();
        drop(guard);
        if let Some(v) = self.ev.waits.lock().waiting.get_mut(&me) {
            v.pop();
        }
        if let Some(p) = batch.panic.lock().take() {
            resume_unwind(p);
        }
        for (slot, &i) in rest.iter().enumerate() {
            results[i] = batch.results[slot].lock().take();
        }
        results.into_iter().map(|r| r.expect("filled")).collect()
    }

    /// Runs [`Run::bubble_error_up`] on a thread with the evaluator's stack size (functions are
    /// re-run there).
    fn bubble_error_up_on_evaluator_thread(
        &self,
        e: &SchedulerError,
        roots: &[SkyKey],
    ) -> Option<BubbleErrorInfo> {
        self.ev.force_reserve_threads(1);
        let r = std::thread::scope(|scope| {
            match self.spawn(scope, || {
                catch_unwind(AssertUnwindSafe(|| self.bubble_error_up(e, roots)))
            }) {
                Ok(h) => match h.join().unwrap_or_else(|p| resume_unwind(p)) {
                    Ok(bubble_error_info) => bubble_error_info,
                    Err(payload) => {
                        self.note_crash(payload);
                        None
                    }
                },
                Err(err) => {
                    self.note_crash(Box::new(format!(
                        "OutOfMemoryError: unable to create evaluator thread for error bubbling: \
                         {err}"
                    )));
                    None
                }
            }
        });
        self.ev.release_threads(1);
        r
    }

    /// Walk up graph to find a top-level node (without parents) that wanted this failure. Store
    /// the failed nodes along the way in a map, with ErrorInfos that are appropriate for that
    /// layer. Example:
    ///
    /// ```text
    ///                      foo   bar
    ///                        \   /
    ///           unrequested   baz
    ///                     \    |
    ///                      failed-node
    /// ```
    ///
    /// User requests foo, bar. When failed-node fails, we look at its parents. unrequested is not
    /// in-flight, so we replace failed-node by baz and repeat. We look at baz's parents. foo is
    /// in-flight, so we replace baz by foo. Since foo is a top-level node and doesn't have
    /// parents, we then break, since we know a top-level node, foo, that depended on the failed
    /// node.
    ///
    /// There's the potential for a weird "track jump" here in the case:
    ///
    /// ```text
    ///                        foo
    ///                       / \
    ///                   fail1 fail2
    /// ```
    ///
    /// If fail1 and fail2 fail simultaneously, fail2 may start propagating up in the loop below.
    /// However, foo requests fail1 first, and then throws an exception based on that. This is not
    /// incorrect, but may be unexpected.
    ///
    /// Returns a map of errors that have been constructed during the bubbling up, so that the
    /// appropriate error can be returned to the caller, even though that error was not written to
    /// the graph. If a cycle is detected during the bubbling, this method aborts and returns null
    /// so that the normal cycle detection can handle the cycle.
    ///
    /// Note that we are not propagating error to the first top-level node but to the highest one,
    /// because during this process we can add useful information about error from other nodes.
    ///
    /// Every node on this walk but the leaf node is not done, by the following argument: the leaf
    /// node is done, but the parents of it that we consider are in `rdepsToBubbleUpTo`. Each
    /// parent is either (1) a parent that requested the leaf node and found it to be in error,
    /// meaning it is not done, or (2) a parent that had registered a dependency on this leaf node
    /// before it finished building. In the second case, that parent would not have been enqueued,
    /// since we failed fast and prevented all new evaluations. Thus, we will only visit
    /// unfinished parents of the leaf node. For the inductive argument, the only parents we
    /// consider are those that were registered during this build (via
    /// `NodeEntry.getInProgressReverseDeps`). Since we don't allow a node to build with
    /// unfinished deps, those parents cannot have built.
    ///
    /// PORT: runs after every evaluator thread of the normal evaluation has finished, as in Java
    /// (`waitForCompletion`). In case (2) the parent was blocked in its dependency request, not
    /// waiting to be enqueued: its run resumed, found the dep missing and finished undone
    /// (`Run::resolve`), so it is unfinished here as well. The interrupt bit Java sets and clears
    /// around each re-run is per environment (`Environment::check_interrupted`), so there is
    /// nothing to clear or restore.
    // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:290 ParallelEvaluator.bubbleErrorUp
    fn bubble_error_up(&self, e: &SchedulerError, roots: &[SkyKey]) -> Option<BubbleErrorInfo> {
        let leaf_failure = &e.error_info;
        let rdeps_to_bubble_up_to = &e.rdeps_to_bubble_up_to;
        // Remove all the compute states so as to give the SkyFunctions a chance to do fresh
        // computations during error bubbling.
        // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:295 ParallelEvaluator.bubbleErrorUp
        self.state_cache.invalidate_all();
        let root_values: HashSet<&SkyKey> = roots.iter().collect();
        let never_evaluated = self.never_evaluated(&root_values);
        let mut error: Arc<ErrorInfo> = leaf_failure.clone();
        let mut error_key = e.failed_value.clone();
        let mut bubble_error_info: BubbleErrorInfo = BubbleErrorInfo::default();
        let mut first_iteration = true;
        loop {
            let error_node = self
                .ev
                .node(&error_key)
                .unwrap_or_else(|| panic!("NullPointerException: {error_key:?}"));
            let (error_entry_done, error_entry_debug, error_entry_snapshot) = {
                let state = error_node.lock();
                (
                    state.entry.is_done(),
                    format!("{:?}", state.entry),
                    state.snapshot(),
                )
            };
            let mut all_reverse_deps: Vec<SkyKey> = if error_entry_done {
                check_state!(
                    first_iteration,
                    "Non-leaf done node reached: {:?} {:?} {:?} {:?} {:?}",
                    error_key,
                    leaf_failure,
                    roots,
                    rdeps_to_bubble_up_to,
                    bubble_error_info
                );
                rdeps_to_bubble_up_to.clone()
            } else {
                check_state!(
                    !first_iteration,
                    "undone first iteration: {:?} {} {:?} {:?} {:?} {:?}",
                    error_key,
                    error_entry_debug,
                    leaf_failure,
                    roots,
                    rdeps_to_bubble_up_to,
                    bubble_error_info
                );
                error_node
                    .lock()
                    .entry
                    .get_in_progress_reverse_deps()
                    .into_iter()
                    .collect()
            };
            // PORT: nodes Java never evaluated registered nothing (`Run::never_evaluated`).
            all_reverse_deps.retain(|parent| !never_evaluated.contains(parent));
            // PORT: a node that took its registration of the error node back
            // (`Run::remove_undone_newly_requested_deps`, after the error node captured its
            // reverse deps at its commit) never registered it in Java: it is no parent (review
            // F-5 of 2026-12-04).
            all_reverse_deps.retain(|parent| {
                self.ev.node(parent).is_none_or(|parent_node| {
                    let mut state = parent_node.lock();
                    state.entry.is_done()
                        || state.entry.get_temporary_direct_deps().contains(&error_key)
                })
            });
            // PORT: Java registers a node as a reverse dep when its function has returned null
            // (`enqueueChild`); a request registers it here, before its function has ended. Only
            // the requesters whose function did return null count: one that then threw (not the
            // first error: ignored) or was interrupted registered nothing in Java. A restartable
            // parent registers only after its function returned null, as in Java, and counts.
            #[allow(unused_mut)]
            let mut reverse_deps: Vec<SkyKey> = all_reverse_deps
                .iter()
                .filter(|parent| {
                    (self.ev.is_restartable(parent) && !self.ev.is_done(parent))
                        || self
                            .ev
                            .done_entry(parent)
                            .is_some_and(|e| !e.is_done() && e.awaits_deps)
                })
                .cloned()
                .collect();
            if reverse_deps.is_empty() && !root_values.contains(&error_key) {
                // PORT: a state Java does not reach. The only requesters of this unfinished node
                // threw after it failed under them (in Java a function that throws with a dep
                // missing throws before that dep is evaluated, and is itself the first error).
                // The error has to reach a top-level node: bubble through such a requester, which
                // may throw again in its error-bubbling run.
                reverse_deps = all_reverse_deps;
            }
            #[cfg(test)]
            if self.ev.deterministic_for_testing.load(Ordering::SeqCst) {
                // Java: DeterministicHelper.ALPHABETICAL_SKYKEY_COMPARATOR
                reverse_deps.sort_by_key(|k| (format!("{:?}", k.argument()), k.function_name().0));
            }
            first_iteration = false;
            // We should break from loop only when node doesn't have any parents.
            if reverse_deps.is_empty() {
                check_state!(
                    root_values.contains(&error_key),
                    "Current key {:?} has to be a top-level key: {:?}",
                    error_key,
                    root_values
                );
                if let Some(value_maybe_with_metadata) = &error_entry_snapshot {
                    self.replay(&value_maybe_with_metadata.get_events());
                }
                break;
            }
            let parent = reverse_deps[0].clone();
            if bubble_error_info.contains_key(&parent) {
                // Bubbled into a cycle. Don't try to bubble anything up. Cycle detection will
                // kick in.
                return None;
            }
            let parent_node = self.ev.node(&parent).unwrap_or_else(|| {
                panic!("NullPointerException: parent {parent:?} of {error_key:?} not in graph")
            });
            let (parent_done, parent_entry_debug, parent_declared_dep, previously_requested_deps) = {
                let mut state = parent_node.lock();
                let done = state.entry.is_done();
                let debug = format!("{:?}", state.entry);
                if done {
                    (true, debug, false, GroupedDeps::new())
                } else {
                    let deps = state.entry.get_temporary_direct_deps().clone();
                    (false, debug, deps.contains(&error_key), deps)
                }
            };
            check_state!(
                !parent_done,
                "We cannot bubble into a done node entry: a done node cannot depend on a not-done \
                 node, and the first errorParent was not done: {:?} {} {:?} {} {:?} {:?} {:?} \
                 {:?}",
                error_key,
                error_entry_debug,
                parent,
                parent_entry_debug,
                leaf_failure,
                roots,
                rdeps_to_bubble_up_to,
                bubble_error_info
            );
            // Expected 6 args, but got 8.
            check_state!(
                self.progress().is_inflight(&parent),
                "In-progress reverse deps can only include in-flight nodes: {:?} {} {:?} {} {:?} \
                 {:?}{}",
                error_key,
                error_entry_debug,
                parent,
                parent_entry_debug,
                leaf_failure,
                roots,
                lenient_extra(&[rdeps_to_bubble_up_to, &bubble_error_info])
            );
            // Expected 6 args, but got 8.
            check_state!(
                parent_declared_dep,
                "In-progress reverse deps can only include nodes that have declared a dep: {:?} \
                 {} {:?} {} {:?} {:?}{}",
                error_key,
                error_entry_debug,
                parent,
                parent_entry_debug,
                leaf_failure,
                roots,
                lenient_extra(&[rdeps_to_bubble_up_to, &bubble_error_info])
            );
            let sky_function = self.function_for(&parent, &parent_node);
            {
                let mut state = parent_node.lock();
                if state.entry.is_dirty() {
                    match state.entry.get_lifecycle_state() {
                        LifecycleState::CheckDependencies => {
                            // If this value's child was bubbled up to, it did not signal this
                            // value, and so we must manually make it ready to build.
                            state.entry.signal_dep(self.graph_version, Some(&error_key));
                            // Fall through to NEEDS_REBUILDING, since state is now
                            // NEEDS_REBUILDING.
                            maybe_mark_rebuilding(&mut state.entry);
                        }
                        LifecycleState::NeedsRebuilding => maybe_mark_rebuilding(&mut state.entry),
                        LifecycleState::Rebuilding => {}
                        _ => panic!(
                            "AssertionError: {parent:?} not in valid dirty state: {:?}",
                            state.entry
                        ),
                    }
                }
            }
            error_key = parent;
            let (env_events, value_with_metadata) = {
                let mut env = Environment::create_for_error(
                    self,
                    &error_key,
                    &parent_node,
                    &*sky_function,
                    previously_requested_deps,
                    &bubble_error_info,
                );
                // This build is only to check if the parent node can give us a better error. We
                // don't care about a return value.
                match sky_function.compute(&error_key, &mut env) {
                    Ok(_) => {}
                    Err(ComputeError::Interrupted(_)) => {
                        // Do nothing.
                        // This throw happens if the builder requested the failed node, and then
                        // checked the interrupted state later -- getValueOrThrow sets the
                        // interrupted bit after the failed value is requested, to prevent the
                        // builder from doing too much work.
                    }
                    Err(ComputeError::Exception(builder_exception)) => {
                        error = Arc::new(ErrorInfo::from_exception(
                            &builder_exception,
                            /* is_transitively_transient= */ false,
                        ));
                    }
                }
                // Builder didn't throw its own exception, so just propagate this one up. (Or it
                // did, and `error` is now that exception.)
                let events = env.report_events_and_get_events_to_store_for_error();
                (
                    events.clone(),
                    ValueWithMetadata::error(
                        ErrorInfo::from_child_errors(&error_key, [&*error]),
                        events,
                    ),
                )
            };
            self.replay(&env_events);
            let entry = Arc::new(DoneEntry {
                kind: DoneKind::Bubbled,
                ..DoneEntry::from_value(&value_with_metadata, Version::minimal())
            });
            bubble_error_info.insert(error_key.clone(), entry);
        }
        Some(bubble_error_info)
    }

    /// The unfinished nodes that exist only because a function asked for them and then threw
    /// although they were missing.
    ///
    /// PORT: Java commits the exception of such a function without ever evaluating the missing
    /// deps (`AbstractParallelEvaluator.java:487-546`: the function threw in the run that
    /// requested them, so `enqueueChild` never ran). Those deps, and what only they went on to
    /// request, do not exist in Java, so they are not reverse deps of anything. Here the request
    /// evaluated them before the function threw, and they registered with the nodes they asked
    /// for, among them nodes above the thrower when there is a cycle. Error bubbling walks up
    /// through reverse deps and must not walk down into them: they have no path to a top-level
    /// node but the one through the thrower.
    ///
    /// A node is in the set if it is unfinished, reachable from such a missing dep through the
    /// deps unfinished nodes declared, not a top-level key, and requested by nodes of the set
    /// only (the thrower's own request was taken back when it committed,
    /// `Run::remove_undone_newly_requested_deps`).
    fn never_evaluated(&self, root_values: &HashSet<&SkyKey>) -> HashSet<SkyKey> {
        let mut to_visit: Vec<SkyKey> = std::mem::take(&mut *self.undone_deps_of_committed.lock());
        let mut candidates: HashSet<SkyKey> = HashSet::new();
        while let Some(key) = to_visit.pop() {
            let Some(node) = self.ev.node(&key) else {
                continue;
            };
            let mut state = node.lock();
            if state.entry.is_done() || !candidates.insert(key) {
                continue;
            }
            to_visit.extend(
                state
                    .entry
                    .get_temporary_direct_deps()
                    .get_all_elements_as_iterable()
                    .cloned(),
            );
        }
        // Take out what something else asked for, until nothing changes.
        loop {
            let evaluated: Vec<SkyKey> = candidates
                .iter()
                .filter(|key| {
                    root_values.contains(key)
                        || self.ev.node(key).is_some_and(|node| {
                            let state = node.lock();
                            !state.entry.is_done()
                                && state
                                    .entry
                                    .get_in_progress_reverse_deps()
                                    .iter()
                                    .any(|requester| !candidates.contains(requester))
                        })
                })
                .cloned()
                .collect();
            if evaluated.is_empty() {
                return candidates;
            }
            for key in &evaluated {
                candidates.remove(key);
            }
        }
    }

    /// Constructs an [`EvaluationResult`] from the graph. Looks for cycles if there are
    /// unfinished nodes but no error was already found through bubbling up (as indicated by
    /// `bubble_error_info` being null).
    // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:506 ParallelEvaluator.constructResult
    fn construct_result(
        &self,
        sky_keys: &[SkyKey],
        bubble_error_info: Option<&BubbleErrorInfo>,
        catastrophe: bool,
    ) -> EvaluationResult {
        let mut result = EvaluationResult::builder();
        let mut cycle_roots: Vec<SkyKey> = vec![];
        for sky_key in sky_keys {
            // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:516 ParallelEvaluator.constructResult
            check_state!(
                !catastrophe || self.keep_going(sky_key),
                "Catastrophe not consistent with keepGoing mode: {:?} {} {:?}",
                sky_key,
                catastrophe,
                bubble_error_info
            );
            // Java: maybeGetValueFromError
            let value_with_metadata = bubble_error_info
                .and_then(|b| b.get(sky_key).cloned())
                .or_else(|| self.ev.committed_entry(sky_key));
            // Cycle checking: if there is a cycle, evaluation cannot progress, therefore, the
            // final values will not be in DONE state when the work runs out.
            let Some(value_with_metadata) = value_with_metadata else {
                // Don't look for cycles if the build failed for a known reason.
                if bubble_error_info.is_none() {
                    cycle_roots.push(sky_key.clone());
                }
                continue;
            };
            let value = &value_with_metadata.value;
            let error_info = value_with_metadata.error.as_deref();
            check_state!(value.is_some() || error_info.is_some(), "{:?}", sky_key);
            // Java: com/google/devtools/build/skyframe/ParallelEvaluator.java:539 ParallelEvaluator.constructResult
            if let Some(error_info) = error_info
                && !self.keep_going(sky_key)
            {
                // value will be null here unless the value was already built on a prior
                // keepGoing build.
                result.add_error(sky_key.clone(), error_info.clone());
                continue;
            }
            match value {
                // Note that we must be in the keepGoing case. Only make this value an error if
                // it doesn't have a value. The error shouldn't matter to the caller since the
                // value succeeded after a fashion.
                None => {
                    result.add_error(sky_key.clone(), error_info.expect("value or error").clone())
                }
                Some(v) => result.add_result(sky_key.clone(), v.clone()),
            }
        }
        if !cycle_roots.is_empty() {
            if self.ctx.detect_cycles {
                SimpleCycleDetector::new(self.ctx.store_exact_cycles).check_for_cycles(
                    &cycle_roots,
                    &mut result,
                    self,
                );
            } else {
                crate::short_circuiting_cycle_detector::ShortCircuitingCycleDetector
                    .check_for_cycles(&cycle_roots, &mut result, self);
            }
        }
        // PORT: no Java counterpart; the message is Blaze's own text, for a state Java cannot
        // reach (erratum 13 section 5): Java's quiescence is exact, so it makes no release, and
        // without keep_going its detector passes over a root with no cycle beneath it
        // (SimpleCycleDetector.java:63-65). A cycle release made at a quiescence that was not one
        // would end frames that could still finish, and the evaluation must not end as if done:
        // when no error bubbled up, the detector must have found a cycle.
        check_state!(
            !self.cycle_release.load(Ordering::SeqCst)
                || bubble_error_info.is_some()
                || catastrophe
                || cycle_roots.is_empty()
                || result.has_cycle_error(),
            "a quiescence release (restart plan state 4) found no cycle: roots {:?}, released {:?}",
            cycle_roots,
            self.released.lock()
        );
        check_state!(
            !result.is_empty() || sky_keys.is_empty(),
            "No result for keys {:?} ({:?} {})",
            sky_keys,
            bubble_error_info,
            catastrophe
        );
        result.maybe_ensure_catastrophe(catastrophe);
        check_state!(
            bubble_error_info.is_none() || result.has_error(),
            "If an error bubbled up, some top-level node must be in error: {:?} {:?}",
            bubble_error_info,
            sky_keys
        );
        result.build()
    }
}

/// If the entry is dirty and not already rebuilding, puts it in a state so that it can rebuild.
// Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:147 AbstractParallelEvaluator.maybeMarkRebuilding
pub(crate) fn maybe_mark_rebuilding(entry: &mut crate::in_memory_node_entry::InMemoryNodeEntry) {
    if entry.is_dirty() && entry.get_lifecycle_state() != LifecycleState::Rebuilding {
        entry.mark_rebuilding();
    }
}

/// Java's `try { progressReceiver.stateStarting(...); ... } finally { stateEnding(...) }`.
struct StateGuard<'a> {
    receiver: &'a DirtyAndInflightTrackingProgressReceiver,
    key: &'a SkyKey,
    state: NodeState,
}

impl<'a> StateGuard<'a> {
    fn new(
        receiver: &'a DirtyAndInflightTrackingProgressReceiver,
        key: &'a SkyKey,
        state: NodeState,
    ) -> Self {
        receiver.state_starting(key, state);
        StateGuard {
            receiver,
            key,
            state,
        }
    }
}

impl Drop for StateGuard<'_> {
    fn drop(&mut self) {
        self.receiver.state_ending(self.key, self.state);
    }
}

/// Java: `NestedSetEventReceiver.accept`: `event.reportTo(reporter)`.
// Java: com/google/devtools/build/skyframe/ParallelEvaluatorContext.java:203 NestedSetEventReceiver.accept
pub(crate) fn report_stored(event: &StoredReportable, reporter: &dyn ExtendedEventHandler) {
    match event {
        StoredReportable::Event(e) => e.report_to(reporter),
        StoredReportable::Post(p) => p.report_to(reporter),
    }
}

// Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:810 Evaluate.prepareCrashMessage
fn prepare_crash_message(sky_key: &SkyKey, reverse_deps: &[SkyKey]) -> String {
    const MAX_REVERSEDEP_DUMP_LENGTH: usize = 1000;
    let mut reverse_dep_dump = String::new();
    for key in reverse_deps {
        if reverse_dep_dump.len() > MAX_REVERSEDEP_DUMP_LENGTH {
            reverse_dep_dump.push_str(", ...");
            break;
        }
        if !reverse_dep_dump.is_empty() {
            reverse_dep_dump.push_str(", ");
        }
        let _ = write!(reverse_dep_dump, "'{key:?}'");
    }
    format!(
        "Unrecoverable error while evaluating node '{sky_key:?}' (requested by nodes \
         {reverse_dep_dump})"
    )
}

/// Java: `new RuntimeException(msg, re)`, whose stack trace prints `msg`, then "Caused by: " and
/// the original exception. Java's `catch (RuntimeException re)` (AbstractParallelEvaluator.java:548)
/// lets an `Error` pass (`StackOverflowError`, `Starlark$UncheckedEvalError`): it reaches the
/// crash handler as it is, without the "Unrecoverable error" line.
///
/// PORT: a panic payload that is a message becomes that text. A message whose first line names a
/// Java class (the text before the first ':' without spaces, or the whole line) whose simple name
/// (after the last '.' or '$') ends in "Error" is such an `Error` and passes unchanged. Any other
/// payload (a typed value some caller downcasts) cannot carry a message and is rethrown as it is.
pub(crate) fn wrap_crash(msg: String, payload: Box<dyn Any + Send>) -> Box<dyn Any + Send> {
    let cause: &str = if let Some(s) = payload.downcast_ref::<&'static str>() {
        s
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s
    } else {
        return payload;
    };
    if is_java_error(cause) {
        return payload;
    }
    Box::new(format!("{msg}\nCaused by: {cause}"))
}

/// Whether a crash message's first line is a Java `Error` (see [`wrap_crash`]).
///
/// PORT: no Java counterpart. Java tells an `Error` from an exception by its class; a crash here
/// is a panic payload, so the class is read from the message's first line, and a class name that
/// ends in `Error` stands for an `Error`. It only shapes the text of a crash message (whether a
/// "Caused by: " cause is wrapped); nothing else depends on it.
fn is_java_error(message: &str) -> bool {
    let first_line = message.lines().next().unwrap_or("");
    let class = first_line.split(':').next().unwrap_or("");
    if class.is_empty() || class.contains(char::is_whitespace) {
        return false;
    }
    let simple = class.rsplit(['.', '$']).next().unwrap_or(class);
    simple.ends_with("Error")
}

#[allow(unused_imports)]
use java_list as _;
