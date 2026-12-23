# The restart model in blaze_skyframe: plan (option A), revision 9

I3, owner of blaze_skyframe. Revision 9, 2026-12-13: the answers to the seventh review
(docs/reviews/2026-12-13-restart-plan-r8.md, STOP bound to revision 8's sha256 `01a46320…`, code
at checkpoint 57k, `2c8eca08`; section 20 maps each finding to its answer): a frame on a held slot
stands for the worker whose slot it holds (N-28); an inline parent's continuation is a resume too
(N-29); one wait, one end (N-30); today's wait for a key another thread owns returns by a resume
(N-31); the frame's thread after its task at more than one thread (N-32); the measured bound and
the failed thread start (N-33); P3 and P4. Lines of `fork_join_pool.rs`, `evaluator.rs` and
`environment.rs` that revision 9 adds are of `2c8eca08` (the same sha256s as revision 8's).
Revision 8, 2026-12-13: the answers to the sixth review
(docs/reviews/2026-12-13-restart-plan-r7.md, STOP bound to revision 7's sha256 `0d7635d2…`;
section 19 maps each finding to its answer): state 1's return rewritten (N-25: the commit that
ends a parked frame's wait enqueues a resume task where Java enqueues the parent, and the worker
that takes it lends the frame its slot), the residual of revision 7 closed with it (N-26), state 1's
and state 8's parks forced (N-27), P3 and P4. N1's repair has been in the tree since 13:57:48
(`blaze_sky_exec/src/action_execution_permit.rs`); 0b is still cut on checkpoint 57k, which root
names.
Revision 7, 2026-12-13: the answers to the fifth review
(docs/reviews/2026-12-13-restart-plan-r6.md, STOP at `f16ce89e` with fix5's working tree; section
18 maps each finding to its answer): state 1's wait rule rewritten (N-21), the precondition of 0b
(N-22), the scope of stage 5a (N-24), P3 and P4. **Stage 0b is cut on a re-checked commit that
holds fix5 (the routing of execution-phase keys, 4.4) and the repair of the engine re-check's N1
(an `ActionConcurrencyMeter` permit held across a wait) with its test. The engine reviewer's
re-check of that commit carries N2 (the action order at `--jobs=1`) as open, with its end at stage
5a's gate (4.5)** (docs/reviews/2026-12-13-engine-diff-57i-recheck1.md, STOP at `f16ce89e`). The
cut is sound with N2's order open: 0b changes no product function's mode, so it cannot move that
order, and the order comes from restarts of the execution functions, so nothing short of 5a
repairs it (section 9 reports the probe per stage). Root arranges the commit (checkpoint 57k) and
the engine re-check; the commit is named when 0b is cut, and it is neither 57c nor 57j (N-12).
Checkpoint 57c's repairs, named below, are in that engine.
Revision 6, 2026-12-13: the answers to the fourth review (docs/reviews/2026-12-13-restart-plan-r5.md,
STOP at `f534349b`; section 17) and root's item (c) of 2026-12-13 (4.5, an early execution stage).
Revision 5, 2026-12-13: section 4.4 (stage 0b as opened at
checkpoint 57j), with the rows it changes in 4.3 and 10.2; the rest is revision 4's text.
Revision 4, 2026-12-12. Code cited at `084c8c44`: the PASS of the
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
  PASS (docs/reviews/2026-12-12-restart-plan-r3.md, `a81b17c7`), with N-1 to N-10 owed;
- revision 4, sha256 `acf091d6…` (at `e68dacd5`), `~/.cache/blaze/work/i3/skyframe-restart-r4.md`;
- revision 5, sha256 `e9be246d2becff85…`, `~/.cache/blaze/work/i3/review/skyframe-restart-r5.md`,
  STOP (docs/reviews/2026-12-13-restart-plan-r5.md, `f534349b`: N-11 P1, N-13 P2; N-12 P2 owed;
  N-14 to N-20 P3; P4);
- revision 6, sha256 `e31b88128770792808…`, `~/.cache/blaze/work/i3/review/skyframe-restart-r6.md`,
  STOP (docs/reviews/2026-12-13-restart-plan-r6.md, `f16ce89e` with fix5's working tree: N-21 P1;
  N-22 and N-24 P2 owed; P3; P4);
