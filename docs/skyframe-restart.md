# The restart model in blaze_skyframe: plan (option A)

I3, owner of blaze_skyframe. 2026-12-04, at checkpoint 56 (`2e043e0`). This is a plan for
review: no engine code for A is written before the reviewer's verdict (root's ruling,
2026-12-04, docs/decisions.md). The review of option B is
docs/reviews/2026-12-04-deferring-lookup.md.

Background: `~/.cache/blaze/work/i3/restart-model.md`.
- Section (a): Java's model.
- Section (b): what Blaze does instead.
- Section (c): the two options.

Option B, the deferring lookup, is in since checkpoint 56:
- `Environment::lookup_deferring` and `complete_deferred`;
- `has_dep_error_key`;
- the end-of-function rules;
- the fetch informees.

Java paths below are relative to `src/main/java/com/google/devtools/build/` at the pin.

## 1. Target state

The engine is Java's:

- **Pool and queue.** A fixed pool runs `Evaluate` tasks from a queue (`NodeEntryVisitor` /
  `AbstractQueueVisitor`, skyframe/NodeEntryVisitor.java).
- **A missing value ends the run.** A function that lacks a value returns `None`. Its new deps
  are registered in their groups and the undone ones enqueued (AbstractParallelEvaluator.java:
  693-780). The last signal re-enqueues the node (`signalDep` → `enqueueEvaluation`).
- **Restart from the top.** The next run reads earlier runs' deps as previously requested deps
  (batch prefetch, SkyFunctionEnvironment.java:226-240). Its work survives in `getState`
  (`stateCache`, AbstractParallelEvaluator.java:104).
- **Errors thrown with values missing.**
  - keep_going: the error is ignored and the function restarted (:482-487).
  - Without keep_going: the undone newly requested deps are removed (:975).
- **External deps.** `dependOnFuture` / `addExternalDep` re-enqueue the node when the future
  completes.
- **Cycles.** They are found after the evaluation quiesces with nodes undone, by the cycle
  detector (`ParallelEvaluator.waitForCompletionAndConstructResult`), not by a wait graph.
- **Stallable keys** are queued and run on the go-ahead (`MultiExecutorQueueVisitor`), not
  parked.

Removed at the end:
- the blocking evaluation inside requests: `eval_keys`, `eval_dep`'s inline compute, the helper
  threads, `Permits` rebalancing, `compute_on_fresh_thread`;
- the wait graph and its cycle detection;
- the stall gate's parked waiters;
- `complete_deferred`, whose callers then return `None`;
- the informee hook, which the CPU semaphore no longer needs.

## 2. The per-function mode flag

- `EvaluatorBuilder::function` keeps its signature.
- A new `EvaluatorBuilder::restartable(SkyFunctionName)` (or a `RESTARTABLE` constant on the
  key type) marks a function family as restartable.
- `Environment` knows its node's mode. For a **restartable** function:
  - a request of an undone dep registers it in its group, as `lookup_deferring` does today;
  - it sets values missing;
  - it never evaluates the dep.

  For a **blocking** function, requests behave as today.
- The engine's handling of a `None` return:
  - **restartable:** enqueue the undone deps and end the run. The node is re-enqueued by its
    last signal.
  - **blocking:** unchanged.
- `Environment::get_state` (a port of `getState`) works in both modes:
  - restartable: the state lives in the evaluator's state cache until the node completes,
    throws or is reset (Java's invalidations, AbstractParallelEvaluator.java:477, :575, :608);
  - blocking: the state lives for the one run.
- **Converting a function** means: request, check `values_missing()`, return `Ok(None)`, and
  keep expensive work in `get_state`. A function written that way is correct in both modes,
  because in blocking mode it never sees a value missing for an undone dep.
- **Backing out a stage** therefore means flipping its family's flag back to blocking (one line
  per family). The converted code stays and is exercised in blocking mode.

## 3. The states the mixed mode adds, and how each is bounded

While both modes exist, an evaluation can have these states that neither pure mode has:

1. **A blocking function waits for a node of a restartable function that is between runs**:
   enqueued or waiting for signals, with no thread on it.
   - The blocking thread waits for the node's outcome, as it waits today for a node another
     thread evaluates (`Parked::Node`, holding no compute permit).
   - The node makes progress through the pool.
   - **Bound:** pool workers never block in a restartable function. A pool worker that runs a
     blocking function and blocks gives its pool slot back, and a replacement worker starts
     (today's `Permits` rule, now applied to the pool). So pool capacity for restartable work is
     never exhausted by blocked frames. The thread count stays bounded by blocked frames plus
     pool size, as today, and only blocking families add frames.
2. **A restartable function requests a dep that a blocking thread owns.**
   - Registration answers AlreadyEvaluating, the function returns `None`, and the owner's
     commit signals the node, which is re-enqueued.
   - **Bound:** this is Java's ordinary path; no new state.
3. **A restartable function requests a dep that needs scheduling and is of a blocking family.**
   - The dep is enqueued, and a pool worker runs the blocking function, which may block.
   - **Bound:** this is case 1.
4. **Cycles** that pass through both kinds of node.
   - The wait graph sees only blocking frames, and quiescence sees only restartable nodes.
   - Rule: the evaluation is quiescent when no thread runs, the queue is empty, and every
     parked blocking thread waits for a node that is undone and has no runner. Today's
     `Activity` already decides that by data under one lock, not by time; it gains the queue
     length.
   - At quiescence, Java's cycle detector runs over the undone nodes, as for a pure restartable
     evaluation.
   - The wait graph keeps detecting cycles that consist only of blocking frames.
   - **Bound:** the two detectors cover disjoint cases, and a mixed cycle always quiesces,
     because every node on it is either parked or unqueued.
   - Tests: cycles of length 1 to 3 in every mix of modes, with and without keep_going.
5. **An abort or interrupt with work queued and threads parked.**
   - The queue is dropped (Java), and parked blocking threads are woken as today, by the abort
     flag and the interrupt.
   - **Bound:** today's abort path plus clearing the queue. Tests: an abort in each mode with
     work in the other.
6. **Compute states that live across restarts.**
   - **Bound:** a state is dropped when its node completes, throws or is reset, and when the
     evaluation ends. A node that stays in flight loses its state at the end, as Java's
     `stateCache.invalidateAll` on an aborted evaluation does.
   - There is no memory-pressure eviction: Java's is driven by the JVM's GC, ruled not
     applicable.
7. **Deferring callers (option B) inside a restartable function.**
   - `complete_deferred` in a restartable function is a `check_state!`: the function must
     return `None` instead.
   - The five B callers are converted in stage 1, so this state exists only between B and
     stage 1.

## 4. Order of the families, with their owners

The owners follow the table of root's brief (`priority-1203.md`). Days are thread-days.

| Stage | Family | Owner thread | Contents | Days |
| --- | --- | --- | --- | --- |
| 0 | Engine | I3 | The queue and the pool with the slot rule of state 1; the mode flag; the restartable `None` path (registration from B, enqueue, re-enqueue on the last signal); restart bookkeeping (previously requested deps, batch prefetch, `doneBuilding`, `getDepErrorKey`, `ensurePreviouslyRequestedDepsFetched`); `get_state` with the cache; the :482-487 and :975 rules for restartable nodes; quiescence with the queue; Java's cycle detector at quiescence; `dependOnFuture` / `addExternalDep`. No function changes mode. | 8-12 |
| 1 | State-machine drivers | Configuration thread | The five B callers: dependency resolution's producers, transition applier, configured target and data, BuildConfigurationKey, GLOBS. `complete_deferred` is replaced by `return Ok(None)` with the `Driver` kept in `get_state`. | 2-3 |
| 2 | Configured targets and aspects | Analysis 2 | `CONFIGURED_TARGET`, `ASPECT`, toolchain resolution and the platform lookups. The CPU semaphore becomes Java's (released in `compute`'s finally), and its informee hook goes. | 3-5 |
| 3 | Package loading | Configuration thread | `PACKAGE`, `BZL_LOAD` (its inlining state in `get_state`), `GLOBS`, package lookup, `IGNORED_SUBDIRECTORIES`. | 3-5 |
| 4 | bzlmod and repositories | Server 2 | `REPOSITORY_DIRECTORY` / repository fetch and `SINGLE_EXTENSION_EVAL` move to the worker environment (`WorkerSkyFunctionEnvironment`, `WorkerSkyKeyComputeState`), so Starlark that requests deps mid-run is restartable; the other bzlmod functions are plain. | 4-6 |
| 5 | Action execution | Execution 3 | `ACTION_EXECUTION` with `ActionExecutionState`, the shared action futures (`dependOnFuture`), input discovery restarts and rewinding; artifact, completion and test functions; the stall gate's stallable keys queued as Java does. | 4-6 |
| 6 | The rest | Query (target patterns, query functions), Remote 2 (remote functions), Sweep (the rest) | Every remaining registered function. | 2-3 |
| 7 | Deletion | I3, with Execution 3 for the stall gate | The blocking mode and everything listed in section 1. | 2 |

Total: 28-42 thread-days, as in the note.

Stages 1 and 3 can run in parallel with 2, and stage 6 with 5, since the flag lets families
move one at a time.

## 5. What is measured at each stage

A stage is done when all of these hold on the tree with its families flipped.

