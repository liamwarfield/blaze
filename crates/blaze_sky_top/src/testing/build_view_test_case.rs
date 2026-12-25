//! Port of `analysis/util/BuildViewTestCase.java` and `analysis/util/AnalysisTestCase.java`
//! (src/test/java), with the parts of `testutil/FoundationTestCase.java`,
//! `analysis/util/BuildViewForTesting.java` and `testutil/MoreAsserts.java` they use: a scratch
//! workspace with the mock client of `analysis_mock.rs`, analyzed by the real loading,
//! configuration and analysis SkyFunctions as the `blaze` binary wires them
//! ([`SkyframeExecutor`]).
//!
//! Differences from the Java test environment (each is also marked `PORT:` where it applies):
//!
//! - **One graph per test case, an executor per command.** Java keeps one `SkyframeExecutor`
//!   per test case and builds a new one only in `initializeSkyframeExecutor` and
//!   `AnalysisTestCase.useRuleClassProvider`. Blaze's executor is made per command over the
//!   graph the server keeps ([`SkyframeIncrementalState`]); the harness keeps that graph for the
//!   whole test case and ends a "command" where Java changes what its executor evaluates with.
//!   The graph is reset only where Java builds a new executor (`use_rule_class_provider`,
//!   `set_extra_sky_functions`, `use_loading_only_mode`, Java's separate query executor). Java's
//!   tests never call `sync`: a file is checked only when the test invalidates it
//!   (`invalidateFilesUnderPathForTesting`). Blaze's command-start sync asks the diff awareness of
//!   the workspace, which here is the harness's ([`HarnessDiffAwareness`]): every file after
//!   `AnalysisTestCase.update`, `invalidatePackages`, `rewriteModuleDotBazel`,
//!   `setPackageOptions` and `setBuildLanguageOptions`; the one BUILD file after `scratchRule`;
//!   the files given to [`BuildViewTestCase::invalidate_files_under_path_for_testing`]; and none
//!   otherwise (`useConfiguration`, `injectExtraPrecomputedValues`). A scratch write alone checks
//!   nothing, as in Java: a package loaded before stays as it was until the test invalidates it.
//!   PORT: the invalidations go through the server's `handle_diffs` at the next command's start
//!   (Java applies them to its executor at once), and that sync also evaluates the ignored
//!   subdirectories and checks the external files, which Java's tests do not.
//! - **Real file system.** The workspace, the output base and the install base live under a
//!   fresh temporary directory (`/workspace` and an `InMemoryFileSystem` in Java). As in Java the
//!   install base is the workspace directory (`ServerDirectories(rootDirectory, outputBase,
//!   outputBase)`), so `@bazel_tools` is the mock's `embedded_tools/`.
//! - **Repositories.** Every module of the mock is a built-in module with a local path override
//!   (Java `BazelAnalysisMock.getBuiltinModules`), installed through
//!   [`SkyframeExecutor::create_with_builtin_modules`]; repositories are fetched by the real
//!   repository functions with the mock's `local_repository` rule. The registry is a local
//!   index registry at `moduleRoot` (Java's `FakeRegistry`, see `fake_registry.rs`): no network.
//! - **Rule class provider.** Bazel's (`BazelRuleClassProvider`), as the binary uses. Java's
//!   `TestRuleClassProvider` adds test-only native rules (`testing_dummy_rule`,
//!   `rule_with_*`, ...) and native test aspects; tests that use them stay ignored ("needs
//!   TestRuleClassProvider's test rules").
//! - **Mock toolchains.** The C++, Java and Python mocks copy the real rules from the prepared
//!   test dependencies (`test_deps.rs`; run `scripts/test-deps/prepare`) where Java copies them
//!   from the test's runfiles. Without them every test fails, naming the script.
//! - **Fail-fast handler.** Java's `failFastHandler` fails the test from inside the event
//!   handler. Here it records the first error event it receives; every harness call that
//!   evaluates checks it afterwards and panics with the event (so a test that expects errors
//!   removes it first, `reporter.remove_handler(&fail_fast_handler)`, as in Java).
//! - **Configurations** (`BuildViewTestCase`): `use_configuration` creates them, and they stay
//!   across the harness's commands until the next `use_configuration`, as Java's `targetConfig`
//!   and `execConfig` do ([`UseConfigurationState`]). Every argument is parsed by PARSED_FLAGS
//!   (Java `createBuildOptionsForTesting`, which applies `--flag_alias` and loads the Starlark
//!   build settings) in an executor with the native options; the configurations are then
//!   created by a new executor with the parsed options. In
//!   `AnalysisTestCase.useConfiguration` (Java: `StarlarkOptionsParser` with
//!   `SkyframeExecutorTargetLoader`, in `blaze_runtime`) and `createConfiguration(args)` they
//!   still fail with `unported!`.
//! - **Top-level aspects** (`update` with aspects): `BuildView.createTopLevelAspectKeys` is not
//!   ported; `update` passes them through and the product fails loudly.
//! - `getConfiguredTarget` evaluates the `ConfiguredTargetKey` directly and wraps the value with
//!   its target and configuration (Java runs `ConfiguredTargetAndDataProducer` in a test state
//!   machine); errors go through `SkyframeErrorProcessor.processAnalysisErrors` as in Java.

use std::sync::Arc;

use blaze_actions::actions::artifact::Artifact;
use blaze_actions::analysis::runfiles::Runfiles;
use blaze_analysis::aspect_key_creator::AspectKey;
use blaze_analysis::aspect_value::AspectValue;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configured_target_and_data::ConfiguredTargetAndData;
use blaze_analysis::configured_target_key::ConfiguredTargetKey;
use blaze_analysis::configured_target_value::ConfiguredTargetValue;
use blaze_analysis::providers::file_provider::{
    FileProvider, FilesToRunProvider, RunfilesProvider,
};
use blaze_build_config::bazel_rule_class_provider::BazelRuleClassProvider;
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_build_config::build_options::BuildOptions;
use blaze_cmdline::Label;
use blaze_collect::NestedSet;
use blaze_events::{
    Event, EventBus, EventCollector, EventHandler, EventKind, EventKindSet, ExtendedEventHandler,
    Postable, Reporter,
};
use blaze_optdefs::command::analysis_options::AnalysisOptions;
use blaze_optdefs::command::build_language_options::BuildLanguageOptions;
use blaze_optdefs::command::build_request_options::BuildRequestOptions;
use blaze_optdefs::command::execution_options::ExecutionOptions;
use blaze_optdefs::command::keep_going_option::KeepGoingOption;
use blaze_optdefs::command::loading_options::LoadingOptions;
use blaze_optdefs::command::loading_phase_threads_option::LoadingPhaseThreadsOption;
use blaze_optdefs::command::package_options::PackageOptions;
use blaze_optdefs::misc::repository_options::RepositoryOptions;
use blaze_options::definition::OptionsClassRef;
use blaze_options::{Options, OptionsClass, OptionsParser};
use blaze_packages::target::Target;
use blaze_sky_loading::diff_awareness::{
    BrokenDiffAwarenessException, DiffAwareness, DiffAwarenessFactory, DiffError,
    IncompatibleViewException, View,
};
use blaze_sky_loading::ignored_subdirectories::IgnoredSubdirectories;
use blaze_sky_loading::package_manager::{NoSuchThingOrInterrupted, TargetProvider};
use blaze_skyframe::{EvaluationResult, EvaluatorBuilder, Key, SkyKey, WalkableGraph};
use blaze_util::io::timestamp_granularity_monitor::TimestampGranularityMonitor;
use blaze_vfs::{ModifiedFileSet, Path, PathFragment, Root};
use indexmap::{IndexMap, IndexSet};
use parking_lot::Mutex;

use crate::build_view::{self, AnalysisResult, BuildViewError, BuildViewUpdateOptions};
use crate::incremental::{IncrementalCommand, KeepGraphMode, SkyframeIncrementalState};
use crate::skyframe_executor::{
    RuleClassProviders, SkyframeExecutor, SkyframeExecutorCreationError, SkyframeExecutorInputs,
    default_thread_count, get_configuration_from_graph,
};
use crate::testing::analysis_mock::{
    BazelAnalysisMock, PRODUCT_SPECIFIC_BUILD_LANG_OPTIONS, PRODUCT_SPECIFIC_FLAGS,
};
use crate::testing::fake_registry::FakeRegistry;
use crate::testing::mock_tools_config::MockToolsConfig;
use crate::testing::scratch::{Scratch, TestDirectory};

/// What `AnalysisTestCase.update` throws: the exceptions of `BuildView.update`
/// (`ViewCreationFailedException`, `InvalidConfigurationException`, `InterruptedException`) and
/// the loading phase's `TargetParsingException`, which is not a `ViewCreationFailedException`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:364 AnalysisTestCase.update
#[derive(Debug, Clone, thiserror::Error)]
pub enum UpdateError {
    /// `ViewCreationFailedException`.
    #[error("{message}")]
    ViewCreationFailed {
        message: String,
        failure_detail: blaze_protos::failure_details::FailureDetail,
    },
    /// `InvalidConfigurationException`.
    #[error("{}", .0.get_message())]
    InvalidConfiguration(blaze_build_config::fragment::InvalidConfigurationException),
    /// `InterruptedException`.
    #[error("interrupted")]
    Interrupted,
    /// `TargetParsingException` from `SkyframeExecutor.loadTargetPatternsWithFilters`.
    #[error("{}", .0.get_message())]
    TargetParsing(blaze_cmdline::TargetParsingException),
}

impl From<BuildViewError> for UpdateError {
    fn from(e: BuildViewError) -> Self {
        match e {
            BuildViewError::ViewCreationFailed {
                message,
                failure_detail,
            } => UpdateError::ViewCreationFailed {
                message,
                failure_detail,
            },
            BuildViewError::InvalidConfiguration(e) => UpdateError::InvalidConfiguration(e),
            BuildViewError::Interrupted => UpdateError::Interrupted,
            // BuildViewTestCase analyzes without the execution phase.
            other @ (BuildViewError::Execution(_) | BuildViewError::BuildTool(_)) => {
                panic!(
                    "IllegalStateException: an execution phase error in an analysis test: {other:?}"
                )
            }
        }
    }
}

/// `AnalysisTestUtil.artifactsToStrings(targetConfiguration, artifacts)`: `"src <exec path>"`
/// for a source artifact, `"<root name> <root-relative path>"` for a derived one, where the bin
/// and genfiles roots of the main repository are named `bin` and any other root `/`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:358 AnalysisTestUtil.artifactsToStrings
pub fn artifacts_to_strings<'a>(
    target_configuration: &blaze_build_config::build_configuration_value::BuildConfigurationValue,
    artifacts: impl IntoIterator<Item = &'a Artifact>,
) -> IndexSet<String> {
    use blaze_cmdline::repository_name::MAIN;
    let mut root_map: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for root in [
        target_configuration.get_bin_directory(&MAIN),
        // In preparation for merging genfiles/ and bin/, we don't differentiate them in tests
        // anymore
        target_configuration.get_genfiles_directory(&MAIN),
    ] {
        // `artifactRoot.getRoot().toString()`: the root's path.
        compute_root_paths(&root.get_root_path().to_string(), |path| {
            root_map.insert(path.to_string(), "bin".to_string())
        });
    }
    let mut files = IndexSet::new();
    for artifact in artifacts {
        let root = artifact.get_root();
        if root.is_source_root() {
            files.insert(format!("src {}", artifact.get_exec_path()));
        } else {
            // Find the most specific mapping.
            let name = compute_root_paths(&root.get_root().to_string(), |path| {
                root_map
                    .get(path)
                    .cloned()
                    .unwrap_or_else(|| "/".to_string())
            });
            files.insert(format!("{} {}", name, artifact.get_root_relative_path()));
        }
    }
    files
}

/// `AnalysisTestUtil.computeRootPaths(artifactRoot, function)`: applies `function` to the root
/// path and to its forms without the C++ and Android output-directory prefixes; returns the last
/// result.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:333 AnalysisTestUtil.computeRootPaths
fn compute_root_paths<U>(root_path: &str, mut function: impl FnMut(&str) -> U) -> U {
    // OUTPUT_PATH_CPP_PREFIX_PATTERN: (?<=bazel-out/)gcc[^/]*-grte-\w+-
    // OUTPUT_PATH_ANDROID_PREFIX_PATTERN: (?<=bazel-out/)android-
    let mut result = function(root_path);
    let cpp_replaced = replace_first_after_out(root_path, |rest| {
        // `gcc[^/]*-grte-\w+-`: the greedy `[^/]*` backtracks from the end of the path segment,
        // so the last `-grte-` that is followed by word characters and a `-` wins; `\w+` cannot
        // give back characters to find a `-` (word characters are not `-`).
        if !rest.starts_with("gcc") {
            return None;
        }
        let seg = &rest[..rest.find('/').unwrap_or(rest.len())];
        let bytes = seg.as_bytes();
        let mut p = seg.len();
        while let Some(pos) = seg[3..p].rfind("-grte-") {
            let start = 3 + pos;
            let w_start = start + "-grte-".len();
            let mut j = w_start;
            while j < seg.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            if j > w_start && j < seg.len() && bytes[j] == b'-' {
                return Some(j + 1);
            }
            // Try the next `-grte-` to the left (it may overlap this one).
            p = start + "-grte-".len() - 1;
        }
        None
    });
    if cpp_replaced != root_path {
        result = function(&cpp_replaced);
    }
    let android_replaced = replace_first_after_out(root_path, |rest| {
        rest.starts_with("android-").then_some("android-".len())
    });
    if android_replaced != root_path {
        result = function(&android_replaced);
    }
    result
}

/// `Pattern.compile("(?<=bazel-out/)" + p).matcher(s).replaceFirst("")`, where `match_len` gives
/// the length of `p`'s match at the start of the text after a `bazel-out/`.
fn replace_first_after_out(s: &str, match_len: impl Fn(&str) -> Option<usize>) -> String {
    const PREFIX: &str = "bazel-out/";
    let mut from = 0;
    while let Some(pos) = s[from..].find(PREFIX) {
        let rest_start = from + pos + PREFIX.len();
        if let Some(len) = match_len(&s[rest_start..]) {
            return format!("{}{}", &s[..rest_start], &s[rest_start + len..]);
        }
        from = from + pos + 1;
    }
    s.to_string()
}

/// A generating action known to be a `SpawnAction` (Java's `(SpawnAction)` cast of
/// `getGeneratingAction`): dereferences to the `SpawnAction`.
pub struct SpawnActionRef(blaze_actions::ActionRef);

impl SpawnActionRef {
    /// Java `(SpawnAction) action`.
    fn cast(action: blaze_actions::ActionRef) -> SpawnActionRef {
        if action
            .as_any()
            .downcast_ref::<blaze_actions::analysis::actions::spawn_action::SpawnAction>()
            .is_none()
        {
            panic!("java.lang.ClassCastException: {action:?} is not a SpawnAction");
        }
        SpawnActionRef(action)
    }

    /// The action itself.
    pub fn action(&self) -> &blaze_actions::ActionRef {
        &self.0
    }
}

impl std::ops::Deref for SpawnActionRef {
    type Target = blaze_actions::analysis::actions::spawn_action::SpawnAction;

    fn deref(&self) -> &Self::Target {
        self.0
            .as_any()
            .downcast_ref()
            .expect("checked in SpawnActionRef::cast")
    }
}

/// `BuildViewTestCase.findArtifactNamed(name, artifacts, context)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1027 BuildViewTestCase.findArtifactNamed
fn find_artifact_named(
    name: &str,
    artifacts: &blaze_collect::NestedSet<Artifact>,
    context: &str,
) -> Artifact {
    artifacts
        .to_list()
        .iter()
        .find(|a| artifact_named(name, a))
        .cloned()
        .unwrap_or_else(|| {
            panic!(
                "NoSuchElementException: Artifact named '{}' not found in {} ({})",
                name, context, artifacts
            )
        })
}

/// `BuildViewTestCase.artifactNamed(name)`: `name.equals(artifact.prettyPrint())`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:2013 BuildViewTestCase.artifactNamed
fn artifact_named(name: &str, artifact: &Artifact) -> bool {
    name == artifact.pretty_print()
}

/// `BuildViewTestCase.LOADING_PHASE_THREADS`.
pub const LOADING_PHASE_THREADS: usize = 20;

/// Test SkyFunctions added to the harness's executor ([`BuildViewTestCase::set_extra_sky_functions`]).
pub type ExtraSkyFunctions = Arc<dyn Fn(EvaluatorBuilder) -> EvaluatorBuilder + Send + Sync>;

/// A test's builtin modules ([`BuildViewTestCase::set_builtin_modules`]).
pub type BuiltinModules = Arc<
    dyn Fn(&Path) -> IndexMap<String, blaze_bzlmod_model::module::NonRegistryOverride>
        + Send
        + Sync,
>;

/// A `PrecomputedValue.injected(...)` of `injectExtraPrecomputedValues` (the values tests inject).
#[derive(Clone, Debug)]
pub enum InjectedPrecomputedValue {
    /// `ModuleFileFunction.IGNORE_DEV_DEPS`.
    IgnoreDevDeps(bool),
    /// `RepoMetadataRequirements.REQUIRE_REPO_EXTENSION_METADATA`.
    RequireRepoExtensionMetadata(blaze_repo_rules::precomputed::RequireRepoExtensionMetadataMode),
}

/// Java `FoundationTestCase.failFastHandler`: fails the test on an error event.
///
/// PORT: records the first error; the harness panics with it after the evaluation that reported
/// it (module documentation).
// Java: src/test/java/com/google/devtools/build/lib/testutil/FoundationTestCase.java:62 FoundationTestCase.failFastHandler
#[derive(Default)]
pub struct FailFastHandler {
    first_error: Mutex<Option<String>>,
}

impl EventHandler for FailFastHandler {
    fn handle(&self, event: &Event) {
        if EventKind::ERRORS.contains(event.get_kind()) {
            let mut first = self.first_error.lock();
            if first.is_none() {
                *first = Some(event.to_string());
            }
        }
    }
}

impl FailFastHandler {
    fn check(&self) {
        if let Some(event) = self.first_error.lock().take() {
            panic!("{event}");
        }
    }
}

/// Java `FoundationTestCase.eventBus` with the recorders tests register on it
/// (`BuildViewTestBase.AnalysisFailureRecorder`, `LoadingFailureRecorder`, ...): every posted
/// event, in order.
#[derive(Default)]
pub struct RecordingEventBus {
    events: Mutex<Vec<Arc<dyn Postable>>>,
}

impl EventBus for RecordingEventBus {
    fn post(&self, event: Arc<dyn Postable>) {
        self.events.lock().push(event);
    }
}

impl RecordingEventBus {
    /// The posted events of type `T`, in order (a `@Subscribe` method for `T`).
    pub fn get<T: Postable + Clone>(&self) -> Vec<T> {
        self.events
            .lock()
            .iter()
            .filter_map(|e| {
                let any: &dyn std::any::Any = &**e;
                any.downcast_ref::<T>().cloned()
            })
            .collect()
    }

    /// How many events of type `T` were posted (for event types without `Clone`).
    pub fn count<T: Postable>(&self) -> usize {
        self.events
            .lock()
            .iter()
            .filter(|e| {
                let any: &dyn std::any::Any = &***e;
                any.is::<T>()
            })
            .count()
    }

    /// Forgets the posted events (Java: a new `EventBus` per `update`).
    pub fn clear(&self) {
        self.events.lock().clear();
    }
}

/// `AnalysisTestCase.Flag`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:117 AnalysisTestCase.Flag
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Flag {
    KeepGoing,
    /// Configurations that only include the fragments a target needs to properly analyze.
    TrimmedConfigurations,
    /// Use --default_visibility=public.
    PublicVisibility,
    /// Use --cpu=k8 --host_cpu=k8.
    CpuK8,
    /// Use the product-specific flags (TestConstants.PRODUCT_SPECIFIC_FLAGS).
    ProductSpecificFlags,
}

/// `AnalysisTestCase.FlagBuilder`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:129 AnalysisTestCase.FlagBuilder
#[derive(Clone, Debug, Default)]
pub struct FlagBuilder {
    flags: IndexSet<Flag>,
}

impl FlagBuilder {
    pub fn with(mut self, flag: Flag) -> Self {
        self.flags.insert(flag);
        self
    }

    pub fn contains(&self, flag: Flag) -> bool {
        self.flags.contains(&flag)
    }
}

/// Which Java base class the harness stands for: they differ in their configuration defaults
/// and in how `getConfiguredTarget` relates to `update`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestCaseKind {
    /// `BuildViewTestCase`.
    BuildView,
    /// `AnalysisTestCase` (`defaultFlags()`: public visibility, `--cpu=k8`, product flags).
    Analysis,
    /// `ConfigurationTestCase` (see `configuration_test_case.rs`): no default visibility, the
    /// product flags, and only the target configuration is created with the executor.
    Configuration,
}

/// What the harness's next command checks of the workspace (module documentation): `None`
/// nothing, else the union of the sets given since the last command started.
// PORT: no Java counterpart: Java's tests apply `invalidateFilesUnderPathForTesting` to their
// executor at once; here it is the diff the next command's sync reads.
#[derive(Default)]
struct PendingFiles(Mutex<Option<ModifiedFileSet>>);

impl PendingFiles {
    /// Adds `modified` to what the next command checks.
    fn add(&self, modified: ModifiedFileSet) {
        let mut pending = self.0.lock();
        let merged = match pending.take() {
            None => modified,
            Some(previous)
                if previous.treat_everything_as_modified()
                    || modified.treat_everything_as_modified() =>
            {
                ModifiedFileSet::EVERYTHING_MODIFIED
            }
            Some(previous) => ModifiedFileSet::builder()
                .modify_all(previous.modified_source_files().iter().cloned())
                .modify_all(modified.modified_source_files().iter().cloned())
                .build(),
        };
        *pending = Some(merged);
    }

    fn take(&self) -> ModifiedFileSet {
        self.0
            .lock()
            .take()
            .unwrap_or_else(ModifiedFileSet::nothing_modified)
    }
}

/// The harness's `DiffAwareness.Factory`: the diff awareness of the workspace root.
// PORT: no Java counterpart (module documentation).
struct HarnessDiffAwarenessFactory {
    workspace: Root,
    pending: Arc<PendingFiles>,
}

impl DiffAwarenessFactory for HarnessDiffAwarenessFactory {
    fn maybe_create(
        &self,
        path_entry: &Root,
        _ignored_paths: &IgnoredSubdirectories,
        _options: &blaze_optdefs::command::local_diff_awareness::LocalDiffAwarenessOptions,
    ) -> Option<Box<dyn DiffAwareness>> {
        if *path_entry != self.workspace {
            return None;
        }
        Some(Box::new(HarnessDiffAwareness {
            pending: self.pending.clone(),
            next_view: 0,
        }))
    }
}

/// A view of the harness's diff awareness: the files queued when it was taken.
struct HarnessView {
    number: u64,
    modified: ModifiedFileSet,
}

impl std::fmt::Display for HarnessView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HarnessView({})", self.number)
    }
}

impl View for HarnessView {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The harness's `DiffAwareness`: the diff between two views is what the test case queued
/// ([`PendingFiles`]) before the newer one was taken.
// PORT: no Java counterpart (module documentation).
struct HarnessDiffAwareness {
    pending: Arc<PendingFiles>,
    next_view: u64,
}

impl DiffAwareness for HarnessDiffAwareness {
    fn get_current_view(
        &mut self,
        _options: &blaze_optdefs::command::local_diff_awareness::LocalDiffAwarenessOptions,
    ) -> Result<Arc<dyn View>, BrokenDiffAwarenessException> {
        self.next_view += 1;
        Ok(Arc::new(HarnessView {
            number: self.next_view,
            modified: self.pending.take(),
        }))
    }

