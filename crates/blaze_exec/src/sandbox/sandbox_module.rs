//! Port of `lib/sandbox/SandboxModule.java`: the module that provides the sandboxed spawn
//! strategies.

use std::io;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

use blaze_events::Event;
use blaze_optdefs::misc::sandbox_options::SandboxOptions;
use blaze_options::TriState;
use blaze_protos::failure_details::{FailureDetail, failure_detail};
use blaze_shell::{JavaFile, SubprocessBuilder, SubprocessBuilderStreamAction};
use blaze_util::Fingerprint;
use blaze_vfs::{FileSystemExt, Path, PathFragment};
use indexmap::IndexMap;

use super::asynchronous_tree_deleter::{AsynchronousTreeDeleter, MOVED_TRASH_DIR};
use super::docker_sandboxed_spawn_runner::DockerSandboxedSpawnRunner;
use super::docker_sandboxed_strategy::DockerSandboxedStrategy;
use super::linux_sandboxed_spawn_runner::LinuxSandboxedSpawnRunner;
use super::linux_sandboxed_strategy::LinuxSandboxedStrategy;
use super::process_wrapper_sandboxed_spawn_runner::ProcessWrapperSandboxedSpawnRunner;
use super::process_wrapper_sandboxed_strategy::ProcessWrapperSandboxedStrategy;
use super::sandbox_helpers::{INACCESSIBLE_HELPER_DIR, INACCESSIBLE_HELPER_FILE};
use super::sandbox_stash::{self, SandboxStash};
use super::synchronous_tree_deleter::SynchronousTreeDeleter;
use crate::exec::exec_command_environment::ExecCommandEnvironment;
use crate::exec::spawn_runner::SpawnRunner;
use crate::exec::spawn_strategy_registry::SpawnStrategyRegistryBuilder;
use crate::exec::tree_deleter::TreeDeleter;

// Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:60 SandboxModule.MAC_INDEX_FILE
const MAC_INDEX_FILE: &str = ".DS_Store";

// Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:62 SandboxModule.SANDBOX_BASE_PERSISTENT_DIRS
const SANDBOX_BASE_PERSISTENT_DIRS: [&str; 4] = [
    MAC_INDEX_FILE,
    sandbox_stash::SANDBOX_STASH_BASE,
    sandbox_stash::TEMPORARY_SANDBOX_STASH_BASE,
    MOVED_TRASH_DIR,
];

/// `BlazeRuntime.getProductName()`.
// PORT: Blaze reports Bazel's product name (docs/decisions.md, version impersonation); the
// command environment seam does not carry it.
const PRODUCT_NAME: &str = "bazel";

/// Tracks whether we are issuing the very first build within this Bazel server instance.
// Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:72 SandboxModule.firstBuild
static FIRST_BUILD: AtomicBool = AtomicBool::new(true);

/// The tree deleter in use, and whether it is the asynchronous one (Java `instanceof` checks).
#[derive(Clone)]
enum TreeDeleterKind {
    Synchronous(Arc<SynchronousTreeDeleter>),
    Asynchronous(Arc<AsynchronousTreeDeleter>),
}

impl TreeDeleterKind {
    fn as_tree_deleter(&self) -> Arc<dyn TreeDeleter> {
        match self {
            TreeDeleterKind::Synchronous(d) => d.clone(),
            TreeDeleterKind::Asynchronous(d) => d.clone(),
        }
    }
}

/// This module provides the Sandbox spawn strategy.
// Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:58 SandboxModule
pub struct SandboxModule {
    /// Environment for the running command.
    env: Option<ExecCommandEnvironment>,
    /// Path to the location of the sandboxes.
    sandbox_base: Option<Path>,
    /// Collection of spawn runner instantiated during the executor setup.
    ///
    /// We need this information to clean up the heavy subdirectories of the sandbox base on build
    /// completion but to avoid wiping the whole sandbox base itself, which could be problematic
    /// across builds.
    spawn_runners: Vec<Arc<dyn SpawnRunner>>,
    /// The Docker runners among `spawn_runners`, which Java registers on the command's event bus
    /// for `CommandCompleteEvent`.
    docker_runners: Vec<Arc<DockerSandboxedSpawnRunner>>,
    /// Handler to process expensive tree deletions, potentially outside of the critical path.
    ///
    /// Sandboxing creates one separate tree for each action, and this tree is used to run the
    /// action commands in. These trees are disjoint for all actions and have unique identifiers.
    /// Therefore, there is no need for their deletion (which can be very expensive) to happen in
    /// the critical path -- so if the user so wishes, we process those deletions asynchronously.
    tree_deleter: Option<TreeDeleterKind>,
    /// Whether to remove the sandbox worker directories after a build or not. Useful for
    /// debugging to inspect the state of files on failures.
    should_cleanup_sandbox_base: bool,
}

