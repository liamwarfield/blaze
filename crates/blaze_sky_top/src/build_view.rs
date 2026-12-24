//! Port of the analysis-only part of `analysis/BuildView.java` (`update`, `createResult`,
//! `createAnalysisFailureDetail`) and `analysis/AnalysisResult.java`.
//!
//! PORT: test partitioning by exclusivity and the package roots of `createResult` are not
//! computed here: they belong to the build driver. `AnalysisResult` carries what the
//! analysis-only commands (cquery, aquery) read, and the artifacts to build
//! (`getArtifactsToBuild`: the extra actions, the coverage artifacts and the workspace status
//! artifacts).
//!
//! PORT: incompatible top-level targets. Java has two paths. Without the execution phase
//! (`includeExecutionPhase` false: cquery, aquery, `--nobuild`,
//! `--noexperimental_merged_skyframe_analysis_execution`) `BuildView.update` runs
//! `TopLevelConstraintSemantics` itself. With Skymeld (the default of `build` and `test`)
//! `analyzeAndExecuteTargets` evaluates one `BuildDriverKey` per top-level target and
//! `BuildDriverFunction` does the check (`execution_seam`), an explicitly requested incompatible
//! target being an error of that key that `SkyframeErrorProcessor.processErrors` reports; the
//! skipped targets are then the `BuildResultListener`'s (`TopLevelTargetSkippedEvent`).

use std::sync::Arc;

use blaze_analysis::aspect_key_creator::AspectKey;
use blaze_analysis::aspect_key_creator::{AspectKeyCreator, TopLevelAspectsKey};
use blaze_analysis::aspect_value::AspectValue;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configured_target_key::ConfiguredTargetKey;
use blaze_analysis::constraints::top_level_constraint_semantics::{
    TargetLookup, TargetLookupException, TopLevelConstraintSemantics,
};
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_build_config::build_configuration_value::TopLevelConfigRequestedEvent;
use blaze_build_config::build_options::BuildOptions;
use blaze_build_config::fragment::InvalidConfigurationException;
use blaze_cmdline::repository_name::MAIN;
use blaze_cmdline::{Label, LabelRepoContextImpl, RepositoryMapping};
use blaze_events::{Event, ExtendedEventHandler};
use blaze_packages::aspect::{AspectClass, StarlarkAspectClass};
use blaze_packages::target::Target;
use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
use blaze_sky_loading::package_manager::RepositoryMappingResolutionOrInterrupted;
use blaze_skyframe::WalkableGraph;
use indexmap::{IndexMap, IndexSet};

use crate::skyframe_build_view::{self, ConfigureTargetsError, SkyframeAnalysisResult};
use crate::skyframe_error_processor::ViewCreationFailedException;
use crate::skyframe_executor::{SkyframeExecutor, TargetAndConfiguration};
use crate::target_pattern_phase::TargetPatternPhaseValue;

/// Return value for `BuildView.update`.
// Java: com/google/devtools/build/lib/analysis/AnalysisResult.java:36 AnalysisResult
pub struct AnalysisResult {
    configuration: Arc<BuildConfigurationValue>,
    targets_to_build: Vec<ConfiguredTarget>,
    targets_to_test: Option<Vec<ConfiguredTarget>>,
    targets_to_skip: Vec<ConfiguredTarget>,
    aspects: IndexMap<AspectKey, Arc<AspectValue>>,
    /// The `TopLevelAspectsKey`s `BuildView.update` analyzed (Java's `aspectKeys`, passed on to
    /// `SkyframeBuildView.analyzeAndExecuteTargets`).
    top_level_aspects_keys: Vec<TopLevelAspectsKey>,
    failure_detail: Option<FailureDetail>,
    walkable_graph: Arc<dyn WalkableGraph>,
    top_level_targets_with_configs: Vec<TargetAndConfiguration>,
    /// The counters of the `AnalysisPhaseCompleteEvent`.
    analysis_phase_complete_stats: AnalysisPhaseCompleteStats,
    /// Whether the `AnalysisPhaseCompleteEvent` was posted: always without merged analysis and
    /// execution; with it, when the analysis of every top-level key concluded
    /// (`SkyframeBuildView.analysisFinishedCallback`).
    analysis_phase_complete_event_posted: bool,
    /// `AnalysisAndExecutionResult.getExecutionDetailedExitCode()`: the most important execution
    /// exit code of a `--keep_going` build with merged analysis and execution.
    execution_detailed_exit_code: Option<blaze_util::DetailedExitCode>,
    /// The `AnalysisGraphStatsEvent`'s metrics (`None`: conflicts were not checked, no event).
    build_graph_metrics: Option<blaze_protos::build_event_stream::build_metrics::BuildGraphMetrics>,
    /// The number of top-level keys the analysis was asked for: the configured target keys and
    /// the top-level aspect keys (Java's `topLevelKeys` of
    /// `SkyframeBuildView.analyzeAndExecuteTargets`).
    top_level_key_count: usize,
    /// `artifactsToBuild` (an `ImmutableSet`: first-insertion order).
    artifacts_to_build: IndexSet<blaze_actions::Artifact>,
}

impl AnalysisResult {
    /// The analysis phase's counters (Java `AnalysisPhaseCompleteEvent`'s).
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:253 BuildView.update
    pub fn get_analysis_phase_complete_stats(&self) -> &AnalysisPhaseCompleteStats {
        &self.analysis_phase_complete_stats
    }

    /// Whether the analysis was asked for any top-level key (configured target or top-level
    /// aspect). With merged analysis and execution, Java's `AnalysisOperationWatcher` runs
    /// `analysisFinishedCallback` (which posts `AnalysisGraphStatsEvent` and
    /// `AnalysisPhaseCompleteEvent`) when the last of these keys concludes its analysis: never
    /// when there is none.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:695 SkyframeBuildView.analyzeAndExecuteTargets
    // Java: com/google/devtools/build/lib/analysis/AnalysisOperationWatcher.java:70 AnalysisOperationWatcher.handleTopLevelEntityAnalysisConcluded
    pub fn has_top_level_keys(&self) -> bool {
        self.top_level_key_count > 0
    }

    /// See the field.
    pub fn analysis_phase_complete_event_posted(&self) -> bool {
        self.analysis_phase_complete_event_posted
    }

    // Java: com/google/devtools/build/lib/analysis/AnalysisAndExecutionResult.java:68 AnalysisAndExecutionResult.getExecutionDetailedExitCode
    pub fn get_execution_detailed_exit_code(&self) -> Option<&blaze_util::DetailedExitCode> {
        self.execution_detailed_exit_code.as_ref()
    }

    /// The `BuildGraphMetrics` of the `AnalysisGraphStatsEvent` (`None` when the analysis did not
    /// check for action conflicts, so no event was posted).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:454 SkyframeBuildView.configureTargets
    pub fn get_build_graph_metrics(
        &self,
    ) -> Option<&blaze_protos::build_event_stream::build_metrics::BuildGraphMetrics> {
        self.build_graph_metrics.as_ref()
    }

    // Java: com/google/devtools/build/lib/analysis/AnalysisResult.java:77 AnalysisResult.getConfiguration
    pub fn get_configuration(&self) -> &Arc<BuildConfigurationValue> {
        &self.configuration
    }

    /// Returns artifacts to build: the extra actions, the coverage artifacts and the workspace
    /// status artifacts (not the targets' own outputs).
    // Java: com/google/devtools/build/lib/analysis/AnalysisResult.java:117 AnalysisResult.getArtifactsToBuild
    pub fn get_artifacts_to_build(&self) -> &IndexSet<blaze_actions::Artifact> {
        &self.artifacts_to_build
    }

    /// Returns the configured targets to build.
    // Java: com/google/devtools/build/lib/analysis/AnalysisResult.java:84 AnalysisResult.getTargetsToBuild
    pub fn get_targets_to_build(&self) -> &[ConfiguredTarget] {
        &self.targets_to_build
    }

    /// Returns the configured targets to run as tests, or `None` if testing was not requested.
    // Java: com/google/devtools/build/lib/analysis/AnalysisResult.java:103 AnalysisResult.getTargetsToTest
    pub fn get_targets_to_test(&self) -> Option<&[ConfiguredTarget]> {
        self.targets_to_test.as_deref()
    }

