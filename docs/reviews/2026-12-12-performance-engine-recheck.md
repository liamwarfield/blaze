# Re-check: the STOP on the performance commits, engine part (`crates/blaze_skyframe`)

Date: 2026-12-12. Reviewer role: engine reviewer (read-only). Model: Fable 5.2.
Re-checks `docs/reviews/2026-12-12-performance-engine.md` (STOP at `aad6e198`) against the
owner's answer, `docs/reviews/2026-12-12-performance-engine-response.md`.

**Verdict: STOP, bound to `27a89211`.** S1-1 is repaired. Two blocking findings, both in the
fix of O-1 that the same commit carries: **N-1** and **N-2**.

## What was read, and what was not

- `git diff aad6e198 27a89211 -- crates/blaze_skyframe`: `evaluator.rs` and
  `in_memory_graph.rs` in full (702 and 190 diff lines). `8e398a20..27a89211` changes nothing in
  the crate, so the code judged is that of `8e398a20`.
- Committed files at `27a89211` (`git show`), in the regions named below: `evaluator.rs`
  (`BatchPool`, `eval_dep`, `compute_on_fresh_thread`, `compute_claimed`, `compute_claimed_now`,
  `evaluate_node`, `evaluate_node_once`, `dirty_rewind_graph_and_reset_entry`,
  `maybe_handle_dirty_node` lines 3296-3349, `register_done_deps`, `eval_undone_dep`,
  `remove_undone_newly_requested_deps`, `signal_parents_and_enqueue_if_ready`, `wait_for`,
  `find_cycle`, `eval_registered_dep`, `eval_keys`, `eval_batch`, the stall gate's accounting),
  `in_memory_graph.rs` lines 150-494, `environment.rs` (`values_missing`, `lookup_or_defer`,
  `request`, `process_dep_value`, `unwrap_or_throw`, `complete_deferred`), the two tests named
  by the response, and the S4 sites by `grep`.
- Java at the pin: `skyframe/AbstractParallelEvaluator.java` (425-460, 610-625, 795-800,
  872-921), `skyframe/ParallelEvaluatorContext.java` (105-130),
  `skyframe/SkyFunctionEnvironment.java` (processDepValue 613-617, commitAndGetParents 916, the
  `UndonePreviouslyRequestedDeps` sites).
- The response file was read from the working tree; it differs from the committed one. It is the
  owner's claim, not evidence.
- **Not read:** the working tree's engine files; the rest of the diff (`dump.rs`,
  `graph_traversing_helper.rs`, `short_circuiting_cycle_detector.rs`, the tests other than the
  two named, `not_ported.rs`). In `evaluator.rs` the changes that answer the review of
  2026-12-04 (deferred lookups: `remove_undone_newly_requested_deps`, the restart with deferred
  deps, the parents of an error node) were read as diff text and not judged against the Java;
  they belong to that review. `wrap_crash` / `is_java_error` likewise (it follows the project's
  convention of Java classes as panic text; not judged).
- No Cargo, no probe, no build. Every statement is from reading. Nothing was run under a
  sanitizer by me; the owner's ASan run is not used as evidence.

## S1-1: repaired

`evaluator.rs:4964-5094` at `27a89211`.

- The count, lock and condition are one `Arc<BatchCompletion>` (4969-4978). `BatchJoinGuard`
  holds one clone (5011), each job's `NotifyDone` another (5017, 5047). After its
  `fetch_sub` the job touches only `self.completion` and its own `delay` (5036-5043).
- Every borrowed use is before the decrement. `_notify` is the first local of the job, so it
  drops last. `ThreadExit` (which uses `self`) now lives inside the outer `catch_unwind`
  (5055-5069) and is gone before the `batch_panic` store (5070-5075), which is before the end of
  the body. The closure's remaining captures are references and `Copy` data: no drop glue.
