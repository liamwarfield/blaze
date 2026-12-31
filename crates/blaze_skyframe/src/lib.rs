//! Blaze's evaluation engine: a port of Bazel's Skyframe (`com.google.devtools.build.skyframe`)
//! shaped so that `SkyFunction`s port line by line.
//!
//! # Model
//!
//! Bazel's evaluator restarts a function whenever `env.getValue` returns null for a dependency
//! that is not computed yet. Blaze instead *blocks*: `Environment::get_value` computes a missing
//! dependency (inline on this thread, in a task of the evaluation's executor, or by waiting for
//! the thread already computing it) and then returns it. The Java protocol is kept so ported code
//! reads the same:
//!
//! * `get_value` returns `Ok(None)` only when the dependency finished in error, is part of (or
//!   depends on) a cycle, or was abandoned because the evaluation is aborting. As in Java, the
//!   function should then return `Ok(None)` and the engine decides the node's error from its
//!   children (`ErrorInfo::from_child_errors`).
//! * `get_value_or_throw::<K, E>` returns `Ok(Err(e))` when the dependency failed with an `E`
//!   and the evaluation is keep_going or the function is being re-run in error bubbling, like
//!   `getValueOrThrow(key, E.class)`. Without keep_going, in normal evaluation, a dependency in
//!   error is `Ok(Ok(None))` and marks values missing, as in Java.
//!   PORT: Java matches `E` and its subclasses (`throwIfInstanceOf`); the downcast here matches
//!   the one concrete type `E`. For several types or a Java class hierarchy use
//!   `get_value_or_throw_with`, whose closure inspects the exception.
//! * `get_values_and_exceptions` evaluates a batch in parallel and returns a
//!   [`SkyframeLookupResult`] (`get`, `get_or_throw`), like Java. As in Java, where the result is
//!   the environment itself, it reads every dependency the environment has requested, by this
//!   call or any other.
//! * `values_missing()` reports whether any requested dependency was unavailable.
//! * Every dependency request returns `Err(Interrupted)` once the evaluator is interrupted
//!   (Java's `InterruptedException`); `?` propagates it through [`ComputeError`].
//!
//! PORT: dependencies are evaluated in request order, one request at a time: a request returns
//! when its deps have been evaluated as far as they can be. Java collects every dep a run
//! requests and evaluates none of them before the function returns. The difference shows when a
//! function goes on after a missing dep: without keep_going, Java's function that requests a dep
//! not yet built and then one whose error is cached fails on the cached error and the first dep
//! is never evaluated; here the first dep is evaluated (and may fail first). Likewise a function
//! that throws although a dep is missing: Java commits that exception without evaluating the
//! dep; here the dep was evaluated by the request.
//!
//! Each `Evaluator::evaluate(roots, ctx)` call takes its own [`EvaluationContext`]
//! (`keep_going`, parallelism, event handler), like `MemoizingEvaluator.evaluate`. Committed values
//! and errors are memoized in the graph. Nodes Java would not have committed (still in flight when
//! a no-keep-going evaluation aborted, on the error-bubbling path, in or above a cycle that the
//! cycle detector did not reach, interrupted) stay in the graph, not done, until the next
//! `evaluate` deletes them with their reverse transitive closure, as Java does.
//!
//! ## Incremental evaluation
//!
//! The graph is Java's: each node is an `InMemoryNodeEntry` (`IncrementalInMemoryNodeEntry`, or
//! `NonIncrementalInMemoryNodeEntry` with [`EvaluatorBuilder::keep_edges`]`(false)`) driven with
//! Java's calls in Java's order, under graph versions (one per `evaluate`). Between evaluations a
//! caller records changes, applied at the start of the next `evaluate`
//! (`AbstractInMemoryMemoizingEvaluator.evaluate`): [`Evaluator::inject`] (an injected value
//! equal to the node's, by [`Key::values_equal`], changes nothing), [`Evaluator::invalidate`],
//! [`Evaluator::invalidate_transient_errors`], [`Evaluator::delete`],
//! [`Evaluator::delete_dirty`]. Changed nodes are marked changed and their reverse transitive
//! closure dirty; a dirty node that is requested checks the dep groups of its last build in order
//! and is marked clean if none changed, else re-runs its function; a node that re-evaluates to an
//! equal value keeps its version (change pruning). A progress receiver
//! ([`EvaluatorBuilder::progress_receiver`]) is told what Java tells it, and with a storing
//! [`EventFilter`] ([`EvaluatorBuilder::event_filter`]) nodes store their events, which are
//! replayed when a node is reused ([`Evaluator::emitted_event_state`]).
//!
//! PORT: the blocking engine evaluates a dep where Java enqueues it; a node whose dep does not
//! finish in this evaluation (abort, cycle, interrupt) ends this evaluation "undone", its entry
//! still evaluating, which is the in-flight node Java leaves behind. See
//! `docs/skyframe-incremental.d/engine.md` for the mapping.
//!
//! ## Restartable mode (restart plan, stage 0b)
//!
//! A function named with [`EvaluatorBuilder::restartable`] runs as in Java. Its requests only
//! read the graph: a dep that is not done reads as missing and nothing evaluates it during the
//! run. When the function returns `None` (with keep_going also: throws with values missing),
//! the engine registers the run's new deps in Java's order (`AbstractParallelEvaluator.Evaluate
//! .run`, `enqueueChild`): each dep that needs scheduling is handed to its pool, and the node is
//! enqueued again when its last dep signals it, and runs from the top, reading the deps of its
//! earlier runs first. A restartable root is a task of its pool, and in an evaluation with one,
//! every root is one task, in root order. A restartable node's dep whose function is blocking
//! is claimed and handed to its pool; its task computes it as today.
//!
//! PORT: no Java counterpart (the mode flag goes in stage 7, when every function is
//! restartable). In stage 0b only test functions are restartable. A blocking request of a
//! restartable node that is not done (or a deferring lookup with one among its undone deps,
//! which then defers none of them) enqueues it and parks the frame until the node has an
//! outcome, giving its slot back; the commit that makes the frame's node ready pushes the
//! frame's resume where Java enqueues the parent again (states 1 and 8 of the plan). In every
//! mode, a wait for a key whose owner is a parked frame is such a park too (N-31; a wait for a
//! key a running thread computes returns by the wait for a slot, so the thread cap holds), and
//! the commit of a key computed inline that pushes something after its inline parent's place
//! parks its stack after pushing its own resume at that place (N-29), so the parent runs where
//! Java runs it. A dirty restartable node checks the deps of its last build in Java's form: it
//! enqueues a group's deps and returns, and the last one's signal enqueues it again; a run's new
//! deps are split by the deps of the last build as in Java. The evaluation keeps the plan's
//! activity account (running and queued work, roots left, parked threads with what each waits
//! for; erratum 13): at a quiescence with threads parked, a stall gate's waiters are released
//! first, and otherwise the waits of the parked threads end (the cycle release, state 4): they
//! answer that the dep is in a cycle, the frames return with their nodes undone, and the cycle
//! detector reports the cycle as at the end of any evaluation. A stallable key's task (a key
//! handed to the execution pool, a batch's slot, a stallable root, a restartable key's node task)
//! waits in the executor's stall queue without a thread until the go-ahead, counted as stalled,
//! and a quiescence without the go-ahead drops it unrun (erratum 14); a stallable key that a
//! thread claims inline still waits at the stall gate. `Environment::depend_on_future` still
//! waits for its future within the run.

