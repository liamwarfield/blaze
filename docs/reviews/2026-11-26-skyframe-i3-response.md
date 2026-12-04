# Response: review of package I3 (2026-11-26-skyframe-i3.md, STOP at ce81d5a)

Implementer: task `i3` / `i3-b`, 2026-11-26. Tree: HEAD `bbbc6fa` plus uncommitted work (this
task's and other agents'). Binary of the probes: `target/debug/blaze` of that tree, copied to
`~/.cache/blaze/work/i3/bin/blaze18` (labels `blaze-i3-b18-daemon`). Nothing of this response is
committed. `J:` = `~/.cache/blaze/src/bazel-9.3.2/src/main/java/com/google/devtools/build/lib/`.

## Status per finding

| Finding | State | Where |
| --- | --- | --- |
| S1-1 remote output metadata | **fail safe in place**; the three Java mechanisms ported; not yet reproduced against the oracle (no remote worker run yet), so the fail safe stays | below |
| S1-2 execution salt | **ported** (`setSaltAndDeleteActionsIfChanged`); not yet reproduced against the oracle (needs the remote worker); the fail safe covers it meanwhile | below |
| S2-1 conflict-finding nodes | **fixed** (Java's two deletions) | `skyframe_executor.rs`, `skyframe_build_view.rs` |
| S2-2 `--watchfs` live, document wrong | **fixed**: ported with its JUnit tests and oracle evidence (`watchfs_test`, all 4 functions as the oracle); document corrected | `i3-result.md` |
| S2-3 reset during a command undone by `put_back` | **fixed** (graph generation) | `incremental.rs` |
| S2-4 server state not tied to its graph | **fixed** (generation; Blaze-only discards reset the analysis-cache bookkeeping, the salt and the pending deletions) | `incremental.rs` |
| S2-5 randomized test | **open** (not extended yet) | |
| S3 `SequencedSkyframeExecutorTest`, `getDirtyActionValues` tests, `BatchStat` | **open** | |
| S3 `--notrack_incremental_state` without an executor | **fixed** | `command_environment.rs`, `incremental.rs` |
| S3 arena growth | **measured**, proposal below (root rules) | |
| S4 two wrong statements, stale comments | **fixed** | `i3-result.md`, `incremental.rs`, `skyframe_executor.rs` |

## 0. Fail safe for remote options (root's item 0)

`SkyframeIncrementalState::build_evaluator` (crates/blaze_sky_top/src/incremental.rs): a kept graph
is not reused by a command that has a remote cache, a disk cache or remote execution configured
(`RemoteOptions.isRemoteCacheEnabled`, which includes the disk cache and remote execution), nor
by any command when the command that gave the graph back had one (the kept graph records it).
The server log gets, at INFO from `SequencedSkyframeExecutor.sync`:
"Skyframe graph of the previous command discarded: this command | the previous command has a
remote cache, a disk cache or remote execution configured (remote output invalidation is not
ported)". The executors of one command still pass the graph to each other (the dispatcher's
main-repository-mapping executor to the command's), so a command's own events are not reported
twice.

## S1-1

Ported, behind the fail safe:

- `RemoteModule.lastRemoteOutputChecker` (`J:remote/RemoteModule.java:159,573,1120`):
  crates/blaze_remote/src/remote_module.rs keeps the previous command's checker in a
  process-wide cell (Java's module lives with the server), set by `afterCommand` and cleared at
  the end of a command whose module recorded none (Java's `remoteOutputChecker = null`,
  `end_command_for_last_remote_output_checker`, called for every command from
  `build_remote.rs::reset_repo_helpers_and_overlay_fs`).
- `remoteOutputChecker.maybeInvalidateSkyframeValues(evaluator)` (`J:remote/RemoteModule.java:574`)
  now has its caller: the new hook `RemoteHooks::skyframe_delete_by_function_name` queues the
  deletion on the server state (`SkyframeIncrementalState::delete_by_function_name`), applied to
  the kept graph when the next executor reuses it (Java's `delete` is itself pending until the
  next evaluation).
- `wasMaterializedAsToplevelOutput` / `setMaterializedAsToplevelOutput`
  (`J:actions/FileArtifactValue.java:140,149,888,893,992,997,1352,1357`): a shared flag in
  `FileArtifactValue::RemoteFile` (crates/blaze_exec/src/actions/file_artifact_value.rs), set by
  `RemoteImportantOutputHandler` (`J:remote/RemoteImportantOutputHandler.java:178`) and read and
  cleared by the output check (`J:skyframe/FilesystemValueChecker.java:539-553`,
  crates/blaze_sky_exec/src/output_checker.rs).

The fail safe stays until both sequences of the review (and the disk cache variant) are run
against the oracle with Bazel's remote worker and added to the probe: not done in this round.
`i3-result.md` no longer says that missing remote outputs are always treated as modified.

## S1-2

`SkyframeExecutor.setSaltAndDeleteActionsIfChanged` (`J:skyframe/SkyframeExecutor.java:2066`):
`ExecutorHandle::set_salt_and_delete_actions_if_changed` (incremental.rs) with
`last_execution_salt` in the server state, called where `ExecutionTool.prepareForExecution`
(`J:buildtool/ExecutionTool.java:332`) calls it: before the analysis with merged analysis and
execution (`ExecutionToolConstruction::before_merged_analysis`), at the start of the execution
otherwise (crates/blaze_runtime/src/commands/build.rs). The salt is the executor's
(`RemoteModule.computeActionExecutionSalt`, "" without one). Not reproduced against the oracle
yet (see S1-1).

## S2-1

`filterActionConflictsForConfiguredTargetsAndAspects` deletes the
`TOP_LEVEL_ACTION_LOOKUP_CONFLICT_FINDING` nodes after its evaluation, and
`resetActionConflictsStoredInSkyframe` (new, `J:skyframe/SkyframeExecutor.java:2611`) deletes the
`ACTION_LOOKUP_CONFLICT_FINDING` nodes; `SkyframeBuildView` calls it on the no-keep-going path as
Java does, and once its post-processing is done on the keep-going path (Java's other caller,
`filterActionConflictsForTopLevelArtifacts`, is not ported; marked PORT).

## S2-3, S2-4

A generation counter in the server state: every graph handed to an executor gets the next
generation; `reset_evaluator` and `decideKeepIncrementalState`'s reset advance it; `put_back`
drops a graph whose generation is not the current one ("put_back: stale graph not kept" in the
debug output). A reset during a command (`invalidate_repo_directories`) therefore drops the
command's graph at its end, and two executors of one command alive at once cannot leave a
graph with the other's state. Every Blaze-only discard (signature, still referenced, remote, a
failed sync, no kept graph) resets the analysis-cache bookkeeping (`has_configuration`,
`original_configuration_options`, `skyframe_analysis_was_discarded`,
`last_analysis_discarded`, the top-level options, the main repository mapping), the execution
salt and the pending deletions (`reset_graph_bookkeeping`).

## S2-2: `--watchfs`

Ported: `DiffAwareness`, `BrokenDiffAwarenessException`, `WorkspaceInfoFromDiff(Receiver)`,
`DiffAwarenessManager`, `LocalDiffAwareness` (with its `Factory` and `SequentialView`),
`WatchServiceDiffAwareness` (crates/blaze_sky_loading/src/diff_awareness.rs) over a port of the
JDK's Linux watch service (crates/blaze_sky_loading/src/watch_service.rs: inotify, a poller
thread, the JDK's event coalescing and Bazel's `maxEventsPerPoll=10000`,
`J:../../../../main/cpp/blaze.cc:444`), `FileSystemValueCheckerInferringAncestors`
(crates/blaze_sky_loading/src/filesystem_value_checker_inferring_ancestors.rs),
`handleDiffsWithCompleteDiffInformation`, `getDiff`, Java's guard of
`handleDiffsWithMissingDiffInformation` and its external-files-only branch, the evaluation of
`IgnoredSubdirectoriesValue` in `handleDiffs`, `BazelDiffAwarenessModule.workspaceInit` with a
`WorkspaceBuilder` (diff awareness factories only), `resetEvaluator`'s `diffAwarenessManager.reset()`.

Tests: `DiffAwarenessManagerTest` 11/11, `LocalDiffAwarenessTest` 15/15 (real inotify),
`FileSystemValueCheckerInferringAncestorsTest` 20/20 (the `fsvcThreads` parameter: the port is
sequential, the single-thread expectations hold).

Oracle evidence: `scripts/incremental/watchfs run` replays the four functions of
`src/test/shell/integration/watchfs_test.sh` (oracle first, then Blaze in daemon mode): every
assertion holds on both sides, 0 differences; in `test_command` the profiler of the second
`--watchfs` build has no "VFS stat" of the unchanged source, as on the oracle.

## Found on the way (not in the review)

