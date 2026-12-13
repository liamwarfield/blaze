//! Port of `ArtifactFunctionTest` (src/test/java/com/google/devtools/build/lib/skyframe), on a
//! real temporary directory instead of Java's in-memory file system.

use std::sync::Arc;

use blaze_actions::actions::action::{
    AbstractAction, Action, ActionRef, ComputeKeyError, InputMetadataProvider,
};
use blaze_actions::actions::action_key_context::ActionKeyContext;
use blaze_actions::actions::action_lookup::ActionLookupKey;
use blaze_actions::actions::artifact::SpecialArtifactType;
use blaze_actions::{
    ActionLookupData, ActionLookupKeyRef, Artifact, ArtifactOwner, ArtifactRoot, RootType,
};
use blaze_analysis::testing::actions_test_util::{
    create_dummy_spawn_action_template, null_action_owner,
};
use blaze_collect::{NestedSetBuilder, Order};
use blaze_events::StoredEventHandler;
use blaze_exec::actions::FileArtifactValue;
use blaze_exec::actions::action_adapters::artifact_input;
use blaze_exec::actions::{
    ActionTemplate, ActionTemplateError, TreeArtifactValue, register_action_template,
};
use blaze_sky_exec::action_execution_value::ActionExecutionValue;
use blaze_sky_exec::action_template_expansion_value::{
    ActionTemplateExpansionKey, ActionTemplateExpansionValue,
};
use blaze_sky_exec::analysis_seam::{ActionLookupValue, AnalysisSeam, ConfiguredTargetView};
use blaze_sky_exec::artifact_function::{ArtifactValue, SourceArtifactException};
use blaze_sky_exec::keys::ActionExecutionKey;
use blaze_sky_exec::keys::ArtifactKey;
use blaze_sky_exec::skyframe_action_executor::{
    ActionContexts, OutputPermissions, SkyframeActionExecutor, SkyframeActionExecutorConfig,
};
use blaze_sky_top::action_template_expansion_function::ActionTemplateExpansionFunction;
use blaze_skyframe::{ComputeError, Environment, EvaluationContext, EvaluatorBuilder, SkyKey};
use blaze_vfs::{DigestHashFunction, FileSystemExt, Path, PathFragment, Root, UnixFileSystem};
use indexmap::IndexMap;

/// The analysis side of `ArtifactFunctionTest`: the SkyFunction map of `ArtifactFunctionTestCase`
/// (src/test/java/com/google/devtools/build/lib/skyframe/ArtifactFunctionTestCase.java:97-125)
/// has no configured-target, aspect, action-lookup or `BUILD_DRIVER` function; its
/// `SimpleActionExecutionFunction` takes the actions from the test's own set. Each `unreachable!` below stands for Java's evaluator failing on a key that has no function in that map; no test here reaches one.
struct NoAnalysis;

impl AnalysisSeam for NoAnalysis {
    fn get_top_level_aspects(
        &self,
        key: &blaze_actions::ActionLookupKeyRef,
        _env: &mut blaze_skyframe::Environment<'_>,
    ) -> Result<
        Option<Vec<std::sync::Arc<dyn blaze_sky_exec::analysis_seam::ConfiguredAspectView>>>,
        blaze_skyframe::ComputeError,
    > {
        unreachable!("NoAnalysis (artifact tests): no top-level aspects ({key})")
    }

    fn get_configured_aspect(
        &self,
        key: &blaze_actions::ActionLookupKeyRef,
        _env: &mut blaze_skyframe::Environment<'_>,
    ) -> Result<
        Option<std::sync::Arc<dyn blaze_sky_exec::analysis_seam::ConfiguredAspectView>>,
        blaze_skyframe::ComputeError,
    > {
        unreachable!("NoAnalysis (artifact tests): no aspects ({key})")
    }

    fn announce_top_level_configured_target_analyzed(
        &self,
        _configured_target: &std::sync::Arc<
            dyn blaze_sky_exec::analysis_seam::ConfiguredTargetView,
        >,
        _post_target_configured: bool,
        _env: &mut blaze_skyframe::Environment<'_>,
    ) -> Result<Option<std::sync::Arc<dyn blaze_events::Postable>>, blaze_skyframe::ComputeError>
    {
        unreachable!("NoAnalysis (artifact tests): not a build with merged analysis and execution")
    }

    fn announce_top_level_aspect_analyzed(
        &self,
        _key: &blaze_sky_exec::keys::BuildDriverKey,
        _env: &mut blaze_skyframe::Environment<'_>,
    ) -> Result<Option<()>, blaze_skyframe::ComputeError> {
        unreachable!("NoAnalysis (artifact tests): not a build with merged analysis and execution")
    }

