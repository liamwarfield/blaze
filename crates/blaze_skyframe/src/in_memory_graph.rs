//! Port of `InMemoryGraphImpl` (and `EdgelessInMemoryGraphImpl`): the evaluator's graph of
//! [`InMemoryNodeEntry`]s, each under a lock, plus what the blocking engine needs to let other
//! threads wait for a node that one thread evaluates.

use crate::error_info::ErrorInfo;
use crate::in_memory_node_entry::InMemoryNodeEntry;
use crate::node_entry::NodeEntry;
use crate::value_with_metadata::{StoredReportable, ValueWithMetadata};
use crate::version::Version;
use crate::{SkyKey, SkyValue};
use blaze_collect::NestedSet;
use parking_lot::{Condvar, Mutex, MutexGuard};
use std::collections::HashMap;
use std::fmt;
use std::hash::BuildHasher;
use std::sync::Arc;
use std::thread::ThreadId;

/// How a node finished in one evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DoneKind {
    /// Java: the node is done in the graph (value and/or error).
    Committed,
    /// Java: an entry of `bubbleErrorInfo`, the error `ParallelEvaluator.bubbleErrorUp` built for
    /// a node on the bubbling path. It is never written to the graph: such entries live only in
    /// the map that `bubble_error_up` returns.
    Bubbled,
    /// Java: the node is still in flight because the evaluation aborted (no keep_going error,
    /// catastrophe, crash), or it found a dep in error without keep_going and so cannot finish.
    /// Parents see it as not done.
    Aborted,
    /// Java: the node is still in flight because the evaluation was interrupted.
    Interrupted,
    /// Java: the node is in or above a cycle and never finished. The cycle detector commits it
    /// (keep_going) or it stays in flight.
    InCycle,
    /// Java: the dep was not done when the function requested it (`NULL_MARKER`), and the
    /// function's run ends there: the dep is registered and enqueued, and its value is the
    /// restarted function's. Only in the `requested` map of an environment, for a dep requested
    /// with `Environment::lookup_deferring` until `Environment::complete_deferred` (the
    /// restart) replaces it; never a node's outcome.
    Pending,
}

/// What a requester sees of a node: Java's `NodeEntry.getValueMaybeWithMetadata` of a done node
/// (a "snapshot" taken when the node became done), or, for a node that did not finish in this
/// evaluation, how it ended (the blocking engine's stand-in for "still in flight").
///
/// PORT: Java has only the entry; a waiting thread here needs the outcome of the evaluation of
/// the node it waited for, and a done node is read thousands of times per evaluation, so the
/// done state is kept as an immutable snapshot that a reader clones with one `Arc` increment.
pub(crate) struct DoneEntry {
    pub(crate) kind: DoneKind,
    pub(crate) value: Option<SkyValue>,
    pub(crate) error: Option<Arc<ErrorInfo>>,
    /// Java: `ValueWithMetadata.getEvents`. `None` stands for `NO_EVENTS` (a bare value, or an
    /// entry that is not done).
    pub(crate) events: Option<NestedSet<StoredReportable>>,
    /// Java: `NodeEntry.getVersion()` of the done node (`Version::minimal()` if not done).
    pub(crate) version: Version,
    /// For a node that is not done: its function returned null because of a dep that was not
    /// available (or it waits in a dirty check). Java then registers the node as a reverse dep of
    /// the deps it declared (`enqueueChild`, or the edge to the child in error) and the node
    /// waits. False when the function threw an exception that was ignored (not the first error),
    /// was interrupted, or never ran: Java registers nothing for those.
    pub(crate) awaits_deps: bool,
}

impl DoneEntry {
    pub(crate) fn undone(kind: DoneKind) -> DoneEntry {
        DoneEntry {
            kind,
            value: None,
            error: None,
            events: None,
            version: Version::minimal(),
            awaits_deps: false,
        }
    }

    /// An undone node whose function returned null (see `awaits_deps`).
    pub(crate) fn awaiting_deps(kind: DoneKind) -> DoneEntry {
        DoneEntry {
            awaits_deps: true,
            ..DoneEntry::undone(kind)
        }
    }

