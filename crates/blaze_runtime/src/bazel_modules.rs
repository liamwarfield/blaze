//! The modules of `Bazel.BAZEL_MODULES`, in that order, with their option suppliers and the
//! commands and info items they register in `serverInit`.
//!
//! Each module keeps the trait defaults for the Java hooks it overrides; a `PORT:` line on each
//! module says for those hooks where their behaviour is ported (most of it runs with the command
//! that needs it rather than through the module), which allowed skip covers them, or where a
//! command that needs them fails loudly.

use std::sync::Arc;

use blaze_options::OptionsClass;
use blaze_options::definition::OptionsClassRef;

use blaze_optdefs::command::bazel_rules_module::{
    BazelRulesModuleAllCommandGraveyardOptions, BazelRulesModuleBazelBuildGraveyardOptions,
};
use blaze_optdefs::command::bazel_startup_options_module::BazelStartupOptionsModuleOptions;
use blaze_optdefs::command::execution_graph_module::ExecutionGraphModuleExecutionGraphOptions;
use blaze_optdefs::command::execution_options::ExecutionOptions;
use blaze_optdefs::command::local_diff_awareness::LocalDiffAwarenessOptions;
use blaze_optdefs::command::memory_pressure_options::MemoryPressureOptions;
use blaze_optdefs::command::output_filtering_module::OutputFilteringModuleOptions;
use blaze_optdefs::command::workspace_status_action::WorkspaceStatusActionOptions;
use blaze_optdefs::misc::auth_and_tls_options::AuthAndTLSOptions;
use blaze_optdefs::misc::bazel_coverage_report_module::BazelCoverageReportModuleOptions;
use blaze_optdefs::misc::build_event_protocol_options::BuildEventProtocolOptions;
use blaze_optdefs::misc::build_event_service_options::BuildEventServiceOptions;
use blaze_optdefs::misc::build_event_stream_options::BuildEventStreamOptions;
use blaze_optdefs::misc::command_profiler_module::CommandProfilerModuleOptions;
use blaze_optdefs::misc::debugging_options::DebuggingOptions;
use blaze_optdefs::misc::dynamic_execution_options::DynamicExecutionOptions;
use blaze_optdefs::misc::include_scanning_options::IncludeScanningOptions;
use blaze_optdefs::misc::metrics_module::MetricsModuleOptions;
use blaze_optdefs::misc::package_metrics_module::PackageMetricsModuleOptions;
use blaze_optdefs::misc::post_gc_memory_use_recorder::PostGCMemoryUseRecorderGcAfterBuildModuleOptions;
use blaze_optdefs::misc::remote_options::RemoteOptions;
use blaze_optdefs::misc::remote_startup_options::RemoteStartupOptions;
use blaze_optdefs::misc::repository_options::RepositoryOptions;
use blaze_optdefs::misc::sandbox_options::SandboxOptions;
use blaze_optdefs::misc::starlark_debugger_options::StarlarkDebuggerOptions;
use blaze_optdefs::misc::worker_options::WorkerOptions;

use crate::command::BlazeCommand;
use crate::command_environment::CommandEnvironment;
use crate::command_registry::{
    AqueryCommand, BuildCommand, CanonicalizeCommand, ConfigCommand, CoverageCommand,
    CqueryCommand, DumpCommand, FetchCommand, LicenseCommand, MobileInstallCommand, ModCommand,
    PrintActionCommand, QueryCommand, RunCommand, TestCommand, VendorCommand,
};
use crate::info_item::InfoItem;
use crate::module::{AbruptExitException, BlazeModule, OptionsSupplier, ServerBuilder};
use crate::options_result::OptionsParsingResult;

/// `Bazel.BAZEL_MODULES` instantiated (`BlazeRuntime.createBlazeModules`), as `BlazeRuntime`
/// sees them.
///
/// `BlazeRuntime.Builder.build` appends a `DummyMetricsModule` only when no module posts a
/// `BuildMetricsEvent`; `MetricsModule.postsBuildMetricsEvent` returns true, so Bazel's list is
/// used as is.
// DummyMetricsModule is added only when no module posts the BuildMetricsEvent (see above):
// PORT: skipped, not in Bazel's module list: DummyMetricsModule.beforeCommand, DummyMetricsModule.onBuildComplete
// PORT: skipped, not in Bazel's module list: DummyMetricsModule.postsBuildMetricsEvent
// Bazel's main registers no BlazeService (BlazeRuntime.Builder.addBlazeService):
// PORT: skipped, default only (Bazel registers no service): BlazeService.getStartupOptions
// PORT: skipped, default only (Bazel registers no service): BlazeService.getCommonCommandOptions
// PORT: skipped, default only (Bazel registers no service): BlazeService.getCommandOptions
// PORT: skipped (rust-idiom): the modules are built by a literal list, not by reflection over their classes: BlazeRuntime.createBlazeModules
// Java: com/google/devtools/build/lib/bazel/Bazel.java:41 Bazel.BAZEL_MODULES
pub fn bazel_modules() -> Vec<Arc<dyn BlazeModule>> {
    vec![
        Arc::new(BazelStartupOptionsModule),
        // This module is registered early so that profiles are as complete as possible.
        Arc::new(CommandProfilerModule::default()),
        // This module needs to be registered before any module providing a SpawnCache
        // implementation.
        Arc::new(NoSpawnCacheModule),
        // This module needs to be registered before any module that uses the credential cache.
        Arc::new(CredentialModule),
        Arc::new(CommandLogModule::default()),
        Arc::new(MemoryPressureModule),
        Arc::new(ThreadDumpModule),
        Arc::new(SleepPreventionModule),
        Arc::new(SystemSuspensionModule),
        Arc::new(BazelFileSystemModule),
        Arc::new(MobileInstallModule),
        Arc::new(BazelWorkspaceStatusModule),
        Arc::new(BazelDiffAwarenessModule),
        Arc::new(RemoteModule::new()),
        Arc::new(BazelRepositoryModule::default()),
        Arc::new(StarlarkRepositoryDebugModule),
        Arc::new(WorkspaceRuleModule::default()),
        Arc::new(BazelCoverageReportModule),
        Arc::new(StarlarkDebuggerModule::default()),
        Arc::new(CacheHitReportingModule),
        Arc::new(SpawnLogModule),
        Arc::new(BazelLockFileModule),
        Arc::new(OutputFilteringModule),
        Arc::new(WorkerModule),
        Arc::new(CacheFileDigestsModule),
        Arc::new(StandaloneModule),
        Arc::new(SandboxModule::default()),
        Arc::new(BuildSummaryStatsModule),
        Arc::new(DynamicExecutionModule),
        Arc::new(BazelRulesModule),
        Arc::new(BazelStrategyModule),
        Arc::new(NoOpConnectivityModule),
        Arc::new(AllocationTrackerModule),
        Arc::new(PackageMetricsModule::default()),
        Arc::new(ExecutionGraphModule::default()),
        Arc::new(BazelBuiltinCommandModule),
        Arc::new(IncludeScanningModule),
        Arc::new(SkymeldModule),
        Arc::new(SerializationModule),
        // This module needs to be registered after any module submitting tasks with its {@code
        // submit} method.
        Arc::new(BlockWaitingModule::default()),
        // This module needs to come after BlockWaitingModule so that the BES isn't closed until
        // the background tasks maintained by the module have completed.
        Arc::new(BazelBuildEventServiceModule::default()),
        // Modules that are involved in the collection of heap-related metrics of a build. They
        // need to be last in the modules order, so when the GCs happen at the end of the build,
        // we mitigate the risk that objects are still held onto by the other modules.
        Arc::new(PostGCMemoryUseRecorderPostGCMemoryUseRecorderModule),
        Arc::new(PostGCMemoryUseRecorderGcAfterBuildModule::default()),
        Arc::new(MetricsModule::default()),
    ]
}

/// Module providing Bazel's startup options.
// Java: com/google/devtools/build/lib/bazel/BazelStartupOptionsModule.java:25 BazelStartupOptionsModule
pub struct BazelStartupOptionsModule;

impl OptionsSupplier for BazelStartupOptionsModule {
    // Java: com/google/devtools/build/lib/bazel/BazelStartupOptionsModule.java:82 BazelStartupOptionsModule.getStartupOptions
    fn get_startup_options(&self) -> Vec<OptionsClassRef> {
        vec![BazelStartupOptionsModuleOptions::class()]
    }
}

impl BlazeModule for BazelStartupOptionsModule {
    fn name(&self) -> &'static str {
        "BazelStartupOptionsModule"
    }
}

/// Bazel module to record JFR profiles of single invocations with async-profiler (see
/// `crate::command_profiler_module`).
// Java: com/google/devtools/build/lib/profiler/CommandProfilerModule.java:34 CommandProfilerModule
#[derive(Default)]
pub struct CommandProfilerModule(crate::command_profiler_module::CommandProfilerModule);

impl OptionsSupplier for CommandProfilerModule {
    // Java: com/google/devtools/build/lib/profiler/CommandProfilerModule.java:81 CommandProfilerModule.getCommonCommandOptions
    fn get_common_command_options(&self) -> Vec<OptionsClassRef> {
        vec![CommandProfilerModuleOptions::class()]
    }
}

impl BlazeModule for CommandProfilerModule {
    fn name(&self) -> &'static str {
        "CommandProfilerModule"
    }

    // Java: com/google/devtools/build/lib/profiler/CommandProfilerModule.java:92 CommandProfilerModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        self.0.before_command(env);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/profiler/CommandProfilerModule.java:124 CommandProfilerModule.afterCommand
    fn after_command(&self) -> Result<(), AbruptExitException> {
        self.0.after_command();
        Ok(())
    }
}

/// Module providing the "no spawn cache" action context.
/// PORT: registerActionContexts is ported where the executor is prepared: it registers
/// `SpawnCache.NO_CACHE` (`blaze_buildtool::buildtool::execution_tool`).
// Java: com/google/devtools/build/lib/runtime/NoSpawnCacheModule.java:23 NoSpawnCacheModule
pub struct NoSpawnCacheModule;

impl OptionsSupplier for NoSpawnCacheModule {}

impl BlazeModule for NoSpawnCacheModule {
    fn name(&self) -> &'static str {
        "NoSpawnCacheModule"
    }
}

/// A module whose sole purpose is to hold the credential cache which is shared by other
/// modules.
/// PORT: the cache is `blaze_repo_fetch`'s process-wide
/// `credentialhelper::credential_module()` (its users sit below this crate); this module calls
/// its `beforeCommand`.
// Java: com/google/devtools/build/lib/authandtls/credentialhelper/CredentialModule.java:31 CredentialModule
pub struct CredentialModule;

impl OptionsSupplier for CredentialModule {
    // Java: com/google/devtools/build/lib/authandtls/credentialhelper/CredentialModule.java:56 CredentialModule.getCommonCommandOptions
    fn get_common_command_options(&self) -> Vec<OptionsClassRef> {
        vec![AuthAndTLSOptions::class()]
    }
}

impl BlazeModule for CredentialModule {
    fn name(&self) -> &'static str {
        "CredentialModule"
    }

    // Java: com/google/devtools/build/lib/authandtls/credentialhelper/CredentialModule.java:61 CredentialModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        // The options are common to every command (getCommonCommandOptions above).
        if let Some(auth_and_tls_options) = env.get_options().get_options::<AuthAndTLSOptions>() {
            blaze_repo_fetch::authandtls::credentialhelper::credential_module().before_command(
                env.get_command_name(),
                auth_and_tls_options.credential_helper_cache_timeout,
            );
        }
        Ok(())
    }
}

/// This module logs complete stdout / stderr output of Bazel to a local file.
// Java: com/google/devtools/build/lib/runtime/CommandLogModule.java:34 CommandLogModule
#[derive(Default)]
pub struct CommandLogModule {
    /// `env`: what `commandComplete` reports to (its reporter), between `beforeCommand` and
    /// `commandComplete`.
    env: parking_lot::Mutex<Option<Arc<blaze_events::Reporter>>>,
    /// `logOutputStream`: the open `command.log` of the running command, if it writes one.
    log_output_stream: parking_lot::Mutex<Option<Arc<dyn blaze_events::OutputStream>>>,
}

impl OptionsSupplier for CommandLogModule {}

impl BlazeModule for CommandLogModule {
    fn name(&self) -> &'static str {
        "CommandLogModule"
    }

    // Java: com/google/devtools/build/lib/runtime/CommandLogModule.java:41 CommandLogModule.serverInit
    fn server_init(
        &self,
        _startup_options: &OptionsParsingResult,
        builder: &mut ServerBuilder,
    ) -> Result<(), AbruptExitException> {
        let item: Arc<dyn InfoItem> =
            Arc::new(crate::commands::info::module_items::CommandLogInfoItem::new());
        builder.add_info_items([item]);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/runtime/CommandLogModule.java:46 CommandLogModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        *self.env.lock() = Some(env.get_reporter().clone());
        Ok(())
    }

    // Java: com/google/devtools/build/lib/runtime/CommandLogModule.java:51 CommandLogModule.getOutputListener
    fn get_output_listener(&self, env: &CommandEnvironment) -> Option<blaze_events::OutErr> {
        use blaze_events::EventHandler as _;
        let common_options = env
            .get_options()
            .get_options::<blaze_optdefs::command::common_command_options::CommonCommandOptions>()
            .expect("CommonCommandOptions");
        if !common_options.redirect_local_instrumentation_output_writes {
            // When instrumentation output are locally written, we need to unlink old local
            // command log from previous build, if present.
            let command_log = get_command_log_path(env.get_output_base());
            if let Err(io_exception) = command_log.delete() {
                env.get_reporter()
                    .handle(&blaze_events::Event::warn(format!(
                        "Unable to delete command log: {}",
                        java_io_message(&io_exception)
                    )));
            }
        }

        if common_options.write_command_log && env.get_command_name() != "clean" {
            // Java: com/google/devtools/build/lib/runtime/BlazeRuntime.java:1645 BlazeRuntime.getInstrumentationOutputFactory
            let command_log_output = env
                .get_runtime()
                .get_instrumentation_output_factory()
                .create_instrumentation_output(
                    "command_log",
                    &blaze_vfs::PathFragment::create("command.log"),
                    crate::instrumentation_output_factory::DestinationRelativeTo::OUTPUT_BASE,
                    &crate::instrumentation_output_factory::InstrumentationOutputEnv::of(env),
                    &mut |m| env.get_reporter().handle(&blaze_events::Event::warn(m)),
                    /* append= */ Some(false),
                    /* internal= */ Some(true),
                );
            match command_log_output.create_output_stream() {
                Ok(stream) => {
                    let log_output_stream: Arc<dyn blaze_events::OutputStream> =
                        Arc::new(blaze_events::io::WriteOutputStream::new(stream));
                    *self.log_output_stream.lock() = Some(log_output_stream.clone());
                    return Some(blaze_events::OutErr::create(
                        log_output_stream.clone(),
                        log_output_stream,
                    ));
                }
                Err(io_exception) => {
                    env.get_reporter()
                        .handle(&blaze_events::Event::warn(format!(
                            "Unable to open command log: {}",
                            java_io_message(&io_exception)
                        )));
                }
            }
        }
        None
    }

    // Java: com/google/devtools/build/lib/runtime/CommandLogModule.java:62 CommandLogModule.commandComplete
    fn command_complete(&self) {
        let local_env = self.env.lock().take();
        if let Some(log_output_stream) = self.log_output_stream.lock().take() {
            let closed = log_output_stream
                .flush()
                .and_then(|()| log_output_stream.close());
            if let Err(e) = closed {
                blaze_util::server_logger::warning(
                    "com.google.devtools.build.lib.runtime.CommandLogModule",
                    "commandComplete",
                    "I/O exception closing log",
                    Some(&format!("java.io.IOException: {}", java_io_message(&e))),
                );
                let msg = format!("I/O exception closing log: {}", java_io_message(&e));
                match local_env {
                    Some(reporter) => {
                        use blaze_events::EventHandler as _;
                        reporter.handle(&blaze_events::Event::error(msg));
                    }
                    None => blaze_events::io::system_err_println(&msg),
                }
            }
            // finally { logOutputStream = null; }: taken above.
        }
    }
}

/// `IOException.getMessage()`: Blaze's file system errors already carry Java's message; plain OS
/// errors lose Rust's " (os error N)" suffix.
pub(crate) fn java_io_message(e: &std::io::Error) -> String {
    let text = e.to_string();
    match text.rfind(" (os error ") {
        Some(i) if e.raw_os_error().is_some() => text[..i].to_string(),
        _ => text,
    }
}