    // Java: com/google/devtools/build/lib/analysis/AnalysisResult.java:113 AnalysisResult.getTargetsToSkip
    pub fn get_targets_to_skip(&self) -> &[ConfiguredTarget] {
        &self.targets_to_skip
    }

    // Java: com/google/devtools/build/lib/analysis/AnalysisResult.java:135 AnalysisResult.getFailureDetail
    pub fn get_failure_detail(&self) -> Option<&FailureDetail> {
        self.failure_detail.as_ref()
    }

    /// The graph the analysis ran in (Java: `SkyframeAnalysisResult.getWalkableGraph`).
    pub fn get_walkable_graph(&self) -> &Arc<dyn WalkableGraph> {
        &self.walkable_graph
    }

    /// Replaces the graph the result reads (the test harness, at the end of its command: see
    /// `HarnessWalkableGraph` in `testing::build_view_test_case`).
    ///
    /// PORT: no Java counterpart (Blaze's unshared-graph check; Java's result keeps its graph,
    /// BuildView.java:713).
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn set_walkable_graph(&mut self, walkable_graph: Arc<dyn WalkableGraph>) {
        self.walkable_graph = walkable_graph;
    }

    // Java: com/google/devtools/build/lib/analysis/AnalysisResult.java:204 AnalysisResult.getTopLevelTargetsWithConfigs
    pub fn get_top_level_targets_with_configs(&self) -> &[TargetAndConfiguration] {
        &self.top_level_targets_with_configs
    }

    /// Returns aspects of configured targets to build.
    ///
    /// If this list is empty, build the targets returned by `getTargetsToBuild()`. Otherwise,
    /// only build these aspects of the targets returned by `getTargetsToBuild()`.
    // Java: com/google/devtools/build/lib/analysis/AnalysisResult.java:94 AnalysisResult.getAspectsMap
    pub fn get_aspects_map(&self) -> &IndexMap<AspectKey, Arc<AspectValue>> {
        &self.aspects
    }

    /// The `TopLevelAspectsKey`s of the request, in order: the keys Java's `BuildView.update`
    /// hands `SkyframeBuildView.analyzeAndExecuteTargets` for its
    /// `BuildDriverKey.ofTopLevelAspect`s (`execution_seam::build_driver_aspect_keys`).
    ///
    /// PORT: Java's `AnalysisResult` does not carry them; Blaze runs the execution phase after
    /// `BuildView.update` returns, so the keys travel with the result.
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:372 BuildView.update
    pub fn get_top_level_aspects_keys(&self) -> &[TopLevelAspectsKey] {
        &self.top_level_aspects_keys
    }
}

/// What `BuildView.update` throws.
#[derive(Debug, Clone, thiserror::Error)]
pub enum BuildViewError {
    #[error("{message}")]
    ViewCreationFailed {
        message: String,
        failure_detail: FailureDetail,
    },
    #[error("{}", .0.get_message())]
    InvalidConfiguration(InvalidConfigurationException),
    #[error("interrupted")]
    Interrupted,
    /// `BuildFailedException` / `TestExecException` of the execution phase (merged analysis
    /// and execution).
    #[error("{0:?}")]
    Execution(crate::skyframe_error_processor::RethrownException),
    /// What `executionSetupCallback.prepareForExecution()` throws (`AbruptExitException`,
    /// `InterruptedException`), as `BuildTool` reports it.
    #[error("{0}")]
    BuildTool(Box<crate::build_tool::BuildToolError>),
}

impl From<ConfigureTargetsError> for BuildViewError {
    fn from(e: ConfigureTargetsError) -> Self {
        match e {
            ConfigureTargetsError::Interrupted => BuildViewError::Interrupted,
            ConfigureTargetsError::ViewCreationFailed {
                message,
                failure_detail,
            } => BuildViewError::ViewCreationFailed {
                message,
                failure_detail,
            },
        }
    }
}

/// The parameters of `BuildView.update` that the analysis-only path reads.
pub struct BuildViewUpdateOptions {
    pub keep_going: bool,
    pub check_for_action_conflicts: bool,
    /// `--aspects`.
    pub aspects: Vec<String>,
    /// `explicitTargetPatterns`: the labels of the target patterns of the command line that name
    /// single targets (`AnalysisPhaseRunner.getExplicitTargetPatterns`).
    pub explicit_target_patterns: IndexSet<Label>,
    /// `skipIncompatibleExplicitTargets` (`AnalysisOptions.skipIncompatibleExplicitTargets`).
    pub skip_incompatible_explicit_targets: bool,
    /// `reportIncompatibleTargets` (`BuildRequest.reportIncompatibleTargets()`).
    pub report_incompatible_targets: bool,
    /// `includeExecutionPhase`: the request merges analysis and execution in Java
    /// (`CommandEnvironment.withMergedAnalysisAndExecutionSourceOfTruth()`, Skymeld).
    pub include_execution_phase: bool,
    /// `viewOptions.extraActionTopLevelOnly` (`--experimental_extra_action_top_level_only`).
    pub extra_action_top_level_only: bool,
    /// `viewOptions.extraActionFilter` (`--experimental_extra_action_filter`).
    pub extra_action_filter: blaze_optdefs::common::regex_filter::RegexFilter,
    /// `BuildView.memoizedGetCoverageArtifactsHelper` over the `BuildView`'s
    /// `coverageReportActionFactory` (`None`: Java's null factory, no coverage artifacts).
    ///
    /// PORT: Blaze has no `BuildView` object to hold the command's factory and the memo; the
    /// command passes the memoized helper (Java builds the `BuildView` with
    /// `env.getRuntime().getCoverageReportActionFactory(request)`, AnalysisPhaseRunner.java:391).
    pub coverage_artifacts: Option<CoverageArtifactsHelper>,
}

/// `memoizedGetCoverageArtifactsHelper(configuredTargets, allTargetsToTest, eventHandler,
/// eventBus)`: the coverage report artifacts of the build, computed once per command.
// Java: com/google/devtools/build/lib/analysis/BuildView.java:941 BuildView.memoizedGetCoverageArtifactsHelper
pub type CoverageArtifactsHelper = Arc<
    dyn Fn(
            &SkyframeExecutor,
            &[ConfiguredTarget],
            Option<&[ConfiguredTarget]>,
            &Arc<dyn ExtendedEventHandler>,
        ) -> Vec<blaze_actions::Artifact>
        + Send
        + Sync,
>;

/// The BuildView is Bazel's main analysis entry point.
// Java: com/google/devtools/build/lib/analysis/BuildView.java:216 BuildView.update
/// `eventBus.post(topLevelConfig.toBuildEvent())` of `BuildView.update`: the top-level
/// configuration, whose build event the command's build event stream builds
/// (`BuildConfigurationValue.toBuildEvent`).
// Java: com/google/devtools/build/lib/analysis/BuildView.java:350 BuildView.update
#[derive(Clone, Debug)]
pub struct TopLevelConfigurationEvent {
    pub configuration: Arc<BuildConfigurationValue>,
}

impl blaze_events::Postable for TopLevelConfigurationEvent {}

/// The top-level options trimmed of `TestConfiguration.TestOptions` (by
/// `TestTrimmingTransition.INSTANCE`).
// Java: com/google/devtools/build/lib/analysis/BuildView.java:981 BuildView.getTopLevelConfigurationTrimmedOfTestOptions
pub fn get_top_level_configuration_trimmed_of_test_options(
    build_options: &BuildOptions,
    event_handler: &dyn ExtendedEventHandler,
) -> Result<BuildOptions, BuildViewError> {
    blaze_analysis::config::transitions::patch_test_trimming_instance(build_options, event_handler)
        // InterruptedException out of getPatchedOptions.
        .map_err(
            |blaze_build_config::starlark_transition::TransitionInterrupted| {
                BuildViewError::Interrupted
            },
        )
}