//! ## Errors
//!
//! * keep_going: every node is computed as far as possible. A function that throws while a
//!   requested dependency is missing has its exception ignored, as in Java, and gets its
//!   children's error.
//! * no keep_going: the first exception thrown is committed and stops new work
//!   (`preventNewEvaluations`). Later exceptions are dropped, like Java. No function sees a
//!   dependency's exception in normal evaluation: a function that asked for a dependency in error
//!   gets `None`, returns `Ok(None)`, and its node stays unfinished.
//! * Catastrophic exceptions (`SkyFunctionException::is_catastrophic`) stop a keep_going
//!   evaluation the same way and set `EvaluationResult::catastrophe`.
//!
//! ### Error bubbling
//!
//! After an evaluation has failed that way, and every evaluator thread has stopped, the engine
//! does what `ParallelEvaluator.bubbleErrorUp` does: it walks from the failed node up to a
//! top-level node, one requester per level (the first that registered), and runs each one's
//! function once more with [`Environment::in_error_bubbling`] true. In that run
//!
//! * a dependency request computes nothing: a dep is the error built for it on the way up, or
//!   what is done in the graph, or missing;
//! * `get_value_or_throw` hands the function its dependencies' exceptions, so it can throw a
//!   better one (which replaces the error on the way up) or return anything (ignored);
//! * [`Environment::check_interrupted`] fails once a dependency in error was requested (Java sets
//!   the thread's interrupt bit);
//! * the events the function stores are reported; events of the normal run that ended with a
//!   missing dependency were dropped.
//!
//! So a function on that path runs twice: once in normal evaluation (it must return `Ok(None)`
//! when values are missing, as in Java) and once in error bubbling. The errors built on the way
//! are returned for the top-level nodes on the path and never written to the graph. If the walk
//! comes back to a node it has passed (a cycle), it is abandoned and the cycle detector reports
//! the cycle instead.
//!
//! ## Cycles
//!
//! A cycle cannot be found by waiting for the evaluation to stall, because callers block. Each
//! thread records the stack of keys it computes inline and the keys it waits for. Before waiting,
//! a thread walks this wait-for graph under one lock (a few keys of it; a wait that lasts walks
//! all of it, `Run::wait_for`); if the walk reaches itself, the request
//! returns "not done" (`Ok(None)`, values missing) instead of deadlocking, and every node above
//! finishes "in cycle". After the evaluation, Java's `SimpleCycleDetector` runs over the
//! dependencies each node recorded in request order (Java's `GroupedDeps`), from each top-level
//! key, so the reported [`CycleInfo`]s do not depend on which thread closed the loop.
//!
//! ## Threads
//!
//! The evaluation runs on an executor, as Java's does: the context's
//! (`EvaluationContext::executor`), or a fork-join pool of `parallelism` threads made for the
//! evaluation. The roots and the keys of a batch go to the pool Java would choose for the key
//! (`NodeEntryVisitor`: CPU-heavy, execution phase, regular). A thread that blocks on another
//! thread's computation, on a batch it handed out, or at the stall gate gives its pool slot back
//! while it waits, and the pool may start a worker in its place: at most `parallelism` threads
//! of a pool compute at once. The workers of all pools count against a cap on live threads
//! (`EvaluationContext::max_threads`; each pool's first worker, and the workers started while a
//! stalled key claimed inline waits, go beyond it). `get_values_and_exceptions` with several unstarted keys
//! hands each but the first to the executor as a task; the requesting thread evaluates the keys
//! no task has started itself. A key whose inline computation would be deeper than
//! `EvaluationContext::max_inline_depth` frames on the current thread is computed on a fresh
//! thread with a large reserved stack (`thread_stack_size`), which takes over the pool slot of
//! the thread that waits for it. If the OS refuses a thread the engine cannot do without, the
//! evaluation crashes (Java: OutOfMemoryError), it does not hang.
//!
//! A panic in a function crashes the evaluation: `evaluate` panics with Java's "Unrecoverable
//! error while evaluating node '...' (requested by nodes ...)" followed by "Caused by: " and the
//! function's panic message.
//!
//! ## Not ported
//!
//! Engine API of `com.google.devtools.build.skyframe` that has no port here, and what stands in
//! for it until its stage.
//!
//! * `Environment.registerDependencies`: not in the API. Its one call is
//!   `BzlLoadFunction.java:307`, in bzl inlining, which is not ported and is reached at the pin
//!   only by tests (`BuildViewTestCase.java:388`); docs/not-ported.md, the two rows of
//!   2026-12-22.
//! * The restart form of `Environment.dependOnFuture` (stage 0b): in normal evaluation a
//!   function waits for its future ([`Environment::depend_on_future`]) instead of returning and
//!   running again; during error bubbling the call is Java's (no wait, values missing).
//! * `ConcurrentSkyFunctionEnvironment` (stage 2).
//! * Partial reevaluation in the evaluator (stage 0b; the node entry and
//!   [`PartialReevaluationMailbox`] have it).
//! * Max transitive source versions in the environment's API (no Bazel function reads them; the
//!   node entry and the differencer carry them, as Java's interfaces do), key interning.