/// The fields of Java's `SandboxModule` that outlive a command: the module is one object per
/// server, and `sandboxBase` and `treeDeleter` keep the values of the last build (read by the
/// next build's tree deleter choice and by `cleanStarting` of a `clean` command).
///
/// PORT: Blaze makes a `SandboxModule` per build (`blaze_buildtool`'s execution setup); each one
/// starts from these values and writes them back, so that together they behave as the one
/// server-lived module.
static SERVER_FIELDS: LazyLock<parking_lot::Mutex<(Option<Path>, Option<TreeDeleterKind>)>> =
    LazyLock::new(|| parking_lot::Mutex::new((None, None)));

/// Whether the running command made a `SandboxModule` (a build's execution setup), whose
/// `afterCommand` then runs instead of the server's ([`SandboxModule::after_command_for_server`]).
static COMMAND_HAS_EXECUTION_MODULE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

impl SandboxModule {
    pub fn new() -> SandboxModule {
        let (sandbox_base, tree_deleter) = SERVER_FIELDS.lock().clone();
        SandboxModule {
            env: None,
            sandbox_base,
            spawn_runners: Vec::new(),
            docker_runners: Vec::new(),
            tree_deleter,
            should_cleanup_sandbox_base: false,
        }
    }

    /// Computes the path to the sandbox base tree for the given running command.
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:113 SandboxModule.computeSandboxBase
    pub fn compute_sandbox_base(
        options: &SandboxOptions,
        env: &ExecCommandEnvironment,
    ) -> io::Result<Path> {
        if options.sandbox_base.is_empty() {
            Ok(env.output_base.get_relative_str("sandbox"))
        } else {
            let dir_name = format!(
                "{}-sandbox.{}",
                PRODUCT_NAME,
                Fingerprint::get_hex_digest(env.output_base.get_path_string())
            );
            let file_system = &env.file_system;
            // PORT: skipped, darwin only (no symlink resolution on macOS).
            let resolved_sandbox_base = file_system
                .get_path(&options.sandbox_base)
                .resolve_symbolic_links()?;
            Ok(resolved_sandbox_base.get_relative_str(&dir_name))
        }
    }

    /// `beforeCommand(env)`.
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:134 SandboxModule.beforeCommand
    pub fn before_command(&mut self, env: &ExecCommandEnvironment) {
        // We can't assert that env is null because the Blaze runtime does not guarantee that
        // afterCommand() will be called if the command fails due to, e.g. a syntax error.
        self.env = Some(env.clone());
        // The server's afterCommand is this module's (see after_command_for_server).
        COMMAND_HAS_EXECUTION_MODULE.store(true, std::sync::atomic::Ordering::SeqCst);
        // PORT: event bus registration dropped; `clean_starting` is called directly.

        // Don't attempt cleanup unless the executor is initialized.
        self.should_cleanup_sandbox_base = false;
    }

