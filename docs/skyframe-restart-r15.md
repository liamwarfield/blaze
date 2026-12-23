# Restart plan, erratum 15: A-4 (the frame woken after the evaluation stopped)

**Author:** I3. **Date:** 2026-12-23. **Agreed by root:** the A-4 plan, "YES to the smaller step"
(root's message after 06:14:46), with four conditions; this text is condition 1, and sections 3
and 4 answer conditions 2 and 3.

**What it amends.** Revision 9 (`skyframe-restart-r9.md`) with errata 10 to 14. It answers the
engine reviewer's condition 2 of the PASS at `ef318436` (`docs/reviews/2026-12-23-engine-exec-58a.md`)
partly by code and partly by Java evidence that the finding's premise was narrower than its
first wording. Whether that closes the condition is the reviewer's call, not root's or mine.

**Code lines** are of the staged files of this step (`evaluator.rs` sha256 `148db625…`,
`environment.rs` `4743e902…`), whose base is the tree after 5-stall landed (`evaluator.rs`
`3e222762…`, `environment.rs` `d3f3c9c3…`). **Java paths** are relative to
`src/main/java/com/google/devtools/build/`.

These cites are of the files A-4 landed (2026-12-23 08:38:51). Later steps moved lines, and
sections 1 to 5 still cite the A-4 files:
- acc1 (`environment.rs` `9d62e904…`): 28 lines added at :493
  (`Environment::new_evaluations_prevented`), so environment.rs cites from :493 on are 28 lower
  than in the tree after it;
- acc2 (`evaluator.rs` `d6600c30…`): 32 lines added at :1698 and two marker lines changed;
- the A-15 mark (`evaluator.rs` `2f73e037…`): 10 comment lines added at :2909;
- A-4b (section 6), with its own sums and cites.

## 1. The condition, as the reviewer wrote it

The PASS at `ef318436`, condition 2:

> 2. A-4 gets its own step, as its PORT note says ("own item after 0b-2"); 0b-2 is in.

The finding it carries, from the PASS at `e7fac18c` (`docs/reviews/2026-12-22-engine-exec-57q.md`,
section 5):

> **A-4 (S2, product path, older than the range, not blocking).** A blocking frame whose wait
> ends after the evaluation has failed goes on with its only run, where Java's parent is not run
> again (the enqueue is dropped, NodeEntryVisitor.java:233-238, or the task returns unrun,
> AbstractQueueVisitor.java:429-433).

The old PORT note at `wait_for` (tree evaluator.rs:7284-7289):

> PORT: the woken frame goes on with its function even when the evaluation aborted meanwhile
> (no keep_going, first error; also after a state-1 park, `Run::park_for_outcomes`), where Java's
> re-run of the parent returns unrun (AbstractQueueVisitor.java:429-433). Open, own item after
> 0b-2: the frame sees the dep as missing (`Run::entry_seen_in_normal_evaluation`) and computes
> no new dep, but its own code runs on, and its events and posts not stored for replay reach the
> reporter.

## 2. What the woken frame's run corresponds to in Java

- Java's function does not stop at a dep that is not done.
  - `getValue` returns null (skyframe/AbstractSkyFunctionEnvironment.java:33) and
    `valuesMissing()` turns true (:101-103).
  - The function's code runs on to its end with that null.
  - Then the run's newly requested deps, done or not, are added to the node
    (skyframe/AbstractParallelEvaluator.java:696 `addTemporaryDirectDepsTo`) and enqueued
    (:762-771 `enqueueChild`). With a child in error and no keep_going, only the edge to that
    child is added (:625-644).
- What never happens after the evaluation stopped is the node's next run, the one that reads the
  dep's value:
  - the dep's signal enqueues the node, and the enqueue is dropped once the visitor prevents new
    evaluations (skyframe/NodeEntryVisitor.java:234-238, which marks the key in flight with
    `enqueueAfterError`);
  - or the queued task returns unrun once the visitor blocks new actions
    (lib/concurrent/AbstractQueueVisitor.java:429-433). `blockNewActions` is an interrupt, or an
    unhandled throwable with FAIL_FAST (:489-491).
- Blaze's woken frame runs from the request to its end. The request shows a dep that was not
  done when asked for, and is done after the stop, as missing
  (`Run::entry_seen_in_normal_evaluation`, evaluator.rs:5810).
  - So the code after the request is Java's first run after the null, with the same nulls.
  - A key the frame requests after the stop computes nothing if it is not done
    (`compute_claimed_now`, :4955-4967), as Java's enqueue of it is dropped. It is registered at
    the request, as Java's first run registers it.
  - The non-stored events and posts of that code reach the reporter, as the same code's do in
    Java's first run (skyframe/SkyFunctionEnvironment.java:829-837). Stored events are dropped
    with the run that is not committed, in both (:166, :834; reported only by
    `reportEventsAndGetEventsToStore`, :300-330, at a commit or in error bubbling).
- **The sentence of the old note that was wrong:** "but its own code runs on, and its events and
  posts not stored for replay reach the reporter". It presents as a deviation what is Java's
  behaviour.
  - Running on is Java's first run. Its events reach the reporter in Java too.
  - The re-run that Java skips is not run by Blaze either, because the dep reads missing.
  - The two words "Open, own item" rested on that sentence.
  - What does remain is timing (section 4) and the three gaps below.
- The reviewer's narrower reading at `e7fac18c` said the same about the stretch of code ("That
  stretch of code is what Java ran in the run that returned null, before the error"), and named
  the order of non-stored output as the visible difference. This erratum adds where the frame
  did run as the re-run, which the condition-2 step closes.

### The three gaps that were real, and the code

1. **After an interrupt.** `entry_seen_in_normal_evaluation` checked only the evaluation's
   failure (`aborting`). A frame woken after an interrupt read the dep's value and could commit
   its node, where Java's re-run returns unrun (AbstractQueueVisitor.java:429-433, :490).
   - Now such a dep reads `undone(Interrupted)` (evaluator.rs:5811-5814).
   - The node ends as an interrupted node does (`resolve`, :6435-6438; `saw_interrupt`).
   - Test: `a_dep_done_after_an_interrupt_reads_interrupted_and_its_parent_stays_in_flight`.
2. **After the visitor blocks new actions without the evaluation having failed.** For example an
   unhandled throwable of a task that a function handed to the evaluation's executor.
   - Now the dep reads `undone(Aborted)` (:5815-5817), in the order `compute_claimed_now` reads
     these states.
   - `visitor_blocks_new_actions` (:4946) becomes `pub(crate)`.
   - Test: `a_dep_done_after_the_visitor_blocks_new_actions_reads_missing`.
3. **A future completed after the evaluation stopped.** `Environment::depend_on_future` read the
   future before the stop. If the future completed after the stop, the wait ended normally and
   the function ran on as the re-run, which Java enqueues at the future's completion
   (NodeEntryVisitor.java:161-169) and then drops (:234-238).
   - Now the wait ends with `Interrupted` (environment.rs:640-643), the route its poll already took
     when it saw the stop first.
   - The same when the future completes after the visitor blocks new actions without the
     evaluation having failed (gap 2 for a future; root's question of 06:48). Java's re-run
     enqueued at the future's completion is a task of the same visitor and returns unrun
     (AbstractQueueVisitor.java:429-433, :489-491).
   - The state can be met in the product. Two of its visitors are FAIL_FAST:
     - the analysis visitor when a CPU-heavy pool is configured
       (lib/runtime/QuiescingExecutorsImpl.java:132-140);
     - the merged analysis-and-execution visitor (:147-165).
   - The plain analysis visitor (:141-142) and the visitor of an evaluation without one
     (skyframe/AbstractInMemoryMemoizingEvaluator.java:173) are KEEP_GOING
     (lib/concurrent/AbstractQueueVisitor.java:183-188). There only an interrupt blocks new
     actions.
   - So the wait reads `visitor_blocks_new_actions()` too (environment.rs:641-643).
   - `resolve` then ends the node as abandoned, not interrupted (evaluator.rs:6417-6428).
     Before, an `Interrupted` without an interrupt and without the failure was taken as an
     interrupt. That would have set `saw_interrupt` and ended the evaluation with
     `Interrupted`, where Java's ends with the visitor's throwable.
   - Section 3 sizes the exact form.
   - Tests: `a_future_completed_after_the_abort_ends_the_wait_with_interrupted`,
     `a_future_completed_after_the_visitor_blocks_new_actions_ends_the_wait_with_interrupted`.

The new PORT note at `wait_for` (evaluator.rs:7302-7313) says what the run corresponds to, and
names the timing deviation of section 4 as a deviation of the blocking engine until stage 7.

### Correction of my plan message (06:14:46)

- The plan cited AbstractParallelEvaluator.java:689 for `addTemporaryDirectDepsTo` and :756-766
  for the `enqueueChild` loop. The lines at the pin are :696 and :762-771.
- "SkyFunctionEnvironment.getValue" is `AbstractSkyFunctionEnvironment.getValue`, :33.

## 3. Condition 2: `depend_on_future`'s exact form (step A-4b)

**The difference left by this step.**
- *Java.* The run goes on with `valuesMissing()` true and returns null. Its node:
  - is registered with every dep the run requested (AbstractParallelEvaluator.java:696,
    :762-771);
  - gets an external dep (`addExternalDep`, :722-724);
  - has the futures registered (`registerExternalDeps`, :777);
  - stays in flight, as a candidate of error bubbling for each dep it registered.
- *Blaze after this step.* The function's code after the call sees `Interrupted`.
  - The node ends `undone(Aborted)` without `awaits_deps` (`Ret::Abandoned`,
    evaluator.rs:6616-6618). After an interrupt it ends `undone(Interrupted)`.
  - Error bubbling does not count the node (evaluator.rs:7922), unless no other parent is left
    (:7926-7932).
  - The deps requested since the function's last blocking request (`st.pending`) are not
    registered. Earlier requests registered theirs at the request.

**Product callers:** none of `Environment::depend_on_future` (`git grep '\.depend_on_future('`:
only blaze_util's visitor delegation and the tests). Its Java callers are:
- lib/skyframe/ActionExecutionState.java:115 and :145 (a shared action's non-owning copy waits
  for the owner). Blaze ports these with its own wait in crates/blaze_sky_exec
  (`skyframe_action_executor.rs:1998-2030`, `wait_for_shared_result` :480), not through
  `depend_on_future`.
- lib/skyframe/serialization/SkyValueRetriever.java through DependOnFutureShim (the remote
  analysis cache). Not ported.

**Can the shared action's wait be under a no-keep-going abort with an error to bubble through
it?** No.
- The copy's node registered only its inputs, and they are done without error when it reaches
  the action: an input in error ends ActionExecutionFunction before execution.
- So no error node has the copy among its reverse deps, and bubbling never reaches it.
- The wait has its own form of gap 3: the owner's result can arrive after the stop but before
  the copy's thread is interrupted (`stop_in_flight_jobs`). The copy then goes on and can commit.
  That code is blaze_sky_exec's. I report it to root and do not change it here.

**Size of A-4b**, the exact form for the blocking engine under a stop:
- `environment.rs`, about 10 lines. After the wait, under the stop: record the future in
  `external_deps` (`values_missing()` already counts it, :421) and return `Ok(())`. Hand
  `external_deps` out through `into_parts`.
- `evaluator.rs` `resolve`, about 25 lines, in the null path:
  - with external deps, skip the "no dependencies were requested" check (:6757; Java :703 has
    `externalDeps == null`);
  - add the external dep to the entry (`add_external_dep`, as :722-724) and signal it, as the
    completed future's `whenAllComplete` does (NodeEntryVisitor.java:164-168, whose enqueue is
    dropped);
  - return `awaiting_deps(Aborted)` after the pending deps are registered (:6724-6730 already
    registers them).
- Tests: test 3 here changes its expected outcome (Ok, values missing, node `awaits_deps`), plus
  one bubbling test (the node is a candidate). About 45 lines of code in two files, one day with
  the tests.

**Where it belongs:** A-4b directly after this step, before 0b-3.
- It is a strict subset of what 0b-3 brings for futures (0b-3 releases `external_dep`,
  `enqueue_bad_future`, `depends_on_key_and_future`): the three lines of Java above that a
  function's null return with an external dep runs.
- 0b-3 then adds `registerExternalDeps`' re-run (:777, NodeEntryVisitor.java:152-171) for the
  restartable mode on top, without reworking A-4b's lines.
- Until A-4b lands, the PORT note at environment.rs:617-643 names the difference as above.
- A-4b has landed since: section 6.

## 4. Condition 3: the timing deviation

**A schedule.** Keys P, A, B, E, no keep_going, roots P and E. P requests A, then B. A requests
B. E fails.
1. P requests A. A is not done, so P claims it and runs it inline (or waits for its owner).
2. A requests B. B is computed and committed with a value.
3. E commits its error. The evaluation prevents new evaluations (`aborting`).
4. A finishes with its deps done and commits.
5. P's request returns. A was not done when asked for and is done now, under the stop: A reads
   missing (`entry_seen_in_normal_evaluation`).
6. P requests B. B was done at the request: P reads B's value.

In Java's first run of P, A is null and B is null too: B is evaluated only as A's child, after
P's first run returned and A was enqueued. So the suffix reads B as done where Java's run reads it
as not done. A key that something else had already made done is not a deviation (a Java schedule
exists where it was done before P's first run). Only a key made done solely by the evaluations
the frame waited for is one.

**Can it be observed?** By channel:
- **A commit:** no.
  - With A missing, a function that returns a value hits `check_state!(!values_missing, ..)`
    (evaluator.rs, the value path of `resolve`), in Blaze as in Java. So it returns `None`, or
    throws.
  - A throw is not the first error (`prevent_new_evaluations` returns false) and commits nothing
    (evaluator.rs `resolve`, should-fail-fast branch).
- **An error:** no new error text.
  - If B is in error, Blaze's P records the child error and adds its edge, and the evaluation's
    failure stays E's (`self.failure.lock().get_or_insert_with`, first error wins).
  - Java's P has the same edge from `enqueueChild` of a not-done B. Stored events are dropped
    with the uncommitted run in both.
- **A registered dep:** the same set. Both register B with P as a reverse dep; Java's B has not
  signalled P, Blaze's has.
  - Error bubbling re-runs P and reads its deps itself.
  - The next evaluation deletes P as a node left in flight (evaluator.rs:1436-1444, as
    AbstractInMemoryMemoizingEvaluator.java:131-134).
  - So the signal count is not visible after the evaluation.
- **An event:** possible in principle. A non-stored event (warning, info, progress, or a post not
  stored for replay) emitted between the blocking request and the function's next return on a
  missing value, whose content depends on a key read there.

**The product functions.**
- The first thing a woken frame reads under the stop is the dep it waited for, as missing. So a
  function that returns on each missing value (`let Some(..) = env.get_value(..)? else { return
  Ok(None) }`) has an empty suffix.
- Only functions that go on past a missing value can show the deviation.
- I swept the 86 `listener().post|handle(` sites outside blaze_skyframe:
  - 47 report errors, which are stored for replay and dropped with the uncommitted run.
  - Of the other 39 (warnings, info, posts), all but the ones below emit after a
    `values_missing()` check or a return on a missing value that follows their last request.
- Sites with a request after the last missing check (the heuristic is the line order of the last
  request and the last check before each site; a first pass, listed for the reviewer):
  - **crates/blaze_sky_top/src/execution_seam.rs:633-649.** It requests each aspect's
    configuration and posts `AspectConfiguredEvent` with it, `None` if missing, then the next
    aspect's.
    - A configuration key is a leaf that one aspect's configuration does not compute for
      another's, so a done configuration is a valid Java schedule.
    - Not a deviation in practice, but an observable channel: the post carries a configuration
      or none.
  - **crates/blaze_sky_exec/src/skyframe_action_executor.rs:2149, :2240, :3206, :3286;
    action_execution_function.rs:691; rewinding/action_rewind_strategy.rs:495.** These post
    action events after the action's inputs were read with no missing value: they run only when
    every input was there. Not a suffix after a missing dep.
  - **crates/blaze_repo_rules/src/starlark/base_external_context.rs:412, :595** (a warning when
    recording an input, `report_progress`). A native that reads a missing value aborts the
    Starlark evaluation with `NeedsSkyframeRestart` (crates/blaze_repo_rules
    `starlark/context.rs:46-110`), so later Starlark code does not run. These two run only before
    the first missing value.
  - **crates/blaze_bzlmod/src/skyframe/extension_placeholder.rs:216.** The fixup warning comes
    from a value read earlier; its content does not depend on a key read in a suffix.
- So I found no product site where a key read in a suffix, made done only by the waited
  evaluations, feeds a non-stored event. The sweep is a heuristic over line order, not a proof.
**Other side effects of the suffix** (review of 58c, S4). Besides events and the deps it
registers (above), a function's run has these channels:
- **Its return.** Not committed in either: the evaluation has failed or the visitor blocks new
  actions, and the node is left in flight (Java's run returns null; Blaze's woken frame returns
  null on the missing dep, or since A-4b also after a future, section 6). The next evaluation
  deletes it (evaluator.rs:1436-1444; AbstractInMemoryMemoizingEvaluator.java:131-134).
- **Its compute state** (`SkyKeyComputeState`). The state cache belongs to one evaluation in
  both: Java's is a field of the evaluator (AbstractParallelEvaluator.java:104), built for each
  evaluation (AbstractInMemoryMemoizingEvaluator.java:158); Blaze's is the run's
  (`Run::state_cache`, evaluator.rs:2595). Within the evaluation only the node's next run reads
  it, and that run never starts. Error bubbling drops every state before it runs a function
  (ParallelEvaluator.java:295; evaluator.rs:7889). So a state written from a value read late is
  never read: the compute state is not a channel.
- **Effects of the function's own code outside the graph** (process-wide caches, files, work it
  starts). The engine has no part in them; they are the same channel as a non-stored event: an
  effect made between the blocking request and the next return on a missing value, which
  depends on a key read there. The sweep above covers events only; I have not swept product
  functions for such effects. By the argument above (the first read after a wake under the stop
  is the waited dep, missing), a function that returns on each missing value has none.

- **The deviation is listed** in the PORT note at evaluator.rs:7302-7313 and here, as a deviation
  of the blocking engine until stage 7 (where a function no longer waits, and its run after the
  null is Java's in time as well).

## 5. Tests of this step

In `crates/blaze_skyframe/src/tests/abort_wake_test.rs` (new; registered in `tests.rs`). These
are PORT tests with no JUnit counterpart.

Measured on 2026-12-23 against checkpoint 58b (`e7743b8a`), both runs held back, so nothing
landed:

- Tree (before): the tree's `evaluator.rs` and `environment.rs`, with only `tests.rs` and the test
  file swapped in. Check clean; `abort_wake_test` 1 passed, 4 failed. Log
  `~/.cache/blaze/work/try-swap-test/20261223-081354-2795503.log`.
- Staged: the four files of this step. Check clean; whole `blaze_skyframe` lib in one process,
  `--test-threads=4`: 764 passed, 0 failed, 19 ignored (the tree's 759 plus these five). Log
  `~/.cache/blaze/work/try-swap-test/20261223-082819-697580.log`.

| Test | Tree (before), measured | Staged, measured |
|---|---|---|
| `a_dep_done_after_an_interrupt_reads_interrupted_and_its_parent_stays_in_flight` | fails at :121, "the parent read its child's value" | passes |
| `a_dep_done_after_the_visitor_blocks_new_actions_reads_missing` | fails at :220, "the parent read its child's value" | passes |
| `a_future_completed_after_the_abort_ends_the_wait_with_interrupted` | fails at :279, "the wait ended normally after the abort" | passes |
| `a_future_completed_after_the_visitor_blocks_new_actions_ends_the_wait_with_interrupted` | fails at :342, "the wait ended normally after the visitor blocked new actions" | passes |
| `a_request_after_the_wake_under_the_abort_registers_its_dep` | passes | passes |

The last test is a guard of section 2 (the suffix's requests are registered), not a judge of the
change.

The ParallelEvaluatorTest ports that judge the unchanged behaviour (all in
`parallel_evaluator_test.rs`, none ignored):
- runDepOnErrorHaltsNoKeepGoingBuildEagerly (four parameter cases);
- raceConditionWithNoKeepGoingErrors_FutureError;
- cachedTopLevelErrorsShouldHaltNoKeepGoingBuildEarly;
- valueNotUsedInFailFastErrorRecovery;
- errorDepDoesntStopOtherDep;
- skyKeyComputeState_noKeepGoingWithAnError;
- interruptedFunction;
- the four fullEventStorage_/noEventStorage_ stored/unstored event tests.

They run in the whole `blaze_skyframe` lib of the step; each passed in the staged run above.

## 6. Step A-4b: `depend_on_future`'s Java form under a stop

Section 3 planned it; this is what landed. Cites are of the A-4b files (the staged
files of root's landing record).

**What changed.**
- `Environment::depend_on_future` (environment.rs:622), after the wait, when the future
  completed after the evaluation stopped (the loop reads the future first):
  - after an interrupt (:663): `Err(Interrupted)`, as before;
  - after a failure, or while the visitor blocks new actions (:685): the future is recorded as
    an external dep (Java's `dependOnFuture`, AbstractSkyFunctionEnvironment.java:106-114),
    `values_missing()` turns true (:431; Java :102), and the call returns `Ok`.
- `Run::resolve` reads the run's external deps (evaluator.rs:6455) and, on the null path after
  the run's deps are registered and before the "no dependencies were requested" check
  (Java's `externalDeps == null` there, AbstractParallelEvaluator.java:703), does
  (evaluator.rs:6784-6817):
  - `add_external_dep` (Java :722);
  - what `registerExternalDeps` does for futures that are complete (NodeEntryVisitor.java:152-171):
    signal the node with its own version, and if that makes it ready, the enqueue, which is
    dropped as the evaluation prevents new evaluations or the visitor blocks new actions; only
    its progress bookkeeping is kept (`enqueue_progress`);
  - the node ends `awaiting_deps(Aborted)` (or `InCycle` with a dep in a cycle and none
    aborted), in flight, a candidate of error bubbling.
- A child in error takes the child-error path first (Java :625-644 comes before :703), which
  adds no external dep, as in Java.

**Left, and named at their sites.**
- A restartable function keeps A-4's form (`Err(Interrupted)`) until stage 0b-3, which brings
  external deps to the restartable mode (environment.rs:686-688; evaluator.rs:4389-4391).
- A future still pending when the wait's loop sees the stop is cancelled and the call ends
  with `Interrupted`, as the visitor cancels the futures of a stopped evaluation
  (lib/concurrent/AbstractQueueVisitor.java:599-605, :652-658). Java's run would have returned
  null before; that and the listener on a pending future (`registerExternalDeps`) come with
  stage 0b-3.
- No product function calls `depend_on_future` (section 3); the shared action's wait is
  blaze_sky_exec's.

**Tests** (crates/blaze_skyframe/src/tests/abort_wake_test.rs). Two of A-4's tests change their
expected outcome and name, and one is new:

| Test | Tree (before), measured | Staged, measured |
|---|---|---|
| `a_future_completed_after_the_abort_is_an_external_dep_with_values_missing` (was `..._ends_the_wait_with_interrupted`) | fails at :283: `(false, false)`, not `(Ok, values missing)` | passes |
| `a_future_completed_after_the_visitor_blocks_new_actions_is_an_external_dep_with_values_missing` (likewise) | fails at :350: `(false, false)` | passes |
| `a_parent_whose_future_completed_after_the_abort_is_a_candidate_of_error_bubbling` (new) | fails at :497: "error bubbling did not reach the parent" | passes |
| the other three tests of A-4 | pass | pass |

The new test is the bubbling judge of section 3: the parent registers the key in error without
waiting for it (`lookup_deferring`), then depends on a future completed when the error is
committed. Before A-4b the parent was abandoned and bubbling stopped at the root in error
(evaluator.rs:7995-8015, which counts only parents awaiting their deps); with A-4b it reaches
the parent, as Java's bubbling does through the reverse deps the error had at its commit
(ParallelEvaluator.java:305-323).

Runs, both held back (nothing landed), against the tree after the A-15 mark (`evaluator.rs`
`2f73e037…`, `environment.rs` `9d62e904…`):
- tree side, only the test file swapped in: check clean; `abort_wake_test` 3 passed, 3 failed.
  Log `~/.cache/blaze/work/try-swap-test/20261223-093849-2296393.log`.
- staged: check clean; whole `blaze_skyframe` lib in one process, `--test-threads=4`: 765
  passed, 0 failed, 19 ignored (764 plus the new test). Log
  `~/.cache/blaze/work/try-swap-test/20261223-095325-2882984.log`. The three
  `parallel_evaluator_test::depend_on_future_*` tests pass.
