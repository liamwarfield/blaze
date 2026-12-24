//! Test support: the Rust counterpart of Java's `BuildIntegrationTestCase`
//! (`src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java`)
//! and of the parts of its `BlazeRuntimeWrapper` the tests use.
//!
//! A [`BuildIntegrationTestCase`] is a workspace on disk (the mock client of Java's
//! `AnalysisMock`) and one in-process [`BlazeRuntime`]
//! (Bazel's modules, as the `blaze` binary builds it) with one [`BlazeCommandDispatcher`]: every
//! command of a test runs through the dispatcher on that runtime, so the server state a command
//! leaves (the Skyframe graph kept between commands, the action cache, the output base) is there
//! for the next command and for the test's assertions, as in Java's server.
//!
//! Differences from the Java fixture (each also marked `PORT:` where it applies):
//!
//! - **Commands go through the dispatcher.** Java's `BlazeRuntimeWrapper` builds a
//!   `CommandEnvironment` and calls the command directly ("not exercising the command
//!   dispatcher"); here [`BuildIntegrationTestCase::build_target`] and every other command run
//!   through `BlazeCommandDispatcher.exec`, with the fixture's options on the command line. The
//!   options reach the command as Java's `runtimeWrapper.getOptions()` do (Java's
//!   `ConfigCommandTest.analyzeTarget` passes them to the dispatcher the same way).
//! - **The install base.** Java's server directories use the output base as install base, and
//!   its bin tools come from the test's runfiles (`IntegrationMock.getIntegrationBinTools`); here
//!   the install base is the oracle's, for its embedded binaries (`process-wrapper`,
//!   `linux-sandbox`). As in Java, `@bazel_tools` is the mock tools repository in the workspace
//!   (`--override_repository=bazel_tools=embedded_tools`) and every other module the tests use
//!   is one of the mock's built-in modules with a local path (`BazelAnalysisMock
//!   .getBuiltinModules`), so no registry is consulted.
//! - **Events.** Java's `EventCollector` is attached to the runtime's reporter; here a module
//!   attaches a collector to each command's reporter (`beforeCommand`), and the command's
//!   stdout and stderr are also recorded ([`BuildIntegrationTestCase::out_err`]).
//! - **The Skyframe executor.** Java's `getSkyframeExecutor()` is the server's one executor;
//!   Blaze builds an executor per command and keeps its graph between commands
//!   ([`blaze_sky_top::incremental`]). [`BuildIntegrationTestCase::get_kept_evaluator`] is that
//!   graph after the last command; [`BuildIntegrationTestCase::on_before_command`] reaches a
//!   command's environment (and through it the executor) while the command runs.
//! - **One runtime per process at a time.** The runtime sets process-wide state (the custom
//!   exit code files, the crash handling); fixtures of one test binary are serialized.

pub mod action_event_recorder;
pub mod build_info;
pub mod lost_important_output_handler_module;
pub mod spawn_controller;
pub mod worker_instance;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_analysis::providers::file_provider::FileProvider;
use blaze_events::io::RecordingOutErr;
use blaze_events::{Event, EventHandler, EventKind};
use blaze_protos::blaze::invocation_policy::InvocationPolicy;
use blaze_runtime::command::BlazeCommandResult;
use blaze_runtime::command_environment::CommandEnvironment;
use blaze_runtime::dispatcher::{BlazeCommandDispatcher, LockingMode, UiVerbosity};
use blaze_runtime::module::{AbruptExitException, BlazeModule, OptionsSupplier};
use blaze_runtime::runtime::BlazeRuntime;
use blaze_runtime::workspace::BlazeWorkspace;
use blaze_sky_top::build_result_listener::BuildResultListener;
use blaze_sky_top::testing::analysis_mock::BazelAnalysisMock;
use blaze_sky_top::testing::mock_tools_config::MockToolsConfig;
use blaze_skyframe::Evaluator;
use blaze_vfs::FileSystemExt;
use parking_lot::{Mutex, MutexGuard};

/// The md5 of the oracle's install base (`UPSTREAM.json`'s binary).
pub const ORACLE_INSTALL_MD5: &str = "58cf1ecbff441bac762b0050d6da21e9";

/// Fixtures of one process run one at a time (the runtime sets process-wide state).
static SERIAL: Mutex<()> = Mutex::new(());

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("HOME"))
}

/// The oracle's install base: its `embedded_tools` is `@bazel_tools`.
pub fn oracle_install_base() -> PathBuf {
    home().join(format!(
        ".cache/blaze/oracle-out/ur/install/{ORACLE_INSTALL_MD5}"
    ))
}

/// A hook run in every command's `beforeCommand`.
pub type BeforeCommandHook = Arc<dyn Fn(&mut CommandEnvironment) + Send + Sync>;

/// Collects the events of every command (Java's `EventCollector`).
#[derive(Default)]
struct EventCollector {
    events: Mutex<Vec<Event>>,
}

impl EventHandler for EventCollector {
    fn handle(&self, event: &Event) {
        self.events.lock().push(event.clone());
    }
}

/// The fixture's module: attaches the event collector to each command's reporter and runs the
/// test's `beforeCommand` hooks.
struct TestModule {
    collector: Arc<EventCollector>,
    hooks: Arc<Mutex<Vec<BeforeCommandHook>>>,
    build_result_listener: Arc<Mutex<Option<Arc<BuildResultListener>>>>,
    last_configuration: Arc<Mutex<Option<LastConfiguration>>>,
}

/// The top-level configuration of the last build (`runtimeWrapper.getConfiguration()`).
type LastConfiguration =
    Arc<blaze_build_config::build_configuration_value::BuildConfigurationValue>;

/// Records the configuration of each build's `TopLevelConfigurationEvent` (Java's
/// `BlazeRuntimeWrapper` takes it from the build's `BuildResult.getBuildConfiguration()`).
// Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BlazeRuntimeWrapper.java:549 BlazeRuntimeWrapper.executeBuild
struct LastConfigurationRecorder(Arc<Mutex<Option<LastConfiguration>>>);

impl blaze_events::EventBus for LastConfigurationRecorder {
    fn post(&self, event: Arc<dyn blaze_events::Postable>) {
        if let Some(e) = blaze_sky_exec::events::downcast_event::<
            blaze_sky_top::build_view::TopLevelConfigurationEvent,
        >(&event)
        {
            *self.0.lock() = Some(e.configuration.clone());
        }
    }
}

impl OptionsSupplier for TestModule {}

impl BlazeModule for TestModule {
    fn name(&self) -> &'static str {
        "BuildIntegrationTestCase.TestModule"
    }

    fn before_command(&self, env: &mut CommandEnvironment) -> Result<(), AbruptExitException> {
        env.get_reporter().add_handler(self.collector.clone());
        // PORT: Java's `CommandEnvironment` creates the command's `BuildResultListener` and
        // registers it on the command's event bus (`getCommandEnvironment()
        // .getBuildResultListener()`); Blaze's build command keeps its own to itself, so the
        // fixture registers one more per command, which receives the same events.
        // Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:417 CommandEnvironment.<init>
        let listener = Arc::new(BuildResultListener::default());
        env.get_event_bus().register(listener.clone());
        *self.build_result_listener.lock() = Some(listener);
        // `executeBuild` sets the configuration from each build's result, null when the build
        // ended before it had one; `executeNonBuildCommand` leaves it.
        // PORT: the fixture dispatches every command; one that analyzes is one Java's fixture runs
        // through `executeBuild`, so the value is cleared here and the build's
        // `TopLevelConfigurationEvent` sets it (Java's `BuildResult.setBuildConfiguration`,
        // BuildTool.java:541 and the skymeld callback at :628).
        // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BlazeRuntimeWrapper.java:549 BlazeRuntimeWrapper.executeBuild
        if env.get_command().build_phase.analyzes() {
            *self.last_configuration.lock() = None;
        }
        env.get_event_bus()
            .register(Arc::new(LastConfigurationRecorder(
                self.last_configuration.clone(),
            )));
        let hooks: Vec<BeforeCommandHook> = self.hooks.lock().clone();
        for hook in hooks {
            hook(env);
        }
        Ok(())
    }
}

