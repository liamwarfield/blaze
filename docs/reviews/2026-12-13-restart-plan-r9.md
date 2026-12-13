# Restart plan, revision 9: re-check of the STOP of revision 8

Reviewer role: restart-plan reviewer (read-only). Date 2026-12-13, report written 15:06 MST
(`date`). Under review: `~/.cache/blaze/work/i3/review/skyframe-restart-r9.md`, sha256
`a2f248da771c48d2b764983cf1e4325a209508d9fac7261b4d0cb01c84e049fd` (checked before and after the
read, equal; 1942 lines; 244 lines of `diff` output against r8). Last report of this role:
`2026-12-13-restart-plan-r8.md` (STOP, N-28). Code: checkpoint 57k, `2c8eca08`, read by
`git show` (the working tree was not read). Plan lines are of the r9 file. Java paths are relative
to `src/main/java/com/google/devtools/build/`.

**Verdict: PASS, bound to the plan's sha256 `a2f248da…`.** The mixed-mode part of stage 0b may be
built and cut as revision 9 states it, and stages 2 and 5a may be planned on it. No blocking
finding. The PASS carries the findings of section 8, each owed in the text by the point named.

The judgement on N-28's order is a trace on paper of the plan's rule against the code and the
Java; no case was built or run.

## 1. Read and not read

