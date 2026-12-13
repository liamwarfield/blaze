# Restart plan, revision 8: re-check of the STOP of revision 7

Reviewer role: restart-plan reviewer (read-only). Date 2026-12-13, report written 14:52 MST
(`date`). Under review: `~/.cache/blaze/work/i3/review/skyframe-restart-r8.md`, sha256
`01a46320d831b019a7852359af5239104015162880c7132a5664f93fb2ebacfe` (checked, equal; 1782 lines;
288 lines of `diff` output against r7). Last report of this role: `2026-12-13-restart-plan-r7.md`
(STOP). Code: checkpoint 57k, `2c8eca08` (on `main` at 14:49; I read the working tree before it
landed and then compared: the three engine files are byte-equal at `2c8eca08`). Plan lines are of
the r8 file. Java paths are relative to `src/main/java/com/google/devtools/build/`.

**Verdict: STOP, bound to the plan's sha256 `01a46320…`.**

| Blocking finding | Blocks |
| --- | --- |
| N-28 (P1): a blocking frame past the inline depth (32) runs on a fresh thread that is not a worker of the pool. By step 1 its restartable child is an outside submission, step 2 has no deque to park, and step 4's return has no worker to end. At one thread the child runs after the next root where Java runs it next | the cut of 0b's mixed-mode part (state 1, steps 1, 2 and 4, for a frame on a held slot); with it the cut of stages 2 and 5a |

N-25 itself is answered for a frame on a worker's own thread: the resume task gives Java's order.
The STOP reaches the held-slot case only; section 8 says what may start. N-29 to N-33 are P2,
owed in the text of revision 9 because they concern the same step; none blocks alone.

## 1. Read and not read

Read: the brief; the r7 report; the whole diff of r7 to r8; r8 :773-1024, :1152-1159, section 19.
Java (lines checked against the text): ParallelEvaluatorContext.java :108-130;
ForkJoinQuiescingExecutor.java :79-87; AbstractParallelEvaluator.java :511-546;
NodeEntryVisitor.java :232-238; ParallelEvaluator.java :290, :425 (by grep).
Run: `scripts/restart-inventory check`.

Code at `2c8eca08`, sha256 of each file as read:

| File | sha256 | Read |
| --- | --- | --- |
| `crates/blaze_util/src/concurrent/fork_join_pool.rs` | `752dadccf33481a2df54807a5bc7674029d942235c0fb45ad22ac67953ce7010` | :360-804, :843-872 |
| `crates/blaze_skyframe/src/evaluator.rs` | `aba7a4b6ad4e4143afd647e40c4e493c3e62c2aeab348f53c05c2ce270388e05` | :2498-2520, :2760-2906, :2920-3010, :3170-3180, :5057-5217; :511-512, :2714 and the four call sites by line |
| `crates/blaze_skyframe/src/environment.rs` | `30c2ad9efe924051f430e8e7043ce8a17cd2e0649363e739c7976a9fd9bc15e8` | :730-735, :974-979 |

None of the three changed while I read. Not read: states 4, 5 and 9 (revision 8 did not change
them; where a claim of step 4 rests on them I say so); sections 3, 5, 7, 10 to 16 beyond the
diff; `signal_dep`'s readiness count for a frame in mid-function; `action_execution_permit.rs`
again (same hash as in r7); the JDK; the oracle's records. No case was built or run.

## 2. Question 1: N-25, the return (:819-872)

**The order at one thread, for a frame on a worker's own thread: Java's.** Case (b) at
parallelism 1: W1 pops `B`, pushes `c`, parks (forced); W2, started by `begin_block`
(fork_join_pool.rs:494-507), continues W1's deque and takes `c`; `c`'s commit runs the signal
loop (evaluator.rs:5062-5085, the port of ParallelEvaluatorContext.java:120-130) and pushes the
resume on W2's deque where Java's `enqueueEvaluation` forks the parent
(ForkJoinQuiescingExecutor.java:81-83); W2 pops it, lends its slot and waits; `B` continues and
its pushes go on W2's deque; at `B`'s end the slot returns and W2 takes those pushes, then
`s2`, `s1`. Order `c, B, s2, s1`. Parents the same commit made ready after the frame's node are
pushed above the resume and run first, as in Java. A second park of the frame puts its child on
the taker's deque and hands the slot back: Java's order again.

**No window.** A lent slot stays in the running count, so `slot_free` (:469-471) is false at
parallelism 1 from the taker's pop to the frame's end; between the commit and that pop only the
tasks above the resume run, which are the ones Java runs there.

**A wake from another pool or the evaluating thread:** right. A submission, taken after the
worker's own deque and the parked deques it continues, which together are Java's one deque. A
taker exists at the cap because the frame's block still counts in `forced_blocks` (:487). The
text "a resume needs no thread" (:1019-1020) should say that: it needs a taker (P4).

