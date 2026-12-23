# Erratum 13: state 4's quiescence account (stage 0b-4)

Numbering: errata 10 and 11 are `skyframe-restart-r10.md` and `-r11.md`. Erratum 12 (P-1 to P-9)
is not written yet. It keeps the number 12 and will be `skyframe-restart-r12.md`.

Author: I3 (blaze_skyframe). Written 2026-12-23 00:3x MST, before any 0b-4 code. Revised
00:5x to correct section 1's product sentence (root's question 1).
Tree read: HEAD `5dc1d353` plus the working tree (0b-2 landed). Line numbers are
`crates/blaze_skyframe/src/evaluator.rs` unless a file is named.

Root's condition 1 (2026-12-23 00:23) asked for the deviation "data check instead of r9's always
kept activity account" to be written down input by input. I checked the data check against the
account and it is not sound (section 1). So 0b-4 drops it and follows r9 :1172-1184 and r10
:181-184: the account is kept in every evaluation, and the cycle release is decided from it.
Section 2 maps each input to its datum and lock. Section 3 explains why one lock is enough.
Section 4 lists what still differs from r9. Sections 5 and 6 cover conditions 2 to 4.

## 1. Why the data check is dropped

The data check (`quiescent_with_state1_parks` :2939-2951, polled by `wait_for_tasks`
:2919-2925) treats the evaluation as quiescent when:

- the number of entries in `state1_parks` equals the number of counted tasks;
- each entry waits for a node without an outcome;
- the task epoch did not change during the check.

This equality only works if every counted task has exactly one leaf thread and every leaf
thread belongs to a counted task. Neither is true:

- **D-1, a hang (no quiescence is seen).** A hand-off (`compute_in_pool` :4539, count :4557,
  join :4570). The claimer's task waits in `Parked::Join` while the handed key runs as a second
  counted task. That is one chain of threads but two counted tasks. If the handed key's frame
  parks in a cycle, the check sees n parks against n + 1 tasks. It never reports quiescence,
  so the evaluation hangs.
- **D-2, a hang.** A blocking batch (`eval_batch` :7340). The requester waits in
  `BatchGuard::join` (`Parked::Batch`, :2156) while counted slot tasks (:7445, :7470) evaluate
  its keys. Example: P requests the batch [B1, B2]. A slot task takes B1, and B1 parks on a
  restartable R. R requests B1 and defers (0b-1d). B2 ends, and P sits in the batch join. That
  is 1 park against 2 tasks (P's and B1's slot task), so it hangs. This needs more than one
  thread: at one thread P runs every slot itself.
- **D-3, a false quiescence.** A batch slot runnable held for the go-ahead (:7422-7438) is not
  a counted task (only `thread_started` counts it). If it hosts a park (a state-1 park, or an
  N-31 forced wait), parks can equal tasks while another task's thread still runs. Today that
  ends in the unported crash. With a release it would cut live frames short.
- **Only restartable mode reaches the data check.** (This corrects my first draft, which said
  product evaluations reach it.) `state1_parks` is filled only by a state-1 park (restartable
  deps) or by an N-31 forced wait. A forced wait needs an owner in `parked_frames`, and
  `parked_frames` holds only three kinds of thread: state-1 parks, forced waits, and N-29
  returns (:2405-2408). An N-29 return needs a push after the inline parent's place
  (`finish_inline_signals` :6834). The signal loop (:6787-6815) makes only two kinds of push:
  - `Enqueue`, only for a restartable parent;
  - `Resume`, only for a recorded ticket, and tickets are recorded only by state-1 parks and
    forced waits.

  So with no restartable function none of the three can start, `state1_parks` stays empty, and
  `evaluator.rs:2970` cannot be reached. D-1 to D-3 are bugs of the test-only restartable mode
  in 0b. Product meets them once stage 1 makes its first product function restartable.

The epoch only guarded against the counts changing during the check. The problem is that the
count measures the wrong thing, so the check and `state1_parks` go. `task_epoch` goes with them,
because nothing else reads it.

## 2. The account, input by input