    fn determine_test_type(
        &self,
        _configured_target: &std::sync::Arc<
            dyn blaze_sky_exec::analysis_seam::ConfiguredTargetView,
        >,
        _env: &mut blaze_skyframe::Environment<'_>,
    ) -> blaze_sky_exec::keys::TestType {
        unreachable!("NoAnalysis (artifact tests): not a build with merged analysis and execution")
    }

    fn is_configured_target_compatible(
        &self,
        _configured_target: &std::sync::Arc<
            dyn blaze_sky_exec::analysis_seam::ConfiguredTargetView,
        >,
        _is_explicitly_requested: bool,
        _skip_incompatible_explicit_targets: bool,
        _checked_for_platform_compatibility: &mut bool,
        _env: &mut blaze_skyframe::Environment<'_>,
    ) -> Result<Option<bool>, blaze_skyframe::ComputeError> {
        unreachable!("NoAnalysis (artifact tests): not a build with merged analysis and execution")
    }

    fn top_level_target_skipped_event(
        &self,
        _configured_target: &std::sync::Arc<
            dyn blaze_sky_exec::analysis_seam::ConfiguredTargetView,
        >,
    ) -> std::sync::Arc<dyn blaze_events::Postable> {
        unreachable!("NoAnalysis (artifact tests): not a build with merged analysis and execution")
    }

    fn get_action_lookup_value(
        &self,
        _key: &ActionLookupKeyRef,
        _env: &mut Environment<'_>,
    ) -> Result<Option<Arc<dyn ActionLookupValue>>, ComputeError> {
        unreachable!()
    }
    fn get_configured_target(
        &self,
        _key: &ActionLookupKeyRef,
        _env: &mut Environment<'_>,
    ) -> Result<Option<Arc<dyn ConfiguredTargetView>>, ComputeError> {
        unreachable!()
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: Path,
}

impl Fixture {
    fn new() -> Fixture {
        Fixture::with_file_system(|unix| unix)
    }

    /// Java `setupRoot(fs)`: the test's root on `wrap(unix_file_system)` (Java's tests use a
    /// `CustomInMemoryFs` subclass; here a `FaultInjectingFileSystem` over a temporary directory).
    fn with_file_system(
        wrap: impl FnOnce(blaze_vfs::FileSystemRef) -> blaze_vfs::FileSystemRef,
    ) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let fs = wrap(UnixFileSystem::create(DigestHashFunction::Sha256));
        let root = fs.get_path(dir.path().to_str().unwrap());
        Fixture { _dir: dir, root }
    }

    // Java: ArtifactFunctionTestCase.createSourceArtifact
    fn create_source_artifact(&self, path: &str) -> Artifact {
        Artifact::new_source_artifact(
            ArtifactRoot::as_source_root(Root::from_path(self.root.clone())),
            PathFragment::create(path),
            ArtifactOwner::NullOwner,
        )
    }

    fn evaluate_artifact_value(
        &self,
        artifact: &Artifact,
    ) -> Result<ArtifactValue, SourceArtifactException> {
        let executor = Arc::new(SkyframeActionExecutor::new(SkyframeActionExecutorConfig {
            exec_root: self.root.clone(),
            action_out_dir: self.root.get_child("action_outs"),
            external_directory: self.root.get_child("external"),
            reporter: Arc::new(StoredEventHandler::new()),
            contexts: ActionContexts::default(),
            client_env: IndexMap::new(),
            keep_going: false,
            verbose_failures: false,
            output_permissions: OutputPermissions::READONLY,
        }));
        // Java's ArtifactFunctionTestCase registers FILE_STATE and FILE with ARTIFACT, which
        // requests the FILE value of a source artifact. The package root is the test's root.
        let config =
            blaze_sky_loading::skyframe_executor::LoadingFunctionsConfig::for_bazel_default(
                blaze_sky_loading::directories::LoadingDirectories {
                    workspace: self.root.clone(),
                    output_base: self.root.get_child("output_base"),
                    install_base: self.root.get_child("install_base"),
                },
                Arc::new(NoRepos),
                blaze_packages::builtins::RuleSetObjects::stand_ins(),
            );
        let mut builder = blaze_sky_loading::skyframe_executor::register_loading_functions(
            EvaluatorBuilder::new(),
            &config,
        );
        builder = blaze_sky_loading::skyframe_executor::inject_loading_precomputed(
            builder,
            &config,
            blaze_starlark::StarlarkSemantics::from_flags(&Default::default()).unwrap(),
            IndexMap::new(),
        );
        builder = blaze_sky_loading::precomputed::BUILD_ID.set(builder, String::new());
        let evaluator = blaze_sky_exec::register_execution_functions(
            builder,
            executor,
            Arc::new(NoAnalysis),
            None,
        )
        .build();
        let key = ArtifactKey(artifact.clone());
        let result = evaluator
            .evaluate(&[SkyKey::new(key.clone())], &EvaluationContext::default())
            .unwrap();
        if let Some(v) = result.get(&key) {
            return Ok((*v).clone());
        }
        let error = result.get_error(&SkyKey::new(key)).unwrap();
        let e = error.get_exception().unwrap();
        Err(e.downcast_ref::<SourceArtifactException>().unwrap().clone())
    }
}

