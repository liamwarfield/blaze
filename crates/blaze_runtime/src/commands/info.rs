//! `blaze info`.

pub mod build_language;
pub mod info_item_handler;
pub mod items;
mod java_charsets;
pub mod module_items;

use std::collections::BTreeMap;
use std::sync::Arc;

use blaze_events::{Event, EventHandler};
use blaze_optdefs::command::info_command::InfoCommandOptions;
use blaze_options::spelling::SpellChecker;
use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
use indexmap::{IndexMap, IndexSet};

pub use info_item_handler::{
    InfoItemHandler, InfoItemHandlerException, InfoItemHandlerFactory, InfoItemHandlerFactoryImpl,
    RemoteRequestedInfoItemHandler, StdoutInfoItemHandler,
};
pub use items::*;

use crate::command::{BlazeCommand, BlazeCommandResult, CommandAnnotation};
use crate::command_environment::CommandEnvironment;
use crate::exit_code::{DetailedExitCode, ExitCode};
use crate::info_item::{ConfigurationSupplier, InfoItem};
use crate::module::AbruptExitException;
use crate::options_result::OptionsParsingResult;

/// The memoizing configuration supplier of `blaze info` (Java: the `Suppliers.memoize` lambda in
/// `InfoCommand.exec`).
pub struct BuildConfigurationSupplier {
    options: Arc<OptionsParsingResult>,
    exec_root_base: blaze_vfs::Path,
    product_name: String,
    workspace: Option<blaze_vfs::Path>,
    working_directory: blaze_vfs::Path,
    output_base: blaze_vfs::Path,
    install_base: blaze_vfs::Path,
    /// The server's output user root, under which the default repository cache lives
    /// (BazelRepositoryModule.java:322-330).
    output_user_root: blaze_vfs::Path,
    workspace_name: String,
    client_env: IndexMap<String, String>,
    repo_env: IndexMap<String, String>,
    nonstrict_repo_env: IndexMap<String, String>,
    reporter: Arc<blaze_events::Reporter>,
    /// `runtime.getBugReporter()`, the executor's reporter (WorkspaceBuilder.java:132).
    bug_reporter: Arc<dyn blaze_util::bug_report::BugReporter>,
    /// The server's kept graph (Java: `info` uses the server's one executor).
    incremental: blaze_sky_top::incremental::IncrementalCommand,
    /// Whether the runtime has the `BazelLockFileModule` (see
    /// `SkyframeExecutor::set_lockfile_module_installed`).
    lockfile_module_installed: bool,
    /// The command's MetricsCollector and graph-stats flag, for the executor's
    /// [`crate::commands::query::AfterCommand`] guard.
    metrics: Option<Arc<crate::commands::bep::MetricsCommandSupport>>,
    graph_stats_posted: Arc<std::sync::atomic::AtomicBool>,
    /// The ModuleFileFunction's built-in modules, from BazelRepositoryModule.workspaceInit.
    builtin_modules: Option<crate::workspace::BuiltinModules>,
    /// `env.withMergedAnalysisAndExecutionSourceOfTruth()` and `env.getPackageLocator()`, for
    /// the executor's sync.
    merged_skyframe_analysis_execution: bool,
    package_locator: Option<blaze_sky_loading::pkgcache::PathPackageLocator>,
    /// The command's UI, which takes the package locator when the supplier syncs package
    /// loading.
    ui_event_handler: Option<Arc<blaze_events::ui::UiEventHandler>>,
    /// The command's `hasSyncedPackageLoading` flag (`CommandEnvironment`'s), which the
    /// supplier's sync sets.
    synced_package_loading: Arc<std::sync::atomic::AtomicBool>,
    /// `runtime.getRuleClassProvider()`.
    rule_class_provider: Arc<blaze_sky_top::rule_class_providers::RuleClassProviders>,
    configuration:
        Option<Arc<blaze_build_config::build_configuration_value::BuildConfigurationValue>>,
}

