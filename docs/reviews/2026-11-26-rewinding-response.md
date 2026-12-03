# Response to the rewinding review, first round

Date 2026-11-26. Answers `2026-11-26-rewinding.md` (STOP at dad60f0: RW-1, RW-2 blocking; RW-3,
RW-4 S2; S3; S4; RW-5 open). Written by the implementer of task `rewinding`.

Tree: HEAD `98d98c95` plus uncommitted changes (listed per finding). Nothing is committed.

Verification on that tree:

- `scripts/cargo-capped check -p blaze_sky_exec -p blaze_actions -p blaze_skyframe -p blaze
  --tests`: clean.
- `scripts/cargo-capped test -p blaze_sky_exec --lib`: 85 passed, 0 failed, 7 ignored (includes
  the new RW-1 test).
- `scripts/cargo-capped test -p blaze --test rewind_lost_inputs_test -- --ignored` (S3, against
  Bazel's remote worker): 1 passed.
- `rustfmt --edition 2024` on every changed file; `scripts/java-ref-lines check` on the new
  markers: clean.

## Summary

| finding | state | where | test |
|---|---|---|---|
| RW-1 (S1) | fixed | `completion_function.rs`: `completion_function_exception_for_top_level_output` | `top_level_output_exception_is_transient` |
| RW-2 (S1) | fixed | `skyframe_action_executor.rs` (`execute_action`, `ExecutionFailure::RestartNode`), `action_execution_function.rs` | end-to-end only (see below) |
| RW-3 (S2) | fixed | `Action::may_insensitively_propagate_inputs` (default false), overridden by the four actions | existing rewind-strategy tests |
| RW-4 (S2) | fixed | `RewindSignal::wait`, `wait_for_shared_result` | none (needs a panicking owner) |
| S3 | one end-to-end test added | `crates/blaze/tests/rewind_lost_inputs_test.rs` | 1 passed |
| S4 | comment fixed; successor order documented | `evaluator.rs`, `reset.rs` | — |
| RW-5 | nothing to change in code | — | — |

## RW-1

`CompletionFunctionException(TopLevelOutputException)` is now `Transience::Transient`
(`CompletionFunction.java:479`), in a function of its own so that it is testable. The two other
constructors stay persistent. Test: `completion_function::top_level_output_exception_tests::
top_level_output_exception_is_transient` (transient, not catastrophic).

## RW-2

A shared action's copy that waits for the primary action no longer loops inside
`execute_action`. When the owner's result is lost inputs and the owner's state becomes
`Obsolete`, the copy returns `ExecutionFailure::RestartNode`; `ActionExecutionFunction` turns it
into `Reset::self_only(ActionExecutionKey(<copy's key>))`. The evaluator then runs the copy's
`compute` from the start: it requests its inputs again, finds the rewound ones undone, waits for
them, and only then reaches `execute_action` (as owner or as copy of a new state). That is Java's
`scheduleRestart` / `UndonePreviouslyRequestedDeps` sequence; no execution with the stale input
metadata, no second rewind. The `PORT` note on `RewindSignal` says this now. The loop in
`execute_action` is gone.

Not covered by a unit test: the in-process harness for two nodes of one shared action is the one
the sweep agent is building for `RewindingTest` (its shared-action cases will cover this when
they are ported). The end-to-end test below has no shared action.

## RW-3

`may_insensitively_propagate_inputs` is a method of the `blaze_actions` `Action` trait with
Java's default `false` (`ActionExecutionMetadata.java:115`); `SymlinkAction`,
`SymlinkTreeAction`, `RunfilesTreeAction` and `SolibSymlinkAction` override it in their
`impl Action`. The rewind strategy calls the method; the downcasts are removed.

## RW-4

Both waits of a copy are interruptible: `RewindSignal::wait` and the wait on the result cell
(`wait_for_shared_result`) register a `ThreadInterrupt` listener and end with
`ExecutionFailure::Interrupted`. (`blaze_sky_exec` now depends on `blaze_shell` for it.)

## S3

`crates/blaze/tests/rewind_lost_inputs_test.rs::lost_remote_input_is_rewound` drives the built
`blaze` binary against Bazel's remote worker (`scripts/remote/worker`): `//a:foo` runs remotely,
`//a:bar` (`no-remote-exec`) consumes it locally under `--remote_download_minimal`; the worker is
restarted empty, `bar.in` changes, and the build with `--rewind_lost_inputs` must succeed with
"Build completed successfully, 2 total actions" and an execution log in which `//a:foo` ran again
on `remote` and `//a:bar` on `linux-sandbox`. The expected values were recorded from the oracle
with the same commands (the oracle's log shows the same two spawns). Ignored by default (needs the
worker jar); run with `--ignored`. `RewindingTest`'s 37 cases stay ignored until the in-process
multi-command fixture lands; I will port them onto it then.

## S4

`evaluator.rs`: the stale "resets are not ported" comment now says that `old_deps` is the union of
the old deps and the reset deps (taken in `evaluate_node`). The successor order of `RewindGraph`
(insertion order where Guava's is unspecified) is already documented as a `PORT` note in
`reset.rs`; it only orders the dirtying of rewound nodes, which nothing reports.

## RW-5

Agreed; root has withdrawn the "runs alone" ruling.

# Round 2 (answers `2026-11-26-rewinding-round2.md`, STOP at b216603 on AT-1)

| item | what changed | where |
|---|---|---|
| AT-1 (S1) | fixed by root in the tree (`"unknown"` for a cast to `Object.class`); confirmed on the oracle: `want dict<string, unknown>`, and Blaze prints the same (probe `rewinding/bin/atest.sh`, case at7) | `blaze_packages/src/starlark_defs/*` (root's change) |
| RW-6 (S2) | the rewind build sets `--experimental_remote_cache_eviction_retries=0` and the test asserts no "retrying the build"; the oracle succeeds the same way | `crates/blaze/tests/rewind_lost_inputs_test.rs:188` |
| IS-1 (S2) | the include scan's interrupt carries Java's message `Include scanning interrupted while {operation} {source}` at both call sites | `blaze_rules/src/includescanning/legacy_include_scanner.rs:576-583` |
| AT-2 (S2) | every export error of `analysis_test` is reported, each after a newline | `blaze_packages/src/starlark_defs/rule_class_functions.rs:1574` |
| S3 (shared-action rewind) | new end-to-end test `shared_action_copies_rewound_once`, expectations from the oracle (`rewinding/bin/rw2.sh oracle`) | `crates/blaze/tests/rewind_lost_inputs_test.rs:214` |
| S4 (check order) | the `@Param` type checks run before the BUILD-thread check | `blaze_analysis/src/test/starlark_testing_module.rs:144-176` |

# Round 3 (answers `2026-11-26-rewinding-round3.md`, STOP at 8ecc520 on IS-2)

Not compiled yet: the suite runs until about 01:00 (no Cargo before then); the next checkpoint
carries the test counts.

| item | what changed | where |
|---|---|---|
| IS-2 (S1) | root's fix kept (`swap_remove`, Java's `CompactHashSet.moveEntry`); new unit test: the modules [A, own, B, C] give [A, C, B] | `blaze_rules/src/cpp/cc_compilation_context.rs:338`, test `:544` |
| IS-3 (S2) | the interrupt of a discovery read is carried: `DiscoveryEnvironment`'s reads return `Result<Option<_>, ExecException>`, `Err(ExecException::Interrupted)` on an interrupted `get_values_and_exceptions`; `handle_tree_artifacts`, `create_include_scanning_header_data`, `expand_tree_artifacts`, `compute_transitively_used_modules` and `find_minimal_set_of_required_modules` pass it up, and `discover_inputs` reports it as the interrupted `ActionExecutionException` (Java's `InterruptedException` out of `discoverInputs`) | `blaze_exec/src/exec/action_execution_context.rs` (trait), `blaze_sky_exec/src/discovery_env.rs:79,109`, `blaze_rules/src/cpp/cc_compilation_context.rs:378`, `blaze_rules/src/includescanning/cpp_include_scanning_context_impl.rs:159`, `blaze_rules/src/cpp/cpp_compile_action.rs:1734` |
| S4 (`range`) | Java's `Sequence` includes `RangeList`: `range` passes the type check of `fragments`/`toolchains`, and is handed on as the list of its elements (blaze_packages' `Sequence.cast` reads lists and tuples; the elements, and so the errors, are the same) | `blaze_analysis/src/test/starlark_testing_module.rs:144, 200` |

