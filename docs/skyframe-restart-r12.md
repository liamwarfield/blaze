# Restart plan, erratum 12 (to revision 9 as amended by errata 10, 11 and 13)

**Author:** I3. **Date:** 2026-12-23.

**What it amends.** Revision 9 (`skyframe-restart-r9.md`), erratum 10 (`…-r10.md`) and erratum
11 (`…-r11.md`, sha256 `22d7c808…`, PASS in `docs/reviews/2026-12-22-restart-plan-r11.md`,
sha256 `ffee2484…`). It answers that review's findings P-1 to P-9 (its section 4), and the
ACTIVITY_EXECUTION item of my state notes that goes in with P-2. Erratum 13
(`…-r13.md`, sha256 `463570f7…`, 0b-4) was written first and landed first; this one does not
change it. Where this erratum and the earlier text differ, it wins.

**Code lines** are of the tree after 0b-4 landed (2026-12-23 02:07, not yet committed; HEAD
`2ac8a4f1` plus the uncommitted landings). Each cited file with its sha256 prefix:
`blaze_skyframe/src/evaluator.rs` `b96061d6`, `environment.rs` `d3f3c9c3`,
`tests/executor_wiring_test.rs` `95b88d52`, `tests.rs` `213f7aa6`; blaze_util
`concurrent/fork_join_pool.rs` `fb7c3fb2`, `concurrent/abstract_queue_visitor.rs` `038778ab`.
The review's lines were of `3634468a`; I give the new line, not the old.

**Java paths** are relative to `src/main/java/com/google/devtools/build/`. **JDK lines** are of
the JDK 25.0.1 source (`lib/src.zip` of the remote JDK 25 that the upstream test runs fetched
earlier; extracted to `~/.cache/blaze/work/i3/jdk25src/`). The oracle's server runs 25.0.2
(`embedded_tools/jdk/release` of its install base), which ships no source. Cited by line only.

## Where each finding is answered

| Finding | Entry | Due |
| --- | --- | --- |
| P-1 (S3) | G1 | The note and test with my next step that touches evaluator.rs (5-stall) |
| P-2 (S3) | G2 | This text; stage 7's check |
| P-3 (S3) | G3 | This text; item 1 before a 0b step that touches `depend_on_future` |
| P-4 (S3) | G4 | This text; stage 7 |
| P-5 (S3) | G5 | E9's package line before stage 2's gate, the rest before stage 4's |
| P-6 (S4) | G6 | With the rest of N-33's step |
| P-7 (S4) | G7 | With partial reevaluation in the evaluator (stage 0b) |
| P-8 (S4) | G8 | This text; the code doc with my next step that touches evaluator.rs |
| P-9 (S4) | G9 | This text |
| New: two pattern words hit blaze_remote | G2 | This text |

## G1. P-1: why the two passes give no order Java cannot give, case by case

**State.** The two-pass loop landed with 0b-1d: `signal_parents_and_enqueue_if_ready`
(evaluator.rs:6828-6891) collects the pushes of an inline commit (:6834-6838) and makes them in
`finish_inline_signals` (:6894-6902 and on), or leaves the later ones to
`return_to_inline_parent_by_resume` (:4741). F1's PORT note ("Neither gives a run order Java
cannot give, since the two parents go to different deques") is not in the code yet. It goes on
the branch with the reason below. G1 replaces F1's sentence.

**The reason, per case.** Let `P1` come before `P2` in the parents, and let another thread `T2`
make the last signal of `P2` while the committing thread `T1` is between its passes.

1. **Both enqueues push on a deque of a worker of the parent's pool** (`T1` and `T2` are workers
   of that pool, or hold a worker's slot as that worker). They push on two different deques, each
   run by its own thread. Java can give both orders by timing. This is F1's reason, and it holds
   here only.
