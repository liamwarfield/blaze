//! Port of `StandaloneSpawnStrategyTest`.
// Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:78 StandaloneSpawnStrategyTest
//
// Linux only: the Windows and macOS branches of the Java tests (`OS.getCurrent()`) are not
// taken, so `CMD_EXE`, `getWinSystemBinary` and the `/usr/bin` commands of macOS have no port.

mod analysis_actions_common;

use std::any::Any;
use std::collections::HashSet;
use std::sync::Arc;

use analysis_actions_common::{TestContext, null_action_owner};
use blaze_actions::actions::action::{
    AbstractAction, Action, ComputeKeyError, InputMetadataProvider,
};
use blaze_actions::{ActionKeyContext, Artifact, ArtifactOwner, ArtifactRoot};
use blaze_collect::{NestedSetBuilder, Order};
use blaze_exec::actions::action_adapters::ActionMetadataSnapshot;
use blaze_exec::actions::action_execution::ActionExecutionException;
use blaze_exec::actions::resource_manager::ResourceManager;
use blaze_exec::actions::{ExecException, ResourceSet, SimpleSpawn, Spawn, SpawnResult};
use blaze_exec::exec::action_execution_context::get_context;
use blaze_exec::exec::bin_tools::BinTools;
use blaze_exec::exec::local::local_env_provider::LocalEnvProvider;
use blaze_exec::exec::local::local_spawn_runner::LocalSpawnRunner;
use blaze_exec::exec::runfiles_tree_updater::RunfilesTreeUpdater;
use blaze_exec::exec::spawn_strategy_registry::SpawnStrategyRegistry;
use blaze_exec::exec::spawn_strategy_resolver::SpawnStrategyResolver;
use blaze_exec::standalone::standalone_spawn_strategy::StandaloneSpawnStrategy;
use blaze_exec::util::FileOutErr;
use blaze_optdefs::command::execution_options::ExecutionOptions;
use blaze_optdefs::misc::local_execution_options::LocalExecutionOptions;
use blaze_options::Options;
use blaze_util::Fingerprint;
use blaze_vfs::{DigestHashFunction, Path, PathFragment, Root, UnixFileSystem};
use indexmap::IndexMap;

/// `TestConstants.WORKSPACE_NAME`.
const WORKSPACE_NAME: &str = "_main";

/// A dummy Action class for use in tests (`ActionsTestUtil.NullAction`; blaze_sky_top's port
/// is above this crate).
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:452 ActionsTestUtil.NullAction
#[derive(Debug)]
struct NullAction {
    base: AbstractAction,
}

impl NullAction {
    /// `new NullAction()`: owned by `NULL_ACTION_OWNER`, no inputs, `DUMMY_ARTIFACT` as output.
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:454 NullAction.<init>
    fn new() -> NullAction {
        NullAction {
            base: AbstractAction::new(
                null_action_owner(),
                NestedSetBuilder::empty_set(Order::STABLE_ORDER),
                vec![dummy_artifact()],
            ),
        }
    }
}