    /// `registerSpawnStrategies(registryBuilder, env)`.
    ///
    /// On error the caller throws Java's `AbruptExitException` with
    /// [`initialization_failure_detail`].
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:145 SandboxModule.registerSpawnStrategies
    pub fn register_spawn_strategies(
        &mut self,
        registry_builder: &mut SpawnStrategyRegistryBuilder,
        env: &ExecCommandEnvironment,
    ) -> io::Result<()> {
        // PORT: Java requires beforeCommand to have set `env` (checkNotNull); callers that do not
        // call `before_command` get the same state here.
        if self.env.is_none() {
            self.before_command(env);
        }
        self.setup(env, registry_builder)
    }

    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:174 SandboxModule.shouldUseWindowsSandbox
    fn should_use_windows_sandbox(
        requested: TriState,
        binary: &PathFragment,
        client_env: &IndexMap<String, String>,
    ) -> io::Result<bool> {
        Ok(match requested {
            TriState::AUTO => windows_sandbox_is_available(binary, client_env),
            TriState::NO => false,
            TriState::YES => {
                if !windows_sandbox_is_available(binary, client_env) {
                    return Err(io::Error::other(format!(
                        "windows-sandbox explicitly requested but \"{}\" could not be found or is not valid",
                        binary
                    )));
                }
                true
            }
        })
    }

    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:192 SandboxModule.setup
    fn setup(
        &mut self,
        cmd_env: &ExecCommandEnvironment,
        builder: &mut SpawnStrategyRegistryBuilder,
    ) -> io::Result<()> {
        let env = self
            .env
            .clone()
            .expect("env not initialized; was beforeCommand called?");
        let options: Arc<SandboxOptions> = env.sandbox_options.clone();
        let sandbox_base = SandboxModule::compute_sandbox_base(&options, &env)?;
        self.sandbox_base = Some(sandbox_base.clone());
        let trash_base = sandbox_base.get_relative_str(MOVED_TRASH_DIR);

        // Do not remove the sandbox base when --sandbox_debug was specified so that people can
        // check out the contents of the generated sandbox directories.
        self.should_cleanup_sandbox_base = !options.sandbox_debug;

        // If there happens to be any live tree deleter from a previous build and it's different
        // than the one we want now, leave it alone (i.e. don't attempt to wait for pending
        // deletions). Its deletions shouldn't overlap any new directories we create during this
        // build (because the identifiers in the subdirectories will be different).
        if options.async_tree_delete_idle_threads == 0 {
            if !matches!(self.tree_deleter, Some(TreeDeleterKind::Synchronous(_))) {
                self.tree_deleter = Some(TreeDeleterKind::Synchronous(Arc::new(
                    SynchronousTreeDeleter,
                )));
            }
        } else {
            let reuse = matches!(
                &self.tree_deleter,
                Some(TreeDeleterKind::Asynchronous(d)) if d.get_trash_base() == &trash_base
            );
            if !reuse {
                if let Some(d) = &self.tree_deleter {
                    d.as_tree_deleter().shutdown();
                }
                self.tree_deleter = Some(TreeDeleterKind::Asynchronous(Arc::new(
                    AsynchronousTreeDeleter::new(trash_base.clone()),
                )));
                FIRST_BUILD.store(true, Ordering::SeqCst);
            }
        }
        *SERVER_FIELDS.lock() = (self.sandbox_base.clone(), self.tree_deleter.clone());
        let tree_deleter = self
            .tree_deleter
            .as_ref()
            .expect("set above")
            .as_tree_deleter();
        // PORT: CommandEnvironment.getWorkspaceName() is the exec root's base name.
        {
            // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:220 SandboxModule.setup (profile)
            let _c = blaze_util::profiler::Profiler::instance().profile(
                blaze_util::profiler::ProfilerTask::INFO,
                "SandboxStash.initialize",
            );
            SandboxStash::initialize(
                env.exec_root.get_base_name(),
                &sandbox_base,
                &options,
                &*tree_deleter,
            );
        }

        // SpawnExecutionPolicy#getId returns unique base directories for each sandboxed action
        // during the life of a Bazel server instance so we don't need to worry about stale
        // directories from previous builds. However, on the very first build of an instance of
        // the server, we must wipe old contents to avoid reusing stale directories.
        if FIRST_BUILD.load(Ordering::SeqCst) && sandbox_base.exists() {
            let cleaned: io::Result<()> = (|| {
                if trash_base.exists() {
                    // Delete stale trash from a previous server instance.
                    let stale_trash = get_stale_trash_dir(&trash_base);
                    trash_base.rename_to(&stale_trash)?;
                    trash_base.create_directory()?;
                    tree_deleter.delete_tree(&stale_trash)?;
                } else {
                    trash_base.create_directory()?;
                }
                // We can delete other dirs asynchronously (if the flag is on).
                for entry in sandbox_base.get_directory_entries()? {
                    if entry.get_base_name() == MOVED_TRASH_DIR {
                        continue;
                    }
                    if entry.get_base_name() == INACCESSIBLE_HELPER_DIR {
                        entry.delete_tree()?;
                    } else if entry.is_directory() {
                        tree_deleter.delete_tree(&entry)?;
                    } else {
                        entry.delete()?;
                    }
                }
                Ok(())
            })();
            if cleaned.is_err() {
                // We have observed asynchronous deletion failing when running Bazel under Docker,
                // see #21719. Different RUN commands with `bazel build` will write to different
                // layers in the docker image. The overlay filesystem is different and the renaming
                // of the directories that we need to do for asynchronous deletion will fail. When
                // that happens we fall back to synchronous deletion here.
                sandbox_base.delete_tree()?;
            }
        }
        FIRST_BUILD.store(false, Ordering::SeqCst);
        sandbox_base.create_directory_and_parents()?;
        trash_base.create_directory()?;

        let windows_sandbox_path = PathFragment::create(&options.windows_sandbox_path);
        let windows_sandbox_supported = {
            // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:267 SandboxModule.setup (profile)
            let _c = blaze_util::profiler::Profiler::instance().profile(
                blaze_util::profiler::ProfilerTask::INFO,
                "shouldUseWindowsSandbox",
            );
            SandboxModule::should_use_windows_sandbox(
                options.use_windows_sandbox,
                &windows_sandbox_path,
                &cmd_env.client_env,
            )?
        };

        let timeout_kill_delay: blaze_util::java_duration::JavaDuration = cmd_env
            .local_execution_options
            .get_local_sigkill_grace_seconds();

        let process_wrapper_supported = ProcessWrapperSandboxedSpawnRunner::is_supported(cmd_env);
        let linux_sandbox_supported = LinuxSandboxedSpawnRunner::is_supported(cmd_env)?;
        // PORT: skipped, darwin only (DarwinSandboxedSpawnRunner.isSupported is false on Linux).
        let darwin_sandbox_supported = false;

        let execution_options = cmd_env.execution_options.clone();
        // This works on most platforms, but isn't the best choice, so we put it first and let
        // later platform-specific sandboxing strategies become the default.
        if process_wrapper_supported {
            let spawn_runner: Arc<dyn SpawnRunner> =
                Arc::new(ProcessWrapperSandboxedSpawnRunner::new(
                    cmd_env,
                    sandbox_base.clone(),
                    tree_deleter.clone(),
                ));
            self.spawn_runners.push(spawn_runner.clone());
            builder.register_strategy(
                Arc::new(ProcessWrapperSandboxedStrategy::new(
                    cmd_env.exec_root.clone(),
                    spawn_runner,
                    execution_options.clone(),
                )),
                &["sandboxed", "processwrapper-sandbox"],
            );
        }

        if options.enable_docker_sandbox {
            // This strategy uses Docker to execute spawns. It should work on all platforms that
            // support Docker.
            let path_to_docker = SandboxModule::get_path_to_docker_client(cmd_env);
            // DockerSandboxedSpawnRunner.isSupported is expensive! It runs docker as a
            // subprocess, and docker hangs sometimes.
            if let Some(path_to_docker) = path_to_docker
                && DockerSandboxedSpawnRunner::is_supported(cmd_env, &path_to_docker)?
            {
                let default_image = options.docker_image.clone();
                let use_customized_images = options.docker_use_customized_images;
                let docker_runner = Arc::new(DockerSandboxedSpawnRunner::new(
                    cmd_env,
                    path_to_docker,
                    sandbox_base.clone(),
                    default_image,
                    use_customized_images,
                    tree_deleter.clone(),
                ));
                self.docker_runners.push(docker_runner.clone());
                let spawn_runner: Arc<dyn SpawnRunner> = docker_runner;
                self.spawn_runners.push(spawn_runner.clone());
                builder.register_strategy(
                    Arc::new(DockerSandboxedStrategy::new(
                        cmd_env.exec_root.clone(),
                        spawn_runner,
                        execution_options.clone(),
                    )),
                    &["docker"],
                );
            }
        } else if options.docker_verbose {
            cmd_env.reporter.handle(&Event::info(
                "Docker sandboxing disabled. Use the '--experimental_enable_docker_sandbox' command line option to enable it",
            ));
        }

        // This is the preferred sandboxing strategy on Linux.
        if linux_sandbox_supported {
            let spawn_runner: Arc<dyn SpawnRunner> = Arc::new(LinuxSandboxedStrategy::create(
                cmd_env,
                &sandbox_base,
                timeout_kill_delay,
                tree_deleter.clone(),
                &options,
            ));
            self.spawn_runners.push(spawn_runner.clone());
            builder.register_strategy(
                Arc::new(LinuxSandboxedStrategy::new(
                    cmd_env.exec_root.clone(),
                    spawn_runner,
                    execution_options.clone(),
                )),
                &["sandboxed", "linux-sandbox"],
            );
        }

        // This is the preferred sandboxing strategy on macOS.
        // PORT: skipped, darwin only (DarwinSandboxedSpawnRunner).

        if windows_sandbox_supported {
            // PORT: not applicable, 2026-12-04 (docs/not-ported.md): Bazel registers the
            // `windows-sandbox` strategy (WindowsSandboxedSpawnRunner), which runs only on
            // Windows; the flag would change how actions run and cannot be honoured, so the
            // command fails with an option error naming it.
            return Err(io::Error::other(WindowsSandboxNotApplicable));
        }

        if process_wrapper_supported
            || linux_sandbox_supported
            || darwin_sandbox_supported
            || windows_sandbox_supported
        {
            // This makes the "sandboxed" strategy the default Spawn strategy, unless it is
            // overridden by a later BlazeModule.
            builder.set_default_strategies(&["sandboxed".to_string()]);
        }
        Ok(())
    }

