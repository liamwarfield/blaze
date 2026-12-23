//! `BlazeModule` (with `OptionsSupplier`) and `ServerBuilder`.

use std::sync::Arc;

use blaze_options::definition::OptionsClassRef;
use indexmap::IndexMap;

use crate::command::BlazeCommand;
use crate::command_environment::CommandEnvironment;
use crate::exit_code::DetailedExitCode;
use crate::info_item::InfoItem;
use crate::options_result::OptionsParsingResult;

/// An `AbruptExitException`: a message and the exit code to exit with.
// Java: com/google/devtools/build/lib/util/AbruptExitException.java:28 AbruptExitException
#[derive(Clone, Debug)]
pub struct AbruptExitException {
    pub message: String,
    pub detailed_exit_code: DetailedExitCode,
    /// `getCause()`: `None` for Java's null.
    pub cause: Option<Arc<dyn std::error::Error + Send + Sync>>,
}

/// PORT: Java has no `equals` (identity). Value equality here compares the message and the exit
/// code, and the cause by identity, so that tests can compare exceptions.
impl PartialEq for AbruptExitException {
    fn eq(&self, other: &Self) -> bool {
        self.message == other.message
            && self.detailed_exit_code == other.detailed_exit_code
            && match (&self.cause, &other.cause) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            }
    }
}

impl AbruptExitException {
    // Java: com/google/devtools/build/lib/util/AbruptExitException.java:32 AbruptExitException.<init>
    pub fn new(detailed_exit_code: DetailedExitCode) -> Self {
        Self::with_cause(detailed_exit_code, None)
    }

    /// The message is the failure detail's, as in [`Self::new`].
    // Java: com/google/devtools/build/lib/util/AbruptExitException.java:37 AbruptExitException.<init>
    pub fn with_cause(
        detailed_exit_code: DetailedExitCode,
        cause: Option<Arc<dyn std::error::Error + Send + Sync>>,
    ) -> Self {
        let message = detailed_exit_code
            .get_failure_detail()
            .map(|f| f.message.clone())
            .unwrap_or_default();
        AbruptExitException {
            message,
            detailed_exit_code,
            cause,
        }
    }

    // Java: com/google/devtools/build/lib/util/AbruptExitException.java:42 AbruptExitException.getExitCode
    pub fn get_exit_code(&self) -> crate::exit_code::ExitCode {
        self.detailed_exit_code.get_exit_code()
    }

    /// `getCause()`.
    pub fn get_cause(&self) -> Option<&Arc<dyn std::error::Error + Send + Sync>> {
        self.cause.as_ref()
    }

    pub fn get_message(&self) -> &str {
        &self.message
    }

    pub fn get_detailed_exit_code(&self) -> &DetailedExitCode {
        &self.detailed_exit_code
    }
}

/// A module Blaze can load at the beginning of its execution. Modules supply startup and command
/// options, commands, info items and hooks around commands.
///
/// PORT: the hooks a server runs around commands are present (`globalInit`, `blazeStartup`,
/// `serverInit`, `workspaceInit`, `beforeCommand`, `getOutputListener`, `afterCommand`,
/// `commandComplete`, `blazeShutdown`, `blazeShutdownOnCrash`). The others (file systems, rule
/// classes, `executorInit`, action context and strategy registration, package settings, ...) run
/// where the command that needs them builds its executor (see `crate::bazel_modules`); they are
/// added here as callers outside the command appear.
// Java: com/google/devtools/build/lib/runtime/BlazeModule.java:69 BlazeModule
// The hooks of Java's `BlazeModule` that are not methods of this trait. A hook that no module in
// Bazel's module list overrides keeps Java's default (null, empty or no-op), so it has nothing to
// port:
// PORT: skipped, default only (no Bazel module overrides it): BlazeModule.getEventBusAndAsyncExceptionHandler
// PORT: skipped, default only (no Bazel module overrides it): BlazeModule.getPackageSettings
// PORT: skipped, default only (no Bazel module overrides it): BlazeModule.getPackageValidator
// PORT: skipped, default only (no Bazel module overrides it): BlazeModule.getSlowThreadInterruptMessageSuffix
// PORT: skipped, default only (no Bazel module overrides it): BlazeModule.createProjectFileProvider
// PORT: skipped, default only (no Bazel module overrides it): BlazeModule.getFileFromWorkspace
// The hooks that Bazel's modules override are dispatched statically: Blaze runs the overriding
// module's code where Java calls the hook (file system: `BlazeRuntime::new_runtime`
// (BazelFileSystemModule, RemoteModule); precomputed values: the repository setup of each
// executor; executor and strategy registration, analysis
// callbacks and coverage: `commands/build.rs`, `commands/build_remote.rs`, `bazel_modules.rs`;
// query helpers: `commands/query.rs`; the module name is `BlazeModule::name`).
// PORT: skipped, dispatched statically: BlazeModule.getFileSystem, BlazeModule.fileSystem
// PORT: skipped, dispatched statically: BlazeModule.virtualSourceRoot, BlazeModule.create
// PORT: skipped, dispatched statically: BlazeModule.createWithVirtualization
// PORT: skipped, dispatched statically: BlazeModule.getFileSystemForBuildArtifacts
// PORT: skipped, dispatched statically: BlazeModule.getPrecomputedValues
// PORT: skipped, dispatched statically: BlazeModule.executorInit
// PORT: skipped, dispatched statically: BlazeModule.afterAnalysis, BlazeModule.afterTopLevelTargetAnalysis
// PORT: skipped, dispatched statically: BlazeModule.coverageArtifactsKnown, BlazeModule.getCoverageReportFactory
// PORT: skipped, dispatched statically: BlazeModule.postsBuildMetricsEvent, BlazeModule.getQueryRuntimeHelperFactory
// PORT: skipped, dispatched statically: BlazeModule.toString
/// What contributes command-line options: the modules and the services.
///
/// PORT: Java's interface declares the three methods without bodies; `BlazeModule`
/// (BlazeModule.java:72/:243/:248) and `BlazeService` (BlazeService.java:34/:39/:44) each give the
/// same empty defaults. Rust cannot give a supertrait's methods defaults in a subtrait, so the
/// shared defaults sit here, and each implementor writes `impl OptionsSupplier for X {}` when it
/// keeps them.
// Java: com/google/devtools/build/lib/runtime/OptionsSupplier.java:19 OptionsSupplier
pub trait OptionsSupplier {
    // Java: com/google/devtools/build/lib/runtime/OptionsSupplier.java:26 OptionsSupplier.getStartupOptions
    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:72 BlazeModule.getStartupOptions
    fn get_startup_options(&self) -> Vec<OptionsClassRef> {
        Vec::new()
    }

