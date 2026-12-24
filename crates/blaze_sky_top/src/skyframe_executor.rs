//! The `SkyframeExecutor` of one command: a single evaluator with the loading, bzlmod,
//! configuration, toolchain and configured-target functions, and the methods of Java's
//! `SkyframeExecutor` the query/cquery/aquery commands and the analysis phase use.
//!
//! PORT: Java's `SkyframeExecutor` lives for the server's lifetime and is re-synced per command
//! (`syncPackageLoading`, `setBaselineConfiguration`, precomputed injection). Blaze runs one
//! command per evaluator: everything Java injects as precomputed values is known when the command
//! starts, so it is set while the evaluator is built. In particular the evaluator's single client
//! is the configuration functions' `ConfigurationEnvironment`, which holds the baseline
//! configuration: the baseline (`setBaselineConfiguration`) is therefore set at construction.

use std::path::PathBuf;
use std::sync::Arc;

use blaze_actions::ActionKeyContext;
use blaze_actions::actions::artifact_factory::ArtifactFactory;
use blaze_analysis::analysis_services::{AnalysisDirectories, AnalysisServices};
use blaze_analysis::aspect_key_creator::{AspectKey, TopLevelAspectsKey};
use blaze_analysis::aspect_value::AspectValue;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configured_target_key::ConfiguredTargetKey;
use blaze_analysis::configured_target_value::ConfiguredTargetValue;
use blaze_build_config::build_configuration_key::{
    BuildConfigurationKey, BuildConfigurationKeyValueKey,
};
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_build_config::build_options::BuildOptions;
use blaze_build_config::fragment::InvalidConfigurationException;
use blaze_build_config::output_directories::ConfigDirectories;
use blaze_build_config::platform::SharedPlatformValueProvider;
use blaze_build_config::skyframe::{
    ConfigurationEnvironment, ConfigurationError, register_configuration_functions,
    register_configuration_functions_with,
};
use blaze_bzlmod::skyframe::register_bzlmod_functions;
use blaze_cmdline::{
    Label, PackageIdentifier, RepositoryMapping, TargetParsingException, TargetPatternsCode,
};
use blaze_events::{Event, EventHandler, ExtendedEventHandler};
use blaze_optdefs::command::common_command_options::CommonCommandOptions;
use blaze_optdefs::command::loading_options::LoadingOptions;
use blaze_optdefs::command::package_options::PackageOptions;
use blaze_optdefs::misc::auth_and_tls_options::AuthAndTLSOptions;
use blaze_optdefs::misc::local_execution_options::LocalExecutionOptions;
use blaze_optdefs::misc::repository_options::RepositoryOptions;
use blaze_options::{Options, OptionsParser};
use blaze_packages::package::Package;
use blaze_packages::target::Target;
use blaze_sky_loading::directories::LoadingDirectories;
use blaze_sky_loading::package_function::{PackageKey, PackageValue, SkyframePackageLocator};
use blaze_sky_loading::package_manager::{
    RepositoryMappingResolutionOrInterrupted, SkyframePackageManager,
};
use blaze_sky_loading::pkgcache::PathPackageLocator;
use blaze_sky_loading::skyframe_executor::{
    LoadingFunctionsConfig, inject_loading_precomputed_with_package_options,
    register_loading_functions,
};
use blaze_skyframe::{
    EvaluationContext, EvaluationResult, Evaluator, EvaluatorBuilder, Interrupted, Key, SkyKey,
    WalkableGraph,
};
use blaze_starlark::StarlarkSemantics;
use blaze_vfs::{DigestHashFunction, Path, PathFragment};
use indexmap::IndexMap;

use crate::action_conflict_exception::{ActionConflictException, ActionConflicts};
use crate::action_lookup_conflict_finding_function::{
    self, ACTION_CONFLICTS, ActionConflictsValue, TopLevelActionLookupConflictFindingKey,
};
use crate::cycles_reporter::{CyclesReporter, SingleCycleReporter, TargetCycleReporter};
use crate::pattern_expanding_error::PatternExpandingError;
use crate::target_pattern_phase::{
    TargetPatternPhaseKey, TargetPatternPhaseValue, TestFilter,
    register_target_pattern_phase_functions,
};
use blaze_repo_rules::external_repos::BzlmodExternalRepos;
use blaze_repo_rules::setup::{CommandInputs, FetchSetup};

/// The production value of `SkyframeExecutor.DEFAULT_THREAD_COUNT`.
///
/// PORT: kept for the callers in other crates until they call [`default_thread_count`], which
/// ports Java's choice; this crate's evaluations call that function.
pub const DEFAULT_THREAD_COUNT: usize = 200;

/// `SkyframeExecutor.DEFAULT_THREAD_COUNT` (SkyframeExecutor.java:381-385) is ported once, in
/// blaze_sky_loading's package manager, with its test; this crate's callers reach it here.
pub use blaze_sky_loading::package_manager::default_thread_count;

/// What a command hands the executor (Java: `BlazeDirectories`, the command's options and
/// environment).
pub struct SkyframeExecutorInputs {
    pub workspace: Path,
    pub working_directory: Path,
    pub output_base: Path,
    pub install_base: Path,
    /// `BlazeDirectories.getExecRootBase()` (`<output_base>/execroot`).
    pub exec_root_base: Path,
    /// `bazel`.
    pub product_name: String,
    /// `_main`.
    pub workspace_name: String,
    /// The command's parsed options.
    pub options: Arc<OptionsParser>,
    /// `env.getReporter()`.
    pub reporter: Arc<dyn ExtendedEventHandler>,
    /// The executor's bug reporter: the runtime's (`runtime.getBugReporter()`, which
    /// `WorkspaceBuilder` hands the executor factory, WorkspaceBuilder.java:132 and
    /// SequencedSkyframeExecutorFactory.java:58); the test cases give
    /// `BugReporter.defaultInstance()`, the builder's default (SequencedSkyframeExecutor.java:838).
    pub bug_reporter: Arc<dyn blaze_util::bug_report::BugReporter>,
    /// `env.getClientEnv()`.
    pub client_env: IndexMap<String, String>,
    /// `env.getRepoEnv()`.
    pub repo_env: IndexMap<String, String>,
    /// `env.getNonstrictRepoEnv()`.
    pub nonstrict_repo_env: IndexMap<String, String>,
    /// The repository precomputed values (`BazelRepositoryModule.getPrecomputedValues`; `fetch`
    /// sets the force-fetch ones).
    pub repo_precomputed: blaze_repo_rules::registration::RepoPrecomputedValues,
    /// `--keep_going`.
    pub keep_going: bool,
    /// The top-level build options of a command that analyzes (Java
    /// `runtime.createBuildOptions(request)`, set as baseline by `BuildView.update`); `None` for
    /// commands that only load (`query`).
    pub top_level_build_options: Option<BuildOptions>,
    /// The execution setup of a command that executes actions (`build`, `test`).
    pub execution: Option<crate::execution_phase::ExecutionSetup>,
    /// The server's kept graph and this command's part in it (`None`: a new graph that is
    /// dropped with the executor, as before; see [`crate::incremental`]).
    pub incremental: Option<crate::incremental::IncrementalCommand>,
    /// The executor's syscall cache, when the caller gives one (the test cases give `NO_CACHE`
    /// or their `DelegatingSyscallCache`); `None`: the workspace's, as `WorkspaceBuilder`
    /// builds it.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:706 SkyframeExecutor.<init>
    pub syscall_cache: Option<Arc<dyn blaze_vfs::syscall_cache::SyscallCache>>,
    /// The command's Skymeld decision, `env.withMergedAnalysisAndExecutionSourceOfTruth()`,
    /// made by `SkymeldModule.beforeCommand` before the sync reads it (Java: the supplier the
    /// environment hands the executor).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1790 SkyframeExecutor.setMergedSkyframeAnalysisExecutionSupplier
    pub merged_skyframe_analysis_execution: bool,
    /// The command's package locator, `env.getPackageLocator()`, which the sync installs;
    /// `None`: the sync makes it from the `PackageOptions` (the test cases).
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:261 SequencedSkyframeExecutor.sync
    pub package_locator: Option<PathPackageLocator>,
}

pub use crate::rule_class_providers::RuleClassProviders;

/// Why the executor could not be created.
#[derive(Debug, Clone, thiserror::Error)]
pub enum SkyframeExecutorCreationError {
    /// The repository setup failed without an `ExternalRepository` code: its refusal of the
    /// default repository cache for a command set up without an output user root
    /// (`blaze_repo_rules::setup`, Blaze only).
    #[error("{0}")]
    ExternalRepos(String),
    /// The repository setup failed with an `ExternalRepository` code (message and code name): a
    /// check of `BazelRepositoryModule.beforeCommand` that no module made for this command (a
    /// caller of `create` without the runtime's module; with it, the module's `beforeCommand`
    /// fails the command before any executor).
    #[error("{message}")]
    Bzlmod { message: String, code: &'static str },
    /// `setBaselineConfiguration` failed (the exec transition could not be loaded or applied).
    #[error("{}", .0.get_message())]
    InvalidConfiguration(InvalidConfigurationException),
    /// `ExecutionTool.<init>` / `prepareForExecution` failed (an `AbruptExitException`).
    #[error("{0}")]
    Execution(String),
    /// `SkyframeExecutor.handleSkyfocusVerificationSet` threw (an `AbruptExitException` with
    /// `Skyfocus.Code.NON_ACTIVE_DIRECTORIES_CHANGE`).
    #[error("{0}")]
    Skyfocus(String),
    /// `SkyframeExecutor.handleDiffs` threw the `AbruptExitException` of a stat that failed while
    /// it checked the files a diff names (the one of
    /// FileSystemValueCheckerInferringAncestors.java:216-233, `DIFF_STAT_FAILED`); its detailed
    /// exit code, displayed as its message.
    #[error("{}", .0.get_failure_detail().map_or("", |d| d.message.as_str()))]
    DiffStatFailed(blaze_util::DetailedExitCode),
    /// `SkyframeExecutor.handleDiffs` threw `InterruptedException` out of the sync: the
    /// evaluation that applies the pending invalidations before the graph scan
    /// (`applyInvalidation`) was interrupted. The exception has no message; each command that
    /// catches it reports its own text, and this one is the dispatcher's
    /// (BlazeCommandDispatcher.java:654).
    #[error("command interrupted while syncing package loading")]
    SyncInterrupted,
    /// `setBaselineConfiguration` was interrupted while it loaded the exec transition's .bzl file
    /// (Java's `InterruptedException`).
    #[error("build interrupted")]
    Interrupted,
}

/// The configuration-related state (Java: the precomputed baseline values).
struct ConfigurationState {
    client: Arc<ConfigurationEnvironment>,
}

// The methods of Java's `SkyframeExecutor` and `SequencedSkyframeExecutor` that Blaze does not need,
// by reason (query-6 classification, ~/.cache/blaze/work/query-6/executor-methods.tsv).
// PORT: skipped, Blaze injects precomputed values with Evaluator::inject / EvaluatorBuilder::inject (no RecordingDifferencer object): SequencedSkyframeExecutor.injectable
// PORT: skipped, test-only accessor of the Java executor; Blaze tests use blaze_sky_top::testing::BuildViewTestCase and the multi-command fixture: SequencedSkyframeExecutor.getDifferencerForTesting SkyframeExecutor.prepareBuildingForTestingOnly SkyframeExecutor.handleDiffsForTesting SkyframeExecutor.getRuleClassProviderForTesting SkyframeExecutor.getPackageSettingsForTesting SkyframeExecutor.getBlazeDirectoriesForTesting SkyframeExecutor.getActionExecutionStatusReporterForTesting SkyframeExecutor.clearEmittedEventStateForTesting
// PORT: skipped, test-only accessor of the Java executor; Blaze tests use blaze_sky_top::testing::BuildViewTestCase and the multi-command fixture: SkyframeExecutor.invalidateFilesUnderPathForTesting SkyframeExecutor.invalidateFilesUnderPathForTestingImpl SkyframeExecutor.getConfiguredTargetForTesting SkyframeExecutor.getEvaluationContextForTesting
// PORT: skipped, Blaze deletes with Evaluator::delete at the next command (no immediate invalidation run): SequencedSkyframeExecutor.dropConfiguredTargetsNow SkyframeExecutor.dropConfiguredTargetsNow
// PORT: skipped, SequencedSkyframeExecutor.Builder - Blaze builds the executor per command from SkyframeExecutorInputs and LoadingFunctionsConfig (blaze_sky_top skyframe_executor.rs, blaze_sky_loading skyframe_executor.rs); each builder setting is an input field there: SequencedSkyframeExecutor.builder SequencedSkyframeExecutor.Builder SequencedSkyframeExecutor.Builder.build SequencedSkyframeExecutor.Builder.setPkgFactory SequencedSkyframeExecutor.Builder.setFileSystem SequencedSkyframeExecutor.Builder.setDirectories SequencedSkyframeExecutor.Builder.setActionKeyContext SequencedSkyframeExecutor.Builder.setIgnoredSubdirectories
// PORT: skipped, SequencedSkyframeExecutor.Builder - Blaze builds the executor per command from SkyframeExecutorInputs and LoadingFunctionsConfig (blaze_sky_top skyframe_executor.rs, blaze_sky_loading skyframe_executor.rs); each builder setting is an input field there: SequencedSkyframeExecutor.Builder.setBugReporter SequencedSkyframeExecutor.Builder.setExtraSkyFunctions SequencedSkyframeExecutor.Builder.setWorkspaceStatusActionFactory SequencedSkyframeExecutor.Builder.setDiffAwarenessFactories SequencedSkyframeExecutor.Builder.setWorkspaceInfoFromDiffReceiver SequencedSkyframeExecutor.Builder.allowExternalRepositories SequencedSkyframeExecutor.Builder.setRepoContentsCachePathSupplier SequencedSkyframeExecutor.Builder.setCrossRepositoryLabelViolationStrategy
// PORT: skipped, SequencedSkyframeExecutor.Builder - Blaze builds the executor per command from SkyframeExecutorInputs and LoadingFunctionsConfig (blaze_sky_top skyframe_executor.rs, blaze_sky_loading skyframe_executor.rs); each builder setting is an input field there: SequencedSkyframeExecutor.Builder.setBuildFilesByPriority SequencedSkyframeExecutor.Builder.setActionOnIOExceptionReadingBuildFile SequencedSkyframeExecutor.Builder.setActionOnFilesystemErrorCodeLoadingBzlFile SequencedSkyframeExecutor.Builder.setShouldUseRepoDotBazel SequencedSkyframeExecutor.Builder.setSkyframeExecutorConsumerOnInit SequencedSkyframeExecutor.Builder.setSkyKeyStateReceiver SequencedSkyframeExecutor.Builder.setSyscallCache SequencedSkyframeExecutor.Builder.setGlobUnderSingleDep
// PORT: skipped, SequencedSkyframeExecutor.Builder - Blaze builds the executor per command from SkyframeExecutorInputs and LoadingFunctionsConfig (blaze_sky_top skyframe_executor.rs, blaze_sky_loading skyframe_executor.rs); each builder setting is an input field there: SequencedSkyframeExecutor.Builder.setDiffCheckNotificationOptions
// PORT: skipped, remote analysis caching, out of scope (decisions.md 2026-11-19): SkyframeExecutor.getAndIncrementAnalysisCount SkyframeExecutor.getRemoteAnalysisCachingDependenciesProvider SkyframeExecutor.setRemoteAnalysisCachingDependenciesProvider SkyframeExecutor.getRemoteAnalysisCachingState SkyframeExecutor.syncRemoteAnalysisCachingState SkyframeExecutor.invalidateWithExternalService SkyframeExecutor.isRemoteAnalysisCachingEnabled SkyframeExecutor.noteCommandStart
// PORT: ported elsewhere, in blaze_sky_exec/src/lib.rs (with the skyFunctions that take it): SkyframeExecutor.PathResolverFactoryImpl.createPathResolverForArtifactValues
// PORT: skipped, Version.minimal() - Blaze evaluators version every node from the graph version; no BaselineOptions-specific version: SkyframeExecutor.getMinimalVersionForBaselineOptionsFunction
// PORT: ported elsewhere, in blaze_sky_loading/src/skyframe_executor.rs: SkyframeExecutor.newGlobFunction
// PORT: skipped, returns null in Bazel (no .bzl inlining): SkyframeExecutor.getBzlLoadFunctionForInliningPackageAndWorkspaceNodes
// PORT: skipped, checks that the server reuses one executor; Blaze builds one per command: SkyframeExecutor.setActive SkyframeExecutor.checkActive
// PORT: skipped, the only output service besides the default is the remote one, rejected loudly (crate::unported_options): SkyframeExecutor.setOutputService
// PORT: skipped, no caller at the pin: SkyframeExecutor.wasAnalysisCacheCleared SkyframeExecutor.clearLoadedPackages SkyframeExecutor.hasDiffAwareness
// PORT: skipped, only caller is IncludeScanningModule's include-hints path (IncludeScanningModule.java:285), which Bazel never takes because getIncludeHintsFilename() returns null (IncludeScanningModule.java:90; blaze_rules includescanning/mod.rs:14-16): SkyframeExecutor.evaluateSkyKeyForExecutionSetup
// PORT: skipped, Blaze has no SkyframeBuildView object; its functions take the executor: SkyframeExecutor.BuildViewProvider.getSkyframeBuildView SkyframeExecutor.getSkyframeBuildView
// PORT: skipped, returns null in Bazel: SkyframeExecutor.getForcedSingleSourceRootIfNoExecrootSymlinkCreation
// PORT: skipped, Blaze injects precomputed values with Evaluator::inject: SkyframeExecutor.injectable
// PORT: skipped (dead-at-pin), nothing calls SkyframeExecutor.initializeConsumedArtifactsTracker at the pin (bare-name grep over src/: only its declaration, SkyframeExecutor.java:1805, which holds the one `new ConsumedArtifactsTracker()` at :1806), so the tracker is never created and its getters return null: SkyframeExecutor.getConsumedArtifactsTracker SkyframeExecutor.initializeConsumedArtifactsTracker SkyframeExecutor.getEphemeralCheckIfOutputConsumed ConsumedArtifactsTracker.<init> ConsumedArtifactsTracker.test ConsumedArtifactsTracker.unregisterOutputsAfterExecutionDone ConsumedArtifactsTracker.registerConsumedArtifact
// PORT: skipped, the event handler is passed to each evaluation (one executor per command): SkyframeExecutor.setEventBus
// PORT: skipped, empty in Bazel: SkyframeExecutor.setTopLevelConfiguration
// PORT: skipped, only caller is SkyframeBuilder (non-Skymeld execution of artifacts) - Blaze runs it through buildArtifacts (marked): SkyframeExecutor.evaluateSkyKeysWithExecution
// PORT: skipped, forwards to the build view receiver (ActionLookupValueProgressReceiver), which does not override deleted - a no-op: SkyframeExecutor.SkyframeProgressReceiver.deleted
// PORT: skipped, only feeds the SkyKeyStateReceiver profiling hook (NULL_INSTANCE in Bazel): SkyframeExecutor.SkyframeProgressReceiver.stateStarting SkyframeExecutor.SkyframeProgressReceiver.stateEnding
// PORT: skipped, the identity in Bazel (an override point): SkyframeExecutor.getPathForModifiedFileSet
// PORT: skipped, JVM only - HighWaterMarkLimiter on MemoryPressureEvent (bazel_modules.rs PORT - skipped line): SkyframeExecutor.dropUnnecessaryTemporarySkyframeState
// PORT: skipped, SkyKeyStateReceiver is a profiling hook; Bazel sets SkyKeyStateReceiver.NULL_INSTANCE: SkyframeExecutor.SkyKeyStateReceiver.computationStarted SkyframeExecutor.SkyKeyStateReceiver.computationEnded SkyframeExecutor.SkyKeyStateReceiver.evaluated
// PORT: ported elsewhere, in blaze_packages/src/build/package_factory.rs: SkyframeExecutor.SkyKeyStateReceiver.makeThreadStateReceiver
// PORT: skipped, JVM heap after System.gc() (--experimental_skyfocus_dump_post_gc_stats fails loudly in skyfocus.rs): SkyframeExecutor.getHeapSize

/// The `SkyframeExecutor` of one command.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:369 SkyframeExecutor
pub struct SkyframeExecutor {
    /// The command's top-level build options (the request's, `runtime.createBuildOptions`),
    /// given at construction; `None` for an executor that does not analyze.
    top_level_build_options: Option<Arc<BuildOptions>>,
    /// `bugReporter`, set at construction from the inputs.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:362 SkyframeExecutor.bugReporter
    bug_reporter: Arc<dyn blaze_util::bug_report::BugReporter>,
    /// `platformMappingKey`: the command's `--platform_mappings` key, set when the executor syncs
    /// the command's options.
    platform_mapping_key: Option<blaze_optdefs::fragment::platform_mapping_key::PlatformMappingKey>,
    /// `syscallCache`: the workspace's (see `SkyframeExecutor::new`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:399 SkyframeExecutor.syscallCache
    syscall_cache: Arc<dyn blaze_vfs::syscall_cache::SyscallCache>,
    /// `progressReceiver`.
    progress_receiver: Arc<crate::skyframe_progress_receiver::SkyframeProgressReceiver>,
    evaluator: Arc<Evaluator>,
    package_manager: Arc<SkyframePackageManager>,
    pkg_locator: PathPackageLocator,
    starlark_semantics: StarlarkSemantics,
    digest_function: DigestHashFunction,
    reporter: Arc<dyn ExtendedEventHandler>,
    analysis_services: Option<Arc<AnalysisServices>>,
    configuration: Option<ConfigurationState>,
    rule_class_provider: Arc<blaze_packages::native_rules::RuleClassProvider>,
    /// For `BazelLockFileModule.afterCommand`.
    workspace: PathBuf,
    output_base: PathBuf,
    lockfile_mode: blaze_bzlmod_model::LockfileMode,
    /// Whether the runtime has a `BazelLockFileModule`, whose `afterCommand` writes the
    /// lockfiles ([`Self::after_command`]). Bazel's has; the integration-test runtime of Java's
    /// `BuildIntegrationTestCase` has not (its modules do not include it), so its commands
    /// never write a lockfile.
    lockfile_module_installed: std::sync::atomic::AtomicBool,
    execution: Option<crate::execution_phase::ExecutionState>,
    /// `cyclesReporter` (`createCyclesReporter()`).
    cycles_reporter: Arc<CyclesReporter>,
    /// `topLevelArtifactContextForConflictPruning` of the request being analyzed: the requested
    /// output groups (see `skyframe_build_view::configure_targets`).
    top_level_artifact_context_for_conflict_pruning: parking_lot::Mutex<Option<Vec<String>>>,
    /// The repository module's download manager as the registries use it (Java: the
    /// `DownloadManager` `BazelRepositoryModule` hands `VendorCommand.setDownloadManager`).
    registry_fetcher: Arc<dyn blaze_bzlmod_model::registry::RegistryFetcher>,
    /// PORT: Blaze-only (decision D7). The evaluator's values and the services above hold frozen
    /// Starlark values whose heaps the build arena (`blaze_util::build_arena`) keeps: the arena
    /// is not released while this executor exists. With a graph kept between commands,
    /// `put_back` takes the graph's own lease before this one is dropped.
    _arena_lease: blaze_util::build_arena::Lease,
    /// The hold on the server's kept graph: the evaluator goes back when the executor is dropped.
    incremental: Option<crate::incremental::ExecutorHandle>,
    /// `globFunction`, whose `complete` [`Self::notify_command_complete`] calls.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:431 SkyframeExecutor.globFunction
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1004 SkyframeExecutor.newGlobFunction
    glob_function: Arc<blaze_sky_loading::globs::GlobFunction>,
    /// `deletedPackages`: the set this executor's loading functions read.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:409 SkyframeExecutor.deletedPackages
    deleted_packages: Arc<parking_lot::RwLock<std::collections::HashSet<PackageIdentifier>>>,
    /// `unnecessaryTemporaryStateDropperReceiver`, with the dropper of the evaluation in
    /// progress.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4389 SkyframeExecutor.unnecessaryTemporaryStateDropperReceiver
    unnecessary_temporary_state_dropper_receiver: Arc<SkyframeExecutorDropperReceiver>,
    /// The command's options (`AnalysisOptions` for the analysis-cache decision).
    options: Arc<OptionsParser>,
    /// The helper that sorts the files the loading functions see (internal, external, output).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:361 SkyframeExecutor.externalFilesHelper
    external_files_helper: Arc<blaze_sky_loading::file_state::ExternalFilesHelper>,
}

impl Drop for SkyframeExecutor {
    fn drop(&mut self) {
        // An executor dropped while unwinding from a panic gives nothing back: its graph may be
        // half updated (Java's server crashes on an uncaught exception).
        if let Some(handle) = self.incremental.take()
            && !std::thread::panicking()
        {
            handle
                .state()
                .clone()
                .put_back(handle, self.evaluator.clone());
        }
    }
}

/// A `Path` as the platform path an API that takes `std::path` wants: the bytes of the internal
/// string (`StringEncoding.internalToPlatform`).
fn to_std_path(p: &Path) -> PathBuf {
    PathBuf::from(
        blaze_util::string_encoding::internal_to_platform(p.get_path_string()).into_owned(),
    )
}

impl SkyframeExecutor {
    /// The server state this executor's graph belongs to (`None` for an executor made without
    /// one: tests, `--batch` without a kept graph).
    pub fn incremental_state(&self) -> Option<&Arc<crate::incremental::SkyframeIncrementalState>> {
        self.incremental.as_ref().map(|handle| handle.state())
    }

