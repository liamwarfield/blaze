//! Port of `analysis/extra/ExtraActionTest.java`.

use std::any::Any;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use blaze_actions::actions::action::{
    AbstractAction, Action, CommandLineError, ComputeKeyError, InputMetadataProvider,
};
use blaze_actions::actions::action_lookup::ActionLookupKey;
use blaze_actions::{
    ActionKeyContext, ActionLookupKeyRef, ActionOwner, ActionRef, Artifact, ArtifactRoot, RootType,
};
use blaze_cmdline::Label;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use blaze_events::location::Location;
use blaze_protos::blaze::{ExtraActionInfo, JavaCompileInfo};
use blaze_util::Fingerprint;
use blaze_vfs::{DigestHashFunction, Path, PathFragment, UnixFileSystem};
use indexmap::IndexMap;

use super::extra_action::ExtraAction;
use super::extra_action_info_file_write_action::ExtraActionInfoFileWriteAction;

/// `ActionsTestUtil.NULL_ARTIFACT_OWNER`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct NullArtifactOwner;

impl fmt::Display for NullArtifactOwner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NULL_ARTIFACT_OWNER")
    }
}

impl ActionLookupKey for NullArtifactOwner {
    fn get_label(&self) -> Option<Label> {
        Some(Label::parse_canonical("//null/action:owner").unwrap())
    }
    fn get_configuration_checksum(&self) -> Option<String> {
        None
    }
    fn function_name(&self) -> &'static str {
        "NULL_ARTIFACT_OWNER"
    }
    fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
        other.as_any().is::<NullArtifactOwner>()
    }
    fn key_hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// `ActionsTestUtil.NULL_ACTION_OWNER`.
fn null_action_owner() -> ActionOwner {
    ActionOwner::create_dummy(
        Some(Label::parse_canonical("//null/action:owner").unwrap()),
        Location::new("dummy-file", 0, 0),
        "dummy-kind",
        "dummy-configuration-mnemonic",
        "dummy-configuration",
        None,
        false,
        // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:432 ActionsTestUtil.NULL_ACTION_OWNER
        Some(blaze_actions::actions::platform_info::empty_platform_info()),
        Vec::new(),
        IndexMap::new(),
    )
}

/// `ActionsTestUtil.createArtifact(root, path)` under `/out` (a derived root `out`).
fn out_artifact(name: &str) -> Artifact {
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    let exec_root = Path::create(PathFragment::create("/"), &fs);
    let root = ArtifactRoot::as_derived_root(&exec_root, RootType::OUTPUT, &["out"]);
    let exec_path = root.get_exec_path().get_relative_str(name);
    Artifact::create_derived_artifact(root, exec_path, ActionLookupKeyRef::new(NullArtifactOwner))
}

/// `NullAction` with an overridden `getExtraActionInfo` (Java's `SpecifiedInfoAction`), or a
/// mocked action that discovers inputs (`testUpdateInputsNotPassedToShadowedAction`).
#[derive(Debug)]
struct SpecifiedInfoAction {
    base: AbstractAction,
    info: ExtraActionInfo,
    discovers_inputs: bool,
    update_inputs_called: AtomicBool,
}

impl SpecifiedInfoAction {
    fn new(info: ExtraActionInfo, discovers_inputs: bool) -> SpecifiedInfoAction {
        SpecifiedInfoAction {
            base: AbstractAction::new(
                null_action_owner(),
                NestedSetBuilder::empty_set(Order::STABLE_ORDER),
                [out_artifact("null.out")],
            ),
            info,
            discovers_inputs,
            update_inputs_called: AtomicBool::new(false),
        }
    }
}

