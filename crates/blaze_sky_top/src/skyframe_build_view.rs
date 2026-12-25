//! Port of the analysis-only part of `skyframe/SkyframeBuildView.java` (`configureTargets`) and
//! `skyframe/SkyframeAnalysisResult.java`.

use std::collections::HashSet;
use std::sync::Arc;

use blaze_actions::ActionLookupKeyRef;
use blaze_actions::actions::action_lookup::ArtifactOwner;
use blaze_analysis::aspect_key_creator::{
    ASPECT, AspectKey, TOP_LEVEL_ASPECTS, TopLevelAspectsKey, TopLevelAspectsValue,
};
use blaze_analysis::aspect_value::AspectValue;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configured_target_key::ConfiguredTargetKey;
use blaze_analysis::configured_target_value::ConfiguredTargetValue;
use blaze_build_config::platform::PlatformValueKey;
use blaze_cmdline::Label;
use blaze_events::{Event, ExtendedEventHandler};
use blaze_packages::target::Target;
use blaze_protos::build_event_stream::build_metrics::BuildGraphMetrics;
use blaze_sky_analysis::platform::platform_function::PlatformFunction;
use blaze_sky_analysis::producers::errors::configuration_id_of_key;
use blaze_sky_exec::keys::BuildDriverKey;
use blaze_sky_loading::package_function::{PackageKey, PackageValue};
use blaze_skyframe::{
    EvaluationResult, Evaluator, Interrupted, Key, SkyKey, SkyValue, WalkableGraph,
};
use indexmap::{IndexMap, IndexSet};

use crate::action_conflict_exception::{ActionConflictException, ActionConflicts};
use crate::analysis_failure_event::{AnalysisFailureEvent, AnalysisRootCause};
use crate::artifact_conflict_finder;
use crate::build_view::AnalysisPhaseCompleteStats;
use crate::skyframe_error_processor::{self, ViewCreationFailedException};

use crate::skyframe_executor::{SkyframeExecutor, TargetAndConfiguration};

/// Encapsulates the raw analysis result of top level targets and aspects coming from Skyframe.
// Java: com/google/devtools/build/lib/skyframe/SkyframeAnalysisResult.java:30 SkyframeAnalysisResult
pub struct SkyframeAnalysisResult {
    has_loading_error: bool,
    has_analysis_error: bool,
    has_action_conflicts: bool,
    configured_targets: Vec<ConfiguredTarget>,
    /// `aspects`: the top-level aspects.
    aspects: IndexMap<AspectKey, Arc<AspectValue>>,
    /// See [`SkyframeAnalysisResult::get_configured_targets_with_action_conflicts`].
    configured_targets_with_action_conflicts: Vec<ConfiguredTarget>,
    walkable_graph: Arc<dyn WalkableGraph>,
    targets_with_configuration: Vec<TargetAndConfiguration>,
    /// The `AnalysisGraphStatsEvent` posted by the conflict check (`None` when not checked).
    build_graph_metrics: Option<BuildGraphMetrics>,
    /// `SkyframeAnalysisAndExecutionResult.getRepresentativeExecutionExitCode()`: the most important
    /// execution exit code of a `--keep_going` build with merged analysis and execution.
    execution_detailed_exit_code: Option<blaze_util::DetailedExitCode>,
    /// The counters of the `AnalysisPhaseCompleteEvent` that
    /// `analysisFinishedCallback` posted (merged analysis and execution; `None` when the
    /// analysis of the top-level keys did not conclude).
    analysis_phase_complete_stats: Option<AnalysisPhaseCompleteStats>,
}

