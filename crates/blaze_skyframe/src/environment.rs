//! Port of `SkyFunction.Environment` (`SkyFunctionEnvironment`) and `SkyframeLookupResult`.

use crate::evaluator::{
    DoneEntry, DoneKind, ERROR_TRANSIENCE_KEY, ExistingEntry, IN_FLIGHT_INTERRUPT_POLL, KeepGoing,
    Node, Requester, Run,
};
use crate::graph_inconsistency_receiver::Inconsistency;
use crate::node_entry::NodeEntry;
use crate::value_with_metadata::{StoredReportable, no_events};
use crate::{ErrorInfo, GroupedDeps, Interrupted, Key, SkyError, SkyFunction, SkyKey, SkyValue};
use blaze_collect::{NestedSet, NestedSetBuilder};
use blaze_events::{Event, EventHandler, EventKind, ExtendedEventHandler, Postable, Reportable};
use blaze_util::concurrent::fork_join_pool::managed_block;
use blaze_util::concurrent::listenable_future::ListenableFuture;
use blaze_util::concurrent::quiescing_executor::QuiescingExecutor;
use blaze_util::{check_argument, check_state};
use indexmap::IndexSet;
use parking_lot::Mutex;
use std::any::{Any, TypeId};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The entry of a deferred dep in an environment's `requested` map (Java's `NULL_MARKER` for a
/// dep that was not done).
static PENDING: std::sync::LazyLock<Arc<DoneEntry>> =
    std::sync::LazyLock::new(|| Arc::new(DoneEntry::undone(DoneKind::Pending)));

/// The result of `getValueOrThrow`: the value (`None` if unavailable), or the dependency's
/// exception of the requested type.
pub type ValueOrThrow<V, E> = Result<Option<V>, E>;

/// Java: the `bubbleErrorInfo` map of `ParallelEvaluator.bubbleErrorUp`: the errors built so far
/// for the nodes on the bubbling path. They are never written to the graph.
pub(crate) type BubbleErrorInfo = HashMap<SkyKey, Arc<DoneEntry>>;

/// The entry each dep had when this environment requested it. Java:
/// `previouslyRequestedDepsValues` plus `newlyRequestedDepsValues`. Shared with the
/// [`SkyframeLookupResult`]s of the environment, which in Java are the environment itself.
pub(crate) type RequestedDeps = Arc<Mutex<HashMap<SkyKey, Arc<DoneEntry>>>>;

/// A dep the function requested, done when it was read, that is not registered with the node
/// yet (Java: an entry of `newlyRequestedDepsValues` with a value).
pub(crate) struct PendingDep {
    pub(crate) key: SkyKey,
    pub(crate) node: Arc<Node>,
}

/// What the environment learned about the node's dependencies.
pub(crate) struct EnvState {
    /// In normal evaluation, the previously requested deps followed by the deps requested by
    /// this run, in request order (Java: `previouslyRequestedDeps`, then
    /// `newlyRequestedDepsValues` with its group sizes; here not reset by restarts, as there are
    /// none).
    pub(crate) deps: GroupedDeps,
    /// The entry each dep had when requested, previously requested deps included.
    pub(crate) requested: RequestedDeps,
    /// Requested deps not registered with the node yet, and the sizes of their groups.
    ///
    /// PORT: Java registers a run's new deps when the function returns. A request that finds a
    /// dep not done blocks here until the dep is evaluated; before it does, the deps requested
    /// so far are registered (they are what Java registers when the function returns null
    /// there), so this holds only deps requested since the last request that blocked, all done.
    pub(crate) pending: Vec<PendingDep>,
    pub(crate) pending_group_sizes: Vec<usize>,
    /// Java: `oldDeps`: the deps of the last build not checked before the function ran.
    pub(crate) old_deps: IndexSet<SkyKey>,
    /// Java: `childErrorInfos` (a `LinkedHashSet`).
    pub(crate) child_error_infos: Vec<Arc<ErrorInfo>>,
    /// Java: `depErrorKey` — the first dep in error, without keep_going (with its error).
    pub(crate) dep_error: Option<(SkyKey, Arc<ErrorInfo>)>,
    pub(crate) aborted_dep: bool,
    pub(crate) in_cycle_dep: bool,
    pub(crate) interrupted_dep: bool,
    /// The deps requested with [`Environment::lookup_deferring`] that were not done: registered
    /// with the node (reverse dep added, child scheduled), not evaluated yet. Emptied by
    /// [`Environment::complete_deferred`].
    pub(crate) deferred: Vec<DeferredDep>,
    /// The restartable mode: the deps this run requested and had not requested before, in
    /// request order, done or not (Java: `newlyRequestedDeps`, with `newlyRequestedDepsValues`
    /// telling the `NULL_MARKER`s apart), and the sizes of their groups (Java:
    /// `newlyRequestedDepGroupSizes`). Nothing of them is registered with the node during the
    /// run (the evaluator's `register_deps_after_restartable_run`).
    pub(crate) new_deps: Vec<NewlyRequestedDep>,
    pub(crate) new_dep_group_sizes: Vec<usize>,
}

/// A dep a run of a restartable function requested (see [`EnvState::new_deps`]).
pub(crate) struct NewlyRequestedDep {
    pub(crate) key: SkyKey,
    /// The dep's node when the request read it; `None` if the graph had none (Java's
    /// `graph.get` returned null). The registration creates it.
    pub(crate) node: Option<Arc<Node>>,
    /// The request read it as not done (Java's `NULL_MARKER`).
    pub(crate) null_marker: bool,
}

impl EnvState {
    /// The restartable mode, for the ends of a run that register only done deps (a value, an
    /// error): moves the run's new deps into `pending`, which the evaluator registers as a
    /// blocking run's done deps (`maybe_handle_registering_newly_discovered_deps_for_done_entry`).
    /// With `remove_undone`, the deps read as not done are dropped first, and a group they
    /// empty with them: Java's `removeUndoneNewlyRequestedDeps`. Otherwise there must be none.
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:854 SkyFunctionEnvironment.removeUndoneNewlyRequestedDeps
    pub(crate) fn new_deps_to_pending(&mut self, remove_undone: bool) {
        let new_deps = std::mem::take(&mut self.new_deps);
        let group_sizes = std::mem::take(&mut self.new_dep_group_sizes);
        let mut it = new_deps.into_iter();
        for size in group_sizes {
            let mut kept = 0;
            for dep in it.by_ref().take(size) {
                if dep.null_marker {
                    check_state!(
                        remove_undone,
                        "a dep read as not done among the deps of a finished run: {:?}",
                        dep.key
                    );
                    continue;
                }
                self.pending.push(PendingDep {
                    key: dep.key,
                    node: dep.node.expect("a dep read as done has a node"),
                });
                kept += 1;
            }
            if kept > 0 {
                self.pending_group_sizes.push(kept);
            }
        }
    }
}

/// A dep that was not done when the function requested it with
/// [`Environment::lookup_deferring`]: Java's `NULL_MARKER`, after which the node is registered as
/// a reverse dep of the dep and the dep is enqueued (`enqueueChild`), and the function's run
/// ends when it returns.
pub(crate) struct DeferredDep {
    pub(crate) key: SkyKey,
    pub(crate) node: Arc<Node>,
    /// The dep was done when the node registered with it, and signalled the node then. Any
    /// other deferred dep signals the node when it is done, after its outcome is visible.
    pub(crate) registered_done: bool,
    /// The generation of the dep's claim (`NodeState::claim_generation`) when the node
    /// registered with it: the claim whose commit signals the node, if the dep was not done
    /// then. The take-back of the registration reads it (review OPEN-1 of 2026-12-12).
    pub(crate) generation: u32,
}

/// What Java's `StateInformingSkyFunctionEnvironment` calls before and after a fetch.
// Java: com/google/devtools/build/lib/skyframe/StateInformingSkyFunctionEnvironment.java:169 StateInformingSkyFunctionEnvironment.Informee
pub type Informee<'a> = Box<dyn FnMut() -> Result<(), Interrupted> + Send + 'a>;

