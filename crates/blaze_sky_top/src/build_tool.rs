//! Ports of the analysis-only path of `buildtool/BuildTool.java` (`processRequest`,
//! `buildTargets`, `buildTargetsWithoutMergedAnalysisExecution`, `evaluateTargetPatterns`) and
//! the parts of `buildtool/BuildRequest.java` it reads.
//!
//! PORT: this file holds the path without merged analysis and execution
//! (`buildTargetsWithoutMergedAnalysisExecution`); Skymeld's
//! `buildTargetsWithMergedAnalysisExecution` is blaze_buildtool `buildtool/build_tool.rs`. The
//! execution phase is the command's (`ExecutionPhase`). A build whose targets have a PROJECT.scl
//! and remote analysis caching fail loudly (`project.rs`). `stopRequest` (the build-completion
//! lines) belongs to the command.

use std::sync::Arc;

use blaze_build_config::build_options::BuildOptions;
use blaze_build_config::fragment::InvalidConfigurationException;
use blaze_cmdline::Label;
use blaze_cmdline::TargetParsingException;
use blaze_events::{Event, ExtendedEventHandler};
use blaze_optdefs::command::analysis_options::AnalysisOptions;
use blaze_optdefs::command::build_request_options::BuildRequestOptions;
use blaze_optdefs::command::execution_options::ExecutionOptions;
use blaze_optdefs::command::keep_going_option::KeepGoingOption;
use blaze_optdefs::command::loading_options::LoadingOptions;
use blaze_optdefs::command::loading_phase_threads_option::LoadingPhaseThreadsOption;
use blaze_optdefs::command::remote_analysis_caching_options::RemoteAnalysisCachingOptions;
use blaze_options::{Options, OptionsParser};
use blaze_protos::failure_details::{
    self, FailureDetail, Interrupted, failure_detail::Category, interrupted,
};
use blaze_query_engine::DetailedExitCode;
use blaze_vfs::PathFragment;
use indexmap::{IndexMap, IndexSet};

use crate::analysis_phase_runner;
use crate::build_view::AnalysisResult;
use crate::skyframe_executor::{SkyframeExecutor, TargetPatternPhaseDetailedError};
use blaze_analysis::configured_target::ConfiguredTarget;

/// `Interrupted.Code.INTERRUPTED` exit code.
const INTERRUPTED_EXIT_CODE: i32 = 8;

/// A BuildRequest represents a single invocation of the build tool by a user (the parts the
/// analysis-only path reads).
//
// PORT: skipped, BuildRequest as an OptionsProvider (BuildOptions are created from the command's options parser, blaze_runtime createBuildOptions); getExplicitStarlarkOptions throws in Java: BuildRequest.getStarlarkOptions BuildRequest.getScopesAttributes BuildRequest.getExplicitStarlarkOptions
// PORT: skipped, always false at the pin and read by no caller: BuildRequest.isMultiConfigBuild
// PORT: skipped, the build id (the command id) is only logged and passed to OutputService.startBuild, whose implementations at the pin ignore it; the start time and the OutErr are the command's (blaze_runtime new_build_result, RuntimeBuildRequestView): BuildRequest.getId BuildRequest.getStartTime
// PORT: skipped, the setters of the values above and the startup options, which no reader of BuildRequest takes: Builder.setId Builder.setStartTimeMillis Builder.setOutErr Builder.setStartupOptions
// Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:59 BuildRequest
pub struct BuildRequest {
    /// `getCommandName()`.
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:301 BuildRequest.getCommandName
    pub command_name: String,
    /// `getTargets()`.
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:315 BuildRequest.getTargets
    pub targets: Vec<String>,
    /// `getKeepGoing()`.
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:354 BuildRequest.getKeepGoing
    pub keep_going: bool,
    /// `getLoadingPhaseThreadCount()`.
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:359 BuildRequest.getLoadingPhaseThreadCount
    pub loading_phase_threads: usize,
    /// `getLoadingOptions()`.
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:344 BuildRequest.getLoadingOptions
    pub loading_options: LoadingOptions,
    /// `getBuildOptions().performAnalysisPhase`.
    pub perform_analysis_phase: bool,
    /// `getBuildOptions().performExecutionPhase`.
    pub perform_execution_phase: bool,
    /// `getAspects()`.
    pub aspects: Vec<String>,
    /// `getCheckForActionConflicts()`.
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:462 BuildRequest.getCheckForActionConflicts
    pub check_for_action_conflicts: bool,
    /// `reportIncompatibleTargets()`.
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:466 BuildRequest.reportIncompatibleTargets
    pub report_incompatible_targets: bool,
    /// `getViewOptions().skipIncompatibleExplicitTargets`.
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:349 BuildRequest.getViewOptions
    pub skip_incompatible_explicit_targets: bool,
    /// `getViewOptions().versionWindowForDirtyNodeGc` (`--version_window_for_dirty_node_gc`).
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:349 BuildRequest.getViewOptions
    pub version_window_for_dirty_node_gc: i64,
    /// `getViewOptions().extraActionTopLevelOnly` (`--experimental_extra_action_top_level_only`).
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:349 BuildRequest.getViewOptions
    pub extra_action_top_level_only: bool,
    /// `getViewOptions().extraActionFilter` (`--experimental_extra_action_filter`).
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:349 BuildRequest.getViewOptions
    pub extra_action_filter: blaze_optdefs::common::regex_filter::RegexFilter,
    /// The `BuildView`'s memoized coverage artifacts (`None`: no coverage report action factory).
    ///
    /// PORT: not a field of Java's BuildRequest. AnalysisPhaseRunner builds the `BuildView` with
    /// `env.getRuntime().getCoverageReportActionFactory(request)` (AnalysisPhaseRunner.java:391);
    /// the command (blaze_runtime) owns the factory and sets this.
    pub coverage_artifacts: Option<crate::build_view::CoverageArtifactsHelper>,
    /// `getOptions(RemoteAnalysisCachingOptions.class)` (`None`: the command has no such
    /// options).
    remote_analysis_caching_options: Option<RemoteAnalysisCachingOptions>,
    /// `getBuildOptions()`.
    build_request_options: BuildRequestOptions,
    /// `getExecutionOptions().localTestJobs` (`None`: the command has no `ExecutionOptions`).
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:364 BuildRequest.getExecutionOptions
    local_test_jobs: Option<i32>,
    run_tests: bool,
    needs_instrumentation_filter: bool,
    /// `CommandEnvironment.withMergedAnalysisAndExecutionSourceOfTruth()` for this request.
    merged_analysis_and_execution: bool,
    /// The `targetsForProjectResolution` argument of `BuildTool.processRequest` (cquery sets it
    /// to the first pattern of a `somepath()` / `allpaths()` query; `None` otherwise).
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:262 BuildTool.buildTargets
    pub targets_for_project_resolution: Option<Vec<String>>,
    /// What `Project.applySclConfig` reads from the command: `getUserOptions()`, the names of
    /// every option (BuildTool.buildTargets) and `env.getConfigFlagDefinitions()`.
    pub project_options_context: crate::project::ProjectOptionsContext,
    /// Applies a project file's flags to the command's options (BuildTool.buildTargets); `None`
    /// for a command that does not provide it.
    pub project_options_applier: Option<Arc<dyn ProjectOptionsApplier>>,
}

/// The part of `BuildTool.buildTargets` that parses the flags of a project file into the
/// command's options parser and recreates the build options
/// (`runtime.createBuildOptions(optionsParser)`): the options parser belongs to the command
/// (blaze_runtime).
// Java: com/google/devtools/build/lib/buildtool/BuildTool.java:352 BuildTool.buildTargets
pub trait ProjectOptionsApplier: Send + Sync {
    fn apply(
        &self,
        project_file: &Label,
        options: &IndexSet<String>,
        skyframe_executor: &SkyframeExecutor,
    ) -> Result<BuildOptions, BuildToolError>;
}

/// `ExtendedEventHandler.NOOP` as an owned handler (blaze_events' `NullEventHandler` has only a
/// static instance).
// Java: com/google/devtools/build/lib/events/ExtendedEventHandler.java:25 ExtendedEventHandler.NOOP
struct NoopHandler;

impl blaze_events::EventHandler for NoopHandler {
    fn handle(&self, _event: &Event) {}

    fn as_extended_event_handler(&self) -> Option<&dyn ExtendedEventHandler> {
        Some(self)
    }
}

impl ExtendedEventHandler for NoopHandler {
    fn post(&self, _obj: Arc<dyn blaze_events::Postable>) {}
}

/// `AspectCollection.VALIDATION_ASPECT_NAME`.
// Java: com/google/devtools/build/lib/analysis/AspectCollection.java:153 AspectCollection.VALIDATION_ASPECT_NAME
const VALIDATION_ASPECT_NAME: &str = "ValidateTarget";

impl BuildRequest {
    /// `BuildRequest.builder().setCommandName(...).setOptions(options).setTargets(targets)
    /// .setCheckforActionConflicts(...).setReportIncompatibleTargets(...).build()`.
    ///
    /// `getOptions(Class)` and `getPackageOptions()` are read here, into the fields above, or by
    /// the command from its options parser.
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:225 BuildRequest.<init>
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:73 BuildRequest.builder
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:100 BuildRequest.Builder.setOptions
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:112 BuildRequest.Builder.setCommandName
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:124 BuildRequest.Builder.setTargets
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:148 BuildRequest.Builder.setCheckforActionConflicts
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:163 BuildRequest.Builder.setReportIncompatibleTargets
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:168 BuildRequest.Builder.build
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:329 BuildRequest.getOptions
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:339 BuildRequest.getPackageOptions
    pub fn new(
        command_name: &str,
        options: &OptionsParser,
        targets: Vec<String>,
        check_for_action_conflicts: bool,
        report_incompatible_targets: bool,
    ) -> BuildRequest {
        let keep_going = options
            .get_options::<KeepGoingOption>()
            .expect("KeepGoingOption")
            .keep_going;
        let loading_phase_threads = options
            .get_options::<LoadingPhaseThreadsOption>()
            .expect("LoadingPhaseThreadsOption")
            .threads;
        let build_options: BuildRequestOptions = options
            .get_options::<BuildRequestOptions>()
            .unwrap_or_else(Options::<BuildRequestOptions>::get_defaults);
        BuildRequest {
            command_name: command_name.to_owned(),
            targets,
            keep_going,
            loading_phase_threads: loading_phase_threads.max(1) as usize,
            loading_options: options
                .get_options::<LoadingOptions>()
                .unwrap_or_else(Options::<LoadingOptions>::get_defaults),
            perform_analysis_phase: build_options.perform_analysis_phase,
            perform_execution_phase: build_options.perform_execution_phase,
            aspects: Self::get_aspects(&build_options),
            check_for_action_conflicts,
            report_incompatible_targets,
            // Java: getViewOptions() is getOptions(AnalysisOptions.class).
            skip_incompatible_explicit_targets: options
                .get_options::<AnalysisOptions>()
                .unwrap_or_else(Options::<AnalysisOptions>::get_defaults)
                .skip_incompatible_explicit_targets,
            version_window_for_dirty_node_gc: options
                .get_options::<AnalysisOptions>()
                .unwrap_or_else(Options::<AnalysisOptions>::get_defaults)
                .version_window_for_dirty_node_gc,
            extra_action_top_level_only: options
                .get_options::<AnalysisOptions>()
                .unwrap_or_else(Options::<AnalysisOptions>::get_defaults)
                .extra_action_top_level_only,
            extra_action_filter: options
                .get_options::<AnalysisOptions>()
                .unwrap_or_else(Options::<AnalysisOptions>::get_defaults)
                .extra_action_filter,
            coverage_artifacts: None,
            remote_analysis_caching_options: options.get_options::<RemoteAnalysisCachingOptions>(),
            build_request_options: build_options,
            local_test_jobs: options
                .get_options::<ExecutionOptions>()
                .map(|o| o.local_test_jobs),
            run_tests: false,
            needs_instrumentation_filter: false,
            merged_analysis_and_execution: false,
            targets_for_project_resolution: None,
            project_options_context: crate::project::ProjectOptionsContext {
                all_option_names: Arc::new(Self::all_option_names(options)),
                user_options: Arc::new(Self::user_options(options)),
                config_flag_definitions: Arc::default(),
            },
            project_options_applier: None,
        }
    }

