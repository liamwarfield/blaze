# Restart plan, revision 7: re-check of the STOP of revision 6

Reviewer role: restart-plan reviewer (read-only). Date 2026-12-13, report written 14:23 MST
(`date`). Under review: `~/.cache/blaze/work/i3/review/skyframe-restart-r7.md`, sha256
`0d7635d25bf46ca937bf9fb51c766571eada08b241c31af88c99b27cd265c207` (checked, equal; 1640 lines;
466 lines of `diff` output against r6). Last report of this role: `2026-12-13-restart-plan-r6.md`
(STOP). Plan lines are of the r7 file. Java paths are relative to
`src/main/java/com/google/devtools/build/`.

**Verdict: STOP, bound to the plan's sha256 `0d7635d2…`.**

| Blocking finding | Blocks |
| --- | --- |
| N-25 (P1): step 4 of the wait rule does not give the order it states. Between the commit that ends a parked frame's wait and that frame's `end_block`, the committing worker takes its next task; at one thread the frame resumes one task late, by timing | the return of a same-pool park (state 1 step 4, with it the one-thread order of states 1 and 8 and the matrix cases that hold a blocked frame's continuation); cutting 0b's mixed-mode part; cutting stages 2 and 5a |

N-21 itself is answered: no task runs on a blocked frame's stack. The STOP reaches the return
only; section 8 says what may start now.

## 1. Read and not read

Read: the brief; the r6 report; the whole diff of r6 to r7; r7 :120-247, :755-1027, :590-616,
:1400-1419, the appendix rows of the three execution keys and of the 5a files. Java (lines
checked against the text): AbstractParallelEvaluator.java :755-782; ForkJoinQuiescingExecutor.java
:60-88; NamedForkJoinPool.java :28-45; ParallelEvaluatorContext.java :95-130;
ParallelEvaluator.java :125-150; NodeEntryVisitor.java :195-262; ActionExecutionFunction.java
:334-370; SkyframeActionExecutor.java :686-702; ConfiguredTargetFunction.java :400-412 and the
uses of the semaphore; StateInformingSkyFunctionEnvironment.java :36-48; the implementers of
`CPUHeavySkyKey` (by grep). Run: `scripts/restart-inventory help` and `check`.

Working tree (HEAD `0f520b3c`), with the sha256 of each file as read:

| File | sha256 | Read |
| --- | --- | --- |
| `crates/blaze_util/src/concurrent/fork_join_pool.rs` | `752dadccf33481a2df54807a5bc7674029d942235c0fb45ad22ac67953ce7010` | :1-130, :380-800 |
| `crates/blaze_skyframe/src/evaluator.rs` | `5abc1aa24d65baab…` at 14:15, `aba7a4b6ad4e4143afd647e40c4e493c3e62c2aeab348f53c05c2ce270388e05` at 14:22 (it changed while I read; the lines I cite were found again at the second hash) | :120-200, :2490-2530, :2668-2727, :5145-5235; `managed_block` by grep |
| `crates/blaze_skyframe/src/environment.rs` | `30c2ad9efe924051f430e8e7043ce8a17cd2e0649363e739c7976a9fd9bc15e8` | :685-750, :925-983 |
| `crates/blaze_sky_exec/src/action_execution_permit.rs` | `8965a528269c81b75778137e3a94129b139a976b7386f252908c444ccd5dda2e` | :1-150 |
| `crates/blaze_sky_exec/src/action_execution_function.rs` | `9120e3dc12e5dd7adaf2911e1eac959a6dcfd01a6ed35e86739991d65aeea892` | the permit's uses, by grep |

Not read: `skyframe_action_executor.rs` and `action_execution_permit_test.rs` (the engine
reviewer's); the stuck rule beyond evaluator.rs:2502-2518; sections 3, 5, 7, 10, 12 to 16 beyond
the diff; the JDK (revision 7 cites no new JDK line); the oracle's records; `LegacyIncludeScanner`
and the include-scanning pools in Java. No product build was made to show N-26.

## 2. Question 1: N-21 and the wait rule (:772-863)

**The false cycle is gone.** Walk of the r6 example at two workers: W1 runs `b`, pushes `c`,
parks. W3, started for the slot W1 gave back (`begin_block`, fork_join_pool.rs:494-507), has an
empty deque, so it continues W1's deque: `c`, then `s` on its own deque. W2 runs `R'` and
registers with `s`. `s` ends on W3; `c` and `R'` go on W3's deque; `R'`, then `z`, run on W3.
`z` asks for `b`: `b`'s thread W1 waits for `c`, which has no owner between runs, so the walk of
`wait_for` (evaluator.rs:5155-5217) does not return to W3. `z` parks; the next worker takes `c`
from W3's deque; `c` commits, `b` resumes and commits, `z` continues. The product shape (a
repository function waiting for `BZL_LOAD`): a configured target made ready by a signal runs on
the continuer, never on the parked thread; its wait for the repository key is a wait for a parked
thread, not a cycle. The premise (:805-812) holds because a restartable node is never computed
inline and a parked thread takes no task.

**Java's order at one thread: up to the return, yes; at the return, no (N-25).** The cited lines
are right: the loop :762-771, nothing after it :779-780, the fork :80-87, `asyncMode` false
:34-40, the re-enqueue :120-127. The continuer's order (`cn`, its subtree on the continuer's own
deque, ..., `c1`, then the tasks under the batch newest first) is Java's.

