# Review of the restart-model plan, revision 2 (`docs/skyframe-restart.md`)

Verdict: **STOP**, bound to `60ff9325` (blocking: P1-1; owed before stage 0: P2-1, P2-2, P2-3,
P2-5). Details in section 9.

Reviewer: Fable 5.2, read-only. Started 2026-12-12 21:36 MST, written 21:45 MST (`date`).
No Cargo, no rustc, no tests, no Bazel or Blaze run, no subagents, no network request. The only
file written is this one.

- Plan: `docs/skyframe-restart.md`, 701 lines, sha256
  `a42b253b94ceefbf1265a77a03d55725c36b79a8286075675374424970b93525`; the same bytes at `60ff9325`
  and at `084c8c44` (`git show <commit>:docs/skyframe-restart.md | sha256sum`, both run).
- Code read at `084c8c44`, exported once with `git archive` to
  `~/.cache/blaze/work/review-restart-plan-r2/src`. All Rust line numbers are of that commit.
- Java paths are relative to `src/main/java/com/google/devtools/build/` at the pin.
- Ranks: P1 following the plan as written gives wrong behaviour or cannot be landed; P2 a gap
  or unjustified deviation from Java to close before the stage it concerns starts; P3 missing
  detail; P4 wording.
- The brief says "coding of stage 1 may start". The plan numbers its stages 0 to 7 and stage 0
  (the engine) is the first. I chose to judge the first stage of the plan, stage 0. Section 9
  says separately what holds for the plan's stage 1.

## 1. What was read

- AGENTS.md; PORTING.md (all); docs/STATUS.md :216-262; docs/decisions.md :1696-1760
  (2026-12-04 00:05 and 00:51), :2450-2462, :2960-3005.
- The plan (all); the paused review `docs/reviews/2026-12-04-restart-plan.md` (all);
  `scripts/restart-inventory` (all; `list` and `check` run on the export: 93 registrations, 91
  names, 0 missing); `~/.cache/blaze/work/i3/restart-model.md` :115-140.
- Java: `skyframe/AbstractParallelEvaluator.java` :95-135, :400-810, :966-980;
  `skyframe/NodeEntryVisitor.java` :130-263; `skyframe/ParallelEvaluator.java` :286-300,
  :684-696; `skyframe/AbstractInMemoryMemoizingEvaluator.java` :150-206;
  `skyframe/ParallelEvaluatorContext.java` (keepGoing); `skyframe/EvaluationContext.java`
  :60-240; `skyframe/PartialReevaluationMailbox.java` :60-110;
  `skyframe/ParallelEvaluatorErrorClassifier.java`; `skyframe/SimpleCycleDetector.java`
  :178-186, :264-272; `lib/runtime/QuiescingExecutorsImpl.java` (all);
  `lib/concurrent/MultiExecutorQueueVisitor.java` :60-164, `AbstractQueueVisitor.java`
  :147-216, `ForkJoinQuiescingExecutor.java` :60-90, `NamedForkJoinPool.java` :30-40;
  `lib/skyframe/SkyframeExecutor.java` :1950-1962, :2078-2088, :2470-2500, :4375-4412;
  `lib/skyframe/SkyframeBuildView.java` :685-722; `lib/skyframe/ConfiguredTargetFunction.java`
  :403-412; every `getState(`, `dependOnFuture(`, `StallableSkykey`, `CPUHeavySkyKey`,
  `ExecutionPhaseSkyKey`, `supportsPartialReevaluation`, `skipsBatchPrefetch` and
  `cpuBoundSemaphore` site by grep.
- Rust at `084c8c44`: `blaze_skyframe/src/lib.rs` :1-140; `environment.rs` :60-135, :590-760
  and its API list; `evaluator.rs` outline, :2190-2245, :2555-2575, :2740-2965, :3740-3870,
  :4465-4536, :4699-4870; `state.rs` :15-60, :330-372; `stall_gate.rs` (all); the ignored
  tests of `blaze_skyframe/src/tests/` with their reasons; the seven deferring callers;
  `blaze_sky_top/src/execution_phase.rs` :300-325; `blaze_util/src/concurrent.rs` :12-31;
  docs/coverage/java-tests.tsv (the engine and visitor rows).

Not read: `SkyFunctionEnvironment.java` beyond the request path's description in the plan and
in `environment.rs`, `WorkerSkyKeyComputeState`, `WorkerSkyFunctionEnvironment`,
`ConcurrentSkyFunctionEnvironment`, `DirtyBuildingState`, `GroupedDeps`, the body of
`AbstractQueueVisitor` (error recording, interrupt). Findings below do not rest on them.

## 2. The paused review's findings against revision 2

Checked against the plan's section 14 and the text it points to.

| Finding of 2026-12-04 | In revision 2 | Status after my own check |
| --- | --- | --- |
| F1 stages by caller | :115-131, appendix A | Answered. The seven call sites and their lines are right at the commit. One consequence is open: P2-6. |
| F2 compute-state type, handout, `close`, driver | :178-256 | Answered for ordinary keys. Not for partial reevaluation: P2-1. One file is missing from the stage 1 list: P3-1. |
| F3 mixed-cycle hang, release order, `Activity` | :285-341 | Answered in design; I found no hang in the B1 → R → B2 example as now written. Open details: P3-2, P3-3. |
| F4 dirty-node life cycle | :80-82, :158, :267-269 | Answered. |
| F5 test modes | :373-392 | Answered. Mode (a) as described is Java's path only with Java's registration: see P1-1. |
| F6 inventory | appendix A, the tool | Answered in part. One registered function is missed, lookup sites are not inventoried, four of the 17 files are in the wrong stage: P2-3, P2-4. |
| F7 back-out | :359-371 | Answered, but the "legal in both modes" claim does not cover `PACKAGE`'s direct site: P2-6. |
| F8 pools, thread names, visitor tests | :60-69, :403-406 | Answered in part. The pools are not as the plan states them: P2-2. |
| F9 stall gate's quiescence release | :304-305 | Answered. Wording: P4-1. |
| F10 deletion list and check | :501-540 | Answered. The grep list is short of the "Deleted" list: P3-6. |
| F11 acceptance gaps | :394-433, :457-480, :549 | Answered. Counts verified (section 4). Open: P3-7, P3-8. |
| S3 eviction row | :217-226 | Answered as a promise (no row at the commit; `grep -n 'pressure\|HighWaterMark' docs/not-ported.md` is empty). |
| S3 keep_going one flag | :95-96 | Not answered: the plan's statement is wrong for the engine. P2-5. |
| S3 Reset and rewinding, I3 days | :158, :153-154 | Answered. |
| S4 items | :203, :448, :479, :172 | Answered. |

