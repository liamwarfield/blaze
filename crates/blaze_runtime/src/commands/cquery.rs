//! `blaze cquery`: `runtime/commands/CqueryCommand.java` (the body is in
//! `blaze_cquery::commands::cquery_command`).

use blaze_build_config::top_level::create_build_options;
use blaze_buildtool::buildtool::execution_tool::{
    ActionCacheOptions, ExecutionToolConfig, prepare_for_execution_with_action_cache,
};
use blaze_cquery::commands::PostAnalysisCommandEnvironment;
use blaze_optdefs::command::build_request_options::BuildRequestOptions;
use blaze_optdefs::command::execution_options::ExecutionOptions;
use blaze_optdefs::fragment::test_configuration::TestConfigurationTestOptions;
use blaze_optdefs::misc::local_execution_options::LocalExecutionOptions;
use blaze_optdefs::misc::sandbox_options::SandboxOptions;
use blaze_options::Options;

use crate::command::{BlazeCommand, BlazeCommandResult, CommandAnnotation};
use crate::command_environment::CommandEnvironment;
use crate::command_registry::CQUERY_COMMAND;
use crate::commands::query::{
    AfterCommand, create_skyframe_executor, query_output_stream, reporter,
    to_runtime_detailed_exit_code,
};
use crate::options_result::OptionsParsingResult;

/// Handles the 'cquery' command on the Blaze command line.
// Java: com/google/devtools/build/lib/runtime/commands/CqueryCommand.java:77 CqueryCommand
pub struct CqueryCommand;