/// For a given output_base directory, returns the command log file path.
// Java: com/google/devtools/build/lib/runtime/CommandLogModule.java:58 CommandLogModule.getCommandLogPath
fn get_command_log_path(output_base: &blaze_vfs::Path) -> blaze_vfs::Path {
    output_base.get_relative_str("command.log")
}

/// Module that tracks memory pressure.
// PORT: the JVM's trigger is not ported: Java's HighWaterMarkLimiter acts on a MemoryPressureEvent, which MemoryPressureListener builds from the JVM's tenured-space GC notifications (JVM only). Blaze has a limiter of its own with a trigger that has no Java counterpart (blaze_sky_top high_water_mark_limiter.rs), which reads the command's MemoryPressureOptions through SkyframeExecutor::memory_pressure_options (MemoryPressureModule.java:46): MemoryPressureModule.beforeCommand HighWaterMarkLimiter.<init> HighWaterMarkLimiter.handle
// PORT: no-op: afterCommand and onCrash post MemoryPressureStats (MemoryPressureModule.java:76-87), which nothing subscribes to at the pin (no method in src/main/java takes a MemoryPressureStats event): MemoryPressureModule.afterCommand MemoryPressureModule.onCrash MemoryPressureModule.postStats
// Java: com/google/devtools/build/lib/runtime/MemoryPressureModule.java:31 MemoryPressureModule
pub struct MemoryPressureModule;

impl OptionsSupplier for MemoryPressureModule {
    // Java: com/google/devtools/build/lib/runtime/MemoryPressureModule.java:39 MemoryPressureModule.getCommonCommandOptions
    fn get_common_command_options(&self) -> Vec<OptionsClassRef> {
        vec![MemoryPressureOptions::class()]
    }
}

impl BlazeModule for MemoryPressureModule {
    fn name(&self) -> &'static str {
        "MemoryPressureModule"
    }
}

/// A module that dumps thread stacks (see `crate::thread_dump_module`).
// Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:56 ThreadDumpModule
pub struct ThreadDumpModule;

impl OptionsSupplier for ThreadDumpModule {}

impl BlazeModule for ThreadDumpModule {
    fn name(&self) -> &'static str {
        "ThreadDumpModule"
    }

    // Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:64 ThreadDumpModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        crate::thread_dump_module::ThreadDumpModule.before_command(env)
    }

    // Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:160 ThreadDumpModule.afterCommand
    fn after_command(&self) -> Result<(), AbruptExitException> {
        crate::thread_dump_module::ThreadDumpModule.after_command();
        Ok(())
    }
}

/// Blaze module to prevent the system from sleeping while Blaze is running.
/// PORT: skipped, macOS and Windows only (beforeCommand, afterCommand).
// Java: com/google/devtools/build/lib/platform/SleepPreventionModule.java:23 SleepPreventionModule
pub struct SleepPreventionModule;

impl OptionsSupplier for SleepPreventionModule {}

impl BlazeModule for SleepPreventionModule {
    fn name(&self) -> &'static str {
        "SleepPreventionModule"
    }
}

/// Monitors system suspension events.
/// PORT: skipped, macOS only (beforeCommand, afterCommand hold the reporter for the
/// suspension callback; `portable_start_suspend_monitoring` is empty on Linux).
// Java: com/google/devtools/build/lib/platform/SystemSuspensionModule.java:26 SystemSuspensionModule
pub struct SystemSuspensionModule;

impl OptionsSupplier for SystemSuspensionModule {}

impl BlazeModule for SystemSuspensionModule {
    fn name(&self) -> &'static str {
        "SystemSuspensionModule"
    }
}

/// Module to provide a `FileSystem` instance that uses `SHA256` as the default hash function, or
/// else what's specified by `-Dbazel.DigestFunction`.
/// PORT: getFileSystem is in `BlazeRuntime::new_runtime` (the Unix file system with the hash
/// function of `--digest_function` and `--unix_digest_hash_attribute_name`).
// Java: com/google/devtools/build/lib/bazel/BazelFileSystemModule.java:46 BazelFileSystemModule
pub struct BazelFileSystemModule;

impl OptionsSupplier for BazelFileSystemModule {}

impl BlazeModule for BazelFileSystemModule {
    fn name(&self) -> &'static str {
        "BazelFileSystemModule"
    }
}

/// Module for mobile_install.
// Java: com/google/devtools/build/lib/runtime/mobileinstall/MobileInstallModule.java:23 MobileInstallModule
pub struct MobileInstallModule;

impl OptionsSupplier for MobileInstallModule {}

impl BlazeModule for MobileInstallModule {
    fn name(&self) -> &'static str {
        "MobileInstallModule"
    }

    // Java: com/google/devtools/build/lib/runtime/mobileinstall/MobileInstallModule.java:25 MobileInstallModule.serverInit
    fn server_init(
        &self,
        _startup_options: &OptionsParsingResult,
        builder: &mut ServerBuilder,
    ) -> Result<(), AbruptExitException> {
        let commands: [Arc<dyn BlazeCommand>; 1] = [Arc::new(MobileInstallCommand)];
        builder.add_commands(commands);
        Ok(())
    }
}

/// Provides information about the workspace (e.g. source control context, current machine,
/// current user, etc).
/// PORT: workspaceInit (the `WorkspaceStatusAction` factory) and registerActionContexts are
/// ported with the analysis services and the command's execution setup
/// (`blaze_analysis::analysis_services`, `blaze_sky_top::execution_phase`).
// Java: com/google/devtools/build/lib/bazel/BazelWorkspaceStatusModule.java:73 BazelWorkspaceStatusModule
// PORT: skipped, the factory is made where it is used (blaze_analysis analysis_services): BazelWorkspaceStatusModule.workspaceInit
pub struct BazelWorkspaceStatusModule;

impl OptionsSupplier for BazelWorkspaceStatusModule {
    // Java: com/google/devtools/build/lib/bazel/BazelWorkspaceStatusModule.java:324 BazelWorkspaceStatusModule.getCommandOptions
    fn get_command_options(&self, command_name: &str) -> Vec<OptionsClassRef> {
        if command_name == "build" {
            vec![WorkspaceStatusActionOptions::class()]
        } else {
            vec![]
        }
    }
}

impl BlazeModule for BazelWorkspaceStatusModule {
    fn name(&self) -> &'static str {
        "BazelWorkspaceStatusModule"
    }
}

/// Provides the `DiffAwareness` implementations available to Bazel.
/// PORT: skipped, incremental (workspaceInit registers the `--watchfs` diff awareness).
// Java: com/google/devtools/build/lib/bazel/BazelDiffAwarenessModule.java:28 BazelDiffAwarenessModule
pub struct BazelDiffAwarenessModule;

impl OptionsSupplier for BazelDiffAwarenessModule {
    // Java: com/google/devtools/build/lib/bazel/BazelDiffAwarenessModule.java:37 BazelDiffAwarenessModule.getCommonCommandOptions
    fn get_common_command_options(&self) -> Vec<OptionsClassRef> {
        vec![LocalDiffAwarenessOptions::class()]
    }
}

impl BlazeModule for BazelDiffAwarenessModule {
    fn name(&self) -> &'static str {
        "BazelDiffAwarenessModule"
    }

    // Java: com/google/devtools/build/lib/bazel/BazelDiffAwarenessModule.java:30 BazelDiffAwarenessModule.workspaceInit
    fn workspace_init(
        &self,
        _directories: &crate::directories::BlazeDirectories,
        builder: &mut crate::workspace::WorkspaceBuilder,
    ) {
        // Order here is important - LocalDiffAwareness creation always succeeds, so it must be
        // last.
        builder.add_diff_awareness_factory(Arc::new(
            blaze_sky_loading::diff_awareness::LocalDiffAwarenessFactory::new(Vec::new()),
        ));
    }
}

/// RemoteModule provides distributed cache and remote execution for Bazel.
/// PORT: not ported (serverInit's "remote" build event artifact uploader factory and repository
/// remote helpers factory; globalInit, getFileSystemForBuildArtifacts, workspaceInit,
/// the afterAnalysis hooks, registerSpawnStrategies,
/// registerActionContexts, executorInit, getOutputService). The module only acts when a disk
/// cache, remote cache, remote executor, remote output service or remote downloader is
/// requested, and each of those fails loudly (`crate::unported_options` and
/// `blaze_exec::exec::executor_setup`, which gets the command's `RemoteOptions`).
// Java: com/google/devtools/build/lib/remote/RemoteModule.java:139 RemoteModule
pub struct RemoteModule {
    /// `Options.getDefaults(BuildRequestOptions.class).jobs`: the size of the module's
    /// `executorService`.
    ///
    /// PORT: the pool itself is created by `blaze_remote::remote_module` for the commands that
    /// use it; the constructor keeps Java's computation, which converts the `--jobs` default
    /// (`auto`, `HOST_CPUS`) and so determines (and logs) the local host capacity while the
    /// modules are created, before "Starting Bazel server" (oracle java.log, 2026-12-02).
    #[allow(dead_code)]
    default_jobs: i32,
    /// Java `blockWaitingModule`.
    block_waiting_module: std::sync::OnceLock<Arc<BlockWaitingModule>>,
    /// What `afterCommand` reads of the command's `env` (Java keeps the `env` of
    /// `beforeCommand` in a field; the Rust hook has none).
    after_command_state:
        parking_lot::Mutex<Option<crate::commands::build::build_remote::RemoteAfterCommandState>>,
}

impl RemoteModule {
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:192 RemoteModule.<init>
    pub fn new() -> RemoteModule {
        let default_jobs = blaze_options::Options::<
            blaze_optdefs::command::build_request_options::BuildRequestOptions,
        >::get_defaults()
        .jobs;
        RemoteModule {
            default_jobs,
            block_waiting_module: std::sync::OnceLock::new(),
            after_command_state: parking_lot::Mutex::new(None),
        }
    }
}

impl OptionsSupplier for RemoteModule {
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:206 RemoteModule.getStartupOptions
    fn get_startup_options(&self) -> Vec<OptionsClassRef> {
        vec![RemoteStartupOptions::class()]
    }

    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1341 RemoteModule.getCommonCommandOptions
    fn get_common_command_options(&self) -> Vec<OptionsClassRef> {
        vec![RemoteOptions::class(), AuthAndTLSOptions::class()]
    }
}

impl BlazeModule for RemoteModule {
    fn name(&self) -> &'static str {
        "RemoteModule"
    }

    /// In the dispatcher's loop over the modules, in this module's place: its events (the
    /// "Invocation ID" line) go to the stored handler that is replayed once the UI is set up,
    /// and a crash here comes before the command's output is set up.
    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:403 RemoteModule.beforeCommand
    fn before_command(
        &self,
        env: &mut CommandEnvironment,
    ) -> Result<(), crate::module::AbruptExitException> {
        // blockWaitingModule = checkNotNull(runtime.getBlazeModule(BlockWaitingModule.class))
        // PORT: Java looks the module up in workspaceInit; Blaze's hook has no runtime
        // (BlazeModule::workspace_init), so the first beforeCommand does.
        // Java: com/google/devtools/build/lib/remote/RemoteModule.java:397 RemoteModule.workspaceInit
        if self.block_waiting_module.get().is_none() {
            let block_waiting_module = env
                .get_runtime()
                .get_blaze_module::<BlockWaitingModule>()
                .expect("NullPointerException: runtime.getBlazeModule(BlockWaitingModule.class)");
            let _ = self.block_waiting_module.set(block_waiting_module);
        }
        // this.env = env
        *self.after_command_state.lock() =
            Some(crate::commands::build::build_remote::remote_after_command_state(env));
        crate::commands::build::build_remote::dispatcher_before_command(env)
    }

    // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1098 RemoteModule.afterCommand
    fn after_command(&self) -> Result<(), crate::module::AbruptExitException> {
        let block_waiting_module = self
            .block_waiting_module
            .get()
            .expect("NullPointerException: blockWaitingModule must not be null");
        // Some cleanup tasks must wait until every other BlazeModule's afterCommand() has run, as
        // otherwise we might interfere with asynchronous remote downloads that are in progress.
        // PORT: Java submits the task (BlockWaitingModule.submit starts it at once) before it sets
        // lastRemoteOutputChecker; here the module's afterCommand part runs first and the task is
        // submitted after it. Nothing observable: the task reads none of the fields that part
        // writes.
        if let Some(task) = crate::commands::build::build_remote::take_after_command_task() {
            block_waiting_module.submit(task);
        }
        // lastBuildId = checkNotNull(env).getCommandId().toString(), the delegates' reset and
        // remoteFs.afterCommand().
        let state = self
            .after_command_state
            .lock()
            .take()
            .expect("NullPointerException: env");
        crate::commands::build::build_remote::reset_repo_helpers_and_overlay_fs(state);
        Ok(())
    }
}

/// Adds support for fetching external code.
/// PORT: workspaceInit, getPrecomputedValues and the parts of beforeCommand that only configure
/// the repository functions are ported with the command's executor
/// (`blaze_repo_rules::setup::prepare_repository_functions_with`, called by
/// `blaze_sky_top::skyframe_executor::SkyframeExecutor::create`); the checks and exits of
/// beforeCommand are this module's (`before_command`).
// Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:127 BazelRepositoryModule
#[derive(Default)]
pub struct BazelRepositoryModule {
    /// One for the server: `beforeCommand` sets its paths on every command, and its repo
    /// contents cache holds the shared lock from `beforeCommand` to `afterCommand`.
    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:137 BazelRepositoryModule.repositoryCache
    repository_cache: parking_lot::Mutex<blaze_repo_fetch::cache::RepositoryCache>,
    /// The output base of the server whose command this module's `beforeCommand` began: it keys
    /// the command's downloads (`blaze_repo_rules::setup::set_command_downloads`), and
    /// `afterCommand`, which has no command environment, removes them by it.
    command_output_base: parking_lot::Mutex<Option<blaze_vfs::Path>>,
    /// Java `builtinModules`: the built-in modules given at construction; `None` until
    /// `workspaceInit` takes `ModuleFileFunction.getBuiltinModules()`.
    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:172 BazelRepositoryModule.builtinModules
    builtin_modules: Option<crate::workspace::BuiltinModules>,
}

impl BazelRepositoryModule {
    /// `new BazelRepositoryModule(builtinModules)` (`@VisibleForTesting`): the modules
    /// `ModuleFileFunction` treats as built-in, in place of Bazel's.
    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:177 BazelRepositoryModule.<init>
    pub fn with_builtin_modules(builtin_modules: crate::workspace::BuiltinModules) -> Self {
        BazelRepositoryModule {
            builtin_modules: Some(builtin_modules),
            ..BazelRepositoryModule::default()
        }
    }
}

impl OptionsSupplier for BazelRepositoryModule {
    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:781 BazelRepositoryModule.getCommonCommandOptions
    fn get_common_command_options(&self) -> Vec<OptionsClassRef> {
        vec![RepositoryOptions::class()]
    }
}

