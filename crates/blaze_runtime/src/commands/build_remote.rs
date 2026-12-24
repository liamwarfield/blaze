//! The `RemoteModule` hooks of `blaze build` / `blaze test` (`beforeCommand`,
//! `registerSpawnStrategies` / `registerActionContexts` / `executorInit`, `afterAnalysis` /
//! `afterTopLevelTargetAnalysis`, the `RemoteExecutionService` subscriptions to
//! `BuildCompleteEvent` / `BuildInterruptedEvent`, and `afterCommand`), on top of
//! `blaze_remote::remote_module`.
//!
//! PORT: Java's `BlazeCommandDispatcher` / `BlazeRuntime` call the module hooks for every
//! command; Blaze runs `beforeCommand` from the dispatcher for every command
//! ([`dispatcher_before_command`]) and the other hooks from the build command
//! (`crate::commands::build`), which takes the module over; the commands that do not build get
//! `beforeCommand` / `afterCommand` only (the commands other than build/test that execute
//! actions refuse the remote options loudly in `crate::unported_options`). A command without
//! any remote option keeps the placeholder provider of `blaze_exec::exec::executor_setup`.

use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configuredtargets::extra_action_artifacts_provider::ExtraActionArtifactsProvider;
use blaze_analysis::providers::file_provider::FilesToRunProvider;
use blaze_analysis::providers::output_group_info::HIDDEN_TOP_LEVEL;
use blaze_analysis::test::test_provider::{TestOutput, TestProvider};
use blaze_bep::buildeventstream::{BuildEventArtifactUploader, LocalFilesArtifactUploader};
use blaze_bep::runtime::{
    BuildEventArtifactUploaderFactory, BuildEventArtifactUploaderFactoryMap,
    BuildEventArtifactUploaderFactoryMapBuilder,
};
use blaze_events::{Event, EventHandler, ExtendedEventHandler, JavaClock};
use blaze_exec::actions::action_adapters::artifact_input;
use blaze_exec::actions::spawn_strategy::SpawnStrategy;
use blaze_exec::actions::{ActionInputRef, BasicActionInput};
use blaze_exec::exec::action_execution_context::ActionInputPrefetcher;
use blaze_exec::exec::executor_setup::RemoteModuleContributions;
use blaze_exec::exec::spawn_strategy_registry::AbruptExitException;
use blaze_optdefs::command::build_language_options::BuildLanguageOptions;
use blaze_optdefs::command::build_request_options::BuildRequestOptions;
use blaze_optdefs::command::execution_options::ExecutionOptions;
use blaze_optdefs::misc::auth_and_tls_options::AuthAndTLSOptions;
use blaze_optdefs::misc::remote_options::RemoteOptions;
use blaze_remote::hooks::RemoteHooks;
use blaze_remote::remote_module::{RemoteModule, RemoteModuleEnvironment};
use blaze_remote::remote_output_checker::{
    AnalysisResultView, RunfilesView, TargetUnderTest, TopLevelTarget,
};
use blaze_sky_exec::events::{get_all_artifacts_to_build, get_all_artifacts_to_build_for_target};
use blaze_sky_top::build_view::AnalysisResult;
use blaze_sky_top::execution_seam::{
    SkyframeConfiguredTargetView, get_all_artifacts_to_build_of_aspect,
};
use parking_lot::Mutex;

use crate::command_environment::CommandEnvironment;
use crate::options_result::OptionsParsingResult;
use crate::version_info::BlazeVersionInfo;

/// The command's `RemoteModule`, between `beforeCommand` and `afterCommand`.
pub(crate) struct RemoteSupport {
    module: Mutex<RemoteModule>,
    /// `RemoteModule.executorInit`'s `LeaseService` (a combined cache without
    /// `--rewind_lost_inputs`).
    lease_service: Option<Arc<blaze_remote::lease_service::LeaseService>>,
    /// What `executorInit` gives `new RemoteLeaseExtension(...)` with
    /// `--experimental_remote_cache_lease_extension`, kept until the evaluator and the action
    /// cache exist ([`RemoteSupport::install_lease_extension`]).
    lease_extension_init: Option<LeaseExtensionInit>,
    /// `env.withMergedAnalysisAndExecutionSourceOfTruth()`, which decides whether
    /// `registerActionContexts` registers the `RemoteImportantOutputHandler`; set by
    /// [`RemoteSupport::set_merged_analysis_and_execution`].
    merged_analysis_and_execution: Arc<std::sync::atomic::AtomicBool>,
    /// The `RemoteImportantOutputHandler`'s `graph`
    /// (`SkyframeExecutorWrappingWalkableGraph.of(env.getSkyframeExecutor())`), set by
    /// [`RemoteSupport::set_rewinding_action_graph`].
    generating_action_graph:
        blaze_remote::remote_important_output_handler::GeneratingActionGraphSlot,
}

/// `env.addIdleTask(gcIdleTask)` of `RemoteModule.beforeCommand`, for the task the module
/// created.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:403 RemoteModule.beforeCommand
fn add_disk_cache_gc_idle_task(env: &CommandEnvironment, module: &mut RemoteModule) {
    if let Some(gc_idle_task) = module.take_disk_cache_gc_idle_task() {
        env.add_idle_task(Arc::new(crate::idle_tasks::DiskCacheGcIdleTask(
            gc_idle_task,
        )));
    }
}

/// Whether any remote functionality is requested: `RemoteModule.setup` returns early (the
/// placeholder provider, which `blaze_exec::exec::executor_setup` ports) otherwise.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:416 RemoteModule.setup
fn remote_requested(remote_options: &RemoteOptions) -> bool {
    let set = |value: &Option<String>| value.as_ref().is_some_and(|v| !v.is_empty());
    set(&remote_options.remote_executor)
        || set(&remote_options.remote_cache)
        || remote_options
            .disk_cache
            .as_ref()
            .is_some_and(|p| !p.get().is_empty())
        || set(&remote_options.remote_output_service)
        || set(&remote_options.remote_downloader)
}

/// `RemoteModule.beforeCommand(env)`. `Ok(None)` when no remote option is set (Blaze then keeps
/// its placeholder path); `Err` is the `AbruptExitException` that Java's dispatcher reports as
/// `ERROR: <message>` and exits with.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:403 RemoteModule.beforeCommand
pub(crate) fn before_command(
    env: &CommandEnvironment,
    options: &OptionsParsingResult,
) -> Result<Option<RemoteSupport>, AbruptExitException> {
    // The dispatcher already ran RemoteModule.beforeCommand for the command (see
    // dispatcher_before_command); its module (if any) is this command's, and the build hands
    // it back at its end (hand_back). Without the dispatcher (a
    // build run directly, as in tests) the module is set up here.
    let module = if DISPATCHER_RAN.load(std::sync::atomic::Ordering::SeqCst) {
        DISPATCHER_MODULE.lock().take()
    } else {
        set_up_module(env, options)?.map(|mut module| {
            add_disk_cache_gc_idle_task(env, &mut module);
            module
        })
    };
    let Some(module) = module else {
        return Ok(None);
    };
    let build_request_options = options.get_options::<BuildRequestOptions>();
    let lease_extension_requested = options
        .get_options::<RemoteOptions>()
        .is_some_and(|o| o.remote_cache_lease_extension);
    // The digests earlier attempts of this command learnt from LostInputsEvents (see
    // KNOWN_MISSING_CAS_DIGESTS) are in the module's knownMissingCasDigests.
    if let Some(provider) = module.get_action_context_provider() {
        let known_missing = KNOWN_MISSING_CAS_DIGESTS.lock().clone();
        if !known_missing.is_empty() {
            provider
                .get_remote_execution_service()
                .on_lost_inputs(known_missing);
        }
    }
    // RemoteModule.executorInit: with a combined cache and without --rewind_lost_inputs, a
    // LeaseService (with a RemoteLeaseExtension for --experimental_remote_cache_lease_extension).
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1241 RemoteModule.executorInit
    let rewind_lost_inputs = build_request_options
        .as_ref()
        .is_some_and(|o| o.rewind_lost_inputs);
    // The --experimental_remote_cache_lease_extension warning (with --rewind_lost_inputs) or
    // RemoteLeaseExtension (without).
    module.executor_init(env.get_reporter().as_ref(), rewind_lost_inputs);
    let combined_cache = module
        .get_action_context_provider()
        .and_then(|provider| provider.get_combined_cache())
        .filter(|_| !rewind_lost_inputs)
        .cloned();
    // new RemoteLeaseExtension(env.getSkyframeExecutor().getEvaluator(),
    // env.getBlazeWorkspace().getPersistentActionCache(), env.getBuildRequestId(),
    // env.getCommandId().toString(), actionContextProvider.getCombinedCache(),
    // remoteOptions.remoteCacheTtl): the workspace's action cache is null until a command has
    // loaded it.
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1277 RemoteModule.executorInit
    let lease_extension_init = combined_cache
        .as_ref()
        .filter(|_| lease_extension_requested)
        .map(|combined_cache| LeaseExtensionInit {
            action_cache_present: env
                .get_blaze_workspace()
                .persistent_action_cache()
                .is_loaded(),
            build_request_id: env.get_build_request_id().to_owned(),
            command_id: env.get_command_id().to_owned(),
            combined_cache: combined_cache.clone(),
            remote_cache_ttl: options
                .get_options::<RemoteOptions>()
                .map(|o| o.remote_cache_ttl)
                .unwrap_or_default(),
        });
    let lease_service =
        combined_cache.map(|_| Arc::new(blaze_remote::lease_service::LeaseService::new(None)));
    Ok(Some(RemoteSupport {
        module: Mutex::new(module),
        lease_service,
        lease_extension_init,
        merged_analysis_and_execution: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        generating_action_graph: Default::default(),
    }))
}

