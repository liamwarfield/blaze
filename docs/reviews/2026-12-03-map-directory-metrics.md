# Review: `map_directory`, materializers (open items), build-metrics event (2026-12-03)

Commit read: `ebfc600` (checkpoint 51; code `6b60537`), with `git show`, not the working tree.
Read-only review. Binary `~/.cache/blaze/work/root-runs/blaze-ebfc600` against the oracle (Bazel
9.3.2), one workspace and one output base per side, `--jobs=4`, `--max_idle_secs=60`, servers shut
down, output roots deleted. Scripts and transcripts: `~/.cache/blaze/work/review-providers-2/`
(`run2.sh` and `r2-*.txt`: Blaze with one process per command; `run3.sh`, `r3-*.txt`,
`bep-*.json`, `sum-*.txt`: Blaze with `BLAZE_SERVER_MODE=daemon`). Item 1 of the task is in
`docs/reviews/2026-12-02-small-ports-47.md`, "# Round 2, item 1 (at ebfc600)".

## Verdicts (bound to `ebfc600`)

| Item | Verdict | Blocking |
| --- | --- | --- |
| 2. `ctx.actions.map_directory` | **PASS** | none (MD-1 is S2) |
| 3. Materializers, open items M-1 to M-4 | **PASS** | |
| 4. Build-metrics event for every command | **STOP** | MT-1, MT-2, MT-3 |

## Item 2: `ctx.actions.map_directory`

Read whole against the Java: `blaze_analysis/src/actions/starlark_map_action_template.rs`
(`StarlarkMapActionTemplate`, `ExpandedDirectory`, `StarlarkTemplateContext`),
`map_directory_impl` in `blaze_analysis/src/starlark/starlark_action_factory.rs:2222-2487`,
`blaze_sky_top/src/action_template_expansion_function.rs`; Java
`analysis/actions/StarlarkMapActionTemplate.java`, `analysis/starlark/StarlarkTemplateContext.java`,
`StarlarkActionFactory.mapDirectory` (`:1108`), `skyframe/ActionTemplateExpansionFunction.java`.

Equal to the Java by reading: the implementation runs in the expansion function, once per
expansion, in a fresh module; validation order and texts of the builtin; `computeKey` field for
field (`allInputs`, output directories, `additional_params` with `toIntUnchecked`, execution
requirements, both mnemonics, path mapping with an empty execution info as `getExecProperties`,
environment, function name, transitive `.bzl` digest); `template_ctx.run` in Java's order; the
owner check and its text; error handling of the expansion function.

### S2

**MD-1. The `input_directories` dict handed to the implementation is mutable.** Rust
`starlark_map_action_template.rs:524` (`heap.alloc(AllocDict(expanded_directories))`). Java
`StarlarkMapActionTemplate.java:241` (`Dict.immutableCopyOf`). Input: an implementation with
`input_directories["x"] = 1`: oracle
`Expanding [...] into actions. failed: ... Error: trying to mutate a frozen dict value`, exit 36;
Blaze builds the target, exit 0. The other three dicts and `children` are frozen on both sides.
Fix: a frozen dict.

### S3 (honest gaps)

- **MD-2.** An implementation returning a non-`None` value stops with `unported!`
  (`starlark_map_action_template.rs:556`, crash, exit 37); oracle: `... implementation _ret_impl at
  <file>:30:5 may not return a non-None value (got 1)`, exit 36.
- **MD-3.** A nested function or a lambda as `implementation` stops with `unported!`
  (`starlark_action_factory.rs:1141`, exit 37); oracle: `Error in map_directory: to avoid unintended
  retention of analysis data structures, the function (declared at <file>:97:13) must be declared
  by a top-level def statement`, exit 1. Both need the declaration location of a function.

### S4

- The `unported!` text of MD-3 names a `resource_set` function for an `implementation`.

### Evidence

26 targets (`ws/md/defs.bzl`), each built alone, then a rebuild, an edit of the `.bzl` (comment),
an edit of an `additional_params` value, `clean` and a rebuild, a `--keep_going` build of three,
`aquery`, `dump --action_cache`. Cases the fixer did not use: a failing implementation (`fail`),
two actions writing one output (different and identical), a prefix conflict between two outputs,
an empty input directory, an output declared outside the implementation, `declare_file` in an
input directory, a string executable, a wrong signature, two input and two output directories with
`mnemonic`, `env` and `execution_requirements`, eight argument errors of the builtin.