impl BlazeModule for BazelRepositoryModule {
    fn name(&self) -> &'static str {
        "BazelRepositoryModule"
    }

    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:271 BazelRepositoryModule.initializeRuleClasses
    fn initialize_rule_classes(
        &self,
        builder: &mut blaze_sky_top::rule_class_providers::ConfiguredRuleClassProviderBuilder,
    ) {
        // new RepositoryBootstrap(new StarlarkRepositoryModule())
        builder.add_starlark_bootstrap(Arc::new(
            blaze_repo_rules::registration::add_repository_module_toplevels,
        ));
    }

    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:206 BazelRepositoryModule.serverInit
    fn server_init(
        &self,
        _startup_options: &OptionsParsingResult,
        builder: &mut ServerBuilder,
    ) -> Result<(), AbruptExitException> {
        let fetch: [Arc<dyn BlazeCommand>; 1] = [Arc::new(FetchCommand)];
        builder.add_commands(fetch);
        let mod_: [Arc<dyn BlazeCommand>; 1] = [Arc::new(ModCommand)];
        builder.add_commands(mod_);
        let vendor: [Arc<dyn BlazeCommand>; 1] = [Arc::new(VendorCommand)];
        builder.add_commands(vendor);
        // PORT: Java passes the module's RepositoryCache; the info item reads the repository
        // cache path itself.
        let item: Arc<dyn InfoItem> =
            Arc::new(crate::commands::info::module_items::RepositoryCacheInfoItem::new());
        builder.add_info_items([item]);
        Ok(())
    }

    /// The repository functions and the repo contents cache path are set up with the command's
    /// executor (see the type's doc); the built-in modules of its `ModuleFileFunction` are
    /// chosen here.
    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:214 BazelRepositoryModule.workspaceInit
    fn workspace_init(
        &self,
        _directories: &crate::directories::BlazeDirectories,
        builder: &mut crate::workspace::WorkspaceBuilder,
    ) {
        builder.allow_external_repositories(true);
        // if (builtinModules == null) builtinModules = ModuleFileFunction.getBuiltinModules();
        // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:228 BazelRepositoryModule.workspaceInit
        let builtin_modules = self
            .builtin_modules
            .clone()
            .unwrap_or_else(blaze_bzlmod::skyframe::config::builtin_modules);
        // moduleFileFunction = new ModuleFileFunction(..., builtinModules);
        // builder.addSkyFunction(SkyFunctions.MODULE_FILE, moduleFileFunction).
        // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:232 BazelRepositoryModule.workspaceInit
        builder.set_module_file_function_builtin_modules(builtin_modules);
    }

    /// The checks and exits of `beforeCommand`, in its order: the scale of the repository
    /// timeouts; the paths of the repository cache and of the repo contents cache, and the
    /// checks of the latter; the repo contents cache's shared lock (released by `afterCommand`)
    /// and its garbage collection idle task; the netrc credentials, the downloader config and the
    /// credential helpers, which are left for the command's executors
    /// (`blaze_repo_rules::setup::set_command_downloads`); the symlinks under the external
    /// directory; the registries' mirrors.
    ///
    /// PORT: the rest of `beforeCommand` (the download manager's other settings, the overrides,
    /// the values the functions read) is made with the command's executor
    /// (`blaze_repo_rules::setup::prepare_repository_functions_with`).
    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:276 BazelRepositoryModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        use crate::commands::info::module_items::RepositoryCacheInfoItem;
        use blaze_repo_rules::setup;
        // Removed first on every command, so that no command reads what an earlier command's
        // beforeCommand made (see setup::set_command_downloads).
        let output_base = env.get_output_base().clone();
        setup::set_command_downloads(&output_base, None);
        *self.command_output_base.lock() = Some(output_base);
        let Some(repo_options) = env.get_options().get_options::<RepositoryOptions>() else {
            return Ok(());
        };
        let reporter: Arc<dyn blaze_events::EventHandler> = env.get_reporter().clone();
        let timeout_scaling = setup::repository_timeout_scaling(&repo_options, &*reporter);
        // Note that the repo contents cache stuff has to happen _after_ the repo cache stuff,
        // because the specific settings about the repo contents cache might overwrite the repo
        // cache settings.
        let mut repository_cache = self.repository_cache.lock();
        // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:323 BazelRepositoryModule.beforeCommand
        repository_cache.set_path(RepositoryCacheInfoItem::get_repository_cache_path(env));
        if let Some(p) = &repo_options.repo_contents_cache {
            // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:336 BazelRepositoryModule.beforeCommand
            repository_cache
                .get_repo_contents_cache_mut()
                .set_path(RepositoryCacheInfoItem::to_path(p.get(), env));
        }
        setup::check_repo_contents_cache_path(
            &mut repository_cache,
            env.get_output_base(),
            env.get_workspace(),
        )
        .map_err(repository_setup_exit)?;
        let repo_contents_cache_path = repository_cache
            .get_repo_contents_cache()
            .get_path()
            .cloned();
        // repositoryCache.getRepoContentsCache().isEnabled(): it has a path.
        // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:403 BazelRepositoryModule.beforeCommand
        if let Some(repo_contents_cache_path) = &repo_contents_cache_path {
            {
                let _profile = blaze_util::profiler::Profiler::instance().profile(
                    blaze_util::profiler::ProfilerTask::REPO_CACHE_GC_WAIT,
                    "waiting to acquire repo cache lock",
                );
                if repository_cache
                    .get_repo_contents_cache_mut()
                    .acquire_shared_lock()
                    .is_err()
                {
                    return Err(detailed_exit_code(
                        "could not acquire lock on repo contents cache",
                        ExternalRepositoryCode::BadRepoContentsCache,
                    ));
                }
            }
            env.add_idle_task(Arc::new(
                crate::idle_tasks::RepoContentsCacheGcIdleTask::create(
                    repo_contents_cache_path.clone(),
                    repo_options.repo_contents_cache_gc_max_age,
                    repo_options.repo_contents_cache_gc_idle_delay,
                ),
            ));
        }
        drop(repository_cache);
        // AuthAndTLSOptions are a common command option (CredentialModule's), as in Java, which
        // reads them without a null check.
        let auth_and_tls_options = env
            .get_options()
            .get_options::<AuthAndTLSOptions>()
            .expect("AuthAndTLSOptions: a common command option of CredentialModule");
        let downloads = match setup::prepare_command_downloads(
            &repo_options,
            &auth_and_tls_options,
            env.get_client_env(),
            env.get_workspace(),
            env.get_directories().get_working_directory(),
            env.get_directories().get_install_base(),
            env.get_output_base().get_file_system(),
            reporter.clone(),
            timeout_scaling,
        ) {
            Ok(downloads) => downloads,
            Err(setup::CommandDownloadsError::Thrown(e)) => return Err(repository_setup_exit(e)),
            // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:475 BazelRepositoryModule.beforeCommand
            Err(setup::CommandDownloadsError::CredentialHelper(e)) => {
                env.get_blaze_module_environment()
                    .exit(repository_setup_exit(e));
                return Ok(());
            }
        };
        // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:560 BazelRepositoryModule.beforeCommand
        if let Some(workspace) = env.get_workspace().cloned() {
            use blaze_events::EventHandler as _;
            let external_root = env
                .get_output_base()
                .get_relative(&blaze_cmdline::label_constants::EXTERNAL_PATH_PREFIX);
            let vendor_directory: Option<blaze_vfs::Path> = repo_options
                .vendor_directory
                .as_ref()
                .map(|vendor_directory| workspace.get_relative(vendor_directory.get()));
            // Both vendoring and the local and remote repo contents cache rely on certain
            // symlinks at predictable locations to allow symlinks in external repos to be portable
            // (in particular, relative).
            // `externalRoot.getFileSystem() instanceof RemoteExternalOverlayFileSystem`: the
            // overlay (--experimental_remote_repo_contents_cache) registers itself as the
            // materializer when the runtime creates it as the file system of the output base
            // (runtime.rs, RemoteModule.getFileSystemForBuildArtifacts).
            // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:569 BazelRepositoryModule.beforeCommand
            if vendor_directory.is_some()
                || repo_contents_cache_path.is_some()
                || blaze_repo_rules::repository::remote_helpers::remote_repo_materializer()
                    .is_some()
            {
                if let Err(e) = blaze_repo_fetch::fs_utils::ensure_symbolic_link(
                    &external_root.get_child(
                        blaze_repo_rules::repository::repository_utils::WORKSPACE_SYMLINK_NAME,
                    ),
                    workspace.as_fragment(),
                ) {
                    let message = blaze_repo_fetch::errors::IoException::from(e).get_message();
                    env.get_reporter()
                        .handle(&blaze_events::Event::error(message.clone()));
                    env.get_blaze_module_environment().exit(detailed_exit_code(
                        &format!(
                            "Failed to create symlink to workspace under external directory: {}",
                            message
                        ),
                        ExternalRepositoryCode::SymlinkingFailed,
                    ));
                }
            }
            if let Some(vendor_directory) = &vendor_directory {
                // TODO: The same vendor directory may be used concurrently with multiple output
                //  bases, which can cause conflicts that currently go undetected.
                // PORT: skipped, Windows only (the <external>/bazel-external junction).
                if let Err(e) = blaze_repo_fetch::fs_utils::ensure_symbolic_link(
                    &vendor_directory.get_relative_str(
                        blaze_bzlmod_model::vendor_manager::EXTERNAL_ROOT_SYMLINK_NAME,
                    ),
                    external_root.as_fragment(),
                ) {
                    let message = blaze_repo_fetch::errors::IoException::from(e).get_message();
                    env.get_reporter()
                        .handle(&blaze_events::Event::error(message.clone()));
                    env.get_blaze_module_environment().exit(detailed_exit_code(
                        &format!(
                            "Failed to create symlink to external repo root under vendor \
                             directory: {}",
                            message
                        ),
                        ExternalRepositoryCode::SymlinkingFailed,
                    ));
                }
            }
        }
        // The registries' mirrors (BazelRepositoryModule.java:618-652; blaze_bzlmod config.rs).
        if let Err(e) = blaze_bzlmod::skyframe::config::registries_and_module_mirrors(&repo_options)
        {
            let code = ExternalRepositoryCode::from_str_name(e.code)
                .expect("the check of --module_mirrors names an ExternalRepository code");
            return Err(detailed_exit_code(&e.message, code));
        }
        setup::set_command_downloads(env.get_output_base(), Some(downloads));
        // PORT: skipped (cannot occur): reading RegistryFunction.LAST_INVALIDATION back from the
        // graph (BazelRepositoryModule.java:666-675) is done with the executor (blaze_sky_top
        // incremental.rs, last_registry_invalidation); Java's catch around it (:676-679) has
        // nothing to catch here, as the in-memory graph's lookup of an existing value cannot be
        // interrupted (Java's own comment at :677 says Bazel never throws it).
        Ok(())
    }

    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:731 BazelRepositoryModule.afterCommand
    fn after_command(&self) -> Result<(), AbruptExitException> {
        let mut repository_cache = self.repository_cache.lock();
        let result = if repository_cache.get_repo_contents_cache().is_enabled()
            && repository_cache
                .get_repo_contents_cache_mut()
                .release_shared_lock()
                .is_err()
        {
            Err(detailed_exit_code(
                "could not release lock on repo contents cache",
                ExternalRepositoryCode::BadRepoContentsCache,
            ))
        } else {
            Ok(())
        };
        // Removed at the end of every command, also one whose beforeCommand failed (the
        // dispatcher runs every module's afterCommand on its early exit, dispatcher.rs
        // after_command_on_early_exit), so that no later command reads them.
        if let Some(output_base) = self.command_output_base.lock().take() {
            blaze_repo_rules::setup::set_command_downloads(&output_base, None);
        }
        result
    }
}

use blaze_protos::failure_details::external_repository::Code as ExternalRepositoryCode;

/// The `AbruptExitException` of a check of `beforeCommand` that the runtime's module shares
/// with the executor's setup (`blaze_repo_rules::setup`): `detailedExitCode(message, code)`.
fn repository_setup_exit(e: blaze_repo_rules::setup::RepositorySetupError) -> AbruptExitException {
    let code = e
        .code
        .and_then(ExternalRepositoryCode::from_str_name)
        .expect("the checks of beforeCommand name an ExternalRepository code");
    detailed_exit_code(&e.message, code)
}

/// `new AbruptExitException(BazelRepositoryModule.detailedExitCode(message, code))`.
// Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:181 BazelRepositoryModule.detailedExitCode
fn detailed_exit_code(message: &str, code: ExternalRepositoryCode) -> AbruptExitException {
    use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
    AbruptExitException::new(crate::exit_code::DetailedExitCode::of(FailureDetail {
        message: message.to_string(),
        category: Some(Category::ExternalRepository(
            failure_details::ExternalRepository { code: code as i32 },
        )),
    }))
}

/// Module for the Starlark repository debugger: reports back the place an external repository
/// was defined, if requested by some error involving that repository
/// (`crate::bzlmod_cycle_reporters::StarlarkRepositoryDebugSubscriber`).
/// PORT: afterCommand only drops the module's per-command state, which lives in the subscriber
/// (dropped with the command's event bus).
// Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryDebugModule.java:31 StarlarkRepositoryDebugModule
pub struct StarlarkRepositoryDebugModule;

impl OptionsSupplier for StarlarkRepositoryDebugModule {}

impl BlazeModule for StarlarkRepositoryDebugModule {
    fn name(&self) -> &'static str {
        "StarlarkRepositoryDebugModule"
    }

    // Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryDebugModule.java:37 StarlarkRepositoryDebugModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        let subscriber = Arc::new(
            crate::bzlmod_cycle_reporters::StarlarkRepositoryDebugSubscriber::new(
                env.get_reporter().clone(),
            ),
        );
        env.get_event_bus().register(subscriber);
        Ok(())
    }
}

/// A module for logging workspace rule events.
// Java: com/google/devtools/build/lib/bazel/debug/WorkspaceRuleModule.java:35 WorkspaceRuleModule
#[derive(Default)]
pub struct WorkspaceRuleModule {
    /// `outFileStream`.
    out_file_stream: parking_lot::Mutex<Option<Arc<WorkspaceLogStream>>>,
}

type WorkspaceLogStream =
    blaze_exec::exec::io::asynchronous_message_output_stream::AsynchronousMessageOutputStream<
        blaze_protos::workspace_log::WorkspaceEvent,
    >;

/// The `@Subscribe` half of [`WorkspaceRuleModule`].
struct WorkspaceRuleSubscriber {
    out_file_stream: Arc<WorkspaceLogStream>,
}

impl blaze_events::EventBus for WorkspaceRuleSubscriber {
    // Java: com/google/devtools/build/lib/bazel/debug/WorkspaceRuleModule.java:91 WorkspaceRuleModule.workspaceRuleEventReceived
    fn post(&self, event: Arc<dyn blaze_events::Postable>) {
        let event: &dyn std::any::Any = event.as_ref();
        if let Some(event) =
            event.downcast_ref::<blaze_repo_rules::workspace_rule_event::WorkspaceRuleEvent>()
        {
            self.out_file_stream.write(event.get_log_event());
        }
    }
}

// Java: com/google/devtools/build/lib/bazel/debug/WorkspaceRuleModule.java:98 WorkspaceRuleModule.createDetailedExitCode
fn workspace_rule_log_exit(
    message: &str,
    code: blaze_protos::failure_details::workspaces::Code,
) -> AbruptExitException {
    use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
    AbruptExitException::new(crate::exit_code::DetailedExitCode::of(FailureDetail {
        message: message.to_string(),
        category: Some(Category::Workspaces(failure_details::Workspaces {
            code: code as i32,
        })),
    }))
}

impl OptionsSupplier for WorkspaceRuleModule {
    // Java: com/google/devtools/build/lib/bazel/debug/WorkspaceRuleModule.java:86 WorkspaceRuleModule.getCommonCommandOptions
    fn get_common_command_options(&self) -> Vec<OptionsClassRef> {
        vec![DebuggingOptions::class()]
    }
}

impl BlazeModule for WorkspaceRuleModule {
    fn name(&self) -> &'static str {
        "WorkspaceRuleModule"
    }

    // Java: com/google/devtools/build/lib/bazel/debug/WorkspaceRuleModule.java:40 WorkspaceRuleModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        use blaze_events::EventHandler as _;
        let Some(debugging_options) = env.get_options().get_options::<DebuggingOptions>() else {
            env.get_reporter().handle(&blaze_events::Event::error(
                "Installation is corrupt: could not retrieve debugging options",
            ));
            return Ok(());
        };
        let Some(log_file) = debugging_options.workspace_rules_log_file.clone() else {
            return Ok(());
        };
        let path = env.get_working_directory().get_relative(&log_file.0);
        match WorkspaceLogStream::new_for_path(&path) {
            Ok(stream) => {
                let stream = Arc::new(stream);
                *self.out_file_stream.lock() = Some(stream.clone());
                env.get_event_bus()
                    .register(Arc::new(WorkspaceRuleSubscriber {
                        out_file_stream: stream,
                    }));
            }
            Err(e) => {
                env.get_reporter()
                    .handle(&blaze_events::Event::error(e.to_string()));
                env.get_blaze_module_environment()
                    .exit(workspace_rule_log_exit(
                        "Error initializing workspace rule log file.",
                        blaze_protos::failure_details::workspaces::Code::WorkspacesLogInitializationFailure,
                    ));
                // Java registers the module on the event bus anyway; with no stream, it writes
                // nothing.
            }
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/bazel/debug/WorkspaceRuleModule.java:68 WorkspaceRuleModule.afterCommand
    fn after_command(&self) -> Result<(), AbruptExitException> {
        let Some(stream) = self.out_file_stream.lock().take() else {
            return Ok(());
        };
        // Any AsynchronousMessageOutputStream write failures get rethrown here.
        stream.close().map_err(|e| {
            let message = e.to_string();
            workspace_rule_log_exit(
                if message.is_empty() {
                    "Error writing workspace rule log file."
                } else {
                    &message
                },
                blaze_protos::failure_details::workspaces::Code::WorkspacesLogWriteFailure,
            )
        })
    }
}