/// `memoizingEvaluator.delete(...)` of `LeaseService.handleMissingInputs`: the
/// `ACTION_EXECUTION` values with remote metadata leave the graph (at the start of the next
/// evaluation, which a retried invocation is), so that their actions run again.
// Java: com/google/devtools/build/lib/remote/LeaseService.java:88 LeaseService.handleMissingInputs
fn delete_remote_action_execution_values(memoizing_evaluator: &blaze_skyframe::Evaluator) {
    memoizing_evaluator.delete(|key, value| {
        if key.function_name()
            == <blaze_sky_exec::keys::ActionExecutionKey as blaze_skyframe::Key>::FUNCTION
        {
            // Java: memoizingEvaluator.getExistingValue(key) instanceof ActionExecutionValue.
            return value
                .and_then(|v| {
                    v.downcast_ref::<blaze_sky_exec::action_execution_value::ActionExecutionValue>()
                })
                .is_some_and(is_remote);
        }
        false
    });
}

// Java: com/google/devtools/build/lib/remote/LeaseService.java:112 LeaseService.isRemote
fn is_remote(value: &blaze_sky_exec::action_execution_value::ActionExecutionValue) -> bool {
    value
        .get_all_file_values()
        .values()
        .any(|file_artifact_value| file_artifact_value.is_remote())
        || value
            .get_all_tree_artifact_values()
            .values()
            .any(|tree| is_remote_tree(tree))
}

// Java: com/google/devtools/build/lib/remote/LeaseService.java:117 LeaseService.isRemoteTree
fn is_remote_tree(tree_artifact_value: &blaze_exec::actions::TreeArtifactValue) -> bool {
    tree_artifact_value
        .child_values
        .iter()
        .any(|(_, file_artifact_value)| file_artifact_value.is_remote())
        || tree_artifact_value
            .archived_representation
            .as_ref()
            .is_some_and(|(_, archived_file_value)| archived_file_value.is_remote())
}

/// `RemoteModule.beforeCommand(env)` up to the end of `setup` (including
/// `createActionInputFetcher`), for any command: `Ok(None)` when no remote option is set
/// (after `getTempPathGenerator`'s stale-downloads cleanup).
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:403 RemoteModule.beforeCommand
fn set_up_module(
    env: &CommandEnvironment,
    options: &OptionsParsingResult,
) -> Result<Option<RemoteModule>, AbruptExitException> {
    let Some(remote_options) = options.get_options::<RemoteOptions>() else {
        // Quit if no supported command is being used.
        notify_no_cache_available(env);
        return Ok(None);
    };
    if !remote_requested(&remote_options) {
        notify_no_cache_available(env);
        // `setup` still runs `tempPathGenerator = getTempPathGenerator(env)` before it returns
        // with the placeholder provider ("Found stale downloads from previous build,
        // deleting..."); `afterCommand` deletes the directory again (see
        // `placeholder_after_command`).
        // Java: com/google/devtools/build/lib/remote/RemoteModule.java:416 RemoteModule.setup
        let exec_root = env.get_exec_root();
        blaze_remote::remote_module::get_temp_path_generator(
            &env.get_directories().get_action_temps_directory(&exec_root),
            env.get_reporter().as_ref(),
        )?;
        return Ok(None);
    }
    // remoteOptions.scrubber: the converter parsed the file and checked its patterns.
    let scrubber = remote_options.scrubber.as_ref().map(|s| {
        Arc::new(
            blaze_remote::scrubber::Scrubber::new(&s.config)
                .expect("the option converter compiled every pattern"),
        )
    });
    let auth_and_tls_options = options
        .get_options::<AuthAndTLSOptions>()
        .unwrap_or_else(blaze_options::Options::<AuthAndTLSOptions>::get_defaults);
    let execution_options = options
        .get_options::<ExecutionOptions>()
        .unwrap_or_else(blaze_options::Options::<ExecutionOptions>::get_defaults);
    let build_request_options = options.get_options::<BuildRequestOptions>();
    let build_language_options = options
        .get_options::<BuildLanguageOptions>()
        .unwrap_or_else(blaze_options::Options::<BuildLanguageOptions>::get_defaults);
    let writable_outputs = options
        .get_options::<blaze_optdefs::fragment::core_options::CoreOptions>()
        .is_some_and(|o| o.experimental_writable_outputs);

    let exec_root = env.get_exec_root();
    let directories = env.get_directories();
    let build_request_id = env.get_build_request_id().to_owned();
    let build_request_id_for_repo_helpers = build_request_id.clone();
    let accept_cached = remote_options.remote_accept_cached;
    let upload_local_results = remote_options.remote_upload_local_results;
    let remote_cache_ttl = remote_options.remote_cache_ttl;
    let remote_instance_name = remote_options.remote_instance_name.clone();
    let verbose_failures = execution_options.verbose_failures;
    let reporter: Arc<dyn ExtendedEventHandler> = env.get_reporter().clone();
    let mut module = RemoteModule::before_command(RemoteModuleEnvironment {
        command_name: env.get_command_name().to_owned(),
        remote_options,
        auth_and_tls_options,
        execution_options: Arc::new(execution_options),
        rewind_lost_inputs: build_request_options.as_ref().map(|o| o.rewind_lost_inputs),
        jobs: build_request_options.as_ref().map(|o| o.jobs),
        experimental_sibling_repository_layout: build_language_options
            .experimental_sibling_repository_layout,
        reporter,
        file_system: env.get_output_base().get_file_system().clone(),
        output_base: env.get_output_base().clone(),
        exec_root: exec_root.clone(),
        working_directory: env.get_working_directory().clone(),
        workspace: env.get_workspace().cloned(),
        install_base: Some(directories.get_install_base().clone()),
        workspace_name: env.get_workspace_name().to_owned(),
        action_temps_directory: directories.get_action_temps_directory(&exec_root),
        build_request_id,
        command_id: env.get_command_id().to_owned(),
        product_name: env.get_runtime().get_product_name().to_owned(),
        tool_version: BlazeVersionInfo::instance().get_version(),
        client_env: env.get_client_env().clone(),
        clock: Arc::new(JavaClock),
        scrubber,
        hooks: RemoteHooks {
            // env.getSkyframeExecutor().getEvaluator(), which RemoteModule.beforeCommand passes to
            // RemoteOutputChecker.maybeInvalidateSkyframeValues for its delete (:393).
            // Java: com/google/devtools/build/lib/remote/RemoteModule.java:403 RemoteModule.beforeCommand
            // Java: com/google/devtools/build/lib/remote/RemoteOutputChecker.java:382 RemoteOutputChecker.maybeInvalidateSkyframeValues
            skyframe_delete_by_function_name: Some({
                let incremental_state = env.get_blaze_workspace().get_incremental_state().clone();
                Arc::new(move |predicate: Arc<dyn Fn(&str) -> bool + Send + Sync>| {
                    incremental_state.delete(&|k| predicate(k.function_name().0))
                })
            }),
            ..RemoteHooks::new()
        },
    })?;
    // RemoteModule.setup ends with `actionInputFetcher = createActionInputFetcher(combinedCache)`.
    let output_permissions = if writable_outputs {
        blaze_exec::actions::cache::OutputPermissions::Writable
    } else {
        blaze_exec::actions::cache::OutputPermissions::Readonly
    };
    module.create_action_input_fetcher(
        env.get_reporter().clone(),
        output_permissions,
        // env.getOutputDirectoryHelper() (the command has BuildRequestOptions).
        // Java: com/google/devtools/build/lib/remote/RemoteModule.java:331 RemoteModule.createActionInputFetcher
        build_request_options
            .is_some()
            .then(|| env.get_output_directory_helper()),
    );
    // RemoteModule.setup ends both cache paths with initRepoHelpersAndOverlayFs.
    init_repo_helpers_and_overlay_fs(
        env,
        &module,
        &build_request_id_for_repo_helpers,
        &remote_instance_name,
        accept_cached,
        upload_local_results,
        verbose_failures,
        remote_cache_ttl,
    );
    // beforeCommand: `if (!cacheAvailable) remoteFs.notifyNoCacheAvailable(evaluator)`.
    if !module.cache_available() {
        notify_no_cache_available(env);
    }
    // env.getDownloaderDelegate().setDelegate(remoteDownloader) (RemoteModule.setup).
    blaze_repo_rules::repository::remote_helpers::set_remote_downloader(
        module.get_remote_downloader().map(|factory| {
            let factory = factory.clone();
            Arc::new(move |http_downloader| factory.create(http_downloader))
                as blaze_repo_rules::repository::remote_helpers::RemoteDownloaderFactory
        }),
    );
    Ok(Some(module))
}

/// The output base's file system as Java's `instanceof RemoteExternalOverlayFileSystem` sees it.
fn remote_external_overlay_file_system(
    env: &CommandEnvironment,
) -> Option<Arc<blaze_remote::remote_external_overlay_file_system::RemoteExternalOverlayFileSystem>>
{
    blaze_remote::remote_external_overlay_file_system::RemoteExternalOverlayFileSystem::of(
        env.get_output_base().get_file_system(),
    )
}

