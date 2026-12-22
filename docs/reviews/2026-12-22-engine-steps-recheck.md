# Engine review, re-check of the steps of 2026-12-22 (step 9)

Reviewer: engine reviewer (Fable 5.2), read-only. No Cargo, no build, no probe, no server, no
subagent, no git index command. Report written 2026-12-22, 16:47 MST (from `date`).

**Commit read: `3634468a`** (code of checkpoint 57o, `b02f625e`; `3634468a` adds documents), by
`git show 3634468a:<path>` and
`git diff 62fa38c2..3634468a -- crates/blaze_skyframe PORTING.md docs/not-ported.md docs/decisions.md`.
Rust lines are of `3634468a`. Java paths are relative to
`src/main/java/com/google/devtools/build/` at the pin unless they start with `src/test`.

This re-checks `docs/reviews/2026-12-22-engine-steps.md` (STOP at `62fa38c2`; A-1 and A-2
blocking, A-3 asked for in the same round).

**Verdict: PASS at `3634468a`.** A-1 and A-2 are repaired. A-3 is closed. Nothing of S1 or S2
came in with step 9. Four S4 findings are open (R-1 to R-4); R-2 means A-10 is not closed.

**Nothing was run.** Every statement about a passing test is the owner's: whole `blaze_skyframe`
lib 685 passed, 0 failed, 24 ignored after the step; `blaze_util` `concurrent::` 48 passed, 0
failed. What I checked by reading: the crate has 24 `#[ignore]` at both commits, and the two
touched test files have 14 and 77 `#[test]` (14 and 76 before), which agrees with those counts.

| Rank | Count | Findings |
|---|---|---|
| S1 | 0 | |
| S2 | 0 | |
| S3 | 0 | |
| S4 | 4 | R-1, R-2, R-3, R-4 |
| Listed, not blocking (order, text, format) | 0 new | N2 and the measurement line stand as in the first report |

## Table

| Item | State at `3634468a` |
|---|---|
| A-1 (S2, was blocking) | **Closed.** In bubbling the call records the future and returns; no wait, no cancel; `values_missing()` is true. Normal evaluation is unchanged. The note states the whole difference and the caller rule. The test is a real test of the case. |
| A-2 (S2, was blocking) | **Closed.** New ruling (decisions 15:36), both rows, `environment.rs:105` and `lib.rs:140-143` give the true fact; every statement of the two rows holds at the pin by my own grep. One leftover text: R-1. |
| A-3 (S3) | **Closed.** `:960` names stage 5; `:802` and `:863` name stage 7 and the thread cap; the doc line `:955` is corrected. Root's correction in decisions 15:36 is right. A gap in the plan's own text: R-3. |
| A-5 | Closed (`lib.rs:350-351`, `:358-360`). |
| A-6 | Closed (`evaluator.rs:3762-3768`; the five Java lines it cites are the five `stateCache.invalidate` sites). |
| A-7 | Closed (`evaluator.rs:473`, `:479`; `getExecutor` keeps its `// Java:` line at `:3411`). |
| A-8 | Closed (`lib.rs:137-138`). |
| A-9 | Closed (`environment.rs:507-511`; both cites verified). |
| C-2 | Closed. Same receiver call, same arguments, same continuation as Java. |
| A-10 (`PORTING.md`) | **Not closed: R-2.** Eight "ported" claims, the blocking-form claim, the node-entry claim, `ConcurrentSkyFunctionEnvironment`, key interning and the not-applicable claim hold. Three "absent" claims are untrue: the code is there. |
| New damage in the touched files | None. No test removed, no new `#[ignore]`, no changed assertion, no new `panic!` or `unreachable!`; one `panic!` replaced by the receiver call (C-2). |

## A-1, in detail

- Rust: `environment.rs:519-557`. A done future returns at once (`:523`). In bubbling
  (`bubble_error_info.is_some()`, `:526`) the future is pushed to `external_deps` (`:139`, `None`
  until the first) and the call returns `Ok(())` (`:527-528`). The wait loop below it is reached
  only in normal evaluation and is byte-equal to `62fa38c2`.
