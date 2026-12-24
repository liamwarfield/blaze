//! Port of `DigestMap.java`.

#[cfg(test)]
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, AtomicU8, AtomicUsize, Ordering};

use blaze_util::check_argument;
use blaze_util::fingerprint::{DigestHashFunction, Fingerprint};
use crossbeam_epoch::{self as epoch, Atomic, Guard, Owned};
use parking_lot::RwLock;

// PORT: the key array holds key identities (addresses) in place of the key objects, so Java's
// `null` is 0 and the marker object INSERTION_IN_PROGRESS is 1; no live allocation has either
// address.
/// A free slot: Java's `null` in the key array.
const EMPTY: usize = 0;

/// The marker a slot holds between its claim and its key store. Key identities are addresses of
/// live allocations, never 0 or 1.
// Java: com/google/devtools/build/lib/collect/nestedset/DigestMap.java:37 DigestMap.INSERTION_IN_PROGRESS
const INSERTION_IN_PROGRESS: usize = 1;

/// Java's key array holds a strong reference to each key, so a key's identity (its address) is
/// never reused while it is a key. A slot keeps a clone of the caller's handle on the keyed
/// allocation for that; a resize clones it into the new table.
///
/// Call `clone_box` on a `&dyn KeepAlive`, written as `KeepAlive::clone_box(&**handle)` for a
/// boxed handle: on a reference to a box, method lookup would pick the blanket impl for the
/// reference itself.
// PORT: the key array's strong reference to each key is this handle, one per slot of each table
// the key lives in (the key array itself holds only the identity).
trait KeepAlive: Send + Sync {
    fn clone_box(&self) -> Box<dyn KeepAlive>;
}

impl<K: Clone + Send + Sync + 'static> KeepAlive for K {
    fn clone_box(&self) -> Box<dyn KeepAlive> {
        Box::new(self.clone())
    }
}

// Java: com/google/devtools/build/lib/collect/nestedset/DigestMap.java:41 DigestMap.Table
struct Table {
    table_size: i32,
    next_resize: i32,
    keys: Box<[AtomicUsize]>,
    keep_alive: Box<[OnceLock<Box<dyn KeepAlive>>]>,
    bytes: Box<[AtomicU8]>,
}

impl Table {
    // Java: com/google/devtools/build/lib/collect/nestedset/DigestMap.java:47 DigestMap.Table.<init>
    fn new(table_size: i32, digest_length: usize) -> Table {
        let slots = table_size as usize;
        Table {
            table_size,
            next_resize: get_next_resize(table_size),
            keys: (0..slots).map(|_| AtomicUsize::new(EMPTY)).collect(),
            keep_alive: (0..slots).map(|_| OnceLock::new()).collect(),
            bytes: (0..slots * digest_length)
                .map(|_| AtomicU8::new(0))
                .collect(),
        }
    }
}

/// Map of key -> [digest bytes].
///
/// One array of keys and one block of bytes; a digest is read and stored by indexing into the
/// bytes.
///
/// Keys use reference equality (here: the address of the keyed allocation, which the map keeps
/// alive).
///
/// Reading takes no lock. Inserting takes the read lock; a resize takes the write lock, which
/// waits for every inserter before the table is replaced.
// Java: com/google/devtools/build/lib/collect/nestedset/DigestMap.java:36 DigestMap
pub(crate) struct DigestMap {
    /// `digestLength.getDigestMaximumLength()`, and also `getDigestLength(bytes, offset)`: every
    /// digest function of blaze_util's `DigestHashFunction` is fixed-length and keeps
    /// `DigestLength`'s default, the maximum length (`vfs/DigestHashFunction.java:46-47`).
    digest_length: usize,
    read_write_lock: RwLock<()>,
    // PORT: Java's garbage collector keeps a replaced table alive while lock-free readers still
    // use it; here crossbeam-epoch's deferred destruction does (current_table,
    // resize_table_write_locked, and the flush after a resize in insert_and_read_digest_by_id).
    table: Atomic<Table>,
    allocated_slots: AtomicI32,
}

#[cfg(test)]
fn key_identity<K: ?Sized>(key: &Arc<K>) -> usize {
    Arc::as_ptr(key) as *const () as usize
}

impl DigestMap {
    // Java: com/google/devtools/build/lib/collect/nestedset/DigestMap.java:58 DigestMap.<init>
    pub(crate) fn new(digest_hash_function: DigestHashFunction, initial_size: i32) -> Self {
        check_argument!(
            initial_size > 0 && (initial_size & (initial_size - 1)) == 0,
            "initialSize must be a power of 2 greater than 0"
        );
        let digest_length = Fingerprint::with_digest_function(digest_hash_function)
            .digest_and_reset()
            .len();
        DigestMap {
            digest_length,
            read_write_lock: RwLock::new(()),
            table: Atomic::new(Table::new(initial_size, digest_length)),
            allocated_slots: AtomicI32::new(0),
        }
    }

