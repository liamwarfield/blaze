# Review: the four performance commits, engine part (`crates/blaze_skyframe`)

Date: 2026-12-12. Reviewer role: engine reviewer (read-only). Model: Fable 5.2.

**Verdict: STOP, bound to `aad6e198`.** One blocking finding: S1-1.

## What was read

- Commits `d52c52e1`, `43a077f9`, `baab60e9`, `c44eaf05` as committed at `aad6e198`
  (`git diff 5416a39b aad6e198 -- crates/blaze_skyframe`, 18 files, +1256/-431, read in full),
  plus `fast_hash_one` / `FastHashMap` / `FastBuildHasher` in `crates/blaze_util/src/lib.rs`.
  The working tree was not read.
- Committed files at `aad6e198`, in full or in the regions the diff touches:
  `evaluator.rs` (wait graph, `BatchPool`, `Run`, `eval_dep`, `compute_claimed`,
  `compute_on_fresh_thread`, `evaluate_node`, rewinding, `wait_for`, `find_cycle`,
  `eval_registered_deps`, `eval_keys`, `eval_batch`, thread accounting, stall-gate parking),
  `in_memory_graph.rs`, `grouped_deps.rs`, `incremental_in_memory_node_entry.rs`,
  `reverse_deps_utility.rs` (changed lines and their callers), `progress.rs` (`ConcurrentSet`),
  `environment.rs` (`lookup_or_defer`), `value_with_metadata.rs`, `version.rs`, `lib.rs`
  (`SkyKey`), `walkable_graph.rs`, `dump.rs`, `simple_cycle_detector.rs` (changed lines).
  `dirty_building_state.rs` is byte-identical to the base.
- Java at the pin: `skyframe/GroupedDeps.java`, `skyframe/IncrementalInMemoryNodeEntry.java`,
  `skyframe/ReverseDepsUtility.java` (structure), `skyframe/InMemoryGraphImpl.java`,
  `lib/skyframe/SkyframeExecutor.java:381`, `lib/runtime/QuiescingExecutorsImpl.java`,
  `lib/actions/LocalHostCapacity.java`.
- Outside the stated scope, read only because question 8 names it:
  `crates/blaze_cmdline/src/interner.rs` (`WeakInterner`), and the three callers of the new
  graph-walk helpers in `crates/blaze_sky_top/src/skyframe_build_view.rs:917-1002`.

No Cargo was run. Every statement below is from reading; where only a run can decide, it says
"provisional" and names the run.

## Findings

### S1-1 (blocking). `eval_batch`: a helper uses the parent's stack after the parent may have left it

`crates/blaze_skyframe/src/evaluator.rs:4747-4750, 4761-4775, 4802-4814, 4838-4842`
(commit `d52c52e1`).