impl BuildConfigurationSupplier {
    pub fn new(env: &CommandEnvironment, options: &OptionsParsingResult) -> Self {
        let _ = options;
        BuildConfigurationSupplier {
            options: env.get_options().clone(),
            exec_root_base: env.get_directories().get_exec_root_base().clone(),
            product_name: env.get_runtime().get_product_name().to_string(),
            workspace: env.get_workspace().cloned(),
            working_directory: env.get_working_directory().clone(),
            output_base: env.get_output_base().clone(),
            install_base: env.get_directories().get_install_base().clone(),
            output_user_root: env
                .get_directories()
                .get_server_directories()
                .get_output_user_root()
                .clone(),
            workspace_name: env.get_workspace_name().to_string(),
            client_env: env.get_client_env().clone(),
            repo_env: env.get_repo_env().clone(),
            nonstrict_repo_env: env.get_nonstrict_repo_env().clone(),
            reporter: env.get_reporter().clone(),
            bug_reporter: env.get_runtime().get_bug_reporter(),
            incremental: crate::commands::query::incremental_command(env, env.get_options()),
            merged_skyframe_analysis_execution: env
                .with_merged_analysis_and_execution_source_of_truth(),
            package_locator: env.get_package_locator().cloned(),
            ui_event_handler: env.get_ui_event_handler().cloned(),
            synced_package_loading: env.synced_package_loading().clone(),
            lockfile_module_installed: crate::commands::query::lockfile_module_installed(env),
            metrics: env.get_metrics().cloned(),
            graph_stats_posted: env.graph_stats_posted().clone(),
            builtin_modules: env
                .get_blaze_workspace()
                .get_module_file_function_builtin_modules()
                .cloned(),
            rule_class_provider: env.get_runtime().get_rule_class_provider().clone(),
            configuration: None,
        }
    }

