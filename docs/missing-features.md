# Missing features: what is still owed, by owner

Assembled by `scripts/remaining-list` at Thu Dec 24 02:02:37 AM MST 2026, from the owners' lists made against the tree at `ee305fca` plus the steps landed since. It replaces the list of 2026-11-19.

What this is: every item an owner knows to be owed in its crates, in one format. Kinds: MISSING (Java code with no port), LOG (a server-log call, an event subscription or a profiler task not made), TEST (a Java test not ported or ignored for a gap), DEDUP (one Java class ported more than once), TEXT (a message without a record of the oracle), DEVIATION (a recorded difference or a stale note), STEP (a change that is written and waits to run). Sizes are the owner's estimate: S a step of an hour or less, M several steps, L a work package of its own.

What it is not: a measured total. The rows are what the owners found by scanning their crates and by the reviews; a Java class nobody has compared is not here unless the test-port thread's class list below names it. What is left out on purpose is in `docs/not-ported.md`. The marker count (`unported!(`, `unimplemented!(`, `todo!(` in `crates/`) is 0.

## Counts

| Owner | Rows | MISSING | LOG | TEST | DEDUP | TEXT | DEVIATION | STEP | S | M | L | File (sha256, first 12) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| server-5 | 87 | 31 | 14 | 11 | 4 | 5 | 11 | 5 | 60 | 26 | 1 | `server-5/REMAINING.md` 4b19a439171d |
| config | 18 | 4 | 0 | 4 | 5 | 1 | 4 | 0 | 11 | 7 | 0 | `config-cluster/REMAINING.md` 2a05eb5019ee |
| Analysis 2 (ea-8) | 44 | 7 | 13 | 7 | 9 | 4 | 1 | 3 | 36 | 8 | 0 | `ea-8/REMAINING.md` ecc77bf71be1 |
| exec-6 | 45 | 14 | 0 | 9 | 8 | 4 | 5 | 4 | 33 | 12 | 0 | `exec-6/REMAINING.md` e57a89d9f265 |
| remote-9 | 29 | 4 | 2 | 2 | 4 | 7 | 10 | 0 | 19 | 9 | 1 | `remote-9/REMAINING.md` abd6447b69ee |
| query-6 | 13 | 2 | 1 | 2 | 4 | 0 | 4 | 0 | 6 | 4 | 3 | `query-6/REMAINING.md` ed09964e6940 |
| sweep (sweep-2) | 29 | 2 | 0 | 4 | 6 | 11 | 5 | 1 | 26 | 3 | 0 | `sweep-2/remaining/REMAINING.md` 7ea0a0d7dad2 |
| patch owner (debugger-fix) | 14 | 4 | 0 | 1 | 1 | 3 | 4 | 1 | 8 | 5 | 1 | `debugger-fix/REMAINING.md` 39230ae0e1ea |
| I3 | 30 | 16 | 6 | 1 | 2 | 4 | 1 | 0 | 18 | 9 | 3 | `i3/REMAINING.md` 0d21f3e96483 |
| test-port (repo-tests-1) | 15 | 4 | 0 | 3 | 0 | 0 | 4 | 1 | 12 | 3 | 0 | `repo-tests-1/REMAINING.md` 6fe1259d972f |
| **Sum of the lists that are in** | 324 | 88 | 36 | 44 | 43 | 39 | 49 | 15 | 229 | 86 | 9 | |

A kind or size column counts the rows that use exactly that word; a row with another word (a range of sizes, two kinds) is in Rows only, so the columns need not add up to Rows.

Each section below is the owner's file, copied whole; its own counts may include rows this tool's first-table count does not (a second table, a list).

## server-5

Crates: blaze, blaze_client, blaze_server, blaze_runtime, blaze_packages, blaze_repo_rules, blaze_repo_fetch (except downloader/), blaze_bzlmod, blaze_bzlmod_model.

Source: `~/.cache/blaze/work/server-5/REMAINING.md`, sha256 `4b19a439171dc939c1b4807d85f3c1f69c6c4b1caad8f99eb81a696afcaeeafe`.

### server-5: items still owed (2026-12-23)

Crates: blaze, blaze_client, blaze_server, blaze_runtime, blaze_packages, blaze_repo_rules,
blaze_repo_fetch (except downloader/), blaze_bzlmod, blaze_bzlmod_model.

Tree read: working tree at checkpoint 59 (671045fe + a99b8abe) + 3874fae2 + a3ee185b + se-c2
(landed 19:17, log try-swap-test/20261223-191721-2813744). Rows 55-61 added after review 59. Blaze line numbers are as of that tree.
Logger rows come from the sweep's census (~/.cache/blaze/work/sweep-2/logger-census.tsv, 09:42)
checked against the tree: a row is listed only if the tree has no server-log call for that
Java line. Rows whose census "where" was taken as the site are marked (census).

Scan counts in these crates (downloader/ excluded): 0 `unported!`/`unimplemented!`/`todo!`,
72 `#[ignore]`, 294 `PORT: skipped`, 62 "not ported". The `#[ignore]`s not listed below are
not-applicable rulings (Windows, JVM OOM, Java @Ignore) or environment gates (`run with
--ignored`). The skip and "not ported" lines not listed below are the ones I would defend today
(JVM-only, Windows-only, Google-internal); the sweep's two survey tables and my REMAINING scan
are the source for the stale ones listed under DEVIATION.

