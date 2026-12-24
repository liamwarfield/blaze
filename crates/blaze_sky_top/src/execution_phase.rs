//! The execution side of the command's `SkyframeExecutor`: what `ExecutionTool.<init>` /
//! `prepareForExecution` set up (executor, action contexts, action cache) and the execution
//! SkyFunctions registered next to analysis in the single evaluator
//! (`SkyframeExecutor.skyFunctions`: ACTION_EXECUTION, ARTIFACT, TARGET_COMPLETION,
//! TEST_COMPLETION, BUILD_DRIVER).
//!
//! PORT: Java's `SkyframeExecutor` registers the execution functions once per server and
//! `ExecutionTool` configures the `SkyframeActionExecutor` per build after analysis. Blaze
//! builds one evaluator per command, so a command that executes hands an [`ExecutionSetup`] to
//! `SkyframeExecutor::create`, which prepares the executor (`prepareForExecution`: action output
//! directory, sandbox module, spawn strategies, action contexts, action cache) before analysis
//! and registers the execution functions with it. The effects are the same; they happen earlier.

use std::sync::Arc;

use blaze_analysis::analysis_services::AnalysisServices;
use blaze_buildtool::buildtool::execution_tool::{
    ActionCacheOptions, ExecutionToolConfig, PerBuildRegistration, PreparedExecution,
    create_execution, workspace_status_context_type,
};
use blaze_events::ExtendedEventHandler;
use blaze_exec::exec::module_action_context_registry::RegisteredContext;
use blaze_exec::exec::single_build_file_cache::SingleBuildFileCache;
use blaze_exec::exec::spawn_log_context::SpawnLogContext;
use blaze_optdefs::command::test_summary_options::TestSummaryOptions;
use blaze_optdefs::misc::include_scanning_options::IncludeScanningOptions;
use blaze_skyframe::EvaluatorBuilder;
use blaze_vfs::Path;

use crate::execution_seam::SkyframeAnalysisSeam;

/// What a command that executes actions hands the executor.
pub struct ExecutionSetup {
    pub config: ExecutionToolConfig,
    /// `--use_action_cache`.
    pub use_action_cache: bool,
    /// `--explain` is set.
    pub explain: bool,
    /// The `SpawnLogModule`'s context (`--execution_log_*_file`).
    pub spawn_log_context: Option<Arc<dyn SpawnLogContext>>,
    /// The command's `TestSummaryOptions` (`StandaloneModule`'s test strategy), `None` when the
    /// command has none.
    pub test_summary_options: Option<Arc<TestSummaryOptions>>,
    /// `--embed_label`, `--workspace_status_command` (`BazelWorkspaceStatusModule`).
    pub embed_label: String,
    pub workspace_status_command: blaze_vfs::PathFragment,
    /// The workspace (`BazelWorkspaceStatusModule` runs the status command there).
    pub workspace: Path,
    /// `--experimental_sibling_repository_layout`.
    pub sibling_repository_layout: bool,
    /// The build request's `IncludeScanningOptions` (IncludeScanningModule's lifecycle manager).
    pub include_scanning_options: IncludeScanningOptions,
    /// `--experimental_async_execution` (`BuildRequestOptions`), false when the command has
    /// none (`IncludeScanningModule.useAsyncExecution`).
    pub use_async_execution: bool,
}

/// The prepared execution of the command.
pub struct ExecutionState {
    pub prepared: PreparedExecution,
    /// The `SandboxModule` of this command, until [`ExecutionState::after_command`].
    sandbox_module: parking_lot::Mutex<Option<blaze_exec::sandbox::sandbox_module::SandboxModule>>,
    pub seam: Arc<SkyframeAnalysisSeam>,
    pub config: ExecutionToolConfig,
    /// `directories.getRelativeOutputPath()` (`<product name>-out`).
    relative_output_path: String,
}

impl ExecutionState {
    /// `new ExecutionTool(env, request)` and `init()` (see
    /// [`PreparedExecution::construct_execution_tool`]); an `Err` is the exec root's creation
    /// failure (`AbruptExitException` message). The constructor's own `AbruptExitException`s
    /// come from [`PreparedExecution::check_execution_tool_created`].
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:151 ExecutionTool.<init>
    pub fn construct_execution_tool(&self) -> Result<(), String> {
        let mut sandbox_module = self.sandbox_module.lock();
        let sandbox_module = sandbox_module
            .as_mut()
            .expect("IllegalStateException: the ExecutionTool after afterCommand");
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:158 ExecutionTool.<init>
        self.config
            .exec_root
            .create_directory_and_parents()
            .map_err(|e| format!("Execroot creation failed: {e}"))?;
        self.prepared
            .construct_execution_tool(&self.config, sandbox_module);
        Ok(())
    }

