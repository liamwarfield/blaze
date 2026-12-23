//! Port of `RewindingTest` (src/test/java/com/google/devtools/build/lib/skyframe/rewinding/
//! RewindingTest.java, with its `RewindingTestsHelper`): every case is a
//! `BuildIntegrationTestCase` whose spawns the test controls (a `ControllableActionStrategyModule`
//! wrapping the `remote` and `standalone` strategies loses inputs on cue) and whose Skyframe graph
//! it watches (a `NotifyingHelper` listener collecting the keys marked dirty for rewinding).
//!
//! Java runs each case with every combination of `--track_incremental_state`, `--keep_going` and
//! `--experimental_merged_skyframe_analysis_execution` (`@TestParameter`s of the class); here each
//! test function runs its case for the eight combinations in turn, each on a new fixture.
//!
//! The cases use Bazel's remote worker through the harness's `WorkerInstance`
//! (`blaze_buildtool_testing::worker_instance`, Java's `IntegrationTestUtils.WorkerInstance`).
//!
//! Covered elsewhere as well: `generatedHeaderRewound_lostInInputDiscovery` and
//! `ineffectiveRewindingResultsInLostInputTooManyTimes` in the `ActionExecutionFunction` fixture
//! (`action_execution_function.rs`, same names), the engine cases in blaze_skyframe
//! (`rewinding_evaluator_test.rs`), and the end-to-end tests with a lost remote blob in
//! `crates/blaze/tests/rewind_lost_inputs_test.rs`.

use std::path::PathBuf;
use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_buildtool_testing::action_event_recorder::ActionEventRecorder;
use blaze_buildtool_testing::lost_important_output_handler_module::LostImportantOutputHandlerModule;
use blaze_buildtool_testing::spawn_controller::{
    ControllableActionStrategyModule, ExecResult, SpawnController,
};
use blaze_buildtool_testing::worker_instance::{WorkerInstance, create_worker};
use blaze_events::EventKind;
use blaze_exec::actions::file_artifact_value::FileArtifactValue;
use blaze_exec::actions::{ActionInputRef, LostArtifacts, LostInputsExecException, Spawn};
use blaze_exec::exec::action_execution_context::ActionExecutionContext;
use blaze_sky_exec::keys::{ActionExecutionKey, ArtifactNestedSetKey};
use blaze_skyframe::graph_listener::{Context, EventType, Order};
use blaze_skyframe::{DirtyType, SkyKey};
use parking_lot::Mutex;

// -------------------------------------------------------------------------------------------
// The remote worker (Java: `@ClassRule WorkerInstance worker = IntegrationTestUtils.createWorker()`).

/// The class's worker: Java's `@ClassRule @Rule` field, started once for the class and `reset()`
/// after each test.
///
/// PORT: Rust tests have no class rules: each test function starts its own worker, and resets it
/// after each parameter combination (each of which is one test in Java). The test functions of
/// this binary run in parallel threads but their fixtures are serialized; the worker takes
/// [`ONE_WORKER`] first, so only one worker (a JVM) is alive at a time. The lock is the last
/// field, so it is released after the instance's drop has stopped the worker.
struct Worker {
    instance: WorkerInstance,
    _one_worker: parking_lot::MutexGuard<'static, ()>,
}

static ONE_WORKER: Mutex<()> = Mutex::new(());

impl Worker {
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:64 RewindingTest.worker
    fn start() -> Worker {
        let one_worker = ONE_WORKER.lock();
        // IntegrationTestUtils.createWorker()
        let mut instance = create_worker(&[]);
        instance
            .start()
            .unwrap_or_else(|e| panic!("worker start: {e}"));
        Worker {
            instance,
            _one_worker: one_worker,
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:261 WorkerInstance.getPort
    fn port(&self) -> u16 {
        self.instance.get_port()
    }
}

// -------------------------------------------------------------------------------------------
// RewindingTest's setup.

/// One test instance: Java's `RewindingTest` object for one combination of the parameters.
struct RewindingTest {
    test_case: BuildIntegrationTestCase,
    helper: RewindingTestsHelper,
    /// `keepGoing()`: the `--keep_going` of this instance.
    keep_going: bool,
}

/// Runs `case` for every combination of Java's three `@TestParameter`s, each on a new fixture.
fn for_each_parameter_combination(worker: &Worker, case: impl Fn(&mut RewindingTest)) {
    for track_incremental_state in [false, true] {
        for keep_going in [false, true] {
            for skymeld in [false, true] {
                eprintln!(
                    "RewindingTest[trackIncrementalState={track_incremental_state}, \
                     keepGoing={keep_going}, skymeld={skymeld}]"
                );
                let mut test =
                    RewindingTest::new(worker, track_incremental_state, keep_going, skymeld);
                case(&mut test);
                // The fixture's cleanup runs inside the test, before the rule's `reset()`.
                drop(test);
                // Java: src/test/java/com/google/devtools/build/lib/remote/util/IntegrationTestUtils.java:139 WorkerInstance.apply
                worker
                    .instance
                    .reset()
                    .unwrap_or_else(|e| panic!("worker reset: {e}"));
            }
        }
    }
}

impl RewindingTest {
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:70 RewindingTest.getRuntimeBuilder
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:103 RewindingTest.setupOptions
    fn new(
        worker: &Worker,
        track_incremental_state: bool,
        keep_going: bool,
        skymeld: bool,
    ) -> Self {
        let spawn_controller = SpawnController::new();
        let recorder = ActionEventRecorder::new();
        // PORT: RemoteModule, BlockWaitingModule, IncludeScanningModule and CredentialModule are
        // among Bazel's modules here.
        // RewindingTestsHelper.createLostOutputsModule(): new LostImportantOutputHandlerModule(this::toHex)
        let lost_outputs_module = Arc::new(LostImportantOutputHandlerModule::new(Arc::new(to_hex)));
        let mut test_case = BuildIntegrationTestCase::new_with_modules(vec![
            Arc::new(ControllableActionStrategyModule::new(
                spawn_controller.clone(),
                &["remote", "standalone"],
            )),
            lost_outputs_module.clone(),
            Arc::new(NoExternalRepositoriesModule),
        ]);
        test_case.add_options(&[
            "--enable_runfiles",
            "--spawn_strategy=remote",
            &format!("--remote_executor=grpc://localhost:{}", worker.port()),
            "--remote_download_regex=.*\\.inlined$",
            "--noexperimental_merged_skyframe_analysis_execution",
            "--rewind_lost_inputs",
            "--features=cc_include_scanning",
            "--experimental_remote_include_extraction_size_threshold=0",
            "--experimental_inmemory_dotincludes_files",
            "--experimental_remote_cache_eviction_retries=0",
            &format!("--track_incremental_state={track_incremental_state}"),
            &format!("--keep_going={keep_going}"),
            &format!("--experimental_merged_skyframe_analysis_execution={skymeld}"),
        ]);
        test_case.register_subscriber(recorder.clone());
        test_case.register_subscriber(Arc::new(OnTargetAnalyzed {
            skymeld,
            output_base: test_case.get_output_base().to_path_buf(),
            synchronized: Mutex::new(()),
        }));
        RewindingTest {
            test_case,
            keep_going,
            helper: RewindingTestsHelper {
                spawn_controller,
                recorder,
                lost_outputs_module,
            },
        }
    }
}

/// The anonymous module of Java's `getRuntimeBuilder`: disables external repositories so that
/// the executable rules register no `RepoMappingManifestAction`, which preserves the action graph
/// structure between Blaze and Bazel, which is important for this test's assertions.
///
/// As a result, external repositories are not symlinked under the execroot with Skymeld enabled;
/// see [`OnTargetAnalyzed`] for the symlink made by hand.
struct NoExternalRepositoriesModule;

impl blaze_runtime::module::OptionsSupplier for NoExternalRepositoriesModule {}

impl blaze_runtime::module::BlazeModule for NoExternalRepositoriesModule {
    fn name(&self) -> &'static str {
        "RewindingTest$1"
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:79 RewindingTest.getRuntimeBuilder
    fn workspace_init(
        &self,
        _directories: &blaze_runtime::directories::BlazeDirectories,
        builder: &mut blaze_runtime::workspace::WorkspaceBuilder,
    ) {
        builder.allow_external_repositories(false);
    }
}

/// `@Subscribe onTargetAnalyzed(TargetConfiguredEvent)`: with Skymeld, the symlink of
/// `external/bazel_tools` under the execroot, which `TopLevelTargetReadyForSymlinkPlanting` makes
/// when external repositories are allowed.
///
/// PORT: the event is Blaze's `TopLevelTargetConfiguredEvent` (the `TargetConfiguredEvent` that
/// `BuildDriverFunction.announceTopLevelConfiguredTargetAnalyzed` posts, whose class lives in
/// blaze_bep).
struct OnTargetAnalyzed {
    skymeld: bool,
    output_base: PathBuf,
    /// Guava's `EventBus` calls a `@Subscribe` method without `@AllowConcurrentEvents` for one
    /// event at a time (`SynchronizedSubscriber`); the targets are analyzed in parallel.
    synchronized: Mutex<()>,
}

impl blaze_events::EventBus for OnTargetAnalyzed {
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:124 RewindingTest.onTargetAnalyzed
    fn post(&self, event: Arc<dyn blaze_events::Postable>) {
        if !self.skymeld
            || blaze_sky_exec::events::downcast_event::<
                blaze_sky_top::build_view::TopLevelTargetConfiguredEvent,
            >(&event)
            .is_none()
        {
            return;
        }
        let _synchronized = self.synchronized.lock();
        // FileSystemUtils.ensureSymbolicLink(
        //     directories.getExecRoot(TestConstants.WORKSPACE_NAME).getRelative("external/bazel_tools"),
        //     getOutputBase().getRelative("external/bazel_tools"))
        let link = self.output_base.join("execroot/_main/external/bazel_tools");
        let target = self.output_base.join("external/bazel_tools");
        if std::fs::read_link(&link).is_ok_and(|existing| existing == target) {
            return;
        }
        let _ = std::fs::remove_file(&link);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
    }
}

// -------------------------------------------------------------------------------------------
// RewindingTestsHelper.

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:153 RewindingTestsHelper
struct RewindingTestsHelper {
    spawn_controller: Arc<SpawnController>,
    recorder: Arc<ActionEventRecorder>,
    lost_outputs_module: Arc<LostImportantOutputHandlerModule>,
}

/// A file digest as a hex string with its size (`hash/size`).
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:177 RewindingTestsHelper.toHex
fn to_hex(digest: &[u8], size: i64) -> String {
    let mut hex = String::new();
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    hex.push('/');
    hex.push_str(&size.to_string());
    hex
}

/// `SpawnInputUtils.getInputWithName(spawn, name)`: the first input whose exec path contains
/// `name`.
// Java: src/test/java/com/google/devtools/build/lib/testutil/SpawnInputUtils.java:33 SpawnInputUtils.getInputWithName
fn get_input_with_name(spawn: &dyn Spawn, name: &str) -> ActionInputRef {
    spawn
        .get_input_files()
        .to_list()
        .iter()
        .find(|input| input.0.get_exec_path_string().contains(name))
        .cloned()
        .unwrap_or_else(|| {
            panic!(
                "No spawn input with name {name} found in spawn {}",
                spawn.get_resource_owner().describe()
            )
        })
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:252 RewindingTestsHelper.getHexDigest
fn get_hex_digest(input: &ActionInputRef, context: &dyn ActionExecutionContext) -> String {
    let metadata = context
        .get_input_metadata_provider()
        .get_input_metadata(input)
        .unwrap_or_else(|e| panic!("IOException: {e}"))
        .unwrap_or_else(|| panic!("no metadata for {}", input.0.get_exec_path_string()));
    to_hex(metadata.get_digest().expect("digest"), metadata.get_size())
}

/// `createLostInputsExecException(context, lostInputs)`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:243 RewindingTestsHelper.createLostInputsExecException
fn create_lost_inputs_exec_exception(
    context: &dyn ActionExecutionContext,
    lost_inputs: &[ActionInputRef],
) -> ExecResult {
    let mut lost = LostArtifacts::default();
    for lost_input in lost_inputs {
        lost.by_digest
            .entry(get_hex_digest(lost_input, context))
            .or_default()
            .insert(lost_input.clone());
    }
    ExecResult::of_exception(LostInputsExecException::create(lost))
}

/// `createLostInputsExecException(spawn, context, lostInputNames...)`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:229 RewindingTestsHelper.createLostInputsExecException
fn create_lost_inputs_exec_exception_named(
    spawn: &dyn Spawn,
    context: &dyn ActionExecutionContext,
    lost_input_names: &[&str],
) -> ExecResult {
    let inputs: Vec<ActionInputRef> = lost_input_names
        .iter()
        .map(|name| get_input_with_name(spawn, name))
        .collect();
    create_lost_inputs_exec_exception(context, &inputs)
}

/// `latin1StringFromActionInput(context, input)`: only inputs ending in `.inlined` are fetched
/// eagerly (`--remote_download_regex`), so only they are guaranteed readable.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:320 RewindingTestsHelper.latin1StringFromActionInput
fn latin1_string_from_action_input(
    context: &dyn ActionExecutionContext,
    input: &ActionInputRef,
) -> String {
    let exec_path = input.0.get_exec_path_string();
    assert!(
        exec_path.ends_with(".inlined"),
        "Only inputs ending in .inlined are guaranteed readable. Tried to read: {exec_path}"
    );
    let path = context.get_input_path(&*input.0);
    let bytes = std::fs::read(path.get_path_string()).unwrap();
    bytes.iter().map(|b| *b as char).collect()
}

impl RewindingTestsHelper {
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:213 RewindingTestsHelper.getExecutedSpawnDescriptions
    fn get_executed_spawn_descriptions(&self) -> Vec<String> {
        self.spawn_controller.get_executed_spawn_descriptions()
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:221 RewindingTestsHelper.addSpawnShim
    fn add_spawn_shim(
        &self,
        spawn_description: &str,
        shim: impl FnOnce(&dyn Spawn, &dyn ActionExecutionContext) -> ExecResult + Send + 'static,
    ) {
        self.spawn_controller.add_spawn_shim(
            spawn_description,
            Box::new(
                move |spawn: &dyn Spawn, context: &dyn ActionExecutionContext| {
                    Ok(shim(spawn, context))
                },
            ),
        );
    }

    /// Injects a listener that collects keys rewound by rewinding into the returned list,
    /// starting with the next build. `ArtifactNestedSetKey` is not collected (its nested set may
    /// contain several paths to a lost artifact, any of which is a correct chain for rewinding).
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:267 RewindingTestsHelper.collectOrderedRewoundKeys
    fn collect_ordered_rewound_keys(
        &self,
        test_case: &BuildIntegrationTestCase,
    ) -> Arc<Mutex<Vec<SkyKey>>> {
        let rewound_keys: Arc<Mutex<Vec<SkyKey>>> = Arc::new(Mutex::new(Vec::new()));
        let collected = rewound_keys.clone();
        test_case.inject_listener_at_start_of_next_build(Arc::new(
            move |key: &SkyKey, event_type: EventType, order: Order, context: &Context| {
                if event_type == EventType::MarkDirty
                    && order == Order::After
                    && let Context::MarkDirtyAfter(after) = context
                    && after.dirty_type == DirtyType::Rewind
                    && after.actually_dirtied
                    // Ignore ArtifactNestedSetKey. See method doc.
                    && key.downcast::<ArtifactNestedSetKey>().is_none()
                {
                    collected.lock().push(key.clone());
                }
            },
        ));
        rewound_keys
    }

    /// Builds the genrule `//{pkg}:consume_output`, which must have `//{pkg}:output.inlined` as a
    /// `srcs` dep, and returns the contents of `output.inlined` read during its execution.
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:341 RewindingTestsHelper.buildAndGetOutput
    fn build_and_get_output(&self, pkg: &str, test_case: &mut BuildIntegrationTestCase) -> String {
        let invocation_output: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let output = invocation_output.clone();
        self.add_spawn_shim(
            &format!("Executing genrule //{pkg}:consume_output"),
            move |spawn, context| {
                let action_input = get_input_with_name(spawn, "output.inlined");
                *output.lock() = Some(latin1_string_from_action_input(context, &action_input));
                ExecResult::delegate()
            },
        );
        let result = test_case.build_target(&[&format!("//{pkg}:consume_output")]);
        assert!(
            result.is_success(),
            "build failed: {:?}",
            result.get_failure_detail()
        );
        invocation_output.lock().take().expect("consume_output ran")
    }
}

/// `assertOnlyActionsRewound(rewoundKeys)`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:285 RewindingTestsHelper.assertOnlyActionsRewound
fn assert_only_actions_rewound(rewound_keys: &[SkyKey]) {
    for key in rewound_keys {
        if key.downcast::<ArtifactNestedSetKey>().is_none() {
            assert!(
                key.downcast::<ActionExecutionKey>().is_some(),
                "{key:?} is not an action key"
            );
        }
    }
}

/// `rewoundArtifactOwnerLabels(rewoundKeys)`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:293 RewindingTestsHelper.rewoundArtifactOwnerLabels
fn rewound_artifact_owner_labels(rewound_keys: &[SkyKey]) -> Vec<String> {
    rewound_keys
        .iter()
        .filter_map(|k| k.downcast::<ActionExecutionKey>())
        .map(|k| k.0.get_label().expect("label").get_canonical_form())
        .collect()
}

/// Truth's `containsExactly(expected...)` (as multisets, any order).
fn assert_contains_exactly(actual: &[String], expected: &[&str]) {
    let mut actual_sorted: Vec<&str> = actual.iter().map(String::as_str).collect();
    let mut expected_sorted: Vec<&str> = expected.to_vec();
    actual_sorted.sort();
    expected_sorted.sort();
    assert_eq!(actual_sorted, expected_sorted, "actual: {actual:?}");
}

/// Truth's `containsExactly(expected...).inOrder()`.
fn assert_contains_exactly_in_order(actual: &[String], expected: &[&str]) {
    assert_eq!(actual, expected);
}

/// `assertContainsError(expected)`: an error event containing `expected`.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1250 BuildIntegrationTestCase.assertContainsError
fn assert_contains_error(test_case: &BuildIntegrationTestCase, expected: &str) {
    let events = test_case.events();
    assert!(
        events
            .iter()
            .any(|e| e.get_kind() == EventKind::Error && e.get_message().contains(expected)),
        "no error containing {expected:?} among {:?}",
        events.iter().map(|e| e.get_message()).collect::<Vec<_>>()
    );
}

/// `assertActionKey(skyKey, label, index)`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:305 RewindingTestsHelper.assertActionKey
fn assert_action_key(sky_key: &SkyKey, label: &str, index: i32) {
    let key = sky_key
        .downcast::<ActionExecutionKey>()
        .unwrap_or_else(|| panic!("{sky_key:?} is not an action key"));
    assert_eq!(
        key.0.get_label().expect("label").get_canonical_form(),
        label
    );
    assert_eq!(key.0.get_action_index(), index);
}

/// `setUpTreeArtifactPackage(testCase)`: a Starlark rule `make_cc` that makes a tree artifact
/// and a `cc_library` over it (one compile per file of the tree, then the links).
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:1448 RewindingTestsHelper.setUpTreeArtifactPackage
fn set_up_tree_artifact_package(test_case: &mut BuildIntegrationTestCase) {
    test_case.write(
        "tree/tree.bzl",
        &[
            "def _tree_impl(ctx):",
            "    tree_artifact = ctx.actions.declare_directory(ctx.attr.name + \"_dir.cc\")",
            "    ctx.actions.run_shell(",
            "        inputs = ctx.files.srcs,",
            "        outputs = [tree_artifact],",
            "        command = \"touch $1/file1.cc && touch $1/file2.cc\",",
            "        arguments = [tree_artifact.path],",
            "    )",
            "    return DefaultInfo(files = depset(direct = [tree_artifact]))",
            "",
            "tree = rule(",
            "    implementation = _tree_impl,",
            "    attrs = {\"srcs\": attr.label_list(allow_files = True)},",
            ")",
        ],
    );
    test_case.write(
        "tree/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "load(\":tree.bzl\", \"tree\")",
            "",
            "tree(",
            "    name = \"make_cc\",",
            "    srcs = [\"source_1.txt\"],",
            ")",
            "",
            "cc_library(",
            "    name = \"consumes_tree\",",
            "    srcs = [",
            "        \"source_2.cc\",",
            "        \":make_cc\",",
            "    ],",
            ")",
        ],
    );
    test_case.write("tree/source_1.txt", &["source_1"]);
    test_case.write("tree/source_2.cc", &["#define FOO"]);
    // Don't want to have to track inclusion extraction for tree file artifacts.
    test_case.add_options(&["--features=-cc_include_scanning"]);
}

/// `SpawnInputUtils.getTreeArtifactWithName(spawn, name)`.
// Java: src/test/java/com/google/devtools/build/lib/testutil/SpawnInputUtils.java:76 SpawnInputUtils.getTreeArtifactWithName
fn get_tree_artifact_with_name(spawn: &dyn Spawn, name: &str) -> ActionInputRef {
    let input = get_input_with_name(spawn, name);
    assert!(
        input.0.as_artifact().is_some_and(|a| a.is_tree_artifact()),
        "Expected spawn {} to have tree artifact input with name {name}, but it is: {}",
        spawn.get_resource_owner().describe(),
        input.0.get_exec_path_string()
    );
    input
}

/// `SpawnInputUtils.getExpandedToArtifact(name, expandableArtifact, spawn, context)`.
// Java: src/test/java/com/google/devtools/build/lib/testutil/SpawnInputUtils.java:87 SpawnInputUtils.getExpandedToArtifact
fn get_expanded_to_artifact(
    name: &str,
    expandable_artifact: &ActionInputRef,
    spawn: &dyn Spawn,
    context: &dyn ActionExecutionContext,
) -> ActionInputRef {
    context
        .get_input_metadata_provider()
        .get_tree_metadata(expandable_artifact)
        .expect("tree metadata")
        .get_children()
        .into_iter()
        .find(|artifact| artifact.0.get_exec_path_string().contains(name))
        .unwrap_or_else(|| {
            panic!(
                "No artifact expanded from {} with name {name} found in spawn {}",
                expandable_artifact.0.get_exec_path_string(),
                spawn.get_resource_owner().describe()
            )
        })
}

/// `assertArtifactKey(skyKey, path)`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:300 RewindingTestsHelper.assertArtifactKey
fn assert_artifact_key(sky_key: &SkyKey, path: &str) {
    let key = sky_key
        .downcast::<blaze_sky_exec::keys::ArtifactKey>()
        .unwrap_or_else(|| panic!("{sky_key:?} is not an artifact key"));
    assert_eq!(key.0.get_root_relative_path_string(), path);
}

/// `runTreeArtifactRewoundWhenTreeFilesLost` with its spawn-failed shim.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:1620 RewindingTestsHelper.runTreeArtifactRewoundWhenTreeFilesLost
fn run_tree_artifact_rewound_when_tree_files_lost(
    t: &mut RewindingTest,
    lost_tree_file_artifact_names: &'static [&'static str],
) {
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:1595 RewindingTestsHelper.getTreeArtifactRewoundWhenTreeFilesLostSpawnFailedShim
    let shim = move |spawn: &dyn Spawn, context: &dyn ActionExecutionContext| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:1606 RewindingTestsHelper.getTreeArtifactRewoundWhenTreeFilesLostTree
        let tree_artifact = get_tree_artifact_with_name(spawn, "make_cc_dir");
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:1610 RewindingTestsHelper.getTreeArtifactRewoundWhenTreeFilesLostInputs
        let lost_tree_file_artifacts: Vec<ActionInputRef> = lost_tree_file_artifact_names
            .iter()
            .map(|n| get_expanded_to_artifact(n, &tree_artifact, spawn, context))
            .collect();
        create_lost_inputs_exec_exception(context, &lost_tree_file_artifacts)
    };
    set_up_tree_artifact_package(&mut t.test_case);

    t.helper
        .add_spawn_shim("Linking tree/libconsumes_tree.so", shim);

    let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
    let result = t.test_case.build_target(&["//tree:consumes_tree"]);
    assert!(
        result.is_success(),
        "build failed: {:?}",
        result.get_failure_detail()
    );
    t.helper.spawn_controller.verify_all_shims_consumed();
    assert_contains_exactly(
        &t.helper.get_executed_spawn_descriptions(),
        &[
            "Action tree/make_cc_dir.cc",
            "Compiling tree/make_cc_dir.cc/file1.cc",
            "Compiling tree/make_cc_dir.cc/file2.cc",
            "Compiling tree/source_2.cc",
            "Linking tree/libconsumes_tree.so",
            "Compiling tree/make_cc_dir.cc/file1.cc",
            "Compiling tree/make_cc_dir.cc/file2.cc",
            "Linking tree/libconsumes_tree.so",
            "Linking tree/libconsumes_tree.a",
        ],
    );

    t.helper.recorder.assert_events(
        /* run_once= */
        &[
            "Action tree/make_cc_dir.cc",
            "Linking tree/libconsumes_tree.a",
        ],
        /* completed_rewound= */
        &[
            "Compiling tree/make_cc_dir.cc/file1.cc",
            "Compiling tree/make_cc_dir.cc/file2.cc",
        ],
        /* failed_rewound= */ &["Linking tree/libconsumes_tree.so"],
        /* action_rewinding_post_lost_input_counts= */
        &[lost_tree_file_artifact_names.len()],
    );

    let rewound_keys = rewound_keys.lock().clone();
    assert_eq!(rewound_keys.len(), 3, "{rewound_keys:?}");
    let mut tree_action_indices: std::collections::HashSet<i32> = [0, 1].into_iter().collect();
    for key in &rewound_keys[..2] {
        let key = key
            .downcast::<ActionExecutionKey>()
            .unwrap_or_else(|| panic!("{key:?} is not an action key"));
        assert_eq!(
            key.0.get_label().expect("label").get_canonical_form(),
            "//tree:consumes_tree"
        );
        assert!(tree_action_indices.remove(&key.0.get_action_index()));
    }
    assert_artifact_key(&rewound_keys[2], "tree/_pic_objs/consumes_tree/make_cc_dir");
}

/// `SpawnInputUtils.getRunfilesArtifactWithName(spawn, context, name)`.
///
/// PORT: Java reads the runfiles tree's `getArtifacts()`; Blaze's `RunfilesTree` has the
/// mapping, whose values are those artifacts.
// Java: src/test/java/com/google/devtools/build/lib/testutil/SpawnInputUtils.java:100 SpawnInputUtils.getRunfilesArtifactWithName
fn get_runfiles_artifact_with_name(
    spawn: &dyn Spawn,
    context: &dyn ActionExecutionContext,
    name: &str,
) -> ActionInputRef {
    spawn
        .get_input_files()
        .to_list()
        .iter()
        .filter(|i| i.0.as_artifact().is_some_and(|a| a.is_runfiles_tree()))
        .filter_map(|i| {
            context
                .get_input_metadata_provider()
                .get_runfiles_metadata(i)
        })
        .flat_map(|t| {
            t.get_runfiles_tree()
                .get_mapping()
                .into_iter()
                .filter_map(|(_, artifact)| artifact)
                .collect::<Vec<_>>()
        })
        .find(|artifact| artifact.0.get_exec_path_string().contains(name))
        .unwrap_or_else(|| {
            panic!(
                "No runfiles artifact with name {name} found in spawn {}",
                spawn.get_resource_owner().describe()
            )
        })
}

/// `mockFooBinary(relativePath)`: an executable rule whose runfiles are its srcs and data.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2101 RewindingTestsHelper.mockFooBinary
fn mock_foo_binary(test_case: &BuildIntegrationTestCase, relative_path: &str) {
    test_case.write(
        relative_path,
        &[
            "def _impl(ctx):",
            "  symlink = ctx.actions.declare_file(ctx.label.name)",
            "  ctx.actions.symlink(output = symlink, target_file = ctx.files.srcs[0],",
            "    is_executable = True)",
            "  files = depset(ctx.files.srcs)",
            "  return [DefaultInfo(files = files, executable = symlink,",
            "     runfiles = ctx.runfiles(transitive_files = files, collect_default = True))]",
            "foo_binary = rule(",
            "  implementation = _impl,",
            "  executable = True,",
            "  attrs = {",
            "    \"srcs\": attr.label_list(allow_files=True),",
            "    \"deps\": attr.label_list(),",
            "    \"data\": attr.label_list(allow_files=True),",
            "  },",
            ")",
        ],
    );
}

/// `buildRunfileManifests()`: `CoreOptions.buildRunfileManifests` of the fixture's options
/// (default true; no case here sets it).
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3650 RewindingTestsHelper.buildRunfileManifests
fn build_runfile_manifests(test_case: &BuildIntegrationTestCase) -> bool {
    let mut value = true;
    for option in test_case.get_options() {
        match option.as_str() {
            "--build_runfile_manifests" | "--build_runfile_manifests=true" => value = true,
            "--nobuild_runfile_manifests" | "--build_runfile_manifests=false" => value = false,
            _ => {}
        }
    }
    value
}

/// `runGeneratedRunfilesRewound(lostRunfiles, shim)` with the spawn-failed shim.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2124 RewindingTestsHelper.runGeneratedRunfilesRewound
fn run_generated_runfiles_rewound(t: &mut RewindingTest, lost_runfiles: &'static [&'static str]) {
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2086 RewindingTestsHelper.getGeneratedRunfilesRewoundSpawnFailedShim
    let shim = move |spawn: &dyn Spawn, context: &dyn ActionExecutionContext| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2094 RewindingTestsHelper.getGeneratedRunfilesRewoundLostRunfiles
        let lost_runfile_artifacts: Vec<ActionInputRef> = lost_runfiles
            .iter()
            .map(|n| get_runfiles_artifact_with_name(spawn, context, n))
            .collect();
        create_lost_inputs_exec_exception(context, &lost_runfile_artifacts)
    };
    mock_foo_binary(&t.test_case, "middle/foo_binary.bzl");
    t.test_case.write(
        "middle/BUILD",
        &[
            "load(\":foo_binary.bzl\", \"foo_binary\")",
            "genrule(",
            "    name = \"gen1\",",
            "    srcs = [],",
            "    outs = [\"gen1.dat\"],",
            "    cmd = 'echo \"made by gen1\" > $@',",
            ")",
            "",
            "genrule(",
            "    name = \"gen2\",",
            "    srcs = [],",
            "    outs = [\"gen2.dat\"],",
            "    cmd = 'echo \"made by gen2\" > $@',",
            ")",
            "",
            "foo_binary(",
            "    name = \"tool\",",
            "    srcs = [\"tool.sh\"],",
            "    data = [",
            "        \"gen1.dat\",",
            "        \"gen2.dat\",",
            "        \"source_1.txt\",",
            "    ],",
            ")",
            "",
            "genrule(",
            "    name = \"tool_user\",",
            "    srcs = [],",
            "    outs = [\"tool_user.out\"],",
            "    cmd = \"touch $(OUTS)\",",
            "    tools = [\"tool\"],",
            ")",
        ],
    );
    let tool = t.test_case.write("middle/tool.sh", &["#!/bin/bash"]);
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    t.test_case.write("middle/source_1.txt", &["source_1"]);

