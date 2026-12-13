# Restart plan, revision 6: re-check of the STOP of revision 5

Reviewer role: restart-plan reviewer (read-only). Date 2026-12-13, report written 13:56 MST
(`date`). Under review: `~/.cache/blaze/work/i3/review/skyframe-restart-r6.md`, sha256
`e31b881287707928084de4d4f7c869a2f2f1ef5f25fd72cb21b36238d9164ea0` (checked, equal). Code:
`f16ce89e`, plus two working-tree files: `crates/blaze_skyframe/src/evaluator.rs` (sha256
`5abc1aa24d65baab…`, checked) and `crates/blaze_skyframe/src/tests/executor_wiring_test.rs`
(sha256 `3acf435f82c3e93a…`). Last report of this role: `2026-12-13-restart-plan-r5.md` (STOP).
Plan lines are of the r6 file. Java paths are relative to `src/main/java/com/google/devtools/build/`.

**Verdict: STOP, bound to the plan's sha256 `e31b8812…`, to `f16ce89e` and to the two
working-tree files above.**

| Blocking finding | Blocks |
| --- | --- |
| N-21 (P1): state 1's new order rule makes a blocked frame's thread run tasks that are not below its own node; a blocking task run there that asks for a key the same thread is computing gets a false cycle (or hangs) | 0b's mixed-mode work on states 1 and 8 and their matrix; through it stages 2 and 5a |

The STOP does not reach the rest of 0b (section 6 below). N-11's order question is answered for
the order; N-13 is answered (`check` passes). N-22 (P2) is owed before 0b is cut.

## 1. Read and not read