    /// `cleanStarting(CleanStartingEvent)`.
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:389 SandboxModule.cleanStarting
    pub fn clean_starting(&mut self) {
        if let Some(sandbox_base) = &self.sandbox_base {
            let tree_deleter = self.tree_deleter.as_ref().map(|d| d.as_tree_deleter());
            SandboxStash::clean(tree_deleter.as_deref(), sandbox_base);
        }
    }

    /// `cleanStarting(CleanStartingEvent)` of the server's module (the `clean` command has no
    /// `SandboxModule` of its own in Blaze; see [`SERVER_FIELDS`]).
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:389 SandboxModule.cleanStarting
    pub fn clean_starting_for_server() {
        SandboxModule::new().clean_starting();
    }

    /// Returns the path of the `docker` client found on the client's PATH, or `None`.
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:360 SandboxModule.getPathToDockerClient
    fn get_path_to_docker_client(cmd_env: &ExecCommandEnvironment) -> Option<Path> {
        let path = cmd_env.client_env.get("PATH").cloned().unwrap_or_default();

        // TODO(philwo): Does this return the correct result if one of the elements intentionally
        // ends in white space?
        // Splitter.on(':').trimResults().omitEmptyStrings(): CharMatcher.whitespace() is the
        // Unicode White_Space set, as char::is_whitespace.
        let fs = &cmd_env.file_system;

        for path_element in path
            .split(':')
            .map(|e| e.trim_matches(char::is_whitespace))
            .filter(|e| !e.is_empty())
        {
            // Sometimes the PATH contains the non-absolute entry "." - this resolves it against
            // the current working directory.
            let path_element = blaze_shell::JavaFile::new(path_element).get_absolute_path();
            // An IOException is intentionally ignored.
            if let Ok(entries) = fs.get_path(&path_element).get_directory_entries() {
                for dentry in entries {
                    if dentry.get_base_name().replace(".exe", "") == "docker" {
                        return Some(dentry);
                    }
                }
            }
        }

        None
    }

