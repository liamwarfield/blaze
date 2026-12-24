//! `ExecutionTool`: sets up the executor (strategies, contexts, action log directory, execroot
//! output directories) and runs the execution phase; plus the `BuildSummaryStatsModule` and
//! `UiStateTracker.buildComplete` summary lines.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
use std::time::Instant;

use blaze_actions::Artifact;
use blaze_actions::actions::artifact_factory::ArtifactFactory;
use blaze_bep::metrics::criticalpath::{
    AggregatedCriticalPath, CanBeShared, CriticalPathComputer, CriticalPathEvent,
};
use blaze_events::java_format::java_format_fixed;
use blaze_events::{
    Clock, Event, EventBus, EventHandler, ExtendedEventHandler, JavaClock, OutputFilter, Postable,
    nano_time_of,
};
use blaze_exec::actions::CacheCheckAction;
use blaze_exec::actions::action_cache_checker::{
    ActionCacheChecker, ActionCacheCheckerCacheConfig, ExecutionFilter, NoProxies,
};
use blaze_exec::actions::action_execution::ActionContextRef;
use blaze_exec::actions::cache::{
    ActionCache, ActionCacheStatistics, CompactPersistentActionCache, PostableActionCacheStats,
};
use blaze_exec::actions::resource_manager::{ResourceManager, configure_resource_manager};
use blaze_exec::analysis::actions::symlink_tree_action::SymlinkTreeActionContext;
use blaze_exec::analysis::test::test_runner_action::SpawnExecutedEventChangePhase;
use blaze_exec::exec::action_execution_context::SpawnExecutedEvent;
use blaze_exec::exec::bin_tools::BinTools;
use blaze_exec::exec::evaluation_stack::on_evaluation_stack;
use blaze_exec::exec::exec_command_environment::ExecCommandEnvironment;
use blaze_exec::exec::executor_setup::{
    ModuleSpawnStrategyRegistration, RemoteModuleContributions,
    build_spawn_strategy_registry_with_modules, spawn_cache_context_type,
};
use blaze_exec::exec::module_action_context_registry::{
    Builder as ModuleActionContextRegistryBuilder, ContextType, ModuleActionContextRegistry,
    RegisteredContext,
};
use blaze_exec::exec::module_output_service::AbruptExitOrInterrupted;
use blaze_exec::exec::spawn_log_context::SpawnLogContext;
use blaze_exec::exec::spawn_strategy_registry::AbruptExitException;
use blaze_exec::exec::spawn_strategy_registry::SpawnStrategyRegistry;
use blaze_exec::exec::spawn_strategy_resolver::SpawnStrategyResolver;
use blaze_exec::exec::symlink_tree_strategy::SymlinkTreeStrategy;
use blaze_exec::runtime::spawn_stats::SpawnStats;
use blaze_exec::sandbox::sandbox_module::SandboxModule;
use blaze_optdefs::command::execution_options::ExecutionOptions;
use blaze_optdefs::misc::dynamic_execution_options::DynamicExecutionOptions;
use blaze_optdefs::misc::local_execution_options::LocalExecutionOptions;
use blaze_optdefs::misc::remote_options::RemoteOptions;
use blaze_optdefs::misc::sandbox_options::SandboxOptions;
use blaze_optdefs::misc::worker_options::WorkerOptions;
use blaze_options::Options;
use blaze_sky_exec::action_execution_function::SkyframeContainingPackageRootLookup;
use blaze_sky_exec::events::{
    ActionCompletionEvent, ActionResultReceivedEvent, ActionStartedEvent, DiscoveredInputsEvent,
    TargetCompleteEvent, TopLevelTargetPendingExecutionEvent, downcast_event,
};
use blaze_sky_exec::keys::{BuildDriverKey, TestCompletionKey, artifact_key};
use blaze_sky_exec::skyframe_action_executor::{
    ActionCacheSetup, ActionContexts, ArtifactFactoryResolver, CachedActionEvent,
    ContainingPackageRootLookup, OutputPermissions, SkyframeActionExecutor,
    SkyframeActionExecutorConfig,
};
use blaze_skyframe::{EvaluationContext, EvaluationResult, Evaluator, Interrupted, SkyKey};
use blaze_vfs::{FileSystemRef, Path};
use indexmap::IndexMap;
use parking_lot::Mutex;
use std::any::TypeId;

/// Where and how the execution phase runs.
pub struct ExecutionToolConfig {
    /// The workspace's action cache (`env.getBlazeWorkspace()`'s `actionCache`).
    pub persistent_action_cache: Arc<PersistentActionCacheHolder>,
    pub file_system: FileSystemRef,
    pub output_base: Path,
    /// `<output_base>/execroot/<workspace name>`.
    pub exec_root: Path,
    /// The install base holding `linux-sandbox`, `process-wrapper` and `embedded_tools`.
    pub install_base: Path,
    /// `env.getBlazeWorkspace().getBinTools()`: the runtime makes it once
    /// (`BinTools.forProduction` in `BlazeRuntime.newRuntime`); the modules read it from the
    /// workspace (StandaloneModule.java:88, AbstractSandboxSpawnRunner.java:88,
    /// WorkerModule.java:244, ProcessWrapper.java:78).
    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:212 BlazeWorkspace.getBinTools
    pub bin_tools: Arc<BinTools>,
    pub client_env: IndexMap<String, String>,
    pub keep_going: bool,
    pub verbose_failures: bool,
    /// `--jobs`.
    pub jobs: usize,
    /// `CommandEnvironment.getCommandId().toString()` (empty for tools without a command).
    pub command_id: String,
    /// The command's `ExecutionOptions`, `SandboxOptions` and `LocalExecutionOptions` (`None`:
    /// the defaults, with `verbose_failures` from above).
    pub execution_options: Option<ExecutionOptions>,
    pub sandbox_options: Option<SandboxOptions>,
    pub local_execution_options: Option<LocalExecutionOptions>,
    /// The command's `RemoteOptions`, `DynamicExecutionOptions` and `WorkerOptions` (`None`: the
    /// defaults), which the modules' `registerSpawnStrategies` read
    /// (`blaze_exec::exec::executor_setup`).
    pub remote_options: Option<RemoteOptions>,
    pub dynamic_execution_options: Option<DynamicExecutionOptions>,
    pub worker_options: Option<WorkerOptions>,
    /// `pkgLocator.getPathEntries()` (the sandbox mounts those under /tmp).
    pub package_path_entries: Vec<Path>,
    /// `--repo_contents_cache` (the sandbox mounts it when under /tmp).
    pub repo_contents_cache_path: Option<Path>,
    /// `--test_arg`s (`TestOptions.testArguments`).
    pub test_arguments: Vec<String>,
    /// `BlazeDirectories.getActionTempsDirectory(execRoot)`:
    /// `<execroot>/bazel-out/_tmp/actions`, where action stdout/stderr files live.
    pub action_temps_directory: Path,
    /// `--experimental_writable_outputs` (`CoreOptions.experimentalWritableOutputs`).
    pub writable_outputs: bool,
    /// `--archived_tree_artifact_mnemonics_filter` (`CoreOptions.archivedArtifactsMnemonicsFilter`),
    /// which `SkyframeActionExecutor.archivedTreeArtifactsEnabledForMnemonic` reads; `None` is the
    /// default (`-.*`).
    pub archived_artifacts_mnemonics_filter:
        Option<blaze_optdefs::common::regex_filter::RegexFilter>,
    /// `--experimental_throttle_action_cache_check` (`CoreOptions.throttleActionCacheCheck`,
    /// default true), which `SkyframeActionExecutor.prepareForExecution` reads.
    // Java: com/google/devtools/build/lib/analysis/config/CoreOptions.java:1108 CoreOptions.throttleActionCacheCheck
    pub throttle_action_cache_check: bool,
    /// The command's `ActionOutputDirectoryHelper`, made on the first use
    /// (`env.getOutputDirectoryHelper()`), which `createBuilder` hands to the executor.
    // Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:1055 CommandEnvironment.getOutputDirectoryHelper
    pub output_directory_helper:
        Arc<blaze_exec::actions::action_output_directory_helper::CommandOutputDirectoryHelper>,
    /// The reporter's `OutputFilter` from `--output_filter` / `--auto_output_filter`
    /// (`Reporter.setOutputFilter`); `None` is `OutputFilter.OUTPUT_EVERYTHING`.
    pub output_filter: Option<Arc<dyn OutputFilter>>,
    /// What the command's `RemoteModule` contributes (strategy "remote", spawn cache, input
    /// prefetcher, remote output tree, action execution salt); the default is a command without
    /// any remote option.
    pub remote: RemoteModuleContributions,
    /// The `registerSpawnStrategies` of the runtime's modules other than Bazel's built-in ones,
    /// in module order (none in the `blaze` binary; a test's modules).
    // Java: com/google/devtools/build/lib/runtime/BlazeModule.java:329 BlazeModule.registerSpawnStrategies
    pub module_spawn_strategy_registrations: Vec<ModuleSpawnStrategyRegistration>,
    /// The `registerActionContexts` of the runtime's other modules, in module order (after
    /// Bazel's built-in modules, whose contexts the execution tool registers itself).
    pub module_action_context_registrations:
        Vec<blaze_exec::exec::executor_setup::ModuleActionContextRegistration>,
    /// The runtime's modules' names (`BlazeModule.toString()`, the class's simple name), in
    /// module order: `ExecutionTool.<init>` profiles each module's `executorInit`,
    /// `registerActionContexts` and `registerSpawnStrategies` under them. The entries of
    /// [`ExecutionToolConfig::module_action_context_registrations`] are the same modules'.
    pub module_names: Vec<&'static str>,
    /// The runtime's `BugReporter` (`runtime.getBugReporter()`, which the executor's rewind
    /// strategy reports through); `None` is `BugReporter.defaultInstance()`.
    pub bug_reporter: Option<Arc<dyn blaze_util::bug_report::BugReporter>>,
    /// `env.getInvocationPolicy().getStrategyPolicy()` (the default instance when the policy
    /// has none), which `SpawnStrategyRegistry.builder` applies to the registered strategies.
    pub strategy_policy: blaze_protos::blaze::strategy_policy::StrategyPolicy,
}

/// `Actions.getAction(graph, actionLookupData)` on the command's Skyframe graph, for
/// `CriticalPathComputer.actionChangePruned`; `None` when the graph is gone (Java's
/// `graph == null`).
///
/// PORT: Java hands the computer the graph (`WalkableGraph`); blaze_buildtool cannot read the
/// action lookup values (blaze_runtime's `print_action::get_action` does), so the command
/// passes this read.
pub type ActionGraph =
    Arc<dyn Fn(&blaze_actions::ActionLookupData) -> Option<blaze_actions::ActionRef> + Send + Sync>;

/// `BuildSummaryStatsModule` + the `UiStateTracker` counters, as an event-bus subscriber.
///
/// PORT: the `CriticalPathComputer` that `executorInit` registers on the event bus is called from
/// here (its `@Subscribe` methods take the events' parts, see `blaze_bep::metrics::criticalpath`).
// Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:52 BuildSummaryStatsModule
pub struct ExecutionEventCollector {
    pub spawn_stats: SpawnStats,
    /// `UiStateTracker.actionsCompleted`.
    pub actions_completed: AtomicI32,
    pub target_complete_events: Mutex<Vec<TargetCompleteEvent>>,
    /// Further subscribers (`AggregatingTestListener`, BEP).
    pub forward: Mutex<Vec<Arc<dyn EventBus>>>,
    /// `criticalPathComputer`: set by `executorInit` with `--experimental_enable_critical_path_profiling`.
    critical_path_computer: Mutex<Option<Arc<CriticalPathComputer>>>,
    /// The computer's `graph`, set with it by `executorInit`.
    action_graph: Mutex<Option<ActionGraph>>,
    /// `statsSummary` (`--experimental_stats_summary`), set by `executorInit`.
    stats_summary: AtomicBool,
    /// `commandStartMillis` (`env.getCommandStartTime()`).
    command_start_millis: AtomicI64,
    /// `executionStartMillis`.
    execution_start_millis: AtomicI64,
    /// `executionEndMillis`.
    execution_end_millis: AtomicI64,
    /// `executionStarted`.
    execution_started: AtomicBool,
    /// Whether `executorInit` ran (the build's `ExecutionTool` was constructed).
    executor_initialized: AtomicBool,
    /// The `criticalPath` of the last `buildComplete` when a computer existed: the BEP's
    /// `BuildToolLogCollection` value "critical path" (`criticalPath.toString()`).
    ///
    /// PORT: Java adds the value to the build result inside `buildComplete`; the BEP side of the
    /// command (which owns the collection) reads it from here.
    critical_path_tool_log: Mutex<Option<String>>,
    /// The clock of the summary (`BlazeClock.instance()`).
    clock: Arc<dyn Clock>,
}

impl ExecutionEventCollector {
    pub fn new() -> ExecutionEventCollector {
        ExecutionEventCollector::with_clock(Arc::new(JavaClock))
    }

    /// `beforeCommand` with an injectable clock (Java's `BlazeClock.instance()`).
    // Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:70 BuildSummaryStatsModule.beforeCommand
    pub fn with_clock(clock: Arc<dyn Clock>) -> ExecutionEventCollector {
        ExecutionEventCollector {
            spawn_stats: SpawnStats::new(),
            actions_completed: AtomicI32::new(0),
            target_complete_events: Mutex::new(Vec::new()),
            forward: Mutex::new(Vec::new()),
            critical_path_computer: Mutex::new(None),
            action_graph: Mutex::new(None),
            stats_summary: AtomicBool::new(false),
            command_start_millis: AtomicI64::new(0),
            execution_start_millis: AtomicI64::new(0),
            execution_end_millis: AtomicI64::new(0),
            execution_started: AtomicBool::new(false),
            executor_initialized: AtomicBool::new(false),
            critical_path_tool_log: Mutex::new(None),
            clock,
        }
    }

    /// `commandStartMillis = env.getCommandStartTime()` (`beforeCommand`).
    pub fn set_command_start_millis(&self, command_start_millis: i64) {
        self.command_start_millis
            .store(command_start_millis, Ordering::SeqCst);
    }

