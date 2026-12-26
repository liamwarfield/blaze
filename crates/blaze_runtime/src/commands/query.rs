//! `blaze query`: `runtime/commands/QueryCommand.java` and the command part of
//! `runtime/commands/QueryEnvironmentBasedCommand.java`, over the command's `SkyframeExecutor`
//! (blaze_sky_top) and blaze_query's query implementation.

use std::io::Write;
use std::sync::Arc;

use blaze_build_config::build_options::BuildOptions;
use blaze_events::{Event, EventHandler, ExtendedEventHandler, OutputStream as EventsOutputStream};
use blaze_optdefs::command::keep_going_option::KeepGoingOption;
use blaze_optdefs::command::loading_phase_threads_option::LoadingPhaseThreadsOption;
use blaze_optdefs::command::query_options::QueryOptions;
use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
use blaze_query::query::output::output_formatter::OutputStream;
use blaze_sky_loading::package_manager::RepositoryMappingResolutionOrInterrupted;
use blaze_sky_top::skyframe_executor::{
    SkyframeExecutor, SkyframeExecutorCreationError, SkyframeExecutorInputs,
};

use crate::command::{BlazeCommand, BlazeCommandResult, CommandAnnotation};
use crate::command_environment::CommandEnvironment;
use crate::command_registry::QUERY_COMMAND;
use crate::exit_code::{DetailedExitCode, ExitCode};
use crate::options_result::OptionsParsingResult;

/// `queryRuntimeHelper.getOutputStreamForQueryOutput()`: the reporter's stdout as a writer.
pub(crate) struct ReporterStdout(pub Arc<dyn EventsOutputStream>);

