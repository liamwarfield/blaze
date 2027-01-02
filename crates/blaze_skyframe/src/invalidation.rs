//! Ports of `InvalidatingNodeVisitor` (with `DirtyingNodeVisitor`, `DeletingNodeVisitor` and the
//! invalidation states) and `EagerInvalidator`.
//!
//! Each visitor runs on a `ForkJoinQuiescingExecutor` that owns a fork-join pool of its own
//! (`dirty node visitor`, `deleting node visitor`, one thread per processor) with the visitor's
//! error classifier (InvalidatingNodeVisitor.java:79-103, :243, :420). An interrupt of the calling
//! thread stops a visitation: the pending set (`InvalidationState.pendingValues`) keeps what was
//! not done, and the next run starts from it (InvalidatingNodeVisitor.java:170-226).

use crate::FunctionHermeticity;
use crate::SkyKey;
use crate::in_memory_graph::{InMemoryGraphImpl, NodeRef};
use crate::node_entry::{DirtyType, NodeEntry};
use crate::progress::{DirtyAndInflightTrackingProgressReceiver, EvaluationProgressReceiver};
use crate::reverse_deps_utility::java_list;
#[cfg(test)]
use blaze_util::concurrent::count_down_latch::CountDownLatch;
use blaze_util::concurrent::error_classifier::{ErrorClassification, ErrorClassifier};
use blaze_util::concurrent::executor::Executor;
use blaze_util::concurrent::fork_join_quiescing_executor::ForkJoinQuiescingExecutor;
use blaze_util::concurrent::named_fork_join_pool::new_named_pool_with_stack_size;
use blaze_util::concurrent::quiescing_executor::QuiescingExecutor;
use blaze_util::concurrent::throwable::Throwable;
use blaze_util::thread_interrupt::{self, InterruptedException};
use blaze_util::{FastBuildHasher, FastHashSet, check_state};
use parking_lot::{Condvar, Mutex};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hash};
use std::marker::PhantomData;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
// Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:155 InvalidatingNodeVisitor.InvalidationType
pub(crate) enum InvalidationType {
    /// The node is dirty and must be recomputed.
    Changed,
    /// The node is dirty, but may be marked clean later during change pruning.
    Dirtied,
    /// The node is deleted.
    Deleted,
}

/// The number of threads of a visitor's pool: one per processor, read once.
///
/// PORT: stands in for JDK `Runtime.availableProcessors` (java/lang/Runtime.java:609): Rust's
/// `std::thread::available_parallelism`, 1 when it cannot tell; not a port of its source.
// Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:74 InvalidatingNodeVisitor.DEFAULT_THREAD_COUNT
pub(crate) fn default_thread_count() -> usize {
    static COUNT: OnceLock<usize> = OnceLock::new();
    *COUNT.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
}

/// The stack of a visitor's workers.
///
/// PORT: no Java counterpart (Java's workers have the JVM's default stack). The dirtying visitor
/// recurses up to `SAFE_STACK_DEPTH` levels on one worker (InvalidatingNodeVisitor.java:403,
/// :507-517), a depth chosen for the JVM's frames; Rust's frames, unoptimised ones above all, are
/// larger, so the stack is sized for the depth.
const VISITOR_THREAD_STACK_SIZE: usize = 64 << 20;

/// The visitors' error classifier.
// Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:79 InvalidatingNodeVisitor.errorClassifier
struct InvalidationErrorClassifier;

impl ErrorClassifier for InvalidationErrorClassifier {
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:82 InvalidatingNodeVisitor.errorClassifier.classifyException
    fn classify_exception(&self, _e: &Throwable) -> ErrorClassification {
        // `e instanceof RuntimeException`: every throwable that is not an `Error` is a panic,
        // Java's unchecked exception (blaze_util throwable.rs). A checked exception cannot leave
        // a task's `Runnable.run`, so the `NOT_CRITICAL` branch has no counterpart.
        ErrorClassification::CriticalAndLog
    }
}

/// The executor of a visitor, owning a new pool named `pool_name`.
// Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:95 InvalidatingNodeVisitor.<init>
fn new_executor(pool_name: &str) -> ForkJoinQuiescingExecutor {
    ForkJoinQuiescingExecutor::new_builder()
        .with_ownership_of(new_named_pool_with_stack_size(
            pool_name,
            default_thread_count(),
            VISITOR_THREAD_STACK_SIZE,
        ))
        .set_error_classifier(Arc::new(InvalidationErrorClassifier))
        .build()
}

/// A shared reference whose lifetime is erased, so that a visitor's tasks, which its pool
/// requires to be `'static`, can hold it.
///
/// PORT: no Java counterpart (Java's tasks hold the visitor's fields). SAFETY: an `Erased` is made
/// from a reference that its visitor holds for the visitor's lifetime, and it is read only by the
/// visitor's `run` and by the tasks that `run` hands to the executor. `run` does not return or
/// unwind before every such task has ended or been dropped unrun ([`Drain`]), so no read outlives
/// the borrow.
struct Erased<T: Sync>(*const T);

// SAFETY: see the type; `T` is `Sync`, so a shared reference to it may cross threads.
unsafe impl<T: Sync> Send for Erased<T> {}
// SAFETY: as above.
unsafe impl<T: Sync> Sync for Erased<T> {}

impl<T: Sync> Erased<T> {
    fn new(r: &T) -> Erased<T> {
        Erased(r as *const T)
    }

    fn get(&self) -> &T {
        // SAFETY: see the type.
        unsafe { &*self.0 }
    }
}

/// The tasks a visitor has handed to its executor that have neither ended nor been dropped.
///
/// PORT: no Java counterpart; it bounds the lifetime of [`Erased`]. The executor's wait returns
/// once its task count is zero, except when it rethrows a catastrophe, which it does before that
/// wait (`AbstractQueueVisitor.reallyAwaitTermination`); `run` then waits here before it unwinds.
#[derive(Default)]
struct Drain {
    live: Mutex<usize>,
    zero: Condvar,
}

