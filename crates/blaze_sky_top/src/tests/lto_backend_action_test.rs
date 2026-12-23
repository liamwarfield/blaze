//! Port of `LtoBackendActionTest` (src/test/java rules/cpp/LtoBackendActionTest.java).
//!
//! `serializationRoundTrip_resetsInputs` (:262) is not here: docs/not-ported.md rules it out
//! (serialization).

use std::sync::Arc;

use blaze_actions::actions::action::{
    Action, CommandAction, DEFAULT_RESOURCE_SET_CPU, DEFAULT_RESOURCE_SET_MEMORY_MB,
};
use blaze_actions::actions::action_environment::ActionEnvironment;
use blaze_actions::actions::command_lines::CommandLines;
use blaze_actions::{ActionRef, Artifact};
use blaze_analysis::rule::config_util::ConfigurationSpawnActionConfiguration;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use blaze_events::{Clock, ExtendedEventHandler, JavaClock, StoredEventHandler};
use blaze_exec::actions::resource_set::ResourceSet;
use blaze_exec::actions::{
    ActionExecutionMetadata, ActionInputRef, ExecutableAction, FileArtifactValue,
    FilesetOutputTree, InputMetadataProvider, RunfilesArtifactValue, Spawn, TreeArtifactValue,
};
use blaze_exec::analysis::actions::spawn_action::get_spawn_for_testing;
use blaze_exec::exec::action_execution_context::{ActionContextRegistry, ActionExecutionContext};
use blaze_exec::exec::spawn_runner::ProgressStatus;
use blaze_exec::util::FileOutErr;
use blaze_rules::cpp::lto_backend_action::{BitcodeFiles, LtoBackendAction};
use blaze_vfs::{Path, PathFragment};
use indexmap::IndexMap;

use crate::testing::BuildViewTestCase;
use crate::testing::action_tester;
use crate::testing::actions_test_util::null_action_owner;
use crate::testing::analysis_test_util::CollectingAnalysisEnvironment;
use crate::testing::test_constants::WORKSPACE_NAME;

/// The fields the Java test class sets in its two `@Before` methods.
struct Fixture {
    t: BuildViewTestCase,
    bitcode1_artifact: Artifact,
    bitcode2_artifact: Artifact,
    index1_artifact: Artifact,
    index2_artifact: Artifact,
    imports1_artifact: Artifact,
    imports2_artifact: Artifact,
    destination_artifact: Artifact,
    all_bitcode_files: Arc<BitcodeFiles>,
    collecting_analysis_environment: CollectingAnalysisEnvironment,
    context: TestActionExecutionContext,
}

/// `createArtifacts()` then `createExecutorAndContext()`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LtoBackendActionTest.java:75 LtoBackendActionTest.createArtifacts
fn set_up() -> Fixture {
    let mut t = BuildViewTestCase::new();
    let collecting_analysis_environment =
        CollectingAnalysisEnvironment::new(t.get_test_analysis_environment());
    let bitcode1_artifact = t.get_source_artifact("bitcode1.o");
    let bitcode2_artifact = t.get_source_artifact("bitcode2.o");
    let index1_artifact = t.get_source_artifact("bitcode1.thinlto.bc");
    let index2_artifact = t.get_source_artifact("bitcode2.thinlto.bc");
    t.scratch.file("bitcode1.imports", &[]);
    t.scratch.file("bitcode2.imports", &["bitcode1.o"]);
    let imports1_artifact = t.get_source_artifact("bitcode1.imports");
    let imports2_artifact = t.get_source_artifact("bitcode2.imports");
    let destination_artifact = t.get_bin_artifact_with_no_owner("output");
    let all_bitcode_files = Arc::new(BitcodeFiles::new(stable_set(&[
        &bitcode1_artifact,
        &bitcode2_artifact,
    ])));
    let context = create_executor_and_context(&t);
    Fixture {
        t,
        bitcode1_artifact,
        bitcode2_artifact,
        index1_artifact,
        index2_artifact,
        imports1_artifact,
        imports2_artifact,
        destination_artifact,
        all_bitcode_files,
        collecting_analysis_environment,
        context,
    }
}

/// `NestedSetBuilder.create(Order.STABLE_ORDER, artifacts...)`.
fn stable_set(artifacts: &[&Artifact]) -> NestedSet<Artifact> {
    let mut builder = NestedSetBuilder::new_builder(Order::STABLE_ORDER);
    for artifact in artifacts {
        builder.add((*artifact).clone());
    }
    builder.build()
}