impl Write for ReporterStdout {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// The query output stream of a command.
pub(crate) fn query_output_stream(env: &CommandEnvironment) -> OutputStream {
    Arc::new(parking_lot::Mutex::new(ReporterStdout(
        env.get_reporter_out_err().get_output_stream().clone(),
    )))
}

/// The reporter as the handler the executor and queries take.
pub(crate) fn reporter(env: &CommandEnvironment) -> Arc<dyn ExtendedEventHandler> {
    env.get_reporter().clone()
}

/// The steps of `SkyframeExecutor.preparePackageLoading` (which
/// `CommandEnvironment.syncPackageLoading` runs once per command) that do not belong to Blaze's
/// executor: the post of the command's package locator (`setPackageLocator`), and the reset of
/// the package progress receiver (`packageProgress.reset()`), whose state is process-wide in
/// Blaze.
///
/// PORT: the other resets of `preparePackageLoading` (`numPackagesSuccessfullyLoaded`,
/// `emittedEventState`, `bzlCompileCache`, the cycles reporter) are fields of Blaze's executor,
/// which is created per command, and the rest of `setPackageLocator` is the executor's sync
/// (blaze_sky_top `incremental.rs`). Call it where the command syncs package loading, before it
/// creates its executor.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1742 SkyframeExecutor.preparePackageLoading
pub(crate) fn prepare_package_loading(
    package_locator: Option<&blaze_sky_loading::pkgcache::PathPackageLocator>,
    ui_event_handler: Option<&Arc<blaze_events::ui::UiEventHandler>>,
) {
    // eventBus.post(pkgLocator), on the command's event bus (CommandEnvironment.java:300).
    // PORT: its one subscriber at the pin is UiEventHandler.packageLocatorCreated
    // (UiEventHandler.java:772), called directly, as the dispatcher does for
    // MainRepoMappingComputationStartingEvent.
    // PORT: the UI keeps the entries as path strings. Every entry of the command's locator
    // has a path: PathPackageLocator.create makes each with Root.fromPath
    // (PathPackageLocator.java:225; blaze_sky_loading pkgcache.rs). The virtual source root's
    // locator is dead at the pin (command_environment.rs), and its root is a path root too.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1759 SkyframeExecutor.setPackageLocator
    if let (Some(locator), Some(handler)) = (package_locator, ui_event_handler) {
        handler.package_locator_created(
            locator
                .get_path_entries()
                .iter()
                .map(|root| {
                    root.as_path()
                        .expect("a package path entry made by Root.fromPath")
                        .get_path_string()
                        .to_owned()
                })
                .collect(),
        );
    }
    blaze_sky_loading::package_progress_receiver::PACKAGE_PROGRESS.reset();
}

/// Creates the command's `SkyframeExecutor` (Java: `env.getSkyframeExecutor()` after
/// `syncPackageLoading`; for commands that analyze, with the request's build options as the
/// baseline configuration).
pub(crate) fn create_skyframe_executor(
    env: &CommandEnvironment,
    top_level_build_options: Option<BuildOptions>,
) -> Result<SkyframeExecutor, BlazeCommandResult> {
    create_skyframe_executor_with_options(env, env.get_options().clone(), top_level_build_options)
}

/// [`create_skyframe_executor`] for the commands that sync package loading themselves and catch
/// the exceptions of that sync with their own `catch` (query, canonicalize-flags, mod, and
/// `info`'s build-language item): an `AbruptExitException` is reported with the catch's prefix
/// ("Unknown error: " for query, canonicalize-flags and mod) and its detailed exit code, the
/// sync's `InterruptedException` ([`SkyframeExecutorCreationError::SyncInterrupted`]) as the
/// catch says. In Blaze the sync throws two such `AbruptExitException`s: Skyfocus's refusal of a
/// change outside the active directories ([`SkyframeExecutorCreationError::Skyfocus`]) and a
/// failed stat of a file a diff names ([`SkyframeExecutorCreationError::DiffStatFailed`]); the
/// other creation errors are those of Java's `beforeCommand`, which the dispatcher reports as
/// they are. For query and mod, `beforeCommand` refuses a focused graph first
/// (CommandEnvironment.java:972), so Skyfocus's refusal reaches the prefix through
/// canonicalize-flags only. `info`'s configuration supplier maps the same errors with
/// [`creation_error_detailed_exit_code`].
// Java: com/google/devtools/build/lib/runtime/commands/QueryEnvironmentBasedCommand.java:123 QueryEnvironmentBasedCommand.execInternal
// Java: com/google/devtools/build/lib/runtime/commands/CanonicalizeCommand.java:181 CanonicalizeCommand.exec
// Java: com/google/devtools/build/lib/bazel/commands/ModCommand.java:330 ModCommand.execInternal
pub(crate) fn create_skyframe_executor_for_own_sync(
    env: &CommandEnvironment,
    catch: &SyncCatch,
) -> Result<SkyframeExecutor, BlazeCommandResult> {
    create_skyframe_executor_internal(
        env,
        env.get_options().clone(),
        None,
        None,
        reporter(env),
        Default::default(),
        catch,
    )
}

/// How a command catches the exceptions of the `syncPackageLoading` it runs: the prefix of the
/// error event of an `AbruptExitException`, and what its `InterruptedException` gives. In Blaze
/// that exception comes from the evaluation that applies the pending invalidations, where Bazel
/// creates it with no message (AbstractQueueVisitor.java:589; the interrupts of the waits before
/// it are caught at :276, :617 and :637 and only mark the visitor).
pub(crate) struct SyncCatch {
    /// Put before the message of the sync's `AbruptExitException` in its error event.
    abrupt_exit_prefix: &'static str,
    /// The message of the `Interrupted` detailed exit code, and of the error event if there is
    /// one.
    interrupted_message: &'static str,
    /// Whether the interrupt is reported as an error event.
    interrupted_event: bool,
    /// Whether the catch sets the thread's interrupt again (`Thread.currentThread().interrupt()`)
    /// before it reports.
    reinterrupt: bool,
}

/// The dispatcher's catch, for the commands that analyze (BlazeCommandDispatcher.java:651-660):
/// the interrupt is set again, then reported. The default of every creation that is not one of
/// the commands below.
/// PORT: the commands that create their executor again in `exec` (fetch, vendor, and the
/// commands that re-parse their options) sync there a second time, where Java syncs once; an
/// interrupt in that second sync gets this catch.
pub(crate) const DISPATCHER_SYNC_CATCH: SyncCatch = SyncCatch {
    abrupt_exit_prefix: "",
    interrupted_message: "command interrupted while syncing package loading",
    interrupted_event: true,
    reinterrupt: true,
};

/// QueryEnvironmentBasedCommand.java:120-124 (`reportAndCreateInterruptResult`, :287-291).
pub(crate) const QUERY_SYNC_CATCH: SyncCatch = SyncCatch {
    abrupt_exit_prefix: "Unknown error: ",
    interrupted_message: "query interrupted",
    interrupted_event: true,
    reinterrupt: false,
};

/// CanonicalizeCommand.java:175-182 (`handleInterruptedException`, :267-271).
pub(crate) const CANONICALIZE_SYNC_CATCH: SyncCatch = SyncCatch {
    abrupt_exit_prefix: "Unknown error: ",
    interrupted_message: "canonicalization interrupted",
    interrupted_event: true,
    reinterrupt: false,
};

/// ModCommand.java:324-331: "mod command interrupted: " followed by the exception's message,
/// null for the exception of AbstractQueueVisitor.java:589 (see [`SyncCatch`]).
/// PORT: an interrupt that Java's sync takes in a JDK wait (the futures of
/// FileSystemValueCheckerInferringAncestors.java:207) carries the JDK's exception and message;
/// that point of the sync is not interruptible in Blaze.
pub(crate) const MOD_SYNC_CATCH: SyncCatch = SyncCatch {
    abrupt_exit_prefix: "Unknown error: ",
    interrupted_message: "mod command interrupted: null",
    interrupted_event: true,
    reinterrupt: false,
};

/// `info`'s `exec` around `ensureSyncPackageLoading` for an item that needs it
/// (InfoCommand.java:226, :257): its `InterruptedException` gives "info interrupted" with no
/// event (:274-276).
/// PORT: Java's `exec` returns the code of the sync's `AbruptExitException` with no event
/// (:265-266); here it is reported as an error event, as for the other commands.
pub(crate) const INFO_SYNC_CATCH: SyncCatch = SyncCatch {
    abrupt_exit_prefix: "",
    interrupted_message: "info interrupted",
    interrupted_event: false,
    reinterrupt: false,
};

/// `BlazeRuntime.afterCommand` for the command's executor, run when dropped (so on every exit
/// path of the command, unwinding included): first `SkyframeExecutor.notifyCommandComplete`,
/// whose `SkyframeGraphStatsEvent` goes to the command's MetricsCollector (before the
/// CommandPrecompleteEvent at which it builds the BuildMetricsEvent), then the modules'
/// `afterCommand` hooks that read the command's evaluator (`BazelLockFileModule.afterCommand`).
/// Bind it right after creating the command's executor.
///
/// PORT: Java's executor lives with the server and is notified from the dispatcher's
/// `afterCommand`; a Blaze executor is per command and ends here. The event is posted once per
/// command: the dispatcher skips the kept graph's post when this guard posted
/// ([`CommandEnvironment::graph_stats_posted`]).
// Java: com/google/devtools/build/lib/runtime/BlazeRuntime.java:760 BlazeRuntime.afterCommand
pub(crate) struct AfterCommand<'a> {
    executor: &'a SkyframeExecutor,
    metrics: Option<Arc<crate::commands::bep::MetricsCommandSupport>>,
    graph_stats_posted: Arc<std::sync::atomic::AtomicBool>,
}