- revision 7, sha256 `0d7635d25bf46ca937bf9fb51c766571eada08b241c31af88c99b27cd265c207`,
  `~/.cache/blaze/work/i3/review/skyframe-restart-r7.md`, STOP (docs/reviews/2026-12-13-restart-plan-r7.md,
  on `0f520b3c`'s tree: N-25 P1; N-26 and N-27 P2; P3; P4);
- revision 8, sha256 `01a46320d831b019a7852359af5239104015162880c7132a5664f93fb2ebacfe`,
  `~/.cache/blaze/work/i3/review/skyframe-restart-r8.md`, STOP (docs/reviews/2026-12-13-restart-plan-r8.md,
  at `2c8eca08`: N-28 P1; N-29 to N-33 P2; P3; P4).

Revision 3 answered every P1 and P2 of the second review in the text, with the Java lines
(section 15). Revision 4 answers N-1 to N-10 of the third review in the text where the plan
changes; section 16 maps each to its answer.

This is a plan for review. No code of the restart model is written before a revision passes, the
type-only stage 1 included (root, 2026-12-12).

Background: `~/.cache/blaze/work/i3/restart-model.md` (sections a to c). Option B, the deferring
lookup, has been in since checkpoint 56.

Java paths are relative to `src/main/java/com/google/devtools/build/` at the pin. Rust lines are
of `084c8c44` in sections 1, 3, 6 and 8 unless a line names another commit (N-20); section 1.1
gives what stage 0a changed. Lines of 4.4, 4.5 and 17 are of `f16ce89e` or name the item. Lines of
`fork_join_pool.rs` in state 1 (revision 8) are of the working tree on `ff6d5ef7` (sha256
`752dadcc…`, the class A step in); revision 8's lines of `evaluator.rs` (sha256 `aba7a4b6…`) and
`environment.rs` (sha256 `30c2ad9e…`) in state 1, state 8 and section 19 are of the same tree.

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

### 1.1 What stage 0a changed (revision 6, N-20)

Section 1 is the engine at `084c8c44`. Stage 0a replaced its thread pieces under the blocking
engine:
- `root_queue`, `BatchPool`, `Permits` and `BatchCompletion` are gone. Roots are root tasks per
  route (`min(roots, parallelism())`, F12 of the engine review of 57i); a batch is a `Batch` with a
  `BatchGuard`, its slots taken by the requester (last to first) or by `CountedTask`s on the key's
  pool; a thread that blocks does so inside `managed_block` (`blaze_util/src/concurrent/
  fork_join_pool.rs`), which lowers the pool's running count so that a replacement worker can
  start (`SpareThreadBudget`, `ensure_worker_for_queued_tasks`, `WorkerSlot`).
- The pools are `NamedForkJoinPool`s with Java's names (2.1), one set per evaluation by the
  shape of 2.1.
- `ActionConcurrencyMeter` bounds running actions (engine review F1).
- Execution-phase keys requested from a thread of another pool are handed to a task of the
  execution pool while the requester parks (fix5; 4.4). Keys of the regular and CPU-heavy pools
  are still computed by their requester from another pool.
- `some_parked_condition_met` and `register_deferred_deps` moved (`f16ce89e`: :2460 on and :5066
  on).
- The activity account is not yet the one of state 4 (N-14): see 4.4.

Every piece added for the blocking engine is marked "deleted in stage 7" in the code and listed in
section 11.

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
- Profile lanes (N-12 item 5). The profile's sort index comes from the thread name's prefix and
  number (lib/profiler/ThreadMetadata.java:117-128). Since fix5 the execution-phase keys are on
  `skyframe-evaluator-execution-N` lanes, as in Java. Until stage 7 two things stay different: the
  number of lanes per pool (one more worker per blocked thread: on re2 at `--jobs=8`, 55
  execution lanes against the oracle's 8, `scripts/skyframe/profile-lanes`), and a requester's lane
  holding its task for the whole wait, including a `FILE` or other regular key computed under an
  execution key, which stays on the execution lane until the restart model routes it (stage 6 for
  `FILE`; from 5a on, a `FILE` requested by a restartable `ARTIFACT` is enqueued on the regular
  pool by state 3, and only a `FILE` under a function still blocking stays on the requester's
  lane). Section 9's profile item reads both per stage.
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
     `enqueueChild` for the others (:762-771): reverse dep, `ALREADY_EVALUATING`, signal for a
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
| 0b | **The restartable path and the mixed mode.** The mode flag, 2.2, 2.3, section 5, the states of section 6, the test modes of section 8, the released tests of 10.2. Starts on the re-checked commit of the header: fix5 and N1's repair in, N2's order carried open to 5a's gate (revision 7, N-22; the commit named when 0b is cut; 57c's repairs of NEW-1, OPEN-1, N-5, O-2 are in it). No product function changes mode. See 4.1, 4.4 and 4.5. | I3 | 23-35 |
| 1 | **Driver ownership** (section 5.5). `StateMachine` and `Driver` become `Send + 'static` in the eight files of 5.5, `build_configuration_key_producer.rs` included (P3-1). Types only: every test of the touched crates passes unchanged. | I3 (state.rs), configuration thread (globs.rs, blaze_build_config), Analysis 2 (producers) | 6-9 |
| 2 | **Loading and configuration.** The functions marked 2 in appendix A. GLOBS with `ConcurrentSkyFunctionEnvironment` and `SkipsBatchPrefetch` (P3-5). The files of 10.3 for stage 2. | configuration thread (+ I3) | 6-9 |
| 3 | **Configured targets and aspects.** The functions marked 3. The CPU semaphore becomes Java's (released in `compute`'s finally, ConfiguredTargetFunction.java:403-412); its informee hook stays for blocking mode until stage 7. | Analysis 2 (+ I3; blaze_rules' owner for `gen_query.rs` and `starlark_doc_extract.rs`) | 7-10 |
| 4 | **bzlmod and repositories.** The functions marked 4. `REPOSITORY_DIRECTORY` and `SINGLE_EXTENSION_EVAL` on the worker environment (section 5.6). `ModuleFileFunction` and `BazelModuleResolutionFunction` keep compute state. | Server 2 (+ I3; blaze_remote's owner for `remote_repo_contents_cache_impl.rs`) | 8-12 |
| 5a | **Early execution** (revision 6, 4.5): `ACTION_EXECUTION`, `ARTIFACT`, `ARTIFACT_NESTED_SET` restartable, with what a restartable `ACTION_EXECUTION` cannot leave behind (revision 7, N-24): `ActionExecutionState` and the shared action futures, input-discovery restarts and the C++ include scanning's requests, rewinding, the meter's place. The rest of stage 5 stays blocking above and below them. After 0b, before or beside stage 2. | Execution 3 (+ I3; blaze_rules' owner for `cpp_include_scanning_context_impl.rs`) | 10-14 |
| 5 | **Execution.** The functions marked 5 that 5a did not flip, `ActionTemplateExpansionKey` included (P2-3): the traversal, completion and test functions; `BuildDriverFunction`. Stallable keys queued as Java does. The include-scanning pools. | Execution 3 (+ I3) | 3-5 |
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

### 4.4 Stage 0b as opened at checkpoint 57j (revision 5), and what revision 6 changes

Revision 5 said stage 0a ends at checkpoint 57j. The engine re-check at `f16ce89e` (57j) is STOP
on N1 and N2. N2's order closes only at 5a (4.5), so stage 0a ends at the re-checked checkpoint
that holds fix5 and N1's repair, with N2 carried open by the engine reviewer (revision 7, N-22);
0b is cut there (header, risk 7). 57j brought the pools of 2.1, `ActionConcurrencyMeter` (engine review
2026-12-13-engine-diff-57i, F1) and Java's batch order at one thread (F2, F3). Section 9's re2
runs at `--jobs=8` read a peak of 8 running actions on every run, the oracle's control 8 too.

**The activity account at `f16ce89e` (N-14).** It is not "always kept": `task_dropped`,
`thread_started`, `thread_exited`, `park` and `unpark` return at once without a stall gate
(`evaluator.rs:2275-2415` at `f16ce89e`); there is one `queued` count, not one per pool; there are
no futures. State 4's account is therefore 0b's work in full; its rule stands as written. Its cost:
one lock at every enqueue, at the start and end of every evaluation of a node, where Java keeps an
atomic count (`AbstractQueueVisitor`'s `remainingTasks`). Measured under section 9's time bound,
in 0b's first step that keeps it.

Revision 5 changes stage 0b as follows; everything else in 4.1 stands.

**Added to 0b (root's ruling of 2026-12-13 on audit `67992709`, section 3):**
- interruptible, parallel invalidation: `InvalidatingNodeVisitor` on `ForkJoinQuiescingExecutor`
  (InvalidatingNodeVisitor.java), in place of `invalidation.rs`'s invalidators that run to the
  end. It releases `dirty_and_changed_value_is_changed` (memoizing_evaluator_test.rs:4467) and
  the six `interrupt*` entries of `ignored!` (eager_invalidator_test.rs:499-515; six need the
  interrupt, EagerInvalidatorTest.java:349, :502, :538);
  `interrupt_during_rewind_parent_already_signaled` (same list; EagerInvalidatorTest.java:666) is
  released by `Reset`, rewinding and the deleting visitor, not by the interrupt (4.1). The "out of
  plan" paragraph of 10.2 no longer holds for these tests. Revision 6 (N-16):
  - **What is ported.** Each visitor is a `ForkJoinQuiescingExecutor` that owns a pool of its own
    (`dirty node visitor`, `deleting node visitor`, `availableProcessors()` threads) with its own
    `ErrorClassifier` (InvalidatingNodeVisitor.java:79-87, :95-103, :243, :420), not the
    evaluation's pools; the pending sets that survive an interrupt (:170-226); the skip at
    `Thread.interrupted()` (:513); the deleting visitor's chunked start and its removal of reverse
    deps after quiescence (:255-296); the `InterruptedException` out of `EagerInvalidator.delete`
    and `invalidate` (EagerInvalidator.java:30-91) to `performInvalidation`
    (AbstractInMemoryMemoizingEvaluator.java:150, :481-489).
  - **What 0b's other work depends on.** Nodes left in flight by an interrupted evaluation are
    deleted at the next one (AbstractInMemoryMemoizingEvaluator.java:131-134). A restartable node
    is in flight from `enqueueing` (NodeEntryVisitor.java:239-240) to `evaluated`, and the deleting
    visitor decides the kind of each reverse dep from the node's declared deps
    (`getAllDirectDepsForIncompleteNode`, InvalidatingNodeVisitor.java:328-385). That holds only
    with 2.2's order and with state 8's rule for the edge (N-15). State 5's tests get: an
    interrupt with a restartable node queued, running and between runs, then the next evaluation
    (its deletion clean, the graph consistent).
  - **Order.** The port stands on stage 0a's classes only. It is 0b's first step, with its own run
    of the ported `EagerInvalidatorTest`, so that a regression there is told apart from the
    restartable path (the argument of N-9). Root released it after fix5 lands and the inventory
    check passes.
  - **Text that goes with it:** `invalidation.rs:4-7`, `lib.rs:148`, PORTING.md :165-167 (root).
  - **Estimate:** 3-5 days (revision 5 said 2-3). The visitors borrow the graph, receiver and
    state today and keep ordered sets (`invalidation.rs:75-78, :114-123, :347`); pool tasks cannot.
- `getParallelEvaluationExecutor` stays in 0b (10.1); it releases the two
  `testParallelSkyFunctionComputation_*` tests (10.2). It returns the evaluation's executor itself
  (SkyFunctionEnvironment.java:1141-1143; ParallelEvaluatorContext.java:184-186), and both tests
  assert the same instance (ParallelEvaluatorTest.java:4151, :4206). Revision 5's "on the regular
  pool" is only where `execute(Runnable)` of a `MultiExecutorQueueVisitor` sends such a task
  (GlobsFunction.java:183-189). It needs nothing of the restartable path (N-18). Their ignore reasons and the skip line at
  environment.rs:101 now name stage 0b (engine review 57i, F5).

**Rows with an end (root, 2026-12-13):** three `rewinding_test.rs` tests wait for the evaluator's
restart and external-dep model. Their listeners act on events that only a restartable function
causes.

| Test | Event it waits for | Engine part (0b, I3) | Released | End |
| --- | --- | --- | --- | --- |
| `building_parent_found_undone_child_not_tolerated_without_rewinding` (RewindingTest.java:165) | `GET_BATCH(PREFETCH)` of `//foo:dep` when `//foo:top` restarts | restart and `batchPrefetch` (2.2, 4.1), with an engine test that a restarted test function's prefetch reports `GET_BATCH(PREFETCH)` | stage 5a, Execution 3 (the action functions become restartable; revision 7, N-24) | stage 5a's checkpoint: the test runs; if it fails, a finding |
| `flaky_action_fails_after_rewind_race_with_indirect_consumer_undone_during_input_checking` (RewindingTest.java:322) | `GET_BATCH(PREFETCH)` of the `ArtifactNestedSetKey` when `:top2` restarts | as above | stage 5a, Execution 3 | as above |
| `parallel_track_shared_actions_rewound` (RewindingTest.java:234) | `ADD_EXTERNAL_DEP` of a shared action | `dependOnFuture` / `addExternalDep` (4.1), with an engine test that reports `ADD_EXTERNAL_DEP` | stage 5a, Execution 3 (shared action futures) | as above |

Revision 6 (N-17). Each event is one only a restart or a future causes in these builds:
`GET_BATCH` with `Reason.PREFETCH` per key comes from `batchPrefetch` over the previously
requested deps (SkyFunctionEnvironment.java:234-240), which a node of a clean build has only on a
restart; `ADD_EXTERNAL_DEP` only from `dependOnFuture`. Two engine parts are added to the rows:
- row 1: the test asserts the crash "Unexpected undone children", not the event
  (RewindingTestsHelper.java:464-467). Its engine part also includes
  `throwIfPreviouslyRequestedDepsUndone` with `BUILDING_PARENT_FOUND_UNDONE_CHILD`
  (SkyFunctionEnvironment.java:256-265) and `handleUndonePreviouslyRequestedDep`
  (AbstractParallelEvaluator.java:448-449); its engine test marks a dep `REWIND` between two runs
  of its parent and expects that crash;
- row 3: the listener also counts `IS_READY` of `shared_2B` to five
  (RewindingTestsHelper.java:1322-1327, :1371-1379), so the number of runs per node must be
  Java's, not only the event; the engine test counts runs.

**Routing, as landed in stage 0a (revision 6; replaces revision 5's routing question).** The
engine re-check's N2 (S1) showed that routing changes command output, not only thread names: at
`--jobs=1` the oracle runs four genrule actions `g1, g2, g3, g4` in 10 of 10 runs and fails at
`g2` in the variant where `g2` and `g4` fail; `blaze-f16ce89` ran them `g4, g1, g3, g2` (8 of 10)
and failed at `g4` (`scripts/skyframe/action-order-probe`). Java's order there comes from its
restarts: each `ACTION_EXECUTION` first returns null on the shared input `ARTIFACT` (the
genrule's setup script), which returns null on its `FILE`, and the parents are enqueued again on
the dep's signal (ParallelEvaluatorContext.java:120-127, in the order of the reverse deps, which
the registration loop at AbstractParallelEvaluator.java:762-771 adds). Root reversed the ruling for option 2
and fix5 landed in stage 0a's tail:
- An execution-phase key (NodeEntryVisitor.java:243-259: `ExecutionPhaseSkyKey`) asked for by a
  thread that is not a worker of the execution pool is handed to a task of the execution pool;
  the requester parks in `managed_block` until it is done (`foreign_pool`, `compute_in_pool`).
  In a batch, such keys are handed to tasks first to last, before the requester takes its own
  pool's slots last to first.
- Not done (the narrowed form): a key of the regular or CPU-heavy pool asked for from another
  pool is computed by its requester. A hand-off parks the requester, and the worker the pool
  starts in its place takes the oldest task of the requester's deque, where Java's worker, which
  does not wait, goes on with its newest (N-11). Those keys go to their pool when their function
  becomes restartable (section 4: stage 2 for loading keys, stage 3 for CPU-heavy configured
  targets, stage 6 for the rest), and the inline computation is deleted in stage 7. Revision 7's
  rule for a parked worker's deque (state 1) removes that reason from the 0b step that lands it:
  the worker in a parked requester's place continues its deque from the newest end. Widening the
  routing to the regular and CPU-heavy pools before their stages is not part of this plan.
- fix5 does not close N2 by itself: the blocking engine computes the shared input inline, so the
  order of the four actions is not Java's restart order. The action-order probe is the judge for
  each stage from 0b on (section 9); 4.5 proposes the stage that closes it.
- Each crossing parks one more thread until the dep is done; state 9 bounds it.
- The staged fix4 (stage0a/fix4) is deleted when 0b starts; it is superseded by fix5.

**Carried from the engine review of 57i:** F12, the root tasks per route
(`min(roots, parallelism())`, Java one task per root, ParallelEvaluator.java:141-147), is marked
in `evaluator.rs` and changes with the root queues in stage 7 (thread use only, no output found
that depends on it). F4 (no test saw F1) is answered by `action_concurrency_meter_test.rs` in
blaze_sky_exec.

### 4.5 Stage 5a, early execution (revision 6, root's item (c) of 2026-12-13)

**Why.** N2 stays open (S1) until the actions of a build at `--jobs=1` run in Java's order, and
that order comes from restarts of the execution functions (4.4). In revision 5 that is stage 5,
which follows stage 3 (4.2).

**The smallest restartable set.** From the oracle's profile and `dump --skyframe=deps` of the
action-order probe (`~/.cache/blaze/work/i3/0a/action-order/oracle/order.clean.*`): the functions
that restart there are `ACTION_EXECUTION`, `ARTIFACT`, `ARTIFACT_NESTED_SET`,
`TARGET_COMPLETION`, `FILE` and `BUILD_DRIVER`. The order of the actions is decided by the first
three: each `ACTION_EXECUTION(gN)` returns null on `ARTIFACT` of the shared input, the `ARTIFACT`
returns null on its `FILE`, and the signal re-enqueues the waiting parents in Java's order. So
stage 5a flips `ActionExecutionKey`, `ArtifactKey` and `ArtifactNestedSetKey` (appendix A, pool E),
and nothing else.

**What stays blocking, and why it may.**
- Below: `FILE`, `FILE_STATE`, `DIRECTORY_LISTING*` (stage 6), `CONFIGURED_TARGET` and the action
  lookup keys (stage 3), `ActionTemplateExpansionKey` and `DirectoryArtifactTraversalRequest`
  (stage 5), precomputed keys. A restartable function's request of them is state 3: registration
  after `compute` enqueues the dep on its pool, where a worker runs the blocking function.
- Above: `TARGET_COMPLETION`, `ASPECT_COMPLETION`, `TEST_COMPLETION` (stallable), `BUILD_DRIVER`.
  A blocking request of a restartable key is state 1, with its wait rule (revision 7).
- **The order, by reading (revision 7, P3 of the fifth review).** The nested set enqueues `g1..g4`
  from the execution worker; they run `g4..g1`, and each registers with `ARTIFACT(setup)`, which
  cannot run again before the one execution worker's own deque is empty. `FILE` ends on the
  regular pool; the artifact's signal enqueues `g4..g1`; they pop `g1..g4`: the oracle's order.
  `TARGET_COMPLETION` and `BUILD_DRIVER` each ask for one key on the path, so neither orders
  siblings, and both may stay blocking for this graph. The order also needs the execution worker
  to finish its own deque before the artifact runs again, which holds under state 1's rule. The
  probe on the stage's tree judges; a difference is a finding of 5a. The gate closes N2 for one
  top-level target; with several, the order across them is set by `BUILD_DRIVER` on the regular
  pool, by timing (risk 4's rule).

**What the three functions need from 0b.** The restart bookkeeping and `batchPrefetch` (2.2), the
compute state (section 5: the input state of `ACTION_EXECUTION` across restarts), `dependOnFuture`
(shared actions wait on another action's `ActionExecutionState`), `Reset` and rewinding on the
restartable path (4.1). No piece is added to 0b for 5a. What goes with the three functions: below
(N-24).

**Why stage 5 was after stage 3, and why 5a need not be.** Revision 5 (4.2) ordered 5 after 3
"because its completion keys request configured targets". In the mixed mode that is state 3 and
legal, so the order is not forced by the engine; it came from the owners' sequence and from the
size of stage 5 (shared action futures, input discovery, rewinding, the include-scanning pools,
the stallable keys). 5a takes only the three functions whose restarts decide the action order,
with what they cannot leave behind (N-24, below); the completion keys, `BUILD_DRIVER`, the test
functions, the include-scanning pools and the stallable keys stay in stage 5, which still follows
stage 3.

**What goes with the three functions (revision 7, N-24).** No blocking request is allowed inside a
restartable function (2.2; state 1's bound), so what `ACTION_EXECUTION` requests during its run
moves with it into 5a:
- `ActionExecutionState` and the shared action futures (a shared action waits for another
  action's state through `dependOnFuture`);
- input-discovery restarts (`discovery_env.rs`; every C++ compile of re2 and brotli) and the C++
  include scanning's request (`cpp_include_scanning_context_impl.rs:330`, `ActionExecutionKey`);
- rewinding on the restartable path, and the three `rewinding_test.rs` rows of 4.4;
- the place of the meter: Java's `ActionConcurrencyMeter`, taken at
  ActionExecutionFunction.java:340 and given back in the finally at :366-368 (through
  SkyframeActionExecutor.java:692-700), around `checkCacheAndExecuteIfNeeded`; a request inside
  that block that does not find its dep done is reachable from 5a on (state 1, (d)), and section
  11 deletes only the give-back;
- the `ArtifactKey` requests of blaze_sky_top's execution hooks (`execution_seam.rs`); its
  `BuildDriverKey` stays in stage 5.
Still owed before 5a starts: the risk 1 list (effects before a request) for the three functions
and for what goes with them.

**The Execution thread's part.** `blaze_sky_exec`: `action_execution_function.rs`,
`artifact_function.rs` (with `ArtifactNestedSetFunction`), `discovery_env.rs`,
`skyframe_action_executor.rs`; `blaze_sky_top/src/execution_seam.rs` (its `ArtifactKey` requests);
`blaze_rules/src/includescanning/cpp_include_scanning_context_impl.rs` (blaze_rules' owner, with
Execution 3) (appendix B rows, stage 5a): their requests converted to the restartable form (3.1's
conversion rule), the compute state of `ACTION_EXECUTION`, the shared-action wait by
`dependOnFuture`, input discovery's restarts, rewinding, the marks (`mark_restartable_stage_5a`).
I3: the engine (0b), the probe, the mixed-mode tests with the execution pool, section 9's runs.
Estimate 10-14 days (Execution 3, with I3; revision 6 said 6-9 for the three functions alone);
stage 5 keeps 3-5 (revision 6: 5-8). Read again with N-24's scope: input discovery and the shared
actions are the larger part of revision 6's stage 5, and move whole.

**Gate.** The action-order probe at `--jobs=1` equal to the oracle (10 of 10, both variants; one
top-level target, P3), the fork-order probes unchanged, section 9 in full, the three
`rewinding_test.rs` rows run (4.4).

### 4.2 Order and parallelism

- Stage 0a first, then 0b. Stage 0a may start once this revision is committed (root, 2026-12-12);
  0b starts on the re-checked commit of the header (fix5 and N1's repair in; N2's order open until
  5a's gate; revision 7, N-22). Stage 1 before stages 2 and 3. Stage 5a after 0b; it needs
  neither stage 1 nor 2 nor 3 and can run beside them (4.5).
- Stages 2 and 3 have different owners and can run in parallel. They share no file for a mode
  change (3.1); `build_configuration_key_producer.rs` and `platform_lookup_util.rs` are read in
  stage 2, their first function's stage (10.3), and stage 3 reads them again against its own
  callers without editing them for a mode.
- Stage 4 can run in parallel with 2 and 3 (marks per 3.3).
- Stage 5 waits for 3 and for 5a: by the owners' sequence and its size, not by the engine (4.5).
- Stage 6 can run in parallel with 5.
- The order is by owner, not by depth: blocking functions stay above restartable ones the longest
  (target patterns over `PACKAGE`; completion keys over `CONFIGURED_TARGET`). Section 6, state 1
  is what makes that direction safe.

### 4.3 The estimate

| Item | Days |
| --- | --- |
| Stage 0a, I3 | 10-13 |
| Stage 0b, I3 (revision 5: with interruptible invalidation, 4.4; revision 6: invalidation 3-5, N-16; revision 8: the pool's change of state 1 with its tests, 3-4; revision 9: N-28 to N-33, 2-4) | 23-35 |
| Stage 0, executor wiring in other owners' crates | 2-3 |
| Stage 1 (eight files, about 200 `Rc`/`RefCell` uses, types of blaze_analysis and blaze_packages the producers borrow) | 6-9 |
| Stage 2 | 6-9 |
| Stage 3 | 7-10 |
| Stage 4 (the worker environment is a design, section 5.6) | 8-12 |
| Stage 5a (4.5; revision 7 with N-24's scope) | 10-14 |
| Stage 5 (without 5a's functions and what goes with them) | 3-5 |
| Stage 6 (24 functions, the file functions, the only partial-reevaluation user) | 5-7 |
| Stage 7 (PORTING.md text by root; lib.rs; 22 skip comments; about 75 lines of blocking-model wording) | 4-5 |
| Owners' answers to findings and re-checks, eight stages | 8-12 |
| Defects found by test modes (a) and (b) and in the 17 files of 10.3 | 5-8 |
| **Owners, in all** | **97-142** |
| Reviewers (one pass and, by this project's record, one re-check per stage) | 10-16 |

Revision 9: the held slot's identity and the ticket (N-28, N-30) add to the pool's part, the
inline parent's resume and today's wait by a resume (N-29, N-31) to the engine's, with their
tests: 2-4 days, so 0b is 23-35 and the total 97-142.
Revision 8 (P3 of the sixth review): 0b read again with the pool's change of state 1. Revision 7
counted the flag, the parked deques, the take order and the hand-on inside the matrix's work; with
the resume task, the lent slot, the forced park and their pool tests (state 1's list, nine cases)
the pool's part is 3-4 days of its own, so 0b is 21-31 and the total 95-138. The interruptible
invalidation (4.4, 3-5) is staged as one step and does not change.
Revision 7: 5a and stage 5 as in 4.5 (N-24). Revision 6's total was summed wrong at the top: its
rows gave 90-132, not 90-129.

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
  (`some_parked_condition_met`, at `f16ce89e` evaluator.rs:2460 on) is kept for blocking nodes
  only.
- **A blocking batch over restartable keys** (`eval_batch`; revision 7). A batch with at least one
  restartable key: every key of the requester's pool is pushed in batch order, restartable keys as
  node tasks and blocking keys as the `CountedTask`s of today's batch slots; keys of another pool
  are submitted, or handed off first to last as today (state 9); the requester parks once, with
  one waiter on each key, counted down by its outcome (`Batch`, `BatchGuard`). A batch of blocking
  keys only is taken as today: the requester takes its own pool's slots last to first from the
  `Batch` (keys of its own batch, below its node). No helper thread per restartable key.
- **The wait rule (revision 7, N-21; replaces revision 6's).** The requester enqueues and parks at
  once; its thread runs no task while its frame waits. Revision 6 let the requester run its own
  deque down to its depth at the request. That deque also receives the restartable parents a
  signal makes ready (2.2), so the requester ran nodes not below its own node, and a blocking task
  among them that asked for a key on the requester's own stack got `DoneKind::InCycle` from the
  wait graph (`wait_for`, evaluator.rs:4929-4956 at `f16ce89e`) where Java has no cycle (the fifth
  review's example, N-21). The rule:
  1. **Enqueue in Java's order.** From a worker of the key's pool, the requester pushes the
     node's task on its own deque (`c1..cn` for a batch, the order of
     AbstractParallelEvaluator.java:762-771). From a thread outside the pool it submits: first in,
     first out, Java's order for an external submission. An execution-phase key asked for from
     another pool's thread is a hand-off (state 9) until 5a.
  2. **Park with the deque continued.** The requester parks in `managed_block`, forced (revision 8,
     N-27, below), with a new flag, `continue_deque`: the pool records the worker's deque as parked (a stack per pool, the latest
     park on top) until the block ends, and after it until the deque is empty (revision 9, N-32).
  3. **Take order.** A parked deque without a continuer is taken from its newest end by the next
     worker whose own deque is empty, which becomes its continuer until the block ends and treats
     it as the bottom of its own deque: its next task
     (`take`, `fork_join_pool.rs:733-756`) is its own deque's newest, else the newest of the
     parked deques it continues (the latest park first), else the oldest submission, else the
     oldest task of another deque. Other workers steal a parked deque's oldest task, as from any
     deque. So the worker that takes the slot the requester gave back (started or woken by
     `begin_block`, :494-507) goes on with the parked deque from its newest end, as Java's worker,
     which does not wait, would, and thieves take what Java's thieves take. A continuer that
     parks in turn passes the deques it continues, below its own, to its own continuer. A
     continuer that dies cancels its own deque only (`worker_exit`, :772-776); the parked deques
     it continued keep their tasks, lose their continuer, and get a new one by this step
     (revision 8, P3). Without the flag (every other user of the pool) the take order stays the
     JDK's.
  4. **The return (revision 8, N-25; replaces revision 7's).** The commit that ends a parked
     frame's wait enqueues the frame's resume where Java enqueues the parent, and the worker that
     takes it lends the frame its slot. Revision 7 let the woken frame take a slot in `end_block`
     (:511-535), which gives it precedence only once it has raised `returning` itself (:513); the
     commit only notifies it (`wait_for_outcome_noting`), so the committing worker took its next
     task first, by timing (the sixth review: in case (b), `c, s2, B, s1` for Java's
     `c, B, s2, s1`).
     - *Where it is enqueued.* The child's commit signals its reverse deps in their order
       (`signal_parents_and_enqueue_if_ready`, evaluator.rs:5062-5085, called at :3933, :4633,
       :4667, :4818; the port of ParallelEvaluatorContext.java:120-127). The parked requester is
       one of them: its request added it (`eval_dep`, evaluator.rs:2805-2811), at the point of the
       run where Java's parent is added by its registration after `compute` returns null, since
       the frame parks where Java returns. When `signal_dep` reports that the frame's node has
       every dep of its wait, the committing thread pushes the frame's resume task at that point
       of the loop (revision 9, P3: the loop ignores `signal_dep`'s result today, :5077; the
       count that decides a batch's last child is the node entry's count of signalled deps, which
       `signal_dep` returns, Java's readiness test at ParallelEvaluatorContext.java:125-126, and not
       the `Batch`'s countdown, which stays for the blocking batch slots), as Java's `enqueueEvaluation` pushes the
       parent: on its own deque if it is a worker of the frame's pool, else as a submission to
       that pool, first in, first out. The second is Java's outside submission
       (ForkJoinQuiescingExecutor.java:84-86) for a commit on another pool's thread (reachable
       between stages 2 and 3: a blocking configured target on the CPU-heavy pool over a
       restartable `PACKAGE`) or on the evaluating thread; Java runs two pools at once too, so no
       fixed order is lost there. Restartable parents of the same commit are pushed in the same
       loop, so the resume and the parents keep the order of the reverse deps, Java's.
     - *Taking it.* The resume task is an ordinary task of its deque: the worker that pops it (at
       one thread the committing worker, which pops its own newest) or a thief that steals it
       runs it. Running it, under the pool's lock: the taker lends its slot to the frame (a new
       count, `lent_slots`, keeps the taker among the blocked threads, so neither the worker limit
       nor the running count changes), wakes the frame, and waits. The frame takes the lent slot
       without waiting for a free one. The taker's wait ignores the interrupt flag, as
       `end_block`'s does (revision 9, P3): an interrupt is the frame's to see at its next
       request. The outcome is published after the signal loop (:5059-5060), so a frame resumed
       by a thief before the publish waits for it on the child's node (the committing thread is
       running and publishes next), holding the lent slot, which no other task needs meanwhile. No task can start between the commit and the frame's
       continuation on that slot: the only worker that could take one is the taker, and it waits
       for the frame. While the frame runs, its thread pushes onto the taker's deque: it is the
       continuation of the task the taker took, as Java's parent runs on the worker that popped
       it and pushes onto that worker's deque.
     - *Giving it back.* When the frame's task ends, or the frame parks again, the slot goes back
       to the taker under the pool's lock, and the taker goes on with its own deque, newest first:
       the tasks the frame pushed are on top. A frame that parks again needs no parked-deque
       record for them, since their deque is the taker's and the taker continues it (its next
       resume is pushed by the next commit as above). The frame's thread, once its task has
       ended, holds no slot, and its own deque, parked since its first park, is the bottom of its
       continuer's: that parked deque's record stays on the pool's stack, with its continuer if it
       has one, until it is empty, and step 3 gives it a continuer if it has none. Then (revision
       9, N-32): if the limit has come down so far that the thread is beyond it, which is the case
       at parallelism 1 (the worker started for the park is still there), it ends at its next look
       for a task (`work_loop`, :624-628), with no deque of its own to hand on; otherwise (at more
       than one thread, when an idle worker became the continuer instead of a new one) it takes a
       new, empty deque as its own and goes on as a worker by step 3. No task is lost either way:
       its former deque's tasks stay on the stack of parked deques, and only a worker that dies
       cancels a deque, its own (:772-776). No fixed order is at stake there (more than one
       thread).
     - *One wait, one end (revision 9, N-30).* Each park has one ticket (`ResumeTicket`), and
       each resume task is bound to one ticket. The first end of the wait wins, under the pool's
       lock: a resume task that runs after the wait ended another way does nothing (its taker
       lends no slot and goes on with its own deque), and an end of another kind that comes after
       the slot was lent does not wake the frame again (the frame is running and sees the abort
       or the interrupt at its next request, as a running frame does today). A commit after
       evaluations are prevented pushes no resume, as Java's `enqueueEvaluation` drops an
       enqueue then (NodeEntryVisitor.java:232-238); the frame returns by `end_block` at the
       abort. A frame that unwinds (a panic) on a lent slot gives the slot back to its taker on
       the unwind path, before the task's end lowers `running` (`work_loop` :694-703 and
       `run_worker` :599-607 lower it today); the taker then goes on, and the panic takes its
       course as on a worker's own slot.
     - *Other ends of the wait.* An abort, an interrupt, a bubbled error and the quiescence
       release (state 4) end the wait without a commit that signals the frame: the frame returns
       as today, waiting for a free slot in `end_block`. After an abort or an interrupt Java runs
       no parent again (state 5; NodeEntryVisitor.java:232-238); at the cycle release Java has no
       parked parent, and the queues are empty. In error bubbling Java does run parents again,
       one at a time, on the evaluating thread after the pool has stopped (ParallelEvaluator.java:
       290, :425; revision 9, P3: revision 8's reason was inexact), so there is no pool order
       there either: Blaze's bubbling (state 5) runs on the evaluating thread too, and a frame
       woken by it returns by `end_block` into a pool that takes no new task. So no one-thread
       order of Java is at stake. A resume task dropped unrun (the pool cancels a dying worker's own deque,
       :772-776) ends the wait the same way: its drop wakes the frame for `end_block`.
     - *Hand-on.* A worker beyond the limit after such a return ends at its next look for a task.
       Today it hands the tasks left on its deque to the submissions, which turns their order
       (`worker_exit`, :777-784). With the flag they go on top of the latest parked deque that
       worker continues, oldest first, so that the newest stays newest; if it continues none,
       they go to the submissions as today (:780-783). That fallback turns their order only at
       more than one thread: at one thread the worker that ends is the one started for the park,
       and it continues the parked deque. The deques it continued lose their continuer, and step
       3 gives them a new one.
  - **A frame on a held slot (revision 9, N-28).** Past the inline depth (`max_inline_depth`,
    32 by default, evaluator.rs:512; no product override) a claimed blocking dep is computed on a
    fresh thread (`compute_claimed_dep`, :2998; `compute_on_fresh_thread`, :2927) that holds the
    worker's slot (`WorkerSlot::hold`, fork_join_pool.rs:387-398) while the worker under it waits
    in a join, not a block (evaluator.rs:2960-2966). Today that thread is "not a worker of any
    pool", and its submissions come from outside (:381-385), because `execute` pushes on a deque
    only for `CURRENT_WORKER` (:850-858), which `run_worker` alone sets (:593). With the wait rule
    that is wrong at one thread: its restartable child would go behind every earlier submission
    (the next root first, with one submission per root), its park would record no deque, and its
    return would have no `work_loop` to end in. The rule: **the thread on a held slot stands for
    the worker whose slot it holds**, for its whole life. It is the continuation of that worker's
    stack (:381-385), as Java's chain is one worker running one task after another on its own
    deque (the parent returns null and its child is forked onto that worker's deque,
    ForkJoinQuiescingExecutor.java:81-83). So `hold` gives the thread the worker's identity
    (pool and deque) as well as its slot: its pushes go on that worker's deque, or on its taker's
    while it runs on a lent slot; its park records that worker's deque as parked (step 2), which
    the worker started for it continues; a resume task for it lends the slot to the task's stack
    (the lent slot belongs to the task, not to one thread of it), and the slot goes back to the
    taker when the task ends on the worker under the fresh thread, or when any thread of that
    task's stack parks again. The thread owns no deque of its own and counts against nothing new:
    it is not a second worker, so the pool's counts do not change. The worker under it, joined,
    takes no task (it holds no slot). Root asked whether the other form fits: frames past depth 32
    stop being a fresh thread once restartable children park. It does not: a restartable child
    already parks instead of being computed inline, so every frame past 32 is a blocking dep
    computed inline, which needs the stack. **What the depth limit is for after 0b:** the Rust
    stack bound for the inline computation of blocking deps, the only inline computation left;
    it goes in stage 7 with that computation (section 11, `max_inline_depth`). How deep the
    inline depth gets on the corpus today (peak, and frames past 32) is measured with N-33's
    thread peak (section 9), on brotli and re2 (the corpus) and on workerd where section 9 already
    times it.
  - **An inline parent's continuation is a resume too (revision 9, N-29).** A blocking `A`
    computes blocking `B` inline; `B` parks on `c`; while it waits, a restartable `R'` registers
    with `B`. `B`'s commit, on the resumed stack, pushes `R'`, and today `B` would return into
    `A`, which runs on: `B, A, R'`. Java pushes `A` (registered with `B` first), then `R'`, and
    pops `R'` first: `B, R', A`, at one thread and not by timing. The rule: when a node computed
    inline commits and its signal loop has pushed a task at a place after its inline parent's
    (a restartable parent registered after the inline parent), the stack does not return into
    the parent at once: the commit pushes a resume task at the inline parent's place in the loop
    (the parent is one of the reverse deps, added by its request, `eval_dep` :2809-2811), and the
    stack parks, forced and with the flag, as a state-1 park on its own ticket, and goes on when
    that resume is taken. When nothing was pushed after the inline parent's place, the parent is
    the newest and Java would run it next, so the stack returns at once, as today. Only a
    restartable parent is pushed by a commit, so this arises only in the mixed mode. With it,
    N-26 is closed for inline parents as well (section 9's line covers them).
  - **Today's wait for a key another thread owns (revision 9, N-31).** Its requester is a
    reverse dep of the key too (`eval_dep` :2809-2811), and in the mixed mode the owner can be a
    parked frame (a blocking `Z`, run by the continuer, asks for `B` while `B` waits for `c`).
    Java pushes `Z` at `B`'s commit. So that wait (`wait_for`, evaluator.rs:5155-5217) returns by
    a resume task too, pushed at `Z`'s place in the owner's commit, and its park takes the flag
    and is forced from the step that lands the return. I1 (:5196-5201) does not hold when the
    owner is a parked frame; today a worker comes there only through `forced_blocks > 0`
    (fork_join_pool.rs:487) when some other park is forced, which is not a rule. Its other ends
    (an "in cycle" answer, the stuck rule, an abort) return by `end_block`. Section 9's order
    probes are rerun by that step, and a case equal to the oracle before stays equal.
  - **Why no task runs on a blocked frame's stack.** A thread's stack holds one task and the
    inline computations of blocking deps below that task's node (today's `DEPTH` bound). With the
    rule, a parked frame's thread runs nothing until its wait ends. So the wait graph's premise (a
    thread computes only keys below its own frames) holds, and a request of a key owned by a
    parked frame is a wait, not a cycle. In the review's example, `b`'s thread parks after
    pushing `c`; `z` runs on another thread, asks for `b`, and waits for `b`'s thread, which waits
    for `c`, which has no owner between runs: no cycle closes, and `z` continues when `b` commits
    (Java: `z` returns null and runs again on `b`'s signal; the values are the same).
  - **Java's order at one thread.** The requester's node came off its deque newest first; its
    children `c1..cn` are pushed on top; the worker in its place runs `cn`, `cn`'s subtree (pushed
    on that worker's own deque) and `cn`'s re-enqueues first, then `cn-1`, ..., `c1`, then the
    tasks under the batch newest first: the order of Java's one worker, which returned null from
    the parent instead of parking. The requester resumes where Java runs the parent again: the last
    child's commit pushes the resume task where Java's signal pushes the parent (step 4), and the
    worker that takes it runs nothing until the frame's task ends or parks again.
  - **Revision 7's residual is closed (revision 8, N-26).** Revision 7 resumed a woken frame
    before the restartable parents the same commit made ready, where Java enqueues all of them in
    the order of the reverse deps (ParallelEvaluatorContext.java:120-127). With step 4 the resume
    task is pushed in that loop at the frame's place among the reverse deps, so at one thread the
    parents registered after the frame's node run before it, as in Java. The sixth review found
    the residual visible from stage 2 on (the order of two parents' events, and which error ends
    a build without `-k`, at `--loading_phase_threads=1` and `--jobs=1`); with it closed, the
    matrix test of that graph runs (not ignored) with Java's order. Section 9: from stage 2 on, a
    one-thread order difference traced to the return (a resume task out of the place Java gives
    the parent) is a finding of that stage; no expected output is adjusted to it.
  - **(b) The order of the tasks under the batch.** Java: the parent returns null after it has
    enqueued its children (AbstractParallelEvaluator.java:762-771, nothing after the loop,
    :779-780); its worker then pops its own queue newest first (ForkJoinQuiescingExecutor.java:
    80-87 forks onto it; `asyncMode` false, NamedForkJoinPool.java:34-40), so after `c1` it pops
    the tasks pushed before the batch, newest first, and a thief takes the oldest. Revision 7: the
    continuer takes the parked deque from its newest end (step 3), so after `c1` it takes the same
    tasks in the same order, and another worker takes the oldest, as Java's thief. Revision 6's
    replacement took the oldest first.
  - **(c) The mark under stealing.** Revision 7 has no mark. Nothing stops at a depth; the
    continuer takes the parked deque until it is empty or the block ends, and a theft from the
    other end takes a task that Java's thief could take too. The failure revision 6 had (the loop
    stops one task early when a thief shortened the deque) cannot occur.
  - **(d) The CPU semaphore and the meter's permit while the requester waits.** Java holds
    neither across a dep that is not done: `ConfiguredTargetFunction` releases the CPU semaphore
    in `compute`'s finally (ConfiguredTargetFunction.java:408-410, `maybeReleaseSemaphore`), so
    when it returns null; `ActionExecutionFunction` takes the meter's permit at
    ActionExecutionFunction.java:340 and gives it back in the finally at :366-368, so a request in
    the metered block that returns null gives the permit back on the way out. In Blaze the request
    parks where Java returns, and the give-back happens before the park:
    - the CPU semaphore: the pre-fetch informee (`set_fetch_informees`, environment.rs:746, the
      port of StateInformingSkyFunctionEnvironment.java:42) runs when a request is about to wait
      (a request that finds its deps done runs neither informee, environment.rs:732-735) and releases
      it; the post-fetch informee takes it again after the wait;
    - the meter's permit: N1's repair (in the tree since 13:57:48;
      `blaze_sky_exec/src/action_execution_permit.rs`, `give_back` and `take_again` installed by
      `install_fetch_informees`, :70-79, at action_execution_function.rs:556-557) gives it back
      through the same hook when a request inside the metered block is about to wait, and takes
      it again after; a shared action's wait gives it back directly. The engine reviewer
      re-checks that repair;
    - state 8's park (revision 8, P3): a deferring lookup runs no informee today (its `defer`
      branch registers and returns, environment.rs:934-957; only the blocking branch runs them,
      :959-961 and :976-978). State 8 makes the restartable deps of a deferring call a state-1
      request that parks, so that park runs the pre-fetch informee before it parks and the
      post-fetch informee after, as the blocking branch does.
    Revision 7's requester runs nothing between the request and its park, so nothing runs under
    either while it waits. Revision 6's helping loop ran other nodes' functions in that window,
    which is what (d) found.
  - **The pool's change.** `managed_block` gains the flag, the pool the stack of parked deques,
    `take` its second step, `worker_exit` the hand-on of step 4 (with its fallback to the
    submissions, and a parked deque left uncancelled when its continuer dies), and (revision 8)
    the resume task: a task kind that lends the taker's slot to a parked frame under the pool's
    lock and takes it back when the frame's task ends or parks (`lent_slots`), with the frame's
    pushes going to the taker's deque meanwhile, and a drop that wakes the frame for `end_block`;
    and (revision 9) the worker's identity given with a held slot (N-28), the ticket of each park
    (N-30), the lent slot given back on the unwind path (N-30), a frame's thread that is not
    beyond the limit taking a new deque (N-32), and a failed thread start that leaves the counts
    as they were (N-33); in `blaze_util/src/concurrent/fork_join_pool.rs`. Root's grant for that file is for stage 0a;
    root extends it to 0b for this change. PORT note: no Java counterpart (the blocking engine
    parks where Java returns); deleted in stage 7 with the blocking path (section 11). Every park
    of the engine takes the flag from the step that lands it (state 1's, state 8's, state 9's
    hand-off and today's waits for a key another thread owns); that step reruns section 9's order
    probes, and a case equal to the oracle before stays equal.
- **Tests (written before the code, 0b's matrix).** The two probe graphs of the fork-order
  probes at one thread (`fork-order-default`: a blocking parent over `p5 ... p1`;
  `fork-order-analysis`), and the action-order graph (four children over a shared input), in
  every mix of modes (parent blocking or restartable, children blocking or restartable, one key at
  a time or one batch), each with Java's order as the expected order. Revision 7 adds:
  - the fifth review's example (`P → [R', y]`; `R'` restartable asks for `s`, then `z`; `z`
    blocking `→ b`; `y` restartable `→ b`; `b` blocking `→ c` restartable `→ s` restartable) at
    two threads, the schedule forced by latches in the test functions (the second worker takes
    `R'` and registers with `s` before `s` ends): expected Java's values for every node and no
    cycle error;
  - in the example, a direct assertion (revision 8, P3): while `b` waits, no node outside `b`'s
    subtree runs on `b`'s thread (the test functions record their thread);
  - case (b): a restartable parent pushes `s1, s2, B`; `B` (blocking) asks for a restartable
    `c`; at one thread the order is `c`, `B`'s continuation, `s2`, `s1` (Java's `c, B, s2, s1`;
    revision 6's replacement steal gave `s1` first, revision 7's return gave `B` after `s2` by
    timing). The test records `B`'s continuation (its request returning) against the next task;
  - the residual's graph (revision 7's, closed by step 4): one commit wakes a parked blocking
    frame and makes ready restartable parents registered before and after the frame's request;
    at one thread Java's order, not ignored;
  - pool tests in `fork_join_pool.rs`: a worker forks `t1..t3` and blocks with the flag, and at
    parallelism 1 the worker in its place runs `t3, t2, t1`; without the flag, the JDK's order
    (the oldest stolen); at two threads, the continuer takes the newest and the other worker the
    oldest; nested parks, the latest parked deque first. Revision 8 adds, each at parallelism 1 unless
    named: the return, with a resume task pushed by a worker that has another task queued under
    it: the frame's continuation runs before that task, with the woken frame held by a test hook
    before it takes the lent slot (no task starts meanwhile); the frame's pushes land on the
    taker's deque; a resume task stolen by a thief (two threads); a resume task dropped unrun
    (the frame returns by `end_block`); a continuer that parks, with both orders of return (its
    own frame first, the first frame first); a continuer that dies (the parked deque keeps its
    tasks and gets a new continuer); a worker that ends after a return of the other kind puts its
    tasks on top of the latest parked deque it continues, in their order, else on the
    submissions; the cap (N-27, below). Revision 9 adds, written before the code:
  - N-28, at one thread with `max_inline_depth` small (2): case (b) with `B` on a fresh thread,
    and two roots, the second submitted before the child would be: Java's order, the child
    before the second root;
  - N-29, the reviewer's graph: `P` asks for `[u1, u2, A, R']`; `R'` asks for `u2`, then `B`;
    `A` (blocking) computes `B` inline; `B` asks for restartable `c`; `c` asks for `u1`. At one
    thread Java's `B, R', A`;
  - N-30: a stale resume (at one thread, `c`'s commit pushes the resume, a parent above it
    fails without `-k`; the frame returns by `end_block` and the resume does nothing); a commit
    after the abort pushes none; a frame that panics on a lent slot (the taker goes on, the
    counts are back);
  - N-31: a blocking `Z` run by the continuer asks for `B` while `B` waits for `c`, with a task
    under it: `Z`'s continuation before that task;
  - N-32: at two threads, an idle worker becomes the continuer; after the return the frame's
    thread takes a new deque and goes on; every task runs once;
  - N-33: a thread start that fails (the test's thread factory refuses one): the counts are as
    before and the evaluation ends as section 9 states.
- **Roots (N-19; revision 7).** Java enqueues every root from the evaluating thread
  (ParallelEvaluator.java:139-147). In 0b a restartable root is enqueued, not requested: the
  evaluating thread, which is not a worker of any pool, submits a node task for each restartable
  root in root order (first in, first out, as Java's external submissions), and the root tasks of
  today take only the blocking roots. Nothing parks for a restartable root, so its order does not
  rest on the wait rule; the evaluation ends at quiescence (state 4, "roots not yet started").
  One order for all roots (revision 8, P3): in an evaluation with blocking and restartable roots,
  the evaluating thread submits one task per root in root order, a node task for a restartable
  root and, for a blocking root, a root task that takes that root only, so that all roots are
  taken first in, first out in Java's one order (ParallelEvaluator.java:139-147). Today's root
  tasks that take several roots stay for an evaluation whose roots are all blocking.
  Test: more restartable roots than threads, every root evaluated; at one thread the order Java's,
  including a root that waits for a future while the next root starts; and roots that alternate
  blocking and restartable, at one thread in root order.
- **Resources given back at a wait (N-12 item 4).** The parks this state adds (and state 8's and
  state 9's) give back what the blocking engine gives back at a wait today: the CPU semaphore
  through its informee hook (`set_fetch_informees`, environment.rs:746), and, with the repair of
  the engine re-check's N1 (in the tree since 13:57:48), the `ActionConcurrencyMeter` permit inside
  the metered block. An engine test checks both fire at each kind of park, naming each: state 1's
  park of a single request and of a batch, state 8's park at a deferring lookup (which runs no
  informee today, environment.rs:934-957; (d) above), state 9's hand-off, and today's wait for a
  key another thread owns. The meter's give-back is reachable only from a
  function of stage 5a or 5 (every key requested inside the metered block is one of theirs, by
  section 4's rows); it is deleted with the blocking path in stage 7 (section 11). Under the wait
  rule (revision 7) the requester parks at once, so nothing runs under either between the request
  and the give-back (N-21 (d)).
- **Bound:** pool workers never block in a restartable function (with the restartable dirty-node
  life cycle of stage 0). A pool worker that runs a blocking function and blocks gives its slot
  back and a replacement worker starts (`managed_block`, `fork_join_pool.rs:427`), so the thread
  count stays bounded by blocked frames plus pool sizes.
- **The park is forced (revision 8, N-27).** Today's wait for a key another thread owns is an
  unforced block (`managed_block(false, ..)`, evaluator.rs:5202) because of invariant I1
  (evaluator.rs:5196-5201): the node waited for runs on a live thread, so the wait ends without a
  new one. State 1's wait is for a queued task, which needs a thread with a slot: under the cap
  (the budget's `try_reserve` in `add_worker`, fork_join_pool.rs:539-547; `max_threads` 512,
  evaluator.rs:511) an unforced park in a pool whose slots are all parked starts no worker, and
  the child would run only after the stuck rule (evaluator.rs:2502-2518). So state 1's park and
  state 8's are forced blocks (`managed_block(true, ..)` with the flag): the continuer starts
  whatever the cap (`force_reserve`), as a stalled key's wait for the go-ahead does today (evaluator.rs:2714).
  The thread count is then at most the pool sizes plus the parked frames, whose number is that of
  blocking nodes waiting on restartable ones (from stage 2 to stage 7; 0b's product has none). A
  resume needs no new thread but a taker (step 4 lends its slot), and a taker exists at the cap
  because the frame's block still counts in `forced_blocks` (fork_join_pool.rs:487; revision 9,
  P4). State 9's hand-off park stays as today (its task
  runs on the other pool, which this park does not occupy). Test: the budget's cap at the pool's
  size, a chain of blocking nodes, each over a restartable dep, deeper than the cap: it completes
  with Java's values, and the peak of live workers is the pool size plus the chain's parked
  frames.
- **The bound is not a constant (revision 9, N-33).** Parked frames are limited by no constant:
  every blocking node in flight over an undone restartable node holds a thread, plus one per 32
  inline frames (N-28), each with its stack reservation (256 MiB, evaluator.rs:510, address space
  only until touched), and the forced park passes today's cap of 512. With many roots or siblings
  over one slow restartable node (a package, a repository fetch), each worker that takes one parks
  and is replaced. Java's thread count is the pool sizes. No rule avoids it while a blocking frame
  holds a thread, and the park must be forced (above); the blocking frames go function by
  function as their stages make them restartable, and all in stage 7. So it is measured, not
  bounded: section 9 records the peak thread count (`peak_threads`, evaluator.rs:980) and the
  inline depth (peak, frames past 32) for each corpus project at the gate of each stage from 2
  on. A thread that cannot start: today `add_worker` panics with the pool's lock held
  (:562-572), after raising `live`. Revision 9: the counts are restored before the failure
  leaves the lock, and the failure is a crash, as Java's `Thread.start` failure is an
  `OutOfMemoryError` ("unable to create native thread"), which is how `compute_on_fresh_thread`
  already treats it (evaluator.rs:2968-2978, `note_crash`); the step that lands it cites the Java
  crash path it follows.

**State 2. A restartable function requests a dep that a blocking thread owns.**
- The request reads missing (2.2). After `compute`, registration answers `ALREADY_EVALUATING`; the
  owner's commit signals the node, which is then enqueued. Java's ordinary path.

**State 3. A restartable function requests a dep of a blocking function that needs scheduling.**
- Registration enqueues the dep; a pool worker runs the blocking function, which may block. This
  is state 1 from the worker's side.

**State 4. Quiescence and cycles through both kinds of node (F3).**
- **The activity account is always kept** (from 0b; at `f16ce89e` it is not, 4.4, N-14). Under one
  lock: running threads; queued tasks per pool; outstanding external futures
  (NodeEntryVisitor.java:170); roots not yet started; parked threads by token with what each waits
  for. A runnable a function hands to the evaluation's executor (`getParallelEvaluationExecutor`,
  4.4) is the visitor's task and is not counted by the account; harmless while the function waits
  for it, as both tests and `GlobsFunction` do (N-18).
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
- A hand-off (state 9) whose queued task is dropped: the requester's wait ends with `Dropped` and
  it computes the key itself, meeting the abort there.
- Tests: an abort in each mode with work in the other; an abort with a hand-off queued and one
  running; an interrupt with a restartable node queued, running and between runs, then the next
  evaluation, its deletion of in-flight nodes clean and the graph consistent (N-16).

**State 6. Compute states that live across restarts.** Removed as in 5.1 and 5.2.

**State 7. Deferring callers inside a restartable function.** Section 3.1: `lookup_deferring` is
the plain request there, and the loops run once.

**State 8. A blocking function defers onto a restartable dep** (N-1 of the third review).
- **Where it happens.** Between stages 2 and 3, which run in parallel (4.2), the blocking
  deferring callers of 3.2 (`CONFIGURED_TARGET`, `ASPECT`, `CqueryTransitionResolverKey`,
  `TOP_LEVEL_ASPECTS`, through `transition_applier` and the producers) defer
  `BuildConfigurationKeyValueKey` and `PACKAGE`, which stage 2 made restartable. Today
  `register_deferred_deps` answers `NeedsScheduling` with a thread claim (`evaluator.rs:4737-4747`
  at `084c8c44`; at `f16ce89e` in `register_deferred_deps`, :5066 on)
  and `eval_registered_deps` computes the claim inline; for a restartable dep that contradicts
  state 1 (no owning thread between runs), and the take-back has no case for a restartable dep that
  is queued or between runs. Java has no counterpart: it registers only after `compute`
  (AbstractParallelEvaluator.java:696, :741-770).
- **The rule.** A deferring lookup (`lookup_deferring`) of a restartable dep by a blocking
  function does not register the dep at the request and does not defer it: it is the blocking
  request of state 1. The dep is enqueued on its pool if it needs scheduling, and the call parks
  until it has an outcome; the restartable deps of one call are one batch, enqueued and waited
  for by state 1's rule (the requester parks once; P4: revision 6 still named `BatchCompletion`,
  gone in stage 0a). The blocking deps of the same call are deferred as today. So the
  caller's loop (3.1) sees the restartable deps' values (or their errors) at once and only the
  blocking deps as deferred.
- **Why no take-back case is needed.** The blocking function's request registers it with the
  restartable dep as any blocking request does (`eval_dep`), and returns once the dep has an
  outcome, or at an abort (state 5), or at the cycle release (state 4, step 2). On an outcome:
  when the function later throws, returns a `Reset`, or meets a child error, every such dep is
  committed (it signalled the node) or ended undone (it never will): the take-back's existing
  "committed or ended" case.
- **The two other wakes (revision 6, N-15).** At an abort or at the cycle release the request
  returns with the dep queued, running or between runs and the reverse dep already registered at
  the request. Java has no such edge if the function then throws (it registers after `compute`;
  SkyFunctionEnvironment.java:854-870). The rule: on those two wakes the edge is removed with the
  undone newly requested deps (Java's `removeUndoneNewlyRequestedDeps` path, which the take-back
  ports), before the function's outcome is committed; a dep that is queued keeps its task, which
  finds no parent to signal. 0b's matrix gets both cases (abort, cycle release) with the dep
  queued, running and between runs.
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

**State 9. A blocking requester parked for a hand-off** (revision 6, N-12 item 3). The form that
landed in stage 0a (fix5, 4.4): only an execution-phase key asked for by a thread that is not an
execution-pool worker is handed off; one key at a time, or the execution-phase keys of a batch
first to last.
- **Blocking keys only (revision 7, P3).** State 9 is for a blocking execution-phase key. From 5a
  on, `ActionExecutionKey`, `ArtifactKey` and `ArtifactNestedSetKey` are restartable, and a
  blocking request of one of them goes by state 1 (submitted to the execution pool, the requester
  parked); the hand-off stays for the execution-phase keys still blocking until stage 5. With
  revision 7's flag, the requester's own deque is continued from its newest end while it waits
  (state 1, step 3).
- **The claim.** The requester claims the key as for an inline computation and hands the claim to
  the queued task (`compute_in_pool`). While the task is queued, the node's owner is still the
  requester, and the wait graph records that the requester waits for the key; another thread's
  request of the key waits for that owner, as for an inline computation, so state 1's "no owner"
  end does not arise. The task makes itself the owner when it starts (`compute_claimed`).
- **The account.** The queued task is a counted task of the execution pool (`count_task` before
  `submit_counted`), counted from its push (the counting order of state 4).
- **An abort.** A task dropped unrun reports `Dropped`, and the requester computes the key itself,
  where it meets the abort as an inline computation does (state 5).
- **The take-back.** It takes back only unstarted claims (`take_unstarted_claim`). The deferred
  paths take the claim before they compute (`complete_deferred`, `eval_registered_deps`), so a
  hand-off never holds an unstarted claim; and the requester, parked until the task ends, does not
  run its function's take-back meanwhile. 0b's form keeps both properties.
- **Bound.** One more parked thread per crossing (the requester), its pool slot given back by
  `managed_block`; the bound of state 1 holds with that term: live threads at most the parked
  frames plus the sum of the pool sizes, plus each pool's first worker and the fresh threads of
  deep keys.
- **Tests (landed with fix5).** In `executor_wiring_test.rs`: execution-phase keys run at most the
  execution pool's parallelism at once; below a regular key, one key and a batch run in the
  execution pool's order at one thread; asked for together, first to last; asking for regular
  keys, the order kept.

## 7. Backing out a stage (F7, P2-6)

| Stage | Back-out | What keeps both paths tested |
| --- | --- | --- |
| 0 | Revert of stage 0's commits. | the engine tests in both modes |
| 1 | Revert. Types only. | the touched crates' tests |
| 2, 3, 6 | Remove the stage's `mark_restartable_stage_<n>` call. Converted code is legal in blocking mode: deferring callers by 3.1 (`PACKAGE` included: its `lookup_deferring` and loop are unchanged, so blocking mode runs them as B does today), plain functions by the conversion rule. Blocking-only mechanisms a stage replaces (the CPU semaphore's informee hook in stage 3) are deleted only in stage 7. | each stage's crate tests in both forced modes (`EvaluatorBuilder::force_mode`, a test switch, until stage 7) |
| 4 | Revert of stage 4's commit series (the worker environment has no blocking meaning). | the repository and bzlmod tests before and after |
| 5a | Remove `mark_restartable_stage_5a`'s call (revision 7, N-24). The three functions' converted requests are legal in blocking mode by 3.1's conversion rule; the blocking forms of the shared-action wait, input discovery's restarts and rewinding stay beside the restartable ones until stage 7, so the blocking engine takes them again. | blaze_sky_exec's tests, the rewinding tests and the include-scanning targets in both forced modes; the action-order probe |
| 5 | Revert of stage 5's commit series. | the execution tests before and after |
| 7 | Revert. | the full suites |

## 8. Test modes that find a function that is not restart-safe (F5)

Two engine options on `EvaluatorBuilder` (and an environment variable for root's suite runs).
Each produces a schedule Java can produce.

- **(a) `first_request_missing`.** In a restartable function, the first request by node P of a
  dep D that was not done when the evaluation started reads as missing, even if D is done by then
  (the schedule in which D finishes just after P read the graph). After P returns `None`, the
  registration of 2.2 finds D done, signals P at once, and P is enqueued again: Java's order
  (AbstractParallelEvaluator.java:762-771), now also the plan's (P1-1).
- **(b) `drop_state_at_restart`.** The cache entry (state and mailbox) is removed, with `close`,
  at every `None` return: the schedule of Java's limiter between two runs.

They run in the engine tests (stage 0), each stage's crate tests, and
`scripts/incremental/reuse-check` (all scenarios). A stage is not done while a test passes only
with the modes off.

## 9. What is measured at each stage (F11)

A stage is done when all of these hold on the tree with its functions flipped. Results are written
with the commit and the binary used. They apply to stages 0a and 0b too: 0a changes the threads
of every product evaluation, and its measurements are the base 0b is told apart from.

From stage 2 on (revision 8, N-26), a one-thread order difference against the oracle that is
traced to state 1's return (a resume task out of the place Java gives the parent, the frame's or
an inline parent's, revision 9, N-29) is a finding of that stage, reported with the case; no
expected output is adjusted to it.

From stage 2 on (revision 9, N-33): the peak thread count of the server (`peak_threads`) and the
inline depth (peak, and the number of frames past `max_inline_depth`) for a clean build of each
corpus project, written with the stage's results; a rise against the previous gate is reported
with its cause.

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
- **Order probes at one thread** (revision 6, N-11), per stage from stage 0b on:
  `scripts/skyframe/fork-order-probe` (`fork-order-default`, `fork-order-analysis`, and its
  control cases) and `scripts/skyframe/action-order-probe` (`--jobs=1`, the clean and the failing
  variant, 10 runs per side). A case equal to the oracle before the stage must stay equal; the
  action-order case (one top-level target) is expected equal from stage 5a on (4.5) and is
  reported, not adjusted, before.
- **Profile lanes** (N-12 item 5): `scripts/skyframe/profile-lanes` on re2 at `--jobs=8` on both
  sides: action events per lane prefix (none on a regular lane), the number of lanes per pool, and
  a note of the lanes that hold a requester's task for a whole wait (2.1).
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
| 0 | 8 invalidation tests (`dirty_and_changed_value_is_changed`; seven entries of `eager_invalidator_test.rs`'s `ignored!`), 4.4 | interruptible, parallel invalidation; `Reset` and rewinding |
| 5a | 3 in blaze_sky_exec `rewinding_test.rs`, named in 4.4 with their end | restartable action execution, external deps, batch prefetch (revision 7, N-24) |

Stage 0 also releases `custom_keep_going_predicate_different_per_key` (P2-5; not tagged
`RESTART`) and replaces `register_dependencies_is_not_ported`. Stage 0: 101 + 1 tests released,
and since revision 5 the 8 invalidation tests (4.4).

The other ignored engine tests stay out of this plan (P3-9): the ones ruled not applicable
(root, 2026-12-04). The parallel-invalidation tests, out of plan in revision 4, are in stage
0b since revision 5 (root's ruling of 2026-12-13; 4.4).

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
- stage 5a: `IncludeParser`, `LegacyIncludeScanner`, `CppIncludeScanningContextImpl` (input
  discovery, inside `ACTION_EXECUTION`; revision 7, N-24);
- stage 5: `RecursiveFilesystemTraversalFunction`;
- stage 6: `EnvironmentBackedRecursivePackageProvider`.

Also read in their stages: the seven deferring loops against Java's code after `drive` (3.1); the
two `// PORT: request order` sites (`package_pieces.rs:746`, stage 2;
`action_execution_function.rs:250`, stage 5a); the 22 skip comments that cite the blocking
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
| 5a | `RewindingTest`, `TimestampBuilderTest`, `SkymeldBuildIntegrationTest`, the include-scanning targets of the upstream suite; the action-order probe (section 9) (revision 7, N-24) |
| 5 | `RecursiveFilesystemTraversalFunctionTest`; `RewindingTest`, `TimestampBuilderTest` and `SkymeldBuildIntegrationTest` again (completion and test functions, `BUILD_DRIVER`) |
| 6 | `FileFunctionTest`, `PrepareDepsOfPatternsFunctionTest`, `TargetPatternPhaseKeyTest`, `GenQueryIntegrationTest` |

The ported tests of each class run in both forced modes and with test modes (a) and (b).

## 11. Deletion (stage 7), checkable (F10, P3-6)

**Precondition.** Every registered function has been restartable for one checkpoint with the
measurements of section 9 met. `scripts/restart-inventory check` passes and every registered name
is marked (the stage-7 report shows both). Then the flag goes, and restartable is the only mode.

**Deleted:**
- **Blocking requests:** `eval_keys`, `eval_dep`'s inline compute, `eval_batch`,
  `compute_on_fresh_thread`, `max_inline_depth`, `thread_stack_size`; and the blocking-only pieces
  stage 0a added, each marked "deleted in stage 7" in the code (N-20): `Batch`, `BatchGuard`,
  `CountedTask`, `RunPtr`, `Wake`, `wake_if_stuck`, `root_queues`, the hand-off (`HandOff`,
  `HandOffSender`, `compute_in_pool`, `foreign_pool`), `managed_block`'s use by the engine,
  `SpareThreadBudget`, `ensure_worker_for_queued_tasks`, `WorkerSlot`, and revision 7's
  `continue_deque` flag with the pool's stack of parked deques (`parked_deques`), and revision 8's
  resume task (`ResumeTask`) with the slot it lends (`lent_slots`), and revision 9's ticket
  (`ResumeTicket`). (`BatchPool`,
  `BatchCompletion`, `BatchJoinGuard` and `Permits`, named here in revision 5, went in stage 0a.)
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
BatchGuard|CountedTask|RunPtr|wake_if_stuck|root_queues|HandOff|compute_in_pool|foreign_pool|
SpareThreadBudget|ensure_worker_for_queued_tasks|WorkerSlot|continue_deque|parked_deques|
ResumeTask|lent_slots|ResumeTicket|
deleted in stage 7|
compute_on_fresh_thread|max_inline_depth|
thread_stack_size|Parked::|cycle_release|DoneKind::Released|force_mode|restartable\(|
mark_restartable_stage|set_fetch_informees|publish_outcome_of_claim|PORT: request order|
blocking evaluator|blocking engine|blocking model|evaluator blocks|blocks in get_value|
the evaluator blocks|a request returns once
```

`Batch` and `Wake` are too short for the pattern; stage 7 reads their hits in
blaze_skyframe by hand. The wording patterns are the ones found today (about 14 + 75 lines); stage 7 also reads the hits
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
7. **The frozen engine.** Stage 0b is cut on the re-checked commit of the header (revision 7,
   N-22: fix5 and N1's repair in, N2's order carried open by the engine reviewer to 5a's gate; the
   commit is named when 0b is cut), which holds checkpoint 57c's repair of NEW-1 of the engine-diff review (STOP at `084c8c44`), and
   OPEN-1, N-5 and O-2 with it. Stage 0b builds the restartable path beside B's code and keeps B right until stage 7. Tests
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
| P2-2 executors, order, classes, crates | 2.1 (four shapes, pool per key, fork-join order with an oracle probe, shape (4) not ported by root's ruling of 2026-12-12); 4.1 (classes, crates, owners) |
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

## 17. The fourth review's findings (2026-12-13, STOP at `f534349b`) and root's item (c)

| Finding | Answer |
| --- | --- |
| N-11 (P1) the order at one thread | (revision 6's answer, replaced in revision 7 by state 1's wait rule after N-21; section 18) state 1, "The order of the wait": the requester runs its own deque newest first down to its depth at the request, then parks; a mixed batch in one last-to-first sequence; a non-worker requester submits (first in, first out); the tests of the probe graphs in every mix; section 9's order probes per stage from 0b on. fix5 (stage 0a) was narrowed to execution-phase keys so that it does not meet the replacement steal (4.4) |
| N-12 (P2) the engine under 0b | item 1: header, 4 (0b row), 4.2, risk 7; item 2: 4.4's routing paragraph replaced by what landed, the fix4 line now "superseded by fix5"; item 3: state 9 (the narrowed form); item 4: state 1, "Resources given back at a wait", section 11; item 5: 2.1 and section 9 |
| N-13 (P2) the inventory | appendix A rows `ActionEnvironmentKey` (stage 6) and `ViewKey` (test key), appendix B row `action_environment_function.rs`, the counts; `scripts/restart-inventory check` passes on this revision (98 registrations, 0 names missing, 92 files, 0 failures, on `c4edd4d6`) |
| N-14 (P3) the activity account | 4.4 and state 4: not kept at `f16ce89e`; 0b's work in full; the cost and where it is measured |
| N-15 (P3) the edge on the two other wakes | state 8, "The two other wakes", with tests |
| N-16 (P3) invalidation | 4.4: what is ported, what 0b depends on, state 5's tests, 0b's first step, the text, 3-5 days (4.3) |
| N-17 (P3) the three rows | 4.4, after the rows: the engine parts of rows 1 and 3 |
| N-18 (P3) `getParallelEvaluationExecutor` | 4.4 (the same instance), state 4 (not counted) |
| N-19 (P3) roots | state 1, "Roots", with its test |
| N-20 (P3) stale lines | header (whose lines), section 1.1, state 1, state 8, section 11's list and pattern |
| P4 | 4.4 (`ForkJoinQuiescingExecutor`); 15.1's P2-2 row. Section 4.4 stays between 4.1 and 4.2, and 4.5 after it: renumbering would break the citations of the reviews |
| Root's item (c), an early execution stage | 4.5 (stage 5a: `ACTION_EXECUTION`, `ARTIFACT`, `ARTIFACT_NESTED_SET`; what stays blocking and why; why stage 5 was after 3; the Execution thread's part); section 4's table, 4.2, 4.3 |

## 18. The fifth review's findings (2026-12-13, STOP at `f16ce89e` with fix5's tree)

| Finding | Answer |
| --- | --- |
| N-21 (P1) a blocked frame's thread runs tasks not below its node | state 1, "The wait rule": the requester parks at once and runs nothing; the worker in its place continues the parked deque from its newest end (`continue_deque`); the hand-on at the return; why no task runs on a blocked frame's stack; Java's order at one thread; the residual (a woken frame before restartable parents of the same commit), with an ignored test (revision 8: closed, section 19); (b), (c), (d); the pool's change and its grant; tests: the review's example at two threads with the schedule forced, case (b), the pool tests. Roots no longer park (state 1, "Roots") |
| N-22 (P2) the precondition | header, section 4's 0b row, 4.2, 4.4's first paragraph, risk 7: cut on a re-checked commit with fix5 and N1's repair and its test; the engine reviewer's re-check carries N2's order open to 5a's gate; root arranges it (57k) |
| N-24 (P2) what goes with 5a | section 4's 5a and 5 rows; 4.5, "What goes with the three functions" and the Execution thread's part (`execution_seam.rs`, `cpp_include_scanning_context_impl.rs`); 4.4's three rows; section 7's 5a row; 10.2, 10.3, 10.4; appendix A and B rows; the estimate (4.3), read again |
| P3: state 9 for blocking keys | state 9, "Blocking keys only" |
| P3: the re-enqueue cite | 4.4: ParallelEvaluatorContext.java:120-127, with :762-771 for the order of the reverse deps |
| P3: the 5a hypothesis | 4.5, "The order, by reading"; the gate is for one top-level target (4.5, section 9) |
| P4: `BatchCompletion` in state 8 | state 8 |
| P4: "stage 6 for `FILE`" | 2.1 |
| P4: :759-770 | 2.2, state 1, section 8: :762-771 |

## 19. The sixth review's findings (2026-12-13, STOP bound to revision 7's sha256 `0d7635d2…`)

| Finding | Answer |
| --- | --- |
| N-25 (P1) the return resumes a parked frame one task late at one thread, by timing | state 1, step 4 rewritten: the commit pushes a resume task where Java's signal pushes the parent (in the order of the reverse deps; a submission from another pool's thread or the evaluating thread); the taker lends the frame its slot under the pool's lock (`lent_slots`) and waits, so no task starts between the commit and the frame's continuation; the frame pushes onto the taker's deque; the slot goes back at the frame's task end or next park; other ends of the wait and a dropped resume return by `end_block`. "Java's order at one thread" says where the requester resumes. Tests: case (b) records `B`'s continuation (`c, B, s2, s1`); the pool tests of the return (the woken frame held by a hook), a stolen and a dropped resume. The second form root recommended works for a blocking frame: what cannot move is the frame's stack, so the task enqueued in the parent's place carries the slot to the frame instead of the frame to a worker |
| N-26 (P2) the residual is visible from stage 2 on | state 1, "Revision 7's residual is closed": the resume keeps the parents' order; the test of that graph runs with Java's order; section 9: a one-thread difference traced to the return is a finding of its stage, not adjusted |
| N-27 (P2) a park at the thread cap | state 1, "The park is forced": state 1's and state 8's parks are forced, because I1 does not hold for a wait on a queued task; the bound (pool sizes plus parked frames); a resume needs no thread; state 9 stays; the test at the cap |
| P3: a wake from another pool | step 4, "Where it is enqueued": the resume is an outside submission, as Java's re-enqueue (ForkJoinQuiescingExecutor.java:84-86) |
| P3: blocking root tasks among restartable roots | state 1, "Roots": one submission per root in root order, with its test |
| P3: state 8's park runs no informee today | (d) and "Resources given back at a wait": state 8's park runs both informees, and the test names each kind of park |
| P3: hand-on details | step 3 (a continuer that dies cancels its own deque only) and step 4, "Hand-on" (the fallback to the submissions, why it turns order only at more than one thread) |
| P3: matrix additions | state 1's tests: the assertion on `b`'s thread, case (b) with `B`'s continuation, the pool tests of the return, both return orders of a continuer that parked, a continuer that dies, the cap |
| P3: 0b's days | 4.3 and section 4's 0b row: 21-31 (the pool's part, 3-4); total 95-138 |
| P4: the `fork_join_pool.rs` lines; "N1's repair (not in the tree yet)" | the header's note on lines; state 1 (`take` :733-756, `begin_block` :494-507, `end_block` :511-535, `work_loop` :624-628, `worker_exit` :777-784, `managed_block` :427); (d) and "Resources": N1's repair in the tree since 13:57:48 |

## 20. The seventh review's findings (2026-12-13, STOP bound to revision 8's sha256 `01a46320…`, at `2c8eca08`)

| Finding | Answer |
| --- | --- |
| N-28 (P1) a blocking frame past the inline depth runs on a fresh thread outside the pool | state 1, "A frame on a held slot": the thread stands for the worker whose slot it holds (`hold` gives the worker's identity with the slot); its pushes, its park and its return are that worker's (the lent slot belongs to the task and goes back when the task ends on the worker under it); Java's one worker (ForkJoinQuiescingExecutor.java:81-83); why root's other form does not fit; what the depth limit is for after 0b; the depth measured with N-33. Tests: case (b) and two roots at one thread with `max_inline_depth` 2 |
| N-29 (P2) N-26 not closed for inline parents | state 1, "An inline parent's continuation is a resume too": a commit that pushed above its inline parent's place pushes the parent's resume and parks; section 9's line covers it; the reviewer's graph as a test with Java's `B, R', A` |
| N-30 (P2) one wait, one end | step 4, "One wait, one end": a ticket per park, the first end wins under the pool's lock; no resume after evaluations are prevented (NodeEntryVisitor.java:232-238); the lent slot given back on the unwind path. Tests: a stale resume, a commit after an abort, a panic on a lent slot |
| N-31 (P2) today's wait for a key whose owner is parked | state 1, "Today's wait for a key another thread owns": returns by a resume at the requester's place; forced, with the flag; `forced_blocks > 0` named; other ends by `end_block`. Test with `Z`'s continuation before the task under it |
| N-32 (P2) the frame's thread after its task at more than one thread | step 4, "Giving it back": it ends if beyond the limit (parallelism 1), else takes a new deque; its former deque stays on the parked stack until empty; no task lost. Test at two threads |
| N-33 (P2) the bound is not a bound | state 1, "The bound is not a constant": measured per corpus project at each gate from stage 2 (section 9), with the inline depth; a failed thread start restores the counts and crashes as Java's `OutOfMemoryError` does |
| P3: the bubbled error's reason | step 4, "Other ends of the wait": Java runs parents again in bubbling on the evaluating thread after the pool stopped (ParallelEvaluator.java:290, :425) |
| P3: which count decides a batch's last child; a resume before the publish | step 4, "Where it is enqueued" (`signal_dep`'s count, not the `Batch`'s) and "Taking it" (the frame waits for the publish on the child's node) |
| P3: the taker's wait and interrupts | step 4, "Taking it": it ignores the flag, as `end_block`'s does |
| P4: "a resume needs no thread" | "The park is forced": it needs a taker, which exists at the cap (`forced_blocks`, :487) |
| The matrix for N-28 to N-32 | state 1's tests, revision 9's list |

## Appendix A. Every registered SkyFunction, with its stage and pool

From `scripts/restart-inventory list` on 2026-12-12 (the working tree on `084c8c44`; again on
`a81b17c7` for revision 4, unchanged): 94 registrations, 92 distinct names, 0 not parsed. Revision 6
(N-13), on `c4edd4d6`: 98 registrations, 94 distinct names, 0 not parsed. Four names are registered
twice: the placeholders in blaze_bzlmod/src/skyframe/extension_placeholder.rs and the real functions
in blaze_repo_rules/src/registration.rs (two names), and `ActionEnvironmentKey` and
`ClientEnvironmentKey`, which the test module of
blaze_sky_loading/src/action_environment_function.rs (:105-150) registers again with the test-only
`ViewKey`. `scripts/restart-inventory check` must pass before each stage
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
| `ActionEnvironmentKey` | blaze_sky_loading | 6 | Sweep | R | SkyframeExecutor.java:776; ActionEnvironmentFunction.java:42; registered at skyframe_executor.rs:443; no requester at the pin (action_environment_function.rs:5-7) |
| `ViewKey` | blaze_sky_loading (test module, action_environment_function.rs:115) | none | Sweep | R | test key only, registered at :144 by the test evaluator; no Java key (it drives the static `getEnvironmentView`, ActionEnvironmentFunction.java:91); converted with the file in stage 6 |
| `ActionExecutionKey` | blaze_sky_exec | 5a | Execution 3 | E | gS ActionExecutionFunction.java:265; futures; request-order site action_execution_function.rs:250 |
| `ActionTemplateExpansionKey` | blaze_sky_top (execution_phase.rs:322) | 5 | Execution 3 | C | SkyframeExecutor.java:940; ActionTemplateExpansionFunction.java:71, :98; an `ActionLookupKey` |
| `ArtifactKey` | blaze_sky_exec | 5a | Execution 3 | E | `Artifact` is an `ExecutionPhaseSkyKey` (Artifact.java:119-126) |
| `ArtifactNestedSetKey` | blaze_sky_exec | 5a | Execution 3 | E | |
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
sites (requests and `values_missing()` checks, a rough count by name) in 91 files. Revision 6 (N-13),
on `c4edd4d6`: 487 sites (306 requests, 181 checks) in 92 files. `scripts/restart-inventory check` fails for a file with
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
| `crates/blaze_rules/src/includescanning/cpp_include_scanning_context_impl.rs` | 0 / 1 | `ActionExecutionKey` (:330) | 5a | blaze_rules' owner, with Execution 3 |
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
| `crates/blaze_sky_exec/src/action_execution_function.rs` | 5 / 12 | `ActionExecutionKey` | 5a | Execution 3 |
| `crates/blaze_sky_exec/src/artifact_function.rs` | 6 / 2 | `ArtifactKey` (and `ArtifactNestedSetKey`) | 5a | Execution 3 |
| `crates/blaze_sky_exec/src/build_driver_function.rs` | 2 / 3 | `BuildDriverKey` | 5 | Execution 3 |
| `crates/blaze_sky_exec/src/completion_function.rs` | 1 / 2 | `TargetCompletionKey`, `AspectCompletionKey` | 5 | Execution 3 |
| `crates/blaze_sky_exec/src/discovery_env.rs` | 4 / 6 | `ActionExecutionKey` (input discovery) | 5a | Execution 3 |
| `crates/blaze_sky_exec/src/recursive_filesystem_traversal_function.rs` | 5 / 4 | `DirectoryArtifactTraversalRequest` | 5 | Execution 3 |
| `crates/blaze_sky_exec/src/skyframe_action_executor.rs` | 2 / 1 | `ActionExecutionKey` | 5a | Execution 3 |
| `crates/blaze_sky_exec/src/test_completion_function.rs` | 3 / 2 | `TestCompletionKey` | 5 | Execution 3 |
| `crates/blaze_sky_loading/src/action_environment_function.rs` | 2 / 1 | `ActionEnvironmentKey` (and the test-only `ViewKey`) | 6 | Sweep |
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
| `crates/blaze_sky_top/src/execution_seam.rs` | 19 / 3 | `ArtifactKey`, `BuildDriverKey` (the execution functions' hooks in blaze_sky_top) | 5a (`ArtifactKey`), 5 (`BuildDriverKey`) | Execution 3 |
| `crates/blaze_sky_top/src/skyframe_executor.rs` | 4 / 0 | :2749, :2771: the environment callbacks of the configuration functions; :2376, :2387 are graph reads (`WalkableGraph`), not lookup sites | 2 | configuration, with the file's owner |
| `crates/blaze_sky_top/src/target_pattern_phase.rs` | 13 / 10 | `TargetPatternPhaseKey`, `TestsForTargetPatternKey`, `TestExpansionKey`, `TargetPatternErrorKey` | 6 | Query |