/// One task's share of a [`Drain`], held by the task's closure.
struct DrainToken(Arc<Drain>);

impl Drain {
    fn token(self: &Arc<Drain>) -> DrainToken {
        *self.live.lock() += 1;
        DrainToken(Arc::clone(self))
    }

    fn wait_until_drained(&self) {
        let mut live = self.live.lock();
        while *live > 0 {
            self.zero.wait(&mut live);
        }
    }
}

impl Drop for DrainToken {
    fn drop(&mut self) {
        let mut live = self.0.live.lock();
        *live -= 1;
        if *live == 0 {
            self.0.zero.notify_all();
        }
    }
}

/// What a visitor's task holds: the visitor's shared part and the task's share of its [`Drain`].
///
/// PORT: no Java counterpart. The fields drop in their order: the task lets go of `core` before
/// its token, so the last reference to `core`, which owns the executor and its pool, is dropped by
/// the visitor on the thread that ran `run`, never by a worker of that pool.
struct Held<C> {
    core: Arc<C>,
    _token: DrainToken,
}

/// Waits, when dropped (on return or while unwinding), until the visitor's tasks are drained.
struct WaitDrained<'a>(&'a Drain);

impl Drop for WaitDrained<'_> {
    fn drop(&mut self) {
        self.0.wait_until_drained();
    }
}

/// Invalidation state object that keeps track of which nodes need to be invalidated, but have not
/// been dirtied/deleted yet. This supports interrupts - by only deleting a node from this set
/// when all its parents have been invalidated, we ensure that no information is lost when an
/// interrupt comes in.
// Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:170 InvalidatingNodeVisitor.InvalidationState
/// Concurrent sharded hash set standing in for Java's `ConcurrentHashMap.newKeySet()` in the
/// invalidation visitors. Avoids both O(N^2) ordered-set removals (`IndexSet::shift_remove`)
/// and single-mutex contention across worker threads during large graph invalidations.
const SET_SHARDS: usize = 64;

struct ShardedSet<T> {
    shards: Box<[Mutex<FastHashSet<T>>]>,
    hasher: FastBuildHasher,
}

impl<T: Eq + Hash> ShardedSet<T> {
    fn new() -> Self {
        let shards = (0..SET_SHARDS)
            .map(|_| Mutex::new(FastHashSet::default()))
            .collect::<Vec<_>>()
            .into_boxed_slice();
        ShardedSet {
            shards,
            hasher: FastBuildHasher::default(),
        }
    }

    #[inline]
    fn shard(&self, item: &T) -> &Mutex<FastHashSet<T>> {
        let idx = (self.hasher.hash_one(item) as usize) & (SET_SHARDS - 1);
        &self.shards[idx]
    }

    #[inline]
    fn insert(&self, item: T) -> bool {
        self.shard(&item).lock().insert(item)
    }

    #[inline]
    fn remove(&self, item: &T) -> bool {
        self.shard(item).lock().remove(item)
    }

    #[inline]
    fn contains(&self, item: &T) -> bool {
        self.shard(item).lock().contains(item)
    }

    fn extend(&self, items: impl IntoIterator<Item = T>) {
        for item in items {
            self.insert(item);
        }
    }

    fn is_empty(&self) -> bool {
        self.shards.iter().all(|s| s.lock().is_empty())
    }

    fn len(&self) -> usize {
        self.shards.iter().map(|s| s.lock().len()).sum()
    }

    fn clear(&self) {
        for shard in &self.shards {
            *shard.lock() = FastHashSet::default();
        }
    }

    fn snapshot_vec(&self) -> Vec<T>
    where
        T: Clone,
    {
        let mut out = Vec::with_capacity(self.len());
        for shard in &self.shards {
            out.extend(shard.lock().iter().cloned());
        }
        out
    }

    fn snapshot_hash_set(&self) -> HashSet<T>
    where
        T: Clone,
    {
        let mut out = HashSet::with_capacity(self.len());
        for shard in &self.shards {
            out.extend(shard.lock().iter().cloned());
        }
        out
    }
}

pub(crate) struct InvalidationState {
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:171 InvalidationState.pendingValues
    pending_values: ShardedSet<(SkyKey, InvalidationType)>,
    default_update_type: InvalidationType,
}

impl InvalidationState {
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:176 InvalidationState.<init>
    fn new(default_update_type: InvalidationType) -> Self {
        InvalidationState {
            pending_values: ShardedSet::new(),
            default_update_type,
        }
    }

    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:180 InvalidationState.update
    pub(crate) fn update(&mut self, diff: impl IntoIterator<Item = SkyKey>) {
        let t = self.default_update_type;
        self.pending_values.extend(diff.into_iter().map(|k| (k, t)));
    }

    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:186 InvalidationState.isEmpty
    pub(crate) fn is_empty(&self) -> bool {
        self.pending_values.is_empty()
    }

    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:191 InvalidationState.getInvalidationsForTesting
    #[cfg(test)]
    pub(crate) fn get_invalidations_for_testing(&self) -> HashSet<(SkyKey, InvalidationType)> {
        self.pending_values.snapshot_hash_set()
    }

    /// Java: `new DirtyingInvalidationState()`.
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:197 DirtyingInvalidationState.<init>
    pub(crate) fn dirtying() -> Self {
        InvalidationState::new(InvalidationType::Changed)
    }
}

// Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:202 InvalidatingNodeVisitor.DeletingInvalidationState
pub(crate) struct DeletingInvalidationState {
    base: InvalidationState,
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:212 DeletingInvalidationState.doneKeysWithRdepsToRemove
    done_keys_with_rdeps_to_remove: ShardedSet<SkyKey>,
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:214 DeletingInvalidationState.visitedKeysAcrossInterruptions
    visited_keys_across_interruptions: ShardedSet<SkyKey>,
}