/// What a function sees while computing.
// Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:72 SkyFunctionEnvironment
// PORT: skipped, partial reevaluation is not ported (lib.rs): SkyFunctionEnvironment.getLookupHandleForPreviouslyRequestedDeps, SkyFunctionEnvironment.wasNewlyRequestedDepNullForPartialReevaluation
// PORT: skipped, max transitive source versions are not ported (lib.rs); no Bazel function reads them: SkyFunction.getMaxTransitiveSourceVersionToInjectForNonHermeticFunction, SkyFunction.Environment.injectVersionForNonHermeticFunction, SkyFunction.Environment.getMaxTransitiveSourceVersionSoFar, SkyFunctionEnvironment.injectVersionForNonHermeticFunction, SkyFunctionEnvironment.maybeUpdateMaxTransitiveSourceVersion, SkyFunctionEnvironment.getMaxTransitiveSourceVersionSoFar
// PORT: skipped, its one call is `BzlLoadFunction.java:307`, in bzl inlining, which is not ported and is reached at the pin only by tests (`BuildViewTestCase.java:388`); docs/not-ported.md, the two rows of 2026-12-22: SkyFunction.Environment.registerDependencies, SkyFunctionEnvironment.registerDependencies
// PORT: skipped, the parallel evaluator's per-run bookkeeping of a function that is restarted (null markers, done-building checks, the end of a dep group, the newly requested values); here a run's requests register and read their deps directly (`lookup`, `lookup_deferring`), and a function runs again only after a rewound dep (`restart_requested`, with `batch_prefetch` of its earlier deps); Java's restarts are planned in docs/skyframe-restart.md: SkyFunctionEnvironment.checkActive, SkyFunctionEnvironment.setValue, SkyFunctionEnvironment.maybeGetValueFromErrorOrDeps, SkyFunctionEnvironment.getPreviouslyRequestedDepValue, SkyFunctionEnvironment.endDepGroup, SkyFunctionEnvironment.getValueOrNullMarker
// PORT: skipped, (as above): SkyFunctionEnvironment.doneBuilding, SkyFunctionEnvironment.getNewlyRequestedDeps, SkyFunctionEnvironment.addTemporaryDirectDepsTo
// PORT: skipped, (as above; transience and child errors are folded in evaluator.rs when the node completes): SkyFunctionEnvironment.isAnyDirectDepErrorTransitivelyTransient, SkyFunctionEnvironment.isAnyNewlyRequestedDepErrorTransitivelyTransient, SkyFunctionEnvironment.getChildErrorInfos, SkyFunctionEnvironment.ensurePreviouslyRequestedDepsFetched, SkyFunctionEnvironment.toString
// PORT: skipped, (as above): SkyFunctionEnvironment.UndonePreviouslyRequestedDeps.getDepKeys, SkyFunctionEnvironment.SkipsBatchPrefetch.<init>, SkyFunctionEnvironment.SkipsBatchPrefetch.batchPrefetch, SkyFunctionEnvironment.SkipsBatchPrefetch.getPreviouslyRequestedDepValue, SkyFunctionEnvironment.SkipsBatchPrefetch.lookupRequestedDep, SkyFunctionEnvironment.SkipsBatchPrefetch.processDepEntry, SkyFunctionEnvironment.SkipsBatchPrefetch.ensurePreviouslyRequestedDepsFetched, SkyFunctionEnvironment.SkipsBatchPrefetch.wasNewlyRequestedDepNullForPartialReevaluation
// PORT: skipped, used only by BzlLoadFunction's inlining, never enabled at the pin (bzl_load.rs): RecordingSkyFunctionEnvironment.<init>, RecordingSkyFunctionEnvironment.recordDep, RecordingSkyFunctionEnvironment.recordDeps, RecordingSkyFunctionEnvironment.noteException, RecordingSkyFunctionEnvironment.getDelegate, RecordingSkyFunctionEnvironment.getValue, RecordingSkyFunctionEnvironment.getValueOrThrow
// PORT: skipped, (as above): RecordingSkyFunctionEnvironment.valuesMissing, RecordingSkyFunctionEnvironment.getValuesAndExceptions, RecordingSkyFunctionEnvironment.getListener, RecordingSkyFunctionEnvironment.inErrorBubbling, RecordingSkyFunctionEnvironment.getTemporaryDirectDeps, RecordingSkyFunctionEnvironment.injectVersionForNonHermeticFunction, RecordingSkyFunctionEnvironment.registerDependencies
// PORT: skipped, (as above): RecordingSkyFunctionEnvironment.dependOnFuture, RecordingSkyFunctionEnvironment.getLookupHandleForPreviouslyRequestedDeps, RecordingSkyFunctionEnvironment.getState, RecordingSkyFunctionEnvironment.getMaxTransitiveSourceVersionSoFar
// PORT: skipped, GlobsFunction wraps its environment so that concurrent state machines can share it; here the drivers of the GLOBS state machines run one after the other on the function's thread and use the environment directly (blaze_sky_loading globs.rs): ConcurrentSkyFunctionEnvironment.<init>, ConcurrentSkyFunctionEnvironment.getValue, ConcurrentSkyFunctionEnvironment.getValueOrThrow, ConcurrentSkyFunctionEnvironment.getValuesAndExceptions, ConcurrentSkyFunctionEnvironment.getLookupHandleForPreviouslyRequestedDeps, ConcurrentSkyFunctionEnvironment.getOrThrow, ConcurrentSkyFunctionEnvironment.queryDep
// PORT: skipped, repository rules and module extensions run on the function's thread and block in get_value instead of on a worker thread with a restartable environment (blaze_repo_rules env_handle.rs): WorkerSkyFunctionEnvironment.<init>, WorkerSkyFunctionEnvironment.valuesMissing, WorkerSkyFunctionEnvironment.getValuesAndExceptions, WorkerSkyFunctionEnvironment.getOrThrow, WorkerSkyFunctionEnvironment.queryDep, WorkerSkyFunctionEnvironment.getValue, WorkerSkyFunctionEnvironment.getValueOrThrow
// PORT: skipped, (as above): WorkerSkyFunctionEnvironment.getListener, WorkerSkyFunctionEnvironment.post, WorkerSkyFunctionEnvironment.registerDependencies, WorkerSkyFunctionEnvironment.inErrorBubbling, WorkerSkyFunctionEnvironment.dependOnFuture, WorkerSkyFunctionEnvironment.getLookupHandleForPreviouslyRequestedDeps, WorkerSkyFunctionEnvironment.getState, WorkerSkyFunctionEnvironment.getMaxTransitiveSourceVersionSoFar
// PORT: skipped, (as above): WorkerSkyKeyComputeState.WorkerCallable.call, WorkerSkyKeyComputeState.startOrContinueWork, WorkerSkyKeyComputeState.getOrStartWorker, WorkerSkyKeyComputeState.signalForFreshEnv, WorkerSkyKeyComputeState.close
// PORT: skipped, the parallel evaluator's view of a function's deps for its graph; getTemporaryDirectDeps returns the GroupedDeps: DepsReport.<init>, DepsReport.hasInformation, DepsReport.size, DepsReport.isEmpty, DepsReport.iterator, DepsReport.throwUnsupported, DepsReport.contains, DepsReport.toArray, DepsReport.add, DepsReport.remove
// PORT: skipped, (as above): DepsReport.containsAll, DepsReport.addAll, DepsReport.removeAll, DepsReport.retainAll, DepsReport.clear, DepsReport.toString, DepsReport.Builder.<init>, DepsReport.Builder.add, DepsReport.Builder.build, DepsReport.Builder.toString
pub struct Environment<'a> {
    run: &'a Run<'a>,
    key: &'a SkyKey,
    node: &'a Arc<Node>,
    st: EnvState,
    values_missing: Arc<AtomicBool>,
    listener: EnvListener<'a>,
    /// This is not `None` only during error bubbling. When it is not `None`, values in this map
    /// are used over values from the graph for keys present in this map.
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:110 bubbleErrorInfo
    bubble_error_info: Option<&'a BubbleErrorInfo>,
    /// Java: `previouslyRequestedDeps`: the deps of the groups the node registered before the
    /// function ran (a dirty node's checked groups), or, during error bubbling, the deps the
    /// node declared during normal evaluation.
    previously_requested_deps: GroupedDeps,
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:112 encounteredErrorDuringBubbling
    encountered_error_during_bubbling: bool,
    /// The futures the function depended on and did not wait for to their end
    /// ([`Environment::depend_on_future`]): pending ones during error bubbling, and in normal
    /// evaluation one that completed after the evaluation failed or its visitor blocked new
    /// actions; `None` until the first.
    // Java: com/google/devtools/build/skyframe/AbstractSkyFunctionEnvironment.java:29 externalDeps
    external_deps: Option<Vec<Arc<dyn ListenableFuture>>>,
    /// See [`Environment::set_fetch_informees`].
    pre_fetch: Option<Informee<'a>>,
    post_fetch: Option<Informee<'a>>,
    /// The node's function runs in the restartable mode
    /// ([`crate::EvaluatorBuilder::restartable`]): a request only reads the graph.
    restartable: bool,
}

impl<'a> Environment<'a> {
    fn new(
        run: &'a Run<'a>,
        key: &'a SkyKey,
        node: &'a Arc<Node>,
        function: &'a dyn SkyFunction,
        previously_requested_deps: GroupedDeps,
        old_deps: IndexSet<SkyKey>,
        bubble_error_info: Option<&'a BubbleErrorInfo>,
    ) -> Self {
        Environment {
            run,
            key,
            node,
            st: EnvState {
                deps: GroupedDeps::new(),
                requested: Arc::new(Mutex::new(HashMap::new())),
                pending: vec![],
                pending_group_sizes: vec![],
                old_deps,
                child_error_infos: vec![],
                dep_error: None,
                aborted_dep: false,
                in_cycle_dep: false,
                interrupted_dep: false,
                deferred: vec![],
                new_deps: vec![],
                new_dep_group_sizes: vec![],
            },
            values_missing: Arc::new(AtomicBool::new(false)),
            listener: EnvListener {
                run,
                key,
                function,
                events_to_report: Mutex::new(vec![]),
                suppress_progress_events: AtomicBool::new(false),
            },
            bubble_error_info,
            previously_requested_deps,
            encountered_error_during_bubbling: false,
            external_deps: None,
            pre_fetch: None,
            post_fetch: None,
            restartable: false,
        }
    }

    /// The environment of a node's function in normal evaluation. The previously requested
    /// deps (a dirty node's checked groups, or the deps of a run discarded because one of them
    /// was rewound) must be done: their values are read now (Java: `batchPrefetch`).
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:168 SkyFunctionEnvironment.create
    pub(crate) fn create(
        run: &'a Run<'a>,
        key: &'a SkyKey,
        node: &'a Arc<Node>,
        function: &'a dyn SkyFunction,
        previously_requested_deps: GroupedDeps,
        old_deps: IndexSet<SkyKey>,
    ) -> Result<Self, UndonePreviouslyRequestedDeps> {
        let mut env = Environment::new(
            run,
            key,
            node,
            function,
            previously_requested_deps,
            old_deps,
            None,
        );
        env.restartable = run.ev.is_restartable(key);
        env.batch_prefetch()?;
        // The deps this run requests follow the previously requested ones.
        env.st.deps = env.previously_requested_deps.clone();
        Ok(env)
    }

    /// The environment a node on the error-bubbling path is re-run with: dependency requests
    /// compute nothing. A dep is the error built for it during bubbling, or what is done in the
    /// graph, or missing.
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:192 SkyFunctionEnvironment.createForError
    pub(crate) fn create_for_error(
        run: &'a Run<'a>,
        key: &'a SkyKey,
        node: &'a Arc<Node>,
        function: &'a dyn SkyFunction,
        previously_requested_deps: GroupedDeps,
        bubble_error_info: &'a BubbleErrorInfo,
    ) -> Self {
        Environment::new(
            run,
            key,
            node,
            function,
            previously_requested_deps,
            IndexSet::new(),
            Some(bubble_error_info),
        )
    }

    /// Reads the values of the previously requested deps.
    ///
    /// A previously requested dep may have transitioned from done to dirty (rewound) between
    /// when it was read during a previous attempt to build this node and now; then the node is
    /// reset (`Err`).
    ///
    /// A previously requested dep missing from the graph (a node `--heuristically_drop_nodes`
    /// dropped) is reported to the receiver as `ALREADY_DECLARED_CHILD_MISSING`, as Java does.
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:234 SkyFunctionEnvironment.batchPrefetch
    fn batch_prefetch(&self) -> Result<(), UndonePreviouslyRequestedDeps> {
        if self.previously_requested_deps.is_empty() {
            return Ok(());
        }
        // getBatch(skyKey, Reason.PREFETCH, keysToPrefetch): Java's notifying graph of tests tells
        // its listener GET_BATCH for every key (the in-memory graph's prefetchDeps excludes none).
        // Java: src/test/java/com/google/devtools/build/skyframe/NotifyingHelper.java:106 NotifyingHelper.NotifyingProcessableGraph.getBatch
        if self.run.ev.graph.listeners_for_testing.is_installed() {
            for dep_key in self
                .previously_requested_deps
                .get_all_elements_as_iterable()
            {
                self.run.ev.graph.listeners_for_testing.notify(
                    dep_key,
                    crate::graph_listener::EventType::GetBatch,
                    crate::graph_listener::Order::Before,
                    crate::graph_listener::Context::Reason(crate::graph_listener::Reason::Prefetch),
                );
            }
        }
        let mut requested = self.st.requested.lock();
        let mut missing_requested_deps: Vec<SkyKey> = vec![];
        for dep_key in self
            .previously_requested_deps
            .get_all_elements_as_iterable()
        {
            let Some(node) = self.run.ev.node(dep_key) else {
                missing_requested_deps.push(dep_key.clone());
                continue;
            };
            let Some(snapshot) = node.snapshot() else {
                // A previously requested dep may have transitioned from done to dirty between
                // when the node was read during a previous attempt to build this node and now.
                // Notify the graph inconsistency receiver so that we can crash if that's
                // unexpected.
                self.run
                    .ev
                    .graph_inconsistency_receiver()
                    .note_inconsistency_and_maybe_throw(
                        self.key,
                        Some(std::slice::from_ref(dep_key)),
                        Inconsistency::BuildingParentFoundUndoneChild,
                    );
                return Err(UndonePreviouslyRequestedDeps(vec![dep_key.clone()]));
            };
            requested.insert(dep_key.clone(), snapshot);
        }
        if !missing_requested_deps.is_empty() {
            // Notify `GraphInconsistencyReceiver` when there are some dependencies missing from
            // the graph to check whether this is expected.
            self.run
                .ev
                .graph_inconsistency_receiver()
                .note_inconsistency_and_maybe_throw(
                    self.key,
                    Some(&missing_requested_deps),
                    Inconsistency::AlreadyDeclaredChildMissing,
                );
            return Err(UndonePreviouslyRequestedDeps(missing_requested_deps));
        }
        check_state!(
            !requested.contains_key(&*ERROR_TRANSIENCE_KEY),
            "{:?} cannot have a dep on ErrorTransienceValue during building",
            self.key
        );
        Ok(())
    }