/// Adds support for coverage report generation.
/// PORT: getCoverageReportFactory is blaze_analysis'
/// (`bazel::coverage::bazel_coverage_report_module`); the build command asks it for the factory.
// Java: com/google/devtools/build/lib/bazel/coverage/BazelCoverageReportModule.java:42 BazelCoverageReportModule
pub struct BazelCoverageReportModule;

impl OptionsSupplier for BazelCoverageReportModule {
    // Java: com/google/devtools/build/lib/bazel/coverage/BazelCoverageReportModule.java:73 BazelCoverageReportModule.getCommandOptions
    fn get_command_options(&self, command_name: &str) -> Vec<OptionsClassRef> {
        if command_name == "build" {
            vec![BazelCoverageReportModuleOptions::class()]
        } else {
            vec![]
        }
    }
}

impl BlazeModule for BazelCoverageReportModule {
    fn name(&self) -> &'static str {
        "BazelCoverageReportModule"
    }
}

/// Blaze module for setting up Starlark debugging.
///
/// Ruling of 2026-11-26 (option b): starlark-rust instruments a statement for the debugger only
/// when it is compiled with the hook in place (`blaze_starlark::debug`). A kept graph whose .bzl
/// values were compiled with the flag in the other state is discarded when the flag turns on,
/// and again when it turns off, with a line in the server log.
// Java: com/google/devtools/build/lib/starlarkdebug/module/StarlarkDebuggerModule.java:34 StarlarkDebuggerModule
#[derive(Default)]
pub struct StarlarkDebuggerModule {
    /// Whether the code of the kept graph was compiled with the debugger's hook (the flag's
    /// value at the last command that ran with the module).
    graph_instrumented: std::sync::atomic::AtomicBool,
}

impl OptionsSupplier for StarlarkDebuggerModule {
    // Java: com/google/devtools/build/lib/starlarkdebug/module/StarlarkDebuggerModule.java:55 StarlarkDebuggerModule.getCommandOptions
    fn get_command_options(&self, command_name: &str) -> Vec<OptionsClassRef> {
        if command_name == "build" {
            vec![StarlarkDebuggerOptions::class()]
        } else {
            vec![]
        }
    }
}

impl BlazeModule for StarlarkDebuggerModule {
    fn name(&self) -> &'static str {
        "StarlarkDebuggerModule"
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/module/StarlarkDebuggerModule.java:36 StarlarkDebuggerModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        // Conditionally enable debugging
        let build_options = env.get_options().get_options::<StarlarkDebuggerOptions>();
        let enabled = build_options.as_ref().is_some_and(|o| o.debug_starlark);
        self.discard_graph_compiled_otherwise(env, enabled);
        match build_options {
            Some(o) if enabled => {
                initialize_debugging(env, o.debug_server_port, o.verbose_logs, o.reset_analysis)
            }
            _ => disable_debugging(),
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/module/StarlarkDebuggerModule.java:50 StarlarkDebuggerModule.afterCommand
    fn after_command(&self) -> Result<(), AbruptExitException> {
        disable_debugging();
        Ok(())
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/module/StarlarkDebuggerModule.java:62 StarlarkDebuggerModule.blazeShutdown
    fn blaze_shutdown(&self) {
        disable_debugging();
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/module/StarlarkDebuggerModule.java:67 StarlarkDebuggerModule.blazeShutdownOnCrash
    fn blaze_shutdown_on_crash(&self, _exit_code: &crate::exit_code::DetailedExitCode) {
        disable_debugging();
    }
}

impl StarlarkDebuggerModule {
    /// Not in Java (ruling of 2026-11-26): drops the kept graph when its code was compiled with
    /// the debugger flag in the other state.
    fn discard_graph_compiled_otherwise(&self, env: &CommandEnvironment, enabled: bool) {
        use std::sync::atomic::Ordering;
        let was = self.graph_instrumented.swap(enabled, Ordering::SeqCst);
        if was == enabled {
            return;
        }
        let workspace = env.get_blaze_workspace();
        if !workspace.get_incremental_state().has_kept_graph() {
            return;
        }
        blaze_util::server_logger::info(
            "com.google.devtools.build.lib.starlarkdebug.module.StarlarkDebuggerModule",
            "beforeCommand",
            &format!(
                "Discarding the kept Skyframe graph: --experimental_skylark_debug turned {}, \
                 and its Starlark code was compiled {} the debugger's hook",
                if enabled { "on" } else { "off" },
                if enabled { "without" } else { "with" },
            ),
        );
        workspace.reset_evaluator();
    }
}

// Java: com/google/devtools/build/lib/starlarkdebug/module/StarlarkDebuggerModule.java:71 StarlarkDebuggerModule.initializeDebugging
fn initialize_debugging(
    env: &CommandEnvironment,
    debug_port: i32,
    verbose_logs: bool,
    reset_analysis: bool,
) {
    use blaze_events::EventHandler as _;
    let callback: Arc<dyn blaze_starlarkdebug::DebugCallback> = if reset_analysis {
        Arc::new(BreakpointInvalidatingCallback::new(env))
    } else {
        Arc::new(blaze_starlarkdebug::NoopCallback)
    };
    let reporter: Arc<dyn blaze_events::EventHandler> = env.get_reporter().clone();
    // new ServerSocket(port): a port out of range is an IllegalArgumentException in Java.
    let port = u16::try_from(debug_port).unwrap_or_else(|_| {
        panic!("IllegalArgumentException: Port value out of range: {debug_port}")
    });
    match blaze_starlarkdebug::StarlarkDebugServer::create_and_wait_for_connection(
        reporter,
        port,
        verbose_logs,
        callback.clone(),
    ) {
        Ok(server) => {
            blaze_starlark::debug::set_debugger(Some(server));
            // we need to block otherwise the build (i.e. analysis) may start and the request to
            // set breakpoints may lose the race to delete skyframe nodes
            callback.maybe_block_before_start();
        }
        Err(e) => env
            .get_reporter()
            .handle(&blaze_events::Event::error(format!(
                "Error while setting up the debug server: {}",
                java_io_message(&e)
            ))),
    }
}

/// The callback of `--experimental_skylark_debug_reset_analysis`: deletes the FILE nodes of the
/// paths with breakpoints before the build starts.
// Java: com/google/devtools/build/lib/starlarkdebug/module/StarlarkDebuggerModule.java:89 StarlarkDebuggerModule.getBreakpointInvalidatingCallback
struct BreakpointInvalidatingCallback {
    reporter: Arc<blaze_events::Reporter>,
    incremental_state: Arc<blaze_sky_top::incremental::SkyframeIncrementalState>,
    /// `CountDownLatch(1)`.
    latch: (parking_lot::Mutex<bool>, parking_lot::Condvar),
}

impl BreakpointInvalidatingCallback {
    fn new(env: &CommandEnvironment) -> Self {
        BreakpointInvalidatingCallback {
            reporter: env.get_reporter().clone(),
            incremental_state: env.get_blaze_workspace().get_incremental_state().clone(),
            latch: (parking_lot::Mutex::new(false), parking_lot::Condvar::new()),
        }
    }

    fn count_down(&self) {
        *self.latch.0.lock() = true;
        self.latch.1.notify_all();
    }

    fn handle(&self, event: blaze_events::Event) {
        use blaze_events::EventHandler as _;
        self.reporter.handle(&event);
    }
}

impl blaze_starlarkdebug::DebugCallback for BreakpointInvalidatingCallback {
    // Java: com/google/devtools/build/lib/starlarkdebug/module/StarlarkDebuggerModule.java:94 StarlarkDebuggerModule.getBreakpointInvalidatingCallback.beforeDebuggingStart
    fn before_debugging_start(&self, break_point_paths: &[String]) {
        // ImmutableSet.toString(): "[a, b]".
        self.handle(blaze_events::Event::debug(format!(
            "resetting analysis for: [{}]",
            break_point_paths.join(", ")
        )));
        // we delete the FILE nodes for all paths with breakpoints to force re-analysis. Ideally,
        // we should perhaps invalidate bzl-compile (for .bzl files) and package(??) (for BUILD
        // files) but computing the right arguments for those skykeys is a lot harder.
        self.incremental_state.delete(&|sky_key| {
            sky_key.function_name() == blaze_sky_loading::sky_functions::FILE
                && sky_key
                    .downcast::<blaze_sky_loading::file::FileKey>()
                    .is_some_and(|k| {
                        let path = k.0.as_path();
                        break_point_paths
                            .iter()
                            .any(|p| p.as_str() == path.get_path_string())
                    })
        });
        self.handle(blaze_events::Event::debug("analysis reset complete"));
        // unblock the build
        self.count_down();
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/module/StarlarkDebuggerModule.java:112 StarlarkDebuggerModule.getBreakpointInvalidatingCallback.maybeBlockBeforeStart
    fn maybe_block_before_start(&self) {
        self.handle(blaze_events::Event::debug(
            "waiting for breakpoints before executing build",
        ));
        let mut done = self.latch.0.lock();
        while !*done {
            self.latch.1.wait(&mut done);
        }
    }

    // Java: com/google/devtools/build/lib/starlarkdebug/module/StarlarkDebuggerModule.java:118 StarlarkDebuggerModule.getBreakpointInvalidatingCallback.onClose
    fn on_close(&self) {
        self.count_down();
    }
}

// Java: com/google/devtools/build/lib/starlarkdebug/module/StarlarkDebuggerModule.java:128 StarlarkDebuggerModule.disableDebugging
fn disable_debugging() {
    blaze_starlark::debug::set_debugger(None);
}

/// Module reporting about cache hits in external repositories in case of failures.
// Java: com/google/devtools/build/lib/bazel/CacheHitReportingModule.java:31 CacheHitReportingModule
pub struct CacheHitReportingModule;

impl OptionsSupplier for CacheHitReportingModule {}

impl BlazeModule for CacheHitReportingModule {
    fn name(&self) -> &'static str {
        "CacheHitReportingModule"
    }

    /// The module's per-command state (`reporter`, `cacheHitsByContext`) lives in the
    /// subscriber registered here, dropped with the command's event bus (Java `afterCommand`
    /// clears both fields).
    // Java: com/google/devtools/build/lib/bazel/CacheHitReportingModule.java:35 CacheHitReportingModule.beforeCommand
    // Java: com/google/devtools/build/lib/bazel/CacheHitReportingModule.java:42 CacheHitReportingModule.afterCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        env.get_event_bus()
            .register(Arc::new(CacheHitReportingSubscriber {
                reporter: env.get_reporter().clone(),
                cache_hits_by_context: parking_lot::Mutex::new(std::collections::HashMap::new()),
            }));
        Ok(())
    }
}

/// The subscriber half of [`CacheHitReportingModule`].
struct CacheHitReportingSubscriber {
    reporter: Arc<blaze_events::Reporter>,
    /// Java `ConcurrentHashMap<String, Set<Pair<String, URI>>>`; each set is a
    /// `ConcurrentHashMap.newKeySet()`, modelled with its iteration order (the order of the
    /// listing).
    cache_hits_by_context: parking_lot::Mutex<
        std::collections::HashMap<
            String,
            blaze_query_engine::java_concurrent_hash_map::JavaConcurrentHashMap<CacheHit, ()>,
        >,
    >,
}

/// Java `Pair<String, URI>` of a file hash and the URI it was found for.
struct CacheHit {
    file_hash: String,
    uri: blaze_repo_fetch::uri::JavaUri,
}

impl PartialEq for CacheHit {
    // Java: com/google/devtools/build/lib/util/Pair.java:65 Pair.equals
    fn eq(&self, other: &CacheHit) -> bool {
        self.file_hash == other.file_hash && java_uri_equals(&self.uri, &other.uri)
    }
}

impl Eq for CacheHit {}

impl blaze_query_engine::java_concurrent_hash_map::JavaHashCode for CacheHit {
    // Java: com/google/devtools/build/lib/util/Pair.java:77 Pair.hashCode
    fn java_hash_code(&self) -> i32 {
        let hash1 = blaze_query_engine::java_concurrent_hash_map::java_internal_string_hash_code(
            &self.file_hash,
        );
        let hash2 = java_uri_hash_code(&self.uri);
        hash1.wrapping_mul(31).wrapping_add(hash2)
    }
}

/// The UTF-16 units of a string (Java `String.charAt`).
fn java_chars(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// `java.net.URI.toLower`: maps `A`-`Z` to `a`-`z` and leaves every other unit as it is.
fn uri_to_lower(c: u16) -> i32 {
    if (b'A' as u16..=b'Z' as u16).contains(&c) {
        (c + (b'a' - b'A') as u16) as i32
    } else {
        c as i32
    }
}

/// `java.net.URI.toUpper`: maps `a`-`z` to `A`-`Z` and leaves every other unit as it is.
fn uri_to_upper(c: u16) -> i32 {
    if (b'a' as u16..=b'z' as u16).contains(&c) {
        (c - (b'a' - b'A') as u16) as i32
    } else {
        c as i32
    }
}

/// `java.net.URI.hash(int, String)`.
fn uri_hash(hash: i32, s: Option<&str>) -> i32 {
    let Some(s) = s else {
        return hash;
    };
    if !s.contains('%') {
        return hash.wrapping_mul(127).wrapping_add(
            blaze_query_engine::java_concurrent_hash_map::java_internal_string_hash_code(s),
        );
    }
    // normalizedHash: the two characters after each '%' hash upper-cased.
    let chars = java_chars(s);
    let mut h: i32 = 0;
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        h = h.wrapping_mul(31).wrapping_add(ch as i32);
        if ch == b'%' as u16 {
            for i in index + 1..index + 3 {
                h = h.wrapping_mul(31).wrapping_add(uri_to_upper(chars[i]));
            }
            index += 2;
        }
        index += 1;
    }
    hash.wrapping_mul(127).wrapping_add(h)
}

/// `java.net.URI.hashIgnoringCase(int, String)`.
fn uri_hash_ignoring_case(hash: i32, s: Option<&str>) -> i32 {
    let Some(s) = s else {
        return hash;
    };
    let mut h = hash;
    for c in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(uri_to_lower(c));
    }
    h
}

/// Java `java.net.URI.hashCode()` (the JDK's algorithm; checked against the oracle's JDK 25).
fn java_uri_hash_code(uri: &blaze_repo_fetch::uri::JavaUri) -> i32 {
    let mut h = uri_hash_ignoring_case(0, uri.get_scheme());
    h = uri_hash(h, uri.get_raw_fragment());
    if uri.is_opaque() {
        h = uri_hash(h, Some(uri.get_raw_scheme_specific_part()));
    } else {
        h = uri_hash(h, uri.get_raw_path());
        h = uri_hash(h, uri.get_raw_query());
        if uri.get_host().is_some() {
            h = uri_hash(h, uri.get_raw_user_info());
            h = uri_hash_ignoring_case(h, uri.get_host());
            h = h.wrapping_add(1949i32.wrapping_mul(uri.get_port()));
        } else {
            h = uri_hash(h, uri.get_raw_authority());
        }
    }
    h
}

/// `java.net.URI.equal(String, String)`: equal, with the hex digits of escapes compared
/// ignoring case.
fn uri_equal(s: Option<&str>, t: Option<&str>) -> bool {
    match (s, t) {
        (None, None) => true,
        (Some(s), Some(t)) => {
            let (s, t) = (java_chars(s), java_chars(t));
            if s.len() != t.len() {
                return false;
            }
            if !s.contains(&(b'%' as u16)) {
                return s == t;
            }
            let n = s.len();
            let mut i = 0;
            while i < n {
                let (c, d) = (s[i], t[i]);
                if c != b'%' as u16 {
                    if c != d {
                        return false;
                    }
                    i += 1;
                    continue;
                }
                if d != b'%' as u16 {
                    return false;
                }
                i += 1;
                if uri_to_lower(s[i]) != uri_to_lower(t[i]) {
                    return false;
                }
                i += 1;
                if uri_to_lower(s[i]) != uri_to_lower(t[i]) {
                    return false;
                }
                i += 1;
            }
            true
        }
        _ => false,
    }
}

/// `java.net.URI.equalIgnoringCase(String, String)`: case folds only the letters `A`-`Z`.
fn uri_equal_ignoring_case(s: Option<&str>, t: Option<&str>) -> bool {
    match (s, t) {
        (None, None) => true,
        (Some(s), Some(t)) => {
            let (s, t) = (java_chars(s), java_chars(t));
            s.len() == t.len()
                && s.iter()
                    .zip(t.iter())
                    .all(|(a, b)| uri_to_lower(*a) == uri_to_lower(*b))
        }
        _ => false,
    }
}

/// Java `java.net.URI.equals(Object)`.
fn java_uri_equals(
    this: &blaze_repo_fetch::uri::JavaUri,
    that: &blaze_repo_fetch::uri::JavaUri,
) -> bool {
    if this.is_opaque() != that.is_opaque() {
        return false;
    }
    if !uri_equal_ignoring_case(this.get_scheme(), that.get_scheme()) {
        return false;
    }
    if !uri_equal(this.get_raw_fragment(), that.get_raw_fragment()) {
        return false;
    }
    // Opaque
    if this.is_opaque() {
        return uri_equal(
            Some(this.get_raw_scheme_specific_part()),
            Some(that.get_raw_scheme_specific_part()),
        );
    }
    // Hierarchical
    if !uri_equal(this.get_raw_path(), that.get_raw_path()) {
        return false;
    }
    if !uri_equal(this.get_raw_query(), that.get_raw_query()) {
        return false;
    }
    // Authorities. Java's `this.authority == that.authority` is an identity test of two strings
    // parsed separately: true only when both are null.
    if this.get_raw_authority().is_none() && that.get_raw_authority().is_none() {
        return true;
    }
    if this.get_host().is_some() {
        // An authority with a host: user info, host and port.
        if !uri_equal(this.get_raw_user_info(), that.get_raw_user_info()) {
            return false;
        }
        if !uri_equal_ignoring_case(this.get_host(), that.get_host()) {
            return false;
        }
        if this.get_port() != that.get_port() {
            return false;
        }
    } else if this.get_raw_authority().is_some() {
        // An authority without a host, compared whole.
        if !uri_equal(this.get_raw_authority(), that.get_raw_authority()) {
            return false;
        }
    } else if that.get_raw_authority().is_some() {
        return false;
    }
    true
}

impl blaze_events::EventBus for CacheHitReportingSubscriber {
    fn post(&self, event: Arc<dyn blaze_events::handler::Postable>) {
        let any: &dyn std::any::Any = &*event;
        // Java: com/google/devtools/build/lib/bazel/CacheHitReportingModule.java:48 CacheHitReportingModule.cacheHit
        if let Some(e) = any.downcast_ref::<blaze_repo_fetch::cache::DownloadCacheHitEvent>() {
            self.cache_hits_by_context
                .lock()
                .entry(e.context.clone())
                .or_insert_with(blaze_query_engine::java_concurrent_hash_map::JavaConcurrentHashMap::new)
                .put_if_absent(
                    CacheHit {
                        file_hash: e.file_hash.clone(),
                        uri: e.uri.clone(),
                    },
                    (),
                );
        // Java: com/google/devtools/build/lib/bazel/CacheHitReportingModule.java:56 CacheHitReportingModule.failed
        } else if let Some(e) = any.downcast_ref::<
            blaze_repo_rules::repository::repository_fetch_function::RepositoryFailedEvent,
        >() {
            // TODO(wyv): add an event for the failure of a module extension too
            let context =
                blaze_repo_rules::starlark::repository_context::repository_fetch_context_string(
                    e.get_repo(),
                );
            let info = {
                let hits = self.cache_hits_by_context.lock();
                let Some(cache_hits) = hits.get(&context).filter(|h| !h.is_empty()) else {
                    return;
                };
                let mut info = String::new();
                info.push_str(&context);
                info.push_str(
                    "' used the following cache hits instead of downloading the corresponding file.\n",
                );
                for hit in cache_hits.keys() {
                    info.push_str(" * Hash '");
                    info.push_str(&hit.file_hash);
                    info.push_str("' for ");
                    info.push_str(&hit.uri.to_string());
                    info.push('\n');
                }
                info.push_str("If the definition of '");
                info.push_str(&context);
                info.push_str("' was updated, verify that the hashes were also updated.");
                info
            };
            blaze_events::EventHandler::handle(&*self.reporter, &blaze_events::Event::info(info));
        }
    }
}

/// Module providing on-demand spawn logging.
/// PORT: registerActionContexts, executorInit, afterCommand are ported with the build command
/// (`crate::commands::build`, `blaze_exec::exec::spawn_log_module`).
// Java: com/google/devtools/build/lib/bazel/SpawnLogModule.java:48 SpawnLogModule
pub struct SpawnLogModule;

impl OptionsSupplier for SpawnLogModule {}

impl BlazeModule for SpawnLogModule {
    fn name(&self) -> &'static str {
        "SpawnLogModule"
    }
}