    t.helper
        .add_spawn_shim("Executing genrule //middle:tool_user", shim);

    let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
    let result = t.test_case.build_target(&["//middle:tool_user"]);
    assert!(
        result.is_success(),
        "build failed: {:?}",
        result.get_failure_detail()
    );
    t.helper.spawn_controller.verify_all_shims_consumed();
    assert_contains_exactly(
        &t.helper.get_executed_spawn_descriptions(),
        &[
            "Executing genrule //middle:gen1 [for tool]",
            "Executing genrule //middle:gen2 [for tool]",
            "Executing genrule //middle:tool_user",
            "Executing genrule //middle:gen1 [for tool]",
            "Executing genrule //middle:gen2 [for tool]",
            "Executing genrule //middle:tool_user",
        ],
    );

    t.helper.recorder.assert_events(
        /* run_once= */ &[],
        /* completed_rewound= */
        &[
            "Executing genrule //middle:gen1 [for tool]",
            "Executing genrule //middle:gen2 [for tool]",
        ],
        /* failed_rewound= */ &["Executing genrule //middle:tool_user"],
        /* action_rewinding_post_lost_input_counts= */ &[lost_runfiles.len()],
    );

    let rewound_keys = rewound_keys.lock().clone();
    let action_key = |key: &SkyKey| {
        key.downcast::<ActionExecutionKey>()
            .unwrap_or_else(|| panic!("{key:?} is not an action key"))
            .0
            .clone()
    };
    if build_runfile_manifests(&t.test_case) {
        assert_eq!(rewound_keys.len(), 6, "{rewound_keys:?}");
        let mut expected_rewound_genrules: std::collections::HashSet<&str> =
            ["//middle:gen1", "//middle:gen2"].into_iter().collect();
        let mut i = 0;
        let mut source_manifest_action_seen = false;
        while i < 5 {
            let key = action_key(&rewound_keys[i]);
            let action_label = key.get_label().expect("label").get_canonical_form();
            i += 1;
            if action_label == "//middle:tool" {
                match key.get_action_index() {
                    // SymlinkAction
                    0 => {}
                    1 => source_manifest_action_seen = true,
                    // SymlinkTreeAction
                    2 => assert!(source_manifest_action_seen),
                    _ => panic!(
                        "Unexpected action index. actionKey: {key:?}, rewoundKeys: {rewound_keys:?}"
                    ),
                }
            } else {
                assert!(expected_rewound_genrules.remove(action_label.as_str()));
            }
        }
        assert_action_key(&rewound_keys[i], "//middle:tool", /* index= */ 3);
    } else {
        assert_eq!(rewound_keys.len(), 4, "{rewound_keys:?}");
        let mut expected_rewound_genrules: std::collections::HashSet<&str> =
            ["//middle:gen1", "//middle:gen2"].into_iter().collect();
        let mut i = 0;
        while i < 3 {
            let key = action_key(&rewound_keys[i]);
            let action_label = key.get_label().expect("label").get_canonical_form();
            i += 1;
            if action_label == "//middle:tool" {
                assert_eq!(key.get_action_index(), 0);
            } else {
                assert!(expected_rewound_genrules.remove(action_label.as_str()));
            }
        }
        assert_action_key(&rewound_keys[i], "//middle:tool", /* index= */ 1);
    }
}

/// `write(path, text)` for a text block: one line per line of `text`.
fn write_text(test_case: &BuildIntegrationTestCase, relative_path: &str, text: &str) {
    let lines: Vec<&str> = text.lines().collect();
    test_case.write(relative_path, &lines);
}

/// `ensureMinimumJobs(minJobs)`: `--jobs` at least `min_jobs` (the default is the host's CPUs).
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3636 RewindingTestsHelper.ensureMinimumJobs
fn ensure_minimum_jobs(test_case: &mut BuildIntegrationTestCase, min_jobs: usize) {
    // JobsConverter().convert("auto"): HOST_CPUS.
    let auto_jobs = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    if auto_jobs < min_jobs {
        test_case.add_options(&[&format!("--jobs={min_jobs}")]);
    }
}

/// The number of actions that consume the tree artifact populated by an action template
/// expansion concurrently in `actionTemplateExpansionRewound_notConcurrentWithTreeConsumers`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:1669 RewindingTestsHelper.TREE_CONSUMER_COUNT
const TREE_CONSUMER_COUNT: usize = 8;

/// A tool that copies its second argument to its first (the non-Windows script).
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:1677 RewindingTestsHelper.COPY_TOOL_SCRIPT
const COPY_TOOL_SCRIPT: &str = "#!/bin/bash\ncp \"$2\" \"$1\"\n";

/// A subscriber counting the spawns of `Consuming //foo:consumer_*` as they finish.
struct ConsumerSpawnCounter {
    consumers_reading_tree: Arc<std::sync::atomic::AtomicI64>,
}

