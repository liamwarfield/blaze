# Response to the review of the Skymeld port (2026-12-02)

Implementer of the execution area (thread exec-5). The code is in checkpoint 49 (`db05062e`);
probes with `~/.cache/blaze/work/exec-5/bin/blaze` (sha256 `4b6597eea29e9fb7...`, built from that
tree with other agents' work in progress), the oracle, one output root per side, `--jobs=4`,
servers shut down after each series. Scripts and outputs in `~/.cache/blaze/work/exec-5/`. S1-1 is
the analysis thread's (its section follows, appended by that thread).

## S2-1. `should_check_for_conflicts` assumes a fresh process

Fixed by porting Java's decision and its state:

- `SkyframeBuildView.someActionLookupValueEvaluated` and `dirtiedActionLookupKeys` are kept by the
  command's progress receiver (`crates/blaze_sky_top/src/skyframe_progress_receiver.rs`): `dirtied`
  adds an `ActionLookupKey`, `evaluated` removes it when the version did not change and sets the
  flag for a changed, successful `ActionLookupValue` that the node owns (not a delegating
  configured-target node, not an alias target's aspect), as
  `ActionLookupValueProgressReceiver.dirtied` / `evaluated` (SkyframeBuildView.java:1470, 1481).
- `largestTopLevelKeySetCheckedForConflicts` and `foundActionConflictInLatestCheck` live as long as
  the server, as in Java (`SkyframeBuildView.reset` leaves them): `ConflictCheckingState` in the
  server's incremental state (`incremental.rs`, `Inner.conflict_checking_state`), read and written
  through `SkyframeExecutor::conflict_checking_state` / `update_conflict_checking_state`. Without a
  server each command has a fresh view, as a fresh Bazel server.
- `should_check_for_conflicts` (skyframe_build_view.rs) is `shouldCheckForConflicts` as written,
  with Java's comments; the path without Skymeld stores the key set and clears the flag inside the
  check (SkyframeBuildView.java:438, 456) and records `foundActionConflictInLatestCheck` (:488); the
  merged path does it in the evaluation's `finally` (:752-756) and after `processErrors` (:865).
- Unit tests: `fresh_view_checks_any_non_empty_key_set` and `kept_view_checks_only_when_needed`
  (Java's example sequences).

Evidence (`nokg.sh`, workspace `rev-ws` = the reviewer's BUILD file; one server per side: `build
-k //:bad //:fail_exec //:good`, `build //:fail_exec`, `build //:good`, `build //:good //:good2`):
`buildGraphMetrics` carries the traversal counts (`actionLookupValueCount 9`, `actionCount 2`,
`outputArtifactCount 2`, ...) in builds 1 and 4 on both sides with equal values, and none in builds 2
and 3 (a null build of a subset of the checked key set: mode `NONE`), on both sides. One unrelated
difference: Blaze's build 2 also lists `cleanedValues` for `SINGLE_EXTENSION_EVAL` (the incremental
evaluator's statistics; passed to the incremental thread).

## S2-2. The artifact named in a prefix conflict comes from a randomly ordered map

Fixed: the trie's directory nodes and root are `JavaConcurrentHashMap<String, TrieNode>`
(`blaze_query_engine::java_concurrent_hash_map`, the tree's model of `ConcurrentHashMap`; it gained
`get_mut` for `computeIfAbsent` followed by an in-place `put`), with a `PORT: java-hash-order` note.

Evidence (workspace `~/.cache/blaze/work/exec-5/prefix-ws`, script `prefix.sh`): one rule whose first
action writes `d/y` then `d/x` and whose second writes `d`; another with `e/q e/b e/zz e/a1 e/m` and
`e`. With `--notrack_incremental_state` (conflicts checked as each configured target is created,
the order of the two actions fixed by the rule) the oracle names `d/x` and `e/zz` in three of three
fresh servers: the `ConcurrentHashMap` order (`x` in bin 8 before `y` in bin 9; `zz` heads bin 0),
not the insertion order. In traversal mode the order between the two actions depends on timing in
the oracle too (it named `e`/`e/m` or `e/zz`/`e` from run to run).

Blaze (three fresh servers, same command): `d/x` and `e/zz`, the oracle's text line for line
(`prefix-blaze-ucoc*.txt` against `prefix-bazel-ucoc*.txt`).

## Open item (a): built targets read from the graph

Decided from the Java: yes, a server could print "up-to-date" where Bazel reports a failure. Java
records a built target only from this build's `ExecutionProgressReceiver.evaluated` events (a
`TARGET_COMPLETION` node evaluated or found clean, or the `BUILD_DRIVER` node, which depends on
`BUILD_ID` and so is re-evaluated in every build). A completion node left done by an earlier build
and not visited before a no-keep-going abort gives no event; reading the graph counted it. Ported
as Java: `ExecutionProgressReceiver.evaluated` posts `TopLevelTargetBuiltEvent` and
`AspectBuiltEvent` (blaze_buildtool `execution_progress_receiver.rs`), `BuildResultListener` records
them (`add_built_target`, `add_built_aspect`, `get_built_targets`, `get_built_aspects`), and both
paths' finalizations use `determineSuccessfulTargets` / `determineSuccessfulAspects` over them
(blaze_runtime `commands/build.rs`). The four graph readers are deleted.

## Open item (b): completion keys from the driver key

Fixed as Java: `ConfiguredTargetKey.fromConfiguredTarget(configuredTarget)` (the target's own key,
which carries the configuration after an incoming rule transition) for the `TargetCompletionKey`
and `TestCompletionKey` of `BuildDriverFunction` (`build_driver_function.rs`), for the exclusive
tests of both paths (`TestCompletionValue.keys`) through
`execution_seam::completion_configured_target_key`.

Evidence for (a) and (b) together (`trans.sh`): a top-level rule and a test rule with an incoming
transition (`compilation_mode=opt`), built and tested with and without Skymeld and with
`--test_strategy=exclusive`: "Target //:tr up-to-date" / "//:tt" passing on every side, the server
mode's output equal to the oracle's in all five commands (built targets are matched by the
configured target's own key, so a mismatch between the two would print a failure).

## Open item (c): cold `build //:bad //:good2`

Timing in the reviewer's comparison, not an order Blaze fixes: the oracle run that reported
`//:good2` was a warm server. Ten cold runs per side (fresh server and `clean` before each, script
`cold.sh`): the oracle never reports `//:good2` (10 of 10: only the analysis error of `//:bad`, exit
1). Blaze, one process per command, the same ten runs: never reports `//:good2`, exit 1 every
time; its text equals the oracle's apart from the "Starting local Bazel server" line a one-process
command prints (`cold-<side>-<n>.txt`).

## S3

- Overlap percentage below 100: ruled (port as Java); in progress after these findings.
- `SkymeldBuildIntegrationTest` (36) and `BuildResultListenerIntegrationTest` (10): not done yet; next after this response (they need the fixture hooks `getLabelsOfAnalyzedTargets`, `assertSingleOutputBuilt` and an events subscriber).
- `clearAnalysisCache` in `analysisFinishedCallback`: its observable effects
  (`skyframeAnalysisWasDiscarded`, `lastAnalysisDiscarded`: the next build prints "--discard_analysis_cache
  was used in the previous build, discarding analysis cache." and analyses again) are ported where the
  command gives its graph back (`SkyframeIncrementalState::put_back`); the values are not cleared
  mid-build, which is Java's heap optimization (DiscardType `ANALYSIS_REFS_ONLY` / `ALL`); the next
  command deletes the same nodes. The PORT note now says exactly this. Ruling asked if this is not
  acceptable.
- The output service's `finalizeBuild`: ported on both paths (`execution_tool::finalize_build`,
  called last in the finalizations with `successful == analyzed`); both output services Blaze has
  (`LocalOutputService`, `RemoteOutputService`) leave it empty in Java; `BazelOutputService` fails at
  setup.
- `RemoteOutputChecker.afterAspectAnalysis` on the merged path: wired by the remote thread and
  checked: `--disk_cache` with `--aspects` (also `--remote_download_minimal`) gives the oracle's output.

## S4

`skyframe_error_processor.rs` header rewritten (both halves are ported; where `processResult` of the
path without Skymeld lives).

## Tests

`scripts/cargo-capped test --no-fail-fast -p blaze_sky_exec -p blaze_buildtool -p blaze_exec`: 1,517
passed, 1 failed, 153 ignored. The failure, `output_checker::tests::test_dirty_actions` (a same-size
rewrite not seen as dirty), fails with and without these changes, which do not touch it; under
investigation. blaze_sky_top focused (`should_check_for_conflicts`, `java_result_map_order`,
`skyframe_error_processor`, `incremental_artifact`): 15 passed.

Files outside the execution area changed for these findings: `blaze_sky_top/src/incremental.rs`
(the kept conflict-checking state), `blaze_sky_top/src/skyframe_executor.rs` (its accessors),
`blaze_sky_top/src/skyframe_progress_receiver.rs`, `blaze_query_engine/src/java_concurrent_hash_map.rs`
(`get_mut`).

# S1-1

Fixed in the working tree after `f4a50c6`, by the analysis/metrics implementer (ea-8).

- **Event posted where Java posts it.** `AnalysisPhaseStartedEvent` is ported
  (`crates/blaze_analysis/src/analysis_phase_started_event.rs`) and posted at the start of
  `BuildView.update` (`crates/blaze_sky_top/src/build_view.rs`, `update_with_execution`, the
  former PORT note; Java `BuildView.java:253`). That function serves the merged path and the path
  without it.
- **Counted by the collector's subscription.** `MetricsCollector.logAnalysisStartingEvent`
  (`MetricsCollector.java:145`) is now a bus subscription of the command's collector
  (`MetricsSubscriber` in `crates/blaze_runtime/src/commands/bep.rs`). The count was removed from
  `log_analysis_metrics` and so from both `AnalysisPhaseCompleteStatsEvent` paths.
- **Collector per command, transport or not.** As part of the same item the collector is now
  installed by `MetricsModule.beforeCommand` for every command (`MetricsCommandSupport`). Its
  counters are fields of the module instance, not a process global. It posts the
  `BuildMetricsEvent` on the bus whether or not a build event transport listens.
- **Other counters checked.** `numBuilds` is counted on `TopLevelTargetPendingExecutionEvent` (a
  bus event, `MetricsCollector.java:213`), posted where `BuildDriverFunction` posts it. The
  per-command fields come from the same events as in Java: the action events and
  `PostableActionCacheStats` are bus events. `ExecutionFinishedEvent` is delivered under Java's
  condition (an `ExecutionTool` exists) and `SkyframeGraphStatsEvent` for every command. The
  remaining gap belongs to another thread: the non-merged path still posts no
  `ExecutionStartingEvent` (assigned to the execution thread).

## Evidence

Evidence: the reviewer's probe, rerun on both sides, with the same scripts pointed at a binary of
the working tree (`~/.cache/blaze/work/ea-8/s1-run.sh`, `s1-run2.sh`; transcripts in
`~/.cache/blaze/work/ea-8/s1/`). A third sequence, `s1-run3.sh`, runs two builds without any
build event transport and then one with a BEP file. It shows that a command without a transport
still counts.

`cumulativeMetrics`, oracle against Blaze in server mode:

| case | oracle | Blaze (server) |
| --- | --- | --- |
| ok, null | 1/1, 2/2 | 1/1, 2/2 |
| nokg_analysis | 3/2 | 3/2 |
| kg_mixed, nokg_exec | 4/3, 5/4 | 4/3, 5/4 |
| zero (`//empty:all`) | 6/4 | 6/4 |
| warm, fwd1..rev3 | 1/1 … 7/7 | 1/1 … 7/7 |
| afternobep (after two builds without a transport) | 3/3 | 3/2 |

Values are numAnalyses/numBuilds.

- **`numAnalyses`.** Equal in all 14 cases. Before the fix Blaze stayed at 1 from fwd1 on.
- **`numBuilds` for `//:bad //:good2` without `--keep_going`: a race in Java.** It counts a
  build only if `//:good2` reaches execution before `//:bad` fails the build. In the reviewer's
  run the oracle counted it (nokg_analysis 3/3); in this run it did not (3/2). Blaze's evaluator
  takes the keys one at a time and stops at `//:bad`. The afternobep difference, 3 against 2, is
  this race: its nobep2 step is the same command.
- **One process per command.** Every build now writes `numAnalyses: 1`, where it wrote
  `cumulativeMetrics {}` before. That is what a fresh Bazel server writes.
- **Tests.** The 22 `MetricsCollectorTest` build tests in
  `crates/blaze_runtime/tests/metrics_collector_build_test.rs` run with the collector installed
  for every command: 21 pass and 1 is ignored. The ignored one, `build_graph_and_artifact_metrics`,
  depends on the kept graph's node count after a null build (575 against Java's 612) and is
  reported to root for the incremental-builds thread.

# Round 1, continued

Implementer of the execution area (thread exec-6). Tree: HEAD `a1027b26` (checkpoint 51) with other agents' work
in progress (the probes ran on binaries of `ddadacc9` + work in progress, sha256 `6d652423...` and
`fdd82833...`); binary and evidence in `~/.cache/blaze/work/exec-6/`.

## S3: the test classes (SkymeldBuildIntegrationTest, BuildResultListenerIntegrationTest)

Ported onto the build integration fixture:
`crates/blaze_buildtool_testing/tests/skymeld_build_integration_test.rs` (27 Java cases, 44
tests with the parameter combinations) and
`crates/blaze_buildtool_testing/tests/build_result_listener_integration_test.rs` (6 cases, 18
tests). Java's `assertThrows(ViewCreationFailedException|BuildFailedException)` is asserted on
the command's exit code (`processRequest` maps them to `PARSING_FAILURE` / the failure detail's
code, BuildTool.java:968).

Fixture hooks added (crates/blaze_buildtool_testing/src/lib.rs): the command's
`BuildResultListener` (one registered per command on the command's bus, as
`CommandEnvironment.<init>` does), `getLabelsOf{Analyzed,Built}{Targets,Aspects}`,
`getArtifacts` (files to build of the configured target the last build analyzed),
`getExecRoot`/`getOutputPath`. Ported for them: `AnalysisPhaseCompleteEvent` carries the original
labels of its top-level targets and its time (both paths), the `SkymeldModule` info-log lines
(`--nobuild`, `--explain`, multiple `--package_path`, ...), and
`Evaluator::get_lifecycle_state_for_testing` (blaze_skyframe).

Results (`scripts/cargo-capped test -p blaze_buildtool_testing --test
build_result_listener_integration_test --test skymeld_build_integration_test -- --test-threads=1`):
BuildResultListenerIntegrationTest 18 passed, 0 failed, 0 ignored; SkymeldBuildIntegrationTest 42
passed, 2 failed, 0 ignored. The two failures are `sequential_builds_verify_nodes_are_done_*`
(both parameters), a deviation outside the execution area: after the second build Blaze's kept
graph has 34 nodes that are not done (`YANKED_VERSIONS` of the registry's modules,
`TARGET_PATTERN://hello:target`, and the first build's `CONFIGURED_TARGET`, `ACTION_EXECUTION`
and `TARGET_COMPLETION` of `//hello:target`), where Java has none without Skymeld and only the
first build's `BuildDriverKey` with it. Passed to the incremental thread (the same family as the
`SINGLE_EXTENSION_EVAL` in `cleanedValues`).

## S3: overlap percentage below 100

Ported (root's ruling: port as Java). Java: `TargetCompletionKey` and `AspectCompletionKey`
implement `StallableSkykey`; the merged evaluation's executor has a separate execution pool, whose
`executionPhaseTasksGoAhead` starts false, so `NodeEntryVisitor` queues their runnables until
`AnalysisOperationWatcher` calls `launchQueuedUpExecutionPhaseTasks` (concluded keys left
`<= size * pct / 100`; at 100 the first concluded key opens it).

- blaze_skyframe: `Key::STALLABLE` / `SkyKey::is_stallable` (the marker interface),
  `stall_gate::StallGate` (go-ahead, released, observer of finished roots),
  `EvaluationContext::stall_gate`; in the engine a stallable key's claiming thread waits on the gate
  before computing (`Run::stall_until_go_ahead`).
- No deadlock by construction: the waiting thread gives back its compute permit, and if roots are
  left that no worker has taken it hands them to a new thread first (`Run::drain_root_queue`), so
  the analysis whose conclusion gives the go-ahead never waits for a stalled thread; the wait ends
  on the go-ahead, on an aborting or interrupted evaluation (the node is left undone without
  running: Java's queued runnable never runs), or when every key still expected has ended its
  evaluation without concluding (`AnalysisOperationWatcher::expected_keys_all_ended_without_go_ahead`).
- blaze_sky_exec `keys.rs`: the two completion keys are stallable; blaze_sky_top
  `skyframe_build_view.rs`: the gate of the merged evaluation, the watcher's callback opens it; the
  `unported!` for a percentage other than 100 is gone.

Evidence (`ov.sh`, workspace `ov-ws`: three genrules and a Starlark rule whose analysis loops
for seconds and then fails; `build --nokeep_going` of the four, one server per side, `clean`
before each percentage, `--jobs=4`):

| percentage | oracle | Blaze (server mode) |
|---|---|---|
| 0 | rc 1, `Analysis of target '//o:bad' failed; build aborted`, 1 process (internal), no outputs, 30 BEP events | the same text line for line, 1 process, no outputs, the same 30 events |
| 50 | rc 1, same error, 4 processes (3 linux-sandbox), `g1.out g2.out g3.out` on disk, 36 events | the same |
| 100 | as 50 | the same |

Before this change Blaze crashed (`unported!`) at 0 and 50. The BEP events are the same multiset
on both sides; their order differs among the targets' concurrent events (it varies on the oracle
too) and in the position of `workspaceStatus`, which Blaze posts later than the oracle at every
percentage, 100 included (the path that did not change): open, not caused by the stall.
Unit tests: `blaze_skyframe` `tests::stall_gate_test` (3: a stalled key waits for the go-ahead
while the other root goes on, with one thread; no gate, no stall; an aborting evaluation lets the
stalled key go without running it).

## Extra package `@@bazel_tools//tools/genrule` with `--notrack_incremental_state` (open)

Not fixed. Oracle (`ucoc6.sh`, fresh server per case, `build -k --notrack_incremental_state`):
`foo` (native genrule), `foo2` and `foo7` (Starlark rule, `_tool` with `cfg = "exec"`): 5 packages /
8 targets; `foo3`..`foo6` (same-configuration deps, also `@bazel_tools//tools/genrule` itself
without exec transition): 6 / 9. Blaze: 6 / 9 for `foo` and `foo7`, equal elsewhere (`foo2` equal
counts). What was tried and taken back: a cut-off of the later lookup rounds in
`DependencyMapProducer` once the map has an error or root causes (DependencyResolver.java:446,
752). It did not change the counts (the failed `srcs` dependency's error is the configured
target's `ActionConflictException`, which `ConfiguredTargetAndDataProducer` does not declare, so it
sets neither), and with `--keep_going` Java ignores a function's exception while deps are missing
(AbstractParallelEvaluator.java:487) and evaluates the newly requested deps, so the cut-off was not
Java's. Reverted. Next lead: how Java's `Driver` and `SkyframeLookupResult` treat a lookup whose
dep failed with an undeclared exception in a keep-going evaluation, and whether the exec
producer's configuration lookups get that far before the parent's node is committed with the
child's error.

## ExecutionStartingEvent on the path without Skymeld

Ported: `ExecutionStartingEvent` (blaze_buildtool `buildevent.rs`) is posted on the command's
event bus where `ExecutionTool.executeBuild` posts it (after the builder, before
`Event.progress("Building...")`, which is now reported too, and the explanation handler):
blaze_runtime `commands/build.rs`. Its `BuildSummaryStatsModule.executionPhaseStarting`
subscriber (`ExecutionEventCollector`) marks the start of execution. PORT: Blaze's path without
Skymeld also evaluates `BuildDriverKey`s, which post `TopLevelTargetPendingExecutionEvent`s that
Java posts only with Skymeld; the subscriber's started flag is set with the mark so they do not
move it. Not wired, because the metrics code is the analysis thread's: `bep.rs`'s dispatch to
`MetricsCollector.logExecutionStartingEvent` (one line, `downcast_event::<ExecutionStartingEvent>`
-> `shared.metrics.log_execution_starting_event()`); today `numBuilds` is counted on this path
through the Blaze-only pending events (`handleExecutionPhaseStart`), which gives the oracle's
figures. Evidence (`estart.sh`, two builds on one server, `--noexperimental_merged_skyframe_analysis_execution
--experimental_stats_summary`): `cumulativeMetrics` `{"numAnalyses":1,"numBuilds":1}` then
`{2,2}` on both sides; the `Elapsed time ... (preparation ..., execution ...)` line has the
oracle's form (figures are timings).

## clearAnalysisCache (`--discard_analysis_cache`), root's ruling

What was checked against the oracle (`dac.sh`, one server per side): a Skymeld build with
`--discard_analysis_cache`, `dump --skyframe=summary`, two builds without it, then the same pair
without Skymeld. Equal: every build's text (exit code, `Analyzed N targets (P packages loaded, T
targets configured)` with the re-analysis counts `0 / 3` and `0 / 2` after a discarding build,
the warning `--discard_analysis_cache was used in the previous build, discarding analysis cache.`,
process and action-cache-hit counts). Different: `dump --skyframe=summary` after the discarding
build: oracle `Node count: 656 / Edge count: 1756`, Blaze `658 / 1754`; the same dump after a
build without the flag (`dac2.sh`): oracle `658 / 1754`, Blaze `656 / 1756`. So the counts differ
by two nodes in both cases, and Java's discard removes two nodes (and adds two edges) where
Blaze's adds them: open, to be traced with `dump --skyframe=deps` (not done).

## Root's addition: `CppCompileAction.getInputFilesForExtraAction` without a context

Fixed as Java (`StarlarkAction.java:357`, `EnhancedStarlarkAction.discoverInputs`): a Starlark
action that shadows an input-discovering action asks the shadowed action's
`ExecutableAction::get_input_files_for_extra_action_with_context(action_execution_context)` (the
context-taking form, which `CppCompileAction` overrides for include scanning), as the port of
`ExtraAction.discoverInputs` already did (blaze_exec `analysis/actions/spawn_action.rs`).
Not probed end to end (needs a Starlark rule with `shadowed_action` of a C++ compile under include
scanning).

## Item 2 of the task: `output_checker::tests::test_dirty_actions`

Cause: Java's test runs on `MockFileSystem extends InMemoryFileSystem`, whose files have a fast
digest, so `FilesystemValueChecker` compares digests; Blaze's test ran on the Unix file system,
where the check fell back to the contents proxy (millisecond ctime/mtime and inode), and the test
rewrites `hello` as `hallo` within the same millisecond. Fixed in two parts: the port of
`FileStateValue.createRegularFileStateValueFromPath` / `tryGetDigest` used by the output check
(blaze_sky_exec `skyframe_action_executor.rs` `file_artifact_value_from_stat`) ignored the file
system's fast digest (an extended attribute under `--unix_digest_hash_attribute_name`): it now
uses it as Java does (digest, no contents proxy); and the test's fixture gives its files a fast
digest, as Java's in-memory file system does (a `get_fast_digest` hook of
`blaze_vfs::testing::FaultInjectingFileSystem`, outside my crates). 2 passed, 3 ignored (Java's
`@Ignore`d batch-stat cases).

## Coverage clusters (execution-and-action-graph, sandboxing-and-local-exec, include-scanning)

Ported in this round: `FileStateValue.tryGetDigest` / the fast-digest branch of
`createRegularFileStateValueFromPath` for the output check (above), and the extra-action input
path of `EnhancedStarlarkAction.discoverInputs` (root's addition). The other `unported!` sites of
the execution crates were reviewed, not ported: the fileset ones are unreachable in Bazel (only the
non-open-sourced fileset rule makes fileset artifacts); `ResourceManager.scheduleCpuLoadWindowUpdate`
needs `MachineLoadProvider` (the JVM's CPU-load bean, no faithful source); the `test.xml` reader's
DTD, XML 1.1, UCS-4, EBCDIC and other-charset cases; the include-scanning sites are in blaze_rules
(include hints, which Bazel never reads; `grep-includes`, which rules_cc's toolchain lacks).

## Files changed outside the execution area

- blaze_skyframe: `lib.rs` (`Key::STALLABLE`, `SkyKey::is_stallable`, `LifecycleState` export,
  module `stall_gate`), `stall_gate.rs` (new), `evaluator.rs` (stall gate,
  `get_lifecycle_state_for_testing`), `tests/stall_gate_test.rs` (new), `tests.rs`.
- blaze_vfs `testing.rs` (`Hooks::get_fast_digest`).
- blaze_analysis `analysis_services.rs` (`WorkspaceStatusKey` `Debug`, C-2 ruling).
- blaze_buildtool_testing `src/lib.rs`, `Cargo.toml`, two new test files.
- blaze_sky_top `analysis_phase_runner.rs` (`AnalysisPhaseCompleteEvent` labels and time).

# Round 2

Implementer of the execution area (thread exec-6).

## R2-1 (S1): the conflict check's kept inputs

Cause: both inputs of `shouldCheckForConflicts` that Java's `SkyframeBuildView` keeps
(`someActionLookupValueEvaluated`, `dirtiedActionLookupKeys`, SkyframeBuildView.java:152, :156)
were fields of the per-executor `SkyframeProgressReceiver`. Blaze makes a new executor (and
receiver) for every command and more than one in some commands, while Java has one build view per
server whose `ActionLookupValueProgressReceiver` every evaluation of the server feeds. So the
`dirtied` calls of the sync that applies an edit, and the `evaluated` calls of a `query` or
`cquery`, landed in receivers the build's decision did not read.

Fix, as Java:
- the two fields are one server-lifetime `ActionLookupValueProgressState`
  (blaze_sky_top `skyframe_progress_receiver.rs`), held by the server's incremental state
  (`incremental.rs`, `action_lookup_progress_state`) and attached to every executor's receiver
  (`skyframe_executor.rs`, `with_action_lookup_state`); without a server each executor has its
  own (one build per graph);
- set by the receiver's `dirtied` (`ActionLookupValueProgressReceiver.dirtied`, :1470) and
  `evaluated` (:1481-1519) callbacks in any evaluation of any command;
- cleared where Java clears them: `dirtiedActionLookupKeys` in the `finally` of
  `BuildView.update`'s analysis (BuildView.java:437; `build_view.rs`, a drop guard, so also when
  the analysis returns an error) and in `handleAnalysisInvalidatingChange`
  (SkyframeExecutor.java:1221; `incremental.rs`, both of its callers: the analysis-invalidating
  configuration change and `dropConfiguredTargetsNow` after a discarding build);
  `someActionLookupValueEvaluated` after a check (SkyframeBuildView.java:456 without Skymeld,
  :756 with it), as before. `clear_invalidated_action_lookup_keys` now has callers.

Tests (multi-command fixture, crates/blaze_buildtool_testing):
- `tests/action_conflict_across_commands_test.rs`: the reviewer's two inputs (an edit that makes
  `//p/sub:b` declare `p/sub/x`, then the build: fails with the conflict; back to `y`: builds; `x`
  again: fails; and the same edit with a `query` between edit and build). 2 passed. With the
  shared state switched off (the receivers' own state again) the first one fails, so it covers
  R2-1; the `query` one passes either way in the fixture (its build re-evaluates the configured
  target itself), and the reviewer's input 2 is covered by the probe below.
- `tests/output_artifact_conflict_test.rs`: Java's `OutputArtifactConflictTest` cases that
  build conflicting targets across commands (`testInvalidatedConflict`, `testNewTargetConflict`,
  `testConflictAfterNullBuild`; `skymeld` x `keepGoing`, `minimizeMemory = false`): 10 passed.
  With the shared state switched off, `testConflictAfterNullBuild` with Skymeld fails (both
  `keepGoing` values).

Would my `SkymeldBuildIntegrationTest` port have caught it? No: its only conflict case
(`conflictCheck_doesNotTimeout`) is a single build. The Java test that covers conflicts across
builds is `OutputArtifactConflictTest`, which Blaze had not ported; its
`testConflictAfterNullBuild` with Skymeld catches R2-1 (fails without the fix, passes with it).
Without Skymeld it passes either way: that path decides after its own analysis evaluation, whose
`evaluated` calls reach the receiver that decides. The class's other cases (prefix conflicts within
one build, aspects, directories, `minimizeMemory = true`) are not ported yet.

