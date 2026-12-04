# Review, round 4: heap ownership of merged targets, and the stall gate

Reviewer role: read-only reviewer (Fable 5.2), 2026-12-03. Commit under review: **5611029**
(checkpoint 53; code commit fd7fa73), read from `git archive 5611029` (the working tree was not
read). Binary: `~/.cache/blaze/work/root-runs/blaze-5611029`, server mode
(`BLAZE_SERVER_MODE=daemon`). Oracle: `bazel-9.3.2-linux-x86_64`. Round 3:
`2026-12-03-skyframe-i3-round3.md` (STOP at ebfc600). `J:` =
`~/.cache/blaze/src/bazel-9.3.2/src/main/java/com/google/devtools/build/`. No Cargo.

## Verdicts

- **Part 1 (heap ownership, S1-D, S1-E, S2-1): PASS at 5611029.** Every path that hands a
  provider of a (merged) target to Starlark now goes through an owner; four sequences equal the
  oracle, two of them new and aimed at paths the fix could have missed.
- **Part 2 (stall gate, S1-F): PASS at 5611029.** S1-F is closed (my p1 and p4 equal the oracle
  line for line). No S1 found in the accounting. Three S2 below, none blocking.

Counts: S1 0, S2 3 new (P2-1, P2-2, P2-3) and 3 still open from round 3 (S2-3, S2-4, S2-5),
S3 0, S4 3.

## Part 1

### Access paths, one by one

`Heap::access_owned_frozen_value` adds the value's `FrozenHeapRef` to the reading heap
(`third_party/starlark-rust/starlark/src/values/layout/heap/heap_type.rs:205`), and
`Module::freeze` copies the heap's references into the frozen heap
(`environment/modules.rs:599-600`). A `FrozenHeapRef` holds its own references, so ownership
is transitive.

| Path | Where | Owner | Verdict |
| --- | --- | --- | --- |
| `dep[P]`, `P in dep` | `blaze_analysis/src/configuredtargets/target_value.rs:384-385`, `:407` | reading heap (`:156-158`) | ok |
| `dep.output_groups`, legacy fields | `target_value.rs:250-252` | reading heap | ok |
| `dep.default_runfiles`, `data_runfiles`, `files_to_run` | `target_value.rs:235-249`; the fields are allocated on the reading heap from Rust data (`default_info.rs`) | reading heap | ok |
| `dep.files`, `dep[DefaultInfo].files` of a merged target | `target_value.rs:226-234`, `default_info.rs` `get_files_value` (`depset_value`) | reading heap | ok |
| `DefaultInfo` of a merged target, built per access | `configuredtargets/mod.rs:1323-1343` (`Merged => build()`, as `J:lib/analysis/configuredtargets/AbstractConfiguredTarget.java:201-209`) | the returned `OwnedFrozenValue`, then the reading heap | ok (S1-D closed) |
| merged `OutputGroupInfo`, `AnalysisFailureInfo` | `mod.rs:994-1008`, handed out by `get_info` (`:1303-1319`) as owned values | reading heap, then the dependent's frozen heap | ok (S1-E closed) |
| `ctx.attr.x` lists and dicts, `ctx.split_attr`, `ctx.rule.attr`, the aspect's `target` (aspect on aspect, `blaze_sky_analysis/src/aspect_function.rs:350`) | the values are `StarlarkTarget`s, which hold the `ConfiguredTarget` itself (`target_value.rs:82-88`); a kept `Target` keeps the `MergedConfiguredTarget` and so its `non_base_providers` | the `Target` value | ok |
| `return [dep[P]]`, a `DefaultInfo` of a dependency returned unchanged | the provider is a value of the analysis heap (referenced heap); a delegating `DefaultInfo` is read at once into Rust sets (`starlark_rule_configured_target_util.rs:566-575`) | the dependent's frozen heap | ok |
| a value in a `depset`, `struct`, `Args` (with `map_each` run at execution) | values of the analysis heap; actions hold that frozen heap (round 3, row 6) | the dependent's frozen heap | ok |
| `ctx.rule.toolchains[T][P]` | `toolchains/aspect_base_target_resolved_toolchain_context.rs:268-270`, `at` | reading heap | ok, by reading only |
| `ctx.toolchains[T]`, exec groups | `starlark/starlark_toolchain_context.rs:208` | reading heap | ok |
| native readers | the 16 callers of `get_info` outside `configuredtargets` (`validate_target.rs:58`, `filegroup.rs:139`, `instrumented_files_info.rs:358`, `configured_target_factory.rs:587,618`, `prerequisites_collection.rs:170,223`, `coverage_report_action_builder.rs:398`, the Java provider wrappers) keep an `OwnedFrozenValue` or copy Rust data (`NestedSet`, `Runfiles`) out of a borrow (`info.rs:90-95`); `java_plugin_info.rs:237` and `java_plugins_flag_alias.rs:118` read inside the owner's scope | the owned value | ok |
| a native rule that keeps a provider of a merged dependency | no native rule class in the commit puts an aspect on an attribute; the one native aspect (`ValidateTarget`) copies a `NestedSet` | none needed | ok |
| cquery `--output=starlark`, `providers(target)` | `blaze_cquery/src/cquery/starlark_output_formatter_callback.rs:178-314` (`info_value` -> `frozen_into`) | not read to the end (`frozen_into` itself) | equal to the oracle in q5 (three cquery steps, one after `--discard_analysis_cache`) |

