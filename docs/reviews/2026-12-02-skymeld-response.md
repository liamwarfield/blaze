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
