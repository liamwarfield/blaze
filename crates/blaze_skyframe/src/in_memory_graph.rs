//! Port of `InMemoryGraphImpl` (and `EdgelessInMemoryGraphImpl`): the evaluator's graph of
//! [`InMemoryNodeEntry`]s, each under a lock, plus what the blocking engine needs to let other
//! threads wait for a node that one thread evaluates.

use crate::error_info::ErrorInfo;
use crate::in_memory_node_entry::InMemoryNodeEntry;
use crate::node_entry::NodeEntry;
use crate::value_with_metadata::{MetadataView, StoredReportable, ValueWithMetadata};
use crate::version::Version;
use crate::{SkyKey, SkyValue};
use blaze_collect::NestedSet;
use blaze_util::compact::{CompactArc, CompactBox};
use blaze_util::{FastBuildHasher, check_state};
use parking_lot::{Mutex, MutexGuard};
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
    /// PORT: blocking engine (review N-2 of 2026-12-12). The dep signalled the node and was
    /// dirtied again (`markDirty(REWIND)` by another node's `Reset`), and nothing evaluates it
    /// now: there is no outcome to read. It signalled the node at its commit (it was being
    /// evaluated when the node registered with it, and was rewound before or after its outcome
    /// was published) or at the registration (it was done then, and was rewound since; review
    /// S4-b of 2026-12-12). What Java's node sees in that schedule:
    /// - a function: the dep is not done (`NULL_MARKER`, `valuesMissing`), and its node runs
    ///   again (Java finds the child undone when the signalled node runs and restarts it,
    ///   `handleUndonePreviouslyRequestedDep`);
    /// - a dirty node checking its old deps: it was signalled by the commit and goes on with its
    ///   check; it does not read the dep again.
    ///
    /// The answer of a request ([`crate::evaluator`]'s `wait_for`), never a node's outcome.
    Rewound,
}