Remaining unowned reads outside the interpreter crates are the eight `unchecked_frozen_value`
sites (`info.rs:94`, `depsets.rs:125,183`, the two Java sites, `load_aspects_function.rs:136`,
`module_info_extractor.rs:106`); each is scoped to its owner or was found sound in round 3.
`depset_value_in_command` (`depsets.rs:179-184`) has two callers, both read at once.

### S2-1, `merged-target`, the deferred reset

- S2-1 closed. The note of `starlark_callable.rs:19-43` names the per-value owners and says the
  arena stamp covers arena releases only; `blaze_starlark/src/heap_stamp.rs` (sentinel on each
  module heap, cleared on drop; debug builds only) is in place. I read its interface, not `imp`
  or its tests.
- `scripts/incremental/reuse-check --scenario merged-target` is my q4 with the oracle's lines as
  expectations; I ran q4 itself instead (equal).
- Deferred reset: `incremental.rs:985-996` (`decide_keep_incremental_state`), `:1003-1021`
  (`reset_if_needed`, at the first `build_evaluator` of a command, `:765-780`), `:1741-1750`
  (`put_back` keeps an untracked graph until the next sync) against
  `J:lib/skyframe/SequencedSkyframeExecutor.java:274-278,448-453`: faithful by reading. Probed
  only through p1's last step (`--notrack_incremental_state`, equal); `dump` after such a build
  was not probed.

### Probes (Part 1)

Driver and results: `~/.cache/blaze/work/review-i3-4/probe.py` (`help`), `res/<seq>.<side>.txt`.
One workspace and one output base per side, a new server per sequence, `--max_idle_secs=60`,
`--jobs=4`, 6 GiB limit, oracle first; `root-suite-5f68157` was inactive at each start. Output
roots and workspaces are deleted.

| Seq | What | Result |
| --- | --- | --- |
| q4 | round 3's S1-D and S1-E | equal to the oracle (round 3's record) |
| q1 | round 3's dependency values in `Args` and providers, edits, `--discard_analysis_cache`, cquery | equal |
| q5 (new) | deps with two aspects, the second seeing the first (`required_aspect_providers`): the aspects keep `target`, `target[DefaultInfo]`, `target[OutputGroupInfo]`, `.files`, `.files_to_run`, `.default_runfiles`, `.output_groups` and the same of `ctx.rule.attr.deps`; rule `c` keeps the `Target`s of a label list, a `label_keyed_string_dict` and a split attribute, their providers in lists, a `struct` and a `depset`, returns `deps[0][OutputGroupInfo]` unchanged, and puts the merged providers in `Args` with `map_each`; `e` and `e2` read all of it in later commands, twice each with allocations between; then cquery with a format file, the output deleted and rebuilt (`map_each` at execution), a BUILD edit, a `.bzl` edit that moves the heaps, `--discard_analysis_cache`, cquery, build | equal, all 23 steps, counts included |
| q6 (new) | merged `AnalysisFailureInfo` (an `analysis_test` rule with a transition on `allow_analysis_failures`, deps with an aspect) kept in a provider and read in two later commands and after an edit | equal (after replacing the workspace path in the file contents) |

## Part 2

### (a) Against Java

- Stalled: keys that are `StallableSkykey` (`J:skyframe/NodeEntryVisitor.java:255-258`), which
  are `TargetCompletionKey` and `AspectCompletionKey` only; Rust `blaze_sky_exec/src/keys.rs:251,303`.
- Java puts the runnable in `queuedPendingGoAhead` while `executionPhaseTasksGoAhead` is false
  (`J:lib/concurrent/MultiExecutorQueueVisitor.java:101-112`); the flag starts false whenever
  the execution pool exists, at any percentage. Rust: the gate is created for every merged
  build (`blaze_sky_top/src/skyframe_build_view.rs:1388,1257`).
