# Response: performance commits in the engine (review of 2026-12-12, STOP at aad6e198)

Engine owner (I3). Answers `docs/reviews/2026-12-12-performance-engine.md`. Tree: `6eac9aee`
(no `blaze_skyframe` change since `aad6e198`) plus the uncommitted changes in
`crates/blaze_skyframe` listed under "Files" (not committed; root commits).

## S1-1. Use of a dead stack in `eval_batch`: fixed

The finding stands as written. The last helper decremented `pool_pending` and then locked
`done_mu` and notified `done_cv`, all three borrowed from `eval_batch`'s frame. The requester
could see the count at zero (the check in `BatchJoinGuard::wait`), return and reuse its stack
before the helper reached the lock.

Fix (`crates/blaze_skyframe/src/evaluator.rs`, `eval_batch`):

- The count, the lock and the condition variable are one `BatchCompletion` behind an `Arc`.
  `BatchJoinGuard` holds one clone and each helper's `NotifyDone` another, so the state lives
  until the last of them is gone. The requester's waiting logic is unchanged.
- The `SAFETY` comment of the `transmute` now states the invariant that holds. The job borrows
  `queue`, `drain` (with `rest_indices`, `rest_results` and `eval_one`), `batch_panic` and `self`;
  every use of a borrow happens before `NotifyDone` decrements `pending`. `NotifyDone` is declared
  first, so it drops last, also on unwind, and `join_guard` returns only after it has seen
  `pending` at zero. After the decrement the job touches only the Arc-owned state. A job that
  never runs is dropped inside `dispatch`, before the error comes back: the test hook returns with
  `job` dropped, and std's `spawn` drops its boxed closure when the thread cannot be created.

Test: `tests::engine_test::batch_helper_notifies_after_the_requester_left_the_batch`, with a
test-only hook on the evaluator, `batch_completion_delay_for_testing`.

- The hook makes the last helper sleep 1 s between its decrement and its lock.
- "top" asks for `slow` (300 ms, computed by the requester) and `fast` (taken by the helper) in
  one batch.
- After the batch, "top" overwrites 256 KiB of stack below its frame with `0xFF` and keeps it
  for 1.5 s.
- A watchdog thread fails the test if the evaluator's pool has not joined within 20 s.

Before the fix the test killed the test process: one run aborted with SIGABRT (a debug-build
check for undefined behaviour), the next with SIGSEGV. After the fix it passed 3 of 3 runs in
1.8 s.

The first form of the test (overwrite the stack, then return at once) passed on the faulty code:
the dead frame was written over with other data, which happened to be a free lock, before the
helper woke. Keeping the overwrite alive across the helper's wake-up is what makes the test fail.

AddressSanitizer with `detect_stack_use_after_return`: run on 2026-12-12, in the narrow form
root allowed.

- The command:
  `RUSTUP_TOOLCHAIN=nightly scripts/cargo-capped test -p blaze_skyframe --lib --target
  x86_64-unknown-linux-gnu --config 'target.x86_64-unknown-linux-gnu.rustflags=["-Zsanitizer=address","-Cunsafe-allow-abi-mismatch=sanitizer"]'
  --config 'target.x86_64-unknown-linux-gnu.runner=["env","ASAN_OPTIONS=detect_stack_use_after_return=1"]'`.
- The toolchain was nightly 1.94.0 (2026-01-05), already installed.
- `cargo-capped` passes neither `RUSTFLAGS` nor `ASAN_OPTIONS` to its unit, so both went in as
  Cargo `--config` arguments (target rustflags, and a target runner that sets the option).
- The build ran on the tree with the O-1 fix (550 tests).
- First part (`batch_helper_notifies`, `rewound_and_reclaimed`, `parallel_evaluator_test`,
  `engine_test`, 65 s): 83 passed, 0 failed, 18 ignored.
- Whole lib suite (44 s): 550 passed, 0 failed, 118 ignored.
- AddressSanitizer reported no error. The only report was LeakSanitizer's, which is on by default
  and made the exit code 1, verbatim: `ERROR: LeakSanitizer: detected memory leaks` and `SUMMARY:
  AddressSanitizer: 874760 byte(s) leaked in 171110 allocation(s).`
- I resolved the 44 leak records with `addr2line`. Every one is a test's own `Box::leak` of a key
  name, through `tests::leak` (`tests.rs:786`) or the `i.to_string()` passed to it. The largest is
  `eager_invalidator_test::deep_graph` (630,022 bytes). No record comes from engine code.
