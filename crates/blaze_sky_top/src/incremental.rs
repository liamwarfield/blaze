//! The Skyframe state that outlives a command on a persistent server: the graph kept from one
//! command to the next, and the per-command `sync` that tells it what changed.
//!
//! Java keeps one `SequencedSkyframeExecutor` per workspace for the server's lifetime; its
//! functions read the command's inputs through precomputed values and cells, and
//! `SequencedSkyframeExecutor.sync` / `SkyframeExecutor.handleDiffs` invalidate what changed.
//!
//! PORT: Blaze builds a [`crate::skyframe_executor::SkyframeExecutor`] (its functions and the
//! services they capture) for every command, and more than one in a command (the dispatcher's,
//! then the command's). The graph is what is kept: when an executor is dropped its evaluator goes
//! back to the server's [`SkyframeIncrementalState`], and the next executor builds its evaluator
//! over that graph (`EvaluatorBuilder::build_reusing`). Before it does, this module ports what
//! Java does at the start of a command, and adds one Blaze-only rule, fail safe: an input that a
//! Rust function captures where Java reads a dependency, and whose change this module cannot
//! invalidate precisely, discards the graph (see [`LoadingSignature`]).
//!
//! The mode is read once per server from the server's environment variable `BLAZE_INCREMENTAL`
//! (decision D6 of docs/research/08-server-and-incrementality.md): `none` keeps nothing (each
//! command starts from an empty graph, the behaviour of decision D2); anything else, or unset,
//! keeps the graph. A process that runs one command (batch, in-process mode) never reuses it.

use std::collections::HashSet;
use std::sync::Arc;

use blaze_build_config::build_configuration_key::BuildConfigurationKey;
use blaze_build_config::build_options::BuildOptions;
use blaze_cmdline::{PackageIdentifier, RepositoryMapping};
use blaze_events::{Event, EventHandler, ExtendedEventHandler};
use blaze_optdefs::command::local_diff_awareness::LocalDiffAwarenessOptions;
use blaze_optdefs::command::package_options::PackageOptions;
use blaze_optdefs::misc::repository_options::RepositoryOptions;
use blaze_options::{OptionsClass, OptionsParser, Value};
use blaze_sky_loading::diff_awareness::{
    DiffAwarenessFactory, DiffAwarenessManager, ProcessableModifiedFileSet,
};
use blaze_sky_loading::directories::LoadingDirectories;
use blaze_sky_loading::directory_listing::DirectoryListingStateKey;
use blaze_sky_loading::file_state::FileStateKey;
use blaze_sky_loading::file_state::{
    ExternalFileAction, ExternalFilesHelper, ExternalFilesKnowledgeState, FileType,
};
use blaze_sky_loading::filesystem_value_checker::FileDirtinessChecker;
use blaze_sky_loading::filesystem_value_checker::{
    ExternalDirtinessChecker, FilesystemValueChecker, MissingDiffDirtinessChecker,
    SkyValueDirtinessChecker, UnionDirtinessChecker, create_basic_filesystem_dirtiness_checker,
};
use blaze_sky_loading::filesystem_value_checker_inferring_ancestors::{
    InferredDiff, StatFailedException, get_diff_with_inferred_ancestors,
};
use blaze_sky_loading::ignored_subdirectories::{
    IgnoredSubdirectories, IgnoredSubdirectoriesKey, IgnoredSubdirectoriesValue,
};
use blaze_sky_loading::package_lookup::PackageLookupKey;
use blaze_sky_loading::pkgcache::PathPackageLocator;
use blaze_skyframe::{
    EvaluationContext, Evaluator, EvaluatorBuilder, EventFilter, Key, SkyKey, SkyValue,
};
use blaze_starlark::StarlarkSemantics;
use blaze_util::io::timestamp_granularity_monitor::TimestampGranularityMonitor;
use blaze_util::thread_interrupt::InterruptedException;
use blaze_vfs::{ModifiedFileSet, Path, Root, RootedPath};
use indexmap::IndexSet;
use parking_lot::{Mutex, RwLock};

/// Whether the server keeps its graph between commands (`BLAZE_INCREMENTAL`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepGraphMode {
    /// `BLAZE_INCREMENTAL=none`: every command starts from an empty graph (decision D2).
    Discard,
    /// The graph is kept and invalidated as Java's `SequencedSkyframeExecutor` does.
    Keep,
}

impl KeepGraphMode {
    /// The environment variable that selects the mode.
    pub const ENV: &'static str = "BLAZE_INCREMENTAL";

    /// The mode of this process's environment (read by the server once, at start).
    pub fn from_process_environment() -> KeepGraphMode {
        match std::env::var(Self::ENV) {
            Ok(v) if v == "none" => KeepGraphMode::Discard,
            _ => KeepGraphMode::Keep,
        }
    }
}

/// The inputs of a command that Java turns into dependencies (precomputed values, cells it
/// invalidates) and that Blaze's functions capture where this module has no precise
/// invalidation. A change discards the whole graph.
///
/// PORT: Blaze-only (see the module documentation). In it:
/// - the Starlark semantics (Java: `PrecomputedValue.STARLARK_SEMANTICS`, which every loading
///   and analysis function reads; the Rust services also capture a copy);
/// - the `RepositoryOptions` that Java turns into precomputed values but Blaze does not
///   ([`REPOSITORY_OPTIONS_IN_SIGNATURE`]).
///
/// The other repository options reach the graph as precomputed values that every executor
/// injects (`BazelRepositoryModule.getPrecomputedValues`: `REGISTRIES`, `MODULE_OVERRIDES`,
/// `REPOSITORY_OVERRIDES` and the rest, with override paths already resolved against the working
/// directory), so a change invalidates their dependents as in Java. The package path is handled
/// as Java does (`SkyframeExecutor.setPackageLocator`, `onPkgLocatorChange`, in `sync`).
/// Cache locations, download sources, retries and timeouts are not in it: Java does not
/// invalidate on them either (module state of `BazelRepositoryModule`).
/// The `RepositoryOptions` of [`LoadingSignature`]: those Java turns into precomputed values
/// (`BazelRepositoryModule.getPrecomputedValues`) and Blaze reads without one (the extension
/// evaluation captures it).
const REPOSITORY_OPTIONS_IN_SIGNATURE: [&str; 1] = ["incompatible_require_repo_extension_metadata"];

#[derive(Clone, PartialEq)]
pub struct LoadingSignature {
    starlark_semantics: StarlarkSemantics,
    repository_options: Vec<(String, Option<Value>)>,
}

impl LoadingSignature {
    /// The signature of an executor's inputs.
    pub fn new(
        options: &OptionsParser,
        starlark_semantics: &StarlarkSemantics,
        _working_directory: &Path,
        _pkg_locator: &PathPackageLocator,
    ) -> LoadingSignature {
        let repository_options: Vec<(String, Option<Value>)> = options
            .get_options_dyn(RepositoryOptions::class())
            .map(|o| {
                o.as_map()
                    .into_iter()
                    .filter(|(name, _)| REPOSITORY_OPTIONS_IN_SIGNATURE.contains(&name.as_str()))
                    .collect()
            })
            .unwrap_or_default();
        LoadingSignature {
            starlark_semantics: starlark_semantics.clone(),
            repository_options,
        }
    }
}

/// Why a graph is not reused, on the server's stderr when `BLAZE_INCREMENTAL_DEBUG` is set in the
/// server's environment (Blaze-only diagnostics).
fn debug(message: &str) {
    if debug_enabled() {
        eprintln!("blaze incremental: {message}");
    }
}

fn debug_enabled() -> bool {
    static ON: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var_os("BLAZE_INCREMENTAL_DEBUG").is_some());
    *ON
}

/// `SkyframeExecutor.DEFAULT_EVENT_FILTER_WITH_ACTIONS`: store events, and do not propagate
/// events from analysis phase nodes to execution phase nodes.
///
/// Use the fact that analysis of a target must occur before execution of that target, and in a
/// separate Skyframe evaluation, to avoid propagating events from configured target nodes (and
/// more generally action lookup nodes) to action execution nodes. We take advantage of the fact
/// that if a node depends on an action lookup node and is not itself an action lookup node, then
/// it is an execution-phase node: the action lookup nodes are terminal in the analysis phase.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1150 SkyframeExecutor.DEFAULT_EVENT_FILTER_WITH_ACTIONS
pub struct DefaultEventFilterWithActions;

impl EventFilter for DefaultEventFilterWithActions {
    fn store_events(&self) -> bool {
        true
    }

    fn should_propagate(&self, dep_key: &SkyKey, primary_key: &SkyKey) -> bool {
        // Do not propagate events from analysis phase nodes to execution phase nodes.
        is_analysis_phase_action_lookup_key(primary_key)
            || !is_analysis_phase_action_lookup_key(dep_key)
            // Skymeld only.
            || primary_key.function_name()
                == <blaze_sky_exec::keys::BuildDriverKey as Key>::FUNCTION
    }
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1168 SkyframeExecutor.isAnalysisPhaseActionLookupKey
fn is_analysis_phase_action_lookup_key(key: &SkyKey) -> bool {
    // key instanceof ActionLookupKey && !(key instanceof ActionTemplateExpansionKey)
    let name = key.function_name();
    name == <blaze_analysis::configured_target_key::ConfiguredTargetKey as Key>::FUNCTION
        || name == <blaze_analysis::aspect_key_creator::AspectKey as Key>::FUNCTION
        || name == <blaze_analysis::aspect_key_creator::TopLevelAspectsKey as Key>::FUNCTION
        || name == <blaze_analysis::analysis_services::WorkspaceStatusKey as Key>::FUNCTION
        || name == <blaze_analysis::coverage_report_value::CoverageReportKey as Key>::FUNCTION
}

/// What one executor of a command hands this module (Java: the arguments of
/// `decideKeepIncrementalState` and `sync`).
#[derive(Clone)]
pub struct IncrementalCommand {
    pub state: Arc<SkyframeIncrementalState>,
    /// The command's id (`BUILD_ID`); executors of one command share it. The user can set it
    /// (`--invocation_id`, `BAZEL_INTERNAL_INVOCATION_ID`), so it never keys the sync.
    pub command_id: String,
    /// A token the server allocates for each command (one `CommandEnvironment`): the per-command
    /// sync runs once per command call, as Java's `SequencedSkyframeExecutor.sync` does, keyed on
    /// this, never on the user's id (review round 2, S1-A).
    pub command_token: u64,
    /// The command's `TimestampGranularityMonitor`.
    pub tsgm: Arc<TimestampGranularityMonitor>,
    /// `--batch` (startup).
    pub batch: bool,
    /// `--track_incremental_state`.
    pub track_incremental_state: bool,
    /// `--discard_analysis_cache`.
    pub discard_analysis_cache: bool,
    /// `--keep_state_after_build`.
    pub keep_state_after_build: bool,
}

/// What the executor computed that the sync reads.
pub struct SyncInputs<'a> {
    pub signature: LoadingSignature,
    pub pkg_locator: Arc<RwLock<PathPackageLocator>>,
    pub deleted_packages: HashSet<PackageIdentifier>,
    pub directories: LoadingDirectories,
    pub repo_contents_cache_path: Option<Path>,
    pub options: &'a OptionsParser,
    pub client_env: &'a indexmap::IndexMap<String, String>,
    pub repo_env: &'a indexmap::IndexMap<String, String>,
    pub reporter: Arc<dyn ExtendedEventHandler>,
    /// The executor executes actions (`detectModifiedOutputFiles` applies, at execution start:
    /// [`SkyframeIncrementalState::detect_modified_output_files`]).
    pub executes: bool,
    /// The executor analyzes, with these top-level options.
    pub top_level_build_options: Option<BuildOptions>,
    /// The executor's progress receiver, given the graph of each evaluator built here before
    /// the sync evaluates on it (its `--heuristically_drop_nodes` removals).
    pub progress_receiver: &'a crate::skyframe_progress_receiver::SkyframeProgressReceiver,
}

/// The graph a server keeps between executors.
struct KeptGraph {
    evaluator: Arc<Evaluator>,
    _lease: blaze_util::build_arena::Lease,
    signature: LoadingSignature,
    /// The command that gave the graph back (its token, see `IncrementalCommand`).
    command_token: u64,
    /// Whether the graph keeps its edges: the `trackIncrementalState` of the command that built
    /// it (`createEvaluator`'s `keepEdges`), kept so that the graph keeps its kind when its
    /// functions are replaced.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:229 SequencedSkyframeExecutor.createEvaluator
    keep_edges: bool,
}

/// The server's state (Java: the fields of `SequencedSkyframeExecutor` and `SkyframeExecutor`
/// that outlive a command, and of `SkyframeBuildView` for the analysis cache).
pub struct SkyframeIncrementalState {
    mode: KeepGraphMode,
    /// Java `externalFilesHelper`'s knowledge (one helper per server in Java).
    external_files_knowledge: Arc<ExternalFilesKnowledgeState>,
    /// Java `SkyframeExecutor`'s GLOBS function, made once per server (SkyframeExecutor.java:805)
    /// with its pattern cache; each executor's loading functions use it.
    globs_function: Arc<blaze_sky_loading::globs::GlobsFunction>,
    inner: Mutex<Inner>,
    /// Java `diffAwarenessManager` and `ignoredPaths` (`--watchfs`).
    diff_awareness: Mutex<DiffAwarenessSync>,
    /// `SkyframeExecutor.allowExternalRepositories`, from the workspace's builder
    /// (`WorkspaceBuilder.allowExternalRepositories`; true in Bazel, `BazelRepositoryModule`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:512 SkyframeExecutor.allowExternalRepositories
    allow_external_repositories: std::sync::atomic::AtomicBool,
    /// The server's `SyscallCache` (`WorkspaceBuilder`: a `DefaultSyscallCache`; each executor
    /// wraps it in a `SingleFileSystemSyscallCache` of the server's file system).
    // Java: com/google/devtools/build/lib/runtime/WorkspaceBuilder.java:107 WorkspaceBuilder.build
    syscall_cache: Mutex<Arc<dyn blaze_vfs::syscall_cache::SyscallCache>>,
    /// Java `SkyframeExecutor.skyfocusState` and what goes with it (see `crate::skyfocus`).
    skyfocus: Mutex<crate::skyfocus::SkyfocusServerState>,
    /// The `AbruptExitException` that `handleDiffs` threw out of the sync of this command (a stat
    /// of a file a diff names failed), taken by the executor's creation
    /// ([`SkyframeIncrementalState::take_handle_diffs_abrupt_exit`]).
    handle_diffs_abrupt_exit: Mutex<Option<blaze_util::DetailedExitCode>>,
    /// `handleDiffs` threw `InterruptedException` out of the sync of this command (a diff
    /// awareness's `getDiff`, or the evaluation that applies the pending invalidations, was
    /// interrupted), taken by the executor's creation
    /// ([`SkyframeIncrementalState::take_sync_interrupted`]).
    sync_interrupted: std::sync::atomic::AtomicBool,
    /// The `actionCountByMnemonic` of the server's `SkyframeBuildView`: cumulative over the
    /// server's commands (`ActionLookupValueProgressReceiver.reset` does not clear it, and the
    /// build view outlives `clean`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1466 ActionLookupValueProgressReceiver.actionCountByMnemonic
    action_count_by_mnemonic: Arc<Mutex<indexmap::IndexMap<String, i32>>>,
    /// The server's `SkyframeBuildView.someActionLookupValueEvaluated` and
    /// `dirtiedActionLookupKeys`: every executor's progress receiver feeds the same state (see
    /// `skyframe_progress_receiver::ActionLookupValueProgressState`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:152 SkyframeBuildView.someActionLookupValueEvaluated
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:156 SkyframeBuildView.dirtiedActionLookupKeys
    action_lookup_progress_state:
        Arc<crate::skyframe_progress_receiver::ActionLookupValueProgressState>,
    /// The executor's `incrementalBuildMonitor`: a new one at server start and at each sync,
    /// taken by `drainChangedFiles`. Every executor and progress receiver of the server holds
    /// this cell.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:448 SkyframeExecutor.incrementalBuildMonitor
    incremental_build_monitor:
        crate::skyframe_incremental_build_monitor::IncrementalBuildMonitorCell,
    /// The executor's `cpuBoundSemaphore`: replaced by each command that has `AnalysisOptions`,
    /// kept by one that has not (`getUpdatedSkyFunctionsSemaphore`). `None` is Java's null (no
    /// limit, size 0).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:473 SkyframeExecutor.cpuBoundSemaphore
    cpu_bound_semaphore: Mutex<Option<Arc<blaze_util::semaphore::Semaphore>>>,
    /// The `fragmentFactory` of the executor's `BuildConfigurationFunction`. Java registers one
    /// function instance per evaluator: the factory serves every command of the server and is
    /// replaced only when `resetEvaluator` builds the functions again (`init`).
    // Java: com/google/devtools/build/lib/skyframe/config/BuildConfigurationFunction.java:47 BuildConfigurationFunction.fragmentFactory
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:882 SkyframeExecutor.skyFunctions
    fragment_factory: Mutex<Arc<blaze_build_config::fragment::FragmentFactory>>,
}