    /// `executorInit`: called when the build's `ExecutionTool` is constructed. With
    /// `--experimental_enable_critical_path_profiling` (the default) a `CriticalPathComputer` is
    /// registered; `can_be_shared` is `Actions.canBeShared` with the executor's action key
    /// context (see [`can_be_shared_with_executor`]).
    // Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:90 BuildSummaryStatsModule.executorInit
    pub fn executor_init(
        &self,
        enable_critical_path_profiling: bool,
        stats_summary: bool,
        can_be_shared: CanBeShared,
        action_graph: ActionGraph,
    ) {
        // PORT: Blaze creates the executor before the analysis; the command calls this where
        // Java constructs the ExecutionTool, which happens once per build.
        if self.executor_initialized.swap(true, Ordering::SeqCst) {
            return;
        }
        let enabled = enable_critical_path_profiling;
        self.stats_summary.store(stats_summary, Ordering::SeqCst);
        if enabled {
            *self.critical_path_computer.lock() =
                Some(Arc::new(CriticalPathComputer::new(can_be_shared)));
            *self.action_graph.lock() = Some(action_graph);
        }
    }

    /// Whether `executorInit` ran (the build's `ExecutionTool` was constructed).
    pub fn executor_initialized(&self) -> bool {
        self.executor_initialized.load(Ordering::SeqCst)
    }

    /// Whether `executorInit` registered a critical path computer.
    pub fn has_critical_path_computer(&self) -> bool {
        self.critical_path_computer.lock().is_some()
    }

    // Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:121 BuildSummaryStatsModule.markExecutionPhaseStarted
    fn mark_execution_phase_started(&self) {
        // TODO(ulfjack): Make sure to use the same clock as for commandStartMillis.
        self.execution_start_millis
            .store(self.clock.current_time_millis(), Ordering::SeqCst);
    }

    /// `@Subscribe executionPhaseFinish(ExecutionFinishedEvent)`.
    ///
    /// PORT: the `ExecutionFinishedEvent` (`ExecutionTool.unconditionalExecutionPhaseFinalizations`)
    /// is not posted by the execution side; the command calls this where Java posts it.
    // Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:131 BuildSummaryStatsModule.executionPhaseFinish
    pub fn execution_phase_finish(&self) {
        self.execution_end_millis
            .store(self.clock.current_time_millis(), Ordering::SeqCst);
    }

    /// The "critical path" value of the build tool logs, when `buildComplete` computed one.
    pub fn critical_path_tool_log(&self) -> Option<String> {
        self.critical_path_tool_log.lock().clone()
    }

    /// The `@Subscribe` methods of the `CriticalPathComputer` registered by `executorInit`.
    fn post_to_critical_path_computer(&self, event: &Arc<dyn Postable>) {
        let Some(computer) = self.critical_path_computer.lock().clone() else {
            return;
        };
        if let Some(e) = downcast_event::<DiscoveredInputsEvent>(event) {
            // Java: com/google/devtools/build/lib/metrics/criticalpath/CriticalPathComputer.java:219 CriticalPathComputer.discoverInputs
            computer.discover_inputs(&e.action, nano_time_of(e.start_time_nanos), &e.metrics);
        } else if let Some(e) = downcast_event::<ActionStartedEvent>(event) {
            // Java: com/google/devtools/build/lib/metrics/criticalpath/CriticalPathComputer.java:232 CriticalPathComputer.actionStarted
            computer.action_started(&e.action, nano_time_of(e.nano_time_start));
        } else if let Some(e) = downcast_event::<ActionCompletionEvent>(event) {
            // Java: com/google/devtools/build/lib/metrics/criticalpath/CriticalPathComputer.java:305 CriticalPathComputer.actionComplete
            computer.action_complete(
                &e.action,
                nano_time_of(e.related_time_start),
                nano_time_of(e.finish_time),
            );
        } else if let Some(e) = downcast_event::<CachedActionEvent>(event) {
            // Java: com/google/devtools/build/lib/metrics/criticalpath/CriticalPathComputer.java:291 CriticalPathComputer.actionCached
            computer.action_cached(
                &e.action,
                nano_time_of(e.nano_time_start),
                nano_time_of(e.nano_time_finish),
            );
        } else if let Some(e) = downcast_event::<SpawnExecutedEvent>(event) {
            // Java: com/google/devtools/build/lib/metrics/criticalpath/CriticalPathComputer.java:148 CriticalPathComputer.spawnExecuted
            // getActionMetadata().getPrimaryOutput(): the action's primary output artifact.
            let primary_output = e
                .get_action_primary_output()
                .and_then(|o| o.as_any().downcast_ref::<Artifact>());
            let spawn_result = e.get_spawn_result();
            computer.spawn_executed(
                primary_output,
                spawn_result.get_metrics(),
                spawn_result.get_runner_name(),
                spawn_result.get_runner_subtype(),
                spawn_result.was_remote(),
            );
        } else if let Some(e) = downcast_event::<SpawnExecutedEventChangePhase>(event) {
            // Java: com/google/devtools/build/lib/metrics/criticalpath/CriticalPathComputer.java:137 CriticalPathComputer.nextCriticalPathPhase
            computer.next_critical_path_phase(&blaze_actions::Action::get_primary_output(
                &**e.get_action(),
            ));
        } else if let Some(e) =
            downcast_event::<blaze_sky_exec::events::ActionChangePrunedEvent>(event)
        {
            // Java: com/google/devtools/build/lib/metrics/criticalpath/CriticalPathComputer.java:318 CriticalPathComputer.actionChangePruned
            // if (graph == null) return;
            let Some(graph) = self.action_graph.lock().clone() else {
                return;
            };
            let Some(action) = graph(&e.action_lookup_data) else {
                return;
            };
            // if (!(Actions.getAction(graph, actionLookupData) instanceof Action action)) return;
            if blaze_exec::actions::action_template::as_action_template(&*action).is_some() {
                return;
            }
            computer.action_change_pruned(Some(&action), e.finish_time_nanos);
        } else if let Some(e) = downcast_event::<
            blaze_sky_exec::rewinding::action_rewound_event::ActionRewoundEvent,
        >(event)
        {
            // Java: com/google/devtools/build/lib/metrics/criticalpath/CriticalPathComputer.java:339 CriticalPathComputer.actionRewound
            computer.action_rewound(
                &e.failed_rewound_action,
                nano_time_of(e.relative_action_start_time),
                nano_time_of(e.relative_action_finish_time),
            );
        }
    }
}

impl EventBus for ExecutionEventCollector {
    fn post(&self, event: Arc<dyn Postable>) {
        self.post_to_critical_path_computer(&event);
        if let Some(e) = downcast_event::<ActionResultReceivedEvent>(&event) {
            // Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:136 BuildSummaryStatsModule.actionResultReceived
            self.spawn_stats
                .count_action_result(e.action_result.spawn_results());
        } else if downcast_event::<ActionCompletionEvent>(&event).is_some() {
            // Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:142 BuildSummaryStatsModule.actionCompletion
            self.spawn_stats.increment_action_count();
            // Java: com/google/devtools/build/lib/runtime/UiStateTracker.java:619 UiStateTracker.actionCompletion
            self.actions_completed.fetch_add(1, Ordering::SeqCst);
        } else if let Some(e) = downcast_event::<PostableActionCacheStats>(&event) {
            // Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:148 BuildSummaryStatsModule.actionCacheStats
            self.spawn_stats
                .record_action_cache_stats(e.as_proto().hits);
        } else if let Some(e) = downcast_event::<TargetCompleteEvent>(&event) {
            self.target_complete_events.lock().push(e.clone());
        } else if downcast_event::<crate::buildtool::buildevent::ExecutionStartingEvent>(&event)
            .is_some()
        {
            // Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:104 BuildSummaryStatsModule.executionPhaseStarting
            // PORT: Blaze's path without merged analysis and execution also evaluates
            // BuildDriverKeys, which post TopLevelTargetPendingExecutionEvents that Java posts only
            // with Skymeld; the flag keeps them from moving the start marked here.
            self.execution_started.store(true, Ordering::SeqCst);
            self.mark_execution_phase_started();
        } else if downcast_event::<TopLevelTargetPendingExecutionEvent>(&event).is_some() {
            // Skymeld-specific marking of the start of execution. Multiple instances of this
            // event might be fired during the build, but we make sure to only mark the start of
            // the execution phase when the first one is received.
            // Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:113 BuildSummaryStatsModule.executionPhaseStarting
            if self
                .execution_started
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                self.mark_execution_phase_started();
            }
        }
        let forward = self.forward.lock().clone();
        for f in forward {
            f.post(event.clone());
        }
    }
}

/// `Actions.canBeShared(actionKeyContext, a, b)` with the executor's `ActionKeyContext`, for the
/// `CriticalPathComputer` of `executorInit`.
///
/// PORT: the same port as `blaze_sky_exec::skyframe_action_executor::can_be_shared` (private
/// there); the action keys may run Starlark callbacks, so they are computed on an
/// evaluation-sized stack. An interrupted key computation answers false (the computer then
/// reports the duplicate output as Java's `IllegalStateException` does).
// Java: com/google/devtools/build/lib/actions/Actions.java:85 Actions.canBeShared
pub fn can_be_shared_with_executor(executor: Arc<SkyframeActionExecutor>) -> CanBeShared {
    Arc::new(move |a, b| {
        let action_key_context = executor.get_action_key_context();
        let (key_a, key_b) = on_evaluation_stack(|| {
            (
                a.get_key(action_key_context, None).ok(),
                b.get_key(action_key_context, None).ok(),
            )
        });
        let (Some(key_a), Some(key_b)) = (key_a, key_b) else {
            return false;
        };
        if !(a.get_mnemonic() == b.get_mnemonic() && key_a == key_b) {
            return false;
        }
        // Uses a standard comparison technique for shareable actions.
        if a.is_shareable() && b.is_shareable() {
            return artifacts_equal_without_owner(
                &a.get_mandatory_inputs().to_list(),
                &b.get_mandatory_inputs().to_list(),
            ) && artifacts_equal_without_owner(&a.get_outputs(), &b.get_outputs());
        }
        // If this is reached, at least one action is not shareable. If the actions differ on
        // this, they cannot be shared.
        if a.is_shareable() || b.is_shareable() {
            return false;
        }
        // If the artifacts are in fact equal (with owners), these are aliases of the same action
        // and not in conflict with each other.
        *a.get_mandatory_inputs().to_list() == *b.get_mandatory_inputs().to_list()
            && a.get_outputs() == b.get_outputs()
    })
}

// Java: com/google/devtools/build/lib/actions/Actions.java:145 Actions.artifactsEqualWithoutOwner
fn artifacts_equal_without_owner(collection1: &[Artifact], collection2: &[Artifact]) -> bool {
    if collection1.len() != collection2.len() {
        return false;
    }
    collection1
        .iter()
        .zip(collection2)
        .all(|(a1, a2)| a1.equals_without_owner(a2))
}

/// The part of a module's `registerActionContexts` that needs the command's state, which the
/// command supplies for the module named `module` (`BlazeModule.toString()`, the simple class
/// name); an `Err` is the `AbruptExitException` it throws.
///
/// PORT: Java's modules hold the command's state themselves (fields set in `beforeCommand` and
/// `executorInit`); Blaze's module objects hold none, so the command hands the execution tool
/// these registrations of BazelWorkspaceStatusModule, StandaloneModule, BazelRulesModule,
/// BazelStrategyModule and IncludeScanningModule (RemoteModule's comes from
/// [`ExecutionToolConfig::remote`], NoSpawnCacheModule's needs nothing). The execution tool runs
/// each at its module's place in `Bazel.BAZEL_MODULES` order, after that module's own hook.
// Java: com/google/devtools/build/lib/runtime/BlazeModule.java:314 BlazeModule.registerActionContexts
pub struct PerBuildRegistration {
    pub module: &'static str,
    /// Contexts the module hands the executor outside the registry (Java: `ExecutorBuilder` in
    /// its `executorInit`, or a value Blaze reads as a context where Java reads an options
    /// class); registered at the module's place, not logged.
    pub executor_contexts: Vec<(TypeId, ActionContextRef)>,
    pub register: Box<
        dyn Fn(
                &mut ModuleActionContextRegistryBuilder,
                &ExecCommandEnvironment,
            ) -> Result<(), AbruptExitException>
            + Send
            + Sync,
    >,
}

impl PerBuildRegistration {
    pub fn new(
        module: &'static str,
        register: impl Fn(
            &mut ModuleActionContextRegistryBuilder,
            &ExecCommandEnvironment,
        ) -> Result<(), AbruptExitException>
        + Send
        + Sync
        + 'static,
    ) -> PerBuildRegistration {
        PerBuildRegistration {
            module,
            executor_contexts: Vec::new(),
            register: Box::new(register),
        }
    }

    /// Adds a context outside the registry (see [`PerBuildRegistration::executor_contexts`]).
    pub fn with_executor_context(
        mut self,
        type_id: TypeId,
        context: ActionContextRef,
    ) -> PerBuildRegistration {
        self.executor_contexts.push((type_id, context));
        self
    }
}

/// The modules of `Bazel.BAZEL_MODULES` that register action contexts, in that order: where a
/// per-build registration runs when the config names no runtime modules (a config without the
/// runtime's module list: the replay tool, tests).
// Java: com/google/devtools/build/lib/bazel/Bazel.java:41 Bazel.BAZEL_MODULES
const ACTION_CONTEXT_MODULE_ORDER: [&str; 8] = [
    "NoSpawnCacheModule",
    "BazelWorkspaceStatusModule",
    "RemoteModule",
    "SpawnLogModule",
    "StandaloneModule",
    "BazelRulesModule",
    "BazelStrategyModule",
    "IncludeScanningModule",
];

/// The `TypeId` the spawn strategy registry is registered under as Java's
/// `DynamicStrategyRegistry.class`.
///
/// PORT: the executor reads the strategy registry through
/// `ActionContextRegistry::get_spawn_strategy_registry`, not by this type; the key gives the
/// registration its own entry, as Java's class does.
struct DynamicStrategyRegistryKey;