impl BlazeCommand for CqueryCommand {
    fn annotation(&self) -> &'static CommandAnnotation {
        &CQUERY_COMMAND
    }

    // Java: com/google/devtools/build/lib/runtime/commands/CqueryCommand.java:79 CqueryCommand.editOptions
    fn edit_options(&self, options_parser: &mut blaze_options::OptionsParser) {
        blaze_cquery::commands::cquery_command::edit_options(options_parser);
    }

    // Java: com/google/devtools/build/lib/runtime/commands/CqueryCommand.java:118 CqueryCommand.exec
    fn exec(
        &self,
        env: &mut CommandEnvironment,
        options: &OptionsParsingResult,
    ) -> BlazeCommandResult {
        // BuildTool.buildTargets: runtime.createBuildOptions(request).
        // PORT: the executor takes the build options as its baseline when it is created (see
        // blaze_sky_top::skyframe_executor).
        // The options carry the MODULE.bazel flag aliases the dispatcher injected
        // (BlazeCommandDispatcher.execExclusively).
        let build_options = create_build_options(
            &env.get_runtime().get_rule_class_provider().configuration,
            options,
        );
        let skyframe_executor = match create_skyframe_executor(env, Some(build_options)) {
            Ok(e) => e,
            Err(result) => return result,
        };
        let _after_command = AfterCommand::new(env, &skyframe_executor);
        // new ExecutionTool(env, request) (see `construct_execution_tool`).
        // BuildSummaryStatsModule's state for this request: executorInit when the ExecutionTool
        // is constructed, buildComplete in stopRequest.
        let collector = blaze_buildtool::buildtool::execution_tool::ExecutionEventCollector::new();
        // The constructed ExecutionTool: the `executionTool` of
        // BuildTool.buildTargetsWithoutMergedAnalysisExecution, whose `finally` shuts it down
        // (see `stop_request` below).
        let constructed_execution_tool: std::cell::RefCell<
            Option<blaze_buildtool::buildtool::execution_tool::PreparedExecution>,
        > = std::cell::RefCell::new(None);
        let execution_tool = || {
            construct_execution_tool(
                env,
                options,
                &collector,
                skyframe_executor.get_walkable_graph(),
                // env.getSkyframeBuildView().getArtifactFactory().
                skyframe_executor
                    .get_analysis_services()
                    .expect("analysis services after analysis")
                    .artifact_factory
                    .clone(),
                &constructed_execution_tool,
            )
        };
        // BuildRequest.getOptionsDescription(): the command's options.
        if let Some(bep) = env.get_bep() {
            bep.set_build_request_options(options);
        }
        // The build event stream's posting points (BuildTool's events).
        // The MetricsCollector (MetricsModule.beforeCommand) receives the analysis events too.
        let bep = env.get_bep().cloned();
        let metrics = env.get_metrics().cloned();
        let command_hooks = crate::commands::bep::CommandBuildEventHooks {
            bep: bep.as_deref(),
            metrics: metrics.as_deref(),
        };
        let build_event_hooks = crate::commands::cquery::PostAnalysisBuildEventHooks {
            ui_event_handler: env.get_ui_event_handler().cloned(),
            bep: Some(&command_hooks as &dyn blaze_sky_top::build_tool::BuildEventHooks),
        };
        // BuildTool.buildTargets: the project file's options go through the command's parser
        // (as for `build`, crate::commands::build).
        let config_flag_definitions = env.get_config_flag_definitions().clone();
        let project_options_applier: std::sync::Arc<
            dyn blaze_sky_top::build_tool::ProjectOptionsApplier,
        > = {
            let mut applier = crate::project_options::BuildProjectOptionsApplier::new(
                std::sync::Arc::new(options.clone()),
                env.get_relative_working_directory().clone(),
                reporter(env),
                env.get_runtime()
                    .get_rule_class_provider()
                    .configuration
                    .clone(),
            );
            if let Some(bep) = env.get_bep() {
                let bep = bep.clone();
                let product_name = env.get_runtime().get_product_name().to_string();
                let startup_options = env.get_runtime().get_startup_options_provider_arc();
                applier = applier.with_canonical_command_line_poster(Box::new(move |parser| {
                    bep.post_project_canonical_command_line(
                        &product_name,
                        startup_options.clone(),
                        "cquery",
                        parser,
                    )
                }));
            }
            std::sync::Arc::new(applier)
        };
        let configure_request = move |request: &mut blaze_sky_top::build_tool::BuildRequest| {
            request.project_options_context.config_flag_definitions =
                config_flag_definitions.clone();
            request.project_options_applier = Some(project_options_applier.clone());
        };
        // BuildTool.dumpSkyframeStateAfterBuild: no RemoteSupport here (commands/build.rs keeps
        // it); every uploader at the pin starts EMPTY_UPLOAD, as without remote.
        let aquery_dump_after_build =
            crate::commands::build::aquery_dump_after_build(env, options, None, reporter(env));
        // BuildTool.processRequest: `BuildResult result = new BuildResult(request.getStartTime())`
        // (the command's start time); its `catch (InterruptedException e)` block may mark it as
        // a catastrophe, and stopRequest reports it.
        let build_result =
            std::cell::RefCell::new(blaze_buildtool::buildtool::build_result::BuildResult::new(
                env.get_command_start_time(),
            ));
        let interruption_environment = crate::commands::build::CommandInterruptionEnvironment {
            env,
            build_result: &build_result,
        };
        let command_env = PostAnalysisCommandEnvironment {
            skyframe_executor: &skyframe_executor,
            reporter: reporter(env),
            output: query_output_stream(env),
            relative_working_directory: env.get_relative_working_directory().clone(),
            working_directory: env.get_working_directory().clone(),
            product_name: env.get_runtime().get_product_name().to_owned(),
            tracks_state_for_incrementality: env.tracks_state_for_incrementality(),
            available_processors: crate::local_resources::available_processors(),
            quiescing_executors: env.get_quiescing_executors(),
            stop_request: &|detailed_exit_code| {
                // ExecutionTool.shutdown() in the `finally` of
                // buildTargetsWithoutMergedAnalysisExecution (BuildTool.java:587-590), which
                // returns before processRequest's stopRequest.
                if let Some(tool) = constructed_execution_tool.borrow().as_ref() {
                    tool.shutdown();
                }
                crate::commands::build::stop_request_without_execution(
                    env,
                    &build_result,
                    detailed_exit_code,
                    &collector,
                )
            },
            options,
            execution_tool: &execution_tool,
            build_event_hooks: Some(&build_event_hooks),
            configure_request: &configure_request,
            aquery_dump_after_build: &aquery_dump_after_build,
            command_environment: &interruption_environment,
        };
        let detailed_exit_code = blaze_cquery::commands::cquery_command::exec(&command_env);
        BlazeCommandResult::detailed_exit_code(to_runtime_detailed_exit_code(detailed_exit_code))
    }
}

