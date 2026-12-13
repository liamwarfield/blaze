# Response: review of the deferring lookup at checkpoint 56 (D-1 to D-4)

I3, owner of blaze_skyframe, 2026-12-04. The review is
docs/reviews/2026-12-04-deferring-lookup.md, STOP on D-1. These fixes are in the working tree
after `2e043e0`. The binary used below is `~/.cache/blaze/work/i3/bin/blaze45`, built at 06:01
from the tree.

## D-1 (S1): a throw without keep_going with a deferred dep done by another thread

**Cause.** The review is right. `remove_undone_newly_requested_deps` took back only the deps that
were still not done (`if dep_state.entry.is_done() { continue; }`). That reads the dep's
doneness now, not what the function saw. A deferred dep that another thread had committed stayed
in the node's temporary deps with `requested[D] = PENDING`, and the commit failed with "N had not
done D".

The second half is the same window as race (1): the dep's done snapshot is visible before its
signal to the node.

**Fix** (`crates/blaze_skyframe/src/evaluator.rs`, `remove_undone_newly_requested_deps`). This is
Java's `removeUndoneNewlyRequestedDeps` (SkyFunctionEnvironment.java:853):

- **What is removed.** The set is what the function saw at the request: the deps whose
  `requested` entry is an undone view (`PENDING` for a deferred dep, or the undone outcome a
  blocking request returned). Current doneness is never consulted.
- **Each registration is taken back** as if it had never been made, which is Java's state, since
  Java registers a run's deps only after the function returns:
  - **An unstarted claim** (a deferred dep nobody started) is taken and released with an undone
    outcome. It is never evaluated and never signals.
  - **A dep another thread evaluates and has not committed:** the reverse dep is removed under
    the dep's lock. Its commit reads its reverse deps under that lock, so it will not signal the
    node.
  - **A committed or ended dep, or a dep of the last build that is being evaluated:** if an owner
    is still on it, its outcome is waited for (`wait_for`). The owner publishes the outcome after
    its signals, so none is in flight afterwards. If the dep is done, its one signal is taken
    back (`DirtyBuildingState::forget_signal_of_taken_back_dep`, a Blaze-only method: Java never
    has such a signal). The reverse dep is then removed, except for a dep of the last build,
    whose reverse dep `commitAndGetParents` handles as in Java.
  - **A dep done before this evaluation** (no owner, no outcome) signalled the node at its
    registration. That signal is taken back without a wait.
- The dep leaves the node's temporary direct deps, and the environment's dep groups.

**Engine test.** `deferring_lookup_test::throw_without_keep_going_takes_back_a_deferred_dep_another_thread_finished`
runs two cases:
1. The dep is committed by another root while a graph listener holds its signal to the node for
   300 ms, and the node throws inside that window.
2. The signal is delivered before the throw.

Both end with the node's own error committed, without the dep as a dep or the node as its reverse
dep. With the old `is_done()` skip put back, case 1 fails at once with `IllegalStateException:
Has unsignaled deps` (the second half of D-1). The test is deterministic.

**Every other place that reads a dep's doneness after the request, and what it does now:**

| Place | What it does now | Verdict |
| --- | --- | --- |
| `eval_registered_dep` (`complete_deferred`) | Uses the snapshot only for a dep whose registration answered Done (it signalled then). Otherwise it takes the unstarted claim, reads the published outcome, or waits for the owner. The fallback of a done snapshot with no owner and no outcome can only be a dep done before this evaluation. | Fixed in race (1); no window |
| `complete_deferred`: whether the informees run (`blocks`) | Reads the current snapshot to decide whether the request blocks. A dep done but still signalling makes it skip the informees for a wait that is only the end of that signalling. | Scheduling only; no effect on registration or signals |
| `eval_registered_deps` / `eval_keys`: which deps go to helper threads | Reads doneness to pick the deps that need a thread. Each dep is then handled by `eval_registered_dep` / `eval_dep` under its lock. | Scheduling only |
| `register_deferred_deps`, `register_done_deps`, `eval_dep` | The registration's answer (`addReverseDepAndCheckIfDone` / `checkIfDoneForDirtyReverseDep`) under the dep's lock. | Java reads doneness at registration too (`enqueueChild`, `maybeHandleUndoneDepForDoneEntry`) |
| `register_done_deps` → `eval_undone_dep` | A dep done at the request and undone at registration (rewound): reads the outcome, then the owner (wait), then restarts the node. | Java's DEP_NOT_DONE path; outcome-based, no snapshot read |
| `lookup` / `lookup_or_defer`: the first snapshot read; `batch_prefetch` | These are the request itself (Java's `graph.get` at the request) and the reading of previously requested deps at environment creation. | Java's |
| `entry_seen_in_normal_evaluation` | Uses the entry the request returned and whether it was done then (`was_done`). It does not re-read the node. | What was seen |
| `wait_for` (cycle branch), `signal_parents_on_abort`, `bubble_error_up` | Read the awaited node's or the parent's state, not a requested dep's. | Java's |
| `remove_undone_newly_requested_deps` for a blocking request's undone deps | The same rule as for deferred deps (above). | Fixed with D-1 |

**Still to run, after root's suite** (the suite unit is active; no servers or Cargo now):
- the reviewer's probe, 60 runs pinned to two cores and 60 unpinned, with zero crashes;
- reuse-check, all scenarios;
- the 19 suite targets under load.

The results will be added below.

## D-2 (S2): `complete_deferred` emptied the list before the pre-fetch informee could fail

Fixed (`crates/blaze_skyframe/src/environment.rs`, `complete_deferred`). The informee runs while
the deferred deps are still the function's. If it fails (`Interrupted`), the function returns
with them pending, and the end-of-function rules release their claims (the interrupt rule).

## D-3 (S2): the `Reset` and `restart_requested` exits come before the deferred-dep rules

**My first answer was wrong.** I said no code change was needed. The test I then wrote shows
otherwise: a function that returns `Reset` with a dep deferred and not done ended with no result
for its key (`IllegalStateException: No result for keys [p]`). The deferred dep had been
registered and had not signalled, so the `Reset` exit's `has_unsignaled_deps` check (Java's
check for partial reevaluation) ended the node as aborted, in flight.

