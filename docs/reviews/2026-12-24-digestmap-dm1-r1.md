# Review: dm1 recut r1, re-check of the changed hunks (staged, not compiled, not run)

Date: 2026-12-24, written 03:18 MST. Reviewer: read-only review task (Fable 5.2), same role as
`docs/reviews/2026-12-24-digestmap-dm1.md`. No code, test, script or baseline edited; no Cargo,
build, server or probe run; no subagents; no git index command.

**Verdict: PASS**, bound to `dm1.diff` sha256
`4d0f9c86f830b8e1a362c9aff06b258a364cb50c005a8d58333e562b39c20810` and the staged
`digest_map.rs` sha256 `5bc8855c6b9bc043714b5d724ce911c149cca10579fc21cf96588d7cc13d8eea`.

No S1, no S2, no blocking finding. Eight S4 findings, all in the tests, in comment wording or in
NOTE.md; two of them (R-1, R-2) I recommend before the first run, because each can cost a step
that has no fault in it. The file has not been compiled by anyone. I found nothing that I expect
not to compile.

## Sums read

| file | sha256 |
|---|---|
| `dm1/dm1-r1.interdiff` (432 lines) | 9f0aa04b3617b42b880a5aaacbaa038e6c048e52d3013b238c844606f249ccd3 |
| `dm1/dm1.diff` (836 lines, 4 files) | 4d0f9c86f830b8e1a362c9aff06b258a364cb50c005a8d58333e562b39c20810 |
| `dm1/new/crates/blaze_collect/src/nestedset/digest_map.rs` (785 lines) | 5bc8855c6b9bc043714b5d724ce911c149cca10579fc21cf96588d7cc13d8eea |
| `dm1/NOTE.md` | 6ea1935a53446267a1c54df9796f4bf7594ad63e361a1d9f0410e83e9f07ef29 |
| `reports/2026-12-24-dm1-r1-recut.md` | 64192eedd977714030724a35ddad789f0f06f2494b84d99be914c92f32c20127 |
| `dm1-69ca5fa1/dm1.diff` (the reviewed copy) | 69ca5fa159736d3ee06dd9b1a4d121708ab8605868cec8788eb04012fada92bb |
| `dm1-69ca5fa1/new/…/digest_map.rs` | 947a1cd0243bc055f5e138848cfb9a78e95a24c4287e73c08610c021e9ac1d96 |

All hashed by me before reading; the first five equal the sums in the task, the last two equal the
first report. Paths are under `~/.cache/blaze/work/debugger-fix/`. Line numbers below are the
staged r1 file (5bc8855c…). Java is `collect/nestedset/DigestMap.java` at the pin.

## 1. Is the interdiff the whole change? Yes.

- I made `diff -u` of the reviewed staged file (947a1cd0…) against the r1 file (5bc8855c…). Below
  the two header lines it is byte-equal to `dm1-r1.interdiff`.
- `Cargo.toml` (1ed02531…), `crates/blaze_collect/Cargo.toml` (0d0da579…) and `Cargo.lock`
  (823cfc26…) under `dm1/new/` are byte-equal to the reviewed copy's (`cmp`, and equal sums).
- `dm1.diff` is the step: `diff -u` of each of the four tree files against `dm1/new/` gives its
  body exactly. The tree bases still equal `make.py`'s (4c9470e9…, 8019a422…, be352832…,
  9b90fec1…), hashed by me during this review, before 03:18.
- `make.py`, `checks.txt`, `files.txt`, `extra.txt` are byte-equal to the reviewed copy's.
  `prepare.sh` differs only in its comment line and the one guarded sum, now 5bc8855c….
- `rustfmt --edition 2024 --check` on the staged file: clean.

## 2. The changed non-test hunks

### N-1, :270-274: correct, and it should compile

`old_table.keep_alive[i].get().unwrap_or_else(…)` is `&Box<dyn KeepAlive>`. `&**` of it is
`&dyn KeepAlive`: the prefix operators bind after the method chain. The path call
`KeepAlive::clone_box(arg)` takes `&Self`, so `Self` is the trait object, with no auto-reference
step. For an unsized `Self` the blanket impl cannot hold (its type parameter is `Sized`), so the
object's own vtable entry is the one candidate. The call therefore reaches the concrete handle's
`clone_box`, which is `Box::new(self.clone())` on the handle. It clones the handle, not the
reference to the box. The doc paragraph at :28-30 states the trap correctly.