/// `invalidateRepoDirectories(evaluator, repoNames)` for the overlay file system: deletes the
/// `REPOSITORY_DIRECTORY` nodes of the repos (and their reverse dependencies) from the server's
/// graph (`SkyframeIncrementalState::delete`: the graph the command holds, or the kept one).
// Java: com/google/devtools/build/lib/remote/RemoteExternalOverlayFileSystem.java:195 RemoteExternalOverlayFileSystem.invalidateRepoDirectories
fn invalidate_repo_directories(
    env: &CommandEnvironment,
) -> Arc<dyn Fn(&std::collections::HashSet<String>) + Send + Sync> {
    let incremental_state = env.get_blaze_workspace().get_incremental_state().clone();
    Arc::new(move |repo_names| {
        if repo_names.is_empty() {
            return;
        }
        incremental_state.delete(&|k| {
            k.function_name() == blaze_sky_loading::sky_functions::REPOSITORY_DIRECTORY
                && k.downcast::<blaze_sky_loading::repos::RepositoryDirectoryKey>()
                    .is_some_and(|key| repo_names.contains(key.0.get_name()))
        });
    })
}

/// `remoteFs.notifyNoCacheAvailable(env.getSkyframeExecutor().getEvaluator())` when the output
/// base is on the overlay file system.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:403 RemoteModule.beforeCommand
fn notify_no_cache_available(env: &CommandEnvironment) {
    if let Some(remote_fs) = remote_external_overlay_file_system(env) {
        remote_fs.notify_no_cache_available(&*invalidate_repo_directories(env));
    }
}

/// Initializes the repository remote helpers factory and primes the
/// `RemoteExternalOverlayFileSystem` (when one is in use) with the per-build state it needs.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:358 RemoteModule.initRepoHelpersAndOverlayFs
fn init_repo_helpers_and_overlay_fs(
    env: &CommandEnvironment,
    module: &RemoteModule,
    build_request_id: &str,
    remote_instance_name: &str,
    accept_cached: bool,
    upload_local_results: bool,
    verbose_failures: bool,
    remote_cache_ttl: std::time::Duration,
) {
    let Some(action_context_provider) = module.get_action_context_provider() else {
        return;
    };
    let Some(combined_cache) = action_context_provider.get_combined_cache() else {
        return;
    };
    let directories = env.get_directories();
    let invocation_id = env.get_command_id().to_owned();
    blaze_repo_rules::repository::remote_helpers::init_repository_remote_helpers_factory(Arc::new(
        blaze_remote::repository_remote_helpers_factory_impl::RepositoryRemoteHelpersFactoryImpl::new(
            blaze_sky_loading::directories::LoadingDirectories {
                workspace: env
                    .get_workspace()
                    .cloned()
                    .unwrap_or_else(|| env.get_working_directory().clone()),
                output_base: env.get_output_base().clone(),
                install_base: directories.get_install_base().clone(),
            },
            combined_cache.clone(),
            // actionContextProvider.getRemoteExecutionClient(); the cache is then a
            // RemoteExecutionCache.
            action_context_provider
                .get_remote_execution_client()
                .zip(action_context_provider.get_remote_execution_cache())
                .map(|(remote_executor, cache)| {
                    blaze_remote::repository_remote_helpers_factory_impl::RemoteExecutionHelpers {
                        cache: cache.clone(),
                        remote_executor: remote_executor.clone(),
                        exec_root: env.get_exec_root(),
                    }
                }),
            build_request_id.to_owned(),
            invocation_id.clone(),
            env.get_workspace_name().to_owned(),
            remote_instance_name.to_owned(),
            accept_cached,
            upload_local_results,
            verbose_failures,
        ),
    ));
    if let Some(remote_fs) = remote_external_overlay_file_system(env) {
        remote_fs.before_command(
            blaze_remote::remote_external_overlay_file_system::CommandState {
                cache: combined_cache.clone(),
                input_prefetcher: module
                    .get_action_input_fetcher()
                    .cloned()
                    .expect("RemoteModule.setup created the action input fetcher"),
                reporter: env.get_reporter().clone(),
                build_request_id: build_request_id.to_owned(),
                command_id: invocation_id,
                invalidate_repo_directories: invalidate_repo_directories(env),
                remote_cache_ttl,
            },
        );
    }
}

/// What `RemoteModule.afterCommand` reads of the command's `env`: its command id and the overlay
/// file system of the output base (`env.getDirectories().getOutputBase().getFileSystem()`).
pub(crate) struct RemoteAfterCommandState {
    command_id: String,
    overlay_fs: Option<
        Arc<blaze_remote::remote_external_overlay_file_system::RemoteExternalOverlayFileSystem>,
    >,
}

/// [`RemoteAfterCommandState`] of `env`, taken by `RemoteModule.beforeCommand`.
pub(crate) fn remote_after_command_state(env: &CommandEnvironment) -> RemoteAfterCommandState {
    RemoteAfterCommandState {
        command_id: env.get_command_id().to_string(),
        overlay_fs: remote_external_overlay_file_system(env),
    }
}

/// The part of `RemoteModule.afterCommand` that every command runs:
/// `repositoryRemoteHelpersFactoryDelegate.reset()` and `remoteFs.afterCommand()`.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:1098 RemoteModule.afterCommand
pub(crate) fn reset_repo_helpers_and_overlay_fs(state: RemoteAfterCommandState) {
    blaze_remote::remote_module::end_command_for_last_remote_output_checker();
    // lastBuildId = env.getCommandId().toString()
    blaze_remote::remote_module::set_last_build_id(&state.command_id);
    blaze_repo_rules::repository::remote_helpers::reset_repository_remote_helpers_factory();
    // The command's DelegatingDownloader ends with the command.
    blaze_repo_rules::repository::remote_helpers::set_remote_downloader(None);
    if let Some(remote_fs) = state.overlay_fs {
        remote_fs.after_command();
    }
}

/// `RemoteModule.afterCommand` for a command that has `RemoteOptions` but enables nothing
/// remote: `afterCommandTask` with the placeholder provider (whose `afterCommand` does nothing)
/// and the `tempPathGenerator` that `setup` created: its directory is deleted, failures are
/// ignored.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:1140 RemoteModule.afterCommandTask
pub(crate) fn placeholder_after_command(env: &CommandEnvironment, options: &OptionsParsingResult) {
    let Some(remote_options) = options.get_options::<RemoteOptions>() else {
        return;
    };
    if remote_requested(&remote_options) {
        return;
    }
    let exec_root = env.get_exec_root();
    let temp_dir = env
        .get_directories()
        .get_action_temps_directory(&exec_root)
        .get_child("remote");
    // Intentionally ignored.
    let _ = temp_dir.delete_tree();
}

/// The `tempPathGenerator` directory `RemoteModule.setup` created for a command other than
/// build/test that requests nothing remote (see [`dispatcher_before_command`]), until
/// `afterCommand` deletes it.
static DISPATCHER_TEMP_DIR: Mutex<Option<blaze_vfs::Path>> = Mutex::new(None);

/// The `RemoteModule` [`dispatcher_before_command`] set up for a command other than build/test
/// that requests remote functionality, until `afterCommand`.
static DISPATCHER_MODULE: Mutex<Option<RemoteModule>> = Mutex::new(None);

/// Whether [`dispatcher_before_command`] ran `RemoteModule.beforeCommand` for the current
/// command; [`before_command`] then takes its module over instead of running it a second time
/// (Java runs `beforeCommand` once per command).
static DISPATCHER_RAN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `RemoteModule.beforeCommand(env)` for every command, from the dispatcher before the Starlark
/// options are parsed (`BlazeCommandDispatcher.java:493`, before `:768`), so that a repository
/// a Starlark flag needs is already served by the remote repo contents cache and `Invocation
/// ID` is reported first. `build` / `test` and the other commands that build take the module
/// over in [`before_command`]. `RemoteOptions` is a common command option
/// (`RemoteModule.getCommonCommandOptions`), so `beforeCommand` runs for every command. When nothing remote is requested, `setup` returns with the placeholder provider
/// after `tempPathGenerator = getTempPathGenerator(env)` ("Found stale downloads from previous
/// build, deleting..."); otherwise it sets the module up as for a build (the eager capabilities
/// check, the caches, the stale-downloads cleanup). `executorInit` and the build hooks are not
/// called for these commands, as in Java. `Err` is its `AbruptExitException`.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:403 RemoteModule.beforeCommand
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:416 RemoteModule.setup
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:1341 RemoteModule.getCommonCommandOptions
pub(crate) fn dispatcher_before_command(
    env: &CommandEnvironment,
) -> Result<(), crate::module::AbruptExitException> {
    *DISPATCHER_TEMP_DIR.lock() = None;
    *DISPATCHER_MODULE.lock() = None;
    DISPATCHER_RAN.store(false, std::sync::atomic::Ordering::SeqCst);
    let Some(remote_options) = env.get_options().get_options::<RemoteOptions>() else {
        // Quit if no supported command is being used: `setup` returns false, so
        // `beforeCommand` tells the overlay that no cache is available.
        // Java: com/google/devtools/build/lib/remote/RemoteModule.java:416 RemoteModule.beforeCommand
        notify_no_cache_available(env);
        return Ok(());
    };
    DISPATCHER_RAN.store(true, std::sync::atomic::Ordering::SeqCst);
    let to_module_exception = |e: AbruptExitException| {
        crate::module::AbruptExitException::new(
            crate::commands::build::abrupt_exit_detailed_exit_code(e),
        )
    };
    if remote_requested(&remote_options) {
        let mut module = set_up_module(env, env.get_options()).map_err(to_module_exception)?;
        if let Some(module) = &mut module {
            add_disk_cache_gc_idle_task(env, module);
        }
        *DISPATCHER_MODULE.lock() = module;
        return Ok(());
    }
    // Nothing remote requested: `setup` returns false (no cache).
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:416 RemoteModule.beforeCommand
    notify_no_cache_available(env);
    let exec_root = env.get_exec_root();
    match blaze_remote::remote_module::get_temp_path_generator(
        &env.get_directories().get_action_temps_directory(&exec_root),
        env.get_reporter().as_ref(),
    ) {
        Ok(temp_path_generator) => {
            *DISPATCHER_TEMP_DIR.lock() = Some(temp_path_generator.get_temp_dir().clone());
            Ok(())
        }
        Err(e) => Err(to_module_exception(e)),
    }
}

