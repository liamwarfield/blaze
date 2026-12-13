# Engine review: stage 0a, the parallel evaluator on a fork-join pool (checkpoint 57i)

Reviewer: engine reviewer (same role as `2026-12-13-engine-diff-57d.md`). Read-only: no Cargo, no
builds, no test runs, no subagents. No probe was run: `root-guard-b6d5c8b` was `active` at every
check (11:11 to 11:14 MST, 2026-12-13, from `date`).

Commit read: `b6d5c8b2` (code in its parent `38dcd5e6`), diff from `040f6142`. Rust lines are of
`b6d5c8b2`. Java paths are relative to `src/main/java/com/google/devtools/build/` at the pin. JDK
statements are read from the JDK 25.0.1 source extract (`~/.cache/blaze/work/jdk-skew-audit/25.0.1`);
the oracle runs 25.0.2.

**Verdict: STOP at `b6d5c8b2`.** Blocking: F1 (the known S1) and F2.

## F1 (S1, blocking): more than `--jobs` actions run at once in the merged evaluation

### The Java that gives the bound

- The bound on running actions is not the pool. It is `ActionConcurrencyMeter`:
  - made at `lib/skyframe/SkyframeActionExecutor.java:372-378` with `minActiveAction = jobs` and,
    without `--experimental_async_execution`, `maxActiveAction = jobs`;
  - acquired at `lib/skyframe/ActionExecutionFunction.java:340`
    (`acquireActionExecutionSemaphore`, `SkyframeActionExecutor.java:692-696`), released in the
    `finally` at `:367`;
  - with min equal to max it is a `Semaphore(jobs)` (`lib/actions/ActionConcurrencyMeter.java:74-76`,
    `:103-120`, `:139-161`).
- Bazel says why at `SkyframeActionExecutor.java:262-270`: since JDK 19 a `ForkJoinPool` can have
  more threads than its parallelism, so the pool cannot give "exactly `--jobs`".
- The execution pool is a `ForkJoinPool` on both paths, never a `ThreadPoolExecutor`:
  - merged (Skymeld): `AbstractQueueVisitor.createExecutorService(executionParallelism,
    "skyframe-evaluator-execution")` (`lib/runtime/QuiescingExecutorsImpl.java:161-162`), which is
    `NamedForkJoinPool.newNamedPool` (`lib/concurrent/AbstractQueueVisitor.java:165-167`);
  - not merged: no executor in the context (`lib/skyframe/SkyframeExecutor.java:1950-1957`,
    parallelism `jobs`), so `AbstractQueueVisitor.create("skyframe-evaluator-memoizing", ...)`
    (`skyframe/AbstractInMemoryMemoizingEvaluator.java:170-176`,
    `AbstractQueueVisitor.java:183-189`).
- Bazel calls `ForkJoinPool.managedBlock` nowhere (no match for `managedBlock` or `ManagedBlocker`
  under the pin's `src/main/java`). The JDK compensates by itself for a `Condition.await` on a
  worker (JDK 25.0.1 `AbstractQueuedSynchronizer.java:1705`, `:1752`). The meter's wait without
  async execution is `Semaphore.acquireUninterruptibly` (`ActionConcurrencyMeter.java:142`); the
  `cond.awaitUninterruptibly` branch (`:145-164`) cannot be reached when min equals max.

### Where the Rust loses the bound

- The meter is not ported. The skip lines say the evaluator bounds the actions instead:
  `crates/blaze_sky_exec/src/action_execution_function.rs:551-552` and
  `crates/blaze_sky_exec/src/skyframe_action_executor.rs:654`, `:656`. That was true up to 57h,
  when the merged evaluation had one permit pool of `--jobs` for every computing thread (the
  removed `Permits`). Stage 0a made it false and left the lines.
- It is not a `managed_block` around an action's wait, and not a helper thread without a slot:
  - `managed_block` is called only in `evaluator.rs` (`:1695` batch join, `:2598` stall gate,
    `:4974` wait for a node);
  - each pool keeps "threads that run and are not blocked" at most its parallelism
    (`crates/blaze_util/src/concurrent/fork_join_pool.rs:456-458`, `:505`);
  - the deep-key thread takes over its requester's slot (`evaluator.rs:2832-2842`).
- The excess comes from the merged executor's three pools (regular, CPU-heavy, execution of
  `--jobs`; `crates/blaze_runtime/src/quiescing_executors_impl.rs:198-238`). The blocking engine
  evaluates a key on the thread that asks for it, whatever pool `NodeEntryVisitor::route` names:
  - a request with one pending key (`crates/blaze_skyframe/src/evaluator.rs:5281-5285`);
  - the first pending key of a batch (`:5383`);
  - every batch key no task has started (`:5385-5388`).