/// `new TargetConfiguredEvent(target, configuration)` as `BuildDriverFunction
/// .announceTopLevelConfiguredTargetAnalyzed` posts it (the merged analysis and execution path):
/// the target of the configured target's original label and the configuration of its key.
///
/// PORT: the event's class lives in blaze_bep, which this crate does not depend on; the build
/// event stream converts this one (blaze_runtime commands/bep.rs).
// Java: com/google/devtools/build/lib/skyframe/BuildDriverFunction.java:415 BuildDriverFunction.announceTopLevelConfiguredTargetAnalyzed
#[derive(Clone, Debug)]
pub struct TopLevelTargetConfiguredEvent {
    pub target: Target,
    pub configuration: Option<Arc<BuildConfigurationValue>>,
    /// PORT: not in Java's event. The configured target the event announces, and the target of
    /// its `getLabel()` (an alias's actual target): what the target's `TargetCompleteEvent`
    /// reads of its `ConfiguredTargetAndData`, which the build event stream records here.
    pub configured_target: Option<ConfiguredTarget>,
    pub actual_target: Option<Target>,
}

impl blaze_events::Postable for TopLevelTargetConfiguredEvent {}

/// The `finally` of `BuildView.update`'s analysis: `skyframeBuildView
/// .clearInvalidatedActionLookupKeys()` when dropped.
struct ClearInvalidatedActionLookupKeys<'a>(&'a SkyframeExecutor);

impl Drop for ClearInvalidatedActionLookupKeys<'_> {
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1442 SkyframeBuildView.clearInvalidatedActionLookupKeys
    fn drop(&mut self) {
        self.0
            .get_progress_receiver()
            .clear_invalidated_action_lookup_keys();
    }
}

pub fn update(
    skyframe_executor: &SkyframeExecutor,
    loading_result: &TargetPatternPhaseValue,
    target_options: &Arc<BuildOptions>,
    options: &BuildViewUpdateOptions,
    executors: &dyn blaze_util::concurrent::quiescing_executors::QuiescingExecutors,
    event_handler: Arc<dyn ExtendedEventHandler>,
) -> Result<AnalysisResult, BuildViewError> {
    update_with_aspects_parameters(
        skyframe_executor,
        loading_result,
        target_options,
        options,
        &IndexMap::new(),
        executors,
        event_handler,
    )
}

/// [`update`] with Java's `aspectsParameters` argument (`BuildRequest.getAspectsParameters()`,
/// `--aspects_parameters`).
///
/// PORT: a separate entry point rather than a field of [`BuildViewUpdateOptions`], so that the
/// callers that build the options literally keep compiling; [`update`] passes no parameters
/// (`ImmutableMap.of()`).
// Java: com/google/devtools/build/lib/analysis/BuildView.java:216 BuildView.update
pub fn update_with_aspects_parameters(
    skyframe_executor: &SkyframeExecutor,
    loading_result: &TargetPatternPhaseValue,
    target_options: &Arc<BuildOptions>,
    options: &BuildViewUpdateOptions,
    aspects_parameters: &IndexMap<String, String>,
    executors: &dyn blaze_util::concurrent::quiescing_executors::QuiescingExecutors,
    event_handler: Arc<dyn ExtendedEventHandler>,
) -> Result<AnalysisResult, BuildViewError> {
    update_with_execution(
        skyframe_executor,
        loading_result,
        target_options,
        options,
        aspects_parameters,
        /* execution= */ None,
        executors,
        event_handler,
    )
}