## 3. Question 1: fidelity

The target named in section 2 of the plan is Java's model, and most of it is cited to the right
lines (I checked :104-108, :466-487, :569-580, :605, :693-780, :795-800, :975 of
`AbstractParallelEvaluator`, :295 and :690-696 of `ParallelEvaluator`, the 17 `getState` sites,
`ConfiguredTargetFunction.java:409`, `SimpleCycleDetector.java:182-183` and :269-270). The
places where the plan keeps a Blaze invention:

| Invention kept | Where | Until | Justified? |
| --- | --- | --- | --- |
| A request registers the dep with the graph (reverse dep, signal accounting) while the function runs | :104-108, :158 | forever (it is the restartable path) | **No. P1-1.** |
| One owner for a compute state (`ComputeState<T>` owns the `Box`) | :195-206 | forever | Sound for ordinary keys; not for the partial-reevaluation mailbox. P2-1. |
| A second `compute_state` call in a run is a `check_state!` | :208-209 | forever | Stricter than Java (`stateCache.get` returns the same object, SkyFunctionEnvironment.java:1111). Accepted only if each stage shows its sites call it once per run; `ModuleFileFunction` has two sites (:191, :293). P3-4. |
| "Three pools" for every evaluation | :60-69 | forever | No: Java has four executor shapes. P2-2. |
| keep_going as one flag | :95-96 | forever | No. P2-5. |
| No memory-pressure eviction | :217-226 | forever | Yes, with the not-ported row and test mode (b). |
| The mode flag, blocking requests, `Permits` per pool, slot give-back | :98-149, :270-273 | stage 7 | Yes, transitional and on the deletion list. |
| `cycle_release`, `DoneKind::Released`, the always-on activity account | :285-317 | the first two are not on the deletion list | Transitional; must be deleted in stage 7. P3-6. |
| The wait graph | :334-336 | stage 7 | Yes. |
| The stall gate's release at quiescence | :304-305 | "the activity account stays" (:521-522) | In Java nothing is released: tasks in `queuedPendingGoAhead` that never get the go-ahead are simply not run (MultiExecutorQueueVisitor.java:99-110, :150-158). The plan should say that after stage 5 the list is dropped and no release exists. P4-1. |
| The CPU semaphore's informee hook | :161, :368 | stage 7 | Yes. |
| `complete_deferred` inside the `Driver` | :132-140 | stage 7 | Not how the code is today. P2-6. |

Per topic:

- **Restart on missing deps, error with values missing, Reset, dirty nodes:** Java's, by
  citation, except the registration time (P1-1).
- **`SkyKeyComputeState` / `getState`:** section 5 is a real design. Gap: P2-1. The state
  dropper is a receiver that the evaluation context carries
  (`UnnecessaryTemporaryStateDropperReceiver`, EvaluationContext.java:112-120,
  ParallelEvaluator.java:690-696, SkyframeExecutor.java:4390-4401); with the default receiver
  nothing is dropped at the end. The plan's "runs when the evaluation ends" (:212-213) should be
  ported as that receiver, which `skyKeyComputeState_unnecessaryTemporaryStateDropperReceiver`
  tests. P4-2.
- **`dependOnFuture`, external deps:** stage 0, with Java's ordering (`addExternalDep` before
  the children are enqueued, :721-723, :771-777). Product users at the pin:
  `ActionExecutionState.java:115, :145` only (the rest is remote analysis caching). Consistent
  with stage 5.
- **Partial reevaluation:** stage 0, product user in stage 6. See P2-1. `GlobsValue.java:202`
  overrides `skipsBatchPrefetch`, so `GlobsKey` is a product user of
  `SkyFunctionEnvironment.SkipsBatchPrefetch` in stage 2; the plan names the mechanism only for
  the two stage 0 tests (:468). P3-5.
- **Error bubbling and which error wins without `-k`:** bubbling stays as ported; the state
  cache is cleared before it (:214-215, Java :295). Which error wins is decided in Java by the
  first `preventNewEvaluations` (:517, and :678 for a child in error) and by `AbstractQueueVisitor`'s error recording under
  `ParallelEvaluatorErrorClassifier` (`SchedulerException` critical). The plan says "the first
  error of a pass wins" (:549, :563-564) and leaves the visitor's part to "stage 0 confirms it
  in AbstractQueueVisitor.java before porting" (:344-346). Acceptable as a stage 0 task once
  P2-2 names the classes.
- **Cycle detection:** Java's detector after quiescence, plus the transitional release. The
  argument at :318-324 holds if signal and enqueue are counted before the signalling task's
  own exit is counted (Java increments `remainingTasks` in `execute`); the plan should say so.
  P3-3.
- **CPU-bound analysis semaphore:** Java's in stage 3 (:161). `PackageFunction` and
  `EvalMacroFunction` also receive the semaphore (SkyframeExecutor.java:835, :841) but hold it
  only inside package evaluation, with no request while held; nothing to add.