/// See `Inner::package_locator`.
struct KeptPackageLocator {
    pkg_locator: Arc<RwLock<PathPackageLocator>>,
    deleted_packages: Arc<RwLock<HashSet<PackageIdentifier>>>,
    syscall_cache: Arc<dyn blaze_vfs::syscall_cache::SyscallCache>,
}

/// The PACKAGE_LOOKUP part of `setDeletedPackages`: the nodes of the packages that are deleted
/// in only one of `old` and `new` are deleted from `evaluator`'s graph, with their reverse
/// transitive closure.
// Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:373 SequencedSkyframeExecutor.setDeletedPackages
pub(crate) fn delete_package_lookups_of_changed(
    evaluator: &Evaluator,
    old: &HashSet<PackageIdentifier>,
    new: &HashSet<PackageIdentifier>,
) {
    let newly_deleted_or_not_deleted_packages: HashSet<PackageIdentifier> =
        old.symmetric_difference(new).cloned().collect();
    if !newly_deleted_or_not_deleted_packages.is_empty() {
        // PackageLookupValue is a HERMETIC node type, so we can't invalidate it.
        // Java: com/google/devtools/build/lib/skyframe/PackageLookupValue.java:122 PackageLookupValue.appliesToKey
        evaluator.delete(|k, _| {
            k.downcast::<PackageLookupKey>()
                .is_some_and(|k| newly_deleted_or_not_deleted_packages.contains(&k.0))
        });
    }
}

/// The diff awareness of the server's package path entries.
struct DiffAwarenessSync {
    manager: DiffAwarenessManager,
    /// `SkyframeExecutor.ignoredPaths`: the ignored subdirectories of the workspace root as the
    /// last `handleDiffs` computed them (`IgnoredSubdirectories.EMPTY` at first).
    ignored_paths: IgnoredSubdirectories,
}

struct Inner {
    // SequencedSkyframeExecutor.
    /// `trackIncrementalState`.
    track_incremental_state: bool,
    kept: Option<KeptGraph>,
    /// The command the per-command sync ran for.
    synced_command: Option<u64>,
    /// The command whose outputs were checked (`detectModifiedOutputFiles`).
    outputs_checked_command: Option<u64>,
    /// `deletedPackages`.
    deleted_packages: HashSet<PackageIdentifier>,
    /// The package locator, deleted-package set and syscall cache of the last executor, which
    /// the loading functions of the server's graph read (Java: `pkgLocator`, `deletedPackages`
    /// and `syscallCache` of the one executor, which outlive the commands).
    package_locator: Option<KeptPackageLocator>,
    /// `previousClientEnvironment`.
    previous_client_environment: IndexSet<String>,
    /// `previousRepositoryEnvironment`.
    previous_repository_environment: IndexSet<String>,
    // SkyframeExecutor.
    /// `lastAnalysisDiscarded`.
    last_analysis_discarded: bool,
    // SkyframeBuildView.
    /// `configuration != null`: an earlier command set a top-level configuration.
    has_configuration: bool,
    /// `originalConfigurationOptions`.
    original_configuration_options: Option<BuildOptions>,
    /// `skyframeAnalysisWasDiscarded`.
    skyframe_analysis_was_discarded: bool,
    /// The top-level options of the last executor that analyzed (Blaze-only: the analysis
    /// functions capture them besides reading `BASELINE_CONFIGURATION`).
    last_top_level_build_options: Option<BuildOptions>,
    /// The main repository mapping the last command computed (Blaze-only: the configured target
    /// and aspect functions read it from a cell, Java from `RepositoryMappingValue`).
    main_repo_mapping: Option<RepositoryMapping>,
    /// Blaze-only: the generation of the graph last handed to an executor. A reset or a newer
    /// hand-out makes the graphs of earlier generations stale: they are dropped when given back,
    /// so a graph is never kept with the state of another one.
    generation: u64,
    /// The command `decideKeepIncrementalState` ran for.
    decided_command: Option<u64>,
    /// The decision of `shouldDiscardAnalysisCache`, until `setConfiguration` applies it.
    should_discard_analysis_cache: Option<bool>,
    /// `evaluatorNeedsReset`: set by `decideKeepIncrementalState`, applied by the next `sync`
    /// (a command that does not sync, as `dump`, still sees the previous command's graph).
    evaluator_needs_reset: bool,
    /// `SequencedSkyframeExecutor.lastCommandKeptState`.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:140 SequencedSkyframeExecutor.lastCommandKeptState
    last_command_kept_state: bool,
    /// `SequencedSkyframeExecutor.needGcAfterResettingEvaluator`.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:141 SequencedSkyframeExecutor.needGcAfterResettingEvaluator
    need_gc_after_resetting_evaluator: bool,
    /// `SkyframeExecutor.lastExecutionSalt`.
    last_execution_salt: Option<String>,
    /// Blaze-only: the evaluator of the current generation while an executor holds it (Java's
    /// server has one evaluator; a `delete` during a command reaches the graph the command
    /// evaluates on, review round 2, S2-5).
    handed_out: Option<std::sync::Weak<Evaluator>>,
    /// `SkyframeExecutor.pkgLocator`: the package locator of the last sync.
    last_pkg_locator: Option<PathPackageLocator>,
    /// `SkyframeBuildView.largestTopLevelKeySetCheckedForConflicts` and
    /// `foundActionConflictInLatestCheck`: Java's build view keeps them for the server's
    /// lifetime (`SkyframeBuildView.reset` leaves them).
    conflict_checking_state: crate::skyframe_build_view::ConflictCheckingState,
}

impl ExecutorHandle {
    /// Sets the execution salt and deletes all action execution nodes if it has changed since
    /// the last time it was set.
    ///
    /// PORT: `lastExecutionSalt` is the server's (it describes the kept graph): it is forgotten
    /// with the graph (`resetEvaluator` and the Blaze-only discards), which then has no action
    /// execution node of an earlier salt.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2066 SkyframeExecutor.setSaltAndDeleteActionsIfChanged
    pub fn set_salt_and_delete_actions_if_changed(
        &self,
        evaluator: &Evaluator,
        execution_salt: &str,
    ) {
        let _c = blaze_util::profiler::Profiler::instance().profile(
            blaze_util::profiler::ProfilerTask::INFO,
            "setSaltAndDeleteActionsIfChanged",
        );
        let mut inner = self.command.state.inner.lock();
        if let Some(last) = &inner.last_execution_salt
            && last != execution_salt
        {
            debug("delete: execution salt changed");
            evaluator.delete(|k, _| {
                k.function_name() == <blaze_sky_exec::keys::ActionExecutionKey as Key>::FUNCTION
            });
        }
        inner.last_execution_salt = Some(execution_salt.to_string());
    }
}

/// An executor's hold on the kept graph: given back when the executor is dropped.
pub struct ExecutorHandle {
    command: IncrementalCommand,
    signature: LoadingSignature,
    analyzed: bool,
    /// The generation of the graph this executor was given; `put_back` keeps the graph only
    /// while it is the current one.
    generation: u64,
}