/// [`update_with_aspects_parameters`] with the arguments of a build with merged analysis and
/// execution (`includeExecutionPhase`): Java's `executionSetupCallback`,
/// `buildConfigurationCreatedCallback`, `buildResultListener`, `buildDriverKeyTestContext`,
/// `skymeldAnalysisOverlapPercentage` and the view options that path reads.
// Java: com/google/devtools/build/lib/analysis/BuildView.java:216 BuildView.update
pub fn update_with_execution(
    skyframe_executor: &SkyframeExecutor,
    loading_result: &TargetPatternPhaseValue,
    target_options: &Arc<BuildOptions>,
    options: &BuildViewUpdateOptions,
    aspects_parameters: &IndexMap<String, String>,
    execution: Option<&skyframe_build_view::MergedAnalysisAndExecutionArgs<'_>>,
    executors: &dyn blaze_util::concurrent::quiescing_executors::QuiescingExecutors,
    event_handler: Arc<dyn ExtendedEventHandler>,
) -> Result<AnalysisResult, BuildViewError> {
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:247 BuildView.update
    blaze_util::server_logger::info(
        "com.google.devtools.build.lib.analysis.BuildView",
        "update",
        "Starting analysis",
    );
    // AnalysisPhaseRunner.runAnalysisPhase: Stopwatch timer = Stopwatch.createStarted().
    // PORT: the analysis timer runs over BuildView.update (Java starts it just before).
    let timer = std::time::Instant::now();
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:248 BuildView.update
    poll_interrupted_status()?;
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:250 BuildView.update
    skyframe_executor.reset_progress_receiver();
    let label_to_target_map = construct_label_to_target_map(skyframe_executor, loading_result);
    // eventBus.post(new AnalysisPhaseStartedEvent(labelToTargetMap.values())): its subscriber is
    // the MetricsCollector (numAnalyses), on both paths.
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:253 BuildView.update
    event_handler.post(Arc::new(
        blaze_analysis::analysis_phase_started_event::AnalysisPhaseStartedEvent::new(
            label_to_target_map.values().cloned(),
        ),
    ));

    // Configuration creation.
    // TODO(gregce): Consider dropping this phase and passing on-the-fly target / exec configs as
    // needed. This requires cleaning up the invalidation in SkyframeBuildView.setConfigurations.
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:272 BuildView.update
    let create_configurations = blaze_util::profiler::Profiler::instance().profile(
        blaze_util::profiler::ProfilerTask::INFO,
        "createConfigurations",
    );
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:273 BuildView.update
    skyframe_executor
        .should_discard_analysis_cache(target_options, event_handler.as_ref())
        .map_err(BuildViewError::InvalidConfiguration)?;
    skyframe_executor
        .set_baseline_configuration(target_options, event_handler.clone())
        .map_err(|e| match e {
            crate::skyframe_executor::AdjustForExecError::InvalidConfiguration(e) => {
                BuildViewError::InvalidConfiguration(e)
            }
            // InterruptedException out of setBaselineConfiguration.
            crate::skyframe_executor::AdjustForExecError::Interrupted => {
                BuildViewError::Interrupted
            }
        })?;
    let top_level_config = skyframe_executor
        .create_configuration(
            event_handler.clone(),
            target_options.clone(),
            options.keep_going,
        )
        .map_err(BuildViewError::InvalidConfiguration)?;
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:282 BuildView.update
    if let Some(incremental) = skyframe_executor.incremental_state() {
        let mut skyfocus = incremental.skyfocus();
        if skyfocus.state.enabled {
            let build_config_changed = skyfocus
                .state
                .build_configuration
                .as_ref()
                .is_some_and(|c| **c != *top_level_config);
            if build_config_changed {
                use blaze_optdefs::command::skyfocus_options::FrontierViolationCheck;
                let check = skyfocus
                    .state
                    .options
                    .as_ref()
                    .expect("options of an enabled SkyfocusState")
                    .frontier_violation_check;
                match check {
                    FrontierViolationCheck::WARN => event_handler.handle(&Event::warn(
                        "Skyfocus: detected changes to the build configuration, will be \
                         discarding the analysis cache.",
                    )),
                    FrontierViolationCheck::STRICT => {
                        return Err(BuildViewError::BuildTool(Box::new(
                            crate::build_tool::BuildToolError::Exit(blaze_query_engine::DetailedExitCode::of(
                                FailureDetail {
                                    message: "Skyfocus: detected changes to the build \
                                              configuration. This is not allowed in a focused \
                                              build. Either clean to reset the build, or set \
                                              --experimental_frontier_violation_check=warn to \
                                              perform a full reanalysis instead of failing the \
                                              build."
                                        .to_owned(),
                                    category: Some(
                                        blaze_protos::failure_details::failure_detail::Category::Skyfocus(
                                            blaze_protos::failure_details::Skyfocus {
                                                code: blaze_protos::failure_details::skyfocus::Code::ConfigurationChange
                                                    as i32,
                                            },
                                        ),
                                    ),
                                },
                            )),
                        )));
                    }
                    FrontierViolationCheck::DISABLED_FOR_TESTING => {
                        panic!("IllegalStateException: disallowed; not in test.")
                    }
                }
            }
            skyfocus.state.build_configuration = Some(top_level_config.clone());
            skyfocus.state.forced_rerun = build_config_changed;
        }
    }
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:321 BuildView.update
    let top_level_configuration_trimmed_of_test_options =
        get_top_level_configuration_trimmed_of_test_options(
            top_level_config.get_options(),
            event_handler.as_ref(),
        )?;
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:323 BuildView.update
    event_handler.post(Arc::new(TopLevelConfigRequestedEvent::new(
        top_level_config.clone(),
        top_level_configuration_trimmed_of_test_options,
    )));
    drop(create_configurations);
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:327 BuildView.update
    if let Some(execution) = execution {
        execution
            .hooks
            .build_configuration_created(&top_level_config);
    }
    // PORT: skipped, remote analysis caching, out of scope (docs/not-ported.md, row "remote
    // analysis caching", 2026-12-04): Java :329-:336, its use of the trimmed options.
    // MakeEnvironmentEvent is not posted: no module subscribes to it (blaze_analysis lib.rs).
    // skyframeBuildView.setConfiguration(topLevelConfig, targetOptions,
    // shouldDiscardAnalysisCache).
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:347 BuildView.update
    skyframe_executor.set_configuration(target_options);
    // eventBus.post(topLevelConfig.toBuildEvent()): the build event stream converts it.
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:350 BuildView.update
    event_handler.post(Arc::new(TopLevelConfigurationEvent {
        configuration: top_level_config.clone(),
    }));
    // Java: SkyframeBuildView.setConfiguration
    if let Some(services) = skyframe_executor.get_analysis_services() {
        services
            .artifact_factory
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1750 SkyframeExecutor.setSiblingDirectoryLayout
            .set_sibling_repository_layout(top_level_config.sibling_repository_layout());
    }

    // Lightly chastize the user for disabling visibility checking. (Previously, we spammed them
    // for every visibility failure; #16767.)
    // Java: BuildConfigurationValue.checkVisibility() (CoreOptions.checkVisibility).
    if !top_level_config
        .get_options()
        .get::<blaze_optdefs::fragment::core_options::CoreOptions>()
        .expect("CoreOptions")
        .check_visibility
    {
        event_handler.handle(&Event::warn(
            "This build has globally disabled target visibility checking (--nocheck_visibility).",
        ));
    }

    let configuration_key = top_level_config.get_key();
    let top_level_ct_keys: Vec<ConfiguredTargetKey> = label_to_target_map
        .keys()
        .map(|label| {
            ConfiguredTargetKey::builder()
                .set_label(label.clone())
                .set_configuration_key(Some(configuration_key.clone()))
                .build()
        })
        .collect();

    let aspect_keys = create_top_level_aspect_keys(
        skyframe_executor,
        &options.aspects,
        aspects_parameters,
        &label_to_target_map
            .keys()
            .cloned()
            .collect::<IndexSet<Label>>(),
        &top_level_config,
        options.keep_going,
        event_handler.clone(),
    )?;

    // PORT: ArtifactFactory.noteAnalysisStarting only resets incremental state.
    let mut targets_to_skip: Vec<ConfiguredTarget> = Vec::new();
    // try { ... } finally { skyframeBuildView.clearInvalidatedActionLookupKeys(); }: the guard
    // clears them however the analysis ends (an error returns early with `?`).
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:437 BuildView.update
    let clear_invalidated_action_lookup_keys = ClearInvalidatedActionLookupKeys(skyframe_executor);
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:382 BuildView.update
    let mut skyframe_analysis_result = if options.include_execution_phase {
        let execution = execution.unwrap_or_else(|| {
            panic!("NullPointerException: the execution callbacks of a merged build")
        });
        // skyframeExecutor.setExtraActionFilter(viewOptions.extraActionFilter)
        if let Some(services) = skyframe_executor.get_analysis_services() {
            *services.extra_action_filter.write() = execution.extra_action_filter.clone();
        }
        // PORT: setRuleContextConstraintSemantics: BuildDriverFunction's compatibility check
        // (the seam) calls TopLevelConstraintSemantics, whose semantics are the rule class
        // provider's in Blaze.
        // We wait until now to setup for execution, in case the artifact factory was reset
        // due to a config change.
        {
            let _c = blaze_util::profiler::Profiler::instance().profile_info("prepareForExecution");
            execution
                .hooks
                .prepare_for_execution(skyframe_executor)
                .map_err(|e| BuildViewError::BuildTool(Box::new(e)))?;
        }
        skyframe_build_view::analyze_and_execute_targets(
            skyframe_executor,
            event_handler.clone(),
            &top_level_ct_keys,
            &aspect_keys,
            loading_result.get_tests_to_run_labels(),
            &label_to_target_map,
            &options.explicit_target_patterns,
            // BuildView.update hands on its bugReporter parameter (BuildView.java:231, :430);
            // the executor's field holds the same reporter (root's ruling, #13).
            &**skyframe_executor.get_bug_reporter(),
            options.keep_going,
            options.skip_incompatible_explicit_targets,
            options.check_for_action_conflicts,
            executors,
            execution,
        )
        .map_err(|e| match e {
            skyframe_build_view::AnalyzeAndExecuteError::Interrupted => BuildViewError::Interrupted,
            skyframe_build_view::AnalyzeAndExecuteError::ViewCreationFailed(e) => {
                BuildViewError::ViewCreationFailed {
                    message: e.get_message().to_owned(),
                    failure_detail: e.get_failure_detail().clone(),
                }
            }
            skyframe_build_view::AnalyzeAndExecuteError::Execution(e) => {
                BuildViewError::Execution(e)
            }
        })?
    } else {
        // SkyframeExecutor.configureTargets: ConfigurationPhaseStartedEvent.
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2327 SkyframeExecutor.configureTargets
        event_handler.post(Arc::new(
            blaze_buildtool::buildtool::buildevent::ConfigurationPhaseStartedEvent::new(Arc::new(
                crate::skyframe_progress_receiver::AnalysisProgressReceiverView(
                    &blaze_sky_analysis::analysis_progress_receiver::ANALYSIS_PROGRESS,
                ),
            )),
        ));
        let skyframe_analysis_result = skyframe_build_view::configure_targets(
            skyframe_executor,
            event_handler.clone(),
            &label_to_target_map,
            &top_level_ct_keys,
            &aspect_keys,
            // BuildView.java:402, as above.
            &**skyframe_executor.get_bug_reporter(),
            options.keep_going,
            options.check_for_action_conflicts,
            executors,
        )?;
        // Java: com/google/devtools/build/lib/analysis/BuildView.java:434 BuildView.update
        set_artifact_roots(skyframe_executor);
        skyframe_analysis_result
    };
    drop(clear_invalidated_action_lookup_keys);

    let num_targets_to_analyze = label_to_target_map.len();
    let num_successful = skyframe_analysis_result.get_configured_targets().len();
    if 0 < num_successful && num_successful < num_targets_to_analyze {
        let msg = format!(
            "{} succeeded for only {} of {} top-level targets",
            if options.include_execution_phase {
                "Build"
            } else {
                "Analysis"
            },
            num_successful,
            num_targets_to_analyze
        );
        event_handler.handle(&Event::info(msg));
    }

    // With the execution phase:
    // TODO(b/199053098): Also consider targets with errors like below.
    // PORT: Java passes `targetsToSkip = ImmutableSet.of()` to createResult then: the skipped
    // targets of a Skymeld build are the `BuildResultListener`'s (module comment).
    if !options.include_execution_phase && options.report_incompatible_targets {
        let top_level_constraint_semantics =
            TopLevelConstraintSemantics::new(event_handler.as_ref());

        let platform_restrictions = top_level_constraint_semantics
            .check_platform_restrictions(
                skyframe_analysis_result.get_configured_targets(),
                &options.explicit_target_patterns,
                options.keep_going,
                options.skip_incompatible_explicit_targets,
            )
            .map_err(|e| BuildViewError::ViewCreationFailed {
                message: e.message,
                failure_detail: e.failure_detail,
            })?;

        if !platform_restrictions.targets_with_errors().is_empty() {
            // If there are any errored targets (e.g. incompatible targets that are explicitly
            // specified on the command line), remove them from the list of targets to be built.
            skyframe_analysis_result = skyframe_analysis_result
                .with_additional_errored_targets(platform_restrictions.targets_with_errors());
        }

        let graph = skyframe_executor.get_walkable_graph();
        let bad_environment_targets = top_level_constraint_semantics
            .check_target_environment_restrictions(
                skyframe_analysis_result.get_configured_targets(),
                // Java: TopLevelConstraintSemantics.getConfigurationValue
                // (`evaluator.getExistingValue(key)`).
                &|target: &ConfiguredTarget| {
                    crate::skyframe_executor::get_configuration_from_graph(
                        &*graph,
                        target.get_configuration_key().as_ref(),
                    )
                },
                // Java: TopLevelConstraintSemantics.getOrLoadTarget
                &SkyframeTargetLookup {
                    skyframe_executor,
                    event_handler: event_handler.clone(),
                },
                event_handler.as_ref(),
            )
            .map_err(|e| match e {
                blaze_analysis::constraints::top_level_constraint_semantics::OrInterrupted::Exception(e) => BuildViewError::ViewCreationFailed {
                    message: e.message,
                    failure_detail: e.failure_detail,
                },
                blaze_analysis::constraints::top_level_constraint_semantics::OrInterrupted::Interrupted => BuildViewError::Interrupted,
            })?;
        // Sets.union(checkTargetEnvironmentRestrictions(..), platformRestrictions.targetsToSkip())
        targets_to_skip = bad_environment_targets;
        for target in platform_restrictions.targets_to_skip() {
            if !contains_configured_target(&targets_to_skip, target) {
                targets_to_skip.push(target.clone());
            }
        }
    }

    // BuildView.createResult (and SkyframeBuildView.analyzeAndExecuteTargets): build-info and
    // build-changelist, evaluated during the analysis, before AnalysisPhaseRunner reads the
    // counters below (the workspace status value is an ActionLookupValue they count).
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:649 BuildView.createResult
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:655 SkyframeBuildView.analyzeAndExecuteTargets
    let build_info_artifacts = skyframe_executor
        .get_workspace_status_artifacts(event_handler.clone())
        .map_err(|_| BuildViewError::Interrupted)?;
    blaze_util::check_state!(
        build_info_artifacts.len() == 2,
        "{:?}",
        build_info_artifacts
    );

    // The counters of AnalysisPhaseRunner's AnalysisPhaseCompleteEvent; with merged analysis
    // and execution, those of SkyframeBuildView.analysisFinishedCallback's (when the analysis of
    // every top-level key concluded).
    // Java: com/google/devtools/build/lib/buildtool/AnalysisPhaseRunner.java:431 AnalysisPhaseRunner.runAnalysisPhase
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:957 SkyframeBuildView.analysisFinishedCallback
    let (analysis_phase_complete_stats, analysis_phase_complete_event_posted) =
        if options.include_execution_phase {
            match skyframe_analysis_result.get_analysis_phase_complete_stats() {
                Some(stats) => (stats.clone(), true),
                None => (AnalysisPhaseCompleteStats::default(), false),
            }
        } else {
            (
                skyframe_executor.get_evaluated_counts(timer.elapsed().as_millis() as i64),
                true,
            )
        };

    // Sets.union(buildDriverCTKeys, buildDriverAspectKeys).size()
    let top_level_key_count = top_level_ct_keys.len() + aspect_keys.len();
    let result = create_result(
        skyframe_executor,
        &event_handler,
        loading_result,
        top_level_config,
        options,
        skyframe_analysis_result,
        aspect_keys,
        targets_to_skip,
        build_info_artifacts,
        analysis_phase_complete_stats,
        analysis_phase_complete_event_posted,
        top_level_key_count,
    )?;
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:512 BuildView.update
    blaze_util::server_logger::info(
        "com.google.devtools.build.lib.analysis.BuildView",
        "update",
        "Finished analysis",
    );
    Ok(result)
}