| # | Item | Kind | Java cite / test | Blaze file:line | Size | Waits on |
|---|------|------|------------------|-----------------|------|----------|
| 2 | Nine `DEFAULT_THREAD_COUNT` uses switched to `default_thread_count()` | STEP | (dtc ruling) | mod_command.rs:101, vendor.rs:135, dispatcher.rs:867, canonicalize.rs:129, info.rs:217, starlark_options_parser.rs:55, fetch.rs:115, build.rs:655, build.rs:2905 | S | diff to root |
| 3 | Trust-store "not ported" row and the startup error reword ("blaze: not supported") | STEP | startup_options.cc (no Java line: Blaze-only check) | blaze_client/src/startup_options.rs:1159-1180 | S | its turn in the queue |
| 4 | se-a: info's catch-all split per SkyframeExecutorCreationError variant; shared failure-detail function with query; query.rs doc :104-115 | MISSING | InfoCommand.java (creation catch), BlazeCommandDispatcher.java:636 path | blaze_runtime/src/commands/info.rs, commands/query.rs:104-115 | S | se-c2 |
| 5 | se-b: sync interrupt as its own variant (SyncInterrupted), per-catcher messages, mod's "mod command interrupted: null" | MISSING | AbstractQueueVisitor.java:530/:589, AbstractParallelEvaluator.java:942, AbstractInMemoryMemoizingEvaluator.java:324 | blaze_sky_top incremental.rs:1708, :2085 (hunk); blaze_runtime catchers | M | sky_top hunk via Analysis 2 |
| 6 | se-d: http_max_parallel_downloads read in CommandEnvironment.<init>, not in setup | MISSING | CommandEnvironment.java (<init>), BazelRepositoryModule.java (downloads) | blaze_runtime/src/bazel_repo/setup.rs:300-306 | S | se-a |
| 7 | In-process mode does not prepare the server environment (daemon and batch do): one port of the environment preparation for all three modes; server-side getenv and child-env readers see the prepared set in name order | MISSING | blaze.cc:1328-1402 PrepareEnvironmentForJvm | blaze_client/src/blaze.rs:1729-1731, :2101-2103 (daemon :2087, batch :1653) | M | plan to root first |
| 8 | Timestamp granularity wait at the end of every command | MISSING | BlazeCommandDispatcher.java:899, CommandEnvironment.java:919 | blaze_runtime/src/dispatcher.rs:1072 (skipped as "incremental"); command_environment.rs:239-246 has the monitor | M | none |
| 9 | Batch `run`: NUL check in the argument list and the parent/child errno texts, moved onto JavaProcessBuilder (review 59 F10/F15: the stale PORT note at runtime.rs ~:1711 goes with it) | MISSING | BlazeRuntime.java:1161, :1178 | blaze_runtime/src/runtime.rs:1702, :1711 | M | spawn plan to root; patch owner's blaze_shell NUL fn |
| 10 | info: hasSyncedPackageLoading gate | MISSING | InfoCommand.java:185, :281 | blaze_runtime/src/commands/info.rs:122 | S | none |
| 11 | Lockfile afterCommand check | MISSING | BazelLockFileModule.java:66 | blaze_bzlmod/src/skyframe/lock_file.rs | S | maybe a sky_top hunk (Analysis 2) |
| 12 | Lockfile writes on a separate executor (concurrent write path and its error handling) | MISSING | BazelLockFileModule.java:~160-222 | blaze_bzlmod/src/skyframe/lock_file.rs:122 | M | none |
| 13 | worker_metrics info item: formatting when metrics are present (the comment's premise that they are always empty is stale) | MISSING | WorkerMetricsInfoItem.java:44-90 | blaze_runtime/src/commands/info/items.rs:1340-1358 | S | probe proposal to root |
| 14 | TRACK_SOURCE_DIRECTORIES: client hands the value to the server ("0" false, "1" true, else default); server fixes it once per process | MISSING | TrackSourceDirectoriesFlag.java:29-30 | blaze_client/src/startup_options.rs:1171-1182; blaze_sky_exec recursive_filesystem_traversal_function.rs:56 | M | exec-6 (blaze_sky_exec hunk) |
| 15 | Last crashing throwable kept for tests (getAndResetLastCrashingThrowableIfInTest, maybePropagateLastCrashIfInTest) + 5 BugReportTest asserts | MISSING | BugReport.java:115, :138, :278-280 | blaze_runtime/src/bugreport.rs:512-513 | S | none |
| 16 | Test crash logger installed when in a test | MISSING | BlazeRuntime.java:1502-1504, :1574-1601 | blaze_runtime/src/runtime.rs (startup) | S | none |
| 17 | CrashEvent never reaches the UI: UiEventHandler.crash (inflight actions, InflightActionInfo post) | MISSING | UiEventHandler.java:883-886 | blaze_runtime/src/runtime.rs:1578 (posts), bugreport.rs:845 | M | exec-6 (ui_event_subscriber.rs hunk) |
| 18 | Build crash path (rows 31/32): processRequest body under a crash catch, crash form of stopRequest (INFO line, stop time, BuildToolLogs post); --nobuild path misses the INFO line | MISSING | BuildTool.java:1002-1015, :1159, :1190 | blaze_runtime/src/commands/build.rs:370 (run_build_with_bep), :1080 | M | none (outranks census rows) |
| 19 | Row 29 (own step after rows 31/32) | MISSING | see STATE 09:01 | blaze_runtime/src/commands/build.rs | S | row 18 |
| 20 | mp1 caller hunks: mark_phase returns Result; stop_request, stop_request_without_execution, bep, profiler test | STEP | Profiler.markPhase callers | blaze_runtime/src/commands/build.rs:1173, :1417-1428, commands/bep.rs:2806, tests/profiler_test.rs:491-510 | M | rows 18-19; patch owner runs the step |
| 21 | Clean: interrupt during the output service's clean | MISSING | CleanCommand.java:220-224 | blaze_runtime/src/commands/clean.rs:225-232 | S | remote-9's diff (my yes) |
| 22 | getBzlKeyToken state check ("may only be owned by .bzl files") | MISSING | StarlarkRuleClassFunctions.java:504, :534-545, :1515 | blaze_packages/src/starlark_defs/macro_function.rs:643, aspect.rs:1464 | S | pe1 (SymbolOwner::BzlLoad) |
| 23 | Attribute descriptor equality with aspects (AspectsList identity), oracle probe first (4 cases) | MISSING | Attribute.java:375-398, :1224 | blaze_packages/src/rule_class/aspects_list.rs | S | probe slot |
| 24 | "fetching:" profiler task around a download | LOG | DownloadManager.java:144 | blaze_repo_rules/src/starlark/base_external_context.rs (download closure) | S | sweep's downloads mark |
| 25 | INFO attempts line after a download | LOG | StarlarkBaseExternalContext.java:1224 | blaze_repo_rules/src/starlark/base_external_context.rs:1036 | S | none |
| 26 | SEVERE "Exception while executing binary from 'run' command" | LOG | BlazeRuntime.java:1182 | blaze_runtime/src/runtime.rs:663 (census) | S | row 9 |
| 27 | Dispatcher log lines (review 59 F14 for :495): exit status INFO, module beforeCommand error "Error in %s" with cause, before-command error, package loading error, repo mapping errors, SEVERE shutdown | LOG | BlazeCommandDispatcher.java:330, :495, :636, :658, :724, :728, :863 | blaze_runtime/src/dispatcher.rs:116, bugreport.rs:876 (census) | S | none |
| 28 | Runtime log lines: cleaning up in crash, afterCommand interrupt and module failure, shutting down modules on crash, slow batch interrupt | LOG | BlazeRuntime.java:676, :762, :779, :890, :893, :1056 | runtime.rs:1558, dispatcher.rs:1154, runtime.rs:379, interrupt.rs:208 (census) | S | none |
| 29 | gRPC server log lines: cancelled-while-rejecting variants, request log string, cancel for unknown id, terminal size failure | LOG | GrpcServerImpl.java:591, :608, :668, :722, :749 | blaze_runtime/src/runtime.rs:915, blaze_server/src/grpc_server_impl.rs:848, :888 (census) | S | none |
| 30 | Option handler INFO line | LOG | BlazeOptionHandler.java:445 | blaze_runtime/src/dispatcher.rs:1685 (census) | S | none |
| 31 | Lockfile SEVERE line | LOG | BazelLockFileModule.java:221 | blaze_bzlmod/src/skyframe/lock_file.rs:122 | S | row 12 |
| 32 | Post-GC memory recorder INFO | LOG | PostGCMemoryUseRecorder.java:110 | blaze_runtime/src/bazel_modules.rs:2679 (census) | S | none |
| 33 | SequencedSkyframeExecutor INFO (and the stale "evaluator lives for one command" premise next to it) | LOG | SequencedSkyframeExecutor.java:449 | blaze_runtime/src/command_environment.rs:1116-1119 | S | none |
| 34 | Census rows split to the patch owner, not yet in: "Failed to crash in handleCrash", CrashFailureDetails WARNING, SystemSuspensionModule INFO, BzlLoadFunction INFO | LOG | BugReport.java:345, CrashFailureDetails.java:77, SystemSuspensionModule.java:58, BzlLoadFunction.java:1550 | bugreport.rs:519, :750, bazel_modules.rs:417, blaze_packages/src/starlark_defs/provider.rs:541 | S | patch owner (I review) |
| 35 | rlc site 2: bug report arguments | LOG | BugReport.java:307-308 | blaze_runtime/src/bugreport.rs:578-581 | S | none |
| 36 | rlc sites 3-4: closeSilently of command.log; Type's remote log calls; plus the command_environment PORT line | LOG | BlazeCommandDispatcher.java:996, Type.java:760, :838 | blaze_runtime/src/dispatcher.rs:383, blaze_packages type_.rs:1057, command_environment.rs:1353 | S | none |
| 37 | set_product_name | LOG | BugReport.java:99-104 | blaze_runtime/src/bugreport.rs | S | none |
| 38 | cph: PanicRecord stack trace through java_throwable (the recorded panic stands for the stack trace) | TEXT | CrashFailureDetails / BugReport crash text | blaze_runtime/src/bugreport.rs:274 | M | diff to root |
| 39 | RcoptionsTest (7 tests) | TEST | RcoptionsTest | blaze_runtime tests | M | none |
| 40 | BlazeServiceTest case | TEST | runtime.rs test "needs BlazeService" | blaze_runtime/src/runtime.rs:1839 | S | BlazeService step |
| 41 | SequencedSkyframeExecutorTest: 21 ignored (mock action graph x16, LoadedPackageProvider, getConfiguredTargetAndDataForTesting, extraSkyFunctions, setActive/decideKeepIncrementalState x2) | TEST | SequencedSkyframeExecutorTest | blaze_runtime/tests/sequenced_skyframe_executor_test.rs:479-606 | L | sky_top test harness |
| 42 | ProfilerTest worker metrics case | TEST | needs mockable WorkerProcessMetricsCollector | blaze_runtime/tests/profiler_test.rs:301 | S | wpm (staged earlier) |
| 43 | RepositoryDefinitionFunctionTest: invalidatePackages(false) keeps the executor | TEST | BuildViewTestCase.java:603 | blaze_repo_rules/tests/repo_definition_function_test.rs:74 | M | sky_top test harness |
| 44 | ModuleFileFunctionTest: Skyframe restarts | TEST | SkyFunctionEnvironment restart | blaze_bzlmod/tests/module_file_function_test.rs:287 | M | engine owner (blaze_skyframe) |
| 45 | client/server lock test not stable under load | TEST | (blaze_only_) | blaze/tests/client_server_lock_test.rs:345 | S | none |
| 46 | LocalInstrumentationOutputTest fixture onto an in-memory file system (survey row 9) | TEST | LocalInstrumentationOutputTest | blaze_runtime tests | S | none |
| 47 | UnixGlob ported twice (blaze_packages and blaze_sky_loading) | DEDUP | UnixGlob.java | blaze_packages/src/build/unix_glob.rs:133, :143 vs blaze_sky_loading unix_glob.rs | M | config's glob-cache step; signature changes via root |
| 48 | Stale skip: BazelDiffAwarenessModule skipped as "incremental", workspace_init is ported | DEVIATION | BazelDiffAwarenessModule | blaze_runtime/src/bazel_modules.rs:494 | S | comment step |
| 49 | Stale "not ported": RemoteModule (its unported_options list is empty) | DEVIATION | RemoteModule | blaze_runtime/src/bazel_modules.rs:525 | S | comment step |
| 50 | Stale skip: critical path computer (ported in blaze_bep, used by build.rs) | DEVIATION | CriticalPathComputer | blaze_runtime/src/bazel_modules.rs:1976 | S | comment step |
| 51 | ServerBuilder doc contradicts the comment after it | DEVIATION | ServerBuilder | blaze_runtime/src/module.rs:322-324 | S | comment step |
| 52 | Survey table 1 stale rows 7, 10, 13, 15, 16 (reword or port per row) | DEVIATION | ~/.cache/blaze/work/sweep-2/survey-others/server-5.md | blaze_runtime (per row) | M | rows 1-5 first |
| 53 | Survey table 1 cite rewords: rows 1, 2, 11, 12, 14, 17-19 (rows 1-2 cite docs/not-ported.md:96 first cell) | DEVIATION | same file | blaze_runtime (per row) | S | comment step |
| 54 | Survey table 2 stale rows 2-7: proxy_authentication_test.rs:725, eval_thread_context.rs:9-12 (wrong reason "native not available to extensions"; check what is built on it), single_extension_eval_function.rs:103, blaze_bzlmod skyframe/mod.rs:40, config.rs:306-307, java_to_string.rs:9-10 | DEVIATION | ~/.cache/blaze/work/sweep-2/survey-others/server-5-b.md | as listed | M | comment steps per crate |
| 55 | F4 (review 59, S1, blocking): in-process server environment, the port (plan sent 19:12) | MISSING | blaze.cc:1328-1402, blaze_util_posix.cc:279-300, blaze_util.cc:264-290 | blaze_client/src/blaze.rs:1729-1731, :2101-2103, :~1104 | M | root's yes on the plan; P-env probe |
| 56 | F3 (review 59, S2, blocking): docs/not-ported.md row for the trust store and key store refusals (row text sent 19:14) | DEVIATION | startup_options.cc (host JVM args) | blaze_client/src/startup_options.rs:1178-1201 | S | root adds the row |
| 57 | F3 (ii): accept -DBAZEL_TRACK_SOURCE_DIRECTORIES (replaces the refusal; same item as row 14) | MISSING | TrackSourceDirectoriesFlag.java:26-33 | blaze/src/main.rs, blaze_client/src/startup_options.rs; blaze_sky_exec recursive_filesystem_traversal_function.rs:38-58 | M | exec-6 hunk; carrier or blaze -> blaze_sky_exec dependency (root) |
| 58 | F9 (review 59, S3): docs/not-ported.md row for the dead exclusive-test warning (row text sent 19:14) | DEVIATION | BuildTool.java:522-539, TestActionContext.java:96, :107 | blaze_runtime/src/commands/build.rs:1667 | S | root adds the row |
| 59 | F13 (review 59, S4): narrow the "Socket closed" acceptance to the record's text | TEST | P1 record 2364ede3 | blaze/tests/repo_contents_cache_regular_file_test.rs:160-168 | S | next step on that file |
| 60 | mos: build.rs Interrupted arm at the four prepare/finalize sites (diff sent 19:18) | STEP | ExecutionTool.java:261-265, :534-539, :584; BuildTool.java:943 | blaze_runtime/src/commands/build.rs:2558, :3101, :3327, :3436 | S | remote-9 stages; sky_top wrapper hunk (Analysis 2) |
| 61 | ExecutorUtil.interruptibleShutdown copied in blaze_runtime; I3's step 4 ports it in blaze_util, then my copy goes | DEDUP | ExecutorUtil.interruptibleShutdown | blaze_runtime/src/bazel_modules.rs (blaze_util concurrent.rs:76 points there) | S | I3 step 4 |
| 62 | Remote execution service created (at `set_was_rewound`, before the build) and, after bia, registered on the command's bus earlier than Java's lazy getRemoteExecutionService (executorInit; without Skymeld that is after the analysis). An interruption during loading or analysis without Skymeld sets buildInterrupted in Blaze, while Java has no service yet. With no upload yet, what the flag changes is shutdown at afterCommand: Blaze runs backgroundTaskExecutor.shutdownNow() (nothing queued), combinedCache.shutdownNow() before release(), and interrupts the afterCommand thread. Java's provider (no service) only releases the cache and closes the executor, with no interrupt. The upload-error suppression has nothing to suppress. Predates bia: the old direct call did the same | DEVIATION | RemoteActionContextProvider.java:156, :189, :244-257; RemoteExecutionService.java:2112-2125 | blaze_runtime/src/commands/build_remote.rs set_was_rewound (~:1184) and register_remote_execution_service (bia); commands/build.rs:746-750 | M | a blaze_remote accessor for an existing service, or moving the creation point (remote-9); after bia |
| 63 | cquery/aquery: processRequest's maybeSetStopOnFirstFailure is not applied to the request's BuildResult (build/test/run do it in new_build_result). Today only the BEP BuildCompleteEvent reads it there, and bep.rs:2566 ORs in the option, so the BEP value is the same | MISSING | BuildTool.java:899, :1121 | blaze_runtime/src/commands/cquery.rs, aquery.rs (bia's `BuildResult::new`); build.rs:1781 new_build_result | S | bia lands |
| 64 | Two ports of lib/util/DetailedExitCode: blaze_util's (blaze_runtime re-exports it) and blaze_query_engine's private copy, whose PORT note says it moves to blaze_util once ported. Conversions between them at query.rs:483 and bia's to_query_engine_detailed_exit_code (build.rs) | DEDUP | util/DetailedExitCode.java:31 | blaze_query_engine/src/detailed_exit_code.rs:17; blaze_util/src/exit_code.rs:133; blaze_runtime commands/query.rs:483, commands/build.rs (bia) | M | plan to root; blaze_query_engine owner and its callers (sky_top, cquery) |
| 65 | ExecutionTool.<init> per-module interleaving: Java runs, for each module in module order, executorInit, then registerActionContexts, then registerSpawnStrategies, so SandboxModule's "Failed to initialize sandbox" (registerSpawnStrategies) comes before BuildSummaryStatsModule's executorInit and the critical path computer stays null: the oracle prints "INFO: Elapsed time: <t>s" alone, with no CriticalPathEvent and no "critical path" tool log value. Blaze runs executor_init_build_summary_stats before construct_execution_tool and prints ", Critical Path: 0.00s". Also check what of DynamicExecutionModule's executorInit (after both in Java) Blaze runs early | MISSING | ExecutionTool.java:170-183; Bazel.java:74-76; SandboxModule.java:145-155; BuildSummaryStatsModule.java:168; exec-6 records probe-winsb-oracle/record.txt 2b90809a line 27, probe-winsb-blaze/record.txt 8e948732 line 26 (`--experimental_use_windows_sandbox=yes`, exit 36 on both) | blaze_runtime/src/commands/build.rs construct() ~:1717-1745 | M | after F4-2 and F3; maybe a blaze_buildtool or blaze_sky_top hunk (owner's yes via root) |
| 66 | The client's restart warning "Running Bazel server needs to be killed, because the following startup options are different:" lists, on the oracle, each --host_jvm_args value twice in its "Only in new server:" line (e.g. `--host_jvm_args=-DBAZEL_TRACK_SOURCE_DIRECTORIES=0 -DBAZEL_TRACK_SOURCE_DIRECTORIES=0`; with two flags `--host_jvm_args=X --host_jvm_args=Y X Y`). Blaze's text not compared yet | TEXT | F3 probe record probe-track/oracle-record.txt 1b0bef69 lines 22, 42, 61, 81, 100, 119 (the same lines were 23, 43, 62, 82, 101 in the first record 97a38b63); blaze.cc KillRunningServerIfDifferentStartupOptions and its startup-option diff | blaze_client src/blaze.rs (the restart warning) | S | later; not part of F3 |
| 67 | ACTION_KEY_UNIQUIFIER: `-DACTION_KEY_UNIQUIFIER=<int>` is added to every action key; Blaze fixes 0 | CLOSED | ActionKeyComputer.java:34 | blaze_actions src/actions/action.rs:104-107 (const 0) | S | closed: u67 landed (blaze_actions action.rs:113 reads the map: parse_action_key_uniquifier(get_or("ACTION_KEY_UNIQUIFIER", …))) (review 61 G5) |
| 68 | bazel.DigestFunction: without --digest_function the property picks the digest; Blaze fixes SHA256 | MISSING | BazelFileSystemModule.java:58 | blaze_runtime src/runtime.rs:1207 (PORT line, default applies) | S | wait: after F3 lands (configure_from_jvm_flags is the feed point); other owners' hunks via root |
| 69 | EXPERIMENTAL_BEP_FILE_FLUSH_MILLIS: the BEP file transport's flush period (default 250); Blaze flushes after each event and ignores the property | MISSING | FileTransport.java:101 | blaze_bep src/buildeventstream/transports/file_transport.rs:79 (doc: replaced by a flush after each event) | M | wait: after F3 lands (configure_from_jvm_flags is the feed point); other owners' hunks via root |
| 70 | Proxy properties http./https. proxyHost, proxyPort, proxyUser, proxyPassword, http.nonProxyHosts, and jdk.http.auth.tunneling.disabledSchemes (ProxyHelper sets it if absent; the JDK reads it): the reader exists (JvmNetState's property table) but the server never fills it from its flags | MISSING | ProxyHelper.java:104, :138-190, :384 | blaze_repo_fetch src/downloader/proxy_helper.rs:3-7 and :217-272; src/downloader/jdk_http_auth.rs:58, :1501-1551 | S | wait: after F3 lands (configure_from_jvm_flags is the feed point); other owners' hunks via root |
| 71 | RULE_MEMORY_TRACKER: `=1` requests rule memory tracking; without the allocation agent Bazel reports the error "Failed to enable memory tracking, ensure that you set --host_jvm_args=-javaagent:..."; Blaze's module is skipped and ignores the property (the tracking itself needs a JVM agent: skip-row candidate, the error is not) | MISSING | AllocationTrackerModule.java:108, :100-103 | blaze_runtime src/bazel_modules.rs:2104-2115 (PORT: skipped) | S | wait: after F3 lands (configure_from_jvm_flags is the feed point); other owners' hunks via root |
| 72 | blaze.os: overrides OS detection (a test hook); Blaze fixes the build target's os.name | CLOSED | OS.java:68 | blaze_shell src/util/os.rs:83-85 (PORT line) | S | closed: sh1 landed (blaze_shell os.rs:88 reads blaze.os, then os.name, from the map) (review 61 G5) |
| 73 | user.name: J73 landed 2026-12-24 01:47 (log try-swap-test/20261224-014728-2046435): blaze_util::user_utils (get_user_name with the Holder as a OnceLock; user_name_property uncached) read by bep.rs, server_log.rs, test_policy.rs and skyframe_executor.rs. Owed: the e2e case un (BUILD_USER, the server log's name, BEP started.user from -Duser.name=probe-user; record 66591d1b), a step of its own on S5-C's e2e file | TEST | UserUtils.java:30-37; TestPolicy.java:68; BazelWorkspaceStatusModule.java:283; SimpleLogHandler.java:670; BuildStartingEvent.java:123 | blaze/tests/system_properties_test.rs (S5-C's new file; v1 hunk kept at staged/j73/j73.diff.v1) | S | after S5-C lands (root 01:28) |
| 74 | java.io.tmpdir (JVM property, -D settable): the default temporary logging directory and CommandBuilder's temp working dir; Blaze fixes /tmp. Half landed: blaze_shell command_builder.rs:92 reads the map (sh1); blaze_runtime instrumentation_output_factory.rs and command_profiler_module.rs are S5-C's (staged, held for the user) | MISSING | InstrumentationOutputFactory.java:242; CommandBuilder.java:117 | blaze_runtime src/instrumentation_output_factory.rs:35, src/command_profiler_module.rs:91; blaze_shell src/util/command_builder.rs:90 | M | blaze_runtime half: S5-C (held for the user) |
| 75 | user.home (JVM property, -D settable): `~` expansion in option paths; Blaze reads getpwuid | MISSING | OptionsUtils.java:171 | blaze_optdefs src/common/options_utils.rs:190 | S | wait: after F3 lands (configure_from_jvm_flags is the feed point); other owners' hunks via root |
| 76 | os.arch (JVM property, -D settable): CPU detection and arch-dependent module extensions; Blaze fixes the build target's value. Half landed: blaze_shell cpu.rs:77 reads the map (sh1); blaze_repo_rules (StarlarkOS.java:81, DigestWriter.java:194 raw lowercased; RegularRunnableExtension.java:206 raw) is S5-C's | MISSING | CPU.java:56; RegularRunnableExtension.java:206 | blaze_shell src/util/cpu.rs:72; blaze_repo_rules src/starlark/os.rs | S | blaze_repo_rules half: S5-C (held for the user) |
| 77 | os.name (JVM property, -D settable): repository digest marker and OS detection; Blaze fixes the build target's value. Half landed: blaze_shell os.rs:91 reads the map (sh1); blaze_repo_rules (StarlarkOS.java:69, DigestWriter.java:193 OS_NAME) is S5-C's | MISSING | DigestWriter.java:193; OS.java | blaze_repo_rules src/repository/digest_writer.rs, src/starlark/os.rs:39; blaze_shell src/util/os.rs:85 | S | blaze_repo_rules half: S5-C (held for the user) |
| 78 | Crash trace text (root 00:11 on 12-24, row 1): on --cache_computed_file_digests=-1 the oracle prints the Java throwable after the FATAL banner; Blaze prints the Rust panic line, `IllegalArgumentException: …` without the `java.lang.` prefix, and a Rust backtrace. The exit status string already matches | TEXT | BugReport.java (handleCrash, printed trace); exec-6's report ~/.cache/blaze/work/exec-6/report-2026-12-24-0011-negcache-blaze.md | blaze_runtime src/bugreport.rs | M | after sp-ab (landed); trace first |
| 79 | n3 record (root 00:11, row 2): the first command of a server prints "Computing main repo mapping:" twice (oracle once); the second command of the same server reloads 5 packages / 8 targets (oracle 0/0). Leads only: the repeated line is likely the timed progress refresh on a slow first command (14.7 s vs 2.2 s; check with timestamps, and that slowness is worth one line itself); the reload is with Analysis 2 | CLOSED | UiEventHandler/UiStateTracker.java:423; BlazeCommandDispatcher.java:701 | blaze_buildtool ui_state_tracker.rs:1812; blaze_runtime dispatcher.rs:846; ~/.cache/blaze/work/debugger-fix/probe/n3-blaze-record.txt | S | closed (root 01:28): Analysis 2 traced both differences to the probe's starting state (~/.cache/blaze/work/ea-8/reports/n3-trace-0122.md 545d2892): a lockfile present on one side only, and the status line's refresh on a slow first command; no Blaze fault |
| 80 | Panic hook record fallback (test-port's notes, root 00:42): the production hook (bugreport.rs:178) records every panic in its capped list, typed task payloads included, and find_record (bugreport.rs:204) falls back to the newest record, so a crash whose message matches no record prints another panic's location and backtrace (e.g. an include-scanning task's) | TEXT | BugReport.java (the crash's own throwable is printed) | blaze_runtime src/bugreport.rs:178, :204-211 | S | with row 78 |
| 81 | Eval factors of module extensions follow -Dos.arch (raw) and OS.getCurrent (derived): S5-C's change to RegularRunnableExtension.get_eval_factors has no test, since no test can build a RegularRunnableExtension (private fields, no constructor helper) | TEST | RegularRunnableExtension.java:203-207 | blaze_repo_rules src/bzlmod/runnable_extension.rs:382 | S | after S5-C lands (root 01:05) |
| 82 | Row 62 part A (remote-9's reading, ~/.cache/blaze/work/remote-9/answers-2026-12-24-f.md d5b5c184 §3): with Skymeld on Blaze matches; without Skymeld the build command must take the Skymeld decision before the contributions and make the contributions after the analysis. Grown (root 01:35, remote-9's ~/.cache/blaze/work/remote-9/answers-2026-12-24-g.md 587bca32 §3): Blaze creates the remote execution service earlier than Java even with Skymeld (before the main repository mapping and the target-pattern phase), and has two creation points Java lacks (setup with rewinding on, blaze_remote remote_module.rs:586; a retry after lost inputs, build_remote.rs:136) | DEVIATION | BuildTool.java:409, :520, :613 | blaze_runtime commands/build.rs (the late register call at :748 goes, remote-9's one-line hunk for my yes) | M | remote-9's part first (registration at creation), then its build.rs hunk to me |
| 83 | Marker for unconditionalExecutionPhaseFinalizations cites ExecutionTool.java:601; the method is declared at :592 | TEXT | ExecutionTool.java:592 | blaze_runtime commands/build.rs:1119 (rr2s3 re-cut: new/build.rs:1140) | S | next step that touches build.rs (root 01:28), unless test-port folds it into the re-cut |
| 84 | Possible: the ExecutionFinishedEvent post is gated only on executor_initialized; without Skymeld Java posts it only from executeBuild's finally (not with --nobuild or after a failed analysis). Not asserted: what collector.execution_phase_finish feeds is unchecked | open | ExecutionTool.java:483, :592-601; BuildTool.java:673 | blaze_runtime commands/build.rs (above the re-cut's shutdown; metrics' gate at new/build.rs:1257 is the Java one) | S | after test-port's rr2s3 re-cut lands; check consumers, then a row with Java lines to root |
| 85 | jdk-props cases owed (low priority, no slot): Integer.parseInt's message on an empty and on an out-of-range value, and whether -Dos.version replaces the value; plus, for rows 86 and 87, whether -D replaces java.home, java.runtime.name/version, java.vendor, java.vm.name/version/info/vendor, file.encoding (after the client's), sun.jnu.encoding, os.version, user.dir | STEP | JDK Integer.parseInt; os.version | scripts/server/jdk-props run (next run) | S | cases to root first |
| 86 | System properties the map may serve, not yet on it (review 61 G2): os.version (OS.java:62; Blaze: uname -r), user.dir (FileSystemUtils.java:258; Blaze: the process's working directory), sun.jnu.encoding (StringEncoding.java:149, BlazeCommandDispatcher.java:1083, CharacterEncodingInfoItem.java:40; Blaze assumes ISO-8859-1). Not fixed before a record says whether a -D flag changes each in the JVM (row 85's jdk-props cases); then a MISSING row each (map first, today's value as fallback), or a not-ported row where the JVM ignores the flag | open | OS.java:62; FileSystemUtils.java:258; StringEncoding.java:149; BlazeCommandDispatcher.java:1083 | blaze_shell os.rs:70, java_file.rs:158; blaze_vfs file_system_utils.rs:145; blaze_util string_encoding.rs; blaze_runtime dispatcher.rs:705 | M | jdk-props cases (row 85) to root first |
| 87 | JVM-own values in `bazel info` (review 61 G2): java.home (JavaHomeInfoItem.java:33), java.runtime.name/version and java.vendor (JavaRuntimeInfoItem.java:34-36), java.vm.name/version/info/vendor (JavaVirtualMachineInfoItem.java:34-37). Blaze derives them from the server javabase and its release file. If the record shows a -D flag replaces one in the JVM, it becomes a map reader (MISSING); the rest is a not-ported row, text to root | open | JavaHomeInfoItem.java:33; JavaRuntimeInfoItem.java:34-36; JavaVirtualMachineInfoItem.java:34-37 | blaze_runtime commands/info/items.rs:694-870 | S | jdk-props cases (row 85) to root first |
| 88 | file.encoding in `bazel info character-encoding`: items.rs has its own parser of the server's -Dfile.encoding= flags; it should read blaze_util's map (review 61 G6, S4 duplicate) | DEDUP | CharacterEncodingInfoItem.java:38 | blaze_runtime commands/info/items.rs:905-920 | S | a small step of its own, diff to root first (not an S5-C file) |

#### JVM system properties a user can set with --host_jvm_args (root 22:00, item 5)

Grep at the pin (2026-12-23) of `System.getProperty(`, `System.getProperties()`, `Boolean.getBoolean(`, `Integer.getInteger(`, `Long.getLong(` and `StandardSystemProperty.` under src/main/java, test-only readers left out.

| Property | Java reader | Blaze today | Row |
|---|---|---|---|
| ACTION_KEY_UNIQUIFIER | ActionKeyComputer.java:34 | map (u67), blaze_actions action.rs:113 | 67 (closed) |
| bazel.DigestFunction | BazelFileSystemModule.java:58 | fixed SHA256, blaze_runtime runtime.rs:1207 | 68 |
| EXPERIMENTAL_BEP_FILE_FLUSH_MILLIS | FileTransport.java:101 | ignored (flush per event), blaze_bep file_transport.rs:79 | 69 |
| http./https. proxyHost, proxyPort, proxyUser, proxyPassword; http.nonProxyHosts | ProxyHelper.java:104, :138-190 | reader on JvmNetState's table, never fed: blaze_repo_fetch proxy_helper.rs:3-7 | 70 |
| jdk.http.auth.tunneling.disabledSchemes | ProxyHelper.java:384 (putIfAbsent); read by the JDK | reader with the JDK's net.properties default, never fed: jdk_http_auth.rs:58 | 70 |
| RULE_MEMORY_TRACKER | AllocationTrackerModule.java:108 | module skipped, bazel_modules.rs:2104 | 71 |
| blaze.os | OS.java:68 | map (sh1), blaze_shell os.rs:88 | 72 (closed) |
| BAZEL_TRACK_SOURCE_DIRECTORIES | TrackSourceDirectoriesFlag.java:29 | F3 (fed by configure_from_jvm_flags) | F3 |
| com.google.devtools.build.lib.util.LogHandlerQuerier.class | LogHandlerQuerier.java:46 | the client always passes it (startup_options.rs:1000); the server's querier is skipped, JVM-only (server_log.rs:1239). Its value names a Java class: skip-row candidate, no MISSING row | none |
| bazel.windows_unix_root | DependencySet.java:290 | Windows paths only; Blaze is Linux-only | none |
| user.name | UserUtils.java:37; BazelWorkspaceStatusModule.java:283; SimpleLogHandler.java:670 | map (J73), blaze_util user_utils.rs; e2e case owed | 73 |
| java.io.tmpdir | InstrumentationOutputFactory.java:242; CommandBuilder.java:117 | map in blaze_shell command_builder.rs:92 (sh1); blaze_runtime fixed /tmp until S5-C | 74 |
| user.home | OptionsUtils.java:171 | getpwuid, options_utils.rs:190 | 75 |
| os.arch | CPU.java:56; RegularRunnableExtension.java:206; StarlarkOS.java:81; DigestWriter.java:194 | map in blaze_shell cpu.rs:77 (sh1); blaze_repo_rules fixed until S5-C | 76 |
| os.name | DigestWriter.java:193; OS.java:70; StarlarkOS.java:69 | map in blaze_shell os.rs:91 (sh1); blaze_repo_rules fixed until S5-C | 77 |
| os.version | OS.java:62 (OS.getVersion) | uname -r, blaze_shell os.rs:70 | 86 |
| user.dir | FileSystemUtils.java:258 | the process's working directory, blaze_vfs file_system_utils.rs:145; blaze_shell java_file.rs:158 | 86 |
| sun.jnu.encoding | StringEncoding.java:149; BlazeCommandDispatcher.java:1083; CharacterEncodingInfoItem.java:40 | ISO-8859-1 assumed: blaze_util string_encoding.rs; dispatcher.rs:705 (PORT); info items.rs:929 | 86 |
| file.encoding | CharacterEncodingInfoItem.java:38 | own parser of the server's -Dfile.encoding= flags, info items.rs:905-920 (review 61 G6) | 88 |
| java.home; java.runtime.name/version; java.vendor; java.vm.name/version/info/vendor | JavaHomeInfoItem.java:33; JavaRuntimeInfoItem.java:34-36; JavaVirtualMachineInfoItem.java:34-37 | from the server javabase and its release file, info items.rs:694-870 | 87 |
| java.vm.name | HeapOffsetHelper.java:37 | JVM heap-histogram workaround ported as 0 (memory_profiler.rs:142) | none |
| line.separator, user.dir | docgen; packages/testing only | not product code | none |

The JDK itself also reads -D properties the client or user may pass (file.encoding and sun.jnu.encoding, which the client sets; java.util.logging.config.file, ported in server_log; javax.net.ssl.*, refused, not-ported row 101). They are outside this grep.

#### Seen elsewhere (not my crates)

- blaze_sky_top (Analysis 2): DIFF_STAT_FAILED graph discard missing.
- blaze_sky_top (Analysis 2): BuildView INFO line, census put it in bep.rs:361 (BuildView.java:448 -> build_view.rs:660).
- blaze_skyframe (engine owner): ParallelEvaluator INFO lines, census put them in build.rs:3634 (ParallelEvaluator.java:556, :558 -> evaluator.rs:8125).
- blaze_buildtool (exec-6): ui_event_subscriber.rs:272-277 crash() has no caller (row 17's other half).
- blaze_sky_exec (exec-6): recursive_filesystem_traversal_function.rs:56 fixed TRACK_SOURCE_DIRECTORIES (row 14's other half).
- blaze_repo_fetch downloader/ (remote-9): jdk_http_auth.rs:29 doc.
- blaze_sky_top (Analysis 2): build_tool.rs:912 Interrupted arm skips BuildTool.java:944-953 (crash exit code, pending AbruptExitException, setCatastrophe); S1 on a race.
- blaze_sky_top (Analysis 2): execution_phase.rs:90 wrapper needs the AbruptExitOrInterrupted return for mos.
- Review 59 F17 (noted only): the COMMAND_DOWNLOADS slot keyed by output base is a marked Blaze-only carrier (blaze_repo_rules setup.rs); F5 closed by se-c2 (landed 19:17).

#### Counts

76 rows (row 1, se-c2, landed and was removed; rows 55-61 added after review 59; rows 62-64 added 2026-12-23 20:07 with bia; row 65 added 21:40 from exec-6's Windows-sandbox probe; row 66 added 21:57 from the F3 probe; rows 67-77 added 22:07 from root's system-property grep, item 5).

Per kind: MISSING 31, LOG 14, DEVIATION 11, TEST 11, STEP 5, TEXT 5, DEDUP 4, open 3.

Per size: S 57, M 26, L 1.

## config

Crates: blaze_build_config, blaze_sky_loading, blaze_config.

Source: `~/.cache/blaze/work/config-cluster/REMAINING.md`, sha256 `2a05eb5019eeb554c6b196a100b52cf5a91ad28e53f2e9711ed7c51c57ba0077`.

### REMAINING: config cluster (blaze_build_config, blaze_sky_loading, blaze_config)

Owner: config-cluster [b3ebda]. Read from the tree at main a3ee185b plus the landings since (slc, gte, dtl, gpc, r1819, ugd, rnd, r23, r16, r17, r10, r15; 22:58). Counts below are open rows only; landed rows are in the last section.
Sources swept: every `#[ignore` (20), every `PORT:` line that is not `PORT: skipped` (313), the `PORT: skipped` reasons by tag (dead-at-pin 105, rust-idiom 71, serialization 12, platform 4, Windows 1, jvm 1; read as groups, not line by line), `unported!`/`unimplemented!`/`todo!` (0 each), survey config.md 8e52c336, and my queue. Lines and rulings I still stand behind are not listed.

| # | Item | Kind | Java cite / test | Blaze file:line | Size | Waits on |
|---|---|---|---|---|---|---|
| 5 | FileSystemUtils.checkBaseName copied because blaze_vfs keeps its own private | DEDUP | vfs/FileSystemUtils.java:60 | blaze_build_config src/fragments/cpp_configuration.rs:172 | S | blaze_vfs owner (make its copy pub) |
| 6 | Pattern.quote copied (JDK) next to blaze_util's java_regex quote | DEDUP | JDK java.util.regex.Pattern.quote (no pin line) | blaze_build_config src/fragments/platform_configuration.rs:140 | S | blaze_util owner (sweep: expose java_regex quote) |
| 8 | RepositoryDirectoryValue.VENDOR_DIRECTORY declared in two crates | DEDUP | rules/repository/RepositoryDirectoryValue.java:48 | blaze_sky_loading src/precomputed.rs:15; blaze_bzlmod skyframe/precomputed | S | blaze_bzlmod owner |
| 11 | Fragment names kept by hand instead of read from the rule class provider's fragment map; field note "filled once the fragments are ported" is stale | DEDUP | analysis/ConfiguredRuleClassProvider.java:825, :843 | blaze_sky_loading src/skyframe_executor.rs:145, :343 | S | Analysis 2 (sky_top passes the provider's fragment map in) |
| 12 | Value hashCodes of Depset, StructImpl, StarlarkInfoWithSchema, StarlarkProvider, SelectorList, StarlarkFunction in a printed Starlark transition (identity hash today); "rule, aspect and attribute objects" unchecked | MISSING | collect/nestedset/Depset.java:554, packages/StructImpl.java:122, packages/StarlarkInfoWithSchema.java:229, packages/StarlarkProvider.java:506, packages/SelectorList.java:228, net/starlark/java/eval/StarlarkFunction.java:257 | blaze_config src/transitions.rs:553 | M | nothing (plan and oracle probe first) |
| 13 | Aspect deps of a rule's attributes not preloaded by transitive traversal | MISSING | skyframe/TransitiveBaseTraversalFunction.java:118, :150; skyframe/TransitiveTraversalFunction.java:125 | blaze_sky_loading src/transitive_target.rs:321-325 | M | server-5 (Attribute.getAspects, AspectDefinition.satisfies, forEachLabelDepFromAllAttributesOfAspect in blaze_packages) |
| 14 | NonFinalizerPackagePiecesValue equality (record components; MacroInstance.equals) so PACKAGE_PIECES prunes as Java | MISSING | skyframe/NonFinalizerPackagePiecesValue.java:45; packages/MacroInstance.java:107 | blaze_sky_loading src/package_pieces.rs:254 | M | server-5 (MacroInstance.equals in blaze_packages) |
| 18 | BazelRuleClassProviderTest consistency tests (10) | TEST | core_consistency, generic_consistency, config_consistency, proto_consistency, cpp_consistency, java_consistency, python_consistency, android_consistency, objc_consistency, toolchain_consistency | blaze_build_config tests/bazel_rule_class_provider_test.rs:21-84 | M | server-5 (rule sets as objects with requires(), blaze_packages native_rules/rule_class_provider.rs:330) |
| 19 | TransitiveTraversalFunctionTest.noRepeatedLabelVisitationForTransitiveTraversalFunction | TEST | no_repeated_label_visitation_for_transitive_traversal_function | blaze_sky_loading src/tests/transitive_traversal_function_test.rs:98 | S | engine owner (restartable mode, restart plan stage 5) |
| 20 | PrepareDepsOfPatternsFunctionTest uses filegroups where Java uses genrules (harness has no @bazel_tools) | TEST | PrepareDepsOfPatternsFunctionTest (createFooAndFoo2) | blaze_sky_loading src/tests/prepare_deps_of_patterns_function_test.rs:55 | S | nothing (harness gets @bazel_tools) |
| 21 | PackageLoadingTest's invalidatePackages builds a new evaluator instead of invalidating a kept one | TEST | PackageLoadingTest (invalidatePackages) | blaze_sky_loading src/tests/package_loading_test.rs:232, :479 | M | nothing (crate harness needs file invalidation on a kept evaluator) |
| 22 | Review T1 (59): blaze_only_test_rule_without_tools_repository_fails pins the port's "NullPointerException: toolsRepository is null"; Java concatenates the null into "null//tools/test:test_wrapper" and fails in labelCache.get (a Caffeine cache over the checked Label::parseCanonical, so a CompletionException around a LabelSyntaxException, not the IllegalArgumentException the test comment names) | DEVIATION | analysis/starlark/StarlarkRuleClassFunctions.java:154-155, :259, :296 | blaze_sky_loading src/tests/bzl_load_function_test.rs:223-246; blaze_packages src/starlark_defs/rule_class_functions.rs:504, src/native_rules/rule_class_provider.rs:168-180 | S | server-5 (get_test_base_rule reads the tools repository as Java, null included) |
| 24 | getDirtyValues waits for its scoped threads with its own join (std::thread::scope), not interruptibly; Java's interruptibleShutdown at :726 throws InterruptedException when interrupted. The :517 comment is about this site (getDirtyValues), not :286 | DEDUP | skyframe/FilesystemValueChecker.java:665, :726 (ExecutorUtil.interruptibleShutdown) | blaze_sky_loading src/filesystem_value_checker.rs:517, :604 | S | I3 row 5 (blaze_util interruptibleShutdown) |
| 25 | processEntries visits the leaves one after the other, so there is no pool and no wait; Java's interruptibleShutdown at :208 throws InterruptedException after the leaves when interrupted | MISSING | skyframe/FileSystemValueCheckerInferringAncestors.java:191, :208 | blaze_sky_loading src/filesystem_value_checker_inferring_ancestors.rs:5-8, :190 (marker cites :186) | S | I3 row 5 (blaze_util interruptibleShutdown) |
| 26 | Java markers whose cited line is not the line that declares the name (scripts/java-marker-check BAD): over the three crates java-marker-fix's dry run gives OK 2160, FIX 461, INSIDE 162, SEVERAL 311, NONE 22, NOFILE 7 (record ~/.cache/blaze/work/config-cluster/remaining/marker-fix-dry.txt). Most are not wrong cites of the method: by root's count over all crates, of the one-candidate BADs about 29% cite an annotation line one to three lines above the name line, about half cite a line inside or below the declaration (INSIDE, or drift), the rest more than three lines above (drift). FIX rows become the name line through scripts/java-marker-fix on copies, one try-swap step per crate at a quiet point root calls; INSIDE, SEVERAL and NONE stay for the owner's hand, fixed when a diff touches the function | DEVIATION | (markers) | blaze_sky_loading (most), blaze_build_config, blaze_config | M | root (a quiet point per crate; the tool accepted) |
| 27 | PACKAGE module note has no statement about restarts and compute state (r17 removed the old one, half wrong: compute returns Ok(None) for missing deps (:1361, :1437), defers GLOBS (:866-872), and blaze_skyframe has a restartable mode (environment.rs:158, :197)); write the right one after reading which engine PACKAGE runs under | TEXT | skyframe/PackageFunction.java:355 (State) | blaze_sky_loading src/package_function.rs:7 | S | nothing (read the evaluator first) |
| 28 | IOException::from_io folds every OS error that is not a DetailedIOException into the plain kind, so the Java subclass a file system error carries (FileNotFoundException, FileAccessException, ...) is lost and a Throwable.toString of it cannot name it; the message is std::io::Error's Display, not checked against Java's text (from Analysis 2 row 49 table, row 25) | DEVIATION | vfs errors thrown by the native file system (UnixFileSystem / NativePosixFiles errno exceptions); io/InconsistentFilesystemException.java:22 et al. for the kinds already kept | blaze_sky_loading src/io.rs:61 (12 callers in src) | M | nothing (map the errno classes from the Java first) |
| 29 | ProjectFunctionException keeps only the message; Java's holds its cause, one of TypecheckFailureException, ActiveDirectoriesException, BadProjectFileException, LabelSyntaxException, BzlLoadFailedException, so the error's class cannot be printed (from Analysis 2 row 49 table, row 36) | DEVIATION | skyframe/ProjectFunction.java:486-509 (constructors super(cause, PERSISTENT)); :467, :473, :479 the three nested classes | blaze_sky_loading src/project_function.rs:415 | S | nothing |

#### Seen elsewhere

| # | Crate | Item | Kind | Java cite | Blaze file:line | Size | Waits on |
|---|---|---|---|---|---|---|---|
| E1 | blaze_sky_top | Drop the DEFAULT_THREAD_COUNT copy and re-export blaze_sky_loading's default_thread_count; the `pub const DEFAULT_THREAD_COUNT = 200` kept for blaze_runtime and blaze_cquery callers ignores TestType | DEDUP | skyframe/SkyframeExecutor.java:381-385 | blaze_sky_top src/skyframe_executor.rs:84-97 | S | nothing (dtl landed) |
| E2 | blaze_vfs | checkBaseName private, so blaze_build_config copies it (row 5) | DEDUP | vfs/FileSystemUtils.java:60 | blaze_vfs (private copy) | S | nothing |
| E3 | blaze_util | java_regex quote is pub(crate), so blaze_build_config copies Pattern.quote (row 6) | DEDUP | JDK Pattern.quote | blaze_util src/java_regex/engine/mod.rs:224 | S | nothing |
| E4 | blaze_optdefs | A second port of ShellUtils.tokenize and TokenizationException (its PORT says blaze_shell does not port it yet; blaze_shell does, src/shell_utils.rs:100). Edge: blaze_optdefs already depends on blaze_shell (Cargo.toml:14, a normal dependency; auto_cpu_converter.rs uses it), so blaze_shell's copy stays and blaze_optdefs' callers (RunUnderConverter, the Java fragment's tokenizer in blaze_build_config) move to it | DEDUP | shell/ShellUtils.java:74, :90 | blaze_optdefs src/fragment/shell_utils.rs:1-60 | S | sweep (blaze_optdefs) |
| E5 | blaze_sky_exec | getDirtyActionValues' interruptibleShutdown (FilesystemValueChecker.java:286) is ported in blaze_sky_exec output_checker.rs (module note :7-8: a scoped pool, not interruptible), not in blaze_sky_loading; its own wait moves to blaze_util's once I3's row 5 lands | DEDUP | skyframe/FilesystemValueChecker.java:234, :286 | blaze_sky_exec src/output_checker.rs:7-8, :148 | S | I3 row 5 |

#### Counts (rows 1-26, my crates)

| Kind | Count |
|---|---|
| STEP | 0 |
| DEDUP | 5 |
| MISSING | 4 |
| LOG | 0 |
| DEVIATION | 4 |
| TEST | 4 |
| TEXT | 1 |
| **total** | **18** |

| Size | Count |
|---|---|
| S | 11 |
| M | 7 |
| L | 0 |

Seen elsewhere: 5 (DEDUP 5; S 5).

#### Landed (rows kept here so the numbers above stay stable; not counted)

| # | Item | Landed |
|---|---|---|
| 1 | GLOBS/GLOB regex pattern caches (gpc) | LANDED (gpc, log 20261223-192024-2888323) |
| 2 | Row 18: reword ParsedFlagsValue.Key note to cite the remote-analysis-caching row | LANDED (r1819, log 20261223-203348-1595372) |
| 3 | Row 19: JavaHelper.tokenizeJavaOptions ported twice; blaze_rules calls this crate's copy | LANDED (r1819, log 20261223-203348-1595372) |
| 4 | Second port of UnixGlob's matching (matches, matchesPattern, canMatchChild, matchesPrefix, MatchMode, makePatternFromWildcard); callers move to blaze_packages' | LANDED (ugd, log 20261223-204545-3047538; root deleted the old file) |
| 7 | ShellUtils.shellEscape copied because blaze_shell is not a dependency | LANDED (r23, log 20261223-213937-648804) |
| 9 | Test-side copy of java.util.Random | LANDED (rnd, log 20261223-205355-3422203) |
| 10 | Hand-kept list of option-value Java class names; enum entries could come from JavaEnum::java_class_name() | LANDED (r10, log 20261223-224655-3077883) |
| 15 | ParsingFailedEvent not posted when a pattern fails to parse (env.listener().post exists now) | LANDED (r15, held 20261223-225701-3282029, step 20261223-225752-3288949; prepare_deps copy of ParsingFailedEvent removed) |
| 16 | RegularFileStateValueWithMetadata prints its metadata's Debug form, not toString; debug_print works round it for FileStateValue and discards the result for FileValue (dead call) | LANDED (r16, log 20261223-220730-2178545) |
| 17 | PACKAGE module note says package pieces, progress receiver, metrics and the cpu-bound semaphore are not ported; all four are now | LANDED (r17, log 20261223-223728-2883233; second sentence removed, see row 27) |
| 23 | JavaHelper.detokenizeJavaOptions ported twice (the fragment's returns the list, blaze_rules' the NestedSet over it) | LANDED (r23, log 20261223-213937-648804) |

## Analysis 2 (ea-8)

Crates: blaze_analysis, blaze_sky_analysis, blaze_sky_top.

Source: `~/.cache/blaze/work/ea-8/REMAINING.md`, sha256 `ecc77bf71be1ee80c28a33c25de39cdf275500f601ec012080d66c288b9fb475`.

### REMAINING: ea-8 / Analysis 2 (blaze_analysis, blaze_sky_analysis, blaze_sky_top)

Written 2026-12-23 19:21 (date read 19:21:32) by reading only. No Cargo and no test runs.
Tree: the working tree on main a3ee185b plus uncommitted work, read 19:12-19:21. Java paths are
relative to src/main/java/com/google/devtools/build/lib/ unless marked `test:`. Blaze paths are
relative to crates/.

How the list was made:
- All 151 `PORT: skipped` lines, the 23 survey rows (sweep-2/survey-others/analysis-2.md c62d0892),
  all 12 `#[ignore]` tests and the module-level "not ported" notes were read one by one.
- `scripts/coverage/java-map build --out ~/.cache/blaze/work/ea-8/remaining/cov`, run on this tree,
  gave: no unmarked methods in PORTED files of the three crates; 5 ignored-owed test methods; no
  unmatched test methods.
- `scripts/logger-census run --out ~/.cache/blaze/work/ea-8/remaining/logger.tsv`, run on this
  tree, gave 13 calls not ported in these crates. Three of them are remote analysis caching
  (SkyframeExecutor.java:619/:628/:632, invalidateWithExternalService) and are not listed. One
  is the engine's (see "Seen elsewhere").
- Profiler scopes: each `profile("...")` text in the Java files mapped to these crates was
  grepped across crates/ (list in ~/.cache/blaze/work/ea-8/remaining/prof-java.txt). Scopes in
  remote analysis caching code (skycache.*, initializeInvalidationLookupDeps,
  serializeAndUploadFrontier) are not listed.
- Not listed: skip lines I still stand behind (serialization, remote analysis caching,
  interning, static-class constructors, Rust idioms, dead-at-pin with a bare-name grep, JVM only)
  and the ignores that cite root's rulings.

| # | Item | Kind | Java cite | Blaze file:line | Size | Waits on |
|---|---|---|---|---|---|---|
| 2 | rwst-b: skip-line rewords for numSourceFilesCheckedBecauseOfMissingDiffs; delete the stale getUpdatedSkyFunctionsSemaphore line | STEP | skyframe/SkyframeExecutor.java:506, :3779, :4143; :3022 | blaze_sky_top/src/incremental.rs:1941; blaze_sky_top/src/skyframe_executor.rs:214 | S | root's "gpc landed" (config's gpc step) |
| 3 | Remove the `DEFAULT_THREAD_COUNT = 200` const after the last callers switch | STEP | skyframe/SkyframeExecutor.java:381 | blaze_sky_top/src/skyframe_executor.rs (const next to `default_thread_count`) | S | server-5 (9 uses), query-6 (2), config (its test) switching to `default_thread_count()` |
| 4 | BugReport.logUnexpected for a missing aspect value (survey row 21) | LOG | skyframe/AspectFunction.java:357 | blaze_sky_analysis/src/aspect_function.rs:332 | S | nothing (blaze_util bug_report.rs:90 `log_unexpected` exists) |
| 5 | BugReport.logUnexpected for a null BzlLoadValue without an exception (survey row 22) | LOG | skyframe/AspectFunction.java:765 | blaze_sky_analysis/src/aspect_function.rs:1211 | S | nothing (same step as #4) |
| 6 | (R1 of review 59, BLOCKING) Path resolver factory over the output service (shouldCreate/createPathResolverForArtifactValues) and its hookup; skip reasons at :207/:212 are stale | MISSING | skyframe/SkyframeExecutor.java:657-667; CompletionFunction.java:238-240; SkyframeExecutor.java:909, :917 | blaze_sky_top/src/skyframe_executor.rs:207, :212 | S (my part; 4 pieces in all) | gpc and rwst-b first; remote-9's RemoteOutputService.createPathResolverForArtifactValues API (relayed by root); sweep's CompletionContext resolver; server-5's bep.rs pass-through |
| 7 | informImportantOutputHandler: the profiled, logged call after the coverage report action is built (survey row 16 / old row 26) | MISSING | bazel/coverage/CoverageReportActionBuilder.java:146, :154-173; ImportantOutputHandler.java:107 | blaze_analysis/src/bazel/coverage/coverage_report_action_builder.rs:205 | S | exec-6's `process_test_outputs` trait method and fake-context test (their blaze_analysis file comes to me via root) |
| 8 | collectTests guard: test targets not collected when output groups include files_to_compile or compilation_prerequisites (non-merged path) | MISSING | analysis/BuildView.java:681, :877-887 | blaze_sky_top/src/build_view.rs:740 (createResult) | S | oracle case first (`test --noexperimental_merged_skyframe_analysis_execution --output_groups=...`); the blaze_runtime part goes to server-5 via root |
| 11 | Transition equals/hashCode skipped because "nothing compares transitions". StarlarkTransitionCache is ported and Java keys it on `transition.equals` | MISSING | analysis/config/StarlarkTransitionCache.java:143, :192-222; analysis/starlark/StarlarkAttributeTransitionProvider.java (hashCode, FunctionSplitTransition.equals/hashCode) | blaze_analysis/src/config/transitions.rs:986-987; blaze_analysis/src/config/starlark_transition.rs:639 (the cache) | S | nothing (compare the Rust cache key with Java's Key.equals; port equals/hashCode or reword the skip line) |
| 12 | Comment says HashMap order is never observable; it is, in getTreeArtifactsConflictingWithFiles (root's row 33; the port lists declaration order, ruled not ported) | DEVIATION | analysis/CachingAnalysisEnvironment.java:80, :159-186, :197-199; StarlarkProviderValidationUtil.java:28-31 | blaze_analysis/src/rule/analysis_environment.rs:43 | S | nothing (comment step; root asked to fold it into my next step on that file) |
| 13 | SkyframeErrorProcessor bug reports and logs skipped as "logging only". In tests BugReport rethrows (TestType.isInTest), so the skips also change test behaviour | LOG | skyframe/SkyframeErrorProcessor.java: assertValidAnalysisException, assertValidAnalysisOrExecutionException, logUnexpectedExceptionOrigin, logUnexpectedException, the BugReport.sendBugReport/logUnexpected calls (4 in the file), :653 sendBugReportAndCreateUnknownExecutionDetailedExitCode | blaze_sky_top/src/skyframe_error_processor.rs:120, :572, :643, :819, :1162, :1702 | M | nothing (blaze_util log_unexpected exists; one with an exception may be needed) |
| 14 | Logger: BuildView.createResult WARNING | LOG | analysis/BuildView.java:732 | blaze_sky_top/src/build_view.rs:740 | S | nothing |
| 15 | Logger: DependencyResolver.computeDependencies WARNINGs | LOG | skyframe/DependencyResolver.java:738, :742 | blaze_sky_analysis/src/dependency_resolver.rs:919 | S | nothing |
| 16 | Logger: HighWaterMarkLimiter.handle INFO | LOG | skyframe/HighWaterMarkLimiter.java:91 | blaze_sky_top/src/high_water_mark_limiter.rs:96 | S | nothing |
| 17 | Logger: SkyframeBuildView.shouldDiscardAnalysisCache INFOs | LOG | skyframe/SkyframeBuildView.java:313, :340 | blaze_sky_top/src/incremental.rs:2327 | S | nothing |
| 18 | Logger: SkyframeErrorProcessor.getDetailedExitCodeKeepGoing WARNING | LOG | skyframe/SkyframeErrorProcessor.java:953 | blaze_sky_top/src/skyframe_error_processor.rs:575 | S | proposed to join row 49 (needs the cause's toString; 13c 01:07) |
| 19 | Logger: SkyframeExecutor.handleAnalysisInvalidatingChange INFO | LOG | skyframe/SkyframeExecutor.java:1219 | blaze_sky_top/src/incremental.rs:743 | S | nothing |
| 20 | Logger: SkyframeExecutor.sync INFO | LOG | skyframe/SkyframeExecutor.java:3013 | blaze_sky_top/src/incremental.rs:1499 | S | nothing |
| 23 | Profiler scopes in Skyfocus: "Skyfocus derive active directories", "SkyframeFocuser", focus.mark, focus.sweep (old queue item "SkyframeFocuser spans"; also the PORT note for shrinkNodeMap) | LOG | skyframe/SkyfocusExecutor.java:96, :269; skyframe/SkyframeFocuser.java:328, :349, :435 | blaze_sky_top/src/skyfocus.rs:333-335 | S | nothing |
| 24 | Profiler scopes in processRequest: postBuildCallback.process, BuildTool.dumpSkyframeMemory | LOG | buildtool/BuildTool.java:912, :923 | blaze_sky_top/src/build_tool.rs:860-872 | S | nothing (postBuildCallback is cquery's/aquery's post processor; check where Blaze runs it) |
| 25 | ignored: testErrorBelowCycle needs injectGraphListenerForTesting in the harness | TEST | test: analysis/BuildViewTest.java:661 testErrorBelowCycle | blaze_sky_top/src/tests/build_view_test.rs:1701 | M | engine owner (injectGraphTransformerForTesting / DeterministicHelper in blaze_skyframe) |
| 26 | ignored: testSubruleAttrs_cannotHaveNativeTransitions needs a native test transition bound in the .bzl environment | TEST | test: analysis/starlark/StarlarkSubruleTest.java:789 | blaze_sky_top/src/tests/starlark_subrule_test.rs:1108 | S | nothing (harness: BazelEvaluationTestCase.update) |
| 27 | ignored: testDependencyGraph body needs ActionsTestUtil.predecessorClosureOf | TEST | test: rules/filegroup/FilegroupConfiguredTargetTest.java:50 | blaze_sky_top/src/tests/filegroup_configured_target_test.rs:48 | S | nothing |
| 28 | ignored: testFocus_removeActionCacheEntries needs ActionsTestUtil.NullAction and BasicActionLookupValue graph values | TEST | test: skyframe/SkyframeFocuserTest.java:215 | blaze_sky_top/src/skyfocus.rs:1240 | S | owner of blaze_actions test utilities (NullAction) |
| 29 | ignored: notReportedAssertion passes only with TEST_TMPDIR set at process start | TEST | test: skyframe/CyclesReporterTest.java:49 | blaze_sky_top/src/cycles_reporter.rs:773 | S | root's TEST_TMPDIR rollout to blaze_sky_top (test-tmpdir-crates) |
| 30 | StarlarkDefinedAspectsTest.WithKeepGoing: Java reruns all 182 tests with --keep_going and keepGoing() true. Blaze runs each test once (keepGoing() false). No not-ported row | TEST | test: starlark/StarlarkDefinedAspectsTest.java:10355-10366 | blaze_sky_top/src/tests/starlark_defined_aspects_test_{1,2,3}.rs (note at _3.rs:11-15) | M | nothing (a keep_going parameter in the three files' fixture, then run every test twice) |
| 32 | Own LCG Random and shuffle in a test instead of blaze_util::java_random (root's low item) | DEDUP | java.util.Random; test: skyframe/TransitiveDependencyStateTest.java (shuffle) | blaze_sky_analysis/tests/transitive_dependency_state_test.rs:36, :79-84 | S | nothing (diff first, with a note on how the shuffles were checked unchanged) |
| 33 | TopLevelArtifactHelper.getAllArtifactsToBuild marked in two crates | DEDUP | analysis/TopLevelArtifactHelper.java (getAllArtifactsToBuild) | blaze_sky_top (marker) and blaze_sky_exec (marker) | S | blaze_sky_exec owner (check whether this is a copy or a call-site marker) |
| 34 | SkyframeExecutor methods marked both here and in other crates: 11 in blaze_sky_loading (getDiff, preparePackageLoading, syncPackageLoading, getMainRepoMapping, skyFunctions, newGlobFunction, syscallCache, setDeletedPackages, DEFAULT_THREAD_COUNT, ...), 13 in blaze_runtime (configureTargets, getActionGraph, getGeneratingAction, createWorkspaceStatusAction, ...), 4 in blaze_buildtool, 3 in blaze_sky_exec | DEDUP | skyframe/SkyframeExecutor.java, skyframe/SequencedSkyframeExecutor.java | blaze_sky_top/src/skyframe_executor.rs, blaze_sky_top/src/incremental.rs against the named crates | M | each owner; read whether each pair is a copy, a split or a call-site marker (not yet read) |
| 35 | BuildTool.processRequest / buildTargetsWithoutMergedAnalysisExecution and AnalysisPhaseRunner / BuildView / SkyframeBuildView methods marked here and in blaze_runtime commands/build.rs, blaze_cquery commands/mod.rs, blaze_buildtool (e.g. BuildTool.java:520 in four places; AnalysisPhaseRunner.runAnalysisPhase, BuildView.update, SkyframeBuildView.configureTargets in blaze_runtime) | DEDUP | buildtool/BuildTool.java:496-572, :892-999; buildtool/AnalysisPhaseRunner.java; analysis/BuildView.java; skyframe/SkyframeBuildView.java | blaze_sky_top/src/build_tool.rs:529, :857-901, :1140-1251; build_view.rs; skyframe_build_view.rs | M | server-5, query-6 owners; same reading as #34 |
| 36 | FeatureSet re-parsed from the configuration's string form, because two FeatureSet types exist (blaze_build_config and blaze_packages; one class in Java) | DEDUP | packages/semantics FeatureSet (one class) | blaze_analysis/src/rule/rule_context.rs:315-317 | S | config's FeatureSet step (my side: use the value directly) |
| 37 | Guava's "Multiple entries with same key: ..." text written out at each site (25 here) with no shared helper and no recorded source | TEXT | com.google.common.collect.ImmutableMap (duplicate key) | blaze_analysis/src/config/transitions.rs:668, :682, :719; starlark_transition.rs:528; build_option_details.rs:141; 20 more (grep) | S | sweep owner (a blaze_util helper with a record) |
| 38 | Panic texts that quote JDK or Guava messages (about 400 sites in the three crates' src, mostly "NullPointerException: ..." / "IllegalStateException: ..." house forms) not audited against a record | TEXT | various | blaze_analysis/src, blaze_sky_analysis/src, blaze_sky_top/src | M | nothing (first an audit that separates house-form prefixes from copied library text) |
| 39 | Stale PORT note: "top-level aspects are not ported; a non-empty `aspects` fails loudly". They are ported (build_view.rs:567, :853 createTopLevelAspectKeys) and 158 test sites use `update_with_aspects` (query-6's find, root 19:39) | STEP | test: analysis/util/AnalysisTestCase.java:474 | blaze_sky_top/src/testing/build_view_test_case.rs:3512-3513 | S | nothing (comment step on that file; no other step of mine touches it soon) |
| 41 | C1 (review 59, S3): TransitiveActionLookupKeysCollector.collect is a level-by-level walk where Java runs a NamedForkJoinPool | MISSING | skyframe/SkyframeExecutor.java:4274-4300 (collect :4285, the pool :4288-4290) | blaze_sky_top/src/skyframe_build_view.rs:911-914 | M | nothing (ForkJoinPool port in blaze_util, if it is there; check first) |
| 42 | ExecutorUtil.interruptibleShutdown after the registration shards (I3's list): the Rust site has its own wait, rayon's `par_iter().for_each` joins before returning, and an `interrupted` AtomicBool stops the shards; Java's wait is interruptibleShutdown (an interrupt during the wait throws InterruptedException). Call blaze_util's once it lands | DEDUP | skyframe/ArtifactConflictFinder.java:109 | blaze_sky_top/src/artifact_conflict_finder.rs:287-320 (no cite of :109) | S | I3's row 5 (blaze_util interruptibleShutdown) |
| 43 | ExecutorUtil.interruptibleShutdown of symlinkPlantingPool in shutdown (I3's list): no Rust pool and no wait; the type note (:33-35) plants on the posting thread. Port the pool with the shutdown, or record why not | MISSING | skyframe/IncrementalPackageRoots.java:437 | blaze_sky_top/src/incremental_package_roots.rs:33-35 (no cite of :437) | S | I3's row 5 |
| 44 | ExecutorUtil.interruptibleShutdown of freeForAllPool, plus exclusivePool.awaitQuiescence(true), in shutdown (I3's list): `shutdown()` is empty ("the pools are Java's; nothing is left running here"); the visits run on the caller, so there is no wait | MISSING | skyframe/IncrementalArtifactConflictFinder.java:302-315 | blaze_sky_top/src/incremental_artifact_conflict_finder.rs:184-186 | S | I3's row 5 |
| 45 | ExecutorUtil.interruptibleShutdown in TransitiveActionLookupKeysCollector.collect's finally (I3's list): the Rust site has its own wait, the frontier levels of 64 or more keys run on rayon `par_iter().fold` (joins), and the caller's interrupt status is read per key | DEDUP | skyframe/SkyframeExecutor.java:4305 | blaze_sky_top/src/skyframe_build_view.rs:972, :1031, :1065-1070 | S | I3's row 5; with C1 (row 41) |
| 46 | Marker cites the wrong line: `AliasConfiguredTarget.java:132 AliasConfiguredTarget.getLabel`; getLabel is declared at :177 (root, 20:4x, read for query-6) | TEXT | rules/AliasConfiguredTarget.java:177 | blaze_analysis/src/configured_target.rs:94 | S | nothing (comment only; rides my next step on that file) |
| 47 | `TargetAndConfiguration` ported twice: two structs with the same fields and constructor; one type should serve both crates (blaze_sky_top already depends on blaze_sky_analysis) | DEDUP | analysis/TargetAndConfiguration.java:29 | blaze_sky_analysis/src/producers/errors.rs:669; blaze_sky_top/src/skyframe_executor.rs:2918 | S | nothing (after nn1) |
| 48 | `{result:?}` in the bug-report text (rethrow_throwable, Java :1010; send_bug_report_and_create_unknown_execution_detailed_exit_code, Java :654-658) prints Rust's Debug of EvaluationResult, not `EvaluationResult.toString()` (root 23:11, 13b F1 ruling); also 13a's logUnexpectedException text (Java :857) prints the key and ErrorInfo with {:?} where Java's %s takes toString (ErrorInfo Debug is the toString port, error_info.rs:228; SkyKey Debug delegates per key type, lib.rs:620; root 00:39 note 1; also 13c's keep-going bug reports, Java :1029, :1034) | TEXT | skyframe/SkyframeErrorProcessor.java:1010, :654 | blaze_sky_top/src/skyframe_error_processor.rs (after 13b) | S | 13b lands |
| 49 | `AnalysisException::Other` arm is a PORT skip of the report "Unexpected cause encountered while evaluating: %s" with the exception, for a class classify does not know; after 13a such an error gets the origin report but not this one (Java sends both) (root 00:42) | LOG | skyframe/SkyframeErrorProcessor.java:631 | blaze_sky_top/src/skyframe_error_processor.rs:1258-1264 | M | the exception's toString travelling with the error value (ruling 2026-12-04) |
| 50 | The origin walk (logUnexpectedExceptionOrigin, after 13a) has no test of its own; Java has none either. Its static BugReport.logUnexpected does not throw under cargo test and the server-log sink is taken, so a test needs another way to observe the record (root 00:52) | TEST | skyframe/SkyframeErrorProcessor.java:815 | blaze_sky_top/src/skyframe_error_processor.rs (after 13a) | S | 13a lands |
| 51 | `pub const DEFAULT_THREAD_COUNT: usize = 200` kept beside the one port of the thread-count choice (blaze_sky_loading package_manager.rs:45-54 `default_thread_count`, 5 in a test, else 200); the const ignores TestType.isInTest. Readers (bare-name grep across crates, 01:5x on 12-24): blaze_runtime starlark_options_parser.rs:13/:55, commands/info.rs:229, commands/fetch.rs:18/:115, dispatcher.rs:867 (comment :858), commands/build.rs:654 and :2973, commands/mod_command.rs:101, commands/vendor.rs:27/:135, commands/canonicalize.rs:16/:129 (comment :125); 10 code uses in 8 files, all blaze_runtime. Not readers: SkyQueryEnvironment.DEFAULT_THREAD_COUNT (blaze_cquery, blaze_query: another constant) and comments in blaze_skyframe invalidation.rs:354, executor_wiring_test.rs:341, blaze_buildtool execution_tool.rs:1928 (checkpoint-61 re-review D1, S3, docs/reviews/2026-12-24-loading-analysis-query-61.md; root 01:53) | DEDUP | skyframe/SkyframeExecutor.java:381-385 | blaze_sky_top/src/skyframe_executor.rs:80-84 | S | server-5 (blaze_runtime callers move to `default_thread_count()`; the const then goes); a plan later |

#### Seen elsewhere

| Crate | Item | Kind | Java cite | Blaze file:line | Size | Waits on |
|---|---|---|---|---|---|---|
| blaze_skyframe | AbstractParallelEvaluator.Evaluate.run INFO logger call (the census assigns it to my harness because of a marker there; the log belongs to the engine) | LOG | com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:681 | blaze_skyframe evaluator (census pointer: blaze_sky_top/src/testing/build_view_test_case.rs:4207) | S | nothing |
| blaze_runtime | Profiler scopes analysisPostProcessor.process, ExecutionTool.init, postExecutionDumpSkyframe on the non-merged build path | LOG | buildtool/BuildTool.java:545, :550, :572 | blaze_runtime/src/commands/build.rs:1668 (the BuildTool.java:540 marker) | S | nothing |
| blaze_runtime, blaze_buildtool | Profiler scope skyframeActionExecutor.prepareForExecution in buildArtifacts and runExclusiveTest | LOG | skyframe/SkyframeExecutor.java:1941, :2009 | blaze_runtime/src/commands/build.rs:3646, :2183; blaze_buildtool/src/buildtool/execution_tool.rs:1887 | S | nothing |
| blaze_build_config, blaze_packages | FeatureSet is two types (see my #36) | DEDUP | one Java class | blaze_build_config FeatureSet; blaze_packages FeatureSet | S | config, server-5 |
| blaze_optdefs, blaze_bzlmod_model (and others) | Guava duplicate-key text written out per site (see my #37) | TEXT | ImmutableMap duplicate key | blaze_optdefs/src/fragment/core_options.rs; blaze_bzlmod_model/src/module.rs, dep_graph.rs, index_registry.rs; ... | S | sweep owner |
| blaze_bep, blaze_sky_exec | ActionInputMap ported twice: blaze_bep completion_context.rs `ImportantInputMap` and a private `ImportantInputMap` in blaze_sky_exec completion_function.rs:430; R1's resolver needs one home at blaze_exec level or below | DEDUP | actions/ActionInputMap.java:51, :99, :206 | blaze_bep/src/events/completion_context.rs; blaze_sky_exec/src/completion_function.rs:430 | S | root/sweep (home of the map type, for R1) |

#### Counts (my crates only, 40 rows; row 1 landed 20:31, row 10 21:13 with rwst-b, rows 21-22 21:32 with lu, row 9 21:59 with ctc, row 31 22:23 with dtr, row 40 22:41 with nn1)

Per kind: MISSING 7, LOG 13, TEST 7, DEDUP 9, TEXT 4, DEVIATION 1, STEP 3. Total 44.

Per size: S 36 (row 6 counts as S for my part of a four-piece item), M 8, L 0. Total 44.

Seen elsewhere: 6 rows (LOG 3, DEDUP 2, TEXT 1; all S).

## exec-6

Crates: blaze_exec, blaze_sky_exec, blaze_buildtool, blaze_buildtool_testing.

Source: `~/.cache/blaze/work/exec-6/REMAINING.md`, sha256 `e57a89d9f2652d0c37e5f3c50c3664721b007841bd98edad1da7c66e297f869a`.

### exec-6: items still owed (2026-12-23)

Crates: blaze_exec, blaze_sky_exec, blaze_buildtool, blaze_buildtool_testing.

Tree read: working tree at HEAD 2154d752 plus the uncommitted landings up to mk (log 20261223-202728-3596708).
Blaze line numbers are as of that tree. Updated 20:34 2026-12-23: mk landed (row removed), lsr staged, kinds
normalised to root's seven, counts added at the end. 20:35: rows 33-36 from the engine and
execution review of checkpoint 59 (docs/reviews/2026-12-23-engine-exec-59.md: R-1, U-7, H-2, H-3). 20:40:
rows 37-39 from I3's "Seen elsewhere" (root's request); rows 10 and 11 name I3's row numbers. Then: row 25
MISSING (root, 20:05), row 31 STEP (staged), row 40 (config's check of I3's list). 21:33: lsr (row 13) landed (log
try-swap-test/20261223-213150-167121); its row removed. 21:35: row 26 (Windows probe) done
(record probe-winsb-blaze/record.txt 8e948732), removed; row 43 added. 21:50: rows 28 and 29 (bounded caches) landed (log
try-swap-test/20261223-215005-1272586), removed.
2026-12-24 00:15: row 43 done (Blaze-side probe report 54b3df43 read by root), removed; row 49 (TEXT, sweep) added. 00:23: row 30 (R1 move) landed (log try-swap-test/20261224-002238-3069170), removed. 00:40: rows 50 (DEDUP, template after res), 51 (MISSING, RecordingBugReporter), 52 (DEDUP, execution_requirements constants) added.
2026-12-24 02:0x: rows 53 (DEVIATION, both forms of the extra pass, reviewer's N8), 54 and 55 (TEST) from F1 (review rr2-step3 F1; I3's F-a; root's word); rows written when the F1 step was started, kept if it lands.

Scan counts (grep over each crate's .rs files):

| crate | `unported!`/`unimplemented!`/`todo!(` calls | `#[ignore` | `PORT: skipped` | "not ported" (any case) |
|---|---|---|---|---|
| blaze_exec | 0 (3 hits, all in comments) | 12 | 67 | 17 |
| blaze_sky_exec | 0 (5 hits, all in comments or skip lines) | 21 | 60 | 9 |
| blaze_buildtool | 0 | 0 | 4 | 4 |
| blaze_buildtool_testing | 0 | 1 | 1 | 1 |

The `#[ignore]`s not listed below are not-applicable rulings of 2026-12-04/12 (dead at the pin, java-ignored,
Windows, serialization, jdk-internal). Three rewinding tests wait on the engine owner (rows 22-24). The skip
and "not ported" lines not listed below are ones I would defend today (JVM-only, Windows/Darwin, generated
roots, remote analysis caching).

| # | Item | Kind | Java cite / test | Blaze file:line | Size | Waits on |
|---|------|------|------------------|-----------------|------|----------|
| 2 | mos: ModuleOutputService start_build/finalize_build return AbruptExitOrInterrupted (my part staged; remote-9 runs the one step) | STEP | OutputService.java:151-153, :163-164; BazelOutputService.java:205, :370 | blaze_exec exec/module_output_service.rs:85, :94; blaze_buildtool execution_tool.rs:1002, :1557, :1597, :1341; two test fakes | M | Analysis 2's and server-5's parts; remote-9 runs the step |
| 3 | Part B1: TreeArtifactValue.visitTree on VISITOR_POOL (NamedForkJoinPool "tree-artifact-visitor", AQV SHARED/FAIL_FAST, awaitQuiescence(true)), IoOrInterruptedException; 5 callers | MISSING | TreeArtifactValue.java:76-78, :520-546, :611-615 | blaze_exec actions/input_metadata_provider.rs:251 | M | VISITOR_POOL step (same IOException form) |
| 4 | Part B2: ModuleOutputService::batch_stat returns IoOrInterruptedException (two owners) | MISSING | BatchStat.java:33-34 | blaze_exec exec/module_output_service.rs (batch_stat); blaze_remote bazel_output_service.rs:611 | S | B1; remote-9 |
| 5 | Part B3+B4: FVC's own fixed pool (numShards, "FileSystem Output File Invalidator %d"), per-shard jobs, INFO :377/:435/:471, interruptibleShutdown, InterruptedException; drop num_threads (fsvc_threads is the key part's count) | MISSING | FilesystemValueChecker.java:226-237, :264-296, :375-380, :433-438, :466-472 | blaze_sky_exec output_checker.rs:1-12 (note), :134-200; caller blaze_sky_top incremental.rs:1655 (Analysis 2) | M | I3 step 4 (interruptible_shutdown) |
| 6 | Part C: informImportantOutputHandlerIfNecessary (WARNING :1915, INFO :1918) | MISSING | SkyframeActionExecutor.java:1902-1920 | blaze_sky_exec skyframe_action_executor.rs:733 (skip line) | S | pto (with the user) |
| 7 | pto: ImportantOutputHandler process_test_outputs / process_too_large_stdout_err, threshold, profiled_and_logged_with_min | STEP | ImportantOutputHandler.java; CompletionFunction | stage/pto (3 owners' yeses in) | M | the user |
| 8 | B-4 (stage/rwe) | STEP | — | mine2.diff 66019249…, runtime2.diff 61378dd2… | M | the user; to be remade from the tree if released |
| 9 | Coverage test of CoverageReportAction.informImportantOutputHandler (fakes behind a `testing` feature; module in Analysis 2's file) | TEST | CoverageReportActionBuilder.java | blaze_analysis coverage_report_action_builder.rs (Analysis 2) | S | pto |
| 10 | VISITOR_POOL: SandboxHelpers' static thread-per-task executor (I3's 1b) used by DirectoryCopier over AQV; UncheckedIOException route; blaze_only_ test | MISSING | SandboxHelpers.java:93-96 | blaze_exec sandbox/sandbox_helpers.rs | S | I3 step 1b (I3's row 3) |
| 11 | Dynamic-execution thread numbering: swap I3's newCachedThreadPool with naming factory in; async branch note | MISSING | DynamicExecutionModule.java:83-85 | blaze_exec dynamic/dynamic_spawn_strategy.rs:864, :880 | S | I3 cached pool (I3's row 6); the thread-per-task branch is row 33(c), on I3's row 3 |
| 12 | LocalFileType de-dup, three single-owner steps (mine, server-5, mine) | DEDUP | BuildEvent.java LocalFile | blaze_buildtool build_result.rs:399-465, :576-601 | S | after the unported-removal items |
| 14 | Row 27: profile phase markers EXECUTE (prepare_for_execution_phase if !merged) and PREPARE (build.rs, server-5's yes); test with oracle phase lists | MISSING | ExecutionTool.java:458, :617 | blaze_buildtool execution_tool.rs; blaze_runtime build.rs ~:2504 | S | none (approved plan; probe in exec-6/phase-probe) |
| 15 | Survey row 10: SandboxHelper.addAndCreateVirtualInput (test helper used by WorkerSpawnRunnerTest) | TEST | src/test/.../worker/SandboxHelper.java | blaze_exec tests/worker_common/sandbox_helper.rs:3 | S | none |
| 16 | Survey row 13: ActionExecutionStatusReporter.remove's sendNonFatalBugReport of a missing action | MISSING | ActionExecutionStatusReporter.java:109 | blaze_buildtool buildtool/action_execution_status_reporter.rs:71 | S | none |
| 17 | Survey row 15: CrashEvent in the UI subscriber; module list ui_event_subscriber.rs:6-13 updated with it (also server-5 row 17) | MISSING | UiEventHandler.java:883-886 | blaze_buildtool runtime/ui_event_subscriber.rs:6-13 | M | CrashEvent posting (server-5) |
| 18 | TRACK_SOURCE_DIRECTORIES from the client's value (server-5 row 14: my hunk) | MISSING | TrackSourceDirectoriesFlag.java:29-37 | blaze_sky_exec recursive_filesystem_traversal_function.rs:50-58 | S | server-5's client part |
| 19 | Port LateDiscoveredInputsTest (1 method; prepareInputDiscovery coverage) | TEST | LateDiscoveredInputsTest.java | blaze_sky_exec tests (new) | S | none |
| 20 | Rename output_groups_sort_in_utf16_order with the blaze_only_ prefix | DEVIATION | — | blaze_buildtool buildtool/build_result_printer.rs:633 | S | next test step |
| 21 | Comment step: F-S4-2 ("syscall cache" for a None provider), row 36 comments (input_metadata_provider.rs:93, action_execution_context.rs:95/:533, lost_important_output_handler_module.rs:196-200, skyframe_action_executor.rs ~:4943/~:5520), ShardKey PORT sentence (test_strategy.rs:106-111), stale notes: worker_unported_tests.rs:1-3 (no ignored test left), output_checker.rs tests note :655-660 ("not ported yet" while all 39 FilesystemValueCheckerTest methods have a port or a ruling) | DEVIATION | — | as listed | S | none |
| 22 | Rewinding test: GET_BATCH(PREFETCH) restart of :top2 (ignored) | TEST | RewindingTest | blaze_sky_exec tests/rewinding_test.rs | S | engine owner (blaze_skyframe restarts) |
| 23 | Rewinding test: ADD_EXTERNAL_DEP ordering of shared actions (ignored) | TEST | RewindingTest | blaze_sky_exec tests/rewinding_test.rs | S | engine owner (dependOnFuture) |
| 24 | Rewinding test: //foo:top restart + BugReporter handleCrash (ignored) | TEST | RewindingTest | blaze_sky_exec tests/rewinding_test.rs | S | engine owner (restarts) |
| 25 | RemoteActionFileSystem takes `Option` for the input fetcher where Java checkNotNull's it in the constructor; the production caller checks itself (skyframe_action_executor.rs:1857-1858), a test passes None where Java passes mock(RemoteActionInputFetcher) (skyframe_action_executor.rs:6528-6534). Fix: take the fetcher, check in the constructor, give the test a mock fetcher | MISSING | RemoteActionFileSystem.java:239-251 (:248 checkNotNull) | blaze_exec exec/remote_action_file_system.rs:246-251, :405 | S | mos (remote-9's step; my part staged); mk landed 20:27 |
| 27 | 16-row batch: AEF :1451 and SAE :1140 warnings are unreached by any test (on root's list) | TEST | ActionExecutionFunction.java:1451; SkyframeActionExecutor.java:1140 | action_execution_function.rs:1663; skyframe_action_executor.rs:2219 | S | a harness that fails prepare / a pruned-input error |
| 31 | AggregatingTestListener subscribes to BuildInterruptedEvent on the bus (calls build_interrupted); the stale PORT reason that blaze_buildtool does not see the event's type goes. My hunk in Analysis 2's joint step (BuildTool's interrupted arm, the command's direct call at blaze_runtime build.rs:1056-1076 goes) | STEP | AggregatingTestListener.java:222-226; BuildTool.java:936-960 (:958 post) | blaze_buildtool runtime/aggregating_test_listener.rs:48, :281; runtime/test_command_support.rs:177 | S | staged: stage/bia/bia-exec6.diff (my yes given); Analysis 2 runs the joint step |
| 32 | Branch's own polling `interruptible_sleep` (LocalBranch delay) duplicates blaze_util's interruptible_wait::sleep; move its caller onto the blaze_util one | DEDUP | LocalBranch.java:154 (Thread.sleep) | blaze_exec dynamic/branch.rs:1176; dynamic_spawn_strategy.rs:219 | S | none (lsr landed 21:31) |
| 33 | R-1 (review of checkpoint 59, Part F): port --experimental_async_execution on OS threads (refusal withdrawn; not-ported.md 2026-12-12 now a recorded deviation). Mine: (a) read the option where use_async_execution = false: cache-hit semaphore off (:368-371) and the meter's two bounds (:372-379); (b) ActionConcurrencyMeter with min < max and no listener, ported as written (no GC notification, so maxTotalActionSinceLastGc stays 0 and the meter admits minActiveAction, :135-164), unreachable! removed; (c) the thread-per-task branch of DynamicExecutionModule.beforeCommand on I3's thread-per-task executor (distinct from row 11's cached pool). The blaze_runtime refusal goes last (server-5) | MISSING | SkyframeActionExecutor.java:368-379; ActionConcurrencyMeter.java:112-116, :135-164; DynamicExecutionModule.java:81-85 | blaze_sky_exec skyframe_action_executor.rs:1045-1052, :1075-1081 (new_action_concurrency_meter); action_concurrency_meter.rs:48-57; blaze_exec dynamic/dynamic_spawn_strategy.rs:864-880 | M | plan to root after Part B; I3 step 1b for (c); server-5 removes the refusal after all branches |
| 34 | U-7: "sleep interrupted" (SLEEP_INTERRUPTED_MESSAGE) cites a probe whose directory (work/exec-6/jdk-sleep-probe: SleepProbe.java, SleepProbe.class) holds no output file; listed as unchecked until a re-run writes a kept record file and its sum is cited at the site | TEXT | Thread.sleep's InterruptedException message (oracle's embedded JDK) | blaze_exec dynamic/branch.rs:1085-1088 | S | root's yes on the probe tool and its sum (runs on the oracle's JDK) |
| 37 | `BranchFuture`: a private SettableFuture<ImmutableList<SpawnResult>> with FutureTask's run rule (start_running :162 "FutureTask.run: nothing if it was cancelled", :646); one port with I3's future_task.rs and SettableFuture<V> (I3's list, Seen elsewhere) | DEDUP | Branch.java:146 (setFuture(executor.submit(this))); FutureTask.java:118, :158-189; Guava SettableFuture | blaze_exec dynamic/branch.rs:127, :162, :646 | M | I3's rows 4 (FutureTask) and 7 (SettableFuture<V>) |
| 38 | AsynchronousTreeDeleter keeps its own pool (PoolState, its own execute); moves onto blaze_util's ThreadPoolExecutor (I3's list, Seen elsewhere) | DEDUP | AsynchronousTreeDeleter.java:69 (pool), :87 (setMaximumPoolSize in setThreads) | blaze_exec sandbox/asynchronous_tree_deleter.rs:25-60, :90 | S | I3's row 6 (setMaximumPoolSize) |
| 39 | DynamicExecutionModule.afterCommand: ExecutorUtil.interruptibleShutdown(executorService), then executorService = null. MISSING, not DEDUP: no Rust site has a wait of its own for it. There is no afterCommand port (blaze_runtime bazel_modules.rs:2006-2010 DynamicExecutionModule has only name(); no cite of :286 anywhere), and DynamicExecutorService (branch.rs:245) has no shutdown. Each spawn's two branch threads are scoped and joined by std::thread::scope at the end of exec (dynamic_spawn_strategy.rs:860), a per-spawn join, not this command-end shutdown. Port with the real executor (rows 11, 33(c)): afterCommand calls blaze_util's interruptible_shutdown | MISSING | DynamicExecutionModule.java:285 afterCommand (:286 interruptibleShutdown) | blaze_exec dynamic/dynamic_execution_module.rs (module state :179-195); blaze_runtime bazel_modules.rs:2006 (server-5, the module hook) | S | I3's rows 3 and 5; rows 11/33(c); server-5 for the hook |
| 40 | FilesystemValueChecker.getDirtyActionValues' interruptibleShutdown (:286, pool at :234) is ported here with a wait of its own: a scoped pool, not interruptible (module note output_checker.rs:7-8; :148 cites :264). It moves to blaze_util's interruptible_shutdown; the same step as row 5 (B3+B4), counted here for the dedup | DEDUP | FilesystemValueChecker.java:234, :286 | blaze_sky_exec output_checker.rs:7-8, :148 | S | I3's row 5 (ExecutorUtil.interruptibleShutdown) |
| 41 | The --debug_spawn_scheduler line "... failed with java.lang.InterruptedException: '...'" shows null where Java shows the retry sleep's InterruptedException message (LocalSpawnRunner.java:238 Thread.sleep): the runner cannot record it on the branch (PORT note branch.rs:827-831, accepted as a note). The message itself needs a JDK record before it is written anywhere (see row 34, U-7) | TEXT | LocalBranch.java:183 LocalBranch.callImpl; LocalSpawnRunner.java:238 | blaze_exec dynamic/branch.rs:827-831 | S | row 34 (the JDK record) |
| 42 | LocalOutputService as an implementor of ModuleOutputService: across the port `None` for the module output service stands for Java's LocalOutputService (installed when no module gives one), with per-site inlined answers; the Option and the inlined answers go (from Analysis 2's R1 plan) | DEVIATION | CommandEnvironment.java:946-947; vfs/LocalOutputService.java:35 | blaze_exec exec/symlink_tree_strategy.rs:49, exec/module_output_service.rs; blaze_runtime clean.rs:217, run.rs:714 (server-5); Analysis 2's coming factory | M | after R1's steps (row 30 and its fill step); plan to root first |
| 45 | runOnce's RuntimeException branch throws `new RuntimeException(UNHANDLED_EXCEPTION_MSG, e)`; Blaze rethrows the panic unchanged (no panic payload in the tree carries a cause), so the wrap's message is not in what reaches the catcher. Port the wrap when blaze_util has a payload form with a cause (PORT note in run_once) | TEXT | LocalSpawnRunner.java:261-263 | blaze_exec exec/local/local_spawn_runner.rs run_once | S | h23 landed; a cause-carrying payload in blaze_util (I3's area) |
| 46 | FilesystemValueChecker's shards are dealt in turn in the map's scan order (PORT note output_checker.rs:74-77) where Java draws each value's shard with ThreadLocalRandom.current().nextInt(numShards); use I3's one ThreadLocalRandom port and draw as Java does (from I3, 2026-12-23) | DEVIATION | FilesystemValueChecker.java:309 | blaze_sky_exec output_checker.rs:74-77 | S | I3's row 37 (ThreadLocalRandom in blaze_util concurrent/) landed |
| 47 | asynchronous_message_output_stream_test.rs keeps its own xorshift for ThreadLocalRandom.current() (RANDOM thread_local); move onto I3's one port (from I3, 2026-12-23) | DEDUP | the test's ThreadLocalRandom.current() calls | blaze_exec tests/asynchronous_message_output_stream_test.rs:20-26 | S | I3's row 37 landed |
| 48 | Split-method duplicate `// Java:` markers: one Java method split over several Rust functions carries the same marker on each (skyframe_action_executor.rs 38 repeated markers after R1, e.g. ActionRunner.run x9, SkyframeActionExecutor.prepareForExecution x8; completion_function.rs 4: createSourceErrorCodeAndMessage, addToMap, compute, postFailedEvent). One marker per Java method at its main declaration; the helpers cite the Java in prose (root, 2026-12-23 23:23) | STYLE | the cited methods | blaze_sky_exec skyframe_action_executor.rs, completion_function.rs | M | R1 (row 30) landed; a step of its own |
| 49 | Four panic texts in JDK exception form without a record (from sweep's reading of the moved files, root 2026-12-24 00:11): completion_context.rs:148 "ClassCastException: a child of … is not an Artifact" (Java cannot reach it: the keys are typed, CompletionContext.java:100-104); action_input_map.rs:208 and :235 "ClassCastException: RunfilesArtifactValue cannot be cast to FileArtifactValue: …"; :274 "ClassCastException: the value of … is not a RunfilesArtifactValue". Each gets the JDK cast text from a record, or, where Java cannot reach the branch, unreachable! with a note naming every site that could pass the value | TEXT | CompletionContext.java:100-104; ActionInputMap.java (the casts) | blaze_exec actions/completion_context.rs:148, actions/action_input_map.rs:208, :235, :274 | S | R1 (row 30) landed; a step of its own |
| 50 | local_template_expansion_strategy.rs reads the artifact template itself through the context's input path (PORT note at :79) where Java calls Template.getContent with the action context's ArtifactPathResolver; after res, Template::get_content takes a resolver: ActionExecutionContext gains get_path_resolver() (create_path_resolver over the action file system and the exec root) and the strategy's own read goes (plan R1-FILL-PLAN.md, last part) | DEDUP | ActionExecutionContext.java:409; LocalTemplateExpansionStrategy.java:77 | blaze_exec exec/action_execution_context.rs, analysis/actions/local_template_expansion_strategy.rs:79 | S | the fill step landed |
| 51 | blaze_buildtool_testing RecordingBugReporter lacks the two overrides logUnexpected(message, args) and logUnexpected(e, message, args), each sendBugReport(new IllegalStateException(String.format(...))); the trait has both default methods since sweep's step (bug_report.rs bb0abeb3); port them with their tests (from Analysis 2, root 2026-12-24 00:29) | MISSING | BuildIntegrationTestCase.java:1272, :1278 | blaze_buildtool_testing src/lib.rs:1242 | S | a step of its own |
| 52 | blaze_exec execution_requirements.rs:4-35 repeats the 32 string constants that blaze_actions execution_requirements.rs holds with their markers; keep ParseableRequirement, CPU, RESOURCES, parse_resources and the worker format here and make the constants one pub use from blaze_actions, so every blaze_exec::actions::execution_requirements::X path stays valid (root 2026-12-24 00:33) | DEDUP | ExecutionRequirements.java (the constants) | blaze_exec actions/execution_requirements.rs:4-35 | S | after the fill step; judges execution_requirements_test and one worker test |
| 53 | Input discovery makes one more pass where Java goes on at once, in two forms: (a) the value became done between Java's two calls (getExistingValue missed on a scanner thread, the value is done when the lending thread requests it); (b) the key is one this environment already holds (requested earlier in the compute, seen rewound in the graph by the scanner thread): Java's env.getValue returns the held value at once, here that scan ends with MissingDepExecException and the second pass reads the kept value. The DEVIATION sentence at request_through_discovery_env names only (a) today; it gets (b) in the comment step after test-port's step 3 (reviewer's N8) | DEVIATION | SkyframeInputMetadataProvider.java:78-101 | blaze_sky_exec skyframe_action_executor.rs request_through_discovery_env, request_recorded_miss; action_execution_function.rs discovery loop | S | comment step after step 3 (with G9, N1, I3's keep_going wording) |
| 54 | No end-to-end test of a scanner pool-thread miss through ActionExecutionFunction's discovery loop (recorded key, request on the function's thread, second pass, header among the discovered inputs); needs test-port's pool (note-2026-12-24-f1-seam-for-test-port.md) | TEST | SkyframeInputMetadataProvider.java:65-102; ActionExecutionFunction.java:738-755 | blaze_sky_exec action_execution_function.rs discovery loop | M | test-port, after its step 3 (blaze_sky_top/tests) |
| 55 | No test of I3's F-a path: a deferred off-thread miss in a pass whose discover_inputs ends in LostInputs under --rewind_lost_inputs without keep_going, with a rewind plan that has missing deps (handle_lost_inputs returns Ok(None)): the deferred dep must be completed first. I3's suggestion: an afn-level stub action whose discover_inputs looks up on a scoped thread, then reports lost inputs; to be judged in a file | TEST | ActionExecutionFunction.java (handleLostInputs); ActionRewindStrategy | blaze_sky_exec action_execution_function.rs discovery loop (F-a match) | M | my next test step after F1, if the fixture reaches Ok(None) honestly; test-port's end-to-end separately |

#### Seen elsewhere (other owners)

| Item | Owner | Java cite | Blaze file:line |
|---|---|---|---|
| PathResolverFactoryImpl MISSING, pieces (c) blaze_bep completion_context.rs (InputMetadataProvider over ImportantInputMap: get_input index, tree metadata as TreeArtifactValue; hold a resolver), (b) blaze_remote RemoteOutputService.createPathResolverForArtifactValues, (a) blaze_sky_top skyframe_executor.rs:202/:207 (stale "rejected loudly"), (d) blaze_runtime bep.rs:486/:702 | sweep, remote-9, Analysis 2, server-5 | SkyframeExecutor.java:657-667; RemoteOutputService.java:215-227; CompletionContext.java:54-63 | as listed |
| cquery sets up execution (prepare_for_execution_with_action_cache) where Java's cquery never calls prepareForExecution (its one caller is BuildTool.java:627); why, and whether `remote: Default::default()` drops anything Java's cquery has | server-5 | BuildTool.java:627 | blaze_runtime commands/cquery.rs:374, :332 |
| ExecutorUtil.interruptibleShutdown copy in blaze_runtime bazel_modules.rs, to be de-duplicated onto I3's blaze_util port | server-5 (after I3 step 4) | ExecutorUtil.java:57-63 | blaze_runtime bazel_modules.rs (blaze_util concurrent.rs:76 names it) |

#### Counts (my crates, rows above)

Per kind: MISSING 14, LOG 0, TEST 9, DEDUP 8, TEXT 4, DEVIATION 5, STEP 4, STYLE 1; total 45.

Per size: S 33, M 12, L 0.

## remote-9

Crates: blaze_remote, blaze_bes, blaze_network, blaze_repo_fetch downloader/.

Source: `~/.cache/blaze/work/remote-9/REMAINING.md`, sha256 `abd6447b69ee7423a538d1a89bea0324bf5c35d7d29a9310e46514eedffb6d09`.

### remote-9: items still owed (2026-12-23; updated 2026-12-24 01:3x)

Closed since the 32-row version (13f5b515): item 6 (landed 2026-12-24 00:38, log
try-swap-test/20261224-003855-3783337); F16 (in the same landing, edit_6.py's F16 hunk);
RemoteOutputService.createPathResolverForArtifactValues / supportsPathResolverForArtifactValues
(exec-6's fill step, landed 01:09, log 20261224-010908-250144; guard answers-2026-12-24-e.md).
Since then: the afterint comment step landed 2026-12-24 01:28 (log 20261224-012806-1467964); row 62 rewritten as root accepted (answers-2026-12-24-f.md).

Crates: blaze_remote, blaze_bes, blaze_network; blaze_repo_fetch/src/downloader/;
blaze_runtime/src/commands/build_remote.rs (server thread's yes per change).

Tree read: working tree at 22:52 (HEAD da31d1ef + uncommitted landings; my last landing is the joint
mos step, 22:51, log try-swap-test/20261223-225143-3247228). Blaze paths are under crates/blaze_remote/src/
unless named otherwise; line numbers are as of that tree.

How the list was made:
- Scan of the crates: blaze_remote has 2 `unported!` matches (both prose in doc comments, no call),
  7 `#[ignore]` (all not-applicable rulings of 2026-12-04: no stack traces, no non-IOException
  transfer error), 59 `PORT: skipped`, 9 "not ported". downloader/ has 1 prose match, 0 `#[ignore]`,
  6 skipped, 1 "not ported". blaze_bes and blaze_network have 0 of each. Each skip and "not
  ported" line was read; the ones listed below are those I would not defend today.
- Logger census (sweep-2/logger-census.tsv, 09:42) for lib/remote, buildeventservice, authandtls,
  downloader, checked against the tree at 19:40: every BES uploader and BES module line it called
  not-ported has a server_logger call now; the remote rows still open are the two LOG rows.
- JUnit coverage: scripts/remote/java-test-table over remote, buildeventservice,
  bazel/repository/downloader, authandtls (92 classes, 1365 tests; output in
  remote-9/java-test-classes-mine.md). HttpCacheClientTest (15), GrpcCacheClientTest (37) and
  DiskCacheIntegrationTest (18 Rust tests) are ported under macro or parameter names the tool
  does not match; RxFuturesTest and NativeSslTest have not-ported rows (2026-12-13). The two
  integration test pairs in the TEST rows have no Rust file.

| Item | Kind | Java cite / test | Blaze file:line | Size | Waits on |
|------|------|------------------|-----------------|------|----------|
| Callers of getFromFuture / waitForBulkTransfer further up the stack: the caller grep checked the enclosing try only; outer catches of RuntimeException, Exception or Throwable not traced | MISSING | Utils.java:98-125, :555-590 (30 call sites) | blaze_remote callers of get_from_future / wait_for_bulk_transfer | S | (b)-F2 landed |
| C4: interrupt print site that no path reaches today | DEVIATION | stepA/AUDIT.md a27ad50d (C4 sentence and producer file:lines) | see AUDIT.md | S | nothing |
| Rest of plan (i) step (b): the other getFromFuture/merge arms traced through their async consumers | MISSING | Utils.java:108-125, :592-633 | remote_execution_cache.rs:753, :775; abstract_action_input_prefetcher.rs:825-829 | M | (b)-F2 landed |
| Retrier REE: what each caller of the scheduler does with the rejection | MISSING | Retrier.java (schedule path) | retrier.rs:178-196 | S | (b)-F2 (goes with (b)'s diff) |
| EINTR: every site where a raw syscall io::Error of kind Interrupted can reach is_interrupted or java_to_string, and how it is kept apart from a thread interrupt | MISSING | (step (a) ruling) | common/errors.rs | S | nothing |
| Snappy IndexOutOfBoundsException text from memory; whether Java fails the download or crashes | TEXT | Netty SnappyFrameDecoder / Snappy.decode | http/snappy.rs:247-252 | S | record: fake HTTP cache on 127.0.0.1, oracle side; cases to root first, probe slot |
| DecompressionException panic | DEVIATION | (round 8 S3) | http/http_cache_client.rs:1209 | S | round 8 S3 record |
| Crash-output text equality (panic text against the JVM's uncaught-exception print) | DEVIATION | (plan (i) ruling 6) | every unchecked-exception panic in blaze_remote | M | nothing |
| F6 site 4: interruption printed with the IOException class in the credential refresh error | TEXT | GoogleAuthUtils / credentials refresh | authandtls/google_credentials.rs:4159, :4175 | S | nothing |
| F7: "Credentials failed to obtain metadata" and its assertion come from library source, not a run | TEXT | grpc-auth (library) | grpc/channel.rs:780; tests/remote_server_capabilities_test.rs:762 | S | record (loopback gRPC fake, failing credentials) |
| F8: HttpResponseException prefix at the ComputeEngine 503 and UserCredentials sites | TEXT | google-auth (library) | authandtls/google_credentials.rs:1533, :3624 | S | record (loopback token endpoint) |
| F8: retryable token-endpoint list decides UNAVAILABLE against UNAUTHENTICATED and the retry count; only service-account 500 is measured | DEVIATION | OAuth2Utils (library) | authandtls/google_credentials.rs:47 | M | records per status (503, 408, 429) and per credential type (ComputeEngine, UserCredentials) |
| F8: class of the no-audience failure; logged class of the credential-helper failure | TEXT | google-auth; credential helper | authandtls/google_credentials.rs; tests/logging_interceptor_test.rs | S | no-audience: compare with record noaud; helper: loopback record |
| F11: transport causes (TransportException, TransportIoException, unclassified tonic errors) keep the port's text in the logged status | TEXT | LoggingInterceptor.java:176-181 | logging/logging_interceptor.rs:237-242 | S | record (loopback server dropping the connection) |
| F18: the VTE's poll-driven PORT note does not name the Java-visible orderings it cannot reproduce | DEVIATION | ThreadPerTaskExecutor (JDK, behaviour only) | util/virtual_thread_executor.rs:5, :25 | S | nothing |
| Stale module doc: lists the remote output service, remote downloader, BEP artifact uploader, repository remote helpers, rewinding and HTTP cache as not ported; all are ported now | DEVIATION | RemoteModule.java | remote_module.rs:11-14 | S | nothing |
| Interrupt while acquiring the open-file permit; no path reaches it today | DEVIATION | ByteStreamUploader.java (permit acquire) | byte_stream_uploader.rs:200-205 | S | nothing |
| "Unexpected exception" warnings of the RuntimeException catches: skipped because every call returns io::Result, but since (b)-F2 an unchecked exception is an io::Error carrier (JavaRuntimeException), so the catch has an occasion | LOG | GrpcCacheClient.java:609; HttpCacheClient.java:551, :676 | grpc_cache_client.rs:690; http/http_cache_client.rs:955, :1278 | S | (b)-F2 |
| G4b: a refused gRPC call writes no RPC log entry (the oracle logs six AnnotatedConnectException entries); plus the transport texts | LOG | LoggingInterceptor.java (call close) | logging/logging_interceptor.rs; errors::is_call_not_started callers | S | probe slot (root) |
| Texts without a record: probe series | TEXT | (earlier queue) | authandtls/google_credentials.rs:931, :1854-1855, :2056; authandtls/certificate_factory.rs:865; blaze_repo_fetch/src/downloader/socket_transport.rs:944-945 | M | probe slot; cases to root first |
| Rewords: three comments that paraphrase library or JDK text too closely (NTLM DES note, Guava toString note, checksum note) | DEVIATION | — | util/listenable_future.rs:81-82; blaze_repo_fetch/src/downloader/jdk_http_auth.rs:29; blaze_repo_fetch/src/downloader/checksum.rs:157-158 | S | nothing |
| Executors onto the VTE building block: merkle-tree-upload pool (6), virtual-action-input-pipe threads (7), disk-cache executor (9), remote-repo-materialization executor (14) | DEVIATION | MerkleTreeComputer.java:163; RemoteExecutionCache.java:250; DiskCacheClient.java:82; RemoteExternalOverlayFileSystem.java:150 | merkletree/merkle_tree_computer.rs; remote_execution_cache.rs:805-819; disk/disk_cache_client.rs; remote_external_overlay_file_system.rs | M | (b)-F2 (VTE changes there) |
| BuildWithoutTheBytesIntegrationTest and its base | TEST | BuildWithoutTheBytesIntegrationTest (31), BuildWithoutTheBytesIntegrationTestBase (53) | crates/blaze_buildtool_testing/tests/ (no file) | L | blaze_buildtool_testing harness (owner to name; root) |
| ChunkedDiskCacheIntegrationTest and its base | TEST | ChunkedDiskCacheIntegrationTest (3), ChunkedCacheIntegrationTestBase (4) | crates/blaze_buildtool_testing/tests/ (no file) | M | blaze_buildtool_testing harness |
| The remote execution service's creation and bus registration (server-5's row 62, read again 2026-12-24 and accepted by root): with Skymeld (the default) Java builds the ExecutionTool, and so the service, before analysis (BuildTool.java:613, :622), as Blaze does (build.rs:582); the real differences are (1) Skymeld off: Java creates it after AnalysisPhaseRunner.execute (BuildTool.java:512, :520), Blaze before; and with Skymeld Blaze still creates it earlier than Java, at build.rs:582 before the main repository mapping (build.rs:652) and the target-pattern phase, where Java's ExecutionTool comes at BuildTool.java:613 inside buildTargetsWithMergedAnalysisExecution; (2) both modes: Java registers it on the bus at creation (RemoteActionContextProvider.java:189), Blaze later at build.rs:748 and only with an execution state; (3) Blaze creates it early in two more places (remote_module.rs:586 for the rewound action synchronizer, build_remote.rs:136 for the known missing digests). (B), mine, first: registration at creation through the module environment, build.rs:748's call and remote_module.rs:1865-1866's PORT note go (server-5's hunk). (A), server-5's row: Skymeld decision before the contributions, contributions after analysis when Skymeld is off | DEVIATION | RemoteActionContextProvider.java:156-192, :244-257; BuildTool.java:409-415, :512-520, :613-622; ExecutionTool.java:151-185 | remote_module.rs:1829, :586; blaze_runtime/src/commands/build.rs:582, :748; build_remote.rs:136, :1245 | M | (B) diff to root; (A) server-5 |
| blaze_remote's own AbstractFuture / SettableFuture (Guava) next to blaze_util's: one port in the lowest crate that needs it. blaze_remote's has more of the class today (378 lines: ListenableFuture<V>, AbstractFuture<V> with set, setException, setFuture, cancellation and listeners, SettableFuture<V>, getDone, immediateFuture, immediateCancelledFuture); blaze_util's (109 lines) is a SettableFuture with no value (set() only) and a ListenableFuture without a type parameter | DEDUP | com/google/common/util/concurrent/AbstractFuture, SettableFuture (Guava) | util/listenable_future.rs:125 (used by util/scoped_executor.rs:333, util/task_deduplicator.rs); blaze_util/src/concurrent/listenable_future.rs:50 | M | I3's row 7: I3 moves this body down into blaze_util concurrent/listenable_future.rs (root's ruling 2026-12-23); my yes on the exact diff for the blaze_remote side (re-export or removal, callers keep compiling) |
| blaze_remote's second ThreadPoolExecutor (the module's executor service) moves onto blaze_util's | DEDUP | java.util.concurrent.ThreadPoolExecutor (JDK); RemoteModule.java:195, :597-600 | util/thread_pool_executor.rs:33 (new, allowCoreThreadTimeOut, core/maximum/pool size getters and setters, execute, shutdown; used at remote_module.rs:374-385); blaze_util/src/concurrent/thread_pool_executor.rs:158 | M | I3's row 6 (setters and getters) and step 3 (core-thread timeout) landed; then my step removes this copy, with a bare-name grep of each method dropped (root's ruling 2026-12-23) |
| BackgroundTaskExecutor onto blaze_util's thread form | DEDUP | RemoteExecutionService.java:204 | remote_execution_service.rs:223 | S | I3's step 1b |
| Two test-side java.util.Random copies onto blaze_util::java_random (diff first, note on the unchanged seeded sequences; xorshift stand-ins stay) | DEDUP | java.util.Random (record crates/blaze_util/tests/data/java_random/expected.txt) | tests/util/java_random.rs:5; tests/byte_stream_uploader_test.rs:70 | S | nothing (low priority) |

#### Seen elsewhere

- None open. (blaze_exec's AbruptExitOrInterrupted trait, listed here before, landed with the joint mos step at 22:51.)

#### Counts

Per kind: STEP 0, MISSING 4, LOG 2, TEST 2, DEDUP 4, TEXT 7, DEVIATION 10. Total 29.
Per size: S 19, M 9, L 1.

## query-6

Crates: blaze_query, blaze_query_engine, blaze_query_testing, blaze_cquery, blaze_starlarkdocextract.

Source: `~/.cache/blaze/work/query-6/REMAINING.md`, sha256 `ed09964e69401c9aab16a5c649065e586b7278000b37096b2290ed745b1efb9f`.

### query-6: what remains in blaze_query, blaze_cquery, blaze_query_engine, blaze_starlarkdocextract, blaze_query_testing

Tree: main at cf6a0593 plus the working tree on 2026-12-23 after the landings of D3b (18:18),
dtc (18:37) and lv1 (18:53). Sources: a grep of the five crates for `unported!`, `#[ignore]`,
`PORT: skipped`, "not ported", "calling thread" (0 `unported!`/`unimplemented!`/`todo!`, 0
`#[ignore]`, 29 `PORT: skipped`, which I stand behind except as rows below say); a match of every
`@Test` method of the pin's query2, starlarkdocextract and graph test classes against the Rust
test functions; a cite grep for Java members ported in more than one file; review points and
rulings in my STATE.md and docs/decisions.md.

Rows 1-4 are done and removed (numbers kept): 1 LabelVisitor step 2 (landed 20:49), 2 review 59 P1 (landed 22:20), 3 and 4 D step 4, review 59 A2 and A1 (landed 21:54); rows 20 and 21 (catastrophe flag and interrupted ExecutionTool arm, missing-template interruption test) are done too (landed 22:36). Row 8 (SkyQuery's package semaphore) is out: at the pin it is always the unbounded `MultisetSemaphore`, whose acquire and release do nothing; root withdrew its 12-23 ruling on 2026-12-24 00:29 and records a docs/not-ported.md row. Row 5 (three comment fixes) landed 2026-12-24 00:37; row 22 (the preloader takes the executor's bug reporter) landed 00:42.

| # | Item | Kind | Java cite | Blaze file:line | Size | Waits on |
|---|------|------|-----------|-----------------|------|----------|
| 6 | SkyQuery evaluation on its thread pool (executor, real futures, `BatchStreamedCallback` across threads) | MISSING | query2/SkyQueryEnvironment.java:172, :243-245, :287-300 | crates/blaze_query/src/sky_query/sky_query_environment.rs:5-10 | L | plan to root first (decisions.md 2026-12-23 11:46 point 1) |
| 7 | ParallelSkyQueryUtils visitors on the pool (deps, rdeps, DTC, rbuildfiles visits) | MISSING | query2/ParallelSkyQueryUtils.java, query2/ParallelVisitorUtils.java | crates/blaze_query/src/sky_query/parallel_sky_query_utils.rs:7-10 | L | Config: blaze_sky_loading parallel_visitor.rs:4-7 runs ParallelVisitor's tasks on the calling thread; row 6 |
| 9 | QueryPreloadingTest (17 tests of the transitive package preloader) | TEST | query2/common/QueryPreloadingTest.java (testLabelVisitorDetectsMissingPackages … testErrorMessageContainsTarget…), QueryPreloadingTestCase.java | crates/blaze_query/tests/ (new); class at crates/blaze_query/src/common/query_transitive_package_preloader.rs | M | nothing known; its `CustomInMemoryFs` (QueryPreloadingTestCase.java:189) may need a fault-injecting file system in the harness |
| 10 | `SkyQueryUtils.getTransitiveClosure` / `getNodesOnPath` ported twice (Target and configured-target copies of one generic class) | DEDUP | query2/SkyQueryUtils.java:39, :64 | crates/blaze_query/src/sky_query/sky_query_environment.rs:1030, :1049; crates/blaze_cquery/src/post_analysis_query_environment.rs:2209, :2243 | M | nothing |
| 11 | `QueryUtil.ThreadSafeMutableKeyExtractorBackedSetImpl` ported twice (engine's and cquery's `KeyedNodeSet` over `JavaConcurrentHashMap`) | DEDUP | query2/engine/QueryUtil.java:179-230 | crates/blaze_query_engine/src/query_util.rs:194; crates/blaze_cquery/src/post_analysis_query_environment.rs:758-815 | M | nothing |
| 12 | `QueryOptionHelper.readQuery` ported twice | DEDUP | runtime/commands/QueryOptionHelper.java:35 | crates/blaze_query/src/commands/query_command.rs:124; crates/blaze_cquery/src/commands/mod.rs:194 | S | nothing |
| 13 | `StarlarkLateBoundDefault.repr` and the native-default `StarlarkValue.repr` ported twice | DEDUP | analysis/starlark/StarlarkLateBoundDefault.java:124; net/starlark/java/eval/StarlarkValue.java:50 | crates/blaze_query/src/query/output/build_output_formatter.rs:230-247; crates/blaze_starlarkdocextract/src/attribute_info_extractor.rs:55-70, :86-96 | S | server-5: a repr on blaze_packages' LateBoundDefault / ComputedDefault (computed_default.rs:93, :658) |
| 14 | Query command: `PackageProgressReceiver.reset`, `LoadingPhaseStartedEvent` post, `switchToAnsiAllowingHandler` (note calls them UI-only; Java's command does them) | LOG | runtime/commands/QueryEnvironmentBasedCommand.java:256-260; QueryCommand.java:216 | crates/blaze_query/src/commands/query_command.rs:6-10 | S | Config (the executor's package progress receiver) |
| 15 | Label rendering inside other values whose `repr` prints elements through the printer (only lists, tuples, dicts, structs, providers, depsets traversed) | DEVIATION | net/starlark/java/eval/Printer.java `repr` (no line cited in the tree) | crates/blaze_starlarkdocextract/src/label_renderer.rs:103-107 | S | nothing |
| 16 | Post-analysis query harness without `MockProtoSupport.setup` / `MockObjcSupport.setup` | DEVIATION | src/test/.../query2/testutil/PostAnalysisQueryHelper.java:94-95 | crates/blaze_query_testing/src/lib.rs:204-205 | M | Analysis 2: mock proto and objc support in blaze_sky_top::testing |
| 17 | aquery Skyframe-state dumps visit the graph's keys sorted by their Debug text, not in the graph map's order (review 59 O1, order only) | DEVIATION | skyframe/SequencedSkyframeExecutor.java:570-571, :634-635 (`memoizingEvaluator.getDoneValues()`) | crates/blaze_cquery/src/buildtool/aquery_processor.rs:556-584 (`dump_keys`) | L | nothing; Java's order is the ConcurrentHashMap table order over every key's hashCode |
| 18 | aquery_parallel_output_test reads the dump files with `std::fs`, not through the test's file system (review 59 Q1) | TEST | — | crates/blaze_query_testing/tests/aquery_parallel_output_test.rs:219 and the `dump_after_build` helper of the review-59 tests | S | nothing |
| 19 | `StreamedConsumingOutputHandler` and `PrintTask` (classes of skyframe/actiongraph/v2) are ported in blaze_cquery, not beside the rest of that package in blaze_actions (review 59 L1) | DEVIATION | skyframe/actiongraph/v2/StreamedConsumingOutputHandler.java, PrintTask.java | crates/blaze_cquery/src/aquery/action_graph_proto_output_formatter_callback.rs:757-763 | S | patch owner (blaze_actions would host them) |

#### Seen elsewhere

| # | Crate | Item | Kind | Java cite | Blaze file:line | Size |
|---|-------|------|------|-----------|-----------------|------|
| E1 | blaze_util (concurrent, I3) | MultisetSemaphore and its 6 tests: the skip line rests on SQ-3, which decisions.md 2026-12-23 11:46 point 1 no longer allows | DEVIATION | lib/concurrent/MultisetSemaphore.java; MultisetSemaphoreTest (6 @Test) | crates/blaze_util/src/concurrent.rs:96 | M |
| E2 | blaze_util (graph) | DigraphConcurrentTest (3 tests) and DigraphTest.testStableOrdering have no Rust test function | TEST | src/test/.../graph/DigraphConcurrentTest.java, DigraphTest.java | crates/blaze_util/src/graph/ | S |
| E3 | blaze_sky_loading (Config) | ParallelVisitor runs its visit and result tasks on the calling thread in waves | DEVIATION | lib/concurrent/ParallelVisitor.java | crates/blaze_sky_loading/src/parallel_visitor.rs:4-7 | L |
| E4 | blaze_util (concurrent, I3) | NameFormatThreadFactory::new says its only caller is AQV; LabelVisitor becomes a second (root has sent it to I3) | DEVIATION | — | crates/blaze_util/src/concurrent/thread_pool_executor.rs:103-104 | S |

#### Counts (own crates, rows 6, 7 and 9-19: 13 rows)

| Kind | Rows |
|------|------|
| MISSING | 2 |
| LOG | 1 |
| TEST | 2 |
| DEDUP | 4 |
| TEXT | 0 |
| DEVIATION | 4 |
| STEP | 0 |
| Total | 13 |

| Size | Rows |
|------|------|
| S | 6 |
| M | 4 |
| L | 3 |

Seen elsewhere: 4 rows (DEVIATION 3, TEST 1; S 2, M 1, L 1).

## sweep (sweep-2)

Crates: blaze_util (except concurrent), blaze_vfs, blaze_bep, blaze_events, blaze_options, blaze_optdefs, blaze_protos.

Source: `~/.cache/blaze/work/sweep-2/remaining/REMAINING.md`, sha256 `7ea0a0d7dad2ff59da9e4a76d34efc04553a970c45128390c21f898ea217200c`.

### REMAINING: sweep-2's crates

Owner: sweep-2. Crates: blaze_util (except `src/concurrent/`, which belongs to I3), blaze_vfs,
blaze_bep, blaze_events, blaze_options, blaze_optdefs, blaze_protos.
Tree: main a3ee185b plus the working tree, read 2026-12-23 between 18:59 and 19:11 MST. This is a
read-only list: no Cargo and no runs were made for it.
Updated after the landings: rows 1 and 2 and E1 moved to "Landed" (below); E2 and E3 no longer
wait on them.

#### How the list was made

- `unported!(`, `unimplemented!(`, `todo!(`: none in these crates. The only hits are the macro's
  own definition at blaze_util lib.rs:102-106.
- `#[ignore]`: 36 tests. Each one is "not applicable" by a ruling of root's (serialization,
  Windows, JVM-only, Java's own @Ignore, protobuf-java features with no Bazel caller), and I
  stand behind all of them, so none is listed. One wording note, not counted: eight
  serialization ignores (blaze_vfs root_test.rs:146/:150, path_test.rs:4,
  path_fragment_test.rs:953-965, blaze_optdefs regex_filter.rs:427,
  build_language_options.rs:1769) still say "no serialization infrastructure yet". The ruling
  makes them not applicable, so the word "yet" is stale.
- `PORT: skipped`: 260 lines. Grouped by reason: rust-idiom 97, unused at the pin 63, dead at
  the pin 40, replaced by another crate's mechanism 28 (all in blaze_util `concurrent.rs`, the
  module file of I3's directory), serialization 8, platform/Windows 9, not reachable at the pin
  4, and 11 others. I read every line outside the first three groups. The first three groups
  (200 lines) were classified by the census of 2026-12-22/23 and were not re-read one by one
  for this list. Rows 1 and 17 come from that reading.
- Logger calls: I reran `scripts/logger-census` on the live tree
  (~/.cache/blaze/work/sweep-2/remaining/logger-census-1923.tsv). My crates have 38 calls
  ported, 7 not ported, 3 in classes not ported and 2 with no port. Each of the 12 has a skip
  line I still stand behind, except FileTransport.java:267 (row 17).
- JUnit: I checked my old lists of unmatched methods (junit/*.txt, drafts/*.md) against the
  live tree by name. Everything still unmatched is covered by a docs/not-ported.md paragraph
  (util/io streams, EvictableSupplier, SearchPath, GenericTypeHelper, GcThrashingDetector,
  Windows getLongPath) or by a fileset dead-at-pin note. The TEST rows below are tests that
  are ported but cut short by notes that are now stale.
- TEXT: I grepped for known JDK message forms (NumberFormatException, the index-bounds texts,
  MalformedInputException, Math overflow, UnixPath, Semaphore, PushbackReader, Duration). I
  also read the string literals of the 30 files with the most `Java (JDK)` markers, then looked
  for each text in the tree's records (tests/data, oracle-records, `Record:` cites). This is
  not an exhaustive scan of every literal; a full TEXT audit would need a tool that lists every
  literal near a JDK marker.

#### Items

| # | Item | Kind | Java cite | Blaze file:line | Size | Waits on |
|---|------|------|-----------|-----------------|------|----------|
| 3 | `dump --rules` probe, oracle against Blaze, on the checkpoint binary | STEP | runtime/commands/DumpCommand.java (the rules dump) | sweep-2/dump-probe.sh | S | probe slot (after remote-9, then the patch owner) |
| 4 | The memory profiler's sleeps between GCs at FINISH cannot be interrupted (Java's Thread.sleep can be) | MISSING | profiler/MemoryProfiler.java:92, :124; Profiler.java:999 | blaze_util src/profiler/memory_profiler.rs:144-147; profiler.rs:1116 | S | patch owner (leads gaps row 28; the catch branches are under "Seen elsewhere") |
| 5 | An enum option's `FieldType::JAVA_TYPE_NAME` is the Rust identifier (`stringify!(name)`), not the Java class, although `#[java_class]` is now declared on every enum | DEVIATION | common/options/OptionDefinition (the field's declared type) | blaze_options src/converters.rs:1383; read at definition.rs:94 | S | blaze_build_config owner, for the reader starlark_transition.rs:2100-2125 (side note 7 of item 1) |
| 6 | PerLabelOptions.isIncluded takes an exec path string; its reason ("the Artifact class is not ported yet") is false today | DEVIATION | analysis/config/PerLabelOptions.java:104 | blaze_optdefs src/common/per_label_options.rs:111-116 | S | nothing to reword; taking `&Artifact` needs a dependency of blaze_optdefs on blaze_actions (root's call) |
| 7 | Duration.parse error text, with no record | TEXT | java/time/Duration.java (parse) | blaze_options src/caffeine_spec.rs:181 | S | nothing (a JDK run on the oracle's embedded JDK) |
| 8 | "long overflow" (Math exact arithmetic), with no record | TEXT | java/lang/Math.java (addExact, multiplyExact) | blaze_util src/java_duration.rs:41, :61, :106; blaze_options src/converters.rs:296 | S | nothing |
| 9 | "Nul character not allowed" (UnixPath), with no record | TEXT | sun/nio/fs/UnixPath.java (normalizeAndCheck) | blaze_options src/params_file_pre_processor.rs:70; blaze_vfs src/unix_file_system.rs:1006 | S | nothing |
| 10 | "Input length = n" (MalformedInputException), with no record in the tree (remote_options.rs:1030 names an oracle JDK run, but no recorded file) | TEXT | java/nio/charset/MalformedInputException.java | blaze_options src/params_file_pre_processor.rs:133, :137; blaze_optdefs src/misc/remote_options.rs:1028-1032; blaze_util src/profiler/network_metrics_collector.rs:194 | S | nothing |
| 11 | "Pushback buffer overflow" (PushbackReader), with no record | TEXT | java/io/PushbackReader.java (unread) | blaze_options src/params_file_pre_processor.rs:318 | S | nothing |
| 12 | NumberFormatException "For input string" from Integer/Long parsing, including the "under radix" form; a record exists only for Double.parseDouble (blaze_protos tests/data/json_parse_errors/expected.txt) | TEXT | java/lang/NumberFormatException.java (forInputString) | blaze_optdefs src/common/container.rs:108, :528, :614; resource_converter.rs:269; test_timeout.rs:205; fragment/test_configuration.rs:418; blaze_options src/converters.rs:295, :838; blaze_util src/profiler/network_metrics_collector.rs:108; blaze_protos src/text_format.rs:1880-1882, :2203 | S | nothing |
| 13 | Index-bounds texts ("Index i out of bounds for length n", "Range [a, b) out of bounds for length n"), with no record | TEXT | jdk/internal/util/Preconditions.java (outOfBounds) | blaze_optdefs src/common/container.rs:220, :238; blaze_util src/java_regex/engine/matcher.rs:47, matcher_api.rs:124, grapheme.rs:97 | S | nothing |
| 14 | "Maximum permit count exceeded" (Semaphore), with no record | TEXT | java/util/concurrent/Semaphore.java (Sync.releaseShared) | blaze_util src/semaphore.rs:149 | S | nothing |
| 15 | "Invalid file path" and the FileNotFoundException form: recorded by a probe that lives in my work directory (norm-probe/OpenProbe.java), not under scripts/ | TEXT | java/io/FileInputStream.java (open) | blaze_vfs src/stream_open.rs:66; tests/stream_open_test.rs:4-7 | S | nothing (move the probe into scripts/ with `help` and cite it) |
| 16 | Exception class names in the house form, missing from blaze_util::java_exception's table (ruling 6(a), list c947ee36…): ConstructionException, IllegalReferenceCountException, DateTimeParseException, NonReadableChannelException, NonWritableChannelException, UninitializedMessageException | TEXT | each class's binary name | blaze_options src/exception.rs:125; blaze_bep src/buildeventstream/artifact_uploader.rs:284; blaze_options src/caffeine_spec.rs:179; blaze_vfs src/in_memory_fs.rs:623, :630; blaze_protos src/text_format.rs:935 | S | nothing |
| 17 | FileTransport.sendBuildEvent's rejection after shutdown ("Event upload started after shutdown"). The skip line rests on remote uploads being resolved values; I have not checked that against blaze_remote's uploader today | DEVIATION | buildeventstream/transports/FileTransport.java:267 | blaze_bep src/buildeventstream/transports/file_transport.rs:380 | S | nothing to read; a port if the reason fails (blaze_remote owner for the uploader's shape) |
| 18 | BuildEventStreamerTest: the EventBusHandler part (AnnounceBuildEventTransportsEvent and BuildEventTransportClosedEvent posted on the test's bus) is cut "because the events are not ported". The first is ported, but in blaze_runtime bep.rs:835 rather than the buildeventstream package; the second has no type (only handler methods) | TEST | BuildEventStreamerTest (the test at the Rust line) | blaze_bep tests/build_event_streamer_test.rs:702-708 | M | server-5 (move AnnounceBuildEventTransportsEvent into blaze_bep; BuildEventTransportClosedEvent is MISSING as a type) |
| 19 | BuildEventStreamerTest's output base is on a Unix file system "because the in-memory one is not ported"; blaze_vfs has InMemoryFileSystem (in_memory_fs.rs:768) | TEST | FoundationTestCase.outputBase | blaze_bep tests/build_event_streamer_test.rs:569-574 | S | nothing |
| 20 | BlazeCommandDispatcherRcoptionsTest (7 tests) runs option parsing instead of commands "because the dispatcher is not ported"; the dispatcher exists in blaze_runtime | TEST | BlazeCommandDispatcherRcoptionsTest (all 7) | blaze_options tests/blaze_command_dispatcher_rcoptions_test.rs:1-8 | M | server-5 (the port through the dispatcher belongs in blaze_runtime's tests) |
| 21 | The JDK UTF-8 decoder's malformed-length helpers are ported twice | DEDUP | sun/nio/cs/UTF_8.java (malformedN) | blaze_util src/string_encoding.rs:266-275; blaze_protos src/java.rs:183-192 | S | nothing |
| 22 | The MalformedInputException length computation is ported three times | DEDUP | java/nio/charset/CharsetDecoder (decode with REPORT) | blaze_options src/params_file_pre_processor.rs:107-137; blaze_optdefs src/misc/remote_options.rs:1028-1032; blaze_util src/profiler/network_metrics_collector.rs:153-194 | S | nothing (after row 10's record) |
| 23 | NumberFormatException.forInputString formatting is ported at least four times, plus inline formats | DEDUP | java/lang/NumberFormatException.java (forInputString) | blaze_optdefs src/common/resource_converter.rs:269; blaze_util src/profiler/network_metrics_collector.rs:107; blaze_protos src/text_format.rs:1878; inline at the row 12 sites | S | nothing (after row 12's record) |
| 24 | ActionInputMap has three ports: blaze_bep's ImportantInputMap (partial; no exec-path index, a child list instead of TreeArtifactValue, no runfiles), blaze_sky_exec's ActionInputMetadata (the main port, merged with the metadata providers), and sky_exec completion_function.rs's private carrier. Plan (19:13): one port moved into blaze_exec beside InputMetadataProvider; the important map built as in CompletionFunction; blaze_bep holds it | DEDUP | actions/ActionInputMap.java:51 (put :371, putRunfilesMetadata :394, putTreeArtifact :403, getInput :342, getMetadataFromTreeArtifacts :307); skyframe/CompletionFunction.java:174-213; skyframe/ActionInputMapHelper.java:92 | blaze_bep src/events/completion_context.rs:23-63; blaze_sky_exec src/skyframe_action_executor.rs:4945-5473, src/completion_function.rs:430-437 | M | the blaze_exec owner (the move, through root), exec-6 (sky_exec), server-5 (bep.rs:486/:702) |
| 25 | ShellUtils.tokenize is ported twice: blaze_optdefs src/fragment/shell_utils.rs (mine; its PORT line "blaze_shell does not port it yet" is stale) and blaze_shell src/shell_utils.rs:100 (the patch owner's, which stays). The bodies are the same apart from the error type. Callers of mine: blaze_optdefs fragment/run_under.rs:123 and blaze_build_config fragments/java_configuration.rs:13, :107 | DEDUP | shell/ShellUtils.java:74, :90 | blaze_optdefs src/fragment/shell_utils.rs, fragment/mod.rs:30, fragment/run_under.rs:123 | S | config (java_configuration.rs onto blaze_shell, with a new blaze_build_config → blaze_shell edge) in the same step; root deletes the file at staging |
| 26 | BoundedCache: once a cache is full, which entry leaves is the cache library's inner choice and is not ported (the type evicts the least recently used entry at once), so the digest cache's hit, miss and eviction counts in CacheFileDigestsModule's log can differ from Bazel's. Unbounded and not-yet-full caches count as Java's contract says (root's ruling of 19:32) | DEVIATION | runtime/CacheFileDigestsModule.java:47, :68, :76; vfs/DigestUtils.java:88 | blaze_util src/bounded_cache.rs (landed 20:37, log 20261223-203742-1794312) | S | recorded, not owed; the users switch: exec-6 for (a) and (c), the patch owner for (b) |
| 27 | The two bug-report tests that log return early, with no assert, when a bug report would crash (TEST_TMPDIR set without ENABLE_BUG_REPORT_LOGGING_IN_TEST): bug_report.rs's with-cause test and bug_reporter_test's default test. blaze_util is not in scripts/test-tmpdir-crates.txt today, so neither branch runs (root's note, 23:23) | TEST | bugreport/BugReport.java:78 (SHOULD_NOT_SEND_BUG_REPORT_BECAUSE_IN_TEST), :165, :178 | blaze_util src/bug_report.rs (log_unexpected_with_cause_tests), tests/bug_reporter_test.rs (blaze_only_default_methods_reach_the_free_functions) | S | blaze_util entering scripts/test-tmpdir-crates.txt; then both returns become asserts that the call panics |
| 29 | `user.home` (root's row 75): blaze_optdefs's user_home reads the JDK default (pw_dir of getuid(), $HOME rules, "?") but not the property map, so a `-Duser.home=` flag of the server is ignored; the JVM lets a flag replace it (server-5's JDK record ecb67479). Plan after J73: map first, then the default | MISSING | java.base/unix/native/libjava/java_props_md.c GetJavaProperties (JDK 25); the reader's Java at the pin per server-5's sysprop plan, row 75 | blaze_optdefs src/common/options_utils.rs:187-200 (fn user_home, :190) | S | J73's landing (the map and its pattern in user_utils) |
| 30 | CLOCK_MONOTONIC `System.nanoTime()` readers beside blaze_util's nano_time (found by I3): blaze_vfs JavaClock::nano_time and blaze_events's origin and nano_time_of each read the clock themselves | DEDUP | java/lang/System.java System.nanoTime (JDK); clock/JavaClock.java:31 | blaze_vfs src/in_memory_fs.rs:69-80; blaze_events src/ui.rs:73-95; blaze_util src/concurrent/thread_local_random.rs:69 (pub(crate) since rn2) | S | I3 (a public nano_time in concurrent/, through root) |
| 31 | J73 follow-ups in user_utils.rs (mine after the landing): G1 a JDK marker on passwd_user_name (java_props_md.c GetJavaProperties; optional record of the "?" case under unshare --map-user), G2 a marker on USER_NAME (UserUtils.java:31 Holder.userName), G3 a PORT: skipped line for getOriginatingUser; G4 getpwuid_r's fixed 16384-byte buffer gives "?" on ERANGE (also in blaze_runtime server_log.rs:983, bep.rs:1070) | DEVIATION | util/UserUtils.java:31, :44; java.base/unix/native/libjava/java_props_md.c (JDK) | blaze_util src/user_utils.rs (after J73) | S | J73's landing; then my comment-only step for G1-G3 |
| 32 | pt1's ansi_terminal_write_string_test.rs (the patch owner's, mine from its landing): header cites UiEventHandler.java:477 where the writeString of the message is :478 (N1), and names the X5 record by sum only, without its path (N2) | TEXT | runtime/UiEventHandler.java:478 | blaze_events tests/ansi_terminal_write_string_test.rs (after pt1 lands) | S | pt1's landing; then my comment-only step |

#### Seen elsewhere

| # | Crate | Item | Kind | Java cite | Blaze file:line | Size | Waits on |
|---|-------|------|------|-----------|-----------------|------|----------|
| E2 | blaze_remote, blaze_sky_exec | private partial copies of ArtifactPathResolver | DEDUP | actions/ArtifactPathResolver.java:45-123 | blaze_remote src/merkle_tree_computer.rs:322-371; blaze_sky_exec src/skyframe_action_executor.rs:3931, :4180-4182 | S each | nothing (E1 landed) |
| E3 | blaze_sky_top, blaze_remote, blaze_runtime | the completion path resolver factory (PathResolverFactoryImpl), RemoteOutputService.createPathResolverForArtifactValues, and the call at bep.rs:486/:702 | MISSING | skyframe/SkyframeExecutor.java:657-667; remote/RemoteOutputService.java:220 | blaze_runtime src/commands/bep.rs:486, :702 | M | nothing (E1 and row 1 landed) |
| E4 | blaze_remote, blaze_skyframe, blaze_sky_analysis, blaze_build_config, blaze_actions | private copies of java.util.Random's LCG in tests (A1-A6) | DEDUP | java/util/Random.java (JDK) | blaze_remote tests/util/java_random.rs:10, tests/byte_stream_uploader_test.rs:75; blaze_skyframe src/tests/eager_invalidator_test.rs:385; blaze_sky_analysis tests/transitive_dependency_state_test.rs:41; blaze_build_config tests/consistency_test.rs:31; blaze_actions tests/file_write_action_test.rs:160 | S each | consistency_test needs row 2; root routes |
| E5 | blaze_runtime | BugReport.setRuntime does not call blaze_util's `set_product_name`, so the product name stays "<unknown>" | MISSING | bugreport/BugReport.java:99-104 | blaze_runtime bugreport.rs `BugReport::set_runtime`; blaze_util src/bug_report.rs:38-42 | S | nothing |
| E6 | blaze_buildtool, blaze_runtime, blaze_query (server, Analysis 2) | the catch branches for an interrupt in the memory profiler's FINISH sleeps | MISSING | buildtool/BuildTool.java:1175-1178, :1190-1202; runtime/commands/QueryEnvironmentBasedCommand.java:92-93 | (gaps row 28) | S | row 4 |
| E7 | blaze_remote, blaze_sky_exec | profiler virtual-thread lanes, sites 6-10 and 14 (row 34 routing), and site 13's numbering | MISSING | profiler/Profiler.java:1062-1135 and the sites in row34-virtual-threads.md | per row34-virtual-threads.md | S-M | remote-9, exec-6 |
| E8 | blaze_build_config | starlark_transition.rs's check_state reads `FieldType::JAVA_TYPE_NAME`, which is the Rust identifier for enums (reader side of row 5) | DEVIATION | analysis/starlark/FunctionTransitionUtil.java (the type check) | blaze_build_config src/starlark_transition.rs:2100-2125 | S | row 5 |

#### Landed

| # | Item | Landed |
|---|------|--------|
| 1 | CompletionContext holds an ArtifactPathResolver; the four reader sites resolve through it, plus the `blaze_only_` judge test | piece (c): held-back log 20261223-213351-223867, step log 20261223-215006-1205904 (65 passed, 0 failed, 2 ignored); root verified it for checkpoint 60. Still MISSING elsewhere: E3 |
| 2 | Random.nextLong / nextDouble | step log 20261223-201608-3021809; root verified it for checkpoint 60 |
| E1 | ArtifactPathResolver in blaze_actions | the patch owner's landing (root's message dated 20:29) |
| 28 | system_properties.rs F1 (the JVM's own properties are in the map only from a flag; the reader supplies the system value) and F2 (three `// Java (JDK 25.0.1):` cites) | comment-only step, log 20261224-005915-183578 (3 passed); tree 0dee7023 |

#### Counts

Open items (rows 3-32, without 28): 29.

| kind | count |
|------|-------|
| MISSING | 2 (rows 4, 29) |
| LOG | 0 |
| TEST | 4 (rows 18, 19, 20, 27) |
| DEDUP | 6 (rows 21, 22, 23, 24, 25, 30) |
| TEXT | 11 (rows 7-16, 32) |
| DEVIATION | 5 (rows 5, 6, 17, 26, 31) |
| STEP | 1 (row 3) |

| size | count |
|------|-------|
| S | 26 |
| M | 3 (rows 18, 20, 24) |
| L | 0 |

Seen elsewhere: 7 open rows (MISSING 4: E3, E5, E6, E7; DEDUP 2: E2, E4; DEVIATION 1: E8).

## patch owner (debugger-fix)

Crates: blaze_starlark, blaze_starlarkdebug, blaze_actions, blaze_cc_features, starlark_conformance, blaze_shell, the starlark-rust patches.

Source: `~/.cache/blaze/work/debugger-fix/REMAINING.md`, sha256 `39230ae0e1ea08c4c2049bb0ed26c92c06ad909e124d168f336a0ec942d9a57f`.

### REMAINING: patch owner (debugger-fix)

What is still owed in the crates I own: blaze_starlark, blaze_starlarkdebug, blaze_actions,
blaze_cc_features, starlark_conformance, blaze_shell, third_party/starlark-rust (Blaze's patches),
blaze_util's system_gc.rs and java_class.rs, and by root's grant blaze_rules and blaze_collect.
Tree: main a3ee185b plus the landings after it up to res (23:04:27). Written 2026-12-23; updated 2026-12-24 01:56.

Landed since the first version (rows removed): ArtifactPathResolver (apr, 20:28:20); x5a, replace with an
empty old (20:51:53); the N3 control run (oracle, 20:16, record 4c494620…); e2, patch 0109 (21:27:12); B1, the
feature-configuration cache bound (21:41:32); e0, errno 0 unreachable! with its unrecorded test removed
(21:55:55); sf1, the SAFETY reword (22:03:07); F2, the N3 comment and the manifest header (22:29:30); pe2,
the record fefd85fb… texts: ENOMEM's parent form, tests for errno 20, 2, 40, 36, 7, 26, 12 (22:43:04; U-6 closed). rnd, the
test's Random copy onto blaze_util (23:03:32); res, templates read through the resolver (23:04:27). N3 Blaze side, equal to the
oracle on all seven cases (12-24 00:05, record 11d71714…). es1, ExecutionStatisticsTest on InMemoryFileSystem (12-24 00:43:14); dd1, path_mappers constants from execution_requirements.rs (00:45:48); dd2, the constants file in blaze_packages, server-5's (00:58:21); rn2, the unseeded Random for DigestMapTest (01:11:03); u67, ACTION_KEY_UNIQUIFIER from the system property (01:18:07; e2e via server-5's probe); sh1, blaze.os/os.name, os.arch and java.io.tmpdir readers in blaze_shell (01:24:10); pt1, the print-of-a-non-Latin-1-character test in blaze_events, sweep's file (01:51:04); pe1t, the pe1 test's last cause as the oracle's whole line (01:52:50).

How I made the list:
- I grepped the owned crates for `unported!(`, `unimplemented!(`, `todo!(`, `#[ignore`,
  `PORT: skipped` and "not ported". There are 0 `unported!`, 0 `unimplemented!` and 0 `todo!` in
  Blaze's code.
- There are 30 `#[ignore]` tests. All are "not applicable" rulings by root on 2026-12-04
  (serialization, a JVM null argument, JVM heap measurement, fileset expansion dead at the pin).
  I stand behind them, so they are not rows.
- There are 144 `PORT: skipped` lines. They are rust-idiom, Windows-only, or dead at the pin
  (each checked against the pin), or serialization (root's ruling). Only the ones I would not
  defend are rows below.
- The `unimplemented!` calls in third_party/starlark-rust are upstream 0.14.2 code (the
  `pagable` feature stub, rustdoc examples), not Blaze's. They are not rows.
- Java cites are relative to src/main/java unless they say otherwise.

#### Owned crates

| Item | Kind | Java cite | Blaze file:line | Size | Waits on |
|---|---|---|---|---|---|
| A string form that keeps UTF-16 code units (option A): with --internal_starlark_utf_8_byte_strings=false a result holding an unpaired surrogate fails with "not ported yet" at one site (15 expressions in patch_0108's test; reviews loading-analysis-query-59 U1 and -61 U1; includes the four `replace` rows with an empty `old` that x5a made loud: count 3, count 4, the default count, count -1, patches.rs:4933-4938). The statement is "zero macro calls and one site in patch 0108" | MISSING | net/starlark/java/eval/StringModule.java:111, :355; Json.java:306 | third_party/starlark-rust/starlark/src/values/types/string/str_type.rs:660 | L | the user's answer |
| Interruptible `markPhase` (mp1; blaze_util part and Analysis 2 hunks staged) | STEP | com/google/devtools/build/lib/profiler/Profiler.java:999 | crates/blaze_util/src/profiler/profiler.rs:1118 | M | server-5's hunks (rows 1-3, 7); execution owner's row 27 |
| ArtifactPathResolverInput stands in for ActionInput until the trait can sit in blaze_actions (ActionInput's port is in blaze_exec, above this crate) | DEDUP | com/google/devtools/build/lib/actions/ActionInput.java:27 | crates/blaze_exec/src/actions/action_input.rs:18; crates/blaze_actions/src/actions/artifact_path_resolver.rs (the view) | M | the ArtifactPathResolver step; blaze_exec's owner |
| DigestMap's lock-free open-addressing table is a locked HashMap (a redesign; no output depends on it) | DEVIATION | com/google/devtools/build/lib/collect/nestedset/DigestMap.java:36, :137 | crates/blaze_collect/src/nestedset/digest_map.rs:24 | M | listed deviation; root schedules the port in blaze_collect after the engine reviewer's range read (root, 01:57); nothing owed by me |
| Include-scanning pool (`--experimental_include_scanning_parallelism`, `--experimental_reuse_include_scanning_threads`, async execution, shuffle); the scan now runs on the action's thread | MISSING | com/google/devtools/build/lib/includescanning/IncludeScanningModule.java:243, :327, :200 | crates/blaze_rules/src/includescanning/mod.rs:28 | M | with test-port (rr2 step 3); root's routing 12-24 00:21, my plan ef40cb5a given to test-port as reading |
| Process start through glibc's posix_spawn, not the JDK's jspawnhelper/childproc path (b6 option A, deferred). ENOMEM (pe2, root's ruling 22:16): an ENOMEM that glibc's posix_spawn returns takes the recorded parent form (`posix_spawn failed`, record fefd85fb… lines 9-10). PORT: deviation: the child's exec can fail with ENOMEM too (execve(2), kernel memory), which Java reports as an exec failure (ProcessImpl_md.c:808-812); glibc's posix_spawn returns both alike, so the recorded parent form is kept. No record holds the child's text | DEVIATION | java.base/java/lang/ProcessImpl.java:282, :300; unix/native/libjava/ProcessImpl_md.c:585-588, :775, :808-812 (JDK 25.0.2) | crates/blaze_shell/src/java_process.rs:301-313 | M | root's ruling (option A deferred) |
| HashMap cites without line numbers in the environment model | DEVIATION | java.base/java/util/HashMap.java (JDK 25.0.2) | crates/blaze_shell/src/java_process.rs:396, :418 | S | root (the HashMap.java source on the machine; I do not fetch) |
| Process start, `unknown` for an errno the C library has no text for: stays as it is and stays unchecked (review engine-exec-59 U-4). That every errno has a text is a fact about the system, not something the code guarantees; no record can be made without an LD_PRELOAD shim | TEXT | java.base unix/native/libjava/ProcessImpl_md.c:342-351 (JDK 25.0.2); jni_util_md.c:64-67 | crates/blaze_shell/src/java_process.rs:513-518 | S | nothing (listed as unchecked) |
| Process start: the parent-side layout for an errno other than 24, 11 and 12 (review engine-exec-59 U-5; errno 12 recorded by pe2, record fefd85fb…). Left unrecorded: errno 23 (ENFILE) needs the machine-wide file table full, not on this machine; a `Read failed` errno needs a read error on the fail pipe, which is not producible. Both stay unchecked | TEXT | java.base unix/native/libjava/ProcessImpl_md.c:374, :735, :803, :815 (JDK 25.0.2) | crates/blaze_shell/src/java_process.rs:563 | S | nothing (listed as unchecked) |
| ACTION_KEY_UNIQUIFIER's rejected-value text is recorded only for "x" (66591d1b:151, :168); the empty value (bare -D) and an out-of-range value format the same text without a record | TEXT | com/google/devtools/build/lib/actions/ActionKeyComputer.java:34 | crates/blaze_actions/src/actions/action.rs (parse_action_key_uniquifier) | S | joined to server-5's row 85 (jdk-props cases for parseInt), which records them (review loading-analysis-query-61 X2; through root) |
| os.version stays on uname: whether a -D flag replaces it is not recorded (JDK summary ecb67479 has no os.version line) | MISSING | com/google/devtools/build/lib/util/OS.java:61 | crates/blaze_shell/src/util/os.rs:69 | S | a jdk-props record case (through root) |
| ExecutionStatisticsTest: `negative_time_is_a_negative_java_duration` ports no Java test and lacks the `blaze_only_` prefix (review loading-analysis-query-61 K1, S4). A rename step; judge the test binary, 4 passed before and after. With it, a comment hunk in java_process.rs:524-537 drops the stale google_credentials.rs clause (it calls no java_process message function), so the judge adds the two exec_failed_start_message lib tests | TEST | src/test/java/com/google/devtools/build/lib/shell/ExecutionStatisticsTest.java (no such test) | crates/blaze_shell/tests/execution_statistics_test.rs:127 | S | nothing |
| `exec_failed_start_message` is public, so a later caller could pass errno 0 to the `unreachable!` in error_detail (review loading-analysis-query-61 G4, S2; root's ruling of 12-23 22:08 stands). Choice: narrow the input, not the visibility. Visibility cannot be narrowed, because blaze_runtime runtime.rs:1727 calls it from another crate. The record jdk-process-errno (record.txt) has no errno-0 case, so there is no recorded string to answer with, and there is no new probe. The step: the parameter becomes `NonZeroI32`, so the public function cannot take 0, and the note's caller list for error_detail covers only private callers. The blaze_runtime hunk (needs its owner's yes) is `e.raw_os_error().and_then(NonZeroI32::new)`, so a raw 0 takes the existing `None` arm (std's text, marked). Shape accepted by root (01:57); do not split it into a blaze_shell-only half | DEVIATION | java.base/java/lang/ProcessBuilder.java:1110-1111; unix/native/libjava/ProcessImpl_md.c:349-350 (JDK 25.0.2) | crates/blaze_shell/src/java_process.rs:503, :524-537; crates/blaze_runtime/src/runtime.rs:1727 | S | waits for the user's decision on server-5's staged step (runtime.rs); no diff against runtime.rs before it |
| The process environment as a prepared view (server-5's seam) | MISSING | java.base/java/lang/ProcessEnvironment.java (JDK 25.0.2, static initializer) | crates/blaze_shell/src/java_process.rs:350 | S | server-5 |

#### Seen elsewhere

| Crate | Item | Kind | Java cite | Blaze file:line | Size | Waits on |
|---|---|---|---|---|---|---|
| blaze_remote | Private ArtifactPathResolver copy (enum ExecRoot/Transform) | DEDUP | com/google/devtools/build/lib/actions/ArtifactPathResolver.java:28 | crates/blaze_remote/src/merkle_tree_computer.rs:322 | S | the ArtifactPathResolver step |
| blaze_sky_exec | Private ArtifactPathResolver uses | DEDUP | com/google/devtools/build/lib/actions/ArtifactPathResolver.java:28 | crates/blaze_sky_exec/src/skyframe_action_executor.rs:3931, :4180 | S | the ArtifactPathResolver step |
| blaze_skyframe | Own java.util.Random copy | DEDUP | java/util/Random.java (JDK) | crates/blaze_skyframe/src/tests/eager_invalidator_test.rs:385 | S | nothing |
| blaze_sky_analysis | Own java.util.Random copy | DEDUP | java/util/Random.java (JDK) | crates/blaze_sky_analysis/tests/transitive_dependency_state_test.rs:41 | S | nothing |
| blaze_remote | Own java.util.Random copies | DEDUP | java/util/Random.java (JDK) | crates/blaze_remote/tests/util/java_random.rs:10; crates/blaze_remote/tests/byte_stream_uploader_test.rs:75 | S | nothing |
| blaze_sky_top | An inline LCG seeded with Random's multiplier for doRandom (looks like a Random copy; not read through) | DEDUP | java/util/Random.java (JDK) | crates/blaze_sky_top/src/artifact_conflict_finder.rs:825 | S | nothing |
| blaze_bep, blaze_remote, blaze_sky_top, blaze_runtime | Aquery's parallel output: Java's interrupt path, the four pieces in decisions | MISSING | com/google/devtools/build/lib/query2/aquery/ActionGraphProtoOutputFormatterCallback.java:152-187 | (per decisions, 2026-12-23) | M | their owners |
| blaze_exec | DigestCache's least-recently-used stand-in becomes a use of sweep's bounded cache type (root's ruling of 19:22) | DEDUP | com/google/devtools/build/lib/actions/cache/DigestUtils.java (Caffeine.newBuilder().maximumSize) | crates/blaze_exec/src/actions/cache/digest_utils.rs:60 | S | sweep's bounded_cache.rs step; exec-6's row (with the known-output-directories cache) |
| blaze_exec | blaze_exec reads an artifact template itself (get_artifact_template_content, a copy of ArtifactTemplate.getContent) and passes IDENTITY to get_expanded_template_unsafe, because its execution context has no ArtifactPathResolver of blaze_actions' type. Once the context can give one (for example an adapter over ctx.convert_path), it passes that resolver, as LocalTemplateExpansionStrategy.java:49 passes ctx.getPathResolver(), and the copy goes | DEDUP | com/google/devtools/build/lib/analysis/actions/LocalTemplateExpansionStrategy.java:49, :79; Template.java:103-106 | crates/blaze_exec/src/analysis/actions/local_template_expansion_strategy.rs:78-112, :151 | S | exec-6 (through root) |

#### Counts

Owned crates, 14 rows:
- Kind: STEP 1, MISSING 4, DEVIATION 4, DEDUP 1, TEST 1, LOG 0, TEXT 3.
- Size: S 8, M 5, L 1.

Seen elsewhere, 9 rows:
- Kind: DEDUP 8, MISSING 1.
- Size: S 8, M 1, L 0.

TEXT: both rows come from review engine-exec-59's list U (U-4, the rest of U-5). The manifest header row left when root deleted that pointer file (22:44). The recorded process-start texts
(record e23547d4…, exec-6's errno-2 line) match. LOG: none left (ls1, ls2, lq1 and the logger census landed; the
FINER line of Command.processInput is a not-ported row I stand behind).

## I3

Crates: blaze_skyframe, blaze_util concurrent.

Source: `~/.cache/blaze/work/i3/REMAINING.md`, sha256 `0d21f3e964830ea39378c6e5de56e28e172b9fadfa2e02086e90d6c94ba49dd6`.

### I3: items still owed (2026-12-23)

Crates: blaze_skyframe; blaze_util src/concurrent/ and src/concurrent.rs.

Tree read: main at f2098ca6 plus the working tree with rr2 step 3 (log
try-swap-test/20261223-215112-1386676, checkpoint 60), K-2 (20261223-212319-4037234) and rr2 step 1b
(20261223-220019-1951283) landed. Step 4 is staged (step4.diff 85402980, waits for root's yes).
Done rows (K-2, steps 3 and 1b, FutureTask, the record-interrupt cite) are removed; numbers of the
other rows are kept so that earlier messages still point at them.

Scan counts at that tree: 0 `unported!`/`unimplemented!`/`todo!` in both. blaze_skyframe: 17
`#[ignore]` (2 not-applicable rulings, graph_test.rs:520, :527; the other 15 are listed below), 54
`PORT: skipped`, 26 "not ported", 33 `unreachable!`. concurrent: 0 `#[ignore]`, 106 `PORT: skipped`,
1 "not ported", 11 `unreachable!`. The skip lines not listed below are ones I would defend today
(restart-model classes replaced by the blocking engine per ruling 2 of 2026-11-19, serialization,
dead at the pin).

Logger rows come from the sweep's census (~/.cache/blaze/work/sweep-2/logger-census.tsv) checked
against the tree: a row is listed only if the tree has no server-log call with that text.

| # | Item | Kind | Java cite / test | Blaze file:line | Size | Waits on |
|---|------|------|------------------|-----------------|------|----------|
| 7 | rr2 step 5: one port of Guava's ListenableFuture / AbstractFuture / SettableFuture<V> in blaze_util concurrent/listenable_future.rs, by moving blaze_remote util/listenable_future.rs down (root's ruling 21:28:48; decisions 22:35:13): a value-free supertrait as the Rust form of `ListenableFuture<?>` (prose, the Guava marker on ListenableFuture<V>); interruptible get returning FutureGetError::Interrupted, wasInterrupted and the interruptTask hook on cancel(true); one error type and one cause type (FutureGetError, Throwable) with a conversion from a Rust error for remote-9's callers; Awaited stays in blaze_remote; set public on AbstractFuture with a PORT line. Before the diff: bare-name grep at the pin for the timed get and non-direct-executor listeners (hits become rows). One cross-crate step (blaze_util, blaze_skyframe, blaze_remote), every crate naming either module in -p; diff to root, remote-9's hunk through root | MISSING | Guava ListenableFuture, AbstractFuture, SettableFuture, Futures.getDone/immediateFuture/immediateCancelledFuture | concurrent/listenable_future.rs (today: no value); blaze_remote util/listenable_future.rs | M | row 37 first (root's order); remote-9's yes via root |
| 8 | Partial reevaluation in the evaluator (5 ignored tests) | MISSING | AbstractParallelEvaluator / PartialReevaluationMailbox; ParallelEvaluatorTest | blaze_skyframe tests/parallel_evaluator_test.rs:3362, :3519, :3629, :3753, :3889; partial_reevaluation_mailbox.rs:18 | L | restart plan stage 0b |
| 9 | Restarts: a function that returns null runs again (3 ignored tests) | MISSING | AbstractParallelEvaluator.Evaluate.run; ParallelEvaluatorTest | tests/parallel_evaluator_test.rs:2710, :2978, :3124 | L | restart plan stage 0b |
| 10 | dependOnFuture's restart (3 ignored tests); the restartable half of A-4b | MISSING | SkyFunctionEnvironment.dependOnFuture; ParallelEvaluatorTest, MemoizingEvaluatorTest | tests/parallel_evaluator_test.rs:2438, :2500; tests/memoizing_evaluator_test.rs:5208 | L | restart plan stage 0b-3 |
| 11 | Completion keys restartable (1 ignored test) | MISSING | executor wiring (restart plan) | tests/executor_wiring_test.rs:960 | M | restart plan stage 5 |
| 12 | The blocking engine's thread cap goes (2 ignored tests) | MISSING | executor wiring (restart plan) | tests/executor_wiring_test.rs:802, :863 | M | restart plan stage 7 |
| 13 | ConcurrentSkyFunctionEnvironment (1 ignored test; GlobsFunction's machines run one after the other today) | MISSING | ConcurrentSkyFunctionEnvironment.java; StateMachineTest | environment.rs:165; tests/state_machine_test.rs:1112 | M | none |
| 14 | ForkJoinPool.shutdownNow: slot holders (managed_block) are not interrupted, and managed_block does not throw under STOP | MISSING | ForkJoinPool.java:2752-2758, :4322-4323 | concurrent/fork_join_pool.rs:2136-2182 | S | a caller that needs it (none today) |
| 15 | ForkJoinPool cancel-on-death (a queued task of a dying worker is cancelled) has no test | TEST | ForkJoinPool.java:1859-1862 | concurrent/fork_join_pool.rs (worker_exit) | S | none |
| 16 | G-1 (review 2026-12-23-engine-exec-59, S3, recorded): submit, invoke_all and get from a worker thread of any pool fail a state check; no caller at the pin is a worker thread (the four callers: ActionGraphProtoOutputFormatterCallback.java:163, :164, :166, :170 and SequencedSkyframeExecutor.java:605, :606, :608, :612 run on the command thread), per the PORT: skipped (dead-at-pin) lines | MISSING | ForkJoinPool.java:2616-2617, :3371; ForkJoinTask.java:488-499 | concurrent/fork_join_pool.rs:680, :700, :948 (skip lines with their guards) | M | a caller on a worker thread (none at the pin) |
| 17 | G-2 (review 2026-12-23-engine-exec-59, S3): `unreachable!` on JDK-accepted arguments. Arm 1, TPE maximumPoolSize above corePoolSize: removed by rr2 step 3 (landed). Arm 2, NameFormatThreadFactory with a format other than one `%d`: removed by step G2-a (String.format over the whole format, as ThreadFactoryBuilder.java:204, :222-224). Arm 3, ForkJoinPool asyncMode true: removed by step G2-b (FIFO local queues). Arm 4, a fork from a thread outside every pool: removed by step G2-c (the common pool's external submission for fork). Each step after step 5; no caller passes these today | MISSING | Guava ThreadFactoryBuilder.setNameFormat; ForkJoinPool constructor (asyncMode); ForkJoinTask.fork | concurrent/thread_pool_executor.rs:122; fork_join_pool.rs:521, :1096 | M | rr2 step 5 (queue order) |
| 18 | U-2: the OutOfMemoryError message of a thread that cannot start (OS error appended) has no record | TEXT | Thread.start | concurrent/thread_pool_executor.rs:387-394, fork_join_pool.rs:1649-1652 | S | a record, if one can be made; row for the record tool when I next touch it (tool to root first) |
| 19 | U-3: the empty message of a ForkJoinPool rejection has no record | TEXT | ForkJoinPool.java (poolSubmit rejection) | concurrent/fork_join_pool.rs:2119 | S | tool5 record (its forkJoinRejection rows; root's yes on the tool) |
| 20 | H-1: the registration's lookup is not told to the test listener (GET_BATCH) | MISSING | AbstractParallelEvaluator.java:1008, :1018 | blaze_skyframe evaluator.rs:6104-6107 | S | none |
| 21 | ParallelEvaluator INFO "Catastrophic exception in --keep_going mode while evaluating SkyKey: %s" | LOG | ParallelEvaluator.java:226 | evaluator.rs:2762 (wait_for_completion_and_construct_result) | S | none |
| 22 | bubbleErrorUp log lines: "Bubbled into a cycle..." (INFO), "Interrupted during %s eval" (INFO), "Crashing on %s..." and its per-entry line (SEVERE), "SkyFunction did not rethrow error..." (INFO), "Skyfunction did not encounter error..." (INFO) | LOG | ParallelEvaluator.java:344, :428, :450, :452, :468, :475 | evaluator.rs:8206 (bubble_error_up; :8320 has the cycle comment, no log) | S | none |
| 23 | constructResult INFO "Detecting cycles with roots: %s" and its truncated form (census put them in build.rs:3634) | LOG | ParallelEvaluator.java:556, :558 | evaluator.rs:8515 (construct_result) | S | none |
| 24 | SimpleCycleDetector INFO "Found cycle : %s from %s" | LOG | SimpleCycleDetector.java:208 | simple_cycle_detector.rs:41 | S | none |
| 25 | SkyFunctionEnvironment INFO "Synthetic errorInfo for %s" | LOG | SkyFunctionEnvironment.java:929 | evaluator.rs:7231 (commit_and_get_parents) | S | none |
| 26 | AbstractParallelEvaluator INFO "Child %s with IOException forced abort of %s" (census put it in blaze_sky_top build_view_test_case.rs:4104) | LOG | AbstractParallelEvaluator.java:681 | evaluator.rs:4355 (Evaluate.run) | S | none |
| 29 | Test-side copy of java.util.Random (JavaRandom: new, nextInt; seed TEST_RANDOM_SEED or 301) moves onto blaze_util::java_random::{Random, shuffle} (sweep's port, checked against a JDK record). Diff to root first, with a note on how the seed-301 sequence was checked unchanged. tests/model/generate.rs SplitMix64 is Blaze's own and stays (root 2026-12-23, last date read 18:21:20) | DEDUP | java/util/Random.java | blaze_skyframe src/tests/eager_invalidator_test.rs:376-~400 | S | low priority, after the rr2 steps |
| 30 | DirectExecutorService's ListeningExecutorService submit (and its listenable future), reached at RecursivePackageProviderBackedTargetPatternResolver.java:311 through the direct executor service passed at :220; comes with row 7's one listenable future; then blaze_sky_loading target_pattern_function.rs:9, :1024, :1073 (inline form) is a de-dup item for its owner (root 2026-12-23, last date read 22:00:40) | MISSING | Guava 33.5.0-jre MoreExecutors.newDirectExecutorService, ListeningExecutorService.submit; RecursivePackageProviderBackedTargetPatternResolver.java:220, :311 | concurrent/direct_executor_service.rs (after step 4) | M | row 7 |
| 31 | R-1 (review 2026-12-23-engine-exec-59 Part F; root withdrew the refusal's reason): WorkStealingThreadPoolExecutor (Bazel's own, 340 lines) over a thread factory, with its JUnit test WorkStealingThreadPoolExecutorTest (6 tests); the skip line at concurrent.rs:166 goes. User: QuiescingExecutorsImpl.java:157-160 (blaze_runtime, server-5). Plan to root first | MISSING | lib/concurrent/WorkStealingThreadPoolExecutor.java:1-340; WorkStealingThreadPoolExecutorTest | new concurrent/work_stealing_thread_pool_executor.rs; concurrent.rs:166 | M | rr2 steps 4b and 5 (rows 6, 7) |
| 32 | ThreadPoolExecutor's constructor check throws a bare IllegalArgumentException where JDK 25.0.1 throws messages (the setters' strings and "keepAliveTime must be non-negative"); record rows first (constructor rows in the record tool, with U-3's row; tool to root first), then a small step | TEXT | ThreadPoolExecutor.java:1255-1261 | concurrent/thread_pool_executor.rs (with_handler's check_argument!) | S | tool5 record (root's yes on the tool) |
| 33 | ThreadPoolExecutor.getTaskCount: called on a pool of this class at AsynchronousTreeDeleter.java:124 (service, :51, :68-69) | MISSING | ThreadPoolExecutor.getTaskCount; AsynchronousTreeDeleter.java:124 | concurrent/thread_pool_executor.rs | S | none |
| 34 | invokeAll on a ThreadPoolExecutor (AbstractExecutorService.invokeAll): FileSystemValueCheckerInferringAncestors.java:206 on Executors.newFixedThreadPool (:191); the ForkJoinPool callers are row 16 | MISSING | AbstractExecutorService.invokeAll; Executors.newFixedThreadPool; FileSystemValueCheckerInferringAncestors.java:191, :206 | concurrent/thread_pool_executor.rs (and Executors.newFixedThreadPool) | S | row 6 |
| 35 | Timed invokeAny (AbstractExecutorService.invokeAny/doInvokeAny with a timeout): StarlarkWasmModule.java:131 on Executors.newSingleThreadExecutor (:130) | MISSING | AbstractExecutorService.invokeAny; Executors.newSingleThreadExecutor; StarlarkWasmModule.java:130-134 | concurrent/thread_pool_executor.rs (and Executors.newSingleThreadExecutor) | M | row 6 |
| 36 | R-1's thread count: at the default --experimental_async_execution_max_concurrent_actions=5000 (BuildRequestOptions.java:83-92), WorkStealingThreadPoolExecutor's constructor starts all 5000 threads, here OS threads (Java: virtual): each reserves a stack (Rust default 2 MiB, committed lazily) and counts against the cgroup's pids.max, ulimit -u (RLIMIT_NPROC) and kernel.threads-max; no cap and no lazy start (root 22:16:53); listed for the user by root | DEVIATION | WorkStealingThreadPoolExecutor.java:89-107; QuiescingExecutorsImpl.java:157-160 | new concurrent/work_stealing_thread_pool_executor.rs (row 31) | S | row 31 |
| 37 | ThreadLocalRandom: one port, moved from blaze_remote remote_retrier.rs:166-200 into blaze_util concurrent/thread_local_random.rs, as the JDK 25.0.1 path: per-thread seed from the seeder (mixMurmur64), nextSeed adding (threadId << 1) + GOLDEN_GAMMA, mix32, next(bits), nextInt(bound) by Random.nextInt's algorithm, nextDouble() by Random.nextDouble (next(26), next(27)), nextDouble(bound) by RandomSupport.checkBound + boundedNextDouble. remote-9's copy differs from JDK 25: its nextSeed adds GAMMA only, its nextDouble is the older mix64 formula, and its bound text "bound must be positive" is the int text where JDK 25 throws "bound must be finite and positive" (and also refuses infinity). Texts from tool5's record rows. Own small step, remote-9's yes via root (root 22:35:13: first) | DEDUP | java/util/concurrent/ThreadLocalRandom.java:218, :138, :234, :463, :538, :548; Random.java:549, :691; RandomSupport.java:114-130, :639 | new concurrent/thread_local_random.rs; blaze_remote remote_retrier.rs:166-212 | S | tool5 record (root's yes on the tool) |
| 38 | Futures.getDone's panic text "Future was expected to be done: not done" (moves with row 7 from blaze_remote): the tail is Blaze's own where Guava appends the future's toString; text from tool5's futuresGetDone row, nothing from Guava's source | TEXT | Guava 33.5.0-jre Futures.getDone | blaze_remote util/listenable_future.rs:83 (after row 7: concurrent/listenable_future.rs) | S | tool5 record; row 7 |

#### Seen elsewhere (not my crates)

- blaze_runtime (server-5): bazel_modules.rs:2525 copies ExecutorUtil.interruptibleShutdown over its
  own BlockWaitingExecutor (DEDUP, server-5's row 61). It moves onto blaze_util once rows 5 and 6
  land (newCachedThreadPool and TPE submit for BlockWaitingModule.java:57-59, then
  interruptible_shutdown at BlockWaitingModule.java:84).
- Java callers of ExecutorUtil.interruptibleShutdown that must call blaze_util's once row 5 lands
  (DEDUP where the Rust site has its own wait, MISSING where there is none):
  - DynamicExecutionModule.java:286: blaze_runtime bazel_modules.rs / blaze_exec executor_setup.rs
    (no cite of :286 found).
  - BlockWaitingModule.java:84: blaze_runtime bazel_modules.rs:2566-2573 (the copy above).
  - ArtifactConflictFinder.java:109: blaze_sky_top artifact_conflict_finder.rs (no cite of :109
    found).
  - FileSystemValueCheckerInferringAncestors.java:208: blaze_sky_loading
    filesystem_value_checker_inferring_ancestors.rs (no cite of :208 found).
  - FilesystemValueChecker.java:286: blaze_sky_loading filesystem_value_checker.rs:517 (its
    comment says the check is not interruptible).
  - FilesystemValueChecker.java:726: blaze_sky_loading filesystem_value_checker.rs:674-679.
  - IncrementalPackageRoots.java:437: blaze_sky_top incremental_package_roots.rs (no cite of :437
    found).
  - IncrementalArtifactConflictFinder.java:312: blaze_sky_top
    incremental_artifact_conflict_finder.rs:220.
  - SkyframeExecutor.java:4305: blaze_sky_top skyframe_build_view.rs:972, :1031.
- blaze_remote (remote-9): util/thread_pool_executor.rs is a second port of ThreadPoolExecutor
  (RemoteModule.java:195, :597-600); it needs setCorePoolSize, setMaximumPoolSize and the getters
  from row 6 (allowCoreThreadTimeOut is in mine after row 2). DEDUP.
- blaze_exec (exec-6): sandbox/asynchronous_tree_deleter.rs keeps its own pool
  (AsynchronousTreeDeleter.java:69, :87); it needs setMaximumPoolSize from row 6. DEDUP.
- blaze_exec (exec-6): dynamic/branch.rs:127 `BranchFuture`, a private
  SettableFuture<ImmutableList<SpawnResult>> with FutureTask's run rule (:162 start_running,
  "FutureTask.run: nothing if it was cancelled", :646). DEDUP with rows 4 and 7.
- blaze_remote (remote-9): util/listenable_future.rs:125 `AbstractFuture<V>`, a port of Guava's
  AbstractFuture, under scoped_executor.rs:333 (`TrustedListenableFutureTask`) and
  task_deduplicator.rs. DEDUP with row 7 (one Guava AbstractFuture / SettableFuture).
- Thread-per-task callers that switch to row 3 in their owners' crates: SandboxHelpers.java:93-96,
  StarlarkBaseExternalContext.java:206-209 (also uses close, :237), DynamicExecutionModule.java:83-85,
  IncludeScanningModule.java:331-333.
- newSlackPool's caller IncludeScanningModule.java:346 and the include pool's TPE
  (IncludeScanningModule.java:337) go to test-port once rows 2 and 5 land.
- blaze_exec (exec-6): sandbox/asynchronous_tree_deleter.rs:30 keeps its own task count for
  AsynchronousTreeDeleter.java:124's getTaskCount; DEDUP once row 33 lands.
- blaze_sky_loading: filesystem_value_checker_inferring_ancestors.rs:5 processes the leaves on the
  calling thread where Java runs invokeAll on a fixed pool (FileSystemValueCheckerInferringAncestors.java:191,
  :206); DEDUP (its owner's row) once row 34 lands.
- blaze_repo_rules: starlark/wasm.rs:46, :526 run StarlarkWasmModule.java:130-134's timed invokeAny
  inline (wasmi fuel on the calling thread); DEDUP (its owner's row) once row 35 lands.
- blaze_remote (remote-9): remote_retrier.rs:166-200 `ThreadLocalRandom` moves to row 37.

#### Counts

30 rows.

Per kind: MISSING 16, LOG 6, TEXT 4, DEDUP 2, TEST 1, DEVIATION 1.

Per size: S 18, M 9, L 3.

## test-port (repo-tests-1)

Crates: blaze_rules includescanning (by grant), the test survey.

Source: `~/.cache/blaze/work/repo-tests-1/REMAINING.md`, sha256 `6fe1259d972f69d1e0babe7f92153939f776820c3a844973d543e82b2daa9463`.

### REMAINING: repo-tests-1 (test-port)

Bound to main a3ee185b (checkpoint 59). Sections (i) and (ii) read a `git archive a3ee185b crates`
export (~/.cache/blaze/work/repo-tests-1/remaining/tree), not the working tree. java-map was run on
that export at 19:00:20–19:00:45 (output ~/.cache/blaze/work/repo-tests-1/remaining/map; no
Cargo). Things that are done are not listed.

#### Owed work I hold

| # | Item | Kind | Java cite | Blaze file:line | Size | Waits on |
|---|---|---|---|---|---|---|
| 1 | (review IS-1, S3) Include pool in the scanner: the pool and `shouldShuffle` fields, IncludeVisitor on AbstractQueueVisitor (SHARED, FAIL_FAST, the include-scanning classifier), the two wrapper exceptions, `fileParseCache` as value futures with the retry loop, `sync` = awaitQuiescence (rr2 step 3) | MISSING | includescanning/LegacyIncludeScanner.java:446-451, :654-701, :756-871, :968-992; IncludeScannerSupplier.java:86-122 | crates/blaze_rules/src/includescanning/legacy_include_scanner.rs:129, :171, :597-700; cpp_include_scanning_context_impl.rs:64; mod.rs:28 (10 methods) | M | I3's rr2 steps 2 (SynchronousQueue), 1b, 3 (handler, keep-alive), 4 (newSlackPool, direct executor, SettableFuture<V>) |
| 2 | Pool lifecycle: `executorCreated` makes the pool (slack pool, reuse pool, direct executor), `executionPhaseEnding` shuts the reuse pool down; the stale mod.rs:82 note goes (rr2 step 4) | MISSING | includescanning/IncludeScanningModule.java:250, :315-322, :324-364 | crates/blaze_rules/src/includescanning/mod.rs:82-98; call sites crates/blaze_runtime/src/commands/build.rs:2554, :3432 and crates/blaze_sky_top/src/execution_phase.rs:300 | M | item 1; server-5 (blaze_runtime) and Analysis 2 (blaze_sky_top) for the call sites, through root |
| 3 | (review IS-1, S3) Shuffle each file's inclusions with the shared `Random(88)` (`blaze_util::java_random`, landed) | MISSING | includescanning/LegacyIncludeScanner.java:451, :819-827; IncludeScanningModule.java:372-376 | crates/blaze_rules/src/includescanning/legacy_include_scanner.rs `process` (the inclusions loop) | S | item 1 (lands in the same step) |
| 4 | blaze_only_ tests of the pool: pooled visit equals direct visit; error priority (LostInputs first); one parse per file across scanners, with a retry after a failed owner; shuffle against the java-random record; reuse pool shut down and remade; collect names the smallest offending header | TEST | (no JUnit test at the pin; CppIncludeScanningContextImplTest is ported) | crates/blaze_rules/src/includescanning/legacy_include_scanner.rs `mod tests`; cpp_include_scanning_context_impl.rs | S | items 1-2 |
| 5 | "illegal absolute path to include file" names the first header in scan order; Java names the first in ConcurrentHashMap order of Artifact.hashCode. Ruled: text-only deviation; step 3 picks the smallest exec path, which still differs from Java | DEVIATION | includescanning/CppIncludeScanningContextImpl.java:68, :174-216; actions/Artifact.java:701 | crates/blaze_rules/src/includescanning/cpp_include_scanning_context_impl.rs:277 | S | item 1 |
| 6 | A task's error ends the walk at once; Java's FAIL_FAST visitor saves the most severe error and throws it at sync (differs only when a calling frame raises a second error) | DEVIATION | concurrent/AbstractQueueVisitor.java:343-379, :428-433, :488-491; LegacyIncludeScanner.java:756-768 | crates/blaze_rules/src/includescanning/legacy_include_scanner.rs:665 | S | item 1 (removed in that step) |
| 7 | (review R-1, Part F) Under `--experimental_async_execution` (refusal withdrawn; the not-ported row of 2026-12-12 is now a recorded deviation with the port owed): the thread-per-task include pool and `shouldShuffle` false | MISSING | includescanning/IncludeScanningModule.java:327-333, :372-376 | crates/blaze_rules/src/includescanning/mod.rs (step 4's `executor_created`); today crates/blaze_runtime/src/commands/build.rs:2004 | S | item 1; I3's rr2 step 1b (thread-per-task executor); the dispatcher's refusal lifted by its owner |
| 8 | No test reaches the gcno wrong-type bug report (it needs an executed compile spawn with a coverage gcno output of the wrong type); on root's unreached list | TEST | rules/cpp/CppCompileAction.java:1899-1901 | crates/blaze_rules/src/cpp/cpp_compile_action.rs:2675 | M | nothing |
| 10 | (review IS-2, S2) The discovered inputs are returned in scan order (`IndexSet`); Java returns them in the hash order of a concurrent hash set. The only reader is CppCompileAction.findUsedHeaders, which sorts them by exec path (CppCompileAction.java:585-591; cpp_compile_action.rs:1868) before they become a nested set, so no output was found that shows it. The PORT note on that file gets the order of the list itself and its reader in my next step on the file | DEVIATION | includescanning/CppIncludeScanningContextImpl.java:68, :174-216 | crates/blaze_rules/src/includescanning/cpp_include_scanning_context_impl.rs:255-300 (note at :277-281) | S | item 1 (same step on that file) |
| 9 | Final java-map run giving the "after" unmarked counts for today's comment-only landings (cmdline, rules, collect, bzlmod_model, server, repo_rules, build_config, packages) | STEP | - | ~/.cache/blaze/work/repo-tests-1/cov-before (before counts) | S | server-5: the `BlazeWorkspace.createPackageLocatorIfVirtual` skip line in crates/blaze_runtime/src/command_environment.rs |
| 11 | `executionPhaseEnding` is never called today. The re-cut step 3 wires it: exec-6's blaze_buildtool hunk (the required trait method, `PreparedExecution::execution_phase_ending` and `shutdown`), sky_top's listener forwards it, build.rs calls the ending loop before the ExecutionFinishedEvent and `shutdown()` on the path without Skymeld, and cquery/aquery call `shutdown()` before stopRequest. Open until that step lands | WIRED IN STEP | exec/ExecutorLifecycleListener.java:55; buildtool/ExecutionTool.java:243, :592; buildtool/BuildTool.java:587-590, :673 | crates/blaze_buildtool/src/buildtool/execution_tool.rs:669; crates/blaze_sky_top/src/execution_phase.rs:386-408; crates/blaze_runtime/src/commands/{build,cquery,aquery}.rs | S | step 3 landed |
| 12 | `actionExecutionContext.getThreadStateReceiverForMetrics().started()` around each include-scanning task is not called. Closed: in Bazel the receiver is always `ThreadStateReceiver.NULL_INSTANCE` (no caller of `WorkspaceBuilder.setSkyKeyStateReceiver`), whose `started()` does nothing; exec-6 rewrites the skip reason at action_execution_context.rs:101 to say so, and `IncludeVisitor::execute`'s comment points at it (root, 2026-12-24 01:11) | CLOSED | includescanning/LegacyIncludeScanner.java:859, :955; actions/ActionExecutionContext.java:533 | crates/blaze_exec/src/exec/action_execution_context.rs:101 (skip line); legacy_include_scanner.rs `IncludeVisitor::execute` | S | blaze_exec's owner |
| 13 | The PORT note on findUsedHeaders' UncheckedIOException branch. Closed: the re-cut step 3 replaces cpp_compile_action.rs:1858-1860 with root's text (the two throwers are inside the visitor's tasks; sync unwraps to the IOException, reported as an ExecException) | CLOSED | rules/cpp/CppCompileAction.java:590-594; includescanning/LegacyIncludeScanner.java:762-763, :862, :958 | crates/blaze_rules/src/cpp/cpp_compile_action.rs:1858-1860 | S | step 3 landed |
| 14 | (TEST) No test sees build.rs, cquery.rs or aquery.rs call the two ending loops (the ending loop before the ExecutionFinishedEvent, `shutdown()` on the path without Skymeld and before cquery/aquery's stopRequest): no blaze_runtime test reaches a listener. Seen only by a build that ends with `--experimental_reuse_include_scanning_threads` (the pool's threads are gone after the command). exec-6's recording-listener test covers the two loops themselves | TEST | buildtool/ExecutionTool.java:243, :592; buildtool/BuildTool.java:587-590, :673 | crates/blaze_runtime/src/commands/build.rs (ending calls), cquery.rs and aquery.rs (`stop_request`) | S | root's suite, or a runtime test harness that runs a build |
| 15 | (review N2, S2 masked) `AwaitTasksOnExit::drop` ends the server with `std::process::abort()` after one stderr line if a handle on the visitor's state outlives the tasks: no bug report, no crash text to the client, no exit code. Java has no such path: a task holds what it reads by reference, so nothing can outlive it. The nearest Java handling of an impossible state is an unchecked exception that reaches `BugReport.handleCrash` (BugReport.java:244, :257): it logs, sends the bug report, prints the crash to the client and halts with the crash's exit code. A port needs a crash entry that blaze_rules can reach (blaze_util `bug_report` has no handleCrash; blaze_runtime's `BugReport::handle_crash` is above blaze_rules) and that never returns or unwinds, because the scanner's borrowed state must not be read again. Call it in place of the abort | DEVIATION | bugreport/BugReport.java:244, :257 | crates/blaze_rules/src/includescanning/legacy_include_scanner.rs `AwaitTasksOnExit::drop` (after step 3) | S | step 3 landed; a crash hook below blaze_runtime (owner of blaze_util) |

Status 2026-12-24 01:23:21: re-cut of step 3 for the STOP's findings drafted (~/.cache/blaze/work/repo-tests-1/reports/2026-12-24-rr2-step3-recut.md), not run; rows 12 and 13 closed by it, row 11 wired in it, row 14 added. Earlier status 2026-12-24 00:41:20 (rr2 step 3 drafted, ~/.cache/blaze/work/repo-tests-1/cdiff/rr2s3/step3.diff, not run yet): when it lands it closes items 2 (except the calls, item 11), 3, 4 (except one parse per file across scanners, which needs row 7's future), 5, 6, 7 (the branch is ported and unreachable while the dispatcher refuses the flag) and 10 (its note), and item 1 except `fileParseCache` as value futures with the retry loop, which waits on I3's row 7 (ListenableFuture with set and setException).

Handed to other owners and not counted here: the survey's PART/MISSING rows
(unmarked-1223/summary.md: AspectsList.equals and getBzlKeyToken to server-5's area,
Profiler.guessThreadPrefix/borrowLane to the profiler owner, closeNow to sweep). getTestCrashLogger,
ExternalFilesHelper.createForTesting and warnIfUsingUnusupportedEncoding have landed.

Unmarked residue in the crates of today's comment-only work (java-map at a3ee185b, non-abstract
methods with no marker in PORTED/PARTIAL files; rows of 11+ lines were surveyed, the rest were not
read one by one, so they are not counted as items above): blaze_packages 413, blaze_build_config
112, blaze_rules 108, blaze_repo_rules 108, blaze_cmdline 48, blaze_bzlmod_model 47,
blaze_collect 18, blaze_server 9 (total 863).

#### (i) Java classes with no port and no row in docs/not-ported.md

Scope: src/main/java/com/google/devtools/build, files java-map marks UNTOUCHED (no marker at
all), 334 files. "No row" means the class's simple name (word match) and its path appear nowhere
in docs/not-ported.md at a3ee185b. java-map's own scope rules are not rows.

java-map reason NEEDED (no scope rule matched), no row: 127 classes, 12,412 lines. Per package:

| Java package | classes | lines |
|---|---|---|
| com.google.devtools.build.lib.skyframe.serialization | 84 | 7005 |
| com.google.devtools.build.lib.skyframe.serialization.analysis | 28 | 3825 |
| com.google.devtools.build.lib.collect.nestedset | 4 | 429 |
| com.google.devtools.build.lib.skyframe | 4 | 235 |
| com.google.devtools.build.lib.packages | 2 | 221 |
| com.google.devtools.build.lib.skyframe.serialization.strings | 2 | 55 |
| com.google.devtools.build.lib.actions | 1 | 451 |
| com.google.devtools.build.lib.rules.cpp | 1 | 127 |
| com.google.devtools.build.lib.collect | 1 | 64 |

The ten largest: serialization/analysis/FileDependencySerializer (669 lines),
serialization/analysis/FileDependencyDeserializer (530), serialization/SharedValueDeserializationContext
(471), actions/ArtifactCodecs (451), serialization/SharedValueSerializationContext (397),
serialization/analysis/SelectedEntrySerializer (383), serialization/analysis/FrontierSerializer (359),
serialization/ObjectCodecRegistry (359), serialization/DynamicCodec (357),
serialization/ArrayProcessor (330).

Reading: all 127 are Skyframe value serialization or a codec of it (the 13 outside the
serialization packages are ArtifactCodecs, IterableCodecs, NestedArrayCodec,
NestedSetCodecTestUtils, NestedSetSerializationCache, NestedSetStore, RuleCodec, RuleDataCodec,
HeaderInfoCodec, AbstractNestedFileOpNodes, FileOpNodeOrFuture, SkyValueRetrieverUtils,
TreeArtifactValueCodec). The package-level row docs/not-ported.md:42 (remote analysis caching:
"Skyframe value serialization and the frontier", out of scope by the ruling of 2026-11-19) covers
them, but no row names them, and java-map has no scope rule for the serialization packages, so
it reports them as NEEDED. No NEEDED class outside serialization is without a row.

Untouched with no row under one of java-map's scope rules (recorded decisions, not rows):
GENERATED_OR_TRIVIAL 64 classes (554 lines), OUT_OF_SCOPE_BY_CONTRACT 50 (4788), JVM_ONLY 29
(3715), TEST_SUPPORT 14 (1186), OUT_OF_SCOPE_OS 10 (968). With a row: 40 more files (NEEDED 3,
JVM_ONLY 5, OUT_OF_SCOPE_BY_CONTRACT 9, OUT_OF_SCOPE_OS 14, TEST_SUPPORT 9).

#### (ii) #[ignore] tests in crates/ at a3ee185b, by what the reason says

229 attributes of the form `#[ignore = "…"]`. Five more matches of `#[ignore]` sit inside
`//!` comments and are not tests. Grouping is by the reason's own words. "owed" groups name work
still to do; "not applicable" groups cite a ruling or a row.

| what the reason says | tests | crates |
|---|---|---|
| not applicable: serialization | 46 | blaze_collect 13, blaze_actions 7, blaze_vfs 7, blaze_build_config 6, blaze_analysis 3, blaze_cmdline 3, blaze_optdefs 2, blaze_starlarkdebug 2, blaze_packages 1, blaze_sky_exec 1, blaze_sky_top 1 |
| not applicable: jvm | 39 | blaze_runtime 12, blaze_remote 7, blaze_options 5, blaze_packages 5, blaze_actions 3, blaze_repo_fetch 2, blaze_sky_top 2, blaze_build_config 1, blaze_shell 1, blaze_vfs 1 |
| owed: test-harness capability ("needs …": a mock action graph on the executor 17, rule sets as objects with requires() 10, and 12 single harness gaps) | 39 | blaze_runtime 23, blaze_build_config 10, blaze_sky_top 3, blaze 2, blaze_repo_rules 1 |
| not applicable: dead at the pin | 23 | blaze_sky_exec 11, blaze_exec 8, blaze_actions 4 |
| not applicable: java-ignored | 20 | blaze_sky_exec 6, blaze_repo_fetch 3, blaze_bep 2, blaze_bzlmod_model 2, blaze_runtime 2, blaze_sky_top 2, blaze_skyframe 2, blaze_buildtool_testing 1 |
| owed: Skyframe restarts, dependOnFuture, partial reevaluation, blocking-engine stages 0b/5/7, ConcurrentSkyFunctionEnvironment | 20 | blaze_skyframe 15, blaze_sky_exec 3, blaze_bzlmod 1, blaze_sky_loading 1 |
| not applicable: windows | 15 | blaze_runtime 5, blaze_vfs 4, blaze_client 2, blaze_exec 2, blaze_bzlmod_model 1, blaze_options 1 |
| not applicable: no Bazel caller | 9 | blaze_protos 9 |
| environment: needs a server, Bazel's remote worker or a manual run (run with --ignored) | 3 | blaze 2, blaze_client 1 |
| not applicable: root's ruling 2026-12-13 | 3 | blaze_vfs 2, blaze_sky_top 1 |
| Java @Ignore at the pin (bazel issue 22453) | 2 | blaze_build_config 2 |
| not applicable: other | 2 | blaze_client 1, blaze_repo_fetch 1 |
| environment: needs TEST_TMPDIR at process start | 1 | blaze_sky_top 1 |
| flaky: not stable (deadline under load, cause not found) | 1 | blaze 1 |
| not applicable: docs/not-ported.md (StarlarkSemantics value) | 1 | blaze_optdefs 1 |
| not applicable: google | 1 | blaze_runtime 1 |
| not applicable: jdk-internal | 1 | blaze_exec 1 |
| not applicable: no full-GC events | 1 | blaze_sky_top 1 |
| not applicable: storage form | 1 | blaze_packages 1 |
| owed: test body not ported (needs ActionsTestUtil.predecessorClosureOf) | 1 | blaze_sky_top 1 |
| total | 229 | |

Owed in total: 60 (harness 39, Skyframe restarts and engine stages 20, body 1). Not applicable: 162.
Environment, Java-ignored and flaky: 7.

#### Counts (owed work I hold, table above)

| Kind | Items |
|---|---|
| MISSING | 4 |
| LOG | 0 |
| TEST | 2 |
| DEDUP | 0 |
| TEXT | 0 |
| DEVIATION | 3 |
| STEP | 1 |
| total | 10 |

| Size | Items |
|---|---|
| S | 7 |
| M | 3 |
| L | 0 |