    /// `tracksStateForIncrementality()`: the server state's decision for this command
    /// (SequencedSkyframeExecutor's override); an executor without server state tracks, as the
    /// base class answers `true`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1256 SkyframeExecutor.tracksStateForIncrementality
    pub fn tracks_state_for_incrementality(&self) -> bool {
        self.incremental_state()
            .is_none_or(|state| state.tracks_state_for_incrementality())
    }

    /// `clearPlatformMappingCache()`: clears the mapping cache of the command's platform mapping
    /// value, if the graph holds one.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2458 SkyframeExecutor.clearPlatformMappingCache
    pub fn clear_platform_mapping_cache(&self) {
        let Some(platform_mapping_key) = &self.platform_mapping_key else {
            return;
        };
        let platform_mapping_value = self.evaluator.get_existing_value(&SkyKey::new(
            blaze_build_config::skyframe::PlatformMappingSkyKey(platform_mapping_key.clone()),
        ));
        if let Some(platform_mapping_value) = platform_mapping_value {
            platform_mapping_value
                .downcast_ref::<blaze_build_config::skyframe::PlatformMappingValue>()
                .expect("a PlatformMappingValue")
                .clear_mapping_cache();
        }
    }

    /// `clearSyscallCache()`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2454 SkyframeExecutor.clearSyscallCache
    pub fn clear_syscall_cache(&self) {
        self.syscall_cache.clear();
    }

    /// Notifies the executor that the command is complete (called once per command, by the
    /// command's [`notify_command_complete`] guard in blaze_runtime, as Java's
    /// `BlazeRuntime.afterCommand` does first). Returns the `SkyframeGraphStatsEvent` that
    /// `noteEvaluationsAtSameVersionMayBeFinished` posts (the caller hands it to the command's
    /// MetricsCollector, Java's subscriber).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1196 SkyframeExecutor.notifyCommandComplete
    pub fn notify_command_complete(
        &self,
    ) -> blaze_skyframe::evaluation_stats::SkyframeGraphStatsEvent {
        // try {
        // The third of Java's drains, at command end; the build drains first before execution,
        // at ExecutionTool.java:314 and :452 (reviewer finding S2-3).
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1198 SkyframeExecutor.notifyCommandComplete
        self.drain_changed_files();
        // memoizingEvaluator.noteEvaluationsAtSameVersionMayBeFinished(eventHandler): posts the
        // evaluation statistics and resets them.
        let graph_stats = self.evaluator.post_logging_stats();
        // } finally {
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1201 SkyframeExecutor.notifyCommandComplete
        self.glob_function.complete();
        self.clear_syscall_cache();
        // So that the supplier object can be GC-ed: mergedSkyframeAnalysisExecutionSupplier =
        // null. PORT: no-op: Blaze keeps that decision on the command's BuildRequest
        // (`set_merged_analysis_and_execution`), not on the executor; it ends with the command.
        self.clear_platform_mapping_cache();
        graph_stats
    }

    /// `drainChangedFiles()`: `incrementalBuildMonitor.alertListeners(eventBus)` posts a
    /// `ChangedFilesMessage` on the command's event bus (the executor's reporter), then the monitor
    /// is dropped; a second call posts nothing.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1064 SkyframeExecutor.drainChangedFiles
    pub fn drain_changed_files(&self) {
        let monitor = self
            .progress_receiver
            .incremental_build_monitor()
            .lock()
            .take();
        if let Some(monitor) = monitor {
            monitor.alert_listeners(&*self.reporter);
        }
    }

    /// `syscallCache.noteAnalysisPhaseEnded()` (after the analysis of `configureTargets`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2338 SkyframeExecutor.configureTargets
    pub fn note_analysis_phase_ended(&self) {
        self.syscall_cache.note_analysis_phase_ended();
    }

    /// The executor's `SyscallCache` (`CommandEnvironment.getSyscallCache()`).
    // Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:1067 CommandEnvironment.getSyscallCache
    /// The command's `MemoryPressureOptions` (the defaults when the command's parser does not
    /// have the class).
    // Java: com/google/devtools/build/lib/runtime/MemoryPressureModule.java:46 MemoryPressureModule.beforeCommand
    // (`env.getOptions().getOptions(MemoryPressureOptions.class)`)
    pub fn memory_pressure_options(
        &self,
    ) -> blaze_optdefs::command::memory_pressure_options::MemoryPressureOptions {
        self.options
            .get_options::<blaze_optdefs::command::memory_pressure_options::MemoryPressureOptions>()
            .unwrap_or_else(
                Options::<blaze_optdefs::command::memory_pressure_options::MemoryPressureOptions>::get_defaults,
            )
    }

    pub fn get_syscall_cache(&self) -> Arc<dyn blaze_vfs::syscall_cache::SyscallCache> {
        self.syscall_cache.clone()
    }

    /// The download manager of the repository module, as the registries use it (`vendor`
    /// downloads the registry files it vendors through it).
    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:214 BazelRepositoryModule.workspaceInit
    pub fn get_registry_fetcher(&self) -> &Arc<dyn blaze_bzlmod_model::registry::RegistryFetcher> {
        &self.registry_fetcher
    }

    /// The command's event handler (Java `SkyframeExecutor.reporter`).
    pub fn get_reporter(&self) -> &Arc<dyn ExtendedEventHandler> {
        &self.reporter
    }

    /// Builds the evaluator of the command (Java: `SkyframeExecutor` construction,
    /// `skyFunctions()`, `syncPackageLoading` / `preparePackageLoading` and, for commands that
    /// analyze, `setBaselineConfiguration`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:760 SkyframeExecutor.skyFunctions
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1127 SkyframeExecutor.init
    pub fn create(
        inputs: SkyframeExecutorInputs,
    ) -> Result<SkyframeExecutor, SkyframeExecutorCreationError> {
        Self::create_with_output_user_root(inputs, None)
    }

    /// [`SkyframeExecutor::create`] with `ServerDirectories.getOutputUserRoot()`
    /// (`--output_user_root`), under which the default repository cache lives.
    ///
    /// PORT: a separate entry point because `SkyframeExecutorInputs` is built field by field by
    /// its callers. `None` is `CommandInputs::output_user_root == None` of
    /// `blaze_repo_rules::setup`: the default cache location is derived only for the client's
    /// default output base, and the setup fails for any other output base without
    /// `--repository_cache`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:760 SkyframeExecutor.skyFunctions
    pub fn create_with_output_user_root(
        inputs: SkyframeExecutorInputs,
        output_user_root: Option<&Path>,
    ) -> Result<SkyframeExecutor, SkyframeExecutorCreationError> {
        Self::create_with_builtin_modules(inputs, output_user_root, None)
    }

    /// [`SkyframeExecutor::create_with_output_user_root`] with `ModuleFileFunction`'s built-in
    /// modules replaced (Java tests: `AnalysisMock.getBuiltinModules`, handed to the
    /// `ModuleFileFunction` of the test's executor). `None` keeps Bazel's (`bazel_tools` only).
    ///
    /// PORT: a test seam; Java constructs the test executor with the mock's SkyFunctions
    /// (`AnalysisMock.getSkyFunctions`) instead.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:760 SkyframeExecutor.skyFunctions
    pub fn create_with_builtin_modules(
        inputs: SkyframeExecutorInputs,
        output_user_root: Option<&Path>,
        builtin_modules: Option<IndexMap<String, blaze_bzlmod_model::module::NonRegistryOverride>>,
    ) -> Result<SkyframeExecutor, SkyframeExecutorCreationError> {
        Self::create_with_extra_sky_functions(inputs, output_user_root, builtin_modules, None)
    }

    /// [`SkyframeExecutor::create_with_builtin_modules`] with test SkyFunctions registered after
    /// the executor's own (Java tests: `AnalysisMock.getSkyFunctions`, handed to the test
    /// executor's `setExtraSkyFunctions`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:760 SkyframeExecutor.skyFunctions
    pub fn create_with_extra_sky_functions(
        inputs: SkyframeExecutorInputs,
        output_user_root: Option<&Path>,
        builtin_modules: Option<IndexMap<String, blaze_bzlmod_model::module::NonRegistryOverride>>,
        extra_sky_functions: Option<&dyn Fn(EvaluatorBuilder) -> EvaluatorBuilder>,
    ) -> Result<SkyframeExecutor, SkyframeExecutorCreationError> {
        Self::create_with_rule_class_providers(
            inputs,
            output_user_root,
            builtin_modules,
            extra_sky_functions,
            None,
        )
    }

