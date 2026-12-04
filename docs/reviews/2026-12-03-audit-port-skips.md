# Audit of `PORT: skipped` comments at checkpoint 54

Auditor: regression auditor (Fable 5.2), read-only. Date: 2026-12-03.
Commit: `2a0c6b0` (tree read from `~/.cache/blaze/work/root-runs/map-54/tree/crates`).
Row-level result: `~/.cache/blaze/work/skip-audit/skips.tsv` (1,684 rows; scripts beside it).

## Verdict

**STOP**, bound to `2a0c6b0`. Three skips change what a default build writes:

| Row | Rust | What differs by default |
| --- | --- | --- |
| SK-1 | `blaze_sky_top/src/skyframe_executor.rs:1277` | The profile task `SkyframeExecutor.getWorkspaceStatusArtifact` (SkyframeExecutor.java:1604) is in the oracle's default `command.profile.gz` on every build. Rust records none. |
| SK-2 | `blaze_repo_rules/src/repository/repository_fetch_function.rs:400` | The profile task `REPOSITORY_FETCH` ("Fetching repository", RepositoryFetchFunction.java:141) is in the oracle's default profile whenever a repository is fetched. Rust records none. |
| SK-3 | `blaze_runtime/src/commands/build.rs:1620` | `ExecutorLifecycleListener.executorCreated` is never notified. Java's `IncludeScanningModule` then logs "Include scanning configured to use a direct executor" (INFO) to `java.log` on every build with an executor. The string is not in the tree. |

All three are differences in a file Bazel writes (the profile, `java.log`), not in build outputs,
the console or exit codes. I found no skip that changes those by default. If root rules that
profile and `java.log` content rank with console text ("for the end"), the verdict under that
ruling would be PASS with the same list as work items; I did not make that ruling.

## Counts

1,484 `PORT: skipped` comments (the brief said 1,481; `grep -rn 'PORT: skipped'` over `*.rs` gives
1,484 lines). One comment often names several Java methods, which is why the map counts 2,855
skipped methods. I did not compute how many of the 2,855 methods fall under each class.

| Class | Comments |
| --- | --- |
| V-STRUCT | 863 |
| V-DEAD | 379 |
| V-PLATFORM | 100 |
| INVALID-OBSERVABLE | 119 (S1: 3, S2: 70, S3: 46) |
| UNSURE | 23 |

Other wordings found: `PORT: not ported` (11) and the words `not ported:` (189). Of these 200,
145 are `#[ignore]` reasons or test comments, 46 are prose in comments or messages, 5 sit on
functions that call `unported!` (honest sites), 2 are dead code as stated, 2 are structural
(one stale: `blaze_runtime/src/bazel_modules.rs:504` says RemoteModule is not ported).
`PORT: omitted` and `PORT: no-op` do not occur. I did not look for unmarked omissions; three
turned up by accident and are listed under "Outside the comments".

By crate:

| Crate | V-STRUCT | V-PLATFORM | V-DEAD | INVALID | UNSURE | Total |
| --- | --- | --- | --- | --- | --- | --- |
| blaze_util | 200 | 4 | 72 | 1 | 0 | 277 |
| blaze_sky_loading | 74 | 0 | 79 | 4 | 0 | 157 |
| blaze_runtime | 74 | 28 | 34 | 10 | 2 | 148 |
| blaze_packages | 70 | 0 | 28 | 0 | 0 | 98 |
| blaze_exec | 21 | 20 | 11 | 44 | 0 | 96 |
| blaze_rules | 17 | 3 | 62 | 3 | 0 | 85 |
| blaze_sky_top | 44 | 3 | 13 | 15 | 0 | 75 |
| blaze_analysis | 51 | 1 | 19 | 1 | 0 | 72 |
| blaze_skyframe | 61 | 0 | 4 | 0 | 1 | 66 |
| blaze_sky_exec | 39 | 1 | 11 | 10 | 0 | 61 |
| blaze_vfs | 25 | 8 | 7 | 0 | 18 | 58 |
| blaze_remote | 38 | 0 | 8 | 0 | 0 | 46 |
| blaze_options | 21 | 5 | 10 | 0 | 0 | 36 |
| blaze_build_config | 21 | 2 | 5 | 0 | 0 | 28 |
| blaze_repo_fetch | 10 | 6 | 1 | 1 | 0 | 18 |
| blaze_actions | 14 | 1 | 1 | 0 | 0 | 16 |
| blaze_repo_rules | 8 | 2 | 0 | 4 | 1 | 15 |
| blaze_query | 6 | 0 | 2 | 4 | 1 | 13 |
| blaze_sky_analysis | 9 | 0 | 1 | 3 | 0 | 13 |
| blaze_buildtool | 3 | 1 | 0 | 8 | 0 | 12 |
| blaze_collect | 11 | 0 | 0 | 0 | 0 | 11 |
| blaze_cquery | 9 | 0 | 1 | 1 | 0 | 11 |
| blaze_bzlmod_model | 10 | 0 | 0 | 0 | 0 | 10 |
| blaze_starlark | 9 | 0 | 0 | 0 | 0 | 9 |
| blaze_bep | 5 | 0 | 2 | 1 | 0 | 8 |
| blaze_server | 0 | 3 | 0 | 5 | 0 | 8 |
| blaze_shell | 0 | 5 | 0 | 3 | 0 | 8 |
| blaze_cc_features | 2 | 0 | 5 | 0 | 0 | 7 |
| blaze_client | 0 | 7 | 0 | 0 | 0 | 7 |
| blaze_events | 4 | 0 | 0 | 0 | 0 | 4 |
| blaze_optdefs | 4 | 0 | 0 | 0 | 0 | 4 |
| blaze_config | 0 | 0 | 2 | 0 | 0 | 2 |
| blaze_bes | 0 | 0 | 0 | 1 | 0 | 1 |
| blaze_buildtool_testing | 0 | 0 | 1 | 0 | 0 | 1 |
| blaze_bzlmod | 1 | 0 | 0 | 0 | 0 | 1 |
| blaze_cmdline | 1 | 0 | 0 | 0 | 0 | 1 |
| blaze_starlarkdebug | 1 | 0 | 0 | 0 | 0 | 1 |

