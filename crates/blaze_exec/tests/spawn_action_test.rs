//! Port of `src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java`.
//!
//! PORT: Java's test extends `BuildViewTestCase` for its artifacts, owner and target
//! configuration; the builder-level tests here make the same artifacts directly (as
//! `blaze_actions/tests/spawn_action_extra_action_info_test.rs`, which holds
//! `testExtraActionInfo` and `testExtraActionInfoEnvironmentVariables`) and a configuration with
//! the defaults of `targetConfig` (no shell environment, no `--modify_execution_info`, output
//! paths off). They live in blaze_exec because `getSpawnForTesting` and `Spawns` are here.

use std::any::Any;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use blaze_actions::actions::action_lookup::ActionLookupKey;
use blaze_actions::actions::command_line;
use blaze_actions::actions::path_mapper::OutputPathsMode;
use blaze_actions::actions::platform_info::empty_platform_info;
use blaze_actions::analysis::actions::custom_command_line::CustomCommandLine;
use blaze_actions::analysis::actions::spawn_action::{
    SpawnAction, SpawnActionBuilder, SpawnActionConfiguration,
};
use blaze_actions::{
    Action, ActionEnvironment, ActionKeyContext, ActionLookupKeyRef, ActionOwner, Artifact,
    ArtifactOwner, ArtifactRoot, BuildConfigurationEvent, CommandAction, RootType,
};
use blaze_cmdline::Label;
use blaze_collect::{NestedSetBuilder, Order};
use blaze_events::location::Location;
use blaze_exec::actions::execution_requirements::WorkerProtocolFormat;
use blaze_exec::actions::resource_set::ResourceSet;
use blaze_exec::actions::spawn::Spawn;
use blaze_exec::actions::spawns;
use blaze_exec::analysis::actions::spawn_action::get_spawn_for_testing;
use blaze_vfs::{DigestHashFunction, Path, PathFragment, Root, UnixFileSystem};
use indexmap::IndexMap;

// -------------------------------------------------------------------------------------------
// Fixture (BuildViewTestCase / ActionsTestUtil equivalents)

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

/// `nullOwnerWithTargetConfig()`.
fn null_owner_with_target_config() -> ActionOwner {
    ActionOwner::create_dummy(
        Some(Label::parse_canonical("//null/action:owner").unwrap()),
        Location::new("dummy-file", 0, 0),
        "dummy-kind",
        "k8-fastbuild",
        "dummy-configuration",
        None,
        false,
        None,
        Vec::new(),
        IndexMap::new(),
    )
}

/// `targetConfig` as `SpawnAction.Builder.build` reads it.
struct TargetConfig;

impl SpawnActionConfiguration for TargetConfig {
    fn get_action_environment(&self) -> Arc<ActionEnvironment> {
        Arc::new(ActionEnvironment::create_fixed(IndexMap::new()))
    }
    fn modified_execution_info(
        &self,
        execution_info: &IndexMap<String, String>,
        _mnemonic: &str,
    ) -> IndexMap<String, String> {
        execution_info.clone()
    }
    fn get_output_paths_mode(&self) -> OutputPathsMode {
        OutputPathsMode::OFF
    }
}

/// The test's file system (BuildViewTestCase's one `fileSystem`): artifacts compare their roots,
/// whose paths belong to a file system instance.
fn fs() -> blaze_vfs::file_system::FileSystemRef {
    static FS: std::sync::LazyLock<blaze_vfs::file_system::FileSystemRef> =
        std::sync::LazyLock::new(|| UnixFileSystem::create(DigestHashFunction::Sha256));
    FS.clone()
}

/// `getSourceArtifact(path)`.
fn get_source_artifact(path: &str) -> Artifact {
    let fs = fs();
    let root = ArtifactRoot::as_source_root(Root::from_path(Path::create(
        PathFragment::create("/workspace"),
        &fs,
    )));
    Artifact::new_source_artifact(root, PathFragment::create(path), ArtifactOwner::NullOwner)
}

/// `getBinArtifactWithNoOwner(path)`.
fn get_bin_artifact_with_no_owner(path: &str) -> Artifact {
    let fs = fs();
    let exec_root = Path::create(PathFragment::create("/execroot/_main"), &fs);
    let root = ArtifactRoot::as_derived_root(
        &exec_root,
        RootType::OUTPUT,
        &["bazel-out", "k8-fastbuild", "bin"],
    );
    let exec_path = root.get_exec_path().get_relative_str(path);
    Artifact::create_derived_artifact(root, exec_path, ActionLookupKeyRef::new(NullArtifactOwner))
}

