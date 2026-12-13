//! The action execution permit of `ActionExecutionFunction`'s execution block
//! (ActionExecutionFunction.java:340-368) at `--jobs=1`, where a block that waits while it holds
//! the only permit hangs the build (review docs/reviews/2026-12-13-engine-diff-57i-recheck1.md,
//! N1).
//!
//! Java's block never waits for another node: a request for a dep that is not done returns null,
//! the function returns and its `finally` gives the permit back, and the restarted function takes
//! it again. The shared action whose primary is not done depends on the completion future and
//! restarts the same way (ActionExecutionState.java:115). So Java finishes each build below, and
//! never runs more than `--jobs` actions at once. No JUnit class at the pin builds these graphs
//! (Java's restarts make them unremarkable); the expectations are those two facts of the Java.
//!
//! Before (f16ce89e, the permit held for the whole block): each test hangs and fails at its
//! timeout.

use std::any::Any;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::Duration;

use blaze_actions::actions::action::{AbstractAction, ActionRef};
use blaze_actions::actions::action_lookup::ActionLookupKey;
use blaze_actions::actions::platform_info::empty_platform_info;
use blaze_actions::{Action, RootType};
use blaze_actions::{ActionLookupData, ActionLookupKeyRef, ActionOwner, Artifact, ArtifactRoot};
use blaze_cmdline::Label;
use blaze_collect::{NestedSet, NestedSetBuilder};
use blaze_events::location::Location;
use blaze_events::{EventKind, StoredEventHandler};
use blaze_exec::actions::action_execution::{ExecutableAction, register_executable_action};
use blaze_exec::actions::{ActionExecutionException, ActionResult};
use blaze_exec::exec::action_execution_context::ActionExecutionContext;
use blaze_sky_exec::analysis_seam::{ActionLookupValue, AnalysisSeam, ConfiguredTargetView};
use blaze_sky_exec::keys::ActionExecutionKey;
use blaze_sky_exec::skyframe_action_executor::{
    ActionCacheSetup, ActionContexts, OutputPermissions, SkyframeActionExecutor,
    SkyframeActionExecutorConfig,
};
use blaze_skyframe::{
    ComputeError, Environment, EvaluationContext, EvaluationResult, EvaluatorBuilder, SkyKey,
};
use blaze_vfs::{DigestHashFunction, FileSystemExt, Path, UnixFileSystem};
use indexmap::IndexMap;
use parking_lot::Mutex;

/// How long a build may take before the test calls it a hang.
const HANG: Duration = Duration::from_secs(60);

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

#[derive(Debug)]
struct Target(Vec<ActionRef>);

impl ActionLookupValue for Target {
    fn get_actions(&self) -> &[ActionRef] {
        &self.0
    }
}

/// The analysis side: the actions of each target. ACTION_EXECUTION roots need nothing else.
struct Seam(IndexMap<ActionLookupKeyRef, Arc<Target>>);

impl AnalysisSeam for Seam {
    fn get_top_level_aspects(
        &self,
        key: &ActionLookupKeyRef,
        _env: &mut Environment<'_>,
    ) -> Result<
        Option<Vec<Arc<dyn blaze_sky_exec::analysis_seam::ConfiguredAspectView>>>,
        ComputeError,
    > {
        unreachable!("the test seam (action execution only): no top-level aspects ({key})")
    }

    fn get_configured_aspect(
        &self,
        key: &ActionLookupKeyRef,
        _env: &mut Environment<'_>,
    ) -> Result<Option<Arc<dyn blaze_sky_exec::analysis_seam::ConfiguredAspectView>>, ComputeError>
    {
        unreachable!("the test seam (action execution only): no aspects ({key})")
    }

    fn announce_top_level_configured_target_analyzed(
        &self,
        _configured_target: &Arc<dyn ConfiguredTargetView>,
        _post_target_configured: bool,
        _env: &mut Environment<'_>,
    ) -> Result<Option<Arc<dyn blaze_events::Postable>>, ComputeError> {
        unreachable!("the test seam (action execution only): no build driver")
    }

    fn announce_top_level_aspect_analyzed(
        &self,
        _key: &blaze_sky_exec::keys::BuildDriverKey,
        _env: &mut Environment<'_>,
    ) -> Result<Option<()>, ComputeError> {
        unreachable!("the test seam (action execution only): no build driver")
    }

    fn determine_test_type(
        &self,
        _configured_target: &Arc<dyn ConfiguredTargetView>,
        _env: &mut Environment<'_>,
    ) -> blaze_sky_exec::keys::TestType {
        unreachable!("the test seam (action execution only): no build driver")
    }