fn assert_file_artifact_value_matches(f: Fixture) {
    let output = f.create_source_artifact("output");
    let path = output.get_path();
    std::fs::write(path.get_path_string(), b"contents").unwrap();
    let value = f.evaluate_artifact_value(&output).unwrap();
    let ArtifactValue::File(value) = value else {
        panic!("not a file value: {value:?}")
    };
    // Java: assertValueMatches(path.stat(), path.getDigest(), value)
    assert_eq!(value.get_size(), path.stat().unwrap().get_size());
    assert_eq!(
        value.get_digest(),
        Some(path.get_digest().unwrap().as_slice())
    );
    assert!(matches!(value, FileArtifactValue::RegularFile { .. }));
}

#[test]
fn test_basic_artifact() {
    // fastDigest = false
    assert_file_artifact_value_matches(Fixture::new());
}

/// `fastDigest = true`: Java's `CustomInMemoryFs.getFastDigest` returns the file's digest.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/ArtifactFunctionTestCase.java:166 ArtifactFunctionTestCase.CustomInMemoryFs.getFastDigest
#[test]
fn test_basic_artifact_with_xattr() {
    assert_file_artifact_value_matches(Fixture::with_file_system(|unix| {
        let digests = unix.clone();
        blaze_vfs::testing::FaultInjectingFileSystem::new(
            unix,
            blaze_vfs::testing::Hooks {
                get_fast_digest: Some(Box::new(move |path: &str| {
                    Some(digests.get_digest(&PathFragment::create(path)).map(Some))
                })),
                ..Default::default()
            },
        ) as blaze_vfs::FileSystemRef
    }));
}