**Run by the stage's owner, I3 or the family's thread:**
- The engine's test binary 200 times, 100 of them under `taskset -c 0,1`, all clean. From
  stage 0 on, this includes the ported restart tests:
  - the 87 partial-reevaluation stubs, if partial reevaluation is ported in stage 0 (see
    section 7);
  - `ParallelEvaluatorTest.skyKeyComputeState` and `classToInstanceMapSkyKeyComputeState`;
  - the external-dep tests (`enqueueDoneFuture`, `enqueueBadFuture`, `dependsOnKeyAndFuture`,
    `MemoizingEvaluatorTest.externalDep`);
  - the 8 `StateMachineTest` restart cases (they already run on B).
- The family's crate tests.
- `scripts/incremental/reuse-check`, all scenarios.
- `scripts/incremental/fuzz`, 200 rounds with a disk cache.
- `scripts/incremental/analysis-time` on re2 against the previous checkpoint's binary: not
  slower.
- The peak number of evaluator threads of a 1,500-target build (R5-3): it must not grow, and
  from stage 5 it must fall to the pool size.

**Run by root:**
- The referee guard on brotli, re2 and workerd.
- Both suite modes, against the previous checkpoint's results: no function lost.

**Under load:** the family's own focused upstream targets, run under load (a build on the other
cores). Checkpoint 55 showed that a race can pass 41 of 41 alone and fail under load.

## 6. Deletion of the stall gate and the helper threads

- Deletion happens in stage 7. Its precondition: every registered function has been
  restartable for one checkpoint with the measurements of section 5 met, both suite modes
  included.
- The stall gate's waiters go away in stage 5, when the stallable keys, which are all execution
  keys, are queued. Its code is deleted in stage 7.
- The helper threads and `Permits` rebalancing are deleted in stage 7. Until then they serve
  only blocking families.

## 7. Sites that wait for A

These stay `unported!` until stage 0 and are ported there.

| Site | Java |
| --- | --- |
| `environment.rs` `get_state` | `SkyFunctionEnvironment.getState` |
| `environment.rs` `depend_on_future` | `dependOnFuture` |
| `environment.rs` `register_dependencies` | `registerDependencies` |
| `abstract_in_memory_node_entry.rs` `add_external_dep` | `addExternalDep` |