/// The `ActionExecutionContext` of `createExecutorAndContext()`: no input metadata provider and
/// no action file system (so an input's path is the artifact's own path), a new `FileOutErr`, a
/// new `StoredEventHandler` and an empty client environment.
///
/// PORT: Java builds it over `new TestExecutorBuilder(fileSystem, directories).build()`, whose
/// exec root is `directories.getExecRoot(TestConstants.WORKSPACE_NAME)`
/// (TestExecutorBuilder.java:62); only that exec root is kept, since nothing here runs a spawn.
/// Java's null metadata provider becomes a provider that knows no input.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LtoBackendActionTest.java:93 LtoBackendActionTest.createExecutorAndContext
struct TestActionExecutionContext {
    exec_root: Path,
    out_err: FileOutErr,
    client_env: IndexMap<String, String>,
    events: StoredEventHandler,
    metadata: NoInputMetadata,
    clock: JavaClock,
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LtoBackendActionTest.java:93 LtoBackendActionTest.createExecutorAndContext
fn create_executor_and_context(t: &BuildViewTestCase) -> TestActionExecutionContext {
    TestActionExecutionContext {
        // BlazeDirectories.getExecRoot(workspaceName): <execroot base>/<workspace name>.
        exec_root: t
            .output_base
            .get_child("execroot")
            .get_child(WORKSPACE_NAME),
        out_err: FileOutErr::new_null(),
        client_env: IndexMap::new(),
        events: StoredEventHandler::new(),
        metadata: NoInputMetadata,
        clock: JavaClock,
    }
}

/// The input metadata provider of a context made with `inputMetadataProvider = null`.
struct NoInputMetadata;

impl InputMetadataProvider for NoInputMetadata {
    fn get_input_metadata(
        &self,
        _input: &ActionInputRef,
    ) -> std::io::Result<Option<FileArtifactValue>> {
        Ok(None)
    }
    fn get_tree_metadata(&self, _input: &ActionInputRef) -> Option<Arc<TreeArtifactValue>> {
        None
    }
    fn get_fileset(&self, _input: &ActionInputRef) -> Option<Arc<FilesetOutputTree>> {
        None
    }
    fn get_runfiles_metadata(&self, _input: &ActionInputRef) -> Option<Arc<RunfilesArtifactValue>> {
        None
    }
    fn get_input(&self, _exec_path: &PathFragment) -> Option<ActionInputRef> {
        None
    }
}

impl ActionContextRegistry for TestActionExecutionContext {}

impl ActionExecutionContext for TestActionExecutionContext {
    fn get_exec_root(&self) -> &Path {
        &self.exec_root
    }
    fn get_input_metadata_provider(&self) -> &dyn InputMetadataProvider {
        &self.metadata
    }
    fn get_file_out_err(&self) -> &FileOutErr {
        &self.out_err
    }
    fn get_client_env(&self) -> &IndexMap<String, String> {
        &self.client_env
    }
    fn get_event_handler(&self) -> &dyn ExtendedEventHandler {
        &self.events
    }
    fn get_clock(&self) -> &dyn Clock {
        &self.clock
    }
    fn maybe_report_subcommand(&self, _spawn: &dyn Spawn, _spawn_runner: Option<&str>) {}
    fn post_progress(&self, _action: &dyn ActionExecutionMetadata, _progress: &ProgressStatus) {}
}

/// The path that stands for Java's absolute scratch path `/bin/clang`.
///
/// PORT: Java's absolute paths are on the test's in-memory file system; Blaze's tests use the
/// real one, so `/bin/clang` is `bin/clang` next to the workspace, in the test's own directory
/// (as in starlark_rule_context_test.rs). Java's expected argument is that file's own path, so
/// the assertions compare with this path.
fn clang_path(t: &BuildViewTestCase) -> String {
    format!(
        "{}/bin/clang",
        t.root_directory
            .get_parent_directory()
            .expect("the workspace has a parent")
            .get_path_string()
    )
}

/// `CommandLines.builder().addSingleArgument(scratch.file("/bin/clang").asFragment()).build()`.
fn clang_command_lines(t: &BuildViewTestCase) -> CommandLines {
    let clang = t.scratch.file(&clang_path(t), &[]);
    let mut builder = CommandLines::builder();
    builder.add_single_argument(clang.as_fragment().get_path_string());
    builder.build()
}

/// `assertThat(artifacts).containsExactly(expected...)` (any order, same multiplicity).
fn assert_artifacts_contain_exactly(actual: &[Artifact], expected: &[&Artifact]) {
    let actual: Vec<String> = actual
        .iter()
        .map(|a| a.get_exec_path_string().to_string())
        .collect();
    let expected: Vec<&str> = expected.iter().map(|a| a.get_exec_path_string()).collect();
    crate::testing::assert_contains_exactly(&actual, &expected);
}

/// The assertions `testEmptyImports` and `testNonEmptyImports` make before discovering inputs.
fn assert_created_action(f: &mut Fixture, action: &LtoBackendAction, inputs: &[&Artifact]) {
    assert_eq!(
        action.get_owner().get_label(),
        null_action_owner().get_label()
    );
    assert_artifacts_contain_exactly(&action.get_inputs().to_list(), inputs);
    assert_artifacts_contain_exactly(&action.get_outputs(), &[&f.destination_artifact]);
    let spawn = get_spawn_for_testing(action.spawn_action())
        .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}"));
    assert_eq!(
        spawn
            .get_local_resources()
            .unwrap_or_else(|e| panic!("ExecException: {e:?}")),
        ResourceSet::create_with_ram_cpu(DEFAULT_RESOURCE_SET_MEMORY_MB, DEFAULT_RESOURCE_SET_CPU)
    );
    assert_eq!(
        action
            .get_arguments()
            .unwrap_or_else(|e| panic!("CommandLineExpansionException: {e:?}")),
        [clang_path(&f.t)]
    );
    assert_eq!(
        action.get_progress_message(None).as_deref(),
        Some("LTO Backend Compile output")
    );
    assert!(!action.inputs_known());
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LtoBackendActionTest.java:114 LtoBackendActionTest.testEmptyImports
#[test]
fn test_empty_imports() {
    let mut f = set_up();
    let configuration = ConfigurationSpawnActionConfiguration(f.t.get_target_configuration());
    let action = Arc::new(LtoBackendAction::create(
        null_action_owner(),
        Some(&configuration),
        stable_set(&[&f.bitcode1_artifact, &f.index1_artifact]),
        Some(f.all_bitcode_files.clone()),
        Some(f.imports1_artifact.clone()),
        vec![f.destination_artifact.clone()],
        clang_command_lines(&f.t),
        Arc::new(ActionEnvironment::create(
            IndexMap::new(),
            Default::default(),
        )),
    ));

    f.collecting_analysis_environment
        .register_action(action.clone() as ActionRef);
    let inputs = [f.bitcode1_artifact.clone(), f.index1_artifact.clone()];
    assert_created_action(&mut f, &action, &[&inputs[0], &inputs[1]]);

    // Discover inputs, which should not add any inputs since bitcode1.imports is empty.
    action
        .discover_inputs(&f.context)
        .unwrap_or_else(|e| panic!("ActionExecutionException: {e}"));
    assert!(action.inputs_known());
    assert_artifacts_contain_exactly(
        &action.get_inputs().to_list(),
        &[&f.bitcode1_artifact, &f.index1_artifact],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LtoBackendActionTest.java:146 LtoBackendActionTest.testNonEmptyImports
#[test]
fn test_non_empty_imports() {
    let mut f = set_up();
    let configuration = ConfigurationSpawnActionConfiguration(f.t.get_target_configuration());
    let action = Arc::new(LtoBackendAction::create(
        null_action_owner(),
        Some(&configuration),
        stable_set(&[&f.bitcode2_artifact, &f.index2_artifact]),
        Some(f.all_bitcode_files.clone()),
        Some(f.imports2_artifact.clone()),
        vec![f.destination_artifact.clone()],
        clang_command_lines(&f.t),
        Arc::new(ActionEnvironment::create(
            IndexMap::new(),
            Default::default(),
        )),
    ));
    f.collecting_analysis_environment
        .register_action(action.clone() as ActionRef);
    let inputs = [f.bitcode2_artifact.clone(), f.index2_artifact.clone()];
    assert_created_action(&mut f, &action, &[&inputs[0], &inputs[1]]);

    // Discover inputs, which should add bitcode1.o which is listed in bitcode2.imports.
    action
        .discover_inputs(&f.context)
        .unwrap_or_else(|e| panic!("ActionExecutionException: {e}"));
    assert!(action.inputs_known());
    assert_artifacts_contain_exactly(
        &action.get_inputs().to_list(),
        &[
            &f.bitcode1_artifact,
            &f.bitcode2_artifact,
            &f.index2_artifact,
        ],
    );
}

/// `enum KeyAttributes`.
// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LtoBackendActionTest.java:177 LtoBackendActionTest.KeyAttributes
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum KeyAttributes {
    Executable,
    ImportsInfo,
    Input,
    FixedEnvironment,
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LtoBackendActionTest.java:185 LtoBackendActionTest.testComputeKey
#[test]
fn test_compute_key() {
    let mut f = set_up();
    let artifact_a = f.t.get_source_artifact("a");
    let artifact_b = f.t.get_source_artifact("b");
    let artifact_aimports = f.t.get_source_artifact("a.imports");
    let artifact_bimports = f.t.get_source_artifact("b.imports");
    let configuration = ConfigurationSpawnActionConfiguration(f.t.get_target_configuration());
    let action_key_context = f.t.get_action_key_context();
    let destination_artifact = f.destination_artifact.clone();
    let collecting_analysis_environment = &f.collecting_analysis_environment;

    action_tester::run_test(
        &[
            KeyAttributes::Executable,
            KeyAttributes::ImportsInfo,
            KeyAttributes::Input,
            KeyAttributes::FixedEnvironment,
        ],
        &mut |attributes_to_flip: &indexmap::IndexSet<KeyAttributes>| -> ActionRef {
            let executable = if attributes_to_flip.contains(&KeyAttributes::Executable) {
                artifact_a.get_exec_path().clone()
            } else {
                artifact_b.get_exec_path().clone()
            };

            let imports = if attributes_to_flip.contains(&KeyAttributes::ImportsInfo) {
                &artifact_aimports
            } else {
                &artifact_bimports
            };

            let input = if attributes_to_flip.contains(&KeyAttributes::Input) {
                &artifact_a
            } else {
                &artifact_b
            };

            let mut env = IndexMap::new();
            if attributes_to_flip.contains(&KeyAttributes::FixedEnvironment) {
                env.insert("foo".to_string(), "bar".to_string());
            }

            let mut command_lines = CommandLines::builder();
            command_lines.add_single_argument(executable.get_path_string());
            let action: ActionRef = Arc::new(LtoBackendAction::create(
                null_action_owner(),
                Some(&configuration),
                stable_set(&[imports, input]),
                Some(Arc::new(BitcodeFiles::new(stable_set(&[])))),
                Some(imports.clone()),
                vec![destination_artifact.clone()],
                command_lines.build(),
                Arc::new(ActionEnvironment::create(env, Default::default())),
            ));
            collecting_analysis_environment.register_action(action.clone());
            action
        },
        action_key_context,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/LtoBackendActionTest.java:238 LtoBackendActionTest.discoverInputs_missingInputErrorMessage
#[test]
fn discover_inputs_missing_input_error_message() {
    let mut f = set_up();
    blaze_vfs::file_system_utils::write_iso_latin1(
        &f.imports1_artifact.get_path(),
        &["file1.o", "file2.o", "file3.o"],
    )
    .unwrap_or_else(|e| panic!("IOException: {e}"));

    let index1_artifact = f.t.get_source_artifact("file2.o");
    let configuration = ConfigurationSpawnActionConfiguration(f.t.get_target_configuration());
    let action = LtoBackendAction::create(
        null_action_owner(),
        Some(&configuration),
        stable_set(&[&f.imports1_artifact, &index1_artifact]),
        Some(Arc::new(BitcodeFiles::new(stable_set(&[&index1_artifact])))),
        Some(f.imports1_artifact.clone()),
        vec![f.destination_artifact.clone()],
        clang_command_lines(&f.t),
        Arc::new(ActionEnvironment::create(
            IndexMap::new(),
            Default::default(),
        )),
    );

    let e = match action.discover_inputs(&f.context) {
        Err(e) => e,
        Ok(_) => panic!("expected ActionExecutionException"),
    };

    assert!(
        e.get_message().ends_with("(first 10): file1.o, file3.o"),
        "{}",
        e.get_message()
    );
}
