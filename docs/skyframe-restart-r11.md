# Restart plan, erratum 11 (to revision 9 as amended by erratum 10)

**Author:** I3.

**Dates:**
- 2026-12-13: first draft (kept as `skyframe-restart-r11-draft-1213.md`, sha256 `c17616e1…`).
- 2026-12-22: refreshed for its review.

**What it amends.** The plan is revision 9 (`skyframe-restart-r9.md`, sha256 `a2f248da…`) plus
erratum 10 (`skyframe-restart-r10.md`, sha256 `08e5f958…`). Both passed
(`docs/reviews/2026-12-13-restart-plan-r9.md` and `…-r10.md`, commit `1b63a20b`). This erratum
carries:
- what the r10 review's section 8 owes;
- finding R-3 of engine re-check 4 (`docs/reviews/2026-12-22-engine-steps-recheck.md`).

Where it and the earlier text differ, it wins.

**Code lines** are of `3634468a` (checkpoint 57o plus PORTING.md; the commit engine re-check 4
passed). Where a line moved since the first draft (`2c8eca08`), the old line follows in brackets.

**Java paths** are relative to `src/main/java/com/google/devtools/build/`.

## Where each entry stands at `3634468a`

| Entry | State |
| --- | --- |
| F1 (N-34) | Holds. No two-pass loop exists yet; it comes with the return's step, which has not landed. |
| F2 (E1) | The counter step landed in checkpoint 57l (`ffc12710`) as F2 describes; the change to E1's text stands. |
| F3 (E2) | Holds. The return's step (tickets, lendings) has not landed. |
| F4 (E3) | Holds (text of a test not yet written). |
| F5 (N-33) | Holds. N-33's step has not landed. Lines moved. Execute's start, which E4's list of four left out, is added. |
| F6 (P4) | Holds. |
| F8 (R-3) | New: the thread cap in section 11. |

Today's landings (the steps of 2026-12-22, step 9, step 10) touch none of F1 to F6. They added
`get_state`, the keep_going predicate, the mailbox class, `depend_on_future` and
`delete_matching_for_testing`. None of these is a thread start, a signal loop or a lending.

## F1. N-34: the two passes apply only to a commit of a node computed inline

This changes E4's N-29 entry ("How the commit knows that a later place will push"). Due: the code
and its PORT note with the return's step; this text before 0b's gate is called passed.

- **When.** The signal loop (`signal_parents_and_enqueue_if_ready`, evaluator.rs:5496 [:5062])
  runs in two passes only for a commit of a node computed inline. Such a node has an inline parent
  on its stack, and the committing thread knows that before the loop starts.
- **Every other commit** uses Java's single loop: signal a parent, then enqueue it if it became
  ready, parent by parent (ParallelEvaluatorContext.java:125-127). That covers a restartable
  node's commit above all.
- **PORT note** (on the two-pass branch): no Java counterpart, blocking engine. It differs from
  Java's loop at more than one thread in two ways:
  1. No parent is pushed until every parent is signalled, where Java can run an earlier parent
     while a later one is still unsignalled.
  2. When another thread makes the last signal of a later parent `P2`, that thread can enqueue
     `P2` before this commit enqueues its earlier parent `P1`.

  Neither gives a run order Java cannot give, since the two parents go to different deques. Both
  change the order of `enqueueing` events (NodeEntryVisitor.java:239-240) and what a graph
  listener at `SIGNAL` can hold.
