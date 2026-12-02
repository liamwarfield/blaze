//! Port of `SkyframeExecutor.SkyframeProgressReceiver`: the executor's
//! `EvaluationProgressReceiver`, which forwards to the execution progress receiver of the build
//! (`ExecutionProgressReceiver`) once one is set.

use std::sync::Arc;

use blaze_skyframe::{ErrorInfo, EvaluationProgressReceiver, EvaluationState, GroupedDeps};
use blaze_skyframe::{SkyKey, SkyValue};
use parking_lot::RwLock;

/// The executor's progress receiver.
///
/// The build view's progress receiver (`SkyframeBuildView.ActionLookupValueProgressReceiver`,
/// which Java's receiver forwards `dirtied` and `evaluated` to) is folded in: its counts,
/// `someActionLookupValueEvaluated` and `dirtiedActionLookupKeys`. The receiver is created with
/// each command's executor, so the last two start empty in every command, as Java's do after
/// `BuildView.update` (`clearInvalidatedActionLookupKeys`) and the evaluation's `finally`.
///
/// PORT: Java also tells the `SkyKeyStateReceiver` about computations, drops nodes for
/// `--heuristically_drop_nodes` and interns labels; none of those is ported.
/// `ignoreInvalidations` belongs to `--discard_analysis_cache` on a server and is not ported.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3493 SkyframeExecutor.SkyframeProgressReceiver
#[derive(Default)]
pub struct SkyframeProgressReceiver {
    /// This receiver is only needed for execution, so it is null otherwise.
    execution_progress_receiver: RwLock<Option<Arc<dyn EvaluationProgressReceiver>>>,
    /// The counts of `SkyframeBuildView`'s `ActionLookupValueProgressReceiver` (and of the
    /// packages loaded), read when the evaluator works over a graph kept across commands.
    evaluated_counts: parking_lot::Mutex<crate::skyframe_build_view::EvaluatedCounts>,
    /// `SkyframeBuildView.someActionLookupValueEvaluated`: used to see if checks of graph
    /// consistency need to be done after analysis.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:152 SkyframeBuildView.someActionLookupValueEvaluated
    some_action_lookup_value_evaluated: std::sync::atomic::AtomicBool,
    /// `SkyframeBuildView.dirtiedActionLookupKeys`: we keep the set of invalidated action lookup
    /// nodes so that we can know if something has been invalidated after graph pruning has been
    /// executed.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:156 SkyframeBuildView.dirtiedActionLookupKeys
    dirtied_action_lookup_keys: parking_lot::Mutex<std::collections::HashSet<SkyKey>>,
}

impl SkyframeProgressReceiver {
    pub fn new() -> SkyframeProgressReceiver {
        SkyframeProgressReceiver::default()
    }

    /// `executionProgressReceiver = ...` (`SkyframeExecutor.setExecutionProgressReceiver`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1973 SkyframeExecutor.setExecutionProgressReceiver
    pub fn set_execution_progress_receiver(
        &self,
        execution_progress_receiver: Option<Arc<dyn EvaluationProgressReceiver>>,
    ) {
        *self.execution_progress_receiver.write() = execution_progress_receiver;
    }

    fn execution_progress_receiver(&self) -> Option<Arc<dyn EvaluationProgressReceiver>> {
        self.execution_progress_receiver.read().clone()
    }