/// What a requester sees of a node: Java's `NodeEntry.getValueMaybeWithMetadata` of a done node
/// (a "snapshot" taken when the node became done), or, for a node that did not finish in this
/// evaluation, how it ended (the blocking engine's stand-in for "still in flight").
///
/// PORT: Java has only the entry; a waiting thread here needs the outcome of the evaluation of
/// the node it waited for. The outcome of a committed node is not stored: [`NodeState::snapshot`]
/// rebuilds it from the entry at each read (one allocation), and only an outcome that is not a
/// committed done node (`InFlightState::other_outcome`) is kept as an `Arc` (performance,
/// 43a077f9).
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
        let (error, events) = match value.view() {
            MetadataView::Bare(_) => (None, None),
            MetadataView::ValueWithEvents(d) => (None, Some(d.transitive_events.clone())),
            MetadataView::ErrorInfoValue(d) => (
                Some(d.error_info.clone()),
                Some(d.transitive_events.clone()),
            ),
        };
        DoneEntry {
            kind: DoneKind::Committed,
            value: value.get_value(),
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
            DoneKind::Aborted
                | DoneKind::Interrupted
                | DoneKind::InCycle
                | DoneKind::Pending
                | DoneKind::Rewound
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
///
/// Threads wait for its outcome with [`Node::wait`].
pub(crate) struct Node {
    /// The key of the entry too; here it is read without the lock.
    key: SkyKey,
    state: Mutex<NodeState>,
}

// With its count of holders: a size class of the allocator, and a graph has millions.
#[cfg(not(debug_assertions))]
const _: () = assert!(size_of::<Node>() + size_of::<u32>() == 48);

/// PORT: a node is counted as Java's garbage collector would track it, in four bytes at each
/// holder (performance).
pub(crate) type NodeRef = CompactArc<Node>;

/// Boxed in-flight / non-committed evaluation state of a [`NodeState`].
///
/// PORT: no Java counterpart (performance, 43a077f9). Committed done nodes (>99.9% of nodes at
/// peak) have `inflight = None` and pay 8 bytes instead of 48 bytes for `owner`,
/// `other_outcome`, `cycle_rdeps`, flags, and `undone_dep`.
#[derive(Default)]
pub(crate) struct InFlightState {
    /// PORT: blocking engine. The thread that evaluates the node in the current evaluation (Java:
    /// the node is enqueued or running). Used by the wait-for graph that detects cycles.
    pub(crate) owner: Option<ThreadId>,
    /// PORT: blocking engine. Non-committed outcome of this evaluation (committed outcomes are
    /// represented by `NodeState::committed_outcome` and reconstructed from `entry`).
    pub(crate) other_outcome: Option<Arc<DoneEntry>>,
    /// PORT: blocking engine. Requesters whose request closed a dependency cycle through this
    /// node (they are below it and got "not done" back at once).
    pub(crate) cycle_rdeps: Vec<SkyKey>,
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
    /// PORT: blocking engine (review O-2 of 2026-12-12). Claims of the node that a later claim
    /// superseded before they published: the node was committed by the earlier claim, rewound
    /// (`markDirty(REWIND)`) and claimed again while the earlier claim's thread was still between
    /// its `set_value` and its publication, that is, still signalling the parents its commit
    /// returned. A waiter that registered under the earlier claim must not wake on the later
    /// claim's publication before that signal: it waits until this is zero
    /// ([`Node::wait_for_outcome_noting`]). Java needs nothing: a parent runs only when it is
    /// signalled (ParallelEvaluatorContext.java:120-127).
    pub(crate) superseded_unpublished: u32,
    /// PORT: blocking engine (review OPEN-1 of 2026-12-12). The generation of the claim that
    /// committed the node and signals the parents its commit returned (`set_value`, or
    /// `markClean` with its signals), from that commit until the claim publishes. A node that
    /// registered with the node under that claim was signalled by it, or will be, even when the
    /// node was rewound in between: the take-back of such a registration
    /// ([`crate::evaluator`]'s `remove_undone_newly_requested_deps`) takes that signal back.
    pub(crate) committed_generation: Option<u16>,
    /// The threads in [`Node::wait`].
    waiters: u32,
}

impl InFlightState {
    fn is_empty(&self) -> bool {
        self.owner.is_none()
            && self.other_outcome.is_none()
            && self.cycle_rdeps.is_empty()
            && !self.restart_requested
            && !self.claimed_not_started
            && self.undone_dep.is_none()
            && self.superseded_unpublished == 0
            && self.committed_generation.is_none()
            && self.waiters == 0
    }
}

/// Everything under a node's lock.
pub(crate) struct NodeState {
    pub(crate) entry: InMemoryNodeEntry,
    /// PORT: blocking engine. True when this evaluation ended with the node committed (outcome
    /// reconstructed on demand from `entry`).
    pub(crate) committed_outcome: bool,
    /// PORT: blocking engine. Boxed in-flight / non-committed state; `None` for committed nodes.
    pub(crate) inflight: Option<CompactBox<InFlightState>>,
    /// PORT: blocking engine (reviews O-2 and R-1 of 2026-12-12). Counts the claims of the node:
    /// each [`NodeState::claim`] that starts a new one adds one. A claim's thread reads it when
    /// it starts computing ([`NodeState::claim_generation`]) and passes it to
    /// [`Node::publish_outcome_of_claim`], which tells by it whether the claim was superseded; a
    /// node that registers with the node records it ([`crate::environment`]'s `DeferredDep`).
    /// It lives here, not in [`InFlightState`], because it must outlive that state: a claim
    /// that published frees it, and a claim made after a rewind must not count from zero again,
    /// or a registration under the first claim would read the second as the same one (review
    /// R-1 of 2026-12-12). It fits in the padding after `committed_outcome`: two claims of a
    /// node have the same number only if 65535 others came between them, each after a rewind.
    claims: u16,
}

impl NodeState {
    fn inflight_mut(&mut self) -> &mut InFlightState {
        self.inflight.get_or_insert_with(CompactBox::default)
    }

    fn gc_inflight(&mut self) {
        if self
            .inflight
            .as_deref()
            .is_some_and(InFlightState::is_empty)
        {
            self.inflight = None;
        }
    }

    pub(crate) fn owner(&self) -> Option<ThreadId> {
        self.inflight.as_deref().and_then(|i| i.owner)
    }

    pub(crate) fn set_owner(&mut self, owner: Option<ThreadId>) {
        if let Some(id) = owner {
            self.inflight_mut().owner = Some(id);
        } else if let Some(i) = self.inflight.as_deref_mut() {
            i.owner = None;
            self.gc_inflight();
        }
    }

    pub(crate) fn has_outcome(&self) -> bool {
        self.committed_outcome
            || self
                .inflight
                .as_deref()
                .is_some_and(|i| i.other_outcome.is_some())
    }

    pub(crate) fn restart_requested(&self) -> bool {
        self.inflight
            .as_deref()
            .is_some_and(|i| i.restart_requested)
    }

    pub(crate) fn set_restart_requested(&mut self, value: bool) {
        if value {
            self.inflight_mut().restart_requested = true;
        } else if let Some(i) = self.inflight.as_deref_mut() {
            i.restart_requested = false;
            self.gc_inflight();
        }
    }

    pub(crate) fn claimed_not_started(&self) -> bool {
        self.inflight
            .as_deref()
            .is_some_and(|i| i.claimed_not_started)
    }

    pub(crate) fn set_claimed_not_started(&mut self, value: bool) {
        if value {
            self.inflight_mut().claimed_not_started = true;
        } else if let Some(i) = self.inflight.as_deref_mut() {
            i.claimed_not_started = false;
            self.gc_inflight();
        }
    }

    pub(crate) fn undone_dep(&self) -> Option<DoneKind> {
        self.inflight.as_deref().and_then(|i| i.undone_dep)
    }

    pub(crate) fn set_undone_dep(&mut self, kind: Option<DoneKind>) {
        if let Some(k) = kind {
            self.inflight_mut().undone_dep = Some(k);
        } else if let Some(i) = self.inflight.as_deref_mut() {
            i.undone_dep = None;
            self.gc_inflight();
        }
    }

    pub(crate) fn take_undone_dep(&mut self) -> Option<DoneKind> {
        let kind = self
            .inflight
            .as_deref_mut()
            .and_then(|i| i.undone_dep.take());
        if kind.is_some() {
            self.gc_inflight();
        }
        kind
    }

    /// Makes the calling thread the node's owner for an evaluation that starts now: the state of
    /// an earlier evaluation of the node (its outcome, the requesters that closed a cycle through
    /// it, an undone dep found at its registration, a requested restart) is dropped.
    ///
    /// PORT: blocking engine. Like `outcome`, the requesters that closed a cycle through the node
    /// belong to one evaluation: a node committed by the cycle detector stays in the graph, and
    /// when it is evaluated again (dirty or changed) its old cycle requesters must not be dropped
    /// from the reverse deps its error bubbles up to (`rdeps_to_bubble_up_to`).
    ///
    /// A claim made while an earlier claim of another thread still owns the node supersedes it
    /// (review O-2 of 2026-12-12; [`InFlightState::superseded_unpublished`]). A node only needs
    /// scheduling with an owner after that owner committed it and it was rewound: a node in
    /// flight answers `ALREADY_EVALUATING`. Taking an unstarted claim (`claimed_not_started`,
    /// [`crate::evaluator`]'s `take_unstarted_claim`) continues that claim and supersedes
    /// nothing; its registering thread never publishes it.
    pub(crate) fn claim(&mut self) {
        self.committed_outcome = false;
        let me = std::thread::current().id();
        if !self.claimed_not_started() {
            self.claims = self.claims.wrapping_add(1);
        }
        let i = self.inflight_mut();
        if !i.claimed_not_started && i.owner.is_some_and(|owner| owner != me) {
            i.superseded_unpublished += 1;
        }
        i.committed_generation = None;
        i.owner = Some(me);
        i.other_outcome = None;
        i.cycle_rdeps.clear();
        i.undone_dep = None;
        i.restart_requested = false;
    }

    /// The generation of the node's current claim ([`NodeState::claims`]).
    pub(crate) fn claim_generation(&self) -> u16 {
        self.claims
    }

    /// Records that the current claim committed the node and signals the parents its commit
    /// returned ([`InFlightState::committed_generation`]). Called under the lock hold of the
    /// commit.
    pub(crate) fn note_signalling_commit(&mut self) {
        let generation = self.claim_generation();
        self.inflight_mut().committed_generation = Some(generation);
    }

    /// [`InFlightState::committed_generation`].
    pub(crate) fn committed_generation(&self) -> Option<u16> {
        self.inflight
            .as_deref()
            .and_then(|i| i.committed_generation)
    }

    /// Whether a claim of the generation `generation` that committed the node, or a claim a
    /// later one superseded, has not published yet: its signals may not all have been sent.
    fn claim_signals_pending(&self, generation: u16) -> bool {
        self.inflight.as_deref().is_some_and(|i| {
            i.superseded_unpublished > 0
                || (i.owner.is_some()
                    && self.claims == generation
                    && i.committed_generation == Some(generation))
        })
    }

    pub(crate) fn push_cycle_rdep(&mut self, key: SkyKey) {
        self.inflight_mut().cycle_rdeps.push(key);
    }

    pub(crate) fn cycle_rdeps_vec(&self) -> Vec<SkyKey> {
        self.inflight
            .as_deref()
            .map(|i| i.cycle_rdeps.clone())
            .unwrap_or_default()
    }

    /// Called after an operation that may have changed the entry's doneness (`setValue`,
    /// `markClean`, `markDirty`): a node that is no longer done loses the outcome of an earlier
    /// evaluation. A done node needs nothing: its outcome is rebuilt from the entry at each read
    /// ([`NodeState::snapshot`]).
    pub(crate) fn refresh_snapshot(&mut self) {
        if !self.entry.is_done() {
            // A dirtied node's outcome from an earlier evaluation is gone.
            self.committed_outcome = false;
            if let Some(i) = self.inflight.as_deref_mut() {
                i.other_outcome = None;
                self.gc_inflight();
            }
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
        if self.committed_outcome {
            self.snapshot()
        } else {
            self.inflight
                .as_deref()
                .and_then(|i| i.other_outcome.clone())
        }
    }

    /// Records the node's committed done state as this evaluation's outcome (used by value
    /// injection).
    pub(crate) fn set_outcome_from_snapshot(&mut self) {
        self.committed_outcome = self.entry.is_done();
        if let Some(i) = self.inflight.as_deref_mut() {
            i.other_outcome = None;
            self.gc_inflight();
        }
    }
}

#[cfg(test)]
thread_local! {
    /// A test hook run by [`Node::publish_outcome_of_claim`] on the publishing thread once it has
    /// decided to publish, before the publication, with the node's lock held (review N-1 of
    /// 2026-12-12). Taken (run once) when it runs. The thread installs it itself, from the
    /// function whose outcome it publishes.
    pub(crate) static PUBLICATION_DECIDED_FOR_TESTING: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn run_publication_decided_hook_for_testing() {
    if let Some(hook) = PUBLICATION_DECIDED_FOR_TESTING.with(|h| h.borrow_mut().take()) {
        hook();
    }
}

impl Node {
    fn new(key: SkyKey, entry: InMemoryNodeEntry) -> NodeRef {
        NodeRef::new(Node {
            key,
            state: Mutex::new(NodeState {
                entry,
                committed_outcome: false,
                inflight: None,
                claims: 0,
            }),
        })
    }

    /// Java: entering a `synchronized` method of the entry.
    pub(crate) fn lock(&self) -> MutexGuard<'_, NodeState> {
        self.state.lock()
    }

    /// Waits for a [`Self::wake`], or until `deadline`; true if that came first. The lock is
    /// released while the thread waits.
    ///
    /// PORT: no Java counterpart (performance): a condition variable without a field in each
    /// node. As `parking_lot::Condvar`, a thread waits in the process's one table of waiting
    /// threads under an address, here the node's; the number of them is under the lock.
    fn wait(
        &self,
        state: &mut MutexGuard<'_, NodeState>,
        deadline: Option<std::time::Instant>,
    ) -> bool {
        state.inflight_mut().waiters += 1;
        // SAFETY: the key is an address inside this node, which nothing else parks on (the
        // mutex parks on its own, first, byte: see `parking_key`). The callbacks take no lock
        // of the table: `validate` and `timed_out` do nothing, and `before_sleep` releases the
        // mutex that this thread holds, as the interface of `park` allows. The thread is in the
        // table before the mutex is released, so a `wake` after that finds it.
        let result = unsafe {
            parking_lot_core::park(
                self.parking_key(),
                || true,
                || self.state.force_unlock(),
                |_, _| (),
                parking_lot_core::DEFAULT_PARK_TOKEN,
                deadline,
            )
        };
        // `state` stands for the lock again.
        std::mem::forget(self.state.lock());
        // In-flight state with a waiter is not dropped.
        state.inflight_mut().waiters -= 1;
        state.gc_inflight();
        result == parking_lot_core::ParkResult::TimedOut
    }

    /// Releases the lock and wakes the threads that wait for this node.
    fn wake(&self, state: MutexGuard<'_, NodeState>) {
        let waited_for = state.inflight.as_deref().is_some_and(|i| i.waiters > 0);
        drop(state);
        if waited_for {
            // SAFETY: as in `wait`.
            unsafe {
                parking_lot_core::unpark_all(
                    self.parking_key(),
                    parking_lot_core::DEFAULT_UNPARK_TOKEN,
                );
            }
        }
    }

    fn parking_key(&self) -> usize {
        std::ptr::from_ref(&self.key).addr()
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
        Self::publish_locked(&mut state, outcome);
        self.wake(state);
    }

    /// [`Node::publish_outcome`] on the node's state, under a hold of its lock that the caller
    /// keeps; the caller wakes the waiters after it releases the lock.
    fn publish_locked(state: &mut NodeState, outcome: Arc<DoneEntry>) {
        // A publication follows every signal of the commit it publishes, whoever committed (a
        // claim, or the cycle detector while an unstarted claim owns the node): the commit's
        // signals are no longer pending (review S4 of 2026-12-12, 57c;
        // [`InFlightState::committed_generation`]).
        if outcome.is_done() && state.entry.is_done() {
            state.committed_outcome = true;
            if let Some(i) = state.inflight.as_deref_mut() {
                i.owner = None;
                i.other_outcome = None;
                i.committed_generation = None;
                // The cycle detector commits a node that an unstarted claim owns (a dep
                // registered by `register_done_deps` that no thread took): the node is done and
                // nothing is left to start. Left set, the flag would keep the in-flight state
                // alive, and in a later evaluation that dirties the node, `claim` would not
                // count a new claim and `take_unstarted_claim` would give a second thread the
                // node another thread evaluates (review S4 of 2026-12-13, 57d).
                i.claimed_not_started = false;
                state.gc_inflight();
            }
        } else {
            state.committed_outcome = false;
            let i = state.inflight_mut();
            i.owner = None;
            i.other_outcome = Some(outcome);
            i.committed_generation = None;
        }
    }

    /// The outcome of `me`'s claim of the node ([`crate::evaluator`]'s `compute_claimed`): as
    /// [`Node::publish_outcome`], unless the node changed hands since `me` committed it.
    ///
    /// - Another thread owns it: it was rewound (`markDirty(REWIND)` by another node's `Reset`)
    ///   and claimed again; the outcome is that claim's, and its owner publishes it. Nothing
    ///   changes here.
    /// - `me` still owns it, but the outcome is a commit and the entry is no longer done: it was
    ///   rewound and nobody has claimed it yet. `me`'s value is no longer in the graph, so it is
    ///   not published; the node is released without an outcome, and its waiters wake to find
    ///   nothing evaluating it (`wait_for_outcome_noting` answers `OutcomeWait::NoOwner`, read as
    ///   [`DoneKind::Rewound`]).
    ///
    /// PORT: blocking engine (review O-1 of 2026-12-12). Java has no publication: `setValue`
    /// returns the parents under the entry's lock, they are signalled with a version only, and a
    /// parent reads the entry again when it runs, where `markDirty` (same lock) has left it not
    /// done; a rewound entry's next reverse dep gets `NEEDS_SCHEDULING` and nothing of the old
    /// evaluation can reach it.
    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:139 IncrementalInMemoryNodeEntry.setValue
    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:287 IncrementalInMemoryNodeEntry.markDirty
    // Java: com/google/devtools/build/skyframe/ParallelEvaluatorContext.java:120 ParallelEvaluatorContext.signalParentsAndEnqueueIfReady
    ///
    /// The decision and the publication are one hold of the node's lock, which a rewind
    /// (`markDirty`) also takes: a rewind is either before the decision (and seen by it) or after
    /// the publication (and clears it, [`NodeState::refresh_snapshot`]), never between them
    /// (review N-1 of 2026-12-12), as Java's `setValue` and `markDirty` are both `synchronized`
    /// on the entry.
    ///
    /// `generation` is the claim's [`NodeState::claim_generation`] when its thread started to
    /// compute. A claim that another claim superseded (a different generation now) publishes
    /// nothing, as above, and its end lets the waiters of the node go on once no superseded
    /// claim is still signalling (review O-2 of 2026-12-12).
    pub(crate) fn publish_outcome_of_claim(
        &self,
        me: ThreadId,
        generation: u16,
        outcome: Arc<DoneEntry>,
    ) {
        let mut state = self.state.lock();
        if state.claim_generation() != generation {
            let superseded = state
                .inflight
                .as_deref()
                .map_or(0, |i| i.superseded_unpublished);
            check_state!(
                superseded > 0,
                "a superseded claim of {:?} that was not counted",
                state.entry
            );
            state.inflight_mut().superseded_unpublished -= 1;
            state.gc_inflight();
            self.wake(state);
            return;
        }
        if state.owner().is_some_and(|owner| owner != me) {
            return;
        }
        // The commit's signals are sent (review OPEN-1 of 2026-12-12).
        if let Some(i) = state.inflight.as_deref_mut() {
            i.committed_generation = None;
        }
        if outcome.is_done() && !state.entry.is_done() {
            state.set_owner(None);
        } else {
            #[cfg(test)]
            run_publication_decided_hook_for_testing();
            Self::publish_locked(&mut state, outcome);
        }
        self.wake(state);
    }

    /// Blocks until the claim of the generation `generation`, if it committed the node, and
    /// every claim a later one superseded, have published, so that every signal of theirs has
    /// been sent (review OPEN-1 of 2026-12-12). Waits for nothing else: not for a later claim's
    /// outcome.
    pub(crate) fn wait_for_signals_of_claim(&self, generation: u16) {
        let mut state = self.state.lock();
        while state.claim_signals_pending(generation) {
            self.wait(&mut state, None);
        }
    }

    /// Blocks until the node has an outcome in this evaluation, and sets `seen` under the node's
    /// lock when it has the outcome: a later reset of the outcome (a new claim, a dirtying) cannot hide from a reader
    /// of `seen` that this waiter was let through (the stall gate's accounting, which reads it
    /// under the same lock).
    ///
    /// `None`: the node has neither an outcome nor an owner, so nothing evaluates it: it was
    /// rewound after its commit and nobody claimed it again ([`Node::publish_outcome_of_claim`]).
    /// A waiter only waits on an owned node.
    ///
    /// While a superseded claim has not published, neither answer is given: the waiter may have
    /// registered under that claim, whose signal to it has not arrived (review O-2 of
    /// 2026-12-12, [`InFlightState::superseded_unpublished`]).
    ///
    /// The wait also ends when `stop` holds (read under the node's lock before each wait; the
    /// one who makes it hold wakes the node's waiters, [`Node::wake_waiters`]): the cycle release
    /// of a quiescent evaluation (restart plan r9 section 6, state 4; erratum 13).
    pub(crate) fn wait_for_outcome_noting(
        &self,
        seen: &std::sync::atomic::AtomicBool,
        stop: &dyn Fn() -> bool,
        check_cycle: &std::sync::atomic::AtomicBool,
        check_after: std::time::Duration,
    ) -> OutcomeWait {
        let deadline = std::time::Instant::now() + check_after;
        let mut state = self.state.lock();
        loop {
            if state
                .inflight
                .as_deref()
                .is_some_and(|i| i.superseded_unpublished > 0)
            {
                self.wait(&mut state, None);
                continue;
            }
            if let Some(outcome) = state.outcome_entry() {
                seen.store(true, std::sync::atomic::Ordering::SeqCst);
                return OutcomeWait::Outcome(outcome);
            }
            if state.owner().is_none() {
                seen.store(true, std::sync::atomic::Ordering::SeqCst);
                return OutcomeWait::NoOwner;
            }
            if stop() {
                return OutcomeWait::Stopped;
            }
            if check_cycle.load(std::sync::atomic::Ordering::SeqCst)
                || self.wait(&mut state, Some(deadline))
            {
                // The outcome may have come with the timeout: read it before the check is due.
                if !state.has_outcome() && state.owner().is_some() {
                    return OutcomeWait::CheckCycle;
                }
                check_cycle.store(false, std::sync::atomic::Ordering::SeqCst);
            }
        }
    }

    /// Wakes the threads waiting for this node's outcome, so that they read their stop condition
    /// again. The node's lock is taken first: a waiter that has read its condition under the
    /// lock is waiting by the time the notification comes.
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7; erratum 13).
    pub(crate) fn wake_waiters(&self) {
        self.wake(self.state.lock());
    }

    /// Waits until this node has an outcome in this evaluation, or `stop` says the wait ends
    /// (asked at least every `poll`), or, with `owner_none_ends`, the node has no owner and no
    /// outcome (as [`Node::wait_for_outcome_noting`] ends). A restartable node between runs has
    /// no owner by design, so its waiters do not end on that (restart plan r9 section 6, state
    /// 1, the wait condition).
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7).
    pub(crate) fn wait_for_outcome_or_stop(
        &self,
        owner_none_ends: bool,
        stop: &dyn Fn() -> bool,
        poll: std::time::Duration,
    ) -> OutcomeWait {
        let mut state = self.state.lock();
        loop {
            let superseded = state
                .inflight
                .as_deref()
                .is_some_and(|i| i.superseded_unpublished > 0);
            if !superseded {
                if let Some(outcome) = state.outcome_entry() {
                    return OutcomeWait::Outcome(outcome);
                }
                if owner_none_ends && state.owner().is_none() && !state.claimed_not_started() {
                    return OutcomeWait::NoOwner;
                }
            }
            if stop() {
                return OutcomeWait::Stopped;
            }
            self.wait(&mut state, Some(std::time::Instant::now() + poll));
        }
    }
}