    /// [`SkyframeExecutor::create_with_extra_sky_functions`] with the rule class provider
    /// replaced (Java tests: `AnalysisTestCase.useRuleClassProvider`, whose provider the test
    /// executor's `PackageFactory` and `BuildView` are built with). `None` keeps Bazel's.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:760 SkyframeExecutor.skyFunctions
    pub fn create_with_rule_class_providers(
        inputs: SkyframeExecutorInputs,
        output_user_root: Option<&Path>,
        builtin_modules: Option<IndexMap<String, blaze_bzlmod_model::module::NonRegistryOverride>>,
        extra_sky_functions: Option<&dyn Fn(EvaluatorBuilder) -> EvaluatorBuilder>,
        rule_class_providers: Option<&RuleClassProviders>,
    ) -> Result<SkyframeExecutor, SkyframeExecutorCreationError> {
        // Taken before anything that can load Starlark (see the field).
        let arena_lease = blaze_util::build_arena::lease();
        let options = &inputs.options;
        let incremental = inputs.incremental.clone();
        // SkyframeExecutor.allowExternalRepositories: the workspace's, which the state that
        // outlives commands holds. Only test harnesses create an executor without that state;
        // they get WorkspaceBuilder's default (true).
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1284 SkyframeExecutor.shouldStoreTransitivePackagesInLoadingAndAnalysis
        let store_transitive_packages = incremental
            .as_ref()
            .is_none_or(|i| i.state.allow_external_repositories());
        if let Some(incremental) = &incremental {
            incremental.state.strip_kept_graph();
        }
        let top_level_build_options_for_sync = inputs.top_level_build_options.clone();
        let executes = inputs.execution.is_some();
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2982 SkyframeExecutor.sync
        // getEffectiveStarlarkSemantics(buildLanguageOptions): the full
        // BuildLanguageOptions.toStarlarkSemantics.
        let mut starlark_semantics =
            blaze_build_config::top_level::starlark_semantics_from(options);
        // Java's StarlarkThread always counts computation steps. PORT (root's ruling of
        // 2026-12-03): Blaze compiles them in every command of a server, whose java.log shows the
        // counts (blaze_starlark::semantics::count_computation_steps_by_default), and in a
        // process that runs one command only when the count is read: `--max_computation_steps`,
        // or package metrics requested beyond the default top-10 log (`--log_top_n_packages`
        // other than 10, `--record_metrics_for_all_packages`,
        // `--experimental_publish_package_metrics_in_bep`). Counting costs about 5% of a
        // `build --nobuild` of re2.
        let package_metrics = options
            .get_options::<blaze_optdefs::misc::package_metrics_module::PackageMetricsModuleOptions>()
            .unwrap_or_else(
                Options::<blaze_optdefs::misc::package_metrics_module::PackageMetricsModuleOptions>::get_defaults,
            );
        // (`--max_computation_steps` turns counting on by itself: counts_computation_steps.)
        starlark_semantics.count_computation_steps =
            blaze_starlark::semantics::count_computation_steps_by_default()
                || package_metrics.number_of_packages_to_track != 10
                || package_metrics.enable_all_metrics
                || package_metrics.publish_package_metrics_in_bep;
        let digest_function = inputs.output_base.get_file_system().get_digest_function();

        let directories = LoadingDirectories {
            workspace: inputs.workspace.clone(),
            output_base: inputs.output_base.clone(),
            install_base: inputs.install_base.clone(),
        };
        // Bzlmod and repository fetching (Java: BazelRepositoryModule.beforeCommand and the
        // bzlmod / repository SkyFunctions).
        // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:292 BazelRepositoryModule.beforeCommand
        // (`fetchDisabled = pkgOptions != null && !pkgOptions.fetch`, for every command).
        let mut repo_precomputed = inputs.repo_precomputed.clone();
        repo_precomputed.fetch_disabled = options
            .get_options::<PackageOptions>()
            .is_some_and(|pkg_options| !pkg_options.fetch);
        let repo_options: RepositoryOptions = options
            .get_options::<RepositoryOptions>()
            .unwrap_or_else(Options::<RepositoryOptions>::get_defaults);
        let workspace_std = to_std_path(&inputs.workspace);
        let working_directory_std = to_std_path(&inputs.working_directory);
        let output_base_std = to_std_path(&inputs.output_base);
        let install_base_std = to_std_path(&inputs.install_base);
        // Java: BazelRepositoryModule.beforeCommand reads these from the command environment.
        let output_user_root_std = output_user_root.map(to_std_path);
        let common_command_options = options.get_options::<CommonCommandOptions>();
        let auth_and_tls_options = options.get_options::<AuthAndTLSOptions>();
        // Null for a command without these options (ProcessWrapper.fromCommandEnvironment).
        let local_execution_options = options.get_options::<LocalExecutionOptions>();
        let repository_functions = blaze_repo_rules::setup::prepare_repository_functions_with(
            &FetchSetup {
                workspace: &workspace_std,
                working_directory: &working_directory_std,
                output_base: &output_base_std,
                install_base: &install_base_std,
                repo_options: &repo_options,
                client_env: inputs.client_env.clone(),
                repo_env: inputs.repo_env.clone(),
                nonstrict_repo_env: inputs.nonstrict_repo_env.clone(),
                precomputed: repo_precomputed.clone(),
                reporter: inputs.reporter.clone(),
            },
            &CommandInputs {
                output_user_root: output_user_root_std.as_deref(),
                common_command_options: common_command_options.as_ref(),
                auth_and_tls_options: auth_and_tls_options.as_ref(),
                local_execution_options: local_execution_options.as_ref(),
            },
            inputs.output_base.get_file_system().clone(),
        )
        .map_err(|e| match e.code {
            // AbruptExitException(detailedExitCode(message, code)).
            Some(code) => SkyframeExecutorCreationError::Bzlmod {
                message: e.message,
                code,
            },
            None => SkyframeExecutorCreationError::ExternalRepos(e.message),
        })?;
        let mut repository_functions = repository_functions;
        if let Some(builtin_modules) = builtin_modules {
            repository_functions.bzlmod_config.builtin_modules = builtin_modules;
        }
        if let Some(incremental) = &incremental {
            // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:745 BazelRepositoryModule.getPrecomputedValues
            repository_functions
                .bzlmod_config
                .last_registry_invalidation = incremental
                .state
                .last_registry_invalidation(blaze_bzlmod::skyframe::config::clock_now());
        }
        let lockfile_mode = repository_functions.bzlmod_config.lockfile_mode;
        let registry_fetcher = repository_functions.bzlmod_config.registry_fetcher.clone();
        let external_repos: Arc<dyn blaze_sky_loading::repos::ExternalRepos> = Arc::new(
            BzlmodExternalRepos::new(blaze_repo_rules::registration::repository_fetch_function(
                repository_functions.services.clone(),
            )),
        );

        // Java: ruleClassProvider (BazelRuleClassProvider) and its BazelStarlarkEnvironment
        // (with BazelRepositoryModule's repository_rule / module_extension / tag_class).
        // PORT: for tests only. Every product caller (the info and query commands) passes the
        // runtime's set, which is built once at server startup (BlazeRuntime.java:1728). The
        // `None` path is for test harnesses that make an executor without a runtime; for them,
        // Bazel's set is built for this executor.
        let bazel_rule_class_providers;
        let rule_class_providers = match rule_class_providers {
            Some(p) => p,
            None => {
                bazel_rule_class_providers = RuleClassProviders::bazel();
                &bazel_rule_class_providers
            }
        };
        let rule_class_provider = rule_class_providers.loading.clone();
        // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:838 ConfiguredRuleClassProvider.getBazelStarlarkEnvironment
        let bazel_starlark_environment = rule_class_providers
            .get_bazel_starlark_environment()
            .clone();
        let mut loading_config = LoadingFunctionsConfig::for_bazel(
            directories.clone(),
            external_repos,
            Arc::new(LoadingFunctionsConfig::default_native_registry()),
            bazel_starlark_environment.clone(),
            rule_class_provider.clone(),
        );
        let repo_contents_cache_path = repository_functions.repo_contents_cache_path.clone();
        loading_config.repo_contents_cache_path = repo_contents_cache_path.clone();
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2999 SkyframeExecutor.sync
        // (cpuBoundSemaphore.set(getUpdatedSkyFunctionsSemaphore(options))): one instance per
        // command, shared by PACKAGE, EVAL_MACRO (SkyframeExecutor.java:835, :841) and
        // CONFIGURED_TARGET (the analysis services below).
        let cpu_bound_semaphore =
            sync_cpu_bound_semaphore(incremental.as_ref().map(|i| &*i.state), options);
        loading_config.cpu_bound_semaphore = cpu_bound_semaphore.clone();
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:833 SkyframeExecutor.skyFunctions
        // (PackageFunction.builder().setGlobbingStrategy(getGlobbingStrategy())).
        loading_config.globbing_strategy = get_globbing_strategy(
            incremental
                .as_ref()
                .is_none_or(|i| i.state.tracks_state_for_incrementality()),
        );
        // Java: syncPackageLoading(packageOptions, ...): the package path, the deleted packages
        // and --show_loading_progress, then (below) the precomputed values of
        // preparePackageLoading.
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3035 SkyframeExecutor.syncPackageLoading
        let package_options: PackageOptions = options
            .get_options::<PackageOptions>()
            .unwrap_or_else(Options::<PackageOptions>::get_defaults);
        match &inputs.package_locator {
            Some(pkg_locator) => loading_config.sync_package_loading_with_locator(
                pkg_locator.clone(),
                &package_options,
                None,
            ),
            None => loading_config.sync_package_loading(&package_options),
        }
        let pkg_locator = loading_config.pkg_locator.read().clone();
        if let Some(incremental) = &incremental {
            // Java: SkyframeExecutor.preparePackageLoading `this.tsgm.set(tsgm)`; the server's
            // externalFilesHelper.
            loading_config.tsgm = Some(incremental.tsgm.clone());
            loading_config.external_files_knowledge = incremental.state.external_files_knowledge();
            // The server's GLOBS function (SkyframeExecutor.java:805).
            loading_config.globs_function = incremental.state.globs_function();
        }
        // Java: WorkspaceBuilder.build: the workspace's SyscallCache (a DefaultSyscallCache kept
        // by the server; a new one for an executor without server state) seen through
        // `new SingleFileSystemSyscallCache(syscallCache, runtime.getFileSystem())`.
        // Java: com/google/devtools/build/lib/runtime/WorkspaceBuilder.java:114 WorkspaceBuilder.build
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:706 SkyframeExecutor.<init>
        // `this.syscallCache = syscallCache`: the builder's, which a test case sets itself.
        loading_config.syscall_cache = match &inputs.syscall_cache {
            Some(syscall_cache) => syscall_cache.clone(),
            None => {
                let default_syscall_cache: Arc<dyn blaze_vfs::syscall_cache::SyscallCache> =
                    match &incremental {
                        Some(incremental) => incremental.state.syscall_cache(),
                        None => Arc::new(blaze_vfs::syscall_cache::DefaultSyscallCache::new()),
                    };
                Arc::new(blaze_vfs::syscall_cache::SingleFileSystemSyscallCache::new(
                    default_syscall_cache,
                    directories.get_output_base().get_file_system().clone(),
                ))
            }
        };
        // Java: BazelRepositoryModule.beforeCommand
        // `repositoryFetchFunction.setSyscallCache(env.getSyscallCache())`.
        // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:296 BazelRepositoryModule.beforeCommand
        repository_functions
            .services
            .set_syscall_cache(loading_config.syscall_cache.clone());
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:707 SkyframeExecutor.<init>
        // `this.pkgFactory.setSyscallCache(this.syscallCache)`.
        loading_config
            .package_factory
            .set_syscall_cache(loading_config.syscall_cache.clone());
        let deleted_packages_for_sync = loading_config.deleted_packages.read().clone();

        // `ActionTemplateExpansionValue.key` (a static method in Java) goes through the factory
        // blaze_sky_exec installs, because its key type is that crate's. It is installed with
        // every executor, not only when execution is prepared: analysis alone can ask for a
        // template's key, as the message of an action conflict does
        // (ActionConflictException.java:262).
        // Java: com/google/devtools/build/lib/skyframe/ActionTemplateExpansionValue.java:58 ActionTemplateExpansionValue.key
        blaze_sky_exec::install_action_template_expansion_key_factory();
        let mut builder = register_bzlmod_functions(
            EvaluatorBuilder::new(),
            Arc::new(repository_functions.bzlmod_config),
        );
        builder = register_loading_functions(builder, &loading_config);
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:741 SkyframeExecutor.<init>
        // PORT: the loading functions make their helper inside `register_loading_functions`;
        // this one is made from the same configuration over the same external-files knowledge,
        // which is the state the callers of either read and note.
        let external_files_helper = Arc::new(
            blaze_sky_loading::file_state::ExternalFilesHelper::create_with_knowledge(
                loading_config.pkg_locator.clone(),
                loading_config.external_file_action,
                loading_config.directories.clone(),
                loading_config.repo_contents_cache_path.clone(),
                loading_config.external_files_knowledge.clone(),
            ),
        );
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1693 SkyframeExecutor.preparePackageLoading
        builder = inject_loading_precomputed_with_package_options(
            builder,
            &loading_config,
            starlark_semantics.clone(),
            repository_functions.repository_overrides,
            &package_options,
        );
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1600 SkyframeExecutor.setCommandId
        // (PrecomputedValue.BUILD_ID.set(injectable(), commandId)).
        // PORT: an executor outside a server command gets an empty id (its graph is its own).
        builder = blaze_sky_loading::precomputed::BUILD_ID.set(
            builder,
            incremental
                .as_ref()
                .map(|i| i.command_id.clone())
                .unwrap_or_default(),
        );
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2994 SkyframeExecutor.sync
        // var platformOptions = options.getOptions(PlatformOptions.class);
        // platformMappingKey = platformOptions != null ? platformOptions.platformMappingKey : null;
        let platform_mapping_key = options
            .get_options::<blaze_optdefs::fragment::platform_options::PlatformOptions>()
            .map(|platform_options| platform_options.platform_mapping_key.clone());
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3087 SkyframeExecutor.setActionEnv
        // (getActionEnvFromOptions(options.getOptions(CoreOptions.class))).
        builder = blaze_sky_loading::precomputed::ACTION_ENV.set(
            builder,
            get_action_env_from_options(
                options
                    .get_options::<blaze_optdefs::fragment::core_options::CoreOptions>()
                    .as_ref(),
            ),
        );
        builder = blaze_repo_rules::registration::register_repo_rules_functions(
            builder,
            repository_functions.services,
        );
        builder =
            blaze_repo_rules::registration::inject_repo_precomputed(builder, &repo_precomputed);
        builder = register_target_pattern_phase_functions(builder);
        // `dump --skyframe=value` printer of TARGET_PATTERN_PHASE.
        crate::target_pattern_phase::register_debug_print();
        crate::action_lookup_conflict_finding_function::register_debug_print();
        // Java: ProjectFilesLookupFunction (SkyFunctions.PROJECT_FILES_LOOKUP) and
        // ProjectFunction (SkyFunctions.PROJECT).
        builder = crate::project::register(builder);

        let mut analysis_services = None;
        let mut configuration = None;
        let mut execution = None;
        let mut top_level_build_options = None;
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:705 SkyframeExecutor.<init>
        let bug_reporter = inputs.bug_reporter.clone();
        if let Some(build_options) = inputs.top_level_build_options {
            // Java: done by the rule class provider's construction (subrule calls, fragment
            // Starlark values, build info files).
            blaze_rules::register::install_analysis_hooks();
            let config_directories = ConfigDirectories {
                exec_root_base: inputs.exec_root_base.clone(),
                product_name: inputs.product_name.clone(),
            };
            let services = Arc::new(AnalysisServices {
                // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:184 SkyframeBuildView.<init>
                conflict_finder: Arc::new(|| {
                    crate::execution_seam::get_checker_for_conflict_checking_mode(
                        crate::execution_seam::ConflictCheckingMode::UPON_CONFIGURED_OBJECT_CREATION,
                    )
                    .map(|finder| {
                        finder as Arc<dyn blaze_analysis::rule::action_conflict_exception::ConflictFinder>
                    })
                }),
                rule_class_provider: rule_class_providers.analysis.clone(),
                bazel_starlark_environment: bazel_starlark_environment.clone(),
                // Java: new ArtifactFactory(directories.getExecRootBase(),
                // directories.getRelativeOutputPath()).
                artifact_factory: Arc::new(ArtifactFactory::new(
                    inputs.exec_root_base.clone(),
                    &config_directories.get_relative_output_path(),
                )),
                action_key_context: Arc::new(ActionKeyContext::new()),
                starlark_semantics: Arc::new(starlark_semantics.clone()),
                directories: AnalysisDirectories {
                    workspace: inputs.workspace.clone(),
                    output_base: inputs.output_base.clone(),
                    exec_root: inputs.exec_root_base.get_child(&inputs.workspace_name),
                    workspace_name: inputs.workspace_name.clone(),
                    product_name: inputs.product_name.clone(),
                },
                main_repo_mapping: parking_lot::RwLock::new(None),
                keep_going: inputs.keep_going,
                workspace_status: std::sync::OnceLock::new(),
                workspace_status_action_factory: std::sync::OnceLock::new(),
                workspace_status_action: std::sync::OnceLock::new(),
                // Java: StandardSystemProperty.USER_NAME (the server's user.name) and
                // NetUtil.getCachedShortHostName().
                workspace_status_user_name: blaze_util::user_utils::user_name_property(),
                workspace_status_host_name: short_host_name(),
                extra_action_filter: parking_lot::RwLock::new(None),
                base_target_prerequisites_supplier: std::sync::OnceLock::new(),
                prerequisite_packages: std::sync::OnceLock::new(),
                // The command's semaphore (above).
                cpu_bound_semaphore: cpu_bound_semaphore.clone(),
                // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:144 SkyframeBuildView.enableAnalysis
                enable_analysis: std::sync::atomic::AtomicBool::new(false),
            });
            let platforms: SharedPlatformValueProvider = Arc::new(
                blaze_sky_analysis::platform::PlatformFunction::new(services.clone()),
            );
            let baseline = Arc::new(build_options);
            top_level_build_options = Some(baseline.clone());
            // Java: SkyframeExecutor.getStarlarkExecTransition loads the exec transition's .bzl
            // with BZL_LOAD (KeyForBuiltins for a file in @_builtins): through the evaluator once
            // it is built (below).
            let baseline_exec_configuration =
                blaze_build_config::skyframe::PrecomputedOptions::new(None);
            let client = Arc::new(ConfigurationEnvironment {
                directories: config_directories,
                rule_class_provider: rule_class_providers.configuration.clone(),
                starlark_semantics: Arc::new(starlark_semantics.clone()),
                package_path_roots: pkg_locator
                    .get_path_entries()
                    .iter()
                    .filter_map(|r| r.as_path().cloned())
                    .collect(),
                // What the graph holds (read once the evaluator is built, below): the baseline
                // is set by setBaselineConfiguration only.
                baseline_configuration: blaze_build_config::skyframe::PrecomputedOptions::new(None),
                baseline_exec_configuration,
                platforms,
                main_repository_mapping: Arc::new(MainRepositoryMappingFromSkyframe),
                file_lookup: Arc::new(FileValueFromSkyframe),
            });
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:882 SkyframeExecutor.skyFunctions
            // A server command's executor uses the state's factory (one per evaluator, as Java's
            // BuildConfigurationFunction instance); an executor outside the server has its own.
            builder = match &incremental {
                Some(incremental) => register_configuration_functions_with(
                    builder,
                    incremental.state.fragment_factory(),
                ),
                None => register_configuration_functions(builder),
            }
            .client(client.clone());
            // `dump --skyframe=value` printers of the analysis values.
            blaze_analysis::toolchains::dump_values::register_debug_prints();
            blaze_sky_analysis::toolchains::dump_values::register_debug_prints();
            // setBaselineConfiguration: injected once the evaluator is built and synced (below).
            // Java: SkyFunctions.FLAG_SET (FlagSetFunction), requested by Project.applySclConfig.
            builder = blaze_sky_analysis::flag_set_function::register(builder);
            // Java: SkyFunctions.PARSED_FLAGS (ParsedFlagsFunction), requested by
            // PLATFORM_MAPPING and PLATFORM (platform-based flags).
            builder = blaze_sky_analysis::parsed_flags_function::register(
                builder,
                client
                    .rule_class_provider
                    .get_fragment_registry()
                    .get_options_classes()
                    .to_vec(),
            );
            // Java: SkyFunctions.BUILD_OPTIONS_SCOPE (BuildOptionsScopeFunction), requested by
            // BUILD_CONFIGURATION_KEY for Starlark flags whose scope is not known yet.
            builder = blaze_sky_analysis::build_options_scope_function::register(builder);
            builder = blaze_sky_analysis::toolchains::register_toolchain_functions(
                builder,
                services.clone(),
            );
            builder =
                blaze_sky_analysis::configured_target_function::register_with_store_transitive_packages(
                    builder,
                    services.clone(),
                    store_transitive_packages,
                );
            // cquery --output=transitions (CqueryTransitionResolver; see the module).
            builder =
                blaze_sky_analysis::cquery_transition_resolver::register(builder, services.clone());
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:858 SkyframeExecutor.skyFunctions
            // (ASPECT, TOP_LEVEL_ASPECTS, LOAD_ASPECTS, in Java's order).
            builder = blaze_sky_analysis::aspect_function::register_with_store_transitive_packages(
                builder,
                services.clone(),
                store_transitive_packages,
            );
            builder =
                blaze_sky_analysis::toplevel_starlark_aspect_function::register_with_store_transitive_packages(
                    builder,
                    services.clone(),
                    store_transitive_packages,
                );
            builder = blaze_sky_analysis::load_aspects_function::register(builder);
            // Java: GenQueryPackageProviderFactory.GENQUERY_SCOPE (BazelRulesModule's
            // getSkyFunctions).
            builder = blaze_rules::genquery::register_sky_functions(builder);
            // Java: ActionLookupConflictFindingFunction and
            // TopLevelActionLookupConflictFindingFunction.
            builder = action_lookup_conflict_finding_function::register(builder);
            // Java: WorkspaceStatusFunction (SkyFunctions.BUILD_INFO).
            // The function's `workspaceStatusActionFactory` is the services the closure captures.
            // Java: com/google/devtools/build/lib/skyframe/WorkspaceStatusFunction.java:32 WorkspaceStatusFunction.<init>
            let status_services = services.clone();
            builder = builder
                .typed_function::<blaze_analysis::analysis_services::WorkspaceStatusKey, _>(
                    // The node has no dependency (SkyFunctions.BUILD_INFO is hermetic): it is
                    // computed once per graph. The workspace status action runs again every
                    // build because it is volatile (its ACTION_EXECUTION node depends on
                    // BUILD_ID).
                    // Java: com/google/devtools/build/lib/skyframe/WorkspaceStatusFunction.java:38 WorkspaceStatusFunction.compute
                    move |_, _env| Ok(Some(status_services.compute_workspace_status_value())),
                );
            // Java: CoverageReportFunction (SkyFunctions.COVERAGE_REPORT).
            // Java: com/google/devtools/build/lib/skyframe/CoverageReportFunction.java:38 CoverageReportFunction.<init>
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:932 SkyframeExecutor.skyFunctions
            let coverage_services = services.clone();
            builder = builder
                .typed_function::<blaze_analysis::coverage_report_value::CoverageReportKey, _>(
                    move |_, env| {
                        blaze_analysis::coverage_report_value::compute_coverage_report_value(
                            &coverage_services.action_key_context,
                            env,
                        )
                    },
                );
            if let Some(mut setup) = inputs.execution {
                // Java: CommandEnvironment's package locator path entries and
                // `--repo_contents_cache` (the sandbox mounts those under a hermetic /tmp).
                setup.config.package_path_entries = pkg_locator
                    .get_path_entries()
                    .iter()
                    .filter_map(|r| r.as_path().cloned())
                    .collect();
                setup.config.repo_contents_cache_path = repo_contents_cache_path.clone();
                let (b, state) = crate::execution_phase::prepare_execution(
                    builder,
                    setup,
                    &services,
                    inputs.reporter.clone(),
                )
                .map_err(SkyframeExecutorCreationError::Execution)?;
                builder = b;
                if let Some(incremental) = &incremental {
                    state
                        .prepared
                        .executor
                        .set_timestamp_granularity_monitor(incremental.tsgm.clone());
                }
                // Java: SkyframeExecutor.java:726 `new SkyframeActionExecutor(..., syscallCache, ...)`.
                state
                    .prepared
                    .executor
                    .set_syscall_cache(loading_config.syscall_cache.clone());
                execution = Some(state);
            }
            analysis_services = Some(services);
            configuration = Some(ConfigurationState { client });
        }

        if let Some(extra_sky_functions) = extra_sky_functions {
            builder = extra_sky_functions(builder);
        }
        // The evaluator's receiver is a delegating one whose delegate is the command's receiver,
        // set at the sync (below, before `build_evaluator` syncs).
        // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:155 SequencedSkyframeExecutor.inconsistencyReceiver
        let inconsistency_receiver = Arc::new(
            blaze_skyframe::graph_inconsistency_receiver::DelegatingGraphInconsistencyReceiver::new(
                Arc::new(blaze_skyframe::graph_inconsistency_receiver::Throwing),
            ),
        );
        let track_incremental_state = incremental
            .as_ref()
            .is_none_or(|incremental| incremental.state.tracks_state_for_incrementality());
        let inconsistency_inputs = GraphInconsistencyInputs {
            discard_analysis_cache: options
                .get_options::<blaze_optdefs::command::analysis_options::AnalysisOptions>()
                .is_some_and(|o| o.discard_analysis_cache),
            track_incremental_state,
            heuristically_drop_nodes: heuristically_drop_nodes(options, track_incremental_state),
            rewinding_enabled: rewinding_enabled(options),
        };
        // sync (:273): inconsistencyReceiver.setDelegate(getGraphInconsistencyReceiverForCommand(options)),
        // with the command's Skymeld decision (isMergedSkyframeAnalysisExecution, :1795).
        // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:261 SequencedSkyframeExecutor.sync
        inconsistency_receiver.set_delegate(get_graph_inconsistency_receiver_for_command(
            inconsistency_inputs,
            inputs.merged_skyframe_analysis_execution,
        ));
        builder = builder.graph_inconsistency_receiver(inconsistency_receiver.clone());
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3493 SkyframeExecutor.SkyframeProgressReceiver
        // PORT: installed only for a command that executes: it forwards only to the execution
        // progress receiver (see SkyframeProgressReceiver), and a receiver makes the evaluator
        // hand every node's direct deps to it.
        let mut progress_receiver =
            crate::skyframe_progress_receiver::SkyframeProgressReceiver::new(
                incremental
                    .as_ref()
                    .map(|incremental| incremental.state.action_count_by_mnemonic())
                    .unwrap_or_default(),
            );
        // The build view's conflict-check inputs outlive the command on a server
        // (`SkyframeBuildView` is the server's): every executor's receiver feeds the same state.
        if let Some(incremental) = &incremental {
            progress_receiver = progress_receiver
                .with_action_lookup_state(incremental.state.action_lookup_progress_state())
                .with_incremental_build_monitor(incremental.state.incremental_build_monitor());
        }
        let progress_receiver = Arc::new(progress_receiver.with_node_dropping(
            inconsistency_inputs.heuristically_drop_nodes,
            loading_config.globbing_strategy,
        ));
        // Over a graph kept across commands the analysis counts come from this receiver too
        // (see `skyframe_build_view::EvaluatedCounts`).
        if execution.is_some() || incremental.is_some() {
            builder = builder.progress_receiver(progress_receiver.clone());
        }
        let (evaluator, incremental_handle) = match &incremental {
            Some(incremental) => {
                let (evaluator, handle) =
                    crate::incremental::SkyframeIncrementalState::build_evaluator(
                        incremental,
                        builder,
                        crate::incremental::SyncInputs {
                            signature: crate::incremental::LoadingSignature::new(
                                options,
                                &starlark_semantics,
                                &inputs.working_directory,
                                &pkg_locator,
                            ),
                            pkg_locator: loading_config.pkg_locator.clone(),
                            deleted_packages: deleted_packages_for_sync,
                            directories: directories.clone(),
                            repo_contents_cache_path: repo_contents_cache_path.clone(),
                            options,
                            client_env: &inputs.client_env,
                            repo_env: &inputs.repo_env,
                            reporter: inputs.reporter.clone(),
                            executes,
                            top_level_build_options: top_level_build_options_for_sync,
                            progress_receiver: &progress_receiver,
                        },
                    );
                // The evaluator the sync handed back (a fallback may have built another one).
                progress_receiver.set_in_memory_graph(evaluator.in_memory_graph_handle());
                let evaluator = Arc::new(evaluator);
                incremental.state.attach(&handle, &evaluator);
                {
                    let mut skyfocus = incremental.state.skyfocus();
                    // Java has one evaluator per server: once prepareForSkyfocus asked it to
                    // remember its top-level evaluations, it does for the later commands.
                    if skyfocus.remember_top_level_evaluations {
                        evaluator.remember_top_level_evaluations(true);
                    }
                    // handleSkyfocusVerificationSet threw out of this sync (SkyframeExecutor.sync).
                    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4170 SkyframeExecutor.handleSkyfocusVerificationSet
                    if let Some(message) = skyfocus.violation.take() {
                        drop(skyfocus);
                        // The exception leaves Java's evaluator and skyfocusState as they were
                        // (nothing was invalidated): the graph is given back as an executor's
                        // drop gives it back, so the next command finds the same difference and
                        // refuses again, until `clean` (review 2026-12-03 depres-skyfocus, P2-1).
                        handle.state().clone().put_back(handle, evaluator);
                        return Err(SkyframeExecutorCreationError::Skyfocus(message));
                    }
                }
                // handleDiffs threw out of this sync (SkyframeExecutor.java:3935): the graph is
                // given back as for the Skyfocus refusal above (the failed path entry's diff was
                // neither applied nor marked processed).
                // PORT: Java's exception leaves the sync directly; Blaze hands it over through the
                // incremental state to here, the route of the Skyfocus refusal.
                if let Some(detailed_exit_code) = incremental.state.take_handle_diffs_abrupt_exit()
                {
                    handle.state().clone().put_back(handle, evaluator);
                    return Err(SkyframeExecutorCreationError::DiffStatFailed(
                        detailed_exit_code,
                    ));
                }
                // handleDiffs threw InterruptedException out of this sync (applyInvalidation,
                // SkyframeExecutor.java:4098-4099, through handleDiffs :3774-3776): the graph is
                // given back as for the two refusals above. The interrupted evaluation kept what
                // it had left to invalidate and inject, and the next command's first evaluation
                // applies it.
                // PORT: Java's exception leaves the sync directly; Blaze hands it over through the
                // incremental state to here, the route of DiffStatFailed.
                if incremental.state.take_sync_interrupted() {
                    handle.state().clone().put_back(handle, evaluator);
                    return Err(SkyframeExecutorCreationError::SyncInterrupted);
                }
                (evaluator, Some(handle))
            }
            None => {
                let evaluator = builder.build();
                progress_receiver.set_in_memory_graph(evaluator.in_memory_graph_handle());
                (Arc::new(evaluator), None)
            }
        };
        // The baseline is set by setBaselineConfiguration only, after syncPackageLoading (by
        // BuildView.update after its analysis-cache check, by InfoCommand's configuration
        // supplier, by the test cases' helpers); a new executor starts from the baseline its
        // graph holds (Java's executor keeps its precomputed values between commands).
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1537 SkyframeExecutor.setBaselineConfiguration
        if let Some(state) = &configuration {
            if let Some(baseline) = graph_precomputed(
                &evaluator,
                &blaze_build_config::skyframe::BASELINE_CONFIGURATION,
            ) {
                state.client.baseline_configuration.set(baseline);
            }
            if let Some(baseline_exec) = graph_precomputed(
                &evaluator,
                &blaze_build_config::skyframe::BASELINE_EXEC_CONFIGURATION,
            ) {
                state.client.baseline_exec_configuration.set(baseline_exec);
            }
        }
        if let Some(services) = &analysis_services {
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4598 SkyframeExecutor.BaseTargetPrerequisitesSupplierImpl
            // (`memoizingEvaluator.getExistingValue(key)`). The functions of the evaluator hold
            // the services, so the services hold the evaluator weakly.
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:855 SkyframeExecutor.skyFunctions
            // (`this::getExistingPackage` as the `PrerequisitePackageFunction`).
            let weak_for_packages = Arc::downgrade(&evaluator);
            let _ = services.prerequisite_packages.set(Arc::new(move |id| {
                let evaluator = weak_for_packages.upgrade()?;
                evaluator
                    .get_existing_value(&SkyKey::new(PackageKey::key(id.clone())))
                    .map(|v| {
                        v.downcast::<PackageValue>()
                            .unwrap_or_else(|_| panic!("PACKAGE value of {}", id))
                            .get_package()
                            .clone()
                    })
            }));
            let weak_evaluator = Arc::downgrade(&evaluator);
            let _ = services.base_target_prerequisites_supplier.set(
                blaze_analysis::base_target_prerequisites_supplier::BaseTargetPrerequisitesSupplier::new(
                    Arc::new(move |key| {
                        weak_evaluator
                            .upgrade()
                            .and_then(|evaluator| evaluator.get_existing_value(key))
                    }),
                ),
            );
        }
        let package_locator = SkyframePackageLocator {
            pkg_locator: loading_config.pkg_locator.clone(),
            deleted_packages: loading_config.deleted_packages.clone(),
            syscall_cache: loading_config.syscall_cache.clone(),
        };
        if let Some(handle) = &incremental_handle {
            handle.state().note_package_locator(&package_locator);
        }
        let deleted_packages = loading_config.deleted_packages.clone();
        let package_manager = Arc::new(SkyframePackageManager::new(
            evaluator.clone(),
            package_locator,
        ));
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3092 SkyframeExecutor.createCyclesReporter
        // The seven reporters, in Java's order.
        let cycle_reporters: Vec<Box<dyn SingleCycleReporter>> = vec![
            Box::new(TargetCycleReporter::new(package_manager.clone())),
            Box::new(
                crate::action_artifact_cycle_reporter::ActionArtifactCycleReporter::new(
                    package_manager.clone(),
                ),
            ),
            Box::new(crate::cycles_reporter::TestExpansionCycleReporter::new(
                package_manager.clone(),
            )),
            Box::new(crate::toolchain_cycle_reporters::RegisteredToolchainsCycleReporter),
            Box::new(crate::toolchain_cycle_reporters::RegisteredExecutionPlatformsCycleReporter),
            // TODO(ulfjack): The BzlLoadCycleReporter swallows previously reported cycles
            //  unconditionally! Is that intentional?
            Box::new(crate::bzlmod_cycle_reporters::BzlLoadCycleReporter),
            Box::new(crate::bzlmod_cycle_reporters::BzlmodRepoCycleReporter),
        ];
        let cycles_reporter = Arc::new(CyclesReporter::new(cycle_reporters));
        // Java: the package loader, the main repository mapping and the target pattern evaluator
        // use the executor's cyclesReporter.
        let weak_cycles_reporter: std::sync::Weak<
            dyn blaze_sky_loading::package_manager::CyclesReporterHandle,
        > = Arc::downgrade(&cycles_reporter) as _;
        package_manager.set_cycles_reporter(weak_cycles_reporter);
        Ok(SkyframeExecutor {
            glob_function: loading_config.glob_function.clone(),
            top_level_build_options,
            bug_reporter,
            platform_mapping_key,
            syscall_cache: loading_config.syscall_cache.clone(),
            progress_receiver,
            cycles_reporter,
            top_level_artifact_context_for_conflict_pruning: parking_lot::Mutex::new(None),
            evaluator,
            package_manager,
            pkg_locator,
            starlark_semantics,
            digest_function,
            reporter: inputs.reporter,
            analysis_services,
            configuration,
            rule_class_provider,
            workspace: workspace_std,
            output_base: output_base_std,
            lockfile_mode,
            lockfile_module_installed: std::sync::atomic::AtomicBool::new(true),
            execution,
            registry_fetcher,
            _arena_lease: arena_lease,
            incremental: incremental_handle,
            deleted_packages,
            unnecessary_temporary_state_dropper_receiver: Arc::new(
                SkyframeExecutorDropperReceiver::default(),
            ),
            options: inputs.options.clone(),
            external_files_helper,
        })
    }