impl SkyframeIncrementalState {
    /// Set once, by the workspace (Java passes it to the executor's constructor).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:755 SkyframeExecutor.<init>
    pub fn set_allow_external_repositories(&self, allow_external_repositories: bool) {
        self.allow_external_repositories.store(
            allow_external_repositories,
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    /// `SkyframeExecutor.allowExternalRepositories`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1284 SkyframeExecutor.shouldStoreTransitivePackagesInLoadingAndAnalysis
    pub fn allow_external_repositories(&self) -> bool {
        self.allow_external_repositories
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// `diff_awareness_factories`: the workspace's (Java `WorkspaceBuilder.addDiffAwarenessFactory`,
    /// `BazelDiffAwarenessModule.workspaceInit`).
    pub fn new(
        mode: KeepGraphMode,
        diff_awareness_factories: Vec<Arc<dyn DiffAwarenessFactory>>,
    ) -> SkyframeIncrementalState {
        SkyframeIncrementalState {
            mode,
            allow_external_repositories: std::sync::atomic::AtomicBool::new(true),
            external_files_knowledge: Arc::default(),
            globs_function: Arc::default(),
            syscall_cache: Mutex::new(Arc::new(
                blaze_vfs::syscall_cache::DefaultSyscallCache::new(),
            )),
            skyfocus: Mutex::new(crate::skyfocus::SkyfocusServerState::default()),
            handle_diffs_abrupt_exit: Mutex::new(None),
            sync_interrupted: std::sync::atomic::AtomicBool::new(false),
            action_count_by_mnemonic: Arc::default(),
            action_lookup_progress_state: Arc::default(),
            incremental_build_monitor:
                crate::skyframe_incremental_build_monitor::new_incremental_build_monitor_cell(),
            fragment_factory: Mutex::new(Arc::default()),
            cpu_bound_semaphore: Mutex::new(Some(
                crate::skyframe_executor::default_cpu_bound_semaphore(),
            )),
            diff_awareness: Mutex::new(DiffAwarenessSync {
                manager: DiffAwarenessManager::new(diff_awareness_factories),
                ignored_paths: IgnoredSubdirectories::empty(),
            }),
            inner: Mutex::new(Inner {
                track_incremental_state: true,
                kept: None,
                synced_command: None,
                outputs_checked_command: None,
                deleted_packages: HashSet::new(),
                package_locator: None,
                previous_client_environment: IndexSet::new(),
                previous_repository_environment: IndexSet::new(),
                last_analysis_discarded: false,
                has_configuration: false,
                original_configuration_options: None,
                skyframe_analysis_was_discarded: false,
                last_top_level_build_options: None,
                main_repo_mapping: None,
                generation: 0,
                decided_command: None,
                evaluator_needs_reset: false,
                last_command_kept_state: false,
                need_gc_after_resetting_evaluator: false,
                should_discard_analysis_cache: None,
                last_execution_salt: None,
                handed_out: None,
                last_pkg_locator: None,
                conflict_checking_state: Default::default(),
            }),
        }
    }

    pub fn mode(&self) -> KeepGraphMode {
        self.mode
    }

    /// The knowledge the loading functions' `ExternalFilesHelper` notes into.
    pub fn external_files_knowledge(&self) -> Arc<ExternalFilesKnowledgeState> {
        self.external_files_knowledge.clone()
    }

    /// The server's GLOBS function (see the field).
    pub fn globs_function(&self) -> Arc<blaze_sky_loading::globs::GlobsFunction> {
        self.globs_function.clone()
    }

    /// The server's action counts by mnemonic (see the field).
    pub fn action_count_by_mnemonic(&self) -> Arc<Mutex<indexmap::IndexMap<String, i32>>> {
        self.action_count_by_mnemonic.clone()
    }

    /// The server's conflict-check inputs of `SkyframeBuildView` (see the field).
    pub fn action_lookup_progress_state(
        &self,
    ) -> Arc<crate::skyframe_progress_receiver::ActionLookupValueProgressState> {
        self.action_lookup_progress_state.clone()
    }

    /// The server's incremental build monitor (see the field).
    pub fn incremental_build_monitor(
        &self,
    ) -> crate::skyframe_incremental_build_monitor::IncrementalBuildMonitorCell {
        self.incremental_build_monitor.clone()
    }

    /// The `BuildConfigurationFunction` fragment factory of the current evaluator (see the
    /// field).
    pub fn fragment_factory(&self) -> Arc<blaze_build_config::fragment::FragmentFactory> {
        self.fragment_factory.lock().clone()
    }

    /// The server's Skyfocus state (see `crate::skyfocus`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1632 SkyframeExecutor.getSkyfocusState
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1636 SkyframeExecutor.setSkyfocusState
    pub fn skyfocus(&self) -> parking_lot::MutexGuard<'_, crate::skyfocus::SkyfocusServerState> {
        self.skyfocus.lock()
    }

    /// Takes the `AbruptExitException` that `handleDiffs` threw out of this command's sync, if
    /// any (see `handle_diffs`).
    pub fn take_handle_diffs_abrupt_exit(&self) -> Option<blaze_util::DetailedExitCode> {
        self.handle_diffs_abrupt_exit.lock().take()
    }

    /// Takes the interrupt that `handleDiffs` threw out of this command's sync, if any (see
    /// `handle_diffs_with_missing_diff_information`).
    pub fn take_sync_interrupted(&self) -> bool {
        self.sync_interrupted
            .swap(false, std::sync::atomic::Ordering::SeqCst)
    }

    /// The server's evaluator now: the kept graph, or the one an executor of this command holds
    /// (Java: `memoizingEvaluator`, which outlives the commands).
    pub fn current_evaluator(&self) -> Option<Arc<Evaluator>> {
        let inner = self.inner.lock();
        if let Some(kept) = &inner.kept {
            return Some(kept.evaluator.clone());
        }
        inner.handed_out.as_ref().and_then(|weak| weak.upgrade())
    }

    /// Records the package locator, deleted-package set and syscall cache of an executor being
    /// created over the server's graph: the loading functions it registers read them, and they
    /// stay with the graph after the command (see `Inner::package_locator`).
    pub fn note_package_locator(
        &self,
        locator: &blaze_sky_loading::package_function::SkyframePackageLocator,
    ) {
        self.inner.lock().package_locator = Some(KeptPackageLocator {
            pkg_locator: locator.pkg_locator.clone(),
            deleted_packages: locator.deleted_packages.clone(),
            syscall_cache: locator.syscall_cache.clone(),
        });
    }

    /// Sets the packages that should be treated as deleted and ignored, on the server's graph
    /// (the kept graph, or the one an executor of this command holds): the PACKAGE_LOOKUP nodes
    /// of the packages whose state changes are deleted, then the set the graph's loading
    /// functions read is replaced. The next command's sync sets it again from its
    /// `--deleted_packages`, as Java's `syncPackageLoading` does.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:373 SequencedSkyframeExecutor.setDeletedPackages
    pub fn set_deleted_packages(&self, pkgs: impl IntoIterator<Item = PackageIdentifier>) {
        let new_deleted_packages_set: HashSet<PackageIdentifier> = pkgs.into_iter().collect();
        let evaluator = self.current_evaluator();
        let old = self.inner.lock().deleted_packages.clone();
        if let Some(evaluator) = &evaluator {
            delete_package_lookups_of_changed(evaluator, &old, &new_deleted_packages_set);
        }
        let mut inner = self.inner.lock();
        if let Some(locator) = &inner.package_locator {
            *locator.deleted_packages.write() = new_deleted_packages_set.clone();
        }
        inner.deleted_packages = new_deleted_packages_set;
    }

    /// The package manager over the server's graph (the kept graph, or the one an executor of
    /// this command holds) and the last executor's package locator; `None` before the first
    /// executor or without a graph.
    /// PORT: Java's one executor holds one package manager for the server; Blaze's executors
    /// are made per command, so one is made here for the calls between commands. It has no
    /// cycles reporter (`SkyframePackageManager::set_cycles_reporter`): a cycle found through it
    /// is not reported.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2749 SkyframeExecutor.getPackageManager
    pub fn get_package_manager(
        &self,
    ) -> Option<Arc<blaze_sky_loading::package_manager::SkyframePackageManager>> {
        let evaluator = self.current_evaluator()?;
        let inner = self.inner.lock();
        let locator = inner.package_locator.as_ref()?;
        Some(Arc::new(
            blaze_sky_loading::package_manager::SkyframePackageManager::new(
                evaluator,
                blaze_sky_loading::package_function::SkyframePackageLocator {
                    pkg_locator: locator.pkg_locator.clone(),
                    deleted_packages: locator.deleted_packages.clone(),
                    syscall_cache: locator.syscall_cache.clone(),
                },
            ),
        ))
    }

    /// The server's `SyscallCache` (see the field).
    pub fn syscall_cache(&self) -> Arc<dyn blaze_vfs::syscall_cache::SyscallCache> {
        self.syscall_cache.lock().clone()
    }

    /// The workspace builder's syscall cache (`WorkspaceBuilder.setSyscallCache`, used by tests),
    /// replacing the default `DefaultSyscallCache`.
    // Java: com/google/devtools/build/lib/runtime/WorkspaceBuilder.java:188 WorkspaceBuilder.setSyscallCache
    pub fn set_syscall_cache(
        &self,
        syscall_cache: Arc<dyn blaze_vfs::syscall_cache::SyscallCache>,
    ) {
        *self.syscall_cache.lock() = syscall_cache;
    }

    /// Drops the functions (and the services and execution state they hold) of the executor that
    /// gave the kept graph back, keeping only its graph. Called when an executor starts being
    /// created, before it builds its own services (its repository setup, its action cache):
    /// two generations must not be alive at once.
    pub fn strip_kept_graph(&self) {
        let mut inner = self.inner.lock();
        let Some(kept) = inner.kept.take() else {
            return;
        };
        let keep_edges = kept.keep_edges;
        match Arc::try_unwrap(kept.evaluator) {
            Ok(evaluator) => {
                let stripped = EvaluatorBuilder::new()
                    .keep_edges(keep_edges)
                    .build_reusing(evaluator);
                inner.kept = Some(KeptGraph {
                    evaluator: Arc::new(stripped),
                    _lease: kept._lease,
                    signature: kept.signature,
                    command_token: kept.command_token,
                    keep_edges,
                });
            }
            // Something still holds the last executor's evaluator: it cannot be reused (fail
            // safe: a new graph).
            Err(_) => debug("kept evaluator still referenced when stripping: graph discarded"),
        }
    }

    /// Drops the functions of the last executor of a command that has completely ended (its
    /// executors are gone), keeping only the graph; the server calls it after `afterCommand`.
    /// Unlike [`Self::strip_kept_graph`], a graph something still references stays kept as it
    /// is (the next executor's strip decides).
    ///
    /// PORT: Blaze only. Java's SkyframeExecutor and its functions live with the server and
    /// hold the state of a command only between `beforeCommand` and `afterCommand` (the modules
    /// clear it there); a Blaze executor's functions capture that state, so dropping them ends
    /// it: the repository services, the download manager, the action cache and output service
    /// handles, the execution thread pools, and the arena lease of the `BzlLoadFunction`.
    pub fn release_command_functions(&self) {
        let mut inner = self.inner.lock();
        let Some(kept) = inner.kept.take() else {
            return;
        };
        let KeptGraph {
            evaluator,
            _lease,
            signature,
            command_token,
            keep_edges,
        } = kept;
        let evaluator = match Arc::try_unwrap(evaluator) {
            Ok(evaluator) => Arc::new(
                EvaluatorBuilder::new()
                    .keep_edges(keep_edges)
                    .build_reusing(evaluator),
            ),
            Err(shared) => {
                debug("kept evaluator still referenced after the command: functions kept");
                shared
            }
        };
        inner.kept = Some(KeptGraph {
            evaluator,
            _lease,
            signature,
            command_token,
            keep_edges,
        });
    }

    /// `memoizingEvaluator.delete(deletePredicate)` on the server's graph: the graph the current
    /// executor holds (from its next evaluation on, as Java's pending deletions; the graph keeps
    /// them when it is given back), or else the kept graph (from the next executor's first
    /// evaluation). Nothing to do when there is neither: a new graph has no nodes.
    // Java: com/google/devtools/build/skyframe/InMemoryMemoizingEvaluator.java:212 InMemoryMemoizingEvaluator.delete
    pub fn delete(&self, delete_predicate: &dyn Fn(&SkyKey) -> bool) {
        let inner = self.inner.lock();
        if let Some(evaluator) = inner.handed_out.as_ref().and_then(|w| w.upgrade()) {
            debug("delete: on the graph of the current executor");
            evaluator.delete(|k, _| delete_predicate(k));
        } else if let Some(kept) = &inner.kept {
            debug("delete: on the kept graph");
            kept.evaluator.delete(|k, _| delete_predicate(k));
        }
    }

    /// `handleAnalysisInvalidatingChange` on the server's graph (the graph the current executor
    /// holds, or else the kept graph; nothing when there is neither): the invalidated action
    /// lookup keys are forgotten and the analysis nodes deleted, as `sync` does for a discarded
    /// analysis. The configuration kept is the one of the last executor's top-level options
    /// (Java: `getSkyframeBuildView().getBuildConfiguration()`). For callers that drop the
    /// configured targets without a configuration change (Java `BuildViewTestCase.createBuildView`).
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:672 SequencedSkyframeExecutor.handleAnalysisInvalidatingChange
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1218 SkyframeExecutor.handleAnalysisInvalidatingChange
    pub fn handle_analysis_invalidating_change(&self) {
        // PORT: skipped: analysisCacheInvalidated = true: dead-at-pin (its readers feed
        // AnalysisPhaseCompleteEvent.wasAnalysisCacheDropped, skipped, buildevent.rs:81);
        // artifactFactory.clear(): the factory is made per executor (skyframe_executor.rs:794).
        self.action_lookup_progress_state
            .clear_invalidated_action_lookup_keys();
        // skyframeBuildView.clearLegacyData(): starlarkTransitionCache.clear()
        // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1419 SkyframeBuildView.clearLegacyData
        blaze_analysis::config::starlark_transition::StarlarkTransitionCache::get().clear();
        let inner = self.inner.lock();
        let current = inner.last_top_level_build_options.clone();
        let evaluator = match inner.handed_out.as_ref().and_then(|w| w.upgrade()) {
            Some(evaluator) => evaluator,
            None => match &inner.kept {
                Some(kept) => kept.evaluator.clone(),
                None => return,
            },
        };
        drop(inner);
        debug("delete: analysis invalidating change");
        evaluator
            .delete(|k, v| should_delete_on_analysis_invalidating_change(k, v, current.as_ref()));
    }

    /// `invalidateFilesUnderPathForTestingImpl` (after `clearSyscallCache`) on the server's
    /// graph (the kept graph, or the one an executor of this command holds; nothing when there
    /// is neither): the files of `modified_file_set` under `path_entry` are checked now, and the
    /// changed ones invalidated or injected; when the set says everything is modified, every
    /// file value of the graph is checked, whatever the path entry. The error is Java's
    /// `AbruptExitException` of a failed stat (`getDiff`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4486 SkyframeExecutor.invalidateFilesUnderPathForTesting
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4491 SkyframeExecutor.invalidateFilesUnderPathForTestingImpl
    pub fn invalidate_files_under_path_for_testing(
        &self,
        tsgm: &Arc<TimestampGranularityMonitor>,
        modified_file_set: &ModifiedFileSet,
        path_entry: &Root,
    ) -> Result<(), StatFailedException> {
        // clearSyscallCache()
        self.syscall_cache().clear();
        let Some(evaluator) = self.current_evaluator() else {
            return Ok(());
        };
        let (values_to_invalidate, values_to_inject): (Vec<SkyKey>, Vec<(SkyKey, SkyValue)>) =
            if modified_file_set.treat_everything_as_modified() {
                let fsvc = FilesystemValueChecker::with_syscall_cache(
                    Some(tsgm.clone()),
                    self.syscall_cache(),
                    /* num_threads= */ 200,
                );
                let diff = fsvc.get_dirty_keys(
                    &evaluator.get_done_values(),
                    &create_basic_filesystem_dirtiness_checker(),
                );
                (
                    diff.changed_keys_without_new_values().to_vec(),
                    diff.changed_keys_with_new_values()
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect(),
                )
            } else {
                // getDiff(tsgm, modifiedFileSet, pathEntry, /* fsvcThreads= */ 200)
                let diff = Self::get_diff(
                    tsgm,
                    &*self.syscall_cache(),
                    modified_file_set,
                    path_entry,
                    &evaluator,
                )?;
                (
                    diff.values_to_invalidate.into_iter().collect(),
                    diff.values_to_inject.into_iter().collect(),
                )
            };
        if debug_enabled() {
            for key in &values_to_invalidate {
                debug(&format!("testing: invalidate {key:?}"));
            }
            for (key, _) in &values_to_inject {
                debug(&format!("testing: inject {key:?}"));
            }
        }
        evaluator.invalidate(values_to_invalidate);
        for (key, value) in values_to_inject {
            evaluator.inject_dyn(key, value);
        }
        // Blaze invalidates transient errors on every build.
        evaluator.invalidate_transient_errors();
        Ok(())
    }

    /// `lastAnalysisDiscarded = true` of `discardPreExecutionCache`: the analysis values were
    /// cleared now (`SkyframeExecutor.clearAnalysisCache`), and the next command's sync deletes
    /// them (`dropConfiguredTargetsNow`, SkyframeExecutor.java:3012).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1360 SkyframeExecutor.discardPreExecutionCache
    pub fn note_pre_execution_cache_discarded(&self) {
        self.inner.lock().last_analysis_discarded = true;
    }

    /// `if (lastAnalysisDiscarded) { dropConfiguredTargetsNow(eventHandler); lastAnalysisDiscarded
    /// = false; }` of `invalidateFilesUnderPathForTesting`: the values the last build cleared are
    /// deleted from the server's graph (the graph the current executor holds, or else the kept
    /// graph) now, not at the next command's sync.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4480 SkyframeExecutor.invalidateFilesUnderPathForTesting
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:737 SequencedSkyframeExecutor.dropConfiguredTargetsNow
    pub fn drop_configured_targets_now(&self, event_handler: Arc<dyn ExtendedEventHandler>) {
        if !self.inner.lock().last_analysis_discarded {
            return;
        }
        self.handle_analysis_invalidating_change();
        // The graph handle_analysis_invalidating_change marked the deletions on.
        let evaluator = {
            let inner = self.inner.lock();
            match inner.handed_out.as_ref().and_then(|w| w.upgrade()) {
                Some(evaluator) => Some(evaluator),
                None => inner.kept.as_ref().map(|kept| kept.evaluator.clone()),
            }
        };
        if let Some(evaluator) = evaluator {
            Self::run_invalidator_ignoring_invalidations(
                &self.action_lookup_progress_state,
                &evaluator,
                event_handler,
            );
        }
        self.inner.lock().last_analysis_discarded = false;
    }

    /// The rest of `dropConfiguredTargetsNow` after `handleAnalysisInvalidatingChange`: runs the
    /// invalidator to actually delete the values (an evaluation of no keys, uninterruptible, which
    /// applies the pending deletions and invalidations) while the progress receivers of the
    /// server ignore invalidations.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:737 SequencedSkyframeExecutor.dropConfiguredTargetsNow
    fn run_invalidator_ignoring_invalidations(
        progress_state: &crate::skyframe_progress_receiver::ActionLookupValueProgressState,
        evaluator: &Evaluator,
        event_handler: Arc<dyn ExtendedEventHandler>,
    ) {
        // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:741 SequencedSkyframeExecutor.dropConfiguredTargetsNow
        progress_state.set_ignore_invalidations(true);
        let ctx = EvaluationContext {
            keep_going: false,
            parallelism: blaze_optdefs::common::local_host_capacity::available_processors().max(1)
                as usize,
            event_handler,
            ..EvaluationContext::default()
        };
        crate::skyframe_executor::call_uninterruptibly_on(evaluator, || {
            evaluator.evaluate(&[], &ctx)
        });
        // finally { progressReceiver.ignoreInvalidations = false; }
        // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:756 SequencedSkyframeExecutor.dropConfiguredTargetsNow
        progress_state.set_ignore_invalidations(false);
    }

    /// Records the evaluator built for `handle` (an `Arc` now) as the one a `delete` during the
    /// command applies to (see [`SkyframeIncrementalState::delete`]).
    pub fn attach(&self, handle: &ExecutorHandle, evaluator: &Arc<Evaluator>) {
        let mut inner = self.inner.lock();
        if handle.generation == inner.generation {
            inner.handed_out = Some(Arc::downgrade(evaluator));
        }
    }

    /// `SkyframeExecutor.notifyCommandComplete` for the graph kept between commands:
    /// `memoizingEvaluator.noteEvaluationsAtSameVersionMayBeFinished` posts the evaluation
    /// statistics of the command and resets them. The commands that report them (the build
    /// command's `SkyframeGraphStatsEvent`) took them already from their executor; for the others
    /// they are reset here, so the next command's statistics are its own.
    ///
    /// Returns the `SkyframeGraphStatsEvent` Java posts (`None` when no graph is kept: the
    /// command's executor took its statistics with its graph).
    ///
    /// PORT: `drainChangedFiles` is not called here: a command without an executor posts no
    /// `ChangedFilesMessage`. In Java only the server's first command can post one from here, from
    /// the monitor of the field initializer (SkyframeExecutor.java:448; every later monitor is made
    /// by a sync, whose command has an executor that drains it), and only tests subscribe to the
    /// message (root's ruling, 2026-12-22).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1196 SkyframeExecutor.notifyCommandComplete
    pub fn notify_command_complete(
        &self,
    ) -> Option<blaze_skyframe::evaluation_stats::SkyframeGraphStatsEvent> {
        // finally { ... clearSyscallCache(); ... }
        self.syscall_cache().clear();
        let inner = self.inner.lock();
        inner
            .kept
            .as_ref()
            .map(|kept| kept.evaluator.post_logging_stats())
    }

    /// The kept graph, for a command that reads the server's graph without evaluating on it
    /// (Java `skyframeExecutor.getEvaluator()` in `config` and `dump`). The caller drops it
    /// before the command ends (the server then strips the graph it keeps).
    pub fn kept_evaluator(&self) -> Option<Arc<Evaluator>> {
        self.inner
            .lock()
            .kept
            .as_ref()
            .map(|kept| kept.evaluator.clone())
    }

    /// The strong references to the kept graph's evaluator (`None`: no graph kept).
    ///
    /// PORT: Blaze-only check (root, 2026-11-26). Once a command has ended and its executors
    /// are gone, the kept graph must be the evaluator's only holder: anything else is an `Arc`
    /// cycle through a graph value or a function (the regressions of 2026-11-26: the package
    /// root lookup, the rewound-action synchronizer, the action executor's graph), which leaks
    /// the evaluator and makes the next executor discard the graph. The dispatcher checks it
    /// after every command ([`SkyframeIncrementalState::check_kept_graph_unshared`]).
    pub fn kept_graph_strong_count(&self) -> Option<usize> {
        self.inner
            .lock()
            .kept
            .as_ref()
            .map(|kept| Arc::strong_count(&kept.evaluator))
    }

    /// Checks [`SkyframeIncrementalState::kept_graph_strong_count`] after a command: panics in
    /// debug builds (so that a test that runs a command fails in the crate that adds a holder),
    /// logs to the server log in release builds. Returns whether the graph is unshared.
    pub fn check_kept_graph_unshared(&self, command_name: &str) -> bool {
        if debug_enabled() {
            self.debug_memory_holders(command_name);
        }
        match self.kept_graph_strong_count() {
            None | Some(1) => true,
            Some(n) => {
                let message = format!(
                    "the kept Skyframe graph is still referenced after the '{command_name}' \
                     command: {n} strong references to its evaluator, expected 1 (an Arc cycle \
                     through a graph value or a function, or a holder that outlives its command)"
                );
                if cfg!(debug_assertions) {
                    panic!("{message}");
                }
                blaze_util::server_logger::info(
                    "com.google.devtools.build.lib.skyframe.SequencedSkyframeExecutor",
                    "afterCommand",
                    &message,
                );
                false
            }
        }
    }

    /// Blaze-only diagnostics (`BLAZE_INCREMENTAL_DEBUG`): after each command, what the server
    /// holds: the kept graph's nodes by function (the ten largest), the build arena's counted
    /// slots, and the server's resident memory.
    fn debug_memory_holders(&self, command_name: &str) {
        let rss_kb = std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("VmRSS:"))
                    .and_then(|l| l.split_whitespace().nth(1).map(str::to_owned))
            })
            .unwrap_or_default();
        let mut by_function: std::collections::BTreeMap<&'static str, usize> = Default::default();
        let mut total = 0;
        if let Some(kept) = self.inner.lock().kept.as_ref() {
            for key in kept.evaluator.get_all_keys() {
                *by_function.entry(key.function_name().0).or_default() += 1;
                total += 1;
            }
        }
        let mut top: Vec<(&str, usize)> = by_function.into_iter().collect();
        top.sort_by(|a, b| b.1.cmp(&a.1));
        top.truncate(10);
        let (malloc_in_use, malloc_free) =
            blaze_util::build_arena::malloc_stats().unwrap_or_default();
        debug(&format!(
            "memory after '{command_name}': rss_kb={rss_kb} malloc_in_use_kb={} \
             malloc_free_kb={} nodes={total} top={top:?} arena={:?}",
            malloc_in_use / 1024,
            malloc_free / 1024,
            blaze_util::build_arena::slot_counts()
        ));
    }

    /// Whether a graph is kept for the next command.
    pub fn has_kept_graph(&self) -> bool {
        self.inner.lock().kept.is_some()
    }

    /// `cpuBoundSemaphore.get()`.
    pub fn cpu_bound_semaphore(&self) -> Option<Arc<blaze_util::semaphore::Semaphore>> {
        self.cpu_bound_semaphore.lock().clone()
    }

    /// `cpuBoundSemaphore.set(semaphore)`.
    pub fn set_cpu_bound_semaphore(
        &self,
        semaphore: Option<Arc<blaze_util::semaphore::Semaphore>>,
    ) {
        *self.cpu_bound_semaphore.lock() = semaphore;
    }

    /// `tracksStateForIncrementality()`: the `trackIncrementalState` that
    /// `decideKeepIncrementalState` set for the current command.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:461 SequencedSkyframeExecutor.tracksStateForIncrementality
    pub fn tracks_state_for_incrementality(&self) -> bool {
        self.inner.lock().track_incremental_state
    }

    /// Whether an executor's graph goes to the next executor (of this command and of later
    /// ones): the mode keeps graphs and the current command tracks incremental state.
    pub fn passes_graph_between_executors(&self) -> bool {
        Self::passes_graph(self, &self.inner.lock())
    }

    fn passes_graph(state: &SkyframeIncrementalState, inner: &Inner) -> bool {
        state.mode == KeepGraphMode::Keep && inner.track_incremental_state
    }

    /// Drops the kept graph (Java `resetEvaluator`: `clean`, `--nokeep_state_after_build`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1176 SkyframeExecutor.resetEvaluator
    pub fn reset_evaluator(&self) {
        // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:212 SequencedSkyframeExecutor.resetEvaluator
        self.diff_awareness.lock().manager.reset();
        let mut inner = self.inner.lock();
        inner.kept = None;
        // A graph an executor holds now is dropped when it is given back (a reset during a
        // command, as `invalidate_repo_directories`'s).
        inner.generation += 1;
        inner.handed_out = None;
        // skyframeBuildView.reset(): configuration = null, skyframeAnalysisWasDiscarded = false.
        inner.has_configuration = false;
        inner.original_configuration_options = None;
        inner.skyframe_analysis_was_discarded = false;
        inner.last_analysis_discarded = false;
        inner.last_top_level_build_options = None;
        inner.main_repo_mapping = None;
        drop(inner);
        // Java: resetEvaluator `skyfocusState = DISABLED` (and a new evaluator, which does not
        // remember its top-level evaluations).
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1184 SkyframeExecutor.resetEvaluator
        *self.skyfocus.lock() = crate::skyfocus::SkyfocusServerState::default();
        // Java: init() registers new SkyFunctions, a new BuildConfigurationFunction among them.
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1188 SkyframeExecutor.resetEvaluator
        *self.fragment_factory.lock() = Arc::default();
    }

    /// `RegistryFunction.LAST_INVALIDATION` as `BazelRepositoryModule.getPrecomputedValues`
    /// computes it: the value in the graph (`beforeCommand` reads it back), replaced by `now`
    /// once `INVALIDATION_INTERVAL` (an hour) has passed.
    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:745 BazelRepositoryModule.getPrecomputedValues
    pub fn last_registry_invalidation(&self, now: std::time::SystemTime) -> std::time::SystemTime {
        let inner = self.inner.lock();
        let last = inner.kept.as_ref().and_then(|kept| {
            kept.evaluator
                .get_existing_value(&SkyKey::new(
                    blaze_bzlmod::skyframe::precomputed::LAST_INVALIDATION.get_key(),
                ))
                .and_then(|v| {
                    v.downcast_ref::<blaze_skyframe::precomputed::PrecomputedValue>()
                        .and_then(|p| p.get().downcast_ref::<std::time::SystemTime>().copied())
                })
        });
        // lastRegistryInvalidation = Instant.EPOCH initially.
        let last = last.unwrap_or(std::time::UNIX_EPOCH);
        // RegistryFunction.INVALIDATION_INTERVAL = Duration.ofHours(1).
        if now > last + std::time::Duration::from_secs(3600) {
            now
        } else {
            last
        }
    }

    /// Builds the evaluator of an executor: over the kept graph when it may be kept, after the
    /// per-command sync; otherwise a new one. Returns the evaluator and the handle that gives it
    /// back when the executor is dropped.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:262 SequencedSkyframeExecutor.sync
    pub fn build_evaluator(
        command: &IncrementalCommand,
        builder: EvaluatorBuilder,
        inputs: SyncInputs<'_>,
    ) -> (Evaluator, ExecutorHandle) {
        let state = &command.state;
        let mut inner = state.inner.lock();
        let first_in_command = inner.synced_command != Some(command.command_token);
        if first_in_command {
            // syncPackageLoading: incrementalBuildMonitor = new SkyframeIncrementalBuildMonitor(),
            // before the sync's invalidations are recorded or applied.
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3063 SkyframeExecutor.syncPackageLoading
            *state.incremental_build_monitor.lock() = Some(
                crate::skyframe_incremental_build_monitor::SkyframeIncrementalBuildMonitor::default(
                ),
            );
            inner.synced_command = Some(command.command_token);
            if inner.decided_command != Some(command.command_token) {
                let track = command.track_incremental_state
                    && !(command.batch && command.discard_analysis_cache);
                Self::decide_keep_incremental_state(
                    state,
                    &mut inner,
                    command.command_token,
                    track,
                    command.keep_state_after_build,
                );
            }
            Self::reset_if_needed(state, &mut inner);
        }
        let analyzed = inputs.top_level_build_options.is_some();
        inner.generation += 1;
        inner.handed_out = None;
        let handle = ExecutorHandle {
            command: command.clone(),
            signature: inputs.signature.clone(),
            analyzed,
            generation: inner.generation,
        };
        // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:226 SequencedSkyframeExecutor.createEvaluator
        // (trackIncrementalState ? DEFAULT_EVENT_FILTER_WITH_ACTIONS : EventFilter.NO_STORAGE).
        // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:229 SequencedSkyframeExecutor.createEvaluator
        // (keepEdges = trackIncrementalState): a command that does not track incremental state
        // evaluates on a graph without edges.
        let builder = builder.keep_edges(inner.track_incremental_state);
        let builder = if Self::passes_graph(state, &inner) {
            builder.event_filter(Arc::new(DefaultEventFilterWithActions))
        } else {
            builder
        };

        // A command that does not track incremental state starts each executor from a new
        // graph; its last graph is kept only for the commands that do not sync (see `put_back`).
        let kept = inner
            .kept
            .take()
            .filter(|_| Self::passes_graph(state, &inner));
        if kept.is_none() {
            debug("no kept graph");
        }
        let previous = kept.and_then(|kept| {
            if kept.signature != inputs.signature {
                // PORT: Blaze-only, fail safe (see LoadingSignature).
                debug("loading signature changed: graph discarded");
                return None;
            }
            // The executors that held the evaluator are gone; nothing else may still hold it.
            let r = Arc::try_unwrap(kept.evaluator).ok();
            if r.is_none() {
                debug("kept evaluator still referenced: graph discarded");
            }
            r
        });
        let Some(previous) = previous else {
            // A new graph: nothing of an earlier command is in it.
            Self::reset_graph_bookkeeping(&mut inner);
            Self::note_new_graph(&mut inner, &inputs, command);
            if first_in_command && state.mode == KeepGraphMode::Keep {
                // Java's syncPackageLoading runs its two tasks on a new graph too; there is
                // nothing in it to invalidate (`note_new_graph` above took the locator and the
                // deleted packages).
                // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3048 SkyframeExecutor.syncPackageLoading
                drop(blaze_util::profiler::Profiler::instance().profile(
                    blaze_util::profiler::ProfilerTask::INFO,
                    "preparePackageLoading",
                ));
                // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3059 SkyframeExecutor.syncPackageLoading
                drop(blaze_util::profiler::Profiler::instance().profile(
                    blaze_util::profiler::ProfilerTask::INFO,
                    "setDeletedPackages",
                ));
                // Java's handleDiffs (SkyframeExecutor.java:3774) runs on every graph, also a new
                // one: it evaluates the ignored subdirectories (new nodes) before it takes the diff
                // awareness's view, and a first view is EVERYTHING_MODIFIED, so the missing-diff
                // check stats the nodes just made after the watches exist.
                let evaluator = builder.build();
                inputs
                    .progress_receiver
                    .set_in_memory_graph(evaluator.in_memory_graph_handle());
                // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:308 SequencedSkyframeExecutor.sync
                let start_time = blaze_util::profiler::Profiler::nano_time_maybe();
                // A new graph: Java's `isCleanBuild` is true (SkyframeExecutor.init).
                // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1131 SkyframeExecutor.init
                let (evaluator, completed) =
                    Self::handle_diffs(state, &mut inner, command, evaluator, &inputs, true);
                blaze_util::profiler::Profiler::instance().log_simple_task_start_stop(
                    start_time,
                    blaze_util::profiler::Profiler::nano_time_maybe(),
                    blaze_util::profiler::ProfilerTask::INFO,
                    "handleDiffs",
                );
                if !completed {
                    // handleDiffs threw before handleClientEnvironmentChanges and
                    // handleRepositoryEnvironmentChanges (SkyframeExecutor.java:3861-3862). Java's
                    // previous environments stay as they were (resetEvaluator, :1176-1188, does not
                    // clear them), and the new graph has no environment node: its next handleDiffs
                    // injects every variable, and what it invalidates for a variable gone since
                    // names no node (injectEnvironmentValues, :3895-3916). `note_new_graph`
                    // recorded the environments above; they are taken back, which leaves the same
                    // graph.
                    // PORT: Java's isCleanBuild stays true (:3863 is not reached); Blaze's next
                    // sync takes the kept-graph path with is_clean_build false, which only
                    // schedules the diff-check status message (:3832).
                    inner.previous_client_environment = IndexSet::new();
                    inner.previous_repository_environment = IndexSet::new();
                    drop(inner);
                    return (evaluator, handle);
                }
                drop(inner);
                Self::inject_environment_into_new_graph(&evaluator, &inputs);
                return (evaluator, handle);
            }
            drop(inner);
            let evaluator = builder.build();
            // Every new graph of the command, not only its first executor's: Java's command has
            // one graph, into which `sync` injected the environment, and a command that does not
            // track incremental state gives each executor a new graph here (the last one is what
            // `dump` sees: 51 environment nodes on both sides, review of the globbing probe,
            // 2026-12-04).
            Self::inject_environment_into_new_graph(&evaluator, &inputs);
            return (evaluator, handle);
        };

        // The sync runs on the executor's evaluator (its functions and its precomputed values
        // injected, as Java's preparePackageLoading injects them before handleDiffs evaluates);
        // a sync that cannot keep the graph falls back to a new one.
        let fallback = builder.clone();
        let evaluator = builder.build_reusing(previous);
        inputs
            .progress_receiver
            .set_in_memory_graph(evaluator.in_memory_graph_handle());
        if debug_enabled() {
            debug(&format!(
                "reusing the kept graph: {} nodes",
                evaluator.get_all_keys().len()
            ));
        }
        let evaluator = match Self::sync(
            state,
            &mut inner,
            command,
            evaluator,
            &inputs,
            first_in_command,
        ) {
            Some(evaluator) => evaluator,
            None => {
                Self::reset_graph_bookkeeping(&mut inner);
                Self::note_new_graph(&mut inner, &inputs, command);
                drop(inner);
                return (fallback.build(), handle);
            }
        };
        drop(inner);
        (evaluator, handle)
    }

    /// Java's handleDiffs ends with handleClientEnvironmentChanges and
    /// handleRepositoryEnvironmentChanges on every graph, also a new one: each variable of the
    /// client and repository environments becomes an injected node (`note_new_graph` records
    /// them as the previous environments).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3861 SkyframeExecutor.handleDiffs
    fn inject_environment_into_new_graph(evaluator: &Evaluator, inputs: &SyncInputs<'_>) {
        inject_environment_values(
            evaluator,
            |name| SkyKey::new(blaze_skyframe::precomputed::ClientEnvironmentKey::key(name)),
            inputs.client_env,
            &IndexSet::new(),
        );
        inject_environment_values(
            evaluator,
            |name| {
                SkyKey::new(
                    blaze_repo_rules::repository::repo_environment_function::RepoEnvironmentKey::key(
                        name,
                    ),
                )
            },
            inputs.repo_env,
            &IndexSet::new(),
        );
    }

    /// The analysis-cache bookkeeping that describes the graph (Java resets it with the graph in
    /// `resetEvaluator`): a new graph starts without it, whatever discarded the old one.
    fn reset_graph_bookkeeping(inner: &mut Inner) {
        inner.last_execution_salt = None;
        inner.has_configuration = false;
        inner.original_configuration_options = None;
        inner.skyframe_analysis_was_discarded = false;
        inner.last_analysis_discarded = false;
        inner.last_top_level_build_options = None;
        inner.main_repo_mapping = None;
    }

    /// Records what a new (empty) graph was built from.
    fn note_new_graph(inner: &mut Inner, inputs: &SyncInputs<'_>, _command: &IncrementalCommand) {
        inner.deleted_packages = inputs.deleted_packages.clone();
        inner.last_pkg_locator = Some(inputs.pkg_locator.read().clone());
        inner.previous_client_environment = inputs.client_env.keys().cloned().collect();
        inner.previous_repository_environment = inputs.repo_env.keys().cloned().collect();
        inner.last_analysis_discarded = false;
        inner.main_repo_mapping = None;
        // Java checks the outputs at execution start on a new graph too
        // (`ExecutionTool.prepareForExecution` always calls `detectModifiedOutputFiles`); the
        // check finds nothing there, but logs its line and its profile task.
        if inputs.top_level_build_options.is_some() {
            inner.last_top_level_build_options = inputs.top_level_build_options.clone();
        }
    }

    /// The bookkeeping part of `decideKeepIncrementalState` (the warnings are printed by
    /// blaze_runtime's `CommandEnvironment.decide_keep_incremental_state`).
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:399 SequencedSkyframeExecutor.decideKeepIncrementalState
    /// `decideKeepIncrementalState` for a command whose decision (`trackIncrementalState`) the
    /// runtime computed with its warnings (blaze_runtime `CommandEnvironment`); runs for every
    /// command, also one that builds no executor.
    // Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:896 CommandEnvironment.decideKeepIncrementalState
    pub fn decide_keep_incremental_state_for_command(
        &self,
        command_token: u64,
        track: bool,
        keep_state_after_build: bool,
    ) {
        let mut inner = self.inner.lock();
        if inner.decided_command == Some(command_token) {
            return;
        }
        Self::decide_keep_incremental_state(
            self,
            &mut inner,
            command_token,
            track,
            keep_state_after_build,
        );
    }

    fn decide_keep_incremental_state(
        state: &SkyframeIncrementalState,
        inner: &mut Inner,
        command_token: u64,
        track: bool,
        keep_state_after_build: bool,
    ) {
        inner.decided_command = Some(command_token);
        let old_value_of_track_incremental_state = inner.track_incremental_state;
        // First check if the incrementality state should be kept around during the build
        // (`!explicitlyRequestedNoIncrementalData && !implicitlyRequestedNoIncrementalData`,
        // computed by the caller).
        inner.track_incremental_state = track;
        // Now check if it is necessary to wipe the previous state. We do this if either the
        // previous or current command requires the build to have been isolated.
        if old_value_of_track_incremental_state != inner.track_incremental_state
            || !inner.track_incremental_state
        {
            inner.evaluator_needs_reset = true;
        }
        // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:454 SequencedSkyframeExecutor.decideKeepIncrementalState
        if inner.evaluator_needs_reset && inner.last_command_kept_state {
            inner.need_gc_after_resetting_evaluator = true;
        }
        inner.last_command_kept_state = keep_state_after_build;
        let _ = state;
    }

    /// `SequencedSkyframeExecutor.sync`: `if (evaluatorNeedsReset) { resetEvaluator();
    /// evaluatorNeedsReset = false; }`.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:274 SequencedSkyframeExecutor.sync
    fn reset_if_needed(state: &SkyframeIncrementalState, inner: &mut Inner) {
        if !inner.evaluator_needs_reset {
            return;
        }
        inner.evaluator_needs_reset = false;
        debug("sync: evaluatorNeedsReset: graph reset");
        state.diff_awareness.lock().manager.reset();
        inner.kept = None;
        inner.generation += 1;
        inner.handed_out = None;
        inner.has_configuration = false;
        inner.original_configuration_options = None;
        inner.skyframe_analysis_was_discarded = false;
        inner.last_analysis_discarded = false;
        inner.last_top_level_build_options = None;
        inner.main_repo_mapping = None;
        // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:279 SequencedSkyframeExecutor.sync
        if inner.need_gc_after_resetting_evaluator {
            // Collect weakly reachable objects to avoid resurrection. See b/291641466.
            // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:284 SequencedSkyframeExecutor.sync
            blaze_util::system_gc::system_gc();
            // PooledInterner.shrinkAll(): memory only, no port.
            inner.need_gc_after_resetting_evaluator = false;
        }
    }

    /// `invalidate(SkyFunctionName.functionIsIn(PACKAGE_LOCATOR_DEPENDENT_VALUES))`: the value
    /// types whose builders have direct access to the package locator, rather than accessing it
    /// via an explicit Skyframe dependency.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:366 SequencedSkyframeExecutor.invalidate
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1783 SkyframeExecutor.onPkgLocatorChange
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:352 SequencedSkyframeExecutor.PACKAGE_LOCATOR_DEPENDENT_VALUES
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:362 SequencedSkyframeExecutor.onPkgLocatorChange
    fn on_pkg_locator_change(evaluator: &Evaluator) {
        use blaze_sky_loading::sky_functions;
        let dependent = [
            sky_functions::FILE_STATE,
            sky_functions::FILE,
            sky_functions::DIRECTORY_LISTING_STATE,
            blaze_sky_loading::prepare_deps::PREPARE_DEPS_OF_PATTERN,
            sky_functions::TARGET_PATTERN,
            crate::target_pattern_phase::TARGET_PATTERN_PHASE,
        ];
        let keys: Vec<SkyKey> = evaluator
            .get_all_keys()
            .into_iter()
            .filter(|k| dependent.contains(&k.function_name()))
            .collect();
        evaluator.invalidate(keys);
    }

    /// What Java does to the kept graph before an evaluation of this command.
    fn sync(
        state: &SkyframeIncrementalState,
        inner: &mut Inner,
        command: &IncrementalCommand,
        evaluator: Evaluator,
        inputs: &SyncInputs<'_>,
        first_in_command: bool,
    ) -> Option<Evaluator> {
        if first_in_command {
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3048 SkyframeExecutor.syncPackageLoading
            let prepare_package_loading = blaze_util::profiler::Profiler::instance().profile(
                blaze_util::profiler::ProfilerTask::INFO,
                "preparePackageLoading",
            );
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1733 SkyframeExecutor.preparePackageLoading
            evaluator.emitted_event_state().clear();

            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1759 SkyframeExecutor.setPackageLocator
            let pkg_locator = inputs.pkg_locator.read().clone();
            let old_locator = inner.last_pkg_locator.replace(pkg_locator.clone());
            if old_locator.is_some_and(|old| old != pkg_locator) {
                // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:362 SequencedSkyframeExecutor.onPkgLocatorChange
                debug("invalidate: package locator changed");
                Self::on_pkg_locator_change(&evaluator);
            }

            drop(prepare_package_loading);
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3059 SkyframeExecutor.syncPackageLoading
            let set_deleted_packages = blaze_util::profiler::Profiler::instance().profile(
                blaze_util::profiler::ProfilerTask::INFO,
                "setDeletedPackages",
            );
            // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:373 SequencedSkyframeExecutor.setDeletedPackages
            let newly_deleted_or_not_deleted_packages: HashSet<PackageIdentifier> = inner
                .deleted_packages
                .symmetric_difference(&inputs.deleted_packages)
                .cloned()
                .collect();
            if !newly_deleted_or_not_deleted_packages.is_empty() {
                // PackageLookupValue is a HERMETIC node type, so we can't invalidate it.
                debug("delete: deleted packages changed");
                evaluator.delete(|k, _| {
                    k.downcast::<PackageLookupKey>()
                        .is_some_and(|k| newly_deleted_or_not_deleted_packages.contains(&k.0))
                });
            }
            inner.deleted_packages = inputs.deleted_packages.clone();
            drop(set_deleted_packages);

            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3064 SkyframeExecutor.syncPackageLoading
            evaluator.invalidate_transient_errors();

            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3012 SkyframeExecutor.sync
            if inner.last_analysis_discarded {
                // dropConfiguredTargetsNow(eventHandler): handleAnalysisInvalidatingChange.
                // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1221 SkyframeExecutor.handleAnalysisInvalidatingChange
                state
                    .action_lookup_progress_state
                    .clear_invalidated_action_lookup_keys();
                let current = inner.last_top_level_build_options.clone();
                debug("delete: last analysis discarded");
                evaluator.delete(|k, v| {
                    should_delete_on_analysis_invalidating_change(k, v, current.as_ref())
                });
                Self::run_invalidator_ignoring_invalidations(
                    &state.action_lookup_progress_state,
                    &evaluator,
                    inputs.reporter.clone(),
                );
                inner.last_analysis_discarded = false;
            }

            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3774 SkyframeExecutor.handleDiffs
            // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:308 SequencedSkyframeExecutor.sync
            let start_time = blaze_util::profiler::Profiler::nano_time_maybe();
            // The kept graph went through a handleDiffs before: `isCleanBuild` is false.
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3863 SkyframeExecutor.handleDiffs
            let (evaluator, completed) =
                Self::handle_diffs(state, inner, command, evaluator, inputs, false);
            blaze_util::profiler::Profiler::instance().log_simple_task_start_stop(
                start_time,
                blaze_util::profiler::Profiler::nano_time_maybe(),
                blaze_util::profiler::ProfilerTask::INFO,
                "handleDiffs",
            );
            if !completed {
                // handleDiffs threw (a Skyfocus refusal, a failed stat, an interrupt): Java leaves
                // it before SkyframeExecutor.java:3861-3863, and with it
                // SequencedSkyframeExecutor.sync (SequencedSkyframeExecutor.java:306). The creation
                // takes the reason and gives the graph back.
                return Some(evaluator);
            }

            // handleClientEnvironmentChanges, handleRepositoryEnvironmentChanges.
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3874 SkyframeExecutor.handleClientEnvironmentChanges
            inner.previous_client_environment = inject_environment_values(
                &evaluator,
                |name| SkyKey::new(blaze_skyframe::precomputed::ClientEnvironmentKey::key(name)),
                inputs.client_env,
                &inner.previous_client_environment,
            );
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3884 SkyframeExecutor.handleRepositoryEnvironmentChanges
            inner.previous_repository_environment = inject_environment_values(
                &evaluator,
                |name| {
                    SkyKey::new(
                        blaze_repo_rules::repository::repo_environment_function::RepoEnvironmentKey::key(
                            name,
                        ),
                    )
                },
                inputs.repo_env,
                &inner.previous_repository_environment,
            );
            return Self::sync_executor(inner, evaluator, inputs);
        }
        Self::sync_executor(inner, evaluator, inputs)
    }

    /// The checks every executor makes over the kept graph (also the second one of a command).
    /// The outputs are checked where execution starts
    /// ([`SkyframeIncrementalState::detect_modified_output_files`]).
    fn sync_executor(
        inner: &mut Inner,
        evaluator: Evaluator,
        inputs: &SyncInputs<'_>,
    ) -> Option<Evaluator> {
        // The top-level options need nothing here: the functions that read the baseline depend
        // on BASELINE_CONFIGURATION, which every executor injects (Java's setBaselineConfiguration),
        // and the analysis-cache decision is `set_configuration`'s.
        if inputs.top_level_build_options.is_some() {
            inner.last_top_level_build_options = inputs.top_level_build_options.clone();
        }
        Some(evaluator)
    }

    /// Invalidates the actions whose outputs were modified outside the build, once per command,
    /// where execution starts (Java: `ExecutionTool.prepareForExecution` calls it, after
    /// `startBuildAndDetermineModifiedOutputFiles`); not at all for a build that never executes
    /// (`--nobuild`, a loading or analysis failure). Nothing to check in a graph made new for
    /// this command.
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:305 ExecutionTool.prepareForExecution
    pub fn detect_modified_output_files(
        &self,
        evaluator: &Evaluator,
        command: &IncrementalCommand,
        options: &OptionsParser,
        modified_output_files: &ModifiedFileSet,
        output_checker: Option<&dyn blaze_exec::actions::action_cache_checker::OutputChecker>,
        output_service: Option<
            &Arc<dyn blaze_exec::exec::module_output_service::ModuleOutputService>,
        >,
        syscall_cache: Arc<dyn blaze_vfs::syscall_cache::SyscallCache>,
    ) {
        {
            let mut inner = self.inner.lock();
            if inner.outputs_checked_command == Some(command.command_token) {
                return;
            }
            inner.outputs_checked_command = Some(command.command_token);
        }
        Self::detect_modified_output_files_in(
            evaluator,
            command,
            options,
            modified_output_files,
            output_checker,
            output_service,
            syscall_cache,
        );
    }

    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:481 SequencedSkyframeExecutor.detectModifiedOutputFiles
    fn detect_modified_output_files_in(
        evaluator: &Evaluator,
        command: &IncrementalCommand,
        options: &OptionsParser,
        modified_output_files: &ModifiedFileSet,
        output_checker: Option<&dyn blaze_exec::actions::action_cache_checker::OutputChecker>,
        output_service: Option<
            &Arc<dyn blaze_exec::exec::module_output_service::ModuleOutputService>,
        >,
        syscall_cache: Arc<dyn blaze_vfs::syscall_cache::SyscallCache>,
    ) {
        // The end of ExecutionTool.startBuildAndDetermineModifiedOutputFiles: what the output
        // service's startBuild returned, or NOTHING_MODIFIED without
        // --experimental_check_output_files unless it is to be treated as deleted ("Do not skip
        // output invalidation if the output tree is empty: this can happen after it's cleaned or
        // corrupted").
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:507 ExecutionTool.startBuildAndDetermineModifiedOutputFiles
        let check_output_files = options
            .get_options::<PackageOptions>()
            .is_none_or(|o| o.check_output_files);
        let modified_output_files =
            if !check_output_files && !modified_output_files.treat_everything_as_deleted() {
                ModifiedFileSet::nothing_modified()
            } else {
                modified_output_files.clone()
            };
        // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:487 SequencedSkyframeExecutor.detectModifiedOutputFiles
        let start_time = blaze_util::profiler::Profiler::nano_time_maybe();
        struct Receiver;
        impl blaze_sky_exec::output_checker::ModifiedOutputsReceiver for Receiver {
            // PORT: Java counts the files for its metrics (modifiedFiles, outputDirtyFiles);
            // not ported (logging and ExecutionFinishedEvent metrics).
            fn report_modified_output_file(
                &self,
                _maybe_modified_time: i64,
                _artifact: &blaze_actions::Artifact,
            ) {
                MODIFIED_FILES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
        // Java: `getValues()`, which holds a node without a value (an action that failed) with
        // a null value; the checker dirties its key.
        let dirty = blaze_sky_exec::output_checker::get_dirty_action_values_with_output_service(
            &evaluator.get_values_or_null(),
            output_service,
            syscall_cache,
            &modified_output_files,
            output_checker.unwrap_or(&blaze_exec::actions::action_cache_checker::TrustLocalOnly),
            &Receiver,
            Some(&command.tsgm),
            fsvc_threads(options),
        );
        evaluator.invalidate(dirty);
        // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:512 SequencedSkyframeExecutor.detectModifiedOutputFiles
        blaze_util::server_logger::info(
            "com.google.devtools.build.lib.skyframe.SequencedSkyframeExecutor",
            "detectModifiedOutputFiles",
            &format!(
                "Found {} modified files from last build",
                MODIFIED_FILES.load(std::sync::atomic::Ordering::SeqCst)
            ),
        );
        // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:515 SequencedSkyframeExecutor.detectModifiedOutputFiles
        blaze_util::profiler::Profiler::instance().log_simple_task_start_stop(
            start_time,
            blaze_util::profiler::Profiler::nano_time_maybe(),
            blaze_util::profiler::ProfilerTask::INFO,
            "detectModifiedOutputFiles",
        );
    }

    /// `handleDiffs`: the diff awareness of each package path entry (`--watchfs`: the files it
    /// names are checked; without it every entry is without diff information and checked
    /// whole), then the external and output files. Returns the evaluator and whether
    /// `handleDiffs` returned normally: false when it threw (a Skyfocus refusal, a failed stat, an
    /// interrupt), whose reason the executor's creation takes from the incremental state.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3774 SkyframeExecutor.handleDiffs
    fn handle_diffs(
        state: &SkyframeIncrementalState,
        _inner: &mut Inner,
        command: &IncrementalCommand,
        evaluator: Evaluator,
        inputs: &SyncInputs<'_>,
        is_clean_build: bool,
    ) -> (Evaluator, bool) {
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3778 SkyframeExecutor.handleDiffs
        MODIFIED_FILES.store(0, std::sync::atomic::Ordering::SeqCst);
        let ctx = EvaluationContext {
            keep_going: false,
            parallelism: crate::skyframe_executor::default_thread_count(),
            event_handler: inputs.reporter.clone(),
            ..EvaluationContext::default()
        };
        let mut diff_awareness = state.diff_awareness.lock();
        let diffs = match Self::get_diffs(state, &mut diff_awareness, &evaluator, &ctx, inputs) {
            Ok(diffs) => diffs,
            Err(InterruptedException) => {
                // diffAwarenessManager.getDiff's InterruptedException (SkyframeExecutor.java:3807)
                // leaves handleDiffs before any diff is applied or marked processed.
                state
                    .sync_interrupted
                    .store(true, std::sync::atomic::Ordering::SeqCst);
                return (evaluator, false);
            }
        };
        let mut modified_files_by_path_entry = Vec::new();
        let mut path_entries_without_diff_information = Vec::new();
        for (path_entry, modified_file_set) in diffs {
            if modified_file_set
                .get_modified_file_set()
                .treat_everything_as_modified()
            {
                path_entries_without_diff_information.push((path_entry, modified_file_set));
            } else {
                modified_files_by_path_entry.push((path_entry, modified_file_set));
            }
        }

        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3923 SkyframeExecutor.handleDiffsWithCompleteDiffInformation
        {
            let _c = blaze_util::profiler::Profiler::instance().profile(
                blaze_util::profiler::ProfilerTask::INFO,
                "handleDiffsWithCompleteDiffInformation",
            );
            for (path_entry, processable_modified_file_set) in &modified_files_by_path_entry {
                let modified_file_set = processable_modified_file_set.get_modified_file_set();
                blaze_util::check_state!(
                    !modified_file_set.treat_everything_as_modified(),
                    "{}",
                    path_entry
                );
                let diff = match Self::get_diff(
                    &command.tsgm,
                    &*state.syscall_cache(),
                    modified_file_set,
                    path_entry,
                    &evaluator,
                ) {
                    Ok(diff) => diff,
                    Err(e) => {
                        // getDiff's AbruptExitException (the one of
                        // FileSystemValueCheckerInferringAncestors.java:216-233) leaves the sync
                        // before this path entry's diff is applied or marked processed; the
                        // executor's creation takes it (as the Skyfocus refusal of
                        // handle_changed_files) and fails the command.
                        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3935 SkyframeExecutor.handleDiffsWithCompleteDiffInformation
                        *state.handle_diffs_abrupt_exit.lock() =
                            Some(blaze_util::DetailedExitCode::of(e.failure_detail()));
                        return (evaluator, false);
                    }
                };
                // handleChangedFiles(ImmutableList.of(pathEntry), diff, 0)
                if !Self::handle_changed_files(
                    state,
                    &evaluator,
                    std::slice::from_ref(path_entry),
                    diff.values_to_invalidate,
                    diff.values_to_inject,
                ) {
                    return (evaluator, false);
                }
                diff_awareness
                    .manager
                    .mark_processed(processable_modified_file_set);
            }
        }

        // The status message after a delay while the files without diff information are checked.
        // PORT: Bazel's executor always has the options (BazelSkyframeExecutorConstants.java:67).
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3832 SkyframeExecutor.handleDiffs
        let diff_check_notification = (!is_clean_build).then(|| {
            DiffCheckNotification::schedule(
                inputs.reporter.clone(),
                DIFF_CHECK_STATUS_MESSAGE,
                DIFF_CHECK_STATUS_UPDATE_DELAY,
            )
        });
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3845 SkyframeExecutor.handleDiffs
        let evaluator = {
            let _c = blaze_util::profiler::Profiler::instance().profile(
                blaze_util::profiler::ProfilerTask::INFO,
                "handleDiffsWithMissingDiffInformation",
            );
            Self::handle_diffs_with_missing_diff_information(
                state,
                command,
                evaluator,
                inputs,
                &path_entries_without_diff_information,
            )
        };
        // finally: diffCheckNotificationFuture.cancel(false); scheduledExecutorService.shutdown().
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3855 SkyframeExecutor.handleDiffs
        if let Some(diff_check_notification) = diff_check_notification {
            drop(diff_check_notification.cancel());
        }
        let (evaluator, completed) = evaluator;
        // Marked only when handleDiffsWithMissingDiffInformation ran to its end
        // (SkyframeExecutor.java:4082-4085): a refusal or an interrupt in it leaves them for the
        // next sync's diff.
        if completed {
            for (_, processable_modified_file_set) in &path_entries_without_diff_information {
                diff_awareness
                    .manager
                    .mark_processed(processable_modified_file_set);
            }
        }
        (evaluator, completed)
    }

    /// The part of `handleDiffs` (SkyframeExecutor.java:3786-3822) that asks the diff awareness of
    /// each package path entry for its changes: the evaluation of the ignored subdirectories
    /// (`.bazelignore`), then `diffAwarenessManager.getDiff` per entry. The evaluation does not
    /// take an interrupt (Java's `callUninterruptibly`): the interrupt is set again once it
    /// returned.
    fn get_diffs(
        state: &SkyframeIncrementalState,
        diff_awareness: &mut DiffAwarenessSync,
        evaluator: &Evaluator,
        ctx: &EvaluationContext,
        inputs: &SyncInputs<'_>,
    ) -> Result<Vec<(Root, ProcessableModifiedFileSet)>, InterruptedException> {
        let pkg_roots: Vec<Root> = inputs.pkg_locator.read().get_path_entries().to_vec();
        let workspace_path = Some(inputs.directories.get_workspace().clone());
        // evaluateSkyKeys(eventHandler, ImmutableList.of(IgnoredSubdirectoriesValue.key()))
        // PORT: evaluated on the graph directly, as this sync runs while the executor is being
        // made (`SkyframeExecutor::evaluate_sky_keys` needs the executor). Its
        // EnableAnalysisScope matters only to the creation of configured targets, which
        // IGNORED_SUBDIRECTORIES never reaches; its value lookup lock excludes the other legacy
        // entry points, none of which can run before the executor exists.
        let ignored_key = IgnoredSubdirectoriesKey::key_main();
        // Java's evaluateSkyKeys runs it under callUninterruptibly
        // (SkyframeExecutor.java:2260-2279): an interrupt makes it try again, and the thread is
        // interrupted again afterwards.
        let evaluation_result =
            crate::skyframe_executor::call_uninterruptibly_on(evaluator, || {
                evaluator.evaluate(&[SkyKey::new(ignored_key.clone())], ctx)
            });
        let ignored_subdirectories_value: Option<Arc<IgnoredSubdirectoriesValue>> =
            evaluation_result.get(&ignored_key);
        let _ = state;
        let options = inputs
            .options
            .get_options::<LocalDiffAwarenessOptions>()
            .unwrap_or_else(blaze_options::Options::<LocalDiffAwarenessOptions>::get_defaults);
        let mut diffs = Vec::new();
        for path_entry in pkg_roots {
            // Ignored subdirectories are specified relative to the workspace root by definition
            // of .bazelignore. So, we only use ignored paths when the package root is equal to
            // the workspace path.
            if let (Some(workspace_path), Some(entry_path)) =
                (&workspace_path, path_entry.as_path())
                && workspace_path == entry_path
                && let Some(ignored) = &ignored_subdirectories_value
            {
                diff_awareness.ignored_paths = ignored
                    .as_ignored_subdirectories()
                    .with_prefix(&entry_path.as_fragment().to_relative());
            }
            let ignored_paths = diff_awareness.ignored_paths.clone();
            let modified_file_set = diff_awareness.manager.get_diff(
                inputs.reporter.as_ref() as &dyn EventHandler,
                &path_entry,
                &ignored_paths,
                &options,
            )?;
            // PORT: with one package path entry Java hands the diff's workspace info to its
            // WorkspaceInfoFromDiffReceiver; Bazel's ignores it.
            diffs.push((path_entry, modified_file_set));
        }
        Ok(diffs)
    }

    /// The invalidations and injections of the files a complete diff names.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1640 SkyframeExecutor.getDiff
    fn get_diff(
        tsgm: &Arc<TimestampGranularityMonitor>,
        syscall_cache: &dyn blaze_vfs::syscall_cache::SyscallCache,
        modified_file_set: &ModifiedFileSet,
        path_entry: &Root,
        evaluator: &Evaluator,
    ) -> Result<InferredDiff, StatFailedException> {
        if modified_file_set.modified_source_files().is_empty() {
            return Ok(InferredDiff::default());
        }
        let dirty_file_state_sky_keys: Vec<FileStateKey> = modified_file_set
            .modified_source_files()
            .iter()
            .map(|path_fragment| {
                blaze_util::check_state!(
                    !path_fragment.is_absolute(),
                    "found absolute PathFragment: {}",
                    path_fragment
                );
                FileStateKey::key(RootedPath::to_rooted_path(
                    path_entry.clone(),
                    path_fragment,
                ))
            })
            .collect();
        get_diff_with_inferred_ancestors(
            Some(tsgm),
            evaluator,
            dirty_file_state_sky_keys,
            syscall_cache,
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1671 SkyframeExecutor.getSkyValueDirtinessCheckerForFiles
            &FileDirtinessChecker,
        )
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4121 SkyframeExecutor.handleChangedFiles
    ///
    /// Returns false when `handleSkyfocusVerificationSet` throws: the message is kept for the
    /// command (`SkyfocusServerState::violation`), nothing is invalidated, and the sync stops.
    fn handle_changed_files(
        state: &SkyframeIncrementalState,
        evaluator: &Evaluator,
        diff_package_roots_under_which_to_check: &[Root],
        keys_to_be_changed_later_in_this_build: impl IntoIterator<Item = SkyKey>,
        changed_keys_with_new_values: impl IntoIterator<Item = (SkyKey, SkyValue)>,
    ) -> bool {
        let keys_to_be_changed_later_in_this_build: Vec<SkyKey> =
            keys_to_be_changed_later_in_this_build.into_iter().collect();
        let changed_keys_with_new_values: Vec<(SkyKey, SkyValue)> =
            changed_keys_with_new_values.into_iter().collect();
        Self::log_diff_info(
            diff_package_roots_under_which_to_check,
            &keys_to_be_changed_later_in_this_build,
            keys_to_be_changed_later_in_this_build.len(),
            &changed_keys_with_new_values,
        );
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4136 SkyframeExecutor.handleChangedFiles
        {
            let mut skyfocus = state.skyfocus.lock();
            if let Some(message) = crate::skyfocus::handle_skyfocus_verification_set(
                &skyfocus.state,
                keys_to_be_changed_later_in_this_build
                    .iter()
                    .chain(changed_keys_with_new_values.iter().map(|(k, _)| k)),
            ) {
                skyfocus.violation = Some(message);
                return false;
            }
        }
        // modifiedFiles.addAndGet(getNumberOfModifiedFiles(...) of both key sets): FILE_STATE keys.
        // PORT: skipped, no reader at the pin (ExecutionFinishedEvent's field is never read): SkyframeExecutor.numSourceFilesCheckedBecauseOfMissingDiffs
        let modified = keys_to_be_changed_later_in_this_build
            .iter()
            .chain(changed_keys_with_new_values.iter().map(|(k, _)| k))
            .filter(|k| k.function_name() == <FileStateKey as blaze_skyframe::Key>::FUNCTION)
            .count();
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4261 SkyframeExecutor.getNumberOfModifiedFiles
        MODIFIED_FILES.fetch_add(modified as i32, std::sync::atomic::Ordering::SeqCst);
        // PORT: the monitor is taken only by drainChangedFiles at the command's end; a sync of
        // this command made it (Java's field is never null here).
        if let Some(monitor) = state.incremental_build_monitor.lock().as_mut() {
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4144 SkyframeExecutor.handleChangedFiles
            monitor.accrue(&keys_to_be_changed_later_in_this_build);
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4145 SkyframeExecutor.handleChangedFiles
            monitor.accrue(changed_keys_with_new_values.iter().map(|(k, _)| k));
        }
        if debug_enabled() {
            for key in &keys_to_be_changed_later_in_this_build {
                debug(&format!("diff: invalidate {key:?}"));
            }
            for (key, _) in &changed_keys_with_new_values {
                debug(&format!("diff: inject {key:?}"));
            }
        }
        evaluator.invalidate(keys_to_be_changed_later_in_this_build);
        for (key, value) in changed_keys_with_new_values {
            evaluator.inject_dyn(key, value);
        }
        true
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4228 SkyframeExecutor.MAX_NUMBER_OF_CHANGED_KEYS_TO_LOG
    const MAX_NUMBER_OF_CHANGED_KEYS_TO_LOG: usize = 10;

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4230 SkyframeExecutor.logDiffInfo
    fn log_diff_info(
        path_entries: &[Root],
        changed_without_new_value: &[SkyKey],
        num_without_new_values: usize,
        changed_with_new_value: &[(SkyKey, SkyValue)],
    ) {
        let num_modified = changed_with_new_value.len() + num_without_new_values;
        let mut result = format!(
            "DiffAwareness found {num_modified} modified source files and directory listings"
        );
        if !path_entries.is_empty() {
            result.push_str(" for ");
            result.push_str(
                &path_entries
                    .iter()
                    .map(|r| r.to_string())
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }

        if num_modified > 0 {
            // SkyKey.toString() is the key's Debug form.
            let trimmed: Vec<String> = changed_without_new_value
                .iter()
                .chain(changed_with_new_value.iter().map(|(k, _)| k))
                .take(Self::MAX_NUMBER_OF_CHANGED_KEYS_TO_LOG)
                .map(|k| format!("{k:?}"))
                .collect();
            result.push_str(": ");
            result.push_str(&trimmed.join(", "));
            if num_modified > Self::MAX_NUMBER_OF_CHANGED_KEYS_TO_LOG {
                result.push_str(", ...");
            }
        }

        blaze_util::server_logger::info(
            "com.google.devtools.build.lib.skyframe.SkyframeExecutor",
            "logDiffInfo",
            &result,
        );
    }

    /// Finds and invalidates changed files under path entries whose corresponding diff awareness
    /// said all files may have been modified, and the external and output files. Returns the
    /// evaluator and whether the function ran to its end (false: applyInvalidation was
    /// interrupted, or a graph scan's change was refused by Skyfocus).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3950 SkyframeExecutor.handleDiffsWithMissingDiffInformation
    fn handle_diffs_with_missing_diff_information(
        state: &SkyframeIncrementalState,
        command: &IncrementalCommand,
        evaluator: Evaluator,
        inputs: &SyncInputs<'_>,
        path_entries_without_diff_information: &[(Root, ProcessableModifiedFileSet)],
    ) -> (Evaluator, bool) {
        let package_options = inputs.options.get_options::<PackageOptions>();
        let check_output_files = package_options
            .as_ref()
            .is_none_or(|o| o.check_output_files);
        let check_external_other_files = package_options
            .as_ref()
            .is_none_or(|o| o.check_external_other_files);
        let check_external_repository_files = inputs
            .options
            .get_options::<RepositoryOptions>()
            .is_some_and(|o| o.check_external_repository_files);
        // SkyframeExecutor.allowExternalRepositories (true in Bazel: BazelRepositoryModule).
        let allow_external_repositories = state.allow_external_repositories();

        let external_files_helper = Arc::new(ExternalFilesHelper::create_with_knowledge(
            inputs.pkg_locator.clone(),
            ExternalFileAction::DependOnExternalPkgForExternalRepoPaths,
            inputs.directories.clone(),
            inputs.repo_contents_cache_path.clone(),
            state.external_files_knowledge.clone(),
        ));
        let external_files_knowledge = external_files_helper.get_external_files_knowledge();
        if !path_entries_without_diff_information.is_empty()
            || (check_output_files && external_files_knowledge.any_output_files_seen)
            || (check_external_repository_files && allow_external_repositories)
            || (check_external_repository_files
                && external_files_knowledge.any_files_in_external_repos_seen)
            || (check_external_other_files
                && external_files_knowledge.too_many_external_other_files_seen)
        {
            // We freshly compute knowledge of the presence of external files in the skyframe
            // graph. We use a fresh ExternalFilesHelper instance and only set the real instance's
            // knowledge *after* we are done with the graph scan, lest an interrupt during the
            // graph scan causes us to incorrectly think there are no longer any external files.
            let tmp_external_files_helper =
                Arc::new(external_files_helper.clone_with_fresh_external_files_knowledge());

            // Before running the FilesystemValueChecker ensure that all values marked for
            // invalidation have actually been invalidated, because checking those is a waste of
            // time.
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4098 SkyframeExecutor.applyInvalidation
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4100 SkyframeExecutor.applyInvalidation
            let apply_invalidation = blaze_util::profiler::Profiler::instance().profile(
                blaze_util::profiler::ProfilerTask::INFO,
                "applyInvalidation",
            );
            let ctx = EvaluationContext {
                keep_going: false,
                parallelism: crate::skyframe_executor::default_thread_count(),
                event_handler: inputs.reporter.clone(),
                ..EvaluationContext::default()
            };
            let applied = evaluator.evaluate(&[], &ctx);
            drop(apply_invalidation);
            if applied.is_err() {
                // applyInvalidation's InterruptedException (SkyframeExecutor.java:4099) leaves
                // handleDiffs before the graph scan and before the entries are marked processed
                // (:4082-4085); the evaluator keeps what it had left to invalidate and inject.
                state
                    .sync_interrupted
                    .store(true, std::sync::atomic::Ordering::SeqCst);
                return (evaluator, false);
            }

            // The server's syscall cache (all paths here are of the server's file system, so the
            // executor's SingleFileSystemSyscallCache would delegate every call to it).
            let fsvc = FilesystemValueChecker::with_syscall_cache(
                Some(command.tsgm.clone()),
                state.syscall_cache(),
                fsvc_threads(inputs.options),
            );
            // getDiffPackageRootsUnderWhichToCheck
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4111 SkyframeExecutor.getDiffPackageRootsUnderWhichToCheck
            let diff_package_roots_under_which_to_check: HashSet<Root> =
                path_entries_without_diff_information
                    .iter()
                    .map(|(root, _)| root.clone())
                    .collect();
            // PORT: Java's HashSet<Root> iterates in hash order (logDiffInfo); Blaze has one
            // package path entry per server, where the orders agree.
            let diff_package_roots_for_log: Vec<Root> = diff_package_roots_under_which_to_check
                .iter()
                .cloned()
                .collect();
            let mut dirtiness_checkers: Vec<Arc<dyn SkyValueDirtinessChecker>> = Vec::new();
            if !diff_package_roots_under_which_to_check.is_empty() {
                dirtiness_checkers.push(Arc::new(MissingDiffDirtinessChecker::new(
                    diff_package_roots_under_which_to_check,
                )));
            }
            let mut file_types_to_check: Vec<FileType> = Vec::new();
            if check_external_repository_files {
                file_types_to_check = vec![FileType::ExternalRepo];
            }
            if check_external_other_files
                && (external_files_knowledge.too_many_external_other_files_seen
                    || !external_files_knowledge
                        .external_other_files_seen
                        .is_empty())
            {
                file_types_to_check.push(FileType::ExternalOther);
            }
            // See the comment for FileType.OUTPUT for why we need to consider output files here.
            if check_output_files {
                file_types_to_check.push(FileType::Output);
            }
            // Iterables.toString(fileTypesToCheck), for the log line below.
            let file_types_text = file_type_set_to_string(&file_types_to_check);
            let external_dirtiness_checker = (!file_types_to_check.is_empty()).then(|| {
                // FileType.REPO_CONTENTS_CACHE_DIRS is intentionally never checked here.
                Arc::new(ExternalDirtinessChecker::new(
                    tmp_external_files_helper.clone(),
                    file_types_to_check,
                ))
            });
            if let Some(checker) = &external_dirtiness_checker {
                dirtiness_checkers.push(checker.clone());
            }
            blaze_util::check_argument!(!dirtiness_checkers.is_empty());

            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4022 SkyframeExecutor.handleDiffsWithMissingDiffInformation
            blaze_util::server_logger::info(
                "com.google.devtools.build.lib.skyframe.SkyframeExecutor",
                "handleDiffsWithMissingDiffInformation",
                &format!(
                    "About to scan skyframe graph checking for filesystem nodes of types {}",
                    file_types_text
                ),
            );
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4026 SkyframeExecutor.handleDiffsWithMissingDiffInformation
            let batch_dirty_result = {
                let _c = blaze_util::profiler::Profiler::instance().profile(
                    blaze_util::profiler::ProfilerTask::INFO,
                    "fsvc.getDirtyKeys",
                );
                fsvc.get_dirty_keys(
                    &evaluator.get_done_values(),
                    &UnionDirtinessChecker::new(dirtiness_checkers),
                )
            };
            if let Some(checker) = &external_dirtiness_checker {
                let extra = external_files_helper.get_extra_keys_to_invalidate(
                    &checker.get_dirty_external_repos(),
                    inputs.reporter.as_ref() as &dyn EventHandler,
                );
                if debug_enabled() {
                    for key in &extra {
                        debug(&format!(
                            "diff: invalidate (dirty external repository) {key:?}"
                        ));
                    }
                }
                evaluator.invalidate(extra);
            }
            if !Self::handle_changed_files(
                state,
                &evaluator,
                &diff_package_roots_for_log,
                batch_dirty_result
                    .changed_keys_without_new_values()
                    .iter()
                    .cloned(),
                batch_dirty_result
                    .changed_keys_with_new_values()
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone())),
            ) {
                return (evaluator, false);
            }
            // We use the knowledge gained during the graph scan that just completed. Otherwise,
            // naively, once an external file gets into the Skyframe graph, we'll
            // overly-conservatively always think the graph needs to be scanned.
            external_files_helper.set_external_files_knowledge(
                tmp_external_files_helper.get_external_files_knowledge(),
            );
        } else if check_external_other_files
            && !external_files_knowledge
                .external_other_files_seen
                .is_empty()
        {
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4048 SkyframeExecutor.handleDiffsWithMissingDiffInformation
            blaze_util::server_logger::info(
                "com.google.devtools.build.lib.skyframe.SkyframeExecutor",
                "handleDiffsWithMissingDiffInformation",
                &format!(
                    "About to scan {} external files",
                    external_files_knowledge.external_other_files_seen.len()
                ),
            );
            // The server's syscall cache (all paths here are of the server's file system, so the
            // executor's SingleFileSystemSyscallCache would delegate every call to it).
            let fsvc = FilesystemValueChecker::with_syscall_cache(
                Some(command.tsgm.clone()),
                state.syscall_cache(),
                fsvc_threads(inputs.options),
            );
            let mut external_dirty_nodes = std::collections::HashMap::new();
            for path in &external_files_knowledge.external_other_files_seen {
                let key = SkyKey::new(FileStateKey::key(path.clone()));
                if let Some(value) = evaluator.get_existing_value(&key) {
                    external_dirty_nodes.insert(key, value);
                }
                let key = SkyKey::new(DirectoryListingStateKey::key(path.clone()));
                if let Some(value) = evaluator.get_existing_value(&key) {
                    external_dirty_nodes.insert(key, value);
                }
            }
            let batch_dirty_result = fsvc.get_dirty_keys(
                &external_dirty_nodes,
                &ExternalDirtinessChecker::new(
                    external_files_helper.clone(),
                    vec![FileType::ExternalOther],
                ),
            );
            if !Self::handle_changed_files(
                state,
                &evaluator,
                &[],
                batch_dirty_result
                    .changed_keys_without_new_values()
                    .iter()
                    .cloned(),
                batch_dirty_result
                    .changed_keys_with_new_values()
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone())),
            ) {
                return (evaluator, false);
            }
        }
        (evaluator, true)
    }

    /// Gives an executor's evaluator back (the executor is being dropped).
    ///
    /// The graph of a command with `--nokeep_state_after_build` is dropped at the end of the
    /// command by [`Self::reset_evaluator`] (Java `BlazeRuntime.afterCommand`), not here: the
    /// command's later executors still use it, as Java's one executor does.
    pub fn put_back(&self, handle: ExecutorHandle, evaluator: Arc<Evaluator>) {
        // Blaze-only diagnostics: `BLAZE_INCREMENTAL_DEBUG_KEYS=<file>` in the server's
        // environment writes the keys of every graph given back (one per line, sorted).
        if let Some(path) = std::env::var_os("BLAZE_INCREMENTAL_DEBUG_KEYS") {
            let mut keys: Vec<String> = evaluator
                .get_all_keys()
                .iter()
                .map(|k| format!("{k:?}"))
                .collect();
            keys.sort();
            let _ = std::fs::write(path, keys.join("\n") + "\n");
        }
        if debug_enabled() {
            debug(&format!(
                "put_back: {} nodes ({})",
                evaluator.get_all_keys().len(),
                handle.command.command_id
            ));
        }
        let mut inner = self.inner.lock();
        if handle.generation != inner.generation {
            // A reset, or a newer graph handed out meanwhile: this graph is not the current one.
            debug("put_back: stale graph not kept");
            return;
        }
        // Java keeps the evaluator of a command that does not track incremental state until
        // the next command's `sync` resets it (`evaluatorNeedsReset`), so a command that does
        // not sync (`dump`) still sees that graph; it is not passed between the command's own
        // executors (see `build_evaluator`).
        let kept_until_next_sync =
            self.mode == KeepGraphMode::Keep && !inner.track_incremental_state;
        if !(Self::passes_graph(self, &inner) || kept_until_next_sync)
            || inner.synced_command != Some(handle.command.command_token)
        {
            debug("put_back: graph not kept");
            inner.kept = None;
            return;
        }
        if handle.analyzed && handle.command.discard_analysis_cache {
            // SkyframeBuildView.clearAnalysisCache: skyframeAnalysisWasDiscarded = true;
            // SkyframeExecutor.discardPreExecutionCache: lastAnalysisDiscarded = true.
            // PORT: Java clears the analysis values now (keeping the nodes for execution) and
            // deletes them at the next command; Blaze keeps them until the next command, which
            // deletes them (the same nodes: every cleared value is deleted by
            // `shouldDeleteOnAnalysisInvalidatingChange`).
            inner.skyframe_analysis_was_discarded = true;
            inner.last_analysis_discarded = true;
        }
        inner.kept = Some(KeptGraph {
            evaluator,
            _lease: blaze_util::build_arena::lease(),
            signature: handle.signature,
            command_token: handle.command.command_token,
            keep_edges: inner.track_incremental_state,
        });
    }

    /// `SkyframeBuildView.shouldDiscardAnalysisCache`: prints Java's message when the analysis
    /// cache is to be discarded and records the decision for [`Self::set_configuration`], which
    /// `BuildView.update` calls after the configuration is created (the creation's evaluation
    /// first cleans the dirty nodes it reaches, which the discard's `delete` would otherwise
    /// take with it: Java deletes every dirty node there).
    ///
    /// Returns the `InvalidConfigurationException` message when discards are not allowed.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:301 SkyframeBuildView.shouldDiscardAnalysisCache
    pub fn should_discard_analysis_cache(
        &self,
        event_handler: &dyn EventHandler,
        new_options: &BuildOptions,
        max_differences_to_show: i32,
        allow_analysis_cache_discards: bool,
        rule_class_provider: &blaze_analysis::configured_rule_class_provider::ConfiguredRuleClassProvider,
    ) -> Result<(), String> {
        let mut inner = self.inner.lock();
        let should_discard = if !inner.has_configuration {
            false
        } else if inner.skyframe_analysis_was_discarded {
            event_handler.handle(&Event::warn(
                "--discard_analysis_cache was used in the previous build, discarding analysis cache.",
            ));
            true
        } else {
            let diff = describe_configuration_difference(
                inner
                    .original_configuration_options
                    .as_ref()
                    .expect("configuration set"),
                new_options,
                max_differences_to_show,
                rule_class_provider,
            );
            match diff {
                Some(diff) => {
                    if !allow_analysis_cache_discards {
                        return Err(format!("{diff}, analysis cache would have been discarded."));
                    }
                    event_handler.handle(&Event::warn(format!(
                        "{diff}, discarding analysis cache (this can be expensive, see \
                         https://bazel.build/advanced/performance/iteration-speed)."
                    )));
                    true
                }
                None => false,
            }
        };
        inner.should_discard_analysis_cache = Some(should_discard);
        Ok(())
    }

    /// `SkyframeBuildView.setConfiguration(configuration, originalOptions, discardAnalysisCache)`
    /// with the decision of [`Self::should_discard_analysis_cache`]: deletes the analysis nodes
    /// when the analysis cache is discarded.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:350 SkyframeBuildView.setConfiguration
    pub fn set_configuration(&self, evaluator: &Evaluator, new_options: &BuildOptions) {
        let mut inner = self.inner.lock();
        let should_discard = inner
            .should_discard_analysis_cache
            .take()
            .expect("shouldDiscardAnalysisCache runs before setConfiguration");
        if should_discard {
            // Note that clearing the analysis cache is currently required for correctness.
            inner.original_configuration_options = Some(new_options.clone());
            // skyframeExecutor.handleAnalysisInvalidatingChange()
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1221 SkyframeExecutor.handleAnalysisInvalidatingChange
            self.action_lookup_progress_state
                .clear_invalidated_action_lookup_keys();
            let current = Some(new_options.clone());
            debug("delete: analysis-invalidating configuration change");
            if debug_enabled() {
                // The delete also takes every dirty node (Java `e.isDirty() ||
                // deletePredicate...`): list them by function, for the probes.
                let done = evaluator.get_done_values();
                let mut dirty: std::collections::BTreeMap<String, Vec<String>> = Default::default();
                for key in evaluator.get_values().into_keys() {
                    if !done.contains_key(&key) {
                        dirty
                            .entry(key.function_name().0.to_owned())
                            .or_default()
                            .push(format!("{key:?}"));
                    }
                }
                for (function, keys) in dirty {
                    debug(&format!(
                        "delete: dirty {function}: {} (e.g. {})",
                        keys.len(),
                        keys.iter().take(3).cloned().collect::<Vec<_>>().join("; ")
                    ));
                }
            }
            evaluator.delete(|k, v| {
                should_delete_on_analysis_invalidating_change(k, v, current.as_ref())
            });
        } else if !inner.has_configuration {
            inner.original_configuration_options = Some(new_options.clone());
        }
        inner.has_configuration = true;
        inner.skyframe_analysis_was_discarded = false;
    }

    /// The main repository mapping of this command, computed outside the analysis functions that
    /// read it from a cell (Blaze-only: Java's functions request `RepositoryMappingValue`). A
    /// change deletes the analysis nodes, fail safe. The delete also takes every dirty node
    /// (the `isDirty()` clause of `delete`, AbstractInMemoryMemoizingEvaluator.java:219), so
    /// after such a change dirty but unchanged nodes (packages among them) are evaluated again as
    /// new nodes: more packages loaded and more time than Bazel, outputs equal.
    pub fn note_main_repo_mapping(&self, evaluator: &Evaluator, mapping: &RepositoryMapping) {
        let mut inner = self.inner.lock();
        if inner
            .main_repo_mapping
            .as_ref()
            .is_some_and(|previous| previous != mapping)
        {
            debug("delete: main repository mapping changed");
            evaluator.delete(|k, _| is_analysis_key(k));
        }
        inner.main_repo_mapping = Some(mapping.clone());
    }
}

