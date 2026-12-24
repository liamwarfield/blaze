# Review: dm1, DigestMap's lock-free table on crossbeam-epoch (staged, not compiled, not run)

Date: 2026-12-24. Reviewer: read-only review task (Fable 5.2). No code, test, script or baseline
edited; no Cargo, build, server or probe run; no subagents.

**Verdict: PASS**, bound to `dm1.diff` sha256
`69ca5fa159736d3ee06dd9b1a4d121708ab8605868cec8788eb04012fada92bb`.

The PASS covers the design, the three `unsafe` sites, the orderings and the faithfulness of the
staged text. It does not say the file compiles: it does not (N-1, the author's own find, which I
confirm). No finding is blocking. Seven non-blocking findings and one owed test are listed; two of
them (F-1, F-2) I recommend folding into the same recut as the compile fix.

## Sums read

| file | sha256 |
|---|---|
| `~/.cache/blaze/work/debugger-fix/dm1/dm1.diff` (525 lines, 4 files) | 69ca5fa159736d3ee06dd9b1a4d121708ab8605868cec8788eb04012fada92bb |
| `dm1/new/crates/blaze_collect/src/nestedset/digest_map.rs` (582 lines) | 947a1cd0243bc055f5e138848cfb9a78e95a24c4287e73c08610c021e9ac1d96 |
| `dm1/NOTE.md` | 84430c1b9ffbd44a0c2916b1a20caef5155315816bb0d8a31873a32a5627b6d5 |
| `dm1/new/Cargo.toml` | 1ed0253177721f23b553102ca78057602a2718f991f69236dd490ee790578602 |
| `dm1/new/crates/blaze_collect/Cargo.toml` | 0d0da579185170931a9e49a7d82a3990022df93255cde00e5ded3a180be1d4b5 |
| `dm1/new/Cargo.lock` | 823cfc26f19c42b7f7f7c5738b60cc5214b4127acdd68fa2eb1d224985b4ae7d |
| `debugger-fix/reports/2026-12-24-dm1-self-found-fault.md` (root's addition) | 89b20f35f5430491df69a6db0680ba9f48eebb938114a759d14b2e34ee2b29ca |

All hashed by me; the first three equal the sums in the task, the three manifests equal the list in
`prepare.sh`. Tree bases at review time equal `make.py`'s: digest_map.rs 4c9470e9…, Cargo.toml
8019a422…, blaze_collect/Cargo.toml be352832…, Cargo.lock 9b90fec1…. `dm1.diff` and the staged
file were re-hashed after root's mid-review message: unchanged.

Line numbers below are the staged digest_map.rs (947a1cd0…). Java is
`com/google/devtools/build/lib/collect/nestedset/DigestMap.java` at the pin.

## What I checked

- The staged file whole, against DigestMap.java whole (222 lines), DigestMapTest.java, the one
  Java caller (NestedSetFingerprintCache.java:65, :99-116) and the one Rust caller
  (nested_set_fingerprint_cache.rs:220-250; a bare-name grep of `DigestMap`/`digest_map` over
  crates/ finds no other user).
- crossbeam-epoch 0.9.21 in the local registry (the version in the lock): `Atomic::load/swap`,
  `Shared::deref/into_owned`, `Guard::defer_destroy`, `unprotected`, `pin`, the `Send`/`Sync`
  impls of `Atomic`, and the collector internals that decide when a deferred item runs (the local
  bag, sealing, expiry, where `collect` is called).
- NOTE.md as claims: every row of its Ordering table and every cited line number matches the
  staged file. Three of its statements are incomplete; they are F-1, F-2 and O-1 below.
- The manifests against the tree (plain `diff`), home paths, panics, markers, comment wording
  against crossbeam's source, and the smear values (recomputed independently in int arithmetic).

## 1. Memory safety and concurrency

### The three unsafe sites

**U-a, :110 `table.deref()` in `current_table`.** Sound on every path that exists in the file.
- Never null: `Atomic::new` at :98, and the only later write is the swap of an `Owned` at :254.
- A reader that still holds an older table: it loaded the pointer after pinning (:125-126, :151/:154,
  :164). The resizer's `defer_destroy` cannot run before every participant pinned at the time of
  the swap has unpinned, including the resizer itself, which keeps using its own `&Table` to the
  old table until :254 and holds a stale one from :154. This is the library's contract and I
  checked the mechanism (seal epoch taken at or after the defer; an item expires two epochs
  later; a pinned participant allows at most one advance).
- All readers and the resizer pin the same (default) collector. `unprotected()` is used only in
  Drop.
- What the SAFETY comment leaves out is Drop: see F-1.

**U-b, :260 `guard.defer_destroy(old_table)`.** Sound.
- Handed over once: the swap runs only inside `resize_table_write_locked`, which is called only at
  :159 under the write lock, and the pointer handed over is the swap's own return value.
- Unreachable for later pins: after :254 `self.table` names the new table and nothing else stores
  the old pointer.
- No inserter still writes the old table: inserters load the table under the read lock (:163-164)
  and finish `insert_key` before releasing it, so the write lock excludes them for the whole
  resize.
- The deferred closure moves a `Table` to another thread. `Table` is `Send + Sync` without any
  manual impl (see "Send/Sync"), and it borrows nothing (`dyn KeepAlive` in a `Box` is `'static`,
  `K: 'static`).

**U-c, :316-322 Drop.** Sound. `&mut self` excludes every method, and no `&Table` escapes a method
(all are bound to a guard that is a local of a `&self` method). The pointer freed is the current
one; swapped-out tables are other allocations owned by the collector and do not refer back to the
map. `Relaxed` is enough under `&mut self`.

### The paths the task names

- **Inserter that loses the race for a slot** (:186-197): re-reads the same slot, as Java :143-146.
  It then sees the marker and yields, or the key. Two inserters of one key walk the same probe
  path and slots never return to EMPTY, so no double insertion.
- **Reader that sees a slot in progress** (:331-337): the marker is neither the key nor EMPTY, so
  it probes on, as Java :84-90. It never reads that slot's bytes.
- **Panic between steps.**
  - In the resize before :254: `new_table` is a local and is dropped with its clones; the old table
    stays current; the write lock is released on unwind (parking_lot does not poison).
  - Nothing can panic between :254 and :260.
  - In `insert_key` between the CAS (:187) and the key store (:211): the slot stays at the marker
    for ever, later inserters that reach it spin, and a later resize panics at :239. Java has the
    same stuck slot after an exception at :148-151 (it would copy the marker rather than throw).
    Nothing between :193 and :211 panics in practice (`digest_and_reset`, a handle clone, an
    allocation). Memory-safe in every case: `id` is never dereferenced, so no state of the key
    array can cause a bad read.
- **Can a deferred destruction free a table a pinned reader can still reach?** No (U-a, U-b).
- **Guard held across lock waits** (:151 to the end of the insert): no deadlock. Nothing in the
  process ever waits for an epoch to advance; `defer_destroy` queues and returns. No thread takes
  one lock while holding the other (:156 is dropped at :161 before :163). No deferred destructor
  runs under either lock: `pin()` is called before the locks, and `defer` only moves a bag. The
  pin delays the process-wide epoch only for as long as the lock holders work: one table copy, or
  the CAS winner's few steps. It is unbounded only in the two states that are already a livelock
  in Java (a stuck marker, O-1's full table).
- **Reclamation delayed without bound: yes, but not through a guard.** See F-2.

### Orderings

All as NOTE.md states, and each is strong enough.
- Table pointer: SeqCst load (:105) and swap (:254). The new table's keys, keep-alives and bytes
  are written before `Owned::new` and published by the swap.
- Key slot states (0 empty, 1 in progress, else identity): SeqCst load, CAS and store everywhere,
  which is at least Java's volatile get/compareAndSet/set.
- Bytes before key: the byte stores (:199-204) and the keep-alive (:205-210) precede the SeqCst
  key store (:211) in the writer; a reader reaches `slot_digest` only after a SeqCst load that
  returned that key (:331, or :184 on the present-key branch). Relaxed on the bytes is covered.
  In the resize, the old bytes were written under a read lock that was released before the write
  lock was granted.
- `allocated_slots`: SeqCst `fetch_add(1) + 1` is incrementAndGet; `fetch_sub` is
  decrementAndGet.
- **Data races under Rust's rules:** none. The bytes are `AtomicU8`, the keys `AtomicUsize`, the
  keep-alive slots `OnceLock`; the other `Table` fields are written before publication and never
  again. A reader that raced a writer on a slot's bytes would read old values, not undefined
  behaviour, and the ordering argument shows it cannot even do that for a slot whose key it saw.

### Send/Sync

No manual impl in the file. `DigestMap` is `Send + Sync` because `Atomic<Table>` is when `Table`
is, and `Table` is through `trait KeepAlive: Send + Sync` (:24) with the blanket impl's
`K: Clone + Send + Sync + 'static` (:28). Both bounds are needed and used: `clone_box(&self)` is
called by the resizer on a handle another thread stored (Sync), and the old table's handles are
dropped on whichever thread collects (Send). The production `K` is `ThinChildren<T>` with
`T: Send + Sync + 'static` at the caller.

### Keep-alive across a resize

A key's identity stays reserved for the life of the map: the handle is set before the key is
visible (:205 before :211); the resize gives the new table its own clone before the swap
(:237-243); the old table's handles are dropped only when the old table is destroyed. This is
also what the author's proposed compile fix keeps (see N-1).

## 2. Faithfulness to DigestMap.java

- Probe (`(index + 1) & (size - 1)`), home slot (`hash & (size - 1)`), smear (int multiply, rotate
  left 15, int multiply), getNextResize (`size * 3 / 4`, with wrap), the resize trigger
  (`incrementAndGet() >= table.nextResize` against the table read before the increment), the
  re-check `table == this.table` under the write lock, the rehash in old index order with
  firstFreeIndex, the table re-read under the read lock, the digest read after the read lock is
  released, the give-back on a present key, the yield on the marker: all in Java's order.
- Locks: Java uses StampedLock only through readLock/writeLock (no optimistic read anywhere in
  the class), with try/finally; readDigest takes no lock. `parking_lot::RwLock<()>` guards with
  scope ends at :161 and :166 do the same; `read_digest_by_id` takes no lock.
- Same key inserted twice at once: first digest wins, the second caller's `digest` is not reset,
  the count is given back; as Java :154-157.
- `digest_length`: Java's `getDigestLength(bytes, offset)` equals the maximum length for every
  function at the pin (the only `DigestLength` implementation is `DigestLengthImpl`; no caller
  of the four-argument `register`). The collapse is right. Taking the length from an empty
  digest is not a guess (blaze_collect cannot reach blaze_vfs's `digest_length`).
- **The identityHashCode PORT note (:356-357) is accurate** (`key as u32 as i32` is the low 32
  bits of the address), and it is the only note for it. **Nothing observable depends on the hash
  value:** it decides slot positions and probe lengths only; digests, return values and the
  resize trigger do not depend on positions. Java's value is not stable across runs either. The
  address is stable for the life of the allocation, which the map holds.

## 3. Unported paths under another name

No `unported!`, `unimplemented!`, `unreachable!`, `todo!`, `expect` or bare `unwrap` in the file.
- :147 `assert!(id > INSERTION_IN_PROGRESS)`: guards the two reserved values. 0 is Java's null
  key (which Java does not support either: it would store null over its own marker); 1 has no
  Java counterpart. Not a Java path.
- :209, :242: unreachable by the CAS and by firstFreeIndex. Rust-side invariant checks.
- :239: reachable only after an earlier panic inside `insert_key` (see "Panic between steps").
- One weakened check: F-3.

## Findings

No S1. Ranked as AGENTS.md says.

**F-3 (S2, masked; not blocking). A digest longer than the map's slot is cut silently**, :199-204.
`zip` stops at the slot's length. Java :148-151 passes the slot length to
`Fingerprint.digestAndReset(buf, offset, len)`, which fails with IllegalStateException
"failed to digest" (util/Fingerprint.java:112-120) when the digest does not fit. The shorter case
agrees with Java (the rest of the slot stays zero). Masked: the one production caller uses
SHA-256 on both sides and the tests use one function per map. Today's tree has no check either
(it stores whatever length comes). Fix: a `check_state!`-style panic with Java's text when the
returned digest is longer than `digest_length`, placed after the CAS as in Java.

**T-1 (S3, owed test). No test would catch a lost publication or a use-after-free.**
`concurrency_test_*` (128 keys, initial size 4) performs six resizes and 128 insertions in its
first moments and then only reads a stable table for a second. The replaced tables are not even
freed during the test (F-2), and a plain test run has no sanitizer. Owed, as Blaze-only tests in
this file:
- `blaze_only_concurrent_readers_and_inserters_agree_across_every_resize`: several threads, many
  short rounds, each round a fresh map of initial size 1024 (so O-1 cannot occur) and a few
  thousand fresh keys spread over the threads; every thread reads before it inserts and checks
  every digest it gets from either call against the key's own digest; a zero or mixed digest
  fails. Each thread calls `epoch::pin().flush()` in its loop so replaced tables are really freed
  while readers run.
- `blaze_only_replaced_tables_drop_each_keep_alive_once`: a keep-alive type that counts clones
  and drops; insert through several resizes from several scoped threads, drop the map, then flush
  from the main thread (bounded retries) until live handles reach zero; assert drops equal clones
  and never exceed them.
The first of these is also the test to run under a sanitizer or Miri if root ever opens such a
lane; until then the unsafe sites rest on review.

**F-1 (S4, recommended in the recut). `current_table` promises more than its signature holds**,
:104-111. It returns `&'g Table` bound to the guard only, and the SAFETY text says the table
outlives the guard. That is true for swapped-out tables; it is not true for the current table,
which Drop frees at once. Every caller today also holds `&self` for longer than the reference
lives, so there is no faulty path. But a later safe edit in this module could keep the reference
past the map with no `unsafe` written. Fix: take `&'g self` (one token) and add the Drop case to
the SAFETY comment.

**F-2 (S4, resource use; recommended in the recut). A replaced table can stay allocated without
bound of time**, :260. NOTE.md says the next collecting thread drops it. In crossbeam-epoch
0.9.21 the deferred item first sits in the resizing thread's own bag, which reaches the global
queue only when that thread has deferred 64 items, calls `flush`, or ends. A long-lived worker
that resizes a few maps never gets there. Consequences:
- up to about one more table's worth of memory per map stays held (the replaced tables sum to
  less than the current one), with one boxed handle per key;
- after `NestedSetFingerprintCache.clear` drops a map, the handles in its replaced tables still
  keep those children arrays alive, where Java's collector would free them.
No wrong output. Fix: call `flush()` on the guard once after a resize, **after the write lock is
released** (so no destructor runs under it), or decide to accept the retention and say so in the
PORT note.

**T-2 (S4). `concurrency_test_*` can hang where Java's returns.** See O-1 for the state. Java's
test joins each thread for at most 1000 ms (DigestMapTest.java:117-119) and then ends; the port
uses `std::thread::scope`, which waits for ever. With today's locked map that difference could
not matter; with the ported table it can. The chance is small (eight threads must be inside the
first insert within about a microsecond of each other, and thread starts are spread wider than
that), so I do not call the test timing-fragile for false failures: it asserts nothing about
time. But a hang costs a killed step. Fix: plain spawned threads with shared `Arc` state and a
bounded wait per thread, as Java.

**M-1 (S4). Two Java methods carry two markers each.** readDigest at :123 and :280,
insertAndReadDigest at :139 and :299. The diff adds the markers on the `_by_id` functions and
leaves the ones on the `#[cfg(test)]` wrappers. One marker per method: keep :123 and :139, and
name the Java method in prose on the wrappers. `slot_digest` (:113) stands for Java :72-74 and
:130-132 and cites neither.

**M-2 (S4).** :44 says `Table.<init>`; the crate's form for a nested class is
`DigestMap.Table.<init>` (compare `Extrema.RegularExtrema.<init>` in blaze_collect).

**M-3 (S4). Three stand-ins have no `// PORT:` line.** PORTING.md asks for one where the port is
not literal. The file explains them in doc comments only, or not at all:
- epoch reclamation for the collector that keeps a replaced table alive (only in the root
  Cargo.toml comment and the SAFETY texts);
- the keep-alive handle for the key array's strong reference (:21-23);
- `usize` 0 and 1 for null and the marker object (:13-19).
Also :71-73 says "both of Blaze's digest functions" while `blaze_util`'s enum has three; all are
fixed-length, so only the wording is off.

All other markers are on the declaring item with the right Java line (:18→37, :34→41, :69→36,
:86→58, :172→137, :226→170, :326→80, :341→186, :354→198, :361→202, :366→206, :373→219).

## Notes (not findings)

**N-1, compile note; root's question (a) and (b).** I had reached the same diagnosis before
reading the author's file.
- (a) **I agree with the diagnosis.** At :237-240 the receiver is a reference to a boxed trait
  object. Lookup rejects the box (it is not `Clone`), then accepts the blanket impl with the
  reference itself as `K`, because a shared reference is `Clone + Send + Sync` and lifetimes are
  not weighed at that step. The `'static` bound then fails in the borrow check. It cannot compile
  into a dangling handle: the bound is what stops it. **I agree with the proposed call form**,
  `KeepAlive::clone_box(&**…)`: the argument type fixes `Self` as the trait object, and the
  blanket impl cannot apply to an unsized type, so there is one candidate. The same trap waits
  for any later `.clone_box()` written on a reference; one line of comment at :24-32 would warn
  the next editor.
- (b) **The fix changes nothing I judged.** With it the new table holds its own clone of the
  caller's handle made through the vtable, which is what the keep-alive argument above assumes.
  U-a, U-b, U-c, every ordering, both locks and the tests are untouched. My line numbers refer to
  the staged file; lines after :240 move by one.

I found nothing else that I expect not to compile. Checked in particular: the `Box<K>` to
`Box<dyn KeepAlive>` coercion at :206, `Ordering` imported both by the glob and by name in the
test module, the temporaries in the three `#[cfg(test)]` readers, `hash` shadowed by a local.

**O-1, an inherited Java hazard.** NOTE.md says a probe always reaches an EMPTY slot. Java does
not guarantee that for a very small table: an inserter that finds the table already replaced
skips the resize, whatever the count. With size 4, eight threads that all read the table and
count before the first swap put eight keys into the size-8 table; a reader of an absent key then
never returns (nine or more stall the inserters too). The port copies Java exactly here and
should. The production size is 1024: more than 1280 threads would have to be inside the first
insert at once. It matters only for T-2, and such a reader also stays pinned.

**O-2.** `read_digest_by_id` has no counterpart of the :147 assert. With id 0 it reports a hit on
the first empty slot (Java does the same for a null key); id 1 would match a marker. Production
ids are non-null aligned addresses. A `debug_assert!` would be enough.

**O-3.** Java fails at 2^26 slots with SHA-256 (the byte array's int length goes negative); the
port keeps growing in `usize`. :230 uses a plain `* 2` while :369 wraps. Out of practical range
(over 25 million keys in one map).

**O-4, cost.** Each read builds a `Vec` (:114-120) and each key costs one box per table it has
lived in; a slot is 64 bytes against Java's 36 or 40. Not judged here.

**H-1, housekeeping.** `dm1/step.log` is dated 12-23 10:08 to 10:14, before this staging, and its
judge line reads "0 passed … 314 filtered out". It belongs to an earlier step in the same
directory; it should not be read as dm1's log. `dm1/digest_map.rs` (9389e9ca…) is make.py's
unformatted source and differs from the staged file only by rustfmt, as `prepare.sh` intends.

## 5. Tests

- The four DigestMapTest tests are present under their Java names: `simple_test_sha1`,
  `simple_test_sha256`, `concurrency_test_sha1`, `concurrency_test_sha256`. Their bodies are not
  changed by the diff.
- The four new tests carry `blaze_only_`. Their expectations follow from the Java:
  - smear(0)=0, smear(1)=-1017931171, smear(-1)=-1141985264, smear(16)=256826211: I recomputed
    all four; they match root's values and the file.
  - Home slots: 16→3 (of 4), 3 (of 8); 64→3, 7; 104→3, 3; 112→3 (of 4). Recomputed, match.
  - The traces: 16 then 104 in a size-4 table give slots 3 and 0, and 112 misses after 3, 0, 1.
    The third allocation reaches nextResize 3, the table doubles, old slot 0 (64) moves to 7,
    old slot 3 (16) to 3, then 104 takes 4; three slots allocated. A present key gives its count
    back and leaves the caller's digest unreset. All as Java :80-91, :110, :143-157, :174-181.
  - The slot positions rest on the address stand-in for identityHashCode, which has no Java
    value to compare with.
- The judge filter `nestedset::digest_map::` matches the module path of all eight.
- Timing-fragile: no false failure from timing. One hang path: T-2.
- A concurrent test that would catch a lost publication or a use-after-free: none. Owed: T-1.

## 6. Manifests

Exactly as asked, by `diff` of each staged file against the tree:
- root Cargo.toml: `crossbeam-epoch = "0.9"` under `[workspace.dependencies]` (line 37; the table
  runs from line 13 to 86), with three comment lines above it. Nothing else.
- crates/blaze_collect/Cargo.toml: `crossbeam-epoch.workspace = true`. Nothing else.
- Cargo.lock: one line, `"crossbeam-epoch",` in blaze_collect's dependency block, in sorted
  place. One `crossbeam-epoch` package in the lock (0.9.21), already there through
  crossbeam-deque. Default features give `std`, which `pin()` needs and crossbeam-deque already
  turns on.

## 7. Copied text and paths

- Comments: the SAFETY texts, the KeepAlive text and the PORT note are the author's own words. I
  searched crossbeam-epoch's source for eleven of their phrases; none occurs. The three short
  inline comments that follow Bazel's own comments (:126, :164, :167) are Bazel text, which
  PORTING.md says to keep. The smear attribution is kept.
- No literal home path in the four staged tree files or in `dm1.diff`. (`prepare.sh` has one; it
  is not a tree file.)

## What the fixer needs

1. N-1: the author's one-hunk fix at :237-240, as proposed.
2. Recommended in the same recut, one small hunk each: F-1 (`&'g self`, SAFETY text), F-2 (flush
   after the write lock is released, or a recorded decision to accept), F-3 (Java's
   "failed to digest" check).
3. Markers and notes: M-1, M-2, M-3.
4. Tests: T-2 (bounded wait as Java), T-1 (the two owed tests; if not now, record them where
   root tracks owed tests).
5. A new task of this role re-checks whatever hunks change; this verdict covers 69ca5fa1 only.

## Verdict

**PASS**, bound to `dm1.diff` sha256
`69ca5fa159736d3ee06dd9b1a4d121708ab8605868cec8788eb04012fada92bb`. No blocking finding. The
three unsafe sites are sound on every path in the staged file; the orderings are sufficient; the
port follows DigestMap.java. The file is expected not to compile until N-1's hunk is applied.