/// `env.getOutputService()` of a command [`dispatcher_before_command`] set up (`clean`), when it is
/// the `BazelOutputService` of `--experimental_remote_output_service`.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:1335 RemoteModule.getOutputService
pub(crate) fn dispatcher_bazel_output_service()
-> Option<Arc<blaze_remote::bazel_output_service::BazelOutputService>> {
    DISPATCHER_MODULE
        .lock()
        .as_ref()
        .and_then(|module| module.get_bazel_output_service().cloned())
}

/// The module a build took over in [`before_command`] and handed back at its end
/// ([`hand_back`]), for the dispatcher's `RemoteModule.afterCommand`.
static HANDED_BACK: Mutex<Option<Arc<RemoteSupport>>> = Mutex::new(None);

/// Whether the dispatcher runs the modules' hooks for the current command
/// ([`dispatcher_before_command`]); without it (a build run directly, as in tests) the build
/// runs the remote module's and the BEP's `afterCommand` itself.
pub(crate) fn dispatcher_ran() -> bool {
    DISPATCHER_RAN.load(std::sync::atomic::Ordering::SeqCst)
}

/// The end of a build run by the dispatcher: the build's remote module goes back to the
/// dispatcher's `RemoteModule`, whose `afterCommand` runs in module order.
pub(crate) fn hand_back(remote: Option<Arc<RemoteSupport>>) {
    *HANDED_BACK.lock() = remote;
}

/// `RemoteModule.afterCommand`'s own part for the command's module (the one a build handed back,
/// or the one [`dispatcher_before_command`] set up), and the `afterCommandTask` it submits to the
/// `BlockWaitingModule`: the module's task, or, with the placeholder provider, the deletion of
/// the `tempPathGenerator` directory, ignoring failures. `None` when Java submits nothing.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:1098 RemoteModule.afterCommand
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:1140 RemoteModule.afterCommandTask
pub(crate) fn take_after_command_task() -> Option<crate::bazel_modules::BlockWaitingTask> {
    let to_module_exception = |e: AbruptExitException| {
        crate::module::AbruptExitException::new(
            crate::commands::build::abrupt_exit_detailed_exit_code(e),
        )
    };
    let handed_back = HANDED_BACK.lock().take();
    let task = match handed_back {
        Some(remote) => remote.module.lock().after_command(),
        None => match DISPATCHER_MODULE.lock().take() {
            Some(mut module) => module.after_command(),
            None => {
                let temp_dir = DISPATCHER_TEMP_DIR.lock().take()?;
                return Some(Box::new(move || {
                    // Intentionally ignored.
                    let _ = temp_dir.delete_tree();
                    Ok(())
                }));
            }
        },
    }?;
    Some(Box::new(move || task.call().map_err(to_module_exception)))
}

/// The runtime's `BuildEventArtifactUploaderFactoryMap` (`BlazeRuntime
/// .getBuildEventArtifactUploaderFactoryMap`): Bazel registers one factory, RemoteModule's
/// "remote" (`serverInit`), the delegate whose `create` is
/// `RemoteModule::create_build_event_artifact_uploader` (the ByteStream uploader when `setup`
/// found a gRPC cache, else the local uploader). The build event module selects from it with
/// `--experimental_build_event_upload_strategy` (`select(null)` is "remote" too).
///
/// PORT: Java's map lives as long as the server and the delegate is re-initialised by each
/// command's `RemoteModule.setup`; Blaze creates the module per command, so the map is built per
/// command from the command's [`RemoteSupport`] (`None` when no remote option is set: Java's
/// delegate then has no factory and creates a `LocalFilesArtifactUploader`).
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:228 RemoteModule.serverInit
// Java: com/google/devtools/build/lib/runtime/BlazeRuntime.java BlazeRuntime.getBuildEventArtifactUploaderFactoryMap
pub(crate) fn build_event_artifact_uploader_factory_map(
    remote: Option<&Arc<RemoteSupport>>,
) -> BuildEventArtifactUploaderFactoryMap {
    BuildEventArtifactUploaderFactoryMapBuilder::new()
        .add(
            "remote",
            Arc::new(BuildEventArtifactUploaderFactoryDelegate {
                remote: remote.cloned(),
            }),
        )
        .build()
}

/// `runtime.getBuildEventArtifactUploaderFactoryMap().select(strategy)` for a command: the
/// factory of the uploader the command creates with `.create(env)` (`BuildTool
/// .dumpSkyframeStateAfterBuild` and `dumpSkyframeMemory` under
/// `--experimental_stream_log_file_uploads`, then `.startUpload(LocalFileType
/// .PERFORMANCE_LOG, null)`). `remote` is the command's [`RemoteSupport`] (`None` without a remote
/// option), `strategy` `--experimental_build_event_upload_strategy`.
// Java: com/google/devtools/build/lib/runtime/BlazeRuntime.java BlazeRuntime.getBuildEventArtifactUploaderFactoryMap
// Java: com/google/devtools/build/lib/runtime/BuildEventArtifactUploaderFactoryMap.java:33 BuildEventArtifactUploaderFactoryMap.select
pub(crate) fn command_build_event_artifact_uploader_factory(
    remote: Option<&Arc<RemoteSupport>>,
    strategy: Option<&str>,
) -> Arc<dyn BuildEventArtifactUploaderFactory> {
    build_event_artifact_uploader_factory_map(remote).select(strategy)
}

/// `RemoteModule.BuildEventArtifactUploaderFactoryDelegate`.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:1345 RemoteModule.BuildEventArtifactUploaderFactoryDelegate
// PORT: skipped, the delegate is built per command with the command's module (above), so there is nothing to reset after the command: RemoteModule.BuildEventArtifactUploaderFactoryDelegate.reset
struct BuildEventArtifactUploaderFactoryDelegate {
    remote: Option<Arc<RemoteSupport>>,
}

impl BuildEventArtifactUploaderFactory for BuildEventArtifactUploaderFactoryDelegate {
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1360 BuildEventArtifactUploaderFactoryDelegate.create
    fn create(&self) -> Arc<dyn BuildEventArtifactUploader> {
        match &self.remote {
            None => Arc::new(LocalFilesArtifactUploader::new()),
            Some(remote) => remote.module.lock().create_build_event_artifact_uploader(),
        }
    }
}

/// `RemoteModule.knownMissingCasDigests` (filled by `RemoteExecutionService.onLostInputs`,
/// cleared by `onBuildComplete` after a successful build), as far as it outlives one command:
/// the digests (`hash/size`) of the blobs a build found lost, so that the attempt
/// `BlazeCommandDispatcher` retries does not accept the stale action results that refer to
/// them.
///
/// PORT: Java's `RemoteModule` lives as long as the server and keeps the set across commands;
/// Blaze creates a `RemoteModule` for each command and runs one command per process, so the
/// set is kept here for the process (the dispatcher's retries run in it) and given to the
/// `RemoteExecutionService` of each new module.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:146 RemoteModule.knownMissingCasDigests
static KNOWN_MISSING_CAS_DIGESTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// `RemoteModule.executorInit` when no cache and no remote execution is enabled: `setup` left
/// the placeholder action context provider (`RemoteActionContextProvider.createForPlaceholder`),
/// so `executorInit` does not return early and still sets the action execution salt,
/// `computeActionExecutionSalt(remoteOptions)` (a fingerprint of `false` and the default exec
/// properties), for every command that has `RemoteOptions`. Only a command without
/// `RemoteOptions` (`remoteOptions == null`, `actionContextProvider == null`) keeps the
/// executor's empty salt.
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:416 RemoteModule.setup
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:1241 RemoteModule.executorInit
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:1241 RemoteModule.executorInit
pub(crate) fn placeholder_contributions(
    remote_options: Option<&RemoteOptions>,
) -> RemoteModuleContributions {
    RemoteModuleContributions {
        action_execution_salt: remote_options
            .map(|o| RemoteModule::compute_action_execution_salt(Some(o))),
        ..RemoteModuleContributions::default()
    }
}

/// The `RemoteExecutionService` as a subscriber of the command's event bus, for its
/// `@Subscribe onBuildInterrupted`.
///
/// PORT: `onBuildComplete` (the other subscription) is still called by the build command
/// (`RemoteSupport::build_complete`). The service's method is held as a function so that a
/// test can stand in for the service.
struct RemoteExecutionServiceSubscriber {
    /// `remoteExecutionService.onBuildInterrupted(event)`.
    on_build_interrupted: Box<dyn Fn() + Send + Sync>,
}