impl ExecutorHandle {
    /// The command this handle's executor serves.
    pub fn command(&self) -> &IncrementalCommand {
        &self.command
    }

    /// The server state this handle belongs to.
    pub fn state(&self) -> &Arc<SkyframeIncrementalState> {
        &self.command.state
    }

    /// The build view's conflict-checking fields kept by the server.
    pub fn conflict_checking_state(&self) -> crate::skyframe_build_view::ConflictCheckingState {
        self.command
            .state
            .inner
            .lock()
            .conflict_checking_state
            .clone()
    }

    /// Updates the build view's conflict-checking fields kept by the server.
    pub fn update_conflict_checking_state(
        &self,
        update: impl FnOnce(&mut crate::skyframe_build_view::ConflictCheckingState),
    ) {
        update(&mut self.command.state.inner.lock().conflict_checking_state);
    }
}

/// `Iterables.toString(fileTypesToCheck)` of Java's `EnumSet<FileType>`: the constant names in
/// declaration order.
fn file_type_set_to_string(file_types: &[FileType]) -> String {
    let mut sorted: Vec<FileType> = file_types.to_vec();
    sorted.sort_by_key(|t| *t as u8);
    sorted.dedup();
    let names: Vec<&str> = sorted
        .iter()
        .map(|t| match t {
            FileType::Bundled => "BUNDLED",
            FileType::Internal => "INTERNAL",
            FileType::Output => "OUTPUT",
            FileType::ExternalRepo => "EXTERNAL_REPO",
            FileType::RepoContentsCacheDirs => "REPO_CONTENTS_CACHE_DIRS",
            FileType::ExternalOther => "EXTERNAL_OTHER",
        })
        .collect();
    format!("[{}]", names.join(", "))
}