impl<'a> AfterCommand<'a> {
    pub(crate) fn new(env: &CommandEnvironment, executor: &'a SkyframeExecutor) -> Self {
        Self::with_parts(
            executor,
            env.get_metrics().cloned(),
            env.graph_stats_posted().clone(),
        )
    }

    /// [`AfterCommand::new`] with the command's MetricsCollector and posted flag given.
    pub(crate) fn with_parts(
        executor: &'a SkyframeExecutor,
        metrics: Option<Arc<crate::commands::bep::MetricsCommandSupport>>,
        graph_stats_posted: Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        AfterCommand {
            executor,
            metrics,
            graph_stats_posted,
        }
    }
}

/// Whether the runtime has the `BazelLockFileModule` (its `afterCommand` writes the lockfiles).
pub(crate) fn lockfile_module_installed(env: &CommandEnvironment) -> bool {
    env.get_runtime()
        .get_blaze_modules()
        .iter()
        .any(|m| m.name() == "BazelLockFileModule")
}

impl Drop for AfterCommand<'_> {
    fn drop(&mut self) {
        // workspace.getSkyframeExecutor().notifyCommandComplete(env.getReporter())
        let graph_stats = self.executor.notify_command_complete();
        // Once per command (a command with a second executor, `info`, posts its first).
        if !self
            .graph_stats_posted
            .swap(true, std::sync::atomic::Ordering::SeqCst)
            && let Some(metrics) = &self.metrics
        {
            metrics.skyframe_graph_stats(&graph_stats);
            metrics.record_skyframe_stats(self.executor.get_evaluator());
        }
        // for (BlazeModule module : blazeModules) module.afterCommand(): the hooks that read the
        // command's evaluator.
        self.executor.after_command();
    }
}

/// [`create_skyframe_executor`] over the given (re-parsed) command options.
pub(crate) fn create_skyframe_executor_with_options(
    env: &CommandEnvironment,
    options: Arc<OptionsParsingResult>,
    top_level_build_options: Option<BuildOptions>,
) -> Result<SkyframeExecutor, BlazeCommandResult> {
    create_skyframe_executor_with_execution(env, options, top_level_build_options, None)
}

