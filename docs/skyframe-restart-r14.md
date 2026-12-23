# Restart plan, erratum 14: 5-stall (a stalled key holds no thread)

**Author:** I3. **Date:** 2026-12-23. **Agreed by root:** 02:02:49 (5-stall, with four
conditions; this text is condition 1).

**What it amends.** Revision 9 (`skyframe-restart-r9.md`) with errata 10 to 13. It moves part of
stage 5 forward: the stall queue for the stallable keys that are handed to the execution pool,
and for the stalled tasks of a batch. Where it differs from the earlier text, it wins.

**Code lines** are of the tree after 0b-4 landed (2026-12-23 02:07; `evaluator.rs` sha256
`b96061d6…`; blaze_util `concurrent/multi_executor_queue_visitor.rs` as of that tree).
**Java paths** are relative to `src/main/java/com/google/devtools/build/`.

## 1. The finding it fixes

exec-6's skymeld overlap-0 finding (`~/.cache/blaze/work/exec-6/skm0/FINDINGS.md`), which I
checked against the Java on 2026-12-23 at about 02:00:
- At `--experimental_skymeld_analysis_overlap_percentage=0` with 30 top-level targets, the 24
  actions of a shared library run one at a time (24.3 s, against 3.3 s at overlap 100).
- Each target's `BuildDriverFunction` hands its `TargetCompletionKey` to the execution pool
  (`compute_in_pool`, evaluator.rs:4610). The task claims the key and waits for the go-ahead in
  `stall_until_go_ahead` (:3413-3480), inside `managed_block(true, …)`: a forced block, so its
  pool starts a worker for it whatever the thread cap (`RunBudget`, :271-295,
  `force_reserve`).
- So 30 stalled keys hold 30 forced workers, and 30 `BuildDriverFunction` threads wait for the
  hand-offs. With the analysis pool's workers that is 75 live threads, over
  `MERGED_EVALUATION_MAX_THREADS` = 64 (blaze_sky_top `skyframe_build_view.rs:1392`, passed at
  :1459). After the go-ahead, the batch of the library's inputs needs spare workers through
  `try_reserve`, which fails above the cap, and its requester runs the slots itself, one after
  another.
- Java: no thread waits. A stallable key's runnable is put in `queuedPendingGoAhead` without a
  thread (lib/concurrent/MultiExecutorQueueVisitor.java:100-111) and executed on the go-ahead
  (:149-158), which `AnalysisOperationWatcher` gives (lib/analysis/AnalysisOperationWatcher.java
  :70-90; SkyframeBuildView.java:722). The runnable is not counted in the visitor's
  `remainingTasks` while it waits: `executeWithExecutorService` (AbstractQueueVisitor.java
  :321-341) is called only at the launch.

At overlap 100 nothing stalls and the count stays under 64. After this change, a stalled key's
task, once launched, is the same counted task of the execution pool as at overlap 100.

## 2. The change

### (a) Stallable tasks wait in the visitor's stall queue, counted

Three places hand a stallable key's task to the executor today:
1. **The hand-off** (`compute_in_pool`, :4610-4657, reached through `foreign_pool`,
   :4564-4580). `foreign_pool` sets `should_stall_awaiting_signal: false` (:4576), and the key
   waits at the gate in `compute_claimed` (:4684-4685), on a forced worker.
2. **A batch's slot tasks** (`eval_batch`, :7410 and on; the slot loop :7490-7523). A slot whose
   key's route is stallable goes to the stall queue as an **uncounted** runnable (:7494-7512).
   A foreign stallable slot is also taken at once by a counted task of the execution pool that
   waits at the gate (:7524-7546), on a forced worker.
3. **A restartable stallable key's node task** (`submit_node_task`, :3945-3986): today the
   temporary `unported!` (:3974).

