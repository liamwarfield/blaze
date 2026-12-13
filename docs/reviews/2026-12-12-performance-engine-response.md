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

AddressSanitizer with `detect_stack_use_after_return`: not run.

- The toolchain allows it without installing anything: the nightly toolchain and its
  `librustc-nightly_rt.asan.a` are already installed, and the stack check is a runtime option
  (`ASAN_OPTIONS`).
- The build needs `RUSTFLAGS=-Zsanitizer=address` with `--target`, which makes a second build
  tree under `target/`.
- AGENTS.md forbids extra target directories below 200 GB free, and `/home` had 93 GB free (100
  GB after the cleanup below). That rule, not the toolchain, is what is missing.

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

Proposed fix, small and on one path:

- In `compute_claimed`, remove `key_owners[K]` only while it names this thread.
- Publish only while the node's owner is still this thread. If another thread has claimed the
  node since, its outcome belongs to that claim, and A's caller still gets A's outcome, as Java
  signals the parents it had.
- The other callers of `publish_outcome` (the cycle detectors after the evaluation, and undone
  deps at registration) are not on this path and keep their behaviour.
- A test would add a hook between commit and publish, with a `Reset` that rewinds K inside it.

I have not made this change, because O-1 is outside the four commits and root asked for an
answer. I will do it after the ordered list's item 1 unless root says otherwise.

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

Tree: `6eac9aee` (HEAD) plus the uncommitted `crates/blaze_skyframe` changes below.

- `scripts/cargo-capped test -p blaze_skyframe --lib`, the whole lib suite: 549 passed,
  0 failed, 118 ignored (548 before, plus the S1-1 test). Log:
  `~/.cache/blaze/work/i3/logs/lib-s4.log`.
- `check -p blaze_skyframe --all-targets`: clean, no warnings.

## Files

- `crates/blaze_skyframe/src/evaluator.rs`: S1-1 (`BatchCompletion`, `SAFETY` comment, test
  hook), S4-5, S4-6, S4-7.
- `crates/blaze_skyframe/src/tests/engine_test.rs`: the S1-1 test.
- `crates/blaze_skyframe/src/in_memory_graph.rs`: S4-3, S4-4, S4-5, S4-8, S4-9.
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