The base ran the helpers of a batch in `std::thread::scope`, which is sound. The new code hands
each helper's closure to the cached `BatchPool` as a `'static` job by `transmute`
(`evaluator.rs:4841-4842`). The closure borrows locals of the `while` body of `eval_batch`:
`queue`, `drain`, `rest_results`, `batch_panic`, and the three that carry the completion
signal, `pool_pending: AtomicUsize`, `done_mu: Mutex<()>`, `done_cv: Condvar`
(`evaluator.rs:4748-4750`). The `SAFETY` comment says the parent "blocks until `pool_pending`
reaches 0, guaranteeing every dispatched job finishes and drops before any reference captured
by `job` becomes invalid". That is not what the code guarantees. The helper's last action is

```rust
// evaluator.rs:4807-4813
impl Drop for NotifyDone<'_> {
    fn drop(&mut self) {
        if self.pool_pending.fetch_sub(1, Ordering::SeqCst) == 1 {
            let _g = self.done_mu.lock();      // after the count is already 0
            self.done_cv.notify_all();
        }
    }
}
```

and the parent's wait is

```rust
// evaluator.rs:4768-4772
let mut g = self.done_mu.lock();
while self.pool_pending.load(Ordering::SeqCst) > 0 {
    self.done_cv.wait(&mut g);
}
drop(g);
```

`pool_pending` reaches 0 before the helper touches `done_mu` and `done_cv`. A parent that
reads 0 does not wait, and nothing else keeps it in the frame.

Interleaving (H is the last helper of a chunk, P the thread that called `eval_batch`):

1. H: `pool_pending.fetch_sub(1)` returns 1; the count is 0. H is descheduled before
   `done_mu.lock()`.
2. P: finishes `drain(&queue)`, enters `join_guard.wait()`, locks `done_mu`, reads 0, unlocks,
   re-acquires its permit, pops its wait entry, copies the results, and leaves the loop body
   (next chunk, or `eval_batch` returns and the caller goes on using that stack).
3. H: runs `done_mu.lock()` and `done_cv.notify_all()` on addresses in P's stack that no
   longer hold a `Mutex`/`Condvar`.

What step 3 does depends on what P has put there. `parking_lot`'s lock is a compare-exchange on
one byte: a 0 byte is written 1 and then back (a transient corruption of P's live data; if P
writes the byte in between, H's unlock takes the slow path and stores 0 over P's value); a
byte with the lock bit set parks H forever, and `BatchPool::drop` (`evaluator.rs:1575-1577`)
then never returns from `join`, so `evaluate` hangs. `Condvar::notify_all` loads a word and, if
it is not null, treats it as `*mut RawMutex` and dereferences it (`notify_all_slow`), which is
a wild read and conditional write. When the next loop iteration has placed its own `done_mu`
and `done_cv` at the same addresses, step 3 is harmless (a spurious notify). So the usual
outcome is nothing, and the possible outcomes are a hang, a crash, or silent memory corruption.

The window in step 1 is a few instructions, so the race is rare; the helpers and the parent do
finish close together (they drain the same queue), and a large build makes several hundred
thousand batches. The fault itself is not provisional: the borrow outlives the frame on a
reachable path, in `unsafe` code whose stated invariant is false. Only its frequency is.

Fix direction (for the fixer, not prescriptive): the completion state must not live in the
parent's frame, or the helper must not touch it after the event that releases the parent.
`std::thread::scope` solves the same problem by keeping the counter in an `Arc` and unparking
the main thread by handle. Decrementing and notifying while holding `done_mu` also closes it
(`parking_lot`'s unlock does not touch the mutex after the waiter can run), but an `Arc` for
the three fields is the form that does not depend on a lock implementation detail.

Run that shows it (root): a test-only delay between the `fetch_sub` and `done_mu.lock()` in
`NotifyDone::drop`, a batch whose parent finishes during the delay, and the parallel-evaluator
tests under AddressSanitizer with `detect_stack_use_after_return=1` (or ThreadSanitizer).

### No S2 and no S3 findings.

### S4

- **S4-1. Broken marker.** `incremental_in_memory_node_entry.rs:133`: `d52c52e1` changed the
  path of the `getDirectDeps` marker to
  `com/google/devtools/build/lib/skyframe/IncrementalInMemoryNodeEntry.java:92`. No such file;
  the class is `com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java` (line 92
  is right).
- **S4-2. Stale header of `grouped_deps.rs`.** Lines 12-18 still say the type is "a `Vec` of
  groups" and list `GroupedDeps.compress` under "PORT: skipped", while the type is now a flat
  array with group ends and has a `compress()` (`grouped_deps.rs:127-145`), which carries no
  `// Java:` marker (Java: `GroupedDeps.java:348 GroupedDeps.compress`).
- **S4-3. Stale comments in `in_memory_graph.rs`.** `DoneEntry`'s doc (lines 49-51) still says
  the done state "is kept as an immutable snapshot that a reader clones with one `Arc`
  increment"; it is now rebuilt at each read (`snapshot()`, lines 331-342).
  `refresh_snapshot` (line 319) no longer refreshes anything; it clears the outcome of a node
  that is not done. `lib.rs:395` still says "Arc keys".
- **S4-4. Removed explanations.** `43a077f9` deleted the Java comment of
  `reverseDepsDataToConsolidate` (the "double duty" text, `IncrementalInMemoryNodeEntry.java`)
  and shortened the `PORT: blocking engine` explanations of `restart_requested`,
  `claimed_not_started` and `undone_dep` to one line each (`in_memory_graph.rs:164-175`).
  PORTING.md: "Keep Java comments that explain behaviour."
- **S4-5. New engine mechanisms without a `// PORT:` note.** `BatchPool`
  (`evaluator.rs:1455-1580`), the chunked loop of `eval_batch` with its `(helper_count + 1) * 2`
  chunk size (`evaluator.rs:4695-4704`), `WaitGraph::key_owners`, `ReverseDeps`, the thin
  `SkyKey`. None has a Java counterpart; PORTING.md asks for a `// PORT:` comment explaining a
  choice the rules do not cover.