impl DeletingInvalidationState {
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:206 DeletingInvalidationState.<init>
    pub(crate) fn new() -> Self {
        DeletingInvalidationState {
            base: InvalidationState::new(InvalidationType::Deleted),
            done_keys_with_rdeps_to_remove: ShardedSet::new(),
            visited_keys_across_interruptions: ShardedSet::new(),
        }
    }

    pub(crate) fn update(&mut self, diff: impl IntoIterator<Item = SkyKey>) {
        self.base.update(diff);
    }

    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:219 DeletingInvalidationState.isEmpty
    pub(crate) fn is_empty(&self) -> bool {
        self.base.is_empty() && self.done_keys_with_rdeps_to_remove.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn get_invalidations_for_testing(&self) -> HashSet<(SkyKey, InvalidationType)> {
        self.base.get_invalidations_for_testing()
    }

    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:223 DeletingInvalidationState.clear
    fn clear(&self) {
        self.done_keys_with_rdeps_to_remove.clear();
        self.visited_keys_across_interruptions.clear();
    }
}

/// The class names the visitors' timing logs are filed under (Java logs under its caller's site,
/// `withInjectedLogSite(callerOf(AutoProfiler.class))`).
const VISITOR_CLASS: &str = "com.google.devtools.build.skyframe.InvalidatingNodeVisitor";
const DELETING_CLASS: &str =
    "com.google.devtools.build.skyframe.InvalidatingNodeVisitor$DeletingNodeVisitor";
const DIRTYING_CLASS: &str =
    "com.google.devtools.build.skyframe.InvalidatingNodeVisitor$DirtyingNodeVisitor";

/// A node-deleting implementation.
// Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:229 InvalidatingNodeVisitor.DeletingNodeVisitor
pub(crate) struct DeletingNodeVisitor<'a> {
    core: Arc<DeletingCore>,
    _borrow: PhantomData<&'a mut DeletingInvalidationState>,
}

/// What the deleting visitor's tasks share.
struct DeletingCore {
    graph: Erased<InMemoryGraphImpl>,
    progress_receiver: Erased<DirtyAndInflightTrackingProgressReceiver>,
    state: Erased<DeletingInvalidationState>,
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:230 DeletingNodeVisitor.visited
    visited: ShardedSet<SkyKey>,
    traverse_graph: bool,
    executor: ForkJoinQuiescingExecutor,
    drain: Arc<Drain>,
}

impl<'a> DeletingNodeVisitor<'a> {
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:234 DeletingNodeVisitor.<init>
    pub(crate) fn new(
        graph: &'a InMemoryGraphImpl,
        progress_receiver: &'a DirtyAndInflightTrackingProgressReceiver,
        state: &'a mut DeletingInvalidationState,
        traverse_graph: bool,
    ) -> Self {
        DeletingNodeVisitor {
            core: Arc::new(DeletingCore {
                graph: Erased::new(graph),
                progress_receiver: Erased::new(progress_receiver),
                state: Erased::new(&*state),
                visited: ShardedSet::new(),
                traverse_graph,
                executor: new_executor("deleting node visitor"),
                drain: Arc::new(Drain::default()),
            }),
            _borrow: PhantomData,
        }
    }

    /// Initiates visitation and waits for completion.
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:112 InvalidatingNodeVisitor.run
    pub(crate) fn run(&mut self) -> Result<(), InterruptedException> {
        let pending = &self.core.state.get().base.pending_values;
        {
            let _logged = LoggedInvalidation::start(
                VISITOR_CLASS,
                "run",
                format!("invalidation of {} nodes", pending.len()),
            );
            // Make a copy to avoid concurrent modification confusing us as to which nodes were
            // passed by the caller, and which are added by other threads during the run. Since no
            // tasks have been started yet, this is thread-safe.
            let pending_list = pending.snapshot_vec();
            DeletingCore::run_internal(&self.core, pending_list)?;
        }
        if !pending.is_empty() {
            let remaining = pending.snapshot_vec();
            check_state!(
                remaining.is_empty(),
                "All dirty nodes should have been processed: {}",
                java_list(remaining.iter().map(PairDebug))
            );
        }
        Ok(())
    }

    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:146 InvalidatingNodeVisitor.getInterruptionLatchForTestingOnly
    #[cfg(test)]
    pub(crate) fn get_interruption_latch_for_testing_only(&self) -> Arc<CountDownLatch> {
        self.core.executor.get_interruption_latch_for_testing_only()
    }
}