//! ## Rules for ported SkyFunctions
//!
//! * Never hold a lock across `get_value` / `get_values_and_exceptions`: the call may compute
//!   arbitrary other nodes on this thread or block on other threads.
//! * Only immutable, `Send + Sync` values (frozen Starlark values) cross nodes.
//! * A function can run twice for one node (normal evaluation, then error bubbling). Request
//!   dependencies before doing work that must not be repeated, as the Java function does.

#![allow(clippy::too_many_arguments, clippy::new_without_default)]

/// Port of Guava `Preconditions.checkNotNull`: the value, or a panic with Java's
/// `NullPointerException` (and message, when Java gives one).
macro_rules! check_not_null {
    ($e:expr) => {
        match $e {
            Some(v) => v,
            None => panic!("NullPointerException"),
        }
    };
    ($e:expr, $($arg:tt)+) => {
        match $e {
            Some(v) => v,
            None => panic!("NullPointerException: {}", format_args!($($arg)+)),
        }
    };
}

/// Test hook: tells the graph's injected listeners (`graph_listener`, Java's `NotifyingHelper`)
/// about a call on a node entry. Without an injected listener it reads one flag and does not
/// evaluate `context`. Use it as a statement:
/// `notify_graph_listener!(graph, key, EventType, Order, context)`.
macro_rules! notify_graph_listener {
    ($graph:expr, $key:expr, $event_type:ident, $order:ident, $context:expr) => {
        if $graph.listeners_for_testing.is_installed() {
            $graph.listeners_for_testing.notify(
                $key,
                crate::graph_listener::EventType::$event_type,
                crate::graph_listener::Order::$order,
                $context,
            );
        }
    };
}

mod abstract_in_memory_node_entry;
mod cycle_info;
mod differencer;
mod dirty_building_state;
pub mod dump;
mod environment;
mod error_info;
mod evaluation_result;
pub mod evaluation_stats;
mod evaluator;
mod event_filter;
mod function_hermeticity;
pub mod graph_inconsistency_receiver;
pub mod graph_listener;
pub mod graph_traversing_helper;
mod grouped_deps;
mod in_memory_graph;
mod in_memory_node_entry;
mod incremental_in_memory_node_entry;
mod invalidation;
mod key_or_list;
mod node_entry;
mod node_entry_visitor;
mod non_incremental_in_memory_node_entry;
mod parallel_evaluator_error_classifier;
pub mod partial_reevaluation_mailbox;
pub mod precomputed;
mod progress;
mod reset;
mod reverse_deps_utility;
mod short_circuiting_cycle_detector;
mod simple_cycle_detector;
pub mod skyfocus_support;
pub mod stall_gate;
pub mod state;
pub mod testing;
mod value_with_metadata;
mod version;
mod walkable_graph;

pub use cycle_info::CycleInfo;
pub use environment::{
    ClassToInstanceMapSkyKeyComputeState, Environment, QueryDepCallback, SkyKeyComputeState,
    SkyframeLookupResult, ValueOrThrow,
};
pub use error_info::ErrorInfo;
pub use evaluation_result::EvaluationResult;
pub use evaluator::{
    ERROR_TRANSIENCE_KEY, EmittedEventState, ErrorTransienceKey, ErrorTransienceValue,
    EvaluationContext, Evaluator, EvaluatorBuilder, ExistingEntry, IN_FLIGHT_INTERRUPT_POLL,
    KeepGoingPredicate, NullUnnecessaryTemporaryStateDropperReceiver,
    UnnecessaryTemporaryStateDropper, UnnecessaryTemporaryStateDropperReceiver,
};
pub use event_filter::EventFilter;
pub use function_hermeticity::FunctionHermeticity;
pub use grouped_deps::GroupedDeps;
pub use in_memory_graph::InMemoryGraphHandle;
pub use node_entry::{DirtyType, LifecycleState};
pub use parallel_evaluator_error_classifier::ParallelEvaluatorErrorClassifier;
pub use partial_reevaluation_mailbox::PartialReevaluationMailbox;
pub use progress::{
    CompoundEvaluationProgressReceiver, CompoundEvaluationProgressReceiverBase,
    EvaluationProgressReceiver, EvaluationState, NodeState,
};
pub use reset::{Reset, RewindGraph};
pub use version::{IntVersion, NodeVersion, Version};
pub use walkable_graph::WalkableGraph;