impl blaze_events::EventBus for ConsumerSpawnCounter {
    fn post(&self, event: Arc<dyn blaze_events::Postable>) {
        let Some(event) = blaze_sky_exec::events::downcast_event::<
            blaze_exec::exec::action_execution_context::SpawnExecutedEvent,
        >(&event) else {
            return;
        };
        // event.getActionMetadata().describe(): the progress message, else "Executing " +
        // the mnemonic (ActionExecutionMetadata.describe).
        let describe = event
            .get_action_progress_message()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("Executing {}", event.get_action_mnemonic()));
        if describe.starts_with("Consuming //foo:consumer_") {
            self.consumers_reading_tree
                .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

/// The `foo/defs.bzl` of the template expansion cases.
const DEFS: &str = r#"def _copy_tool_impl(ctx):
    tool = ctx.actions.declare_file(ctx.attr.name + ".bat")
    ctx.actions.write(tool, r"""COPY_TOOL_SCRIPT""", is_executable = True)
    return DefaultInfo(files = depset([tool]), executable = tool)

copy_tool = rule(implementation = _copy_tool_impl, executable = True)

def _map_impl(template_ctx, input_directories, output_directories, tools, **kwargs):
    for child in input_directories["seed"].children:
        # The two actions form a chain within the expansion, so the second one consumes a
        # file of the very tree artifact it populates.
        mid = template_ctx.declare_file(
            child.basename + ".mid",
            directory = output_directories["mapped"],
        )
        args = template_ctx.args()
        args.add_all([mid, child])
        template_ctx.run(
            inputs = [child],
            outputs = [mid],
            executable = tools["copy_tool"],
            arguments = [args],
            progress_message = "Mapping foo/mapped_dir (1)",
        )
        out = template_ctx.declare_file(
            child.basename + ".out",
            directory = output_directories["mapped"],
        )
        args = template_ctx.args()
        args.add_all([out, mid])
        template_ctx.run(
            inputs = [mid],
            outputs = [out],
            executable = tools["copy_tool"],
            arguments = [args],
            progress_message = "Mapping foo/mapped_dir (2)",
        )

def _mapped_tree_impl(ctx):
    seed = ctx.actions.declare_directory("seed_dir")
    ctx.actions.run_shell(
        outputs = [seed],
        command = "echo seed > $1/f1",
        arguments = [seed.path],
        progress_message = "Seeding foo/seed_dir",
    )
    mapped = ctx.actions.declare_directory("mapped_dir")
    ctx.actions.map_directory(
        implementation = _map_impl,
        input_directories = {"seed": seed},
        output_directories = {"mapped": mapped},
        tools = {"copy_tool": ctx.attr._copy_tool.files_to_run},
        # Ensure that the rewound expansion action re-executes its spawn instead of
        # picking up the result of its first execution from the cache.
        execution_requirements = {"no-cache": "1"},
    )
    return DefaultInfo(files = depset([mapped]))

mapped_tree = rule(
    implementation = _mapped_tree_impl,
    attrs = {
        "_copy_tool": attr.label(
            default = ":copy_tool",
            executable = True,
            cfg = "exec",
        ),
    },
)

def _consumer_impl(ctx):
    out = ctx.actions.declare_file(ctx.attr.name + ".out")
    ctx.actions.run_shell(
        inputs = ctx.files.srcs,
        outputs = [out],
        command = "echo consumed > $1",
        arguments = [out.path],
        progress_message = "Consuming //foo:" + ctx.attr.name,
    )
    return DefaultInfo(files = depset([out]))

consumer = rule(
    implementation = _consumer_impl,
    attrs = {"srcs": attr.label_list(allow_files = True)},
)
"#;

/// The `foo/BUILD` of `notConcurrentWithTreeConsumers` before its consumers.
const BUILD: &str = r#"load(":defs.bzl", "consumer", "copy_tool", "mapped_tree")

copy_tool(name = "copy_tool")

mapped_tree(name = "mapped_tree")

genrule(
    name = "warmup_gen",
    outs = ["warmup.out"],
    cmd = "echo warmup > $@",
    tags = ["no-cache"],
)

genrule(
    name = "warmup_consumer",
    srcs = ["warmup.out"],
    outs = ["warmup_consumed.out"],
    cmd = "cp $< $@",
)

consumer(
    name = "losing_consumer",
    srcs = [
        "warmup_consumed.out",
        ":mapped_tree",
    ],
)
"#;

/// One `consumer_{i}` target.
const CONSUMER: &str = r#"consumer(
    name = "consumer_{i}",
    srcs = [
        "warmup_consumed.out",
        ":mapped_tree",
    ],
)
"#;

/// The `foo/defs.bzl` of `siblingActionsReExecuteConcurrently`.
const SIBLING_DEFS: &str = r#"def _copy_tool_impl(ctx):
    tool = ctx.actions.declare_file(ctx.attr.name + ".bat")
    ctx.actions.write(tool, r"""COPY_TOOL_SCRIPT""", is_executable = True)
    return DefaultInfo(files = depset([tool]), executable = tool)

copy_tool = rule(implementation = _copy_tool_impl, executable = True)

def _map_impl(template_ctx, input_directories, output_directories, tools, **kwargs):
    for child in input_directories["seed"].children:
        out = template_ctx.declare_file(
            child.basename + ".out",
            directory = output_directories["mapped"],
        )
        args = template_ctx.args()
        args.add_all([out, child])
        template_ctx.run(
            inputs = [child],
            outputs = [out],
            executable = tools["copy_tool"],
            arguments = [args],
            progress_message = "Mapping foo/mapped_dir " + child.basename,
        )

def _mapped_tree_impl(ctx):
    seed = ctx.actions.declare_directory("seed_dir")
    ctx.actions.run_shell(
        outputs = [seed],
        command = "SEED_COMMAND",
        arguments = [seed.path],
        progress_message = "Seeding foo/seed_dir",
    )
    mapped = ctx.actions.declare_directory("mapped_dir")
    ctx.actions.map_directory(
        implementation = _map_impl,
        input_directories = {"seed": seed},
        output_directories = {"mapped": mapped},
        tools = {"copy_tool": ctx.attr._copy_tool.files_to_run},
        # Ensure that the rewound expansion actions re-execute their spawns instead of
        # picking up the results of their first executions from the cache.
        execution_requirements = {"no-cache": "1"},
    )
    return DefaultInfo(files = depset([mapped]))

mapped_tree = rule(
    implementation = _mapped_tree_impl,
    attrs = {
        "_copy_tool": attr.label(
            default = ":copy_tool",
            executable = True,
            cfg = "exec",
        ),
    },
)
"#;

/// The `foo/BUILD` of `siblingActionsReExecuteConcurrently`.
const SIBLING_BUILD: &str = r#"load(":defs.bzl", "copy_tool", "mapped_tree")

copy_tool(name = "copy_tool")

mapped_tree(name = "mapped_tree")

genrule(
    name = "losing_consumer",
    srcs = [":mapped_tree"],
    outs = ["consumed.out"],
    cmd = "echo consumed > $@",
)
"#;

/// `writeTwoGenrulePackage(testCase)`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:558 RewindingTestsHelper.writeTwoGenrulePackage
fn write_two_genrule_package(test_case: &BuildIntegrationTestCase) {
    test_case.write(
        "test/BUILD",
        &[
            "genrule(",
            "    name = \"rule1\",",
            "    srcs = [\"source_1.txt\"],",
            "    outs = [\"intermediate.txt\"],",
            "    cmd = \"(cat $< && echo from rule1) > $@\",",
            ")",
            "",
            "genrule(",
            "    name = \"rule2\",",
            "    srcs = [",
            "        \"intermediate.txt\",",
            "        \"source_2.txt\",",
            "    ],",
            "    outs = [\"output.inlined\"],",
            "    cmd = \"(cat $(SRCS) && echo from rule2) > $@\",",
            ")",
            "",
            "genrule(",
            "    name = \"consume_output\",",
            "    srcs = [\":output.inlined\"],",
            "    outs = [\"dummy.out\"],",
            "    cmd = \"touch $@\",",
            ")",
        ],
    );
    test_case.write("test/source_1.txt", &["source_1"]);
    test_case.write("test/source_2.txt", &["source_2"]);
}

/// `assertOutputForStopBeforeRewoundReexecution()`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:809 RewindingTestsHelper.assertOutputForStopBeforeRewoundReexecution
fn assert_output_for_stop_before_rewound_reexecution(helper: &RewindingTestsHelper) {
    assert_contains_exactly_in_order(
        &helper.get_executed_spawn_descriptions(),
        &[
            "Executing genrule //test:rule1",
            "Executing genrule //test:rule2",
            "Executing genrule //test:rule1",
        ],
    );
    helper.recorder.assert_events(
        /* run_once= */ &["Executing genrule //test:rule1"],
        /* completed_rewound= */ &[],
        /* failed_rewound= */ &[],
        /* action_rewinding_post_lost_input_counts= */ &[1],
    );
    let rule2 = "Executing genrule //test:rule2";
    let count = |events: Vec<String>| events.iter().filter(|d| *d == rule2).count();
    assert_eq!(count(helper.recorder.get_action_started_events()), 1);
    assert_eq!(count(helper.recorder.get_action_completion_events()), 0);
    assert_eq!(count(helper.recorder.get_action_executed_events()), 0);
    assert_eq!(
        count(helper.recorder.get_action_result_received_events()),
        0
    );
    assert_eq!(count(helper.recorder.get_action_rewound_events()), 1);
}

/// `assertOutputForRule2NotCreated()`: the file to build of `//test:rule2` (`output.inlined`)
/// does not exist.
///
/// PORT: Java finds the artifact through `getExistingConfiguredTarget("//test:rule2")`; the
/// fixture has no analysis access, so no `bazel-out/*/bin/test/output.inlined` may exist in any
/// configuration of the exec root (which includes Java's one).
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:192 RewindingTest.assertOutputForRule2NotCreated
fn assert_output_for_rule2_not_created(test_case: &BuildIntegrationTestCase) {
    let bazel_out = test_case.get_output_base().join("execroot/_main/bazel-out");
    let Ok(configurations) = std::fs::read_dir(&bazel_out) else {
        return;
    };
    for configuration in configurations.flatten() {
        let output = configuration.path().join("bin/test/output.inlined");
        assert!(!output.exists(), "{} exists", output.display());
    }
}

/// Filters out spawn descriptions that only appear in Bazel or Blaze and aren't relevant to the
/// test.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:196 RewindingTestsHelper.filterExecutedSpawnDescriptions
fn filter_executed_spawn_descriptions<'a>(expected_descriptions: &[&'a str]) -> Vec<&'a str> {
    // AnalysisMock.get().isThisBazel(): true.
    expected_descriptions
        .iter()
        // Bazel doesn't support spawn-based include scanning without additional
        // toolchain tools.
        .filter(|s| !s.starts_with("Extracting include lines "))
        .copied()
        .collect()
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2631 RewindingTestsHelper.writeGeneratedHeaderDirectDepPackage
fn write_generated_header_direct_dep_package(test_case: &BuildIntegrationTestCase) {
    test_case.write(
        "genheader/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "genrule(",
            "    name = \"gen_header\",",
            "    srcs = [],",
            "    outs = [\"gen.h\"],",
            "    cmd = \"touch $@\",",
            ")",
            "",
            "cc_binary(",
            "    name = \"consumes_header\",",
            "    srcs = [",
            "        \"consumes.cc\",",
            "        \"gen.h\",",
            "    ],",
            ")",
        ],
    );
    test_case.write(
        "genheader/consumes.cc",
        &[
            "#include \"genheader/gen.h\"",
            "int main() {",
            "  return 0;",
            "}",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2670 RewindingTestsHelper.getGeneratedHeaderRewoundLostInput
fn get_generated_header_rewound_lost_input(spawn: &dyn Spawn) -> ActionInputRef {
    get_input_with_name(spawn, "genheader/gen.h")
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2761 RewindingTestsHelper.writeGeneratedHeaderIndirectDepPackage
fn write_generated_header_indirect_dep_package(test_case: &BuildIntegrationTestCase) {
    test_case.write(
        "genheader/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "genrule(",
            "    name = \"gen_header\",",
            "    srcs = [],",
            "    outs = [\"gen.h\"],",
            "    cmd = 'echo \"int f(int x);\" > $@',",
            ")",
            "",
            "cc_library(",
            "    name = \"intermediate\",",
            "    srcs = [\"intermediate.cc\"],",
            "    hdrs = [\"gen.h\"],",
            ")",
            "",
            "cc_binary(",
            "    name = \"consumes_header\",",
            "    srcs = [\"consumes.cc\"],",
            "    deps = [\"intermediate\"],",
            ")",
        ],
    );
    test_case.write(
        "genheader/intermediate.cc",
        &["int f(int x) { return x + 1; }"],
    );
    test_case.write(
        "genheader/consumes.cc",
        &[
            "#include \"genheader/gen.h\"",
            "int main() {",
            "  return f(1);",
            "}",
        ],
    );
}

// -------------------------------------------------------------------------------------------
// The cases.

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:155 RewindingTest.noLossSmokeTest
#[test]
fn no_loss_smoke_test() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:354 RewindingTestsHelper.runNoLossSmokeTest
        t.test_case.write(
            "test/BUILD",
            &[
                "genrule(",
                "    name = \"rule1\",",
                "    srcs = [\"source.txt\"],",
                "    outs = [\"intermediate.txt\"],",
                "    cmd = \"(cat $< && echo from rule1) > $@\",",
                ")",
                "",
                "genrule(",
                "    name = \"rule2\",",
                "    srcs = [\"intermediate.txt\"],",
                "    outs = [\"output.inlined\"],",
                "    cmd = \"(cat $< && echo from rule2) > $@\",",
                ")",
                "",
                "genrule(",
                "    name = \"consume_output\",",
                "    srcs = [\":output.inlined\"],",
                "    outs = [\"dummy.out\"],",
                "    cmd = \"touch $@\",",
                ")",
            ],
        );
        t.test_case.write("test/source.txt", &["source"]);

        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let output_file_content = t.helper.build_and_get_output("test", &mut t.test_case);

        assert_eq!(output_file_content, "source\nfrom rule1\nfrom rule2\n");
        assert_contains_exactly_in_order(
            &t.helper.get_executed_spawn_descriptions(),
            &[
                "Executing genrule //test:rule1",
                "Executing genrule //test:rule2",
                "Executing genrule //test:consume_output",
            ],
        );

        t.helper.recorder.assert_events(
            /* run_once= */
            &[
                "Executing genrule //test:rule1",
                "Executing genrule //test:rule2",
            ],
            /* completed_rewound= */ &[],
            /* failed_rewound= */ &[],
            /* action_rewinding_post_lost_input_counts= */ &[0],
        );

        assert!(rewound_keys.lock().is_empty());
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:160 RewindingTest.lostInputWithRewindingDisabled
#[test]
fn lost_input_with_rewinding_disabled() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:402 RewindingTestsHelper.runLostInputWithRewindingDisabled
        t.test_case.write(
            "foo/BUILD",
            &[
                "genrule(name = 'top', outs = ['top.out'], srcs = [':dep'], cmd = 'cp $< $@')",
                "genrule(name = 'dep', outs = ['dep.out'], cmd = 'touch $@')",
            ],
        );
        t.test_case.add_options(&["--norewind_lost_inputs"]);
        t.helper
            .add_spawn_shim("Executing genrule //foo:top", |spawn, context| {
                create_lost_inputs_exec_exception_named(spawn, context, &["dep.out"])
            });

        let result = t.test_case.build_target(&["//foo:top"]);
        assert!(!result.is_success());
        match result
            .get_failure_detail()
            .and_then(|f| f.category.as_ref())
        {
            Some(blaze_protos::failure_details::failure_detail::Category::ActionRewinding(r)) => {
                assert_eq!(
                    r.code,
                    blaze_protos::failure_details::action_rewinding::Code::LostInputRewindingDisabled
                        as i32
                );
            }
            other => panic!("not an ActionRewinding failure: {other:?}"),
        }
        assert_contains_error(
            &t.test_case,
            "Executing genrule //foo:top failed: Unexpected lost inputs (pass \
             --rewind_lost_inputs to enable recovery): foo/dep.out",
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:165 RewindingTest.buildingParentFoundUndoneChildNotToleratedWithoutRewinding
#[test]
#[ignore = "its listener acts on the GET_BATCH(PREFETCH) of //foo:dep when //foo:top restarts, then verifies the BugReporter mock's handleCrash; Blaze's blocking evaluator does not restart a function that finds an undone dep (it waits), so that prefetch never happens (the custom bug reporter itself is ported: set_custom_bug_reporter_and_reinitialize); waits on the engine owner (blaze_skyframe): its evaluator has no Skyframe restarts"]
fn building_parent_found_undone_child_not_tolerated_without_rewinding() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:170 RewindingTest.dependentActionsReevaluated
#[test]
fn dependent_actions_reevaluated() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:470 RewindingTestsHelper.runDependentActionsReevaluated_spawnFailed
        // The first time rule2 is executed, the execution strategy fails, saying that rule2's two
        // input files are missing.
        let shim = |spawn: &dyn Spawn, context: &dyn ActionExecutionContext| {
            // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:478 RewindingTestsHelper.getIntermediate1And2LostInputs
            let lost = [
                get_input_with_name(spawn, "intermediate_1.txt"),
                get_input_with_name(spawn, "intermediate_2.txt"),
            ];
            create_lost_inputs_exec_exception(context, &lost)
        };
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:484 RewindingTestsHelper.runDependentActionsReevaluated
        // This test sets up a genrule, rule2, that consumes the outputs of two other genrules.
        t.test_case.write(
            "test/BUILD",
            &[
                "genrule(",
                "    name = \"rule1_1\",",
                "    srcs = [\"source_1.txt\"],",
                "    outs = [\"intermediate_1.txt\"],",
                "    cmd = \"(cat $< && echo from rule1_1) > $@\",",
                ")",
                "",
                "genrule(",
                "    name = \"rule1_2\",",
                "    srcs = [\"source_2.txt\"],",
                "    outs = [\"intermediate_2.txt\"],",
                "    cmd = \"(cat $< && echo from rule1_2) > $@\",",
                ")",
                "",
                "genrule(",
                "    name = \"rule2\",",
                "    srcs = [",
                "        \"intermediate_1.txt\",",
                "        \"intermediate_2.txt\",",
                "        \"source_3.txt\",",
                "    ],",
                "    outs = [\"output.inlined\"],",
                "    cmd = \"(cat $(SRCS) && echo from rule2) > $@\",",
                ")",
                "",
                "genrule(",
                "    name = \"consume_output\",",
                "    srcs = [\":output.inlined\"],",
                "    outs = [\"dummy.out\"],",
                "    cmd = \"touch $@\",",
                ")",
            ],
        );
        t.test_case.write("test/source_1.txt", &["source_1"]);
        t.test_case.write("test/source_2.txt", &["source_2"]);
        t.test_case.write("test/source_3.txt", &["source_3"]);

        t.helper
            .add_spawn_shim("Executing genrule //test:rule2", shim);

        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let output_file_contents = t.helper.build_and_get_output("test", &mut t.test_case);

        // The evaluation succeeds, producing the expected output, after re-executing rule1_1's
        // and rule1_2's actions.
        assert_eq!(
            output_file_contents,
            "source_1\nfrom rule1_1\nsource_2\nfrom rule1_2\nsource_3\nfrom rule2\n"
        );

        assert_contains_exactly(
            &t.helper.get_executed_spawn_descriptions(),
            &[
                "Executing genrule //test:rule1_1",
                "Executing genrule //test:rule1_2",
                "Executing genrule //test:rule2",
                "Executing genrule //test:rule1_1",
                "Executing genrule //test:rule1_2",
                "Executing genrule //test:rule2",
                "Executing genrule //test:consume_output",
            ],
        );

        t.helper.recorder.assert_events(
            /* run_once= */ &[],
            /* completed_rewound= */
            &[
                "Executing genrule //test:rule1_1",
                "Executing genrule //test:rule1_2",
            ],
            /* failed_rewound= */ &["Executing genrule //test:rule2"],
            /* action_rewinding_post_lost_input_counts= */ &[2],
        );

        let rewound_keys = rewound_keys.lock().clone();
        assert_only_actions_rewound(&rewound_keys);
        assert_contains_exactly(
            &rewound_artifact_owner_labels(&rewound_keys),
            &["//test:rule1_1", "//test:rule1_2"],
        );
    });
}

/// `writeNGenrulePackages(n)`: `n` genrules over a source file each, `n` genrules of which the
/// `i`-th consumes the outputs of the first `i`, and `consume_output` over all consumers.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:704 RewindingTestsHelper.writeNGenrulePackages
fn write_n_genrule_packages(test_case: &BuildIntegrationTestCase, n: usize) {
    let mut lines: Vec<String> = Vec::new();
    for i in 1..=n {
        test_case.write(&format!("test/source_{i}.txt"), &[&format!("source_{i}")]);
        lines.push("genrule(".to_owned());
        lines.push(format!("    name = 'rule{i}',"));
        lines.push(format!("    srcs = ['source_{i}.txt'],"));
        lines.push(format!("    outs = ['out_{i}.txt'],"));
        lines.push(format!(
            "    cmd = '(cat $(SRCS) && echo from rule{i}) > $@') "
        ));
        lines.push(String::new());
    }
    let mut outs = String::new();
    for i in 1..=n {
        let out = format!(" 'consume_{i}.out', ");
        outs.push_str(&out);
        let mut entries = String::new();
        for e in 1..=i {
            entries.push_str(&format!("':out_{e}.txt', "));
        }
        lines.push("genrule(".to_owned());
        lines.push(format!("    name = 'consume_{i}',"));
        lines.push(format!("    srcs = [{entries}],"));
        lines.push(format!("    outs = [{out}],"));
        lines.push(format!(
            "    cmd = '(cat $(SRCS) && echo from consume_{i}) > $@') "
        ));
        lines.push(String::new());
    }
    lines.push("genrule(".to_owned());
    lines.push("    name = 'consume_output',".to_owned());
    lines.push(format!("    srcs = [{outs}],"));
    lines.push("    outs = ['output.inlined'],".to_owned());
    lines.push("    cmd = 'touch $@')".to_owned());
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    test_case.write("test/BUILD", &lines);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:175 RewindingTest.multipleLostInputsForRewindPlan
#[test]
fn multiple_lost_inputs_for_rewind_plan() {
    use blaze_sky_exec::rewinding::action_rewind_strategy::MAX_ACTION_REWIND_EVENTS;
    let worker = Worker::start();
    for producer_strategy in ["standalone", "remote"] {
        for consumer_strategy in ["standalone", "remote"] {
            eprintln!("producerStrategy={producer_strategy}, consumerStrategy={consumer_strategy}");
            for_each_parameter_combination(&worker, |t| {
                // Java adds --remote_cache_async=false only when the test does not run on Bazel.
                t.test_case.add_options(&[
                    &format!("--strategy_regexp=.*//test:rule.*={producer_strategy}"),
                    &format!("--strategy_regexp=.*//test:consume.*={consumer_strategy}"),
                ]);
                // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:751 RewindingTestsHelper.runMultipleLostInputsForRewindPlan
                write_n_genrule_packages(&t.test_case, MAX_ACTION_REWIND_EVENTS + 1);
                for target in 1..=MAX_ACTION_REWIND_EVENTS + 1 {
                    t.helper.add_spawn_shim(
                        &format!("Executing genrule //test:consume_{target}"),
                        move |spawn, context| {
                            let lost_inputs: Vec<ActionInputRef> = (1..=target)
                                .map(|e| get_input_with_name(spawn, &format!("out_{e}.txt")))
                                .collect();
                            create_lost_inputs_exec_exception(context, &lost_inputs)
                        },
                    );
                }
                let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
                let targets: Vec<String> = (1..=MAX_ACTION_REWIND_EVENTS + 1)
                    .map(|i| format!("//test:consume_{i}"))
                    .collect();
                let targets: Vec<&str> = targets.iter().map(String::as_str).collect();
                let result = t.test_case.build_target(&targets);
                assert!(
                    result.is_success(),
                    "build failed: {:?}",
                    result.get_failure_detail()
                );
                assert_only_actions_rewound(&rewound_keys.lock());
                t.helper.spawn_controller.verify_all_shims_consumed();
                t.helper
                    .recorder
                    .assert_total_lost_input_counts_from_stats(&[(MAX_ACTION_REWIND_EVENTS + 1)
                        * (MAX_ACTION_REWIND_EVENTS + 2)
                        / 2]);
            });
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:190 RewindingTest.ineffectiveRewindingResultsInLostInputTooManyTimes
#[test]
fn ineffective_rewinding_results_in_lost_input_too_many_times() {
    use blaze_sky_exec::rewinding::action_rewind_strategy::MAX_REPEATED_LOST_INPUTS;
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:634 RewindingTestsHelper.runIneffectiveRewindingResultsInLostInputTooManyTimes
        // Two genrules; the several execution attempts of rule2 fail, saying that the file
        // produced by rule1 is missing. The last time rule2 fails because of the same lost input,
        // rewinding is not attempted, and the build fails with LOST_INPUT_TOO_MANY_TIMES.
        write_two_genrule_package(&t.test_case);

        // Store a reference to the input so that we can match the exception message.
        let intermediate: Arc<Mutex<Option<String>>> = Arc::default();
        for _ in 0..=MAX_REPEATED_LOST_INPUTS {
            let intermediate = intermediate.clone();
            t.helper
                .add_spawn_shim("Executing genrule //test:rule2", move |spawn, _context| {
                    let input = get_input_with_name(spawn, "intermediate.txt");
                    // The message's `lostInput: %s` is `Artifact.toString()` of the input.
                    *intermediate.lock() = Some(
                        blaze_exec::actions::action_adapters::as_blaze_artifact(&input)
                            .map(|a| a.to_string())
                            .unwrap_or_else(|| format!("{input:?}")),
                    );
                    let mut lost = LostArtifacts::default();
                    lost.by_digest
                        .entry("fakedigest/10".to_owned())
                        .or_default()
                        .insert(input);
                    ExecResult::of_exception(LostInputsExecException::create(lost))
                });
        }

        let bug_reporter = t.test_case.record_bug_reports_and_reinitialize();
        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let result = t.test_case.build_target(&["//test:rule2"]);
        assert!(!result.is_success(), "the build succeeded");
        let failure_detail = result
            .get_failure_detail()
            .cloned()
            .expect("failure detail");
        match &failure_detail.category {
            Some(blaze_protos::failure_details::failure_detail::Category::ActionRewinding(r)) => {
                assert_eq!(
                    r.code(),
                    blaze_protos::failure_details::action_rewinding::Code::LostInputTooManyTimes
                );
            }
            other => panic!("not an ActionRewinding failure: {other:?}"),
        }

        let error_detail = format!(
            "lost input too many times (#{}) for the same action. lostInput: {}, lostInput \
             digest: fakedigest/10, failedAction: action 'Executing genrule //test:rule2'",
            MAX_REPEATED_LOST_INPUTS + 1,
            intermediate.lock().clone().expect("rule2 ran")
        );
        assert!(
            failure_detail.message.contains(&error_detail),
            "{:?} does not contain {error_detail:?}",
            failure_detail.message
        );
        let exceptions = bug_reporter.get_exceptions();
        assert_eq!(exceptions.len(), 1, "{exceptions:?}");
        assert!(exceptions[0].contains(&error_detail), "{exceptions:?}");

        let expected: Vec<&str> = (0..=MAX_REPEATED_LOST_INPUTS)
            .flat_map(|_| {
                [
                    "Executing genrule //test:rule1",
                    "Executing genrule //test:rule2",
                ]
            })
            .collect();
        assert_contains_exactly_in_order(&t.helper.get_executed_spawn_descriptions(), &expected);

        t.helper.recorder.assert_events_with_result_received(
            /* run_once= */ &[],
            /* completed_rewound= */ &["Executing genrule //test:rule1"],
            /* failed_rewound= */ &[],
            /* expect_result_received_for_failed_rewound= */ false,
            /* action_rewinding_post_lost_input_counts= */
            &[MAX_REPEATED_LOST_INPUTS + 1],
        );

        let rewound_keys = rewound_keys.lock().clone();
        assert_only_actions_rewound(&rewound_keys);
        assert_eq!(
            rewound_artifact_owner_labels(&rewound_keys)
                .iter()
                .filter(|l| *l == "//test:rule1")
                .count(),
            MAX_REPEATED_LOST_INPUTS
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:196 RewindingTest.interruptedDuringRewindStopsNormally
#[test]
fn interrupted_during_rewind_stops_normally() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:779 RewindingTestsHelper.runInterruptedDuringRewindStopsNormally
        // This test sets up two genrules, and makes the first execution of rule2 fail, saying
        // that the file produced by rule1 is missing. Before rule1 is re-executed, the test
        // interrupts the build. The build should stop with an interrupt normally (and not crash).
        write_two_genrule_package(&t.test_case);

        let controller = t.helper.spawn_controller.clone();
        t.helper
            .add_spawn_shim("Executing genrule //test:rule2", move |spawn, context| {
                controller.add_spawn_shim(
                    "Executing genrule //test:rule1",
                    Box::new(|_: &dyn Spawn, _: &dyn ActionExecutionContext| {
                        // Thread.currentThread().interrupt()
                        blaze_shell::thread_interrupt::interrupt_current();
                        Ok(ExecResult::delegate())
                    }),
                );
                let lost_inputs = [get_input_with_name(spawn, "intermediate.txt")];
                create_lost_inputs_exec_exception(context, &lost_inputs)
            });

        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        // assertThrows(InterruptedException.class, () -> testCase.buildTarget("//test:rule2")):
        // the command ends interrupted.
        let result = t.test_case.build_target(&["//test:rule2"]);
        assert_eq!(
            result.get_exit_code().get_numeric_exit_code(),
            blaze_util::exit_code::ExitCode::INTERRUPTED.get_numeric_exit_code(),
            "{:?}",
            result.get_failure_detail()
        );

        assert_output_for_stop_before_rewound_reexecution(&t.helper);

        let rewound_keys = rewound_keys.lock().clone();
        assert_only_actions_rewound(&rewound_keys);
        assert_contains_exactly(
            &rewound_artifact_owner_labels(&rewound_keys),
            &["//test:rule1"],
        );
        assert_output_for_rule2_not_created(&t.test_case);
    });
}

/// `FAILED_RESULT`: a spawn that exited with 1 on the "remote" runner.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:857 RewindingTestsHelper.FAILED_RESULT
fn failed_result() -> blaze_exec::actions::spawn_result::SpawnResult {
    use blaze_protos::failure_details::{self, FailureDetail, failure_detail};
    blaze_exec::actions::spawn_result::SpawnResultBuilder::new()
        .set_status(blaze_exec::actions::spawn_result::Status::NonZeroExit)
        .set_exit_code(1)
        .set_failure_detail(FailureDetail {
            category: Some(failure_detail::Category::Spawn(failure_details::Spawn {
                code: failure_details::spawn::Code::NonZeroExit as i32,
                ..Default::default()
            })),
            ..Default::default()
        })
        .set_runner_name("remote")
        .build()
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:202 RewindingTest.failureDuringRewindStopsNormally
#[test]
fn failure_during_rewind_stops_normally() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:868 RewindingTestsHelper.runFailureDuringRewindStopsNormally
        // This test sets up two genrules, and makes the first execution of rule2 fail, saying
        // that the file produced by rule1 is missing. The execution of rule1 fails. The build
        // should stop with that failure (and not crash).
        write_two_genrule_package(&t.test_case);

        let controller = t.helper.spawn_controller.clone();
        t.helper
            .add_spawn_shim("Executing genrule //test:rule2", move |spawn, context| {
                controller.add_spawn_shim(
                    "Executing genrule //test:rule1",
                    Box::new(|_: &dyn Spawn, _: &dyn ActionExecutionContext| {
                        // new SpawnExecException("kaboom", FAILED_RESULT,
                        // /* forciblyRunRemotely= */ false, /* catastrophe= */ false): the
                        // three-argument constructor takes catastrophe from the result, false
                        // for NON_ZERO_EXIT.
                        Ok(ExecResult::of_exception(
                            blaze_exec::actions::exec_exception::SpawnExecException::new(
                                "kaboom".to_owned(),
                                failed_result(),
                                /* forcibly_run_remotely= */ false,
                            )
                            .into(),
                        ))
                    }),
                );
                let lost_inputs = [get_input_with_name(spawn, "intermediate.txt")];
                create_lost_inputs_exec_exception(context, &lost_inputs)
            });

        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        // assertThrows(BuildFailedException.class, () -> testCase.buildTarget("//test:rule2"))
        let result = t.test_case.build_target(&["//test:rule2"]);
        let build_failed_message: Option<Option<String>> = result
            .get_build_failed_message()
            .map(|message| message.map(str::to_owned));

        let error_detail = "Executing genrule //test:rule1 failed: (Exit 1)";
        let Some(build_failed_message) = build_failed_message else {
            panic!(
                "no BuildFailedException: {:?}",
                t.test_case
                    .get_last_command_result()
                    .and_then(|r| r.get_failure_detail().map(|d| d.message.clone()))
            );
        };
        if t.keep_going {
            assert_eq!(build_failed_message, None);
        } else {
            let message = build_failed_message.expect("a BuildFailedException message");
            assert!(message.contains(error_detail), "{message:?}");
        }
        assert_contains_error(&t.test_case, error_detail);
        assert_output_for_stop_before_rewound_reexecution(&t.helper);
        let rewound_keys = rewound_keys.lock().clone();
        assert_only_actions_rewound(&rewound_keys);
        assert_contains_exactly(
            &rewound_artifact_owner_labels(&rewound_keys),
            &["//test:rule1"],
        );
        assert_output_for_rule2_not_created(&t.test_case);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:219 RewindingTest.intermediateActionRewound
#[test]
fn intermediate_action_rewound() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:908 RewindingTestsHelper.runIntermediateActionRewound
        // This test sets up three genrules, and makes the first execution of rule3 fail, saying
        // that the file produced by rule2 is missing but the file produced by rule1 is not.
        // Rule2 executes twice, consuming the file output from rule1 both times. Rule1 is not
        // executed a second time.
        t.test_case.write(
            "test/BUILD",
            &[
                "genrule(",
                "    name = \"rule1\",",
                "    srcs = [\"source_1.txt\"],",
                "    outs = [\"intermediate_1.txt\"],",
                "    cmd = \"(cat $< && echo from rule1) > $@\",",
                ")",
                "",
                "genrule(",
                "    name = \"rule2\",",
                "    srcs = [",
                "        \"intermediate_1.txt\",",
                "        \"source_2.txt\",",
                "    ],",
                "    outs = [\"intermediate_2.txt\"],",
                "    cmd = \"(cat $(SRCS) && echo from rule2) > $@\",",
                ")",
                "",
                "genrule(",
                "    name = \"rule3\",",
                "    srcs = [",
                "        \"intermediate_1.txt\",",
                "        \"intermediate_2.txt\",",
                "        \"source_3.txt\",",
                "    ],",
                "    outs = [\"output.inlined\"],",
                "    cmd = \"(cat $(SRCS) && echo from rule3) > $@\",",
                ")",
                "",
                "genrule(",
                "    name = \"consume_output\",",
                "    srcs = [\":output.inlined\"],",
                "    outs = [\"dummy.out\"],",
                "    cmd = \"touch $@\",",
                ")",
            ],
        );
        t.test_case.write("test/source_1.txt", &["source_1"]);
        t.test_case.write("test/source_2.txt", &["source_2"]);
        t.test_case.write("test/source_3.txt", &["source_3"]);

        t.helper
            .add_spawn_shim("Executing genrule //test:rule3", |spawn, context| {
                create_lost_inputs_exec_exception_named(spawn, context, &["intermediate_2.txt"])
            });

        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let output_file_contents = t.helper.build_and_get_output("test", &mut t.test_case);

        assert_eq!(
            output_file_contents,
            "source_1\nfrom rule1\nsource_1\nfrom rule1\nsource_2\nfrom rule2\nsource_3\nfrom rule3\n"
        );

        assert_contains_exactly_in_order(
            &t.helper.get_executed_spawn_descriptions(),
            &[
                "Executing genrule //test:rule1",
                "Executing genrule //test:rule2",
                "Executing genrule //test:rule3",
                "Executing genrule //test:rule2",
                "Executing genrule //test:rule3",
                "Executing genrule //test:consume_output",
            ],
        );

        t.helper.recorder.assert_events(
            /* run_once= */ &["Executing genrule //test:rule1"],
            /* completed_rewound= */ &["Executing genrule //test:rule2"],
            /* failed_rewound= */ &["Executing genrule //test:rule3"],
            /* action_rewinding_post_lost_input_counts= */ &[1],
        );

        let rewound_keys = rewound_keys.lock().clone();
        assert_only_actions_rewound(&rewound_keys);
        assert_contains_exactly(
            &rewound_artifact_owner_labels(&rewound_keys),
            &["//test:rule2"],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:224 RewindingTest.chainOfActionsRewound
#[test]
fn chain_of_actions_rewound() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:996 RewindingTestsHelper.runChainOfActionsRewound
        // This test exercises recursive rewinding. It sets up three genrules that depend on each
        // other in a chain. Rule1 and rule2 execute successfully their first time. When rule3
        // executes, it fails, saying that the file produced by rule2 is missing. When rule2 is
        // executed for the second time, it fails, saying that the file produced by rule1 is
        // missing. Thereafter, all executions succeed.
        t.test_case.write(
            "test/BUILD",
            &[
                "genrule(",
                "    name = \"rule1\",",
                "    srcs = [\"source_1.txt\"],",
                "    outs = [\"intermediate_1.txt\"],",
                "    cmd = \"(cat $< && echo from rule1) > $@\",",
                ")",
                "",
                "genrule(",
                "    name = \"rule2\",",
                "    srcs = [",
                "        \"intermediate_1.txt\",",
                "        \"source_2.txt\",",
                "    ],",
                "    outs = [\"intermediate_2.txt\"],",
                "    cmd = \"(cat $(SRCS) && echo from rule2) > $@\",",
                ")",
                "",
                "genrule(",
                "    name = \"rule3\",",
                "    srcs = [",
                "        \"intermediate_2.txt\",",
                "        \"source_3.txt\",",
                "    ],",
                "    outs = [\"output.inlined\"],",
                "    cmd = \"(cat $(SRCS) && echo from rule3) > $@\",",
                ")",
                "",
                "genrule(",
                "    name = \"consume_output\",",
                "    srcs = [\":output.inlined\"],",
                "    outs = [\"dummy.out\"],",
                "    cmd = \"touch $@\",",
                ")",
            ],
        );
        t.test_case.write("test/source_1.txt", &["source_1"]);
        t.test_case.write("test/source_2.txt", &["source_2"]);
        t.test_case.write("test/source_3.txt", &["source_3"]);

        let controller = t.helper.spawn_controller.clone();
        t.helper
            .add_spawn_shim("Executing genrule //test:rule3", move |spawn, context| {
                controller.add_spawn_shim(
                    "Executing genrule //test:rule2",
                    Box::new(
                        |other_spawn: &dyn Spawn, other_context: &dyn ActionExecutionContext| {
                            Ok(create_lost_inputs_exec_exception_named(
                                other_spawn,
                                other_context,
                                &["intermediate_1.txt"],
                            ))
                        },
                    ),
                );
                create_lost_inputs_exec_exception_named(spawn, context, &["intermediate_2.txt"])
            });

        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let output_file_contents = t.helper.build_and_get_output("test", &mut t.test_case);

        assert_eq!(
            output_file_contents,
            "source_1\nfrom rule1\nsource_2\nfrom rule2\nsource_3\nfrom rule3\n"
        );

        assert_contains_exactly_in_order(
            &t.helper.get_executed_spawn_descriptions(),
            &[
                "Executing genrule //test:rule1",
                "Executing genrule //test:rule2",
                "Executing genrule //test:rule3",
                "Executing genrule //test:rule2",
                "Executing genrule //test:rule1",
                "Executing genrule //test:rule2",
                "Executing genrule //test:rule3",
                "Executing genrule //test:consume_output",
            ],
        );

        t.helper.recorder.assert_events(
            /* run_once= */ &[],
            /* completed_rewound= */
            &[
                "Executing genrule //test:rule1",
                "Executing genrule //test:rule2",
            ],
            /* failed_rewound= */ &["Executing genrule //test:rule3"],
            /* action_rewinding_post_lost_input_counts= */ &[2],
        );

        let rewound_keys = rewound_keys.lock().clone();
        assert_only_actions_rewound(&rewound_keys);
        assert_contains_exactly(
            &rewound_artifact_owner_labels(&rewound_keys),
            &["//test:rule2", "//test:rule1"],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:229 RewindingTest.nondeterministicActionRewound
#[test]
fn nondeterministic_action_rewound() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:1085 RewindingTestsHelper.runNondeterministicActionRewound
        // This test demonstrates that rewinding works when rewound actions are nondeterministic.
        //
        // A nondeterministic genrule, rule1, produces output which is lost. The genrule rule2
        // uses this output and fails. The rewound nondeterministic action generates a new
        // output. This test asserts that rule2 uses the new output on its second try, by checking
        // rule2's output when it's used by rule3.
        t.test_case.write(
            "test/BUILD",
            &[
                "genrule(",
                "    name = \"rule1\",",
                "    srcs = [\"source_1.txt\"],",
                "    outs = [\"intermediate_1.inlined\"],",
                "    cmd = \"(cat $(location source_1.txt) && echo $$RANDOM) > $@\",",
                "    tags = [\"no-cache\"],",
                ")",
                "",
                "genrule(",
                "    name = \"rule2\",",
                "    srcs = [",
                "        \"source_2.txt\",",
                "        \"intermediate_1.inlined\",",
                "    ],",
                "    outs = [\"intermediate_2.inlined\"],",
                "    cmd = \"(cat $(SRCS) && echo from rule2) > $@\",",
                ")",
                "",
                "genrule(",
                "    name = \"rule3\",",
                "    srcs = [\"intermediate_2.inlined\"],",
                "    outs = [\"output.txt\"],",
                "    cmd = \"(cat $< && echo from rule3) > $@\",",
                ")",
            ],
        );
        t.test_case.write("test/source_1.txt", &["source_1"]);
        t.test_case.write("test/source_2.txt", &["source_2"]);

        let intermediate_1_first_content: Arc<Mutex<Option<String>>> = Arc::default();
        let first = intermediate_1_first_content.clone();
        t.helper
            .add_spawn_shim("Executing genrule //test:rule2", move |spawn, context| {
                let intermediate_1 = get_input_with_name(spawn, "intermediate_1.inlined");
                *first.lock() = Some(latin1_string_from_action_input(context, &intermediate_1));
                create_lost_inputs_exec_exception(context, &[intermediate_1])
            });

        let intermediate_1_second_content: Arc<Mutex<Option<String>>> = Arc::default();
        let second = intermediate_1_second_content.clone();
        t.helper
            .add_spawn_shim("Executing genrule //test:rule2", move |spawn, context| {
                let intermediate_1 = get_input_with_name(spawn, "intermediate_1.inlined");
                *second.lock() = Some(latin1_string_from_action_input(context, &intermediate_1));
                ExecResult::delegate()
            });

        let intermediate_2_content: Arc<Mutex<Option<String>>> = Arc::default();
        let content_2 = intermediate_2_content.clone();
        t.helper
            .add_spawn_shim("Executing genrule //test:rule3", move |spawn, context| {
                let intermediate_2 = get_input_with_name(spawn, "intermediate_2.inlined");
                *content_2.lock() = Some(latin1_string_from_action_input(context, &intermediate_2));
                ExecResult::delegate()
            });

        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let result = t.test_case.build_target(&["//test:rule3"]);
        assert!(
            result.is_success(),
            "build failed: {:?}",
            result.get_failure_detail()
        );

        let first_content = intermediate_1_first_content.lock().clone();
        let second_content = intermediate_1_second_content.lock().clone();
        assert_ne!(second_content, first_content);
        assert_eq!(
            intermediate_2_content.lock().clone(),
            Some(format!(
                "source_2\n{}from rule2\n",
                second_content.unwrap_or_default()
            ))
        );
        t.helper.spawn_controller.verify_all_shims_consumed();
        assert_contains_exactly_in_order(
            &t.helper.get_executed_spawn_descriptions(),
            &[
                "Executing genrule //test:rule1",
                "Executing genrule //test:rule2",
                "Executing genrule //test:rule1",
                "Executing genrule //test:rule2",
                "Executing genrule //test:rule3",
            ],
        );

        t.helper.recorder.assert_events(
            /* run_once= */ &["Executing genrule //test:rule3"],
            /* completed_rewound= */ &["Executing genrule //test:rule1"],
            /* failed_rewound= */ &["Executing genrule //test:rule2"],
            /* action_rewinding_post_lost_input_counts= */ &[1],
        );

        let rewound_keys = rewound_keys.lock().clone();
        assert_only_actions_rewound(&rewound_keys);
        assert_contains_exactly(
            &rewound_artifact_owner_labels(&rewound_keys),
            &["//test:rule1"],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:234 RewindingTest.parallelTrackSharedActionsRewound
#[test]
#[ignore = "its listener orders the shared actions on ADD_EXTERNAL_DEP events; Blaze's blocking evaluator has no external deps (Java's Environment.dependOnFuture, with which a shared action waits for the other execution and restarts; here it waits on its thread), so the event never happens; waits on the engine owner (blaze_skyframe): its evaluator has no external deps (dependOnFuture)"]
fn parallel_track_shared_actions_rewound() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:239 RewindingTest.treeFileArtifactRewound
#[test]
fn tree_file_artifact_rewound() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:1494 RewindingTestsHelper.runTreeFileArtifactRewound_spawnFailed
        let shim = |spawn: &dyn Spawn, context: &dyn ActionExecutionContext| {
            // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:1502 RewindingTestsHelper.getTreeFileArtifactRewoundLostInputs
            let lost_inputs = [get_input_with_name(spawn, "make_cc_dir.cc/file1.cc")];
            create_lost_inputs_exec_exception(context, &lost_inputs)
        };
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:1506 RewindingTestsHelper.runTreeFileArtifactRewound
        // This test demonstrates that rewinding works when an action fails due to a lost input
        // which is a generated TreeFileArtifact that is directly depended on: the failed action
        // directly depends on a file *contained in the tree*, and does *not* directly depend on
        // the tree itself.
        //
        // The compilation action "Compiling tree/make_cc_dir.cc/file1.cc" fails, saying that
        // "make_cc_dir.cc/file1.cc", one of the output files in the tree outputted by the
        // "make_cc" rule, is lost. The action that generated that tree, "Action
        // tree/make_cc_dir.cc", is rewound along with the failed compilation action.
        set_up_tree_artifact_package(&mut t.test_case);

        t.helper
            .add_spawn_shim("Compiling tree/make_cc_dir.cc/file1.cc", shim);

        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let result = t.test_case.build_target(&["//tree:consumes_tree"]);
        assert!(
            result.is_success(),
            "build failed: {:?}",
            result.get_failure_detail()
        );

        t.helper.spawn_controller.verify_all_shims_consumed();
        assert_contains_exactly(
            &t.helper.get_executed_spawn_descriptions(),
            &[
                "Action tree/make_cc_dir.cc",
                "Compiling tree/make_cc_dir.cc/file1.cc",
                "Action tree/make_cc_dir.cc",
                "Compiling tree/make_cc_dir.cc/file1.cc",
                "Compiling tree/make_cc_dir.cc/file2.cc",
                "Compiling tree/source_2.cc",
                "Linking tree/libconsumes_tree.so",
                "Linking tree/libconsumes_tree.a",
            ],
        );

        t.helper.recorder.assert_events(
            /* run_once= */
            &[
                "Compiling tree/make_cc_dir.cc/file2.cc",
                "Linking tree/libconsumes_tree.so",
                "Linking tree/libconsumes_tree.a",
            ],
            /* completed_rewound= */ &["Action tree/make_cc_dir.cc"],
            /* failed_rewound= */ &["Compiling tree/make_cc_dir.cc/file1.cc"],
            /* action_rewinding_post_lost_input_counts= */ &[1],
        );

        let rewound_keys = rewound_keys.lock().clone();
        assert_eq!(rewound_keys.len(), 1, "{rewound_keys:?}");
        assert_action_key(&rewound_keys[0], "//tree:make_cc", /* index= */ 0);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:245 RewindingTest.treeArtifactRewound_allFilesLost
#[test]
fn tree_artifact_rewound_all_files_lost() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:1553 RewindingTestsHelper.runTreeArtifactRewound_allFilesLost_spawnFailed
        // The linking action "Linking tree/libconsumes_tree.so" fails, saying that the "*.pic.o"
        // files produced by the compilation actions are lost. The linking action which failed is
        // reset along with those compilation actions.
        run_tree_artifact_rewound_when_tree_files_lost(
            t,
            &["make_cc_dir/file1.pic.o", "make_cc_dir/file2.pic.o"],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:251 RewindingTest.treeArtifactRewound_oneFileLost
#[test]
fn tree_artifact_rewound_one_file_lost() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:1575 RewindingTestsHelper.runTreeArtifactRewound_oneFileLost_spawnFailed
        // Like the all-files case, but only one of the tree's files is lost; *all* the
        // compilation actions whose outputs are included by the tree are rewound.
        run_tree_artifact_rewound_when_tree_files_lost(t, &["make_cc_dir/file1.pic.o"]);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:257 RewindingTest.actionTemplateExpansionRewound_notConcurrentWithTreeConsumers
#[test]
fn action_template_expansion_rewound_not_concurrent_with_tree_consumers() {
    use std::sync::atomic::{AtomicI64, Ordering};
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:1703 RewindingTestsHelper.runActionTemplateExpansionRewound_notConcurrentWithTreeConsumers
        // An action generated by an action template must not prepare for its re-execution while
        // a consumer of the tree artifact it populates is running: a rewound expansion action
        // synchronizes on the template rather than on itself. The rewound action also consumes
        // the output of another action of the same expansion, which must not deadlock.
        //
        // All consumers and the action that reports the lost input have to run concurrently for
        // the expansion to be rewound while the tree artifact is being read.
        ensure_minimum_jobs(&mut t.test_case, TREE_CONSUMER_COUNT + 1);
        t.test_case
            .add_options(&["--experimental_allow_map_directory"]);
        write_text(
            &t.test_case,
            "foo/defs.bzl",
            &DEFS.replace("COPY_TOOL_SCRIPT", COPY_TOOL_SCRIPT),
        );
        let consumers: Vec<String> = (0..TREE_CONSUMER_COUNT)
            .map(|i| CONSUMER.replace("{i}", &i.to_string()))
            .collect();
        write_text(
            &t.test_case,
            "foo/BUILD",
            &format!("{BUILD}{}", consumers.join("\n")),
        );

        // The first rewound action of a build waits for all in-flight actions to finish before
        // it prepares for its re-execution, which would mask the behavior under test. Rewind an
        // unrelated action first; all consumers depend on its output and thus can't start any
        // earlier.
        t.helper.add_spawn_shim(
            "Executing genrule //foo:warmup_consumer",
            |spawn, context| {
                create_lost_inputs_exec_exception_named(spawn, context, &["warmup.out"])
            },
        );

        // A consumer holds the read lock on the tree artifact from before its spawn shim runs
        // until after its spawn has been executed, so the count is a lower bound on the number
        // of consumers that are reading the tree artifact.
        let consumers_reading_tree = Arc::new(AtomicI64::new(0));
        let max_consumers_reading_during_expansion = Arc::new(AtomicI64::new(0));
        t.test_case
            .register_subscriber(Arc::new(ConsumerSpawnCounter {
                consumers_reading_tree: consumers_reading_tree.clone(),
            }));
        for i in 0..TREE_CONSUMER_COUNT {
            let reading = consumers_reading_tree.clone();
            t.helper
                .add_spawn_shim(&format!("Consuming //foo:consumer_{i}"), move |_, _| {
                    reading.fetch_add(1, Ordering::SeqCst);
                    ExecResult::delegate()
                });
        }
        // The expansion actions are the only writers, so they must never observe a reader. Both
        // of them run twice: once initially and once after the expansion has been rewound.
        for expansion_action in ["Mapping foo/mapped_dir (1)", "Mapping foo/mapped_dir (2)"] {
            for _run in 0..2 {
                let reading = consumers_reading_tree.clone();
                let max = max_consumers_reading_during_expansion.clone();
                t.helper.add_spawn_shim(expansion_action, move |_, _| {
                    max.fetch_max(reading.load(Ordering::SeqCst), Ordering::SeqCst);
                    ExecResult::delegate()
                });
            }
        }
        // Fails without executing a spawn, so that the expansion is rewound while the other
        // consumers are as likely as possible to still be reading the tree artifact.
        t.helper
            .add_spawn_shim("Consuming //foo:losing_consumer", |spawn, context| {
                let mapped_tree = get_tree_artifact_with_name(spawn, "mapped_dir");
                let lost = get_expanded_to_artifact("f1.out", &mapped_tree, spawn, context);
                create_lost_inputs_exec_exception(context, &[lost])
            });

        let result = t.test_case.build_target(&["//foo:all"]);
        assert!(
            result.is_success(),
            "build failed: {:?}",
            result.get_failure_detail()
        );

        t.helper.spawn_controller.verify_all_shims_consumed();
        assert_eq!(
            max_consumers_reading_during_expansion.load(Ordering::SeqCst),
            0,
            "the rewound action template expansion prepared for its re-execution while consumers \
             were still reading the tree artifact it populates"
        );
        // Rewinding an expanded action re-expands the template, so both actions of the chain
        // re-run.
        let executed_spawns = t.helper.get_executed_spawn_descriptions();
        let count = |d: &str| executed_spawns.iter().filter(|s| *s == d).count();
        assert_eq!(
            count("Mapping foo/mapped_dir (1)"),
            2,
            "{executed_spawns:?}"
        );
        assert_eq!(
            count("Mapping foo/mapped_dir (2)"),
            2,
            "{executed_spawns:?}"
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:262 RewindingTest.actionTemplateExpansionRewound_siblingActionsReExecuteConcurrently
#[test]
fn action_template_expansion_rewound_sibling_actions_re_execute_concurrently() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:1922 RewindingTestsHelper.runActionTemplateExpansionRewound_siblingActionsReExecuteConcurrently
        let concurrent_actions = 8;
        // All re-executed sibling actions have to run concurrently for the rendezvous below to
        // complete.
        ensure_minimum_jobs(&mut t.test_case, concurrent_actions);
        t.test_case
            .add_options(&["--experimental_allow_map_directory"]);
        let children: Vec<String> = (1..=concurrent_actions).map(|i| format!("f{i}")).collect();
        let seed_command = children
            .iter()
            .map(|child| format!("echo seed > $1/{child}"))
            .collect::<Vec<_>>()
            .join(" && ");
        write_text(
            &t.test_case,
            "foo/defs.bzl",
            &SIBLING_DEFS
                .replace("COPY_TOOL_SCRIPT", COPY_TOOL_SCRIPT)
                .replace("SEED_COMMAND", &seed_command),
        );
        write_text(&t.test_case, "foo/BUILD", SIBLING_BUILD);

        // The initial executions of the expansion actions pass through unmodified; per
        // description, shims are consumed in the order in which they were added.
        for child in &children {
            t.helper
                .add_spawn_shim(&format!("Mapping foo/mapped_dir {child}"), |_, _| {
                    ExecResult::delegate()
                });
        }
        // Each re-executed sibling waits for all other ones to start before running its spawn,
        // which can only succeed if all of them run concurrently.
        // (TestUtils.WAIT_TIMEOUT_SECONDS is Long.MAX_VALUE / 1000: no timeout.)
        let all_siblings_re_executing = Arc::new(std::sync::Barrier::new(concurrent_actions));
        for child in &children {
            let barrier = all_siblings_re_executing.clone();
            t.helper
                .add_spawn_shim(&format!("Mapping foo/mapped_dir {child}"), move |_, _| {
                    barrier.wait();
                    ExecResult::delegate()
                });
        }
        // Report all files of the tree artifact as lost so that every sibling action has to
        // re-execute regardless of how precisely rewinding translates lost files into rewound
        // expanded actions.
        let lost_children = children.clone();
        t.helper.add_spawn_shim(
            "Executing genrule //foo:losing_consumer",
            move |spawn, context| {
                let mapped_tree = get_tree_artifact_with_name(spawn, "mapped_dir");
                let lost: Vec<ActionInputRef> = lost_children
                    .iter()
                    .map(|child| {
                        get_expanded_to_artifact(
                            &format!("{child}.out"),
                            &mapped_tree,
                            spawn,
                            context,
                        )
                    })
                    .collect();
                create_lost_inputs_exec_exception(context, &lost)
            },
        );

        let result = t.test_case.build_target(&["//foo:losing_consumer"]);
        assert!(
            result.is_success(),
            "build failed: {:?}",
            result.get_failure_detail()
        );

        t.helper.spawn_controller.verify_all_shims_consumed();
        let executed_spawns = t.helper.get_executed_spawn_descriptions();
        let count = |d: &str| executed_spawns.iter().filter(|s| *s == d).count();
        for child in &children {
            assert_eq!(
                count(&format!("Mapping foo/mapped_dir {child}")),
                2,
                "{executed_spawns:?}"
            );
        }
        assert_eq!(
            count("Executing genrule //foo:losing_consumer"),
            2,
            "{executed_spawns:?}"
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:268 RewindingTest.generatedRunfilesRewound_allFilesLost
#[test]
fn generated_runfiles_rewound_all_files_lost() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2059 RewindingTestsHelper.runGeneratedRunfilesRewound_allFilesLost_spawnFailed
        // Rewinding must propagate across the runfiles tree artifacts and actions associated
        // with the runfiles.
        run_generated_runfiles_rewound(t, &["gen1.dat", "gen2.dat"]);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:273 RewindingTest.generatedRunfilesRewound_oneFileLost
#[test]
fn generated_runfiles_rewound_one_file_lost() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2071 RewindingTestsHelper.runGeneratedRunfilesRewound_oneFileLost_spawnFailed
        run_generated_runfiles_rewound(t, &["gen1.dat"]);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:278 RewindingTest.dupeDirectAndRunfilesDependencyRewound
#[test]
fn dupe_direct_and_runfiles_dependency_rewound() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2239 RewindingTestsHelper.runDupeDirectAndRunfilesDependencyRewound_spawnFailed
        let intermediate_1_first_content: Arc<Mutex<Option<String>>> = Arc::default();
        let first = intermediate_1_first_content.clone();
        let shim = move |spawn: &dyn Spawn, context: &dyn ActionExecutionContext| {
            // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2251 RewindingTestsHelper.getDupeDirectAndRunfilesDependencyRewoundLostInput
            let lost_input =
                get_runfiles_artifact_with_name(spawn, context, "intermediate_1.inlined");
            *first.lock() = Some(latin1_string_from_action_input(context, &lost_input));
            create_lost_inputs_exec_exception(context, &[lost_input])
        };
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2267 RewindingTestsHelper.runDupeDirectAndRunfilesDependencyRewound
        // Rewinding works when a lost input is both directly depended on and, via runfiles,
        // indirectly depended on by an action; it must invalidate both paths from the failed
        // action to the rewound generating action, the runfiles nodes after the artifact of the
        // lost input.
        mock_foo_binary(&t.test_case, "test/foo_binary.bzl");
        t.test_case.write(
            "test/BUILD",
            &[
                "load(\":foo_binary.bzl\", \"foo_binary\")",
                "genrule(",
                "    name = \"rule1\",",
                "    srcs = [],",
                "    outs = [\"intermediate_1.inlined\"],",
                "    cmd = \"echo $$RANDOM > $@\",",
                "    tags = [\"no-cache\"],",
                ")",
                "",
                "foo_binary(",
                "    name = \"tool\",",
                "    srcs = [\"tool.sh\"],",
                "    data = [\"intermediate_1.inlined\"],",
                ")",
                "",
                "genrule(",
                "    name = \"rule2\",",
                "    srcs = [],",
                "    outs = [\"intermediate_2.inlined\"],",
                "    cmd = \"($(location tool) && cat $(location intermediate_1.inlined) && \" +",
                "          \"echo from rule2) > $@\",",
                "    tools = [",
                "        \"intermediate_1.inlined\",",
                "        \"tool\",",
                "    ],",
                ")",
                "",
                "genrule(",
                "    name = \"rule3\",",
                "    srcs = [\"intermediate_2.inlined\"],",
                "    outs = [\"output.txt\"],",
                "    cmd = \"(cat $< && echo from rule3) > $@\",",
                ")",
            ],
        );
        // TestConstants.WORKSPACE_NAME is _main on Bazel.
        let tool = t.test_case.write(
            "test/tool.sh",
            &[
                "#!/bin/bash",
                "cat ${0}.runfiles/_main/test/intermediate_1.inlined",
                "echo 'from tool'",
            ],
        );
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        t.helper
            .add_spawn_shim("Executing genrule //test:rule2", shim);

        let intermediate_1_second_content: Arc<Mutex<Option<String>>> = Arc::default();
        let second = intermediate_1_second_content.clone();
        t.helper
            .add_spawn_shim("Executing genrule //test:rule2", move |spawn, context| {
                let intermediate_1 =
                    get_runfiles_artifact_with_name(spawn, context, "intermediate_1.inlined");
                *second.lock() = Some(latin1_string_from_action_input(context, &intermediate_1));
                ExecResult::delegate()
            });

        let intermediate_2_content: Arc<Mutex<Option<String>>> = Arc::default();
        let content_2 = intermediate_2_content.clone();
        t.helper
            .add_spawn_shim("Executing genrule //test:rule3", move |spawn, context| {
                let intermediate_2 = get_input_with_name(spawn, "intermediate_2.inlined");
                *content_2.lock() = Some(latin1_string_from_action_input(context, &intermediate_2));
                ExecResult::delegate()
            });

        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let result = t.test_case.build_target(&["//test:rule3"]);
        assert!(
            result.is_success(),
            "build failed: {:?}",
            result.get_failure_detail()
        );

        let first_content = intermediate_1_first_content.lock().clone();
        let second_content = intermediate_1_second_content.lock().clone();
        assert_ne!(second_content, first_content);
        let second_content = second_content.unwrap_or_default();
        assert_eq!(
            intermediate_2_content.lock().clone(),
            Some(format!(
                "{second_content}from tool\n{second_content}from rule2\n"
            ))
        );
        t.helper.spawn_controller.verify_all_shims_consumed();
        assert_contains_exactly_in_order(
            &t.helper.get_executed_spawn_descriptions(),
            &[
                "Executing genrule //test:rule1 [for tool]",
                "Executing genrule //test:rule2",
                "Executing genrule //test:rule1 [for tool]",
                "Executing genrule //test:rule2",
                "Executing genrule //test:rule3",
            ],
        );

        t.helper.recorder.assert_events(
            /* run_once= */ &["Executing genrule //test:rule3"],
            /* completed_rewound= */ &["Executing genrule //test:rule1 [for tool]"],
            /* failed_rewound= */ &["Executing genrule //test:rule2"],
            /* action_rewinding_post_lost_input_counts= */ &[1],
        );

        let rewound_keys = rewound_keys.lock().clone();
        let action_key = |key: &SkyKey| {
            key.downcast::<ActionExecutionKey>()
                .unwrap_or_else(|| panic!("{key:?} is not an action key"))
                .0
                .clone()
        };
        if build_runfile_manifests(&t.test_case) {
            assert_eq!(rewound_keys.len(), 5, "{rewound_keys:?}");
            let mut source_manifest_action_seen = false;
            for key in &rewound_keys[..4] {
                let key = action_key(key);
                let action_label = key.get_label().expect("label").get_canonical_form();
                if action_label == "//test:tool" {
                    match key.get_action_index() {
                        // SymlinkAction
                        0 => {}
                        1 => source_manifest_action_seen = true,
                        // SymlinkTreeAction
                        2 => assert!(source_manifest_action_seen),
                        _ => panic!(
                            "Unexpected action index. actionKey: {key:?}, rewoundKeys: {rewound_keys:?}"
                        ),
                    }
                } else {
                    assert_eq!(action_label, "//test:rule1");
                }
            }
            assert_action_key(&rewound_keys[4], "//test:tool", /* index= */ 3);
        } else {
            assert_eq!(rewound_keys.len(), 3, "{rewound_keys:?}");
            for key in &rewound_keys[..2] {
                let key = action_key(key);
                let action_label = key.get_label().expect("label").get_canonical_form();
                if action_label == "//test:tool" {
                    assert_eq!(key.get_action_index(), 0);
                } else {
                    assert_eq!(action_label, "//test:rule1");
                }
            }
            assert_action_key(&rewound_keys[2], "//test:tool", /* index= */ 1);
        }
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:283 RewindingTest.treeInRunfilesRewound
#[test]
fn tree_in_runfiles_rewound() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2408 RewindingTestsHelper.runTreeInRunfilesRewound_spawnFailed
        let shim = |spawn: &dyn Spawn, context: &dyn ActionExecutionContext| {
            // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2420 RewindingTestsHelper.getTreeInRunfilesRewoundTree
            let tree_artifact = get_runfiles_artifact_with_name(spawn, context, "gen_tree");
            // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2424 RewindingTestsHelper.getTreeInRunfilesRewoundLostInputs
            let lost_inputs = [
                get_expanded_to_artifact("gen1.out", &tree_artifact, spawn, context),
                get_expanded_to_artifact("gen2.out", &tree_artifact, spawn, context),
            ];
            create_lost_inputs_exec_exception(context, &lost_inputs)
        };
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2431 RewindingTestsHelper.runTreeInRunfilesRewound
        t.test_case.write(
            "middle/tree.bzl",
            &[
                "def _tree_impl(ctx):",
                "    tree_artifact = ctx.actions.declare_directory(ctx.attr.name + \"_dir\")",
                "    ctx.actions.run_shell(",
                "        inputs = ctx.files.srcs,",
                "        outputs = [tree_artifact],",
                "        command = '(echo \"tree1\" > $1/gen1.out) && (echo \"tree2\" > $1/gen2.out)',",
                "        arguments = [tree_artifact.path],",
                "    )",
                "    return DefaultInfo(",
                "        files = depset(direct = [tree_artifact]),",
                "        runfiles = ctx.runfiles(files = [tree_artifact]),",
                "    )",
                "",
                "tree = rule(",
                "    implementation = _tree_impl,",
                "    attrs = {\"srcs\": attr.label_list(allow_files = True)},",
                ")",
            ],
        );
        mock_foo_binary(&t.test_case, "middle/foo_binary.bzl");
        t.test_case.write(
            "middle/BUILD",
            &[
                "load(\":tree.bzl\", \"tree\")",
                "load(\":foo_binary.bzl\", \"foo_binary\")",
                "",
                "tree(",
                "    name = \"gen_tree\",",
                "    srcs = [\"source_1.txt\"],",
                ")",
                "",
                "foo_binary(",
                "    name = \"tool\",",
                "    srcs = [\"tool.sh\"],",
                "    data = [",
                "        \"source_2.txt\",",
                "        \":gen_tree\",",
                "    ],",
                ")",
                "",
                "genrule(",
                "    name = \"tool_user\",",
                "    srcs = [],",
                "    outs = [\"tool_user.out\"],",
                "    cmd = \"touch $(OUTS)\",",
                "    tools = [\"tool\"],",
                ")",
            ],
        );
        let tool = t.test_case.write("middle/tool.sh", &["#!/bin/bash"]);
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        t.test_case.write("middle/source_1.txt", &["source_1"]);
        t.test_case.write("middle/source_2.txt", &["source_2"]);

        t.helper
            .add_spawn_shim("Executing genrule //middle:tool_user", shim);

        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let result = t.test_case.build_target(&["//middle:tool_user"]);
        assert!(
            result.is_success(),
            "build failed: {:?}",
            result.get_failure_detail()
        );
        t.helper.spawn_controller.verify_all_shims_consumed();
        assert_contains_exactly_in_order(
            &t.helper.get_executed_spawn_descriptions(),
            &[
                "Action middle/gen_tree_dir [for tool]",
                "Executing genrule //middle:tool_user",
                "Action middle/gen_tree_dir [for tool]",
                "Executing genrule //middle:tool_user",
            ],
        );

        t.helper.recorder.assert_events(
            /* run_once= */ &[],
            /* completed_rewound= */ &["Action middle/gen_tree_dir [for tool]"],
            /* failed_rewound= */ &["Executing genrule //middle:tool_user"],
            /* action_rewinding_post_lost_input_counts= */ &[2],
        );

        let rewound_keys = rewound_keys.lock().clone();
        let action_key = |key: &SkyKey| {
            key.downcast::<ActionExecutionKey>()
                .unwrap_or_else(|| panic!("{key:?} is not an action key"))
                .0
                .clone()
        };
        let (expected_len, loop_end, tool_index) = if build_runfile_manifests(&t.test_case) {
            (6, 5, 3)
        } else {
            (4, 3, 1)
        };
        assert_eq!(rewound_keys.len(), expected_len, "{rewound_keys:?}");
        let mut i = 0;
        let mut source_manifest_action_seen = false;
        while i < loop_end {
            let key = action_key(&rewound_keys[i]);
            let action_label = key.get_label().expect("label").get_canonical_form();
            i += 1;
            if action_label == "//middle:tool" {
                if expected_len == 6 {
                    match key.get_action_index() {
                        // SymlinkAction
                        0 => {}
                        1 => source_manifest_action_seen = true,
                        // SymlinkTreeAction
                        2 => assert!(source_manifest_action_seen),
                        _ => panic!(
                            "Unexpected action index. actionKey: {key:?}, rewoundKeys: {rewound_keys:?}"
                        ),
                    }
                } else {
                    assert_eq!(key.get_action_index(), 0);
                }
            } else {
                assert_eq!(action_label, "//middle:gen_tree");
                assert_artifact_key(&rewound_keys[i], "middle/gen_tree_dir");
                i += 1;
            }
        }
        assert_action_key(&rewound_keys[i], "//middle:tool", tool_index);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:288 RewindingTest.inputsFromSameGeneratingActionSplitAmongNestedSetChildren
#[test]
fn inputs_from_same_generating_action_split_among_nested_set_children() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2565 RewindingTestsHelper.runInputsFromSameGeneratingActionSplitAmongNestedSetChildren
        t.test_case.write(
            "test/defs.bzl",
            &[
                "def _consumer_impl(ctx):",
                "    in1, in2, in3 = ctx.attr.three_output_genrule.files.to_list()",
                "    out = ctx.actions.declare_file(\"consumer.out\")",
                "    ctx.actions.run_shell(",
                "        outputs = [out],",
                "        # Arrange the inputs such that they are split among the depset's children.",
                "        inputs = depset([in1], transitive = [depset([in2, in3])]),",
                "        command = \"touch %s\" % out.path,",
                "        progress_message = \"Running consumer\",",
                "    )",
                "    return DefaultInfo(files = depset([out]))",
                "",
                "consumer = rule(",
                "    implementation = _consumer_impl,",
                "    attrs = {\"three_output_genrule\": attr.label(mandatory = True)},",
                ")",
            ],
        );
        t.test_case.write(
            "test/BUILD",
            &[
                "load(\":defs.bzl\", \"consumer\")",
                "",
                "genrule(",
                "    name = \"gen\",",
                "    outs = [",
                "        \"gen.out1\",",
                "        \"gen.out2\",",
                "        \"gen.out3\",",
                "    ],",
                "    cmd = \"touch $(OUTS)\",",
                ")",
                "",
                "consumer(",
                "    name = \"consumer\",",
                "    three_output_genrule = \":gen\",",
                ")",
            ],
        );

        t.helper
            .add_spawn_shim("Running consumer", |spawn, context| {
                create_lost_inputs_exec_exception_named(spawn, context, &["gen.out1"])
            });
        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);

        let result = t.test_case.build_target(&["//test:consumer"]);
        assert!(
            result.is_success(),
            "build failed: {:?}",
            result.get_failure_detail()
        );

        let rewound_keys = rewound_keys.lock().clone();
        assert_eq!(rewound_keys.len(), 1, "{rewound_keys:?}");
        assert_contains_exactly(
            &rewound_artifact_owner_labels(&rewound_keys),
            &["//test:gen"],
        );
        assert_contains_exactly_in_order(
            &t.helper.get_executed_spawn_descriptions(),
            &[
                "Executing genrule //test:gen",
                "Running consumer",
                "Executing genrule //test:gen",
                "Running consumer",
            ],
        );
        t.helper.recorder.assert_events(
            /* run_once= */ &[],
            /* completed_rewound= */ &["Executing genrule //test:gen"],
            /* failed_rewound= */ &["Running consumer"],
            /* action_rewinding_post_lost_input_counts= */ &[1],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:293 RewindingTest.generatedHeaderRewound_lostInInputDiscovery
#[test]
#[ignore = "not applicable (root, 2026-12-04, java-ignored): skipped on Bazel in Java (skipIfBazel: BuildIntegrationTestCase supports no include scanning or header modules on Bazel)"]
fn generated_header_rewound_lost_in_input_discovery() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:299 RewindingTest.generatedHeaderRewound_lostInActionExecution
#[test]
fn generated_header_rewound_lost_in_action_execution() {
    // skipIfNotLinux(): Blaze runs on Linux only.
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2713 RewindingTestsHelper.runGeneratedHeaderRewound_lostInActionExecution_spawnFailed
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2723 RewindingTestsHelper.runGeneratedHeaderRewound_lostInActionExecution
        // This test checks that rewinding works when the lost input is a generated header, and
        // the loss is found during action execution (after input discovery)
        //
        // This test also confirms that rewinding is compatible with critical-path tracking when
        // a non-shared action (like this test's compiling action) fails and is run a second time.
        write_generated_header_direct_dep_package(&t.test_case);

        t.helper
            .add_spawn_shim("Compiling genheader/consumes.cc", |spawn, context| {
                let header = get_generated_header_rewound_lost_input(spawn);
                create_lost_inputs_exec_exception(context, &[header])
            });

        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let result = t.test_case.build_target(&["//genheader:consumes_header"]);
        assert!(
            result.is_success(),
            "build failed: {:?}",
            result.get_failure_detail()
        );
        t.helper.spawn_controller.verify_all_shims_consumed();
        assert_contains_exactly(
            &t.helper.get_executed_spawn_descriptions(),
            &filter_executed_spawn_descriptions(&[
                "Executing genrule //genheader:gen_header",
                "Extracting include lines from genheader/consumes.cc",
                "Extracting include lines from tools/cpp/malloc.cc",
                "Compiling tools/cpp/malloc.cc",
                "Extracting include lines from tools/cpp/linkextra.cc",
                "Compiling tools/cpp/linkextra.cc",
                "Extracting include lines from blaze-out/k8-fastbuild/bin/genheader/gen.h",
                "Compiling genheader/consumes.cc",
                "Executing genrule //genheader:gen_header",
                "Compiling genheader/consumes.cc",
                "Linking genheader/consumes_header",
            ]),
        );

        t.helper.recorder.assert_events(
            /* run_once= */ &["Linking genheader/consumes_header"],
            /* completed_rewound= */ &["Executing genrule //genheader:gen_header"],
            /* failed_rewound= */ &["Compiling genheader/consumes.cc"],
            /* action_rewinding_post_lost_input_counts= */ &[1],
        );

        let rewound_keys = rewound_keys.lock();
        assert_only_actions_rewound(&rewound_keys);
        assert_contains_exactly(
            &rewound_artifact_owner_labels(&rewound_keys),
            &["//genheader:gen_header"],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:305 RewindingTest.generatedTransitiveHeaderRewound_lostInInputDiscovery
#[test]
#[ignore = "not applicable (root, 2026-12-04, java-ignored): skipped on Bazel in Java (skipIfBazel: BuildIntegrationTestCase supports no include scanning or header modules on Bazel)"]
fn generated_transitive_header_rewound_lost_in_input_discovery() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:311 RewindingTest.generatedTransitiveHeaderRewound_lostInActionExecution
#[test]
fn generated_transitive_header_rewound_lost_in_action_execution() {
    // skipIfNotLinux(): Blaze runs on Linux only.
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2859 RewindingTestsHelper.runGeneratedTransitiveHeaderRewound_lostInActionExecution_spawnFailed
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2870 RewindingTestsHelper.runGeneratedTransitiveHeaderRewound_lostInActionExecution
        // Like runGeneratedHeaderRewound_lostInActionExecution, this test checks that rewinding
        // works when the lost input is a generated header, except in this test, the header is
        // indirectly depended on.
        //
        // Note that only the target-graph dependency is indirect (i.e. the dependency between
        // ":consumes_header" and ":gen.h"). The Skyframe node corresponding to the compiling
        // action of ":consumes_header" directly depends on the "gen.h" artifact, though that
        // dependency is discovered during execution.
        write_generated_header_indirect_dep_package(&t.test_case);

        t.helper
            .add_spawn_shim("Compiling genheader/consumes.cc", |spawn, context| {
                let header = get_generated_header_rewound_lost_input(spawn);
                create_lost_inputs_exec_exception(context, &[header])
            });

        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let result = t.test_case.build_target(&["//genheader:consumes_header"]);
        assert!(
            result.is_success(),
            "build failed: {:?}",
            result.get_failure_detail()
        );
        t.helper.spawn_controller.verify_all_shims_consumed();
        assert_contains_exactly(
            &t.helper.get_executed_spawn_descriptions(),
            &filter_executed_spawn_descriptions(&[
                "Executing genrule //genheader:gen_header",
                "Extracting include lines from genheader/intermediate.cc",
                "Extracting include lines from tools/cpp/malloc.cc",
                "Compiling tools/cpp/malloc.cc",
                "Extracting include lines from tools/cpp/linkextra.cc",
                "Compiling tools/cpp/linkextra.cc",
                "Extracting include lines from genheader/consumes.cc",
                "Compiling genheader/intermediate.cc",
                "Extracting include lines from blaze-out/k8-fastbuild/bin/genheader/gen.h",
                "Compiling genheader/consumes.cc",
                "Executing genrule //genheader:gen_header",
                "Compiling genheader/consumes.cc",
                "Linking genheader/consumes_header",
            ]),
        );

        t.helper.recorder.assert_events(
            /* run_once= */
            &[
                "Linking genheader/consumes_header",
                "Compiling genheader/intermediate.cc",
            ],
            /* completed_rewound= */ &["Executing genrule //genheader:gen_header"],
            /* failed_rewound= */ &["Compiling genheader/consumes.cc"],
            /* action_rewinding_post_lost_input_counts= */ &[1],
        );

        let rewound_keys = rewound_keys.lock();
        assert_only_actions_rewound(&rewound_keys);
        assert_contains_exactly(
            &rewound_artifact_owner_labels(&rewound_keys),
            &["//genheader:gen_header"],
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:317 RewindingTest.doneToDirtyDepForNodeInError
#[test]
fn done_to_dirty_dep_for_node_in_error() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:2933 RewindingTestsHelper.runDoneToDirtyDepForNodeInError
        // Regression test for b/242179728: a failing action depends on another action which is
        // rewound between the time that the action fails and the dep is looked up for
        // signaling. In order: //foo:dep executes and produces dep.out1 and dep.out2;
        // //foo:fail, which depends on dep.out1, executes and fails (not a lost input);
        // //foo:other, which depends on dep.out2, observes a lost input and //foo:dep is
        // rewound; //foo:fail looks up //foo:dep for RDEP_ADDITION and observes it dirty.
        ensure_minimum_jobs(&mut t.test_case, 2);
        t.test_case.write(
            "foo/BUILD",
            &[
                "genrule(",
                "    name = \"other\",",
                "    srcs = [\":dep.out2\"],",
                "    outs = [\"other.out\"],",
                "    cmd = \"cp $< $@\",",
                ")",
                "",
                "genrule(",
                "    name = \"fail\",",
                "    srcs = [\":dep.out1\"],",
                "    outs = [\"fail.out\"],",
                "    cmd = \"false\",",
                ")",
                "",
                "genrule(",
                "    name = \"dep\",",
                "    outs = [",
                "        \"dep.out1\",",
                "        \"dep.out2\",",
                "    ],",
                "    cmd = \"touch $(OUTS)\",",
                ")",
            ],
        );
        let dep_done = Arc::new(CountDownLatch::new(1));
        let fail_executing = Arc::new(CountDownLatch::new(1));
        let dep_rewound = Arc::new(CountDownLatch::new(1));
        let fail_executing_shim = fail_executing.clone();
        t.helper
            .add_spawn_shim("Executing genrule //foo:fail", move |_spawn, _context| {
                fail_executing_shim.count_down();
                ExecResult::delegate()
            });
        t.helper
            .add_spawn_shim("Executing genrule //foo:other", |spawn, context| {
                create_lost_inputs_exec_exception_named(spawn, context, &["dep.out2"])
            });
        let (dep_done_l, dep_rewound_l) = (dep_done.clone(), dep_rewound.clone());
        t.test_case.inject_listener_at_start_of_next_build(Arc::new(
            move |key: &SkyKey, event_type: EventType, order: Order, context: &Context| {
                if is_action_execution_key(key, "//foo:fail")
                    && event_type == EventType::CreateIfAbsent
                {
                    dep_done_l.await_();
                } else if is_action_execution_key(key, "//foo:dep")
                    && event_type == EventType::SetValue
                    && order == Order::After
                {
                    dep_done_l.count_down();
                } else if is_action_execution_key(key, "//foo:dep")
                    && event_type == EventType::AddReverseDep
                    && order == Order::Before
                    && matches!(context, Context::Key(k) if is_action_execution_key(k, "//foo:fail"))
                {
                    dep_rewound_l.await_();
                } else if is_action_execution_key(key, "//foo:dep")
                    && event_type == EventType::MarkDirty
                    && order == Order::After
                {
                    dep_rewound_l.count_down();
                }
            },
        ));

        // assertThrows(BuildFailedException.class, () -> testCase.buildTarget("//foo:all"))
        let result = t.test_case.build_target(&["//foo:all"]);
        assert!(!result.is_success(), "the build succeeded");
        assert_contains_error(&t.test_case, "Executing genrule //foo:fail failed");
    });
}

/// `isActionExecutionKey(key, label)`: an action key of the target `label`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3613 RewindingTestsHelper.isActionExecutionKey
fn is_action_execution_key(key: &SkyKey, label: &str) -> bool {
    key.downcast::<ActionExecutionKey>().is_some_and(|k| {
        k.0.get_label()
            .is_some_and(|l| l.get_canonical_form() == label)
    })
}

/// `java.util.concurrent.CountDownLatch`.
struct CountDownLatch {
    count: Mutex<usize>,
    zero: parking_lot::Condvar,
}

impl CountDownLatch {
    fn new(count: usize) -> CountDownLatch {
        CountDownLatch {
            count: Mutex::new(count),
            zero: parking_lot::Condvar::new(),
        }
    }

    fn count_down(&self) {
        let mut count = self.count.lock();
        if *count > 0 {
            *count -= 1;
            if *count == 0 {
                self.zero.notify_all();
            }
        }
    }

    /// `await()`.
    fn await_(&self) {
        let mut count = self.count.lock();
        while *count > 0 {
            self.zero.wait(&mut count);
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:322 RewindingTest.flakyActionFailsAfterRewind_raceWithIndirectConsumer_undoneDuringInputChecking
#[test]
#[ignore = "its listener waits on the GET_BATCH(PREFETCH) of the ArtifactNestedSetKey when :top2 restarts after finding it undone; Blaze's blocking evaluator does not restart a function that finds an undone dep (it waits), so that prefetch never happens and the listener's latch would never open; waits on the engine owner (blaze_skyframe): its evaluator has no Skyframe restarts"]
fn flaky_action_fails_after_rewind_race_with_indirect_consumer_undone_during_input_checking() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:328 RewindingTest.discoveredCppModuleLost
#[test]
#[ignore = "not applicable (root, 2026-12-04, java-ignored): skipped on Bazel in Java (skipIfBazel: BuildIntegrationTestCase supports no include scanning or header modules on Bazel)"]
fn discovered_cpp_module_lost() {}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:334 RewindingTest.multipleLostInputsWithSameDigest_rewoundTogether
#[test]
fn multiple_lost_inputs_with_same_digest_rewound_together() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3191 RewindingTestsHelper.runMultipleLostInputsWithSameDigest_rewoundTogether
        t.test_case.write(
            "foo/BUILD",
            &[
                "genrule(name = \"top\", srcs = [\":dep1\", \":dep2\"], outs = [\"top.out\"], cmd = \"echo top >$@\")",
                "genrule(name = \"dep1\", outs = [\"dep1.out\"], cmd = \"echo dep > $@\")",
                "genrule(name = \"dep2\", outs = [\"dep2.out\"], cmd = \"echo dep > $@\")",
            ],
        );
        t.helper
            .add_spawn_shim("Executing genrule //foo:top", |spawn, context| {
                create_lost_inputs_exec_exception_named(spawn, context, &["dep1.out", "dep2.out"])
            });
        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);

        let result = t.test_case.build_target(&["//foo:top"]);
        assert!(
            result.is_success(),
            "build failed: {:?}",
            result.get_failure_detail()
        );

        t.helper.spawn_controller.verify_all_shims_consumed();
        assert_contains_exactly(
            &rewound_artifact_owner_labels(&rewound_keys.lock()),
            &["//foo:dep1", "//foo:dep2"],
        );
        assert_eq!(t.helper.recorder.get_action_rewound_events().len(), 1);
    });
}

/// `getExecPath(rootRelativePath)`: `rootRelativePath` (`bin/...`) under the output directory of
/// the last build's target configuration, as an exec path. With no build run yet it runs a null
/// build first, and clears the recorder (no stats for the null build).
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3693 RewindingTestsHelper.getExecPath
fn get_exec_path(
    test_case: &mut BuildIntegrationTestCase,
    recorder: &ActionEventRecorder,
    root_relative_path: &str,
) -> String {
    if test_case
        .get_target_configuration_from_last_build_result()
        .is_none()
    {
        // Need at least one build to get the configuration, so run a null build.
        // PORT: Java's buildTarget throws on a failed build; here the result is checked.
        let result = test_case.build_target(&[]);
        assert!(
            result.is_success(),
            "null build failed: {:?}",
            result.get_failure_detail()
        );
        recorder.clear(); // Don't record stats for the null build.
    }
    test_case
        .get_target_configuration_from_last_build_result()
        .expect("no configuration after a build")
        .get_output_directory(&blaze_cmdline::repository_name::MAIN)
        .get_exec_path()
        .get_relative_str(root_relative_path)
        .get_path_string()
        .to_owned()
}

/// The completion events recorded by [`record_target_complete_events`] /
/// [`record_aspect_complete_events`], by label (canonical form).
type CompleteEvents<E> = Arc<Mutex<indexmap::IndexMap<String, E>>>;

/// A subscriber recording the events of type `E` by label, failing on a duplicate.
struct CompleteEventRecorder<E> {
    events: CompleteEvents<E>,
    label: fn(&E) -> String,
    kind: &'static str,
}

impl<E: Clone + Send + Sync + 'static> blaze_events::EventBus for CompleteEventRecorder<E> {
    fn post(&self, event: Arc<dyn blaze_events::Postable>) {
        if let Some(e) = blaze_sky_exec::events::downcast_event::<E>(&event) {
            let label = (self.label)(e);
            let prev = self.events.lock().insert(label.clone(), e.clone());
            assert!(
                prev.is_none(),
                "IllegalStateException: Duplicate {} for {label}",
                self.kind
            );
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3654 RewindingTestsHelper.recordTargetCompleteEvents
fn record_target_complete_events(
    test_case: &BuildIntegrationTestCase,
) -> CompleteEvents<blaze_sky_exec::events::TargetCompleteEvent> {
    let events: CompleteEvents<blaze_sky_exec::events::TargetCompleteEvent> = Arc::default();
    test_case.register_subscriber(Arc::new(CompleteEventRecorder {
        events: events.clone(),
        label: |e: &blaze_sky_exec::events::TargetCompleteEvent| e.label.get_canonical_form(),
        kind: "TargetCompleteEvent",
    }));
    events
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3670 RewindingTestsHelper.recordAspectCompleteEvents
fn record_aspect_complete_events(
    test_case: &BuildIntegrationTestCase,
) -> CompleteEvents<blaze_sky_exec::events::AspectCompleteEvent> {
    let events: CompleteEvents<blaze_sky_exec::events::AspectCompleteEvent> = Arc::default();
    test_case.register_subscriber(Arc::new(CompleteEventRecorder {
        events: events.clone(),
        label: |e: &blaze_sky_exec::events::AspectCompleteEvent| e.label.get_canonical_form(),
        kind: "AspectCompleteEvent",
    }));
    events
}

/// Completion events for lost outputs should not be emitted until after rewinding completes.
/// Otherwise, stale artifact URIs may be published to the BEP.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3574 RewindingTestsHelper.listenForNoCompletionEventsBeforeRewinding
fn listen_for_no_completion_events_before_rewinding<E: Send + Sync + 'static>(
    test_case: &BuildIntegrationTestCase,
    lost_label: &'static str,
    events: &CompleteEvents<E>,
) {
    let events = events.clone();
    test_case.inject_listener_at_start_of_next_build(Arc::new(
        move |key: &SkyKey, event_type: EventType, _order: Order, _context: &Context| {
            if event_type == EventType::MarkDirty
                || (is_action_execution_key(key, lost_label) && event_type == EventType::SetValue)
            {
                assert!(
                    events.lock().is_empty(),
                    "completion event before rewinding"
                );
            }
        },
    ));
}

/// The parts of a completion event that `assertOutputsReported` reads.
trait EventReportingArtifacts {
    fn artifacts_by_output_group(
        &self,
    ) -> &[(String, blaze_sky_exec::events::ArtifactsInOutputGroup)];
    fn important_input_map(&self) -> &[(Artifact, FileArtifactValue)];
    #[allow(clippy::type_complexity)]
    fn important_tree_artifacts(
        &self,
    ) -> &[(
        Artifact,
        FileArtifactValue,
        Vec<(Artifact, FileArtifactValue)>,
    )];
}

macro_rules! event_reporting_artifacts {
    ($t:ty) => {
        impl EventReportingArtifacts for $t {
            fn artifacts_by_output_group(
                &self,
            ) -> &[(String, blaze_sky_exec::events::ArtifactsInOutputGroup)] {
                &self.artifacts_by_output_group
            }
            fn important_input_map(&self) -> &[(Artifact, FileArtifactValue)] {
                &self.important_input_map
            }
            fn important_tree_artifacts(
                &self,
            ) -> &[(
                Artifact,
                FileArtifactValue,
                Vec<(Artifact, FileArtifactValue)>,
            )] {
                &self.important_tree_artifacts
            }
        }
    };
}
event_reporting_artifacts!(blaze_sky_exec::events::TargetCompleteEvent);
event_reporting_artifacts!(blaze_sky_exec::events::AspectCompleteEvent);

/// `event.reportedArtifacts(OutputGroupFileModes.DEFAULT)` (every important output group:
/// `TargetCompleteEvent.toReportedArtifacts`) visited by the event's `CompletionContext` (built
/// from its important input map, as the build event stream builds it), compared with the exec
/// paths of `expected_root_relative_paths`.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3587 RewindingTestsHelper.assertOutputsReported
fn assert_outputs_reported(
    test_case: &mut BuildIntegrationTestCase,
    recorder: &ActionEventRecorder,
    event: &dyn EventReportingArtifacts,
    expected_root_relative_paths: &[&str],
) {
    use blaze_bep::events::completion_context::{
        ArtifactReceiver, CompletionContext, ImportantInputMap,
    };
    let mut important_input_map = ImportantInputMap::new();
    for (artifact, metadata) in event.important_input_map() {
        important_input_map.put(artifact.clone(), metadata.clone());
    }
    for (tree, metadata, children) in event.important_tree_artifacts() {
        important_input_map.put_tree_artifact(tree.clone(), metadata.clone(), children.clone());
    }
    let completion_context = CompletionContext::new(important_input_map, false);
    struct ExecPaths(Vec<String>);
    impl ArtifactReceiver for ExecPaths {
        fn accept(&mut self, artifact: &Artifact, _metadata: &FileArtifactValue) {
            self.0.push(artifact.get_exec_path_string().to_owned());
        }
        // Java adds `link.target().getExecPath()`. Google-internal: filesets; only the
        // unreleased fileset rule creates filesets (RuleClass.java:1517 has no caller at the
        // pin), so no build of this test reaches it.
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3605 RewindingTestsHelper.assertOutputsReported
        fn accept_fileset_mapping(&mut self, fileset: &Artifact) {
            panic!("no fileset in Bazel: {fileset}");
        }
    }
    let mut exec_paths = ExecPaths(Vec::new());
    for (_, group) in event.artifacts_by_output_group() {
        if group.important {
            completion_context.visit_artifacts(group.artifacts.to_list().iter(), &mut exec_paths);
        }
    }
    let expected_exec_paths: Vec<String> = expected_root_relative_paths
        .iter()
        .map(|path| get_exec_path(test_case, recorder, path))
        .collect();
    let expected: Vec<&str> = expected_exec_paths.iter().map(String::as_str).collect();
    assert_contains_exactly(&exec_paths.0, &expected);
}

/// The rewound keys are the action generating the lost tree, then the tree artifact.
// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:311 RewindingTestsHelper.assertTreeArtifactRewound
fn assert_tree_artifact_rewound(rewound_keys: &[SkyKey], lost_tree: &str) {
    assert_eq!(rewound_keys.len(), 2, "{rewound_keys:?}");
    let tree_artifact = rewound_keys[1]
        .downcast::<blaze_sky_exec::keys::ArtifactKey>()
        .unwrap_or_else(|| panic!("{:?} is not an artifact key", rewound_keys[1]));
    assert!(tree_artifact.0.is_tree_artifact());
    assert_eq!(tree_artifact.0.get_root_relative_path_string(), lost_tree);
    let generating_action = rewound_keys[0]
        .downcast::<ActionExecutionKey>()
        .unwrap_or_else(|| panic!("{:?} is not an action key", rewound_keys[0]));
    assert_eq!(
        generating_action.0,
        tree_artifact.0.get_generating_action_key()
    );
}

/// `ImmutableMultiset.copyOf(list).count(element)`.
fn count_of(list: &[String], element: &str) -> usize {
    list.iter().filter(|e| *e == element).count()
}

/// Truth's `containsNoDuplicates()`.
fn assert_contains_no_duplicates(list: &[String]) {
    let mut seen = std::collections::HashSet::new();
    for e in list {
        assert!(seen.insert(e), "duplicate {e:?} in {list:?}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:339 RewindingTest.lostTopLevelOutputWithRewindingDisabled
#[test]
fn lost_top_level_output_with_rewinding_disabled() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3211 RewindingTestsHelper.runLostTopLevelOutputWithRewindingDisabled
        t.test_case.write(
            "foo/BUILD",
            &["genrule(name = 'gen', outs = ['gen.out'], cmd = 'echo lost > $@')"],
        );
        t.test_case.add_options(&["--norewind_lost_inputs"]);
        let lost = get_exec_path(&mut t.test_case, &t.helper.recorder, "bin/foo/gen.out");
        t.helper.lost_outputs_module.add_lost_output(&lost);

        // assertThrows(BuildFailedException.class, () -> testCase.buildTarget("//foo:gen"))
        let result = t.test_case.build_target(&["//foo:gen"]);
        assert!(!result.is_success(), "the build succeeded");
        let failure_detail = result.get_failure_detail().cloned();
        t.helper
            .lost_outputs_module
            .verify_all_lost_outputs_consumed();
        match failure_detail.and_then(|d| d.category) {
            Some(blaze_protos::failure_details::failure_detail::Category::ActionRewinding(r)) => {
                assert_eq!(
                    r.code(),
                    blaze_protos::failure_details::action_rewinding::Code::LostOutputRewindingDisabled
                );
            }
            other => panic!("not an ActionRewinding failure: {other:?}"),
        }
        assert_contains_error(
            &t.test_case,
            "//foo:gen: Unexpected lost outputs (pass --rewind_lost_inputs to enable recovery): foo/gen.out",
        );
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:344 RewindingTest.topLevelOutputRewound_regularFile
#[test]
fn top_level_output_rewound_regular_file() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3226 RewindingTestsHelper.runTopLevelOutputRewound_regularFile
        t.test_case.write(
            "foo/defs.bzl",
            &[
                "def _lost_and_found_impl(ctx):",
                "    lost = ctx.actions.declare_file(\"lost.out\")",
                "    found = ctx.actions.declare_file(\"found.out\")",
                "    ctx.actions.run_shell(outputs = [lost], command = \"echo lost > %s\" % lost.path)",
                "    ctx.actions.run_shell(outputs = [found], command = \"echo found > %s\" % found.path)",
                "    return DefaultInfo(files = depset([lost, found]))",
                "",
                "lost_and_found = rule(implementation = _lost_and_found_impl)",
            ],
        );
        t.test_case.write(
            "foo/BUILD",
            &[
                "load(\":defs.bzl\", \"lost_and_found\")",
                "",
                "lost_and_found(name = \"lost_and_found\")",
            ],
        );
        let lost = get_exec_path(&mut t.test_case, &t.helper.recorder, "bin/foo/lost.out");
        t.helper.lost_outputs_module.add_lost_output(&lost);
        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let target_complete_events = record_target_complete_events(&t.test_case);
        listen_for_no_completion_events_before_rewinding(
            &t.test_case,
            "//foo:lost_and_found",
            &target_complete_events,
        );

        let result = t.test_case.build_target(&["//foo:lost_and_found"]);
        assert!(
            result.is_success(),
            "build failed: {:?}",
            result.get_failure_detail()
        );

        t.helper
            .lost_outputs_module
            .verify_all_lost_outputs_consumed();
        let rewound_keys = rewound_keys.lock().clone();
        assert_eq!(rewound_keys.len(), 1, "{rewound_keys:?}");
        assert_contains_exactly(
            &rewound_artifact_owner_labels(&rewound_keys),
            &["//foo:lost_and_found"],
        );
        let spawns = t.helper.get_executed_spawn_descriptions();
        assert_eq!(count_of(&spawns, "Action foo/lost.out"), 2, "{spawns:?}");
        assert_eq!(count_of(&spawns, "Action foo/found.out"), 1, "{spawns:?}");
        let events = target_complete_events.lock().clone();
        assert_eq!(
            events.keys().collect::<Vec<_>>(),
            vec!["//foo:lost_and_found"]
        );
        assert_outputs_reported(
            &mut t.test_case,
            &t.helper.recorder,
            &events["//foo:lost_and_found"],
            &["bin/foo/lost.out", "bin/foo/found.out"],
        );
        t.helper
            .recorder
            .assert_total_lost_output_counts_from_stats(&[1]);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:349 RewindingTest.topLevelOutputRewound_aspectOwned
#[test]
fn top_level_output_rewound_aspect_owned() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3267 RewindingTestsHelper.runTopLevelOutputRewound_aspectOwned
        t.test_case.write(
            "foo/defs.bzl",
            &[
                "def _lost_and_found_aspect_impl(target, ctx):",
                "    lost = ctx.actions.declare_file(\"lost.out\")",
                "    found = ctx.actions.declare_file(\"found.out\")",
                "    ctx.actions.run_shell(outputs = [lost], command = \"echo lost > %s\" % lost.path)",
                "    ctx.actions.run_shell(outputs = [found], command = \"echo found > %s\" % found.path)",
                "    return [OutputGroupInfo(default = depset([lost, found]))]",
                "",
                "lost_and_found_aspect = aspect(implementation = _lost_and_found_aspect_impl)",
            ],
        );
        t.test_case.write("foo/BUILD", &["filegroup(name = 'lib')"]);
        let lost = get_exec_path(&mut t.test_case, &t.helper.recorder, "bin/foo/lost.out");
        t.helper.lost_outputs_module.add_lost_output(&lost);
        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let aspect_complete_events = record_aspect_complete_events(&t.test_case);
        listen_for_no_completion_events_before_rewinding(
            &t.test_case,
            "//foo:lib",
            &aspect_complete_events,
        );

        t.test_case
            .add_options(&["--aspects=foo/defs.bzl%lost_and_found_aspect"]);
        let result = t.test_case.build_target(&["//foo:lib"]);
        assert!(
            result.is_success(),
            "build failed: {:?}",
            result.get_failure_detail()
        );

        t.helper
            .lost_outputs_module
            .verify_all_lost_outputs_consumed();
        let rewound_keys = rewound_keys.lock().clone();
        assert_eq!(rewound_keys.len(), 1, "{rewound_keys:?}");
        assert_contains_exactly(
            &rewound_artifact_owner_labels(&rewound_keys),
            &["//foo:lib"],
        );
        let action_key = rewound_keys[0]
            .downcast::<ActionExecutionKey>()
            .expect("an action key");
        // isInstanceOf(AspectKey.class): the key of the ASPECT function.
        assert!(
            action_key.0.get_action_lookup_key().0.function_name() == "ASPECT",
            "not an AspectKey: {:?}",
            action_key.0
        );
        let spawns = t.helper.get_executed_spawn_descriptions();
        assert_eq!(count_of(&spawns, "Action foo/lost.out"), 2, "{spawns:?}");
        assert_eq!(count_of(&spawns, "Action foo/found.out"), 1, "{spawns:?}");
        let events = aspect_complete_events.lock().clone();
        assert_eq!(events.keys().collect::<Vec<_>>(), vec!["//foo:lib"]);
        assert_outputs_reported(
            &mut t.test_case,
            &t.helper.recorder,
            &events["//foo:lib"],
            &["bin/foo/lost.out", "bin/foo/found.out"],
        );
        t.helper
            .recorder
            .assert_total_lost_output_counts_from_stats(&[1]);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:354 RewindingTest.topLevelOutputRewound_fileInTreeArtifact
#[test]
fn top_level_output_rewound_file_in_tree_artifact() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3305 RewindingTestsHelper.runTopLevelOutputRewound_fileInTreeArtifact
        t.test_case.write(
            "foo/defs.bzl",
            &[
                "def _lost_and_found_trees_impl(ctx):",
                "    lost_tree = ctx.actions.declare_directory(\"lost_tree\")",
                "    found_tree = ctx.actions.declare_directory(\"found_tree\")",
                "    ctx.actions.run_shell(",
                "        outputs = [lost_tree],",
                "        command = \"echo lost > %s/lost_file\" % lost_tree.path,",
                "    )",
                "    ctx.actions.run_shell(",
                "        outputs = [found_tree],",
                "        command = \"echo found > %s/found_file\" % found_tree.path,",
                "    )",
                "    return DefaultInfo(files = depset([lost_tree, found_tree]))",
                "",
                "lost_and_found_trees = rule(implementation = _lost_and_found_trees_impl)",
            ],
        );
        t.test_case.write(
            "foo/BUILD",
            &[
                "load(\":defs.bzl\", \"lost_and_found_trees\")",
                "",
                "lost_and_found_trees(name = \"lost_and_found_trees\")",
            ],
        );
        let lost = get_exec_path(
            &mut t.test_case,
            &t.helper.recorder,
            "bin/foo/lost_tree/lost_file",
        );
        t.helper.lost_outputs_module.add_lost_output(&lost);
        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let target_complete_events = record_target_complete_events(&t.test_case);
        listen_for_no_completion_events_before_rewinding(
            &t.test_case,
            "//foo:lost_and_found_trees",
            &target_complete_events,
        );

        let result = t.test_case.build_target(&["//foo:lost_and_found_trees"]);
        assert!(
            result.is_success(),
            "build failed: {:?}",
            result.get_failure_detail()
        );

        t.helper
            .lost_outputs_module
            .verify_all_lost_outputs_consumed();
        assert_tree_artifact_rewound(&rewound_keys.lock().clone(), "foo/lost_tree");
        let spawns = t.helper.get_executed_spawn_descriptions();
        assert_eq!(count_of(&spawns, "Action foo/lost_tree"), 2, "{spawns:?}");
        assert_eq!(count_of(&spawns, "Action foo/found_tree"), 1, "{spawns:?}");
        let events = target_complete_events.lock().clone();
        assert_eq!(
            events.keys().collect::<Vec<_>>(),
            vec!["//foo:lost_and_found_trees"]
        );
        assert_outputs_reported(
            &mut t.test_case,
            &t.helper.recorder,
            &events["//foo:lost_and_found_trees"],
            &[
                "bin/foo/lost_tree/lost_file",
                "bin/foo/found_tree/found_file",
            ],
        );
        t.helper
            .recorder
            .assert_total_lost_output_counts_from_stats(&[1]);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:359 RewindingTest.topLevelOutputRewound_partiallyBuiltTarget_regularFile
#[test]
fn top_level_output_rewound_partially_built_target_regular_file() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3353 RewindingTestsHelper.runTopLevelOutputRewound_partiallyBuiltTarget_regularFile
        t.test_case.write(
            "foo/defs.bzl",
            &[
                "def _lost_found_and_failed_impl(ctx):",
                "    lost = ctx.actions.declare_file(\"lost.out\")",
                "    found = ctx.actions.declare_file(\"found.out\")",
                "    failed = ctx.actions.declare_file(\"failed.out\")",
                "    ctx.actions.run_shell(",
                "        outputs = [lost, found],",
                "        command = \"echo lost > %s && echo found > %s\" % (lost.path, found.path),",
                "    )",
                "    ctx.actions.run_shell(outputs = [failed], inputs = [found], command = \"false\")",
                "    return DefaultInfo(files = depset([lost, found, failed]))",
                "",
                "lost_found_and_failed = rule(implementation = _lost_found_and_failed_impl)",
            ],
        );
        t.test_case.write(
            "foo/BUILD",
            &[
                "load(\":defs.bzl\", \"lost_found_and_failed\")",
                "",
                "lost_found_and_failed(name = \"lost_found_and_failed\")",
            ],
        );
        let lost = get_exec_path(&mut t.test_case, &t.helper.recorder, "bin/foo/lost.out");
        t.helper.lost_outputs_module.add_lost_output(&lost);
        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let target_complete_events = record_target_complete_events(&t.test_case);
        listen_for_no_completion_events_before_rewinding(
            &t.test_case,
            "//foo:lost_found_and_failed",
            &target_complete_events,
        );

        // assertThrows(BuildFailedException.class, ...)
        let result = t.test_case.build_target(&["//foo:lost_found_and_failed"]);
        assert!(!result.is_success(), "the build succeeded");

        t.helper
            .lost_outputs_module
            .verify_all_lost_outputs_consumed();
        let events = target_complete_events.lock().clone();
        assert_eq!(
            events.keys().collect::<Vec<_>>(),
            vec!["//foo:lost_found_and_failed"]
        );
        let event = &events["//foo:lost_found_and_failed"];
        assert!(event.failed);

        let rewound_keys = rewound_keys.lock().clone();
        let spawns = t.helper.get_executed_spawn_descriptions();
        if t.keep_going {
            assert_eq!(rewound_keys.len(), 1, "{rewound_keys:?}");
            assert_contains_exactly(
                &rewound_artifact_owner_labels(&rewound_keys),
                &["//foo:lost_found_and_failed"],
            );
            assert_eq!(count_of(&spawns, "Action foo/lost.out"), 2, "{spawns:?}");
            assert_eq!(count_of(&spawns, "Action foo/failed.out"), 1, "{spawns:?}");
            // The event is failed but still reports the built artifacts, including the one that
            // was lost.
            assert_outputs_reported(
                &mut t.test_case,
                &t.helper.recorder,
                event,
                &["bin/foo/lost.out", "bin/foo/found.out"],
            );
        } else {
            assert!(rewound_keys.is_empty(), "{rewound_keys:?}");
            assert_contains_no_duplicates(&spawns);
            // The event does not report the lost artifact because with --nokeep_going, we have
            // no opportunity to rewind after an error is observed.
            assert_outputs_reported(
                &mut t.test_case,
                &t.helper.recorder,
                event,
                &["bin/foo/found.out"],
            );
        }
        t.helper
            .recorder
            .assert_total_lost_output_counts_from_stats(&[1]);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:364 RewindingTest.topLevelOutputRewound_partiallyBuiltTarget_fileInTreeArtifact
#[test]
fn top_level_output_rewound_partially_built_target_file_in_tree_artifact() {
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3412 RewindingTestsHelper.runTopLevelOutputRewound_partiallyBuiltTarget_fileInTreeArtifact
        ensure_minimum_jobs(&mut t.test_case, 2);
        t.test_case.write(
            "foo/defs.bzl",
            &[
                "def _lost_tree_found_and_failed_impl(ctx):",
                "    lost_tree = ctx.actions.declare_directory(\"lost_tree\")",
                "    found = ctx.actions.declare_file(\"found.out\")",
                "    failed = ctx.actions.declare_file(\"failed.out\")",
                "    ctx.actions.run_shell(",
                "        outputs = [lost_tree, found],",
                "        command = \"echo lost > $1/lost_file && echo found > $2\",",
                "        arguments = [lost_tree.path, found.path],",
                "    )",
                "    ctx.actions.run_shell(outputs = [failed], inputs = [found], command = \"false\")",
                "    return DefaultInfo(files = depset([lost_tree, found, failed]))",
                "",
                "lost_tree_found_and_failed = rule(implementation = _lost_tree_found_and_failed_impl)",
            ],
        );
        t.test_case.write(
            "foo/BUILD",
            &[
                "load(\":defs.bzl\", \"lost_tree_found_and_failed\")",
                "",
                "lost_tree_found_and_failed(name = \"lost_tree_found_and_failed\")",
            ],
        );
        let lost = get_exec_path(
            &mut t.test_case,
            &t.helper.recorder,
            "bin/foo/lost_tree/lost_file",
        );
        t.helper.lost_outputs_module.add_lost_output(&lost);
        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let target_complete_events = record_target_complete_events(&t.test_case);
        listen_for_no_completion_events_before_rewinding(
            &t.test_case,
            "//foo:lost_tree_found_and_failed",
            &target_complete_events,
        );

        if !t.keep_going {
            // Block the failing action on the completion of the TreeArtifactValue (produced by
            // ArtifactFunction). Otherwise, the build may be aborted without considering it as
            // built, meaning it won't be observed to be lost.
            let tree_artifact_done = Arc::new(CountDownLatch::new(1));
            let done = tree_artifact_done.clone();
            t.test_case.inject_listener_at_start_of_next_build(Arc::new(
                move |key: &SkyKey, event_type: EventType, order: Order, _context: &Context| {
                    if key
                        .downcast::<blaze_sky_exec::keys::ArtifactKey>()
                        .is_some_and(|artifact| artifact.0.is_tree_artifact())
                        && event_type == EventType::SetValue
                        && order == Order::After
                    {
                        done.count_down();
                    }
                },
            ));
            t.helper
                .add_spawn_shim("Action foo/failed.out", move |_spawn, _context| {
                    tree_artifact_done.await_();
                    ExecResult::delegate()
                });
        }

        // assertThrows(BuildFailedException.class, ...)
        let result = t
            .test_case
            .build_target(&["//foo:lost_tree_found_and_failed"]);
        assert!(!result.is_success(), "the build succeeded");

        t.helper
            .lost_outputs_module
            .verify_all_lost_outputs_consumed();
        let events = target_complete_events.lock().clone();
        assert_eq!(
            events.keys().collect::<Vec<_>>(),
            vec!["//foo:lost_tree_found_and_failed"]
        );
        let event = &events["//foo:lost_tree_found_and_failed"];
        assert!(event.failed);

        let rewound_keys = rewound_keys.lock().clone();
        let spawns = t.helper.get_executed_spawn_descriptions();
        if t.keep_going {
            assert_tree_artifact_rewound(&rewound_keys, "foo/lost_tree");
            assert_eq!(count_of(&spawns, "Action foo/lost_tree"), 2, "{spawns:?}");
            assert_eq!(count_of(&spawns, "Action foo/failed.out"), 1, "{spawns:?}");
            // The event is failed but still reports the built artifacts, including the one that
            // was lost.
            assert_outputs_reported(
                &mut t.test_case,
                &t.helper.recorder,
                event,
                &["bin/foo/lost_tree/lost_file", "bin/foo/found.out"],
            );
        } else {
            assert!(rewound_keys.is_empty(), "{rewound_keys:?}");
            assert_contains_no_duplicates(&spawns);
            // The event does not report the lost artifact because with --nokeep_going, we have
            // no opportunity to rewind after an error is observed.
            assert_outputs_reported(
                &mut t.test_case,
                &t.helper.recorder,
                event,
                &["bin/foo/found.out"],
            );
        }
        t.helper
            .recorder
            .assert_total_lost_output_counts_from_stats(&[1]);
    });
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTest.java:369 RewindingTest.topLevelOutputRewound_ineffectiveRewinding
#[test]
fn top_level_output_rewound_ineffective_rewinding() {
    use blaze_sky_exec::rewinding::action_rewind_strategy::MAX_REPEATED_LOST_INPUTS;
    let worker = Worker::start();
    for_each_parameter_combination(&worker, |t| {
        // Java: src/test/java/com/google/devtools/build/lib/skyframe/rewinding/RewindingTestsHelper.java:3494 RewindingTestsHelper.runTopLevelOutputRewound_ineffectiveRewinding
        t.test_case.write(
            "foo/defs.bzl",
            &[
                "def _lost_and_found_impl(ctx):",
                "    lost = ctx.actions.declare_file(\"lost.out\")",
                "    found = ctx.actions.declare_file(\"found.out\")",
                "    ctx.actions.run_shell(outputs = [lost], command = \"echo lost > %s\" % lost.path)",
                "    ctx.actions.run_shell(outputs = [found], command = \"echo found > %s\" % found.path)",
                "    return DefaultInfo(files = depset([lost, found]))",
                "",
                "lost_and_found = rule(implementation = _lost_and_found_impl)",
            ],
        );
        t.test_case.write(
            "foo/BUILD",
            &[
                "load(\":defs.bzl\", \"lost_and_found\")",
                "",
                "lost_and_found(name = \"lost_and_found\")",
            ],
        );
        let output_exec_path =
            get_exec_path(&mut t.test_case, &t.helper.recorder, "bin/foo/lost.out");
        let bug_reporter = t.test_case.record_bug_reports_and_reinitialize();
        let rewound_keys = t.helper.collect_ordered_rewound_keys(&t.test_case);
        let target_complete_events = record_target_complete_events(&t.test_case);
        listen_for_no_completion_events_before_rewinding(
            &t.test_case,
            "//foo:lost_and_found",
            &target_complete_events,
        );

        for _ in 0..=MAX_REPEATED_LOST_INPUTS {
            let lost_outputs_module = t.helper.lost_outputs_module.clone();
            let output_exec_path = output_exec_path.clone();
            t.helper
                .add_spawn_shim("Action foo/lost.out", move |_spawn, _context| {
                    lost_outputs_module.add_lost_output(&output_exec_path);
                    ExecResult::delegate()
                });
        }

        // assertThrows(BuildFailedException.class, ...)
        let result = t.test_case.build_target(&["//foo:lost_and_found"]);
        assert!(!result.is_success(), "the build succeeded");
        let failure_detail = result
            .get_failure_detail()
            .cloned()
            .expect("failure detail");
        match &failure_detail.category {
            Some(blaze_protos::failure_details::failure_detail::Category::ActionRewinding(r)) => {
                assert_eq!(
                    r.code(),
                    blaze_protos::failure_details::action_rewinding::Code::LostOutputTooManyTimes
                );
            }
            other => panic!("not an ActionRewinding failure: {other:?}"),
        }

        let rewound_keys = rewound_keys.lock().clone();
        assert_only_actions_rewound(&rewound_keys);
        let expected_labels: Vec<&str> = vec!["//foo:lost_and_found"; MAX_REPEATED_LOST_INPUTS];
        assert_contains_exactly(
            &rewound_artifact_owner_labels(&rewound_keys),
            &expected_labels,
        );
        let spawns = t.helper.get_executed_spawn_descriptions();
        assert_eq!(
            count_of(&spawns, "Action foo/lost.out"),
            MAX_REPEATED_LOST_INPUTS + 1,
            "{spawns:?}"
        );

        // PORT: Java reads the digest from the rewound action's value in the server's graph
        // (getExistingValue(rewoundKeys.get(0)).getAllFileValues()); Blaze keeps no graph with
        // --notrack_incremental_state, so the digest is the SHA-256 (the default digest function)
        // of the output's content, "lost\n", with its size.
        let lost_content = b"lost\n";
        let digest = format!(
            "{}/{}",
            hex::encode(blaze_vfs::DigestHashFunction::Sha256.hash_bytes(lost_content)),
            lost_content.len()
        );
        let expected_error = format!(
            "Lost output foo/lost.out (digest {digest}), and rewinding was ineffective after {} \
             attempts.",
            MAX_REPEATED_LOST_INPUTS
        );
        assert_contains_error(&t.test_case, &expected_error);
        assert!(
            failure_detail.message.contains(&expected_error),
            "{:?} does not contain {expected_error:?}",
            failure_detail.message
        );
        let exceptions = bug_reporter.get_exceptions();
        assert_eq!(exceptions.len(), 1, "{exceptions:?}");
        assert!(exceptions[0].contains(&expected_error), "{exceptions:?}");

        // TargetCompleteEvent is failed and reports only the found output and not the lost
        // output.
        let events = target_complete_events.lock().clone();
        assert_eq!(
            events.keys().collect::<Vec<_>>(),
            vec!["//foo:lost_and_found"]
        );
        let event = &events["//foo:lost_and_found"];
        assert!(event.failed);
        assert_outputs_reported(
            &mut t.test_case,
            &t.helper.recorder,
            event,
            &["bin/foo/found.out"],
        );

        t.helper
            .recorder
            .assert_total_lost_output_counts_from_stats(&[MAX_REPEATED_LOST_INPUTS + 1]);
    });
}
