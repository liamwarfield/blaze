# Review: engine and execution, checkpoint 58a

Role: engine and execution reviewer (Fable 5.2, read-only), the role that wrote
`docs/reviews/2026-12-22-engine-exec-57q.md`. Commit read: `ef318436` (checkpoint 58a).
Written 2026-12-23, 03:21 MST (from `date` at 03:21:22; not re-read after).

Ranges read, all from `git show` / `git diff` / a `git archive` of `ef318436` under
`~/.cache/blaze/work/review-engine-58a/` (my scratch directory), never from the working tree:

- Engine: `git diff e7fac18c ef318436 -- crates/blaze_skyframe/src crates/blaze_util/src/concurrent`
  (steps 0b-1d, 0b-2, 0b-4, the identity-token and input-metadata changes), read whole (2151
  lines without the test files), plus the tests I name below.
- Execution and node dropping: `git diff e7fac18c ef318436` over `crates/blaze_exec`,
  `crates/blaze_sky_exec`, `crates/blaze_buildtool`, `crates/blaze_buildtool_testing`, and the
  parts of `crates/blaze_sky_top`, `crates/blaze_sky_analysis` and `crates/blaze_runtime` that
  carry node dropping B.3 b and c, Skymeld steps 1 and 2 and the keyed symbol owners.
- Plans and notes: `docs/skyframe-restart-r12.md`, `-r13.md`, `-r14.md`; the owner's
  `~/.cache/blaze/work/i3/0b1d/DESIGN.md`, `0b2/DESIGN.md`, `0b4/MANIFEST`, `0b4/measure.out`;
  `~/.cache/blaze/work/exec-6/STATE.md` and `skm0/FINDINGS.md`; the tails of
  `ea-8/STATE.md` and `server-5/STATE.md`; root's rulings in `docs/decisions.md` from
  2026-12-22 21:46 to 2026-12-23 03:07.

Nothing was run: no Cargo, no oracle, no Bazel, no Blaze, no network, no subagent. Every
statement is by reading the Rust at `ef318436` against the Java at the pin. Test results and
probe results quoted are the owners', not mine. I edited nothing except this file and my scratch
directory.