/// Set membership of a configured target (Java: `ConfiguredTarget` identity; one instance per
/// lookup key in a graph).
fn contains_configured_target(targets: &[ConfiguredTarget], target: &ConfiguredTarget) -> bool {
    targets
        .iter()
        .any(|t| t.get_lookup_key() == target.get_lookup_key())
}

/// `pollInterruptedStatus()`: a pending interrupt of the current thread is cleared and ends the
/// update with `Interrupted`; otherwise nothing happens.
// Java: com/google/devtools/build/lib/analysis/BuildView.java:935 BuildView.pollInterruptedStatus
fn poll_interrupted_status() -> Result<(), BuildViewError> {
    if blaze_shell::thread_interrupt::interrupted() {
        return Err(BuildViewError::Interrupted);
    }
    Ok(())
}

// Java: com/google/devtools/build/lib/analysis/BuildView.java:517 BuildView.constructLabelToTargetMap
pub fn construct_label_to_target_map(
    skyframe_executor: &SkyframeExecutor,
    loading_result: &TargetPatternPhaseValue,
) -> IndexMap<Label, Target> {
    let labels: &IndexSet<Label> = loading_result.get_target_labels();
    let mut builder: IndexMap<Label, Target> = IndexMap::with_capacity(labels.len());
    for label in labels {
        let pkg = skyframe_executor
            .get_existing_package(label.get_package_identifier())
            .unwrap_or_else(|| panic!("NullPointerException: {}", label));
        let target = pkg
            .get_targets()
            .get(label.get_name())
            .cloned()
            .unwrap_or_else(|| panic!("NullPointerException: {}", label));
        if builder.insert(label.clone(), target).is_some() {
            panic!("IllegalArgumentException: Multiple entries with same key: {label}");
        }
    }
    builder
}

/// `createAnalysisFailureDetail(String errorMessage, Analysis.Code code)`.
// Java: com/google/devtools/build/lib/analysis/BuildView.java:761 BuildView.createAnalysisFailureDetail
fn create_analysis_failure_detail_with_code(
    error_message: &str,
    code: failure_details::analysis::Code,
) -> FailureDetail {
    FailureDetail {
        message: error_message.to_owned(),
        category: Some(Category::Analysis(failure_details::Analysis {
            code: code as i32,
        })),
    }
}

/// The aspect class part of `createTopLevelAspectKeys` for one `--aspects` value: `label%aspect`
/// (with the legacy forms of the label part) or the name of a native aspect.
///
/// `native_aspect_class_map` stands for `ruleClassProvider.getNativeAspectClassMap()`.
// Java: com/google/devtools/build/lib/analysis/BuildView.java:548 BuildView.createTopLevelAspectKeys
pub fn create_top_level_aspect_class(
    aspect: &str,
    main_repo_mapping: &RepositoryMapping,
    native_aspect_class_map: &dyn Fn(&str) -> Option<AspectClass>,
) -> Result<AspectClass, ViewCreationFailedException> {
    // Syntax: label%aspect
    if let Some(delimiter_position) = aspect.find('%') {
        // TODO(jfield): For consistency with Starlark loads, the aspect should be specified
        // as an absolute label.
        // We convert it for compatibility reasons (this will be removed in the future).
        let mut bzl_file_load_like_string = aspect[..delimiter_position].to_owned();
        if !bzl_file_load_like_string.starts_with("//")
            && !bzl_file_load_like_string.starts_with('@')
        {
            // "Legacy" behavior of '--aspects' parameter.
            if let Some(rest) = bzl_file_load_like_string.strip_prefix('/') {
                bzl_file_load_like_string = rest.to_owned();
            }
            match bzl_file_load_like_string.rfind('/') {
                Some(last_slash_position) => {
                    bzl_file_load_like_string = format!(
                        "//{}:{}",
                        &bzl_file_load_like_string[..last_slash_position],
                        &bzl_file_load_like_string[last_slash_position + 1..]
                    );
                }
                None => {
                    bzl_file_load_like_string = format!("//:{bzl_file_load_like_string}");
                }
            }
            if !bzl_file_load_like_string.ends_with(".bzl") {
                bzl_file_load_like_string.push_str(".bzl");
            }
        }
        let starlark_file_label = match Label::parse_with_repo_context(
            &bzl_file_load_like_string,
            &LabelRepoContextImpl::of(MAIN.clone(), main_repo_mapping.clone()),
        ) {
            Ok(label) => label,
            Err(e) => {
                let error_message = format!("Invalid aspect '{}': {}", aspect, e.get_message());
                return Err(ViewCreationFailedException::with_cause(
                    error_message.clone(),
                    create_analysis_failure_detail_with_code(
                        &error_message,
                        failure_details::analysis::Code::AspectLabelSyntaxError,
                    ),
                    Some(e.get_message()),
                ));
            }
        };
        let starlark_function_name = &aspect[delimiter_position + 1..];
        // PORT: Java's StarlarkAspectClass holds `keyForBuild(starlarkFileLabel)` (a BzlLoadValue
        // key); the ported class holds the label.
        return Ok(AspectClass::Starlark(StarlarkAspectClass::new(
            starlark_file_label,
            starlark_function_name,
        )));
    }
    match native_aspect_class_map(aspect) {
        Some(aspect_factory_class) => Ok(aspect_factory_class),
        None => {
            let error_message = format!("Aspect '{aspect}' is unknown");
            Err(ViewCreationFailedException::new(
                error_message.clone(),
                create_analysis_failure_detail_with_code(
                    &error_message,
                    failure_details::analysis::Code::AspectNotFound,
                ),
            ))
        }
    }
}