    /// `options.getUserOptions()` in the iteration order of Java's map.
    ///
    /// PORT: java-hash-order. `OptionsParser.getUserOptions` fills a `HashMap` and returns
    /// `ImmutableMap.copyOf` of it, so `BuildRequest.userOptions` iterates in the `HashMap`'s
    /// order (seen in `FlagSetFunction.validateNoExtraFlagsSet`'s "Found [...]" list). Blaze's
    /// `get_user_options` keeps insertion order; it is reordered here.
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:225 BuildRequest.<init>
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:291 BuildRequest.getUserOptions
    fn user_options(options: &OptionsParser) -> IndexMap<String, String> {
        let user_options = options.get_user_options();
        let keys: Vec<String> = user_options.keys().cloned().collect();
        blaze_util::profiler::java_hash_order::java_hash_map_order(
            &keys,
            |k| blaze_util::profiler::java_hash_order::string_hash_code(k),
            blaze_util::profiler::java_hash_order::Insertion::Put,
        )
        .into_iter()
        .map(|k| {
            let v = user_options[&k].clone();
            (k, v)
        })
        .collect()
    }

    /// The names of every option the parser recognizes, plus `no<name>` for boolean options.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:331 BuildTool.buildTargets
    fn all_option_names(options: &OptionsParser) -> IndexSet<String> {
        let mut all_option_names = IndexSet::new();
        for option_definition in options.get_options_sorted_by_category().values().flatten() {
            all_option_names.insert(option_definition.get_option_name().to_owned());
            // --no[flag_name] is a valid flag only if [flag_name] is a boolean flag.
            if option_definition.uses_boolean_value_syntax() {
                all_option_names.insert(format!("no{}", option_definition.get_option_name()));
            }
        }
        all_option_names
    }

    /// The aspects of the request: `--aspects`, and the validation aspect when
    /// `--experimental_use_validation_aspect` asks for it.
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:420 BuildRequest.getAspects
    fn get_aspects(build_options: &BuildRequestOptions) -> Vec<String> {
        let aspects = &build_options.aspects;
        let mut result: Vec<String> = aspects.clone();
        if !aspects.iter().any(|a| a == VALIDATION_ASPECT_NAME)
            && Self::use_validation_aspect(build_options)
        {
            result.push(VALIDATION_ASPECT_NAME.to_owned());
        }
        result
    }

    /// Whether `ValidateTarget` is in use.
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:448 BuildRequest.useValidationAspect
    fn use_validation_aspect(build_options: &BuildRequestOptions) -> bool {
        // validationMode() == OutputGroupInfo.ValidationMode.ASPECT
        // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:452 BuildRequest.validationMode
        build_options.run_validation_actions && build_options.use_validation_aspect
    }

    /// Validates the options for this BuildRequest.
    ///
    /// Issues warnings for the use of deprecated options, and warnings or errors for any option
    /// settings that conflict.
    ///
    /// PORT: a command without `ExecutionOptions` (Java reads them unconditionally; every command
    /// that builds a request has them) has no warnings.
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:393 BuildRequest.validateOptions
    pub fn validate_options(&self) -> Vec<String> {
        let mut warnings: Vec<String> = Vec::new();

        if let Some(local_test_jobs) = self.local_test_jobs {
            let jobs = self.build_request_options.jobs;
            if local_test_jobs > jobs {
                warnings.push(format!(
                    "High value for --local_test_jobs: {}. This exceeds the value for --jobs: \
                     {}. Only up to {} local tests will run concurrently.",
                    local_test_jobs, jobs, jobs
                ));
            }
        }

        warnings
    }

    /// The `--aspects_parameters` of the request as a map (a parameter given twice is an error).
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:430 BuildRequest.getAspectsParameters
    pub fn get_aspects_parameters(
        &self,
    ) -> Result<
        indexmap::IndexMap<String, String>,
        crate::skyframe_error_processor::ViewCreationFailedException,
    > {
        let aspects_parameters_list = &self.build_request_options.aspects_parameters;
        // aspectsParametersList.stream().collect(toImmutableMap(Map.Entry::getKey,
        // Map.Entry::getValue)): IllegalArgumentException on a duplicate key.
        let mut result: indexmap::IndexMap<String, String> = indexmap::IndexMap::new();
        for (key, value) in aspects_parameters_list {
            if result.contains_key(key) {
                let error_message = "Error in top-level aspects parameters";
                // The cause is Guava's IllegalArgumentException from ImmutableMap's
                // builder (RegularImmutableMap.checkNoConflictInKeyBucket: the new entry, then
                // the one already present: "Multiple entries with same key: k=v2 and k=v1");
                // the three-argument constructor appends its message.
                return Err(crate::skyframe_error_processor::ViewCreationFailedException::with_cause(
                    error_message,
                    blaze_protos::failure_details::FailureDetail {
                        message: error_message.to_owned(),
                        category: Some(blaze_protos::failure_details::failure_detail::Category::Analysis(
                            blaze_protos::failure_details::Analysis {
                                code: blaze_protos::failure_details::analysis::Code::AspectCreationFailed
                                    as i32,
                            },
                        )),
                    },
                    Some(&format!(
                        "Multiple entries with same key: {}={} and {}={}",
                        key, value, key, result[key]
                    )),
                ));
            }
            result.insert(key.clone(), value.clone());
        }
        Ok(result)
    }

    /// `getTopLevelArtifactContext().outputGroups()`: the requested output groups.
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:410 BuildRequest.getTopLevelArtifactContext
    pub fn get_top_level_artifact_context_output_groups(&self) -> Vec<String> {
        crate::execution_seam::top_level_output_groups(
            &self.build_request_options,
            self.should_run_tests(),
        )
    }

    /// `getOptions(RemoteAnalysisCachingOptions.class)`.
    pub fn get_remote_analysis_caching_options(&self) -> Option<&RemoteAnalysisCachingOptions> {
        self.remote_analysis_caching_options.as_ref()
    }

    /// `getBuildOptions()`.
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:334 BuildRequest.getBuildOptions
    pub fn get_build_options(&self) -> &BuildRequestOptions {
        &self.build_request_options
    }

    /// Records `CommandEnvironment.setMergedAnalysisAndExecution(value)` for this request
    /// (`SkymeldModule.determineIfMergingAnalysisExecution`, decided by the command).
    // Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:580 CommandEnvironment.setMergedAnalysisAndExecution
    pub fn set_merged_analysis_and_execution(&mut self, value: bool) {
        self.merged_analysis_and_execution = value;
    }

    // Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:576 CommandEnvironment.withMergedAnalysisAndExecutionSourceOfTruth
    pub fn with_merged_analysis_and_execution_source_of_truth(&self) -> bool {
        self.merged_analysis_and_execution
    }

    /// `BuildRequest.Builder.setRunTests(true)` (the `test` command).
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:142 BuildRequest.Builder.setRunTests
    pub fn set_run_tests(&mut self, run_tests: bool) {
        self.run_tests = run_tests;
    }

    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:310 BuildRequest.shouldRunTests
    pub fn should_run_tests(&self) -> bool {
        self.run_tests
    }

    /// `BuildRequest.Builder.setNeedsInstrumentationFilter` (`TestCommand.doTest` under
    /// `--collect_code_coverage` without an explicit `--instrumentation_filter`).
    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:136 BuildRequest.Builder.setNeedsInstrumentationFilter
    pub fn set_needs_instrumentation_filter(&mut self, needs_instrumentation_filter: bool) {
        self.needs_instrumentation_filter = needs_instrumentation_filter;
    }

    // Java: com/google/devtools/build/lib/buildtool/BuildRequest.java:381 BuildRequest.needsInstrumentationFilter
    pub fn needs_instrumentation_filter(&self) -> bool {
        self.needs_instrumentation_filter
    }
}

/// The exceptions `BuildTool.buildTargets` throws (each mapped to a `DetailedExitCode` by
/// `processRequest`).
#[derive(Debug, Clone, thiserror::Error)]
pub enum BuildToolError {
    /// `BuildFailedException`: its message (`None`: Java's null), the `errorAlreadyShown`
    /// argument of its constructor and its detailed exit code's failure detail.
    /// `isCatastrophic()` travels beside it (blaze_runtime `RethrownException::BuildFailed {
    /// catastrophic }`).
    // Java: com/google/devtools/build/lib/actions/BuildFailedException.java:43 BuildFailedException.<init>
    // Java: com/google/devtools/build/lib/actions/BuildFailedException.java:51 BuildFailedException.<init>
    // Java: com/google/devtools/build/lib/actions/BuildFailedException.java:62 BuildFailedException.isCatastrophic
    // Java: com/google/devtools/build/lib/actions/BuildFailedException.java:66 BuildFailedException.isErrorAlreadyShown
    // Java: com/google/devtools/build/lib/actions/BuildFailedException.java:71 BuildFailedException.getDetailedExitCode
    #[error("{}", .message.as_deref().unwrap_or_default())]
    BuildFailed {
        message: Option<String>,
        error_already_shown: bool,
        failure_detail: FailureDetail,
    },
    /// `TargetParsingException`, with its `getDetailedExitCode()`.
    #[error("{}", .exception.get_message())]
    TargetParsing {
        exception: TargetParsingException,
        detailed_exit_code: DetailedExitCode,
    },
    /// `LoadingFailedException`.
    #[error("{0}")]
    LoadingFailed(crate::project::LoadingFailedException),
    /// `RepositoryMappingResolutionException` (its message and `getDetailedExitCode()`).
    #[error("{message}")]
    RepositoryMappingResolution {
        message: String,
        detailed_exit_code: DetailedExitCode,
    },
    /// `ViewCreationFailedException`.
    #[error("{message}")]
    ViewCreationFailed {
        message: String,
        failure_detail: FailureDetail,
    },
    /// `InvalidConfigurationException`.
    #[error("{}", .0.get_message())]
    InvalidConfiguration(InvalidConfigurationException),
    /// `ExitException` / `AbruptExitException` (already a detailed exit code): its message is
    /// the failure detail's.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:1253 BuildTool.ExitException.<init>
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:1258 BuildTool.ExitException.getDetailedExitCode
    #[error("{}", .0.get_failure_detail().map(|f| f.message.as_str()).unwrap_or(""))]
    Exit(DetailedExitCode),
    /// `InterruptedException`.
    #[error("interrupted")]
    Interrupted,
}