Probe (the reviewer's `cyc.sh` commands 1-12, a copy in `~/.cache/blaze/work/exec-6/r21/` run with
`exec-6/bin/blaze`, sha256 `6f3388471a6a78b4...`; oracle, Blaze server, Blaze one process per
command): server mode equals the oracle in all twelve commands, text and BEP summaries (the diff
is empty): commands 10 and 12 fail with "file 'p/sub/x' is generated by these conflicting
actions" (`PARSING_FAILURE`, exit 1), 8 and 11 build; the metrics of input 3 (commands 4, 5, 7:
`buildGraphMetrics` traversal counts after the second `build //:good` and after the `cquery`) are
the oracle's. One process per command: the same outcomes of 8-12; its metrics are those of a new
process (cumulative counts start at 1), as expected against a long-lived oracle server.

## S4

`commands/bep.rs:1259-1262`: left to the analysis thread, which owns the file and wires the
subscription.

## C-4 (`string_hash_code` and non-ASCII names)

No change needed: Blaze holds label strings in Bazel's internal encoding (one char per UTF-8
byte, `blaze_util::string_encoding`), so `String.hashCode` over the chars is Java's. Probe
(`~/.cache/blaze/work/exec-6/c4.sh`, five self-cyclic genrules `//u:é1 //u:ñb //u:ü2 //u:zé
//u:a€`, `build -k` in two target orders, one server per side): the keep-going warnings come in
the oracle's order in both orders (`é1 ñb ü2 zé a€`, then `é1 ñb zé ü2 a€`). The file's header
now describes the error-map orders too.