    /// `afterCommand()`.
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:436 SandboxModule.afterCommand
    pub fn after_command(&mut self) {
        // PORT: the Docker runners' `commandComplete(CommandCompleteEvent)`. Java posts the event
        // before the modules' afterCommand; `CommandCompleteEvent` belongs to blaze_runtime, so
        // the runners are told here, first.
        // Java: com/google/devtools/build/lib/sandbox/DockerSandboxedSpawnRunner.java:461 DockerSandboxedSpawnRunner.commandComplete
        for docker_runner in std::mem::take(&mut self.docker_runners) {
            docker_runner.command_complete();
        }

        let env = self
            .env
            .clone()
            .expect("env not initialized; was beforeCommand called?");

        let options = &env.sandbox_options;
        let async_tree_delete_threads = options.async_tree_delete_idle_threads;

        // If asynchronous deletions were requested, they may still be ongoing so let them be:
        // trying to delete the base tree synchronously could fail as we can race with those other
        // deletions, and scheduling an asynchronous deletion could race with future builds.
        if async_tree_delete_threads > 0
            && let Some(TreeDeleterKind::Asynchronous(d)) = &self.tree_deleter
        {
            d.set_threads(async_tree_delete_threads);
        }
        // `treeDeleter` might not be an AsynchronousTreeDeleter if the user changed the option but
        // then interrupted the build before the start of the execution phase. But that's OK, there
        // will be nothing new to delete. See #13240.

        if self.should_cleanup_sandbox_base {
            let sandbox_base = self
                .sandbox_base
                .clone()
                .expect("shouldCleanupSandboxBase implies sandboxBase has been set");
            let tree_deleter = self
                .tree_deleter
                .as_ref()
                .map(|d| d.as_tree_deleter())
                .expect("NullPointerException: treeDeleter");
            let cleaned: io::Result<()> = (|| {
                for spawn_runner in &self.spawn_runners {
                    spawn_runner.cleanup_sandbox_base(&sandbox_base, &*tree_deleter)?;
                    sandbox_base.get_child(&spawn_runner.get_name()).delete()?;
                }
                Ok(())
            })();
            if let Err(e) = cleaned {
                env.reporter.handle(&Event::warn(format!(
                    "Failed to delete contents of sandbox {}: {}",
                    sandbox_base,
                    java_io_exception_to_string(&e)
                )));
            }
            self.should_cleanup_sandbox_base = false;

            check_sandbox_base_top_only_contains_persistent_dirs(&sandbox_base);
            // We intentionally keep sandboxBase around, without resetting it to null, in case we
            // have asynchronous deletions going on. In that case, we'd still want to retry this
            // during shutdown.
        }

        self.spawn_runners.clear();

        // PORT: event bus unregistration dropped.
        self.env = None;
    }