After the change all three hand the task to the executor with `should_stall_awaiting_signal:
true` (Java: NodeEntryVisitor.java:256-259, `key instanceof StallableSkykey`), so the visitor puts
it in `queuedPendingGoAhead` while the go-ahead has not been given
(multi_executor_queue_visitor.rs `execute_in_pool`, Java :100-111), and executes it on the
go-ahead in order (`launch_queued_up_execution_phase_tasks`, Java :149-158). Each is a counted
task of the run (`count_task`'s `outstanding`, :2952), counted under a new `stalled` count of
the activity account instead of `queued`; its `CountedTask` knows it was stalled.
- Place 1: `foreign_pool` keeps the stall flag of the key's route (Java's flag), and the hand-off
  waits as it does today (`Parked::Join` on the hand-off; slot given back, not forced).
- Place 2: the stallable slots go to the stall queue counted; the second loop's stallable branch
  (:7538-7545) is deleted, since the stalled task itself runs on the execution pool once
  launched, in the order of the slots (Java launches the list in its order, :152-155).
- Place 3: the `unported!` is replaced by the same counted stalled hand-on.

A launched task starts as any counted task; when it starts, `task_started` lowers `stalled`
instead of `queued`. Its `compute_claimed` finds the gate open and computes at once
(`stall_until_go_ahead`, :3419-3421): no forced block.

### (b) Quiescence counts the stalled tasks and drops them

`release_if_quiescent` (:3165-3198) and the activity account (`Activity`, :375-400):
- **Quiescent** stays `running == 0`, `queued == 0`, no root left, no parked condition met, and
  gains: `stalled == 0` or the gate is not open. With the gate open, a stalled task is launched or
  being launched by a running thread (the product gives `stall_gate.go_ahead()` before
  `launch_queued_up_execution_phase_tasks()`, skyframe_build_view.rs:1661-1669), so it will start:
  not quiescent. With the gate closed or released, no launch has begun, so the stalled tasks are
  all in the stall queue: Java's evaluation is quiescent there too (they are not in
  `remainingTasks`).
- **Step 1** becomes: at quiescence, if a thread is parked at the gate or `stalled > 0`, the gate
  is released without the go-ahead (if closed) and the stalled tasks are dropped. Then return;
  the cycle release (step 2) can come at a later quiescence, as today.
- **The drop.** Under the activity lock, step 1 only decides. The tasks are taken from the
  visitor and dropped in `apply` (:3129), with no lock held, since a dropped task's destructors
  take the activity lock (`CountedTask::drop` → `task_dropped`). Each dropped task closes its own
  account:
  - a hand-off's task drops its `HandOffSender` (:2301-2307), so the requester gets
    `HandedOff::Dropped` and publishes `Aborted` (:4650-4656), the same outcome as a stalled
    key the gate let go today (`compute_claimed_now` with `may_compute` false, :4778-4800);
  - a slot task drops its `SlotTask` (:2236-2242), so `slot_task_dropped` records the slot and
    the requester's join (`BatchGuard::join`, :2165-2185) finishes it with `abort_slot` (:2121):
    the slot reads `Aborted` and its key is not evaluated, as Java's never-launched runnable
    leaves it;
  - a restartable key's node task is dropped unrun: the node stays in flight, as Java's never-run
    runnable leaves it.
  This also fixes K-2 of erratum 13: a slot held in the stall queue with no thread parked at the
  gate can no longer hang the evaluation, since it is counted and dropped.
- **An abort or an interrupt** with stalled tasks queued: step 1 does not depend on `aborting`
  (only step 2 does), so the abort's quiescence drops them, and `wait_for_tasks` (:2934-2947)
  sees `outstanding` reach 0. Without this, a counted stalled task would keep the evaluating
  thread waiting for ever.
- **The visitor's part** (multi_executor_queue_visitor.rs, my grant): a method that takes the
  queued runnables out of `queued_pending_go_ahead` without giving the go-ahead and leaves the
  list empty, so later stallable tasks still queue. PORT: no Java counterpart (Java never empties
  the list; its runnables are garbage); deleted in stage 7 with `CountedTask`. About 25 lines.
- **The trait** (`multi_thread_pools_quiescing_executor.rs`, not in my grant): one method with a
  default that takes nothing, so `node_entry_visitor.rs`'s test executor needs no change. About 8
  lines, sent to root as a diff for the owner's yes (condition 3).

