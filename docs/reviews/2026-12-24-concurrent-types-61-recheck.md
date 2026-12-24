# Re-check: the concurrent types of I3 after the fixes for the STOP at checkpoint 61

- Reviewer role: "concurrent types", the same role as
  `docs/reviews/2026-12-24-concurrent-types-61.md` (STOP bound to `fdc9c48f`, blocking B-1 and
  B-2, non-blocking F-3 to F-7). This is the re-check of that STOP.
- Read: the working tree (the fixes are landed and not committed; `HEAD` is `f7c04dad`), with
  `git diff fdc9c48f -- crates/blaze_util/src/concurrent/` for what changed.
- Started 2026-12-24 04:25:21 MST, report written from 04:29:22 MST (both from `date`).
- No Cargo, no build, no server, no subagent, no git index command, no edit other than this
  file. No JDK or Guava source was opened. What I say of a JDK or Guava class is its documented
  contract as I know it, the owner's records, and Bazel's use of it at the pin. The JDK line
  numbers the code cites are the owner's; I could not check one of them.

## Verdict

**PASS, bound to these sha256 sums of the tree files** (each checked before I read; all twelve
equal the sums root gave):

| File (`crates/blaze_util/src/concurrent/`) | sha256 |
|---|---|
| `thread_pool_executor.rs` | `5678e3a58baa0e6cc988c8304314d1daf710e6ed3fa91b9b589c8e97d2ce7d64` |
| `thread_pool_executor_test.rs` | `144e4740889d02e755cef1741780c9a0067f7f64260ab9e77dca3cba1eef723d` |
| `direct_executor_service.rs` | `f1eb2090f9ce3c8b6db705af44fab45c788e46155fc27425830d18044584d9d9` |
| `direct_executor_service_test.rs` | `cd2bfa3b586058674d462fb55bc521ac446ac3b34f859cbe8d970ee529d9e5b6` |
| `thread_local_random.rs` | `fd5e2a789f60bf344083bb5cacd39e8bc7b34a86e07562872e852da3341d5e2b` |
| `future_task.rs` | `1b81255d82e9f22e45fead8a7a54e63905b007271dd5220c317f1134b7f6ef66` |
| `thread_per_task_executor.rs` | `37ba0df0ac771c51e81e0cc611f66c4a6e5112cf5c07fa1ba0091189ccec94d9` |
| `thread_per_task_executor_test.rs` | `c00f044d1ba719978ebdafc98b0db8082c05b11e68a241566391a300a2234f5a` |
| `synchronous_queue.rs` (unchanged) | `890138eb814756e16f72cab9851ff3cac8f0ddbdc595021ed48155934947f6c6` |
| `executor_util.rs` (unchanged) | `61dce35866dfef9b3446d907466634545d616cea78f4670bb868b62b8b627c66` |
| `interruptible_wait.rs` (unchanged) | `f40fd8fea181637576a657d292ba0cc7fe595a3a0b7cf47fe3dfd45c390a71eb` |
| `executor.rs` (unchanged) | `1093877f58d1a47a178f98e7717f0963da388280c6df2ed5a04bf2f8707f2e6b` |

The four "unchanged" files have no hunk in the diff against `fdc9c48f`. Also equal to what root
named: `REMAINING.md` `14bf09f8…`, `record-names.txt` `8c07264b…`, and the six run logs (sums in
the table of part 7).

Not in the bound set, and changed since `fdc9c48f` in the same directory:
`abstract_queue_visitor.rs` and `abstract_queue_visitor_test.rs` (another step: a note in
`Saved::rethrow` and a new `await_no_remaining_tasks`). I did not review them; see N-7.

| First-report finding | State |
|---|---|
| B-1 (blocking) | **closed** |
| B-2 (blocking) | **closed**; what is left is REMAINING row 17 (N-1) |
| F-3 | **closed** in the code; its race test stays owed (REMAINING row 52) |
| F-4 | **closed: my finding was wrong for the pinned runtime**; the record shows it, the notes say only what the record says |
| F-5 | **narrowed**: fixed for `shutdown_now`; the idle-worker sites are right as they stand (part 5) |
| F-6 | **closed** (one sub-case listed, N-4) |
| F-7 | **closed** |

No blocking finding. Non-blocking list: N-1 to N-8 in part 8.

## 1. B-1: the wake-up of a thread left in an untimed `take`