/// The subscribers of `BuildTool`'s events for the commands whose `BuildTool` is constructed in
/// `blaze_cquery` (`cquery`, `aquery`): the UI's (`UiEventHandler.buildStarted` on
/// `BuildStartingEvent`), then the build event stream's.
pub(crate) struct PostAnalysisBuildEventHooks<'a> {
    pub(crate) ui_event_handler: Option<std::sync::Arc<blaze_events::ui::UiEventHandler>>,
    pub(crate) bep: Option<&'a dyn blaze_sky_top::build_tool::BuildEventHooks>,
}

impl blaze_sky_top::build_tool::BuildEventHooks for PostAnalysisBuildEventHooks<'_> {
    fn build_starting(&self, request: &blaze_sky_top::build_tool::BuildRequest) {
        // Java: com/google/devtools/build/lib/runtime/UiEventHandler.java:658 UiEventHandler.buildStarted
        if let Some(handler) = &self.ui_event_handler {
            handler.build_started();
        }
        if let Some(bep) = self.bep {
            bep.build_starting(request);
        }
    }

    fn target_patterns_evaluated(
        &self,
        request: &blaze_sky_top::build_tool::BuildRequest,
        skyframe_executor: &blaze_sky_top::skyframe_executor::SkyframeExecutor,
        target_pattern_phase_value: &blaze_sky_top::target_pattern_phase::TargetPatternPhaseValue,
    ) {
        if let Some(bep) = self.bep {
            bep.target_patterns_evaluated(request, skyframe_executor, target_pattern_phase_value);
        }
    }

    fn project_evaluated(&self, project_flags_applied: bool) {
        if let Some(bep) = self.bep {
            bep.project_evaluated(project_flags_applied);
        }
    }

    fn ensure_build_info_posted(&self) {
        if let Some(bep) = self.bep {
            bep.ensure_build_info_posted();
        }
    }

    fn no_execution(&self) {
        if let Some(bep) = self.bep {
            bep.no_execution();
        }
    }

    fn analysis_complete(
        &self,
        request: &blaze_sky_top::build_tool::BuildRequest,
        skyframe_executor: &blaze_sky_top::skyframe_executor::SkyframeExecutor,
        target_pattern_phase_value: &blaze_sky_top::target_pattern_phase::TargetPatternPhaseValue,
        analysis_result: &blaze_sky_top::build_view::AnalysisResult,
    ) {
        if let Some(bep) = self.bep {
            bep.analysis_complete(
                request,
                skyframe_executor,
                target_pattern_phase_value,
                analysis_result,
            );
        }
    }
}

fn options_or_default<T: blaze_options::OptionsClass>(options: &OptionsParsingResult) -> T {
    options
        .get_options::<T>()
        .unwrap_or_else(Options::<T>::get_defaults)
}