**N-25 (P1).** Plan :798-799 and :817-818: "it takes a slot before any worker starts a new task
(`end_block`)" and "the requester resumes when the last child has an outcome, before any other
task starts".
- `end_block` (fork_join_pool.rs:511-535) gives a returning thread precedence only from the
  moment that thread has raised `returning` itself (:513). The commit only notifies the waiter
  (`wait_for_outcome_noting`, evaluator.rs:5202-5211). The plan's list of the pool's change
  (:856-859) has nothing for this.
- At parallelism 1: W2 commits `c` and notifies W1. W2's task ends (:696-702); at its next look
  `returning` is still 0, so `worker_limit` (:463-465) is 2 and `slot_free` (:469-471) is true;
  W2 takes its next task (:629-633): a parent the commit made ready, or the newest task under
  the batch. W1 then waits in `end_block` until that task ends. The committing worker has a few
  locks to pass, the woken thread a wake-up: the late resume is the usual case.
- Java: the last child's signal pushes the parent on top and it runs next. In case (b) Java's
  order is `c`, `B`, `s2`, `s1`; revision 7 as written gives `c`, `s2`, `B`, `s1`, or Java's, by
  timing. With the action-order graph in the mix "parents blocking, shared child restartable"
  another parent takes the child's value and completes before the woken one. This is N-11's
  class (the order at one thread), and now it is not fixed.