/// The same for `RemoteLocalFallbackRegistry.class` (see [`DynamicStrategyRegistryKey`]).
struct RemoteLocalFallbackRegistryKey;

/// A registration the execution tool runs at its module's place in the module loop.
enum BuiltInRegistration<'a> {
    /// `NoSpawnCacheModule.registerActionContexts`.
    NoSpawnCache,
    /// `RemoteModule.registerActionContexts` and the contexts of `RemoteModule.executorInit`
    /// (from [`ExecutionToolConfig::remote`]).
    Remote,
    /// A registration the command supplies (see [`PerBuildRegistration`]).
    PerBuild(&'a PerBuildRegistration),
}

impl BuiltInRegistration<'_> {
    fn module(&self) -> &'static str {
        match self {
            BuiltInRegistration::NoSpawnCache => "NoSpawnCacheModule",
            BuiltInRegistration::Remote => "RemoteModule",
            BuiltInRegistration::PerBuild(registration) => registration.module,
        }
    }

    /// Runs the registration unless an earlier module's failed (Java stops at the first
    /// `AbruptExitException`).
    fn run(
        &self,
        registry_builder: &mut ModuleActionContextRegistryBuilder,
        contexts: &mut ActionContexts,
        config: &ExecutionToolConfig,
        env: &ExecCommandEnvironment,
        error: &mut Option<AbruptExitException>,
    ) {
        if error.is_some() {
            return;
        }
        match self {
            BuiltInRegistration::NoSpawnCache => {
                // registryBuilder.register(SpawnCache.class, SpawnCache.NO_CACHE, "no-cache").
                // NO_CACHE is an instance of an anonymous class, whose simple name is empty.
                // Java: com/google/devtools/build/lib/runtime/NoSpawnCacheModule.java:25 NoSpawnCacheModule.registerActionContexts
                registry_builder.register(
                    spawn_cache_context_type(),
                    RegisteredContext::new(
                        Arc::new(blaze_exec::exec::action_execution_context::no_cache()),
                        "",
                    ),
                    &["no-cache"],
                );
            }
            BuiltInRegistration::Remote => {
                // PORT: RemoteModule.executorInit hands these to the executor through
                // ExecutorBuilder, before its registerActionContexts; they are no registry
                // entries.
                // Java: com/google/devtools/build/lib/remote/RemoteModule.java:1241 RemoteModule.executorInit
                config
                    .remote
                    .register_executor_contexts(&mut |type_id, ctx| {
                        contexts.register_raw(type_id, ctx)
                    });
                config.remote.register_action_contexts(registry_builder);
            }
            BuiltInRegistration::PerBuild(registration) => {
                for (type_id, ctx) in &registration.executor_contexts {
                    contexts.register_raw(*type_id, ctx.clone());
                }
                if let Err(e) = (registration.register)(registry_builder, env) {
                    *error = Some(e);
                }
            }
        }
    }
}

/// The identifying type `SymlinkTreeActionContext`, stored as
/// `Arc<dyn SymlinkTreeActionContext>`.
fn symlink_tree_context_type() -> ContextType {
    ContextType::of::<Arc<dyn SymlinkTreeActionContext>>(
        "interface com.google.devtools.build.lib.analysis.actions.SymlinkTreeActionContext",
        "SymlinkTreeActionContext",
    )
}

/// The identifying type `WorkspaceStatusAction.Context`, stored as
/// `Arc<dyn WorkspaceStatusActionContext>` (`bazel_workspace_status_module::workspace_status_context_entry`).
pub fn workspace_status_context_type() -> ContextType {
    ContextType::of::<
        Arc<dyn blaze_exec::analysis::actions::bazel_workspace_status_module::WorkspaceStatusActionContext>,
    >(
        "interface com.google.devtools.build.lib.analysis.WorkspaceStatusAction$Context",
        "Context",
    )
}

/// The identifying type `TestActionContext`, stored as `Arc<dyn TestActionContext>`.
pub fn test_action_context_type() -> ContextType {
    ContextType::of::<Arc<dyn blaze_exec::analysis::test::test_action_context::TestActionContext>>(
        "interface com.google.devtools.build.lib.analysis.test.TestActionContext",
        "TestActionContext",
    )
}

/// The execution of one build, in Java's three steps: [`create_execution`] when the command's
/// `SkyframeExecutor` is created (the `SkyframeActionExecutor` it registers its functions with,
/// and the command's modules' `beforeCommand`); [`PreparedExecution::construct_execution_tool`]
/// where `BuildTool` constructs the `ExecutionTool` (its registries); and
/// [`PreparedExecution::prepare_for_execution_phase`] where execution starts
/// (`ExecutionTool.prepareForExecution`: the output service, the action log directory, the action
/// cache).
/// `ExecutorLifecycleListener`: told when the executor is created and when the execution phase
/// starts and ends.
///
/// PORT: `executorCreated` is run by the build command (blaze_runtime `executor_created`), and
/// `executionPhaseStarting`'s arguments (the action graph, the top-level artifacts, the
/// ephemeral check) are not passed: IncludeScanningModule's listener, the only one at the pin,
/// reads none of them. `executionPhaseEnding` is called by [`PreparedExecution::shutdown`] and
/// [`PreparedExecution::execution_phase_ending`].
// Java: com/google/devtools/build/lib/exec/ExecutorLifecycleListener.java:35 ExecutorLifecycleListener
pub trait ExecutorLifecycleListener: Send + Sync {
    /// `toString()` (the profile task's name).
    fn to_string_java(&self) -> String;
    // Java: com/google/devtools/build/lib/exec/ExecutorLifecycleListener.java ExecutorLifecycleListener.executionPhaseStarting
    fn execution_phase_starting(&self);
    /// The end of the execution phase.
    // Java: com/google/devtools/build/lib/exec/ExecutorLifecycleListener.java:55 ExecutorLifecycleListener.executionPhaseEnding
    fn execution_phase_ending(&self);
}

pub struct PreparedExecution {
    pub executor: Arc<SkyframeActionExecutor>,
    pub sandbox_module: SandboxModule,
    pub spawn_log_context: Option<Arc<dyn SpawnLogContext>>,
    /// The command's resource manager (`CommandEnvironment.getLocalResourceManager`).
    pub resource_manager: Arc<ResourceManager>,
    /// The workspace's action cache, which `saveActionCache` saves.
    persistent_action_cache: Arc<PersistentActionCacheHolder>,
    /// What `CommandEnvironment` gives the execution layer.
    env: ExecCommandEnvironment,
    /// See [`PerBuildRegistration`].
    per_build_registrations: Vec<PerBuildRegistration>,
    action_cache_options: Mutex<Option<ActionCacheOptions>>,
    /// `ExecutorBuilder.addExecutorLifecycleListener`: the listeners of the build's modules.
    // Java: com/google/devtools/build/lib/exec/ExecutorBuilder.java:37 ExecutorBuilder.getExecutorLifecycleListeners
    executor_lifecycle_listeners: Mutex<Vec<Arc<dyn ExecutorLifecycleListener>>>,
    /// Set by [`PreparedExecution::construct_execution_tool`].
    tool: std::sync::OnceLock<ConstructedExecutionTool>,
    /// Set by [`PreparedExecution::prepare_for_execution_phase`].
    phase: std::sync::OnceLock<PreparedPhase>,
    /// `informedOutputServiceToStartTheBuild`: the output service's `startBuild` returned.
    informed_output_service_to_start_the_build: AtomicBool,
}

/// What `ExecutionTool.<init>` builds.
struct ConstructedExecutionTool {
    /// The executor's contexts, until `prepareForExecution` hands them to the action executor.
    contexts: Mutex<Option<ActionContexts>>,
    /// The `AbruptExitException` of `SpawnStrategyRegistry.Builder.build` (an unknown or
    /// unsandboxed strategy in `--spawn_strategy`, `--strategy`, `--strategy_regexp`, ...),
    /// which Java's `ExecutionTool.<init>` throws. The executor then has no spawn strategy
    /// registry (see [`PreparedExecution::check_execution_tool_created`]).
    spawn_strategy_registry_error: Option<AbruptExitException>,
    /// The `AbruptExitException` a module's `registerActionContexts` threw (the first one; Java
    /// stops at it).
    module_registration_error: Option<AbruptExitException>,
    /// The `AbruptExitException` of `ModuleActionContextRegistry.Builder.build` (a restriction no
    /// registered context matches, `RESTRICTION_UNMATCHED_TO_ACTION_CONTEXT`).
    context_registry_error: Option<AbruptExitException>,
}

/// What `ExecutionTool.prepareForExecution` sets up.
struct PreparedPhase {
    /// The persistent action cache (`BlazeWorkspace.getOrLoadPersistentActionCache`), `None` with
    /// `--nouse_action_cache`.
    action_cache: Option<Arc<dyn ActionCache>>,
    action_cache_checker: Arc<ActionCacheChecker>,
}

impl PreparedExecution {
    /// `new ExecutionTool(env, request)`: the `AbruptExitException` its constructor throws, if
    /// any, in the constructor's order: a module's `registerActionContexts` (:177), then
    /// `spawnStrategyRegistryBuilder.build()` (:205), then `actionContextRegistryBuilder.build()`
    /// (:210).
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:151 ExecutionTool.<init>
    pub fn check_execution_tool_created(&self) -> Result<(), AbruptExitException> {
        let tool = self
            .tool
            .get()
            .expect("IllegalStateException: the ExecutionTool was not constructed");
        match tool
            .module_registration_error
            .as_ref()
            .or(tool.spawn_strategy_registry_error.as_ref())
            .or(tool.context_registry_error.as_ref())
        {
            Some(e) => Err(e.clone()),
            None => Ok(()),
        }
    }

    /// Whether [`PreparedExecution::construct_execution_tool`] ran.
    pub fn is_execution_tool_constructed(&self) -> bool {
        self.tool.get().is_some()
    }

    /// Whether [`PreparedExecution::prepare_for_execution_phase`] ran.
    pub fn is_prepared_for_execution(&self) -> bool {
        self.phase.get().is_some()
    }

    /// The build's action cache: `None` with `--nouse_action_cache` or before execution started.
    pub fn action_cache(&self) -> Option<&Arc<dyn ActionCache>> {
        self.phase.get().and_then(|p| p.action_cache.as_ref())
    }

    /// The build's action cache checker (`None` before execution started).
    pub fn action_cache_checker(&self) -> Option<&Arc<ActionCacheChecker>> {
        self.phase.get().map(|p| &p.action_cache_checker)
    }