// Java: com/google/devtools/build/lib/remote/RemoteExecutionService.java:2091 RemoteExecutionService.onBuildInterrupted
impl blaze_events::EventBus for RemoteExecutionServiceSubscriber {
    fn post(&self, event: Arc<dyn blaze_events::Postable>) {
        let event: &dyn std::any::Any = event.as_ref();
        // The `@Subscribe` method's parameter type selects the event
        // (RemoteExecutionService.java:2090).
        if event
            .downcast_ref::<blaze_bep::events::buildtool_events::BuildInterruptedEvent>()
            .is_some()
        {
            (self.on_build_interrupted)();
        }
    }
}

/// The arguments of `new RemoteLeaseExtension(...)` that `executorInit` has.
struct LeaseExtensionInit {
    /// `env.getBlazeWorkspace().getPersistentActionCache() != null` at `executorInit`.
    action_cache_present: bool,
    build_request_id: String,
    command_id: String,
    combined_cache: Arc<blaze_remote::combined_cache::CombinedCache>,
    remote_cache_ttl: std::time::Duration,
}

/// `RemoteOutputService.finalizeAction` with a lease service.
// Java: com/google/devtools/build/lib/remote/RemoteOutputService.java:170 RemoteOutputService.finalizeAction
struct RemoteOutputServiceFinalizer {
    action_input_fetcher:
        Option<Arc<dyn blaze_exec::exec::action_execution_context::ActionFinalizer>>,
    lease_service: Arc<blaze_remote::lease_service::LeaseService>,
}

impl blaze_exec::exec::action_execution_context::ActionFinalizer for RemoteOutputServiceFinalizer {
    fn finalize_action(
        &self,
        action: &dyn blaze_exec::actions::ActionExecutionMetadata,
        action_ref: &blaze_actions::actions::action::ActionRef,
        outputs: &[ActionInputRef],
        output_metadata_store: &dyn blaze_exec::actions::cache::output_metadata_store::OutputMetadataStore,
    ) -> Result<(), blaze_exec::exec::action_execution_context::SpawnCacheError> {
        if let Some(fetcher) = &self.action_input_fetcher {
            fetcher.finalize_action(action, action_ref, outputs, output_metadata_store)?;
        }
        self.lease_service.finalize_action();
        Ok(())
    }
}

/// The command's evaluator as `RemoteLeaseExtension` reads it.
///
/// PORT: weak, as the kept graph must have no other holder once the command is over (the
/// extension is stopped in `finalizeExecution`, before that); Java's field is strong.
struct EvaluatorLeaseGraph(std::sync::Weak<blaze_skyframe::Evaluator>);

impl blaze_remote::remote_lease_extension::LeaseExtensionGraph for EvaluatorLeaseGraph {
    /// PORT: Java iterates `getValues()`, a `ConcurrentHashMap`, in its hash order; this is the
    /// order of Blaze's map, which decides only the order of the per-action `FindMissingBlobs`
    /// calls.
    // Java: com/google/devtools/build/lib/remote/RemoteLeaseExtension.java:111 RemoteLeaseExtension.doExtendLeases
    // Java: com/google/devtools/build/lib/remote/RemoteLeaseExtension.java:230 RemoteLeaseExtension.getActionFromSkyKey
    fn for_each_action_execution_value(
        &self,
        visit: &mut dyn FnMut(
            &dyn blaze_actions::actions::action::Action,
            &indexmap::IndexMap<Artifact, blaze_exec::actions::FileArtifactValue>,
            &indexmap::IndexMap<Artifact, Arc<blaze_exec::actions::TreeArtifactValue>>,
        ) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        use blaze_sky_exec::action_execution_value::ActionExecutionValue;
        use blaze_sky_exec::keys::ActionExecutionKey;
        let Some(evaluator) = self.0.upgrade() else {
            return Ok(());
        };
        for (key, value) in evaluator.get_values() {
            if key.function_name() != <ActionExecutionKey as blaze_skyframe::Key>::FUNCTION {
                continue;
            }
            let action_lookup_data = &key
                .downcast::<ActionExecutionKey>()
                .expect("an ACTION_EXECUTION key is an ActionExecutionKey")
                .0;
            // checkNotNull(memoizingEvaluator.getExistingValue(actionLookupKey))
            let Some(action_lookup_value) =
                blaze_sky_top::execution_seam::get_existing_action_lookup_value(
                    &evaluator,
                    action_lookup_data.get_action_lookup_key(),
                )
            else {
                return Err(std::io::Error::other("java.lang.NullPointerException"));
            };
            let action = action_lookup_value.get_action(action_lookup_data.get_action_index());
            let action_execution_value = value
                .downcast_ref::<ActionExecutionValue>()
                .expect("ClassCastException: an ACTION_EXECUTION value is an ActionExecutionValue");
            visit(
                &*action,
                action_execution_value.get_all_file_values(),
                action_execution_value.get_all_tree_artifact_values(),
            )?;
        }
        Ok(())
    }
}

impl RemoteSupport {
    /// Creates the `RemoteLeaseExtension` of `--experimental_remote_cache_lease_extension` once
    /// the command's evaluator and action cache exist (see `LeaseService::set_lease_extension`).
    /// `action_cache` is the one this command loaded, which is the workspace's in Java; it is
    /// given only if Java's was already loaded at `executorInit`.
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1277 RemoteModule.executorInit
    pub(crate) fn install_lease_extension(
        &self,
        evaluator: &Arc<blaze_skyframe::Evaluator>,
        action_cache: Option<&Arc<dyn blaze_exec::actions::cache::ActionCache>>,
    ) {
        let (Some(init), Some(lease_service)) = (&self.lease_extension_init, &self.lease_service)
        else {
            return;
        };
        let extension = blaze_remote::remote_lease_extension::RemoteLeaseExtension::new(
            Arc::new(EvaluatorLeaseGraph(Arc::downgrade(evaluator))),
            action_cache.filter(|_| init.action_cache_present).cloned(),
            &init.build_request_id,
            &init.command_id,
            init.combined_cache.clone(),
            init.remote_cache_ttl,
        );
        lease_service.set_lease_extension(Arc::new(extension));
    }

    /// The build's Skymeld decision (`SkymeldModule.beforeCommand`), which Java makes before
    /// `registerActionContexts` and Blaze after it (see
    /// `ImportantOutputHandler::is_registered`).
    pub(crate) fn set_merged_analysis_and_execution(&self, merged: bool) {
        self.merged_analysis_and_execution
            .store(merged, std::sync::atomic::Ordering::SeqCst);
    }