- Paths:
  - Normal: `join_guard.wait()` (5098) returns only with `pending == 0` read under `mu`. No lost
    wake-up: the last helper notifies under `mu` after the decrement, and the requester checks
    the count under `mu` before it waits.
  - Panic on the requester (`eval_one`, `drain`): `join_guard` is declared after `queue`,
    `rest_results`, `drain`, `completion` and `batch_panic`, so its `Drop` waits before any of
    them is dropped.
  - Panic in a helper: caught, stored, re-raised by the requester after the join (5100-5106).
    A panic outside the catch still runs `NotifyDone` on unwind.
  - An error, an abort or an interrupt does not leave the batch early: `eval_one` returns an
    undone entry for each key.
  - A helper that starts after the requester finished its own work: the requester waits in
    `wait()`; the helper finds the queue empty and counts itself done.
  - Dispatch failure: the job is dropped unrun inside `dispatch` (1546, and std's `spawn` on
    error), which runs no `NotifyDone`; the requester takes the count back itself (5090).
    A transient zero between two dispatches is harmless: the requester is not waiting yet.
  - A job left in a slot cannot be overwritten by `Shutdown`: `BatchPool::drop` needs the `Run`
    exclusively, and every batch has joined by then.
- A second place of the same shape: none. This is the crate's only lifetime `transmute`
  (`git grep`), and `dispatch` has one caller (5089). Every other thread of a `Run` is a scoped
  thread (`evaluate_roots`, `compute_on_fresh_thread`, `bubble_error_up_on_evaluator_thread`).
  The pool's worker loop uses only `Arc`-owned state after a job returns (1576-1606).
- Against Java: nothing changes. The requester still proceeds when every helper has ended,
  reads `rest_results` in index order, and the error that wins is decided where it was.

## The test `batch_helper_notifies_after_the_requester_left_the_batch`

`tests/engine_test.rs:889-929`. By reading, it fails on the old code for the stated reason.
The helper takes "fast", decrements to zero and sleeps 1 s in the hook. The requester finishes
"slow" at 0.3 s, sees zero, leaves `eval_batch`, and `scribble_stack` holds 256 KiB of `0xFF`
below the function's frame until 1.8 s. On the old code the helper then locks a `0xFF` byte of
that region (lock bit set: it parks for good, or `notify_all` follows a wild pointer), the pool
never joins, `eval` never returns, and the 20 s watchdog fails the test.

- It detects the fault through the stack layout, so it is a strong detector, not a proof.
- S4: the comment "Joins the pool" on `drop(ev)` is wrong. The pool is a field of `Run`
  (`evaluator.rs:1653`) and joins when `eval` returns; the watchdog still covers it.

## S4-1 to S4-9

| | State | Evidence |
|---|---|---|
| S4-1 | repaired | `incremental_in_memory_node_entry.rs:160`, path `com/google/devtools/build/skyframe/...:92` |
| S4-2 | repaired | `grouped_deps.rs:11-16` (header), `:132-135` (`// Java: ...GroupedDeps.java:348 GroupedDeps.compress`) |
| S4-3 | repaired | `in_memory_graph.rs:50-53` (`DoneEntry`), `:330-333` (`refresh_snapshot`), `:535-543` (doc back on `InMemoryGraphImpl`); `lib.rs` no longer says "Arc keys" |
| S4-4 | repaired | `incremental_in_memory_node_entry.rs:89` ("double duty"), `in_memory_graph.rs:168-186` |
| S4-5 | repaired | PORT notes at `evaluator.rs:174-176, 1514-1520, 4912-4914`, `in_memory_graph.rs:154, 499, 716`, `incremental_in_memory_node_entry.rs:20`, `lib.rs:403` |
| S4-6 | repaired | `evaluator.rs:5055-5075` (whole body inside the catch), `1629-1641` (pool re-raises) |
| S4-7 | answered | documented at `evaluator.rs:1514-1520`; Java's executors have no such cap (`lib/runtime/QuiescingExecutorsImpl.java:98-113`, cited by the first review) |
| S4-8 | repaired | `in_memory_graph.rs:719-726` copies the shard before it locks nodes |
| S4-9 | answered | the code note is right (`in_memory_graph.rs:541-542`); a commit message cannot change |

## O-1