- **The kept graph was discarded after every command that executed actions** (the regression
  the remote agent reported): checkpoint 39's `IncrementalPackageRoots` holds
  `SkyframeExecutor::get_root_for_done_package()`, whose lookup held the evaluator strongly; the
  artifact factory keeps the package roots and graph values reach the factory: an `Arc` cycle
  (the evaluator was also leaked). The lookup now holds the evaluator weakly
  (`DonePackageRootLookup`, skyframe_executor.rs). Tests: `kept_graph_references_test`
  (unit) and `scripts/incremental/reuse-check` (a daemon's no-op rebuild must print
  "0 packages loaded, 0 targets configured" and "1 process: 1 internal.").
- **`builtValues` after `mod graph`** (referee): the evaluator's statistics move with the kept
  graph and only the build command reset them. `SkyframeExecutor.notifyCommandComplete`
  (`J:skyframe/SkyframeExecutor.java:1196`, called from `BlazeRuntime.afterCommand`) is now
  ported for every command (`SkyframeIncrementalState::notify_command_complete`, posted to the
  command's build event stream as Java's `SkyframeGraphStatsEvent`).
- **`BUILD_INFO` depended on `BUILD_ID`** (my I3 port): Java's `WorkspaceStatusFunction` has no
  dependency (`SkyFunctions.BUILD_INFO` is hermetic); the 27 configured targets that read it were
  analyzed again by every command. Fixed.

## Not done in this round

S2-5 (the five edit kinds, oracle comparison, C++ targets, other commands, remote and disk cache
flags), the S1 oracle sequences with the remote worker, `SequencedSkyframeExecutorTest`, the
`getDirtyActionValues` tests, `BatchStat`. They stay on the list in this order.

# Round 2 (2026-11-26-skyframe-i3-round2.md, STOP at 38cd662)

Implementer: task `i3-c`. Tree: HEAD `b2166031` plus uncommitted work. Binaries:
`~/.cache/blaze/work/i3/bin/blaze21` (before the round-2 fixes), `blaze24` (`target/debug/blaze`
of the tree with the round-2 fixes, before the server-log lines and the holder check below),
`blaze26` (the tree with everything below, and the other agents' work of the night of 2026-11-26).
Sequences: `scripts/incremental/seq-probe` (new; oracle first, then Blaze, one server per side
and sequence; it replaces `remote-seq`, whose five sequences it contains). Nothing is committed.

| Finding | State |
| --- | --- |
| S1-A sync keyed on the user's id | **fixed**: a server token per command |
| S1-B `put_key` not a bimap | **fixed**: `HashBiMap.put`; two unit tests, two sequences |
| S1-C `--watchfs` on a new graph | **fixed**: `handle_diffs` runs on every graph |
| S2-1 dead weak reference silent | **fixed**: fails loudly; test asserts the panic |
| S2-2 salt and the eight groups | **run** (below); the fail-safe stays on, see "Lifting" |
| S2-3 switch in the product binary | **fixed**: debug builds only |
| S2-4 conflict cell | **fixed**: the `ACTION_CONFLICTS` precomputed |
| S2-5 reset inside a command | **fixed**: a targeted `delete` on the command's graph |
| S3 randomized test | **extended** (`scripts/incremental/fuzz`): 2,000 rounds, 25 seeds, below |
| S4 configuration-key text | `i3-result.md` describes this tree (the node is its own); unchanged |

## S1-A

`IncrementalCommand.command_token` (crates/blaze_sky_top/src/incremental.rs): a token the server
allocates for each `CommandEnvironment` (`NEXT_INCREMENTAL_COMMAND_TOKEN`,
crates/blaze_runtime/src/command_environment.rs), which the user cannot set. `synced_command`,
`decided_command`, `outputs_checked_command` and `KeptGraph` hold it; the command id is no longer
read by the incremental state. Java syncs once per command call
(`J:skyframe/SequencedSkyframeExecutor.java:262`); the token is the port of "one call".

Oracle evidence (`seq-probe --group id`). The reviewer's expectation ("Bazel rebuilds") does not
hold at the pin: with the same `--invocation_id` and only a source edit, Bazel 9.3.2 prints
"Found 0 targets..." and runs nothing (the output stays stale). Java's sync does run (a BUILD
edit under the same id is analyzed again, sequence `id-reuse-build-edit`), but Skymeld's
`BuildDriverFunction` is re-evaluated only through its dependency on `BUILD_ID`
(`J:skyframe/BuildDriverFunction.java:163-165`), which an equal id leaves clean.

| Sequence | blaze21 (before) | blaze24 (after) |
| --- | --- | --- |
| `id-reuse-build-edit` (BUILD edit, same id) | stale output, "Analyzed  (0 packages ...)" | as the oracle |
| `id-reuse-notrack` (`--notrack_incremental_state` second) | graph kept, stale output | as the oracle |
| `id-reuse`, `id-reuse-env` (source edit, same id) | stale, other message text | rebuilds; the oracle stays stale |
| `id-reuse-disk` | graph shared with a disk-cache build | the fail-safe discards the graph (counts only) |

The remaining `id-reuse` difference belongs to the Skymeld port (decisions.md, 2026-11-26): Blaze
does not run its `BuildDriverFunction` (which has the `BUILD_ID` dependency) yet; with Skymeld
the same mechanism gives Bazel's result.

## S1-B

`WatchServiceDiffAwareness::put_key` (crates/blaze_sky_loading/src/diff_awareness.rs) follows
`HashBiMap.put`: an equal mapping is a no-op, a directory bound to another key fails
(`IllegalArgumentException: value already present`), a key's previous directory leaves the inverse
map. Tests (crates/blaze_sky_loading/src/tests/local_diff_awareness_test.rs):
`renamed_directory_keeps_watching_its_subdirectory` and
`recreated_path_of_renamed_directory_does_not_lose_the_moved_one`; both fail with the old
`put_key` (the crash and the lost event), 17/17 pass with the fix.

Oracle evidence (`seq-probe --group watchfs`, every build `build --watchfs -- //... -//app:bad`):
blaze21: `watchfs-stale` misses the edit of `b/sub/x.txt` (x-1 where the oracle has x-2),
`watchfs-crash` ends the server (panic at diff_awareness.rs:589); blaze24: 0 differences in the
three sequences (also `watchfs-recreate`, a rename back).

## S1-C

The new-graph path of `build_evaluator` calls `handle_diffs` (Java's order: the ignored
subdirectories are evaluated, then the diff awareness's view is taken; a first view is
`EVERYTHING_MODIFIED`, so the missing-diff check stats every node made before the watches).
`diff_awareness_on_new_graph` is removed. Not reproducible without a hook (the window is
milliseconds), as the reviewer says; the `--watchfs` sequences and the fuzz run go through it.

Found with it: Java logs "About to scan skyframe graph checking for filesystem nodes of types
[OUTPUT, EXTERNAL_REPO]" (and "About to scan %d external files") to the server log in
`handleDiffsWithMissingDiffInformation` (`J:skyframe/SkyframeExecutor.java:4022,4048`);
`check_external_files_test#test_check_all_flags_fast` counts it. Ported (the `EnumSet` text in
declaration order); the oracle prints one line after the first `--watchfs` build and none after
the second.

## S2-1

`DonePackageRootLookup` panics ("IllegalStateException: getRootForDonePackage(..) after the
command's Skyframe executor is gone"), as does the rewinding synchronizer's graph accessor;
`kept_graph_references_test` asserts the panic.

## S2-2: the salt and the eight groups

`seq-probe --group remote --failsafe off` with blaze24 (the kept graph is used with remote
options; the switch exists in debug builds only):

| Group | Sequences | Result |
| --- | --- | --- |
| 1 | s1-1-grpc, s1-1-disk, s1-1b-grpc, s1-1b-disk, s1-2 | as the oracle |
| 2 | salt-local (`--remote_default_exec_properties` a=1, a=1, a=2, no cache) | as the oracle |
| 3 | cache-onoff-disk, cache-onoff-grpc | outputs and process counts as the oracle; adding the cache: Blaze analyzes 6 packages / 10 targets, the oracle 2 / 4 (open) |
| 4 | mode-test, mode-run | as the oracle |
| 5 | no-remote-between | as the oracle |
| 6 | s1-1-tree, s1-1-runfiles, s1-1-twice | as the oracle |
| 7 | failed-between | as the oracle (the probe now normalises the workspace path) |
| 8 | s1-1-grpc-same-id, s1-2-same-id | outputs as the oracle; the oracle runs nothing on the repeated id (Skymeld, see S1-A) |

## S2-3

`remote_fail_safe_enabled()` reads `BLAZE_INCREMENTAL_REMOTE_FAILSAFE=off` only when
`cfg!(debug_assertions)`; a release binary always has the fail-safe.

## S2-4

`ACTION_CONFLICTS` is a `Precomputed<ActionConflictsValue>` (crates/blaze_sky_top/
action_lookup_conflict_finding_function.rs) injected by
`filter_action_conflicts_for_configured_targets_and_aspects` (`J:skyframe/SkyframeExecutor.java:2548`)
and read by `ActionLookupConflictFindingFunction` through Skyframe (`J:skyframe/
ActionLookupConflictFindingFunction.java:46`), so a new set of conflicts invalidates the verdicts
an interrupted mini-phase left. Equality is `ImmutableMap.equals` (actions by identity; the
exceptions by message, since the port copies them: PORT note). I did not add the deletion before
the evaluation the reviewer suggests: Java has none, and with the precomputed Java's own
mechanism (invalidation by injection) covers the interrupted case.

## S2-5

`SkyframeIncrementalState::delete` applies a `delete` to the graph the current executor holds
(recorded with `attach` as a weak reference when the executor is built), or else to the kept
graph. `invalidate_repo_directories` (crates/blaze_runtime/src/commands/build_remote.rs) now
deletes the `REPOSITORY_DIRECTORY` nodes of the named repos, as
`J:remote/RemoteExternalOverlayFileSystem.java:195`, instead of resetting the whole graph, and
`RemoteOutputChecker.maybeInvalidateSkyframeValues` goes through the same call (the pending
deletion list is gone).

## Holders of the evaluator (root, after checkpoint 42)

- `SkyframeIncrementalState::check_kept_graph_unshared`, called by the dispatcher after every
  command: once the command and its executors are gone, the kept graph must be the evaluator's
  only strong holder. A debug build panics (so any test that runs a command fails in the crate
  that adds a holder); a release build logs it to the server log.
- `crates/blaze_runtime/tests/kept_graph_unshared_test.rs`: builds that execute a genrule, a
  Starlark action, a tree artifact and a runfiles tree, a no-op build, an incremental build, a
  cquery and a failed build; after each, the kept evaluator's strong count is exactly the kept
  graph's (plus the test's clone).