impl DeletingCore {
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:249 DeletingNodeVisitor.runInternal
    fn run_internal(
        core: &Arc<DeletingCore>,
        pending_list: Vec<(SkyKey, InvalidationType)>,
    ) -> Result<(), InterruptedException> {
        let _drained = WaitDrained(&core.drain);
        {
            let _logged = LoggedInvalidation::start(
                DELETING_CLASS,
                "runInternal",
                format!("invalidation enqueuing for {} nodes", pending_list.len()),
            );
            // To avoid contention and scheduling too many jobs for our #cpus, we start
            // DEFAULT_THREAD_COUNT jobs, each processing a chunk of the pending visitations.
            let list_size = pending_list.len();
            let num_threads = default_thread_count().min(list_size);
            let keys: Arc<Vec<SkyKey>> =
                Arc::new(pending_list.into_iter().map(|(k, _)| k).collect());
            for i in 0..num_threads {
                let start_index = i * list_size / num_threads;
                let end_index = (i + 1) * list_size / num_threads;
                let held = Held {
                    core: Arc::clone(core),
                    _token: core.drain.token(),
                };
                let keys = Arc::clone(&keys);
                core.executor.execute(Box::new(move || {
                    let held = held;
                    held.core.visit(keys[start_index..end_index].to_vec());
                }));
            }
        }
        {
            let _logged = LoggedInvalidation::start(
                DELETING_CLASS,
                "runInternal",
                "invalidation graph traversal".to_string(),
            );
            core.executor
                .await_quiescence(/* interrupt_workers= */ true)?;
        }
        core.drain.wait_until_drained();
        let state = core.state.get();
        let deleted_keys = state.visited_keys_across_interruptions.snapshot_hash_set();
        let done_keys = state.done_keys_with_rdeps_to_remove.snapshot_vec();
        // TODO(b/150299871) of the Java: this is uninterruptible.
        {
            let _logged = LoggedInvalidation::start(
                DELETING_CLASS,
                "runInternal",
                format!(
                    "reverse dep removal of {} deleted rdeps from {} deps",
                    deleted_keys.len(),
                    done_keys.len()
                ),
            );
            // Matches Java's `forEachEntry(1024, ...)`: each removal touches only its own entry.
            let graph = core.graph.get();
            if done_keys.len() >= 1024 {
                done_keys.par_iter().for_each(|key| {
                    if let Some(node) = graph.get_if_present(key) {
                        node.lock()
                            .entry
                            .remove_reverse_deps_from_done_entry_due_to_deletion(&deleted_keys);
                    }
                });
            } else {
                for key in &done_keys {
                    if let Some(node) = graph.get_if_present(key) {
                        node.lock()
                            .entry
                            .remove_reverse_deps_from_done_entry_due_to_deletion(&deleted_keys);
                    }
                }
            }
            state.clear();
        }
        Ok(())
    }

    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:300 DeletingNodeVisitor.visit
    fn visit(self: &Arc<DeletingCore>, keys: Vec<SkyKey>) {
        let graph = self.graph.get();
        let unvisited_keys: Vec<SkyKey> = keys
            .into_iter()
            .filter(|key| self.visited.insert(key.clone()))
            .collect();
        let pending = &self.state.get().base.pending_values;
        for key in &unvisited_keys {
            pending.insert((key.clone(), InvalidationType::Deleted));
        }
        // graph.getBatch(null, Reason.INVALIDATION, unvisitedKeys): Java's notifying graph of
        // tests tells its listener GET_BATCH for every key first.
        // PORT: the entries are read when each key's task runs (`get_if_present` in `delete`);
        // only that task removes its key (the `visited` set), so it reads the entry Java's batch
        // read.
        // Java: src/test/java/com/google/devtools/build/skyframe/NotifyingHelper.java:106 NotifyingHelper.NotifyingProcessableGraph.getBatch
        for key in &unvisited_keys {
            notify_graph_listener!(
                graph,
                key,
                GetBatch,
                Before,
                crate::graph_listener::Context::Reason(crate::graph_listener::Reason::Invalidation)
            );
        }
        for key in unvisited_keys {
            let held = Held {
                core: Arc::clone(self),
                _token: self.drain.token(),
            };
            self.executor.execute(Box::new(move || {
                let held = held;
                held.core.delete(key);
            }));
        }
    }

    /// The task Java's `visit` executes for one key.
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:315 DeletingNodeVisitor.visit
    fn delete(self: &Arc<DeletingCore>, key: SkyKey) {
        let graph = self.graph.get();
        let state = self.state.get();
        let invalidation_pair = (key.clone(), InvalidationType::Deleted);
        let Some(node) = graph.get_if_present(&key) else {
            state.base.pending_values.remove(&invalidation_pair);
            return;
        };

        if self.traverse_graph {
            // Propagate deletion upwards.
            let (rdeps, direct_deps) = {
                // Java's `NotifyingNodeEntry.getAllDirectDepsForIncompleteNode` tells the graph
                // listener first (outside the node's lock here, so that a listener may read the
                // graph).
                // Java: src/test/java/com/google/devtools/build/skyframe/NotifyingHelper.java:382 NotifyingHelper.NotifyingNodeEntry.getAllDirectDepsForIncompleteNode
                if graph.listeners_for_testing.is_installed() && !node.lock().entry.is_done() {
                    notify_graph_listener!(
                        graph,
                        &key,
                        GetAllDirectDepsForIncompleteNode,
                        Before,
                        crate::graph_listener::Context::Entry
                    );
                }
                let mut node_state = node.lock();
                let rdeps = node_state
                    .entry
                    .get_all_reverse_deps_for_node_being_deleted();
                // Unregister this node as an rdep from its direct deps, since reverse dep edges
                // cannot point to non-existent nodes. To know whether the child has this node as
                // an "in-progress" rdep to be signaled, or just as a known rdep, we look at the
                // deps that this node declared during its last (presumably interrupted)
                // evaluation. If a dep is in this set, then it was notified to signal this node,
                // and so the rdep will be an in-progress rdep, if the dep itself isn't done.
                // Otherwise it will be a normal rdep. That information is used to remove this
                // node as an rdep from the correct list of rdeps in the child -- because of our
                // compact storage of rdeps, checking which list contains this parent could be
                // expensive.
                let direct_deps: Vec<SkyKey> = if node_state.entry.is_done() {
                    node_state.entry.get_direct_deps()
                } else {
                    node_state
                        .entry
                        .get_all_direct_deps_for_incomplete_node()
                        .into_iter()
                        .collect()
                };
                (rdeps, direct_deps)
            };
            self.visit(rdeps);

            // No need to do reverse dep surgery on nodes that are deleted/about to be deleted
            // anyway.
            let filtered: Vec<SkyKey> = direct_deps
                .into_iter()
                .filter(|k| {
                    !state.visited_keys_across_interruptions.contains(k)
                        && !state
                            .base
                            .pending_values
                            .contains(&(k.clone(), InvalidationType::Deleted))
                })
                .collect();
            // graph.getBatchMap(key, Reason.INVALIDATION, ...), through the notifying graph of
            // tests.
            // Java: src/test/java/com/google/devtools/build/skyframe/NotifyingHelper.java:138 NotifyingHelper.NotifyingProcessableGraph.getBatchMap
            for dep_key in &filtered {
                notify_graph_listener!(
                    graph,
                    dep_key,
                    GetBatch,
                    Before,
                    crate::graph_listener::Context::Reason(
                        crate::graph_listener::Reason::Invalidation
                    )
                );
            }
            for (dep_key, dep) in graph.get_batch_map(&filtered) {
                if dep.lock().entry.is_done() {
                    state.done_keys_with_rdeps_to_remove.insert(dep_key);
                    continue;
                }
                // Java: src/test/java/com/google/devtools/build/skyframe/NotifyingHelper.java:269 NotifyingHelper.NotifyingNodeEntry.removeReverseDep
                notify_graph_listener!(
                    graph,
                    &dep_key,
                    RemoveReverseDep,
                    Before,
                    crate::graph_listener::Context::Key(key.clone())
                );
                dep.lock().entry.remove_reverse_dep(key.clone());
                notify_graph_listener!(
                    graph,
                    &dep_key,
                    RemoveReverseDep,
                    After,
                    crate::graph_listener::Context::Key(key.clone())
                );
            }
        }

        // Allow custom key-specific logic to update dirtiness status.
        self.progress_receiver.get().deleted(&key);
        // Actually remove the node.
        // Java: src/test/java/com/google/devtools/build/skyframe/NotifyingInMemoryGraph.java:81 NotifyingInMemoryGraph.remove
        notify_graph_listener!(
            graph,
            &key,
            Remove,
            Before,
            crate::graph_listener::Context::Null
        );
        graph.remove(&key);

        // Remove the node from the set and add it to global visited as the last operation.
        state.visited_keys_across_interruptions.insert(key);
        state.base.pending_values.remove(&invalidation_pair);
    }
}