- **Thread pools and sizes:** P2-2.

## 4. Question 2: the inventory

### 4.1 The tool against the code

`scripts/restart-inventory` lists registrations only. It has no notion of a lookup site, so
the claim behind question 2 ("every lookup site that the change touches") is not checked by any
tool. By hand at the commit (non-test files, rough grep of the request methods and of
`values_missing()`): blaze_sky_loading 80 request sites and 45 checks in 22 files,
blaze_sky_analysis 49 and 38 in 24, blaze_sky_top 44 and 18 in 10, blaze_repo_rules 43 and 35
in 20, blaze_sky_exec 25 and 32 in 10, blaze_bzlmod 22 and 2 in 6, blaze_rules 5 and 2 in 3,
blaze_build_config 4 and 1 in 4, blaze_remote 1 and 6 in 1. The last three matter: they hold
request sites of functions that another crate registers and another thread owns
(`blaze_remote/src/remote_repo_contents_cache_impl.rs` :198-568 under `RepositoryDirectoryKey`;
`blaze_rules/src/genquery/gen_query.rs:680, :722` and
`blaze_rules/src/starlarkdocextract/starlark_doc_extract.rs:128, :282` under
`CONFIGURED_TARGET`; `blaze_rules/src/includescanning/cpp_include_scanning_context_impl.rs:330`
under `ActionExecutionKey`).

Three families sampled against the tool's output:

1. **Execution (blaze_sky_exec, stage 5).** The tool finds the eight registrations of
   `blaze_sky_exec/src/lib.rs:97-196`. It misses `ActionTemplateExpansionKey`, registered at
   `blaze_sky_top/src/execution_phase.rs:322-325` with the turbofish broken over three lines
   (`builder.typed_function::<` then the type on the next line). The tool's regex
   (`scripts/restart-inventory:23`, `\.(typed_function|function)(::<[^>]*>)?\s*\(`) needs the
   whole turbofish on one line. The name is not in the plan (`grep -c
   'ActionTemplateExpansion\|ACTION_TEMPLATE' docs/skyframe-restart.md` = 0), so `check` passes
   while one registered function has no stage. Java: `SkyframeExecutor.java:940`,
   `ActionTemplateExpansionFunction.java:71, :98`; its key is an `ActionLookupKey`, so it runs
   on the CPU-heavy pool. **P2-3.**
2. **bzlmod and repositories (stage 4).** blaze_bzlmod 11 and blaze_repo_rules 10
   registrations found; by hand (`grep typed_function`, key types with a `FUNCTION` constant)
   nothing else is registered. The three `blaze_sky_loading` rows are right. Complete.
3. **Analysis (blaze_sky_analysis and blaze_sky_top, stages 3 and 6).** 13 and 10 found; by
   hand the only key types with a `FUNCTION` constant outside the list are named constants the
   tool prints by name (`ASPECT`, `CONFIGURED_TARGET`, `LOAD_ASPECTS`, `TOP_LEVEL_ASPECTS`, the
   two conflict-finding names), `PackagePieceForBuildFileKey` (shares `PACKAGE`,
   `package_pieces.rs:66-69`) and engine or test keys. Complete, but for case 1.

Comparing all 99 key types that declare a `FUNCTION` constant with the 91 names gives the same
result: one product function missed.

The 17 files of the note are placed by file, not by the function they run under (:486-496).
Four are in the wrong stage. **P2-4.**

### 4.2 Ignored tests and unported sites of the engine, by stage

`#[ignore]` in `crates/blaze_skyframe` at the commit: 112. The plan's rows (:467-476) match the
code: 53 + 24 partial-reevaluation node-entry variants, 2 `skipsBatchPrefetch`, 5 + 4 + 4 + 2
in `not_ported.rs` (partial reevaluation, compute state, futures with `external_dep`,
parallel computation), 2 `signal_external_dep`, 4 in `memoizing_evaluator_test.rs` (:4359,
:4370, :4818, :5078), 1 in `parallel_evaluator_test.rs:2112`, 1 in `state_machine_test.rs:1112`:
102, of which 101 in stage 0 and 1 in stage 2. With the 3 of blaze_sky_exec and 1 of
blaze_bzlmod (found at the lines the plan implies) the 106 are all staged.

All of these are stubs (`unimplemented!("not ported: …")`), so stage 0 writes 101 test bodies
from Java; these are also the "104 test mocks" of STATUS.md.

The other 10 ignored engine tests:

| Test | Reason given | Stage |
| --- | --- | --- |
| `graph_test.rs:520, :527`; `in_memory_graph_test.rs:12, :19`; `not_ported.rs:31, :40, :156` | ruled not applicable (root, 2026-12-04) | none needed |
| `not_ported.rs:146` `custom_keep_going_predicate_different_per_key` | "the per-key keep_going predicate is not ported" | **none, and no ruling. P2-5.** |
| `memoizing_evaluator_test.rs:4462` `dirtyAndChangedValueIsChanged`; the `ignored!` list of `eager_invalidator_test.rs:480-492` | invalidation is sequential (`InvalidatingNodeVisitor` is a queue visitor in Java) | none. Not the restart model, but the blocker is the class stage 0 ports (`AbstractQueueVisitor`). The plan should say they stay out. P3-9. |

`unported!` in the engine's product code: `environment.rs:449, :458, :466` and
`abstract_in_memory_node_entry.rs:212` are the four sites of :441-446, all stage 0.
`dump.rs:93, :398` (printers of values without a Java `toString` port) have no stage and are
not restart work, but the dep-group comparison of :416-419 runs through `dump`; see P3-8.
`engine_test.rs:523` `register_dependencies_is_not_ported` asserts the `unported!` and must be
replaced by Java's behaviour in stage 0 (not mentioned).

## 5. Question 3: staging