    /// The futures this run depended on and did not wait for to their end (Java's
    /// `externalDeps`): in normal evaluation only those that completed after the evaluation
    /// failed or its visitor blocked new actions (`depend_on_future`).
    // Java: com/google/devtools/build/skyframe/AbstractSkyFunctionEnvironment.java:29 AbstractSkyFunctionEnvironment.externalDeps
    pub(crate) fn external_deps(&self) -> Option<Vec<Arc<dyn ListenableFuture>>> {
        self.external_deps.clone()
    }

    pub(crate) fn into_parts(self) -> (EnvState, bool, EnvListener<'a>) {
        let missing = self.values_missing();
        (self.st, missing, self.listener)
    }

    /// The key being computed.
    pub fn key(&self) -> &SkyKey {
        self.key
    }

    /// The client context set with [`crate::EvaluatorBuilder::client`].
    pub fn client<T: Any + Send + Sync>(&self) -> Option<&T> {
        self.run.ev.client().downcast_ref::<T>()
    }

    /// Returns a reporter for events. Warnings are deduplicated across the evaluator; events that
    /// should be stored for replay (errors, posts with `store_for_replay`) are reported, tagged
    /// with [`SkyFunction::extract_tag`], when the node completes.
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:805 SkyFunctionEnvironment.getListener
    pub fn listener(&self) -> &dyn ExtendedEventHandler {
        &self.listener
    }

    /// From now on, [`Environment::listener`] drops the posts that are not stored for replay
    /// (progress events): the environment becomes Java's `ProgressEventSuppressingEnvironment`,
    /// whose listener is a `ProgressSuppressingEventHandler`.
    ///
    /// PORT: Java wraps the environment (`new ProgressEventSuppressingEnvironment(env)`); a
    /// function here holds `&mut Environment` and switches it.
    // Java: com/google/devtools/build/lib/skyframe/ProgressSuppressingEventHandler.java:33 ProgressSuppressingEventHandler.post
    pub fn suppress_progress_events(&self) {
        self.listener
            .suppress_progress_events
            .store(true, Ordering::SeqCst);
    }

    /// Java: Environment.valuesMissing
    // Java: com/google/devtools/build/skyframe/AbstractSkyFunctionEnvironment.java:101 AbstractSkyFunctionEnvironment.valuesMissing
    ///
    /// A dep requested with [`Environment::lookup_deferring`] that was not done counts as missing
    /// until [`Environment::complete_deferred`]. During error bubbling, a pending future the
    /// function depended on ([`Environment::depend_on_future`]) counts as missing too (Java's
    /// `externalDeps != null`).
    pub fn values_missing(&self) -> bool {
        self.values_missing.load(Ordering::SeqCst)
            || !self.st.deferred.is_empty()
            || self.external_deps.is_some()
    }

    /// Whether the evaluation keeps going past an error of this function's key (`--keep_going`,
    /// or the context's predicate). A function that requested deps with
    /// [`Environment::lookup_deferring`] and throws must, with keep_going, complete them first:
    /// Java does not let a function complete with a thrown error while values are missing, but
    /// waits for them and restarts it (AbstractParallelEvaluator.java:482-487, which reads
    /// `keepGoing(skyKey)`).
    pub fn keep_going(&self) -> bool {
        self.run.keep_going(self.key)
    }

    /// Whether deps requested with [`Environment::lookup_deferring`] wait for
    /// [`Environment::complete_deferred`].
    pub fn has_deferred(&self) -> bool {
        !self.st.deferred.is_empty()
    }

    /// Java: `getDepErrorKey() != null`: without keep_going, a dep this function requested is in
    /// error or in a cycle (set where its value is processed, SkyFunctionEnvironment.java:650-659,
    /// together with values missing). Java's evaluator then fails the evaluation with that
    /// child's error when the function returns null, and never enqueues the deps that were not
    /// done (AbstractParallelEvaluator.java:640). A function with deps deferred
    /// ([`Environment::lookup_deferring`]) returns `None` then without completing them: the
    /// engine takes their registrations back and releases their claims.
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:800 SkyFunctionEnvironment.getDepErrorKey
    pub fn has_dep_error_key(&self) -> bool {
        self.st.dep_error.is_some()
    }

    /// The deps deferred and not completed (for the evaluator's end-of-function rules).
    pub(crate) fn deferred_deps(&self) -> Vec<(SkyKey, Arc<Node>)> {
        self.st
            .deferred
            .iter()
            .map(|d| (d.key.clone(), d.node.clone()))
            .collect()
    }

    /// Whether this function is being re-run by `ParallelEvaluator.bubbleErrorUp`: the
    /// evaluation failed (first error without keep_going, or a catastrophe) and the evaluator
    /// walks up from the failed node to a top-level node, giving each node on the way one chance
    /// to throw a better error. Only then (and with keep_going) does a dependency's exception
    /// reach the function through `get_value_or_throw`; requests compute nothing new.
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:1036 SkyFunctionEnvironment.inErrorBubbling
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:417 SkyFunction.Environment.inErrorBubbling
    pub fn in_error_bubbling(&self) -> bool {
        self.bubble_error_info.is_some()
    }

    /// Returns `Err(Interrupted)` if the evaluation was interrupted or is aborting (Java
    /// interrupts in-flight work when a no-keep-going evaluation fails). Long computations that
    /// do not request dependencies should poll this (Java: `Thread.interrupted()`).
    ///
    /// During error bubbling it returns `Err(Interrupted)` once a dependency in error was
    /// requested: Java sets the thread's interrupt bit there "to try to prevent the calling
    /// SkyFunction from doing anything fancy after this" (`processDepValue`).
    pub fn check_interrupted(&self) -> Result<(), Interrupted> {
        if self.run.ev.interrupt_flag().load(Ordering::SeqCst) {
            return Err(Interrupted);
        }
        let stop = match self.bubble_error_info {
            Some(_) => self.encountered_error_during_bubbling,
            None => self.run.aborting.load(Ordering::SeqCst),
        };
        if stop {
            return Err(Interrupted);
        }
        Ok(())
    }

    /// Whether a restarted evaluation of this node would not start now: the evaluator's
    /// interrupt flag is set, the evaluation is aborting (Java's `preventNewEvaluations`, which
    /// `run.aborting` ports), or the evaluation's visitor blocks new actions (an interrupt, or an
    /// unhandled throwable under FAIL_FAST, the mode of the product's analysis visitor with a
    /// CPU-heavy pool and of its merged analysis-and-execution visitor).
    ///
    /// For a function that waits outside the environment's requests (the shared action's wait,
    /// crates/blaze_sky_exec): where Java's function returns with values missing and its re-run
    /// would be enqueued later, that re-run never starts in these states, so the waiting function
    /// stops waiting instead.
    ///
    /// It reads the evaluation's state only, not the error-bubbling state that
    /// `check_interrupted` reads; it is meant for code that does not run during bubbling.
    ///
    /// PORT: Java has no such method. Its functions do not block for a re-run; the checks are
    /// made where the re-run is enqueued and where its task starts (cites below).
    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:234 NodeEntryVisitor.innerEnqueueEvaluation
    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:179 NodeEntryVisitor.shouldPreventNewEvaluations
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:429 AbstractQueueVisitor.WrappedRunnable.run
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:489 AbstractQueueVisitor.blockNewActions
    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:132 QuiescingExecutorsImpl.getAnalysisExecutor
    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:148 QuiescingExecutorsImpl.getMergedAnalysisAndExecutionExecutor
    pub fn new_evaluations_prevented(&self) -> bool {
        self.run.ev.interrupt_flag().load(Ordering::SeqCst)
            || self.run.aborting.load(Ordering::SeqCst)
            || self.run.visitor_blocks_new_actions()
    }

    /// Java: `SkyFunctionEnvironment.getExceptionLatchForTesting()` is released (it stays
    /// released during error bubbling).
    #[cfg(test)]
    pub(crate) fn exception_latch_released_for_testing(&self) -> bool {
        self.bubble_error_info.is_some() || self.run.exception_latch_released_for_testing()
    }

    fn check_external_interrupt(&self) -> Result<(), Interrupted> {
        if self.run.ev.interrupt_flag().load(Ordering::SeqCst) {
            return Err(Interrupted);
        }
        Ok(())
    }

    /// The deps requested before this run, in request order: a dirty node's groups checked
    /// before the function ran; during error bubbling, the deps the node declared during normal
    /// evaluation.
    ///
    /// PORT: Java's restarts add the deps of earlier runs. There are no restarts here, so in
    /// normal evaluation the deps this (only) run has requested so far follow.
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:811 SkyFunctionEnvironment.getTemporaryDirectDeps
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:366 SkyFunction.Environment.getTemporaryDirectDeps
    pub fn get_temporary_direct_deps(&self) -> &GroupedDeps {
        if self.bubble_error_info.is_some() {
            return &self.previously_requested_deps;
        }
        &self.st.deps
    }

    /// The evaluation's executor, for a function that runs work of its own on the evaluation's
    /// threads (`GlobsFunction` is its one user at the pin, GlobsFunction.java:183). The
    /// evaluation ends once that work is done too: it waits for the executor's quiescence.
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:1141 SkyFunctionEnvironment.getParallelEvaluationExecutor
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:497 SkyFunction.Environment.getParallelEvaluationExecutor
    // PORT: Java's interface default returns null, for environments other than
    // SkyFunctionEnvironment; Blaze has the one environment, so the executor is always there.
    pub fn get_parallel_evaluation_executor(&self) -> Arc<dyn QuiescingExecutor> {
        self.run.get_executor()
    }

    /// The state object of this node's key: the one stored by an earlier call for the key, or
    /// else a new one from `state_supplier`, which is stored. The evaluator drops a key's state
    /// when its function throws, returns a value or a `Reset`, or has to start over because a
    /// dep it had requested is no longer done; it drops every state when error bubbling starts
    /// and when the evaluation's [`UnnecessaryTemporaryStateDropper`] is used. A dropped state is
    /// closed ([`SkyKeyComputeState::close`]).
    ///
    /// PORT: Java hands out the object itself, which the function changes in place; here an
    /// `Arc`, and the state type makes its own fields changeable (a `Mutex`, atomics). The
    /// blocking engine runs a function once in normal evaluation unless it must start over
    /// (stage 0b brings restarts), so a state mostly serves one run, the run that starts over
    /// and error bubbling. A call whose type differs from the stored state's panics, where
    /// Java's unchecked cast fails with a ClassCastException in the caller.
    ///
    /// [`UnnecessaryTemporaryStateDropper`]: crate::UnnecessaryTemporaryStateDropper
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:1110 SkyFunctionEnvironment.getState
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:613 SkyFunction.Environment.getState
    pub fn get_state<T: SkyKeyComputeState>(&self, state_supplier: impl FnOnce() -> T) -> Arc<T> {
        self.run.state_cache.get(self.key, state_supplier)
    }