    fn is_configured_target_compatible(
        &self,
        _configured_target: &Arc<dyn ConfiguredTargetView>,
        _is_explicitly_requested: bool,
        _skip_incompatible_explicit_targets: bool,
        _checked_for_platform_compatibility: &mut bool,
        _env: &mut Environment<'_>,
    ) -> Result<Option<bool>, ComputeError> {
        unreachable!("the test seam (action execution only): no build driver")
    }

    fn top_level_target_skipped_event(
        &self,
        _configured_target: &Arc<dyn ConfiguredTargetView>,
    ) -> Arc<dyn blaze_events::Postable> {
        unreachable!("the test seam (action execution only): no build driver")
    }

    fn get_action_lookup_value(
        &self,
        key: &ActionLookupKeyRef,
        _env: &mut Environment<'_>,
    ) -> Result<Option<Arc<dyn ActionLookupValue>>, ComputeError> {
        Ok(Some(self.0[key].clone() as Arc<dyn ActionLookupValue>))
    }

    fn get_configured_target(
        &self,
        key: &ActionLookupKeyRef,
        _env: &mut Environment<'_>,
    ) -> Result<Option<Arc<dyn ConfiguredTargetView>>, ComputeError> {
        unreachable!("the test seam (action execution only): no configured target ({key})")
    }
}

/// What the probe actions of one test saw.
#[derive(Default)]
struct Probe {
    /// Probe actions inside their discovery or execution now.
    running: AtomicI32,
    /// The most that were at once.
    max_running: AtomicI32,
    /// "discover <name>" and "execute <name>", in order.
    log: Mutex<Vec<String>>,
}

impl Probe {
    fn run(&self, what: String) {
        self.log.lock().push(what);
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_running.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(100));
        self.running.fetch_sub(1, Ordering::SeqCst);
    }

    fn index_of(&self, entry: &str) -> Option<usize> {
        self.log.lock().iter().position(|e| e == entry)
    }
}

/// An action that writes its output. When `discovers`, its input discovery returns
/// `discovered` (requested inside the block, as `CppCompileAction`'s discovered modules are) and
/// its execution sets its inputs to `inputs_after_execution` (requested by the postprocessing,
/// as the inputs a `.d` file names are). With `fail`, its execution fails.
#[derive(Debug)]
struct ProbeAction {
    base: AbstractAction,
    name: String,
    key: String,
    out: Artifact,
    discovers: bool,
    discovered: Vec<Artifact>,
    inputs_after_execution: Vec<Artifact>,
    fail: bool,
    inputs_discovered: Mutex<bool>,
    #[allow(dead_code)]
    probe: ProbeRef,
}

/// The probe of an action, shown by name only.
#[derive(Clone)]
struct ProbeRef(Arc<Probe>);

impl fmt::Debug for ProbeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Probe")
    }
}

fn set_of(artifacts: &[Artifact]) -> NestedSet<Artifact> {
    let mut b = NestedSetBuilder::stable_order();
    for a in artifacts {
        b.add(a.clone());
    }
    b.build()
}

impl Action for ProbeAction {
    // PORT: no Java counterpart (a Blaze test fake with no Java class; the name is the Rust type).
    fn java_class_name(&self) -> &'static str {
        "action_execution_permit_test::ProbeAction"
    }
    fn abstract_action(&self) -> &AbstractAction {
        &self.base
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn get_mnemonic(&self) -> String {
        "Probe".to_string()
    }
    fn compute_key(
        &self,
        _action_key_context: &blaze_actions::actions::action_key_context::ActionKeyContext,
        _input_metadata_provider: Option<
            &dyn blaze_actions::actions::action::InputMetadataProvider,
        >,
        fp: &mut blaze_util::Fingerprint,
    ) -> Result<(), blaze_actions::actions::action::ComputeKeyError> {
        fp.add_string(&self.key);
        Ok(())
    }
    fn discovers_inputs(&self) -> bool {
        self.discovers
    }
    fn inputs_discovered(&self) -> bool {
        *self.inputs_discovered.lock()
    }
    fn set_inputs_discovered(&self, inputs_discovered: bool) {
        *self.inputs_discovered.lock() = inputs_discovered;
    }
    fn get_allowed_derived_inputs(&self) -> NestedSet<Artifact> {
        let mut all = self.discovered.clone();
        all.extend(self.inputs_after_execution.iter().cloned());
        set_of(&all)
    }
    /// None: the inputs change during discovery and execution, and two shared copies compare
    /// their mandatory inputs while the primary runs.
    fn get_mandatory_inputs(&self) -> NestedSet<Artifact> {
        set_of(&[])
    }
}