/// A workspace and one in-process runtime that runs several commands (see the module
/// documentation).
// Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:185 BuildIntegrationTestCase
pub struct BuildIntegrationTestCase {
    runtime: Arc<BlazeRuntime>,
    dispatcher: Arc<BlazeCommandDispatcher>,
    workspace: PathBuf,
    output_base: PathBuf,
    /// `runtimeWrapper.getOptions()`.
    options: Vec<String>,
    collector: Arc<EventCollector>,
    /// `additionalEventsToCollect()`: kinds collected beside `ERRORS_WARNINGS_AND_INFO`.
    additional_events_to_collect: Vec<EventKind>,
    hooks: Arc<Mutex<Vec<BeforeCommandHook>>>,
    /// The `BuildResultListener` of the last command (see [`TestModule`]).
    build_result_listener: Arc<Mutex<Option<Arc<BuildResultListener>>>>,
    /// The top-level configuration of the last build (see [`TestModule`]).
    last_configuration: Arc<Mutex<Option<LastConfiguration>>>,
    /// The stdout and stderr of the last command.
    out_err: RecordingOutErr,
    last_result: Option<BlazeCommandResult>,
    /// The test's modules after Bazel's (`getRuntimeBuilder()`), kept for
    /// [`BuildIntegrationTestCase::create_runtime_wrapper`].
    extra_modules: Vec<Arc<dyn BlazeModule>>,
    /// `getStartupOptions()`: the test's startup options, kept for
    /// [`BuildIntegrationTestCase::create_runtime_wrapper`].
    startup_options: Vec<String>,
    /// A test's `setupOptions()` override (see
    /// [`BuildIntegrationTestCase::set_setup_options_override`]).
    setup_options_override: Option<SetupOptionsOverride>,
    /// `createFileSystem()`: a test's file system for the runtime (`None`: the runtime's own),
    /// kept for [`BuildIntegrationTestCase::create_runtime_wrapper`].
    file_system: Option<blaze_vfs::FileSystemRef>,
    /// `getConnectivityModule()`: a test's module in place of `NoOpConnectivityModule`
    /// (`None`: Bazel's), kept for [`BuildIntegrationTestCase::create_runtime_wrapper`].
    connectivity_module: Option<Arc<dyn BlazeModule>>,
    /// `bugReporter`: a test's reporter (`None`: `BugReporter.defaultInstance()`, the runtime's
    /// own), kept for [`BuildIntegrationTestCase::create_runtime_wrapper`].
    bug_reporter: Option<Arc<dyn blaze_util::bug_report::BugReporter>>,
    _dir: tempfile::TempDir,
    _serial: MutexGuard<'static, ()>,
}

/// A test's `setupOptions()` override: what it does after `super.setupOptions()`.
type SetupOptionsOverride = Arc<dyn Fn(&mut BuildIntegrationTestCase) + Send + Sync>;

/// `getRuntimeBuilder()` and `new BlazeRuntimeWrapper(...)`: the runtime for the fixture's
/// directories, with Bazel's modules, the test's and the fixture's own [`TestModule`] (whose
/// collector, hooks and listeners outlive a server restart, as Java's `events` does), and its
/// command dispatcher.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:602 BuildIntegrationTestCase.getRuntimeBuilder
#[allow(clippy::too_many_arguments)]
fn create_runtime(
    install_base: &Path,
    root: &Path,
    workspace: &Path,
    output_base: &Path,
    extra_modules: &[Arc<dyn BlazeModule>],
    startup_options: &[String],
    collector: &Arc<EventCollector>,
    hooks: &Arc<Mutex<Vec<BeforeCommandHook>>>,
    build_result_listener: &Arc<Mutex<Option<Arc<BuildResultListener>>>>,
    last_configuration: &Arc<Mutex<Option<LastConfiguration>>>,
    file_system: Option<&blaze_vfs::FileSystemRef>,
    connectivity_module: Option<&Arc<dyn BlazeModule>>,
) -> (Arc<BlazeRuntime>, Arc<BlazeCommandDispatcher>) {
    // The workspace as a VFS path (the built-in modules' directories are under it).
    let workspace_path = blaze_vfs::UnixFileSystem::create(blaze_vfs::DigestHashFunction::Sha256)
        .get_path(workspace.to_str().expect("a UTF-8 workspace path"));
    let mut modules = blaze_runtime::bazel_modules::bazel_modules();
    // Java's `BuildIntegrationTestCase.getRuntimeBuilder` adds the repository module
    // (`AnalysisMock.getBazelRepositoryModule`) but not `BazelLockFileModule` (which only
    // Bazel's own module list has, `Bazel.java`), so its commands never write a lockfile.
    // Java: com/google/devtools/build/lib/bazel/Bazel.java:69 Bazel.BAZEL_MODULES
    modules.retain(|m| m.name() != "BazelLockFileModule");
    // builder.addBlazeModule(AnalysisMock.get().getBazelRepositoryModule(directories)): Bazel's
    // repository module with the mock's built-in modules.
    // PORT: it takes the place of the BazelRepositoryModule in Bazel's module list (Java's
    // test runtime builder adds its modules in its own order).
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:633 BuildIntegrationTestCase.getRuntimeBuilder
    // Java: src/test/java/com/google/devtools/build/lib/analysis/mock/BazelAnalysisMock.java:903 BazelAnalysisMock.getBazelRepositoryModule
    let repository_module = modules
        .iter()
        .position(|m| m.name() == "BazelRepositoryModule")
        .expect("Bazel's modules have BazelRepositoryModule");
    modules[repository_module] = Arc::new(
        blaze_runtime::bazel_modules::BazelRepositoryModule::with_builtin_modules(
            BazelAnalysisMock.get_builtin_modules(&workspace_path),
        ),
    );
    // BlazeModule connectivityModule = getConnectivityModule(); checkState(connectivityModule
    // instanceof ConnectivityStatusProvider, ...); builder.addBlazeModule(connectivityModule).
    // PORT: the test's module takes the place of Bazel's NoOpConnectivityModule in the list.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:606 BuildIntegrationTestCase.getRuntimeBuilder
    if let Some(connectivity_module) = connectivity_module {
        blaze_util::check_state!(
            connectivity_module
                .as_connectivity_status_provider()
                .is_some(),
            "Module returned by getConnectivityModule() does not implement \
             ConnectivityStatusProvider"
        );
        let position = modules
            .iter()
            .position(|m| m.name() == "NoOpConnectivityModule")
            .expect("Bazel's modules have NoOpConnectivityModule");
        modules[position] = connectivity_module.clone();
    }
    // Java: getRuntimeBuilder().addBlazeModule(getBuildInfoModule()).
    modules.push(Arc::new(build_info::BuildInfoModule));
    // A test's `getRuntimeBuilder()` override adds its modules after the fixture's
    // (RemoteModuleIntegrationTest.java:52 its own `RemoteModule`, DiskCacheIntegrationTest.java:125
    // `CredentialModule`, `RemoteModule`, `BuildSummaryStatsModule`, `BlockWaitingModule`).
    // PORT: Java's test runtime has none of those (BuildIntegrationTestCase.java:602-640), so
    // each is there once, as the test made it; here Bazel's own module of the same name gives way
    // to the test's, which comes after the fixture's modules as in Java.
    modules.retain(|m| !extra_modules.iter().any(|e| e.name() == m.name()));
    modules.extend(extra_modules.iter().cloned());
    modules.push(Arc::new(TestModule {
        collector: collector.clone(),
        hooks: hooks.clone(),
        build_result_listener: build_result_listener.clone(),
        last_configuration: last_configuration.clone(),
    }));
    let mut args = vec![
        format!("--install_base={}", install_base.display()),
        format!("--install_md5={ORACLE_INSTALL_MD5}"),
        format!("--output_base={}", output_base.display()),
        format!("--output_user_root={}", root.display()),
        format!("--workspace_directory={}", workspace.display()),
        format!(
            "--failure_detail_out={}",
            output_base.join("failure_detail.rawproto").display()
        ),
    ];
    // `startupOptionsParser.parse(getStartupOptions())`.
    // PORT: Java parses them with the classes of `getStartupOptionClasses()`
    // (BuildIntegrationTestCase.java:651, `BlazeServerStartupOptions` unless a test adds one, as
    // RemoteModuleIntegrationTest.java:43 adds `RemoteStartupOptions`); here the runtime is made by
    // `BlazeRuntime.newRuntime`, which parses them with the startup options classes of all its
    // modules, Bazel's included, so a class a test would add is always there.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:603 BuildIntegrationTestCase.getRuntimeBuilder
    args.extend(startup_options.iter().cloned());
    // builder.setFileSystem(fileSystem)
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:612 BuildIntegrationTestCase.getRuntimeBuilder
    let runtime = match BlazeRuntime::new_runtime_with_file_system(
        modules,
        &args,
        None,
        file_system.cloned(),
    ) {
        Ok(runtime) => runtime,
        Err(_) => panic!("BlazeRuntime.newRuntime failed"),
    };
    let dispatcher = Arc::new(BlazeCommandDispatcher::new(
        runtime.clone(),
        std::process::id() as i32,
    ));
    (runtime, dispatcher)
}