    fn get_diff(
        &mut self,
        _old_view: Option<&Arc<dyn View>>,
        new_view: &Arc<dyn View>,
    ) -> Result<ModifiedFileSet, DiffError> {
        match new_view.as_any().downcast_ref::<HarnessView>() {
            Some(view) => Ok(view.modified.clone()),
            None => Err(DiffError::IncompatibleView(IncompatibleViewException(
                format!("{new_view} is not a view of the harness"),
            ))),
        }
    }

    fn name(&self) -> &'static str {
        "harness"
    }

    fn close(&mut self) {}
}

/// The test case's `TimestampGranularityMonitor` clock: `BlazeClock.instance()`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:280 BuildViewTestCase.initializeSkyframeExecutor
struct HarnessClock;

impl blaze_util::profiler::Clock for HarnessClock {
    fn current_time_millis(&self) -> i64 {
        blaze_events::blaze_clock::instance().current_time_millis()
    }

    fn nano_time(&self) -> i64 {
        blaze_events::blaze_clock::instance().nano_time()
    }
}

/// The graph of `AnalysisTestCase.analysisResult` once its command has ended: each read goes to
/// the server's graph now (the kept graph, as Java's result reads the executor's
/// `memoizingEvaluator`, which outlives the commands).
///
/// PORT: Java's result keeps its graph at no cost: `BuildView.update` builds the result's
/// `ActionGraph` over `skyframeAnalysisResult.getWalkableGraph()` (BuildView.java:713), a
/// `DelegatingWalkableGraph` over the evaluator's one in-memory graph
/// (AbstractInMemoryMemoizingEvaluator.java:186), and `AnalysisTestCase` keeps the result in its
/// field until the next `update` (AnalysisTestCase.java:157, :419). Blaze's next command reuses
/// the kept graph only when nothing else holds its evaluator (`check_kept_graph_unshared`), so
/// the stored result holds the server state instead and finds the graph on each read.
// Java: com/google/devtools/build/lib/analysis/BuildView.java:216 BuildView.update
// Java: com/google/devtools/build/skyframe/AbstractInMemoryMemoizingEvaluator.java:186 AbstractInMemoryMemoizingEvaluator.evaluate
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:157 AnalysisTestCase.analysisResult
///
/// A reset (Java: a new executor; the old result still reads the old executor's graph) hands
/// the graph to the result first ([`DetachedGraph`]); reads then go to that graph.
struct HarnessWalkableGraph {
    state: Arc<SkyframeIncrementalState>,
    detached: Arc<DetachedGraph>,
}

/// The graph a stored result keeps once the test case's graph was reset, with a lease on the
/// build arena its values were made in.
#[derive(Default)]
struct DetachedGraph(
    std::sync::OnceLock<(
        Arc<blaze_skyframe::Evaluator>,
        blaze_util::build_arena::Lease,
    )>,
);

impl HarnessWalkableGraph {
    fn new(state: Arc<SkyframeIncrementalState>) -> HarnessWalkableGraph {
        HarnessWalkableGraph {
            state,
            detached: Arc::default(),
        }
    }

    fn graph(&self) -> Arc<blaze_skyframe::Evaluator> {
        if let Some((evaluator, _)) = self.detached.0.get() {
            return evaluator.clone();
        }
        match self.state.current_evaluator() {
            Some(evaluator) => evaluator,
            // A result is stored only after an update made a graph, and `reset_graph` hands
            // that graph to the stored result before dropping it.
            None => {
                unreachable!("the stored analysis result's graph was neither kept nor handed over")
            }
        }
    }
}

impl WalkableGraph for HarnessWalkableGraph {
    fn get_value(&self, key: &SkyKey) -> Option<blaze_skyframe::SkyValue> {
        self.graph().get_value(key)
    }

    fn get_successful_values(&self, keys: &[SkyKey]) -> Vec<(SkyKey, blaze_skyframe::SkyValue)> {
        self.graph().get_successful_values(keys)
    }

    fn get_missing_and_exceptions(
        &self,
        keys: &[SkyKey],
    ) -> Vec<(SkyKey, Option<blaze_skyframe::SkyError>)> {
        self.graph().get_missing_and_exceptions(keys)
    }

    fn get_exception(&self, key: &SkyKey) -> Option<blaze_skyframe::SkyError> {
        self.graph().get_exception(key)
    }

    fn is_cycle(&self, key: &SkyKey) -> bool {
        self.graph().is_cycle(key)
    }

    fn get_direct_deps(&self, key: &SkyKey) -> Vec<SkyKey> {
        self.graph().get_direct_deps(key)
    }

    fn get_reverse_deps(&self, keys: &[SkyKey]) -> Vec<(SkyKey, Vec<SkyKey>)> {
        self.graph().get_reverse_deps(keys)
    }

    fn visit_value_and_direct_deps(
        &self,
        key: &SkyKey,
        visit_dep: &mut dyn FnMut(&SkyKey),
    ) -> Option<blaze_skyframe::SkyValue> {
        self.graph().visit_value_and_direct_deps(key, visit_dep)
    }
}

/// The evaluator and the configurations of the current state.
struct ExecutorState {
    executor: SkyframeExecutor,
    /// `None` in loading-only mode ([`BuildViewTestCase::use_loading_only_mode`]).
    target_config: Option<Arc<BuildConfigurationValue>>,
    /// `None` for [`TestCaseKind::Configuration`], which creates exec configurations on request.
    exec_config: Option<Arc<BuildConfigurationValue>>,
    /// The options the configurations were created from (`AnalysisTestCase.buildOptions`).
    build_options: Arc<BuildOptions>,
    /// The parsed options (`AnalysisTestCase.optionsParser`).
    options: Arc<OptionsParser>,
}

/// `targetConfig` and `execConfig` of a `BuildViewTestCase`, with the options they were created
/// from: made by `useConfiguration` (which `initializeSkyframeExecutor` also calls,
/// BuildViewTestCase.java:365) and kept until the next one. `setBuildLanguageOptions`,
/// `setPackageOptions` and `setPackageAndBuildLanguageOptions` (:527-548) leave them: they only
/// prepare package loading (`setUpSkyframe`, :499) and invalidate files
/// (`invalidatePackages(false)`, :603-608). `invalidatePackages()` (:593, :617;
/// `rewriteModuleDotBazel`, :1220) and a new executor (`initializeSkyframeExecutor`, :256-366)
/// make them again.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:229 BuildViewTestCase.targetConfig
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:230 BuildViewTestCase.execConfig
struct UseConfigurationState {
    target_config: Arc<BuildConfigurationValue>,
    exec_config: Arc<BuildConfigurationValue>,
    build_options: Arc<BuildOptions>,
    /// The precomputed `BASELINE_CONFIGURATION` and `BASELINE_EXEC_CONFIGURATION` of
    /// `createBuildView`'s `setBaselineConfiguration`, which Java's executor keeps.
    baseline: Arc<BuildOptions>,
    baseline_exec: Arc<BuildOptions>,
}

/// Java `BuildViewTestCase` / `AnalysisTestCase` (see the module documentation).
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:212 BuildViewTestCase
pub struct BuildViewTestCase {
    kind: TestCaseKind,
    directory: TestDirectory,
    /// `FoundationTestCase.scratch`, working directory `rootDirectory`.
    pub scratch: Scratch,
    /// `FoundationTestCase.rootDirectory` (the workspace, also the install base).
    pub root_directory: Path,
    /// `FoundationTestCase.outputBase`.
    pub output_base: Path,
    /// `FoundationTestCase.eventCollector` (errors, warnings and info).
    pub event_collector: Arc<EventCollector>,
    /// `FoundationTestCase.reporter`.
    pub reporter: Arc<Reporter>,
    /// `FoundationTestCase.eventBus` (the reporter's).
    pub event_bus: Arc<RecordingEventBus>,
    /// `FoundationTestCase.failFastHandler`, registered on [`Self::reporter`].
    pub fail_fast_handler: Arc<dyn EventHandler>,
    fail_fast: Arc<FailFastHandler>,
    pub analysis_mock: BazelAnalysisMock,
    pub mock_tools_config: MockToolsConfig,
    /// `moduleRoot` (the fake registry's directory).
    pub module_root: Path,
    /// `configurationArgs` (without the defaults).
    configuration_args: Vec<String>,
    /// `setBuildLanguageOptions` arguments.
    build_language_options: Vec<String>,
    /// `getDefaultBuildLanguageOptions()` (overridable with
    /// [`Self::set_default_build_language_options`]).
    default_build_language_options: Vec<String>,
    /// `getDefaultsForConfiguration()` when a test class overrides it
    /// ([`Self::set_defaults_for_configuration`]); `None` is the base class's.
    defaults_for_configuration: Option<Vec<String>>,
    /// Starlark options set directly on the parser (Java `OptionsParser.setStarlarkOptions`,
    /// used by `ConfigurationTestCase.parseBuildOptions`).
    starlark_options: std::collections::BTreeMap<String, blaze_options::Value>,
    /// `setPackageOptions` arguments.
    package_options: Vec<String>,
    /// `useLoadingOptions` arguments.
    loading_options: Vec<String>,
    /// `injectExtraPrecomputedValues`: the repository precomputed values of the next executor.
    repo_precomputed: blaze_repo_rules::registration::RepoPrecomputedValues,
    /// `injectExtraPrecomputedValues`: precomputed values Blaze's executor takes from options.
    precomputed_args: Vec<String>,
    /// `AnalysisMock.getSkyFunctions`: test SkyFunctions registered in the executor.
    extra_sky_functions: Option<ExtraSkyFunctions>,
    /// `AnalysisMock.getBuiltinModules` when a test replaced it; `None` is the mock's.
    builtin_modules: Option<BuiltinModules>,
    /// `ruleClassProvider` when a test replaced it (`useRuleClassProvider`); `None` is Bazel's.
    rule_class_providers: Option<Arc<RuleClassProviders>>,
    /// The analysis services of the current executor, for `RULE_CONTEXT_FOR_TESTING`.
    rule_context_services: crate::testing::rule_context_for_testing::AnalysisServicesSlot,
    /// The nonce of the last fresh rule context (`with_rule_context_eval`).
    rule_context_nonce: u64,
    /// `BuildViewTestCase.getDefaultVisibility()` (overridable with
    /// [`Self::set_default_visibility`]).
    default_visibility: String,
    /// `AnalysisTestCase.defaultFlags()` (overridable, e.g. `WithKeepGoing`).
    default_flags: FlagBuilder,
    state: Option<ExecutorState>,
    /// The configurations of the last `useConfiguration` (`BuildView` kind only); `None` before
    /// it and once the graph that holds their baseline is dropped.
    configurations: Option<UseConfigurationState>,
    /// A test class whose `useConfiguration` does nothing (Java: `ProducerTestCase`, see
    /// [`BuildViewTestCase::new_with_no_op_use_configuration`]).
    no_op_use_configuration: bool,
    /// See [`Self::use_loading_only_mode`].
    loading_only: bool,
    /// `AnalysisTestCase.analysisResult`.
    analysis_result: Option<AnalysisResult>,
    /// `AnalysisTestCase.universeConfig` and `execConfig` (the `Analysis` kind): the
    /// configurations of the last successful update, which later failed updates and
    /// `useConfiguration` leave as they are.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:154 AnalysisTestCase.universeConfig
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:155 AnalysisTestCase.execConfig
    universe_config: Option<Arc<BuildConfigurationValue>>,
    universe_exec_config: Option<Arc<BuildConfigurationValue>>,
    /// `AnalysisTestCase.delegatingSyscallCache` (used by the `Analysis` kind only), kept across
    /// the executors of the test case as Java's field is.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:163 AnalysisTestCase.delegatingSyscallCache
    delegating_syscall_cache: Arc<blaze_vfs::syscall_cache::DelegatingSyscallCache>,
    /// The test case's graph, kept across its commands (module documentation; Java's one
    /// `skyframeExecutor`).
    incremental: Arc<SkyframeIncrementalState>,
    /// What the next command's sync checks of the workspace.
    pending_files: Arc<PendingFiles>,
    /// Whether the graph's diff awareness is the test's own list
    /// ([`BuildViewTestCase::initialize_skyframe_executor`]) instead of the harness's.
    own_diff_awareness_factories: bool,
    /// The graph handle of the stored `analysis_result` once its command ended (`None` before,
    /// and for a new result).
    result_graph: Option<Arc<DetachedGraph>>,
    /// The token of the harness's current command ([`IncrementalCommand::command_token`]).
    command_token: u64,
    /// The `trackIncrementalState` of the harness's commands (true, Java's default; see
    /// [`BuildViewTestCase::set_track_incremental_state_for_testing`]).
    track_incremental_state: bool,
    /// `tsgm` (BuildViewTestCase.java:321).
    tsgm: Arc<TimestampGranularityMonitor>,
    /// The action lookup nodes and their versions as the last
    /// [`Self::get_skyframe_evaluated_target_keys`] saw them; empty for a new
    /// `BuildViewForTesting` ([`Self::new_build_view_for_testing`]).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewForTesting.java:111 BuildViewForTesting.currentActionLookupKeys
    current_action_lookup_keys: std::collections::HashMap<SkyKey, blaze_skyframe::Version>,
    /// The configured target keys that only delegated to another key at the last call.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewForTesting.java:131 BuildViewForTesting.previousProxyNodeKeys
    previous_proxy_node_keys: std::collections::HashSet<SkyKey>,
    /// This fixture's registration for the harness's quiescent release of the build arena
    /// ([`super::arena_release`]). Declared last: it drops after the executors and the kept
    /// evaluator, so an unregistered fixture holds nothing of the arena. Held for its `Drop`
    /// only.
    _arena_registration: super::arena_release::FixtureRegistration,
}

/// A panic that escapes a pool worker's task aborts the test binary with its message instead of
/// leaving the worker dead and its evaluation waiting for ever (the server's handler halts the
/// server). Installed once, and only if no handler is set: a test that installs its own keeps it.
/// The message goes to the process's stderr directly, past the test harness's output capture.
// PORT: test stand-in for the server's uncaught-exception handler (blaze_server uncaught_exception.rs); no Java counterpart in the test case
fn install_test_crash_handler() {
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| {
        if blaze_util::uncaught_exception::get_default_uncaught_exception_handler().is_some() {
            return;
        }
        blaze_util::uncaught_exception::set_default_uncaught_exception_handler(
            std::sync::Arc::new(|message, kind| {
                use std::io::Write as _;
                let thread = std::thread::current();
                let _ = writeln!(
                    std::io::stderr().lock(),
                    "uncaught exception ({kind:?}) in thread \"{}\": {message}",
                    thread.name().unwrap_or("<unnamed>")
                );
                std::process::abort();
            }),
        );
    });
}

impl BuildViewTestCase {
    /// `@Before` of `FoundationTestCase` and `BuildViewTestCase.initializeSkyframeExecutor`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:280 BuildViewTestCase.initializeSkyframeExecutor
    pub fn new() -> BuildViewTestCase {
        Self::create(TestCaseKind::BuildView)
    }

    /// `@Before` of `FoundationTestCase` and `AnalysisTestCase.createMocks`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:169 AnalysisTestCase.createMocks
    pub fn analysis_test_case() -> BuildViewTestCase {
        Self::create(TestCaseKind::Analysis)
    }

    /// A `BuildViewTestCase` whose `useConfiguration` does nothing, the one of
    /// `initializeSkyframeExecutor` included: no configuration is created and no baseline is set
    /// (a test sets what it needs itself).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/ProducerTestCase.java:27 ProducerTestCase.useConfiguration
    pub fn new_with_no_op_use_configuration() -> BuildViewTestCase {
        Self::create_with(TestCaseKind::BuildView, true)
    }

    pub(crate) fn create(kind: TestCaseKind) -> BuildViewTestCase {
        Self::create_with(kind, false)
    }

    fn create_with(kind: TestCaseKind, no_op_use_configuration: bool) -> BuildViewTestCase {
        // First, before the fixture allocates anything: a pending release runs here.
        let arena_registration = super::arena_release::register();
        install_test_crash_handler();
        // Java: FoundationTestCase.initializeFileSystemAndDirectories
        let directory = TestDirectory::new();
        let root_directory = directory.root.get_child("workspace");
        let output_base = directory.root.get_relative(&PathFragment::create(
            "usr/local/google/_blaze_jrluser/FAKEMD5",
        ));
        std::fs::create_dir_all(crate::testing::scratch::os(&root_directory))
            .expect("create workspace");
        std::fs::create_dir_all(crate::testing::scratch::os(&output_base))
            .expect("create output base");
        let scratch = Scratch::new(
            directory.fs.clone(),
            root_directory.clone(),
            directory.root.clone(),
        );
        scratch.file(
            root_directory.get_child("MODULE.bazel").get_path_string(),
            &[],
        );
        install_source_reader(&directory.fs);

        // Java: FoundationTestCase.initializeLogging
        let event_collector = Arc::new(EventCollector::with_mask(
            EventKind::ERRORS_WARNINGS_AND_INFO,
        ));
        let event_bus = Arc::new(RecordingEventBus::default());
        let reporter = Reporter::with_handlers(
            Some(event_bus.clone() as Arc<dyn EventBus>),
            [event_collector.clone() as Arc<dyn EventHandler>],
        );
        let fail_fast = Arc::new(FailFastHandler::default());
        let fail_fast_handler: Arc<dyn EventHandler> = fail_fast.clone();
        reporter.add_handler(fail_fast_handler.clone());

        let analysis_mock = BazelAnalysisMock;
        let module_root = scratch.dir("modules");
        let mock_tools_config = MockToolsConfig::new(root_directory.clone());
        analysis_mock.setup_mock_tools_repository(&mock_tools_config);
        // Java: initializeMockClient
        analysis_mock.setup_mock_client(&mock_tools_config);

        let pending_files = Arc::new(PendingFiles::default());
        let incremental = Arc::new(SkyframeIncrementalState::new(
            KeepGraphMode::Keep,
            vec![Arc::new(HarnessDiffAwarenessFactory {
                workspace: Root::from_path(root_directory.clone()),
                pending: pending_files.clone(),
            }) as Arc<dyn DiffAwarenessFactory>],
        ));
        let mut test_case = BuildViewTestCase {
            kind,
            directory,
            scratch,
            root_directory,
            output_base,
            event_collector,
            reporter,
            event_bus,
            fail_fast_handler,
            fail_fast,
            analysis_mock,
            mock_tools_config,
            module_root,
            configuration_args: Vec::new(),
            build_language_options: Vec::new(),
            default_build_language_options: PRODUCT_SPECIFIC_BUILD_LANG_OPTIONS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            defaults_for_configuration: None,
            starlark_options: Default::default(),
            package_options: Vec::new(),
            loading_options: Vec::new(),
            repo_precomputed: Default::default(),
            precomputed_args: Vec::new(),
            extra_sky_functions: None,
            builtin_modules: None,
            rule_class_providers: None,
            rule_context_services: Default::default(),
            rule_context_nonce: 0,
            default_visibility: "public".to_string(),
            default_flags: FlagBuilder::default()
                .with(Flag::PublicVisibility)
                .with(Flag::CpuK8)
                .with(Flag::ProductSpecificFlags),
            state: None,
            configurations: None,
            no_op_use_configuration,
            loading_only: false,
            analysis_result: None,
            universe_config: None,
            universe_exec_config: None,
            // `delegatingSyscallCache.setDelegate(SyscallCache.NO_CACHE)` (the delegate a new
            // DelegatingSyscallCache starts with).
            // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:169 AnalysisTestCase.createMocks
            delegating_syscall_cache: Arc::new(
                blaze_vfs::syscall_cache::DelegatingSyscallCache::new(),
            ),
            incremental,
            pending_files,
            own_diff_awareness_factories: false,
            result_graph: None,
            command_token: 1,
            track_incremental_state: true,
            tsgm: Arc::new(TimestampGranularityMonitor::new(Arc::new(HarnessClock))),
            current_action_lookup_keys: std::collections::HashMap::new(),
            previous_proxy_node_keys: std::collections::HashSet::new(),
            _arena_registration: arena_registration,
        };
        // useConfiguration()
        if kind != TestCaseKind::Configuration {
            test_case.use_configuration(&[]);
        }
        test_case
    }

