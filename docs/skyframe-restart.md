# The restart model in blaze_skyframe: plan (option A), revision 4

I3, owner of blaze_skyframe. Revision 4, 2026-12-12. Code cited at `084c8c44`: the PASS of the
second engine re-check (docs/reviews/2026-12-12-performance-engine-recheck2.md) and the STOP of the
engine-diff review at the same commit (docs/reviews/2026-12-12-engine-diff-57b.md, NEW-1: the
take-back of option B counts a signal for a dep marked clean with an error without keep_going,
which signals no parent, AbstractParallelEvaluator.java:347-372). Its repair (with OPEN-1, N-5 and
O-2) is staged for checkpoint 57c and re-checked there. Stage 0 is cut on the engine with those
repairs in (risk 7, section 13): stage 0b needs them; stage 0a does not, and in root's order
(2026-12-12) comes after checkpoint 57c too. Earlier revisions:

- revision 1, 2026-12-04, sha256 `ce5dbe99…`, `~/.cache/blaze/work/i3/skyframe-restart-2026-12-04.md`,
  reviewed in part (docs/reviews/2026-12-04-restart-plan.md, no verdict);
- revision 2, sha256 `a42b253b…` (at `60ff9325`), `~/.cache/blaze/work/i3/skyframe-restart-r2.md`,
  STOP (docs/reviews/2026-12-12-restart-plan-r2.md: P1-1; P2-1 to P2-6; 14 P3; 4 P4);
- revision 3, sha256 `62f999b2…` (at `43ffe9b6`), `~/.cache/blaze/work/i3/skyframe-restart-r3.md`,
  PASS (docs/reviews/2026-12-12-restart-plan-r3.md, `a81b17c7`), with N-1 to N-10 owed.

Revision 3 answered every P1 and P2 of the second review in the text, with the Java lines
(section 15). Revision 4 answers N-1 to N-10 of the third review in the text where the plan
changes; section 16 maps each to its answer.

This is a plan for review. No code of the restart model is written before a revision passes, the
type-only stage 1 included (root, 2026-12-12).

Background: `~/.cache/blaze/work/i3/restart-model.md` (sections a to c). Option B, the deferring
lookup, has been in since checkpoint 56.

Java paths are relative to `src/main/java/com/google/devtools/build/` at the pin. Rust lines are
of `084c8c44`.

## 1. The engine today

The engine at the freeze is still blocking. A request of an undone dep computes it on the
requesting thread, or waits for the thread that computes it. The pieces that matter here:

- **Roots and batches.**
  - Root workers take the roots from `root_queue`.
  - A batch request (`eval_batch`, evaluator.rs:4888) is cut into chunks and run on `BatchPool`
    helper threads.
  - `Permits` bounds the computing threads. A thread that blocks gives its permit back, and
    another thread starts.
  - The requester joins the batch through `BatchCompletion`.