    // Java: com/google/devtools/build/lib/runtime/OptionsSupplier.java:54 OptionsSupplier.getCommandOptions
    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:243 BlazeModule.getCommandOptions
    fn get_command_options(&self, _command_name: &str) -> Vec<OptionsClassRef> {
        Vec::new()
    }

    // Java: com/google/devtools/build/lib/runtime/OptionsSupplier.java:57 OptionsSupplier.getCommonCommandOptions
    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:248 BlazeModule.getCommonCommandOptions
    fn get_common_command_options(&self) -> Vec<OptionsClassRef> {
        Vec::new()
    }
}

/// `Any` lets the runtime find a module by its type (`BlazeRuntime::get_blaze_module`).
// Java: com/google/devtools/build/lib/runtime/BlazeModule.java:69 BlazeModule
pub trait BlazeModule: OptionsSupplier + std::any::Any + Send + Sync {
    /// The Java class name (used in `toString()` and logs).
    fn name(&self) -> &'static str;

    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:83 BlazeModule.globalInit
    fn global_init(
        &self,
        _startup_options: &OptionsParsingResult,
    ) -> Result<(), AbruptExitException> {
        Ok(())
    }

    /// Called when Bazel starts up after `get_startup_options`, `global_init`, and
    /// `getFileSystem`.
    ///
    /// PORT: Java also passes `BlazeVersionInfo.instance()` (here
    /// `crate::version_info::BlazeVersionInfo::instance()`), the server's random instance id
    /// (`instance_id`) and the runtime's clock (always `BlazeClock`, here
    /// `blaze_events::JavaClock`).
    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:165 BlazeModule.blazeStartup
    fn blaze_startup(
        &self,
        _startup_options: &OptionsParsingResult,
        _instance_id: &str,
        _file_system: &blaze_vfs::FileSystemRef,
        _directories: &crate::directories::ServerDirectories,
    ) -> Result<(), AbruptExitException> {
        Ok(())
    }

    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:183 BlazeModule.serverInit
    fn server_init(
        &self,
        _startup_options: &OptionsParsingResult,
        _builder: &mut ServerBuilder,
    ) -> Result<(), AbruptExitException> {
        Ok(())
    }

    /// Returns a `PackageLoadingListener` for observing successful package loading, or `None`.
    /// Returns a `PackageOverheadEstimator` for estimating the memory overhead of packages, or
    /// `None` if the module does not provide any estimator. Only one instance per runtime is
    /// allowed.
    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:428 BlazeModule.getPackageOverheadEstimator
    fn get_package_overhead_estimator(
        &self,
    ) -> Option<
        std::sync::Arc<
            dyn blaze_packages::package::package_overhead_estimator::PackageOverheadEstimator,
        >,
    > {
        None
    }

