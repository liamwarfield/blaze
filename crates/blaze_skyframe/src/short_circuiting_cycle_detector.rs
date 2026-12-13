//! Port of `ShortCircuitingCycleDetector`.

use crate::environment::{DepValue, report_events_and_get_events_to_store};
use crate::evaluation_result::EvaluationResultBuilder;
use crate::evaluator::{Run, maybe_mark_rebuilding};
use crate::node_entry::{LifecycleState, NodeEntry};
use crate::{CycleInfo, ErrorInfo, FunctionHermeticity, Key, SkyFunctionName, SkyKey};
use blaze_util::check_state;
use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::sync::LazyLock;

/// The key of the dummy cycle every node of a short-circuited cycle check reports.
///
/// PORT: Java's `DUMMY_CYCLE_KEY` is a lambda `SkyKey` of the function `DUMMY_CYCLE_MARKER`,
/// whose `toString` is the JVM's lambda class name; here the key prints as the function's name.
// Java: com/google/devtools/build/skyframe/ShortCircuitingCycleDetector.java:39 ShortCircuitingCycleDetector.DUMMY_CYCLE_MARKER
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct DummyCycleMarker;

impl fmt::Debug for DummyCycleMarker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DUMMY_CYCLE_MARKER")
    }
}

impl Key for DummyCycleMarker {
    type Value = ();
    // Java: com/google/devtools/build/skyframe/ShortCircuitingCycleDetector.java:40 SkyFunctionName.createHermetic("DUMMY_CYCLE_MARKER")
    const FUNCTION: SkyFunctionName = SkyFunctionName("DUMMY_CYCLE_MARKER");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

// Java: com/google/devtools/build/skyframe/ShortCircuitingCycleDetector.java:43 ShortCircuitingCycleDetector.DUMMY_CYCLE_KEY
pub(crate) static DUMMY_CYCLE_KEY: LazyLock<SkyKey> =
    LazyLock::new(|| SkyKey::new(DummyCycleMarker));

// Java: com/google/devtools/build/skyframe/ShortCircuitingCycleDetector.java:46 ShortCircuitingCycleDetector.CYCLE_ERROR_INFO
pub(crate) static CYCLE_ERROR_INFO: LazyLock<ErrorInfo> = LazyLock::new(|| {
    ErrorInfo::from_cycle(CycleInfo::create_cycle_info(
        vec![],
        vec![DUMMY_CYCLE_KEY.clone()],
    ))
});

/// A cycle detector that does not try to actually identify cycles, instead just marking every
/// incomplete but reachable node entry as a cycle node. This is an optimization for consumers of
/// Skyframe evaluations that don't actually need to know what the precise cycles are
/// (`EvaluationContext::detect_cycles` false).
///
/// PORT: Java marks the nodes on a fork-join pool of the evaluation's parallelism; here they are
/// marked one after the other from a work list. Every incomplete node reachable from the bad
/// roots gets the same error, so the order of the visits does not change the result.
// Java: com/google/devtools/build/skyframe/ShortCircuitingCycleDetector.java:38 ShortCircuitingCycleDetector
pub(crate) struct ShortCircuitingCycleDetector;

impl ShortCircuitingCycleDetector {
    // Java: com/google/devtools/build/skyframe/ShortCircuitingCycleDetector.java:61 ShortCircuitingCycleDetector.checkForCycles
    pub(crate) fn check_for_cycles(
        &self,
        bad_roots: &[SkyKey],
        result: &mut EvaluationResultBuilder,
        evaluator_context: &Run<'_>,
    ) {
        // getBatchMap(null, CYCLE_CHECKING, badRoots): the roots present in the graph.
        let roots: Vec<SkyKey> = bad_roots
            .iter()
            .filter(|k| evaluator_context.ev.node(k).is_some())
            .cloned()
            .collect();
        let mut seen_nodes: HashSet<SkyKey> = roots.iter().cloned().collect();
        let mut work: VecDeque<SkyKey> = VecDeque::new();
        for root in roots {
            work.push_back(root.clone());
            result.add_error(root, CYCLE_ERROR_INFO.clone());
        }
        while let Some(key) = work.pop_front() {
            Self::mark_cycle(&key, evaluator_context, &mut seen_nodes, &mut work);
        }
    }