impl Action for NullAction {
    fn abstract_action(&self) -> &AbstractAction {
        &self.base
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn java_class_name(&self) -> &'static str {
        "com.google.devtools.build.lib.actions.util.ActionsTestUtil$NullAction"
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:497 NullAction.getMnemonic
    fn get_mnemonic(&self) -> String {
        "Null".to_owned()
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:489 NullAction.computeKey
    fn compute_key(
        &self,
        _action_key_context: &ActionKeyContext,
        _input_metadata_provider: Option<&dyn InputMetadataProvider>,
        fp: &mut Fingerprint,
    ) -> Result<(), ComputeKeyError> {
        fp.add_string("action");
        Ok(())
    }
}

/// `ActionsTestUtil.DUMMY_ARTIFACT`: the source artifact `/dummy` under an absolute root.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:415 ActionsTestUtil.DUMMY_ARTIFACT
fn dummy_artifact() -> Artifact {
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    Artifact::new_source_artifact(
        ArtifactRoot::as_source_root(Root::absolute_root(&fs)),
        PathFragment::create("/dummy"),
        ArtifactOwner::NullOwner,
    )
}

/// The `LocalEnvProvider` lambda of `setUp`: `(env, binTools, fallbackTmpDir) ->
/// ImmutableMap.copyOf(env)`.
struct CopyEnv;

impl LocalEnvProvider for CopyEnv {
    fn rewrite_local_env(
        &self,
        env: &IndexMap<String, String>,
        _bin_tools: &BinTools,
        _fallback_tmp_dir: &str,
    ) -> std::io::Result<IndexMap<String, String>> {
        Ok(env.clone())
    }
}

/// The fields of the Java test class after `setUp`. `executor` is the test context: it holds the
/// exec root, the registered contexts (those of `TestExecutorBuilder`), the strategy registry
/// and the `FileOutErr` (`createContext()` hands the same `outErr` to every action).
struct Fixture {
    _tmp: tempfile::TempDir,
    executor: TestContext,
}

// Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:88 StandaloneSpawnStrategyTest.createTestRoot
fn create_test_root(tmp: &tempfile::TempDir) -> Path {
    // FileSystems.getNativeFileSystem(); TestUtils.tmpDir() is a fresh temporary directory.
    let file_system = UnixFileSystem::create(DigestHashFunction::Sha256);
    let test_root = Path::create(
        PathFragment::create(tmp.path().to_str().unwrap()),
        &file_system,
    )
    .get_relative_str("test");
    test_root.create_directory_and_parents().unwrap();
    test_root.delete_trees_below().unwrap();
    test_root
}

// Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:109 StandaloneSpawnStrategyTest.setUp
fn set_up() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let test_root = create_test_root(&tmp);
    let workspace_dir = test_root.get_relative_str("workspace-name");
    workspace_dir.create_directory().unwrap();
    let out_err = FileOutErr::new(
        test_root.get_relative_str("stdout"),
        test_root.get_relative_str("stderr"),
    );

    // setup output base & directories
    let output_base = test_root.get_relative_str("outputBase");
    output_base.create_directory().unwrap();

    // new BlazeDirectories(new ServerDirectories(outputBase, outputBase, outputBase), ...): the
    // install base (the embedded binaries root) is the output base, the exec root base is
    // <outputBase>/execroot.
    let install_base = output_base.clone();
    // PORT: IntegrationMock.getIntegrationBinTools symlinks the integration tools into the exec
    // root; no spawn of these tests runs one (the BinTools list is empty and there is no process
    // wrapper), so nothing is linked.
    // The parsed --verbose_failures goes to no object in the Java test (the strategy gets
    // `new ExecutionOptions()`), so it is not parsed here either.
    let local_execution_options = Options::<LocalExecutionOptions>::get_defaults();

    let resource_manager = ResourceManager::new();
    resource_manager.set_available_resources(ResourceSet::create(
        /* memory_mb= */ 1.0, /* cpu= */ 1.0, /* local_test_count= */ 1,
    ));
    let exec_root = output_base
        .get_relative_str("execroot")
        .get_relative_str(WORKSPACE_NAME);
    let bin_tools = BinTools::for_integration_testing(install_base, Vec::new());
    let strategy = StandaloneSpawnStrategy::new(
        exec_root.clone(),
        Arc::new(LocalSpawnRunner::new(
            exec_root.clone(),
            Arc::new(local_execution_options),
            resource_manager,
            Arc::new(CopyEnv),
            Arc::new(bin_tools),
            /* process_wrapper= */ None,
            // Mockito.mock(RunfilesTreeUpdater.class): no spawn here has runfiles.
            Arc::new(RunfilesTreeUpdater::new(exec_root.clone())),
        )),
        // `new ExecutionOptions()`: Java's fields without initializers. The strategy reads only
        // verboseFailures, false both there and in the option defaults used here.
        Arc::new(ExecutionOptions::default()),
    );
    // new TestExecutorBuilder(fileSystem, directories).addStrategy(strategy, "standalone")
    //     .setDefaultStrategies("standalone").build()
    let mut executor = TestContext::new(exec_root.clone());
    executor.spawn_strategy_registry = Some(Arc::new(
        SpawnStrategyRegistry::builder()
            .register_strategy(Arc::new(strategy), &["standalone"])
            .set_default_strategies(&["standalone".to_string()])
            .build()
            .unwrap(),
    ));
    // createContext(): the test's outErr and clientEnv = System.getenv().
    executor.out_err = out_err;
    executor.client_env = std::env::vars().collect();

    exec_root.create_directory_and_parents().unwrap();
    Fixture {
        _tmp: tmp,
        executor,
    }
}

// Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:157 StandaloneSpawnStrategyTest.createSpawn
fn create_spawn(arguments: &[&str]) -> SimpleSpawn {
    spawn_with_environment(arguments, IndexMap::new())
}

/// `new SimpleSpawn(new NullAction(), arguments, environment, ImmutableMap.of(),
/// NestedSetBuilder.emptySet(STABLE_ORDER), ImmutableSet.of(), ResourceSet.ZERO)`.
fn spawn_with_environment(
    arguments: &[&str],
    environment: IndexMap<String, String>,
) -> SimpleSpawn {
    SimpleSpawn::new_simple(
        ActionMetadataSnapshot::of(&NullAction::new()),
        arguments.iter().map(|a| a.to_string()).collect(),
        environment,
        /* execution_info= */ IndexMap::new(),
        /* inputs= */ NestedSetBuilder::empty_set(Order::STABLE_ORDER),
        /* outputs= */ Vec::new(),
        Arc::new(ResourceSet::zero()),
    )
}

impl Fixture {
    // Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:168 StandaloneSpawnStrategyTest.out
    fn out(&self) -> String {
        self.executor.out_err.out_as_latin1()
    }

    // Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:172 StandaloneSpawnStrategyTest.err
    fn err(&self) -> String {
        self.executor.out_err.err_as_latin1()
    }

    // Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:187 StandaloneSpawnStrategyTest.run
    fn run(&self, spawn: &dyn Spawn) -> Result<Vec<SpawnResult>, ExecException> {
        get_context::<SpawnStrategyResolver>(&self.executor)
            .expect("SpawnStrategyResolver is registered")
            .exec(spawn, &self.executor)
    }
}

// Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:222 StandaloneSpawnStrategyTest.getFalseCommand
fn get_false_command() -> &'static str {
    "/bin/false"
}

// Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:232 StandaloneSpawnStrategyTest.getTrueCommand
fn get_true_command() -> &'static str {
    "/bin/true"
}

// Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:177 StandaloneSpawnStrategyTest.testBinTrueExecutesFine
#[test]
fn test_bin_true_executes_fine() {
    let f = set_up();
    let spawn = create_spawn(&[get_true_command()]);
    f.run(&spawn).unwrap();

    assert_eq!(f.out(), "");
    assert_eq!(f.err(), "");
}

// Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:215 StandaloneSpawnStrategyTest.testBinFalseYieldsException
#[test]
fn test_bin_false_yields_exception() {
    let f = set_up();
    let e = f
        .run(&create_spawn(&[get_false_command()]))
        .expect_err("expected ExecException");
    assert!(
        e.get_message()
            .contains("failed: error executing Null command"),
        "got: {}",
        e.get_message()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:243 StandaloneSpawnStrategyTest.testBinEchoPrintsArguments
#[test]
fn test_bin_echo_prints_arguments() {
    let f = set_up();
    let spawn = create_spawn(&["/bin/echo", "Hello,", "world."]);
    f.run(&spawn).unwrap();
    assert_eq!(f.out(), "Hello, world.\n");
    assert_eq!(f.err(), "");
}

// Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:256 StandaloneSpawnStrategyTest.testCommandRunsInWorkingDir
#[test]
fn test_command_runs_in_working_dir() {
    let f = set_up();
    let spawn = create_spawn(&["/bin/pwd"]);
    f.run(&spawn).unwrap();
    assert_eq!(
        f.out().replace('\\', "/"),
        format!("{}\n", f.executor.exec_root)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:268 StandaloneSpawnStrategyTest.testCommandHonorsEnvironment
#[test]
fn test_command_honors_environment() {
    let f = set_up();
    let mut environment = IndexMap::new();
    environment.insert("foo".to_string(), "bar".to_string());
    environment.insert("baz".to_string(), "boo".to_string());
    let spawn = spawn_with_environment(&["/usr/bin/env"], environment);
    f.run(&spawn).unwrap();
    let out = f.out();
    // out().split(System.lineSeparator()): String.split drops the trailing empty strings.
    let mut lines: Vec<&str> = out.split('\n').collect();
    while lines.last() == Some(&"") {
        lines.pop();
    }
    let environment: HashSet<&str> = lines.into_iter().collect();
    assert_eq!(environment, HashSet::from(["foo=bar", "baz=boo"]));
}

// Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:293 StandaloneSpawnStrategyTest.testStandardError
#[test]
fn test_standard_error() {
    let f = set_up();
    let spawn = create_spawn(&["/bin/sh", "-c", "echo Oops! >&2"]);
    f.run(&spawn).unwrap();
    assert_eq!(f.err(), "Oops!\n");
    assert_eq!(f.out(), "");
}

/// Regression test for https://github.com/bazelbuild/bazel/issues/10572 Make sure we do have the
/// command line executed in the error message of ActionExecutionException when
/// --verbose_failures is enabled.
// Java: src/test/java/com/google/devtools/build/lib/standalone/StandaloneSpawnStrategyTest.java:311 StandaloneSpawnStrategyTest.testVerboseFailures
#[test]
fn test_verbose_failures() {
    let f = set_up();
    let e = f
        .run(&create_spawn(&[get_false_command()]))
        .expect_err("expected ExecException");
    let action_execution_exception =
        ActionExecutionException::from_exec_exception(&e, None, &NullAction::new());
    assert!(
        action_execution_exception
            .get_message()
            .contains("failed: error executing Null command"),
        "got: {}",
        action_execution_exception.get_message()
    );
}
