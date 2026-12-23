# Review: engine and execution, checkpoint 58d (re-check of the five conditions of 58c)

Role: engine and execution reviewer (Fable 5.2, read-only), the role that wrote
`docs/reviews/2026-12-23-engine-exec-58c.md` (PASS at `5ddb36c9`, five conditions).
Commit read: `678f764df2e380e86332ab05b8c400bf3a7f0cd9` (checkpoint 58d). Previous commit of
this role: `5ddb36c915a6c05a4366684dc0898af2a90f3413`. Written 2026-12-23, 11:32 MST (from
`date` at 11:32:29; not re-read after). The review began at 11:24:49 (from `date`).

Everything below was read with `git show 678f764d:<path>`, `git diff 5ddb36c9 678f764d` and
`git grep` on the commit, never from the working tree. (Copies of nine files of the commit,
made with `git show`, are in my session scratchpad for reading by line number.) Nothing was
run: no Cargo, no oracle, no Bazel, no Blaze, no network, no subagent, no git index command.
Test and probe results quoted are the owners', read from their logs; I did not produce them. I
edited nothing except this file.

Ranking rule applied (the user's decision of 2026-12-22): a difference in console text, order or
format alone is listed and does not block; wrong behaviour and unported paths under another name
do.

## Verdict in short

**STOP**, bound to `678f764d`. One blocking finding:

- **B-4, second half** (S2, masked; condition 1 of 58c). The code at the commit is as at
  `5ddb36c9`, and no decision of the user on it is recorded in `docs/decisions.md`. The
  condition said that this state blocks at this checkpoint, and I hold to it (part A).

Everything else I was asked to re-check is met, and I found nothing else that blocks:

- **Condition 2 (A-15): met.** Fixed at the commit, with tests shown failing before.
- **Condition 3 (A-4b, B-6): met.** Both landed, each with tests shown failing before.
- **Condition 4 (A-10 and the gate): holds.**
- **Condition 5 (the two tests N-1 and F-1): met.**
- The rest of the range in my area: no S1, one S2 that the owner already knows (K-1), two S3,
  six S4.

The STOP is lifted by B-4 alone: the step lands, or the user's decision is recorded. The same
role re-checks that; nothing else of this report has to change for it.

## Counts

| Rank | New in this report | Carried, still open |
|---|---|---|
| S1 | 0 | 0 |
| S2 | 1 (K-1, known to its owner since 11:04) | 2 (B-4 second half, **blocking**; the timing deviation of A-4, listed) |
| S3 | 2 (K-2; the restartable half of A-4b, as recorded) | 1 (A-10, a standing rule) |
| S4 | 6 (listed) | 0 |

Closed at this commit: A-15, A-4b (the blocking mode), B-6, N-1, F-1.

Known failing by root's list, not mine and not re-checked:
`skymeld_parallelism_test::many_top_level_targets_keep_the_jobs_parallel_at_overlap_0`. The
guard and upstream-suite chain on this commit's binary was running while I read; I did not wait
for it and it is not part of this verdict.

## Part A. Condition 1: the second half of B-4. Not met. Blocking

**The code.** `crates/blaze_sky_exec/src/skyframe_action_executor.rs` at the commit:
`invocation_retries_enabled()` (:1482-1486) and `rewinding_enabled()` (:1499-1503) read the
remote lost-inputs policy (`lost_inputs_policy`, :763, set by `with_lost_inputs_policy`, :1119).
Java reads the options in `prepareForExecution` (`SkyframeActionExecutor.java:355-357`:
`buildRequestOptions.rewindLostInputs` and
`ExecutionOptions.remoteRetryOnTransientCacheError > 0`). The range changes this file in other
places only (the shared action's wait, the progress events, three call sites); the two
functions are unchanged from `5ddb36c9`.

**The record.** `docs/decisions.md` at the commit says "B-4 is with the user, unanswered" in
every entry since 58c (:6834-6835, :6920, :6984, :7025, :7064). There is no decision of the
user. (Outside the commit, for the fact only: the file at `HEAD` and in the working tree says
the same at 11:32.)

**Still masked.** The policy's two fields are set from the same two options when the remote
module builds it (`crates/blaze_runtime/src/commands/build_remote.rs:949-951`); without a policy
both read false. The policy's two product setters are `execution_tool.rs:1437` and
`action_execution_function.rs:2240`, both from the remote configuration. I know no producer of
lost inputs without the remote module. So no wrong output today: S2, not S1.

**Why it blocks.** Condition 1 of 58c reads: the step lands, "or the user's decision on it is
recorded"; "an open B-4 without either blocks". It was the third carry then; this is the
fourth. Root states as fact that the execution owner's staged step was refused by that
session's permission check, that root does not run a step for a refused session, and that the
question has been put to the user without an answer. I take that as the reason, and it is not
either of the two things the condition names. I do not weaken my own condition because the
obstacle is one of process: a masked deviation that nobody can land is exactly what the
carry limit was for. Who runs the step, and how, is root's and the user's matter and not
mine; the condition is met by the code at a commit or by the user's recorded decision
(including a decision to leave it as it is, with the reason).

## Part B. Condition 2: A-15. Met

**What landed.** `crates/blaze_skyframe/src/evaluator.rs` at the commit has sha256
`1670eff8…` and `tests/stall_gate_test.rs` `05a6a8a5…`; both equal the owner's staged files
(`~/.cache/blaze/work/i3/a15/edit/`, compared by sum, with the two other test files of the
step). The owner's notes (`i3/a15/reviewer-notes.md`, sha256 `504d3190…`, the sum root named)
were read whole.

**The code against the Java** (`ParallelEvaluator.java:138-158`,
`NodeEntryVisitor.java:233-262`):

- `submit_stalled_root` (`evaluator.rs:3140-3183`) now takes Java's step for a root on the
  evaluating thread: the node is made, the null reverse dep is added
  (`add_reverse_dep_and_check_if_done(None)`, :3144; Java :145), and the three answers are
  Java's three cases:
  - `Done` (:3146-3155): no task; the progress receiver is told if the root was done before
    the evaluation (Java :150-155).
  - `AlreadyEvaluating` (:3156-3159): nothing (Java :157-158).
  - `NeedsScheduling` (:3160-3181): the enqueue's bookkeeping (`enqueue_progress`, :4202-4211:
    `enqueue_after_error` and no task when new evaluations are prevented, else `enqueueing`;
    Java :234-240), then the counted task with the stall flag (Java :255-258).
- Both callers pass through it: `evaluate_roots` (:2903-2914, :2946-2948) and
  `enqueue_roots_one_task_each` (:2992-2994, :3016-3018).
- The blocking engine's own part (marked PORT, :3161-3164): the root is claimed and left
  unstarted under the lock that answered, as a dep scheduled by a registration is
  (`schedule_child_under_lock`, :4660-4676; `register_done_deps`, :6016-6022). A thread that
  needs the root first takes the claim (`eval_dep_step`, :3952-3961; `eval_undone_dep`,
  :6177-6182); the held task then finds no claim to take (:3175-3178). This is the form the
  engine already has for a stalled dep, not a new one.
- Both consequences of the finding are gone: a done stallable root is reported at once, and a
  root whose task is dropped is in flight with its null reverse dep, so the next evaluation
  deletes it (`get_and_clear_inflight_keys`, :1440;
  `AbstractInMemoryMemoizingEvaluator.java:131-134`).

**The owner's two notes.** (a) A thread that needs the root while new evaluations are
prevented or the visitor blocks new actions computes nothing and reads it aborted
(`compute_claimed_now`, :5044-5059); in Java the requester finds it in flight and its runnable
never starts: missing in both. I agree. (b) Who reads a dropped root's in-flight state: the
result and the cycle check of the same evaluation, and the deletion at the next one. I checked
the claim "no crate outside `blaze_skyframe` reads reverse deps" only by the owner's word.

**The tests can fail.** The owner's red run (`ts.out`; log
`try-swap-test/20261223-102741-1274789.log`): 29 passed, 2 failed, at
`stall_gate_test.rs:1768` ("was not reported") and :1809 ("was not deleted at the next
evaluation"), which are the two assertions of the two new tests. Landing: 769 passed, 0 failed,
18 ignored (`20261223-110134-2618523.log`). The third new test is a guard and says so. The
expectations are stated from the Java lines above, not taken from Blaze.

**One un-ignore in the step.** `memoizing_evaluator_test::dirty_and_changed_value_is_changed`
(`MemoizingEvaluatorTest.java:3478`) lost its `#[ignore]`: its reason (sequential invalidation)
was stale, as `invalidation.rs` runs its visitors on a fork-join executor since 57l. Ignored
went from 19 to 18 with it; it passed in the landing run.

## Part C. Condition 3: A-4b and B-6. Met

### A-4b (`depend_on_future` after a stop)

- **`Environment::depend_on_future`** (`environment.rs:622-693`). After the wait, a future that
  completed after an interrupt ends the call with `Interrupted` (:663-665); after a failure, or
  while the visitor blocks new actions, the future is recorded as an external dep and the call
  returns `Ok` (:685-691), which is Java's call (`AbstractSkyFunctionEnvironment.java:106-114`);
  `values_missing()` reads the external deps (:428-432; Java :101-103).
- **`Run::resolve`** (`evaluator.rs:6500`, :6829-6871). On the null path, after the child-error
  path (Java :625-685 comes first, and so it does here, :6721-6810) and the registration of the
  run's deps (Java :696): `add_external_dep` (Java :722-724), then what `registerExternalDeps`
  does for complete futures (`NodeEntryVisitor.java:161-169`): the node is signalled with its
  own version and, if that makes it ready, the enqueue, of which only the bookkeeping is left
  (Java :234-240; the task itself never runs, `AbstractQueueVisitor.java:429-433`). The node
  ends in flight, awaiting its deps. The "no dependencies were requested" check is passed over,
  as Java's `externalDeps == null` there (:703).
- **The tests can fail.** `try-swap-test/20261223-093849-2296393.log` (the test file alone on
  the tree before): 3 passed, 3 failed, at `abort_wake_test.rs:283`, :350 and :497, the three
  places erratum 15 section 6 names. Staged: 765 passed, 0 failed, 19 ignored
  (`20261223-095325-2882984.log`). The new test's expectation (bubbling reaches the parent) is
  argued from `ParallelEvaluator.java:290-345` and the registration lines above.
- **It landed before 0b-3**, as the condition asked: the three ported JUnit tests that need
  the restart form keep their `#[ignore]`, now naming stage 0b-3.
- **Left, marked at the site (S3, recorded).** A restartable function keeps the A-4 form
  (`Err(Interrupted)`, `environment.rs:677-688`) until stage 0b-3, and a future still pending
  when the loop sees the stop is cancelled. Neither is reachable from the product: the gate
  holds (part E) and no product function calls `depend_on_future`.
- **The timing deviation of A-4** (S2, carried, listed) stands as erratum 15 section 4 states
  it. The section now names the side effects that are not events (58c's B-S4-2): closed.

### B-6 (the shared action's wait)

- `skyframe_action_executor.rs:1986-2035`. Whether the primary is done is read once (:1986;
  Java reads `state.isDone()` once, `ActionExecutionState.java:108`). A copy that waited goes
  on only where Java's restart would run: `restarted && env.new_evaluations_prevented()` ends
  it with `Interrupted` (:2033-2035), which `resolve` turns into an abandoned node unless the
  evaluation was interrupted (`evaluator.rs:6508-6520`). A copy that found the primary done
  did not wait and goes on, as Java's first run does (:128-130). This is the caller of
  `new_evaluations_prevented` (`environment.rs:525-529`) that 58c's acc1 waited for.
- **Its test:** `crates/blaze_sky_exec/tests/shared_action_after_stop_test.rs` (read: the
  header, the stop window, the test body :658-749). Red on the tree before
  (`20261223-083159-844121.log`: failed at :743, "the copy went on with the primary's result
  after the stop"), green at the landing (`20261223-091122-277817.log`). The expectation (no
  `SharedActionEvent` after the stop) is argued from `ActionExecutionState.java:115-139` and
  the two engine cites.

## Part D. Condition 5: the two tests. Met

- **N-1.** `crates/blaze_buildtool_testing/tests/transition_conversion_across_commands_test.rs`
  (read whole): two commands of one server with a kept graph; the second reads the same
  transition object from the kept `.bzl` value and the same conversion (`Arc::ptr_eq` against
  a weak handle from the first), with the object's heap alive. It is what the condition asked
  for. It has no red run and says why (decision of 10:08, point 8: no tree exists in which it
  fails). The owner's run: 1 passed (`20261223-105232-2169225.log`). The test cannot tell that
  the second command *used* the slot's value and not a fresh conversion beside it; that is
  covered by the shape (58c part A: the conversion is reached only through the slot), not by
  this test.
- **F-1.** `bazel_output_service_integration_test.rs`: the PORT line is gone, and the header
  names the oracle record (`~/.cache/blaze/work/remote-9/ofs-probe/oracle-1223`). I read the
  record's `log/requests.jsonl` (69 lines) against the new assertions (:528-531, :549-552,
  :579-582): for one genrule output the record has, in step `build`, one BatchStat path and one
  FinalizeArtifacts entry; in `nothing`, one BatchStat path and no FinalizeArtifacts entry; in
  `cached`, one StageArtifacts entry, one BatchStat path and one FinalizeArtifacts entry. The
  assertions say the same. The status files are left out, with the reason. The owner's run:
  1 passed (`20261223-101930-873230.log`). The record's `edit`, `fail` and `interrupt` steps
  have no counterpart in the test; listed, not a finding.

## Part E. Condition 4: A-10 and the gate. Holds

`git grep` on the commit: `unported!(`, `unimplemented!(`, `todo!(` have no hit in any `.rs`
file under `crates/` (two `DESIGN.md` files only). `.restartable(` is called only in
`crates/blaze_skyframe/src/tests/` (three files) besides one doc line of `evaluator.rs`. In the
lines the range adds to the sources of my area (`blaze_skyframe`, `blaze_exec/src`,
`blaze_sky_exec/src`, `blaze_buildtool/src`) there is no `unreachable!`, `panic!` or "not
supported" text outside test code (one `panic!` in a test fake). A-10: nothing to report; the
new kind chosen at `evaluator.rs:6865-6869` keeps `InCycle` for a real dep in a cycle only.

## Part F. The rest of the range in my area

`git diff --stat 5ddb36c9 678f764d` over the five crates: 42 files, 3024 lines added.
`crates/blaze_util/src/concurrent` has no change in the range.

### Read whole, and matching the Java they cite

- **`differencer.rs`**: line cites only. I checked all of them against
  `Differencer.java`, `ImmutableDiff.java` and `SequencedRecordingDifferencer.java`; each now
  names the line of its declaration.
- **`Evaluator::get_recorded_diff_for_testing`** (`evaluator.rs:1715-1727`): a testing seam
  (`cfg(any(test, feature = "testing"))`; the feature is turned on only by
  `blaze_sky_top`'s own `testing` feature and dev-dependencies). It takes the differencer's
  diff as Java's helper does (`SequencedSkyframeExecutor.java:239`,
  `SequencedRecordingDifferencer.java:41`).
- **The kept action's input discovery** (`action_execution_function.rs:856-869`, the trait
  default `action_execution.rs:564`, the override `blaze_rules/src/cpp/cpp_compile_action.rs:2719`):
  `prepareInputDiscovery` once per state before the first discovery, as
  `ActionExecutionFunction.java:730-734`, `Action.java:176`, `CppCompileAction.java:651-655`.
  The removed PORT note ("actions are created fresh for each build") was wrong for a kept
  graph; the new test shows the old behaviour failing by its own account (I found no red-run
  log and did not look further). Passed at `20261223-110919-3743408.log`.