    /// Makes the function depend on `future`, which completes outside the graph. A future that
    /// is done already is no dependency.
    ///
    /// A caller goes on after this call and returns `Ok(None)` only if
    /// [`Environment::values_missing`] says so, as after a request; it does not return right
    /// after the call. A function that returns `Ok(None)` with nothing missing fails the
    /// evaluation ("Evaluation of SkyKey failed and no dependencies were requested").
    ///
    /// PORT: in normal evaluation the blocking form; restart plan stage 0b brings Java's. In Java
    /// a pending future becomes an external dep of the node: `values_missing()` turns true, the
    /// function returns null and runs again once the future is done
    /// (AbstractParallelEvaluator.java:698-787, NodeEntry.addExternalDep). Here the calling
    /// thread waits for the future, its pool slot given back (`managed_block`), and the function
    /// goes on in the same run with the future done; `values_missing()` is not changed. If the
    /// evaluation is interrupted or aborts meanwhile, the future is cancelled, as Java cancels the
    /// external deps of a run that did not complete (AbstractParallelEvaluator.java:802-806
    /// `cancelExternalDeps`) and the futures of an evaluation that stops while the node waits
    /// (lib/concurrent/AbstractQueueVisitor.java:599-605, :652-658), and the wait ends with
    /// `Interrupted`.
    /// If the future completes after the evaluation failed, or while its visitor blocks new
    /// actions, before the wait sees the stop, the call is Java's: the future is recorded as an
    /// external dep, `values_missing()` turns true and it returns `Ok`; the function then
    /// returns `Ok(None)` and the node stays in flight with its deps and the external dep.
    ///
    /// During error bubbling it is Java's: no wait; the future is recorded as an external dep of
    /// this run and `values_missing()` turns true. Bubbling registers no dep and does not use the
    /// function's return (ParallelEvaluator.java:290 `bubbleErrorUp`), so the future is neither
    /// waited for nor cancelled.
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:433 SkyFunction.Environment.dependOnFuture
    // Java: com/google/devtools/build/skyframe/AbstractSkyFunctionEnvironment.java:105 AbstractSkyFunctionEnvironment.dependOnFuture
    pub fn depend_on_future(
        &mut self,
        future: Arc<dyn ListenableFuture>,
    ) -> Result<(), Interrupted> {
        if future.is_done() {
            return Ok(());
        }
        if self.bubble_error_info.is_some() {
            self.external_deps.get_or_insert_with(Vec::new).push(future);
            return Ok(());
        }
        let done = Arc::new((Mutex::new(false), parking_lot::Condvar::new()));
        {
            let done = done.clone();
            future.add_listener(Box::new(move || {
                *done.0.lock() = true;
                done.1.notify_all();
            }));
        }
        let this = &*self;
        let interrupted = managed_block(false, || {
            let mut is_done = done.0.lock();
            loop {
                if *is_done {
                    return false;
                }
                if this.check_interrupted().is_err() {
                    return true;
                }
                // The interrupt flag is a plain flag (see IN_FLIGHT_INTERRUPT_POLL): polled.
                done.1.wait_for(&mut is_done, IN_FLIGHT_INTERRUPT_POLL);
            }
        });
        if interrupted {
            future.cancel(/* may_interrupt_if_running= */ true);
            return Err(Interrupted);
        }
        // The future completed after the evaluation was interrupted or failed (the loop reads
        // the future first). After an interrupt the wait ends with `Interrupted`, as when the loop
        // sees the interrupt first.
        // Java: com/google/devtools/build/skyframe/AbstractSkyFunctionEnvironment.java:106 AbstractSkyFunctionEnvironment.dependOnFuture
        if self.run.ev.interrupt_flag().load(Ordering::SeqCst) {
            return Err(Interrupted);
        }
        // After a failure, or while the visitor blocks new actions (an unhandled throwable with
        // FAIL_FAST, which the product's analysis visitor with a CPU-heavy pool and its merged
        // analysis-and-execution visitor use, lib/runtime/QuiescingExecutorsImpl.java:132-140,
        // :147-165), this run is Java's first run: Java's `dependOnFuture` does not wait, it
        // records the future as an external dep (`values_missing()` turns true) and the run goes
        // on to its end and returns null. Its re-run, enqueued when the future completes
        // (NodeEntryVisitor.java:161-169), never starts (NodeEntryVisitor.java:234-238;
        // AbstractQueueVisitor.java:429-433, :489-491). So the call returns `Ok` with the future
        // recorded; `resolve` registers the run's deps and the external dep and leaves the node
        // in flight, awaiting its deps (AbstractParallelEvaluator.java:696, :722-724, :762-771,
        // :777), a candidate of error bubbling.
        // PORT: a restartable function keeps the A-4 form (the wait ends with `Interrupted`)
        // until stage 0b-3, which brings external deps to the restartable mode. A future still
        // pending when the loop sees the stop is cancelled and the wait ends with `Interrupted`
        // (above), as the visitor cancels the futures of a stopped evaluation
        // (lib/concurrent/AbstractQueueVisitor.java:599-605, :652-658); Java's run would have
        // returned null before that, which comes with stage 0b-3 as well.
        // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:234 NodeEntryVisitor.innerEnqueueEvaluation
        // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:429 AbstractQueueVisitor.WrappedRunnable.run
        if self.run.aborting.load(Ordering::SeqCst) || self.run.visitor_blocks_new_actions() {
            if self.restartable {
                return Err(Interrupted);
            }
            self.external_deps.get_or_insert_with(Vec::new).push(future);
            return Ok(());
        }
        Ok(())
    }

    /// Java: Environment.getValue. `Ok(None)` means the dependency is unavailable (error, cycle,
    /// abort); the function should then return `Ok(None)`.
    // Java: com/google/devtools/build/skyframe/AbstractSkyFunctionEnvironment.java:31 AbstractSkyFunctionEnvironment.getValue
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:193 SkyFunction.LookupEnvironment.getValue
    pub fn get_value<K: Key>(&mut self, key: K) -> Result<Option<Arc<K::Value>>, Interrupted> {
        Ok(self
            .get_value_dyn(&SkyKey::new(key))?
            .map(downcast_value::<K>))
    }

    /// Untyped `getValue`.
    pub fn get_value_dyn(&mut self, key: &SkyKey) -> Result<Option<SkyValue>, Interrupted> {
        let entry = self.request(key)?;
        Ok(unwrap_or_throw::<()>(
            key,
            &entry,
            &self.run.keep_going_predicate,
            self.in_error_bubbling(),
            &self.values_missing,
            |_| None,
        )
        .unwrap_or(None))
    }

    /// Java: Environment.getValueOrThrow(key, E.class). With keep_going or during error bubbling,
    /// a dependency error whose exception is an `E` is returned as `Ok(Err(e))` and does not
    /// count as missing; other errors give `Ok(Ok(None))`. Without keep_going and outside error
    /// bubbling a dependency in error is always `Ok(Ok(None))` and marks values missing: the
    /// function returns `Ok(None)` and is re-run in error bubbling if it is on the path from the
    /// failed node to a top-level node ([`Environment::in_error_bubbling`]).
    ///
    /// PORT: Java matches subclasses of `E` (`SkyFunctionException.throwIfInstanceOf`); the
    /// downcast here matches the one concrete type `E`. To catch several exception types, or what
    /// is a class hierarchy in Java, use [`Environment::get_value_or_throw_with`].
    // PORT: Java's overloads for one to four exception classes are one generic method here.
    // Java: com/google/devtools/build/skyframe/AbstractSkyFunctionEnvironment.java:37 AbstractSkyFunctionEnvironment.getValueOrThrow
    // Java: com/google/devtools/build/skyframe/AbstractSkyFunctionEnvironment.java:45 AbstractSkyFunctionEnvironment.getValueOrThrow
    // Java: com/google/devtools/build/skyframe/AbstractSkyFunctionEnvironment.java:55 AbstractSkyFunctionEnvironment.getValueOrThrow
    // Java: com/google/devtools/build/skyframe/AbstractSkyFunctionEnvironment.java:70 AbstractSkyFunctionEnvironment.getValueOrThrow
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:216 SkyFunction.LookupEnvironment.getValueOrThrow
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:221 SkyFunction.LookupEnvironment.getValueOrThrow
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:227 SkyFunction.LookupEnvironment.getValueOrThrow
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:236 SkyFunction.LookupEnvironment.getValueOrThrow
    // Java: com/google/devtools/build/skyframe/SkyFunctionException.java:105 SkyFunctionException.throwIfInstanceOf
    pub fn get_value_or_throw<K: Key, E>(
        &mut self,
        key: K,
    ) -> Result<ValueOrThrow<Arc<K::Value>, E>, Interrupted>
    where
        E: std::error::Error + Clone + 'static,
    {
        Ok(self
            .get_value_or_throw_dyn::<E>(&SkyKey::new(key))?
            .map(|v| v.map(downcast_value::<K>)))
    }

    /// Untyped `getValueOrThrow`.
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:536 SkyFunctionEnvironment.getValueOrThrowInternal
    pub fn get_value_or_throw_dyn<E>(
        &mut self,
        key: &SkyKey,
    ) -> Result<ValueOrThrow<SkyValue, E>, Interrupted>
    where
        E: std::error::Error + Clone + 'static,
    {
        let entry = self.request(key)?;
        Ok(unwrap_or_throw(
            key,
            &entry,
            &self.run.keep_going_predicate,
            self.in_error_bubbling(),
            &self.values_missing,
            |e| e.downcast_ref::<E>().cloned(),
        ))
    }

    /// Java: Environment.getValueOrThrow(key, E1.class, E2.class, ...). `catch` inspects the
    /// dependency's exception and returns `Some(t)` for the exception classes the caller asked for
    /// (downcast to several types); only when it returns `None` is the dependency missing.
    pub fn get_value_or_throw_with<K: Key, T>(
        &mut self,
        key: K,
        catch: impl FnOnce(&SkyError) -> Option<T>,
    ) -> Result<ValueOrThrow<Arc<K::Value>, T>, Interrupted> {
        let key = SkyKey::new(key);
        let entry = self.request(&key)?;
        Ok(unwrap_or_throw(
            &key,
            &entry,
            &self.run.keep_going_predicate,
            self.in_error_bubbling(),
            &self.values_missing,
            catch,
        )
        .map(|v| v.map(downcast_value::<K>)))
    }