/// A panic that escapes a pool worker's task aborts the test binary with its message instead of
/// leaving the worker dead and its evaluation waiting for ever (the server's handler halts the
/// server). Installed once, and only if no handler is set: a test that installs its own keeps it.
/// The message goes to the process's stderr directly, past the test harness's output capture.
// PORT: test stand-in for the server's uncaught-exception handler (blaze_server uncaught_exception.rs); no Java counterpart in the test case
fn install_test_crash_handler() {
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| {
        if blaze_util::uncaught_exception::get_default_uncaught_exception_handler().is_some() {
            return;
        }
        blaze_util::uncaught_exception::set_default_uncaught_exception_handler(
            std::sync::Arc::new(|message, kind| {
                use std::io::Write as _;
                let thread = std::thread::current();
                let _ = writeln!(
                    std::io::stderr().lock(),
                    "uncaught exception ({kind:?}) in thread \"{}\": {message}",
                    thread.name().unwrap_or("<unnamed>")
                );
                std::process::abort();
            }),
        );
    });
}

impl BuildIntegrationTestCase {
    /// `createFilesAndMocks`, `createRuntimeWrapper` and `setupOptions`: a scratch workspace
    /// (with an empty `MODULE.bazel`), an output base, and the runtime.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:240 BuildIntegrationTestCase.createFilesAndMocks
    pub fn new() -> BuildIntegrationTestCase {
        Self::new_with_modules(Vec::new())
    }

    /// [`Self::new`] with `extra_modules` after Bazel's modules (Java: the test's
    /// `getRuntimeBuilder()` override adding modules, e.g. a test spawn strategy).
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:602 BuildIntegrationTestCase.getRuntimeBuilder
    pub fn new_with_modules(extra_modules: Vec<Arc<dyn BlazeModule>>) -> BuildIntegrationTestCase {
        Self::new_with_modules_and_startup_options(extra_modules, &[])
    }

    /// [`Self::new_with_modules`] with the test's startup options (Java: a `getStartupOptions()`
    /// override), kept for every later [`Self::create_runtime_wrapper`].
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:647 BuildIntegrationTestCase.getStartupOptions
    pub fn new_with_modules_and_startup_options(
        extra_modules: Vec<Arc<dyn BlazeModule>>,
        startup_options: &[&str],
    ) -> BuildIntegrationTestCase {
        Self::create(extra_modules, startup_options, None)
    }

    /// [`Self::new`] with the test's file system for the runtime (Java: a `createFileSystem()`
    /// override, as ProgressReportingTest.java:53 makes one), kept for every later
    /// [`Self::create_runtime_wrapper`].
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:524 BuildIntegrationTestCase.createFileSystem
    pub fn new_with_file_system(file_system: blaze_vfs::FileSystemRef) -> BuildIntegrationTestCase {
        Self::create(Vec::new(), &[], Some(file_system))
    }