- Go-ahead: `expectedKeys.size() <= size * pct / 100.0` after a key concludes
  (`J:lib/analysis/AnalysisOperationWatcher.java:70-79`, `J:lib/skyframe/SkyframeBuildView.java:706-722`);
  Rust `analysis_operation_watcher.rs:64-87`, `skyframe_build_view.rs:1419-1432`: the same
  arithmetic and order. A failed analysis concludes only with `--keep_going`
  (`J:lib/skyframe/BuildDriverFunction.java:398-409`).
- Quiescence with stalled work: Java's queued runnables are never run and their parents stay
  unfinished. Rust lets the waiters go with an undone outcome (`evaluator.rs:2231-2233`).

### (b) The accounting

Read: `evaluator.rs:115-155`, `1661-1958`, `2140-2217`, `3892-3944`, `3993-4119`,
`stall_gate.rs`, `in_memory_graph.rs:239-256`.

- Starts: the four spawn sites of an evaluation (`:1684`, `:1880`, `:2152`, `:4074`) count
  before the spawn and undo the count when the spawn fails (`:1700`, `:1897`, `:2173`, `:4092`).
  The fifth spawn (`:4129`, error bubbling) runs after the workers ended.
- Ends: a `ThreadExit` guard in each closure, dropped after the permit is given back.
- Parks: the gate (`:1916`), a node (`:3932`), the three joins (`:1945`, `:2167`, `:4102`); each
  unparks after the permit is taken back. A permit wait counts as running.
- Windows I looked for. (1) A worker stalls before the main thread has counted the next
  worker: the queue is then either not empty (the rule does not fire, and the stalling thread
  counts its drainer before it parks, `:1873-1881`, `:1916`) or empty (nothing is left to start:
  quiescent is right). (2) Handing roots over: the drainer is counted while the stalling thread
  is still running; a popped root is held by a running thread. (3) A deep key's child is counted
  before its parent parks. (4) A waiter woken by `publish_outcome` stays "parked, condition
  met" until it has its permit. (5) A gate waiter leaving on an abort or interrupt is still
  listed as a closed-gate waiter; a release in that instant gives the same undone result.
  (6) A thread that is not counted parks only in error bubbling (`saturating_sub` at 0); no
  gate waiter exists then. (7) The go-ahead and the observer's release both come from running
  threads. None of these makes the count reach zero while a thread can still give the go-ahead.
- One window is open in principle: **P2-2** below.

### (c) Lock order

Activity, then root queue, gate state, a node's lock (`:1785-1810`). No caller of `park`,
`unpark`, `thread_started` or `thread_exited` holds a node lock, the wait graph or the gate
state. The watcher takes its key set, then the gate state (`analysis_operation_watcher.rs:66-80`);
the root observer takes its own set, then the watcher's, and calls the gate after both are
released (`skyframe_build_view.rs:1442-1452`). No inversion found.

### (d) Released keys in the build result

