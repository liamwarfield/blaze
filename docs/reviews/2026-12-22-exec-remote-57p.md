# Review: execution, remote and util, checkpoint 57o to 57p

**Verdict: PASS**, bound to commit `d8173047` (checkpoint 57p).

- Role: read-only reviewer (AGENTS.md, "Reviewers"). Model: Fable 5.2.
- Range: `git diff b02f625e d8173047` in `crates/blaze_remote`, `crates/blaze_sky_exec`,
  `crates/blaze_exec`, `crates/blaze_buildtool`, `crates/blaze_buildtool_testing`, and
  `crates/blaze_util` without `src/concurrent/fork_join_pool.rs` and `fork_join_pool_test.rs`
  (49 files, about 6,800 added lines after that exclusion).
- How read: `git diff` and `git show` at `d8173047`, and both trees extracted with `git archive`
  into `~/.cache/blaze/work/review-exec-57p/{old,new}`. The working tree was not read as the thing
  under review. Java at `~/.cache/blaze/src/bazel-9.3.2`. Oracle records
  `~/.cache/blaze/work/exec-6/dcc-probe/rec/`. The owner's notes
  `~/.cache/blaze/work/remote-9/w22/td/review-notes.md` were read as claims.
- **I ran nothing**: no Cargo, no Bazel or Blaze, no JVM, no `junit-at-pin`, no network. Every
  statement below comes from reading. Where a claim could only be settled by a run, it says so.
- Started 2026-12-22 19:03:53 MST, report finished 19:16:17 MST (both from `date`).
- Root's addendum (the `MerkleTreeComputer` move onto `TaskDeduplicator`, option B) is covered: it
  was in the range and was read with the deduplicator, the future and the scoped executor.
- One correction to the brief: `TaskDeduplicator.java` is in `lib/concurrent`, not `lib/remote/util`.
  The Rust markers cite the right path.

No S1 was found. Four S2 findings are listed. None of them gives a wrong result on a build with
default flags, so I do not block on them; F-1 and F-2 are wrong on an explicit flag and should be
wired or given a `docs/not-ported.md` row at their owners' next landing, and F-4 is an untrue
statement of record.

## Counts

| Rank | Count | Ids |
|---|---|---|
| S1 | 0 | |
| S2 | 4 | F-1 to F-4 |
| S3 | 2 | F-5, F-6 |
| S4 | 8 | F-7 to F-14 |

## Findings

### S2

**F-1. `--experimental_throttle_action_cache_check` is not read; the value is fixed at `true`.**
`crates/blaze_sky_exec/src/skyframe_action_executor.rs:878` sets `throttle_action_cache_check:
true`; the setter `with_throttle_action_cache_check` (`:1021`) has no caller outside
`tests/cache_hit_semaphore_test.rs` (grep over `crates/` at `d8173047`). Java reads the option:
`SkyframeActionExecutor.java:368-371`
(`options.getOptions(CoreOptions.class).throttleActionCacheCheck`). With
`--noexperimental_throttle_action_cache_check` Java makes no semaphore; Blaze makes one, throttles,
and can report a non-zero `cache_check_semaphore_wait_time_in_ms` in the build metrics
(`blaze_buildtool/src/buildtool/execution_tool.rs:895-902`). The site carries an honest PORT note,
but it is a fixed value where Java reads one, and the option has no row in `docs/not-ported.md`.
Masked by the default. Before this range no semaphore existed, so the explicit `--no...` case was
right by accident and is now wrong, while the default case is now right. Fix: pass
`CoreOptions.throttleActionCacheCheck` at the executor's construction; until then a not-ported row.

**F-2. `--directory_creation_cache` is still not read; the bound and the three crashes cannot be
reached from a command.** `ActionOutputDirectoryHelper::from_spec`
(`crates/blaze_exec/src/actions/action_output_directory_helper.rs:133`) has no product caller at
`d8173047`. Every product site builds the unbounded helper with `new()`:
`blaze_sky_exec/src/skyframe_action_executor.rs:871`, `blaze_runtime/src/commands/build_remote.rs:338`,
`blaze_remote/src/remote_external_overlay_file_system.rs:1460`. Java:
`ActionOutputDirectoryHelper.java:53-59`, made from the option. So
`build --directory_creation_cache=maximumWeight=10` (and the two other recorded specs) exits 37 in
the oracle (`rec/exits.txt`, `rec/case1.err` to `case3.err`) and builds in Blaze. The class, its
order of checks and its three texts are right against the records (see "Holding"); the owners'
line "built from a Caffeine spec, bounded by `maximumSize`" is true of the class and its tests
only. `new()` says so in a PORT note; there is no not-ported row. Fix: build the command's helper
with `from_spec` at the three sites, or a row until that step.