    /// Requests a batch of deps, computing unstarted ones in parallel. Read the results with
    /// [`SkyframeLookupResult::get`] / [`SkyframeLookupResult::get_or_throw`].
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:560 SkyFunctionEnvironment.getValuesAndExceptions
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:298 SkyFunction.LookupEnvironment.getValuesAndExceptions
    pub fn get_values_and_exceptions(
        &mut self,
        dep_keys: &[SkyKey],
    ) -> Result<SkyframeLookupResult, Interrupted> {
        self.check_external_interrupt()?;
        let mut in_request: HashSet<SkyKey> = HashSet::new();
        let mut missing_keys: Vec<SkyKey> = vec![];
        {
            let requested = self.st.requested.lock();
            for k in dep_keys {
                self.check_not_error_transience(k);
                if !in_request.insert(k.clone()) {
                    continue; // Duplicate key in this request.
                }
                if !requested.contains_key(k) {
                    missing_keys.push(k.clone());
                }
            }
        }
        let entries = self.lookup_or_defer(&missing_keys, false)?;
        {
            let mut requested = self.st.requested.lock();
            for (k, e) in missing_keys.iter().zip(entries) {
                requested.insert(k.clone(), e);
            }
        }
        let mut processed: HashSet<&SkyKey> = HashSet::new();
        for k in dep_keys {
            if !processed.insert(k) {
                continue;
            }
            let entry = self.st.requested.lock()[k].clone();
            self.process_dep_value(k, &entry);
        }
        // Java returns `this`: the result reads every dep the environment has requested.
        Ok(SkyframeLookupResult {
            requested: self.st.requested.clone(),
            keep_going: self.run.keep_going_predicate.clone(),
            in_error_bubbling: self.in_error_bubbling(),
            values_missing: self.values_missing.clone(),
        })
    }

    /// `getValuesAndExceptions` as Java's evaluator answers it: a dep that is not done is not
    /// evaluated. It reads as missing (`get` gives `None`, [`Environment::values_missing`] is
    /// true) and is registered with the node in the request's group, as Java registers the deps
    /// of a run that returns null (`addTemporaryDirectDepsTo`, `enqueueChild`): the node becomes
    /// a reverse dep of it, and a dep that needs scheduling is scheduled (claimed by this thread
    /// and not started; any thread that needs it first evaluates it, see the evaluator's
    /// `take_unstarted_claim`). The function then runs the code Java runs before it returns null
    /// and calls [`Environment::complete_deferred`], which is the restart: the deferred deps are
    /// evaluated (or waited for), and requests read their values.
    ///
    /// A function that used this must complete the deferred deps before it returns a value or
    /// `None`, and, with keep_going ([`Environment::keep_going`]), before it throws; without
    /// keep_going it may throw with deps deferred (Java's error with lookups pending): the
    /// deferred deps are then removed from the node and their unstarted claims released.
    /// During error bubbling nothing is computed and this is
    /// [`Environment::get_values_and_exceptions`].
    ///
    /// PORT: Java's lookups never compute; this engine's [`Environment::get_values_and_exceptions`]
    /// evaluates a dep that is not done during the request. This form is Java's request for the
    /// callers whose code after a missing lookup must run before the dep is evaluated (the
    /// state-machine driver, `Driver.drive`).
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:560 SkyFunctionEnvironment.getValuesAndExceptions
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:693 Evaluate.run
    pub fn lookup_deferring(
        &mut self,
        dep_keys: &[SkyKey],
    ) -> Result<SkyframeLookupResult, Interrupted> {
        if self.bubble_error_info.is_some() {
            return self.get_values_and_exceptions(dep_keys);
        }
        self.check_external_interrupt()?;
        let mut in_request: HashSet<SkyKey> = HashSet::new();
        let mut missing_keys: Vec<SkyKey> = vec![];
        {
            let requested = self.st.requested.lock();
            for k in dep_keys {
                self.check_not_error_transience(k);
                if !in_request.insert(k.clone()) {
                    continue; // Duplicate key in this request.
                }
                if !requested.contains_key(k) {
                    missing_keys.push(k.clone());
                }
            }
        }
        let entries = self.lookup_or_defer(&missing_keys, true)?;
        {
            let mut requested = self.st.requested.lock();
            for (k, e) in missing_keys.iter().zip(entries) {
                requested.insert(k.clone(), e);
            }
        }
        let mut processed: HashSet<&SkyKey> = HashSet::new();
        for k in dep_keys {
            if !processed.insert(k) {
                continue;
            }
            let entry = self.st.requested.lock()[k].clone();
            self.process_dep_value(k, &entry);
        }
        Ok(SkyframeLookupResult {
            requested: self.st.requested.clone(),
            keep_going: self.run.keep_going_predicate.clone(),
            in_error_bubbling: self.in_error_bubbling(),
            values_missing: self.values_missing.clone(),
        })
    }

    /// The restart of a function that requested deps with [`Environment::lookup_deferring`]:
    /// evaluates the deferred deps (or waits for them), in parallel as a request does, and makes
    /// their values what requests and earlier [`SkyframeLookupResult`]s read. Their group was
    /// recorded when they were requested; nothing is grouped again (Java's restarted function
    /// reads them as previously requested deps). Values missing is then what Java's restarted
    /// run sees: a deferred dep in a cycle, or in error without keep_going, is missing.
    ///
    /// A deferred dep that finished and was rewound before this call has nothing evaluating it:
    /// it stays missing, and the node's function runs again (Java: the dep's signal re-enqueues
    /// the node, whose previously requested dep is then not done, AbstractParallelEvaluator.java
    /// :796).
    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:749 Evaluate.run
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:234 SkyFunctionEnvironment.batchPrefetch
    pub fn complete_deferred(&mut self) -> Result<(), Interrupted> {
        if self.st.deferred.is_empty() {
            return Ok(());
        }
        self.check_external_interrupt()?;
        // The informee runs before the deferred deps leave the list: if it fails, they are still
        // the function's, and the end-of-function rules release their claims (review D-2).
        let blocks = self.st.deferred.iter().any(|d| !d.node.is_done());
        if blocks && let Some(pre_fetch) = &mut self.pre_fetch {
            pre_fetch()?;
        }
        let deferred = std::mem::take(&mut self.st.deferred);
        let entries = {
            let requester = Requester {
                key: self.key,
                node: self.node,
                old_deps: &self.st.old_deps,
            };
            self.run.eval_registered_deps(&deferred, &requester)
        };
        for (d, r) in deferred.iter().zip(entries) {
            // A dep rewound since it was requested reads as `DoneKind::Rewound`, which
            // `process_dep_value` counts as missing: see above.
            let entry = self.run.entry_seen_in_normal_evaluation(r);
            self.st
                .requested
                .lock()
                .insert(d.key.clone(), entry.clone());
            self.process_dep_value(&d.key, &entry);
        }
        if blocks && let Some(post_fetch) = &mut self.post_fetch {
            post_fetch()?;
        }
        Ok(())
    }

    /// Sets what runs before and after a request of this function blocks: a request that
    /// evaluates a dep that is not done or waits for it ([`Environment::get_values_and_exceptions`],
    /// `get_value` and the other requests), and [`Environment::complete_deferred`]. A request
    /// that finds its deps done calls neither.
    ///
    /// PORT: Java's `ConfiguredTargetFunction` wraps the environment in a
    /// `StateInformingSkyFunctionEnvironment` that releases the CPU-bound semaphore before every
    /// fetch and acquires it again after; Bazel turns that off
    /// (`shouldUnblockCpuWorkWhenFetchingDeps` is false, SequencedSkyframeExecutor.java:197)
    /// because a Java request never blocks: the semaphore is released when the function returns
    /// null and acquired when it runs again. A request here blocks where Java's function would
    /// return null, so the informees run exactly there, which is when Java's function does not
    /// hold the semaphore.
    // Java: com/google/devtools/build/lib/skyframe/StateInformingSkyFunctionEnvironment.java:42 StateInformingSkyFunctionEnvironment.getValue
    pub fn set_fetch_informees(&mut self, pre_fetch: Informee<'a>, post_fetch: Informee<'a>) {
        self.pre_fetch = Some(pre_fetch);
        self.post_fetch = Some(post_fetch);
    }

    /// `evaluator.getExistingEntryAtCurrentlyEvaluatingVersion(key)` from a function that holds
    /// the evaluator, as ActionExecutionFunction does (ActionExecutionFunction.java:1134): the
    /// node of `key` read without adding a dependency of the computing node.
    ///
    /// PORT: Java's function is given the evaluator by SkyframeExecutor (a
    /// `Supplier<MemoizingEvaluator>`); a Blaze function is owned by the evaluator and reaches it
    /// through the environment of its run, which is the evaluator evaluating it.
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:288 AbstractInMemoryMemoizingEvaluator.getExistingEntryAtCurrentlyEvaluatingVersion
    pub fn get_existing_entry_at_currently_evaluating_version(
        &self,
        key: &SkyKey,
    ) -> Option<ExistingEntry> {
        self.run
            .ev
            .get_existing_entry_at_currently_evaluating_version(key)
    }

    /// A result over every dep this environment has requested, without requesting any.
    ///
    /// PORT: Java's `getLookupHandleForPreviouslyRequestedDeps` serves partial reevaluation (not
    /// ported, lib.rs); the state-machine driver reads its pending lookups after a restart
    /// through it, which this gives for the deps already requested.
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:309 SkyFunction.LookupEnvironment.getLookupHandleForPreviouslyRequestedDeps
    pub fn get_lookup_handle_for_previously_requested_deps(&self) -> SkyframeLookupResult {
        SkyframeLookupResult {
            requested: self.st.requested.clone(),
            keep_going: self.run.keep_going_predicate.clone(),
            in_error_bubbling: self.in_error_bubbling(),
            values_missing: self.values_missing.clone(),
        }
    }

    /// `getValueOrThrow(key, ...)` with a caller-supplied `catch` on an untyped key.
    pub fn get_value_or_throw_dyn_with<T>(
        &mut self,
        key: &SkyKey,
        catch: impl FnOnce(&SkyError) -> Option<T>,
    ) -> Result<ValueOrThrow<SkyValue, T>, Interrupted> {
        let entry = self.request(key)?;
        Ok(unwrap_or_throw(
            key,
            &entry,
            &self.run.keep_going_predicate,
            self.in_error_bubbling(),
            &self.values_missing,
            catch,
        ))
    }

    /// `getValuesAndExceptions` followed by `get` on each key, in the order of `keys`.
    pub fn get_values(&mut self, keys: &[SkyKey]) -> Result<Vec<Option<SkyValue>>, Interrupted> {
        let result = self.get_values_and_exceptions(keys)?;
        Ok(keys.iter().map(|k| result.get(k)).collect())
    }

    /// Typed form of [`Environment::get_values`].
    pub fn get_values_typed<K: Key + Clone>(
        &mut self,
        keys: &[K],
    ) -> Result<Vec<Option<Arc<K::Value>>>, Interrupted> {
        let dyn_keys: Vec<SkyKey> = keys.iter().cloned().map(SkyKey::new).collect();
        Ok(self
            .get_values(&dyn_keys)?
            .into_iter()
            .map(|v| v.map(downcast_value::<K>))
            .collect())
    }

    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:494 SkyFunctionEnvironment.lookupRequestedDep
    fn check_not_error_transience(&self, dep_key: &SkyKey) {
        check_argument!(
            *dep_key != *ERROR_TRANSIENCE_KEY,
            "Error transience key cannot be in requested deps of {:?}",
            self.key
        );
    }