impl ExecutableAction for ProbeAction {
    fn discover_inputs(
        &self,
        _ctx: &dyn ActionExecutionContext,
    ) -> Result<Option<NestedSet<Artifact>>, ActionExecutionException> {
        self.probe.0.run(format!("discover {}", self.name));
        let discovered = set_of(&self.discovered);
        self.update_inputs(discovered.clone());
        Ok(Some(discovered))
    }

    fn execute(
        &self,
        _ctx: &dyn ActionExecutionContext,
    ) -> Result<ActionResult, ActionExecutionException> {
        self.probe.0.run(format!("execute {}", self.name));
        if self.fail {
            let message = format!("{} failed on purpose", self.name);
            let detail = blaze_protos::failure_details::FailureDetail {
                message: message.clone(),
                category: Some(
                    blaze_protos::failure_details::failure_detail::Category::Execution(
                        blaze_protos::failure_details::Execution {
                            code: blaze_protos::failure_details::execution::Code::NonActionExecutionFailure
                                as i32,
                        },
                    ),
                ),
            };
            return Err(ActionExecutionException::new(
                message,
                Some(self),
                false,
                detail,
            ));
        }
        let out_path = self.out.get_path();
        let path = out_path.get_path_string().to_string();
        std::fs::create_dir_all(std::path::Path::new(&path).parent().unwrap()).unwrap();
        std::fs::write(&path, &self.name).unwrap();
        if self.discovers && !self.inputs_after_execution.is_empty() {
            self.update_inputs(set_of(&self.inputs_after_execution));
        }
        Ok(ActionResult::empty())
    }
}

fn owner(label: &str) -> ActionOwner {
    ActionOwner::create_dummy(
        Some(Label::parse_canonical(label).unwrap()),
        Location::from_file_line_column("/ws/BUILD", 1, 1),
        "genrule rule",
        "k8-fastbuild",
        "abc",
        None,
        false,
        Some(empty_platform_info()),
        Vec::new(),
        IndexMap::new(),
    )
}

/// One temporary exec root and the probe of its actions.
struct Fixture {
    _dir: tempfile::TempDir,
    exec_root: Path,
    probe: Arc<Probe>,
    targets: IndexMap<ActionLookupKeyRef, Vec<ActionRef>>,
}

/// What one action of [`Fixture::action`] is.
#[derive(Default)]
struct Spec<'a> {
    key: Option<&'a str>,
    discovered: &'a [Artifact],
    inputs_after_execution: &'a [Artifact],
    fail: bool,
}

impl Fixture {
    fn new() -> Fixture {
        register_executable_action::<ProbeAction>();
        blaze_exec::analysis::actions::register();
        let dir = tempfile::tempdir().unwrap();
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        let exec_root = fs
            .get_path(dir.path().to_str().unwrap())
            .get_child("execroot");
        exec_root.create_directory_and_parents().unwrap();
        Fixture {
            _dir: dir,
            exec_root,
            probe: Arc::default(),
            targets: IndexMap::new(),
        }
    }

    fn lookup_key(label: &str) -> ActionLookupKeyRef {
        ActionLookupKeyRef::new(Key(label.to_string()))
    }

    /// `bazel-out/k8-fastbuild/bin/<name>`, owned by the target `label`.
    fn output(&self, label: &str, name: &str) -> Artifact {
        let root = ArtifactRoot::as_derived_root(
            &self.exec_root,
            RootType::OUTPUT,
            &["bazel-out", "k8-fastbuild", "bin"],
        );
        let exec_path = root.get_exec_path().get_relative_str(name);
        Artifact::create_derived_artifact(root, exec_path, Self::lookup_key(label))
    }

    /// Adds a probe action named `name` of the target `label` writing `out`.
    fn action(&mut self, label: &str, name: &str, out: &Artifact, spec: Spec<'_>) {
        let key = Self::lookup_key(label);
        let actions = self.targets.entry(key.clone()).or_default();
        out.set_generating_action_key(ActionLookupData::create(key, actions.len() as i32));
        let discovers = !spec.discovered.is_empty() || !spec.inputs_after_execution.is_empty();
        actions.push(Arc::new(ProbeAction {
            base: AbstractAction::new(owner(label), set_of(&[]), [out.clone()]),
            name: name.to_string(),
            key: spec.key.unwrap_or(name).to_string(),
            out: out.clone(),
            discovers,
            discovered: spec.discovered.to_vec(),
            inputs_after_execution: spec.inputs_after_execution.to_vec(),
            fail: spec.fail,
            inputs_discovered: Mutex::new(false),
            probe: ProbeRef(self.probe.clone()),
        }));
    }