**F-3. `set_future` on a future that is already cancelled leaves the supplied future running.**
`crates/blaze_remote/src/util/listenable_future.rs:179-203`: when the state is not pending the call
returns `false` and does nothing else. Guava's documented contract is that a `setFuture` after a
cancellation cancels the supplied future. The module says it follows the documented contract and
does not list this under "Left out". Masked: the only caller is `RefcountedFuture::new` on a fresh
future (`task_deduplicator.rs:127`), and Java's own comment (`TaskDeduplicator.java:184-186`) is
the reason `IndividuallyCancelableFuture.run` avoids `setFuture`. Fix: cancel the supplied future
in that branch, or make `set_future` private to the crate and name the omission in the module doc.

**F-4. Nine stale lines about `TaskDeduplicator` in `crates/blaze_util/src/concurrent.rs:163-171`.**
Line 163 says `TaskDeduplicator.execute` is "ported elsewhere, in
blaze_remote/src/merkletree/merkle_tree_computer.rs"; lines 164-171 say `ongoingExecutionForTesting`,
`attributes`, `cancel`, `pendingToString`, `retain`, `activeUses`, `wrap` and `run` are "skipped,
replaced by tokio tasks (blaze_remote)". At `d8173047` all of them except `pendingToString` are
ported in `blaze_remote/src/util/task_deduplicator.rs` with their own `// Java:` markers, and
`pendingToString` now has two skip lines with two reasons. The line 163 edit is inside this range
and was already untrue when it landed with the class. Fix: replace the nine lines by one "ported
elsewhere, in blaze_remote/src/util/task_deduplicator.rs" line.

### S3