/// A node-dirtying implementation.
// Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:402 InvalidatingNodeVisitor.DirtyingNodeVisitor
pub(crate) struct DirtyingNodeVisitor<'a> {
    core: Arc<DirtyingCore>,
    _borrow: PhantomData<&'a mut InvalidationState>,
}

/// What the dirtying visitor's tasks share.
struct DirtyingCore {
    graph: Erased<InMemoryGraphImpl>,
    progress_receiver: Erased<DirtyAndInflightTrackingProgressReceiver>,
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:92 InvalidatingNodeVisitor.pendingVisitations
    pending_visitations: Erased<InvalidationState>,
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:405 DirtyingNodeVisitor.changed
    changed: ShardedSet<SkyKey>,
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:408 DirtyingNodeVisitor.dirtied
    dirtied: ShardedSet<SkyKey>,
    executor: ForkJoinQuiescingExecutor,
    drain: Arc<Drain>,
}

/// The entries of one `getBatchMap` call, shared by the tasks of the keys it read.
type Entries = Arc<HashMap<SkyKey, NodeRef>>;

// Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:403 DirtyingNodeVisitor.SAFE_STACK_DEPTH
const SAFE_STACK_DEPTH: usize = 1 << 9;

impl<'a> DirtyingNodeVisitor<'a> {
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:412 DirtyingNodeVisitor.<init>
    pub(crate) fn new(
        graph: &'a InMemoryGraphImpl,
        progress_receiver: &'a DirtyAndInflightTrackingProgressReceiver,
        state: &'a mut InvalidationState,
    ) -> Self {
        DirtyingNodeVisitor {
            core: Arc::new(DirtyingCore {
                graph: Erased::new(graph),
                progress_receiver: Erased::new(progress_receiver),
                pending_visitations: Erased::new(&*state),
                changed: ShardedSet::new(),
                dirtied: ShardedSet::new(),
                executor: new_executor("dirty node visitor"),
                drain: Arc::new(Drain::default()),
            }),
            _borrow: PhantomData,
        }
    }

    /// Initiates visitation and waits for completion.
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:112 InvalidatingNodeVisitor.run
    pub(crate) fn run(&mut self) -> Result<(), InterruptedException> {
        let pending = &self.core.pending_visitations.get().pending_values;
        {
            let _logged = LoggedInvalidation::start(
                VISITOR_CLASS,
                "run",
                format!("invalidation of {} nodes", pending.len()),
            );
            // Make a copy to avoid concurrent modification confusing us as to which nodes were
            // passed by the caller, and which are added by other threads during the run. Since no
            // tasks have been started yet, this is thread-safe.
            let pending_list = pending.snapshot_vec();
            DirtyingCore::run_internal(&self.core, pending_list)?;
        }
        if !pending.is_empty() {
            let remaining = pending.snapshot_vec();
            check_state!(
                remaining.is_empty(),
                "All dirty nodes should have been processed: {}",
                java_list(remaining.iter().map(PairDebug))
            );
        }
        Ok(())
    }

    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:146 InvalidatingNodeVisitor.getInterruptionLatchForTestingOnly
    #[cfg(test)]
    pub(crate) fn get_interruption_latch_for_testing_only(&self) -> Arc<CountDownLatch> {
        self.core.executor.get_interruption_latch_for_testing_only()
    }
}