A released completion key ends `Aborted`; its driver key ends not done; nothing posts a
completion or built event for it. Probes: p1, p4 and p5 (second build with one id: `Found 0
targets`, no `targetCompleted` in the BEP, exit 0, as the oracle; after a source edit the
oracle's lines and BEP rows); `ov` (failing `--nokeep_going` at 0: no output on disk, the BEP's
rows equal the oracle's).

### (e) At 100 and with one process per command

There is a path through the gate at 100: the gate and the accounting exist in every merged
build. In a build with a new invocation id no key waits at 100, because a completion key is
requested only after its own driver posted its conclusion, which opens the gate; a key waits at
100 only when no driver function runs (S1-F's input), as in Java. The cost is one mutex per
thread start, end, park and unpark of the evaluation. Nothing of the gate outlives the
evaluation, so one process per command runs the same code.

### Probes (Part 2)

| Seq | What | Result |
| --- | --- | --- |
| p1, p4 | round 3's S1-F sequences | equal to the oracle (round 3's record): `Found 0 targets`, exit 0; no hang |
| ov | the fixer's workspace: failing `--nokeep_going` build at 0, 50, 100 after `clean`, the same with `--keep_going` at 0 and 50, then on the kept graph: an edit at 0, the failing target removed, a null build at 0, two builds with one id at 50, an edit with that id at 0; exit codes, kept lines, outputs on disk, BEP ids and `targetCompleted` rows | equal at every step. The second build with one id at 50 crashes on both sides with the same `NullPointerException` (`J:lib/buildtool/ExecutionProgressReceiver.java:130`; Rust `execution_progress_receiver.rs:196`) |
| p5 (new) | two targets, one id, with BEP: null build, edit, `--keep_going`, overlap 0, a new id, `test`, one target | equal except **P2-3** (both sides crash at the same two steps) |
| ov2 (new) | 400 top-level genrules at 0, 50 and 100 | equal: 400 outputs, same process lines (see **P2-1**) |

## Findings

### S2

- **P2-1. One thread per stalled key, above the thread cap.** `evaluator.rs:1875`
  (`force_reserve_threads`) and `:1883`: below 100 every stalled root worker starts a thread for
  the remaining roots, so a build holds one thread with a 256 MiB stack reservation per
  top-level target that concluded before the go-ahead. `skyframe_build_view.rs:1183-1189` caps
  the evaluation at 64 threads because forks fail "between 120 and 400 threads". Java queues a
  runnable (`J:lib/concurrent/MultiExecutorQueueVisitor.java:105`). ov2 (400 targets at 0)
  passed here, so this is not shown to fail; larger target sets or less memory were not tried.
- **P2-2. A node waiter's condition is read from the node, which a new claim resets.**
  `evaluator.rs:1800` reads `outcome.is_some()`; `:2066` sets `outcome = None` when a node is
  claimed again in the same evaluation (rewinding). A waiter woken at `:3933` and not yet
  unparked at `:3939` then reads as parked with its condition not met. Not reachable today as
  far as I can see: rewinding needs execution, which starts only after the gate is open, and an
  open gate is never released. Expected: the wake is recorded in the parked entry.
- **P2-3. A stored `TargetCompleteEvent` replayed for a driver key that was done before the
  evaluation panics in Blaze's own check.** `blaze_runtime/src/commands/bep.rs:491`
  ("no configured top-level target for the completion of //app:app"). Java replays the event
  (the oracle's BEP has the row) and then dies in `ExecutionProgressReceiver.evaluated`
  (`J:lib/buildtool/ExecutionProgressReceiver.java:127-130`, reached from
  `J:skyframe/ParallelEvaluator.java:118-130`). Sequence (p5): `build U //app //app:app2`,
  the same, edit `app/in.txt`, the same, edit `app/in2.txt`, `build U --keep_going //app
  //app:app2` (U = one `--invocation_id`). Both exit 37; the crash text and one BEP row differ.
  Masked because Java always crashes on this path.
- Still open from round 3, see Part 3: S2-3, S2-4, S2-5.

### S4

- The root observer's release (`skyframe_build_view.rs:1436-1453`) is the earlier rule; the
  exact rule covers its cases. I found no input where it releases while a go-ahead can come.
- A watchdog panic (`evaluator.rs:1932`) unwinds a thread that owns claimed nodes without
  publishing their outcomes; it ends in a crash only when every blocked thread is a gate waiter.
- `scripts/incremental/reuse-check`'s help still describes the `exec-reload` counts as an open
  difference and does not check that line.

## Part 3

- S2-3: not started. `blaze_analysis/src/extra/extra_action_info_file_write_action.rs:35` still
  keeps the analysis-time `ActionKeyContext` (the file is unchanged since ebfc600).
- S2-4: not started for `ActionInputSets` (`blaze_exec/src/analysis/actions/mod.rs:282-287`,
  unchanged, an arena-lifetime slot); `KeepAlive` and `KeptBzlHeaps` are as in round 3.
- S2-5: the first `cquery //x:all` of q2 still loads 6 packages against the oracle's 7 (the only
  differing line of q2). The process count of a build that fails in analysis was not rerun in
  round 3's form; in `ov` that line equals the oracle's.
- `--compilation_mode`: no longer reloads more than the oracle. q7 (the `exec-reload` files):
  `build`, `-c opt`, `build`, `-c dbg`, MODULE.bazel and input edit, `-c opt`, `build`,
  MODULE.bazel edit, `build`, `cquery`: every `Analyzed` line equal (1 package and 6 targets at
  each first `-c opt`).

## Not read, not run

- The bodies of the native `get_info` callers other than `validate_target.rs` and the two Java
  sites: judged from their call lines and return types (an owned value, or Rust data).
- `frozen_into` of the cquery formatter; `heap_stamp::imp` and its tests; the diffs of
  `transitions.rs`, `starlark_transition.rs`, `value_cell.rs` (S2-1's other notes); the rest of
  `incremental.rs`.
- The gate's tests (`tests/stall_gate_test.rs`): names only. The evaluator outside the ranges
  listed in (b), in particular `evaluate_node`, the dirty check and rewinding.
- `BuildDriverFunction` and the completion functions in Rust beyond the `BUILD_ID` dependency
  and the event posts; the BEP conversion beyond the panic site.
- No probe for `ctx.rule.toolchains` (`toolchains_aspects`), for `dump` after an untracked
  build, for a mixed build below 100 (one driver re-run, one only dirty-checked), for an
  interrupt while a key is stalled, or for one process per command (all probes ran against a
  server).
- No Cargo, so none of the fixer's test counts were reproduced.