// Java: com/google/devtools/build/lib/analysis/BuildView.java:530 BuildView.createTopLevelAspectKeys
#[allow(clippy::too_many_arguments)]
fn create_top_level_aspect_keys(
    skyframe_executor: &SkyframeExecutor,
    aspects: &[String],
    aspects_parameters: &IndexMap<String, String>,
    top_level_targets: &IndexSet<Label>,
    configuration: &BuildConfigurationValue,
    keep_going: bool,
    event_handler: Arc<dyn ExtendedEventHandler>,
) -> Result<Vec<TopLevelAspectsKey>, BuildViewError> {
    // PORT: Java's getMainRepoMapping(eventHandler) reads the build's keep_going and thread
    // count from the executor; the ported one takes them.
    let main_repo_mapping = match skyframe_executor.get_main_repo_mapping(
        keep_going,
        crate::skyframe_executor::default_thread_count(),
        event_handler,
    ) {
        Ok(mapping) => mapping,
        Err(RepositoryMappingResolutionOrInterrupted::Interrupted) => {
            return Err(BuildViewError::Interrupted);
        }
        Err(RepositoryMappingResolutionOrInterrupted::Resolution(e)) => {
            let error_message = format!(
                "Failed to get main repo mapping for aspect label canonicalization: {}",
                e
            );
            let e = ViewCreationFailedException::with_cause(
                error_message.clone(),
                create_analysis_failure_detail_with_code(
                    &error_message,
                    failure_details::analysis::Code::UnexpectedAnalysisException,
                ),
                Some(&e.to_string()),
            );
            return Err(BuildViewError::ViewCreationFailed {
                message: e.get_message().to_owned(),
                failure_detail: e.get_failure_detail().clone(),
            });
        }
    };

    let mut aspect_classes: Vec<AspectClass> = Vec::new();
    for aspect in aspects {
        let aspect_class = create_top_level_aspect_class(aspect, &main_repo_mapping, &|name| {
            // ruleClassProvider.getNativeAspectClassMap().get(aspect)
            skyframe_executor
                .get_analysis_services()
                .expect("BuildView.ruleClassProvider")
                .rule_class_provider
                .get_native_aspect_class(name)
                .map(AspectClass::Native)
        })
        .map_err(|e| BuildViewError::ViewCreationFailed {
            message: e.get_message().to_owned(),
            failure_detail: e.get_failure_detail().clone(),
        })?;
        aspect_classes.push(aspect_class);
    }
    if aspect_classes.is_empty() {
        return Ok(Vec::new());
    }

    Ok(top_level_targets
        .iter()
        .map(|target| {
            AspectKeyCreator::create_top_level_aspects_key(
                aspect_classes.clone(),
                target.clone(),
                Some(configuration),
                aspects_parameters.clone(),
            )
        })
        .collect())
}

/// PORT: `buildInfoArtifacts` (`skyframeExecutor.getWorkspaceStatusArtifacts(eventHandler)`,
/// checked to be two) are computed by the caller, before the analysis counters are read (see
/// there), and passed in.
// Java: com/google/devtools/build/lib/analysis/BuildView.java:622 BuildView.createResult
#[allow(clippy::too_many_arguments)]
fn create_result(
    skyframe_executor: &SkyframeExecutor,
    event_handler: &Arc<dyn ExtendedEventHandler>,
    loading_result: &TargetPatternPhaseValue,
    configuration: Arc<BuildConfigurationValue>,
    view_options: &BuildViewUpdateOptions,
    skyframe_analysis_result: SkyframeAnalysisResult,
    top_level_aspects_keys: Vec<TopLevelAspectsKey>,
    targets_to_skip: Vec<ConfiguredTarget>,
    build_info_artifacts: Vec<blaze_actions::Artifact>,
    analysis_phase_complete_stats: AnalysisPhaseCompleteStats,
    analysis_phase_complete_event_posted: bool,
    top_level_key_count: usize,
) -> Result<AnalysisResult, BuildViewError> {
    let tests_to_run = loading_result.get_tests_to_run_labels();
    let configured_targets: Vec<ConfiguredTarget> =
        skyframe_analysis_result.get_configured_targets().to_vec();

    let all_targets_to_test: Option<Vec<ConfiguredTarget>> =
        tests_to_run.map(|tests| filter_tests_by_targets(&configured_targets, tests));

    let mut artifacts_to_build: IndexSet<blaze_actions::Artifact> = IndexSet::new();

    // Extra actions
    add_extra_actions_if_requested(
        skyframe_executor,
        view_options,
        &configured_targets,
        skyframe_analysis_result.get_aspects(),
        &mut artifacts_to_build,
        event_handler,
    )?;

    // Coverage
    if let Some(coverage_artifacts) = &view_options.coverage_artifacts {
        artifacts_to_build.extend(coverage_artifacts(
            skyframe_executor,
            &configured_targets,
            all_targets_to_test.as_deref(),
            event_handler,
        ));
    }

    // TODO(cparsons): If extra actions are ever removed, this filtering step can probably be
    //  removed as well: the only concern would be action conflicts involving coverage artifacts,
    //  which seems far-fetched.
    if skyframe_analysis_result.has_action_conflicts() {
        // We don't remove the (hopefully unnecessary) guard in SkyframeBuildView that enables/
        // disables analysis, since no new targets should actually be analyzed.
        let artifacts: Vec<blaze_actions::Artifact> = artifacts_to_build.into_iter().collect();
        let error_free_artifacts = skyframe_executor
            .filter_action_conflicts_for_top_level_artifacts(event_handler.clone(), &artifacts)
            .map_err(|_| BuildViewError::Interrupted)?;
        artifacts_to_build = artifacts
            .into_iter()
            .filter(|a| error_free_artifacts(a))
            .collect();
    }
    // Build-info artifacts are always conflict-free, and can't be checked easily.
    artifacts_to_build.extend(build_info_artifacts);

    let failure_detail =
        create_analysis_failure_detail(loading_result, Some(&skyframe_analysis_result));

    Ok(AnalysisResult {
        configuration,
        targets_to_build: configured_targets,
        targets_to_test: all_targets_to_test,
        targets_to_skip,
        aspects: skyframe_analysis_result.get_aspects().clone(),
        top_level_aspects_keys,
        failure_detail,
        walkable_graph: skyframe_analysis_result.get_walkable_graph().clone(),
        top_level_targets_with_configs: skyframe_analysis_result
            .get_targets_with_configuration()
            .to_vec(),
        analysis_phase_complete_stats,
        analysis_phase_complete_event_posted,
        // Java: com/google/devtools/build/lib/analysis/AnalysisAndExecutionResult.java:35 AnalysisAndExecutionResult.<init>
        execution_detailed_exit_code: skyframe_analysis_result
            .get_execution_detailed_exit_code()
            .cloned(),
        build_graph_metrics: skyframe_analysis_result.get_build_graph_metrics().cloned(),
        top_level_key_count,
        artifacts_to_build,
    })
}