    /// The workspace's `allowExternalRepositories` (Java reads it from
    /// `runtime.getWorkspace().doesAllowExternalRepositories()`, the value its SkyframeExecutor
    /// also holds); WorkspaceBuilder's default (true) for an executor of a test harness without
    /// the workspace's state.
    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:465 BlazeWorkspace.doesAllowExternalRepositories
    pub fn does_allow_external_repositories(&self) -> bool {
        self.incremental
            .as_ref()
            .is_none_or(|handle| handle.state().allow_external_repositories())
    }

    /// The prepared execution phase of a command that executes actions.
    pub fn get_execution(&self) -> Option<&crate::execution_phase::ExecutionState> {
        self.execution.as_ref()
    }

    /// The source roots of every package loaded by this command (Java
    /// `SkyframeBuildView` / `PackageRoots` collected from the analyzed targets' transitive
    /// packages).
    ///
    /// PORT: Java collects the transitive packages of the top-level targets; Blaze takes every
    /// package loaded in the command's evaluator (a superset: the symlink forest then also links
    /// packages only loaded for target pattern expansion).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2402 SkyframeExecutor.getPackageRoots
    pub fn get_package_roots(&self) -> IndexMap<PackageIdentifier, blaze_vfs::Root> {
        use rayon::prelude::*;
        let mut roots = self.collect_package_roots();
        roots.par_sort_by_cached_key(|a| a.0.to_string());
        roots.into_iter().collect()
    }

    /// The map of [`Self::get_package_roots`] for lookups only (Java's `ConcurrentHashMap`,
    /// whose order is not defined either).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2421 SkyframeExecutor.collectPackageRoots
    pub(crate) fn get_package_roots_for_lookup(
        &self,
    ) -> blaze_util::FastHashMap<PackageIdentifier, blaze_vfs::Root> {
        self.collect_package_roots().into_iter().collect()
    }

    fn collect_package_roots(&self) -> Vec<(PackageIdentifier, blaze_vfs::Root)> {
        use rayon::prelude::*;
        self.evaluator
            .get_done_values_of_function(PackageKey::FUNCTION)
            .into_par_iter()
            .filter_map(|(_key, value)| {
                let value = value.downcast::<PackageValue>().ok()?;
                let package = value.get_package();
                Some((
                    package.get_package_identifier().clone(),
                    package.get_source_root().clone(),
                ))
            })
            .collect()
    }

    /// Writes the workspace and hidden lockfiles from this command's evaluation (Java
    /// `BazelLockFileModule.afterCommand`, run after every command).
    // Java: com/google/devtools/build/lib/bazel/bzlmod/BazelLockFileModule.java:63 BazelLockFileModule.afterCommand
    pub fn after_command(&self) {
        if !self
            .lockfile_module_installed
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        blaze_bzlmod::skyframe::after_command(
            &self.evaluator,
            &self.workspace,
            &self.output_base,
            self.lockfile_mode,
        );
    }

    /// `SkyframeBuildView.clearAnalysisCache(topLevelTargets, topLevelAspects)` with
    /// `SkyframeExecutor.clearAnalysisCache` and `SequencedSkyframeExecutor.clearAnalysisCacheImpl`:
    /// saves memory by clearing the analysis values of this build's graph after its analysis
    /// (`--discard_analysis_cache`, or a build that does not track incremental state). The top-level
    /// targets and aspects keep what their completion needs; the next command deletes every
    /// cleared value (`should_delete_on_analysis_invalidating_change`): the server's state notes
    /// the discard now, as `discardPreExecutionCache` sets `lastAnalysisDiscarded`; the build
    /// view's flag is set when the graph is given back (`SkyframeIncrementalState::put_back`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:385 SkyframeBuildView.clearAnalysisCache
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1476 SkyframeExecutor.clearAnalysisCache
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:466 SequencedSkyframeExecutor.clearAnalysisCacheImpl
    pub fn clear_analysis_cache(
        &self,
        top_level_targets: &[ConfiguredTarget],
        top_level_aspects: &[AspectKey],
        tracks_state_for_incrementality: bool,
    ) {
        clear_analysis_cache(
            &self.evaluator,
            top_level_targets,
            top_level_aspects,
            tracks_state_for_incrementality,
        );
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1360 SkyframeExecutor.discardPreExecutionCache
        if let Some(state) = self.incremental_state() {
            state.note_pre_execution_cache_discarded();
        }
    }