/// How [`Node::wait_for_outcome_or_stop`] or [`Node::wait_for_outcome_noting`] ended.
pub(crate) enum OutcomeWait {
    /// The node's outcome in this evaluation.
    Outcome(Arc<DoneEntry>),
    /// No owner and no outcome (only when the waiter asked for it).
    NoOwner,
    /// The waiter's stop condition held.
    Stopped,
    /// The wait lasted as long as asked for, or another thread asked for the check: the waiter
    /// looks for a cycle in the wait graph (`Run::wait_for`) and waits again.
    CheckCycle,
}

// PORT: skipped, the graph interfaces: the engine has one graph type, InMemoryGraphImpl, whose methods are the in-memory implementations (get_if_present, create_if_absent, get_batch_map, remove); the reasons and size limits of the interfaces only matter for graphs that are not in memory (`Reason` survives as graph_listener::Reason, the context of GET_BATCH events): QueryableGraph.get, QueryableGraph.getBatch, QueryableGraph.getLookupHint, QueryableGraph.getBatchAsync, QueryableGraph.getBatchMap, QueryableGraph.getBatchMapWithSizeLimit, QueryableGraph.getBatchMapAsync, QueryableGraph.prefetchDeps, QueryableGraph.getAllKeysForTesting, QueryableGraph.Reason.isWalkable
// PORT: skipped, (as above; nothing throws it in memory): QueryableGraph.NodeEntryTooBigException.<init>, QueryableGraph.NodeEntryTooBigException.getSkyKey, ProcessableGraph.remove, ProcessableGraph.createIfAbsentBatch, ProcessableGraph.createIfAbsentBatchAsync, ProcessableGraph.cancelLookups, ProcessableGraph.analyzeDepsDoneness