/// Module collecting Bazel module and module extensions resolution results and updating the
/// lockfile.
/// PORT: beforeCommand, afterCommand are ported with the command's executor
/// (`blaze_sky_top::skyframe_executor::SkyframeExecutor::after_command`, run by
/// `crate::commands::query::AfterCommand`).
// Java: com/google/devtools/build/lib/bazel/bzlmod/BazelLockFileModule.java:47 BazelLockFileModule
pub struct BazelLockFileModule;

impl OptionsSupplier for BazelLockFileModule {}

impl BlazeModule for BazelLockFileModule {
    fn name(&self) -> &'static str {
        "BazelLockFileModule"
    }
}

/// Blaze module implementing output filtering.
/// PORT: beforeCommand, afterCommand (the reporter's output filter) are ported with the build
/// command (`crate::commands::build::output_filter`).
// Java: com/google/devtools/build/lib/outputfilter/OutputFilteringModule.java:34 OutputFilteringModule
pub struct OutputFilteringModule;

impl OptionsSupplier for OutputFilteringModule {
    // Java: com/google/devtools/build/lib/outputfilter/OutputFilteringModule.java:60 OutputFilteringModule.getCommandOptions
    fn get_command_options(&self, command_name: &str) -> Vec<OptionsClassRef> {
        if command_name == "build" {
            vec![OutputFilteringModuleOptions::class()]
        } else {
            vec![]
        }
    }
}

impl BlazeModule for OutputFilteringModule {
    fn name(&self) -> &'static str {
        "OutputFilteringModule"
    }
}

/// A module that adds the WorkerActionContextProvider to the available action context providers.
/// The module's state (worker factory, pool, lifecycle manager) is
/// `blaze_exec::worker::worker_module::WorkerModule`; `registerSpawnStrategies` runs in the
/// command's execution setup (`blaze_exec::exec::executor_setup`), `buildStarting` and
/// `buildComplete` in the build command (`commands/build.rs`).
// Java: com/google/devtools/build/lib/worker/WorkerModule.java:49 WorkerModule
pub struct WorkerModule;

impl OptionsSupplier for WorkerModule {
    // Java: com/google/devtools/build/lib/worker/WorkerModule.java:62 WorkerModule.getCommandOptions
    fn get_command_options(&self, command_name: &str) -> Vec<OptionsClassRef> {
        if command_name == "build" {
            vec![WorkerOptions::class()]
        } else {
            vec![]
        }
    }
}

impl BlazeModule for WorkerModule {
    fn name(&self) -> &'static str {
        "WorkerModule"
    }

    // Java: com/google/devtools/build/lib/worker/WorkerModule.java:67 WorkerModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        blaze_exec::worker::worker_module::WorkerModule::before_command(
            env.get_reporter().clone() as Arc<dyn blaze_events::EventHandler>,
            None,
        );
        Ok(())
    }

    // Java: com/google/devtools/build/lib/worker/WorkerModule.java:278 WorkerModule.afterCommand
    fn after_command(&self) -> Result<(), AbruptExitException> {
        blaze_exec::worker::worker_module::WorkerModule::after_command();
        Ok(())
    }
}

/// Enables the caching of file digests in `DigestUtils`.
///
/// PORT: the module's fields live in a process static, because the build command reaches the
/// module's `executorInit` statically (`commands/build.rs`) rather than through the module list;
/// a server has one runtime, so one instance, as in Java.
// Java: com/google/devtools/build/lib/runtime/CacheFileDigestsModule.java:26 CacheFileDigestsModule
pub struct CacheFileDigestsModule;

/// The fields of [`CacheFileDigestsModule`].
#[derive(Default)]
struct CacheFileDigestsModuleState {
    /// Stats gathered at the beginning of a command, to compute deltas on completion.
    stats: Option<blaze_exec::actions::cache::digest_utils::CacheStats>,
    /// Last known size of the cache. Changes to this value cause the cache to be reinitialized.
    /// `None` if we don't know anything about the last value yet (i.e. before any command has
    /// been run).
    last_known_cache_size: Option<i64>,
}

static CACHE_FILE_DIGESTS_MODULE: parking_lot::Mutex<Option<CacheFileDigestsModuleState>> =
    parking_lot::Mutex::new(None);

const CACHE_FILE_DIGESTS_MODULE_CLASS: &str =
    "com.google.devtools.build.lib.runtime.CacheFileDigestsModule";

impl CacheFileDigestsModule {
    /// Adds a line to the log with cache statistics.
    // Java: com/google/devtools/build/lib/runtime/CacheFileDigestsModule.java:47 CacheFileDigestsModule.logStats
    fn log_stats(message: &str, stats: &blaze_exec::actions::cache::digest_utils::CacheStats) {
        blaze_util::server_logger::info(
            CACHE_FILE_DIGESTS_MODULE_CLASS,
            "logStats",
            &format!(
                "{}: hit count={}, miss count={}, hit rate={}, eviction count={}",
                message,
                stats.hit_count,
                stats.miss_count,
                java_format_g(stats.hit_rate()),
                stats.eviction_count
            ),
        );
    }

    // Java: com/google/devtools/build/lib/runtime/CacheFileDigestsModule.java:53 CacheFileDigestsModule.executorInit
    pub fn executor_init(cache_size_for_computed_file_digests: i64) {
        use blaze_exec::actions::cache::digest_utils::DigestUtils;
        let mut guard = CACHE_FILE_DIGESTS_MODULE.lock();
        let state = guard.get_or_insert_with(Default::default);
        if state.last_known_cache_size != Some(cache_size_for_computed_file_digests) {
            blaze_util::server_logger::info(
                CACHE_FILE_DIGESTS_MODULE_CLASS,
                "executorInit",
                &format!(
                    "Reconfiguring cache with size={}",
                    cache_size_for_computed_file_digests
                ),
            );
            DigestUtils::configure_cache(cache_size_for_computed_file_digests);
            state.last_known_cache_size = Some(cache_size_for_computed_file_digests);
        }

        if cache_size_for_computed_file_digests == 0 {
            state.stats = None;
            blaze_util::server_logger::info(
                CACHE_FILE_DIGESTS_MODULE_CLASS,
                "executorInit",
                "Disabled cache",
            );
        } else {
            let stats = DigestUtils::get_cache_stats();
            Self::log_stats("Accumulated cache stats before command", &stats);
            state.stats = Some(stats);
        }
    }
}

/// Java `String.format("%g", x)` for `x >= 0` (a hit rate): the shortest decimal digits of `x`
/// rounded half-up to six significant digits (`FormattedFloatingDecimal`, GENERAL form); fixed
/// notation when the rounded value is in `[10^-4, 10^6)`, scientific notation otherwise.
// Java: java/util/Formatter.java FormatSpecifier.print(double) (Conversion.GENERAL)
fn java_format_g(x: f64) -> String {
    const PRECISION: i32 = 6;
    if x == 0.0 {
        return "0.00000".to_string();
    }
    // Rust's `{:e}` prints the shortest round-trip digits: "d.ddde-N".
    let shortest = format!("{x:e}");
    let (mantissa, exponent) = shortest.split_once('e').unwrap();
    let mut exponent: i32 = exponent.parse().unwrap();
    let mut digits: Vec<u8> = mantissa.bytes().filter(|b| *b != b'.').collect();
    if digits.len() > PRECISION as usize {
        let round_up = digits[PRECISION as usize] >= b'5';
        digits.truncate(PRECISION as usize);
        if round_up {
            let mut k = digits.len();
            loop {
                if k == 0 {
                    digits.insert(0, b'1');
                    digits.pop();
                    exponent += 1;
                    break;
                }
                k -= 1;
                if digits[k] == b'9' {
                    digits[k] = b'0';
                } else {
                    digits[k] += 1;
                    break;
                }
            }
        }
    }
    if (-4..PRECISION).contains(&exponent) {
        return blaze_events::java_format::java_format_fixed(
            x,
            (PRECISION - 1 - exponent) as usize,
        );
    }
    digits.resize(PRECISION as usize, b'0');
    format!(
        "{}.{}e{}{:02}",
        digits[0] as char,
        std::str::from_utf8(&digits[1..]).unwrap(),
        if exponent < 0 { '-' } else { '+' },
        exponent.abs()
    )
}

impl OptionsSupplier for CacheFileDigestsModule {}

impl BlazeModule for CacheFileDigestsModule {
    fn name(&self) -> &'static str {
        "CacheFileDigestsModule"
    }

    // Java: com/google/devtools/build/lib/runtime/CacheFileDigestsModule.java:73 CacheFileDigestsModule.commandComplete
    fn command_complete(&self) {
        use blaze_exec::actions::cache::digest_utils::DigestUtils;
        let mut guard = CACHE_FILE_DIGESTS_MODULE.lock();
        let Some(state) = guard.as_mut() else {
            return;
        };
        if let Some(stats) = state.stats.take() {
            let new_stats = DigestUtils::get_cache_stats();
            Self::log_stats("Accumulated cache stats after command", &new_stats);
            Self::log_stats("Cache stats for finished command", &new_stats.minus(&stats));
            // Silence stats until next command that uses the executor.
        }
    }
}

/// StandaloneModule provides pluggable functionality for blaze.
/// PORT: registerActionContexts, registerSpawnStrategies are ported with the command's
/// execution setup (`blaze_buildtool::runtime::standalone_module`,
/// `blaze_exec::exec::executor_setup`).
// Java: com/google/devtools/build/lib/standalone/StandaloneModule.java:47 StandaloneModule
pub struct StandaloneModule;

impl OptionsSupplier for StandaloneModule {}

impl BlazeModule for StandaloneModule {
    fn name(&self) -> &'static str {
        "StandaloneModule"
    }
}

/// This module provides the Sandbox spawn strategy.
/// PORT: beforeCommand, registerSpawnStrategies, afterCommand are ported with the command's
/// execution setup (`blaze_exec::sandbox::sandbox_module`, run by
/// `blaze_buildtool::buildtool::execution_tool` and
/// `blaze_sky_top::execution_phase::ExecutionState::after_command`); this server-lived module
/// runs afterCommand for commands that set up no execution and blazeShutdown /
/// blazeShutdownOnCrash on the tree deleter the server keeps between commands.
// Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:58 SandboxModule
#[derive(Default)]
pub struct SandboxModule {
    /// `--experimental_sandbox_async_tree_delete_idle_threads` of the running command (`None`
    /// when its options have no `SandboxOptions`), read by afterCommand.
    async_tree_delete_threads: parking_lot::Mutex<Option<i32>>,
}

impl OptionsSupplier for SandboxModule {
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:106 SandboxModule.getCommandOptions
    fn get_command_options(&self, command_name: &str) -> Vec<OptionsClassRef> {
        if command_name == "build" {
            vec![SandboxOptions::class()]
        } else {
            vec![]
        }
    }
}

impl BlazeModule for SandboxModule {
    fn name(&self) -> &'static str {
        "SandboxModule"
    }

    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:134 SandboxModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        blaze_exec::sandbox::sandbox_module::SandboxModule::before_command_for_server();
        *self.async_tree_delete_threads.lock() = env
            .get_options()
            .get_options::<SandboxOptions>()
            .map(|o| o.async_tree_delete_idle_threads);
        Ok(())
    }

    /// The module lives as long as the server (Java's one `SandboxModule` object): its tree
    /// deleter is kept between commands (blaze_exec `SERVER_FIELDS`), resized after every
    /// command, and shut down with the server.
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:436 SandboxModule.afterCommand
    fn after_command(&self) -> Result<(), AbruptExitException> {
        blaze_exec::sandbox::sandbox_module::SandboxModule::after_command_for_server(
            self.async_tree_delete_threads.lock().take(),
        );
        Ok(())
    }

    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:493 SandboxModule.blazeShutdown
    fn blaze_shutdown(&self) {
        blaze_exec::sandbox::sandbox_module::SandboxModule::shutdown_for_server();
    }

    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:498 SandboxModule.blazeShutdownOnCrash
    fn blaze_shutdown_on_crash(&self, _exit_code: &crate::exit_code::DetailedExitCode) {
        blaze_exec::sandbox::sandbox_module::SandboxModule::shutdown_for_server();
    }
}