# Round 4 additions

Two changes in the evaluator's core (blaze_skyframe `evaluator.rs`), made while porting
RewindingTest. Neither is in checkpoint 50; both are in the next checkpoint.

## R4-A: the children of a rewind graph are created when they are missing

- **Java (pin):** `AbstractParallelEvaluator.dirtyRewindGraphAndResetEntry`
  (AbstractParallelEvaluator.java:872) gets the children to restart with
  `getGraph().getBatch(key, Reason.REWINDING, childrenToRestart)` (line 896).
  `InMemoryGraphImpl.getBatch` (InMemoryGraphImpl.java:155) answers `Reason.REWINDING` with
  `createIfAbsentBatch`, so a child the graph lacks is created. Example: the key of an action
  template, which `ActionRewindStrategy.getActionExecutionDeps` names as the generating action of
  its tree artifact but which no function requests.
- **Java (pin):** `markDirty(REWIND)` on such a new, not-done entry is a no-op
  (IncrementalInMemoryNodeEntry.java:329, "no-op when it is not done"). So it is not counted as
  rewound.
- **Blaze before:** `get_if_present`, then `check_not_null!`, which panicked with "Missing child
  for rewinding" on the template key.
- **Blaze now:** `create_if_absent_unnotified` for each child. Before that, the graph listener of
  tests receives `GET_BATCH` (Before, `Reason::Rewinding`) for every child: this is Java's
  `NotifyingProcessableGraph.getBatch` (NotifyingHelper.java:106), which notifies before
  delegating. The delegate's own `createIfAbsentBatch` is not notified, so no `CREATE_IF_ABSENT`
  event. The mark-dirty loop is unchanged.
