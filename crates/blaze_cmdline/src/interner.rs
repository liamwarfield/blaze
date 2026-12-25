//! A weak-value interner, the Rust counterpart of Bazel's `BlazeInterners.newWeakInterner()` /
//! `SkyKeyInterner`: equal values created while an earlier one is alive share one object.

use blaze_util::compact::CompactArc;
use hashbrown::HashTable;
use parking_lot::Mutex;
use std::hash::Hash;

const SHARDS: usize = 64;
const SWEEP_EVERY: usize = 4096;

/// A value that keeps its hash.
pub(crate) trait Interned: Eq {
    /// Consistent with `Eq`.
    fn interned_hash(&self) -> u32;
}

struct Shard<T> {
    /// PORT: the table is a holder of each object, in four bytes; an object that it alone holds
    /// is as good as collected and is removed at the next sweep, or found again before.
    objects: HashTable<CompactArc<T>>,
    inserts_since_sweep: usize,
}

pub(crate) struct WeakInterner<T> {
    shards: [Mutex<Shard<T>>; SHARDS],
}

/// A stable fast hash used for cached hash codes and interner buckets.
///
/// PORT: no Java counterpart (performance, c44eaf05).
#[inline]
pub(crate) fn stable_hash<T: Hash + ?Sized>(value: &T) -> u32 {
    let hash = blaze_util::fast_hash_one(value);
    (hash ^ (hash >> 32)) as u32
}

/// The hash as the table wants it: it reads the top bits and the lowest.
#[inline]
fn spread(hash: u32) -> u64 {
    u64::from(hash)
        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
        .rotate_left(32)
}

impl<T: Interned> WeakInterner<T> {
    pub(crate) fn new() -> Self {
        WeakInterner {
            shards: std::array::from_fn(|_| {
                Mutex::new(Shard {
                    objects: HashTable::new(),
                    inserts_since_sweep: 0,
                })
            }),
        }
    }

    /// Returns the live instance equal to `value`, or interns `value`.
    pub(crate) fn intern(&self, value: T) -> CompactArc<T> {
        let hash = value.interned_hash();
        let table_hash = spread(hash);
        let mut shard = self.shards[(hash as usize) & (SHARDS - 1)].lock();
        if let Some(found) = shard.objects.find(table_hash, |o| **o == value) {
            return found.clone();
        }
        let object = CompactArc::new(value);
        shard
            .objects
            .insert_unique(table_hash, object.clone(), |o| spread(o.interned_hash()));
        shard.inserts_since_sweep += 1;
        if shard.inserts_since_sweep >= SWEEP_EVERY.max(shard.objects.len() / 4) {
            shard.inserts_since_sweep = 0;
            // Under the lock nobody gets an object from the table: one that has no other holder
            // now will never have one.
            shard.objects.retain(|o| CompactArc::strong_count(o) > 1);
        }
        object
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Interned for String {
        fn interned_hash(&self) -> u32 {
            stable_hash(self)
        }
    }

    // `WeakInterner` has no global pool, the case of the Java test's name.
    // Java: src/test/java/com/google/devtools/build/lib/concurrent/PooledInternerTest.java:43 PooledInternerTest.pooledInternerInterner_noGlobalPoolTestIntern
    #[test]
    fn pooled_interner_interner_no_global_pool_test_intern() {
        let interner = WeakInterner::<String>::new();
        let create_interned = |arg: &str| interner.intern(arg.to_string());
        let key_to_intern1 = create_interned("HelloWorld");

        // An equal value made while the first is alive comes back as that same instance.
        assert!(CompactArc::ptr_eq(
            &create_interned("HelloWorld"),
            &key_to_intern1
        ));
    }
}