/// `--experimental_fsvc_threads` (Java `buildRequestOptions == null ? 200 : fsvcThreads`).
fn fsvc_threads(options: &OptionsParser) -> usize {
    options
        .get_options::<blaze_optdefs::command::build_request_options::BuildRequestOptions>()
        .map(|o| o.fsvc_threads.max(1) as usize)
        .unwrap_or(200)
}

/// Injects the current value of each environment variable as a separate Skyframe node and
/// invalidates the nodes for any variables that disappeared since the previous call. Returns the
/// new set of variable names to remember as the previous environment.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3897 SkyframeExecutor.injectEnvironmentValues
fn inject_environment_values(
    evaluator: &Evaluator,
    key_fn: impl Fn(&str) -> SkyKey,
    environment: &indexmap::IndexMap<String, String>,
    previous_environment: &IndexSet<String>,
) -> IndexSet<String> {
    // Remove deleted environment variables.
    let deleted_keys: Vec<SkyKey> = previous_environment
        .iter()
        .filter(|k| !environment.contains_key(*k))
        .map(|k| key_fn(k))
        .collect();
    evaluator.invalidate(deleted_keys);
    // Inject current environmental values. We can inject unconditionally without fearing
    // over-invalidation; skyframe will not invalidate an injected key if the key's new value is
    // the same as the old value.
    for (name, value) in environment {
        evaluator.inject_dyn(
            key_fn(name),
            Arc::new(blaze_skyframe::precomputed::EnvironmentVariableValue(Some(
                value.clone(),
            ))),
        );
    }
    environment.keys().cloned().collect()
}

