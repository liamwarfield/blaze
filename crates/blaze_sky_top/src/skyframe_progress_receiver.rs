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
/// which Java's receiver forwards `dirtied` and `evaluated` to) is folded in: its counts, and
/// through [`ActionLookupValueProgressState`] the build view's `someActionLookupValueEvaluated`
/// and `dirtiedActionLookupKeys`. The receiver is created with each executor (Blaze makes one or
/// more per command); the state is the server's (every executor of every command gets the same
/// one, so the `dirtied` of a command's sync and the `evaluated` of a `query` or `cquery` reach
/// the next build's decision, as in Java), or the executor's own without a server.
///
/// PORT: Java also tells the `SkyKeyStateReceiver` about computations, drops nodes for
/// `--heuristically_drop_nodes` and interns labels; none of those is ported.
/// `ignoreInvalidations` is set only by `dropConfiguredTargetsNow`, around the empty evaluation
/// that applies the analysis-cache delete (SequencedSkyframeExecutor.java:741 and :756); Blaze
/// keeps it with the server's [`ActionLookupValueProgressState`] (see the field).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3493 SkyframeExecutor.SkyframeProgressReceiver
// Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:243 SequencedSkyframeExecutor.newSkyframeProgressReceiver
// Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:249 SequencedSkyframeExecutor.SequencedSkyframeProgressReceiver
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1171 SkyframeExecutor.newSkyframeProgressReceiver
pub struct SkyframeProgressReceiver {
    /// This receiver is only needed for execution, so it is null otherwise.
    execution_progress_receiver: RwLock<Option<Arc<dyn EvaluationProgressReceiver>>>,
    /// The counts of `SkyframeBuildView`'s `ActionLookupValueProgressReceiver` (and of the
    /// packages loaded), read when the evaluator works over a graph kept across commands.
    evaluated_counts: parking_lot::Mutex<crate::skyframe_build_view::EvaluatedCounts>,
    /// The build view's conflict-check inputs (see the type).
    action_lookup_state: Arc<ActionLookupValueProgressState>,
    /// The executor's `incrementalBuildMonitor` (the server's cell, or the executor's own).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:448 SkyframeExecutor.incrementalBuildMonitor
    incremental_build_monitor:
        crate::skyframe_incremental_build_monitor::IncrementalBuildMonitorCell,
}

impl Default for SkyframeProgressReceiver {
    fn default() -> SkyframeProgressReceiver {
        SkyframeProgressReceiver {
            execution_progress_receiver: RwLock::default(),
            evaluated_counts: parking_lot::Mutex::default(),
            action_lookup_state: Arc::default(),
            incremental_build_monitor:
                crate::skyframe_incremental_build_monitor::new_incremental_build_monitor_cell(),
        }
    }
}

/// The fields of `SkyframeBuildView` that its `ActionLookupValueProgressReceiver` sets: they live
/// as long as the build view (the server), are set by the `dirtied` and `evaluated` callbacks of
/// every evaluation (any command: build, query, cquery, the sync), and are cleared only where Java
/// clears them (`clearInvalidatedActionLookupKeys`, `someActionLookupValueEvaluated = false`).
#[derive(Default)]
pub struct ActionLookupValueProgressState {
    /// `SkyframeBuildView.someActionLookupValueEvaluated`: used to see if checks of graph
    /// consistency need to be done after analysis.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:152 SkyframeBuildView.someActionLookupValueEvaluated
    some_action_lookup_value_evaluated: std::sync::atomic::AtomicBool,
    /// `SkyframeBuildView.dirtiedActionLookupKeys`: we keep the set of invalidated action lookup
    /// nodes so that we can know if something has been invalidated after graph pruning has been
    /// executed.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:156 SkyframeBuildView.dirtiedActionLookupKeys
    dirtied_action_lookup_keys: parking_lot::Mutex<std::collections::HashSet<SkyKey>>,
    /// `SkyframeProgressReceiver.ignoreInvalidations`: this flag is needed in order to avoid
    /// invalidating legacy data when we clear the analysis cache because of
    /// --discard_analysis_cache flag. For that case we want to keep the legacy data but get rid of
    /// the Skyframe data.
    ///
    /// PORT: Java's receiver is the server's; Blaze makes a receiver per executor, and the server's
    /// sync that opens the window (`dropConfiguredTargetsNow`) does not hold the executor's
    /// receiver, so the flag lives with the state every receiver of the server shares (an
    /// executor without a server has its own, which nothing sets).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3499 SkyframeProgressReceiver.ignoreInvalidations
    ignore_invalidations: std::sync::atomic::AtomicBool,
}

impl ActionLookupValueProgressState {
    /// `clearInvalidatedActionLookupKeys`: clear the invalidated action lookup nodes detected
    /// during loading and analysis phases.
    ///
    /// PORT: `starlarkTransitionCache.clear()` has no counterpart (the cache is per command).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1442 SkyframeBuildView.clearInvalidatedActionLookupKeys
    pub fn clear_invalidated_action_lookup_keys(&self) {
        self.dirtied_action_lookup_keys.lock().clear();
    }