    /// The table `this.table` names now.
    fn current_table<'g>(&'g self, guard: &'g Guard) -> &'g Table {
        let table = self.table.load(Ordering::SeqCst, guard);
        // SAFETY: `self.table` is never null: `new` sets it and a resize only swaps in another
        // owned table. A table that a resize swaps out is freed through `defer_destroy`, which
        // waits until every guard pinned before the swap is dropped, so it outlives `guard`. The
        // table that is current when the map is dropped is freed by `Drop`, which needs
        // `&mut self`; the returned reference borrows `self`, so it cannot outlive the map
        // either.
        unsafe { table.deref() }
    }

    /// The digest in slot `index` of `table`: Java's readDigest lines 72-74 and
    /// insertAndReadDigest lines 130-132.
    fn slot_digest(&self, table: &Table, index: i32) -> Vec<u8> {
        let offset = index as usize * self.digest_length;
        table.bytes[offset..offset + self.digest_length]
            .iter()
            .map(|byte| byte.load(Ordering::Relaxed))
            .collect()
    }

    /// Finds the digest for the corresponding key and adds it to the passed fingerprint.
    // Java: com/google/devtools/build/lib/collect/nestedset/DigestMap.java:68 DigestMap.readDigest
    pub(crate) fn read_digest_by_id(&self, id: usize, fingerprint: &mut Fingerprint) -> bool {
        let guard = epoch::pin();
        let table = self.current_table(&guard); // Read once for the duration of the method
        let index = find_key(table, id);
        if index >= 0 {
            fingerprint.add_bytes(&self.slot_digest(table, index));
            return true;
        }
        false
    }