## C-3 (root's ruling)

The PORT note at `error_map_in_java_order` (skyframe_error_processor.rs) now records the
oracle's stable order over two new servers (warnings `w, es, w, es, s, x, top2, top2, s, x`,
cycles printed through `//c:w with aspect //asp:defs.bzl%noop`) and keeps Blaze's placement as a
declared deviation.

## S1-F of the incremental review (round 3): the hang in the stall gate

Cause: with the same `--invocation_id` as the previous command, `BUILD_ID` is unchanged, so a
`BuildDriverKey` that is dirty (here because the first build wrote `MODULE.bazel.lock` in the
workspace and the output base, which both sides do; in p4 because of a source edit) is checked
dep by dep without its function running (`BUILD_ID` is its first dep, BuildDriverFunction.java:165).
The check reaches the dirty, stallable `TargetCompletionKey`; no driver runs, so none posts
`TopLevelEntityAnalysisConcludedEvent`, and even at 100 % the go-ahead (the first concluded key)
never comes. Java queues that runnable, the evaluation quiesces with it never run, the driver stays
not done, and the build prints "Found 0 targets" (Bazel's stale output). Blaze's stalled thread is
the root worker itself, so the release rule "every expected key has concluded or its root
evaluation returned" could never hold. Exact trigger: a server's build whose `BUILD_ID` equals the
previous command's (same `--invocation_id`) while something below a top-level target's completion
key changed since; root's suite runs use a new invocation id per command, so their drivers re-run
and conclude.

Fix (blaze_skyframe `evaluator.rs`, `Run::stall_until_go_ahead`): Java's quiescence in the
blocking engine: when no thread holds a compute permit, no root is left to start and no node has
finished its computation for ten polls in a row (200 ms; a completion counter), the gate lets its
waiters go without running them, as Java never runs the queued runnables.

Tests (`blaze_skyframe` `tests/stall_gate_test.rs`, each under a 60 s timeout): zero roots; all
roots already done in the kept graph; a second evaluation on a kept graph whose root's first dep
is unchanged and whose stallable dep's input changed (ends, the stallable function not run, the
gate released); an evaluation aborted before any key concludes, with four threads. 7 passed
(with the three earlier ones). With the quiescence release switched off, the kept-graph test
times out (the hang reproduced).