- The chain to an action on a regular-pool thread: `BuildDriverKey` is a plain key, so a root task
  of the regular pool runs it; it requests its completion key alone
  (`crates/blaze_sky_exec/src/build_driver_function.rs:517`), so that runs inline; the completion
  function's first artifact, and down to `ACTION_EXECUTION`, run inline too. That action holds a
  slot of `skyframe-evaluator`, not of `skyframe-evaluator-execution`.
- Up to 8 root tasks run per route (`evaluator.rs:2178`, the evaluation's parallelism). So at
  `--jobs=8` the count can reach 8 execution slots plus up to 8 regular-pool threads. The owner's
  12 to 13 fits. I did not confirm it by a run; the thread names of the sandbox children's
  parents (`skyframe-evaluator-<n>` beside `skyframe-evaluator-execution-<n>`) would.

### Fix expected

- Port `ActionConcurrencyMeter` (the non-async form is enough: async execution is an option
  error) and acquire and release it where Java does, around `check_cache_and_execute_if_needed`
  at `action_execution_function.rs:551`. The count is then `--jobs` on whatever thread the action
  runs.
- The acquire is a plain wait that keeps the pool slot, as Java's is. It must not be a
  `managed_block`.
- Remove the two skip lines and the comment at `:551`.
- Add a test that counts actions (or execution-phase functions) running at once on a merged
  executor; see F4.

## F2 (S1, blocking; from reading, not run): at one thread the first key of a batch runs first; in Java it runs last

- Java: a function that requests `c1..cn` returns, and `enqueueChild` enqueues the children in
  order (`skyframe/AbstractParallelEvaluator.java:759-770`). Each is forked onto the worker's own
  deque (`lib/concurrent/ForkJoinQuiescingExecutor.java:80-87`), which the worker pops last in,
  first out. With one thread the order is `cn, ..., c1`.
- Oracle: the owner's probes show it (`~/.cache/blaze/work/i3/0a/fork-order-summary.txt`):
  `leaf5, t5, leaf4, t4, ..., leaf1, t1, top` for shape 2 and its control, `p5, ..., p1` for
  shape 1.
- Rust: `eval_batch` evaluates `pending[0]` inline first (`evaluator.rs:5383`), then takes the
  rest last to first (`:5385-5388`). With one thread the order is `c1, cn, ..., c2`.
- An input that shows it: the probe's `fork-order-analysis/first-error` workspace with the
  analysis errors on `//top:leaf1` and `//top:leaf4` (the probe uses leaf2 and leaf4, which hides
  it), `build --nobuild --loading_phase_threads=1`, no `--keep_going`. The oracle stops at leaf4;
  by the code Blaze reports leaf1. The events case differs too: `leaf1, t1` come first where
  the oracle has them last.
- The stage's own stop rule is "any one-thread case that still differs from the oracle"
  (`~/.cache/blaze/work/i3/0a/wiring-design.md`, section 4). I found no rerun: the Blaze outputs
  under `~/.cache/blaze/work/i3/0a/fork-order/blaze/` are of 00:51 to 00:52 on the old binary
  (`scripts/skyframe/fork-order-probe:58` still names `blaze-7a01607`), and the `--jobs=1` case
  the note promised is not in the tool.
- Before the stage the order was also not Java's (request order). This is not a regression; it
  is the order the stage set out to reproduce (docs/skyframe-restart.md 2.1) and reproduces for
  n-1 of n keys.
- Fix expected: the requester takes every pending key of the batch last to first, the first
  among them last (other workers steal from the front, as in the JDK). Then rerun the probe on
  the commit's binary on the Blaze side, with a first-error case whose first sibling fails.
- To show this finding wrong: that probe run with the oracle's order.

## Other findings

### S2

- **F3. A test expectation taken from Blaze.**
  `crates/blaze_skyframe/src/tests/executor_wiring_test.rs:109` asserts `[0, 4, 3, 2, 1]` ("the
  first key first"). The JDK's own-deque order, which the oracle shows, is `[4, 3, 2, 1, 0]`. The
  test pins F2.
- **F4. No test sees F1.** `live_threads_stay_within_the_pool_and_the_cap_while_threads_block`
  (`executor_wiring_test.rs:123`) reads the pool's own counters on one pool. It cannot fail when
  a thread of another pool runs the work, and it does not count function bodies running at once.
  No test runs execution-phase keys on a merged executor under a bound.

### S3

- **F5. Two ignore reasons are partly untrue.**
  `crates/blaze_skyframe/src/tests/not_ported.rs:124-126` and `:135-137`
  (`ParallelEvaluatorTest.testParallelSkyFunctionComputation_*`, Java test `:4151`, `:4206`) say
  the injected `QuiescingExecutor` is not ported and "the blocking engine has no executor a
  function can submit to". At this commit `EvaluationContext::executor` is that parameter and
  the run has an executor. Only `Environment.getParallelEvaluationExecutor` is missing; the skip
  line at `crates/blaze_skyframe/src/environment.rs:101` has the same stale reason.
- **F6.** `spawn_failure_of_every_root_worker_crashes`
  (`crates/blaze_skyframe/src/tests/engine_test.rs:325`) is ignored with a true reason (no hook
  makes the pool's worker start fail).
- **F7.** The exclusive-test evaluation takes `--jobs` from the execution config, not from
  `executors.execution_parallelism()` (`crates/blaze_sky_top/src/skyframe_build_view.rs:1690`,
  marked; the same value).

### S4

- **F8.** `RunPtr`'s safety note names an `alive` lock that the code does not have
  (`evaluator.rs:205`). What bounds an uncounted stalled task is its batch slot and the visitor's
  own task count; the note should say so.
- **F9.** Helpers without a `PORT: no Java counterpart` line: `Route`
  (`crates/blaze_skyframe/src/node_entry_visitor.rs:23`), `NodeEntryVisitor::executor` (`:53`),
  `Wake` (`evaluator.rs:306`), `BatchGuard` (`:1678`), `thread_counts_for_testing`
  (`fork_join_pool.rs:334`, public and not `cfg(test)`).
- **F10.** `Task::Executed`'s comment says a throwable ends the worker (`fork_join_pool.rs:152`);
  since fix3 the worker goes on (`:691-705`).
- **F11.** The doc comment and `// Java: ...:2999 SkyframeExecutor.sync` of
  `sync_cpu_bound_semaphore` now sit above `EnableAnalysisScope`
  (`crates/blaze_sky_top/src/skyframe_executor.rs:3044-3054`; the function is at `:3076`).
- **F12.** Root tasks per route are `min(roots, evaluation parallelism)` (`evaluator.rs:2178`).
  In the merged evaluation that is `--jobs` for the regular pool too, whose size is
  `--loading_phase_threads`. Java enqueues every root. Thread use only; I found no output that
  depends on it.

### Note for root (no severity)

`fork_join_pool.rs:5-6` says the pool is written "from its documented contract and from the
order the oracle shows; not a port of its source". The task text calls it a port of the JDK's
source. The file cites JDK line numbers for single behaviours only. Which statement holds
matters for the licence question, which is the user's.

## Root's questions

1. **Executors.** Created as Java creates them:
   - analysis: `get_analysis_executor`, a `MultiExecutorQueueVisitor` of `skyframe-evaluator`
     (`--loading_phase_threads`) and `skyframe-evaluator-cpu-heavy`, or one forking visitor when
     the CPU-heavy size is 0 (`quiescing_executors_impl.rs:171-195`;
     `QuiescingExecutorsImpl.java:132-145`), handed over at `skyframe_executor.rs:2289-2294`
     (`SkyframeExecutor.java:2328-2334`);
   - merged: the two pools plus `skyframe-evaluator-execution` of `--jobs`
     (`quiescing_executors_impl.rs:198-238`; Java `:147-166`), with parallelism
     `executionParallelism` (`skyframe_build_view.rs:1394-1396`; `SkyframeExecutor.java:2494-2501`);
   - default: `skyframe-evaluator-memoizing` per evaluation (`evaluator.rs:2125-2138`);
   - fail-fast mode and `ParallelEvaluatorErrorClassifier` as in Java; async execution is
     `unported!`.
   - Key kinds match Java's interfaces for every implementer I listed (`ActionLookupKey`
     implementers CPU-heavy; `Artifact`, `ActionLookupData`, `ArtifactNestedSetKey`,
     `TraversalRequest`, the three `TopLevelActionLookupKeyWrapper`s execution-phase; the two
     completion keys stallable; `BuildDriverKey` and `TestCompletionKey` plain).
   - Quiescence and shutdown are `awaitQuiescence(true)` once per evaluation
     (`evaluator.rs:2190`, `node_entry_visitor.rs:48-51`; `NodeEntryVisitor.java:129-131`).
   - The classifier is never asked about an evaluator task: every task catches its panic
     (`evaluator.rs:2242-2244`), and fail-fast is the run's own (`aborting`,
     `stop_in_flight_jobs`), as before the stage.
2. **Errors and interrupts.**
   - `AbstractQueueVisitor`'s `awaitQuiescence`, `awaitTermination`, `reallyAwaitTermination`,
     `WrappedRunnable.run` and `recordError` match Java `:263-285`, `:573-640`, `:421-447`,
     `:382-395` line for line.
   - A function's panic reaches `note_crash` once and is rethrown by `evaluate`; the pool's
     worker never sees it.
   - A counted task ends its account on every path, dropped unrun included
     (`CountedTask::drop`, `evaluator.rs:289-301`), and the requester takes every batch slot no
     task took (`BatchGuard::wait`, `:1683-1703`), so I found no wait for an unstarted task.
   - The evaluating thread waits in `wait_for_tasks` (`:2202-2216`, a 20 ms poll of the
     interrupt, as the code it replaces), interrupts the tasks once, and reports the interrupt
     after they have ended.
3. **Order.** F2. Beyond one thread both sides race. F1 is the other scheduling effect that can
   be seen from outside.
4. **Helpers.** Marked and needed, except the marks missing in F9 and the stale notes in F8 and
   F10.
5. **Tests.**
   - `executor_wiring_test.rs` (5) and `fork_join_pool_test.rs` (11) are all Blaze's own and say
     so; none is a JUnit port.
   - `node_entry_visitor.rs` ports `NodeEntryVisitorTest`'s two tests under their names and adds
     one of its own.
   - By reading, each wiring test fails without its guard (a hang caught by `within`, or the
     rendezvous count), except as F3 and F4 say.
   - The last two pool tests take their expectation from the JDK source and the skew auditor's
     probe; that is the skew reviewer's part.
   - Ignored tests: `blaze_skyframe` has 119 `#[ignore]` lines at the commit. The reasons I read
     are true (partial reevaluation, `getState`, `dependOnFuture`, the restart model, the per-key
     keep-going predicate), except F5.

## Not read

- The bodies of `MultiExecutorQueueVisitor`, `ForkJoinQuiescingExecutor` and `ThreadPoolExecutor`
  (landed before 57h; their diff in range is 18 lines, read).
- The parts of `evaluator.rs` outside the diff (compute, `eval_dep`, error bubbling, cycles).
- `ParallelEvaluator.java`, `AbstractParallelEvaluator.java`, `SkyFunctionEnvironment.java` and
  `ParallelEvaluatorContext.java` beyond the lines cited.
- `ExecutionTool.java`, and `lib/buildtool/SkyframeBuilder.java` (the task's path
  `lib/skyframe/SkyframeBuilder.java` does not exist at the pin).
- The bodies of the pool tests (names and notes only).
- The pool's F6, F7 and F9.1 (the skew reviewer's).
- `blaze_buildtool`'s execution tool.
- The ignore reasons of the 81 node-entry variants one by one (one text, sampled).
- Nothing was run.
