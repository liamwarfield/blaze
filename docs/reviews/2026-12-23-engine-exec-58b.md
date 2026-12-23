# Review: engine and execution, checkpoint 58b

Role: engine and execution reviewer (Fable 5.2, read-only), the role that wrote
`docs/reviews/2026-12-23-engine-exec-58a.md` and `docs/reviews/2026-12-22-engine-exec-57q.md`.
Commit read: `e7743b8a` (checkpoint 58b: `436a79e4` plus `e7743b8a`). Previous passed
checkpoint: `ef318436`. Written 2026-12-23, 06:58 MST (from `date` at 06:58:40; not re-read
after). The review began at 06:42:04 (from `date`).

Ranges read, all from `git show` / `git diff ef318436 e7743b8a` / a `git archive` of `e7743b8a`
under `~/.cache/blaze/work/review-engine-58b/` (my scratch directory), never from the working
tree:

- Engine: `crates/blaze_skyframe/src` and `crates/blaze_util/src/concurrent` (the stall step),
  the diff read whole (868 + 201 lines), `evaluator.rs` at the commit around every changed
  function, the new tests in `tests/stall_gate_test.rs` (:1215-1560 line by line, the rest by
  name and assertion) and the two new tests of `multi_executor_queue_visitor_test.rs`.
- Plans and notes: `docs/skyframe-restart-r14.md` at the commit; the owner's
  `~/.cache/blaze/work/i3/STATE.md` (:439-502), `5s/land.out`, `5s/landed.sha256`, the tails of
  `repeats.out`, `reuse.out`, `overlap0-landed.out`.
- Receiver choice: `crates/blaze_sky_top/src/skyframe_executor.rs` (:963-980, :3227-3266),
  `crates/blaze_sky_exec/src/rewinding/rewindable_graph_inconsistency_receiver.rs` whole, the
  engine's emission sites and the producers of `Reset` values.
- Transition memo: `crates/blaze_analysis/src/config/transitions.rs` (:1218-1385),
  `crates/blaze_starlark/src/heap_stamp.rs` whole,
  `crates/blaze_packages/src/rule_class/starlark_callable.rs` (:1-115),
  `crates/blaze_util/src/build_arena.rs` (:1-220), `crates/blaze_sky_loading/src/bzl_load.rs`
  (:815-880), `crates/blaze_runtime/src/dispatcher.rs` (:262-346, :1040-1060, :1268-1290,
  :1455-1505), `crates/blaze_sky_top/src/incremental.rs` (:64-81, :1045-1047, :1362-1392,
  :2240-2295), the discard path of `skyframe_executor.rs` (:3393-3585) and its callers.
- Execution: `git diff ef318436 e7743b8a` over `crates/blaze_exec/src`,
  `crates/blaze_sky_exec/src`, `crates/blaze_buildtool/src`, `crates/blaze_buildtool_testing/src`,
  read whole (the 396 changed lines of `blaze_sky_exec/src/action_execution_function.rs` are
  test code).
- Remote, lighter: the diff of `crates/blaze_network` (new crate, whole),
  `crates/blaze_bes/src/module.rs`, `crates/blaze_runtime/src/{bazel_modules,module,runtime}.rs`,
  `crates/blaze_runtime/src/commands/bep.rs`, `crates/blaze_remote/src/{hooks,remote_module,
  bazel_output_service}.rs`.