    /// `new ExecutionTool(env, request)`: the action context registry (each module's
    /// `registerActionContexts`, the execution tool's own registrations and restrictions) and the
    /// `SpawnStrategyRegistry` (each module's `registerSpawnStrategies`); the executor that logs
    /// them is made by `init()`, at the start of [`PreparedExecution::prepare_for_execution_phase`].
    /// Once per build. The `AbruptExitException`s the constructor throws are kept for
    /// [`PreparedExecution::check_execution_tool_created`].
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:151 ExecutionTool.<init>
    pub fn construct_execution_tool(
        &self,
        config: &ExecutionToolConfig,
        sandbox_module: &mut SandboxModule,
    ) {
        blaze_util::check_state!(
            self.tool.get().is_none(),
            "the ExecutionTool is constructed once per build"
        );
        let env = &self.env;
        let mut contexts = ActionContexts::default();
        // ModuleActionContextRegistry.builder().
        let mut registry_builder = ModuleActionContextRegistry::builder();
        // SpawnStrategyRegistry.builder(env.getInvocationPolicy().getStrategyPolicy()) with the
        // modules' registerSpawnStrategies.
        // PORT: built here, before the module loop (blaze_exec executor_setup runs every module's
        // registerSpawnStrategies in one call); Java builds it after the loop (:205). Its error is
        // kept and reported after a module's registration error, as Java's order gives.
        let mut spawn_strategy_registry_error = None;
        match build_spawn_strategy_registry_with_modules(
            env,
            sandbox_module,
            &config.remote,
            &config.strategy_policy,
            &config.module_spawn_strategy_registrations,
        ) {
            Ok(registry) => contexts.spawn_strategy_registry = Some(Arc::new(registry)),
            Err(e) => spawn_strategy_registry_error = Some(e),
        }
        // PORT: SpawnLogModule's context stays beside the registry (see ActionContexts).
        contexts.spawn_log_context = self.spawn_log_context.clone();
        // actionContextRegistryBuilder.register(SpawnStrategyResolver.class, new
        // SpawnStrategyResolver()).
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:168 ExecutionTool.<init>
        registry_builder.register(
            ContextType::of::<SpawnStrategyResolver>(
                "class com.google.devtools.build.lib.exec.SpawnStrategyResolver",
                "SpawnStrategyResolver",
            ),
            RegisteredContext::new(
                Arc::new(SpawnStrategyResolver::new()),
                "SpawnStrategyResolver",
            ),
            &[],
        );
        // The registrations the execution tool runs for Bazel's modules: NoSpawnCacheModule's,
        // RemoteModule's (from the remote contributions) and the command's per-build ones.
        let mut pending: Vec<BuiltInRegistration<'_>> = vec![
            BuiltInRegistration::NoSpawnCache,
            BuiltInRegistration::Remote,
        ];
        pending.extend(
            self.per_build_registrations
                .iter()
                .map(BuiltInRegistration::PerBuild),
        );
        let mut module_registration_error: Option<AbruptExitException> = None;
        // for (BlazeModule module : runtime.getBlazeModules()): each module's executorInit,
        // registerActionContexts and registerSpawnStrategies, each in a profiler task named
        // after the module. The registrations above run within their module's
        // registerActionContexts task, after the module object's own hook.
        // PORT: the executorInit and registerSpawnStrategies work of Bazel's built-in modules
        // runs outside their tasks (blaze_exec executor_setup, the command's executorInit).
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:170 ExecutionTool.<init>
        let profiler = blaze_util::profiler::Profiler::instance();
        let mut registrations = config.module_action_context_registrations.iter();
        for module in &config.module_names {
            drop(
                profiler.profile_with(blaze_util::profiler::ProfilerTask::INFO, || {
                    format!("{module}.executorInit")
                }),
            );
            let closeable = profiler.profile_with(blaze_util::profiler::ProfilerTask::INFO, || {
                format!("{module}.registerActionContexts")
            });
            if let Some(registration) = registrations.next()
                && module_registration_error.is_none()
                && let Err(e) = registration(&mut registry_builder, env)
            {
                module_registration_error = Some(e);
            }
            let (here, rest): (Vec<_>, Vec<_>) =
                pending.into_iter().partition(|r| r.module() == *module);
            pending = rest;
            for registration in here {
                registration.run(
                    &mut registry_builder,
                    &mut contexts,
                    config,
                    env,
                    &mut module_registration_error,
                );
            }
            drop(closeable);
            // The registration's AbruptExitException leaves the loop: no registerSpawnStrategies
            // task for this module, and no tasks for the modules after it.
            // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:177 ExecutionTool.<init>
            if module_registration_error.is_some() {
                break;
            }
            drop(
                profiler.profile_with(blaze_util::profiler::ProfilerTask::INFO, || {
                    format!("{module}.registerSpawnStrategies")
                }),
            );
        }
        // Registrations without a named module (a test's config).
        for registration in registrations {
            if module_registration_error.is_none()
                && let Err(e) = registration(&mut registry_builder, env)
            {
                module_registration_error = Some(e);
            }
        }
        // The registrations of Bazel modules the config does not name (a config without the
        // runtime's module list), in Bazel's module order.
        pending.sort_by_key(|r| {
            ACTION_CONTEXT_MODULE_ORDER
                .iter()
                .position(|m| *m == r.module())
                .unwrap_or_else(|| {
                    panic!(
                        "IllegalStateException: no action-context module named {}",
                        r.module()
                    )
                })
        });
        for registration in pending {
            registration.run(
                &mut registry_builder,
                &mut contexts,
                config,
                env,
                &mut module_registration_error,
            );
        }
        // actionContextRegistryBuilder.register(SymlinkTreeActionContext.class, new
        // SymlinkTreeStrategy(env.getOutputService(), env.getWorkspaceName())).
        // The output service is the module's when the command has one, else LocalOutputService
        // (the remote module's RemoteOutputService answers the same for symlink trees, see
        // `LocalOutputService`). The workspace name is the exec root's base name: the exec root
        // is `<exec root base>/<workspace name>` (BlazeDirectories.java:186-187).
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:184 ExecutionTool.<init>
        let output_service: Arc<dyn blaze_exec::exec::symlink_tree_strategy::OutputService> =
            match &config.remote.output_service {
                Some(output_service) => output_service.clone(),
                None => Arc::new(blaze_exec::exec::symlink_tree_strategy::LocalOutputService),
            };
        let symlink_tree: Arc<dyn SymlinkTreeActionContext> = Arc::new(SymlinkTreeStrategy::new(
            output_service,
            config.exec_root.get_base_name().to_owned(),
        ));
        let symlink_tree_type = symlink_tree_context_type();
        registry_builder.register(
            symlink_tree_type,
            RegisteredContext::new(Arc::new(symlink_tree), "SymlinkTreeStrategy"),
            &[],
        );
        // .restrictTo(WorkspaceStatusAction.Context.class, "")
        // .restrictTo(SymlinkTreeActionContext.class, "").
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:190 ExecutionTool.<init>
        registry_builder
            .restrict_to(workspace_status_context_type(), "")
            .restrict_to(symlink_tree_type, "");
        // actionContextRegistryBuilder.restrictTo(TestActionContext.class, options.testStrategy).
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:203 ExecutionTool.<init>
        registry_builder.restrict_to(
            test_action_context_type(),
            &env.execution_options.test_strategy,
        );
        // The SpawnStrategyRegistry under its three identifying types.
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:206 ExecutionTool.<init>
        if let Some(registry) = &contexts.spawn_strategy_registry {
            for identifying_type in [
                ContextType::of::<SpawnStrategyRegistry>(
                    "class com.google.devtools.build.lib.exec.SpawnStrategyRegistry",
                    "SpawnStrategyRegistry",
                ),
                ContextType::of::<DynamicStrategyRegistryKey>(
                    "interface com.google.devtools.build.lib.actions.DynamicStrategyRegistry",
                    "DynamicStrategyRegistry",
                ),
                ContextType::of::<RemoteLocalFallbackRegistryKey>(
                    "interface com.google.devtools.build.lib.exec.RemoteLocalFallbackRegistry",
                    "RemoteLocalFallbackRegistry",
                ),
            ] {
                registry_builder.register(
                    identifying_type,
                    RegisteredContext::new(registry.clone(), "SpawnStrategyRegistry"),
                    &[],
                );
            }
        }
        // this.actionContextRegistry = actionContextRegistryBuilder.build().
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:210 ExecutionTool.<init>
        let mut context_registry_error = None;
        match registry_builder.build() {
            Ok(registry) => contexts.set_registry(registry),
            Err(e) => context_registry_error = Some(e),
        }
        let _ = self.tool.set(ConstructedExecutionTool {
            contexts: Mutex::new(Some(contexts)),
            spawn_strategy_registry_error,
            module_registration_error,
            context_registry_error,
        });
    }

    /// `ExecutionTool.prepareForExecution` (the part this crate owns): the output service's
    /// `startBuild`, the action log directory, the action cache (loaded with
    /// `--use_action_cache`, `BlazeWorkspace.getOrLoadPersistentActionCache`, then
    /// `resetStatistics`) and its `ActionCacheChecker` (`createBuilder`), the
    /// `SkyframeActionExecutor`'s preparation (`prepareSkyframeActionExecutorForExecution`,
    /// `configureActionExecutor`) and `configureResourceManager`. Once per build, after
    /// [`PreparedExecution::construct_execution_tool`]. An `Err` that starts with `Couldn't create
    /// action cache: ` is Java's `AbruptExitException` with
    /// `FailureDetails.ActionCache.Code.INITIALIZATION_FAILURE`; the others are
    /// `ExecutionTool.createExitException` messages.
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:261 ExecutionTool.prepareForExecution
    ///
    /// `merged`: the build merges analysis and execution, whose `prepareForExecution` runs the
    /// executor lifecycle listeners' `executionPhaseStarting` here; the path without merged
    /// analysis and execution runs it later (`executeBuild`,
    /// [`PreparedExecution::execution_phase_starting`]).
    ///
    /// `drain_changed_files` is `skyframeExecutor.drainChangedFiles()`, which only the merged
    /// path runs here, after `createBuilder`; `executeBuild` runs it after the listeners'
    /// `executionPhaseStarting` (ExecutionTool.java:452, the caller's).
    ///
    /// `Interrupted` is the `InterruptedException` of a module output service's `startBuild`
    /// (`prepareForExecution ... throws ... InterruptedException`, ExecutionTool.java:261-265).
    pub fn prepare_for_execution_phase(
        &self,
        config: &ExecutionToolConfig,
        reporter: &dyn ExtendedEventHandler,
        executor_created: &dyn Fn(),
        drain_changed_files: &dyn Fn(),
        detect_modified_output_files: &dyn Fn(&blaze_vfs::ModifiedFileSet),
        merged: bool,
    ) -> Result<(), AbruptExitOrInterrupted> {
        let tool = self
            .tool
            .get()
            .expect("IllegalStateException: prepareForExecution before the ExecutionTool");
        blaze_util::check_state!(
            self.phase.get().is_none(),
            "prepareForExecution runs once per build"
        );
        let action_cache_options = self
            .action_cache_options
            .lock()
            .take()
            .expect("IllegalStateException: prepareForExecution runs once per build");
        // init(): getExecutor() makes the BlazeExecutor, whose constructor logs the strategy
        // registry and the contexts.
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:239 ExecutionTool.init
        // Java: com/google/devtools/build/lib/exec/BlazeExecutor.java:60 BlazeExecutor.<init>
        if let Some(contexts) = tool.contexts.lock().as_ref() {
            if let Some(registry) = &contexts.spawn_strategy_registry {
                registry.log_spawn_strategies();
            }
            contexts.log_action_contexts();
            // Java: com/google/devtools/build/lib/exec/BlazeExecutor.java:60 BlazeExecutor.<init>
            contexts.notify_used();
        }
        // getExecutor(): `executorLifecycleListener.executorCreated()` of each listener the
        // modules' executorInit added.
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:216 ExecutionTool.getExecutor
        executor_created();
        // outputService.startBuild(...) (startBuildAndDetermineModifiedOutputFiles), before the
        // action log directory is created under the output path.
        let modified_output_files = self.start_build_and_determine_modified_output_files(config)?;
        // Must be created after the output path is created above.
        // PORT: outputService.actionFileSystemType().supportsLocalActions() is true for every
        // output service Blaze has.
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:294 ExecutionTool.prepareForExecution
        {
            let _c =
                blaze_util::profiler::Profiler::instance().profile_info("createActionLogDirectory");
            create_action_log_directory(config)?;
        }

        let mut action_cache: Option<Arc<dyn ActionCache>> = None;
        if action_cache_options.use_action_cache {
            // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:301 ExecutionTool.prepareForExecution
            let _c =
                blaze_util::profiler::Profiler::instance().profile_info("load/reset action cache");
            // ExecutionTool.getOrLoadActionCache wraps the IOException.
            // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:897 ExecutionTool.getOrLoadActionCache
            let cache = config
                .persistent_action_cache
                .get_or_load(&config.output_base, reporter)
                .map_err(|e| {
                    AbruptExitException::new(blaze_protos::failure_details::FailureDetail {
                        message: couldnt_create_action_cache_message(&e),
                        category: Some(
                            blaze_protos::failure_details::failure_detail::Category::ActionCache(
                                blaze_protos::failure_details::ActionCache {
                                    code: blaze_protos::failure_details::action_cache::Code::InitializationFailure
                                        as i32,
                                },
                            ),
                        ),
                    })
                })?;
            cache.reset_statistics();
            action_cache = Some(cache);
        }
        let execution_options = &self.env.execution_options;
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:307 ExecutionTool.prepareForExecution
        let create_builder =
            blaze_util::profiler::Profiler::instance().profile_info("createBuilder");
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:917 ExecutionTool.createBuilder
        // PORT: the ActionCacheOptions flags are kept for callers that set them there.
        let execution_filter = check_up_to_date_filter_from_options(
            execution_options.test_check_up_to_date || action_cache_options.test_check_up_to_date,
            execution_options.check_up_to_date || action_cache_options.check_up_to_date,
        );
        // outputService.getProxyMetadataFactory() is NO_PROXIES for every output service at the
        // pin; outputService.shouldStoreRemoteOutputMetadataInActionCache() is true for
        // RemoteOutputService (the remote module's output service) only.
        let store_output_metadata = config.remote.has_remote_output_service();
        let mut action_cache_checker = ActionCacheChecker::new(
            action_cache.clone(),
            Arc::new(ArtifactFactoryResolver(
                action_cache_options.artifact_factory.clone(),
            )),
            execution_filter,
            Arc::new(NoProxies),
            Some(
                ActionCacheCheckerCacheConfig::builder()
                    .set_enabled(action_cache_options.use_action_cache)
                    .set_store_output_metadata(store_output_metadata)
                    .build(),
            ),
        );
        // PORT: TreeFileArtifact.createTreeOutput / TreeArtifactValue.Builder for the cached tree
        // metadata of the action cache (only read when the output metadata is stored).
        action_cache_checker.set_tree_artifact_factory(Arc::new(
            blaze_exec::actions::action_adapters::ArtifactTreeArtifactFactory,
        ));
        let action_cache_checker = Arc::new(action_cache_checker);
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:917 ExecutionTool.createBuilder
        let output_directory_helper = config.output_directory_helper.get();
        drop(create_builder);
        // skyframeExecutor.drainChangedFiles() (ExecutionTool.java:314): the path without merged
        // analysis and execution drains after its listeners instead (executeBuild, :452), and
        // its createBuilder (:406) is followed by no drain.
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:261 ExecutionTool.prepareForExecution
        if merged {
            drain_changed_files();
        }
        // skyframeExecutor.detectModifiedOutputFiles(...) (ExecutionTool.java:320).
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:261 ExecutionTool.prepareForExecution
        detect_modified_output_files(&modified_output_files);
        let contexts = tool
            .contexts
            .lock()
            .take()
            .expect("IllegalStateException: prepareForExecution runs once per build");
        // skyframeExecutor.configureActionExecutor(fileCache, prefetcher, actionExecutionSalt,
        // maxStdoutErrBytes): PORT: what it configures is handed to the executor's preparation
        // below (the salt, the output checker).
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:325 ExecutionTool.prepareForExecution
        let configure_action_executor =
            blaze_util::profiler::Profiler::instance().profile_info("configureActionExecutor");
        let setup = ActionCacheSetup {
            action_cache_checker: action_cache_checker.clone(),
            // ExecutorBuilder.getActionExecutionSalt(): RemoteModule.executorInit sets it for
            // every command with RemoteOptions (computeActionExecutionSalt, also without a
            // cache: the placeholder setup); "" only when no module set it.
            // Java: com/google/devtools/build/lib/exec/ExecutorBuilder.java:72 ExecutorBuilder.getActionExecutionSalt
            action_execution_salt: config
                .remote
                .action_execution_salt
                .clone()
                .unwrap_or_default(),
            explain: action_cache_options.explain,
            containing_package_root_lookup: action_cache_options.containing_package_root_lookup,
            // Java: com/google/devtools/build/lib/skyframe/SkyframeActionExecutor.java:759 SkyframeActionExecutor.checkActionCache
            output_checker: config.remote.output_checker.clone(),
            // SkyframeActionExecutor.prepareForExecution: buildRequestOptions.finalizeActions.
            // Java: com/google/devtools/build/lib/skyframe/SkyframeActionExecutor.java:354 SkyframeActionExecutor.prepareForExecution
            finalize_actions: config.remote.finalize_actions,
            output_directory_helper,
        };
        drop(configure_action_executor);
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:334 ExecutionTool.prepareForExecution
        // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1978 SkyframeExecutor.prepareSkyframeActionExecutorForExecution
        {
            let _c = blaze_util::profiler::Profiler::instance()
                .profile_info("prepareSkyframeActionExecutorForExecution");
            self.executor.prepare_for_execution(contexts, setup);
        }
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:354 ExecutionTool.prepareForExecution
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:1010 ExecutionTool.configureResourceManager
        // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:347 ExecutionTool.prepareForExecution
        if merged {
            self.execution_phase_starting();
        }
        {
            let _c =
                blaze_util::profiler::Profiler::instance().profile_info("configureResourceManager");
            configure_resource_manager(
                &self.env.resource_manager,
                &self.env.execution_options,
                reporter,
            );
        }
        let _ = self.phase.set(PreparedPhase {
            action_cache,
            action_cache_checker,
        });
        Ok(())
    }

    /// Writes the action cache files to disk, reporting any errors that occurred during writing
    /// and capturing statistics: posts `PostableActionCacheStats` (which
    /// [`ExecutionEventCollector`] records for the `N processes: ... action cache hit` line).
    /// Call once after the execution phase, before the build summary (Java calls it from
    /// `ExecutionTool.nonCatastrophicFinalizations`, before `BuildCompleteEvent`).
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:973 ExecutionTool.saveActionCache
    pub fn save_action_cache(&self, reporter: &dyn ExtendedEventHandler) {
        let mut builder = ActionCacheStatistics::default();

        // nonCatastrophicFinalizations(result, env.getBlazeWorkspace().getPersistentActionCache(),
        // ...): the workspace's cache as it is now.
        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:682 BuildTool.buildTargetsWithMergedAnalysisExecution
        if let Some(action_cache) = self.persistent_action_cache.get() {
            action_cache.merge_into_action_cache_statistics(&mut builder);
            if let Some(duration) = action_cache.get_load_time() {
                builder.load_time_in_ms = duration.as_millis() as u64;
            }
            let total_cache_check_semaphore_wait_millis = self.phase.get().map_or(0, |phase| {
                phase
                    .action_cache_checker
                    .get_total_cache_check_semaphore_wait_millis()
            });
            if total_cache_check_semaphore_wait_millis > 0 {
                builder.cache_check_semaphore_wait_time_in_ms =
                    total_cache_check_semaphore_wait_millis as u64;
                // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:987 ExecutionTool.saveActionCache
                // `%,d`: grouped with commas (the server's default locale, en_US).
                blaze_util::server_logger::info(
                    "com.google.devtools.build.lib.buildtool.ExecutionTool",
                    "saveActionCache",
                    &format!(
                        "Total action cache check semaphore wait time: {} ms",
                        group_thousands(total_cache_check_semaphore_wait_millis as i64)
                    ),
                );
            }

            // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:993 ExecutionTool.saveActionCache
            let p = blaze_util::profiler::google_auto_profiler_utils::profiled_and_logged(
                blaze_util::profiler::google_auto_profiler_utils::LogSite {
                    class_name: "com.google.devtools.build.lib.buildtool.ExecutionTool",
                    method_name: "saveActionCache",
                },
                "Saving action cache",
                blaze_util::profiler::ProfilerTask::INFO,
            );
            match action_cache.save() {
                Ok(size) => builder.size_in_bytes = size as u64,
                Err(e) => {
                    builder.size_in_bytes = 0;
                    reporter.handle(&Event::error(format!(
                        "I/O error while writing action log: {e}"
                    )));
                }
            }
            // finally: builder.setSaveTimeInMs(Duration.ofNanos(p.completeAndGetElapsedTimeNanos())
            // .toMillis()): the profile task and the "Spent N milliseconds doing Saving action
            // cache" log line, under the caller's log site.
            builder.save_time_in_ms = (p.complete_and_get_elapsed_time_nanos() / 1_000_000) as u64;
        }
        reporter.post(Arc::new(PostableActionCacheStats::new(builder)));
    }
}