#[test]
fn test_missing_non_mandatory_artifact() {
    let f = Fixture::new();
    let input = f.create_source_artifact("input1");
    let value = f.evaluate_artifact_value(&input).unwrap();
    assert!(matches!(value, ArtifactValue::Missing(_)));
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/ArtifactFunctionTest.java ArtifactFunctionTest.testUnreadableInputWithFsWithAvailableDigest
#[test]
fn test_unreadable_input_with_fs_with_available_digest() {
    let expected_digest: Vec<u8> = vec![1, 2, 3, 4];
    let digest = expected_digest.clone();
    let f = Fixture::with_file_system(move |unix| {
        blaze_vfs::testing::FaultInjectingFileSystem::new(
            unix,
            blaze_vfs::testing::Hooks {
                get_digest: Some(Box::new(move |path| {
                    PathFragment::create(path)
                        .get_base_name()
                        .eq("unreadable")
                        .then(|| Ok(digest.clone()))
                })),
                ..Default::default()
            },
        )
    });
    let input = f.create_source_artifact("unreadable");
    let input_path = input.get_path();
    std::fs::write(input_path.get_path_string(), "dummynotused").unwrap();
    input_path.chmod(0).unwrap();

    let value = f.evaluate_artifact_value(&input).unwrap();

    let stat = input_path.stat().unwrap();
    let ArtifactValue::File(value) = value else {
        panic!("expected a file value, got {value:?}");
    };
    assert_eq!(value.get_size(), stat.get_size());
    assert_eq!(value.get_digest(), Some(expected_digest.as_slice()));
    input_path.chmod(0o644).unwrap();
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/ArtifactFunctionTest.java ArtifactFunctionTest.testIOException_endToEnd
#[test]
fn test_io_exception_end_to_end() {
    let f = Fixture::with_file_system(|unix| {
        blaze_vfs::testing::FaultInjectingFileSystem::new(
            unix,
            blaze_vfs::testing::Hooks {
                stat: Some(Box::new(|path, _follow| {
                    (PathFragment::create(path).get_base_name() == "bad")
                        .then(|| Err(std::io::Error::other("beep")))
                })),
                ..Default::default()
            },
        )
    });
    let source_artifact = f.create_source_artifact("bad");
    let e = f.evaluate_artifact_value(&source_artifact).unwrap_err();
    assert_eq!(
        e.to_string(),
        format!(
            "error reading file '{}': beep",
            source_artifact.get_exec_path_string()
        )
    );
}

#[test]
fn test_action_tree_artifact_output() {
    let mut t = TemplateFixture::new();
    let artifact = t.create_derived_tree_artifact_with_action("treeArtifact");
    let tree_file_artifact1 = create_fake_tree_file_artifact(&artifact, "child1", "hello1");
    let tree_file_artifact2 = create_fake_tree_file_artifact(&artifact, "child2", "hello2");

    let value = tree_value(t.evaluate_artifact_value(&artifact));
    assert_has_child_with_digest(&value, &tree_file_artifact1);
    assert_has_child_with_digest(&value, &tree_file_artifact2);
}

#[test]
fn test_spawn_action_template() {
    let mut t = TemplateFixture::new();
    // artifact1 is a tree artifact generated by normal action.
    let artifact1 = t.create_derived_tree_artifact_with_action("treeArtifact1");
    create_fake_tree_file_artifact(&artifact1, "child1", "hello1");
    create_fake_tree_file_artifact(&artifact1, "child2", "hello2");

    // artifact2 is a tree artifact generated by action template.
    let artifact2 = t.create_derived_tree_artifact_only("treeArtifact2");
    let action_template = create_dummy_spawn_action_template(&artifact1, &artifact2);
    t.actions.push(action_template.clone());
    let tree_file_artifact1 = t.create_fake_expansion_tree_file_artifact(
        &action_template,
        &artifact2,
        "child1",
        "hello1",
    );
    let tree_file_artifact2 = t.create_fake_expansion_tree_file_artifact(
        &action_template,
        &artifact2,
        "child2",
        "hello2",
    );

    let value = tree_value(t.evaluate_artifact_value(&artifact2));
    assert_has_child_with_digest(&value, &tree_file_artifact1);
    assert_has_child_with_digest(&value, &tree_file_artifact2);
}

#[test]
fn test_consecutive_spawn_action_templates() {
    let mut t = TemplateFixture::new();
    // artifact1 is a tree artifact generated by normal action.
    let artifact1 = t.create_derived_tree_artifact_with_action("treeArtifact1");
    create_fake_tree_file_artifact(&artifact1, "child1", "hello1");
    create_fake_tree_file_artifact(&artifact1, "child2", "hello2");

    // artifact2 is a tree artifact generated by action template.
    let artifact2 = t.create_derived_tree_artifact_only("treeArtifact2");
    let template2 = create_dummy_spawn_action_template(&artifact1, &artifact2);
    t.actions.push(template2.clone());
    t.create_fake_expansion_tree_file_artifact(&template2, &artifact2, "child1", "hello1");
    t.create_fake_expansion_tree_file_artifact(&template2, &artifact2, "child2", "hello2");

    // artifact3 is a tree artifact generated by action template.
    let artifact3 = t.create_derived_tree_artifact_only("treeArtifact3");
    let template3 = create_dummy_spawn_action_template(&artifact2, &artifact3);
    t.actions.push(template3.clone());
    let tree_file_artifact1 =
        t.create_fake_expansion_tree_file_artifact(&template3, &artifact3, "child1", "hello1");
    let tree_file_artifact2 =
        t.create_fake_expansion_tree_file_artifact(&template3, &artifact3, "child2", "hello2");

    let value = tree_value(t.evaluate_artifact_value(&artifact3));
    assert_has_child_with_digest(&value, &tree_file_artifact1);
    assert_has_child_with_digest(&value, &tree_file_artifact2);
}

#[test]
fn test_action_template_generates_multiple_output_trees_from_different_actions() {
    let mut t = TemplateFixture::new();
    // `inputTree` is a tree artifact generated by normal action.
    let input_tree = t.create_derived_tree_artifact_with_action("treeArtifact1");
    create_fake_tree_file_artifact(&input_tree, "child1", "hello1");
    create_fake_tree_file_artifact(&input_tree, "child2", "hello2");
    let output_tree1 = t.create_derived_tree_artifact_only("treeArtifact2");
    let output_tree2 = t.create_derived_tree_artifact_only("treeArtifact3");
    let template: ActionRef = Arc::new(TwoTreeTemplate {
        base: AbstractAction::new(
            null_action_owner(),
            NestedSetBuilder::wrap(Order::STABLE_ORDER, vec![input_tree.clone()]),
            [output_tree1.clone(), output_tree2.clone()],
        ),
        input_tree: input_tree.clone(),
        output_trees: vec![output_tree1.clone(), output_tree2.clone()],
    });
    t.actions.push(template.clone());
    let tree_file_artifact1 =
        t.create_fake_expansion_tree_file_artifact(&template, &output_tree1, "child", "hello");
    let tree_file_artifact2 =
        t.create_fake_expansion_tree_file_artifact(&template, &output_tree2, "child", "hello");
    let value = tree_value(t.evaluate_artifact_value(&output_tree1));
    let value2 = tree_value(t.evaluate_artifact_value(&output_tree2));

    assert!(
        value
            .child_values
            .iter()
            .any(|(input, _)| input.get_exec_path() == tree_file_artifact1.get_exec_path())
    );
    assert!(
        value2
            .child_values
            .iter()
            .any(|(input, _)| input.get_exec_path() == tree_file_artifact2.get_exec_path())
    );
}

/// No external repository (the loading functions the FILE dependency of ARTIFACT needs).
struct NoRepos;

impl blaze_sky_loading::repos::ExternalRepos for NoRepos {
    fn compute_repository_mapping(
        &self,
        _repository_name: &blaze_cmdline::RepositoryName,
        _env: &mut Environment<'_>,
    ) -> Result<Option<blaze_sky_loading::repos::RepositoryMappingValue>, ComputeError> {
        Ok(Some(
            blaze_sky_loading::repos::RepositoryMappingValue::value_for_empty_root_module(),
        ))
    }

    fn compute_repository_directory(
        &self,
        repository_name: &blaze_cmdline::RepositoryName,
        _env: &mut Environment<'_>,
    ) -> Result<Option<blaze_sky_loading::repos::RepositoryDirectoryValue>, ComputeError> {
        panic!("no external repository in this test: {repository_name}")
    }
}

// ---------------------------------------------------------------------------------------------
// The tree artifact and action template cases: Java's `actions` list, injected as the value of
// `ALL_OWNER` (`setGeneratingActions`), its `SimpleActionExecutionFunction`, and the
// `ACTION_TEMPLATE_EXPANSION` function of `ArtifactFunctionTestCase`'s map.
// ---------------------------------------------------------------------------------------------

/// `ALL_OWNER`: the owner of every action of a test.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct AllOwner;

impl std::fmt::Display for AllOwner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ALL_OWNER")
    }
}