- **Today's commit** already wakes its parents only after the loop. The loop only signals
  (:5502-5519). Its callers (:4351, :5060, :5096, :5252) return before the outcome is published
  (`publish_outcome_of_claim`, :3533; the loop's doc, :5491-5494).
- **Deletion.** The two-pass branch is deleted in stage 7 with the inline computation. Section
  11's list of deletions gets the line "the two-pass signal loop of an inline commit (N-34)".

## F2. E1, the counter step's P3 lines

The counter step landed in 57l (`ffc12710`). These are the P3 lines it answers, as they stand at
`3634468a`:
- **Depth across fresh threads.** A thread-local `DEPTH_BELOW` (evaluator.rs:67) is handed to each
  fresh thread: the depth of the stack it continues (:3305-3311). The peak is
  `DEPTH_BELOW + DEPTH`, measured over the whole chain, so it can pass `max_inline_depth`. The test
  (tests.rs:2057) runs a chain of 41 keys at one thread with `max_inline_depth` 4 and gets a peak
  of 41.
- **The name.** Each call of `compute_on_fresh_thread` whose thread starts counts one under
  `fresh_threads_started` (:156, :1125, :3328), not "frames past the limit". The same test
  expects 10 (the keys at depths 5, 9, …, 41).
- **The record's level.** `server_logger::info` (:1152), which the default server log keeps.
  Today's step M added ` pools=[...]` to the same record (:1156-1157).
- **Which record a gate reads.** All three values are the highest since the evaluator was made;
  so is `peak_threads` (:1110, "so far"). So a gate reads the last record of the clean build,
  which is also its highest.

In E1's text:
- "frames past the limit" and "the number of frames computed past `max_inline_depth`" become
  "fresh threads started past `max_inline_depth`";
- "the peak inline depth (the highest `DEPTH` reached)" becomes "the peak inline depth across
  fresh threads".

## F3. E2: the give-back owner belongs to one lending

This replaces E2's "tied to the task's `ResumeTicket`". Due: with the return's step. There is no
ticket or lending in the tree at `3634468a`.

> The owner of the give-back belongs to one lending: the ticket whose resume lent the slot. A
> park of the stack gives the slot back and ends that owner. A later resume lends again, under a
> new owner and a new ticket. So a task that parks twice has two lendings, and each gives the
> slot back once.

Revision 9's third N-30 test (:1090, "a frame that panics on a lent slot") stays as the pool's
case: a runnable that panics on a lent slot, with the counts restored. In `work_loop` that is the
catch at fork_join_pool.rs:734 [:694] and the restore at :735-743 [:695-703]. It sits beside E2's
two engine tests: a panic caught in a resumed inline frame, at one thread and on a fresh thread.

## F4. E3: the variant's graph, spelled out

This replaces the graph sentence of E3's test variant. Due: with the test.

> `P` asks for `[u1, u2, A, Z]`. Blocking `Z` asks for `u2`, then for `B`. Blocking `A` computes
> `B` inline. `B` asks for restartable `c`, and `c` asks for `u1`. This is N-29's graph (r9
> :1085-1087) with blocking `Z` in place of `R'`.
>
> At one thread, Java runs it like this:
> - `Z` is popped first and waits on `u2`.
> - `A` asks for `B`, so `A` registers with `B` first. `B` waits on `c`, and `c` waits on `u1`.
> - `u2` completes and pushes `Z`. `Z` asks for `B` while `B` waits, so `Z` registers with `B`
>   after `A`.
> - `u1` completes, then `c`. `B` commits and pushes `A`, then `Z`.
>
> Expected tail: `B, Z, A`.

## F5. N-33: the other places that start a thread

This adds to E4's N-33 entry. Due: with N-33's step, which has not landed at `3634468a`.
- `begin_block` still raises the caller's counts (fork_join_pool.rs:533-538) before it may start a
  thread (:543).
- `worker_exit` still starts one (:843) outside `run_worker`'s catch.

**Where a thread starts.** `add_worker` (:577-614) starts the thread at :601. A failed start
restores the worker list, `live` and the reservation, then panics with Java's
`OutOfMemoryError` (:602-613). It is reached from six places:

| Place | Line [old] |
| --- | --- |
| `ensure_worker_for_queued_tasks`, a direct call | :347 [:337], in :338-349 |
| `push_own` | :492 [:455] |
| `begin_block` | :543 [:505] |
| `work_loop` | :689 [:649] |
| `worker_exit` | :843 [:803] |
| `execute` (through `signal_work`) | :913 [:873] |

E4 named the second to fifth as "the four places". This entry adds the first and the sixth.