    /// The snapshot of a done node's value.
    pub(crate) fn from_value(value: &ValueWithMetadata, version: Version) -> DoneEntry {
        let (error, events) = match value {
            ValueWithMetadata::Bare(_) => (None, None),
            ValueWithMetadata::ValueWithEvents {
                transitive_events, ..
            } => (None, Some(transitive_events.clone())),
            ValueWithMetadata::ErrorInfoValue {
                error_info,
                transitive_events,
                ..
            } => (Some(error_info.clone()), Some(transitive_events.clone())),
        };
        DoneEntry {
            kind: DoneKind::Committed,
            value: value.get_value().cloned(),
            error,
            events,
            version,
            awaits_deps: false,
        }
    }

    /// Java: `NodeEntry.isDone()` (committed to the graph).
    pub(crate) fn is_done(&self) -> bool {
        self.kind == DoneKind::Committed
    }

    /// Java: the dependency was not done when requested (`NULL_MARKER`).
    pub(crate) fn is_undone_view(&self) -> bool {
        matches!(
            self.kind,
            DoneKind::Aborted | DoneKind::Interrupted | DoneKind::InCycle | DoneKind::Pending
        )
    }

    /// Java: `ValueWithMetadata.getEvents(valueMaybeWithMetadata)`.
    pub(crate) fn get_events(&self) -> NestedSet<StoredReportable> {
        match &self.events {
            Some(events) => events.clone(),
            None => crate::value_with_metadata::no_events(),
        }
    }
}

impl fmt::Debug for DoneEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeEntry")
            .field("state", &self.kind)
            .field("hasValue", &self.value.is_some())
            .field("error", &self.error)
            .field("version", &self.version)
            .finish()
    }
}

/// The node of the graph: Java's `InMemoryNodeEntry` (whose `synchronized` is this lock) plus the
/// blocking engine's per-evaluation state.
pub(crate) struct Node {
    state: Mutex<NodeState>,
    /// Notified when [`NodeState::outcome`] is set.
    done: Condvar,
}

/// How the evaluation of a node ended in the current evaluation, stored compactly on [`NodeState`].
/// For committed nodes, the snapshot is reconstructed on demand from `entry` so done nodes do not
/// retain a separate heap-allocated `Arc<DoneEntry>`.
pub(crate) enum NodeOutcome {
    Committed,
    Other(Arc<DoneEntry>),
}

/// Everything under a node's lock.
pub(crate) struct NodeState {
    pub(crate) entry: InMemoryNodeEntry,
    /// PORT: blocking engine. The thread that evaluates the node in the current evaluation (Java:
    /// the node is enqueued or running). Used by the wait-for graph that detects cycles.
    pub(crate) owner: Option<ThreadId>,
    /// PORT: blocking engine. How the evaluation of this node ended in the current evaluation:
    /// committed (reconstructed from `entry`), or an undone outcome. Cleared when a thread claims
    /// the node (`NEEDS_SCHEDULING`); set by that thread when it is finished with the node, after
    /// the parents the node signals have been signalled. Threads that wait for the node wait for it.
    pub(crate) outcome: Option<NodeOutcome>,
    /// PORT: blocking engine. Requesters whose request closed a dependency cycle through this
    /// node (they are below it and got "not done" back at once). Boxed so normal nodes pay 8 bytes.
    pub(crate) cycle_rdeps: Option<Box<Vec<SkyKey>>>,
    /// PORT: blocking engine. A dep this node registered was found undone when it registered it
    /// (it had been done when the node's function read it, and was rewound since): Java's
    /// `maybeHandleUndoneDepForDoneEntry` (`DEP_NOT_DONE`), after which the node is not
    /// committed and its function runs again when the dep signals it. The thread that
    /// registered the dep evaluated it; the node's own thread runs its function again
    /// ([`crate::evaluator`]'s `evaluate_node`).
    pub(crate) restart_requested: bool,
    /// PORT: blocking engine. The node needs scheduling and is claimed (`owner`) by a thread
    /// that registered it as an undone dep of a done-checked node (`register_done_deps`) and has
    /// not started evaluating it yet: Java has enqueued it (`enqueueEvaluation`) and waits for
    /// nothing. Whoever needs it first evaluates it, the claiming thread or another
    /// ([`crate::evaluator`]'s `take_unstarted_claim`); nobody waits on such a claim.
    pub(crate) claimed_not_started: bool,
    /// PORT: blocking engine. How an undone dep found at the registration of this node's deps
    /// (`register_done_deps`) ended when it did not end done (in a cycle, aborted, interrupted):
    /// such a dep never signals the node, so the node does not run again
    /// (`restart_requested`) but ends the same way, as a node whose requested dep ended undone
    /// (`DoneEntry::awaiting_deps`).
    pub(crate) undone_dep: Option<DoneKind>,
}