    /// The server's `beforeCommand`: a new command, whose afterCommand is the server's until a
    /// build's execution setup makes a `SandboxModule` ([`Self::before_command`]).
    pub fn before_command_for_server() {
        COMMAND_HAS_EXECUTION_MODULE.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// `afterCommand()` of the server's module in a command that set up no execution (every
    /// command whose options include `SandboxOptions`: `build --nobuild`, `info`, `clean`, ...):
    /// nothing was registered and nothing is to be cleaned, so only the tree deleter's idle
    /// threads are set. A command that set up execution ran [`Self::after_command`] instead.
    /// `async_tree_delete_threads` is `--experimental_sandbox_async_tree_delete_idle_threads`,
    /// `None` when the command has no `SandboxOptions` (Java: 0).
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:436 SandboxModule.afterCommand
    pub fn after_command_for_server(async_tree_delete_threads: Option<i32>) {
        if COMMAND_HAS_EXECUTION_MODULE.swap(false, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let async_tree_delete_threads = async_tree_delete_threads.unwrap_or(0);
        // If asynchronous deletions were requested, they may still be ongoing so let them be.
        if async_tree_delete_threads > 0
            && let (_, Some(TreeDeleterKind::Asynchronous(d))) = &*SERVER_FIELDS.lock()
        {
            d.set_threads(async_tree_delete_threads);
        }
    }

    /// `blazeShutdown()` / `blazeShutdownOnCrash()` of the server's module: shuts down the
    /// server's tree deleter (see [`SERVER_FIELDS`]).
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:493 SandboxModule.blazeShutdown
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:498 SandboxModule.blazeShutdownOnCrash
    pub fn shutdown_for_server() {
        let mut module = SandboxModule::new();
        module.common_shutdown();
        *SERVER_FIELDS.lock() = (module.sandbox_base.clone(), None);
    }

    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:477 SandboxModule.commonShutdown
    fn common_shutdown(&mut self) {
        // Try to clean up as much garbage as possible, if there happens to be any. This will delay
        // server termination but it's the nice thing to do. If the user gets impatient, they can
        // always kill us again.
        if let Some(d) = self.tree_deleter.take() {
            // Avoid potential reexecution if we crash.
            d.as_tree_deleter().shutdown();
        }

        SandboxStash::shutdown();
    }

    /// `blazeShutdown()`.
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:493 SandboxModule.blazeShutdown
    pub fn blaze_shutdown(&mut self) {
        self.common_shutdown();
    }

    /// `blazeShutdownOnCrash(exitCode)`.
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:498 SandboxModule.blazeShutdownOnCrash
    pub fn blaze_shutdown_on_crash(&mut self) {
        self.common_shutdown();
    }
}

/// The `FailureDetail` of the `AbruptExitException` that `registerSpawnStrategies` throws when
/// `setup` fails: `"Failed to initialize sandbox: <message>"`, `Sandbox.Code.INITIALIZATION_FAILURE`.
// Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:152 SandboxModule.registerSpawnStrategies
pub fn initialization_failure_detail(e: &io::Error) -> FailureDetail {
    // PORT: not applicable, 2026-12-04 (docs/not-ported.md): an option error (exit code 2).
    if let Some(not_applicable) = e
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<WindowsSandboxNotApplicable>())
    {
        return FailureDetail {
            message: not_applicable.to_string(),
            category: Some(failure_detail::Category::Command(
                blaze_protos::failure_details::Command {
                    code: blaze_protos::failure_details::command::Code::OptionsParseFailure as i32,
                },
            )),
        };
    }
    FailureDetail {
        message: format!("Failed to initialize sandbox: {}", e),
        category: Some(failure_detail::Category::Sandbox(
            blaze_protos::failure_details::Sandbox {
                code: blaze_protos::failure_details::sandbox::Code::InitializationFailure as i32,
            },
        )),
    }
}

/// `"" + e` for an `IOException` of the sandbox base's deletion (`blaze_vfs` operations): its
/// `toString()`, the class Bazel's file system layer throws, then the message.
// Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:461 SandboxModule.afterCommand
fn java_io_exception_to_string(e: &io::Error) -> String {
    blaze_vfs::java_exception_class::vfs_exception_to_string(e)
}

/// If there is anything other than SANDBOX_BASE_PERSISTENT_DIRS in sandboxBase when we hit this
/// precondition then there is a programming error somewhere (or I made a wrong assumption that
/// wasn't caught by any of our tests).
// Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:400 SandboxModule.checkSandboxBaseTopOnlyContainsPersistentDirs
fn check_sandbox_base_top_only_contains_persistent_dirs(sandbox_base: &Path) {
    let checked: io::Result<()> = (|| {
        let mut directory_entries: Vec<String> = sandbox_base
            .get_directory_entries()?
            .iter()
            .map(|p| p.get_base_name().to_string())
            .collect();
        // If sandbox initialization failed in-between creating the inaccessible dir/file and
        // adding the Linux sandboxing strategy to spawnRunners, then the sandbox base will be in a
        // bad state. We check for that here and clean up.
        if directory_entries
            .iter()
            .any(|e| e == INACCESSIBLE_HELPER_DIR)
        {
            let inaccessible_helper_dir = sandbox_base.get_child(INACCESSIBLE_HELPER_DIR);
            inaccessible_helper_dir.chmod(0o700)?;
            remove_first(&mut directory_entries, INACCESSIBLE_HELPER_DIR);
            inaccessible_helper_dir.delete_tree()?;
        }
        if directory_entries
            .iter()
            .any(|e| e == INACCESSIBLE_HELPER_FILE)
        {
            let inaccessible_helper_file = sandbox_base.get_child(INACCESSIBLE_HELPER_FILE);
            remove_first(&mut directory_entries, INACCESSIBLE_HELPER_FILE);
            inaccessible_helper_file.delete()?;
        }

        if !directory_entries
            .iter()
            .all(|e| SANDBOX_BASE_PERSISTENT_DIRS.contains(&e.as_str()))
        {
            let mut message = String::from(
                "Found unexpected entries in sandbox base. Please report this in https://github.com/bazelbuild/bazel/issues.",
            );
            message.push_str(" The entries are: ");
            message.push_str(&directory_entries.join(", "));
            panic!("IllegalStateException: {}", message);
        }
        Ok(())
    })();
    if let Err(e) = checked {
        // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:431 SandboxModule.checkSandboxBaseTopOnlyContainsPersistentDirs
        blaze_util::server_logger::warning(
            "com.google.devtools.build.lib.sandbox.SandboxModule",
            "checkSandboxBaseTopOnlyContainsPersistentDirs",
            &format!("Failed to clean up sandbox base {}", sandbox_base),
            Some(&blaze_vfs::java_exception_class::vfs_exception_to_string(
                &e,
            )),
        );
    }
}

/// `List.remove(Object)`: removes the first occurrence.
fn remove_first(list: &mut Vec<String>, value: &str) {
    if let Some(i) = list.iter().position(|e| e == value) {
        list.remove(i);
    }
}

// Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:502 SandboxModule.getStaleTrashDir
fn get_stale_trash_dir(trash_base: &Path) -> Path {
    let parent = trash_base
        .get_parent_directory()
        .expect("NullPointerException: trashBase has no parent");
    let mut i = 0;
    loop {
        let exists = parent.get_child(&format!("stale-trash-{}", i)).exists();
        i += 1;
        if !exists {
            break;
        }
    }
    i -= 1;
    parent.get_child(&format!("stale-trash-{}", i))
}

/// `WindowsSandboxUtil.isAvailable(binary, clientEnv)`: runs `<binary> -h` and checks that it
/// exits with 0.
// Java: com/google/devtools/build/lib/sandbox/WindowsSandboxUtil.java:48 WindowsSandboxUtil.isAvailable
fn windows_sandbox_is_available(
    binary: &PathFragment,
    client_env: &IndexMap<String, String>,
) -> bool {
    let mut builder = SubprocessBuilder::new(client_env);
    builder.set_argv(vec![binary.get_path_string().to_string(), "-h".to_string()]);
    builder.set_stdout_action(SubprocessBuilderStreamAction::Stream);
    builder.set_redirect_error_stream(true);
    builder.set_working_directory(Some(JavaFile::new(".")));
    let process = match builder.start() {
        Ok(p) => p,
        Err(e) => {
            // Java: com/google/devtools/build/lib/sandbox/WindowsSandboxUtil.java:59 WindowsSandboxUtil.isAvailable
            let cause = match blaze_shell::java_process::java_io_message(&e) {
                Some(message) => format!("java.io.IOException: {message}"),
                None => "java.io.IOException".to_string(),
            };
            blaze_util::server_logger::warning(
                "com.google.devtools.build.lib.sandbox.WindowsSandboxUtil",
                "isAvailable",
                &format!("Windows sandbox binary at {} seems to be missing", binary),
                Some(&cause),
            );
            return false;
        }
    };

    let mut out_err_bytes: Vec<u8> = Vec::new();
    if let Some(mut input) = process.get_input_stream()
        && let Err(e) = io::Read::read_to_end(&mut input, &mut out_err_bytes)
    {
        // `"Failed to read stdout: " + e`: the exception's `toString()`, as UTF-8 bytes.
        out_err_bytes.extend_from_slice(
            format!(
                "Failed to read stdout: java.io.IOException: {}",
                blaze_util::io::io_exception_message(&e)
            )
            .as_bytes(),
        );
    }
    // `outErrBytes.toString()` (the default charset, ISO-8859-1 in the server) without the line
    // break `replaceFirst("\n$", "")` matches.
    let out_err =
        remove_first_newline_at_end(&blaze_util::string_encoding::latin1_decode(&out_err_bytes));

    process.wait_for_uninterruptibly();
    let exit_code = process.exit_value();
    if exit_code == 0 {
        // TODO(rongjiecomputer): Validate the version number and ensure we support it. Would be
        // nice to reuse the DottedVersion logic from the Apple rules.
        true
    } else {
        // Java: com/google/devtools/build/lib/sandbox/WindowsSandboxUtil.java:84 WindowsSandboxUtil.isAvailable
        blaze_util::server_logger::warning(
            "com.google.devtools.build.lib.sandbox.WindowsSandboxUtil",
            "isAvailable",
            &format!(
                "Windows sandbox binary at {} returned non-zero exit code {} and output {}",
                binary, exit_code, out_err
            ),
            None,
        );
        false
    }
}

/// `s.replaceFirst("\n$", "")`: the first '\n' that ends the string or stands right before its
/// last line terminator (where `$` matches without MULTILINE: "\n", "\r\n", "\r", U+0085,
/// U+2028 or U+2029) is removed.
// Java: com/google/devtools/build/lib/sandbox/WindowsSandboxUtil.java:74 WindowsSandboxUtil.isAvailable
fn remove_first_newline_at_end(s: &str) -> String {
    for (i, c) in s.char_indices() {
        if c != '\n' {
            continue;
        }
        let rest = &s[i + 1..];
        if matches!(
            rest,
            "" | "\n" | "\r\n" | "\r" | "\u{85}" | "\u{2028}" | "\u{2029}"
        ) {
            return format!("{}{}", &s[..i], rest);
        }
    }
    s.to_string()
}

/// `--experimental_use_windows_sandbox` found the Windows sandbox usable: the strategy Bazel
/// would register runs only on Windows (docs/not-ported.md, ruling of 2026-12-04).
// PORT: not applicable, 2026-12-04 (docs/not-ported.md)
#[derive(Debug)]
pub struct WindowsSandboxNotApplicable;

impl std::fmt::Display for WindowsSandboxNotApplicable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "--experimental_use_windows_sandbox cannot be honoured in Blaze: the Windows sandbox \
             runs only on Windows",
        )
    }
}