/// What `ExecutionTool` reads to set up the action cache of a build.
pub struct ActionCacheOptions {
    /// `--use_action_cache` (`BuildRequestOptions.useActionCache`, default true).
    pub use_action_cache: bool,
    /// `--explain` is set (`BuildRequestOptions.explanationPath != null`).
    pub explain: bool,
    /// `--check_up_to_date` (`ExecutionOptions.checkUpToDate`).
    pub check_up_to_date: bool,
    /// `--check_tests_up_to_date` (`ExecutionOptions.testCheckUpToDate`).
    pub test_check_up_to_date: bool,
    /// `env.getSkyframeBuildView().getArtifactFactory()`: resolves the source inputs that
    /// input-discovering actions (C++ compiles) recorded in the action cache.
    pub artifact_factory: Option<Arc<ArtifactFactory>>,
    /// The `CONTAINING_PACKAGE_LOOKUP` requests of `PackageRootResolverWithEnvironment`, needed
    /// when a cached input is not a source artifact analysis already created. The default is the
    /// Skyframe port ([`SkyframeContainingPackageRootLookup`]).
    pub containing_package_root_lookup: Option<Arc<dyn ContainingPackageRootLookup>>,
}

impl Default for ActionCacheOptions {
    fn default() -> Self {
        ActionCacheOptions {
            use_action_cache: true,
            explain: false,
            check_up_to_date: false,
            test_check_up_to_date: false,
            artifact_factory: None,
            // ActionExecutionFunction always resolves through PackageRootResolverWithEnvironment.
            containing_package_root_lookup: Some(Arc::new(SkyframeContainingPackageRootLookup)),
        }
    }
}

/// `ExecutionTool.<init>` + `prepareForExecution`: creates the action log directory, builds the
/// spawn strategy registry (`linux-sandbox` first on Linux) and the `SkyframeActionExecutor`.
/// `per_build_registrations` are the modules' registrations of the action contexts other crates
/// own (see [`PerBuildRegistration`]).
///
/// The action cache is disabled (`--nouse_action_cache`), as before the action cache was wired;
/// builds use [`prepare_for_execution_with_action_cache`].
// Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:151 ExecutionTool.<init>
// Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:261 ExecutionTool.prepareForExecution
pub fn prepare_for_execution(
    config: &ExecutionToolConfig,
    reporter: Arc<dyn ExtendedEventHandler>,
    spawn_log_context: Option<Arc<dyn SpawnLogContext>>,
    per_build_registrations: Vec<PerBuildRegistration>,
) -> Result<PreparedExecution, String> {
    let prepared = prepare_for_execution_with_action_cache(
        config,
        reporter,
        spawn_log_context,
        per_build_registrations,
        ActionCacheOptions {
            use_action_cache: false,
            ..ActionCacheOptions::default()
        },
    )?;
    prepared
        .check_execution_tool_created()
        .map_err(|e| e.get_message().to_owned())?;
    Ok(prepared)
}

/// [`prepare_for_execution`] with the action cache: all three steps of [`PreparedExecution`] at
/// once ([`create_execution`], then [`PreparedExecution::construct_execution_tool`] and
/// [`PreparedExecution::prepare_for_execution_phase`]), for commands and tests that set up
/// execution in one go. After the execution phase call [`PreparedExecution::save_action_cache`].
///
/// An `Err` that starts with `Couldn't create action cache: ` is Java's `AbruptExitException`
/// with `FailureDetails.ActionCache.Code.INITIALIZATION_FAILURE`.
// Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:261 ExecutionTool.prepareForExecution
pub fn prepare_for_execution_with_action_cache(
    config: &ExecutionToolConfig,
    reporter: Arc<dyn ExtendedEventHandler>,
    spawn_log_context: Option<Arc<dyn SpawnLogContext>>,
    per_build_registrations: Vec<PerBuildRegistration>,
    action_cache_options: ActionCacheOptions,
) -> Result<PreparedExecution, String> {
    let mut prepared = create_execution(
        config,
        reporter.clone(),
        spawn_log_context,
        per_build_registrations,
        action_cache_options,
    )?;
    let mut sandbox_module = std::mem::replace(&mut prepared.sandbox_module, SandboxModule::new());
    prepared.construct_execution_tool(config, &mut sandbox_module);
    prepared.sandbox_module = sandbox_module;
    prepared
        .prepare_for_execution_phase(config, &*reporter, &|| {}, &|| {}, &|_| {}, true)
        .map_err(|e| match e {
            AbruptExitOrInterrupted::Abrupt(e) => e.failure_detail.message,
            // Only a module output service's startBuild is interrupted, and every site that
            // reaches this helper sets up execution without one (`remote: Default::default()`):
            // - blaze_runtime src/commands/cquery.rs:407 (its config's `remote` at :363);
            // - prepare_for_execution in this file (:1307), whose only caller is
            //   blaze_buildtool src/bin/blaze-build-replay.rs:885 (its config's `remote` at
            //   :837).
            // These are all the callers of the two functions by a bare-name grep across crates/.
            AbruptExitOrInterrupted::Interrupted => unreachable!(
                "InterruptedException: no module output service in prepare_for_execution"
            ),
        })?;
    Ok(prepared)
}

/// The first step of [`PreparedExecution`], where the command's `SkyframeExecutor` is created:
/// the execution environment of the command, the `SandboxModule`'s `beforeCommand`, and the
/// `SkyframeActionExecutor` the execution functions are registered with (prepared later, see
/// [`PreparedExecution::prepare_for_execution_phase`]). `per_build_registrations` run when the
/// `ExecutionTool` is constructed.
// Java: com/google/devtools/build/lib/skyframe/SkyframeActionExecutor.java:274 SkyframeActionExecutor.<init>
// Java: com/google/devtools/build/lib/sandbox/SandboxModule.java:146 SandboxModule.beforeCommand
pub fn create_execution(
    config: &ExecutionToolConfig,
    reporter: Arc<dyn ExtendedEventHandler>,
    spawn_log_context: Option<Arc<dyn SpawnLogContext>>,
    per_build_registrations: Vec<PerBuildRegistration>,
    action_cache_options: ActionCacheOptions,
) -> Result<PreparedExecution, String> {
    let execution_options = match &config.execution_options {
        Some(o) => o.clone(),
        None => {
            let mut o = Options::<ExecutionOptions>::get_defaults();
            o.verbose_failures = config.verbose_failures;
            o
        }
    };
    let show_subcommands = execution_options.show_subcommands;
    let bin_tools = config.bin_tools.clone();
    let env = ExecCommandEnvironment {
        file_system: config.file_system.clone(),
        exec_root: config.exec_root.clone(),
        output_base: config.output_base.clone(),
        client_env: config.client_env.clone(),
        bin_tools,
        sandbox_options: Arc::new(
            config
                .sandbox_options
                .clone()
                .unwrap_or_else(Options::<SandboxOptions>::get_defaults),
        ),
        execution_options: Arc::new(execution_options),
        local_execution_options: Arc::new(
            config
                .local_execution_options
                .clone()
                .unwrap_or_else(Options::<LocalExecutionOptions>::get_defaults),
        ),
        remote_options: Arc::new(
            config
                .remote_options
                .clone()
                .unwrap_or_else(Options::<RemoteOptions>::get_defaults),
        ),
        dynamic_execution_options: Arc::new(
            config
                .dynamic_execution_options
                .clone()
                .unwrap_or_else(Options::<DynamicExecutionOptions>::get_defaults),
        ),
        worker_options: Arc::new(
            config
                .worker_options
                .clone()
                .unwrap_or_else(Options::<WorkerOptions>::get_defaults),
        ),
        resource_manager: ResourceManager::new(),
        reporter: reporter.clone() as Arc<dyn EventHandler>,
        package_path_entries: config.package_path_entries.clone(),
        repo_contents_cache_path: config.repo_contents_cache_path.clone(),
        test_arguments: config.test_arguments.clone(),
        jobs: Some(config.jobs as i32),
        command_id: config.command_id.clone(),
    };
    let mut sandbox_module = SandboxModule::new();
    sandbox_module.before_command(&env);
    let mut executor = SkyframeActionExecutor::new_unprepared(SkyframeActionExecutorConfig {
        exec_root: config.exec_root.clone(),
        // Created by prepareForExecution (createActionLogDirectory).
        action_out_dir: config.action_temps_directory.clone(),
        // Java: directories.getOutputBase().getRelative(LabelConstants.EXTERNAL_PATH_PREFIX)
        external_directory: config.output_base.get_child("external"),
        reporter,
        // The executor's contexts come with prepareForExecution.
        contexts: ActionContexts::default(),
        client_env: config.client_env.clone(),
        keep_going: config.keep_going,
        verbose_failures: config.verbose_failures,
        // Java: com/google/devtools/build/lib/skyframe/SkyframeActionExecutor.java:452 SkyframeActionExecutor.getOutputPermissions
        output_permissions: if config.writable_outputs {
            OutputPermissions::WRITABLE
        } else {
            OutputPermissions::READONLY
        },
    })
    .with_show_subcommands(show_subcommands)
    .with_lost_inputs_policy(config.remote.lost_inputs_policy.clone())
    // SkyframeActionExecutor.prepareForExecution: buildRequestOptions.jobs, the permits of its
    // ActionConcurrencyMeter.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeActionExecutor.java:373 SkyframeActionExecutor.prepareForExecution
    .with_jobs(config.jobs as i32)
    // Java: com/google/devtools/build/lib/skyframe/SkyframeActionExecutor.java:331 SkyframeActionExecutor.prepareForExecution
    .with_throttle_action_cache_check(config.throttle_action_cache_check);
    if let Some(bug_reporter) = &config.bug_reporter {
        executor = executor.with_bug_reporter(bug_reporter.clone());
    }
    if let Some(output_filter) = &config.output_filter {
        executor = executor.with_output_filter(output_filter.clone());
    }
    if let Some(filter) = &config.archived_artifacts_mnemonics_filter {
        executor = executor.with_archived_artifacts_mnemonics_filter(filter.clone());
    }
    let executor = Arc::new(executor);
    let resource_manager = env.resource_manager.clone();
    Ok(PreparedExecution {
        executor,
        sandbox_module,
        spawn_log_context,
        resource_manager,
        persistent_action_cache: config.persistent_action_cache.clone(),
        env,
        per_build_registrations,
        action_cache_options: Mutex::new(Some(action_cache_options)),
        executor_lifecycle_listeners: Mutex::new(Vec::new()),
        tool: std::sync::OnceLock::new(),
        phase: std::sync::OnceLock::new(),
        informed_output_service_to_start_the_build: AtomicBool::new(false),
    })
}