impl DirtyingCore {
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:128 InvalidatingNodeVisitor.runInternal
    fn run_internal(
        core: &Arc<DirtyingCore>,
        pending_list: Vec<(SkyKey, InvalidationType)>,
    ) -> Result<(), InterruptedException> {
        let _drained = WaitDrained(&core.drain);
        {
            let _logged = LoggedInvalidation::start(
                VISITOR_CLASS,
                "runInternal",
                "invalidation enqueuing".to_string(),
            );
            for (key, invalidation_type) in pending_list {
                let held = Held {
                    core: Arc::clone(core),
                    _token: core.drain.token(),
                };
                core.executor.execute(Box::new(move || {
                    let held = held;
                    held.core.visit_keys(vec![key], invalidation_type);
                }));
            }
        }
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            core.executor
                .await_quiescence(/* interrupt_workers= */ true)
        })) {
            Ok(result) => result,
            Err(payload) => {
                // TODO(mschaller) of the Java: Remove this wrapping after debugging the
                // invalidation-after-OOMing-eval problem. The wrapping provides a stack trace
                // showing what caused the invalidation.
                // `throw new IllegalStateException(e)`: the new exception's message is the cause's
                // `toString()`. PORT: an `IllegalStateException` is a panic whose message starts
                // with its class name (`check_state!`).
                let message = payload
                    .downcast_ref::<String>()
                    .map(String::as_str)
                    .or_else(|| payload.downcast_ref::<&'static str>().copied());
                match message {
                    Some(message) if message.starts_with("IllegalStateException") => {
                        panic!("IllegalStateException: java.lang.{message}")
                    }
                    _ => std::panic::resume_unwind(payload),
                }
            }
        }
    }

    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:424 DirtyingNodeVisitor.visit
    fn visit_keys(
        self: &Arc<DirtyingCore>,
        keys: Vec<SkyKey>,
        invalidation_type: InvalidationType,
    ) {
        check_state!(
            invalidation_type != InvalidationType::Deleted,
            "{}",
            java_list(keys.iter())
        );
        self.visit(
            keys,
            invalidation_type,
            /* depth_for_overflow_check= */ 0,
            None,
        );
    }

    /// Queues a task to dirty the nodes named by `keys`. It is possible that the same node is
    /// enqueued many times. However, we require that a node is only actually marked
    /// dirty/changed once, with two exceptions:
    ///
    /// (1) If a node is marked dirty, it can subsequently be marked changed. This can occur if,
    /// for instance, FileValue workspace/foo/foo.cc is marked dirty because FileValue
    /// workspace/foo is marked changed (and every FileValue depends on its parent). Then
    /// FileValue workspace/foo/foo.cc is itself changed (this can even happen on the same
    /// build).
    ///
    /// (2) If a node is going to be marked both dirty and changed, as, for example, in the
    /// previous case if both workspace/foo/foo.cc and workspace/foo have been changed in the
    /// same build, the thread marking workspace/foo/foo.cc dirty may race with the one marking
    /// it changed, and so try to mark it dirty after it has already been marked changed. In that
    /// case, the `NodeEntry` ignores the second marking.
    ///
    /// The invariant that we do not process a (SkyKey, InvalidationType) pair twice is enforced
    /// by the `changed` and `dirtied` sets.
    ///
    /// The "invariant" is also enforced across builds by checking to see if the entry is already
    /// marked changed, or if it is already marked dirty and we are just going to mark it dirty
    /// again.
    ///
    /// If either of the above tests shows that we have already started a task to mark this
    /// entry dirty/changed, or that it is already marked dirty/changed, we do not continue this
    /// task.
    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:456 DirtyingNodeVisitor.visit
    fn visit(
        self: &Arc<DirtyingCore>,
        keys: Vec<SkyKey>,
        invalidation_type: InvalidationType,
        depth_for_overflow_check: usize,
        enqueueing_key_for_existence_check: Option<SkyKey>,
    ) {
        let graph = self.graph.get();
        let is_changed = invalidation_type == InvalidationType::Changed;
        let mut keys_to_get: Vec<SkyKey> = Vec::with_capacity(keys.len());
        let set_to_check = if is_changed {
            &self.changed
        } else {
            &self.dirtied
        };
        for key in keys {
            if set_to_check.insert(key.clone()) {
                if is_changed && key.hermeticity() == FunctionHermeticity::Hermetic {
                    panic!(
                        "IllegalStateException: Nodes with hermetic functions cannot be \
                         marked 'changed': {:?} function:{} hermeticity:{}",
                        key,
                        key.function_name(),
                        hermeticity_name(key.hermeticity())
                    );
                }
                keys_to_get.push(key);
            }
        }
        let pending = &self.pending_visitations.get().pending_values;
        for key in &keys_to_get {
            pending.insert((key.clone(), invalidation_type));
        }
        // graph.getBatchMap(null, Reason.INVALIDATION, keysToGet), through the notifying graph of
        // tests.
        // Java: src/test/java/com/google/devtools/build/skyframe/NotifyingHelper.java:138 NotifyingHelper.NotifyingProcessableGraph.getBatchMap
        for key in &keys_to_get {
            notify_graph_listener!(
                graph,
                key,
                GetBatch,
                Before,
                crate::graph_listener::Context::Reason(crate::graph_listener::Reason::Invalidation)
            );
        }
        let entries: Entries = Arc::new(graph.get_batch_map(&keys_to_get).into_iter().collect());
        if let Some(enqueueing_key) = &enqueueing_key_for_existence_check
            && entries.len() != keys_to_get.len()
        {
            let missing_keys: Vec<&SkyKey> = keys_to_get
                .iter()
                .filter(|k| !entries.contains_key(*k))
                .take(10)
                .collect();
            panic!(
                "IllegalStateException: key(s) {} not in the graph, but enqueued for dirtying by \
                 {:?}",
                java_list(missing_keys),
                enqueueing_key
            );
        }
        let Some(last_parent) = keys_to_get.pop() else {
            return;
        };
        for key in keys_to_get {
            let held = Held {
                core: Arc::clone(self),
                _token: self.drain.token(),
            };
            let entries = Arc::clone(&entries);
            self.executor.execute(Box::new(move || {
                let held = held;
                held.core
                    .dirty_key_and_visit_parents(key, &entries, invalidation_type, 0);
            }));
        }
        if depth_for_overflow_check > SAFE_STACK_DEPTH {
            log_stack_too_deep(&last_parent, enqueueing_key_for_existence_check.as_ref());
            let held = Held {
                core: Arc::clone(self),
                _token: self.drain.token(),
            };
            self.executor.execute(Box::new(move || {
                let held = held;
                held.core
                    .dirty_key_and_visit_parents(last_parent, &entries, invalidation_type, 0);
            }));
            return;
        }
        if !thread_interrupt::interrupted() {
            self.dirty_key_and_visit_parents(
                last_parent,
                &entries,
                invalidation_type,
                depth_for_overflow_check + 1,
            );
        }
    }

    // Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:519 DirtyingNodeVisitor.dirtyKeyAndVisitParents
    fn dirty_key_and_visit_parents(
        self: &Arc<DirtyingCore>,
        key: SkyKey,
        entries: &Entries,
        invalidation_type: InvalidationType,
        depth_for_overflow_check: usize,
    ) {
        let graph = self.graph.get();
        let pending = &self.pending_visitations.get().pending_values;
        let pair = (key.clone(), invalidation_type);
        let Some(node) = entries.get(&key) else {
            pending.remove(&pair);
            return;
        };

        let is_changed = invalidation_type == InvalidationType::Changed;
        // The entry's calls are separate steps, as Java's `synchronized` methods are (a node
        // another visitor dirties in between makes `markDirty` return null, handled below).
        notify_graph_listener!(
            graph,
            &key,
            IsChanged,
            Before,
            crate::graph_listener::Context::Entry
        );
        let entry_is_changed = node.lock().entry.is_changed();
        let already_marked = entry_is_changed
            || (!is_changed && {
                notify_graph_listener!(
                    graph,
                    &key,
                    IsDirty,
                    Before,
                    crate::graph_listener::Context::Entry
                );
                node.lock().entry.is_dirty()
            });
        if already_marked {
            // If this node is already marked changed, or we are only marking this node dirty,
            // and it already is, move along.
            pending.remove(&pair);
            return;
        }

        let dirty_type = if is_changed {
            DirtyType::Change
        } else {
            DirtyType::Dirty
        };

        // This entry remains in the graph in this dirty state until it is re-evaluated.
        notify_graph_listener!(
            graph,
            &key,
            MarkDirty,
            Before,
            crate::graph_listener::Context::DirtyType(dirty_type)
        );
        let marked_dirty_result = {
            let mut state = node.lock();
            let r = state.entry.mark_dirty(dirty_type);
            state.refresh_snapshot();
            r
        };
        notify_graph_listener!(
            graph,
            &key,
            MarkDirty,
            After,
            crate::graph_listener::Context::MarkDirtyAfter(
                crate::graph_listener::MarkDirtyAfterContext {
                    dirty_type,
                    actually_dirtied: marked_dirty_result.is_some(),
                }
            )
        );
        let Some(marked_dirty_result) = marked_dirty_result else {
            // Another thread has already dirtied this node. Don't do anything in this thread.
            pending.remove(&pair);
            return;
        };

        self.progress_receiver.get().dirtied(&key, dirty_type);
        pending.remove(&pair);

        // Propagate dirtiness upwards and mark this node dirty/changed. Reverse deps should only
        // be marked dirty (because only a dependency of theirs has changed).
        self.visit(
            marked_dirty_result.get_reverse_deps_unsafe().to_vec(),
            InvalidationType::Dirtied,
            depth_for_overflow_check,
            Some(key),
        );
    }
}