    /// Inserts a digest for the corresponding key, then reads it into `read_to`.
    ///
    /// `keep_alive` is a handle on the allocation whose address is `id`; the map keeps a clone
    /// of it while `id` is a key. `digest` is reset only if the key was not present.
    // Java: com/google/devtools/build/lib/collect/nestedset/DigestMap.java:104 DigestMap.insertAndReadDigest
    pub(crate) fn insert_and_read_digest_by_id<K: Clone + Send + Sync + 'static>(
        &self,
        id: usize,
        keep_alive: K,
        digest: &mut Fingerprint,
        read_to: &mut Fingerprint,
    ) {
        assert!(
            id > INSERTION_IN_PROGRESS,
            "a key identity is the address of a live allocation"
        );
        let guard = epoch::pin();
        // Resize first, under the write lock, on the assumption that an item is inserted, so
        // that racing inserters cannot all decide no resize is needed.
        let table = self.current_table(&guard);
        if self.allocated_slots.fetch_add(1, Ordering::SeqCst) + 1 >= table.next_resize {
            let resized = {
                let _resize_lock = self.read_write_lock.write();
                // Only one thread resizes.
                let resize = std::ptr::eq(table, self.current_table(&guard));
                if resize {
                    self.resize_table_write_locked(&guard);
                }
                resize
            };
            if resized {
                // PORT: hand the replaced table to the shared collector now, outside the lock, so
                // that any thread's later collection can free it (with its keep-alive handles)
                // once its readers are done, as Java's collector frees it, and not only when this
                // thread has deferred enough other garbage or ends.
                guard.flush();
            }
        }
        let (table, index) = {
            let _stamp = self.read_write_lock.read();
            let table = self.current_table(&guard); // The table again, under the read lock
            (table, self.insert_key(table, id, &keep_alive, digest))
        };
        // Outside the read lock: a slot does not change once its key is set.
        read_to.add_bytes(&self.slot_digest(table, index));
    }

    /// Inserts a key into `table` and returns its index.
    // Java: com/google/devtools/build/lib/collect/nestedset/DigestMap.java:137 DigestMap.insertKey
    fn insert_key<K: Clone + Send + Sync + 'static>(
        &self,
        table: &Table,
        key: usize,
        keep_alive: &K,
        digest: &mut Fingerprint,
    ) -> i32 {
        let hash = hash(key);
        let mut index = hash & (table.table_size - 1);
        loop {
            let slot = &table.keys[index as usize];
            let current_key = slot.load(Ordering::SeqCst);
            if current_key == EMPTY {
                if slot
                    .compare_exchange(
                        EMPTY,
                        INSERTION_IN_PROGRESS,
                        Ordering::SeqCst,
                        Ordering::SeqCst,
                    )
                    .is_err()
                {
                    // Lost the race for this free slot: try it again, it may be the same key.
                    continue;
                }
                // digest.digestAndReset(table.bytes, index * len, len), len the slot length
                // (DigestMap.java:148-151).
                // PORT: the table's bytes are atomic cells that readers load without the lock, so
                // the digest is written into a buffer of the slot's length (offset 0) and stored
                // from there. The checks and the reset are Fingerprint's; the slot gets the same
                // bytes, its tail past a shorter digest being zero as in a fresh Java slot.
                let mut slot_bytes = vec![0u8; self.digest_length];
                digest.digest_and_reset_into(&mut slot_bytes, 0, self.digest_length as i32);
                let offset = index as usize * self.digest_length;
                for (byte, value) in table.bytes[offset..offset + self.digest_length]
                    .iter()
                    .zip(slot_bytes)
                {
                    byte.store(value, Ordering::Relaxed);
                }
                if table.keep_alive[index as usize]
                    .set(Box::new(keep_alive.clone()))
                    .is_err()
                {
                    panic!("DigestMap: slot {index} claimed twice");
                }
                slot.store(key, Ordering::SeqCst);
                return index;
            } else if current_key == key {
                // The key is present: give back the slot allocation.
                self.allocated_slots.fetch_sub(1, Ordering::SeqCst);
                return index;
            } else if current_key == INSERTION_IN_PROGRESS {
                // Another thread is inserting into this slot and it may be this key: wait.
                std::thread::yield_now();
                continue;
            }
            index = probe(index, table.table_size);
        }
    }

    // Java: com/google/devtools/build/lib/collect/nestedset/DigestMap.java:170 DigestMap.resizeTableWriteLocked
    fn resize_table_write_locked(&self, guard: &Guard) {
        let digest_size = self.digest_length;
        let old_table = self.current_table(guard);
        let new_table = Table::new(old_table.table_size * 2, digest_size);
        for i in 0..old_table.table_size as usize {
            let key = old_table.keys[i].load(Ordering::SeqCst);
            if key != EMPTY {
                let new_index =
                    first_free_index(&new_table.keys, new_table.table_size, key) as usize;
                new_table.keys[new_index].store(key, Ordering::SeqCst);
                let keep_alive = KeepAlive::clone_box(
                    &**old_table.keep_alive[i]
                        .get()
                        .unwrap_or_else(|| panic!("DigestMap: slot {i} has no key")),
                );
                if new_table.keep_alive[new_index].set(keep_alive).is_err() {
                    panic!("DigestMap: slot {new_index} filled twice");
                }
                for j in 0..digest_size {
                    new_table.bytes[new_index * digest_size + j].store(
                        old_table.bytes[i * digest_size + j].load(Ordering::Relaxed),
                        Ordering::Relaxed,
                    );
                }
            }
        }
        let old_table = self
            .table
            .swap(Owned::new(new_table), Ordering::SeqCst, guard);
        // SAFETY: after the swap `self.table` no longer points at the old table, so no thread
        // that pins from now on can reach it. Only the resizer swaps, and it holds the write
        // lock, so the old table is handed over for destruction exactly once. Threads pinned
        // before the swap may still read it; the epoch collector frees it only after all of
        // them have unpinned.
        unsafe { guard.defer_destroy(old_table) };
    }

    #[cfg(test)]
    fn table_size(&self) -> i32 {
        self.current_table(&epoch::pin()).table_size
    }

    #[cfg(test)]
    fn allocated_slots(&self) -> i32 {
        self.allocated_slots.load(Ordering::SeqCst)
    }

    /// findKey's index for `id` in the current table, or -1.
    #[cfg(test)]
    fn slot_of(&self, id: usize) -> i32 {
        find_key(self.current_table(&epoch::pin()), id)
    }

    /// Java's readDigest with an object key: finds the digest for the corresponding key and adds
    /// it to the passed fingerprint.
    #[cfg(test)]
    pub(crate) fn read_digest<K: ?Sized>(
        &self,
        key: &Arc<K>,
        fingerprint: &mut Fingerprint,
    ) -> bool {
        self.read_digest_by_id(key_identity(key), fingerprint)
    }

    /// Java's insertAndReadDigest with an object key: inserts a digest for the corresponding key,
    /// then immediately reads it into another fingerprint.
    ///
    /// This is equivalent to `digest_map.insert_digest(key, digest.digest_and_reset());
    /// digest_map.read_digest(key, read_to);` but it will be faster.
    ///
    /// `digest` is the fingerprint to insert. This will reset the fingerprint instance (only if
    /// the key was not already present, as in Java). `read_to` is a fingerprint to read the
    /// just-added fingerprint into.
    #[cfg(test)]
    pub(crate) fn insert_and_read_digest<K: ?Sized + Send + Sync + 'static>(
        &self,
        key: &Arc<K>,
        digest: &mut Fingerprint,
        read_to: &mut Fingerprint,
    ) {
        self.insert_and_read_digest_by_id(key_identity(key), Arc::clone(key), digest, read_to)
    }
}