    fn create(
        extra_modules: Vec<Arc<dyn BlazeModule>>,
        startup_options: &[&str],
        file_system: Option<blaze_vfs::FileSystemRef>,
    ) -> BuildIntegrationTestCase {
        let startup_options: Vec<String> = startup_options.iter().map(|s| s.to_string()).collect();
        install_test_crash_handler();
        let serial = SERIAL.lock();
        let install_base = oracle_install_base();
        assert!(
            install_base.join("embedded_tools").is_dir(),
            "BuildIntegrationTestCase needs the oracle's install base at {} (run the oracle once, \
             see scripts/oracle)",
            install_base.display()
        );
        // The runtime's hook records panics for its crash handling; the default hook still
        // prints, so that a failing assertion shows its message.
        static PANIC_HOOK: std::sync::Once = std::sync::Once::new();
        PANIC_HOOK.call_once(|| {
            let default_hook = std::panic::take_hook();
            blaze_runtime::bugreport::install_panic_hook();
            let runtime_hook = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                default_hook(info);
                runtime_hook(info);
            }));
        });
        // Bazel.main, once per process.
        static BUILD_INFO: std::sync::Once = std::sync::Once::new();
        BUILD_INFO.call_once(|| {
            blaze_runtime::version_info::BlazeVersionInfo::set_build_info(
                blaze_runtime::version_info::try_get_build_info(),
            )
        });

        let dir = tempfile::tempdir().expect("temporary directory");
        let root = dir.path().to_path_buf();
        // The workspace directory is `TestConstants.WORKSPACE_NAME` under the test root; Bazel
        // names the workspace convenience link after it.
        // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:507 BuildIntegrationTestCase.getDesiredWorkspaceRelative
        let workspace = root.join("_main");
        let output_base = root.join("output_base");
        std::fs::create_dir_all(&workspace).unwrap();
        std::fs::create_dir_all(&output_base).unwrap();
        // mockToolsConfig = new MockToolsConfig(workspace, realFileSystem());
        // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:271 BuildIntegrationTestCase.createFilesAndMocks
        let workspace_path =
            blaze_vfs::UnixFileSystem::create(blaze_vfs::DigestHashFunction::Sha256)
                .get_path(workspace.to_str().expect("a UTF-8 workspace path"));
        let mock_tools_config =
            MockToolsConfig::new_with_real_file_system(workspace_path.clone(), true);
        // setupMockTools(): AnalysisMock.setupMockClient (the workspace's MODULE.bazel, the
        // directories of the built-in modules, `//test_defs`).
        // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:545 BuildIntegrationTestCase.setupMockTools
        BazelAnalysisMock.setup_mock_client(&mock_tools_config);

        let collector = Arc::new(EventCollector::default());
        let hooks: Arc<Mutex<Vec<BeforeCommandHook>>> = Arc::new(Mutex::new(Vec::new()));
        let build_result_listener: Arc<Mutex<Option<Arc<BuildResultListener>>>> =
            Arc::new(Mutex::new(None));
        let last_configuration: Arc<Mutex<Option<LastConfiguration>>> = Arc::new(Mutex::new(None));
        let (runtime, dispatcher) = create_runtime(
            &install_base,
            &root,
            &workspace,
            &output_base,
            &extra_modules,
            &startup_options,
            &collector,
            &hooks,
            &build_result_listener,
            &last_configuration,
            file_system.as_ref(),
            /* connectivity_module= */ None,
        );
        // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:275 BuildIntegrationTestCase.createFilesAndMocks
        BazelAnalysisMock.setup_mock_tools_repository(&mock_tools_config);
        let mut fixture = BuildIntegrationTestCase {
            runtime,
            dispatcher,
            workspace,
            output_base,
            options: Vec::new(),
            additional_events_to_collect: Vec::new(),
            collector,
            hooks,
            build_result_listener,
            last_configuration,
            out_err: RecordingOutErr::new(),
            last_result: None,
            extra_modules,
            startup_options,
            setup_options_override: None,
            file_system,
            connectivity_module: None,
            bug_reporter: None,
            _dir: dir,
            _serial: serial,
        };
        fixture.setup_options();
        fixture
    }

    /// `createRuntimeWrapper()`: a new runtime (a server restart) on the same workspace, output
    /// base and modules, then `setupOptions()` again (with the test's override): options added
    /// since are gone. What the old server held in memory is gone with it; what is on disk under
    /// the output base stays.
    ///
    /// PORT: Java first runs `cleanupInterningPools()` on the old server's evaluator; Blaze has no
    /// pooled interners to clean (blaze_util concurrent.rs:123, replaced by
    /// blaze_cmdline::interner). Blaze's remote helpers factory is a process global, reset here as
    /// in `Drop`, since Java's new runtime gets a new `RemoteModule` with an empty one.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:338 BuildIntegrationTestCase.createRuntimeWrapper
    pub fn create_runtime_wrapper(&mut self) {
        blaze_repo_rules::repository::remote_helpers::reset_repository_remote_helpers_factory();
        let root = self._dir.path().to_path_buf();
        let (runtime, dispatcher) = create_runtime(
            &oracle_install_base(),
            &root,
            &self.workspace,
            &self.output_base,
            &self.extra_modules,
            &self.startup_options,
            &self.collector,
            &self.hooks,
            &self.build_result_listener,
            &self.last_configuration,
            self.file_system.as_ref(),
            self.connectivity_module.as_ref(),
        );
        self.runtime = runtime;
        self.dispatcher = dispatcher;
        // getRuntimeBuilder().setBugReporter(bugReporter).
        // PORT: the runtime is built with its default reporter; a test's reporter is set on the
        // new runtime before any command runs.
        // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:614 BuildIntegrationTestCase.getRuntimeBuilder
        if let Some(bug_reporter) = &self.bug_reporter {
            self.runtime
                .set_bug_reporter_for_testing(bug_reporter.clone());
        }
        self.setup_options();
    }

    /// A test's `getConnectivityModule()` override: `module` (a `ConnectivityStatusProvider`)
    /// replaces Bazel's `NoOpConnectivityModule` in every runtime made from now on; the test
    /// then makes one with [`Self::reinitialize_and_preserve_options`], as Java's tests do after
    /// changing the module they return.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:598 BuildIntegrationTestCase.getConnectivityModule
    pub fn set_connectivity_module(&mut self, module: Arc<dyn BlazeModule>) {
        self.connectivity_module = Some(module);
    }

    /// `reinitializeAndPreserveOptions()`: a new runtime (as [`Self::create_runtime_wrapper`])
    /// with the options the fixture had before.
    ///
    /// PORT: Java's `createFilesAndMocks()` also writes the mock files again; the fixture's
    /// files are on disk under the same workspace and stay. The fixture keeps no Starlark
    /// options apart from its options (`runtimeWrapper.getStarlarkOptions()`).
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:378 BuildIntegrationTestCase.reinitializeAndPreserveOptions
    pub fn reinitialize_and_preserve_options(&mut self) {
        let options = self.options.clone();
        self.create_runtime_wrapper();
        self.reset_options();
        self.options = options;
    }

    /// A test's `setupOptions()` override: `f` runs after the fixture's own options, now and in
    /// every later `setupOptions()` (a [`Self::create_runtime_wrapper`]).
    ///
    /// PORT: Java subclasses override `setupOptions()` (calling `super.setupOptions()` first),
    /// which already holds for the fixture's first options; here the override is set after
    /// construction and the options are set up again at once, so a test sets it before its
    /// first `add_options`.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:655 BuildIntegrationTestCase.setupOptions
    pub fn set_setup_options_override(
        &mut self,
        f: impl Fn(&mut BuildIntegrationTestCase) + Send + Sync + 'static,
    ) {
        self.setup_options_override = Some(Arc::new(f));
        self.setup_options();
    }

    /// `setupOptions`: the options of every command.
    ///
    /// PORT: the shared repository cache, `--color=no` and `--curses=no` are added (no
    /// terminal).
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:655 BuildIntegrationTestCase.setupOptions
    pub fn setup_options(&mut self) {
        self.reset_options();
        self.add_options(&[
            // Set visibility to public so that test cases don't have to bother with visibility
            // declarations
            "--default_visibility=public",
            // Don't show progress messages unless we need to, to keep the noise down.
            "--noshow_progress",
            // Don't use ijars, because we don't have the executable in these tests
            "--nouse_ijars",
        ]);
        self.add_options(&["--experimental_extended_sanity_checks"]);
        // TestConstants.PRODUCT_SPECIFIC_FLAGS
        self.add_options(&[
            "--platforms=@platforms//host",
            "--host_platform=@platforms//host",
            "--incompatible_use_toolchain_resolution_for_java_rules",
            "--incompatible_disable_select_on=cpu,crosstool_top,host_cpu",
        ]);
        // TestConstants.PRODUCT_SPECIFIC_BUILD_LANG_OPTIONS
        self.add_options(&["--incompatible_autoload_externally="]);
        // isThisBazel(): @bazel_tools is the mock tools repository in the workspace, not the
        // install base's.
        // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:679 BuildIntegrationTestCase.setupOptions
        self.add_options(&["--override_repository=bazel_tools=embedded_tools"]);
        let repository_cache = home().join(".cache/blaze/repo-cache");
        self.add_options(&[
            &format!("--repository_cache={}", repository_cache.display()),
            "--color=no",
            "--curses=no",
        ]);
        // A subclass's override, after `super.setupOptions()`.
        if let Some(f) = self.setup_options_override.clone() {
            f(self);
        }
    }

    /// `resetOptions`.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:691 BuildIntegrationTestCase.resetOptions
    pub fn reset_options(&mut self) {
        self.options.clear();
    }

    /// `addOptions(args...)`: options of every later command that accepts them.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:695 BuildIntegrationTestCase.addOptions
    pub fn add_options(&mut self, args: &[&str]) {
        self.options.extend(args.iter().map(|a| a.to_string()));
    }

    /// `runtimeWrapper.getOptions()`.
    pub fn get_options(&self) -> &[String] {
        &self.options
    }

    /// Runs `hook` in the `beforeCommand` of every later command (Java tests reach the command's
    /// environment through `runtimeWrapper` and `injectListenerAtStartOfNextBuild`).
    pub fn on_before_command(
        &self,
        hook: impl Fn(&mut CommandEnvironment) + Send + Sync + 'static,
    ) {
        self.hooks.lock().push(Arc::new(hook));
    }

    /// `runtimeWrapper.registerSubscriber(subscriber)`: `subscriber` gets the events of every
    /// later command's event bus.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BlazeRuntimeWrapper.java:178 BlazeRuntimeWrapper.registerSubscriber
    pub fn register_subscriber(&self, subscriber: Arc<dyn blaze_events::EventBus>) {
        self.on_before_command(move |env| env.get_event_bus().register(subscriber.clone()));
    }

    /// Injects `listener` into the Skyframe graph from the next build on (Java wraps the server's
    /// evaluator at the next `BuildStartingEvent`).
    ///
    /// PORT: Blaze builds an evaluator per executor, over the graph the server keeps between
    /// commands when there is one: the listener is injected into the kept graph and into every
    /// graph created from now on (until this fixture is dropped). It also sees the events of the
    /// next command before its build starts (loading); the rewinding tests filter by event type
    /// and key.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:301 BuildIntegrationTestCase.injectListenerAtStartOfNextBuild
    pub fn inject_listener_at_start_of_next_build(
        &self,
        listener: Arc<dyn blaze_skyframe::graph_listener::Listener>,
    ) {
        if let Some(evaluator) = self.get_kept_evaluator() {
            evaluator.inject_graph_listener_for_testing(listener.clone());
        }
        blaze_skyframe::graph_listener::inject_into_new_graphs_for_testing(listener);
    }

    /// `write(relativePath, lines...)`: a workspace file, each line ending in `\n`.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:963 BuildIntegrationTestCase.write
    pub fn write(&self, relative_path: &str, lines: &[&str]) -> PathBuf {
        let path = self.workspace.join(relative_path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let mut content = String::new();
        for line in lines {
            content.push_str(line);
            content.push('\n');
        }
        std::fs::write(&path, content).unwrap();
        path
    }

    /// Copies the protolark-provided `project` scl definition into the given scratch file path.
    ///
    /// `PROJECT.scl` files load this file to define their configuration. This method loads the
    /// actual (non-mocked) file, so tests can effectively match production code.
    // PORT: Java reads `TestConstants.PROJECT_SCL_DEFINITION_PATH`
    // ("src/main/protobuf/project/project_proto.scl", TestConstants.java:91) from the runfiles;
    // here it is read from the pinned source tree, as blaze_sky_top's project_function_test does.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1369 BuildIntegrationTestCase.writeProjectSclDefinition
    pub fn write_project_scl_definition(&self, dest: &str, also_write_build_file: bool) {
        let path = std::path::Path::new(&std::env::var_os("HOME").expect("HOME"))
            .join(".cache/blaze/src/bazel-9.3.2/src/main/protobuf/project/project_proto.scl");
        let contents =
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {}", path.display(), e));
        // write(dest, Files.readString(...)): one "line".
        self.write(dest, &[contents.as_str()]);
        if also_write_build_file {
            // dest.substring(0, dest.lastIndexOf('/') + 1) + "BUILD"
            let dir = &dest[..dest.rfind('/').map_or(0, |i| i + 1)];
            self.write(&format!("{dir}BUILD"), &[]);
        }
    }

    /// `buildTarget(targets...)`: `build` with the fixture's options and `targets`.
    ///
    /// PORT: Java returns the `BuildResult` and throws on a failed build; here the command's
    /// result is returned and the test checks it (the build's events and output are in
    /// [`Self::events`] and [`Self::out_err`]).
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:853 BuildIntegrationTestCase.buildTarget
    pub fn build_target(&mut self, targets: &[&str]) -> &BlazeCommandResult {
        let mut args: Vec<String> = vec!["build".to_owned()];
        args.extend(self.options.iter().cloned());
        args.extend(targets.iter().map(|t| t.to_string()));
        self.exec_args(args)
    }

    /// `dispatcher.exec(args, "test", outErr)` with `args` as given (no fixture options): Java
    /// tests that call the dispatcher themselves pass the options they want.
    pub fn dispatch(&mut self, args: &[&str]) -> &BlazeCommandResult {
        self.exec_args(args.iter().map(|a| a.to_string()).collect())
    }

    /// Runs `command` with the fixture's options followed by `args`.
    pub fn run_command(&mut self, command: &str, args: &[&str]) -> &BlazeCommandResult {
        let mut all: Vec<String> = vec![command.to_owned()];
        all.extend(self.options.iter().cloned());
        all.extend(args.iter().map(|a| a.to_string()));
        self.exec_args(all)
    }

    fn exec_args(&mut self, mut args: Vec<String>) -> &BlazeCommandResult {
        // The client's working directory (the client sends it with every command).
        args.push(format!("--client_cwd={}", self.workspace.display()));
        // Java: BlazeRuntimeWrapper.beforeCommand (executeBuild and executeNonBuildCommand):
        // `events.clear()`, so a test's `events` are those of its last command.
        // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BlazeRuntimeWrapper.java:563 BlazeRuntimeWrapper.beforeCommand
        self.clear_events();
        self.out_err = RecordingOutErr::new();
        let result = self
            .dispatcher
            .exec(
                InvocationPolicy::default(),
                args,
                self.out_err.out_err().clone(),
                LockingMode::WAIT,
                UiVerbosity::NORMAL,
                "test",
                None,
            )
            .expect("not interrupted while waiting for the command lock");
        self.last_result = Some(result);
        self.last_result.as_ref().unwrap()
    }

    /// The stdout and stderr of the last command.
    pub fn out_err(&self) -> &RecordingOutErr {
        &self.out_err
    }

    /// `runtimeWrapper.getLastCommandResult()`.
    pub fn get_last_command_result(&self) -> Option<&BlazeCommandResult> {
        self.last_result.as_ref()
    }

    /// The events of the last command (`exec_args` clears them before each command).
    pub fn events(&self) -> Vec<Event> {
        self.collector.events.lock().clone()
    }

    /// Forgets the collected events (`events.clear()`).
    pub fn clear_events(&self) {
        self.collector.events.lock().clear();
    }

    /// The test's `additionalEventsToCollect()` override: the collector keeps these kinds
    /// besides `EventKind.ERRORS_WARNINGS_AND_INFO`.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:207 BuildIntegrationTestCase.events
    pub fn set_additional_events_to_collect(&mut self, kinds: &[EventKind]) {
        self.additional_events_to_collect = kinds.to_vec();
    }

    /// Whether the collector (`Sets.union(EventKind.ERRORS_WARNINGS_AND_INFO,
    /// additionalEventsToCollect())`) keeps an event of `kind`.
    // Java: com/google/devtools/build/lib/events/EventKind.java:107 EventKind.ERRORS_WARNINGS_AND_INFO
    fn is_collected(&self, kind: EventKind) -> bool {
        matches!(
            kind,
            EventKind::Fatal
                | EventKind::Error
                | EventKind::Warning
                | EventKind::Debug
                | EventKind::Pass
                | EventKind::Fail
                | EventKind::Timeout
                | EventKind::Info
        ) || self.additional_events_to_collect.contains(&kind)
    }

    /// `assertContainsEvent(expectedEvent)`: a collected event containing it.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1227 BuildIntegrationTestCase.assertContainsEvent
    pub fn assert_contains_event(&self, expected_event: &str) -> Event {
        let events = self.events();
        events
            .iter()
            .find(|e| self.is_collected(e.get_kind()) && e.get_message().contains(expected_event))
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "no event containing {expected_event:?} among {:?}",
                    events.iter().map(|e| e.get_message()).collect::<Vec<_>>()
                )
            })
    }

    /// `events.assertContainsInfo(expectedMessage)`: a collected INFO event whose text
    /// (`Event.toString()`: kind, location, message) contains `expected_message`.
    // Java: src/test/java/com/google/devtools/build/lib/events/util/EventCollectionApparatus.java:172 EventCollectionApparatus.assertContainsInfo
    // Java: src/test/java/com/google/devtools/build/lib/testutil/MoreAsserts.java:286 MoreAsserts.assertContainsEvent
    pub fn assert_contains_info(&self, expected_message: &str) -> Event {
        let events = self.events();
        events
            .iter()
            .find(|e| e.get_kind() == EventKind::Info && e.to_string().contains(expected_message))
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "Event '{expected_message}' not found; found these though:{}",
                    events
                        .iter()
                        .map(|e| format!("\n  {e}"))
                        .collect::<String>()
                )
            })
    }

    /// `assertDoesNotContainEvent(unexpectedEvent)`.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1241 BuildIntegrationTestCase.assertDoesNotContainEvent
    pub fn assert_does_not_contain_event(&self, unexpected_event: &str) {
        let events = self.events();
        if let Some(e) = events
            .iter()
            .find(|e| self.is_collected(e.get_kind()) && e.get_message().contains(unexpected_event))
        {
            panic!("unexpected event {:?}", e.get_message());
        }
    }

    /// `getRuntime()`.
    pub fn get_runtime(&self) -> &Arc<BlazeRuntime> {
        &self.runtime
    }

    /// `getBlazeWorkspace()`.
    pub fn get_blaze_workspace(&self) -> &Arc<BlazeWorkspace> {
        self.runtime.get_workspace()
    }

    /// The Skyframe graph the last command left for the next one (Java `getSkyframeExecutor()`'s
    /// evaluator after the command); `None` when the server kept none.
    pub fn get_kept_evaluator(&self) -> Option<Arc<Evaluator>> {
        self.runtime
            .get_workspace()
            .get_incremental_state()
            .kept_evaluator()
    }

    /// `getBuildResultListener()`: the `BuildResultListener` of the last command.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1186 BuildIntegrationTestCase.getBuildResultListener
    pub fn get_build_result_listener(&self) -> Arc<BuildResultListener> {
        self.build_result_listener
            .lock()
            .clone()
            .expect("no command has run")
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1190 BuildIntegrationTestCase.getLabelsOfAnalyzedTargets
    pub fn get_labels_of_analyzed_targets(&self) -> Vec<String> {
        self.get_build_result_listener()
            .get_analyzed_targets()
            .iter()
            .map(|x| x.get_label().to_string())
            .collect()
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1196 BuildIntegrationTestCase.getLabelsOfAnalyzedAspects
    pub fn get_labels_of_analyzed_aspects(&self) -> Vec<String> {
        self.get_build_result_listener()
            .get_analyzed_aspects()
            .keys()
            .map(|x| x.get_label().to_string())
            .collect()
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1202 BuildIntegrationTestCase.getLabelsOfBuiltTargets
    pub fn get_labels_of_built_targets(&self) -> Vec<String> {
        self.get_build_result_listener()
            .get_built_targets()
            .iter()
            .map(|x| x.get_label().expect("a built target's label").to_string())
            .collect()
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1208 BuildIntegrationTestCase.getLabelsOfBuiltAspects
    pub fn get_labels_of_built_aspects(&self) -> Vec<String> {
        self.get_build_result_listener()
            .get_built_aspects()
            .iter()
            .map(|x| x.get_label().expect("a built aspect's label").to_string())
            .collect()
    }

    /// `getArtifacts(target)`: the files to build of the target's configured target in the
    /// configuration of the last build (`getFilesToBuild(getConfiguredTarget(target))`).
    ///
    /// PORT: Java asks Skyframe for the configured target of `target` in
    /// `getTargetConfiguration()` (`getConfiguredTargetForTesting`, which evaluates it if it is
    /// not in the graph); here it is the configured target the last build analyzed for `target`
    /// (its `BuildResultListener`), and otherwise the value of the key of `target` in
    /// `getTargetConfiguration()` in the graph the server kept (a target whose analysis
    /// succeeded but which the build did not count as analyzed, e.g. for an action conflict).
    /// A target in neither is not evaluated here: the test fails.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:743 BuildIntegrationTestCase.getArtifacts
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:784 BuildIntegrationTestCase.getConfiguredTarget
    pub fn get_artifacts(&self, target: &str) -> Vec<Artifact> {
        let configured_target = self
            .get_build_result_listener()
            .get_analyzed_targets()
            .into_iter()
            .find(|ct| ct.get_label().to_string() == target)
            .or_else(|| self.get_existing_configured_target(target))
            .unwrap_or_else(|| {
                panic!(
                    "{target} was not analyzed by the last build and has no configured target in \
                     its configuration in the kept graph"
                )
            });
        configured_target
            .get_provider::<FileProvider>()
            .expect("FileProvider")
            .get_files_to_build()
            .to_list()
            .as_ref()
            .clone()
    }

    /// `getTargetConfigurationFromLastBuildResult()`: the top-level configuration of the last
    /// build (`runtimeWrapper.getConfiguration()`); `None` if no build has been run, or the last
    /// build ended before it had a configuration.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:814 BuildIntegrationTestCase.getTargetConfigurationFromLastBuildResult
    pub fn get_target_configuration_from_last_build_result(
        &self,
    ) -> Option<Arc<blaze_build_config::build_configuration_value::BuildConfigurationValue>> {
        self.last_configuration.lock().clone()
    }

    /// `getTargetConfiguration()`, as its key: the configuration of the last build's top-level
    /// targets if they all have the same one, else the build's top-level configuration
    /// (`getTargetConfigurationFromLastBuildResult()`); `None` before the first build.
    ///
    /// PORT: Java takes the targets from the last `BuildResult.getActualTargets()`; the fixture
    /// keeps no `BuildResult` and takes the top-level targets the last build analyzed (its
    /// `BuildResultListener`). Java maps each to its `BuildConfigurationValue` before comparing;
    /// one value per key, so the keys are compared.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:831 BuildIntegrationTestCase.getTargetConfiguration
    fn get_target_configuration_key(
        &self,
    ) -> Option<blaze_build_config::build_configuration_key::BuildConfigurationKey> {
        let base_configuration = self.last_configuration.lock().as_ref().map(|c| c.get_key());
        let mut top_level_target_configurations = Vec::new();
        for ct in self.get_build_result_listener().get_analyzed_targets() {
            if let Some(key) = ct.get_configuration_key()
                && !top_level_target_configurations.contains(&key)
            {
                top_level_target_configurations.push(key);
            }
        }
        if top_level_target_configurations.len() != 1 {
            return base_configuration;
        }
        top_level_target_configurations.pop()
    }

    /// `getResult().getActualTargets()`: the top-level configured targets of the last build.
    ///
    /// PORT: the fixture keeps no `BuildResult`; these are the top-level targets the last build
    /// analyzed, as its `BuildResultListener` saw them (see [`Self::get_target_configuration_key`]).
    // Java: com/google/devtools/build/lib/buildtool/BuildResult.java:192 BuildResult.getActualTargets
    pub fn get_actual_targets(&self) -> Vec<blaze_analysis::configured_target::ConfiguredTarget> {
        self.get_build_result_listener().get_analyzed_targets()
    }

    /// The configuration value of `key` in the graph the server kept, if it has one.
    ///
    /// PORT: Java asks the Skyframe executor (`getConfiguration(eventHandler, key)`), which
    /// evaluates the key; here the value is read from the kept graph, where every configuration
    /// the last build used is done.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2092 SkyframeExecutor.getConfiguration
    fn get_configuration_in_kept_graph(
        &self,
        key: &blaze_build_config::build_configuration_key::BuildConfigurationKey,
    ) -> Option<Arc<blaze_build_config::build_configuration_value::BuildConfigurationValue>> {
        let graph = self.get_kept_evaluator()?;
        graph.get_done_values().into_iter().find_map(|(k, v)| {
            let graph_key =
                k.downcast::<blaze_build_config::build_configuration_key::BuildConfigurationKey>()?;
            if graph_key != key {
                return None;
            }
            v.downcast::<blaze_build_config::build_configuration_value::BuildConfigurationValue>()
                .ok()
        })
    }

    /// `getConfigurationFromLastBuildResult(ct)`: the configuration of `ct`; `None` for a target
    /// in the null configuration.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:818 BuildIntegrationTestCase.getConfigurationFromLastBuildResult
    pub fn get_configuration_from_last_build_result(
        &self,
        ct: &blaze_analysis::configured_target::ConfiguredTarget,
    ) -> Option<Arc<blaze_build_config::build_configuration_value::BuildConfigurationValue>> {
        let key = ct.get_configuration_key()?;
        self.get_configuration_in_kept_graph(&key)
    }

    /// `getTargetConfiguration()`: the configuration of the last build's top-level targets if
    /// they all have the same one, else the build's top-level configuration; `None` before the
    /// first build.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:831 BuildIntegrationTestCase.getTargetConfiguration
    pub fn get_target_configuration(
        &self,
    ) -> Option<Arc<blaze_build_config::build_configuration_value::BuildConfigurationValue>> {
        let base_configuration = self.get_target_configuration_from_last_build_result();
        let key = self.get_target_configuration_key()?;
        if let Some(base) = &base_configuration
            && base.get_key() == key
        {
            return base_configuration;
        }
        self.get_configuration_in_kept_graph(&key)
    }

    /// The configured targets of the kept graph's done configured-target values, with their keys.
    fn configured_targets_in_kept_graph(
        &self,
    ) -> Vec<(
        blaze_analysis::configured_target_key::ConfiguredTargetKey,
        blaze_analysis::configured_target::ConfiguredTarget,
    )> {
        let Some(graph) = self.get_kept_evaluator() else {
            return Vec::new();
        };
        graph
            .get_done_values()
            .into_iter()
            .filter_map(|(key, value)| {
                let ct_key = key
                    .downcast::<blaze_analysis::configured_target_key::ConfiguredTargetKey>()?
                    .clone();
                let value = value
                    .downcast::<blaze_analysis::configured_target_value::ConfiguredTargetValue>()
                    .ok()?;
                Some((ct_key, value.get_configured_target()))
            })
            .collect()
    }

    /// The configured target of `label` whose key has the configuration `configuration` (`None`:
    /// the null configuration), if the kept graph has its value.
    fn existing_configured_target_in(
        &self,
        label: &blaze_cmdline::Label,
        configuration: Option<&blaze_build_config::build_configuration_key::BuildConfigurationKey>,
    ) -> Option<blaze_analysis::configured_target::ConfiguredTarget> {
        self.configured_targets_in_kept_graph()
            .into_iter()
            .find(|(key, _)| {
                key.get_label() == label && key.get_configuration_key() == configuration
            })
            .map(|(_, ct)| ct)
    }

    /// `getExistingConfiguredTarget(target)`: the configured target of `target` in
    /// `getTargetConfiguration()`, if the graph the server kept has it; `None` otherwise.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:804 BuildIntegrationTestCase.getExistingConfiguredTarget
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/util/SkyframeExecutorTestUtils.java:102 SkyframeExecutorTestUtils.getExistingConfiguredTarget
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/util/SkyframeExecutorTestUtils.java:86 SkyframeExecutorTestUtils.getExistingConfiguredTargetValue
    pub fn get_existing_configured_target(
        &self,
        target: &str,
    ) -> Option<blaze_analysis::configured_target::ConfiguredTarget> {
        let configuration_key = self.get_target_configuration_key()?;
        self.existing_configured_target_in(
            &blaze_cmdline::Label::parse_canonical_unchecked(target),
            Some(&configuration_key),
        )
    }

    /// `getAllConfiguredTargets()`: the configured targets of every configured-target value in the
    /// graph the server kept (empty before the first command).
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:799 BuildIntegrationTestCase.getAllConfiguredTargets
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/util/SkyframeExecutorTestUtils.java:125 SkyframeExecutorTestUtils.getAllExistingConfiguredTargets
    pub fn get_all_configured_targets(
        &self,
    ) -> Vec<blaze_analysis::configured_target::ConfiguredTarget> {
        self.configured_targets_in_kept_graph()
            .into_iter()
            .map(|(_, ct)| ct)
            .collect()
    }

    /// `getConfiguredTarget(target)`: the configured target of `target` in
    /// `getTargetConfiguration()`.
    ///
    /// PORT: Java evaluates the key (`getConfiguredTargetForTesting`), which for a target that is
    /// not configurable (a source file) delegates to the key with the null configuration
    /// (TargetAndConfigurationProducer.java:217). Here the value is read from the graph the
    /// server kept: the key in the top-level configuration, else the null-configuration key. A
    /// value that is not in the graph gives `None`; Java would compute a new instance, which an
    /// identity comparison with the graph's configured targets does not match either.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:780 BuildIntegrationTestCase.getConfiguredTarget
    pub fn get_configured_target(
        &self,
        target: &str,
    ) -> Option<blaze_analysis::configured_target::ConfiguredTarget> {
        let label = blaze_cmdline::Label::parse_canonical_unchecked(target);
        let configuration_key = self.get_target_configuration_key()?;
        self.existing_configured_target_in(&label, Some(&configuration_key))
            .or_else(|| self.existing_configured_target_in(&label, None))
    }

    /// `getGeneratingAction(artifact)`: `getActionGraph().getGeneratingAction(artifact)`, the
    /// action at the artifact's generating action key in the value of its action lookup key
    /// (also an `ActionTemplateExpansionKey`, for the outputs of an expanded template). `None`
    /// when the graph has no such value.
    ///
    /// PORT: Java's action graph is the server's Skyframe graph; here it is the graph the last
    /// command left for the next one ([`BuildIntegrationTestCase::get_kept_evaluator`]).
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:707 BuildIntegrationTestCase.getGeneratingAction
    pub fn get_generating_action(&self, artifact: &Artifact) -> Option<blaze_actions::ActionRef> {
        let graph = self
            .get_kept_evaluator()
            .expect("the server kept no Skyframe graph");
        let key = artifact.get_generating_action_key();
        let actions = blaze_runtime::commands::print_action::owner_actions(
            &*graph,
            key.get_action_lookup_key(),
        )?;
        actions.get(key.get_action_index() as usize).cloned()
    }

    /// `directories.getExecRoot(workspaceName)`.
    pub fn get_exec_root(&self) -> PathBuf {
        self.output_base.join("execroot/_main")
    }

    /// `directories.getOutputPath(workspaceName)`.
    pub fn get_output_path(&self) -> PathBuf {
        self.get_exec_root().join("bazel-out")
    }

    /// `getWorkspace()`.
    pub fn get_workspace(&self) -> &Path {
        &self.workspace
    }

    /// Configures the server to record bug reports using a [`RecordingBugReporter`], returned.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:362 BuildIntegrationTestCase.recordBugReportsAndReinitialize
    pub fn record_bug_reports_and_reinitialize(&mut self) -> Arc<RecordingBugReporter> {
        let recording_bug_reporter = Arc::new(RecordingBugReporter::default());
        self.set_custom_bug_reporter_and_reinitialize(recording_bug_reporter.clone());
        recording_bug_reporter
    }

    /// Configures the server to record bug reports using the given reporter.
    ///
    /// The server is reinitialized so that this change is picked up.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:373 BuildIntegrationTestCase.setCustomBugReporterAndReinitialize
    pub fn set_custom_bug_reporter_and_reinitialize(
        &mut self,
        bug_reporter: Arc<dyn blaze_util::bug_report::BugReporter>,
    ) {
        self.bug_reporter = Some(bug_reporter);
        self.reinitialize_and_preserve_options();
    }

    /// `getOutputBase()`.
    pub fn get_output_base(&self) -> &Path {
        &self.output_base
    }
}

impl Default for BuildIntegrationTestCase {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for BuildIntegrationTestCase {
    /// The listeners of [`BuildIntegrationTestCase::inject_listener_at_start_of_next_build`] end
    /// with the fixture (Java's go with the test's server).
    fn drop(&mut self) {
        blaze_skyframe::graph_listener::clear_pending_for_new_graphs_for_testing();
        // PORT: test stand-in (class B), no Java counterpart in the test case. Java's
        // repositoryRemoteHelpersFactoryDelegate is a field of each RemoteModule
        // (RemoteModule.java:185), so every test's runtime starts with an empty one. Blaze's is a
        // process global (blaze_repo_rules remote_helpers.rs DELEGATE, its form of that field),
        // which is why a test needs this reset at all: a command that crashes before
        // RemoteModule.afterCommand's reset (RemoteModule.java:1124) leaves it set, and the next
        // test case's init then fails its checkState. Drop also runs while a failing test
        // unwinds, so one failing test does not poison the ones after it.
        blaze_repo_rules::repository::remote_helpers::reset_repository_remote_helpers_factory();
        // doCleanup: `testRoot.deleteTreesBelow()`, with the ported deleteTreesBelow, which grants
        // the owner access to a directory it cannot open or empty. A build leaves read-only
        // directories under the root (tree artifacts, `OutputPermissions.READONLY`), where
        // `TempDir`'s own removal stops without a word and leaves the tree behind. `TempDir`
        // then removes the emptied root; Java's root is `TestUtils.tmpDir()` (:536-537), the
        // test runner's own directory. A failure fails the test as Java's `IOException` from
        // `cleanUp` does, except while the test already fails (a second panic would abort the
        // run).
        // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:440 BuildIntegrationTestCase.doCleanup
        let test_root = blaze_vfs::UnixFileSystem::create(blaze_vfs::DigestHashFunction::Sha256)
            .get_path(
                self._dir
                    .path()
                    .to_str()
                    .expect("a UTF-8 temporary directory"),
            );
        if let Err(e) = test_root.delete_trees_below()
            && !std::thread::panicking()
        {
            panic!(
                "deleting the test root {} failed: {e}",
                test_root.get_path_string()
            );
        }
        // cleanUp's last step: "If there was a crash in test case, main thread was interrupted."
        // It also clears a status a command leaves set (RemoteExecutionService.shutdown
        // re-asserts the interrupt of an interrupted build on the command thread).
        // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:398 BuildIntegrationTestCase.cleanUp
        blaze_shell::thread_interrupt::interrupted();
    }
}

/// A bug reporter that records the reports (their exceptions' `toString()` texts).
// Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1255 BuildIntegrationTestCase.RecordingBugReporter
#[derive(Default)]
pub struct RecordingBugReporter {
    exceptions: Mutex<Vec<String>>,
}

impl blaze_util::bug_report::BugReporter for RecordingBugReporter {
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1260 BuildIntegrationTestCase.RecordingBugReporter.sendBugReport
    fn send_bug_report(&self, exception: &str) {
        self.exceptions.lock().push(exception.to_owned());
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1266 BuildIntegrationTestCase.RecordingBugReporter.sendNonFatalBugReport
    fn send_non_fatal_bug_report(&self, exception: &str) {
        self.exceptions.lock().push(exception.to_owned());
    }

    /// `sendBugReport(new IllegalStateException(String.format(message, args)))`: the message
    /// comes formatted.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1272 BuildIntegrationTestCase.RecordingBugReporter.logUnexpected
    fn log_unexpected(&self, message: &str) {
        self.send_bug_report(&format!("java.lang.IllegalStateException: {message}"));
    }

    /// `sendBugReport(new IllegalStateException(String.format(message, args), e))`: the
    /// recorded `toString()` does not show the cause.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1278 BuildIntegrationTestCase.RecordingBugReporter.logUnexpected
    fn log_unexpected_with_cause(&self, _exception: &str, message: &str) {
        self.send_bug_report(&format!("java.lang.IllegalStateException: {message}"));
    }
}

impl RecordingBugReporter {
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1288 BuildIntegrationTestCase.RecordingBugReporter.getExceptions
    pub fn get_exceptions(&self) -> Vec<String> {
        self.exceptions.lock().clone()
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1299 BuildIntegrationTestCase.RecordingBugReporter.assertNoExceptions
    pub fn assert_no_exceptions(&self) {
        let exceptions = self.exceptions.lock();
        assert!(exceptions.is_empty(), "bug reports: {exceptions:?}");
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1303 BuildIntegrationTestCase.RecordingBugReporter.clear
    pub fn clear(&self) {
        self.exceptions.lock().clear();
    }
}