Ranking rule applied (the user's decision of 2026-12-22): a difference in console text, order or
format alone is listed and does not block; wrong behaviour and unmarked gaps do.

## Verdict in short

**PASS**, bound to `ef318436`, with five conditions (at the end).

- The four conditions of the PASS at `e7fac18c` are met: A-1, A-2, A-3 and A-5 are closed, each
  with a test; A-6 to A-9 are closed or moot. A-4 (older than both ranges, product path) is
  still open and still marked.
- The gate holds: `.restartable(` has no caller outside `crates/blaze_skyframe/src/tests/`.
- With the mode off the range does change what a product evaluation executes, in seven places.
  Two of them change behaviour, both by the plan: the fresh thread now pushes on the worker's
  deque (N-28), and the activity account is kept in every evaluation, so a product evaluation
  that reads quiescent with a thread waiting now gets the cycle release, and a wrong reading
  would be a crash with a text of its own, not a wrong result. I found no way to a wrong
  reading (A-10, S2).
- 0b-2 and 0b-4 agree with the plan and errata 12 and 13. I found nothing wrong without a
  marker. One `unported!` site is left (A-12) and two `unreachable!` sites stand on a path Java
  supports (A-11); by root's ruling those two are unported paths under another name. All three
  are closed by the planned stall step.
- Erratum 14 is sound in the main and I agree with the owner's reading of why the overlap-0
  test may still fail after it. Four points on the plan (P14-1 to P14-4); P14-1 is the one that
  matters: after the step nothing parks at the gate for a handed-off stalled key, so the
  `gate_park` trigger of `wake_if_stuck` stops asking for root tasks.
- Node dropping, the Skymeld steps, the input-metadata memo, the message stream and the codec:
  no S1. One masked deviation (B-4) and four S4.

## Counts

| Rank | Count | Findings |
|---|---|---|
| S1 | 0 | |
| S2 | 2 new, 1 carried | A-10, B-4; carried: A-4 |
| S3 | 3 | A-11, A-12, A-13 |
| S4 | 5 | A-14, B-5, B-6, B-7, B-8 |

Closed since 57q: A-1, A-2, A-3, A-5, A-6, A-7, A-9; A-8 is moot (its site is gone).
Open from the review of 57p and not counted again: F-3, F-5, F-6, F-10 to F-14 (I did not
re-check them here except where B-4 touches F-6). One observation outside my crates (O-1) is not
counted.

Known failing at 58a by root's list, not mine: `blaze_sky_top`
`tests::whole_dict_readers_test`, and
`skymeld_parallelism_test::many_top_level_targets_keep_the_jobs_parallel_at_overlap_0`.

## Part A, engine

Lines are of `crates/blaze_skyframe/src/evaluator.rs` at `ef318436` unless a file is named.

### 1. The four conditions of the PASS at `e7fac18c`

| Id | State | Evidence at `ef318436` |
|---|---|---|
| A-1 (one-thread order of a waiter for a parked inline frame) | closed, test | `restartable_test.rs:1002` `waiter_in_a_batch_for_a_parked_inline_frame_continues_before_the_inline_parent_at_one_thread`; expected order `P A B c Z r u c B+ Z+ A+ P`, which is the Java order I derived in 57q (`P A B c Z r u c B Z A P`). Also the E3 test at `:788` and the N-29 test at `:748`. Mechanism: N-29 (the inline parent's return by resume, `signal_parents_and_enqueue_if_ready` :6828-6891, `finish_inline_signals` :6902) and N-31 (`wait_for` :7002 parks on a parked frame). |
| A-3 (fresh thread past the inline depth pushed on the wrong queue) | closed, test | `compute_on_fresh_thread` :4489 runs the body under `slot.hold_as_worker(..)`; test `restartable_test.rs:856` `fresh_threads_past_the_inline_depth_push_on_the_worker_deque_at_one_thread`. |
| A-2 (hang: a cycle through a wait for a parked frame) | closed, test and fix | Test `restartable_test.rs:1043` `cycle_through_a_wait_for_a_parked_frame_is_found_at_quiescence` (B1 → R → B2 → B1, expects the cycle `[B1, R, B2]`). Fix: the wait is a `Parked::Node` in the account (N-31), and 0b-4's `release_if_quiescent` :3165 → `release_cycle` :3216 ends it. |
| A-5 (the split of new deps for a changed restartable node) | closed, ported, test | Root first ruled a fifth `unported!` site; 0b-2 then ported the split: `register_deps_after_restartable_run` :4203-4265 against `AbstractParallelEvaluator.java:725-771`; test `restartable_test.rs:1258` `changed_restartable_node_splits_its_new_deps_by_the_deps_of_its_last_build`. |

A-6 to A-9:

- A-6 (locks on the commit path): closed. `take_ticket` reads the atomic `parked_ticket_count`
  before the map; the fresh thread's `waits` lock is replaced by the thread-local `FRAMES`.
- A-7 (the builder method is public): closed. `EvaluatorBuilder::restartable` is
  `#[doc(hidden)]` and its doc (:872) names the grep that guards it.
- A-8: moot, the state 4 site it was about is removed by 0b-4.
- A-9 (test header): closed, the header paragraph of `restartable_test.rs` says what the tests
  stand on.
- A-4 (S2, product path, older than both ranges): **still open**, marked by the PORT note at
  `wait_for` (:7099-7104, "Open, own item after 0b-2"). Carried as condition 2.

`.restartable(` outside `crates/blaze_skyframe/src/tests/`: **none.** `git grep '\.restartable('`
at `ef318436` finds 8 calls in `restartable_test.rs`, 5 in `restartable_tester.rs`, and the doc
comment at evaluator.rs:872.

### 2. The gate: what a product evaluation (mode off) now executes

The mode has the same single switch as at `e7fac18c` (the set filled only by
`EvaluatorBuilder::restartable`). With it empty, these lines of the range run in a product
evaluation. Product paths first.

| # | Where | What runs now | Behaviour |
|---|---|---|---|
| 1 | `count_task` :2952, `task_started` :3008, `task_dropped`, `thread_started`, `thread_exited` :3046, `park` :3071, `unpark` :3145 | the activity account, no longer behind `stall_gate` (0b-4, state 4); `wake_if_stuck` :3099 is still behind the gate (K-1) | **changed by plan**: `release_if_quiescent` :3165 can now reach `release_cycle` :3216 in an evaluation without a gate. See A-10. |
| 2 | `compute_on_fresh_thread` :4489 | `slot.hold_as_worker(..)` in every mode (N-28): the fresh thread's pushes go on the worker's deque and `is_current_worker_pool()` is true on it | **changed by plan** (r9 :919-948): task order past the inline depth. See A-14. |
| 3 | `compute_claimed` :4676 / :4695; `signal_parents_and_enqueue_if_ready` :6828-6891; `finish_inline_signals` :6902 | the `FRAMES` thread-local push and pop; `inline_parent_of` and a `pushes` vector per commit. With the mode off only `SignalPush::InlineParent` can be collected and `INLINE_RETURN_BY_RESUME` is always `None` | none |
| 4 | `wait_for` :7002 | reads `node.lock().owner()` and `parked_frames` at each wait; the wait is `wait_for_outcome_noting(&seen, &stop)` with `stop = is_released(key)` | none while `parked_frames` is empty, which holds: it is filled only by a state-1 park, a forced wait on one, or an N-29 return, and each needs a restartable function as seed (erratum 13 section 1; I followed the three fill sites). The wait then is `managed_block(false, ..)` as before. |
| 5 | environment.rs :1087-1123 | `defers = defer && !(any undone dep is restartable)` | none |
| 6 | `maybe_handle_dirty_node` :5467 | the new branch is for a restartable key; the blocking path is the old one | none |
| 7 | fork_join_pool.rs `begin_block`, `run_resume` | ticket-state code runs only with a ticket; the resume loop only for a resume | none |

So the answer to "does any line change what a product evaluation does" is: yes, rows 1 and 2,
both by the plan and both stated by the owner; rows 3 to 7 add work and no behaviour.

**A-10 (S2).** Row 1 makes a product crash depend on the account being exact. If the account
ever reads `running == 0 && queued == 0 && roots_left == 0` while work is in fact running, and a
thread is parked on a node without outcome, the node is released, its wait answers
`DoneKind::InCycle`, and `construct_result` then fails its `check_state!` ("a quiescence release
(restart plan state 4) found no cycle", or Java's "had no cycle beneath it" with keep_going).
Before 0b-4 the same state could only hang (the owner's K-3: a former hang becomes a crash).

I looked for uncounted running work in an evaluation without a gate and found none:

- `eval_batch` (:7410-7572): the slots outside the stall queue are `count_task`ed; the
  stall-queue slot runnables are uncounted but exist only with a gate (K-2, see A-13).
- `compute_in_pool` (:4610): the requester parks as `Parked::Join(pending)`, which
  `release_cycle` skips, and `HandOff::finish` runs before the account closes.
- `compute_on_fresh_thread` (:4451): `thread_started` before the spawn, the requester parks as
  `Parked::Join`.
- Root tasks (:2774-2865): the evaluating thread does not compute, and `roots_left > 0` blocks
  the release until every root has a task.
- `release_if_quiescent` also returns when a parked thread's condition is already met
  (`some_parked_condition_met`), when aborting, and when interrupted.

The failure mode is a crash with a text of its own, not a wrong result, and I found no path to
it, so S2 and not blocking. The owner's evidence (theirs): `blaze_skyframe` whole 746 passed, 0
failed, 19 ignored; cycle matrix 4 of 4; 75 of 75 repeats; analysis medians re2 10.0 s to 10.0 s,
brotli 7.9 s to 7.9 s, workerd 23.9 s to 24.4 s; VmHWM within 0.2 %. Condition 3.

### 3. 0b-2 and 0b-4 against the plan and errata 12 and 13

**0b-2 (a dirty restartable node).**

- `handle_known_children_for_dirty_node` :4361 is `AbstractParallelEvaluator.java:385-412`, with
  the same check text ("Dirty parent had missing child").
- The restartable branch of `maybe_handle_dirty_node` is `:329-339` of the Java, with
  `shouldPreventNewEvaluations`.
- `enqueue_child` gained `enqueue_parent_if_ready`; the partial-reevaluation branch of
  `enqueueChild` carries a PORT note for 0b-3.
- `register_deps_after_restartable_run` :4203-4265 re-reads the old deps with
  `get_all_remaining_dirty_direct_deps` and checks they are a subset; the check is on Blaze's
  own bookkeeping, not on a path Java takes differently.
- `depend_on_future` / external deps in a restartable run: PORT-marked blocking form, 0b-3.

Nothing wrong without a marker.

**0b-4 (state 4) and the owner's deviations.**

- **K-4** (a released wait answers `DoneKind::InCycle`, not a new kind): acceptable. The four
  readers handle it as the wait graph's cycle answer (:5041, :5513, :6553,
  environment.rs:1242), and `push_cycle_rdep` (:6365-6372) keeps the cycle's requesters out of
  `rdeps_to_bubble_up_to`, which is what the detector needs. A second kind would have the same
  four arms.
- **K-5** (work goes on after the release; only the waits for released nodes end): I agree, and
  it follows Java better than r9's "compute nothing". A dep registered and never evaluated is
  an undone node with no cycle beneath it, which `SimpleCycleDetector.java:155` (through
  `:402-404`) rejects; Java's function would have requested it and had it evaluated. Test
  `restartable_test.rs:1875` `a_dep_requested_after_the_release_is_evaluated`.
- **K-6** (the evaluating thread is counted while it hands the roots on,
  `enqueue_roots_one_task_each` :2916 / :2928): sound. Without it the account could read
  quiescent between two roots. It is on the restartable-root path only.
- `release_cycle` skips `Gate`, `Join` and `Batch` parks. For `Join` and `Batch` that is right:
  they wait on work the account counts.

**Sites that panic on a path Java supports** (root's ruling: an unported path under another
name). Panic-like lines added in the engine range: `fork_join_pool.rs`
`ticket.expect("made before with a ticket")` and `unreachable!("a park's ticket ends before its
park began")` in `end_block`. Both are invariants of the Blaze-only ticket mechanism (no Java
path behind them); not findings. `eval_dep` :3492 likewise. The ones that are findings:

**A-11 (S3).** `evaluate_roots` :2826-2830 and `enqueue_roots_one_task_each` :2897-2901:
`unreachable!` for a stallable key as a root on a multi-pool executor. Java supports it: the
runnable is queued until the go-ahead (`NodeEntryVisitor.java:256-259`,
`MultiExecutorQueueVisitor.java:100-111`). Both sites are older than this range (they are in
`e7fac18c` at :2726 and :2797) and I did not rank them in 57q; under root's ruling they are
unported paths. Two further facts:

- The route (`node_entry_visitor.rs:66-86`) sets `should_stall_awaiting_signal:
  key.is_stallable()` for any multi-pool executor, so the sites also fire on a two-pool
  executor, where Java never stalls (`executionPhaseTasksGoAhead = executionPhaseExecutorService
  == null`, `MultiExecutorQueueVisitor.java:66`).
- Not reachable from the product today: non-merged execution sets no executor
  (`SkyframeExecutor.java:1956-1965`), so it gets the default visitor, and the merged
  evaluation's roots are `BuildDriverKey`s.

Honest in their comments (Java lines and stage named), wrong macro. Closed by erratum 14,
ruling 2. Condition 1.

**A-12 (S3).** The last `unported!` of the engine: `submit_node_task` :3974
("MultiExecutorQueueVisitor.execute", a stallable key's task in the restartable mode). Honest.
`unported!(` count in evaluator.rs: 4 at `e7fac18c`, 1 at `ef318436`. Closed by the stall step.

**A-13 (S3).** K-2, a hang older than the range: a stalled batch slot's runnable is not in the
account and no thread parks at the gate for it, so neither `wake_if_stuck` nor the release sees
it. Named by the owner for the stall step. Reachable only with a gate and a stallable key in a
batch whose requester does not itself park at the gate.

**A-14 (S4).** Row 2 above (N-28) is a product order change that rests on the owner's three
order probes before landing; their results went to root and are not in the notes I read. Cite
them in `i3/STATE.md` or the decisions entry so the next reader can find them.

### 4. Erratum 14 (`docs/skyframe-restart-r14.md`, the stall step) as a plan

Java facts I checked: `MultiExecutorQueueVisitor.java:100-111` (a stalled runnable is queued
and not counted as running), `:147-156` `launchQueuedUpExecutionPhaseTasks` (sets the go-ahead,
executes each queued runnable **on the execution-phase pool**, drops the list),
`NodeEntryVisitor.java:233-262` (`shouldStallAwaitingSignal = key instanceof StallableSkykey`).

**The design is sound in the main.** It closes the last `unported!` (its place 3) and the two
`unreachable!` sites (its ruling 2), and K-2 (A-13), provided its tests land with it. Its form
(c), an inline-claimed stallable key keeping the forced wait, is a marked deviation and not
reachable from the product by the erratum's own argument (`foreign_pool` :4564-4580); I agree.

Points the plan should answer before the step lands:

- **P14-1.** After the step no thread parks at the gate for a handed-off stalled key.
  `wake_if_stuck` (:3099) asks for a root task when `gate_park || stuck` (:3107). With the
  `gate_park` half never true, a root task is asked for only when `running == 0`. At an overlap
  below 100 % the roots past the first `parallelism` would then be analysed one at a time:
  the evaluation stays live, the analysis loses its parallelism. The erratum does not say what
  serves the root queues after the step (for example: the trigger at the `Join` park of a
  stalled hand-off, or a count of stalled tasks in the condition).
- **P14-2.** The rule "stalled == 0 or the gate is not open" assumes `ctx.stall_gate` whenever
  the visitor stalls. A three-pool executor without a gate would count stalled tasks for ever
  and `wait_for_tasks` would hang where Java returns. The product sets both together
  (`skyframe_build_view.rs:1459-1463`); state the invariant and assert it at the build site.
- **P14-3.** Two sources of truth for "go ahead": the engine's `StallGate` and the visitor's
  flag (the product calls `stall_gate.go_ahead()` then `launch_queued_up_execution_phase_tasks()`,
  `skyframe_build_view.rs:1661-1669`). The stalled/queued classification should follow what the
  visitor did with the runnable (a two-pool visitor never stalls, see A-11), not the key alone.
- **P14-4.** A launched stalled task runs on the execution-phase pool whatever its route
  (`MultiExecutorQueueVisitor.java:152-155`). The task's `PoolScope` must say so; it matters for
  a test key that is stallable and not an execution-phase key.

**The overlap-0 test.** Root has ruled the step lands even if
`many_top_level_targets_keep_the_jobs_parallel_at_overlap_0` still fails. The owner's reading
(decisions 03:07, item 5): completion keys past the gate still block until they are
restartable. **I agree.** After the step the 30 `BuildDriver` frames still wait in
`HandOff::wait` (30 live threads), and each launched completion frame blocks in `wait_for` on
the shared library's key. With idle workers present the cap of 64
(`MERGED_EVALUATION_MAX_THREADS`, `skyframe_build_view.rs:1392`) is reached before the shared
batch's slots get workers through `try_reserve`, so its requester runs them one at a time. In
exec-6's thread dump (theirs) the stall's forced workers were 30 of 75 threads; the step
removes those and leaves the other blockers. The test should stay failing and visible, not be
re-baselined.

## Part B, execution, node dropping, Skymeld

### 5. Node dropping B.3 b and c

- **`NodeDroppingInconsistencyReceiver`**
  (`crates/blaze_sky_exec/src/node_dropping_inconsistency_receiver.rs` against
  `NodeDroppingInconsistencyReceiver.java:38-107`): the two tables, `isExpectedInternal`, the
  two entry points and the throw text match. Faithful. (B-8 for the key list's format.)
- **`RewindableGraphInconsistencyReceiver`**
  (`rewinding/rewindable_graph_inconsistency_receiver.rs` against the Java `:58-190`): the two
  constructor flags, the early return for `--heuristically_drop_nodes`, the Skymeld case of
  `BUILDING_PARENT_FOUND_UNDONE_CHILD` (only when there are unrewindable undone children) and
  the new `ALREADY_DECLARED_CHILD_MISSING` arm match line for line. `list_children` and
  `list_items_with_limit` match `:175-189` and `StringUtil.java:93`.
- **The choice of receiver** (`crates/blaze_sky_top/src/skyframe_executor.rs:952-982`,
  `:3157-3218` against `SequencedSkyframeExecutor.java:321-345`): the same three inputs and the
  same order of the three results; the delegate is set before the sync, as `:273`.
  `heuristically_drop_nodes()` :3173 is `decideKeepIncrementalState` `:433-444`.

  **B-4 (S2, masked, PORT-marked).** `rewinding_enabled` is read from the executor's
  lost-inputs policy (`skyframe_action_executor.rs:1499-1503`), not from the flag
  `--rewind_lost_inputs` (`SequencedSkyframeExecutor.java:342-345`). With the flag set and no
  remote module policy, Java installs the rewindable receiver and Blaze the node-dropping one or
  `THROWING`. The note argues no input can be lost then, so no rewinding inconsistency can
  arise; that is true of the rewinding arms, and the two receivers agree on the node-dropping
  arms, so I see no input on which they differ today. It is still a value taken from another
  place than Java's (F-6 territory). Condition 5.
- **`decideKeepIncrementalState`** (`command_environment.rs:539` and `:1136-1160`,
  `incremental.rs:1350` against `SequencedSkyframeExecutor.java:405-458`): the three warnings
  are there with Java's text, the reset rule (`old != new || !track`) and the GC flag match.
  `keep_edges(track_incremental_state)` at `incremental.rs:1148` is `createEvaluator` `:229`.
  Blaze drops an edge-less graph when the command gives it back, Java at the start of the next
  command; memory only, and Java's own warning says the state is not reusable.
- **The non-incremental sweep** (`skyframe_build_view.rs:940-953` against
  `SkyframeExecutor.java:3689-3702`): every done node with a value whose key is an
  `ActionLookupKey`. Sequential where Java is parallel (PORT note); the order of Java's sweep is
  not defined either. `is_any_action_lookup_key` adds the template-expansion and
  coverage-report keys, which the sweep meets and the top-down walk does not.
- **The progress receiver's removals** (`skyframe_progress_receiver.rs:337-456` against
  `SkyframeExecutor.java:3546-3640`, `:3646-3668`): FILE removes its FILE_STATE key,
  DIRECTORY_LISTING its DIRECTORY_LISTING_STATE key, a CONFIGURED_TARGET with a genquery scope
  dep `remove_if_done`, PACKAGE its GLOBS deps under `SINGLE_GLOBS_HYBRID` (PORT note:
  unreachable at the pin). Same order of calls. Faithful. `InMemoryGraphHandle::remove` /
  `remove_if_done` take the shard lock then the node lock, documented.

  **B-7 (S4).** The comment at `skyframe_executor.rs:985-987` still says the receiver is
  "installed only for a command that executes"; the code installs it when
  `execution.is_some() || incremental.is_some()` (:1008). For an executor with neither, the
  removals do not happen under `--heuristically_drop_nodes`; memory only. Fix the comment and
  say so.

Owner's evidence (ea-8, theirs): brotli with `--notrack_incremental_state` twice and then with
tracking on one server per side, all exit 0, 53/1/1 actions on both sides.

### 6. Skymeld steps 1 and 2

- **`SkymeldModule`** (`crates/blaze_runtime/src/bazel_modules.rs:2234-2368` against
  `lib/skyframe/SkymeldModule.java:25-109`): `before_command` sets
  `env.set_merged_analysis_and_execution(..)`; the six conditions, their order and the log
  texts match.
- **Order in the dispatcher**: `module.before_command` (dispatcher.rs:599) runs before the UI
  state tracker is made (:675-678), as `BlazeCommandDispatcher.java:493` before `:555`. The
  tracker swap that `build.rs` did at `e7fac18c` is gone, and with it a deviation.
- **Readers**: every Java reader of `withMergedAnalysisAndExecutionSourceOfTruth` /
  `isMergedSkyframeAnalysisExecution` at the pin has its Rust reader: `BuildTool.java:409`
  (build.rs:721, build_tool.rs:1130), `BlazeCommandDispatcher.java:1044` (dispatcher.rs:678),
  `RemoteModule.java:1202` (build_remote.rs:965, :1201), `BuildEventServiceModule.java:423`
  (bep.rs:2295), `SequencedSkyframeExecutor.java:329` (skyframe_executor.rs:3198, through
  `SkyframeExecutorInputs.merged_skyframe_analysis_execution`, set at query.rs:298 and
  info.rs:84).

  **B-5 (S4).** The doc comment at `bazel_modules.rs:2231-2232` still says `beforeCommand` "is
  ported with the build command (`crate::commands::build::determine_if_merging_analysis_execution`)";
  that function was removed in this range.
- `BuildDriverFunction` has no change in the range. `AnalysisAndExecutionPhaseRunner` /
  `analyze_and_execute_targets`: the one change is the non-incremental graph handed to the
  analysis-finished callback (above).

Owner's evidence (exec-6, theirs): brotli probe, exit 0 on all eight commands on both sides,
same action counts, outputs equal except the JVM items of `info`.

### 7. The input-metadata memo, the module registry, completion

- **`SkyframeInputMetadataProvider.skyframeLookups`**
  (`skyframe_action_executor.rs:4930-4940`, `:5301-5320`, `:5358-5379` against
  `SkyframeInputMetadataProvider.java:56-103`, `:128`, `:151-161`): the memo, the env dropped
  outside `withSkyframeAllowed` and after a miss, and the two JUnit tests are ported. The
  provider is per action on both sides.

  **B-6 (S4).** Java reads a memoized value without the monitor (`:66-68`); Blaze takes the map
  lock for a hit too, and holds it over the miss path, where
  `env.get_values_and_exceptions` evaluates the dep in the blocking mode (Java's
  `env.getValue` returns at once). A second include-scanner thread of the same action then
  waits for that evaluation even for a key it already has. Only after a rewind; no wrong
  result, no lock cycle that I can see (the dep's action has its own provider).
- **`ModuleActionContextRegistry`** (`crates/blaze_exec/src/exec/module_action_context_registry.rs`
  against `ModuleActionContextRegistry.java:60-215`): `build` (the restriction filter, the last
  registration of a type wins, the unmatched-restriction error) and `BazelStrategyModule`'s five
  restrictions match. I read the rest of this port (the per-build registrations in
  `execution_tool.rs` and `execution_phase.rs`) in outline only; see "Not read".
- **`TopLevelArtifactHelper.getAllArtifactsToBuild`** (`events.rs` against
  `TopLevelArtifactHelper.java:204-240`): matches, and it fixes a difference at `e7fac18c`,
  where a requested group with no artifacts was kept.
- **`ActionOutputDirectoryHelper.knownDirectories`**: the bounded map is now a hash map with an
  order queue; which entry goes first is Blaze's own and is PORT-marked as before. The
  `expect` in the eviction loop is on the structure's own invariant.

### 8. The message stream and the codec

- **`AsynchronousMessageOutputStream`**
  (`crates/blaze_exec/src/exec/io/asynchronous_message_output_stream.rs` against
  `lib/util/io/AsynchronousMessageOutputStream.java:60-83`, `:96-124`, `:129-139`): faithful.
  A write failure sets the exception and completes the future before the close (`:70-72`); the
  close's own outcome is kept only if the future is not done (`:74-78`); the first failure wins;
  `close()` returns an I/O failure and raises an unchecked one again (`:134-135`); a write after
  a failed write returns silently and a write after a clean close panics as
  `IllegalStateException` (`:99-107`). Owner's tests: 6 (theirs).
- **`map_codec.rs`**: comments only (11 lines, the decoder's branch comments reworded); no
  change of behaviour.

### S4, execution

- **B-8.** The node-dropping receiver's throw text prints the other keys with Rust's `Debug`
  where Java prints the collection's `toString`; format only.

### Outside my crates

- **O-1 (not counted).** The keyed symbol owners (steps "sym1", "sow") live in
  `blaze_starlark`, `blaze_analysis`, `blaze_packages`, `blaze_sky_loading` and
  `blaze_repo_rules`; in my range there is only the test
  `blaze_sky_top/src/tests/unexported_provider_identity_test.rs`. I read
  `crates/blaze_starlark/src/symbol_generator.rs` against
  `net/starlark/java/eval/SymbolGenerator.java:37-176` and it matches (owner equality, index,
  export, the hash). `SymbolOwner::Label` stands for owners Java keys by Skyframe keys; that is
  PORT-marked and belongs to the analysis reviewer's range. I did not review the call sites.

## Not read, or not settled by reading

- The per-build action-context registrations (`execution_tool.rs`, 458 changed lines;
  `execution_phase.rs`, 279) beyond the registry's `build` and the module order: outline only.
  No verdict on them here.
- `worker_process_metrics.rs`, `cgroups_info.rs`, `executor_setup.rs` and the test files of
  `blaze_exec`: not read.
- The test bodies of `restartable_test.rs` other than the six named above: names and expected
  orders only.
- `docs/reviews/2026-12-22-engine-steps.md` (I read its recheck), `ea-8/STATE.md` beyond the
  node-dropping entries, plan revisions r9 to r11 beyond the lines cited.
- The engine's edge-less mode (`keep_edges(false)`) is older than the range; node dropping
  B.3 b now turns it on for `--notrack_incremental_state`. I did not re-review that mode.
- Whether the account can read quiescent wrongly under a schedule I did not think of (A-10):
  not settled by reading; the owner's repeats are the evidence.
- The owner's three N-28 order probes (A-14): not seen.

## Verdict

No blocking finding. Conditions:

1. The stall step lands with erratum 14 amended for P14-1 to P14-4 (or with each answered in
   the erratum), and with its tests. It closes A-11, A-12 and A-13. Until it lands, the two
   `unreachable!` sites of A-11 become `unported!` if anything else touches those functions.
2. A-4 gets its own step, as its PORT note says ("own item after 0b-2"); 0b-2 is in.
3. A-10: a crash with the text "a quiescence release (restart plan state 4) found no cycle"
   (or "had no cycle beneath it" out of a build with no cycle) in any product run goes to the
   engine owner as a fault of the account, with the run kept; it is not re-run as a flake.
4. As at 57q: no call of `EvaluatorBuilder::restartable` outside
   `crates/blaze_skyframe/src/tests/` before conditions 1 and 2 are met and the same reviewer
   role has read that step.
5. B-4: the receiver choice reads `--rewind_lost_inputs` as Java does, or the F-6 item records
   why the executor's policy is the same value on every input, with a test.

**PASS**, bound to `ef318436`.