    /// Fetches deps this environment has not requested before, as one group.
    ///
    /// Normal evaluation: a done dep is read (Java's `graph.get` + `getValueMaybeWithMetadata`)
    /// and registered with the node later; a dep that is not done is evaluated (or waited for),
    /// which is what Java's restarts achieve. Error bubbling: nothing is computed. A dep is its
    /// entry in `bubbleErrorInfo`, else its done value in the graph, else missing (`NULL_MARKER`).
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:494 SkyFunctionEnvironment.lookupRequestedDep
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:601 SkyFunctionEnvironment.processDepEntry
    ///
    /// With `defer` (see [`Environment::lookup_deferring`]), a dep that is not done is registered
    /// with the node but not evaluated, and reads as [`DoneKind::Pending`].
    fn lookup_or_defer(
        &mut self,
        keys: &[SkyKey],
        defer: bool,
    ) -> Result<Vec<Arc<DoneEntry>>, Interrupted> {
        if let Some(bubble_error_info) = self.bubble_error_info {
            self.st.deps.append_group(keys.to_vec());
            return Ok(keys
                .iter()
                .map(|k| {
                    bubble_error_info
                        .get(k)
                        .cloned()
                        .or_else(|| self.run.ev.committed_entry(k))
                        .unwrap_or_else(|| Arc::new(DoneEntry::undone(DoneKind::Aborted)))
                })
                .collect());
        }
        if keys.is_empty() {
            return Ok(vec![]);
        }
        if self.restartable {
            return Ok(self.lookup_restartable(keys));
        }
        let mut entries: Vec<Option<Arc<DoneEntry>>> = Vec::with_capacity(keys.len());
        let mut nodes: Vec<Arc<Node>> = Vec::with_capacity(keys.len());
        let mut canonical_keys: Vec<SkyKey> = Vec::with_capacity(keys.len());
        let mut undone: Vec<usize> = vec![];
        for (i, k) in keys.iter().enumerate() {
            match self.run.ev.graph.get_if_present_canonical(k) {
                Some((canon_key, node)) => {
                    let snapshot = node.snapshot();
                    if snapshot.is_none() {
                        undone.push(i);
                    }
                    entries.push(snapshot);
                    canonical_keys.push(canon_key);
                    nodes.push(node);
                }
                None => {
                    // A dep of the last build that the function requests again is already
                    // declared and must be present. Java finds it missing when it commits the
                    // node (the lookup gives null, the function returns null); here it fails
                    // at the request, with the same text, before the missing dep is computed.
                    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:1022 Evaluate.run
                    check_state!(
                        !self.st.old_deps.contains(k),
                        "Missing already declared dep {:?} (parent={:?})",
                        k,
                        self.key
                    );
                    undone.push(i);
                    entries.push(None);
                    let (canon_key, node) = self.run.ev.graph.create_if_absent_canonical(k);
                    canonical_keys.push(canon_key);
                    nodes.push(node);
                }
            }
        }
        self.st.deps.append_group(canonical_keys.clone());
        if undone.is_empty() {
            self.st.pending_group_sizes.push(canonical_keys.len());
            self.st.pending.extend(
                canonical_keys
                    .into_iter()
                    .zip(nodes)
                    .map(|(key, node)| PendingDep { key, node }),
            );
            return Ok(entries.into_iter().map(|e| e.expect("done")).collect());
        }
        // A dep is not done. Java's function gets null for it and returns null, and the deps it
        // requested are registered (`addTemporaryDirectDepsTo`, `enqueueChild`): the earlier
        // ones, and the done ones of this group, now; the others when they are evaluated.
        let requester = Requester {
            key: self.key,
            node: self.node,
            old_deps: &self.st.old_deps,
        };
        self.run.register_pending_deps(
            &requester,
            &mut self.st.pending,
            &mut self.st.pending_group_sizes,
            crate::evaluator::DepRegistration::ReturnedNull,
        );
        {
            let mut state = self.node.lock();
            state
                .entry
                .add_temporary_direct_dep_group(canonical_keys.clone());
        }
        let mut done_in_group: Vec<PendingDep> = vec![];
        for (i, k) in canonical_keys.iter().enumerate() {
            if entries[i].is_some() {
                done_in_group.push(PendingDep {
                    key: k.clone(),
                    node: nodes[i].clone(),
                });
            }
        }
        self.run.register_done_deps(
            &requester,
            &done_in_group,
            crate::evaluator::DepRegistration::ReturnedNull,
        );
        // A blocking function's deferring lookup with a restartable dep among the undone ones is
        // the blocking request of state 1 (restart plan r9 section 6, state 8): none of the
        // call's undone deps is deferred; all are handed out in the call's order and waited for
        // by one park (`eval_keys`), as Java's function gets null for each, returns, and the
        // evaluator enqueues them in that order (`enqueueChild`).
        // PORT: blocking engine (deleted in stage 7). The plan deferred the blocking deps of
        // such a call and parked on the restartable ones alone, which ran the restartable deps
        // first (review (b) of 2026-12-22).
        let defers = defer
            && !undone
                .iter()
                .any(|&i| self.run.ev.is_restartable(&canonical_keys[i]));
        if defers {
            // Java: the function got null for these and its run ends when it returns; the
            // evaluator then registers the node with them and enqueues them (`enqueueChild`).
            let undone_deps: Vec<PendingDep> = undone
                .iter()
                .map(|&i| PendingDep {
                    key: canonical_keys[i].clone(),
                    node: nodes[i].clone(),
                })
                .collect();
            let registrations = self.run.register_deferred_deps(&requester, &undone_deps);
            for (dep, (registered_done, generation)) in undone_deps.into_iter().zip(registrations) {
                self.st.deferred.push(DeferredDep {
                    key: dep.key,
                    node: dep.node,
                    registered_done,
                    generation,
                });
            }
            for &i in &undone {
                entries[i] = Some(PENDING.clone());
            }
            return Ok(entries.into_iter().map(|e| e.expect("filled")).collect());
        }
        let undone_keys: Vec<SkyKey> = undone.iter().map(|&i| canonical_keys[i].clone()).collect();
        if let Some(pre_fetch) = &mut self.pre_fetch {
            pre_fetch()?;
        }
        let requester = Requester {
            key: self.key,
            node: self.node,
            old_deps: &self.st.old_deps,
        };
        let results = self.run.eval_keys(&undone_keys, Some(&requester));
        for (&i, r) in undone.iter().zip(results) {
            let entry = self.run.entry_seen_in_normal_evaluation(r);
            if entry.kind == DoneKind::Rewound {
                // Committed (signalling this node) and rewound before anybody read its outcome:
                // missing (`process_dep_value`), and the node runs again, as Java's signalled
                // node finds the dep undone and restarts (AbstractParallelEvaluator.java:448-449,
                // :795-800; review N-2 of 2026-12-12).
                self.node.lock().set_restart_requested(true);
            }
            entries[i] = Some(entry);
        }
        if let Some(post_fetch) = &mut self.post_fetch {
            post_fetch()?;
        }
        Ok(entries.into_iter().map(|e| e.expect("filled")).collect())
    }

    /// The restartable mode's request of deps this environment has not requested before, as one
    /// group: each is read from the graph, its value or a not-done marker (Java's
    /// `NULL_MARKER`, which reads as missing), and recorded among the run's new deps. Nothing is
    /// created, registered, claimed or evaluated; with `lookup_deferring` too, which is the
    /// plain request in this mode (restart plan, revision 9, section 3.1).
    ///
    /// PORT: the not-done marker is [`DoneKind::Pending`], the deferred deps' marker; values
    /// missing is set here, as Java's `processDepValue` does for `NULL_MARKER`.
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:494 SkyFunctionEnvironment.lookupRequestedDep
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:521 SkyFunctionEnvironment.getValueOrNullMarker
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:602 SkyFunctionEnvironment.processDepEntry
    fn lookup_restartable(&mut self, keys: &[SkyKey]) -> Vec<Arc<DoneEntry>> {
        let mut entries: Vec<Arc<DoneEntry>> = Vec::with_capacity(keys.len());
        let mut group: Vec<SkyKey> = Vec::with_capacity(keys.len());
        for k in keys {
            // Java: graph.get(skyKey, Reason.DEP_REQUESTED, depKey), or getBatch with that
            // reason; the notifying graph of tests reports GET_BATCH for each key
            // (NotifyingHelper.java:84-88, :106-108).
            if self.run.ev.graph.listeners_for_testing.is_installed() {
                self.run.ev.graph.listeners_for_testing.notify(
                    k,
                    crate::graph_listener::EventType::GetBatch,
                    crate::graph_listener::Order::Before,
                    crate::graph_listener::Context::Reason(
                        crate::graph_listener::Reason::DepRequested,
                    ),
                );
            }
            let (key, node, snapshot) = match self.run.ev.graph.get_if_present_canonical(k) {
                Some((canon_key, node)) => {
                    let snapshot = node.snapshot();
                    (canon_key, Some(node), snapshot)
                }
                None => {
                    // As in `lookup_or_defer`: a dep of the last build is declared and present.
                    // Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:1022 Evaluate.run
                    check_state!(
                        !self.st.old_deps.contains(k),
                        "Missing already declared dep {:?} (parent={:?})",
                        k,
                        self.key
                    );
                    (k.clone(), None, None)
                }
            };
            let null_marker = snapshot.is_none();
            if null_marker {
                self.values_missing.store(true, Ordering::SeqCst);
            }
            entries.push(snapshot.unwrap_or_else(|| PENDING.clone()));
            group.push(key.clone());
            self.st.new_deps.push(NewlyRequestedDep {
                key,
                node,
                null_marker,
            });
        }
        self.st.new_dep_group_sizes.push(group.len());
        self.st.deps.append_group(group);
        entries
    }

    /// Java: `lookupRequestedDep` + `processDepEntry`/`processDepValue` for a single key.
    fn request(&mut self, key: &SkyKey) -> Result<Arc<DoneEntry>, Interrupted> {
        self.check_external_interrupt()?;
        self.check_not_error_transience(key);
        let known = self.st.requested.lock().get(key).cloned();
        let entry = match known {
            Some(e) => e,
            None => {
                let e = self
                    .lookup_or_defer(std::slice::from_ref(key), false)?
                    .pop()
                    .expect("one entry per key");
                self.st.requested.lock().insert(key.clone(), e.clone());
                e
            }
        };
        self.process_dep_value(key, &entry);
        Ok(entry)
    }

    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:613 SkyFunctionEnvironment.processDepValue
    fn process_dep_value(&mut self, dep_key: &SkyKey, entry: &DoneEntry) {
        if entry.kind == DoneKind::Pending {
            // Deferred: missing until the restart (`values_missing` counts the deferred deps).
            return;
        }
        if entry.is_undone_view() {
            self.values_missing.store(true, Ordering::SeqCst);
            match entry.kind {
                DoneKind::Aborted => self.st.aborted_dep = true,
                DoneKind::InCycle => self.st.in_cycle_dep = true,
                DoneKind::Interrupted => self.st.interrupted_dep = true,
                DoneKind::Committed | DoneKind::Bubbled | DoneKind::Pending | DoneKind::Rewound => {
                }
            }
            return;
        }
        let Some(error_info) = &entry.error else {
            return;
        };
        if !self
            .st
            .child_error_infos
            .iter()
            .any(|e| Arc::ptr_eq(e, error_info))
        {
            self.st.child_error_infos.push(error_info.clone());
        }
        // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:661 SkyFunctionEnvironment.shouldKeepGoingWhenEvaluatingDep
        let keep_going = self.run.keep_going(dep_key);
        if self.bubble_error_info.is_some() {
            self.encountered_error_during_bubbling = true;
            // Set interrupted status, to try to prevent the calling SkyFunction from doing
            // anything fancy after this. SkyFunctions executed during error bubbling are supposed
            // to (quickly) rethrow errors or return a value/null (but there's currently no way to
            // enforce this).
            // PORT: the "interrupted status" is `encountered_error_during_bubbling`, which
            // `check_interrupted` reads.
        }

        // If we get here, then the dep node is present and also (i) depends on a cycle or (ii)
        // errorful or (iii) both. The remaining question is whether or not to convey to the
        // SkyFunction that the dep node is missing.
        //
        // If the dep node depends on a cycle, then we always want the SkyFunction to act as
        // though the dep is missing (cycles are not supposed to be observable by SkyFunctions),
        // so we always set valuesMissing.
        //
        // If the dep node is errorful and we're in nokeep_going mode and not in error bubbling,
        // then the SkyFunction is not supposed to be able to observe the error and is supposed to
        // act like the dep is missing, so we set valuesMissing. In contrast, if we are in error
        // bubbling, then the SkyFunction is supposed to be able to observe the error (so as to
        // have the chance to produce an enriched error).
        //
        // If the dep node is errorful and we're in keep_going mode, then SkyFunction is supposed
        // to be able to observe the error (say, with a followup SkyframeLookupResult#getOrThrow)
        // so we don't set valuesMissing.
        if !error_info.get_cycle_info().is_empty()
            || (error_info.get_exception().is_some()
                && !keep_going
                && self.bubble_error_info.is_none())
        {
            self.values_missing.store(true, Ordering::SeqCst);
            // We arbitrarily record the first child error if we are about to abort.
            if !keep_going && self.st.dep_error.is_none() {
                self.st.dep_error = Some((dep_key.clone(), error_info.clone()));
            }
        }
    }