- Staged, outside the repository (root's addition): `~/.cache/blaze/work/i3/a4/edit/`. See the
  section "Pre-landing opinion" (not part of the verdict).

Nothing was run: no Cargo, no oracle, no Bazel, no Blaze, no network, no subagent, no git index
command. Every statement is by reading the Rust at `e7743b8a` against the Java at the pin. Test
and probe results quoted are the owners', not mine. I edited nothing except this file and my
scratch directory.

Ranking rule applied (the user's decision of 2026-12-22): a difference in console text, order or
format alone is listed and does not block; wrong behaviour and unmarked gaps do.

## Verdict in short

**STOP**, bound to `e7743b8a`. One blocking finding: **C-1** (S1 by reading, not run).

- C-1 is not a change of this range. It is in the code root asked me to judge under item 4 (the
  transition memo and the stale handle), it is older than `ef318436`, and it lies in
  `blaze_runtime` and `blaze_analysis`, outside the engine and execution crates. My PASS at
  `ef318436` did not look at it. I rank it S1 by root's own test for item 4 ("S1 if a product
  command can read freed memory"): by reading, a product command can, on a path that is not the
  discard.
- Everything the range itself changes in the engine and in execution reads sound. Without C-1
  this report would be a PASS with four conditions (listed after the verdict, so that they are
  not lost).
- Condition 1 of the 58a PASS (the stall step) is met. No `unported!(` call is left in `crates/`
  at the commit, and the two stallable-root `unreachable!` are gone.

## Counts

| Rank | New in this report | Carried, still open |
|---|---|---|
| S1 | 1 (C-1) | 0 |
| S2 | 2 (A-15, C-2) | 3 (A-4, B-4 second half, B-6) |
| S3 | 0 | 1 (A-10, a standing rule) |
| S4 | 6 (listed) | 0 |

Closed at this commit: A-11, A-12, A-13 (K-2), P14-1 to P14-4, B-5, the first half of B-4.

## Part A, engine

### 1. The stall step (condition 1 of the 58a PASS)

The nine landed files at `e7743b8a` have the sha256 sums of the owner's `5s/landed.sha256` (I
compared all nine). The owner's evidence, which I quote and did not produce: landing
05:47:59 to 05:58:48, `blaze_skyframe` 759 passed, 0 failed, 19 ignored; `blaze_util`
`concurrent::` 70 passed, 0 failed; 25 repeated whole runs, all 759/0/19; the reuse check ok;
Skymeld at the default overlap ok.

**P14-1, answered.** A thread that waits for a hand-off the executor holds, or for a batch with
held slots, parks with `serves_roots` (`evaluator.rs:3216` `park_as`, `compute_in_pool`
:4780-4830, `eval_batch` :7595-7740), so the roots past the parallelism are still analysed.
Test: `roots_past_the_parallelism_are_analysed_beside_threads_that_wait_for_held_tasks`.

**P14-2, answered.** A task held until the go-ahead in an evaluation without a stall gate is a
crash with a text of its own (`evaluator.rs:3133-3137` `task_stalled`), and the task is dropped
at quiescence. Java has no such state to compare with: `MultiExecutorQueueVisitor` is only made
with the stall queue's owner (`MultiExecutorQueueVisitor.java:38-164`). There is no assert at
the place where the evaluation is built; the owner gives the reason in erratum 14 section 7, and
I accept it. Test: `a_task_held_until_the_go_ahead_without_a_stall_gate_crashes_the_evaluation`.

**P14-3, answered.** `on_stall` runs under the stall list's lock
(`multi_executor_queue_visitor.rs:260-345`), so a launch cannot pass between "held" and
"counted". The lock order is list, then activity, on every path I read; I found no inversion.
Test: `on_stall_is_called_only_for_a_runnable_held_until_the_go_ahead`.

**P14-4, answered.** A held task that is launched runs as the execution pools whatever its route
(`evaluator.rs:3023-3078` `submit_counted`), as `launchQueuedUpExecutionPhaseTasks` does
(`MultiExecutorQueueVisitor.java:150-158`). Test:
`a_launched_task_runs_as_the_execution_pools_whatever_its_route`.

**A-11, closed.** Both `unreachable!` for a stallable root are gone; the root takes
`submit_stalled_root` (`evaluator.rs:3085`), from `evaluate_roots` (:2876) and
`enqueue_roots_one_task_each` (:2958, :2980).

**A-12, closed.** The last `unported!` of the engine is gone (`submit_node_task`). My grep for
`unported!(` over `crates/` at the commit finds no call; the one hit is a doc sentence
(`evaluator.rs:919`).

**A-13 (K-2), closed.** Test: `stalled_tasks_are_dropped_at_quiescence_without_the_go_ahead`.

**`Activity::stalled` and the quiescence rule (`evaluator.rs:398-420`, :3244, :3276-3297,
:3326-3373).** Sound by reading. With the gate not open, `running == 0`, `queued == 0`, no root
left to hand out and no parked thread whose condition holds, Java is quiescent as well: a held
runnable is not counted among the remaining tasks until it is launched
(`AbstractQueueVisitor.java:321-341`, called for held runnables only from
`MultiExecutorQueueVisitor.java:150-158`). The drop closes each account it opens: the hand-off's
sender reports the drop and the waiting frame publishes an abort, a slot aborts its slot, a
counted task leaves through `task_dropped` (:3150). The dropped runnables are taken and dropped
with no lock held (`apply`, :3276-3297). A gate that was released and then launched never
reaches the cycle release while `stalled > 0` (`wake_if_stuck` :3244 tests both counts).

**The three remaining `unreachable!` of `evaluator.rs`.** For none of them can Java reach the
state; none is a finding.

- :1413 ("graph versions are IntVersions when keeping edges"): Java casts the same value at
  `AbstractInMemoryMemoizingEvaluator.java:190` under `keepEdges`; the cast cannot fail there.
- :3683 (`eval_dep` with `batch == false` meeting `DepStep::Wait`): `Wait` is returned only at
  :3782, :3831 and :3862, each under `batch`. A Blaze-only invariant; Java has no such value.
- :6105 (`eval_undone_dep` meeting `DependencyState::Done`): the callers push only deps that are
  not done (:5895-5935), as `maybeHandleUndoneDepForDoneEntry` is entered only for an undone dep
  (`AbstractParallelEvaluator.java:1115-1135`).

**Listed, not a finding:** `skymeld_parallelism_test::
many_top_level_targets_keep_the_jobs_parallel_at_overlap_0` still fails from the landed binary
(owner: 1 target 3.204 s, 30 targets 24.377 s). The stated cause (drivers in `HandOff::wait` and
completion keys in `wait_for` hold threads after the go-ahead; stage 5a) is the cause I read in
58a and I still agree with it.

#### A-15 (S2, new). A stallable root that is already done goes to the stall queue

`evaluator.rs:2870-2878` pushes every stallable root to `stalled_roots`, whether it was done
before the evaluation or not (`done.is_some()` is only carried along); so does
`enqueue_roots_one_task_each` (:2951-2959). `submit_stalled_root` (:3085-3095) then creates the
node and submits a counted task that the executor holds.

Java never enqueues a root that is done: `ParallelEvaluator.java:145-156` adds the null reverse
dep first, and for `DONE` it informs the progress receiver at once (when the root was done
before the evaluation) without any runnable. Consequences in Blaze, for a done stallable root
when not every root is done:

- without the go-ahead its "value is done" report to the progress receiver is never made (the
  task is dropped at quiescence); with the go-ahead it is made late;
- a stallable root that is not done and is dropped has only been created (`create_if_absent`),
  where Java has also added the null reverse dep and enqueued it, so Java's node is in flight
  and is deleted at the next evaluation, and Blaze's is not. For a dirty root the next build
  then takes the dirty-check path where Java starts from a deleted node.

Masked today: no product root takes a stall route on the merged executor (the stallable keys
are requested by build drivers, never given as roots). Suggested fix: a stallable root that is
done is handled where the other done roots are (on the evaluating thread, or in the normal root
queue); a root that is not done gets Java's reverse-dep step before it is handed on.

### 2. A-4 (condition 2 of the 58a PASS): open

Not in the commit. `evaluator.rs:7284-7289` (`wait_for`) and :5801-5805
(`entry_seen_in_normal_evaluation`) are as at `ef318436`. A-4 stays S2, open, marked. My reading
of the owner's argument is in "Pre-landing opinion" below.

## Part B, execution and the receiver choice

### 3. B-4 and B-5 (condition 5 of the 58a PASS): half met

**The receiver choice now reads the flag.** `skyframe_executor.rs:963-980` sets
`rewinding_enabled` from `rewinding_enabled(options)` (:3227-3234), which reads
`--rewind_lost_inputs` from the build request options and is false without them; the choice at
:3240-3266 matches `SequencedSkyframeExecutor.java:321-345` (the flag:
`BuildRequestOptions.java:372-378`). A test was added. B-5 is closed, and so is this half of
B-4.

**The owner's claim about where the engine emits rewinding inconsistencies holds by reading.**
`ResetRequested` and `ParentForceRebuildOfChild` are emitted from `reset_entry`
(`evaluator.rs:5433`) and `dirty_rewind_graph_and_reset_entry` (:5360) only. Their callers are
the handling of a `Reset` value and `handle_undone_previously_requested_dep` (:5305), which runs
only after the receiver has accepted `BuildingParentFoundUndoneChild` or
`AlreadyDeclaredChildMissing` (`environment.rs:348`, :363); the rewindable receiver accepts
those only once rewinding was initiated, or in the Skymeld node-dropping case. `Reset` values
are made at `action_execution_function.rs:524` (undone inputs, after
`patch_nested_set_graph_to_propagate_error`), :594, :610 (lost inputs) and
`rewinding/action_rewind_strategy.rs:692`, :746: all rewinding paths.

**B-4, second half: still open (S2, carried).** The executor side still takes
`rewindingEnabled` from the remote lost-inputs policy (`skyframe_action_executor.rs:1499-1503`)
and the invocation-retries flag beside it (:1482), where Java reads the option
(`SkyframeActionExecutor.java:355-357`). The owner has it staged; it is not in the commit.

**B-7 (S4, older than the range, an observation).** `action_execution_function.rs:594` makes
`Reset::self_only` when a shared action's primary was rewound; Java returns without a value
after scheduling the restart (`ActionExecutionState.java:143`), so it emits no
`RESET_REQUESTED` there and Blaze does. Only the receiver's account differs; the rewindable
receiver accepts the event. Not re-read in this pass beyond those two lines.

### 4. The execution diff

All of it reads as a port of the Java lines it cites. Item by item:

- **Close of file streams.** `RecordOutputStream::close`
  (`actions/cache/record_output_stream.rs:85-91`) flushes the complete records and, when that
  fails, returns the error without closing the stream under it, as
  `RecordOutputStream.java:86-89`. The binary and JSON wrappers close their stream
  (`exec/io/message_output_stream_wrapper.rs:42-47`, :84-89; `MessageOutputStreamWrapper.java:
  47-49`). `FileRecordingOutputStream::close_locked` (`util/file_out_err.rs:526-533`) closes the
  file's stream and returns its error (`FileOutErr.java:538-542`); a second close does nothing.
  The single writers (`virtual_action_input.rs:89-93`, `analysis/actions/file_system_utils.rs:
  13`, :47-49, `file_write_strategy.rs:43-48`, `test_runner_action.rs:205`, :653-657,
  `standalone_test_strategy.rs:1060-1067`, `sandbox/fs_utils.rs:23`, :44-48,
  `sandbox_helpers.rs:203-207`, `bazel_workspace_status_module.rs:189-238`) now end with the
  close that Java's try-with-resources makes, and its error takes the path Java's takes.
- **Stream wrappers.** `exec::io::OutputStream` is now `blaze_vfs::OutputStream`;
  `BufferedOutputStream` (`exec/io/mod.rs:53-83`) and `ZstdOutputStream` (:144-151) close the
  stream under them; the spawn logs and the asynchronous message stream use them
  (`compact_spawn_log_context.rs:131-133`, `expanded_spawn_log_context.rs:111-113`,
  `asynchronous_message_output_stream.rs:63-67`). `RemoteActionFileSystem` passes the closable
  stream through (`exec/remote_action_file_system.rs:1104-1112`).
- **`output_groups` order.** `TopLevelArtifactContext.output_groups` is an `OutputGroupSet`,
  ordered as Java's sorted set of strings orders them (UTF-16 code units), with a test
  (`buildtool/build_result_printer.rs:36-38`, :624-649; `TopLevelArtifactContext.java:30`).
- **The module loop of `ExecutionTool`.** `buildtool/execution_tool.rs:867-872` leaves the loop
  at the first `registerActionContexts` error, so no `registerSpawnStrategies` profiler task for
  that module and no task for the later ones (`ExecutionTool.java:170-183`: the exception leaves
  the constructor). The registrations after the loop all return at once when the error is set
  (`run`, :584-586), so nothing else is registered. Correct.
- **The bug reporter in the test fixture.** `set_custom_bug_reporter_and_reinitialize`
  (`blaze_buildtool_testing/src/lib.rs:1173-1179`) now keeps the reporter and makes a new
  runtime with the options kept (`reinitialize_and_preserve_options`, :543-549), as
  `BuildIntegrationTestCase.java:373-385`; the connectivity module replaces Bazel's no-op module
  after the same check as `:606-609`. The stated deviations (the mock files are not written
  again; no separate Starlark options) are in the comments.

S4, execution (listed, none blocks):

1. The known deviation is as listed: the process pipe is closed by a drop whose result is lost
   (`exec/local/local_spawn_runner.rs:435`, `sandbox/abstract_sandbox_spawn_runner.rs:308`).
2. `BufferedOutputStream::close` (`exec/io/mod.rs:80-82`): when writing out the buffer fails,
   the buffered writer is dropped, and its drop tries to write the buffer once more before the
   stream under it is dropped. As I know the JDK's buffered stream (not read here; it is not in
   the pin), it makes one attempt and then closes the stream under it. An error path only; the
   returned error is the same. `file_write_strategy.rs:48` has the same shape.