- Expected in revision 8: the thread whose commit ends a parked frame's wait reserves that
  frame's return under the pool's lock before its own task ends; or the resume is enqueued
  where Java enqueues the parent (on the committing worker's deque in the order of the reverse
  deps; as a submission when the commit is on another pool's thread), which would also close
  N-26 and the cross-pool line of section 7. Tests: a pool test with the woken thread held by a
  hook; in the matrix, cases that record the frame's continuation against the next task.
- To show it wrong: the line that holds the committing worker's next take until the woken
  thread has reached `end_block`.

**Deadlock and starvation, by reading.**
- Every worker parked, no continuer: each park raises the limit by one and `begin_block`
  signals when tasks are queued; the worker started has an empty deque and becomes the
  continuer. The gap is the thread cap: N-27.
- Nested parks: an inner `managed_block` only runs `f` (:428-430), and a parked thread takes no
  task. Sound.
- A continuer that parks, a deque handed on twice: the deques form one stack (the first parked
  below, the continuer's own on top), which is the one deque of Java's worker. I walked both
  orders of return; every task stays on a deque that a worker takes from. Sound; tests owed (P3).
- Abort or interrupt during a hand-on: tasks stay queued and run as Java's do after an abort
  (state 5); woken threads drain their own deques. A worker that dies cancels its own deque only
  (:771-776); the plan does not say that a parked deque it continued is not cancelled (P3).
- A task dropped: none found. The hand-on needs its fallback stated: with no continued deque
  and no returning requester the tasks go to the submissions as today (:783) (P3).

**N-27 (P2; before the step that lands state 1's park).** Today's wait rests on invariant I1
(evaluator.rs:5196-5201): the awaited node is computed by a running thread, so
`managed_block(false, ..)` needs no new thread. State 1's wait is for a queued task. Under the
cap (`max_threads` 512, evaluator.rs:511; `add_worker`, fork_join_pool.rs:539-547) a block that
is not forced gets no worker; the child then waits for the stuck rule (evaluator.rs:2502-2518),
which needs the account that 0b makes always kept. The bound (:900-903) says only "a
replacement worker starts". Owed: whether the park is forced, the rule that gives the thread at
the cap, and a test (the cap at the pool's size, a blocking chain over restartable deps).

**N-26 (P2), the residual the plan names (:820-826).** The claim is right once N-25 is closed.
- Is it an order a user can see at one thread? Yes: the order of the two parents' events, and
  which error ends a build without `-k`, at `--loading_phase_threads=1` and `--jobs=1`.
- Where: not in 0b (no product function changes mode). From stage 2 on, wherever a blocking
  function and a restartable one wait for the same restartable node and the restartable one
  registered later. I did not build a product case.
- By when: closed, or shown out of reach for the functions that stage flips, before stage 2's
  gate; the same at each later gate; the ignored test runs un-ignored at stage 7 at the latest.
  Owed before stage 2 starts: section 9 says a one-thread difference traced to it is a finding
  of that stage and is not adjusted.

**The three smaller points.**
- (b) steal order: answered (:827-834); the continuer takes the newest, a thief the oldest.
- (c) the mark: answered; there is none.
- (d) resources: "nothing runs between the request and the park" is true of the code. The
  pre-fetch informee runs before the wait (environment.rs:959-961, :703-706); the permit uses
  the same hook (`install_fetch_informees`, action_execution_permit.rs:70-79;
  action_execution_function.rs:556-557), and the shared action's wait gives it back directly.
  One line owed (P3): a deferring lookup runs no informee today (environment.rs:934-957), and
  state 8 parks there; :891-895's test "at each kind of park" must name that park.

## 3. Question 2

| Item | State |
| --- | --- |
| N-22 | Answered: header, the 0b row (:328), 4.4 (:377-379), 4.2 (:578-580), risk 7 agree; N2 is carried by the engine reviewer to 5a's gate |
| N-24 | Answered. Scope right: `ActionExecutionState` and the shared futures, input-discovery restarts with include scanning's request, rewinding, the meter's place (:536-557); the files (:559-566); appendix A :1501-1504 and B rows; section 7's row (:1052); 10.2 to 10.4; 4.4's three rows. Estimate re-read with its reason; the table sums to 92-134 (checked). I did not size stage 5's remainder at 3-5 |
| P3 state 9 for blocking keys | Answered (:1016-1021) |
| P3 the re-enqueue cite | Answered (:464-465) |
| P3 the 5a hypothesis | Answered (:515-524); the gate is for one top-level target |
| P4 `BatchCompletion`; "stage 6 for `FILE`"; :759-770 | Answered |

## 4. Question 3: roots (:883-890)

Right against the Java for restartable roots: ParallelEvaluator.java:139-147 enqueues each root
from the evaluating thread, an outside submission, first in, first out. Nothing parks. Owed
(P3): the place of today's root tasks among those submissions when one evaluation has blocking
and restartable roots (Java: one order for all).

## 5. Question 4: the matrix additions (:864-882)

- The example at two threads: it sees N-21 in revision 6's form (the forced registration leads
  to `InCycle`). Owed (P3): a direct assertion that no node outside `b`'s subtree runs on `b`'s
  thread while `b` waits.
- Case (b): it sees the oldest-first steal. It does not record `B`'s continuation, so it does
  not see N-25.
- Pool tests: they cover the take order, the hand-on and nested parks. Missing: the return
  (N-25), both orders of return of a continuer that parked, a continuer that dies, the cap (N-27).

## 6. Question 5

`scripts/restart-inventory check ~/.cache/blaze/work/i3/review/skyframe-restart-r7.md`, working
tree on `0f520b3c`, 14:17 MST, exit 0:

```
# 98 registrations, 0 names not in /home/liamwarfield/.cache/blaze/work/i3/review/skyframe-restart-r7.md, 92 files with lookup sites, 0 failures
```

## 7. Question 6 and smaller findings

Nothing else of P1 weight in what revision 7 changed.

- P3: a wake from another pool. When the last child commits on another pool's thread, Java's
  re-enqueue is an outside submission (ForkJoinQuiescingExecutor.java:84-86), taken after the
  worker's own deque is empty; step 4 resumes the frame at once. Reachable between stages 2 and
  3 (a blocking configured target on the CPU-heavy pool, ActionLookupKey.java:33, over a
  restartable `PACKAGE`). Two pools run at once in Java too, so no fixed order breaks; the text
  should state it.
- P3: 0b's 18-27 days were not read again with the pool's change and its tests.
- P4: the `fork_join_pool.rs` lines of state 1 are of the tree before the class A step; today
  `begin_block` :494-507, `end_block` :511-535, `work_loop` :624-628, `take` :733-756,
  `worker_exit` :777-784. "N1's repair (not in the tree yet)" (:850) is out of date.

## 8. What may start

- Now, on the commit of N-22 and with root's grant for `fork_join_pool.rs`: the flag, the stack
  of parked deques, the take order, the hand-on at a worker's end and their pool tests; state
  1's enqueue and park (steps 1 to 3); state 8's rule; the roots; the matrix written before the
  code, with the cases of N-25. Stages 2 and 5a may be planned.
- Not before revision 8 passes: the return (step 4) taken as done; any expected order of a
  mixed-mode test changed to what the code gives; the cut of 0b's mixed-mode part.

The re-check reads revision 8's step 4, the pool's change list, the tests of the return, N-26's
and N-27's text.