- **Stage 0 alone.** It can be landed alone only if P1-1 is settled first, because the
  registration time decides the shape of the restartable path, of test mode (a) and of the
  take-back code. It is not "no effect on product runs" as :558-560 says: the pools with the
  slot rule replace the root workers and `Permits` for every evaluation, with blocking
  functions on pool workers. Section 9's measurements do apply to stage 0, so this is wording
  (P4-3), but the risk entry understates it.
- **Stage 1 alone.** Yes: a type change. The file list is short by one (P3-1).
- **Stages 2 and 3 in parallel.** They share files across owners: `transition_applier.rs` and
  the other producers call into `blaze_build_config/src/build_configuration_key_producer.rs`
  (stage 2's crate, stage 3's callers), and `PlatformLookupUtil` serves both. With the driver
  rule of P2-6 settled this is workable; the plan should name which stage converts the shared
  producer files.
- **Stage 4 in parallel with 2 and 3.** `RepositoryDirectoryKey`, `RepositoryMappingKey` and
  `LocalRepositoryLookupKey` live in blaze_sky_loading, the configuration thread's crate, and
  are flipped by Server 2 "in its own registration file" (:100-103); the registration file is
  `blaze_sky_loading/src/skyframe_executor.rs:399-500`, shared with stage 2 and stage 6 (Query,
  Sweep). So the claim "no shared file is edited per stage" does not hold for
  blaze_sky_loading: four owners edit one file. P3-10.
- **Order.** The engine first is right. Execution (futures, rewinding, the gate, include
  scanning) is the riskiest family and comes late; the file functions (`FileStateKey`,
  `FileKey`, `DirectoryListingKey`), which are leaves of every build, come last. That order is
  by owner, not by depth, and it is sound, but it keeps the "blocking above restartable"
  direction alive for the longest time: target patterns (stage 6, blocking) over `PACKAGE`
  (stage 2), `BuildDriverKey` and completion keys (stage 5) over `CONFIGURED_TARGET` (stage 3).
- **Where the two models mix, and whether it is sound.**
  - *Restartable requests blocking-owned dep* (state 2): sound with Java's registration; with
    registration at the request it is P1-1.
  - *Blocking requests restartable dep* (state 1): the thread parks on the node. Today's wait
    ends when the node "has an outcome or no owner" (`evaluator.rs:2224-2240`,
    `some_parked_condition_met`; the waiter's own exit, review N-3). A restartable node between
    runs has no owning thread, so the present primitive would wake at once and count as
    "condition met", which also blocks the quiescence test. The plan says "as it waits today"
    (:264-266) and does not say what owns a node between runs, nor who enqueues it when the
    blocking requester is the first to need it, nor how a blocking batch (`eval_batch`,
    `evaluator.rs:4888`) over restartable keys avoids one helper thread per key. P3-2.
  - *Signals.* `signal_parents_and_enqueue_if_ready` (`evaluator.rs:4475-4499`) signals and
    never enqueues today. Stage 0 must enqueue a restartable parent that became ready and must
    not enqueue a blocking one; stated only as "re-enqueue on the last signal" (:158).
  - *The stall gate.* Until stage 5 the stallable keys are blocking and park on the gate while
    analysis runs through queues; counting queues and futures in the account (:304-305) closes
    the early release found as F9. Sound as designed.
  - *Cycles.* Section 6's argument holds; see P3-3.
- **Back-out.** Section 7 is honest for stages 0, 1, 4, 5, 7 (revert). For 2, 3, 6 see P2-6.

## 6. Question 4: tests

The plan gates each stage on "the family's crate tests" in both forced modes and both test
modes, on the released ignored tests, and for stage 0 on the visitor tests. It does not name
the Java test classes per stage. From the pin's test tree (existence checked; method counts by
`@Test`):

| Stage | Java tests that gate it |
| --- | --- |
| 0 | `ParallelEvaluatorTest` (91 methods in the coverage file, 20 ignored today), `MemoizingEvaluatorTest` (155, 17 ignored), `InMemoryNodeEntryTest` with both subclasses, `StateMachineTest` (36), `EagerInvalidatorTest`, `GraphTest`, `NodeEntryVisitorTest` (2), `MultiExecutorQueueVisitorTest` (6), `AbstractQueueVisitorTest` (15), and **`ForkJoinQuiescingExecutorTest` (3; not in the plan)**: every pool at the pin is a `NamedForkJoinPool` behind a `ForkJoinQuiescingExecutor` (AbstractQueueVisitor.java:165-177). P3-7. |
| 1 | `StateMachineTest`, `BuildConfigurationKeyProducerTest` (22), the producers' tests, unchanged |
| 2 | `PackageFunctionTest` (125), `GlobsFunctionTest`, `GlobFunctionTest`, `BzlLoadFunctionTest` (57), `PackageLookupFunctionTest` (14), `ContainingPackageLookupFunctionTest` (8), `PlatformMappingFunctionTest` (17), `StateMachineTest.test_multipleStateMachinesInParallelDriver` |
| 3 | the `BuildViewTestCase` families in blaze_sky_top, `ToolchainResolutionFunctionTest` (41), `RegisteredToolchainsFunctionTest` (15) |
| 4 | `ModuleFileFunctionTest` (72), `BazelModuleResolutionFunctionTest` (18), `DiscoveryTest` (13), `ModuleExtensionResolutionTest` (86), `RepositoryDelegatorTest` (5). There is no JUnit test of `WorkerSkyKeyComputeState` at the pin; the worker environment is covered only through these and the shell tests. |
| 5 | `RewindingTest` (42), `TimestampBuilderTest` (11), `RecursiveFilesystemTraversalFunctionTest` (26), `SkymeldBuildIntegrationTest` (36), the include-scanning targets of the upstream suite |
| 6 | `FileFunctionTest` (72), `PrepareDepsOfPatternsFunctionTest` (10), `TargetPatternPhaseKeyTest`, `GenQueryIntegrationTest` (29) |