    /// The counts of the nodes evaluated so far (`SkyframeBuildView.getEvaluatedCounts`).
    pub fn evaluated_counts(&self) -> crate::skyframe_build_view::EvaluatedCounts {
        self.evaluated_counts.lock().clone()
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:152 SkyframeBuildView.someActionLookupValueEvaluated
    pub fn some_action_lookup_value_evaluated(&self) -> bool {
        self.some_action_lookup_value_evaluated
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// `someActionLookupValueEvaluated = false`.
    pub fn clear_some_action_lookup_value_evaluated(&self) {
        self.some_action_lookup_value_evaluated
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// `!dirtiedActionLookupKeys.isEmpty()`.
    pub fn has_dirtied_action_lookup_keys(&self) -> bool {
        !self.dirtied_action_lookup_keys.lock().is_empty()
    }

    /// Clear the invalidated action lookup nodes detected during loading and analysis phases.
    ///
    /// PORT: `starlarkTransitionCache.clear()` has no counterpart (the cache is per command).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1442 SkyframeBuildView.clearInvalidatedActionLookupKeys
    pub fn clear_invalidated_action_lookup_keys(&self) {
        self.dirtied_action_lookup_keys.lock().clear();
    }

    /// `SkyframeBuildView.resetProgressReceiver`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:193 SkyframeBuildView.resetProgressReceiver
    pub fn reset_evaluated_counts(&self) {
        self.evaluated_counts.lock().reset();
    }
}

impl EvaluationProgressReceiver for SkyframeProgressReceiver {
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3505 SkyframeProgressReceiver.dirtied
    fn dirtied(&self, sky_key: &SkyKey, _dirty_type: blaze_skyframe::DirtyType) {
        // PORT: `ignoreInvalidations` (--discard_analysis_cache on a server) is not ported.
        // skyframeBuildView.getProgressReceiver().dirtied(skyKey, dirtyType)
        // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1470 ActionLookupValueProgressReceiver.dirtied
        if crate::skyframe_build_view::is_action_lookup_key(sky_key) {
            // If the value was just dirtied and not deleted, then it may not be truly invalid,
            // since it may later get re-validated. Therefore adding the key to
            // dirtiedConfiguredTargetKeys is provisional--if the key is later evaluated and the
            // value found to be clean, then we remove it from the set.
            self.dirtied_action_lookup_keys
                .lock()
                .insert(sky_key.clone());
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3521 SkyframeProgressReceiver.enqueueing
    fn enqueueing(&self, sky_key: &SkyKey) {
        if let Some(execution_progress_receiver) = self.execution_progress_receiver() {
            execution_progress_receiver.enqueueing(sky_key);
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3546 SkyframeProgressReceiver.evaluated
    fn evaluated(
        &self,
        sky_key: &SkyKey,
        state: EvaluationState,
        new_value: Option<&SkyValue>,
        new_error: Option<&ErrorInfo>,
        direct_deps: Option<&GroupedDeps>,
    ) {
        // skyframeBuildView.getProgressReceiver().evaluated(...)
        // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1481 ActionLookupValueProgressReceiver.evaluated
        if state.version_changed()
            && state.succeeded()
            && let Some(new_value) = new_value
        {
            self.evaluated_counts.lock().accumulate(sky_key, new_value);
        }
        // We tolerate any action lookup keys here, although we only expect configured targets,
        // aspects, and the workspace status value.
        if crate::skyframe_build_view::is_action_lookup_key(sky_key) {
            if !state.version_changed() {
                // ActionLookupValue subclasses don't implement equality, so must have been marked
                // clean.
                self.dirtied_action_lookup_keys.lock().remove(sky_key);
            } else if state.succeeded()
                && let Some(new_value) = new_value
                && crate::skyframe_build_view::evaluated_action_lookup_value(sky_key, new_value)
            {
                // During multithreaded operation, this is only set to true, so no concurrency
                // issues.
                self.some_action_lookup_value_evaluated
                    .store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        if let Some(execution_progress_receiver) = self.execution_progress_receiver() {
            execution_progress_receiver.evaluated(
                sky_key,
                state,
                new_value,
                new_error,
                direct_deps,
            );
        }
    }
}

/// The process's `AnalysisProgressReceiver` as the UI reads it
/// (`ConfigurationPhaseStartedEvent`).
pub struct AnalysisProgressReceiverView(
    pub &'static blaze_sky_analysis::analysis_progress_receiver::AnalysisProgressReceiver,
);

impl blaze_buildtool::runtime::ui_state_tracker::AnalysisProgress for AnalysisProgressReceiverView {
    // Java: com/google/devtools/build/lib/skyframe/AnalysisProgressReceiver.java:67 AnalysisProgressReceiver.getProgressString
    fn get_progress_string(&self) -> String {
        self.0.get_progress_string()
    }
}