impl BuildToolError {
    /// `BuildFailedException.isErrorAlreadyShown()`: the constructor's flag, or a null message.
    /// Only a `BuildFailedException` has it.
    // Java: com/google/devtools/build/lib/actions/BuildFailedException.java:66 BuildFailedException.isErrorAlreadyShown
    pub fn is_error_already_shown(&self) -> bool {
        match self {
            BuildToolError::BuildFailed {
                message,
                error_already_shown,
                ..
            } => *error_already_shown || message.is_none(),
            other => unreachable!("isErrorAlreadyShown of a {other:?}: not a BuildFailedException"),
        }
    }
}

/// Something that operates on the results of the analysis phase (Java
/// `BuildTool.AnalysisPostProcessor`): cquery and aquery.
// Java: com/google/devtools/build/lib/buildtool/BuildTool.java:203 BuildTool.AnalysisPostProcessor
pub trait AnalysisPostProcessor {
    fn process(
        &self,
        request: &BuildRequest,
        skyframe_executor: &SkyframeExecutor,
        analysis_result: &AnalysisResult,
    ) -> Result<(), BuildToolError>;

    /// `new ExecutionTool(env, request)` at the start of
    /// `buildTargetsWithMergedAnalysisExecution` (Skymeld), before the analysis: the modules'
    /// `executorInit` that must run there (`SpawnLogModule`'s creates the execution log), and the
    /// pending exit they request, which `AnalysisAndExecutionPhaseRunner.execute` throws before
    /// it analyzes (`env.throwPendingException()`). The default is for post-processors that
    /// create no execution tool.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:613 BuildTool.buildTargetsWithMergedAnalysisExecution
    // Java: com/google/devtools/build/lib/buildtool/AnalysisAndExecutionPhaseRunner.java:113 AnalysisAndExecutionPhaseRunner.execute
    fn before_merged_analysis(
        &self,
        _request: &BuildRequest,
        _skyframe_executor: &SkyframeExecutor,
    ) -> Result<(), BuildToolError> {
        Ok(())
    }

    /// `env.throwPendingException()` of `AnalysisAndExecutionPhaseRunner.execute`: the exit a
    /// module requested while the command runs. The default is for post-processors that create
    /// no execution tool.
    // Java: com/google/devtools/build/lib/buildtool/AnalysisAndExecutionPhaseRunner.java:113 AnalysisAndExecutionPhaseRunner.execute
    fn throw_pending_exception(&self) -> Result<(), BuildToolError> {
        Ok(())
    }

    /// `new ExecutionTool(env, request)` of a request without merged analysis and execution
    /// that does not analyze (`--noanalyze`): Java creates the tool after
    /// `AnalysisPhaseRunner.execute` returned, outside `if (performAnalysisPhase)`. The default
    /// is for post-processors that create no execution tool.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:520 BuildTool.buildTargetsWithoutMergedAnalysisExecution
    fn process_without_analysis(
        &self,
        _request: &BuildRequest,
        _skyframe_executor: &SkyframeExecutor,
    ) -> Result<(), BuildToolError> {
        Ok(())
    }
}

/// The execution phase of a build (Java `ExecutionTool.executeBuild` and the Skymeld
/// execution of `BuildTool.buildTargetsWithMergedAnalysisExecution`), implemented by the
/// command, which holds the execution options and the event subscribers.
pub trait ExecutionPhase {
    /// `ExecutionTool.executeBuild` (the path without merged analysis and execution).
    fn execute_build(
        &self,
        request: &BuildRequest,
        skyframe_executor: &SkyframeExecutor,
        loading_result: &crate::target_pattern_phase::TargetPatternPhaseValue,
        analysis_result: &AnalysisResult,
    ) -> Result<(), BuildToolError>;

    /// The callbacks `buildTargetsWithMergedAnalysisExecution` hands to
    /// `AnalysisAndExecutionPhaseRunner.execute` (`executionTool.prepareForExecution`,
    /// `result::setBuildConfiguration`, the `BuildDriverKeyTestContext`) and what the merged
    /// evaluation reads of the command (the `BuildResultListener`, the view options).
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:620 BuildTool.buildTargetsWithMergedAnalysisExecution
    fn merged_analysis_and_execution_args(
        &self,
        request: &BuildRequest,
    ) -> crate::skyframe_build_view::MergedAnalysisAndExecutionArgs<'_>;

    /// `env.getBuildResultListener()`.
    fn build_result_listener(&self) -> Arc<crate::build_result_listener::BuildResultListener>;

    /// `TopLevelTargetAnalysisWatcher.createAndRegisterWithEventBus(modules, env, request,
    /// buildOptions)`: the modules' `afterTopLevelTargetAnalysis`, `afterSingleTestAnalysis`,
    /// `afterSingleAspectAnalysis` and `coverageArtifactsKnown` while the merged phase runs.
    // Java: com/google/devtools/build/lib/buildtool/AnalysisAndExecutionPhaseRunner.java:309 AnalysisAndExecutionPhaseRunner.TopLevelTargetAnalysisWatcher.createAndRegisterWithEventBus
    fn register_top_level_target_analysis_watcher(&self, request: &BuildRequest);

    // Java: com/google/devtools/build/lib/buildtool/AnalysisAndExecutionPhaseRunner.java:351 AnalysisAndExecutionPhaseRunner.TopLevelTargetAnalysisWatcher.close
    fn close_top_level_target_analysis_watcher(&self);

    /// `AnalysisPhaseRunner.postAbortedEventsForSkippedTargets(env, skippedTargets)`.
    // Java: com/google/devtools/build/lib/buildtool/AnalysisPhaseRunner.java:343 AnalysisPhaseRunner.postAbortedEventsForSkippedTargets
    fn post_aborted_events_for_skipped_targets(&self, skipped_targets: &[ConfiguredTarget]);

    /// The `finally` block of `buildTargetsWithMergedAnalysisExecution`: the convenience
    /// symlinks (when the configuration was created), `unconditionalExecutionPhaseFinalizations`,
    /// the result's targets, and `nonCatastrophicFinalizations(result, actionCache,
    /// explanationHandler, buildCompleted)` ("Show results"). `error` is what the merged phase
    /// threw (a catastrophic `BuildFailedException` sets the result's catastrophe, as
    /// `processRequest` does). An `Err` (the output service's `finalizeBuild`) is thrown from the
    /// finally block in place of `error`.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:664 BuildTool.buildTargetsWithMergedAnalysisExecution
    fn merged_finalizations(
        &self,
        request: &BuildRequest,
        skyframe_executor: &SkyframeExecutor,
        build_completed: bool,
        error: Option<&crate::analysis_and_execution_phase_runner::AnalysisAndExecutionError>,
    ) -> Result<(), BuildToolError>;
}

/// Validates the targets of a build request before building begins (`run`: exactly one
/// executable target).
// Java: com/google/devtools/build/lib/buildtool/TargetValidator.java:26 TargetValidator
pub trait TargetValidator {
    /// Hook for subclasses to validate a build request before building begins. Implementors
    /// should print warnings for invalid targets iff keepGoing.
    // Java: com/google/devtools/build/lib/buildtool/TargetValidator.java:36 TargetValidator.validateTargets
    fn validate_targets(
        &self,
        targets: &[blaze_packages::target::Target],
        keep_going: bool,
    ) -> Result<(), crate::project::LoadingFailedException>;
}

/// The build events `BuildTool` and the functions it runs post on the command's event bus, at
/// their points of the build.
///
/// PORT: the events are built by the command's build event stream support (blaze_runtime
/// commands/bep.rs), which reads them from these values; this crate sits below it.
/// `BuildTool.dumpSkyframeStateAfterBuild`: writes the action graph of the build's Skyframe
/// state to the aquery dump file. `Err` is the message of the `PostExecutionDumpException`.
///
/// PORT: the aquery dump (`ActionGraphDump`'s output handlers, `AqueryProcessor.dumpActionGraph`)
/// is ported in blaze_cquery, which depends on this crate; the build command installs it
/// ([`BuildTool::with_aquery_dump_after_build`]).
// Java: com/google/devtools/build/lib/buildtool/BuildTool.java:774 BuildTool.dumpSkyframeStateAfterBuild
// Java: com/google/devtools/build/lib/buildtool/PostExecutionDumpException.java:17 PostExecutionDumpException
// PORT: skipped (rust-idiom), the exception is its message (`Err(String)`); its one handler (BuildTool.java:991) reads only getMessage(), and the thrower builds the cause-only constructor's message (the cause's toString()): PostExecutionDumpException.<init>
pub trait AqueryDumpAfterBuild {
    fn dump_skyframe_state_after_build(
        &self,
        skyframe_executor: &SkyframeExecutor,
        request: &BuildRequest,
        format: &str,
        output_file_path_fragment: Option<&PathFragment>,
    ) -> Result<(), String>;
}

/// What the `catch (InterruptedException e)` block of `processRequest` reads from the command
/// (BuildTool.java:943-960): the runtime's crash exit code, the pending exception of a module,
/// the event bus and the build result.
///
/// PORT: the port's seam. Java reads these from `env` (`CommandEnvironment`, its `BlazeRuntime`)
/// and from `result` (`BuildResult`), which this crate cannot name; the command that constructs
/// the `BuildTool` hands one object over ([`BuildTool::with_command_environment`]). Every
/// implementor answers from the command's own runtime: cquery and aquery reach the same block
/// in Java with the same runtime, so no implementor answers with a default.
pub trait CommandEnvironmentForInterruption {
    /// `env.getRuntime().getCrashExitCode()`.
    // Java: com/google/devtools/build/lib/runtime/BlazeRuntime.java:713 BlazeRuntime.getCrashExitCode
    fn get_crash_exit_code(&self) -> Option<DetailedExitCode>;

    /// `env.getPendingException()`.
    // Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:823 CommandEnvironment.getPendingException
    fn get_pending_exception(&self) -> Option<PendingException>;

    /// `env.getEventBus()`.
    // Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:511 CommandEnvironment.getEventBus
    fn get_event_bus(&self) -> Arc<dyn blaze_events::EventBus>;