3. `bazel_workspace_status_module.rs:207-212`: when the command failed and the close fails too,
   Java attaches the close's exception to the command's as suppressed; Blaze drops it. Marked
   with `PORT:` in the code.
4. `RemoteInMemoryFileSystem` (`exec/remote_action_file_system.rs:1956`) has no closable stream
   of its own and takes the trait's default (close is a flush). No error can come from an
   in-memory close; listed for completeness.
5. Two comments still say a path "fails with `unported!`" though no such call exists:
   `sandbox/mod.rs:3` (the code returns the ruled option error for the Windows sandbox,
   `sandbox_module.rs:413-419`, and has no Darwin branch) and
   `actions/input_metadata_provider.rs:403-405` (the code is the ruled `unreachable!` for
   filesets). Stale wording.

### 5. Remote, lighter read

- **Connectivity.** `blaze_network` ports `ConnectivityStatus` and its provider interface
  (`ConnectivityStatus.java:18-63`): the three warnings, the text form and the list of failing
  statuses agree. `NoOpConnectivityModule` answers OK with no service text
  (`bazel_modules.rs:2030-2040`; `NoOpConnectivityModule.java:26-28`). The three readers agree
  with Java: the wait for the previous invocation (`commands/bep.rs:1503-1522`;
  `BuildEventServiceModule.java:242-251`), the upload strategy `local` when the status is not OK
  (:1740-1745; `:365-368`), and the transport that is not made, with the warning (`blaze_bes/src/
  module.rs:380-396`; `:764-773`). A runtime without a provider is Java's null check with its
  message (`bep.rs:1673-1679`; `:342-345`).