impl Drop for DigestMap {
    fn drop(&mut self) {
        // SAFETY: `&mut self`: no other thread can hold a reference to this map, so none reads
        // the current table. It is freed here, once; tables swapped out earlier were handed to
        // the epoch collector and are not this pointer.
        unsafe {
            drop(
                self.table
                    .load(Ordering::Relaxed, epoch::unprotected())
                    .into_owned(),
            );
        }
    }
}

// Java: com/google/devtools/build/lib/collect/nestedset/DigestMap.java:80 DigestMap.findKey
fn find_key(table: &Table, key: usize) -> i32 {
    let hash = hash(key);
    let mut index = hash & (table.table_size - 1);
    loop {
        let current_key = table.keys[index as usize].load(Ordering::SeqCst);
        if current_key == key {
            return index;
        } else if current_key == EMPTY {
            return -1;
        }
        index = probe(index, table.table_size);
    }
}

// Java: com/google/devtools/build/lib/collect/nestedset/DigestMap.java:186 DigestMap.firstFreeIndex
fn first_free_index(keys: &[AtomicUsize], table_size: i32, key: usize) -> i32 {
    let hash = hash(key);
    let mut index = hash & (table_size - 1);
    loop {
        let current_key = keys[index as usize].load(Ordering::SeqCst);
        if current_key == EMPTY {
            return index;
        }
        index = probe(index, table_size);
    }
}

// Java: com/google/devtools/build/lib/collect/nestedset/DigestMap.java:198 DigestMap.hash
fn hash(key: usize) -> i32 {
    // PORT: System.identityHashCode is the JVM's own per-object number and has no Rust form; the
    // low 32 bits of the key's identity (the address of the keyed allocation) stand in for it.
    smear(key as u32 as i32)
}

// Java: com/google/devtools/build/lib/collect/nestedset/DigestMap.java:202 DigestMap.probe
fn probe(index: i32, table_size: i32) -> i32 {
    (index + 1) & (table_size - 1)
}

// Java: com/google/devtools/build/lib/collect/nestedset/DigestMap.java:206 DigestMap.getNextResize
fn get_next_resize(new_table_size: i32) -> i32 {
    // 75% load
    new_table_size.wrapping_mul(3) / 4
}

/// An intermediate step of the MurmurHash3 hash function (public domain, Austin Appleby).
// Java: com/google/devtools/build/lib/collect/nestedset/DigestMap.java:219 DigestMap.smear
fn smear(hash_code: i32) -> i32 {
    0x1b873593_i32.wrapping_mul(
        hash_code
            .wrapping_mul(0xcc9e2d51_u32 as i32)
            .rotate_left(15),
    )
}

#[cfg(test)]
mod digest_map_test {
    //! Port of `DigestMapTest.java`.
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    /// A spawned worker and the receiver whose sender the worker holds: the channel closes when
    /// the worker ends, normally or by a panic.
    type Worker = (JoinHandle<()>, mpsc::Receiver<()>);