**The counting deviation.** Blaze counts a stalled task in the run's `outstanding` count from
its hand-on, under the separate `Activity::stalled`, while Java's `remainingTasks` does not hold
a stalled runnable until its launch (`executeWithExecutorService`, AbstractQueueVisitor.java
:321-341, is called only at the launch, MultiExecutorQueueVisitor.java:149-158). Quiescence
comes out the same: the rule reads `stalled` only with the gate open (or no gate), when the task
is launched or being launched by a running thread and so will start, which Java counts too;
with the gate closed or released no launch has begun, so the stalled tasks are exactly Java's
uncounted list, and the rule ignores them as Java does, then drops them so that `outstanding`
reaches 0.

### Ruling 2 (root, 02:16:51): a stallable root

Java enqueues each root as any key (ParallelEvaluator.java:141-147 →
NodeEntryVisitor.java:243-260), so a stallable root's runnable goes through the stall flag
(:256-259) and waits in `queuedPendingGoAhead` (MultiExecutorQueueVisitor.java:100-111) until the
go-ahead. Today the two root paths panic on one (`unreachable!`, evaluator.rs:2826-2830 in
`evaluate_roots`, :2897-2901 in `enqueue_roots_one_task_each`). After the change:
- a blocking stallable root does not go into a root queue; it gets its own counted stalled task
  (`submit_stalled_root`), which on the go-ahead evaluates it as a root of a root queue is
  (`evaluate_root`, the body of `drain_root_queue` for one root), and at a quiescence without the
  go-ahead is dropped unrun, the root not evaluated, as Java's never-launched runnable leaves it;
- a restartable stallable root is handed on by `submit_node_task` with the stall flag (place 3);
- in `evaluate_roots`, when a stallable root is handed on, the evaluating thread counts as a
  running thread while it hands the roots on (as erratum 13's K-6 does in
  `enqueue_roots_one_task_each`), so that an evaluation whose roots all stall sees its quiescence
  at the end of the hand-on.
It needs nothing beyond the stall queue of (a) and (b). Tests:
`a_stallable_root_waits_for_the_go_ahead_in_the_stall_queue`,
`a_stallable_root_without_the_go_ahead_is_not_evaluated`, and the stallable blocking root of
`a_restartable_stallable_key_without_the_go_ahead_stays_in_flight` (the one-task-each path).

### (c) Deviation: an inline-claimed stallable key keeps today's wait until stage 7

A stallable key that a thread claims inline still waits in `stall_until_go_ahead` in a forced
block, as today. That is the blocking engine's form of Java's queued runnable, and stays until
stage 7 deletes the inline computation.

**Why it does not occur in the merged evaluation** (the only evaluation with a closed gate,
`EvaluationContext::stall_gate`):
- The stallable keys are `TargetCompletionKey` and `AspectCompletionKey`
  (TargetCompletionValue.java:54, AspectCompletionValue.java:42; blaze_sky_exec `keys.rs:348`,
  `:408`, `STALLABLE` and `EXECUTION_PHASE` both true). Both are execution-phase keys
  (`TopLevelActionLookupKeyWrapper extends ExecutionPhaseSkyKey`,
  TopLevelActionLookupKeyWrapper.java:22).
- Java requests them only from `BuildDriverFunction` (BuildDriverFunction.java:354, :608, :637),
  `TestCompletionFunction` (TestCompletionFunction.java:55) and as the roots of an execution
  without merging (SkyframeExecutor.java:1952), which has no execution pool and no gate. Both
  requesting keys are plain `SkyKey`s (BuildDriverKey.java:26; TestCompletionValue.java:59), so
  their functions run on the regular pool (NodeEntryVisitor.java:245-253); the Rust keys are
  likewise neither CPU-heavy nor execution-phase (keys.rs:460, :650).
- `foreign_pool` (:4564-4580) hands an execution-phase key requested from any pool of this run
  other than the execution pool to the execution pool. So a request of a stallable key from
  those two functions is always a hand-off (place 1) or a batch slot (place 2), never an inline
  claim.
- The only other way to an inline claim is a thread without `POOL` of this run. Fresh threads
  inherit it (:4466, :4478). Error bubbling runs only after an abort under nokeep_going, and
  `stall_until_go_ahead` ends its wait on `aborting` at the first poll (:3450-3455).

