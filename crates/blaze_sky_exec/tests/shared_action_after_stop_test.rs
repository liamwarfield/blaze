//! A shared action's copy that waits for its primary and wakes after the evaluation stopped
//! (engine erratum 15, section 3). Blaze-only test: no JUnit class at the pin times this
//! schedule.
//!
//! Java's copy does not wait: it depends on the primary's completion future and returns null
//! (ActionExecutionState.java:115-127). The future's completion enqueues its restart
//! (NodeEntryVisitor.java:161-169), which never starts once the evaluation prevents new
//! evaluations (NodeEntryVisitor.java:234-238) or the visitor blocks new actions
//! (AbstractQueueVisitor.java:429-433). So after the stop the copy never reads the primary's
//! result and posts no `SharedActionEvent` (ActionExecutionState.java:139).
//!
//! The window between the stop (`aborting`) and the interrupt of the in-flight jobs is opened by
//! a server-log sink: the engine logs "Aborting evaluation while evaluating <key>" for the first
//! error of a no-keep-going evaluation after it set `aborting` and before it interrupts the jobs
//! (blaze_skyframe evaluator.rs, AbstractParallelEvaluator.java:522). The sink is set once per
//! process, so this test has a binary of its own.

use std::any::Any;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Condvar, OnceLock};
use std::time::{Duration, Instant};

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
use blaze_sky_exec::events::SharedActionEvent;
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
    /// Its execution blocks (not interruptibly) until the gate opens.
    gate: Option<Arc<Gate>>,
    /// Its execution sleeps this long first.
    delay: Duration,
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
        std::thread::sleep(self.delay);
        if let Some(gate) = &self.gate {
            gate.wait_open();
        }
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
        self.probe
            .0
            .log
            .lock()
            .push(format!("executed {}", self.name));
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
    gate: Option<Arc<Gate>>,
    delay: Duration,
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
            gate: spec.gate,
            delay: spec.delay,
            inputs_discovered: Mutex::new(false),
            probe: ProbeRef(self.probe.clone()),
        }));
    }

    /// An executor prepared for one build with `--jobs=<jobs>`.
    fn executor(&self, events: &Arc<StoredEventHandler>, jobs: i32) -> Arc<SkyframeActionExecutor> {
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
        .with_jobs(jobs);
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

/// A latch that, once open, stays open. Its wait does not end on an interrupt, so the primary
/// finishes after the stop as an action that is not interruptible would.
#[derive(Debug, Default)]
struct Gate {
    open: std::sync::Mutex<bool>,
    changed: Condvar,
}

impl Gate {
    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.changed.notify_all();
    }

    fn wait_open(&self) {
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.changed.wait(open).unwrap();
        }
    }
}

/// What the server-log sink works with: the primary's gate, the probe log and the build's posts.
struct StopWindow {
    gate: Arc<Gate>,
    probe: Arc<Probe>,
    events: Arc<StoredEventHandler>,
    /// The sink saw the record of the failing action's abort.
    fired: AtomicBool,
    /// The primary did not finish within [`PRIMARY_BOUND`] after the gate opened.
    primary_bound_hit: AtomicBool,
}

static STOP_WINDOW: OnceLock<StopWindow> = OnceLock::new();

/// How long the sink waits for the primary to finish once it opened the gate.
const PRIMARY_BOUND: Duration = Duration::from_secs(10);

/// How long the sink then holds the window open for the copy to wake and post its
/// `SharedActionEvent`. It bounds a wait for something that must not happen once the fix is in,
/// so it is not a failure bound: on a fixed tree the sink always waits the full grace, which makes
/// the test about 2 s slower on purpose. Nothing the fixture can see marks the copy's thread
/// leaving its wait (the fixed copy returns `Interrupted` without a post, a probe entry or an
/// event), so the grace is a time.
///
/// Why 2 s is enough: from the primary's result to the post, the copy needs only CPU and no
/// I/O. The helper thread of `wait_for_shared_result` wakes from `OnceLock::wait` and notifies,
/// the copy's thread wakes and takes its permit again (free: at `--jobs=4` at most the primary
/// and the failing action held one, and both are done here), then it transforms the primary's
/// result in memory and posts to the `StoredEventHandler`. The sink holds no lock any of these
/// steps take. That is two thread wake-ups and a few short mutex sections. On a loaded machine
/// each wake waits at most a few scheduler periods, and under the agents' CPU quota at most a
/// few 100 ms quota periods, so 2 s leaves over ten times the margin. The sink prints the time it
/// saw on the tree (the before-run), so the margin is on record.
const COPY_GRACE: Duration = Duration::from_secs(2);

