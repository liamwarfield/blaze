# The restart model in blaze_skyframe: plan (option A), revision 2

I3, owner of blaze_skyframe. Revision 2, 2026-12-12, on HEAD `27a89211` plus I3's uncommitted
engine changes (the freeze list of 2026-12-12). Revision 1 (2026-12-04, sha256 `ce5dbe99…`, kept at
`~/.cache/blaze/work/i3/skyframe-restart-2026-12-04.md`) was reviewed in part:
docs/reviews/2026-12-04-restart-plan.md (no verdict). This revision answers every finding held
there (section 12 maps each one to its answer) and describes the engine as it is now.

This is a plan for review. No engine code for A is written before the plan has a PASS (root's
ruling, 2026-12-04, docs/decisions.md).

Background: `~/.cache/blaze/work/i3/restart-model.md` (sections a to c: Java's model, what Blaze
does, the two options). Option B, the deferring lookup, has been in since checkpoint 56.

Java paths are relative to `src/main/java/com/google/devtools/build/` at the pin.

## 1. The engine today

The engine at the freeze is still blocking. A request of an undone dep computes it on the
requesting thread, or waits for the thread that computes it. The pieces that matter here:

- **Roots and batches.**
  - Root workers take the roots from `root_queue`.
  - A batch request (`eval_batch`) is cut into chunks and run on `BatchPool` helper threads.
  - `Permits` bounds the computing threads. A thread that blocks gives its permit back, and
    another thread starts.
  - The requester joins the batch through `BatchCompletion` (count, mutex and condvar in an
    `Arc`, so a late helper never touches a freed frame).
- **Node state.** A `NodeState` has `committed_outcome`, plus a boxed `InFlightState` (owner,
  other outcome) while a thread computes it.
  - A computation commits through the node entry (`setValue`'s port).
  - It then publishes the outcome only while the thread still owns the node
    (`publish_outcome_of_claim`).
  - The graph is `InMemoryGraphImpl` with 128 shards.
- **Waits and cycles.**
  - `WaitGraph` (`stacks`, `key_owners`, `waiting`) records which thread computes which key and
    which thread waits for which.
  - A request that closes a cycle of threads is answered at once with `DoneKind::InCycle`.
  - The frames unwind. At the end of the evaluation, `SimpleCycleDetector` (or
    `ShortCircuitingCycleDetector` when `detect_cycles` is false) runs over the undone roots.
- **Parking.** A thread waits in one of the three waits of `Parked`: for a node's outcome, a
  joined thread, or the stall gate. `Activity` (running count, parked threads by token) exists
  only when a stall gate is set (evaluator.rs: `activity`, "kept only with a gate").
  `release_gate_if_quiescent` opens the gate when no thread runs.
- **Option B.**
  - `lookup_deferring` registers undone deps in the node's group without computing them.
  - `complete_deferred` computes them (`eval_registered_deps`).
  - `restart_requested` and `take_unstarted_claim` / `claimed_not_started` handle the take-back
    when the function ends with deps deferred.
  - The deferring callers are listed in section 3.
- **Dirty nodes.** A dirty node checks its old dep groups by blocking: evaluator.rs, the
  `direct_deps_to_check` loop, calls `eval_keys` for each group.

Section 11 lists what each of these becomes.

## 2. Target state

The engine becomes Java's:

- **Three pools** (NodeEntryVisitor.java:239-258, lib/runtime/QuiescingExecutorsImpl.java:132-165):
  - `skyframe-evaluator`: the regular pool, a fork-join pool of `--loading_phase_threads`.
  - `skyframe-evaluator-cpu-heavy`: keys that are `CPUHeavySkyKey`, which `ActionLookupKey` is
    (ActionLookupKey.java:33). Its size is
    `--experimental_skyframe_cpu_heavy_skykeys_thread_pool_size`.
  - `skyframe-evaluator-execution`: `ExecutionPhaseSkyKey`s when analysis and execution are
    merged, of `--jobs`.

  The thread names are Java's, because they reach the profile. "Pool size" in sections 7 and 9
  means the size of the pool the key runs on, by this rule.
- **A missing value ends the run.**
  - A function that lacks a value returns `None`.
  - Its new deps are registered in their groups, and the undone ones are enqueued
    (AbstractParallelEvaluator.java:693-780).
  - The last signal re-enqueues the node (`signalDep` → `enqueueEvaluation`).
- **Restart from the top.**
  - The next run reads earlier runs' deps as previously requested deps (batch prefetch,
    SkyFunctionEnvironment.java:226-240).
  - Work that must survive lives in the compute state (`stateCache`,
    AbstractParallelEvaluator.java:104-108; section 5).
- **Dirty nodes.** `maybeHandleDirtyNode` and `handleKnownChildrenForDirtyNode`
  (AbstractParallelEvaluator.java:233-412) enqueue the next old dep group and return. The last
  signal continues the check.
- **Errors thrown with values missing.**
  - keep_going: the error is ignored and the function restarted (:482-487).
  - Without keep_going: the undone newly requested deps are removed (:975).
- **External deps.** `dependOnFuture` / `addExternalDep` re-enqueue the node when the futures
  complete. The quiescing executor counts the combined future as outstanding work until then
  (NodeEntryVisitor.java:152-171, `quiescingExecutor.dependOnFuture`).
- **Cycles.** They are found after the evaluation quiesces with nodes undone
  (`ParallelEvaluator.waitForCompletionAndConstructResult`). `SimpleCycleDetector` commits errors
  to the nodes on and above the cycle (SimpleCycleDetector.java:182-183, :269-270); it does not
  run their functions.
- **Stallable keys** are queued and run on the go-ahead (`MultiExecutorQueueVisitor`,
  `shouldStallAwaitingSignal`). They are never parked.
- **keep_going** stays one flag per evaluation. `ParallelEvaluatorContext.keepGoing(SkyKey)` is a
  constant at the pin (`EvaluationContext.Builder.setKeepGoing(boolean)`).

## 3. The mode flag, by SkyFunction