## What makes most of the INVALID rows invalid

The first contract let logging, tracing and profiling be skipped. Three facts at this commit
withdraw that for every such comment:

- Blaze has the server log (`blaze_util::server_logger`, 99 call sites) and the profiler
  (`Profiler::instance()`, about 130 call sites), so a skipped line or task is a missing call, not
  a missing subsystem.
- Bazel writes the JSON profile by default, so a skipped `Profiler.profile(...)` shows in a
  default build.
- `--logging=<0..6>` sets the level of `java.log` (BlazeCommandDispatcher.java:549,
  `DebugLoggerConfigurator.setupLogging`), so FINE, FINER and FINEST lines are reachable by flag.

Evidence from the oracle (existing output roots under `~/.cache/blaze/oracle-out`; I started no
server because the suite driver was running): its `java.log` files show 46 distinct logging
methods; its default profiles contain `SkyframeExecutor.getWorkspaceStatusArtifact` and
"Fetching repository"; its `java.log` has the lines of rows SK-3,
`ConfiguredTargetFunction.maybeAcquireSemaphoreWithLogging`, `SymlinkTreeStrategy.createSymlinks`
and "afterCommand yielded different result".

One wrong reason deserves a line: `blaze_sky_analysis/src/configured_target_function.rs:138`
says the CPU-bound semaphore is "off unless set by a flag". It is on by default
(SkyframeExecutor.java:473), and its INFO line is in the oracle's default `java.log`.

## INVALID-OBSERVABLE, in full

Ordered by reach: S1 default behaviour, S2 behind a flag, an input kind or a time threshold,
S3 error and should-not-happen paths.

### S1

| Rust | Java | What is observable |
| --- | --- | --- |
| `blaze_repo_rules/repository/repository_fetch_function.rs:400` | lib/bazel/repository/RepositoryFetchFunction.java:141 RepositoryFetchFunction.co | profile task REPOSITORY_FETCH ("Fetching repository") is in the oracle's default profile whenever a repository is fetched; Rust records none |
| `blaze_runtime/commands/build.rs:1620` | lib/buildtool/ExecutionTool.java:171 ExecutionTool.<init> | ExecutorLifecycleListener.executorCreated is not notified: IncludeScanningModule logs "Include scanning configured to use a direct executor" (INFO) to java.log on every build with an executor (seen in the oracle java.log); the string is absent from the tree |
| `blaze_sky_top/skyframe_executor.rs:1277` | lib/skyframe/SkyframeExecutor.java:1604 SkyframeExecutor.getWorkspaceStatusArtif | profile task "SkyframeExecutor.getWorkspaceStatusArtifact" is in the oracle's default command.profile.gz (every build); Rust records none |

### S2

