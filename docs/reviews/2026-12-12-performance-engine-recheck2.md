# Second re-check: the STOP on the performance commits, engine part (`crates/blaze_skyframe`)

Date: 2026-12-12, 21:22 to 21:34 MST (`date`). Reviewer role: engine reviewer (read-only).
Model: Fable 5.2. Re-checks N-1 to N-4 of
`docs/reviews/2026-12-12-performance-engine-recheck.md` (STOP at `27a89211`) against the owner's
answer, `docs/reviews/2026-12-12-performance-engine-response.md`, section "Answer to the re-check".

**Verdict: PASS, bound to `084c8c44`** (the code is that of its parent `dfd40d61`).
N-1, N-2, N-3 and N-4 are repaired, and the repairs add no defect I could find. Three items stay
open and do not block: OPEN-1 (S2), N-5 (S2, new), and O-2 (a crash schedule that is older than
these commits, outside the repairs, reported as the first review reported O-1). All three need
action rewinding; none is reachable from the corpus.

## What was read, and what was not

- The commit, never the working tree: an export of `084c8c44`
  (`git archive` into `~/.cache/blaze/work/review-engine-recheck2/src`) and
  `git diff 27a89211 084c8c44 -- crates/blaze_skyframe` (nine files, +763/-64), read in full.
- At the commit, in full or in the regions named below: `in_memory_graph.rs` 1-560;
  `evaluator.rs` (the stall gate 2195-2240, `eval_dep`, `compute_on_fresh_thread`,
  `compute_claimed`, `compute_claimed_now`, `evaluate_node`, `evaluate_node_once`,
  `dirty_rewind_graph_and_reset_entry`, `reset_entry`, `maybe_handle_dirty_node` 3210-3412,
  `entry_seen_in_normal_evaluation`, `register_pending_deps`, `register_done_deps`,
  `take_unstarted_claim`, `eval_undone_dep`, `release_deferred_claims`,
  `remove_undone_newly_requested_deps`, `resolve` 3904-4225, `commit_and_get_parents`,
  `signal_parents_and_enqueue_if_ready`, `signal_parents_on_abort`, `wait_for`, `find_cycle`,
  `register_deferred_deps`, `eval_registered_deps`, `eval_registered_dep`, `eval_keys`,
  `bubble_error_up` 5227-5346); `environment.rs` (`create`, `batch_prefetch`, `values_missing`,
  `get_values_and_exceptions`, `lookup_deferring`, `complete_deferred`, `lookup_or_defer`,
  `request`, `process_dep_value`, `unwrap_or_throw`, `SkyframeLookupResult`);
  `incremental_in_memory_node_entry.rs` 196-665; `dirty_building_state.rs` (`signal_dep`,
  `forget_signal_of_taken_back_dep`, `is_ready`); `abstract_in_memory_node_entry.rs` 100-160;
  the five tests of `tests/rewinding_evaluator_test.rs` named below; `catastrophic_build`.
- Every use of `DoneKind`, `.kind`, `is_undone_view`, `eval_dep`, `eval_keys`,
  `eval_registered_deps`, `wait_for`, `publish_outcome`, `set_owner`, `refresh_snapshot` in the
  crate outside `tests/`, by `grep` at the commit.
- Java at the pin: `skyframe/AbstractParallelEvaluator.java` (160-460, 795-800, 915, 975),
  `skyframe/ParallelEvaluatorContext.java` (105-131), `skyframe/SkyFunctionEnvironment.java`
  (234-280, 608-620), `skyframe/IncrementalInMemoryNodeEntry.java` (139, 267, 287, 390-391),
  `skyframe/DirtyBuildingState.java` (283-292),
  `src/test/.../skyframe/ParallelEvaluatorTest.java` (999-1044).
- **Not read:** the two new tests of `tests/deferring_lookup_test.rs` beyond their diff text
  (they answer F-2 and F-7 of the review of 2026-12-04, which is another review's); the cycle
  detectors; the working tree.
- **Not run:** no Cargo, no test, no sanitizer, and no probe. A probe was allowed and I chose
  not to run one: every changed path needs a `Reset`, which a small local workspace does not
  produce (it needs an executor that loses outputs), and a failing build without `-k` reaches
  none of the lines of N-1 to N-4. The owner's counts (558 passed, 0 failed, 118 ignored, the
  same under ASan) are the owner's claim and are not used as evidence. Every statement below is
  from reading; where a run would decide, it says so.

## N-1: repaired

`in_memory_graph.rs:501-515` (`publish_outcome_of_claim`), `:459-473` (`publish_locked`).