`Pool::try_terminate` (`thread_pool_executor.rs:670-693`) now, when the pool is shut down with
an empty queue (or stopped) and threads still count, looks at the first worker and interrupts it
if its handle is set, its status is not set, and its `running` lock is free. Its callers:
`worker_exit` (:631), `shutdown` (:768), `shutdown_now` (:796), `add_worker`'s failed start
(:525).

Why every waiting thread is reached:

- A thread that leaves always goes through `worker_exit`, which removes it from `workers`
  (:630) and then calls `try_terminate` (:631). So "first" is always a thread still there.
- The first remaining thread is in one of four states, and each ends in its own exit, which
  calls `try_terminate` again:
  - waiting in `take` or `poll`: interrupted; the wait throws, `get_task` reads `Shutdown` and
    an empty queue under the lock (:589-594) and returns `None`;
  - between `get_task`'s unlock and its wait: the status is set and every queue wait reads it
    on entry (first report, "Idle wake-up of a pool thread"; `interruptible_wait.rs:75-79`);
  - running a task (lock held) or already interrupted: skipped; it reads the state when its
    task ends, or its wait throws;
  - started, handle not yet set (:535): skipped; it reads the state under the lock before its
    first wait, or runs its first task and then does.
- So the wake passes down the list one thread at a time. The pool cannot stay with all threads
  in `take`, an empty queue and `Shutdown`: the queue is only emptied by a worker (which later
  leaves and calls `try_terminate`), by `shutdown_now`, or it was empty at `shutdown`, which
  interrupts every idle thread itself (:767).

The paths root named:

| Path | Result |
|---|---|
| Queue emptied by another worker (the first report's steps 1-5) | the winner's exit interrupts the loser; with several losers each exit wakes the next |
| Idle threads interrupted by `shutdown` with one task queued, all `take` again, one wins | same |
| `shutdown_now` | state `Stop` under the lock, queue drained, every started thread interrupted after the unlock (:788-800); a thread not yet started reads `Stop` at :589 |
| A worker that exits by a task's throw | `worker_exit(.., true)`: one decrement (:627-629), `try_terminate`, and no replacement once the queue is empty (`add_worker` :496-500) |
| Core threads without a time limit (`take`) | the case above |
| Core threads with a time limit, or threads above the core size (`poll`) | the interrupt ends the `poll` at once; without it the keep-alive time did (as before) |
| A `SynchronousQueue` | `is_empty` is always true; every thread leaves at its next look (as before) |

Checked for new faults in the fix:

- **Lost wake-up:** none found. The interrupt sets the status before it reads the listeners
  (`thread_interrupt.rs:115-135`), and the waiter reads the status under the queue's lock before
  each wait (`interruptible_wait.rs:75-79`).
- **Double count:** a thread stops counting in exactly one place: `get_task` when it returns
  `None` (:592, :602), or `worker_exit` when it died (:627-629). `try_terminate` changes no
  count.
- **Lock order:** `try_terminate` interrupts with the pool's lock held. The target's `running`
  lock is free, so the only listener it can have is its queue wait's, which takes the queue's
  lock: pool, then queue, the order `execute` (:739) and `get_task` (:590) already use. No queue
  method takes the pool's lock. A caller that is itself a worker (a task calling `shutdown`)
  holds its own `running` lock, so `try_lock` fails and it does not interrupt itself here.
- **`shutdown_now` after the move:** the interrupts go out after `try_terminate` and the unlock.
  A thread that looks at the state in between ends (`Stop`), and a task that starts in between
  starts interrupted (:553-555). A second interrupt of the same task is possible; in Java the
  same two sources (the worker's own check and `interruptWorkers`) can both fire.

**The test.** `blaze_only_shutdown_wakes_a_thread_left_waiting_in_take_after_another_took_the_
last_task` (`thread_pool_executor_test.rs:611-666`) builds the first report's case with a gated
queue and no sleep. The held run's log (`20261224-030842-3689680.log`, `cc27dea7…`) shows
`running 1 test`, that test `FAILED` at `:659` with "the pool did not terminate within 10 s
after its last task", `0 passed; 1 failed; … finished in 10.00s`. The log holds Cargo's output
only; that the source file was the old one in that run is the owner's account
(`b1red-result-itemB-instr-2026-12-24.md`), and it agrees with my reading of the old code. The
landing log (`20261224-032925-3864107.log`, `75062fb5…`) shows the test `ok` in a run of 147.

## 2. B-2: the thread-name format

`NameFormatThreadFactory::new` (`thread_pool_executor.rs:138-168`):

- no `%`: accepted; `new_thread_name` (:172-176) returns the text for every thread
  (`replacen` finds nothing). Record line 36: `tree-deleter,tree-deleter,tree-deleter`.
- one `%d` and no other `%`: the count from 0. Record line 37: `x 0,x 1,x 2`.
- anything else with a `%`: `unreachable!` (:159-162).

The record lines come from Guava's real `ThreadFactoryBuilder` (`ConcurrentRecord.java:436-445`),
and the test (`:710-717`) expects exactly those two lines.

**Sites in the Blaze tree that pass a format** (bare-name grep of `NameFormatThreadFactory`
over `crates/`), outside tests:

| Site | Format | Java |
|---|---|---|
| `blaze_util` `executor_util.rs:58` | `"{name} %d"` | `ExecutorUtil.java:114` |
| `blaze_util` `abstract_queue_visitor.rs:300` | `"{pool_name} %d"` | `AbstractQueueVisitor.java:161` |
| `blaze_query` `label_visitor.rs:266` | `"LabelVisitor %d"` | `LabelVisitor.java:256` |
| `blaze_rules` `includescanning/mod.rs:167` | `"Include scanner %d"` | `IncludeScanningModule.java:343` |

Test sites: `thread_pool_executor_test.rs:131`, `:333`, `:711`, `:714`. The names that reach the
two variable sites in Blaze are literals with no `%` (`new_slack_pool(…, "Include scanner")`,
`"guard test"`; the visitors' pool names).

**At the pin:** `grep setNameFormat` over `src/main/java` gives 29 lines; I compared them with
the 29 the comment at :143-158 names and they are the same set. 28 hold one `%d`, one
(`AsynchronousTreeDeleter.java:63`) none. Four have a variable part: the pool name
(`AbstractQueueVisitor.java:161`), `name` (`ExecutorUtil.java:114`, one caller,
`IncludeScanningModule.java:346`, a literal), `THREAD_NAME` (`LabelVisitor.java:232`, a literal),
and `bepTransport.name()` (`BuildEventServiceModule.java:600`: "Build Event Service" or a class's
simple name). I found no pool name with a `%`; I did not follow every caller of every
`AbstractQueueVisitor` constructor to its literal. So no caller at the pin reaches the
`unreachable!` as far as I read.

**What is left:** a format Guava accepts and Blaze refuses (`%s`, `%%`, `%05d`, two `%d`). It
fails loudly. That is REMAINING row 17 (G-2 arm 2, S3 by the engine review of checkpoint 59),
and it stays open; see N-1.

## 3. F-3, F-4, F-6, F-7 and F-5

**F-3 (closed).** `future_task.rs`: `cancel(true)` sets `interrupting` with the outcome under
the lock (:135-140), interrupts without the lock (:146-148), clears it under the lock (:149) and
signals. `run` clears `runner` and, while `interrupting` is set, waits without ending on an
interrupt (:118-121); `wait_while_uninterruptibly` sets the status again on return
(`interruptible_wait.rs:111-113`). So `run` does not return before the interrupt has arrived, and
the worker clears it before the next task (`thread_pool_executor.rs:550`). No lost wake-up: the
flag is cleared under the lock the waiter holds when it reads it. A task that cancels its own
future does not wait on itself (the flag is clear again before `run` reaches :118). The race
itself has no test (row 52, with the owner's reason); the two tests added are guards. See N-2.

**F-7 (closed).** `run` returns when a runner is set (:95). The `expect` left at :99-101 guards
a state that cannot arise: a pending future with no runner has not run, so it holds its task.

**F-4 (closed; I was wrong).** I wrote that the JDK's thread-bound future takes its thread out
of the executor at the cancel. Record lines 38-39, on Java 25.0.2 with platform and with virtual
threads, show the opposite: after `cancel(true)` and `shutdown()`, with the body still running,
`isTerminated=false`, `awaitTermination(0)=false`, `awaitTermination(100ms)=false`, and `true`
once the body ended. The probe (`ConcurrentRecord.java:452-489`) measures what it says. Bazel's
comment at `StarlarkBaseExternalContext.java:231-236` describes a behaviour this runtime does not
show. Blaze already did what the record shows, so nothing was to port. The two notes
(`thread_per_task_executor.rs:19-23`, `future_task.rs:14-18`) state the recorded fact and cite
the record; the JDK line numbers in them I did not check. The test
(`thread_per_task_executor_test.rs:246-295`) asserts the record's cells one by one for both
factories and releases the body by a latch.

**F-6 (closed).** Both `await_termination`s answer true when terminated and false when the limit
is used up before any wait (`thread_pool_executor.rs:818-823`,
`direct_executor_service.rs:124-131`), so a zero limit does not look at the interrupt. That is
both Java methods as I know them. The two tests are marked not oracle-checked and were red in
the held run (`20261224-041744-1693245.log`: both `FAILED`, "got None"). See N-4.

**F-5 (narrowed).** Fixed for `shutdown_now`: the handles are collected under the lock and the
interrupts sent after the unlock (:788-800), with a PORT note that says where and why it differs
from Java. That removes the one hazard I named: a task of the pool waiting in the pool's own
`await_termination`, whose listener takes the pool's lock. The owner's reason for leaving the
other sites is sound: they interrupt only threads whose `running` lock is free, such a thread has
no listener but its queue wait's, and Java holds its main lock at the same places. What is left
is not reachable from Bazel's code at the pin: a listener is a Blaze construct, and the only one
an idle worker has is this module's own.

## 4. New faults the fixes could have brought in

- **Wrong on valid input:** none found in the changed lines.
- **`unreachable!` / `panic!` / `expect` on a path Java supports:** one `expect` was added in
  the diff (`future_task.rs:101`), an invariant (above). The `unreachable!` at
  `thread_pool_executor.rs:159` is narrower than before, not new (N-1).
- **Expectations from Blaze:** none. By test:

| Test | Source of the expectation |
|---|---|
| name formats | `record-names.txt` 36-37, exact |
| constructor messages | `record-misc.txt` 23-24, exact after Blaze's class prefix |
| abort-policy message while shutting down | `record.txt` 4, with Blaze's two identity-free names (as the existing PORT note says) |
| single-thread pool, next task's status | `record-interrupt.txt` 12-13 (`sameThread=true`, `isInterrupted=false`) |
| cancelled task keeps the executor | `record-names.txt` 38-39, cell by cell |
| B-1's test, the two zero-limit tests, run-on-running, self-cancel | Java lines the owner cites; no record; each is marked so or says which lines. They agree with the contract as I know it |

- **Timing:** no new sleep stands for an event. The one timed negative wait
  (`awaitTermination(100ms)=false`) cannot race: the body ends only on the test's latch.

## 5. The idle-worker sites of REMAINING row 46

| Site | Called from | Right as it stands? |
|---|---|---|
| `interrupt_idle_workers` (:656-664) | `allow_core_thread_time_out` (:367), `set_core_pool_size` (:414), `set_maximum_pool_size` (:449), `shutdown` (:767) | **yes.** Under the pool's lock, as Java. Each target's `running` lock is held for the interrupt, so it runs no task; its only listener is the queue's; order pool, then queue |
| the one-thread wake in `try_terminate` (:682-688) | `worker_exit` (:631), `shutdown` (:768), `shutdown_now` (:796), `add_worker`'s failed start (:525) | **yes**, for the same reason. In `shutdown_now` the wake is still under the lock while the full round is after it; the target is idle, so the hazard of F-5 does not apply |

Moving them after the unlock would buy nothing I can name and would add a path where a wake is
carried out of each caller. Row 46 can be closed with that sentence in it.

## 6. Markers

- **Changed lines:** `try_terminate` has one marker on its declaration (:669) and prose for
  `interruptIdleWorkers`; `await_termination` got one (:812); `FutureTask::run` keeps one
  (`future_task.rs:90`) and has prose for the helper. The new tests and the two module notes
  cite Java in prose only. No marker was added anywhere else.
- **Not changed by these steps, same pattern root had the owner recut twice** (N-5): several
  functions carry two or three marker lines, one per Java method folded into them:
  `thread_pool_executor.rs:461-462`, `:468-469`, `:771-773`; `future_task.rs:169-171`;
  `thread_per_task_executor.rs:53-54`, `:155-156`, `:265-266`, `:283-284`. `shutdown`
  (`thread_pool_executor.rs:760`) and `get_active_count` (:390) have none.
- That a cited line is the declaring line of its method I could not check.

## 7. Run logs read

| Log (`~/.cache/blaze/work/try-swap-test/`) | sha256 | What it shows |
|---|---|---|
| `20261224-030842-3689680.log` | `cc27dea7…` | B-1 held: 1 test, FAILED after 10.00 s |
| `20261224-032925-3864107.log` | `75062fb5…` | B-1 landed: 147 passed, 0 failed |
| `20261224-040645-1286853.log` | `93b5a9a9…` | F3+F7 landed: 149 passed, 0 failed |
| `20261224-041744-1693245.log` | `81ce6f51…` | B2+F held: 2 passed, 4 failed, the four the owner names; the two panics in `src` are at the old lines :143 and :308 |
| `20261224-042100-1783617.log` | `87ac8a7b…` | B2+F landed: 155 passed, 0 failed |
| `20261224-042347-1802282.log` | `a2360ddf…` | F-4 landed: 156 passed, 0 failed |

All six sums equal the owner's. Each landing run is the `concurrent::` filter of `blaze_util`'s
lib tests, not a full run. I read result lines and the named tests, not every line.

## 8. Non-blocking list

- **N-1 (S3, open as REMAINING row 17).** The formats Guava accepts and Blaze refuses end in
  `unreachable!`, where AGENTS.md asks `unported!` for what is not ported. No caller at the pin
  reaches it. Row 43 of REMAINING says B-2 "closes G-2 arm 2 (row 17)"; it narrows it. Row 17
  should stay and say so.
- **N-2 (S4).** `FutureTask::cancel` clears `interrupting` only if `runner.interrupt()` returns
  (`future_task.rs:146-149`). An interrupt listener that panics on the cancelling thread leaves
  the flag set and the runner in a wait nothing ends. A guard that clears on unwind would match
  Java, which, as I know the method, resets the state in a `finally`. No such listener is known.
- **N-3 (S2 candidate, not settled, not from these fixes).** A thread-per-task future cancelled
  before its thread reaches `run`: in Blaze `FutureTask::run` returns at once
  (`future_task.rs:95`) and the body never runs; `cancel(true)` finds no runner and interrupts
  nobody. As I remember the JDK's thread-bound future, its `run` does not look at the
  cancellation, so the body runs with the thread interrupted. I had no source open and no record
  line covers it. `StarlarkBaseExternalContext.java:626` cancels with `true` and can do so right
  after the submit. Wanted: one case in the record tool (cancel before the body starts: did the
  body run, was its thread interrupted), then a row or a note. My first report should have
  listed this.
- **N-4 (S4).** `await_termination` with a positive limit so short that it is already past at
  the check (:821, `direct_executor_service.rs:129`) answers false with the interrupt set, where
  Java would enter the wait and throw. Only limits of a few nanoseconds.
- **N-5 (S4).** The marker lines of part 6: root's rule (one marker, on the declaration) is not
  yet applied to the older functions of these files.
- **N-6 (S4).** `thread_pool_executor.rs:5` and every marker say JDK 25.0.1 for the lines read;
  the records are of 25.0.2. Worth one sentence in the module note.
- **N-7 (S4, another step's file).** `abstract_queue_visitor.rs`, in the doc of
  `await_no_remaining_tasks`, cites `thread_pool_executor.rs:695-699` for "queues the runnable
  and then panics when it cannot start a worker". After B2+F that code is at :739-743 (`execute`)
  with the panic at :526 (`add_worker`). For that file's owner, through root.
- **N-8 (carried over).** Row 52: F-3's race has no test. The first report's missing tests for
  `record.txt` line 4 and `record-interrupt.txt` lines 12-13 are now there.

## 9. What I did not check

- Any JDK or Guava source: the cited line numbers, whether a cited line is a declaring line,
  and the owner's scan for copied wording.
- That the tests pass today: I ran nothing; the logs are the evidence, and they are focused
  runs.
- That the held runs used the old source files, beyond the owner's account and the old line
  numbers in the B2+F held log.
- `abstract_queue_visitor.rs` and its test (changed since `fdc9c48f`, not in the bound set);
  `blocking_queue.rs`, `fork_join_pool.rs`, `thread_interrupt.rs` beyond the lines named above;
  `count_down_latch.rs`.
- Lines 1-35 of `record-names.txt` against the four older record files.
- Every caller of every `AbstractQueueVisitor` constructor at the pin for a pool name with a
  `%` (I found none in the callers I read).
- N-3's Java side.
