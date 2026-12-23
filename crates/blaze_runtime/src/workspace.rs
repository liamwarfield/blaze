//! `BlazeWorkspace`: the workspace-specific state of the server (directories, caches).
//!
//! PORT: W1 subset. The action cache, bin tools, syscall cache and package locator are added
//! with the waves that need them; of the Skyframe executor, what outlives a command is
//! `blaze_sky_top::incremental::SkyframeIncrementalState`.

use std::io::Write;

use blaze_vfs::Path;

use crate::directories::BlazeDirectories;

/// The logger's name (Java `GoogleLogger.forEnclosingClass()`).
const LOGGER_CLASS: &str = "com.google.devtools.build.lib.runtime.BlazeWorkspace";

/// The modules `ModuleFileFunction` treats as built-in (implicit dependencies of every module,
/// each with its non-registry override).
pub type BuiltinModules =
    indexmap::IndexMap<String, blaze_bzlmod_model::module::NonRegistryOverride>;

/// Builder class to create a `BlazeWorkspace`: what the modules add in `workspaceInit`.
///
/// PORT: of Java's builder only the diff awareness factories (`addDiffAwarenessFactory`); the
/// rest builds the server's Skyframe executor, which Blaze creates per command.
// The rest of the builder configures the server's SkyframeExecutor, which Blaze builds per
// command from the command's options (`blaze_sky_top::skyframe_executor::SkyframeExecutor::create`,
// with the repository functions of `blaze_repo_rules::setup` and the workspace status of
// `blaze_actions`), keeping only its graph between commands:
// PORT: skipped, executor built per command: WorkspaceBuilder.setSkyframeExecutorFactory
// PORT: ported elsewhere, in blaze_runtime/src/commands/query.rs create_skyframe_executor_internal (built per command, decision D6): SequencedSkyframeExecutorFactory.create
// Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorFactory.java:30 SequencedSkyframeExecutorFactory
// PORT: ported elsewhere, in blaze_sky_top/src/skyframe_executor.rs: WorkspaceBuilder.build
// PORT: skipped, a sizing hint of the cache's maps: WorkspaceBuilder.getSyscallCacheInitialCapacity
// PORT: skipped, executor built per command: WorkspaceBuilder.addSkyFunction, WorkspaceBuilder.addSkyFunctions
// PORT: skipped, executor built per command: WorkspaceBuilder.setRepoContentsCachePathSupplier
// PORT: skipped, executor built per command: WorkspaceBuilder.setSkyKeyStateReceiver
// PORT: skipped, memory instrumentation: WorkspaceBuilder.setAllocationTracker
// PORT: skipped, remote analysis caching (out of scope): WorkspaceBuilder.setAnalysisCodecRegistrySupplier
// PORT: skipped, remote analysis caching (out of scope): WorkspaceBuilder.setRemoteAnalysisCachingServicesSupplier
// Java: com/google/devtools/build/lib/runtime/WorkspaceBuilder.java:48 WorkspaceBuilder
pub struct WorkspaceBuilder {
    diff_awareness_factories:
        Vec<std::sync::Arc<dyn blaze_sky_loading::diff_awareness::DiffAwarenessFactory>>,
    allow_external_repositories: bool,
    /// Java `syscallCache` (`None`: a `DefaultSyscallCache`, made by the server's state).
    syscall_cache: Option<std::sync::Arc<dyn blaze_vfs::syscall_cache::SyscallCache>>,
    /// Java `workspaceStatusActionFactory`. PORT: `None` is the factory of
    /// `BazelWorkspaceStatusModule` (made where it is used, blaze_analysis `analysis_services`).
    workspace_status_action_factory: Option<
        std::sync::Arc<
            dyn blaze_actions::analysis::workspace_status_action::WorkspaceStatusActionFactory,
        >,
    >,
    // Java: com/google/devtools/build/lib/runtime/WorkspaceBuilder.java:50 WorkspaceBuilder.binTools
    bin_tools: std::sync::Arc<blaze_exec::exec::bin_tools::BinTools>,
    /// The built-in modules of the `ModuleFileFunction` a module added (see
    /// [`WorkspaceBuilder::set_module_file_function_builtin_modules`]); `None` if none did.
    module_file_function_builtin_modules: Option<BuiltinModules>,
}

impl WorkspaceBuilder {
    /// PORT: Java also takes the `BlazeDirectories`, which the runtime hands to
    /// [`BlazeWorkspace::new`] here.
    // Java: com/google/devtools/build/lib/runtime/WorkspaceBuilder.java:72 WorkspaceBuilder.<init>
    pub(crate) fn new(bin_tools: std::sync::Arc<blaze_exec::exec::bin_tools::BinTools>) -> Self {
        WorkspaceBuilder {
            diff_awareness_factories: Vec::new(),
            // The field's default in Java (WorkspaceBuilder.java line 65).
            allow_external_repositories: true,
            syscall_cache: None,
            workspace_status_action_factory: None,
            bin_tools,
            module_file_function_builtin_modules: None,
        }
    }
}

