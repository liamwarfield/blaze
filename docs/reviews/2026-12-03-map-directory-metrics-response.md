# Response: `map_directory`, materializers, build-metrics event (review 2026-12-03)

Fixer: ea-8. Tree: HEAD `d2cd153` plus the uncommitted working tree of 2026-12-03 ~17:40; binary
`~/.cache/blaze/work/ea-8/blaze-bin` (built 17:36 from that tree). Oracle: Bazel 9.3.2.

## MT-1 (S1): `actionsCreated` per mnemonic is cumulative per server

Fixed. The map is `SkyframeBuildView`'s (`ActionLookupValueProgressReceiver.actionCountByMnemonic`,
not cleared by `reset`), and the build view lives as long as the server, through `clean`:

- blaze_sky_top `incremental.rs`: `SkyframeIncrementalState` (the server's state) holds the map;
  `reset_evaluator` (`clean`) leaves it.
- `skyframe_build_view.rs` `EvaluatedCounts`: the map is shared (`with_action_count_by_mnemonic`);
  `reset` still clears only the four counters. The receiver also counts the values of
  `ACTION_TEMPLATE_EXPANSION` (an `ActionLookupKey` whose value is an `ActionLookupValue`), which
  are evaluated during execution, after the command's analysis event: Java counts them in the
  next command's event (`ExpandedTemplateAction` in the reviewer's input).
- `skyframe_progress_receiver.rs`, `skyframe_executor.rs`: each command's receiver counts into the
  server's map. With one process per command (no kept state) the map starts empty, as a fresh
  JVM's does.

## MT-2 (S1): wall and CPU time missing for `cquery` and `aquery`

Fixed in blaze_runtime `dispatcher.rs`. The cause was not the profiler's start: the dispatcher
stopped and **cleared** the profiler before `afterCommand`, whose `CommandPrecompleteEvent` the
`MetricsCollector` answers, so `getProfileElapsedTime()` read 0 - 0 (`build` posts its precomplete
earlier). Java (`BlazeCommandDispatcher.execExclusively`) calls `runtime.afterCommand` inside the
`try` and stops and clears the profiler in the `finally` after it; only an early return calls
`afterCommand` from the `finally`, after the stop. Both orders are ported (`after_command`'s
`from_finally`), with `BlazeRuntime.afterCommand`'s own `Profiler.stop()` before the modules'
`commandComplete`.

## MT-3 (S1): `artifactMetrics` with four empty sub-messages without an execution phase

Fixed in blaze_runtime `commands/build.rs`. `ExecutionTool.unconditionalExecutionPhaseFinalizations`
runs in the `finally` of `buildTargetsWithMergedAnalysisExecution` and, without Skymeld, in that
of `executeBuild` only (after its `ExecutionStartingEvent`): never for `--nobuild`, `cquery`,
`aquery`, nor a failed analysis without Skymeld. The build path now gates it on Skymeld or the
`ExecutionStartingEvent` (`MetricsCommandSupport::execution_starting_event_seen`); the path of
`cquery`/`aquery` (`stop_request_without_execution`) no longer calls it.

## Non-blocking items

- **MD-1 fixed.** `input_directories` is `Dict.immutableCopyOf`: allocated on the expansion
  module's frozen heap (`starlark_map_action_template.rs`). The other four arguments were frozen
  already.
- **MD-2 fixed.** `actions.map_directory() implementation <name> at <location> may not return a
  non-None value (got <repr>)`, the message of the `EvalException` (no stack), with the function's
  name and location from interpreter patch 0081 (`DefModule::def_name`,
  `DefModule::callable_location`).
- **MD-3 fixed**, and the `resource_set` text (S4) with it: `validate_is_top_level_starlark_function`
  uses `DefModule::is_global` (Java `StarlarkFunction.isGlobal`) and prints the declaration
  location. The two Java tests that waited on it are un-ignored
  (`implementation_with_non_none_return_value_disallowed`, `non_top_level_implementations_disallowed`,
  the latter with Java's message assertion).
- `getProviderKey`'s "unnamed provider" message (root's patch-0081 item): ported, with the instance's
  creation location, which blaze_starlark's `StarlarkInfo` now records (`thread.getCallerLocation()`
  of the provider call and of `struct()`; set in blaze_packages `provider.rs`). This also ports the
  location of "Returning a struct from a rule implementation function is deprecated", which hit
  `unported!` before.
- **`--experimental_record_skyframe_metrics`: still `unported!`.** `getSkyframeStats` is ported for
  `dump --rules` (blaze_runtime `commands/dump.rs`, over the kept graph), but at precomplete the
  graph of a `build` may still be held by its executor rather than the server's state, and with one
  process per command there is no kept graph; reading the right graph there is not done yet.
- **M-5**: the interpreter patch owner's (not changed here).