**Fix** (`evaluator.rs`, the `Reset` exit of `evaluate_node_once`, and
`remove_undone_newly_requested_deps` with a new `keep_unstarted_claims` parameter). Java never
registers the newly requested deps of a run that returns `Reset`
(AbstractParallelEvaluator.java:569-579). So, before that check, the deferred deps' registrations
are taken back with the same per-dep rules as D-1. The one difference: a claim nobody started is
not released with an ending outcome, because the evaluation goes on. Only the reverse dep is taken
back, and the claim stays for the next request of the dep, which evaluates it
(`take_unstarted_claim`). If nothing requests the dep again, it stays in flight with no reverse
dep, and the next evaluation deletes it. That is the state option B already leaves for released
claims, where Java never creates the node.

**Tests** (`deferring_lookup_test.rs`):
- `reset_with_a_dep_deferred_reruns_and_evaluates_the_dep_once` (with one thread and with two,
  8 runs): the re-run takes the claim. The dep runs once, the node's groups are `[s] [x]`, and
  each dep's only reverse dep is the node.
- `reset_with_a_dep_deferred_that_the_rerun_does_not_request` (6 runs): the dep is not run, has
  no reverse dep, and a later evaluation of it evaluates it.

Both failed before the fix (the first with the error above) and pass after it.

The `restart_requested` exit is as I described: the re-run's previously requested deps hold the
deferred group, and its requests take the unstarted claims. It is covered by
`deferred_dep_rewound_before_completion_restarts_the_function`.

No Blaze function both defers and resets today, so the product could not reach this path. The
binary of the D-1 probe (`blaze45`) does not have this fix; `blaze46` (below) does.

## D-4 (S4)

- **`no_done_deferred_dep_stays_in_flight` races for its window.** After the fix, the enqueue
  happens under the dep's lock, before the claim can be taken, so there is no window left for a
  listener to hold. The test asserts the invariant after many contested rounds. Against the old
  order it would fail only when a contender came in the gap, which the review rightly calls
  racing. Holding the old gap would need a test hook between the lock's release and the enqueue,
  inside a code path that no longer exists.
- **An interrupted semaphore re-acquire.** This concerns the analysis thread's informees in
  `ConfiguredTargetFunction` (blaze_sky_analysis), not the engine: whether a failed `post_fetch`
  leaves the permit count as Java's `compute` finally does. Root routes it.

## Other changes in the same tree (sites, not from this review)

- `ErrorInfoValue.equals` ported.
- `ShortCircuitingCycleDetector` ported (`detect_cycles` false).
- `Instant.toString` before 1970 and after 9999 ported (tested up to `Instant.MAX`/`MIN`).
- `GraphTraversingHelper` ported with its two Java tests.
- Three more test stubs ported.
- blaze_skyframe `unported!` 10 → 6. The four that remain wait for the restart model
  (docs/skyframe-restart.md); the other two are the printer registry's loud failures for value
  types without a printer.
- `unimplemented!` 119 → 114.
- Five rows in `~/.cache/blaze/work/i3/not-applicable.tsv` (SkyKey-interner identity,
  `hashCode`, `validateExceptionType`).
- The engine's library suite: 533 passed, 0 failed, 129 ignored.