**The lending.**
- The bound: the taker counts as blocked and the frame as running, so workers stay at most
  parallelism plus blocked threads; a waiting taker is no extra thread.
- Every worker a waiting taker: no deadlock. Each waiting taker has one running frame, and a
  frame that blocks hands the slot back first.
- The taker's deque: the frame's pushes land on top while the taker waits; thieves take its
  oldest, as from Java's worker that runs the parent. Sound.
- Lent twice, or lent to a frame that is gone: not excluded by the text (N-30).
- Lost: a frame that ends by panic on a lent slot must return it on the unwind path
  (`work_loop` :694-703 and `run_worker` :599-607 lower `running` today); one line and one test
  owed (in N-30). The taker's wait must ignore the interrupt flag, as `end_block`'s does (P3).
- The wrong worker: the slot is a count, so only a stale resume can misplace it (N-30).

**N-28 (P1).**
- `compute_claimed_dep` moves a computation to a fresh thread at `max_inline_depth`
  (evaluator.rs:2998; the default is 32, :512; no product override found by grep). That thread
  holds the worker's slot (`WorkerSlot::hold`, fork_join_pool.rs:387-398) and is "not a worker
  of any pool"; "tasks it submits come from outside the pool" (:381-385). `execute` pushes on a
  deque only for `CURRENT_WORKER` (:850-858), which `run_worker` alone sets (:593). The worker
  under it waits in a join, not in a block (evaluator.rs:2960-2966).
- Step 1 (:797-801) then makes the child an outside submission, behind every earlier
  submission; revision 8 submits one task per root (:985-989), so with two roots the continuer
  takes the second root before the child. Java forks the child on top and pops it next.