- **The injector branch.** The "not ported yet" error is gone from `blaze_remote/src/hooks.rs`.
  `inject_remote_file` (`remote_execution_service_download.rs:1176-1205`) uses the spawn's
  `RemoteActionFileSystem`, else the test seam, else panics with Java's `checkState` text
  (`hooks.rs:123-134`; `RemoteExecutionService.java:1237-1241`). The condition under which a
  product build gives every action that file system (any cache, no output service flag;
  `remote_module.rs:813-819`) agrees with Java's (`RemoteOutputService.java:86-90` with the
  fetcher set at `RemoteModule.java:1296-1298`). S4: Java checks at the start of every download,
  Blaze where an output is first injected, so a download that writes every output to disk in a
  context without the file system passes where Java throws; only tests and the replay tool have
  such a context. I did not trace every spawn context of a product build to its file system.

## Part C, the transition memo and the stale handle (item 4)

### C-1 (S1 by reading, not run; older than the range). A retried command keeps address-keyed memo entries across a dropped graph

The chain, each link read at the commit:

1. `ConvertedTransitions` (`transitions.rs:1239-1296`) is keyed by the address of the frozen
   `transition()` object and, in debug builds only, by the heap's stamp
   (`heap_stamp.rs`: the stamp is an empty value in release builds). Its entries hold the
   implementation function without its heap (:1343, an owner-less `OwnedFrozenValue`). The
   comment at :1336-1342 says what keeps this safe: a module freed inside the arena's life is
   not detected, "hence the per-command memos".