The fix is in `27a89211` (code of `8e398a20`): `compute_claimed` (`evaluator.rs:2651-2664`),
`unregister_thread` (1378-1382), `Node::publish_outcome_of_claim` and
`wait_for_outcome_noting` (`in_memory_graph.rs:454-493`), `wait_for` and its callers.

**State: open.** The wait-graph part is repaired; the outcome part is narrowed, not closed
(N-1), and its new "nothing evaluates it" result is handed to code that reads it wrongly (N-2).

What holds:

- Rewound and claimed again by C before A reaches its publication: A's pop leaves C's index
  entry (2657), and A's publication returns at once because another thread owns the node
  (`in_memory_graph.rs:456-458`). Waiters stay on C. C's claim cannot close an unseen cycle:
  C has just pushed the key, so it has no wait with more frames, and its later waits run
  `find_cycle` themselves.
- C finished before A publishes: A republishes "committed", which is rebuilt from the entry
  (C's value). C ended undone: A's release leaves C's outcome.
- A's own requester gets A's value. That is a legal Java order (the parent read the child
  before the rewind): Java checks the newly registered deps at commit, not the earlier ones.
- Order of Java's steps: unchanged. `commitAndGetParents`, then
  `signalParentsAndEnqueueIfReady` (`AbstractParallelEvaluator.java:615-618`,
  `ParallelEvaluatorContext.java:120-129`), then the engine's own publication; the rewind is
  `markDirty(REWIND)` per child, then `resetEntry` (`AbstractParallelEvaluator.java:872-921`).
- The test `rewound_and_reclaimed_between_commit_and_publish` covers only "claimed again before
  A publishes" (A is held until C computes). Neither finding below is on its path.

## New findings

### N-1 (S1, blocking). `publish_outcome_of_claim` checks and publishes under two holds of the node's lock

`in_memory_graph.rs:454-467`. The function reads the owner and the entry's doneness, releases
the lock (465), and calls `publish_outcome`, which locks again (417) and publishes without a
check. Rewinding takes only the child's lock (`evaluator.rs:3061-3068`).

Schedule (A committed K with value k1; R runs `dirty_rewind_graph_and_reset_entry` for a
`Reset` that names K):

1. A: `publish_outcome_of_claim`: owner is A, entry done; `drop(state)` (465).
2. R: `mark_dirty(Rewind)` on K, `refresh_snapshot`. Optionally C: `eval_dep` answers
   `NEEDS_SCHEDULING`, `claim()`, owner C.
3. A: `publish_outcome(k1)`: the entry is not done, so the `else` branch runs (425-430): owner
   `None`, `other_outcome = k1`, `notify_all`.

Result: O-1's effect (a) as it was. Waiters wake on k1, and until C publishes every new
requester takes k1 from `outcome_entry()` (`evaluator.rs:2525-2532`) while C rebuilds K; C's
owner is cleared. With action rewinding a consumer runs on the lost output. Java cannot do
this: `setValue` and `markDirty` are both `synchronized` on the entry, and a parent reads the
entry when it runs (`IncrementalInMemoryNodeEntry.java:139, 287`). The window is a few
instructions, as S1-1's was.

Fix expected: decide and publish under one hold of the lock (the body of `publish_outcome` on
the guard already held). A test with a hook between the check and the publication.

### N-2 (S1, blocking). A normal request can now return `DoneKind::Pending`, and its two readers treat it as something else

`evaluator.rs:2542-2554`: `eval_dep` returns the `Pending` entry of `wait_for` to its caller
when the node was released without an outcome. Before `8e398a20` a normal request never saw
`Pending`; the kind meant "deferred, not evaluated yet".

Two ways to get it:

- P1: W waits for K (owner A). A commits K, a `Reset` rewinds K, nobody claims it before A
  publishes. A releases the node (`in_memory_graph.rs:459-463`). After a rewind inside the
  window this is the likely order: A's publication is a few instructions away, the re-request
  a function run away.
- P2: W's `eval_dep` gets `ALREADY_EVALUATING` and drops the lock (2540). A publishes, K is
  rewound, then W enters `wait_for` and finds no owner and no outcome. At `aad6e198` this path
  worked: W slept until the next claim published. It is a regression.

What the readers do:

- (a) A function. `lookup_or_defer` passes the entry on (`environment.rs:945-947`);
  `process_dep_value` and `unwrap_or_throw` return early for `Pending` without setting
  `values_missing` (`environment.rs:977-980, 1103-1106`), and `values_missing()` counts only the
  flag and the deferred list (343-345). The function gets `None` for the dep with
  `env.values_missing() == false`. Java sets `valuesMissing` for every `NULL_MARKER`
  (`SkyFunctionEnvironment.java:614-615`), and PORTING.md tells functions to rely on it.
  A function written that way goes past its check and panics, for example
  `dep_graph_function.rs:27` `.expect("values are not missing")` (the same form is in
  `repo_definition_function.rs`, `repository_fetch_function.rs`,
  `recursive_filesystem_traversal_function.rs`). The evaluation crashes where Java notes
  `BUILDING_PARENT_FOUND_UNDONE_CHILD` and restarts the parent
  (`AbstractParallelEvaluator.java:448-449, 795-800`). A function that returns `Ok(None)` at
  once is restarted correctly (`evaluator.rs:2867-2898`); the tests' functions are of that kind.
  `complete_deferred` sets the flag for the same kind (`environment.rs:712-715`); this path
  does not.
- (b) The dirty check. `maybe_handle_dirty_node` (`evaluator.rs:3310-3333`) maps every undone
  kind that is neither `Interrupted` nor `Aborted` to `InCycle` (3315-3321). A dirty node D
  whose old dep K comes back `Pending` ends with `awaiting_deps(InCycle)`, with no cycle, and
  keeps a stale `restart_requested`. Java's D was signalled by K's commit and goes on with its
  dirty check on the signalled version; it does not read K again
  (`ParallelEvaluatorContext.java:124`, `AbstractParallelEvaluator.java:425-431`). At `aad6e198`
  P1 gave D the stale "done" outcome here, which for the dirty check was Java's behaviour.
- Also: `remove_undone_newly_requested_deps` with `only_deferred` selects requested entries by
  `kind == Pending` (`evaluator.rs:3754`), so it now also takes back a non-deferred dep that the
  node was already signalled for. Not followed further.

Reach: needs a `Reset` (action rewinding: `blaze_sky_exec/src/rewinding/`,
`completion_function.rs`) and the race; several consumers that lose the same input give it.
The corpus does not rewind.

Fix expected: `eval_dep`'s requester must see Java's two cases. For a function: the dep is
missing and `values_missing` is set. For the dirty check: the node was signalled, so it goes
on. A test for P1 without a claim (A not held until C computes), with a function that reads
`values_missing()` the way Java's do, and one with a dirty parent.

### N-3 (S4). The stall gate does not know "released without an outcome"

`evaluator.rs:2231-2234`: a parked waiter counts as runnable when `seen || has_outcome()`.
Between A's release (N-2, P1) and the waiter's wake-up neither holds, so a thread that lowers
`running` to zero in that moment can release the gate without the go-ahead. Not shown
reachable: the stallable keys are the completion keys, and no action runs (so no `Reset`
exists) while the gate is closed. Worth one line in the fix of N-2 (count `owner().is_none()`).

### N-4 (S4). Test comment

See the test section: `drop(ev)` does not join the pool.

## Verdict

**STOP at `27a89211`.**

- S1-1: repaired. The first review's blocking finding is closed; nothing of the same shape
  remains.
- S4-1 to S4-6 and S4-8: repaired. S4-7 and S4-9: answered.
- O-1: open (N-1, N-2).
- Blocking: **N-1** (`publish_outcome_of_claim` releases the lock between its check and its
  publication; the stale outcome can still be published) and **N-2** (`Pending` from a normal
  request: a function sees a missing dep without `values_missing`, a dirty node ends "in cycle";
  path P2 worked before this commit).
- Not blocking: N-3, N-4.

Not covered: no run of any kind; the parts of the diff listed under "Not read".