**F-5. `ModuleActionContextRegistry` is ported and tested but not used.**
`crates/blaze_sky_exec/src/module_action_context_registry.rs` (step "5a") has no caller outside its
test; `ActionContexts` is still the product registry. Honest (the step is named as such). The port
itself matches `ModuleActionContextRegistry.java:53-214` line by line, including the empty
`putAll` that adds no key and the `unused [...]` tail; its one declared difference is iteration
order (Java's follows identity hashes of `Class` objects and is not stable between runs).

**F-6. `actionContextRegistry.notifyUsed()` (`BlazeExecutor.java:81`) is not called.**
`ActionContexts::notify_used` (`skyframe_action_executor.rs:190`) does line 82 only, with a PORT
note. No effect at the pin: a grep of `src/main` for `usedContext` finds no `ActionContext` class
that overrides it (only `SpawnStrategy.usedContext` and `DynamicSpawnStrategy.java:738`, which
line 82 serves).

### S4

**F-7. Markers that do not cite the line carrying the member's name.**
- `action_output_directory_helper.rs:132`: `ActionOutputDirectoryHelper.java:52 <init>`; the
  constructor is at `:53` (the oracle's stack agrees: `:56` and `:57` are its second and third
  body lines).
- `remote_execution_cache.rs:810`: `RemoteExecutionCache.java:252 VirtualActionInputBlob.get`; the
  name is at `:253`.
- `skyframe_action_executor.rs:189` and `execution_tool.rs:734`: `BlazeExecutor.java:82 <init>`;
  the constructor is at `:60` (`:82` is the call inside it).
- `action_execution_inactivity_watchdog.rs:113`: `ActionExecutionInactivityWatchdog.java:106 <init>`;
  the three-argument constructor is at `:98`.
- `IndividuallyCancelableFuture.<init>` (`TaskDeduplicator.java:178`) has no marker (folded into
  `wrap`).
- `MerkleTreeComputer.java:1048 getFromFuture` is marked twice (`merkle_tree_computer.rs:599` and
  `:774`).

**F-8. Placement.** `lib/concurrent/TaskDeduplicator.java` is ported in
`blaze_remote::util`, and its JUnit class in `crates/blaze_remote/tests`. PORTING.md maps the
package to a crate. Its only users are in `blaze_remote`, and the future it needs lives there, so
this is a note, not a request to move it now; a `// PORT:` line at the top of the file should say
why it is here.

**F-9. `KnownDirectories::insert` evicts the newest entries once full.**
`action_output_directory_helper.rs:58-64`: `swap_remove_index(0)` moves the entry just inserted to
index 0, so the next insert removes it. After the map first fills, one slot rotates and every new
directory is forgotten at the next insert. No output depends on it (a missing entry only makes a
later call look again) and the PORT note says the order is Blaze's own, but a first-in-first-out
order (`shift_remove_index(0)`) is what the comment reads as. Unreachable from a command today
(F-2).

**F-10. `get_done` panic text.** `listenable_future.rs:80`: `"Future was expected to be done: not
done"`. Guava ends that message with the future's `toString()`, which is not ported; the tail here
is Blaze's own. Crash path only. Say so in a PORT line.

**F-11. Two stand-ins for `Runtime.availableProcessors()` in one range.**
`merkle_tree_computer.rs:152` uses `std::thread::available_parallelism()`;
`skyframe_action_executor.rs:1036` uses the ported
`blaze_optdefs::common::local_host_capacity::available_processors()` (HotSpot's count). The pool
should use the ported one (`MerkleTreeComputer.java:155`).

**F-12. The per-call pool's total is not stated.** `merkle_tree_computer.rs:136-146` says each call
has a pool "of the same size". With `--jobs=N` calls at once that is up to N times the processors
in threads, where Java has one pool of that size for the process. This is inside declared
deviation 1 and is no finding against the ruling; the comment should state the product, as root's
condition asked ("how many threads ... and what bounds it").

**F-13. `test_subtree_computation_cancelled_concurrent_reusing_call_not_affected` waits by time.**
`tests/merkle_tree_computer_test.rs:858`: each of the ten joining threads gets a fixed 10 ms where
Java waits until the thread is no longer runnable (`MerkleTreeComputerTest.java:324-326`). If a
thread has not joined when the interrupt lands, the computation is cancelled and restarted, and
every assertion still passes, so the test can pass without exercising its case on a loaded machine.
The PORT note names the difference. The Blaze-only test
`interrupted_build_waits_for_computation_another_build_joined` pins the joined case with a signal.
Fix: wait for the same signal (`get_tree_metadata` requested) in the ported test.

**F-14. A panic while awaiting sub-trees cancels the siblings.** `precompute_sub_trees`
(`merkle_tree_computer.rs:1192`): `unwrap_failure` panics inside the `poll_fn` for an unchecked
failure, and the unwinding drops the other `Awaited`s without `detach`, which cancels them. Java's
`allAsList` leaves them running on any failure. Crash path only.

## Holding

### `TaskDeduplicator` (`blaze_remote/src/util/task_deduplicator.rs` against `TaskDeduplicator.java`)

Read line by line beside the Java.
- `execute` (`:76-98`): join only when `canJoin` accepts and `retain` succeeds, in that order; the
  supplier runs only on the new-holder path; the removal listener is added outside the map lock
  and before `wrap`, and removes only if the key still maps to this future (`remove(key, future)`).
  A panic in the supplier or the predicate leaves the map as it was (`parking_lot` does not poison).
- Reference counts (Java `:141`, `:154`): `retain` and `cancel` compute Java's `updateAndGet` result; 0 is
  sticky; `mayInterruptIfRunning` is cleared before the decrement, as Java's comment requires.
- `cancel(true)`: the base is cancelled with the sticky flag only when the count reaches 0; the
  cancel reaches the task through `setFuture`'s propagation, after this future's listeners ran.
- A joiner when the first caller cancels: the caller's wrapper is cancelled, the count goes from 2
  to 1, the joiner's wrapper stays pending and completes with the task's outcome.
  A second `cancel` on the same wrapper returns false and releases nothing.
- `run` (`:183-196`): value and failure copied, a cancelled delegate cancels the wrapper with
  `false`; not through `set_future`, for Java's stated reason.
- The declared difference, one lock over the map: under it run `can_join`, `retain`, the supplier
  (`submit_async`: two short executor locks, at most one thread start) and
  `RefcountedFuture::new` (locks of futures not yet shared). Listeners always run after the
  future's own lock is released (`listenable_future.rs:139-161`, `:233-242`), the removal listener
  takes the map lock with no other lock held, and `RunTask::poll` completes its future with no lock
  held (`scoped_executor.rs:431-446`). I found no path that takes the map lock while holding a
  future's, the executor's or a task's lock, so no deadlock, and since every `execute` is merely
  serialized, no changed outcome. The supplier's thread start under the lock has Java's
  counterpart (`ThreadPoolExecutor.execute` inside `compute`).

### `listenable_future.rs`

Behaviour checked against Guava's documented contract: `set`, `setException` refuse once set or
set asynchronously; `cancel` completes, runs listeners, then cancels the delegate of `setFuture`
with the same flag; a cancelled delegate cancels; listeners run once, at completion or at once.
No Guava or JDK wording found in code or comments (F-3 and F-10 are behaviour, not wording). The
comments that follow Bazel's own comments in `TaskDeduplicator.java` are Bazel's, which PORTING.md
asks to keep. `Awaited` is marked Rust-only; its wake-up has no lost-wake window (the outcome is
re-read after the waker is stored).

### `MerkleTreeComputer` on the deduplicator, and `scoped_executor.rs` (option B)

- Declared deviation 1 (pool per call) and 2 (a call returns only after every computation it
  started has finished or was cancelled) are as declared and I found them no wider: a successful
  call waits for nothing extra (all its tasks are done), threads start on demand, a call with no
  sub-trees starts none. Each has a PORT line naming option A (`merkle_tree_computer.rs:136-146`,
  `scoped_executor.rs:4-9`).
- A parent awaiting children holds no pool thread: a task returns `Pending` and the worker takes
  the next task (`scoped_executor.rs:225-296`); no task calls `get_from_future` (two calls only,
  both on the caller's thread, `:778`, `:841`).
- No lost wake-up: a waker queues under the signal lock and the worker re-checks its queue under
  that lock before waiting; `queued` is cleared before each poll.
- No wait cycle between calls: scope ends block only caller threads; pool threads run until
  `closed && live == 0`; tasks depend only on strictly smaller sub-trees.
- Cancel: an interrupted caller drops the top future (`runtime.rs:56-84`), each `Awaited` cancels
  with `true` (`MerkleTreeComputer.java:1052`); a computation nobody else holds is cancelled and
  the thread polling it interrupted, with the interrupt cleared under the task's lock so that it
  cannot reach the next task; a joined computation runs on. A task cancelled before its first poll
  never calls its callable.
- Joiners share one result and one `ensureInputsPresent`: by structure (one task per in-flight
  entry). The two Java cancellation tests are ported with Java's literals and structure
  (`MerkleTreeComputerTest.java:87`, `:199`); the first now really interrupts a sleeping
  computation, the second passes for Java's reason when its threads have joined (see F-13). I did
  not run them.
- `allAsList`: fails with the first failure and leaves the other inputs running (`detach`); a
  cancelled input becomes `InterruptedException`; only dropping the aggregate cancels inputs. The
  `IOException` thrown midway by `maybeCacheSubtree` abandons the earlier futures without
  cancelling, as Java does.
- `getFromFuture` (`:1048-1067`): wrapped `IOException`/`InterruptedException` unwrapped, unchecked
  rethrown, anything else `IllegalStateException`.
- A panic in a task fails its future with `TaskPanic` and is rethrown on the caller's thread;
  `CloseOnDrop` lets the scope end during unwinding.
- No `unsafe` in the four files (the one hit is the word in a comment).
- Not settled by reading: liveness under real load, and the claim "merkle tests pass". Both need
  a run.

### `VirtualActionInputBlob` (`remote_execution_cache.rs:794-829` against `RemoteExecutionCache.java:246-281`)

Each `get` writes the input anew into a pipe on a thread of its own; the write end closes when the
writer ends; a write failure is dropped, as in Java. The upload no longer holds the input's bytes.
Declared: the kernel's pipe buffer and an OS thread instead of `Chunker.getDefaultChunkSize()` and
a virtual thread. `test_virtual_action_input_support` keeps Java's 1031 chunks of 65537 bytes,
seed 123456, the offset and `finish_write` checks and the 10 MiB bound, measured with a counting
allocator; its old `#[ignore]` is gone.

### `Semaphore::has_queued_threads` (`blaze_util/src/semaphore.rs`)

The count is raised under the permits lock after the fast path failed and before the first wait,
and lowered by the guard's drop on every way out: a permit taken (still under the lock), an
interrupt (after the lock is released), a panic in the interrupt check. A spurious wake or a
barging thread leaves the waiter counted, as a parked node stays queued in Java. The read is racy
in the way Java's is. I could not check the JDK line cite (`Semaphore.java:679`): no JDK source at
the pin. Comment wording is the author's own.

### The throttle (`skyframe_action_executor.rs:2865-2883` against `SkyframeActionExecutor.java:773-780`, `:856-860`)

Acquire is interruptible and an interrupt returns before any permit is held, as Java throws before
its `try`. The wait time is added only after a successful acquire, in whole milliseconds, to the
same counter. The permit is a guard declared before the profiler scope, so it is released after
that scope closes on return, on `?`, and on a panic. One permit per processor, none with async
execution. See F-1 for the flag.

### `ActionOutputDirectoryHelper::from_spec`

The three panics match the oracle's records in text and in order: `initial capacity was already set
to 5` (`Caffeine.java:297`, called from helper line 56), then `maximumWeight requires weigher`
(`:1042`), then `refreshAfterWrite requires a LoadingCache` (`:1043`), both from line 57. All three
records exit 37. The three tests say they are not Java's and take their texts from the records.
`create_for_testing` keeps Java's `maximumSize=10000`. The parameterized tests run with Java's two
specs (`maximumSize=100000`, `maximumSize=0`).

### "No caller at the pin" claims in the range (bare-name grep over all of `src/`)

| Claim | Result |
|---|---|
| `SkyframeExecutor.initializeConsumedArtifactsTracker` (two sites) | true: declaration only (`SkyframeExecutor.java:1805`) |
| `AnalysisPhaseCompleteEvent.wasAnalysisCacheDropped` | true: declaration only (`:81`) |
| `DefaultSyscallCache.Builder.setStatCacheMetricExporter`, `setReaddirCacheMetricExporter` | true: declarations only (`:116`, `:129`) |
| `LinePrefixingOutputStream.<init>` | true: only its own test refers to the class |
| `BlazeExecutor.getBugReporter` through `ActionExecutionContext.getBugReporter` | true: no caller of the context's method in `src/` |
| `BlazeExecutor.getFileSystem` through `ActionExecutionContext.getFileSystem` | no caller found by receiver-name grep (`context`, `ctx`, `executor`); the name is too common for a bare-name grep to settle |
| `ChangedFilesMessage` now ported | right: `SkyframeIncrementalBuildMonitor.java:69` posts it; `create` copies in iteration order without duplicates |

### Tests

- `task_deduplicator_test.rs`: all 20 JUnit tests, Java's names in snake_case, Java's literals
  (2000 rounds, 1000 and 20000 tasks, 20 keys, pools of 50 and 8). Stand-ins for the JDK and Guava
  are in a section that says so; the three declared differences (no interrupt of a running
  callable, at most 256 OS threads, clock-seeded `Random`) weaken no assertion.
- `module_action_context_registry_test.rs`: all 10 JUnit tests; the unmatched-restriction test
  uses Java's pattern.
- `action_execution_inactivity_watchdog_test.rs`: both tests, Java's arrays and both expected
  lists.
- `rewinding_test.rs` `failure_during_rewind_stops_normally`: follows
  `RewindingTestsHelper.java:868-906` and `RewindingTest.java:202-205`; its `#[ignore]` is gone;
  the message check is Java's (null with keep-going, else contains the detail).
- `convenience_symlink_test.rs`: 31 cases, each for both values of the merged flag, names equal to
  Java's 31 (compared by list); the 28 ignored stubs in `blaze_buildtool/tests` are removed, none
  left ignored.
- `fingerprint.rs`, `hash_codes.rs`: JUnit ports with Java's literals.
- `cache_hit_semaphore_test.rs`, `blaze_executor_notify_used_test.rs`, `scoped_executor_test.rs`
  and the three crash tests say they are not Java's.
- No new `#[ignore]` in the range in these crates.

### Not read line by line

The bodies of `convenience_symlink_test.rs` (names and count only), `progress_reporting_test.rs`,
`analysis_actions_execute_test.rs`, `string_unsafe_test.rs`, `cache_hit_semaphore_test.rs`,
`blaze_executor_notify_used_test.rs`, `scoped_executor_test.rs`, and the server half of
`test_virtual_action_input_support`. `fork_join_pool*.rs` is outside this review.

## Verdict

**PASS**, bound to `d8173047`. S1 0, S2 4 (F-1 to F-4, not blocking), S3 2, S4 8.