- Java: `skyframe/AbstractSkyFunctionEnvironment.java:105-115` (done: return; else make the list
  and add), `:101-103` (`valuesMissing || externalDeps != null`).
- `values_missing()` (`:357-361`) is now Java's expression, plus the Blaze-only term for
  deferred deps that was there before. `external_deps` is written at `:527` only, so the new
  term is true only in bubbling.
- Every reader of `values_missing` in the crate: `into_parts` (`:317`, used at
  `evaluator.rs:3742`, `:3776`, `:4914`; none of them in bubbling), `graph_traversing_helper.rs:44`,
  `:75` (a function's own check, Java-equal in bubbling), and tests. The atomic flag is read
  nowhere else (only stored). So no path of normal evaluation changed.
- Not waited for, not cancelled: bubbling (`evaluator.rs:6383-6419`) drops the function's
  return and the environment; it never calls `into_parts`, and nothing reads `external_deps`.
  Java's `bubbleErrorUp` (`skyframe/ParallelEvaluator.java:290-487`) does not read
  `env.externalDeps` either; `cancelExternalDeps` is `Evaluate.run`'s
  (`AbstractParallelEvaluator.java:802-808`).
- The note (`:493-516`): the caller rule is the second paragraph (go on after the call, return
  `Ok(None)` only if `values_missing()` says so; a return with nothing missing fails with
  "Evaluation of SkyKey failed and no dependencies were requested", which is the check at
  `evaluator.rs:5233-5238`). The blocking form, the cancel with both A-9 cites, and the
  bubbling case are stated. I find no difference it leaves out.
- The test, `parallel_evaluator_test.rs:2627-2664`: the parent's first run asks for a dep in
  error without keep_going, so bubbling re-runs it; there it depends on a future nothing
  completes, before it asks for the dep in error. On the code of `62fa38c2` the wait at that
  call ends only when the future is done or `check_interrupted` fails, which in bubbling needs
  an outside interrupt or a requested dep in error (`:418-430`); neither holds, so the call
  never returns and `within_a_minute` (`:2406-2413`) fails the test after 60 seconds. On the
  new code it returns; the test asserts `values_missing()`, that the bubbling run reached its
  end, an error result, and the future neither done nor cancelled. It is marked
  `PORT: Blaze only` with the review's name. Java has no test of this case.

## A-2, in detail

My grep of the bare names over `src/main` and `src/test` (`*.java`), and of the whole source
tree for files that hold any of them:

| Name | Occurrences at the pin |
|---|---|
| `registerDependencies` | one call, `lib/skyframe/BzlLoadFunction.java:307` (method reference, in `computeInlineCachedData`, `:288`); declaration `skyframe/SkyFunction.java:392`; body `skyframe/SkyFunctionEnvironment.java:1041`; forwarders `lib/skyframe/ProgressEventSuppressingEnvironment.java:118`, `lib/skyframe/StateInformingSkyFunctionEnvironment.java:151`, `skyframe/RecordingSkyFunctionEnvironment.java:171`, `skyframe/WorkerSkyFunctionEnvironment.java:149`; test base `src/test/.../skyframe/AbstractSkyFunctionEnvironmentForTesting.java:74`; three Javadoc mentions |
| `createForInlining` | definition `BzlLoadFunction.java:182`; one caller, `src/test/.../lib/analysis/util/BuildViewTestCase.java:388`; one Javadoc mention |
| `getBzlLoadFunctionForInliningPackageAndWorkspaceNodes` | `lib/skyframe/SkyframeExecutor.java:1009` (returns null), read at `:767`; no override anywhere |
| `computeInline` (of `BzlLoadFunction`) | `:272`; callers `PackageFunction.java:848`, `StarlarkBuiltinsFunction.java:216`, `:246`, and `BzlLoadFunction.java:1238` through `computeInlineCachedData`; each behind `bzlLoadFunctionForInlining != null` (`PackageFunction.java:487`, `:719`, `:777`) or `inliningState != null` (`BzlLoadFunction.java:619`, `:840`) |

Further checks: `BzlLoadFunction`'s constructor is called at `:146` and `:186` only; the
field of `PackageFunction` is set by the constructor (from the builder, fed with the null of
`SkyframeExecutor.java:766-767`, `:828`) and by `setBzlLoadFunctionForInliningForTesting`
(`PackageFunction.java:217`), whose one caller is `BuildViewTestCase.java:399`;
`usesInliningBzlLoadFunction` is overridden by `BuiltinsInjectionTest.java:880` and
`StarlarkIntegrationTest.java:3759` only; `RecordingSkyFunctionEnvironment` is made at
`BzlLoadFunction.java:476` and `:493` only. `BzlCompileFunction.computeInline` and
`StarlarkBuiltinsFunction.computeInline` are other methods of the same name; the rows do not
claim them.

So every statement of the two rows (`docs/not-ported.md:64`, `:65`) and of the decisions entry
of 15:36 holds. The entry rules on the true fact and keeps the first text on record; the rule
"a grep for a Java call is made on the bare method name" is the right repair of the cause.
`environment.rs:105` and `lib.rs:140-143` say what the first report asked for, word for word.

## A-3, in detail

- `:960` carries the first report's text. The doc line `:955` now says the product's
  completion keys become restartable in stage 5.
- `:802`, `:863`: "stage 7 (the blocking engine's thread cap goes)". Stage 7 is the deletion
  stage (`docs/skyframe-restart.md:276`, section 11). It deletes the blocking batch by name
  (`:754-756`: `eval_batch`, `BatchPool`, `BatchCompletion`, `BatchJoinGuard`, `Permits`), and
  the cap's own note says the same stage (`evaluator.rs:195`, `RunBudget`: "blocking engine,
  deleted in stage 7"). No earlier stage removes the cap: both tests set `max_threads: 1`, and
  with one live thread allowed no pool can run four keys at once in any mode. So the reason is
  true. The plan itself does not name `RunBudget` or `max_threads`: R-3.
- Root's correction (decisions 15:36, A-3): `docs/skyframe-restart.md:269` (0b changes no
  product function's mode), `:274` (stage 5: completion functions, `BuildDriverFunction`),
  `:796` (R6-1: stage 5), `:1000-1003` (`TargetCompletionKey`, `AspectCompletionKey`,
  `TestCompletionKey`, `BuildDriverKey`, all stage 5) say what it cites them for. Its last
  sentence is right too: `crates/blaze_buildtool_testing/tests/skymeld_parallelism_test.rs`
  has no `#[ignore]` at the commit, and no file under `crates/` holds the old reason text.

## C-2, in detail

Java (`skyframe/AbstractParallelEvaluator.java:651-664`): if the child's state is not `DONE`,
`getGraphInconsistencyReceiver().noteInconsistencyAndMaybeThrow(skyKey,
ImmutableList.of(childErrorKey), BUILDING_PARENT_FOUND_UNDONE_CHILD)`; the child is not
enqueued; then `:665-682` go on to `preventNewEvaluations()` and the `SchedulerException`.
Rust (`evaluator.rs:5172-5185`): the same call with `key`, a one-element slice of the child
key and `Inconsistency::BuildingParentFoundUndoneChild`, made with no node lock held; then
`:5187-5196` prevent new evaluations and record the failure. The default receiver's text
(`graph_inconsistency_receiver.rs:72`) is Java's (`GraphInconsistencyReceiver.java:37-38`), so
the default behaviour is the old panic's, and a tolerating receiver now goes on as in Java.

## Findings (all S4, none blocking)

### R-1 (S4): one more text still says `registerDependencies` is "dead at the pin"

- Rust: `crates/blaze_skyframe/src/environment.rs:1532-1533` (`:1509` at `62fa38c2`; the first
  report did not list it): "PORT: registerDependencies (MANUALLY_REGISTERED_MARKER) is dead at
  the pin and not ported (docs/not-ported.md), so a declared dep is always a requested one."
- Java: `skyframe/SkyFunctionEnvironment.java:368-372` (the check that only a manually
  registered key may be missing), `:1048`.
- Effect: none on behaviour. The `panic!` under it is Java's check for a tree without the
  method, and its text is Java's. But the comment contradicts the row it points to, and it sits
  at the one place a porter of bzl inlining must change.
- Expected: the words of `:105` ("its one call is `BzlLoadFunction.java:307`, in bzl inlining,
  which is not ported ..."). Why I do not hold the verdict on it: the ruling, the row and the
  three texts the first report named are repaired, and the comment sends its reader to the
  corrected row.
- Same wording, other owners, not in the range: `environment.rs:110` and
  `crates/blaze_sky_loading/src/bzl_load.rs:439-456` say inlining is "never enabled at the pin"
  (true of the product; two Java test classes enable it, as `bzl_load.rs:458` already says).

### R-2 (S4): `PORTING.md` and `lib.rs` list as absent three things the crate has (A-10)

`PORTING.md:159-187` (root's file, from the owner's draft) and its source,
`crates/blaze_skyframe/src/lib.rs:149-152` (unchanged by step 9).

| Claim | What the crate has at the commit |
|---|---|
| "Parallel, interruptible invalidation (`InvalidatingNodeVisitor`, `EagerInvalidator`; stage 0b): invalidation is sequential and runs to completion today" (`PORTING.md:180-181`; `lib.rs:151-152`) | `invalidation.rs` ports both classes (in since checkpoint 57l, `ffc12710`): each visitor runs on a `ForkJoinQuiescingExecutor` with one thread per processor (`:1-8`, `:78-83`, `:354-380`), an interrupt stops a visitation and the pending set keeps the rest (`:173-175`, `:224`, `:380`); `Evaluator::perform_invalidation` returns the interrupt (`evaluator.rs:1309-1317`, `:1452-1474`). Java: `skyframe/InvalidatingNodeVisitor.java:79-103`, `:170-226`. |
| "Absent, with no stage: ... graph statistics (`postLoggingStats`)" (`PORTING.md:182-183`; `lib.rs:149-150`) | `Evaluator::post_logging_stats` (`evaluator.rs:1012-1023`, `// Java: InMemoryMemoizingEvaluator.java:184`), `evaluation_stats.rs` (`EvaluationStats`, `SkyframeGraphStatsEvent`, the counting receiver); used by `blaze_sky_top/src/skyframe_executor.rs:318` and `incremental.rs:845`. |
| "Absent, with no stage: ... Skyfocus" | `Evaluator::skyfocus_supported` (`evaluator.rs:983-984`), the remembered top-level evaluations (`:1255-1261`), `clear_direct_deps_for_skyfocus` (`incremental_in_memory_node_entry.rs:667-670`), `skyfocus_support.rs` (145 lines). Java: `skyframe/AbstractInMemoryMemoizingEvaluator.java:125`, `:238`, `skyframe/IncrementalInMemoryNodeEntry.java:422`. |

- Effect: none on output. The contract tells a porter that three pieces do not exist; one of
  them is listed as waiting for stage 0b.
- Expected: the three lines taken out of "absent" in both files (or narrowed to what is in
  fact missing, with its Java method named). Not a claim "ported" for a stub: the direction is
  the harmless one, which is why it is S4.
- Loose, not a finding: "max transitive source versions" are absent from the environment's
  API, as claimed; the node entry and the differencer carry them as Java's interfaces do
  (`node_entry.rs:337`, `differencer.rs:20`). The mailbox is listed under "present in the node
  entry only"; it is a class of its own without a user outside tests.

Claims checked and holding: `get_state` with both state types (`environment.rs:489`, `:1614`,
`:1623`); the dropper and its receiver (`evaluator.rs:561`, `:570`);
`get_parallel_evaluation_executor` (`environment.rs:468`); `keep_going_predicate`
(`evaluator.rs:493`); `query_dep` (`environment.rs:1371`, a full body);
`EvaluationProgressReceiver` (`progress.rs:17`), `Reset` (`reset.rs:155`, read at
`evaluator.rs:3731`), `EventFilter` (`event_filter.rs:7`, set at `evaluator.rs:825`);
`depend_on_future` as described; the two constants read only by
`abstract_in_memory_node_entry.rs:147`, `:268`, set by no key under `crates/` outside tests;
no `ConcurrentSkyFunctionEnvironment`; no key interning (`lib.rs:462`); no `unported!(`,
`unimplemented!(` or `todo!(` in the crate.

### R-3 (S4): the plan's stage 7 does not name the thread cap, and "erratum 11" is not in `docs/`

- `docs/skyframe-restart.md:753-784`: neither the deletion list nor the check's pattern holds
  `RunBudget`, `max_threads`, `EvaluatorThreads` or `SpareThreadBudget`; the stage-7 check
  would pass with the cap still in the tree. That the cap goes in stage 7 is said only by
  `evaluator.rs:195`.
- `executor_wiring_test.rs:800`, `:861`, `:958` cite "restart plan erratum 11"; no file under
  `docs/` at the commit holds it (STATUS: "drafted").
- The two stage-7 tests set `max_threads`, the field that goes with the cap, so at stage 7
  they are rewritten without it or leave with it; the reason could say which.
- Expected: erratum 11 adds the cap's names to section 11's list and pattern when it lands.
  This is the reviewer of erratum 11's to confirm; it does not reopen A-3.

### R-4 (S4): two doc lines lag the A-1 repair

- `lib.rs:144-145`: "a function waits for its future ... instead of returning and running
  again" lacks "in normal evaluation" (`PORTING.md:168-170` has it).
- `environment.rs:352-356`: the doc of `values_missing` names the deferred deps and not the
  external deps of bubbling.

## What I read, and what I did not

Read in full: the diff named above; `environment.rs:96-575`, `:1166-1195`, `:1340-1400`,
`:1500-1560`; `evaluator.rs:128-215`, `:1248-1262`, `:1309-1317`, `:1425-1500`, `:3700-3800`,
`:5100-5250`, `:6360-6428`; `lib.rs:120-160`; `executor_wiring_test.rs:700-1057`;
`parallel_evaluator_test.rs:2400-2672`; `invalidation.rs:1-32`, `:300-400` and its lines on
threads and interrupts; the heads of `skyfocus_support.rs` and `evaluation_stats.rs`;
`docs/skyframe-restart.md:262-327`, `:488-546`, `:745-800`, `:996-1006`, `:1101-1104`; the
decisions entries of 2026-12-22 15:12, 15:36, 16:17, 16:26, 16:41; the Java named at each
point.

Not read: the other crates' changes in the range; the rest of `invalidation.rs`,
`skyfocus_support.rs` and `evaluation_stats.rs` (I checked that they exist, are ports with
Java lines and have callers, not that they are right); the tester helpers the new test uses
(`set_has_error`, `eval`, `T`, `k`); `blaze_util`'s `SettableFuture`; `docs/STATUS.md` beyond
its mentions of erratum 11; what the first report settled (steps 5, 6, 7, N3, F5 to F12, N2,
B-1), which step 9 did not touch.

## For root

- PASS binds to `3634468a`. The STOP of `62fa38c2` is lifted by this re-check; stage-0b code is
  no longer held by it.
- R-1 and R-4: the engine owner, with its next landing. R-2: root for `PORTING.md`, the owner
  for `lib.rs:149-152`. R-3: with erratum 11.