use blaze_util::compact::Compact;
use std::any::Any;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

// Java: com/google/devtools/build/skyframe/SkyFunctionName.java:23 SkyFunctionName
// PORT: a function name is a `&'static str` constant whose hermeticity is the key type's
// `Key::HERMETICITY`; the create* factories are the constants and their Key impls.
// Java: com/google/devtools/build/skyframe/SkyFunctionName.java:40 SkyFunctionName.createNonHermetic
// Java: com/google/devtools/build/skyframe/SkyFunctionName.java:48 SkyFunctionName.createSemiHermetic
// Java: com/google/devtools/build/skyframe/SkyFunctionName.java:56 SkyFunctionName.createHermetic
// Java: com/google/devtools/build/skyframe/SkyFunctionName.java:60 SkyFunctionName.create
// Java: com/google/devtools/build/skyframe/SkyFunctionName.java:93 SkyFunctionName.equals
// Java: com/google/devtools/build/skyframe/SkyFunctionName.java:104 SkyFunctionName.hashCode
// PORT: skipped, predicates over keys; Rust callers compare `key.function_name()`: SkyFunctionName.functionIs, SkyFunctionName.functionIsIn
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SkyFunctionName(pub &'static str);

impl SkyFunctionName {
    // Java: com/google/devtools/build/skyframe/SkyFunctionName.java:80 SkyFunctionName.getName
    pub fn get_name(&self) -> &'static str {
        self.0
    }
}

impl fmt::Debug for SkyFunctionName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

// Java: com/google/devtools/build/skyframe/SkyFunctionName.java:88 SkyFunctionName.toString
impl fmt::Display for SkyFunctionName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// A typed Skyframe key. Implement this for each Java `SkyKey` class.
///
/// `Debug` output is used in cycle and error reports; make it match Java's `toString` where
/// Bazel prints keys.
pub trait Key: fmt::Debug + Eq + Hash + Send + Sync + 'static {
    /// The value type the key's function produces.
    type Value: Send + Sync + 'static;
    /// Java: SkyKey.functionName()
    const FUNCTION: SkyFunctionName;
    /// Java: `SkyFunctionName.getHermeticity()`, given where Java creates the function name
    /// (`SkyFunctionName.createHermetic`, `createSemiHermetic`, `createNonHermetic`). Keys that
    /// share a function name declare the same hermeticity (Java interns one name).
    // Java: com/google/devtools/build/skyframe/SkyFunctionName.java:84 SkyFunctionName.getHermeticity
    const HERMETICITY: FunctionHermeticity;

    /// Java: `SkyValue.equals` as used by `DirtyBuildingState.unchangedFromLastBuild` and
    /// `AbstractInMemoryMemoizingEvaluator.pruneInjectedValues`. The default is "not comparable"
    /// (Java identity equality or `NotComparableSkyValue`): never equal.
    ///
    /// Java's default `Object.equals` is identity, so in Java a function that returns the very
    /// same object as last build is change-pruned; a key opts into that here with
    /// `std::ptr::eq(old, new)`. There is no implicit identity shortcut: it would prune values
    /// that Java marks `NotComparableSkyValue`.
    // Java: com/google/devtools/build/skyframe/DirtyBuildingState.java:214 DirtyBuildingState.unchangedFromLastBuild
    fn values_equal(_old: &Self::Value, _new: &Self::Value) -> bool {
        false
    }

    /// The object that [`typed`] puts into the node for `value`: a key whose function gives a few
    /// different values to very many nodes returns a shared one here, as Java's factory methods
    /// of such values return constants.
    fn share(value: Self::Value) -> Arc<Self::Value> {
        Arc::new(value)
    }

    /// Java: the key implements `StallableSkykey`: in an evaluation with a [`StallGate`] its
    /// computation waits for the gate's go-ahead (`NodeEntryVisitor.innerEnqueueEvaluation`'s
    /// `shouldStallAwaitingSignal`).
    // Java: com/google/devtools/build/skyframe/StallableSkykey.java:17 StallableSkykey
    const STALLABLE: bool = false;

    /// Java: the key implements `CPUHeavySkyKey`: an evaluation whose executor has several pools
    /// runs it on the CPU-heavy pool (NodeEntryVisitor.java:247-248).
    // Java: com/google/devtools/build/skyframe/CPUHeavySkyKey.java:22 CPUHeavySkyKey
    const CPU_HEAVY: bool = false;

    /// Java: the key implements `ExecutionPhaseSkyKey`: an evaluation whose executor has a
    /// separate pool for execution tasks runs it there (NodeEntryVisitor.java:249-252).
    // Java: com/google/devtools/build/skyframe/ExecutionPhaseSkyKey.java:17 ExecutionPhaseSkyKey
    const EXECUTION_PHASE: bool = false;

    /// Java: `SkyKey.supportsPartialReevaluation`: the key's node is ready to be evaluated again
    /// as soon as any one of its unfinished deps is done, not only once all of them are.
    ///
    /// PORT: only the node entry reads it; the evaluator ignores it until restart plan stage 0b
    /// (partial reevaluation in the evaluator). Do not set it on a product key before then.
    // Java: com/google/devtools/build/skyframe/SkyKey.java:85 SkyKey.supportsPartialReevaluation
    const SUPPORTS_PARTIAL_REEVALUATION: bool = false;

    /// Java: `SkyKey.skipsBatchPrefetch`; by default [`Key::SUPPORTS_PARTIAL_REEVALUATION`]. A
    /// node whose key skips it keeps its deps in a `GroupedDeps` with a lookup set.
    ///
    /// PORT: only the node entry reads it; the evaluator's batch prefetch ignores it until restart
    /// plan stage 0b (stage 2 for a product key, `GlobsValue`). Do not set it on a product key
    /// before then.
    // Java: com/google/devtools/build/skyframe/SkyKey.java:75 SkyKey.skipsBatchPrefetch
    const SKIPS_BATCH_PREFETCH: bool = Self::SUPPORTS_PARTIAL_REEVALUATION;
}