Probe: the reviewer's p1 and p4 (`~/.cache/blaze/work/exec-6/i3/probe.py`, a copy pointed at
`exec-6/bin/blaze`): `res/p1` and `res/p4` equal the oracle line for line ("Found 0 targets",
"0 processes", exit 0 at the second command; the later steps too).

## S1-F, continued: the release is exact (replaces the timed rule above)

Root did not accept the timed rule ("no permit held, no root left, no node finished for 200 ms"):
a thread held between its wake-up and its permit could make it let a stalled key go, and the key
would be skipped in a build that reports success. Replaced by Java's own condition, quiescence,
kept as a state (blaze_skyframe `evaluator.rs`, `Activity`, `Run::release_gate_if_quiescent`):

- Under one lock the evaluation counts the threads that are running (started for it: root
  workers, batch helpers, the fresh thread of a deep key, the thread that takes a stalled root
  worker's remaining roots; not ended) and lists the parked ones with what they wait for: the gate,
  a node another thread computes, or threads they joined (with the count of those still running).
  A thread waiting for a compute permit counts as running.
- Every transition is made under that lock where it happens: a thread is counted before it is
  spawned and ends its account when it ends (a drop guard, also on a panic), parks before
  `wait_for_outcome` / the joins / the gate wait and unparks after it holds its permit again.
- At each transition that lowers the running count the rule is evaluated under the lock: running
  0, no root left to start, and no parked thread whose condition is met (the gate closed, the
  node without an outcome, a joined thread still running). Then the gate's waiters are let go
  without running. A thread that a finished node woke but that has not taken its permit back is
  still parked with its condition met, so it keeps the evaluation from being quiescent: no time,
  sleep or poll decides it. The gate wait still wakes at intervals, only to see an abort or an
  interrupt, and as a watchdog that panics with the activity's description if nothing finishes for
  ten minutes while the evaluation is not quiescent.
- A released key keeps an undone outcome (`Aborted` with the evaluation not aborting), so its
  requesters end through `undone_dep` as Java's parents of a never-run runnable stay unfinished
  (the condition from the rewinding review, round 6).

Tests (`blaze_skyframe` `tests/stall_gate_test.rs`, each evaluation under a 60 s timeout; 10
passed): zero roots; all roots already done; a second evaluation on a kept graph; an evaluation
aborted before any key concludes; a woken thread held a second between wake-up and permit by an
injected delay (`WAKE_DELAY_FOR_TESTING`), whose go-ahead the stalled key then gets and runs;
a released stallable key found at registration by its own requester; the same key found by a
direct request that waited for its owner; and the three earlier ones. Negative controls: counting a
woken node waiter as parked whatever its condition (what a rule that observes over time does)
makes the injected-delay test fail (the stalled key skipped); the kept-graph test hangs without the
quiescence release. `blaze_skyframe` lib: 486 passed, 0 failed, 142 ignored (before the two
requester tests). Probes with the binary of the exact rule (sha256 `fb978f22...`): the reviewer's
p1 and p4 equal the oracle line for line; `ov.sh` (a failing `--nokeep_going` build at overlap 0,
50, 100) equals the oracle's text at every percentage.

# Round 3

Implementer of the execution area (thread exec-6); binary `~/.cache/blaze/work/exec-6/bin/blaze`
(sha256 `baf305f5ce1b2053...`, tree HEAD `10ebd80c` with work in progress).

## R3-1 (S1): the BEP of a build without Skymeld that fails on an action conflict

Cause: Blaze posted the path's `TargetConfiguredEvent`s and its `AnalysisGraphStatsEvent` from
the `AnalysisResult` after the analysis returned (blaze_runtime `commands/bep.rs`
`post_targets_configured`, `MetricsCommandSupport::analysis_complete`); a conflict ends the
analysis with an error, so neither was posted. Java posts both inside the analysis:
`SkyframeExecutor.configureTargets` posts a `TargetConfiguredEvent` per configured top-level
target right after the evaluation (SkyframeExecutor.java:2358), before the conflict check, and
`SkyframeBuildView.configureTargets` posts `AnalysisGraphStatsEvent` right after the check's
traversal (SkyframeBuildView.java:454), before it throws.

Fix, as Java:
- blaze_sky_top `skyframe_executor.rs` `configure_targets`: posts the `TargetConfiguredEvent`
  (Blaze's `TopLevelTargetConfiguredEvent`, the one the merged path posts, with the configured
  target and its actual target for the target's completion event) per configured key, right after
  the evaluation.
- blaze_sky_top `skyframe_build_view.rs`: `AnalysisGraphStatsEvent` (new type, Java's class is
  `lib/actions/AnalysisGraphStatsEvent`), posted right after the conflict check's traversal.
- blaze_runtime `commands/bep.rs` (the analysis thread's file, edits agreed with it): the command
  no longer posts the configured events from the result (`post_targets_configured(.., false)`),
  the metrics subscriber logs the build graph metrics from the event, and the result-based logging
  passes none, so they are not logged twice.

Evidence (`~/.cache/blaze/work/exec-6/r3c.sh`, workspace `r3c-ws` where `//p:a` and `//p/sub:b`
both declare `p/sub/x`; one server per side; the whole BEP sequence of each build): `--nobuild`,
`--nobuild -k`, without Skymeld, without Skymeld and `-k`, with Skymeld, with Skymeld and `-k`.
Without Skymeld (four cases) the sequences now equal the oracle's apart from which of the two
targets is blamed: the `configuration` event of the target configuration, `targetConfigured`
`configured` for both targets, `targetCompleted` aborted `ANALYSIS_FAILURE` for one and
`INCOMPLETE` / `NO_BUILD` for the other, `buildMetrics.buildGraphMetrics` filled with the oracle's
action and action-lookup-value counts. Which target is blamed is a race in Bazel: the oracle
blamed `//p:a` in two of three new servers and `//p/sub:b` in the third (`r3c-stab.sh`;
`ArtifactConflictFinder` registers the actions of its shards on a thread pool, and the later of the
two registrations of `p/sub/x` is the bad one); Blaze showed both too. With the target names
replaced by their role (blamed, other) the four sequences are equal (event order by label). With
Skymeld and `-k`: equal. With Skymeld without `-k`: the oracle's unblamed target completed
(`namedSet`, `targetCompleted success`) before the build ended, Blaze's was aborted `INCOMPLETE`;
a race between that target's execution and the conflict's abort, in the class of R2-2.

Remaining differences of `buildGraphMetrics`, not in this finding: `evaluatedValues`,
`builtValues`, `changedValues` and `postInvocationSkyframeNodeCount` (Skyframe statistics; the
analysis thread's metrics work, whose probe filters them).