// Java: com/google/devtools/build/lib/analysis/BuildView.java:794 BuildView.addExtraActionsIfRequested
fn add_extra_actions_if_requested(
    skyframe_executor: &SkyframeExecutor,
    view_options: &BuildViewUpdateOptions,
    configured_targets: &[ConfiguredTarget],
    aspects: &IndexMap<AspectKey, Arc<AspectValue>>,
    artifacts_to_build: &mut IndexSet<blaze_actions::Artifact>,
    event_handler: &Arc<dyn ExtendedEventHandler>,
) -> Result<(), BuildViewError> {
    use blaze_analysis::configuredtargets::extra_action_artifacts_provider::ExtraActionArtifactsProvider;
    use blaze_sky_loading::package_manager::TargetProvider;
    let filter = &view_options.extra_action_filter;
    for target in configured_targets {
        let Some(provider) = target.get_provider::<ExtraActionArtifactsProvider>() else {
            continue;
        };
        if view_options.extra_action_top_level_only {
            // Collect all aspect-classes that topLevel might inject.
            let mut aspect_classes: std::collections::HashSet<AspectClass> =
                std::collections::HashSet::new();
            let actual_target = match skyframe_executor
                .get_package_manager()
                .get_target(event_handler.clone(), &target.get_label())
            {
                Ok(t) => Some(t),
                // catch (NoSuchPackageException | NoSuchTargetException | InterruptedException e)
                Err(_) => {
                    event_handler.handle(&Event::error(""));
                    None
                }
            };
            // actualTarget.getAssociatedRule().getAttributes(): a null target throws.
            let rule = actual_target
                .as_ref()
                .unwrap_or_else(|| panic!("NullPointerException: actualTarget"))
                .get_associated_rule()
                .unwrap_or_else(|| panic!("NullPointerException: getAssociatedRule()"))
                .clone();
            // Rule.getAttributes(): ruleClass.getAttributeProvider().getAttributes()
            for attr in rule
                .get_rule_class_object()
                .get_attribute_provider()
                .get_attributes()
            {
                aspect_classes.extend(attr.get_aspect_classes());
            }
            add_artifacts_to_builder(
                &provider.get_extra_action_artifacts().to_list(),
                artifacts_to_build,
                filter,
            );
            if !aspect_classes.is_empty() {
                add_artifacts_to_builder(
                    &filter_transitive_extra_actions(provider, &aspect_classes),
                    artifacts_to_build,
                    filter,
                );
            }
        } else {
            add_artifacts_to_builder(
                &provider.get_transitive_extra_action_artifacts().to_list(),
                artifacts_to_build,
                filter,
            );
        }
    }
    for aspect_value in aspects.values() {
        let providers = aspect_value.get_providers();
        let Some(provider) = providers.get_provider::<ExtraActionArtifactsProvider>() else {
            continue;
        };
        if view_options.extra_action_top_level_only {
            add_artifacts_to_builder(
                &provider.get_extra_action_artifacts().to_list(),
                artifacts_to_build,
                filter,
            );
        } else {
            add_artifacts_to_builder(
                &provider.get_transitive_extra_action_artifacts().to_list(),
                artifacts_to_build,
                filter,
            );
        }
    }
    Ok(())
}

// Java: com/google/devtools/build/lib/analysis/BuildView.java:845 BuildView.addArtifactsToBuilder
fn add_artifacts_to_builder(
    artifacts: &[blaze_actions::Artifact],
    builder: &mut IndexSet<blaze_actions::Artifact>,
    filter: &blaze_optdefs::common::regex_filter::RegexFilter,
) {
    for artifact in artifacts {
        let owner_label = artifact
            .get_owner_label()
            .unwrap_or_else(|| panic!("NullPointerException: {artifact}.getOwnerLabel()"));
        if filter.is_included(&owner_label.to_string()) {
            builder.insert(artifact.clone());
        }
    }
}

/// Returns a list of artifacts from 'provider' that were registered by an aspect from
/// 'aspectClasses'. All artifacts in 'provider' are considered - both direct and transitive.
// Java: com/google/devtools/build/lib/analysis/BuildView.java:864 BuildView.filterTransitiveExtraActions
fn filter_transitive_extra_actions(
    provider: &blaze_analysis::configuredtargets::extra_action_artifacts_provider::ExtraActionArtifactsProvider,
    aspect_classes: &std::collections::HashSet<AspectClass>,
) -> Vec<blaze_actions::Artifact> {
    let mut artifacts = Vec::new();
    // Add to 'artifacts' all extra-actions which were registered by aspects which 'topLevel'
    // might have injected.
    for artifact in provider
        .get_transitive_extra_action_artifacts()
        .to_list()
        .iter()
    {
        let blaze_actions::ArtifactOwner::ActionLookupKey(owner) = artifact.get_artifact_owner()
        else {
            panic!("ClassCastException: {artifact} is not a DerivedArtifact");
        };
        if let Some(aspect_key) = owner.as_any().downcast_ref::<AspectKey>() {
            if aspect_classes.contains(aspect_key.get_aspect_class()) {
                artifacts.push(artifact.clone());
            }
        }
    }
    artifacts
}

/// Returns the collection of configured targets corresponding to any of the provided targets.
// Java: com/google/devtools/build/lib/analysis/BuildView.java:208 BuildView.filterTestsByTargets
pub fn filter_tests_by_targets(
    targets: &[ConfiguredTarget],
    allowed_target_labels: &IndexSet<Label>,
) -> Vec<ConfiguredTarget> {
    targets
        .iter()
        .filter(|ct| allowed_target_labels.contains(&ct.get_label()))
        .cloned()
        .collect()
}

/// Check for errors in "chronological" order (acknowledge that loading and analysis are
/// interleaved, but sequential on the single target scale).
// Java: com/google/devtools/build/lib/analysis/BuildView.java:761 BuildView.createAnalysisFailureDetail
pub fn create_analysis_failure_detail(
    loading_result: &TargetPatternPhaseValue,
    skyframe_analysis_result: Option<&SkyframeAnalysisResult>,
) -> Option<FailureDetail> {
    if loading_result.has_error() {
        return Some(FailureDetail {
            message: "command succeeded, but there were errors parsing the target pattern"
                .to_owned(),
            category: Some(Category::TargetPatterns(failure_details::TargetPatterns {
                code: failure_details::target_patterns::Code::TargetPatternParseFailure as i32,
            })),
        });
    }
    if loading_result.has_post_expansion_error()
        || skyframe_analysis_result.is_some_and(|r| r.has_loading_error())
    {
        return Some(FailureDetail {
            message: "command succeeded, but there were loading phase errors".to_owned(),
            category: Some(Category::Analysis(failure_details::Analysis {
                code: failure_details::analysis::Code::GenericLoadingPhaseFailure as i32,
            })),
        });
    }
    if skyframe_analysis_result.is_some_and(|r| r.has_analysis_error()) {
        return Some(FailureDetail {
            message: "command succeeded, but not all targets were analyzed".to_owned(),
            category: Some(Category::Analysis(failure_details::Analysis {
                code: failure_details::analysis::Code::NotAllTargetsAnalyzed as i32,
            })),
        });
    }
    None
}

// Java: BuildViewTest.testRuleConfiguredTarget runs in blaze_sky_top/src/tests/build_view_test.rs