2. Ordinary `.bzl` heaps are owned by the graph's values, not by the arena: only `@_builtins`
   modules and `--aspects` heaps are kept in arena slots (`bzl_load.rs:815-860`).
3. "One command" for the per-command slots is one call of `build_arena::end_command`, and the
   dispatcher calls it once, after its retry loop (`dispatcher.rs:274-342`; the call is at
   :342). The loop runs the whole command again when it ended with `REMOTE_CACHE_EVICTED` and
   retries are left (:1051-1058; `--experimental_remote_cache_eviction_retries`, default 5,
   `execution_options.rs:447-459`; `BlazeCommandDispatcher.java:291-320`, :852-856). The exit code has
   producers in the product (`skyframe_action_executor.rs:1196`,
   `rewinding/action_rewind_exception.rs:51`).
4. Between two attempts the graph, and with it the module heaps, is dropped when the server
   keeps no graph (`BLAZE_INCREMENTAL=none`, `incremental.rs:64-81`), when the command has
   `--nokeep_state_after_build` (`dispatcher.rs:1277-1283`; `BlazeRuntime.java:790-791`), or
   when it does not track incremental state (`incremental.rs:1362-1392`;
   `SequencedSkyframeExecutor.java:274-277`).
5. The second attempt loads the same `.bzl` files into new heaps and converts their transitions
   (`dependency_resolver.rs:764`, `transitions.rs:1534`, :1570, `skyframe_executor.rs:3041`).
   A new object at an address the first attempt used takes the first attempt's entry
   (`get`, :1253-1263): a `StarlarkDefinedConfigTransition` whose data and whose implementation
   pointer belong to a freed heap. The arena generation check does not see it: the arena is not
   released between attempts.

So a product command (a build with a remote cache that loses a blob, with rewinding off or
fallen back, and one of the three settings of link 4) can read freed memory, or apply another
transition's data, in its second attempt. The address reuse itself has been seen in this code:
the memo's own comment (:1231-1238) records the stamp panic of
`starlark_rule_transition_provider_test` on 2026-12-22.