impl Action for SpecifiedInfoAction {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/extra/ExtraActionTest.java:83 ExtraActionTest.SpecifiedInfoAction
    fn java_class_name(&self) -> &'static str {
        "com.google.devtools.build.lib.analysis.extra.ExtraActionTest$SpecifiedInfoAction"
    }

    fn abstract_action(&self) -> &AbstractAction {
        &self.base
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn get_mnemonic(&self) -> String {
        "Null".to_owned()
    }
    fn compute_key(
        &self,
        _action_key_context: &ActionKeyContext,
        _input_metadata_provider: Option<&dyn InputMetadataProvider>,
        _fp: &mut Fingerprint,
    ) -> Result<(), ComputeKeyError> {
        Ok(())
    }
    fn get_extra_action_info(
        &self,
        _action_key_context: &ActionKeyContext,
    ) -> Result<ExtraActionInfo, CommandLineError> {
        Ok(self.info.clone())
    }
    fn discovers_inputs(&self) -> bool {
        self.discovers_inputs
    }
    fn inputs_discovered(&self) -> bool {
        true
    }
    fn set_inputs_discovered(&self, _inputs_discovered: bool) {}
    fn update_inputs(&self, _inputs: NestedSet<Artifact>) {
        self.update_inputs_called.store(true, Ordering::SeqCst);
    }
}

#[test]
fn test_extra_action_info_affects_mnemonic() {
    let action_key_context = Arc::new(ActionKeyContext::new());
    let info_one = ExtraActionInfo {
        java_compile_info: Some(JavaCompileInfo {
            source_file: vec!["one".to_owned()],
            ..Default::default()
        }),
        ..Default::default()
    };
    let info_two = ExtraActionInfo {
        java_compile_info: Some(JavaCompileInfo {
            source_file: vec!["two".to_owned()],
            ..Default::default()
        }),
        ..Default::default()
    };

    let output = out_artifact("test.out");
    let action_one = ExtraActionInfoFileWriteAction::new(
        null_action_owner(),
        output.clone(),
        Arc::new(SpecifiedInfoAction::new(info_one, false)),
    );
    let action_two = ExtraActionInfoFileWriteAction::new(
        null_action_owner(),
        output,
        Arc::new(SpecifiedInfoAction::new(info_two, false)),
    );

    assert_ne!(
        action_one.get_key(&action_key_context, None).unwrap(),
        action_two.get_key(&action_key_context, None).unwrap()
    );
}

/// Regression test. The Spawn created for extra actions needs to pass the environment of the
/// extra action by getting the result of SpawnAction.getEnvironment() method instead of relying
/// on the default field value of BaseSpawn.environment.
// Java: src/test/java/com/google/devtools/build/lib/analysis/extra/ExtraActionTest.java:128 ExtraActionTest.testEnvironmentPassedOnOverwrite
#[test]
fn test_environment_passed_on_overwrite() {
    use blaze_exec::actions::ExecutableAction;

    let extra_action = ExtraAction::new(
        null_action_owner(),
        NestedSetBuilder::empty_set(Order::STABLE_ORDER),
        vec![out_artifact("test.out")],
        // PORT: Java's `new NullAction()`; the stand-in differs from it only in
        // getExtraActionInfo, which this test does not read.
        Arc::new(SpecifiedInfoAction::new(ExtraActionInfo::default(), false)),
        false,
        blaze_actions::actions::command_line::of(vec![
            "one".to_owned(),
            "two".to_owned(),
            "thee".to_owned(),
        ]),
        Arc::new(
            blaze_actions::actions::action_environment::ActionEnvironment::create_fixed(
                IndexMap::from([("TEST".to_owned(), "TEST_VALUE".to_owned())]),
            ),
        ),
        IndexMap::new(),
        "Executing extra action bla bla".to_owned(),
        "bla bla".to_owned(),
    );

    let spawn_environment: Arc<Mutex<IndexMap<String, String>>> = Arc::default();
    let fake_spawn_strategy = FakeSpawnStrategy {
        spawn_environment: spawn_environment.clone(),
    };

    // new TestExecutorBuilder(fileSystem, execRoot).addStrategy(fakeSpawnStrategy, "fake")
    //     .setDefaultStrategies("fake").build()
    let test_executor = TestExecutor::new(
        blaze_exec::exec::spawn_strategy_registry::SpawnStrategyRegistry::builder()
            .register_strategy(Arc::new(fake_spawn_strategy), &["fake"])
            .set_default_strategies(&["fake".to_string()])
            .build()
            .unwrap(),
    );

    let action_result = extra_action
        .execute(&test_executor)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(action_result.spawn_results().is_empty());
    assert!(spawn_environment.lock().unwrap().get("TEST").is_some());
    assert_eq!(
        spawn_environment
            .lock()
            .unwrap()
            .get("TEST")
            .map(String::as_str),
        Some("TEST_VALUE")
    );
}