/// The counters of `AnalysisPhaseCompleteEvent`.
// Java: com/google/devtools/build/lib/analysis/AnalysisPhaseCompleteEvent.java:30 AnalysisPhaseCompleteEvent
#[derive(Clone, Debug, Default)]
// PORT: skipped (dead-at-pin), no reader at the pin (bare-name grep over src/: only its declaration and the field it returns): AnalysisPhaseCompleteEvent.wasAnalysisCacheDropped
pub struct AnalysisPhaseCompleteStats {
    // Java: com/google/devtools/build/lib/analysis/AnalysisPhaseCompleteEvent.java:73 AnalysisPhaseCompleteEvent.getActionsConstructed
    pub actions_constructed_total: i32,
    pub actions_constructed_configured_targets_only: i32,
    pub targets_configured_total: i32,
    pub targets_configured_configured_targets_only: i32,
    pub time_in_ms: i64,
    // Java: com/google/devtools/build/lib/analysis/AnalysisPhaseCompleteEvent.java:88 AnalysisPhaseCompleteEvent.getPkgManagerStats
    pub packages_successfully_loaded: i32,
    // Java: com/google/devtools/build/lib/analysis/AnalysisPhaseCompleteEvent.java:77 AnalysisPhaseCompleteEvent.getActionsConstructedByMnemonic
    pub actions_constructed_by_mnemonic: Vec<(String, i32)>,
}

/// Java `PackageRoots.MapAsPackageRoots.getPackageRootLookup()`: the root of a package of the
/// map, null for any other package.
// Java: com/google/devtools/build/lib/skyframe/MapAsPackageRoots.java:39 MapAsPackageRoots.getPackageRootLookup
// (the constructor is the struct literal and getPackageRootsMap() the field)
// Java: com/google/devtools/build/lib/skyframe/MapAsPackageRoots.java:29 MapAsPackageRoots.<init>
// Java: com/google/devtools/build/lib/skyframe/MapAsPackageRoots.java:34 MapAsPackageRoots.getPackageRootsMap
struct MapAsPackageRoots {
    package_roots_map: blaze_util::FastHashMap<blaze_cmdline::PackageIdentifier, blaze_vfs::Root>,
}

impl blaze_actions::actions::artifact_factory::PackageRootLookup for MapAsPackageRoots {
    fn get_root_for_package(
        &self,
        package_identifier: &blaze_cmdline::PackageIdentifier,
    ) -> Option<blaze_vfs::Root> {
        self.package_roots_map.get(package_identifier).cloned()
    }
}

/// Sets the possible artifact roots in the artifact factory. This allows the factory to resolve
/// paths with unknown roots to artifacts.
///
/// PORT: Java passes the package roots of the top-level targets' and aspects' transitive
/// packages (`SkyframeBuildView.collectPackageRoots`); Blaze passes
/// [`SkyframeExecutor::get_package_roots`], the superset the symlink forest is planted from
/// (every package this command loaded; see there).
// Java: com/google/devtools/build/lib/analysis/BuildView.java:911 BuildView.setArtifactRoots
fn set_artifact_roots(skyframe_executor: &SkyframeExecutor) {
    let Some(services) = skyframe_executor.get_analysis_services() else {
        return;
    };
    services
        .artifact_factory
        .set_package_roots(Arc::new(MapAsPackageRoots {
            package_roots_map: skyframe_executor.get_package_roots_for_lookup(),
        }));
}

/// `TopLevelConstraintSemantics.TargetLookup` of a build: the loaded package, or else the
/// package loaded through the package manager (Java: `TopLevelConstraintSemantics.getOrLoadTarget`;
/// BuildDriverFunction's lookup requests the package from Skyframe, which the blocking evaluator
/// computes the same way).
// Java: com/google/devtools/build/lib/analysis/constraints/TopLevelConstraintSemantics.java:427 TopLevelConstraintSemantics.getOrLoadTarget
struct SkyframeTargetLookup<'a> {
    skyframe_executor: &'a SkyframeExecutor,
    event_handler: Arc<dyn ExtendedEventHandler>,
}

impl TargetLookup for SkyframeTargetLookup<'_> {
    fn get_target(
        &self,
        label: &Label,
    ) -> Result<
        Option<(
            Target,
            Vec<Arc<blaze_packages::target::environment_group::EnvironmentGroup>>,
        )>,
        blaze_analysis::constraints::top_level_constraint_semantics::OrInterrupted<
            TargetLookupException,
        >,
    > {
        let package = match self
            .skyframe_executor
            .get_existing_package(label.get_package_identifier())
        {
            Some(package) => package,
            None => {
                // Fall back to loading the target. Top-level targets are already in the graph,
                // but referenced environment targets may not yet be loaded.
                match self
                    .skyframe_executor
                    .get_package_manager()
                    .get_package(self.event_handler.clone(), label.get_package_identifier())
                {
                    Ok(package) => package,
                    Err(blaze_sky_loading::package_manager::NoSuchPackageOrInterrupted::NoSuchPackage(e)) => {
                        return Err(TargetLookupException {
                            message: e.get_message().to_string(),
                            failure_detail: crate::skyframe_error_processor::packages_failure_detail(
                                &e.get_detailed_exit_code(),
                            ),
                        }
                        .into());
                    }
                    // InterruptedException propagates out of BuildView.update: BuildTool reports
                    // "build interrupted" (exit code 8).
                    Err(blaze_sky_loading::package_manager::NoSuchPackageOrInterrupted::Interrupted) => {
                        return Err(blaze_analysis::constraints::top_level_constraint_semantics::OrInterrupted::Interrupted);
                    }
                }
            }
        };
        let target = match package.get_target(label.get_name()) {
            Ok(target) => target.clone(),
            Err(e) => {
                return Err(TargetLookupException {
                    message: e.get_message().to_string(),
                    failure_detail: crate::skyframe_error_processor::packages_failure_detail(
                        &e.get_detailed_exit_code(),
                    ),
                }
                .into());
            }
        };
        let groups = package
            .get_targets()
            .values()
            .filter_map(|t| t.as_environment_group().cloned())
            .collect();
        Ok(Some((target, groups)))
    }
}

/// `BuildView.constructCoverageArtifacts`: the coverage report actions of the build (the
/// command's `CoverageReportActionFactory`, `BlazeRuntime.getCoverageReportActionFactory`),
/// injected into Skyframe (`SkyframeExecutor.injectCoverageReportData`), and their outputs. The
/// wrapper is returned too: the caller registers what Java's factory registers on the event bus
/// (the `CoverageReportCollector`).
///
/// PORT: Java memoizes the result in the `BuildView` (`memoizedGetCoverageArtifactsHelper`);
/// the caller calls this once per build.
// Java: com/google/devtools/build/lib/analysis/BuildView.java:954 BuildView.constructCoverageArtifacts
pub fn construct_coverage_artifacts(
    skyframe_executor: &SkyframeExecutor,
    coverage_report_action_factory: Option<
        &dyn blaze_analysis::test::coverage_report_action_factory::CoverageReportActionFactory,
    >,
    configured_targets: &[ConfiguredTarget],
    all_targets_to_test: &[ConfiguredTarget],
    event_handler: &dyn blaze_events::EventHandler,
) -> (
    Vec<blaze_actions::Artifact>,
    Option<blaze_analysis::test::coverage_report_action_factory::CoverageReportActionsWrapper>,
) {
    let Some(coverage_report_action_factory) = coverage_report_action_factory else {
        return (Vec::new(), None);
    };
    let services = skyframe_executor
        .get_analysis_services()
        .expect("IllegalStateException: the executor has no analysis services");
    let actions_wrapper = coverage_report_action_factory.create_coverage_report_actions_wrapper(
        event_handler,
        &services.directories,
        configured_targets,
        all_targets_to_test,
        &services.artifact_factory,
        &services.action_key_context,
        &blaze_analysis::coverage_report_value::CoverageReportKey::action_lookup_key(),
        // ruleClassProvider.getRunfilesPrefix()
        &services.directories.workspace_name,
    );
    let Some(actions_wrapper) = actions_wrapper else {
        return (Vec::new(), None);
    };
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1513 SkyframeExecutor.injectCoverageReportData
    blaze_analysis::coverage_report_value::COVERAGE_REPORT_ACTIONS.set_on(
        skyframe_executor.get_evaluator(),
        blaze_analysis::coverage_report_value::CoverageReportActions(
            actions_wrapper.get_actions().to_vec(),
        ),
    );
    // ImmutableSet.copyOf(actionsWrapper.getCoverageOutputs())
    let mut outputs: IndexSet<blaze_actions::Artifact> = IndexSet::new();
    outputs.extend(actions_wrapper.get_coverage_outputs());
    (outputs.into_iter().collect(), Some(actions_wrapper))
}
