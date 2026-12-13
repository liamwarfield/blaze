# Restart plan, revision 5: review

Reviewer role: restart-plan reviewer (read-only). Date 2026-12-13, report written 13:05 MST
(`date`). Under review: `~/.cache/blaze/work/i3/review/skyframe-restart-r5.md`, sha256
`e9be246d2becff855bae775f83894c73d406ec97e52ef3d852ec58456dc43d1b` (checked, equal). Code:
`f16ce89e`. Last report of this role: `2026-12-12-restart-plan-r3.md`, PASS at `43ffe9b6`.
Plan lines are of the r5 file. Rust lines are of `f16ce89e`. Java paths are relative to
`src/main/java/com/google/devtools/build/` at the pin.

**Verdict: STOP, bound to the plan's sha256 `e9be246d…` and to `f16ce89e`.**

| Blocking finding | Blocks |
| --- | --- |
| N-11 (P1): at one thread, state 1 runs a blocking requester's restartable children first to last; Java runs them last to first | stage 0b's mixed-mode engine work (states 1 and 8), and through it stage 2 |
| N-13 (P2): `scripts/restart-inventory check` fails for the plan (two registered names and one file without a stage) | the start of stage 0b, by the plan's own rule (:985) |

N-12 (P2) is owed in revision 6 before 0b's mixed-mode work; it does not block the rest of 0b.
N-1 and N-2 of the third report are answered. Section 4.4's additions (invalidation, the three
rows, `getParallelEvaluationExecutor`, F12) are right in substance; their text points are P3.
Both blocking findings are from reading; nothing was run except the inventory script.

## 1. Read and not read

Read: the brief; AGENTS.md; PORTING.md "Skyframe"; the third report in full; the diff of
revision 4 to 5; the r5 file :1-1007 (sections 1 to 16 and the head of appendix A);
`engine-diff-57i.md` and `engine-diff-57i-recheck1.md` in full. Java:
InvalidatingNodeVisitor.java :60-570; EagerInvalidator.java :30-91;
AbstractInMemoryMemoizingEvaluator.java (the invalidation call sites only, by grep);
SkyFunctionEnvironment.java :180-300, :1138-1146; AbstractParallelEvaluator.java :440-456;
ParallelEvaluator.java :128-150; ParallelEvaluatorContext.java :184-186;
lib/profiler/ThreadMetadata.java :94-170; lib/skyframe/GlobsFunction.java :176-200. Java tests:
EagerInvalidatorTest.java :348-420, :500-600, :655-720; ParallelEvaluatorTest.java :4135-4240;
RewindingTest.java at the three lines; RewindingTestsHelper.java :426-470, :1274-1420, :3032-3125.
Rust at `f16ce89e`: `evaluator.rs` :225-320, :1670-1710, :2270-2470, :5236-5400;
`fork_join_pool.rs` :1-60 and its `take` (:720-734); the outline of `invalidation.rs`;
`eager_invalidator_test.rs` :470-530; `memoizing_evaluator_test.rs` :4440-4475.
Run: `scripts/restart-inventory check` (on revision 4 and on the r5 file) and `help`.

Not read: appendix A beyond its head, appendix B; sections 5.5, 5.6, 9 to 13 beyond one pass;
what the third report found faithful (2.2, 2.3, section 5), which revisions 4 and 5 did not
change beyond N-8; the engine outside the ranges above (`eval_dep`, the take-back, the wait
graph); the staged fix4 and the repair of the engine re-check's N1 (neither is in a commit); the
JDK; the bodies of the Rust tests; the 57d and 57c engine reports beyond 57d's verdict line.

## 2. N-1 to N-10 of the third report