impl NodeState {
    /// Makes the calling thread the node's owner for an evaluation that starts now: the state of
    /// an earlier evaluation of the node (its outcome, the requesters that closed a cycle through
    /// it, an undone dep found at its registration, a requested restart) is dropped.
    ///
    /// PORT: blocking engine. Like `outcome`, the requesters that closed a cycle through the node
    /// belong to one evaluation: a node committed by the cycle detector stays in the graph, and
    /// when it is evaluated again (dirty or changed) its old cycle requesters must not be dropped
    /// from the reverse deps its error bubbles up to (`rdeps_to_bubble_up_to`).
    pub(crate) fn claim(&mut self) {
        self.owner = Some(std::thread::current().id());
        self.outcome = None;
        self.cycle_rdeps = None;
        self.undone_dep = None;
        self.restart_requested = false;
    }

    pub(crate) fn push_cycle_rdep(&mut self, key: SkyKey) {
        self.cycle_rdeps
            .get_or_insert_with(|| Box::new(Vec::new()))
            .push(key);
    }

    pub(crate) fn cycle_rdeps_vec(&self) -> Vec<SkyKey> {
        self.cycle_rdeps.as_deref().cloned().unwrap_or_default()
    }

    /// Re-reads the done snapshot after an operation that may have changed the entry's
    /// doneness (`setValue`, `markClean`, `markDirty`).
    pub(crate) fn refresh_snapshot(&mut self) {
        if !self.entry.is_done() {
            // A dirtied node's outcome from an earlier evaluation is gone.
            self.outcome = None;
        }
    }

    /// Constructs a done snapshot on demand when the entry is done.
    pub(crate) fn snapshot(&self) -> Option<Arc<DoneEntry>> {
        if !self.entry.is_done() {
            return None;
        }
        let value = self
            .entry
            .get_value_maybe_with_metadata()
            .expect("done entry has a value");
        Some(Arc::new(DoneEntry::from_value(
            value,
            self.entry.get_version(),
        )))
    }

    /// Reconstructs this evaluation's outcome, if any.
    pub(crate) fn outcome_entry(&self) -> Option<Arc<DoneEntry>> {
        match &self.outcome {
            None => None,
            Some(NodeOutcome::Committed) => self.snapshot(),
            Some(NodeOutcome::Other(e)) => Some(e.clone()),
        }
    }

    /// Records the node's committed done state as this evaluation's outcome (used by value
    /// injection).
    pub(crate) fn set_outcome_from_snapshot(&mut self) {
        self.outcome = self.entry.is_done().then_some(NodeOutcome::Committed);
    }
}

impl Node {
    fn new(entry: InMemoryNodeEntry) -> Arc<Node> {
        Arc::new(Node {
            state: Mutex::new(NodeState {
                entry,
                owner: None,
                outcome: None,
                cycle_rdeps: None,
                restart_requested: false,
                claimed_not_started: false,
                undone_dep: None,
            }),
            done: Condvar::new(),
        })
    }

    /// Java: entering a `synchronized` method of the entry.
    pub(crate) fn lock(&self) -> MutexGuard<'_, NodeState> {
        self.state.lock()
    }

    /// Whether the node is done without allocating a snapshot.
    pub(crate) fn is_done(&self) -> bool {
        self.state.lock().entry.is_done()
    }

    /// The snapshot of the node if it is done.
    pub(crate) fn snapshot(&self) -> Option<Arc<DoneEntry>> {
        self.state.lock().snapshot()
    }

    /// The snapshot if the node is done, else this evaluation's outcome for it, if any.
    pub(crate) fn done_entry(&self) -> Option<Arc<DoneEntry>> {
        let state = self.state.lock();
        state.snapshot().or_else(|| state.outcome_entry())
    }

    /// Publishes how the node ended in this evaluation and wakes the threads waiting for it.
    pub(crate) fn publish_outcome(&self, outcome: Arc<DoneEntry>) {
        let mut state = self.state.lock();
        state.outcome = Some(if outcome.is_done() && state.entry.is_done() {
            NodeOutcome::Committed
        } else {
            NodeOutcome::Other(outcome)
        });
        state.owner = None;
        drop(state);
        self.done.notify_all();
    }

    /// Blocks until the node has an outcome in this evaluation, and sets `seen` under the node's
    /// lock when it has the outcome: a later reset of the outcome (a new claim, a dirtying) cannot hide from a reader
    /// of `seen` that this waiter was let through (the stall gate's accounting, which reads it
    /// under the same lock).
    pub(crate) fn wait_for_outcome_noting(
        &self,
        seen: &std::sync::atomic::AtomicBool,
    ) -> Arc<DoneEntry> {
        let mut state = self.state.lock();
        loop {
            if let Some(outcome) = state.outcome_entry() {
                seen.store(true, std::sync::atomic::Ordering::SeqCst);
                return outcome;
            }
            self.done.wait(&mut state);
        }
    }
}