/// `new ExecutionTool(env, request)` for cquery and aquery: Java constructs the tool after the
/// analysis (BuildTool.java:520) and its constructor registers the spawn strategies, failing
/// with an `AbruptExitException` for an unknown `--spawn_strategy` / `--strategy` value.
/// The executor setup is built as `build` builds it (commands/build.rs).
///
/// PORT: blaze_buildtool exposes the constructor only together with `prepareForExecution`
/// (`prepare_for_execution_with_action_cache`), which also recreates the action log directory
/// (`<output_base>/action_outs`); the action cache is not loaded. No spawn log context and no
/// output filter are given: neither takes part in the constructor's checks. The Bazel modules'
/// action contexts are build's (`bazel_per_build_registrations`), so `--test_strategy` and the
/// other restrictions are checked as for build. `artifact_factory` is
/// `env.getSkyframeBuildView().getArtifactFactory()`. The remote module's contributions are not
/// built (its support is private to commands/build.rs): its strategy is registered under the same
/// name, "remote", with or without remote caching or execution
/// (RemoteActionContextProvider.registerRemoteSpawnStrategy), so the remote options are passed with
/// the cache, executor, output service and downloader cleared (the placeholder provider) and the
/// remote-local fallback identifier kept; the validation of strategy names is the same.
/// The constructed tool is put into `constructed_execution_tool`; an `Err` leaves it empty, as
/// Java's `executionTool` stays null when the constructor throws.
// Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:151 ExecutionTool.<init>
// Java: com/google/devtools/build/lib/buildtool/BuildTool.java:520 BuildTool.buildTargetsWithoutMergedAnalysisExecution
pub(crate) fn construct_execution_tool(
    env: &CommandEnvironment,
    options: &OptionsParsingResult,
    collector: &blaze_buildtool::buildtool::execution_tool::ExecutionEventCollector,
    graph: std::sync::Arc<dyn blaze_skyframe::WalkableGraph>,
    artifact_factory: std::sync::Arc<blaze_actions::actions::artifact_factory::ArtifactFactory>,
    constructed_execution_tool: &std::cell::RefCell<
        Option<blaze_buildtool::buildtool::execution_tool::PreparedExecution>,
    >,
) -> Result<(), blaze_query_engine::DetailedExitCode> {
    let build_request_options: BuildRequestOptions = options_or_default(options);
    let execution_options: ExecutionOptions = options_or_default(options);
    let test_options: TestConfigurationTestOptions = options_or_default(options);
    let status_options: blaze_optdefs::command::workspace_status_action::WorkspaceStatusActionOptions =
        options_or_default(options);
    let keep_going = options
        .get_options::<blaze_optdefs::command::keep_going_option::KeepGoingOption>()
        .map(|o| o.keep_going)
        .unwrap_or(false);
    let directories = env.get_directories();
    let exec_root = env.get_exec_root();
    let jobs = if build_request_options.jobs > 0 {
        build_request_options.jobs as usize
    } else {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
    };
    let remote_options = options
        .get_options::<blaze_optdefs::misc::remote_options::RemoteOptions>()
        .map(|mut o| {
            o.remote_executor = None;
            o.remote_cache = None;
            o.disk_cache = None;
            o.remote_output_service = None;
            o.remote_downloader = None;
            o
        });
    let (module_spawn_strategy_registrations, module_action_context_registrations, module_names) =
        crate::commands::build::module_execution_hooks(env);
    let config = ExecutionToolConfig {
        bin_tools: env.get_blaze_workspace().get_bin_tools().clone(),
        persistent_action_cache: env.get_blaze_workspace().persistent_action_cache().clone(),
        strategy_policy: env
            .get_invocation_policy()
            .strategy_policy
            .clone()
            .unwrap_or_default(),
        file_system: env.get_output_base().get_file_system().clone(),
        output_base: env.get_output_base().clone(),
        exec_root: exec_root.clone(),
        install_base: directories.get_install_base().clone(),
        client_env: env.get_client_env().clone(),
        keep_going,
        verbose_failures: execution_options.verbose_failures,
        jobs,
        command_id: env.get_command_id().to_string(),
        execution_options: Some(execution_options.clone()),
        sandbox_options: Some(options_or_default::<SandboxOptions>(options)),
        local_execution_options: Some(options_or_default::<LocalExecutionOptions>(options)),
        remote_options,
        dynamic_execution_options: options.get_options::<
            blaze_optdefs::misc::dynamic_execution_options::DynamicExecutionOptions,
        >(),
        worker_options: options
            .get_options::<blaze_optdefs::misc::worker_options::WorkerOptions>(),
        package_path_entries: Vec::new(),
        repo_contents_cache_path: None,
        test_arguments: test_options.test_arguments.clone(),
        action_temps_directory: directories.get_action_temps_directory(&exec_root),
        writable_outputs: options
            .get_options::<blaze_optdefs::fragment::core_options::CoreOptions>()
            .map(|o| o.experimental_writable_outputs)
            .unwrap_or(false),
        archived_artifacts_mnemonics_filter: None,
        // Java: com/google/devtools/build/lib/skyframe/SkyframeActionExecutor.java:331 SkyframeActionExecutor.prepareForExecution
        throttle_action_cache_check: options
            .get_options::<blaze_optdefs::fragment::core_options::CoreOptions>()
            .map(|o| o.throttle_action_cache_check)
            .unwrap_or(true),
        // env.getOutputDirectoryHelper(), which ExecutionTool.createBuilder hands to the executor.
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:917 ExecutionTool.createBuilder
        output_directory_helper: env.output_directory_helper_holder().clone(),
        output_filter: None,
        remote: Default::default(),
        // The runtime modules' registerSpawnStrategies and registerActionContexts, as build
        // passes them (the ExecutionTool runs them in module order).
        module_spawn_strategy_registrations,
        module_action_context_registrations,
        module_names,
        bug_reporter: None,
    };
    // The Bazel modules' registerActionContexts, as build registers them.
    let per_build_registrations = blaze_sky_top::execution_phase::bazel_per_build_registrations(
        blaze_sky_top::execution_phase::BazelActionContextInputs {
            artifact_factory: artifact_factory.clone(),
            exec_root: exec_root.clone(),
            product_name: env.get_runtime().get_product_name().to_owned(),
            embed_label: status_options.embed_label.clone(),
            workspace_status_command: status_options.workspace_status_command.0.clone(),
            workspace: env
                .get_workspace()
                .cloned()
                .expect("the cquery command runs in a workspace"),
            sibling_repository_layout: options_or_default::<
                blaze_optdefs::command::build_language_options::BuildLanguageOptions,
            >(options)
            .experimental_sibling_repository_layout,
            test_summary_options: Some(std::sync::Arc::new(options_or_default::<
                blaze_optdefs::command::test_summary_options::TestSummaryOptions,
            >(options))),
            // IncludeScanningModule.executorInit, with LocalOutputService (no remote module
            // contributions here, see above).
            // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:112 IncludeScanningModule.executorInit
            include_scanner_lifecycle_manager: std::sync::Arc::new(
                blaze_rules::includescanning::IncludeScannerLifecycleManager::new(
                    artifact_factory,
                    &options_or_default::<
                        blaze_optdefs::misc::include_scanning_options::IncludeScanningOptions,
                    >(options),
                    blaze_rules::includescanning::use_async_execution(
                        options.get_options::<BuildRequestOptions>().as_ref(),
                    ),
                    true,
                ),
            ),
        },
    );
    let prepared = match prepare_for_execution_with_action_cache(
        &config,
        reporter(env),
        None,
        per_build_registrations,
        ActionCacheOptions {
            use_action_cache: false,
            ..ActionCacheOptions::default()
        },
    ) {
        Ok(prepared) => prepared,
        // Not a constructor failure in Java (prepareForExecution runs only for builds).
        Err(e) => panic!(
            "cannot set up the executor for {}: {e}",
            env.get_command_name()
        ),
    };
    // ExecutionTool.<init>: each module's executorInit (BuildSummaryStatsModule's registers the
    // CriticalPathComputer) runs before the spawn strategy registry is built.
    // Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:91 BuildSummaryStatsModule.executorInit
    collector.executor_init(
        execution_options.enable_critical_path_profiling,
        execution_options.stats_summary,
        blaze_buildtool::buildtool::execution_tool::can_be_shared_with_executor(
            prepared.executor.clone(),
        ),
        // PORT: the graph Java hands the CriticalPathComputer at construction
        // (`SkyframeExecutorWrappingWalkableGraph.of(env.getSkyframeExecutor())`,
        // BuildSummaryStatsModule.java:91-98), as the `Actions.getAction` reads of its
        // `actionChangePruned`; held weakly, as build_remote.rs's graph is (a strong hold would make
        // the evaluator own itself).
        {
            let graph = std::sync::Arc::downgrade(&graph);
            std::sync::Arc::new(
                move |action_lookup_data: &blaze_actions::ActionLookupData| {
                    graph.upgrade().map(|graph| {
                        crate::commands::print_action::get_action(&*graph, action_lookup_data)
                    })
                },
            )
        },
    );
    // catch (AbruptExitException e)
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:999 BuildTool.processRequest
    prepared.check_execution_tool_created().map_err(|e| {
        let failure_detail = e.failure_detail;
        blaze_query_engine::DetailedExitCode::of_exit_code(
            blaze_query_engine::DetailedExitCode::get_exit_code_for(&failure_detail),
            failure_detail,
        )
    })?;
    // `executionTool = new ExecutionTool(env, request)` returned: the tool is kept for the
    // `finally` that shuts it down (BuildTool.java:520, :587-590).
    *constructed_execution_tool.borrow_mut() = Some(prepared);
    Ok(())
}
