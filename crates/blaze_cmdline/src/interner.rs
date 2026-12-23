//! A weak-value interner, the Rust counterpart of Bazel's `BlazeInterners.newWeakInterner()` /
//! `SkyKeyInterner`: equal values created while an earlier one is alive share one `Arc`.

use blaze_util::FastHashMap;
use parking_lot::Mutex;
use std::hash::Hash;
use std::sync::{Arc, Weak};

const SHARDS: usize = 64;
const SWEEP_EVERY: usize = 4096;

/// PORT: no Java counterpart (performance, baab60e9).
enum Bucket<T> {
    One(Weak<T>),
    Many(Box<Vec<Weak<T>>>),
}

struct Shard<T> {
    buckets: FastHashMap<u64, Bucket<T>>,
    inserts_since_sweep: usize,
}

pub(crate) struct WeakInterner<T> {
    shards: [Mutex<Shard<T>>; SHARDS],
}

/// A stable fast 64-bit hash used for cached hash codes and interner buckets.
///
/// PORT: no Java counterpart (performance, c44eaf05).
#[inline]
pub(crate) fn stable_hash<T: Hash + ?Sized>(value: &T) -> u64 {
    blaze_util::fast_hash_one(value)
}

impl<T: Eq> WeakInterner<T> {
    pub(crate) fn new() -> Self {
        WeakInterner {
            shards: std::array::from_fn(|_| {
                Mutex::new(Shard {
                    buckets: FastHashMap::default(),
                    inserts_since_sweep: 0,
                })
            }),
        }
    }

    /// Returns the live instance equal to `value`, or interns `value`. `hash` must be a function
    /// of the value consistent with `Eq`.
    pub(crate) fn intern(&self, hash: u64, value: T) -> Arc<T> {
        let mut shard = self.shards[(hash as usize) & (SHARDS - 1)].lock();
        let mut inserted = false;
        let result = match shard.buckets.entry(hash) {
            std::collections::hash_map::Entry::Vacant(v) => {
                let a = Arc::new(value);
                v.insert(Bucket::One(Arc::downgrade(&a)));
                inserted = true;
                a
            }
            std::collections::hash_map::Entry::Occupied(mut o) => match o.get_mut() {
                Bucket::One(w) => match w.upgrade() {
                    Some(a) if *a == value => a,
                    Some(_) => {
                        let a = Arc::new(value);
                        let prev = std::mem::replace(w, Weak::new());
                        *o.get_mut() = Bucket::Many(Box::new(vec![prev, Arc::downgrade(&a)]));
                        inserted = true;
                        a
                    }
                    None => {
                        let a = Arc::new(value);
                        *w = Arc::downgrade(&a);
                        inserted = true;
                        a
                    }
                },
                Bucket::Many(bucket) => {
                    let mut found = None;
                    bucket.retain(|w| match w.upgrade() {
                        Some(a) => {
                            if found.is_none() && *a == value {
                                found = Some(a);
                            }
                            true
                        }
                        None => false,
                    });
                    if let Some(a) = found {
                        a
                    } else {
                        let a = Arc::new(value);
                        bucket.push(Arc::downgrade(&a));
                        inserted = true;
                        a
                    }
                }
            },
        };
        if inserted {
            shard.inserts_since_sweep += 1;
            if shard.inserts_since_sweep >= SWEEP_EVERY {
                shard.inserts_since_sweep = 0;
                shard.buckets.retain(|_, b| match b {
                    Bucket::One(w) => w.strong_count() > 0,
                    Bucket::Many(v) => {
                        v.retain(|w| w.strong_count() > 0);
                        !v.is_empty()
                    }
                });
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // `WeakInterner` has no global pool, the case of the Java test's name.
    // Java: src/test/java/com/google/devtools/build/lib/concurrent/PooledInternerTest.java:43 PooledInternerTest.pooledInternerInterner_noGlobalPoolTestIntern
    #[test]
    fn pooled_interner_interner_no_global_pool_test_intern() {
        let interner = WeakInterner::<String>::new();
        let create_interned = |arg: &str| {
            let value = arg.to_string();
            interner.intern(stable_hash(&value), value)
        };
        let key_to_intern1 = create_interned("HelloWorld");

        // An equal value made while the first is alive comes back as that same instance.
        assert!(Arc::ptr_eq(&create_interned("HelloWorld"), &key_to_intern1));
    }
}