### F-1, :116-125: the lifetime is now sufficient

`current_table<'g>(&'g self, guard: &'g Guard) -> &'g Table`. The result is tied to a shared
borrow of the map and to the guard, so it can outlive neither.
- Drop needs `&mut self`, which cannot exist while a `&'g self` borrow lives.
- A swapped-out table is protected by the guard under which it was loaded.

The SAFETY text is true in each of its three statements, the Drop case included. All seven call
sites type-check with the tighter signature (:141, :169, :174, :190, :262, :299, :310), and so
does the block result at :188-192, whose guard is the local of :166.

### F-2, :171-186: sound

- **Order.** `_resize_lock` is a local of the block that yields `resized`. It is dropped at the
  block's end (:179), before `if resized` (:180). The flush at :185 therefore runs with no lock
  held: the read lock is taken at :189. On unwind out of the resize the lock is released too.
- **Guard.** It is the guard of :166, alive to the end of the function. `Guard::flush(&self)`
  exists in 0.9.21.
- **Can the flush free a table that a pinned reader still holds? No.** I read the vendored
  crossbeam-epoch 0.9.21 again (`Guard::flush`, `Local::flush`, `Global::push_bag`,
  `Global::collect`, `Global::try_advance`, `SealedBag::is_expired`, `Local::pin`,
  `Local::finalize`).
  - The flush seals the thread's bag with the global epoch read at that moment and queues it,
    then runs one collection: one attempt to advance the epoch and at most `COLLECT_STEPS` (8)
    expired bags.
  - A sealed bag expires when the global epoch is two or more past its seal.
  - `try_advance` does not advance while any participant is pinned at an epoch other than the
    current one. So a participant that stays pinned lets the epoch move at most one step.
  - A reader that holds the old table pinned before the swap, hence before the seal. While it
    stays pinned the bag cannot expire. The same holds for the resizer, which is pinned across
    its own flush.
  - A reader that pins after the swap cannot reach the old table.
  The flush changes only when the bag is sealed (now, in place of at 64 deferred items or at the
  thread's end). `defer_destroy`'s contract is unchanged.
- **What the flush can run on this thread:** destructors of older, already expired garbage of
  any user of the default collector (other replaced tables; rayon's deques, through
  crossbeam-deque, the only other dependent in the lock). It runs them pinned and without a
  lock. `pin()` already did the same on every 128th pin, so this is no new kind of event. The
  one production caller holds no lock across the map calls (`compute_digest_map_if_absent`
  returns an `Arc` and releases `state`).
- **No Java-visible change:** the flush sits between Java's unlockWrite (:118) and readLock
  (:122) and touches no map state.

**NOTE.md's corrected account is true for 0.9.21**, with one imprecise item (R-6): who seals, what
the flush's own collection can and cannot free, and that a later collection by any thread frees
the table.

### F-3, :224-230: Java's condition, place, class and text

- **Condition.** Java passes the slot length as `len` (DigestMap.java:148-151) and
  `Fingerprint.digestAndReset(buf, offset, len)` turns the JDK's DigestException into
  IllegalStateException "failed to digest" (util/Fingerprint.java:112-120). The JDK's documented
  contract for that call is that no partial digest is returned: it fails when `len` is less than
  the digest's length. The port fails when `value.len() > self.digest_length`. Same condition.
  The JDK's other failure of that call (buffer shorter than offset plus `len`) cannot occur:
  the block is `tableSize * len` bytes.
- **Place.** After the claim (:212-223), before the byte stores (:231-237), the keep-alive
  (:238-243) and the key store (:244). Java: after compareAndSet (:143), before `keys.set` (:152).
- **Class and text.** `check_state!` panics with `IllegalStateException: failed to digest`, the
  crate-wide form for that class. The cause is not carried; the PORT lines at :226-228 say so and
  why. That is an honest S3-style mark, not a guess.
- **The slot after a failure: as Java leaves it.** Key at the marker, bytes not written,
  `allocatedSlots` not given back. (The keep-alive slot is unset, which has no Java counterpart.)
- **Outside the slot, not a finding.** The port resets `digest` before it checks. As far as I
  know the JDK's own provider checks the length before it computes, so Java's fingerprint would
  keep its state; I could not read JDK source here, and no record holds this. It is observable
  only to a caller that catches the exception and uses the fingerprint again; none does, in Java
  or here.
- **Unchanged from the first report:** after such a failure a later resize panics at :273 with a
  Rust-only message, where Java would copy the marker as a key. F-3 makes that state reachable
  through a Java-defined exception, but only after an exception that nothing catches.

### Orderings, locks and unsafe sites that the interdiff touches

- `digest.digest_and_reset()` moved out of the `zip` into a `let` (:229). It runs at the same
  point as before. No ordering changed.
- The write-lock scope (:171-179): same extent as before; the result is carried out in `resized`.
- U-a (:124): signature and comment only. U-b (:294) and U-c (:349-355): untouched, and N-1
  changes nothing they rest on (the new table still gets its own clone before the swap).
- No `Ordering` argument differs between the two files.

## 3. The tests

### T-2, :450-505: equals DigestMapTest.java:117-119

Sleep 1000 ms, set `done`, then one bounded wait of 1000 ms per thread through that thread's own
channel (the sender is a named local of the closure, dropped at the thread's end or on unwind),
then the recorded failure. A thread still running is left behind, as Java's is. Worst case 17 s.
The loop body is unchanged. See R-3 for one consequence.

### The F-3 test, :633-642: expectation from the Java

A SHA-1 map (20-byte slots) and a SHA-256 digest (32 bytes): Java throws IllegalStateException
"failed to digest" (Fingerprint.java:119). The `should_panic` text is that class and message. The
map, the guard and the read lock are released on unwind.

### T-1a, `blaze_only_concurrent_readers_and_inserters_agree_across_every_resize`, :648-686

- **Hang:** not on a correct map. A full table needs a size of at most 4 × (threads − 1) = 28
  slots (the bound: keys in a table ≤ nextResize − 1 + threads − 1); the smallest table here is
  1024. See R-5 for the faulty-map case.
- **Timing or sleeps:** none. The three asserts are schedule-independent: 0 failures, size 8192
  (the count passes 768, 1536 and 3072, and never reaches 6144: at most 4096 + 8), 4096 slots.
- **Does it test what its name says? Only in part: R-2.**

### T-1b, `blaze_only_replaced_tables_drop_each_keep_alive_once`, :737-784

- **Hang:** no. Four threads on a size-4 map can fill the size-8 table exactly (8 ≤ 6 − 1 + 3),
  but there is no reader of an absent key and no ninth inserter into it; every later table has
  room. The flush loop is bounded.
- The count logic is right: 2048 handles from the callers, one clone per first insert, one per
  key per resize; all dropped when the current table (Drop) and the eight replaced tables
  (collector) are gone. `table_size() == 1024` is certain.
- **Timing: R-1. What it cannot see: R-4.**

## 4. Markers and PORT lines

- M-1: done. One marker per Java method, each on its port and on the declaring line: :21→37,
  :43→41, :53→47, :78→36, :98→58, :138→68, :154→104, :198→137, :259→170, :359→80, :374→186,
  :387→198, :394→202, :399→206, :406→219. The `#[cfg(test)]` wrappers (:313-341) and
  `slot_digest` (:127-128) cite in prose. The four markers on the ported JUnit tests (:507-525)
  are the tree's own, unchanged, on the right lines (49, 73).
- M-2: done (:53).
- M-3: done. Three PORT lines (:13-15, :31-32, :85-87), each true. :80-82 now covers all three
  functions of blaze_util's enum, and `DigestLength`'s default is at
  vfs/DigestHashFunction.java:46-48.
- New comments state nothing unrecorded, except the wording in R-7.
- No copied text. I searched the crossbeam-epoch source for seventeen phrases of the new
  comments: sixteen do not occur, and the seventeenth is the single word "expired", which the crate
  has in the identifier `is_expired`. The JDK cause's text is not given. No home path in the staged file or the diffs.
- No `unported!`, `unimplemented!`, `todo!`, `unreachable!`, `expect` or bare `unwrap`.

## 5. Findings

No S1, S2 or S3. All S4; none blocks.

**R-1 (S4; recommended before the first run). T-1b's wait is bounded by a count, so it depends on
timing**, :774-779. The loop gives the collector 100 000 flushes, which is some tens of
milliseconds of this thread's own running time. The epoch advances only when no thread is pinned
at an older epoch. Under judge 1 (`--test-threads=4`) T-1b's last loop overlaps T-1a (8 threads)
and, by the name order in which the harness starts tests, most likely both `concurrency_test_*`
(32 threads): about 41 busy threads on at most 12 cores (14, less the two kept free). A thread that is switched out while pinned holds the epoch back until it runs
again, and with three or four threads per core that is a matter of milliseconds per step. The
loop will usually win; it can lose with no handle lost, and the step then fails falsely. Change:
bound it by time, not by count:
```rust
let deadline = std::time::Instant::now() + Duration::from_secs(30);
while live.load(Ordering::SeqCst) != 0 && std::time::Instant::now() < deadline {
    epoch::pin().flush();
    std::thread::yield_now();
}
```
Still no sleep and no hang; the asserts after it stay.

**R-2 (S4; recommended before the first run). T-1a's key walk gives every thread a private
segment for the whole resize phase**, :665. Thread `t` starts at `512 * t`. At equal speed each
thread inserts its own 512 keys in its first 512 steps and nobody else touches them; all three
resizes happen in those steps; after them every read hits a table that no longer changes. So in
an evenly scheduled round:
- no thread reads a key that is present while an insert or a resize is in progress;
- no two threads are ever on the same key.

What remains is the race for the write lock, misses beside other threads' slots, and whatever
overlap uneven scheduling adds. A fault such as "a key visible before its digest" or "a table
published before its bytes" can pass. Change: let the threads meet on every key. Smallest form:
in the even rounds use `let index = step;` for all threads (one common start), and keep the
present walk in the odd rounds. The three asserts hold for both. Also at :645-646: "would get a
wrong digest" should be "can get a wrong digest or crash"; without a sanitizer a read of a freed
table often still finds the old bytes.

**R-3 (S4). T-2: a worker that panics no longer fails `concurrency_test_*`.** With plain threads
the panic ends the thread, the channel closes and the test passes, as Java's does when a worker
dies of an uncaught exception. The tree's present test (scoped threads) fails in that case.
T-1a's scope still catches panics on the same paths. Change, if wanted: keep the `JoinHandle`s;
for each thread whose channel closed within its wait, `join()` it and `resume_unwind` an `Err`.

**R-4 (S4). T-1b does not check that the map holds its handles while it lives.** It asserts only
after the map is dropped. A resize that failed to give the new table its clones would end with
`live == 0` and `dropped == made` just the same. NOTE.md's line "a missing clone-box leaves
live > 0" is wrong. Change: before `drop(map)`, run the same bounded flush loop until `live` is
`key_count` and assert `live == key_count as isize` (one handle per key in the current table, and
every replaced table already freed while the map lives, which is also F-2's purpose).

**R-5 (S4). T-1a and T-1b hang, not fail, on one kind of fault.** If a thread panics between the
claim and the key store, the marker stays and every other scoped thread that reaches that slot
spins; the scope never returns. No such panic exists on a correct map. Change, if wanted: plain
threads and a bounded wait as in T-2, with a failure when a thread has not ended.

**R-6 (S4, NOTE.md only).** "A thread exiting" is listed among the threads that free the table.
An exiting thread queues its bag; it collects only if that pin happens to be its 128th-multiple
one. Drop the item or say so.

**R-7 (S4, wording), :181-184.** "so that it is freed … once its readers are done" reads as
prompt. It is freed by the next collection of any thread after the epoch has advanced twice,
which needs later pins. Change: "so that any thread's later collection can free it (with its
keep-alive handles) once its readers are done".

**R-8 (S4, note for later).** Java's three-argument `Fingerprint.digestAndReset` is carried out
inline at :229-237 and cited in prose. If blaze_util ports that method, this site should call it.
No change now.

## What the fixer needs

1. Recommended before the run: R-1 and R-2 (test module only).
2. At the owner's choice: R-3, R-4, R-5 (tests), R-7 (one comment), R-6 (NOTE.md).
3. Changes inside `mod digest_map_test` and comment wording do not need this role again. A change
   to any other non-test line does.

## Verdict

**PASS**, bound to `dm1.diff` sha256
`4d0f9c86f830b8e1a362c9aff06b258a364cb50c005a8d58333e562b39c20810` and the staged `digest_map.rs`
sha256 `5bc8855c6b9bc043714b5d724ce911c149cca10579fc21cf96588d7cc13d8eea`. No blocking finding.