/// Blaze module for the build summary message that reports various stats to the user.
/// PORT: beforeCommand, afterCommand, executorInit and the subscribers are ported with the
/// build command (`blaze_buildtool::buildtool::execution_tool::ExecutionEventCollector`,
/// `report_build_summary_stats`). PORT: skipped, profiling: the critical path computer.
// Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:52 BuildSummaryStatsModule
pub struct BuildSummaryStatsModule;

impl OptionsSupplier for BuildSummaryStatsModule {}

impl BlazeModule for BuildSummaryStatsModule {
    fn name(&self) -> &'static str {
        "BuildSummaryStatsModule"
    }
}

/// `BlazeModule` providing support for dynamic spawn execution and scheduling.
/// PORT: registerSpawnStrategies is ported with the command's execution setup
/// (`blaze_exec::exec::executor_setup`, with the command's `DynamicExecutionOptions`);
/// beforeCommand, afterCommand manage the executor of the dynamic strategies.
// Java: com/google/devtools/build/lib/dynamic/DynamicExecutionModule.java:54 DynamicExecutionModule
pub struct DynamicExecutionModule;

impl OptionsSupplier for DynamicExecutionModule {
    // Java: com/google/devtools/build/lib/dynamic/DynamicExecutionModule.java:71 DynamicExecutionModule.getCommandOptions
    fn get_command_options(&self, command_name: &str) -> Vec<OptionsClassRef> {
        if command_name == "build" {
            vec![DynamicExecutionOptions::class()]
        } else {
            vec![]
        }
    }
}

impl BlazeModule for DynamicExecutionModule {
    fn name(&self) -> &'static str {
        "DynamicExecutionModule"
    }
}

/// Module implementing the rule set of Bazel.
/// PORT: registerActionContexts is ported with the command's execution setup
/// (`blaze_sky_top::execution_phase`); the fragment options of `BazelRuleClassProvider.setup`
/// are in `crate::fragment_options`.
// Java: com/google/devtools/build/lib/bazel/rules/BazelRulesModule.java:34 BazelRulesModule
pub struct BazelRulesModule;

impl OptionsSupplier for BazelRulesModule {
    // Java: com/google/devtools/build/lib/bazel/rules/BazelRulesModule.java:968 BazelRulesModule.getCommandOptions
    fn get_command_options(&self, command_name: &str) -> Vec<OptionsClassRef> {
        if command_name == "build" {
            vec![
                BazelRulesModuleBazelBuildGraveyardOptions::class(),
                BazelRulesModuleAllCommandGraveyardOptions::class(),
            ]
        } else {
            vec![BazelRulesModuleAllCommandGraveyardOptions::class()]
        }
    }
}

impl BlazeModule for BazelRulesModule {
    fn name(&self) -> &'static str {
        "BazelRulesModule"
    }

    // Java: com/google/devtools/build/lib/bazel/rules/BazelRulesModule.java:963 BazelRulesModule.initializeRuleClasses
    fn initialize_rule_classes(
        &self,
        builder: &mut blaze_sky_top::rule_class_providers::ConfiguredRuleClassProviderBuilder,
    ) {
        // BazelRuleClassProvider.setup(builder): the rule sets on the loading part, their
        // configured target factories on the analysis part.
        blaze_packages::native_rules::rule_class_provider::bazel_rule_class_provider_setup(
            builder.loading_builder(),
        );
        blaze_rules::register::register_factories(builder.analysis_builder());
    }
}

/// Module which registers the strategy options for Bazel.
/// PORT: registerActionContexts, registerSpawnStrategies are ported with the command's
/// execution setup (`blaze_exec::exec::executor_setup`).
// Java: com/google/devtools/build/lib/bazel/rules/BazelStrategyModule.java:40 BazelStrategyModule
pub struct BazelStrategyModule;

impl OptionsSupplier for BazelStrategyModule {
    // Java: com/google/devtools/build/lib/bazel/rules/BazelStrategyModule.java:42 BazelStrategyModule.getCommandOptions
    fn get_command_options(&self, command_name: &str) -> Vec<OptionsClassRef> {
        if command_name == "build" {
            vec![ExecutionOptions::class(), RemoteOptions::class()]
        } else {
            vec![]
        }
    }
}

impl BlazeModule for BazelStrategyModule {
    fn name(&self) -> &'static str {
        "BazelStrategyModule"
    }
}

/// A `ConnectivityStatusProvider` that always reports the network as available.
// Java: com/google/devtools/build/lib/network/NoOpConnectivityModule.java:23 NoOpConnectivityModule
pub struct NoOpConnectivityModule;

impl blaze_network::ConnectivityStatusProvider for NoOpConnectivityModule {
    // Java: com/google/devtools/build/lib/network/NoOpConnectivityModule.java:26 NoOpConnectivityModule.getStatus
    fn get_status(&self, _service: &str) -> blaze_network::ConnectivityStatus {
        blaze_network::ConnectivityStatus::new(
            blaze_network::Status::Ok,
            /* serviceInfo= */ "",
        )
    }
}

impl OptionsSupplier for NoOpConnectivityModule {}

impl BlazeModule for NoOpConnectivityModule {
    fn name(&self) -> &'static str {
        "NoOpConnectivityModule"
    }

    fn as_connectivity_status_provider(
        &self,
    ) -> Option<&dyn blaze_network::ConnectivityStatusProvider> {
        Some(self)
    }
}

/// A Blaze module that installs the allocation tracker.
/// PORT: skipped, memory instrumentation (blazeStartup, workspaceInit, beforeCommand).
// Java: com/google/devtools/build/lib/profiler/memory/AllocationTrackerModule.java:49 AllocationTrackerModule
pub struct AllocationTrackerModule;

impl OptionsSupplier for AllocationTrackerModule {}

impl BlazeModule for AllocationTrackerModule {
    fn name(&self) -> &'static str {
        "AllocationTrackerModule"
    }
}

/// Module providing metrics on package loading.
// Java: com/google/devtools/build/lib/packages/metrics/PackageMetricsModule.java:31 PackageMetricsModule
pub struct PackageMetricsModule {
    package_loading_listener: Arc<crate::package_metrics::PackageMetricsPackageLoadingListener>,
}

impl Default for PackageMetricsModule {
    // Java: com/google/devtools/build/lib/packages/metrics/PackageMetricsModule.java:63 PackageMetricsModule.<init>
    fn default() -> Self {
        PackageMetricsModule {
            package_loading_listener:
                crate::package_metrics::PackageMetricsPackageLoadingListener::get_instance(),
        }
    }
}

impl OptionsSupplier for PackageMetricsModule {
    // Java: com/google/devtools/build/lib/packages/metrics/PackageMetricsModule.java:82 PackageMetricsModule.getCommonCommandOptions
    fn get_common_command_options(&self) -> Vec<OptionsClassRef> {
        vec![PackageMetricsModuleOptions::class()]
    }
}

impl BlazeModule for PackageMetricsModule {
    fn name(&self) -> &'static str {
        "PackageMetricsModule"
    }

    // Java: com/google/devtools/build/lib/packages/metrics/PackageMetricsModule.java:74 PackageMetricsModule.getPackageLoadingListener
    fn get_package_loading_listener(
        &self,
    ) -> Option<Arc<dyn blaze_packages::package::package_loading_listener::PackageLoadingListener>>
    {
        Some(self.package_loading_listener.clone())
    }

    // Java: com/google/devtools/build/lib/packages/metrics/PackageMetricsModule.java:87 PackageMetricsModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        let options = env
            .get_options()
            .get_options::<PackageMetricsModuleOptions>()
            .expect("PackageMetricsModule.Options");
        let recorder: Arc<dyn crate::package_metrics::PackageMetricsRecorder> =
            if options.enable_all_metrics {
                Arc::new(crate::package_metrics::CompletePackageMetricsRecorder::new())
            } else {
                Arc::new(crate::package_metrics::ExtremaPackageMetricsRecorder::new(
                    options.number_of_packages_to_track.max(0),
                ))
            };
        self.package_loading_listener
            .set_package_metrics_recorder(Some(recorder));
        self.package_loading_listener
            .set_publish_package_metrics_in_bep(options.publish_package_metrics_in_bep);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/packages/metrics/PackageMetricsModule.java:98 PackageMetricsModule.afterCommand
    fn after_command(&self) -> Result<(), AbruptExitException> {
        if let Some(recorder) = self.package_loading_listener.get_package_metrics_recorder() {
            recorder.loading_finished();
        }
        Ok(())
    }
}

/// Blaze module that writes a partial execution graph with performance data (see
/// `crate::execution_graph_module`).
// Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:99 ExecutionGraphModule
#[derive(Default)]
pub struct ExecutionGraphModule(crate::execution_graph_module::ExecutionGraphModule);

impl OptionsSupplier for ExecutionGraphModule {
    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:195 ExecutionGraphModule.getCommandOptions
    fn get_command_options(&self, command_name: &str) -> Vec<OptionsClassRef> {
        if command_name == "build" {
            vec![ExecutionGraphModuleExecutionGraphOptions::class()]
        } else {
            vec![]
        }
    }
}

impl BlazeModule for ExecutionGraphModule {
    fn name(&self) -> &'static str {
        "ExecutionGraphModule"
    }

    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:222 ExecutionGraphModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        self.0.before_command(env);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/runtime/ExecutionGraphModule.java:403 ExecutionGraphModule.afterCommand
    fn after_command(&self) -> Result<(), AbruptExitException> {
        self.0.after_command()
    }
}

// Java: com/google/devtools/build/lib/runtime/commands/BuiltinCommandModule.java:25 BuiltinCommandModule.<init>
/// A module that contains the built-in commands (`BuiltinCommandModule` constructed with a
/// `RunCommand` that uses `StandaloneTestStrategy.DEFAULT_LOCAL_POLICY`).
// Java: com/google/devtools/build/lib/bazel/BazelBuiltinCommandModule.java:21 BazelBuiltinCommandModule
pub struct BazelBuiltinCommandModule;

impl OptionsSupplier for BazelBuiltinCommandModule {}

impl BlazeModule for BazelBuiltinCommandModule {
    fn name(&self) -> &'static str {
        "BazelBuiltinCommandModule"
    }

    // Java: com/google/devtools/build/lib/runtime/commands/BuiltinCommandModule.java:30 BuiltinCommandModule.serverInit
    fn server_init(
        &self,
        _startup_options: &OptionsParsingResult,
        builder: &mut ServerBuilder,
    ) -> Result<(), AbruptExitException> {
        let commands: Vec<Arc<dyn BlazeCommand>> = vec![
            Arc::new(BuildCommand),
            Arc::new(CanonicalizeCommand),
            Arc::new(crate::commands::clean::CleanCommand::new()),
            Arc::new(CoverageCommand),
            Arc::new(DumpCommand),
            Arc::new(crate::commands::help::HelpCommand::new()),
            Arc::new(crate::commands::info::InfoCommand::new()),
            Arc::new(PrintActionCommand),
            Arc::new(QueryCommand),
            Arc::new(RunCommand::new(
                blaze_exec::exec::standalone_test_strategy::default_local_policy(),
            )),
            Arc::new(crate::commands::shutdown::ShutdownCommand::new()),
            Arc::new(TestCommand),
            Arc::new(crate::commands::version::VersionCommand::new()),
            Arc::new(AqueryCommand),
            Arc::new(CqueryCommand),
            Arc::new(ConfigCommand),
        ];
        builder.add_commands(commands);
        // Only enable the "license" command when this binary has an embedded LICENSE file.
        if LicenseCommand::is_supported() {
            let license: [Arc<dyn BlazeCommand>; 1] = [Arc::new(LicenseCommand)];
            builder.add_commands(license);
        }
        Ok(())
    }
}

/// Module that provides implementations of the include scanning action context.
/// PORT: registerActionContexts, executorInit, beforeCommand, afterCommand, workspaceInit are
/// not ported here: include scanning belongs to the C++ compile action (`blaze_rules::cpp`).
// Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:81 IncludeScanningModule
pub struct IncludeScanningModule;

impl OptionsSupplier for IncludeScanningModule {
    // Java: com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:120 IncludeScanningModule.getCommandOptions
    fn get_command_options(&self, command_name: &str) -> Vec<OptionsClassRef> {
        if command_name == "build" {
            vec![IncludeScanningOptions::class()]
        } else {
            vec![]
        }
    }
}

impl BlazeModule for IncludeScanningModule {
    fn name(&self) -> &'static str {
        "IncludeScanningModule"
    }
}

/// Sets up Skymeld (merged analysis and execution).
/// PORT: beforeCommand (whether the request merges analysis and execution) is ported with the
/// build command (`crate::commands::build::determine_if_merging_analysis_execution`).
// Java: com/google/devtools/build/lib/skyframe/SkymeldModule.java:25 SkymeldModule
pub struct SkymeldModule;

impl OptionsSupplier for SkymeldModule {}

impl BlazeModule for SkymeldModule {
    fn name(&self) -> &'static str {
        "SkymeldModule"
    }

    // Java: com/google/devtools/build/lib/skyframe/SkymeldModule.java:30 SkymeldModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        let merged = Self::determine_if_merging_analysis_execution(env);
        env.set_merged_analysis_and_execution(merged);
        Ok(())
    }
}