// PORT: skipped, the graph interfaces: the engine has one graph type, InMemoryGraphImpl, whose methods are the in-memory implementations (get_if_present, create_if_absent, get_batch_map, remove); the reasons and size limits of the interfaces only matter for graphs that are not in memory (`Reason` survives as graph_listener::Reason, the context of GET_BATCH events): QueryableGraph.get, QueryableGraph.getBatch, QueryableGraph.getLookupHint, QueryableGraph.getBatchAsync, QueryableGraph.getBatchMap, QueryableGraph.getBatchMapWithSizeLimit, QueryableGraph.getBatchMapAsync, QueryableGraph.prefetchDeps, QueryableGraph.getAllKeysForTesting, QueryableGraph.Reason.isWalkable
// PORT: skipped, (as above; nothing throws it in memory): QueryableGraph.NodeEntryTooBigException.<init>, QueryableGraph.NodeEntryTooBigException.getSkyKey, ProcessableGraph.remove, ProcessableGraph.createIfAbsentBatch, ProcessableGraph.createIfAbsentBatchAsync, ProcessableGraph.cancelLookups, ProcessableGraph.analyzeDepsDoneness

const SHARDS: usize = 64;

/// An in-memory graph implementation. All operations are thread-safe with ConcurrentMap
/// semantics.
///
/// PORT: Java's `ConcurrentHashMap` is a fixed set of locked shards; `EdgelessInMemoryGraphImpl`
/// is the same type with `keep_edges == false` (it differs only in `newNodeEntry`). Key interning
/// (`SkyKeyInterner`, `usePooledInterning`) is a memory optimization and is not ported.
/// A weak reference to an evaluator's graph, for readers that sample it while other code
/// evaluates (Java code that holds the `InMemoryGraph` itself, as the profiler's
/// `SkyframeCountsCollector` does).
///
/// PORT: Java's graph object lives as long as the server's evaluator; Blaze's graph moves from
/// one evaluator to the next, so the handle refers to the node map, and a graph that was dropped
/// reads as empty.
#[derive(Clone)]
pub struct InMemoryGraphHandle {
    shards: std::sync::Weak<Vec<Mutex<HashMap<SkyKey, Arc<Node>>>>>,
}

impl InMemoryGraphHandle {
    /// `getAllNodeEntries()`, each node as its key and `isDone()`.
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:261 InMemoryGraphImpl.getAllNodeEntries
    pub fn for_each_node_entry(&self, mut consumer: impl FnMut(&SkyKey, bool)) {
        let Some(shards) = self.shards.upgrade() else {
            return;
        };
        for shard in shards.iter() {
            let nodes: Vec<(SkyKey, Arc<Node>)> = shard
                .lock()
                .iter()
                .map(|(k, n)| (k.clone(), n.clone()))
                .collect();
            for (key, node) in nodes {
                let done = node.lock().entry.is_done();
                consumer(&key, done);
            }
        }
    }
}

// Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:55 InMemoryGraphImpl
pub(crate) struct InMemoryGraphImpl {
    /// Shared with the [`InMemoryGraphHandle`]s of this graph (weakly).
    shards: Arc<Vec<Mutex<HashMap<SkyKey, Arc<Node>>>>>,
    hasher: std::collections::hash_map::RandomState,
    keep_edges: bool,
    /// Test hook: Java's `NotifyingHelper` graph transformers (`graph_listener`); a new graph
    /// starts with the listeners pending for new graphs.
    pub(crate) listeners_for_testing: crate::graph_listener::GraphListeners,
}

impl InMemoryGraphImpl {
    // Java: com/google/devtools/build/skyframe/InMemoryGraph.java:27 InMemoryGraph.create
    // Java: com/google/devtools/build/skyframe/InMemoryGraph.java:39 InMemoryGraph.createEdgeless
    pub(crate) fn new(keep_edges: bool) -> Self {
        InMemoryGraphImpl {
            shards: Arc::new((0..SHARDS).map(|_| Mutex::new(HashMap::new())).collect()),
            hasher: Default::default(),
            keep_edges,
            listeners_for_testing: Default::default(),
        }
    }