- **The resource reset** (`execution_tool.rs:1888`, :1892, :1976, :1980): before and after the
  evaluation, as `SkyframeExecutor.java:1946`, :1968 and :2043, :2047; the merged path resets
  in `blaze_sky_top/src/skyframe_build_view.rs:1688`, :1858 (`SkyframeBuildView.java:726`,
  :824; not read beyond the two call lines). The removed PORT note ("holds no resources between
  evaluations") was a reasoned skip of a Java call; it is now the call.
- **Progress events** (`blaze_exec`: `action_progress_event.rs`, `spawn_progress_event.rs`,
  `spawn_runner.rs`, `abstract_spawn_strategy.rs:468-488`, `action_execution_context.rs`;
  `blaze_sky_exec`: `skyframe_action_executor.rs:5662-5688`, :5757-5773, `events.rs`):
  `SpawnProgressEvent.postTo` posts an `ActionProgressEvent`
  (`SpawnProgressEvent.java:43-45`); `report`'s early return for an action without a primary
  output is kept for the owned reporter (`AbstractSpawnStrategy.java:368-382`). The second
  argument of `prefetch_files`, `finalize_action` and `update_context` (the action itself
  beside its metadata snapshot) is a seam of the port, marked PORT at each site.
- **`json_reader.rs`** (rewritten, 1317 lines; read: the header, the error type, the public
  calls :380-470; skimmed the rest). Its expected behaviour is not taken from Blaze: the probe
  test (`tests/json_reader_gson_probe_test.rs`, read whole) compares the port, case by case,
  with the output of Bazel's own bundled library on the oracle's JDK
  (`tests/data/gson_lenient_probe/`, 67 result lines; `scripts/exec/gson-lenient-probe`). The
  owner's run: 1 passed (`20261223-092928-979551.log`). The two effects of the library's
  buffer size that the port does not reproduce are named in the header. I did not compare the
  port with the library's code line by line.
- **`analysis_failure_test_summary_test.rs`** (read whole): a Blaze-only test whose expectation
  is argued from `AggregatingTestListener.java:163-168`, :217-220; its header says the oracle
  probe shows no difference either way. `test_command_support.rs`: a comment.

### K-1 (S2, known to its owner; first listed by this role)

The recreate path for a dep entry that was dropped from the graph is missing:
`AbstractParallelEvaluator.getOrRecreateDepEntry` (`AbstractParallelEvaluator.java:1044`,
:1077-1091) notes `ALREADY_DECLARED_CHILD_MISSING` and creates the node again; my grep of
`crates/blaze_skyframe/src` at the commit finds no port of it. Node dropping is in the product
(`crates/blaze_sky_top/src/skyframe_progress_receiver.rs:205` `remove_if_done`, since 58a), and
both receivers tolerate the inconsistency. The gap is not marked in the code, and the note at
`environment.rs:306-307` still says that a missing dep "cannot happen" because dropped nodes
are "not ported", which is no longer true. By reading of the blocking path only: a pending dep
keeps its node (`register_done_deps_noting_undone`, `evaluator.rs:5987`), so the registration
reaches the detached node, finds it done and the parent commits; Java would re-evaluate the
dropped dep and run the parent again. I found no wrong output in that, which is why it is S2
and does not block here; I did not trace a dirty parent whose old dep was dropped
(`evaluator.rs:3796-3802` fails there with a check text) nor the restartable mode. The engine
owner found it at 11:04 and ports it next; condition 2 below.

### K-2 (S3, recorded with its owner)

`InMemoryMemoizingEvaluator.java:191` (`checkState(TestType.isInTest())` on the transformer
hook) is not ported: `Evaluator::inject_graph_listener_for_testing`
(`graph_listener.rs:258-260`) has no such check. No code outside tests calls the hook (my grep
on the commit). Recorded in `docs/decisions.md` (:7040-7041, the ruling of 10:44) as asked of
the engine owner; not marked in the code.

### Listed (S4)

- **D-S4-1.** Seven new Blaze-only tests do not carry the `blaze_only_` prefix: three in
  `stall_gate_test.rs`, three in `abort_wake_test.rs` (two renamed, one new), and
  `shared_copy_woken_after_the_stop_does_not_go_on` (whose file header calls it a Blaze-only
  test). The two engine files have never used the prefix; the other new tests of the range do.
- **D-S4-2.** `crates/blaze_skyframe/src/lib.rs:499` cites `dump.rs:548`; the call is at :552
  at the commit.
- **D-S4-3.** The marker on `evaluate_build_driver_keys` (`execution_tool.rs:1856`) cites
  `SkyframeExecutor.java:2170`; at the pin the method is at :2477. Older than the range.
- **D-S4-4.** Erratum 15 section 6 cites `evaluator.rs:6455` and :6784-6817; after the A-15
  step the lines are :6500 and :6829-6871. The section says its cites are of the A-4b files.
- **D-S4-5.** The owned reporter and `post_progress` post for the context's action
  (`skyframe_action_executor.rs:5757-5769`), where Java's `report` names
  `spawn.getResourceOwner()` (`AbstractSpawnStrategy.java:369`). The same action in every
  product context I know.
- **D-S4-6.** `environment.rs:306-307`: the stale note of K-1, counted here for its wording.

## What I read, skimmed, and did not read

- **Read whole:** the diff of `blaze_skyframe` (sources and the three test files), of
  `blaze_sky_exec/src`, of `blaze_buildtool`, and of `blaze_exec/src/actions` and
  `blaze_exec/src/exec`; `evaluator.rs` at the commit :2843-3183, :3660-4000, :4193-4300,
  :4653-4700, :4787-5097, :5890-6040, :6137-6210, :6481-6911; `environment.rs` :296-372,
  :422-432, :482-693; `skyframe_action_executor.rs` :1476-1503, :1920-2064; the two new test
  files of `blaze_buildtool_testing` and the diff of the third; the probe test; the oracle
  record's request log; the owner's A-15 notes; the 58c report; the diff of erratum 15;
  `docs/decisions.md` :6826-6840, :6885-6925, :6970-7064.
- **Skimmed:** `json_reader.rs` beyond the parts named; `shared_action_after_stop_test.rs`
  :75-657 (the fixture); the test hunks of `blaze_exec/tests` (three-line additions of the new
  trait method, read in two files); the run logs (result lines and failure lines only).
- **Not read:** the working tree; the other crates of the commit (the profiler lanes, the
  remote module's download progress and its listener, the build-event transport, the package
  factory, the include parser, the survey's comment steps); `timestamp_granularity_monitor.rs`
  (one call site of mine passes its new argument); `blaze-build-replay.rs` beyond its one line;
  `docs/STATUS.md`; `PORTING.md` again (no finding of this report rests on a section of it).
- **Not settled by reading:** whether `json_reader.rs`, written from the bundled library's
  bytecode, meets the project's rule on third-party text. That is the JDK-text reviewer's
  range; I looked for a handful of phrases of the library's source in its comments and found
  none, which is a spot check and no more. Also K-1's two untraced paths (above), and the
  owner's "no reader of reverse deps outside the engine" (part B).

## State of the five conditions of 58c

1. **B-4, second half:** not met; unchanged at the commit; no decision of the user recorded.
   **Blocking.**
2. **A-15:** met (fixed; tests red before, green after).
3. **A-4b before 0b-3, and B-6 with its test:** met.
4. **A-10 and the gate:** hold.
5. **The two tests (N-1, F-1):** met.

## Verdict

**STOP**, bound to `678f764df2e380e86332ab05b8c400bf3a7f0cd9`.

Blocking finding: **B-4, second half** (`skyframe_action_executor.rs:1482-1503` against
`SkyframeActionExecutor.java:355-357`), S2, open for the fourth checkpoint, with neither the
step nor the user's decision.

Conditions (this role reads the next checkpoint against them):

1. **B-4, second half** lands, or the user's decision on it is recorded in
   `docs/decisions.md`. Either lifts this STOP; the re-check is of that and of what changed.
2. **K-1:** the recreate path (`AbstractParallelEvaluator.java:1044`, :1077-1091) is ported
   with a test from the Java's tests where one exists, and the note at `environment.rs:306-307`
   is corrected. Open and unmarked at the next checkpoint, it is ranked again with the dirty
   path traced.
3. **K-2** is ported or marked at `graph_listener.rs:258`.
4. The restartable half of A-4b comes with stage 0b-3, as its PORT note says.
5. The standing rule **A-10** and the gate continue.