    /// `reportEventsAndGetEventsToStore(parentEntry, /*expectDoneDeps=*/ false)` of an
    /// error-bubbling run.
    pub(crate) fn report_events_and_get_events_to_store_for_error(
        &self,
    ) -> NestedSet<StoredReportable> {
        let previously_requested = &self.previously_requested_deps;
        let bubble = self.bubble_error_info;
        let requested = self.st.requested.lock().clone();
        let run = self.run;
        self.listener.report_events_and_get_events_to_store(
            self.node,
            /* expect_done_deps= */ false,
            &|key| {
                if let Some(v) = bubble.and_then(|b| b.get(key)) {
                    return DepValue::Value(v.clone());
                }
                if let Some(v) = requested.get(key) {
                    return dep_value_of(v);
                }
                // Java: previouslyRequestedDepsValues, prefetched when the environment was made
                // (a value or NULL_MARKER).
                if previously_requested.contains(key) {
                    return match run.ev.committed_entry(key) {
                        Some(v) => DepValue::Value(v),
                        None => DepValue::NullMarker,
                    };
                }
                DepValue::Missing
            },
        )
    }
}

/// What `maybeGetValueFromErrorOrDeps` finds for a dep.
pub(crate) enum DepValue {
    /// A value (maybe with metadata).
    Value(Arc<DoneEntry>),
    /// Java's `NULL_MARKER`: the dep was not done when read.
    NullMarker,
    /// Java's `null`: the dep was never requested.
    Missing,
}

pub(crate) fn dep_value_of(entry: &Arc<DoneEntry>) -> DepValue {
    if entry.is_undone_view() {
        DepValue::NullMarker
    } else {
        DepValue::Value(entry.clone())
    }
}

/// Java: `SkyFunctionEnvironment.unwrapOrThrow` + `handleError`. `catch` returns the typed
/// exception when the dep's exception is one the caller asked for.
fn unwrap_or_throw<T>(
    dep_key: &SkyKey,
    entry: &DoneEntry,
    keep_going: &KeepGoing,
    in_error_bubbling: bool,
    values_missing: &AtomicBool,
    catch: impl FnOnce(&SkyError) -> Option<T>,
) -> Result<Option<SkyValue>, T> {
    if entry.kind == DoneKind::Pending {
        // Deferred: missing until the restart (`Environment::values_missing` counts it).
        return Ok(None);
    }
    if entry.is_undone_view() {
        values_missing.store(true, Ordering::SeqCst);
        return Ok(None);
    }
    let Some(error_info) = &entry.error else {
        return Ok(entry.value.clone());
    };
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:767 SkyFunctionEnvironment.handleError
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:661 SkyFunctionEnvironment.shouldKeepGoingWhenEvaluatingDep
    let keep_going = keep_going.test(dep_key);
    if keep_going {
        // In keepGoing mode, returns any computed value to the caller.
        if let Some(v) = &entry.value {
            return Ok(Some(v.clone()));
        }
    }
    match error_info.get_exception() {
        None => {
            // If there's no exception, there must be a cycle.
            check_state!(
                !error_info.get_cycle_info().is_empty(),
                "{:?} {:?}",
                error_info,
                entry
            );
        }
        Some(exception) => {
            // The exception may only propagate in keepGoing mode or during error bubbling.
            if (keep_going || in_error_bubbling)
                && let Some(e) = catch(exception)
            {
                return Err(e);
            }
        }
    }
    values_missing.store(true, Ordering::SeqCst);
    Ok(None)
}

pub(crate) fn downcast_value<K: Key>(v: SkyValue) -> Arc<K::Value> {
    v.downcast::<K::Value>()
        .unwrap_or_else(|_| panic!("value of {:?} has the wrong type", K::FUNCTION))
}

/// The result of [`Environment::get_values_and_exceptions`].
// Java: com/google/devtools/build/skyframe/SkyframeLookupResult.java:30 SkyframeLookupResult
pub struct SkyframeLookupResult {
    /// Every dep the environment has requested (Java: the result is the environment itself, and
    /// `getOrThrow` reads `maybeGetValueFromErrorOrDeps`).
    requested: RequestedDeps,
    keep_going: KeepGoing,
    in_error_bubbling: bool,
    values_missing: Arc<AtomicBool>,
}

impl SkyframeLookupResult {
    /// Returns the value for `key`, or `None` if it is unavailable (which marks values missing).
    // Java: com/google/devtools/build/skyframe/SkyframeLookupResult.java:39 SkyframeLookupResult.get
    pub fn get(&self, key: &SkyKey) -> Option<SkyValue> {
        self.get_or_throw_internal::<()>(key, |_| None)
            .unwrap_or(None)
    }

    /// Typed [`SkyframeLookupResult::get`].
    pub fn get_typed<K: Key + Clone>(&self, key: &K) -> Option<Arc<K::Value>> {
        self.get(&SkyKey::new(key.clone())).map(downcast_value::<K>)
    }

    /// Returns the value for `key`, or `Err(e)` when its exception is an `E` (one concrete type;
    /// see [`Environment::get_value_or_throw`]) and the evaluation is keep_going or in error
    /// bubbling.
    // Java: com/google/devtools/build/skyframe/SkyframeLookupResult.java:59 SkyframeLookupResult.getOrThrow
    pub fn get_or_throw<E>(&self, key: &SkyKey) -> Result<Option<SkyValue>, E>
    where
        E: std::error::Error + Clone + 'static,
    {
        self.get_or_throw_internal(key, |e| e.downcast_ref::<E>().cloned())
    }

    /// Typed [`SkyframeLookupResult::get_or_throw`].
    pub fn get_or_throw_typed<K: Key + Clone, E>(&self, key: &K) -> Result<Option<Arc<K::Value>>, E>
    where
        E: std::error::Error + Clone + 'static,
    {
        Ok(self
            .get_or_throw::<E>(&SkyKey::new(key.clone()))?
            .map(downcast_value::<K>))
    }

    /// Java: SkyframeLookupResult.getOrThrow(key, E1.class, E2.class, ...) with a caller-supplied
    /// `catch` (see [`Environment::get_value_or_throw_with`]).
    pub fn get_or_throw_with<K: Key + Clone, T>(
        &self,
        key: &K,
        catch: impl FnOnce(&SkyError) -> Option<T>,
    ) -> Result<Option<Arc<K::Value>>, T> {
        Ok(self
            .get_or_throw_internal(&SkyKey::new(key.clone()), catch)?
            .map(downcast_value::<K>))
    }

    /// Untyped [`SkyframeLookupResult::get_or_throw_with`], for a batch of keys of several
    /// types (Java `getOrThrow(key, E1.class, E2.class)` on a `SkyKey`).
    pub fn get_or_throw_dyn_with<T>(
        &self,
        key: &SkyKey,
        catch: impl FnOnce(&SkyError) -> Option<T>,
    ) -> Result<Option<SkyValue>, T> {
        self.get_or_throw_internal(key, catch)
    }

    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:667 SkyFunctionEnvironment.getOrThrow
    fn get_or_throw_internal<T>(
        &self,
        key: &SkyKey,
        catch: impl FnOnce(&SkyError) -> Option<T>,
    ) -> Result<Option<SkyValue>, T> {
        // Java: maybeGetValueFromErrorOrDeps(depKey): any dep this environment requested, by
        // this call or by any other `get_value` / `get_values_and_exceptions` call.
        let entry = self.requested.lock().get(key).cloned();
        let Some(entry) = entry else {
            // The key was never requested from this environment. Java:
            // BugReport.sendNonFatalBugReport("Value for %s was missing, this should never
            // happen") and returns null without marking values missing.
            return Ok(None);
        };
        unwrap_or_throw(
            key,
            &entry,
            &self.keep_going,
            self.in_error_bubbling,
            &self.values_missing,
            catch,
        )
    }

    /// Queries a dependency: calls `callback`'s `accept_value` with its value, or offers its
    /// exception to `try_handle_exception`; returns whether the callback took a result. An
    /// unhandled exception, or a value that is not available, marks values missing (a key this
    /// environment never requested returns false without, as Java's bug report path).
    // Java: com/google/devtools/build/skyframe/SkyframeLookupResult.java:93 SkyframeLookupResult.queryDep
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:683 SkyFunctionEnvironment.queryDep
    pub fn query_dep(&self, key: &SkyKey, callback: &mut dyn QueryDepCallback) -> bool {
        match self
            .get_or_throw_internal(key, |e| callback.try_handle_exception(key, e).then_some(()))
        {
            Ok(Some(value)) => {
                callback.accept_value(key, value);
                true
            }
            Ok(None) => false,
            Err(()) => true,
        }
    }
}

/// The callbacks of [`SkyframeLookupResult::query_dep`].
// Java: com/google/devtools/build/skyframe/SkyframeLookupResult.java:102 SkyframeLookupResult.QueryDepCallback
pub trait QueryDepCallback {
    /// Accepts a value.
    // Java: com/google/devtools/build/skyframe/SkyframeLookupResult.java:108 SkyframeLookupResult.QueryDepCallback.acceptValue
    fn accept_value(&mut self, key: &SkyKey, value: SkyValue);

    /// Offers an exception to this query; returns true if it was handled.
    // Java: com/google/devtools/build/skyframe/SkyframeLookupResult.java:116 SkyframeLookupResult.QueryDepCallback.tryHandleException
    fn try_handle_exception(&mut self, _key: &SkyKey, _e: &SkyError) -> bool {
        false
    }
}

/// The environment as an event handler (Java: `SkyFunctionEnvironment implements
/// ExtendedEventHandler`).
pub(crate) struct EnvListener<'a> {
    run: &'a Run<'a>,
    key: &'a SkyKey,
    function: &'a dyn SkyFunction,
    /// Java: `eventsToReport`.
    events_to_report: Mutex<Vec<StoredReportable>>,
    /// See [`Environment::suppress_progress_events`].
    suppress_progress_events: AtomicBool,
}