    /// `progressReceiver.ignoreInvalidations = value`.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:741 SequencedSkyframeExecutor.dropConfiguredTargetsNow
    pub fn set_ignore_invalidations(&self, value: bool) {
        self.ignore_invalidations
            .store(value, std::sync::atomic::Ordering::SeqCst);
    }
}

impl SkyframeProgressReceiver {
    /// This receiver over the server's state (see [`ActionLookupValueProgressState`]); without
    /// it the receiver has a state of its own (an executor without a server: one build per
    /// graph).
    pub fn with_action_lookup_state(
        mut self,
        action_lookup_state: Arc<ActionLookupValueProgressState>,
    ) -> SkyframeProgressReceiver {
        self.action_lookup_state = action_lookup_state;
        self
    }
    /// This receiver over the server's incremental build monitor (see the field).
    pub fn with_incremental_build_monitor(
        mut self,
        incremental_build_monitor: crate::skyframe_incremental_build_monitor::IncrementalBuildMonitorCell,
    ) -> SkyframeProgressReceiver {
        self.incremental_build_monitor = incremental_build_monitor;
        self
    }

    /// The executor's incremental build monitor (see the field).
    pub fn incremental_build_monitor(
        &self,
    ) -> &crate::skyframe_incremental_build_monitor::IncrementalBuildMonitorCell {
        &self.incremental_build_monitor
    }