- **S4-6. A panic of a pool thread outside the `catch_unwind` is dropped.**
  `BatchPool::drop` does `let _ = h.join();` (`evaluator.rs:1576`); the base re-raised a
  helper's panic (`resume_unwind`). A panic inside `drain` is still caught and re-raised
  (`evaluator.rs:4826-4836, 4854-4859`); only the few statements around it (`permits`,
  `unregister_thread`, the guards) are affected, and they are not expected to panic.
- **S4-7. Idle pool threads are outside the thread cap.** `reserve_threads` / `release_threads`
  count a helper only while its batch runs; the OS thread stays in the pool until the `Run`
  ends. The number of live OS threads can therefore exceed `max_threads` by the idle ones, and
  `peak_threads` now means peak reservations. No effect on what is computed.
- **S4-8. `for_each_done_value` holds a shard lock while it locks nodes and calls the
  caller's closure** (`in_memory_graph.rs:655-670`); every other iteration copies the shard
  first ("so the caller may lock nodes and mutate the graph", line 611). The one caller
  (`skyframe_build_view.rs:1000`) runs after the evaluation and does not re-enter the graph, so
  nothing is wrong today; the doc comment states the restriction.
- **S4-9. Commit message against code.** "128 shards with `fast_hash_one` instead of SipHash
  twice": the graph uses `FastBuildHasher` (randomly seeded foldhash), not `fast_hash_one`, and
  a key is still hashed twice (shard choice, then the shard's map), both with foldhash
  (`in_memory_graph.rs:486-487, 519-521`). No effect on behaviour.

## The questions

### 1. Grouped deps: same groups as Java

`grouped_deps.rs` against `GroupedDeps.java:121-248, 348-357, 410-496`.

- Order of deps in a group and of groups: `elements` is append-only in request order;
  `group_ends` (when present) holds one end offset per group; without it every element is a
  group of one. `append_singleton` / `append_group` / `append_groups` / `append_next_group`
  give Java's groups: size 0 adds nothing (`GroupedDeps.java:164-166`), size 1 is a singleton
  (167-170), larger sizes one group. The switch from "all singletons" to explicit ends
  (`grouped_deps.rs:158-162`) writes `1..=len`, which is the same grouping.
- `compress()`: 0 elements gives `Empty`, 1 gives `Single`, otherwise the buffers are shrunk.
  Group boundaries are unchanged in every case (a single element is one group either way).
  Java returns a separate compressed object; here the same type keeps answering
  `get_dep_group`, so `DirtyBuildingState` (unchanged file) sees identical groups before and
  after. Appending after `compress()` works from all three forms (`ensure_multi`).
- `remove`: rebuilt through `append_group` exactly as Java rebuilds through
  `newDeps.appendGroup(newGroup)` (`GroupedDeps.java:193-218`): a group that becomes empty
  disappears, one that shrinks to one key becomes a singleton, the check
  `new_size + to_remove.len() == size` is Java's `checkArgument`. The message prints the groups,
  not Java's raw array with markers; that was so at the base.
- Duplicates: neither side checks; the caller's duty in both (`GroupedDeps.java:118, 130`).
- `num_elements`, `num_groups`, `is_empty`, `contains`, `to_set`, equality (groups in order,
  keys within a group unordered): equal to Java's. `get_dep_group(i)` out of range panics where
  Java throws.
- Callers that walk groups during change pruning use only `num_groups` / `get_dep_group` and
  are unchanged.

Not run by me: `tests/grouped_deps_test.rs` (unchanged file) on the new representation.

### 2. Reverse deps

The protocol code (`reverse_deps_utility.rs`) changed in three lines, all type adaptations
(`to_vec()` for `clone()`, unboxing the pending list). The storage went from `Vec<SkyKey>` to
`ReverseDeps::{Empty, Single, Many}` (`incremental_in_memory_node_entry.rs:20-58`):

- `as_slice().len()` is what every `len() == 1` test of the utility reads, and it is 1 for
  exactly the cases where the base `Vec` had one element. `Many` never holds fewer than two
  (`from_vec` normalises, `push` only grows), so no state exists that the base could not have.
- Growth: `Empty` -> `Single` -> `Many([first, new])` keeps registration order.
- The pending-operations list is the same list in a `Box`; `None` still means "no pending
  operations". `addReverseDep`, `removeReverseDep`, `checkReverseDep`, `consolidateData`,
  `getReverseDepsForDoneEntry`, `getAllReverseDepsForNodeBeingDeleted` and every `check_state!`
  in them are untouched. All of it runs under the node's lock, as before.

### 3. Node state without the retained snapshot

`in_memory_graph.rs:155-437`.

- `snapshot()` builds the `DoneEntry` from `entry` (value, error, events, version) under the
  node's lock, when `entry.is_done()`. Value and version therefore come from one state of the
  entry. Every former `state.snapshot.clone()` is now `state.snapshot()` under the same guard;
  `Node::snapshot()` and `Node::is_done()` lock for the read. No reader got a window it did not
  have. A reader cannot see "done without value": `snapshot()` returns `None` unless the entry
  is done, and a done entry has a value (`expect`).
- The outcome of the evaluation: `committed_outcome: bool` replaces "outcome is the done
  snapshot", `inflight.other_outcome` holds an undone outcome. I checked that a done outcome
  passed to `publish_outcome` is always the entry's own snapshot (`evaluator.rs:4209`,
  `simple_cycle_detector.rs:404-406, 435-436`; `Bubbled` entries are never published), so
  reconstructing it loses nothing. If the entry is no longer done when a done outcome is
  published, the passed `Arc` is kept (`in_memory_graph.rs:410-414`), as the base did.