    // Java: com/google/devtools/build/lib/runtime/commands/InfoCommand.java:169 InfoCommand.exec
    fn configuration(
        &mut self,
    ) -> Result<
        Arc<blaze_build_config::build_configuration_value::BuildConfigurationValue>,
        AbruptExitException,
    > {
        use blaze_build_config::top_level::create_build_options;
        use blaze_sky_top::skyframe_executor::{SkyframeExecutor, SkyframeExecutorInputs};
        if let Some(c) = &self.configuration {
            return Ok(c.clone());
        }
        // In order to be able to answer configuration-specific queries, we need to set up the
        // package path. Since info inherits all the build options, all the necessary information
        // is available here.
        // ensureSyncPackageLoading(env, optionsParsingResult), on the command's flag, so that a
        // later `build-language` item finds the sync done. Blaze creates the command's executor
        // below; the per-command resets of SkyframeExecutor.preparePackageLoading run here.
        if !self
            .synced_package_loading
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            crate::command_environment::sync_package_loading_with(
                &self.synced_package_loading,
                self.package_locator.as_ref(),
                self.ui_event_handler.as_ref(),
            );
        }
        // runtime.createBuildOptions(optionsParsingResult): the runtime's provider.
        let rule_class_provider = self.rule_class_provider.configuration.clone();
        // TODO(bazel-team): What if there are multiple configurations? [multi-config]
        let build_options = create_build_options(&rule_class_provider, &self.options);
        let reporter: Arc<dyn blaze_events::ExtendedEventHandler> = self.reporter.clone();
        // The client refuses `info` outside a workspace ("Bazel 'info' must be invoked from
        // within a workspace", checked against the oracle), so the server always has one here.
        let Some(workspace) = self.workspace.clone() else {
            panic!("IllegalStateException: 'info' ran outside a workspace");
        };
        let executor = SkyframeExecutor::create_with_rule_class_providers(
            SkyframeExecutorInputs {
                bug_reporter: self.bug_reporter.clone(),
                incremental: Some(self.incremental.clone()),
                workspace,
                working_directory: self.working_directory.clone(),
                output_base: self.output_base.clone(),
                install_base: self.install_base.clone(),
                exec_root_base: self.exec_root_base.clone(),
                product_name: self.product_name.clone(),
                workspace_name: self.workspace_name.clone(),
                options: self.options.clone(),
                reporter: reporter.clone(),
                client_env: self.client_env.clone(),
                repo_env: self.repo_env.clone(),
                nonstrict_repo_env: self.nonstrict_repo_env.clone(),
                repo_precomputed: Default::default(),
                keep_going: true,
                top_level_build_options: Some(build_options.clone()),
                execution: None,
                syscall_cache: None,
                merged_skyframe_analysis_execution: self.merged_skyframe_analysis_execution,
                package_locator: self.package_locator.clone(),
            },
            Some(&self.output_user_root),
            self.builtin_modules.clone(),
            None,
            Some(&self.rule_class_provider),
        );
        let executor = match executor {
            Ok(e) => e,
            Err(e) => {
                // The AbruptExitException of syncPackageLoading: its detailed exit code and no
                // event (the supplier rethrows it, `exec` returns its code).
                // Java: com/google/devtools/build/lib/runtime/commands/InfoCommand.java:194 InfoCommand.exec
                // Java: com/google/devtools/build/lib/runtime/commands/InfoCommand.java:265 InfoCommand.exec
                if let blaze_sky_top::skyframe_executor::SkyframeExecutorCreationError::DiffStatFailed(
                    detailed_exit_code,
                ) = &e
                {
                    return Err(AbruptExitException::new(DetailedExitCode::of(
                        detailed_exit_code.get_failure_detail().cloned().expect(
                            "the DetailedExitCode of an AbruptExitException has a FailureDetail",
                        ),
                    )));
                }
                if let blaze_sky_top::skyframe_executor::SkyframeExecutorCreationError::Skyfocus(
                    message,
                ) = &e
                {
                    return Err(AbruptExitException::new(DetailedExitCode::of(
                        FailureDetail {
                            message: message.clone(),
                            category: Some(Category::Skyfocus(failure_details::Skyfocus {
                                code: failure_details::skyfocus::Code::NonActiveDirectoriesChange
                                    as i32,
                            })),
                        },
                    )));
                }
                match &e {
                    // InfoCommand.java:191-193.
                    blaze_sky_top::skyframe_executor::SkyframeExecutorCreationError::InvalidConfiguration(
                        e,
                    ) => return Err(self.invalid_configuration(e)),
                    // InfoCommand.java:196-200: the InterruptedException of
                    // setBaselineConfiguration, or of the sync (ensureSyncPackageLoading, :185).
                    blaze_sky_top::skyframe_executor::SkyframeExecutorCreationError::Interrupted
                    | blaze_sky_top::skyframe_executor::SkyframeExecutorCreationError::SyncInterrupted => {
                        self.reporter.handle(&Event::error("interrupted"));
                        return Err(AbruptExitException::new(
                            crate::dispatcher::interrupted_detailed_exit_code(
                                "command interrupted while syncing package loading",
                            ),
                        ));
                    }
                    // The failures of Java's beforeCommand that Blaze meets when it creates the
                    // executor: an error event and the dispatcher's exit code, as for query.
                    _ => {
                        self.reporter.handle(&Event::error(e.to_string()));
                        return Err(AbruptExitException::new(
                            crate::commands::query::creation_error_detailed_exit_code(&e),
                        ));
                    }
                }
            }
        };
        executor.set_lockfile_module_installed(self.lockfile_module_installed);
        let _after_command = crate::commands::query::AfterCommand::with_parts(
            &executor,
            self.metrics.clone(),
            self.graph_stats_posted.clone(),
        );
        // The main repository mapping (label-typed options and platform labels resolve with it).
        let _ = executor.get_main_repo_mapping(
            true,
            blaze_sky_top::skyframe_executor::DEFAULT_THREAD_COUNT,
            reporter.clone(),
        );
        // env.getSkyframeExecutor().setBaselineConfiguration(buildOptions, env.getReporter())
        // Java: com/google/devtools/build/lib/runtime/commands/InfoCommand.java:188 InfoCommand.exec
        if let Err(e) = executor.set_baseline_configuration(&build_options, reporter.clone()) {
            return Err(match e {
                blaze_sky_top::skyframe_executor::AdjustForExecError::InvalidConfiguration(e) => {
                    self.invalid_configuration(&e)
                }
                // Java: com/google/devtools/build/lib/runtime/commands/InfoCommand.java:196 InfoCommand.exec
                blaze_sky_top::skyframe_executor::AdjustForExecError::Interrupted => {
                    self.reporter.handle(&Event::error("interrupted"));
                    AbruptExitException::new(crate::dispatcher::interrupted_detailed_exit_code(
                        "command interrupted while syncing package loading",
                    ))
                }
            });
        }
        let result = executor.create_configuration(reporter, Arc::new(build_options), true);
        match result {
            Ok(configuration) => {
                self.configuration = Some(configuration.clone());
                Ok(configuration)
            }
            Err(e) => Err(self.invalid_configuration(&e)),
        }
    }

    /// The `catch (InvalidConfigurationException e)` of the configuration supplier: the error
    /// event, then the exception's detailed exit code.
    // Java: com/google/devtools/build/lib/runtime/commands/InfoCommand.java:191 InfoCommand.exec
    fn invalid_configuration(
        &self,
        e: &blaze_build_config::fragment::InvalidConfigurationException,
    ) -> AbruptExitException {
        self.reporter.handle(&Event::error(e.get_message()));
        let code = failure_details::build_configuration::Code::from_str_name(e.code)
            .unwrap_or(failure_details::build_configuration::Code::BuildConfigurationUnknown);
        AbruptExitException::new(DetailedExitCode::of(FailureDetail {
            message: e.get_message().to_string(),
            category: Some(Category::BuildConfiguration(
                failure_details::BuildConfiguration { code: code as i32 },
            )),
        }))
    }
}