impl ActionLookupKey for AllOwner {
    fn get_label(&self) -> Option<blaze_cmdline::Label> {
        None
    }
    fn get_configuration_checksum(&self) -> Option<String> {
        None
    }
    fn function_name(&self) -> &'static str {
        "ALL_OWNER"
    }
    fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
        other.as_any().is::<AllOwner>()
    }
    fn key_hash(&self) -> u64 {
        11
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn all_owner() -> ActionLookupKeyRef {
    ActionLookupKeyRef::new(AllOwner)
}

/// `DummyAction(inputs, output)` (lib/actions/util/DummyAction.java).
#[derive(Debug)]
struct DummyAction {
    base: AbstractAction,
}

impl DummyAction {
    fn new(output: Artifact) -> ActionRef {
        Arc::new(DummyAction {
            base: AbstractAction::new(
                null_action_owner(),
                NestedSetBuilder::empty_set(Order::STABLE_ORDER),
                [output],
            ),
        })
    }
}

impl Action for DummyAction {
    // Java: src/test/java/com/google/devtools/build/lib/actions/util/TestAction.java:182 TestAction.DummyAction
    fn java_class_name(&self) -> &'static str {
        "com.google.devtools.build.lib.actions.util.TestAction$DummyAction"
    }

    fn abstract_action(&self) -> &AbstractAction {
        &self.base
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn get_mnemonic(&self) -> String {
        "Dummy".to_owned()
    }
    fn compute_key(
        &self,
        _action_key_context: &ActionKeyContext,
        _input_metadata_provider: Option<&dyn InputMetadataProvider>,
        fp: &mut blaze_util::Fingerprint,
    ) -> Result<(), ComputeKeyError> {
        fp.add_string(&self.get_primary_output().get_exec_path_string());
        Ok(())
    }
}

/// The test's `TestActionTemplate` of `testActionTemplateGeneratesMultipleOutputTreesFromDifferentActions`:
/// one `DummyAction` per output tree, each with the output `child`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/ArtifactFunctionTest.java:453 ArtifactFunctionTest.TestActionTemplate
#[derive(Debug)]
struct TwoTreeTemplate {
    base: AbstractAction,
    input_tree: Artifact,
    output_trees: Vec<Artifact>,
}

impl Action for TwoTreeTemplate {
    // PORT: no Java counterpart (an anonymous subclass in the Java test, whose number javac
    // assigns; the name is the Rust type).
    fn java_class_name(&self) -> &'static str {
        "blaze_sky_exec::TwoTreeTemplate"
    }

    fn abstract_action(&self) -> &AbstractAction {
        &self.base
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn get_mnemonic(&self) -> String {
        "TestActionTemplate".to_owned()
    }
    fn is_action_execution_metadata(&self) -> bool {
        false
    }
    fn is_shareable(&self) -> bool {
        false
    }
    fn compute_key(
        &self,
        _action_key_context: &ActionKeyContext,
        _input_metadata_provider: Option<&dyn InputMetadataProvider>,
        fp: &mut blaze_util::Fingerprint,
    ) -> Result<(), ComputeKeyError> {
        fp.add_string(self.input_tree.get_path().get_path_string());
        Ok(())
    }
    fn get_mandatory_inputs(&self) -> blaze_collect::NestedSet<Artifact> {
        NestedSetBuilder::wrap(Order::STABLE_ORDER, vec![self.input_tree.clone()])
    }
}

impl ActionTemplate for TwoTreeTemplate {
    fn generate_actions_for_input_artifacts(
        &self,
        _input_tree_file_artifacts: Vec<Artifact>,
        artifact_owner: ActionLookupKeyRef,
        _event_handler: &dyn blaze_events::handler::EventHandler,
    ) -> Result<Vec<ActionRef>, ActionTemplateError> {
        Ok(self
            .output_trees
            .iter()
            .map(|output_tree| {
                DummyAction::new(Artifact::create_template_expansion_output(
                    output_tree,
                    PathFragment::create("child"),
                    artifact_owner.clone(),
                ))
            })
            .collect())
    }
    fn get_input_tree_artifacts(&self) -> Vec<Artifact> {
        vec![self.input_tree.clone()]
    }
}

struct BasicActionLookupValue(Vec<ActionRef>);

impl ActionLookupValue for BasicActionLookupValue {
    fn get_actions(&self) -> &[ActionRef] {
        &self.0
    }
}

/// The analysis side of the tree artifact and template cases: the value Java injects for
/// `ALL_OWNER` (`setGeneratingActions`, src/test/java/com/google/devtools/build/lib/skyframe/ArtifactFunctionTest.java:375) and the expansion values the
/// `ACTION_TEMPLATE_EXPANSION` function computes. Every other method is `unreachable!`, as in
/// [`NoAnalysis`].
struct TemplateSeam(Arc<BasicActionLookupValue>);

impl AnalysisSeam for TemplateSeam {
    fn get_top_level_aspects(
        &self,
        key: &blaze_actions::ActionLookupKeyRef,
        _env: &mut blaze_skyframe::Environment<'_>,
    ) -> Result<
        Option<Vec<std::sync::Arc<dyn blaze_sky_exec::analysis_seam::ConfiguredAspectView>>>,
        blaze_skyframe::ComputeError,
    > {
        unreachable!("TemplateSeam (artifact tests): no top-level aspects ({key})")
    }

    fn get_configured_aspect(
        &self,
        key: &blaze_actions::ActionLookupKeyRef,
        _env: &mut blaze_skyframe::Environment<'_>,
    ) -> Result<
        Option<std::sync::Arc<dyn blaze_sky_exec::analysis_seam::ConfiguredAspectView>>,
        blaze_skyframe::ComputeError,
    > {
        unreachable!("TemplateSeam (artifact tests): no aspects ({key})")
    }

    fn announce_top_level_configured_target_analyzed(
        &self,
        _configured_target: &std::sync::Arc<
            dyn blaze_sky_exec::analysis_seam::ConfiguredTargetView,
        >,
        _post_target_configured: bool,
        _env: &mut blaze_skyframe::Environment<'_>,
    ) -> Result<Option<std::sync::Arc<dyn blaze_events::Postable>>, blaze_skyframe::ComputeError>
    {
        unreachable!(
            "TemplateSeam (artifact tests): not a build with merged analysis and execution"
        )
    }

    fn announce_top_level_aspect_analyzed(
        &self,
        _key: &blaze_sky_exec::keys::BuildDriverKey,
        _env: &mut blaze_skyframe::Environment<'_>,
    ) -> Result<Option<()>, blaze_skyframe::ComputeError> {
        unreachable!(
            "TemplateSeam (artifact tests): not a build with merged analysis and execution"
        )
    }

    fn determine_test_type(
        &self,
        _configured_target: &std::sync::Arc<
            dyn blaze_sky_exec::analysis_seam::ConfiguredTargetView,
        >,
        _env: &mut blaze_skyframe::Environment<'_>,
    ) -> blaze_sky_exec::keys::TestType {
        unreachable!(
            "TemplateSeam (artifact tests): not a build with merged analysis and execution"
        )
    }

    fn is_configured_target_compatible(
        &self,
        _configured_target: &std::sync::Arc<
            dyn blaze_sky_exec::analysis_seam::ConfiguredTargetView,
        >,
        _is_explicitly_requested: bool,
        _skip_incompatible_explicit_targets: bool,
        _checked_for_platform_compatibility: &mut bool,
        _env: &mut blaze_skyframe::Environment<'_>,
    ) -> Result<Option<bool>, blaze_skyframe::ComputeError> {
        unreachable!(
            "TemplateSeam (artifact tests): not a build with merged analysis and execution"
        )
    }

    fn top_level_target_skipped_event(
        &self,
        _configured_target: &std::sync::Arc<
            dyn blaze_sky_exec::analysis_seam::ConfiguredTargetView,
        >,
    ) -> std::sync::Arc<dyn blaze_events::Postable> {
        unreachable!(
            "TemplateSeam (artifact tests): not a build with merged analysis and execution"
        )
    }

    fn get_action_lookup_value(
        &self,
        key: &ActionLookupKeyRef,
        env: &mut Environment<'_>,
    ) -> Result<Option<Arc<dyn ActionLookupValue>>, ComputeError> {
        if let Some(template_key) = key.as_any().downcast_ref::<ActionTemplateExpansionKey>() {
            return Ok(env
                .get_value(template_key.clone())?
                .map(|v| v as Arc<dyn ActionLookupValue>));
        }
        assert!(
            key.key_equals(all_owner().0.as_ref()),
            "unexpected owner {key}"
        );
        Ok(Some(self.0.clone() as Arc<dyn ActionLookupValue>))
    }
    fn get_configured_target(
        &self,
        _key: &ActionLookupKeyRef,
        _env: &mut Environment<'_>,
    ) -> Result<Option<Arc<dyn ConfiguredTargetView>>, ComputeError> {
        unreachable!()
    }
}

/// `SimpleActionExecutionFunction`: "Value builder for actions that just stats and stores the
/// output file (which must either be orphaned or exist)". A tree output gets the children
/// `child1` and `child2` (`FileArtifactValue.createForTesting`).
///
/// PORT: a file output's value is `FileArtifactValue::create_for_testing` of its path (Java
/// stats it and injects `path.getDigest()`: the same stat and digest).
// Java: src/test/java/com/google/devtools/build/lib/skyframe/ArtifactFunctionTest.java:404 ArtifactFunctionTest.SimpleActionExecutionFunction
fn simple_action_execution(
    seam: &dyn AnalysisSeam,
    key: &ActionExecutionKey,
    env: &mut Environment<'_>,
) -> Result<Option<ActionExecutionValue>, ComputeError> {
    let action_lookup_data = &key.0;
    let Some(action_lookup_value) =
        seam.get_action_lookup_value(action_lookup_data.get_action_lookup_key(), env)?
    else {
        return Ok(None);
    };
    let action = action_lookup_value.get_action(action_lookup_data.get_action_index());
    let outputs = action.get_outputs();
    assert_eq!(outputs.len(), 1, "Iterables.getOnlyElement");
    let output = outputs[0].clone();
    let mut artifact_data = IndexMap::new();
    let mut tree_artifact_data = IndexMap::new();
    if output.is_tree_artifact() {
        let children = ["child1", "child2"]
            .iter()
            .map(|name| {
                let child = Artifact::create_tree_output_str(&output, name);
                (
                    artifact_input(&child),
                    FileArtifactValue::create_for_testing(&child.get_path()).unwrap(),
                )
            })
            .collect();
        tree_artifact_data.insert(
            output,
            Arc::new(TreeArtifactValue::build(children, None, None)),
        );
    } else if output.is_runfiles_tree() {
        artifact_data.insert(output, FileArtifactValue::RunfilesTreeMarker);
    } else {
        let value = FileArtifactValue::create_for_testing(&output.get_path()).unwrap();
        artifact_data.insert(output, value);
    }
    Ok(Some(ActionExecutionValue::create(
        artifact_data,
        tree_artifact_data,
        None,
    )))
}

struct TemplateFixture {
    fixture: Fixture,
    actions: Vec<ActionRef>,
}

impl TemplateFixture {
    fn new() -> TemplateFixture {
        blaze_analysis::actions::register_action_templates();
        register_action_template::<TwoTreeTemplate>();
        blaze_sky_exec::install_action_template_expansion_key_factory();
        TemplateFixture {
            fixture: Fixture::new(),
            actions: Vec::new(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/ArtifactFunctionTest.java:306 ArtifactFunctionTest.createDerivedTreeArtifactOnly
    fn create_derived_tree_artifact_only(&self, path: &str) -> Artifact {
        Artifact::create_special_artifact(
            ArtifactRoot::as_derived_root(&self.fixture.root, RootType::OUTPUT, &["out"]),
            PathFragment::create("out").get_relative(&PathFragment::create(path)),
            all_owner(),
            SpecialArtifactType::TREE,
        )
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/ArtifactFunctionTest.java:299 ArtifactFunctionTest.createDerivedTreeArtifactWithAction
    fn create_derived_tree_artifact_with_action(&mut self, path: &str) -> Artifact {
        let tree_artifact = self.create_derived_tree_artifact_only(path);
        self.actions.push(DummyAction::new(tree_artifact.clone()));
        tree_artifact.set_generating_action_key(ActionLookupData::create(
            all_owner(),
            self.actions.len() as i32 - 1,
        ));
        tree_artifact
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/ArtifactFunctionTest.java:326 ArtifactFunctionTest.createFakeExpansionTreeFileArtifact
    fn create_fake_expansion_tree_file_artifact(
        &self,
        action_template: &ActionRef,
        output_tree_artifact: &Artifact,
        parent_relative_path: &str,
        content: &str,
    ) -> Artifact {
        let action_index = self
            .actions
            .iter()
            .position(|a| Arc::ptr_eq(a, action_template))
            .unwrap_or_else(|| panic!("{action_template:?} not registered"));
        let tree_file_artifact = Artifact::create_template_expansion_output(
            output_tree_artifact,
            PathFragment::create(parent_relative_path),
            ActionLookupKeyRef::new(ActionTemplateExpansionValue::key(
                all_owner(),
                action_index as i32,
            )),
        );
        write_tree_file(&tree_file_artifact, content);
        tree_file_artifact
    }

    /// `evaluateArtifactValue`, after `setGeneratingActions`.
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/ArtifactFunctionTest.java:362 ArtifactFunctionTest.evaluateArtifactValue
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/ArtifactFunctionTest.java:375 ArtifactFunctionTest.setGeneratingActions
    fn evaluate_artifact_value(&self, artifact: &Artifact) -> ArtifactValue {
        blaze_analysis::rule::actions_util::assign_owners_and_throw_if_conflict_tolerating_shared_actions(
            &ActionKeyContext::new(),
            &self.actions,
            &all_owner(),
        )
        .unwrap();
        let root = &self.fixture.root;
        let executor = Arc::new(SkyframeActionExecutor::new(SkyframeActionExecutorConfig {
            exec_root: root.clone(),
            action_out_dir: root.get_child("action_outs"),
            external_directory: root.get_child("external"),
            reporter: Arc::new(StoredEventHandler::new()),
            contexts: ActionContexts::default(),
            client_env: IndexMap::new(),
            keep_going: false,
            verbose_failures: false,
            output_permissions: OutputPermissions::READONLY,
        }));
        let seam: Arc<TemplateSeam> = Arc::new(TemplateSeam(Arc::new(BasicActionLookupValue(
            self.actions.clone(),
        ))));
        let artifact_executor = executor.clone();
        let artifact_seam = seam.clone();
        let execution_seam = seam.clone();
        let expansion = Arc::new(ActionTemplateExpansionFunction {
            skyframe_action_executor: executor,
            seam: seam.clone(),
        });
        let evaluator = EvaluatorBuilder::new()
            .typed_function::<ArtifactKey, _>(move |k, env| {
                blaze_sky_exec::artifact_function::compute_artifact(
                    &artifact_executor,
                    artifact_seam.as_ref(),
                    k,
                    env,
                )
            })
            .typed_function::<ActionExecutionKey, _>(move |k, env| {
                simple_action_execution(execution_seam.as_ref(), k, env)
            })
            .typed_function::<ActionTemplateExpansionKey, _>(move |k, env| {
                expansion.compute(k, env)
            })
            .build();
        let key = ArtifactKey(artifact.clone());
        let result = evaluator
            .evaluate(&[SkyKey::new(key.clone())], &EvaluationContext::default())
            .unwrap();
        assert!(
            result.get_error(&SkyKey::new(key.clone())).is_none(),
            "{:?}",
            result.get_error(&SkyKey::new(key.clone()))
        );
        (*result.get(&key).expect("a value")).clone()
    }
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/ArtifactFunctionTest.java:315 ArtifactFunctionTest.createFakeTreeFileArtifact
fn create_fake_tree_file_artifact(
    tree_artifact: &Artifact,
    parent_relative_path: &str,
    content: &str,
) -> Artifact {
    let tree_file_artifact = Artifact::create_tree_output_str(tree_artifact, parent_relative_path);
    write_tree_file(&tree_file_artifact, content);
    tree_file_artifact
}

fn write_tree_file(artifact: &Artifact, content: &str) {
    let path = artifact.get_path();
    path.get_parent_directory()
        .unwrap()
        .create_directory_and_parents()
        .unwrap();
    std::fs::write(path.get_path_string(), content).unwrap();
}

fn tree_value(value: ArtifactValue) -> Arc<TreeArtifactValue> {
    match value {
        ArtifactValue::Tree(tree) => tree,
        other => panic!("ClassCastException: {other:?} is not a TreeArtifactValue"),
    }
}

/// `value.getChildValues()` contains `child` and its digest is not null.
fn assert_has_child_with_digest(value: &TreeArtifactValue, child: &Artifact) {
    let (_, child_value) = value
        .child_values
        .iter()
        .find(|(input, _)| input.get_exec_path() == child.get_exec_path())
        .unwrap_or_else(|| panic!("no child {child}"));
    assert!(child_value.get_digest().is_some(), "{child}");
}