    /// `result.setCatastrophe()`.
    // Java: com/google/devtools/build/lib/buildtool/BuildResult.java:132 BuildResult.setCatastrophe
    fn set_catastrophe(&self);
}

/// The parts of a module's pending `AbruptExitException` that `processRequest` reads: its
/// message, which `reportExceptionError` prints, and its detailed exit code.
///
/// PORT: the message is a `String`, not an `Option`: AbruptExitException.java's constructors
/// pass `detailedExitCode.getFailureDetail().getMessage()` (a proto string, never null) to
/// `super`, so `reportExceptionError`'s null check (BuildTool.java:853) never skips it.
#[derive(Clone, Debug)]
pub struct PendingException {
    pub message: String,
    pub detailed_exit_code: DetailedExitCode,
}

pub trait BuildEventHooks {
    /// At the start of the `try` block of `BuildTool.buildTargets`: `BuildStartingEvent`.
    ///
    /// PORT: `build`, `test` and `run` post it themselves before calling `process_request`
    /// (blaze_runtime commands/build.rs, where OutputFilteringModule's subscriber runs too); the
    /// commands whose `BuildTool` is constructed in another crate (`cquery`, `aquery`) get it
    /// here, where Java posts it.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:288 BuildTool.buildTargets
    fn build_starting(&self, _request: &BuildRequest) {}

    /// After the target patterns were evaluated: `TargetParsingCompleteEvent`
    /// (`TargetPatternPhaseFunction`) and `ExecRootEvent` (`BuildTool.buildTargets`).
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:311 BuildTool.buildTargets
    fn target_patterns_evaluated(
        &self,
        _request: &BuildRequest,
        _skyframe_executor: &SkyframeExecutor,
        _target_pattern_phase_value: &crate::target_pattern_phase::TargetPatternPhaseValue,
    ) {
    }

    /// After the project file was evaluated and its flags applied. Without project flags, the
    /// release of the tentative canonical command line (`ReleaseReplaceableBuildEvent`); with
    /// them, the applier has posted the final `CanonicalCommandLineEvent`.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:343 BuildTool.buildTargets
    fn project_evaluated(&self, _project_flags_applied: bool) {}

    /// The project file's active directories (`ProjectEvaluationResult.activeDirectoriesMatcher`),
    /// for Skyfocus at the end of a successful build.
    // PORT: no Java counterpart (Blaze calls run_skyfocus from the command, blaze_runtime
    // commands/build.rs, because three of its inputs are the command's: the build result's actual
    // targets (RuntimeExecutionPhase.build_result, set at build.rs:1615, :3083, :3276), the
    // persistent action cache (env.get_blaze_workspace(), build.rs:1125) and the output stream
    // (env.get_reporter_out_err(), build.rs:1138); Java passes the matcher to runSkyfocus in
    // BuildTool.buildTargets, BuildTool.java:425).
    fn active_directories_matcher(
        &self,
        _active_directories_matcher: Option<
            Arc<blaze_sky_loading::path_fragment_prefix_trie::PathFragmentPrefixTrie>,
        >,
    ) {
    }

    /// The finally block of `BuildTool.buildTargets` when there was no catastrophe:
    /// `env.ensureBuildInfoPosted()`. The workspace status actions will not run with certain
    /// flags, or if an error occurs early in the build; build info is posted on every build.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:450 BuildTool.buildTargets
    fn ensure_build_info_posted(&self) {}

    /// A request that does not analyze (`--noanalyze`): `NoAnalyzeEvent`, posted once loading is
    /// complete, before the failure of the target patterns (if any) is reported.
    // Java: com/google/devtools/build/lib/buildtool/AnalysisPhaseRunner.java:168 AnalysisPhaseRunner.execute
    // Java: com/google/devtools/build/lib/buildtool/AnalysisAndExecutionPhaseRunner.java:147 AnalysisAndExecutionPhaseRunner.execute
    fn no_analyze(&self) {}

    /// A request that analyzes but does not execute: `NoExecutionEvent`.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:560 BuildTool.buildTargetsWithoutMergedAnalysisExecution
    fn no_execution(&self) {}

    /// After a successful analysis: the analysis metrics (`AnalysisPhaseRunner`) and a
    /// `TargetConfiguredEvent` per top-level target.
    // Java: com/google/devtools/build/lib/buildtool/AnalysisPhaseRunner.java:101 AnalysisPhaseRunner.execute
    fn analysis_complete(
        &self,
        _request: &BuildRequest,
        _skyframe_executor: &SkyframeExecutor,
        _target_pattern_phase_value: &crate::target_pattern_phase::TargetPatternPhaseValue,
        _analysis_result: &AnalysisResult,
    ) {
    }
}

/// Provides the bulk of the implementation of the 'blaze build' command.
//
// Remote analysis caching (Skycache) needs --experimental_remote_analysis_cache_mode other than
// OFF, an option error in `project::evaluate_project_file` (with OFF Java uses
// DisabledDependenciesProvider, whose mode serializes nothing and logs no statistics):
// PORT: skipped, behind the remote analysis cache mode (an option error: out of scope, ruling of 2026-11-19): BuildTool.serializeValues BuildTool.tryWriteSkycacheMetadata BuildTool.logAnalysisCachingStats BuildTool.reportRemoteAnalysisServiceStats BuildTool.reportRemoteAnalysisCachingStats BuildTool.formatBytes
// PORT: skipped, behind the remote analysis cache mode (an option error: out of scope, ruling of 2026-11-19): BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.forAnalysis BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.finalizeActiveDirectoriesMatcher BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.<init> BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.initAnalysisObjectCodecs
// PORT: skipped, behind the remote analysis cache mode (an option error: out of scope, ruling of 2026-11-19): BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.mode BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.serializedFrontierProfile BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.hasActiveDirectoriesMatcher BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.withinActiveDirectories BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.getSkyValueVersion
// PORT: skipped, behind the remote analysis cache mode (an option error: out of scope, ruling of 2026-11-19): BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.getObjectCodecs BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.getFingerprintValueService BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.getFileInvalidationWriter BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.getAnalysisCacheClient BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.getMetadataWriter
// PORT: skipped, behind the remote analysis cache mode (an option error: out of scope, ruling of 2026-11-19): BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.getJsonLogWriter BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.recordRetrievalResult BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.recordSerializationException BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.setTopLevelConfigChecksum BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.setConfigMetadata
// PORT: skipped, behind the remote analysis cache mode (an option error: out of scope, ruling of 2026-11-19): BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.queryMetadataAndMaybeBailout BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.getConfigurationOptionsAsStrings BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.lookupKeysToInvalidate BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.getAnalysisCacheInvalidator
// PORT: skipped, behind the remote analysis cache mode (an option error: out of scope, ruling of 2026-11-19): BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.getSkycacheMetadataParams BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.bailedOut BuildTool.RemoteAnalysisCachingDependenciesProviderImpl.areMetadataQueriesEnabled
// Java: com/google/devtools/build/lib/buildtool/BuildTool.java:206 BuildTool
pub struct BuildTool<'a> {
    skyframe_executor: &'a SkyframeExecutor,
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:1243 BuildTool.getReporter
    reporter: Arc<dyn ExtendedEventHandler>,
    relative_working_directory: PathFragment,
    analysis_post_processor: &'a dyn AnalysisPostProcessor,
    execution_phase: Option<&'a dyn ExecutionPhase>,
    /// The `validator` argument of `processRequest` (`null` but for `run`).
    validator: Option<&'a dyn TargetValidator>,
    /// The build event stream's posting points (`None` without a build event stream).
    build_event_hooks: Option<&'a dyn BuildEventHooks>,
    /// `dumpSkyframeStateAfterBuild` (`--experimental_aquery_dump_after_build_format`).
    aquery_dump_after_build: Option<&'a dyn AqueryDumpAfterBuild>,
    /// Whether `buildTargets` called `buildTargetsWithMergedAnalysisExecution` (or the
    /// non-Skymeld variant): the target patterns were evaluated and validated and the project
    /// file was applied.
    /// PORT: Java's caller knows this by control flow (the `finally` block of that method, the
    /// `ExecutionTool` it creates); blaze_runtime's build command reads it after
    /// `process_request` returned.
    analysis_and_execution_entered: std::sync::atomic::AtomicBool,
    /// `env.getSkyframeExecutor().tracksStateForIncrementality()` for this command (the
    /// command environment decides it, `--track_incremental_state` and `--batch`).
    tracks_state_for_incrementality: bool,
    /// `env.getQuiescingExecutors()`.
    ///
    /// PORT: Java's runners read it from the command environment
    /// (AnalysisPhaseRunner.java:409, AnalysisAndExecutionPhaseRunner.java:216); this
    /// `BuildTool` has no environment, so the command hands it over
    /// ([`BuildTool::with_quiescing_executors`]).
    quiescing_executors:
        Option<Arc<dyn blaze_util::concurrent::quiescing_executors::QuiescingExecutors>>,
    /// `env` and `result` as the `catch (InterruptedException e)` block of `processRequest` reads
    /// them (see [`CommandEnvironmentForInterruption`]).
    command_environment: Option<&'a dyn CommandEnvironmentForInterruption>,
    /// The message of the `BuildFailedException` that `processRequest` caught (`Some(None)`:
    /// Java's null message); `None` when it caught none.
    ///
    /// PORT: Blaze-only. Java's test wrapper calls `buildTargets` itself and sees the exception
    /// (BlazeRuntimeWrapper.java:536); Blaze's test fixture runs the build command through the
    /// dispatcher, so the command hands the message back in its result
    /// (`BlazeCommandResult::get_build_failed_message`).
    build_failed_message: parking_lot::Mutex<Option<Option<String>>>,
}

impl<'a> BuildTool<'a> {
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:225 BuildTool.<init>
    pub fn new(
        skyframe_executor: &'a SkyframeExecutor,
        reporter: Arc<dyn ExtendedEventHandler>,
        relative_working_directory: PathFragment,
        post_processor: &'a dyn AnalysisPostProcessor,
        tracks_state_for_incrementality: bool,
    ) -> Self {
        BuildTool {
            skyframe_executor,
            reporter,
            relative_working_directory,
            analysis_post_processor: post_processor,
            execution_phase: None,
            validator: None,
            build_event_hooks: None,
            aquery_dump_after_build: None,
            analysis_and_execution_entered: std::sync::atomic::AtomicBool::new(false),
            tracks_state_for_incrementality,
            quiescing_executors: None,
            command_environment: None,
            build_failed_message: parking_lot::Mutex::new(None),
        }
    }

    /// The command's executors (`env.getQuiescingExecutors()`; see the field).
    pub fn with_quiescing_executors(
        mut self,
        quiescing_executors: Arc<
            dyn blaze_util::concurrent::quiescing_executors::QuiescingExecutors,
        >,
    ) -> Self {
        self.quiescing_executors = Some(quiescing_executors);
        self
    }