- `scripts/incremental/reuse-check run --blaze B` (interface unchanged; exit 1 on any failure,
  errors of the tool included): scenario `basic` as before, and `cc-test` (a cc_binary with a
  library, a genrule running it, a Starlark test with a runfiles tree: build, test, build,
  test), with expectations taken from the oracle (the oracle passes the tool). blaze24 passes;
  blaze22 (the tree with the action executor's strong graph) fails both scenarios. A rewound
  action without a remote cache is not in it (rewinding needs lost inputs: remote or
  build-without-the-bytes outputs; `seq-probe` has those).

## Lifting the fail-safe

Not lifted yet. With it off, every sequence of the eight groups has the oracle's outputs, and
the differences left are counts: group 3 (adding a cache analyzes more in Blaze) and groups 1/8
through Skymeld. I propose to lift it once group 3 is explained, and to record the decision
with these sequences as its evidence.

## The randomized test (round 1's S2-5, round 2's additions)

`scripts/incremental/fuzz run --rounds N --seed S` (new; `stress random` stays as it was). Three
sides on separate copies of a generated workspace: A Blaze with a kept graph (daemon), O the
oracle (a server, state kept), B Blaze without a kept graph and `clean` before every build. Each
round applies one edit to the three copies, sometimes tampers with an output of A and O (a file,
a tree artifact's file, a runfiles entry), sometimes runs `query`, `cquery`, `test` or `fetch` on
A and O first, then builds `//...` with `--keep_going` and the options the edits set. Counted:
A against O (exit code, every file under bazel-bin both ways except compiler intermediates,
query and cquery output) and A against B (exit code, ERROR and WARNING lines, B's files), the
latter excused where A equals O. ERROR and WARNING lines against the oracle are printed, not
counted (the interpreter's error texts differ by ruling).

Edit kinds: the earlier ones (same-size rewrites, two writes in one millisecond, appends,
touches, glob files, packages, BUILD and `.bzl` edits, `platform_mappings`, `--define`,
`--action_env`, an external module file, a syntax error and its repair) and the reviewer's five:
(1) a source symlink retargeted, its target edited, a file swapped with a directory; (2) a BUILD
file added and removed under a directory a parent package globs, `.bazelignore` and
`REPO.bazel` (`ignore_directories`) edits; (3) C++ (rules_cc 0.2.17): a header edited, a
same-size header edit, a header added earlier on the include path and removed; (4) `query`,
`cquery`, `test`, `fetch` between builds, a Starlark flag, `--platforms`, `-c opt`,
`--package_path` with a second root, `--deleted_packages`, `--repo_env`,
`--override_repository`, `--disk_cache`; (5) `load()` added and removed, a transitively loaded
`.bzl`, `MODULE.bazel` (a `bazel_dep` with `local_path_override` added and removed, comments),
the lockfile deleted, a file a repository rule reads. Round 2's additions: a fixed
`--invocation_id` on stretches of rounds, `--watchfs` on stretches with directory renames,
re-creations and removals, writes racing the start of A's command and SIGINT during A's build
(the racing or interrupted build is not compared; the next build of the three sides is).

Run (binary `blaze26`): 25 seeds (21-45) of 80 rounds, 2,000 rounds; each seed starts new
servers (see "Memory" for why not 500 per seed). Results:

| Seeds | Result |
| --- | --- |
| 22 seeds | 0 mismatches |
| 21 | 9 against the clean build: a deleted runfiles `_repo_mapping` entry (A and the oracle keep it deleted, as Bazel does) counted by the first version of the repeated-id rule; the rule was corrected before seed 22 |
| 30, 32 | 17 and 39 against the oracle: after a repeated-id stretch the oracle's `pkg3/g3.out` stays stale for the rest of the seed while A equals the clean build (Bazel's own repeated-id staleness, see S1-A); seed 30 also 1 message difference (below) |
| 42 | 1: A's build after deleting `MODULE.bazel.lock` (with `--watchfs`, `--package_path`, `--override_repository`, `--deleted_packages`) hit the tool's 900 s limit; not reproduced by a replay of the seed nor by the same options directly (open) |

Also found by the fuzz and the probes, not counted: Bazel 9.3.2 crashes (NullPointerException in
`ExecutionProgressReceiver.evaluated`, `SkyframeExecutor.evaluateBuildDriverKeys`) when two builds
in a row have the same `--invocation_id`; the "Switched off --watchfs again" warning comes at a
different command than Bazel's in two long sequences (seed 11 round 77, seed 30 round 63; the
plain sequence `--watchfs`, `--watchfs`, none, none, `--watchfs`, none matches): open.

## Memory

The fuzz workspace (rules_cc, a module extension, frequent `.bzl` and module edits) grows Blaze
A's server by about 100 MB per round (1.3 GB after 13 rounds, 8 GB after 83; the first run was
killed by its 12 GB limit at about round 120). The oracle stays at about 0.6 GB. It is the heaps
of replaced `.bzl` modules and analysis values held by the three heap slots (`KeepAlive`,
`KeptHeaps`, `GeneratorNameHeaps`): the D7 implementation (approved) fixes it and is the next
item; until then a server that keeps its graph over hundreds of `.bzl`-changing commands runs
out of memory.

## Test ports (S3)

- `FilesystemValueCheckerTest`'s output part (crates/blaze_sky_exec/src/output_checker.rs,
  `mod tests`): `testDirtyActions` (`checkDirtyActions`, `pretendBuildTwoArtifacts`,
  `checkActionDirtiedByFile`) and `testRemoteArtifactMaterializedAsToplevelOutputThenDeleted`
  pass; the three `BatchStat` variants are `#[ignore]` (`@Ignore` in Java too; `BatchStat` not
  ported, Bazel's local output service has none). The tree artifact and other remote metadata
  tests are not ported yet.
- `SequencedSkyframeExecutorTest`: not ported yet; root's plan (integration tests on
  `BuildIntegrationTestCase` in crates/blaze_sky_top/tests/) is the next step after D7.

## Open (round 2 and after)

- Lifting the fail-safe: group 3's count difference (adding a cache: Blaze re-evaluates the
  lockfile's `FILE_STATE` and through it the module extension, `REPOSITORY_DIRECTORY` and the
  external packages, 5 packages against Bazel's 1).
- D7 (memory, above); the fuzz with 500 rounds per server after it.
- The seed-42 timeout; the `--watchfs` warning timing.
- The second cquery with changed options (root): 16 `BZL_LOAD`, 1 `STARLARK_BUILTINS`, 2
  `REPOSITORY_MAPPING`, 1 `REPO_PACKAGE_ARGS` the oracle evaluates and Blaze leaves dirty.