    /// `ExecutionTool.prepareForExecution` (see
    /// [`PreparedExecution::prepare_for_execution_phase`]) with
    /// `SkyframeActionExecutor.configure`'s file cache.
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:261 ExecutionTool.prepareForExecution
    pub fn prepare_for_execution_phase(
        &self,
        reporter: &dyn ExtendedEventHandler,
        executor_created: &dyn Fn(),
        drain_changed_files: &dyn Fn(),
        detect_modified_output_files: &dyn Fn(&blaze_vfs::ModifiedFileSet),
        merged: bool,
    ) -> Result<(), blaze_exec::exec::module_output_service::AbruptExitOrInterrupted> {
        self.prepared.prepare_for_execution_phase(
            &self.config,
            reporter,
            executor_created,
            drain_changed_files,
            detect_modified_output_files,
            merged,
        )?;
        // Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:1044 CommandEnvironment.getFileCache
        // (`new SingleBuildFileCache(execRoot, PathFragment.create(directories
        // .getRelativeOutputPath()), fs, syscallCache)`), which ExecutionTool hands to
        // SkyframeActionExecutor.configure.
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1027 SkyframeExecutor.configureActionExecutor
        self.prepared
            .executor
            .configure_file_cache(Arc::new(SingleBuildFileCache::new(
                self.config.exec_root.clone(),
                blaze_vfs::PathFragment::create(&self.relative_output_path),
            )));
        Ok(())
    }

    /// `SandboxModule.afterCommand`: cleans the sandbox base (Java runs it from
    /// `BlazeRuntime.afterCommand` for every module).
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:452 SandboxModule.afterCommand
    pub fn after_command(&self) {
        if let Some(mut sandbox_module) = self.sandbox_module.lock().take() {
            sandbox_module.after_command();
        }
    }
}

/// What the Bazel modules' `registerActionContexts` read from the command (see
/// [`bazel_per_build_registrations`]).
pub struct BazelActionContextInputs {
    /// `env.getSkyframeBuildView().getArtifactFactory()`.
    pub artifact_factory: Arc<blaze_actions::actions::artifact_factory::ArtifactFactory>,
    pub exec_root: Path,
    /// `runtime.getProductName()` (the output path is `<exec root>/<product name>-out`).
    pub product_name: String,
    /// `--embed_label`, `--workspace_status_command` (`BazelWorkspaceStatusModule`).
    pub embed_label: String,
    pub workspace_status_command: blaze_vfs::PathFragment,
    /// `env.getWorkspace()`.
    pub workspace: Path,
    /// `--experimental_sibling_repository_layout`.
    pub sibling_repository_layout: bool,
    /// The command's `TestSummaryOptions`, `None` when the command has none.
    pub test_summary_options: Option<Arc<TestSummaryOptions>>,
    /// `IncludeScanningModule`'s lifecycle manager of this build (its `executorInit`).
    pub include_scanner_lifecycle_manager:
        Arc<blaze_rules::includescanning::IncludeScannerLifecycleManager>,
}