- **Per function.** The flag belongs to a `SkyFunctionName`. The crate that registers the
  function sets it next to the registration, with `EvaluatorBuilder::restartable(name)` (the
  plan review's open question 5). Each owner flips its own functions in its own registration
  file. No shared file is edited per stage.
- **What the environment does.** `Environment` knows the mode of its node. In a restartable
  function, a request of an undone dep:
  - registers the dep in its group, as `lookup_deferring` does today;
  - sets values missing;
  - never evaluates the dep.

  In a blocking function, requests behave as today.
- **The engine's handling of a `None` return.**
  - Restartable: enqueue the undone deps and end the run. The node is re-enqueued by its last
    signal.
  - Blocking: unchanged.
- **The deferring callers decide the stages (F1).** A caller that returns `Ok(None)` makes its
  whole SkyFunction return null. So the unit that flips is the SkyFunction, with every lookup in
  it. The SkyFunctions that contain a deferring caller today:

  | SkyFunction (key) | Deferring site | Stage |
  | --- | --- | --- |
  | `PACKAGE` | blaze_sky_loading/src/package_function.rs: `complete_deferred` :887, `lookup_deferring` :1205 | 2 |
  | `GlobsKey` (GLOBS) | blaze_sky_loading/src/globs.rs:915 | 2 |
  | `GlobDescriptor` (GLOB) | blaze_sky_loading/src/globs.rs:1112 | 2 |
  | `BuildConfigurationKeyValueKey` | blaze_build_config/src/skyframe.rs:620 (`compute_build_configuration_key`) | 2 |
  | `CONFIGURED_TARGET` | the producers: dependency_map_producer.rs:337, transition_applier.rs:333, configured_target_and_data_producer.rs:345 (all in blaze_sky_analysis/src/producers/), through `dependency_resolver` | 3 |
  | `ASPECT` | the same producers, through `dependency_resolver` | 3 |
  | `CqueryTransitionResolverKey` | the same producers, through `dependency_resolver` | 3 |
  | `TOP_LEVEL_ASPECTS` | `transition_applier`, through `target_and_configuration_producer` | 3 |

  Each stage flips whole SkyFunctions only. A deferring caller is converted in the stage of its
  SkyFunction, never on its own.
- **One driver for both modes.** The `Driver` (blaze_skyframe/src/state.rs) asks the
  environment for its mode when a run's state machines are blocked on deps:
  - restartable: it returns "values missing", and the function returns `Ok(None)`;
  - blocking: it calls `complete_deferred` and drives again, as today.

  A shared producer (`transition_applier` is used by three producers and
  `incompatible_target_checker`) is therefore right whichever mode its caller runs in. The
  illegal state "`None` with deferred deps pending in blocking mode" (the note's condition 2)
  cannot arise from a driver.
- **Converting a function** means:
  1. request deps;
  2. check `values_missing()` and return `Ok(None)`;
  3. keep expensive work in the compute state.

  Code written that way is right in both modes, because in blocking mode a request never reads
  missing for a dep that can still be computed.
- `complete_deferred` called directly (not through the `Driver`) in a restartable function is a
  `check_state!`.

## 4. Order of the stages, with their owners

Days are thread-days. Every stage includes I3 days for the engine fixes that the stage's
families find (S3 of the review).

| Stage | Contents | Owner thread | Days (owner + I3) |
| --- | --- | --- | --- |
| 0 | **Engine.** <br>• The three pools with the slot rule of section 6, state 1. <br>• The mode flag. <br>• The restartable `None` path: registration from B, enqueue, re-enqueue on the last signal. <br>• Restart bookkeeping: previously requested deps, batch prefetch, `doneBuilding`, `getDepErrorKey`, `ensurePreviouslyRequestedDepsFetched`. <br>• The dirty-node life cycle for restartable nodes (section 2, F4). <br>• The compute state and its cache (section 5). <br>• The :482-487 and :975 rules, Reset and rewinding on the restartable path (AbstractParallelEvaluator.java:569-580, :795-800, :966-1068). <br>• The activity account and quiescence release (section 6, state 4). <br>• `dependOnFuture` / `addExternalDep`. <br>• Event, progress-receiver and profile behaviour per run (section 9). <br>• The two test modes (section 8). <br>• Partial reevaluation (section 10). <br>No product function changes mode. | I3 | 14-20 |
| 1 | **Driver ownership** (section 5.3). `StateMachine` and `Driver` become `Send + 'static`. The producers, `globs.rs` and `blaze_build_config/src/skyframe.rs` are converted (`Rc`/`RefCell` → `Arc`/`Mutex`, borrowed inputs → owned). No function changes mode. Behaviour-free: every test of the touched crates passes unchanged. | I3 (state.rs), configuration thread (globs.rs, blaze_build_config), Analysis 2 (producers) | 4-6 + 1 |
| 2 | **Loading and configuration.** The functions marked 2 in appendix A, among them `PACKAGE`, GLOBS, GLOB, package lookup, `BZL_LOAD` (plain: `BzlLoadFunction` has no `getState`, and its inlining is never enabled at the pin), and the configuration functions. The deferring callers of this stage move to "return `None`" with the driver in the compute state. | configuration thread | 4-6 + 2 |
| 3 | **Configured targets and aspects.** The functions marked 3 in appendix A: `CONFIGURED_TARGET`, `ASPECT`, `TOP_LEVEL_ASPECTS`, the cquery transition resolver, toolchain resolution and the flag functions. The CPU semaphore becomes Java's (released in `compute`'s finally, ConfiguredTargetFunction.java:409). Its informee hook stays for blocking mode until stage 7 (section 7). | Analysis 2 | 5-7 + 2 |
| 4 | **bzlmod and repositories.** The functions marked 4. `REPOSITORY_DIRECTORY` (repository fetch) and `SINGLE_EXTENSION_EVAL` move to the worker environment (`WorkerSkyFunctionEnvironment`, `WorkerSkyKeyComputeState`), so that Starlark that requests deps mid-run is restartable. `ModuleFileFunction` (:191, :293) and `BazelModuleResolutionFunction` (:105) keep compute state. The other bzlmod functions are plain. | Server 2 | 5-7 + 2 |
| 5 | **Execution.** The functions marked 5: `ACTION_EXECUTION` with `ActionExecutionState`, the shared action futures (`dependOnFuture`), input-discovery restarts and rewinding; artifact, completion and test functions; `BuildDriverFunction` (compute state, :161). The stall gate's stallable keys are queued as Java does. The include-scanning pools (section 9). | Execution 3 | 6-8 + 3 |
| 6 | **The rest.** Every remaining function in appendix A. | Query (target patterns, query, `GenQueryScopeKey`); Sweep (file functions, conflict finding, workspace status, coverage report) | 3-4 + 1 |
| 7 | **Deletion.** The blocking mode and everything in section 11, checked as written there. | I3, with Execution 3 for the stall gate | 3 |

Total: 44-61 owner days plus 11 I3 days in family stages. Revision 1's 28-42 did not cover the
review's F2 to F5 and F8.

**Order and parallelism.**
- Stage 1 comes before stages 2 and 3.
- Stages 2 and 3 have different owners and can run in parallel (in revision 1, stages 1 and 3
  had one owner).
- Stage 4 can run in parallel with 2 and 3.
- Stage 5 waits for 3, because its completion keys request configured targets.
- Stage 6 can run in parallel with 5.

## 5. The compute state (F2)

### 5.1 The type and how it is handed out

```rust
pub trait SkyKeyComputeState: Any + Send + 'static {
    /// Java: SkyKeyComputeState.close (SkyFunction.java:506-523), called by the cache's removal
    /// listener (AbstractParallelEvaluator.java:107).
    fn close(&mut self) {}
}

impl Environment<'_> {
    pub fn compute_state<T: SkyKeyComputeState>(&mut self, init: impl FnOnce() -> T)
        -> ComputeState<T>;
}
```

- **The handle.** `ComputeState<T>` owns the `Box<T>` and derefs to `T` mutably. It does not
  borrow the `Environment`, so the function can request deps while it holds its state, as every
  Java user does (e.g. ConfiguredTargetFunction.java:287).
- **Returning it.** When the handle drops (the function returns or unwinds), it gives the box
  back to a slot of the run. After `compute` returns, the engine handles the slot:
  - **`None` from a restartable function:** the state goes into the evaluator's state cache
    under the node's key.
  - **The node completes, throws, or is reset:** the state is dropped, and `close` runs first.
    These are Java's invalidations at AbstractParallelEvaluator.java:480, :576, :605 and :797.
  - **Blocking mode:** the state lives for the one run, then `close` and drop.
- **Why one owner is enough.** One run of a node exists at a time, so ownership moving between
  the cache and the handle replaces Java's shared reference.
- **Checks.**
  - A second `compute_state` call in the same run while a handle is out is a `check_state!`.
    Java returns the same object; each stage checks its sites call `getState` once per run.
  - A type mismatch on the downcast is a `check_state!` (Java's cast fails the same way).
- **The cache.** A sharded map like the graph, keyed by `SkyKey`.
  - `invalidate_all` runs when the evaluation ends or aborts, as Java's state dropper does
    (ParallelEvaluator.java:691; SkyframeExecutor.java:4383-4408).
  - It also runs before error bubbling, so a function re-run in bubbling gets a fresh state
    (ParallelEvaluator.java:295, `stateCache.invalidateAll()`).

### 5.2 Eviction under memory pressure

Java may drop every compute state at any time (HighWaterMarkLimiter.java:97 →
SkyframeExecutor.java:4408 → `invalidateAll`). Blaze has no GC signal, and this plan does not
port the limiter.

- Root adds a row for it to docs/not-ported.md at stage 0's checkpoint. Revision 1 called it
  "ruled not applicable", but no row existed.
- Test mode (b) of section 8 runs the schedule it produces: a fresh state at every restart. So
  every converted function is checked against it.

### 5.3 The driver and the producers (stage 1)

Today `StateMachine<'a>` and `Driver<'_>` borrow from the function's stack (state.rs:23,
:39-47), sinks are `impl FnOnce(..) + 'a`, and the producers share state through `Rc` /
`RefCell`. Counted on 2026-12-12:

| File | `Rc`/`RefCell` uses |
| --- | --- |
| producers/configured_aspect_producer.rs | 10 |
| producers/configured_target_and_data_producer.rs | 19 |
| producers/dependency_map_producer.rs | 64 |
| producers/transition_applier.rs | 13 |
| blaze_sky_loading/src/globs.rs | 27 |
| blaze_build_config/src/skyframe.rs | 7 |
| blaze_skyframe/src/state.rs | 7 |

Stage 1 makes them `Send + 'static`:
- `StateMachine: Send + 'static`;
- `Driver` without a lifetime, owning `Box<dyn StateMachine>`;
- sinks as owned `Box<dyn FnOnce(..) + Send>`;
- `Rc<RefCell<T>>` → `Arc<Mutex<T>>`;
- inputs that were borrowed for `'a` held as owned values (`Arc` clones, as Java holds
  references).

This is a type change only. Each converted file keeps its Java markers, and the crate's tests
must pass unchanged.

Rejected: an `unsafe impl Send` wrapper around the `Rc` graph. Its soundness rests on "no `Rc`
escapes the state", which nothing checks.

## 6. The states the mixed mode adds, and how each is bounded

While both modes exist, an evaluation can be in states that neither pure mode has.

**State 1. A blocking function waits for a restartable node that is between runs** (enqueued, or
waiting for signals, with no thread on it).
- The blocking thread waits for the node's outcome, as it waits today for a node another thread
  computes (`Parked::Node`, holding no permit).
- The node makes progress through the pools.
- **Bound:** pool workers never block in a restartable function. This holds only with the
  restartable dirty-node life cycle of stage 0 (F4). Without it, a dirty restartable node would
  block in `eval_keys` on an incremental build.
- A pool worker that runs a blocking function and blocks gives its slot back, and a replacement
  worker starts (today's `Permits` rule, applied per pool). So blocked frames never exhaust a
  pool's capacity for restartable work. The thread count stays bounded by blocked frames plus
  pool sizes, and only blocking functions add frames.

**State 2. A restartable function requests a dep that a blocking thread owns.**
- Registration answers that the dep is being evaluated. The function returns `None`, the owner's
  commit signals the node, and the node is re-enqueued.
- **Bound:** this is Java's ordinary path.

**State 3. A restartable function requests a dep of a blocking function that needs
scheduling.**
- The dep is enqueued, and a pool worker runs the blocking function, which may block.
- **Bound:** this is state 1.

**State 4. Quiescence and cycles through both kinds of node (F3).**

- **The activity account is always kept** (new code: today it exists only with a stall gate).
  Under one lock it holds:
  - the running threads;
  - the queued tasks of each pool;
  - the outstanding external futures (Java counts them as outstanding work,
    NodeEntryVisitor.java:170);
  - the roots not yet started;
  - the parked threads, by token, with what each waits for.
- **The evaluation is quiescent** when:
  - no thread runs;
  - every queue is empty;
  - no future is outstanding;
  - no root is left;
  - no parked thread's condition is met.

  This is decided by data under the lock, as `Activity` does today, never by time.
- **At quiescence, in this order:**
  1. **The stall gate.** If stalled work exists, the gate opens (today's
     `release_gate_if_quiescent`, now with queues and futures counted; F9).
  2. **The cycle release.** If nothing was released in step 1, the engine sets `cycle_release`
     and wakes every parked thread.
     - A woken wait returns a new undone outcome, `DoneKind::Released`, and the request reads
       as missing.
     - While `cycle_release` is set, a request of an undone dep registers the dep and computes
       nothing (the abort path's rule, without stopping the evaluation).
     - Every frame then returns `None` or throws and unwinds. Its node stays undone, with its
       requested deps registered as temporary direct deps (`register_pending_deps`, as today).
  3. **The detector.** When every thread of the evaluation has exited (no running thread and
     no parked one), the cycle detector runs over the undone roots, exactly as at the end of
     today's evaluations. The detector commits errors only after every frame of the nodes it
     touches has unwound (F3 b).
- **Why a quiescent evaluation with undone roots holds a cycle.**
  - Every parked thread waits for an undone node N.
  - N is neither queued nor running. Either a parked thread owns it, and that thread waits for
    another undone node, or N is between runs and waits for signals from undone deps in the same
    position.
  - The graph is finite, so the chain closes on a cycle of dep edges. Every edge on it is
    registered in a temporary direct-dep group, which is what the detector walks.
- **The review's example B1 → R → B2 → B1** (B blocking, R restartable):
  - T1 runs B1 and parks on R. R returns `None` and waits for B2's signal. T2 runs B2 and parks
    on B1.
  - No thread runs and the queues are empty, so the evaluation is quiescent.
  - The release wakes T2. B2's request of B1 reads missing, and B2 returns `None` with B1
    registered. Then it wakes T1: B1's request of R reads missing, and B1 returns `None` with R
    registered.
  - All threads exit, and the detector finds B1 → R → B2 → B1 from the temporary direct deps.
  - The rule does not ask whether a node "has a runner", so this case does not hang.
- **The wait graph** keeps answering a cycle made only of blocking frames at once, as today. A
  cycle it answers never parks, and every other cycle is found at quiescence, so the two never
  act on the same cycle. The wait graph is deleted in stage 7, and then only Java's path remains.
- **Tests (stage 0):**
  - cycles of length 1 to 3 in every mix of modes, with and without keep_going;
  - the example above;
  - a cycle reached while the stall gate is closed;
  - a cycle reached while a future is outstanding (no release before the future completes).

**State 5. An abort or interrupt with work queued and threads parked.**
- The queues are dropped. Java: `AbstractQueueVisitor` stops taking queued tasks after the
  first error or an interrupt. Stage 0 confirms it in AbstractQueueVisitor.java before porting,
  and the abort tests check it.
- Parked threads are woken as today, by the abort flag and the interrupt.
- **Bound:** today's abort path plus dropping the queues.
- Tests: an abort in each mode with work in the other.

**State 6. Compute states that live across restarts.**
- **Bound:** a state is dropped when its node completes, throws or is reset, before bubbling,
  and when the evaluation ends (section 5.1).

**State 7. Deferring callers inside a restartable function.**
- Through the `Driver`, both modes are legal (section 3).
- A direct `complete_deferred` in a restartable function is a `check_state!`.

## 7. Backing out a stage (F7)

Revision 1 said every stage backs out by flipping its flag. That holds only where both paths
stay in the tree and are both tested. The rule, per stage:

| Stage | Back-out | What keeps both paths tested |
| --- | --- | --- |
| 0 | Revert of stage 0's commits. No product function is restartable yet, so nothing depends on it. | the engine tests in both modes |
| 1 | Revert. Type change only, no behaviour. | the touched crates' tests |
| 2, 3, 6 | Flip the stage's functions back with `restartable(name)` removed. The converted code stays legal in blocking mode: drivers by section 3, plain functions by the conversion rule. Blocking-only mechanisms that a stage replaces (the CPU semaphore's informee hook in stage 3) are **not** deleted in the stage. They go in stage 7. | each stage's crate tests run in both modes (a test switch on `EvaluatorBuilder` that forces every function blocking or every function restartable) until stage 7 |
| 4 | Revert of stage 4's commits. The worker environment has no blocking meaning. Stage 4 lands as one commit series that can be reverted alone. | the repository and bzlmod tests before and after |
| 5 | Revert of stage 5's commits. `dependOnFuture` and the queued stallable keys have no blocking meaning. Lands as one revertible series. | the execution tests before and after |
| 7 | Revert. | the full suites |

## 8. Test modes that find a function that is not restart-safe (F5)

Two engine options, set on `EvaluatorBuilder` (and by an environment variable for the suite runs,
which root starts). Each produces a schedule Java can produce, so any failure under it is a real
defect.

- **(a) `first_request_missing`.** In a restartable function, the first request by node P of a dep
  D that was not done when the evaluation started reads as missing, even if D is done by then.
  - This is the schedule in which D finishes just after P asked.
  - P registers D and returns `None`. If D is done at registration, P is re-enqueued at once.
- **(b) `drop_state_at_restart`.** The compute state is dropped (with `close`) at every `None`
  return. This is the schedule in which Java's limiter drops the states between two runs
  (section 5.2).

Where they run:
- the engine tests (stage 0);
- each stage's crate tests;
- `scripts/incremental/reuse-check`, all scenarios, with both modes on.

A stage is not done while a test passes only with the modes off.

## 9. What is measured at each stage (F11)

A stage is done when all of these hold on the tree with its functions flipped. Results are
written with the commit and the binary used.

**Run by the stage's owner (I3 for stages 0, 1 and 7):**
- **The engine's test binary**, 200 times, 100 of them under `taskset -c 0,1`, all clean. From
  stage 0 on, it includes the released restart tests (section 10).
- **The family's crate tests**, in both forced modes, and with test modes (a) and (b).
- **The visitor tests** of the classes stage 0 ports (F8), as stage 0's own:
  - `NodeEntryVisitorTest` (2 methods);
  - `MultiExecutorQueueVisitorTest` (6);
  - `AbstractQueueVisitorTest` (15; one is matched today and ignored).
- **`scripts/incremental/reuse-check`**, all scenarios, with test modes (a) and (b) on.
- **`scripts/incremental/fuzz`**, 200 rounds with a disk cache.
- **Time.** `scripts/incremental/analysis-time` on re2 and on brotli against the previous
  checkpoint's binary. The median of 5 runs must be at most 5% slower.
- **Memory.** Peak RSS of the server for a clean build of re2 and of brotli (`/proc/<pid>/status`
  `VmHWM` after the build, 3 runs). It must be at most 10% above the previous checkpoint's. The
  compute-state cache is the new consumer.
- **Threads.** The peak number of evaluator threads of a 1,500-target build (R5-3). It must not
  grow. From stage 5 on, it must fall to the sum of the pool sizes.
- **Dep groups.** For each function the stage flips, the graph dump of a clean re2 build is
  compared with the oracle's, by node: the dep groups and their order (Blaze's and the oracle's
  `dump --skyframe=deps`, DumpCommand.java:419). Dep groups are the first thing the plan says becomes
  Java's. A difference is reported, not adjusted.
- **Events, progress receiver and profile**, against Java:
  - one `SKYFUNCTION` profile task and one `stateStarting(COMPUTE)` per run
    (AbstractParallelEvaluator.java:466-473);
  - `enqueueing` at every enqueue and re-enqueue (NodeEntryVisitor.java:240);
  - `enqueueAfterError` after an error (:237);
  - events of a run that ends with values missing are dropped, and only the completing run
    reports them. A test checks that a restarted function's warning is reported once.

**Run by root:**
- the referee guard on brotli, re2 and workerd;
- both suite modes, against the previous checkpoint's results: no function lost.

**Under load:** the family's own focused upstream targets, run with a build on the other cores.
Checkpoint 55 showed that a race can pass 41 of 41 alone and fail under load.

## 10. Sites, tests and Java classes each stage releases

### 10.1 Sites that wait for A

These stay `unported!` until stage 0:

| Site | Java |
| --- | --- |
| `environment.rs` `get_state` (replaced by `compute_state`, section 5) | `SkyFunctionEnvironment.getState` |
| `environment.rs` `depend_on_future` | `dependOnFuture` |
| `environment.rs` `register_dependencies` | `registerDependencies` |
| `abstract_in_memory_node_entry.rs` `add_external_dep` | `addExternalDep` |

The skipped Java of `environment.rs:93-109`:
- batch prefetch, null markers and `doneBuilding`: stage 0;
- `getParallelEvaluationExecutor`: stage 0, on the regular pool;
- `ConcurrentSkyFunctionEnvironment`: stage 2, with GLOBS;
- `WorkerSkyFunctionEnvironment`: stage 4;
- partial reevaluation and `PartialReevaluationMailbox`: stage 0. Its only product user at the
  pin is `GenQueryPackageProviderFactory` (stage 6). The engine's 84 tests of it run on test
  functions.

### 10.2 The ignored tests each stage releases

The audit of ignored tests at checkpoint 56 (docs/reviews/2026-12-04-audit-ignored-tests.md)
tags 106 tests `RESTART`: 102 in blaze_skyframe, 3 in blaze_sky_exec, 1 in blaze_bzlmod. Each one
becomes a running test in the stage named. A stage is not done while one of its tests is still
ignored. A test that then fails is a finding: the product is fixed, or the ignore stays with its
true reason, and root is told.

| Stage | Tests | What releases them |
| --- | --- | --- |
| 0 | 77 partial-reevaluation variants of `InMemoryNodeEntryTest` (53 in `incremental_in_memory_node_entry_test.rs`, 24 in `non_incremental_in_memory_node_entry_test.rs`) | partial reevaluation in the node entry (`isPartialReevaluation`, `PartialReevaluationMailbox`) |
| 0 | 2 `skipsBatchPrefetch_testTemporaryDepsContainsHashSet` (one per node-entry file) | `SkyKey.skipsBatchPrefetch`, `GroupedDeps.WithHashSet` |
| 0 | 5 `ParallelEvaluatorTest.partialReevaluation*` (`not_ported.rs`) | partial reevaluation in the evaluator |
| 0 | 4 `ParallelEvaluatorTest.skyKeyComputeState*` and `classToInstanceMapSkyKeyComputeState` (`not_ported.rs`) | the compute state and its cache |
| 0 | 6 external-dep tests: `enqueueDoneFuture`, `enqueueBadFuture`, `dependsOnKeyAndFuture`, `MemoizingEvaluatorTest.externalDep` (`not_ported.rs`), `InMemoryNodeEntryTest.signalExternalDep` (two node-entry files) | `dependOnFuture`, `addExternalDep` |
| 0 | 2 `testParallelSkyFunctionComputation_*` (`not_ported.rs`) | `getParallelEvaluationExecutor` on the regular pool |
| 0 | 5 restart-model tests: `dirtyChildEnqueuesParentDuringCheckDependencies_ThrowDoesntEnqueue` and `_NoThrow`, `cachedErrorCausesRestart`, `duplicateUnfinishedDeps_NoKeepGoing` (`memoizing_evaluator_test.rs`), `declaresDifferentDepsAfterRestart` (`parallel_evaluator_test.rs`) | the restartable `None` path and the restartable dirty-node life cycle, on test functions marked restartable |
| 2 | 1 `StateMachineTest.test_multipleStateMachinesInParallelDriver` (`state_machine_test.rs`) | `ConcurrentSkyFunctionEnvironment` |
| 4 | 1 `test_root_module_include_nested_include_survives_restart` (blaze_bzlmod `module_file_function_test.rs`) | `ModuleFileFunction` restartable with its compute state |
| 5 | 3 in blaze_sky_exec `rewinding_test.rs`: `building_parent_found_undone_child_not_tolerated_without_rewinding`, `parallel_track_shared_actions_rewound`, `flaky_action_fails_after_rewind_race_with_indirect_consumer_undone_during_input_checking` | restartable action execution, external deps, the batch prefetch |

- Stage 0 releases 101 tests, stage 2 one, stage 4 one, stage 5 three: 106 in all.
- The first three rows are the 84 partial-reevaluation tests (77 + 2 + 5). Revision 1's "87" in
  section 5 was wrong.
- The engine tests use test functions, which can be marked restartable at stage 0, so no engine
  test waits for a product stage.

Also corrected by each stage:
- the 22 skip comments outside the engine that cite the blocking evaluator (decision D5);
- the Java files whose Rust port keeps fewer `values_missing()` checks than Java, or none
  (restart-model.md, "Keeps fewer" and "Keeps none": 17 files, about 30 sites). Each is read in
  the stage of its function, before the flip:
  - stage 0: `SkyFunction` and the evaluator itself;
  - stage 2: PackageFunction;
  - stage 3: AspectFunction, ConfiguredTargetFunction, ConfiguredTargetFactory,
    PlatformLookupUtil;
  - stage 4: ModuleFileFunction, BazelModuleResolutionFunction;
  - stage 5: RecursiveFilesystemTraversalFunction, Discovery, IncludeParser,
    LegacyIncludeScanner, CppIncludeScanningContextImpl;
  - stage 6: EnvironmentBackedRecursivePackageProvider, TargetPatternUtil, StarlarkDocExtract;
- the two `// PORT: request order` sites:
  - blaze_sky_loading/src/package_pieces.rs:746 (stage 2);
  - blaze_sky_exec/src/action_execution_function.rs:250 (stage 5).

## 11. Deletion (stage 7), checkable (F10)

**Precondition.** Every registered function has been restartable for one checkpoint with the
measurements of section 9 met, both suite modes included. The checkpoint commit is named in the
stage-7 report.
- Mechanical check: `scripts/restart-inventory list` and a grep for `restartable(` show every
  registered name marked.
- Then the flag itself goes, and restartable becomes the only mode.

**Deleted:**
- **The blocking requests:** `eval_keys`, `eval_dep`'s inline compute, `eval_batch`,
  `BatchPool`, `BatchCompletion` and `BatchJoinGuard`, `Permits` rebalancing,
  `compute_on_fresh_thread`, `max_inline_depth`, `thread_stack_size`.
- **Option B:** `lookup_deferring`, `complete_deferred`, `eval_registered_deps`,
  `restart_requested`, `claimed_not_started`, `take_unstarted_claim`, and the take-back with
  `keep_unstarted_claims` in `remove_undone_newly_requested_deps`. Java's form of that function
  stays.
- **The wait graph:** `WaitGraph` (`stacks`, `key_owners`, `waiting`), `DoneKind::InCycle` as an
  immediate answer, and the owner-checked publication. `publish_outcome_of_claim` becomes Java's
  signal with a version.
- **The stall gate's parked waiters and `Parked`.** The activity account stays, as the pools'
  quiescence.
- **The CPU semaphore's informee hook** (`set_fetch_informees`).
- **Text that states the blocking model:**
  - the "Model" and "Threads" sections of blaze_skyframe/src/lib.rs;
  - the skip comments of evaluator.rs that cite the blocking evaluator (`NodeEntryVisitor.*`,
    `ParallelEvaluatorContext.*`, `SchedulerException.*`), which are replaced by ports;
  - environment.rs:93-109;
  - the Skyframe rules in PORTING.md that state the blocking model (root edits PORTING.md, a
    protected path).

**The check.** Every pattern below must have no match in `crates/` (tests included, comments
included) at the stage-7 commit. The report gives the commit and the empty output.

```
lookup_deferring|complete_deferred|eval_registered_deps|restart_requested|claimed_not_started|
take_unstarted_claim|keep_unstarted_claims|WaitGraph|key_owners|BatchPool|BatchCompletion|
BatchJoinGuard|compute_on_fresh_thread|max_inline_depth|thread_stack_size|Parked::|
set_fetch_informees|publish_outcome_of_claim|blocking evaluator|restartable\(
```

## 12. Acceptance cases (named by root)

Each is measured against the oracle before and after the stage named. A stage is accepted only
if its cases reach the oracle's behaviour, or are unchanged where they do not belong to it.

| Case | Today | Oracle | Expected after |
| --- | --- | --- | --- |
| `failing-build` skew (configuration thread, `~/.cache/blaze/work/config-cluster/doneness.md`, "Result"; `scripts/incremental/reuse-check --scenario failing-build`, fixture `depres`), 20 runs per side in fresh output bases | command 3's error is `no such target '//pkg:nonexistent'` 10 of 10; command 4 configures 15 targets 10 of 10 | `//pkg:nonexistent` 4, `in failing rule //de2:bad` 6; 14 targets 9, 15 once | stages 2 and 3. Each of the two errors appears in at least 4 of 20 runs, and 14 targets in at least 4 of 20. Each pass ends at the first missing value, and the first error of a pass wins, as in Java. The ratio is not fixed, so the bound is the minimum, not the oracle's split. |
| R6-1 (round 6 review, `docs/reviews/2026-12-04-skyframe-i3-round6.md`): `build --jobs=8 --experimental_skymeld_analysis_overlap_percentage=0` of 56 or more top-level targets reading one shared dependency | 24.6 s; actions under the shared dep run one at a time | 3.3 s | stage 5: within the oracle's band on the same workspace, and peak threads at the sum of the pool sizes |
| R6-2 (same review): `sleep 12` genrule `x` read by `a0..a7`, plus `b0..b39` of `sleep 1`, `--jobs=8` | 17.4 to 17.6 s; workers parked on `x` hold the queued roots back | 12.1 to 14.2 s | stage 5 for completion keys, stage 3 for configured targets: the `b` roots start while `x` runs, within the oracle's band |
| Include-scanning pools (execution thread, `~/.cache/blaze/work/exec-6/STATE.md`): `IncludeScannerLifecycleManager` pools and `executionPhaseEnding` | not ported; the include scanner runs on the action's thread | a slack pool of `--experimental_include_scanning_parallelism` threads, created at `executorCreated`, shut down at `executionPhaseEnding`; include scanning continues through futures | stage 5: ported with Java's pool and futures; the include-scanning tests of the upstream suite at their checkpoint-54 counts or better |
| R5-3 (thread count, round 5) | 48 to 67 threads for 120 targets at the default overlap; 137 to 143 below 100 | the pool sizes | stage 5 for completion keys; stage 7 for the rest |
| P1-1 / P1-2 (depres review) | equal to the oracle since option B | | unchanged through every stage (the review's `//de:two` and `//de2` cases, 5 runs each, with and without `-k`) |

## 13. Risks

- **Stage 0 touches the core of every evaluation.** It lands with no product function flipped,
  so its only effect is the new code paths under the engine's own tests. Each later flip is
  measured as in section 9.
- **The mixed mode's states 1 and 4 are new.** They are the main source of risk until stage 7,
  and each has its own tests in stage 0.
- **Order-dependent output.** Dep groups and error choice become Java's: one run per pass, and
  the first error of a pass. Expected outputs from the oracle may then match where Blaze's
  differed. Any that newly differ are reported, not adjusted.
- **Stage 1 touches 147 sites** of shared state in another owner's crates. It is behaviour-free,
  but it moves the analysis producers to `Arc`/`Mutex`. The time and memory rows of section 9
  apply to it too.

## 14. The review's findings and where they are answered

| Finding (docs/reviews/2026-12-04-restart-plan.md) | Answer |
| --- | --- |
| F1 stages by caller | section 3 (the table of SkyFunctions with a deferring caller), section 4 (stages by SkyFunction), appendix A |
| F2 compute-state type, handout, `close`, driver | section 5 |
| F3 (a) mixed-cycle hang, (b) release and detector order, (c) `Activity` only with a gate | section 6, state 4 |
| F4 dirty-node life cycle | sections 2, 4 (stage 0), 6 (state 1) |
| F5 test modes | section 8 |
| F6 inventory, `getState` sites, BZL_LOAD, bzlmod state, unstaged functions, the 17 files, the request-order sites | appendix A (checked by `scripts/restart-inventory check`), sections 4 and 10.2 |
| F7 back-out | section 7 |
| F8 three pools, thread names, visitor tests | sections 2 and 9 |
| F9 stall gate's quiescence release | section 6, state 4, step 1 |
| F10 deletion list and check | section 11 |
| F11 4 more RESTART tests, dep groups, events and profile, memory, time tolerance, failing-build minimum, `invalidateAll` before bubbling | sections 10.2, 9, 12, 5.1 |
| S3 eviction row | section 5.2 |
| S3 keep_going one flag | section 2 |
| S3 Reset and rewinding in both modes | section 4 (stage 0); `rewinding_evaluator_test` runs in both forced modes |
| S3 I3 days in family stages | section 4 |
| S4 invalidation lines | section 5.1 (:480, :576, :605, :797) |
| S4 environment.rs lines | section 10.1 (:93-109) |
| S4 87 vs 84 | section 10.2 |
| S4 stages 1 and 3 one owner | section 4, "Order and parallelism" |

## Appendix A. Every registered SkyFunction, with its stage

From `scripts/restart-inventory list` on 2026-12-12: 93 registrations, 91 distinct names. Two
names are registered twice: the placeholders in blaze_bzlmod/src/skyframe/extension_placeholder.rs
and the real functions in blaze_repo_rules/src/registration.rs. `scripts/restart-inventory check`
must report no missing name before each stage starts. A function added later is put in a stage
in the same change.

Legend for the notes:
- **gS:** Java keeps compute state, with the `getState` site.
- **def:** it contains a deferring caller today.

| Name | Crate | Stage | Owner | Notes |
| --- | --- | --- | --- | --- |
| `PACKAGE` | blaze_sky_loading | 2 | configuration | gS PackageFunction.java:520; def |
| `GlobsKey` | blaze_sky_loading | 2 | configuration | gS GlobsFunction.java:111; def; `ConcurrentSkyFunctionEnvironment` |
| `GlobDescriptor` | blaze_sky_loading | 2 | configuration | gS GlobFunctionWithRecursionInSingleFunction.java:82; def |
| `PackageLookupKey` | blaze_sky_loading | 2 | configuration | gS PackageLookupFunction.java:161 |
| `ContainingPackageLookupKey` | blaze_sky_loading | 2 | configuration | |
| `IgnoredSubdirectoriesKey` | blaze_sky_loading | 2 | configuration | |
| `BzlLoadKey` | blaze_sky_loading | 2 | configuration | no `getState`; inlining off at the pin |
| `BzlCompileKey` | blaze_sky_loading | 2 | configuration | |
| `StarlarkBuiltinsKey` | blaze_sky_loading | 2 | configuration | |
| `RepoFileKey` | blaze_sky_loading | 2 | configuration | |
| `RepoPackageArgsKey` | blaze_sky_loading | 2 | configuration | |
| `PackageDeclarationsKey` | blaze_sky_loading | 2 | configuration | request-order site package_pieces.rs:746 |
| `MacroInstanceKey` | blaze_sky_loading | 2 | configuration | |
| `NonFinalizerPackagePiecesKey` | blaze_sky_loading | 2 | configuration | |
| `EvalMacroKey` | blaze_sky_loading | 2 | configuration | |
| `PackageErrorKey` | blaze_sky_loading | 2 | configuration | |
| `PackageErrorMessageKey` | blaze_sky_loading | 2 | configuration | |
| `ProjectFilesLookupKey` | blaze_sky_loading | 2 | configuration | gS ProjectFilesLookupFunction.java:49 |
| `ProjectKey` | blaze_sky_loading | 2 | configuration | |
| `BuildConfigurationKey` | blaze_build_config | 2 | configuration | |
| `BuildConfigurationKeyValueKey` | blaze_build_config | 2 | configuration | def (the driver) |
| `BaselineOptionsKey` | blaze_build_config | 2 | configuration | |
| `PlatformMappingSkyKey` | blaze_build_config | 2 | configuration | |
| `PlatformValueKey` | blaze_build_config | 2 | configuration | |
| `CONFIGURED_TARGET` | blaze_sky_analysis | 3 | Analysis 2 | gS ConfiguredTargetFunction.java:287; def; CPU semaphore |
| `ASPECT` | blaze_sky_analysis | 3 | Analysis 2 | gS AspectFunction.java:283; def |
| `TOP_LEVEL_ASPECTS` | blaze_sky_analysis | 3 | Analysis 2 | gS ToplevelStarlarkAspectFunction.java:134; def |
| `CqueryTransitionResolverKey` | blaze_sky_analysis | 3 | Analysis 2 | def |
| `LOAD_ASPECTS` | blaze_sky_analysis | 3 | Analysis 2 | |
| `RegisteredExecutionPlatformsKey` | blaze_sky_analysis | 3 | Analysis 2 | |
| `RegisteredToolchainsKey` | blaze_sky_analysis | 3 | Analysis 2 | |
| `SingleToolchainResolutionKey` | blaze_sky_analysis | 3 | Analysis 2 | |
| `ToolchainContextKey` | blaze_sky_analysis | 3 | Analysis 2 | |
| `StarlarkBuildSettingsDetailsKey` | blaze_sky_analysis | 3 | Analysis 2 | |
| `BuildOptionsScopeKey` | blaze_sky_analysis | 3 | Analysis 2 | |
| `ParsedFlagsKey` | blaze_sky_analysis | 3 | Analysis 2 | |
| `FlagSetKey` | blaze_sky_analysis | 3 | Analysis 2 | |
| `RepositoryDirectoryKey` | blaze_sky_loading | 4 | Server 2 | gS RepositoryFetchFunction.java:180; worker environment |
| `LocalRepositoryLookupKey` | blaze_sky_loading | 4 | Server 2 | |
| `RepositoryMappingKey` | blaze_sky_loading | 4 | Server 2 | |
| `SingleExtensionEvalKey` | blaze_repo_rules (placeholder in blaze_bzlmod) | 4 | Server 2 | gS RegularRunnableExtension.java:232; worker environment |
| `SingleExtensionKey` | blaze_repo_rules (placeholder in blaze_bzlmod) | 4 | Server 2 | |
| `SingleExtensionUsagesKey` | blaze_repo_rules | 4 | Server 2 | |
| `ModuleExtensionRepoMappingEntriesKey` | blaze_repo_rules | 4 | Server 2 | |
| `RepoDefinitionKey` | blaze_repo_rules | 4 | Server 2 | |
| `RepoEnvironmentKey` | blaze_repo_rules | 4 | Server 2 | |
| `DirectoryTreeDigestKey` | blaze_repo_rules | 4 | Server 2 | |
| `BazelModTidyKey` | blaze_repo_rules | 4 | Server 2 | |
| `BazelFetchAllKey` | blaze_repo_rules | 4 | Server 2 | |
| `VendorFileKey` | blaze_repo_rules | 4 | Server 2 | |
| `ModuleFileKey` | blaze_bzlmod | 4 | Server 2 | gS ModuleFileFunction.java:191, :293 |
| `BazelModuleResolutionKey` | blaze_bzlmod | 4 | Server 2 | gS BazelModuleResolutionFunction.java:105 |
| `BazelDepGraphKey` | blaze_bzlmod | 4 | Server 2 | |
| `BazelModuleInspectorKey` | blaze_bzlmod | 4 | Server 2 | |
| `BazelLockFileKey` | blaze_bzlmod | 4 | Server 2 | |
| `RegistryKey` | blaze_bzlmod | 4 | Server 2 | |
| `RepoSpecKey` | blaze_bzlmod | 4 | Server 2 | |
| `YankedVersionsKey` | blaze_bzlmod | 4 | Server 2 | |
| `ClientEnvironmentKey` | blaze_bzlmod | 4 | Server 2 | |
| `ActionExecutionKey` | blaze_sky_exec | 5 | Execution 3 | gS ActionExecutionFunction.java:265; futures; request-order site action_execution_function.rs:250 |
| `ArtifactKey` | blaze_sky_exec | 5 | Execution 3 | |
| `ArtifactNestedSetKey` | blaze_sky_exec | 5 | Execution 3 | |
| `DirectoryArtifactTraversalRequest` | blaze_sky_exec | 5 | Execution 3 | |
| `TargetCompletionKey` | blaze_sky_exec | 5 | Execution 3 | stallable |
| `AspectCompletionKey` | blaze_sky_exec | 5 | Execution 3 | stallable |
| `TestCompletionKey` | blaze_sky_exec | 5 | Execution 3 | |
| `BuildDriverKey` | blaze_sky_exec | 5 | Execution 3 | gS BuildDriverFunction.java:161 |
| `TargetPatternKey` | blaze_sky_loading | 6 | Query | |
| `TargetPatternSequence` | blaze_sky_loading | 6 | Query | |
| `PrepareDepsOfPatternKey` | blaze_sky_loading | 6 | Query | |
| `PrepareDepsOfTargetsUnderDirectoryKey` | blaze_sky_loading | 6 | Query | |
| `CollectTargetsInPackageKey` | blaze_sky_loading | 6 | Query | |
| `CollectPackagesUnderDirectoryKey` | blaze_sky_loading | 6 | Query | |
| `RecursivePkgKey` | blaze_sky_loading | 6 | Query | |
| `TransitiveTargetKey` | blaze_sky_loading | 6 | Query | |
| `TransitiveTraversalKey` | blaze_sky_loading | 6 | Query | |
| `TargetPatternPhaseKey` | blaze_sky_top | 6 | Query | |
| `TestsForTargetPatternKey` | blaze_sky_top | 6 | Query | |
| `TestExpansionKey` | blaze_sky_top | 6 | Query | |
| `TargetPatternErrorKey` | blaze_sky_top | 6 | Query | |
| `GenQueryScopeKey` | blaze_rules | 6 | Query | gS GenQueryPackageProviderFactory.java:189; partial reevaluation |
| `FileStateKey` | blaze_sky_loading | 6 | Sweep | |
| `DirectoryListingStateKey` | blaze_sky_loading | 6 | Sweep | |
| `FileSymlinkCycleUniquenessKey` | blaze_sky_loading | 6 | Sweep | |
| `FileSymlinkInfiniteExpansionUniquenessKey` | blaze_sky_loading | 6 | Sweep | |
| `FileKey` | blaze_sky_loading | 6 | Sweep | |
| `DirectoryListingKey` | blaze_sky_loading | 6 | Sweep | |
| `ACTION_LOOKUP_CONFLICT_FINDING` | blaze_sky_top | 6 | Sweep | |
| `TOP_LEVEL_ACTION_LOOKUP_CONFLICT_FINDING` | blaze_sky_top | 6 | Sweep | |
| `WorkspaceStatusKey` | blaze_sky_top | 6 | Sweep | |
| `CoverageReportKey` | blaze_sky_top | 6 | Sweep | |

Java's 17th `getState` site, SkyValueRetrieverUtils.java:72, belongs to remote analysis caching,
which is out of scope.