- The 14 dependency edges `dump --skyframe=summary` counts less (the sweep agent's list).

## The repeated invocation id on the oracle (for round 3)

Correction of what the S1-A section above says ("with the same id and only a source edit Bazel
stays stale"): that holds only right after the server's first command. Measured with the oracle
(`~/.cache/blaze/oracle/bazel-9.3.2-linux-x86_64`, startup `--max_idle_secs=60 --nohome_rc
--nosystem_rc`, a fresh output user root per row, a workspace with an empty MODULE.bazel and
`genrule(name="app", srcs=["in.txt"], outs=["app.out"], cmd="cat $< > $@")`, no lockfile at the
start; U = `--invocation_id=11111111-1111-1111-1111-111111111111`):

| Commands | Last build prints | app/app.out |
| --- | --- | --- |
| build U; edit in.txt; build U | `INFO: Found 0 targets...` `INFO: 0 processes.` | stale (in-1) |
| build U; edit in.txt; build V (another id) | `INFO: Found 1 target...` `INFO: 2 processes: 1 internal, 1 linux-sandbox.` | in-2 |
| build U; build U; edit in.txt; build U | `INFO: Found 1 target...` `INFO: 1 process: 1 linux-sandbox.` | in-2 |

Profile of the stale build (`--experimental_profile_additional_tasks=skyfunction`): FILE 2,
FILE_STATE 1, BAZEL_LOCK_FILE 2, REGISTRY 1, MODULE_FILE 156, BAZEL_MODULE_RESOLUTION 12,
REPO_SPEC 27, BAZEL_DEP_GRAPH 1, SINGLE_EXTENSION_EVAL 1, and no BUILD_DRIVER, ACTION_EXECUTION or
TARGET_COMPLETION: the first command wrote MODULE.bazel.lock, the second re-resolves the modules
and never evaluates its build driver keys. With the build in between (third row), the profile has
BUILD_DRIVER 2, TARGET_COMPLETION 2, ACTION_EXECUTION 2, ARTIFACT 1, FILE 1.

Java lines involved, as far as traced: `BUILD_ID` is set per command from the command id
(`J:skyframe/SkyframeExecutor.java:1599-1600` `setCommandId`, called from `sync` at `:1707`); its
consumers are `BuildDriverFunction.compute` ("Register a dependency on the BUILD_ID. We do this to
make sure BuildDriverFunction is reevaluated every build", `J:skyframe/BuildDriverFunction.java:163-165`)
and volatile actions (`J:skyframe/ActionExecutionFunction.java:217`). "Found 0 targets" is
`AnalysisPhaseRunner.reportTargets` over `BuildResultListener.getAnalyzedTargets()`
(`J:buildtool/AnalysisAndExecutionPhaseRunner.java:136-140`), which only `TopLevelTargetAnalyzedEvent`
fills, posted from `BuildDriverFunction` (`J:skyframe/BuildDriverFunction.java:442`). Why the
driver keys are not evaluated after the lockfile change when `BUILD_ID` is unchanged is not
traced; `handleDiffs` runs on every sync (`J:skyframe/SequencedSkyframeExecutor.java:308`), and
the syscall cache is per command. A related Bazel defect seen in the fuzz run: two builds in a
row with the same id can crash the server (NullPointerException at
`ExecutionProgressReceiver.evaluated(ExecutionProgressReceiver.java:130)` from
`SkyframeExecutor.evaluateBuildDriverKeys(SkyframeExecutor.java:2503)`).

Blaze at `blaze26`: rebuilds in all three rows (in-2). Sequences in `scripts/incremental/seq-probe`:
`id-reuse` (first row; differs: the oracle is stale), `id-reuse-warm` (third row; outputs equal,
the oracle also re-checks the lib action, "1 action cache hit", Blaze does not),
`id-reuse-build-edit` (equal).

# Proposal: lifting the remote fail-safe (2026-12-03)

Binary `~/.cache/blaze/work/i3/bin/blaze31` (checkpoint 47 + the uncommitted D7 stages 4-5 and
the exec-transition memo fix; debug build, so `BLAZE_INCREMENTAL_REMOTE_FAILSAFE=off` applies).
`scripts/incremental/seq-probe run --group remote --failsafe off`, oracle first, one server per
side and sequence, fresh gRPC worker per side for the gRPC sequences.

| Group | Sequences | Result |
| --- | --- | --- |
| 1 | s1-1-grpc, s1-1-disk, s1-1b-grpc, s1-1b-disk, s1-2 | as the oracle (every step: exit code, outputs present, Analyzed and process lines) |
| 2 | salt-local | as the oracle |
| 3 | cache-onoff-disk, cache-onoff-grpc | as the oracle (the count difference of round 2 is gone; see below) |
| 4 | mode-test, mode-run | as the oracle |
| 5 | no-remote-between | as the oracle |
| 6 | s1-1-tree, s1-1-runfiles, s1-1-twice | as the oracle |
| 7 | failed-between | as the oracle |
| 8 | s1-1-grpc-same-id, s1-2-same-id | differ: on a repeated `--invocation_id` the oracle runs nothing (Bazel's own staleness, section "The repeated invocation id on the oracle"); in s1-2-same-id Blaze's server panics at `blaze_buildtool/src/buildtool/execution_progress_receiver.rs:196` (the port of `Preconditions.checkNotNull` in `ExecutionProgressReceiver.evaluated`, `J:buildtool/ExecutionProgressReceiver.java:130`), a check the oracle also fails in other repeated-id sequences (the NullPointerException of the fuzz run); not a remote-cache path |

Group 3 (round 2: adding a cache re-analyzed 6 packages / 10 targets against the oracle's 2 / 4):
on `blaze31` the step that adds `--disk_cache` loads 1 package and configures 2 targets on both
sides, and the dirtied, changed and built values per function are equal except one `BZL_LOAD`
more built by Blaze (open, a count). The cause was the Blaze-only graph discard of the loading
signature, replaced by Java's mechanisms (package locator invalidation, precomputed repository
options).

The fuzz runs judge the same paths with random edits: seed 21 (80 rounds) and the soak (seed 50,
300 rounds, `--disk_cache` on for 220 of them) had 0 mismatches against the oracle and against a
clean build, with the fail-safe on (the graph discarded on every command with a cache); the
sequences above are the evidence with it off.

Proposal: remove the fail-safe (`remote_fail_safe_enabled`, the `kept.remote` / `remote` test in
`build_evaluator`, and the debug switch). Effects: the kept graph is used with a remote cache, a
disk cache and remote execution, as Java does; the per-command discard with a cache, the cause of
the remaining memory growth of the D7 soak (8.6 MB per round with a cache, 0.2 MB without), goes.
Group 8's panic belongs to the repeated-id path of the Skymeld port, with or without the fail-safe.

# Heap ownership after D7

Root asked for this on 2026-12-03, after the server-mode crash of checkpoints 49-50 (stage 5
removed the `@_builtins` keep-alive while two memos that outlive a command still held builtins
functions). It lists every place that stores a frozen Starlark value beyond the evaluation that
made it: Skyframe values, memos and caches of any lifetime, arena slots, statics and
thread-locals. For each one it says what owns the heap and for how long, measured against the
holder's own lifetime. Tree: ebfc600 plus the uncommitted work listed at the end.

## How the list was made

- `scripts/incremental/heap-holders run --paths` (new). It is a type-containment scan over
  `crates/*/src`, tests excluded:
  - The seeds are the starlark-rust handles (`FrozenValue`, `OwnedFrozenValue`,
    `FrozenHeapRef`, `FrozenModule`, `FrozenRef`, `OwnedFrozenRef`, `FrozenStringValue`,
    `FrozenValueTyped`) and Blaze's `StarlarkCallable`.
  - A struct or enum is marked when its body names a marked type, repeated until nothing
    changes. A name is looked up in the using crate first.
  - The output is three lists: the marked value types of Skyframe keys (`type Value = T`), the
    build-arena slots, and the statics and thread-locals.
  - It over-approximates. Generic names merged within a crate (`Entry`, `Value`) produce false
    chains; those were checked by hand and are left out below.
- Every `OwnedFrozenValue::new`, `owned_frozen_value`, `unchecked_frozen_value`,
  `StarlarkCallable::new` and `FrozenHeapRef::default()` site, read by hand.
- For each marked Skyframe value type: its `values_equal`. Change pruning is the only place
  where the evaluator reads an old value against a new one.
  - None of the types below compares frozen values. All of them except
    `PackageDeclarationsValue` keep the default "never equal".
  - `PackageDeclarationsValue` compares the declarations' data, not `module_heaps`.
  - `StarlarkCallable`'s own `==` is Starlark equality and reads both values. It now checks
    both handles first (below).

Two kinds of ownership appear in the table:
- **self**: the holder holds a reference to the heap, through an `OwnedFrozenValue` with the
  right owner, a `FrozenModule` or a `FrozenHeapRef`. The heap lives at least as long as the
  holder.
- **dep**: the holder keeps owner-less handles (`StarlarkCallable`, bare `FrozenValue`). A
  Skyframe dependency of the holder owns the heap. The heap lives as long as that dependency's
  value. Skyframe replaces a dependency's value only after invalidating the holder, so the
  handle is valid while the holder is clean. A dirty holder's last value can point into a
  freed heap; it is safe only as long as nothing reads a dirty value (see "Open" below).

## Skyframe values

| Value (file) | Frozen data held | Owner of the heap (field) | Owner's lifetime against the holder |
| --- | --- | --- | --- |
| `BzlLoadValue` (blaze_sky_loading/src/bzl_load.rs:230) | the module and everything reachable from it | self: `module: FrozenModule`; the builtins heaps its globals reach: `builtins_heaps: Vec<FrozenHeapRef>` | same object |
| `StarlarkBuiltinsValue` (starlark_builtins.rs:163) | the injected builtins environment | self: each `EnvEntry.value: OwnedFrozenValue` (blaze_packages/src/builtins/env.rs:251), owned by its module's heap (`value.owner()`, env.rs:363, starlark_builtins.rs:285); also `KeepAlive` below | same object |
| `PackageValue`, `PackageDeclarationsValue`, `PackagePieceValueForBuildFile`, `PackagePieceValueForMacro`, `NonFinalizerPackagePiecesValue`, `MacroInstanceValue`, `GenQueryScopeValue` (package_function.rs:102, package_pieces.rs) | targets → `Rule` → `RuleClass` (rule implementation, `initializer`, `subrules`, `starlark_parent`), `Attribute` (`TransitionFactory`, `AspectsList`, `StarlarkComputedDefaultTemplate`, implicit-outputs callbacks), `MacroClass` (implementation): all `StarlarkCallable` | self: `PackageDeclarations::module_heaps: RwLock<Vec<FrozenHeapRef>>` (blaze_packages/src/package/package.rs:244). Filled by package_function from the load map, the prelude and `StarlarkBuiltinsValue::heaps()`. Each module's heap references the heaps of its own loads. Every target holds its `Arc<PackageDeclarations>` | same object (a `Rule` or `MacroInstance` taken out of the package carries the declarations with it) |
| `ConfiguredTargetValue` (blaze_analysis/src/configured_target_key.rs:215) | providers (`ProviderInstance::Info/Legacy(OwnedFrozenValue)`, provider_map.rs:39), `default_info: OnceLock<OwnedFrozenValue>`, actions: `map_each` and `StarlarkObject` command-line items, `StarlarkActionResourceSetBuilder.fn_`, map action templates (`FrozenModule`) | self: each `OwnedFrozenValue`'s owner is the analysis module's frozen heap (`FrozenAnalysisKeepAlive::get_owned`) or a native info's own heap (`freeze_native_info`). The analysis heap adds the package's `module_heaps` (starlark_rule_configured_target_util.rs, `module.frozen_heap().add_reference`) and the heaps of the depsets it reads (`depset_value` → `access_owned_frozen_value`) | same object |
| `AspectValue` (blaze_analysis/src/aspect_value.rs:24), `TopLevelAspectsValue`, `BuildDriverValue` (via `TopLevelSkyValue`) | the configured aspect's providers and actions (as above). `aspect: Aspect` → `Arc<AspectDefinition>`: `subrules`, the propagation predicate, the edges suppliers, all `StarlarkCallable` | providers: self (the aspect's analysis heap also references the aspect's module: `StarlarkAspectFactory.owner`, starlark_aspect_factory.rs:51). Definition: dep, the `BzlLoadValue` of the aspect's .bzl, which `AspectFunction` requests (`load_starlark_aspect`, `bzl_load_key_for_starlark_aspect`). When the aspect returned providers, the analysis heap above also keeps it | while the holder is clean |
| `LoadAspectsValue` (aspect_key_creator.rs:680) | the top-level `--aspects` as `Aspect`s (as above) | dep: the `BzlLoadValue`s it requests; also `KeptBzlHeaps` (arena, below; `keep_bzl_heap_alive`, load_aspects_function.rs:130) | the arena outlives the graph |
| `CqueryTransitionResolverValue` (blaze_sky_analysis/src/cquery_transition_resolver.rs:44) | `PrerequisiteMap` → `DependencyKind` → `Arc<Attribute>` (transition factories, computed-default templates: `StarlarkCallable`) | dep: the `PackageValue` of the target (its `module_heaps`) | while the holder is clean |
| `RepoDefinitionValue` (blaze_repo_rules/src/repository/repo_definition.rs:237) | `repo_rule: Arc<RepoRule>`: `impl_: OwnedFrozenValue` with an **empty** owner (repository_module.rs:359; a real owner would make the defining module's heap own itself through `RepoRuleData`) | self: `RepoDefinition::owned_heaps: Vec<FrozenHeapRef>` (repo_definition.rs:51): the module the rule was looked up in plus the builtins heaps (`BzlLoadValue::get_owned_heaps`). That module's heap references the defining module through its loads | same object |
| `RepoFileValue` (blaze_sky_loading/src/repo_file.rs:97) | `package_args_map: Option<OwnedFrozenValue>` | self: the REPO.bazel module's heap (`module.owned_extra_value()`, repo_file.rs:323) | same object |
| module extension evaluation (`RunnableExtension`, runnable_extension.rs:267) | `Arc<ModuleExtension>`: `implementation: OwnedFrozenValue` (module_extension.rs:23) | self: `value.map(...)` of the module global (repository_module.rs:489) keeps the defining module's heap | lives for the evaluation; the extension's value holds only data |

Value types that hold no frozen value (`BuildOptions` among them: a Starlark option holds a
`repr` string, not a value) are not listed. The scan marks none of them once enum variant names
are excluded.

## Arena slots (blaze_util::build_arena)

The arena is released only when no evaluator exists (every `SkyframeExecutor` and
`BzlLoadFunction` holds a lease), and only by the server after a command. `PER_COMMAND` slots
are emptied at `end_command`, which the dispatcher calls after every command
(blaze_runtime/src/dispatcher.rs), while the command's evaluations and graph are still alive.

| Slot (file) | Frozen data | Owner of the heap | Owner's lifetime against the slot |
| --- | --- | --- | --- |
| `KeepAlive` (bzl_load.rs:799) | the `FrozenModule` of every `@_builtins` module | self | the arena's life. This is the stage-5 point: builtins handles in the graph and in native rule classes rely on it |
| `KeptBzlHeaps` (bzl_load.rs:815) | heaps of the modules of top-level `--aspects` | self | the arena's life |
| `ConvertedTransitions` (blaze_analysis/src/config/transitions.rs:305), PER_COMMAND | `Arc<StarlarkDefinedConfigTransition>`: `object`, and `implementation` with an empty owner (transitions.rs:1059) | the `module_heaps` of the package whose rule or attribute names the transition (held by the converting evaluation and by the graph for the command); for `@_builtins` transitions, `KeepAlive` | emptied at the end of the command, before the package can be reloaded |
| `Loaded` (blaze_sky_analysis/src/dependency_resolver.rs:733), PER_COMMAND (since 12-03) | the exec transition provider (`StarlarkDefinedConfigTransition`, built by `convert_transition` from `StarlarkCallable::of_owned`) | `KeepAlive` (the default exec transition is in `@_builtins`) or the `BzlLoadValue` of `--experimental_exec_config`'s .bzl, requested in this command | per command. Before 12-03 it lasted for the arena: **the crash** |
| `StarlarkTransitionCache` (blaze_analysis/src/config/starlark_transition.rs:661), PER_COMMAND | no frozen value (`BuildOptions`); keyed by the address of an `Arc` in `ConvertedTransitions` | (address key) | per command, like the `Arc`s it names (an address from an earlier command may name another transition) |
| `MapEachAdaptors` (blaze_actions/.../starlark_custom_command_line.rs:1791), PER_COMMAND | `map_fn: OwnedFrozenValue` | self | per command |
| `NativeSetMemo` (blaze_analysis/src/rule/depsets.rs:52), PER_COMMAND | depsets `OwnedFrozenValue` | self | per command (`depset_value_in_command` relies on it) |
| `ActionInputSets`, `BuildDriverStates`, `ByFilename`, `LoadingPhaseHeaderInfos`, `SkymeldStates` | none | none | none |

## Statics and thread-locals

| Item (file) | Frozen data | Owner | Lifetime |
| --- | --- | --- | --- |
| `DEBUG_BINDINGS`, `MODULE_GLOBALS` (blaze_starlark/src/debug.rs:102, 270) | debugger bindings (`OwnedFrozenValue`), module globals (`FrozenModule`) | self | the process (debugger only) |
| `EMPTY` (instrumented_files_info.rs:76), `EMPTY_DEPSETS` (depset.rs:585), `EMPTY_PROVIDERS` (configured_aspect.rs:35) | values on their own frozen heaps | self | the process |
| `AUTOLOAD_SYMBOLS` (precomputed, blaze_sky_loading/src/precomputed.rs:56) | `StarlarkEnv` entries | self (`EnvEntry.value`) | while set |
| `DEFINITION_CACHE` (blaze_packages/src/aspect/aspect.rs:25) | `AspectDefinition`s of **native** aspects only (`Aspect::for_native`) | no handle; native definitions hold no `StarlarkCallable` | the process |
| `NAME_ATTRIBUTE`, `VISIBILITY_ATTRIBUTE`, `ATTR`, the native base rule classes, `LateBoundDefault`s, `ComputedDefault`s, `RuleClassProvider` (runtime-lifetime) | none: native Rust attributes and rule classes. The types can hold a `StarlarkCallable`; these instances do not (the provider is built only from Rust definitions, rule_class_provider.rs `Committer`) | none | the process |
| thread-local `CURRENT` (blaze_analysis/src/skyframe_env.rs:17, blaze_sky_exec/src/discovery_env.rs:26), `LISTENER_ENVS` (repo_rules thread.rs:52) | pointers to the evaluation's environment (scan chain through a merged `Entry`: no frozen value) | none | the evaluation |

## Handles without an owner, and what keeps each one valid

| Handle | Sites | What keeps the heap alive |
| --- | --- | --- |
| `StarlarkCallable` (FrozenValue plus arena stamp plus, now, heap stamp) | made in value_cell.rs (`PendingValue::new`, during .bzl execution), aspect.rs (`aspect_handle_of`, `aspect_info_of_frozen`, `as_frozen_aspect`), load_aspects_function.rs, dependency_resolver.rs `convert_transition`, skyframe_executor.rs `adjust_for_exec_with_evaluator` | the holder's owner per the tables above: a package's `module_heaps`, a `BzlLoadValue` dependency, `KeepAlive`, `KeptBzlHeaps` |
| `StarlarkCallable::to_owned_frozen_value` (empty owner) | transient calls (`call_frozen`), `StarlarkDefinedConfigTransition::from_parts` | the same as the handle it came from; the transition is held only by per-command memos and by graph values of the same package |
| `RepoRule.impl_` (empty owner) | repository_module.rs:359 | `RepoDefinition::owned_heaps`; a module extension's `BzlLoadValue`; the exported value lives on the heap itself |
| `as_frozen_aspect` (`&'static`) | aspect.rs:769 | the caller holds the module for as long as it uses the reference (comment corrected) |
| `unchecked_frozen_value` | info.rs:94 (borrow of the owner), target_value.rs:158 and aspect_base_target_resolved_toolchain_context.rs:271 (providers held by the graph of the running evaluation), java_plugin_info.rs:237 and java_plugins_flag_alias.rs:118 (a temp heap inside the owner's borrow), load_aspects_function.rs (`KeptBzlHeaps`), module_info_extractor.rs:106 (`self.module`), depsets.rs (the sub-depset's heap added to the new heap; the per-command memo) | as stated in each site's SAFETY comment |

## The debug-build check

`blaze_starlark::heap_stamp` (new) is a liveness stamp per module heap:
- `exec_module_with_context` (bzl_load.rs) puts a sentinel value on the module's frozen heap
  before the module executes. Its `Drop` runs when the heap is freed and clears a flag.
- The stamp goes in the thread context while the module executes. After freezing, the frozen
  heap is registered as the stamp's owner.
- `StarlarkCallable` carries the stamp:
  - a handle made during a module's execution takes the module's stamp;
  - one made from an owned value (`StarlarkCallable::of_owned`) takes the owner's stamp.
- `StarlarkCallable::raw_value` (every read, and `==`) asserts the heap is alive.
  `StarlarkDefinedConfigTransition::from_parts` takes the handle's stamp and asserts it at every
  read of the object or the implementation.
- A holder that outlives the heap now panics with a message at the first use, where the
  checkpoint-50 crash was a SIGSEGV or `!self.is_forward()`.
- In release builds the stamp is a zero-sized type and the functions do nothing.

The check covers the owner-less handles: the rule, attribute, aspect, macro and transition
handles, and the `Loaded` memo. `RepoRule.impl_` and the handles made by
`aspect_info_of_frozen` and skyframe_executor.rs carry no stamp (`UNKNOWN`); the arena stamp
still applies to them.

Runs with the check: see "Results" below.

## Open

- **Reading dirty values.** The "dep" rows (`AspectValue` definitions,
  `CqueryTransitionResolverValue`) are valid while clean.
  - `dump --skyframe=value` (blaze_runtime/src/commands/dump.rs:223) and
    `build_remote.rs:797` iterate `Evaluator::get_values()`, which includes the last value of
    dirty nodes.
  - Suppose a later command re-evaluated the aspect's `BzlLoadValue` but not the
    `AspectValue`. A printer that reads the definition's callables would then read freed
    memory; with the check, it panics instead.
  - The fix, if wanted: give `AspectValue` (and the cquery resolver value) the module heap as a
    field (`FrozenHeapRef` from `load_starlark_aspect`'s owner). That turns "dep" into "self" at
    the cost of keeping the old module until the holder is re-evaluated.
- **Stage 5** (releasing the builtins heaps) stays backed out. The `KeepAlive` row is what it
  would remove. It would need every holder of a builtins handle to own the builtins heaps:
  native rule classes built from builtins (`StarlarkBuiltinsValue` users), the exec
  transition, and `RuleClassProvider`-level caches.

# Round 3 (2026-12-03-skyframe-i3-round3.md, STOP at ebfc600)

Binaries:
- `blaze31`: debug, tree of 12-03 morning, no fix.
- `blaze32`: debug, 4c80c2b2 plus the working tree at 18:40, including the fix below and
  `blaze_starlark::heap_stamp`.

Sequences: `scripts/incremental/reuse-check` (expected lines and file contents from the oracle).

## S1-D and S1-E: providers of a merged target

The fix is the analysis thread's (task ea-8, found from `aspect_test`).
`StarlarkTarget::get_value` and `at` (crates/blaze_analysis/src/configuredtargets/target_value.rs)
and `ToolchainAspectsProviders::at` (toolchains/aspect_base_target_resolved_toolchain_context.rs)
now return each provider as `heap.access_owned_frozen_value(&provider)`. The reading heap
records a reference to the provider's frozen heap. When the module of the implementation
freezes, starlark-rust copies the heap's references into the frozen heap (`Module::freeze`,
`frozen_heap.add_reference(r)` for every `heap.referenced_heaps()`). So:
- **S1-D.** The `DefaultInfo` built for a merged target on each access (`get_default_info`,
  `Merged => build()`, as Java's `DefaultInfo.build(this)`) is owned by the reading evaluation's
  heap while the implementation runs. If the implementation keeps it in a returned provider,
  the frozen module owns it too.
- **S1-E.** The merged `OutputGroupInfo` (and `AnalysisFailureInfo`) taken from the
  `MergedConfiguredTarget` is owned by the dependent's frozen heap once stored in a provider. It
  no longer dies with the merged target.

Every access path that hands a merged target's frozen value to Starlark goes through an owner
now:

| Path | How the heap is owned |
| --- | --- |
| `dep[P]` | `access_owned_frozen_value` |
| `dep.output_groups` | `access_owned_frozen_value` |
| the legacy fields | `access_owned_frozen_value` |
| `dep.default_runfiles`, `dep.data_runfiles`, `dep.files_to_run` | through `DefaultInfo`, read via `access_owned_frozen_value` |
| `dep.files` | `depset_value(heap, ...)`, also `access_owned_frozen_value` |
| `dep.actions`, `P in dep`, `dep.label` | no frozen value returned (Rust actions, labels and booleans allocated on the reader's heap) |
| the toolchain context of an aspect | the same fix |
| native readers: `get_info`, `JavaPluginInfo::get`, the java plugins flag alias | the `OwnedFrozenValue` is held for the whole read, or read through a temporary heap inside its borrow; no frozen value is stored |

Evidence:
- `reuse-check --scenario merged-target` is the reviewer's q4: `build //m:c`, `build //m:e`, an
  edit of m/BUILD, `build //m:c //m:e`, with `c.list` and `e.list` compared to the oracle.
  - Oracle: ok.
  - blaze31: the server crashes at the second command (exit 37, a hashbrown panic under the
    output group lookup) and again at the fourth.
  - blaze32: every line equal to the oracle: the Analyzed lines (13 targets, 6 aspect
    applications), the process lines, and both files.
- New fixture tests, crates/blaze_runtime/tests/merged_target_providers_test.rs:
  - `default_info_of_a_merged_target_stays_valid_in_the_implementation` (S1-D, three
    re-analyses);
  - `merged_provider_kept_by_the_dependent_stays_valid_in_a_later_command` (S1-E).
  - The analysis thread's `aspect_default_info_test` covers `aspect_test`.
  - Run on the working tree at 19:20 (`cargo-capped test -p blaze_runtime --test
    merged_target_providers_test --test aspect_default_info_test`): 3 passed, 0 failed.
  - The two new tests were not run against the tree without the fix (that would mean reverting
    the analysis thread's edit). The evidence of failure before the fix is the
    `merged-target` scenario on blaze31.
- S1-D is the cause of `aspect_test#test_aspect_default_info_files_generated` (the analysis
  thread's reproduction: 1 of 6 repeated builds failed before, 20 of 20 pass after).

## S2-1: notes and the debug check

- The notes in `starlark_callable.rs`, `value_cell.rs`, `transitions.rs`, `aspect.rs`
  (`as_frozen_aspect`, `aspect_handle_of`) and `load_aspects_function.rs` now name the
  per-value owners (section "Heap ownership after D7" has the table).
- The arena stamp is documented as covering arena releases only.
- The new debug-build check, `blaze_starlark::heap_stamp`, sees a freed module heap:
  - BZL_LOAD puts a sentinel on each module's frozen heap; dropping the heap clears its flag.
  - `StarlarkCallable` (on every read and on `==`) and the transitions made by
    `StarlarkDefinedConfigTransition::from_parts` assert that the flag is still set.
  - Unit tests: 3 pass. The four `reuse-check` scenarios pass on blaze32 with the check on.

## S4

The stale "arena released after every command" comments are corrected:
- `bzl_context.rs` (`ByFilename`);
- `execution_seam.rs` (`SkymeldStates`).

## Found on the way

- `discard_graph_edges_test#test_dump_after_discard_incrementality_data` (lost in the
  checkpoint-51 server run):
  - Cause: Blaze dropped a `--notrack_incremental_state` graph at the end of its command and
    reset at the next command's start.
  - Java keeps the evaluator until the next `sync` (`evaluatorNeedsReset`,
    `J:skyframe/SequencedSkyframeExecutor.java:274`), so `dump` after such a build still sees
    it.
  - Ported in crates/blaze_sky_top/src/incremental.rs: `evaluator_needs_reset`,
    `reset_if_needed` in the first `build_evaluator` of a command, and `put_back` keeping an
    untracked graph until the next sync. The untracked graph is still not passed between one
    command's executors.
  - blaze32: the whole target passes 19 of 25. The 6 failures are the `jmap` functions (see
    the report).

## Open from this round

- S2-3 (the extra-action context), S2-4 (memory that lives as long as the graph), S2-5 (first
  cquery: 7 packages against 6; an analysis failure: 0 processes against 1 internal): next.
- S1-F went to the execution thread.

# The JVM-inspecting tests (jmap): what each checks and what Blaze frees

Root's question (2026-12-03). Nine suite functions count Java objects in the server with
`jmap -histo:live`; Blaze has no JVM, so they cannot pass as written. What each checks, and
the evidence for Blaze, from `scripts/incremental/retained-objects`:
- Blaze side: graph node counts per function after the command (`dump --skyframe=count`).
- Oracle side: the same, plus jmap class counts.
- Binary: blaze31 (debug).

| Function | What it checks | Oracle | Blaze |
| --- | --- | --- | --- |
| `nonincremental_builds_test#test_inmemory_state_present_after_build` | after a default build the server still holds a `GenRuleAction` and node entries | CT 10, PACKAGE 6, ACTION_EXECUTION 2; jmap GenRuleAction 1, IncrementalInMemoryNodeEntry 578 | equal node counts (CT 10, PACKAGE 6, ACTION_EXECUTION 2): the graph and its actions are kept |
| `nonincremental_builds_test#test_inmemory_state_absent_after_build_with_nokeep_state` | after `build --nokeep_state_after_build` no action and no node entry is left | all 0; jmap all 0 | all 0 (`resetEvaluator` in `afterCommand`, dispatcher.rs; the D7 arena is released with the graph) |
| `discard_graph_edges_test#test_actions_not_deleted_after_execution` | with `--discard_analysis_cache --notrack_incremental_state`, the `GenRuleAction` is still present after the build | CT 2, ACTION_EXECUTION 2; jmap GenRuleAction 1, NonIncrementalInMemoryNodeEntry 531 | at blaze31: 0 nodes (an untracked graph was dropped at the end of the command). Since the deferred reset of round 3 (`evaluator_needs_reset`, kept until the next sync, as Java) Blaze keeps that graph too; to be re-measured on blaze33 |
| `discard_graph_edges_test#test_rules_with_no_actions_deleted_if_not_top_level` | under the same flags, a rule target without actions that is not top-level is deleted after analysis: 2 `RuleConfiguredTargetValue` when both are top-level, 1 when only `:top` is | jmap 2, then 1 | at blaze31: 0 and 0 (graph dropped). Blaze does not delete a CT without actions mid-build (Java's `discardPreExecutionCache` with `--discard_analysis_cache`); see "Open" below |
| `discard_graph_edges_test#test_aspects_with_no_actions_deleted_if_not_top_level` | the same for aspect values: 2, then 1 `AspectValue` | jmap AspectValue 2, then 1 | as the previous row |
| `discard_graph_edges_test#test_packages_cleared`, `..._nobatch`, `..._implicit_noincrementality_data` | `jmap` of the server **during execution** (a genrule runs it): with `--nodiscard_analysis_cache` ≥ 9 packages, ≥ 18 CTs, ≥ 100 incremental node entries. With `--discard_analysis_cache --notrack_incremental_state`: ≤ 1 package, ≤ 40 CTs, ≤ 336 modules, ≥ 100 non-incremental entries, ≤ 10 incremental entries. Java clears packages and configured targets after analysis, before execution | not measurable outside the test (the count is taken by the build's own action) | no equivalent probe (a Blaze command cannot be inspected while it runs). By the code: Blaze keeps packages and configured targets until the end of the command (`put_back`'s PORT note), so during execution it holds what Java has dropped |
| `discard_analysis_cache_test#test_aspect_and_configured_target_cleared` | after `build --discard_analysis_cache` ≤ 20 `RuleConfiguredTarget` objects and 0 `Aspect` objects remain | nodes CT 9, ASPECT 1 (the nodes stay); jmap RuleConfiguredTarget 6, Aspect 0 (their values are cleared) | nodes CT 9, ASPECT 1, with their values: Blaze keeps the configured targets, aspects and their Starlark heaps until the next command |

Summary:
- Blaze frees the same as Java after a normal build and after `--nokeep_state_after_build`.
- It never frees earlier than Java now (the untracked graph is kept to the next sync, as Java
  does).
- It frees later than Java in one case: what Java's `clearAnalysisCache` /
  `discardPreExecutionCache` drop after analysis under `--discard_analysis_cache`.
  - Configured target and aspect values, packages under `--notrack_incremental_state`, and
    configured targets without actions that are not top-level.
  - That port is root's item 2 of 2026-12-03 (evening), next after the fail-safe.

# Proposal: remove the remote fail-safe (2026-12-03, evening)

Binary `~/.cache/blaze/work/i3/bin/blaze33`:
- debug build of c8ef93d0 plus the working tree at 19:40;
- run with `BLAZE_INCREMENTAL_REMOTE_FAILSAFE=off`, so the kept graph is used with a remote
  cache, a disk cache and remote execution, as Java does.

## What was ported for it (this round)

- **The `TopLevelArtifactContext` record in the keys.**
  - Java's `BuildDriverKey`, `TargetCompletionKey`, `AspectCompletionKey` and
    `TestCompletionKey` carry the whole record: `runTestsExclusively`, `expandFilesets`,
    `outputGroups` and `forRunCommand` (`J:analysis/TopLevelArtifactContext.java:27`;
    `BuildDriverKey.equals`/`hashCode`).
  - Blaze's carried only the output groups. A `run` after a `build` therefore reused the build's
    completion nodes, and under `--remote_download_minimal` nothing downloaded the run target's
    runfiles: `build_without_the_bytes_test#test_incremental_run_command_with_no_check_output_files`
    (Bazel issue 20843) failed as soon as the graph was kept.
  - Fix: `blaze_sky_exec::keys::TopLevelArtifactContextFlags` is part of all four keys' identity,
    filled from the request (`RuntimeExecutionPhase::top_level_artifact_context_flags`,
    `SkyframeBuildView` args). `java_result_map_order` re-exports it.
- **Already in place and checked by the sequences below:**
  - `RemoteOutputChecker.maybeInvalidateSkyframeValues` (blaze_remote `remote_module.rs`, with
    the kept graph's `delete`);
  - `setSaltAndDeleteActionsIfChanged`;
  - the output check with the remote output checker's `shouldTrustMetadata` (TTL) in
    `detect_modified_output_files`;
  - `RemoteOutputService.startBuild`'s `EVERYTHING_MODIFIED`, with `--noexperimental_check_output_files`
    giving `NOTHING_MODIFIED`;
  - the action cache's remote entries (`ActionCacheChecker.shouldTrustMetadata`).

## Evidence

- **Suite functions, focused, against `blaze33` with the fail-safe off:**
  - `build_without_the_bytes_test`, whole target: 63 of 63. Root's three fail-safe functions
    pass (`#test_downloads_toplevel`, `#test_downloads_toplevel_change_toplevel_targets`,
    `#test_remote_cache_eviction_retries_toplevel_artifacts`), and so does
    `#test_incremental_run_command_with_no_check_output_files`. With the fail-safe off and
    without the key change (blaze32) the last one failed.
  - `remote_execution_test#test_remote_default_exec_properties_invalidation`: passes.
  - `remote_repo_contents_cache_test#testMaterializedFileIsNotTreatedAsDirtied`: passes.
  - `remote_repo_contents_cache_test#testLostRemoteFile_build`: still fails, but no longer
    because of the graph.
    - Blaze now reports the lost file and retries once, as the oracle does.
    - The test expects a second retry ("First restart recovers @my_repo, the next one recovers
      @platforms"): Blaze's second attempt ends with exit 1, not `REMOTE_CACHE_EVICTED`, so the
      dispatcher does not retry again.
    - The remote thread's script `rrc/run.sh` gives the same lines for the oracle and Blaze. The
      difference is in how the second attempt's lost `@platforms` file is classified
      (remote / dispatcher area).
- **`scripts/incremental/seq-probe run --group remote --failsafe off`:** all 17 sequences equal
  to the oracle, 0 differences. That includes the two repeated-invocation-id sequences, which
  differed before the stall-gate fix.
- **`scripts/incremental/fuzz --failsafe off`** (new `--cache` option: every build, test and
  cquery of the Blaze server and the oracle uses its own cache):

| Run | Rounds | vs oracle | vs clean | Not compared (races, SIGINT) | RSS of Blaze A, MB (round 0 / 99 / 199) | RSS of oracle, MB |
| --- | --- | --- | --- | --- | --- | --- |
| seed 71, `--cache disk` | 200 | 0 | 0 | 14 | 434 / 683 / 582 | 412 / 1196 / 1186 |
| seed 72, `--cache grpc` (Bazel's remote worker per side) | 200 | 0 | 0 | 11 | 434 / 913 / 1354 | 472 / 1434 / 1361 |

- **Memory, compared with the fail-safe on (the soak of 2026-12-03 morning):**
  - With the fail-safe on, every command with a cache dropped the graph, at 8.6 MB per round.
  - With it off, the disk-cache run stays flat.
  - The gRPC-cache run grows about 4.6 MB per round to 1354 MB at round 199; the oracle ends
    at 1361 MB. Not yet explained; it is the next measurement (`--remote_download_toplevel`
    metadata of the kept graph is a candidate).

## Proposal

Remove the fail-safe:
- `remote_fail_safe_enabled`;
- the `kept.remote || remote` test in `build_evaluator`;
- the `remote` fields of `KeptGraph` and `ExecutorHandle`;
- the debug switch `BLAZE_INCREMENTAL_REMOTE_FAILSAFE`.

Effects:
- The kept graph is used with remote caches, disk caches and remote execution, as in Java.
- The six suite functions that wait on it are covered (five pass now; the sixth is the retry
  classification above).
- The builtins set reloaded per command with a cache (round 3, S2-4) goes away.
- The server stops reloading every package on every build with a remote cache (the remote
  thread's note).

The change is about 40 lines in `incremental.rs`; I make it as soon as root rules.

## Done (root's ruling of 2026-12-03, late evening)

- `remote_fail_safe_enabled` (crates/blaze_sky_top/src/incremental.rs) is now off unless
  `BLAZE_INCREMENTAL_REMOTE_FAILSAFE=on` is in the server's environment, in any build. The
  switch is the way back for one checkpoint; then it goes, together with the `remote` fields of
  `KeptGraph` and `ExecutorHandle`.
- Tools follow the switch:
  - `fuzz --failsafe` and `seq-probe --failsafe` default to `off` and set the switch only for
    `on`;
  - `reuse-check --disk-cache` and `remote-seq` no longer set it.
- Checked on `blaze34` (debug build of a0cbb47d plus the working tree at 21:10, run without the
  switch, as shipped):
  - `reuse-check`: basic, cc-test, exec-reload (now with the oracle's `1 packages loaded, 6
    targets configured` after the `--compilation_mode` change), merged-target, and basic with
    `--disk-cache`: all ok.
  - `seq-probe --group remote`: 17 sequences, 74 compared steps, 0 differences.
- `remote_repo_contents_cache_test#testLostRemoteFile_build` goes to the remote thread (the
  second attempt's exit code).

# Design: `clearAnalysisCache` / `discardPreExecutionCache` (`--discard_analysis_cache`)

1. **When.** `SkyframeBuildView.analysisFinishedCallback` (after analysis, before execution;
   `J:skyframe/SkyframeBuildView.java:937`) calls `clearAnalysisCache(analyzedTargets,
   analyzedAspectKeys)`, which runs `discardPreExecutionCache` with `ANALYSIS_REFS_ONLY` when
   incremental state is tracked and `ALL` when it is not (`SequencedSkyframeExecutor.java:466`).
2. **What Java clears.** Over every done node (`InMemoryGraph.parallelForEach`):
   - With `ALL`, the loading nodes (PACKAGE except the packages of top-level targets and aspects,
     BZL_LOAD, BZL_COMPILE, GLOB) are removed from the graph (`graph.remove`).
   - A CONFIGURED_TARGET or ASPECT value that is not top-level, without actions, under
     `--notrack_incremental_state`, is removed.
   - A value in the empty-options configuration is kept.
   - Every other analysed value gets `clear(!topLevel)` (`SkyframeExecutor.java:1393`).
3. **What `clear(clearEverything)` drops.**
   - CT values (`AbstractConfiguredTargetValue.clear`): the configured target, only if
     `clearEverything`, and the transitive packages always.
   - `AspectValue.clear`: the aspect and the providers if `clearEverything`; the `…WithTransitivePackages`
     subclass also drops the transitive packages and the key.
   - The actions (the value's `getActions()`) are kept, since execution needs them;
     `writesOutputToMasterLog` is a stored boolean for the same reason.
4. **What later readers see.**
   - `isCleared()` is true when the configured target or the aspect is null.
   - Execution reads only the actions, and the top-level values, which are not cleared to null
     (the completion functions read their configured target).
   - The next command deletes every cleared value (`shouldDeleteOnAnalysisInvalidatingChange`:
     `v.isCleared()`), and `getSkyframeStats` skips cleared aspects.
5. **Blaze.**
   - `ConfiguredTargetValue` holds the configured target and the transitive packages in
     `RwLock<Option<…>>`; `AspectValue` holds the aspect, the providers, the transitive packages
     and the key the same way. The actions stay a plain `Vec`.
6. **Readers.**
   - `get_configured_target()`, `get_aspect()` and `get_providers()` return owned clones (the
     types are `Arc`-backed). A reader that runs after the value was cleared panics with Java's
     `IllegalStateException`-style message ("… of a cleared value"): the readers that must not
     run fail loudly.
   - `is_cleared()` is added, plus `…_or_null()` accessors for the readers Java lets see null:
     the deletion predicate, the stats, and `dump`'s value printers.
7. **Graph walk.** A new `Evaluator::discard_done_nodes(f)` gives `f` each done node's key and
   value and removes the node when `f` says so: Java's `parallelForEach` + `graph.remove`, no
   reverse-dependency bookkeeping, as Java.
8. **Call point.**
   - `skyframe_build_view::analysis_finished_callback` calls
     `SkyframeExecutor::clear_analysis_cache(top-level targets, top-level aspect keys)` when the
     command discards the analysis cache, on both the merged and the non-merged path.
   - `put_back` keeps only the flags it sets now (`skyframeAnalysisWasDiscarded`,
     `lastAnalysisDiscarded`), and its PORT note about not clearing goes.
9. **Next command.** `should_delete_on_analysis_invalidating_change` gets Java's first rule (a
   cleared value is deleted), which until now it could not see.
10. **Evidence.**
    - `scripts/incremental/retained-objects` (`ct-aspect`, `rules`, `aspects`, `actions`) against
      the oracle's node counts, and the oracle's jmap counts as the reference.
    - The analysis fixture tests of `--discard_analysis_cache` that exist.
    - The reuse-check scenarios.

## `clearAnalysisCache`: done as designed (2026-12-03, night)

- Implemented as in points 1-9 above. `ConfiguredAspect::Value` holds an `AspectValueView` (the
  value and its providers, taken when the view is made), so a provider read through a
  `ConfiguredAspect` borrows from the view.
- `retained-objects` on blaze35: every per-function node count equals the oracle in the six
  scenarios. That includes the `--notrack_incremental_state` ones (`ALL`: only the top-level
  packages stay) and `ct-aspect` (`ANALYSIS_REFS_ONLY`).
- Ported `SequencedSkyframeExecutorTest.testClearAnalysisCache` (sequenced_skyframe_executor_test:
  3 of 3 pass): after the clear, the configured target is gone.
- The gRPC memory growth is not `ActionInputSets`: seed 73, 120 rounds, Blaze RSS at round 119
  was 924 MB on blaze34 (gRPC), 930 MB on blaze34 (disk cache), and 922 MB on blaze36 with the
  memo per command. The memo stays per command (S2-4). The live-heap split is open.