| Finding | State |
| --- | --- |
| N-1 | **Answered**, in the form I recommended: state 8 (:622-648) and 2.2 (:153-156); Java registers only after `compute` (AbstractParallelEvaluator.java:696, :741-770). It now rests on state 1's request, so N-11 reaches it; one sentence is too wide (N-15) |
| N-2 | **Answered** for checkpoint 57c: header (:5-12), risk 7 (:886-893), state 8's two tests (:649-655), 4.3 (:409-410). The same class is open again at `f16ce89e` (N-12) |
| N-3 | Answered: the receivers, the appendix B row. `check` now fails for another file (N-13) |
| N-4 | Answered (the script's `help` states the first-cell rule) |
| N-5 | Answered: 2.1 (:95-107); the two probes are in the pool's header (`fork_join_pool.rs:17-22`) |
| N-6, N-7, N-8, N-9 | Answered: 2.1 (:111-121); 4.1 first row; 5.1 (:442-446, Java :480, :487); section 4 |
| N-10 | Answered in 2.1; 15.1's P2-2 row (:931) still says "to root for a ruling" (P4) |

## 3. Blocking findings

**N-11 (P1; blocks 0b's states 1 and 8, and stage 2). The order at one thread.**
- Plan :552-565 and :632-638: a blocking request of a restartable node "enqueues it on its pool
  ... and parks"; a batch "enqueues every restartable key ... and parks once"; a worker that
  blocks "gives its slot back and a replacement worker starts".
- Java: `enqueueChild` enqueues `c1..cn` in order (AbstractParallelEvaluator.java:759-770); the
  worker pops its own queue last in, first out (plan 2.1 :88-94). At one thread: `cn, ..., c1`.
- The pool as stage 0a built it: a task submitted by a worker goes onto that worker's deque; a
  worker takes its own tasks from the back, and another worker steals from the front
  (`fork_join_pool.rs:720-734`). A requester that parks runs nothing of its own deque. The
  replacement worker's deque is empty, so it steals the oldest task: `c1` first, and before
  `c1` any older task that lay under the batch.
- The blocking engine has Java's order at one thread only because the requester takes the batch
  slots itself, last to first, and never parks there (`evaluator.rs:5389-5393`; engine review F2).
  State 1 removes exactly that for restartable keys.
- Effect: none in the product during 0b. From stage 2 on, the stage's own probe turns round:
  `fork-order-default` (packages `p5 ... p1` under the blocking target-pattern functions of
  stage 6) and every blocking parent over `PACKAGE`. This is the class the engine reviewer
  stopped twice (F2, N2) and stage 0a's stop rule ("any one-thread case that still differs from
  the oracle").
- Nothing in the plan would see it: section 6's tests have no one-thread order case, and
  section 9 does not run the fork-order probes per stage.
- Expected in revision 6:
  - state 1 states the rule for the wait: Java's order at one thread for the restartable keys a
    blocking requester enqueued from a worker of the same pool, and for a batch that mixes
    blocking and restartable keys (for example: while its condition is not met, the requester
    runs the tasks of its own deque, newest first, down to the deque's depth at the request, and
    parks only when none is left; any rule with the same order will do);
  - 0b's matrix gets the two probe graphs at one thread in every mix of modes, expected order
    Java's, written before the code;
  - section 9 gets the two fork-order probes and the `--jobs=1` action-order probe of the engine
    re-check's N2, per stage from stage 2 on.
- To show it wrong: the line of the plan or of the pool that makes a parked requester's own
  deque run newest first.

**N-13 (P2; blocks the start of 0b by the plan's rule).** Plan :985: "`check` must pass before
each stage starts. A function added later is put in a stage in the same change."
`scripts/restart-inventory check <r5>` prints: `missing: ActionEnvironmentKey`, `missing: ViewKey`,
`lookup sites without a stage: crates/blaze_sky_loading/src/action_environment_function.rs`
(98 registrations, 3 failures). Both names are registered at `f16ce89e`
(`action_environment_function.rs:143-144`, `skyframe_executor.rs:443`), since checkpoint 57d or
57g. The count of :983 (94 registrations, 92 names) is stale. Expected: the two appendix A rows
(Java `ActionEnvironmentFunction`, lib/skyframe/ActionEnvironmentFunction.java:39), the appendix
B row, the count, and `check` passing on revision 6.

## 4. Other findings

**N-12 (P2; owed in revision 6 before 0b's mixed-mode work). The engine under 0b is not the one
the text names.** 4.4 (:319) says stage 0a ends at checkpoint 57j; the engine re-check at
`f16ce89e` is STOP (N1: a meter permit held across a wait; N2: action order at `--jobs=1`), and
fix4 lands in 0a's tail. The plan's own risk 7 cuts stage 0 on a repaired and re-checked engine.
Owed:
1. Header, :272, :377-378, risk 7: 0b is cut on the engine with N1 and N2 repaired and
   re-checked (the commit named), not on 57c or 57j.
2. The routing paragraph (:346-367) replaced by what landed. Until then one line of it is wrong
   to follow: "The staged fix4 is deleted when 0b starts" (:366-367). **This line and item 1 are
   the only part that must be right before 0b is cut at all**; root's order can stand for the
   text until revision 6.
3. Section 6, a state of its own: a blocking requester parked for a hand-off of a blocking dep
   to a task of the dep's pool. It must say: who owns the claim while the task is queued (state
   1's wait for a blocking node ends at "no owner", :554-557); that the queued task is counted
   in state 4's account; what a dropped task does to the claim and the requester at an abort
   (state 5, :609-610); that the take-back can take an unstarted claim back from a queued task
   (state 8's blocking deps, :636); that the thread bound of state 1 (:562-565) holds with one
   more parked thread per crossing.
4. Resources given back at a wait. After N1's repair the permit is given back at a wait inside
   the metered block; the CPU semaphore has its informee hook (:275, :828). The plan must say
   that both fire at the parks 0b adds (state 1, state 8, the hand-off), with an engine test,
   and that the meter's give-back is deleted with the blocking path (stage 5 or 7; section 11's
   list and pattern). Reachable for the meter only in stage 5 (every key requested inside the
   metered block is a stage 5 function by section 4's stage 5 row; appendix A not re-read).
5. Profile lanes (ThreadMetadata.java:117-128: the sort index comes from the thread name's
   prefix and number). With fix4 the execution keys are on `skyframe-evaluator-execution-N`
   lanes; what stays different until stage 7 is the number of lanes per pool (one more worker
   per blocked thread) and a requester's lane holding its task for the whole wait. Owed as a
   sentence in 2.1 (:108-110) and in section 9's profile item; not before 0b.

**N-14 (P3; with 0b's state 4 work). The activity account is not "always kept" at `f16ce89e`.**
`task_dropped`, `thread_started`, `thread_exited`, `park` and `unpark` return at once without a
stall gate (`evaluator.rs:2275-2415`); there is one `queued` count, not one per pool, and no
futures. So 4.1 (:293) and 4.4 (:319) overstate stage 0a, and state 4 (:576-578) is 0b's work
in full. State 4's rule itself still holds as written. Expected: say so, and name the cost: one
lock at every enqueue, start and end of every evaluation (Java: an atomic count,
AbstractQueueVisitor's `remainingTasks`), measured under section 9's time bound.

**N-15 (P3; with states 1 and 8).** State 8 (:639-644) says the request "returns only once the
dep has an outcome". It also returns at an abort (state 5) and at the cycle release (state 4,
step 2), with the dep queued, running or between runs and the reverse dep already registered at
the request. If the function then throws, Java has no such edge (it registers after `compute`;
SkyFunctionEnvironment.java:854-870). Expected: the rule for the edge on those two wakes
(removed with the undone newly requested deps), and the two cases in state 8's tests.

**N-16 (P3; before the invalidation step is cut). Section 4.4, invalidation.** What it ports and
releases is right: the 8 tests and their lines match (`eager_invalidator_test.rs:499-515`,
`memoizing_evaluator_test.rs:4467`; six need the interrupt, EagerInvalidatorTest.java:349, :502,
:538; `interruptDuringRewind_parentAlreadySignaled`, :666, needs `Reset`, rewinding and the
deleting visitor, no interrupt). Owed in the text:
- What is ported: each visitor is a `ForkJoinQuiescingExecutor` that owns a pool of its own
  (`dirty node visitor`, `deleting node visitor`, `availableProcessors()` threads) with its own
  `ErrorClassifier` (InvalidatingNodeVisitor.java:79-87, :95-103, :243, :420), not the
  evaluation's pools; the pending sets that survive an interrupt (:170-226); the skip at
  `Thread.interrupted()` (:513); the chunked start and the rdep removal after quiescence of the
  deleting visitor (:255-296); the `InterruptedException` out of `EagerInvalidator.delete` and
  `invalidate` to `performInvalidation` (AbstractInMemoryMemoizingEvaluator.java:150, :481-489).
- What 0b's other work depends on: nodes left in flight by an interrupted evaluation are deleted
  at the next one (same file :131-134). A restartable node is in flight from `enqueueing`
  (NodeEntryVisitor.java:239-240) to `evaluated`, and the deleting visitor decides the kind of
  each reverse dep from the node's declared deps (`getAllDirectDepsForIncompleteNode`,
  InvalidatingNodeVisitor.java:328-385). That is right only with 2.2's order and for the edge of
  N-15. Add to state 5's tests: an interrupt with a restartable node queued, running and between
  runs, then the next evaluation (its deletion clean, the graph consistent).
- Order: the port stands on stage 0a's classes only. Make it 0b's first step, with its own run
  of the ported `EagerInvalidatorTest`, so that a regression there is told apart from the
  restartable path (the argument of N-9). N-11 does not reach it.
- Text that goes with it: `invalidation.rs:4-7`, `lib.rs:148`, PORTING.md :165-167 (root).
- Estimate: the visitors borrow the graph, receiver and state today and keep ordered sets
  (`invalidation.rs:75-78, :114-123, :347`); pool tasks cannot. 3 to 5 days is nearer than 2 to
  3. Not a factor of two.

**N-17 (P3; before stage 5). The three rows.** Each event is one only a restart or a future
causes in these builds: `GET_BATCH` with `Reason.PREFETCH` per key comes from `batchPrefetch`
over the previously requested deps (SkyFunctionEnvironment.java:234-240), which a node of a
clean build has only on a restart; `ADD_EXTERNAL_DEP` only from `dependOnFuture`. The stage and
the lines (RewindingTest.java:165, :234, :322) are right. Two engine parts are missing from the
rows:
- row 1: the test asserts the crash "Unexpected undone children", not the event
  (RewindingTestsHelper.java:464-467). The engine part is also
  `throwIfPreviouslyRequestedDepsUndone` with `BUILDING_PARENT_FOUND_UNDONE_CHILD`
  (SkyFunctionEnvironment.java:256-265) and `handleUndonePreviouslyRequestedDep`
  (AbstractParallelEvaluator.java:448-449); the engine test should mark a dep `REWIND` between
  two runs of its parent;
- row 3: the listener also counts `IS_READY` of `shared_2B` to five (RewindingTestsHelper.java
  :1322-1327, :1371-1379), so the number of runs per node must be Java's, not only the event.

**N-18 (P3; with its step). `getParallelEvaluationExecutor`.** It returns the evaluation's
executor itself (SkyFunctionEnvironment.java:1141-1143; ParallelEvaluatorContext.java:184-186),
and both tests assert the same instance (ParallelEvaluatorTest.java:4151, :4206). "On the
regular pool" (:332, :732) is only where `execute(Runnable)` of a `MultiExecutorQueueVisitor`
sends the task (GlobsFunction.java:183-189). It needs nothing of the restartable path; 0b is a
fine place. Owed: the wording, and one line in state 4 that a runnable a function hands to the
executor is the visitor's task and is not counted by the run's account (harmless while the
function waits for it, as both tests and `GlobsFunction` do).

**N-19 (P3; in revision 6). F12 and the roots.** Stage 7 is right: the root queues and root
tasks are blocking-engine pieces and go with them. Nothing in 0b depends on F12, but the plan
does not say how a restartable root starts. Java enqueues every root from the evaluating thread
(ParallelEvaluator.java:139-147). In 0b a root task that requests a restartable root is state 1
from a frame without a node: one root in flight per root task, the task parked for the root's
whole evaluation. Thread use only, given N-11's rule. Owed: one line in state 1 and a test with
more restartable roots than threads.

**N-20 (P3; in revision 6). Stale lines after stage 0a** (question 3):
- Section 1 (:40-66) describes `084c8c44`: `root_queue`, `BatchPool`, `Permits`, `BatchCompletion`
  are gone; every `evaluator.rs` line in sections 1, 3, 6 and 8 is of `084c8c44` (the header says
  so; 4.4 speaks of 57j).
- State 1: `some_parked_condition_met` is at :2460 on, not :2224-2240 (:557); "helpers as today"
  and `BatchCompletion` (:559-560) are now tasks on the key's pool and `Batch` / `BatchGuard`;
  "the `Permits` rule per pool" (:564) is `managed_block` (`fork_join_pool.rs:414`). The thread
  bound holds with that reading; the order does not (N-11).
- State 4: N-14. State 5: holds; the hand-off adds a case (N-12). States 2, 3, 6, 7: hold.
- State 8: `evaluator.rs:4737-4747` (:627) is now in `register_deferred_deps` at :5066 on.
- Section 11: the list and the pattern (:814-843) name four types that no longer exist and miss
  the blocking-only pieces stage 0a added, each marked "deleted in stage 7" in the code:
  `Batch`, `BatchGuard`, `CountedTask`, `RunPtr`, `Wake`, `wake_if_stuck`, `root_queues`,
  `managed_block`, `SpareThreadBudget`, `ensure_worker_for_queued_tasks`, `WorkerSlot`.
  Owed before stage 7; cheap now.

**P4.** "`InvalidatingNodeVisitor` on `AbstractQueueVisitor`" (:325): on
`ForkJoinQuiescingExecutor`. Section 4.4 stands between 4.1 and 4.2. 15.1's P2-2 row (N-10).

## 5. Owed, and the re-check

- Before 0b starts: N-13; N-12 items 1 and 2 (root's order may stand for the text).
- Before 0b's mixed-mode work (states 1, 4, 5, 8): N-11, N-12 item 3 and 4, N-15, N-19.
- With their steps in 0b: N-14, N-16, N-18. Before stage 5: N-17, N-12 item 5. Before stage 7:
  N-20's section 11.
- The STOP does not reach these parts of 0b, which stand on stage 0a's classes or on graphs
  where every function is restartable: the invalidation visitors, `getParallelEvaluationExecutor`,
  the compute state and its cache, partial reevaluation, the keep_going predicate. Whether to
  cut them first is root's call once N-13 is fixed.
- The re-check reads revision 6's state 1, state 8, the new hand-off state, the three inventory
  rows and `check`'s output. It needs the engine commit 0b is cut on.