    /// Records whether the runtime has a `BazelLockFileModule` (see [`Self::after_command`]).
    pub fn set_lockfile_module_installed(&self, installed: bool) {
        self.lockfile_module_installed
            .store(installed, std::sync::atomic::Ordering::SeqCst);
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2966 SkyframeExecutor.getEvaluator
    /// `skyframeExecutor.detectModifiedOutputFiles(modifiedOutputFiles, lastExecutionTimeRange,
    /// outputService.getOutputChecker(), fsvcThreads)` of `ExecutionTool.prepareForExecution`
    /// (see [`crate::incremental::SkyframeIncrementalState::detect_modified_output_files`]).
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:305 ExecutionTool.prepareForExecution
    pub fn detect_modified_output_files(&self, modified_output_files: &blaze_vfs::ModifiedFileSet) {
        let Some(handle) = &self.incremental else {
            return;
        };
        let output_checker = self
            .get_execution()
            .and_then(|state| state.config.remote.output_checker.clone());
        // outputService.getBatchStatter() (and its XattrProvider): a module's output service.
        let output_service = self
            .get_execution()
            .and_then(|state| state.config.remote.output_service.clone());
        handle.command().state.detect_modified_output_files(
            self.get_evaluator(),
            handle.command(),
            &self.options,
            modified_output_files,
            output_checker.as_deref(),
            output_service.as_ref(),
            // The executor's `syscallCache` (SequencedSkyframeExecutor.java:490).
            self.get_syscall_cache(),
        );
    }

    pub fn get_evaluator(&self) -> &Arc<Evaluator> {
        &self.evaluator
    }

    /// `externalFilesHelper`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:361 SkyframeExecutor.externalFilesHelper
    pub fn external_files_helper(
        &self,
    ) -> &Arc<blaze_sky_loading::file_state::ExternalFilesHelper> {
        &self.external_files_helper
    }

    /// `getDifferencerForTesting().getDiff(null, ...)`: the invalidated keys
    /// (`changedKeysWithoutNewValues`) and the injected keys with their new values
    /// (`changedKeysWithNewValues`) the evaluator's differencer holds for its next evaluation,
    /// taken as Java's `getDiff` takes them (the evaluator's `get_recorded_diff_for_testing`).
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:239 SequencedSkyframeExecutor.getDifferencerForTesting
    #[cfg(any(test, feature = "testing"))]
    pub fn get_recorded_diff_for_testing(
        &self,
    ) -> (
        Vec<SkyKey>,
        indexmap::IndexMap<SkyKey, blaze_skyframe::SkyValue>,
    ) {
        self.evaluator.get_recorded_diff_for_testing()
    }

    /// An `EvaluationContext` whose evaluation hands its dropper to this executor (see
    /// [`Self::drop_unnecessary_temporary_skyframe_state`]); the other fields are the defaults.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4403 SkyframeExecutor.newEvaluationContextBuilder
    pub fn new_evaluation_context(&self) -> EvaluationContext {
        EvaluationContext {
            unnecessary_temporary_state_dropper_receiver: self
                .unnecessary_temporary_state_dropper_receiver
                .clone(),
            ..EvaluationContext::default()
        }
    }

    /// Drops the temporary state of the evaluation in progress (nothing when none is).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4408 SkyframeExecutor.dropUnnecessaryTemporarySkyframeState
    pub fn drop_unnecessary_temporary_skyframe_state(&self) {
        self.unnecessary_temporary_state_dropper_receiver
            .drop_unnecessary_temporary_skyframe_state();
    }

    /// The receiver itself, for a thread that drops the state while the executor is borrowed
    /// elsewhere (the high water mark limiter).
    pub fn unnecessary_temporary_state_dropper_receiver(
        &self,
    ) -> Arc<SkyframeExecutorDropperReceiver> {
        self.unnecessary_temporary_state_dropper_receiver.clone()
    }

    /// The executor's progress receiver, whose execution progress receiver
    /// `setExecutionProgressReceiver` sets.
    pub fn get_progress_receiver(
        &self,
    ) -> &Arc<crate::skyframe_progress_receiver::SkyframeProgressReceiver> {
        &self.progress_receiver
    }

    /// The graph after evaluation (Java `SkyframeExecutorWrappingWalkableGraph.of(this)`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutorWrappingWalkableGraph.java:61 SkyframeExecutorWrappingWalkableGraph.of
    // PORT: skipped (rust-idiom), the evaluator implements WalkableGraph itself (blaze_skyframe walkable_graph.rs), so there is no QueryableGraph adapter; Java's get reads getExistingEntryAtCurrentlyEvaluatingVersion and Blaze's graph the committed snapshot, the same between evaluations: SkyframeExecutorWrappingWalkableGraph.<init> SkyframeExecutorWrappingWalkableGraph.get SkyframeExecutorWrappingWalkableGraph.getLookupHint SkyframeExecutorWrappingWalkableGraph.getBatchMap
    pub fn get_walkable_graph(&self) -> Arc<dyn WalkableGraph> {
        self.evaluator.clone()
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2749 SkyframeExecutor.getPackageManager
    pub fn get_package_manager(&self) -> &Arc<SkyframePackageManager> {
        &self.package_manager
    }

    /// Sets the packages that should be treated as deleted and ignored: the PACKAGE_LOOKUP
    /// nodes of the packages whose state changes are deleted from the graph, then the set this
    /// executor's loading functions read is replaced. Over the server's graph this is
    /// [`crate::incremental::SkyframeIncrementalState::set_deleted_packages`], which also
    /// records the set for the next command's sync.
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:373 SequencedSkyframeExecutor.setDeletedPackages
    pub fn set_deleted_packages(&self, pkgs: impl IntoIterator<Item = PackageIdentifier>) {
        if let Some(state) = self.incremental_state() {
            state.set_deleted_packages(pkgs);
            return;
        }
        let new_deleted_packages_set: std::collections::HashSet<PackageIdentifier> =
            pkgs.into_iter().collect();
        let old = self.deleted_packages.read().clone();
        crate::incremental::delete_package_lookups_of_changed(
            &self.evaluator,
            &old,
            &new_deleted_packages_set,
        );
        *self.deleted_packages.write() = new_deleted_packages_set;
    }

    /// `getPackageManager().getPackagePath()`.
    pub fn get_package_path(&self) -> &PathPackageLocator {
        &self.pkg_locator
    }

    /// `getEffectiveStarlarkSemantics(buildLanguageOptions)`.
    pub fn get_effective_starlark_semantics(&self) -> &StarlarkSemantics {
        &self.starlark_semantics
    }

    /// `getDigestFunction()`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2776 SkyframeExecutor.getDigestFunction
    pub fn get_digest_function(&self) -> DigestHashFunction {
        self.digest_function
    }

    /// The services the analysis functions share (`None` for commands that do not analyze).
    pub fn get_analysis_services(&self) -> Option<&Arc<AnalysisServices>> {
        self.analysis_services.as_ref()
    }

    /// The loading-phase rule class provider.
    pub fn get_rule_class_provider(&self) -> &Arc<blaze_packages::native_rules::RuleClassProvider> {
        &self.rule_class_provider
    }

    /// The baseline build options the graph holds (the last `setBaselineConfiguration`), if any.
    pub fn get_baseline_configuration(&self) -> Option<Arc<BuildOptions>> {
        self.configuration
            .as_ref()
            .filter(|c| c.client.baseline_configuration.is_set())
            .map(|c| c.client.baseline_configuration.get())
    }

    /// The exec baseline build options the graph holds (the last `setBaselineConfiguration`'s
    /// `adjustForExec`), if any. For the test harness (Java has no getter for it).
    #[cfg(any(test, feature = "testing"))]
    pub fn get_baseline_exec_configuration(&self) -> Option<Arc<BuildOptions>> {
        self.configuration
            .as_ref()
            .filter(|c| c.client.baseline_exec_configuration.is_set())
            .map(|c| c.client.baseline_exec_configuration.get())
    }

    /// Injects baseline values a `set_baseline_configuration` computed before, as they are (no
    /// `adjustForExec`), and sets the client's copies.
    ///
    /// PORT: Blaze only, for the test harness: a change of the loading signature makes a
    /// command start from a new graph (incremental.rs `LoadingSignature`), where Java's executor
    /// keeps its precomputed values.
    /// It goes when the Starlark semantics leave `LoadingSignature` (incremental.rs:109), that is,
    /// when a change of `PrecomputedValue.STARLARK_SEMANTICS` invalidates its dependents instead of
    /// discarding the graph.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1539 SkyframeExecutor.setBaselineConfiguration
    #[cfg(any(test, feature = "testing"))]
    pub fn reinject_baseline_configuration(
        &self,
        baseline: Arc<BuildOptions>,
        baseline_exec: Arc<BuildOptions>,
    ) {
        let state = self.configuration_state();
        blaze_build_config::skyframe::BASELINE_CONFIGURATION
            .set_on(&self.evaluator, baseline.clone());
        state.client.baseline_configuration.set(baseline);
        blaze_build_config::skyframe::BASELINE_EXEC_CONFIGURATION
            .set_on(&self.evaluator, baseline_exec.clone());
        state.client.baseline_exec_configuration.set(baseline_exec);
    }

    /// The command's top-level build options given at construction (`None`: the executor does
    /// not analyze).
    pub fn get_top_level_build_options(&self) -> Option<Arc<BuildOptions>> {
        self.top_level_build_options.clone()
    }

    /// The executor's `bugReporter` field, for the callers that hand it to `SkyframeBuildView`
    /// and to `SkyframeErrorProcessor` (Blaze only as an accessor: Java's subclasses and the
    /// executor itself read the protected field).
    pub fn get_bug_reporter(&self) -> &Arc<dyn blaze_util::bug_report::BugReporter> {
        &self.bug_reporter
    }

    /// `getActionKeyContext()`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2771 SkyframeExecutor.getActionKeyContext
    pub fn get_action_key_context(&self) -> Option<&Arc<ActionKeyContext>> {
        self.analysis_services
            .as_ref()
            .map(|s| &s.action_key_context)
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3105 SkyframeExecutor.getCyclesReporter
    pub fn get_cycles_reporter(&self) -> &CyclesReporter {
        &self.cycles_reporter
    }

    /// Returns the Starlark transition that implements the exec transition, if one is defined
    /// for this build. Else returns `None` (this build uses the Java-native exec transition).
    /// Its .bzl file is loaded through BZL_LOAD on this executor's evaluator.
    ///
    /// Only for testing: production code handles this in Bazel's analysis phase skyfunctions.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2168 SkyframeExecutor.getStarlarkExecTransition
    pub fn get_starlark_exec_transition(
        &self,
        options: &BuildOptions,
        event_handler: Arc<dyn ExtendedEventHandler>,
    ) -> Result<
        Option<Arc<blaze_build_config::starlark_transition::StarlarkDefinedConfigTransition>>,
        blaze_build_config::starlark_transition::ExecTransitionLoadError,
    > {
        get_starlark_exec_transition_with_evaluator(
            &self.evaluator,
            options,
            event_handler,
            &self.cycles_reporter,
        )
    }

    /// Sets the `TopLevelArtifactContext` (its output groups) of the request about to be
    /// analyzed, which `SkyframeBuildView.configureTargets` prunes action conflicts with.
    ///
    /// PORT: Java passes `request.getTopLevelArtifactContext()` down through `BuildView.update`
    /// (`topLevelOptions`); see `skyframe_build_view::configure_targets`.
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:216 BuildView.update
    pub fn set_top_level_artifact_context_for_conflict_pruning(&self, output_groups: Vec<String>) {
        *self.top_level_artifact_context_for_conflict_pruning.lock() = Some(output_groups);
    }

    /// The output groups set by
    /// [`SkyframeExecutor::set_top_level_artifact_context_for_conflict_pruning`].
    pub fn get_top_level_artifact_context_for_conflict_pruning(&self) -> Option<Vec<String>> {
        self.top_level_artifact_context_for_conflict_pruning
            .lock()
            .clone()
    }

    /// Checks the given action lookup values for action conflicts. Values satisfying the returned
    /// predicate are known to be transitively error-free from action conflicts or other analysis
    /// failures. [`SkyframeExecutor::reset_action_conflicts_stored_in_skyframe`] must be called
    /// after this to free memory coming from this call (and, with a graph kept between
    /// commands, so that a later build does not read these verdicts again).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2541 SkyframeExecutor.filterActionConflictsForConfiguredTargetsAndAspects
    pub fn filter_action_conflicts_for_configured_targets_and_aspects(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        keys: &[blaze_actions::ActionLookupKeyRef],
        action_conflicts: &ActionConflicts,
        top_level_artifact_context: &[String],
    ) -> Result<TopLevelActionConflictReport, Interrupted> {
        ACTION_CONFLICTS.set_on(
            &self.evaluator,
            ActionConflictsValue(Arc::new(action_conflicts.clone())),
        );
        let top_level_keys: Vec<SkyKey> =
            action_lookup_conflict_finding_function::keys(keys, top_level_artifact_context)
                .into_iter()
                .map(SkyKey::new)
                .collect();
        // This work is CPU-bound, so use the number of available processors.
        let result = self.evaluate(
            &top_level_keys,
            /* keep_going= */ true,
            /* num_threads= */
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1),
            event_handler,
        )?;
        // Remove top-level action-conflict detection values for memory efficiency. Non-top-level
        // ones are removed below. We are OK with this mini-phase being non-incremental as the
        // failure mode of action conflict is rare.
        self.evaluator.delete(|k, _| {
            k.function_name()
                == action_lookup_conflict_finding_function::TOP_LEVEL_ACTION_LOOKUP_CONFLICT_FINDING
        });
        Ok(TopLevelActionConflictReport {
            result,
            top_level_artifact_context: top_level_artifact_context.to_vec(),
        })
    }

    /// Checks the action lookup values owning the given artifacts for action conflicts.
    /// Artifacts satisfying the returned predicate are known to be transitively free from
    /// action conflicts. [`Self::filter_action_conflicts_for_configured_targets_and_aspects`]
    /// must be called before this is called in order to populate the known action conflicts.
    ///
    /// This method is only called in keep-going mode, since otherwise any known action
    /// conflicts will immediately fail the build.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2662 SkyframeExecutor.filterActionConflictsForTopLevelArtifacts
    pub fn filter_action_conflicts_for_top_level_artifacts(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        artifacts: &[blaze_actions::Artifact],
    ) -> Result<impl Fn(&blaze_actions::Artifact) -> bool + use<>, Interrupted> {
        use action_lookup_conflict_finding_function::ActionLookupConflictFindingKey;
        // This work is CPU-bound, so use the number of available processors.
        let keys: Vec<SkyKey> = artifacts
            .iter()
            .map(|a| SkyKey::new(ActionLookupConflictFindingKey::key_of_artifact(a)))
            .collect();
        let result = self.evaluate(
            &keys,
            /* keep_going= */ true,
            /* num_threads= */
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1),
            event_handler,
        )?;

        // Remove remaining action-conflict detection values immediately for memory efficiency.
        self.reset_action_conflicts_stored_in_skyframe();

        Ok(move |a: &blaze_actions::Artifact| {
            result
                .get(&ActionLookupConflictFindingKey::key_of_artifact(a))
                .is_some()
        })
    }

    /// Deletes the dirty nodes that have not been evaluated for more than
    /// `version_window_for_dirty_gc` versions (none when the graph is not kept: it is dropped
    /// with the executor).
    // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:779 SequencedSkyframeExecutor.deleteOldNodes
    pub fn delete_old_nodes(&self, version_window_for_dirty_gc: i64) {
        // if (trackIncrementalState)
        if self
            .incremental
            .as_ref()
            .is_some_and(|h| h.state().passes_graph_between_executors())
            && self.evaluator.has_evaluated()
        {
            self.evaluator.delete_dirty(version_window_for_dirty_gc);
        }
    }

    /// Actually invalidates values marked for invalidation (an empty evaluation).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4098 SkyframeExecutor.applyInvalidation
    pub fn apply_invalidation(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
    ) -> Result<(), Interrupted> {
        let _c = blaze_util::profiler::Profiler::instance().profile(
            blaze_util::profiler::ProfilerTask::INFO,
            "applyInvalidation",
        );
        self.evaluate(&[], false, default_thread_count(), event_handler)
            .map(|_| ())
    }

    /// `SkyframeExecutor.setSaltAndDeleteActionsIfChanged` on the graph kept between commands
    /// (nothing to do for an executor that does not keep its graph: it starts with none).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2066 SkyframeExecutor.setSaltAndDeleteActionsIfChanged
    pub fn set_salt_and_delete_actions_if_changed(&self, execution_salt: &str) {
        if let Some(handle) = &self.incremental {
            handle.set_salt_and_delete_actions_if_changed(&self.evaluator, execution_salt);
        }
    }

    /// Clears all action conflicts stored in skyframe that were discovered by a call to
    /// [`SkyframeExecutor::filter_action_conflicts_for_configured_targets_and_aspects`].
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2611 SkyframeExecutor.resetActionConflictsStoredInSkyframe
    pub fn reset_action_conflicts_stored_in_skyframe(&self) {
        self.evaluator.delete(|k, _| {
            k.function_name()
                == action_lookup_conflict_finding_function::ACTION_LOOKUP_CONFLICT_FINDING
        });
    }

    /// Evaluates `roots` (Java `SkyframeExecutor.evaluate(roots, keepGoing, numThreads,
    /// eventHandler)`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4368 SkyframeExecutor.evaluate
    pub fn evaluate(
        &self,
        roots: &[SkyKey],
        keep_going: bool,
        num_threads: usize,
        event_handler: Arc<dyn ExtendedEventHandler>,
    ) -> Result<EvaluationResult, Interrupted> {
        self.package_manager
            .evaluate(roots, keep_going, num_threads, event_handler)
    }

    /// Returns the build-info.txt and build-changelist.txt artifacts: evaluates the workspace
    /// status value (`WorkspaceStatusValue.BUILD_INFO_KEY`), which should already be present,
    /// unless the user didn't request any targets for analysis.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1604 SkyframeExecutor.getWorkspaceStatusArtifacts
    pub fn get_workspace_status_artifacts(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
    ) -> Result<Vec<blaze_actions::Artifact>, Interrupted> {
        // Java: com/google/devtools/build/lib/profiler/Profiler.java:864 Profiler.profile
        let _c = blaze_util::profiler::Profiler::instance().profile(
            blaze_util::profiler::ProfilerTask::INFO,
            "SkyframeExecutor.getWorkspaceStatusArtifact",
        );
        // Should already be present, unless the user didn't request any targets for analysis.
        let key = blaze_analysis::analysis_services::WorkspaceStatusKey;
        let result = self.evaluate(
            &[SkyKey::new(key)],
            /* keep_going= */ true,
            /* num_threads= */ 1,
            event_handler,
        )?;
        let value = result
            .get(&key)
            .unwrap_or_else(|| panic!("NullPointerException: WorkspaceStatusValue.BUILD_INFO_KEY"));
        Ok(vec![
            value.stable_artifact.clone(),
            value.volatile_artifact.clone(),
        ])
    }

    /// Returns the main repository's mapping, evaluating it if needed.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3420 SkyframeExecutor.getMainRepoMapping
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3415 SkyframeExecutor.getMainRepoMapping
    pub fn get_main_repo_mapping(
        &self,
        keep_going: bool,
        loading_phase_threads: usize,
        event_handler: Arc<dyn ExtendedEventHandler>,
    ) -> Result<RepositoryMapping, RepositoryMappingResolutionOrInterrupted> {
        let mapping = self.package_manager.get_main_repo_mapping(
            keep_going,
            loading_phase_threads,
            event_handler,
        )?;
        if let Some(services) = &self.analysis_services {
            *services.main_repo_mapping.write() = Some(mapping.clone());
            if let Some(handle) = &self.incremental {
                handle
                    .state()
                    .note_main_repo_mapping(&self.evaluator, &mapping);
            }
        }
        Ok(mapping)
    }

    /// Returns flag aliases from `MODULE.bazel` `flag_alias()` definitions (plus the hard-coded
    /// Python aliases), keyed by the native flag name (Java `getFlagAliases`; the bodies are
    /// `blaze_build_config::flag_aliases`). `None` when the dependency graph has errors (Java:
    /// the caller computed the main repository mapping first, which reported them).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3325 SkyframeExecutor.getFlagAliases
    pub fn get_flag_aliases(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        ensure_py_aliases: bool,
        ensure_bazel_py_aliases: bool,
    ) -> Result<Option<IndexMap<String, String>>, Interrupted> {
        let key = blaze_bzlmod::skyframe::keys::BazelDepGraphKey;
        let eval_result = self.evaluate(
            &[SkyKey::new(key)],
            false,
            default_thread_count(),
            event_handler,
        )?;
        let Some(dep_graph_value) = eval_result.get(&key) else {
            return Ok(None);
        };
        Ok(Some(
            blaze_build_config::flag_aliases::get_flag_aliases_from_dep_graph(
                &dep_graph_value,
                ensure_py_aliases,
                ensure_bazel_py_aliases,
            ),
        ))
    }

    /// Returns the already loaded package, if any.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4431 SkyframeExecutor.getExistingPackage
    pub fn get_existing_package(&self, id: &PackageIdentifier) -> Option<Arc<Package>> {
        self.evaluator
            .get_existing_value(&SkyKey::new(PackageKey::key(id.clone())))
            .map(|v| {
                v.downcast::<PackageValue>()
                    .unwrap_or_else(|_| panic!("PACKAGE value of {}", id))
                    .get_package()
                    .clone()
            })
    }

    /// The package locator of the command (Java `pkgLocator.get()`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1624 SkyframeExecutor.getPackagePathEntries
    pub fn get_package_locator(&self) -> &PathPackageLocator {
        &self.pkg_locator
    }

    /// The source root of a package whose `PackageValue` is done in the graph, else `None`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2443 SkyframeExecutor.getRootForDonePackage
    pub fn get_root_for_done_package(
        &self,
    ) -> Arc<dyn blaze_actions::actions::artifact_factory::PackageRootLookup> {
        Arc::new(DonePackageRootLookup {
            evaluator: Arc::downgrade(&self.evaluator),
        })
    }

    /// The ignored subdirectories of the main repository, as paths below the root of the file
    /// system (`IgnoredSubdirectoriesValue.withPrefix(workspace)`), when the single package path
    /// entry is the workspace; otherwise empty.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1628 SkyframeExecutor.getIgnoredPaths
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3790 SkyframeExecutor.handleDiffs
    // PORT: Java computes it when it syncs the package path (`handleDiffs`,
    // with a DiffAwarenessManager, i.e. always in a server); Blaze evaluates the value here.
    pub fn get_ignored_paths(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
    ) -> Result<blaze_sky_loading::ignored_subdirectories::IgnoredSubdirectories, Interrupted> {
        use blaze_sky_loading::ignored_subdirectories::{
            IgnoredSubdirectories, IgnoredSubdirectoriesKey,
        };
        let key = IgnoredSubdirectoriesKey::key_main();
        let result = self.evaluate(
            &[SkyKey::new(key.clone())],
            /* keep_going= */ false,
            default_thread_count(),
            event_handler,
        )?;
        let mut ignored_paths = IgnoredSubdirectories::empty();
        if let Some(value) = result.get(&key) {
            let workspace = PathFragment::create(&self.workspace.to_string_lossy());
            for path_entry in self.pkg_locator.get_path_entries() {
                // Ignored subdirectories are specified relative to the workspace root by
                // definition of .bazelignore. So, we only use ignored paths when the package
                // root is equal to the workspace path.
                if path_entry.as_path().map(Path::as_fragment) == Some(&workspace) {
                    ignored_paths = value
                        .as_ignored_subdirectories()
                        .with_prefix(&workspace.to_relative());
                }
            }
        }
        Ok(ignored_paths)
    }

    /// Evaluates the target patterns of a build (Java `loadTargetPatternsWithFilters`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3179 SkyframeExecutor.loadTargetPatternsWithFilters
    pub fn load_target_patterns_with_filters(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        target_patterns: &[String],
        relative_working_directory: &PathFragment,
        options: &LoadingOptions,
        thread_count: usize,
        keep_going: bool,
        determine_tests: bool,
    ) -> Result<TargetPatternPhaseValue, TargetPatternPhaseError> {
        self.load_target_patterns_with_filters_detailed(
            event_handler,
            target_patterns,
            relative_working_directory,
            options,
            thread_count,
            keep_going,
            determine_tests,
        )
        .map_err(TargetPatternPhaseError::from)
    }

    /// [`SkyframeExecutor::load_target_patterns_with_filters`] whose error keeps
    /// `TargetParsingException.getDetailedExitCode()`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3179 SkyframeExecutor.loadTargetPatternsWithFilters
    pub fn load_target_patterns_with_filters_detailed(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        target_patterns: &[String],
        relative_working_directory: &PathFragment,
        options: &LoadingOptions,
        thread_count: usize,
        keep_going: bool,
        determine_tests: bool,
    ) -> Result<TargetPatternPhaseValue, TargetPatternPhaseDetailedError> {
        let key = TargetPatternPhaseKey::key(
            target_patterns.to_vec(),
            relative_working_directory.clone(),
            options.compile_one_dependency,
            options.build_tests_only,
            determine_tests,
            options.build_tag_filter_list.clone(),
            options.build_manual_tests,
            options.expand_test_suites,
            Some(TestFilter::for_options(options)),
        );
        self.get_target_pattern_phase_value(
            event_handler,
            target_patterns,
            thread_count,
            keep_going,
            key,
        )
    }

    /// Loads the given target patterns without applying any filters (such as removing non-test
    /// targets if `--build_tests_only` is set).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3156 SkyframeExecutor.loadTargetPatternsWithoutFilters
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2075 SkyframeExecutor.targetPatterns
    pub fn load_target_patterns_without_filters(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        target_patterns: &[String],
        relative_working_directory: &PathFragment,
        thread_count: usize,
        keep_going: bool,
    ) -> Result<TargetPatternPhaseValue, TargetPatternPhaseError> {
        // Java: com/google/devtools/build/lib/skyframe/TargetPatternPhaseValue.java:172 TargetPatternPhaseValue.keyWithoutFilters
        let key = TargetPatternPhaseKey::key(
            target_patterns.to_vec(),
            relative_working_directory.clone(),
            false,
            false,
            false,
            Vec::new(),
            false,
            false,
            None,
        );
        self.get_target_pattern_phase_value(
            event_handler,
            target_patterns,
            thread_count,
            keep_going,
            key,
        )
        .map_err(TargetPatternPhaseError::from)
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3202 SkyframeExecutor.getTargetPatternPhaseValue
    fn get_target_pattern_phase_value(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        target_patterns: &[String],
        thread_count: usize,
        keep_going: bool,
        key: TargetPatternPhaseKey,
    ) -> Result<TargetPatternPhaseValue, TargetPatternPhaseDetailedError> {
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3210 SkyframeExecutor.getTargetPatternPhaseValue
        event_handler.post(Arc::new(
            blaze_sky_loading::package_progress_receiver::LoadingPhaseStartedEvent::new(
                &blaze_sky_loading::package_progress_receiver::PACKAGE_PROGRESS,
            ),
        ));
        // PORT: skipped, posted with no subscriber in Bazel 9.3.2: TargetParsingPhaseTimeEvent.<init>, TargetParsingPhaseTimeEvent.getTimeInMs
        // PORT: TargetParsingPhaseTimeEvent feeds the build metrics; the command measures the
        // phase itself (blaze_runtime).
        let sky_key = SkyKey::new(key.clone());
        let eval_result = self
            .evaluate(
                std::slice::from_ref(&sky_key),
                keep_going,
                thread_count,
                event_handler.clone(),
            )
            .map_err(|_| TargetPatternPhaseDetailedError::Interrupted)?;
        self.try_throw_target_parsing_exception(
            &event_handler,
            target_patterns,
            &sky_key,
            &eval_result,
        )?;
        Ok(eval_result
            .get(&key)
            .expect("TARGET_PATTERN_PHASE value without error")
            .as_ref()
            .clone())
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3217 SkyframeExecutor.tryThrowTargetParsingException
    fn try_throw_target_parsing_exception(
        &self,
        event_handler: &Arc<dyn ExtendedEventHandler>,
        target_patterns: &[String],
        key: &SkyKey,
        eval_result: &EvaluationResult,
    ) -> Result<(), TargetPatternPhaseDetailedError> {
        if eval_result.has_error() {
            let error_info = eval_result
                .get_error(key)
                .unwrap_or_else(|| panic!("NullPointerException: no error for {:?}", key));
            let exc = if !error_info.get_cycle_info().is_empty() {
                let exc = TargetParsingException::new(
                    "cycles detected during target parsing",
                    TargetPatternsCode::Cycle,
                );
                self.cycles_reporter
                    .report_cycles(error_info.get_cycle_info(), key, event_handler);
                // Fallback: we don't know which patterns failed, specifically, so we report the
                // entire set as being in error.
                event_handler.post(Arc::new(PatternExpandingError::failed(
                    target_patterns.to_vec(),
                    exc.get_message(),
                )));
                let detailed_exit_code = target_parsing_detailed_exit_code(&exc);
                TargetPatternPhaseDetailedError::TargetParsing {
                    exception: exc,
                    detailed_exit_code,
                }
            } else {
                construct_no_cycle_target_parsing_exception(
                    event_handler.as_ref(),
                    target_patterns,
                    error_info,
                )
            };
            return Err(exc);
        }
        Ok(())
    }

    // -----------------------------------------------------------------------------------------
    // Configurations.

    fn configuration_state(&self) -> &ConfigurationState {
        self.configuration
            .as_ref()
            .expect("IllegalStateException: the command does not configure targets")
    }

    /// The shared body of `createBuildConfigurationKey` and `getConfiguration`.
    /// `wrap_any_exception`: `createBuildConfigurationKey` wraps every exception that is not an
    /// `InvalidConfigurationException` ("so wrap it and throw"); `getConfiguration` treats one
    /// as an unknown error.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2204 SkyframeExecutor.createBuildConfigurationKey
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2107 SkyframeExecutor.getConfiguration
    fn evaluate_configuration<K: Key + Clone>(
        &self,
        key: K,
        keep_going: bool,
        wrap_any_exception: bool,
        event_handler: Arc<dyn ExtendedEventHandler>,
    ) -> Result<Arc<K::Value>, InvalidConfigurationException> {
        let sky_key = SkyKey::new(key.clone());
        let result = self.evaluate_sky_keys(
            event_handler.clone(),
            std::slice::from_ref(&sky_key),
            keep_going,
        );
        if let Some(v) = result.get(&key) {
            return Ok(v);
        }
        let (first_error_key, error) = &result.error_map()[0];
        if let Some(e) = error.exception_as::<ConfigurationError>() {
            return Err(match e {
                ConfigurationError::InvalidConfiguration(e) => e.clone(),
                other => InvalidConfigurationException::with_code(
                    other.to_string(),
                    "PLATFORM_MAPPING_EVALUATION_FAILURE",
                ),
            });
        }
        // Java: case DetailedException detailedException ->
        //     throw new InvalidConfigurationException(detailedException.getDetailedExitCode(), e);
        // PORT: ToolchainExceptions (a bad --host_platform / --platforms target) are asked
        // first, in the form their wrapper's code needs; the other DetailedExceptions follow
        // (`detailed_exception_failure_detail`, below). A ToolchainException's detailed exit
        // code is its cause's when the cause is a DetailedException
        // (`ToolchainException.getDetailedExitCode`): a platform whose package could not be
        // loaded because a remote file was evicted gives `Filesystem.REMOTE_FILE_EVICTED` (exit
        // code 39), which the dispatcher retries. Otherwise the wrapper carries the Toolchain code
        // as `Toolchain.<CODE>` (see invalid_configuration_detailed_exit_code).
        // Java: com/google/devtools/build/lib/skyframe/toolchains/ToolchainException.java:51 ToolchainException.getDetailedExitCode
        if !wrap_any_exception
            && let Some(e) = error.exception_as::<blaze_analysis::toolchains::ToolchainException>()
        {
            let detailed_exit_code =
                blaze_sky_analysis::dependency_resolver::toolchain_exception_detailed_exit_code(e);
            let own_code = format!("Toolchain.{}", e.get_detailed_code());
            return Err(match detailed_exit_code.code {
                blaze_packages::exceptions::FailureCode::Other(name) if name == own_code => {
                    InvalidConfigurationException::with_code(
                        e.get_message(),
                        toolchain_code_of_invalid_configuration(e.get_detailed_code()),
                    )
                }
                blaze_packages::exceptions::FailureCode::Other(name) => {
                    InvalidConfigurationException::with_wrapped_failure_code(e.get_message(), name)
                        .with_detail_message(detailed_exit_code.message)
                }
                blaze_packages::exceptions::FailureCode::PackageLoading(code) => {
                    InvalidConfigurationException::with_package_loading_code(
                        e.get_message(),
                        code as i32,
                    )
                    .with_detail_message(detailed_exit_code.message)
                }
            });
        }
        // The same `DetailedException` case for an `ExternalDepsException` (for example a
        // repository mapping error of the main repository): its ExternalDeps code is kept.
        if !wrap_any_exception
            && let Some(e) = error
                .exception_as::<blaze_bzlmod_model::external_deps_exception::ExternalDepsException>(
                )
        {
            let code_name =
                blaze_protos::failure_details::external_deps::Code::try_from(e.get_code().number())
                    .unwrap_or_else(|_| {
                        panic!(
                            "IllegalArgumentException: ExternalDeps.Code {:?}",
                            e.get_code()
                        )
                    })
                    .as_str_name();
            return Err(InvalidConfigurationException::with_wrapped_failure_code(
                e.get_message(),
                format!("ExternalDeps.{code_name}"),
            ));
        }
        // Java's `case DetailedException` for every other class: the cause's detailed exit code
        // in an InvalidConfigurationException with the cause's message
        // (InvalidConfigurationException.java:62). The classes are those of
        // `skyframe_error_processor::detailed_exception_failure_detail` (its contract lists them);
        // any other exception falls to the cycle check and the IllegalStateException below.
        if !wrap_any_exception
            && let Some(e) = error.get_exception()
            && let Some(failure_detail) =
                crate::skyframe_error_processor::detailed_exception_failure_detail(e)
        {
            let detailed_exit_code = blaze_packages::exceptions::DetailedExitCode::from_util(
                &blaze_util::DetailedExitCode::of(failure_detail),
            );
            let message = e.to_string();
            let wrapped = match detailed_exit_code.code {
                blaze_packages::exceptions::FailureCode::PackageLoading(code) => {
                    InvalidConfigurationException::with_package_loading_code(
                        message.clone(),
                        code as i32,
                    )
                }
                blaze_packages::exceptions::FailureCode::Other(name) => {
                    InvalidConfigurationException::with_wrapped_failure_code(message.clone(), name)
                }
            };
            return Err(if detailed_exit_code.message == message {
                wrapped
            } else {
                wrapped.with_detail_message(detailed_exit_code.message)
            });
        }
        if wrap_any_exception {
            // Wrap exceptions related to loading.
            let no_such_thing = error
                .exception_as::<blaze_packages::exceptions::NoSuchThingException>()
                .map(|e| (e.get_message(), e.get_detailed_exit_code()))
                .or_else(|| {
                    error
                        .exception_as::<blaze_packages::exceptions::NoSuchPackageException>()
                        .map(|e| (e.get_message(), e.get_detailed_exit_code()))
                })
                .or_else(|| {
                    error
                        .exception_as::<blaze_packages::exceptions::NoSuchTargetException>()
                        .map(|e| (e.to_string(), e.get_detailed_exit_code()))
                });
            if let Some((message, detailed_exit_code)) = no_such_thing {
                return Err(match detailed_exit_code.code {
                    blaze_packages::exceptions::FailureCode::PackageLoading(code) => {
                        InvalidConfigurationException::with_package_loading_code(
                            message,
                            code as i32,
                        )
                    }
                    blaze_packages::exceptions::FailureCode::Other(other) => {
                        InvalidConfigurationException::with_wrapped_failure_code(message, other)
                    }
                });
            }
        }
        if wrap_any_exception && let Some(e) = error.get_exception() {
            // If we get here, e is non-null but not an InvalidConfigurationException, so wrap it
            // and throw (a toolchain or platform lookup error, ...).
            return Err(InvalidConfigurationException::with_code(
                e.to_string(),
                "PLATFORM_MAPPING_EVALUATION_FAILURE",
            ));
        }
        if error.get_exception().is_none() && !error.get_cycle_info().is_empty() {
            self.cycles_reporter.report_cycles(
                error.get_cycle_info(),
                first_error_key,
                &event_handler,
            );
            return Err(InvalidConfigurationException::with_code(
                "cannot load build configuration because of this cycle",
                "CYCLE",
            ));
        }
        panic!(
            "IllegalStateException: Unknown error during configuration creation evaluation: {:?}",
            error.get_exception()
        );
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2113 SkyframeExecutor.createBuildConfigurationKey
    pub fn create_build_configuration_key(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        build_options: Arc<BuildOptions>,
    ) -> Result<BuildConfigurationKey, InvalidConfigurationException> {
        Ok(self
            .evaluate_configuration(
                BuildConfigurationKeyValueKey::create(build_options),
                false,
                true,
                event_handler,
            )?
            .as_ref()
            .clone())
    }

    /// Returns the configuration corresponding to the given set of build options.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1903 SkyframeExecutor.getConfiguration
    pub fn get_configuration(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        build_options: Arc<BuildOptions>,
        keep_going: bool,
    ) -> Result<Arc<BuildConfigurationValue>, InvalidConfigurationException> {
        self.configuration_state();
        // Prepare the Skyframe inputs.
        let build_configuration_key =
            self.create_build_configuration_key(event_handler.clone(), build_options)?;
        // Skyframe-evaluate the configurations and throw errors if any.
        self.evaluate_configuration(build_configuration_key, keep_going, false, event_handler)
    }

    /// Returns the configuration of an already mapped key (Java `getConfiguration(eventHandler,
    /// configurationKey)`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2092 SkyframeExecutor.getConfiguration
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2143 SkyframeExecutor.getConfigurations
    /// `Uninterruptibles.callUninterruptibly(callable)` of `evaluateSkyKeys`: runs `call` with
    /// the command thread's interrupt status cleared (Java: an `InterruptedException` clears it,
    /// and the call is retried until it returns), then interrupts the thread again if it was or
    /// became interrupted. The evaluator's interrupt flag follows the thread's.
    // Java: com/google/devtools/build/lib/concurrent/Uninterruptibles.java:30 Uninterruptibles.callUninterruptibly
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2260 SkyframeExecutor.evaluateSkyKeys
    pub(crate) fn call_uninterruptibly<T>(&self, call: impl Fn() -> Result<T, Interrupted>) -> T {
        call_uninterruptibly_on(self.get_evaluator(), call)
    }

    /// Evaluates the given sky keys, blocks, and returns their evaluation results; `keep_going`
    /// as given (Java's two-argument form passes false). Uninterruptible
    /// ([`Self::call_uninterruptibly`]); analysis is enabled for the evaluation
    /// ([`EnableAnalysisScope`]), and the evaluation holds the value lookup lock.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2251 SkyframeExecutor.evaluateSkyKeys
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2259 SkyframeExecutor.evaluateSkyKeys
    pub fn evaluate_sky_keys(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        sky_keys: &[SkyKey],
        keep_going: bool,
    ) -> EvaluationResult {
        self.call_uninterruptibly(|| {
            let _closer = EnableAnalysisScope::new(self);
            // synchronized (valueLookupLock) (SkyframeExecutor.java:2270)
            let _lock = self.package_manager.value_lookup_lock();
            self.evaluate(
                sky_keys,
                keep_going,
                default_thread_count(),
                event_handler.clone(),
            )
        })
    }

    pub fn get_configuration_for_key(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        key: &BuildConfigurationKey,
    ) -> Option<Arc<BuildConfigurationValue>> {
        // Java evaluates the key even when its node is done (`evaluateSkyKeys`): a top-level
        // evaluation (Skyfocus remembers it as a root) that replays the node's events.
        // `(BuildConfigurationValue) evaluateSkyKeys(eventHandler, ImmutableList.of(key))
        // .get(key)`: null for an error.
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2092 SkyframeExecutor.getConfiguration
        let sky_key = SkyKey::new(key.clone());
        let result = self.evaluate_sky_keys(
            event_handler,
            std::slice::from_ref(&sky_key),
            /* keep_going= */ false,
        );
        result.get(key)
    }

    /// Asks the Skyframe evaluator to build a `BuildConfigurationValue`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1894 SkyframeExecutor.createConfiguration
    pub fn create_configuration(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        build_options: Arc<BuildOptions>,
        keep_going: bool,
    ) -> Result<Arc<BuildConfigurationValue>, InvalidConfigurationException> {
        let top_level_target_config =
            self.get_configuration(event_handler.clone(), build_options, keep_going)?;
        // ErrorSensingEventHandler
        let sensing = ErrorSensing {
            delegate: event_handler.as_ref(),
            has_errors: std::sync::atomic::AtomicBool::new(false),
        };
        top_level_target_config.report_invalid_options(&sensing);
        if sensing.has_errors.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(InvalidConfigurationException::with_code(
                "Build options are invalid",
                "INVALID_BUILD_OPTIONS",
            ));
        }
        Ok(top_level_target_config)
    }

    /// `setBaselineConfiguration(targetOptions, eventHandler)`.
    ///
    /// Injects the precomputed values, which invalidates the configurations computed from the
    /// previous baseline (the functions that read it depend on them), and sets the client's
    /// copies (read outside Skyframe).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1537 SkyframeExecutor.setBaselineConfiguration
    pub fn set_baseline_configuration(
        &self,
        target_options: &BuildOptions,
        event_handler: Arc<dyn ExtendedEventHandler>,
    ) -> Result<(), AdjustForExecError> {
        let state = self.configuration_state();
        // Both values are set and the exec baseline is computed again on every call: the exec
        // transition may have changed with the same options. An equal value dirties nothing
        // (`Evaluator::inject`).
        let baseline = Arc::new(target_options.clone());
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1539 SkyframeExecutor.setBaselineConfiguration
        // (BASELINE_CONFIGURATION first: the evaluation of adjustForExec runs with it injected,
        // and an exec transition that fails to load leaves it set).
        blaze_build_config::skyframe::BASELINE_CONFIGURATION
            .set_on(&self.evaluator, baseline.clone());
        state.client.baseline_configuration.set(baseline.clone());
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1544 SkyframeExecutor.adjustForExec
        let baseline_exec = adjust_for_exec_with_evaluator(
            &self.evaluator,
            &baseline,
            event_handler,
            &self.cycles_reporter,
        )?;
        let baseline_exec = Arc::new(baseline_exec);
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1540 SkyframeExecutor.setBaselineConfiguration
        blaze_build_config::skyframe::BASELINE_EXEC_CONFIGURATION
            .set_on(&self.evaluator, baseline_exec.clone());
        state.client.baseline_exec_configuration.set(baseline_exec);
        Ok(())
    }

    /// `SkyframeBuildView`'s `largestTopLevelKeySetCheckedForConflicts` and
    /// `foundActionConflictInLatestCheck`: the server's, or a fresh build view's for an executor
    /// whose graph is its own (one build per graph).
    pub fn conflict_checking_state(&self) -> crate::skyframe_build_view::ConflictCheckingState {
        match &self.incremental {
            Some(handle) => handle.conflict_checking_state(),
            None => Default::default(),
        }
    }

    /// Updates the fields of [`Self::conflict_checking_state`]; without a server they are
    /// dropped with the executor (no later build reads them).
    pub fn update_conflict_checking_state(
        &self,
        update: impl FnOnce(&mut crate::skyframe_build_view::ConflictCheckingState),
    ) {
        if let Some(handle) = &self.incremental {
            handle.update_conflict_checking_state(update);
        }
    }

    /// The analysis-cache decision of `BuildView.update` for a server that keeps its graph:
    /// `SkyframeBuildView.shouldDiscardAnalysisCache` (Java's message) and the discard of
    /// `setConfiguration` (see [`crate::incremental::SkyframeIncrementalState::set_configuration`]).
    /// Nothing for an executor whose graph is its own.
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:273 BuildView.update
    pub fn should_discard_analysis_cache(
        &self,
        target_options: &BuildOptions,
        event_handler: &dyn EventHandler,
    ) -> Result<(), InvalidConfigurationException> {
        let Some(handle) = &self.incremental else {
            return Ok(());
        };
        let analysis_options = self
            .options
            .get_options::<blaze_optdefs::command::analysis_options::AnalysisOptions>()
            .unwrap_or_else(
                Options::<blaze_optdefs::command::analysis_options::AnalysisOptions>::get_defaults,
            );
        handle
            .state()
            .should_discard_analysis_cache(
                event_handler,
                target_options,
                analysis_options.max_config_changes_to_show,
                analysis_options.allow_analysis_cache_discards,
                &self
                    .analysis_services
                    .as_ref()
                    .expect("an executor that analyzes has its analysis services")
                    .rule_class_provider,
            )
            .map_err(|message| {
                InvalidConfigurationException::with_code(
                    message,
                    "CONFIGURATION_DISCARDED_ANALYSIS_CACHE",
                )
            })
    }

    /// `skyframeBuildView.setConfiguration(topLevelConfig, targetOptions,
    /// shouldDiscardAnalysisCache)` for a server that keeps its graph: applies the decision of
    /// [`Self::should_discard_analysis_cache`] (see
    /// [`crate::incremental::SkyframeIncrementalState::set_configuration`]). Nothing for an
    /// executor whose graph is its own.
    // Java: com/google/devtools/build/lib/analysis/BuildView.java:347 BuildView.update
    pub fn set_configuration(&self, target_options: &BuildOptions) {
        if let Some(handle) = &self.incremental {
            handle
                .state()
                .set_configuration(&self.evaluator, target_options);
        }
    }

    /// `SkyframeBuildView.getEvaluatedCounts` and the action counts: from the progress receiver
    /// when the graph may hold nodes of earlier commands, otherwise from a sweep over the graph.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:197 SkyframeBuildView.getEvaluatedCounts
    pub fn get_evaluated_counts(
        &self,
        time_in_ms: i64,
    ) -> crate::build_view::AnalysisPhaseCompleteStats {
        if self.incremental.is_some() {
            self.progress_receiver
                .evaluated_counts()
                .to_stats(time_in_ms)
        } else {
            crate::skyframe_build_view::get_evaluated_counts(&self.evaluator, time_in_ms)
        }
    }

    /// [`SkyframeExecutor::get_evaluated_counts`] as a value that does not borrow the executor:
    /// `SkyframeBuildView.analysisFinishedCallback` reads the counters on an evaluator thread,
    /// when the analysis of the last top-level key concluded.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:197 SkyframeBuildView.getEvaluatedCounts
    pub fn evaluated_counts_supplier(
        &self,
    ) -> Arc<dyn Fn(i64) -> crate::build_view::AnalysisPhaseCompleteStats + Send + Sync> {
        let incremental = self.incremental.is_some();
        let progress_receiver = self.progress_receiver.clone();
        let evaluator = self.evaluator.clone();
        Arc::new(move |time_in_ms| {
            if incremental {
                progress_receiver.evaluated_counts().to_stats(time_in_ms)
            } else {
                crate::skyframe_build_view::get_evaluated_counts(&evaluator, time_in_ms)
            }
        })
    }

    /// `SkyframeBuildView.resetProgressReceiver` (`BuildView.update`).
    pub fn reset_progress_receiver(&self) {
        self.progress_receiver.reset_evaluated_counts();
    }

    /// The keys of every configuration computed so far.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2153 SkyframeExecutor.getTransitiveConfigurationKeys
    pub fn get_transitive_configuration_keys(&self) -> Vec<SkyKey> {
        self.evaluator
            .get_all_keys_for_testing()
            .into_iter()
            .filter(|key| key.function_name() == BuildConfigurationKey::FUNCTION)
            .filter(|key| self.evaluator.get_existing_value(key).is_some())
            .collect()
    }

    // -----------------------------------------------------------------------------------------
    // Analysis.

    /// Configures a given set of configured targets.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2317 SkyframeExecutor.configureTargets
    pub fn configure_targets(
        &self,
        event_handler: Arc<dyn ExtendedEventHandler>,
        label_to_target_map: &IndexMap<Label, Target>,
        configured_target_keys: &[ConfiguredTargetKey],
        top_level_aspect_keys: &[TopLevelAspectsKey],
        keep_going: bool,
        executors: &dyn blaze_util::concurrent::quiescing_executors::QuiescingExecutors,
    ) -> Result<ConfigureTargetsResult, Interrupted> {
        // PORT: ConfigurationPhaseStartedEvent(configuredTargetProgress) hands the UI the
        // progress receiver, which is process-wide here
        // (blaze_sky_analysis::analysis_progress_receiver::ANALYSIS_PROGRESS).
        // Iterables.concat(configuredTargetKeys, topLevelAspectKeys)
        let keys: Vec<SkyKey> = configured_target_keys
            .iter()
            .cloned()
            .map(SkyKey::new)
            .chain(top_level_aspect_keys.iter().cloned().map(SkyKey::new))
            .collect();
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2328 SkyframeExecutor.configureTargets
        let evaluation_context = EvaluationContext {
            parallelism: usize::try_from(executors.analysis_parallelism())
                .expect("a positive analysis parallelism"),
            executor: Some(executors.get_analysis_executor()),
            unnecessary_temporary_state_dropper_receiver: self
                .unnecessary_temporary_state_dropper_receiver
                .clone(),
            ..analysis_evaluation_context(keep_going, event_handler.clone())
        };
        let result = self.get_evaluator().evaluate(&keys, &evaluation_context)?;
        self.note_analysis_phase_ended();

        let mut targets_with_configuration: Vec<TargetAndConfiguration> = Vec::new();
        let mut configured_targets: Vec<ConfiguredTarget> = Vec::new();
        let graph = self.get_walkable_graph();
        for key in configured_target_keys {
            let Some(value) = result.get(key) else {
                continue;
            };
            let configured_target = value.get_configured_target().clone();
            // ImmutableSet.Builder: configured targets are deduplicated.
            if !configured_targets.iter().any(|ct| {
                ct.get_lookup_key()
                    .0
                    .key_equals(&*configured_target.get_lookup_key().0)
            }) {
                configured_targets.push(configured_target.clone());
            }

            let target = label_to_target_map
                .get(key.get_label())
                .cloned()
                .unwrap_or_else(|| panic!("NullPointerException: {}", key.get_label()));
            let configuration = get_configuration_from_graph(
                &*graph,
                configured_target.get_configuration_key().as_ref(),
            );
            targets_with_configuration.push(TargetAndConfiguration::new(
                target.clone(),
                configuration.clone(),
            ));
            // eventHandler.post(new TargetConfiguredEvent(target, configuration)): here, right
            // after the evaluation, also when the analysis then fails on an action conflict.
            // PORT: the event's class lives in blaze_bep; the command's build event stream
            // converts this one (as the one of the merged phase), which also carries what the
            // target's TargetCompleteEvent reads: the configured target and the target of its
            // `getLabel()` (an alias's actual target).
            // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2358 SkyframeExecutor.configureTargets
            let actual_label = configured_target.get_label();
            let actual_target = if target.get_label() == &actual_label {
                target.clone()
            } else {
                self.get_existing_package(actual_label.get_package_identifier())
                    .and_then(|p| p.get_targets().get(actual_label.get_name()).cloned())
                    .unwrap_or_else(|| panic!("NullPointerException: target {actual_label}"))
            };
            event_handler.post(Arc::new(crate::build_view::TopLevelTargetConfiguredEvent {
                target,
                configuration,
                configured_target: Some(configured_target.clone()),
                actual_target: Some(actual_target),
            }));
        }

        // ImmutableMap.Builder<AspectKey, ConfiguredAspect>
        let mut aspects: IndexMap<AspectKey, Arc<AspectValue>> = IndexMap::new();
        for key in top_level_aspect_keys {
            let Some(value) = result.get(key) else {
                continue; // Skip aspects that couldn't be applied to targets.
            };
            // The ConfiguredTargetKey in the AspectKey will vary from the TopLevelAspectKey's
            // ConfiguredTargetKey due to rule transitions. See the implementation in
            // ToplevelStarlarkAspectFunction#getConfiguredTargetKey().
            // Keep this logic in-sync with BuildDriverFunction#announceTopLevelAspectAnalyzed(),
            // which is the corresponding skymeld (merged analysis+execution) codepath.
            let Some(first_aspect_key) = value.get_top_level_aspects_map().keys().next() else {
                continue;
            };
            let transitioned_key = first_aspect_key.get_base_configured_target_key().clone();
            let aspect_count = value.get_top_level_aspects_map().len() as i32;
            event_handler.post(Arc::new(ToplevelAspectsIdentifiedEvent {
                configured_target_key: transitioned_key,
                aspect_count,
            }));
            for (aspect_key, aspect_value) in value.get_top_level_aspects_map() {
                // ImmutableMap.Builder.buildOrThrow: a key may appear only once.
                if aspects
                    .insert(aspect_key.clone(), aspect_value.clone())
                    .is_some()
                {
                    panic!(
                        "IllegalArgumentException: Multiple entries with same key: {:?}",
                        aspect_key
                    );
                }
                let configuration =
                    get_configuration_from_graph(&*graph, aspect_key.get_configuration_key());
                event_handler.post(Arc::new(AspectConfiguredEvent::new(
                    aspect_key.get_label().clone(),
                    /* aspect_class_name= */ aspect_key.get_aspect_class().get_name(),
                    /* aspect_description= */
                    &aspect_key.get_aspect_descriptor().get_description(),
                    configuration,
                )));
            }
        }

        Ok(ConfigureTargetsResult {
            evaluation_result: result,
            configured_targets,
            aspects,
            targets_with_configuration,
        })
    }
}

/// Returns the configuration of `key` in the graph.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2407 SkyframeExecutor.getConfigurationFromGraph
pub fn get_configuration_from_graph(
    graph: &dyn WalkableGraph,
    key: Option<&BuildConfigurationKey>,
) -> Option<Arc<BuildConfigurationValue>> {
    let key = key?;
    graph.get_value(&SkyKey::new(key.clone())).map(|v| {
        v.downcast::<BuildConfigurationValue>()
            .unwrap_or_else(|_| panic!("BUILD_CONFIGURATION value"))
    })
}

/// Returns the value of a configured target key in the graph.
pub fn get_configured_target_value(
    graph: &dyn WalkableGraph,
    key: &SkyKey,
) -> Option<Arc<ConfiguredTargetValue>> {
    graph.get_value(key).map(|v| {
        v.downcast::<ConfiguredTargetValue>()
            .unwrap_or_else(|_| panic!("CONFIGURED_TARGET value of {:?}", key))
    })
}

/// Encapsulation of the result of `filterActionConflictsForConfiguredTargetsAndAspects()`
/// allowing callers to determine which top-level keys did not have analysis errors and retrieve
/// the ActionConflictException for those that keys that specifically have conflicts.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2570 SkyframeExecutor.TopLevelActionConflictReport
pub struct TopLevelActionConflictReport {
    result: EvaluationResult,
    /// `topLevelArtifactContext.outputGroups()`.
    top_level_artifact_context: Vec<String>,
}

impl TopLevelActionConflictReport {
    fn key(&self, k: &blaze_actions::ActionLookupKeyRef) -> TopLevelActionLookupConflictFindingKey {
        TopLevelActionLookupConflictFindingKey::create(k.clone(), &self.top_level_artifact_context)
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2582 SkyframeExecutor.TopLevelActionConflictReport.isErrorFree
    pub fn is_error_free(&self, k: &blaze_actions::ActionLookupKeyRef) -> bool {
        self.result.get(&self.key(k)).is_some()
    }

    /// Get the ActionConflictException produced for the given ActionLookupKey. Will throw if the
    /// given key is error-free.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2592 SkyframeExecutor.TopLevelActionConflictReport.getConflictException
    pub fn get_conflict_exception(
        &self,
        k: &blaze_actions::ActionLookupKeyRef,
    ) -> Option<ActionConflictException> {
        let error_info = self
            .result
            .get_error(&SkyKey::new(self.key(k)))
            .unwrap_or_else(|| panic!("NullPointerException: no error for {:?}", k));
        // `e instanceof ActionConflictException`. A conflict inside one target reaches the
        // top-level key as the cause of ConfiguredTargetFunction's UnreportedException; one in an
        // aspect as the cause of AspectFunction's or ToplevelStarlarkAspectFunction's exception
        // (the errored child whose exception the conflict-finding node took).
        error_info
            .get_exception()
            .and_then(|e| crate::skyframe_error_processor::action_conflict_of(&**e))
            .cloned()
    }
}

/// What target pattern evaluation throws.
#[derive(Debug, Clone, thiserror::Error)]
pub enum TargetPatternPhaseError {
    #[error("{}", .0.get_message())]
    TargetParsing(TargetParsingException),
    #[error("interrupted")]
    Interrupted,
}

/// What target pattern evaluation throws, with `TargetParsingException.getDetailedExitCode()`.
///
/// PORT: the ported `TargetParsingException` (blaze_cmdline) holds a `TargetPatterns` code only;
/// Java's holds the `DetailedExitCode` of its cause when it has one (a `PackageLoading` code for
/// a missing package, for example). The exit code travels next to the exception here.
#[derive(Debug, Clone, thiserror::Error)]
pub enum TargetPatternPhaseDetailedError {
    #[error("{}", .exception.get_message())]
    TargetParsing {
        exception: TargetParsingException,
        /// `exception.getDetailedExitCode()`.
        detailed_exit_code: blaze_query_engine::DetailedExitCode,
    },
    #[error("interrupted")]
    Interrupted,
}

impl From<TargetPatternPhaseDetailedError> for TargetPatternPhaseError {
    fn from(e: TargetPatternPhaseDetailedError) -> Self {
        match e {
            TargetPatternPhaseDetailedError::TargetParsing { exception, .. } => {
                TargetPatternPhaseError::TargetParsing(exception)
            }
            TargetPatternPhaseDetailedError::Interrupted => TargetPatternPhaseError::Interrupted,
        }
    }
}

/// `TargetParsingException.getDetailedExitCode()` of an exception created from a
/// `TargetPatterns.Code` (`DetailedExitCode.of(FailureDetail{message, TargetPatterns{code}})`).
// Java: com/google/devtools/build/lib/cmdline/TargetParsingException.java:76 TargetParsingException.getDetailedExitCode
pub fn target_parsing_detailed_exit_code(
    e: &TargetParsingException,
) -> blaze_query_engine::DetailedExitCode {
    // The exception's own DetailedExitCode: the cause's when it was built from one (a
    // NoSuchPackageException's PackageLoading code), else the one of its TargetPatterns code.
    blaze_query_engine::DetailedExitCode::of(
        e.get_detailed_exit_code()
            .get_failure_detail()
            .cloned()
            .expect("a TargetParsingException's DetailedExitCode has a FailureDetail"),
    )
}

/// `Toolchain.<CODE>` for the `FailureDetails.Toolchain.Code` name `code`, as the `code` of an
/// `InvalidConfigurationException` that wraps a `ToolchainException`.
fn toolchain_code_of_invalid_configuration(code: &'static str) -> &'static str {
    match code {
        "INVALID_PLATFORM_VALUE" => "Toolchain.INVALID_PLATFORM_VALUE",
        "INVALID_CONSTRAINT_VALUE" => "Toolchain.INVALID_CONSTRAINT_VALUE",
        "INVALID_TOOLCHAIN_TYPE" => "Toolchain.INVALID_TOOLCHAIN_TYPE",
        "INVALID_TOOLCHAIN" => "Toolchain.INVALID_TOOLCHAIN",
        "NO_MATCHING_EXECUTION_PLATFORM" => "Toolchain.NO_MATCHING_EXECUTION_PLATFORM",
        "NO_MATCHING_TOOLCHAIN" => "Toolchain.NO_MATCHING_TOOLCHAIN",
        "MISSING_PROVIDER" => "Toolchain.MISSING_PROVIDER",
        // No ToolchainException has this code at the pin; listed so the map covers the enum.
        "TOOLCHAIN_UNKNOWN" => "Toolchain.TOOLCHAIN_UNKNOWN",
        // PORT: an invariant (ruling 2026-12-04): `code` is the name of a
        // `FailureDetails.Toolchain.Code` (failure_details.proto `Toolchain.Code`, eight values, all
        // matched above); Java passes the enum itself (ToolchainException.getDetailedCode).
        other => panic!("IllegalArgumentException: not a FailureDetails.Toolchain.Code: {other}"),
    }
}

/// `SkyframeExecutor.EXCEPTION_TRAVERSAL_LIMIT`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:389 SkyframeExecutor.EXCEPTION_TRAVERSAL_LIMIT
const EXCEPTION_TRAVERSAL_LIMIT: usize = 10;

// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3242 SkyframeExecutor.constructNoCycleTargetParsingException
fn construct_no_cycle_target_parsing_exception(
    event_handler: &dyn ExtendedEventHandler,
    target_patterns: &[String],
    error_info: &blaze_skyframe::ErrorInfo,
) -> TargetPatternPhaseDetailedError {
    let e = error_info
        .get_exception()
        .unwrap_or_else(|| panic!("NullPointerException"));
    let detailed_exit_code = traverse_exception_chain(e);
    let target_parsing_exception = e.downcast_ref::<TargetParsingException>();
    if target_parsing_exception.is_none() {
        // If it's a TargetParsingException, then the TargetPatternPhaseFunction has already
        // reported the error, so we don't need to report it again.
        event_handler.post(Arc::new(PatternExpandingError::failed(
            target_patterns.to_vec(),
            e.to_string(),
        )));
    }

    // Following SkyframeTargetPatternEvaluator, we create with a new TargetParsingException
    // either with an existing DetailedExitCode, or with a FailureDetail Code.
    let exception = match target_parsing_exception {
        Some(tpe) => tpe.clone(),
        None => TargetParsingException::new(
            e.to_string(),
            TargetPatternsCode::TargetPatternParseFailure,
        ),
    };
    let detailed_exit_code =
        detailed_exit_code.unwrap_or_else(|| target_parsing_detailed_exit_code(&exception));
    TargetPatternPhaseDetailedError::TargetParsing {
        exception,
        detailed_exit_code,
    }
}

/// `DetailedException.getDetailedExitCode(exception)` of the first exception of the cause chain
/// that has one.
///
/// PORT: `DetailedException` is a Java interface; the classes are those of
/// `skyframe_error_processor::detailed_exception_failure_detail` (its contract lists them).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3262 SkyframeExecutor.traverseExceptionChain
fn traverse_exception_chain(
    top_level_exception: &blaze_skyframe::SkyError,
) -> Option<blaze_query_engine::DetailedExitCode> {
    if let Some(failure_detail) =
        crate::skyframe_error_processor::detailed_exception_failure_detail(top_level_exception)
    {
        return Some(blaze_query_engine::DetailedExitCode::of(failure_detail));
    }
    let mut traverse_exception: &(dyn std::error::Error + 'static) = &**top_level_exception;
    let mut traverse_level = 1;
    while traverse_level < EXCEPTION_TRAVERSAL_LIMIT {
        traverse_level += 1;
        let Some(cause) = traverse_exception.source() else {
            break;
        };
        traverse_exception = cause;
        if let Some(failure_detail) =
            crate::skyframe_error_processor::detailed_exception_failure_detail_of(
                traverse_exception,
            )
        {
            return Some(blaze_query_engine::DetailedExitCode::of(failure_detail));
        }
    }
    None
}

/// Signals that the top-level aspects of a target were identified: the (transitioned) key of the
/// target and the number of aspects applied to it.
// Java: com/google/devtools/build/lib/skyframe/ToplevelAspectsIdentifiedEvent.java:23 ToplevelAspectsIdentifiedEvent
#[derive(Clone, Debug)]
pub struct ToplevelAspectsIdentifiedEvent {
    /// `configuredTargetKey()`.
    pub configured_target_key: ConfiguredTargetKey,
    /// `aspectCount()`.
    pub aspect_count: i32,
}

impl blaze_events::Postable for ToplevelAspectsIdentifiedEvent {}

/// Event when an aspect is configured.
///
/// PORT: the build event stream conversion (`getEventId`, `asStreamProto`, `getConfigurations`)
/// belongs to the command's BEP writer, which reads the fields.
// Java: com/google/devtools/build/lib/analysis/AspectConfiguredEvent.java:32 AspectConfiguredEvent
#[derive(Clone, Debug)]
pub struct AspectConfiguredEvent {
    target: Label,
    aspect_class_name: String,
    aspect_description: String,
    configuration: Option<Arc<BuildConfigurationValue>>,
}

impl AspectConfiguredEvent {
    // Java: com/google/devtools/build/lib/analysis/AspectConfiguredEvent.java:38 AspectConfiguredEvent.<init>
    pub fn new(
        target: Label,
        aspect_class_name: &str,
        aspect_description: &str,
        configuration: Option<Arc<BuildConfigurationValue>>,
    ) -> Self {
        AspectConfiguredEvent {
            target,
            aspect_class_name: aspect_class_name.to_owned(),
            aspect_description: aspect_description.to_owned(),
            configuration,
        }
    }

    // Java: com/google/devtools/build/lib/analysis/AspectConfiguredEvent.java:66 AspectConfiguredEvent.getAspectClassName
    pub fn get_aspect_class_name(&self) -> &str {
        &self.aspect_class_name
    }

    // Java: com/google/devtools/build/lib/analysis/AspectConfiguredEvent.java:70 AspectConfiguredEvent.getTarget
    pub fn get_target(&self) -> &Label {
        &self.target
    }

    /// The aspect's description (`AspectDescriptor.getDescription()`; the BEP id's `aspect`).
    pub fn get_aspect_description(&self) -> &str {
        &self.aspect_description
    }

    /// The configuration of the aspect, `None` for targets without one.
    pub fn get_configuration(&self) -> Option<&Arc<BuildConfigurationValue>> {
        self.configuration.as_ref()
    }
}

impl blaze_events::Postable for AspectConfiguredEvent {}

/// A target and the configuration of its configured target.
// Java: com/google/devtools/build/lib/analysis/TargetAndConfiguration.java:30 TargetAndConfiguration
#[derive(Clone, Debug)]
pub struct TargetAndConfiguration {
    target: Target,
    configuration: Option<Arc<BuildConfigurationValue>>,
}

impl TargetAndConfiguration {
    pub fn new(target: Target, configuration: Option<Arc<BuildConfigurationValue>>) -> Self {
        TargetAndConfiguration {
            target,
            configuration,
        }
    }

    // Java: com/google/devtools/build/lib/analysis/TargetAndConfiguration.java:58 TargetAndConfiguration.getLabel
    pub fn get_label(&self) -> &Label {
        self.target.get_label()
    }

    // Java: com/google/devtools/build/lib/analysis/TargetAndConfiguration.java:62 TargetAndConfiguration.getTarget
    pub fn get_target(&self) -> &Target {
        &self.target
    }

    // Java: com/google/devtools/build/lib/analysis/TargetAndConfiguration.java:70 TargetAndConfiguration.getConfiguration
    pub fn get_configuration(&self) -> Option<&Arc<BuildConfigurationValue>> {
        self.configuration.as_ref()
    }
}

/// Result of a call to `configureTargets`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2413 SkyframeExecutor.ConfigureTargetsResult
pub struct ConfigureTargetsResult {
    pub evaluation_result: EvaluationResult,
    pub configured_targets: Vec<ConfiguredTarget>,
    /// `aspects()`: the top-level aspects, in the order of their `TopLevelAspectsKey`s.
    pub aspects: IndexMap<AspectKey, Arc<AspectValue>>,
    pub targets_with_configuration: Vec<TargetAndConfiguration>,
    // PORT: package roots (collectPackageRoots) only matter to execution (the symlink forest);
    // see `SkyframeExecutor::get_package_roots`.
}

struct ErrorSensing<'a> {
    delegate: &'a dyn ExtendedEventHandler,
    has_errors: std::sync::atomic::AtomicBool,
}

impl EventHandler for ErrorSensing<'_> {
    // Java: com/google/devtools/build/lib/events/ErrorSensingEventHandler.java:44 ErrorSensingEventHandler.handle
    fn handle(&self, event: &Event) {
        if event.get_kind() == blaze_events::EventKind::Error {
            self.has_errors
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.delegate.handle(event);
    }
}

/// The executor's `UnnecessaryTemporaryStateDropperReceiver`: keeps the dropper of the
/// evaluation in progress, and drops that evaluation's temporary state when it finishes.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4389 SkyframeExecutor.unnecessaryTemporaryStateDropperReceiver
#[derive(Default)]
pub struct SkyframeExecutorDropperReceiver {
    /// `dropper`; `None` is Java's `NULL_UNNECESSARY_TEMPORARY_STATE_DROPPER`.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4386 SkyframeExecutor.dropper
    dropper: parking_lot::Mutex<Option<Arc<dyn blaze_skyframe::UnnecessaryTemporaryStateDropper>>>,
}

impl SkyframeExecutorDropperReceiver {
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4408 SkyframeExecutor.dropUnnecessaryTemporarySkyframeState
    pub fn drop_unnecessary_temporary_skyframe_state(&self) {
        let dropper = self.dropper.lock().clone();
        if let Some(dropper) = dropper {
            dropper.drop_state();
        }
    }
}

impl blaze_skyframe::UnnecessaryTemporaryStateDropperReceiver for SkyframeExecutorDropperReceiver {
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4392 SkyframeExecutor.unnecessaryTemporaryStateDropperReceiver.onEvaluationStarted
    fn on_evaluation_started(
        &self,
        dropper: Arc<dyn blaze_skyframe::UnnecessaryTemporaryStateDropper>,
    ) {
        *self.dropper.lock() = Some(dropper);
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4397 SkyframeExecutor.unnecessaryTemporaryStateDropperReceiver.onEvaluationFinished
    fn on_evaluation_finished(&self) {
        let dropper = self.dropper.lock().take();
        if let Some(dropper) = dropper {
            dropper.drop_state();
        }
    }
}

/// `EvaluationContext` for an analysis evaluation.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4403 SkyframeExecutor.newEvaluationContextBuilder
pub fn analysis_evaluation_context(
    keep_going: bool,
    event_handler: Arc<dyn ExtendedEventHandler>,
) -> EvaluationContext {
    EvaluationContext {
        keep_going,
        event_handler,
        ..EvaluationContext::default()
    }
}

/// `NetUtil.getCachedShortHostName()`: `InetAddress.getLocalHost().getHostName()` (the whole
/// name, not cut at a dot), an internal string (`platformToInternal`), or "unknown".
// Java: com/google/devtools/build/lib/util/NetUtil.java:39 NetUtil.getCachedShortHostName
pub fn short_host_name() -> String {
    blaze_util::net_util::get_cached_short_host_name()
}

/// `env.getValue(RepositoryMappingValue.key(RepositoryName.MAIN))` for PlatformMappingFunction
/// (blaze_build_config cannot name the key).
struct MainRepositoryMappingFromSkyframe;

impl blaze_build_config::skyframe::MainRepositoryMappingLookup
    for MainRepositoryMappingFromSkyframe
{
    fn main_repository_mapping(
        &self,
        env: &mut blaze_skyframe::Environment<'_>,
    ) -> Result<Option<blaze_cmdline::RepositoryMapping>, blaze_skyframe::ComputeError> {
        let key = blaze_sky_loading::repos::RepositoryMappingKey::key(
            blaze_cmdline::repository_name::MAIN.clone(),
        );
        Ok(env.get_value(key)?.map(|value| {
            value
                .repository_mapping()
                .expect("NullPointerException: repositoryMapping()")
                .clone()
        }))
    }
}

/// `env.getValue(FileValue.key(rootedPath))` for the configuration functions (see
/// `blaze_build_config::skyframe::FileValueLookup`).
struct FileValueFromSkyframe;

impl blaze_build_config::skyframe::FileValueLookup for FileValueFromSkyframe {
    fn file_value(
        &self,
        env: &mut blaze_skyframe::Environment<'_>,
        rooted_path: &blaze_vfs::RootedPath,
    ) -> Result<Option<blaze_build_config::skyframe::FileValueFacts>, blaze_skyframe::ComputeError>
    {
        let key = blaze_sky_loading::file::FileKey::key(rooted_path.clone());
        Ok(env
            .get_value(key)?
            .map(|file_value| blaze_build_config::skyframe::FileValueFacts {
                exists: file_value.exists(),
                is_directory: file_value.is_directory(),
                real_path: file_value.real_rooted_path(rooted_path).as_path(),
            }))
    }
}

/// How `adjustForExec` fails: `InvalidConfigurationException` or `InterruptedException`.
#[derive(Debug)]
pub enum AdjustForExecError {
    InvalidConfiguration(InvalidConfigurationException),
    Interrupted,
}

/// `getStarlarkExecTransition`: the Starlark exec transition of `build_options`, its .bzl loaded
/// through BZL_LOAD on `evaluator` (Java's BzlFileLoader), `None` when the options name none
/// (`Optional.empty()`, `orElse(null)`).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2168 SkyframeExecutor.getStarlarkExecTransition
fn get_starlark_exec_transition_with_evaluator(
    evaluator: &Arc<blaze_skyframe::Evaluator>,
    build_options: &BuildOptions,
    event_handler: Arc<dyn ExtendedEventHandler>,
    cycles_reporter: &CyclesReporter,
) -> Result<
    Option<Arc<blaze_build_config::starlark_transition::StarlarkDefinedConfigTransition>>,
    blaze_build_config::starlark_transition::ExecTransitionLoadError,
> {
    struct EvaluatorLoader<'a> {
        evaluator: &'a Arc<blaze_skyframe::Evaluator>,
        event_handler: Arc<dyn ExtendedEventHandler>,
        cycles_reporter: &'a CyclesReporter,
        /// The evaluation of the .bzl file was interrupted (Java's `evaluate` throws
        /// `InterruptedException`).
        interrupted: std::cell::Cell<bool>,
    }
    impl blaze_build_config::starlark_transition::BzlFileLoader for EvaluatorLoader<'_> {
        fn convert_transition(
            &self,
            value: &starlark::values::OwnedFrozenValue,
        ) -> Option<Arc<blaze_build_config::starlark_transition::StarlarkDefinedConfigTransition>>
        {
            let frozen = value.value().unpack_frozen()?;
            blaze_config::transitions::StarlarkDefinedConfigTransition::from_value(
                frozen.to_value(),
            )?;
            Some(
                blaze_analysis::config::transitions::starlark_defined_config_transition_of(
                    &exec_transition_callable(frozen, value),
                ),
            )
        }
        fn get_value(
            &self,
            bzl_file: &blaze_cmdline::Label,
            for_builtins: bool,
        ) -> Result<Option<starlark::environment::FrozenModule>, String> {
            // StarlarkExecTransitionLoader: BzlLoadValue.keyForBuiltins for @_builtins,
            // keyForBuild otherwise.
            let key = if for_builtins {
                blaze_sky_loading::bzl_load::BzlLoadKey::key_for_builtins(bzl_file.clone())
            } else {
                blaze_sky_loading::bzl_load::BzlLoadKey::key_for_build(bzl_file.clone())
            };
            let ctx = blaze_skyframe::EvaluationContext {
                keep_going: false,
                event_handler: self.event_handler.clone(),
                ..blaze_skyframe::EvaluationContext::default()
            };
            let Ok(result) = self.evaluator.evaluate(&[SkyKey::new(key.clone())], &ctx) else {
                self.interrupted.set(true);
                return Err(String::new());
            };
            if let Some(value) = result.get(&key) {
                return Ok(Some(value.get_module().clone()));
            }
            let (error_key, error) = &result.error_map()[0];
            match error.get_exception() {
                // If it's a BzlLoadFailedException, rethrow it directly; otherwise, wrap it.
                Some(e) => Err(e.to_string()),
                None if !error.get_cycle_info().is_empty() => {
                    self.cycles_reporter.report_cycles(
                        error.get_cycle_info(),
                        error_key,
                        &self.event_handler,
                    );
                    Err("Unexpected cycle in exec transition dependencies".to_owned())
                }
                None => {
                    panic!("IllegalStateException: Unknown error while creating exec transition")
                }
            }
        }
        fn interrupted(&self) -> bool {
            self.interrupted.get()
        }
    }
    let loader = EvaluatorLoader {
        evaluator,
        event_handler: event_handler.clone(),
        cycles_reporter,
        interrupted: std::cell::Cell::new(false),
    };
    // The evaluator never leaves the .bzl value missing (a missing value is an error there).
    Ok(
        blaze_build_config::starlark_transition::load_starlark_exec_transition_with_interruptible_loader(
            Some(build_options),
            &loader,
        )?
        .expect("evaluated, not missing"),
    )
}

/// `SkyframeExecutor.adjustForExec` with the exec transition's .bzl loaded through the evaluator
/// (`getStarlarkExecTransition`'s BzlFileLoader).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1544 SkyframeExecutor.adjustForExec
fn adjust_for_exec_with_evaluator(
    evaluator: &Arc<blaze_skyframe::Evaluator>,
    build_options: &BuildOptions,
    event_handler: Arc<dyn ExtendedEventHandler>,
    cycles_reporter: &CyclesReporter,
) -> Result<BuildOptions, AdjustForExecError> {
    use blaze_build_config::starlark_transition::ExecTransitionLoadError;
    let exec_transition = match get_starlark_exec_transition_with_evaluator(
        evaluator,
        build_options,
        event_handler.clone(),
        cycles_reporter,
    ) {
        Ok(t) => t,
        Err(ExecTransitionLoadError::Loading(e)) => {
            return Err(AdjustForExecError::InvalidConfiguration(
                InvalidConfigurationException::new(e.0),
            ));
        }
        Err(ExecTransitionLoadError::Interrupted) => {
            return Err(AdjustForExecError::Interrupted);
        }
    };
    let host_platform = build_options
        .get::<blaze_optdefs::fragment::platform_options::PlatformOptions>()
        .map(|p| p.host_platform.0.clone());
    match exec_transition {
        // Java's adjustForExec throws the InterruptedException of the transition's evaluation.
        Some(t) => blaze_build_config::function_transition_util::adjust_for_exec(
            build_options,
            &t,
            host_platform.as_ref(),
            event_handler.as_ref(),
        )
        .map_err(|_| AdjustForExecError::Interrupted),
        // `adjustForExec` builds its data without attributes, so the `license_kinds` special case
        // does not apply; `TransitionCreationException` is a RuntimeException.
        // Java: com/google/devtools/build/lib/analysis/config/ExecutionTransitionFactory.java:92 ExecutionTransitionFactory.create
        None => panic!(
            "TransitionCreationException: expected a Starlark exec transition definition, but was null"
        ),
    }
}

/// `SkyframeExecutor::getRootForDonePackage` as a package root lookup (Java passes the method
/// reference `skyframeExecutor::getRootForDonePackage`).
///
/// PORT: the lookup holds the executor's evaluator weakly. The artifact factory keeps it as its
/// package roots (`IncrementalPackageRoots`), and values in the graph can reach the factory, so
/// a strong reference would make the graph own its own evaluator (an `Arc` cycle: the evaluator
/// is never freed, and a server cannot keep the graph for the next command, package I3). Java's
/// collector frees such cycles. The evaluator lives as long as the command's executor, which is
/// as long as the lookup is used.
struct DonePackageRootLookup {
    evaluator: std::sync::Weak<Evaluator>,
}

impl blaze_actions::actions::artifact_factory::PackageRootLookup for DonePackageRootLookup {
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2443 SkyframeExecutor.getRootForDonePackage
    fn get_root_for_package(
        &self,
        package_identifier: &PackageIdentifier,
    ) -> Option<blaze_vfs::Root> {
        // A lookup of an executor that is gone is a holder that outlived its command (the
        // executor's graph is the one the lookup reads): fail loudly (review round 2, S2-1).
        let evaluator = self.evaluator.upgrade().unwrap_or_else(|| {
            panic!(
                "IllegalStateException: getRootForDonePackage({package_identifier}) after the \
                 command's Skyframe executor is gone"
            )
        });
        let value = evaluator
            .get_existing_value(&SkyKey::new(PackageKey::key(package_identifier.clone())))?;
        let package_value = value.downcast::<PackageValue>().ok()?;
        Some(package_value.get_package().get_source_root().clone())
    }
}

/// The handle of the exec transition object `frozen`, a value of the module `value` came from.
/// The module's heap stays alive while the module's `BzlLoadValue` does (a root of the evaluation
/// that loaded it, for the command), as `StarlarkCallable` requires. The handle carries that
/// heap's stamp (debug builds), as the analysis-side converter's does (blaze_sky_analysis
/// `EnvironmentBzlFileLoader::convert_transition`), so a use of the handle after that heap is
/// freed panics instead of reading freed memory.
fn exec_transition_callable(
    frozen: starlark::values::FrozenValue,
    value: &starlark::values::OwnedFrozenValue,
) -> blaze_packages::rule_class::StarlarkCallable {
    blaze_packages::rule_class::StarlarkCallable::of_owned(frozen, value)
}

/// What `getGraphInconsistencyReceiverForCommand` reads, fixed at the command's sync.
#[derive(Clone, Copy, Debug)]
struct GraphInconsistencyInputs {
    /// `--discard_analysis_cache` (false for a command without `AnalysisOptions`).
    discard_analysis_cache: bool,
    /// `trackIncrementalState` of the command.
    track_incremental_state: bool,
    /// `heuristicallyDropNodes` of the command (see [`heuristically_drop_nodes`]).
    heuristically_drop_nodes: bool,
    /// `rewindingEnabled(options)` (see [`get_graph_inconsistency_receiver_for_command`]).
    rewinding_enabled: bool,
}

/// `SequencedSkyframeExecutor.heuristicallyDropNodes` as `decideKeepIncrementalState` sets it:
/// the flag, and false whenever the command tracks incremental state (:433-444).
// Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:399 SequencedSkyframeExecutor.decideKeepIncrementalState
fn heuristically_drop_nodes(options: &OptionsParser, track_incremental_state: bool) -> bool {
    if track_incremental_state {
        return false;
    }
    options
        .get_options::<CommonCommandOptions>()
        .is_some_and(|o| o.heuristically_drop_nodes)
}

/// `rewindingEnabled(options)`: the command's `--rewind_lost_inputs` (false for a command without
/// `BuildRequestOptions`), whether or not the command executes.
// Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:342 SequencedSkyframeExecutor.rewindingEnabled
fn rewinding_enabled(options: &OptionsParser) -> bool {
    options
        .get_options::<blaze_optdefs::command::build_request_options::BuildRequestOptions>()
        .is_some_and(|o| o.rewind_lost_inputs)
}

/// The command's graph inconsistency receiver: a `RewindableGraphInconsistencyReceiver` with
/// `--rewind_lost_inputs`, a `NodeDroppingInconsistencyReceiver` when nodes are dropped
/// heuristically or under Skymeld, else `THROWING`.
// Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:321 SequencedSkyframeExecutor.getGraphInconsistencyReceiverForCommand
fn get_graph_inconsistency_receiver_for_command(
    inputs: GraphInconsistencyInputs,
    merged_skyframe_analysis_execution: bool,
) -> Arc<dyn blaze_skyframe::graph_inconsistency_receiver::GraphInconsistencyReceiver> {
    let some_node_dropping_expected = inputs.discard_analysis_cache
        || !inputs.track_incremental_state
        || inputs.heuristically_drop_nodes;
    let skymeld_inconsistencies_expected =
        some_node_dropping_expected && merged_skyframe_analysis_execution;
    if inputs.rewinding_enabled {
        return Arc::new(
            blaze_sky_exec::rewinding::rewindable_graph_inconsistency_receiver::RewindableGraphInconsistencyReceiver::new(
                inputs.heuristically_drop_nodes,
                skymeld_inconsistencies_expected,
            ),
        );
    }

    if inputs.heuristically_drop_nodes || skymeld_inconsistencies_expected {
        return Arc::new(
            blaze_sky_exec::node_dropping_inconsistency_receiver::NodeDroppingInconsistencyReceiver::new(
                inputs.heuristically_drop_nodes,
                skymeld_inconsistencies_expected,
            ),
        );
    }
    Arc::new(blaze_skyframe::graph_inconsistency_receiver::Throwing)
}

/// The globbing strategy of PACKAGE: SINGLE_GLOBS_HYBRID when the executor tracks state for
/// incrementality (`globUnderSingleDep` is always true at the pin, so MULTIPLE_GLOB_HYBRID is
/// never chosen), NON_SKYFRAME otherwise (`--notrack_incremental_state`). An executor without
/// the server's incremental state (test harnesses) tracks it: Java's `trackIncrementalState`
/// starts true.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1261 SkyframeExecutor.getGlobbingStrategy
fn get_globbing_strategy(
    tracks_state_for_incrementality: bool,
) -> blaze_sky_loading::package_function::GlobbingStrategy {
    if tracks_state_for_incrementality {
        // globUnderSingleDep ? SINGLE_GLOBS_HYBRID : MULTIPLE_GLOB_HYBRID
        return blaze_sky_loading::package_function::GlobbingStrategy::SingleGlobsHybrid;
    }
    blaze_sky_loading::package_function::GlobbingStrategy::NonSkyframe
}

/// Determines the updated `cpuBoundSemaphore` from the provided options: a semaphore of
/// `--experimental_oom_sensitive_skyfunctions_semaphore_size` permits (a new instance even when
/// the size is unchanged), none when it is 0, and `current` (the executor's semaphore, left as
/// it is) when the command has no `AnalysisOptions`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3022 SkyframeExecutor.getUpdatedSkyFunctionsSemaphore
fn get_updated_sky_functions_semaphore(
    options: &OptionsParser,
    current: Option<Arc<blaze_util::semaphore::Semaphore>>,
) -> Option<Arc<blaze_util::semaphore::Semaphore>> {
    let Some(analysis_options) =
        options.get_options::<blaze_optdefs::command::analysis_options::AnalysisOptions>()
    else {
        // Leaves as-is.
        return current;
    };
    let new_size = analysis_options.oom_sensitive_sky_functions_semaphore_size;
    if new_size == 0 {
        return None;
    }
    Some(Arc::new(blaze_util::semaphore::Semaphore::new(new_size)))
}

/// Switches analysis on for its life: the constructor calls
/// `skyframeBuildView.enableAnalysis(true)`, `close` calls `enableAnalysis(false)`.
///
/// PORT: an executor made without analysis services (one that only loads packages) has no build
/// view, and no configured target can be created in it; the scope does nothing there.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2301 SkyframeExecutor.EnableAnalysisScope
pub(crate) struct EnableAnalysisScope<'a>(Option<&'a AnalysisServices>);

impl<'a> EnableAnalysisScope<'a> {
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2302 SkyframeExecutor.EnableAnalysisScope.<init>
    pub(crate) fn new(executor: &'a SkyframeExecutor) -> Self {
        let services = executor.get_analysis_services().map(|s| &**s);
        if let Some(services) = services {
            services.enable_analysis(true);
        }
        EnableAnalysisScope(services)
    }
}

impl Drop for EnableAnalysisScope<'_> {
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2307 SkyframeExecutor.EnableAnalysisScope.close
    fn drop(&mut self) {
        if let Some(services) = self.0 {
            services.enable_analysis(false);
        }
    }
}

/// `cpuBoundSemaphore.set(getUpdatedSkyFunctionsSemaphore(options))` for a command. The
/// executor's current semaphore is the server-lived one with incremental state, else (a new
/// executor) Java's initial `new Semaphore(DEFAULT_SEMAPHORE_SIZE)`.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2999 SkyframeExecutor.sync
fn sync_cpu_bound_semaphore(
    incremental: Option<&crate::incremental::SkyframeIncrementalState>,
    options: &OptionsParser,
) -> Option<Arc<blaze_util::semaphore::Semaphore>> {
    let current = match incremental {
        Some(state) => state.cpu_bound_semaphore(),
        None => Some(default_cpu_bound_semaphore()),
    };
    let updated = get_updated_sky_functions_semaphore(options, current);
    if let Some(state) = incremental {
        state.set_cpu_bound_semaphore(updated.clone());
    }
    updated
}

/// The executor's initial `cpuBoundSemaphore`: `new Semaphore(DEFAULT_SEMAPHORE_SIZE)`, the
/// available processors.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:472 SkyframeExecutor.DEFAULT_SEMAPHORE_SIZE
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:473 SkyframeExecutor.cpuBoundSemaphore
pub(crate) fn default_cpu_bound_semaphore() -> Arc<blaze_util::semaphore::Semaphore> {
    Arc::new(blaze_util::semaphore::Semaphore::new(
        blaze_optdefs::common::local_host_capacity::available_processors(),
    ))
}

/// The `--action_env` variables in order: `name=value` sets, `name` inherits (`None`), `=name`
/// removes.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:3071 SkyframeExecutor.getActionEnvFromOptions
fn get_action_env_from_options(
    opt: Option<&blaze_optdefs::fragment::core_options::CoreOptions>,
) -> indexmap::IndexMap<String, Option<String>> {
    use blaze_options::converters::EnvVar;
    // ImmutableMap does not support null values, so use a LinkedHashMap instead.
    let mut action_environment = indexmap::IndexMap::new();
    if let Some(opt) = opt {
        for env_var in &opt.action_environment {
            match env_var {
                EnvVar::Set { name, value } => {
                    action_environment.insert(name.clone(), Some(value.clone()));
                }
                EnvVar::Inherit { name } => {
                    action_environment.insert(name.clone(), None);
                }
                // LinkedHashMap.remove: a later re-insertion goes to the end.
                EnvVar::Unset { name } => {
                    action_environment.shift_remove(name);
                }
            }
        }
    }
    action_environment
}

/// [`SkyframeExecutor::clear_analysis_cache`] on an evaluator (the merged phase's callback
/// holds the evaluator, not the executor).
pub fn clear_analysis_cache(
    evaluator: &Evaluator,
    top_level_targets: &[ConfiguredTarget],
    top_level_aspects: &[AspectKey],
    tracks_state_for_incrementality: bool,
) {
    let discard_type = if tracks_state_for_incrementality {
        DiscardType::AnalysisRefsOnly
    } else {
        DiscardType::All
    };
    discard_pre_execution_cache(
        evaluator,
        top_level_targets,
        top_level_aspects,
        discard_type,
        tracks_state_for_incrementality,
    );
    // starlarkTransitionCache.clear()
    blaze_analysis::config::starlark_transition::StarlarkTransitionCache::get().clear();
}

/// Data that should be discarded in [`discard_pre_execution_cache`].
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1307 SkyframeExecutor.DiscardType
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiscardType {
    All,
    AnalysisRefsOnly,
    // PORT: skipped, no caller at the pin uses it: LOADING_NODES_ONLY
}

impl DiscardType {
    /// The enum constant's name (`toString`).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1307 SkyframeExecutor.DiscardType
    fn java_name(self) -> &'static str {
        match self {
            DiscardType::All => "ALL",
            DiscardType::AnalysisRefsOnly => "ANALYSIS_REFS_ONLY",
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1312 SkyframeExecutor.DiscardType.discardsAnalysis
    fn discards_analysis(self) -> bool {
        true
    }

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1316 SkyframeExecutor.DiscardType.discardsLoading
    fn discards_loading(self) -> bool {
        self != DiscardType::AnalysisRefsOnly
    }
}

/// `LOADING_TYPES`: the loading-phase functions whose nodes `ALL` removes.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1302 SkyframeExecutor.LOADING_TYPES
const LOADING_TYPES: [&str; 4] = ["PACKAGE", "BZL_LOAD", "BZL_COMPILE", "GLOB"];

/// Saves memory by removing references to configured targets and aspects in Skyframe. The nodes
/// stay for execution (their actions are kept); their analysis-time data is cleared, and the next
/// build deletes them.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1333 SkyframeExecutor.discardPreExecutionCache
fn discard_pre_execution_cache(
    evaluator: &Evaluator,
    top_level_targets: &[ConfiguredTarget],
    top_level_aspects: &[AspectKey],
    discard_type: DiscardType,
    track_incremental_state: bool,
) {
    // This is to prevent throwing away Packages we may need during execution.
    let mut top_level_packages: indexmap::IndexSet<blaze_cmdline::PackageIdentifier> =
        indexmap::IndexSet::new();
    if discard_type.discards_loading() {
        for target in top_level_targets {
            // Collect packages of top-level targets. In the case of an alias chain
            // (//alias_a -> //alias_b -> //real), traverse the chain to ensure packages of both
            // intermediate aliases and the resolved actual target are preserved.
            let mut cur = target.clone();
            loop {
                top_level_packages.insert(cur.get_label().get_package_identifier().clone());
                top_level_packages
                    .insert(cur.get_original_label().get_package_identifier().clone());
                // cur.getActualNoFollow()
                let actual = match &cur {
                    ConfiguredTarget::Alias(a) => a.actual.clone(),
                    _ => break,
                };
                cur = actual;
            }
        }
        for aspect in top_level_aspects {
            top_level_packages.insert(aspect.get_label().get_package_identifier().clone());
        }
    }
    let top_level_target_keys: Vec<&blaze_actions::ActionLookupKeyRef> = top_level_targets
        .iter()
        .map(|t| t.get_lookup_key())
        .collect();
    // try (SilentCloseable p = trackDiscardAnalysisCache(discardType))
    let discard_profiler = track_discard_analysis_cache(discard_type);
    evaluator.for_each_done_node_removing(|key, value| {
        process_discard_and_determine_removal(
            key,
            value,
            discard_type,
            &top_level_packages,
            &top_level_target_keys,
            top_level_aspects,
            track_incremental_state,
        )
    });
    drop(discard_profiler);
}

/// The java.log line of the discard ("Spent N milliseconds doing discarding analysis cache
/// <type>", logged from the closing lambda). The `AnalysisCacheClearEvent` it posts has no
/// subscriber at the pin (blaze_analysis lib.rs).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1461 SkyframeExecutor.trackDiscardAnalysisCache
fn track_discard_analysis_cache(
    discard_type: DiscardType,
) -> blaze_util::profiler::auto_profiler::AutoProfiler {
    blaze_util::profiler::google_auto_profiler_utils::logged(
        blaze_util::profiler::google_auto_profiler_utils::LogSite {
            class_name: "com.google.devtools.build.lib.skyframe.SkyframeExecutor",
            method_name: "lambda$trackDiscardAnalysisCache$0",
        },
        &format!("discarding analysis cache {}", discard_type.java_name()),
    )
}

/// Signals whether nodes (or some internal node data) can be removed from the analysis cache.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1393 SkyframeExecutor.processDiscardAndDetermineRemoval
fn process_discard_and_determine_removal(
    key: &blaze_skyframe::SkyKey,
    value: Option<&blaze_skyframe::SkyValue>,
    discard_type: DiscardType,
    top_level_packages: &indexmap::IndexSet<blaze_cmdline::PackageIdentifier>,
    top_level_targets: &[&blaze_actions::ActionLookupKeyRef],
    top_level_aspects: &[AspectKey],
    track_incremental_state: bool,
) -> bool {
    let function_name = key.function_name().0;
    if discard_type.discards_loading() {
        // Keep packages for top-level targets and aspects in memory to get the target from
        // later.
        if function_name == "PACKAGE"
            && key
                .downcast::<blaze_sky_loading::package_function::PackageKey>()
                .is_some_and(|k| top_level_packages.contains(&k.0))
        {
            return false;
        }
        if LOADING_TYPES.contains(&function_name) {
            return true;
        }
    }
    if discard_type.discards_analysis() {
        if function_name == "CONFIGURED_TARGET" {
            let Some(ct_value) = value.and_then(|v| v.downcast_ref::<ConfiguredTargetValue>())
            else {
                return false; // Not successfully analyzed.
            };
            let Some(configured_target) = ct_value.get_configured_target_or_null() else {
                return false; // It was already cleared.
            };
            let top_level = top_level_targets.contains(&configured_target.get_lookup_key());
            if !top_level && !track_incremental_state && ct_value.get_actions().is_empty() {
                // If not tracking incremental state, removing these nodes doesn't hurt. Morally
                // we should always be able to remove these, since they're not used for
                // execution, but it leaves the graph inconsistent, and the
                // --discard_analysis_cache with --track_incremental_state case isn't worth
                // optimizing for.
                return true;
            }
            if is_empty_options_key(configured_target.get_configuration_key().as_ref()) {
                // Keep these to avoid the need to re-create them later, they are dependencies of
                // the empty configuration key and will never change.
                return false;
            }
            ct_value.clear(!top_level);
        } else if function_name == "ASPECT" {
            let Some(aspect_key) = key.downcast::<AspectKey>() else {
                return false;
            };
            let Some(aspect_value) = value.and_then(|v| v.downcast_ref::<AspectValue>()) else {
                return false; // Not successfully analyzed.
            };
            let top_level = top_level_aspects.contains(aspect_key);
            if !top_level && !track_incremental_state && aspect_value.get_actions().is_empty() {
                return true;
            }
            if is_empty_options_key(aspect_key.get_configuration_key()) {
                // Keep these to avoid the need to re-create them later, they are dependencies of
                // the empty configuration key and will never change.
                return false;
            }
            aspect_value.clear(!top_level);
        }
    }
    false
}

// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1385 SkyframeExecutor.isEmptyOptionsKey
fn is_empty_options_key(key: Option<&BuildConfigurationKey>) -> bool {
    key.is_some_and(|key| {
        key.get_options_checksum() == blaze_build_config::transitions::EMPTY_OPTIONS.checksum()
    })
}

/// Review 2026-12-04 ports-55, F4.1: `getUpdatedSkyFunctionsSemaphore` over the commands of one
/// server (one executor in Java).
#[cfg(test)]
mod cpu_bound_semaphore_tests {
    use std::sync::Arc;

    use blaze_optdefs::command::analysis_options::AnalysisOptions;
    use blaze_optdefs::command::common_command_options::CommonCommandOptions;
    use blaze_options::{OptionsClass, OptionsParser};

    use super::sync_cpu_bound_semaphore;
    use crate::incremental::{KeepGraphMode, SkyframeIncrementalState};

    fn parser(with_analysis_options: bool, args: &[&str]) -> OptionsParser {
        let classes = if with_analysis_options {
            vec![CommonCommandOptions::class(), AnalysisOptions::class()]
        } else {
            vec![CommonCommandOptions::class()]
        };
        let mut parser = OptionsParser::builder()
            .options_classes(&classes)
            .build()
            .unwrap_or_else(|e| e.throw());
        parser
            .parse(args)
            .unwrap_or_else(|e| panic!("{}", e.get_message()));
        parser
    }

    #[test]
    fn a_command_without_analysis_options_keeps_the_semaphore() {
        let state = SkyframeIncrementalState::new(KeepGraphMode::Keep, Vec::new());
        let build = parser(
            true,
            &["--experimental_oom_sensitive_skyfunctions_semaphore_size=3"],
        );
        let first = sync_cpu_bound_semaphore(Some(&state), &build).expect("a semaphore");
        assert_eq!(first.available_permits(), 3);

        // A command without AnalysisOptions (Java: `return cpuBoundSemaphore.get()`).
        let info = parser(false, &[]);
        let second = sync_cpu_bound_semaphore(Some(&state), &info).expect("a semaphore");
        assert!(Arc::ptr_eq(&first, &second), "left as it is");

        // A command with AnalysisOptions gets a new instance, even of the same size.
        let third = sync_cpu_bound_semaphore(Some(&state), &build).expect("a semaphore");
        assert!(!Arc::ptr_eq(&second, &third));
        assert_eq!(third.available_permits(), 3);

        // Size 0: no semaphore; a later command without AnalysisOptions keeps none.
        let zero = parser(
            true,
            &["--experimental_oom_sensitive_skyfunctions_semaphore_size=0"],
        );
        assert!(sync_cpu_bound_semaphore(Some(&state), &zero).is_none());
        assert!(sync_cpu_bound_semaphore(Some(&state), &info).is_none());
    }
}

#[cfg(test)]
mod enable_analysis_tests {
    use blaze_analysis::configured_target_key::ConfiguredTargetKey;
    use blaze_skyframe::SkyKey;

    use crate::testing::BuildViewTestCase;

    /// `SkyframeBuildView.createConfiguredTarget` (SkyframeBuildView.java:1377-1381): with
    /// `crashIfExecutionPhase` (remote analysis cache retrieval off), creating a configured
    /// target outside an analysis scope is an `IllegalStateException` "Already in execution
    /// phase <target> <configuration>"; inside one (`getConfiguredTargetAndDataForTesting`'s
    /// `EnableAnalysisScope`, SkyframeExecutor.java:4557) the target is created.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:1377 SkyframeBuildView.createConfiguredTarget
    #[test]
    fn configured_target_is_created_only_inside_an_analysis_scope() {
        let mut t = BuildViewTestCase::new();
        t.scratch.file(
            "a/BUILD",
            &["filegroup(name = 'inside')", "filegroup(name = 'outside')"],
        );
        assert!(t.get_configured_target("//a:inside").is_some());
        let config = t.get_target_configuration();
        let key = ConfiguredTargetKey::builder()
            .set_label(blaze_cmdline::Label::parse_canonical_unchecked(
                "//a:outside",
            ))
            .set_configuration(Some(config.as_ref()))
            .build();
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            t.evaluate(&[SkyKey::new(key)], false)
        }))
        .expect_err("a configured target created outside an analysis scope");
        let message = panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        // The evaluator rethrows the SkyFunction's exception wrapped, with the node's context
        // (AbstractParallelEvaluator.java:548 Evaluate.run).
        assert!(
            message.starts_with("Unrecoverable error while evaluating node '"),
            "{message}"
        );
        // The node that creates the target is keyed by the trimmed configuration (the requested
        // key delegates to it), so the message names that configuration's checksum.
        let node = message
            .split("config=BuildConfigurationKey[")
            .nth(1)
            .and_then(|rest| rest.split(']').next())
            .unwrap_or_default();
        assert_eq!(node.len(), 64, "{message}");
        assert_eq!(
            message.lines().last(),
            Some(
                format!(
                    "Caused by: IllegalStateException: Already in execution phase filegroup rule //a:outside {node}"
                )
                .as_str()
            ),
            "{message}"
        );
    }
}

/// The value of precomputed `variable` in `evaluator`'s graph, if it holds one.
/// [`SkyframeExecutor::call_uninterruptibly`] over `evaluator` (the evaluator's interrupt flag
/// follows the command thread's), for callers that hold an evaluator without its executor (the
/// server's sync, `dropConfiguredTargetsNow`).
// Java: com/google/devtools/build/lib/concurrent/Uninterruptibles.java:30 Uninterruptibles.callUninterruptibly
pub(crate) fn call_uninterruptibly_on<T>(
    evaluator: &Evaluator,
    call: impl Fn() -> Result<T, Interrupted>,
) -> T {
    let mut interrupted = false;
    let result = loop {
        // A pending interrupt makes the call throw InterruptedException, which clears it.
        if blaze_shell::thread_interrupt::interrupted()
            | evaluator
                .interrupt_flag()
                .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            interrupted = true;
        }
        match call() {
            Ok(value) => break value,
            Err(Interrupted) => interrupted = true,
        }
    };
    if interrupted {
        // Thread.currentThread().interrupt(): the thread's listeners set the evaluator's flag.
        blaze_shell::thread_interrupt::interrupt_current();
        evaluator
            .interrupt_flag()
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
    result
}

pub(crate) fn graph_precomputed(
    evaluator: &Evaluator,
    variable: &blaze_skyframe::precomputed::Precomputed<Arc<BuildOptions>>,
) -> Option<Arc<BuildOptions>> {
    let value = evaluator.get_existing_value(&SkyKey::new(variable.get_key()))?;
    let value = value
        .downcast_ref::<blaze_skyframe::precomputed::PrecomputedValue>()
        .expect("a PrecomputedValue");
    Some((*variable.downcast(value)).clone())
}

/// The exec transition's handle carries its module's heap stamp (the builtins_injection_test
/// SIGSEGV of 2026-12-23: an UNKNOWN stamp let a later fixture's transition at a freed module's
/// address take that module's memo entry).
#[cfg(test)]
mod exec_transition_callable_tests {
    use starlark::values::{FrozenHeap, OwnedFrozenValue};