/// `logger.atInfo().atMostEvery(1, MINUTES).log("Stack depth too deep to safely recurse for %s
/// (%s)", lastParent, enqueueingKeyForExistenceCheck)`.
///
/// PORT: Flogger's rate limit, behaviour from its documented contract (at most one record per
/// period for the log site); not a port of its source.
fn log_stack_too_deep(last_parent: &SkyKey, enqueueing_key: Option<&SkyKey>) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let now = Instant::now();
    {
        let mut last = LAST.lock();
        if last.is_some_and(|t| now.duration_since(t) < Duration::from_secs(60)) {
            return;
        }
        *last = Some(now);
    }
    let enqueueing = match enqueueing_key {
        Some(key) => format!("{key:?}"),
        None => "null".to_string(),
    };
    blaze_util::server_logger::info(
        DIRTYING_CLASS,
        "visit",
        &format!("Stack depth too deep to safely recurse for {last_parent:?} ({enqueueing})"),
    );
}

/// Java's `FunctionHermeticity.toString()` (the enum constant's name).
fn hermeticity_name(h: FunctionHermeticity) -> &'static str {
    match h {
        FunctionHermeticity::Hermetic => "HERMETIC",
        FunctionHermeticity::SemiHermetic => "SEMI_HERMETIC",
        FunctionHermeticity::Nonhermetic => "NONHERMETIC",
    }
}

/// Java's `Pair.toString()`: `(first, second)`.
struct PairDebug<'a>(&'a (SkyKey, InvalidationType));

impl std::fmt::Debug for PairDebug<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let t = match self.0.1 {
            InvalidationType::Changed => "CHANGED",
            InvalidationType::Dirtied => "DIRTIED",
            InvalidationType::Deleted => "DELETED",
        };
        write!(f, "({:?}, {t})", self.0.0)
    }
}

/// Utility class for performing eager invalidation on Skyframe graphs.
// Java: com/google/devtools/build/skyframe/EagerInvalidator.java:27 EagerInvalidator
pub(crate) struct EagerInvalidator;

impl EagerInvalidator {
    /// Deletes given values. The `traverse_graph` parameter controls whether this method deletes
    /// (transitive) dependents of these nodes and relevant graph edges, or just the nodes
    /// themselves. Deleting just the nodes is inconsistent unless the graph will not be used for
    /// incremental builds in the future, but unfortunately there is a case where we delete nodes
    /// intra-build. As long as the full upward transitive closure of the nodes is specified for
    /// deletion, the graph remains consistent.
    // Java: com/google/devtools/build/skyframe/EagerInvalidator.java:39 EagerInvalidator.delete
    pub(crate) fn delete(
        graph: &InMemoryGraphImpl,
        diff: impl IntoIterator<Item = SkyKey>,
        progress_receiver: &DirtyAndInflightTrackingProgressReceiver,
        state: &mut DeletingInvalidationState,
        traverse_graph: bool,
    ) -> Result<(), InterruptedException> {
        if let Some(mut visitor) = EagerInvalidator::create_deleting_visitor_if_needed(
            graph,
            diff,
            progress_receiver,
            state,
            traverse_graph,
        ) {
            visitor.run()?;
        }
        Ok(())
    }