/// PORT: no Java counterpart (performance, d52c52e1): the number of shards of the node map.
const SHARDS: usize = 128;

/// The nodes of a shard by their keys.
///
/// PORT: no Java counterpart (performance): a node has its key, so the table holds the nodes
/// only, in four bytes each.
#[derive(Default)]
struct NodeMap(hashbrown::HashTable<NodeRef>);

impl NodeMap {
    fn hash(key: &SkyKey) -> u64 {
        blaze_util::fast_hash_one(key)
    }

    fn get(&self, key: &SkyKey) -> Option<&NodeRef> {
        self.0.find(Self::hash(key), |n| n.key == *key)
    }

    /// Adds the node of a key that has none.
    fn insert_absent(&mut self, node: NodeRef) {
        let hash = Self::hash(&node.key);
        self.0.insert_unique(hash, node, |n| Self::hash(&n.key));
    }

    fn remove(&mut self, key: &SkyKey) {
        if let Ok(node) = self.0.find_entry(Self::hash(key), |n| n.key == *key) {
            node.remove();
        }
    }

    fn iter(&self) -> impl Iterator<Item = &NodeRef> {
        self.0.iter()
    }

    fn len(&self) -> usize {
        self.0.len()
    }
}

/// A weak reference to an evaluator's graph, for readers that sample it while other code
/// evaluates (Java code that holds the `InMemoryGraph` itself, as the profiler's
/// `SkyframeCountsCollector` does).
///
/// PORT: Java's graph object lives as long as the server's evaluator; Blaze's graph moves from
/// one evaluator to the next, so the handle refers to the node map, and a graph that was dropped
/// reads as empty.
#[derive(Clone)]
pub struct InMemoryGraphHandle {
    shards: std::sync::Weak<Vec<Mutex<NodeMap>>>,
    /// The graph's hasher, which chooses a key's shard ([`InMemoryGraphImpl::shard`]).
    hasher: FastBuildHasher,
}