impl SkymeldModule {
    /// The `logger.atInfo()` lines that say why the flag is ignored go to the server log
    /// (`blaze_util::server_logger`).
    // Java: com/google/devtools/build/lib/skyframe/SkymeldModule.java:34 SkymeldModule.determineIfMergingAnalysisExecution
    fn determine_if_merging_analysis_execution(env: &CommandEnvironment) -> bool {
        let log = |message: &str| {
            blaze_util::server_logger::info(
                "com.google.devtools.build.lib.skyframe.SkymeldModule",
                "determineIfMergingAnalysisExecution",
                message,
            )
        };
        let command_name = env.get_command_name();
        let package_locator = env.get_package_locator();
        let options = env.get_options();
        let build_request_options =
            options
                .get_options::<blaze_optdefs::command::build_request_options::BuildRequestOptions>(
                );
        let mut effective_value = Self::get_plain_value_from_flag(build_request_options.as_ref());
        // From here on `effective_value` implies that the BuildRequestOptions are there.
        let build_request = |f: &dyn Fn(
            &blaze_optdefs::command::build_request_options::BuildRequestOptions,
        ) -> bool| build_request_options.as_ref().is_some_and(f);

        // With --nobuild nothing executes, so there is nothing to interleave with the analysis:
        // --experimental_merged_skyframe_analysis_execution is dropped.
        if effective_value && build_request(&|o| !o.perform_execution_phase) {
            // Aquery and Cquery implicitly set --nobuild, so there's no need to have a warning
            // here: it makes no different from the users' perspective.
            if !(command_name == "aquery" || command_name == "cquery") {
                log(
                    "--experimental_merged_skyframe_analysis_execution is incompatible with \
                     --nobuild and will be ignored.",
                );
            }
            effective_value = false;
        }
        // TODO(b/245922903): Make --explain compatible with Skymeld.
        if effective_value && build_request(&|o| o.explanation_path.is_some()) {
            log(
                "--experimental_merged_skyframe_analysis_execution is incompatible with --explain \
                 and will be ignored.",
            );
            effective_value = false;
        }

        let having_multi_package_path =
            package_locator.is_some_and(|l| l.get_path_entries().len() > 1);
        // TODO(b/246324830): Skymeld and multi-package_path are incompatible.
        if effective_value && having_multi_package_path {
            // ImmutableList.toString of the roots.
            log(&format!(
                "--experimental_merged_skyframe_analysis_execution is incompatible with multiple \
                 --package_path ( [{}]) and its value will be ignored.",
                package_locator
                    .map(|l| l.get_path_entries())
                    .unwrap_or_default()
                    .iter()
                    .map(|root| root.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            effective_value = false;
        }

        if effective_value
            && options
                .get_options::<blaze_optdefs::command::analysis_options::AnalysisOptions>()
                .is_some_and(|o| o.cpu_heavy_sky_keys_thread_pool_size <= 0)
        {
            log(
                "--experimental_merged_skyframe_analysis_execution is incompatible with a \
                 non-positive --experimental_skyframe_cpu_heavy_skykeys_thread_pool_size and its \
                 value will be ignored.",
            );
            effective_value = false;
        }

        if effective_value
            && build_request(&|o| {
                o.aquery_dump_after_build_format.is_some()
                    || o.aquery_dump_after_build_output_file.is_some()
            })
        {
            log(
                "--experimental_merged_skyframe_analysis_execution is incompatible with \
                 generating an aquery dump after builds and its value will be ignored.",
            );
            effective_value = false;
        }

        // TODO(b/245873370) --check_licenses is going away.
        if effective_value
            && options
                .get_options::<blaze_optdefs::fragment::core_options::CoreOptions>()
                .is_some_and(|o| o.check_licenses)
        {
            log(
                "--experimental_merged_skyframe_analysis_execution is incompatible with \
                 --check_licenses and its value will be ignored.",
            );
            effective_value = false;
        }

        effective_value
    }

    // Java: com/google/devtools/build/lib/skyframe/SkymeldModule.java:105 SkymeldModule.getPlainValueFromFlag
    fn get_plain_value_from_flag(
        build_request_options: Option<
            &blaze_optdefs::command::build_request_options::BuildRequestOptions,
        >,
    ) -> bool {
        build_request_options
            .is_some_and(|o| o.merged_skyframe_analysis_execution_do_not_use_directly)
    }
}

/// A module for Skyframe serialization.
/// PORT: skipped, incremental (workspaceInit, commandComplete).
// Java: com/google/devtools/build/lib/skyframe/serialization/SerializationModule.java:29 SerializationModule
pub struct SerializationModule;

impl OptionsSupplier for SerializationModule {}

impl BlazeModule for SerializationModule {
    fn name(&self) -> &'static str {
        "SerializationModule"
    }
}

/// A task to be submitted. Its `Err` is the `AbruptExitException` it throws.
// Java: com/google/devtools/build/lib/runtime/BlockWaitingModule.java:33 BlockWaitingModule.Task
pub type BlockWaitingTask = Box<dyn FnOnce() -> Result<(), AbruptExitException> + Send>;

/// A `BlazeModule` that waits for submitted tasks to terminate after every command.
// Java: com/google/devtools/build/lib/runtime/BlockWaitingModule.java:30 BlockWaitingModule
#[derive(Default)]
pub struct BlockWaitingModule {
    /// Java `executorService` and `submittedTasks`: `None` outside a command.
    executor: parking_lot::Mutex<Option<BlockWaitingExecutor>>,
}

/// `Executors.newCachedThreadPool(new ThreadFactoryBuilder().setNameFormat("block-waiting-%d")
/// .build())` and the futures of the tasks submitted to it.
///
/// PORT: one thread per task, named as the pool names its threads (the pool starts a thread for
/// each task that finds no idle one; the few tasks of a command do not wait for each other).
struct BlockWaitingExecutor {
    /// The number of the next thread (`%d`).
    next_thread: usize,
    submitted_tasks: Vec<SubmittedTask>,
    /// One message per finished task, for the wait of `interruptibleShutdown`.
    done: (std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>),
}

/// The future of a submitted task.
struct SubmittedTask {
    handle: std::thread::JoinHandle<Result<(), AbruptExitException>>,
    /// The task's thread, which `shutdownNow` interrupts.
    thread: blaze_util::thread_interrupt::ThreadInterrupt,
}

impl BlockWaitingModule {
    /// `beforeCommand`, which reads nothing of the command's environment.
    // Java: com/google/devtools/build/lib/runtime/BlockWaitingModule.java:52 BlockWaitingModule.beforeCommand
    fn start_executor(&self) {
        let mut executor = self.executor.lock();
        blaze_util::check_state!(executor.is_none(), "executorService must be null");
        // checkState(submittedTasks == null, "submittedTasks must be null"): the same field here.
        *executor = Some(BlockWaitingExecutor {
            next_thread: 0,
            submitted_tasks: Vec::new(),
            done: std::sync::mpsc::channel(),
        });
    }

    // Java: com/google/devtools/build/lib/runtime/BlockWaitingModule.java:65 BlockWaitingModule.submit
    pub fn submit(&self, task: BlockWaitingTask) {
        let mut executor = self.executor.lock();
        let executor = executor
            .as_mut()
            .expect("NullPointerException: executorService must not be null");
        let name = format!("block-waiting-{}", executor.next_thread);
        executor.next_thread += 1;
        let (started, thread) = std::sync::mpsc::sync_channel(1);
        let done = executor.done.0.clone();
        let handle = std::thread::Builder::new()
            .name(name)
            .spawn(move || {
                let _ = started.send(blaze_util::thread_interrupt::ThreadInterrupt::current());
                /// Reports the end of the task, also when it panics.
                struct Done(std::sync::mpsc::Sender<()>);
                impl Drop for Done {
                    fn drop(&mut self) {
                        let _ = self.0.send(());
                    }
                }
                let _done = Done(done);
                // catch (AbruptExitException e) { throw new TaskException(e); }: the Err.
                task()
            })
            .expect("java.lang.OutOfMemoryError: unable to create native thread");
        let thread = thread.recv().expect("the task's thread reports itself");
        executor
            .submitted_tasks
            .push(SubmittedTask { handle, thread });
    }
}

/// `ExecutorUtil.interruptibleShutdown(executorService)`: waits until every task has finished;
/// an interrupt of this thread while it waits interrupts the tasks' threads (`shutdownNow`) and
/// the wait goes on. Returns whether this thread was interrupted.
// Java: com/google/devtools/build/lib/concurrent/ExecutorUtil.java:50 ExecutorUtil.interruptibleShutdown
// Java: com/google/devtools/build/lib/concurrent/ExecutorUtil.java:69 ExecutorUtil.shutdownImpl
fn interruptible_shutdown(executor: &BlockWaitingExecutor) -> bool {
    // executor.shutdown(): no task is submitted after this (afterCommand holds the module's lock).
    let mut interrupted = false;
    let mut finished = 0;
    while finished < executor.submitted_tasks.len() {
        match executor
            .done
            .1
            .recv_timeout(std::time::Duration::from_millis(50))
        {
            Ok(()) => finished += 1,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                unreachable!("the executor holds a sender")
            }
        }
        // awaitTermination throws InterruptedException (clearing the status) when interrupted.
        if blaze_util::thread_interrupt::interrupted() {
            interrupted = true;
            // executor.shutdownNow()
            for task in &executor.submitted_tasks {
                task.thread.interrupt();
            }
        }
    }
    interrupted
}

impl OptionsSupplier for BlockWaitingModule {}

impl BlazeModule for BlockWaitingModule {
    fn name(&self) -> &'static str {
        "BlockWaitingModule"
    }

    // Java: com/google/devtools/build/lib/runtime/BlockWaitingModule.java:52 BlockWaitingModule.beforeCommand
    fn before_command(&self, _env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        self.start_executor();
        Ok(())
    }

    // Java: com/google/devtools/build/lib/runtime/BlockWaitingModule.java:81 BlockWaitingModule.afterCommand
    fn after_command(&self) -> Result<(), AbruptExitException> {
        let mut executor = self.executor.lock();
        let running = executor
            .as_mut()
            .expect("NullPointerException: executorService must not be null");

        if interruptible_shutdown(running) {
            blaze_util::thread_interrupt::interrupt_current();
        }

        for task in std::mem::take(&mut running.submitted_tasks) {
            match task.handle.join() {
                // f.get(); // guaranteed to have completed.
                Ok(Ok(())) => {}
                // A TaskException: its cause, the AbruptExitException. As in Java, the fields
                // are not reset, so the next command's beforeCommand fails its checkState.
                Ok(Err(e)) => return Err(e),
                // throw new RuntimeException(e): e is the ExecutionException of the task's
                // RuntimeException or Error.
                Err(payload) => panic!(
                    "java.util.concurrent.ExecutionException: {}",
                    crate::bugreport::payload_message(payload.as_ref())
                ),
            }
        }

        *executor = None;
        Ok(())
    }
}

/// Bazel's BES module (`BuildEventServiceModule<BuildEventServiceOptions>`).
/// beforeCommand and afterCommand set up and close the Build Event Protocol of a command
/// (`crate::commands::bep::BepCommandSupport`); the upload to a Build Event Service
/// (`--bes_backend`: getBesKeywords, getBesClient, clearBesClient, getInvocationIdPrefix,
/// getBuildRequestIdPrefix) is `blaze_bes::module`. getOutputListener returns the command's BEP output listener (stdout and stderr in the BEP's
/// progress events). blazeShutdownOnCrash closes the command's streamer with an abort reason
/// (`BepCommandSupport::blaze_shutdown_on_crash`).
// Java: com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModule.java:52 BazelBuildEventServiceModule
#[derive(Default)]
pub struct BazelBuildEventServiceModule {
    /// The command's streamer support, between beforeCommand and afterCommand (Java: the
    /// module's `streamer`, `bepTransports`, ... fields, reset by `commandComplete`).
    current: parking_lot::Mutex<Option<Arc<crate::commands::bep::BepCommandSupport>>>,
    /// `besStreamOptions.keepBackendConnections` of the command (beforeCommand reads the
    /// options for every command, before the allowed-commands check).
    keep_backend_connections: std::sync::atomic::AtomicBool,
    /// The factory a test set (`setBuildEventOutputStreamFactory`); `None`: the module's own,
    /// made for each command (`createBuildEventOutputStreamFactory`).
    build_event_output_stream_factory:
        parking_lot::Mutex<Option<Arc<dyn blaze_bep::bep_module::BuildEventOutputStreamFactory>>>,
}

impl BazelBuildEventServiceModule {
    /// Sets the factory every later command opens its build event files with.
    ///
    /// PORT: Java's beforeCommand replaces the field with `createBuildEventOutputStreamFactory`
    /// (BuildEventServiceModule.java:371), which BazelBuildEventServiceModuleTest's module
    /// subclass overrides to return the test's factory (BazelBuildEventServiceModuleTest.java:153);
    /// Blaze's module is not subclassed, so beforeCommand uses the factory set here, when there
    /// is one, in place of its own.
    // Java: com/google/devtools/build/lib/buildeventservice/BuildEventServiceModule.java:956 BuildEventServiceModule.setBuildEventOutputStreamFactory
    pub fn set_build_event_output_stream_factory(
        &self,
        factory: Option<Arc<dyn blaze_bep::bep_module::BuildEventOutputStreamFactory>>,
    ) {
        *self.build_event_output_stream_factory.lock() = factory;
    }
}

impl OptionsSupplier for BazelBuildEventServiceModule {
    /// `optionsClass()` is `BuildEventServiceOptions` for Bazel.
    // Java: com/google/devtools/build/lib/buildeventservice/BuildEventServiceModule.java:195 BuildEventServiceModule.getCommonCommandOptions
    // Java: com/google/devtools/build/lib/buildeventservice/BazelBuildEventServiceModule.java:92 BazelBuildEventServiceModule.optionsClass
    // Java: com/google/devtools/build/lib/buildeventservice/BuildEventServiceModule.java:945 BuildEventServiceModule.optionsClass
    // workspaceInit looks the CredentialModule up for getBesClient; the port's credential cache
    // is a process global (`credential_module()`).
    // PORT: skipped, a process global replaces the lookup: BazelBuildEventServiceModule.workspaceInit
    fn get_common_command_options(&self) -> Vec<OptionsClassRef> {
        vec![
            BuildEventServiceOptions::class(),
            AuthAndTLSOptions::class(),
            BuildEventStreamOptions::class(),
            BuildEventProtocolOptions::class(),
        ]
    }
}

impl BlazeModule for BazelBuildEventServiceModule {
    fn name(&self) -> &'static str {
        "BazelBuildEventServiceModule"
    }

    // Java: com/google/devtools/build/lib/buildeventservice/BuildEventServiceModule.java:337 BuildEventServiceModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        // this.besStreamOptions = parsingResult.getOptions(BuildEventStreamOptions.class)
        // Java: com/google/devtools/build/lib/buildeventservice/BuildEventServiceModule.java:353 BuildEventServiceModule.beforeCommand
        self.keep_backend_connections.store(
            env.get_options()
                .get_options::<BuildEventStreamOptions>()
                .is_some_and(|o| o.keep_backend_connections),
            std::sync::atomic::Ordering::SeqCst,
        );
        let factory_override = self.build_event_output_stream_factory.lock().clone();
        let bep =
            crate::commands::bep::BepCommandSupport::module_before_command(env, factory_override);
        *self.current.lock() = bep.clone();
        env.set_bep(bep);
        Ok(())
    }

    /// `outErr`: the stream pair the command's streamer turns into the BEP's progress events
    /// (null when the command streams no build events).
    // Java: com/google/devtools/build/lib/buildeventservice/BuildEventServiceModule.java:471 BuildEventServiceModule.getOutputListener
    fn get_output_listener(&self, env: &CommandEnvironment) -> Option<blaze_events::OutErr> {
        env.get_bep().map(|bep| bep.get_output_listener().clone())
    }

    // Java: com/google/devtools/build/lib/buildeventservice/BuildEventServiceModule.java:662 BuildEventServiceModule.afterCommand
    fn after_command(&self) -> Result<(), AbruptExitException> {
        // commandComplete: the module forgets the command's streamer.
        // Java: com/google/devtools/build/lib/buildeventservice/BuildEventServiceModule.java:690 BuildEventServiceModule.commandComplete
        let Some(bep) = self.current.lock().take() else {
            // Without a streamer: `if (!besStreamOptions.keepBackendConnections)
            // clearBesClient()` (the streaming commands do it at the end of their own
            // afterCommand, `BepCommandSupport::after_command`).
            // Java: com/google/devtools/build/lib/buildeventservice/BuildEventServiceModule.java:682 BuildEventServiceModule.afterCommand
            if !self
                .keep_backend_connections
                .load(std::sync::atomic::Ordering::SeqCst)
            {
                blaze_bes::module::clear_bes_client();
            }
            return Ok(());
        };
        bep.after_command()
    }

    // Java: com/google/devtools/build/lib/buildeventservice/BuildEventServiceModule.java:512 BuildEventServiceModule.blazeShutdown
    fn blaze_shutdown(&self) {
        crate::commands::bep::blaze_shutdown_pending_uploads();
    }

    // Java: com/google/devtools/build/lib/buildeventservice/BuildEventServiceModule.java:500 BuildEventServiceModule.blazeShutdownOnCrash
    fn blaze_shutdown_on_crash(&self, exit_code: &crate::exit_code::DetailedExitCode) {
        // `if (streamer != null)`: the command's streamer, kept until afterCommand (which a crash
        // skips).
        let bep = self.current.lock().clone();
        if let Some(bep) = bep {
            bep.blaze_shutdown_on_crash(exit_code);
        }
    }
}

/// The part of `PostGCMemoryUseRecorder.get()` (the process's one recorder) that decides whether
/// a peak post-GC heap is present: the collection count at the last `reset()`.
///
/// PORT: Blaze's only collections are `blaze_util::system_gc`'s, so "a peak is present" is "the
/// collection count changed since the reset" (root's ruling 2026-12-12, docs/decisions.md). The
/// peak's value is the D15 figure of `PeakMemInfoItem`.
// Java: com/google/devtools/build/lib/metrics/PostGCMemoryUseRecorder.java:66 PostGCMemoryUseRecorder
static POST_GC_RECORDER_RESET_COUNT: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// `PostGCMemoryUseRecorder.get().reset()`.
// Java: com/google/devtools/build/lib/metrics/PostGCMemoryUseRecorder.java:135 PostGCMemoryUseRecorder.reset
fn post_gc_recorder_reset() {
    POST_GC_RECORDER_RESET_COUNT.store(
        blaze_util::system_gc::collection_count(),
        std::sync::atomic::Ordering::SeqCst,
    );
}

/// `PostGCMemoryUseRecorder.get().getPeakPostGcHeap().isPresent()`.
// Java: com/google/devtools/build/lib/metrics/PostGCMemoryUseRecorder.java:116 PostGCMemoryUseRecorder.getPeakPostGcHeap
fn post_gc_recorder_peak_present() -> bool {
    peak_present_since(
        blaze_util::system_gc::collection_count(),
        POST_GC_RECORDER_RESET_COUNT.load(std::sync::atomic::Ordering::SeqCst),
    )
}

/// Whether a peak is present when the collection count is `collections` and was
/// `collections_at_reset` at the recorder's reset.
fn peak_present_since(collections: u64, collections_at_reset: u64) -> bool {
    collections != collections_at_reset
}

/// Module to support "blaze info peak-heap-size".
// Java: com/google/devtools/build/lib/metrics/PostGCMemoryUseRecorder.java:231 PostGCMemoryUseRecorder.PostGCMemoryUseRecorderModule
pub struct PostGCMemoryUseRecorderPostGCMemoryUseRecorderModule;

impl OptionsSupplier for PostGCMemoryUseRecorderPostGCMemoryUseRecorderModule {}