- **Node state.** A `NodeState` has `committed_outcome`, plus a boxed `InFlightState` (owner,
  other outcome) while a thread computes it. A computation commits through the node entry
  (`setValue`'s port), then publishes the outcome under the same hold of the node's lock
  (`publish_outcome_of_claim`, `publish_locked`). The graph is `InMemoryGraphImpl` with 128 shards.
- **Waits and cycles.** `WaitGraph` records which thread computes which key and which thread
  waits for which. A request that closes a cycle of threads is answered at once with
  `DoneKind::InCycle`. At the end of the evaluation `SimpleCycleDetector` (or
  `ShortCircuitingCycleDetector`) runs over the undone roots. A dep committed and rewound before
  its outcome was published answers `DoneKind::Rewound`.
- **Parking.** A thread waits in one of the waits of `Parked`: for a node's outcome, a joined
  thread, or the stall gate. The wait for a node ends when it "has an outcome or no owner"
  (`some_parked_condition_met`, evaluator.rs:2224-2240). `Activity` exists only with a stall
  gate; `release_gate_if_quiescent` releases the gate without the go-ahead when no thread runs.
- **Option B.** `lookup_deferring` (environment.rs:632-676) registers undone deps with the graph
  during the run (`register_deferred_deps`, evaluator.rs:4699-4783: reverse dep, claim, a signal
  for a done dep); `complete_deferred` computes them. `restart_requested`, `take_unstarted_claim`
  and the take-back in `remove_undone_newly_requested_deps` (evaluator.rs:3747-3862) undo that
  registration when the function ends with deps deferred. Signals only count
  (`signal_parents_and_enqueue_if_ready`, evaluator.rs:4475-4499, enqueues nothing).
- **Dirty nodes.** A dirty node checks its old dep groups by blocking (`eval_keys` per group).

Section 11 lists what each of these becomes.

## 2. Target state

The engine becomes Java's.

### 2.1 Executors: four shapes, fork-join order (P2-2)

Java has four executor shapes, chosen per evaluation:

| Shape | Java | Used by | Pools and names |
| --- | --- | --- | --- |
| (1) default | no executor in the context: `AbstractQueueVisitor.create("skyframe-evaluator-memoizing", parallelism, …)` (AbstractInMemoryMemoizingEvaluator.java:170-176) | target patterns (SkyframeExecutor.java:2078-2088), execution without merging (:1950-1962, `--jobs`), bzlmod commands, query, the package loader | one pool `skyframe-evaluator-memoizing` |
| (2) analysis | `QuiescingExecutorsImpl.getAnalysisExecutor` (lib/runtime/QuiescingExecutorsImpl.java:132-145) | analysis (SkyframeBuildView.java:694) | with a CPU-heavy size > 0: `skyframe-evaluator` (`--loading_phase_threads`… `analysisParallelism`) and `skyframe-evaluator-cpu-heavy` (`--experimental_skyframe_cpu_heavy_skykeys_thread_pool_size`); with 0: one `skyframe-evaluator` visitor |
| (3) merged | `getMergedAnalysisAndExecutionExecutor` (:147-166) | Skymeld (SkyframeExecutor.java:2330-2332) | the two above plus `skyframe-evaluator-execution` of `--jobs` |
| (4) merged, async | the same with `--experimental_async_execution` (:158-160) | Skymeld with the flag | the execution pool is a `WorkStealingThreadPoolExecutor` of virtual threads capped at `--experimental_async_execution_max_concurrent_actions` |

- Which pool a key runs on (NodeEntryVisitor.java:243-258): a `CPUHeavySkyKey` on the CPU-heavy
  pool; an `ExecutionPhaseSkyKey` on the execution pool when it exists; every other key on the
  regular pool. Appendix A gives the pool of every registered function (P3-12).
- Every pool is a `NamedForkJoinPool` with `asyncMode` false (lib/concurrent/NamedForkJoinPool.java:34-40).
  A task submitted from a worker of the same pool is forked onto that worker's own queue
  (ForkJoinQuiescingExecutor.java:80-87), so with one thread the last child forked runs first. The
  Rust pool reproduces that order: a per-worker LIFO deque for tasks submitted by a worker of the
  pool, a FIFO queue for submissions from outside, stealing from the other end. The order is
  observable (which error is found first without `-k`, the order of events at
  `--loading_phase_threads=1` and `--jobs=1`).
- Only `ForkJoinQuiescingExecutor` forks (ForkJoinQuiescingExecutor.java:80-87): shape (1).
  `MultiExecutorQueueVisitor` extends `AbstractQueueVisitor` and calls `execute` on its pools
  (lib/concurrent/MultiExecutorQueueVisitor.java:60-164), and analysis uses it whenever the
  CPU-heavy size is above 0 (QuiescingExecutorsImpl.java:134-141): shapes (2) and (3). Whether
  `execute` called from a worker of the pool goes to that worker's own queue is a property of the
  JDK's `ForkJoinPool`, whose source is not in the pin's tree. So the order is not taken from the
  fork rule for every shape: stage 0a runs **two probes against the oracle, named apart**, each at
  one thread (the events and the first error of a two-error graph): `fork-order-default` (shape
  (1): `query` or a target-pattern evaluation at `--loading_phase_threads=1`) and
  `fork-order-analysis` (shape (2): analysis with `--loading_phase_threads=1` and a CPU-heavy pool
  of one thread). Each shape's pool takes its order (own-queue LIFO, or FIFO submission) from its
  probe, with the probe's output recorded in stage 0a's report, before the pool lands (N-5 of the
  third review).
- Thread names are Java's (`<name>-<n>` for fork-join workers), because they reach the profile.
  "Pool size" in sections 9 and 12 means the size of the pool a key runs on in the shape of its
  evaluation, by this table.
- Shape (4) is not ported (root's ruling, 2026-12-12). Virtual threads have no Rust counterpart,
  and the flag changes what the command does, so by docs/not-ported.md it is an ERROR naming the
  flag, with exit code 2. The flag is read in four places: QuiescingExecutorsImpl.java:102, :157;
  DynamicExecutionModule.java:81; IncludeScanningModule.java:327-375;
  SkyframeActionExecutor.java:366-369. An `unported!` in the merged executor would let the other
  three see `true` and take paths that are not ported. So the ERROR is raised where
  `BuildRequestOptions` is processed for a command, for every command that has those options,
  before any of the four reads it (N-6 of the third review). The site is in the execution
  thread's file (`blaze_optdefs/src/command/build_request_options.rs` and its processing in
  blaze_runtime); root writes the not-ported row when the site lands. No reader of the flag
  needs a branch for `true` after that.

### 2.2 A request reads; registration happens after the run (P1-1)

- In a restartable function, a request only reads the graph and records the key among the run's
  newly requested deps, with its value or a null marker: `lookupRequestedDep` and
  `getValueOrNullMarker` (SkyFunctionEnvironment.java:493-512, :519-530), the graph read with
  `graph.get(skyKey, Reason.DEP_REQUESTED, depKey)` and `getBatch` (:549, :583-591). It creates no
  node, adds no reverse dep, takes no claim and causes no signal. A missing value sets values
  missing; the dep is never evaluated.
- After `compute` returns `None`, the engine does, once and in Java's order
  (AbstractParallelEvaluator.java:693-780):
  1. `env.addTemporaryDirectDepsTo(nodeEntry)` (:696);
  2. the empty-new-deps check and the commit of a child error (:702-716);
  3. `addExternalDep` before any child is enqueued (:721-723);
  4. `createIfAbsentBatchAsync` for the new deps not in the last evaluation (:741-743);
  5. `handleKnownChildrenForDirtyNode` for the deps of the last evaluation (:752-757) and
     `enqueueChild` for the others (:759-770): reverse dep, `ALREADY_EVALUATING`, signal for a
     dep found done, enqueue of an unstarted dep;
  6. `registerExternalDeps` (:771-777);
  7. nothing after it (:779-780).
- Hence nothing can signal a node while its function runs, and one run of a node exists at a
  time; section 5 rests on that. The only exception in Java is a key that supports partial
  reevaluation, which has its own state for it (NodeEntryVisitor.java:207-225; section 5.4).
- A throw without keep_going, a child error and a `Reset` then need no take-back: Java's
  `removeUndoneNewlyRequestedDeps` (SkyFunctionEnvironment.java:854-870, called at
  AbstractParallelEvaluator.java:975) edits the environment's sets only, and the restartable path
  ports that form. On the child-error path only the edge to the child in error is added (:625-684);
  on `Reset` the rewinding code of :569-580. No node or reverse dep that Java does not create is
  created, so graph listeners see Java's `ADD_REVERSE_DEP` and `SIGNAL` order, which the
  listener-ordered tests released in stage 0 (`cachedErrorCausesRestart`,
  `dirtyChildEnqueuesParentDuringCheckDependencies_*`) check.
- B's registration at the request stays for blocking functions only, and only for blocking deps,
  with its take-back, until both are deleted in stage 7. A blocking function's deferring lookup
  of a restartable dep registers nothing at the request: it is the blocking request of state 1
  (section 6, state 8; N-1 of the third review).
- Signals: stage 0 makes `signal_parents_and_enqueue_if_ready` enqueue a parent that became ready
  when the parent is restartable (`signalDep` → `enqueueEvaluation`), and only count for a
  blocking parent, as today.

### 2.3 The rest of the target

- **Restart from the top.** The next run reads earlier runs' deps as previously requested deps
  (`batchPrefetch`, SkyFunctionEnvironment.java:230, :234). Work that must survive lives in the
  compute state (`stateCache`, AbstractParallelEvaluator.java:104-108; section 5).
- **Dirty nodes.** `maybeHandleDirtyNode` and `handleKnownChildrenForDirtyNode`
  (AbstractParallelEvaluator.java:233-412) enqueue the next old dep group and return. The last
  signal continues the check.
- **Errors thrown with values missing.** With keep_going for the key: ignored, and the function
  restarted (:482-487). Without: the undone newly requested deps are removed (:975).
- **External deps.** `dependOnFuture` / `addExternalDep` re-enqueue the node when the futures
  complete. The quiescing executor counts the combined future as outstanding work until then
  (NodeEntryVisitor.java:170, `quiescingExecutor.dependOnFuture`).
- **Cycles.** Found after the evaluation quiesces with nodes undone
  (`ParallelEvaluator.waitForCompletionAndConstructResult`). `SimpleCycleDetector` commits errors
  to the nodes on and above the cycle (SimpleCycleDetector.java:182-183, :269-270); it does not run
  their functions.
- **Stallable keys** are queued and run on the go-ahead (`MultiExecutorQueueVisitor`,
  `shouldStallAwaitingSignal`). Tasks that never get the go-ahead are not run
  (MultiExecutorQueueVisitor.java:99-110, :150-158). They are never parked.
- **keep_going per key (P2-5).** Java reads keep_going per key: `ParallelEvaluatorContext.keepGoing`
  is a `Predicate<SkyKey>` (ParallelEvaluatorContext.java:47, :144-146;
  AbstractParallelEvaluator.java:123), supplied by the overridable
  `AbstractInMemoryMemoizingEvaluator.getKeepGoingPredicate` (:196-203) and read at
  AbstractParallelEvaluator.java:264, :364, :487, :496, :512, :609, :628 and ParallelEvaluator.java
  :219, :516, :539, :670. Revision 2's "a constant at the pin" was wrong. Stage 0 ports it: the
  evaluator takes a keep_going predicate (default: the evaluation's flag for every key, as
  `getKeepGoingPredicate` returns), every site above reads it per key, and
  `custom_keep_going_predicate_different_per_key` (not_ported.rs:146, Java test :4283) is released
  in stage 0. No product class overrides the predicate at the pin, so product behaviour does not
  change.

## 3. The mode flag, by SkyFunction

- **Per function.** The flag belongs to a `SkyFunctionName`, set with
  `EvaluatorBuilder::restartable(name)`. Where the marks go: section 3.3 (P3-10).
- **What a request does.** In a restartable function: section 2.2 (read and record). In a
  blocking function: as today.
- **`None` from a function.** Restartable: section 2.2's steps, and the node is re-enqueued by its
  last signal. Blocking: unchanged.
- **Converting a function** means: request deps; check `values_missing()` and return `Ok(None)`;
  keep expensive work in the compute state. Code written that way is right in both modes, because
  in blocking mode a request never reads missing for a dep that can still be computed.

### 3.1 The deferring callers in a restartable function (P2-6)

Revision 2 said the `Driver` calls `complete_deferred`. It does not: `state.rs` defers at :349 and
:367, and the seven callers loop on `complete_deferred` themselves. Revision 3 changes neither the
`Driver` (it keeps mirroring Java's: `drive` returns whether the machines are done) nor the
callers' loops:

- In a restartable function, `lookup_deferring` is the plain request of section 2.2: it reads,
  records, sets values missing, and defers nothing. So `env.has_deferred()` is false.
- Each of the seven loops has the form `loop { drive; if env.has_deferred() && … { …
  complete_deferred …; continue } … }`. With nothing deferred its condition is false at once, the
  loop body runs once, and control falls through to the code after the drive, which is Java's
  code after `drive` (return null when not done, or throw):

  | Loop (`084c8c44`) | Condition that is false in restartable mode | Falls through to |
  | --- | --- | --- |
  | `transition_applier.rs:322-340` | `env.has_deferred() && (!has_error \|\| env.keep_going())` | :341-350 (error, `!complete` → `None`, result) |
  | `dependency_map_producer.rs:326-345` | the same | :347-351 (the outcome; the caller checks `values_missing`) |
  | `configured_target_and_data_producer.rs:330-353` | the same | :355 (the outcomes; the caller checks) |
  | `globs.rs:907-922` (GLOBS) | `env.has_deferred() && (error.is_none() \|\| keep_going)` | :923-924 (`handle_exceptions`, `None`) |
  | `globs.rs:1106-1117` (GLOB) | the same | :1118-1119 |
  | `blaze_build_config/src/skyframe.rs:610-626` | `(… keep_going \|\| … !complete) && env.has_deferred()` | :627-631 |
  | `package_function.rs:879-893` | `env.has_deferred() && (…)` | :895-904 (`pfe` throw, `values_missing` → `None`) |

- `PACKAGE`'s direct `lookup_deferring` (`package_function.rs:1205`) is the plain request in
  restartable mode, and its loop is the last row. No caller is converted at its flip.
- In blocking mode the same code is B's, as today. So flipping a function back is legal for every
  deferring caller, `PACKAGE` included (section 7).
- The loops and `lookup_deferring` go in stage 7 (section 11).
- The check of `evaluator.rs:2919-2926` ("`None` while the deps it deferred were not completed")
  cannot fire in restartable mode, where nothing is deferred; it stays for blocking mode.

What stage 2 or 3 does to a deferring caller at its flip is therefore nothing but reading it
against Java's code after `drive` (section 10.3). The shared producer files
(`transition_applier.rs`, `build_configuration_key_producer.rs`, `platform_lookup_util.rs`) are
not converted for a mode by any stage; stage 1 changes their types only.

### 3.2 The SkyFunctions with a deferring caller

| SkyFunction (key) | Deferring site | Stage |
| --- | --- | --- |
| `PACKAGE` | `package_function.rs`: loop :879-893, `lookup_deferring` :1205 | 2 |
| `GlobsKey` (GLOBS) | `globs.rs:907-922` | 2 |
| `GlobDescriptor` (GLOB) | `globs.rs:1106-1117` | 2 |
| `BuildConfigurationKeyValueKey` | `blaze_build_config/src/skyframe.rs:610-626` | 2 |
| `CONFIGURED_TARGET` | the producers (dependency_map_producer, transition_applier, configured_target_and_data_producer), through `dependency_resolver` | 3 |
| `ASPECT` | the same producers | 3 |
| `CqueryTransitionResolverKey` | the same producers | 3 |
| `TOP_LEVEL_ASPECTS` | `transition_applier`, through `target_and_configuration_producer` | 3 |

### 3.3 Where the marks go (P3-10)

`blaze_sky_loading/src/skyframe_executor.rs:399-500` registers functions of stages 2, 4 and 6 for
four owners. The `restartable(name)` marks do not go at the registration lines. Each stage adds one
function in its owner's crate, `mark_restartable_stage_<n>(builder: &mut EvaluatorBuilder)`, called
once from the place that builds the evaluator (one line per stage, added by root at the stage's
checkpoint). Server 2's three names in blaze_sky_loading (`RepositoryDirectoryKey`,
`RepositoryMappingKey`, `LocalRepositoryLookupKey`) are marked from blaze_repo_rules. No owner
edits another owner's registration file for a mark.

## 4. Stages, owners and the estimate

Days are thread-days of the owners named. Reviewers' days are counted separately at the end.

| Stage | Contents | Owner thread | Days |
| --- | --- | --- | --- |
| 0a | **Executors under the blocking engine.** The `lib/concurrent` classes and the pools of 2.1, the two order probes, the activity account; the blocking engine runs every product evaluation on the new pools (P4-3). No mode flag, no restartable path. See 4.1. Its own checkpoint, with section 9's measurements, so that a regression of the pools is told apart from one of the restartable path (N-9 of the third review). | I3; the files outside blaze_skyframe in 4.1 by their owners | 10-13 (I3) + 2-3 (others) |
| 0b | **The restartable path and the mixed mode.** The mode flag, 2.2, 2.3, section 5, the states of section 6, the test modes of section 8, the released tests of 10.2. Starts on the engine of checkpoint 57c (NEW-1, OPEN-1, N-5, O-2 repaired). No product function changes mode. See 4.1. | I3 | 15-22 |
| 1 | **Driver ownership** (section 5.5). `StateMachine` and `Driver` become `Send + 'static` in the eight files of 5.5, `build_configuration_key_producer.rs` included (P3-1). Types only: every test of the touched crates passes unchanged. | I3 (state.rs), configuration thread (globs.rs, blaze_build_config), Analysis 2 (producers) | 6-9 |
| 2 | **Loading and configuration.** The functions marked 2 in appendix A. GLOBS with `ConcurrentSkyFunctionEnvironment` and `SkipsBatchPrefetch` (P3-5). The files of 10.3 for stage 2. | configuration thread (+ I3) | 6-9 |
| 3 | **Configured targets and aspects.** The functions marked 3. The CPU semaphore becomes Java's (released in `compute`'s finally, ConfiguredTargetFunction.java:403-412); its informee hook stays for blocking mode until stage 7. | Analysis 2 (+ I3; blaze_rules' owner for `gen_query.rs` and `starlark_doc_extract.rs`) | 7-10 |
| 4 | **bzlmod and repositories.** The functions marked 4. `REPOSITORY_DIRECTORY` and `SINGLE_EXTENSION_EVAL` on the worker environment (section 5.6). `ModuleFileFunction` and `BazelModuleResolutionFunction` keep compute state. | Server 2 (+ I3; blaze_remote's owner for `remote_repo_contents_cache_impl.rs`) | 8-12 |
| 5 | **Execution.** The functions marked 5, `ActionTemplateExpansionKey` included (P2-3): `ACTION_EXECUTION` with `ActionExecutionState` and the shared action futures, input-discovery restarts and rewinding; artifact, completion and test functions; `BuildDriverFunction`. Stallable keys queued as Java does. The include-scanning pools. | Execution 3 (+ I3; blaze_rules' owner for `cpp_include_scanning_context_impl.rs`) | 9-13 |
| 6 | **The rest.** Every remaining function in appendix A. | Query; Sweep | 5-7 |
| 7 | **Deletion**, checked as in section 11. | I3, with Execution 3 for the stall gate | 4-5 |

### 4.1 Stage 0 in detail (P2-2)

**Java classes ported, the crate each lands in, the owner:**

| Java | Lands in | Owner |
| --- | --- | --- |
| lib/concurrent: `AbstractQueueVisitor` (664 lines), `ForkJoinQuiescingExecutor`, `NamedForkJoinPool` (as a Rust fork-join pool, 2.1), `MultiExecutorQueueVisitor` (164), `QuiescingExecutor`, `MultiThreadPoolsQuiescingExecutor`, `ErrorClassifier` (with `AbstractQueueVisitor.ExecutorOwnership`, AbstractQueueVisitor.java:222) | new files under `blaze_util/src/concurrent/`. `blaze_util/src/concurrent.rs` holds no code of these classes, only `PORT: skipped` lines (237 in all): `AbstractQueueVisitor`'s at :12-34, and 24 more lines for the other six classes elsewhere in the file. A skip line whose class is ported is removed in the same swap; the file gets the `mod` lines and a new header, since its header (:1-10) states the blocking model and ruling 2 of 2026-11-19 (N-7 of the third review) | I3, by root's grant of 2026-12-12 for stage 0a: the new files and `concurrent.rs` itself (module lines, header, skip lines). The rest of blaze_util stays the sweep thread's. A decisions entry by root supersedes ruling 2 of 2026-11-19 for these classes before the first swap |
| skyframe: `NodeEntryVisitor` (263), `ParallelEvaluatorErrorClassifier`, `PartialReevaluationMailbox` (201), `ClassToInstanceMapSkyKeyComputeState`, the restart bookkeeping of `SkyFunctionEnvironment` (1,312) and `AbstractParallelEvaluator` (1,143) for the restartable path, `UnnecessaryTemporaryStateDropperReceiver` | blaze_skyframe | I3 |
| lib/runtime: `QuiescingExecutorsImpl` (the four shapes from options) | blaze_runtime (where `command_environment.rs` and `workspace.rs` refer to `QuiescingExecutors` today) | blaze_runtime's owner, named by root |
| lib/skyframe: the executor handed to analysis (SkyframeBuildView.java:694), to the merged phase (SkyframeExecutor.java:2330-2332), none to the default evaluations | `blaze_sky_top/src/skyframe_build_view.rs`, `blaze_sky_top/src/skyframe_executor.rs` | their owners, named by root |

**Engine work (I3), stage 0a:**
- the pools of 2.1 and the activity account (state 4), under the blocking engine;
- the two order probes (2.1);
- the visitor tests (section 9);
- every engine test, the rewinding tests and the take-back tests of option B passing on the new
  pools, with section 9's measurements against the tree before stage 0a.

**Engine work (I3), stage 0b:**
- the slot rule of section 6, state 1; state 8;
- the mode flag; the read-and-record request and the post-`compute` registration (2.2);
- restart bookkeeping: previously requested deps, `batchPrefetch`, `doneBuilding`,
  `getDepErrorKey`, `ensurePreviouslyRequestedDepsFetched`;
- the dirty-node life cycle for restartable nodes; the :482-487 and :975 rules; `Reset` and
  rewinding on the restartable path (AbstractParallelEvaluator.java:569-580, :795-800, :966-1068);
- the compute state and its cache, with the mailbox (section 5);
- `dependOnFuture` / `addExternalDep`; partial reevaluation; the keep_going predicate (2.3);
- event, progress-receiver and profile behaviour per run (section 9);
- the two test modes (section 8);
- 101 RESTART test bodies written from Java (section 10.2), plus
  `custom_keep_going_predicate_different_per_key`, plus `register_dependencies_is_not_ported`
  (engine_test.rs:523) replaced by Java's `registerDependencies` behaviour;
- the mixed-mode quiescence and its test matrix (section 6, states 4 and 8), including the
  clean-marked cached-error dep of NEW-1 (state 8);
- `scripts/restart/compare-dep-groups` (section 9), 2 days of 0b's 15-22.

### 4.2 Order and parallelism

- Stage 0a first, then 0b. Stage 0a may start once this revision is committed (root, 2026-12-12);
  0b starts on checkpoint 57c. Stage 1 before stages 2 and 3.
- Stages 2 and 3 have different owners and can run in parallel. They share no file for a mode
  change (3.1); `build_configuration_key_producer.rs` and `platform_lookup_util.rs` are read in
  stage 2, their first function's stage (10.3), and stage 3 reads them again against its own
  callers without editing them for a mode.
- Stage 4 can run in parallel with 2 and 3 (marks per 3.3).
- Stage 5 waits for 3, because its completion keys request configured targets.
- Stage 6 can run in parallel with 5.
- The order is by owner, not by depth: blocking functions stay above restartable ones the longest
  (target patterns over `PACKAGE`; completion keys over `CONFIGURED_TARGET`). Section 6, state 1
  is what makes that direction safe.

### 4.3 The estimate

| Item | Days |
| --- | --- |
| Stage 0a, I3 | 10-13 |
| Stage 0b, I3 | 15-22 |
| Stage 0, executor wiring in other owners' crates | 2-3 |
| Stage 1 (eight files, about 200 `Rc`/`RefCell` uses, types of blaze_analysis and blaze_packages the producers borrow) | 6-9 |
| Stage 2 | 6-9 |
| Stage 3 | 7-10 |
| Stage 4 (the worker environment is a design, section 5.6) | 8-12 |
| Stage 5 | 9-13 |
| Stage 6 (24 functions, the file functions, the only partial-reevaluation user) | 5-7 |
| Stage 7 (PORTING.md text by root; lib.rs; 22 skip comments; about 75 lines of blocking-model wording) | 4-5 |
| Owners' answers to findings and re-checks, eight stages | 8-12 |
| Defects found by test modes (a) and (b) and in the 17 files of 10.3 | 5-8 |
| **Owners, in all** | **85-123** |
| Reviewers (one pass and, by this project's record, one re-check per stage) | 10-16 |

The repair of NEW-1, OPEN-1, N-5 and O-2 (checkpoint 57c) is outside this estimate: it is owed to
the engine-diff review whatever this plan does. Cutting stage 0 in two changes no total.

The reviewer's reading was 80 to 110 thread-days in all. Mine is higher at the top, for the
reasons in the rows above; revision 2's 44-61 left out the stage 0 classes, the reviews, the
defects and the tool. Neither figure is a measurement. Calendar time also depends on the machine:
section 9's measurements per stage take about two machine-days with two Cargo runs at a time
(risk 8 in section 13).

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
- **Returning it.** When the handle drops, it gives the box back to a slot of the run. After
  `compute` returns, the engine handles the slot:
  - `None` from a restartable function: the state goes back into the cache entry of the node;
  - the node completes, throws, or is reset: the entry is removed and `close` runs (Java's
    invalidations at AbstractParallelEvaluator.java:480, :576, :605, :797). On a throw the
    entry, mailbox included, is removed for every `SkyFunctionException`, the ignored one too:
    Java invalidates at :480 before it decides at :487 to ignore the throw (keep_going with
    values missing) and restart, so the restarted function gets a fresh state (N-8 of the third
    review);
  - blocking mode: the state lives for the one run, then `close` and drop.
- **Why one owner is enough.** One run of a node exists at a time (2.2), for partial
  reevaluation too (5.4).
- **Checks.** A second `compute_state` call in one run while a handle is out is a `check_state!`
  (stricter than Java, where `stateCache.get` returns the same object,
  SkyFunctionEnvironment.java:1111). At the pin no `getState` site is reached twice in one run:
  each file with a site has one call, except `ModuleFileFunction.java`, whose calls at :191 and
  :293 are on exclusive branches (`computeForRootModule` returns at :172 for the root module), and
  `SkyValueRetriever.java` (remote analysis caching, out of scope). Each stage confirms that its
  ported site is not inside a loop (P3-4). A type mismatch on the downcast is a `check_state!`.

### 5.2 The cache

- A sharded map like the graph, keyed by `SkyKey`; an entry holds the state slot and the mailbox
  (5.4).
- Invalidation before error bubbling, so a function re-run in bubbling gets a fresh state
  (ParallelEvaluator.java:295, `stateCache.invalidateAll()`).
- At the end of an evaluation the cache is handed to the context's
  `UnnecessaryTemporaryStateDropperReceiver` (EvaluationContext.java:112-120): ParallelEvaluator
  registers the dropper (:690-691) and calls `onEvaluationFinished` (:696); with the default
  receiver nothing is dropped. Blaze ports that receiver and its test
  (`skyKeyComputeState_unnecessaryTemporaryStateDropperReceiver`), not an unconditional drop
  (P4-2). The product receiver of SkyframeExecutor.java:4383-4408 drops at the end.

### 5.3 Eviction under memory pressure

Java may drop every compute state at any time (HighWaterMarkLimiter.java:97 →
SkyframeExecutor.java:4408 → `invalidateAll`). Blaze has no GC signal, and this plan does not port
the limiter's drop of compute states.
- Root adds a row for it to docs/not-ported.md at stage 0's checkpoint.
- Test mode (b) of section 8 runs the schedule it produces.

### 5.4 Partial reevaluation and the mailbox (P2-1)

In Java the mailbox lives in the node's compute state
(`PartialReevaluationMailbox.from(ClassToInstanceMapSkyKeyComputeState)`), and the thread that
signals the node writes to it through the cache while the node's function may be running
(NodeEntryVisitor.java:207-225, `getMailbox` :227-231 with `stateCache.get(key, …)`; the race at
PartialReevaluationMailbox.java:84-91).

- **The mailbox is kept outside the handle.** The cache entry of a key is
  `{ state: Option<Box<dyn SkyKeyComputeState>>, mailbox: Option<Arc<PartialReevaluationMailbox>> }`.
  `getMailbox`'s port creates the entry and the mailbox if absent; a signaller reaches the mailbox
  through the entry whether or not the state slot is out with a handle. The function reads it with
  `env.partial_reevaluation_mailbox()`, an `Arc` clone.
- **Removal is of the whole entry**, state and mailbox together, at every invalidation of 5.1 and
  5.2 and in test mode (b), so the next run sees `FRESHLY_INITIALIZED`, as Java does when the
  `ClassToInstanceMapSkyKeyComputeState` is dropped.
- **One run at a time holds here too.** `PartialReevaluationRunnableMaker` loops while the state
  is `EVALUATING_SIGNALED` and enqueues no second run while one is in progress
  (NodeEntryVisitor.java:69-94, :207-225), so the state slot still has one owner. Only the mailbox
  is shared, and it is an `Arc` with its own lock (Java: `synchronized`).
- `ClassToInstanceMapSkyKeyComputeState`'s other instances (GenQueryPackageProviderFactory.java:189
  stores its own state there) are the ordinary state of the handle.
- The five `ParallelEvaluatorTest.partialReevaluation*` tests and the 77 node-entry variants run
  against this form in stage 0.

### 5.5 The driver and the producers (stage 1; P3-1)

Today `StateMachine<'a>` and `Driver<'_>` borrow from the function's stack (state.rs:23, :39-47),
sinks are `impl FnOnce(..) + 'a`, and the producers share state through `Rc` / `RefCell`. Counted
at `084c8c44` (occurrences of the words `Rc` and `RefCell`), in every file that uses the state
machines:

| File | Uses |
| --- | --- |
| blaze_sky_analysis/src/producers/configured_aspect_producer.rs | 11 |
| blaze_sky_analysis/src/producers/configured_target_and_data_producer.rs | 21 |
| blaze_sky_analysis/src/producers/dependency_map_producer.rs | 67 |
| blaze_sky_analysis/src/producers/transition_applier.rs | 14 |
| blaze_build_config/src/build_configuration_key_producer.rs | 37 |
| blaze_build_config/src/skyframe.rs | 8 |
| blaze_sky_loading/src/globs.rs | 32 |
| blaze_skyframe/src/state.rs | 13 |
| **Total** | **203** |

Revision 2's "147" missed `build_configuration_key_producer.rs`; the reviewer's "about 180" is the
same order. Stage 1 makes them `Send + 'static`: `StateMachine: Send + 'static`; `Driver` without a
lifetime, owning `Box<dyn StateMachine>`; sinks as `Box<dyn FnOnce(..) + Send>`; `Rc<RefCell<T>>`
→ `Arc<Mutex<T>>`; borrowed inputs held as owned values (`Arc` clones). Where a producer borrows a
type of blaze_analysis or blaze_packages that is not `Send` or not owned, the stage report names it
and its owner before changing it. Rejected: an `unsafe impl Send` wrapper.

### 5.6 The worker environment (stage 4; P3-13)

Java runs the Starlark of a repository fetch or an extension on a worker thread and swaps the
environment delegate at each restart (`WorkerSkyFunctionEnvironment`, `signalForFreshEnv`). A Rust
`Environment<'a>` borrows the run and cannot be handed to another thread. The form:

- The worker thread never holds an `Environment`. It sends each request (keys and the request
  kind) over a channel to the run's thread and blocks for the answer.
- The run's thread serves requests on its own `Environment`. When an answer reads missing, the run
  returns `None`; the compute state (the worker, its channels) goes to the cache with the worker
  blocked on that request. The next run takes the state and answers the pending request first,
  from its fresh environment.
- So the state is idle in the cache only while the worker waits on a request. `close` (an
  invalidation) answers that request with a cancellation, which the Starlark side turns into an
  interrupt of the evaluation (the same path as a user interrupt), and joins the thread. At node
  completion the worker has finished.
- Not sized in revision 2; stage 4's 8-12 days include it. Stage 4 writes this design down in
  detail with the Java lines before code.

## 6. The states the mixed mode adds, and how each is bounded

**State 1. A blocking function waits for a restartable node** (P3-2).
- **Who enqueues it.** A blocking request (`eval_dep`) that finds a restartable node not started
  enqueues it on its pool (2.1) instead of computing it inline, and parks.
- **The wait condition.** For a restartable node the wait ends only when the node has an outcome
  (committed, bubbled, aborted), or at the quiescence release of state 4. "No owner" does not end
  it: a restartable node between runs has no owning thread by design, so the present condition
  (`some_parked_condition_met`, evaluator.rs:2224-2240) is kept for blocking nodes only.
- **A blocking batch over restartable keys** (`eval_batch`) enqueues every restartable key of the
  batch, runs the blocking ones on helpers as today, and parks once: one `BatchCompletion` is
  registered as a waiter on each restartable key and counted down by its outcome. No helper thread
  per restartable key.
- **Bound:** pool workers never block in a restartable function (with the restartable dirty-node
  life cycle of stage 0). A pool worker that runs a blocking function and blocks gives its slot
  back and a replacement worker starts (the `Permits` rule per pool), so the thread count stays
  bounded by blocked frames plus pool sizes.

**State 2. A restartable function requests a dep that a blocking thread owns.**
- The request reads missing (2.2). After `compute`, registration answers `ALREADY_EVALUATING`; the
  owner's commit signals the node, which is then enqueued. Java's ordinary path.

**State 3. A restartable function requests a dep of a blocking function that needs scheduling.**
- Registration enqueues the dep; a pool worker runs the blocking function, which may block. This
  is state 1 from the worker's side.

**State 4. Quiescence and cycles through both kinds of node (F3).**
- **The activity account is always kept.** Under one lock: running threads; queued tasks per
  pool; outstanding external futures (NodeEntryVisitor.java:170); roots not yet started;
  parked threads by token with what each waits for.
- **Counting order (P3-3).** An enqueue is counted in the same critical section as the push,
  before the enqueuing task's own end is counted; a future is counted when it is registered,
  before the registering task ends (Java increments `remainingTasks` in `execute` before the task
  is submitted, and decrements in the task's own finally). So "no thread, empty queues" cannot be
  seen between a signal and its enqueue.
- **Quiescent:** no thread runs, every queue is empty, no future is outstanding, no root is left,
  no parked thread's condition is met. Decided by data under the lock, never by time.
- **At quiescence, in this order:**
  1. **The stall gate** (P4-1). Until stage 5, if stalled work exists, the gate is released
     without the go-ahead (`StallGate::release_without_go_ahead`, stall_gate.rs:75-82), now with
     queues and futures counted (F9). From stage 5 on the stallable keys are queued as in Java:
     queued tasks that never get the go-ahead are dropped, and no release remains.
  2. **The cycle release.** If nothing was released in step 1, the engine sets `cycle_release` and
     wakes every parked thread. A woken wait returns `DoneKind::Released`, read as missing. While
     the flag is set, a blocking request of an undone dep registers it and computes nothing. Every
     frame returns `None` or throws and unwinds, its node undone with its requested deps
     registered as temporary direct deps.
  3. **The detector.** When no thread runs and none is parked, the cycle detector runs over the
     undone roots, as at the end of today's evaluations. It commits errors only after every frame
     of the nodes it touches has unwound.
- **Why a quiescent evaluation with undone roots holds a cycle**, and **the example B1 → R → B2 →
  B1**: as in revision 2 (the reviewer found no hang in it); unchanged.
- **The wait graph** keeps answering a cycle of blocking frames at once; it is deleted in stage 7.
- **Tests (stage 0):** cycles of length 1 to 3 in every mix of modes, with and without keep_going;
  the example above; a cycle reached while the stall gate is closed; a cycle reached while a
  future is outstanding. **Their expected `CycleInfo`s and errors are those of Java for the same
  graph with every function restartable, written into the test before the code runs, and equal in
  every mix** (P3-11).

**State 5. An abort or interrupt with work queued and threads parked.**
- Queued tasks are dropped. Java: `AbstractQueueVisitor` stops taking queued tasks after the first
  critical error or an interrupt; stage 0 ports that class (4.1) and its tests check it.
- Pool workers are interrupted as in Java (`awaitQuiescence(interruptWorkers = true)`,
  NodeEntryVisitor.java:130): through Blaze's cooperative thread interrupt
  (`blaze_shell/src/thread_interrupt.rs`), which functions poll today (risk 2, section 13).
- Parked threads are woken by the abort flag and the interrupt, as today.
- Tests: an abort in each mode with work in the other.

**State 6. Compute states that live across restarts.** Removed as in 5.1 and 5.2.

**State 7. Deferring callers inside a restartable function.** Section 3.1: `lookup_deferring` is
the plain request there, and the loops run once.

**State 8. A blocking function defers onto a restartable dep** (N-1 of the third review).
- **Where it happens.** Between stages 2 and 3, which run in parallel (4.2), the blocking
  deferring callers of 3.2 (`CONFIGURED_TARGET`, `ASPECT`, `CqueryTransitionResolverKey`,
  `TOP_LEVEL_ASPECTS`, through `transition_applier` and the producers) defer
  `BuildConfigurationKeyValueKey` and `PACKAGE`, which stage 2 made restartable. Today
  `register_deferred_deps` answers `NeedsScheduling` with a thread claim (`evaluator.rs:4737-4747`)
  and `eval_registered_deps` computes the claim inline; for a restartable dep that contradicts
  state 1 (no owning thread between runs), and the take-back has no case for a restartable dep that
  is queued or between runs. Java has no counterpart: it registers only after `compute`
  (AbstractParallelEvaluator.java:696, :741-770).
- **The rule.** A deferring lookup (`lookup_deferring`) of a restartable dep by a blocking
  function does not register the dep at the request and does not defer it: it is the blocking
  request of state 1. The dep is enqueued on its pool if it needs scheduling, and the call parks
  until it has an outcome; the restartable deps of one call are one batch, waited for on one
  `BatchCompletion` (state 1). The blocking deps of the same call are deferred as today. So the
  caller's loop (3.1) sees the restartable deps' values (or their errors) at once and only the
  blocking deps as deferred.
- **Why no take-back case is needed.** The blocking function's request registers it with the
  restartable dep as any blocking request does (`eval_dep`), and returns only once the dep has an
  outcome. When the function later throws, returns a `Reset`, or meets a child error, every such
  dep is committed (it signalled the node) or ended undone (it never will): the take-back's
  existing "committed or ended" case. A restartable dep that is queued or between runs never
  meets a take-back.
- **Tests (stage 0b's matrix).** A blocking deferring parent over a restartable dep: the parent
  throws without keep_going, meets a dep error, is aborted; with the dep queued, running, between
  runs, and done when the parent requests it. Expected results are Java's for the same graph,
  written into each test before the code runs.
- **NEW-1's dep in the mixed tests** (N-2 of the third review). A dep with a cached error, marked
  clean in a build without keep_going (it signals no parent, AbstractParallelEvaluator.java:
  365-370), requested by a node that then throws: once under a blocking deferring parent (the
  take-back of option B, repaired in checkpoint 57c), once under a restartable parent (it
  registers after its run and finds the dep done, or is never signalled in an aborting
  evaluation, as in Java). Expected: the evaluation ends with an error, the first one Java's
  schedule allows, and no crash.

## 7. Backing out a stage (F7, P2-6)

| Stage | Back-out | What keeps both paths tested |
| --- | --- | --- |
| 0 | Revert of stage 0's commits. | the engine tests in both modes |
| 1 | Revert. Types only. | the touched crates' tests |
| 2, 3, 6 | Remove the stage's `mark_restartable_stage_<n>` call. Converted code is legal in blocking mode: deferring callers by 3.1 (`PACKAGE` included: its `lookup_deferring` and loop are unchanged, so blocking mode runs them as B does today), plain functions by the conversion rule. Blocking-only mechanisms a stage replaces (the CPU semaphore's informee hook in stage 3) are deleted only in stage 7. | each stage's crate tests in both forced modes (`EvaluatorBuilder::force_mode`, a test switch, until stage 7) |
| 4 | Revert of stage 4's commit series (the worker environment has no blocking meaning). | the repository and bzlmod tests before and after |
| 5 | Revert of stage 5's commit series. | the execution tests before and after |
| 7 | Revert. | the full suites |

## 8. Test modes that find a function that is not restart-safe (F5)

Two engine options on `EvaluatorBuilder` (and an environment variable for root's suite runs).
Each produces a schedule Java can produce.

- **(a) `first_request_missing`.** In a restartable function, the first request by node P of a
  dep D that was not done when the evaluation started reads as missing, even if D is done by then
  (the schedule in which D finishes just after P read the graph). After P returns `None`, the
  registration of 2.2 finds D done, signals P at once, and P is enqueued again: Java's order
  (AbstractParallelEvaluator.java:759-770), now also the plan's (P1-1).
- **(b) `drop_state_at_restart`.** The cache entry (state and mailbox) is removed, with `close`,
  at every `None` return: the schedule of Java's limiter between two runs.

They run in the engine tests (stage 0), each stage's crate tests, and
`scripts/incremental/reuse-check` (all scenarios). A stage is not done while a test passes only
with the modes off.

## 9. What is measured at each stage (F11)

A stage is done when all of these hold on the tree with its functions flipped. Results are written
with the commit and the binary used. They apply to stages 0a and 0b too: 0a changes the threads
of every product evaluation, and its measurements are the base 0b is told apart from.

**Run by the stage's owner (I3 for stages 0, 1 and 7):**
- **The engine's test binary**, 200 times, 100 of them under `taskset -c 0,1`, all clean.
- **The family's crate tests**, in both forced modes, and with test modes (a) and (b).
- **The visitor tests** (stage 0's own): `NodeEntryVisitorTest` (2), `MultiExecutorQueueVisitorTest`
  (6), `AbstractQueueVisitorTest` (15), `ForkJoinQuiescingExecutorTest` (3, P3-7).
- **The Java test classes of the stage** (table in 10.4).
- **`scripts/incremental/reuse-check`**, all scenarios, with test modes (a) and (b) on.
- **`scripts/incremental/fuzz`**, 200 rounds with a disk cache.
- **Time.** `scripts/incremental/analysis-time` on re2, brotli and workerd: the median of 5 runs at
  most 5% slower than the previous checkpoint's binary, **and at most 10% slower than the binary
  of the tree before stage 0** (cumulative bound, P3-8).
- **Memory.** Peak RSS of the server for a clean build of re2, brotli and workerd (`VmHWM`, 3 runs):
  at most 10% above the previous checkpoint's, **and at most 20% above the tree before stage 0**.
- **Threads.** The peak number of evaluator threads of a 1,500-target build. The workspace is
  generated once in stage 0a by a script under `scripts/restart/` and named in stage 0's report;
  every stage uses the same one. It must not grow; from stage 5 on it must fall to the sum of the
  pool sizes.
- **Dep groups.** For each function the stage flips, `scripts/restart/compare-dep-groups` (written
  in stage 0, 2 days) compares the graph of a clean re2 build with the oracle's, by node: the dep
  groups and their order, from `dump --skyframe=deps` on both sides (DumpCommand.java:419). It
  reads only key and dep-group lines, never values, so the value printers that `dump.rs:93, :398`
  lack do not stop it; a key it cannot print is reported and counted. A difference is reported,
  not adjusted.
- **Events, progress receiver and profile**, against Java: one `SKYFUNCTION` profile task and one
  `stateStarting(COMPUTE)` per run (AbstractParallelEvaluator.java:466-473); `enqueueing` at every
  enqueue (NodeEntryVisitor.java:239-240); `enqueueAfterError` after an error (:233-237); events
  of a run that ends with values missing are dropped, and only the completing run reports them (a
  test checks that a restarted function's warning is reported once).

**Run by root:** the referee guard on brotli, re2 and workerd; both suite modes against the
previous checkpoint's results: no function lost.

**Under load:** the family's focused upstream targets with a build on the other cores.

## 10. Sites, tests and Java classes each stage releases

### 10.1 Sites that wait for A

`unported!` until stage 0: `environment.rs` `get_state` (:457, replaced by `compute_state`),
`depend_on_future` (:465), `register_dependencies` (:448); `abstract_in_memory_node_entry.rs:212`
`add_external_dep`. The skipped Java of `environment.rs:93-109`: batch prefetch, null markers and
`doneBuilding` (stage 0); `getParallelEvaluationExecutor` (stage 0, on the regular pool);
`ConcurrentSkyFunctionEnvironment` and `SkipsBatchPrefetch` (stage 2, GLOBS: `GlobsValue.java:202`
overrides `skipsBatchPrefetch`, P3-5); `WorkerSkyFunctionEnvironment` (stage 4); partial
reevaluation (stage 0; product user `GenQueryPackageProviderFactory`, stage 6).

### 10.2 The ignored tests each stage releases

The audit at checkpoint 56 tags 106 tests `RESTART`: 102 in blaze_skyframe, 3 in blaze_sky_exec,
1 in blaze_bzlmod. The reviewer counted the same at `084c8c44`. "Stage 0" in the table below is
stage 0b: stage 0a releases none of them. Each becomes a running test in the
stage named; a test that then fails is a finding (the product is fixed, or the ignore stays with
its true reason, and root is told).

| Stage | Tests | What releases them |
| --- | --- | --- |
| 0 | 77 partial-reevaluation variants of `InMemoryNodeEntryTest` (53 + 24) | partial reevaluation in the node entry |
| 0 | 2 `skipsBatchPrefetch_testTemporaryDepsContainsHashSet` | `SkyKey.skipsBatchPrefetch`, `GroupedDeps.WithHashSet` |
| 0 | 5 `ParallelEvaluatorTest.partialReevaluation*` | partial reevaluation in the evaluator, the mailbox of 5.4 |
| 0 | 4 `skyKeyComputeState*`, `classToInstanceMapSkyKeyComputeState` | the compute state and its cache |
| 0 | 6 external-dep tests (`enqueueDoneFuture`, `enqueueBadFuture`, `dependsOnKeyAndFuture`, `MemoizingEvaluatorTest.externalDep`, `signalExternalDep` ×2) | `dependOnFuture`, `addExternalDep` |
| 0 | 2 `testParallelSkyFunctionComputation_*` | `getParallelEvaluationExecutor` |
| 0 | 5 restart-model tests (`dirtyChildEnqueuesParentDuringCheckDependencies_ThrowDoesntEnqueue` and `_NoThrow`, `cachedErrorCausesRestart`, `duplicateUnfinishedDeps_NoKeepGoing`, `declaresDifferentDepsAfterRestart`) | the restartable path of 2.2 on test functions marked restartable |
| 2 | `StateMachineTest.test_multipleStateMachinesInParallelDriver` | `ConcurrentSkyFunctionEnvironment` |
| 4 | `test_root_module_include_nested_include_survives_restart` (blaze_bzlmod) | `ModuleFileFunction` with its compute state |
| 5 | 3 in blaze_sky_exec `rewinding_test.rs` | restartable action execution, external deps, batch prefetch |

Stage 0 also releases `custom_keep_going_predicate_different_per_key` (P2-5; not tagged
`RESTART`) and replaces `register_dependencies_is_not_ported`. Stage 0: 101 + 1 tests released.

The other ignored engine tests stay out of this plan (P3-9): the ones ruled not applicable
(root, 2026-12-04), and the parallel-invalidation tests (`memoizing_evaluator_test.rs:4462`
`dirtyAndChangedValueIsChanged`, the `ignored!` list of `eager_invalidator_test.rs:480-492`).
Their blocker is that `InvalidatingNodeVisitor` is a queue visitor in Java; stage 0 brings
`AbstractQueueVisitor`, after which porting the invalidator onto it is a separate task, not
restart work. I3 will propose it to root after stage 0.

### 10.3 Files whose Rust keeps fewer `values_missing()` checks than Java (P2-4)

restart-model.md, "Keeps fewer" and "Keeps none": 17 files, about 30 sites. Each is read in the
stage of the first function it runs under, before that function flips:

- stage 0: `SkyFunction` and the evaluator itself;
- stage 2: `PackageFunction`; `PlatformLookupUtil` (used by `PlatformFunction` and
  `BaselineOptionsFunction`, `PlatformValueKey` and `BaselineOptionsKey`, stage 2; and by stage 3's
  toolchain functions);
- stage 3: `AspectFunction`, `ConfiguredTargetFunction`, `ConfiguredTargetFactory`;
  `TargetPatternUtil` (used by `RegisteredToolchainsFunction` and
  `RegisteredExecutionPlatformsFunction`); `StarlarkDocExtract` (a rule's configured-target factory,
  under `CONFIGURED_TARGET`: StarlarkDocExtract.java:84-92, :139-140;
  `starlark_doc_extract.rs:128, :282`);
- stage 4: `ModuleFileFunction`, `BazelModuleResolutionFunction`; `Discovery`
  (lib/bazel/bzlmod/Discovery.java:120, :143, called by `BazelModuleResolutionFunction`);
- stage 5: `RecursiveFilesystemTraversalFunction`, `IncludeParser`, `LegacyIncludeScanner`,
  `CppIncludeScanningContextImpl`;
- stage 6: `EnvironmentBackedRecursivePackageProvider`.

Also read in their stages: the seven deferring loops against Java's code after `drive` (3.1); the
two `// PORT: request order` sites (`package_pieces.rs:746`, stage 2;
`action_execution_function.rs:250`, stage 5); the 22 skip comments that cite the blocking
evaluator.

### 10.4 The Java tests that gate each stage

| Stage | Java tests |
| --- | --- |
| 0a | `MultiExecutorQueueVisitorTest`, `AbstractQueueVisitorTest`, `ForkJoinQuiescingExecutorTest`; every engine test class below, unchanged, on the new pools |
| 0b | `ParallelEvaluatorTest`, `MemoizingEvaluatorTest`, `InMemoryNodeEntryTest` (both subclasses), `StateMachineTest`, `EagerInvalidatorTest`, `GraphTest`, `NodeEntryVisitorTest` |
| 1 | `StateMachineTest`, `BuildConfigurationKeyProducerTest`, the producers' tests, unchanged |
| 2 | `PackageFunctionTest`, `GlobsFunctionTest`, `GlobFunctionTest`, `BzlLoadFunctionTest`, `PackageLookupFunctionTest`, `ContainingPackageLookupFunctionTest`, `PlatformMappingFunctionTest`, `StateMachineTest.test_multipleStateMachinesInParallelDriver` |
| 3 | the `BuildViewTestCase` families in blaze_sky_top, `ToolchainResolutionFunctionTest`, `RegisteredToolchainsFunctionTest` |
| 4 | `ModuleFileFunctionTest`, `BazelModuleResolutionFunctionTest`, `DiscoveryTest`, `ModuleExtensionResolutionTest`, `RepositoryDelegatorTest` (no JUnit test of `WorkerSkyKeyComputeState` exists at the pin) |
| 5 | `RewindingTest`, `TimestampBuilderTest`, `RecursiveFilesystemTraversalFunctionTest`, `SkymeldBuildIntegrationTest`, the include-scanning targets of the upstream suite |
| 6 | `FileFunctionTest`, `PrepareDepsOfPatternsFunctionTest`, `TargetPatternPhaseKeyTest`, `GenQueryIntegrationTest` |

The ported tests of each class run in both forced modes and with test modes (a) and (b).

## 11. Deletion (stage 7), checkable (F10, P3-6)

**Precondition.** Every registered function has been restartable for one checkpoint with the
measurements of section 9 met. `scripts/restart-inventory check` passes and every registered name
is marked (the stage-7 report shows both). Then the flag goes, and restartable is the only mode.

**Deleted:**
- **Blocking requests:** `eval_keys`, `eval_dep`'s inline compute, `eval_batch`, `BatchPool`,
  `BatchCompletion`, `BatchJoinGuard`, `Permits`, `compute_on_fresh_thread`, `max_inline_depth`,
  `thread_stack_size`.
- **Option B:** `lookup_deferring`, `complete_deferred`, `has_deferred`, `eval_registered_deps`,
  `register_deferred_deps`, `restart_requested`, `claimed_not_started`, `take_unstarted_claim`, the
  take-back (`keep_unstarted_claims`, `forget_signal_of_taken_back_dep`, `take_back_check` on the
  node entry); the seven loops of 3.1 become Java's `if (!driver.drive(env)) return null` form.
  Java's form of `removeUndoneNewlyRequestedDeps` stays.
- **The wait graph:** `WaitGraph`, `DoneKind::InCycle` as an immediate answer, the owner-checked
  publication (`publish_outcome_of_claim` becomes Java's signal with a version).
- **The mixed mode:** `cycle_release`, `DoneKind::Released`, `force_mode`, the mode flag and
  `restartable(`, the `mark_restartable_stage_<n>` functions.
- **The stall gate's parked waiters and `Parked`.** The activity account stays as the pools'
  quiescence.
- **The CPU semaphore's informee hook** (`set_fetch_informees`).
- **Text that states the blocking model:** the "Model" and "Threads" sections of
  blaze_skyframe/src/lib.rs; the skip comments of evaluator.rs that cite it; environment.rs:93-109;
  the two `PORT: request order` sites and the rule of PORTING.md :156-158 (root edits PORTING.md).

**The check.** No match in `crates/` (tests and comments included) at the stage-7 commit, for:

```
eval_keys|eval_batch|eval_registered_deps|register_deferred_deps|lookup_deferring|
complete_deferred|has_deferred|restart_requested|claimed_not_started|take_unstarted_claim|
keep_unstarted_claims|forget_signal_of_taken_back_dep|take_back_check|WaitGraph|key_owners|
BatchPool|BatchCompletion|BatchJoinGuard|Permits|compute_on_fresh_thread|max_inline_depth|
thread_stack_size|Parked::|cycle_release|DoneKind::Released|force_mode|restartable\(|
mark_restartable_stage|set_fetch_informees|publish_outcome_of_claim|PORT: request order|
blocking evaluator|blocking engine|blocking model|evaluator blocks|blocks in get_value|
the evaluator blocks|a request returns once
```

The wording patterns are the ones found today (about 14 + 75 lines); stage 7 also reads the hits
of `block` in blaze_skyframe and in the 22 skip-comment files by hand, because wording varies.

## 12. Acceptance cases (named by root)

Each is measured against the oracle before and after the stage named.

| Case | Today | Oracle | Expected after |
| --- | --- | --- | --- |
| `failing-build` skew (`scripts/incremental/reuse-check --scenario failing-build`, fixture `depres`) | command 3's error is `no such target '//pkg:nonexistent'` 10 of 10; command 4 configures 15 targets 10 of 10 | `//pkg:nonexistent` 4, `in failing rule //de2:bad` 6; 14 targets 9, 15 once | stages 2 and 3. **40 runs per side** in fresh output bases (P3-14). Each of the two errors, and each of the two target counts, in at least 4 of 40 runs. If Blaze's true rate for an outcome is 0.3 or more, the bound fails by chance with probability at most 0.0006; at a rate of 0.1 it fails with probability 0.42, at 0.05 with 0.86. The oracle's own rate (about 0.4 for the rarer error) is measured again on the same 40 runs and reported next to Blaze's, with Fisher's exact test, for information: the split is timing, not a fixed value. |
| R6-1 (round 6): `build --jobs=8 --experimental_skymeld_analysis_overlap_percentage=0`, 56+ targets on one shared dep | 24.6 s | 3.3 s | stage 5: within the oracle's band; peak threads at the sum of the pool sizes |
| R6-2: `sleep 12` genrule read by 8, plus 40 `sleep 1`, `--jobs=8` | 17.4-17.6 s | 12.1-14.2 s | stage 5 for completion keys, stage 3 for configured targets |
| Include-scanning pools | not ported | a slack pool of `--experimental_include_scanning_parallelism`, futures | stage 5: ported; the include-scanning tests at their checkpoint-54 counts as a floor, the oracle's count as the target |
| R5-3 (thread count) | 48-67 for 120 targets; 137-143 below 100 | the pool sizes | stage 5 for completion keys; stage 7 for the rest |
| P1-1 / P1-2 (depres review) | equal to the oracle since option B | | unchanged through every stage (`//de:two`, `//de2`, 5 runs each, with and without `-k`) |

## 13. Risks

1. **Effects before a request that the blocking model ran once.** Counters, posts to a bus or
   reporter that bypass `env.listener()`, client-side caches, log lines and profile tasks now
   happen once per run. Each stage's report lists, per function it flips, the effects before its
   first request that can read missing (by reading, with a grep for `post(`, `handle(`,
   `Profiler`, `counter`, `insert(` on fields outside the compute state), and says for each
   whether Java repeats it too (then it stays) or not (then it moves after the requests or into
   the compute state). Test modes (a) and (b) find only the effects a test observes.
2. **Interrupts of pool workers.** Java interrupts workers (`awaitQuiescence(true)`). Blaze has a
   cooperative interrupt (`blaze_shell/src/thread_interrupt.rs`); the pools set it on every worker
   at an abort or interrupt, and long work ends where it polls, as in today's blocking engine.
   Stage 0 lists the polls of file reads, repository fetches and spawns and tests one of each.
3. **Thread-bound state.** A restarted function resumes on another thread. Stage 0 lists every
   `thread_local!` read by a function or a client during a run (the inline depth counter, the
   Starlark thread payload, profiler thread ids) and decides each: per run (kept), per evaluation
   (moved to the context), or forbidden in a compute state (a `check_state!` where possible).
4. **Variance in gates.** Restarts make the choice of error and the order of events depend on
   timing, as in Java. Rule: an output that differs from the recorded oracle output is variance
   only if the oracle itself shows it in 10 runs of the same case; otherwise it is a defect.
5. **Compounding tolerances.** Section 9's cumulative bounds against the tree before stage 0.
6. **Six owners in one mixed-mode engine.** A failure is held by I3 first: I3 decides within a
   working day whether its cause is in the engine (I3 fixes it) or in the family's function
   (handed to the family's owner with the evidence). Root settles a disagreement.
7. **The frozen engine.** Stage 0 is cut on the engine of checkpoint 57c, with NEW-1 of the
   engine-diff review (STOP at `084c8c44`) repaired and re-checked, and OPEN-1, N-5 and O-2 with
   it. Stage 0b builds the restartable path beside B's code and keeps B right until stage 7. Tests
   for B's paths under the new pools: the whole engine suite in forced-blocking mode, the
   rewinding tests, the take-back tests of the option-B reviews (F-1 to F-9, N-1, N-1b, NEW-1,
   OPEN-1, N-5, O-2), and the depres cases of section 12. NEW-1's class of schedule stays
   reachable in forced-blocking tests and on a back-out of stage 2 or 3 (section 7) until stage 7
   deletes the take-back.
8. **Machine capacity.** Per stage: 200 engine runs, crate tests in two forced modes times two test
   modes, reuse-check, 200 fuzz rounds, timed builds on three projects, root's suites and guard,
   with two Cargo runs at a time. About two machine-days per stage, sixteen in all; stages that run
   in parallel (2, 3, 4) share them, so their calendar is longer than their thread-days.
9. **Stage 0 touches every evaluation.** It changes threads and task order for every product
   evaluation (P4-3). Section 9 applies to it in full.
10. **Order-dependent output.** Dep groups and error choice become Java's. Expected outputs from the
    oracle may then match where Blaze's differed; any that newly differ are reported, not adjusted.

## 14. The first review's findings (2026-12-04) and where they are answered

| Finding | Answer |
| --- | --- |
| F1 stages by caller | 3.2, section 4, appendix A |
| F2 compute state | section 5 |
| F3 mixed-cycle hang, release order, `Activity` | section 6, state 4 |
| F4 dirty-node life cycle | 2.3, 4.1, state 1 |
| F5 test modes | section 8 |
| F6 inventory | appendices A and B, `scripts/restart-inventory check`, 10.3 |
| F7 back-out | section 7 |
| F8 pools, names, visitor tests | 2.1, 4.1, section 9 |
| F9 stall gate release | state 4, step 1 |
| F10 deletion | section 11 |
| F11 acceptance gaps | sections 9, 10.2, 12 |
| S3 eviction row | 5.3 |
| S3 keep_going | 2.3 (now ported per key) |
| S3 Reset and rewinding, I3 days | 4.1, section 4 |
| S4 items | 5.1, 10.1, 10.2, 4.2 |

## 15. The second review's findings (2026-12-12, STOP at `60ff9325`)

### 15.1 P1, P2 and P4

| Finding | Answer |
| --- | --- |
| P1-1 registration at the request | 2.2: a restartable request reads and records (SkyFunctionEnvironment.java:493-530, :549, :583-591); registration, signals and enqueueing after `compute` in Java's order (AbstractParallelEvaluator.java:693-780); no take-back on the restartable path (:975, SkyFunctionEnvironment.java:854-870); B's registration for blocking functions only; test mode (a) restated (section 8); state 2 restated |
| P2-1 the mailbox | 5.4: the mailbox in the cache entry beside the state slot, reachable during a run; removal of the whole entry; one run at a time (NodeEntryVisitor.java:69-94) |
| P2-2 executors, order, classes, crates | 2.1 (four shapes, pool per key, fork-join order with an oracle probe, shape (4) to root for a ruling); 4.1 (classes, crates, owners) |
| P2-3 the tool and `ActionTemplateExpansionKey` | `scripts/restart-inventory` parses whole files (a turbofish over lines), prints what it cannot parse and fails `check` on it, lists lookup sites (`sites`, `summary`), and fails `check` for a registered name that is not the first cell of an appendix A row and for a file with lookup sites that is not the first cell of an appendix B row (revision 4, N-4 of the third review); appendix A has the row (stage 5, CPU-heavy pool); appendix B gives every file with lookup sites a stage and an owner |
| P2-4 four files in the wrong stage | 10.3 |
| P2-5 keep_going per key | 2.3: ported in stage 0 with its test |
| P2-6 one driver; `PACKAGE`'s back-out | 3.1 (the `Driver` is unchanged; `lookup_deferring` is the plain request in restartable mode; the seven loops run once; nothing converted at a flip); section 7 |
| P4-1 the gate's release | state 4, step 1 |
| P4-2 the dropper receiver | 5.2 |
| P4-3 stage 0's effect | section 4, 4.1, section 9, risk 9 |
| P4-4 the commit cited | header |

### 15.2 P3

| Finding | Taken? | Where, or why not |
| --- | --- | --- |
| P3-1 `build_configuration_key_producer.rs`, the count | yes | 5.5 (203 uses in eight files) |
| P3-2 state 1's wait, enqueue, batch | yes | section 6, state 1 |
| P3-3 counting order | yes | state 4, "Counting order" |
| P3-4 `getState` twice in one run | yes | 5.1 (none at the pin; `ModuleFileFunction` :191 and :293 exclusive) |
| P3-5 `GlobsKey` `skipsBatchPrefetch` | yes | 10.1, stage 2, appendix A |
| P3-6 deletion list and grep | yes | section 11 |
| P3-7 `ForkJoinQuiescingExecutorTest` | yes | section 9, 10.4 |
| P3-8 cumulative bound, comparison script, `dump` printers, workerd, thread workspace | yes | section 9 |
| P3-9 parallel-invalidation tests | yes, as "out of this plan" | 10.2 |
| P3-10 the shared registration file | yes | 3.3 |
| P3-11 expected results of mixed-mode tests | yes | state 4, tests |
| P3-12 pool column | yes, with one correction | appendix A. The review says derived artifacts run on the regular pool; at the pin `Artifact` implements `ExecutionPhaseSkyKey` (lib/actions/Artifact.java:119-126), so `ArtifactKey` runs on the execution pool in shape (3). `BuildDriverKey` is not an `ExecutionPhaseSkyKey` and runs on the regular pool, as the review says. |
| P3-13 the worker environment in Rust | yes | 5.6 |
| P3-14 the `failing-build` bound | yes | section 12 (40 runs, the probabilities) |

### 15.3 The review's section 9 (risks)

Answered in section 13: risk 1 (effects before a request), 2 (interrupts), 3 (thread-bound
state), 4 (variance), 5 (compounding), 6 (six owners), 7 (the frozen engine), 8 (machine capacity).

## 16. The third review's findings (2026-12-12, PASS at `43ffe9b6`)

| Finding | Answer |
| --- | --- |
| N-1 a blocking function defers onto a restartable dep | section 6, state 8: the reviewer's recommended form (the blocking request of state 1, no registration at the request, so no take-back case for a restartable dep), with its tests in stage 0b's matrix; 2.2 |
| N-2 the take-back's open S1 | header; risk 7 (stage 0 on checkpoint 57c); state 8 (the clean-marked cached-error dep under a blocking deferring parent and under a restartable parent); the repair is outside the estimate (4.3) |
| N-3 `sites` misses requests through `SkyEnv` | `scripts/restart-inventory` takes `env.get()` and `env()` as receivers; appendix B has `base_external_context.rs` (stage 4, Server 2); `check` passes with 91 files |
| N-4 `check` accepts a name anywhere | `check` reads the first cells of appendix A's and appendix B's rows only. Registrations through a wrapper other than `.function(` / `.typed_function(`: none found (`grep -rn 'fn function\b\|fn typed_function\b' crates`: only `EvaluatorBuilder`'s two) |
| N-5 fork order per shape | 2.1: two probes, one per shape, each shape's order from its probe |
| N-6 where the async flag's ERROR goes | 2.1, shape (4): where `BuildRequestOptions` is processed, for every command that has it |
| N-7 `concurrent.rs` | 4.1, first row: the grant, the skip lines (:12-34 and 24 more), `mod` lines and header; root's decisions entry superseding ruling 2 |
| N-8 the state on an ignored throw | 5.1 |
| N-9 stage 0 in two | section 4 (0a, 0b), 4.1, 4.2, 4.3 |
| N-10 a ruling already given | 2.1, shape (4) now states root's ruling |

## Appendix A. Every registered SkyFunction, with its stage and pool

From `scripts/restart-inventory list` on 2026-12-12 (the working tree on `084c8c44`; again on
`a81b17c7` for revision 4, unchanged): 94 registrations, 92 distinct names, 0 not parsed. Two names are registered twice (the placeholders in
blaze_bzlmod/src/skyframe/extension_placeholder.rs and the real functions in
blaze_repo_rules/src/registration.rs). `scripts/restart-inventory check` must pass before each stage
starts. A function added later is put in a stage in the same change.

Pool (2.1, NodeEntryVisitor.java:243-258): **R** regular; **C** CPU-heavy (`CPUHeavySkyKey`, which
`ActionLookupKey` is: ActionLookupKey.java:33); **E** execution in shape (3) (`ExecutionPhaseSkyKey`:
`ActionLookupData`, `Artifact`, `ArtifactNestedSetKey`, `TraversalRequest`,
`TopLevelActionLookupKeyWrapper`), regular otherwise. Notes: **gS** Java keeps compute state, with the
`getState` site; **def** a deferring caller today.

| Name | Crate | Stage | Owner | Pool | Notes |
| --- | --- | --- | --- | --- | --- |
| `PACKAGE` | blaze_sky_loading | 2 | configuration | R | gS PackageFunction.java:520; def |
| `GlobsKey` | blaze_sky_loading | 2 | configuration | R | gS GlobsFunction.java:111; def; `ConcurrentSkyFunctionEnvironment`; `skipsBatchPrefetch` (GlobsValue.java:202) |
| `GlobDescriptor` | blaze_sky_loading | 2 | configuration | R | gS GlobFunctionWithRecursionInSingleFunction.java:82; def |
| `PackageLookupKey` | blaze_sky_loading | 2 | configuration | R | gS PackageLookupFunction.java:161 |
| `ContainingPackageLookupKey` | blaze_sky_loading | 2 | configuration | R | |
| `IgnoredSubdirectoriesKey` | blaze_sky_loading | 2 | configuration | R | |
| `BzlLoadKey` | blaze_sky_loading | 2 | configuration | R | no `getState`; inlining off at the pin |
| `BzlCompileKey` | blaze_sky_loading | 2 | configuration | R | |
| `StarlarkBuiltinsKey` | blaze_sky_loading | 2 | configuration | R | |
| `RepoFileKey` | blaze_sky_loading | 2 | configuration | R | |
| `RepoPackageArgsKey` | blaze_sky_loading | 2 | configuration | R | |
| `PackageDeclarationsKey` | blaze_sky_loading | 2 | configuration | R | request-order site package_pieces.rs:746 |
| `MacroInstanceKey` | blaze_sky_loading | 2 | configuration | R | |
| `NonFinalizerPackagePiecesKey` | blaze_sky_loading | 2 | configuration | R | |
| `EvalMacroKey` | blaze_sky_loading | 2 | configuration | R | |
| `PackageErrorKey` | blaze_sky_loading | 2 | configuration | R | |
| `PackageErrorMessageKey` | blaze_sky_loading | 2 | configuration | R | |
| `ProjectFilesLookupKey` | blaze_sky_loading | 2 | configuration | R | gS ProjectFilesLookupFunction.java:49 |
| `ProjectKey` | blaze_sky_loading | 2 | configuration | R | |
| `BuildConfigurationKey` | blaze_build_config | 2 | configuration | R | |
| `BuildConfigurationKeyValueKey` | blaze_build_config | 2 | configuration | R | def |
| `BaselineOptionsKey` | blaze_build_config | 2 | configuration | R | uses `PlatformLookupUtil` |
| `PlatformMappingSkyKey` | blaze_build_config | 2 | configuration | R | |
| `PlatformValueKey` | blaze_build_config | 2 | configuration | R | uses `PlatformLookupUtil` |
| `CONFIGURED_TARGET` | blaze_sky_analysis | 3 | Analysis 2 | C | gS ConfiguredTargetFunction.java:287; def; CPU semaphore |
| `ASPECT` | blaze_sky_analysis | 3 | Analysis 2 | C | gS AspectFunction.java:283; def |
| `TOP_LEVEL_ASPECTS` | blaze_sky_analysis | 3 | Analysis 2 | C | gS ToplevelStarlarkAspectFunction.java:134; def |
| `CqueryTransitionResolverKey` | blaze_sky_analysis | 3 | Analysis 2 | R | def |
| `LOAD_ASPECTS` | blaze_sky_analysis | 3 | Analysis 2 | R | |
| `RegisteredExecutionPlatformsKey` | blaze_sky_analysis | 3 | Analysis 2 | R | uses `TargetPatternUtil` |
| `RegisteredToolchainsKey` | blaze_sky_analysis | 3 | Analysis 2 | R | uses `TargetPatternUtil` |
| `SingleToolchainResolutionKey` | blaze_sky_analysis | 3 | Analysis 2 | R | |
| `ToolchainContextKey` | blaze_sky_analysis | 3 | Analysis 2 | R | |
| `StarlarkBuildSettingsDetailsKey` | blaze_sky_analysis | 3 | Analysis 2 | R | |
| `BuildOptionsScopeKey` | blaze_sky_analysis | 3 | Analysis 2 | R | |
| `ParsedFlagsKey` | blaze_sky_analysis | 3 | Analysis 2 | R | |
| `FlagSetKey` | blaze_sky_analysis | 3 | Analysis 2 | R | |
| `RepositoryDirectoryKey` | blaze_sky_loading | 4 | Server 2 | R | gS RepositoryFetchFunction.java:180; worker environment |
| `LocalRepositoryLookupKey` | blaze_sky_loading | 4 | Server 2 | R | |
| `RepositoryMappingKey` | blaze_sky_loading | 4 | Server 2 | R | |
| `SingleExtensionEvalKey` | blaze_repo_rules (placeholder in blaze_bzlmod) | 4 | Server 2 | R | gS RegularRunnableExtension.java:232; worker environment |
| `SingleExtensionKey` | blaze_repo_rules (placeholder in blaze_bzlmod) | 4 | Server 2 | R | |
| `SingleExtensionUsagesKey` | blaze_repo_rules | 4 | Server 2 | R | |
| `ModuleExtensionRepoMappingEntriesKey` | blaze_repo_rules | 4 | Server 2 | R | |
| `RepoDefinitionKey` | blaze_repo_rules | 4 | Server 2 | R | |
| `RepoEnvironmentKey` | blaze_repo_rules | 4 | Server 2 | R | |
| `DirectoryTreeDigestKey` | blaze_repo_rules | 4 | Server 2 | R | |
| `BazelModTidyKey` | blaze_repo_rules | 4 | Server 2 | R | |
| `BazelFetchAllKey` | blaze_repo_rules | 4 | Server 2 | R | |
| `VendorFileKey` | blaze_repo_rules | 4 | Server 2 | R | |
| `ModuleFileKey` | blaze_bzlmod | 4 | Server 2 | R | gS ModuleFileFunction.java:191, :293 (exclusive branches) |
| `BazelModuleResolutionKey` | blaze_bzlmod | 4 | Server 2 | R | gS BazelModuleResolutionFunction.java:105; calls `Discovery` |
| `BazelDepGraphKey` | blaze_bzlmod | 4 | Server 2 | R | |
| `BazelModuleInspectorKey` | blaze_bzlmod | 4 | Server 2 | R | |
| `BazelLockFileKey` | blaze_bzlmod | 4 | Server 2 | R | |
| `RegistryKey` | blaze_bzlmod | 4 | Server 2 | R | |
| `RepoSpecKey` | blaze_bzlmod | 4 | Server 2 | R | |
| `YankedVersionsKey` | blaze_bzlmod | 4 | Server 2 | R | |
| `ClientEnvironmentKey` | blaze_bzlmod | 4 | Server 2 | R | |
| `ActionExecutionKey` | blaze_sky_exec | 5 | Execution 3 | E | gS ActionExecutionFunction.java:265; futures; request-order site action_execution_function.rs:250 |
| `ActionTemplateExpansionKey` | blaze_sky_top (execution_phase.rs:322) | 5 | Execution 3 | C | SkyframeExecutor.java:940; ActionTemplateExpansionFunction.java:71, :98; an `ActionLookupKey` |
| `ArtifactKey` | blaze_sky_exec | 5 | Execution 3 | E | `Artifact` is an `ExecutionPhaseSkyKey` (Artifact.java:119-126) |
| `ArtifactNestedSetKey` | blaze_sky_exec | 5 | Execution 3 | E | |
| `DirectoryArtifactTraversalRequest` | blaze_sky_exec | 5 | Execution 3 | E | a `TraversalRequest` (ArtifactFunction.java:570) |
| `TargetCompletionKey` | blaze_sky_exec | 5 | Execution 3 | E | stallable; `TopLevelActionLookupKeyWrapper` |
| `AspectCompletionKey` | blaze_sky_exec | 5 | Execution 3 | E | stallable; `TopLevelActionLookupKeyWrapper` |
| `TestCompletionKey` | blaze_sky_exec | 5 | Execution 3 | R | |
| `BuildDriverKey` | blaze_sky_exec | 5 | Execution 3 | R | gS BuildDriverFunction.java:161 |
| `TargetPatternKey` | blaze_sky_loading | 6 | Query | R | |
| `TargetPatternSequence` | blaze_sky_loading | 6 | Query | R | |
| `PrepareDepsOfPatternKey` | blaze_sky_loading | 6 | Query | R | |
| `PrepareDepsOfTargetsUnderDirectoryKey` | blaze_sky_loading | 6 | Query | R | |
| `CollectTargetsInPackageKey` | blaze_sky_loading | 6 | Query | R | |
| `CollectPackagesUnderDirectoryKey` | blaze_sky_loading | 6 | Query | R | |
| `RecursivePkgKey` | blaze_sky_loading | 6 | Query | R | |
| `TransitiveTargetKey` | blaze_sky_loading | 6 | Query | R | |
| `TransitiveTraversalKey` | blaze_sky_loading | 6 | Query | R | |
| `TargetPatternPhaseKey` | blaze_sky_top | 6 | Query | R | |
| `TestsForTargetPatternKey` | blaze_sky_top | 6 | Query | R | |
| `TestExpansionKey` | blaze_sky_top | 6 | Query | R | |
| `TargetPatternErrorKey` | blaze_sky_top | 6 | Query | R | |
| `GenQueryScopeKey` | blaze_rules | 6 | Query | R | gS GenQueryPackageProviderFactory.java:189; partial reevaluation |
| `FileStateKey` | blaze_sky_loading | 6 | Sweep | R | |
| `DirectoryListingStateKey` | blaze_sky_loading | 6 | Sweep | R | |
| `FileSymlinkCycleUniquenessKey` | blaze_sky_loading | 6 | Sweep | R | |
| `FileSymlinkInfiniteExpansionUniquenessKey` | blaze_sky_loading | 6 | Sweep | R | |
| `FileKey` | blaze_sky_loading | 6 | Sweep | R | |
| `DirectoryListingKey` | blaze_sky_loading | 6 | Sweep | R | |
| `ACTION_LOOKUP_CONFLICT_FINDING` | blaze_sky_top | 6 | Sweep | R | |
| `TOP_LEVEL_ACTION_LOOKUP_CONFLICT_FINDING` | blaze_sky_top | 6 | Sweep | E | its key is a `TopLevelActionLookupKeyWrapper` (TopLevelActionLookupConflictFindingFunction.java:72) |
| `WorkspaceStatusKey` | blaze_sky_top | 6 | Sweep | C | an `ActionLookupKey` (WorkspaceStatusValue) |
| `CoverageReportKey` | blaze_sky_top | 6 | Sweep | C | an `ActionLookupKey` (CoverageReportValue) |

Java's 17th `getState` site, SkyValueRetrieverUtils.java:72, belongs to remote analysis caching,
which is out of scope.

## Appendix B. Every file with lookup sites, with the function it runs under

From `scripts/restart-inventory summary` on 2026-12-12 (revision 4, with N-3's receiver rule): 476
sites (requests and `values_missing()` checks, a rough count by name) in 91 files. `scripts/restart-inventory check` fails for a file with
lookup sites that is not in this table. A file is read, and its sites converted where needed, in
the stage of the first function it runs under (10.3); the owner of the file's crate does the edit
when that is not the stage's owner.

| File | Requests / checks | Runs under | Stage | Owner |
| --- | --- | --- | --- | --- |
| `crates/blaze_build_config/src/skyframe.rs` | 6 / 1 | the five blaze_build_config functions | 2 | configuration |
| `crates/blaze_bzlmod/src/skyframe/config.rs` | 1 / 0 | `RepoDefinitionKey` (repo root lookup) | 4 | Server 2 |
| `crates/blaze_bzlmod/src/skyframe/dep_graph_function.rs` | 5 / 1 | `BazelDepGraphKey` | 4 | Server 2 |
| `crates/blaze_bzlmod/src/skyframe/extension_placeholder.rs` | 4 / 0 | the placeholders of `SingleExtensionEvalKey`, `SingleExtensionKey` | 4 | Server 2 |
| `crates/blaze_bzlmod/src/skyframe/module_file_function.rs` | 3 / 1 | `ModuleFileKey` | 4 | Server 2 |
| `crates/blaze_bzlmod/src/skyframe/registry_functions.rs` | 4 / 0 | `RegistryKey`, `RepoSpecKey`, `YankedVersionsKey` | 4 | Server 2 |
| `crates/blaze_bzlmod/src/skyframe/resolution_function.rs` | 5 / 0 | `BazelModuleResolutionKey` | 4 | Server 2 |
| `crates/blaze_remote/src/remote_repo_contents_cache_impl.rs` | 1 / 6 | `RepositoryDirectoryKey` (:198-568) | 4 | blaze_remote's owner, with Server 2 |
| `crates/blaze_repo_rules/src/bzl_load.rs` | 1 / 0 | bzlmod `.bzl` loads under `SingleExtensionEvalKey`, `RepositoryDirectoryKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/bzlmod/bazel_fetch_all_function.rs` | 4 / 0 | `BazelFetchAllKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/bzlmod/bazel_mod_tidy_function.rs` | 4 / 1 | `BazelModTidyKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/bzlmod/repo_mapping_entries.rs` | 2 / 0 | `ModuleExtensionRepoMappingEntriesKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/bzlmod/single_extension.rs` | 2 / 0 | `SingleExtensionKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/bzlmod/single_extension_eval_function.rs` | 3 / 1 | `SingleExtensionEvalKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/bzlmod/single_extension_usages.rs` | 1 / 0 | `SingleExtensionUsagesKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/bzlmod/vendor_file_function.rs` | 1 / 0 | `VendorFileKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/external_repos.rs` | 2 / 0 | `RepositoryMappingKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/repository/digest_writer.rs` | 0 / 1 | `RepositoryDirectoryKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/repository/directory_tree_digest.rs` | 3 / 3 | `DirectoryTreeDigestKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/repository/remote_helpers.rs` | 0 / 1 | `RepositoryDirectoryKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/repository/repo_definition_function.rs` | 4 / 5 | `RepoDefinitionKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/repository/repo_environment_function.rs` | 1 / 1 | `RepoEnvironmentKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/repository/repo_recorded_input.rs` | 7 / 4 | `RepositoryDirectoryKey`, `SingleExtensionEvalKey` (recorded inputs) | 4 | Server 2 |
| `crates/blaze_repo_rules/src/repository/repository_fetch_function.rs` | 6 / 11 | `RepositoryDirectoryKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/repository/repository_utils.rs` | 1 / 0 | `RepositoryDirectoryKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/setup.rs` | 3 / 0 | `ModuleFileKey`, `BazelLockFileKey` | 4 | Server 2 |
| `crates/blaze_repo_rules/src/starlark/base_external_context.rs` | 0 / 1 | `RepositoryDirectoryKey`, `SingleExtensionEvalKey` (the Starlark contexts of a fetch and an extension, through `SkyEnv`; :1580 hands the environment to a recorded input's request, :1584 checks): the worker-environment file of 5.6 | 4 | Server 2 |
| `crates/blaze_rules/src/genquery/gen_query.rs` | 2 / 0 | `CONFIGURED_TARGET` (the genquery rule, :680, :722) | 3 | blaze_rules' owner, with Analysis 2 |
| `crates/blaze_rules/src/genquery/gen_query_package_provider.rs` | 1 / 1 | `GenQueryScopeKey` | 6 | Query |
| `crates/blaze_rules/src/includescanning/cpp_include_scanning_context_impl.rs` | 0 / 1 | `ActionExecutionKey` (:330) | 5 | blaze_rules' owner, with Execution 3 |
| `crates/blaze_rules/src/starlarkdocextract/starlark_doc_extract.rs` | 2 / 0 | `CONFIGURED_TARGET` (:128, :282) | 3 | blaze_rules' owner, with Analysis 2 |
| `crates/blaze_sky_analysis/src/aspect_function.rs` | 5 / 6 | `ASPECT` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/build_options_scope_function.rs` | 3 / 1 | `BuildOptionsScopeKey` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/configured_target_function.rs` | 3 / 2 | `CONFIGURED_TARGET` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/cquery_transition_resolver.rs` | 2 / 0 | `CqueryTransitionResolverKey` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/dependency_resolver.rs` | 1 / 0 | `CONFIGURED_TARGET`, `ASPECT`, `CqueryTransitionResolverKey` (the exec transition loader) | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/flag_set_function.rs` | 3 / 1 | `FlagSetKey` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/incompatible_target_checker.rs` | 1 / 0 | `CONFIGURED_TARGET` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/load_aspects_function.rs` | 1 / 0 | `LOAD_ASPECTS` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/parsed_flags_function.rs` | 1 / 0 | `ParsedFlagsKey` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/platform/platform_function.rs` | 4 / 0 | `PlatformValueKey` | 2 | configuration, with Analysis 2 (file in blaze_sky_analysis) |
| `crates/blaze_sky_analysis/src/platform/platform_producer.rs` | 1 / 0 | `BuildConfigurationKeyValueKey` (through `build_configuration_key_producer.rs`), then stage 3's producers | 2 | configuration, with Analysis 2 |
| `crates/blaze_sky_analysis/src/producers/configured_target_and_data_producer.rs` | 1 / 1 | `CONFIGURED_TARGET`, `ASPECT` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/producers/dependency_map_producer.rs` | 2 / 1 | `CONFIGURED_TARGET`, `ASPECT` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/producers/starlark_build_settings_details_function.rs` | 1 / 1 | `StarlarkBuildSettingsDetailsKey` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/producers/target_and_configuration_producer.rs` | 3 / 0 | `TOP_LEVEL_ASPECTS`, `CqueryTransitionResolverKey` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/producers/transition_applier.rs` | 1 / 1 | `CONFIGURED_TARGET`, `ASPECT`, `TOP_LEVEL_ASPECTS`, `CqueryTransitionResolverKey` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/toolchains/constraint_value_lookup_util.rs` | 1 / 1 | toolchain resolution (through `PlatformKeys`) | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/toolchains/platform_keys.rs` | 1 / 1 | `ToolchainContextKey` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/toolchains/platform_lookup_util.rs` | 2 / 5 | `PlatformValueKey`, `BaselineOptionsKey`, then stage 3's toolchain functions | 2 | configuration, with Analysis 2 |
| `crates/blaze_sky_analysis/src/toolchains/registered_execution_platforms.rs` | 4 / 3 | `RegisteredExecutionPlatformsKey` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/toolchains/registered_toolchains.rs` | 4 / 3 | `RegisteredToolchainsKey` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/toolchains/single_toolchain_resolution.rs` | 2 / 1 | `SingleToolchainResolutionKey` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/toolchains/target_pattern_util.rs` | 1 / 3 | `RegisteredToolchainsKey`, `RegisteredExecutionPlatformsKey` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/toolchains/toolchain_resolution_function.rs` | 2 / 2 | `ToolchainContextKey` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/toolchains/toolchain_type_lookup_util.rs` | 1 / 1 | `ToolchainContextKey` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/toolchains/unloaded_toolchain_contexts_producer.rs` | 1 / 1 | `CONFIGURED_TARGET`, `ASPECT` | 3 | Analysis 2 |
| `crates/blaze_sky_analysis/src/toplevel_starlark_aspect_function.rs` | 4 / 3 | `TOP_LEVEL_ASPECTS` | 3 | Analysis 2 |
| `crates/blaze_sky_exec/src/action_execution_function.rs` | 5 / 12 | `ActionExecutionKey` | 5 | Execution 3 |
| `crates/blaze_sky_exec/src/artifact_function.rs` | 6 / 2 | `ArtifactKey` | 5 | Execution 3 |
| `crates/blaze_sky_exec/src/build_driver_function.rs` | 2 / 3 | `BuildDriverKey` | 5 | Execution 3 |
| `crates/blaze_sky_exec/src/completion_function.rs` | 1 / 2 | `TargetCompletionKey`, `AspectCompletionKey` | 5 | Execution 3 |
| `crates/blaze_sky_exec/src/discovery_env.rs` | 4 / 6 | `ActionExecutionKey` (input discovery) | 5 | Execution 3 |
| `crates/blaze_sky_exec/src/recursive_filesystem_traversal_function.rs` | 5 / 4 | `DirectoryArtifactTraversalRequest` | 5 | Execution 3 |
| `crates/blaze_sky_exec/src/skyframe_action_executor.rs` | 2 / 1 | `ActionExecutionKey` | 5 | Execution 3 |
| `crates/blaze_sky_exec/src/test_completion_function.rs` | 3 / 2 | `TestCompletionKey` | 5 | Execution 3 |
| `crates/blaze_sky_loading/src/bzl_compile.rs` | 1 / 0 | `BzlCompileKey` | 2 | configuration |
| `crates/blaze_sky_loading/src/bzl_load.rs` | 6 / 1 | `BzlLoadKey` | 2 | configuration |
| `crates/blaze_sky_loading/src/containing_package_lookup.rs` | 3 / 0 | `ContainingPackageLookupKey` | 2 | configuration |
| `crates/blaze_sky_loading/src/directory_listing.rs` | 2 / 1 | `DirectoryListingKey`, `DirectoryListingStateKey` | 6 | Sweep |
| `crates/blaze_sky_loading/src/file.rs` | 5 / 4 | `FileKey` | 6 | Sweep |
| `crates/blaze_sky_loading/src/file_state.rs` | 1 / 1 | `FileStateKey` | 6 | Sweep |
| `crates/blaze_sky_loading/src/globs.rs` | 4 / 4 | `GlobsKey`, `GlobDescriptor` | 2 | configuration |
| `crates/blaze_sky_loading/src/ignored_subdirectories.rs` | 4 / 4 | `IgnoredSubdirectoriesKey` | 2 | configuration |
| `crates/blaze_sky_loading/src/package_function.rs` | 12 / 6 | `PACKAGE` | 2 | configuration |
| `crates/blaze_sky_loading/src/package_lookup.rs` | 5 / 0 | `PackageLookupKey` | 2 | configuration |
| `crates/blaze_sky_loading/src/package_pieces.rs` | 7 / 0 | `PackageDeclarationsKey`, `MacroInstanceKey`, `EvalMacroKey`, `NonFinalizerPackagePiecesKey` | 2 | configuration |
| `crates/blaze_sky_loading/src/prepare_deps.rs` | 9 / 7 | `PrepareDepsOfPatternKey`, `PrepareDepsOfTargetsUnderDirectoryKey`, `CollectTargetsInPackageKey` | 6 | Query |
| `crates/blaze_sky_loading/src/project_function.rs` | 4 / 0 | `ProjectKey`, `ProjectFilesLookupKey` | 2 | configuration |
| `crates/blaze_sky_loading/src/recursive_pkg.rs` | 8 / 7 | `RecursivePkgKey`, `CollectPackagesUnderDirectoryKey` | 6 | Query |
| `crates/blaze_sky_loading/src/repo_file.rs` | 5 / 2 | `RepoFileKey`, `RepoPackageArgsKey` | 2 | configuration |
| `crates/blaze_sky_loading/src/repos.rs` | 2 / 0 | `RepositoryMappingKey`, `RepositoryDirectoryKey` | 4 | Server 2, with the configuration thread (file in blaze_sky_loading) |
| `crates/blaze_sky_loading/src/starlark_builtins.rs` | 4 / 1 | `StarlarkBuiltinsKey` | 2 | configuration |
| `crates/blaze_sky_loading/src/target_pattern_function.rs` | 6 / 1 | `TargetPatternKey`, `TargetPatternSequence` | 6 | Query |
| `crates/blaze_sky_loading/src/transitive_target.rs` | 3 / 2 | `TransitiveTargetKey` | 6 | Query |
| `crates/blaze_sky_loading/src/transitive_traversal.rs` | 2 / 4 | `TransitiveTraversalKey` | 6 | Query |
| `crates/blaze_sky_top/src/action_lookup_conflict_finding_function.rs` | 10 / 4 | `ACTION_LOOKUP_CONFLICT_FINDING`, `TOP_LEVEL_ACTION_LOOKUP_CONFLICT_FINDING` | 6 | Sweep |
| `crates/blaze_sky_top/src/action_template_expansion_function.rs` | 1 / 1 | `ActionTemplateExpansionKey` | 5 | Execution 3 |
| `crates/blaze_sky_top/src/execution_seam.rs` | 19 / 3 | `ArtifactKey`, `BuildDriverKey` (the execution functions' hooks in blaze_sky_top) | 5 | Execution 3 |
| `crates/blaze_sky_top/src/skyframe_executor.rs` | 4 / 0 | :2749, :2771: the environment callbacks of the configuration functions; :2376, :2387 are graph reads (`WalkableGraph`), not lookup sites | 2 | configuration, with the file's owner |
| `crates/blaze_sky_top/src/target_pattern_phase.rs` | 13 / 10 | `TargetPatternPhaseKey`, `TestsForTargetPatternKey`, `TestExpansionKey`, `TargetPatternErrorKey` | 6 | Query |