So (c) is reached only by tests that request a stallable key from the execution pool, and by
none of the product's paths. The erratum's tests keep one such test (the existing stall-gate
tests) to show the old wait still works.

## 3. What the tests judge

New tests in blaze_skyframe (each with its own time limit):
1. **The parallelism tests. Correction (2026-12-23).** This item first said:
   - `batch_slots_run_in_parallel_while_stalled_keys_wait_for_the_go_ahead` would be the test
     shown failing on the tree and passing staged;
   - with S requesters plus S forced workers past the cap C (as 30 + 30 > 64), the batch keys
     would run "P (on the tree: 1)" at once.

   That was wrong. The test passes on the tree (tree-side run, log
   try-swap-test/20261223-041200-3818704.log: 1 passed, 0.80 s), for two reasons:
   - After the go-ahead each completion key holds a thread on the tree and with the step alike,
     so the thread use the batch meets is the same.
   - Before the go-ahead, the tree's gate waiters are forced blocks, and a pool with a forced
     block starts workers whatever the cap (fork_join_pool.rs:60, :918). So an execution-pool
     batch gets its workers on the tree too.

   I had counted the forced workers against the cap without checking the pool's rule for forced
   blocks. The test stays as a test of the batch's parallelism after the go-ahead. The test of what the step changes for the cap is
   `analysis_batches_keep_their_threads_while_stalled_keys_wait_for_the_go_ahead`:
   - `DRIVERS - 1` drivers hand on completion keys and wait; the last asks for a batch of six
     regular keys before the go-ahead.
   - The cap is the drivers plus the regular pool's 3 workers plus 1.
   - Judged: the batch runs 3 at a time.
   - On the tree each waiting completion key holds a live thread, counted against the cap, and
     the batch ran 2 at a time (log try-swap-test/20261223-043202-3969238.log).
   - Stage 7 removes its `max_threads` line, as erratum 12, G4.

   The tree-side run of the whole stall_gate_test module (that log) gave 19 passed, 6 failed:
   - the cap test above;
   - `a_stalled_hand_off_holds_no_thread_before_the_go_ahead`: the execution pool had 4 live
     workers before the go-ahead, not 0;
   - `a_stallable_root_waits_for_the_go_ahead_in_the_stall_queue` and
     `a_stallable_root_without_the_go_ahead_is_not_evaluated`: the `unreachable!` at
     evaluator.rs:2826;
   - `a_restartable_stallable_key_waits_for_the_go_ahead`: the `unported!` at :3974;
   - `a_restartable_stallable_key_without_the_go_ahead_stays_in_flight`: the `unreachable!` at
     :2897.

   The two drop tests (items 3 and 4) pass on the tree, which releases these keys at the gate.
2. `a_stalled_hand_off_holds_no_thread_before_the_go_ahead`: before the go-ahead the evaluator's
   live threads are the requesters and the pools' first workers, not twice the requesters; after
   it every key is computed.
3. `stalled_tasks_are_dropped_at_quiescence_without_the_go_ahead`: no go-ahead comes; the
   evaluation ends; the handed-off keys and the stalled batch slots end `Aborted`, as today's gate
   release gives. Covers K-2 (slots stalled, no thread parked at the gate).
4. `stalled_tasks_are_dropped_when_the_evaluation_aborts`: a nokeep_going error while stalled
   tasks are queued; the evaluation returns with the error (no hang in `wait_for_tasks`).
5. `a_stalled_task_launched_by_the_go_ahead_runs` (as written; planned as
   `a_launched_stalled_task_keeps_the_evaluation_from_quiescence`): the go-ahead's giver ends at
   once after it, before the tasks it launched have started; the evaluation is not seen quiescent
   (nothing dropped, the keys computed).
6. `a_restartable_stallable_key_waits_for_the_go_ahead` and
   `a_restartable_stallable_key_without_the_go_ahead_stays_in_flight` (place 3).
7. Unchanged and run: the stall-gate tests (`stall_gate_test.rs`, whole), the batch tests,
   `the_gate_is_released_before_the_cycle_at_the_next_quiescence` (releases stay
   `["gate", "cycle"]`), the cycle matrix.