- Before the S1-1 fix the new test killed the process, so ASan was not needed to show that fault.
  After the fix, ASan saw no use after return in any test.
- The subtree `target/x86_64-unknown-linux-gnu` peaked at 1.2 GB and is deleted.
- The nightly build scripts and proc macros landed in `target/debug` under their own hashes: 77
  fingerprint directories and 175 artifacts, 357 MB. I found them by the nightly's fingerprint
  hash (`"rustc":5903147332994979823`), checked that each was newer than the run's start, and
  deleted them by path. The normal build was not invalidated: the next stable `check` took 1.9 s.
- Logs: `~/.cache/blaze/work/i3/logs/asan-part1.log` and `asan-full.log`.

Suite: `blaze_skyframe --lib` on the merged tree before the fix: 548 passed, 0 failed, 118
ignored. After the fix: 549 passed (the new test), 0 failed, 118 ignored. After the S4 repairs:
see "Counts".

## S4

- **S4-1.** Marker path fixed: `com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:92`.
- **S4-2.** The header of `grouped_deps.rs` now describes the flat `Vec` with `group_ends`, and
  `Empty`/`Single`. `GroupedDeps.compress` is out of the "PORT: skipped" list. `compress()` has
  `// Java: com/google/devtools/build/skyframe/GroupedDeps.java:348 GroupedDeps.compress` and a
  PORT note: it shrinks the list in place where Java returns a compressed object, with the same
  groups.
- **S4-3.**
  - `DoneEntry`'s doc says that a committed node's outcome is rebuilt at each read.
  - `refresh_snapshot`'s doc says what it does now.
  - `lib.rs` no longer says "Arc keys".
  - Also: the doc comment of `InMemoryGraphImpl` had ended up above `InMemoryGraphHandle`. It is
    back on `InMemoryGraphImpl`.
- **S4-4.** Restored the Java text of `reverseDeps` and the "double duty" text of
  `reverseDepsDataToConsolidate`, each with a PORT line for the encoding or boxing. Restored the
  full PORT explanations of `restart_requested`, `claimed_not_started` and `undone_dep`, as they
  stood before `43a077f9`.
- **S4-5.** Added `// PORT: no Java counterpart (performance, <commit>)` notes to:
  - `BatchPool`;
  - the chunk size of `eval_batch`;
  - `WaitGraph::key_owners`;
  - `ReverseDeps`;
  - `InFlightState`;
  - `SHARDS`;
  - the thin `SkyKey`;
  - `for_each_done_value`.
- **S4-6.** Repaired.
  - **The repair.** The whole helper body except the notification, `ThreadExit` included, now
    runs inside `catch_unwind`. A panic anywhere in it reaches the requester through
    `batch_panic` and is re-raised at the end of the batch, as the scoped helpers' join did.
    `BatchPool::drop` re-raises the panic of a pooled thread that still ended by one, unless the
    thread is already unwinding.
  - **Could a fault follow? Yes, though only after a bug in those statements.** Before, a panic
    in `permits.acquire`, `unregister_thread`, `permits.release` or `ThreadExit::drop` was lost.
    The requester did not hang (`NotifyDone` still ran on unwind), and it drained the queue
    itself, so every result was filled. The evaluation could therefore end as a success where the
    base crashed.
  - A panic in `unregister_thread` also skipped `permits.release`. That loses a permit, and with
    every permit lost the requester blocks forever in `permits.acquire` after the join. That is a
    hang.
  - None of these statements is expected to panic.
- **S4-7.** Documented in the `BatchPool` PORT note: idle pooled threads are outside
  `max_threads`, and `peak_threads` is the peak of reservations. No change to behaviour. Java's
  executor has no such cap, so nothing in Java ties the OS thread count to it.
- **S4-8.** Repaired: `for_each_done_value` copies the node map one shard at a time before it
  locks nodes, like `get_all_node_entries` and `InMemoryGraphHandle::for_each_node_entry`.
  - **Could a fault follow? Not today.** Holding the shard lock while locking nodes and calling
    the closure deadlocks only if the closure re-enters the same shard (`parking_lot` locks are
    not reentrant), or if another thread takes a node lock and then a shard lock at the same
    time.
  - The one caller (`skyframe_build_view.rs:1000`) runs after the evaluation, single-threaded,
    and does not use the graph.