    /// A handle on this graph that stays valid while the graph is handed from one evaluator to
    /// the next ([`crate::EvaluatorBuilder::build_reusing`]) and does not keep it alive.
    pub(crate) fn handle(&self) -> InMemoryGraphHandle {
        InMemoryGraphHandle {
            shards: Arc::downgrade(&self.shards),
        }
    }

    fn shard(&self, key: &SkyKey) -> &Mutex<HashMap<SkyKey, Arc<Node>>> {
        &self.shards[(self.hasher.hash_one(key) as usize) % SHARDS]
    }

    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:103 InMemoryGraphImpl.remove
    pub(crate) fn remove(&self, sky_key: &SkyKey) {
        self.shard(sky_key).lock().remove(sky_key);
    }

    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:150 InMemoryGraphImpl.get
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:299 InMemoryGraphImpl.getIfPresent
    pub(crate) fn get_if_present(&self, key: &SkyKey) -> Option<Arc<Node>> {
        self.shard(key).lock().get(key).cloned()
    }

    /// Returns the graph's canonical `SkyKey` along with the node, so direct/reverse dep edges
    /// share a single `Arc` per unique key (mirrors Java's `SkyKeyInterner`).
    pub(crate) fn get_if_present_canonical(&self, key: &SkyKey) -> Option<(SkyKey, Arc<Node>)> {
        self.shard(key)
            .lock()
            .get_key_value(key)
            .map(|(k, n)| (k.clone(), n.clone()))
    }

    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:195 InMemoryGraphImpl.newNodeEntry
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:316 EdgelessInMemoryGraphImpl.newNodeEntry
    fn new_node_entry(&self, key: SkyKey) -> InMemoryNodeEntry {
        InMemoryNodeEntry::new(key, self.keep_edges)
    }

    /// Java: `createIfAbsentBatch` for one key, as the evaluator calls it: through the notifying
    /// graph of tests, which tells the listener first ([`Self::create_if_absent_unnotified`] is
    /// the graph's own `createIfAbsent`).
    // Java: src/test/java/com/google/devtools/build/skyframe/NotifyingHelper.java:127 NotifyingHelper.NotifyingProcessableGraph.createIfAbsentBatch
    pub(crate) fn create_if_absent(&self, sky_key: &SkyKey) -> Arc<Node> {
        self.create_if_absent_canonical(sky_key).1
    }

    /// Like [`Self::create_if_absent`], also returning the canonical `SkyKey` stored in the graph.
    pub(crate) fn create_if_absent_canonical(&self, sky_key: &SkyKey) -> (SkyKey, Arc<Node>) {
        notify_graph_listener!(
            self,
            sky_key,
            CreateIfAbsent,
            Before,
            crate::graph_listener::Context::Null
        );
        self.create_if_absent_unnotified_canonical(sky_key)
    }

    /// `createIfAbsent` as the in-memory graph calls it on itself (`getBatch` with
    /// `Reason.REWINDING` calls its own `createIfAbsentBatch`): the graph listener of tests is not
    /// told (Java's notifying graph wraps only the evaluator's calls).
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:215 InMemoryGraphImpl.createIfAbsent
    pub(crate) fn create_if_absent_unnotified(&self, sky_key: &SkyKey) -> Arc<Node> {
        self.create_if_absent_unnotified_canonical(sky_key).1
    }