/// The test's anonymous `SpawnStrategy`: records the spawn's environment and runs nothing.
// Java: src/test/java/com/google/devtools/build/lib/analysis/extra/ExtraActionTest.java:147 ExtraActionTest.testEnvironmentPassedOnOverwrite
struct FakeSpawnStrategy {
    spawn_environment: Arc<Mutex<IndexMap<String, String>>>,
}

impl fmt::Display for FakeSpawnStrategy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FakeSpawnStrategy")
    }
}

impl blaze_exec::actions::spawn_strategy::SpawnStrategy for FakeSpawnStrategy {
    fn exec(
        &self,
        spawn: &dyn blaze_exec::actions::Spawn,
        _action_execution_context: &dyn blaze_exec::exec::action_execution_context::ActionExecutionContext,
    ) -> Result<Vec<blaze_exec::actions::SpawnResult>, blaze_exec::actions::ExecException> {
        self.spawn_environment
            .lock()
            .unwrap()
            .extend(spawn.get_environment().clone());
        Ok(Vec::new())
    }

    fn can_exec(
        &self,
        _spawn: &dyn blaze_exec::actions::Spawn,
        _action_context_registry: &dyn blaze_exec::exec::action_execution_context::ActionContextRegistry,
    ) -> bool {
        true
    }

    fn get_simple_class_name(&self) -> String {
        // Java: the anonymous class's simple name is empty.
        String::new()
    }
}

/// `new FakeActionInputFileCache()`: no input has metadata.
// Java: src/test/java/com/google/devtools/build/lib/exec/util/FakeActionInputFileCache.java:45 FakeActionInputFileCache.<init>
struct FakeActionInputFileCache;

impl blaze_exec::actions::InputMetadataProvider for FakeActionInputFileCache {
    fn get_input_metadata(
        &self,
        _input: &blaze_exec::actions::ActionInputRef,
    ) -> std::io::Result<Option<blaze_exec::actions::FileArtifactValue>> {
        Ok(None)
    }
    fn get_tree_metadata(
        &self,
        _input: &blaze_exec::actions::ActionInputRef,
    ) -> Option<Arc<blaze_exec::actions::TreeArtifactValue>> {
        None
    }
    fn get_fileset(
        &self,
        _input: &blaze_exec::actions::ActionInputRef,
    ) -> Option<Arc<blaze_exec::actions::FilesetOutputTree>> {
        None
    }
    fn get_runfiles_metadata(
        &self,
        _input: &blaze_exec::actions::ActionInputRef,
    ) -> Option<Arc<blaze_exec::actions::RunfilesArtifactValue>> {
        None
    }
    fn get_input(&self, _exec_path: &PathFragment) -> Option<blaze_exec::actions::ActionInputRef> {
        None
    }
}

/// The test's `new ActionExecutionContext(testExecutor, new FakeActionInputFileCache(), ...)`
/// over the executor `TestExecutorBuilder` builds: exec root `/`, the default action contexts
/// (`TestConstants.WORKSPACE_NAME`) and the given spawn strategy registry.
///
/// PORT: Java passes a null `FileOutErr` and event handler and an empty client environment; the
/// Rust context needs values, so it holds an unused `FileOutErr` and an empty event store.
struct TestExecutor {
    exec_root: Path,
    metadata: FakeActionInputFileCache,
    out_err: blaze_exec::util::file_out_err::FileOutErr,
    client_env: IndexMap<String, String>,
    events: blaze_events::StoredEventHandler,
    clock: blaze_events::JavaClock,
    contexts: std::collections::HashMap<
        std::any::TypeId,
        blaze_exec::actions::action_execution::ActionContextRef,
    >,
    spawn_strategy_registry: Arc<blaze_exec::exec::spawn_strategy_registry::SpawnStrategyRegistry>,
}