The function takes the node's lock once (502). Under that one hold it reads the owner (503),
reads the entry's doneness (506), and either clears the owner (507) or publishes
(`publish_locked`, 511). It unlocks (513) and only then notifies (514). `publish_outcome`
(450-455) is the same body under its own hold. A rewind is `mark_dirty` and `refresh_snapshot`
under the same lock (`evaluator.rs:3062-3072`).

Schedules (A committed K = k1; R rewinds K):

1. R before A's lock: A sees the entry not done, clears the owner, publishes nothing. Waiters
   wake with neither outcome nor owner (`wait_for_outcome_noting`, 535-538) and read `Rewound`.
2. R between A's check and A's publication: not possible, both are inside 502-513.
3. R after A's unlock: `refresh_snapshot` clears `committed_outcome` (351-359). A waiter that
   woke before R read k1, which is a legal Java order (it read the child before the rewind). A
   waiter that wakes after R finds no outcome and no owner and reads `Rewound`.
4. R, then C claims K, then A: owner is C, A returns at 503-505 and changes nothing.
5. R, C claims, C publishes "committed", then A: no owner, both done; A sets
   `committed_outcome` again, the same state. If C ended undone, A's branch at 506-507 leaves
   C's outcome in place.

The stale k1 of the earlier N-1 needs the `else` branch of `publish_locked` (467-472) with a
done outcome on an entry that is not done; from `publish_outcome_of_claim` that branch is now
entered only when `!(outcome.is_done() && !entry.is_done())`, read under the same hold.

The other callers of `publish_outcome` publish an undone outcome of a node this thread owns and
that is not done (`evaluator.rs:2615`, `:3705`, `:3807`), which a rewind does not touch
(`mark_dirty(Rewind)` of a node that is not done is a no-op, `evaluator.rs:3065-3070`), or run
in the cycle detectors after the evaluation's threads have ended. None has the gap.

Java: `setValue` and `markDirty` are `synchronized` on the entry
(`IncrementalInMemoryNodeEntry.java:139, :287`). Matches.

## N-2: repaired

`DoneKind::Rewound` is `in_memory_graph.rs:43-55`. It is created in two places only:
`wait_for` (`evaluator.rs:4610-4612`, when `wait_for_outcome_noting` finds neither outcome nor
owner) and the last branch of `eval_registered_dep` (`evaluator.rs:4859-4864`). `Pending` is
created only as the deferred placeholder (`environment.rs:21, :930`).

### Every match on `DoneKind`, and every caller of `eval_dep` / `wait_for`