- **S4-9.** The commit message is wrong and the code is not affected: the graph uses
  `FastBuildHasher` (randomly seeded foldhash), and a key is hashed twice (shard choice, then the
  shard's map). The `InMemoryGraphImpl` PORT note now says this; the message itself cannot be
  changed.

## O-1. A node rewound between its commit and its publish

Confirmed, at the base and now. The sequence:

1. Thread A commits K inside `compute_claimed_now` (`setValue`, signalling K's parents).
2. Before A reaches `publish_outcome` (`compute_claimed`, after the stack pop), another node's
   `Reset` rewinds K. K's entry is done, so it is marked dirty.
3. A requester gets `NEEDS_SCHEDULING` and claims K as thread C: owner C, K on C's stack,
   `key_owners[K] = (C, i)`.
4. A's pop removes `key_owners[K]`, which is now C's entry.
5. A's `publish_outcome` finds the entry not done, so it takes the `else` branch: owner `None`,
   `other_outcome =` A's old done outcome, and it notifies.

Effects:

- **(a) Wrong outcome.** A thread that waits for K's rebuild wakes on A's stale done outcome
  while C is still rebuilding. With action rewinding, a parent can then run before the lost
  output is made again. This is S1-type wrong behaviour.
- **(b) Lost wait-graph entry.** The wait graph no longer knows that C computes K, so a cycle
  through K is not found. That is a hang.

The index (`key_owners`) reproduces what the base lost through the owner field; it does not add
the fault, as the review says.

Reach: the window is only the signalling of K's parents. A rewind needs a `Reset` that names K,
and in Blaze only action rewinding (lost inputs) produces one. The corpus runs local execution
without rewinding, so neither the probes nor the corpus reach it. The rewinding tests
(`rewinding_evaluator_test.rs`) pass, but none is built to land in the window.

Fixed (root's go-ahead of 2026-12-12; in checkpoint 57, `8e398a20`):

- `compute_claimed` removes `key_owners[K]` only while the entry names this thread, and
  `unregister_thread` does the same.
- `compute_claimed` publishes with `Node::publish_outcome_of_claim(me, outcome)`:
  - Another thread owns the node: it was rewound and claimed again. Nothing changes; the new
    claim's owner publishes.
  - This thread still owns it, but its outcome is a commit and the entry is no longer done: it was
    rewound and nobody has claimed it. Nothing is published; the node is released without an
    outcome, and its waiters wake.
  - Otherwise, as before.
  - The `// Java:` lines name what makes the case impossible in Java:
    - `IncrementalInMemoryNodeEntry.setValue` (:139) returns the parents under the entry's lock;
    - `ParallelEvaluatorContext.signalParentsAndEnqueueIfReady` (:120) signals them with a version
      only;
    - a parent reads the entry again when it runs, where `markDirty` (:287, same lock) left it not
      done.
- A waiter that wakes to find no outcome and no owner gets `DoneKind::Pending` from `wait_for`
  (`Node::wait_for_outcome_noting` returns `None`). Its requester runs again, as on the existing
  "rewound since it finished" path; a root is requested anew. All four callers of `wait_for` wait
  only on owned nodes.
- The other callers of `publish_outcome` keep their behaviour.

Test: `rewinding_evaluator_test::rewound_and_reclaimed_between_commit_and_publish`, with the hooks
`before_publish_for_testing` and `after_publish_for_testing`, four roots and four threads.
- A computes `k` ("k1") and stops between commit and publication until C has started computing
  `k` again.
- x waits for `k` meanwhile.
- p reads "k1", resets with `k` in its rewind graph, and its re-run claims `k` on C.
- y requests `k` after A's publication, strictly after the rewind.
- It asserts:
  - `w:k1` (A's own requester);
  - `x:k2`, `p:k2` and `y:k2`;
  - after A's publication, the wait graph's index still names C for `k`.
- Without the fix the evaluation crashed: a node that read A's stale outcome failed Java's
  `setValue` check, `IllegalStateException: Has unsignaled deps`
  (`incremental_in_memory_node_entry.rs:224`).
- With the fix it passed 10 of 10 repeated runs.

## Item 1 of root's list: D-1 and D-2 after the hand merge

Both are whole. I compared every file of my 12-04 change against the merged tree
(`~/.cache/blaze/work/i3/merge1212/*.interdiff`). The only differences are accessor renames
(`owner()`, `has_outcome()`, `snapshot()` instead of the removed fields) in `environment.rs`,
`evaluator.rs` and `deferring_lookup_test.rs`, and the boxed `ErrorInfoValue` pattern in
`value_with_metadata.rs`.

- D-1: `remove_undone_newly_requested_deps(key, node, st, only_deferred,
  keep_unstarted_claims)` is intact, with the take-back at the `Reset` exit before the
  `has_unsignaled_deps` check (D-3).
- D-2: `complete_deferred` still runs the pre-fetch before it takes `st.deferred`.

The D-1, D-2 and D-3 tests pass in the counts below.

"Not covered" of the review: the whole `blaze_skyframe --lib` suite was run (counts below). The
parts of the four commits outside `crates/blaze_skyframe` are other threads' crates and were not
read here.

## Counts

- HEAD `27a89211` (checkpoint 57, `8e398a20`) plus the uncommitted F-7 change (answers to the
  paused review, `2026-12-04-deferring-lookup-response.md`): `blaze_skyframe --lib`, the whole
  suite: 554 passed, 0 failed, 118 ignored. `check -p blaze_skyframe --all-targets` is clean.
- Along the way: 549 after S1-1 and the S4s (log `logs/lib-s4.log`), 550 after O-1
  (`logs/lib-o1.log`), 553 after F-1 to F-4, 554 after F-7 (`logs/lib-f7.log`).

## Files

- `crates/blaze_skyframe/src/evaluator.rs`: S1-1 (`BatchCompletion`, `SAFETY` comment, test
  hook), S4-5, S4-6, S4-7, O-1 (`compute_claimed`, `unregister_thread`, `wait_for` and its
  callers, the publish hooks, `key_owner_for_testing`).
- `crates/blaze_skyframe/src/tests/engine_test.rs`: the S1-1 test.
- `crates/blaze_skyframe/src/tests/rewinding_evaluator_test.rs`: the O-1 test.
- `crates/blaze_skyframe/src/in_memory_graph.rs`: S4-3, S4-4, S4-5, S4-8, S4-9, O-1
  (`publish_outcome_of_claim`, `wait_for_outcome_noting`).
- `crates/blaze_skyframe/src/incremental_in_memory_node_entry.rs`: S4-1, S4-4, S4-5.
- `crates/blaze_skyframe/src/grouped_deps.rs`: S4-2.
- `crates/blaze_skyframe/src/lib.rs`: S4-3, S4-5.

## Disk

`~/.cache/blaze/work/i3`: 23 GB, now 1.5 GB.

- Deleted, each by full path, all of them mine and cited by no document:
  - the binaries `blaze32`, `blaze32-failsafe-off`, `blaze33-failsafe-off`, `blaze34` to
    `blaze37`, `blaze39`, `blaze40`, `blaze41-trap`, `blaze42-trap-remove`, `blaze43`,
    `blaze44`, `blaze46` and `blaze57r`;
  - the output roots `fuzz/73`, `fuzz/73-disk`, `fuzz/73-grpc` and `fuzz/73-grpc36`;
  - the output roots `gm/se`, `gm/se2` to `gm/se5`, `gm/exec-reload` and `gm/brotli`.
- Kept:
  - `bin/blaze33` (cited by `2026-11-26-skyframe-i3-response.md`);
  - `bin/blaze45` (cited by `2026-12-04-deferring-lookup-response.md`);
  - every text record.
- `df` showed 7.2 GiB more free afterwards; the rest of the 21.5 GB did not show up in `df`.
  `/home` is at 100 GB free, below the 150 GB at which leads run `scripts/clean-target`.

# Answer to the re-check (`docs/reviews/2026-12-12-performance-engine-recheck.md`, STOP at `27a89211`)

I3, 2026-12-12, evening. Root lifted the freeze for these repairs only. The tree: HEAD `203bc0d1`,
plus my uncommitted changes in nine files of `crates/blaze_skyframe` (listed at the end). Line
numbers below are of that tree.

## N-1 (S1): fixed

The finding is right. `Node::publish_outcome_of_claim` decided under one hold of the node's
lock and published under a second one, and a rewind could fall between them.

- **The fix.** The body of `publish_outcome` is now `Node::publish_locked`, which works on a state
  whose lock the caller holds. `publish_outcome_of_claim` makes its decision and the publication
  (or the release) under one hold, then wakes the waiters after it releases the lock
  (`in_memory_graph.rs`, `publish_outcome_of_claim`).
- **Why it holds.** A rewind (`markDirty`, `refresh_snapshot`) takes the same lock. It falls
  either before the decision, which then sees the entry not done and releases the node, or after
  the publication, which `refresh_snapshot` then clears. It cannot fall between them. Java gets
  the same from `setValue` and `markDirty` being `synchronized` on the entry
  (IncrementalInMemoryNodeEntry.java:139, :287).
- **The test.** `rewinding_evaluator_test::rewound_between_the_publication_check_and_the_publication`.
  - It uses a new `#[cfg(test)]` thread-local hook, `PUBLICATION_DECIDED_FOR_TESTING`, run by the
    publishing thread after the decision and before the publication. The function whose outcome
    is published installs it.
  - Schedule: A commits k1 and decides to publish it. In the hook, "p" reads k1, rewinds "k" with
    a `Reset`, and claims and rebuilds it. "y" asks for "k" during the rebuild.
  - On the code of `27a89211` (hook placed in the gap): "y" read A's stale k1 and committed with an
    unsignalled dep, and the evaluation failed with `IllegalStateException: Has unsignaled deps
    (this=IncrementalInMemoryNodeEntry{key=y, ...})`.
  - With the fix the hook runs under the lock. "p" blocks until A has published, its rewind then
    clears the outcome, and "y" waits for p's rebuild. The results are `w:k1`, `p:k2`, `y:k2`, with
    two calls of "k".

## N-2 (S1): fixed

The finding is right in both parts, and path P2 was a regression against `aad6e198`.

**What Java's node sees.** In this schedule the node registered with K while K was being
evaluated. K's commit signalled the node, and K was rewound before anything read its outcome.
- A function: in Java its run returned null for K, and K's signal re-enqueues it. When it runs, K
  is not done, so the environment fails with `UndonePreviouslyRequestedDeps`, and
  `handleUndonePreviouslyRequestedDep` resets the node and enqueues it again
  (AbstractParallelEvaluator.java:448-449, :795-800). The function sees K missing, with
  `valuesMissing` set (SkyFunctionEnvironment.java:614-615), and its node runs again.
- A dirty node checking its old deps: it was signalled by the commit and goes on with its check,
  without reading K again (ParallelEvaluatorContext.java:124, AbstractParallelEvaluator.java:425-431).

**The port.**
- A new outcome kind, `DoneKind::Rewound` (in_memory_graph.rs), is documented with exactly
  these two readings. `is_undone_view` counts it.
- `wait_for` returns it when the node has neither an outcome nor an owner. It used to return
  `Pending`, which is now again only "deferred, not evaluated yet", as the review asked.
- Every reader of a request result was read for the new kind:
  - **`eval_dep`.** A root asks for the key anew, as before. A requester gets `Rewound` back, and
    `eval_dep` no longer sets `restart_requested` itself. That flag was the stale one the review
    found on a dirty node.
  - **A function's requests** (`Environment::lookup_or_defer`). On `Rewound` the node gets
    `restart_requested`, and `process_dep_value` / `unwrap_or_throw` set `values_missing`, as for
    every undone kind other than `Pending`.
  - **`complete_deferred`.** Its special case for `Pending` is gone. `eval_registered_dep` returns
    `Rewound` in both of its rewound cases (after a wait, and with no owner and no outcome), so
    `process_dep_value` sets `values_missing`.
  - **The dirty check** (`maybe_handle_dirty_node`). `Rewound` does not count as undone: the node
    was signalled and goes on, with the readiness check that follows.
  - **`eval_undone_dep`.** `Rewound` reads as before: the node runs again. `register_done_deps`
    had already set `restart_requested`.
  - **`remove_undone_newly_requested_deps` with `only_deferred`.** It selects by `Pending`, which
    now means only deferred deps, so a dep that signalled the node is no longer taken back as a
    deferred one. This is the review's "Also" note.

**Tests** (rewinding_evaluator_test.rs). Each failed on the code of `27a89211` for the reason
given:
- `rewound_while_waited_for_the_waiter_sees_values_missing` (path P1, no claim before the
  release). "x" checks `values_missing()` and then calls `.expect("values are not missing")`, as
  Java's functions do. Before the fix the evaluation panicked on that `expect`. After it, the
  results are `w:k1`, `x:k2`, `p:k2`.
- `rewound_before_the_waiter_waits_the_waiter_sees_values_missing` (path P2). A graph listener
  holds "x" between its registration (`ALREADY_EVALUATING`) and its wait until A has committed, "p"
  has rewound "k" and A has released it. The failure before and the results after are as in P1.
- `dirty_parent_of_a_dep_rewound_while_it_waited_goes_on`. Dirty "d" waits in its dirty check for
  "k", which A rebuilds; "k" is committed, rewound and released. Before the fix, "d" ended "in
  cycle" and the cycle detector failed with `IllegalStateException: Key d ... had no cycle beneath
  it: []`. After it, "d" goes on, is rebuilt and reads the rebuilt "k": `w:k2`, `d:k3`, `p:k3`.

The first run of the new tests found one schedule I had not pinned: root "x" could claim "k"
before "w". The engine was right in that case (x got its own k1, and w restarted), but the tests
assumed w claims first. "x" now asks only once w's thread computes "k". The O-1 test
`rewound_and_reclaimed_between_commit_and_publish` had the same open race and is pinned the same
way.

## N-3 (S4): fixed

`some_parked_condition_met` now counts a node waiter as runnable when the node has no owner,
which is the waiter's own exit condition (`wait_for_outcome_noting`).

Reachable while the gate is closed? Not by my reading:
- the stallable keys are the completion keys;
- while the gate is closed none of them has started;
- the actions and artifacts below them are requested only through them;
- so no function returns a `Reset` (action rewinding, `completion_function.rs`) while the gate
  is closed.

The line costs nothing, so it is in. There is no test, since I found no schedule that reaches it.

## N-4 (S4): fixed

The comment on `drop(ev)` in `engine_test.rs` now says that the pool belongs to the evaluation
(`Run`) and was joined when `eval` returned.

## Owed items in the same files

- The three stale skip comments of `evaluator.rs` (`GraphTraversingHelper`,
  `ShortCircuitingCycleDetector`, the `detect_cycles` doc), already in the tree before the
  re-check.
- `catastrophic_build` (tests.rs) now runs Java's `@TestParameter keepGoing` and `keepEdges`,
  with `Assume.assumeTrue(keepGoing || keepEdges)`: the cases (false, true), (true, false) and
  (true, true). The edgeless evaluator is built with `EvaluatorBuilder::keep_edges(false)` (Java's
  `createEdgeless` and `Version.constant()`).

## Open, found while reading for N-2 (not repaired: the engine is frozen)

**OPEN-1 (S2, masked: rewinding only).** `remove_undone_newly_requested_deps` does not take back
the signal of a dep that committed (signalling the node) and was rewound before the take-back
reads it. Line numbers are of the tree named above (HEAD `203bc0d1` plus the nine uncommitted
files):

- `crates/blaze_skyframe/src/evaluator.rs:3747` `remove_undone_newly_requested_deps`. It counts a
  signal to take back (`signals_to_take_back`, :3771) only where it reads the dep as done (:3840).
  It then forgets that many signals of the node (:3856, `forget_signal_of_taken_back_dep`).
- Three branches read a rewound dep as "never signalled":
  - :3812-3816, `!committed_or_ended && !old`: "Not committed: its commit will not see this
    node". The reverse dep is removed and no signal is counted.
  - :3817-3820, `!committed_or_ended && owner().is_none()`: "Nothing evaluates it (rewound
    after it finished): nothing will signal". It continues, and no signal is counted.
  - :3836-3843: after the wait for an in-flight dep, `is_done()` is read again. A dep rewound
    between its commit and that read is not counted.
- **Schedule.** P is a node whose function deferred a dep; the evaluation is not keep_going.
  1. P's function calls `lookup_deferring(D)`. D is not done, so P is registered with D (reverse
     dep, or a `CHECK` for an old dep). D's entry in P's `requested` map is `Pending`.
  2. Another thread A evaluates D and commits it. `setValue` returns P among the parents, and A
     signals P (P's signal count +1).
  3. Node R returns a `Reset` whose rewind graph names D: `markDirty(REWIND)` on D, and
     `refresh_snapshot` clears its outcome. A then releases D without an outcome
     (`publish_outcome_of_claim`), or another thread claims D again.
  4. P's function ends without completing D, with a dep in error and no keep_going. The take-back
     at :4111 (`only_deferred`, on the child-error path of
     `maybe_handle_registering_newly_discovered_deps_for_done_entry`) reads D as neither done nor
     ended, takes one of the branches above, and does not count D's signal.
  - Result: P's entry keeps one signal more than its registered deps account for, from a dep that
    is no longer one of them. I have not traced what that does next. P then commits its error
    with the extra signal; whether a later check (its `set_value`, a dirty check in the next
    build) trips on it, or nothing does, is unread.
- The same branches are reached from the `Reset` path (:2853, `only_deferred`). There P is reset
  right after (`dirty_rewind_graph_and_reset_entry`), which I expect clears the count; not
  checked. From the throw path (:3967, every undone dep) a dep the function read as `Rewound`
  never gets there, because the node's `restart_requested` sends it to the restart branch first.
- **Java:** nothing to compare. Java registers a run's new deps only when the function returns,
  and `removeUndoneNewlyRequestedDeps` (AbstractParallelEvaluator.java:975) drops deps that were
  never registered, so no signal can have been delivered for them.
- **No test.** It needs the schedule above: a `Reset` naming D between D's commit and P's
  take-back, with P's function deferring D and ending on a child error. The tools are those of the
  N-2 tests (the before-publish hook, a graph listener).
- **Not repaired:** the engine is frozen until the re-check and the engine-diff review return. It
  belongs to the same family as the unranked note of the deferring-lookup response (rewinding
  only). The engine-diff reviewer may start from here.

## Counts (re-check)

- `scripts/cargo-capped check -p blaze_skyframe --all-targets`: clean, no warnings.
- `blaze_skyframe --lib`: 558 passed, 0 failed, 118 ignored. That is 554 plus the four new tests;
  `catastrophic_build` stays one test with three cases.
- The six tests of these repairs (the four new ones, `rewound_and_reclaimed_between_commit_and_publish`
  and `catastrophic_build`) ran 20 more times through Cargo, and 10 times under `taskset -c 0,1`:
  all passed.
- AddressSanitizer, narrow form, same command as above:
  - Changed paths first (`rewinding_evaluator_test`, `engine_test`, `deferring_lookup_test`,
    `in_memory_graph_test`, `parallel_evaluator_test`, `catastrophic_build`): 137 passed, 0
    failed, 20 ignored.
  - Then the whole lib suite (52 s): 558 passed, 0 failed, 118 ignored.
  - AddressSanitizer reported no error. LeakSanitizer reported, verbatim: `SUMMARY:
    AddressSanitizer: 874760 byte(s) leaked in 171110 allocation(s).` These are the same 44
    records as in the first run. The four records of the narrow run were resolved with
    `addr2line`; all go through `tests::leak` (tests.rs:786).
  - The subtree `target/x86_64-unknown-linux-gnu` (1.2 GB) and the nightly artifacts in
    `target/debug` (77 fingerprint directories and 181 artifacts, 361 MB, found by the nightly's
    fingerprint hash and their time after the run's start) are deleted by path. The next stable
    `check` took 1.2 s.
  - Logs: `~/.cache/blaze/work/i3/logs/asan2-part1.log` and `asan2-full.log`.
- `/home`: 96 GB free, below the 150 GB at which leads run `scripts/clean-target`.

## Files (re-check)

Changed for this answer, all in `crates/blaze_skyframe/src/`:
- `in_memory_graph.rs`: N-1, `DoneKind::Rewound`, the test hook.
- `evaluator.rs`: N-2 (`eval_dep`, `wait_for`, the dirty check, `eval_undone_dep`,
  `eval_registered_dep`) and N-3.
- `environment.rs`: N-2 (function requests, `complete_deferred`).
- `tests/rewinding_evaluator_test.rs`: four new tests; the O-1 test pinned.
- `tests/engine_test.rs`: N-4.
- `tests.rs`: `catastrophic_build`.

Uncommitted engine files in all (nine): the six above plus `in_memory_node_entry.rs`,
`incremental_in_memory_node_entry.rs` and `tests/deferring_lookup_test.rs` (F-3 and F-7 of the
deferring-lookup review, and the stale comments). The freeze list against `aad6e198` is unchanged:
the same 24 files.