What I did not do: run it. The trigger needs an evicted blob and an allocator that hands the
address out again. With the server's default mode and default flags the graph is kept between
attempts and the heaps stay; the exposure is the three settings of link 4.

The same lifetime rule holds two more per-command memos keyed by addresses
(`starlark_custom_command_line.rs:1965-1969` `MapEachAdaptors`, `rule/depsets.rs:114-117`
`InCommandDepsets`); I did not read them. They are the analysis reviewer's range, as is C-1's
fix.

Smallest fix I can see: end the per-command slots wherever a command's graph is dropped, at
least between two attempts of the retry loop (the call at `dispatcher.rs:342` moved or repeated
inside the loop, after `exec_exclusively` returns). C-1 can also be shown wrong with evidence
that some owner keeps every module heap of the first attempt until the loop ends.

Whether the route (d) step that landed at 06:44:42 (root's addition; working tree only) covers
this path I cannot say: I do not read the working tree. As root describes it (emptied before a
discard of the loading nodes), it would not, because the reset between attempts is not that
discard.

### Root's product-safety sentence: refuted as written, on two points

1. **The trigger of the discard is wider than the sentence says.** `DiscardType::All` (the
   loading nodes removed) is taken when `discard_analysis_cache || !tracks_state_for_incrementality`
   (`blaze_runtime/src/commands/build.rs:2769`; `ExecutionTool.java:431`;
   `skyframe_executor.rs:3393-3412`, :3525-3585; `SkyframeExecutor.java:1302-1456`). So
   `--notrack_incremental_state` alone reaches it, and so does `--batch` with
   `--discard_analysis_cache`; it does not need the two flags together.
2. **The discard is not the only death of a heap inside a command.** See C-1.

**The discard case alone:** by my reading not S1. After the discard I found no reader of the
memo in the same attempt: conversions happen in analysis and at the sync before it, and the
only child Skymeld expects to find dropped under an action execution is a glob. With one
attempt the next reader is the next command, after `end_command`. Not settled by reading:
whether a command that does not track state and makes more than one executor (the graph is not
passed between a command's own executors, `incremental.rs:1045-1047`) converts a transition
after its first executor's heaps are gone; and whether every value kept after the discard that
holds an unowned handle into a module heap is itself kept alive by that heap's owner (decision
D7; the analysis reviewer's range).

### C-2 (S2, new, debug builds only)

The exec-transition handle now carries its module's stamp (`skyframe_executor.rs:3188-3200`,
`starlark_callable.rs` `of_owned`; test
`blaze_only_the_exec_transition_handle_carries_its_module_heap_stamp`, :3773-3795). That part is
right. But `insert` (`transitions.rs:1268-1289`) drops every entry at the same address with
another stamp, on the ground that the other heap was freed. One object reached through two
modules (a transition loaded and re-exported) is seen with two stamps while both heaps live, so
each side evicts the other's entry: the object is converted again and again, and two holders get
two `StarlarkDefinedConfigTransition`s for one `transition()` object where Java has one. Debug
builds only (release builds have no stamps). Root says a fix landed after the commit; not read.

## Not-ported paths under other names (my own grep over the archive)

Patterns: `unported!(`, `unimplemented!(`, `todo!(`, "not ported", "not implemented", "not
supported", `unreachable!(`, and `panic!(` added in the range. Crates: `blaze_skyframe/src`,
`blaze_util/src/concurrent`, `blaze_exec/src`, `blaze_sky_exec/src`, `blaze_buildtool/src`,
`blaze_buildtool_testing/src`, `blaze_network/src`, test files left out.

- `unported!(`, `unimplemented!(`, `todo!(`: no call in any of them.
- "not ported" / "not supported" wording: 49 hits, all comments except three message texts
  (the first two items below). The comments name ruled or
  dead items (partial reevaluation, max transitive source versions, bzl inlining, pooled
  interning, bug reports, remote analysis caching, the server log); none stands for a path that
  fails.
- `actions/machine_load_provider.rs:29` (`unreachable!`, CPU load reading): ruled 2026-12-12
  (`docs/not-ported.md`); the flag that would ask for it is warned about and not applied, so the
  call is not reached. Listed by ruling.
- `analysis/test/test_strategy.rs:388` and `exec/test_xml_output_parser/xml_stream_reader.rs:56`
  ("not supported by Blaze's reader"): ruled 2026-12-12; a warning, the build goes on. Listed by
  ruling.
- `sandbox/sandbox_module.rs:413-419` (the Windows sandbox flag is an option error): ruled
  2026-12-04. Listed by ruling.
- `action_concurrency_meter.rs:51` (`unreachable!`, a meter with a maximum above its minimum):
  only `--experimental_async_execution` makes it so (`SkyframeActionExecutor.java:374-379`), and
  that option is a ruled error in the dispatcher (2026-12-12). Listed by ruling.
- Filesets, five `unreachable!` (`action_execution_function.rs:1396`,
  `skyframe_action_executor.rs:3049`, :3061, `analysis/actions/symlink_tree_action.rs:41`,
  `runfiles_tree_action.rs:167`): dead at the pin by ruling (no rule class sets the output
  kind). Listed by ruling.
- `evaluator.rs:1413`, :3683, :6105: judged in Part A; Java cannot reach the states.
- `grouped_deps.rs:133`, :143, `incremental_in_memory_node_entry.rs:43`, `environment.rs:1791`:
  a match arm excluded by the test just above it; invariants.
- `dump.rs:102`, :442: a value type without a registered printer; a registration gap would show
  in `dump`, a diagnostic command. Unchanged in the range; judged in 57q.
- `node_entry_visitor.rs:210-263`, `exec/runfiles_tree_updater.rs:288-304`,
  `output_checker.rs:949-970`, `action_execution_function.rs:1914-1994`,
  `bin/blaze-build-replay.rs:357-432`: methods of test or replay seams that their one caller
  does not call. Not product paths.
- `util/concurrent`: `abstract_queue_visitor.rs:90`, `named_fork_join_pool.rs:67`,
  `fork_join_pool.rs:501`, :726, :1070, :1073, `thread_pool_executor.rs:101`, :189: each names
  the one Java caller and the argument it passes; states that caller cannot make. Unchanged in
  the range.
- `exec/executor_setup.rs:490`, `exec/remote_action_file_system.rs:2089`, :2166,
  `actions/action_template.rs:169`, `analysis/actions/abstract_file_write_action.rs:139`:
  invariants with the Java line that excludes them. Unchanged in the range.
- `panic!(` added in the range: `commands/bep.rs:1677` (Java's null check, see section 5) and
  two in test code of `action_execution_function.rs` (Java's own exceptions in the ported test
  actions).
- Outside the list of crates but in what I read: `blaze_remote/src/hooks.rs:131` (Java's
  `checkState`, see section 5).

I found no not-ported path under another name that is not covered by a ruling.

## State of the five conditions of the PASS at `ef318436`

1. **The stall step lands with P14-1 to P14-4 answered.** Met. A-11, A-12 and A-13 are closed.
   New: A-15 (S2).
2. **A-4.** Open; not in the commit. A step is staged (see the opinion below).
3. **A-10 (standing rule on the quiescence reading).** Stands. Nothing to report: I found no way
   to a wrong reading in the new account either.
4. **The gate.** Holds: `.restartable(` has no caller outside `crates/blaze_skyframe/src/tests/`.
5. **B-4 and B-5.** Half met: the receiver choice reads `--rewind_lost_inputs` (B-5 closed); the
   executor's `rewindingEnabled` and the retries flag still read the remote policy (B-4, second
   half, open).

## Pre-landing opinion on the staged A-4 step and erratum 15 (not part of the verdict)

This is an opinion on files outside the repository, at `~/.cache/blaze/work/i3/a4/edit/`.
Nothing of it has run or landed, and it binds nothing. The files I read had these sha256 sums:

- `skyframe-restart-r15.md` `aab024c6059a285ba1fe33fef7ca486dbd5f81c6b67f33f8593ac2360b889a83`
- `evaluator.rs` `148db625b6db334bda46f3045a035204ab6f5d7569ba70de4a34d01ef73f7cdc`
- `environment.rs` `3fd8b81da234d00b666587c1a9ae9a9d1cff41317b73c2be57b2a611e1acb354`
- `abort_wake_test.rs` `59207ad9e10d1fbf2436aa687ed30396ab65bb1bf2f7bbe128a29355f6fe9f4b`

They are not the sums root's message names (`fc37df93…`, `ea4399b0…`, `8fc7ddff…`,
`e52c58a8…`): the owner changed the staging after that message. The erratum's own text names
`environment.rs` as `70357f34…`, which is not the file I read either; the erratum and the staged
files should be brought to one state before the step runs. The two bases in `a4/orig/` equal the
tree at `e7743b8a`.