    /// `registry`: the fake registry at [`Self::module_root`] (see `fake_registry.rs`).
    pub fn registry(&self) -> FakeRegistry<'_> {
        FakeRegistry::new(&self.scratch, &self.module_root)
    }

    /// The file system of the test.
    pub fn file_system(&self) -> &blaze_vfs::FileSystemRef {
        &self.directory.fs
    }

    /// A string of a Java test with Java's workspace directory (`/workspace`) and output base
    /// replaced by this test's.
    ///
    /// PORT: Java's tests run in `/workspace` of an in-memory file system; event locations here
    /// carry the temporary directory (module documentation).
    pub fn ws(&self, java_string: &str) -> String {
        // Java's output base (`FoundationTestCase.outputBase`) is
        // `/usr/local/google/_blaze_jrluser/FAKEMD5`; here it is under the temporary directory.
        java_string
            .replace(
                "/usr/local/google/_blaze_jrluser/FAKEMD5",
                self.output_base.get_path_string(),
            )
            .replace("/workspace", self.root_directory.get_path_string())
    }

    // -----------------------------------------------------------------------------------------
    // Events (FoundationTestCase, MoreAsserts).

    /// The reporter as the executor's event handler.
    pub fn event_handler(&self) -> Arc<dyn ExtendedEventHandler> {
        self.reporter.clone()
    }

    /// The fail-fast check (Java `failFastHandler`, installed on the reporter unless a test
    /// called `reporter.removeHandler(failFastHandler)`): fails the test on an error event.
    pub fn check_fail_fast(&self) {
        self.fail_fast.check();
    }

    /// `eventsToString`: the collected events, one per line.
    fn events_to_string(&self) -> String {
        let mut s = String::new();
        for event in self.event_collector.iter() {
            s.push_str(&event.to_string());
            s.push('\n');
        }
        s
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/FoundationTestCase.java:122 FoundationTestCase.assertNoEvents
    pub fn assert_no_events(&self) {
        let events_string = self.events_to_string();
        assert!(events_string.is_empty(), "{events_string}");
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/MoreAsserts.java:286 MoreAsserts.assertContainsEvent
    pub fn assert_contains_event(&self, expected_event: &str) -> Event {
        self.assert_contains_event_of_kinds(expected_event, EventKind::ALL_EVENTS)
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/MoreAsserts.java:286 MoreAsserts.assertContainsEvent
    pub fn assert_contains_event_of_kinds(
        &self,
        expected_event: &str,
        kinds: EventKindSet,
    ) -> Event {
        for event in self.event_collector.iter() {
            // We want to be able to check for the location and the message type (error /
            // warning). Consequently, we use toString() instead of getMessage().
            if event.to_string().contains(expected_event) && kinds.contains(event.get_kind()) {
                return event;
            }
        }
        let events_string = self.events_to_string();
        panic!(
            "Event '{}' not found{}",
            expected_event,
            if events_string.is_empty() {
                String::new()
            } else {
                format!("; found these though:{events_string}")
            }
        );
    }

    /// `assertContainsEvent(Pattern)`: the first event whose `toString()` matches `predicate`.
    // Java: src/test/java/com/google/devtools/build/lib/testutil/MoreAsserts.java:319 MoreAsserts.assertContainsEvent
    pub fn assert_contains_event_matching(
        &self,
        description: &str,
        predicate: impl Fn(&str) -> bool,
    ) -> Event {
        for event in self.event_collector.iter() {
            if predicate(&event.to_string()) {
                return event;
            }
        }
        let events_string = self.events_to_string();
        let mut failure_message = format!("Event matching '{description}' not found");
        if !events_string.is_empty() {
            failure_message.push_str("; found these though: ");
            failure_message.push_str(&events_string);
        }
        panic!("{failure_message}");
    }

    /// `assertContainsSelfEdgeEvent(label)`: an event whose text has `label`, a hexadecimal
    /// configuration checksum in parentheses, and `[self-edge]`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1832 BuildViewTestCase.assertContainsSelfEdgeEvent
    pub fn assert_contains_self_edge_event(&self, label: &str) -> Event {
        let regex = format!("{label} \\([a-f0-9]+\\) \\[self-edge]");
        let pattern = blaze_util::java_regex::Pattern::compile(&regex, 0)
            .unwrap_or_else(|e| panic!("PatternSyntaxException: {e}"));
        self.assert_contains_event_matching(&regex, |event| pattern.find(event).is_some())
    }

    /// `getErrorMsgMisplacedFiles(attrName, ruleType, ruleName, fileName)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:2048 BuildViewTestCase.getErrorMsgMisplacedFiles
    pub fn get_error_msg_misplaced_files(
        attr_name: &str,
        rule_type: &str,
        rule_name: &str,
        file_name: &str,
    ) -> String {
        format!(
            "in {attr_name} attribute of {rule_type} rule {rule_name}: source file '{file_name}' is misplaced here"
        )
    }

    /// `getErrorNonExistingTarget(attrName, ruleType, ruleName, targetName)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:2055 BuildViewTestCase.getErrorNonExistingTarget
    pub fn get_error_non_existing_target(
        attr_name: &str,
        rule_type: &str,
        rule_name: &str,
        target_name: &str,
    ) -> String {
        format!(
            "in {attr_name} attribute of {rule_type} rule {rule_name}: target '{target_name}' does not exist"
        )
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/MoreAsserts.java:353 MoreAsserts.assertDoesNotContainEvent
    pub fn assert_does_not_contain_event(&self, unexpected_event: &str) {
        for event in self.event_collector.iter() {
            let message = event.get_message();
            assert!(
                !message.contains(unexpected_event),
                "Unexpected string '{unexpected_event}' matched following event:\n{message}"
            );
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/MoreAsserts.java:474 MoreAsserts.assertContainsEventWithFrequency
    pub fn assert_contains_event_with_frequency(
        &self,
        expected_message: &str,
        expected_frequency: usize,
    ) {
        let count = self
            .event_collector
            .iter()
            .filter(|e| e.get_message().contains(expected_message))
            .count();
        assert_eq!(
            count,
            expected_frequency,
            "Expected '{expected_message}' to appear {expected_frequency} times; events: {}",
            self.events_to_string()
        );
    }

    /// `assertContainsEventsInOrder`.
    // Java: src/test/java/com/google/devtools/build/lib/testutil/MoreAsserts.java:431 MoreAsserts.assertContainsEventsInOrder
    pub fn assert_contains_events_in_order(&self, expected_messages: &[&str]) {
        let events: Vec<String> = self
            .event_collector
            .iter()
            .map(|e| e.get_message().into_owned())
            .collect();
        let mut i = 0;
        for message in &events {
            if i < expected_messages.len() && message.contains(expected_messages[i]) {
                i += 1;
            }
        }
        assert_eq!(
            i,
            expected_messages.len(),
            "Expected {expected_messages:?} in order; events: {events:?}"
        );
    }

    /// `reporter.removeHandler(failFastHandler)`.
    pub fn remove_fail_fast_handler(&self) {
        self.reporter.remove_handler(&self.fail_fast_handler);
    }

    // -----------------------------------------------------------------------------------------
    // Configuration.

    /// `TestConstants.PRODUCT_SPECIFIC_FLAGS` (`BuildViewTestCase.getDefaultsForConfiguration`)
    /// or `AnalysisTestCase.defaultFlags()`'s options.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:632 BuildViewTestCase.getDefaultsForConfiguration
    fn get_defaults_for_configuration(&self) -> Vec<String> {
        if let Some(overridden) = &self.defaults_for_configuration {
            return overridden.clone();
        }
        match self.kind {
            // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ConfigurationTestCase.java:199 ConfigurationTestCase.parseBuildOptionsWithTestOptions
            TestCaseKind::BuildView | TestCaseKind::Configuration => PRODUCT_SPECIFIC_FLAGS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            TestCaseKind::Analysis => {
                // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:282 AnalysisTestCase.useConfiguration
                let mut args = Vec::new();
                if self.default_flags.contains(Flag::PublicVisibility) {
                    args.push("--default_visibility=public".to_string());
                }
                if self.default_flags.contains(Flag::CpuK8) {
                    args.push("--cpu=k8".to_string());
                    args.push("--host_cpu=k8".to_string());
                }
                if self.default_flags.contains(Flag::ProductSpecificFlags) {
                    args.extend(PRODUCT_SPECIFIC_FLAGS.iter().map(|s| s.to_string()));
                }
                args
            }
        }
    }

    /// `AnalysisTestCase.defaultFlags()`; a test class that overrides it (Java
    /// `StarlarkDefinedAspectsTest.WithKeepGoing`) calls [`Self::set_default_flags`].
    pub fn default_flags(&self) -> FlagBuilder {
        self.default_flags.clone()
    }

    /// Overrides `getDefaultVisibility()` (Java: a test class overriding the method).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:554 BuildViewTestCase.getDefaultVisibility
    pub fn set_default_visibility(&mut self, visibility: &str) {
        self.default_visibility = visibility.to_string();
        // Java reads it in initializeSkyframeExecutor (parsePackageOptions, setUp): a package
        // option of the next command, no file checked.
        self.end_command();
    }

    /// Overrides `getDefaultsForConfiguration()` (Java: a test class overriding the method).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:632 BuildViewTestCase.getDefaultsForConfiguration
    pub fn set_defaults_for_configuration(&mut self, args: &[&str]) {
        self.defaults_for_configuration = Some(args.iter().map(|s| s.to_string()).collect());
        // Java reads it in useConfiguration and update: options of the next command.
        self.end_command();
    }

    /// `getDefaultBuildLanguageOptions()`: what [`Self::set_default_build_language_options`]
    /// extends (Java: an override calling `super`).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:574 BuildViewTestCase.getDefaultBuildLanguageOptions
    pub fn get_default_build_language_options(&self) -> Vec<String> {
        self.default_build_language_options.clone()
    }

    /// Overrides `getDefaultBuildLanguageOptions()` (Java: a test class overriding the method).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:574 BuildViewTestCase.getDefaultBuildLanguageOptions
    pub fn set_default_build_language_options(&mut self, options: &[&str]) {
        self.default_build_language_options = options.iter().map(|s| s.to_string()).collect();
        // Java: parsed before the setBuildLanguageOptions arguments of the next executor.
        self.invalidate_everything();
    }

    pub fn set_default_flags(&mut self, flags: FlagBuilder) {
        self.default_flags = flags;
        // Java reads defaultFlags() in useConfiguration and update: options of the next command.
        self.end_command();
    }

    /// Sets exec and target configuration using the specified options, falling back to the
    /// default options for unspecified ones, and recreates the build view.
    ///
    /// PORT: the configurations are created with the next evaluator (module documentation).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:646 BuildViewTestCase.useConfiguration
    pub fn use_configuration(&mut self, args: &[&str]) {
        if self.no_op_use_configuration {
            // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/ProducerTestCase.java:27 ProducerTestCase.useConfiguration
            return;
        }
        self.configuration_args = args.iter().map(|s| s.to_string()).collect();
        if !self.scratch.resolve("platform/BUILD").exists() {
            self.scratch
                .overwrite_file("platform/BUILD", &["platform(name = 'exec')"]);
        }
        // Java keeps its executor and checks no file: BuildViewTestCase.useConfiguration creates
        // the configurations and createBuildView drops the configured targets
        // (handleAnalysisInvalidatingChange); AnalysisTestCase.useConfiguration makes only a new
        // options parser.
        self.end_command();
        // Loading-only mode (Java's SkyframeQueryHelper) has no configuration to create.
        if self.kind == TestCaseKind::BuildView && !self.loading_only {
            // PORT: the analysis nodes are deleted before the configurations are created (Java
            // creates them first; its delete then also removes the new target configuration's
            // node unless it is the active one, and the node is evaluated again, an equal value,
            // on its next request).
            // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:669 BuildViewTestCase.createBuildView
            self.incremental.handle_analysis_invalidating_change();
            self.new_build_view_for_testing();
            // Java creates the configurations here (:650-656), and they stay until the next
            // useConfiguration ([`UseConfigurationState`]).
            self.configurations = None;
            self.ensure_executor();
        }
    }

    /// The options parser of the current state with other configuration arguments and Starlark
    /// options (Java `ConfigurationTestCase.parseBuildOptionsWithTestOptions`).
    pub(crate) fn parse_options_with(
        &mut self,
        args: &[&str],
        starlark_options: std::collections::BTreeMap<String, blaze_options::Value>,
    ) -> OptionsParser {
        let saved_args = std::mem::replace(
            &mut self.configuration_args,
            args.iter().map(|s| s.to_string()).collect(),
        );
        let saved_starlark = std::mem::replace(&mut self.starlark_options, starlark_options);
        let parser = self.parse_options();
        self.configuration_args = saved_args;
        self.starlark_options = saved_starlark;
        parser
    }

    /// The `useConfiguration()` of `initializeSkyframeExecutor` on a new executor: no arguments
    /// (`BuildView` kind; the other kinds create no configuration there).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:365 BuildViewTestCase.initializeSkyframeExecutor
    fn use_configuration_of_initialization(&mut self) {
        if self.kind == TestCaseKind::BuildView && !self.loading_only {
            self.use_configuration(&[]);
        }
    }

    /// Registers test SkyFunctions in the executor (Java: a test's `AnalysisMock.Delegate`
    /// overriding `getSkyFunctions`, used by the executor of `initializeSkyframeExecutor`). The
    /// next executor is built with them.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisMock.java AnalysisMock.getSkyFunctions
    pub fn set_extra_sky_functions(
        &mut self,
        f: impl Fn(EvaluatorBuilder) -> EvaluatorBuilder + Send + Sync + 'static,
    ) {
        self.extra_sky_functions = Some(Arc::new(f));
        // Java passes them to the builder of a new executor only (initializeSkyframeExecutor,
        // AnalysisTestCase.createSkyframeExecutor): a new graph.
        self.reset_graph();
        self.use_configuration_of_initialization();
    }

    /// Replaces the builtin modules of the harness's executor (Java: a test's
    /// `AnalysisMock.Delegate` overriding `getBuiltinModules`, as RepositoryMappingFunctionTest
    /// .java:58 does). `f` gets the workspace directory, as the mock's method does. The next
    /// executor is built with them.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisMock.java:318 AnalysisMock.Delegate.getBuiltinModules
    pub fn set_builtin_modules(
        &mut self,
        f: impl Fn(&Path) -> IndexMap<String, blaze_bzlmod_model::module::NonRegistryOverride>
        + Send
        + Sync
        + 'static,
    ) {
        self.builtin_modules = Some(Arc::new(f));
        // Java hands them to the builder of a new executor only (initializeSkyframeExecutor):
        // a new graph.
        self.reset_graph();
        self.use_configuration_of_initialization();
    }

    /// `getRuleContext(target)`: a rule context equivalent to the one that was used to create the
    /// configured target (`BuildViewForTesting.getRuleContextForTesting`, see
    /// `rule_context_for_testing.rs`).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:814 BuildViewTestCase.getRuleContext
    pub fn get_rule_context(
        &mut self,
        target: &ConfiguredTarget,
    ) -> Arc<blaze_analysis::rule::rule_context::RuleContext> {
        use crate::testing::rule_context_for_testing::RuleContextForTestingKey;
        // Java: BuildViewForTesting.initializeDependencyResolverState
        let configuration = self.get_configuration(target);
        let rule_target = self
            .get_target(&target.get_label().to_string())
            .unwrap_or_else(|e| {
                panic!(
                    "IllegalStateException: Failed to get target when trying to get rule context \
                     for testing: {e:?}"
                )
            });
        let key = RuleContextForTestingKey {
            target_and_configuration:
                blaze_sky_analysis::producers::errors::TargetAndConfiguration::new(
                    rule_target,
                    configuration,
                ),
            // ConfiguredTargetKey.fromConfiguredTarget(configuredTarget)
            configured_target_key: target
                .unwrap_if_merged()
                .get_lookup_key()
                .0
                .as_any()
                .downcast_ref::<ConfiguredTargetKey>()
                .expect("ClassCastException: not a ConfiguredTargetKey")
                .clone(),
            nonce: 0,
            reporter: self.event_handler(),
        };
        let result = self.evaluate(&[SkyKey::new(key.clone())], false);
        result
            .get(&key)
            .unwrap_or_else(|| panic!("{:?}", result.error_map()))
            .rule_context
            .lock()
            .clone()
            .expect("the rule context of getRuleContext is never taken")
    }

    /// `getPrerequisites(target, attributeName)`: the configured targets of the attribute's
    /// prerequisites, from a rule context equivalent to the one that created `target` (each in
    /// the configuration its dependency edge gave it).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:844 BuildViewTestCase.getPrerequisites
    pub fn get_prerequisites(
        &mut self,
        target: &ConfiguredTarget,
        attribute_name: &str,
    ) -> Vec<ConfiguredTarget> {
        self.get_rule_context(target)
            .get_prerequisite_configured_targets(attribute_name)
            .iter()
            .map(|prerequisite| prerequisite.get_configured_target().clone())
            .collect()
    }

    /// `createRuleContext(label)` + `BazelEvaluationTestCase` of `StarlarkRuleContextTest`: runs
    /// `f` with an evaluator in which `ruleContext` is the `ctx` of a fresh rule context of the
    /// configured target of `label` (Java `new StarlarkRuleContext(getRuleContextForStarlark(
    /// getConfiguredTarget(label)), null)`), with the .bzl environment's symbols predeclared.
    /// Panics (Java: the exception `createRuleContext` throws) if the target does not analyze.
    // Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:114 StarlarkRuleContextTest.createRuleContext
    pub fn with_rule_context_eval<R>(
        &mut self,
        label: &str,
        f: impl for<'v, 'a> FnOnce(&mut blaze_analysis::starlark::testing::RuleContextEval<'v, 'a>) -> R
        + Send,
    ) -> R
    where
        R: Send,
    {
        self.rule_context_eval(label, false, f).0
    }

    /// [`with_rule_context_eval`](Self::with_rule_context_eval) for a configured target in any
    /// configuration (Java `new StarlarkRuleContext(getRuleContextForStarlark(target), null)`):
    /// the label form takes the target of the top-level configuration, this one the given
    /// target, e.g. a prerequisite from [`get_prerequisites`](Self::get_prerequisites) that a
    /// transition put in another configuration.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:822 BuildViewTestCase.getRuleContextForStarlark
    pub fn with_rule_context_eval_for_target<R>(
        &mut self,
        target: &ConfiguredTarget,
        f: impl for<'v, 'a> FnOnce(&mut blaze_analysis::starlark::testing::RuleContextEval<'v, 'a>) -> R
        + Send,
    ) -> R
    where
        R: Send,
    {
        self.rule_context_eval_for_target(target, false, f).0
    }

    /// [`with_rule_context_eval_registering_actions`](Self::with_rule_context_eval_registering_actions),
    /// also returning the frozen test module (a value bound with `ev.update(name, v)` is
    /// `module.get(name)` there).
    pub fn with_rule_context_eval_frozen<R>(
        &mut self,
        label: &str,
        f: impl for<'v, 'a> FnOnce(&mut blaze_analysis::starlark::testing::RuleContextEval<'v, 'a>) -> R
        + Send,
    ) -> (R, starlark::environment::FrozenModule)
    where
        R: Send,
    {
        let (result, _, frozen) = self.rule_context_eval(label, true, f);
        (result, frozen.expect("the module is frozen"))
    }

    /// [`with_rule_context_eval`](Self::with_rule_context_eval), then
    /// `ruleContext.getRuleContext().getAnalysisEnvironment().getRegisteredActions()`: the actions
    /// the evaluation registered, built once the test module is frozen (see blaze_analysis
    /// `starlark::testing::with_rule_context_evaluator_registering_actions`).
    // Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkRuleContextTest.java:114 StarlarkRuleContextTest.createRuleContext
    pub fn with_rule_context_eval_registering_actions<R>(
        &mut self,
        label: &str,
        f: impl for<'v, 'a> FnOnce(&mut blaze_analysis::starlark::testing::RuleContextEval<'v, 'a>) -> R
        + Send,
    ) -> (R, Vec<blaze_actions::ActionRef>)
    where
        R: Send,
    {
        let (result, actions, _) = self.rule_context_eval(label, true, f);
        (result, actions)
    }

    fn rule_context_eval<R>(
        &mut self,
        label: &str,
        register_actions: bool,
        f: impl for<'v, 'a> FnOnce(&mut blaze_analysis::starlark::testing::RuleContextEval<'v, 'a>) -> R
        + Send,
    ) -> (
        R,
        Vec<blaze_actions::ActionRef>,
        Option<starlark::environment::FrozenModule>,
    )
    where
        R: Send,
    {
        let target = self
            .get_configured_target(label)
            .unwrap_or_else(|| panic!("no configured target for {label}"));
        self.rule_context_eval_for_target(&target, register_actions, f)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:822 BuildViewTestCase.getRuleContextForStarlark
    fn rule_context_eval_for_target<R>(
        &mut self,
        target: &ConfiguredTarget,
        register_actions: bool,
        f: impl for<'v, 'a> FnOnce(&mut blaze_analysis::starlark::testing::RuleContextEval<'v, 'a>) -> R
        + Send,
    ) -> (
        R,
        Vec<blaze_actions::ActionRef>,
        Option<starlark::environment::FrozenModule>,
    )
    where
        R: Send,
    {
        use crate::testing::rule_context_for_testing::RuleContextForTestingKey;
        let configuration = self.get_configuration(target);
        let rule_target = self
            .get_target(&target.get_label().to_string())
            .unwrap_or_else(|e| panic!("{e:?}"));
        self.rule_context_nonce += 1;
        let key = RuleContextForTestingKey {
            target_and_configuration:
                blaze_sky_analysis::producers::errors::TargetAndConfiguration::new(
                    rule_target,
                    configuration,
                ),
            configured_target_key: target
                .unwrap_if_merged()
                .get_lookup_key()
                .0
                .as_any()
                .downcast_ref::<ConfiguredTargetKey>()
                .expect("ClassCastException: not a ConfiguredTargetKey")
                .clone(),
            nonce: self.rule_context_nonce,
            reporter: self.event_handler(),
        };
        let result = self.evaluate(&[SkyKey::new(key.clone())], false);
        let rule_context = result
            .get(&key)
            .unwrap_or_else(|| panic!("{:?}", result.error_map()))
            .rule_context
            .lock()
            .take()
            .expect("a fresh rule context");
        drop(result);
        let mut rule_context = Arc::try_unwrap(rule_context)
            .unwrap_or_else(|_| panic!("the fresh rule context is shared"));
        let predeclared = Self::bzl_predeclared();
        // Starlark evaluation needs a large native stack.
        blaze_starlark::eval::run_on_evaluation_thread(|| {
            let (result, frozen) = if register_actions {
                let (result, frozen) =
                    blaze_analysis::starlark::testing::with_rule_context_evaluator_registering_actions(
                        &mut rule_context,
                        &predeclared,
                        f,
                    );
                (result, Some(frozen))
            } else {
                let result = blaze_analysis::starlark::testing::with_rule_context_evaluator(
                    &mut rule_context,
                    &predeclared,
                    f,
                );
                (result, None)
            };
            let actions = rule_context
                .get_analysis_environment()
                .get_registered_actions();
            (result, actions, frozen)
        })
    }

    /// The symbols of the .bzl environment (Java: the predeclared names of the
    /// `BazelEvaluationTestCase` thread), as the executor's `BazelStarlarkEnvironment` has them
    /// before builtins injection.
    fn bzl_predeclared() -> Vec<(String, starlark::values::OwnedFrozenValue)> {
        let rule_class_provider = blaze_packages::native_rules::RuleClassProvider::create_bazel();
        let env = blaze_rules::bazel_environment::bazel_starlark_environment_with(
            &rule_class_provider,
            &blaze_repo_rules::registration::add_repository_module_toplevels,
        );
        env.get_uninjected_build_bzl_env()
            .iter()
            .map(|(name, entry)| (name.clone(), entry.value.clone()))
            .collect()
    }

    /// `skyframeExecutor.injectExtraPrecomputedValues(values)`.
    ///
    /// PORT: Blaze's executor is built with its precomputed values (one command per process), so
    /// the values apply to the next executor, and the current one is dropped. A value the executor
    /// computes from an option (`ModuleFileFunction.IGNORE_DEV_DEPS` from
    /// `--ignore_dev_dependency`, as `BazelRepositoryModule.beforeCommand` does) is injected as
    /// that option.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java SkyframeExecutor.injectExtraPrecomputedValues
    pub fn inject_extra_precomputed_values(&mut self, values: &[InjectedPrecomputedValue]) {
        for value in values {
            match value {
                InjectedPrecomputedValue::IgnoreDevDeps(ignore) => {
                    self.precomputed_args
                        .push(format!("--ignore_dev_dependency={ignore}"));
                }
                InjectedPrecomputedValue::RequireRepoExtensionMetadata(mode) => {
                    self.repo_precomputed.require_repo_extension_metadata = *mode;
                }
            }
        }
        // Java injects them into its executor; no file is checked.
        self.end_command();
    }

    /// `setBuildLanguageOptions`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:534 BuildViewTestCase.setBuildLanguageOptions
    pub fn set_build_language_options(&mut self, options: &[&str]) {
        self.build_language_options = options.iter().map(|s| s.to_string()).collect();
        // Java: setUpSkyframe, then invalidatePackages(/* alsoConfigs= */ false).
        self.invalidate_everything();
    }

    /// `setPackageOptions`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:527 BuildViewTestCase.setPackageOptions
    pub fn set_package_options(&mut self, options: &[&str]) {
        self.package_options = options.iter().map(|s| s.to_string()).collect();
        // Java: setUpSkyframe, then invalidatePackages(/* alsoConfigs= */ false).
        self.invalidate_everything();
    }

    /// `useLoadingOptions`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1944 BuildViewTestCase.useLoadingOptions
    pub fn use_loading_options(&mut self, options: &[&str]) {
        self.loading_options = options.iter().map(|s| s.to_string()).collect();
    }

    /// Invalidates all existing packages and, when `also_configs`, the configurations
    /// ([`Self::invalidate_packages`] is `invalidate_packages_also_configs(true)`).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:603 BuildViewTestCase.invalidatePackages
    pub fn invalidate_packages_also_configs(&mut self, also_configs: bool) {
        if also_configs {
            self.invalidate_packages();
        } else {
            self.invalidate_everything();
        }
    }

    /// Invalidates all existing packages and configurations.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:593 BuildViewTestCase.invalidatePackages
    pub fn invalidate_packages(&mut self) {
        self.invalidate_everything();
        // Java: also invalidate all configurations (useConfiguration(configurationArgs)).
        // PORT: configurationArgs here are without the defaults, which use_configuration adds.
        let args = self.configuration_args.clone();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.use_configuration(&args);
    }

    /// Rewrites the MODULE.bazel file and reinitializes everything.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1220 BuildViewTestCase.rewriteModuleDotBazel
    pub fn rewrite_module_dot_bazel(&mut self, lines: &[&str]) {
        self.scratch.overwrite_file("MODULE.bazel", lines);
        self.invalidate_packages();
    }

    /// Loading-only mode: the executor is built without configurations, as Java's
    /// `SkyframeQueryHelper` builds its `SkyframeExecutor` (it loads packages and evaluates
    /// target patterns, and never creates a `BuildConfigurationValue`). A workspace without
    /// `@platforms//host` (`AbstractQueryTest.useReducedSetOfRules`) loads in this mode, where
    /// creating the target configuration would fail. [`Self::get_target_configuration`] and the
    /// analysis methods fail in this mode.
    ///
    /// Runs the harness's next commands with `--[no]track_incremental_state`: when false, each
    /// command evaluates on a new graph without edges, as `decideKeepIncrementalState` and
    /// `createEvaluator` arrange it for such a command.
    ///
    /// PORT: no Java counterpart; Java's analysis tests always track incremental state.
    pub fn set_track_incremental_state_for_testing(&mut self, track: bool) {
        self.track_incremental_state = track;
    }

    /// PORT: Java's query helper is not a `BuildViewTestCase`; Blaze's query helper
    /// (blaze_query_testing) is built on this harness, and this mode is the part of it Java's
    /// helper has.
    // Java: src/test/java/com/google/devtools/build/lib/query2/testutil/SkyframeQueryHelper.java:118 SkyframeQueryHelper.setUp
    pub fn use_loading_only_mode(&mut self) {
        self.loading_only = true;
        // Java's SkyframeQueryHelper builds its own executor: a new graph.
        self.reset_graph();
    }

    /// The syscall cache the test case's executors are built with: `NO_CACHE`
    /// (`BuildViewTestCase`, `ConfigurationTestCase`) or the test case's `delegatingSyscallCache`
    /// (`AnalysisTestCase`, and the loading-only mode, which stands for `SkyframeQueryHelper`'s
    /// executor: its delegate is `NO_CACHE` until a test sets one).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:280 BuildViewTestCase.initializeSkyframeExecutor
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ConfigurationTestCase.java:87 ConfigurationTestCase.initializeSkyframeExecutor
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:200 AnalysisTestCase.createSkyframeExecutor
    // Java: src/test/java/com/google/devtools/build/lib/query2/testutil/SkyframeQueryHelper.java:386 SkyframeQueryHelper.createSkyframeExecutor
    fn executor_syscall_cache(&self) -> Arc<dyn blaze_vfs::syscall_cache::SyscallCache> {
        if self.loading_only {
            return self.delegating_syscall_cache.clone();
        }
        match self.kind {
            TestCaseKind::Analysis => self.delegating_syscall_cache.clone(),
            TestCaseKind::BuildView | TestCaseKind::Configuration => {
                blaze_vfs::syscall_cache::no_cache()
            }
        }
    }

    /// Sets the delegate of the test case's `delegatingSyscallCache` (`AnalysisTestCase`'s, or
    /// in loading-only mode `SkyframeQueryHelper`'s), which every executor of the test case
    /// reads.
    // Java: src/test/java/com/google/devtools/build/lib/query2/testutil/PostAnalysisQueryHelper.java:365 PostAnalysisQueryHelper.AnalysisHelper.setSyscallCache
    // Java: src/test/java/com/google/devtools/build/lib/query2/testutil/SkyframeQueryHelper.java:378 SkyframeQueryHelper.setSyscallCache
    pub fn set_syscall_cache(
        &self,
        syscall_cache: Arc<dyn blaze_vfs::syscall_cache::SyscallCache>,
    ) {
        blaze_util::check_state!(
            self.kind == TestCaseKind::Analysis || self.loading_only,
            "only AnalysisTestCase and SkyframeQueryHelper hold a DelegatingSyscallCache"
        );
        self.delegating_syscall_cache.set_delegate(syscall_cache);
    }

    /// Ends the harness's command (module documentation): the executor gives the graph back to
    /// the test case's [`SkyframeIncrementalState`], which keeps it for the next command, as the
    /// server does after a command (`afterCommand`, `notifyCommandComplete`, the check that
    /// nothing else holds the graph, the release of the command's functions).
    // Java: com/google/devtools/build/lib/runtime/BlazeRuntime.java:750 BlazeRuntime.afterCommand
    fn end_command(&mut self) {
        // PORT: the stored result's graph is the server's graph from now on
        // (`HarnessWalkableGraph`), so the result stays readable as in Java and does not hold
        // the evaluator into the next command.
        if self.result_graph.is_none()
            && let Some(result) = self.analysis_result.as_mut()
        {
            let graph = HarnessWalkableGraph::new(self.incremental.clone());
            self.result_graph = Some(graph.detached.clone());
            result.set_walkable_graph(Arc::new(graph));
        }
        let Some(state) = self.state.take() else {
            return;
        };
        state.executor.after_command();
        drop(state);
        // PORT: Java builds the rule context outside Skyframe at each call
        // (BuildViewForTesting.getRuleContextForTesting); the harness's RULE_CONTEXT_FOR_TESTING
        // nodes hold the command's target (the key's, outside its identity) and the command's
        // analysis services, so none outlives its command: a later command builds it again from
        // the target and services it has then.
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewForTesting.java:354 BuildViewForTesting.getRuleContextForTesting
        // PORT: Blaze only. `delete` also takes every dirty node (Java's `isDirty()` clause,
        // AbstractInMemoryMemoizingEvaluator.java:219); Java's harness deletes nothing here
        // (AnalysisTestCase.useConfiguration, AnalysisTestCase.java:282), so the nodes the next
        // command finds dirty must stay to be change-pruned: only the rule context nodes go.
        if let Some(evaluator) = self.incremental.current_evaluator() {
            evaluator.delete_matching_for_testing(|k, _| {
                k.function_name()
                    == <crate::testing::rule_context_for_testing::RuleContextForTestingKey as Key>::FUNCTION
            });
        }
        self.finish_command();
    }

    /// The end of every harness command once its executor, if any, is gone:
    /// `notifyCommandComplete` from `afterCommand` (BlazeRuntime.java:760), the kept-graph check,
    /// the release of the kept graph's functions, and a new token for the next command.
    /// [`Self::end_command`] calls it after the executor's `afterCommand`; a sync whose executor
    /// creation failed calls it alone.
    ///
    /// The harness releases the kept graph's functions after every command. The server does so
    /// only when it releases the build arena of a command that was not a shutdown (blaze_runtime
    /// dispatcher.rs, `exec_internal`).
    ///
    /// Java syncs package loading once per `CommandEnvironment` and refuses a second sync in one
    /// command (CommandEnvironment.java:857-861), and each command has its own environment. So
    /// the command after a failed creation takes a new token: with the failed command's token,
    /// its sync would count as a second executor of that command and skip `handleDiffs`, which
    /// Java's next `sync` runs.
    fn finish_command(&mut self) {
        self.incremental.notify_command_complete();
        self.incremental
            .check_kept_graph_unshared("BuildViewTestCase");
        self.incremental.release_command_functions();
        self.command_token += 1;
    }

    /// Resets the SkyframeExecutor, as if a clean had been executed: the graph is dropped and
    /// the `BuildViewForTesting` is kept. The harness prepares package loading again at the next
    /// command (Java's `reinitializeSkyframeExecutor`).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:265 AnalysisTestCase.cleanSkyframe
    pub fn clean_skyframe(&mut self) {
        self.drop_graph();
    }

    /// Ends the command and drops the graph: where Java builds a new `SkyframeExecutor`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1176 SkyframeExecutor.resetEvaluator
    fn reset_graph(&mut self) {
        self.drop_graph();
        // Java builds a new BuildViewForTesting with the new executor.
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:219 AnalysisTestCase.useRuleClassProvider
        self.new_build_view_for_testing();
    }

    /// Ends the command and drops the graph (`skyframeExecutor.resetEvaluator()`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1176 SkyframeExecutor.resetEvaluator
    fn drop_graph(&mut self) {
        self.end_command();
        // Java's old result keeps reading the old executor's graph (AnalysisTestCase.java:157).
        if let Some(detached) = &self.result_graph
            && detached.0.get().is_none()
            && let Some(evaluator) = self.incremental.current_evaluator()
        {
            let _ = detached
                .0
                .set((evaluator, blaze_util::build_arena::lease()));
        }
        self.incremental.reset_evaluator();
        // The baseline of the kept configurations was in the dropped graph; Java's new executor
        // makes them again (initializeSkyframeExecutor, BuildViewTestCase.java:365).
        self.configurations = None;
    }

    /// `new BuildViewForTesting(...)`: the state of
    /// [`Self::get_skyframe_evaluated_target_keys`] starts empty.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewForTesting.java:111 BuildViewForTesting.currentActionLookupKeys
    fn new_build_view_for_testing(&mut self) {
        self.current_action_lookup_keys.clear();
        self.previous_proxy_node_keys.clear();
    }

    /// The action lookup keys whose nodes are new or have another version since the last scan
    /// (a configured target key that only delegates to the key of another configuration is left
    /// out); the scan's keys and versions are kept for the next one. Without a graph (no update
    /// since the last reset) the scan sees no key.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewForTesting.java:158 BuildViewForTesting.populateActionLookupKeyMapAndGetDiff
    fn populate_action_lookup_key_map_and_get_diff(&mut self) -> Vec<SkyKey> {
        let Some(evaluator) = self.incremental.current_evaluator() else {
            self.current_action_lookup_keys.clear();
            self.previous_proxy_node_keys.clear();
            return Vec::new();
        };
        let previous_proxy_node_keys = &self.previous_proxy_node_keys;
        let mut proxy_node_keys = std::collections::HashSet::new();
        let mut new_map = std::collections::HashMap::new();
        evaluator.for_each_node_entry_for_testing(|key, done, value, version| {
            if !crate::skyframe_build_view::is_action_lookup_key(key) {
                return;
            }
            if let Some(ct_key) = key.downcast::<ConfiguredTargetKey>() {
                if !done {
                    if previous_proxy_node_keys.contains(key) {
                        // The node is dirty and was a proxy before: left out while not done.
                        proxy_node_keys.insert(key.clone());
                        return;
                    }
                } else if let Some(value) = &value {
                    let value = value
                        .downcast_ref::<ConfiguredTargetValue>()
                        .expect("a configured target key's value");
                    if ct_key.get_configuration_key().cloned()
                        != value.get_configured_target().get_configuration_key()
                    {
                        // The node only delegates and does not own the configured target.
                        proxy_node_keys.insert(key.clone());
                        return;
                    }
                }
                // A done node without a value has an error: kept.
            }
            new_map.insert(key.clone(), version);
        });
        drop(evaluator);
        self.previous_proxy_node_keys = proxy_node_keys;
        // Maps.difference: the keys whose version differs and the keys only in the new map.
        let action_lookup_keys: Vec<SkyKey> = new_map
            .iter()
            .filter(|(key, version)| self.current_action_lookup_keys.get(*key) != Some(*version))
            .map(|(key, _)| key.clone())
            .collect();
        self.current_action_lookup_keys = new_map;
        action_lookup_keys
    }

    /// `AnalysisTestCase.getSkyframeEvaluatedTargetKeys()`: the keys of
    /// [`Self::populate_action_lookup_key_map_and_get_diff`] since the scan the last update made
    /// before analysing, checked against the number of configured objects that update evaluated.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:613 AnalysisTestCase.getSkyframeEvaluatedTargetKeys
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewForTesting.java:146 BuildViewForTesting.getSkyframeEvaluatedActionLookupKeyCountForTesting
    pub fn get_skyframe_evaluated_target_keys(&mut self) -> Vec<SkyKey> {
        let action_lookup_keys = self.populate_action_lookup_key_map_and_get_diff();
        let total = self
            .get_analysis_result()
            .get_analysis_phase_complete_stats()
            .targets_configured_total;
        blaze_util::check_state!(
            action_lookup_keys.len() as i64 == i64::from(total),
            "Number of newly evaluated action lookup values {} does not agree with number that \
             changed in graph: {}. Keys: {:?}",
            action_lookup_keys.len(),
            total,
            action_lookup_keys
        );
        action_lookup_keys
    }

    /// `AnalysisTestCase.assertNumberOfAnalyzedConfigurationsOfTargets`: for each label, how many
    /// of the configured target keys [`Self::get_skyframe_evaluated_target_keys`] gives have it.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:617 AnalysisTestCase.assertNumberOfAnalyzedConfigurationsOfTargets
    pub fn assert_number_of_analyzed_configurations_of_targets(
        &mut self,
        targets_with_counts: &[(&str, usize)],
    ) {
        let actual_set: Vec<Label> = self
            .get_skyframe_evaluated_target_keys()
            .iter()
            .filter_map(|key| key.downcast::<ConfiguredTargetKey>())
            .map(|key| key.get_label().clone())
            .collect();
        let expected: indexmap::IndexMap<Label, usize> = targets_with_counts
            .iter()
            .map(|(label, count)| (Label::parse_canonical_unchecked(label), *count))
            .collect();
        let actual: indexmap::IndexMap<Label, usize> = expected
            .keys()
            .map(|label| {
                (
                    label.clone(),
                    actual_set.iter().filter(|l| *l == label).count(),
                )
            })
            .collect();
        assert_eq!(actual, expected);
    }

    /// `skyframeExecutor.handleDiffsForTesting(eventHandler)`. With the harness's diff awareness
    /// (Java's tests have none: `diffAwarenessFactories` is empty), every file of the workspace
    /// is checked, applied by the next command's sync (module documentation). For a test case
    /// started with its own diff awareness ([`Self::initialize_skyframe_executor`]): a sync
    /// ([`Self::sync_skyframe_executor`]).
    ///
    /// PORT: Java's `handleDiffsForTesting` calls `handleDiffs` alone. Blaze's `handle_diffs`
    /// runs only inside the sync (incremental.rs `build_evaluator`), and a call beside it would
    /// be a second route, so this seam redoes the whole sync. The rest of the sync adds no diff
    /// the test reads afterwards: as in Java's `sync`, its precomputed values are recorded
    /// before `handle_diffs` evaluates the ignored subdirectories, and that evaluation takes the
    /// differencer's diff, the injections the test made before this call with it.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3721 SkyframeExecutor.handleDiffsForTesting
    pub fn handle_diffs_for_testing(&mut self) {
        if self.own_diff_awareness_factories {
            self.sync_skyframe_executor();
            return;
        }
        self.invalidate_everything();
    }

    /// `initializeSkyframeExecutor(doPackageLoadingChecks, diffAwarenessFactories)`: a new graph
    /// whose diff awareness is `diff_awareness_factories` in place of the harness's (so the
    /// harness's queued files are no longer seen; Java's test case has no other).
    ///
    /// PORT: Java builds a new executor and test environment; here the scratch files, the
    /// options and the rule class provider stay, and the graph and its diff awareness are new.
    /// Java's `doPackageLoadingChecks` is true at every caller of this overload, which is the
    /// harness's package factory (its checks are on); the argument is left out.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:267 BuildViewTestCase.initializeSkyframeExecutor
    pub fn initialize_skyframe_executor(
        &mut self,
        diff_awareness_factories: Vec<Arc<dyn DiffAwarenessFactory>>,
    ) {
        self.end_command();
        self.incremental = Arc::new(SkyframeIncrementalState::new(
            KeepGraphMode::Keep,
            diff_awareness_factories,
        ));
        self.own_diff_awareness_factories = true;
    }

    /// The test case's incremental state (the server's graph, diff awareness and Skyfocus
    /// state); a new one after [`Self::initialize_skyframe_executor`].
    pub fn incremental_state(&self) -> &Arc<SkyframeIncrementalState> {
        &self.incremental
    }

    /// The test's `syncSkyframeExecutor()`: `skyframeExecutor.sync(...)` for a "build" command,
    /// which runs `handleDiffs` and evaluates nothing else. The command ends and the next
    /// executor is made (its sync is `build_evaluator`'s) without the main repository mapping
    /// that [`Self::new_executor`] evaluates, and no configuration is created: an evaluation
    /// after the sync would take the diff it recorded, which the test reads from the
    /// evaluator's differencer (`SkyframeExecutor::get_recorded_diff_for_testing`).
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutorTest.java:2712 SequencedSkyframeExecutorTest.syncSkyframeExecutor
    pub fn sync_skyframe_executor(&mut self) {
        if let Err(e) = self.try_sync_skyframe_executor() {
            panic!("cannot create the SkyframeExecutor: {e}");
        }
    }

    /// [`Self::sync_skyframe_executor`] for a test that expects the creation to fail: its
    /// error, and no executor.
    pub fn try_sync_skyframe_executor(&mut self) -> Result<(), SkyframeExecutorCreationError> {
        self.end_command();
        let options = Arc::new(self.parse_options());
        let build_options = Arc::new(blaze_build_config::top_level::create_build_options(
            &self.configuration_provider(),
            &options,
        ));
        let executor = match self.try_create_executor(&options, &build_options) {
            Ok(executor) => executor,
            Err(e) => {
                self.finish_command();
                return Err(e);
            }
        };
        self.state = Some(ExecutorState {
            executor,
            target_config: None,
            exec_config: None,
            build_options,
            options,
        });
        self.check_fail_fast();
        Ok(())
    }

    /// `invalidateFilesUnderPathForTesting(reporter, EVERYTHING_MODIFIED, root)`.
    fn invalidate_everything(&mut self) {
        let root = Root::from_path(self.root_directory.clone());
        self.invalidate_files_under_path_for_testing(ModifiedFileSet::EVERYTHING_MODIFIED, &root);
    }

    /// `skyframeExecutor.invalidateFilesUnderPathForTesting(reporter, modifiedFileSet,
    /// pathEntry)`: the next command checks these files of the workspace.
    ///
    /// PORT: applied by the next command's sync (module documentation).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4477 SkyframeExecutor.invalidateFilesUnderPathForTesting
    pub fn invalidate_files_under_path_for_testing(
        &mut self,
        modified_file_set: ModifiedFileSet,
        path_entry: &Root,
    ) {
        if *path_entry != Root::from_path(self.root_directory.clone()) {
            // The harness's diff awareness serves only the workspace: another path entry is
            // checked now, on the graph the last command gave back, as Java does at the call.
            self.end_command();
            if let Err(e) = self.incremental.invalidate_files_under_path_for_testing(
                &self.tsgm,
                &modified_file_set,
                path_entry,
            ) {
                panic!("AbruptExitException: {}", e.abrupt_exit_message());
            }
            return;
        }
        // Values the last build cleared are deleted now, before the files are noted.
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4480 SkyframeExecutor.invalidateFilesUnderPathForTesting
        let event_handler = self.event_handler();
        self.incremental.drop_configured_targets_now(event_handler);
        self.pending_files.add(modified_file_set);
        self.end_command();
    }

    /// Changes the rule class provider to be used for the loading and the analysis phase: the
    /// configuration is reset to the defaults and the next request builds a new executor with
    /// the provider.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:219 AnalysisTestCase.useRuleClassProvider
    pub fn use_rule_class_provider(&mut self, rule_class_provider: RuleClassProviders) {
        self.rule_class_providers = Some(Arc::new(rule_class_provider));
        // Java: useConfiguration(), then a new executor (createSkyframeExecutor). The graph goes
        // first, so that a BuildView kind's configurations are created in the new one.
        self.reset_graph();
        self.use_configuration(&[]);
    }

    /// [`Self::use_rule_class_provider`] with a provider shared between tests (Java passes the
    /// same `TestRuleClassProvider.getRuleClassProvider()` instance to every test).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:219 AnalysisTestCase.useRuleClassProvider
    pub fn use_shared_rule_class_provider(&mut self, rule_class_provider: Arc<RuleClassProviders>) {
        self.rule_class_providers = Some(rule_class_provider);
        // Java: useConfiguration(), then a new executor (createSkyframeExecutor). The graph goes
        // first, so that a BuildView kind's configurations are created in the new one.
        self.reset_graph();
        self.use_configuration(&[]);
    }

    /// Java `SkyframeQueryHelper.useRuleClassProvider`: the loading-only helper's form of
    /// [`Self::use_shared_rule_class_provider`]. It only starts a new executor with the provider
    /// (`initTargetPatternEvaluator`: a new executor and its sync, no evaluation): the
    /// configuration arguments stay, and no file is written (no `useConfiguration`).
    ///
    /// PORT: the executor is built by the next request (module documentation).
    // Java: src/test/java/com/google/devtools/build/lib/query2/testutil/SkyframeQueryHelper.java:374 SkyframeQueryHelper.useRuleClassProvider
    // Java: src/test/java/com/google/devtools/build/lib/query2/testutil/SkyframeQueryHelper.java:319 SkyframeQueryHelper.initTargetPatternEvaluator
    pub fn use_rule_class_provider_for_loading(
        &mut self,
        rule_class_provider: Arc<RuleClassProviders>,
    ) {
        assert!(
            self.loading_only,
            "use_rule_class_provider_for_loading: Java's SkyframeQueryHelper method; call \
             use_loading_only_mode first"
        );
        self.rule_class_providers = Some(rule_class_provider);
        // Java builds a new SkyframeExecutor: a new graph.
        self.reset_graph();
    }

    /// The configuration part of the rule class provider (fragments and options).
    pub(crate) fn configuration_provider(&self) -> Arc<BazelRuleClassProvider> {
        match &self.rule_class_providers {
            Some(p) => p.configuration.clone(),
            None => Arc::new(BazelRuleClassProvider::create()),
        }
    }

    /// The option classes of the test's options parser: Java `AnalysisTestCase.useConfiguration`'s
    /// list, the fragment options, and `RepositoryOptions` (Java injects the repository
    /// precomputed values directly).
    fn options_classes(&self) -> Vec<OptionsClassRef> {
        let mut classes: Vec<OptionsClassRef> = vec![
            ExecutionOptions::class(),
            PackageOptions::class(),
            BuildLanguageOptions::class(),
            BuildRequestOptions::class(),
            AnalysisOptions::class(),
            KeepGoingOption::class(),
            LoadingPhaseThreadsOption::class(),
            LoadingOptions::class(),
            RepositoryOptions::class(),
        ];
        for class in self.configuration_provider().get_options_classes() {
            let class = class.options_class();
            if !classes.iter().any(|c| std::ptr::eq(*c, class)) {
                classes.push(class);
            }
        }
        classes
    }

    /// Parses the options of the current state.
    pub(crate) fn parse_options(&self) -> OptionsParser {
        // PORT: Java's BuildViewTestCase gives its configuration arguments to
        // createBuildOptionsForTesting only; the harness also parses them for its executor's
        // options (module documentation), with the alias flag as the command's options parser
        // has it, so a name given by `--flag_alias` parses there as its Starlark flag.
        // Java: com/google/devtools/build/lib/runtime/BlazeCommandDispatcher.java:1021 BlazeCommandDispatcher.createOptionsParser
        let alias_flag = (self.kind == TestCaseKind::BuildView).then_some("flag_alias");
        let mut parser = OptionsParser::builder()
            .options_classes(&self.options_classes())
            .skip_starlark_option_prefixes()
            .with_alias_flag(alias_flag)
            .build()
            .unwrap_or_else(|e| panic!("{}", e.get_message()));
        let parse = |parser: &mut OptionsParser, args: &[String]| {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            parser
                .parse(&args)
                .unwrap_or_else(|e| panic!("OptionsParsingException: {}", e.get_message()));
        };
        // PORT: Java's AnalysisMock.getPrecomputedValues and the FakeRegistry (module
        // documentation): the registry is the empty `modules` directory, the repository cache
        // and the repo contents cache are off the workspace.
        parse(
            &mut parser,
            &[
                format!("--registry=file://{}", self.module_root.get_path_string()),
                format!(
                    "--repository_cache={}",
                    self.directory
                        .root
                        .get_child("repository_cache")
                        .get_path_string()
                ),
                "--repo_contents_cache=".to_string(),
                "--lockfile_mode=update".to_string(),
                "--check_direct_dependencies=warning".to_string(),
            ],
        );
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:558 BuildViewTestCase.parsePackageOptions
        if self.kind == TestCaseKind::BuildView {
            parse(
                &mut parser,
                &[format!("--default_visibility={}", self.default_visibility)],
            );
        }
        parse(&mut parser, &self.package_options);
        parse(&mut parser, &self.precomputed_args);
        // getDefaultBuildLanguageOptions
        parse(&mut parser, &self.default_build_language_options);
        parse(&mut parser, &self.build_language_options);
        parse(&mut parser, &self.get_defaults_for_configuration());
        parse(&mut parser, &self.configuration_args);
        if !self.starlark_options.is_empty() {
            parser.set_starlark_options(self.starlark_options.clone());
        }
        parser
    }

    /// A new executor whose baseline is `build_options`, with the main repository mapping
    /// evaluated (Java `createBuildOptionsForTesting` evaluates it first).
    fn new_executor(
        &self,
        options: &Arc<OptionsParser>,
        build_options: &Arc<BuildOptions>,
    ) -> SkyframeExecutor {
        let executor = self.create_executor(options, build_options);
        // Java: createBuildOptionsForTesting evaluates the main repository mapping. Java's
        // SkyframeQueryHelper (loading-only mode) creates its executor and syncs it, and
        // evaluates nothing before the test's first query: a value read here would outlive the
        // files the test writes next in the kept graph.
        // Java: src/test/java/com/google/devtools/build/lib/query2/testutil/SkyframeQueryHelper.java:319 SkyframeQueryHelper.initTargetPatternEvaluator
        if !self.loading_only
            && let Err(e) =
                executor.get_main_repo_mapping(false, LOADING_PHASE_THREADS, self.event_handler())
        {
            panic!("InvalidConfigurationException: Cannot find main repository mapping: {e:?}");
        }
        executor
    }

    /// A new executor whose baseline is `build_options`: the sync of its making and nothing
    /// evaluated after it ([`Self::sync_skyframe_executor`] reads what the sync recorded).
    fn create_executor(
        &self,
        options: &Arc<OptionsParser>,
        build_options: &Arc<BuildOptions>,
    ) -> SkyframeExecutor {
        self.try_create_executor(options, build_options)
            .unwrap_or_else(|e| panic!("cannot create the SkyframeExecutor: {e}"))
    }

    /// [`Self::create_executor`], with the creation's error.
    fn try_create_executor(
        &self,
        options: &Arc<OptionsParser>,
        build_options: &Arc<BuildOptions>,
    ) -> Result<SkyframeExecutor, SkyframeExecutorCreationError> {
        let inputs = SkyframeExecutorInputs {
            // The executor builder's default (SequencedSkyframeExecutor.java:838): no test case
            // injects a reporter.
            bug_reporter: blaze_util::bug_report::default_instance(),
            // The test case's graph, as the server's command gives its executor.
            incremental: Some(IncrementalCommand {
                state: self.incremental.clone(),
                command_id: format!("BuildViewTestCase-{}", self.command_token),
                command_token: self.command_token,
                tsgm: self.tsgm.clone(),
                batch: false,
                track_incremental_state: self.track_incremental_state,
                // `if (discardAnalysisCache) buildView.clearAnalysisCache(...)` after the update.
                // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:448 AnalysisTestCase.update
                discard_analysis_cache: options
                    .get_options::<AnalysisOptions>()
                    .is_some_and(|o| o.discard_analysis_cache),
                keep_state_after_build: true,
            }),
            workspace: self.root_directory.clone(),
            working_directory: self.root_directory.clone(),
            output_base: self.output_base.clone(),
            // ServerDirectories(rootDirectory, outputBase, outputBase): the install base is the
            // workspace.
            install_base: self.root_directory.clone(),
            exec_root_base: self.output_base.get_child("execroot"),
            product_name: self.analysis_mock.get_product_name().to_string(),
            workspace_name: "_main".to_string(),
            options: options.clone(),
            reporter: self.event_handler(),
            client_env: IndexMap::new(),
            repo_env: IndexMap::new(),
            nonstrict_repo_env: IndexMap::new(),
            repo_precomputed: self.repo_precomputed.clone(),
            keep_going: false,
            top_level_build_options: Some((**build_options).clone()),
            execution: None,
            syscall_cache: Some(self.executor_syscall_cache()),
            // BuildViewTestCase sets no supplier: isMergedSkyframeAnalysisExecution is false.
            merged_skyframe_analysis_execution: false,
            package_locator: None,
        };
        // The harness's own test function (`getRuleContextForTesting`), then the test's.
        let slot = self.rule_context_services.clone();
        let extra = self.extra_sky_functions.clone();
        let extra_sky_functions = move |builder: EvaluatorBuilder| {
            let builder = crate::testing::rule_context_for_testing::register(builder, slot.clone());
            match &extra {
                Some(f) => f(builder),
                None => builder,
            }
        };
        let executor = SkyframeExecutor::create_with_rule_class_providers(
            inputs,
            None,
            Some(match &self.builtin_modules {
                Some(f) => f(&self.root_directory),
                None => self.analysis_mock.get_builtin_modules(&self.root_directory),
            }),
            Some(&extra_sky_functions),
            self.rule_class_providers.as_deref(),
        )?;
        // workspaceStatusActionFactory = new AnalysisTestUtil.DummyWorkspaceStatusActionFactory(),
        // given to the executor's builder (setWorkspaceStatusActionFactory).
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:280 BuildViewTestCase.initializeSkyframeExecutor
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:169 AnalysisTestCase.createMocks
        if let Some(services) = executor.get_analysis_services() {
            let _ = services.workspace_status_action_factory.set(Arc::new(
                crate::testing::analysis_test_util::DummyWorkspaceStatusActionFactory,
            ));
        }
        *self.rule_context_services.lock() = executor.get_analysis_services().cloned();
        Ok(executor)
    }

    /// `createBuildOptions(args)`: the build options of `args` (native and Starlark flags) parsed
    /// by PARSED_FLAGS in the test's executor; no configuration is created.
    ///
    /// PORT: Java's `skyframeExecutor` exists without configurations; the harness holds an
    /// executor only together with its configurations (module documentation), so without one
    /// an executor over the current options is made for this call and dropped after it.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:462 BuildViewTestCase.createBuildOptions
    pub fn create_build_options(
        &mut self,
        args: &[&str],
    ) -> Result<BuildOptions, blaze_build_config::fragment::InvalidConfigurationException> {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        if let Some(state) = &self.state {
            return self.create_build_options_for_testing(&state.executor, args);
        }
        let options = Arc::new(self.parse_options());
        let build_options = Arc::new(blaze_build_config::top_level::create_build_options(
            &self.configuration_provider(),
            &options,
        ));
        let executor = self.new_executor(&options, &build_options);
        self.create_build_options_for_testing(&executor, args)
    }

    /// `SkyframeExecutor.createBuildOptionsForTesting(reporter, args)`: the build options of
    /// `args` (native and Starlark flags) parsed by PARSED_FLAGS in `executor`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1837 SkyframeExecutor.createBuildOptionsForTesting
    fn create_build_options_for_testing(
        &self,
        executor: &SkyframeExecutor,
        args: Vec<String>,
    ) -> Result<BuildOptions, blaze_build_config::fragment::InvalidConfigurationException> {
        use blaze_build_config::fragment::InvalidConfigurationException;
        use blaze_build_config::parsed_flags::ParsedFlagsKey;
        let main_repository_mapping = executor
            .get_main_repo_mapping(false, LOADING_PHASE_THREADS, self.event_handler())
            .map_err(|e| {
                InvalidConfigurationException::with_code(
                    format!("Cannot find main repository mapping: {e:?}"),
                    "INVALID_BUILD_OPTIONS",
                )
            })?;
        let flag_alias_mappings: Vec<(String, Label)> = args
            .iter()
            .filter_map(|arg| arg.strip_prefix("--flag_alias="))
            .map(|arg| {
                let pair: Vec<&str> = arg.split('=').collect();
                (
                    pair[0].to_string(),
                    Label::parse_canonical_unchecked(pair[1]),
                )
            })
            .collect();
        // Parse the options.
        let root_package = blaze_cmdline::LabelPackageContext::of(
            &blaze_cmdline::PackageIdentifier::create_root_package(
                blaze_cmdline::repository_name::MAIN.clone(),
            ),
            main_repository_mapping,
        );
        let parsed_flags_key = ParsedFlagsKey::create(args, root_package, flag_alias_mappings);
        // evaluateSkyKeys(eventHandler, ImmutableList.of(parsedFlagsKey)) (SkyframeExecutor.java:1867)
        let result = executor.evaluate_sky_keys(
            self.event_handler(),
            &[SkyKey::new(parsed_flags_key.clone())],
            false,
        );
        if let Some((_, error)) = result.error_map().first() {
            if let Some(e) = error.get_exception() {
                return Err(InvalidConfigurationException::with_code(
                    e.to_string(),
                    "INVALID_BUILD_OPTIONS",
                ));
            }
            return Err(InvalidConfigurationException::with_code(
                "cannot load build configuration key because of this cycle",
                "CYCLE",
            ));
        }
        let parsed_flags_value = result.get(&parsed_flags_key).expect("PARSED_FLAGS value");
        Ok(BuildOptions::of(
            self.configuration_provider().get_options_classes(),
            parsed_flags_value.parsing_result(),
        ))
    }

    /// Builds the executor and the configurations of the current command if there is none.
    fn ensure_executor(&mut self) {
        if let Err(e) = self.try_ensure_executor() {
            panic!("InvalidConfigurationException: {}", e.get_message());
        }
    }

    /// [`Self::ensure_executor`], returning the configuration error (Java's
    /// `InvalidConfigurationException` of `createConfiguration`).
    pub(crate) fn try_ensure_executor(
        &mut self,
    ) -> Result<(), blaze_build_config::fragment::InvalidConfigurationException> {
        // Java checks no file on a scratch write (module documentation).
        if self.state.is_some() {
            return Ok(());
        }
        let options = Arc::new(self.parse_options());
        if self.kind == TestCaseKind::BuildView && !self.loading_only {
            return self.ensure_build_view_executor(options);
        }
        // Java: createBuildOptions (createBuildOptionsForTesting).
        let mut build_options = Arc::new(blaze_build_config::top_level::create_build_options(
            &self.configuration_provider(),
            &options,
        ));
        let mut executor = self.new_executor(&options, &build_options);
        if !options.get_skipped_args().is_empty() {
            // PORT: the executor's baseline is fixed at construction (module documentation), so
            // the build settings are loaded by an executor with the native options, and the
            // configurations are created by a new one with the parsed options.
            build_options = Arc::new(if self.kind == TestCaseKind::Analysis {
                // AnalysisTestCase.useConfiguration parses the native arguments with its full
                // options parser (the package and language options among them) and only the
                // skipped ones with a StarlarkOptionsParser over the executor's target loader,
                // which adds the Starlark options to that parser:
                // `BuildOptions.of(fragment options classes, optionsParser)`.
                // PORT: the skipped arguments are parsed by PARSED_FLAGS (the same Starlark
                // options parser, ParsedFlagsFunction), and its Starlark options are added to
                // the native options.
                // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:282 AnalysisTestCase.useConfiguration
                let starlark =
                    self.create_build_options_for_testing(&executor, options.get_skipped_args())?;
                let mut builder = build_options.to_builder();
                builder.add_starlark_options(starlark.get_starlark_options().clone());
                // The parser's scope types go with its Starlark options.
                builder.add_scope_type_map(starlark.get_scope_type_map().clone());
                builder.build()
            } else {
                // The Configuration kind and the loading-only mode (the BuildView kind goes
                // through ensure_build_view_executor): every argument with
                // createBuildOptionsForTesting (PARSED_FLAGS), which loads the Starlark build
                // settings.
                // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:462 BuildViewTestCase.createBuildOptions
                let mut args = self.get_defaults_for_configuration();
                args.extend(self.configuration_args.iter().cloned());
                self.create_build_options_for_testing(&executor, args)?
            });
            executor.after_command();
            // The first executor gives its graph back before the next one takes it (an executor
            // that still holds the graph would make the next one start from a new graph).
            drop(executor);
            executor = self.new_executor(&options, &build_options);
        }
        if self.loading_only {
            self.state = Some(ExecutorState {
                executor,
                target_config: None,
                exec_config: None,
                build_options,
                options,
            });
            self.check_fail_fast();
            return Ok(());
        }
        if self.kind == TestCaseKind::Analysis {
            // AnalysisTestCase.useConfiguration creates no configuration: BuildView.update sets
            // the baseline and creates them; getTargetConfiguration and getExecConfiguration
            // read the last successful update's.
            // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:282 AnalysisTestCase.useConfiguration
            self.state = Some(ExecutorState {
                executor,
                target_config: None,
                exec_config: None,
                build_options,
                options,
            });
            self.check_fail_fast();
            return Ok(());
        }
        // Java: createConfiguration, after setBaselineConfiguration.
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:453 BuildViewTestCase.createConfiguration
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/ConfigurationTestCase.java:188 ConfigurationTestCase.createConfiguration
        executor
            .set_baseline_configuration(&build_options, self.event_handler())
            .map_err(|e| match e {
                crate::skyframe_executor::AdjustForExecError::InvalidConfiguration(e) => e,
                crate::skyframe_executor::AdjustForExecError::Interrupted => {
                    panic!("InterruptedException")
                }
            })?;
        let target_config =
            executor.create_configuration(self.event_handler(), build_options.clone(), false)?;
        let exec_config = if self.kind == TestCaseKind::Configuration {
            None
        } else {
            // Java: AnalysisTestUtil.execOptions.
            let exec_options =
                exec_options(&executor, target_config.get_options(), self.event_handler());
            let exec_config = executor
                .get_configuration(self.event_handler(), Arc::new(exec_options), false)
                .unwrap_or_else(|e| panic!("InvalidConfigurationException: {}", e.get_message()));
            // Java: createBuildView's precondition.
            // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:672 BuildViewTestCase.createBuildView
            blaze_util::check_state!(
                *exec_config == *target_config || exec_config.is_exec_configuration(),
                "Exec configuration {} is not an exec configuration' and does not match target configuration {}",
                exec_config.checksum(),
                target_config.checksum()
            );
            Some(exec_config)
        };
        self.state = Some(ExecutorState {
            executor,
            target_config: Some(target_config),
            exec_config,
            build_options,
            options,
        });
        self.check_fail_fast();
        Ok(())
    }

    /// The executor of a `BuildView` kind's command, with the configurations of the last
    /// `useConfiguration` ([`UseConfigurationState`]); when there are none, they are created
    /// now (`useConfiguration` and `invalidatePackages` call this at once, as Java creates them
    /// there).
    ///
    /// PORT: an executor per command (module documentation). A later command's executor is
    /// built over the graph, which holds the baseline values `setBaselineConfiguration` injected
    /// when the configurations were created (the executor reads them at construction), as
    /// Java's one executor keeps its precomputed values: it does not set the baseline again.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:646 BuildViewTestCase.useConfiguration
    fn ensure_build_view_executor(
        &mut self,
        options: Arc<OptionsParser>,
    ) -> Result<(), blaze_build_config::fragment::InvalidConfigurationException> {
        if let Some(configurations) = &self.configurations {
            let build_options = configurations.build_options.clone();
            let target_config = configurations.target_config.clone();
            let exec_config = configurations.exec_config.clone();
            let baseline = configurations.baseline.clone();
            let baseline_exec = configurations.baseline_exec.clone();
            let executor = self.new_executor(&options, &build_options);
            // Kept configurations always come with the baseline values saved at their creation
            // (UseConfigurationState); without kept configurations nothing is injected here, as
            // in Java's order.
            if executor.get_baseline_configuration().is_none() {
                // PORT: Blaze only. A change of the loading signature (the Starlark semantics:
                // `setBuildLanguageOptions`) makes the next command start from a new graph
                // (incremental.rs `LoadingSignature`), where Java's executor keeps its graph and
                // its precomputed values. The baseline values of the kept configurations are
                // injected again as they were: Java computes the exec baseline only in
                // setBaselineConfiguration (:458, :685), not with the later options.
                // It goes when the Starlark semantics leave `LoadingSignature` (incremental.rs:109),
                // that is, when a change of `PrecomputedValue.STARLARK_SEMANTICS` invalidates its
                // dependents instead of discarding the graph.
                executor.reinject_baseline_configuration(baseline, baseline_exec);
            }
            self.state = Some(ExecutorState {
                executor,
                target_config: Some(target_config),
                exec_config: Some(exec_config),
                build_options,
                options,
            });
            self.check_fail_fast();
            return Ok(());
        }
        if self.no_op_use_configuration {
            // No useConfiguration ran: no configuration and no baseline.
            // Java: src/test/java/com/google/devtools/build/lib/analysis/producers/ProducerTestCase.java:27 ProducerTestCase.useConfiguration
            let build_options = Arc::new(blaze_build_config::top_level::create_build_options(
                &self.configuration_provider(),
                &options,
            ));
            let executor = self.new_executor(&options, &build_options);
            self.state = Some(ExecutorState {
                executor,
                target_config: None,
                exec_config: None,
                build_options,
                options,
            });
            self.check_fail_fast();
            return Ok(());
        }
        // targetConfig = createConfiguration(defaults + args).
        let mut args = self.get_defaults_for_configuration();
        args.extend(self.configuration_args.iter().cloned());
        let (executor, build_options, target_config) =
            self.create_configuration_in_new_executor(&options, args)?;
        // execConfig = getConfiguration(AnalysisTestUtil.execOptions(targetConfig.getOptions())).
        let exec_options =
            exec_options(&executor, target_config.get_options(), self.event_handler());
        // Java's failFastHandler throws at the error event, inside the exec transition.
        self.check_fail_fast();
        let exec_config = executor
            .get_configuration(self.event_handler(), Arc::new(exec_options), false)
            .unwrap_or_else(|e| panic!("InvalidConfigurationException: {}", e.get_message()));
        self.check_fail_fast();
        // createBuildView: its precondition, then setBaselineConfiguration(targetConfig's
        // options).
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:669 BuildViewTestCase.createBuildView
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:672 BuildViewTestCase.createBuildView
        blaze_util::check_state!(
            *exec_config == *target_config || exec_config.is_exec_configuration(),
            "Exec configuration {} is not an exec configuration' and does not match target configuration {}",
            exec_config.checksum(),
            target_config.checksum()
        );
        executor
            .set_baseline_configuration(target_config.get_options(), self.event_handler())
            .map_err(|e| match e {
                crate::skyframe_executor::AdjustForExecError::InvalidConfiguration(e) => e,
                crate::skyframe_executor::AdjustForExecError::Interrupted => {
                    panic!("InterruptedException")
                }
            })?;
        let baseline = executor
            .get_baseline_configuration()
            .expect("the baseline setBaselineConfiguration injected");
        let baseline_exec = executor
            .get_baseline_exec_configuration()
            .expect("the exec baseline setBaselineConfiguration injected");
        self.configurations = Some(UseConfigurationState {
            target_config: target_config.clone(),
            exec_config: exec_config.clone(),
            build_options: build_options.clone(),
            baseline,
            baseline_exec,
        });
        self.state = Some(ExecutorState {
            executor,
            target_config: Some(target_config),
            exec_config: Some(exec_config),
            build_options,
            options,
        });
        self.check_fail_fast();
        Ok(())
    }

    /// `createConfiguration(args)` in a new executor: `createBuildOptions`
    /// (`createBuildOptionsForTesting`: PARSED_FLAGS, which applies `--flag_alias` and loads the
    /// Starlark build settings), `setBaselineConfiguration`, then `createConfiguration`.
    ///
    /// PORT: an executor's options are fixed at construction (module documentation): PARSED_FLAGS
    /// runs in an executor with the native options, and the configuration is created by a new
    /// one with the parsed options.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:453 BuildViewTestCase.createConfiguration
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:462 BuildViewTestCase.createBuildOptions
    fn create_configuration_in_new_executor(
        &self,
        options: &Arc<OptionsParser>,
        args: Vec<String>,
    ) -> Result<
        (
            SkyframeExecutor,
            Arc<BuildOptions>,
            Arc<BuildConfigurationValue>,
        ),
        blaze_build_config::fragment::InvalidConfigurationException,
    > {
        let native_options = Arc::new(blaze_build_config::top_level::create_build_options(
            &self.configuration_provider(),
            options,
        ));
        let executor = self.new_executor(options, &native_options);
        let parsed = self.create_build_options_for_testing(&executor, args);
        executor.after_command();
        // The first executor gives its graph back before the next one takes it (an executor
        // that still holds the graph would make the next one start from a new graph).
        drop(executor);
        let build_options = Arc::new(parsed?);
        let executor = self.new_executor(options, &build_options);
        executor
            .set_baseline_configuration(&build_options, self.event_handler())
            .map_err(|e| match e {
                crate::skyframe_executor::AdjustForExecError::InvalidConfiguration(e) => e,
                crate::skyframe_executor::AdjustForExecError::Interrupted => {
                    panic!("InterruptedException")
                }
            })?;
        let target_config =
            executor.create_configuration(self.event_handler(), build_options.clone(), false)?;
        Ok((executor, build_options, target_config))
    }

    fn state(&mut self) -> &ExecutorState {
        self.ensure_executor();
        self.state.as_ref().expect("executor state")
    }

    /// `getSkyframeExecutor()`.
    pub fn skyframe_executor(&mut self) -> &SkyframeExecutor {
        &self.state().executor
    }

    /// `getTargetConfiguration()`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1924 BuildViewTestCase.getTargetConfiguration
    pub fn get_target_configuration(&mut self) -> Arc<BuildConfigurationValue> {
        if self.kind == TestCaseKind::Analysis {
            // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:351 AnalysisTestCase.getTargetConfiguration
            return self
                .universe_config
                .clone()
                .expect("NullPointerException: no successful update yet (universeConfig)");
        }
        self.state()
            .target_config
            .clone()
            .expect("the target configuration (none in loading-only mode)")
    }

    /// `getExecConfiguration()`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1928 BuildViewTestCase.getExecConfiguration
    pub fn get_exec_configuration(&mut self) -> Arc<BuildConfigurationValue> {
        if self.kind == TestCaseKind::Analysis {
            // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:355 AnalysisTestCase.getExecConfiguration
            return self
                .universe_exec_config
                .clone()
                .expect("NullPointerException: no successful update yet (execConfig)");
        }
        self.state()
            .exec_config
            .clone()
            .expect("the exec configuration of a BuildViewTestCase")
    }

    /// `getConfiguration(ConfiguredTarget)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1940 BuildViewTestCase.getConfiguration
    pub fn get_configuration(
        &mut self,
        ct: &ConfiguredTarget,
    ) -> Option<Arc<BuildConfigurationValue>> {
        let handler = self.event_handler();
        let key = ct.get_configuration_key()?;
        self.state()
            .executor
            .get_configuration_for_key(handler, &key)
    }

    /// `createConfiguration(args...)`: a configuration for the given options (with the current
    /// defaults), in the current evaluator.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:453 BuildViewTestCase.createConfiguration
    pub fn create_configuration(&mut self, args: &[&str]) -> Arc<BuildConfigurationValue> {
        let saved = std::mem::replace(
            &mut self.configuration_args,
            args.iter().map(|s| s.to_string()).collect(),
        );
        let options = self.parse_options();
        self.configuration_args = saved;
        let build_options = if options.get_skipped_args().is_empty() {
            Arc::new(blaze_build_config::top_level::create_build_options(
                &self.configuration_provider(),
                &options,
            ))
        } else {
            // createBuildOptions(args) is createBuildOptionsForTesting, which loads the Starlark
            // build settings.
            // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:462 BuildViewTestCase.createBuildOptions
            let mut all_args = self.get_defaults_for_configuration();
            all_args.extend(args.iter().map(|s| s.to_string()));
            self.ensure_executor();
            let state = self
                .state
                .as_ref()
                .expect("the executor ensure_executor made");
            Arc::new(
                self.create_build_options_for_testing(&state.executor, all_args)
                    .unwrap_or_else(|e| {
                        panic!("InvalidConfigurationException: {}", e.get_message())
                    }),
            )
        };
        let handler = self.event_handler();
        let executor = &self.state().executor;
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:458 BuildViewTestCase.createConfiguration
        executor
            .set_baseline_configuration(&build_options, handler.clone())
            .unwrap_or_else(|e| match e {
                crate::skyframe_executor::AdjustForExecError::InvalidConfiguration(e) => {
                    panic!("InvalidConfigurationException: {}", e.get_message())
                }
                crate::skyframe_executor::AdjustForExecError::Interrupted => {
                    panic!("InterruptedException")
                }
            });
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:459 BuildViewTestCase.createConfiguration
        let result = executor
            .create_configuration(handler, build_options, false)
            .unwrap_or_else(|e| panic!("InvalidConfigurationException: {}", e.get_message()));
        self.check_fail_fast();
        result
    }

    /// The parsed options of the current state (`AnalysisTestCase.optionsParser`).
    pub fn get_options(&mut self) -> Arc<OptionsParser> {
        self.state().options.clone()
    }

    /// `AnalysisTestCase.buildOptions`.
    pub fn get_build_options(&mut self) -> Arc<BuildOptions> {
        self.state().build_options.clone()
    }

    // -----------------------------------------------------------------------------------------
    // Loading.

    /// `getTarget(label)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:468 BuildViewTestCase.getTarget
    pub fn get_target(&mut self, label: &str) -> Result<Target, NoSuchThingOrInterrupted> {
        let label = parse_label(label);
        let handler = self.event_handler();
        let result = self
            .state()
            .executor
            .get_package_manager()
            .get_target(handler, &label);
        self.check_fail_fast();
        result
    }

    /// Checks that loading the given target fails with the expected error message.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:489 BuildViewTestCase.assertTargetError
    pub fn assert_target_error(&mut self, label: &str, expected_error: &str) {
        if self.get_target(label).is_ok() {
            panic!("Expected loading phase failure for target {label}");
        }
        self.assert_contains_event(expected_error);
    }

    /// Create and return a scratch rule.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1292 BuildViewTestCase.scratchRule
    pub fn scratch_rule(&mut self, package_name: &str, rule_name: &str, lines: &[&str]) -> Target {
        // Allow to create the BUILD file also in the top package.
        let build_file_path_string = if package_name.is_empty() {
            "BUILD".to_string()
        } else {
            format!("{package_name}/BUILD")
        };
        self.scratch.file(&build_file_path_string, lines);
        let root = Root::from_path(self.root_directory.clone());
        self.invalidate_files_under_path_for_testing(
            ModifiedFileSet::builder()
                .modify(PathFragment::create(&build_file_path_string))
                .build(),
            &root,
        );
        self.get_target(&format!("//{package_name}:{rule_name}"))
            .unwrap_or_else(|e| panic!("{e:?}"))
    }

    // -----------------------------------------------------------------------------------------
    // Configured targets.

    /// `getConfiguredTarget(label)`, in the target configuration.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1081 BuildViewTestCase.getConfiguredTarget
    pub fn get_configured_target(&mut self, label: &str) -> Option<ConfiguredTarget> {
        let config = self.get_target_configuration();
        self.get_configured_target_in(label, Some(&config))
    }

    /// `getConfiguredTarget(label, config)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1113 BuildViewTestCase.getConfiguredTarget
    pub fn get_configured_target_in(
        &mut self,
        label: &str,
        config: Option<&Arc<BuildConfigurationValue>>,
    ) -> Option<ConfiguredTarget> {
        self.get_configured_target_and_data_in(label, config)
            .map(|ctad| ctad.get_configured_target().clone())
    }

    /// `getConfiguredTargetAndData(label)`, in the target configuration.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1137 BuildViewTestCase.getConfiguredTargetAndData
    pub fn get_configured_target_and_data(
        &mut self,
        label: &str,
    ) -> Option<ConfiguredTargetAndData> {
        let config = self.get_target_configuration();
        self.get_configured_target_and_data_in(label, Some(&config))
    }

    /// `getConfiguredTargetAndData(label, config)` (Java
    /// `SkyframeExecutor.getConfiguredTargetAndDataForTesting`).
    ///
    /// PORT: evaluates the `ConfiguredTargetKey` and wraps the value as
    /// `ConfiguredTargetAndDataProducer` does (module documentation).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4532 SkyframeExecutor.getConfiguredTargetAndDataForTesting
    pub fn get_configured_target_and_data_in(
        &mut self,
        label: &str,
        config: Option<&Arc<BuildConfigurationValue>>,
    ) -> Option<ConfiguredTargetAndData> {
        let label = parse_label(label);
        let key = ConfiguredTargetKey::builder()
            .set_label(label.clone())
            .set_configuration(config.map(|c| c.as_ref()))
            .build();
        let handler = self.event_handler();
        let state = self.state();
        let executor = &state.executor;
        // try (var closer = new EnableAnalysisScope()) (SkyframeExecutor.java:4557)
        let closer = crate::skyframe_executor::EnableAnalysisScope::new(executor);
        let result = executor
            .evaluate(
                &[SkyKey::new(key.clone())],
                false,
                default_thread_count(),
                handler.clone(),
            )
            .unwrap_or_else(|_| panic!("InterruptedException"));
        drop(closer);
        let ctad = result.get(&key).map(|value: Arc<ConfiguredTargetValue>| {
            let configured_target = value.get_configured_target().clone();
            // The target of the configured target's label, from its package
            // (ConfiguredTargetAndDataProducer.java:220,
            // `pkg.getTarget(configuredTarget.getLabel().getName())`): for an alias, the actual
            // target, not the alias rule the key names.
            let target = executor
                .get_package_manager()
                .get_target(handler.clone(), &configured_target.get_label())
                .unwrap_or_else(|e| panic!("{e:?}"));
            let configuration = get_configuration_from_graph(
                &*executor.get_walkable_graph(),
                configured_target.get_configuration_key().as_ref(),
            );
            ConfiguredTargetAndData::new(configured_target, target, configuration, Vec::new())
        });
        if result.has_error() {
            let _ = crate::skyframe_error_processor::process_analysis_errors(
                &result,
                executor.get_cycles_reporter(),
                &handler,
                /* keep_going= */ true,
                executor.tracks_state_for_incrementality(),
                &*executor.get_walkable_graph(),
                &**executor.get_bug_reporter(),
            );
        }
        self.check_fail_fast();
        ctad
    }

    /// `getExecConfiguredTarget(label)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1169 BuildViewTestCase.getExecConfiguredTarget
    pub fn get_exec_configured_target(&mut self, label: &str) -> Option<ConfiguredTarget> {
        let config = self.get_exec_configuration();
        self.get_configured_target_in(label, Some(&config))
    }

    /// `getFileConfiguredTarget(label)`: the artifact of a file target.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1149 BuildViewTestCase.getFileConfiguredTarget
    pub fn get_file_configured_target(&mut self, label: &str) -> ConfiguredTarget {
        let ct = self
            .get_configured_target(label)
            .unwrap_or_else(|| panic!("no configured target {label}"));
        assert!(
            matches!(
                ct,
                ConfiguredTarget::InputFile(_) | ConfiguredTarget::OutputFile(_)
            ),
            "ClassCastException: {label} is not a FileConfiguredTarget"
        );
        ct
    }

    /// `getArtifact(label)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1157 BuildViewTestCase.getArtifact
    pub fn get_artifact(&mut self, label: &str) -> Artifact {
        let target = self
            .get_configured_target(label)
            .unwrap_or_else(|| panic!("no configured target {label}"));
        let files = get_files_to_build(&target);
        files.get_singleton().clone()
    }

    /// `scratchConfiguredTarget(packageName, ruleName, lines...)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1233 BuildViewTestCase.scratchConfiguredTarget
    pub fn scratch_configured_target(
        &mut self,
        package_name: &str,
        rule_name: &str,
        lines: &[&str],
    ) -> Option<ConfiguredTarget> {
        self.scratch_configured_target_and_data(package_name, rule_name, lines)
            .map(|ctad| ctad.get_configured_target().clone())
    }

    /// `scratchConfiguredTargetAndData(packageName, ruleName, lines...)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1263 BuildViewTestCase.scratchConfiguredTargetAndData
    pub fn scratch_configured_target_and_data(
        &mut self,
        package_name: &str,
        rule_name: &str,
        lines: &[&str],
    ) -> Option<ConfiguredTargetAndData> {
        let rule = self.scratch_rule(package_name, rule_name, lines);
        let config = self.get_target_configuration();
        self.get_configured_target_and_data_in(
            &rule.get_label().get_canonical_form(),
            Some(&config),
        )
    }

    /// `view.hasErrors(target)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewForTesting.java:210 BuildViewForTesting.hasErrors
    pub fn has_errors(configured_target: Option<&ConfiguredTarget>) -> bool {
        configured_target.is_none()
    }

    /// Check that configuration of the target named 'ruleName' in the specified BUILD file fails
    /// with an error message containing 'expectedErrorMessage'.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1314 BuildViewTestCase.checkError
    pub fn check_error(
        &mut self,
        package_name: &str,
        rule_name: &str,
        expected_error_message: &str,
        lines: &[&str],
    ) -> Event {
        self.event_collector.clear();
        self.remove_fail_fast_handler(); // expect errors
        let target = self.scratch_configured_target(package_name, rule_name, lines);
        if target.is_some() {
            assert!(
                Self::has_errors(target.as_ref()),
                "Rule '//{package_name}:{rule_name}' did not contain an error"
            );
        }
        self.assert_contains_event(expected_error_message)
    }

    /// Check that configuration of the target named 'label' fails with an error message
    /// containing 'expectedErrorMessage'.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1362 BuildViewTestCase.checkError
    pub fn check_error_for_label(&mut self, label: &str, expected_error_message: &str) -> Event {
        self.event_collector.clear();
        self.remove_fail_fast_handler(); // expect errors
        let target = self.get_configured_target(label);
        if target.is_some() {
            assert!(
                Self::has_errors(target.as_ref()),
                "Rule '{label}' did not contain an error"
            );
        }
        self.assert_contains_event(expected_error_message)
    }

    /// Checks whether loading the given target results in the specified error message.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1380 BuildViewTestCase.checkLoadingPhaseError
    pub fn check_loading_phase_error(&mut self, target: &str, expected_error_message: &str) {
        self.remove_fail_fast_handler();
        // The error happens during the loading of the Starlark file so checkError doesn't work
        // here
        assert!(
            self.get_target(target).is_err(),
            "expected an exception loading {target}"
        );
        self.assert_contains_event(expected_error_message);
    }

    /// Check that configuration of the target named 'ruleName' in the specified BUILD file
    /// reports a warning message ending in 'expectedWarningMessage', and that no errors were
    /// reported.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1397 BuildViewTestCase.checkWarning
    pub fn check_warning(
        &mut self,
        package_name: &str,
        rule_name: &str,
        expected_warning_message: &str,
        lines: &[&str],
    ) -> Event {
        self.event_collector.clear();
        let target = self.scratch_configured_target(package_name, rule_name, lines);
        assert!(
            !Self::has_errors(target.as_ref()),
            "Rule '//{package_name}:{rule_name}' did contain an error"
        );
        self.assert_contains_event(expected_warning_message)
    }

    /// `getExecutable(label)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1892 BuildViewTestCase.getExecutable
    pub fn get_executable_of(&mut self, label: &str) -> Option<Artifact> {
        let target = self
            .get_configured_target(label)
            .unwrap_or_else(|| panic!("no configured target {label}"));
        get_executable(&target)
    }

    /// `getFilesToRun(label)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1904 BuildViewTestCase.getFilesToRun
    pub fn get_files_to_run_of(&mut self, label: &str) -> NestedSet<Artifact> {
        let target = self
            .get_configured_target(label)
            .unwrap_or_else(|| panic!("no configured target {label}"));
        get_files_to_run(&target)
    }

    /// `getKnownConfigurations(label)`: the configurations in which the label was configured.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1183 BuildViewTestCase.getKnownConfigurations
    pub fn get_known_configurations(
        &mut self,
        label: &str,
    ) -> Vec<Option<blaze_build_config::build_configuration_key::BuildConfigurationKey>> {
        let parsed = parse_label(label);
        let evaluator = self.state().executor.get_evaluator().clone();
        let mut cts = Vec::new();
        for key in evaluator.get_all_keys_for_testing() {
            if key.function_name() != ConfiguredTargetKey::FUNCTION
                || evaluator.get_existing_value(&key).is_none()
            {
                continue;
            }
            let Some(ct_key) = key.downcast::<ConfiguredTargetKey>() else {
                continue;
            };
            if ct_key.get_label() == &parsed {
                let config = ct_key.get_configuration_key().cloned();
                if !cts.contains(&config) {
                    cts.push(config);
                }
            }
        }
        cts
    }

    // -----------------------------------------------------------------------------------------
    // Actions.

    /// The actions registered by `label`'s configured target (in the target configuration).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1874 BuildViewTestCase.getActions
    pub fn get_actions(&mut self, label: &str) -> Vec<blaze_actions::ActionRef> {
        let config = self.get_target_configuration();
        let key = ConfiguredTargetKey::builder()
            .set_label(parse_label(label))
            .set_configuration(Some(config.as_ref()))
            .build();
        self.get_configured_target(label)
            .unwrap_or_else(|| panic!("no configured target {label}"));
        let value = crate::skyframe_executor::get_configured_target_value(
            &*self.state().executor.get_walkable_graph(),
            &SkyKey::new(key),
        )
        .expect("configured target value");
        value.get_actions().to_vec()
    }

    /// `getActions(label, mnemonic)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1866 BuildViewTestCase.getActions
    pub fn get_actions_with_mnemonic(
        &mut self,
        label: &str,
        mnemonic: &str,
    ) -> Vec<blaze_actions::ActionRef> {
        self.get_actions(label)
            .into_iter()
            .filter(|a| a.get_mnemonic() == mnemonic)
            .collect()
    }

    /// `getGeneratingAction(artifact)`: the action of the artifact's owner that has it as an
    /// output.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1001 BuildViewTestCase.getGeneratingAction
    pub fn get_generating_action(
        &mut self,
        artifact: &Artifact,
    ) -> Option<blaze_actions::ActionRef> {
        if artifact.is_source_artifact() {
            return None;
        }
        let blaze_actions::actions::action_lookup::ArtifactOwner::ActionLookupKey(owner) =
            artifact.get_artifact_owner()
        else {
            return None;
        };
        let Some(key) = action_lookup_sky_key(&owner) else {
            generating_action_crash(artifact, &owner)
        };
        let graph = self.state().executor.get_walkable_graph();
        let value = graph.get_value(&key)?;
        // The owner's ActionLookupValue (`actionLookupValue.getActions()`), of any kind.
        crate::execution_seam::action_lookup_value_actions(&key, &value)
            .into_iter()
            .find(|a| a.get_outputs().iter().any(|o| o == artifact))
    }

    /// `getGeneratingActionForLabel(label)`: the action generating the single file of `label`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1704 BuildViewTestCase.getGeneratingActionForLabel
    pub fn get_generating_action_for_label(
        &mut self,
        label: &str,
    ) -> Option<blaze_actions::ActionRef> {
        let artifact = self.get_artifact(label);
        self.get_generating_action(&artifact)
    }

    /// `getBinArtifact(packageRelativePath, owner)`: the derived artifact
    /// `<bin>/<owner's package>/<packageRelativePath>` owned by `owner`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1540 BuildViewTestCase.getBinArtifact
    pub fn get_bin_artifact(
        &mut self,
        package_relative_path: &str,
        owner: &ConfiguredTarget,
    ) -> Artifact {
        let root = self.get_rule_context(owner).get_bin_directory();
        // getPackageRelativeDerivedArtifact
        let root_relative_path = owner
            .get_label()
            .get_package_fragment()
            .get_relative(&PathFragment::create(package_relative_path));
        // ConfiguredTargetKey.fromConfiguredTarget(owner)
        self.get_derived_artifact(
            &root_relative_path,
            &root,
            owner.unwrap_if_merged().get_lookup_key(),
        )
    }

    /// `getBinArtifactWithNoOwner(rootRelativePath)`: a derived artifact in the target
    /// configuration's bin directory owned by `ActionsTestUtil.NULL_ARTIFACT_OWNER`. Only for
    /// tests that do no analysis, so that there is no configured target to own the artifact;
    /// tests that run the analysis phase use [`BuildViewTestCase::get_bin_artifact`].
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1527 BuildViewTestCase.getBinArtifactWithNoOwner
    pub fn get_bin_artifact_with_no_owner(&mut self, root_relative_path: &str) -> Artifact {
        let root = blaze_analysis::rule::artifact_roots::to_actions_root(
            &self
                .get_target_configuration()
                .get_bin_directory(&blaze_cmdline::repository_name::MAIN),
        );
        self.get_derived_artifact(
            &PathFragment::create(root_relative_path),
            &root,
            &blaze_actions::ActionLookupKeyRef::new(
                crate::testing::actions_test_util::NullArtifactOwner,
            ),
        )
    }

    /// `getGenfilesArtifact(packageRelativePath, owner)` for an owner given by its label: the
    /// derived artifact `<genfiles>/<owner's package>/<packageRelativePath>` owned by the key of
    /// that label in the owner's configuration.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1615 BuildViewTestCase.getGenfilesArtifact
    pub fn get_genfiles_artifact_for_label(
        &mut self,
        package_relative_path: &str,
        owner: &str,
    ) -> Artifact {
        // Java: getConfiguration(String) is getConfiguration(getConfiguredTarget(label)).
        let owner_target = self
            .get_configured_target(owner)
            .unwrap_or_else(|| panic!("NullPointerException: no configured target {owner}"));
        let config = self
            .get_configuration(&owner_target)
            .expect("NullPointerException: no configuration");
        let key = ConfiguredTargetKey::builder()
            .set_label(Label::parse_canonical_unchecked(owner))
            .set_configuration(Some(&*config))
            .build();
        self.get_genfiles_artifact_with_key(package_relative_path, key, &config)
    }

    /// `getGenfilesArtifact(packageRelativePath, owner)`: the derived artifact
    /// `<genfiles>/<owner's package>/<packageRelativePath>` owned by `owner`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1632 BuildViewTestCase.getGenfilesArtifact
    pub fn get_genfiles_artifact(
        &mut self,
        package_relative_path: &str,
        owner: &ConfiguredTarget,
    ) -> Artifact {
        // ConfiguredTargetKey.fromConfiguredTarget(owner), a cast in Java.
        let config_key = owner
            .unwrap_if_merged()
            .get_lookup_key()
            .0
            .as_any()
            .downcast_ref::<ConfiguredTargetKey>()
            .expect("ClassCastException: not a ConfiguredTargetKey")
            .clone();
        // skyframeExecutor.getConfiguration(reporter, configKey.getConfigurationKey())
        let configuration = self
            .get_configuration(owner)
            .expect("NullPointerException: no configuration");
        self.get_genfiles_artifact_with_key(package_relative_path, config_key, &configuration)
    }

    /// The private `getGenfilesArtifact(packageRelativePath, owner, config)`: the derived artifact
    /// under the main repository's genfiles directory of `config`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1671 BuildViewTestCase.getGenfilesArtifact
    fn get_genfiles_artifact_with_key(
        &mut self,
        package_relative_path: &str,
        owner: ConfiguredTargetKey,
        config: &BuildConfigurationValue,
    ) -> Artifact {
        let root = blaze_analysis::rule::artifact_roots::to_actions_root(
            &config.get_genfiles_directory(&blaze_cmdline::repository_name::MAIN),
        );
        // getPackageRelativeDerivedArtifact
        let root_relative_path = owner
            .get_label()
            .get_package_fragment()
            .get_relative_str(package_relative_path);
        self.get_derived_artifact(
            &root_relative_path,
            &root,
            &blaze_actions::ActionLookupKeyRef::new(owner),
        )
    }

    /// `getSharedArtifact(rootRelativePath, owner)`: the derived artifact at the bin-root
    /// relative path `rootRelativePath` owned by `owner`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1693 BuildViewTestCase.getSharedArtifact
    pub fn get_shared_artifact(
        &mut self,
        root_relative_path: &str,
        owner: &ConfiguredTarget,
    ) -> Artifact {
        let root = self.get_rule_context(owner).get_bin_directory();
        // ConfiguredTargetKey.fromConfiguredTarget(owner)
        self.get_derived_artifact(
            &PathFragment::create(root_relative_path),
            &root,
            owner.unwrap_if_merged().get_lookup_key(),
        )
    }

    /// `artifactByPath(artifacts, suffixes...)`: the first artifact ending with the first suffix,
    /// then the first input of its generating action ending with the next suffix, and so on until
    /// the suffixes run out.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:2289 BuildViewTestCase.artifactByPath
    pub fn artifact_by_path(
        &mut self,
        artifacts: &[Artifact],
        suffixes: &[&str],
    ) -> Option<Artifact> {
        let mut artifacts = artifacts.to_vec();
        let mut artifact = get_first_artifact_ending_with(&artifacts, suffixes[0]);
        let mut action: Option<blaze_actions::ActionRef> = None;
        for suffix in &suffixes[1..] {
            let Some(current) = artifact else {
                let names = base_artifact_names(artifacts.iter()).join(", ");
                match &action {
                    None => panic!(
                        "IllegalStateException: No suffix {} among artifacts: [{names}]",
                        suffixes[0]
                    ),
                    Some(action) => panic!(
                        "IllegalStateException: No suffix {suffix} among inputs of action {}: \
                         [{names}]",
                        action.describe()
                    ),
                }
            };
            let generating_action = self
                .get_generating_action(&current)
                .expect("NullPointerException: no generating action");
            artifacts = generating_action.get_inputs().to_list().to_vec();
            action = Some(generating_action);
            artifact = get_first_artifact_ending_with(&artifacts, suffix);
        }
        artifact
    }

    /// `getSourceArtifact(rootRelativePath, root)`: the artifact factory's source artifact (owner
    /// `ArtifactOwner.NULL_OWNER`).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1436 BuildViewTestCase.getSourceArtifact
    pub fn get_source_artifact_in_root(
        &mut self,
        root_relative_path: &PathFragment,
        root: &blaze_vfs::Root,
    ) -> Artifact {
        let services = self
            .state()
            .executor
            .get_analysis_services()
            .expect("BuildView.getArtifactFactory");
        services
            .artifact_factory
            .get_source_artifact(root_relative_path, root)
    }

    /// `getSourceArtifact(name, owner)`: the source artifact `name` under the workspace root
    /// (`Root.fromPath(rootDirectory)`) with the given owner.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1440 BuildViewTestCase.getSourceArtifact
    pub fn get_source_artifact_with_owner(
        &mut self,
        name: &str,
        owner: blaze_actions::actions::action_lookup::ArtifactOwner,
    ) -> Artifact {
        let root = blaze_vfs::Root::from_path(self.root_directory.clone());
        let services = self
            .state()
            .executor
            .get_analysis_services()
            .expect("BuildView.getArtifactFactory");
        services.artifact_factory.get_source_artifact_with_owner(
            &PathFragment::create(name),
            &root,
            owner,
        )
    }

    /// `getSourceArtifact(name)`: the source artifact `name` under the workspace root.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1445 BuildViewTestCase.getSourceArtifact
    pub fn get_source_artifact(&mut self, name: &str) -> Artifact {
        let root = blaze_vfs::Root::from_path(self.root_directory.clone());
        self.get_source_artifact_in_root(&PathFragment::create(name), &root)
    }

    /// `getDerivedArtifact(rootRelativePath, root, owner)` for a configured target's key: the
    /// output of one of the owner's actions with that path and root.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1455 BuildViewTestCase.getDerivedArtifact
    fn get_derived_artifact(
        &mut self,
        root_relative_path: &PathFragment,
        root: &blaze_actions::actions::artifact_root::ArtifactRoot,
        owner: &blaze_actions::ActionLookupKeyRef,
    ) -> Artifact {
        // getExistingValue of a key of no SkyFunction is null: the fallback below.
        let key = action_lookup_sky_key(owner);
        let graph = self.state().executor.get_walkable_graph();
        if let Some(key) = key
            && let Some(value) = graph.get_value(&key)
            && let Ok(value) = value.downcast::<ConfiguredTargetValue>()
        {
            for action in value.get_actions().iter() {
                for output in action.get_outputs().iter() {
                    if output.get_root_relative_path() == *root_relative_path
                        && output.get_root() == root
                    {
                        return output.clone();
                    }
                }
            }
        }
        // Fall back: some tests don't actually need an artifact with an owner.
        // TODO(janakr): the tests that are passing in nonsense here should be changed.
        // Java: view.getArtifactFactory().getDerivedArtifact(rootRelativePath, root, owner)
        let services = self
            .state()
            .executor
            .get_analysis_services()
            .expect("BuildView.getArtifactFactory");
        services.artifact_factory.get_derived_artifact(
            root_relative_path,
            root,
            blaze_actions::actions::action_lookup::ArtifactOwner::ActionLookupKey(owner.clone()),
        )
    }

    /// `artifactsToStrings(artifacts)`: `AnalysisTestUtil.artifactsToStrings(targetConfig,
    /// artifacts)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1424 BuildViewTestCase.artifactsToStrings
    pub fn artifacts_to_strings<'a>(
        &mut self,
        artifacts: impl IntoIterator<Item = &'a Artifact>,
    ) -> IndexSet<String> {
        let target_config = self.get_target_configuration();
        artifacts_to_strings(&target_config, artifacts)
    }

    /// `getGeneratingAction(target, outputName)`: the artifact of `filesToBuild` whose
    /// `prettyPrint()` equals `outputName` (a missing one throws `NoSuchElementException`), then
    /// its generating action (`null` when there is none).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:991 BuildViewTestCase.getGeneratingAction
    pub fn get_generating_action_for_output(
        &mut self,
        target: &ConfiguredTarget,
        output_name: &str,
    ) -> Option<blaze_actions::ActionRef> {
        let files_to_build = get_files_to_build(target);
        let artifact = find_artifact_named(output_name, &files_to_build, "filesToBuild");
        self.get_generating_action(&artifact)
    }

    /// `getGeneratingSpawnAction(artifact)`: the generating action of `artifact`, which must be
    /// a `SpawnAction` (Java's cast; `None` where Java's `getGeneratingAction` gives null).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1049 BuildViewTestCase.getGeneratingSpawnAction
    pub fn get_generating_spawn_action(&mut self, artifact: &Artifact) -> Option<SpawnActionRef> {
        self.get_generating_action(artifact)
            .map(SpawnActionRef::cast)
    }

    /// `getGeneratingSpawnAction(target, outputName)`: the spawn action generating the file to
    /// build of `target` named `output_name`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1053 BuildViewTestCase.getGeneratingSpawnAction
    pub fn get_generating_spawn_action_for_output(
        &mut self,
        target: &ConfiguredTarget,
        output_name: &str,
    ) -> Option<SpawnActionRef> {
        let files_to_build = get_files_to_build(target);
        let artifact = find_artifact_named(
            output_name,
            &files_to_build,
            &target.get_label().to_string(),
        );
        self.get_generating_spawn_action(&artifact)
    }

    // -----------------------------------------------------------------------------------------
    // update (AnalysisTestCase / BuildViewTestCase).

    /// `AnalysisTestCase.update(labels...)` with `defaultFlags()`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:470 AnalysisTestCase.update
    pub fn update(&mut self, labels: &[&str]) -> Result<&AnalysisResult, UpdateError> {
        let flags = self.default_flags();
        self.update_with(&flags, &[], labels)
    }

    /// `AnalysisTestCase.update(aspects, labels...)`.
    ///
    /// PORT: top-level aspects are not ported; a non-empty `aspects` fails loudly in
    /// `BuildView.update` (`BuildView.createTopLevelAspectKeys`) until the aspects wave lands.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:474 AnalysisTestCase.update
    pub fn update_with_aspects(
        &mut self,
        aspects: &[&str],
        labels: &[&str],
    ) -> Result<&AnalysisResult, UpdateError> {
        let flags = self.default_flags();
        self.update_with(&flags, aspects, labels)
    }

    /// `AnalysisTestCase.update(aspects, aspectsParameters, labels...)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:479 AnalysisTestCase.update
    pub fn update_with_aspects_parameters(
        &mut self,
        aspects: &[&str],
        aspects_parameters: &[(&str, &str)],
        labels: &[&str],
    ) -> Result<&AnalysisResult, UpdateError> {
        let flags = self.default_flags();
        let aspects_parameters: IndexMap<String, String> = aspects_parameters
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        self.update_with_parameters(&flags, &[], aspects, &aspects_parameters, labels)
    }

    /// `AnalysisTestCase.update(eventBus, config, explicitTargetPatterns, aspects,
    /// aspectsParameters, labels...)`.
    ///
    /// PORT: the event bus is the reporter's (none).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:364 AnalysisTestCase.update
    pub fn update_with(
        &mut self,
        config: &FlagBuilder,
        aspects: &[&str],
        labels: &[&str],
    ) -> Result<&AnalysisResult, UpdateError> {
        self.update_with_parameters(config, &[], aspects, &IndexMap::new(), labels)
    }

    /// `AnalysisTestCase.update(eventBus, config, explicitTargetPatterns, aspects,
    /// aspectsParameters, labels...)` with `explicitTargetPatterns`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:364 AnalysisTestCase.update
    pub fn update_with_explicit_target_patterns(
        &mut self,
        config: &FlagBuilder,
        explicit_target_patterns: &[&str],
        aspects: &[&str],
        aspects_parameters: &[(&str, &str)],
        labels: &[&str],
    ) -> Result<&AnalysisResult, UpdateError> {
        let aspects_parameters: IndexMap<String, String> = aspects_parameters
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let explicit: Vec<Label> = explicit_target_patterns
            .iter()
            .map(|l| Label::parse_canonical_unchecked(l))
            .collect();
        self.update_with_parameters(config, &explicit, aspects, &aspects_parameters, labels)
    }

    /// `AnalysisTestCase.update(eventBus, config, explicitTargetPatterns, aspects,
    /// aspectsParameters, labels...)` with `aspectsParameters`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:364 AnalysisTestCase.update
    fn update_with_parameters(
        &mut self,
        config: &FlagBuilder,
        explicit_target_patterns: &[Label],
        aspects: &[&str],
        aspects_parameters: &IndexMap<String, String>,
        labels: &[&str],
    ) -> Result<&AnalysisResult, UpdateError> {
        let keep_going = config.contains(Flag::KeepGoing);
        // Java: update(String...) posts to a new EventBus.
        self.event_bus.clear();
        // Java: invalidateFilesUnderPathForTesting(EVERYTHING_MODIFIED).
        self.invalidate_everything();
        self.analysis_result = None;
        self.result_graph = None;
        let result = self.update_internal(
            &labels.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            explicit_target_patterns,
            aspects,
            aspects_parameters,
            keep_going,
            LOADING_PHASE_THREADS,
            /* do_analysis= */ true,
        );
        self.check_fail_fast();
        let result = result?.expect("an analysis result (doAnalysis is true)");
        if self.kind == TestCaseKind::Analysis {
            // universeConfig = analysisResult.getConfiguration(); execConfig =
            // skyframeExecutor.getConfiguration(reporter, AnalysisTestUtil.execOptions(...)).
            // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:448 AnalysisTestCase.update
            let universe_config = result.get_configuration().clone();
            let handler = self.event_handler();
            let executor = &self.state.as_ref().expect("executor state").executor;
            let exec_options =
                exec_options(executor, universe_config.get_options(), handler.clone());
            let exec_config = executor
                .get_configuration(handler, Arc::new(exec_options), false)
                .unwrap_or_else(|e| panic!("InvalidConfigurationException: {}", e.get_message()));
            self.universe_config = Some(universe_config);
            self.universe_exec_config = Some(exec_config);
        }
        self.analysis_result = Some(result);
        self.result_graph = None;
        Ok(self.analysis_result.as_ref().expect("analysis result"))
    }

    /// `BuildViewTestCase.update(targets, aspects, keepGoing, loadingPhaseThreads, doAnalysis,
    /// eventBus)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1970 BuildViewTestCase.update
    pub fn update_targets(
        &mut self,
        targets: &[&str],
        aspects: &[&str],
        keep_going: bool,
        loading_phase_threads: usize,
    ) -> Result<&AnalysisResult, UpdateError> {
        let result = self.update_targets_do_analysis(
            targets,
            aspects,
            keep_going,
            loading_phase_threads,
            /* do_analysis= */ true,
        )?;
        Ok(result.expect("an analysis result (doAnalysis is true)"))
    }

    /// `BuildViewTestCase.update(target, loadingPhaseThreads, doAnalysis)`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1948 BuildViewTestCase.update
    pub fn update_target(
        &mut self,
        target: &str,
        loading_phase_threads: usize,
        do_analysis: bool,
    ) -> Result<Option<&AnalysisResult>, UpdateError> {
        self.update_targets_do_analysis(
            &[target],
            &[],
            // keep_going: value doesn't matter since we have only one target.
            true,
            loading_phase_threads,
            do_analysis,
        )
    }

    /// `BuildViewTestCase.update(targets, aspects, keepGoing, loadingPhaseThreads, doAnalysis,
    /// eventBus)` with its `doAnalysis` parameter.
    ///
    /// PORT: where Java returns null (`doAnalysis` false: the patterns are loaded, nothing is
    /// analyzed), this returns `Ok(None)` and leaves the fixture's last analysis result as it was.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1970 BuildViewTestCase.update
    pub fn update_targets_do_analysis(
        &mut self,
        targets: &[&str],
        aspects: &[&str],
        keep_going: bool,
        loading_phase_threads: usize,
        do_analysis: bool,
    ) -> Result<Option<&AnalysisResult>, UpdateError> {
        let result = self.update_internal(
            &targets.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            &[],
            aspects,
            &IndexMap::new(),
            keep_going,
            loading_phase_threads,
            do_analysis,
        );
        self.check_fail_fast();
        let Some(result) = result? else {
            return Ok(None);
        };
        self.analysis_result = Some(result);
        self.result_graph = None;
        Ok(Some(
            self.analysis_result.as_ref().expect("analysis result"),
        ))
    }

    fn update_internal(
        &mut self,
        targets: &[String],
        explicit_target_patterns: &[Label],
        aspects: &[&str],
        aspects_parameters: &IndexMap<String, String>,
        keep_going: bool,
        loading_phase_threads: usize,
        do_analysis: bool,
    ) -> Result<Option<AnalysisResult>, UpdateError> {
        let loading_options: LoadingOptions = if self.loading_options.is_empty() {
            Options::<LoadingOptions>::get_defaults()
        } else {
            let mut parser = OptionsParser::builder()
                .options_classes(&[LoadingOptions::class()])
                .build()
                .unwrap_or_else(|e| panic!("{}", e.get_message()));
            let args: Vec<&str> = self.loading_options.iter().map(String::as_str).collect();
            parser
                .parse(&args)
                .unwrap_or_else(|e| panic!("{}", e.get_message()));
            parser
                .get_options::<LoadingOptions>()
                .expect("LoadingOptions")
        };
        // AnalysisOptions viewOptions = optionsParser.getOptions(AnalysisOptions.class)
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:364 AnalysisTestCase.update
        let analysis_options: AnalysisOptions = self
            .parse_options()
            .get_options::<AnalysisOptions>()
            .unwrap_or_else(Options::<AnalysisOptions>::get_defaults);
        let handler = self.event_handler();
        // Java's update creates the configuration and throws its InvalidConfigurationException.
        self.try_ensure_executor()
            .map_err(UpdateError::InvalidConfiguration)?;
        let state = self.state();
        let loading_result = match state.executor.load_target_patterns_with_filters(
            handler.clone(),
            targets,
            &PathFragment::create(""),
            &loading_options,
            loading_phase_threads,
            keep_going,
            /* determine_tests= */ false,
        ) {
            Ok(v) => v,
            Err(crate::skyframe_executor::TargetPatternPhaseError::TargetParsing(e)) => {
                return Err(UpdateError::TargetParsing(e));
            }
            Err(crate::skyframe_executor::TargetPatternPhaseError::Interrupted) => {
                return Err(UpdateError::Interrupted);
            }
        };
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1995 BuildViewTestCase.update
        if !do_analysis {
            return Ok(None);
        }
        // BuildViewForTesting.update scans the graph after loading, before BuildView.update. The
        // executor and the configurations of createBuildView exist from `state()` above, so the
        // scan sees the nodes their creation evaluated (the platforms), as Java's does.
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewForTesting.java:215 BuildViewForTesting.update
        self.populate_action_lookup_key_map_and_get_diff();
        let is_analysis = self.kind == TestCaseKind::Analysis;
        let state = self.state();
        let options = BuildViewUpdateOptions {
            keep_going,
            check_for_action_conflicts: true,
            aspects: aspects.iter().map(|s| s.to_string()).collect(),
            explicit_target_patterns: explicit_target_patterns.iter().cloned().collect(),
            skip_incompatible_explicit_targets: analysis_options.skip_incompatible_explicit_targets,
            report_incompatible_targets: true,
            include_execution_phase: false,
            extra_action_top_level_only: analysis_options.extra_action_top_level_only,
            extra_action_filter: analysis_options.extra_action_filter.clone(),
            // new BuildViewForTesting(directories, ruleClassProvider, skyframeExecutor, null)
            // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:219 AnalysisTestCase.useRuleClassProvider
            coverage_artifacts: None,
        };
        // AnalysisTestCase.update passes the options of useConfiguration (`buildOptions`).
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:448 AnalysisTestCase.update
        let build_options = if is_analysis {
            state.build_options.clone()
        } else {
            state
                .target_config
                .as_ref()
                .expect("the target configuration (none in loading-only mode)")
                .get_options()
                .clone()
        };
        // Java passes AnalysisTestUtil.TOP_LEVEL_ARTIFACT_CONTEXT (output groups
        // OutputGroupInfo.DEFAULT_GROUPS) to BuildView.update as `topLevelOptions`.
        // PORT: Blaze's BuildView.update reads it from the executor (see
        // `SkyframeExecutor::set_top_level_artifact_context_for_conflict_pruning`).
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:82 AnalysisTestUtil.TOP_LEVEL_ARTIFACT_CONTEXT
        state
            .executor
            .set_top_level_artifact_context_for_conflict_pruning(
                blaze_analysis::providers::output_group_info::default_groups()
                    .into_iter()
                    .collect(),
            );
        build_view::update_with_aspects_parameters(
            &state.executor,
            &loading_result,
            &build_options,
            &options,
            aspects_parameters,
            &*crate::testing::quiescing_executors_for_testing::for_testing(),
            handler,
        )
        .map(Some)
        .map_err(UpdateError::from)
    }

    /// `AnalysisTestCase.getAnalysisResult()`.
    pub fn get_analysis_result(&self) -> &AnalysisResult {
        self.ensure_update_was_called();
        self.analysis_result.as_ref().expect("analysis result")
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:646 AnalysisTestCase.clearAnalysisResult
    pub fn clear_analysis_result(&mut self) {
        self.analysis_result = None;
        self.result_graph = None;
    }

    /// `getActionGraph().getGeneratingAction(artifact)`: `skyframeExecutor.getActionGraph(reporter)`
    /// evaluates the artifact's `ActionLookupKey` (no keep_going) and returns `null` when the
    /// evaluation has an error.
    ///
    /// PORT: the action is then found among the value's actions by output
    /// ([`Self::get_generating_action`]) rather than by `getActionIndex()`; both name the same
    /// action of the same value.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:638 AnalysisTestCase.getActionGraph
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2702 SkyframeExecutor.getGeneratingAction
    pub fn get_action_graph_generating_action(
        &mut self,
        artifact: &Artifact,
    ) -> Option<blaze_actions::ActionRef> {
        if artifact.is_source_artifact() {
            return None;
        }
        let generating_action_key = artifact.get_generating_action_key();
        let lookup_key = generating_action_key.get_action_lookup_key();
        let Some(key) = action_lookup_sky_key(lookup_key) else {
            generating_action_crash(artifact, lookup_key)
        };
        // synchronized (valueLookupLock), over the evaluation and the read (SkyframeExecutor.java:2713-2728)
        let pm = self.skyframe_executor().get_package_manager().clone();
        let _lock = pm.value_lookup_lock();
        let result = self.evaluate(&[key], /* keep_going= */ false);
        if result.has_error() {
            return None;
        }
        self.get_generating_action(artifact)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:359 AnalysisTestCase.ensureUpdateWasCalled
    pub fn ensure_update_was_called(&self) {
        blaze_util::check_state!(
            self.analysis_result.is_some(),
            "You must run update() first!"
        );
    }

    /// The evaluator of the current state (Java `skyframeExecutor.getEvaluator()`).
    pub fn get_evaluator(&mut self) -> Arc<blaze_skyframe::Evaluator> {
        self.state().executor.get_evaluator().clone()
    }

    /// Returns the sorted list of all rule classes available in builtins, following the logic of
    /// `bazel info build-language`.
    ///
    /// `include_macro_wrapped_rules`: if true, include rule classes for rules wrapped in macros.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:729 BuildViewTestCase.getBuiltinRuleClasses
    pub fn get_builtin_rule_classes(
        &mut self,
        include_macro_wrapped_rules: bool,
    ) -> Vec<Arc<blaze_packages::rule_class::RuleClass>> {
        // new SkyFunctionEnvironmentForTesting(reporter, skyframeExecutor).getValue(key):
        // skyframeExecutor.evaluateSkyKeys(reporter, [key], keepGoing=true).
        let key = blaze_sky_loading::starlark_builtins::StarlarkBuiltinsKey::key(false);
        let result = self.evaluate(&[SkyKey::new(key.clone())], /* keep_going= */ true);
        // checkNotNull(env.getValue(StarlarkBuiltinsValue.key()))
        let builtins = result.get(&key).expect("NullPointerException");
        blaze_sky_loading::rule_class_utils::get_builtin_rule_classes(
            &builtins,
            self.skyframe_executor().get_rule_class_provider(),
            include_macro_wrapped_rules,
        )
    }

    /// `actionKeyContext`: the action key context the test gives its executor (Java
    /// `.setActionKeyContext(actionKeyContext)`, BuildViewTestCase.java:333).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:223 BuildViewTestCase.actionKeyContext
    pub fn get_action_key_context(&mut self) -> Arc<blaze_actions::ActionKeyContext> {
        self.state()
            .executor
            .get_analysis_services()
            .expect("BuildView.getArtifactFactory")
            .action_key_context
            .clone()
    }

    /// `getTestAnalysisEnvironment()`: a `CachingAnalysisEnvironment` over the test's executor
    /// whose owner has no label and no configuration key.
    ///
    /// PORT: Java gives the environment a `SkyFunctionEnvironmentForTesting`, from which it asks
    /// for the main repository mapping and the workspace status when they are read; Blaze's
    /// environment takes both as values, read here from the analysis services as
    /// `RuleContextForTesting` does. Its stand-in for `getSkyframeEnv()`
    /// (`get_already_loaded_package`, the current target's package) gets no package: the owner
    /// has no label. Java passes the reporter as the event handler; here a stored handler
    /// passes every event on to the reporter, as `RuleContextForTesting` does.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:690 BuildViewTestCase.getTestAnalysisEnvironment
    pub fn get_test_analysis_environment(
        &mut self,
    ) -> Arc<blaze_analysis::rule::CachingAnalysisEnvironment> {
        // new SkyFunctionEnvironmentForTesting(reporter, skyframeExecutor).getValue(key):
        // skyframeExecutor.evaluateSkyKeys(reporter, [key], keepGoing=true).
        let key = blaze_sky_loading::starlark_builtins::StarlarkBuiltinsKey::key(false);
        let result = self.evaluate(&[SkyKey::new(key.clone())], /* keep_going= */ true);
        // checkNotNull(env.getValue(StarlarkBuiltinsValue.key()))
        let starlark_builtins_value = result.get(&key).expect("NullPointerException");
        let reporter = self.event_handler();
        let services = self
            .state()
            .executor
            .get_analysis_services()
            .expect("BuildView.getArtifactFactory")
            .clone();
        let starlark_defined_builtins: IndexMap<String, starlark::values::OwnedFrozenValue> =
            starlark_builtins_value
                .exported_to_java
                .iter()
                .map(|(name, entry)| (name.clone(), entry.value.clone()))
                .collect();
        Arc::new(blaze_analysis::rule::CachingAnalysisEnvironment::new(
            services.artifact_factory.clone(),
            services.action_key_context.clone(),
            blaze_actions::ActionLookupKeyRef::new(TestAnalysisEnvironmentOwner),
            /* extended_sanity_checks= */ false,
            /* allow_analysis_failures= */ false,
            Arc::new(blaze_events::StoredEventHandler::forwarding_to(reporter)),
            starlark_builtins_value.starlark_semantics.clone(),
            Arc::new(starlark_defined_builtins),
            services.main_repo_mapping.read().clone(),
            Some(services.get_workspace_status_artifacts().clone()),
            None,
        ))
    }

    /// Evaluates `keys` in the current evaluator (Java `SkyframeExecutorTestUtils.evaluate`).
    pub fn evaluate(&mut self, keys: &[SkyKey], keep_going: bool) -> EvaluationResult {
        let handler = self.event_handler();
        let result = self
            .state()
            .executor
            .evaluate(keys, keep_going, default_thread_count(), handler)
            .unwrap_or_else(|_| panic!("InterruptedException"));
        self.check_fail_fast();
        result
    }

    /// `AnalysisTestCase.getStarlarkProvider(ConfiguredTarget target, String providerSymbol)`:
    /// the provider defined by the .bzl file of the target's rule class.
    ///
    /// PORT: Java overloads `getStarlarkProvider`; this overload is named after its argument.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:702 AnalysisTestCase.getStarlarkProvider
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:882 BuildViewTestCase.getStarlarkProvider
    pub fn get_starlark_provider_by_symbol(
        &mut self,
        target: &ConfiguredTarget,
        provider_symbol: &str,
    ) -> Option<starlark::values::OwnedFrozenValue> {
        let rule_target = self
            .get_target(&target.get_label().to_string())
            .unwrap_or_else(|e| panic!("{e:?}"));
        let rule = rule_target
            .get_associated_rule()
            .expect("NullPointerException: getAssociatedRule")
            .clone();
        let bzl = rule
            .get_rule_class_object()
            .get_rule_definition_environment_label()
            .expect("NullPointerException: getRuleDefinitionEnvironmentLabel")
            .to_string();
        Self::get_starlark_provider(target, &bzl, provider_symbol)
    }

    /// `AnalysisTestCase.getStarlarkProvider(ProviderCollection target, String label, String
    /// providerSymbol)` for an aspect.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestCase.java:715 AnalysisTestCase.getStarlarkProvider
    pub fn get_starlark_provider_of_aspect(
        aspect: &AspectValue,
        bzl_label: &str,
        provider_symbol: &str,
    ) -> Option<starlark::values::OwnedFrozenValue> {
        let key = blaze_packages::rule_class::ProviderKey::Starlark {
            extension_label: parse_label(bzl_label),
            exported_name: provider_symbol.to_string(),
        };
        aspect.get_providers().get(&key).map(|v| v.clone())
    }

    /// `BuildViewTestCase.getAspect(label)`: the only done aspect node whose aspect name is
    /// `label`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1205 BuildViewTestCase.getAspect
    pub fn get_aspect(&mut self, label: &str) -> Arc<AspectValue> {
        let ev = self.get_evaluator();
        let values: Vec<Arc<AspectValue>> = ev
            .get_all_keys_for_testing()
            .into_iter()
            .filter(|k| {
                k.downcast::<AspectKey>()
                    .is_some_and(|a| a.get_aspect_name() == label)
            })
            .filter_map(|k| ev.get_existing_value(&k))
            .map(|v| {
                v.downcast::<AspectValue>()
                    .unwrap_or_else(|_| panic!("ClassCastException: AspectValue"))
            })
            .collect();
        assert_eq!(
            values.len(),
            1,
            "onlyElement: {} aspect values named {label}",
            values.len()
        );
        values.into_iter().next().unwrap()
    }

    /// `BuildViewTestCase.getDirectPrerequisites(target)` (Java
    /// `BuildViewForTesting.getDirectPrerequisitesForTesting`).
    ///
    /// PORT: Java re-resolves the target's dependencies with `DependencyResolver`; here they are
    /// the configured targets of the `ConfiguredTargetKey` edges of the target's node in the
    /// graph, in edge order.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:744 BuildViewTestCase.getDirectPrerequisites
    pub fn get_direct_prerequisites(&mut self, target: &ConfiguredTarget) -> Vec<ConfiguredTarget> {
        let key = SkyKey::new(
            ConfiguredTargetKey::builder()
                .set_label(target.get_label())
                .set_configuration_key(target.get_configuration_key())
                .build(),
        );
        let graph = self.skyframe_executor().get_walkable_graph();
        let mut result = Vec::new();
        for dep in graph.get_direct_deps(&key) {
            if dep.downcast::<ConfiguredTargetKey>().is_none() {
                continue;
            }
            if let Some(value) =
                crate::skyframe_executor::get_configured_target_value(&*graph, &dep)
            {
                result.push(value.get_configured_target().clone());
            }
        }
        result
    }

    /// `BuildViewTestCase.getDirectPrerequisite(target, label)`: the first direct prerequisite
    /// whose original label is `label`.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:753 BuildViewTestCase.getDirectPrerequisite
    pub fn get_direct_prerequisite(
        &mut self,
        target: &ConfiguredTarget,
        label: &str,
    ) -> Option<ConfiguredTarget> {
        let candidate_label = parse_label(label);
        self.get_direct_prerequisites(target)
            .into_iter()
            .find(|candidate| candidate.get_original_label() == candidate_label)
    }

    /// `getStarlarkProvider(target, providerSymbol)` with the provider's key (`load(bzl,
    /// symbol)` in Java: the caller builds the `StarlarkProvider.Key`).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:882 BuildViewTestCase.getStarlarkProvider
    pub fn get_starlark_provider(
        target: &ConfiguredTarget,
        bzl_label: &str,
        provider_symbol: &str,
    ) -> Option<starlark::values::OwnedFrozenValue> {
        let key = blaze_packages::rule_class::ProviderKey::Starlark {
            extension_label: parse_label(bzl_label),
            exported_name: provider_symbol.to_string(),
        };
        target.get(&key)
    }
}

/// Lets the Starlark interpreter know how to read source files (the source line printed under
/// each frame of an error's call stack), as `FoundationTestCase` does.
///
/// PORT: the reader is process-wide (Java: a static of `EvalException`); every test's files are
/// at absolute paths of the one real file system, so the readers of concurrent tests agree.
// Java: src/test/java/com/google/devtools/build/lib/testutil/FoundationTestCase.java:79 FoundationTestCase.initializeFileSystemAndDirectories
fn install_source_reader(fs: &blaze_vfs::FileSystemRef) {
    let fs = fs.clone();
    blaze_starlark::error::set_source_reader_supplier(Arc::new(move |loc| {
        let fragment = PathFragment::create(&loc.file);
        if !fragment.is_absolute() {
            // fileSystem.getPath throws for a relative path; the exception is ignored.
            return None;
        }
        let path = Path::create(fragment, &fs);
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut path.get_input_stream().ok()?, &mut bytes).ok()?;
        // FileSystemUtils.readContent(path, UTF_8).
        // PORT: decoded as Java's UTF-8 decoder does (malformed input becomes U+FFFD).
        let content = String::from_utf8_lossy(&bytes);
        // Iterables.get(Splitter.on("\n").split(content), loc.line() - 1, null).
        let line = loc.line.checked_sub(1)?;
        content.split('\n').nth(line).map(str::to_string)
    }));
}

/// `AnalysisTestUtil.execOptions(targetOptions, skyframeExecutor, handler)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:393 AnalysisTestUtil.execOptions
pub fn exec_options(
    skyframe_executor: &SkyframeExecutor,
    target_options: &Arc<BuildOptions>,
    handler: Arc<dyn ExtendedEventHandler>,
) -> BuildOptions {
    // Get Starlark flags' "scope = '<string>'" info, which can control whether the flags propagate
    // to the exec config.
    let scope_key = blaze_build_config::build_options_scope_value::BuildOptionsScopeKey::create(
        target_options.clone(),
        target_options
            .get_starlark_options()
            .keys()
            .cloned()
            .collect(),
    );
    let starlark_flag_scope_info = skyframe_executor
        .evaluate(
            &[SkyKey::new(scope_key.clone())],
            false,
            default_thread_count(),
            handler.clone(),
        )
        .unwrap_or_else(|_| panic!("InterruptedException"));
    let target_options_with_scope_info = match starlark_flag_scope_info.get(&scope_key) {
        Some(value) => value.get_resolved_build_options_with_scope_types().clone(),
        None => panic!(
            "{:?}",
            starlark_flag_scope_info.get_error(&SkyKey::new(scope_key))
        ),
    };

    // skyframeExecutor.getStarlarkExecTransition(targetOptionsWithScopeInfo, handler): the .bzl
    // named by --experimental_exec_config, loaded through BZL_LOAD on the executor's evaluator.
    let exec_transition = skyframe_executor
        .get_starlark_exec_transition(&target_options_with_scope_info, handler.clone())
        .unwrap_or_else(|e| panic!("{e:?}"))
        .expect("the Starlark exec transition");
    let host_platform = target_options
        .get::<blaze_optdefs::fragment::platform_options::PlatformOptions>()
        .map(|p| p.host_platform.0.clone());
    blaze_build_config::function_transition_util::adjust_for_exec(
        &target_options_with_scope_info,
        &exec_transition,
        host_platform.as_ref(),
        handler.as_ref(),
    )
    .unwrap_or_else(|_| panic!("InterruptedException"))
}

/// The `SkyKey` of an artifact owner's `ActionLookupKey` (Java: the `ActionLookupKey` is the
/// `SkyKey` that `getGeneratingAction` evaluates). The product's kinds map to their nodes as
/// `ArtifactFunction.getActionLookupValue` reads them (execution_seam.rs
/// `get_action_lookup_value`): a configured target, an aspect, top-level aspects, an action
/// template expansion, the workspace status (`BuildInfoKey`) and the coverage report.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2711 SkyframeExecutor.getGeneratingAction
/// `None` for a key of no SkyFunction (a test's owner, such as
/// `ActionsTestUtil.NULL_ARTIFACT_OWNER`), whose evaluation Java cannot run
/// ([`generating_action_crash`]).
fn action_lookup_sky_key(owner: &blaze_actions::ActionLookupKeyRef) -> Option<SkyKey> {
    let any = owner.0.as_any();
    if let Some(key) = any.downcast_ref::<ConfiguredTargetKey>() {
        return Some(SkyKey::new(key.clone()));
    }
    if let Some(key) = any.downcast_ref::<AspectKey>() {
        return Some(SkyKey::new(key.clone()));
    }
    if let Some(key) = any.downcast_ref::<blaze_analysis::aspect_key_creator::TopLevelAspectsKey>()
    {
        return Some(SkyKey::new(key.clone()));
    }
    if let Some(key) = any.downcast_ref::<
        blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionKey,
    >() {
        return Some(SkyKey::new(key.clone()));
    }
    match owner.function_name() {
        blaze_actions::analysis::workspace_status_action::BUILD_INFO_FUNCTION_NAME => Some(
            SkyKey::new(blaze_analysis::analysis_services::WorkspaceStatusKey),
        ),
        blaze_analysis::coverage_report_value::COVERAGE_REPORT_FUNCTION_NAME => Some(SkyKey::new(
            blaze_analysis::coverage_report_value::COVERAGE_REPORT_KEY,
        )),
        _ => None,
    }
}

/// `getActionGraph().getGeneratingAction(artifact)` for an artifact whose owner has no
/// SkyFunction: the evaluation fails its `checkNotNull` and the action graph rethrows the crash
/// as an `IllegalStateException` naming the artifact (the cause's node entry is not printed).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2743 SkyframeExecutor.getActionGraph
// Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:458 AbstractParallelEvaluator.Evaluate.run
fn generating_action_crash(artifact: &Artifact, owner: &blaze_actions::ActionLookupKeyRef) -> ! {
    panic!(
        "IllegalStateException: Error getting generating action: {}\nCaused by: \
         NullPointerException: Unable to find SkyFunction '{}' for node with key {}",
        artifact.pretty_print(),
        owner.function_name(),
        owner
    )
}

/// `Label.parseCanonical` as tests use it (a syntax error fails the test).
pub fn parse_label(label: &str) -> Label {
    Label::parse_canonical(label).unwrap_or_else(|e| panic!("LabelSyntaxException: {e:?}"))
}

/// `AnalysisResult.hasError()`.
// Java: com/google/devtools/build/lib/analysis/AnalysisResult.java:139 AnalysisResult.hasError
pub fn has_error(result: &AnalysisResult) -> bool {
    result.get_failure_detail().is_some()
}

/// `getFilesToBuild(target)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1845 BuildViewTestCase.getFilesToBuild
pub fn get_files_to_build(target: &ConfiguredTarget) -> NestedSet<Artifact> {
    target
        .get_provider::<FileProvider>()
        .expect("FileProvider")
        .get_files_to_build()
        .clone()
}

/// `getExecutable(target)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1896 BuildViewTestCase.getExecutable
pub fn get_executable(target: &ConfiguredTarget) -> Option<Artifact> {
    target
        .get_provider::<FilesToRunProvider>()
        .expect("FilesToRunProvider")
        .get_executable()
        .cloned()
}

/// `getFilesToRun(target)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1900 BuildViewTestCase.getFilesToRun
pub fn get_files_to_run(target: &ConfiguredTarget) -> NestedSet<Artifact> {
    target
        .get_provider::<FilesToRunProvider>()
        .expect("FilesToRunProvider")
        .get_files_to_run()
        .clone()
}

/// `getDefaultRunfiles(target)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1916 BuildViewTestCase.getDefaultRunfiles
pub fn get_default_runfiles(target: &ConfiguredTarget) -> Runfiles {
    target
        .get_provider::<RunfilesProvider>()
        .expect("RunfilesProvider")
        .get_default_runfiles()
        .clone()
}

/// `getDataRunfiles(target)`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1920 BuildViewTestCase.getDataRunfiles
pub fn get_data_runfiles(target: &ConfiguredTarget) -> Runfiles {
    target
        .get_provider::<RunfilesProvider>()
        .expect("RunfilesProvider")
        .get_data_runfiles()
        .clone()
}

/// `getOutputGroup(target, outputGroup)`: the group's files, empty without `OutputGroupInfo`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1879 BuildViewTestCase.getOutputGroup
pub fn get_output_group(target: &ConfiguredTarget, output_group: &str) -> NestedSet<Artifact> {
    use blaze_analysis::providers::output_group_info::OutputGroupInfo;
    match target.get(&blaze_packages::starlark_defs::builtin_providers::OUTPUT_GROUP_INFO.key()) {
        Some(info) => blaze_analysis::info::downcast_info::<OutputGroupInfo>(&info)
            .expect("ClassCastException: OutputGroupInfo")
            .get_output_group(output_group),
        None => blaze_collect::NestedSetBuilder::empty_set(blaze_collect::Order::STABLE_ORDER),
    }
}

/// `ActionsTestUtil.prettyArtifactNames`: each artifact's `prettyPrint()`.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:626 ActionsTestUtil.prettyArtifactNames
pub fn pretty_artifact_names<'a>(artifacts: impl IntoIterator<Item = &'a Artifact>) -> Vec<String> {
    artifacts.into_iter().map(|a| a.pretty_print()).collect()
}

/// `ActionsTestUtil.getFirstArtifactEndingWith(artifacts, suffix)`: the first artifact whose exec
/// path ends with `suffix`.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:791 ActionsTestUtil.getFirstArtifactEndingWith
pub fn get_first_artifact_ending_with(artifacts: &[Artifact], suffix: &str) -> Option<Artifact> {
    artifacts
        .iter()
        .find(|a| a.get_exec_path().get_path_string().ends_with(suffix))
        .cloned()
}

/// `ActionsTestUtil.baseArtifactNames`: each artifact's exec path base name.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:600 ActionsTestUtil.baseArtifactNames
pub fn base_artifact_names<'a>(artifacts: impl IntoIterator<Item = &'a Artifact>) -> Vec<String> {
    artifacts
        .into_iter()
        .map(|a| a.get_exec_path().get_base_name().to_string())
        .collect()
}

/// `ActionsTestUtil.execPaths`.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:610 ActionsTestUtil.execPaths
pub fn exec_paths<'a>(artifacts: impl IntoIterator<Item = &'a Artifact>) -> Vec<String> {
    artifacts
        .into_iter()
        .map(|a| a.get_exec_path_string().to_string())
        .collect()
}

/// `ActionsTestUtil.baseNamesOf(artifacts)`: the base names of the artifacts' exec paths joined
/// by single spaces.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:563 ActionsTestUtil.baseNamesOf
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:571 ActionsTestUtil.baseNamesOf
pub fn base_names_of<'a>(artifacts: impl IntoIterator<Item = &'a Artifact>) -> String {
    base_artifact_names(artifacts).join(" ")
}

/// `assertContainsSublist(list, sublist)`: `list` contains `sublist` as a contiguous run.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1814 BuildViewTestCase.assertContainsSublist
pub fn assert_contains_sublist(list: &[String], sublist: &[&str]) {
    assert_contains_sublist_with_message(None, list, sublist);
}

/// `assertContainsSublist(message, list, sublist)`; the failure text follows Java's format, with
/// `List.toString` for both lists.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1822 BuildViewTestCase.assertContainsSublist
pub fn assert_contains_sublist_with_message(
    message: Option<&str>,
    list: &[String],
    sublist: &[&str],
) {
    // Collections.indexOfSubList: an empty sublist is found at 0.
    let found = sublist.is_empty()
        || list
            .windows(sublist.len())
            .any(|window| window.iter().zip(sublist).all(|(a, b)| a == b));
    if !found {
        panic!(
            "{}expected: <[{}]> to contain sublist: <[{}]>",
            message.map(|m| format!("{m} ")).unwrap_or_default(),
            list.join(", "),
            sublist.join(", ")
        );
    }
}

/// `assertThat(actual).containsExactly(expected...)` (any order, same multiplicity).
pub fn assert_contains_exactly(actual: &[String], expected: &[&str]) {
    let mut a: Vec<&str> = actual.iter().map(String::as_str).collect();
    let mut e: Vec<&str> = expected.to_vec();
    a.sort();
    e.sort();
    assert_eq!(
        a, e,
        "containsExactly: actual {actual:?}, expected {expected:?}"
    );
}

/// `assertThat(actual).containsExactly(expected...).inOrder()`.
pub fn assert_contains_exactly_in_order(actual: &[String], expected: &[&str]) {
    let a: Vec<&str> = actual.iter().map(String::as_str).collect();
    assert_eq!(a, expected.to_vec());
}

/// `assertThat(actual).containsAtLeast(expected...).inOrder()`: each expected element matches a
/// distinct element of `actual`, in the same relative order; other elements may come between.
pub fn assert_contains_at_least_in_order(actual: &[String], expected: &[&str]) {
    let mut rest = actual.iter();
    for e in expected {
        assert!(
            rest.any(|a| a == e),
            "containsAtLeast(...).inOrder(): actual {actual:?}, expected {expected:?}"
        );
    }
}

/// Java `AnalysisTestCase`: the same harness, created with
/// [`BuildViewTestCase::analysis_test_case`].
pub type AnalysisTestCase = BuildViewTestCase;

#[cfg(test)]
mod tests {
    use super::*;

    /// The analysis result kept after its command reads the graph the server has now, as Java's
    /// result reads the evaluator's graph (`HarnessWalkableGraph`): after a second `update()` on
    /// the same graph, a key read through the stored result, and through a handle taken at the
    /// first update, gives the second analysis's value.
    #[test]
    fn analysis_result_graph_after_second_update_reads_the_second_graph() {
        let mut t = BuildViewTestCase::analysis_test_case();
        t.scratch
            .file("pkg/BUILD", &["filegroup(name = 'fg', srcs = ['a.txt'])"]);
        let key = {
            let result = t.update(&["//pkg:fg"]).expect("first update");
            action_lookup_sky_key(result.get_targets_to_build()[0].get_lookup_key())
                .expect("a configured target's key")
        };
        let files = |graph: &dyn WalkableGraph| -> Vec<String> {
            let value = graph.get_value(&key).expect("the target's value");
            let target = value
                .downcast::<ConfiguredTargetValue>()
                .ok()
                .expect("a configured target value")
                .get_configured_target();
            base_artifact_names(get_files_to_build(&target).to_list().iter())
        };
        // Each command builds a new evaluator over the kept nodes (`build_reusing`), so the
        // evaluator's address is no identity of the graph; a reset in between would make the
        // handle's read stop loudly (`HarnessWalkableGraph`).
        let handle = HarnessWalkableGraph::new(t.incremental.clone());
        assert_eq!(files(&handle), ["a.txt"]);

        t.scratch
            .overwrite_file("pkg/BUILD", &["filegroup(name = 'fg', srcs = ['b.txt'])"]);
        t.update(&["//pkg:fg"]).expect("second update");
        t.end_command();
        assert_eq!(
            files(t.get_analysis_result().get_walkable_graph().as_ref()),
            ["b.txt"]
        );
        assert_eq!(files(&handle), ["b.txt"]);
    }

    /// The `ConfiguredTarget` forms of `getPrerequisites` and `getRuleContextForStarlark`: a
    /// prerequisite in the exec configuration gets its rule context in that configuration, the
    /// label form the top-level one.
    #[test]
    fn rule_context_for_starlark_of_a_prerequisite_uses_its_configuration() {
        let mut t = BuildViewTestCase::new();
        t.scratch.file(
            "test/defs.bzl",
            &[r#"def _impl(ctx):
    pass

simple = rule(implementation = _impl)

with_exec_dep = rule(
    implementation = _impl,
    attrs = {"deps": attr.label_list(cfg = "exec")},
)
"#],
        );
        t.scratch.file(
            "test/BUILD",
            &[r#"load(":defs.bzl", "simple", "with_exec_dep")

with_exec_dep(name = "top", deps = [":dep"])

simple(name = "dep")
"#],
        );
        let top = t.get_configured_target("//test:top").expect("//test:top");
        let prerequisites = t.get_prerequisites(&top, "deps");
        assert_eq!(prerequisites.len(), 1);
        let dep = &prerequisites[0];
        assert_eq!(
            dep.get_label(),
            Label::parse_canonical_unchecked("//test:dep")
        );
        assert!(
            t.get_configuration(dep)
                .expect("a configuration")
                .is_exec_configuration()
        );
        let bin_dir = |ev: &mut blaze_analysis::starlark::testing::RuleContextEval<'_, '_>| {
            ev.eval(&["ruleContext.bin_dir.path"])
                .unwrap()
                .unpack_str()
                .unwrap()
                .to_owned()
        };
        let exec_bin_dir = t.with_rule_context_eval_for_target(dep, bin_dir);
        let target_bin_dir = t.with_rule_context_eval("//test:dep", bin_dir);
        assert_ne!(exec_bin_dir, target_bin_dir);
        assert!(exec_bin_dir.contains("-exec"), "{exec_bin_dir}");
    }
}

/// The owner `getTestAnalysisEnvironment` gives its environment: an `ActionLookupKey` with no
/// label, no configuration key and no function name.
///
/// PORT: Java's key is an instance of an anonymous class, equal only to itself and hashed by
/// identity; the port compares and hashes by address. Java's `functionName()` returns null and
/// its `toString` is `Object.toString`; the port's `function_name` is a `&'static str` and its
/// `Display` names the method, because neither has a null.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:698 BuildViewTestCase.getTestAnalysisEnvironment
#[derive(Debug)]
pub struct TestAnalysisEnvironmentOwner;

impl std::fmt::Display for TestAnalysisEnvironmentOwner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("getTestAnalysisEnvironment owner")
    }
}

impl blaze_actions::actions::action_lookup::ActionLookupKey for TestAnalysisEnvironmentOwner {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:701 BuildViewTestCase.getTestAnalysisEnvironment
    fn get_label(&self) -> Option<Label> {
        None
    }
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:707 BuildViewTestCase.getTestAnalysisEnvironment
    fn get_configuration_checksum(&self) -> Option<String> {
        None
    }
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:712 BuildViewTestCase.getTestAnalysisEnvironment
    fn function_name(&self) -> &'static str {
        "getTestAnalysisEnvironment owner"
    }
    fn key_equals(
        &self,
        other: &dyn blaze_actions::actions::action_lookup::ActionLookupKey,
    ) -> bool {
        std::ptr::addr_eq(
            self as *const Self,
            other as *const dyn blaze_actions::actions::action_lookup::ActionLookupKey,
        )
    }
    fn key_hash(&self) -> u64 {
        self as *const Self as usize as u64
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
