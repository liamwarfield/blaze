# Review: blaze_sky_top step si1, the interrupted sync (staged diff)

Reviewer (Fable, read-only), 2026-12-24, started 04:23 MST, written 04:29 MST.
Tree HEAD while reading: 147507b9 (working tree; the four base files match the sums below).

## Verdict

**PASS**, bound to:

| File | sha256 |
|---|---|
| si1.diff (669 lines) | ebb51d3798a2ff687759c9100bb9b0da337f2a69763a83d39b06b782de635e42 |
| out/skyframe_executor.rs | d48ebea23d631e31933c7bcbce2d014842075baa1f53a486ace3bca3d3d9201d |
| out/incremental.rs | 82d4c47f2dc3963df6190b05b14d543206d863a73296270ae40c0e039f3bc524 |
| out/build_view_test_case.rs | 8736c08f249f139d82895610643da271250b864f31d2b41af1633a3e86fc7814 |
| out/mod.rs | 95588b10b0baf19ab2094dde83ed8db79177ac52b3347b4408967d57488d7456 |
| out/sync_interrupted_test.rs | b93f823c584ff1b7d59c54af9f31a921d044545f466c96b7c9b808e69499b929 |

No blocking finding. Eleven non-blocking items (N-1 to N-11). Nothing was compiled or run, by
the author or by me; the verdict is on the reading only.

Checked first:
- The diff sum matches the one given.
- The four tree bases have the sums the account names (867e132c, e9bc0c80, eced4e4e, 2855fe7e).
- The changed lines of `diff -u <tree> <out>` over the five files are the same as the changed
  lines of si1.diff (same sha256 of the `+`/`-` lines), so the staged outputs are the tree plus
  this diff and nothing else.
- The diff adds no `// Java:` line.

Java cites are `com/google/devtools/build/lib/skyframe/SkyframeExecutor.java` unless named.
Rust line numbers are in the staged `out/` files.

## 1. Return points against the Java control flow

One correction to the frame first. `handleDiffs` is not called inside
`SkyframeExecutor.syncPackageLoading` (:3035-3069, which declares only `AbruptExitException`). It
is called by `SequencedSkyframeExecutor.sync` (SequencedSkyframeExecutor.java:306), after
`super.sync` (:294-304) has returned, so after `syncPackageLoading` (:3000) and after the
`lastAnalysisDiscarded` block (:3012-3016). The exception leaves `handleDiffs` (:3774-3776), then
`SequencedSkyframeExecutor.sync` (:272), then `CommandEnvironment.syncPackageLoading`
(CommandEnvironment.java:851-875), then the dispatcher's catch (BlazeCommandDispatcher.java:651-656).
The Rust order agrees with this: locator, deleted packages, transient errors and the
dropped-analysis block (incremental.rs:1484-1546) all run before `handle_diffs` (:1553) and are
not affected by the early exit. Only comments name the wrong method (N-6).

| Exit | Java runs | Java skips | Staged Rust | Agrees |
|---|---|---|---|---|
| Ignored-subdirectories evaluation interrupted | retried under `callUninterruptibly` (:2260-2279, called at :3789-3790); no exit | nothing | `call_uninterruptibly_on` (incremental.rs:1872-1875); `get_diffs` no longer returns `None` | yes |
| `getDiff` stat failure (:3935) | nothing more | `handleChangedFiles`, `markProcessed` (:3937), the notification, the missing-diff part, :3861-3863 | `(evaluator, false)` at :1786; caller skips the environment and `sync_executor` | yes |
| Complete-diff Skyfocus refusal (:3933 → :4136) | `logDiffInfo` (:4130) | :4138-4145, `markProcessed`, the rest | `handle_changed_files` returns false after `log_diff_info` (:1963-1980); `(evaluator, false)` at :1797 | yes |
| `applyInvalidation` interrupted (:3975 → :4107) | the `finally` at :3855-3859 | the graph scan, :4044, :4082-4085, :3861-3863 | flag set, `(evaluator, false)` at :2131-2134; the notification is cancelled at :1831-1833; entries not marked (:1838) | yes |
| Graph-scan refusal, first scan (:4037 → :4136) | :4032-4035 (extra keys invalidated), `logDiffInfo`, the `finally` | :4044 (`setExternalFilesKnowledge`), :4082-4085, :3861-3863 | `evaluator.invalidate(extra)` at :2225 stays before the refusal; return at :2240 is before :2245; entries not marked | yes |
| Graph-scan refusal, external-other scan (:4079 → :4136) | the `finally` | :4082-4085, :3861-3863 | return at :2300; entries not marked | yes |
| Normal end | :4082-4085, :3861-3863 | nothing | `(evaluator, true)`; entries marked at :1838-1844; environment injected by the caller | yes |