/// The keys of analysis nodes: configured targets, aspects, configurations and the execution
/// nodes above them.
fn is_analysis_key(k: &SkyKey) -> bool {
    let name = k.function_name();
    is_analysis_phase_action_lookup_key(k)
        || name == <BuildConfigurationKey as Key>::FUNCTION
        || name == <blaze_sky_exec::keys::ActionExecutionKey as Key>::FUNCTION
        || name == <blaze_sky_exec::keys::ArtifactNestedSetKey as Key>::FUNCTION
        || name
            == <blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionKey as Key>::FUNCTION
}

/// Whether a configuration key is `EMPTY_OPTIONS`'s.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1385 SkyframeExecutor.isEmptyOptionsKey
fn is_empty_options_key(key: Option<&BuildConfigurationKey>) -> bool {
    key.is_some_and(|key| {
        key.get_options_checksum() == blaze_build_config::transitions::EMPTY_OPTIONS.checksum()
    })
}

// Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:723 SequencedSkyframeExecutor.isExecConfig
fn is_exec_config(bck: Option<&BuildConfigurationKey>) -> bool {
    bck.is_some_and(|bck| {
        bck.get_options()
            .get::<blaze_optdefs::fragment::core_options::CoreOptions>()
            .is_some_and(|core| core.is_exec)
    })
}