/// Object-safe view of a [`Key`].
pub trait DynKey: fmt::Debug + Send + Sync + 'static {
    fn function_name(&self) -> SkyFunctionName;
    /// [`Key::HERMETICITY`] of the key's type.
    fn hermeticity(&self) -> FunctionHermeticity;
    fn as_any(&self) -> &dyn Any;
    fn dyn_eq(&self, other: &dyn DynKey) -> bool;
    fn dyn_hash(&self, state: &mut dyn Hasher);
    /// [`Key::values_equal`] on type-erased values: a value of another type than the key's
    /// `Value` is not equal.
    fn dyn_values_equal(&self, old: &SkyValue, new: &SkyValue) -> bool;
    /// [`Key::STALLABLE`] of the key's type.
    fn is_stallable(&self) -> bool;
    /// [`Key::CPU_HEAVY`] of the key's type.
    fn is_cpu_heavy(&self) -> bool;
    /// [`Key::EXECUTION_PHASE`] of the key's type.
    fn is_execution_phase(&self) -> bool;
    /// [`Key::SUPPORTS_PARTIAL_REEVALUATION`] of the key's type.
    fn supports_partial_reevaluation(&self) -> bool;
    /// [`Key::SKIPS_BATCH_PREFETCH`] of the key's type.
    fn skips_batch_prefetch(&self) -> bool;
}

impl<K: Key> DynKey for K {
    fn function_name(&self) -> SkyFunctionName {
        K::FUNCTION
    }
    fn hermeticity(&self) -> FunctionHermeticity {
        K::HERMETICITY
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn dyn_eq(&self, other: &dyn DynKey) -> bool {
        other.as_any().downcast_ref::<K>() == Some(self)
    }
    fn dyn_hash(&self, mut state: &mut dyn Hasher) {
        K::FUNCTION.hash(&mut state);
        self.hash(&mut state);
    }
    fn dyn_values_equal(&self, old: &SkyValue, new: &SkyValue) -> bool {
        match (
            old.downcast_ref::<K::Value>(),
            new.downcast_ref::<K::Value>(),
        ) {
            (Some(old), Some(new)) => K::values_equal(old, new),
            _ => false,
        }
    }
    fn is_stallable(&self) -> bool {
        K::STALLABLE
    }
    fn is_cpu_heavy(&self) -> bool {
        K::CPU_HEAVY
    }
    fn is_execution_phase(&self) -> bool {
        K::EXECUTION_PHASE
    }
    fn supports_partial_reevaluation(&self) -> bool {
        K::SUPPORTS_PARTIAL_REEVALUATION
    }
    fn skips_batch_prefetch(&self) -> bool {
        K::SKIPS_BATCH_PREFETCH
    }
}

#[repr(C)]
struct ThinKeyHeader {
    /// The first word: see `key_or_list`.
    refcount: std::sync::atomic::AtomicU32,
    /// The hash of the key ([`SkyKey`]'s `Hash`), computed once.
    ///
    /// PORT: performance; Java caches it per key class (`AbstractSkyKey.WithCachedHashCode`,
    /// `ActionLookupKey`'s key classes). With a 32-bit count it takes no space.
    hash: u32,
    /// Of four bytes, so that a key that is one word itself fits into 16 with the header.
    vtable: Compact<KeyVTable>,
}

impl ThinKeyHeader {
    #[inline]
    fn vtable(&self) -> &'static KeyVTable {
        // SAFETY: made from a `&'static KeyVTable` in `SkyKey::new`, and never released.
        unsafe { self.vtable.get().as_ref() }
    }
}

/// Aligned as [`Compact`] wants the addresses.
#[repr(align(16))]
struct KeyVTable {
    drop_fn: unsafe fn(std::ptr::NonNull<ThinKeyHeader>),
    as_dyn: unsafe fn(std::ptr::NonNull<ThinKeyHeader>) -> *const dyn DynKey,
}

const _: () = assert!(size_of::<ThinKeyHeader>() == 12);

#[repr(C)]
struct ThinKeyInner<K> {
    header: ThinKeyHeader,
    key: K,
}