- `has_outcome()` true with `outcome_entry()` `None` would make a waiter sleep while the stall
  gate counts it as runnable. It needs `committed_outcome` on an entry that is not done. Every
  done-to-not-done transition clears the flag: `refresh_snapshot` after `mark_dirty` in
  `invalidation.rs:568-569`, `evaluator.rs:2950-2956` (rewinding; skipped only when nothing was
  dirtied), `skyfocus_support.rs:143`, and `claim()`. Those are the base's refresh points, none
  was removed.
- Dirty nodes: the last build's value and deps live in `DirtyBuildingState` (unchanged); the
  snapshot was `None` for a node that is not done at the base too.
- `claim()`, `set_outcome_from_snapshot()`, the `InFlightState` accessors: each sets or clears
  what the base's field assignment did; `gc_inflight` drops the box only when all six fields
  are at their defaults, `cycle_rdeps` included.
- Locks: no new lock is held across a call that takes another node's lock inside the engine.
  `compute_claimed` still takes the node's lock under the wait graph's lock (order waits, then
  node, as at the base); `find_cycle` no longer takes node locks at all.
  `visit_value_and_direct_deps` (`walkable_graph.rs:121-134`) and `for_each_done_value` call a
  caller's closure under a node lock (see S4-8).
- `unsafe`: the thin `SkyKey` (`lib.rs:364-470`). One allocation `ThinKeyInner<K>` with a
  `#[repr(C)]` header (refcount, static vtable) at offset 0 (asserted at compile time); `clone`
  and `drop` are `Arc`'s protocol (Relaxed increment with overflow abort, Release decrement,
  Acquire fence, drop through the vtable with the concrete type); `Send`/`Sync` are justified by
  `Key: Send + Sync + 'static` (`lib.rs:287`). `Eq`, `Hash` and `Debug` delegate to the key as
  before, with pointer equality as a shortcut where `Arc::ptr_eq` was. I found no fault.
  Provisional only in the sense that Miri would be the proof (run: Miri on a test that creates,
  clones, compares, hashes and drops keys across threads). The other `unsafe` is S1-1. There is
  no `AtomicPtr` or raw pointer elsewhere in the engine diff.

Cost, not a finding: each read of a done dep now allocates a `DoneEntry`.

### 4. Boxed state and `ValueWithMetadata`

- `Option<Box<D>>` for `dirty_building_state`: `None` is "no building state" as before
  (`abstract_in_memory_node_entry.rs:37-41`, `as_deref`).
- `NodeVersion::ChangePruned(Box<(Version, Version)>)`: `of()` still returns the single-version
  form when both are equal; equality and hash are structural; `Debug` prints Java's text.
- `ValueWithMetadata`: the two rare variants are boxed structs with the same fields. `normal`,
  `error`, `create_value_with_events`, `wrap_with_metadata`, `just_value`, `get_events`,
  `get_maybe_error_info`, the equality used by change pruning (bare against bare by the key's
  `values_equal`; with events: value and `shallow_equals` of the events; errors: still
  `unported!("ErrorInfoValue.equals")`), and `Debug` are the same code on the new shape
  (`value_with_metadata.rs:132-310`).

### 5. Canonical keys and the graph map

- Canonicalisation returns the key instance already stored in the map
  (`get_key_value`, `in_memory_graph.rs:536-541, 577-588`) or stores the caller's. Lookup is by
  `Eq`/`Hash` of the key, which include the function name (`lib.rs:343-349`), so no kinds are
  merged and equal keys stay equal. It is an identity optimisation only; edges, the wait graph
  and the progress receiver compare keys by value.