**Does the argument hold against the Java? Yes, with one deviation that the erratum states.**

- The Java lines it cites say what it says they say (`AbstractParallelEvaluator.java:625-644`,
  :696, :703, :722-724, :762-771, :777; `NodeEntryVisitor.java:161-169`, :234-238;
  `AbstractQueueVisitor.java:429-433`, :489-491).
- The core: a frame woken after the evaluation stopped goes on with the code after its wait.
  That code is what Java's first run of the function executes after a dep read as missing; the
  re-run Java would make is never started once the visitor refuses new work. A key the frame
  requests there and that is not done computes nothing, which is a schedule Java allows (its
  queued task returns without running).
- The three gaps are real, and the staged fixes for the first two match Java: a dep that became
  done while the frame waited reads as undone when the evaluation was interrupted or is
  aborting or the visitor blocks new actions (`entry_seen_in_normal_evaluation`), and `resolve`
  abandons in the same cases. Root's question to the owner is answered in the file I read: the
  check after the future's wait in the staged `environment.rs` reads the interrupt flag and
  `visitor_blocks_new_actions()`.
- The third gap (`depend_on_future`) is closed only in part: the node ends aborted without the
  registration and without the external dep Java records. It has no product caller at the
  commit (`.depend_on_future(` appears only in the visitor's delegation,
  `multi_executor_queue_visitor.rs:223`), and the erratum sizes the rest as A-4b. Acceptable if
  A-4b is kept as stated and the `PORT:` note at `wait_for` stays.
