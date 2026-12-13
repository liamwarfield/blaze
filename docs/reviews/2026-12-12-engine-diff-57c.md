# Re-check: the engine from checkpoint 57b to checkpoint 57c (repairs of NEW-1, N-5, O-2, OPEN-1)

- Role: read-only reviewer, the engine-diff role of `docs/reviews/2026-12-12-engine-diff-57b.md`.
  Model: Fable 5.2.
- Commit read: `b8fa4226` (checkpoint 57c). Base: `084c8c44` (checkpoint 57b). Subject:
  `git diff 084c8c44 b8fa4226 -- crates/blaze_skyframe` (7 files, 846 lines added, 68 removed).
- I read the commit, not the tree (`git show`, `git diff`, `git grep`; copies of three files of
  the commit under `~/.cache/blaze/work/review-engine-diff-57c/`). Rust line numbers are at
  `b8fa4226`; Java lines are at the pin.
- I ran no Cargo, no test and no probe, and edited nothing but this file. The owner's test
  counts are the owner's; every "fails without the repair" below is by reading.
- Clock (`date`): started Sat Dec 12 23:49 MST 2026, report written 23:58.
- Verdict: **PASS**, bound to `b8fa4226`. The blocking finding NEW-1 is repaired. One residual
  of OPEN-1 stays open (R-1, S2, rewinding only, not blocking).

## State of the earlier findings

| Finding | State at `b8fa4226` |
|---|---|
| NEW-1 (S1, blocking) | **Repaired** (section 1) |
| N-5 (S2) | **Repaired** (section 2); one S4 on the kind it returns |
| O-2 (S2) | **Repaired** (section 2) |
| OPEN-1 (S2) | **Repaired for the five states the code names; one further state still wrong: R-1** (section 3) |
| NEW-2 (S2) | **Answer accepted**; the deviation stays, documented; one S4 on its note (section 4) |
| S4, `keep_unstarted_claims` always `true` | Done: the parameter and the dead branch are gone (`evaluator.rs:3806-3812`) |
| S4, `lib.rs` "Not ported" lists two ported items | Done: both lines removed |
| S4, `visit_value_and_direct_deps` without a note | Done: `walkable_graph.rs:47-50`, `:125-126`, with the lock rule |
| S4, `is_java_error` without a note | Done: `evaluator.rs:5816-5820` |
| S4, `restart_requested_with_a_dep_deferred` asserts `>= 2` | Done: `assert_eq!(builders.runs("p"), 2)` |
| S4-a, S4-b of the performance re-check | Done: the two comments now cover the `Rewound` route (`evaluator.rs:2891-2897`, `in_memory_graph.rs:43-48`) |
| Residual of F-5 (S2) | Not touched by this diff; open as before |

## 1. NEW-1: repaired

**The repair.** `Run::unsignalled_rdeps` (`evaluator.rs:1698`): for a node marked clean with an
error without keep_going, the reverse deps its `markClean` returned
(`evaluator.rs:3428-3434`), recorded before either return of that branch. The take-back reads
it for a dep it finds done (`evaluator.rs:3932-3945`) and counts no signal for a recorded pair.

**Against Java.** `AbstractParallelEvaluator.java:350-368`: `markClean`, replay, `evaluated`,
then `preventNewEvaluations` and return or throw, with `signalParentsAndEnqueueIfReady` only at
:370. The Rust branch is the same sequence, and the record sits between `evaluated` and
`prevent_new_evaluations`. The recorded set is `rDepsToSignal`, which holds every parent that
added or checked its reverse dep in this evaluation
(`ReverseDepsUtility.consolidateDataAndReturnNewElements`), so a parent of the last build that
registered with a `CHECK` is in it too.

**Every way a dep is found done, and its signal count.**

| How the dep became done | Did it signal the node | What the take-back does |
|---|---|---|
| Committed by a claim (`set_value`) while the node was registered | Yes, normal or fail-fast (`signal_parents_on_abort` signals every parent that is not done, `ParallelEvaluatorContext.java:108-118`) | Waits for the publication, counts one |
| Marked clean, no error or keep_going | Yes (:370) | Counts one |
| Marked clean with an error, no keep_going, node registered before the mark | No | In the set: counts none |
| The same, node registered after the mark | Yes, at the registration (`Done`) | Not in the set (the set is the mark's own list, taken under the dep's lock): counts one |
| Done before the node registered (any evaluation) | Yes, at the registration | No owner, no outcome: no wait, counts one |
| Completed through `complete_deferred` | As the rows above; its entry is no longer `Pending`, and `st.deferred` is taken, so only the throw route selects it | As the rows above |
| Not committed (not the first error, aborted, in a cycle) | No | Not done: counts none (unchanged) |
| Rewound after it signalled | Yes | Section 3 |

