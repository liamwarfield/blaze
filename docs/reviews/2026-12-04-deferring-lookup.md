# Review: the engine's deferring lookup and its callers (checkpoint 56)

Reviewer (Fable 5.2, read-only), 2026-12-04. Commit under review: `2e043e0` (code commit
`5350d39`), binary `~/.cache/blaze/work/root-runs/blaze-2e043e0` (sha256 d7636a9d188ad9ab...).
Java paths are relative to `src/main/java/com/google/devtools/build/` at the pin.

## Verdict

| Subject | Verdict |
| --- | --- |
| The deferring lookup with its callers, at `2e043e0` | **STOP** on D-1 |
| P1-1 of `2026-12-03-depres-skyfocus.md` | fixed (10 of 10 runs equal to the oracle's text) |
| P1-2 of the same review | fixed by the evidence: 0 of 27 runs with two dependencies' own errors (was 7 of 27) |

D-1 is a server crash on valid input in the very path P1-1 was fixed through: a function that
throws without `--keep_going` while a dependency it deferred finishes on another thread. My probe
crashes 7 of 30 builds at `--jobs=4` without any pinning; checkpoint 54 and the oracle never do.
The two races of checkpoint 55 are closed where their owner describes them. D-1 is a third race
of the same family, in a reader the fix did not touch.

## Findings

### D-1 (S1, blocking). A throw without keep_going with deps deferred crashes when a deferred dep has become done

- Rust: `crates/blaze_skyframe/src/evaluator.rs:3433-3472` `remove_undone_newly_requested_deps`,
  the line `if dep_state.entry.is_done() { continue; }` (:3461), called from `resolve` (:3574);
  the crash site is `crates/blaze_skyframe/src/environment.rs:1407` in
  `report_events_and_get_events_to_store`, reached from `resolve` (:3626).
- Java: `skyframe/SkyFunctionEnvironment.java:853-869` `removeUndoneNewlyRequestedDeps` removes
  every newly requested dep whose value was `NULL_MARKER` when the function read it. It does not
  look at the dep again. `AbstractParallelEvaluator.java:973-975` calls it before any registration.
- What happens in Blaze. The function called `lookup_deferring`; dep D was not done, so the node
  N was registered with D (reverse dep, temporary direct dep) and `requested[D]` is `PENDING`.
  Another thread evaluates D (it holds the claim, or took the unstarted one). N's function
  throws. `remove_undone_newly_requested_deps` takes back the deferred deps that are still not
  done, but leaves in N's temporary direct deps one that is done by now ("signalled the node and
  stays"). `requested[D]` is still `PENDING`. N then commits its error:
  `report_events_for_commit` walks the temporary direct deps with `expect_done_deps = true`,
  finds the pending entry and fails `check_state!`: `IllegalStateException: N had not done D`.
  The server dies with exit 37.
- The second half of the same hole, by reading only (the first check fires before it can show):
  "done by now" is read from `entry.is_done()`, which is true from D's `set_value`, before D's
  thread signals its parents (`commit_and_get_parents` :4032-4048, then
  `signal_parents_and_enqueue_if_ready` :4082). With `requested` repaired, N would still commit
  with D's signal outstanding in that window (`set_value`'s "Has unsignaled deps", or
  `maybe_handle_registering_newly_discovered_deps_for_done_entry`'s check :3495), or D's thread
  would signal a done node. This is race (1) of checkpoint 55 in another reader:
  `eval_registered_dep` now waits for the outcome, this function still reads doneness directly.
- Input (my fixture, `~/.cache/blaze/work/review-deferral-56/ws-blaze/race/`): 300 targets `d*`;
  200 targets `t*` that depend on all of them; one target `t1080n` that depends on all of them
  and has an attribute whose Starlark transition reads a native option and calls `fail` (the "B"
  transition of the first review's `tmpl/de`). `build --nobuild --jobs=4 //race:all`, each
  iteration in a new configuration (`--copt=-D...`).

  | Binary | Conditions | Runs | Exit 1, the oracle's one traceback and four ERROR lines | Exit 37 (this panic) |
  | --- | --- | --- | --- | --- |
  | `blaze-2e043e0` | pinned to two cores, beside the suite targets | 52 | 45 | 7 |
  | `blaze-2e043e0` | not pinned, machine otherwise as it was | 30 | 23 | 7 |
  | `blaze-2a0c6b0` (checkpoint 54) | pinned to two cores | 15 | 15 | 0 |
  | oracle 9.3.2 | not pinned | 5 | 5 | 0 |

  All 14 crashes are the same panic: `thread 'skyframe-evaluator' panicked at
  crates/blaze_skyframe/src/environment.rs:1407:17: IllegalStateException:
  ConfiguredTargetKey{label=//race:t1080n, ...} had not done ConfiguredTargetKey{label=//race:dNNNN, ...}`,
  backtrace `resolve` (evaluator.rs:3626) from `evaluate_node_once` (:2655).
  Outputs: `out-blaze/race-pin2/`, `out-blaze/race-nopin/`, `out-blaze/race-c54pin2/`,
  `out-oracle/race-o/` under `~/.cache/blaze/work/review-deferral-56/` (each `summary.txt`, and
  the stderr of every crashing run).
- Reach. Every caller that throws at once with deps deferred goes through this path: the
  dependency map (any accepted `DependencyError`: a failing or invalid transition, options
  parsing, aspect creation, platform mapping), `apply_transition`,
  `BuildConfigurationKeyFunction`, GLOBS and GLOB. It needs a deferred dep that another node also
  wants, which configured targets always have. PACKAGE's GLOBS request cannot hit it (only the
  package requests its GLOBS key, so the unstarted claim is never taken). P1-1's own case does
  not hit it either (A's lookup is claimed by the failing node alone), which is why the
  configuration thread's cases and the engine's test
  `error_without_keep_going_with_deps_deferred_releases_the_claims` (one thread, dep never
  started) pass.
- Expected fix. On this exit the node must end with, for every dep left in its temporary direct
  deps, a value in `requested` and a counted signal. Java's rule is the simple one: a dep that was
  `NULL_MARKER` at the request is not a dep of the committed node. Whatever is chosen must close
  the window between D's `set_value` and D's signal to N (take the registration back under D's
  lock before D commits, or wait for D's outcome as the restart does). A test must force it: the
  graph listener can hold D's `SetValue`/`Signal` while N throws, as
  `restart_waits_for_the_signal_of_a_dep_another_thread_committed` does for the restart.

### D-2 (S2). `complete_deferred` empties the deferred list before the pre-fetch informee can fail

`environment.rs:696-700`: `std::mem::take(&mut self.st.deferred)` and then `pre_fetch()?`. An
informee that returns `Err` leaves the function with no deferred deps recorded: the end-of-function
rules of `evaluate_node_once` (:2621) see nothing, the unstarted claims are not released
(`release_deferred_claims`), and nothing evaluates them. Masked today: the only informee
(`configured_target_function.rs:199-209`) releases a permit and cannot fail. Fix: call the
informee before taking the list, or put the list back on the error path.

### D-3 (S2). Two exits of `evaluate_node_once` come before the deferred-dep rules

`evaluator.rs:2582-2599` (the function returned a `Reset`) and :2601-2616 (`restart_requested`)
return before :2621-2654, so a function that leaves by them with deps deferred is neither checked
nor has its claims released. The run after it takes the claims only if it requests the same keys
again; otherwise a dep stays claimed, unstarted and in flight to the end of the evaluation, where
Java has evaluated it (it was enqueued). After `restart_requested` the next run also finds the
deferred dep undone in `batch_prefetch` and resets the node once more than Java would. Masked
today: both need rewinding, and no function that defers returns a `Reset`. No test covers a
`Reset` with deps deferred.

### D-4 (S4). The second race test does not force its window; smaller notes

- `no_done_deferred_dep_stays_in_flight` (deferring_lookup_test.rs:831) races four roots for 16
  claims over 20 rounds and checks the invariant. It does not hold any thread in the window
  (claim released, enqueue not yet made), so on checkpoint 55's code it fails only with some
  probability. Its owner should state the failure rate measured on that code, or add a forcing
  variant. `restart_waits_for_the_signal_of_a_dep_another_thread_committed` (:765) does force its
  window (the listener holds the signal of `x` to `p` for 300 ms) and must fail on checkpoint
  55's `eval_registered_dep`, which returned on the snapshot.
- Semaphore: when the re-acquire in `post_fetch` is interrupted
  (`configured_target_function.rs:211-222`), no permit is released. Java's restarted function
  fails in the same `acquire` and its `finally` releases a permit it does not hold
  (`lib/skyframe/ConfiguredTargetFunction.java:175-190, :409`); the first acquire ports that
  (`CpuBoundPermit::acquire`), the re-acquire does not. One permit after an interrupted build.
- `ValueOrExceptionProducer::try_produce_value` (`state.rs:623`) drives with no completion loop.
  It has no caller outside tests; a caller with a Skyframe environment would return `None` with
  deps deferred and trip the engine's check.
- `complete_deferred` decides "blocks" from the snapshots (`environment.rs:697`). A deferred dep
  that is committed but has not signalled yet makes the restart wait without the pre-fetch
  informee. The wait is for another thread's signalling only, so no permit can be starved.

## What was checked, by item of the task

**1. Registration and every exit.** Read line by line: `environment.rs` :18-131, :339-382,
:563-966 (`lookup_deferring`, `complete_deferred`, `set_fetch_informees`, `lookup_or_defer`,
`request`, `process_dep_value`), :1087-1135, :1298-1418; `evaluator.rs` :2164-2333, :2389-2677,
:3142-3842, :3928-4140, :4171-4584; `in_memory_graph.rs` :20-286;
`incremental_in_memory_node_entry.rs` :158-374. Java: `AbstractParallelEvaluator.java` :470-500,
:590-790, :925-1000; `SkyFunctionEnvironment.java` :845-870.

Registration is Java's: reverse dep by `addReverseDepAndCheckIfDone` or, for an old or reset dep,
`checkIfDoneForDirtyReverseDep`; the request's group added once; `DONE` signals the node at once,
`NEEDS_SCHEDULING` claims and enqueues under the dep's lock, `ALREADY_EVALUATING` leaves the dep
to its owner.

| Exit with deps deferred | Where | Result |
| --- | --- | --- |
| Value | `evaluate_node_once` :2625 | `check_state!`, as Java :597 |
| `None`, no dep error key | :2634 | `check_state!` (a caller's bug; every caller loops) |
| `None` with dep error key | `resolve` :3703-3717, claims released :2668-2675 | registrations taken back; the node is not committed, so D-1's check is not reached |
| Throw with keep_going | :2644 | `check_state!`; every caller completes first |
| Throw without keep_going, first error | `resolve` :3573-3658 | **D-1** |
| Throw without keep_going, not the first error | :3551-3571 | nothing committed; registrations stay on a node in flight, deleted with it at the next evaluation; claims released |
| Interrupt | :3527-3540, claims released with `Interrupted` | nothing committed; equal to a blocking request's interrupt |
| Deferred dep rewound before the restart | `eval_registered_dep` :4427-4440, `complete_deferred` :711-714 | the dep reads pending, the function returns `None`, the node runs again |
| Function restarted by the engine (`Reset`, `restart_requested`) | :2582-2616 | **D-3** |

No signal is counted twice: a deferred dep signals the node once, at the registration (`DONE`) or
at its commit. A claim with no evaluator: only by D-2 and D-3. A signal not counted: D-1's second
half.

**2. The two race fixes.** Race (1): the readers of a deferred dep's state between registration
and commit are `eval_registered_dep` (fixed: snapshot only when `registered_done`, else claim,
outcome or wait; the outcome is published after the signals, `compute_claimed` :2411),
`complete_deferred`'s and `eval_registered_deps`' snapshot filters (they only choose who waits),
and `remove_undone_newly_requested_deps` (**not fixed: D-1**). Race (2): the claim sites are
`eval_dep` :2268-2272 (enqueue after the lock, but the claim is not takeable and the claiming
thread computes), `register_done_deps` :3233-3239 and `register_deferred_deps` :4319-4326 (both
enqueue under the lock now), `take_unstarted_claim` (the node was enqueued when claimed),
`release_deferred_claims` (the node stays in flight, undone, as intended), and `evaluate_node`'s
re-enqueue of a node its own thread holds. I found no other place where a done node can be put
in flight. The deletion pass (`evaluate_until_termination` :841-849) is Java's.

**3. The callers.** Read line by line: the loops of `produce_dependency_map`
(dependency_map_producer.rs:279-349) with its caller (dependency_resolver.rs:905-1012) against
`DependencyResolver.java` :690-812; `apply_transition` (transition_applier.rs:290-340);
`produce_configured_targets_and_data` (configured_target_and_data_producer.rs:296-353) with
config_conditions_producer.rs:40-150; `build_configuration_key_producer`
(blaze_build_config skyframe.rs:529-578); GLOBS and GLOB (globs.rs:889-929, :1097-1126);
PACKAGE (package_function.rs:861-900, :1184-1215); the adapter (state.rs:337-383) and `drive`
(:447-505). By sample only: target_and_configuration_producer.rs :512-622 and the error mapping
of `compute_target_and_configuration`. All seven loops have the same shape and it is the task's:
throw at once without keep_going; `has_dep_error_key` returns missing; otherwise
`complete_deferred`, missing if values are still missing, else drive again. No caller returns a
value with deps deferred (a machine with a pending lookup is not complete). The code between a
null return and the restart is Java's: the build-configuration function builds a new sink and
driver per pass as Java's restart does, PACKAGE repeats `handleGlobDeps...` as Java's restarted
function does, the others keep the driver as Java's compute state does. With keep_going Java
runs the throwing code twice and drops the first run's stored events; Blaze runs it once. I
found no event or counter that differs.

**4. The semaphore guard.** `set_fetch_informees` (environment.rs:727-744), its calls
(:698, :721, :930, :942) and `configured_target_function.rs:130-236, :279-286`. Release and
re-acquire happen only when a request has a dep that is not done; the `held`/`released` flags
make a second release or a release after a failed re-acquire impossible; the guard's `Drop`
releases only a held permit. Notes in D-2 and D-4.

**5. Interrupt status and `get_values_or_null`.** `Evaluator::evaluate` (:783-794) against
`AbstractQueueVisitor.awaitTermination` (:573-591) and
`AbstractParallelEvaluator.propagateInterruption` (:931-944): every Java path that throws
`InterruptedException` out of an evaluation clears the status first (`Thread.interrupted()` in
both). Faithful. `get_values_or_null` (:1104, in_memory_graph.rs:465) is
`Maps.transformValues(liveView, InMemoryNodeEntry::toValue)` with `toValue`
(`AbstractInMemoryNodeEntry.java:137`). Faithful.

## Probes

All under `~/.cache/blaze/work/review-deferral-56/` (drivers in `bin/`, each prints usage with
`help`), one workspace and one output base per side, `--max_idle_secs=60`, `--jobs=4`,
`shutdown` after each series. The suite unit `root-suite-5f68157` was inactive throughout
(checked before every step).

- **P1-1** (`bin/p1-probe.sh <side> two`): five cold servers without `-k`, five with. Oracle and
  Blaze: one traceback without `-k` (5 of 5 each), two with `-k` (5 of 5 each); the stderr of all
  ten Blaze runs equals the oracle's after replacing the workspace path and dropping the timing
  lines.
- **P1-2** (`fail`, `fail2`, `side`: 12 + 10 + 5 runs without `-k`): runs with two dependencies'
  own errors: oracle 0 of 27, Blaze 0 of 27. 23 of 27 texts are equal; the 4 others differ in
  which single dependency's error is reported (`//de2:nopkg` once, `//de3:m1` once, `//de3:m2`
  twice), which the first review found to vary on the oracle too. Blaze's `//de3:m1` text equals
  the first review's oracle recording of the same step, and the oracle's `//de3:m2` choice differs
  between that review's recording and mine. For `//de2:nopkg` Blaze once reported the missing
  package's own error where the oracle reported the failing rule in all 7 of its recordings
  without `-k` (this review's 4, the first review's 3): one dependency's error either way, so
  not a finding by the first review's measure, but a choice the oracle has not shown.
- **Dep groups** (`deps`: cold `cquery 'deps(//top:t1)+deps(//top:top)'` then
  `dump --skyframe=deps`; build, append a target to `pkg/BUILD.bazel`, build, dump), compared with
  the first review's `cmpdeps.py` after normalising output roots:

  | Nodes | Cold | After the edit |
  | --- | --- | --- |
  | CONFIGURED_TARGET | 484 of 484 equal | 482 of 482 equal |
  | BUILD_CONFIGURATION_KEY and BUILD_CONFIGURATION | 10 of 10 | 10 of 10 |
  | ASPECT | 3 of 3 | 3 of 3 |
  | toolchain, platform and build-settings nodes | 19 of 19 | 19 of 19 |
  | GLOBS | 18 of 19; one with the same keys in another group order | the same |
  | PACKAGE | 81 of 83; two with one group in another key order | the same |

  The GLOBS and PACKAGE differences are orders Java produces from concurrent glob machines and
  an unordered set; they are not from the deferral and I did not pursue them. Other node types
  (BZL_LOAD, FILE, DIRECTORY_LISTING) differ as before this work and are outside this review.
- **Load test**: `scripts/upstream-tests/run` on the daemon wrapper of `blaze-2e043e0`, labels
  `review-deferral-56-r1` to `-r3`, targets `//src/test/shell/integration:target_compatible_with_test`,
  `//src/test/shell/bazel:bazel_java_test_jdk21_toolchain_head`,
  `//src/test/shell/bazel:local_repository_test`, while `bin/race-loop.sh` looped on two pinned
  cores. Three rounds (182 s, 192 s, 185 s): 3 of 3 targets and 131 of 131 functions pass in
  each; no log contains `panicked at`, `IllegalStateException` or `ClassCastException`. These
  are focused runs, not a suite figure.
- **Race probe**: D-1 above.

## Not checked

- No Cargo: I did not run the engine's tests, so "must fail on checkpoint 55's code" for the
  first race test is from reading both versions, and the 104-of-200 repeat check is its owner's.
- `blaze-8a38014` (checkpoint 55) was not run on the race probe; D-1's code is the same there
  by the diff (`git diff 8a38014 2e043e0` does not touch `remove_undone_newly_requested_deps`).
- The stall gate with deferred stallable deps (two tests exist; code not read), cycles through a
  deferred dep beyond `eval_registered_dep`'s wait, and rewinding paths were read only where they
  meet the deferral.
- The callers' producers below the loops (the state machines themselves) were reviewed on
  2026-12-03 and not re-read. AspectFunction's use of the dependency resolver was not read.
- How P1-2 was fixed: I measured it and did not look for the change.