/// The `registerActionContexts` of the Bazel modules whose contexts need the command's state:
/// BazelWorkspaceStatusModule, StandaloneModule, BazelRulesModule, BazelStrategyModule and
/// IncludeScanningModule (see [`PerBuildRegistration`]). Every command that constructs an
/// `ExecutionTool` (build, and cquery and aquery after analysis) registers this set.
// Java: com/google/devtools/build/lib/bazel/Bazel.java:41 Bazel.BAZEL_MODULES
pub fn bazel_per_build_registrations(
    inputs: BazelActionContextInputs,
) -> Vec<PerBuildRegistration> {
    let BazelActionContextInputs {
        artifact_factory,
        exec_root,
        product_name,
        embed_label,
        workspace_status_command,
        workspace,
        sibling_repository_layout,
        test_summary_options,
        include_scanner_lifecycle_manager,
    } = inputs;
    // Java: com/google/devtools/build/lib/analysis/BlazeDirectories.java:257 BlazeDirectories.getRelativeOutputPath
    let output_path = exec_root.get_relative_str(&format!("{product_name}-out"));
    let status_workspace = workspace.clone();
    let standalone_artifact_factory = artifact_factory.clone();
    let (cpp_options_type_id, cpp_options) =
        blaze_rules::cpp::cpp_include_extraction_context::cpp_execution_options_context(
            sibling_repository_layout,
        );
    vec![
        // Java: com/google/devtools/build/lib/bazel/BazelWorkspaceStatusModule.java:337 BazelWorkspaceStatusModule.registerActionContexts
        PerBuildRegistration::new(
            "BazelWorkspaceStatusModule",
            move |registry_builder, env| {
                use blaze_exec::analysis::actions::bazel_workspace_status_module as ws;
                let status: Arc<dyn ws::WorkspaceStatusActionContext> =
                    Arc::new(ws::BazelWorkspaceStatusActionContext::new(
                        ws::WorkspaceStatusOptions {
                            embed_label: embed_label.clone(),
                            workspace_status_command: workspace_status_command.clone(),
                        },
                        env.client_env.clone(),
                        status_workspace.clone(),
                    ));
                registry_builder.register(
                    workspace_status_context_type(),
                    RegisteredContext::new(Arc::new(status), "BazelWorkspaceStatusActionContext"),
                    &[],
                );
                Ok(())
            },
        ),
        // Java: com/google/devtools/build/lib/standalone/StandaloneModule.java:50 StandaloneModule.registerActionContexts
        // PORT: the BuildLanguageOptions seam CppCompileAction reads (blaze_rules
        // CppExecutionOptions) goes to the executor with this module's registration.
        PerBuildRegistration::new("StandaloneModule", move |registry_builder, env| {
            blaze_rules::cpp::cpp_include_extraction_context::register_standalone_cpp_contexts(
                registry_builder,
                standalone_artifact_factory.clone(),
            );
            blaze_buildtool::runtime::standalone_module::register_action_contexts(
                registry_builder,
                env,
                &workspace,
                test_summary_options.clone(),
            );
            Ok(())
        })
        .with_executor_context(cpp_options_type_id, cpp_options),
        // Java: com/google/devtools/build/lib/bazel/rules/BazelRulesModule.java:975 BazelRulesModule.registerActionContexts
        PerBuildRegistration::new("BazelRulesModule", |registry_builder, _env| {
            blaze_rules::executable_actions::register_bazel_rules_contexts(registry_builder);
            Ok(())
        }),
        // Java: com/google/devtools/build/lib/bazel/rules/BazelStrategyModule.java:49 BazelStrategyModule.registerActionContexts
        PerBuildRegistration::new("BazelStrategyModule", |registry_builder, _env| {
            use blaze_buildtool::runtime::standalone_module::{
                file_write_action_context_type, template_expansion_context_type,
            };
            use blaze_rules::cpp::cpp_include_extraction_context::{
                cpp_include_extraction_context_type, cpp_include_scanning_context_type,
            };
            registry_builder
                .restrict_to(cpp_include_extraction_context_type(), "")
                .restrict_to(cpp_include_scanning_context_type(), "")
                .restrict_to(file_write_action_context_type(), "")
                .restrict_to(template_expansion_context_type(), "")
                .restrict_to(
                    blaze_exec::exec::executor_setup::spawn_cache_context_type(),
                    "",
                );
            Ok(())
        }),
        // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:96 IncludeScanningModule.registerActionContexts
        PerBuildRegistration::new("IncludeScanningModule", move |registry_builder, _env| {
            blaze_rules::executable_actions::register_include_scanning_contexts(
                registry_builder,
                artifact_factory.clone(),
                exec_root.clone(),
                output_path.clone(),
                &include_scanner_lifecycle_manager,
            );
            Ok(())
        }),
    ]
}

/// Registers the `ExecutableAction` implementations of every crate that defines action classes
/// (Java: virtual dispatch on `Action.execute`). Idempotent.
pub fn register_executable_actions() {
    blaze_exec::analysis::actions::register();
    blaze_rules::executable_actions::register_executable_actions();
    blaze_analysis::test::test_runner_action_execution::register_executable_actions();
    blaze_analysis::actions::register_action_templates();
    // `ActionTemplateExpansionValue.key`'s factory: installed when the SkyframeExecutor is
    // created (skyframe_executor.rs), and again, idempotently, by
    // `blaze_sky_exec::register_execution_functions`.
}