    /// `env.getQuiescingExecutors()`. A `BuildTool` built without
    /// [`BuildTool::with_quiescing_executors`] has none, and fails here rather than guess one.
    fn quiescing_executors(
        &self,
    ) -> &dyn blaze_util::concurrent::quiescing_executors::QuiescingExecutors {
        self.quiescing_executors.as_deref().expect(
            "IllegalStateException: the BuildTool was built without with_quiescing_executors",
        )
    }

    /// The command's environment as `processRequest`'s interruption handling reads it (see
    /// [`CommandEnvironmentForInterruption`]).
    pub fn with_command_environment(
        mut self,
        command_environment: &'a dyn CommandEnvironmentForInterruption,
    ) -> Self {
        self.command_environment = Some(command_environment);
        self
    }

    /// `env` and `result` of `processRequest`. A `BuildTool` built without
    /// [`BuildTool::with_command_environment`] has none, and fails here rather than guess one.
    fn command_environment(&self) -> &dyn CommandEnvironmentForInterruption {
        self.command_environment.expect(
            "IllegalStateException: the BuildTool was built without with_command_environment",
        )
    }

    /// Whether the last `process_request` got past `evaluateTargetPatterns` (the target
    /// validator included) and the project file into
    /// `buildTargetsWithMergedAnalysisExecution`, where Java creates the `ExecutionTool`.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:409 BuildTool.buildTargets
    pub fn analysis_and_execution_entered(&self) -> bool {
        self.analysis_and_execution_entered
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The message of the `BuildFailedException` that `processRequest` caught (see the field).
    pub fn get_build_failed_message(&self) -> Option<Option<String>> {
        self.build_failed_message.lock().clone()
    }

    /// The build event stream's posting points.
    pub fn with_build_event_hooks(mut self, hooks: &'a dyn BuildEventHooks) -> Self {
        self.build_event_hooks = Some(hooks);
        self
    }

    /// The target validator `processRequest` passes to `evaluateTargetPatterns` (`run`).
    pub fn with_target_validator(mut self, validator: &'a dyn TargetValidator) -> Self {
        self.validator = Some(validator);
        self
    }

    /// A build tool whose requests may execute (`build`, `test`).
    pub fn with_execution_phase(mut self, execution_phase: &'a dyn ExecutionPhase) -> Self {
        self.execution_phase = Some(execution_phase);
        self
    }

    /// Installs the implementation of `dumpSkyframeStateAfterBuild` (blaze_cquery ports the aquery
    /// dump).
    pub fn with_aquery_dump_after_build(mut self, dump: &'a dyn AqueryDumpAfterBuild) -> Self {
        self.aquery_dump_after_build = Some(dump);
        self
    }

    /// `--experimental_skyframe_memory_dump`: `Err` is the message of the
    /// `PostExecutionDumpException`.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:705 BuildTool.dumpSkyframeMemory
    fn dump_skyframe_memory(&self, format: &str) -> Result<(), String> {
        dump_skyframe_memory(
            self.tracks_state_for_incrementality,
            format,
            self.reporter.as_ref(),
        )
    }

    /// The crux of the build system: performs loading and analysis (and runs the post
    /// processor) for the targets of the request. Returns the command's detailed exit code.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:892 BuildTool.processRequest
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:858 BuildTool.processRequest
    pub fn process_request(&self, request: &BuildRequest) -> DetailedExitCode {
        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:903 BuildTool.processRequest
        let built = {
            let _c = blaze_util::profiler::Profiler::instance()
                .profile(blaze_util::profiler::ProfilerTask::INFO, "buildTargets");
            self.build_targets(request)
        };
        match built {
            Ok(()) => {
                // if (env.getSkyframeExecutor() instanceof SequencedSkyframeExecutor &&
                // request.getBuildOptions().skyframeMemoryDump != null) dumpSkyframeMemory(...):
                // Bazel's executor is the sequenced one.
                // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:922 BuildTool.processRequest
                if let Some(format) = &request.get_build_options().skyframe_memory_dump
                    && let Err(message) = self.dump_skyframe_memory(format)
                {
                    // catch (PostExecutionDumpException e): reportExceptionError(e)
                    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:991 BuildTool.processRequest
                    self.reporter.handle(&Event::error(message.clone()));
                    return DetailedExitCode::of(FailureDetail {
                        message,
                        category: Some(Category::ActionQuery(
                            blaze_protos::failure_details::ActionQuery {
                                code: blaze_protos::failure_details::action_query::Code::SkyframeStateAfterExecution
                                    as i32,
                            },
                        )),
                    });
                }
                DetailedExitCode::success()
            }
            Err(error @ BuildToolError::BuildFailed { .. }) => {
                let error_already_shown = error.is_error_already_shown();
                let BuildToolError::BuildFailed {
                    message,
                    failure_detail,
                    ..
                } = error
                else {
                    unreachable!("matched as a BuildFailedException")
                };
                *self.build_failed_message.lock() = Some(message.clone());
                // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:931 BuildTool.processRequest
                if !error_already_shown {
                    // The actual error has not already been reported by the Builder.
                    // reportExceptionError(e): only a non-null message.
                    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:852 BuildTool.reportExceptionError
                    if let Some(message) = message {
                        self.reporter.handle(&Event::error(message));
                    }
                }
                DetailedExitCode::of_exit_code(exit_code_of(&failure_detail), failure_detail)
            }
            // catch (InterruptedException e)
            Err(BuildToolError::Interrupted) => {
                handle_interrupted_build(&*self.reporter, self.command_environment())
            }
            // catch (TargetParsingException | LoadingFailedException e)
            Err(BuildToolError::TargetParsing {
                exception,
                detailed_exit_code,
            }) => {
                self.report_exception_error(exception.get_message());
                detailed_exit_code
            }
            Err(BuildToolError::LoadingFailed(e)) => {
                self.report_exception_error(&e.message);
                DetailedExitCode::of_exit_code(e.exit_code, e.failure_detail)
            }
            // catch (RepositoryMappingResolutionException e)
            Err(BuildToolError::RepositoryMappingResolution {
                message,
                detailed_exit_code,
            }) => {
                self.report_exception_error(&message);
                detailed_exit_code
            }
            Err(BuildToolError::ViewCreationFailed {
                message,
                failure_detail,
            }) => {
                self.report_exception_error(&message);
                DetailedExitCode::of_code(blaze_util::ExitCode::PARSING_FAILURE, failure_detail)
            }
            Err(BuildToolError::Exit(detailed_exit_code)) => {
                if let Some(failure_detail) = detailed_exit_code.get_failure_detail() {
                    self.report_exception_error(&failure_detail.message);
                }
                detailed_exit_code
            }
            Err(BuildToolError::InvalidConfiguration(e)) => {
                self.report_exception_error(e.get_message());
                invalid_configuration_detailed_exit_code(&e)
            }
        }
    }

    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:852 BuildTool.reportExceptionError
    fn report_exception_error(&self, message: &str) {
        self.reporter.handle(&Event::error(message));
    }

    /// The crux of the build system. Builds the targets specified in the request.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:257 BuildTool.buildTargets
    fn build_targets(&self, request: &BuildRequest) -> Result<(), BuildToolError> {
        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:276 BuildTool.buildTargets
        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:1211 BuildTool.validateOptions
        {
            let _c = blaze_util::profiler::Profiler::instance().profile_info("validateOptions");
            for issue in request.validate_options() {
                self.reporter.handle(&Event::warn(issue));
            }
        }
        // buildOptions = runtime.createBuildOptions(request), under the task
        // "createBuildOptions": the executor was created with the request's build options (see
        // skyframe_executor.rs).
        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:280 BuildTool.buildTargets
        let build_options = {
            let _c = blaze_util::profiler::Profiler::instance().profile_info("createBuildOptions");
            self.skyframe_executor
                .get_top_level_build_options()
                .expect("IllegalStateException: the executor has no build options")
        };
        // try { ... } finally { if (!catastrophe) { ... env.ensureBuildInfoPosted(); } }
        // PORT: a catastrophe (Error | RuntimeException) is a panic that unwinds past this
        // point, so the finally block runs on every return.
        // BuildStartingEvent.create(env, request): env.determineOutputFileSystem() runs under the
        // profiler task "Finding output file system". The name it computes
        // (`outputService.getFileSystemName(...)`) is only read by the event's
        // `outputFileSystem()`, which nothing reads (see blaze_bep's buildtool_events.rs), so the
        // task is all that remains of it.
        // Both run under the task "BuildStartingEvent". PORT: for `build`, `test` and `run` the
        // event's subscribers ran before `process_request` (see `BuildEventHooks::build_starting`),
        // so here the task holds only the output file system task.
        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:287 BuildTool.buildTargets
        // Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:989 CommandEnvironment.determineOutputFileSystem
        {
            let _c = blaze_util::profiler::Profiler::instance().profile_info("BuildStartingEvent");
            drop(
                blaze_util::profiler::Profiler::instance()
                    .profile_info("Finding output file system"),
            );
            // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:288 BuildTool.buildTargets
            if let Some(hooks) = self.build_event_hooks {
                hooks.build_starting(request);
            }
        }
        let result = self.build_targets_try(request, build_options);
        // Delete dirty nodes to ensure that they do not accumulate indefinitely.
        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:443 BuildTool.buildTargets
        let version_window = request.version_window_for_dirty_node_gc;
        if version_window != -1 {
            self.skyframe_executor.delete_old_nodes(version_window);
        }
        if let Some(hooks) = self.build_event_hooks {
            hooks.ensure_build_info_posted();
        }
        result
    }

    /// The `try` block of `BuildTool.buildTargets`.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:286 BuildTool.buildTargets
    fn build_targets_try(
        &self,
        request: &BuildRequest,
        build_options: Arc<BuildOptions>,
    ) -> Result<(), BuildToolError> {
        // PORT: the progress receivers are process-wide (one command per process); Java resets
        // them when the build's loading starts (SkyframeExecutor / SkyframeBuildView).
        // PORT: the package progress is not reset here: Java resets it in
        // SkyframeExecutor.preparePackageLoading, before the build settings of the command line
        // are loaded (BlazeOptionHandler.parseStarlarkOptions), and counts those packages too
        // (blaze_sky_loading::package_progress_receiver, module comment).
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1742 SkyframeExecutor.preparePackageLoading
        blaze_sky_analysis::analysis_progress_receiver::ANALYSIS_PROGRESS.reset();
        // PORT: BuildStartingEvent and ExecRootEvent are posted by the command, which builds
        // the build event stream (blaze_runtime commands/bep.rs); initializeOutputFilter belongs
        // to the UI.
        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:298 BuildTool.buildTargets
        blaze_util::profiler::Profiler::instance()
            .mark_phase(blaze_util::profiler::ProfilePhase::TARGET_PATTERN_EVAL)
            .map_err(|_| BuildToolError::Interrupted)?;
        let c = blaze_util::profiler::Profiler::instance().profile_info("evaluateTargetPatterns");
        let target_pattern_phase_value = self.evaluate_target_patterns(request);
        drop(c);
        let target_pattern_phase_value = target_pattern_phase_value?;
        if let Some(hooks) = self.build_event_hooks {
            hooks.target_patterns_evaluated(
                request,
                self.skyframe_executor,
                &target_pattern_phase_value,
            );
        }

        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:315 BuildTool.buildTargets
        let target_patterns_for_project_resolution = match &request.targets_for_project_resolution {
            None => None,
            // Don't report this because it'll throw off our tracking of the complete target set.
            Some(targets) => {
                Some(self.evaluate_target_patterns_for(Arc::new(NoopHandler), targets, request)?)
            }
        };
        let target_patterns_for_project_resolution = target_patterns_for_project_resolution
            .as_ref()
            .unwrap_or(&target_pattern_phase_value);
        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:343 BuildTool.buildTargets
        let project_evaluation_result = crate::project::evaluate_project_file(
            request.get_remote_analysis_caching_options(),
            request.get_build_options(),
            &build_options,
            target_patterns_for_project_resolution.get_non_expanded_labels(),
            &request.project_options_context,
            self.skyframe_executor,
            self.reporter.clone(),
        )
        .map_err(|e| match e {
            crate::project::ProjectEvaluationError::LoadingFailed(e) => {
                BuildToolError::LoadingFailed(e)
            }
            crate::project::ProjectEvaluationError::InvalidConfiguration(e) => {
                BuildToolError::InvalidConfiguration(e)
            }
            crate::project::ProjectEvaluationError::Exit(e) => BuildToolError::Exit(e),
        })?;
        let mut build_options = build_options;
        if !project_evaluation_result.build_options.is_empty() {
            // First parse the native options from the project file, then its Starlark options;
            // buildOptions = runtime.createBuildOptions(optionsParser).
            // The applier posts the CanonicalCommandLineEvent (UpdateOptionsEvent has no
            // subscriber at the pin).
            let project_file = project_evaluation_result
                .project_file
                .as_ref()
                .expect("projectFile().get()");
            build_options = match &request.project_options_applier {
                Some(applier) => Arc::new(applier.apply(
                    project_file,
                    &project_evaluation_result.build_options,
                    self.skyframe_executor,
                )?),
                // PORT: an invariant of the wiring: every command that runs BuildTool sets the
                // applier (blaze_runtime commands/build.rs `run_build`, commands/cquery.rs and
                // commands/aquery.rs `configure_request`).
                None => panic!(
                    "IllegalStateException: no project options applier for the {} command",
                    request.command_name
                ),
            };
        }
        if let Some(hooks) = self.build_event_hooks {
            hooks.project_evaluated(!project_evaluation_result.build_options.is_empty());
            hooks.active_directories_matcher(
                project_evaluation_result.active_directories_matcher.clone(),
            );
        }

        self.analysis_and_execution_entered
            .store(true, std::sync::atomic::Ordering::SeqCst);
        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:410 BuildTool.buildTargets
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1795 SkyframeExecutor.isMergedSkyframeAnalysisExecution
        if request.with_merged_analysis_and_execution_source_of_truth() {
            return self.build_targets_with_merged_analysis_execution(
                request,
                &target_pattern_phase_value,
                &build_options,
            );
        }

        // buildTargetsWithoutMergedAnalysisExecution
        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:496 BuildTool.buildTargetsWithoutMergedAnalysisExecution
        let analysis_result = analysis_phase_runner::execute(
            self.skyframe_executor,
            &self.reporter,
            &self.relative_working_directory,
            request,
            &target_pattern_phase_value,
            &build_options,
            self.quiescing_executors(),
        );
        // env.getReporter().post(new NoAnalyzeEvent()): AnalysisPhaseRunner posts it after
        // "Loading complete." and before it reports a target pattern failure, so it is posted
        // whether or not the runner failed.
        if !request.perform_analysis_phase
            && let Some(hooks) = self.build_event_hooks
        {
            hooks.no_analyze();
        }
        let analysis_result = analysis_result?;
        if request.perform_analysis_phase {
            let analysis_result =
                analysis_result.expect("analysis result of a request that analyzes");
            if let Some(hooks) = self.build_event_hooks {
                hooks.analysis_complete(
                    request,
                    self.skyframe_executor,
                    &target_pattern_phase_value,
                    &analysis_result,
                );
            }
            self.analysis_post_processor.process(
                request,
                self.skyframe_executor,
                &analysis_result,
            )?;

            // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:1141 BuildTool.needsExecutionPhase
            if request.perform_execution_phase {
                match self.execution_phase {
                    Some(execution_phase) => execution_phase.execute_build(
                        request,
                        self.skyframe_executor,
                        &target_pattern_phase_value,
                        &analysis_result,
                    )?,
                    // PORT: an invariant of the wiring: blaze_runtime commands/build.rs
                    // `run_build` sets the execution phase for every command that executes;
                    // cquery and aquery force `--nobuild` (blaze_cquery cquery_command.rs,
                    // aquery_command.rs; Java CqueryCommand.java:92, AqueryCommand.java:74).
                    None => panic!(
                        "IllegalStateException: no execution tool for the {} command",
                        request.command_name
                    ),
                }
            } else if let Some(hooks) = self.build_event_hooks {
                // env.getReporter().post(new NoExecutionEvent())
                // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:560 BuildTool.buildTargetsWithoutMergedAnalysisExecution
                hooks.no_execution();
            }
            if let Some(delayed_failure_detail) = analysis_result.get_failure_detail() {
                // new BuildFailedException(message, detailedExitCode): errorAlreadyShown false.
                // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:564 BuildTool.buildTargetsWithoutMergedAnalysisExecution
                return Err(BuildToolError::BuildFailed {
                    message: Some(delayed_failure_detail.message.clone()),
                    error_already_shown: false,
                    failure_detail: delayed_failure_detail.clone(),
                });
            }

            // Only run this post-build step for builds with SequencedSkyframeExecutor. Enabling
            // the aquery dump format feature will disable Skymeld, so it only runs in the
            // non-Skymeld path.
            // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:570 BuildTool.buildTargetsWithoutMergedAnalysisExecution
            let build_options = request.get_build_options();
            if let Some(format) = &build_options.aquery_dump_after_build_format {
                // Java calls dumpSkyframeStateAfterBuild whenever the format is set. Blaze's
                // two product constructions of a BuildTool always give the hook (blaze_runtime
                // commands/build.rs `run_build`, blaze_cquery commands/mod.rs for cquery and
                // aquery), so a missing one is a wiring error.
                // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:570 BuildTool.buildTargetsWithoutMergedAnalysisExecution
                let Some(dump) = self.aquery_dump_after_build else {
                    unreachable!(
                        "no aquery dump hook for the {} command (BuildTool.java:570 always dumps)",
                        request.command_name
                    );
                };
                if let Err(message) = dump.dump_skyframe_state_after_build(
                    self.skyframe_executor,
                    request,
                    format,
                    build_options
                        .aquery_dump_after_build_output_file
                        .as_ref()
                        .map(|f| &f.0),
                ) {
                    // catch (PostExecutionDumpException e) in processRequest
                    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:991 BuildTool.processRequest
                    return Err(BuildToolError::Exit(DetailedExitCode::of(FailureDetail {
                        message,
                        category: Some(Category::ActionQuery(
                            blaze_protos::failure_details::ActionQuery {
                                code: blaze_protos::failure_details::action_query::Code::SkyframeStateAfterExecution
                                    as i32,
                            },
                        )),
                    })));
                }
            }
        } else {
            // executionTool = new ExecutionTool(env, request), created whether or not the request
            // analyzes.
            // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:520 BuildTool.buildTargetsWithoutMergedAnalysisExecution
            self.analysis_post_processor
                .process_without_analysis(request, self.skyframe_executor)?;
        }
        Ok(())
    }

    /// Performs the merged analysis and execution phase.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:595 BuildTool.buildTargetsWithMergedAnalysisExecution
    fn build_targets_with_merged_analysis_execution(
        &self,
        request: &BuildRequest,
        target_pattern_phase_value: &crate::target_pattern_phase::TargetPatternPhaseValue,
        build_options: &Arc<BuildOptions>,
    ) -> Result<(), BuildToolError> {
        // See https://github.com/bazelbuild/rules_nodejs/issues/3693.
        self.skyframe_executor.clear_syscall_cache();

        // ExecutionTool executionTool = new ExecutionTool(env, request);
        self.analysis_post_processor
            .before_merged_analysis(request, self.skyframe_executor)?;
        // PORT: an invariant of the wiring: blaze_runtime commands/build.rs `run_build` sets the
        // execution phase for every command that can merge analysis and execution; cquery and
        // aquery force `--nobuild` (blaze_cquery cquery_command.rs, aquery_command.rs).
        let Some(execution_phase) = self.execution_phase else {
            panic!(
                "IllegalStateException: no execution tool for the {} command",
                request.command_name
            );
        };
        // This timer measures time from the first execution activity to the last.
        // PORT: the execution timer is the command's build event stream support's (it starts
        // with the first SomeExecutionStartedEvent counted in execution time).

        // TODO(b/199053098): implement support for --nobuild.
        let analysis_and_execution_result = crate::analysis_and_execution_phase_runner::execute(
            self.skyframe_executor,
            &self.reporter,
            &self.relative_working_directory,
            request,
            build_options,
            target_pattern_phase_value,
            execution_phase,
            &|| self.analysis_post_processor.throw_pending_exception(),
            self.quiescing_executors(),
        );
        // env.getReporter().post(new NoAnalyzeEvent()): the runner posts it after "Loading
        // complete." and before it reports a target pattern failure.
        if !request.perform_analysis_phase
            && let Some(hooks) = self.build_event_hooks
        {
            hooks.no_analyze();
        }
        // buildCompleted: the try block returned, or threw one of the non-catastrophic
        // InvalidConfigurationException, RepositoryMappingResolutionException,
        // ViewCreationFailedException, BuildFailedException, TestExecException.
        let build_completed = match &analysis_and_execution_result {
            Ok(_) => true,
            Err(
                crate::analysis_and_execution_phase_runner::AnalysisAndExecutionError::Execution(_),
            ) => true,
            Err(
                crate::analysis_and_execution_phase_runner::AnalysisAndExecutionError::BuildTool(e),
            ) => matches!(
                e,
                BuildToolError::InvalidConfiguration(_)
                    | BuildToolError::RepositoryMappingResolution { .. }
                    | BuildToolError::ViewCreationFailed { .. }
                    | BuildToolError::BuildFailed { .. }
            ),
        };
        // finally { ... }
        // PORT: a catastrophe (Error | RuntimeException) is a panic, which skips the finally
        // block as hasCatastrophe skips nonCatastrophicFinalizations.
        execution_phase.merged_finalizations(
            request,
            self.skyframe_executor,
            build_completed,
            analysis_and_execution_result.as_ref().err(),
        )?;

        let analysis_and_execution_result = match analysis_and_execution_result {
            Ok(result) => result,
            Err(
                crate::analysis_and_execution_phase_runner::AnalysisAndExecutionError::BuildTool(e),
            ) => return Err(e),
            Err(
                crate::analysis_and_execution_phase_runner::AnalysisAndExecutionError::Execution(
                    crate::skyframe_error_processor::RethrownException::BuildFailed {
                        error, ..
                    },
                ),
            ) => return Err(error),
            Err(
                crate::analysis_and_execution_phase_runner::AnalysisAndExecutionError::Execution(
                    crate::skyframe_error_processor::RethrownException::TestExec(message),
                ),
            ) => {
                // processRequest, `catch (TestExecException e)`: ExitCode.SUCCESS means that
                // build was successful. Real return code of program is going to be calculated in
                // TestCommand.doTest(). reportExceptionError(e).
                // PORT: BuildToolError has no TestExecException; it is caught here, where
                // nothing of buildTargets is left to run (the finally block of buildTargets runs
                // in the caller).
                // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:974 BuildTool.processRequest
                self.report_exception_error(&message);
                return Ok(());
            }
        };

        // This value is null when there's no analysis.
        let Some(analysis_and_execution_result) = analysis_and_execution_result else {
            return Ok(());
        };
        // The analysis metrics of the build event stream (the AnalysisPhaseCompleteEvent and
        // AnalysisGraphStatsEvent of analysisFinishedCallback reach the metrics collector here).
        if let Some(hooks) = self.build_event_hooks {
            hooks.analysis_complete(
                request,
                self.skyframe_executor,
                target_pattern_phase_value,
                &analysis_and_execution_result,
            );
        }

        // This is the --keep_going code path: Time to throw the delayed exceptions.
        // Keeping legacy behavior: for execution errors, keep the message of the
        // BuildFailedException empty.
        if let Some(execution_detailed_exit_code) =
            analysis_and_execution_result.get_execution_detailed_exit_code()
        {
            // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:694 BuildTool.buildTargetsWithMergedAnalysisExecution
            return Err(BuildToolError::BuildFailed {
                message: None,
                error_already_shown: false,
                failure_detail: execution_detailed_exit_code
                    .get_failure_detail()
                    .cloned()
                    .expect("an execution exit code has a failure detail"),
            });
        }

        if let Some(delayed_failure_detail) = analysis_and_execution_result.get_failure_detail() {
            // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:700 BuildTool.buildTargetsWithMergedAnalysisExecution
            return Err(BuildToolError::BuildFailed {
                message: Some(delayed_failure_detail.message.clone()),
                error_already_shown: false,
                failure_detail: delayed_failure_detail.clone(),
            });
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:468 BuildTool.evaluateTargetPatterns
    fn evaluate_target_patterns(
        &self,
        request: &BuildRequest,
    ) -> Result<crate::target_pattern_phase::TargetPatternPhaseValue, BuildToolError> {
        self.evaluate_target_patterns_for(self.reporter.clone(), &request.targets, request)
    }

    /// `evaluateTargetPatterns` with its reporter and targets: the request's, or the targets for
    /// project resolution with a no-op handler.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:468 BuildTool.evaluateTargetPatterns
    fn evaluate_target_patterns_for(
        &self,
        reporter: Arc<dyn ExtendedEventHandler>,
        targets: &[String],
        request: &BuildRequest,
    ) -> Result<crate::target_pattern_phase::TargetPatternPhaseValue, BuildToolError> {
        let result = self
            .skyframe_executor
            .load_target_patterns_with_filters_detailed(
                reporter.clone(),
                targets,
                &self.relative_working_directory,
                &request.loading_options,
                request.loading_phase_threads,
                request.keep_going,
                request.should_run_tests(),
            )
            .map_err(|e| match e {
                TargetPatternPhaseDetailedError::TargetParsing {
                    exception,
                    detailed_exit_code,
                } => BuildToolError::TargetParsing {
                    exception,
                    detailed_exit_code,
                },
                TargetPatternPhaseDetailedError::Interrupted => BuildToolError::Interrupted,
            })?;
        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:488 BuildTool.evaluateTargetPatterns
        if let Some(validator) = self.validator {
            let target_labels = result
                .get_targets(reporter, self.skyframe_executor.get_package_manager())
                .map_err(|_| BuildToolError::Interrupted)?;
            validator
                .validate_targets(&target_labels, request.keep_going)
                .map_err(BuildToolError::LoadingFailed)?;
        }
        Ok(result)
    }
}

/// `DetailedExitCode.of(failureDetail)` for the categories the analysis phase produces: the
/// numeric exit code from the code's `(metadata) = { exit_code: N }` in failure_details.proto.
pub fn exit_code_of(failure_detail: &FailureDetail) -> i32 {
    match &failure_detail.category {
        // The generated FailureDetails metadata (failure_details.proto `exit_code`).
        Some(Category::Analysis(_)) => {
            blaze_util::DetailedExitCode::get_numeric_exit_code(failure_detail)
        }
        Some(Category::TargetPatterns(t)) => {
            blaze_query_engine::detailed_exit_code::target_patterns_code_exit_code(t.code)
        }
        Some(Category::Interrupted(_)) => INTERRUPTED_EXIT_CODE,
        Some(Category::BuildConfiguration(b)) => build_configuration_exit_code(b.code),
        _ => DetailedExitCode::get_exit_code_for(failure_detail),
    }
}

/// `BuildConfiguration.Code` exit codes (failure_details.proto).
fn build_configuration_exit_code(code: i32) -> i32 {
    match code {
        // BUILD_CONFIGURATION_UNKNOWN
        0 => 37,
        // PLATFORM_MAPPINGS_FILE_IS_DIRECTORY, PLATFORM_MAPPINGS_FILE_NOT_FOUND,
        // TOP_LEVEL_CONFIGURATION_CREATION_FAILURE
        2..=4 => 1,
        _ => 2,
    }
}

/// `InvalidConfigurationException.getDetailedExitCode()`.
pub fn invalid_configuration_detailed_exit_code(
    e: &InvalidConfigurationException,
) -> DetailedExitCode {
    // An InvalidConfigurationException that wraps a ToolchainException keeps its Toolchain code
    // (SkyframeExecutor.getConfiguration: `new InvalidConfigurationException(
    // detailedException.getDetailedExitCode(), e)`).
    // A wrapped NoSuchThingException keeps its PackageLoading code
    // (SkyframeExecutor.createBuildConfigurationKey: `new InvalidConfigurationException(
    // noSuchThingException.getDetailedExitCode(), e)`; analysis review R2-9).
    // The wrapped detailed exit code keeps its own message (`detail_message`) when it has one.
    let detail_message = e.detail_message.as_deref().unwrap_or(e.get_message());
    if let Some(code) = e.package_loading_code {
        return DetailedExitCode::of(FailureDetail {
            message: detail_message.to_owned(),
            category: Some(Category::PackageLoading(failure_details::PackageLoading {
                code,
            })),
        });
    }
    if let Some(name) = &e.wrapped_failure_code {
        let (category, code) = match name.split_once('.') {
            Some((category, code)) => (category, Some(code)),
            None => (name.as_str(), None),
        };
        let util = blaze_util::DetailedExitCode::of_category_name(detail_message, category, code)
            .unwrap_or_else(|| panic!("IllegalArgumentException: no FailureDetail code {name}"));
        return DetailedExitCode::of(util.get_failure_detail().expect("a FailureDetail").clone());
    }
    if let Some(toolchain_code) = e.code.strip_prefix("Toolchain.") {
        let code = failure_details::toolchain::Code::from_str_name(toolchain_code)
            .unwrap_or_else(|| panic!("IllegalArgumentException: Toolchain.Code {toolchain_code}"));
        return DetailedExitCode::of(FailureDetail {
            message: e.get_message().to_owned(),
            category: Some(Category::Toolchain(failure_details::Toolchain {
                code: code as i32,
            })),
        });
    }
    let code = failure_details::build_configuration::Code::from_str_name(e.code)
        .unwrap_or(failure_details::build_configuration::Code::BuildConfigurationUnknown);
    DetailedExitCode::of_exit_code(
        build_configuration_exit_code(code as i32),
        FailureDetail {
            message: e.get_message().to_owned(),
            category: Some(Category::BuildConfiguration(
                failure_details::BuildConfiguration { code: code as i32 },
            )),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_configuration_exit_codes_follow_the_proto_metadata() {
        assert_eq!(build_configuration_exit_code(0), 37);
        assert_eq!(build_configuration_exit_code(1), 2);
        assert_eq!(build_configuration_exit_code(3), 1);
        assert_eq!(build_configuration_exit_code(6), 2);
    }

    // SkyframeExecutor.createBuildConfigurationKey wraps a NoSuchThingException with its own
    // detailed exit code; PACKAGE_MISSING (11) has exit_code 1 in failure_details.proto, where
    // PLATFORM_MAPPING_EVALUATION_FAILURE has 2 (analysis review R2-9).
    #[test]
    fn wrapped_no_such_thing_keeps_its_package_loading_code() {
        let e = InvalidConfigurationException::with_package_loading_code("no such package", 11);
        let d = invalid_configuration_detailed_exit_code(&e);
        assert_eq!(d.get_exit_code(), 1);
        assert!(matches!(
            d.get_failure_detail().and_then(|f| f.category.as_ref()),
            Some(Category::PackageLoading(p)) if p.code == 11
        ));
    }
}

/// `--experimental_skyframe_memory_dump`: `Err` is the message of the
/// `PostExecutionDumpException`. `tracks_state_for_incrementality`:
/// `env.getSkyframeExecutor().tracksStateForIncrementality()`.
// Java: com/google/devtools/build/lib/buildtool/BuildTool.java:705 BuildTool.dumpSkyframeMemory
fn dump_skyframe_memory(
    tracks_state_for_incrementality: bool,
    format: &str,
    reporter: &dyn ExtendedEventHandler,
) -> Result<(), String> {
    if !tracks_state_for_incrementality {
        return Err(
            "Skyframe memory dump requested, but incremental state is not tracked".to_owned(),
        );
    }
    for flag in format.split(',') {
        match flag {
            // JSON is the only format we support, no need to note it explicitly
            "json" | "notransient" | "noconfig" | "noprecomputed" | "noworkspacestatus" => {}
            _ => return Err(format!("Unknown flag: '{flag}'")),
        }
    }
    // PORT: not applicable, 2026-12-04 (docs/not-ported.md): SkyframeMemoryDumper.dumpFull sizes
    // the JVM objects reachable from each node (ObjectGraphTraverser walks their fields by
    // reflection, MemoryAccountant sums the objects' sizes). The flag is accepted, no
    // `skyframe_memory.json` is written, and one warning says so.
    reporter.handle(&Event::warn(
        "--experimental_skyframe_memory_dump has no effect in Blaze: it reports the sizes of JVM \
         objects",
    ));
    Ok(())
}

/// The `catch (InterruptedException e)` block of `processRequest`: a crash exit code of the
/// runtime, else the code of a module's pending exception (reported), is the build's exit code
/// and sets the catastrophe; only a plain interruption reports "build interrupted" and posts
/// `BuildInterruptedEvent` on the event bus (not through the reporter: `Reporter.post` would
/// also hand it to the reporter's extended handlers, Reporter.java:136-146).
// Java: com/google/devtools/build/lib/buildtool/BuildTool.java:892 BuildTool.processRequest
fn handle_interrupted_build(
    reporter: &dyn ExtendedEventHandler,
    env: &dyn CommandEnvironmentForInterruption,
) -> DetailedExitCode {
    // We may have been interrupted by an error, or the user's interruption may have raced with
    // an error, so check to see if we should report that error code instead.
    let mut detailed_exit_code = env.get_crash_exit_code();
    let environment_pending_abrupt_exit_exception = env.get_pending_exception();
    if detailed_exit_code.is_none()
        && let Some(pending) = environment_pending_abrupt_exit_exception
    {
        detailed_exit_code = Some(pending.detailed_exit_code);
        // Report the exception from the environment - the exception we're handling here is just
        // an interruption.
        // reportExceptionError(environmentPendingAbruptExitException) (BuildTool.java:852).
        reporter.handle(&Event::error(pending.message));
    }
    match detailed_exit_code {
        None => {
            let message = "build interrupted";
            // InterruptedFailureDetails.detailedExitCode(message)
            let detailed_exit_code = DetailedExitCode::of_exit_code(
                INTERRUPTED_EXIT_CODE,
                FailureDetail {
                    message: message.to_owned(),
                    category: Some(Category::Interrupted(Interrupted {
                        code: interrupted::Code::Interrupted as i32,
                    })),
                },
            );
            reporter.handle(&Event::error(message));
            env.get_event_bus().post(Arc::new(
                blaze_bep::events::buildtool_events::BuildInterruptedEvent,
            ));
            detailed_exit_code
        }
        Some(detailed_exit_code) => {
            env.set_catastrophe();
            detailed_exit_code
        }
    }
}

#[cfg(test)]
mod interrupted_build_tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use blaze_bep::events::buildtool_events::BuildInterruptedEvent;
    use blaze_events::{EventKind, Postable, StoredEventHandler};
    use blaze_protos::failure_details::{
        Crash, FailureDetail, Interrupted, crash, failure_detail::Category, interrupted,
    };
    use blaze_query_engine::DetailedExitCode;

    use super::{CommandEnvironmentForInterruption, PendingException, handle_interrupted_build};

    #[derive(Default)]
    struct RecordingBus {
        posted: parking_lot::Mutex<Vec<Arc<dyn Postable>>>,
    }

    impl blaze_events::EventBus for RecordingBus {
        fn post(&self, event: Arc<dyn Postable>) {
            self.posted.lock().push(event);
        }
    }

    struct FakeEnvironment {
        crash_exit_code: Option<DetailedExitCode>,
        pending_exception: Option<PendingException>,
        bus: Arc<RecordingBus>,
        catastrophe: AtomicBool,
    }

    impl FakeEnvironment {
        fn new(
            crash_exit_code: Option<DetailedExitCode>,
            pending_exception: Option<PendingException>,
        ) -> Self {
            FakeEnvironment {
                crash_exit_code,
                pending_exception,
                bus: Arc::new(RecordingBus::default()),
                catastrophe: AtomicBool::new(false),
            }
        }

        fn build_interrupted_events_posted(&self) -> usize {
            self.bus
                .posted
                .lock()
                .iter()
                .filter(|event| {
                    let event: &dyn std::any::Any = event.as_ref();
                    event.downcast_ref::<BuildInterruptedEvent>().is_some()
                })
                .count()
        }
    }

    impl CommandEnvironmentForInterruption for FakeEnvironment {
        fn get_crash_exit_code(&self) -> Option<DetailedExitCode> {
            self.crash_exit_code.clone()
        }
        fn get_pending_exception(&self) -> Option<PendingException> {
            self.pending_exception.clone()
        }
        fn get_event_bus(&self) -> Arc<dyn blaze_events::EventBus> {
            self.bus.clone()
        }
        fn set_catastrophe(&self) {
            self.catastrophe.store(true, Ordering::SeqCst);
        }
    }

    fn crash_exit_code() -> DetailedExitCode {
        DetailedExitCode::of_exit_code(
            37,
            FailureDetail {
                message: "crashed".to_owned(),
                category: Some(Category::Crash(Crash {
                    code: crash::Code::CrashUnknown as i32,
                    ..Default::default()
                })),
            },
        )
    }

    fn pending_exception() -> PendingException {
        PendingException {
            message: "out of memory, a module asked to exit".to_owned(),
            detailed_exit_code: DetailedExitCode::of_exit_code(
                33,
                FailureDetail {
                    message: "out of memory, a module asked to exit".to_owned(),
                    category: Some(Category::Crash(Crash {
                        code: crash::Code::CrashOom as i32,
                        ..Default::default()
                    })),
                },
            ),
        }
    }

    /// Blaze only: BuildTool.java:953-957, a plain interruption: "build interrupted" as an error,
    /// the INTERRUPTED exit code, one `BuildInterruptedEvent` on the bus, no catastrophe.
    #[test]
    fn blaze_only_plain_interruption_reports_and_posts_one_build_interrupted_event() {
        let events = StoredEventHandler::new();
        let env = FakeEnvironment::new(None, None);
        let code = handle_interrupted_build(&events, &env);
        assert_eq!(
            code,
            DetailedExitCode::of_exit_code(
                8,
                FailureDetail {
                    message: "build interrupted".to_owned(),
                    category: Some(Category::Interrupted(Interrupted {
                        code: interrupted::Code::Interrupted as i32,
                    })),
                },
            )
        );
        let collected = events.get_events();
        assert_eq!(collected.len(), 1);
        assert_eq!(collected[0].get_kind(), EventKind::Error);
        assert_eq!(collected[0].get_message(), "build interrupted");
        assert_eq!(env.build_interrupted_events_posted(), 1);
        assert_eq!(env.bus.posted.lock().len(), 1);
        assert!(!env.catastrophe.load(Ordering::SeqCst));
    }

    /// Blaze only: BuildTool.java:946, :959: the runtime's crash exit code wins over a pending
    /// exception, nothing is reported or posted, and the catastrophe is set.
    #[test]
    fn blaze_only_crash_exit_code_wins_and_sets_the_catastrophe() {
        let events = StoredEventHandler::new();
        let env = FakeEnvironment::new(Some(crash_exit_code()), Some(pending_exception()));
        let code = handle_interrupted_build(&events, &env);
        assert_eq!(code, crash_exit_code());
        assert!(events.is_empty());
        assert!(env.bus.posted.lock().is_empty());
        assert!(env.catastrophe.load(Ordering::SeqCst));
    }

    /// Blaze only: BuildTool.java:947-951, :959: without a crash exit code, a module's pending
    /// exception gives the exit code and is reported; nothing is posted; the catastrophe is set.
    #[test]
    fn blaze_only_pending_exception_is_reported_and_its_code_returned() {
        let events = StoredEventHandler::new();
        let env = FakeEnvironment::new(None, Some(pending_exception()));
        let code = handle_interrupted_build(&events, &env);
        assert_eq!(code, pending_exception().detailed_exit_code);
        let collected = events.get_events();
        assert_eq!(collected.len(), 1);
        assert_eq!(collected[0].get_kind(), EventKind::Error);
        assert_eq!(
            collected[0].get_message(),
            "out of memory, a module asked to exit"
        );
        assert!(env.bus.posted.lock().is_empty());
        assert!(env.catastrophe.load(Ordering::SeqCst));
    }
}

#[cfg(test)]
mod skyframe_memory_dump_tests {
    use blaze_events::{EventKind, StoredEventHandler};

    use super::dump_skyframe_memory;

    /// The ruling of 2026-12-04 (docs/not-ported.md): Bazel's checks, then one warning and no
    /// dump.
    #[test]
    fn checks_then_one_warning() {
        let events = StoredEventHandler::new();
        assert_eq!(
            dump_skyframe_memory(false, "json", &events),
            Err("Skyframe memory dump requested, but incremental state is not tracked".to_owned())
        );
        assert_eq!(
            dump_skyframe_memory(true, "json,bogus", &events),
            Err("Unknown flag: 'bogus'".to_owned())
        );
        assert!(events.is_empty());
        assert_eq!(dump_skyframe_memory(true, "json,noconfig", &events), Ok(()));
        let collected = events.get_events();
        assert_eq!(collected.len(), 1);
        assert_eq!(collected[0].get_kind(), EventKind::Warning);
        assert_eq!(
            collected[0].get_message(),
            "--experimental_skyframe_memory_dump has no effect in Blaze: it reports the sizes of \
             JVM objects"
        );
    }
}

/// Returns the project directories found in a project file.
// Java: com/google/devtools/build/lib/buildtool/BuildTool.java:1218 BuildTool.getActiveDirectoriesMatcher
pub fn get_active_directories_matcher(
    project_file: &Label,
    skyframe_executor: &SkyframeExecutor,
    event_handler: Arc<dyn ExtendedEventHandler>,
) -> Result<
    blaze_sky_loading::path_fragment_prefix_trie::PathFragmentPrefixTrie,
    InvalidConfigurationException,
> {
    let key = blaze_sky_loading::project_function::ProjectKey::new(project_file.clone());
    // skyframeExecutor.evaluateSkyKeys(eventHandler, ImmutableList.of(key), /* keepGoing= */ false)
    // (SkyframeExecutor.java:2259).
    let sky_key = blaze_skyframe::SkyKey::new(key.clone());
    let result = skyframe_executor.evaluate_sky_keys(
        event_handler.clone(),
        std::slice::from_ref(&sky_key),
        /* keep_going= */ false,
    );

    if result.has_error() {
        // InvalidConfigurationException is chosen for convenience, and it's distinguished from
        // the other InvalidConfigurationException cases by Code.INVALID_PROJECT.
        // result.getError(): ErrorInfo.toString.
        return Err(InvalidConfigurationException::with_code(
            format!(
                "unexpected error reading project configuration: {:?}",
                result.get_first_error().expect("an error")
            ),
            "INVALID_PROJECT",
        ));
    }

    let value = result.get(&key).expect("PROJECT value");
    blaze_sky_loading::path_fragment_prefix_trie::PathFragmentPrefixTrie::of(
        &value.get_default_project_directories(),
    )
    .map_err(|e| {
        InvalidConfigurationException::with_code(
            format!("Active directories configuration error: {}", e),
            "INVALID_PROJECT",
        )
    })
}