Read: the brief; the r8 report; the whole diff of r8 to r9; r9 :780-1162 (state 1), :1163-1218
(states 2 to 5), :1331-1345 (section 9's head), section 20. Java (lines checked against the text):
ForkJoinQuiescingExecutor.java :79-87; NodeEntryVisitor.java :232-238;
ParallelEvaluatorContext.java :108-130. Run: `scripts/restart-inventory check`.

Code at `2c8eca08` (the three sha256s equal those of the r8 report):

| File | Read |
| --- | --- |
| `crates/blaze_util/src/concurrent/fork_join_pool.rs` | :355-874 |
| `crates/blaze_skyframe/src/evaluator.rs` | :505-514, :976-984, :2796-2850, :2915-3003, :3165-3201, :5055-5262, :2576-2592 |
| `crates/blaze_skyframe/src/environment.rs` | :905-960 |
| `crates/blaze_skyframe/src/dirty_building_state.rs` | :330-366, :480-492 |
| `crates/blaze_util/src/concurrent/fork_join_pool_test.rs` | :236-272 |

Of what r8 left unread: states 4 and 5 of the plan are read now (N-30 and N-31 rest on them);
`signal_dep`'s count for a frame in mid-function is read as far as section 4 says. Not read:
state 9; the path that takes a dep's signal back (`forget_signal_of_taken_back_dep`); the dirty
path of the readiness count; sections 3, 5, 7, 10 to 16; the JDK; the oracle's records.

## 2. Question 1: N-28, a frame on a held slot (:919-948)

**Answered. The rule gives Java's order for the case of the r8 report.** At one thread with
`max_inline_depth` 2, roots `r1`, `r2`, the chain `r1 → X1 → X2 → B`, `B` over a restartable `c`:
W1 takes `r1`; at depth 2 `B` goes to a fresh thread F1 on W1's slot (evaluator.rs:2998, :2953);
F1 pushes `c` on W1's deque and parks, forced, W1's deque recorded as parked; the worker started
by `begin_block` (fork_join_pool.rs:494-507) becomes its continuer and takes `c` before the
submission `r2` (step 3's order); `c`'s commit pushes `B`'s resume on that worker's deque; it
pops it and lends its slot; `B`, then `X2`, `X1`, `r1` run on the lent slot across the end of F1;
the slot goes back when `r1`'s task ends on W1; then `r2`. Java: `c, B, X2, X1, r1, r2`
(ForkJoinQuiescingExecutor.java:81-83, one worker forking on its own deque). Case (b) with `B` on
a fresh thread gives `c, B, s2, s1` the same way.

**The worker under it and the fresh thread never both act on the deque.** The worker is inside
`h.join()` in a `thread::scope` for the fresh thread's whole life (evaluator.rs:2963-2965), so it
is outside `work_loop` and neither pushes nor pops; a second fresh thread on the first is the same
one level up. The others that touch the deque are its continuer and thieves, as for any worker.

**Steps 2 and 4 have what they lacked.** Step 2 has a deque to record (the worker's). Step 4 has a
thread to end or go on (the worker under the fresh thread), and the lent slot is tied to the task,
so it survives the end of F1 and a fresh thread started while the task is on a lent slot.

**The depth limit after 0b: right.** `DEPTH` counts nested inline computations on one thread
(evaluator.rs:3177-3179) and the fresh thread exists only for the Rust stack (:2923-2924). After
0b a restartable child parks and a restartable function computes nothing inline, so the limit
bounds the inline computation of blocking deps only; section 11 deletes it in stage 7 (:1482).
The reason given for not taking root's other form holds.

P3 on N-28, owed in the text before the step lands:
- a fresh thread started by a fresh thread takes the same worker's identity; the test's chain
  should be long enough for two;
- the test asserts one push made by an inline parent after the join (it lands on the taker's
  deque and runs before `s2`);
- which thread parks when N-29's rule applies at the boundary (the parent on the worker, the
  child on the fresh thread).

## 3. Question 2: N-29 to N-33

| Finding | State |
| --- | --- |
| N-29 | Answered (:949-962), test with Java's `B, R', A` (:1085-1087), not ignored, in 0b. Traced: the stack's park on a lent slot gives it back, the taker pops `R'`, then the parent's resume. Nested parents repeat it. Owed: O-3; P3 below |
| N-30 | Answered (:888-899), three tests (:1088-1091). NodeEntryVisitor.java:232-238 is the right line. Owed: O-2 |
| N-31 | Answered (:963-972), test (:1092-1093). `forced_blocks > 0` is named. Owed: O-3; P3 below |
| N-32 | Answered (:876-887), test at two threads (:1094-1095). No task is lost on either branch; at one thread whichever of the two workers looks first ends, and the hand-on keeps the order. Owed: P3 below |
| N-33 | Answered (:1146-1161, :1342-1345), test (:1096-1097). Owed: O-1; P3 below |

**N-33, "measured, not bounded": acceptable for this port, on conditions.** The thread count is
not an output the oracle judges; the blocking engine already holds a thread per blocked frame
(a PORT deviation deleted in stage 7, where Java's bound returns); a cap on these parks would
turn into a stall and the stuck rule, which changes order; and the failure is loud (a crash, as
Java's). The conditions are O-1: a base at 0b's gate and a number at which a gate goes to root.
I recommend root records the deviation in `docs/decisions.md`.

**O-1 (P2). The measure starts one stage late and has no consequence.**
- N-31 makes today's wait for a key another thread owns a forced block "from the step that lands
  the return" (:966-968), and O-3 shows N-29's park reaches the all-blocking product too. Both
  land in 0b. So 0b can raise the product's thread peak past today's cap of 512, and section 9
  measures it only "from stage 2 on" (:1342). Stage 2's "rise against the previous gate" then
  has no base.
- `peak_threads` has no reader outside tests at `2c8eca08` (tests.rs:2002, :2009, :2052); the
  step needs a way to get it out of a product build, with the depth counter.
- "Reported with its cause" fails no gate. Owed: the value at which a stage is not cut without
  root's ruling. I recommend a peak above 512 on any corpus project.
- Due: the base (peak threads, peak depth, frames past 32) in section 9 before 0b's gate is run;
  the limit before stage 2's gate.

**O-2 (P2; before the return's step lands). The lent slot goes back at the task's end, not when
a frame unwinds.** The engine catches a function's panic at each inline frame, notes the crash
and returns `Aborted` (evaluator.rs:3178-3201); the stack then runs on to its task's end. "A
frame that unwinds on a lent slot gives the slot back on the unwind path" (:896-899) is right
for the pool (a runnable that panics, `work_loop` :694-703) and wrong for such a frame: given
back there, the stack and its taker both run at parallelism 1, and the slot is given back twice.
Owed: the give-back is at the task's end, however the task ends, or at a park; an engine test
(a function that panics in a resumed inline frame at one thread: no second runner, the slot back
once, the crash as today), and the same on a fresh thread.

**O-3 (P2; before the return's step lands). N-29's rule must name a waiter's resume, and it
reaches today's product.** "Only a restartable parent is pushed by a commit, so this arises only
in the mixed mode" (:960-961) is no longer true with N-31: a commit now pushes the resume of a
blocking waiter too. Blocking `A` computes `B` inline, `B` waits for `c`, blocking `Z` asks for
`B`: Java pushes `A`, then `Z`, and runs `B, Z, A`. If the implementer follows the parenthesis
(:955), Blaze runs `B, A, Z`. Traced with the rule applied to `Z`'s resume: `B, Z, A`. Owed:
- the rule's text says "a task or a resume";
- N-31's test gets the variant with `B` inline under `A`, expected `B, Z, A`;
- the plan says that from this step every wait for a key computed inline under a parent parks
  the owner's stack at the commit, in the all-blocking product of 0b as well (a park, a thread
  start or wake and two lendings where today there is one notify). Section 9's timings apply to
  0b (:1334-1335), so the cost is seen; the text should say where it comes from.

P3 on these, owed in the text before the step each concerns lands:
- N-29: how the commit knows, at the parent's place, that a later place will push (a look ahead,
  or a provisional resume withdrawn under its ticket).
- N-29: a batch parent that is not ready. Java pushes no parent; the rule still gives Java's
  order when the pushed task comes after the parent's place. A task pushed before the place of
  a batch parent that is not ready (I see it only through state 3 and a taken-over unstarted
  claim) is not covered: name it or show it out of reach.
- N-32, step 2 (:818): "after it until the deque is empty" holds for a return on a lent slot
  only. After a return by `end_block` the worker goes on with its own deque, and a record left
  on the stack lets a continuer take the newest task of a live worker's deque at more than one
  thread. Revision 8's "until the block ends" stays for that return.
- N-31: its other ends (:970-971) lack `Rewound` (evaluator.rs:5151-5153) and a dropped
  hand-off.
- N-33 (:1156-1158): today's code already restores the worker list, `live` and the reservation
  before the panic (fork_join_pool.rs:563-567). What is left is the caller's counts in
  `begin_block` (:496-500, raised before :505, with `managed_block`'s guard not armed yet,
  :435-447) and the call in `worker_exit` (:802-804), which is outside `run_worker`'s catch
  (:595-598), so its panic does not reach the crash handler (:609-614). Name the four call
  sites (:455, :505, :649, :803). The test's "ends as section 9 states" (:1097) points at
  nothing: section 9 has no line on a failed start.
- State 4's account (:1172-1184): what the two new waits count as (a queued resume is a queued
  task; a taker that lends is a running thread), so that neither is seen as quiescent.

## 4. Question 3: P3 and P4 of r8

| Item | State |
| --- | --- |
| P3: which count decides a batch's last child | Answered (:847-850). The base exists: a requester adds the group to its temporary deps before it waits (environment.rs:919-922), a done dep signals at registration (evaluator.rs:2836-2838), and readiness is the Java test (dirty_building_state.rs:486). Exactness on the taken-back and dirty paths is not read; the matrix's batch cases and the engine reviewer check it |
| P3: a resume before the publish | Answered (:865-867) |
| P3: the bubbled error's reason | Answered (:904-908) |
| P3: the taker's wait and interrupts | Answered (:863-865) |
| P4: "a resume needs no thread" | Answered (:1139-1141) |
| The matrix for N-28 to N-32 | Answered (:1081-1097) |
| The estimate | Arithmetic right: 21-31 plus 2-4 is 23-35; 95-138 plus 2-4 is 97-142. P3: 2-4 days is thin for six items and twelve tests, two of which (N-29, N-31) change every commit and every wait of the product. I would put 4-7: 0b 25-38, the total 99-145 |

## 5. Question 4: the inline depth, not measured

**No decision of revision 9 is unsafe without the number now.** N-28's rule is the same for one
frame past the limit or a thousand, and its tests set the limit to 2. The fresh threads exist
today, so the number adds nothing to N-33 that the thread peak does not carry. The estimate does
not rest on it.

What the number decides later: if the peak on brotli and re2 stays under 32, stage 2's gate gives
no end-to-end evidence for a frame on a held slot, and the matrix tests are the only evidence.
The stage's results must then say so. Nothing is owed before 0b's cut beyond O-1, which reads the
counter at 0b's gate.

## 6. Question 5

`scripts/restart-inventory check ~/.cache/blaze/work/i3/review/skyframe-restart-r9.md`, working
tree on `e22a3560`, 15:00 MST, exit 0:

```
# 98 registrations, 0 names not in /home/liamwarfield/.cache/blaze/work/i3/review/skyframe-restart-r9.md, 92 files with lookup sites, 0 failures
```

## 7. Question 6

Nothing of P1 weight in what revision 9 changed. I looked for a resume that no worker can take
(N-29's park and N-31's wait both leave a stack waiting for a queued task): every park is forced
and takes the flag (:1047-1048), a park on a lent slot hands it back first, and a thief with a
free slot can take a resume from a worker that runs without blocking, as Java's thief takes the
parent. I found no such case. The wait graph gains no false cycle: a committed key has no owner
entry, and N-29's park waits for no key.

P4: the sentences cited at fork_join_pool.rs:381-385 are at :380-383.

## 8. Owed, and what may start

| Finding | Rank | Owed by |
| --- | --- | --- |
| O-1: thread peak and inline depth at 0b's gate; a way to read them from a product build; the limit that sends a gate to root | P2 | The base: before 0b's gate is run. The limit: before stage 2's gate |
| O-2: the lent slot goes back at the task's end, not at a frame's unwinding; engine test | P2 | Before the return's step lands |
| O-3: N-29's rule names a waiter's resume; test `B, Z, A`; the reach into the all-blocking product stated | P2 | Before the return's step lands |
| P3 lines of sections 2, 3 and 4 | P3 | Before the step each concerns lands; the estimate at the next revision |

May start now, on `2c8eca08`: the whole mixed-mode part of 0b as revision 9 states it, tests
before code; the planning of stages 2 and 5a. As before, no expected order of a mixed-mode test
is changed to what the code gives.

The next re-check of this role reads the text for O-1 to O-3 and the P3 lines; it does not need a
new revision before the build starts.