- Shard choice is the low 7 bits of the graph's hasher over `SkyKey::hash`; equal keys land in
  one shard. The shard maps use separately seeded hashers.
- `create_if_absent*`, `get_if_present`, `get_batch_map`, `remove`, `get_values`,
  `get_values_or_null`, `get_done_values`, `get_all_node_entries`, `parallel_for_each` are
  unchanged apart from the map type.
- Iteration order. Java's `nodeMap` is a `ConcurrentHashMap` (`InMemoryGraphImpl.java:92`); its
  iteration order is unspecified. The base already iterated 64 shards chosen by a randomly
  seeded SipHash; now 128 shards by a randomly seeded foldhash. The order was not reproducible
  before and is not now, so nothing can have started to depend on it with these commits. Of the
  consumers in the engine: `dump.rs` sorts nodes by canonical name (line 235) and reverse deps
  (line 402); `graph_size` counts; the invalidation and deletion walks
  (`evaluator.rs:1053, 1132, 1174, 1202`, `skyfocus_support.rs:58`) call receivers in map
  order, as at the base and as Java does in its unspecified order.
- The new `get_done_values_of_function` and `for_each_done_value` return what
  `get_done_values` returns (done and with a value), filtered or visited in place.

### 6. Wait graph, cycles, bubbling

`key_owners: key -> (thread, stack index)` (`evaluator.rs:169-178`) replaces, in `find_cycle`,
"lock the node, read its owner, search the owner's stack".

- It is written at the one push (`compute_claimed`, `evaluator.rs:2555-2562`) and removed at
  the one pop (2574-2581) and in `unregister_thread` (1337-1346), all under the wait graph's
  lock. Stacks are strictly LIFO per thread, so the stored index stays right.
- Where the base's lookup gave `None`, the index has no entry: a node claimed but not started
  (`claimed_not_started`), a key handed to a fresh thread before that thread pushes it, a key
  between its pop and `publish_outcome`.
- Owner changes: the hand-off to a fresh thread sets the owner and pushes in one critical
  section. Waiters wait on the node's condvar for an outcome, not on an owner, so "registered
  under one owner, woken under another" cannot lose a wake-up; that code is unchanged.
- `WaitKeys::Many` is a set; `find_cycle` walks either the set or the index, whichever is
  smaller. The search is reachability with a visited set, so the order of the walk does not
  change its result.