/// `outputService.startBuild(buildId, workspaceName, eventHandler, finalizeActions)` of the
/// command's output service: `RemoteOutputService` when the remote module created one (it gave
/// the executor its output checker), else `LocalOutputService`. Both make sure the output path
/// (`directories.getOutputPath(workspaceName)`, `<execroot>/bazel-out`) is not a symbolic link
/// left by another output service. An `Err` is Java's `AbruptExitException` with
/// `Execution.Code.LOCAL_OUTPUT_DIRECTORY_SYMLINK_FAILURE`.
///
/// Both return `ModifiedFileSet.EVERYTHING_MODIFIED` (the caller's). The product name is "bazel"
/// (the relative output path is `bazel-out`). A module's output service
/// ([`RemoteModuleContributions::output_service`]) is
/// [`PreparedExecution::start_build_and_determine_modified_output_files`]'s.
// Java: com/google/devtools/build/lib/remote/RemoteOutputService.java:124 RemoteOutputService.startBuild
// Java: com/google/devtools/build/lib/vfs/LocalOutputService.java:58 LocalOutputService.startBuild
fn start_local_or_remote_output_service_build(
    config: &ExecutionToolConfig,
) -> Result<(), AbruptExitException> {
    // Java: com/google/devtools/build/lib/analysis/BlazeDirectories.java:248 BlazeDirectories.getRelativeOutputPath
    let output_path = config.exec_root.get_relative_str("bazel-out");
    if config.remote.has_remote_output_service() {
        // One of the responsibilities of OutputService.startBuild() is that it ensures the output
        // path is valid. If the previous OutputService redirected the output path to a remote
        // location, we must undo this.
        if output_path.is_symbolic_link()
            && let Err(e) = output_path.delete()
        {
            return Err(execution_exit_exception(
                format!("Couldn't remove output path symlink: {e}"),
                blaze_protos::failure_details::execution::Code::LocalOutputDirectorySymlinkFailure,
            ));
        }
        return Ok(());
    }
    // directories.getLocalOutputPath(): outputBase.getRelative(getRelativeOutputPath())
    // Java: com/google/devtools/build/lib/analysis/BlazeDirectories.java:117 BlazeDirectories.<init>
    let local_output_path = config.output_base.get_relative_str("bazel-out");
    if output_path.is_symbolic_link() {
        let result = (|| -> std::io::Result<()> {
            // Remove the existing symlink first.
            output_path.delete()?;
            if local_output_path.exists() {
                // Pre-existing local output directory. Move to outputPath.
                local_output_path.rename_to(&output_path)?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            return Err(execution_exit_exception(
                format!("Couldn't handle local output directory symlinks: {e}"),
                blaze_protos::failure_details::execution::Code::LocalOutputDirectorySymlinkFailure,
            ));
        }
    }
    Ok(())
}

impl PreparedExecution {
    /// `ExecutorBuilder.addExecutorLifecycleListener(listener)` of a module's `executorInit`.
    // Java: com/google/devtools/build/lib/exec/ExecutorBuilder.java:63 ExecutorBuilder.addExecutorLifecycleListener
    pub fn add_executor_lifecycle_listener(&self, listener: Arc<dyn ExecutorLifecycleListener>) {
        self.executor_lifecycle_listeners.lock().push(listener);
    }

    /// `for (ExecutorLifecycleListener l : executorLifecycleListeners) { try (SilentCloseable c =
    /// Profiler.instance().profile(l + ".executionPhaseStarting")) { l.executionPhaseStarting(
    /// ...) } }`.
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:347 ExecutionTool.prepareForExecution
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:441 ExecutionTool.executeBuild
    pub fn execution_phase_starting(&self) {
        let listeners: Vec<Arc<dyn ExecutorLifecycleListener>> =
            self.executor_lifecycle_listeners.lock().clone();
        for listener in listeners {
            let _c = blaze_util::profiler::Profiler::instance().profile_info(&format!(
                "{}.executionPhaseStarting",
                listener.to_string_java()
            ));
            listener.execution_phase_starting();
        }
    }

    /// The listener loop that `unconditionalExecutionPhaseFinalizations` runs first (:595-597):
    /// `executionPhaseEnding()` on every listener, with no profile task around it. The rest of
    /// that method (the `ExecutionFinishedEvent` and the metrics) stays with the build command
    /// (blaze_runtime `commands/build.rs`), which calls this before it.
    pub fn execution_phase_ending(&self) {
        self.tell_listeners_execution_phase_ending();
    }

    /// `ExecutionTool.shutdown()`: `executionPhaseEnding()` on every listener, the same loop as
    /// [`PreparedExecution::execution_phase_ending`]; `BuildTool` calls it when the tool was
    /// constructed and analysis and execution were not merged.
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:243 ExecutionTool.shutdown
    pub fn shutdown(&self) {
        self.tell_listeners_execution_phase_ending();
    }

    /// `for (ExecutorLifecycleListener l : executorLifecycleListeners) {
    /// l.executionPhaseEnding(); }`, the body of both loops (ExecutionTool.java:244-246,
    /// :595-597). The list is copied out of the lock first, as in
    /// [`PreparedExecution::execution_phase_starting`].
    fn tell_listeners_execution_phase_ending(&self) {
        let listeners: Vec<Arc<dyn ExecutorLifecycleListener>> =
            self.executor_lifecycle_listeners.lock().clone();
        for listener in listeners {
            listener.execution_phase_ending();
        }
    }

    /// `startBuildAndDetermineModifiedOutputFiles(request.getId(), outputService)`: the output
    /// service's `startBuild` (see [`start_local_or_remote_output_service_build`] for the default
    /// output services), under the profiler task "outputService.startBuild". The rest of the
    /// method (`NOTHING_MODIFIED` without `--experimental_check_output_files` unless the output
    /// tree is to be treated as deleted) is the incremental state's, which reads the package
    /// options. An `Err` is the output service's `AbruptExitException` or `InterruptedException`.
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:493 ExecutionTool.startBuildAndDetermineModifiedOutputFiles
    fn start_build_and_determine_modified_output_files(
        &self,
        config: &ExecutionToolConfig,
    ) -> Result<blaze_vfs::ModifiedFileSet, AbruptExitOrInterrupted> {
        let modified_output_files = {
            let _c =
                blaze_util::profiler::Profiler::instance().profile_info("outputService.startBuild");
            let modified_output_files = match &config.remote.output_service {
                Some(output_service) => output_service.start_build(
                    &config.command_id,
                    // env.getWorkspaceName(): the exec root is `<output_base>/execroot/<name>`.
                    config.exec_root.get_base_name(),
                    config.remote.finalize_actions,
                )?,
                None => {
                    start_local_or_remote_output_service_build(config)?;
                    blaze_vfs::ModifiedFileSet::EVERYTHING_MODIFIED
                }
            };
            self.informed_output_service_to_start_the_build
                .store(true, Ordering::SeqCst);
            modified_output_files
        };
        // `if (!request.getPackageOptions().checkOutputFiles)`: the incremental state applies it
        // (it reads the package options), keeping EVERYTHING_DELETED ("Do not skip output
        // invalidation if the output tree is empty: this can happen after it's cleaned or
        // corrupted").
        Ok(modified_output_files)
    }

    /// `if (informedOutputServiceToStartTheBuild) env.getOutputService().finalizeBuild(
    /// isBuildSuccessful)`, last in `nonCatastrophicFinalizations`: the default output services
    /// leave it empty (`RemoteOutputService.finalizeBuild`, `LocalOutputService.finalizeBuild`);
    /// a module's output service ([`RemoteModuleContributions::output_service`]) may fail with an
    /// `AbruptExitException` or an `InterruptedException`, which replaces the build's own
    /// failure.
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:578 ExecutionTool.nonCatastrophicFinalizations
    // Java: com/google/devtools/build/lib/remote/RemoteOutputService.java:158 RemoteOutputService.finalizeBuild
    // Java: com/google/devtools/build/lib/vfs/LocalOutputService.java:89 LocalOutputService.finalizeBuild
    pub fn finalize_build(
        &self,
        config: &ExecutionToolConfig,
        build_successful: bool,
    ) -> Result<(), AbruptExitOrInterrupted> {
        if !self
            .informed_output_service_to_start_the_build
            .load(Ordering::SeqCst)
        {
            return Ok(());
        }
        match &config.remote.output_service {
            Some(output_service) => output_service.finalize_build(build_successful),
            // Intentionally left empty.
            None => Ok(()),
        }
    }
}

/// Creates the directory for the actions' stdout/stderr files, deleting an existing one.
///
/// PORT: no `BulkDeleter` (remote output service) is ported, so the tree is deleted directly. An
/// `Err` is Java's `AbruptExitException` with `Execution.Code
/// .TEMP_ACTION_OUTPUT_DIRECTORY_DELETION_FAILURE` / `..._CREATION_FAILURE`.
// Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:667 ExecutionTool.createActionLogDirectory
fn create_action_log_directory(config: &ExecutionToolConfig) -> Result<Path, AbruptExitException> {
    use blaze_protos::failure_details::execution::Code;
    let directory = config.action_temps_directory.clone();
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:671 ExecutionTool.createActionLogDirectory
    if directory.exists()
        && let Err(e) = {
            let _c =
                blaze_util::profiler::Profiler::instance().profile_info("directory.deleteTree");
            directory.delete_tree()
        }
    {
        log_delete_tree_failure(&directory, "action output directory", &e);
        return Err(execution_exit_exception(
            format!("Couldn't delete action output directory: {e}"),
            Code::TempActionOutputDirectoryDeletionFailure,
        ));
    }

    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:687 ExecutionTool.createActionLogDirectory
    let created = {
        let _c = blaze_util::profiler::Profiler::instance()
            .profile_info("directory.createDirectoryAndParents");
        directory.create_directory_and_parents()
    };
    if let Err(e) = created {
        return Err(execution_exit_exception(
            format!("Couldn't create action output directory: {e}"),
            Code::TempActionOutputDirectoryCreationFailure,
        ));
    }
    Ok(directory)
}

/// `new AbruptExitException(DetailedExitCode.of(FailureDetail.newBuilder().setMessage(message)
/// .setExecution(Execution.newBuilder().setCode(code))))`, as `ExecutionTool.createExitException`
/// and the output services' `startBuild` throw it.
// Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java ExecutionTool.createExitException
fn execution_exit_exception(
    message: String,
    code: blaze_protos::failure_details::execution::Code,
) -> AbruptExitException {
    AbruptExitException::new(blaze_protos::failure_details::FailureDetail {
        message,
        category: Some(
            blaze_protos::failure_details::failure_detail::Category::Execution(
                blaze_protos::failure_details::Execution { code: code as i32 },
            ),
        ),
    })
}

/// `String.format("Couldn't create action cache: %s. If error persists, use 'bazel clean'.",
/// e.getMessage())`.
// Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:901 ExecutionTool.getOrLoadActionCache
fn couldnt_create_action_cache_message(e: &std::io::Error) -> String {
    format!(
        "Couldn't create action cache: {}. If error persists, use 'bazel clean'.",
        blaze_util::io::io_exception_message(e)
    )
}

/// The server log lines of a failed `deleteTree`: the failure, then what the directory holds.
/// PORT: each cause is the first line of the trace Java prints, the exception's `toString()`
/// (the class Bazel's file system layer throws, then its message).
// Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:642 ExecutionTool.logDeleteTreeFailure
fn log_delete_tree_failure(
    directory: &Path,
    description: &str,
    delete_tree_failure: &std::io::Error,
) {
    const CLASS: &str = "com.google.devtools.build.lib.buildtool.ExecutionTool";
    const METHOD: &str = "logDeleteTreeFailure";
    blaze_util::server_logger::warning(
        CLASS,
        METHOD,
        &format!("Failed to delete {description} '{directory}'"),
        Some(&blaze_vfs::java_exception_class::vfs_exception_to_string(
            delete_tree_failure,
        )),
    );
    if directory.exists() {
        match directory.get_directory_entries() {
            Ok(entries) => {
                let mut directory_details =
                    format!("'{directory}' contains {} entries:", entries.len());
                for entry in &entries {
                    directory_details.push_str(&format!(" '{}'", entry.get_base_name()));
                }
                blaze_util::server_logger::warning(CLASS, METHOD, &directory_details, None);
            }
            Err(e) => blaze_util::server_logger::warning(
                CLASS,
                METHOD,
                &format!("'{directory}' exists but could not be read"),
                Some(&blaze_vfs::java_exception_class::vfs_exception_to_string(
                    &e,
                )),
            ),
        }
    } else {
        blaze_util::server_logger::warning(
            CLASS,
            METHOD,
            &format!("'{directory}' does not exist"),
            None,
        );
    }
}

/// Determines an execution filter based on the --check_up_to_date and --check_tests_up_to_date
/// options.
// Java: com/google/devtools/build/lib/exec/CheckUpToDateFilter.java:32 CheckUpToDateFilter.fromOptions
fn check_up_to_date_filter_from_options(
    test_check_up_to_date: bool,
    check_up_to_date: bool,
) -> ExecutionFilter {
    if !test_check_up_to_date && !check_up_to_date {
        return Box::new(|_: &dyn CacheCheckAction| true);
    }
    // Java: com/google/devtools/build/lib/exec/CheckUpToDateFilter.java:46 CheckUpToDateFilter.<init>
    // If we want to check whether test is up-to-date, we should disallow test execution.
    let allow_test_action_execution = !test_check_up_to_date;
    // Build action execution should be prohibited in two cases - if we are checking whether
    // build is up-to-date or if we are checking that tests are up-to-date (and test execution is
    // not allowed).
    let allow_build_action_execution = allow_test_action_execution && !check_up_to_date;
    // Java: com/google/devtools/build/lib/exec/CheckUpToDateFilter.java:60 CheckUpToDateFilter.apply
    Box::new(move |action: &dyn CacheCheckAction| {
        if action.is_test_runner_action() {
            allow_test_action_execution
        } else {
            allow_build_action_execution
        }
    })
}

/// `BlazeWorkspace.actionCache`: the action cache a workspace (one per server, with its output
/// base) holds in memory between commands, and the workspace's methods that read and write it.
/// `None` until a command loads it, and again where Java sets the field to null (`clearCaches`,
/// `initCommand` under `--nouse_action_cache`). `blaze_runtime`'s `BlazeWorkspace` owns one and
/// hands it to each command's execution ([`ExecutionToolConfig::persistent_action_cache`]).
// Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:99 BlazeWorkspace.actionCache
#[derive(Default)]
pub struct PersistentActionCacheHolder {
    cache: std::sync::Mutex<Option<Arc<dyn ActionCache>>>,
}

impl PersistentActionCacheHolder {
    pub fn new() -> PersistentActionCacheHolder {
        PersistentActionCacheHolder::default()
    }

    /// `getPersistentActionCache()`: the held action cache, if loaded.
    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:409 BlazeWorkspace.getPersistentActionCache
    pub fn get(&self) -> Option<Arc<dyn ActionCache>> {
        self.cache.lock().unwrap().clone()
    }

    /// `actionCache != null`.
    pub fn is_loaded(&self) -> bool {
        self.cache.lock().unwrap().is_some()
    }

    /// `actionCache = cache` (the action cache garbage collector's trimmed cache).
    pub fn set(&self, cache: Arc<dyn ActionCache>) {
        *self.cache.lock().unwrap() = Some(cache);
    }

    /// `actionCache = null` (`initCommand` under `--nouse_action_cache`: "Drop the action cache
    /// reference to save memory since we don't need it for this build").
    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:349 BlazeWorkspace.initCommand
    pub fn drop_cache(&self) {
        *self.cache.lock().unwrap() = None;
    }

    /// `clearCaches`' in-memory part: `if (actionCache != null) actionCache.clear(); actionCache =
    /// null;`.
    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:371 BlazeWorkspace.clearCaches
    pub fn clear(&self) {
        if let Some(cache) = self.cache.lock().unwrap().take() {
            cache.clear();
        }
    }

    /// Get action cache if present or reload it from the on-disk cache
    /// (`<output_base>/action_cache`, with `action_cache.bad` and `action_cache.tmp`), kept for
    /// the workspace's later commands.
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:897 ExecutionTool.getOrLoadActionCache
    // Java: com/google/devtools/build/lib/runtime/BlazeWorkspace.java:387 BlazeWorkspace.getOrLoadPersistentActionCache
    pub fn get_or_load(
        &self,
        output_base: &Path,
        reporter: &dyn ExtendedEventHandler,
    ) -> std::io::Result<Arc<dyn ActionCache>> {
        let mut held = self.cache.lock().unwrap();
        if let Some(cache) = held.as_ref() {
            return Ok(cache.clone());
        }
        // try (AutoProfiler p = profiledAndLogged("Loading action cache", ProfilerTask.INFO)): the
        // profile task and the log line, under the caller's log site.
        let _p = blaze_util::profiler::google_auto_profiler_utils::profiled_and_logged(
            blaze_util::profiler::google_auto_profiler_utils::LogSite {
                class_name: "com.google.devtools.build.lib.runtime.BlazeWorkspace",
                method_name: "getOrLoadPersistentActionCache",
            },
            "Loading action cache",
            blaze_util::profiler::ProfilerTask::INFO,
        );
        let cache: Arc<dyn ActionCache> = Arc::new(CompactPersistentActionCache::create(
            &output_base.get_child("action_cache"),
            &output_base.get_child("action_cache.bad"),
            &output_base.get_child("action_cache.tmp"),
            Arc::new(JavaClock),
            reporter as &dyn EventHandler,
        )?);
        *held = Some(cache.clone());
        Ok(cache)
    }
}

/// The outcome of the execution phase.
pub struct ExecutionPhaseResult {
    pub evaluation: EvaluationResult,
    pub start: Instant,
    pub stop: Instant,
}

/// `SkyframeBuilder.buildArtifacts` / `SkyframeExecutor.evaluateBuildDriverKeys`: evaluates the
/// build driver keys and the additional artifacts (workspace status) together.
/// `resource_manager` is the command's local resource manager
/// ([`PreparedExecution::resource_manager`]), reset before and after the evaluation as
/// `SkyframeExecutor.buildArtifacts` does. Only the path without merged analysis and execution
/// (blaze_runtime's `executeBuild`), the replay tool and [`crate::buildtool::build_tool`]'s
/// `execute_top_level_targets` (which has no caller) call this function; the merged path
/// evaluates through blaze_sky_top's own `skyframe_build_view::evaluate_build_driver_keys`,
/// whose caller resets at `SkyframeBuildView.analyzeAndExecuteTargets`' points.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2170 SkyframeExecutor.evaluateBuildDriverKeys
pub fn evaluate_build_driver_keys(
    evaluator: &Evaluator,
    build_driver_keys: &[BuildDriverKey],
    additional_artifacts: &[Artifact],
    config: &ExecutionToolConfig,
    resource_manager: &ResourceManager,
    reporter: Arc<dyn ExtendedEventHandler>,
) -> Result<ExecutionPhaseResult, Interrupted> {
    let start = Instant::now();
    // Java's roots: Iterables.concat(Artifact.keys(artifactsToBuild), targetKeys, aspectKeys,
    // testKeys): the artifacts (here the workspace status ones) first.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1964 SkyframeExecutor.buildArtifacts
    let mut roots: Vec<SkyKey> = additional_artifacts.iter().map(artifact_key).collect();
    roots.extend(build_driver_keys.iter().cloned().map(SkyKey::new));
    let ctx = EvaluationContext {
        keep_going: config.keep_going,
        parallelism: config.jobs,
        event_handler: reporter,
        // PORT: Blaze only (see EvaluationContext::thread_stack_size). Spawns fork the process
        // (blaze_shell's JavaProcess runs Java's child-side steps in a pre_exec hook), and with
        // the kernel's heuristic overcommit a fork must account every writable private mapping
        // of the parent, including the reserved evaluator thread stacks: hundreds of threads at
        // the analysis default (256 MB) exceed RAM and the fork fails with ENOMEM. The Starlark
        // code of the execution phase (map_each callbacks of command lines and action keys) does
        // not run on these stacks: SkyframeActionExecutor runs `Action.execute` and the action
        // key computations on an EVAL_STACK_SIZE thread
        // (blaze_exec::exec::evaluation_stack::on_evaluation_stack).
        thread_stack_size: 16 << 20,
        ..EvaluationContext::default()
    };
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1946 SkyframeExecutor.buildArtifacts
    resource_manager.reset_resource_usage();
    let evaluation = evaluator.evaluate(&roots, &ctx);
    // finally: also releases thread locks.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:1968 SkyframeExecutor.buildArtifacts
    resource_manager.reset_resource_usage();
    // skyframeExecutor.resetBuildDriverFunction(), in the finally block of the evaluation: the
    // function's per-build states (the events posted for each key, the keys checked for
    // conflicts) start over. Required for incremental correctness: a server keeps the build arena
    // that holds them across commands, and a key that did not finish (its build failed) would
    // otherwise keep its posted events, which the next build would not post again.
    // PORT: Java's path without merged analysis and execution evaluates no BuildDriverKey;
    // Blaze's does (blaze_runtime commands/build.rs), so it resets the states as the merged path
    // does.
    // Java: com/google/devtools/build/lib/skyframe/SkyframeBuildView.java:749 SkyframeBuildView.analyzeAndExecuteTargets
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2616 SkyframeExecutor.resetBuildDriverFunction
    blaze_sky_exec::build_driver_function::BuildDriverFunction::reset_states();
    Ok(ExecutionPhaseResult {
        evaluation: evaluation?,
        start,
        stop: Instant::now(),
    })
}

/// `skyframeExecutor.evaluateSkyKeys(eventHandler, Artifact.keys(artifacts), keepGoing)`: the
/// coverage report artifacts, evaluated after the tests
/// (`SkyframeBuildView.analyzeAndExecuteTargets`).
///
/// `parallelism` is Java's `DEFAULT_THREAD_COUNT`. PORT: Java evaluates uninterruptibly
/// (`callUninterruptibly`, which re-asserts the interrupt afterwards); an interrupt of this
/// evaluation is returned to the caller instead.
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2260 SkyframeExecutor.evaluateSkyKeys
pub fn evaluate_artifacts(
    evaluator: &Evaluator,
    artifacts: &[Artifact],
    config: &ExecutionToolConfig,
    parallelism: usize,
    reporter: Arc<dyn ExtendedEventHandler>,
) -> Result<EvaluationResult, Interrupted> {
    let roots: Vec<SkyKey> = artifacts.iter().map(artifact_key).collect();
    let ctx = EvaluationContext {
        keep_going: config.keep_going,
        parallelism,
        event_handler: reporter,
        // As in evaluate_build_driver_keys.
        thread_stack_size: 16 << 20,
        ..EvaluationContext::default()
    };
    evaluator.evaluate(&roots, &ctx)
}

/// Called after a single Skyframe evaluation that involves action execution: the rewind
/// strategy posts the build's `PostableActionRewindingStats` and forgets its records.
///
/// PORT: Java also drops the execution progress receiver and calls
/// `skyframeActionExecutor.executionOver()`, which only release references here (Blaze drops
/// the executor's per-evaluation state with the evaluation).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2510 SkyframeExecutor.cleanUpAfterSingleEvaluationWithActionExecution
pub fn clean_up_after_single_evaluation_with_action_execution(
    executor: &SkyframeActionExecutor,
    event_handler: &dyn ExtendedEventHandler,
) {
    executor
        .action_rewind_strategy()
        .reset(executor, event_handler);
}

/// Asks the Skyframe evaluator to run a single exclusive test (the `TestCompletionKey` of one
/// exclusive test, `exclusiveTesting = true`), resetting `resource_manager` (the command's local
/// resource manager, [`PreparedExecution::resource_manager`]) before and after the evaluation.
/// The path without merged analysis and execution calls it too: `runExclusiveTest` resets at
/// the same two points (SkyframeExecutor.java:2014, :2028).
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2033 SkyframeExecutor.runExclusiveTestSkymeld
pub fn run_exclusive_test_skymeld(
    evaluator: &Evaluator,
    test_completion_key: &TestCompletionKey,
    config: &ExecutionToolConfig,
    resource_manager: &ResourceManager,
    reporter: Arc<dyn ExtendedEventHandler>,
) -> Result<EvaluationResult, Interrupted> {
    let ctx = EvaluationContext {
        keep_going: config.keep_going,
        parallelism: config.jobs,
        event_handler: reporter,
        // As in evaluate_build_driver_keys.
        thread_stack_size: 16 << 20,
        ..EvaluationContext::default()
    };
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2043 SkyframeExecutor.runExclusiveTestSkymeld
    resource_manager.reset_resource_usage();
    let result = evaluator.evaluate(&[SkyKey::new(test_completion_key.clone())], &ctx);
    // finally
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2047 SkyframeExecutor.runExclusiveTestSkymeld
    resource_manager.reset_resource_usage();
    result
}

/// The `BuildSummaryStatsModule.buildComplete` lines: `Elapsed time: ...` (with
/// `, Critical Path: ...` when `executorInit` registered a critical path computer) and the
/// process summary, or the `--experimental_stats_summary` lines. `elapsed_seconds` is
/// `event.getResult().getElapsedSeconds()` and `stop_time_millis`
/// `event.getResult().getStopTime()`. Posts the `CriticalPathEvent`.
///
/// PORT: the build tool log values ("elapsed time", "critical path", "process stats") are added
/// by the command's BEP side, which owns the `BuildToolLogCollection`
/// ([`ExecutionEventCollector::critical_path_tool_log`]); so are the profiler's stop and the
/// profile's tool log entry (blaze_runtime `profiler_init::stop_and_publish_profile`). The logger
/// lines go to the server log (blaze_util `server_logger`).
// Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:153 BuildSummaryStatsModule.buildComplete
pub fn report_build_summary_stats(
    reporter: &dyn ExtendedEventHandler,
    collector: &ExecutionEventCollector,
    elapsed_seconds: f64,
    stop_time_millis: i64,
) {
    // We might want to make this conditional on a flag; it can sometimes be a bit of a nuisance.
    let mut items = vec![format!(
        "Elapsed time: {}s",
        java_format_fixed(elapsed_seconds, 3)
    )];

    let mut critical_path = AggregatedCriticalPath::empty();
    let critical_path_computer = collector.critical_path_computer.lock().clone();
    if let Some(critical_path_computer) = &critical_path_computer {
        // Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:168 BuildSummaryStatsModule.buildComplete
        let _c = blaze_util::profiler::Profiler::instance().profile(
            blaze_util::profiler::ProfilerTask::CRITICAL_PATH,
            "Critical path",
        );
        critical_path = critical_path_computer.aggregate();
        reporter.post(Arc::new(CriticalPathEvent::new(critical_path.clone())));
        items.push(critical_path.to_string_summary_no_remote());
        *collector.critical_path_tool_log.lock() = Some(critical_path.to_string());
        // Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:179 BuildSummaryStatsModule.buildComplete
        blaze_util::server_logger::info(
            "com.google.devtools.build.lib.runtime.BuildSummaryStatsModule",
            "buildComplete",
            &critical_path.to_string(),
        );
        blaze_util::server_logger::info(
            "com.google.devtools.build.lib.runtime.BuildSummaryStatsModule",
            "buildComplete",
            &format!(
                "Slowest actions:\n  {}",
                critical_path_computer
                    .get_slowest_components()
                    .iter()
                    .map(|c| c.to_string())
                    .collect::<Vec<_>>()
                    .join("\n  ")
            ),
        );
        // We reverse the critical path because the profiler expect events ordered by the time
        // when the actions were executed while critical path computation is stored in the
        // reverse way.
        // Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:184 BuildSummaryStatsModule.buildComplete
        for stat in critical_path.components().iter().rev() {
            blaze_util::profiler::Profiler::instance().log_simple_task_duration(
                stat.get_start_time_nanos(),
                stat.get_elapsed_time(),
                blaze_util::profiler::ProfilerTask::CRITICAL_PATH_COMPONENT,
                &stat.pretty_print_action(),
            );
        }
    }

    let spawn_summary = collector.spawn_stats.get_summary();
    let spawn_summary_string = SpawnStats::convert_summary_to_string(&spawn_summary);
    if collector.stats_summary.load(Ordering::SeqCst) {
        reporter.handle(&Event::info(spawn_summary_string));
        reporter.handle(&Event::info(format!(
            "Total action wall time {}s",
            java_format_fixed(
                collector.spawn_stats.get_total_wall_time_millis() as f64 / 1000.0,
                2
            )
        )));
        if !critical_path.is_empty_instance() {
            reporter.handle(&Event::info(critical_path.get_new_string_summary()));
        }
        let now = stop_time_millis;
        let command_start_millis = collector.command_start_millis.load(Ordering::SeqCst);
        let execution_time = collector.execution_end_millis.load(Ordering::SeqCst)
            - collector.execution_start_millis.load(Ordering::SeqCst);
        let overhead_time = now - command_start_millis - execution_time;
        reporter.handle(&Event::info(format!(
            "Elapsed time {}s (preparation {}s, execution {}s)",
            java_format_fixed((now - command_start_millis) as f64 / 1000.0, 2),
            java_format_fixed(overhead_time as f64 / 1000.0, 2),
            java_format_fixed(execution_time as f64 / 1000.0, 2)
        )));
        // Java: com/google/devtools/build/lib/runtime/BuildSummaryStatsModule.java:236 BuildSummaryStatsModule.buildComplete
        blaze_util::server_logger::info(
            "com.google.devtools.build.lib.runtime.BuildSummaryStatsModule",
            "buildComplete",
            &format!("Stats summary: {}", items.join(", ")),
        );
    } else {
        reporter.handle(&Event::info(items.join(", ")));
        reporter.handle(&Event::info(spawn_summary_string));
    }

    // finally: eventBus.unregister(criticalPathComputer); criticalPathComputer = null.
    *collector.critical_path_computer.lock() = None;
    *collector.action_graph.lock() = None;
}

/// `UiStateTracker.buildComplete`: `Build completed successfully, N total actions` or
/// `Build did NOT complete successfully`.
// Java: com/google/devtools/build/lib/runtime/UiStateTracker.java:481 UiStateTracker.buildComplete
pub fn build_complete_event(
    success: bool,
    failed_tests: i32,
    collector: &ExecutionEventCollector,
) -> Event {
    if success {
        let actions_completed = collector.actions_completed.load(Ordering::SeqCst);
        let mut s = String::from("Build completed");
        if failed_tests == 0 {
            s.push_str(" successfully");
        } else {
            s.push_str(&format!(
                ", {}{} FAILED",
                failed_tests,
                pluralize(" test", failed_tests)
            ));
        }
        // newStatsSummary is false by default.
        s.push_str(&format!(
            ", {}{}",
            actions_completed,
            pluralize(" total action", actions_completed)
        ));
        Event::info(s)
    } else {
        Event::error("Build did NOT complete successfully")
    }
}

// Java: com/google/devtools/build/lib/runtime/UiStateTracker.java:512 UiStateTracker.pluralize
fn pluralize(noun: &str, count: i32) -> String {
    format!("{}{}", noun, if count == 1 { "" } else { "s" })
}

/// `String.format("%,d", n)` in the en_US locale.
fn group_thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

#[cfg(test)]
mod resource_reset_tests {
    use std::sync::Arc;

    use blaze_exec::actions::resource_manager::{ResourceManager, ResourcePriority};
    use blaze_exec::actions::{FakeOwner, ResourceSet};
    use blaze_vfs::{DigestHashFunction, FileSystemExt, UnixFileSystem};

    use super::{ExecutionToolConfig, PersistentActionCacheHolder, evaluate_build_driver_keys};

    pub(super) fn config(exec_root: &blaze_vfs::Path) -> ExecutionToolConfig {
        ExecutionToolConfig {
            persistent_action_cache: Arc::new(PersistentActionCacheHolder::new()),
            file_system: exec_root.get_file_system().clone(),
            output_base: exec_root.clone(),
            exec_root: exec_root.clone(),
            install_base: exec_root.clone(),
            bin_tools: Arc::new(blaze_exec::exec::bin_tools::BinTools::empty(exec_root.clone())),
            client_env: Default::default(),
            keep_going: false,
            verbose_failures: false,
            jobs: 1,
            command_id: String::new(),
            execution_options: None,
            sandbox_options: None,
            local_execution_options: None,
            remote_options: None,
            dynamic_execution_options: None,
            worker_options: None,
            package_path_entries: Vec::new(),
            repo_contents_cache_path: None,
            test_arguments: Vec::new(),
            action_temps_directory: exec_root.get_relative_str("bazel-out/_tmp/actions"),
            writable_outputs: false,
            archived_artifacts_mnemonics_filter: None,
            throttle_action_cache_check: true,
            output_directory_helper: Arc::new(
                blaze_exec::actions::action_output_directory_helper::CommandOutputDirectoryHelper::new(
                    None,
                ),
            ),
            output_filter: None,
            remote: Default::default(),
            module_spawn_strategy_registrations: Vec::new(),
            module_action_context_registrations: Vec::new(),
            module_names: Vec::new(),
            bug_reporter: None,
            strategy_policy: Default::default(),
        }
    }

    /// The command's resource manager is reset before and after each evaluation with action
    /// execution (SkyframeExecutor.java:1946, :1968): resources an earlier evaluation left
    /// claimed (here a handle never closed, on a thread of its own, as an evaluation that ended
    /// without its action giving them back) do not carry over, and the next evaluation starts
    /// from zero. Two evaluations on one manager; the second starts and ends with nothing in use.
    #[test]
    fn blaze_only_each_execution_evaluation_starts_with_no_resources_in_use() {
        let dir = tempfile::tempdir().unwrap();
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        let exec_root = fs.get_path(dir.path().to_str().unwrap());
        let config = config(&exec_root);
        let evaluator = blaze_skyframe::EvaluatorBuilder::new().build();
        let manager = ResourceManager::new();
        manager.set_available_resources(ResourceSet::create(1000.0, 2.0, 2));

        let evaluate = || {
            evaluate_build_driver_keys(
                &evaluator,
                &[],
                &[],
                &config,
                &manager,
                Arc::new(blaze_events::StoredEventHandler::default()),
            )
            .unwrap()
        };
        evaluate();
        // An evaluation that ends with resources still claimed.
        let leaking = manager.clone();
        std::thread::spawn(move || {
            let handle = leaking
                .acquire_resources(
                    &FakeOwner::new("Mnemonic", None, None),
                    &ResourceSet::create(10.0, 1.0, 1),
                    ResourcePriority::Local,
                )
                .unwrap();
            std::mem::forget(handle);
        })
        .join()
        .unwrap();
        assert!(manager.in_use());

        evaluate();
        assert!(!manager.in_use());
        assert_eq!(manager.get_used_cpu(), 0.0);
        assert_eq!(manager.get_used_memory_in_mb(), 0.0);
    }
}

#[cfg(test)]
mod io_exception_text_tests {
    use std::cell::RefCell;
    use std::io;

    use blaze_util::server_logger::Level;
    use blaze_vfs::{DigestHashFunction, FileSystemExt, UnixFileSystem};

    /// The action cache's load failing on an OS error: Java's `IOException.getMessage()` is the
    /// `strerror` text alone (the JDK's `JNU_ThrowIOExceptionWithLastError`; the oracle prints
    /// "No space left on device" for ENOSPC, briefs/ioerr-routing-1213.md). Before: "No space
    /// left on device (os error 28)".
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:901 ExecutionTool.getOrLoadActionCache
    #[test]
    fn couldnt_create_action_cache_message_is_the_exception_message() {
        assert_eq!(
            super::couldnt_create_action_cache_message(&io::Error::from_raw_os_error(28)),
            "Couldn't create action cache: No space left on device. If error persists, use \
             'bazel clean'."
        );
        // A file system error keeps the native layer's message.
        assert_eq!(
            super::couldnt_create_action_cache_message(&io::Error::new(
                io::ErrorKind::PermissionDenied,
                "/ob/action_cache (Permission denied)"
            )),
            "Couldn't create action cache: /ob/action_cache (Permission denied). If error \
             persists, use 'bazel clean'."
        );
    }

    type Record = (Level, String, String, String, Option<String>);
    thread_local! {
        /// The records logged on this thread. The server_logger sink is set once per process
        /// and every test of the crate shares it; a test of another module that logs at the
        /// same moment does so on its own thread, so its records never reach this list.
        static RECORDS: RefCell<Vec<Record>> = const { RefCell::new(Vec::new()) };
    }

    fn capture(level: Level, class: &str, method: &str, message: &str, cause: Option<&str>) {
        RECORDS.with_borrow_mut(|records| {
            records.push((
                level,
                class.to_owned(),
                method.to_owned(),
                message.to_owned(),
                cause.map(str::to_owned),
            ))
        });
    }

    /// `logger.atWarning().withCause(deleteTreeFailure)`: the trace starts with the exception's
    /// `toString()`, whose class is the one the native layer throws for the errno (EACCES:
    /// `FileAccessException`, unix_jni.cc PostException). Before: "java.io.IOException: ...".
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:642 ExecutionTool.logDeleteTreeFailure
    #[test]
    fn log_delete_tree_failure_names_the_native_exception_class() {
        blaze_util::server_logger::set_sink(capture);
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        let directory = fs.get_path("/nonexistent-blaze-exec6-delete-tree-test");
        super::log_delete_tree_failure(
            &directory,
            "action output directory",
            &io::Error::new(
                io::ErrorKind::PermissionDenied,
                "[unix_jni.cc:1111] /nonexistent-blaze-exec6-delete-tree-test/a (Permission \
                 denied)",
            ),
        );
        // log_delete_tree_failure logs on the calling thread.
        let records = RECORDS.with_borrow(|records| records.clone());
        let class = "com.google.devtools.build.lib.buildtool.ExecutionTool".to_owned();
        let method = "logDeleteTreeFailure".to_owned();
        assert_eq!(
            records,
            vec![
                (
                    Level::Warning,
                    class.clone(),
                    method.clone(),
                    "Failed to delete action output directory \
                     '/nonexistent-blaze-exec6-delete-tree-test'"
                        .to_owned(),
                    Some(
                        "com.google.devtools.build.lib.vfs.FileAccessException: \
                         [unix_jni.cc:1111] /nonexistent-blaze-exec6-delete-tree-test/a \
                         (Permission denied)"
                            .to_owned()
                    ),
                ),
                (
                    Level::Warning,
                    class,
                    method,
                    "'/nonexistent-blaze-exec6-delete-tree-test' does not exist".to_owned(),
                    None,
                ),
            ]
        );
    }
}

#[cfg(test)]
mod executor_lifecycle_listener_tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use blaze_vfs::{DigestHashFunction, FileSystemExt, UnixFileSystem};

    use super::{
        ActionCacheOptions, ExecutorLifecycleListener, PreparedExecution, create_execution,
    };

    /// Counts the calls of each method.
    #[derive(Default)]
    struct RecordingListener {
        starting: AtomicUsize,
        ending: AtomicUsize,
    }

    impl ExecutorLifecycleListener for RecordingListener {
        fn to_string_java(&self) -> String {
            "RecordingListener".to_owned()
        }
        fn execution_phase_starting(&self) {
            self.starting.fetch_add(1, Ordering::SeqCst);
        }
        fn execution_phase_ending(&self) {
            self.ending.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// The execution of a command, with two recording listeners added.
    fn prepared_with_listeners(
        dir: &tempfile::TempDir,
    ) -> (PreparedExecution, [Arc<RecordingListener>; 2]) {
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        let exec_root = fs.get_path(dir.path().to_str().unwrap());
        let config = super::resource_reset_tests::config(&exec_root);
        let prepared = create_execution(
            &config,
            Arc::new(blaze_events::StoredEventHandler::default()),
            None,
            Vec::new(),
            ActionCacheOptions::default(),
        )
        .unwrap();
        let listeners = [
            Arc::new(RecordingListener::default()),
            Arc::new(RecordingListener::default()),
        ];
        for listener in &listeners {
            prepared.add_executor_lifecycle_listener(listener.clone());
        }
        (prepared, listeners)
    }

    /// The loop of `unconditionalExecutionPhaseFinalizations` (ExecutionTool.java:595-597) tells
    /// every listener the phase ends, once each, and nothing else.
    #[test]
    fn blaze_only_execution_phase_ending_tells_each_listener_once() {
        let dir = tempfile::tempdir().unwrap();
        let (prepared, listeners) = prepared_with_listeners(&dir);
        prepared.execution_phase_ending();
        for listener in &listeners {
            assert_eq!(listener.ending.load(Ordering::SeqCst), 1);
            assert_eq!(listener.starting.load(Ordering::SeqCst), 0);
        }
    }

    /// `ExecutionTool.shutdown()` (ExecutionTool.java:243-247) tells every listener the phase
    /// ends, once each, and nothing else.
    #[test]
    fn blaze_only_shutdown_tells_each_listener_once() {
        let dir = tempfile::tempdir().unwrap();
        let (prepared, listeners) = prepared_with_listeners(&dir);
        prepared.shutdown();
        for listener in &listeners {
            assert_eq!(listener.ending.load(Ordering::SeqCst), 1);
            assert_eq!(listener.starting.load(Ordering::SeqCst), 0);
        }
    }
}