impl WorkspaceBuilder {
    /// Add a `DiffAwareness` factory. These will be used to determine which files, if any,
    /// changed between Blaze commands. Note that these factories are attempted in the order in
    /// which they are added to this class, so order matters - in order to guarantee a specific
    /// order, only a single module should add such factories.
    // Java: com/google/devtools/build/lib/runtime/WorkspaceBuilder.java:202 WorkspaceBuilder.addDiffAwarenessFactory
    pub fn add_diff_awareness_factory(
        &mut self,
        factory: std::sync::Arc<dyn blaze_sky_loading::diff_awareness::DiffAwarenessFactory>,
    ) -> &mut Self {
        self.diff_awareness_factories.push(factory);
        self
    }

    /// Whether the workspace's Skyframe tracks what external repositories need: the transitive
    /// packages of configured targets and aspects (for `RepoMappingManifestAction`), the execroot
    /// symlinks of external repositories, and the check of their files for changes.
    // Java: com/google/devtools/build/lib/runtime/WorkspaceBuilder.java:224 WorkspaceBuilder.allowExternalRepositories
    pub fn allow_external_repositories(&mut self, allow_external_repositories: bool) -> &mut Self {
        self.allow_external_repositories = allow_external_repositories;
        self
    }

    // Java: com/google/devtools/build/lib/runtime/WorkspaceBuilder.java:188 WorkspaceBuilder.setSyscallCache
    pub fn set_syscall_cache(
        &mut self,
        syscall_cache: std::sync::Arc<dyn blaze_vfs::syscall_cache::SyscallCache>,
    ) -> &mut Self {
        blaze_util::check_state!(self.syscall_cache.is_none(), "Set twice");
        self.syscall_cache = Some(syscall_cache);
        self
    }

    /// `addSkyFunction(SkyFunctions.MODULE_FILE, new ModuleFileFunction(..., builtinModules))`
    /// as far as a module chooses it: the built-in modules.
    ///
    /// PORT: the executor is built per command, so the workspace keeps the one argument a module
    /// chooses and each command's executor makes its `ModuleFileFunction` with it (`None`, no
    /// module added one: the executor's own, `ModuleFileFunction.getBuiltinModules()`).
    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:242 BazelRepositoryModule.workspaceInit
    pub fn set_module_file_function_builtin_modules(
        &mut self,
        builtin_modules: BuiltinModules,
    ) -> &mut Self {
        self.module_file_function_builtin_modules = Some(builtin_modules);
        self
    }

    // Java: com/google/devtools/build/lib/runtime/WorkspaceBuilder.java:168 WorkspaceBuilder.setWorkspaceStatusActionFactory
    pub fn set_workspace_status_action_factory(
        &mut self,
        workspace_status_action_factory: std::sync::Arc<
            dyn blaze_actions::analysis::workspace_status_action::WorkspaceStatusActionFactory,
        >,
    ) -> &mut Self {
        blaze_util::check_state!(
            self.workspace_status_action_factory.is_none(),
            "At most one workspace status action factory supported."
        );
        self.workspace_status_action_factory = Some(workspace_status_action_factory);
        self
    }
}

// LineBufferedOutputStream has no user at the pin.
// PORT: skipped, unused at the pin: LineBufferedOutputStream.flushBuffer, LineBufferedOutputStream.write
// PORT: skipped, unused at the pin: LineBufferedOutputStream.flush, LineBufferedOutputStream.close

/// This class represents a workspace, and contains operations and data related to it.
// Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:68 BlazeWorkspace
pub struct BlazeWorkspace {
    directories: BlazeDirectories,
    /// Java `skyframeExecutor`: what of it outlives a command (the kept graph and its sync
    /// state, see `blaze_sky_top::incremental`).
    incremental_state: std::sync::Arc<blaze_sky_top::incremental::SkyframeIncrementalState>,
    /// Java `actionCache`: the action cache held between commands.
    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:99 BlazeWorkspace.actionCache
    persistent_action_cache:
        std::sync::Arc<blaze_buildtool::buildtool::execution_tool::PersistentActionCacheHolder>,
    /// Java `workspaceStatusActionFactory` (handed to the server's Skyframe executor); `None`
    /// is `BazelWorkspaceStatusModule`'s, see [`WorkspaceBuilder`].
    workspace_status_action_factory: Option<
        std::sync::Arc<
            dyn blaze_actions::analysis::workspace_status_action::WorkspaceStatusActionFactory,
        >,
    >,
    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:76 BlazeWorkspace.binTools
    bin_tools: std::sync::Arc<blaze_exec::exec::bin_tools::BinTools>,
    /// The built-in modules for each command's `ModuleFileFunction` (see
    /// [`WorkspaceBuilder::set_module_file_function_builtin_modules`]).
    module_file_function_builtin_modules: Option<BuiltinModules>,
}