impl std::error::Error for WindowsSandboxNotApplicable {}

#[cfg(test)]
mod not_applicable_tests {
    use super::*;

    /// The ruling of 2026-12-04 (docs/not-ported.md): where Bazel registers the Windows sandbox,
    /// an option error naming `--experimental_use_windows_sandbox` (exit code 2); any other
    /// setup failure stays Bazel's `INITIALIZATION_FAILURE`.
    #[test]
    fn windows_sandbox_is_an_option_error() {
        let detail = initialization_failure_detail(&io::Error::other(WindowsSandboxNotApplicable));
        assert_eq!(
            detail.message,
            "--experimental_use_windows_sandbox cannot be honoured in Blaze: the Windows sandbox \
             runs only on Windows"
        );
        assert_eq!(
            blaze_util::DetailedExitCode::get_numeric_exit_code(&detail),
            2
        );
        let other = initialization_failure_detail(&io::Error::other("disk"));
        assert_eq!(other.message, "Failed to initialize sandbox: disk");
    }
}

#[cfg(test)]
mod sandbox_cleanup_warning_tests {
    use std::io;

    /// The warning "Failed to delete contents of sandbox <base>: " + e: `e.toString()` names
    /// the class the native layer throws (EACCES: `FileAccessException`). Before:
    /// "java.io.IOException: /sb/linux-sandbox/1 (Permission denied)".
    // Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:461 SandboxModule.afterCommand
    #[test]
    fn sandbox_cleanup_failure_names_the_native_exception_class() {
        assert_eq!(
            super::java_io_exception_to_string(&io::Error::new(
                io::ErrorKind::PermissionDenied,
                "[unix_jni.cc:1111] /sb/linux-sandbox/1 (Permission denied)"
            )),
            "com.google.devtools.build.lib.vfs.FileAccessException: [unix_jni.cc:1111] \
             /sb/linux-sandbox/1 (Permission denied)"
        );
    }
}