Expectations. The dep-group comparison (:416-419), the acceptance cases (:549-554) and the
released tests take their expected values from the oracle or from Java. Three places do not
say where the expected value comes from, or take it from Blaze:

- The new mixed-mode tests of :337-341 (cycles of length 1 to 3 in every mix of modes, the
  B1 → R → B2 example) have no Java counterpart. Their expected `CycleInfo`s and errors must be
  those of the Java test of the same graph, the same in every mix, written down before the
  code runs. The plan does not say so. P3-11.
- "The include-scanning tests of the upstream suite at their checkpoint-54 counts or better"
  (:552) is a Blaze count used as the bound. As a floor it is fine; the target is the oracle's
  count.
- Time, memory and threads are bounded against "the previous checkpoint's binary" (:409-415),
  a Blaze figure, per stage. As regression bounds they are legitimate, but eight stages at 5%
  and 10% compound to about 48% slower and 2.1 times the memory with every stage accepted.
  There is no bound against the tree before stage 0 or against the oracle. P3-8.

## 7. Question 5: the estimate

The brief cites the owner's first estimate, 28 to 42 thread-days. Revision 2 says 44 to 61
owner days plus 11 of I3 in family stages (:167-168). Missing from it:

- **Stage 0 (14-20).** The row lists about a dozen items but not the classes to port:
  `AbstractQueueVisitor` (664 lines), `ForkJoinQuiescingExecutor`,
  `MultiExecutorQueueVisitor` (164), `NodeEntryVisitor` (263), `QuiescingExecutorsImpl`,
  `ParallelEvaluatorErrorClassifier`, `PartialReevaluationMailbox` (201), the restart
  bookkeeping of `SkyFunctionEnvironment` (1,312) and `AbstractParallelEvaluator` (1,143) kept
  working in two modes inside `evaluator.rs` (5,711 lines); 101 test bodies to write from
  Java; 26 visitor tests; the mixed-mode quiescence with its own test matrix; the two test
  modes; the event and profile behaviour; the wiring of executors and sizes in crates I3 does
  not own (P2-2). Deferring lookup alone (option B, estimated 4 to 6 days) went through
  findings F-1 to F-9, N-1 and N-1b. I would not plan stage 0 under 25 to 35 days.
- **Reviews.** Each stage needs a reviewer pass and, by this project's record, at least one
  re-check. No days for the owners' answers to findings.
- **Root's runs.** Two suite modes per stage, the guard on three projects, the load runs. No
  days, and the machine allows two Cargo runs at once.
- **Stage 1 (4-6 + 1).** `build_configuration_key_producer.rs` (32 uses) is not counted;
  "borrowed inputs → owned" reaches types of blaze_analysis and blaze_packages that the
  producers borrow today, which is other owners' code.
- **Stage 4 (5-7 + 2).** The worker environment in Rust is a design, not a transcription: an
  `Environment<'a>` borrows the run and cannot be handed to the worker thread as Java swaps
  the delegate (`signalForFreshEnv`), and `close` must stop a starlark-rust evaluation in
  flight. Not sized.
- **Stage 6 (3-4 + 1).** 24 functions by two owners, among them the file functions under
  every build and the only product user of partial reevaluation.
- **The comparison tool** for dep groups by node against the oracle's `dump --skyframe=deps`
  is not named as a script and not sized.
- **Defects found by the modes.** The 17 files (about 30 sites) and whatever modes (a) and (b)
  find have no allowance.
- **Stage 7 (3).** PORTING.md, lib.rs, 22 skip comments and about 75 comment lines that state
  the blocking model in other words than the grep's (section 8, P3-6).

My reading: 80 to 110 thread-days in all, stage 0 being a third of it. This is a judgment from
the sizes above, not a measurement.

## 8. Findings

### P1

**P1-1. In restartable mode the plan registers a dep with the graph at the request; Java
registers after `compute` returns, and the plan's own rules depend on Java's order.**

- Plan: :104-108 ("registers the dep in its group, as `lookup_deferring` does today"), :111-113
  ("the node is re-enqueued by its last signal"), :158 ("registration from B, enqueue,
  re-enqueue on the last signal"), :205-206 ("one run of a node exists at a time"), :275-278,
  :379-382.
- Java: a request only reads the graph and records the key among the run's newly requested
  deps. After `compute` returns, `env.addTemporaryDirectDepsTo(nodeEntry)`
  (AbstractParallelEvaluator.java:696), then reverse deps and enqueueing in
  `handleKnownChildrenForDirtyNode` and `enqueueChild` (:754-770), then "Do not put any code
  here! Any code here can race with a re-evaluation of this same node in another thread"
  (:779-780). Nothing can signal a node while its function runs, except for keys that support
  partial reevaluation, which have their own state for it (NodeEntryVisitor.java:207-225).
- Rust: `lookup_deferring` (`environment.rs:632-676`) registers through
  `register_deferred_deps` (`evaluator.rs:4699-4783`): `add_reverse_dep_and_check_if_done` or
  `check_if_done_for_dirty_reverse_dep` on the dep, a claim, and for a done dep an immediate
  `signal_dep` on the requester, all while the function runs. Today that is safe because the
  thread then blocks in `complete_deferred`, and signals only count
  (`signal_parents_and_enqueue_if_ready`, `evaluator.rs:4475-4499`, enqueues nothing).
- What goes wrong as written. A function requests A (not done), goes on and requests B, as
  Java functions do before they check `valuesMissing()`. A is registered at the first request.
  If A commits before the request of B, A's signal is the last one the node expects (one
  temporary dep, one signal), so by :111-113 the node is enqueued and a second run starts on a
  pool thread while the first is still in `compute`. That breaks :205-206, on which the
  ownership of the compute state rests: the second run finds no state in the cache and builds
  a fresh one, and two runs then register deps and may both commit. Holding the re-enqueue
  until the run ends would be a new mechanism that the plan does not have and Java does not
  need.