    /// `RemoteModule.registerSpawnStrategies` (`registerRemoteSpawnStrategy`),
    /// `registerActionContexts` (`registerSpawnCache`) and `executorInit`
    /// (`setActionInputPrefetcher`, `setActionExecutionSalt`), as the executor's contributions.
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1176 RemoteModule.registerSpawnStrategies
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1190 RemoteModule.registerActionContexts
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1241 RemoteModule.executorInit
    pub(crate) fn contributions(
        &self,
        remote_options: Option<&RemoteOptions>,
        finalize_actions: bool,
        rewind_lost_inputs: bool,
        remote_retry_on_transient_cache_error: i32,
    ) -> RemoteModuleContributions {
        let module = self.module.lock();
        let Some(provider) = module.get_action_context_provider() else {
            return placeholder_contributions(remote_options);
        };
        let (strategy, _runner) = provider.get_remote_spawn_strategy();
        let remote_spawn_strategy: Arc<dyn SpawnStrategy> = Arc::new(strategy);
        let action_input_prefetcher = module
            .get_action_input_fetcher()
            .map(|f| f.clone() as Arc<dyn ActionInputPrefetcher>);
        // `outputService` is the BazelOutputService of --experimental_remote_output_service, else
        // the RemoteOutputService (the output checker, the finalizer and the rewound action
        // synchronizer below). executorInit gives the RemoteOutputService its checker and
        // fetcher only (`outputService instanceof RemoteOutputService`); the BazelOutputService
        // keeps OutputService's defaults: getOutputChecker() is TRUST_ALL,
        // shouldStoreRemoteOutputMetadataInActionCache() is false and there is no action file
        // system.
        // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1296 RemoteModule.executorInit
        // Java: com/google/devtools/build/lib/vfs/OutputService.java:132 OutputService.getOutputChecker
        let bazel_output_service = module.get_bazel_output_service().cloned();
        RemoteModuleContributions {
            remote_spawn_strategy: Some(remote_spawn_strategy),
            spawn_cache: Some(provider.get_spawn_cache()),
            action_input_prefetcher,
            remote_output_tree: module.get_remote_output_tree().cloned(),
            action_execution_salt: Some(RemoteModule::compute_action_execution_salt(
                remote_options,
            )),
            // RemoteOutputService.getRewoundActionSynchronizer().
            // Java: com/google/devtools/build/lib/remote/RemoteOutputService.java:241 RemoteOutputService.getRewoundActionSynchronizer
            rewound_action_synchronizer: module.get_rewound_action_synchronizer().map(|s| {
                s.clone()
                    as Arc<
                        dyn blaze_exec::exec::rewound_action_synchronizer::RewoundActionSynchronizer,
                    >
            }),
            // Without --experimental_remote_output_service, RemoteModule.setup created a
            // RemoteOutputService and executorInit gave it the RemoteOutputChecker.
            // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1241 RemoteModule.executorInit
            // Java: com/google/devtools/build/lib/remote/RemoteOutputService.java:64 RemoteOutputService.<init>
            // Java: com/google/devtools/build/lib/remote/RemoteOutputService.java:69 RemoteOutputService.setRemoteOutputChecker
            // BazelOutputService.getOutputChecker(): OutputService's default, TRUST_ALL.
            // Java: com/google/devtools/build/lib/actions/OutputChecker.java:21 OutputChecker.TRUST_ALL
            output_checker: if bazel_output_service.is_some() {
                Some(Arc::new(blaze_exec::actions::action_cache_checker::TrustAll)
                    as Arc<dyn blaze_exec::actions::OutputChecker>)
            } else {
                module
                    .get_remote_output_checker()
                    .map(|c| c.clone() as Arc<dyn blaze_exec::actions::OutputChecker>)
            },
            // SkyframeActionExecutor: `if (finalizeActions) outputService.finalizeAction(..)`;
            // RemoteOutputService.finalizeAction calls the action input fetcher's.
            // Java: com/google/devtools/build/lib/remote/RemoteOutputService.java:170 RemoteOutputService.finalizeAction
            // SkyframeActionExecutor.prepareForExecution: rewindingEnabled and
            // invocationRetriesEnabled; LostInputsEvent goes to RemoteExecutionService
            // .onLostInputs (and to the attempts the dispatcher retries).
            // Java: com/google/devtools/build/lib/skyframe/SkyframeActionExecutor.java:331 SkyframeActionExecutor.prepareForExecution
            // Java: com/google/devtools/build/lib/remote/RemoteExecutionService.java:2105 RemoteExecutionService.onLostInputs
            lost_inputs_policy: Some({
                let service = provider.get_remote_execution_service();
                let lease_service = self.lease_service.clone();
                blaze_exec::exec::executor_setup::LostInputsPolicy {
                    rewinding_enabled: rewind_lost_inputs,
                    invocation_retries_enabled: remote_retry_on_transient_cache_error > 0,
                    on_lost_inputs: Arc::new(move |missing_digests: &[String]| {
                        service.on_lost_inputs(missing_digests);
                        if let Some(lease_service) = &lease_service {
                            lease_service.on_lost_inputs();
                        }
                        KNOWN_MISSING_CAS_DIGESTS
                            .lock()
                            .extend(missing_digests.iter().cloned());
                    }),
                }
            }),
            // For skymeld, a non-toplevel target might become a toplevel after it has been
            // executed. This is the last chance to download the missing toplevel outputs in this
            // case before sending out TargetCompleteEvent. See
            // https://github.com/bazelbuild/bazel/issues/20737.
            // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1202 RemoteModule.registerActionContexts
            important_output_handler: module
                .get_action_input_fetcher()
                .zip(module.get_remote_output_checker())
                .map(|(fetcher, checker)| {
                    Arc::new(
                        blaze_remote::remote_important_output_handler::RemoteImportantOutputHandler::new(
                            checker.clone(),
                            fetcher.clone(),
                            self.merged_analysis_and_execution.clone(),
                            module.get_rewound_action_synchronizer().cloned(),
                            self.generating_action_graph.clone(),
                        ),
                    )
                        as Arc<
                            dyn blaze_exec::exec::action_execution_context::ImportantOutputHandler,
                        >
                }),
            // RemoteOutputService.finalizeAction: the fetcher's, then
            // leaseService.finalizeAction(); `setLeaseService(leaseService)` when there is one.
            // Java: com/google/devtools/build/lib/remote/RemoteOutputService.java:81 RemoteOutputService.setLeaseService
            // Java: com/google/devtools/build/lib/remote/RemoteOutputService.java:170 RemoteOutputService.finalizeAction
            // BazelOutputService.finalizeAction (FinalizeArtifacts).
            // Java: com/google/devtools/build/lib/remote/BazelOutputService.java:429 BazelOutputService.finalizeAction
            action_finalizer: if finalize_actions && let Some(service) = &bazel_output_service {
                Some(service.clone()
                    as Arc<dyn blaze_exec::exec::action_execution_context::ActionFinalizer>)
            } else if finalize_actions {
                let fetcher = module.get_action_input_fetcher().map(|f| {
                    f.clone()
                        as Arc<dyn blaze_exec::exec::action_execution_context::ActionFinalizer>
                });
                match &self.lease_service {
                    Some(lease_service) => Some(Arc::new(RemoteOutputServiceFinalizer {
                        action_input_fetcher: fetcher,
                        lease_service: lease_service.clone(),
                    })
                        as Arc<dyn blaze_exec::exec::action_execution_context::ActionFinalizer>),
                    None => fetcher,
                }
            } else {
                None
            },
            // RemoteModule.getOutputService(): the BazelOutputService.
            // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1335 RemoteModule.getOutputService
            output_service: bazel_output_service.map(|service| {
                service as Arc<dyn blaze_exec::exec::module_output_service::ModuleOutputService>
            }),
            finalize_actions,
        }
    }

    /// `afterTopLevelTargetAnalysis(env, request, buildOptions, configuredTarget)`: called for
    /// each top-level target as its analysis concludes (the Skymeld path).
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1035 RemoteModule.afterTopLevelTargetAnalysis
    pub(crate) fn after_top_level_target_analysis(
        &self,
        target: &blaze_analysis::configured_target::ConfiguredTarget,
        output_groups: &[String],
    ) {
        let module = self.module.lock();
        let Some(checker) = module.get_remote_output_checker() else {
            return;
        };
        let rule_class = target
            .is_rule_configured_target()
            .then(|| blaze_analysis::configuredtargets::get_rule_class_string(target));
        checker.after_top_level_target_analysis(
            rule_class.as_deref(),
            &ConfiguredTargetView {
                target,
                output_groups,
            },
        );
    }

    /// `afterSingleAspectAnalysis(request, configuredAspect)` (the Skymeld path):
    /// `remoteOutputChecker.afterAspectAnalysis(configuredAspect, request::getTopLevelArtifactContext)`.
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1047 RemoteModule.afterSingleAspectAnalysis
    pub(crate) fn after_single_aspect_analysis(
        &self,
        configured_aspect: &blaze_analysis::aspect_value::AspectValue,
        output_groups: &[String],
    ) {
        let module = self.module.lock();
        let Some(checker) = module.get_remote_output_checker() else {
            return;
        };
        checker.after_aspect_analysis(&ConfiguredAspectView {
            aspect: configured_aspect,
            output_groups,
        });
    }

    /// `afterSingleTestAnalysis(request, configuredTarget)` (the Skymeld path).
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1055 RemoteModule.afterSingleTestAnalysis
    pub(crate) fn after_single_test_analysis(
        &self,
        target: &blaze_analysis::configured_target::ConfiguredTarget,
    ) {
        let module = self.module.lock();
        let Some(checker) = module.get_remote_output_checker() else {
            return;
        };
        checker.after_test_analyzed_event(&TestTargetView {
            test_provider: target
                .get_provider::<TestProvider>()
                .expect("NullPointerException: TestProvider"),
        });
    }