impl InMemoryGraphHandle {
    /// `getAllNodeEntries()`, each node as its key and `isDone()`.
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:261 InMemoryGraphImpl.getAllNodeEntries
    pub fn for_each_node_entry(&self, mut consumer: impl FnMut(&SkyKey, bool)) {
        let Some(shards) = self.shards.upgrade() else {
            return;
        };
        for shard in shards.iter() {
            let nodes: Vec<(SkyKey, NodeRef)> = shard
                .lock()
                .iter()
                .map(|n| (n.key.clone(), n.clone()))
                .collect();
            for (key, node) in nodes {
                let done = node.lock().entry.is_done();
                consumer(&key, done);
            }
        }
    }

    /// Removes the node of `sky_key` from the graph; nothing if the graph was dropped.
    ///
    /// PORT: Java also re-interns the removed key, and a package's target labels, weakly
    /// (`weakInternSkyKey`, `weakInternPackageTargetsLabels`, InMemoryGraphImpl.java:104-110):
    /// pooled interning is a memory optimization and is not ported ([`InMemoryGraphImpl`];
    /// docs/not-ported.md, the pooled weak interning row).
    ///
    /// Lock order: the shard lock only, no node lock.
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:103 InMemoryGraphImpl.remove
    pub fn remove(&self, sky_key: &SkyKey) {
        let Some(shards) = self.shards.upgrade() else {
            return;
        };
        shards[shard_index(&self.hasher, sky_key)]
            .lock()
            .remove(sky_key);
    }