- Chunks: a helper only ever computes keys of the current chunk, which are in the parent's
  recorded wait, so a helper that needs a key on the parent's stack still finds the cycle. A
  key of a later chunk that another thread already computes and that waits on the parent is
  found when its chunk is recorded (`closes_cycle`) or when the parent waits for it; at the
  base the other thread could find it first. Which side reports "in cycle" was already
  dependent on timing (the base's own `closes_cycle` path), and the cycle is reported by the
  cycle detector afterwards.
- After an interrupt or an abort the push and pop still pair (no early return between them;
  a function's panic is caught inside). After a panic that unwinds past `compute_claimed`
  itself the index keeps an entry, as the base kept the stack; that is the crash path.
- Error bubbling and `simple_cycle_detector.rs`: two reads of the snapshot changed form, nothing
  else. The stall gate's `Parked::Node` condition reads `has_outcome()`; see question 3.

### 7. Pools and thread counts

- Lifetime: `BatchPool` is a field of `Run` (`evaluator.rs:1589, 1658`); a `Run` is one
  `evaluate` call (`evaluator.rs:902-903`). `Drop` marks shutdown, wakes every worker and joins
  it (`evaluator.rs:1563-1579`). No thread survives the `evaluate` call, so none between
  commands. A failed or interrupted evaluation drops the `Run` the same way; a parent that
  unwinds waits for its helpers in `BatchJoinGuard::drop`.
- Hand-off between dispatcher and worker (`evaluator.rs:1489-1560`): a slot is in the idle list
  at most once, a job is put only into a slot just taken from the list, and the worker checks
  its slot under the slot's lock before it sleeps. I found no lost job and no lost shutdown.
- Reuse after a panic: a panic in a helper's `drain` is caught, the thread unregisters and goes
  back to the pool; the parent re-raises it. See S4-6 for the rest.
- A reused thread keeps its thread-locals. `DEPTH` is balanced on every path. The interrupt
  status of a helper that was interrupted stays set for later jobs of the same `Run`; by then
  the evaluation is aborting or interrupted and computes nothing more
  (`compute_claimed_now`, `evaluator.rs:2596-2601`), so I see no effect.
- The starvation fix: at the base a batch that got no helper (cap reached) ran wholly inline.
  Now it takes one key inline and asks again, and near the cap it works in chunks of
  `(helpers + 1) * 2`. The cap itself (`max_threads`, default 512) and the compute permits
  (`parallelism`) are unchanged: it was not fixed by allowing more running threads. (Idle pool
  threads: S4-7.) Java's counts for comparison: the evaluator's executors are sized by
  `QuiescingExecutorsImpl` (analysis threads, `--jobs` for execution, globbing threads,
  `lib/runtime/QuiescingExecutorsImpl.java:98-113`) and `SkyframeExecutor.DEFAULT_THREAD_COUNT`
  (`lib/skyframe/SkyframeExecutor.java:381`). Blaze's blocking engine with permits is the base's
  design and is not changed here.
- With the cap reached and more than one pending key, the done keys of the batch are now
  registered before the pending ones are evaluated; the base took all in index order on that
  path. The parallel path always registered done keys first, so both orders existed.
- Cached `available_parallelism` (`evaluator.rs:294-299`): only the default of
  `EvaluationContext`; the build's evaluations pass `--jobs` or the loading thread count.
  Java reads the processor count once as well: `DEFAULT_THREAD_COUNT` is a `static final`, and
  `LocalHostCapacity.getLocalHostCapacity()` caches for the server's life
  (`lib/actions/LocalHostCapacity.java:28-36`). A CPU quota changed between commands is not
  seen by either.

### 8. `ConcurrentSet`, `WeakInterner`

- `ConcurrentSet` (`progress.rs:346-425`): `len` is changed under the shard's lock, after the
  insert and after the removal. `contains`, `snapshot` and `take` return "empty" when `len` is
  0. A reader that overlaps an insert may miss it; that insert has not returned yet, so the
  reader is ordered before it, which the locked version also allowed. An insert that has
  returned is counted. `take` subtracts per shard under that shard's lock; the count cannot
  underflow.
- `WeakInterner` is in `blaze_cmdline`, not in the engine, and the engine does not use it or
  `fast_hash_one`. Read anyway: every lookup, upgrade and insert of one hash runs under one
  shard lock; a weak entry that fails to upgrade has no live instance left, so a new canonical
  instance does not coexist with an old one. No fault found. It was not reviewed against its
  callers.

### 9. Rules of the port

- Markers: S4-1, S4-2. No other `// Java:` marker in the diff moved away from its code.
- No `unported!` or `check_state!` / `check_argument!` was removed or weakened. The engine has
  new tuning constants (128 shards, the chunk size); they are not Java values (S4-5).
- Test files under `crates/blaze_skyframe` touched by the four commits:
  - `src/tests/model/driver.rs` (`43a077f9`): `rdeps_of` reads `reverse_deps.as_slice()` and
    iterates the boxed pending list. Same assertion.
  - `src/tests/rewinding_evaluator_test.rs` (`43a077f9`, `baab60e9`): two conditions read
    `owner()`, `has_outcome()`, `snapshot()` instead of the removed fields. Same conditions.
  - `src/progress.rs` (`d52c52e1`): new module `concurrent_set_tests`, one test.
  No test was deleted, ignored or weakened. No test was added for `BatchPool`, the chunked
  `eval_batch`, `key_owners`, `compress()`, `ReverseDeps` or the thin `SkyKey`.

## Outside the four commits (not part of the verdict)

- **O-1, provisional.** At the base and now: a node K that thread A has committed but not yet
  published (A is still signalling K's parents) can be rewound by another node's `Reset` and
  claimed by a thread C. A's `publish_outcome` then clears the owner C set and stores A's
  outcome for a node C is rebuilding; the wait graph loses K (at the base through the owner
  field, now through A's pop removing C's index entry). The index reproduces the base here; it
  does not add the fault. Worth a look by the engine owner.
- Disk: `/home` has 105 GB free, below the 150 GB at which leads run `scripts/clean-target`.

## Not covered

- No test was run. Root: the whole `blaze_skyframe` suite at `aad6e198` (the message of
  `baab60e9`, which rewrote `GroupedDeps` and `SkyKey` again, reports only
  `check --workspace --all-targets`), and the run named under S1-1.
- The parts of the four commits outside `crates/blaze_skyframe`.
- The callers of the new public helpers beyond the three sites named above.