    /// Called once during server startup some time after `server_init`.
    ///
    /// PORT: the `PackageSettings`, rule class provider and file system parameters are not
    /// passed (the only implementation, `PackageMetricsModule`, does not read them).
    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:439 BlazeModule.getPackageLoadingListener
    fn get_package_loading_listener(
        &self,
    ) -> Option<
        std::sync::Arc<
            dyn blaze_packages::package::package_loading_listener::PackageLoadingListener,
        >,
    > {
        None
    }

    /// Lets the module add rule classes, Starlark bootstraps and symlink definitions to the
    /// server's rule class provider, once at server start-up after `server_init`.
    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:196 BlazeModule.initializeRuleClasses
    fn initialize_rule_classes(
        &self,
        _builder: &mut blaze_sky_top::rule_class_providers::ConfiguredRuleClassProviderBuilder,
    ) {
    }

    /// Called when Bazel initializes a new workspace; this is only called after `server_init`,
    /// and only if the server initialization was successful.
    ///
    /// PORT: Java also passes the runtime; the `WorkspaceBuilder` holds what Blaze's workspace
    /// takes from modules (the diff awareness factories); the server's Skyframe executor is
    /// created per command.
    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:207 BlazeModule.workspaceInit
    fn workspace_init(
        &self,
        _directories: &crate::directories::BlazeDirectories,
        _builder: &mut crate::workspace::WorkspaceBuilder,
    ) {
    }

    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:218 BlazeModule.beforeCommand
    fn before_command(&self, _env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        Ok(())
    }

    /// Returns additional listeners to the console output stream. Called at the beginning of
    /// each command (after `before_command`).
    ///
    /// PORT: Java's modules keep the `CommandEnvironment` of `beforeCommand` in a field; the
    /// Rust hooks take `&self`, so the environment is passed.
    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:225 BlazeModule.getOutputListener
    fn get_output_listener(&self, _env: &CommandEnvironment) -> Option<blaze_events::OutErr> {
        None
    }

    /// Registers any action contexts this module provides with the execution phase. They will be
    /// available for [`ActionContext.getContext`] calls.
    ///
    /// PORT: Java passes the `CommandEnvironment` and the `BuildRequest`; the execution tool
    /// (blaze_buildtool) hands the command's execution environment. The registrations of
    /// Bazel's own modules that need the command's state are run by the execution tool at their
    /// module's place (blaze_buildtool `PerBuildRegistration`), not through this method.
    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:314 BlazeModule.registerActionContexts
    fn register_action_contexts(
        &self,
        _registry_builder: &mut blaze_exec::exec::module_action_context_registry::Builder,
        _env: &blaze_exec::exec::exec_command_environment::ExecCommandEnvironment,
    ) -> Result<(), blaze_exec::exec::spawn_strategy_registry::AbruptExitException> {
        Ok(())
    }

    /// Registers any spawn strategies this module provides with the execution phase. Invoked
    /// before actions are executed, after Bazel's built-in modules registered theirs.
    ///
    /// PORT: Java passes the `CommandEnvironment`; the registry is built by the execution tool
    /// (blaze_buildtool), which hands the command's execution environment
    /// (`ExecCommandEnvironment`: its options, exec root and reporter). The exception is the
    /// registry's `AbruptExitException` (Java has one class). Bazel's own modules register
    /// theirs in blaze_exec's `executor_setup`, not through this method.
    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:329 BlazeModule.registerSpawnStrategies
    fn register_spawn_strategies(
        &self,
        _registry_builder: &mut blaze_exec::exec::spawn_strategy_registry::SpawnStrategyRegistryBuilder,
        _env: &blaze_exec::exec::exec_command_environment::ExecCommandEnvironment,
    ) -> Result<(), blaze_exec::exec::spawn_strategy_registry::AbruptExitException> {
        Ok(())
    }

    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:338 BlazeModule.afterCommand
    fn after_command(&self) -> Result<(), AbruptExitException> {
        Ok(())
    }

    /// Called after `after_command`. This method can be used to close and cleanup resources
    /// specific to the command.
    ///
    /// This method must not throw any exceptions, report any errors or generate any
    /// stdout/stderr.
    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:348 BlazeModule.commandComplete
    fn command_complete(&self) {}

    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:360 BlazeModule.blazeShutdown
    fn blaze_shutdown(&self) {}

    /// Called when Blaze shuts down due to a crash.
    ///
    /// Modules may use this to flush pending state, but they must be careful to only do a
    /// minimal number of things. Keep in mind that we are crashing so who knows what state we
    /// are in. Modules rarely need to implement this.
    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:369 BlazeModule.blazeShutdownOnCrash
    fn blaze_shutdown_on_crash(&self, _exit_code: &DetailedExitCode) {}