impl TestExecutor {
    // Java: src/test/java/com/google/devtools/build/lib/exec/util/TestExecutorBuilder.java:137 TestExecutorBuilder.build
    fn new(
        spawn_strategy_registry: blaze_exec::exec::spawn_strategy_registry::SpawnStrategyRegistry,
    ) -> TestExecutor {
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        let exec_root = Path::create(PathFragment::create("/"), &fs);
        TestExecutor {
            out_err: blaze_exec::util::file_out_err::FileOutErr::new(
                exec_root.get_relative_str("stdout"),
                exec_root.get_relative_str("stderr"),
            ),
            exec_root,
            metadata: FakeActionInputFileCache,
            client_env: IndexMap::new(),
            events: blaze_events::StoredEventHandler::new(),
            clock: blaze_events::JavaClock,
            contexts: blaze_exec::analysis::actions::default_action_contexts("_main")
                .into_iter()
                .collect(),
            spawn_strategy_registry: Arc::new(spawn_strategy_registry),
        }
    }
}

impl blaze_exec::exec::action_execution_context::ActionContextRegistry for TestExecutor {
    fn get_spawn_strategy_registry(
        &self,
    ) -> Option<Arc<blaze_exec::exec::spawn_strategy_registry::SpawnStrategyRegistry>> {
        Some(self.spawn_strategy_registry.clone())
    }
    fn get_context_any(
        &self,
        type_id: std::any::TypeId,
    ) -> Option<blaze_exec::actions::action_execution::ActionContextRef> {
        self.contexts.get(&type_id).cloned()
    }
}

impl blaze_exec::exec::action_execution_context::ActionExecutionContext for TestExecutor {
    fn get_exec_root(&self) -> &Path {
        &self.exec_root
    }
    fn get_input_metadata_provider(&self) -> &dyn blaze_exec::actions::InputMetadataProvider {
        &self.metadata
    }
    fn get_file_out_err(&self) -> &blaze_exec::util::file_out_err::FileOutErr {
        &self.out_err
    }
    fn get_client_env(&self) -> &IndexMap<String, String> {
        &self.client_env
    }
    fn get_event_handler(&self) -> &dyn blaze_events::ExtendedEventHandler {
        &self.events
    }
    fn get_clock(&self) -> &dyn blaze_events::Clock {
        &self.clock
    }
    fn maybe_report_subcommand(
        &self,
        _spawn: &dyn blaze_exec::actions::Spawn,
        _spawn_runner: Option<&str>,
    ) {
    }
    fn post_progress(
        &self,
        _action: &dyn blaze_exec::actions::ActionExecutionMetadata,
        _progress: &blaze_exec::exec::spawn_runner::ProgressStatus,
    ) {
    }
}

#[test]
fn test_update_inputs_not_passed_to_shadowed_action() {
    // PORT: Java's mocked shadowed action; source artifacts are derived ones here (the test is
    // about which action's inputs are updated).
    let extra_in = out_artifact("extra.in");
    let discovered_in = out_artifact("discovered.in");
    let shadowed = Arc::new(SpecifiedInfoAction::new(ExtraActionInfo::default(), true));
    let shadowed_action: ActionRef = shadowed.clone();
    let extra_action = ExtraAction::new(
        null_action_owner(),
        NestedSetBuilder::create(Order::STABLE_ORDER, [extra_in.clone()]),
        vec![out_artifact("test.out")],
        shadowed_action,
        false,
        blaze_actions::actions::command_line::of(Vec::new()),
        Arc::new(blaze_actions::actions::action_environment::EMPTY),
        IndexMap::new(),
        "Executing extra action bla bla".to_owned(),
        "bla bla".to_owned(),
    );
    extra_action.update_inputs(NestedSetBuilder::create(
        Order::STABLE_ORDER,
        [extra_in, discovered_in],
    ));
    assert!(!shadowed.update_inputs_called.load(Ordering::SeqCst));
}

#[test]
#[ignore = "not applicable (root, 2026-12-04, serialization): needs action serialization (AutoCodec), not ported"]
fn test_serialization_round_trip_resets_inputs() {}