unsafe fn thin_key_drop<K: Key>(ptr: std::ptr::NonNull<ThinKeyHeader>) {
    // SAFETY: `ptr` was allocated via `Box::into_raw(Box::new(ThinKeyInner::<K> { .. }))`.
    unsafe {
        drop(Box::from_raw(ptr.as_ptr() as *mut ThinKeyInner<K>));
    }
}

unsafe fn thin_key_as_dyn<K: Key>(ptr: std::ptr::NonNull<ThinKeyHeader>) -> *const dyn DynKey {
    // SAFETY: `ptr` points to a live `ThinKeyInner<K>`.
    let inner = unsafe { &*(ptr.as_ptr() as *const ThinKeyInner<K>) };
    &inner.key as &dyn DynKey as *const dyn DynKey
}

// PORT: skipped, only the parallel evaluator and its graph use them (canonical names for logging, shareability for remote caching): SkyKey.getCanonicalName, SkyKey.valueIsShareable
// PORT: skipped, keys are not interned (thin refcounted keys compared by value; the graph keeps one canonical copy per key): SkyKey.getSkyKeyInterner, SkyKey.newInterner, SkyKey.SkyKeyInterner.setGlobalPool, SkyKey.SkyKeyInterner.getPool, SkyKey.SkyKeyInterner.weakInternUnchecked
// PORT: skipped, each key type is a struct with derived equality and hashing (Key impls), not an argument wrapper: AbstractSkyKey.<init>, AbstractSkyKey.argument, AbstractSkyKey.hashCode, AbstractSkyKey.equals, AbstractSkyKey.WithCachedHashCode.<init>, AbstractSkyKey.WithCachedHashCode.hashCode
// PORT: skipped, not a method of every value here: the values that can be cleared port it on their own types (crates/blaze_analysis configured_target_value.rs:109, aspect_value.rs:139), where its readers call it (crates/blaze_runtime commands/dump.rs:548, crates/blaze_sky_top incremental.rs:2562); every other value keeps Java's default, false: SkyValue.isCleared
/// A type-erased, cheaply clonable key (a 4-byte pointer to a single refcounted allocation).
/// Java: `SkyKey`.
///
/// PORT: no Java counterpart for the representation (performance, d52c52e1, baab60e9): a Java
/// key is an object reference; here the refcount, a vtable of the key type's equality, hashing
/// and formatting, and the key share one allocation behind a thin pointer. Keys compare by value
/// (`Key` impls), as Java's `equals`.
#[repr(transparent)]
pub struct SkyKey(Compact<ThinKeyHeader>);

// SAFETY: Every stored `K: Key` is `Send + Sync + 'static`, and the allocation is immutable.
unsafe impl Send for SkyKey {}
unsafe impl Sync for SkyKey {}

impl Clone for SkyKey {
    fn clone(&self) -> Self {
        let prev = self
            .header()
            .refcount
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if prev > i32::MAX as u32 {
            std::process::abort();
        }
        SkyKey(self.0)
    }
}

impl Drop for SkyKey {
    fn drop(&mut self) {
        if self
            .header()
            .refcount
            .fetch_sub(1, std::sync::atomic::Ordering::Release)
            != 1
        {
            return;
        }
        std::sync::atomic::fence(std::sync::atomic::Ordering::Acquire);
        let drop_fn = self.header().vtable().drop_fn;
        // SAFETY: this was the last holder of the allocation.
        unsafe {
            let allocation = self.0.get();
            self.0.release();
            drop_fn(allocation);
        }
    }
}

impl SkyKey {
    /// The pointer to the key's allocation, whose first word is the count of holders; this
    /// holder is not given up.
    pub(crate) fn into_compact(self) -> Compact<std::sync::atomic::AtomicU32> {
        std::mem::ManuallyDrop::new(self).0.cast()
    }

    /// The inverse of [`Self::into_compact`].
    ///
    /// # Safety
    /// The pointer came from there, and its holder is taken back once.
    pub(crate) unsafe fn from_compact(ptr: Compact<std::sync::atomic::AtomicU32>) -> SkyKey {
        SkyKey(ptr.cast())
    }

    /// [`Self::from_compact`], with the holder left where it is.
    ///
    /// # Safety
    /// The pointer came from [`Self::into_compact`].
    pub(crate) unsafe fn from_compact_ref(ptr: &Compact<std::sync::atomic::AtomicU32>) -> &SkyKey {
        // SAFETY: a `Compact` is one word whatever it points to, and a `SkyKey` is a `Compact`.
        unsafe { &*std::ptr::from_ref(ptr).cast() }
    }

    #[inline]
    fn header(&self) -> &ThinKeyHeader {
        // SAFETY: the allocation lives while a holder does.
        unsafe { self.0.get().as_ref() }
    }

    #[cfg(test)]
    pub(crate) fn holders(&self) -> u32 {
        self.header()
            .refcount
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn new<K: Key>(key: K) -> Self {
        const {
            assert!(std::mem::offset_of!(ThinKeyInner<K>, header) == 0);
        }
        let vtable: &'static KeyVTable = &const {
            KeyVTable {
                drop_fn: thin_key_drop::<K>,
                as_dyn: thin_key_as_dyn::<K>,
            }
        };
        let mut hasher = <blaze_util::FastFixedState as std::hash::BuildHasher>::build_hasher(
            &blaze_util::FastFixedState::default(),
        );
        key.dyn_hash(&mut hasher);
        let hash = hasher.finish();
        let boxed = Box::new(ThinKeyInner {
            header: ThinKeyHeader {
                refcount: std::sync::atomic::AtomicU32::new(1),
                hash: (hash ^ (hash >> 32)) as u32,
                vtable: Compact::new(vtable.into()),
            },
            key,
        });
        let raw = Box::into_raw(boxed) as *mut ThinKeyHeader;
        // SAFETY: `Box::into_raw` is non-null.
        SkyKey(Compact::new(unsafe {
            std::ptr::NonNull::new_unchecked(raw)
        }))
    }