    /// `afterAnalysis(env, request, buildOptions, analysisResult)` (`merged` false) or, on the
    /// Skymeld path, the `afterTopLevelTargetAnalysis` / `afterTestAnalyzedEvent` calls of each
    /// analyzed top-level target (`merged` true). `output_groups` is the top-level artifact
    /// context's `outputGroups()`.
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1069 RemoteModule.afterAnalysis
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1035 RemoteModule.afterTopLevelTargetAnalysis
    pub(crate) fn after_analysis(
        &self,
        analysis_result: &AnalysisResult,
        output_groups: &[String],
        merged: bool,
        // `analysisResult.getArtifactsToBuild()` as read here: the coverage report artifacts
        // `BuildView.update` added (the other artifacts to build are not coverage outputs).
        coverage_artifacts_to_build: &[Artifact],
    ) {
        let module = self.module.lock();
        let Some(checker) = module.get_remote_output_checker() else {
            return;
        };
        let targets: Vec<(Option<String>, ConfiguredTargetView<'_>)> = analysis_result
            .get_targets_to_build()
            .iter()
            .map(|target| {
                let rule_class = target
                    .is_rule_configured_target()
                    .then(|| blaze_analysis::configuredtargets::get_rule_class_string(target));
                (
                    rule_class,
                    ConfiguredTargetView {
                        target,
                        output_groups,
                    },
                )
            })
            .collect();
        let tests: Option<Vec<TestTargetView<'_>>> =
            analysis_result.get_targets_to_test().map(|tests| {
                tests
                    .iter()
                    .map(|target| TestTargetView {
                        test_provider: target
                            .get_provider::<TestProvider>()
                            .expect("NullPointerException: TestProvider"),
                    })
                    .collect()
            });
        // `analysisResult.getAspectsMap().values()`.
        let aspects: Vec<ConfiguredAspectView<'_>> = analysis_result
            .get_aspects_map()
            .values()
            .map(|aspect| ConfiguredAspectView {
                aspect,
                output_groups,
            })
            .collect();
        let is_owned_by_coverage_report = is_owned_by_coverage_report;
        if merged {
            for (rule_class, view) in &targets {
                checker.after_top_level_target_analysis(rule_class.as_deref(), view);
            }
            for aspect in &aspects {
                checker.after_aspect_analysis(aspect);
            }
            if let Some(tests) = &tests {
                for test in tests {
                    checker.after_test_analyzed_event(test);
                }
            }
            return;
        }
        let artifacts_to_build: Vec<ActionInputRef> = coverage_artifacts_to_build
            .iter()
            .map(artifact_input)
            .collect();
        checker.after_analysis(
            &AnalysisResultView {
                targets_to_build: targets
                    .iter()
                    .map(|(rule_class, view)| (rule_class.as_deref(), view as &dyn TopLevelTarget))
                    .collect(),
                aspects: aspects.iter().map(|a| a as &dyn TopLevelTarget).collect(),
                targets_to_test: tests
                    .as_ref()
                    .map(|tests| tests.iter().map(|t| t as &dyn TargetUnderTest).collect()),
                // Only read for coverage (maybeAddCoverageArtifacts).
                artifacts_to_build,
            },
            &is_owned_by_coverage_report,
        );
    }

    /// `RemoteModule.coverageArtifactsKnown(coverageArtifacts)` (the `CoverageArtifactsKnownEvent`
    /// of the merged analysis and execution path).
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1062 RemoteModule.coverageArtifactsKnown
    pub(crate) fn coverage_artifacts_known(&self, coverage_artifacts: &[Artifact]) {
        let module = self.module.lock();
        let Some(checker) = module.get_remote_output_checker() else {
            return;
        };
        let inputs: Vec<ActionInputRef> = coverage_artifacts.iter().map(artifact_input).collect();
        checker.coverage_artifacts_known(&inputs, &is_owned_by_coverage_report);
    }

    /// `env.getSkyframeExecutor()::wasActionRewound`, the `wasRewound` predicate
    /// `RemoteActionContextProvider` gives the `RemoteExecutionService`, once the command's
    /// Skyframe executor exists.
    // Java: com/google/devtools/build/lib/remote/RemoteActionContextProvider.java:156 RemoteActionContextProvider.getRemoteExecutionService
    pub(crate) fn set_was_rewound(
        &self,
        executor: Arc<blaze_sky_exec::skyframe_action_executor::SkyframeActionExecutor>,
    ) {
        if let Some(provider) = self.module.lock().get_action_context_provider() {
            provider
                .get_remote_execution_service()
                .set_was_rewound(Arc::new(move |owner| {
                    executor.was_rewound_resource_owner(owner)
                }));
        }
    }

    /// The `WalkableGraph` of `RemoteOutputService.setActionInputFetcher(actionInputFetcher,
    /// SkyframeExecutorWrappingWalkableGraph.of(env.getSkyframeExecutor()))`, given to the
    /// rewound action synchronizer once the command's Skyframe executor exists.
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1298 RemoteModule.executorInit
    pub(crate) fn set_rewinding_action_graph(&self, graph: Arc<dyn blaze_skyframe::WalkableGraph>) {
        // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1202 RemoteModule.registerActionContexts
        *self.generating_action_graph.lock() = Some(Arc::new(SkyframeGeneratingActionGraph {
            graph: Arc::downgrade(&graph),
        }));
        if let Some(synchronizer) = self.module.lock().get_rewound_action_synchronizer() {
            synchronizer.set_graph(Arc::new(SkyframeRewindingActionGraph {
                graph: Arc::downgrade(&graph),
            }));
        }
    }

    /// `env.getEventBus().register(remoteExecutionService)` (RemoteActionContextProvider.java:189):
    /// the service hears `BuildInterruptedEvent` on the command's event bus. Called where the
    /// build first asks the provider for the service (with [`Self::set_was_rewound`]), as Java
    /// registers it where it creates it.
    // Java: com/google/devtools/build/lib/remote/RemoteActionContextProvider.java:156 RemoteActionContextProvider.getRemoteExecutionService
    pub(crate) fn register_remote_execution_service(
        &self,
        event_bus: &crate::command_environment::CommandEventBus,
    ) {
        if let Some(provider) = self.module.lock().get_action_context_provider() {
            let service = provider.get_remote_execution_service();
            event_bus.register(Arc::new(RemoteExecutionServiceSubscriber {
                on_build_interrupted: Box::new(move || service.on_build_interrupted()),
            }));
        }
    }

    /// `RemoteExecutionService.onBuildComplete(BuildCompleteEvent)`.
    // Java: com/google/devtools/build/lib/remote/RemoteExecutionService.java:2096 RemoteExecutionService.onBuildComplete
    /// `RemoteOutputService.onExecutionPhaseCompleteEvent`: `leaseService.finalizeExecution()`
    /// (see `LeaseService::finalize_execution` for why it runs before the action cache is
    /// saved).
    // Java: com/google/devtools/build/lib/remote/RemoteOutputService.java:163 RemoteOutputService.onExecutionPhaseCompleteEvent
    pub(crate) fn finalize_execution(
        &self,
        action_cache: Option<&dyn blaze_exec::actions::cache::ActionCache>,
        memoizing_evaluator: &blaze_skyframe::Evaluator,
    ) {
        if let Some(lease_service) = &self.lease_service {
            lease_service.finalize_execution(action_cache, &|| {
                delete_remote_action_execution_values(memoizing_evaluator)
            });
        }
    }

    /// `env.getOutputService().flushOutputTree()` for the remote output service: waits for the
    /// action input fetcher's in-progress downloads (none without a fetcher).
    // Java: com/google/devtools/build/lib/remote/RemoteOutputService.java:150 RemoteOutputService.flushOutputTree
    pub(crate) fn flush_output_tree(&self) {
        let fetcher = self.module.lock().get_action_input_fetcher().cloned();
        if let Some(fetcher) = fetcher {
            (&*fetcher as &dyn blaze_remote::abstract_action_input_prefetcher::AbstractActionInputPrefetcher)
                .flush_output_tree();
        }
    }

    pub(crate) fn build_complete(&self, success: bool) {
        if success {
            // RemoteExecutionService.onBuildComplete clears knownMissingCasDigests.
            KNOWN_MISSING_CAS_DIGESTS.lock().clear();
        }
        if let Some(provider) = self.module.lock().get_action_context_provider() {
            provider
                .get_remote_execution_service()
                .on_build_complete(success);
        }
    }

    /// `RemoteModule.afterCommand()` (waits for the background uploads, closes
    /// `--remote_grpc_log`, deletes the downloaded inputs). An error is reported as Java's
    /// `BlazeRuntime.afterCommand` does: `ERROR: <message>`, and returned.
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1098 RemoteModule.afterCommand
    // Java: com/google/devtools/build/lib/runtime/BlazeRuntime.java:750 BlazeRuntime.afterCommand
    pub(crate) fn after_command(&self, reporter: &dyn EventHandler) -> Option<AbruptExitException> {
        let task = self.module.lock().after_command();
        match task.map(blaze_remote::remote_module::AfterCommandTask::call) {
            Some(Err(e)) => {
                reporter.handle(&Event::error(e.get_message().to_owned()));
                Some(e)
            }
            _ => None,
        }
    }
}

/// A top-level configured target as `RemoteOutputChecker.addTopLevelTarget` reads it, with the
/// build's `TopLevelArtifactContext`.
struct ConfiguredTargetView<'a> {
    target: &'a ConfiguredTarget,
    output_groups: &'a [String],
}

fn inputs_of<'a>(artifacts: impl IntoIterator<Item = &'a Artifact>) -> Vec<ActionInputRef> {
    artifacts.into_iter().map(artifact_input).collect()
}

impl TopLevelTarget for ConfiguredTargetView<'_> {
    // Java: com/google/devtools/build/lib/remote/RemoteOutputChecker.java:172 RemoteOutputChecker.addTopLevelTarget
    fn get_important_artifacts_to_build(&self) -> Vec<ActionInputRef> {
        let view = SkyframeConfiguredTargetView::new(self.target.clone());
        let artifacts = get_all_artifacts_to_build_for_target(&view, self.output_groups)
            .get_important_artifacts();
        inputs_of(artifacts.to_list().iter())
    }

    fn output_groups_contain_hidden_top_level(&self) -> bool {
        self.output_groups.iter().any(|g| g == HIDDEN_TOP_LEVEL)
    }

    fn get_runfiles(&self) -> Option<RunfilesView> {
        let provider = self.target.get_provider::<FilesToRunProvider>()?;
        let runfiles_support = provider.get_runfiles_support()?;
        let runfiles = runfiles_support.get_runfiles();
        Some(RunfilesView {
            artifacts: inputs_of(runfiles.get_artifacts().to_list().iter()),
            symlink_artifacts: runfiles
                .get_symlinks()
                .to_list()
                .iter()
                .map(|s| artifact_input(s.get_artifact()))
                .collect(),
            root_symlink_artifacts: runfiles
                .get_root_symlinks()
                .to_list()
                .iter()
                .map(|s| artifact_input(s.get_artifact()))
                .collect(),
        })
    }

    // Java: com/google/devtools/build/lib/remote/RemoteOutputChecker.java:215 RemoteOutputChecker.addExtraActionArtifacts
    fn get_extra_action_artifacts(&self) -> Option<Vec<ActionInputRef>> {
        let provider = self.target.get_provider::<ExtraActionArtifactsProvider>()?;
        Some(inputs_of(
            provider.get_extra_action_artifacts().to_list().iter(),
        ))
    }
}