- **Test:** RewindingTest `tree_artifact_rewound_all_files_lost`,
  `tree_artifact_rewound_one_file_lost` and `tree_file_artifact_rewound`. Before the change they
  crashed on the C++ action template's key (run 3, `rewinding_test_run3.log`); with it they pass
  for all 8 parameter combinations (runs 9 and 10). The rewound keys are the two expanded compile
  actions and the tree artifact, as Java's assertions require; the template key is not among
  them, as in Java.

## R4-B: a dep that answers NEEDS_SCHEDULING in `register_done_deps` is claimed at once

- **Java (pin):** `maybeHandleRegisteringNewlyDiscoveredDepsForDoneEntry`
  (AbstractParallelEvaluator.java:966) registers a dep the function read as done with
  `depEntry.addReverseDepAndCheckIfDone(skyKey)` (line 1046). A dep rewound in the meantime is not
  done; `IncrementalInMemoryNodeEntry.addReverseDepAndCheckIfDone` (line 167) then answers
  `NEEDS_SCHEDULING` to exactly one caller (`dirtyBuildingState.startEvaluating()` under the
  entry's lock) and `ALREADY_EVALUATING` to every later one.
- **Java (pin):** `maybeHandleUndoneDepForDoneEntry` (line 1115) enqueues the dep at once
  (`enqueueEvaluation(depKey, null)`, line 1130). A later requester waits for its completion
  through the visitor.
- **Blaze before:** the blocking engine records which thread evaluates a node (`NodeState.owner`,
  Blaze-only, used by the wait-for graph). `eval_dep` sets `owner` under the same lock that got
  `NEEDS_SCHEDULING`. `register_done_deps` dropped the lock first and set `owner` only later, in
  `eval_undone_dep`, after the loop over the deps and the signals. A second thread requesting the
  dep in between got `ALREADY_EVALUATING` with neither an owner nor an outcome, and failed the
  check "node in flight from an earlier evaluation".
- **Blaze now:** `register_done_deps` sets `owner` (and clears `outcome` and `cycle_rdeps`) under
  the lock that answered `NEEDS_SCHEDULING`, as `eval_dep` does. Later requesters wait for the
  node like any other in-flight node. This matches Java's "exactly one caller schedules it, the
  others wait".
- **Test:** no deterministic test; it is a timing race. RewindingTest
  `multiple_lost_inputs_for_rewind_plan` failed with it once in 32 combinations (run 6,
  `rewinding_test_run6.log`: rule2/rule3 actions "in flight from an earlier evaluation"; alone the
  test passed 32/32). Since the change it passed in runs 7, 9 and 10, and blaze_skyframe's own
  tests are 461 passed, 0 failed.

## EV-1 (round 4 STOP at 9266a37): a claimed dep is never waited on before it is started

- **Finding (correct):** R4-B made `register_done_deps` claim (`owner` = this thread) every dep
  that answered `NEEDS_SCHEDULING`, then evaluate the undone deps one after the other in
  `eval_undone_dep`. A claimed dep that is not started is not on its owner's stack, so the
  cycle detection of `wait_for` cannot see through it (`owner_and_index` finds no index). Two
  hangs follow:
  - **Self-wait:** two claimed deps, the first depends on the second. While the thread evaluates
    the first, it requests the second, gets `ALREADY_EVALUATING`, and waits for its own unstarted
    claim.
  - **Cross-wait:** another thread needs a dep this thread claimed but has not started, while
    this thread's earlier undone dep needs a node of the other thread.
- **Java (pin):** no thread waits for another's evaluation. `maybeHandleUndoneDepForDoneEntry`
  enqueues each dep that needs scheduling (AbstractParallelEvaluator.java:1130); a requester that
  gets `ALREADY_EVALUATING` registers and returns, and is signalled.
- **Fix (the second option of the finding): a claimed-but-not-started key is evaluable by
  whoever needs it first.**
  - `NodeState.claimed_not_started` (in_memory_graph.rs, Blaze-only, PORT note) is set by
    `register_done_deps` together with the claim, under the lock that answered
    `NEEDS_SCHEDULING`.
  - `Run::take_unstarted_claim` (evaluator.rs) clears it under the node's lock and makes the
    calling thread the owner; only one caller can succeed.
  - Every path that would wait on an in-flight node tries it first. `wait_for` has exactly two
    call sites, and both are covered:
    - `eval_dep`, `ALREADY_EVALUATING`: if the claim is unstarted, this thread evaluates the
      node (`compute_claimed`, or `compute_on_fresh_thread` past the inline depth) instead of
      waiting. This makes the claim re-entrant for the claiming thread (self-wait) and stealable
      by another (cross-wait).
    - `eval_undone_dep`: the registering thread evaluates a dep only if its claim is still
      unstarted. If a thread that needed it took it, the dep is being evaluated by an owner whose
      stack holds it, or it has an outcome; then this thread returns the outcome or waits like
      any requester, and the cycle detection sees the owner. A dep that answered
      `ALREADY_EVALUATING` here also tries to take an unstarted claim of another registration.
  - R4-B's guarantee stays: between the claim and its start, the node has an owner, so a
    requester never finds it "in flight from an earlier evaluation".
  - A thread waits only on a node whose owner has started it (`compute_claimed` puts it on the
    owner's stack), so the wait is visible to cycle detection. This is the same as for a node
    claimed in `eval_dep`.
- **Tests** (blaze_skyframe, `tests/rewinding_evaluator_test.rs`, Blaze-only). Each case runs 30
  times, each run on its own thread with a 30-second timeout, so a hang fails the test instead
  of stopping it. In each case `top` reads `a` and `b` as done, and they are rewound
  (`markDirty(REWIND)`, as `dirtyRewindGraphAndResetEntry` does) before `top`'s deps are
  registered:
  - `undone_deps_found_at_registration_first_depends_on_second` (self-wait): `a` depends on
    `b`.
  - `undone_dep_found_at_registration_needed_by_another_thread` (cross-wait): root `c` on a
    second thread requests `b` once the registration has claimed it, and `a` requests `c` once
    `c` has started.
  - `undone_dep_found_at_registration_requested_before_it_starts` (R4-B's original race): root
    `c` requests `b` once the registration has claimed it, in either order with the registering
    thread's start of `b`.
- **S4 (same marker twice in in_memory_graph.rs):** `create_if_absent` (the evaluator's call,
  which notifies the listener of tests) now carries
  `NotifyingHelper.java:127 NotifyingHelper.NotifyingProcessableGraph.createIfAbsentBatch`, and
  `create_if_absent_unnotified` carries `InMemoryGraphImpl.java:215 InMemoryGraphImpl.createIfAbsent`.
  Four other InMemoryGraphImpl markers in the file were off by a few lines and are corrected
  (`get` 150, `createIfAbsentBatch` 201, `getBatchMap` 180, `parallelForEach` 266);
  `scripts/java-ref-lines check` is clean for the file.