    // Java: com/google/devtools/build/skyframe/EagerInvalidator.java:54 EagerInvalidator.createDeletingVisitorIfNeeded
    pub(crate) fn create_deleting_visitor_if_needed<'a>(
        graph: &'a InMemoryGraphImpl,
        diff: impl IntoIterator<Item = SkyKey>,
        progress_receiver: &'a DirtyAndInflightTrackingProgressReceiver,
        state: &'a mut DeletingInvalidationState,
        traverse_graph: bool,
    ) -> Option<DeletingNodeVisitor<'a>> {
        state.update(diff);
        if state.is_empty() {
            None
        } else {
            Some(DeletingNodeVisitor::new(
                graph,
                progress_receiver,
                state,
                traverse_graph,
            ))
        }
    }

    // Java: com/google/devtools/build/skyframe/EagerInvalidator.java:67 EagerInvalidator.createInvalidatingVisitorIfNeeded
    pub(crate) fn create_invalidating_visitor_if_needed<'a>(
        graph: &'a InMemoryGraphImpl,
        diff: impl IntoIterator<Item = SkyKey>,
        progress_receiver: &'a DirtyAndInflightTrackingProgressReceiver,
        state: &'a mut InvalidationState,
    ) -> Option<DirtyingNodeVisitor<'a>> {
        state.update(diff);
        if state.is_empty() {
            None
        } else {
            Some(DirtyingNodeVisitor::new(graph, progress_receiver, state))
        }
    }

    /// Invalidates given values and their upward transitive closure in the graph if necessary.
    // Java: com/google/devtools/build/skyframe/EagerInvalidator.java:78 EagerInvalidator.invalidate
    pub(crate) fn invalidate(
        graph: &InMemoryGraphImpl,
        diff: impl IntoIterator<Item = SkyKey>,
        progress_receiver: &DirtyAndInflightTrackingProgressReceiver,
        state: &mut InvalidationState,
    ) -> Result<(), InterruptedException> {
        if let Some(mut visitor) = EagerInvalidator::create_invalidating_visitor_if_needed(
            graph,
            diff,
            progress_receiver,
            state,
        ) {
            visitor.run()?;
        }
        Ok(())
    }
}

/// `GoogleAutoProfilerUtils.logged(description, MIN_TIME_FOR_LOGGING)` of the visitors: when
/// dropped (the end of the try block), logs the time spent if it reached 10 ms, under the
/// caller's log site (`withInjectedLogSite(callerOf(AutoProfiler))`).
struct LoggedInvalidation {
    class_name: &'static str,
    method_name: &'static str,
    description: String,
    start: Instant,
}

// Java: com/google/devtools/build/skyframe/InvalidatingNodeVisitor.java:109 InvalidatingNodeVisitor.MIN_TIME_FOR_LOGGING
const MIN_TIME_FOR_LOGGING: Duration = Duration::from_millis(10);

impl LoggedInvalidation {
    fn start(
        class_name: &'static str,
        method_name: &'static str,
        description: String,
    ) -> LoggedInvalidation {
        LoggedInvalidation {
            class_name,
            method_name,
            description,
            start: Instant::now(),
        }
    }
}

impl Drop for LoggedInvalidation {
    // Java: com/google/devtools/build/lib/profiler/GoogleAutoProfilerUtils.java:125 GoogleAutoProfilerUtils.log
    fn drop(&mut self) {
        let elapsed = self.start.elapsed();
        if elapsed < MIN_TIME_FOR_LOGGING {
            return;
        }
        blaze_util::server_logger::info(
            self.class_name,
            self.method_name,
            &format!(
                "Spent {} milliseconds doing {}",
                elapsed.as_millis(),
                self.description
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::ShardedSet;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn sharded_set_basic_operations() {
        let set = ShardedSet::new();
        assert!(set.is_empty());
        assert_eq!(set.len(), 0);

        assert!(set.insert(1));
        assert!(!set.insert(1));
        assert!(set.contains(&1));
        assert!(!set.contains(&2));
        assert!(!set.is_empty());
        assert_eq!(set.len(), 1);

        set.extend([2, 3, 4, 2]);
        assert_eq!(set.len(), 4);
        assert_eq!(set.snapshot_vec().len(), 4);
        assert_eq!(set.snapshot_hash_set(), [1, 2, 3, 4].into_iter().collect());

        assert!(set.remove(&2));
        assert!(!set.remove(&2));
        assert!(!set.contains(&2));
        assert_eq!(set.len(), 3);

        set.clear();
        assert!(set.is_empty());
        assert_eq!(set.len(), 0);
    }

    #[test]
    fn sharded_set_concurrent_insert_and_remove() {
        let set = Arc::new(ShardedSet::new());
        let threads = 8usize;
        let per_thread = 1000usize;

        let handles: Vec<_> = (0..threads)
            .map(|t| {
                let set = Arc::clone(&set);
                thread::spawn(move || {
                    let base = t * per_thread;
                    for i in base..base + per_thread {
                        assert!(set.insert(i));
                    }
                    for i in base..base + per_thread {
                        assert!(set.contains(&i));
                        assert!(set.remove(&i));
                    }
                })
            })
            .collect();

        for h in handles {
            h.join().expect("worker panicked");
        }
        assert!(set.is_empty());
        assert_eq!(set.len(), 0);
    }
}