impl BlazeWorkspace {
    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:69 BlazeWorkspace.DO_NOT_BUILD_FILE_NAME
    pub const DO_NOT_BUILD_FILE_NAME: &'static str = "DO_NOT_BUILD_HERE";

    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:156 BlazeWorkspace.<init>
    pub fn new(directories: BlazeDirectories, builder: WorkspaceBuilder) -> Self {
        let allow_external_repositories = builder.allow_external_repositories;
        let syscall_cache = builder.syscall_cache;
        let ws = BlazeWorkspace {
            directories,
            persistent_action_cache: std::sync::Arc::new(
                blaze_buildtool::buildtool::execution_tool::PersistentActionCacheHolder::new(),
            ),
            workspace_status_action_factory: builder.workspace_status_action_factory,
            bin_tools: builder.bin_tools,
            module_file_function_builtin_modules: builder.module_file_function_builtin_modules,
            // PORT: Blaze-only (decision D6): `BLAZE_INCREMENTAL` of the server's environment.
            incremental_state: std::sync::Arc::new(
                blaze_sky_top::incremental::SkyframeIncrementalState::new(
                    blaze_sky_top::incremental::KeepGraphMode::from_process_environment(),
                    builder.diff_awareness_factories,
                ),
            ),
        };
        // Java hands it to the server's one SkyframeExecutor at its construction
        // (SkyframeExecutorFactory); Blaze builds an executor per command (decision D6), so the
        // state that outlives commands holds it and gives it to each command's executor.
        ws.incremental_state
            .set_allow_external_repositories(allow_external_repositories);
        if let Some(syscall_cache) = syscall_cache {
            ws.incremental_state.set_syscall_cache(syscall_cache);
        }
        if ws.directories.in_workspace() {
            ws.write_output_base_readme_file();
            ws.write_do_not_build_here_files();
        }
        // Not ported, dead at the pin: outputBaseFilesystemTypeName
        // (FileSystemUtils.getFileSystem) is read only by
        // CommandEnvironment.determineOutputFileSystem (CommandEnvironment.java:997), which
        // feeds only BuildStartingEvent.outputFileSystem (BuildStartingEvent.java:45), and
        // nothing at the pin reads that.
        ws
    }

    /// The workspace status action factory a module set (`None`: Bazel's).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1491 SkyframeExecutor.createWorkspaceStatusAction
    pub fn get_workspace_status_action_factory(
        &self,
    ) -> Option<
        &std::sync::Arc<
            dyn blaze_actions::analysis::workspace_status_action::WorkspaceStatusActionFactory,
        >,
    > {
        self.workspace_status_action_factory.as_ref()
    }

    /// The built-in modules a module chose for the `ModuleFileFunction` of each command's
    /// executor (`None`: the executor's own).
    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:232 BazelRepositoryModule.workspaceInit
    pub fn get_module_file_function_builtin_modules(&self) -> Option<&BuiltinModules> {
        self.module_file_function_builtin_modules.as_ref()
    }

    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:212 BlazeWorkspace.getBinTools
    pub fn get_bin_tools(&self) -> &std::sync::Arc<blaze_exec::exec::bin_tools::BinTools> {
        &self.bin_tools
    }

    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:200 BlazeWorkspace.getDirectories
    pub fn get_directories(&self) -> &BlazeDirectories {
        &self.directories
    }

    /// Returns the working directory of the server.
    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:222 BlazeWorkspace.getWorkspace
    pub fn get_workspace(&self) -> Option<&Path> {
        self.directories.get_working_directory()
    }

    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:231 BlazeWorkspace.getOutputBase
    pub fn get_output_base(&self) -> &Path {
        self.directories.get_output_base()
    }

    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:244 BlazeWorkspace.getInstallBase
    pub fn get_install_base(&self) -> &Path {
        self.directories.get_install_base()
    }

    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:254 BlazeWorkspace.getActionCacheDirectory
    fn get_action_cache_directory(&self) -> Path {
        self.get_output_base().get_child("action_cache")
    }

    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:264 BlazeWorkspace.getCorruptedActionCacheDirectory
    fn get_corrupted_action_cache_directory(&self) -> Path {
        self.get_output_base().get_child("action_cache.bad")
    }

    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:274 BlazeWorkspace.getActionCacheTmpDirectory
    fn get_action_cache_tmp_directory(&self) -> Path {
        self.get_output_base().get_child("action_cache.tmp")
    }

    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:465 BlazeWorkspace.doesAllowExternalRepositories
    pub fn does_allow_external_repositories(&self) -> bool {
        self.incremental_state.allow_external_repositories()
    }