impl BlazeModule for PostGCMemoryUseRecorderPostGCMemoryUseRecorderModule {
    fn name(&self) -> &'static str {
        "PostGCMemoryUseRecorderModule"
    }

    // Java: com/google/devtools/build/lib/metrics/PostGCMemoryUseRecorder.java:233 PostGCMemoryUseRecorder.PostGCMemoryUseRecorderModule.serverInit
    fn server_init(
        &self,
        _startup_options: &OptionsParsingResult,
        builder: &mut ServerBuilder,
    ) -> Result<(), AbruptExitException> {
        let item: Arc<dyn InfoItem> =
            Arc::new(crate::commands::info::module_items::PeakMemInfoItem::new());
        builder.add_info_items([item]);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/metrics/PostGCMemoryUseRecorder.java:238 PostGCMemoryUseRecorder.PostGCMemoryUseRecorderModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        if env.get_command_name() != "info" {
            post_gc_recorder_reset();
        }
        Ok(())
    }
}

/// Module to run a full GC after a build is complete on a Blaze server.
// Java: com/google/devtools/build/lib/metrics/PostGCMemoryUseRecorder.java:265 PostGCMemoryUseRecorder.GcAfterBuildModule
#[derive(Default)]
pub struct PostGCMemoryUseRecorderGcAfterBuildModule {
    // Java: com/google/devtools/build/lib/metrics/PostGCMemoryUseRecorder.java:267 PostGCMemoryUseRecorder.GcAfterBuildModule.forceGc
    force_gc: std::sync::atomic::AtomicBool,
}

impl PostGCMemoryUseRecorderGcAfterBuildModule {
    /// afterCommand's condition: `forceGc && !PostGCMemoryUseRecorder.get().getPeakPostGcHeap()
    /// .isPresent()`.
    // Java: com/google/devtools/build/lib/metrics/PostGCMemoryUseRecorder.java:300 PostGCMemoryUseRecorder.GcAfterBuildModule.afterCommand
    fn collects_after_command(&self, peak_present: bool) -> bool {
        self.force_gc.load(std::sync::atomic::Ordering::SeqCst) && !peak_present
    }

    /// afterCommand with the recorder's answer `peak_present`.
    // Java: com/google/devtools/build/lib/metrics/PostGCMemoryUseRecorder.java:299 PostGCMemoryUseRecorder.GcAfterBuildModule.afterCommand
    fn after_command_given(&self, peak_present: bool) {
        if self.collects_after_command(peak_present) {
            // Java: com/google/devtools/build/lib/metrics/PostGCMemoryUseRecorder.java:301 PostGCMemoryUseRecorder.GcAfterBuildModule.afterCommand
            crate::process_memory::system_gc();
        }
    }
}

impl OptionsSupplier for PostGCMemoryUseRecorderGcAfterBuildModule {
    // Java: com/google/devtools/build/lib/metrics/PostGCMemoryUseRecorder.java:283 PostGCMemoryUseRecorder.GcAfterBuildModule.getCommonCommandOptions
    fn get_common_command_options(&self) -> Vec<OptionsClassRef> {
        vec![PostGCMemoryUseRecorderGcAfterBuildModuleOptions::class()]
    }
}

impl BlazeModule for PostGCMemoryUseRecorderGcAfterBuildModule {
    fn name(&self) -> &'static str {
        "GcAfterBuildModule"
    }

    // Java: com/google/devtools/build/lib/metrics/PostGCMemoryUseRecorder.java:288 PostGCMemoryUseRecorder.GcAfterBuildModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        let command_name = env.get_command_name();
        let force_gc = match env
            .get_options()
            .get_options::<PostGCMemoryUseRecorderGcAfterBuildModuleOptions>()
        {
            Some(options) if command_name == "test" || command_name == "build" => {
                options.experimental_force_gc_after_build
            }
            _ => false,
        };
        self.force_gc
            .store(force_gc, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/metrics/PostGCMemoryUseRecorder.java:299 PostGCMemoryUseRecorder.GcAfterBuildModule.afterCommand
    fn after_command(&self) -> Result<(), AbruptExitException> {
        self.after_command_given(post_gc_recorder_peak_present());
        Ok(())
    }
}

/// A blaze module that installs metrics instrumentations and issues a `BuildMetricsEvent` at
/// the end of the build (`postsBuildMetricsEvent` is true).
// Java: com/google/devtools/build/lib/metrics/MetricsModule.java:29 MetricsModule
#[derive(Default)]
pub struct MetricsModule {
    // Java: com/google/devtools/build/lib/metrics/MetricsModule.java:60 MetricsModule.numAnalyses
    num_analyses: Arc<std::sync::atomic::AtomicI32>,
    // Java: com/google/devtools/build/lib/metrics/MetricsModule.java:61 MetricsModule.numBuilds
    num_builds: Arc<std::sync::atomic::AtomicI32>,
}

impl OptionsSupplier for MetricsModule {
    // Java: com/google/devtools/build/lib/metrics/MetricsModule.java:64 MetricsModule.getCommonCommandOptions
    fn get_common_command_options(&self) -> Vec<OptionsClassRef> {
        vec![MetricsModuleOptions::class()]
    }
}

impl BlazeModule for MetricsModule {
    fn name(&self) -> &'static str {
        "MetricsModule"
    }

    // Java: com/google/devtools/build/lib/metrics/MetricsModule.java:77 MetricsModule.beforeCommand
    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        let metrics = crate::commands::bep::MetricsCommandSupport::install_in_env(
            env,
            self.num_analyses.clone(),
            self.num_builds.clone(),
        );
        env.set_metrics(Some(metrics));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Java: src/test/java/com/google/devtools/build/lib/runtime/BlockWaitingModuleTest.java:36 BlockWaitingModuleTest.CRASH
    fn crash() -> crate::exit_code::DetailedExitCode {
        use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
        crate::exit_code::DetailedExitCode::of(FailureDetail {
            message: "crash".to_string(),
            category: Some(Category::Crash(failure_details::Crash {
                code: failure_details::crash::Code::CrashUnknown as i32,
                ..Default::default()
            })),
        })
    }

    /// A task that counts its calls (Java's `mock(Task.class)` and `verify(t).call()`).
    fn counting_task(calls: &Arc<std::sync::atomic::AtomicUsize>) -> BlockWaitingTask {
        let calls = calls.clone();
        Box::new(move || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        })
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/BlockWaitingModuleTest.java:46 BlockWaitingModuleTest.testSubmitZeroTasks
    #[test]
    fn test_submit_zero_tasks() {
        let m = BlockWaitingModule::default();
        m.start_executor();
        m.after_command().expect("no task");
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/BlockWaitingModuleTest.java:57 BlockWaitingModuleTest.testSubmitOneTask
    #[test]
    fn test_submit_one_task() {
        let m = BlockWaitingModule::default();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        m.start_executor();
        m.submit(counting_task(&calls));
        m.after_command().expect("the task succeeds");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/BlockWaitingModuleTest.java:72 BlockWaitingModuleTest.testSubmitMultipleTasks
    #[test]
    fn test_submit_multiple_tasks() {
        let m = BlockWaitingModule::default();
        let (c1, c2, c3) = (
            Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        );
        m.start_executor();
        m.submit(counting_task(&c1));
        m.submit(counting_task(&c2));
        m.submit(counting_task(&c3));
        m.after_command().expect("the tasks succeed");
        for c in [&c1, &c2, &c3] {
            assert_eq!(c.load(std::sync::atomic::Ordering::SeqCst), 1);
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/BlockWaitingModuleTest.java:93 BlockWaitingModuleTest.testTaskThrowsAbruptExitException
    #[test]
    fn test_task_throws_abrupt_exit_exception() {
        let m = BlockWaitingModule::default();
        m.start_executor();
        m.submit(Box::new(|| Err(AbruptExitException::new(crash()))));
        let e = m
            .after_command()
            .expect_err("the task's AbruptExitException");
        assert_eq!(e.get_detailed_exit_code(), &crash());
    }

    // Java: src/test/java/com/google/devtools/build/lib/runtime/BlockWaitingModuleTest.java:109 BlockWaitingModuleTest.testTaskThrowsUnrecognizedException
    #[test]
    fn test_task_throws_unrecognized_exception() {
        let m = BlockWaitingModule::default();
        m.start_executor();
        m.submit(Box::new(|| panic!("IllegalStateException: illegal state")));
        let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m.after_command()))
            .expect_err("a RuntimeException");
        let message = crate::bugreport::payload_message(payload.as_ref());
        assert!(
            message.starts_with("java.util.concurrent.ExecutionException: "),
            "{message}"
        );
        assert!(message.contains("illegal state"), "{message}");
    }

    thread_local! {
        /// Collections run on this thread: `system_gc` runs the sweeps on its caller's thread, so
        /// another test's collection on another thread does not count here.
        static COLLECTIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    fn count_collection() -> bool {
        COLLECTIONS.with(|c| c.set(c.get() + 1));
        false
    }

    /// "A peak is present" is "the collection count changed since the reset" (root's ruling
    /// 2026-12-12 on PostGCMemoryUseRecorder.java:300).
    #[test]
    fn a_peak_is_present_once_a_collection_ran_since_the_reset() {
        assert!(!peak_present_since(5, 5));
        assert!(peak_present_since(6, 5));
    }

    /// --experimental_force_gc_after_build: a build in which no collection point ran since the
    /// recorder's reset collects once in afterCommand; one in which a collection point ran does
    /// not; without the flag (or for a command other than build and test) it never collects
    /// (PostGCMemoryUseRecorder.java:300-301). No Java test. Collections are counted on this
    /// thread only, so other tests' collections do not interfere.
    #[test]
    fn force_gc_after_build_collects_only_without_a_collection_since_the_reset() {
        blaze_util::system_gc::register(count_collection);
        let collections = || COLLECTIONS.with(|c| c.get());
        let module = PostGCMemoryUseRecorderGcAfterBuildModule::default();
        module
            .force_gc
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let before = collections();
        module.after_command_given(false);
        assert_eq!(collections(), before + 1);
        module.after_command_given(true);
        assert_eq!(collections(), before + 1);
        let without_flag = PostGCMemoryUseRecorderGcAfterBuildModule::default();
        without_flag.after_command_given(false);
        without_flag.after_command_given(true);
        assert_eq!(collections(), before + 1);
    }

    /// Not a Java test: `CacheFileDigestsModule`'s hit rate (`%g`); the expected strings are the
    /// oracle JDK's `String.format("%g", d)`.
    #[test]
    fn java_format_g_matches_java() {
        for (d, expected) in [
            (0.0, "0.00000"),
            (1.0, "1.00000"),
            (0.5, "0.500000"),
            (1.0 / 3.0, "0.333333"),
            (0.9999995, "1.00000"),
            (1.0 / 1024.0, "0.000976563"),
            (5e-05, "5.00000e-05"),
            (0.000123456789, "0.000123457"),
            (0.1234565, "0.123457"),
            (2.0 / 3.0, "0.666667"),
        ] {
            assert_eq!(java_format_g(d), expected, "{d}");
        }
    }

    #[test]
    fn module_names_in_bazel_modules_order() {
        let names: Vec<&str> = bazel_modules().iter().map(|m| m.name()).collect();
        assert_eq!(
            names,
            [
                "BazelStartupOptionsModule",
                "CommandProfilerModule",
                "NoSpawnCacheModule",
                "CredentialModule",
                "CommandLogModule",
                "MemoryPressureModule",
                "ThreadDumpModule",
                "SleepPreventionModule",
                "SystemSuspensionModule",
                "BazelFileSystemModule",
                "MobileInstallModule",
                "BazelWorkspaceStatusModule",
                "BazelDiffAwarenessModule",
                "RemoteModule",
                "BazelRepositoryModule",
                "StarlarkRepositoryDebugModule",
                "WorkspaceRuleModule",
                "BazelCoverageReportModule",
                "StarlarkDebuggerModule",
                "CacheHitReportingModule",
                "SpawnLogModule",
                "BazelLockFileModule",
                "OutputFilteringModule",
                "WorkerModule",
                "CacheFileDigestsModule",
                "StandaloneModule",
                "SandboxModule",
                "BuildSummaryStatsModule",
                "DynamicExecutionModule",
                "BazelRulesModule",
                "BazelStrategyModule",
                "NoOpConnectivityModule",
                "AllocationTrackerModule",
                "PackageMetricsModule",
                "ExecutionGraphModule",
                "BazelBuiltinCommandModule",
                "IncludeScanningModule",
                "SkymeldModule",
                "SerializationModule",
                "BlockWaitingModule",
                "BazelBuildEventServiceModule",
                "PostGCMemoryUseRecorderModule",
                "GcAfterBuildModule",
                "MetricsModule",
            ]
        );
    }

    #[test]
    fn startup_options_parser_builds() {
        let classes = crate::runtime::BlazeRuntime::get_startup_options(&bazel_modules());
        blaze_options::OptionsParser::builder()
            .options_classes(&classes)
            .build()
            .unwrap_or_else(|e| panic!("{}", e.get_message()));
    }

    #[test]
    fn info_items_registered_by_modules() {
        let startup_options = blaze_options::OptionsParser::builder()
            .build()
            .unwrap_or_else(|e| e.throw());
        let mut builder = ServerBuilder::new();
        for module in bazel_modules() {
            module
                .server_init(&startup_options, &mut builder)
                .unwrap_or_else(|e| panic!("{}", e.get_message()));
        }
        let names: Vec<&str> = builder
            .get_info_items()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(names, ["command_log", "repository_cache", "peak-heap-size"]);
    }

    /// Not a Java test: `URI.hashCode`, `URI.equals` and the iteration order of
    /// `ConcurrentHashMap.newKeySet()` of `Pair<String, URI>`, as the oracle's JDK (Zulu
    /// 25.0.2, `embedded_tools/jdk`) computes them (program in the server-4 run record).
    #[test]
    fn cache_hits_are_listed_in_java_hash_order() {
        use blaze_repo_fetch::uri::JavaUri;
        let expected_hashes = [
            (1209481793, "http://127.0.0.1:8080/a.txt"),
            (703923168, "http://127.0.0.1:8080/b.txt"),
            (1024985350, "HTTP://Example.COM/x%2fy?q=1#f"),
            (1024985350, "http://example.com/x%2Fy?q=1#f"),
            (1895463016, "https://user@host.example:443/p"),
            (-623694275, "file:///tmp/x.tar.gz"),
            (-1878061251, "mailto:someone@example.com"),
            (-1638917912, "http://example.com"),
            (
                -587928042,
                "https://mirror.bazel.build/github.com/x/y/archive/v1.tar.gz",
            ),
            (719096876, "http://[::1]:9000/z"),
        ];
        for (hash, uri) in expected_hashes {
            assert_eq!(
                java_uri_hash_code(&JavaUri::create(uri).unwrap()),
                hash,
                "{uri}"
            );
        }
        let uri = |s: &str| JavaUri::create(s).unwrap();
        assert!(java_uri_equals(
            &uri("HTTP://Example.COM/x%2fy?q=1#f"),
            &uri("http://example.com/x%2Fy?q=1#f")
        ));
        assert!(!java_uri_equals(&uri("http://a/%41"), &uri("http://a/%61")));

        let hashes = ["aaaa", "bbbb", "0123456789abcdef", "deadbeef"];
        let mut set = blaze_query_engine::java_concurrent_hash_map::JavaConcurrentHashMap::<
            CacheHit,
            (),
        >::new();
        for (i, (_, u)) in expected_hashes.iter().enumerate() {
            set.put_if_absent(
                CacheHit {
                    file_hash: hashes[i % hashes.len()].to_owned(),
                    uri: uri(u),
                },
                (),
            );
        }
        let order: Vec<String> = set
            .keys()
            .map(|h| format!("{} {}", h.file_hash, h.uri))
            .collect();
        assert_eq!(
            order,
            [
                "deadbeef http://example.com/x%2Fy?q=1#f",
                "bbbb http://[::1]:9000/z",
                "aaaa https://user@host.example:443/p",
                "deadbeef http://example.com",
                "bbbb http://127.0.0.1:8080/b.txt",
                "0123456789abcdef mailto:someone@example.com",
                "aaaa http://127.0.0.1:8080/a.txt",
                "0123456789abcdef HTTP://Example.COM/x%2fy?q=1#f",
                "bbbb file:///tmp/x.tar.gz",
                "aaaa https://mirror.bazel.build/github.com/x/y/archive/v1.tar.gz",
            ]
        );
    }
}
