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
    ActionCacheOptions, ExecutionToolConfig, PreparedExecution, create_execution,
};
use blaze_events::ExtendedEventHandler;
use blaze_exec::exec::exec_command_environment::ExecCommandEnvironment;
use blaze_exec::exec::single_build_file_cache::SingleBuildFileCache;
use blaze_exec::exec::spawn_log_context::SpawnLogContext;
use blaze_sky_exec::skyframe_action_executor::ActionContexts;
use blaze_skyframe::EvaluatorBuilder;
use blaze_vfs::Path;

use crate::execution_seam::SkyframeAnalysisSeam;

/// Registers the action contexts the command's modules contribute (Java
/// `BlazeModule.registerActionContexts`); errors are `AbruptExitException` messages.
pub type RegisterContexts =
    Box<dyn Fn(&mut ActionContexts, &ExecCommandEnvironment) -> Result<(), String> + Send + Sync>;

/// What a command that executes actions hands the executor.
pub struct ExecutionSetup {
    pub config: ExecutionToolConfig,
    /// `--use_action_cache`.
    pub use_action_cache: bool,
    /// `--explain` is set.
    pub explain: bool,
    /// The `SpawnLogModule`'s context (`--execution_log_*_file`).
    pub spawn_log_context: Option<Arc<dyn SpawnLogContext>>,
    /// The command modules' contexts beyond the ones registered here (test strategy, ...).
    pub register_contexts: RegisterContexts,
    /// `--embed_label`, `--workspace_status_command` (`BazelWorkspaceStatusModule`).
    pub embed_label: String,
    pub workspace_status_command: blaze_vfs::PathFragment,
    /// The workspace (`BazelWorkspaceStatusModule` runs the status command there).
    pub workspace: Path,
    /// `--experimental_sibling_repository_layout`.
    pub sibling_repository_layout: bool,
    /// `--experimental_remote_include_extraction_size_threshold` (`IncludeScanningOptions`).
    pub remote_include_extraction_size_threshold: i32,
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
    /// [`PreparedExecution::construct_execution_tool`]); an `Err` is an `AbruptExitException`
    /// message.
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
            .construct_execution_tool(&self.config, sandbox_module)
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
    ) -> Result<(), blaze_exec::exec::spawn_strategy_registry::AbruptExitException> {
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
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:600 SkyframeExecutor.skyFunctions
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1027 SkyframeExecutor.configureActionExecutor
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1978 SkyframeExecutor.prepareSkyframeActionExecutorForExecution
pub fn prepare_execution(
    builder: EvaluatorBuilder,
    setup: ExecutionSetup,
    services: &Arc<AnalysisServices>,
    reporter: Arc<dyn ExtendedEventHandler>,
) -> Result<(EvaluatorBuilder, ExecutionState), String> {
    register_executable_actions();
    let workspace_name = services.directories.workspace_name.clone();
    let artifact_factory = services.artifact_factory.clone();
    let product_name = services.directories.product_name.clone();
    let ExecutionSetup {
        config,
        use_action_cache,
        explain,
        spawn_log_context,
        register_contexts,
        embed_label,
        workspace_status_command,
        workspace,
        sibling_repository_layout,
        remote_include_extraction_size_threshold,
    } = setup;
    let exec_root = config.exec_root.clone();
    let registration_artifact_factory = artifact_factory.clone();
    let registration_product_name = product_name.clone();
    // IncludeScanningModule.executorInit: `lifecycleManager = new IncludeScannerLifecycleManager(
    // ...)`, added as an executor lifecycle listener (below, once the execution exists).
    // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:112 IncludeScanningModule.executorInit
    let include_scanner_lifecycle_manager = Arc::new(
        blaze_rules::includescanning::IncludeScannerLifecycleManager::new(
            artifact_factory.clone(),
            remote_include_extraction_size_threshold,
            // `env.getOutputService().isLocalOnly()`: `LocalOutputService` exactly when the remote
            // module has no output checker (RemoteModuleContributions::output_checker).
            config.remote.output_checker.is_none(),
        ),
    );
    let registration_lifecycle_manager = include_scanner_lifecycle_manager.clone();
    // Runs when the ExecutionTool is constructed (ExecutionState::construct_execution_tool).
    let register = move |contexts: &mut ActionContexts,
                         env: &ExecCommandEnvironment|
          -> Result<(), String> {
        let artifact_factory = &registration_artifact_factory;
        // Java: the Bazel modules' registerActionContexts (BazelRulesModule / StandaloneModule
        // FileWriteStrategy, LocalTemplateExpansionStrategy, SymlinkTreeStrategy, ...).
        for (type_id, ctx) in
            blaze_exec::analysis::actions::default_action_contexts(&workspace_name)
        {
            contexts.register_raw(type_id, ctx);
        }
        // The Java names of those registrations (ExecutionTool's SpawnStrategyResolver and
        // SymlinkTreeStrategy, StandaloneModule's FileWriteStrategy and
        // LocalTemplateExpansionStrategy), for ModuleActionContextRegistry.logActionContexts.
        for (identifying_type, context) in [
            (
                "class com.google.devtools.build.lib.exec.SpawnStrategyResolver",
                "SpawnStrategyResolver",
            ),
            (
                "interface com.google.devtools.build.lib.analysis.actions.FileWriteActionContext",
                "FileWriteStrategy",
            ),
            (
                "interface com.google.devtools.build.lib.analysis.actions.TemplateExpansionContext",
                "LocalTemplateExpansionStrategy",
            ),
            (
                "interface com.google.devtools.build.lib.analysis.actions.SymlinkTreeActionContext",
                "SymlinkTreeStrategy",
            ),
        ] {
            contexts.note_java_registration(identifying_type, context);
        }
        // Java: com/google/devtools/build/lib/bazel/BazelWorkspaceStatusModule.java BazelWorkspaceStatusModule.registerActionContexts
        use blaze_exec::analysis::actions::bazel_workspace_status_module as ws;
        let status: Arc<dyn ws::WorkspaceStatusActionContext> =
            Arc::new(ws::BazelWorkspaceStatusActionContext::new(
                ws::WorkspaceStatusOptions {
                    embed_label: embed_label.clone(),
                    workspace_status_command: workspace_status_command.clone(),
                },
                env.client_env.clone(),
                workspace.clone(),
            ));
        let (type_id, ctx) = ws::workspace_status_context_entry(status);
        contexts.register_raw(type_id, ctx);
        contexts.note_java_registration(
            "interface com.google.devtools.build.lib.analysis.WorkspaceStatusAction$Context",
            "BazelWorkspaceStatusActionContext",
        );
        // Java: CppIncludeExtractionContext / CppIncludeScanningContext (BazelRulesModule).
        for (type_id, ctx) in blaze_rules::executable_actions::executable_action_contexts(
            artifact_factory.clone(),
            sibling_repository_layout,
            exec_root.clone(),
            // Java: com/google/devtools/build/lib/analysis/BlazeDirectories.java:257 BlazeDirectories.getRelativeOutputPath
            exec_root.get_relative_str(&format!("{registration_product_name}-out")),
            &registration_lifecycle_manager,
        ) {
            contexts.register_raw(type_id, ctx);
        }
        // IncludeScanningModule's CppIncludeExtractionContextImpl, SwigIncludeScanningContextImpl
        // and CppIncludeScanningContextImpl, BazelRulesModule's JavaCompileActionContext.
        // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:96 IncludeScanningModule.registerActionContexts
        for (identifying_type, context) in [
            (
                "interface com.google.devtools.build.lib.rules.cpp.CppIncludeExtractionContext",
                "CppIncludeExtractionContextImpl",
            ),
            (
                "interface com.google.devtools.build.lib.rules.cpp.SwigIncludeScanningContext",
                "SwigIncludeScanningContextImpl",
            ),
            (
                "interface com.google.devtools.build.lib.rules.cpp.CppIncludeScanningContext",
                "CppIncludeScanningContextImpl",
            ),
            (
                "class com.google.devtools.build.lib.rules.java.JavaCompileActionContext",
                "JavaCompileActionContext",
            ),
        ] {
            contexts.note_java_registration(identifying_type, context);
        }
        register_contexts(contexts, env)
    };
    let mut prepared = create_execution(
        &config,
        reporter,
        spawn_log_context,
        Box::new(register),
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
    // SequencedSkyframeExecutor.getGraphInconsistencyReceiverForCommand: a
    // RewindableGraphInconsistencyReceiver with --rewind_lost_inputs, else THROWING.
    // PORT: the executor answers `rewindingEnabled()` only when the remote module gave it a
    // lost-inputs policy; without one no input can be lost, so no inconsistency can arise from
    // rewinding and THROWING behaves the same.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:321 SequencedSkyframeExecutor.getGraphInconsistencyReceiverForCommand
    let builder = if prepared.executor.rewinding_enabled() {
        builder.graph_inconsistency_receiver(Arc::new(
            blaze_sky_exec::rewinding::rewindable_graph_inconsistency_receiver::RewindableGraphInconsistencyReceiver::new(),
        ))
    } else {
        builder
    };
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
}