    /// The Skyframe state that outlives a command.
    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:205 BlazeWorkspace.getSkyframeExecutor
    /// The workspace's in-memory action cache (`actionCache`, with
    /// `getPersistentActionCache` and `getOrLoadPersistentActionCache`).
    pub fn persistent_action_cache(
        &self,
    ) -> &std::sync::Arc<blaze_buildtool::buildtool::execution_tool::PersistentActionCacheHolder>
    {
        &self.persistent_action_cache
    }

    pub fn get_incremental_state(
        &self,
    ) -> &std::sync::Arc<blaze_sky_top::incremental::SkyframeIncrementalState> {
        &self.incremental_state
    }

    /// Reinitializes the Skyframe evaluator, dropping all previously computed values.
    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:366 BlazeWorkspace.resetEvaluator
    pub fn reset_evaluator(&self) {
        self.incremental_state.reset_evaluator();
    }

    /// Removes in-memory and on-disk action caches.
    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:371 BlazeWorkspace.clearCaches
    pub fn clear_caches(&self) -> std::io::Result<()> {
        // if (actionCache != null) actionCache.clear(); actionCache = null;
        self.persistent_action_cache.clear();
        self.get_action_cache_directory().delete_tree()?;
        self.get_corrupted_action_cache_directory().delete_tree()?;
        self.get_action_cache_tmp_directory().delete_tree()?;
        Ok(())
    }

    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:184 BlazeWorkspace.writeOutputBaseReadmeFile
    fn write_output_base_readme_file(&self) {
        let workspace = self.get_workspace().expect("checkNotNull");
        let output_base_readme_file = self.get_output_base().get_relative_str("README");
        let lines = [
            format!("WORKSPACE: {}", workspace.get_path_string()),
            String::new(),
            "The first line of this file is intentionally easy to parse for various".to_string(),
            "interactive scripting and debugging purposes.  But please DO NOT write programs"
                .to_string(),
            "that exploit it, as they will be broken by design: it is not possible to".to_string(),
            "reverse engineer the set of source trees or the --package_path from the output"
                .to_string(),
            "tree, and if you attempt it, you will fail, creating subtle and".to_string(),
            "hard-to-diagnose bugs, that will no doubt get blamed on changes made by the"
                .to_string(),
            "Bazel team.".to_string(),
            String::new(),
            "This directory was generated by Bazel.".to_string(),
            "Do not attempt to modify or delete any files in this directory.".to_string(),
            "Among other issues, Bazel's file system caching assumes that".to_string(),
            "only Bazel will modify this directory and the files in it,".to_string(),
            "so if you change anything here you may mess up Bazel's cache.".to_string(),
        ];
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:422 BlazeWorkspace.writeOutputBaseReadmeFile
        if let Err(e) =
            blaze_vfs::file_system_utils::write_iso_latin1(&output_base_readme_file, &lines)
        {
            // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:440 BlazeWorkspace.writeOutputBaseReadmeFile
            blaze_util::server_logger::warning(
                LOGGER_CLASS,
                "writeOutputBaseReadmeFile",
                &format!("Couldn't write to '{output_base_readme_file}'"),
                Some(&blaze_vfs::java_exception_class::vfs_exception_to_string(
                    &e,
                )),
            );
        }
    }

    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:444 BlazeWorkspace.writeDoNotBuildHereFile
    fn write_do_not_build_here_file(&self, file_path: &Path) {
        let workspace = self.get_workspace().expect("checkNotNull");
        let result = file_path
            .get_parent_directory()
            .map_or(Ok(()), |parent| parent.create_directory_and_parents())
            .and_then(|()| {
                // FileSystemUtils.writeContent(filePath, ISO_8859_1, getWorkspace().toString()).
                file_path.get_output_stream().and_then(|mut out| {
                    out.write_all(&blaze_util::string_encoding::latin1_encode_lossy(
                        workspace.get_path_string(),
                    ))
                })
            });
        if let Err(e) = result {
            // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:449 BlazeWorkspace.writeDoNotBuildHereFile
            blaze_util::server_logger::warning(
                LOGGER_CLASS,
                "writeDoNotBuildHereFile",
                &format!("Couldn't write to '{file_path}'"),
                Some(&blaze_vfs::java_exception_class::vfs_exception_to_string(
                    &e,
                )),
            );
        }
    }

    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:453 BlazeWorkspace.writeDoNotBuildHereFile
    fn write_do_not_build_here_files(&self) {
        self.write_do_not_build_here_file(
            &self
                .get_output_base()
                .get_relative_str(Self::DO_NOT_BUILD_FILE_NAME),
        );
        self.write_do_not_build_here_file(
            &self
                .get_output_base()
                .get_relative_str("execroot")
                .get_relative_str(Self::DO_NOT_BUILD_FILE_NAME),
        );
    }
}