/// Which nodes an analysis-invalidating change deletes.
///
/// An `ActionTemplateExpansionKey` is deleted unconditionally (Java keeps it when its owner is kept;
/// it is re-evaluated, which only costs time).
// Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:672 SequencedSkyframeExecutor.handleAnalysisInvalidatingChange
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1218 SkyframeExecutor.handleAnalysisInvalidatingChange
// Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:678 SequencedSkyframeExecutor.shouldDeleteOnAnalysisInvalidatingChange
fn should_delete_on_analysis_invalidating_change(
    k: &SkyKey,
    v: Option<&SkyValue>,
    current_options: Option<&BuildOptions>,
) -> bool {
    use blaze_analysis::aspect_key_creator::{AspectKey, TopLevelAspectsKey};
    use blaze_analysis::configured_target_key::ConfiguredTargetKey;
    // Anything that had memory cleared should be discarded and re-evaluated.
    if v.is_some_and(|v| {
        v.downcast_ref::<blaze_analysis::configured_target_value::ConfiguredTargetValue>()
            .is_some_and(|v| v.is_cleared())
            || v.downcast_ref::<blaze_analysis::aspect_value::AspectValue>()
                .is_some_and(|v| v.is_cleared())
    }) {
        return true;
    }
    let name = k.function_name();
    // Remove ActionLookupData since all such nodes depend on ActionLookupKey nodes and deleting
    // en masse is cheaper than deleting via graph traversal.
    if name == <blaze_sky_exec::keys::ArtifactNestedSetKey as Key>::FUNCTION
        || name == <blaze_sky_exec::keys::ActionExecutionKey as Key>::FUNCTION
        || name
            == <blaze_sky_exec::action_template_expansion_value::ActionTemplateExpansionKey as Key>::FUNCTION
    {
        return true;
    }
    // Remove BuildConfigurationKeys except for the currently active key and the key for
    // EMPTY_OPTIONS, which is a constant and will be re-used frequently.
    if let Some(bck) = k.downcast::<BuildConfigurationKey>() {
        if is_empty_options_key(Some(bck)) {
            return false;
        }
        if current_options.is_some_and(|o| **bck.get_options() == *o) {
            return false;
        }
        if is_exec_config(Some(bck)) {
            return false;
        }
        return true;
    }
    // Remove ActionLookupKeys unless they are for the empty options config, in which case they
    // will be re-used frequently and we can avoid re-creating them. They are dependencies of the
    // empty configuration key and will never change.
    let configuration_key: Option<Option<&BuildConfigurationKey>> =
        if let Some(ct) = k.downcast::<ConfiguredTargetKey>() {
            Some(ct.get_configuration_key())
        } else if let Some(a) = k.downcast::<AspectKey>() {
            Some(a.get_configuration_key())
        } else if let Some(a) = k.downcast::<TopLevelAspectsKey>() {
            Some(a.get_configuration_key())
        } else {
            None
        };
    if let Some(configuration_key) = configuration_key {
        if is_empty_options_key(configuration_key) {
            return false;
        }
        if is_exec_config(configuration_key) {
            return false;
        }
        if configuration_key.is_none() {
            return false;
        }
        return true;
    }
    false
}