2. **At least one enqueue is a submission from a thread outside the parent's pool** (for example
   `P1` and `P2` are execution-phase or CPU-heavy keys, and `T1` and `T2` are workers of the
   regular pool). In Blaze both go to the pool's one submission queue
   (fork_join_pool.rs:1695-1720, `submissions` at :1716), taken oldest first. So with the two
   passes `T2` can submit `P2` before `T1` submits `P1`, and a pool of one thread runs `P2`
   first. Java's order of the submissions is fixed: `T1` submits `P1`
   (ParallelEvaluatorContext.java:125-127) before it signals `P2`, and that signal comes before
   `T2`'s last signal of `P2`. But the order of the submissions is not the order of the runs:
   - Every pool of Skyframe's executors is a JDK `ForkJoinPool`: `newNamedPool` and
     `AbstractQueueVisitor.createExecutorService(parallelism, name)` (QuiescingExecutorsImpl.java
     :132-165; AbstractQueueVisitor.java:165-166). The other form, `WorkStealingThreadPoolExecutor`
     with virtual threads, is used only under `--experimental_async_execution` (:157-160), off by
     default.
   - A thread outside the pool submits through `execute` (ForkJoinPool.java:3178) and `poolSubmit`
     (:2614-2626). Its queue is chosen from its own thread-local probe (:2623, `submissionQueue`
     :2569-2611), so two submitting threads normally use two different queues.
   - A worker looks for work by scanning the queues from a random index with a random step
     (`runWorker`, :1975-1986).
   So a worker can find `P2`'s queue before `P1`'s, even when `P1` was submitted first, and Java
   gives both orders. The two passes add no order.
3. **Mixed** (one enqueue on a worker's own deque, the other a submission): two different queues
   in Java and in Blaze; both orders by timing.

The review's other interleavings (an abort between the passes, a later parent made ready while
the inline parent's place is decided, a partial-reevaluation parent, one thread) were found
covered by it; I add nothing to them.

**The note and its test.** The PORT note on the two-pass branch gives these three cases and the
JDK lines above, cited by line only. A test at more than one thread with the parents in a pool of
one thread that the committing thread is not a worker of accepts both orders of `P1` and `P2`
and asserts that both run. Due with my next step that touches evaluator.rs (5-stall), since the
loop has landed.

## G2. P-2: the measurements of the blocking model join section 11

**Section 11's "Blocking requests" item gets** (in addition to F8's `RunBudget`,
`EvaluationContext::max_threads` and `refused_starts`):
- `DEPTH_BELOW` (evaluator.rs:65-69, :4468, :4479, :4806);
- `EvaluatorThreads::inline_depth_peak` (:228-231, :4804-4806) and its getter
  `Evaluator::peak_inline_depth` (:1240-1246);
- `EvaluatorThreads::fresh_threads_started` (:232-235, :4498-4502) and its getter (:1248-1253);
- `EvaluatorThreads::reserve` (:239-258), whose only caller is `RunBudget`;
- the pool's `peak_blocked` (fork_join_pool.rs:264, :514, :589, :639, :972) with its test line
  (fork_join_pool_test.rs:605);
- the measurement record's fields for them (`log_measurements`, evaluator.rs:1255-1290): after
  stage 7 `peak_inline_depth` and `fresh_threads_started` are gone and each pool's field is
  `parallelism:peak_live`;
- `MERGED_EVALUATION_MAX_THREADS` (blaze_sky_top `skyframe_build_view.rs:1392`, its comment at
  :1450, its use at :1459; its owner edits it in stage 7);
- outside `crates/`, which the check does not read: `scripts/skyframe/par-probe` (its usage text
  at :9 and its parse of the record at :47-48). Stage 7 edits it to the record's new fields.
- the pool's activity count of the execution pool (`ACTIVITY_EXECUTION`, the
  `InputDiscoveryState` item of my notes): if it still counts parked threads of the blocking
  engine at stage 7, it is listed with the rest; stage 7 reads it by hand.

**The pattern gets one line:**

```
DEPTH_BELOW|inline_depth|fresh_threads_started|peak_blocked|MAX_THREADS|blocking form|
```