All data below are read in one critical section of the activity lock (`Run::activity`, struct
`Activity` :393). The node, root-queue and gate states are read under their own locks, taken
inside it. Lock order: activity, then root queues (:3151), then a node or the gate (as
`release_gate_if_quiescent` :3203 does today).

### r9 :1173-1175

1. **Running threads**: `Activity.running`, raised by `task_started` :3042,
   `thread_started` :3080 and `unpark` :3188, and lowered by `thread_exited` :3088 and
   `park` :3116, each under the activity lock. It covers:
   - counted tasks once they start;
   - fresh threads (:4392);
   - stall-queue slot runnables once they run (:7435; they are not counted tasks, but they are
     running threads);
   - a thread waiting in `Environment::depend_on_future` (it does not park);
   - an N-29 park (see 9).
2. **Queued tasks per pool**: `Activity.queued`, raised in `count_task` :2982 before the push,
   and by the root task of `wake_if_stuck` :3166. It is lowered by `task_started` and
   `task_dropped`. One number covers all pools: quiescence needs only zero against non-zero.
   Queued resume tasks are not in it; see 6.
3. **Outstanding external futures** (NodeEntryVisitor.java:170): none exist in 0b.
   `depend_on_future` (environment.rs:580) waits on its own thread inside the run (lib.rs:173-176),
   so that thread counts as running (1). The restart form (0b-3) will count a future when it is
   registered, before the registering task's end is counted (P3-3). As r9 says, runnables
   handed to the evaluation's executor (N-18) are not counted.
4. **Roots not yet started**: `roots_left()` :3228, read under the root-queue lock inside the
   activity lock. Restartable roots are counted tasks (:2830), so they are in 2.
5. **Parked threads by token, with what each waits for**: `Activity.parked` (token to
   `Parked::{Gate, Node, Join, Batch, Outcomes}`). `some_parked_condition_met` :3239 reads each
   condition:
   - a node's state under that node's lock;
   - the gate's state under the gate's lock;
   - the Join count, which is lowered inside the same critical section as `running`
     (`thread_exited` :3093-3095);
   - a batch's dropped slots, which are recorded before the dropping task's `task_dropped`
     (field drop order of `Pending`, :2999).

### r10 :181-184

6. **A queued resume task**: the frame it resumes already has its condition met, or a thread
   is still running. A resume is pushed by the commit of the last dep the frame waits for, and
   every push comes before the publication (:4662, and the signal loop). Between push and
   publication the committer runs (1). After publication, the condition of `Parked::Outcomes`
   (every waited node has an outcome) or of `Parked::Node` (an outcome) holds until the frame
   unparks. So for the decision, a queued resume always shows up as a running thread or as a
   met condition. r10 counts it as a queued task of its pool instead; the decision is the same,
   and no extra count is kept. A park with an inert ticket ends by its outcome, so it is
   covered the same way.
7. **A stack on a lent slot**: running. The frame called `unpark` when its wait ended, before
   it runs on the lent slot.
8. **The lending taker**: counted as neither, as r10 says. It is a pool worker, not a thread
   of the evaluation, and the slot it lent is counted once, with the stack.
9. **N-29 and N-31 parks**:
   - N-29 (`return_to_inline_parent_by_resume` :4670) never parks in the account, so it stays
     running until it returns. r10 calls it "a parked thread whose condition is its resume".
     The two agree, because an N-29 park pushes its own resume before it parks, so that
     condition is met from the start.
   - N-31 is `Parked::Node` (:6972), whose condition is an outcome, `seen`, or no owner. Its
     resume is pushed by the owner's commit before the publication (6).

## 3. One lock, no epoch (P3-3)