/// [`create_skyframe_executor_with_options`] for a command that executes actions.
pub(crate) fn create_skyframe_executor_with_execution(
    env: &CommandEnvironment,
    options: Arc<OptionsParsingResult>,
    top_level_build_options: Option<BuildOptions>,
    execution: Option<blaze_sky_top::execution_phase::ExecutionSetup>,
) -> Result<SkyframeExecutor, BlazeCommandResult> {
    create_skyframe_executor_reporting_to(
        env,
        options,
        top_level_build_options,
        execution,
        reporter(env),
    )
}

/// [`create_skyframe_executor_with_execution`] whose evaluations report to `event_handler`
/// (creation errors still go to the command's reporter).
pub(crate) fn create_skyframe_executor_reporting_to(
    env: &CommandEnvironment,
    options: Arc<OptionsParsingResult>,
    top_level_build_options: Option<BuildOptions>,
    execution: Option<blaze_sky_top::execution_phase::ExecutionSetup>,
    event_handler: Arc<dyn ExtendedEventHandler>,
) -> Result<SkyframeExecutor, BlazeCommandResult> {
    create_skyframe_executor_internal(
        env,
        options,
        top_level_build_options,
        execution,
        event_handler,
        Default::default(),
        &DISPATCHER_SYNC_CATCH,
    )
}

/// [`create_skyframe_executor_with_execution`] with the repository precomputed values a command
/// injects before its build (`fetch --force` with target patterns).
pub(crate) fn create_skyframe_executor_with_execution_and_repo_precomputed(
    env: &CommandEnvironment,
    options: Arc<OptionsParsingResult>,
    top_level_build_options: Option<BuildOptions>,
    execution: Option<blaze_sky_top::execution_phase::ExecutionSetup>,
    repo_precomputed: blaze_repo_rules::registration::RepoPrecomputedValues,
) -> Result<SkyframeExecutor, BlazeCommandResult> {
    create_skyframe_executor_internal(
        env,
        options,
        top_level_build_options,
        execution,
        reporter(env),
        repo_precomputed,
        &DISPATCHER_SYNC_CATCH,
    )
}

/// [`create_skyframe_executor`] with the repository precomputed values a command injects
/// (Java `env.getSkyframeExecutor().injectExtraPrecomputedValues`, e.g. `fetch --force`).
pub(crate) fn create_skyframe_executor_with_repo_precomputed(
    env: &CommandEnvironment,
    repo_precomputed: blaze_repo_rules::registration::RepoPrecomputedValues,
) -> Result<SkyframeExecutor, BlazeCommandResult> {
    create_skyframe_executor_internal(
        env,
        env.get_options().clone(),
        None,
        None,
        reporter(env),
        repo_precomputed,
        &DISPATCHER_SYNC_CATCH,
    )
}

/// This command's part in the server's kept graph (Java: the arguments of
/// `SkyframeExecutor.decideKeepIncrementalState` and `sync`).
pub(crate) fn incremental_command(
    env: &CommandEnvironment,
    options: &OptionsParsingResult,
) -> blaze_sky_top::incremental::IncrementalCommand {
    let common_options = options
        .get_options::<blaze_optdefs::command::common_command_options::CommonCommandOptions>()
        .expect("CommonCommandOptions");
    blaze_sky_top::incremental::IncrementalCommand {
        state: env.get_blaze_workspace().get_incremental_state().clone(),
        command_id: env.get_command_id().to_owned(),
        command_token: env.incremental_command_token(),
        tsgm: env.get_timestamp_granularity_monitor().clone(),
        batch: env
            .get_runtime()
            .get_startup_options_provider()
            .get_options::<blaze_optdefs::command::blaze_server_startup_options::BlazeServerStartupOptions>()
            .is_some_and(|o| o.batch),
        track_incremental_state: common_options.track_incremental_state,
        discard_analysis_cache: options
            .get_options::<blaze_optdefs::command::analysis_options::AnalysisOptions>()
            .is_some_and(|o| o.discard_analysis_cache),
        keep_state_after_build: common_options.keep_state_after_build,
    }
}