    pub(crate) fn create_if_absent_unnotified_canonical(
        &self,
        sky_key: &SkyKey,
    ) -> (SkyKey, Arc<Node>) {
        let mut shard = self.shard(sky_key).lock();
        if let Some((existing_key, node)) = shard.get_key_value(sky_key) {
            return (existing_key.clone(), node.clone());
        }
        let node = Node::new(self.new_node_entry(sky_key.clone()));
        shard.insert(sky_key.clone(), node.clone());
        (sky_key.clone(), node)
    }

    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:201 InMemoryGraphImpl.createIfAbsentBatch
    pub(crate) fn create_if_absent_batch<'a>(
        &self,
        keys: impl IntoIterator<Item = &'a SkyKey>,
    ) -> Vec<Arc<Node>> {
        keys.into_iter().map(|k| self.create_if_absent(k)).collect()
    }

    /// Java: `getBatchMap`: the nodes of `keys` that are present, in the order of `keys`.
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:180 InMemoryGraphImpl.getBatchMap
    pub(crate) fn get_batch_map<'a>(
        &self,
        keys: impl IntoIterator<Item = &'a SkyKey>,
    ) -> Vec<(SkyKey, Arc<Node>)> {
        keys.into_iter()
            .filter_map(|k| self.get_if_present(k).map(|n| (k.clone(), n)))
            .collect()
    }

    /// Every node, with its key (Java: `getAllNodeEntries`, `parallelForEach`).
    ///
    /// PORT: a copy of the node map, so the caller may lock nodes and mutate the graph.
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:261 InMemoryGraphImpl.getAllNodeEntries
    pub(crate) fn get_all_node_entries(&self) -> Vec<(SkyKey, Arc<Node>)> {
        self.shards
            .iter()
            .flat_map(|s| {
                s.lock()
                    .iter()
                    .map(|(k, n)| (k.clone(), n.clone()))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Done values for keys whose `function_name()` equals `function`, without cloning
    /// unrelated keys from the graph.
    pub(crate) fn get_done_values_of_function(
        &self,
        function: crate::SkyFunctionName,
    ) -> Vec<(SkyKey, SkyValue)> {
        let mut out = Vec::new();
        for s in self.shards.iter() {
            let matching: Vec<(SkyKey, Arc<Node>)> = {
                let guard = s.lock();
                guard
                    .iter()
                    .filter(|(k, _)| k.function_name() == function)
                    .map(|(k, n)| (k.clone(), n.clone()))
                    .collect()
            };
            for (k, n) in matching {
                let state = n.state.lock();
                if state.entry.is_done()
                    && let Some(v) = state.entry.get_value()
                {
                    out.push((k, v));
                }
            }
        }
        out
    }

    /// Visits every committed done node that has a value without cloning keys.
    /// The callback must not re-enter the graph.
    pub(crate) fn for_each_done_value(&self, mut f: impl FnMut(&SkyKey, &SkyValue)) {
        for s in self.shards.iter() {
            let guard = s.lock();
            for (k, n) in guard.iter() {
                let state = n.state.lock();
                if state.entry.is_done()
                    && let Some(v) = state
                        .entry
                        .get_value_maybe_with_metadata()
                        .and_then(|m| m.get_value())
                {
                    f(k, v);
                }
            }
        }
    }

    /// Returns the value of every node: the done value, or the last built value of a dirty node
    /// (`toValue`); nodes without one are left out.
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:248 InMemoryGraphImpl.getValues
    pub(crate) fn get_values(&self) -> Vec<(SkyKey, SkyValue)> {
        self.get_all_node_entries()
            .into_iter()
            .filter_map(|(k, n)| n.lock().entry.to_value().map(|v| (k, v)))
            .collect()
    }

    /// Every node with its value as Java's `getValues()` view gives it: the done value or the
    /// last built value of a dirty node, `None` for a node without one (in error without a
    /// value, in flight, or never evaluated). Java's map holds such a node's key with a null
    /// value (`Maps.transformValues(liveView, InMemoryNodeEntry::toValue)`), and its readers
    /// see the key (`FilesystemValueChecker.getDirtyActionValues` invalidates an action key whose
    /// value is null).
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:248 InMemoryGraphImpl.getValues
    pub(crate) fn get_values_or_null(&self) -> Vec<(SkyKey, Option<SkyValue>)> {
        self.get_all_node_entries()
            .into_iter()
            .map(|(k, n)| {
                let value = n.lock().entry.to_value();
                (k, value)
            })
            .collect()
    }

    /// Returns the value of every done node that has one.
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:253 InMemoryGraphImpl.getDoneValues
    pub(crate) fn get_done_values(&self) -> Vec<(SkyKey, SkyValue)> {
        self.get_all_node_entries()
            .into_iter()
            .filter_map(|(k, n)| {
                let state = n.lock();
                if state.entry.is_done() {
                    state.entry.get_value().map(|v| (k, v))
                } else {
                    None
                }
            })
            .collect()
    }

    /// Java: `parallelForEach`.
    ///
    /// PORT: sequential (Java's `forEachValue` with a parallelism threshold is a speed-up).
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:266 InMemoryGraphImpl.parallelForEach
    pub(crate) fn parallel_for_each(&self, mut consumer: impl FnMut(&SkyKey, &Arc<Node>)) {
        for (k, n) in self.get_all_node_entries() {
            consumer(&k, &n);
        }
    }
}