impl EnvListener<'_> {
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:1020 SkyFunctionEnvironment.getTagFromKey
    fn get_tag_from_key(&self) -> Option<String> {
        self.function.extract_tag(self.key)
    }

    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:829 SkyFunctionEnvironment.reportEvent
    fn report_event(&self, event: StoredReportable) {
        if event.store_for_replay() {
            self.events_to_report.lock().push(event);
        } else {
            let reporter = &*self.run.ctx.event_handler;
            match event {
                StoredReportable::Event(e) => e.report_to(reporter),
                StoredReportable::Post(p) => p.report_to(reporter),
            }
        }
    }

    /// Reports events which were temporarily stored in this environment per the specification
    /// of `SkyFunction.Environment#getListener`. Returns events that should be stored for
    /// potential replay on a future evaluation.
    ///
    /// Called when the node commits, and after its error-bubbling run (`bubbleErrorUp` reports
    /// the events of each function it re-runs). Events of a run in normal evaluation that ends
    /// with missing deps are dropped, as in Java, where only the run that completes reports
    /// them.
    ///
    /// `dep_value` is `maybeGetValueFromErrorOrDeps`.
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:300 SkyFunctionEnvironment.reportEventsAndGetEventsToStore
    pub(crate) fn report_events_and_get_events_to_store(
        &self,
        node: &Node,
        expect_done_deps: bool,
        dep_value: &dyn Fn(&SkyKey) -> DepValue,
    ) -> NestedSet<StoredReportable> {
        let events_to_report = std::mem::take(&mut *self.events_to_report.lock());
        report_events_and_get_events_to_store(
            self.run,
            self.key,
            || self.get_tag_from_key(),
            events_to_report,
            node,
            expect_done_deps,
            dep_value,
        )
    }

    /// [`EnvListener::report_events_and_get_events_to_store`] at a commit in normal evaluation,
    /// where a dep is one the environment requested.
    pub(crate) fn report_events_for_commit(
        &self,
        node: &Node,
        requested: &RequestedDeps,
    ) -> NestedSet<StoredReportable> {
        if !self.run.ev.event_filter().store_events() {
            return self.report_events_and_get_events_to_store(node, true, &|_| DepValue::Missing);
        }
        let requested = requested.lock().clone();
        self.report_events_and_get_events_to_store(node, true, &|key| match requested.get(key) {
            Some(v) => dep_value_of(v),
            None => DepValue::Missing,
        })
    }
}

/// The body of `SkyFunctionEnvironment.reportEventsAndGetEventsToStore`, for an environment
/// (`events_to_report` and the key's tag) and the node's dep values (`dep_value`).
// Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:300 SkyFunctionEnvironment.reportEventsAndGetEventsToStore
pub(crate) fn report_events_and_get_events_to_store(
    run: &Run<'_>,
    sky_key: &SkyKey,
    get_tag_from_key: impl FnOnce() -> Option<String>,
    events_to_report: Vec<StoredReportable>,
    node: &Node,
    expect_done_deps: bool,
    dep_value: &dyn Fn(&SkyKey) -> DepValue,
) -> NestedSet<StoredReportable> {
    let event_filter = run.ev.event_filter();
    if !event_filter.store_events() {
        if !events_to_report.is_empty() {
            let tag = get_tag_from_key();
            let reporter = &*run.ctx.event_handler;
            for event in events_to_report {
                with_tag(event, tag.as_deref()).report_to_handler(reporter);
            }
        }
        return no_events();
    }

    let dep_keys: Vec<SkyKey> = node
        .lock()
        .entry
        .get_temporary_direct_deps()
        .get_all_elements_as_iterable()
        .cloned()
        .collect();
    if events_to_report.is_empty() && dep_keys.is_empty() {
        return no_events();
    }

    let mut event_builder: NestedSetBuilder<StoredReportable> = NestedSetBuilder::stable_order();
    if !events_to_report.is_empty() {
        let tag = get_tag_from_key();
        event_builder.add_all(
            events_to_report
                .into_iter()
                .map(|event| with_tag(event, tag.as_deref())),
        );
    }

    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:355 SkyFunctionEnvironment.addTransitiveEventsFromDepValuesForDoneNode
    for key in dep_keys
        .iter()
        .filter(|dep_key| event_filter.should_propagate(dep_key, sky_key))
    {
        match dep_value(key) {
            DepValue::Missing => {
                if *key == *ERROR_TRANSIENCE_KEY {
                    continue;
                }
                // PORT: registerDependencies (MANUALLY_REGISTERED_MARKER) is not ported: its one
                // call is BzlLoadFunction.java:307, in bzl inlining, which is not ported and is
                // reached at the pin only by tests (BuildViewTestCase.java:388;
                // docs/not-ported.md, the two rows of 2026-12-22). So a declared dep is always a
                // requested one.
                panic!(
                    "IllegalStateException: Missing already declared dep {key:?} (parent={sky_key:?})"
                );
            }
            DepValue::NullMarker => {
                check_state!(!expect_done_deps, "{:?} had not done {:?}", sky_key, key);
            }
            DepValue::Value(value) => {
                event_builder.add_transitive(&value.get_events());
            }
        }
    }

    let events = event_builder.build_interruptibly();
    run.replay_visit(&events);
    events
}

/// Java: `Reportable.withTag(tag)`: an event with the tag; a post is unchanged ("No tag-based
/// filtering").
fn with_tag(event: StoredReportable, tag: Option<&str>) -> StoredReportable {
    match event {
        StoredReportable::Event(e) => StoredReportable::Event(e.with_tag(tag)),
        post => post,
    }
}

impl StoredReportable {
    fn report_to_handler(&self, reporter: &dyn ExtendedEventHandler) {
        crate::evaluator::report_stored(self, reporter);
    }
}

impl EventHandler for EnvListener<'_> {
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:816 SkyFunctionEnvironment.handle
    fn handle(&self, event: &Event) {
        let mut event = event.clone();
        if event.get_kind() == EventKind::Warning {
            event = event.with_tag(self.get_tag_from_key().as_deref());
            if !self.run.ev.emitted_event_state.add_warning(&event) {
                return; // Duplicate warning.
            }
        }
        self.report_event(StoredReportable::Event(event));
    }

    fn as_extended_event_handler(&self) -> Option<&dyn ExtendedEventHandler> {
        Some(self)
    }
}

impl ExtendedEventHandler for EnvListener<'_> {
    // Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:825 SkyFunctionEnvironment.post
    fn post(&self, obj: Arc<dyn Postable>) {
        if self.suppress_progress_events.load(Ordering::SeqCst) && !obj.store_for_replay() {
            return;
        }
        self.report_event(StoredReportable::Post(obj));
    }
}

#[allow(unused_imports)]
use Reportable as _;

/// Thrown during environment construction if previously requested deps are no longer done.
/// See `Environment::batch_prefetch`.
// Java: com/google/devtools/build/skyframe/SkyFunctionEnvironment.java:1146 SkyFunctionEnvironment.UndonePreviouslyRequestedDeps
#[derive(Debug)]
pub(crate) struct UndonePreviouslyRequestedDeps(
    #[allow(dead_code)] // Java's getDepKeys, read by nothing the blocking engine ports
    pub(crate)  Vec<SkyKey>,
);

/// Data a function keeps for its key between calls of its `compute` ([`Environment::get_state`]).
/// `close` runs when the evaluator drops the state; it must be idempotent, and it may run on any
/// thread.
///
/// PORT: Java's interface extends `AutoCloseable`; `close` takes `&self` here, as the evaluator
/// may drop a state while the function still holds it.
// Java: com/google/devtools/build/skyframe/SkyFunction.java:506 SkyFunction.Environment.SkyKeyComputeState
pub trait SkyKeyComputeState: Any + Send + Sync {
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:523 SkyFunction.Environment.SkyKeyComputeState.close
    fn close(&self) {}
}

/// A state that holds one state of each type, for functions that put several independent parts
/// together. Thread-safe.
// Java: com/google/devtools/build/skyframe/SkyFunction.java:533 SkyFunction.Environment.ClassToInstanceMapSkyKeyComputeState
#[derive(Default)]
pub struct ClassToInstanceMapSkyKeyComputeState {
    map: Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
}

impl ClassToInstanceMapSkyKeyComputeState {
    pub fn new() -> Self {
        Self::default()
    }

    /// The stored state of type `T`, or else a new one from `state_supplier`, which is stored.
    ///
    /// PORT: Java names the type by a `Class` argument; here it is the type parameter. The
    /// supplier runs while the map is locked, so one state is made per type, as Java's
    /// `computeIfAbsent` makes one.
    // Java: com/google/devtools/build/skyframe/SkyFunction.java:538 SkyFunction.Environment.ClassToInstanceMapSkyKeyComputeState.getInstance
    pub fn get_instance<T: SkyKeyComputeState>(
        &self,
        state_supplier: impl FnOnce() -> T,
    ) -> Arc<T> {
        let instance = self
            .map
            .lock()
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Arc::new(state_supplier()) as Arc<dyn Any + Send + Sync>)
            .clone();
        instance
            .downcast::<T>()
            .unwrap_or_else(|_| unreachable!("the map is keyed by the type of its values"))
    }
}

impl SkyKeyComputeState for ClassToInstanceMapSkyKeyComputeState {}

/// The compute states of one evaluation, by key. A state that is removed is closed on the
/// removing thread.
// Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:104 AbstractParallelEvaluator.stateCache
#[derive(Default)]
pub(crate) struct StateCache {
    states: Mutex<HashMap<SkyKey, CachedState>>,
}

/// A stored state, as the `Any` that [`StateCache::get`] downcasts and as the state it closes.
struct CachedState {
    any: Arc<dyn Any + Send + Sync>,
    state: Arc<dyn SkyKeyComputeState>,
}

impl StateCache {
    /// Java: `stateCache.get(skyKey, k -> stateSupplier.get())`.
    ///
    /// PORT: the supplier runs while the cache is locked, so two calls for one key make one
    /// state, as Java's cache makes one; a supplier must not call `get_state`.
    pub(crate) fn get<T: SkyKeyComputeState>(
        &self,
        key: &SkyKey,
        supplier: impl FnOnce() -> T,
    ) -> Arc<T> {
        let any = {
            let mut states = self.states.lock();
            match states.get(key) {
                Some(cached) => cached.any.clone(),
                None => {
                    let state = Arc::new(supplier());
                    let any: Arc<dyn Any + Send + Sync> = state.clone();
                    states.insert(
                        key.clone(),
                        CachedState {
                            any: any.clone(),
                            state,
                        },
                    );
                    any
                }
            }
        };
        match any.downcast::<T>() {
            Ok(state) => state,
            Err(_) => panic!(
                "getState for {key:?}: the key's stored state is not a {}",
                std::any::type_name::<T>()
            ),
        }
    }

    /// Java: `stateCache.invalidate(skyKey)`, whose removal listener closes the state.
    pub(crate) fn invalidate(&self, key: &SkyKey) {
        let removed = self.states.lock().remove(key);
        if let Some(removed) = removed {
            removed.state.close();
        }
    }

    /// Java: `stateCache.invalidateAll()`.
    pub(crate) fn invalidate_all(&self) {
        let removed: Vec<CachedState> = self.states.lock().drain().map(|(_, s)| s).collect();
        for removed in removed {
            removed.state.close();
        }
    }
}