    /// An executor prepared for one build with `--jobs=1`.
    fn one_job_executor(&self, events: &Arc<StoredEventHandler>) -> Arc<SkyframeActionExecutor> {
        let mut contexts = ActionContexts::default();
        for (type_id, ctx) in blaze_exec::analysis::actions::default_action_contexts("_main") {
            contexts.register_raw(type_id, ctx);
        }
        let parent = self.exec_root.get_parent_directory().unwrap();
        let executor = SkyframeActionExecutor::new_unprepared(SkyframeActionExecutorConfig {
            exec_root: self.exec_root.clone(),
            action_out_dir: parent.get_child("action_outs"),
            external_directory: parent.get_child("external"),
            reporter: events.clone(),
            contexts: ActionContexts::default(),
            client_env: IndexMap::new(),
            keep_going: false,
            verbose_failures: false,
            output_permissions: OutputPermissions::READONLY,
        })
        .with_jobs(1);
        executor.prepare_for_execution(contexts, ActionCacheSetup::disabled());
        Arc::new(executor)
    }

    /// Evaluates the generating actions of `outputs` in one evaluation with `executor`; panics if
    /// it does not end within [`HANG`].
    fn build(
        &self,
        executor: &Arc<SkyframeActionExecutor>,
        events: &Arc<StoredEventHandler>,
        outputs: &[&Artifact],
    ) -> EvaluationResult {
        let seam = Seam(
            self.targets
                .iter()
                .map(|(k, a)| (k.clone(), Arc::new(Target(a.clone()))))
                .collect(),
        );
        let roots: Vec<SkyKey> = outputs
            .iter()
            .map(|o| SkyKey::new(ActionExecutionKey(o.get_generating_action_key().clone())))
            .collect();
        let (executor, events) = (executor.clone(), events.clone());
        let root = self.exec_root.get_parent_directory().unwrap();
        let workspace = self.exec_root.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // ACTION_EXECUTION reads BUILD_ID; the loading functions as the other tests of this
            // crate register them.
            let config =
                blaze_sky_loading::skyframe_executor::LoadingFunctionsConfig::for_bazel_default(
                    blaze_sky_loading::directories::LoadingDirectories {
                        workspace,
                        output_base: root.get_child("output_base"),
                        install_base: root.get_child("install_base"),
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
                Arc::new(seam),
                None,
            )
            .build();
            let ctx = EvaluationContext {
                keep_going: false,
                event_handler: events,
                ..EvaluationContext::default()
            };
            let _ = tx.send(evaluator.evaluate(&roots, &ctx).unwrap());
        });
        rx.recv_timeout(HANG).unwrap_or_else(|_| {
            panic!(
                "the build did not end within {HANG:?} (a hang); probe log: {:?}",
                self.probe.log.lock()
            )
        })
    }
}

/// An action whose input discovery returns another action's output, which has not been built:
/// the request inside the block evaluates that action, which needs the only permit. Java's
/// request returns null and the function restarts after the dep is built, so the build finishes
/// with one action at a time.
#[test]
fn request_inside_the_block_at_one_job_finishes_with_one_running_action() {
    let mut f = Fixture::new();
    let header = f.output("//pkg:gen", "pkg/gen.h");
    let object = f.output("//pkg:compile", "pkg/compile.o");
    f.action("//pkg:gen", "gen", &header, Spec::default());
    f.action(
        "//pkg:compile",
        "compile",
        &object,
        Spec {
            discovered: std::slice::from_ref(&header),
            ..Spec::default()
        },
    );
    let events = Arc::new(StoredEventHandler::new());
    let executor = f.one_job_executor(&events);
    let result = f.build(&executor, &events, &[&object]);
    assert!(!result.has_error(), "{:?}", result.error_map());
    assert_eq!(
        *f.probe.log.lock(),
        ["discover compile", "execute gen", "execute compile"]
    );
    assert_eq!(f.probe.max_running.load(Ordering::SeqCst), 1);
}