    /// `action_count_by_mnemonic` is the server's (see `EvaluatedCounts`).
    pub fn new(
        action_count_by_mnemonic: Arc<parking_lot::Mutex<indexmap::IndexMap<String, i32>>>,
    ) -> SkyframeProgressReceiver {
        SkyframeProgressReceiver {
            evaluated_counts: parking_lot::Mutex::new(
                crate::skyframe_build_view::EvaluatedCounts::with_action_count_by_mnemonic(
                    action_count_by_mnemonic,
                ),
            ),
            ..SkyframeProgressReceiver::default()
        }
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

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3499 SkyframeProgressReceiver.ignoreInvalidations
    fn ignore_invalidations(&self) -> bool {
        self.action_lookup_state
            .ignore_invalidations
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The counts of the nodes evaluated so far (`SkyframeBuildView.getEvaluatedCounts`).
    pub fn evaluated_counts(&self) -> crate::skyframe_build_view::EvaluatedCounts {
        self.evaluated_counts.lock().clone()
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:152 SkyframeBuildView.someActionLookupValueEvaluated
    pub fn some_action_lookup_value_evaluated(&self) -> bool {
        self.action_lookup_state
            .some_action_lookup_value_evaluated
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// `someActionLookupValueEvaluated = false`.
    pub fn clear_some_action_lookup_value_evaluated(&self) {
        self.action_lookup_state
            .some_action_lookup_value_evaluated
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// `!dirtiedActionLookupKeys.isEmpty()`.
    pub fn has_dirtied_action_lookup_keys(&self) -> bool {
        !self
            .action_lookup_state
            .dirtied_action_lookup_keys
            .lock()
            .is_empty()
    }

    /// See [`ActionLookupValueProgressState::clear_invalidated_action_lookup_keys`].
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1442 SkyframeBuildView.clearInvalidatedActionLookupKeys
    pub fn clear_invalidated_action_lookup_keys(&self) {
        self.action_lookup_state
            .clear_invalidated_action_lookup_keys();
    }

    /// `SkyframeBuildView.resetProgressReceiver`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:193 SkyframeBuildView.resetProgressReceiver
    pub fn reset_evaluated_counts(&self) {
        self.evaluated_counts.lock().reset();
    }
}

impl EvaluationProgressReceiver for SkyframeProgressReceiver {
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3505 SkyframeProgressReceiver.dirtied
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:251 SequencedSkyframeProgressReceiver.dirtied
    fn dirtied(&self, sky_key: &SkyKey, _dirty_type: blaze_skyframe::DirtyType) {
        // super.dirtied(skyKey, dirtyType)
        if !self.ignore_invalidations() {
            // skyframeBuildView.getProgressReceiver().dirtied(skyKey, dirtyType)
            // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1470 ActionLookupValueProgressReceiver.dirtied
            if crate::skyframe_build_view::is_action_lookup_key(sky_key) {
                // If the value was just dirtied and not deleted, then it may not be truly
                // invalid, since it may later get re-validated. Therefore adding the key to
                // dirtiedConfiguredTargetKeys is provisional--if the key is later evaluated and
                // the value found to be clean, then we remove it from the set.
                self.action_lookup_state
                    .dirtied_action_lookup_keys
                    .lock()
                    .insert(sky_key.clone());
            }
        }
        // The Sequenced receiver tracks dirty FileKeys (also while invalidations are ignored).
        // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:254 SequencedSkyframeProgressReceiver.dirtied
        if sky_key.function_name()
            == <blaze_sky_loading::file::FileKey as blaze_skyframe::Key>::FUNCTION
        {
            // PORT: Java's monitor is always set here: a sync replaces it before the invalidations
            // it records are applied, and it is taken only at the command's end
            // (drainChangedFiles); a cell without a monitor (taken) has nothing to count into.
            if let Some(monitor) = self.incremental_build_monitor.lock().as_mut() {
                monitor.report_invalidated_file_value();
            }
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3521 SkyframeProgressReceiver.enqueueing
    fn enqueueing(&self, sky_key: &SkyKey) {
        if self.ignore_invalidations() {
            return;
        }
        // PORT: skyframeBuildView.getProgressReceiver().enqueueing is the default no-op.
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
        // PORT: the `--heuristically_drop_nodes` removals and the `SkyKeyStateReceiver` call
        // that Java makes before this check are not ported (type documentation).
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3578 SkyframeProgressReceiver.evaluated
        if self.ignore_invalidations() {
            return;
        }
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
                self.action_lookup_state
                    .dirtied_action_lookup_keys
                    .lock()
                    .remove(sky_key);
            } else if state.succeeded()
                && let Some(new_value) = new_value
                && crate::skyframe_build_view::evaluated_action_lookup_value(sky_key, new_value)
            {
                // During multithreaded operation, this is only set to true, so no concurrency
                // issues.
                self.action_lookup_state
                    .some_action_lookup_value_evaluated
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

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3640 SkyframeProgressReceiver.changePruned
    fn change_pruned(&self, sky_key: &SkyKey) {
        if let Some(execution_progress_receiver) = self.execution_progress_receiver() {
            execution_progress_receiver.change_pruned(sky_key);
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use blaze_skyframe::{EvaluationProgressReceiver, SkyKey};
    use parking_lot::Mutex;

    use super::SkyframeProgressReceiver;

    /// An execution progress receiver that records the keys it is told were change pruned.
    #[derive(Default)]
    struct RecordingReceiver {
        change_pruned: Mutex<Vec<SkyKey>>,
        enqueueing: Mutex<Vec<SkyKey>>,
        evaluated: Mutex<Vec<SkyKey>>,
    }

    impl EvaluationProgressReceiver for RecordingReceiver {
        fn change_pruned(&self, sky_key: &SkyKey) {
            self.change_pruned.lock().push(sky_key.clone());
        }

        fn enqueueing(&self, sky_key: &SkyKey) {
            self.enqueueing.lock().push(sky_key.clone());
        }

        fn evaluated(
            &self,
            sky_key: &SkyKey,
            _state: blaze_skyframe::EvaluationState,
            _new_value: Option<&blaze_skyframe::SkyValue>,
            _new_error: Option<&blaze_skyframe::ErrorInfo>,
            _direct_deps: Option<&blaze_skyframe::GroupedDeps>,
        ) {
            self.evaluated.lock().push(sky_key.clone());
        }
    }

    fn key(name: &str) -> SkyKey {
        SkyKey::new(blaze_skyframe::precomputed::ClientEnvironmentKey::key(name))
    }

    /// `changePruned` reaches the execution progress receiver once one is set
    /// (SkyframeExecutor.java:3640-3644), and nothing before.
    #[test]
    fn change_pruned_is_forwarded_to_the_execution_progress_receiver() {
        let receiver = SkyframeProgressReceiver::default();
        // No execution progress receiver (`executionProgressReceiver == null`): nothing to tell.
        receiver.change_pruned(&key("BEFORE"));

        let execution = Arc::new(RecordingReceiver::default());
        receiver.set_execution_progress_receiver(Some(execution.clone()));
        receiver.change_pruned(&key("PRUNED"));
        assert_eq!(*execution.change_pruned.lock(), vec![key("PRUNED")]);

        receiver.set_execution_progress_receiver(None);
        receiver.change_pruned(&key("AFTER"));
        assert_eq!(*execution.change_pruned.lock(), vec![key("PRUNED")]);
    }

    /// While `ignoreInvalidations` is set (`dropConfiguredTargetsNow`,
    /// SequencedSkyframeExecutor.java:741-756) `enqueueing` and `evaluated` reach no receiver
    /// (SkyframeExecutor.java:3522, :3578), and `changePruned` still does (:3640); after the
    /// window everything is forwarded again.
    #[test]
    fn ignore_invalidations_window_forwards_nothing_but_change_pruned() {
        let receiver = SkyframeProgressReceiver::default();
        let execution = Arc::new(RecordingReceiver::default());
        receiver.set_execution_progress_receiver(Some(execution.clone()));
        let evaluated = |name: &str| {
            receiver.evaluated(
                &key(name),
                blaze_skyframe::EvaluationState::SuccessVersionUnchanged,
                None,
                None,
                None,
            )
        };

        receiver.action_lookup_state.set_ignore_invalidations(true);
        receiver.enqueueing(&key("IN"));
        evaluated("IN");
        receiver.change_pruned(&key("IN"));
        receiver.action_lookup_state.set_ignore_invalidations(false);
        receiver.enqueueing(&key("OUT"));
        evaluated("OUT");

        assert_eq!(*execution.enqueueing.lock(), vec![key("OUT")]);
        assert_eq!(*execution.evaluated.lock(), vec![key("OUT")]);
        assert_eq!(*execution.change_pruned.lock(), vec![key("IN")]);
    }
}