impl ConfigurationSupplier for BuildConfigurationSupplier {
    fn get_make_environment(&mut self) -> Result<Vec<(String, String)>, AbruptExitException> {
        Ok(self
            .configuration()?
            .get_make_environment()
            .into_iter()
            .collect())
    }

    fn get_bin_directory(&mut self) -> Result<String, AbruptExitException> {
        let main = blaze_build_config::output_directories::main_repository();
        Ok(self
            .configuration()?
            .get_bin_directory(&main)
            .get_root_path()
            .to_string())
    }

    fn get_genfiles_directory(&mut self) -> Result<String, AbruptExitException> {
        let main = blaze_build_config::output_directories::main_repository();
        Ok(self
            .configuration()?
            .get_genfiles_directory(&main)
            .get_root_path()
            .to_string())
    }

    fn get_test_logs_directory(&mut self) -> Result<String, AbruptExitException> {
        let main = blaze_build_config::output_directories::main_repository();
        Ok(self
            .configuration()?
            .get_test_logs_directory(&main)
            .get_root_path()
            .to_string())
    }

    fn get(&mut self) -> Result<(), AbruptExitException> {
        self.configuration().map(|_| ())
    }
}

/// Implementation of 'blaze info'.
// Java: com/google/devtools/build/lib/runtime/commands/InfoCommand.java:110 InfoCommand
pub struct InfoCommand {
    info_item_handler_factory: Box<dyn InfoItemHandlerFactory>,
    /// Creates the (memoizing) configuration supplier of one `exec`.
    configuration_supplier_factory:
        fn(&CommandEnvironment, &OptionsParsingResult) -> Box<dyn ConfigurationSupplier>,
}

/// What the body of `exec`'s try block throws.
enum InfoException {
    AbruptExit(AbruptExitException),
    Io(std::io::Error),
}

impl From<AbruptExitException> for InfoException {
    fn from(e: AbruptExitException) -> Self {
        InfoException::AbruptExit(e)
    }
}

impl From<InfoItemHandlerException> for InfoException {
    fn from(e: InfoItemHandlerException) -> Self {
        match e {
            InfoItemHandlerException::AbruptExit(e) => InfoException::AbruptExit(e),
            InfoItemHandlerException::Io(e) => InfoException::Io(e),
        }
    }
}

/// `IOException.getMessage()` for an I/O error: the OS message without Rust's
/// " (os error N)" suffix.
fn java_io_message(e: &std::io::Error) -> String {
    let text = e.to_string();
    match text.rfind(" (os error ") {
        Some(i) if e.raw_os_error().is_some() => text[..i].to_string(),
        _ => text,
    }
}

impl InfoCommand {
    // Java: com/google/devtools/build/lib/runtime/commands/InfoCommand.java:164 InfoCommand.<init>
    pub fn new() -> Self {
        InfoCommand {
            info_item_handler_factory: Box::new(InfoItemHandlerFactoryImpl),
            configuration_supplier_factory: |env, options| {
                Box::new(BuildConfigurationSupplier::new(env, options))
            },
        }
    }