- Step 2 (:802-804) records "the worker's deque": the fresh thread has none, and its worker's
  deque is not parked, so its tasks are stolen oldest first (revision 6's order in case (b)).
- Step 4 (:855-858) ends "the frame's thread" at its next look for a task: a fresh thread has
  no `work_loop`, and the task ends on another thread, which is where the lent slot must be
  given back.
- Reach: any blocking chain 32 deep over a restartable node, from stage 2 on. 0b's matrix has
  no such case.
- Expected in revision 9: the fresh thread stands for the worker whose slot it holds (its
  pushes go on that worker's deque, or the taker's while on a lent slot; its park records that
  worker's deque; the lent slot is given back when the task ends on the worker under it). Tests
  at one thread with a small `max_inline_depth`: case (b) and two roots, the blocking frame on
  a fresh thread, Java's order.
- To show it wrong: the line that makes a thread on a held slot push on its worker's deque.

**N-30 (P2; before the return's step lands). One wait, one end.** Step 4 does not say what a
resume task does when the wait has already ended another way. Reachable at one thread: `c`'s
commit pushes the resume, then a parent above it fails without `-k`; the abort wakes the frame
for `end_block`, and the resume is still queued. As written the taker lends to a frame that no
longer waits for it. Java drops that enqueue once evaluations are prevented
(NodeEntryVisitor.java:232-238). Owed: each resume is bound to one wait; whichever end comes
first wins under the pool's lock and the other does nothing; a commit after an abort pushes no
resume; the unwind path of a frame on a lent slot. Tests: a stale resume, a panic on a lent
slot.

**N-31 (P2; before the return's step lands).** Today's wait for a key another thread owns
(`wait_for`, evaluator.rs:5155-5217): its requester is a reverse dep too (:2809-2811), and in
the mixed mode the owner can be a parked frame, so the case exists at one thread (a blocking
`Z` run by the continuer asks for `B` while `B` waits for `c`). Java pushes `Z` at `B`'s
commit. The text does not say whether that wait returns by a resume task or by `end_block`; by
`end_block` it is N-25 again on that path. I1 (:5196-5201) does not hold there either; the
worker comes only through `forced_blocks > 0` (:487), which the text should name. Test: that
graph with a task under it, `Z`'s continuation before that task.

**N-32 (P2; before the return's step lands).** "It is a worker beyond the limit and ends"
(:855-857) is true at parallelism 1 only. At parallelism 2, when an idle worker became the
continuer instead of a new one, the limit after the return equals the live workers, and the
frame's thread goes on as a worker whose own deque is another worker's parked deque. Owed: what
that thread does. No fixed order is at stake; no task may be lost. Test at two threads.

**The five returns by `end_block` (:859-864).**

| End | "No one-thread order of Java" |
| --- | --- |
| Abort | Holds against tasks: Java signals without enqueuing (AbstractParallelEvaluator.java:539-542) and runs no new evaluation (NodeEntryVisitor.java:232-238). Rests on state 5 (not read again). The stale resume is N-30 |
| Interrupt | Holds on the same ground |
| Bubbled error | Holds, but the reason is inexact: Java does run one parent again, in bubbling, on the evaluating thread after the pool has stopped (ParallelEvaluator.java:290, :425). The text should say so (P3) |
| Quiescence release | Holds: the queues are empty by definition, so no task can come between |
| A dropped resume | Holds: only a worker that dies drops it (:771-776), and that ends in the crash handler |

Several frames returning at once take the one slot in the condition variable's order; states 4
and 5 own what such a frame may still emit (not read again).

## 3. Question 2: N-26

Closed for the parked frame. **Not closed for its inline parents (N-29, P2).** A blocking `A`
computes blocking `B` inline; `B` parks on `c`; while it waits a restartable `R'` registers
with `B`. `B`'s commit, on the resumed frame's own stack, enqueues `R'` and returns into `A`,
which runs on. Java pushes `A`, then `R'`, and pops `R'` first: `B, R', A` against Blaze's
`B, A, R'`, at one thread and not by timing. A graph that gives it: `P` asks for
`[u1, u2, A, R']`; `R'` asks for `u2`, then `B`; `c` asks for `u1`. It is the visibility of
N-26 (two parents' events; which error ends a build without `-k`). Owed before 0b's matrix is
cut: the text names it, and the matrix has its test with Java's order (ignored with this reason
if left open). Closed, or shown out of reach for the functions that stage flips, before stage
2's gate. Section 9's new line (:1200-1202) should cover it.

## 4. Question 3: N-27 (:1009-1024)

The parks are rightly forced, and the cited lines are right (`add_worker` :539-547; `max_threads`
:511; the stuck rule :2502-2518; the forced block at :2714). The test at the cap is the right one.

**N-33 (P2; before stage 2's gate): the bound is not a bound.** Parked frames are not limited
by any constant: every blocking node in flight over an undone restartable node holds a thread,
plus one per 32 inline frames, each with a 256 MiB stack reservation (:510), past the cap of
512 that bounds today's engine. With many roots or siblings over one slow restartable node (a
package, a repository fetch), each worker that takes one parks and is replaced. Java: the pool
sizes. No rule avoids it while a blocking frame holds a thread; forcing is needed. Owed: the
peak thread count measured on each corpus project at the gate of each stage from 2 on, and what
happens when a thread cannot start (`add_worker` panics with the state's lock held, :562-572).

## 5. Question 4: P3 and P4 of r7

| Item | State |
| --- | --- |
| One submission per root in root order | Answered (:985-992), with its test |
| State 8's park runs both informees; the test names each kind of park | Answered (:927-931, :997-1000) |
| A continuer that dies | Answered (:814-817), with its test |
| The hand-on's fallback | Answered (:865-872) |
| The matrix additions | Answered (:957-978). Missing for the new findings: N-28 to N-32's tests |
| 0b's estimate | Answered: 18-27 plus 3-4 is 21-31; 92-134 plus 3-4 is 95-138 (checked). N-28 and N-30 add to the pool's part; not sized |
| P4: the pool's lines; N1's repair | Answered; every line I checked is right at `2c8eca08` |

## 6. Question 5

`scripts/restart-inventory check ~/.cache/blaze/work/i3/review/skyframe-restart-r8.md`, working
tree on `ff6d5ef7`, 14:40 MST, exit 0:

```
# 98 registrations, 0 names not in /home/liamwarfield/.cache/blaze/work/i3/review/skyframe-restart-r8.md, 92 files with lookup sites, 0 failures
```

## 7. Question 6 and smaller findings

Nothing else of P1 weight in what revision 8 changed.

- P3: the signal loop ignores `signal_dep`'s result today (:5077), and the outcome is published
  after the loop (:5059-5060). The text should say which count decides a batch's last child
  (`signal_dep` or the `Batch`), and that a frame resumed by a thief before the publish waits
  for it.
- P3: the bubbled error's reason; the taker's wait and interrupts (section 2).
- P4: "a resume needs no thread" (section 2).

## 8. What may start

- Now, on `2c8eca08`: everything r7 allowed; the resume task, the lent slot, the forced park and
  their pool tests for a frame on a worker's own thread; the matrix with the cases of N-28 to
  N-32 written before the code. Stages 2 and 5a may be planned.
- Not before revision 9 passes: the cut of 0b's mixed-mode part; any expected order of a
  mixed-mode test changed to what the code gives.

The re-check reads revision 9's text for a frame on a held slot, the rule of N-30, the return
of today's wait, the frame's thread at two threads, N-29's and N-33's text.