/// Builds the command's SkyframeExecutor from the workspace's and the command's inputs.
///
/// PORT: built per command (decision D6), not once per workspace (WorkspaceBuilder.java:105-122).
/// Of the factory's twelve settings two are not passed: setSkyKeyStateReceiver (Bazel passes
/// NULL_INSTANCE, a profiling hook) and setBugReporter (the executor has no such input; the
/// runtime's bug reporter goes to the action executor, commands/build.rs:629). setActionKeyContext:
/// the executor makes a fresh ActionKeyContext today, not the runtime-wide one
/// (WorkspaceBuilder.java:122).
// Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorFactory.java:33 SequencedSkyframeExecutorFactory.create
fn create_skyframe_executor_internal(
    env: &CommandEnvironment,
    options: Arc<OptionsParsingResult>,
    top_level_build_options: Option<BuildOptions>,
    execution: Option<blaze_sky_top::execution_phase::ExecutionSetup>,
    event_handler: Arc<dyn ExtendedEventHandler>,
    repo_precomputed: blaze_repo_rules::registration::RepoPrecomputedValues,
    catch: &SyncCatch,
) -> Result<SkyframeExecutor, BlazeCommandResult> {
    let keep_going = options
        .get_options::<KeepGoingOption>()
        .map(|o| o.keep_going)
        .unwrap_or(false);
    let directories = env.get_directories();
    let incremental = incremental_command(env, &options);
    let inputs = SkyframeExecutorInputs {
        // runtime.getBugReporter(), which WorkspaceBuilder hands the executor factory
        // (WorkspaceBuilder.java:132).
        bug_reporter: env.get_runtime().get_bug_reporter(),
        workspace: env
            .get_workspace()
            .cloned()
            .expect("the command runs in a workspace"),
        working_directory: env.get_working_directory().clone(),
        output_base: env.get_output_base().clone(),
        install_base: directories.get_install_base().clone(),
        exec_root_base: directories.get_exec_root_base().clone(),
        product_name: env.get_runtime().get_product_name().to_owned(),
        workspace_name: env.get_workspace_name().to_owned(),
        options,
        reporter: event_handler,
        client_env: env.get_client_env().clone(),
        repo_env: env.get_repo_env().clone(),
        nonstrict_repo_env: env.get_nonstrict_repo_env().clone(),
        repo_precomputed,
        execution,
        keep_going,
        top_level_build_options,
        incremental: Some(incremental),
        syscall_cache: None,
        // CommandEnvironment.setMergedAnalysisAndExecution: the supplier the executor's sync reads.
        // Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:580 CommandEnvironment.setMergedAnalysisAndExecution
        merged_skyframe_analysis_execution: env
            .with_merged_analysis_and_execution_source_of_truth(),
        // Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:851 CommandEnvironment.syncPackageLoading
        package_locator: env.get_package_locator().cloned(),
    };
    // The server's output user root, under which the default repository cache lives
    // (BazelRepositoryModule.java:322-330); the ModuleFileFunction's built-in modules, from
    // BazelRepositoryModule.workspaceInit; the runtime's rule class provider (Java: the server's
    // executor is built with it, BlazeRuntime.java:1728).
    let created = SkyframeExecutor::create_with_rule_class_providers(
        inputs,
        Some(
            env.get_directories()
                .get_server_directories()
                .get_output_user_root(),
        ),
        env.get_blaze_workspace()
            .get_module_file_function_builtin_modules()
            .cloned(),
        None,
        Some(env.get_runtime().get_rule_class_provider()),
    );
    if let Ok(skyframe_executor) = &created {
        skyframe_executor.set_lockfile_module_installed(lockfile_module_installed(env));
        // The workspace's WorkspaceStatusAction.Factory (WorkspaceBuilder
        // .setWorkspaceStatusActionFactory), which the server's executor holds.
        if let (Some(factory), Some(services)) = (
            env.get_blaze_workspace()
                .get_workspace_status_action_factory(),
            skyframe_executor.get_analysis_services(),
        ) {
            let _ = services
                .workspace_status_action_factory
                .set(factory.clone());
        }
        // The command thread's interrupt reaches the evaluations of this executor (Java: the
        // thread that calls `evaluate` is interrupted).
        crate::interrupt::register_interrupt_flag(
            &skyframe_executor.get_evaluator().interrupt_flag(),
        );
        // The graph and the resource manager the profiler's collectors read
        // (CollectLocalResourceUsage: `getInMemoryGraph()`, `env.getLocalResourceManager()`).
        crate::collect_local_resource_usage::set_skyframe_graph(Some(
            skyframe_executor.get_evaluator().in_memory_graph_handle(),
        ));
        if let Some(execution) = skyframe_executor.get_execution() {
            crate::collect_local_resource_usage::set_command_resource_manager(Some(
                execution.prepared.resource_manager.clone(),
            ));
        }
    }
    created.map_err(|e| {
        // The InterruptedException of syncPackageLoading, caught by the command that synced
        // (see SyncCatch).
        if let SkyframeExecutorCreationError::SyncInterrupted = e {
            if catch.reinterrupt {
                blaze_util::thread_interrupt::interrupt_current();
            }
            if catch.interrupted_event {
                env.get_reporter()
                    .handle(&Event::error(catch.interrupted_message));
            }
            return BlazeCommandResult::detailed_exit_code(
                crate::dispatcher::interrupted_detailed_exit_code(catch.interrupted_message),
            );
        }
        // The AbruptExitExceptions of syncPackageLoading, prefixed by the commands that catch
        // them themselves (see create_skyframe_executor_for_own_sync).
        let reported = match &e {
            SkyframeExecutorCreationError::Skyfocus(_)
            | SkyframeExecutorCreationError::DiffStatFailed(_) => {
                format!("{}{e}", catch.abrupt_exit_prefix)
            }
            _ => e.to_string(),
        };
        env.get_reporter().handle(&Event::error(reported));
        BlazeCommandResult::detailed_exit_code(creation_error_detailed_exit_code(&e))
    })
}