Looked for a statement Java runs on an early exit that the Rust now skips: found none.
Looked for the reverse: two small ones, both older than this diff and both about the profile
only (N-7).

Callers:
- Reuse path (incremental.rs:1561-1566). Not completed: no environment injection, no
  `sync_executor`. Java does not reach :3861-3862. `sync_executor` only records
  `last_top_level_build_options` (:1605-1607), which describes an analysed build; a failed sync
  has none. `previous_*` stay, so the next sync injects against the same set. Correct.
- New-graph path (:1251-1263). Not completed: the previous environments are emptied and nothing is
  injected. The graph then holds no environment node and the next sync, on the reuse path, injects
  every variable and invalidates none. That is the graph Java ends with. The comment's reason is
  slightly off (N-8), and the `isCleanBuild` PORT note is honest (N-9).
- `sync` can no longer return `None`, so the `fallback` builder at :1282 and the `None` arm at
  :1302-1307 are dead (N-10).

## 2. The graph that is handed back

What Java's evaluator holds after the exception (AbstractInMemoryMemoizingEvaluator.java):
- the diff was taken from the differencer and moved into `valuesToInject` / `valuesToDirty`
  (:141-148) before the invalidators ran;
- `performInvalidation` (:481-493) replaces each set only after its invalidator returned, and the
  invalidators keep their pending keys in their own state;
- `injectValues` (:151) was not reached;
- the `finally` (:188-193) advanced `lastGraphVersion` and cleared the evaluating state.

The Rust evaluator, read at blaze_skyframe/src/evaluator.rs in the tree:
- :1475-1489 moves the diff into `values_to_inject` / `values_to_dirty` first;
- :1513-1515 returns `Err(Interrupted)` before `inject_values` (:1516);
- the `Finally` guard (:1434-1444) advances `last_graph_version` and clears `evaluating`;
- `evaluate` (:1409-1412) clears the thread's interrupt status and the evaluator's flag on `Err`;
- `invalidating_thread` is cleared by its guard (:1501-1507).