- Equal to the oracle: every error text and exit code except MD-1 to MD-3; the conflict reports
  with both action keys of the expanded actions and the `ActionTemplateExpansionKey` owner line;
  the outputs and their contents, also when the implementation walks the children in reverse; the
  `repr` of `template_ctx` and `ExpandedDirectory`, `dir()` of both, the attributes of a declared
  file; the empty directory (no action, empty output tree, exit 0).
- In server mode the whole console output of 14 commands is identical, including `aquery` of both
  templates (no `ActionKey` line for a template, inputs and outputs in the oracle's order) and the
  action cache dump compared by output path and digest (the entries of the expanded actions carry
  the same digests).
- Action cache: after the comment edit both sides rerun the implementation and report cache hits
  for all expanded actions; after the parameter edit both rerun three actions and hit two.
- With one process per command Blaze reports one more action cache hit per build than the warm
  oracle server (the tool's genrule is checked again); that is the mode, not this port.

Not read or not checked: `SpawnActionBuilder::build_for_starlark_action_template` and
`Artifact::create_template_expansion_output`; `resource_set`, `exec_group`, `toolchain`,
`use_default_shell_env`; path mapping; the template's own action key against the oracle (nothing
prints it; read only); the unit tests.

## Item 3: materializers, open items

- **M-1 closed.** The constructor accepts list, tuple and `range`, which are Java's `Sequence`
  types. Oracle and Blaze agree on `deps = ()`, `range(0)`, `range(3)` (element error), `"x"`,
  `depset()`, `[1]` and a missing argument, texts and exit codes.
- **M-2 closed.** The fixer's probe rerun at this commit, with my additions: the build with the
  aspect, the `ctx.attr.deps` of the consumer, `cquery 'deps(//mat:bin, 1)'` equal (the order of the
  aspect's `print` lines differs between runs).
- **M-3 accepted.** The reading of the Java is right: `bubbleErrorUp` starts with
  `stateCache.invalidateAll()` (`skyframe/ParallelEvaluator.java:293-295`), so functions rerun from
  fresh state during error bubbling. The other half of the answer (Blaze never restarts a function
  for a missing dependency) is the evaluator's design and was not checked here.
- **M-4 closed.** As P-5 in the round-2 report: the oracle crashes for a non-empty list, and Blaze's
  crash is the same exception at the ported place.

### S2

**M-5. Traceback column of a parameter type error when the argument is a call.** Input:
`MaterializedDepsInfo(deps = depset())` at line 52. Oracle: `File ".../defs.bzl", line 52, column
43, in _bad_impl` (the `(` of `depset()`: Java checks the parameter type while adding the argument,
before the frame's location moves to the outer call). Blaze: `column 29`. The message is equal.
`deps = "x"` gives column 29 on both sides. Probably every builtin with a typed parameter, not
this constructor alone; for the interpreter's owner. Not blocking here.

## Item 4: the build-metrics event

Read: `MetricsModule` (`blaze_runtime/src/bazel_modules.rs:2091-2122`), `MetricsCommandSupport`
(`blaze_runtime/src/commands/bep.rs:3083-3330`), the dispatcher's after-command part
(`dispatcher.rs:985-1025`), the call sites in `commands/build.rs` and `commands/query.rs`,
`EvaluatedCounts` (`blaze_sky_top/src/skyframe_build_view.rs:905-1035`); Java
`metrics/MetricsModule.java`, `metrics/MetricsCollector.java`,
`SkyframeBuildView.ActionLookupValueProgressReceiver`.

Equal by reading: the module installs a collector in `beforeCommand` of every command with the
module's two counters (per module instance, so per server); the collector's state is per command;
`SkyframeGraphStatsEvent` and then `CommandPrecompleteEvent` reach it after every command.

Probe: one server per side, 14 commands with `--build_event_json_file`. Both sides write a BEP
file for the same eight (`build` four times, `cquery`, `aquery`, `build --nobuild`, a failing
analysis) and none for `query`, `info`, `version`, `help`, `clean`; so what the collector posts for
those five cannot be seen from outside and was read only. Equal in all eight: the event sequence,
`cumulativeMetrics` (`numAnalyses` 1 to 8, `numBuilds` 1 to 4; counted over `cquery`, `aquery` and
`--nobuild` as the oracle does), `actionsCreated`, `actionsExecuted`, `targetMetrics`,
`packageMetrics`, the artifact counts of the builds, the action lookup counts.

### S1

**MT-1. `actionSummary.actionData[].actionsCreated` is per command; in Bazel it is cumulative per
server.** Java: `ActionLookupValueProgressReceiver.reset` (`skyframe/SkyframeBuildView.java:1536`)
clears four counters and not `actionCountByMnemonic` (`:1466`); the map lives as long as the
`SkyframeBuildView` and `MetricsCollector.onAnalysisPhaseComplete` (`MetricsCollector.java:181`)
adds all of it to each command's event. Rust: `EvaluatedCounts.reset`
(`skyframe_build_view.rs:1010`) keeps the map as Java does, but the progress receiver is made with
the command's executor (`blaze_sky_top/src/skyframe_executor.rs:699`), so the map starts empty for
every command.
Input: `build //md:ok` twice in one server. Oracle, second event: `Seed 1`, `Genrule 1`,
`StarlarkMapActionTemplate 1`, `BazelWorkspaceStatusAction 1`, `ExpandedTemplateAction 3` (the
expanded actions, counted after the first event). Blaze, second event: no `actionsCreated` at
all. Later commands: oracle `Seed` 3, 4, 7 (it survives `clean`), Blaze 2, 1, 3. The first command
of a server is equal.
Fix: the per-mnemonic counts live with the server (as `numAnalyses` does), and count the values
evaluated after the analysis event too.

**MT-2. `timingMetrics.wallTimeInMs` and `cpuTimeInMs` are missing for `cquery` and `aquery`.**
Java `MetricsCollector.finishTimingMetrics` (`MetricsCollector.java:544`) sets both from the
profiler for every command. Input: `cquery //md:ok`: oracle `{"cpuTimeInMs": "240", "wallTimeInMs":
"65", "analysisPhaseTimeInMs": "5", ...}`, Blaze `{"criticalPathTime": "0s"}`; `aquery`: Blaze has
`analysisPhaseTimeInMs` only. `build` and `build --nobuild` have both fields. Rust:
`commands/bep.rs:3243-3248` reads `Profiler::get_profile_elapsed_time_nanos` and
`get_server_process_cpu_time_nanos`, which give 0 for these two commands (cause not followed: the
profiler's start or stop for the query commands). `analysisPhaseTimeInMs` of the `cquery` may be a
true 0 ms in Blaze; not counted as a finding.
Fix: the profiler's times at precomplete for every command, as for `build`.

**MT-3. `artifactMetrics` carries four empty sub-messages when no execution phase ran.** Java:
`MetricsCollector.onExecutionComplete` (`MetricsCollector.java:267`) runs on
`ExecutionFinishedEvent`, which only `ExecutionTool.unconditionalExecutionPhaseFinalizations`
posts (`buildtool/ExecutionTool.java:592`). Rust:
`unconditional_execution_phase_finalizations` (`commands/bep.rs:3169`; call sites
`commands/build.rs:1157` and `:1338`, the second guarded by `collector.executor_initialized()`)
calls `on_execution_complete` (`bep.rs:3191`) for these commands too and sets the four fields from
zeros; which of the two call sites runs was not followed. Input: `cquery //md:ok`, `aquery`, `build --nobuild //md:two`: oracle
`"artifactMetrics": {}`, Blaze `"artifactMetrics": {"sourceArtifactsRead": {}, "outputArtifactsSeen":
{}, "outputArtifactsFromActionCache": {}, "topLevelArtifacts": {}}`. The failing analysis is equal
(`{}` on both).
Fix: no `on_execution_complete` where Java posts no `ExecutionFinishedEvent`.

### S3 and declared deviations

- `--experimental_record_skyframe_metrics` stops with `unported!` (`bep.rs:3265`).
- `memoryMetrics.garbageMetrics` is absent (the oracle has it in the first two builds): the PORT
  note at `bep.rs:3270` (no garbage collector).
- `postInvocationSkyframeNodeCount` differs by 2 to 5 nodes and the per-function evaluation counts
  differ: the graphs' shapes, not this item.

Not read: `blaze_bep/src/metrics/metrics_collector.rs` beyond the two functions cited; the
`numAnalyses` finding (another review); what `query`, `info`, `version`, `help` and `clean` post
(no transport, read only: the dispatcher path at `dispatcher.rs:1005-1023` posts graph statistics
and precompletes for each).