| Rust | Java | What is observable |
| --- | --- | --- |
| `blaze_analysis/rule/actions_util.rs:96` | lib/actions/Actions.java:200 Actions.verifyGeneratingActionKeys | rate-limited java.log line for shared actions with a tree artifact input (input-dependent) |
| `blaze_bes/module.rs:361` | lib/buildeventservice/BuildEventServiceModule.java:737 BuildEventServiceModule.c | BuildEventServiceModule.logIds: logger.atInfo of the invocation ids (java.log, with --bes_backend) |
| `blaze_buildtool/buildtool/output_directory_links_utils.rs:338` | lib/buildtool/OutputDirectoryLinksUtils.java:285 OutputDirectoryLinksUtils.remov | FINE/FINER/FINEST java.log lines; written with --logging=4..6 (DebugLoggerConfigurator.setupLogging(commonOptions.verbosity)) |
| `blaze_buildtool/buildtool/symlink_forest.rs:222` | lib/buildtool/SymlinkForest.java:166 SymlinkForest.plantSymlinkForestMultiPackag | FINE/FINER/FINEST java.log lines; written with --logging=4..6 (DebugLoggerConfigurator.setupLogging(commonOptions.verbosity)) |
| `blaze_buildtool/buildtool/symlink_forest.rs:250` | lib/buildtool/SymlinkForest.java:166 SymlinkForest.plantSymlinkForestMultiPackag | FINE/FINER/FINEST java.log lines; written with --logging=4..6 (DebugLoggerConfigurator.setupLogging(commonOptions.verbosity)) |
| `blaze_buildtool/buildtool/symlink_forest.rs:264` |  | FINE/FINER/FINEST java.log lines; written with --logging=4..6 (DebugLoggerConfigurator.setupLogging(commonOptions.verbosity)) |
| `blaze_buildtool/buildtool/symlink_forest.rs:274` |  | FINE/FINER/FINEST java.log lines; written with --logging=4..6 (DebugLoggerConfigurator.setupLogging(commonOptions.verbosity)) |
| `blaze_buildtool/buildtool/symlink_forest.rs:413` | lib/buildtool/SymlinkForest.java:365 SymlinkForest.deleteSiblingRepositorySymlin | logger.atInfo "Planted symlink forest in %s" in java.log; reached with --noexperimental_merged_skyframe_analysis_execution (not in the oracle's default log: Skymeld plants through IncrementalPackageRoots) |
| `blaze_buildtool/runtime/ui_state_tracker.rs:867` | lib/runtime/UiStateTracker.java:653 UiStateTracker.logAndGetInflightActions | logger.atInfo "Total number of actions in flight: %d. Most frequent mnemonics: %s" (java.log) |
| `blaze_exec/analysis/actions/file_write_strategy.rs:39` | lib/exec/FileWriteStrategy.java:41 FileWriteStrategy.writeOutputToFile | GoogleAutoProfilerUtils.logged: INFO line in java.log when a file write takes longer than the threshold (default path) |
| `blaze_exec/dynamic/branch.rs:428` | lib/dynamic/Branch.java:160 Branch.prepareFuture | logger.atInfo/atWarning lines of dynamic execution in java.log (--dynamic_local_strategy etc.) |
| `blaze_exec/dynamic/branch.rs:543` | lib/dynamic/RemoteBranch.java:107 RemoteBranch.callImpl | logger.atInfo/atWarning lines of dynamic execution in java.log (--dynamic_local_strategy etc.) |
| `blaze_exec/dynamic/branch.rs:546` | lib/dynamic/RemoteBranch.java:107 RemoteBranch.callImpl | logger.atInfo/atWarning lines of dynamic execution in java.log (--dynamic_local_strategy etc.) |
| `blaze_exec/dynamic/branch.rs:713` | lib/dynamic/LocalBranch.java:121 LocalBranch.runSpawnLocally | logger.atInfo/atWarning lines of dynamic execution in java.log (--dynamic_local_strategy etc.) |
| `blaze_exec/dynamic/dynamic_execution_module.rs:77` | lib/dynamic/DynamicExecutionModule.java:249 DynamicExecutionModule.canIgnoreFail | logger.atInfo/atWarning lines of dynamic execution in java.log (--dynamic_local_strategy etc.) |
| `blaze_exec/dynamic/dynamic_spawn_strategy.rs:207` | lib/dynamic/LocalBranch.java:154 LocalBranch.callImpl | profile tasks of dynamic execution ("delay local branch", DYNAMIC_LOCK) |
| `blaze_exec/dynamic/dynamic_spawn_strategy.rs:377` | lib/dynamic/DynamicSpawnStrategy.java:351 DynamicSpawnStrategy.maybeExecuteNonDy | debugLog is stepLog(Level.FINE) under --experimental_debug_spawn_scheduler; visible in java.log with --logging>=4 |
| `blaze_exec/dynamic/dynamic_spawn_strategy.rs:380` | lib/dynamic/DynamicSpawnStrategy.java:351 DynamicSpawnStrategy.maybeExecuteNonDy | debugLog is stepLog(Level.FINE) under --experimental_debug_spawn_scheduler; visible in java.log with --logging>=4 |
| `blaze_exec/dynamic/dynamic_spawn_strategy.rs:389` | lib/dynamic/DynamicSpawnStrategy.java:351 DynamicSpawnStrategy.maybeExecuteNonDy | debugLog is stepLog(Level.FINE) under --experimental_debug_spawn_scheduler; visible in java.log with --logging>=4 |
| `blaze_exec/dynamic/dynamic_spawn_strategy.rs:636` | lib/dynamic/DynamicSpawnStrategy.java:651 DynamicSpawnStrategy.stopBranch | profile tasks of dynamic execution ("delay local branch", DYNAMIC_LOCK) |
| `blaze_exec/dynamic/dynamic_spawn_strategy.rs:712` | lib/dynamic/DynamicSpawnStrategy.java:200 DynamicSpawnStrategy.exec | debugLog is stepLog(Level.FINE) under --experimental_debug_spawn_scheduler; visible in java.log with --logging>=4 |
| `blaze_exec/dynamic/dynamic_spawn_strategy.rs:804` |  | debugLog is stepLog(Level.FINE) under --experimental_debug_spawn_scheduler; visible in java.log with --logging>=4 |
| `blaze_exec/exec/symlink_tree_strategy.rs:200` | lib/exec/SymlinkTreeStrategy.java:58 SymlinkTreeStrategy.createSymlinks | GoogleAutoProfilerUtils.logged: the oracle java.log has "Spent 295 milliseconds doing running action 'Creating runfiles tree ...'" (INFO, above MIN_LOGGING) in a default build |
| `blaze_exec/exec/local/local_spawn_runner.rs:239` | lib/exec/local/LocalSpawnRunner.java:217 LocalSpawnRunner.SubprocessHandler.run | LocalSpawnRunner.stepLog writes java.log at INFO/WARNING/SEVERE (also "running locally" for every local spawn, LocalSpawnRunner.java:357, which Rust does not log either); reached with --spawn_strategy=local or a local fallback |
| `blaze_exec/exec/local/local_spawn_runner.rs:353` | lib/exec/local/LocalSpawnRunner.java:353 LocalSpawnRunner.SubprocessHandler.star | LocalSpawnRunner.stepLog writes java.log at INFO/WARNING/SEVERE (also "running locally" for every local spawn, LocalSpawnRunner.java:357, which Rust does not log either); reached with --spawn_strategy=local or a local fallback |
| `blaze_exec/exec/local/local_spawn_runner.rs:443` | lib/exec/local/LocalSpawnRunner.java:405 LocalSpawnRunner.SubprocessHandler.star | LocalSpawnRunner.stepLog writes java.log at INFO/WARNING/SEVERE (also "running locally" for every local spawn, LocalSpawnRunner.java:357, which Rust does not log either); reached with --spawn_strategy=local or a local fallback |
| `blaze_exec/exec/local/local_spawn_runner.rs:545` | lib/exec/local/LocalSpawnRunner.java:498 LocalSpawnRunner.SubprocessHandler.mayb | LocalSpawnRunner.stepLog writes java.log at INFO/WARNING/SEVERE (also "running locally" for every local spawn, LocalSpawnRunner.java:357, which Rust does not log either); reached with --spawn_strategy=local or a local fallback |
| `blaze_exec/exec/local/local_spawn_runner.rs:551` | lib/exec/local/LocalSpawnRunner.java:498 LocalSpawnRunner.SubprocessHandler.mayb | LocalSpawnRunner.stepLog writes java.log at INFO/WARNING/SEVERE (also "running locally" for every local spawn, LocalSpawnRunner.java:357, which Rust does not log either); reached with --spawn_strategy=local or a local fallback |
| `blaze_exec/sandbox/hardlinked_sandboxed_spawn.rs:85` | lib/sandbox/HardlinkedSandboxedSpawn.java:85 HardlinkedSandboxedSpawn.hardLinkRe | logger.atInfo "File %s could not be hardlinked..." under --sandbox_debug |
| `blaze_exec/worker/singleplex_worker.rs:530` | lib/worker/SandboxedWorker.java:202 SandboxedWorker.prepareExecution | Profiler tasks of persistent workers (WORKER_SETUP, WORKER_WORKING, WORKER_COPYING_OUTPUTS, "updateRunfiles", "workerExecRoot.createFileSystem"): absent from --profile / the default profile of a build that uses workers |
| `blaze_exec/worker/worker_factory.rs:41` | lib/worker/WorkerFactory.java:270 WorkerFactory.WorkerLoggingHelper.logMessage | logger.atInfo lines of the worker pool and worker factory in java.log (builds with workers) |
| `blaze_exec/worker/worker_pool.rs:584` | lib/worker/WorkerPoolImpl.java:402 WorkerPoolImpl.WorkerKeyPool.reset | logger.atInfo lines of the worker pool and worker factory in java.log (builds with workers) |
| `blaze_exec/worker/worker_spawn_runner.rs:167` | lib/worker/WorkerSpawnRunner.java:157 WorkerSpawnRunner.exec | Profiler tasks of persistent workers (WORKER_SETUP, WORKER_WORKING, WORKER_COPYING_OUTPUTS, "updateRunfiles", "workerExecRoot.createFileSystem"): absent from --profile / the default profile of a build that uses workers |
| `blaze_exec/worker/worker_spawn_runner.rs:194` | lib/worker/WorkerSpawnRunner.java:157 WorkerSpawnRunner.exec | Profiler tasks of persistent workers (WORKER_SETUP, WORKER_WORKING, WORKER_COPYING_OUTPUTS, "updateRunfiles", "workerExecRoot.createFileSystem"): absent from --profile / the default profile of a build that uses workers |
| `blaze_exec/worker/worker_spawn_runner.rs:353` | lib/worker/WorkerSpawnRunner.java:375 WorkerSpawnRunner.execInWorker | Profiler tasks of persistent workers (WORKER_SETUP, WORKER_WORKING, WORKER_COPYING_OUTPUTS, "updateRunfiles", "workerExecRoot.createFileSystem"): absent from --profile / the default profile of a build that uses workers |
| `blaze_exec/worker/worker_spawn_runner.rs:431` |  | Profiler tasks of persistent workers (WORKER_SETUP, WORKER_WORKING, WORKER_COPYING_OUTPUTS, "updateRunfiles", "workerExecRoot.createFileSystem"): absent from --profile / the default profile of a build that uses workers |
| `blaze_exec/worker/worker_spawn_runner.rs:566` | lib/worker/WorkerSpawnRunner.java:505 WorkerSpawnRunner.executeRequest | Profiler tasks of persistent workers (WORKER_SETUP, WORKER_WORKING, WORKER_COPYING_OUTPUTS, "updateRunfiles", "workerExecRoot.createFileSystem"): absent from --profile / the default profile of a build that uses workers |
| `blaze_exec/worker/worker_spawn_runner.rs:605` | lib/worker/WorkerSpawnRunner.java:505 WorkerSpawnRunner.executeRequest | Profiler tasks of persistent workers (WORKER_SETUP, WORKER_WORKING, WORKER_COPYING_OUTPUTS, "updateRunfiles", "workerExecRoot.createFileSystem"): absent from --profile / the default profile of a build that uses workers |
| `blaze_exec/worker/worker_spawn_runner.rs:619` | lib/worker/WorkerSpawnRunner.java:505 WorkerSpawnRunner.executeRequest | Profiler tasks of persistent workers (WORKER_SETUP, WORKER_WORKING, WORKER_COPYING_OUTPUTS, "updateRunfiles", "workerExecRoot.createFileSystem"): absent from --profile / the default profile of a build that uses workers |
| `blaze_query/sky_query/sky_query_environment.rs:248` | lib/query2/SkyQueryEnvironment.java:262 SkyQueryEnvironment.beforeEvaluateQuery | SkyQuery: logger.atInfo "Using a --universe_scope value of %s" and GoogleAutoProfilerUtils.logged lines in java.log (query --universe_scope) |
| `blaze_query/sky_query/sky_query_environment.rs:252` | lib/query2/SkyQueryEnvironment.java:262 SkyQueryEnvironment.beforeEvaluateQuery | SkyQuery: logger.atInfo "Using a --universe_scope value of %s" and GoogleAutoProfilerUtils.logged lines in java.log (query --universe_scope) |
| `blaze_query/sky_query/sky_query_environment.rs:1666` | lib/query2/SkyQueryEnvironment.java:371 SkyQueryEnvironment.transformParsedQuery | SkyQuery: logger.atInfo "Using a --universe_scope value of %s" and GoogleAutoProfilerUtils.logged lines in java.log (query --universe_scope) |
| `blaze_repo_fetch/authandtls/credentialhelper/credential_helper.rs:46` | lib/authandtls/credentialhelper/CredentialHelper.java:71 CredentialHelper.getCre | profile task CREDENTIAL_HELPER "calling credential helper" (--credential_helper) |
| `blaze_repo_rules/bzlmod/vendor_manager.rs:41` | lib/bazel/bzlmod/VendorManager.java:67 VendorManager.vendorRepos | profile task REPOSITORY_VENDOR (bazel vendor) |
| `blaze_repo_rules/repository/repository_fetch_function.rs:1037` | new StarlarkRepositoryContext(...) (its constructor calls the base | profile task STARLARK_REPOSITORY_FN (default profile, threshold 50 ms) |
| `blaze_repo_rules/starlark/base_external_context.rs:2266` | ImmutableSortedMap.Builder.buildOrThrow. | profile task STARLARK_REPOSITORY_FN (default profile, threshold 50 ms) |
| `blaze_rules/genquery/gen_query.rs:161` |  | genquery: profile task "GenQuery.executeQuery" and the java.log line for large output (builds with a genquery target) |
| `blaze_rules/genquery/gen_query.rs:187` |  | genquery: profile task "GenQuery.executeQuery" and the java.log line for large output (builds with a genquery target) |
| `blaze_rules/starlarkdocextract/starlark_doc_extract.rs:121` | lib/rules/starlarkdocextract/StarlarkDocExtract.java:121 StarlarkDocExtract.load | profile task "BzlDocDump.loadModule" (builds with starlark_doc_extract) |
| `blaze_runtime/dispatcher.rs:1106` | lib/runtime/BlazeCommandDispatcher.java:363 BlazeCommandDispatcher.execExclusive | logger.atWarning "afterCommand yielded different result" is in the oracle java.log after a command-line error |
| `blaze_runtime/runtime.rs:507` | lib/runtime/BlazeRuntime.java:1200 BlazeRuntime.serverMain | logger.atInfo "User interrupt" on SIGINT (java.log) |
| `blaze_shell/command.rs:292` | lib/shell/Command.java:433 Command.logCommand | FINE/FINER/FINEST java.log lines; written with --logging=4..6 (DebugLoggerConfigurator.setupLogging(commonOptions.verbosity)) |
| `blaze_shell/command_result.rs:161` | lib/shell/CommandResult.java:101 CommandResult.logThis | FINE/FINER/FINEST java.log lines; written with --logging=4..6 (DebugLoggerConfigurator.setupLogging(commonOptions.verbosity)) |
| `blaze_shell/consumers.rs:135` | lib/shell/Consumers.java:157 Consumers.AccumulatingConsumer.logConsumptionStrate | FINE/FINER/FINEST java.log lines; written with --logging=4..6 (DebugLoggerConfigurator.setupLogging(commonOptions.verbosity)) |
| `blaze_sky_analysis/configured_target_function.rs:138` | lib/skyframe/ConfiguredTargetFunction.java:221 ConfiguredTargetFunction.State.<i | the comment says the semaphore is off unless a flag sets it; it is on by default (SkyframeExecutor.java:473) and the oracle java.log has its INFO line "Spent N milliseconds waiting for lock acquisition for ConfiguredTargetKey..." in a default build (above a time threshold) |
| `blaze_sky_exec/rewinding/action_rewind_strategy.rs:375` | lib/skyframe/rewinding/ActionRewindStrategy.java:525 ActionRewindStrategy.checkI | logger.atInfo/atWarning lines of action rewinding in java.log (--rewind_lost_inputs) |
| `blaze_sky_exec/rewinding/action_rewind_strategy.rs:820` | String.format("...failedAction: %.10000s", failedAction). | logger.atInfo/atWarning lines of action rewinding in java.log (--rewind_lost_inputs) |
| `blaze_sky_exec/rewinding/rewindable_graph_inconsistency_receiver.rs:121` | lib/skyframe/rewinding/RewindableGraphInconsistencyReceiver.java:65 RewindableGr | logger.atInfo/atWarning lines of action rewinding in java.log (--rewind_lost_inputs) |
| `blaze_sky_exec/rewinding/rewindable_graph_inconsistency_receiver.rs:145` | lib/skyframe/rewinding/RewindableGraphInconsistencyReceiver.java:65 RewindableGr | logger.atInfo/atWarning lines of action rewinding in java.log (--rewind_lost_inputs) |
| `blaze_sky_exec/rewinding/rewindable_graph_inconsistency_receiver.rs:176` | lib/skyframe/rewinding/RewindableGraphInconsistencyReceiver.java:65 RewindableGr | logger.atInfo/atWarning lines of action rewinding in java.log (--rewind_lost_inputs) |
| `blaze_sky_loading/package_function.rs:530` | lib/skyframe/PackageFunction.java:1500 PackageFunction.handlePackagePieceDepende | with --notrack_incremental_state Java globs without Skyframe nodes; Blaze keeps GLOBS nodes: the graph differs (bazel dump --skyframe, node counts in build metrics) |
| `blaze_sky_loading/package_function.rs:531` | lib/skyframe/PackageFunction.java:1500 PackageFunction.handlePackagePieceDepende | with --notrack_incremental_state Java globs without Skyframe nodes; Blaze keeps GLOBS nodes: the graph differs (bazel dump --skyframe, node counts in build metrics) |
| `blaze_sky_loading/package_function.rs:532` | lib/skyframe/PackageFunction.java:1500 PackageFunction.handlePackagePieceDepende | with --notrack_incremental_state Java globs without Skyframe nodes; Blaze keeps GLOBS nodes: the graph differs (bazel dump --skyframe, node counts in build metrics) |
| `blaze_sky_top/analysis_and_execution_phase_runner.rs:107` | lib/buildtool/AnalysisAndExecutionPhaseRunner.java:74 AnalysisAndExecutionPhaseR | logger.atInfo "No analysis requested, so finished" (--noanalyze) |
| `blaze_sky_top/analysis_phase_runner.rs:70` | lib/buildtool/AnalysisAndExecutionPhaseRunner.java:74 AnalysisAndExecutionPhaseR | profile task "Compute instrumentation filter" (bazel coverage / --collect_code_coverage) |
| `blaze_sky_top/artifact_conflict_finder.rs:128` | lib/actions/Actions.java:125 Actions.canBeSharedLogForPotentialFalsePositives | rate-limited java.log line for shared actions with a tree artifact input (input-dependent) |
| `blaze_sky_top/skyfocus.rs:467` | lib/skyframe/SkyframeFocuser.java:151 SkyframeFocuser.SkyfocusNodeVisitor.run | logger.atWarning for more than 10,000 rdeps/deps (Skyfocus flags) |
| `blaze_sky_top/skyframe_executor.rs:159` |  | profile task of the analysis-cache discard (--discard_analysis_cache); the AnalysisCacheClearEvent half has no subscriber (checked) |
| `blaze_sky_top/skyframe_executor.rs:175` |  | with --notrack_incremental_state Java globs without Skyframe nodes; Blaze keeps GLOBS nodes: the graph differs (bazel dump --skyframe, node counts in build metrics) |
| `blaze_util/profiler/mod.rs:4` |  | the comment calls GoogleAutoProfilerUtils Google-internal; its INFO lines are in the oracle java.log (see rows 210, 247); the allocation-tracker and JVM-collector parts are valid (JVM-only) |

### S3

| Rust | Java | What is observable |
| --- | --- | --- |
| `blaze_bep/metrics/criticalpath/critical_path_computer.rs:426` | lib/metrics/criticalpath/CriticalPathComputer.java:354 CriticalPathComputer.fina | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_buildtool/buildtool/symlink_forest.rs:282` |  | logger.atWarning on an I/O error while planting symlinks (java.log) |
| `blaze_cquery/post_analysis_query_environment.rs:1851` | lib/query2/common/AbstractBlazeQueryEnvironment.java:431 AbstractBlazeQueryEnvir | BugReport.sendBugReport / logUnexpected / logger line on a should-not-happen path: a SEVERE or WARNING entry in java.log |
| `blaze_exec/actions/action_cache_checker.rs:830` | lib/actions/ActionCacheChecker.java:315 ActionCacheChecker.loadCachedOutputMetad | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_exec/actions/action_cache_checker.rs:876` |  | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_exec/actions/cache/compact_persistent_action_cache.rs:505` | lib/actions/cache/CompactPersistentActionCache.java:461 CompactPersistentActionC | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_exec/actions/cache/compact_persistent_action_cache.rs:584` | lib/actions/cache/CompactPersistentActionCache.java:591 CompactPersistentActionC | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_exec/actions/cache/compact_persistent_action_cache.rs:1169` | lib/actions/cache/CompactPersistentActionCache.java:652 CompactPersistentActionC | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_exec/exec/action_execution_context.rs:449` | lib/actions/ImportantOutputHandler.java:68 ImportantOutputHandler.processOutputs | the "no caller" claim is false for two of the four: CoverageReportActionBuilder.java:170 calls processTestOutputs (inside profiledAndLogged "Informing important output handler of coverage report") and SkyframeActionExecutor.java:1909 calls processTooLargeStdoutErr; Bazel's one handler has empty bodies, so only the profile/log en |
| `blaze_exec/exec/compact_spawn_log_context.rs:224` | lib/exec/CompactSpawnLogContext.java:227 CompactSpawnLogContext.logSpawn | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_exec/exec/expanded_spawn_log_context.rs:235` |  | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_exec/exec/expanded_spawn_log_context.rs:282` |  | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_exec/sandbox/linux_sandboxed_spawn_runner.rs:629` | lib/sandbox/LinuxSandboxedSpawnRunner.java:103 LinuxSandboxedSpawnRunner.compute | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_exec/sandbox/sandbox_helpers.rs:155` | lib/sandbox/SandboxHelpers.java:178 SandboxHelpers.moveOutputs | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_exec/sandbox/sandbox_module.rs:660` | lib/sandbox/SandboxModule.java:400 SandboxModule.checkSandboxBaseTopOnlyContains | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_exec/sandbox/sandbox_stash.rs:444` | lib/sandbox/SandboxStash.java:351 SandboxStash.turnOffReuse | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_exec/sandbox/sandbox_stash.rs:557` | lib/sandbox/SandboxStash.java:414 SandboxStash.clean | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_query/sky_query/sky_query_environment.rs:1748` | lib/query2/SkyQueryEnvironment.java:1075 maybeGetBuildFileTargetForLoadFileTarge | BugReport.sendBugReport / logUnexpected / logger line on a should-not-happen path: a SEVERE or WARNING entry in java.log |
| `blaze_runtime/bugreport.rs:446` | lib/bugreport/BugReport.java:257 BugReport.handleCrash | BugReport writes SEVERE lines to java.log ("Handling crash with %s", the exception of sendBugReport) for a released binary; only the upload to a remote logging service is Google-internal; bugreport.rs has no server_logger call |
| `blaze_runtime/bugreport.rs:450` | lib/bugreport/BugReport.java:257 BugReport.handleCrash | BugReport writes SEVERE lines to java.log ("Handling crash with %s", the exception of sendBugReport) for a released binary; only the upload to a remote logging service is Google-internal; bugreport.rs has no server_logger call |
| `blaze_runtime/bugreport.rs:451` | lib/bugreport/BugReport.java:257 BugReport.handleCrash | BugReport writes SEVERE lines to java.log ("Handling crash with %s", the exception of sendBugReport) for a released binary; only the upload to a remote logging service is Google-internal; bugreport.rs has no server_logger call |
| `blaze_runtime/bugreport.rs:454` | lib/bugreport/BugReport.java:257 BugReport.handleCrash | BugReport writes SEVERE lines to java.log ("Handling crash with %s", the exception of sendBugReport) for a released binary; only the upload to a remote logging service is Google-internal; bugreport.rs has no server_logger call |
| `blaze_runtime/bugreport.rs:455` | lib/bugreport/BugReport.java:257 BugReport.handleCrash | BugReport writes SEVERE lines to java.log ("Handling crash with %s", the exception of sendBugReport) for a released binary; only the upload to a remote logging service is Google-internal; bugreport.rs has no server_logger call |
| `blaze_runtime/custom_exit_code_publisher.rs:44` | lib/util/CustomExitCodePublisher.java:41 CustomExitCodePublisher.maybeDeleteAbru | logger.atInfo "Deleted old abrupt exit status file" (java.log; after an abrupt exit) |
| `blaze_runtime/commands/build.rs:2503` | lib/buildtool/ExecutionTool.java:1011 ExecutionTool.getExecRoot | ExecutionTool.logDeleteTreeFailure (java.log, error path) |
| `blaze_server/grpc_server_impl.rs:613` | lib/server/GrpcServerImpl.java:539 GrpcServerImpl.executeCommand | logger.atInfo lines of GrpcServerImpl when the client cancels (java.log) |
| `blaze_server/grpc_server_impl.rs:650` | lib/server/GrpcServerImpl.java:539 GrpcServerImpl.executeCommand | logger.atInfo lines of GrpcServerImpl when the client cancels (java.log) |
| `blaze_server/grpc_server_impl.rs:770` | lib/server/GrpcServerImpl.java:622 GrpcServerImpl.executeCommand | logger.atInfo lines of GrpcServerImpl when the client cancels (java.log) |
| `blaze_server/grpc_server_impl.rs:828` | lib/server/GrpcServerImpl.java:715 GrpcServerImpl.doCancel | logger.atInfo lines of GrpcServerImpl when the client cancels (java.log) |
| `blaze_server/grpc_server_impl.rs:866` | lib/server/GrpcServerImpl.java:741 GrpcServerImpl.doUpdateTerminalSize | logger.atInfo lines of GrpcServerImpl when the client cancels (java.log) |
| `blaze_sky_analysis/toolchains/platform_lookup_util.rs:90` | lib/skyframe/toolchains/PlatformLookupUtil.java:74 PlatformLookupUtil.validatePl | BugReport.sendBugReport / logUnexpected / logger line on a should-not-happen path: a SEVERE or WARNING entry in java.log |
| `blaze_sky_analysis/toolchains/target_pattern_util.rs:71` | ArrayList.removeAll. | BugReport.sendBugReport / logUnexpected / logger line on a should-not-happen path: a SEVERE or WARNING entry in java.log |
| `blaze_sky_exec/action_execution_function.rs:346` | failureDetail.getPackageLoading().getCode() (the default instance's code when th | BugReport.sendBugReport / logUnexpected / logger line on a should-not-happen path: a SEVERE or WARNING entry in java.log |
| `blaze_sky_exec/artifact_function.rs:195` | lib/skyframe/ArtifactFunction.java:403 ArtifactFunction.constructErrorMessage | BugReport.sendBugReport / logUnexpected / logger line on a should-not-happen path: a SEVERE or WARNING entry in java.log |
| `blaze_sky_exec/skyframe_action_executor.rs:2259` | lib/skyframe/SkyframeActionExecutor.java:1297 ActionRunner.actuallyCompleteActio | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_sky_exec/skyframe_action_executor.rs:3265` | lib/skyframe/SkyframeActionExecutor.java:1563 SkyframeActionExecutor.reportMissi | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_sky_exec/skyframe_action_executor.rs:3605` | lib/skyframe/ActionOutputMetadataStore.java:245 ActionOutputMetadataStore.constr | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_sky_loading/graph_backed_recursive_package_provider.rs:360` | lib/skyframe/GraphBackedRecursivePackageProvider.java:181 GraphBackedRecursivePa | a java.log line or profile task Java emits and Rust does not (error or rare path unless noted) |
| `blaze_sky_top/action_lookup_conflict_finding_function.rs:266` | lib/skyframe/ActionLookupConflictFindingFunction.java:43 ActionLookupConflictFin | BugReport.sendBugReport / logUnexpected / logger line on a should-not-happen path: a SEVERE or WARNING entry in java.log |
| `blaze_sky_top/action_template_expansion_function.rs:71` | lib/skyframe/ActionTemplateExpansionFunction.java:66 ActionTemplateExpansionFunc | BugReport.sendBugReport / logUnexpected / logger line on a should-not-happen path: a SEVERE or WARNING entry in java.log |
| `blaze_sky_top/cycles_reporter.rs:89` | skyframe/CyclesReporter.java:75 CyclesReporter.reportCycles | BugReport.sendBugReport / logUnexpected / logger line on a should-not-happen path: a SEVERE or WARNING entry in java.log |
| `blaze_sky_top/skyframe_error_processor.rs:120` | lib/skyframe/SkyframeErrorProcessor.java:160 SkyframeErrorProcessor.ErrorProcess | BugReport.sendBugReport / logUnexpected / logger line on a should-not-happen path: a SEVERE or WARNING entry in java.log |
| `blaze_sky_top/skyframe_error_processor.rs:606` | lib/skyframe/SkyframeErrorProcessor.java:240 SkyframeErrorProcessor.processAnaly | BugReport.sendBugReport / logUnexpected / logger line on a should-not-happen path: a SEVERE or WARNING entry in java.log |
| `blaze_sky_top/skyframe_error_processor.rs:950` |  | BugReport.sendBugReport / logUnexpected / logger line on a should-not-happen path: a SEVERE or WARNING entry in java.log |
| `blaze_sky_top/skyframe_error_processor.rs:991` | lib/skyframe/SkyframeErrorProcessor.java:665 SkyframeErrorProcessor.logOrPrintWa | BugReport.sendBugReport / logUnexpected / logger line on a should-not-happen path: a SEVERE or WARNING entry in java.log |
| `blaze_sky_top/skyframe_error_processor.rs:1384` | lib/skyframe/SkyframeErrorProcessor.java:631 SkyframeErrorProcessor.sendBugRepor | BugReport.sendBugReport / logUnexpected / logger line on a should-not-happen path: a SEVERE or WARNING entry in java.log |

### UNSURE

| Rust | Stated reason | What would decide it |
| --- | --- | --- |
| `blaze_query/common/query_transitive_package_preloader.rs:169` | incremental. | Java runs an empty evaluation after a no-keep-going failure "so the graph is not left in an inconsistent state"; with a kept graph this may matter for the next command. Decide by a server-mode sequence (failing query, then a second command) against the oracle |
| `blaze_repo_rules/workspace_rule_event.rs:349` | debug text of the proto (only Java's logging calls it): WorkspaceRuleEvent.logMessage | WorkspaceRuleEvent.logMessage "only Java's logging calls it": decide by the log level of its callers |
| `blaze_runtime/commands/build.rs:3202` | env.recordLastExecutionTime() (only read by the Google-internal ExecutionTool logging). | recordLastExecutionTime "only read by Google-internal logging": readers not traced |
| `blaze_runtime/commands/build.rs:3302` | see above: AnalysisAndExecutionPhaseRunner.TopLevelTargetAnalysisWatcher.handleKnownCoverageArtifacts | as the row above: recordLastExecutionTime "only read by Google-internal logging": readers not traced |
| `blaze_skyframe/graph_inconsistency_receiver.rs:77` | Java's SequencedSkyframeExecutor keeps one evaluator and swaps the delegate per command (getGraphInconsistencyReceiverFo | says no caller reads or resets the inconsistency stats; with one server evaluator kept, whether stats carry over between commands needs a look at SequencedSkyframeExecutor.getGraphInconsistencyReceiverForCommand and its readers |
| `blaze_vfs/in_memory_fs.rs:7` | a test file system (tests use the Unix file system in a temporary directory): FileInfo.isDirectory, FileInfo.isSymbolicL | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:8` | a test file system (tests use the Unix file system in a temporary directory): FileInfo.createReadWriteByteChannel, FileI | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:9` | a test file system (tests use the Unix file system in a temporary directory): InMemoryContentInfo.isDirectory, InMemoryC | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:10` | a test file system (tests use the Unix file system in a temporary directory): InMemoryContentInfo.getLastModifiedTime, I | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:11` | a test file system (tests use the Unix file system in a temporary directory): InMemoryContentInfo.inodeOrThrow, InMemory | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:12` | a test file system (tests use the Unix file system in a temporary directory): InMemoryContentInfo.setWritable, InMemoryC | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:13` | a test file system (tests use the Unix file system in a temporary directory): InMemoryContentInfo.updatePermissions, InM | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:14` | a test file system (tests use the Unix file system in a temporary directory): InMemoryDirectoryInfo.getChild, InMemoryDi | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:15` | a test file system (tests use the Unix file system in a temporary directory): InMemoryDirectoryInfo.isFile, InMemoryDire | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:16` | a test file system (tests use the Unix file system in a temporary directory): InMemoryFileInfo.getSize, InMemoryFileInfo | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:17` | a test file system (tests use the Unix file system in a temporary directory): InMemoryFileInfo.getOutputStream, InMemory | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:18` | a test file system (tests use the Unix file system in a temporary directory): InMemoryFileInfo.ensureWritable, InMemoryF | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:19` | a test file system (tests use the Unix file system in a temporary directory): InMemoryFileInfo.close, InMemoryFileInfo.r | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:20` | a test file system (tests use the Unix file system in a temporary directory): InMemoryFileInfo.size, InMemoryFileInfo.tr | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:21` | a test file system (tests use the Unix file system in a temporary directory): InMemoryFileSystem.inodeOrThrow, InMemoryF | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:22` | a test file system (tests use the Unix file system in a temporary directory): InMemoryFileSystem.createReadWriteByteChan | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:23` | a test file system (tests use the Unix file system in a temporary directory): InMemoryLinkInfo.isDirectory, InMemoryLink | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |
| `blaze_vfs/in_memory_fs.rs:24` | a test file system (tests use the Unix file system in a temporary directory): InMemoryLinkInfo.getLinkContent, InMemoryL | the reason is false at the pin: InMemoryFileSystem is used in production (RemoteActionFileSystem, RemoteExternalOverlayFileSystem, ConfiguredRuleClassProvider, ModuleFileFunction, ExternalFilesHelper, BuildStartingEvent). Decide by checking that each of those users has its own equivalent in Blaze (blaze_exec remote_action_file_system.rs ports one in-memory tree) |

The 18 `blaze_vfs/src/in_memory_fs.rs` rows share one reason ("a test file system ... a Bazel
server never creates an in-memory file system"), which is false at the pin.

## V-DEAD check

I did not sample 30; `deadcheck.py` checked every comment with a dead-type reason: 338 comments
naming 649 methods. For each name it counts references in `src/main/java` outside the declaring
file. 501 names had none in any file that mentions the class. The other 148 I read by eye (most
are same-named methods of other classes: `toString`, `build`, `create`, `close`), and I grepped
83 classes, methods and events by hand, among them every "no subscriber" event (14, none has a
`@Subscribe` method), the `BlazeModule` and `ServerBuilder` defaults (10), eight Java and C++
`*Api` interfaces (no implementer), the standalone package loader (only its tester refers to
it), and the `util/concurrent`, `util/io` and `vfs` classes called unused.

Of that hand sample, 80 hold. Three methods in two comments have a caller:

- `blaze_exec/src/exec/action_execution_context.rs:449` (INVALID, S3):
  `ImportantOutputHandler.processTestOutputs` is called at CoverageReportActionBuilder.java:170
  and `processTooLargeStdoutErr` at SkyframeActionExecutor.java:1909. Bazel's one handler has
  empty bodies for both, so what is lost is the profile and log entry around the coverage call.
- `blaze_exec/src/exec/action_execution_context.rs:86` (kept V-STRUCT): the private
  `withInputMetadataProvider` is called by `withOutputsAsInputs`, which Rust ports under another
  shape (`OutputsAsInputsMetadataProvider`).

## Stale comments (valid today, wording wrong)

Six comments describe one evaluator per command, which the server replaced. By grep the
behaviour they call skipped exists at this commit; I did not review that code:
`blaze_runtime/src/command_environment.rs:1002`, `blaze_runtime/src/dispatcher.rs:1036`,
`blaze_sky_loading/src/skyframe_executor.rs:227`, `blaze_runtime/src/bazel_modules.rs:475`
(`--watchfs`), `blaze_sky_loading/src/sky_functions.rs:6` (hermeticity),
`blaze_runtime/src/bazel_modules.rs:1711` (critical path). About 40 more V-STRUCT comments say
"built per command", "the blocking evaluator", "SkyQuery (not ported)" or "the remote output
service, rejected loudly"; I classified them from the text and did not check each against the
current engine.

## Outside the comments (not audited, seen on the way)

- `LocalSpawnRunner.java:357` logs "running locally" (INFO) for every local spawn; Rust has no
  such call and no comment.
- The oracle's `java.log` has `BlazeCommandDispatcher.exec` "Exit status was ..." and
  `BlazeOptionHandler.parseOptionsInternal` "Error parsing options"; no Rust logger call names
  those classes.
- `blaze_runtime/src/bazel_modules.rs` near line 1985: `BazelDiffAwarenessModule::name()` returns
  "SkymeldModule" (S4, if not intended).

## What I read and what I did not

- Every one of the 1,684 comments was extracted and classified. I read the full text of the 454
  comments with a reason from the brief's list and of 464 others; the remaining 566 were
  classified by pattern on their reason ("replaced by ...", private constructors, Guava and
  `java.util` plumbing, interning, serialization, other operating systems).
- Java opened (column `java_opened`): `yes` 188 rows (statement read or grepped by hand),
  `script` 294 rows (dead-claim grep), `rust` 6 rows (stale comments, Rust grepped), `no` 996.
- Of the 454 comments with a listed reason, 74 were classified without opening the Java:
  interning and memory layout (14), remote analysis caching and serialization (12), JVM heap
  modules ruled not applicable (10), other JVM-only and Google-internal items (12), private
  constructors and other structural rows that only contain a listed word (22),
  `enableAnalysis` (4, from knowledge of the class).
- Sample of the rest: 108 comments opened by hand or script across 21 crates, against the 60
  asked for.
- Not done: no probe was run; no reading of the Rust beyond the lines around a comment; S2 rows
  were not each confirmed against oracle output (only those named above); the severity of a row
  rests on my reading of where its Java is reached.
- `2,855` skipped methods in the map against `1,484` comments: a re-run of the map after the
  INVALID rows become sites will show the real figure.

## Expected fix

Each INVALID row becomes a site: the Java statement ported next to the comment (a
`server_logger` call at the Java level, a `Profiler` task with Java's type and description, the
lifecycle notification for SK-3) and the comment removed. The UNSURE rows need the check named
in the table. The stale comments should be deleted or rewritten by the owners of those files.
