# Engine review: the steps of 2026-12-22 (checkpoint 57n) and engine re-check 3

Reviewer: engine reviewer (Fable 5.2), read-only. No Cargo, no build, no probe, no server, no
subagent. Report written 2026-12-22, 15:22 MST (from `date`).

**Commit read: `62fa38c2`** (checkpoint 57n), by `git show 62fa38c2:<path>` and
`git diff 16d6b5c6 62fa38c2 -- crates/blaze_skyframe crates/blaze_util/src/concurrent`. Rust
lines are of `62fa38c2`. Java paths are relative to
`src/main/java/com/google/devtools/build/` at the pin unless they start with `src/test`.

**Verdict: STOP at `62fa38c2`.** Blocking: A-1 and A-2. Both are small. Everything else in the
steps reads as a port of the Java or is marked honestly.

| Rank | Count | Findings |
|---|---|---|
| S1 | 0 | |
| S2 | 3 | A-1 (blocking), A-2 (blocking), B-1 (not blocking, see there) |
| S3 | 4 | A-3, A-4, A-5, C-1 |
| S4 | 7 | A-6 to A-10, C-2, C-3 |
| Listed, not blocking | 2 | N2, the measurement line |

## What I read, and what I did not

Read in full: the diff of `environment.rs`, `evaluator.rs`, `simple_cycle_detector.rs`,
`abstract_in_memory_node_entry.rs`, `grouped_deps.rs`, `node_entry.rs`,
`dirty_building_state.rs`, `partial_reevaluation_mailbox.rs`, `fork_join_pool.rs`,
`fork_join_pool_test.rs`, `eager_invalidator_test.rs`, `in_memory_node_entry_test.rs`; in
`parallel_evaluator_test.rs` lines 2155 to 3412; `executor_wiring_test.rs:699-1057`;
`memoizing_evaluator_test.rs:5195-5304`; `evaluator.rs:1885-2145`, `:2318-2470`, `:2680-2760`,
`:3418-3500`, `:3640-3905`, `:4095-4340`, `:4880-5230`; the owner's `steps-1222.md`; the Java
named at each finding; the decisions of 2026-12-22 (12:10, 13:20, 14:32); re-check 2 and the
57i report; `crates/blaze_starlark/tests/every_evaluator_test.rs`.

Sampled, not read line by line:
- The 81 node-entry bodies. I compared the set of test names of both runner files with the
  Java `@Test` methods (complete: 24 shared cases twice per runner, 29 incremental cases twice)
  and read the shared cases `entry_at_start_of_evaluation`, `signal_entry`,
  `signal_external_dep`, `reset_lifecycle` and the rewind helper against
  `src/test/.../skyframe/InMemoryNodeEntryTest.java:83-153`, `:372`, `:464`, `:517`, `:592`.
  The 29 incremental `X_with(kind)` bodies were not re-read.
- Of the five partial-reevaluation bodies I read `partial_reevaluation_one_but_not_all_deps`
  against `ParallelEvaluatorTest.java:3442-3513`; the other four by structure only.

Not read: `dump.rs` (approved separately), `appendix.md` line by line, the generators under
`~/.cache/blaze/work/i3/step*`, `scripts/skyframe/par-probe`, the wait-for graph and park
accounting of the hand-off, `blaze_sky_top`'s wiring of the dropper receiver.

Nothing was run. Every statement about a test passing is the owner's.

---

## S2

### A-1 (S2, blocking): `depend_on_future` waits during error bubbling, where Java does not

- Rust: `crates/blaze_skyframe/src/environment.rs:500-534`. The wait ends when the future is
  done or `check_interrupted()` fails. In error bubbling `check_interrupted` (`:411-423`) fails
  only on an outside interrupt or after a dep in error was requested
  (`encountered_error_during_bubbling`).
- Java: `skyframe/AbstractSkyFunctionEnvironment.java:101-115`. `dependOnFuture` only records
  the future and `valuesMissing()` turns true; it never waits, in normal evaluation or in
  bubbling. A function re-run by `ParallelEvaluator.bubbleErrorUp` that depends on a pending
  future returns at once.
- Effect: a function that calls `depend_on_future` with a pending future during bubbling,
  before it has requested its dep in error, blocks the evaluating thread until the future
  completes. If nothing completes it (its producer was stopped with the evaluation), the build
  hangs until the user interrupts it.
- Masked today: no crate calls `Environment::depend_on_future` at this commit (Java's callers
  are `lib/skyframe/ActionExecutionState.java:115`, `:145` and
  `lib/skyframe/serialization/DependOnFutureShim.java:60`).