    /// For tests: a custom handler factory and configuration supplier.
    // Java: com/google/devtools/build/lib/runtime/commands/InfoCommand.java:160 InfoCommand.<init>
    pub fn with_factories(
        info_item_handler_factory: Box<dyn InfoItemHandlerFactory>,
        configuration_supplier_factory: fn(
            &CommandEnvironment,
            &OptionsParsingResult,
        ) -> Box<dyn ConfigurationSupplier>,
    ) -> Self {
        InfoCommand {
            info_item_handler_factory,
            configuration_supplier_factory,
        }
    }

    /// The body of Java's `try (InfoItemHandler infoItemHandler = ...) { ... }`. `Ok(Some(r))` is
    /// an early `return r`.
    fn exec_items(
        env: &mut CommandEnvironment,
        options_parsing_result: &OptionsParsingResult,
        info_options: &InfoCommandOptions,
        configuration_supplier: &mut dyn ConfigurationSupplier,
        items: &mut BTreeMap<String, Arc<dyn InfoItem>>,
        residue: &[String],
        info_item_handler: &mut dyn InfoItemHandler,
    ) -> Result<Option<BlazeCommandResult>, InfoException> {
        if info_options.show_make_environment {
            let make_env = configuration_supplier.get_make_environment()?;
            for (key, value) in make_env {
                let item: Arc<dyn InfoItem> = Arc::new(MakeInfoItem::new(&key, &value));
                items.insert(item.get_name().to_string(), item);
            }
        }

        // `env.getEventBus().post(new NoBuildEvent())` reaches only the Build Event Protocol,
        // which Bazel does not write for this command (BazelBuildEventServiceModule
        // .ALLOWED_COMMANDS; oracle: no file for --build_event_json_file).
        if !residue.is_empty() {
            let mut unknown_keys: IndexSet<String> = IndexSet::new();
            for key in residue {
                if let Some(info_item) = items.get(key).cloned() {
                    if info_item.needs_sync_package_loading() {
                        Self::ensure_sync_package_loading(env, options_parsing_result)?;
                    }
                    let value = info_item.get(configuration_supplier, env)?;
                    info_item_handler.add_info_item(key, &value)?;
                } else {
                    unknown_keys.insert(key.clone());
                }
            }
            if !unknown_keys.is_empty() {
                let message = format!(
                    "unknown key(s): {}",
                    unknown_keys
                        .iter()
                        .map(|key| format!(
                            "'{}'{}",
                            key,
                            SpellChecker::did_you_mean(key, items.keys())
                        ))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                env.get_reporter().handle(&Event::error(message.clone()));
                return Ok(Some(Self::create_failure_result(
                    &message,
                    ExitCode::COMMAND_LINE_ERROR,
                    failure_details::info_command::Code::KeyNotRecognized,
                )));
            }
        } else {
            // print them all
            configuration_supplier.get()?; // We'll need this later anyway
            for info_item in items.values() {
                if info_item.is_hidden() {
                    continue;
                }
                if info_item.needs_sync_package_loading() {
                    Self::ensure_sync_package_loading(env, options_parsing_result)?;
                }
                let value = info_item.get(configuration_supplier, env)?;
                info_item_handler.add_info_item(info_item.get_name(), &value)?;
            }
        }
        Ok(None)
    }

    // Java: com/google/devtools/build/lib/runtime/commands/InfoCommand.java:185 InfoCommand.ensureSyncPackageLoading
    fn ensure_sync_package_loading(
        env: &mut CommandEnvironment,
        options: &OptionsParsingResult,
    ) -> Result<(), AbruptExitException> {
        if !env.has_synced_package_loading() {
            env.sync_package_loading(options)?;
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/runtime/commands/InfoCommand.java:288 InfoCommand.createFailureResult
    fn create_failure_result(
        message: &str,
        exit_code: ExitCode,
        detailed_code: failure_details::info_command::Code,
    ) -> BlazeCommandResult {
        BlazeCommandResult::detailed_exit_code(DetailedExitCode::of_exit_code(
            exit_code,
            FailureDetail {
                message: message.to_string(),
                category: Some(Category::InfoCommand(failure_details::InfoCommand {
                    code: detailed_code as i32,
                })),
            },
        ))
    }

    /// The info items built into the info command, in Java's order. Panics on a duplicate name
    /// (`ImmutableMap.Builder.buildOrThrow`).
    // Java: com/google/devtools/build/lib/runtime/commands/InfoCommand.java:299 InfoCommand.getHardwiredInfoItemMap
    fn get_hardwired_info_item_map(
        command_options: Option<&OptionsParsingResult>,
        product_name: &str,
    ) -> IndexMap<String, Arc<dyn InfoItem>> {
        let hardwired_info_items: Vec<Arc<dyn InfoItem>> = vec![
            Arc::new(WorkspaceInfoItem::new()),
            Arc::new(InstallBaseInfoItem::new()),
            Arc::new(InstallMd5InfoItem::new()),
            Arc::new(OutputBaseInfoItem::new(product_name)),
            Arc::new(ExecutionRootInfoItem::new()),
            Arc::new(OutputPathInfoItem::new()),
            Arc::new(ClientEnv::new()),
            Arc::new(BlazeBinInfoItem::new(product_name)),
            Arc::new(BlazeGenfilesInfoItem::new(product_name)),
            Arc::new(BlazeTestlogsInfoItem::new(product_name)),
            Arc::new(ReleaseInfoItem::new(product_name)),
            Arc::new(ServerPidInfoItem::new(product_name)),
            Arc::new(ServerLogInfoItem::new(product_name)),
            Arc::new(PackagePathInfoItem::new(command_options)),
            Arc::new(UsedHeapSizeInfoItem::new()),
            Arc::new(UsedHeapSizeAfterGcInfoItem::new()),
            Arc::new(CommittedHeapSizeInfoItem::new()),
            Arc::new(MaxHeapSizeInfoItem::new()),
            Arc::new(GcTimeInfoItem::new()),
            Arc::new(GcCountInfoItem::new()),
            Arc::new(JavaRuntimeInfoItem::new()),
            Arc::new(JavaVirtualMachineInfoItem::new()),
            Arc::new(JavaHomeInfoItem::new()),
            Arc::new(CharacterEncodingInfoItem::new()),
            Arc::new(DefaultsPackageInfoItem::new()),
            Arc::new(BuildLanguageInfoItem::new()),
            Arc::new(DefaultPackagePathInfoItem::new(command_options)),
            Arc::new(StarlarkSemanticsInfoItem::new(command_options)),
            Arc::new(WorkerMetricsInfoItem::new()),
            Arc::new(LocalResourcesInfoItem::new()),
        ];
        let mut result: IndexMap<String, Arc<dyn InfoItem>> = IndexMap::new();
        for item in hardwired_info_items {
            let name = item.get_name().to_string();
            if result.insert(name.clone(), item).is_some() {
                panic!(
                    "IllegalArgumentException: Multiple entries with same key: {}",
                    name
                );
            }
        }
        result
    }

    // Java: com/google/devtools/build/lib/runtime/commands/InfoCommand.java:340 InfoCommand.getHardwiredInfoItemNames
    pub fn get_hardwired_info_item_names(product_name: &str) -> Vec<String> {
        Self::get_hardwired_info_item_map(None, product_name)
            .keys()
            .cloned()
            .collect()
    }

    /// The runtime's info items merged with the hardwired ones (which win), sorted by name.
    // Java: com/google/devtools/build/lib/runtime/commands/InfoCommand.java:204 InfoCommand.getInfoItemMap
    pub fn get_info_item_map(
        env: &CommandEnvironment,
        options_parsing_result: &OptionsParsingResult,
    ) -> BTreeMap<String, Arc<dyn InfoItem>> {
        let mut items: BTreeMap<String, Arc<dyn InfoItem>> = env
            .get_runtime()
            .get_info_items()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        items.extend(Self::get_hardwired_info_item_map(
            Some(options_parsing_result),
            env.get_runtime().get_product_name(),
        ));
        items
    }
}

impl BlazeCommand for InfoCommand {
    fn annotation(&self) -> &'static CommandAnnotation {
        &crate::command_registry::INFO_COMMAND
    }

    // Java: com/google/devtools/build/lib/runtime/commands/InfoCommand.java:169 InfoCommand.exec
    fn exec(
        &self,
        env: &mut CommandEnvironment,
        options_parsing_result: &OptionsParsingResult,
    ) -> BlazeCommandResult {
        env.get_reporter().switch_to_ansi_allowing_handler();
        let info_options = options_parsing_result
            .get_options::<InfoCommandOptions>()
            .expect("InfoCommand.Options");
        // Creating a BuildConfigurationValue is expensive and often unnecessary. Delay the
        // creation until it is needed. We memoize so that it's cached intra-command (it's still
        // created freshly on every command since the configuration can change across commands).
        let mut configuration_supplier =
            (self.configuration_supplier_factory)(env, options_parsing_result);

        let mut items = Self::get_info_item_map(env, options_parsing_result);
        let residue = options_parsing_result.get_residue();

        let mut info_item_handler = self.info_item_handler_factory.create(
            env,
            info_options.info_output_type,
            /* print_keys= */ residue.len() != 1,
        );
        let body = Self::exec_items(
            env,
            options_parsing_result,
            &info_options,
            configuration_supplier.as_mut(),
            &mut items,
            &residue,
            info_item_handler.as_mut(),
        );
        // try-with-resources: close() runs after the body; its IOException is suppressed when
        // the body threw.
        let close = info_item_handler.close();
        let outcome = match body {
            Ok(result) => match close {
                Ok(()) => Ok(result),
                Err(e) => Err(InfoException::Io(e)),
            },
            Err(e) => Err(e),
        };
        match outcome {
            Ok(Some(result)) => result,
            Ok(None) => BlazeCommandResult::success(),
            Err(InfoException::AbruptExit(e)) => {
                BlazeCommandResult::detailed_exit_code(e.get_detailed_exit_code().clone())
            }
            Err(InfoException::Io(e)) => Self::create_failure_result(
                &format!("Cannot write info block: {}", java_io_message(&e)),
                ExitCode::LOCAL_ENVIRONMENTAL_ERROR,
                failure_details::info_command::Code::AllInfoWriteFailure,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The oracle's `bazel help info-keys` (Bazel 9.3.2): every info key (hardwired and from
    /// Bazel's modules) with its description, sorted by name.
    const ORACLE_INFO_KEYS: &str = "\
bazel-bin               Configuration dependent directory for binaries.
bazel-genfiles          Configuration dependent directory for generated files.
bazel-testlogs          Configuration dependent directory for logs from a test run.
build-language          A protobuffer with the build language structure
character-encoding      Information about the character encoding used by the running JVM.
client-env              The specifications that need to be added to the project-specific rc file to freeze the current client environment
command_log             Location of the log containing the output from the build commands.
committed-heap-size     The amount of memory in bytes that is committed for the Java virtual machine to use
default-package-path    The default package path
defaults-package        Obsolete. Retained for backwards compatibility.
execution_root          A directory that makes all input and output files visible to the build.
gc-count                Number of garbage collection runs.
gc-time                 The approximate accumulated time spend on garbage collection.
install_base            The installation base directory.
install_md5             The logical checksum of the Blaze server.
java-home               Location of the current Java runtime.
java-runtime            Name and version of the current Java runtime environment.
java-vm                 Name and version of the current Java virtual machine.
local_resources         Auto detected local resources
max-heap-size           The maximum amount of memory in bytes that can be used for memory management.
output_base             A directory for shared bazel state as well as tool and strategy specific subdirectories.
output_path             Output directory
package_path            The search path for resolving package labels.
peak-heap-size          The peak amount of used memory in bytes after any full GC during the most recent invocation.
release                 bazel release identifier
repository_cache        The location of the repository download cache used
server_log              bazel server log path
server_pid              bazel process id
starlark-semantics      The effective set of Starlark semantics option values.
used-heap-size          The amount of used memory in bytes. Note that this is not a good indicator of the actual memory use, as it includes any remaining inaccessible memory.
used-heap-size-after-gc The amount of used memory in bytes after a call to System.gc().
worker_metrics          persistent worker metrics
workspace               The working directory of the server.
";

    /// The hardwired items plus Bazel's module items, merged like `getInfoItemMap`.
    fn all_bazel_items() -> BTreeMap<String, Arc<dyn InfoItem>> {
        let module_items: Vec<Arc<dyn InfoItem>> = vec![
            Arc::new(module_items::CommandLogInfoItem::new()),
            Arc::new(module_items::RepositoryCacheInfoItem::new()),
            Arc::new(module_items::PeakMemInfoItem::new()),
        ];
        let mut items: BTreeMap<String, Arc<dyn InfoItem>> = module_items
            .into_iter()
            .map(|i| (i.get_name().to_string(), i))
            .collect();
        let empty = blaze_options::OptionsParser::builder().build().unwrap();
        items.extend(InfoCommand::get_hardwired_info_item_map(
            Some(&empty),
            "bazel",
        ));
        items
    }

    #[test]
    fn info_keys_match_oracle() {
        let mut listing = String::new();
        for item in all_bazel_items().values() {
            // HelpCommand.emitInfoKeysHelp
            listing.push_str(&format!(
                "{:<23} {}\n",
                item.get_name(),
                item.get_description()
            ));
        }
        assert_eq!(listing, ORACLE_INFO_KEYS);
    }

    /// The keys the oracle's argumentless `bazel info` prints (non-hidden), in order.
    #[test]
    fn non_hidden_keys_match_oracle_info_listing() {
        let shown: Vec<String> = all_bazel_items()
            .values()
            .filter(|i| !i.is_hidden())
            .map(|i| i.get_name().to_string())
            .collect();
        assert_eq!(
            shown,
            [
                "bazel-bin",
                "bazel-genfiles",
                "bazel-testlogs",
                "character-encoding",
                "command_log",
                "committed-heap-size",
                "execution_root",
                "gc-count",
                "gc-time",
                "install_base",
                "java-home",
                "java-runtime",
                "java-vm",
                "local_resources",
                "max-heap-size",
                "output_base",
                "output_path",
                "package_path",
                "release",
                "repository_cache",
                "server_log",
                "server_pid",
                "used-heap-size",
                "workspace",
            ]
        );
    }

    #[test]
    fn hardwired_info_item_names_in_java_order() {
        assert_eq!(
            InfoCommand::get_hardwired_info_item_names("bazel"),
            [
                "workspace",
                "install_base",
                "install_md5",
                "output_base",
                "execution_root",
                "output_path",
                "client-env",
                "bazel-bin",
                "bazel-genfiles",
                "bazel-testlogs",
                "release",
                "server_pid",
                "server_log",
                "package_path",
                "used-heap-size",
                "used-heap-size-after-gc",
                "committed-heap-size",
                "max-heap-size",
                "gc-time",
                "gc-count",
                "java-runtime",
                "java-vm",
                "java-home",
                "character-encoding",
                "defaults-package",
                "build-language",
                "default-package-path",
                "starlark-semantics",
                "worker_metrics",
                "local_resources",
            ]
        );
    }

    /// Oracle: `bazel info nosuchkey relase` prints
    /// `ERROR: unknown key(s): 'nosuchkey', 'relase' (did you mean 'release'?)`.
    #[test]
    fn unknown_key_suggestion_matches_oracle() {
        let items = all_bazel_items();
        let message = format!(
            "unknown key(s): {}",
            ["nosuchkey", "relase"]
                .iter()
                .map(|key| format!("'{}'{}", key, SpellChecker::did_you_mean(key, items.keys())))
                .collect::<Vec<_>>()
                .join(", ")
        );
        assert_eq!(
            message,
            "unknown key(s): 'nosuchkey', 'relase' (did you mean 'release'?)"
        );
    }

    #[test]
    fn unknown_key_failure_result_exit_code() {
        let result = InfoCommand::create_failure_result(
            "unknown key(s): 'x'",
            ExitCode::COMMAND_LINE_ERROR,
            failure_details::info_command::Code::KeyNotRecognized,
        );
        assert_eq!(result.get_exit_code().get_numeric_exit_code(), 2);
    }
}
