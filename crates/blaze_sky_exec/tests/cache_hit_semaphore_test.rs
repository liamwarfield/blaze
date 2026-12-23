//! The cache hit semaphore of `--experimental_throttle_action_cache_check`
//! (SkyframeActionExecutor.java:260): `prepareForExecution` makes it with one permit per
//! processor when the flag is set (:368-371), and `checkActionCache` takes a permit before the
//! check and gives it back on every exit (:773-780, :856-860).
//!
//! PORT: no JUnit test at the pin covers the semaphore; these see its creation and its permits
//! after cache checks of a build.

use std::any::Any;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

use blaze_actions::actions::action::{
    AbstractAction, Action, ActionRef, ComputeKeyError, InputMetadataProvider,
};
use blaze_actions::actions::action_key_context::ActionKeyContext;
use blaze_actions::actions::action_lookup::ActionLookupKey;
use blaze_actions::{ActionLookupData, ActionLookupKeyRef, Artifact, ArtifactRoot, RootType};
use blaze_analysis::testing::actions_test_util::null_action_owner;
use blaze_cmdline::Label;
use blaze_collect::{NestedSet, NestedSetBuilder, Order};
use blaze_events::StoredEventHandler;
use blaze_exec::actions::action_execution::{
    ActionExecutionException, ActionResult, ExecutableAction, register_executable_action,
};
use blaze_exec::exec::action_execution_context::ActionExecutionContext;
use blaze_sky_exec::analysis_seam::{
    ActionLookupValue, AnalysisSeam, ConfiguredTargetView, TestParams,
};
use blaze_sky_exec::keys::ActionExecutionKey;
use blaze_sky_exec::skyframe_action_executor::{
    ActionCacheSetup, ActionContexts, OutputPermissions, SkyframeActionExecutor,
    SkyframeActionExecutorConfig,
};
use blaze_skyframe::{ComputeError, Environment, EvaluationContext, EvaluatorBuilder, SkyKey};
use blaze_vfs::{DigestHashFunction, FileSystemExt, Path, UnixFileSystem};
use indexmap::IndexMap;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key(String);

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ConfiguredTargetKey{{label={}}}", self.0)
    }
}

impl ActionLookupKey for Key {
    fn get_label(&self) -> Option<Label> {
        Some(Label::parse_canonical(&self.0).unwrap())
    }
    fn get_configuration_checksum(&self) -> Option<String> {
        Some("abc".to_string())
    }
    fn function_name(&self) -> &'static str {
        "CONFIGURED_TARGET"
    }
    fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
        other.as_any().downcast_ref::<Key>() == Some(self)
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

/// An action that writes its output.
// PORT: no Java counterpart (a test double of this test).
#[derive(Debug)]
struct WritingAction {
    base: AbstractAction,
}