    /// Removes the node of `key` from the graph if it is done; nothing if it is absent, not
    /// done, or the graph was dropped.
    ///
    /// PORT: the weak re-interning of the removed key is not ported (see [`Self::remove`];
    /// InMemoryGraphImpl.java:118-121; docs/not-ported.md, the pooled weak interning row).
    ///
    /// Lock order: shard, then node. Java decides inside the map's atomic `computeIfPresent`;
    /// here the key's shard lock is held while the node's lock is taken for `is_done`. That
    /// order is deadlock-free because of an invariant: no thread waits for a shard lock while it
    /// holds a node lock. The graph locks nodes only after it has released the shard (every
    /// method of [`InMemoryGraphImpl`] and of this handle copies the `Arc`s first), the engine
    /// calls no graph lookup under a node lock, and the progress callbacks that run under a
    /// node lock (`enqueueing`, `enqueue_after_error`) touch only the receivers' own sets
    /// (scan of 2026-12-22, ~/.cache/blaze/work/i3/lockscan/). The callers call it from
    /// `evaluated`, which runs under no engine lock. If `evaluated` or a graph lookup ever runs
    /// under a node lock, the order here must become node, then shard.
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:114 InMemoryGraphImpl.removeIfDone
    // Java: com/google/devtools/build/skyframe/InMemoryGraph.java:92 InMemoryGraph.removeIfDone
    pub fn remove_if_done(&self, key: &SkyKey) {
        let Some(shards) = self.shards.upgrade() else {
            return;
        };
        let mut shard = shards[shard_index(&self.hasher, key)].lock();
        let done = shard
            .get(key)
            .is_some_and(|node| node.lock().entry.is_done());
        if done {
            shard.remove(key);
        }
    }