Quiescence is decided in `release_if_quiescent` (today's `release_gate_if_quiescent`, extended).
It is called under the activity lock at every transition that lowers `running` or `queued` or
adds a park: `park`, `task_dropped` and `thread_exited`, the same calls as today.

The states it reads under nested locks change only in three ways:

- by a running thread: a commit, a rewind, a go-ahead, or a finished batch slot;
- by the parked thread itself, after its condition is met;
- under the activity lock (the Join count, the root task's count).

With `running == 0` seen under the lock, no thread is left that could change them, so the reads
cannot be stale and no epoch is needed. Two flags are set from outside: an interrupt (by the
evaluating thread) and an abort (by a crash or the first error without keep going). The release
is never made while either is set, and both already end the waits.

Counting order (P3-3): `count_task` raises `queued` under the activity lock before the push. The
thread that enqueues is running until its own exit is counted. So "no thread runs and the queues
are empty" cannot be seen between a signal and its enqueue.

## 4. What still differs from r9

- **K-1.** The account is kept in every evaluation (r9: "always kept"). `wake_if_stuck`'s
  extra root task and worker (N-14) still happen only with a stall gate, as today, because they
  exist for stalled roots. Cost: one activity-lock section at each task start and end, park and
  unpark, in evaluations without a stall gate.
- **K-2, open and pre-existing.** Step 1 releases the gate only when a thread is parked at it
  (`Parked::Gate`), as today. A batch slot runnable held in the visitor's stall queue
  (:7422-7438; `MultiExecutorQueueVisitor` `queued_pending_go_ahead`) is stalled work that r9
  counts, but no thread parks for it. If the go-ahead never comes, that is a hang today and
  stays one after 0b-4, because step 2 does not end a `Parked::Batch`. Stage 5 (the queued form
  of the stall) removes it. It is not in 0b-4; I record it here so it is not lost.
- **K-3.** Step 2 runs whatever the parks are (r9: "wakes every parked thread"). A quiescence
  without a state-1 park is a hang today. After 0b-4 it is released, reaches the detector, and
  ends in the cycle found or in the no-cycle crash of section 5: a crash, not a hang.
- **K-4.** A woken wait answers `DoneKind::InCycle`, not a new `DoneKind::Released` (r9).
  This is the wait graph's existing answer for a dep in a cycle (:6950-6958): the dep is
  registered under the node lock if it is not done (`push_cycle_rdep`), the frame reads it as
  missing, and the node ends undone (`awaiting_deps(InCycle)`). That handling already exists at
  :4970, :5442, :6482 and environment.rs:1242. A new kind would need those same four sites to
  do the same thing. If the reviewer wants r9's name, it is a rename at those sites.

- **K-5. After the release, work goes on (r9 differs).** r9 step 2: "while the flag is set,
  a blocking request of an undone dep registers it and computes nothing." That leaves a node
  that is registered and never evaluated. With keep going, Java's detector rejects such a node:
  it is not done and no child of it has a cycle (SimpleCycleDetector.java:155 calling :402-404,
  "had no cycle beneath it"). Java's function would have asked for that
  dep before it returned null, and the dep would have been evaluated. In 0b-4 the release
  therefore ends only the waits for the released nodes (`Run::released`: the nodes the parked
  threads waited for, without an outcome, at the quiescence). Every other request is evaluated
  as usual, and a later quiescence can release again. A root task that starts after the
  release is evaluated, not frozen. A wait answers `InCycle` only for a node that cannot get a
  done outcome any more.
- **K-6. The evaluating thread counts as a running thread** while it hands the roots on one
  task each (`enqueue_roots_one_task_each`). Restartable roots wait in no root queue, so
  without this the evaluation could look quiescent before its last root is registered.

## 5. A release without a cycle is loud (condition 2)

- **Today.** No release is made. The data check calls `report_state4_cycle` :2956, which is the
  unported crash at :2970.
- **Java.** Quiescence is exact, so a release without a cycle cannot happen. A root that is
  not done at quiescence goes to `SimpleCycleDetector.checkForCycles`
  (SimpleCycleDetector.java:60-80):
  - with keep going, a root with no error info fails
    `checkState(!keepGoing, "Missing error info with keep going ...")` (:66-69). The walk
    reaches the released root first, though: its node is not done and its deps are done
    without an error, so `getChildrenErrorsForCycle` (called at :155) fails its
    `checkState(foundCycle, "Key %s with entry %s had no cycle beneath it ...")` (:402-404)
    before :66 or :156-160 is reached. The test expects that message (corrects the first draft,
    and the held-back run of 01:04 showed it);
  - without keep going, it is skipped (`continue`, with the comment "wasn't finished when
    evaluation aborted", :63-64);
  - a root with error info needs a non-empty CycleInfo (:73-75);
  - :402-404 checks "had no cycle beneath it" for a node whose children are all done.

  After the detector, `ParallelEvaluator.java:569-573` checks "No result for keys", but only
  when the result is empty. So without keep going, and with another root done, Java would end
  quietly with a root missing.
- **0b-4.** `Run` gets `cycle_release: AtomicBool`. After the detector runs (evaluator.rs at
  `if !cycle_roots.is_empty()`, :7953), if the flag is set:
  `check_state!(some error of the result has a non-empty CycleInfo, "a quiescence release
  (restart plan state 4) found no cycle: roots {:?}, parked {:?}")`. A false quiescence then
  shows as a crash in both modes.
- **Test.** A `#[cfg(test)]` hook forces step 2 while a state-1 park waits for a dep that a
  gated function is still computing (a real dep, not a cycle). Expected results:
  - keep going: Java's :402-404 message (see above);
  - no keep going: the new message;
  - neither ends as a done evaluation.

## 6. Step order, the flag's scope, the wake (conditions 3 and 4)

- **Step order.** In `release_if_quiescent`, quiescent means: `running == 0`, `queued == 0`,
  no root left, no parked condition met, no abort, no interrupt. Then:
  1. If a thread is parked at the gate and the gate is closed, release the gate and stop
     (step 1).
  2. Otherwise, if any thread is parked, set `cycle_release` and wake (step 2).

  A released gate meets the gate park's condition, so step 2 cannot follow in the same
  quiescence; it can only come at the next one. Test (condition 3): stalled work and a cycle
  together. A test hook records the order: the gate is released first, and the cycle is found
  at the next quiescence.
- **Scope (condition 4).** The flag lives on `Run`, which exists for one `evaluate` call, not on
  the `Evaluator`. Test: a keep-going evaluation over a cycle, then the cycle is broken by a
  changed value, then a second evaluation on the same graph. It must return the value, and no
  frame may read a released wait.
- **Wake.** These waits check the flag in their stop condition:
  - `wait_for_state1_outcome` :3747 (it already has a stop closure; poll 20 ms);
  - the `Parked::Node` waits of `wait_for`, which get a stop form of `wait_for_outcome_noting`.

  The releasing thread also notifies each parked node's condition variable, so the wake does not
  wait for the poll. A woken wait answers as in K-4.
- **After the release.** Requests are evaluated as usual; only the waits for the released
  nodes end (K-5).
- **Step 3, the detector.** It runs when `wait_for_tasks` sees no counted task left, as today.
  That is after every frame has unwound, as r9 requires.
- **Blocking-only cycles (condition 7).** The wait graph (`find_cycle` :7043) still answers at
  the request, before any park, so step 2 never sees such a cycle. A test keeps that answer.

## 7. Tests and measurements of the step (root, 2026-12-23 00:31)

- **D-1 and D-2 tests.** Each ends with Java's cycle result: a cycle through a hand-off, and
  P→[B1, B2] with the restartable R at two or more threads. On today's tree both hang (no
  quiescence is seen), so each test has its own time limit and fails when the limit runs out.
- **The account is on the product path** (r9 :407-413). Before the landing, a staged binary of
  the held-back tree is checked against checkpoint 57r's binary on section 9's bounds:
  - analysis time on re2, brotli and workerd: median of 5, at most 5% slower;
  - peak RSS (`VmHWM`, 3 runs): at most 10% higher;
  - `reuse-check`: all scenarios.
- **Repeats.** The matrix 25 times. The engine's whole test binary 50 times, 25 of them under
  `taskset -c 0,1`.
- **Blaze-only message.** The no-cycle check's message (section 5) is Blaze-only text, for a
  state Java cannot reach, and is marked that way in the code.