impl Action for WritingAction {
    // PORT: no Java counterpart (a test double of this test; the name is the Rust type).
    fn java_class_name(&self) -> &'static str {
        "blaze_sky_exec::WritingAction"
    }
    fn abstract_action(&self) -> &AbstractAction {
        &self.base
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn get_mnemonic(&self) -> String {
        "Writing".to_owned()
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

impl ExecutableAction for WritingAction {
    fn execute(
        &self,
        _action_execution_context: &dyn ActionExecutionContext,
    ) -> Result<ActionResult, ActionExecutionException> {
        std::fs::write(
            self.get_primary_output().get_path().get_path_string(),
            b"done\n",
        )
        .expect("the output is written");
        Ok(ActionResult::empty())
    }
}

#[derive(Debug)]
struct Target {
    key: ActionLookupKeyRef,
    actions: Vec<ActionRef>,
}

impl ActionLookupValue for Target {
    fn get_actions(&self) -> &[ActionRef] {
        &self.actions
    }
}

impl ConfiguredTargetView for Target {
    fn get_actual(&self) -> Option<Arc<dyn ConfiguredTargetView>> {
        None
    }
    // PORT (harness/test): the target has no BUILD file; a fixed location.
    fn get_location(&self) -> blaze_events::location::Location {
        blaze_events::location::Location::from_file_line_column("/BUILD", 1, 1)
    }
    fn get_label(&self) -> Label {
        self.key.get_label().unwrap()
    }
    fn get_configuration_checksum(&self) -> Option<String> {
        Some("abc".to_string())
    }
    fn get_lookup_key(&self) -> ActionLookupKeyRef {
        self.key.clone()
    }
    fn get_rule_class_or_kind(&self) -> String {
        "genrule".to_string()
    }
    fn get_output_groups(&self) -> IndexMap<String, NestedSet<Artifact>> {
        IndexMap::new()
    }
    fn get_executable(&self) -> Option<Artifact> {
        None
    }
    fn get_test_params(&self) -> Option<TestParams> {
        None
    }
}

/// The analysis side: the one target that owns the actions. The `unreachable!` lookups belong
/// to build driver and aspect keys, which this test does not evaluate.
struct Seam(Arc<Target>);

impl AnalysisSeam for Seam {
    fn get_top_level_aspects(
        &self,
        key: &ActionLookupKeyRef,
        _env: &mut Environment<'_>,
    ) -> Result<
        Option<Vec<Arc<dyn blaze_sky_exec::analysis_seam::ConfiguredAspectView>>>,
        ComputeError,
    > {
        unreachable!("action execution only: no top-level aspects ({key})")
    }
    fn get_configured_aspect(
        &self,
        key: &ActionLookupKeyRef,
        _env: &mut Environment<'_>,
    ) -> Result<Option<Arc<dyn blaze_sky_exec::analysis_seam::ConfiguredAspectView>>, ComputeError>
    {
        unreachable!("action execution only: no aspects ({key})")
    }
    fn announce_top_level_configured_target_analyzed(
        &self,
        _configured_target: &Arc<dyn ConfiguredTargetView>,
        _post_target_configured: bool,
        _env: &mut Environment<'_>,
    ) -> Result<Option<Arc<dyn blaze_events::Postable>>, ComputeError> {
        unreachable!("action execution only")
    }
    fn announce_top_level_aspect_analyzed(
        &self,
        _key: &blaze_sky_exec::keys::BuildDriverKey,
        _env: &mut Environment<'_>,
    ) -> Result<Option<()>, ComputeError> {
        unreachable!("action execution only")
    }
    fn determine_test_type(
        &self,
        _configured_target: &Arc<dyn ConfiguredTargetView>,
        _env: &mut Environment<'_>,
    ) -> blaze_sky_exec::keys::TestType {
        unreachable!("action execution only")
    }
    fn is_configured_target_compatible(
        &self,
        _configured_target: &Arc<dyn ConfiguredTargetView>,
        _is_explicitly_requested: bool,
        _skip_incompatible_explicit_targets: bool,
        _checked_for_platform_compatibility: &mut bool,
        _env: &mut Environment<'_>,
    ) -> Result<Option<bool>, ComputeError> {
        unreachable!("action execution only")
    }
    fn top_level_target_skipped_event(
        &self,
        _configured_target: &Arc<dyn ConfiguredTargetView>,
    ) -> Arc<dyn blaze_events::Postable> {
        unreachable!("action execution only")
    }
    fn get_action_lookup_value(
        &self,
        key: &ActionLookupKeyRef,
        _env: &mut Environment<'_>,
    ) -> Result<Option<Arc<dyn ActionLookupValue>>, ComputeError> {
        assert_eq!(*key, self.0.key);
        Ok(Some(self.0.clone() as Arc<dyn ActionLookupValue>))
    }
    fn get_configured_target(
        &self,
        key: &ActionLookupKeyRef,
        _env: &mut Environment<'_>,
    ) -> Result<Option<Arc<dyn ConfiguredTargetView>>, ComputeError> {
        assert_eq!(*key, self.0.key);
        Ok(Some(self.0.clone() as Arc<dyn ConfiguredTargetView>))
    }
}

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

/// What one build of the test leaves: the executor and the build's action cache checker.
struct Build {
    executor: Arc<SkyframeActionExecutor>,
    action_cache_checker: Arc<blaze_exec::actions::action_cache_checker::ActionCacheChecker>,
    /// The free permits of the cache hit semaphore after `prepareForExecution`, before any check.
    permits_after_prepare: Option<i32>,
}

/// `actions` actions of one target, evaluated at once as roots on an evaluator that runs eight
/// functions at once, with an executor prepared for `--jobs=8`; `throttle` sets
/// `--experimental_throttle_action_cache_check` (`None`: its default). With
/// `hold_every_permit`, the test takes every permit of the semaphore before the build and gives
/// them back from another thread once a cache check has been seen waiting for 2 ms.
fn build(actions: usize, throttle: Option<bool>, hold_every_permit: bool) -> Build {
    let dir = tempfile::tempdir().unwrap();
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    let exec_root: Path = fs
        .get_path(dir.path().to_str().unwrap())
        .get_child("execroot");
    exec_root.create_directory_and_parents().unwrap();
    let events = Arc::new(StoredEventHandler::new());

    register_executable_action::<WritingAction>();
    let key = ActionLookupKeyRef::new(Key("//pkg:t".to_string()));
    let root = ArtifactRoot::as_derived_root(
        &exec_root,
        RootType::OUTPUT,
        &["bazel-out", "k8-fastbuild", "bin"],
    );
    let action_refs: Vec<ActionRef> = (0..actions)
        .map(|i| {
            let exec_path = root
                .get_exec_path()
                .get_relative_str(&format!("pkg/out{i}"));
            let output = Artifact::create_derived_artifact(root.clone(), exec_path, key.clone());
            output.set_generating_action_key(ActionLookupData::create(key.clone(), i as i32));
            Arc::new(WritingAction {
                base: AbstractAction::new(
                    null_action_owner(),
                    NestedSetBuilder::empty_set(Order::STABLE_ORDER),
                    [output],
                ),
            }) as ActionRef
        })
        .collect();
    let target = Arc::new(Target {
        key: key.clone(),
        actions: action_refs,
    });

    let parent = exec_root.get_parent_directory().unwrap();
    let mut executor = SkyframeActionExecutor::new_unprepared(SkyframeActionExecutorConfig {
        exec_root: exec_root.clone(),
        action_out_dir: parent.get_child("action_outs"),
        external_directory: parent.get_child("external"),
        reporter: events.clone(),
        contexts: ActionContexts::default(),
        client_env: IndexMap::new(),
        keep_going: true,
        verbose_failures: false,
        output_permissions: OutputPermissions::READONLY,
    })
    .with_jobs(8);
    if let Some(throttle) = throttle {
        executor = executor.with_throttle_action_cache_check(throttle);
    }
    let setup = ActionCacheSetup::disabled();
    let action_cache_checker = setup.action_cache_checker.clone();
    executor.prepare_for_execution(ActionContexts::default(), setup);
    let permits_after_prepare = executor
        .cache_hit_semaphore()
        .map(|semaphore| semaphore.available_permits());
    let executor = Arc::new(executor);
    let mut held = 0;
    if hold_every_permit {
        let semaphore = executor.cache_hit_semaphore().expect("the throttle is on");
        while semaphore.try_acquire() {
            held += 1;
        }
    }

    let config = blaze_sky_loading::skyframe_executor::LoadingFunctionsConfig::for_bazel_default(
        blaze_sky_loading::directories::LoadingDirectories {
            workspace: exec_root.clone(),
            output_base: parent.get_child("output_base"),
            install_base: parent.get_child("install_base"),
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
        executor.clone(),
        Arc::new(Seam(target)),
        None,
    )
    .build();
    let roots: Vec<SkyKey> = (0..actions)
        .map(|i| {
            SkyKey::new(ActionExecutionKey(ActionLookupData::create(
                key.clone(),
                i as i32,
            )))
        })
        .collect();
    let ctx = EvaluationContext {
        keep_going: true,
        parallelism: 8,
        event_handler: events.clone(),
        ..EvaluationContext::default()
    };
    let result = std::thread::scope(|scope| {
        if held > 0 {
            let executor = executor.clone();
            scope.spawn(move || {
                let semaphore = executor.cache_hit_semaphore().unwrap();
                // Observed, not slept on: a check is queued for a permit ...
                while !semaphore.has_queued_threads() {
                    std::thread::yield_now();
                }
                // ... and has waited at least 2 ms when the permits come back.
                let queued_seen = Instant::now();
                while queued_seen.elapsed() < Duration::from_millis(2) {
                    std::thread::yield_now();
                }
                for _ in 0..held {
                    semaphore.release();
                }
            });
        }
        evaluator.evaluate(&roots, &ctx).unwrap()
    });
    assert!(!result.has_error(), "{:?}", result.error_map());
    for i in 0..actions {
        let out = exec_root.get_relative_str(&format!("bazel-out/k8-fastbuild/bin/pkg/out{i}"));
        assert!(out.exists(), "action {i} ran");
    }
    Build {
        executor,
        action_cache_checker,
        permits_after_prepare,
    }
}

/// The flag's default is true (CoreOptions.java:1102): `prepareForExecution` makes the semaphore
/// with `Runtime.getRuntime().availableProcessors()` permits (SkyframeActionExecutor.java:368-371),
/// and after the cache checks of sixteen actions every permit is back (:856-860).
#[test]
fn throttle_action_cache_check_by_default_gives_every_permit_back() {
    let processors = blaze_optdefs::common::local_host_capacity::available_processors();
    let build = build(/* actions= */ 16, /* throttle= */ None, false);
    assert_eq!(build.permits_after_prepare, Some(processors));
    assert_eq!(
        build
            .executor
            .cache_hit_semaphore()
            .map(|semaphore| semaphore.available_permits()),
        Some(processors)
    );
}

/// `--experimental_throttle_action_cache_check` set explicitly: the same semaphore.
#[test]
fn throttle_action_cache_check_makes_one_permit_per_processor() {
    let processors = blaze_optdefs::common::local_host_capacity::available_processors();
    let build = build(
        /* actions= */ 4,
        /* throttle= */ Some(true),
        false,
    );
    assert_eq!(build.permits_after_prepare, Some(processors));
    assert_eq!(
        build
            .executor
            .cache_hit_semaphore()
            .map(|semaphore| semaphore.available_permits()),
        Some(processors)
    );
}

/// `--noexperimental_throttle_action_cache_check`: no semaphore (SkyframeActionExecutor.java:371),
/// so the checks wait for none and add no wait time (:773).
#[test]
fn no_throttle_action_cache_check_makes_no_semaphore() {
    let build = build(
        /* actions= */ 4,
        /* throttle= */ Some(false),
        false,
    );
    assert_eq!(build.permits_after_prepare, None);
    assert!(build.executor.cache_hit_semaphore().is_none());
    assert_eq!(
        build
            .action_cache_checker
            .get_total_cache_check_semaphore_wait_millis(),
        0
    );
}

/// A cache check that has to wait for a permit adds its wait to the checker's total
/// (SkyframeActionExecutor.java:773-780, ActionCacheChecker.java:827): the check waited at least
/// the 2 ms after it was seen queued, so the total is at least 2 ms; then its permit is back.
#[test]
fn a_cache_check_that_waits_for_a_permit_adds_its_wait_time() {
    let processors = blaze_optdefs::common::local_host_capacity::available_processors();
    let build = build(/* actions= */ 1, /* throttle= */ Some(true), true);
    assert!(
        build
            .action_cache_checker
            .get_total_cache_check_semaphore_wait_millis()
            >= 2,
        "wait total {} ms",
        build
            .action_cache_checker
            .get_total_cache_check_semaphore_wait_millis()
    );
    assert_eq!(
        build
            .executor
            .cache_hit_semaphore()
            .map(|semaphore| semaphore.available_permits()),
        Some(processors)
    );
}
