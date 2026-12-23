//! Ports of
//! `src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java`.
//!
//! The class under test lives in blaze_analysis; the test is here because the parts of
//! `ActionsTestUtil` it reads (`NULL_ARTIFACT_OWNER`, `NULL_ACTION_OWNER`) are in this crate's
//! test support and `NULL_TEMPLATE_EXPANSION_ARTIFACT_OWNER` is a key of blaze_sky_exec.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use blaze_actions::actions::action_lookup::ActionLookupData;
use blaze_actions::analysis::actions::custom_command_line::CustomCommandLine;
use blaze_actions::analysis::actions::spawn_action::SpawnAction;
use blaze_actions::{
    Action, ActionKeyContext, ActionLookupKeyRef, ActionRef, Artifact, ArtifactRoot, CommandAction,
    RootType, SpecialArtifactType,
};
use blaze_analysis::actions::spawn_action_template::{
    OutputPathMapper, SpawnActionTemplate, SpawnActionTemplateBuilder,
};
use blaze_events::NullEventHandler;
use blaze_exec::actions::ActionTemplate;
use blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionValue;
use blaze_vfs::{DigestHashFunction, FileSystemRef, InMemoryFileSystem, Path, PathFragment};
use indexmap::IndexMap;

use crate::testing::actions_test_util::{NullArtifactOwner, null_action_owner};

/// `ActionsTestUtil.NULL_ARTIFACT_OWNER` as an action lookup key.
fn null_artifact_owner_key() -> ActionLookupKeyRef {
    ActionLookupKeyRef::new(NullArtifactOwner)
}

/// `ActionsTestUtil.NULL_ACTION_LOOKUP_DATA`.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:437 ActionsTestUtil.NULL_ACTION_LOOKUP_DATA
fn null_action_lookup_data() -> ActionLookupData {
    ActionLookupData::create(null_artifact_owner_key(), 0)
}