- What else it keeps that Java does not have. Java's `removeUndoneNewlyRequestedDeps`
  (SkyFunctionEnvironment.java:854, called at AbstractParallelEvaluator.java:975) edits the environment's sets only, because
  nothing was registered. Blaze's (`evaluator.rs:3747-3862`) takes back reverse deps, `CHECK`
  marks, claims and signals (`forget_signal_of_taken_back_dep`, `take_back_check`), with a wait
  for the dep's signals. The plan's deletion list keeps "Java's form of that function" (:516-517)
  but the restartable path of :104-108 still needs the take-back on every path where Java
  registers nothing: a throw without keep_going (:475-547), the child-error path (:625-684,
  where Java adds only the edge to the child in error), a `Reset` (:569-580). On those paths
  Blaze would also create nodes and reverse deps that Java never creates, visible in the graph
  dump and to graph listeners, and the listener-ordered tests that stage 0 releases
  (`cachedErrorCausesRestart`, `dirtyChildEnqueuesParentDuringCheckDependencies_*`) depend on
  when `ADD_REVERSE_DEP` and `SIGNAL` happen.
- Test mode (a) (:379-382: "P registers D and returns `None`. If D is done at registration, P
  is re-enqueued at once") describes Java's order, not B's.
- To close it: the restartable request reads the graph and records the key in the run's
  groups (Java's `getValueOrNullMarker` and null marker); registration, signals for deps found
  done and enqueueing happen once, after `compute`, in Java's order (:693-780). B's
  registration at the request stays for the blocking mode only and is deleted with it. State 2
  of section 6 stays sound under that order (the dep answers `ALREADY_EVALUATING` at the
  registration and signals at its commit).

### P2

**P2-1 (stage 0). The one-owner compute state cannot hold the partial-reevaluation mailbox.**
Plan :195-206, :453-455. In Java the mailbox lives in the node's compute state
(`PartialReevaluationMailbox.from(ClassToInstanceMapSkyKeyComputeState)`), and the thread that
signals the node writes to it through the cache while the node's function may be running:
NodeEntryVisitor.java:207-225 and :227-231 (`stateCache.get(key, …)` in `getMailbox`), with the
race described at PartialReevaluationMailbox.java:84-91. With `ComputeState<T>` owning the
`Box` while the function runs, the cache holds nothing for the visitor to reach. Stage 0
releases the five `ParallelEvaluatorTest.partialReevaluation*` tests, which need exactly this.
The plan must give the shared form (state behind an `Arc`, with the mailbox reachable from the
cache during a run) or keep the mailbox outside the handle.

**P2-2 (stage 0). The pools are not Java's, and the classes stage 0 ports are not named.**
Plan :60-69, :158, :403-406.
- Java has four executor shapes, not "three pools": (1) no executor set, a single
  `AbstractQueueVisitor.create("skyframe-evaluator-memoizing", parallelism, …)`
  (AbstractInMemoryMemoizingEvaluator.java:170-176), used by the target-pattern evaluation
  (SkyframeExecutor.java:2078-2088), the execution phase without merging (:1950-1962, `--jobs`),
  the bzlmod commands, query and the package loader; (2) analysis: two pools, or one
  `skyframe-evaluator` visitor when the CPU-heavy size is 0 (QuiescingExecutorsImpl.java:132-145);
  (3) merged: three pools (:147-165); (4) merged with `--experimental_async_execution`: the
  execution pool is a `WorkStealingThreadPoolExecutor` of virtual threads capped at
  `--experimental_async_execution_max_concurrent_actions` (:155-159). The thread name of (1)
  reaches the profile like the others. "Pool size" in :409-415 and :550-553 is defined only
  once this rule is written per evaluation. (4) needs a port or a not-ported ruling.
- Every pool is a `NamedForkJoinPool` with `asyncMode` false (NamedForkJoinPool.java:34-40)
  driven by `ForkJoinQuiescingExecutor`, which forks a task submitted from a worker of the same
  pool (ForkJoinQuiescingExecutor.java:80-87). With one thread the order of children is
  therefore fixed in Java (last forked, first run) and it decides which error is found first
  and the order of events. The plan says "a fork-join pool" for the regular pool only and
  gives no task order. A FIFO queue would pass every test of section 9 and differ from the
  oracle at `--loading_phase_threads=1` and `--jobs=1`.
- `AbstractQueueVisitor` is not ported: `blaze_util/src/concurrent.rs:12-31` lists its methods
  as "skipped, replaced by the evaluator scoped workers". That crate is not I3's. The executors
  are created from options in `QuiescingExecutorsImpl` (lib/runtime) and passed at
  SkyframeExecutor.java:2330-2332 and SkyframeBuildView.java:694, which map to crates of other
  owners. Stage 0's row must name the Java classes, the crate each lands in, and the files
  outside blaze_skyframe it edits, with their owners.

**P2-3 (before stage 0 for the tool; stage 5 for the function). The inventory misses a
registered function and does not cover lookup sites.** Section 4.1. `ActionTemplateExpansionKey`
(`blaze_sky_top/src/execution_phase.rs:322`) has no stage, and `scripts/restart-inventory check`
reports 0 missing. The plan makes that check the gate "before each stage starts" (:598-599) and
the mechanical precondition of deletion (:506-507). The tool must match a turbofish over
several lines (and say what it cannot parse instead of skipping it), and the function needs a
row. Request sites in crates that register nothing (blaze_remote, blaze_rules) need an owner
per stage.

**P2-4 (before stages 2, 3, 4). Four of the 17 files are read in a stage after their function
flips.** Plan :486-496, against the rule in the same paragraph ("each is read in the stage of
its function, before the flip").
- `StarlarkDocExtract` (stage 6 in the plan) is a rule's configured-target factory and runs
  under `CONFIGURED_TARGET`, stage 3 (StarlarkDocExtract.java:84-92, :139-140;
  `blaze_rules/src/starlarkdocextract/starlark_doc_extract.rs:128, :282`).
- `Discovery` (stage 5) is `lib/bazel/bzlmod/Discovery.java` (:120, :143), called by
  `BazelModuleResolutionFunction`, stage 4.
- `TargetPatternUtil` (stage 6) is used by `RegisteredToolchainsFunction` and
  `RegisteredExecutionPlatformsFunction`, stage 3.
- `PlatformLookupUtil` (stage 3) is used by `PlatformFunction` and `BaselineOptionsFunction`,
  which are `PlatformValueKey` and `BaselineOptionsKey`, stage 2.

**P2-5 (stage 0). keep_going per key is Java at the pin, and its test has no stage and no
ruling.** Plan :95-96 says `ParallelEvaluatorContext.keepGoing(SkyKey)` "is a constant at the
pin". It is a `Predicate<SkyKey>` (ParallelEvaluatorContext.java:47, :144-146;
AbstractParallelEvaluator.java:123), supplied by an overridable
`AbstractInMemoryMemoizingEvaluator.getKeepGoingPredicate` (:196-203), read per key at
AbstractParallelEvaluator.java:264, :364, :487, :496, :512, :609, :628 and ParallelEvaluator.java
:219, :516, :539, :670,
and tested by `ParallelEvaluatorTest.customKeepGoingPredicate_differentPerKey` (test :4283),
ignored at `blaze_skyframe/src/tests/not_ported.rs:146`. No product class overrides it, which
is the only sense in which it is constant. Stage 0 rewrites every one of those call sites. It
takes the predicate then, or root rules it not ported with a row in docs/not-ported.md; the
plan may not settle it by a statement that is not true of the code.

**P2-6 (before stages 2 and 3). "One driver for both modes" is not the code's shape, and the
back-out of stage 2 is not legal for `PACKAGE` as described.** Plan :132-149, :368.
- `Driver` never calls `complete_deferred` (`blaze_skyframe/src/state.rs` has no such call; it
  defers at :349 and :367). The seven callers do, each in its own loop with its own condition:
  `transition_applier.rs:325-337` (`!has_error || env.keep_going()`, the dep-error return, the
  `values_missing` return), `dependency_map_producer.rs:329-337`,
  `configured_target_and_data_producer.rs:337-345`, `globs.rs:907-915` and :1106-1112,
  `blaze_build_config/src/skyframe.rs:611-620`, `package_function.rs:879-890`. Moving those
  loops into `Driver.drive` changes a class that today mirrors Java's (`drive` returns whether
  the machines are done); keeping them in the callers needs a mode test in each. The plan must
  choose and say what each of the seven loops becomes.
- `PACKAGE` defers without a driver (`package_function.rs:1205`) and completes directly
  (:887). After its conversion to "return `None`", flipping the function back to blocking
  gives a function that returns `None` with deps deferred, which the engine rejects
  (`evaluator.rs:2918-2925`), or, if the request becomes a plain one, the pre-B order of
  effects that P1-2 of the depres review fixed. Neither "drivers by section 3" nor "plain
  functions by the conversion rule" covers this site.

### P3

- **P3-1.** `blaze_build_config/src/build_configuration_key_producer.rs` holds state machines
  with 32 `Rc`/`RefCell` uses and is in neither the table of :234-242 nor stage 1's file list;
  "147 sites" (:566) is about 180.
- **P3-2.** State 1 (:262-273): say what a parked thread's wait condition is for a restartable
  node between runs (today "no owner" ends the wait, `evaluator.rs:2224-2240`), who enqueues
  the node when a blocking requester is first, and how a blocking batch over restartable keys
  is one park, not one helper thread per key.
- **P3-3.** State 4 (:295-302): state that an enqueue (and a registered future) is counted
  before the enqueuing task's own end is counted, in one critical section; otherwise the
  quiescence test can see "no thread, empty queues" between a signal and its enqueue.
- **P3-4.** :208-209: list the `getState` sites that are reached twice in one run in Java, or
  state that none is (ModuleFileFunction.java:191 and :293 at least need the reading).
- **P3-5.** `GlobsKey` overrides `skipsBatchPrefetch` in Java (GlobsValue.java:202); add it to
  the row of appendix A and to stage 2.
- **P3-6.** Deletion (:510-540). On the "Deleted" list but not in the grep: `eval_keys`,
  `eval_batch`, `eval_dep`'s inline compute, `Permits`. In neither: `cycle_release` and
  `DoneKind::Released` (added by stage 0 for the mixed mode), the forced-mode test switch of
  :368, `forget_signal_of_taken_back_dep` and `take_back_check` on the node entry,
  `PORT: request order` (two sites, :497-499, and the rule in PORTING.md :156-158). The pattern
  `blocking evaluator` matches 14 lines outside the engine; the same statement in other words
  ("blocks in get_value", "the blocking engine", "the evaluator blocks") is in about 75 lines.
- **P3-7.** Add `ForkJoinQuiescingExecutorTest` (3 methods, 0 matched in
  docs/coverage/java-tests.tsv) to the visitor tests of :403-406.
- **P3-8.** Section 9: add a cumulative bound for time and memory against the tree before
  stage 0 (or the oracle); name the script that compares dep groups by node with the oracle and
  say what it does when `dump` meets a value without a printer (`dump.rs:93, :398`); measure
  workerd, the largest project, for time and memory and not only under the guard; say on which
  workspace the 1,500-target thread count is taken.
- **P3-9.** Say that the parallel-invalidation tests (`memoizing_evaluator_test.rs:4462`, the
  `ignored!` list of `eager_invalidator_test.rs`) stay out of this plan, or stage them:
  their blocker is a queue visitor, which stage 0 brings.
- **P3-10.** `blaze_sky_loading/src/skyframe_executor.rs:399-500` registers functions of
  stages 2, 4 and 6 for four owners; "no shared file is edited per stage" (:102-103) does not
  hold there. Give the order of edits or a per-owner registration file.
- **P3-11.** The mixed-mode tests of :337-341 and :349: write that their expected results are
  Java's for the same graph and equal in every mix of modes, fixed before the code runs.
- **P3-12.** Appendix A has no column for the pool a key runs on. At the pin: `CPUHeavySkyKey`
  is `ActionLookupKey` (configured targets, aspects, top-level aspects, action template
  expansion, and the other action lookup keys); `ExecutionPhaseSkyKey` is `ActionLookupData`,
  `ArtifactNestedSetKey`, `TraversalRequest` and `TopLevelActionLookupKeyWrapper`
  (NodeEntryVisitor.java:244-254). Derived artifacts and `BuildDriverKey` run on the regular
  pool.
- **P3-13.** Stage 4 (:162): say how the worker thread reaches a fresh environment at each
  restart in Rust (requests handed to the function's thread, or another form), and what
  `close` does to a Starlark evaluation in flight.
- **P3-14.** The `failing-build` bound (:549), "each error in at least 4 of 20 runs": state the
  probability it is built on. If Blaze's true rate for one of the errors were 0.3, the stage
  would fail about one time in nine by chance; at 0.5 almost never. A bound that passes also
  does not show the oracle's split.

### P4

- **P4-1.** :304-305 "the gate opens": the operation is the release without the go-ahead
  (`StallGate::release_without_go_ahead`, `stall_gate.rs:75-82`); "open" is the go-ahead state.
  After stage 5 say that queued stallable tasks that never get the go-ahead are dropped, as in
  Java, and that no release remains.
- **P4-2.** :212-213: the end-of-evaluation drop is the context's
  `UnnecessaryTemporaryStateDropperReceiver`, not an unconditional step; ParallelEvaluator.java
  :690-691 registers the dropper, :696 calls `onEvaluationFinished`.
- **P4-3.** :558-560: stage 0 changes the threads of every product evaluation; "its only
  effect is the new code paths under the engine's own tests" is not so.
- **P4-4.** :3-4 names HEAD `27a89211` plus uncommitted changes; the engine it describes is
  now committed and reviewed at `084c8c44`. Cite that commit.

## 9. Question 6: risks the plan does not name

1. **Effects before a request that the blocking model ran once.** Blaze's functions were
   written and reviewed under "a request returns the value". Anything a function does before a
   request that reads missing now happens once per run: counters and statistics, posts to an
   event bus or reporter that bypass `env.listener()`, entries in client-side caches, log
   lines, profile tasks. Test modes (a) and (b) find these only where a test observes the
   effect. No audit of such effects is planned.
2. **Interrupts of pool workers.** Java interrupts the worker threads
   (`awaitQuiescence(interruptWorkers = true)`, NodeEntryVisitor.java:130). Rust has no thread
   interrupt; long work inside a function (file reads, a repository fetch, a spawn) ends only
   where it polls. State 5 (:343-349) covers queues and parked threads, not running workers.
3. **Thread-bound state.** Evaluator threads carry thread-locals today (the inline depth
   counter, the Starlark thread payload, the profiler's thread ids). A restarted function
   resumes on another thread; anything a compute state or a client keyed by thread is wrong
   after the first restart.
4. **Variance in gates.** Restarts make the choice of error and the order of events depend on
   timing as in Java. Gates that compare Blaze's output with one recorded oracle output will
   see new intermittent differences that are correct behaviour; the plan has no rule for
   telling those from defects.
5. **Compounding tolerances** (P3-8) and no measurement on workerd.
6. **Six owners in one mixed-mode engine.** A defect of the mixed mode shows up in whichever
   family runs at the time; the plan gives I3 days in each stage but no rule for who holds a
   stage when the cause is in the engine or in another family's half-converted function.
7. **The frozen engine.** The plan describes the engine at the freeze. The reviews of option B
   found defects in the take-back and claim code for two weeks (F-1 to F-9, N-1, N-1b, the last
   one accepted as a design at `07832163`). Stage 0 builds a second path beside that code and
   must keep it right until stage 7; the plan has no test list for B's paths under the new
   pools beyond "the engine tests in both modes".
8. **Machine capacity.** Section 9 asks, per stage, for 200 runs of the engine binary, the
   crate tests in two forced modes times two test modes, reuse-check, 200 fuzz rounds, timed
   builds, and root's suites and guard, with two Cargo runs at a time and eight other threads.
   The calendar cost is not in the plan.

## 10. Verdict

**STOP**, bound to `60ff9325`.

Blocking: **P1-1** (registration at the request in restartable mode; with the re-enqueue on
the last signal it allows two runs of one node at once, and it keeps the take-back machinery
that Java does not have).

Owed before stage 0 starts, because they change what stage 0 builds: **P2-1** (the mailbox
against the one-owner state), **P2-2** (the executors, their task order, the classes and
crates), **P2-3** (the tool's miss, so that its check can gate stages), **P2-5** (the
keep_going predicate, by port or ruling).

Owed before later stages: **P2-4** (stages 2, 3, 4), **P2-6** (stages 2 and 3), and the
function row of P2-3 (stage 5).

The plan's stage 1 (driver ownership, a type change with no change of mode) is touched by none
of the blocking findings; only P3-1 concerns it. Whether it may start ahead of stage 0 is
root's ruling of 2026-12-04 to change, not this verdict's.

The same reviewer role re-checks revision 3 against P1-1 and the four P2s owed before stage 0.

**STOP** at `60ff9325`.