**`ensure_worker_for_queued_tasks`** is not the pool's constructor (as E4 said); it is :338-349.
- The evaluator calls it from `Run::apply` (evaluator.rs:2862-2875, the call at :2871
  [:2509-2521, :2518]) whenever the quiescence rule asks for workers.
- It has no counts of its own to restore, since `add_worker` restores its own.
- Its failure is a panic on the thread that runs `apply`. That can be any thread of the run,
  including inside a destructor (`CountedTask::drop`, evaluator.rs:343-351, then `task_dropped`
  at :2744, then `apply`), where a second panic would abort the process.
- So N-33's step makes `apply` catch that failure and hand it to `note_crash` (:2500), instead of
  unwinding. That is the crash path `compute_on_fresh_thread` takes (:3337-3347 [:2968-2978]). The
  step's test covers a failed start from `apply`.

**`execute`** reaches `add_worker` through `signal_work` on the submitting thread.
- It raises no count before the start, so there is nothing to restore.
- N-33's step gives its failure the same handling as the other places, and its test covers a
  failed start from `execute` too.

## F6. P4: workerd

E1's base and each gate's results report workerd's reading (peak threads, peak inline depth,
fresh threads started) with brotli's and re2's. Root's 512 ruling (`docs/decisions.md`, entry of
15:07) binds every corpus project, workerd included. A peak above 512 threads on any of them at
any gate comes to root before the gate is called passed.

## F8. R-3: the thread cap goes in stage 7

Engine re-check 4 (R-3) found two gaps:
- Section 11 of revision 9 (:1474-1524) names neither the thread cap nor `max_threads` in its
  deletion list or its check pattern; only evaluator.rs:195 says the cap goes in stage 7.
- Three test docs cite "restart plan erratum 11" (executor_wiring_test.rs:800, :861-862, :958),
  which was not yet written down.

This entry is what those docs cite. The thread cap, the requester's own run of its batch and the
hand-off are the blocking engine's, and go in stage 7.

**Section 11's "Blocking requests" item gets:**
- `RunBudget` (evaluator.rs:192-215, the evaluation's thread budget for the pools' workers; its
  PORT note already says "deleted in stage 7").
- `EvaluationContext::max_threads` (:505-507), with its readers:
  - the merged evaluation's `max_threads: MERGED_EVALUATION_MAX_THREADS` (blaze_sky_top
    `skyframe_build_view.rs:1400`, its owner's, edited in stage 7);
  - the sentence on the cap in blaze_exec `evaluation_stack.rs:8`.
- The pool's count of starts the budget refused: `refused_starts` (fork_join_pool.rs:207, :289,
  :360, :583) and `PoolMeasurements::refused_starts` (:396). It counts only for
  `SpareThreadBudget`, which section 11 already deletes.

The requester's own run of its batch (`eval_batch`, `Batch`, `BatchGuard`) and the hand-off
(`HandOff`, `compute_in_pool`, `foreign_pool`) are already on the list.

**The check pattern** gets one line: `RunBudget|max_threads|refused_starts|`.

**The tests that wait for it.** `batch_slots_run_in_parallel_when_the_thread_cap_is_spent`
(executor_wiring_test.rs:802) and
`execution_phase_keys_of_a_batch_run_in_parallel_when_the_thread_cap_is_spent` (:863) are ignored
until then. Their reason names stage 7 (root, 2026-12-22, step 9). Stage 7 runs them. The third
test, `a_shared_keys_batch_runs_in_parallel_behind_handed_off_keys_that_wait_for_it` (:960),
waits for stage 5, when the completion keys become restartable.

## F7. Where the owed lines are answered

| Finding | Entry |
| --- | --- |
| N-34 | F1 |
| N-35 | Not mine: root gave it to the server thread (a tool under `scripts/`, several oracle runs, the names) |
| E1 P3 (depth, name, level, record) | F2 |
| E2 P3 (one lending; the pool's N-30 test) | F3 |
| E3 P3 (the graph) | F4 |
| N-33 P3 (`:337`) | F5 |
| E1 P4 (workerd) | F6 |
| Engine re-check 4, R-3 | F8 |