/// The detailed exit code of a [`SkyframeExecutorCreationError`]: for the failures of Java's
/// `beforeCommand` that Blaze meets when it creates the executor, the code the dispatcher
/// returns; for the exceptions of the sync, the commands' own. Used by
/// [`create_skyframe_executor_internal`] and by `info`'s configuration supplier.
pub(crate) fn creation_error_detailed_exit_code(
    e: &SkyframeExecutorCreationError,
) -> DetailedExitCode {
    let failure_detail = match e {
        SkyframeExecutorCreationError::Bzlmod { message, code } => FailureDetail {
            message: message.clone(),
            category: Some(Category::ExternalRepository(
                failure_details::ExternalRepository {
                    code: failure_details::external_repository::Code::from_str_name(code).unwrap_or(
                        failure_details::external_repository::Code::ExternalRepositoryUnknown,
                    ) as i32,
                },
            )),
        },
        // BuildTool.processRequest's `catch (InterruptedException e)`: "build interrupted",
        // InterruptedFailureDetails.detailedExitCode(message) (the error event is the
        // reporter's line above).
        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:943 BuildTool.processRequest
        SkyframeExecutorCreationError::Interrupted => FailureDetail {
            message: "build interrupted".to_string(),
            category: Some(Category::Interrupted(failure_details::Interrupted {
                code: failure_details::interrupted::Code::Interrupted as i32,
            })),
        },
        // The dispatcher's catch of syncPackageLoading's InterruptedException
        // (BlazeCommandDispatcher.java:651-656): its message,
        // InterruptedFailureDetails.detailedExitCode(message). Not reached from
        // create_skyframe_executor_internal or info's configuration supplier, which catch the
        // variant themselves; kept so that the mapping stays total.
        SkyframeExecutorCreationError::SyncInterrupted => FailureDetail {
            message: "command interrupted while syncing package loading".to_string(),
            category: Some(Category::Interrupted(failure_details::Interrupted {
                code: failure_details::interrupted::Code::Interrupted as i32,
            })),
        },
        SkyframeExecutorCreationError::InvalidConfiguration(e) => {
            let detailed = blaze_sky_top::build_tool::invalid_configuration_detailed_exit_code(e);
            return to_runtime_detailed_exit_code(detailed);
        }
        // Java: ExecutionTool's AbruptExitExceptions (action cache, strategies).
        SkyframeExecutorCreationError::Execution(message) => execution_tool_failure_detail(message),
        // The AbruptExitException of FileSystemValueCheckerInferringAncestors.java:216-233.
        SkyframeExecutorCreationError::DiffStatFailed(detailed) => detailed
            .get_failure_detail()
            .cloned()
            .expect("the DetailedExitCode of an AbruptExitException has a FailureDetail"),
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4217 SkyframeExecutor.handleSkyfocusVerificationSet
        SkyframeExecutorCreationError::Skyfocus(message) => FailureDetail {
            message: message.clone(),
            category: Some(Category::Skyfocus(failure_details::Skyfocus {
                code: failure_details::skyfocus::Code::NonActiveDirectoriesChange as i32,
            })),
        },
        // Java: BazelRepositoryModule.beforeCommand / BzlmodConfig errors (caches, overrides).
        SkyframeExecutorCreationError::ExternalRepos(message) => {
            return DetailedExitCode::of_exit_code(
                ExitCode::LOCAL_ENVIRONMENTAL_ERROR,
                FailureDetail {
                    message: message.clone(),
                    category: Some(Category::ExternalRepository(
                        failure_details::ExternalRepository {
                            code: failure_details::external_repository::Code::ExternalRepositoryUnknown
                                as i32,
                        },
                    )),
                },
            );
        }
    };
    DetailedExitCode::of(failure_detail)
}