    #[inline]
    fn cached_hash(&self) -> u32 {
        self.header().hash
    }

    #[inline]
    fn as_dyn(&self) -> &dyn DynKey {
        // SAFETY: `self.0` points to a live `ThinKeyInner<K>` while `self` is borrowed.
        unsafe { &*(self.header().vtable().as_dyn)(self.0.get()) }
    }

    // Java: com/google/devtools/build/skyframe/SkyKey.java:42 SkyKey.functionName
    pub fn function_name(&self) -> SkyFunctionName {
        self.as_dyn().function_name()
    }
    /// Java: `skyKey.functionName().getHermeticity()` ([`Key::HERMETICITY`]).
    // Java: com/google/devtools/build/skyframe/SkyFunctionName.java:84 SkyFunctionName.getHermeticity
    pub fn hermeticity(&self) -> FunctionHermeticity {
        self.as_dyn().hermeticity()
    }
    pub fn downcast<K: Key>(&self) -> Option<&K> {
        self.as_dyn().as_any().downcast_ref::<K>()
    }
    /// `key instanceof StallableSkykey` ([`Key::STALLABLE`]).
    pub fn is_stallable(&self) -> bool {
        self.as_dyn().is_stallable()
    }
    /// `key instanceof CPUHeavySkyKey` ([`Key::CPU_HEAVY`]).
    pub fn is_cpu_heavy(&self) -> bool {
        self.as_dyn().is_cpu_heavy()
    }
    /// `key instanceof ExecutionPhaseSkyKey` ([`Key::EXECUTION_PHASE`]).
    pub fn is_execution_phase(&self) -> bool {
        self.as_dyn().is_execution_phase()
    }
    /// [`Key::SUPPORTS_PARTIAL_REEVALUATION`].
    // Java: com/google/devtools/build/skyframe/SkyKey.java:85 SkyKey.supportsPartialReevaluation
    pub fn supports_partial_reevaluation(&self) -> bool {
        self.as_dyn().supports_partial_reevaluation()
    }
    /// [`Key::SKIPS_BATCH_PREFETCH`].
    // Java: com/google/devtools/build/skyframe/SkyKey.java:75 SkyKey.skipsBatchPrefetch
    pub fn skips_batch_prefetch(&self) -> bool {
        self.as_dyn().skips_batch_prefetch()
    }
    // Java: com/google/devtools/build/skyframe/SkyKey.java:44 SkyKey.argument
    pub fn argument(&self) -> &dyn DynKey {
        self.as_dyn()
    }
}

impl PartialEq for SkyKey {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
            || self.cached_hash() == other.cached_hash() && self.as_dyn().dyn_eq(other.as_dyn())
    }
}
impl Eq for SkyKey {}
impl Hash for SkyKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u32(self.cached_hash())
    }
}
impl fmt::Debug for SkyKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_dyn(), f)
    }
}
impl<K: Key> From<K> for SkyKey {
    fn from(k: K) -> Self {
        SkyKey::new(k)
    }
}

/// A computed value. Java: `SkyValue`.
pub type SkyValue = Arc<dyn Any + Send + Sync>;

/// An error a function failed with. Java: the cause wrapped in a `SkyFunctionException`.
pub type SkyError = Arc<dyn std::error::Error + Send + Sync>;

// Java: com/google/devtools/build/skyframe/SkyFunctionException.java:47 SkyFunctionException.Transience
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transience {
    /// An error that may or may not occur again if the node were reevaluated, even when Skyframe
    /// dependencies have not changed. If a node results in a transient error and is needed on a
    /// subsequent MemoizingEvaluator#evaluate call, it will be reevaluated.
    Transient,
    /// An error that is completely deterministic in terms of the node's Skyframe dependencies.
    /// Persistent errors may be cached.
    Persistent,
}

/// Base of exceptions thrown by [`SkyFunction::compute`] on failure.
///
/// Java subclasses override `isCatastrophic()`; here it is the `catastrophic` field, set with
/// [`SkyFunctionException::catastrophic`].
// Java: com/google/devtools/build/skyframe/SkyFunctionException.java:44 SkyFunctionException
#[derive(Clone, Debug)]
pub struct SkyFunctionException {
    pub cause: SkyError,
    pub transience: Transience,
    pub catastrophic: bool,
}