/// Returns a description of the analysis-cache affecting changes between the current
/// configuration and the incoming one, or `None` if the configuration has not changed in a way
/// that requires the analysis cache to be invalidated.
// Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:230 SkyframeBuildView.describeConfigurationDifference
fn describe_configuration_difference(
    old_options: &BuildOptions,
    new_options: &BuildOptions,
    max_differences_to_show: i32,
    rule_class_provider: &blaze_analysis::configured_rule_class_provider::ConfiguredRuleClassProvider,
) -> Option<String> {
    let diff = blaze_build_config::options_diff::OptionsDiff::diff(old_options, new_options);

    // getNativeCacheInvalidatingDifferences(configuration, diff): the configuration's options are
    // the new options.
    let mut native_cache_invalidating_differences: Vec<&'static str> = Vec::new();
    for (class, definition) in diff.get_differing_options() {
        let old = diff.get_first().get(definition).cloned().flatten();
        let new = diff
            .get_second()
            .get(definition)
            .and_then(|values| values.first().cloned())
            .flatten();
        // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:285 SkyframeBuildView.getNativeCacheInvalidatingDifferences
        if rule_class_provider.should_invalidate_cache_for_option_diff(
            new_options,
            class,
            *definition,
            &old,
            &new,
        ) && !native_cache_invalidating_differences.contains(&definition.get_option_name())
        {
            native_cache_invalidating_differences.push(definition.get_option_name());
        }
    }
    let changed_starlark_options = diff.get_changed_starlark_options();
    if native_cache_invalidating_differences.is_empty() && changed_starlark_options.is_empty() {
        // The configuration may have changed, but none of the changes required a cache reset.
        // For example, test trimming was turned on and a test option changed. In this case,
        // nothing needs to be done.
        return None;
    }

    if max_differences_to_show == 0 {
        return Some("Build options have changed".to_owned());
    }

    let mut relevant_differences: Vec<String> = changed_starlark_options
        .iter()
        .map(|l| l.get_canonical_form())
        .chain(
            native_cache_invalidating_differences
                .iter()
                .map(|s| (*s).to_owned()),
        )
        .map(|s| format!("--{s}"))
        .collect();
    // Sorting the list to ensure that (if truncated through maxDifferencesToShow) the options in
    // the message remain stable.
    relevant_differences.sort();

    let n = relevant_differences.len();
    if max_differences_to_show > 0 && n > max_differences_to_show as usize {
        let shown = max_differences_to_show as usize;
        Some(format!(
            "Build options {}{} and {} more have changed",
            relevant_differences[..shown].join(", "),
            if max_differences_to_show == 1 {
                ""
            } else {
                ","
            },
            n - shown
        ))
    } else if n == 1 {
        Some(format!(
            "Build option {} has changed",
            relevant_differences[0]
        ))
    } else if n == 2 {
        Some(format!(
            "Build options {} have changed",
            relevant_differences.join(" and ")
        ))
    } else {
        Some(format!(
            "Build options {}, and {} have changed",
            relevant_differences[..n - 1].join(", "),
            relevant_differences[n - 1]
        ))
    }
}

/// `SkyframeExecutor.modifiedFiles`: the files of the current command's diffs and the modified
/// output files.
///
/// PORT: Java's field belongs to the server's one SkyframeExecutor; Blaze's incremental state is
/// also one per server, so the counter is process-wide.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:505 SkyframeExecutor.modifiedFiles
static MODIFIED_FILES: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// The status message of `handleDiffs`' diff-check notification.
// Java: com/google/devtools/build/lib/skyframe/BazelSkyframeExecutorConstants.java:45 BazelSkyframeExecutorConstants.DIFF_CHECK_NOTIFICATION_OPTIONS
// Java: com/google/devtools/build/lib/skyframe/BazelSkyframeExecutorConstants.java:48 BazelSkyframeExecutorConstants.DIFF_CHECK_NOTIFICATION_OPTIONS.getStatusMessage
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4905 SkyframeExecutor.DiffCheckNotificationOptions
const DIFF_CHECK_STATUS_MESSAGE: &str = "Checking for file changes...";
/// The delay after which `handleDiffs` shows [`DIFF_CHECK_STATUS_MESSAGE`].
// Java: com/google/devtools/build/lib/skyframe/BazelSkyframeExecutorConstants.java:53 BazelSkyframeExecutorConstants.DIFF_CHECK_NOTIFICATION_OPTIONS.getStatusUpdateDelay
const DIFF_CHECK_STATUS_UPDATE_DELAY: std::time::Duration = std::time::Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiffCheckNotificationState {
    Waiting,
    Running,
    Cancelled,
}

/// `handleDiffs`' single-thread scheduled executor and the future of its one task: an info event
/// handled after a delay unless cancelled first.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3835 SkyframeExecutor.handleDiffs
struct DiffCheckNotification {
    state: Arc<(
        parking_lot::Mutex<DiffCheckNotificationState>,
        parking_lot::Condvar,
    )>,
    thread: std::thread::JoinHandle<()>,
}

impl DiffCheckNotification {
    /// `scheduledExecutorService.schedule(() -> eventHandler.handle(Event.info(message)), delay)`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3837 SkyframeExecutor.handleDiffs
    fn schedule(
        event_handler: Arc<dyn ExtendedEventHandler>,
        message: &'static str,
        delay: std::time::Duration,
    ) -> DiffCheckNotification {
        let state = Arc::new((
            parking_lot::Mutex::new(DiffCheckNotificationState::Waiting),
            parking_lot::Condvar::new(),
        ));
        let task_state = state.clone();
        let thread = std::thread::Builder::new()
            .name("diff-check-notification".to_string())
            .spawn(move || {
                let (lock, condvar) = &*task_state;
                let deadline = std::time::Instant::now() + delay;
                let mut current = lock.lock();
                while *current == DiffCheckNotificationState::Waiting
                    && !condvar.wait_until(&mut current, deadline).timed_out()
                {}
                if *current != DiffCheckNotificationState::Waiting {
                    return;
                }
                *current = DiffCheckNotificationState::Running;
                drop(current);
                event_handler.handle(&Event::info(message));
            })
            .expect("Executors.newSingleThreadScheduledExecutor: the thread could not start");
        DiffCheckNotification { state, thread }
    }

    /// `future.cancel(false)` then `executor.shutdown()`: a message that has not started is not
    /// shown; one being handled is neither interrupted nor waited for. Returns the thread (for
    /// tests).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3857 SkyframeExecutor.handleDiffs
    fn cancel(self) -> std::thread::JoinHandle<()> {
        let (lock, condvar) = &*self.state;
        let mut current = lock.lock();
        if *current == DiffCheckNotificationState::Waiting {
            *current = DiffCheckNotificationState::Cancelled;
            condvar.notify_all();
        }
        drop(current);
        self.thread
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    thread_local! {
        /// Collections run on this thread: `system_gc` runs the sweeps on its caller's thread, so
        /// another test's collection on another thread does not count here.
        static COLLECTIONS: Cell<usize> = const { Cell::new(0) };
    }

    fn count_collection() -> bool {
        COLLECTIONS.with(|c| c.set(c.get() + 1));
        false
    }

    // PORT: no Java test; the scheduling of the diff-check notification, with its delay as a
    // parameter so that the test does not wait the product's second.
    #[test]
    fn diff_check_notification_shows_the_message_after_the_delay() {
        let handler = Arc::new(blaze_events::collectors::StoredEventHandler::new());
        let notification = DiffCheckNotification::schedule(
            handler.clone(),
            DIFF_CHECK_STATUS_MESSAGE,
            std::time::Duration::ZERO,
        );
        notification.thread.join().unwrap();
        let events = handler.get_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].get_kind(), blaze_events::EventKind::Info);
        assert_eq!(events[0].get_message(), "Checking for file changes...");
    }

    #[test]
    fn diff_check_notification_cancelled_before_the_delay_shows_nothing() {
        let handler = Arc::new(blaze_events::collectors::StoredEventHandler::new());
        let notification = DiffCheckNotification::schedule(
            handler.clone(),
            DIFF_CHECK_STATUS_MESSAGE,
            std::time::Duration::from_secs(3600),
        );
        notification.cancel().join().unwrap();
        assert!(handler.get_events().is_empty());
    }

    /// One command: its `decideKeepIncrementalState` and the reset of its `sync`. Returns the
    /// number of collections the command ran.
    fn command(
        state: &SkyframeIncrementalState,
        token: u64,
        track_incremental_state: bool,
        keep_state_after_build: bool,
    ) -> usize {
        let before = COLLECTIONS.with(Cell::get);
        let mut inner = state.inner.lock();
        SkyframeIncrementalState::decide_keep_incremental_state(
            state,
            &mut inner,
            token,
            track_incremental_state,
            keep_state_after_build,
        );
        SkyframeIncrementalState::reset_if_needed(state, &mut inner);
        COLLECTIONS.with(Cell::get) - before
    }

    // PORT: no Java test covers it (root's request, 2026-12-12): the reset of a command's sync
    // collects only when the command before it kept its state.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:454 SequencedSkyframeExecutor.decideKeepIncrementalState
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:279 SequencedSkyframeExecutor.sync
    #[test]
    fn reset_collects_only_after_a_command_that_kept_state() {
        blaze_util::system_gc::register(count_collection);
        let state = SkyframeIncrementalState::new(KeepGraphMode::Keep, Vec::new());
        // Tracks and keeps: no reset.
        assert_eq!(command(&state, 1, true, true), 0);
        // --notrack_incremental_state resets; the command before kept its state: collects.
        assert_eq!(command(&state, 2, false, false), 1);
        // Resets again; the command before did not keep its state: no collection.
        assert_eq!(command(&state, 3, false, false), 0);
        // Tracking again resets (the decision changed); the command before did not keep its
        // state: no collection.
        assert_eq!(command(&state, 4, true, true), 0);
        // --notrack_incremental_state resets after a command that kept its state: collects.
        assert_eq!(command(&state, 5, false, true), 1);
        // Resets after that command, which kept its state: collects.
        assert_eq!(command(&state, 6, false, false), 1);
    }
}