impl SkyframeAnalysisResult {
    /// The `BuildGraphMetrics` of the `AnalysisGraphStatsEvent` `configureTargets` posted, if it
    /// checked for action conflicts.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:454 SkyframeBuildView.configureTargets
    pub fn get_build_graph_metrics(&self) -> Option<&BuildGraphMetrics> {
        self.build_graph_metrics.as_ref()
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeAnalysisAndExecutionResult.java:55 SkyframeAnalysisAndExecutionResult.getRepresentativeExecutionExitCode
    pub fn get_execution_detailed_exit_code(&self) -> Option<&blaze_util::DetailedExitCode> {
        self.execution_detailed_exit_code.as_ref()
    }

    /// See the field.
    pub fn get_analysis_phase_complete_stats(&self) -> Option<&AnalysisPhaseCompleteStats> {
        self.analysis_phase_complete_stats.as_ref()
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeAnalysisResult.java:64 SkyframeAnalysisResult.hasLoadingError
    pub fn has_loading_error(&self) -> bool {
        self.has_loading_error
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeAnalysisResult.java:71 SkyframeAnalysisResult.hasAnalysisError
    pub fn has_analysis_error(&self) -> bool {
        self.has_analysis_error
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeAnalysisResult.java:75 SkyframeAnalysisResult.hasActionConflicts
    pub fn has_action_conflicts(&self) -> bool {
        self.has_action_conflicts
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeAnalysisResult.java:79 SkyframeAnalysisResult.getConfiguredTargets
    pub fn get_configured_targets(&self) -> &[ConfiguredTarget] {
        &self.configured_targets
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeAnalysisResult.java:84 SkyframeAnalysisResult.getAspects
    pub fn get_aspects(&self) -> &IndexMap<AspectKey, Arc<AspectValue>> {
        &self.aspects
    }

    /// The top-level targets of a `--keep_going` build that were analyzed but are not among
    /// [`SkyframeAnalysisResult::get_configured_targets`] because an action in their transitive
    /// closure is in conflict, in top-level order.
    ///
    /// PORT: not in Java's class. With Skymeld these are the targets whose `BuildDriverFunction`
    /// announced them as analyzed (`TopLevelTargetAnalyzedEvent`: they count in
    /// `BuildResultListener.getAnalyzedTargets()`, "Found N targets...") and then threw a
    /// `TopLevelConflictException`. Blaze finds conflicts after the analysis of all top-level
    /// targets, so the result carries them to the code that stands in for the build drivers.
    // Java: com/google/devtools/build/lib/skyframe/BuildDriverFunction.java:187 BuildDriverFunction.compute
    pub fn get_configured_targets_with_action_conflicts(&self) -> &[ConfiguredTarget] {
        &self.configured_targets_with_action_conflicts
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeAnalysisResult.java:83 SkyframeAnalysisResult.getWalkableGraph
    pub fn get_walkable_graph(&self) -> &Arc<dyn WalkableGraph> {
        &self.walkable_graph
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeAnalysisResult.java:88 SkyframeAnalysisResult.getTargetsWithConfiguration
    pub fn get_targets_with_configuration(&self) -> &[TargetAndConfiguration] {
        &self.targets_with_configuration
    }

    /// Returns an equivalent `SkyframeAnalysisResult`, except with errored targets removed from
    /// the configured target list.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeAnalysisResult.java:107 SkyframeAnalysisResult.withAdditionalErroredTargets
    pub fn with_additional_errored_targets(
        self,
        errored_targets: &[ConfiguredTarget],
    ) -> SkyframeAnalysisResult {
        // Sets.difference(configuredTargets, erroredTargets)
        let configured_targets = self
            .configured_targets
            .into_iter()
            .filter(|ct| {
                !errored_targets
                    .iter()
                    .any(|errored| same_configured_target(errored, ct))
            })
            .collect();
        SkyframeAnalysisResult {
            has_loading_error: self.has_loading_error,
            has_analysis_error: true,
            has_action_conflicts: self.has_action_conflicts,
            configured_targets,
            aspects: self.aspects,
            configured_targets_with_action_conflicts: self.configured_targets_with_action_conflicts,
            walkable_graph: self.walkable_graph,
            targets_with_configuration: self.targets_with_configuration,
            build_graph_metrics: self.build_graph_metrics,
            execution_detailed_exit_code: self.execution_detailed_exit_code,
            analysis_phase_complete_stats: self.analysis_phase_complete_stats,
        }
    }
}

/// `ConfiguredTarget.equals` as the sets of configured targets here need it: the same lookup
/// key (one configured target per key in a build).
fn same_configured_target(a: &ConfiguredTarget, b: &ConfiguredTarget) -> bool {
    a.get_lookup_key().0.key_equals(&*b.get_lookup_key().0)
}

/// What `configureTargets` throws.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ConfigureTargetsError {
    #[error("interrupted")]
    Interrupted,
    /// `ViewCreationFailedException` (message and failure detail).
    #[error("{message}")]
    ViewCreationFailed {
        message: String,
        failure_detail: blaze_protos::failure_details::FailureDetail,
    },
}

impl From<Interrupted> for ConfigureTargetsError {
    fn from(_: Interrupted) -> Self {
        ConfigureTargetsError::Interrupted
    }
}

impl From<ViewCreationFailedException> for ConfigureTargetsError {
    fn from(e: ViewCreationFailedException) -> Self {
        ConfigureTargetsError::ViewCreationFailed {
            message: e.get_message().to_owned(),
            failure_detail: e.get_failure_detail().clone(),
        }
    }
}

/// Analyzes the specified targets using Skyframe as the driving framework.
///
/// Returns the configured targets that should be built along with a WalkableGraph of the
/// analysis.
///
/// PORT: `topLevelArtifactContextForConflictPruning` is read from the executor
/// (`SkyframeExecutor::get_top_level_artifact_context_for_conflict_pruning`, set by
/// `AnalysisPhaseRunner` from the request) because `BuildView.update`'s options do not carry it
/// yet. `eventBus` is the event handler (`post`); `bugReporter` and `executors` have no port.
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:400 SkyframeBuildView.configureTargets
/// `AnalysisGraphStatsEvent`: the build graph metrics of the analysis's conflict check.
///
/// PORT: Java's class is in `lib/actions`; its one subscriber is the metrics collector
/// (blaze_runtime commands/bep.rs).
// Java: com/google/devtools/build/lib/actions/AnalysisGraphStatsEvent.java:23 AnalysisGraphStatsEvent
#[derive(Debug)]
pub struct AnalysisGraphStatsEvent {
    // Java: com/google/devtools/build/lib/actions/AnalysisGraphStatsEvent.java:26 AnalysisGraphStatsEvent.<init>
    // Java: com/google/devtools/build/lib/actions/AnalysisGraphStatsEvent.java:31 AnalysisGraphStatsEvent.getBuildGraphMetrics
    pub build_graph_metrics: BuildGraphMetrics,
}

impl blaze_events::Postable for AnalysisGraphStatsEvent {}

pub fn configure_targets(
    skyframe_executor: &SkyframeExecutor,
    event_handler: Arc<dyn ExtendedEventHandler>,
    label_to_target_map: &IndexMap<Label, Target>,
    ct_keys: &[ConfiguredTargetKey],
    top_level_aspects_keys: &[TopLevelAspectsKey],
    bug_reporter: &dyn blaze_util::bug_report::BugReporter,
    keep_going: bool,
    check_for_action_conflicts: bool,
    executors: &dyn blaze_util::concurrent::quiescing_executors::QuiescingExecutors,
) -> Result<SkyframeAnalysisResult, ConfigureTargetsError> {
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:412 SkyframeBuildView.configureTargets
    // enableAnalysis(true); ... finally { enableAnalysis(false); } (:419)
    let analysis_scope = crate::skyframe_executor::EnableAnalysisScope::new(skyframe_executor);
    // PORT: no Java counterpart in the trigger (Java: MemoryPressureEvent after a GC; here: RSS
    // against MemTotal / cgroup memory.max), performance, c44eaf05; see high_water_mark_limiter.
    let _hwm_guard = crate::high_water_mark_limiter::HighWaterMarkGuard::start(
        skyframe_executor.unnecessary_temporary_state_dropper_receiver(),
        skyframe_executor.get_syscall_cache(),
        &skyframe_executor.memory_pressure_options(),
    );
    let result = skyframe_executor.configure_targets(
        event_handler.clone(),
        label_to_target_map,
        ct_keys,
        top_level_aspects_keys,
        keep_going,
        executors,
    )?;
    drop(analysis_scope);
    drop(_hwm_guard);

    let mut cts = result.configured_targets;
    let mut aspects: IndexMap<AspectKey, Arc<AspectValue>> = result.aspects;
    let aspect_keys: Vec<AspectKey> = aspects.keys().cloned().collect();
    let evaluation_result: EvaluationResult = result.evaluation_result;

    // Iterables.concat(ctKeys, aspectKeys)
    let ct_and_aspect_keys: Vec<ActionLookupKeyRef> = ct_keys
        .iter()
        .map(|k| ActionLookupKeyRef::new(k.clone()))
        .chain(
            aspect_keys
                .iter()
                .map(|k| ActionLookupKeyRef::new(k.clone())),
        )
        .collect();

    // Release the syscall cache and purge freed allocator pages before conflict checking
    // allocates its output-artifact map (the depset conversion memos stay until the command
    // ends: review N-1).
    // PORT: no Java counterpart (performance, c44eaf05).
    crate::high_water_mark_limiter::drop_temporary_state_after_analysis(
        skyframe_executor.get_syscall_cache().as_ref(),
    );

    let mut inter_target_conflicts = ActionConflicts::new();
    let mut build_graph_metrics = None;
    // newKeys = ImmutableSet.<ActionLookupKey>builder().addAll(ctKeys).addAll(aspectKeys)
    let new_keys: IndexSet<ActionLookupKeyRef> = ct_and_aspect_keys.iter().cloned().collect();
    if should_check_for_conflicts(check_for_action_conflicts, &new_keys, skyframe_executor) {
        skyframe_executor.update_conflict_checking_state(|state| {
            state.largest_top_level_key_set_checked_for_conflicts = new_keys.clone();
        });
        // This operation is somewhat expensive, so we only do it if the graph might have changed
        // in some way -- either we analyzed a new target or we invalidated an old one or are
        // building targets together that haven't been built before.
        // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:443 SkyframeBuildView.configureTargets
        // (InterruptedException leaves configureTargets)
        let analysis_traversal_result = collect_action_lookup_values_in_build(
            skyframe_executor.get_walkable_graph().as_ref(),
            non_incremental_graph(skyframe_executor),
            ct_keys,
            &aspect_keys,
        )?;
        let action_key_context = skyframe_executor
            .get_action_key_context()
            .expect("IllegalStateException: the command does not configure targets");
        let conflicts_and_stats = artifact_conflict_finder::find_and_store_artifact_conflicts(
            &analysis_traversal_result.action_lookup_values,
            analysis_traversal_result.action_count,
            action_key_context,
        )?;
        let mut metrics = analysis_traversal_result.get_metrics();
        metrics.output_artifact_count = conflicts_and_stats.output_artifact_count();
        {
            use rayon::prelude::*;
            analysis_traversal_result
                .action_lookup_values
                .into_par_iter()
                .with_min_len(1024)
                .for_each(drop);
        }
        blaze_util::trim_allocator();
        // eventBus.post(new AnalysisGraphStatsEvent(buildGraphMetrics)): posted here, before an
        // action conflict can end the analysis (its subscriber, the metrics collector, fills
        // `buildGraphMetrics` also for a build that fails on a conflict).
        // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:454 SkyframeBuildView.configureTargets
        event_handler.post(Arc::new(AnalysisGraphStatsEvent {
            build_graph_metrics: metrics.clone(),
        }));
        build_graph_metrics = Some(metrics);
        inter_target_conflicts = conflicts_and_stats.conflicts().clone();
        skyframe_executor
            .get_progress_receiver()
            .clear_some_action_lookup_value_evaluated();
    }

    // Intra-target conflict would mean an error in evaluationResult.
    if !evaluation_result.has_error() && inter_target_conflicts.is_empty() {
        return Ok(SkyframeAnalysisResult {
            has_loading_error: false,
            has_analysis_error: false,
            has_action_conflicts: false,
            configured_targets: cts,
            aspects,
            configured_targets_with_action_conflicts: Vec::new(),
            walkable_graph: skyframe_executor.get_walkable_graph(),
            targets_with_configuration: result.targets_with_configuration,
            build_graph_metrics,
            execution_detailed_exit_code: None,
            analysis_phase_complete_stats: None,
        });
    }

    let error_processing_result = skyframe_error_processor::process_analysis_errors(
        &evaluation_result,
        skyframe_executor.get_cycles_reporter(),
        &event_handler,
        keep_going,
        skyframe_executor.tracks_state_for_incrementality(),
        &*skyframe_executor.get_walkable_graph(),
        bug_reporter,
    )?;

    // ImmutableMap.builder().putAll(interTargetConflicts)
    //     .putAll(errorProcessingResult.actionConflicts()) // Intra-target conflicts.
    //     .buildOrThrow()
    let mut action_conflicts = ActionConflicts::new();
    action_conflicts.put_all(&inter_target_conflicts);
    for (action, exception) in error_processing_result.action_conflicts().entries() {
        if action_conflicts.contains_key(action) {
            panic!(
                "IllegalArgumentException: Multiple entries with same key: {}",
                action.pretty_print()
            );
        }
        action_conflicts.put(action, exception.clone());
    }
    let found_action_conflict_in_latest_check = !action_conflicts.is_empty();
    skyframe_executor.update_conflict_checking_state(|state| {
        state.found_action_conflict_in_latest_check = found_action_conflict_in_latest_check;
    });
    let mut cts_with_action_conflicts: Vec<ConfiguredTarget> = Vec::new();
    let mut no_keep_going_exception_due_to_conflict: Option<ViewCreationFailedException> = None;
    // Sometimes there are action conflicts, but the actions aren't actually required to run by
    // the build. In such cases, the conflict should still be reported to the user.
    // See OutputArtifactConflictTest#unusedActionsStillConflict.
    let mut reported_action_conflict_exceptions: HashSet<String> = HashSet::new();
    for (bad_action, ace) in action_conflicts.entries() {
        let failure_detail = ace.get_failure_detail();
        if reported_action_conflict_exceptions.insert(ace.get_message().to_owned()) {
            ace.report_to(event_handler.as_ref());
            if keep_going {
                event_handler.handle(&Event::warn(format!(
                    "errors encountered while analyzing target '{}': it will not be built",
                    // String concatenation of a possibly null label.
                    bad_action
                        .get_owner()
                        .get_label()
                        .map(|l| l.to_string())
                        .unwrap_or_else(|| "null".to_owned())
                )));
            }
        }
        if !keep_going {
            no_keep_going_exception_due_to_conflict = Some(ViewCreationFailedException::of_cause(
                failure_detail,
                ace.get_message(),
            ));
        }
    }

    if found_action_conflict_in_latest_check {
        // In order to determine the set of configured targets transitively error free from
        // action conflict issues, we run a post-processing update() that uses the bad action map.
        let top_level_artifact_context_for_conflict_pruning = skyframe_executor
            .get_top_level_artifact_context_for_conflict_pruning()
            .unwrap_or_else(|| {
                panic!("NullPointerException: topLevelArtifactContextForConflictPruning")
            });
        // enableAnalysis(true); ... finally { enableAnalysis(false); }
        // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:517 SkyframeBuildView.configureTargets
        let analysis_scope = crate::skyframe_executor::EnableAnalysisScope::new(skyframe_executor);
        let top_level_action_conflict_report = skyframe_executor
            .filter_action_conflicts_for_configured_targets_and_aspects(
                event_handler.clone(),
                &ct_and_aspect_keys,
                &action_conflicts,
                &top_level_artifact_context_for_conflict_pruning,
            )?;
        drop(analysis_scope);
        // Report an AnalysisFailureEvent to BEP for the top-level targets with discoverable
        // action conflicts, then finally throw if evaluation is --nokeep_going.
        for action_lookup_key in &ct_and_aspect_keys {
            if !top_level_action_conflict_report.is_error_free(action_lookup_key) {
                let Some(conflict_exception) =
                    top_level_action_conflict_report.get_conflict_exception(action_lookup_key)
                else {
                    continue;
                };
                let failed_cause =
                    make_artifact_conflict_analysis_failed_cause(&conflict_exception);
                let failed_cause_failure_detail = conflict_exception.get_failure_detail();
                let mut target_configured = true;
                let mut action_lookup_key = action_lookup_key.clone();
                // Attempt to promote any ConfiguredTargetKey to the one embedded in the
                // ConfiguredTarget to reflect any transitions or trimming.
                if let Some(ct_key) = action_lookup_key
                    .as_any()
                    .downcast_ref::<ConfiguredTargetKey>()
                {
                    match evaluation_result.get(ct_key) {
                        None => target_configured = false,
                        Some(value) => {
                            action_lookup_key = promoted_lookup_key(&value, &action_lookup_key);
                        }
                    }
                }
                if !target_configured {
                    let ct_key = action_lookup_key
                        .as_any()
                        .downcast_ref::<ConfiguredTargetKey>()
                        .unwrap_or_else(|| {
                            panic!("ClassCastException: {action_lookup_key} is not a ConfiguredTargetKey")
                        })
                        .clone();
                    event_handler.post(Arc::new(AnalysisFailureEvent::while_analyzing_target(
                        ct_key,
                        vec![failed_cause],
                    )));
                } else {
                    event_handler.post(Arc::new(AnalysisFailureEvent::action_conflict(
                        &action_lookup_key,
                        vec![failed_cause],
                    )));
                }

                if !keep_going {
                    no_keep_going_exception_due_to_conflict =
                        Some(ViewCreationFailedException::of_cause(
                            failed_cause_failure_detail,
                            conflict_exception.get_message(),
                        ));
                }
            }
        }

        // If we're here and we're --nokeep_going, then there was a conflict due to actions not
        // discoverable by TopLevelActionLookupConflictFindingFunction. This includes extra
        // actions, coverage artifacts, and artifacts produced by aspects in output groups not
        // present in --output_groups. Throw the exception produced by the ArtifactConflictFinder
        // which cannot identify root-cause top-level keys but does catch all possible conflicts.
        if !keep_going {
            skyframe_executor.reset_action_conflicts_stored_in_skyframe();
            return Err(no_keep_going_exception_due_to_conflict
                .unwrap_or_else(|| panic!("NullPointerException"))
                .into());
        }

        // Filter cts and aspects to only error-free keys. Note that any analysis failure - not
        // just action conflicts - will be observed here and lead to a key's exclusion.
        // ImmutableSet: configured targets are deduplicated.
        cts = Vec::new();
        for k in ct_keys.iter().filter(|k| {
            top_level_action_conflict_report.is_error_free(&ActionLookupKeyRef::new((*k).clone()))
        }) {
            let configured_target = evaluation_result
                .get(k)
                .unwrap_or_else(|| panic!("NullPointerException: {:?}", k))
                .get_configured_target()
                .clone();
            if !cts
                .iter()
                .any(|ct| same_configured_target(ct, &configured_target))
            {
                cts.push(configured_target);
            }
        }

        aspects.retain(|k, _| {
            top_level_action_conflict_report.is_error_free(&ActionLookupKeyRef::new(k.clone()))
        });

        // PORT: the top-level targets that were analyzed but are not error-free. With Skymeld,
        // Java's BuildDriverFunction announces such a target as analyzed and then throws a
        // TopLevelConflictException for it (`checkActionConflicts`), before it requests any
        // execution. Blaze's conflict check is this one, so the result carries the targets
        // (`SkyframeAnalysisResult::get_configured_targets_with_action_conflicts`).
        // Java: com/google/devtools/build/lib/skyframe/BuildDriverFunction.java:198 BuildDriverFunction.compute
        for k in ct_keys.iter().filter(|k| {
            !top_level_action_conflict_report.is_error_free(&ActionLookupKeyRef::new((*k).clone()))
        }) {
            let Some(value) = evaluation_result.get(k) else {
                // The analysis of the target failed (also for a conflict inside the target).
                continue;
            };
            let configured_target = value.get_configured_target().clone();
            if !cts_with_action_conflicts
                .iter()
                .any(|ct| same_configured_target(ct, &configured_target))
            {
                cts_with_action_conflicts.push(configured_target);
            }
        }
        // The conflict nodes stay until BuildView.createResult's
        // filterActionConflictsForTopLevelArtifacts resets them.
    }

    Ok(SkyframeAnalysisResult {
        has_loading_error: error_processing_result.has_loading_error(),
        has_analysis_error: evaluation_result.has_error() || found_action_conflict_in_latest_check,
        has_action_conflicts: found_action_conflict_in_latest_check,
        configured_targets: cts,
        aspects,
        configured_targets_with_action_conflicts: cts_with_action_conflicts,
        walkable_graph: skyframe_executor.get_walkable_graph(),
        targets_with_configuration: result.targets_with_configuration,
        build_graph_metrics,
        execution_detailed_exit_code: None,
        analysis_phase_complete_stats: None,
    })
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1241 SkyframeBuildView.makeArtifactConflictAnalysisFailedCause
fn make_artifact_conflict_analysis_failed_cause(
    ace: &ActionConflictException,
) -> AnalysisRootCause {
    let failure_detail = ace.get_failure_detail();
    let artifact_owner = ace.get_artifact().get_artifact_owner();
    let cause_label = artifact_owner.get_label().unwrap_or_else(|| {
        panic!(
            "NullPointerException: owner of {} has no label",
            ace.get_artifact()
        )
    });
    let mut cause_config_key = None;
    if let ArtifactOwner::ActionLookupKey(key) = &artifact_owner
        && let Some(ct_key) = key.as_any().downcast_ref::<ConfiguredTargetKey>()
    {
        cause_config_key = ct_key.get_configuration_key().cloned();
    }
    AnalysisRootCause::AnalysisFailed {
        label: cause_label,
        configuration: configuration_id_of_key(cause_config_key.as_ref())
            .unwrap_or_else(|| "none".to_owned()),
        failure_detail,
    }
}

/// The fields of `SkyframeBuildView` that decide whether the next build checks for action
/// conflicts. Java's build view lives as long as the server; Blaze keeps them in the server's
/// incremental state ([`SkyframeExecutor::conflict_checking_state`]).
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:170 SkyframeBuildView.largestTopLevelKeySetCheckedForConflicts
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:172 SkyframeBuildView.foundActionConflictInLatestCheck
#[derive(Clone, Default, Debug)]
pub struct ConflictCheckingState {
    pub largest_top_level_key_set_checked_for_conflicts: IndexSet<ActionLookupKeyRef>,
    pub found_action_conflict_in_latest_check: bool,
}

/// Whether `ActionLookupValueProgressReceiver.evaluated` sets `someActionLookupValueEvaluated`
/// for a successfully evaluated, changed node of an `ActionLookupKey`: the value is an
/// `ActionLookupValue`, owned by the node (not a delegating configured-target node) and not the
/// aspect of an alias target.
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1481 ActionLookupValueProgressReceiver.evaluated
pub(crate) fn evaluated_action_lookup_value(key: &SkyKey, value: &SkyValue) -> bool {
    if let Some(ct_key) = key.downcast::<ConfiguredTargetKey>() {
        let value = value
            .clone()
            .downcast::<ConfiguredTargetValue>()
            .unwrap_or_else(|_| panic!("CONFIGURED_TARGET value of {:?}", key));
        if ct_key.get_configuration_key().cloned()
            != value.get_configured_target().get_configuration_key()
        {
            // The node entry performs delegation and doesn't own the value. Skips it to avoid
            // overcounting.
            return false;
        }
    }
    if key.function_name() == ASPECT {
        let value = value
            .clone()
            .downcast::<AspectValue>()
            .unwrap_or_else(|_| panic!("ASPECT value of {:?}", key));
        if AspectValue::is_for_alias_target(&value) {
            // Created actions will be counted from {@link AspectValue} on the original target.
            return false;
        }
    }
    // newValue instanceof ActionLookupValue
    action_lookup_value_actions(key, value).is_some()
}

/// `shouldCheckForConflicts(specifiedValueInRequest, newKeys)`.
///
/// PORT: `someActionLookupValueEvaluated` and `dirtiedActionLookupKeys` are kept by the
/// command's progress receiver (`SkyframeProgressReceiver`), which is created with the command's
/// executor: the invalidation and evaluation of this build report to it. Without a receiver (a
/// command that neither executes nor keeps its graph) both read as false and empty, as in a
/// fresh build view.
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1254 SkyframeBuildView.shouldCheckForConflicts
fn should_check_for_conflicts(
    specified_value_in_request: bool,
    new_keys: &IndexSet<ActionLookupKeyRef>,
    skyframe_executor: &SkyframeExecutor,
) -> bool {
    let progress_receiver = skyframe_executor.get_progress_receiver();
    should_check_for_conflicts_with(
        specified_value_in_request,
        new_keys,
        progress_receiver.some_action_lookup_value_evaluated(),
        progress_receiver.has_dirtied_action_lookup_keys(),
        &skyframe_executor.conflict_checking_state(),
    )
}

/// The body of `shouldCheckForConflicts` over the build view's fields.
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1254 SkyframeBuildView.shouldCheckForConflicts
fn should_check_for_conflicts_with(
    specified_value_in_request: bool,
    new_keys: &IndexSet<ActionLookupKeyRef>,
    some_action_lookup_value_evaluated: bool,
    has_dirtied_action_lookup_keys: bool,
    state: &ConflictCheckingState,
) -> bool {
    if !specified_value_in_request {
        // A build request by default enables action conflict checking, except for some cases e.g.
        // cquery.
        return false;
    }

    if some_action_lookup_value_evaluated {
        // A top-level target was added and may introduce a conflict, or a top-level target was
        // recomputed and may introduce or resolve a conflict.
        return true;
    }

    if has_dirtied_action_lookup_keys {
        // No target was (re)computed but at least one was dirtied.
        // Example: (//:x //foo:y) are built, and in conflict (//:x creates foo/C and //foo:y
        // creates C). Then y is removed from foo/BUILD and only //:x is built, so //foo:y is
        // dirtied but not recomputed, and no other nodes are recomputed (and none are deleted).
        // Still we must do the conflict checking because previously there was a conflict but now
        // there isn't.
        return true;
    }

    if state.found_action_conflict_in_latest_check {
        // Example sequence:
        // 1.  Build (x y z), and there is a conflict. We store (x y z) as the largest checked key
        //     set, and record the fact that there were bad actions.
        // 2.  Null-build (x z), so we don't evaluate or dirty anything, but because we know there
        //     was some conflict last time but don't know exactly which targets conflicted, it
        //     could have been (x z), so we now check again. The value of
        //     foundActionConflictInLatestCheck would then be updated for the next build, based on
        //     the result of this check.
        return true;
    }

    if !new_keys.is_subset(&state.largest_top_level_key_set_checked_for_conflicts) {
        // Example sequence:
        // 1.  Build (x y z), and there is a conflict. We store (x y z) as the largest checked key
        //     set, and record the fact that there were bad actions.
        // 2.  Null-build (x z), so we don't evaluate or dirty anything, but we check again for
        //     conflict because foundActionConflictInLatestCheck is true, and store (x z) as the
        //     largest checked key set.
        // 3.  Null-build (y z), so again we don't evaluate or dirty anything, and the previous
        //     build had no conflicts, so no other condition is true. But because (y z) is not a
        //     subset of (x z) and we only keep the most recent largest checked key set, we don't
        //     know if (y z) are conflict free, so we check.
        return true;
    }

    // We believe the conditions above are correct in the sense that we always check for
    // conflicts when we have to. But they are incomplete, so we sometimes check for conflicts
    // even if we wouldn't have to. (See the Java for the examples.)
    //
    // Case when we DON'T need to re-check:
    // - a configured target is deleted. Deletion can only resolve conflicts, not introduce any,
    //   and if the previous build had a conflict then foundActionConflictInLatestCheck would be
    //   true, and if the previous build had no conflict then deleting a CT won't change that.
    false
}

/// Represents the traversal of the `ActionLookupValue`s in a build.
// Java: com/google/devtools/build/lib/skyframe/ActionLookupValuesTraversal.java:33 ActionLookupValuesTraversal
#[derive(Default)]
struct ActionLookupValuesTraversal {
    /// `actionLookupValueShards` (unsharded).
    // Java: com/google/devtools/build/lib/skyframe/ActionLookupValuesTraversal.java:103 ActionLookupValuesTraversal.getActionLookupValueShards
    action_lookup_values: Vec<Vec<blaze_actions::ActionRef>>,
    configured_object_count: i32,
    configured_target_count: i32,
    // Java: com/google/devtools/build/lib/skyframe/ActionLookupValuesTraversal.java:107 ActionLookupValuesTraversal.getActionCount
    action_count: i32,
    action_count_not_including_aspects: i32,
    input_file_configured_target_count: i32,
    output_file_configured_target_count: i32,
    other_configured_target_count: i32,
}

impl ActionLookupValuesTraversal {
    /// `accumulate` for a `ConfiguredTargetValue`: a rule's value is an `ActionLookupValue`
    /// (`RuleConfiguredTargetValue`), the others are `NonRuleConfiguredTargetValue`s.
    // Java: com/google/devtools/build/lib/skyframe/ActionLookupValuesTraversal.java:48 ActionLookupValuesTraversal.accumulate
    fn accumulate(&mut self, key: &ConfiguredTargetKey, value: Arc<ConfiguredTargetValue>) {
        if key.get_configuration_key().cloned()
            != value.get_configured_target().get_configuration_key()
        {
            // The configuration of the key doesn't match the configuration of the value. This
            // means that the ConfiguredTargetValue is delegated from a different key. This
            // ConfiguredTargetValue will show up again under its own key. Avoids double counting
            // by skipping accumulation.
            return;
        }
        self.configured_object_count += 1;
        self.configured_target_count += 1;
        if matches!(value.get_configured_target(), ConfiguredTarget::Rule(_)) {
            let num_actions = value.get_actions().len() as i32;
            self.action_count += num_actions;
            self.action_count_not_including_aspects += num_actions;
            self.action_lookup_values.push(value.get_actions().to_vec());
            return;
        }
        match value.get_configured_target() {
            ConfiguredTarget::InputFile(_) => self.input_file_configured_target_count += 1,
            ConfiguredTarget::OutputFile(_) => self.output_file_configured_target_count += 1,
            _ => self.other_configured_target_count += 1,
        }
    }

    /// `accumulate` for an `ActionLookupValue` that is not a `ConfiguredTargetValue` (an
    /// `AspectValue`, a `TopLevelAspectsValue`, the workspace status value).
    // Java: com/google/devtools/build/lib/skyframe/ActionLookupValuesTraversal.java:48 ActionLookupValuesTraversal.accumulate
    fn accumulate_action_lookup_value(&mut self, actions: Vec<blaze_actions::ActionRef>) {
        self.configured_object_count += 1;
        self.action_count += actions.len() as i32;
        self.action_lookup_values.push(actions);
    }

    /// `accumulate(key, value)` for any `ActionLookupKey` of the graph.
    // Java: com/google/devtools/build/lib/skyframe/ActionLookupValuesTraversal.java:48 ActionLookupValuesTraversal.accumulate
    fn accumulate_key(&mut self, key: &SkyKey, value: SkyValue) {
        if let Some(ct_key) = key.downcast::<ConfiguredTargetKey>() {
            let value = value
                .downcast::<ConfiguredTargetValue>()
                .unwrap_or_else(|_| panic!("CONFIGURED_TARGET value of {:?}", key));
            self.accumulate(ct_key, value);
        } else if key.function_name() == ASPECT {
            let value = value
                .downcast::<AspectValue>()
                .unwrap_or_else(|_| panic!("ASPECT value of {:?}", key));
            self.accumulate_action_lookup_value(value.get_actions().to_vec());
        } else if key.function_name() == TOP_LEVEL_ASPECTS {
            let value = value
                .downcast::<TopLevelAspectsValue>()
                .unwrap_or_else(|_| panic!("TOP_LEVEL_ASPECTS value of {:?}", key));
            self.accumulate_action_lookup_value(value.get_actions().to_vec());
        } else if key.function_name()
            == <blaze_analysis::analysis_services::WorkspaceStatusKey as Key>::FUNCTION
        {
            let value = value
                .downcast::<blaze_analysis::analysis_services::WorkspaceStatusValue>()
                .unwrap_or_else(|_| panic!("BUILD_INFO value"));
            self.accumulate_action_lookup_value(value.actions.clone());
        } else if key.function_name()
            == <blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionKey as Key>::FUNCTION
        {
            let value = value
                .downcast::<blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionValue>()
                .unwrap_or_else(|_| panic!("ACTION_TEMPLATE_EXPANSION value of {:?}", key));
            self.accumulate_action_lookup_value(
                blaze_sky_exec::analysis_seam::ActionLookupValue::get_actions(&*value).to_vec(),
            );
        } else if key.function_name().0
            == blaze_analysis::coverage_report_value::COVERAGE_REPORT_FUNCTION_NAME
        {
            let value = value
                .downcast::<blaze_analysis::coverage_report_value::CoverageReportValue>()
                .unwrap_or_else(|_| panic!("COVERAGE_REPORT value of {:?}", key));
            self.accumulate_action_lookup_value(value.actions.clone());
        } else {
            panic!("IllegalStateException: not an ActionLookupKey: {:?}", key);
        }
    }

    fn merge(&mut self, mut other: ActionLookupValuesTraversal) {
        self.action_lookup_values
            .append(&mut other.action_lookup_values);
        self.configured_object_count += other.configured_object_count;
        self.configured_target_count += other.configured_target_count;
        self.action_count += other.action_count;
        self.action_count_not_including_aspects += other.action_count_not_including_aspects;
        self.input_file_configured_target_count += other.input_file_configured_target_count;
        self.output_file_configured_target_count += other.output_file_configured_target_count;
        self.other_configured_target_count += other.other_configured_target_count;
    }

    // Java: com/google/devtools/build/lib/skyframe/ActionLookupValuesTraversal.java:111 ActionLookupValuesTraversal.getMetrics
    fn get_metrics(&self) -> BuildGraphMetrics {
        BuildGraphMetrics {
            action_lookup_value_count: self.configured_object_count,
            action_lookup_value_count_not_including_aspects: self.configured_target_count,
            action_count: self.action_count,
            action_count_not_including_aspects: self.action_count_not_including_aspects,
            input_file_configured_target_count: self.input_file_configured_target_count,
            output_file_configured_target_count: self.output_file_configured_target_count,
            other_configured_target_count: self.other_configured_target_count,
            ..Default::default()
        }
    }
}

/// Java `dep instanceof ActionLookupKey` for the keys of Blaze's analysis graph:
/// `ConfiguredTargetKey`, `AspectKey`, `TopLevelAspectsKey` and the workspace status key.
pub fn is_action_lookup_key(key: &SkyKey) -> bool {
    let name = key.function_name();
    name == <ConfiguredTargetKey as Key>::FUNCTION
        || name == ASPECT
        || name == TOP_LEVEL_ASPECTS
        || name == <blaze_analysis::analysis_services::WorkspaceStatusKey as Key>::FUNCTION
}

/// `key instanceof ActionLookupKey` for every kind of key: those of [`is_action_lookup_key`] and
/// the keys whose values only execution (`ActionTemplateExpansionKey`) or coverage
/// (`CoverageReportValue.COVERAGE_REPORT_KEY`) evaluates, which the non-incremental sweep meets.
// Java: com/google/devtools/build/lib/actions/ActionLookupKey.java:33 ActionLookupKey
fn is_any_action_lookup_key(key: &SkyKey) -> bool {
    is_action_lookup_key(key)
        || key.function_name()
            == <blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionKey as Key>::FUNCTION
        || key.function_name().0 == blaze_analysis::coverage_report_value::COVERAGE_REPORT_FUNCTION_NAME
}

/// `tracksStateForIncrementality() ? none : memoizingEvaluator` (an executor without server
/// state tracks, as Java's default `trackIncrementalState`).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3689 SkyframeExecutor.collectActionLookupValuesInBuild
fn non_incremental_graph(skyframe_executor: &SkyframeExecutor) -> Option<&Evaluator> {
    let tracks = skyframe_executor
        .incremental_state()
        .is_none_or(|state| state.tracks_state_for_incrementality());
    (!tracks).then(|| &**skyframe_executor.get_evaluator())
}

/// The actions of the value of an `ActionLookupKey` when the value is an `ActionLookupValue`
/// (`value instanceof ActionLookupValue`): a rule's configured target, an aspect, the top-level
/// aspects, the workspace status. `None` for a `NonRuleConfiguredTargetValue`.
pub(crate) fn action_lookup_value_actions(
    key: &SkyKey,
    value: &SkyValue,
) -> Option<Vec<blaze_actions::ActionRef>> {
    if key.downcast::<ConfiguredTargetKey>().is_some() {
        let value = value
            .clone()
            .downcast::<ConfiguredTargetValue>()
            .unwrap_or_else(|_| panic!("CONFIGURED_TARGET value of {:?}", key));
        return match value.get_configured_target() {
            ConfiguredTarget::Rule(_) => Some(value.get_actions().to_vec()),
            _ => None,
        };
    }
    if key.function_name() == ASPECT {
        let value = value
            .clone()
            .downcast::<AspectValue>()
            .unwrap_or_else(|_| panic!("ASPECT value of {:?}", key));
        return Some(value.get_actions().to_vec());
    }
    if key.function_name() == TOP_LEVEL_ASPECTS {
        let value = value
            .clone()
            .downcast::<TopLevelAspectsValue>()
            .unwrap_or_else(|_| panic!("TOP_LEVEL_ASPECTS value of {:?}", key));
        return Some(value.get_actions().to_vec());
    }
    if key.function_name()
        == <blaze_analysis::analysis_services::WorkspaceStatusKey as Key>::FUNCTION
    {
        let value = value
            .clone()
            .downcast::<blaze_analysis::analysis_services::WorkspaceStatusValue>()
            .unwrap_or_else(|_| panic!("BUILD_INFO value"));
        return Some(value.actions.clone());
    }
    None
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4285 SkyframeExecutor.TransitiveActionLookupKeysCollector.collect
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4317 SkyframeExecutor.TransitiveActionLookupKeysCollector.VisitActionLookupKey.VisitActionLookupKey
/// `SkyframeExecutor.collectActionLookupValuesInBuild` with incrementality tracked: the
/// top-down `TransitiveActionLookupKeysCollector` over the analysis graph, from the top-level
/// configured targets and then the top-level aspects.
///
/// PORT: Java forks one task per key on a pool, so the order in which values are accumulated
/// (and with it which of two conflicting actions `ArtifactConflictFinder` registers first)
/// depends on thread timing. The port visits the graph level by level from the roots (the
/// top-level configured targets, then the aspects). A level of fewer than 64 keys is visited
/// one key after the other, in its order. A larger level is visited in parallel (rayon), and
/// the per-thread results are merged in the level's order. In both, a key is marked seen when
/// a parent finds it, as in Java. In the parallel branch the threads race on the seen set, so a
/// dependency shared by two keys of a level joins the next level after whichever parent marks
/// it first; the order of the next level depends on thread timing, as Java's order does. The
/// counters do not depend on the order.
///
/// `Err(Interrupted)` when the calling thread is interrupted during the traversal (Java's
/// `future.get()` throws `InterruptedException`); the interrupt is consumed, as Java's is.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3683 SkyframeExecutor.collectActionLookupValuesInBuild
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4274 TransitiveActionLookupKeysCollector
fn collect_action_lookup_values_in_build(
    walkable_graph: &dyn WalkableGraph,
    // `tracksStateForIncrementality() ? none : memoizingEvaluator`: the graph whose done nodes
    // the non-incremental sweep visits (see [`non_incremental_graph`]).
    non_incremental_graph: Option<&Evaluator>,
    top_level_ct_keys: &[ConfiguredTargetKey],
    aspect_keys: &[AspectKey],
) -> Result<ActionLookupValuesTraversal, Interrupted> {
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3686 SkyframeExecutor.collectActionLookupValuesInBuild
    // (`Profiler.instance().profile(String)`: an INFO task)
    let _c = blaze_util::profiler::Profiler::instance().profile(
        blaze_util::profiler::ProfilerTask::INFO,
        "skyframeExecutor.collectActionLookupValuesInBuild",
    );
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3689 SkyframeExecutor.collectActionLookupValuesInBuild
    if let Some(evaluator) = non_incremental_graph {
        // For non-incremental builds, do a parallel sweep over the whole graph.
        // PORT: sequential (`for_each_done_value`: the done nodes that have a value); the order
        // of Java's `parallelForEach` is not defined either.
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3691 SkyframeExecutor.collectActionLookupValuesInBuild
        let mut alv_traversal = ActionLookupValuesTraversal::default();
        evaluator.for_each_done_value(|key, value| {
            if is_any_action_lookup_key(key) {
                alv_traversal.accumulate_key(key, value.clone());
            }
        });
        return Ok(alv_traversal);
    }
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3709 SkyframeExecutor.collectActionLookupValuesInBuild
    // (`new TransitiveActionLookupKeysCollector(...).collect(...)`)
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        transitive_action_lookup_keys_collect(walkable_graph, top_level_ct_keys, aspect_keys)
    })) {
        Ok(result) => result,
        // A visit failed: Java's task threw, `future.get()` throws an `ExecutionException` whose
        // cause is the task's throwable, and `collect` wraps that in an
        // `IllegalStateException`. The text has the three heads of Java's chain, each cause on a
        // "Caused by: " line (the `ExecutionException`'s message is its cause's `toString`, here
        // the inner panic's text), and ends with the inner panic's text unchanged, so the crash
        // printer finds its record; it has no stack frames ("at ..." and "... n more" lines).
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4302 SkyframeExecutor.TransitiveActionLookupKeysCollector.collect
        Err(payload) => {
            let cause = blaze_util::uncaught_exception::panic_message(&*payload);
            panic!(
                "IllegalStateException: Error collecting transitive ActionLookupValues\n\
                 Caused by: java.util.concurrent.ExecutionException: {cause}\n\
                 Caused by: {cause}"
            )
        }
    }
}

/// `TransitiveActionLookupKeysCollector.collect` over the analysis graph (see
/// [`collect_action_lookup_values_in_build`]).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4285 SkyframeExecutor.TransitiveActionLookupKeysCollector.collect
fn transitive_action_lookup_keys_collect(
    walkable_graph: &dyn WalkableGraph,
    top_level_ct_keys: &[ConfiguredTargetKey],
    aspect_keys: &[AspectKey],
) -> Result<ActionLookupValuesTraversal, Interrupted> {
    use blaze_util::FastHashSet;
    use parking_lot::Mutex;
    use rayon::prelude::*;

    const SEEN_SHARDS: usize = 128;
    let seen: Vec<Mutex<FastHashSet<SkyKey>>> = (0..SEEN_SHARDS)
        .map(|_| Mutex::new(FastHashSet::default()))
        .collect();
    let mark_seen = |key: &SkyKey| -> bool {
        let shard = (blaze_util::fast_hash_one(key) as usize) & (SEEN_SHARDS - 1);
        let mut guard = seen[shard].lock();
        if guard.contains(key) {
            false
        } else {
            guard.insert(key.clone());
            true
        }
    };

    let mut frontier: Vec<SkyKey> = Vec::new();
    // Iterables.concat(topLevelCtKeys, aspectKeys)
    for key in top_level_ct_keys
        .iter()
        .map(|k| SkyKey::new(k.clone()))
        .chain(aspect_keys.iter().map(|k| SkyKey::new(k.clone())))
    {
        if mark_seen(&key) {
            frontier.push(key);
        }
    }

    // The calling thread's interrupt status, read by the parallel visits (Java's wait in
    // `future.get()` is on the calling thread).
    let caller = blaze_shell::thread_interrupt::ThreadInterrupt::current();
    let mut alv_traversal = ActionLookupValuesTraversal::default();
    while !frontier.is_empty() {
        if frontier.len() < 64 {
            let mut next_frontier = Vec::new();
            for key in &frontier {
                // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4300 SkyframeExecutor.TransitiveActionLookupKeysCollector.collect
                // (`future.get()` throws InterruptedException and clears the status)
                if blaze_shell::thread_interrupt::interrupted() {
                    return Err(Interrupted);
                }
                // Java's VisitActionLookupKey.compute catches an InterruptedException of
                // `getValue` (:4331-4333) and of `getDirectDeps` (:4343-4345). Not applicable:
                // on the in-memory graph neither throws (DelegatingWalkableGraph.java:36-46
                // getEntryForValue and getValue, :123 getDirectDeps; InMemoryGraphImpl.java:150
                // get; AbstractInMemoryNodeEntry.java:124 getValue), and this read has no
                // interrupt.
                let Some(value) = walkable_graph.visit_value_and_direct_deps(key, &mut |dep| {
                    if let Some(platform_key) = dep.downcast::<PlatformValueKey>() {
                        let mapped = SkyKey::new(PlatformFunction::configured_target_dep(
                            &platform_key.platform_label,
                        ));
                        if mark_seen(&mapped) {
                            next_frontier.push(mapped);
                        }
                        return;
                    }
                    if !is_action_lookup_key(dep) {
                        return;
                    }
                    if mark_seen(dep) {
                        next_frontier.push(dep.clone());
                    }
                }) else {
                    continue;
                };
                alv_traversal.accumulate_key(key, value);
            }
            frontier = next_frontier;
        } else {
            let (level_traversal, next_frontier) = frontier
                .par_iter()
                .fold(
                    || (ActionLookupValuesTraversal::default(), Vec::<SkyKey>::new()),
                    |(mut local_alv, mut local_next), key| {
                        // An interrupt of the calling thread ends the level's visits; the level
                        // then returns Err below.
                        if caller.is_interrupted() {
                            return (local_alv, local_next);
                        }
                        if let Some(value) =
                            walkable_graph.visit_value_and_direct_deps(key, &mut |dep| {
                                if let Some(platform_key) = dep.downcast::<PlatformValueKey>() {
                                    let mapped =
                                        SkyKey::new(PlatformFunction::configured_target_dep(
                                            &platform_key.platform_label,
                                        ));
                                    if mark_seen(&mapped) {
                                        local_next.push(mapped);
                                    }
                                    return;
                                }
                                if !is_action_lookup_key(dep) {
                                    return;
                                }
                                if mark_seen(dep) {
                                    local_next.push(dep.clone());
                                }
                            })
                        {
                            local_alv.accumulate_key(key, value);
                        }
                        (local_alv, local_next)
                    },
                )
                .reduce(
                    || (ActionLookupValuesTraversal::default(), Vec::new()),
                    |(mut a_alv, mut a_next), (b_alv, mut b_next)| {
                        a_alv.merge(b_alv);
                        a_next.append(&mut b_next);
                        (a_alv, a_next)
                    },
                );
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4300 SkyframeExecutor.TransitiveActionLookupKeysCollector.collect
            if blaze_shell::thread_interrupt::interrupted() {
                return Err(Interrupted);
            }
            alv_traversal.merge(level_traversal);
            frontier = next_frontier;
        }
    }
    Ok(alv_traversal)
}

/// The counters of the analysis phase's `AnalysisPhaseCompleteEvent`:
/// `SkyframeBuildView.getEvaluatedCounts()`, `getEvaluatedActionCounts()`,
/// `getEvaluatedActionCountsByMnemonic()` (the `ActionLookupValueProgressReceiver`) and
/// `getAndClearPkgManagerStatistics()` (`PackageFunction`'s count of packages loaded without
/// errors).
///
/// PORT: Java counts with an `EvaluationProgressReceiver` as nodes are evaluated; Blaze's
/// evaluator has no progress receivers, and each command has its own fresh evaluator, so the
/// nodes evaluated in this command are the done nodes of its graph: a sweep over the graph
/// (Java's own non-incremental `collectActionLookupValuesInBuild` does the same). The
/// by-mnemonic map is a `ConcurrentHashMap` in Java; it is filled here in sweep order (its
/// consumer, `MetricsCollector`, orders its own map).
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1481 ActionLookupValueProgressReceiver.evaluated
pub fn get_evaluated_counts(evaluator: &Evaluator, time_in_ms: i64) -> AnalysisPhaseCompleteStats {
    let mut counts = EvaluatedCounts::default();
    evaluator.for_each_done_value(|key, value| {
        counts.accumulate(key, value);
    });
    counts.to_stats(time_in_ms)
}

/// The counters of `ActionLookupValueProgressReceiver` and `PackageFunction`'s
/// `numPackagesSuccessfullyLoaded`, filled from evaluated nodes: by a sweep over a graph built
/// by one command ([`get_evaluated_counts`]) or, over a graph kept across commands, by the
/// executor's progress receiver as nodes are evaluated
/// (`crate::skyframe_progress_receiver::SkyframeProgressReceiver`).
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1461 SkyframeBuildView.ActionLookupValueProgressReceiver
#[derive(Default, Clone)]
pub struct EvaluatedCounts {
    configured_object_count: i32,
    configured_target_count: i32,
    action_count: i32,
    configured_target_action_count: i32,
    /// `actionCountByMnemonic`: kept for the life of the `SkyframeBuildView` (the server; `reset`
    /// does not clear it, nor does `clean`), so shared with the server's state when the
    /// evaluator works over a graph kept across commands.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1466 ActionLookupValueProgressReceiver.actionCountByMnemonic
    action_count_by_mnemonic: Arc<parking_lot::Mutex<IndexMap<String, i32>>>,
    packages_successfully_loaded: i32,
}

impl EvaluatedCounts {
    /// Counts into the server's `actionCountByMnemonic`.
    pub fn with_action_count_by_mnemonic(
        action_count_by_mnemonic: Arc<parking_lot::Mutex<IndexMap<String, i32>>>,
    ) -> EvaluatedCounts {
        EvaluatedCounts {
            action_count_by_mnemonic,
            ..EvaluatedCounts::default()
        }
    }

    /// Counts one node evaluated with a new value.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1481 ActionLookupValueProgressReceiver.evaluated
    pub fn accumulate(&mut self, key: &SkyKey, value: &SkyValue) {
        let fname = key.function_name();
        if fname != <PackageKey as Key>::FUNCTION
            && fname != <ConfiguredTargetKey as Key>::FUNCTION
            && fname != ASPECT
            && fname != TOP_LEVEL_ASPECTS
            && fname != <blaze_analysis::analysis_services::WorkspaceStatusKey as Key>::FUNCTION
            && fname != <blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionKey as Key>::FUNCTION
        {
            return;
        }
        let value = value.clone();
        if key.downcast::<PackageKey>().is_some() {
            // Java: com/google/devtools/build/lib/skyframe/PackageFunction.java:624 PackageFunction.compute
            if let Ok(value) = value.downcast::<PackageValue>()
                && !value.get_package().contains_errors()
            {
                self.packages_successfully_loaded += 1;
            }
            return;
        }
        let mut action_count_by_mnemonic = self.action_count_by_mnemonic.lock();
        let action_count_by_mnemonic = &mut *action_count_by_mnemonic;
        if key.function_name()
            == <blaze_analysis::analysis_services::WorkspaceStatusKey as Key>::FUNCTION
        {
            // The workspace status value: an ActionLookupValue that is not a configured target.
            let value = value
                .downcast::<blaze_analysis::analysis_services::WorkspaceStatusValue>()
                .unwrap_or_else(|_| panic!("BUILD_INFO value"));
            self.configured_object_count += 1;
            for action in &value.actions {
                *action_count_by_mnemonic
                    .entry(action.get_mnemonic())
                    .or_insert(0) += 1;
            }
            self.action_count += value.actions.len() as i32;
            return;
        }
        if key.function_name() == ASPECT || key.function_name() == TOP_LEVEL_ASPECTS {
            self.configured_object_count += 1;
            let actions: Vec<blaze_actions::ActionRef> = if key.function_name() == ASPECT {
                let value = value
                    .downcast::<AspectValue>()
                    .unwrap_or_else(|_| panic!("ASPECT value of {:?}", key));
                if AspectValue::is_for_alias_target(&value) {
                    // Created actions will be counted from {@link AspectValue} on the original
                    // target.
                    return;
                }
                value.get_actions().to_vec()
            } else {
                value
                    .downcast::<TopLevelAspectsValue>()
                    .unwrap_or_else(|_| panic!("TOP_LEVEL_ASPECTS value of {:?}", key))
                    .get_actions()
                    .to_vec()
            };
            for action in &actions {
                *action_count_by_mnemonic
                    .entry(action.get_mnemonic())
                    .or_insert(0) += 1;
            }
            self.action_count += actions.len() as i32;
            return;
        }
        if key.function_name()
            == <blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionKey as Key>::FUNCTION
        {
            // An ActionLookupValue evaluated during execution (the expanded actions of a
            // template); counted like any other.
            let value = value
                .downcast::<blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionValue>()
                .unwrap_or_else(|_| panic!("ACTION_TEMPLATE_EXPANSION value of {:?}", key));
            self.configured_object_count += 1;
            let actions =
                blaze_sky_exec::analysis_seam::ActionLookupValue::get_actions(&*value);
            for action in actions {
                *action_count_by_mnemonic
                    .entry(action.get_mnemonic())
                    .or_insert(0) += 1;
            }
            self.action_count += actions.len() as i32;
            return;
        }
        let Some(ct_key) = key.downcast::<ConfiguredTargetKey>() else {
            return;
        };
        let value = value
            .downcast::<ConfiguredTargetValue>()
            .unwrap_or_else(|_| panic!("CONFIGURED_TARGET value of {:?}", key));
        if ct_key.get_configuration_key().cloned()
            != value.get_configured_target().get_configuration_key()
        {
            // The node entry performs delegation and doesn't own the value. Skips it to avoid
            // overcounting.
            return;
        }
        self.configured_target_count += 1;
        self.configured_object_count += 1;
        if matches!(value.get_configured_target(), ConfiguredTarget::Rule(_)) {
            let actions = value.get_actions();
            for action in actions {
                *action_count_by_mnemonic
                    .entry(action.get_mnemonic())
                    .or_insert(0) += 1;
            }
            let num_actions = actions.len() as i32;
            self.action_count += num_actions;
            self.configured_target_action_count += num_actions;
        }
    }

    /// `ActionLookupValueProgressReceiver.reset`: the action lookup counts (the packages are
    /// `PackageFunction`'s counter, reset per command with the executor).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1540 ActionLookupValueProgressReceiver.reset
    pub fn reset(&mut self) {
        self.configured_object_count = 0;
        self.action_count = 0;
        self.configured_target_count = 0;
        self.configured_target_action_count = 0;
    }

    /// `getEvaluatedActionCountsByMnemonic`: an `ImmutableMap` built from
    /// `actionCountByMnemonic.entrySet()`, so in the `ConcurrentHashMap`'s iteration order
    /// (`MetricsCollector` inserts in this order into its own map, so it reaches the BEP's
    /// `actionData`).
    ///
    /// PORT: java-hash-order. The `IndexMap` keeps the order in which mnemonics were first
    /// counted; Java's map only ever gains keys through `computeIfAbsent`, so replaying that
    /// order into the shared port of `ConcurrentHashMap` gives Java's table. The order of
    /// concurrent first insertions of one bin (Java's analysis threads) is not modelled.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:211 SkyframeBuildView.getEvaluatedActionCountsByMnemonic
    fn evaluated_action_counts_by_mnemonic(&self) -> Vec<(String, i32)> {
        let counts = self.action_count_by_mnemonic.lock();
        let mut map = blaze_query_engine::java_concurrent_hash_map::JavaConcurrentHashMap::<
            String,
            i32,
        >::new();
        for (mnemonic, count) in counts.iter() {
            map.put_if_absent(mnemonic.clone(), *count);
        }
        map.entries()
            .map(|(mnemonic, count)| (mnemonic.clone(), *count))
            .collect()
    }

    /// The counts as `AnalysisPhaseRunner` hands them to `AnalysisPhaseCompleteEvent`.
    pub fn to_stats(&self, time_in_ms: i64) -> AnalysisPhaseCompleteStats {
        AnalysisPhaseCompleteStats {
            actions_constructed_total: self.action_count,
            actions_constructed_configured_targets_only: self.configured_target_action_count,
            targets_configured_total: self.configured_object_count,
            targets_configured_configured_targets_only: self.configured_target_count,
            time_in_ms,
            packages_successfully_loaded: self.packages_successfully_loaded,
            actions_constructed_by_mnemonic: self.evaluated_action_counts_by_mnemonic(),
        }
    }
}

// -------------------------------------------------------------------------------------------
// Merged analysis and execution (Skymeld)

/// What `SkyframeBuildView.analyzeAndExecuteTargets` (and `BuildView.update` before it) reach
/// through the command: Java's callbacks (`ExecutionSetup`, `BuildConfigurationsCreated`,
/// `CoverageReportActionsWrapperSupplier`) and the parts of `SkyframeExecutor` that belong to the
/// execution tool here (the watchdog, `isBuildingExclusiveArtifacts`, the order of the exclusive
/// tests).
pub trait SkymeldExecutionHooks {
    /// `executionSetupCallback.prepareForExecution()` (`ExecutionTool.prepareForExecution`).
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:391 BuildView.update
    fn prepare_for_execution(
        &self,
        skyframe_executor: &SkyframeExecutor,
    ) -> Result<(), crate::build_tool::BuildToolError>;

    /// `buildConfigurationCreatedCallback.run(topLevelConfig)` (`result::setBuildConfiguration`).
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:347 BuildView.update
    fn build_configuration_created(
        &self,
        configuration: &Arc<blaze_build_config::build_configuration_value::BuildConfigurationValue>,
    );

    /// `skyframeExecutor.getIsBuildingExclusiveArtifacts().set(value)`.
    fn set_is_building_exclusive_artifacts(&self, value: bool);

    /// `getExclusiveTests(mainEvaluationResult)`: the keys of the
    /// `ExclusiveTestBuildDriverValue`s of the result, in the order Java iterates the result's
    /// values. `root_keys` are the evaluated `BuildDriverKey`s.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1103 SkyframeBuildView.getExclusiveTests
    fn get_exclusive_tests(
        &self,
        main_evaluation_result: &EvaluationResult,
        root_keys: &[BuildDriverKey],
    ) -> Vec<BuildDriverKey>;

    /// `coverageReportActionsWrapperSupplier.getCoverageReportArtifacts(analyzedTargets,
    /// analyzedTests)`, then `eventBus.post(CoverageArtifactsKnownEvent.create(artifacts))`.
    fn get_coverage_report_artifacts(
        &self,
        skyframe_executor: &SkyframeExecutor,
        analyzed_targets: &[ConfiguredTarget],
        analyzed_tests: &[ConfiguredTarget],
    ) -> Vec<blaze_actions::Artifact>;

    /// `skyframeExecutor.clearExecutionStatesSkymeld(eventHandler)`: no more action execution
    /// beyond this point.
    fn clear_execution_states_skymeld(&self);
}

/// The arguments of `BuildView.update` that only a build with merged analysis and execution
/// reads.
pub struct MergedAnalysisAndExecutionArgs<'a> {
    pub hooks: &'a dyn SkymeldExecutionHooks,
    /// `env.getBuildResultListener()`.
    pub build_result_listener: Arc<crate::build_result_listener::BuildResultListener>,
    /// `topLevelOptions`: `request.getTopLevelArtifactContext()`'s output groups.
    pub top_level_artifact_context_output_groups: Vec<String>,
    /// `viewOptions.extraActionTopLevelOnly`.
    pub extra_action_top_level_only: bool,
    /// `viewOptions.extraActionFilter`.
    pub extra_action_filter: Option<blaze_optdefs::common::regex_filter::RegexFilter>,
    pub build_driver_key_test_context: crate::execution_seam::BuildDriverKeyTestContext,
    /// `request.getBuildOptions().skymeldAnalysisOverlapPercentage`.
    pub skymeld_analysis_overlap_percentage: i32,
    /// The components of the build's `TopLevelArtifactContext` that `BuildDriverKey.hashCode`
    /// reads besides the output groups (the error map's Java order).
    pub top_level_artifact_context_flags:
        crate::java_result_map_order::TopLevelArtifactContextFlags,
    /// `skyframeExecutor.tracksStateForIncrementality()` (the command's
    /// `decideKeepIncrementalState`).
    pub tracks_state_for_incrementality: bool,
    /// `viewOptions.discardAnalysisCache` (`BuildView.update` passes `discardAnalysisCache ||
    /// !tracksStateForIncrementality()` as `shouldDiscardAnalysisCache`).
    pub discard_analysis_cache: bool,
}

/// What `analyzeAndExecuteTargets` throws.
#[derive(Debug, Clone)]
pub enum AnalyzeAndExecuteError {
    Interrupted,
    ViewCreationFailed(ViewCreationFailedException),
    /// `BuildFailedException` / `TestExecException`.
    Execution(skyframe_error_processor::RethrownException),
}

impl From<Interrupted> for AnalyzeAndExecuteError {
    fn from(_: Interrupted) -> Self {
        AnalyzeAndExecuteError::Interrupted
    }
}

impl From<ViewCreationFailedException> for AnalyzeAndExecuteError {
    fn from(e: ViewCreationFailedException) -> Self {
        AnalyzeAndExecuteError::ViewCreationFailed(e)
    }
}

impl From<skyframe_error_processor::ProcessErrorsException> for AnalyzeAndExecuteError {
    fn from(e: skyframe_error_processor::ProcessErrorsException) -> Self {
        match e {
            skyframe_error_processor::ProcessErrorsException::ViewCreationFailed(e) => {
                AnalyzeAndExecuteError::ViewCreationFailed(e)
            }
            skyframe_error_processor::ProcessErrorsException::Rethrown(e) => {
                AnalyzeAndExecuteError::Execution(e)
            }
        }
    }
}

/// The live evaluator threads of the merged evaluation.
///
/// PORT: Blaze only. The merged evaluation runs on Java's pools (the merged executor's regular,
/// CPU-heavy and execution pools), whose threads have the analysis' stack
/// ([`blaze_starlark::eval::EVAL_STACK_SIZE`]: rule implementations and `.bzl` files are
/// evaluated on them); the blocking engine adds a worker in place of each thread that waits, up
/// to this cap on the evaluation's live threads.
/// Spawns fork the server, and a fork fails with ENOMEM
/// once the writable private mappings of the server (each thread's reserved stack among them)
/// exceed what the kernel's heuristic overcommit allows (on this 30 GiB machine, between 120 and
/// 400 threads of 256 MiB): the number of threads is capped.
/// The 120-400 figure is not measured; fork accounting, see decisions 2026-12-13.
const MERGED_EVALUATION_MAX_THREADS: usize = 64;

/// Evaluates the given collections of CT/Aspect BuildDriverKeys.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2477 SkyframeExecutor.evaluateBuildDriverKeys
fn evaluate_build_driver_keys(
    skyframe_executor: &SkyframeExecutor,
    event_handler: Arc<dyn ExtendedEventHandler>,
    build_driver_ct_keys: &[BuildDriverKey],
    build_driver_aspect_keys: &[BuildDriverKey],
    workspace_status_artifacts: &[blaze_actions::Artifact],
    keep_going: bool,
    execution_parallelism: i32,
    executor: Arc<dyn blaze_util::concurrent::quiescing_executor::QuiescingExecutor>,
    stall_gate: Arc<blaze_skyframe::stall_gate::StallGate>,
) -> Result<EvaluationResult, Interrupted> {
    // buildDriverFunction.setShouldCheckForConflictWithTraversal(...): the seam reads the mode
    // (execution_seam::conflict_checking_mode_in_this_build).
    if crate::execution_seam::conflict_checking_mode_in_this_build()
        != crate::execution_seam::ConflictCheckingMode::NONE
    {
        crate::execution_seam::initialize_skymeld_conflict_finding_states(
            skyframe_executor
                .get_action_key_context()
                .expect("IllegalStateException: the command does not configure targets")
                .clone(),
            skyframe_executor.get_walkable_graph(),
        );
    }
    event_handler.post(Arc::new(
        blaze_buildtool::buildtool::buildevent::ConfigurationPhaseStartedEvent::new(Arc::new(
            crate::skyframe_progress_receiver::AnalysisProgressReceiverView(
                &blaze_sky_analysis::analysis_progress_receiver::ANALYSIS_PROGRESS,
            ),
        )),
    ));
    // For the workspace status actions.
    event_handler.post(Arc::new(
        blaze_sky_exec::events::SomeExecutionStartedEvent::not_counted_in_execution_time(),
    ));
    // Iterables.concat(buildDriverCTKeys, buildDriverAspectKeys, Artifact.keys(workspaceStatusArtifacts))
    // PORT: Java enqueues every root at once, and the analysis of a BuildDriverKey gives its
    // thread back at each missing dependency, so the workspace status action runs while the
    // drivers are analyzed (the oracle's BuildInfoEvent follows the first configuration). The
    // blocking engine starts roots in queue order and a driver keeps its worker, so the
    // workspace status artifacts are put first in the queue.
    let mut roots: Vec<SkyKey> = workspace_status_artifacts
        .iter()
        .map(blaze_sky_exec::keys::artifact_key)
        .collect();
    roots.extend(
        build_driver_ct_keys
            .iter()
            .chain(build_driver_aspect_keys)
            .cloned()
            .map(SkyKey::new),
    );
    // PORT: skipped, setMergingSkyframeAnalysisExecutionPhases(true): read only by the parallel
    // evaluator's state dropping; the pools are the executor's. See
    // MERGED_EVALUATION_MAX_THREADS.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2494 SkyframeExecutor.evaluateBuildDriverKeys
    let ctx = blaze_skyframe::EvaluationContext {
        keep_going,
        parallelism: usize::try_from(execution_parallelism)
            .expect("a positive execution parallelism"),
        executor: Some(executor),
        event_handler,
        thread_stack_size: blaze_starlark::eval::EVAL_STACK_SIZE,
        max_threads: MERGED_EVALUATION_MAX_THREADS,
        // The merged executor has a separate pool for execution tasks, whose stallable keys
        // wait for the AnalysisOperationWatcher's go-ahead.
        // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:101 MultiExecutorQueueVisitor.execute
        stall_gate: Some(stall_gate),
        ..skyframe_executor.new_evaluation_context()
    };
    skyframe_executor.get_evaluator().evaluate(&roots, &ctx)
}

/// Performs analysis & execution of the CTs and aspects with Skyframe.
///
/// In case of error: --nokeep_going will eventually throw a ViewCreationFailedException, whereas
/// --keep_going will return a SkyframeAnalysisAndExecutionResult which contains the failure
/// details.
///
/// PORT: `topLevelArtifactContext` is its output groups; `bugReporter` and `executors` have no
/// port; `resourceManager` is the prepared execution's (`PreparedExecution::resource_manager`,
/// the command's local resource manager). `shouldClearSyscallCache` is
/// `remoteAnalysisCachingDependenciesProvider.mode() != UPLOAD` in Java's `BuildView`; Blaze does
/// not port the remote analysis cache (no upload), so it is true.
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:618 SkyframeBuildView.analyzeAndExecuteTargets
#[allow(clippy::too_many_arguments)]
pub fn analyze_and_execute_targets(
    skyframe_executor: &SkyframeExecutor,
    event_handler: Arc<dyn ExtendedEventHandler>,
    ct_keys: &[ConfiguredTargetKey],
    top_level_aspects_keys: &[TopLevelAspectsKey],
    tests_to_run: Option<&IndexSet<Label>>,
    label_target_map: &IndexMap<Label, Target>,
    explicit_target_patterns: &IndexSet<Label>,
    bug_reporter: &dyn blaze_util::bug_report::BugReporter,
    keep_going: bool,
    skip_incompatible_explicit_targets: bool,
    check_for_action_conflicts: bool,
    executors: &dyn blaze_util::concurrent::quiescing_executors::QuiescingExecutors,
    args: &MergedAnalysisAndExecutionArgs<'_>,
) -> Result<SkyframeAnalysisResult, AnalyzeAndExecuteError> {
    use crate::execution_seam::{self, ConflictCheckingMode};

    let analysis_work_timer = std::time::Instant::now();
    let hooks = args.hooks;
    let top_level_artifact_context = &args.top_level_artifact_context_output_groups;
    // Java: BuildView.update: `shouldClearSyscallCache = remoteAnalysisCachingDependenciesProvider
    // .mode() != RemoteAnalysisCacheMode.UPLOAD` (see the function documentation).
    let should_clear_syscall_cache = true;

    // ImmutableSet<ActionLookupKey> newKeys = ctKeys ∪ topLevelAspectsKeys
    let new_keys: IndexSet<ActionLookupKeyRef> = ct_keys
        .iter()
        .map(|k| ActionLookupKeyRef::new(k.clone()))
        .chain(
            top_level_aspects_keys
                .iter()
                .map(|k| ActionLookupKeyRef::new(k.clone())),
        )
        .collect();

    let workspace_status_artifacts =
        skyframe_executor.get_workspace_status_artifacts(event_handler.clone())?;

    {
        let tests_to_run = tests_to_run.cloned();
        let label_target_map = label_target_map.clone();
        let build_driver_key_test_context = args.build_driver_key_test_context.clone();
        execution_seam::set_test_type_resolver(Some(Arc::new(
            move |label: &Label, event_handler: &dyn ExtendedEventHandler| {
                execution_seam::determine_test_type_impl(
                    tests_to_run.as_ref(),
                    &label_target_map,
                    label,
                    &build_driver_key_test_context,
                    event_handler,
                )
            },
        )));
    }

    let build_driver_ct_keys: Vec<BuildDriverKey> = ct_keys
        .iter()
        .map(|ct_key| {
            BuildDriverKey::of_configured_target(
                ActionLookupKeyRef::new(ct_key.clone()),
                top_level_artifact_context.clone(),
                args.top_level_artifact_context_flags,
                /* explicitly_requested= */
                explicit_target_patterns.contains(ct_key.get_label()),
                skip_incompatible_explicit_targets,
                args.extra_action_top_level_only,
                keep_going,
            )
        })
        .collect::<IndexSet<_>>()
        .into_iter()
        .collect();

    let build_driver_aspect_keys: Vec<BuildDriverKey> = top_level_aspects_keys
        .iter()
        .map(|k| {
            BuildDriverKey::of_top_level_aspect(
                ActionLookupKeyRef::new(k.clone()),
                top_level_artifact_context.clone(),
                args.top_level_artifact_context_flags,
                /* explicitly_requested= */ explicit_target_patterns.contains(k.get_label()),
                skip_incompatible_explicit_targets,
                args.extra_action_top_level_only,
                keep_going,
            )
        })
        .collect::<IndexSet<_>>()
        .into_iter()
        .collect();
    let mut detailed_exit_codes: Vec<Option<blaze_util::DetailedExitCode>> = Vec::new();
    // Sets.union(buildDriverCTKeys, buildDriverAspectKeys)
    let top_level_keys: std::collections::HashSet<BuildDriverKey> = build_driver_ct_keys
        .iter()
        .chain(&build_driver_aspect_keys)
        .cloned()
        .collect();

    let conflict_checking_mode =
        if should_check_for_conflicts(check_for_action_conflicts, &new_keys, skyframe_executor) {
            if args.tracks_state_for_incrementality {
                ConflictCheckingMode::WITH_TRAVERSAL
            } else {
                ConflictCheckingMode::UPON_CONFIGURED_OBJECT_CREATION
            }
        } else {
            ConflictCheckingMode::NONE
        };
    execution_seam::set_conflict_checking_mode_in_this_build(conflict_checking_mode);

    // The execution tasks (the stallable TargetCompletionKeys and AspectCompletionKeys) wait for
    // the go-ahead of the watcher (MultiThreadPoolsQuiescingExecutor
    // .launchQueuedUpExecutionPhaseTasks); with 100 (the default) it comes with the first top-level
    // key that concludes its analysis. See blaze_skyframe::stall_gate for the blocking engine's
    // form of the queue.
    let stall_gate = blaze_skyframe::stall_gate::StallGate::new();
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:693 SkyframeBuildView.analyzeAndExecuteTargets
    let executor = executors.get_merged_analysis_and_execution_executor();

    let analysis_phase_complete_stats: Arc<parking_lot::Mutex<Option<AnalysisPhaseCompleteStats>>> =
        Arc::new(parking_lot::Mutex::new(None));
    let build_graph_metrics: Arc<parking_lot::Mutex<Option<BuildGraphMetrics>>> =
        Arc::new(parking_lot::Mutex::new(None));
    let finisher: crate::analysis_operation_watcher::AnalysisOperationWatcherFinisher = {
        let event_handler = event_handler.clone();
        let build_result_listener = args.build_result_listener.clone();
        let walkable_graph = skyframe_executor.get_walkable_graph();
        let ct_keys = ct_keys.to_vec();
        let evaluated_counts = skyframe_executor.evaluated_counts_supplier();
        let analysis_phase_complete_stats = analysis_phase_complete_stats.clone();
        let build_graph_metrics = build_graph_metrics.clone();
        let syscall_cache = skyframe_executor.get_syscall_cache();
        // Java: com/google/devtools/build/lib/analysis/BuildView.java:413 BuildView.update
        let should_discard_analysis_cache =
            args.discard_analysis_cache || !args.tracks_state_for_incrementality;
        let tracks_state_for_incrementality = args.tracks_state_for_incrementality;
        // The callback runs while the evaluation holds the evaluator; a weak reference keeps the
        // watcher from holding the graph.
        let evaluator = Arc::downgrade(skyframe_executor.get_evaluator());
        let analysis_services = skyframe_executor.get_analysis_services().cloned();
        Box::new(move || {
            // The evaluation that runs this callback holds the evaluator.
            let non_incremental_graph = (!tracks_state_for_incrementality).then(|| {
                evaluator
                    .upgrade()
                    .expect("IllegalStateException: the evaluator of the running evaluation")
            });
            analysis_finished_callback(
                should_discard_analysis_cache.then(|| ClearAnalysisCache {
                    evaluator: evaluator.clone(),
                    tracks_state_for_incrementality,
                }),
                should_clear_syscall_cache.then_some(&*syscall_cache),
                event_handler.as_ref(),
                &build_result_listener,
                walkable_graph.as_ref(),
                non_incremental_graph.as_deref(),
                &ct_keys,
                /* measured_analysis_time= */
                analysis_work_timer.elapsed().as_millis() as i64,
                conflict_checking_mode,
                evaluated_counts.as_ref(),
                &analysis_phase_complete_stats,
                &build_graph_metrics,
                analysis_services.as_deref(),
            )
        })
    };
    let lower_threshold_to_signal_for_execution = (top_level_keys.len() as f64
        * args.skymeld_analysis_overlap_percentage as f64
        / 100.0) as f32;
    let auto_closeable_watcher =
        crate::analysis_operation_watcher::AnalysisOperationWatcher::create_and_register_with_event_bus(
            top_level_keys,
            event_handler.clone(),
            lower_threshold_to_signal_for_execution,
            finisher,
            /* execution_go_ahead_callback= */ {
                let stall_gate = stall_gate.clone();
                let executor = executor.clone();
                Box::new(move || {
                    stall_gate.go_ahead();
                    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:722 SkyframeBuildView.analyzeAndExecuteTargets
                    executor
                        .as_multi_thread_pools()
                        .expect(
                            "ClassCastException: the merged executor is a \
                             MultiThreadPoolsQuiescingExecutor",
                        )
                        .launch_queued_up_execution_phase_tasks();
                })
            },
        );
    // PORT: blocking engine. Java's queued execution tasks never run when the analysis of a
    // top-level key never concludes (its evaluation quiesces without the go-ahead); the engine
    // lets the stalled computations go when the evaluation is quiescent (see
    // blaze_skyframe::stall_gate).
    let watched_event_handler: Arc<dyn ExtendedEventHandler> = auto_closeable_watcher;

    // try { ... } finally { clearExecutionStatesSkymeld }
    let executed = (|| -> Result<(EvaluationResult, bool), AnalyzeAndExecuteError> {
        hooks.set_is_building_exclusive_artifacts(false);
        // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:726 SkyframeBuildView.analyzeAndExecuteTargets
        skyframe_executor
            .get_execution()
            .expect("IllegalStateException: the executor was created without execution")
            .prepared
            .resource_manager
            .reset_resource_usage();
        let main_evaluation_result = {
            let _c = blaze_util::profiler::Profiler::instance()
                .profile_info("skyframeExecutor.evaluateBuildDriverKeys");
            // Will be disabled later by the AnalysisOperationWatcher upon conclusion of analysis
            // (`analysis_finished_callback`).
            // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:731 SkyframeBuildView.analyzeAndExecuteTargets
            if let Some(services) = skyframe_executor.get_analysis_services() {
                services.enable_analysis(true);
            }
            let evaluated = evaluate_build_driver_keys(
                skyframe_executor,
                watched_event_handler.clone(),
                &build_driver_ct_keys,
                &build_driver_aspect_keys,
                &workspace_status_artifacts,
                keep_going,
                // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:739 SkyframeBuildView.analyzeAndExecuteTargets
                executors.execution_parallelism(),
                executor.clone(),
                stall_gate.clone(),
            );
            // finally:
            if should_clear_syscall_cache {
                skyframe_executor.clear_syscall_cache();
            }
            // Required for incremental correctness.
            // We unconditionally reset the states here instead of in #analysisFinishedCallback
            // since in case of --nokeep_going & analysis error, the analysis phase is never
            // finished.
            execution_seam::clear_incremental_artifact_conflict_finding_states();
            blaze_sky_exec::build_driver_function::BuildDriverFunction::reset_states();
            execution_seam::set_test_type_resolver(None);
            // These attributes affect whether conflict checking will be done during the next
            // build.
            if should_check_for_conflicts(check_for_action_conflicts, &new_keys, skyframe_executor)
            {
                skyframe_executor.update_conflict_checking_state(|state| {
                    state.largest_top_level_key_set_checked_for_conflicts = new_keys.clone();
                });
            }
            skyframe_executor
                .get_progress_receiver()
                .clear_some_action_lookup_value_evaluated();
            evaluated?
        };

        // The exclusive tests whose analysis succeeded i.e. those that can be run.
        let root_keys: Vec<BuildDriverKey> = build_driver_ct_keys
            .iter()
            .chain(&build_driver_aspect_keys)
            .cloned()
            .collect();
        let exclusive_tests_to_run = hooks.get_exclusive_tests(&main_evaluation_result, &root_keys);
        let continue_with_exclusive_tests = !main_evaluation_result.has_error() || keep_going;
        let mut has_exclusive_tests_error = false;

        if continue_with_exclusive_tests && !exclusive_tests_to_run.is_empty() {
            hooks.set_is_building_exclusive_artifacts(true);
            let execution = skyframe_executor
                .get_execution()
                .expect("IllegalStateException: the executor was created without execution");
            // Run exclusive tests sequentially.
            // TestCompletionValue.keys(exclusiveTestsToRun, topLevelArtifactContext,
            // /* exclusiveTesting= */ true)
            for key in &exclusive_tests_to_run {
                let test_completion_key = blaze_sky_exec::keys::TestCompletionKey {
                    configured_target_key: execution_seam::completion_configured_target_key(
                        skyframe_executor.get_evaluator(),
                        key,
                    )
                    .expect("an exclusive test to run was analyzed"),
                    output_groups: key.output_groups.clone(),
                    context_flags: key.context_flags,
                    exclusive_testing: true,
                };
                // PORT: Java passes executors.executionParallelism() (SkyframeBuildView.java:778);
                // the evaluation takes --jobs from the execution config (the same value), to be
                // threaded after stage 0a's measurements.
                let test_run_result =
                    blaze_buildtool::buildtool::execution_tool::run_exclusive_test_skymeld(
                        skyframe_executor.get_evaluator(),
                        &test_completion_key,
                        &execution.config,
                        &execution.prepared.resource_manager,
                        event_handler.clone(),
                    )?;
                if test_run_result.has_error() {
                    has_exclusive_tests_error = true;
                    detailed_exit_codes.push(
                        skyframe_error_processor::process_errors_with_execution(
                            &test_run_result,
                            skyframe_executor.get_cycles_reporter(),
                            &event_handler,
                            keep_going,
                            skyframe_executor.tracks_state_for_incrementality(),
                            &*skyframe_executor.get_walkable_graph(),
                            bug_reporter,
                            &args.top_level_artifact_context_flags,
                        )?
                        .execution_detailed_exit_code()
                        .cloned(),
                    );
                }
            }
        }

        // Coverage report generation should only be requested after all tests have executed.
        // When --nokeep_going and there's an earlier error, we should skip this and fail fast.
        if (!main_evaluation_result.has_error() && !has_exclusive_tests_error) || keep_going {
            let coverage_report_artifacts = hooks.get_coverage_report_artifacts(
                skyframe_executor,
                &args.build_result_listener.get_analyzed_targets(),
                &args.build_result_listener.get_analyzed_tests(),
            );
            let execution = skyframe_executor
                .get_execution()
                .expect("IllegalStateException: the executor was created without execution");
            // skyframeExecutor.evaluateSkyKeys(eventHandler, Artifact.keys(...), keepGoing):
            // uninterruptible, analysis enabled, under the value lookup lock (as
            // `SkyframeExecutor::evaluate_sky_keys`, with the execution configuration the artifact
            // evaluation needs).
            // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:803 SkyframeBuildView.analyzeAndExecuteTargets
            let additional_artifacts_result = skyframe_executor.call_uninterruptibly(|| {
                let _closer = crate::skyframe_executor::EnableAnalysisScope::new(skyframe_executor);
                let _lock = skyframe_executor.get_package_manager().value_lookup_lock();
                blaze_buildtool::buildtool::execution_tool::evaluate_artifacts(
                    skyframe_executor.get_evaluator(),
                    &coverage_report_artifacts,
                    &execution.config,
                    crate::skyframe_executor::default_thread_count(),
                    event_handler.clone(),
                )
            });
            if additional_artifacts_result.has_error() {
                detailed_exit_codes.push(
                    skyframe_error_processor::process_errors_with_execution(
                        &additional_artifacts_result,
                        skyframe_executor.get_cycles_reporter(),
                        &event_handler,
                        keep_going,
                        skyframe_executor.tracks_state_for_incrementality(),
                        &*skyframe_executor.get_walkable_graph(),
                        bug_reporter,
                        &args.top_level_artifact_context_flags,
                    )?
                    .execution_detailed_exit_code()
                    .cloned(),
                );
            }
        }
        Ok((main_evaluation_result, has_exclusive_tests_error))
    })();
    // finally: No more action execution beyond this point.
    hooks.clear_execution_states_skymeld();
    // clearExecutionStatesSkymeld: cleanUpAfterSingleEvaluationWithActionExecution (the rewind
    // strategy posts PostableActionRewindingStats).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2520 SkyframeExecutor.clearExecutionStatesSkymeld
    if let Some(execution) = skyframe_executor.get_execution() {
        blaze_buildtool::buildtool::execution_tool::clean_up_after_single_evaluation_with_action_execution(
            &execution.prepared.executor,
            &*watched_event_handler,
        );
    }
    // cleanUpAfterSingleEvaluationWithActionExecution: setExecutionProgressReceiver(null).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2511 SkyframeExecutor.cleanUpAfterSingleEvaluationWithActionExecution
    skyframe_executor
        .get_progress_receiver()
        .set_execution_progress_receiver(None);
    // finally: also releases thread locks.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:824 SkyframeBuildView.analyzeAndExecuteTargets
    skyframe_executor
        .get_execution()
        .expect("IllegalStateException: the executor was created without execution")
        .prepared
        .resource_manager
        .reset_resource_usage();
    let (main_evaluation_result, _) = executed?;

    let graph = skyframe_executor.get_walkable_graph();
    let analysis_phase_complete_stats = analysis_phase_complete_stats.lock().clone();
    let build_graph_metrics = build_graph_metrics.lock().clone();
    if !main_evaluation_result.has_error() && detailed_exit_codes.is_empty() {
        let successful_aspects = get_successful_aspect_map(
            graph.as_ref(),
            &main_evaluation_result,
            &build_driver_aspect_keys,
            /* top_level_action_conflict_report= */ None,
        );
        let mut targets_with_configuration: Vec<TargetAndConfiguration> = Vec::new();
        let successful_configured_targets = get_successful_configured_targets(
            graph.as_ref(),
            &main_evaluation_result,
            &build_driver_ct_keys,
            label_target_map,
            &mut targets_with_configuration,
            /* top_level_action_conflict_report= */ None,
        );

        // Java: com/google/devtools/build/lib/skyframe/SkyframeAnalysisAndExecutionResult.java:59 SkyframeAnalysisAndExecutionResult.success
        // Java: com/google/devtools/build/lib/skyframe/SkyframeAnalysisAndExecutionResult.java:32 SkyframeAnalysisAndExecutionResult.<init>
        return Ok(SkyframeAnalysisResult {
            has_loading_error: false,
            has_analysis_error: false,
            has_action_conflicts: false,
            configured_targets: successful_configured_targets,
            aspects: successful_aspects,
            configured_targets_with_action_conflicts: Vec::new(),
            walkable_graph: graph,
            targets_with_configuration,
            build_graph_metrics,
            execution_detailed_exit_code: None,
            analysis_phase_complete_stats,
        });
    }

    let error_processing_result = skyframe_error_processor::process_errors_with_execution(
        &main_evaluation_result,
        skyframe_executor.get_cycles_reporter(),
        &event_handler,
        keep_going,
        skyframe_executor.tracks_state_for_incrementality(),
        &*skyframe_executor.get_walkable_graph(),
        bug_reporter,
        &args.top_level_artifact_context_flags,
    )?;
    detailed_exit_codes.push(
        error_processing_result
            .execution_detailed_exit_code()
            .cloned(),
    );

    let found_action_conflict_in_latest_check =
        !error_processing_result.action_conflicts().is_empty();
    skyframe_executor.update_conflict_checking_state(|state| {
        state.found_action_conflict_in_latest_check = found_action_conflict_in_latest_check;
    });
    let top_level_action_conflict_report = if found_action_conflict_in_latest_check {
        Some(handle_action_conflicts(
            skyframe_executor,
            event_handler.clone(),
            graph.as_ref(),
            ct_keys,
            top_level_aspects_keys,
            top_level_artifact_context,
            keep_going,
            &error_processing_result,
        )?)
    } else {
        None
    };
    let successful_aspects = get_successful_aspect_map(
        graph.as_ref(),
        &main_evaluation_result,
        &build_driver_aspect_keys,
        top_level_action_conflict_report.as_ref(),
    );
    let mut targets_with_configuration: Vec<TargetAndConfiguration> = Vec::new();
    let successful_configured_targets = get_successful_configured_targets(
        graph.as_ref(),
        &main_evaluation_result,
        &build_driver_ct_keys,
        label_target_map,
        &mut targets_with_configuration,
        top_level_action_conflict_report.as_ref(),
    );

    // Collections.max(detailedExitCodes, DetailedExitCodeComparator.INSTANCE): the first of the
    // most important.
    let execution_detailed_exit_code = detailed_exit_codes.into_iter().fold(None, |max, code| {
        blaze_util::DetailedExitCode::choose_more_important_with_first_if_tie(max, code)
    });
    // Java: com/google/devtools/build/lib/skyframe/SkyframeAnalysisAndExecutionResult.java:77 SkyframeAnalysisAndExecutionResult.withErrors
    // Java: com/google/devtools/build/lib/skyframe/SkyframeAnalysisAndExecutionResult.java:32 SkyframeAnalysisAndExecutionResult.<init>
    Ok(SkyframeAnalysisResult {
        has_loading_error: error_processing_result.has_loading_error(),
        // legacy behavior: action conflicts are considered analysis errors.
        has_analysis_error: error_processing_result.has_analysis_error()
            || found_action_conflict_in_latest_check,
        has_action_conflicts: found_action_conflict_in_latest_check,
        configured_targets: successful_configured_targets,
        aspects: successful_aspects,
        configured_targets_with_action_conflicts: Vec::new(),
        walkable_graph: graph,
        targets_with_configuration,
        build_graph_metrics,
        execution_detailed_exit_code,
        analysis_phase_complete_stats,
    })
}

/// The counters of the `AnalysisPhaseCompleteEvent` and the metrics of the
/// `AnalysisGraphStatsEvent` that `analysisFinishedCallback` posts, for their one subscriber
/// (the metrics collector).
///
/// PORT: Blaze's `AnalysisPhaseCompleteEvent` (blaze_buildtool) carries only the number of
/// analyzed targets (the UI's); the two Java events' other contents travel in this one.
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:957 SkyframeBuildView.analysisFinishedCallback
#[derive(Clone, Debug)]
pub struct AnalysisPhaseCompleteStatsEvent {
    pub stats: AnalysisPhaseCompleteStats,
    pub build_graph_metrics: Option<BuildGraphMetrics>,
}

impl blaze_events::Postable for AnalysisPhaseCompleteStatsEvent {}

/// Handles the required steps after all analysis work in this build is done.
///
/// PORT: `AnalysisGraphStatsEvent` and the counters of `AnalysisPhaseCompleteEvent` reach their
/// one subscriber (the metrics collector) through the analysis result
/// (`build_graph_metrics`, `analysis_phase_complete_stats`); the `AnalysisPhaseCompleteEvent`
/// itself (the UI's) is posted here.
///
/// `if (shouldDiscardAnalysisCache) clearAnalysisCache(...)`: the values are cleared here
/// (`crate::skyframe_executor::clear_analysis_cache`); the flags that make the next build
/// discard the analysis cache (`skyframeAnalysisWasDiscarded`, `lastAnalysisDiscarded`) are set
/// when the command gives its graph back (`SkyframeIncrementalState::put_back`).
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:911 SkyframeBuildView.analysisFinishedCallback
#[allow(clippy::too_many_arguments)]
/// `shouldDiscardAnalysisCache`, with what `clearAnalysisCache` needs.
struct ClearAnalysisCache {
    evaluator: std::sync::Weak<blaze_skyframe::Evaluator>,
    tracks_state_for_incrementality: bool,
}

fn analysis_finished_callback(
    should_discard_analysis_cache: Option<ClearAnalysisCache>,
    // `shouldClearSyscallCache ? skyframeExecutor's syscall cache : none`.
    clear_syscall_cache: Option<&dyn blaze_vfs::syscall_cache::SyscallCache>,
    event_bus: &dyn ExtendedEventHandler,
    build_result_listener: &crate::build_result_listener::BuildResultListener,
    walkable_graph: &dyn WalkableGraph,
    // `tracksStateForIncrementality() ? none : memoizingEvaluator` (see
    // `collect_action_lookup_values_in_build`).
    non_incremental_graph: Option<&Evaluator>,
    configured_target_keys: &[ConfiguredTargetKey],
    measured_analysis_time: i64,
    conflict_checking_mode: crate::execution_seam::ConflictCheckingMode,
    evaluated_counts: &(dyn Fn(i64) -> AnalysisPhaseCompleteStats + Send + Sync),
    analysis_phase_complete_stats: &parking_lot::Mutex<Option<AnalysisPhaseCompleteStats>>,
    build_graph_metrics: &parking_lot::Mutex<Option<BuildGraphMetrics>>,
    // The build view's `enableAnalysis` (none for an executor without analysis services).
    analysis_services: Option<&blaze_analysis::analysis_services::AnalysisServices>,
) -> Result<(), Interrupted> {
    if conflict_checking_mode != crate::execution_seam::ConflictCheckingMode::NONE {
        // Now that we have the full picture, it's time to collect the metrics of the whole
        // graph.
        let aspect_keys: Vec<AspectKey> = build_result_listener
            .get_analyzed_aspects()
            .keys()
            .cloned()
            .collect();
        // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:925 SkyframeBuildView.analysisFinishedCallback
        // (InterruptedException leaves the callback: the rest of it does not run)
        let mut build_graph_metrics_builder = collect_action_lookup_values_in_build(
            walkable_graph,
            non_incremental_graph,
            configured_target_keys,
            &aspect_keys,
        )?
        .get_metrics();
        if let Some(incremental_artifact_conflict_finder) =
            crate::execution_seam::get_checker_for_conflict_checking_mode(conflict_checking_mode)
        {
            build_graph_metrics_builder.output_artifact_count =
                incremental_artifact_conflict_finder.get_output_artifact_count();
        }
        // eventBus.post(new AnalysisGraphStatsEvent(buildGraphMetricsBuilder.build()))
        *build_graph_metrics.lock() = Some(build_graph_metrics_builder);
    }

    if let Some(clear) = should_discard_analysis_cache {
        let aspect_keys: Vec<AspectKey> = build_result_listener
            .get_analyzed_aspects()
            .keys()
            .cloned()
            .collect();
        if let Some(evaluator) = clear.evaluator.upgrade() {
            // clearAnalysisCache(buildResultListener.getAnalyzedTargets(),
            //     buildResultListener.getAnalyzedAspects().keySet())
            crate::skyframe_executor::clear_analysis_cache(
                &evaluator,
                &build_result_listener.get_analyzed_targets(),
                &aspect_keys,
                clear.tracks_state_for_incrementality,
            );
        }
    }

    // At this point, it's safe to clear objects related to action conflict checking.
    // Clearing the states here is a performance optimization (reduce peak heap size) and isn't
    // required for correctness.
    crate::execution_seam::clear_incremental_artifact_conflict_finding_states();

    // Clearing the syscall cache here to free up some heap space.
    // TODO(b/273225564) Would this incur more CPU cost for the execution phase cache misses?
    if let Some(syscall_cache) = clear_syscall_cache {
        syscall_cache.clear();
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:954 SkyframeBuildView.analysisFinishedCallback
    if let Some(services) = analysis_services {
        services.enable_analysis(false);
    }

    // eventBus.post(new AnalysisPhaseCompleteEvent(buildResultListener.getAnalyzedTargets(),
    // getEvaluatedCounts(), ..., measuredAnalysisTime, ...))
    let stats = evaluated_counts(measured_analysis_time);
    // getEvaluatedCounts()
    let targets_configured =
        blaze_bep::metrics::metrics_collector::TotalAndConfiguredTargetOnlyMetric::create(
            stats.targets_configured_total,
            stats.targets_configured_configured_targets_only,
        );
    *analysis_phase_complete_stats.lock() = Some(stats.clone());
    event_bus.post(Arc::new(AnalysisPhaseCompleteStatsEvent {
        stats,
        build_graph_metrics: build_graph_metrics.lock().clone(),
    }));
    event_bus.post(Arc::new(
        blaze_buildtool::buildtool::buildevent::AnalysisPhaseCompleteEvent::new(
            build_result_listener
                .get_analyzed_targets()
                .iter()
                .map(|target| target.get_original_label())
                .collect(),
            targets_configured,
            measured_analysis_time,
        ),
    ));
    Ok(())
}

/// Report the appropriate conflicts and return a TopLevelActionConflictReport.
///
/// The TopLevelActionConflictReport is used to determine the set of top level targets that
/// depend on conflicted actions.
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:973 SkyframeBuildView.handleActionConflicts
#[allow(clippy::too_many_arguments)]
fn handle_action_conflicts(
    skyframe_executor: &SkyframeExecutor,
    event_handler: Arc<dyn ExtendedEventHandler>,
    graph: &dyn WalkableGraph,
    ct_keys: &[ConfiguredTargetKey],
    top_level_aspects_keys: &[TopLevelAspectsKey],
    top_level_artifact_context_for_conflict_pruning: &[String],
    keep_going: bool,
    error_processing_result: &skyframe_error_processor::ErrorProcessingResult,
) -> Result<crate::skyframe_executor::TopLevelActionConflictReport, AnalyzeAndExecuteError> {
    // TODO(b/332898055) Unify with the noskymeld code path.
    let handled = (|| -> Result<crate::skyframe_executor::TopLevelActionConflictReport, AnalyzeAndExecuteError> {
        // Here we already have the <TopLevelAspectKey, error> mapping, but what we need to fit
        // into the existing AnalysisFailureEvent is <AspectKey, error>. An extra Skyframe
        // evaluation is required.
        // If the conflict is intra-Aspect, the TopLevelAspectValue would be null and the
        // AspectKey isn't retrievable. It must be supplied via the ErrorProcessingResult.
        let mut effective_top_level_keys_for_conflict_reporting: IndexSet<ActionLookupKeyRef> =
            IndexSet::new();
        effective_top_level_keys_for_conflict_reporting
            .extend(ct_keys.iter().map(|k| ActionLookupKeyRef::new(k.clone())));
        effective_top_level_keys_for_conflict_reporting.extend(
            get_derived_aspect_keys_for_conflict_reporting(graph, top_level_aspects_keys)
                .into_iter()
                .map(ActionLookupKeyRef::new),
        );
        effective_top_level_keys_for_conflict_reporting.extend(
            error_processing_result
                .aspect_keys_for_conflict_reporting()
                .iter()
                .cloned(),
        );
        let effective_top_level_keys_for_conflict_reporting: Vec<ActionLookupKeyRef> =
            effective_top_level_keys_for_conflict_reporting
                .into_iter()
                .collect();
        // In order to determine the set of configured targets transitively error free from
        // action conflict issues, we run a post-processing update() that uses the bad action
        // map.
        // enableAnalysis(true); ... finally { enableAnalysis(false); } (:1008)
        // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:997 SkyframeBuildView.handleActionConflicts
        let analysis_scope = crate::skyframe_executor::EnableAnalysisScope::new(skyframe_executor);
        let top_level_action_conflict_report = skyframe_executor
            .filter_action_conflicts_for_configured_targets_and_aspects(
                event_handler.clone(),
                &effective_top_level_keys_for_conflict_reporting,
                error_processing_result.action_conflicts(),
                top_level_artifact_context_for_conflict_pruning,
            )?;
        drop(analysis_scope);
        report_action_conflict_errors(
            &top_level_action_conflict_report,
            graph,
            &effective_top_level_keys_for_conflict_reporting,
            error_processing_result.action_conflicts(),
            event_handler.as_ref(),
            keep_going,
        )?;
        Ok(top_level_action_conflict_report)
    })();
    // finally
    skyframe_executor.reset_action_conflicts_stored_in_skyframe();
    handled
}

/// The `else if (value.getConfiguredTarget() != null)` branch of the promotion of a
/// conflicting `ConfiguredTargetKey` to the key embedded in its `ConfiguredTarget` (to reflect
/// any transitions or trimming): the embedded key, or `action_lookup_key` as it is when the
/// `ConfiguredTarget` has been cleared (`--discard_analysis_cache`).
///
/// PORT: Blaze only as a function: Java writes the block twice in SkyframeBuildView, in
/// configureTargets (SkyframeBuildView.java:547-549) and in reportActionConflictErrors
/// (:1080-1082); both call sites here use this.
fn promoted_lookup_key(
    value: &ConfiguredTargetValue,
    action_lookup_key: &ActionLookupKeyRef,
) -> ActionLookupKeyRef {
    match value.get_configured_target_or_null() {
        Some(configured_target) => configured_target.get_lookup_key().clone(),
        // It's possible that the ConfiguredTarget has been cleared.
        None => action_lookup_key.clone(),
    }
}

#[cfg(test)]
mod promoted_lookup_key_tests {
    use blaze_analysis::configured_target_value::ConfiguredTargetValue;

    use super::promoted_lookup_key;
    use crate::testing::BuildViewTestCase;

    /// Blaze only: SkyframeBuildView.java:547-549 and :1080-1082. A value whose
    /// ConfiguredTarget is there gives the embedded key; once the ConfiguredTarget has been
    /// cleared, the key stays as it is (no read of the cleared target).
    #[test]
    fn blaze_only_cleared_configured_target_keeps_the_conflicting_key() {
        let mut t = BuildViewTestCase::new();
        t.scratch.file(
            "a/BUILD",
            &[r#"filegroup(name = "x")

filegroup(name = "y")
"#],
        );
        let x = t.get_configured_target("//a:x").expect("//a:x");
        let y = t.get_configured_target("//a:y").expect("//a:y");
        let x_key = x.get_lookup_key().clone();
        let y_key = y.get_lookup_key().clone();
        let value = ConfiguredTargetValue::new(
            x,
            blaze_util::thin_slice::ThinSlice::new(Vec::new()),
            None,
            None,
        );
        assert_eq!(promoted_lookup_key(&value, &y_key), x_key);
        value.clear(true);
        assert!(value.is_cleared());
        assert_eq!(promoted_lookup_key(&value, &y_key), y_key);
    }
}

/// From the `top_level_action_conflict_report`, report the action conflict errors.
///
/// Throw a ViewCreationFailedException in case of --nokeep_going.
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1029 SkyframeBuildView.reportActionConflictErrors
fn report_action_conflict_errors(
    top_level_action_conflict_report: &crate::skyframe_executor::TopLevelActionConflictReport,
    graph: &dyn WalkableGraph,
    effective_top_level_keys_for_conflict_reporting: &[ActionLookupKeyRef],
    action_conflicts: &ActionConflicts,
    event_handler: &dyn ExtendedEventHandler,
    keep_going: bool,
) -> Result<(), AnalyzeAndExecuteError> {
    // ArtifactPrefixConflictExceptions come in pairs, and only one should be reported.
    let mut reported_action_conflict_exceptions: HashSet<String> = HashSet::new();

    // Sometimes a conflicting action can't be traced to a top level target via
    // TopLevelActionConflictReport. We therefore need to print the errors from the conflicts
    // themselves. See SkyframeIntegrationTest#topLevelAspectsAndExtraActionsWithConflict.
    for (_, e) in action_conflicts.entries() {
        if reported_action_conflict_exceptions.insert(e.get_message().to_owned()) {
            e.report_to(event_handler);
            if keep_going {
                event_handler.handle(&Event::warn(format!(
                    "errors encountered while analyzing target '{}': it will not be built",
                    e.get_artifact()
                        .get_owner_label()
                        .map(|l| l.to_string())
                        .unwrap_or_else(|| "null".to_owned())
                )));
            }
        }
    }
    // Report an AnalysisFailureEvent to BEP for the top-level targets with discoverable action
    // conflicts, then finally throw.
    for action_lookup_key in effective_top_level_keys_for_conflict_reporting {
        if top_level_action_conflict_report.is_error_free(action_lookup_key) {
            continue;
        }
        let Some(conflict_exception) =
            top_level_action_conflict_report.get_conflict_exception(action_lookup_key)
        else {
            continue;
        };

        let failed_cause = make_artifact_conflict_analysis_failed_cause(&conflict_exception);
        let failed_cause_failure_detail = conflict_exception.get_failure_detail();
        let mut target_configured = true;
        let mut action_lookup_key = action_lookup_key.clone();
        // Attempt to promote any ConfiguredTargetKey to the one embedded in the ConfiguredTarget
        // to reflect any transitions or trimming.
        if let Some(ct_key) = action_lookup_key
            .as_any()
            .downcast_ref::<ConfiguredTargetKey>()
        {
            // This is a graph lookup instead of an EvaluationResult lookup because Skymeld's
            // EvaluationResult does not contain ConfiguredTargetKey.
            match graph
                .get_value(&SkyKey::new(ct_key.clone()))
                .and_then(|v| v.downcast::<ConfiguredTargetValue>().ok())
            {
                None => target_configured = false,
                Some(value) => {
                    action_lookup_key = promoted_lookup_key(&value, &action_lookup_key);
                }
            }
        }
        if !target_configured {
            let ct_key = action_lookup_key
                .as_any()
                .downcast_ref::<ConfiguredTargetKey>()
                .unwrap_or_else(|| {
                    panic!("ClassCastException: {action_lookup_key} is not a ConfiguredTargetKey")
                })
                .clone();
            event_handler.post(Arc::new(AnalysisFailureEvent::while_analyzing_target(
                ct_key,
                vec![failed_cause],
            )));
        } else {
            event_handler.post(Arc::new(AnalysisFailureEvent::action_conflict(
                &action_lookup_key,
                vec![failed_cause],
            )));
        }

        if !keep_going {
            return Err(AnalyzeAndExecuteError::ViewCreationFailed(
                ViewCreationFailedException::of_cause(
                    failed_cause_failure_detail,
                    conflict_exception.get_message(),
                ),
            ));
        }
    }
    Ok(())
}

/// The derived aspect keys of the top-level aspects keys whose analysis completed: the keys of
/// each `TopLevelAspectsValue`'s map.
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1162 SkyframeBuildView.getDerivedAspectKeysForConflictReporting
fn get_derived_aspect_keys_for_conflict_reporting(
    graph: &dyn WalkableGraph,
    top_level_aspects_keys: &[TopLevelAspectsKey],
) -> Vec<AspectKey> {
    let mut aspect_keys_builder: IndexSet<AspectKey> = IndexSet::new();
    for top_level_aspects_key in top_level_aspects_keys {
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2782 SkyframeExecutor.FailureToRetrieveIntrospectedValueException.FailureToRetrieveIntrospectedValueException
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2786 SkyframeExecutor.FailureToRetrieveIntrospectedValueException.FailureToRetrieveIntrospectedValueException
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2799 SkyframeExecutor.getDoneSkyValueForIntrospection
        // skyframeExecutor.getDoneSkyValueForIntrospection(topLevelAspectsKey)
        match graph
            .get_value(&SkyKey::new(top_level_aspects_key.clone()))
            .and_then(|v| v.downcast::<TopLevelAspectsValue>().ok())
        {
            Some(top_level_aspects_value) => aspect_keys_builder.extend(
                top_level_aspects_value
                    .get_top_level_aspects_map()
                    .keys()
                    .cloned(),
            ),
            // It could happen that the analysis of TopLevelAspectKey wasn't complete: either its
            // own analysis failed, or another error was raise in --nokeep_going mode. In that
            // case, it couldn't be involved in the conflict exception anyway, and we just move
            // on.
            None => {}
        }
    }
    aspect_keys_builder.into_iter().collect()
}

/// The configured targets of the `BuildDriverKey`s with a value (also the skipped ones), and
/// their targets with configuration.
///
/// PORT: the configured target is read from the graph at the key's `ActionLookupKey` (Java reads
/// it from the `BuildDriverValue`, which wraps that value).
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1183 SkyframeBuildView.getSuccessfulConfiguredTargets
fn get_successful_configured_targets(
    graph: &dyn WalkableGraph,
    evaluation_result: &EvaluationResult,
    build_driver_ct_keys: &[BuildDriverKey],
    label_to_target_map: &IndexMap<Label, Target>,
    targets_with_configuration: &mut Vec<TargetAndConfiguration>,
    top_level_action_conflict_report: Option<
        &crate::skyframe_executor::TopLevelActionConflictReport,
    >,
) -> Vec<ConfiguredTarget> {
    let mut cts: Vec<ConfiguredTarget> = Vec::new();
    for bd_ct_key in build_driver_ct_keys {
        if let Some(report) = top_level_action_conflict_report
            && !report.is_error_free(&bd_ct_key.action_lookup_key)
        {
            continue;
        }
        if evaluation_result.get(bd_ct_key).is_none() {
            continue;
        }
        let ct_value = graph
            .get_value(&crate::execution_seam::action_lookup_sky_key(
                &bd_ct_key.action_lookup_key,
            ))
            .and_then(|v| v.downcast::<ConfiguredTargetValue>().ok())
            .unwrap_or_else(|| {
                panic!(
                    "ClassCastException: the value of {} is not a ConfiguredTargetValue",
                    bd_ct_key.action_lookup_key
                )
            });
        let configured_target = ct_value.get_configured_target().clone();
        // ImmutableSet.Builder: configured targets are deduplicated.
        if !cts
            .iter()
            .any(|ct| same_configured_target(ct, &configured_target))
        {
            cts.push(configured_target.clone());
        }

        let configuration = crate::skyframe_executor::get_configuration_from_graph(
            graph,
            configured_target.get_configuration_key().as_ref(),
        );
        let label = bd_ct_key
            .action_lookup_key
            .get_label()
            .expect("the label of a top-level ConfiguredTargetKey");
        targets_with_configuration.push(TargetAndConfiguration::new(
            label_to_target_map
                .get(&label)
                .unwrap_or_else(|| panic!("NullPointerException: target of {label}"))
                .clone(),
            configuration,
        ));
    }
    cts
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1222 SkyframeBuildView.getSuccessfulAspectMap
fn get_successful_aspect_map(
    graph: &dyn WalkableGraph,
    evaluation_result: &EvaluationResult,
    build_driver_aspect_keys: &[BuildDriverKey],
    top_level_action_conflict_report: Option<
        &crate::skyframe_executor::TopLevelActionConflictReport,
    >,
) -> IndexMap<AspectKey, Arc<AspectValue>> {
    // There can't be duplicate Aspects after resolving --aspects, so this is safe.
    let mut aspects: IndexMap<AspectKey, Arc<AspectValue>> = IndexMap::new();
    for bd_aspect_key in build_driver_aspect_keys {
        if let Some(report) = top_level_action_conflict_report
            && !report.is_error_free(&bd_aspect_key.action_lookup_key)
        {
            continue;
        }
        if evaluation_result.get(bd_aspect_key).is_none() {
            // Skip aspects that couldn't be applied to targets.
            continue;
        }
        let top_level_aspects_value = graph
            .get_value(&crate::execution_seam::action_lookup_sky_key(
                &bd_aspect_key.action_lookup_key,
            ))
            .and_then(|v| v.downcast::<TopLevelAspectsValue>().ok())
            .unwrap_or_else(|| {
                panic!(
                    "ClassCastException: the value of {} is not a TopLevelAspectsValue",
                    bd_aspect_key.action_lookup_key
                )
            });
        for (k, v) in top_level_aspects_value.get_top_level_aspects_map() {
            // ImmutableMap.Builder.buildOrThrow
            if aspects.insert(k.clone(), v.clone()).is_some() {
                panic!("IllegalArgumentException: Multiple entries with same key: {k:?}");
            }
        }
    }
    aspects
}

#[cfg(test)]
mod should_check_for_conflicts_tests {
    use super::{ConflictCheckingState, should_check_for_conflicts_with};
    use blaze_actions::ActionLookupKeyRef;
    use indexmap::IndexSet;

    fn keys(labels: &[&str]) -> IndexSet<ActionLookupKeyRef> {
        labels
            .iter()
            .map(|l| {
                ActionLookupKeyRef::new(
                    blaze_analysis::configured_target_key::ConfiguredTargetKey::builder()
                        .set_label(blaze_cmdline::Label::parse_canonical(l).unwrap())
                        .build(),
                )
            })
            .collect()
    }

    // Java SkyframeBuildView.shouldCheckForConflicts on a fresh SkyframeBuildView (empty
    // largestTopLevelKeySetCheckedForConflicts, nothing dirtied, no earlier conflict) and no
    // action lookup value evaluated (e.g. `build //pkg:a.txt` of a source file): true for any
    // non-empty key set, false for none or when the request opts out (analysis review R2-7).
    #[test]
    fn fresh_view_checks_any_non_empty_key_set() {
        let fresh = ConflictCheckingState::default();
        assert!(should_check_for_conflicts_with(
            true,
            &keys(&["//:x"]),
            false,
            false,
            &fresh
        ));
        assert!(!should_check_for_conflicts_with(
            true,
            &keys(&[]),
            false,
            false,
            &fresh
        ));
        assert!(!should_check_for_conflicts_with(
            false,
            &keys(&["//:x"]),
            true,
            true,
            &fresh
        ));
    }

    // The example sequences of the Java comments: after (x y z) was checked without a conflict,
    // a null build of (x z) does not check, (x w) does; an evaluated or dirtied action lookup
    // value or a conflict found in the latest check always checks.
    #[test]
    fn kept_view_checks_only_when_needed() {
        let checked = ConflictCheckingState {
            largest_top_level_key_set_checked_for_conflicts: keys(&["//:x", "//:y", "//:z"]),
            found_action_conflict_in_latest_check: false,
        };
        assert!(!should_check_for_conflicts_with(
            true,
            &keys(&["//:x", "//:z"]),
            false,
            false,
            &checked
        ));
        assert!(should_check_for_conflicts_with(
            true,
            &keys(&["//:x", "//:w"]),
            false,
            false,
            &checked
        ));
        assert!(should_check_for_conflicts_with(
            true,
            &keys(&["//:x"]),
            true,
            false,
            &checked
        ));
        assert!(should_check_for_conflicts_with(
            true,
            &keys(&["//:x"]),
            false,
            true,
            &checked
        ));
        let conflicted = ConflictCheckingState {
            found_action_conflict_in_latest_check: true,
            ..checked
        };
        assert!(should_check_for_conflicts_with(
            true,
            &keys(&["//:x"]),
            false,
            false,
            &conflicted
        ));
    }
}

// OutputArtifactConflictTest (src/test/java/com/google/devtools/build/lib/buildtool) is ported in
// blaze_buildtool_testing `tests/output_artifact_conflict_test.rs`.

#[cfg(test)]
mod evaluated_action_counts_by_mnemonic_tests {
    use super::EvaluatedCounts;
    use blaze_query_engine::java_concurrent_hash_map::JavaConcurrentHashMap;
    use indexmap::IndexMap;
    use std::sync::Arc;

    /// `MetricsCollector.onAnalysisPhaseComplete` then `ActionSummary.actionData`: the
    /// collector's `ConcurrentHashMap` filled in the event's order, its values stably sorted by
    /// executed count (descending).
    fn action_data_order(event_order: &[(String, i32)], executed: &[&str]) -> Vec<String> {
        let mut map = JavaConcurrentHashMap::<String, ()>::new();
        for (mnemonic, _) in event_order {
            map.put_if_absent(mnemonic.clone(), ());
        }
        let mut order: Vec<String> = map.keys().cloned().collect();
        order.sort_by_key(|m| !executed.contains(&m.as_str()));
        order
    }

    // The `blaze test //dvtest:t` (one cc_test) of the server thread, 2026-12-04: the oracle's
    // BEP lists actionData as TestRunner, RepoMappingManifest, SymlinkTree, CppLink,
    // SourceSymlinkManifest, BazelWorkspaceStatusAction, RunfilesTree, CppCompile, then the
    // mnemonics with no executed action (~/.cache/blaze/work/server-5/bep-oracle-test.json).
    // The mnemonics are counted first for the exec tool @bazel_tools//tools/test:collect_coverage
    // (a dependency, so evaluated earlier; oracle aquery in ~/.cache/blaze/work/ea-8/aquery-ws20.txt),
    // then the workspace status, then //dvtest:t.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:211 SkyframeBuildView.getEvaluatedActionCountsByMnemonic
    #[test]
    fn action_data_follows_the_concurrent_hash_map_of_the_analysis_counts() {
        let first_counted = [
            "RepoMappingManifest",
            "SourceSymlinkManifest",
            "SymlinkTree",
            "RunfilesTree",
            "Symlink",
            "BazelWorkspaceStatusAction",
            "TranslateBuildInfo",
            "CppCompile",
            "CppLink",
            "CcStrip",
            "FileWrite",
            "Genrule",
            "ExecutableSymlink",
            "TestRunner",
        ];
        let counts: IndexMap<String, i32> =
            first_counted.iter().map(|m| (m.to_string(), 1)).collect();
        let stats = EvaluatedCounts::with_action_count_by_mnemonic(Arc::new(
            parking_lot::Mutex::new(counts.clone()),
        ))
        .to_stats(0);
        let executed = [
            "TestRunner",
            "RepoMappingManifest",
            "SymlinkTree",
            "CppLink",
            "SourceSymlinkManifest",
            "BazelWorkspaceStatusAction",
            "RunfilesTree",
            "CppCompile",
        ];
        let order = action_data_order(&stats.actions_constructed_by_mnemonic, &executed);
        assert_eq!(&order[..executed.len()], &executed[..]);

        // The first-counted order itself (what the event carried before) puts
        // RepoMappingManifest first: the two share a bin, and the order of a bin after the
        // collector's resize depends on the order the keys arrive in.
        let insertion: Vec<(String, i32)> = counts.into_iter().collect();
        let old = action_data_order(&insertion, &executed);
        assert_eq!(&old[..2], &["RepoMappingManifest", "TestRunner"]);
    }
}

/// Blaze-only tests of `TransitiveActionLookupKeysCollector.collect`'s failure and interrupt
/// paths (SkyframeExecutor.java:4298-4304), with a graph whose every key has no value (Java's
/// `value == null`: the key is skipped). At the pin no Java test covers them.
#[cfg(test)]
mod collect_action_lookup_values_tests {
    use super::collect_action_lookup_values_in_build;
    use blaze_analysis::configured_target_key::ConfiguredTargetKey;
    use blaze_skyframe::{Interrupted, SkyError, SkyKey, SkyValue, WalkableGraph};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Counts the visits; panics in each when `panic_text` is set.
    struct FakeGraph {
        panic_text: Option<&'static str>,
        visits: AtomicUsize,
    }

    impl FakeGraph {
        fn new(panic_text: Option<&'static str>) -> FakeGraph {
            FakeGraph {
                panic_text,
                visits: AtomicUsize::new(0),
            }
        }
    }

    impl WalkableGraph for FakeGraph {
        fn get_value(&self, _key: &SkyKey) -> Option<SkyValue> {
            unreachable!("the traversal reads visit_value_and_direct_deps")
        }
        fn get_successful_values(&self, _keys: &[SkyKey]) -> Vec<(SkyKey, SkyValue)> {
            unreachable!("not read by the traversal")
        }
        fn get_missing_and_exceptions(&self, _keys: &[SkyKey]) -> Vec<(SkyKey, Option<SkyError>)> {
            unreachable!("not read by the traversal")
        }
        fn get_exception(&self, _key: &SkyKey) -> Option<SkyError> {
            unreachable!("not read by the traversal")
        }
        fn is_cycle(&self, _key: &SkyKey) -> bool {
            unreachable!("not read by the traversal")
        }
        fn get_direct_deps(&self, _key: &SkyKey) -> Vec<SkyKey> {
            unreachable!("the traversal reads visit_value_and_direct_deps")
        }
        fn get_reverse_deps(&self, _keys: &[SkyKey]) -> Vec<(SkyKey, Vec<SkyKey>)> {
            unreachable!("not read by the traversal")
        }
        fn visit_value_and_direct_deps(
            &self,
            _key: &SkyKey,
            _visit_dep: &mut dyn FnMut(&SkyKey),
        ) -> Option<SkyValue> {
            self.visits.fetch_add(1, Ordering::SeqCst);
            if let Some(text) = self.panic_text {
                panic!("{text}");
            }
            None
        }
    }

    /// `n` top-level configured target keys: fewer than 64 are visited one after the other,
    /// 64 or more in parallel.
    fn keys(n: usize) -> Vec<ConfiguredTargetKey> {
        (0..n)
            .map(|i| {
                ConfiguredTargetKey::builder()
                    .set_label(blaze_cmdline::Label::parse_canonical(&format!("//p:t{i}")).unwrap())
                    .build()
            })
            .collect()
    }

    fn run(graph: &FakeGraph, roots: usize) -> Result<(), Interrupted> {
        collect_action_lookup_values_in_build(graph, None, &keys(roots), &[]).map(|_| ())
    }

    /// The panic text of `f`.
    fn panic_text(f: impl FnOnce()) -> String {
        let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
            .expect_err("the traversal should fail");
        blaze_util::uncaught_exception::panic_message(&*payload)
    }

    /// Java's chain as read (not oracle-checked: no way was found to make a visit throw on the
    /// oracle): SkyframeExecutor.java:4302-4303 wraps the `ExecutionException` of `future.get()`
    /// (whose message is its cause's `toString`) in an `IllegalStateException`; the task's
    /// throwable is the last cause. Without stack frames.
    const EXPECTED_FAILURE: &str = "IllegalStateException: Error collecting transitive ActionLookupValues\n\
        Caused by: java.util.concurrent.ExecutionException: IllegalStateException: visit failed\n\
        Caused by: IllegalStateException: visit failed";

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4302 SkyframeExecutor.TransitiveActionLookupKeysCollector.collect
    #[test]
    fn blaze_only_a_failing_visit_is_wrapped_as_in_java_one_after_the_other() {
        let graph = FakeGraph::new(Some("IllegalStateException: visit failed"));
        assert_eq!(
            panic_text(|| {
                let _ = run(&graph, 1);
            }),
            EXPECTED_FAILURE
        );
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4302 SkyframeExecutor.TransitiveActionLookupKeysCollector.collect
    #[test]
    fn blaze_only_a_failing_visit_is_wrapped_as_in_java_in_parallel() {
        let graph = FakeGraph::new(Some("IllegalStateException: visit failed"));
        assert_eq!(
            panic_text(|| {
                let _ = run(&graph, 64);
            }),
            EXPECTED_FAILURE
        );
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4300 SkyframeExecutor.TransitiveActionLookupKeysCollector.collect
    #[test]
    fn blaze_only_a_pending_interrupt_ends_the_traversal_one_after_the_other() {
        let graph = FakeGraph::new(None);
        blaze_shell::thread_interrupt::interrupt_current();
        let result = run(&graph, 1);
        // The interrupt is consumed (Java's InterruptedException clears the status).
        let still_set = blaze_shell::thread_interrupt::interrupted();
        assert_eq!(result, Err(Interrupted));
        assert!(!still_set);
        assert_eq!(graph.visits.load(Ordering::SeqCst), 0);
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4300 SkyframeExecutor.TransitiveActionLookupKeysCollector.collect
    #[test]
    fn blaze_only_a_pending_interrupt_ends_the_traversal_in_parallel() {
        let graph = FakeGraph::new(None);
        blaze_shell::thread_interrupt::interrupt_current();
        let result = run(&graph, 64);
        let still_set = blaze_shell::thread_interrupt::interrupted();
        assert_eq!(result, Err(Interrupted));
        assert!(!still_set);
        assert_eq!(graph.visits.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn blaze_only_without_an_interrupt_every_root_is_visited() {
        for n in [1, 64] {
            let graph = FakeGraph::new(None);
            assert_eq!(run(&graph, n), Ok(()));
            assert_eq!(graph.visits.load(Ordering::SeqCst), n);
        }
    }
}