- The deviation that remains (section 4 of the erratum, timing): a key that became done only
  through the evaluations the frame waited for reads as done in the code after the wait, where
  Java's first run read it as missing. Java cannot reach that state for a key outside partial
  reevaluation. It can be seen only through effects outside the node (events and posts that are
  not stored, other side effects). The owner's sweep covers 86 listener sites by a line-order
  rule; it does not cover side effects that are not events. That limit should be said in the
  erratum. It is an honest listing and would not block.

**Would it close condition 2?** In substance, yes: once the step has landed with its tests
measured (the erratum's table still says "Not run yet") and with A-4b recorded as owed, A-4
would be closed and the timing deviation would remain as a listed S2 with its reason. The
closing itself needs this role to read the landed commit.

**B-6 (S2, older than the range, the owner's own report).** The wait for a shared action's
result (`skyframe_action_executor.rs:480-520` `wait_for_shared_result`) has the third gap's race
of its own: the copy can go on and commit after the evaluation stopped. It is in
`blaze_sky_exec`, outside the staged step. Open.

## Not read, or not settled by reading

- The working tree, and so everything that landed after `e7743b8a` (the route (d) step of
  06:44:42, the fix of C-2, the staged second half of B-4).
- `crates/blaze_vfs` (the closable stream of the Unix file system and the testing hooks); only
  the trait and its default in `file_system.rs:29-60`.
- The new test files of the range outside the ones named (`blaze_exec/tests/
  output_stream_close_test.rs`, `file_write_strategy_test.rs`, the gRPC tests of `blaze_bes`).
- The other two address-keyed per-command memos (`MapEachAdaptors`, `InCommandDepsets`).
- For C-1: nothing was run; whether a non-tracking command with more than one executor has the
  same exposure inside one attempt; whether the allocator reuses the addresses in practice in a
  server.
- For the discard: whether every value kept after it that holds an unowned handle is kept safe
  by its heap's owner (decision D7).
- For the injector: every spawn context of a product build traced to its action file system.
- The JDK's buffered stream close (S4 item 2) is stated from knowledge, not from a source read.
- `stall_gate_test.rs` outside :1215-1560 only by test name and assertion.

## Verdict

**STOP**, bound to `e7743b8a`.

Blocking finding:

- **C-1** (S1 by reading): `crates/blaze_runtime/src/dispatcher.rs:274-342` (one
  `end_command` for all attempts of a retried command) with
  `crates/blaze_analysis/src/config/transitions.rs:1239-1296`, :1343 (address-keyed memo,
  owner-less implementation), against `BlazeCommandDispatcher.java:291-320` and
  `BlazeRuntime.java:790-791`. It is lifted by a fix (the per-command slots ended wherever a
  command's graph is dropped, at least between attempts) or by evidence from the code that the
  first attempt's module heaps cannot be freed before the loop ends; then this role re-checks.

Nothing else blocks. The conditions I would have put on a PASS, which stand for the re-check:

1. A-4 lands as erratum 15 describes, with its tests measured and A-4b recorded; this role reads
   the landed commit.
2. The second half of B-4 lands (`skyframe_action_executor.rs:1482-1503` reads the option, as
   `SkyframeActionExecutor.java:355-357`).
3. A-15 is fixed, or stays masked and is marked at `evaluator.rs:2870-2878` with the Java lines
   (`ParallelEvaluator.java:145-156`) until a stallable key can be a root.
4. The standing rule A-10 and the gate (no `.restartable(` outside the engine's tests) continue.