The judges of condition 2: blaze_skyframe whole; blaze_util `concurrent` tests; test 1 shown
failing on the tree and passing staged; repeats from the copied binary; section 9's measurements;
reuse-check; and the product judge, exec-6's `skymeld_parallelism_test` whole
(blaze_buildtool_testing; I only run it) with the overlap-0 test no longer skipped, wall time
before and after.

## 4. The last `unported!(`: removed, at small cost

5-stall removes it. The `unported!` at evaluator.rs:3974 (a restartable stallable key's task in
`submit_node_task`) is the same hand-on as places 1 and 2: once a stalled task can be counted and
dropped, its branch becomes "count it as stalled and hand it on with the stall flag". The cost
on top of 5-stall: about 10 lines of code replacing the 25 lines of the site and its note, and
the two tests of item 6 (about 80 lines, with a test key that is stallable and of a restartable
function). After 5-stall, `unported!(` in blaze_skyframe is 0.

The two `unreachable!` sites for a stallable root on a multi-pool executor are served in this
step too (root's ruling 2, above).

## 5. Size

- evaluator.rs: 150-250 lines changed (the account's `stalled`, step 1 and the drop in `apply`,
  the three hand-ons, the deleted branch of `eval_batch`, the notes: the `RunPtr` note
  :324-336 and the `Activity` note no longer say a stalled task is uncounted).
- multi_executor_queue_visitor.rs: about 25 lines; the trait: about 8 lines (through root).
- Tests: about 280 lines.
- Also, since evaluator.rs is touched: erratum 12's G1 note and test, and G8's doc wording of
  `log_measurements`.

## 6. The review of 58a: P14-1 to P14-4

The reviewer's points on this plan (docs/reviews/2026-12-23-engine-exec-58a.md, section 4), each
answered in the code staged for the landing. Lines are of the staged copies in
`~/.cache/blaze/work/i3/5s/edit/` (evaluator.rs unless named); they move when it lands.

**P14-1 (what serves the root queues).** Before this step a driver that requested a stalled key
parked at the gate, and a park at the gate asked for a root task (`wake_if_stuck`, the `gate_park`
half). After it, nothing parks at the gate for a handed-off key: the driver waits in
`Parked::Join` on its hand-off, or in `Parked::Batch` for its slots. Left alone, a root task would
be asked for only when no thread runs, and the roots past the first `parallelism` would be
analysed one at a time. The fix: a park that waits for a task its executor holds until the
go-ahead asks for a root task, as a park at the gate does. `park_as(parked, serves_roots)`
(:3216) gives `wake_if_stuck` its `serves_roots` flag (:3244, :3252). `park` (a gate park serves
the roots, as before) calls it. The hand-off passes whether its task was held (:4814). A batch
passes whether any slot's task was held: `Batch::stalled_slots`, :2120, read by the join's park at
:2230. Test: `roots_past_the_parallelism_are_analysed_beside_threads_that_wait_for_held_tasks`
(stall_gate_test.rs:1554) has six drivers on two root tasks. Each analyses (a sleep), then waits
for a held completion key. It asserts that the drivers past the first two are analysed two at a
time; without the fix, one at a time. It prints its wall time. The product's numbers are in
section 7.

**P14-2 (the invariant on `ctx.stall_gate`).** Invariant: an evaluation whose executor holds a
task until the go-ahead has a stall gate. The product sets the two together:
skyframe_build_view.rs gives the merged evaluation's context `stall_gate: Some(..)` with the
merged executor, and its go-ahead callback calls `stall_gate.go_ahead()` before
`launch_queued_up_execution_phase_tasks()`.

The check stands where a task is held (`Run::task_stalled`, :3133), the one place that knows the
executor held one. It is not at the build site: a three-pool executor without a gate is valid
while no stallable key is evaluated, and executor_wiring_test.rs evaluates on such executors.

Broken, the invariant is the evaluation's crash, with the text "the executor held a task until
the go-ahead in an evaluation without a stall gate". `note_crash` records it, and it is not a
panic, because a panic there could unwind the evaluating thread (a stallable root's hand-on)
while other tasks still use the run. The quiescence rule then treats "no gate" as "not open"
(`stall_gate_open`, :3378, and the rule at :3341), so the held tasks are dropped at the next
quiescence. The evaluation ends and `evaluate` rethrows the crash, where it would otherwise wait
for the held tasks for ever.

Test: `a_task_held_until_the_go_ahead_without_a_stall_gate_crashes_the_evaluation`
(stall_gate_test.rs:1614), with a three-pool executor and no gate. The crash text is rethrown and
the held key never runs. I add no assert in skyframe_build_view.rs. If root wants one there as
well, it is a two-line diff through root.

**P14-3 (the stalled/queued classification follows the visitor).** A task is now counted as
stalled only when the executor says it holds it. The trait has a new method
`execute_in_pool_noting_stall(.., on_stall)` (multi_thread_pools_quiescing_executor.rs:52,
default: reports nothing). `MultiExecutorQueueVisitor` calls `on_stall` under the lock of its
stall list, just before it queues the runnable (multi_executor_queue_visitor.rs:277, :293). That
is the lock its launch and `take_stalled_runnables_for_drop` take, so the classification is done
before the task can start or be dropped. `execute_in_pool` is that method with a no-op
`on_stall`.

On the engine side, `submit_counted` (:3023) counts every task as queued. For a stall route it
passes `on_stall = task_stalled`, which moves the task from `queued` to `stalled` and sets the
task's shared flag (`CountedTask::stalled: Option<Arc<AtomicBool>>`, :444; `is_stalled`, :455).
`task_started` and `task_dropped` read the flag. The flag is allocated only for stall routes.
`NodeEntryVisitor::execute_noting_stall` (node_entry_visitor.rs:101) carries the callback, and
`execute` is it with a no-op callback.

A visitor without an execution pool has had the go-ahead from the start
(MultiExecutorQueueVisitor.java:65, :102), so it never calls `on_stall`. A stall-flagged task on
it is a queued task. Test: `on_stall_is_called_only_for_a_runnable_held_until_the_go_ahead`
(multi_executor_queue_visitor_test.rs:294) covers three pools before and after the go-ahead, the
flag off, and two pools. The lock order is the executor's stall list, then the activity; nothing
takes them the other way round, since `apply` drops held tasks with no lock held.

The engine gate and the visitor flag are still two sources of truth. The quiescence rule reads the
gate to decide whether held tasks will start. It is exact under the product's order (gate, then
launch, both on the running thread that gives the go-ahead, so no quiescence lies between them).
If a launch came while the gate is closed or released, the rule could read quiescence with
launched tasks not yet started. Step 1 would then drop nothing (the list is gone after the
launch), and it never reaches the cycle release while `stalled > 0`. The tasks start and the
evaluation goes on: no wrong outcome, and no hang. The `Activity::stalled` doc says so.

**P14-4 (the pool of a launched task).** A task that its executor held runs, once launched, on
the execution-phase pool whatever its route (MultiExecutorQueueVisitor.java:150-158, the
`execute(.., EXECUTION_PHASE, false)` at :154). The counted task now enters
`PoolScope(ExecutionPhase)` when its flag says it was held (:3053), and its route otherwise.

Test: `a_launched_task_runs_as_the_execution_pools_whatever_its_route` (stall_gate_test.rs:1665)
uses a stallable key that is not an execution-phase key, as a root. Its task is held and then
launched. The execution-phase key it asks for is computed on its own thread (`foreign_pool` sees
an execution-pool thread), not handed to the execution pool as it would be from the regular
pool's scope.

## 7. The overlap-0 test after the step (root's ruling (a) of 02:30)

Root ruled in advance that the step lands for what it is shown to do, under the full regime,
even if `skymeld_parallelism_test::many_top_level_targets_keep_the_jobs_parallel_at_overlap_0`
still fails. That test stays failing and listed, with its cause. Its data:

**Wall times** (blaze_buildtool_testing `skymeld_parallelism_test`, whole, `--nocapture`; one
target, then 30 targets after `clean`):

| Run | Code | default overlap: 1 / 30 / 120 targets | overlap 0: 1 / 30 targets |
|---|---|---|---|
| run 3 (try-swap-test log 20261223-032849-682438) | 5-stall without P14 | 3.127 / 3.165 / 3.293 s, ok | 3.124 / 24.356 s, FAILED |
| run 4 (log 20261223-035011-1894891) | 5-stall with P14-1 to P14-4 | 3.127 / 3.163 / 3.290 s, ok | 3.124 / 24.301 s, FAILED |
| sampler run, copied run-4 binary | the same | (not run) | 3.251 / 24.300 s |
| gdb run, copied run-4 binary | the same | (not run) | 3.129 / 24.724 s |

The bound is the one-target time plus 12 s. The 24 `sleep 1` actions below the shared `L` take
3 s at 8 at a time and about 24 s one at a time. P14-1 changes nothing here (24.36 s → 24.30 s).
Its root tasks serve the analysis while drivers wait for held keys, and at overlap 0 the time
goes after the go-ahead.

**Live threads after the go-ahead.** These come from the copied run-4 binary
(`~/.cache/blaze/work/i3/5s/bin4/`), sampled every 0.2 s (`5s/sample-overlap0.sh`, output
`5s/overlap0-samples.txt`):
- In the one-target build, the evaluator's threads reach 24 (40 in the process), with 8 sleeps at
  once.
- Within 0.2 s of the 30-target build's start, the evaluator has 64 threads (73 in the process).
  That is `MERGED_EVALUATION_MAX_THREADS`, skyframe_build_view.rs:1392. It stays at 64 until the
  build ends (samples at 5.4 s to 29.3 s of the run).
- Never more than one `sleep` runs at once in that phase: one in 103 of its 107 samples, none in
  the other 4 (between two actions).

One gdb dump of all 73 threads at 12 s (`5s/dump-overlap0.sh`, output `5s/overlap0-dump2.gdb`,
classified in `overlap0-dump2.classes.txt`) shows where the 64 evaluator threads are:

| Threads | Where |
|---|---|
| 30 | the 30 `BuildDriverFunction` frames, each in `HandOff::wait` (`compute_in_pool`) on its completion key |
| 16 | `Run::wait_for` from an `ActionExecutionFunction` (actions waiting for a node another thread computes) |
| 8 | `Run::wait_for` in a batch slot (`Batch::run_slot` in `eval_batch`) of an `ActionExecutionFunction` |
| 1 | the one running action, a slot of `L`'s input batch (`Batch::run_slot` → `ActionExecutionFunction`) |
| 9 | pool workers, idle |

Before the step, exec-6's dump had 30 forced workers parked at the gate among 75 threads. They
are gone: no thread waits at the gate, and each completion key's hand-off waits in the stall
queue without a thread until the go-ahead (test
`a_stalled_hand_off_holds_no_thread_before_the_go_ahead`).

**The cause, restated.** After the go-ahead the 30 drivers still hold their threads in
`HandOff::wait`, and each launched completion key blocks in `wait_for` on its deps. The cap is
then reached before `L`'s batch of 24 actions gets workers: a slot gets a worker only through the
pool's spare-thread budget, and that budget is spent. So `L`'s requester runs the slots itself,
one at a time. In Java these frames return null and give their threads back. The fix is the
restartable completion and driver functions of stage 5a (restart plan, section 4). Until then the
overlap-0 test stays failing and listed with this cause. It is not re-baselined.

**Correction (2026-12-23).** This section first named
`batch_slots_run_in_parallel_while_stalled_keys_wait_for_the_go_ahead` as the test that shows
what the step fixes, "on the tree it fails; with the step it passes". That was wrong: the test
passes on the tree (section 3, item 1, gives the reasons).

What this step does fix for the threads is before the go-ahead. A completion key waiting in
the stall queue holds no thread (`a_stalled_hand_off_holds_no_thread_before_the_go_ahead`: 4 on
the tree, 0 with the step). So work in the other pools, such as analysis at an overlap below
100 %, keeps the threads that the cap allows
(`analysis_batches_keep_their_threads_while_stalled_keys_wait_for_the_go_ahead`: 2 at a time on
the tree, the pool's 3 with the step). After the go-ahead the thread use is the same as on the
tree, which is why the overlap-0 test does not change.