Read: the brief; the r5 report; the diff of r5 to r6 by section; r6 :1-240, :308-580, :712-972,
:1054-1160, :1178-1196, :1235-1262 and the appendix rows of the execution keys;
`engine-diff-57i-recheck1.md` (verdict, N1's head, N2 in full). Java:
AbstractParallelEvaluator.java :186-200, :736-780; NodeEntryVisitor.java :200-262;
ForkJoinQuiescingExecutor.java :60-88; ParallelEvaluatorContext.java :120-127 (by grep); the
classes that implement `ExecutionPhaseSkyKey` and `CPUHeavySkyKey` (by grep). The oracle's
`order.clean.deps.txt` (the nodes of the probe graph) and both probe outputs. Rust at
`f16ce89e`: `evaluator.rs` :300-332 (`WaitGraph`), :4925-4962 (`wait_for`). Working tree:
`evaluator.rs` :1760-1813, :2975-3125, :4150-4200, :5570-5650; the names of the four tests.
Run: `scripts/restart-inventory check <r6>` and `help`.

Not read: sections 3, 5, 7, 8, 10, 12, 14 to 16, appendix B beyond grep hits; the oracle's
profile (I used the dep dump instead); `BuildDriverFunction`, `CompletionFunction`,
`ActionExecutionFunction`, `ActionConcurrencyMeter` in Java; the JDK; the bodies of the four
tests; `fork_join_pool.rs` (r5's reading of `take` stands); the repair of N1 (not in the tree).
The 55-lane figure of 2.1 is not checked.

## 2. Question 1: N-11

**The order is answered; the rule that gives it is not safe (N-21).**

- Java lines: the registration loop (`enqueueChild` for `c1..cn` in order) is
  AbstractParallelEvaluator.java:762-771; the plan cites :759-770 (P4). The fork is
  ForkJoinQuiescingExecutor.java:80-87, as cited.
- Own pool: pushing `c1..cn` and running the own deque newest first gives `cn..c1`, and a child's
  subtree and its re-enqueue stay on top, as in Java. Outside submission: first in, first out;
  the working tree's batch code does that for the handed-off keys (:5577-5646).
- Tests and probes: state 1's matrix (:741-745) and section 9 (:952-957) now see a turned order.
  They are one-thread cases; none sees N-21.

**N-21 (P1; blocks states 1 and 8).** Plan :731-740: "the requester runs the tasks of its own
deque, newest first, down to the deque's depth at the request", and "a task the requester runs
that itself blocks is the same state one frame deeper". My example rule in the r5 report was the
same; it was wrong on this point.

- A worker's deque receives every task that worker submits. By 2.2 (:200-202) that includes a
  restartable parent made ready by a signal, whoever that parent is. So the requester's loop runs
  nodes that are not below the requester's node, and the blocking children they enqueue.
- The blocking engine's wait graph assumes a thread only computes keys below its own frames: a
  wait for a key on the waiting thread's own stack closes a cycle and is answered
  `DoneKind::InCycle` (`evaluator.rs:319-332`, `wait_for` :4929-4956 at `f16ce89e`). The plan
  keeps the wait graph until stage 7 (:800).
- Example, acyclic, two workers of one pool. `P → [R', y]`; `R'` (restartable) asks for `s`, and
  in its next run for `z`; `z` (blocking) `→ b`; `y` (restartable) `→ b`; `b` (blocking) `→ c`
  (restartable) `→ s` (restartable).
  1. W1 runs `P`, pops `y`, then `b`. `b` asks for `c`: state 1. W1 runs `c`, then starts `s`.
  2. W2 steals `R'` (the oldest). `R'` asks for `s`, reads missing, registers with `s`.
  3. W1 ends `s`. The signal pushes `c` and `R'` on W1's deque. W1 pops `R'`; it asks for `z`
     and returns; `z` is pushed on W1's deque. W1 pops `z` and runs it on `b`'s frame.
  4. `z` asks for `b`. `b` is on W1's own stack: `InCycle`. Java has no cycle here: `z` returns
     null and `b`'s signal runs it again.
  Step 2 is the only race, and it is the common one (a shared dep requested while it runs).
- Where it is reachable in the product: from stage 2 on, wherever a blocking function waits for
  a restartable one that shares deps with the rest of the build. A repository function (stage 4)
  waiting for `BZL_LOAD` (stage 2) is such a frame; a configured target that becomes ready in its
  loop and needs a package of the same repository closes it. Not in 0b's product (no function
  changes mode), and by reading not in 5a's shapes (the only requester of a completion key is
  `BUILD_DRIVER`).
- The same rewrite must settle three smaller points:
  - (b) tasks under the mark. When the requester does park (its child waits for another pool or
    for a task queued under the mark), the replacement worker steals the oldest of them, Java's
    worker pops the newest. Two older siblings under a blocking task are enough.
  - (c) "depth at the request" is not a stable mark: a thief takes from the other end, so the
    depth under the mark shrinks and the loop stops one task early (in the example, `c` is left).
  - (d) resources. :751-757 gives the CPU semaphore and the meter's permit back "at each kind of
    park". Under this rule the requester runs other nodes' functions before it parks, holding both.
- Expected in revision 7: a rule with Java's order at one thread under which no task runs on a
  blocked frame's stack unless it is below that frame's node (for example: the requester parks,
  and the worker started in its place continues the parked worker's deque from its newest end);
  the matrix gets the example above at two threads with the schedule forced (expected: Java's
  values, no cycle error) and case (b).
- To show it wrong: the line that keeps a signalled parent off the requester's deque, or keeps
  the loop from running a blocking function's task.

## 3. Question 2: N-13

`scripts/restart-inventory check ~/.cache/blaze/work/i3/review/skyframe-restart-r6.md`, working
tree on `af27caa6`, 13:44 MST, exit 0:

```
# 98 registrations, 0 names not in …/skyframe-restart-r6.md, 92 files with lookup sites, 0 failures
```

**Answered.**

## 4. Question 3: N-12

| Item | State |
| --- | --- |
| 1, the engine 0b is cut on | **Not right: N-22** |
| 2, routing as landed | Answered. 4.4 (:443-467) matches `foreign_pool` (:3019-3035) and the batch code; the orders it quotes match both probe files (oracle `g1..g4`, fails at `g2`; before fix5 8 and 2 of 10; with fix5 `g4..g1`, fails at `g4`, 10 of 10) |
| 3, state 9 | Answered and true to the code: the owner is set when the task starts (`compute_claimed` :3101-3108); the requester's wait is in the wait graph (:3059-3066); `count_task` before `submit_counted` (:3075); `Dropped` falls to the inline path (:2987-2996, :3097); the claim is taken before the hand-off (`take_unstarted_claim` :4158, :4191); `managed_block` (:3089); the four tests exist. Owed (P3): one sentence that state 9 is for blocking keys only, so from 5a on the three flipped keys go by state 1 |
| 4, resources at a wait | In the text with a test (:751-757); its timing depends on N-21 (d) |
| 5, profile lanes | Answered (2.1 :146-153, section 9 :958-960) |

**N-22 (P2; owed before 0b is cut; root's ruling stands for the text until revision 7).** The
header (:5-9), the 0b row (:315), 4.2 (:538) and risk 7 say 0b is cut on the engine "with N1 and
N2 repaired and re-checked". 4.4 (:463-465), 4.5 (:477-479) and section 9 (:955-957) say N2's
order closes only at 5a, which follows 0b. As written 0b can never be cut.

- Is the cut sound with N2's order open? Yes, by reading: 0b changes no product function's mode,
  so it cannot move that order; the order comes from restarts (the oracle's dep groups, section 5
  below), so nothing short of 5a repairs it; section 9 reports the probe per stage.
- What must be in a re-checked commit first: fix5 (it is uncommitted) and N1's repair with its
  test, re-checked by the engine reviewer, whose report must itself carry N2's order part as open
  with its end at 5a's gate. The plan cannot close or carry an engine finding by its own text;
  by AGENTS.md that is the engine reviewer's verdict.
- Expected: the four places say that, and name the commit.

## 5. Question 5: stage 5a

- **Which functions restart.** The oracle's dump agrees with the list: `ACTION_EXECUTION(gN)` has
  the groups `[CONFIGURED_TARGET]`, `[ARTIFACT(genrule-setup.sh)]`; `ACTION_EXECUTION(top)` has
  `[ARTIFACT(setup), ARTIFACT_NESTED_SET[4]]`; the nested set has `[g1..g4]`;
  `TARGET_COMPLETION(top)` has `ACTION_EXECUTION(top)` alone in its group; `FILE` has two groups.
- **The order, by reading.** The nested set enqueues `g1..g4` from the execution worker; they
  run `g4..g1`, and each registers with `ARTIFACT(setup)`, which cannot run again before the one
  worker's own deque is empty. `FILE` ends on the regular pool; the artifact's signal enqueues
  `g4..g1`; they pop `g1..g4`. That is the oracle's order.
- **Does it depend on a function left blocking?** For this graph, no. Above: `TARGET_COMPLETION`
  and `BUILD_DRIVER` each ask for one key on the path, so neither orders siblings. Below: `FILE`
  only supplies the signal from another pool. **P3**: the "hypothesis" of :497-500 can be stated
  as this reading; the probe still judges. The gate closes N2 for one top-level target; with
  several, the order is set by `BUILD_DRIVER` on the regular pool (timing; risk 4's rule).
- **What a restartable function over a blocking key needs.** State 3 on the dep's own pool (not
  inline, not the hand-off), and 2.2's rule that a blocking node's commit enqueues a restartable
  parent. Both are in the text. The order also needs the execution worker to finish its own
  deque before the artifact runs again: true under any rule that answers N-21 with Java's order.
- **N-24 (P2; before 5a starts). What goes with the function.** The stage 5 row (:321) keeps
  "`ActionExecutionState` and the shared action futures, input-discovery restarts and rewinding"
  in stage 5, and :511-513 reads the same way; 4.5 :502-505 and :515-522 need them in 5a. A
  restartable `ACTION_EXECUTION` cannot leave them behind: no blocking request is allowed inside
  it (2.2, state 1's bound), so its input discovery (every C++ compile of re2 and brotli), its
  shared-action wait, its rewinding and the meter's place move with it. Owed: the two rows say
  so; the file list gets `blaze_sky_top/src/execution_seam.rs` (`ArtifactKey`) and
  `cpp_include_scanning_context_impl.rs` (:330); appendix A and B rows of the three keys say 5a;
  section 7 gets a back-out row; 10.2 and 10.4 get 5a; the three rows of 4.4 say "5a" where the
  gate (:532-533) runs them; the estimate is read again with that scope.
- **The meter (N1).** Right stage: reachable from 5a on, as :516-518 says. The meter is Java's
  (`lib/actions/ActionConcurrencyMeter.java`, acquired at ActionExecutionFunction.java:340 by the
  engine re-check), so section 11 deletes only the give-back, as written.
- **Placement and end.** After 0b, beside stages 2 and 3: right; it needs all of 0b and nothing
  of stages 1 to 3 (I did not check that the three functions use no `Driver`). The end is a test
  (:532-533: the probe equal, 10 of 10, both variants). Right.

## 6. Questions 4 and 6

| Finding | State |
| --- | --- |
| N-14 | Answered (4.4 :369-375, state 4 :772) |
| N-15 | Answered (state 8 :849-856, with tests); rests on state 1's wait |
| N-16 | Answered (4.4 :387-410, state 5 :816-818) |
| N-17 | Answered (:429-441) |
| N-18 | Answered (:411-417, :775-777) |
| N-19 | Answered (:746-750); its order rests on N-21 |
| N-20 | Answered (header, 1.1, state 1, section 11). Left: state 8 still names `BatchCompletion` (:840) |
| P4, three lines | Answered; keeping 4.4 and 4.5 where they are is accepted |

P3 and P4 in what revision 6 changed: 4.4 :448-450 cites :759-770 for the re-enqueue on a signal;
that is ParallelEvaluatorContext.java:120-127 (the loop at :762-771 fixes the reverse deps'
order). 2.1
:152-153 "stage 6 for `FILE`": from 5a on a `FILE` under a restartable artifact is on its own
pool. Nothing else of P1 weight found.

**Parts of 0b that may start** (on a commit that holds fix5; N-22): the invalidation visitors as
the first step; `getParallelEvaluationExecutor`; the keep_going predicate; the compute state, its
cache and the mailbox; the restartable path of 2.2 and 2.3 on graphs where every function is
restartable; state 4's account; state 9's tests. Not before revision 7 passes: the blocking
request of a restartable key (state 1), state 8, the root case of N-19 and the mixed matrix.

The re-check reads revision 7's state 1, state 8, the precondition text and 4.5's rows.