    /// The value of `key`'s node that a diff against the file system compares with: what
    /// FileSystemValueCheckerInferringAncestors.java:320-321 reads with `getIfPresent(key)` and
    /// then the entry's `toValue()`, that is the value of a done node or the value of a dirty
    /// node's last build (AbstractInMemoryNodeEntry.java:137-156). `None` if the graph has no
    /// node for `key`, the graph was dropped, or the entry has no such value (never built, or an
    /// error without a value).
    ///
    /// Lock order: the shard lock to find the node, released before the node's lock is taken.
    pub fn get_value_for_diff(&self, key: &SkyKey) -> Option<SkyValue> {
        let shards = self.shards.upgrade()?;
        let node = node_if_present(&shards, &self.hasher, key)?;
        let value = node.lock().entry.to_value();
        value
    }

    /// The value of `key`'s node if the node is done: what
    /// FileSystemValueCheckerInferringAncestors.java:402-404 and :459-464 read with
    /// `getIfPresent(key)` and then `isDone() ? getValue() : null`. `None` if the graph has no
    /// node for `key`, the graph was dropped, the node is not done, or it is done with an error
    /// and no value.
    ///
    /// The entry is read under two holds of the node's lock, as Java makes two calls: a node made
    /// not done between them fails `get_value`'s check, as Java's `getValue` throws
    /// (AbstractInMemoryNodeEntry.java:124-127). Lock order as in
    /// [`Self::get_value_for_diff`].
    pub fn get_done_value(&self, key: &SkyKey) -> Option<SkyValue> {
        let shards = self.shards.upgrade()?;
        let node = node_if_present(&shards, &self.hasher, key)?;
        let done = node.lock().entry.is_done();
        if !done {
            return None;
        }
        let value = node.lock().entry.get_value();
        value
    }
}

/// The index of `key`'s shard under the graph's `hasher`.
///
/// PORT: no Java counterpart (performance, d52c52e1; see [`SHARDS`]).
#[inline]
fn shard_index(hasher: &FastBuildHasher, key: &SkyKey) -> usize {
    (hasher.hash_one(key) as usize) & (SHARDS - 1)
}

/// The node of `key` in the node map `shards`, if any: the graph's one lookup of a node, shared
/// by [`InMemoryGraphImpl::get_if_present`] and the reads of [`InMemoryGraphHandle`]. The shard
/// lock is released before the node is returned.
fn node_if_present(
    shards: &[Mutex<NodeMap>],
    hasher: &FastBuildHasher,
    key: &SkyKey,
) -> Option<NodeRef> {
    shards[shard_index(hasher, key)].lock().get(key).cloned()
}