impl SkyFunctionException {
    // PORT: skipped, Rust's types check the cause (any Error) at compile time: SkyFunctionException.validateExceptionType
    // PORT: the reified exception is this struct (the cause, transience and catastrophe).
    // Java: com/google/devtools/build/skyframe/SkyFunctionException.java:136 SkyFunctionException.ReifiedSkyFunctionException.<init>
    // Java: com/google/devtools/build/skyframe/SkyFunctionException.java:147 SkyFunctionException.ReifiedSkyFunctionException.isCatastrophic
    // Java: com/google/devtools/build/skyframe/SkyFunctionException.java:152 SkyFunctionException.ReifiedSkyFunctionException.getOriginalException
    // Java: com/google/devtools/build/skyframe/SkyFunctionException.java:64 SkyFunctionException.<init>
    pub fn new<E: std::error::Error + Send + Sync + 'static>(
        cause: E,
        transience: Transience,
    ) -> Self {
        Self::from_cause(Arc::new(cause), transience)
    }
    /// Wraps an already shared cause (for example a dependency's exception being rethrown).
    pub fn from_cause(cause: SkyError, transience: Transience) -> Self {
        SkyFunctionException {
            cause,
            transience,
            catastrophic: false,
        }
    }
    pub fn persistent<E: std::error::Error + Send + Sync + 'static>(cause: E) -> Self {
        Self::new(cause, Transience::Persistent)
    }
    pub fn transient<E: std::error::Error + Send + Sync + 'static>(cause: E) -> Self {
        Self::new(cause, Transience::Transient)
    }
    /// A subclass whose `isCatastrophic()` returns true: halts the build even with keep_going.
    pub fn catastrophic<E: std::error::Error + Send + Sync + 'static>(
        cause: E,
        transience: Transience,
    ) -> Self {
        SkyFunctionException {
            catastrophic: true,
            ..Self::new(cause, transience)
        }
    }
    // Java: com/google/devtools/build/skyframe/SkyFunctionException.java:70 SkyFunctionException.isTransient
    pub fn is_transient(&self) -> bool {
        self.transience == Transience::Transient
    }
    /// Catastrophic failures halt the build even when in keepGoing mode.
    // Java: com/google/devtools/build/skyframe/SkyFunctionException.java:75 SkyFunctionException.isCatastrophic
    pub fn is_catastrophic(&self) -> bool {
        self.catastrophic
    }
    // Java: com/google/devtools/build/skyframe/SkyFunctionException.java:80 SkyFunctionException.getCause
    pub fn get_cause(&self) -> &SkyError {
        &self.cause
    }
}

/// Java's `InterruptedException`: the evaluation was interrupted (Ctrl-C, or
/// [`Evaluator::interrupt`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Interrupted;

impl fmt::Display for Interrupted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Java: Throwable.toString of a message-less InterruptedException.
        f.write_str("java.lang.InterruptedException")
    }
}
impl std::error::Error for Interrupted {}

/// What `SkyFunction.compute` may throw: `throws SkyFunctionException, InterruptedException`.
///
/// PORT: Java declares two checked exceptions; Rust needs one error type. Both convert with `?`.
#[derive(Clone, Debug)]
pub enum ComputeError {
    Exception(SkyFunctionException),
    Interrupted(Interrupted),
}

impl From<SkyFunctionException> for ComputeError {
    fn from(e: SkyFunctionException) -> Self {
        ComputeError::Exception(e)
    }
}
impl From<Interrupted> for ComputeError {
    fn from(e: Interrupted) -> Self {
        ComputeError::Interrupted(e)
    }
}

/// The result type of a [`SkyFunction`]: `Ok(Some(v))` computed, `Ok(None)` a dependency was
/// unavailable (Java returns null), `Err(e)` the function threw.
pub type ComputeResult = Result<Option<SkyValue>, ComputeError>;

// Java: com/google/devtools/build/skyframe/SkyFunction.java:45 SkyFunction
pub trait SkyFunction: Send + Sync + 'static {
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:81 SkyFunction.compute
    fn compute(&self, key: &SkyKey, env: &mut Environment<'_>) -> ComputeResult;

    /// Extracts a tag (target label) from a SkyKey if it has one. Otherwise return `None`.
    ///
    /// The tag is used for filtering out non-error event messages that do not match
    /// `--output_filter` flag. If a SkyFunction returns `None`, its events are never filtered.
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:92 SkyFunction.extractTag
    fn extract_tag(&self, _key: &SkyKey) -> Option<String> {
        None
    }
}

impl<F> SkyFunction for F
where
    F: Fn(&SkyKey, &mut Environment<'_>) -> ComputeResult + Send + Sync + 'static,
{
    fn compute(&self, key: &SkyKey, env: &mut Environment<'_>) -> ComputeResult {
        self(key, env)
    }
}

/// Wraps a typed function `Fn(&K, &mut Environment) -> Result<Option<K::Value>, ComputeError>`.
pub fn typed<K, F>(f: F) -> impl SkyFunction
where
    K: Key,
    F: Fn(&K, &mut Environment<'_>) -> Result<Option<K::Value>, ComputeError>
        + Send
        + Sync
        + 'static,
{
    move |key: &SkyKey, env: &mut Environment<'_>| {
        let k = key.downcast::<K>().expect("key type matches function name");
        Ok(f(k, env)?.map(|v| K::share(v) as SkyValue))
    }
}

/// A [`SkyFunction`] (for example a closure or [`typed`]) with an `extractTag`: Java's
/// functions that override `SkyFunction.extractTag` but are registered here as closures.
pub struct Tagged<S, T> {
    pub function: S,
    pub tag: T,
}

impl<S, T> SkyFunction for Tagged<S, T>
where
    S: SkyFunction,
    T: Fn(&SkyKey) -> Option<String> + Send + Sync + 'static,
{
    fn compute(&self, key: &SkyKey, env: &mut Environment<'_>) -> ComputeResult {
        self.function.compute(key, env)
    }

    // Java: com/google/devtools/build/skyframe/SkyFunction.java:92 SkyFunction.extractTag
    fn extract_tag(&self, key: &SkyKey) -> Option<String> {
        (self.tag)(key)
    }
}

#[cfg(test)]
mod tests;
