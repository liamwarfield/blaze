//! Port of `ArtifactFunctionTest` (src/test/java/com/google/devtools/build/lib/skyframe), on a
//! real temporary directory instead of Java's in-memory file system.

use std::sync::Arc;

use blaze_actions::{ActionLookupKeyRef, Artifact, ArtifactOwner, ArtifactRoot};
use blaze_events::StoredEventHandler;
use blaze_exec::actions::FileArtifactValue;
use blaze_sky_exec::analysis_seam::{ActionLookupValue, AnalysisSeam, ConfiguredTargetView};
use blaze_sky_exec::artifact_function::{ArtifactValue, SourceArtifactException};
use blaze_sky_exec::keys::ArtifactKey;
use blaze_sky_exec::skyframe_action_executor::{
    ActionContexts, OutputPermissions, SkyframeActionExecutor, SkyframeActionExecutorConfig,
};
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

fn assert_file_artifact_value_matches() {
    let f = Fixture::new();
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
    assert_file_artifact_value_matches();
}

#[test]
#[ignore = "needs a file system with extended-attribute fast digests (xattr provider)"]
fn test_basic_artifact_with_xattr() {
    assert_file_artifact_value_matches();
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
#[ignore = "needs a tree-artifact-producing action in ArtifactFunctionTestCase's action graph"]
fn test_action_tree_artifact_output() {}

#[test]
#[ignore = "needs action templates (ACTION_TEMPLATE_EXPANSION), not ported"]
fn test_spawn_action_template() {}

#[test]
#[ignore = "needs action templates (ACTION_TEMPLATE_EXPANSION), not ported"]
fn test_consecutive_spawn_action_templates() {}

#[test]
#[ignore = "needs action templates (ACTION_TEMPLATE_EXPANSION), not ported"]
fn test_action_template_generates_multiple_output_trees_from_different_actions() {}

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