## Evidence

**Build metrics** (`~/.cache/blaze/work/ea-8/bm-run.sh`, `bm/flat.py`, `bm/filt.sh`): ten commands
with `--build_event_json_file` in one workspace (build, null build, failing execution, failing
analysis, `build --nobuild`, `cquery`, `aquery`, `test` of a Starlark test rule, a second build,
`clean`, a build after it), on a fresh output root per side, in one server (oracle server, Blaze
`BLAZE_SERVER_MODE=daemon`) and with one process per command (oracle `--batch`, Blaze default).
The whole `buildMetrics` message is flattened field by field. Exit codes equal in all 20 commands.
Every remaining difference, all in both modes unless noted:

- `actionData[].actionsCreated`, `actionsExecuted`, `actionCacheStatistics` counts, `runnerCount`,
  `targetMetrics`, `packageMetrics`, `cumulativeMetrics` (cumulative over the server, per process
  with one process per command), `artifactMetrics`, `buildGraphMetrics` action/output/target counts:
  **equal**, also after `clean`.
- `timingMetrics.wallTimeInMs`/`cpuTimeInMs`: present for every command on both sides.
- `timingMetrics.analysisPhaseTimeInMs` of `cquery` and `aquery` in a server: absent in Blaze (the
  warm analysis takes under 1 ms, so the value is 0 and proto3 omits it), 3 and 4 ms in the oracle.
  With one process per command both sides have it (Blaze 48/49 ms, oracle 203/207 ms). A timing
  difference, not a missing field.
- Millisecond times of single actions (`actionData[].systemTime`/`userTime`,
  `actionCacheStatistics.loadTimeInMs`/`saveTimeInMs`): 0 on one side and non-zero on the other in
  some commands, varying from run to run in both directions.
- Declared or known: `memoryMetrics.garbageMetrics` absent (no garbage collector, PORT note),
  `postInvocationSkyframeNodeCount` and the per-function `evaluatedValues`/`dirtiedValues` (graph
  shapes), `networkMetrics` packet counts (machine traffic).

**`numBuilds` on both paths** (root's `ExecutionStartingEvent` item, `nb-run.sh`): 17 commands in a
server without Skymeld: equal to the oracle in all 17; with Skymeld equal except the race of
`//:bad //:good2` without `--keep_going` (which run counts a build differs between runs; same
total).

**map_directory** (`md-run.sh`, the reviewer's workspace `review-providers-2/ws` copied): all 26
cases (`ok` ... `intkey`) built one by one; error lines and exit codes equal to the oracle, among
them `ret` (exit 36, the message above), `mut1` (exit 36, "trying to mutate a frozen dict value"),
`nested` and `lambda` (exit 1, declared at `defs.bzl:97:13` and `:101:52`).

**Unnamed provider** (`upk-run.sh`): a provider made in the implementation (plain and with
`init`), and `struct()` returned from a rule: the three error texts equal to the oracle.

# `ctx.created_actions()`: declared deviation (accepted by root, 2026-12-03)

`ctx.created_actions()` of a `_skylark_testable` rule reads the actions registered so far. Java
registers every action as an object when it is created; Blaze builds an action that holds Starlark
values (`Args`, a `TemplateDict`) after the implementation returns. `created_actions()` therefore
returns a view of each pending action, built from copies (`actions_for_created_actions` in
blaze_analysis `starlark/starlark_action_factory.rs`, `SpawnActionBuilder::copy_for_view`,
`MutableArgs::build_unfrozen`, `template_dict::get_all_unfrozen`); the pending action is not
changed, so the action registered and executed later is the one it is without the call. The
view's `map_each` functions and computed substitutions run in a transient thread over the
implementation's module with prints dropped, as Java's do when `argv`, `content` or
`substitutions` are read; an error of theirs surfaces when the view is read.

Declared deviation (two consequences of the view being a copy):
- The view of a pending action is not the object that is registered later (Java returns the
  registered object itself). Only identity can show it (`==` of two actions compares identity).
- The view runs `map_each` when `created_actions()` builds it; Java runs it when the view's
  `argv` is read. A `lambda` passed with `allow_closure = True` that mutates a list captured from
  the implementation sees its mutation at that moment instead.

Evidence (`~/.cache/blaze/work/ea-8/cpm-run.sh`, `ca-run.sh`): `aquery --output=jsonproto
--experimental_output_paths=strip` of a rule with and without a `created_actions()` call is
byte-equal on the oracle, on Blaze, and between the two (a `map_each` over a generated input whose
path the mapping rewrites, an `Args` write, a lazy template substitution); the view of every
action kind, inside the implementation and from a dependent, is equal to the oracle's, also with a
printing `map_each` (nothing printed) and a failing one (the error at the `argv` read).