(`blocking form` is G3's.) With F8's line (`RunBudget|max_threads|refused_starts|`).

**New: two words of the pattern hit code that is not the engine's.** At this tree:
- `max_threads` (F8) hits blaze_remote `src/util/scoped_executor.rs` (8 lines: its own pool's
  bound, a field of that executor);
- `blocking form` (this entry) hits blaze_remote `src/remote_execution_cache.rs:168` (a note on
  `downloadIfRemote`).
Neither is removed by stage 7. The check stays "no match in `crates/`" for every other word; for
these two, stage 7 lists the hits in blaze_remote and reads them by hand, as section 11 already
does for `Batch` and `Wake`. Any hit of either word in another crate fails the check.

**Section 9.** E1's replacement paragraph (erratum 10 :46-53) gets one sentence at its end: "The
inline depth's reading (peak, fresh threads started) ends with stage 7, which deletes the inline
computation; from then on the record holds `peak_threads` and the pools' `parallelism:peak_live`."
G8 gives the rest of that paragraph's wording.

## G3. P-3: the blocking form of `depend_on_future`

`Environment::depend_on_future` (environment.rs:580-613) has two forms:
- in normal evaluation, the calling thread waits for the future in
  `managed_block(false, …)` (:591-613, the block at :600-611): not forced, no park in the activity account, no deque
  record; its note (:562-572) says stage 0b brings Java's form;
- during error bubbling, Java's form: the future is recorded as an external dep and
  `values_missing()` turns true (:587-590).

Java: AbstractSkyFunctionEnvironment.java:105-115; the node is enqueued again from the thread
that completes the futures (NodeEntryVisitor.java:152-171).

1. **0b brings Java's form for a restartable function only** (r9 :388): its function returns null
   with the futures recorded as external deps, and runs again when they are done.
2. **A blocking function keeps today's wait until stage 7**: it returns from the wait through
   `end_block`, with no resume task. No product function calls it: outside blaze_skyframe and the
   visitor's own `depend_on_future` (a different method, blaze_util `quiescing_executor.rs:50`),
   `grep -rln depend_on_future crates --include=*.rs` finds no caller at this tree. The action
   functions that will use it become restartable in stage 5a (r9 :465, :551, :569) and use
   Java's form from then on.
3. **Section 11's "Blocking requests" item gets** "the blocking form of `depend_on_future`: the
   wait in environment.rs (:591-613) and its note (:562-572), the skip comments that cite it
   (evaluator.rs:559, :4127, :4177, :4982), lib.rs :99-100 and :177-179, and its test
   (parallel_evaluator_test.rs:2553 and on)". The pattern gets `blocking form|` (G2).
4. **r9 section 10.1 (:1394-1397)** no longer holds as written: `get_state` (environment.rs:550)
   and `add_external_dep` (abstract_in_memory_node_entry.rs:208) are ported;
   `depend_on_future` has its blocking form (item 2); `registerDependencies` is skipped at the pin
   (environment.rs:157, docs/not-ported.md). Of 10.1's list only the restart form of
   `depend_on_future` waits for stage 0b.

## G4. P-4: how stage 7 runs the tests of the thread cap

Both stage-7 tests set `max_threads: 1`: `batch_slots_run_in_parallel_when_the_thread_cap_is_spent`
(executor_wiring_test.rs:803, the setting at :841) and
`execution_phase_keys_of_a_batch_run_in_parallel_when_the_thread_cap_is_spent` (:864, setting at
:911). Stage 7 removes the `max_threads` line of each and un-ignores it. Each then asserts that a
batch's keys run on the pool's `parallelism` threads, which is Java's property (the keys are
enqueued, each a task of its pool). Their names lose "when_the_thread_cap_is_spent". (The
review's recommendation; root may rule otherwise.)

The stage-5 test `a_shared_keys_batch_runs_in_parallel_behind_handed_off_keys_that_wait_for_it`
(:961) sets `max_threads: ROOTS + 1` (:1036). Its un-ignore in stage 5 keeps that line; stage 7
removes it.

The other sites that set the cap are edited in stage 7 (the line removed, the test kept where it
judges something else, deleted where the cap is all it judges): executor_wiring_test.rs:108,
:199, :243; tests.rs:1997; stall_gate_test.rs:830. All of them are Blaze-only tests with no JUnit
counterpart, so no Java test is lost either way.

## G5. P-5: N-35 is mine

F7's line "Not mine: root gave it to the server thread" was wrong. Root's entry
`docs/decisions.md` 2026-12-22 17:31 (the N-35 item under it) says that N-35 stays with the
engine owner until erratum 12 says what it needs from another crate.

**What N-35 needs from another crate: nothing.** It needs:
- a tool under `scripts/skyframe/` (mine) that runs the oracle on a copy of E9's probe workspace
  (copied from `~/.cache/blaze/work/debugger-fix/probe-pa/` into
  `~/.cache/blaze/work/i3/n35/`, since that directory is another owner's and may be deleted) ten
  times at `--jobs=4`, and counts the four profile event names per repository and per package,
  from each run's `command.profile.gz`;
- the same counts from Blaze's profile, which the profiler already writes (no change to it);
- the probe rules (`--max_idle_secs=60`, one workspace and output base per side, shutdown after).

**E9's acceptance sentence** (erratum 10 :230-234) is not final until the counts are in an
erratum: each fixed count from the ten runs, given as its range where it moves, with the
repository or package it belongs to, and the tool's command. Due as the r10 review set it: the
package line before stage 2's gate, the rest before stage 4's. It holds neither 0b nor 5-stall.

## G6. P-6: a failed start from `execute` or `push_own` goes to the visitor's catch

F5's `execute` entry is corrected:
- `execute` (fork_join_pool.rs:1695-1720) queues the task and raises `queued` (:1716-1717), or
  pushes on its own deque through `push_own` (:1703-1706, :883-887), before `signal_work`
  (:1719, :886). After a failed start the task stays queued. Nothing is to be restored, but
  "raises no count before the start" is not what the lines do.
- The evaluator submits through the visitor (evaluator.rs:2991-2994 →
  multi_executor_queue_visitor.rs:261 and on → abstract_queue_visitor.rs:395-427,
  `execute_with_executor_service`). The visitor catches what `execute` throws when the runnable
  did not run and records it (:420-426, then `record_error` :483-495). Java:
  lib/concurrent/AbstractQueueVisitor.java:321-341 and `recordError` :382-395.
- So N-33's step adds no second handler (`note_crash`) on this path; one failure would be
  reported twice. Its test asserts that a failed start out of `execute` reaches the visitor's
  `record_error` once.

**What has landed of N-33 since erratum 11:** `add_worker` restores its counts and panics with
Java's `OutOfMemoryError` (fork_join_pool.rs:1236-1284); `begin_block` catches a failed start and
restores the counts as before the block (:930-934, :1002-1010 and on); `worker_exit` hands it to
the uncaught-exception handler (:1638-1648). Still owed: `apply`'s catch around
`ensure_worker_for_queued_tasks` (evaluator.rs:3129-3142).

Two smaller points of the same entry:
- `apply` is also reached from `thread_exited` (evaluator.rs:3046-3060), from
  `CountedTask::drop` (:429-440) and `ThreadExit::drop` (:412-416), and so inside a destructor.
  The catch in `apply` covers these too.
- `apply`'s first arm (`submit_root_task`, :3130-3132) reaches `execute`, the sixth place again;
  it goes to the visitor's catch like any submission.

The six places of F5's table are complete (the review found no seventh). At this tree they are
reached through `add_worker`'s two callers, `ensure_worker_for_queued_tasks` (:577) and
`signal_work_locked` (:919).

## G7. P-7: Java's condition is `evaluationRequired || parent.supportsPartialReevaluation()`

ParallelEvaluatorContext.java:126 enqueues a parent that supports partial reevaluation at every
signal (NodeEntryVisitor.java:205-226, `enqueuePartialReevaluation`). Today the loop enqueues only
when evaluation is required and says so (evaluator.rs:6857-6858, "not ported in the evaluator").
When partial reevaluation comes to the evaluator (stage 0b, r9 :388), both the immediate enqueue
and the collected pushes of an inline commit use :126's condition; the first pass records such a
parent too. F1's and E4's "enqueue it if it became ready" read "enqueue it if it became ready or
supports partial reevaluation".

## G8. P-8: wording

- F2's "a gate reads the last record of the clean build, which is also its highest" becomes "a
  gate reads the highest of the clean build's records". The counters are new with each evaluator
  (an evaluator made again within one build starts from 0). The doc of `log_measurements`
  (evaluator.rs:1255-1257) gets the same words with my next step that touches evaluator.rs.
- The record's ` pools=[...]` field is "since the pool was made" (:1262-1264), another lifetime
  than the three values, which are "since the evaluator was made".
- "the number of frames past `max_inline_depth`" (erratum 10 :48) and "frames past 32" (r9 :946,
  :1155, and r9 :1342-1345, which erratum 10 replaced) become "the fresh threads started past
  `max_inline_depth` (`fresh_threads_started`)".
- E1's "If the peak depth stays under 32, the results say that no corpus build reached a frame on
  a held slot" (erratum 10 :40-42, :52-53) becomes: "If `fresh_threads_started` is 0 on every
  corpus project, the results say that no corpus build reached a frame on a held slot." A peak of
  exactly 32 starts no fresh thread (evaluator.rs:4537: a fresh thread is used when the depth is
  at least `max_inline_depth`, before the key is pushed), so the counter, not the peak, is the
  test.

## G9. P-9: cites

- F2's `tests.rs:2057` is the test's doc. The test is `inline_depth_is_measured_across_fresh_threads`,
  tests.rs:2060-2073 at this tree (asserts at :2070-2071).
- F8's `executor_wiring_test.rs:802`, `:863`, `:960` are the `#[ignore]` lines. The functions are
  `:803`, `:864`, `:961`; the PORT notes are `:799-800`, `:861` and `:957-958`.
- NodeEntryVisitor.java: `enqueueing` is `:240`.