/// An in-memory graph implementation. All operations are thread-safe with ConcurrentMap
/// semantics.
///
/// PORT: Java's `ConcurrentHashMap` is a fixed set of locked shards; `EdgelessInMemoryGraphImpl`
/// is the same type with `keep_edges == false` (it differs only in `newNodeEntry`). Key interning
/// (`SkyKeyInterner`, `usePooledInterning`) is a memory optimization and is not ported
/// (docs/not-ported.md, the pooled weak interning row). There are [`SHARDS`] shards, each a
/// `FastHashMap`; a key is hashed with the graph's `FastBuildHasher` (randomly seeded foldhash)
/// to choose its shard and again by the shard's map. Every key is stored once: a lookup returns
/// the graph's own copy (`*_canonical`), which edges then share.
// Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:55 InMemoryGraphImpl
pub(crate) struct InMemoryGraphImpl {
    /// Shared with the [`InMemoryGraphHandle`]s of this graph (weakly).
    shards: Arc<Vec<Mutex<NodeMap>>>,
    hasher: FastBuildHasher,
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
            shards: Arc::new((0..SHARDS).map(|_| Mutex::default()).collect()),
            hasher: FastBuildHasher::default(),
            keep_edges,
            listeners_for_testing: Default::default(),
        }
    }

    /// A handle on this graph that stays valid while the graph is handed from one evaluator to
    /// the next ([`crate::EvaluatorBuilder::build_reusing`]) and does not keep it alive.
    pub(crate) fn handle(&self) -> InMemoryGraphHandle {
        InMemoryGraphHandle {
            shards: Arc::downgrade(&self.shards),
            hasher: self.hasher.clone(),
        }
    }

    #[inline]
    fn shard(&self, key: &SkyKey) -> &Mutex<NodeMap> {
        &self.shards[shard_index(&self.hasher, key)]
    }

    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:103 InMemoryGraphImpl.remove
    pub(crate) fn remove(&self, sky_key: &SkyKey) {
        self.shard(sky_key).lock().remove(sky_key);
    }

    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:150 InMemoryGraphImpl.get
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:299 InMemoryGraphImpl.getIfPresent
    pub(crate) fn get_if_present(&self, key: &SkyKey) -> Option<NodeRef> {
        node_if_present(&self.shards, &self.hasher, key)
    }

    /// Returns the graph's canonical `SkyKey` along with the node, so direct/reverse dep edges
    /// share a single `Arc` per unique key (mirrors Java's `SkyKeyInterner`).
    pub(crate) fn get_if_present_canonical(&self, key: &SkyKey) -> Option<(SkyKey, NodeRef)> {
        self.shard(key)
            .lock()
            .get(key)
            .map(|n| (n.key.clone(), n.clone()))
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
    pub(crate) fn create_if_absent(&self, sky_key: &SkyKey) -> NodeRef {
        self.create_if_absent_canonical(sky_key).1
    }

    /// Like [`Self::create_if_absent`], also returning the canonical `SkyKey` stored in the graph.
    pub(crate) fn create_if_absent_canonical(&self, sky_key: &SkyKey) -> (SkyKey, NodeRef) {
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
    pub(crate) fn create_if_absent_unnotified(&self, sky_key: &SkyKey) -> NodeRef {
        self.create_if_absent_unnotified_canonical(sky_key).1
    }

    pub(crate) fn create_if_absent_unnotified_canonical(
        &self,
        sky_key: &SkyKey,
    ) -> (SkyKey, NodeRef) {
        let mut shard = self.shard(sky_key).lock();
        if let Some(node) = shard.get(sky_key) {
            return (node.key.clone(), node.clone());
        }
        let node = Node::new(sky_key.clone(), self.new_node_entry(sky_key.clone()));
        shard.insert_absent(node.clone());
        (sky_key.clone(), node)
    }

    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:201 InMemoryGraphImpl.createIfAbsentBatch
    pub(crate) fn create_if_absent_batch<'a>(
        &self,
        keys: impl IntoIterator<Item = &'a SkyKey>,
    ) -> Vec<NodeRef> {
        keys.into_iter().map(|k| self.create_if_absent(k)).collect()
    }

    /// Java: `getBatchMap`: the nodes of `keys` that are present, in the order of `keys`.
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:180 InMemoryGraphImpl.getBatchMap
    pub(crate) fn get_batch_map<'a>(
        &self,
        keys: impl IntoIterator<Item = &'a SkyKey>,
    ) -> Vec<(SkyKey, NodeRef)> {
        keys.into_iter()
            .filter_map(|k| self.get_if_present(k).map(|n| (k.clone(), n)))
            .collect()
    }

    /// The number of nodes.
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:242 InMemoryGraphImpl.valuesSize
    pub(crate) fn values_size(&self) -> usize {
        self.shards.iter().map(|shard| shard.lock().len()).sum()
    }

    /// Every node, with its key (Java: `getAllNodeEntries`, `parallelForEach`).
    ///
    /// PORT: a copy of the node map, so the caller may lock nodes and mutate the graph.
    // Java: com/google/devtools/build/skyframe/InMemoryGraphImpl.java:261 InMemoryGraphImpl.getAllNodeEntries
    pub(crate) fn get_all_node_entries(&self) -> Vec<(SkyKey, NodeRef)> {
        self.shards
            .iter()
            .flat_map(|s| {
                s.lock()
                    .iter()
                    .map(|n| (n.key.clone(), n.clone()))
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
        use rayon::prelude::*;
        self.shards
            .par_iter()
            .flat_map_iter(|s| {
                let matching: Vec<(SkyKey, NodeRef)> = {
                    let guard = s.lock();
                    guard
                        .iter()
                        .filter(|n| n.key.function_name() == function)
                        .map(|n| (n.key.clone(), n.clone()))
                        .collect()
                };
                matching.into_iter().filter_map(|(k, n)| {
                    let state = n.state.lock();
                    let value = state.entry.is_done().then(|| state.entry.get_value());
                    drop(state);
                    Some((k, value??))
                })
            })
            .collect()
    }

    /// Visits every committed done node that has a value.
    ///
    /// PORT: no Java counterpart (performance, 43a077f9). Like [`Self::get_all_node_entries`] it
    /// copies the node map (one shard at a time) before it locks nodes, so the caller may lock
    /// nodes and use the graph (review S4-8 of 2026-12-12).
    pub(crate) fn for_each_done_value(&self, mut f: impl FnMut(&SkyKey, &SkyValue)) {
        for s in self.shards.iter() {
            let nodes: Vec<(SkyKey, NodeRef)> = s
                .lock()
                .iter()
                .map(|n| (n.key.clone(), n.clone()))
                .collect();
            for (k, n) in &nodes {
                let state = n.state.lock();
                if state.entry.is_done()
                    && let Some(v) = state
                        .entry
                        .get_value_maybe_with_metadata()
                        .and_then(|m| m.get_value())
                {
                    f(k, &v);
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
    pub(crate) fn parallel_for_each(&self, mut consumer: impl FnMut(&SkyKey, &NodeRef)) {
        for (k, n) in self.get_all_node_entries() {
            consumer(&k, &n);
        }
    }
}

/// The allocation of a node (with its count) fits the allocator's 64-byte class: a
/// large graph has millions.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Node>() <= 60);