    /// This module as a `ConnectivityStatusProvider`, when it is one (`None`: it is not).
    ///
    /// PORT: Java finds the provider with `getBlazeModule(ConnectivityStatusProvider.class)`,
    /// an `instanceof` test against the interface; a Rust module answers for itself, and
    /// [`crate::runtime::BlazeRuntime::get_connectivity_status_provider`] asks each in order.
    fn as_connectivity_status_provider(
        &self,
    ) -> Option<&dyn blaze_network::ConnectivityStatusProvider> {
        None
    }
}

/// Builder class to create a [`crate::runtime::BlazeRuntime`] instance: the parts modules
/// contribute in `serverInit`.
/// PORT: invocation policy, query functions/output formatters, BEP uploaders and
/// instrumentation outputs are not ported yet.
// Java: com/google/devtools/build/lib/runtime/ServerBuilder.java:30 ServerBuilder
#[derive(Default)]
// The rest of Java's ServerBuilder: what no Bazel module adds keeps its default, and what the
// runtime itself or the remote module adds is set where Blaze uses it (query output formatters:
// `blaze_query`; the BEP artifact uploaders and repository helpers: `commands/build_remote.rs`;
// the instrumentation output factory: `commands/bep.rs`).
// PORT: skipped, default only (no Bazel module calls it): ServerBuilder.addInvocationPolicy, ServerBuilder.getInvocationPolicy
// PORT: skipped, default only (no Bazel module calls it): ServerBuilder.setQueryEnvironmentFactory
// PORT: skipped, default only (no Bazel module calls it): ServerBuilder.getQueryEnvironmentFactory
// PORT: skipped, default only (no Bazel module calls it): ServerBuilder.addQueryFunctions, ServerBuilder.getQueryFunctions
// PORT: skipped, set where used: ServerBuilder.addQueryOutputFormatters, ServerBuilder.getQueryOutputFormatters
// PORT: skipped, set where used: ServerBuilder.addBuildEventArtifactUploaderFactory
// PORT: skipped, set where used: ServerBuilder.getBuildEventArtifactUploaderMap
// PORT: skipped, set where used: ServerBuilder.setRepositoryHelpersFactory, ServerBuilder.getRepositoryHelpersFactory
pub struct ServerBuilder {
    commands: Vec<Arc<dyn BlazeCommand>>,
    info_items: IndexMap<String, Arc<dyn InfoItem>>,
    instrumentation_output_factory_builder:
        crate::instrumentation_output_factory::InstrumentationOutputFactoryBuilder,
}

impl ServerBuilder {
    pub fn new() -> Self {
        ServerBuilder::default()
    }

    // Java: com/google/devtools/build/lib/runtime/ServerBuilder.java:70 ServerBuilder.getCommands
    pub fn get_commands(&self) -> &[Arc<dyn BlazeCommand>] {
        &self.commands
    }

    /// The builder of the `InstrumentationOutputFactory`, so that modules can give the suppliers
    /// of the outputs.
    // Java: com/google/devtools/build/lib/runtime/ServerBuilder.java:177 ServerBuilder.getInstrumentationOutputFactoryBuilder
    pub fn get_instrumentation_output_factory_builder(
        &mut self,
    ) -> &mut crate::instrumentation_output_factory::InstrumentationOutputFactoryBuilder {
        &mut self.instrumentation_output_factory_builder
    }

    // Java: com/google/devtools/build/lib/runtime/ServerBuilder.java:185 ServerBuilder.createInstrumentationOutputFactory
    pub fn create_instrumentation_output_factory(
        &self,
    ) -> crate::instrumentation_output_factory::InstrumentationOutputFactory {
        self.instrumentation_output_factory_builder.build()
    }

    // Java: com/google/devtools/build/lib/runtime/ServerBuilder.java:57 ServerBuilder.getInfoItems
    pub fn get_info_items(&self) -> &IndexMap<String, Arc<dyn InfoItem>> {
        &self.info_items
    }

    /// Adds the given command to the server. This method may be called multiple times.
    // Java: com/google/devtools/build/lib/runtime/ServerBuilder.java:116 ServerBuilder.addCommands
    // Java: com/google/devtools/build/lib/runtime/ServerBuilder.java:122 ServerBuilder.addCommands
    pub fn add_commands(&mut self, commands: impl IntoIterator<Item = Arc<dyn BlazeCommand>>) {
        self.commands.extend(commands);
    }

    /// Adds the given info items. `ImmutableMap.Builder.put` with a duplicate key fails at
    /// build time; Blaze checks at insertion.
    // Java: com/google/devtools/build/lib/runtime/ServerBuilder.java:134 ServerBuilder.addInfoItems
    pub fn add_info_items(&mut self, items: impl IntoIterator<Item = Arc<dyn InfoItem>>) {
        for item in items {
            let name = item.get_name().to_string();
            if self.info_items.insert(name.clone(), item).is_some() {
                panic!(
                    "IllegalArgumentException: Multiple entries with same key: {}",
                    name
                );
            }
        }
    }
}