| Site (at `084c8c44`) | What it does with `Rewound` | Judgement |
|---|---|---|
| `in_memory_graph.rs:130-139` `is_undone_view` | counts it as undone | right: Java's `NULL_MARKER` |
| `evaluator.rs:2545-2552` `eval_dep` after `wait_for` | root: requests the key anew; requester: returns it, sets no flag | right |
| `evaluator.rs:2308` `drain_root_queue` (the only root caller) | never sees it (2551 loops) | right |
| `environment.rs:943-954` `lookup_or_defer` (caller of `eval_keys`) | sets `restart_requested` on the node | right |
| `environment.rs:982-997` `process_dep_value` | `values_missing = true`; no `aborted`/`in_cycle`/`interrupted` flag | right (`SkyFunctionEnvironment.java:613-617`) |
| `environment.rs:1103-1117` `unwrap_or_throw` | `values_missing = true`, `None` | right |
| `environment.rs:1093-1099` `dep_value_of` | `NullMarker` | right |
| `environment.rs:710-719` `complete_deferred` | no special case; falls to `process_dep_value` | right |
| `evaluator.rs:4839-4849` `eval_registered_dep` after `wait_for` | sets `restart_requested`, returns it | right |
| `evaluator.rs:4851-4864` `eval_registered_dep`, no owner and no outcome | sets `restart_requested`, returns `Rewound` | right |
| `evaluator.rs:2888-2891` restart branch (`eval_registered_deps`, result dropped) | the flag is cleared at 2894 anyway | right |
| `evaluator.rs:3312-3329` `maybe_handle_dirty_node` (caller of `eval_keys`) | skipped: the node goes on | right, see below |
| `evaluator.rs:3685-3690` `eval_undone_dep` after `wait_for` | `None`: the node runs again (`register_done_deps` set the flag at 3600) | right |
| `evaluator.rs:3650` `undone_kind`, `:87-93` `worse_undone_kind` | never reach it (3686 returns first; a node's outcome is never `Rewound`) | right |
| `evaluator.rs:3837` `remove_undone_newly_requested_deps` after `wait_for` | result dropped, doneness read again at 3840 | see OPEN-1 |
| `evaluator.rs:3761` filter of the take-back | `only_deferred` selects `Pending` only | right; the earlier "Also" note is closed |
| `evaluator.rs:3429-3435` `entry_seen_in_normal_evaluation` | passes it through | right |
| `evaluator.rs:5302` bubbling, `:2748`, `:3320-3327` | read node outcomes or the merged kind, never `Rewound` | right |

`wait_for` has four callers (2545, 3685, 3837, 4841) and `eval_dep` three (2308, 2551, 4874);
`eval_keys` two (`environment.rs:943`, `evaluator.rs:3312`). No caller folds `Rewound` into a
wrong arm.

### Was the requester signalled? (what the dirty check's reading rests on)

Yes, in every route. `Rewound` needs `ALREADY_EVALUATING` at the registration (the entry was not
done, under its lock) and later a node with neither owner nor outcome. Only a commit followed
by a rewind gets there: an undone outcome is not cleared by a rewind (3065-3070), and an owner
is cleared without an outcome only by `in_memory_graph.rs:506-507`. That commit is later than
the registration, so `set_value` returned the requester (an `ADD` or a `CHECK` operation of
this evaluation), and the committing thread signals the parents
(`evaluator.rs:4050` / `:4084` / `:3399`) before it reaches its publication or release
(`:2666`). The waiter observes the release under the node's lock, after the signal.

### Against Java

A dep rewound between its signal and the parent's read:

- A function. Java: the signalled parent runs, `batchPrefetch` finds the dep undone
  (`SkyFunctionEnvironment.java:263-264`), `handleUndonePreviouslyRequestedDep` resets and
  re-enqueues it (`AbstractParallelEvaluator.java:448-449, :795-800`). Blaze: the request
  returns `None` with `values_missing` set and `restart_requested`; `evaluate_node_once` takes
  the restart branch before `resolve` (`evaluator.rs:2869-2900`), whatever the function
  returned; the next run's `batch_prefetch` finds the dep undone, notes
  `BUILDING_PARENT_FOUND_UNDONE_CHILD` and resets (`environment.rs:264-277`,
  `evaluator.rs:2822-2826`); the run from scratch registers with the dirty dep
  (`NEEDS_SCHEDULING`, or waits for the thread that rebuilds it). Same result. If the dep was
  rebuilt meanwhile, the prefetch reads the new value, as Java's would.
- A dirty node checking old deps. Java: the commit's signal makes it ready and it goes on in
  `maybeHandleDirtyNode` without reading the dep (`ParallelEvaluatorContext.java:120-129`,
  `AbstractParallelEvaluator.java:232-345`); if it then needs rebuilding, the environment finds
  the dep undone and resets it. Blaze: `evaluator.rs:3320` skips `Rewound`, the readiness check
  at 3348 holds by the signal, and a rebuild goes through the same `batch_prefetch`. Same
  result. The stale `restart_requested` of the earlier finding is gone (`eval_dep` sets none).

Both paths of the earlier finding: P1 (rewound while the waiter sleeps) ends at
`in_memory_graph.rs:535-538`; P2 (rewound before the waiter enters `wait_for`) ends at the same
lines on the first pass of the loop. Both now read `Rewound`.

## N-3: repaired (S4)

`evaluator.rs:2234-2237`: a node waiter counts as runnable on `seen`, an outcome, or no owner.
That is `wait_for_outcome_noting`'s exit condition (`in_memory_graph.rs:531-538`) word for
word, so it cannot hold the gate for a waiter that will not run. No test; I did not re-derive
the owner's argument that no `Reset` exists while the gate is closed, and nothing here depends
on it.

## N-4: repaired (S4)

`tests/engine_test.rs:923-924`: the comment says the pool belongs to the `Run` and was joined
when `eval` returned.

## The other owed items

- `tests.rs:1397-1438` `catastrophic_build`: the cases (false, true), (true, false),
  (true, true) are Java's `@TestParameter keepGoing`, `keepEdges` with
  `Assume.assumeTrue(keepGoing || keepEdges)` (`ParallelEvaluatorTest.java:999-1006`). The
  assertions are unchanged.
- `evaluator.rs:270-271, :279-280`: the three skip comments now name the files that hold the
  ports (`graph_traversing_helper.rs`, `short_circuiting_cycle_detector.rs`, both present).

## The tests

All by reading. Each would fail on the code of `27a89211` for the earlier finding's reason.

- `rewound_between_the_publication_check_and_the_publication` (`:1871`). On the commit the
  hook runs under the node's lock: "p" blocks in `node.snapshot()` until A has published, then
  rewinds; "y" waits for p's rebuild: `w:k1`, `p:k2`, `y:k2`, two calls. With the hook in the
  old gap: p rewinds and claims inside the gap, A's `publish_outcome` stores k1 as
  `other_outcome`, "y" reads it at `eval_dep`'s `outcome_entry()`. It is a white-box test: it
  detects the gap only if the hook stands in it. That is the nature of a pinned schedule, not a
  fault.
- `rewound_while_waited_for_the_waiter_sees_values_missing` (`:2034`, P1) and
  `rewound_before_the_waiter_waits_the_waiter_sees_values_missing` (`:2044`, P2). "x" reads
  `values_missing()` and then `expect`s the value, as Java's functions do. On the old code "x"
  got `Pending`, `values_missing()` was false, and the `expect` panicked. P2 holds "x" in the
  graph listener between its registration and its wait. The state "x" then finds (no owner, no
  outcome) is the one of the earlier finding's P2, reached by "rewound, then released" instead
  of "published, then rewound"; the code under test cannot tell them apart.
- `dirty_parent_of_a_dep_rewound_while_it_waited_goes_on` (`:2056`). Two builds; in the second
  "d" is dirty and registers a `CHECK` with "k" while A rebuilds it. On the old code "d" ended
  `InCycle` with no cycle. On the commit: `w:k2`, `d:k3`, `p:k3`, three calls.
- The pin of `rewound_and_reclaimed_between_commit_and_publish` (`:1609`): "x" now waits for
  `k_started` before it asks. Without it "x" could claim "k" first and become A, which the
  assertions (`w:k1`) do not describe. The five assertions and both hooks are unchanged. It is
  a repair of the test, not a weakening.

## OPEN-1 (S2, not blocking): confirmed, and worse on two routes than the owner expected

`evaluator.rs:3747-3862`. The owner's description is right: a deferred dep that committed
(signalling the node) and was rewound before the take-back reads it is taken back without its
signal (`:3812-3816`, `:3817-3820`, `:3836-3843`), so the node keeps one signal more than its
deps.

- **A fourth branch.** `:3783-3790`: a dep of the last build that the node found *done* when it
  registered (no `CHECK` added), rewound since, and claimed unstarted by another registration.
  `take_back_check` returns false, which its own doc names
  (`incremental_in_memory_node_entry.rs:349-350`), and the `check_state!` fails:
  `IllegalStateException: No CHECK of ... on the unstarted claim`. The comment at `:3784` ("a
  claim nobody started is not done, so it holds this registration's CHECK") is false for that
  schedule. The same schedule panicked inside `take_back_check` at `27a89211`, so this is not
  new.
- **What the extra signal does.** `DirtyBuildingState::is_ready` panics when the signals exceed
  the deps (`dirty_building_state.rs:486-495`, Java `DirtyBuildingState.java:285-292`), and
  `has_unsignaled_deps`, `signal_dep`, `set_value` and `reset_evaluation_from_scratch` all call
  it.
  - Child error without keep_going (`:4111`): nothing reads the count afterwards. The node is
    not committed, bubbling does not read it (`:5227-5346`), and the next evaluation deletes the
    in-flight node. No effect.
  - `Reset` (`:2853`): the very next line, `:2857` `has_unsignaled_deps()`, panics. The owner
    expected the reset to clear the count; it does not get that far.
  - Throw without keep_going with a dep deferred (`:3967`): the owner says a dep read as
    `Rewound` never gets there, which is true, but a dep still `Pending` (deferred, never
    completed) does. The node then commits its error and `set_value`'s check
    (`incremental_in_memory_node_entry.rs:224-229`) panics, or `register_pending_deps`' signal
    does first.
- **Reach.** Not without rewinding: within an evaluation only
  `dirty_rewind_graph_and_reset_entry` makes a done node not done. And not with it today: the
  functions that defer are `PackageFunction` (globs) and the state-machine driver's users
  (`blaze_sky_loading`, `blaze_sky_analysis`, `blaze_build_config`), whose deferred deps are
  loading and analysis keys; rewind graphs name action, artifact and nested-set keys only
  (`blaze_sky_exec/src/rewinding/action_rewind_strategy.rs`). So it is masked: S2. It does not
  block. It is owed with a test (count the signal of a dep that is not done now but signalled
  earlier) before a function that defers requests a rewindable key.

## New findings

No S1 and no S3 in the repairs.

### N-5 (S2, not blocking). The restart on `Rewound` does not ask whether the node's other deps signalled

`environment.rs:946-952`, `evaluator.rs:2869-2900`, `:2822-2826`,
`incremental_in_memory_node_entry.rs:630-631`.

A function requests K and L. K comes back `Rewound` (it signalled). L ends undone while the
evaluation goes on, which only `InCycle` does: it never signals. `restart_requested` is set,
the restart branch returns `None` (its `has_unsignaled_deps` guard at 2895 applies only with
deferred deps), `evaluate_node` runs the node again (it is neither interrupted nor aborting),
`batch_prefetch` finds K undone, and `reset_evaluation_from_scratch` fails its check
`!has_unsignaled_deps()`: a crash. Java re-enqueues the parent only when every dep it
registered with has signalled (`ParallelEvaluatorContext.java:124-127`), so its node stays in
flight and the cycle detector reports it. The older restart route has this case
(`NodeState::undone_dep`, `evaluator.rs:3601-3613`); the new one does not. Reach: a cycle and a
rewind under one node in one keep_going evaluation. Masked, and the same held at `27a89211`
(where the path crashed earlier). One line in the restart branch would close it.

### O-2 (outside the repairs, not part of the verdict; S1 by its effect). A waiter can be woken by another claim's publication before its own signal

Not introduced by these commits or by the fix of O-1: the same schedule exists at `aad6e198`.
Reported as the first review reported O-1. By reading only; the run that decides is a test
that holds A in a graph listener on the `Signal` of W (`Order::Before`) until C has published.

`evaluator.rs:4428-4467` (`set_value`, then the progress receiver), `:4475-4499` (the signal
loop, outside K's lock), `:2545`, `in_memory_graph.rs:531-534`.

1. W registers with K while A evaluates it (`ALREADY_EVALUATING`) and sleeps in `wait_for`.
2. A: `set_value(k1)` returns W among the parents. A is descheduled before `signal_dep(W)`.
3. R's `Reset` rewinds K. R's next run claims K on C, computes k2, commits (the new elements are
   R's registration only, so C does not signal W) and publishes.
4. W wakes on C's publication with k2, a committed outcome, and goes on. Its entry has one dep
   and no signal: its `set_value` fails `Has unsignaled deps`
   (`incremental_in_memory_node_entry.rs:224-229`), or, for a dirty parent, the check at
   `evaluator.rs:3348-3354` fails. The evaluation crashes.

Java's parent runs only when signalled, so it cannot read K early. The engine's rule "an
outcome is published after its signals" (`evaluator.rs:4808-4812`) holds per claim; a waiter
that registered under A's claim and wakes on C's is outside it. The window is all of C's
evaluation of K inside A's gap between `set_value` and one `signal_dep`, far narrower than
N-1's was, and it needs two consumers that lose the same output. Worth the owner's look at the
next unfreeze, with the test above.

### S4

- **S4-a.** `evaluator.rs:2870-2874`: the comment of the restart branch says the thread that
  registered the undone dep "evaluated it, and it signalled this node". On the `Rewound` route
  nothing evaluated it again; the next run's prefetch resets the node.
- **S4-b.** `in_memory_graph.rs:43-55`: the doc of `Rewound` says "before its outcome was
  published". The kind is also the answer after "published, then rewound" (P2) and, in
  `eval_registered_dep`, for a dep that was done at the registration and rewound since. Both
  signalled the node, so the two readings hold; the text is narrower than the code.
- **S4-c.** A function that reads a `Rewound` dep and returns a `Reset` in the same run leaves
  `restart_requested` set (`evaluator.rs:2841-2867` returns before the flag is read), and the
  run after the reset is discarded once. Java's function does not return a `Reset` with a value
  missing; one extra run, no wrong result.

## Verdict

**PASS at `084c8c44`.**

- N-1: repaired. N-2: repaired, every reader of `DoneKind` and every caller of `eval_dep` and
  `wait_for` checked. N-3, N-4: repaired.
- The four new tests test what they claim; the O-1 test was repaired, not weakened.
- Open, not blocking: OPEN-1 (S2, masked; a crash on its `Reset` and throw routes, no effect on
  the child-error route), N-5 (S2, masked), O-2 (older than these commits; a crash schedule
  under rewinding), S4-a to S4-c.
- Not covered: no run of any kind; the deferring-lookup tests and the F-2/F-3/F-7 changes
  beyond the lines named under OPEN-1.

**PASS, bound to `084c8c44`.**