    // Java: com/google/devtools/build/skyframe/ShortCircuitingCycleDetector.java:101 MarkCycle.run
    fn mark_cycle(
        key: &SkyKey,
        ctx: &Run<'_>,
        seen_nodes: &mut HashSet<SkyKey>,
        work: &mut VecDeque<SkyKey>,
    ) {
        let node = ctx.ev.node(key).expect("present when enqueued");
        let (deps, old_deps) = {
            let mut state = node.lock();
            let mut dirty_deps: Vec<SkyKey> = vec![];
            while state.entry.has_unsignaled_deps() {
                state.entry.signal_dep(ctx.graph_version, None);
            }
            if state.entry.is_dirty()
                && state.entry.get_lifecycle_state() == LifecycleState::CheckDependencies
            {
                // The entry was checking dependencies, but had no dependencies outstanding
                // (otherwise the signaling loop above would have put it into the
                // NEEDS_REBUILDING state). The only reason it didn't get another chance to build
                // must have been that we were in a nokeep_going build. Tolerate that situation,
                // even though it currently only occurs in tests.
                // Tell entry we're about to check some of its deps so it lets us build it.
                dirty_deps = state.entry.get_next_dirty_direct_deps();
                state
                    .entry
                    .add_temporary_direct_dep_group(dirty_deps.clone());
                for dep in &dirty_deps {
                    state.entry.signal_dep(ctx.graph_version, Some(dep));
                }
                check_state!(
                    !state.entry.has_unsignaled_deps(),
                    "Entry has unsignaled deps: {:?} {:?}",
                    state.entry,
                    dirty_deps
                );
                check_state!(
                    state.entry.get_lifecycle_state() == LifecycleState::NeedsRebuilding,
                    "Not NEEDS_REBUILDING: {:?}",
                    state.entry
                );
            }
            let mut deps: Vec<SkyKey> = dirty_deps;
            deps.extend(
                state
                    .entry
                    .get_temporary_direct_deps()
                    .get_all_elements_as_iterable()
                    .cloned(),
            );
            maybe_mark_rebuilding(&mut state.entry);
            let old_deps = state.entry.get_all_remaining_dirty_direct_deps();
            (deps, old_deps)
        };
        // getBatchMap(key, CYCLE_CHECKING, deps): the deps present in the graph.
        for dep in deps {
            let Some(dep_node) = ctx.ev.node(&dep) else {
                continue;
            };
            if !dep_node.lock().entry.is_done() && seen_nodes.insert(dep.clone()) {
                work.push_back(dep);
            }
        }
        // SkyFunctionEnvironment.createForError(key, entry.getTemporaryDirectDeps(),
        // bubbleErrorInfo = {}, entry.getAllRemainingDirtyDirectDeps(), evaluatorContext);
        // env.setError(entry, CYCLE_ERROR_INFO).
        let error_info: ErrorInfo = CYCLE_ERROR_INFO.clone();
        ctx.set_error(key, &node, &error_info, &old_deps);
        // The function never ran: no event to report; the deps' events are collected, a dep
        // that is not done reads as missing.
        let events = report_events_and_get_events_to_store(
            ctx,
            key,
            || None,
            vec![],
            &node,
            /* expect_done_deps= */ false,
            &|dep| match ctx.ev.committed_entry(dep) {
                Some(v) => DepValue::Value(v),
                None => DepValue::NullMarker,
            },
        );
        // We aren't committing cycles in graph order (in fact we visit parents before
        // children), so it's completely possible that one of our not-yet-visited children is
        // not done because it too transitively depends on a cycle.
        let (_unused_reverse_deps, snapshot) =
            ctx.commit_and_get_parents(key, &node, None, Some(error_info), &[], events, &old_deps);
        node.publish_outcome(snapshot);
    }
}