/// `ActionsTestUtil.NULL_TEMPLATE_EXPANSION_ARTIFACT_OWNER`.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:408 ActionsTestUtil.NULL_TEMPLATE_EXPANSION_ARTIFACT_OWNER
fn null_template_expansion_artifact_owner() -> ActionLookupKeyRef {
    ActionLookupKeyRef::new(ActionTemplateExpansionValue::key(
        null_artifact_owner_key(),
        /* action_index= */ 0,
    ))
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:45 SpawnActionTemplateTest.IDENTITY_MAPPER
fn identity_mapper() -> OutputPathMapper {
    Arc::new(|input_tree_file_artifact: &Artifact| {
        input_tree_file_artifact
            .get_parent_relative_path()
            .expect("a TreeFileArtifact")
    })
}

struct Fixture {
    root: ArtifactRoot,
}

impl Fixture {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:55 SpawnActionTemplateTest.setRootDir
    fn new() -> Fixture {
        // PORT: Java's `ActionTemplateExpansionValue.key` is a static call; here the key factory
        // `SpawnActionTemplate.computeKey` uses is installed when a SkyframeExecutor is created,
        // and this test creates none, so it installs it itself.
        blaze_sky_exec::install_action_template_expansion_key_factory();
        let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        let exec_root = Path::create(PathFragment::create("/"), &fs);
        let root = ArtifactRoot::as_derived_root(&exec_root, RootType::OUTPUT, &["root"]);
        Fixture { root }
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:363 SpawnActionTemplateTest.builder
    fn builder(
        &self,
        input_tree_artifact: &Artifact,
        output_tree_artifact: &Artifact,
    ) -> SpawnActionTemplateBuilder {
        SpawnActionTemplateBuilder::new(input_tree_artifact.clone(), output_tree_artifact.clone())
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:368 SpawnActionTemplateTest.createSimpleSpawnActionTemplate
    fn create_simple_spawn_action_template(&self) -> SpawnActionTemplate {
        let input_tree_artifact = self.create_input_tree_artifact();
        let output_tree_artifact = self.create_output_tree_artifact();

        self.builder(&input_tree_artifact, &output_tree_artifact)
            .set_execution_info(map(&[("local", "")]))
            .set_environment(map(&[("env", "value")]))
            .set_executable_path(PathFragment::create("/bin/cp"))
            .set_command_line_template(create_simple_command_line_template(
                &input_tree_artifact,
                &output_tree_artifact,
            ))
            .set_output_path_mapper(identity_mapper())
            .set_mnemonics("ActionTemplate", "ExpandedAction")
            .build(null_action_owner())
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:383 SpawnActionTemplateTest.createInputTreeArtifact
    fn create_input_tree_artifact(&self) -> Artifact {
        self.create_tree_artifact("my/inputTree")
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:387 SpawnActionTemplateTest.createOutputTreeArtifact
    fn create_output_tree_artifact(&self) -> Artifact {
        self.create_tree_artifact("my/outputTree")
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:391 SpawnActionTemplateTest.createTreeArtifact
    fn create_tree_artifact(&self, root_relative_path: &str) -> Artifact {
        let relpath = PathFragment::create(root_relative_path);
        let result = Artifact::create_special_artifact(
            self.root.clone(),
            self.root.get_exec_path().get_relative(&relpath),
            null_artifact_owner_key(),
            SpecialArtifactType::TREE,
        );
        result.set_generating_action_key(null_action_lookup_data());
        result
    }

    /// `ActionsTestUtil.createArtifact(root, rootRelativePath)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:403 SpawnActionTemplateTest.createDerivedArtifact
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:264 ActionsTestUtil.createArtifact
    fn create_derived_artifact(&self, root_relative_path: &str) -> Artifact {
        let exec_path = self
            .root
            .get_exec_path()
            .get_relative(&PathFragment::create(root_relative_path));
        Artifact::create_derived_artifact(self.root.clone(), exec_path, null_artifact_owner_key())
    }
}

fn map(entries: &[(&str, &str)]) -> IndexMap<String, String> {
    entries
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:407 SpawnActionTemplateTest.createSimpleCommandLineTemplate
fn create_simple_command_line_template(
    input_tree_artifact: &Artifact,
    output_tree_artifact: &Artifact,
) -> CustomCommandLine {
    CustomCommandLine::builder()
        .add_placeholder_tree_artifact_exec_path(input_tree_artifact.clone())
        .add_placeholder_tree_artifact_exec_path(output_tree_artifact.clone())
        .build()
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:415 SpawnActionTemplateTest.createInputTreeFileArtifacts
fn create_input_tree_file_artifacts(input_tree_artifact: &Artifact) -> Vec<Artifact> {
    vec![
        Artifact::create_tree_output_str(input_tree_artifact, "children/child0"),
        Artifact::create_tree_output_str(input_tree_artifact, "children/child1"),
        Artifact::create_tree_output_str(input_tree_artifact, "children/child2"),
    ]
}

fn generate(template: &SpawnActionTemplate, inputs: Vec<Artifact>) -> Vec<ActionRef> {
    template
        .generate_actions_for_input_artifacts(
            inputs,
            null_template_expansion_artifact_owner(),
            NullEventHandler::INSTANCE,
        )
        .unwrap_or_else(|e| panic!("ActionExecutionException: {e:?}"))
}

fn as_spawn_action(action: &ActionRef) -> &SpawnAction {
    action
        .as_any()
        .downcast_ref::<SpawnAction>()
        .expect("an expanded SpawnAction")
}

fn assert_contains_at_least(actual: &[Artifact], expected: &[&Artifact]) {
    for e in expected {
        assert!(actual.contains(e), "{actual:?} does not contain {e:?}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:62 SpawnActionTemplateTest.testInputAndOutputTreeArtifacts
#[test]
fn test_input_and_output_tree_artifacts() {
    let f = Fixture::new();
    let action_template = f.create_simple_spawn_action_template();
    assert_eq!(
        *action_template.get_inputs().to_list(),
        vec![f.create_input_tree_artifact()]
    );
    assert_eq!(
        action_template.get_outputs(),
        vec![f.create_output_tree_artifact()]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:69 SpawnActionTemplateTest.testCommonToolsAndInputs
#[test]
fn test_common_tools_and_inputs() {
    let f = Fixture::new();
    let input_tree_artifact = f.create_input_tree_artifact();
    let output_tree_artifact = f.create_output_tree_artifact();
    let common_input = f.create_derived_artifact("common/input");
    let common_tool = f.create_derived_artifact("common/tool");
    let executable = f.create_derived_artifact("bin/cp");

    let action_template = f
        .builder(&input_tree_artifact, &output_tree_artifact)
        .set_execution_info(map(&[("local", "")]))
        .set_executable(executable.clone())
        .set_command_line_template(create_simple_command_line_template(
            &input_tree_artifact,
            &output_tree_artifact,
        ))
        .set_output_path_mapper(identity_mapper())
        .set_mnemonics("ActionTemplate", "ExpandedAction")
        .add_common_tools([common_tool.clone()])
        .add_common_inputs([common_input.clone()])
        .build(null_action_owner());

    assert_contains_at_least(
        &action_template.get_tools().to_list(),
        &[&common_tool, &executable],
    );
    assert_contains_at_least(
        &action_template.get_inputs().to_list(),
        &[&common_input, &common_tool, &executable],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:94 SpawnActionTemplateTest.testBuilder_outputPathMapperRequired
#[test]
#[should_panic(expected = "NullPointerException")]
fn test_builder_output_path_mapper_required() {
    let f = Fixture::new();
    let input_tree_artifact = f.create_input_tree_artifact();
    let output_tree_artifact = f.create_output_tree_artifact();
    let mut builder = f.builder(&input_tree_artifact, &output_tree_artifact);
    builder
        .set_execution_info(map(&[("local", "")]))
        .set_executable_path(PathFragment::create("/bin/cp"))
        .set_command_line_template(create_simple_command_line_template(
            &input_tree_artifact,
            &output_tree_artifact,
        ))
        .set_mnemonics("ActionTemplate", "ExpandedAction");

    builder.build(null_action_owner());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:109 SpawnActionTemplateTest.testBuilder_executableRequired
#[test]
#[should_panic(expected = "NullPointerException")]
fn test_builder_executable_required() {
    let f = Fixture::new();
    let input_tree_artifact = f.create_input_tree_artifact();
    let output_tree_artifact = f.create_output_tree_artifact();
    let mut builder = f.builder(&input_tree_artifact, &output_tree_artifact);
    builder
        .set_execution_info(map(&[("local", "")]))
        .set_output_path_mapper(identity_mapper())
        .set_command_line_template(create_simple_command_line_template(
            &input_tree_artifact,
            &output_tree_artifact,
        ))
        .set_mnemonics("ActionTemplate", "ExpandedAction");

    builder.build(null_action_owner());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:124 SpawnActionTemplateTest.testBuilder_commandlineTemplateRequired
#[test]
#[should_panic(expected = "NullPointerException")]
fn test_builder_commandline_template_required() {
    let f = Fixture::new();
    let input_tree_artifact = f.create_input_tree_artifact();
    let output_tree_artifact = f.create_output_tree_artifact();
    let mut builder = f.builder(&input_tree_artifact, &output_tree_artifact);
    builder
        .set_execution_info(map(&[("local", "")]))
        .set_output_path_mapper(identity_mapper())
        .set_executable_path(PathFragment::create("/bin/cp"))
        .set_mnemonics("ActionTemplate", "ExpandedAction");

    builder.build(null_action_owner());
}

fn build_for_key(
    f: &Fixture,
    input_tree_artifact: &Artifact,
    output_tree_artifact: &Artifact,
    executable: &Artifact,
    expanded_mnemonic: &str,
) -> SpawnActionTemplate {
    f.builder(input_tree_artifact, output_tree_artifact)
        .set_executable(executable.clone())
        .set_command_line_template(create_simple_command_line_template(
            input_tree_artifact,
            output_tree_artifact,
        ))
        .set_output_path_mapper(identity_mapper())
        .set_mnemonics("ActionTemplate", expanded_mnemonic)
        .build(null_action_owner())
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:138 SpawnActionTemplateTest.getKey_same
#[test]
fn get_key_same() {
    let f = Fixture::new();
    let key_context = ActionKeyContext::new();
    let input_tree_artifact = f.create_input_tree_artifact();
    let output_tree_artifact = f.create_output_tree_artifact();
    let executable = f.create_derived_artifact("bin/cp");

    // Use two different builders because the same builder would share the underlying
    // SpawnActionBuilder.
    let action_template = build_for_key(
        &f,
        &input_tree_artifact,
        &output_tree_artifact,
        &executable,
        "ExpandedAction",
    );
    let action_template2 = build_for_key(
        &f,
        &input_tree_artifact,
        &output_tree_artifact,
        &executable,
        "ExpandedAction",
    );
    assert_eq!(
        action_template2
            .get_key(&key_context, /* input_metadata_provider= */ None)
            .unwrap(),
        action_template
            .get_key(&key_context, /* input_metadata_provider= */ None)
            .unwrap()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:167 SpawnActionTemplateTest.getKey_differs
#[test]
fn get_key_differs() {
    let f = Fixture::new();
    let key_context = ActionKeyContext::new();
    let input_tree_artifact = f.create_input_tree_artifact();
    let output_tree_artifact = f.create_output_tree_artifact();
    let executable = f.create_derived_artifact("bin/cp");

    // Use two different builders because the same builder would share the underlying
    // SpawnActionBuilder.
    let action_template = build_for_key(
        &f,
        &input_tree_artifact,
        &output_tree_artifact,
        &executable,
        "ExpandedAction",
    );
    let action_template2 = build_for_key(
        &f,
        &input_tree_artifact,
        &output_tree_artifact,
        &executable,
        "ExpandedAction2",
    );
    assert_ne!(
        action_template2
            .get_key(&key_context, /* input_metadata_provider= */ None)
            .unwrap(),
        action_template
            .get_key(&key_context, /* input_metadata_provider= */ None)
            .unwrap()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:196 SpawnActionTemplateTest.testExpandedAction_inputAndOutputTreeFileArtifacts
#[test]
fn test_expanded_action_input_and_output_tree_file_artifacts() {
    let f = Fixture::new();
    let action_template = f.create_simple_spawn_action_template();
    let input_tree_artifact = f.create_input_tree_artifact();
    let output_tree_artifact = f.create_output_tree_artifact();

    let input_tree_file_artifacts = create_input_tree_file_artifacts(&input_tree_artifact);

    let expanded_actions = generate(&action_template, input_tree_file_artifacts);

    assert_eq!(expanded_actions.len(), 3);

    for (i, action) in expanded_actions.iter().enumerate() {
        let base_name = format!("child{i}");
        assert_eq!(
            *action.get_inputs().to_list(),
            vec![Artifact::create_tree_output_str(
                &input_tree_artifact,
                &format!("children/{base_name}")
            )]
        );
        assert_eq!(
            action.get_outputs(),
            vec![Artifact::create_template_expansion_output(
                &output_tree_artifact,
                PathFragment::create(&format!("children/{base_name}")),
                null_template_expansion_artifact_owner(),
            )]
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:227 SpawnActionTemplateTest.testExpandedAction_commonToolsAndInputs
#[test]
fn test_expanded_action_common_tools_and_inputs() {
    let f = Fixture::new();
    let input_tree_artifact = f.create_input_tree_artifact();
    let output_tree_artifact = f.create_output_tree_artifact();
    let common_input = f.create_derived_artifact("common/input");
    let common_tool = f.create_derived_artifact("common/tool");
    let executable = f.create_derived_artifact("bin/cp");

    let action_template = f
        .builder(&input_tree_artifact, &output_tree_artifact)
        .set_execution_info(map(&[("local", "")]))
        .set_executable(executable.clone())
        .set_command_line_template(create_simple_command_line_template(
            &input_tree_artifact,
            &output_tree_artifact,
        ))
        .set_output_path_mapper(identity_mapper())
        .set_mnemonics("ActionTemplate", "ExpandedAction")
        .add_common_tools([common_tool.clone()])
        .add_common_inputs([common_input.clone()])
        .build(null_action_owner());

    let input_tree_file_artifacts = create_input_tree_file_artifacts(&input_tree_artifact);
    let expanded_actions = generate(&action_template, input_tree_file_artifacts);

    for action in &expanded_actions {
        assert_contains_at_least(
            &action.get_inputs().to_list(),
            &[&common_input, &common_tool, &executable],
        );
        assert_contains_at_least(&action.get_tools().to_list(), &[&common_tool, &executable]);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:263 SpawnActionTemplateTest.testExpandedAction_arguments
#[test]
fn test_expanded_action_arguments() {
    let f = Fixture::new();
    let action_template = f.create_simple_spawn_action_template();
    let input_tree_artifact = f.create_input_tree_artifact();
    let output_tree_artifact = f.create_output_tree_artifact();

    let input_tree_file_artifacts = create_input_tree_file_artifacts(&input_tree_artifact);

    let expanded_actions = generate(&action_template, input_tree_file_artifacts);

    assert_eq!(expanded_actions.len(), 3);

    for (i, action) in expanded_actions.iter().enumerate() {
        let base_name = format!("child{i}");
        assert_eq!(
            as_spawn_action(action).get_arguments().unwrap(),
            vec![
                "/bin/cp".to_owned(),
                format!(
                    "{}/children/{base_name}",
                    input_tree_artifact.get_exec_path_string()
                ),
                format!(
                    "{}/children/{base_name}",
                    output_tree_artifact.get_exec_path_string()
                ),
            ]
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:291 SpawnActionTemplateTest.testExpandedAction_executionInfoAndEnvironment
#[test]
fn test_expanded_action_execution_info_and_environment() {
    let f = Fixture::new();
    let action_template = f.create_simple_spawn_action_template();
    let input_tree_artifact = f.create_input_tree_artifact();
    let input_tree_file_artifacts = create_input_tree_file_artifacts(&input_tree_artifact);

    let expanded_actions = generate(&action_template, input_tree_file_artifacts);

    assert_eq!(expanded_actions.len(), 3);

    for action in &expanded_actions {
        assert_eq!(
            as_spawn_action(action).get_incomplete_environment_for_testing(),
            map(&[("env", "value")])
        );
        assert_eq!(action.get_execution_info(), map(&[("local", "")]));
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/actions/SpawnActionTemplateTest.java:313 SpawnActionTemplateTest.testExpandedAction_illegalOutputPath
#[test]
fn test_expanded_action_illegal_output_path() {
    let f = Fixture::new();
    let input_tree_artifact = f.create_input_tree_artifact();
    let output_tree_artifact = f.create_output_tree_artifact();
    let input_tree_file_artifacts = create_input_tree_file_artifacts(&input_tree_artifact);

    let mut builder = f.builder(&input_tree_artifact, &output_tree_artifact);
    builder
        .set_executable_path(PathFragment::create("/bin/cp"))
        .set_command_line_template(create_simple_command_line_template(
            &input_tree_artifact,
            &output_tree_artifact,
        ));

    let mapper: OutputPathMapper = Arc::new(|input_tree_file_artifact: &Artifact| {
        PathFragment::create(&format!(
            "//absolute/{}",
            input_tree_file_artifact
                .get_parent_relative_path()
                .expect("a TreeFileArtifact")
        ))
    });

    let action_template = builder
        .set_output_path_mapper(mapper)
        .build(null_action_owner());

    let panic = catch_unwind(AssertUnwindSafe(|| {
        generate(&action_template, input_tree_file_artifacts.clone())
    }))
    .expect_err("Absolute output paths not allowed, expected IllegalArgumentException");
    assert_illegal_argument(panic);

    let mapper: OutputPathMapper = Arc::new(|input_tree_file_artifact: &Artifact| {
        PathFragment::create(&format!(
            "../{}",
            input_tree_file_artifact
                .get_parent_relative_path()
                .expect("a TreeFileArtifact")
        ))
    });

    let action_template2 = builder
        .set_output_path_mapper(mapper)
        .build(null_action_owner());

    let panic = catch_unwind(AssertUnwindSafe(|| {
        generate(&action_template2, input_tree_file_artifacts.clone())
    }))
    .expect_err("Output paths containing '..' not allowed, expected IllegalArgumentException");
    assert_illegal_argument(panic);
}

fn assert_illegal_argument(panic: Box<dyn std::any::Any + Send>) {
    let message = panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_default();
    assert!(
        message.starts_with("IllegalArgumentException"),
        "expected IllegalArgumentException, got: {message}"
    );
}