/// `ExecutionTool.<init>` + `prepareForExecution` and the registration of the execution
/// SkyFunctions on `builder`.
// Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:151 ExecutionTool.<init>
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:760 SkyframeExecutor.skyFunctions
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1027 SkyframeExecutor.configureActionExecutor
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1978 SkyframeExecutor.prepareSkyframeActionExecutorForExecution
pub fn prepare_execution(
    builder: EvaluatorBuilder,
    setup: ExecutionSetup,
    services: &Arc<AnalysisServices>,
    reporter: Arc<dyn ExtendedEventHandler>,
) -> Result<(EvaluatorBuilder, ExecutionState), String> {
    register_executable_actions();
    let artifact_factory = services.artifact_factory.clone();
    let product_name = services.directories.product_name.clone();
    let ExecutionSetup {
        config,
        use_action_cache,
        explain,
        spawn_log_context,
        test_summary_options,
        embed_label,
        workspace_status_command,
        workspace,
        sibling_repository_layout,
        include_scanning_options,
        use_async_execution,
    } = setup;
    // IncludeScanningModule.executorInit: `lifecycleManager = new IncludeScannerLifecycleManager(
    // ...)`, added as an executor lifecycle listener (below, once the execution exists).
    // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:112 IncludeScanningModule.executorInit
    let include_scanner_lifecycle_manager = Arc::new(
        blaze_rules::includescanning::IncludeScannerLifecycleManager::new(
            artifact_factory.clone(),
            &include_scanning_options,
            use_async_execution,
            // `env.getOutputService().isLocalOnly()`: `LocalOutputService` exactly when the remote
            // module has no output checker (RemoteModuleContributions::output_checker).
            config.remote.output_checker.is_none(),
        ),
    );
    // The Bazel modules' registerActionContexts, run when the ExecutionTool is constructed
    // (ExecutionState::construct_execution_tool).
    let per_build_registrations = bazel_per_build_registrations(BazelActionContextInputs {
        artifact_factory: artifact_factory.clone(),
        exec_root: config.exec_root.clone(),
        product_name: product_name.clone(),
        embed_label,
        workspace_status_command,
        workspace,
        sibling_repository_layout,
        test_summary_options,
        include_scanner_lifecycle_manager: include_scanner_lifecycle_manager.clone(),
    });
    let mut prepared = create_execution(
        &config,
        reporter,
        spawn_log_context,
        per_build_registrations,
        ActionCacheOptions {
            use_action_cache,
            explain,
            artifact_factory: Some(artifact_factory.clone()),
            // ExecutionOptions --check_up_to_date / --check_tests_up_to_date.
            check_up_to_date: config
                .execution_options
                .as_ref()
                .is_some_and(|o| o.check_up_to_date),
            test_check_up_to_date: config
                .execution_options
                .as_ref()
                .is_some_and(|o| o.test_check_up_to_date),
            ..ActionCacheOptions::default()
        },
    )?;
    // builder.addExecutorLifecycleListener(lifecycleManager).
    // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:116 IncludeScanningModule.executorInit
    prepared.add_executor_lifecycle_listener(Arc::new(IncludeScannerLifecycleListener(
        include_scanner_lifecycle_manager,
    )));
    let seam = Arc::new(SkyframeAnalysisSeam::new(services.clone()));
    // The command's graph inconsistency receiver is set by the executor (skyframe_executor.rs
    // `get_graph_inconsistency_receiver_for_command`), for every command.
    let builder = blaze_sky_exec::register_execution_functions(
        builder,
        prepared.executor.clone(),
        seam.clone(),
        None,
    );
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:940 SkyframeExecutor.skyFunctions
    // (`SkyFunctions.ACTION_TEMPLATE_EXPANSION, new ActionTemplateExpansionFunction(actionKeyContext)`).
    let action_template_expansion = Arc::new(
        crate::action_template_expansion_function::ActionTemplateExpansionFunction {
            skyframe_action_executor: prepared.executor.clone(),
            seam: seam.clone(),
        },
    );
    let builder = builder.typed_function::<
        blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionKey,
        _,
    >(move |k, env| action_template_expansion.compute(k, env));
    // The sandbox module lives until afterCommand (see ExecutionState::after_command).
    let sandbox_module = std::mem::replace(
        &mut prepared.sandbox_module,
        blaze_exec::sandbox::sandbox_module::SandboxModule::new(),
    );
    Ok((
        builder,
        ExecutionState {
            sandbox_module: parking_lot::Mutex::new(Some(sandbox_module)),
            prepared,
            seam,
            config,
            relative_output_path: format!("{product_name}-out"),
        },
    ))
}

/// IncludeScanningModule's `IncludeScannerLifecycleManager` as the executor's lifecycle listener.
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:243 IncludeScanningModule.IncludeScannerLifecycleManager
struct IncludeScannerLifecycleListener(
    Arc<blaze_rules::includescanning::IncludeScannerLifecycleManager>,
);

impl blaze_buildtool::buildtool::execution_tool::ExecutorLifecycleListener
    for IncludeScannerLifecycleListener
{
    /// `Object.toString()`: the class name and the identity hash code (the stand-in derived from
    /// the object's address, as blaze_sky_loading's `debug_print` does).
    // Java (JDK): java/lang/Object.java Object.toString
    fn to_string_java(&self) -> String {
        blaze_util::java_class::object_to_string(
            "com.google.devtools.build.lib.includescanning.IncludeScanningModule$IncludeScannerLifecycleManager",
            blaze_util::java_class::identity_hash_code_of_address(Arc::as_ptr(&self.0) as usize),
        )
    }

    // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:279 IncludeScanningModule.IncludeScannerLifecycleManager.executionPhaseStarting
    fn execution_phase_starting(&self) {
        self.0.execution_phase_starting();
    }

    /// `executionPhaseEnding` (IncludeScanningModule.java:315; the marker is on
    /// `IncludeScannerLifecycleManager::execution_phase_ending`).
    fn execution_phase_ending(&self) {
        self.0.execution_phase_ending();
    }
}