So the evaluator given to `put_back` has: no evaluation running, both interrupt marks clear, the
values to inject and the invalidator's pending keys kept. The next command's `build_reusing`
(evaluator.rs:1118-1142) carries `incremental` (the differencer, the pending sets, both
invalidator states) into the new evaluator and gives it a new, clear interrupt flag (:1148). The
first evaluation of that command (the ignored subdirectories') enters the block at :1478 because
`values_to_inject` is not empty, and applies everything. This is Java's state. The hand-back is
sound.

The diff awareness is consistent with it: a complete diff was marked processed at
incremental.rs:1799-1801 only after `handle_changed_files` gave it to the differencer
(Java :3933-3937), and the entries without diff information stay unmarked (Java :4082-4085).

`put_back` itself is the call the two refusals already use (skyframe_executor.rs:1117, :1128,
new :1141). One side effect of that shared call is listed as N-3.

## 3. `call_uninterruptibly_on`

Definition: skyframe_executor.rs:3831-3858 in the tree (unchanged by the diff). Java:
`Uninterruptibles.callUninterruptibly` (concurrent/Uninterruptibles.java:30-45), used at
:2267.

- Java calls until the callable returns, and interrupts the thread afterwards if the callable
  threw `InterruptedException` at least once. A pending interrupt the callable never noticed
  simply stays pending. Either way the thread is interrupted when the helper returns.
- Rust takes the thread's status and the evaluator's flag before each try, runs the call with
  both clear, and afterwards sets both again if either was set or the call returned
  `Err(Interrupted)`.
- The end state is the same: result returned, thread interrupted. Rust never lets the evaluation
  see the pending interrupt, where Java lets it throw once and repeats it; no state differs
  after the helper returns, because Java's repeated evaluation applies what the first one left.
- The evaluator's flag is also set afterwards. It is the mirror of the thread's status in this
  engine (evaluator.rs:1493-1497), so `applyInvalidation`'s evaluation sees the interrupt as
  Java's does on the interrupted thread. Correct for this step.

## 4. The three creation errors

- Exclusive: each of the three is recorded at a point that returns at once (incremental.rs:1784-1786,
  :1978-1979 through :1797 / :2240 / :2300, and :2131-2134). The complete-diff exits come before
  `applyInvalidation`, the graph scans after it (Java :3933, :3975, :4037, :4079).
- Order at the creation: Skyfocus (skyframe_executor.rs:1111), DiffStatFailed (:1126),
  SyncInterrupted (:1140). Since at most one is set, the order cannot change a result.
- No stale flag: `sync_interrupted` has one writer (incremental.rs:2131) and one reader
  (skyframe_executor.rs:1140). `build_evaluator` has one caller in the workspace
  (skyframe_executor.rs:1075; bare-name grep over `crates/`), and no return lies between that
  call and the three checks. Every sync that can set the flag is followed by the take in the same
  creation.
- Every `!completed` exit has a reason recorded, so the creation never continues over a graph
  whose sync stopped early.

## 5. The two existing refusals

Both now skip the environment injection and `sync_executor`, and a graph-scan refusal no longer
marks the entries without diff information. Each is what Java does: :3861-3862 and :4082-4085
are not reached when `handleChangedFiles` (:4136) or `getDiff` (:3935) throws. The old marking
was a real fault for a diff awareness with a baseline (the refused command's changes would not
be in the next diff); this diff removes it.

## 6. The tests

**Test 1** (`..._fails_creation_and_keeps_graph`). Each assertion follows from Java lines:
`SyncInterrupted` from :4098-4107 and :3776; the text from BlazeCommandDispatcher.java:654; the
clear status from the thrown exception; the kept graph from the absence of any reset on that
path; the new value of b/f.txt from AbstractInMemoryMemoizingEvaluator.java:141-151. It cannot
pass without the code under test: `SyncInterrupted` has one source, a dropped graph fails the
`a/BUILD` identity, and a lost injection fails the `b/f.txt` check, because the harness's diff
awareness reports nothing when nothing is queued (build_view_test_case.rs:500, :566-577), so the
third sync does not stat b/f.txt again. Both file contents differ in size, so the changed value
does not depend on timestamps. See N-5 for the dispatcher's re-interrupt, which belongs to the
runtime arm.

**Test 2** (`..._does_not_take_the_interrupt`). The part about `evaluateSkyKeys` is right
(:3789-3790, :2260-2279). Two limits, N-1 and N-2: the `Ok` of the whole sync rests on Blaze's
graph scan not being interruptible, and the test may pass on a tree without the helper.

**Test 3** (`..._leaves_entries_unprocessed`). The expected list is what Java gives. At the pin
`DiffAwarenessManager.getDiff` (DiffAwarenessManager.java:103-137) calls
`diffAwareness.getDiff(baselineView, newView)` also when the baseline is null (:123-128), and
only `markProcessed` (:212-218) moves the baseline:
- sync 1: view 1, diff asked (null, 1); the missing-diff part ends; marked; baseline 1;
- sync 2: view 2, diff asked (1, 2); the scan's `handleChangedFiles` throws (:4037 → :4136); not
  marked; baseline stays 1;
- sync 3: view 3, diff asked (1, 3).

So `[(None,1), (Some(1),2), (Some(1),3)]`. On the tree today the third would be `(Some(2),3)`,
and without a refusal `expect_err` fails, so the test cannot pass without the change.

Harness: `try_create_executor` and `try_sync_skyframe_executor` are the old bodies with `?`; the
old functions keep their panic text. `incremental_state()` is a plain accessor.

## 7. Markers and comments

- No new marker line; the inner sites cite Java in prose. Correct.
- The enum doc's "BlazeCommandDispatcher.java:654" is right.
- The marker on `handle_diffs` cites :3775; the declaration is :3774. `get_diffs`, a helper, carries
  the same marker. Both are older than this diff (N-11).
- Imprecise comments: N-6, N-8.

## 8. Compile reading (not a finding class)

Names the new test uses were spot-checked and exist with fitting shapes:
`blaze_shell::thread_interrupt::{interrupt_current, interrupted}` (re-export of blaze_util),
`FileStateKey(pub RootedPath)`, `FileStateValue::create(&RootedPath)`, the `DiffAwareness`,
`DiffAwarenessFactory` and `View` trait methods, `SkyfocusServerState.state`,
`SkyfocusState::{enabled, verification_set, disabled()}`, `incremental.skyfocus()`,
`get_existing_value -> Option<SkyValue>`. In incremental.rs the removed `fallback` on the
new-graph path leaves `builder` moved only inside a branch that returns. I saw nothing that
should fail to compile in blaze_sky_top. blaze_runtime does not compile without the
`SyncInterrupted` arm in the exhaustive match at query.rs:432 (known, by design).

## Non-blocking items

- **N-1 (S2, test).** Test 2's `Ok` for the whole sync is not what the Java lines alone give. In
  the harness the missing-diff condition holds (the account says so for test 1), so Java goes on
  to `fsvc.getDirtyKeys` (:4027-4030) with the interrupt pending, and
  `FilesystemValueChecker.getDirtyValues` throws `InterruptedException` when its shutdown is
  interrupted (FilesystemValueChecker.java:726-727); whether it does depends on the scan having
  submitted work. Blaze's scan is not interruptible (the author's own seen-elsewhere row). The
  file's header says every expectation comes from the cited Java lines; for this `Ok` that is
  true only of the evaluation, not of the sync. Recommended: one sentence in the test's doc that
  the sync's `Ok` holds while the scan's interrupt point is not ported, and that the test changes
  with that port.