- The PORT note (`:489-498`) does not state it. So the stated difference is not the whole one.
- Expected: in bubbling do what Java does (no wait; the future counts as a missing value), or
  mark the case in the PORT note with a test. The first is available in the blocking engine.
- Also missing from the note (S4, same fix): a caller ported literally
  (`env.dependOnFuture(f); return null;`) returns `None` with nothing missing and fails the
  check at `evaluator.rs:5222-5227` ("Evaluation of SkyKey failed and no dependencies were
  requested"). That is loud, which is right; the note should say that callers must go on, not
  return.

### A-2 (S2, blocking): "`registerDependencies` is dead at the pin, no call in `src/`" is untrue

- The claim is in `docs/not-ported.md:64` ("no call anywhere in `src/` at the pin ... No Java
  test"), `environment.rs:105` (PORT skipped line), `lib.rs:140`, and
  `docs/decisions.md` 2026-12-22 13:20 ("my own grep of the pin ... no call").
- The pin has one call, as a method reference, which a grep for `registerDependencies(` with a
  receiver misses: `lib/skyframe/BzlLoadFunction.java:307`,
  `inliningState.recordingEnv.getDelegate()::registerDependencies`, in
  `computeInlineCachedData` (a cache hit of another thread's inlined load registers its
  recorded deps).
- Reach at the pin: `BzlLoadFunction.createForInlining` (`:182`) has no caller under
  `src/main`. Its one caller is
  `src/test/java/.../lib/analysis/util/BuildViewTestCase.java:388`, used by the inlining
  variants of `BuiltinsInjectionTest` (`:880`) and `StarlarkIntegrationTest` (`:3759`). So the
  method is not dead: it is live only under bzl inlining, which the product at the pin never
  switches on, and Java tests do reach it.
- The removal itself may well stand: Blaze does not port bzl inlining (`environment.rs:110`,
  the `RecordingSkyFunctionEnvironment` skip line says so). But it was ruled on a premise that
  is false, and the row would tell a later porter of inlining that the method is not needed.
- Expected: root rules again on the true fact (a new decisions entry; the file is
  append-only), and the row, the PORT line and the `lib.rs` bullet say: "its one call is
  `BzlLoadFunction.java:307`, in bzl inlining, which is not ported and is reached at the pin
  only by tests (`BuildViewTestCase.java:388`)".
- To show it wrong: a reading of `BzlLoadFunction.java:307` under which it is not a call.

### B-1 (S2, not blocking this verdict): the evaluator guard stops reading a file at its first `#[cfg(test)]`

- `crates/blaze_starlark/tests/every_evaluator_test.rs:78-88`: once a line starts with
  `#[cfg(test)]`, the rest of the file is treated as a test module.
- At `62fa38c2` about 84 files under `crates/*/src` have non-test items after such a line
  (my count by script: a top-level `fn`, `impl`, `struct` and so on after the first
  `#[cfg(test)]` item ends; roughly 22,700 lines). Examples: `blaze_sky_loading/src/debug_print.rs`
  from `:408` (a test module in the middle, 1,028 lines after it),
  `blaze_sky_exec/src/skyframe_action_executor.rs` from `:5658`,
  `blaze_runtime/src/commands/bep.rs` from `:2904`, `blaze_skyframe/src/evaluator.rs` from
  `:223` (a `#[cfg(test)]` function).
- An `Evaluator::new(` in that code would not be seen. Nothing is hidden today: I listed every
  `Evaluator::new(` under `crates/*/src` at the commit (14 files outside the allowed list) and
  each is inside a test module.
- This rule is older than the narrowing (it is in `352f1fb8`, checkpoint 54). The narrowing of
  2026-12-13 is sound, see part B below.
- Why I do not bind the verdict to it: it is not a change of the range under review, it is
  not in the engine's crates, and it hides nothing at this commit. It is a weakened check all
  the same. Expected (patch owner): end the skipped region where the `#[cfg(test)]` item
  ends (its closing brace at column 0), and skip a single item when the attribute is on a
  `fn` or `use`.

## S3

### A-3 (S3): the ignore reason of the three parallelism tests is not true as written

`executor_wiring_test.rs:802`, `:863`, `:960`:
`"stage 0b: completions hold a thread while they wait; the budget is spent"`.

- **The stage.** By the plan the cause in the product goes at stage 5, not 0b. Stage 0b
  changes no product function's mode (`docs/skyframe-restart.md:269`: "No product function
  changes mode"). `TargetCompletionKey` and `BuildDriverKey` become restartable at stage 5
  (`:274`, `:1000`, `:1003`, `:1103`), and the plan's own row for this regression says
  "stage 5" (`:796`, R6-1). The owner's correction is right.
- **The cause, for two of the three.** `batch_slots_run_in_parallel_when_the_thread_cap_is_spent`
  (`:803`) and `execution_phase_keys_of_a_batch_run_in_parallel_when_the_thread_cap_is_spent`
  (`:864`) have no completion key and no key that waits for another: one `Top`,
  `max_threads: 1`, and the cap is spent by the requester itself (the test's own doc says so,
  `:793-797`). What they wait for is the end of the thread cap over a requester's batch
  (repair R1, which did not land, or the cap's removal with the blocking engine), not
  restartable completions. Only the third test (`:961`) models the product case.
- **The bodies** are written in full and assert a fact of the Java (a pool runs `parallelism`
  threads, `lib/runtime/QuiescingExecutorsImpl.java:148-163`), not Blaze's output.
- Expected: `:960` "stage 5 (completion keys restartable): the handed-off keys hold the
  execution pool's threads while they wait"; `:802` and `:863` a reason of their own naming the
  thread cap and the stage that removes it. Root's wording in decisions 14:32 and the commit
  message ("waits for restart stage 0b") need the same correction in a new entry.
- Note: decisions 14:32 says `skymeld_parallelism_test`'s overlap-0 test is ignored with this
  reason. At `62fa38c2` no file under `crates/` but `executor_wiring_test.rs` holds the text;
  the commit message calls that test "known failing". One of the two statements is off.
- Not blocking: the owner disclosed the doubt, the tests stay ignored either way, and the
  regression is on record as open. It should be corrected with the fix of A-1.

### A-4 (S3): the stage-0b ignores are true and their bodies are written

Eleven tests, reasons as listed in `steps-1222.md`; each reason names what the test counts
that the blocking engine does not do.

| Test (`parallel_evaluator_test.rs` unless named) | Java | Reason true | Body |
|---|---|---|---|
| `enqueue_bad_future` `:2443` | `ParallelEvaluatorTest.java:262` | yes: asserts `valuesMissing()` and a second run | Java's; the failure the Java future carries is kept beside the Rust future (PORT note) |
| `depends_on_key_and_future` `:2505` | `:310` | yes | Java's |
| `external_dep` (`memoizing_evaluator_test.rs:5199`) | `MemoizingEvaluatorTest.java:5702`, `:5711` | yes | Java's, all six pairs |
| `sky_key_compute_state` `:2676` | `:3014` | yes: counts a second call of key1 and key2 | Java's |
| `..._unnecessary_temporary_state_dropper_receiver` `:2944` | `:3186` | yes | Java's |
| `class_to_instance_map_sky_key_compute_state` `:3090` | `:3302` | yes | Java's, four cases |
| five `partial_reevaluation_*` `:3328` to `:3855` | `:3442` to `:3949` | yes | first one read: Java's; the rest by structure |

The Blaze-only `_in_one_run` tests beside them are marked "PORT: Blaze only" and do not
replace the Java tests. The dropper `_in_one_run` count of 3 has the same sum as Java's by a
different path (states 1 and 2 at the drop, state 3 at key1's commit), as the owner says.

### A-5 (S3): `SUPPORTS_PARTIAL_REEVALUATION` changes the node entry; the evaluator does not act on it

- `lib.rs:344-352`, `abstract_in_memory_node_entry.rs:140-148`: a key that sets the constant
  makes its entry ready with unsignalled deps, as Java
  (`skyframe/AbstractInMemoryNodeEntry.java:98-103`).
- The evaluator's uses are not ported: `skyframe/AbstractParallelEvaluator.java:200`, `:420`,
  `:703`, `skyframe/ParallelEvaluatorContext.java:126`, `skyframe/NodeEntryVisitor.java:141`,
  `skyframe/SkyFunctionEnvironment.java:179`, `:945`. `lib.rs:144-145` says so ("Partial
  reevaluation in the evaluator (stage 0b)"). The doc of the constant does not.
- No production key sets either constant today. Java's two are
  `lib/rules/genquery/GenQueryPackageProviderFactory.java:98` and
  `lib/skyframe/GlobsValue.java:202` (`skipsBatchPrefetch`).
- Expected: one line on each constant that the evaluator ignores it until stage 0b (stage 2
  for `SKIPS_BATCH_PREFETCH`), so that nobody sets it on a product key before then.

### C-1 (S3): a stallable root on a multi-pool executor is an `unreachable!`

`evaluator.rs:2606-2617`, Java `skyframe/NodeEntryVisitor.java:256-259`. The note says no real
evaluation has a stallable root and names stage 7. Marked honestly; it is a stand-in for
unported code under another name, so it is listed here as part C asks.

## S4

- **A-6.** `evaluator.rs:3761-3832`: the branch that discards a run after a rewound dep
  (`restart_requested`) keeps the key's compute state, also when the discarded run returned a
  value or threw. It is the counterpart of Java's null return at the point where the function
  blocked (state kept), so I do not call it a deviation; but it is a sixth place where the
  state's fate is decided, and step 5's list has five. A PORT line there should say the state
  is kept and why. The five listed points match Java's order on their paths
  (`AbstractParallelEvaluator.java:480`, `:576`, `:605`, `:797`; `ParallelEvaluator.java:295`;
  receiver at `:690-696`, with the early returns before it as in Java).
- **A-7.** Stale skip lines in `evaluator.rs`: `:473` "external deps
  (Environment.dependOnFuture) are not ported" (the blocking form is; the restart form is
  not); `:479` lists `ParallelEvaluatorContext.getExecutor` as skipped while `:3411` ports it.
- **A-8.** `lib.rs:138`: "calling it fails with `unported!`" (none is left).
- **A-9.** `environment.rs:494-497`: the cancel on abort is cited to
  `AbstractParallelEvaluator.java:802-806` only; for an evaluation that aborts while the node
  waits, Java's cancel is `lib/concurrent/AbstractQueueVisitor.java:599-605`, `:652-658`.
- **A-10.** `PORTING.md:159-163` still lists `get_state`, `register_dependencies`,
  `depend_on_future`, the per-key predicate and `getParallelEvaluationExecutor` as not ported
  (root's file).
- **C-2.** `evaluator.rs:5165-5174` panics with THROWING's text where Java calls the
  configured receiver (`AbstractParallelEvaluator.java:651-664`,
  `BUILDING_PARENT_FOUND_UNDONE_CHILD`); the other sites call it (`:3952`, `:4028`, `:4480`).
  Reached only if a child in error becomes undone during the evaluation, which rewinding does
  not do at the pin (rewinding a node in error is a no-op,
  `src/test/.../skyframe/InMemoryNodeEntryTest.java:571`). Not in the range. Expected: call the
  receiver.
- **C-3.** `dump.rs:102`, `:442` (`unreachable!` by root's ruling of 13:20, with tests in
  other crates; not re-read) and the pool's caller-excluded sites
  (`fork_join_pool.rs:275`, `:447`, `named_fork_join_pool.rs:67`,
  `thread_pool_executor.rs:101`, `:189`, `abstract_queue_visitor.rs:90`; checked in
  re-check 2, unchanged in this range).

## Listed, not blocking (exact order, text, format)

- **N2** (re-check 2): the order of actions at one execution thread (oracle g1, g2, g3, g4;
  Blaze g4, g3, g2, g1). Open as written there; it ends with restartable `ACTION_EXECUTION`.
  The STOP of re-check 2 stays on file; under the user's decision of 2026-12-22 it does not
  block.
- **The measurement line** (`evaluator.rs:1132-1164`) gained ` pools=[...]`. Blaze-only log
  text under a PORT note; Java has no such line.

---

## Part A, step by step

**Step 1.** Five stubs removed, rows at `docs/not-ported.md:119-123`; they agree with the Java
tests (`ParallelEvaluatorTest.java:2488`, `:2527`: run-time checks of exception classes;
`MemoizingEvaluatorTest.java:186`; `InMemoryGraphTest.java:99`, `:122`).
`interrupt_during_rewind_parent_already_signaled` (`eager_invalidator_test.rs`) is the Java
test (`src/test/.../skyframe/EagerInvalidatorTest.java:666-727`): same functions, same latches,
the tolerating receiver, the two invalidations in Java's order. No finding.

**Step M.** Counters only, under PORT notes. No finding (text: listed above).

**Step 2.** `registerDependencies`: A-2. `get_parallel_evaluation_executor`
(`environment.rs:461`, `evaluator.rs:3412`) is `SkyFunctionEnvironment.java:1141`; the PORT
note on Java's null default is the whole difference. Both
`testParallelSkyFunctionComputation_*` bodies are Java's (`ParallelEvaluatorTest.java:4151`,
`:4206`), including `isSameInstanceAs` and the arbitrary count. F5 is closed by this step.

**Step 3.** `add_external_dep`, the two constants, the `WithHashSet` marker: as
`AbstractInMemoryNodeEntry.java:98-103`, `:166`, `:218`, `SkyKey.java:75`, `:85`,
`GroupedDeps.java:531`. The three changed assertions are Java's
(`InMemoryNodeEntryTest.java:96-97`, `:107`, `:117`, `:120`); the added ones are Java's too
(`:372`, `:464`, `:517`). `compress` clearing the marker is stated. A-5.

**Step 4.** A-1, A-9. `enqueue_done_future` is Java's test (`:238`); its PORT note (the Rust
future carries no value) is the whole difference.

**Step 5.** The cache, `close` on the removing thread, the supplier under the lock, the
panic for a wrong type, `drop_state`: as stated in the notes. Invalidation points: A-6.
`sky_key_compute_state_no_keep_going_with_an_error` is Java's test (`:3110-3179`), not a
weaker one.

**Step 6.** Every read asks for the key Java reads:

| Java | Rust | Key |
|---|---|---|
| `AbstractParallelEvaluator.java:264` | `evaluator.rs:4135` | own |
| `:364` | `:4324`, and the Blaze-only mirror `:4301` | own |
| `:487` | `:4938` (via `:4906`), `:3861` | own |
| `:496` with `:974` | `:4969` | own |
| `:512` | `:4941` | own |
| `:628` | `:5104` | own |
| `ParallelEvaluator.java:219` | `:2442` | `e.failed_value` |
| `:516`, `:539` | `:6496`, `:6520` | each root |
| `:670` | `:2369` | each root |
| `SimpleCycleDetector.java:66`, `:77`, `:318` | `simple_cycle_detector.rs:53`, `:67`, `:339` | root |
| `:129`, `:240` | `:115`, `:237` | visited key |
| `SkyFunctionEnvironment.java:651`, `:655`, `:768`, `:788` | `environment.rs:1100`, `:1215` | dep key |

`:609` reads the same value as `:496` and has no read of its own in Rust (the keep-going
removal of undone deps cannot apply after the values-missing check). With no predicate,
`KeepGoing::test` returns the flag for every key (`evaluator.rs:549-554`), so the old meaning
holds. The cached-error loop is equal to Java's shape (`ParallelEvaluator.java:668-680`).
No `ctx.keep_going` read is left in the crate outside `KeepGoing::of`. Both
`customKeepGoingPredicate_*` tests are Java's (`:4239`, `:4283`); passing the opposite flag in
the first one is a stronger test than before, not a weaker one. No finding.

**Step 7.** `partial_reevaluation_mailbox.rs` is the Java class, method for method
(`skyframe/PartialReevaluationMailbox.java:48-201`). No finding.

## Part B, engine re-check 3

| Point | State at `62fa38c2` |
|---|---|
| N3 (S2) | Repaired, by reading. Batch: `SlotTask` hands a dropped slot back (`evaluator.rs:2022-2075`), `BatchGuard::join` aborts it without evaluating the key (`:1996-2019`); no lost wake-up (the drop is recorded before the notify under `mu`, and `join` re-reads `dropped` before it waits). One key: `HandedOff::Dropped` ends the claim aborted, the requester no longer computes it (`:3478-3484`). Two tests assert the refusal ends the evaluation and no refused key ran (`executor_wiring_test.rs:765-790`). |
| Guard narrowing | Sound. It skips a file only under `crates/<c>/src/tests/` when that crate's `lib.rs` has `#[cfg(test)]` on the line before `mod tests;`; three crates have such a directory and all three declare it so. The guard's older rule is B-1. |
| F5 | Closed (step 2). |
| F8 | Closed: the note no longer names an `alive` lock (`evaluator.rs:245-256`). |
| F9 | Closed: all five helpers carry a PORT line (`node_entry_visitor.rs:23`, `:58`; `evaluator.rs:360`, `:1979`; `fork_join_pool.rs:366`). |
| F10 | Closed (`fork_join_pool.rs:154-156`). |
| F11 | Closed: the comment and marker sit on the function (`blaze_sky_top/src/skyframe_executor.rs:3184-3188`). |
| F12 | Holds, marked (`evaluator.rs:2625-2630`): thread use only, ends at stage 7. |
| N2 | Listed above. |

## For the re-check

A-1: the code or the note with a test. A-2: the three texts and a decisions entry. A-3 in the
same round. Nothing else needs to be re-read.