**No race on the set.** A take-back that finds the dep done before its publication waits for
the outcome: between `mark_clean` and the publication the owner is set and
`committed_outcome` is false (`claim` clears it, `in_memory_graph.rs:358`), so `in_flight` is
true (`evaluator.rs:3922`), and the cycle exit of `wait_for` also waits when the dep is done
(`evaluator.rs:4703`). The record is made before the branch returns, so before the publication
(`evaluator.rs:2687`). A take-back that runs before the mark removes its reverse dep (or its
`CHECK`) under the dep's lock and is not in the mark's list. Lock order is the dep's lock, then
the set (`evaluator.rs:3931-3941`); the insert holds the set's lock only.

**No double count, no lost signal.** A pair is recorded only on the path that signals nobody,
and only for a parent that registered before the mark, when the dep was not done. The one way
a recorded parent could later be signalled by the same dep is a second registration after a
take-back; the take-back never selects that dep again (a done dep is not an undone view; the
evaluation is aborting from the mark on). An errored node is not rewound
(`evaluator.rs:3104-3106`), so its record is not replaced.

**Lifetime.** A field of `Run`, made per evaluation (`evaluator.rs:929`, `:1751`) and dropped
with it.

**The test.**
`deferred_dep_verified_clean_with_an_error_without_keep_going_is_taken_back_without_a_signal`
(`tests/deferring_lookup_test.rs`) builds schedule A of the 57b report with a hold after
`MarkClean`, in both variants (no other dep; a signalled dep and a pending done dep). Without
the repair the take-back waits for the publication, finds the dep done and counts one: `no
signal to take back` in the first variant, as the owner reports, and a count one low in the
second. Its expectations (an error result, `d` not run again, `n` run once) follow from Java;
it does not assert which error wins, which is right for a race.

## 2. N-5 and O-2: repaired

**N-5.** `evaluator.rs:2918-2938`: the restart branch now ends the node whenever a registered
dep has not signalled, with or without deferred deps (Java re-enqueues only a ready parent,
`ParallelEvaluatorContext.java:124-127`). The test
`rewound_dep_beside_a_dep_in_a_cycle_does_not_run_the_node_again` forces the schedule of the
finding; without the repair `x` runs again and `reset_evaluation_from_scratch` fails, so
`x_calls == 1` and the cycle error cannot both hold. Expectations from Java.