    use super::exec_transition_callable;

    #[test]
    fn blaze_only_the_exec_transition_handle_carries_its_module_heap_stamp() {
        let heap = FrozenHeap::new();
        let stamp = blaze_starlark::heap_stamp::mark(&heap);
        let frozen = heap.alloc("transition");
        let owner = heap.into_ref();
        blaze_starlark::heap_stamp::register_owner(&owner, stamp);
        // SAFETY: `frozen` lives on `owner`'s heap, which `value` holds.
        let value = unsafe { OwnedFrozenValue::new(owner, frozen) };
        let handle = exec_transition_callable(frozen, &value);
        assert_eq!(handle.heap_stamp(), stamp);
        if cfg!(debug_assertions) {
            assert!(
                handle.heap_stamp() != blaze_starlark::heap_stamp::HeapStamp::UNKNOWN,
                "the module's stamp, not UNKNOWN"
            );
        }
    }
}

/// Root's B-5: the receiver choice reads `--rewind_lost_inputs` from the command's options, also
/// for a command that does not execute (SequencedSkyframeExecutor.java:330, :342).
#[cfg(test)]
mod rewinding_enabled_tests {
    use blaze_optdefs::command::build_request_options::BuildRequestOptions;
    use blaze_optdefs::command::common_command_options::CommonCommandOptions;
    use blaze_options::{OptionsClass, OptionsParser};

    use super::rewinding_enabled;

    fn parser(with_build_request_options: bool, args: &[&str]) -> OptionsParser {
        let classes = if with_build_request_options {
            vec![CommonCommandOptions::class(), BuildRequestOptions::class()]
        } else {
            vec![CommonCommandOptions::class()]
        };
        let mut parser = OptionsParser::builder()
            .options_classes(&classes)
            .build()
            .unwrap_or_else(|e| e.throw());
        parser
            .parse(args)
            .unwrap_or_else(|e| panic!("{}", e.get_message()));
        parser
    }

    #[test]
    fn rewinding_is_read_from_the_command_options_without_an_execution() {
        // The default is true (BuildRequestOptions.java:374).
        assert!(rewinding_enabled(&parser(true, &[])));
        assert!(rewinding_enabled(&parser(true, &["--rewind_lost_inputs"])));
        assert!(!rewinding_enabled(&parser(
            true,
            &["--norewind_lost_inputs"]
        )));
        // A command without BuildRequestOptions (Java: `buildRequestOptions != null && ...`).
        assert!(!rewinding_enabled(&parser(false, &[])));
    }
}