/// Two shared actions (one primary output, two owners). The primary's postprocessing requests
/// an input its execution found, which another action builds; meanwhile the other copy runs its
/// block and finds the primary not done. Java's copy depends on the primary's completion future
/// and restarts (ActionExecutionState.java:107-120), giving the permit back; here it waits for
/// the primary, and must not hold the only permit while it waits, or the primary, which takes it
/// again after its request, never ends. Builds repeat until the copy was seen waiting, which
/// needs the copy's block to begin before the late input's action runs.
#[test]
fn shared_action_waiting_for_its_primary_gives_the_permit_back() {
    let mut waited = 0;
    for attempt in 0..20 {
        let mut f = Fixture::new();
        let late = f.output("//pkg:late", "pkg/late.h");
        let out_a = f.output("//pkg:a", "pkg/shared.o");
        let out_b = f.output("//pkg:b", "pkg/shared.o");
        f.action("//pkg:late", "late", &late, Spec::default());
        for (label, name, out) in [("//pkg:a", "a", &out_a), ("//pkg:b", "b", &out_b)] {
            f.action(
                label,
                name,
                out,
                Spec {
                    key: Some("shared"),
                    inputs_after_execution: std::slice::from_ref(&late),
                    ..Spec::default()
                },
            );
        }
        let events = Arc::new(StoredEventHandler::new());
        let executor = f.one_job_executor(&events);
        let result = f.build(&executor, &events, &[&out_a, &out_b]);
        assert!(
            !result.has_error(),
            "attempt {attempt}: {:?}",
            result.error_map()
        );
        assert_eq!(
            f.probe.max_running.load(Ordering::SeqCst),
            1,
            "attempt {attempt}"
        );
        let late_index = f.probe.index_of("execute late").expect("late was built");
        let (primary, copy) = if f.probe.index_of("execute a").is_some() {
            ("a", "b")
        } else {
            ("b", "a")
        };
        assert!(
            f.probe.index_of(&format!("execute {copy}")).is_none(),
            "attempt {attempt}: both copies executed: {:?}",
            f.probe.log.lock()
        );
        assert!(f.probe.index_of(&format!("execute {primary}")).unwrap() < late_index);
        // The copy discovers right before it looks at the primary: before the late input's
        // action ran, the primary was not done.
        if f.probe.index_of(&format!("discover {copy}")).unwrap() < late_index {
            waited += 1;
            if waited == 3 {
                return;
            }
        }
    }
    panic!("the copy was seen waiting for its primary in {waited} of 20 builds, not 3");
}

/// The dep requested inside the block fails: the request gives the permit back, the dep's action
/// fails, the request takes the permit again (or, interrupted by the failing build, does not),
/// and the block ends. The permit count is right afterwards: a second build with the same
/// executor runs two actions one at a time, and finishes.
#[test]
fn dep_failing_during_a_request_inside_the_block_leaves_the_permit_count_right() {
    let mut f = Fixture::new();
    let header = f.output("//pkg:gen", "pkg/gen.h");
    let object = f.output("//pkg:compile", "pkg/compile.o");
    let one = f.output("//pkg:one", "pkg/one.txt");
    let two = f.output("//pkg:two", "pkg/two.txt");
    f.action(
        "//pkg:gen",
        "gen",
        &header,
        Spec {
            fail: true,
            ..Spec::default()
        },
    );
    f.action(
        "//pkg:compile",
        "compile",
        &object,
        Spec {
            discovered: std::slice::from_ref(&header),
            ..Spec::default()
        },
    );
    f.action("//pkg:one", "one", &one, Spec::default());
    f.action("//pkg:two", "two", &two, Spec::default());
    let events = Arc::new(StoredEventHandler::new());
    let executor = f.one_job_executor(&events);
    let result = f.build(&executor, &events, &[&object]);
    assert!(result.has_error());
    let errors: Vec<String> = events
        .get_events()
        .iter()
        .filter(|e| e.get_kind() == EventKind::Error)
        .map(|e| e.get_message().to_string())
        .collect();
    assert!(
        errors.iter().any(|e| e.contains("gen failed on purpose")),
        "{errors:?}"
    );
    assert!(f.probe.index_of("execute compile").is_none());

    f.probe.max_running.store(0, Ordering::SeqCst);
    let result = f.build(&executor, &events, &[&one, &two]);
    assert!(!result.has_error(), "{:?}", result.error_map());
    assert!(f.probe.index_of("execute one").is_some());
    assert!(f.probe.index_of("execute two").is_some());
    assert_eq!(f.probe.max_running.load(Ordering::SeqCst), 1);
}

/// No external repository (the loading functions need one).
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