S4 on it: the new return takes its kind from `st.aborted_dep` and `st.in_cycle_dep`
(`evaluator.rs:2928-2932`) and comes before `evaluate_node` reads `NodeState::undone_dep`
(`evaluator.rs:2768`), so a dep found undone at a registration that ended `InCycle` or
`Interrupted` now ends the node as `Aborted`, and `st.interrupted_dep` is not read. I found no
observable effect (the kinds label in-flight nodes only, and the interrupt is read from the
evaluator's flag at `evaluator.rs:1867`). Use `undone_dep`'s kind when it is set.

**O-2.** `InFlightState::claim_generation` and `superseded_unpublished`
(`in_memory_graph.rs:205-218`): a claim made while another thread's claim still owns the node
counts it as superseded (`:357-373`); the superseded claim's publication only uncounts it
(`:583-598`); a waiter gets no answer while the count is not zero (`:646-653`). The test
`waiter_of_a_superseded_claim_waits_for_its_signal` is the test of section 2 of the 57b report
(the hold on `Signal` `Before`, the timeout that fails instead of hanging). Without the repair
`x` wakes on the second publication and commits with `k` unsignalled. I found no way to count
a superseded claim without a rewind: a node answers `NEEDS_SCHEDULING` with an owner only
after that owner's commit was rewound, and `take_unstarted_claim` now claims before it clears
the unstarted mark (`evaluator.rs:3685-3686`), so it bumps nothing. The waits added
(`wait_for_signals_of_claim`) are taken with no node lock held, and the thread they wait for
only signals and publishes.

## 3. OPEN-1: repaired except one state (R-1)

The take-back now asks whether a dep that is not done signalled the node before it was rewound
(`evaluator.rs:3858-3866`): read `Rewound`; done at the registration; the claim the node
registered under was superseded; that claim published and nobody claimed the dep again; that
claim committed and has not published. Each of these is right by reading, including the
"fourth branch" of the performance re-check (no `check_state!` on an unstarted claim any
more, because the branch is taken first). The two tests
(`throw_…` and `reset_takes_back_the_signal_of_a_deferred_dep_rewound_after_it_signalled`)
cover the state "published, rewound, not claimed again" on both routes and fail without the
repair (`has_unsignaled_deps` or the commit's check).

### R-1 (S2, not blocking): the claim generation starts again after the in-flight state is freed

**Where.** `in_memory_graph.rs:228-238` (`InFlightState::is_empty` does not look at
`claim_generation`), `:257-265` (`gc_inflight`), `:529-536` (`publish_locked` frees the state
of a committed node), `:365` and `:376-378` (a new state counts from 0, so every first claim
after a publication is generation 1); read at `evaluator.rs:3862`.

**Schedule.** Keys as in the OPEN-1 tests, but `p` requests `d` again in its second run:

1. `n` defers `d` while thread A computes it: registration `(false, 1)`.
2. A commits `d` (signals `n`) and publishes: the in-flight state is freed.
3. `p` reads `d`, rewinds it, runs again and claims `d`: a new state, generation 1 again. Its
   function is running (or the claim is unstarted, or it ended without a commit).
4. `n` throws without keep_going, or returns a `Reset`. In the take-back
   `claim_generation() != generation` is false, `owner` is set and `committed_generation` is
   `None`: `signalled_before_rewind` is false, and the dep is handled as one that never
   signalled (`evaluator.rs:3899-3903`, or `:3882-3897`, where a dep of the last build fails
   `No CHECK of … on the unstarted claim`).

**Effect.** `n` keeps one signal more than its deps: `is_ready` fails at its commit or at
`has_unsignaled_deps` (the effects the performance re-check lists under OPEN-1). Java never
registered the dep (`SkyFunctionEnvironment.java:854`).

**Why S2 and not blocking.** It is OPEN-1's own input in the one order the repair misses, and
needs a rewind of a deferred dep. At the commit the functions that defer are in
`blaze_sky_loading`, `blaze_sky_analysis` and `blaze_build_config`, and a `Reset` comes only
from `blaze_sky_exec/src/rewinding/action_rewind_strategy.rs`, so no deferred dep is
rewindable today. O-2 is not affected: a superseded claim has not published, so its state is
alive and the count goes on.

**Fix I expect.** Keep the generation where it outlives the in-flight state (a field of
`NodeState`, or a state that is not freed while its generation is not zero), and a third
OPEN-1 test in which `p` claims `d` again before `n` ends.

## 4. NEW-2: the answer is accepted

Java compares the exceptions' classes and messages (`ErrorInfo.java:145-156`). Rust compares
the `Debug` text and the `Display` text (`error_info.rs:38-45`). The owner's three points hold:
`dyn Error` gives no class identity; comparing less than the full `Debug` text could call
equal what Java calls unequal, which would prune a change Java does not prune; the present
comparison can only be unequal where Java is equal, which moves a version and re-evaluates
parents to the same results. The exact comparison needs a class identity on `SkyError`, a
change outside the engine; the owner's proposal of a separate task is the right place for it.
The finding is closed as a documented deviation.

S4: the note at `error_info.rs:24-27` says what stands for the class but not that it compares
more than Java and in which direction it errs. One sentence.

## 5. New findings inside the repairs

- S1: none.
- S2: **R-1** (section 3).
- S3: none.
- S4: the kind of the N-5 return (section 2); the note of NEW-2 (section 4);
  `commit_and_get_parents` sets `committed_generation` whenever the node has an owner
  (`evaluator.rs:4537-4541`), and only `publish_outcome_of_claim` clears it, so a node the
  cycle detector commits while an unstarted claim still owns it keeps its in-flight state
  (`publish_locked` does not clear the field). No wrong behaviour follows: the field is read
  only for a dep that is not done or has an owner.

**The owner's "not touched" claim**, checked with the diff only: `dump.rs` and
`grouped_deps.rs` are not in the diff; the last hunk of `in_memory_graph.rs` ends at old line
533, so old lines 560-840 are unchanged; `environment.rs` has two hunks (the `DeferredDep`
field at old 82 and the registration at old 918), neither in `complete_deferred`, and the
callers' loops are outside the crate and outside the diff. The claim holds.

## Not covered

- No test run and no probe by me (the guard unit was active the whole time). NEW-1's window is
  tens of microseconds per build, so a probe would not have decided it; the verdict stands on
  the reading and on the owner's test.
- R-1 has no reproduction; it is by reading.
- Not read again: what the earlier rounds found faithful (`eval_registered_dep`, error
  bubbling, the cycle detectors, the stall gate). `DirtyBuildingState.java:285-292` is cited
  from the performance re-check, not re-read.
- The owner's numbers (lib 563 passed, 0 failed, 118 ignored; the AddressSanitizer run) are
  not verified by me.

## Verdict

**PASS**, bound to `b8fa4226`.

Open, not blocking: **R-1** (S2, rewinding only; owed before a function that defers requests
a rewindable key, with OPEN-1's third test), the residual of F-5 (S2), three S4.