fn shared_action_events(events: &StoredEventHandler) -> usize {
    events
        .get_posts()
        .iter()
        .filter(|p| (&***p as &dyn std::any::Any).is::<SharedActionEvent>())
        .count()
}

/// The server-log sink: on the abort record of `//stop:fail` (logged after `aborting` is set and
/// before the in-flight jobs are interrupted), it lets the primary finish and gives the waiting
/// copy time to wake, all inside the window.
fn sink(
    _level: blaze_util::server_logger::Level,
    _class: &str,
    _method: &str,
    message: &str,
    _cause: Option<&str>,
) {
    if !(message.starts_with("Aborting evaluation while evaluating")
        && message.contains("//stop:fail"))
    {
        return;
    }
    let Some(window) = STOP_WINDOW.get() else {
        return;
    };
    window.fired.store(true, Ordering::SeqCst);
    window.gate.open();
    let start = Instant::now();
    while !window
        .probe
        .log
        .lock()
        .iter()
        .any(|e| e == "executed a" || e == "executed b")
    {
        if start.elapsed() > PRIMARY_BOUND {
            window.primary_bound_hit.store(true, Ordering::SeqCst);
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let start = Instant::now();
    while shared_action_events(&window.events) == 0 && start.elapsed() < COPY_GRACE {
        std::thread::sleep(Duration::from_millis(5));
    }
    if shared_action_events(&window.events) > 0 {
        eprintln!(
            "the copy posted its SharedActionEvent {:?} after the primary finished",
            start.elapsed()
        );
    }
}

/// Two shared actions (one primary output, two owners) and a third action that fails, in one
/// no-keep-going evaluation at `--jobs=4`. The primary executes and blocks on the gate; the copy
/// finds it not done and waits; the third action fails after a delay. Inside the window between
/// the stop and the interrupt of the jobs, the primary finishes. The copy must not go on with
/// the primary's result: Java's copy has no restart after the stop, so no `SharedActionEvent` is
/// posted.
#[test]
fn shared_copy_woken_after_the_stop_does_not_go_on() {
    blaze_util::server_logger::set_sink(sink);
    let mut f = Fixture::new();
    let gate = Arc::new(Gate::default());
    let out_a = f.output("//pkg:a", "pkg/shared.o");
    let out_b = f.output("//pkg:b", "pkg/shared.o");
    let out_fail = f.output("//stop:fail", "stop/fail.txt");
    for (label, name, out) in [("//pkg:a", "a", &out_a), ("//pkg:b", "b", &out_b)] {
        f.action(
            label,
            name,
            out,
            Spec {
                key: Some("shared"),
                gate: Some(gate.clone()),
                ..Spec::default()
            },
        );
    }
    f.action(
        "//stop:fail",
        "fail",
        &out_fail,
        Spec {
            fail: true,
            delay: Duration::from_secs(1),
            ..Spec::default()
        },
    );
    let events = Arc::new(StoredEventHandler::new());
    assert!(
        STOP_WINDOW
            .set(StopWindow {
                gate: gate.clone(),
                probe: f.probe.clone(),
                events: events.clone(),
                fired: AtomicBool::new(false),
                primary_bound_hit: AtomicBool::new(false),
            })
            .is_ok(),
        "one test per process sets the window"
    );
    let executor = f.executor(&events, 4);
    let result = f.build(&executor, &events, &[&out_a, &out_b, &out_fail]);
    // Whatever happened, the gate is open now (a build that ended without the record).
    gate.open();
    let window = STOP_WINDOW.get().unwrap();

    assert!(result.has_error());
    let errors: Vec<String> = events
        .get_events()
        .iter()
        .filter(|e| e.get_kind() == EventKind::Error)
        .map(|e| e.get_message().to_string())
        .collect();
    assert!(
        errors.iter().any(|e| e.contains("fail failed on purpose")),
        "{errors:?}"
    );
    assert!(
        window.fired.load(Ordering::SeqCst),
        "the abort record of //stop:fail was not logged; probe log: {:?}",
        f.probe.log.lock()
    );
    assert!(
        !window.primary_bound_hit.load(Ordering::SeqCst),
        "the primary did not finish within {PRIMARY_BOUND:?} of the gate opening; probe log: {:?}",
        f.probe.log.lock()
    );
    let executed: Vec<String> = f
        .probe
        .log
        .lock()
        .iter()
        .filter(|e| *e == "execute a" || *e == "execute b")
        .cloned()
        .collect();
    assert_eq!(executed.len(), 1, "both copies executed: {executed:?}");
    assert_eq!(
        shared_action_events(&events),
        0,
        "the copy went on with the primary's result after the stop; probe log: {:?}",
        f.probe.log.lock()
    );
}
