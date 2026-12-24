# Review: the concurrent types of I3 at checkpoint 61

- Commit read: `fdc9c48f` (every line cited below is of `git show fdc9c48f:<path>`).
- Reviewer role: focused read-only review of the files the engine-and-execution review of
  checkpoint 61 did not read line by line (`docs/reviews/2026-12-24-engine-exec-61.md`, "What I
  read, skimmed, and did not read", and its part D).
- Started 2026-12-24 02:00:13 MST, report written from 02:07:20 MST (both from `date`).
- No Cargo, no Bazel, no Blaze, no oracle, no network, no subagent. No JDK or Guava source was
  opened; what I say of a JDK or Guava class is its documented contract as I know it, the owner's
  records, and Bazel's use of the class at the pin.

## Verdict

**STOP, bound to `fdc9c48f`.** Blocking findings:

- **B-1** `thread_pool_executor.rs:642-649` with `:557-594`, `:598-605`, `:716-725`: after
  `shutdown()`, a thread that waits in an untimed `take` is never woken once the queue has been
  emptied by another thread, so the pool does not terminate and `awaitTermination` hangs.
- **B-2** `thread_pool_executor.rs:136-144`: a thread-name format with no `%d` is an
  `unreachable!`; Bazel passes one at the pin (`AsynchronousTreeDeleter.java:63`), and the note
  does not name every site of the commit that passes a format.

Everything else is listed, not blocking.

## What I read

- **Whole, at `fdc9c48f`:** `crates/blaze_util/src/concurrent/` `synchronous_queue.rs` (454, with
  its tests), `thread_per_task_executor.rs` (352), `future_task.rs` (180),
  `direct_executor_service.rs` (134), `thread_pool_executor.rs` (771), `executor_util.rs` (91),
  `interruptible_wait.rs` (127), `executor.rs` (80), and the test files
  `thread_pool_executor_test.rs` (552), `thread_per_task_executor_test.rs` (236),
  `direct_executor_service_test.rs` (95), `executor_util_test.rs` (260). `future_task.rs`,
  `interruptible_wait.rs` have no test file of their own. No file under
  `crates/blaze_util/tests/` names any of these types (grep).
- **In part, for what the seven files call:** `blocking_queue.rs:1-330` (the trait, `Elements`,
  `LinkedBlockingQueue`), `fork_join_pool.rs:1085-1165` (`managed_block`) and `:698-706`,
  `thread_interrupt.rs:1-260`, `abstract_queue_visitor.rs:270-305` and `:664-720`,
  `blaze_query` `label_visitor.rs:250-275`.
- **Records:** the four files of `~/.cache/blaze/work/i3/java-concurrent-record/` whole, by
  their printed lines. Their sums begin `9315013a` (record.txt), `ff644027` (record-direct.txt),
  `207a82d3` (record-interrupt.txt), `05dee4da` (record-misc.txt); the first three are the
  prefixes the source files cite.
- **Bazel at the pin:** `ExecutorUtil.java:30-120`, the eleven `newThreadPerTaskExecutor` sites
  and what each does with its executor, the five `invokeAll` / `invokeAny` sites, the
  `setNameFormat` arguments.
- **Not read:** the working tree; the probe classes under `classes/` (binary); the record
  `~/.cache/blaze/work/remote-9/jdk-thread-per-task/record.txt` that
  `thread_per_task_executor_test.rs` cites for its first four tests (it is outside the records my
  task names, so those four expectations are **not checked against their record**);
  `~/.cache/blaze/work/i3/REMAINING.md` beyond rows 33-36; the rest of `fork_join_pool.rs` and
  `abstract_queue_visitor.rs`; the JDK and Guava.
- **Not settled by reading:** that an untimed wait of `SynchronousQueue` blocks through
  `ForkJoinPool.managedBlock` and a timed one does not (`synchronous_queue.rs:110-114`); no
  record line shows it and I had no source open.

## Part 1. Correctness as concurrent code

### B-1 (blocking; S1 by the class's contract, masked by the two callers of the commit)

`ThreadPoolExecutor::shutdown` (`thread_pool_executor.rs:716-725`) interrupts the idle threads
once. `Pool::try_terminate` (`:642-649`) only looks at the counts; it wakes no thread.
`Pool::worker_exit` (`:598-625`) calls it and nothing else that wakes a waiting thread.

`Pool::get_task` (`:557-594`) decides under the pool's lock and then waits without it:

1. Pool of two core threads on a `LinkedBlockingQueue`, no core time-out (so `timed` is false).
   Both threads run a task; one task is queued. `shutdown()` runs: no thread is idle, so nobody
   is interrupted (`:630-638`).
2. Both threads end their tasks. Each enters `get_task`, reads `Shutdown` and a queue that is
   not empty (`:563-565`), and goes to `self.queue.take()` (`:585`).
3. One thread gets the task. The other waits in `take` (`blocking_queue.rs:164-166`,
   `wait_untimed`) on an empty queue.
4. The first thread ends its task, sees `Shutdown` and an empty queue, leaves; `worker_exit`
   calls `try_terminate`, which finds `worker_count == 1` and returns.
5. Nothing interrupts the waiting thread again. `run_state` stays `Shutdown`,
   `await_termination(None)` (`:758-766`) never returns, and
   `executor_util.rs:78-89` loops for ever.

The same holds for step 2 with idle threads: an idle thread interrupted by `shutdown` while one
task is in the queue checks the queue (not empty), calls `take` again, and loses the task to
another thread.

The JDK class avoids this: `ThreadPoolExecutor.tryTerminate`, when the pool may terminate but
threads still count, interrupts one idle thread, and every leaving thread goes through it
(`processWorkerExit`), so the shutdown reaches the waiting threads one after another. That step
is not in the port and not in a note; the module note says the opposite ("once the queue is
empty every thread ends and the pool is terminated", `:25-27`).

With a timed wait the thread ends after the keep-alive time instead (a delay of the keep-alive
time, not a hang).

Reach at `fdc9c48f`: the class has two users outside tests. `AbstractQueueVisitor`
(`abstract_queue_visitor.rs:291`) shuts its pool down only after its count of remaining tasks
is zero (`:684-703`, `:710`), so the queue is empty and every thread is idle or about to read
the state; `LabelVisitor` (`label_visitor.rs:261`, one thread) cannot race with itself. A pool
on a `SynchronousQueue` (the slack pool of the staged step) is not hit either: its `isEmpty` is
always true, so a thread leaves at its next look. So no caller of the commit hangs. It blocks
all the same: it is a hang on valid input of a public type, stated as ported, and the next rows
for this file (REMAINING.md row 34: `Executors.newFixedThreadPool` with `invokeAll`, then
`shutdown`) are exactly the pattern. No test has two threads, a queued task and `shutdown`
(the one test that shuts down with queued tasks, `thread_pool_executor_test.rs:304-312`, has one
thread).

### B-2 is in part 4.

### F-3 (S2): `cancel(true)` can interrupt the next task of a pool thread

`FutureTask::cancel` (`future_task.rs:110-127`) marks the future cancelled under its lock, reads
`runner`, releases the lock, and interrupts afterwards (`:121-124`). `FutureTask::run`
(`:82-104`) clears `runner` under the lock and returns whether or not a cancel is between its
unlock and its interrupt. On a `ThreadPoolExecutor` (`submit`, `thread_pool_executor.rs:437-454`)
the worker may then clear its status and start the next task (`:519-531`) before the interrupt
arrives: the interrupt lands in a task it was not meant for. The JDK's `FutureTask.run` does not
return while a `cancel(true)` is still delivering its interrupt, so the interrupt reaches the
worker before the next task starts and is cleared there. Not marked in the file. Masked: `submit`
of this class has no caller outside tests at the commit; on a `ThreadPerTaskExecutor` the thread
ends after the task, so nothing is hit.

### F-4 (S2): a thread-bound future leaves its executor only when its thread ends

In the JDK the future that `ThreadPerTaskExecutor.submit` returns takes its thread out of the
executor when the future completes, and a cancel completes it: the executor can be terminated,
and `close()` can return, while the thread of a cancelled task still runs. Bazel says so itself
at `StarlarkBaseExternalContext.java:231-236` and waits for those threads by another means.
In Blaze the thread leaves only in `run_thread` after its body (`thread_per_task_executor.rs:
202-205`), so `is_terminated`, `await_termination` and `close` wait for the thread of a cancelled
task. The module note (`:16-17`) names the thread-bound future only for the interrupt, and
`future_task.rs:13-14` lists `done` as left out because no caller needs it: this future is the
one JDK use of `done`. Blaze's direction is the stricter one, and the one Bazel site that cancels
and then closes waits for the threads anyway, so no output differs today; a `close()` on a
cancelled task that ignores its interrupt would wait where Java returns. Needs a PORT note or
the port.

### F-5 (S2, latent): listeners run under the pool's lock

`interrupt_idle_workers` (`thread_pool_executor.rs:630-638`) and `shutdown_now` (`:738-742`)
call `ThreadInterrupt::interrupt` with the pool's lock held. That call runs the target thread's
interrupt listeners on the calling thread (`thread_interrupt.rs:115-136`), and a wait of this
module registers a listener that takes its monitor's lock (`interruptible_wait.rs:69-74`).

- For an idle worker the listener takes the queue's lock: the order pool, then queue, the same
  as `execute` (`:695`) and `get_task` (`:564`). No inversion between the locks of these files.
- For a worker that runs a task (`shutdown_now`) the listener is whatever the task waits on. If
  a task of the pool waits in this pool's `await_termination` (the pool's own monitor, `:761`),
  the caller of `shutdown_now` takes a lock it already holds and never returns (`parking_lot`
  locks do not re-enter). Java delivers the interrupt and the task's wait throws. I found no
  such caller.
- Listeners of other crates run under the pool's lock too; their contract is only "quick, must
  not block" (`thread_interrupt.rs:167-171`).

`ThreadPerTaskExecutor` collects the handles and interrupts after the unlock (`thread_per_task_
executor.rs:235-253`), and `FutureTask::cancel` does the same; `shutdown_now` of the pool could.

### F-6 (S4): a zero time limit with the interrupt set

`await_termination` of the pool (`thread_pool_executor.rs:758-766`) and of the direct executor
(`direct_executor_service.rs:121-129`) go through `wait_while_interruptibly`, which reports a set
interrupt before it looks at the deadline (`interruptible_wait.rs:76-88`). As I know both Java
methods, a limit that has run out answers false without looking at the interrupt, and the status
stays set. Only a caller that passes zero (or whose limit runs out exactly when it is interrupted)
can see it. No record line covers it. For `ThreadPerTaskExecutor` (a latch wait) the code's order
is the JDK's.

### F-7 (S4): `FutureTask::run` called twice while the task runs

`future_task.rs:85-89`: a second `run` on a future whose task is running finds it pending and
panics at `expect("a future's task runs once")`; Java's second `run` returns. Each executor here
runs a future once.

### Checked, no finding

- **Lost wake-ups.** `wait_while_interruptibly` (`interruptible_wait.rs:57-93`): the listener is
  registered with the lock released (so its immediate run cannot self-lock), then the status and
  the condition are read under the lock before each wait; the listener takes the lock before it
  notifies; the interrupt sets the status before it reads the listeners. Each order of the two
  threads ends with the waiter seeing the status or the notify. `SynchronousQueue::transfer`
  notifies after the unlock (`synchronous_queue.rs:91-92`), which is safe because the waiter
  rechecks under the lock (`:121-126`). `try_terminate` of both executors and `end_task` /
  `shutdown` of the direct executor notify under the lock.
- **Idle wake-up of a pool thread.** An interrupt between `get_task`'s look at the state and its
  wait is kept by the status: every queue wait reads it on entry (`blocking_queue.rs:284-289`,
  `:308-313`; `synchronous_queue.rs:191-193`, `:223-229`, and the wait itself). A thread whose
  handle is not yet set (`thread_pool_executor.rs:509`) reads the state afterwards under the lock
  (`:526-529`, `:561-568`).
- **A thread leaving while a task is queued for it.** `execute` offers under the pool's lock
  (`:681-703`) and `get_task` decides to leave under the same lock (`:561-578`), so the offer is
  seen by the leaving thread or the leaving is seen by `execute` (`:697-699` starts a thread). A
  `SynchronousQueue` match made before a waiter's time-out wins (`synchronous_queue.rs:129-134`),
  so a handed-over task is not dropped.
- **Interrupt status.** `SynchronousQueue`: a set status ends `put` / `take` at once and is
  cleared (`:178-180`, `:191-193`); a match wins over an interrupt, which is set again
  (`:129-133`); a timed `poll` with no element clears and throws (`:223-229`). `FutureTask::get`:
  a done future answers with the status left set, a pending one clears and throws (`:150-162`).
  `ThreadPerTaskExecutor::close` sets it again at the end (`:298-300`). The pool clears a
  thread's status before each task and sets it under a stop (`thread_pool_executor.rs:524-529`).
- **Rejection.** Pool: `RejectedExecutionException` from `AbortPolicy` on the caller's thread,
  without the pool's lock (`:707-711`, `:229-233`); a function handler runs after a shutdown too,
  as Bazel's lambda does (`ExecutorUtil.java:115`). Thread-per-task: a rejection with no message,
  the thread not started (`thread_per_task_executor.rs:154-158`). Direct: record-direct lines 14
  and 16. No path drops a task silently.
- **`shutdownNow`, `awaitTermination`, `isTerminated`.** Pool: the state only moves forward
  (`:734-736`), the queue is drained under the lock, a pool with no counting thread terminates
  at once (`:746`), each leaving thread calls `try_terminate`. Thread-per-task: the JDK's
  conditions for `shutdown` and `shutdownNow` (`:313-325`); a thread started but not yet running
  keeps the interrupt (`Slot::Starting`, `:98-104`, `:192-200`).
- **A task that panics.** Pool: caught (`:532`), counted as completed, the thread stops counting
  and a new one is started below the stop (`:598-624`), then the payload goes to the uncaught
  handler (`:541-545`); the pool keeps its size. Thread-per-task: the thread leaves first, then
  the handler (`:202-211`). Direct: the count goes down, then the panic resumes in the caller
  (`direct_executor_service.rs:83-90`). `submit`: caught in the future (`future_task.rs:91-100`).
- **`executor_util.rs`** against `ExecutorUtil.java:39-118`: the three shutdowns, `shutdownImpl`
  and `newSlackPool` match line by line (the return is the boolean; the status is not set again,
  as in Java).
- **`unsafe`:** none in the seven files (count 0 in each).

## Part 2. Behaviour against the records

| Record line | Code | Test | Result |
|---|---|---|---|
| record.txt 2 (`allowCoreThreadTimeOut`, zero keep-alive) | `thread_pool_executor.rs:333-336` | `thread_pool_executor_test.rs:255` | agrees |
| 3, 5 (`AbortPolicy` text) | `:229-233`, `:657-675` | `:274` | agrees in state and counts; the two identities are left out (text only, noted) |
| 4 (rejection while shutting down with a task running) | `:664` | none | the code gives "Shutting down, pool size = 1, active threads = 1"; **no test** |
| 6 (no partner) | `synchronous_queue.rs:95-96` | `:296` | agrees |
| 7 (two takers, two offers) | `:82-93` | `:329` | agrees |
| 8 (three puts, poll, drainTo) | `:245-252` | `:343` | agrees |
| record-interrupt 12, 13 (single-thread executor: the second task starts with the status clear) | `thread_pool_executor.rs:524` | none | the code clears; **no test on this class** (lines 9-11 are tested on the fork-join pool only) |
| record-direct 14-18 | `direct_executor_service.rs` | the three tests | agrees |
| record-direct 19-22 (size setters) | `:376-382`, `:413-419` | `:396` | agrees |
| record-misc 23-26 (constructor checks) | `:305` | none | the exception class agrees; **the four messages are not in the code** (text only); 26 cannot arise (`Duration`) |

Record lines no code of these files answers: none. Lines 27-35 of record-misc belong to other
files.

## Part 3. The "left out" notes against Bazel's callers

**The eleven `newThreadPerTaskExecutor` sites.** What is called on the executor itself, and on a
future it returns:

| Site | Use |
|---|---|
| `StarlarkBaseExternalContext.java:206` | `submit(Callable)` (`DownloadManager.java:138`), `close()` (:237); on the future: `cancel(true)` (:626), untimed `get()` (`DownloadManager.java:164`) |
| `DynamicExecutionModule.java:83` | behind Guava's listening decorator (`DynamicSpawnStrategy.java:132`): `execute`; `ExecutorUtil.interruptibleShutdown` (:286) |
| `IncludeScanningModule.java:331` | an `AbstractQueueVisitor` on a shared executor (`LegacyIncludeScanner.java:691-695`): `execute`; `uninterruptibleShutdownNow` (:318) |
| `CombinedCache.java:105` | decorator: `execute` (through `submit`, :415, :579), `shutdown` (:859), `awaitTermination` (:886), `shutdownNow` (:894) |
| `RemoteExecutionCache.java:249` | `submit(Runnable)` (:269), result unused |
| `DiskCacheClient.java:82` | decorator: `execute`; the decorator's `close()` (:337), which is the interface's default: `isTerminated`, `shutdown`, `awaitTermination`, `shutdownNow` on the executor |
| `MerkleTreeComputer.java:162` | passed as an `Executor` to a Guava `Futures` call (:1033): `execute` |
| `SandboxHelpers.java:95` | an `AbstractQueueVisitor` on a shared executor (:105): `execute` |
| `RemoteExternalOverlayFileSystem.java:149` | decorator: `execute` (:412), `shutdownNow` (:162), the decorator's `close()` (:163) |
| `RemoteExecutionService.java:203` | decorator: `execute` (:1856), `shutdownNow` (:2118), `close()` (:2126), `shutdown` (:2141) |
| `WorkerSkyKeyComputeState.java:160` | decorator: `execute` (through `submit`), the decorator's `close()` |

None calls `invokeAll`, `invokeAny`, `threads()`, `threadCount()` or `submit(Runnable, result)`
on such an executor. The only futures of the JDK's own kind are those of the first and fifth
site; neither gets a timed `get` (the timed `get` sites at the pin are `BuildTool.java:1639`,
:1657, :1671 and `MoreFutures.java:57`, all on Guava futures). So
`thread_per_task_executor.rs:29-30` holds, and `future_task.rs:13-14` holds for the timed `get`,
`runAndReset`, `set` and `setException`; for `done` see F-4.

**The three `invokeAll` sites of `thread_pool_executor.rs:42-55`.**

| Site | Executor | Ported for that class |
|---|---|---|
| `ActionGraphProtoOutputFormatterCallback.java:164` | a `ForkJoinPool` (`NamedForkJoinPool.newNamedPool`, :159-160) | yes: `fork_join_pool.rs:696` `ForkJoinPool::invoke_all`, called at `blaze_cquery` `action_graph_proto_output_formatter_callback.rs:416` |
| `SequencedSkyframeExecutor.java:606` | a `ForkJoinPool` (:601-603) | the same method; I found no Rust caller for this site at the commit (grep of `invoke_all`) |
| `SkyframeExecutor.java:4363` | none: the static `ForkJoinTask.invokeAll` inside a `RecursiveAction` (:4312) | not an executor method; its port is in `blaze_sky_top` `skyframe_build_view.rs:912`, outside this review |

None runs on a `ThreadPoolExecutor`, so the list at `:42-46` (one `invokeAll` site, one timed
`invokeAny` site, `getTaskCount`) is complete for this class. `fork_join_pool.rs:700-703` refuses
`invokeAll` from a worker of a pool with a state check and a dead-at-pin note; both callers make
their pool on the command thread, as the note says.

## Part 4. Unported paths under another name

### B-2 (blocking): `NameFormatThreadFactory::new`, `thread_pool_executor.rs:136-144`

A format that does not hold exactly one `%d` is an `unreachable!`. Guava's builder accepts a
format with none (every thread then has that name), and Bazel passes one:
`AsynchronousTreeDeleter.java:63` `setNameFormat("tree-deleter")`, the factory of the very pool
that REMAINING.md row 33 puts on this class. So the path is one a Bazel caller reaches, written
as `unreachable!` and not as `unported!`. The note is also incomplete for the commit itself: it
names `AbstractQueueVisitor.java:161` and `LabelVisitor.java:254-256`, and not
`executor_util.rs:58` (`ExecutorUtil.java:113`), the third site that builds a format. The other
formats at the pin hold one `%d` each (grep of `setNameFormat`).

### The other `unreachable!`, `expect` and default answers

| Place | What | Judgement |
|---|---|---|
| `synchronous_queue.rs:184`, `:197` | `Failed` after an untimed transfer | invariant of the file: with no deadline `await_match` returns matched or interrupted (`:122-145`, `interruptible_wait.rs:83-84`). No caller's value is involved |
| `synchronous_queue.rs:83`, `:140`, `:170`, `:195` | `expect` | invariants under the queue's lock: a waiter is in `waiting` or in `matched`; an insertion carries its element |
| `future_task.rs:168` | pending after an untimed wait | invariant, as above |
| `future_task.rs:89` | task taken twice | F-7 |
| `thread_pool_executor.rs:690`, `:709` | a refused start gives its task back | invariant of `add_worker` (`:473`, `:481`) |
| `thread_pool_executor.rs:500`, `thread_per_task_executor.rs:181` | a failed thread start | Java's failure in the accepted form (an `OutOfMemoryError` payload) |
| `thread_per_task_executor.rs:324`, `direct_executor_service.rs:106` | `shutdownNow` returns an empty list | the JDK's and Guava's answer (record-direct line 15) |
| `synchronous_queue.rs:234-241` | size and room always 0 | the class's answer |

No `unreachable!` note other than B-2's speaks of callers.

## Part 5. Tests

**Source of expectations.** No test takes an expectation from a Blaze run that a record or the
Java caller contradicts. To be known:

- `thread_pool_executor_test.rs`: by its header not oracle-checked, except the three tests that
  cite a record (:255, :274, :396). The expected text at :294-295 and :316-317 is the record's
  shape with Blaze's two identity-free names, and "completed tasks = 3" is derived, not recorded.
- `executor_util_test.rs`: follows `ExecutorUtil.java`, which I compared; `:96-97` expects
  Blaze's own form of a failed state check.
- `thread_per_task_executor_test.rs`: the first four tests cite the remote-9 record, which I did
  not read; the last two are marked not oracle-checked.
- `synchronous_queue.rs` tests: three cite record lines 6-8 (agree); the others follow the
  class's contract. `:434-453` (a `take` on a pool worker is a managed block) has no record and
  rests on the point I could not settle.

**Missing tests:** B-1's case (two threads, a queued task, `shutdown`, `awaitTermination`);
record.txt line 4; record-interrupt lines 12-13 on this class; F-3's race cannot be tested
without a hook.

**Timing.** Every positive wait is a channel receive or a poll with a thirty-second limit
(`eventually`, 5 ms steps). The fixed sleeps:

| Place | Sleep | What it waits for | Can it fail under load |
|---|---|---|---|
| `thread_pool_executor_test.rs:209` | 200 ms | that the core thread does not end | no: it asserts that nothing happened; under load it can only pass too easily |
| `thread_pool_executor_test.rs:237` | 200 ms | that core threads stay without the time-out | no, same |
| `thread_pool_executor_test.rs:357` | 100 ms per round | an idle thread to reach its wait in the queue | no: the loop retries until a thirty-second limit |
| `executor_util_test.rs:79`, `:214` | 200 ms | that an interrupt does not end the caller's wait | no: the caller cannot finish before the release; the sleep proves little, the later `join` is the check |
| `executor_util_test.rs:110` | 300 ms task | a task that ends by itself | no |
| `executor_util_test.rs:252-256` | 50 ms steps, thirty-second limit | the slack pool's thread to end after three seconds | no (the test takes at least three seconds) |
| `synchronous_queue.rs:402-403` | 50 ms time-out | lower bound only | no |
| `thread_per_task_executor_test.rs:103-108`, `direct_executor_service_test.rs:89` | 200 ms, 100 ms limits | a wait that must time out | no |

No sleep stands in for a latch on a path that must have happened.

## What the fixer needs

1. B-1: the wake-up of one idle thread from `try_terminate` when the pool may terminate and
   threads still count, and a test with two threads and queued tasks.
2. B-2: `unported!` (or the port: a format with no `%d` names every thread alike) and a note
   that names `executor_util.rs:58`.
3. F-3, F-4, F-5: a fix or a PORT note each; F-6, F-7 at the owner's choice.