fn welcome_artifact() -> Artifact {
    get_source_artifact("pkg/welcome.txt")
}

fn jar_artifact() -> Artifact {
    get_source_artifact("pkg/exe.jar")
}

fn destination_artifact() -> Artifact {
    get_bin_artifact_with_no_owner("dir/destination.txt")
}

fn builder() -> SpawnActionBuilder {
    SpawnActionBuilder::new()
}

fn build(builder: &SpawnActionBuilder) -> SpawnAction {
    builder.build(null_owner_with_target_config(), &TargetConfig)
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:85 SpawnActionTest.createCopyFromWelcomeToDestination
fn create_copy_from_welcome_to_destination(environment_variables: &[(&str, &str)]) -> SpawnAction {
    let cp = PathFragment::create("/bin/cp");
    let arguments = vec![
        welcome_artifact().get_exec_path_string().to_owned(),
        destination_artifact().get_exec_path_string().to_owned(),
    ];
    let mut execution_info = IndexMap::new();
    execution_info.insert("local".to_owned(), String::new());
    let env: IndexMap<String, String> = environment_variables
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    let mut b = builder();
    b.add_input(welcome_artifact())
        .add_output(destination_artifact())
        .set_execution_info(execution_info)
        .set_executable_path(&cp)
        .set_progress_message("hi, mom!")
        .set_mnemonic("Dummy")
        .set_environment(env)
        .add_command_line(command_line::of(arguments));
    build(&b)
}

// -------------------------------------------------------------------------------------------
// Tests

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:108 SpawnActionTest.testWelcomeArtifactIsInput
#[test]
fn test_welcome_artifact_is_input() {
    let copy_from_welcome_to_destination = create_copy_from_welcome_to_destination(&[]);
    let inputs = copy_from_welcome_to_destination.get_inputs().to_list();
    assert_eq!(*inputs, vec![welcome_artifact()]);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:116 SpawnActionTest.testDestinationArtifactIsOutput
#[test]
fn test_destination_artifact_is_output() {
    let copy_from_welcome_to_destination = create_copy_from_welcome_to_destination(&[]);
    let outputs = copy_from_welcome_to_destination.get_outputs();
    assert_eq!(outputs, vec![destination_artifact()]);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:124 SpawnActionTest.testExecutionInfoCopied
#[test]
fn test_execution_info_copied() {
    let copy_from_welcome_to_destination = create_copy_from_welcome_to_destination(&[]);
    let execution_info = copy_from_welcome_to_destination.get_execution_info();
    let mut expected = IndexMap::new();
    expected.insert("local".to_owned(), String::new());
    assert_eq!(execution_info, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:132 SpawnActionTest.testExecutionInfo_fromExecutionPlatform
#[test]
fn test_execution_info_from_execution_platform() {
    let mut exec_properties = IndexMap::new();
    exec_properties.insert("prop1".to_owned(), "foo".to_owned());
    exec_properties.insert("prop2".to_owned(), "bar".to_owned());
    let action_owner = ActionOwner::create_dummy(
        Some(Label::parse_canonical("//target").unwrap()),
        Location::new("dummy-file", 0, 0),
        /* target_kind= */ "dummy-kind",
        /* build_configuration_mnemonic= */ "dummy-configuration-mnemonic",
        /* configuration_checksum= */ "dummy-configuration",
        // `new BuildConfigurationEvent(BuildEventId.getDefaultInstance(),
        // BuildEvent.getDefaultInstance())`.
        Some(BuildConfigurationEvent {
            event_id: String::new(),
            configuration: Default::default(),
        }),
        /* is_tool_configuration= */ false,
        /* execution_platform= */ Some(empty_platform_info()),
        Vec::new(),
        exec_properties,
    );

    // Overwrite the value from ActionOwner's exec properties.
    let mut execution_info = IndexMap::new();
    execution_info.insert("prop2".to_owned(), "quux".to_owned());
    let mut b = builder();
    b.add_input(welcome_artifact())
        .add_output(destination_artifact())
        .set_execution_info(execution_info)
        .set_executable_path(&PathFragment::create("/bin/xxx"))
        .set_progress_message("hi, mom!")
        .set_mnemonic("Dummy");
    let action = b.build(action_owner, &TargetConfig);

    let result = action.get_execution_info();
    assert_eq!(result.get("prop1").map(String::as_str), Some("foo"));
    assert_eq!(result.get("prop2").map(String::as_str), Some("quux"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:170 SpawnActionTest.testBuilder
#[test]
fn test_builder() {
    let input = get_source_artifact("input");
    let output = get_bin_artifact_with_no_owner("output");
    let mut b = builder();
    b.add_input(input.clone())
        .add_output(output.clone())
        .set_executable_path(&PathFragment::create("/bin/xxx"))
        .set_progress_message("Test");
    let action = build(&b);
    assert_eq!(
        action.get_owner().get_label(),
        Some(&Label::parse_canonical("//null/action:owner").unwrap())
    );
    assert_eq!(*action.get_inputs().to_list(), vec![input]);
    assert_eq!(action.get_outputs(), vec![output]);
    // AbstractAction.DEFAULT_RESOURCE_SET = ResourceSet.createWithRamCpu(250, 1).
    assert_eq!(
        get_spawn_for_testing(&action)
            .unwrap()
            .get_local_resources()
            .unwrap(),
        ResourceSet::create_with_ram_cpu(250.0, 1.0)
    );
    assert_eq!(action.get_arguments().unwrap(), strings(&["/bin/xxx"]));
    assert_eq!(action.get_progress_message(None).as_deref(), Some("Test"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:192 SpawnActionTest.testBuilderWithExecutable
#[test]
fn test_builder_with_executable() {
    let mut b = builder();
    b.set_executable(welcome_artifact())
        .add_output(destination_artifact());
    let action = build(&b);
    assert_eq!(
        action.get_arguments().unwrap(),
        vec![
            welcome_artifact()
                .get_exec_path()
                .get_path_string()
                .to_owned()
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:204 SpawnActionTest.testBuilderWithExecutableInRootPackage
#[test]
fn test_builder_with_executable_in_root_package() {
    let tool = get_source_artifact("tool.bin");
    let mut b = builder();
    b.set_executable(tool).add_output(destination_artifact());
    let action = build(&b);
    let arguments = action.get_arguments().unwrap();
    assert_eq!(arguments.len(), 1);
    // matches("\\.[/\\\\]tool.bin")
    assert!(
        arguments[0] == "./tool.bin" || arguments[0] == ".\\tool.bin",
        "{arguments:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:217 SpawnActionTest.testBuilderWithJarExecutable
#[test]
fn test_builder_with_jar_executable() {
    let mut b = builder();
    b.add_output(destination_artifact()).set_jar_executable(
        PathFragment::create("/bin/java"),
        jar_artifact(),
        NestedSetBuilder::create(Order::STABLE_ORDER, ["-jvmarg".to_owned()]),
    );
    let action = build(&b);
    assert_eq!(
        action.get_arguments().unwrap(),
        strings(&["/bin/java", "-jvmarg", "-jar", "pkg/exe.jar"])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:233 SpawnActionTest.testBuilderWithJarExecutableAndParameterFile2
#[test]
#[ignore = "ported there: tests/analysis_actions_execute_test.rs spawn_action_test::test_builder_with_jar_executable_and_parameter_file2 (SpawnActionTest.java:233, with the --min_param_file_size=0 owner)"]
fn test_builder_with_jar_executable_and_parameter_file2() {}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:280 SpawnActionTest.testBuilderWithExtraExecutableArguments
#[test]
fn test_builder_with_extra_executable_arguments() {
    let mut command = CustomCommandLine::builder();
    command.add("arg1");
    let mut b = builder();
    b.add_output(destination_artifact())
        .set_jar_executable(
            PathFragment::create("/bin/java"),
            jar_artifact(),
            NestedSetBuilder::create(Order::STABLE_ORDER, ["-jvmarg".to_owned()]),
        )
        .add_executable_arguments(&["execArg1", "execArg2"])
        .add_command_line(Arc::new(command.build()));
    let action = build(&b);
    let mut arguments = action.get_arguments().unwrap();
    // containsExactly (any order).
    arguments.sort();
    let mut expected = strings(&[
        "/bin/java",
        "-jvmarg",
        "-jar",
        "pkg/exe.jar",
        "execArg1",
        "execArg2",
        "arg1",
    ]);
    expected.sort();
    assert_eq!(arguments, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:298 SpawnActionTest.testBuilderWithNoExecutableCommand_buildsActionWithCorrectArgs
#[test]
fn test_builder_with_no_executable_command_builds_action_with_correct_args() {
    let mut b = builder();
    b.add_output(get_bin_artifact_with_no_owner("output"))
        .add_command_line(command_line::of(strings(&["arg1", "arg2"])))
        .add_command_line(command_line::of(strings(&["arg3"])));
    let action = build(&b);
    assert_eq!(
        action.get_arguments().unwrap(),
        strings(&["arg1", "arg2", "arg3"])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:310 SpawnActionTest.testMultipleCommandLines
#[test]
fn test_multiple_command_lines() {
    let input = get_source_artifact("input");
    let output = get_bin_artifact_with_no_owner("output");
    let mut b = builder();
    b.add_input(input)
        .add_output(output)
        .set_executable_path(&PathFragment::create("/bin/xxx"))
        .add_command_line(command_line::of(strings(&["arg1"])))
        .add_command_line(command_line::of(strings(&["arg2"])));
    let action = build(&b);
    assert_eq!(
        action.get_arguments().unwrap(),
        strings(&["/bin/xxx", "arg1", "arg2"])
    );
}

/// `Actions.canBeShared`.
fn can_be_shared(ctx: &ActionKeyContext, a: &dyn Action, b: &dyn Action) -> bool {
    if !(a.get_mnemonic() == b.get_mnemonic()
        && a.get_key(ctx, None).unwrap() == b.get_key(ctx, None).unwrap())
    {
        return false;
    }
    // Java: com/google/devtools/build/lib/actions/Actions.java:145 Actions.artifactsEqualWithoutOwner
    fn equal_without_owner(x: &[Artifact], y: &[Artifact]) -> bool {
        x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.equals_without_owner(q))
    }
    if a.is_shareable() && b.is_shareable() {
        return equal_without_owner(
            &a.get_mandatory_inputs().to_list()[..],
            &b.get_mandatory_inputs().to_list()[..],
        ) && equal_without_owner(&a.get_outputs()[..], &b.get_outputs()[..]);
    }
    if a.is_shareable() || b.is_shareable() {
        return false;
    }
    *a.get_mandatory_inputs().to_list() == *b.get_mandatory_inputs().to_list()
        && a.get_outputs() == b.get_outputs()
}

/// `ActionTester.runTest(attributeClass, factory, actionKeyContext)` for `attribute_count`
/// attributes; the factory gets the flipped attributes as a bit set.
fn action_tester_run_test(
    attribute_count: usize,
    factory: impl Fn(&[bool]) -> Box<dyn Action>,
    ctx: &ActionKeyContext,
) {
    let flags =
        |seed: usize| -> Vec<bool> { (0..attribute_count).map(|i| seed & (1 << i) != 0).collect() };
    let count = 1usize << attribute_count;
    let mut actions = Vec::new();
    for i in 0..count {
        let action = factory(&flags(i));
        // Check that creating the same action twice results in equal actions.
        assert!(can_be_shared(ctx, &*action, &*factory(&flags(i))));
        actions.push(action);
    }
    // Check that the count is correct.
    assert!(can_be_shared(ctx, &*actions[0], &*factory(&flags(count))));
    for i in 0..actions.len() {
        for j in i + 1..actions.len() {
            assert!(
                !can_be_shared(ctx, &*actions[i], &*actions[j]),
                "{} and {}",
                i,
                j
            );
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:378 SpawnActionTest.testComputeKey
#[test]
fn test_compute_key() {
    // enum KeyAttributes { EXECUTABLE_PATH, EXECUTABLE, MNEMONIC, ENVIRONMENT }
    const EXECUTABLE_PATH: usize = 0;
    const EXECUTABLE: usize = 1;
    const MNEMONIC: usize = 2;
    const ENVIRONMENT: usize = 3;
    let artifact_a = get_source_artifact("a");
    let artifact_b = get_source_artifact("b");
    let action_key_context = ActionKeyContext::new();
    action_tester_run_test(
        4,
        |attributes_to_flip| {
            let mut builder = builder();
            builder.add_output(destination_artifact());

            let executable = if attributes_to_flip[EXECUTABLE_PATH] {
                artifact_a.get_exec_path().clone()
            } else {
                artifact_b.get_exec_path().clone()
            };
            if attributes_to_flip[EXECUTABLE] {
                builder.set_executable_path(&executable);
            } else {
                builder.set_jar_executable(
                    executable,
                    jar_artifact(),
                    NestedSetBuilder::empty_set(Order::STABLE_ORDER),
                );
            }

            builder.set_mnemonic(if attributes_to_flip[MNEMONIC] {
                "a"
            } else {
                "b"
            });

            let mut env = IndexMap::new();
            if attributes_to_flip[ENVIRONMENT] {
                env.insert("foo".to_owned(), "bar".to_owned());
            }
            builder.set_environment(env);

            Box::new(build(&builder))
        },
        &action_key_context,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:418 SpawnActionTest.testMnemonicMustNotContainSpaces
#[test]
fn test_mnemonic_must_not_contain_spaces() {
    for mnemonic in ["contains space", "contains\nnewline", "contains/slash"] {
        let result = std::panic::catch_unwind(|| {
            builder().set_mnemonic(mnemonic);
        });
        // assertThrows(IllegalArgumentException.class, ...)
        let message = result
            .expect_err("IllegalArgumentException")
            .downcast::<String>()
            .map(|m| *m)
            .unwrap_or_default();
        assert!(message.contains("IllegalArgumentException"), "{message}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:426 SpawnActionTest.testProgressMessagePlaceholders
#[test]
fn test_progress_message_placeholders() {
    let mut b = builder();
    b.add_input(get_source_artifact("some/input"))
        .add_output(get_bin_artifact_with_no_owner("some/output"))
        .set_executable_path(&PathFragment::create("/bin/xxx"))
        .set_progress_message("Progress for %{label}: %{input} -> %{output}");
    let action = build(&b);
    assert_eq!(
        action.get_progress_message(None).as_deref(),
        Some("Progress for //null/action:owner: some/input -> some/output")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:443 SpawnActionTest.testGetExtraActionInfoOnAspects
// Java: SpawnActionTest.testGetExtraActionInfoOnAspects runs in blaze_sky_top/src/tests/spawn_action_test.rs

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:498 SpawnActionTest.createWorkerSupportSpawn
fn create_worker_support_spawn(execution_info_variables: &[(&str, &str)]) -> SpawnAction {
    let input = get_source_artifact("input");
    let output = get_bin_artifact_with_no_owner("output");
    let mut b = builder();
    b.add_input(input)
        .add_output(output)
        .set_mnemonic("ActionToolMnemonic")
        .set_execution_info(
            execution_info_variables
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        )
        .set_executable_path(&PathFragment::create("/bin/xxx"));
    build(&b)
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:512 SpawnActionTest.testWorkerSupport
#[test]
fn test_worker_support() {
    let worker_support_spawn = create_worker_support_spawn(&[("supports-workers", "1")]);
    assert!(spawns::supports_workers(
        &get_spawn_for_testing(&worker_support_spawn).unwrap()
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:519 SpawnActionTest.testMultiplexWorkerSupport
#[test]
fn test_multiplex_worker_support() {
    let multiplex_worker_support_spawn =
        create_worker_support_spawn(&[("supports-multiplex-workers", "1")]);
    assert!(spawns::supports_multiplex_workers(
        &get_spawn_for_testing(&multiplex_worker_support_spawn).unwrap()
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:527 SpawnActionTest.testWorkerProtocolFormat_defaultIsProto
#[test]
fn test_worker_protocol_format_default_is_proto() {
    let spawn = create_worker_support_spawn(&[("supports-workers", "1")]);
    assert_eq!(
        spawns::get_worker_protocol_format(&get_spawn_for_testing(&spawn).unwrap()),
        Ok(WorkerProtocolFormat::Proto)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:534 SpawnActionTest.testWorkerProtocolFormat_explicitProto
#[test]
fn test_worker_protocol_format_explicit_proto() {
    let spawn = create_worker_support_spawn(&[
        ("supports-workers", "1"),
        ("requires-worker-protocol", "proto"),
    ]);
    assert_eq!(
        spawns::get_worker_protocol_format(&get_spawn_for_testing(&spawn).unwrap()),
        Ok(WorkerProtocolFormat::Proto)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:543 SpawnActionTest.testWorkerProtocolFormat_explicitJson
#[test]
fn test_worker_protocol_format_explicit_json() {
    let spawn = create_worker_support_spawn(&[
        ("supports-workers", "1"),
        ("requires-worker-protocol", "json"),
    ]);
    assert_eq!(
        spawns::get_worker_protocol_format(&get_spawn_for_testing(&spawn).unwrap()),
        Ok(WorkerProtocolFormat::Json)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:552 SpawnActionTest.testWorkerMnemonicDefault
#[test]
fn test_worker_mnemonic_default() {
    let default_mnemonic_spawn = create_worker_support_spawn(&[]);
    assert_eq!(
        spawns::get_worker_key_mnemonic(&get_spawn_for_testing(&default_mnemonic_spawn).unwrap()),
        "ActionToolMnemonic"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTest.java:559 SpawnActionTest.testWorkerMnemonicOverride
#[test]
fn test_worker_mnemonic_override() {
    let custom_mnemonic_spawn =
        create_worker_support_spawn(&[("worker-key-mnemonic", "ToolPoolMnemonic")]);
    assert_eq!(
        spawns::get_worker_key_mnemonic(&get_spawn_for_testing(&custom_mnemonic_spawn).unwrap()),
        "ToolPoolMnemonic"
    );
}