    /// Joins a worker that ended within `wait`, re-raising its panic, and reports whether it
    /// ended.
    fn join_if_ended((handle, ended): Worker, wait: Duration) -> bool {
        match ended.recv_timeout(wait) {
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Err(panic) = handle.join() {
                    std::panic::resume_unwind(panic);
                }
                true
            }
            _ => false,
        }
    }

    /// Waits for every worker until `deadline`; a worker's panic fails the test, and so does a
    /// worker that has not ended by then (a hang becomes a failure).
    fn join_all_by(workers: Vec<Worker>, deadline: Instant) {
        for worker in workers {
            let wait = deadline.saturating_duration_since(Instant::now());
            assert!(
                join_if_ended(worker, wait),
                "a worker did not end by the deadline"
            );
        }
    }

    /// Spawns `work` on a plain thread, as a [`Worker`].
    fn spawn_worker(work: impl FnOnce() + Send + 'static) -> Worker {
        let (end_tx, end_rx) = mpsc::channel::<()>();
        let handle = std::thread::spawn(move || {
            let _end = end_tx;
            work();
        });
        (handle, end_rx)
    }

    fn fingerprint(f: DigestHashFunction) -> Fingerprint {
        Fingerprint::with_digest_function(f)
    }

    fn simple_test(f: DigestHashFunction) {
        let count = 128; // Must be smaller than byte for this test or we'll overflow
        let keys: Vec<Arc<i32>> = (0..count).map(Arc::new).collect();

        let digest_map = DigestMap::new(f, 4);
        for (i, key) in keys.iter().enumerate() {
            let mut digest = fingerprint(f);
            digest.add_int(i as i32);
            let mut fp = fingerprint(f);
            digest_map.insert_and_read_digest(key, &mut digest, &mut fp);
            let mut reference = fingerprint(f);
            reference.add_bytes(&fingerprint(f).add_int(i as i32).digest_and_reset());
            assert_eq!(fp.hex_digest_and_reset(), reference.hex_digest_and_reset());
        }
        for (i, key) in keys.iter().enumerate() {
            let mut fp = fingerprint(f);
            assert!(digest_map.read_digest(key, &mut fp));
            let mut reference = fingerprint(f);
            reference.add_bytes(&fingerprint(f).add_int(i as i32).digest_and_reset());
            assert_eq!(fp.hex_digest_and_reset(), reference.hex_digest_and_reset());
        }
    }

    fn concurrency_test(f: DigestHashFunction) {
        let count = 128usize; // Must be smaller than byte for this test or we'll overflow
        let keys: Arc<Vec<Arc<i32>>> = Arc::new((0..count as i32).map(Arc::new).collect());
        let digest_map = Arc::new(DigestMap::new(f, 4));
        let done = Arc::new(AtomicBool::new(false));
        let failure: Arc<parking_lot::Mutex<Option<String>>> =
            Arc::new(parking_lot::Mutex::new(None));
        let thread_count = 16;
        let mut workers = Vec::new();
        for _ in 0..thread_count {
            let (keys, digest_map, done, failure) = (
                Arc::clone(&keys),
                Arc::clone(&digest_map),
                Arc::clone(&done),
                Arc::clone(&failure),
            );
            workers.push(spawn_worker(move || {
                let random = blaze_util::java_random::Random::new_unseeded();
                while !done.load(Ordering::SeqCst) {
                    let index = random.next_int_bound(count as i32) as usize;
                    let key = &keys[index];
                    let mut fp = fingerprint(f);
                    if !digest_map.read_digest(key, &mut fp) {
                        let mut digest = fingerprint(f);
                        digest.add_int(index as i32);
                        digest_map.insert_and_read_digest(key, &mut digest, &mut fp);
                    }
                    let mut reference = fingerprint(f);
                    reference.add_bytes(&fingerprint(f).add_int(index as i32).digest_and_reset());
                    let hex_digest = fp.hex_digest_and_reset();
                    let reference_digest = reference.hex_digest_and_reset();
                    if hex_digest != reference_digest {
                        *failure.lock() = Some(format!(
                            "Digests are not equal: {hex_digest} != {reference_digest}, index {index}"
                        ));
                        done.store(true, Ordering::SeqCst);
                    }
                }
            }));
        }
        std::thread::sleep(Duration::from_millis(1000));
        done.store(true, Ordering::SeqCst);
        // Thread.join(1000) for each thread (DigestMapTest.java:117-119): a thread still running
        // after its wait is left behind, as in Java; one that ended is joined, and its panic
        // fails the test.
        for worker in workers {
            join_if_ended(worker, Duration::from_millis(1000));
        }
        if let Some(e) = failure.lock().take() {
            panic!("IllegalStateException: {e}");
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/collect/nestedset/DigestMapTest.java:49 DigestMapTest.simpleTest
    #[test]
    fn simple_test_sha256() {
        simple_test(DigestHashFunction::Sha256);
    }

    // Java: src/test/java/com/google/devtools/build/lib/collect/nestedset/DigestMapTest.java:49 DigestMapTest.simpleTest
    #[test]
    fn simple_test_sha1() {
        simple_test(DigestHashFunction::Sha1);
    }

    // Java: src/test/java/com/google/devtools/build/lib/collect/nestedset/DigestMapTest.java:73 DigestMapTest.concurrencyTest
    #[test]
    fn concurrency_test_sha256() {
        concurrency_test(DigestHashFunction::Sha256);
    }

    // Java: src/test/java/com/google/devtools/build/lib/collect/nestedset/DigestMapTest.java:73 DigestMapTest.concurrencyTest
    #[test]
    fn concurrency_test_sha1() {
        concurrency_test(DigestHashFunction::Sha1);
    }

    // The tests below drive the table through chosen identities (with a `()` keep-alive), so the
    // slots are known. Home slots come from smear (DigestMap.java:219-221) in int arithmetic:
    // smear(16) & 3 = 3, & 7 = 3; smear(64) & 3 = 3, & 7 = 7; smear(104) & 3 = 3, & 7 = 3;
    // smear(112) & 3 = 3.

    const F: DigestHashFunction = DigestHashFunction::Sha256;

    /// The digest of `add_int(i)`.
    fn digest_of(i: i32) -> Fingerprint {
        let mut digest = fingerprint(F);
        digest.add_int(i);
        digest
    }

    /// What `read_to` holds after the digest of `add_int(i)` is read into it.
    fn read_back_of(i: i32) -> String {
        let mut reference = fingerprint(F);
        reference.add_bytes(&digest_of(i).digest_and_reset());
        reference.hex_digest_and_reset()
    }

    fn insert(map: &DigestMap, id: usize, i: i32) -> String {
        let mut read_to = fingerprint(F);
        map.insert_and_read_digest_by_id(id, (), &mut digest_of(i), &mut read_to);
        read_to.hex_digest_and_reset()
    }

    fn read(map: &DigestMap, id: usize) -> Option<String> {
        let mut fp = fingerprint(F);
        map.read_digest_by_id(id, &mut fp)
            .then(|| fp.hex_digest_and_reset())
    }

    #[test]
    fn blaze_only_smear_is_the_java_int_expression() {
        assert_eq!(smear(0), 0);
        assert_eq!(smear(1), -1017931171);
        assert_eq!(smear(-1), -1141985264);
        assert_eq!(smear(16), 256826211);
    }

    #[test]
    fn blaze_only_probe_wraps_to_slot_zero() {
        assert_eq!([hash(16) & 3, hash(104) & 3, hash(112) & 3], [3, 3, 3]);
        let map = DigestMap::new(F, 4);
        assert_eq!(insert(&map, 16, 1), read_back_of(1));
        assert_eq!(insert(&map, 104, 2), read_back_of(2));
        assert_eq!(map.table_size(), 4);
        assert_eq!(map.slot_of(16), 3);
        // DigestMap.java:203: (3 + 1) & 3 is 0.
        assert_eq!(map.slot_of(104), 0);
        assert_eq!(read(&map, 16), Some(read_back_of(1)));
        assert_eq!(read(&map, 104), Some(read_back_of(2)));
        // Never inserted, home slot 3: findKey probes 3, 0, then the free slot 1 (:83-91).
        assert_eq!(map.slot_of(112), -1);
        assert_eq!(read(&map, 112), None);
    }

    #[test]
    fn blaze_only_resize_at_three_quarters_load_rehashes_in_index_order() {
        assert_eq!([hash(16) & 7, hash(64) & 7, hash(104) & 7], [3, 7, 3]);
        let map = DigestMap::new(F, 4);
        insert(&map, 16, 1);
        insert(&map, 64, 2);
        assert_eq!((map.slot_of(16), map.slot_of(64)), (3, 0));
        assert_eq!(map.table_size(), 4);
        // The third allocation reaches nextResize = 4 * 3 / 4 = 3 (:110, :208): the table
        // doubles before the insert. Old slot 0 (64) goes first, to its home 7; old slot 3 (16)
        // to its home 3 (:174-178). Then 104 finds 3 taken and takes 4.
        insert(&map, 104, 3);
        assert_eq!(map.table_size(), 8);
        assert_eq!(
            [map.slot_of(16), map.slot_of(64), map.slot_of(104)],
            [3, 7, 4]
        );
        assert_eq!(read(&map, 16), Some(read_back_of(1)));
        assert_eq!(read(&map, 64), Some(read_back_of(2)));
        assert_eq!(read(&map, 104), Some(read_back_of(3)));
        assert_eq!(map.allocated_slots(), 3);
    }

    #[test]
    fn blaze_only_a_present_key_gives_its_slot_back_and_keeps_the_first_digest() {
        let map = DigestMap::new(F, 4);
        assert_eq!(insert(&map, 16, 1), read_back_of(1));
        for i in 2..=5 {
            let mut digest = digest_of(i);
            let mut read_to = fingerprint(F);
            map.insert_and_read_digest_by_id(16, (), &mut digest, &mut read_to);
            // The first digest stays (:154-157) ...
            assert_eq!(read_to.hex_digest_and_reset(), read_back_of(1));
            // ... and `digest` was not reset: digestAndReset runs only for a new key (:148).
            assert_eq!(
                digest.hex_digest_and_reset(),
                digest_of(i).hex_digest_and_reset()
            );
        }
        assert_eq!(map.allocated_slots(), 1);
        assert_eq!(map.table_size(), 4);
        assert_eq!(map.slot_of(16), 3);
    }

    /// A SHA-256 digest (32 bytes) into a map made for SHA-1 (20-byte slots): Java's insertKey
    /// passes the slot length to Fingerprint.digestAndReset (DigestMap.java:148-151), which fails
    /// with "failed to digest" (util/Fingerprint.java:112-120).
    #[test]
    #[should_panic(expected = "IllegalStateException: failed to digest")]
    fn blaze_only_a_digest_longer_than_the_slot_fails_to_digest() {
        let map = DigestMap::new(DigestHashFunction::Sha1, 4);
        let mut read_to = fingerprint(DigestHashFunction::Sha1);
        map.insert_and_read_digest_by_id(16, (), &mut digest_of(1), &mut read_to);
    }

    /// The same failure, then the fingerprint that was passed in: Fingerprint.digestAndReset
    /// checks the length before it digests (util/Fingerprint.java:112-120), so the failure leaves
    /// the fingerprint's input in place, as the pinned Bazel's Fingerprint was recorded doing (its
    /// state after a too-long call still digests to the input's digest).
    #[test]
    fn blaze_only_a_digest_longer_than_the_slot_keeps_the_fingerprint_state() {
        let map = DigestMap::new(DigestHashFunction::Sha1, 4);
        let mut digest = digest_of(1);
        let mut read_to = fingerprint(DigestHashFunction::Sha1);
        let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            map.insert_and_read_digest_by_id(16, (), &mut digest, &mut read_to)
        }))
        .expect_err("a 32-byte digest does not fit a 20-byte slot");
        // A panic with a plain literal carries a &'static str, one with arguments a String.
        let message = failure
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| failure.downcast_ref::<String>().map(String::as_str));
        assert_eq!(message, Some("IllegalStateException: failed to digest"));
        assert_eq!(
            digest.hex_digest_and_reset(),
            digest_of(1).hex_digest_and_reset()
        );
    }

    /// A SHA-1 digest (20 bytes) into a map made for SHA-256 (32-byte slots): digestAndReset
    /// writes the digest's 20 bytes at the slot (DigestMap.java:148-151), the rest of the slot
    /// keeps the zero of a new table (:51), and readers take the whole slot (:73, :131). The
    /// passed fingerprint is reset.
    #[test]
    fn blaze_only_a_digest_shorter_than_the_slot_reads_back_with_a_zero_tail() {
        let map = DigestMap::new(F, 4);
        let mut digest = fingerprint(DigestHashFunction::Sha1);
        digest.add_int(1);
        let mut read_to = fingerprint(F);
        map.insert_and_read_digest_by_id(16, (), &mut digest, &mut read_to);
        let mut slot = fingerprint(DigestHashFunction::Sha1)
            .add_int(1)
            .digest_and_reset();
        assert_eq!(slot.len(), 20);
        slot.resize(32, 0);
        let mut reference = fingerprint(F);
        reference.add_bytes(&slot);
        let reference = reference.hex_digest_and_reset();
        assert_eq!(read_to.hex_digest_and_reset(), reference);
        assert_eq!(read(&map, 16), Some(reference));
        assert_eq!(
            digest.hex_digest_and_reset(),
            fingerprint(DigestHashFunction::Sha1).hex_digest_and_reset()
        );
    }

    /// Readers and inserters race across every resize of fresh maps, and each thread frees
    /// replaced tables as it goes (a flush on each key), so a reader that kept a table past its
    /// destruction, or saw a key before its digest, can get a wrong digest or crash. Initial size
    /// 1024 with 4096 keys: three resizes per round (at 768, 1536 and 3072 allocations). In the
    /// even rounds all threads walk the keys from the same start, so they meet on every key while
    /// it is inserted and while the table is replaced; in the odd rounds each starts at its own
    /// offset.
    #[test]
    fn blaze_only_concurrent_readers_and_inserters_agree_across_every_resize() {
        let thread_count = 8;
        let key_count = 4096;
        let rounds = 16;
        let read_backs: Arc<Vec<String>> =
            Arc::new((0..key_count as i32).map(read_back_of).collect());
        for round in 0..rounds {
            let keys: Arc<Vec<Arc<i32>>> = Arc::new((0..key_count as i32).map(Arc::new).collect());
            let map = Arc::new(DigestMap::new(F, 1024));
            let failures = Arc::new(AtomicUsize::new(0));
            let mut workers = Vec::new();
            for t in 0..thread_count {
                let (keys, map, failures, read_backs) = (
                    Arc::clone(&keys),
                    Arc::clone(&map),
                    Arc::clone(&failures),
                    Arc::clone(&read_backs),
                );
                let start = if round % 2 == 0 {
                    0
                } else {
                    t * key_count / thread_count
                };
                workers.push(spawn_worker(move || {
                    for step in 0..key_count {
                        let index = (start + step) % key_count;
                        let mut fp = fingerprint(F);
                        if !map.read_digest(&keys[index], &mut fp) {
                            map.insert_and_read_digest(
                                &keys[index],
                                &mut digest_of(index as i32),
                                &mut fp,
                            );
                        }
                        if fp.hex_digest_and_reset() != read_backs[index] {
                            failures.fetch_add(1, Ordering::SeqCst);
                        }
                        epoch::pin().flush();
                    }
                }));
            }
            join_all_by(workers, Instant::now() + Duration::from_secs(60));
            assert_eq!(failures.load(Ordering::SeqCst), 0);
            assert_eq!(map.table_size(), 8192);
            assert_eq!(map.allocated_slots(), key_count as i32);
        }
    }

    /// A keep-alive handle that counts the handles alive.
    struct Counted {
        live: Arc<AtomicIsize>,
        made: Arc<AtomicUsize>,
        dropped: Arc<AtomicUsize>,
        dropped_below_zero: Arc<AtomicBool>,
    }

    impl Counted {
        fn new(
            live: &Arc<AtomicIsize>,
            made: &Arc<AtomicUsize>,
            dropped: &Arc<AtomicUsize>,
            dropped_below_zero: &Arc<AtomicBool>,
        ) -> Counted {
            live.fetch_add(1, Ordering::SeqCst);
            made.fetch_add(1, Ordering::SeqCst);
            Counted {
                live: Arc::clone(live),
                made: Arc::clone(made),
                dropped: Arc::clone(dropped),
                dropped_below_zero: Arc::clone(dropped_below_zero),
            }
        }
    }

    impl Clone for Counted {
        fn clone(&self) -> Counted {
            Counted::new(
                &self.live,
                &self.made,
                &self.dropped,
                &self.dropped_below_zero,
            )
        }
    }

    impl Drop for Counted {
        fn drop(&mut self) {
            self.dropped.fetch_add(1, Ordering::SeqCst);
            if self.live.fetch_sub(1, Ordering::SeqCst) <= 0 {
                self.dropped_below_zero.store(true, Ordering::SeqCst);
            }
        }
    }

    /// Flushes this thread's epoch garbage and lets the collector run until `live` reaches
    /// `want` or 30 s have passed. Bounded by time, not by a count of flushes, because other
    /// tests in this binary may hold pins for a while.
    fn collect_until(live: &AtomicIsize, want: isize) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while live.load(Ordering::SeqCst) != want && Instant::now() < deadline {
            epoch::pin().flush();
            std::thread::yield_now();
        }
    }

    /// While the map lives it holds exactly one handle per key (the current table's; every table
    /// a resize replaced is freed with its handles), and once the map is dropped every handle it
    /// made is dropped exactly once: none is lost to a table that is never freed, none is
    /// missing from the new table, and none is dropped twice.
    #[test]
    fn blaze_only_replaced_tables_drop_each_keep_alive_once() {
        let live = Arc::new(AtomicIsize::new(0));
        let made = Arc::new(AtomicUsize::new(0));
        let dropped = Arc::new(AtomicUsize::new(0));
        let dropped_below_zero = Arc::new(AtomicBool::new(false));
        let thread_count = 4;
        let key_count = 512;
        // The identities: allocations the test keeps alive until the end.
        let keys: Vec<Box<u64>> = (0..key_count as u64).map(Box::new).collect();
        let ids: Arc<Vec<usize>> = Arc::new(
            keys.iter()
                .map(|key| &**key as *const u64 as usize)
                .collect(),
        );
        let map = Arc::new(DigestMap::new(F, 4));
        let mut workers = Vec::new();
        for t in 0..thread_count {
            let (ids, map, live, made, dropped, dropped_below_zero) = (
                Arc::clone(&ids),
                Arc::clone(&map),
                Arc::clone(&live),
                Arc::clone(&made),
                Arc::clone(&dropped),
                Arc::clone(&dropped_below_zero),
            );
            workers.push(spawn_worker(move || {
                // Every thread inserts every key, from its own start: the first insert of a key
                // stores a clone, the others give their slot back.
                for step in 0..key_count {
                    let index = (t * key_count / thread_count + step) % key_count;
                    let mut read_to = fingerprint(F);
                    map.insert_and_read_digest_by_id(
                        ids[index],
                        Counted::new(&live, &made, &dropped, &dropped_below_zero),
                        &mut digest_of(index as i32),
                        &mut read_to,
                    );
                }
            }));
        }
        join_all_by(workers, Instant::now() + Duration::from_secs(60));
        let map = Arc::try_unwrap(map).unwrap_or_else(|_| panic!("a worker still holds the map"));
        // 4 → 8 → … → 1024: eight replaced tables.
        assert_eq!(map.table_size(), 1024);
        collect_until(&live, key_count as isize);
        assert_eq!(live.load(Ordering::SeqCst), key_count as isize);
        drop(map);
        collect_until(&live, 0);
        assert_eq!(live.load(Ordering::SeqCst), 0);
        assert_eq!(dropped.load(Ordering::SeqCst), made.load(Ordering::SeqCst));
        assert!(!dropped_below_zero.load(Ordering::SeqCst));
        drop(keys);
    }
}
