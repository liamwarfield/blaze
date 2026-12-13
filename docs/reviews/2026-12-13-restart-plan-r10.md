# Restart plan, revision 10 (erratum to revision 9): re-check of what the r9 PASS owed

Reviewer role: restart-plan reviewer (read-only). Date 2026-12-13, report written 15:20 MST
(`date`). Under review: `~/.cache/blaze/work/i3/review/skyframe-restart-r10.md`, sha256
`08e5f958ecf4b142dd293997d392a32169791840eb78bfa938e9263360835846` (checked before and after the
read, equal; 252 lines). Revision 9 beside it is unchanged (`a2f248da…`, equal to the r9 report's).
Last report of this role: `2026-12-13-restart-plan-r9.md` (PASS). Code: checkpoint 57k,
`2c8eca08`, read by `git show` (the working tree was not read). Plan lines are of the r9 file.
Java paths are relative to `src/main/java/com/google/devtools/build/`.

**Verdict: PASS, bound to the erratum's sha256 `08e5f958…`.** O-1, O-2 and O-3 are answered.
(a) The return's step may land with E2 and E3 in its tests, on the condition N-34 below (a
narrowing of E4's two passes, made in the step itself). (b) Stage 0b's gate may be run on revision
9 as amended, once the counter step and its base are in (E1). No blocking finding. The lines owed
are in section 8.

Everything here is a reading of text, code and Java; nothing was built or run except
`scripts/restart-inventory check`.

## 1. Read and not read

Read: the brief; the r9 report; the whole erratum; r9 :350-356, :619-640, :810-822, :843-900,
:919-975, :1040-1050, :1081-1097, :1146-1186, :1328-1390, :540-548. Engine re-check 2, :108-117.
`docs/decisions.md` :5005-5016 (the ruling is there). Java: ParallelEvaluatorContext.java
:108-130; the four profile sites of E9 (lines checked, each is a scope inside `compute`'s path).
Code at `2c8eca08`: `evaluator.rs` :60, :972-984, :2915-3003, :3165-3205, :5055-5160, :2518;
`fork_join_pool.rs` :296-340, :376-386, :420-510, :540-620, :640-652, :688-706, :795-808;
`server_logger.rs` :1-40. The probe's script `probe-pa/lanes-run.sh` (head).

Not read: anything of revision 9 that the erratum does not change; the profile files of E9 (the
counts are taken as the erratum gives them); `tests.rs`; the JDK.

## 2. E1 (O-1): answered

- The counter step is before 0b's gate; the base is on the tree before 0b's mixed-mode code and
  is written into section 9 before the gate runs; the ruling (above 512 on any corpus project at
  any gate goes to root) is in the text and in `docs/decisions.md`; the "under 32" sentence is
  in. `server_logger::log` exists and reaches the server log through the runtime's sink
  (server_logger.rs:1-6). All of O-1's due points are met by the text.
- P3 (due with the counter step):
  - **The peak depth as defined cannot pass 32.** `DEPTH` is a thread-local (evaluator.rs:60)
    and a fresh thread starts at 0, so "the highest `DEPTH` reached" stops at
    `max_inline_depth`. The "under 32" sentence still works (under 32 is the same as no fresh
    thread). For r9 :946 ("how deep the inline depth gets") the record should give the depth of
    the chain across fresh threads (the parent's depth handed to the fresh thread, for the
    measurement only), or the text says the peak stops at 32. Also: each call of
    `compute_on_fresh_thread` is one fresh thread, not one frame; "frames past the limit" should
    read "fresh threads started".
  - **The record's level.** It must be `Info` or above, or the default server log drops it
    (server_logger.rs:10-14).
  - **Which record a gate reads.** A build has several evaluations, each writes a record; the
    gate takes the highest of the clean build (and the text says whether `peak_threads` is per
    evaluation or since the evaluator was made; :980 says "so far").
- P4: the ruling names corpus projects; say that workerd's reading is reported (the base
  measures it).

## 3. E2 (O-2): answered; the rule holds for a caught panic

An inline frame's panic is caught at :3178, noted, and the frame returns `Aborted` (:3200-3201);
no destructor of the task's stack runs there. With the give-back owned through the ticket and
not by a frame, nothing gives the slot back at that point: the stack runs on, on the lent slot,
to the task's end or to its next park, and the one owner gives the slot back there. So the stack
and the taker never both run, and the slot goes back once. The same on a fresh thread: the catch
is on that thread, it ends, the join returns, and the worker under it carries the same task to
its end (a panic that escapes the fresh thread is rethrown at :2964 and ends at the runnable's
catch, `work_loop` :694, which E2 covers). The two tests are the ones owed.

P3 (due with the return's step):
- "The task's `ResumeTicket`": a task has a ticket per park (N-30). The owner is of one lending:
  the ticket whose resume lent the slot. A park gives it back; a later resume makes a new owner.
- r9's third N-30 test (:1090, "a frame that panics on a lent slot") is now two things. Say that
  it stays as the pool's case (a runnable that panics on a lent slot, :694-703) beside E2's two
  engine tests.

## 4. E3 (O-3): answered; Java's order is `B, Z, A`

Java: `A` registers with `B` when its `compute` returns null; `Z` registers later, while `B`
waits for `c`. At `B`'s commit the loop (ParallelEvaluatorContext.java:123-128) pushes `A`, then
`Z`; the worker pops `Z`. `B, Z, A`.

The amended rule: `B` commits on the resumed stack; the loop pushes `A`'s resume at `A`'s place
(a later place pushes) and `Z`'s resume after it, on the taker's deque; the stack parks and
gives the lent slot back; the taker pops `Z`'s resume and lends to `Z`; at `Z`'s task's end the
slot is back; the taker pops `A`'s resume. `B, Z, A`. The reach into the all-blocking product
and its cost are stated, and E1 names 0b's gate as the first where the peak can rise for it.

P3 (due with the test): spell the variant's graph as N-29's is (:1085-1087, with blocking `Z`
in `R'`'s place), so that `A` registers with `B` before `Z` and `Z` asks while `B` waits; the
sentence as written does not fix how `Z` comes to run in between at one thread.

Remark, no finding: in the product this park happens at every commit of a key computed inline
with a waiter registered after its parent, which is common at more than one thread. 0b's time
and thread readings (section 9, E1) are where it shows; if they fail, that is a finding of 0b,
not a number to adjust.

## 5. E4: the P3 lines of r9

| r9 line | State |
| --- | --- |
| N-28: a fresh thread on a fresh thread | Answered (same identity; chain of five at `max_inline_depth` 2) |
| N-28: a push after the join | Answered (asserted in the test; lands on the taker's deque, before `s2`) |
| N-28: who parks at the boundary | Answered (the fresh thread parks; the joined worker holds nothing; consistent with E2) |
| N-29: how the commit knows a later place pushes | Answered by two passes. New line N-34 below |
| N-29: a batch parent that is not ready | Answered. Nothing runs on the thread between the commit and the parent's park, so the deque is in Java's order and the continuer takes newest first; a task pushed before the parent's place lies under the later ones, as in Java |
| N-32, step 2 | Answered (the record stays only after a return on a lent slot) |
| N-31: other ends | Answered (`Rewound`, a dropped hand-off, both by `end_block`) |
| N-33: a thread that cannot start | Answered for `begin_block`, `worker_exit`, the four call sites and the test's text; section 9 gets its line. One P3 below |
| State 4's account | Answered (a queued resume is a queued task; the stack on a lent slot is the one running thread; neither wait reads as quiescent) |

**N-34 (P2). The two passes are stated for every commit; they are needed for one kind, and at
more than one thread they are not Java's loop.**
- At one thread: no. The pushes are made in the reverse deps' order, nothing pops between the
  passes, so the deque is the one Java's single loop gives. E3's and N-29's orders stand.
- At more than one thread: yes, in two ways. Java signals and enqueues parent by parent
  (ParallelEvaluatorContext.java:125-127), so (1) an earlier parent can be taken and run while a
  later one is not yet signalled; with two passes no parent is pushed until all are signalled.
  (2) When this commit's signal of a later parent `P2` is not its last and another thread's is,
  Java still enqueues this commit's earlier parent `P1` before `P2` can be enqueued; with two
  passes the other thread can enqueue `P2` first. No order of runs arises that Java cannot give
  (the two are on different deques), but the order of `enqueueing` events
  (NodeEntryVisitor.java:239-240) and what a graph listener at `SIGNAL` (:5070-5084) can hold
  differ. Today's blocking engine already wakes parents only after the loop (:5059-5060), so
  nothing gets worse for a blocking commit.
- Owed: the two passes run only for a commit of a node computed inline (it has an inline parent
  on its stack, which the committing thread knows before the loop). Every other commit, a
  restartable node's above all, runs Java's single loop, signal then enqueue. The two-pass form
  is marked `PORT: no Java counterpart`, with the two differences above, and is deleted in stage
  7 with the inline computation (section 11's list gets the line).
- Due: in the code and its PORT note with the return's step; in the plan's text before 0b's
  gate is called passed.

P3 on N-33 (due with its step): fork_join_pool.rs:337 is not the constructor. It is
`ensure_worker_for_queued_tasks` (:328-339), which the evaluator's quiescence rule calls
(evaluator.rs:2518). It is a fifth place that starts a thread. It has no counts of its own to
restore, as the erratum says, but its failure is a panic on the caller's thread: say where that
goes (the same crash path).

## 6. E5 and E9

- **E5: placed right, and a gate can fail on it.** It is the engine reviewer's sentence
  (re-check 2, :112-115): the probe on the commit's binary, both sides, ten runs, both cases
  `EQUAL`, the one-pool fork-order probe still equal. It agrees with section 9 (:1370-1375) and
  4.5 (:546).
- **E9: placed right; not yet stated so that a gate fails on it rightly (P2, N-35).** The
  stages are right: `PackageFunction` is stage 2; module files, resolution and the repository
  fetch are stage 4 (:356). The four sites are profile scopes inside `compute`'s path, so Java
  has one event per restart. What is missing:
  - the counts come from one oracle run at `--jobs=4` (`lanes-run.sh`). Restarts of the
    repository fetch and of package creation depend on which deps are already done, as the
    erratum itself says of the registry modules. "Exact" needs the oracle's counts over several
    runs (I recommend ten); a count that moves is given as its range;
  - "4, 3 and 2" and "2 and 2" name no repository and no package;
  - the command is not named: the run script is in a work directory, and a tool lives under
    `scripts/` (AGENTS.md).
  Due: before stage 2's gate for the package line, before stage 4's for the rest. It blocks
  neither the return's step nor 0b's gate.

## 7. E6, E7, the inventory, P1

- E6: right (:380-383).
- E7: right. 23-35 becomes 25-38 and 97-142 becomes 99-145; the four places (:352, :621, :633,
  :638) are the ones that carry the figures.
- `scripts/restart-inventory check ~/.cache/blaze/work/i3/review/skyframe-restart-r9.md`,
  working tree on `b9e36903`, 15:16 MST, exit 0:

```
# 98 registrations, 0 names not in /home/liamwarfield/.cache/blaze/work/i3/review/skyframe-restart-r9.md, 92 files with lookup sites, 0 failures
```

- Nothing of P1 weight in the erratum. E1's record is a server log line that Java does not
  write; it is marked a measurement and no oracle output reads it.

## 8. Owed

| Finding | Rank | Owed by |
| --- | --- | --- |
| N-34: two passes only for a commit of a node computed inline; Java's single loop elsewhere; PORT note, deleted in stage 7 | P2 | Code and PORT note: with the return's step. Plan text: before 0b's gate is called passed |
| N-35: E9's counts confirmed over several oracle runs, the repositories and packages named, the command under `scripts/` | P2 | Package line: before stage 2's gate. The rest: before stage 4's gate |
| E1: depth across fresh threads (or "stops at 32"), "fresh threads started", the record's level, which record a gate reads | P3 | With the counter step |
| E2: the owner is of one lending; r9's third N-30 test stays as the pool's case | P3 | With the return's step |
| E3: the variant's graph spelled out | P3 | With the test |
| N-33: `:337` is `ensure_worker_for_queued_tasks`, a fifth place; where its failure goes | P3 | With N-33's step |
| E1: workerd's reading is reported | P4 | Next erratum |

The lines above go into the next erratum; no new revision is needed before the return's step
lands or before 0b's gate is run. The next re-check of this role reads that erratum.