The skipped Java of `environment.rs:66-87`:
- batch prefetch, null markers and `doneBuilding`;
- `getParallelEvaluationExecutor`;
- `ConcurrentSkyFunctionEnvironment` (stage 3);
- `WorkerSkyFunctionEnvironment` (stage 4);
- partial reevaluation and `PartialReevaluationMailbox` (proposed for stage 0: its only user at
  the pin is `GenQueryPackageProviderFactory`, the Query thread's, after stage 6).

The test stubs that wait for A:
- the partial-reevaluation variants of `InMemoryNodeEntryTest`, among the 81 stubs of the
  incremental and non-incremental node-entry test files;
- `not_ported.rs`'s compute-state, external-dep and partial-reevaluation cases;
- the 22 skip comments outside the engine that cite the blocking evaluator (decision D5),
  corrected by each family's stage.

Not waiting for A: the other blaze_skyframe sites, which I port between B and this plan:
- the 6 other `unported!` sites (dump printers, `Instant` edge cases, `ErrorInfoValue.equals`,
  `ShortCircuitingCycleDetector`);
- the node-entry test stubs that are not about partial reevaluation.

## 7a. The ignored tests each stage releases

The audit of ignored tests at checkpoint 56 (docs/reviews/2026-12-04-audit-ignored-tests.md)
tags 102 blaze_skyframe tests `RESTART`. Each one becomes a running test in the stage named
below. A stage is not done while one of its tests is still ignored. A test that then fails is a
finding: the product is fixed, or the ignore stays with the true reason, and root is told.

| Stage | Tests | What releases them |
| --- | --- | --- |
| 0 | 77 partial-reevaluation variants of `InMemoryNodeEntryTest` (53 in `incremental_in_memory_node_entry_test.rs`, 24 in `non_incremental_in_memory_node_entry_test.rs`) | Partial reevaluation in the node entry (`isPartialReevaluation`, `PartialReevaluationMailbox`) |
| 0 | 2 `skipsBatchPrefetch_testTemporaryDepsContainsHashSet` (one per node-entry file) | `SkyKey.skipsBatchPrefetch`, `GroupedDeps.WithHashSet` |
| 0 | 5 `ParallelEvaluatorTest.partialReevaluation*` (`not_ported.rs`) | Partial reevaluation in the evaluator |
| 0 | 4 `ParallelEvaluatorTest.skyKeyComputeState*` and `classToInstanceMapSkyKeyComputeState` (`not_ported.rs`) | `Environment::get_state` with the state cache |
| 0 | 6 external-dep tests: `enqueueDoneFuture`, `enqueueBadFuture`, `dependsOnKeyAndFuture`, `MemoizingEvaluatorTest.externalDep` (`not_ported.rs`), `InMemoryNodeEntryTest.signalExternalDep` (two node-entry files) | `dependOnFuture`, `addExternalDep` |
| 0 | 2 `testParallelSkyFunctionComputation_*` (`not_ported.rs`) | `Environment.getParallelEvaluationExecutor` on the stage-0 pool |
| 0 | 5 restart-model tests: `dirtyChildEnqueuesParentDuringCheckDependencies_ThrowDoesntEnqueue` and `_NoThrow`, `cachedErrorCausesRestart`, `duplicateUnfinishedDeps_NoKeepGoing` (`memoizing_evaluator_test.rs`), `declaresDifferentDepsAfterRestart` (`parallel_evaluator_test.rs`) | The restartable `None` path, with re-enqueueing on the last signal, run on a test function marked restartable |
| 3 | 1 `StateMachineTest.test_multipleStateMachinesInParallelDriver` (`state_machine_test.rs`) | `ConcurrentSkyFunctionEnvironment` |

Stage 0 releases 101 of the 102 tests and stage 3 the last one. The engine's tests use test
functions, which can be marked restartable at stage 0, so no engine test waits for a product
family. If partial reevaluation is moved out of stage 0 (section 7), its 84 tests, the first
three rows, move with it.

## 8. Acceptance cases (named by root)

Each is measured against the oracle before and after the stage named. A stage is accepted only
if its cases reach the oracle's behaviour or are unchanged where they do not belong to it.

| Case | Today | Oracle | Expected after |
| --- | --- | --- | --- |
| `failing-build` skew (configuration thread, `~/.cache/blaze/work/config-cluster/doneness.md`, "Result"; `scripts/incremental/reuse-check --scenario failing-build`, fixture `depres`), 10 runs per side in fresh output bases | command 3's error is `no such target '//pkg:nonexistent'` 10 of 10; command 4 configures 15 targets 10 of 10 | `//pkg:nonexistent` 4, `in failing rule //de2:bad` 6; 14 targets 9, 15 once | stage 1 (drivers) and stage 2 (configured targets): both errors and both counts appear, from the schedule. Each pass ends at the first missing value, and the first error of a pass wins, as in Java. Not a fixed ratio |
| R6-1 (round 6 review, `docs/reviews/2026-12-04-skyframe-i3-round6.md`): `build --jobs=8 --experimental_skymeld_analysis_overlap_percentage=0` of 56 or more top-level targets reading one shared dependency | 24.6 s, actions under the shared dep run one at a time (each stalled completion key holds a thread reserved against the cap) | 3.3 s | stage 5 (stallable keys queued): within the oracle's band on the same workspace; peak threads at the pool size |
| R6-2 (same review): `sleep 12` genrule `x` read by `a0..a7`, plus `b0..b39` of `sleep 1`, `--jobs=8` | 17.4 to 17.6 s, workers parked on `x` hold the queued roots back | 12.1 to 14.2 s | stage 5 for completion keys, stage 2 for configured targets: the `b` roots start while `x` runs, within the oracle's band |
| Include scanning pools (execution thread, `~/.cache/blaze/work/exec-6/STATE.md`, "for the restart model's list"): `IncludeScannerLifecycleManager` pools and `executionPhaseEnding` | not ported; the include scanner runs on the action's thread | a slack pool of `--experimental_include_scanning_parallelism` threads, created at `executorCreated`, shut down at `executionPhaseEnding`; include scanning continues through futures | stage 5: ported with Java's pool and futures (`dependOnFuture` from stage 0); the include-scanning tests of the upstream suite at their checkpoint-54 counts or better |
| R5-3 (thread count, round 5) | 48 to 67 threads for 120 targets at the default overlap; 137 to 143 below 100 | pool size | stage 5 for completion keys; stage 7 for the rest |
| P1-1 / P1-2 (depres review) | equal to the oracle since option B | | unchanged through every stage (the review's `//de:two` and `//de2` cases, 5 runs each, with and without `-k`) |

## 9. Risks

- **Stage 0 touches the core of every evaluation.** It is landed with no family flipped, so its
  only effect is the new code paths under the engine's own tests. Each family flip is then a
  one-line change measured as in section 5.
- **The mixed mode's states 1 and 4 are new.** They are the main source of risk until stage 7,
  and each has its own tests in stage 0.
- **Event replay of a run that ends with values missing.** Java drops the events of an
  incomplete run, and only the run that completes reports them; Blaze's `EnvListener` already
  does this. Stage 0 adds a test that a restarted function's warnings are reported once.
- **Order-dependent output.** Dep groups and error choice become Java's: one run per pass, and
  the first error of a pass. Expected outputs from the oracle may then match where Blaze's
  differed. Any that newly differ are reported, not adjusted.