/// A query-engine `DetailedExitCode` as the runtime's.
pub(crate) fn to_runtime_detailed_exit_code(
    detailed_exit_code: blaze_query_engine::DetailedExitCode,
) -> DetailedExitCode {
    match detailed_exit_code.get_failure_detail() {
        None if detailed_exit_code.is_success() => DetailedExitCode::success(),
        None => panic!(
            "IllegalStateException: exit code {} without FailureDetail",
            detailed_exit_code.get_exit_code()
        ),
        Some(failure_detail) => DetailedExitCode::of_exit_code(
            detailed_exit_code.get_exit_code_value(),
            failure_detail.clone(),
        ),
    }
}

/// Command line wrapper for executing a query with blaze.
// Java: com/google/devtools/build/lib/runtime/commands/QueryCommand.java:73 QueryCommand
pub struct QueryCommand;

impl BlazeCommand for QueryCommand {
    fn annotation(&self) -> &'static CommandAnnotation {
        &QUERY_COMMAND
    }

    // Java: com/google/devtools/build/lib/runtime/commands/QueryEnvironmentBasedCommand.java:80 QueryEnvironmentBasedCommand.exec
    fn exec(
        &self,
        env: &mut CommandEnvironment,
        options: &OptionsParsingResult,
    ) -> BlazeCommandResult {
        crate::commands::bep::exec_with_no_build_events(env, |env| self.exec_internal(env, options))
    }
}

impl QueryCommand {
    // Java: com/google/devtools/build/lib/runtime/commands/QueryEnvironmentBasedCommand.java:96 QueryEnvironmentBasedCommand.execInternal
    fn exec_internal(
        &self,
        env: &mut CommandEnvironment,
        options: &OptionsParsingResult,
    ) -> BlazeCommandResult {
        // env.syncPackageLoading(options)
        // Java: com/google/devtools/build/lib/runtime/commands/QueryEnvironmentBasedCommand.java:111 QueryEnvironmentBasedCommand.execInternal
        prepare_package_loading(env.get_package_locator(), env.get_ui_event_handler());
        let skyframe_executor = match create_skyframe_executor_for_own_sync(env, &QUERY_SYNC_CATCH)
        {
            Ok(e) => e,
            Err(result) => return result,
        };
        let _after_command = AfterCommand::new(env, &skyframe_executor);
        let reporter = reporter(env);
        let query_options: QueryOptions = options.get_options().expect("QueryOptions");
        let keep_going = options
            .get_options::<KeepGoingOption>()
            .expect("KeepGoingOption")
            .keep_going;
        let loading_phase_threads = options
            .get_options::<LoadingPhaseThreadsOption>()
            .expect("LoadingPhaseThreadsOption")
            .threads;
        // PORT: syncPackageLoading happens when the executor is created; PackageProgressReceiver
        // and LoadingPhaseStartedEvent belong to the UI.

        // env.getSkyframeExecutor().getMainRepoMapping(keepGoing, threads, reporter)
        let main_repo_mapping = match skyframe_executor.get_main_repo_mapping(
            keep_going,
            loading_phase_threads.max(1) as usize,
            reporter.clone(),
        ) {
            Ok(mapping) => mapping,
            Err(RepositoryMappingResolutionOrInterrupted::Resolution(e)) => {
                env.get_reporter().handle(&Event::error(e.to_string()));
                return BlazeCommandResult::detailed_exit_code(to_runtime_detailed_exit_code(
                    blaze_query::compat::failure_details::from_packages(&e.detailed_exit_code),
                ));
            }
            Err(RepositoryMappingResolutionOrInterrupted::Interrupted) => {
                let message = "query interrupted";
                env.get_reporter().handle(&Event::error(message));
                return BlazeCommandResult::detailed_exit_code(DetailedExitCode::of_exit_code(
                    ExitCode::INTERRUPTED,
                    FailureDetail {
                        message: message.to_owned(),
                        category: Some(Category::Interrupted(failure_details::Interrupted {
                            code: failure_details::interrupted::Code::Interrupted as i32,
                        })),
                    },
                ));
            }
        };

        // env.getRuntime().getQueryRuntimeHelperFactory().create(env, queryOptions)
        // Java: com/google/devtools/build/lib/runtime/commands/QueryEnvironmentBasedCommand.java:169 QueryEnvironmentBasedCommand.execInternal
        let query_output = match blaze_query::query::output::query_runtime_helper::create(
            &query_output_stream(env),
            env.get_working_directory(),
            &query_options.output_file,
        ) {
            Ok(output) => output,
            Err(e) => {
                env.get_reporter().handle(&Event::error(e.get_message()));
                return BlazeCommandResult::detailed_exit_code(DetailedExitCode::of(
                    e.get_failure_detail(),
                ));
            }
        };
        let query_env = blaze_cquery::commands::query_adapters::query_command_environment(
            &skyframe_executor,
            reporter,
            query_output,
            env.get_relative_working_directory().clone(),
            env.get_working_directory().clone(),
            env.get_runtime().get_product_name().to_owned(),
            main_repo_mapping,
            // SkyQueryEnvironment.DEFAULT_THREAD_COUNT
            crate::local_resources::available_processors(),
        );
        let residue = options.get_residue();
        let detailed_exit_code = blaze_query::commands::query_command::exec_internal(
            &query_env,
            &query_options,
            keep_going,
            loading_phase_threads,
            &residue,
        );
        let _ = env.get_reporter_out_err().get_output_stream().flush();
        BlazeCommandResult::detailed_exit_code(to_runtime_detailed_exit_code(detailed_exit_code))
    }
}