/// A top-level aspect as `RemoteOutputChecker.addTopLevelTarget` reads it (the `AspectValue`
/// as a `ProviderCollection`, without a configured target).
struct ConfiguredAspectView<'a> {
    aspect: &'a blaze_analysis::aspect_value::AspectValue,
    output_groups: &'a [String],
}

impl TopLevelTarget for ConfiguredAspectView<'_> {
    /// PORT: as for a target's view (`get_all_artifacts_to_build_for_target`), the seam's groups
    /// of the aspect already hold its files to build in `default`, so none are passed apart.
    // Java: com/google/devtools/build/lib/remote/RemoteOutputChecker.java:172 RemoteOutputChecker.addTopLevelTarget
    fn get_important_artifacts_to_build(&self) -> Vec<ActionInputRef> {
        let output_group_info = get_all_artifacts_to_build_of_aspect(self.aspect);
        let artifacts =
            get_all_artifacts_to_build(Some(&output_group_info), None, self.output_groups)
                .get_important_artifacts();
        inputs_of(artifacts.to_list().iter())
    }

    fn output_groups_contain_hidden_top_level(&self) -> bool {
        self.output_groups.iter().any(|g| g == HIDDEN_TOP_LEVEL)
    }

    fn get_runfiles(&self) -> Option<RunfilesView> {
        let providers = self.aspect.get_providers();
        let provider = providers.get_provider::<FilesToRunProvider>()?;
        let runfiles_support = provider.get_runfiles_support()?;
        let runfiles = runfiles_support.get_runfiles();
        Some(RunfilesView {
            artifacts: inputs_of(runfiles.get_artifacts().to_list().iter()),
            symlink_artifacts: runfiles
                .get_symlinks()
                .to_list()
                .iter()
                .map(|s| artifact_input(s.get_artifact()))
                .collect(),
            root_symlink_artifacts: runfiles
                .get_root_symlinks()
                .to_list()
                .iter()
                .map(|s| artifact_input(s.get_artifact()))
                .collect(),
        })
    }

    // Java: com/google/devtools/build/lib/remote/RemoteOutputChecker.java:215 RemoteOutputChecker.addExtraActionArtifacts
    fn get_extra_action_artifacts(&self) -> Option<Vec<ActionInputRef>> {
        let providers = self.aspect.get_providers();
        let provider = providers.get_provider::<ExtraActionArtifactsProvider>()?;
        Some(inputs_of(
            provider.get_extra_action_artifacts().to_list().iter(),
        ))
    }
}

/// A test target as `RemoteOutputChecker.addTargetUnderTest` reads it.
struct TestTargetView<'a> {
    test_provider: &'a TestProvider,
}

impl TargetUnderTest for TestTargetView<'_> {
    fn get_test_outputs(&self) -> Vec<ActionInputRef> {
        self.test_provider
            .get_test_params()
            .get_outputs()
            .iter()
            .map(|output| match output {
                TestOutput::Artifact(artifact) => artifact_input(artifact),
                // ActionInputHelper.fromPath(path)
                TestOutput::Path(path) => {
                    ActionInputRef::new(BasicActionInput::from_path(path.get_path_string()))
                }
            })
            .collect()
    }

    fn get_coverage_artifacts(&self) -> Vec<ActionInputRef> {
        inputs_of(
            self.test_provider
                .get_test_params()
                .get_coverage_artifacts()
                .iter(),
        )
    }
}

/// `artifact.getArtifactOwner().equals(CoverageReportValue.COVERAGE_REPORT_KEY)`.
// Java: com/google/devtools/build/lib/remote/RemoteOutputChecker.java:141 RemoteOutputChecker.maybeAddCoverageArtifacts
fn is_owned_by_coverage_report(input: &ActionInputRef) -> bool {
    blaze_exec::actions::action_adapters::as_blaze_artifact(input).is_some_and(|artifact| {
        matches!(
            artifact.get_artifact_owner(),
            blaze_actions::actions::action_lookup::ArtifactOwner::ActionLookupKey(key)
                if key == blaze_analysis::coverage_report_value::CoverageReportKey::action_lookup_key()
        )
    })
}

/// The reads of `RemoteRewoundActionSynchronizer.lockKeysFor` on the command's Skyframe graph
/// (`SkyframeExecutorWrappingWalkableGraph`).
///
/// PORT: the graph is held weakly. The synchronizer belongs to the command's remote services,
/// which the evaluator's execution functions reach; a strong reference would make the evaluator
/// own itself (an `Arc` cycle: never freed, and a server could not keep its graph for the next
/// command). Java's collector frees such cycles. The synchronizer is used only while the
/// command's executor, which holds the evaluator, runs actions.
/// `Actions.getGeneratingAction(graph, artifact)` for the `RemoteImportantOutputHandler`.
struct SkyframeGeneratingActionGraph {
    graph: std::sync::Weak<dyn blaze_skyframe::WalkableGraph>,
}

impl blaze_remote::remote_important_output_handler::GeneratingActionGraph
    for SkyframeGeneratingActionGraph
{
    // Java: com/google/devtools/build/lib/actions/Actions.java:406 Actions.getAction
    // Java: com/google/devtools/build/lib/remote/RemoteImportantOutputHandler.java:238 RemoteImportantOutputHandler.getGeneratingAction
    fn get_generating_action(
        &self,
        artifact: &blaze_actions::Artifact,
    ) -> blaze_actions::actions::action::ActionRef {
        let graph = self
            .graph
            .upgrade()
            .expect("IllegalStateException: the command's Skyframe graph is gone");
        let key = artifact.get_generating_action_key();
        // (ActionLookupValue) graph.getValue(actionLookupKey)
        let actions =
            crate::commands::print_action::owner_actions(&*graph, key.get_action_lookup_key())
                .unwrap_or_else(|| panic!("NullPointerException: {key:?}"));
        let action = &actions[key.get_action_index() as usize];
        blaze_util::check_state!(
            blaze_exec::actions::action_template::as_action_template(&**action).is_none(),
            "generating action for artifact {} is not an ActionExecutionMetadata, but {}",
            artifact,
            action.get_mnemonic()
        );
        action.clone()
    }
}

struct SkyframeRewindingActionGraph {
    graph: std::sync::Weak<dyn blaze_skyframe::WalkableGraph>,
}

impl SkyframeRewindingActionGraph {
    fn graph(&self) -> Arc<dyn blaze_skyframe::WalkableGraph> {
        self.graph
            .upgrade()
            .expect("IllegalStateException: the command's Skyframe graph is gone")
    }
}

impl blaze_remote::remote_rewound_action_synchronizer::RewindingActionGraph
    for SkyframeRewindingActionGraph
{
    // Java: com/google/devtools/build/lib/remote/RemoteRewoundActionSynchronizer.java:389 RemoteRewoundActionSynchronizer.lockKeysFor
    fn is_action_template(&self, key: &blaze_actions::ActionLookupData) -> bool {
        // (ActionLookupValue) checkNotNull(graph.getValue(key.getActionLookupKey()), artifact)
        let actions = crate::commands::print_action::owner_actions(
            &*self.graph(),
            key.get_action_lookup_key(),
        )
        .unwrap_or_else(|| panic!("NullPointerException: {key:?}"));
        // owner.getActions().get(key.getActionIndex()) instanceof ActionTemplate
        blaze_exec::actions::action_template::as_action_template(
            &*actions[key.get_action_index() as usize],
        )
        .is_some()
    }

    // Java: com/google/devtools/build/lib/remote/RemoteRewoundActionSynchronizer.java:389 RemoteRewoundActionSynchronizer.lockKeysFor
    fn get_expansion_generating_action_keys(
        &self,
        key: &blaze_actions::ActionLookupData,
        tree: &blaze_actions::Artifact,
    ) -> Vec<blaze_actions::ActionLookupData> {
        use blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionValue;
        let expansion_key = ActionTemplateExpansionValue::key(
            key.get_action_lookup_key().clone(),
            key.get_action_index(),
        );
        let expansion = self
            .graph()
            .get_value(&blaze_skyframe::SkyKey::new(expansion_key))
            .unwrap_or_else(|| panic!("NullPointerException: {tree}"))
            .downcast::<ActionTemplateExpansionValue>()
            .unwrap_or_else(|_| panic!("ClassCastException: ACTION_TEMPLATE_EXPANSION value"));
        expansion.get_generating_action_keys(tree)
    }
}

#[cfg(test)]
mod remote_execution_service_subscriber_tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use blaze_bep::events::buildtool_events::BuildInterruptedEvent;
    use blaze_events::EventBus as _;

    use super::RemoteExecutionServiceSubscriber;
    use crate::command_environment::CommandEventBus;

    /// An event the service does not subscribe to.
    #[derive(Debug)]
    struct OtherEvent;
    impl blaze_events::Postable for OtherEvent {}

    /// Not a Java test. One `BuildInterruptedEvent` on the command's event bus reaches the
    /// remote execution service's `onBuildInterrupted` once; another event does not. Not
    /// oracle-checked: the subscription is RemoteExecutionService.java:2090-2091.
    #[test]
    fn blaze_only_remote_execution_service_hears_build_interrupted_once() {
        let calls = Arc::new(AtomicUsize::new(0));
        let bus = CommandEventBus::default();
        let counted = calls.clone();
        bus.register(Arc::new(RemoteExecutionServiceSubscriber {
            on_build_interrupted: Box::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
            }),
        }));
        bus.post(Arc::new(OtherEvent));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        bus.post(Arc::new(BuildInterruptedEvent));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