- **N-2 (S2, test).** Test 2 can pass without `call_uninterruptibly_on` if the invalidator does
  not notice the thread's interrupt while the evaluator's flag is clear (the account says the
  same and claims nothing). There is no held run against the base. Recommended: root decides
  whether a red run of test 2 on the base is wanted before the landing run.
- **N-3 (S2, older route, now a third exit).** `put_back` sets `skyframe_analysis_was_discarded`
  and `last_analysis_discarded` when `handle.analyzed && discard_analysis_cache`
  (incremental.rs:2310-2319), also for a creation that failed in the sync. Java sets them only
  after an analysis (`clearAnalysisCache`, `discardPreExecutionCache`), which a failed sync never
  reaches. Effect: after an interrupted or refused sync under `--discard_analysis_cache`, the
  next command drops analysis values Java would keep. More work, not wrong output. A row for the
  owner.
- **N-4 (S1 by text, other crate, for root's routing).** blaze_runtime info.rs:185-238 has no
  case for `SyncInterrupted`; it falls to the `_` arm (:232-236), which reports the error's own
  text. Java's `info` catches the sync's `InterruptedException` itself and reports
  `interrupted` (InfoCommand.java:196-200), with the dispatcher's sentence only in the exit
  code's message. The account's "no arm is needed there" is true for compiling, not for the
  text. It does not make this step wrong; the query.rs owner's hunk should cover info.rs too.
- **N-5 (note for the query.rs arm).** The dispatcher interrupts the thread again in its catch
  (BlazeCommandDispatcher.java:653) and posts a `NoBuildEvent` (:663-665). The creation returns
  with the status clear, which is right at that level (test 1 asserts it); the re-interrupt is
  the arm's to do.
- **N-6 (S4, comment).** incremental.rs:1562-1564 says Java "leaves syncPackageLoading before
  :3861-3863". `SkyframeExecutor.syncPackageLoading` (:3035) has already returned by then; the
  method left is `SequencedSkyframeExecutor.sync` (SequencedSkyframeExecutor.java:306). The
  account and the earlier answer repeat it.
- **N-7 (S4, profile only, older).** On an early exit Blaze still logs the `handleDiffs` simple
  task (incremental.rs:1245-1250, :1555-1560); Java does not reach
  SequencedSkyframeExecutor.java:307-308.
- **N-8 (S4, comment).** incremental.rs:1252-1255 says Java's previous environments "stay
  empty". They stay as they were: `resetEvaluator` (:1176-1188) does not clear them, so they are
  empty only on the server's first graph. The Rust result is still right (section 1).
- **N-9 (S3, marked).** The `isCleanBuild` PORT note (incremental.rs:1256-1258): after a failed
  sync on a new graph, Blaze's next sync may schedule the diff-check status message that Java,
  with `isCleanBuild` still true (:3832, :3863 not reached), would not. Marked honestly; a
  delayed info line in one rare sequence.
- **N-10 (S4).** `fallback` (incremental.rs:1282) and the `None` arm (:1302-1307) are dead now
  that `sync` always returns `Some`.
- **N-11 (S4, older).** The `:3775` markers on `handle_diffs` and `get_diffs` (declaration :3774;
  `get_diffs` is a helper).

Two observations outside the diff, for root:
- The account's closing note says nothing clears a kept evaluator's interrupt flag at command
  start. `build_reusing` gives the next command's evaluator a new, clear flag
  (blaze_skyframe evaluator.rs:1148), so I could not confirm the premise for the reuse path. It
  does not affect this step either way.
- evaluator.rs:1513 returns `Err(Interrupted)` when the flag is set even if no invalidator had
  to run (every injected value pruned). Java creates no visitor then (EagerInvalidator.java:63,
  :75) and does not throw. With this step that case becomes `SyncInterrupted` where Java would go
  on to the scan. Engine, not this diff.

## Not checked

- Nothing was compiled or run. The compile reading is a spot check of names, not a type check.
- blaze_skyframe invalidation.rs was not read line by line; that it keeps its pending keys across
  an interrupt rests on its structure (pending sets at :179, :224) and on the ported engine tests
  the answer names, which I did not open.
- Whether something earlier in the executor's creation consumes the pending interrupt in tests 1
  and 2, and whether an enabled Skyfocus state without a frontier is read elsewhere in test 3
  (the account lists both as first-run risks).
- The harness's claim that `applyInvalidation` runs (`check_external_repository_files` with
  `allow_external_repositories`) was taken from the account; test 1 fails rather than passes if
  it is wrong.
- The query.rs arm, the late registration at query.rs:396 and the generator si1.py and check.sh
  were not reviewed.
- JDK behaviour behind `ExecutorUtil.interruptibleShutdown` was not examined beyond Bazel's own
  lines; N-1 is worded with that limit.