/// The `FailureDetail` of an `AbruptExitException` of `ExecutionTool` (its constructor and
/// `prepareForExecution`: action cache, execroot, action output directory), from its message.
// Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:1015 ExecutionTool.createExitException
pub(crate) fn execution_tool_failure_detail(message: &str) -> FailureDetail {
    if message.starts_with("Couldn't create action cache: ") {
        return FailureDetail {
            message: message.to_owned(),
            category: Some(Category::ActionCache(failure_details::ActionCache {
                code: failure_details::action_cache::Code::InitializationFailure as i32,
            })),
        };
    }
    // ExecutionTool.createExitException(messagePrefix, detailedCode, e): the prefixes of
    // ExecutionTool.<init> and createActionLogDirectory.
    use failure_details::execution::Code;
    let code = if message.starts_with("Execroot creation failed: ") {
        Code::ExecrootCreationFailure
    } else if message.starts_with("Couldn't delete action output directory: ") {
        Code::TempActionOutputDirectoryDeletionFailure
    } else if message.starts_with("Couldn't create action output directory: ") {
        Code::TempActionOutputDirectoryCreationFailure
    } else {
        Code::ExecutionUnknown
    };
    FailureDetail {
        message: message.to_owned(),
        category: Some(Category::Execution(failure_details::Execution {
            code: code as i32,
        })),
    }
}

#[cfg(test)]
mod creation_error_tests {
    use super::*;

    fn category(e: SkyframeExecutorCreationError) -> (i32, Option<Category>) {
        let detailed = creation_error_detailed_exit_code(&e);
        (
            detailed.get_exit_code().get_numeric_exit_code(),
            detailed
                .get_failure_detail()
                .expect("a failure detail")
                .category
                .clone(),
        )
    }

    /// A repository setup failure with a code keeps it (ExternalRepository, as the dispatcher
    /// returns BazelRepositoryModule.beforeCommand's AbruptExitException).
    #[test]
    fn blaze_only_bzlmod_creation_error_keeps_its_external_repository_code() {
        let (_, c) = category(SkyframeExecutorCreationError::Bzlmod {
            message: "m".to_string(),
            code: "BAD_DOWNLOADER_CONFIG",
        });
        assert_eq!(
            c,
            Some(Category::ExternalRepository(
                failure_details::ExternalRepository {
                    code: failure_details::external_repository::Code::BadDownloaderConfig as i32,
                }
            ))
        );
    }

    /// A repository setup failure without a code exits with LOCAL_ENVIRONMENTAL_ERROR (36).
    #[test]
    fn blaze_only_external_repos_creation_error_is_a_local_environmental_error() {
        let (exit, c) = category(SkyframeExecutorCreationError::ExternalRepos(
            "m".to_string(),
        ));
        assert_eq!(exit, 36);
        assert!(matches!(c, Some(Category::ExternalRepository(_))), "{c:?}");
    }

    /// An interrupted creation is BuildTool's "build interrupted" (BuildTool.java:943).
    #[test]
    fn blaze_only_interrupted_creation_error_is_interrupted() {
        let detailed =
            creation_error_detailed_exit_code(&SkyframeExecutorCreationError::Interrupted);
        let failure_detail = detailed.get_failure_detail().expect("a failure detail");
        assert_eq!(failure_detail.message, "build interrupted");
        assert!(
            matches!(failure_detail.category, Some(Category::Interrupted(_))),
            "{failure_detail:?}"
        );
    }

    /// Skyfocus's refusal keeps NON_ACTIVE_DIRECTORIES_CHANGE (SkyframeExecutor.java:4217).
    #[test]
    fn blaze_only_skyfocus_creation_error_keeps_its_code() {
        let (_, c) = category(SkyframeExecutorCreationError::Skyfocus("m".to_string()));
        assert_eq!(
            c,
            Some(Category::Skyfocus(failure_details::Skyfocus {
                code: failure_details::skyfocus::Code::NonActiveDirectoriesChange as i32,
            }))
        );
    }
}
