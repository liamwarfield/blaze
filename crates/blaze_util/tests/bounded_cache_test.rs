//! Tests of `blaze_util::bounded_cache`. Not from JUnit, and not from the oracle: the type has no
//! Java counterpart of its own. Tests that say "port's own choice" pin which entry leaves a full
//! cache (the least recently used, at once), which the module's PORT note gives as Blaze's
//! choice and not the cache library's. The others check what any choice gives: the bound, and
//! the counts of a cache that is not full.

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};

use blaze_util::bounded_cache::{BoundedCache, CacheStats};

fn keys(cache: &BoundedCache<u32, String>, candidates: std::ops::Range<u32>) -> Vec<u32> {
    candidates.filter(|k| cache.contains_key(k)).collect()
}

#[test]
fn blaze_only_length_never_exceeds_the_bound() {
    let cache = BoundedCache::new(Some(3));
    for k in 0..10u32 {
        cache.put(k, k.to_string());
        assert!(
            cache.len() <= 3,
            "{} entries after putting {k}",
            cache.len()
        );
    }
    assert_eq!(cache.len(), 3);
    assert_eq!(cache.stats().eviction_count, 7);
}

/// Port's own choice: the entry used least recently leaves.
#[test]
fn blaze_only_least_recently_used_entry_leaves() {
    let cache = BoundedCache::new(Some(2));
    cache.put(1u32, "one".to_string());
    cache.put(2, "two".to_string());
    cache.put(3, "three".to_string());
    assert_eq!(keys(&cache, 0..5), vec![2, 3]);
}

/// Port's own choice: a hit counts as a use, so the entry looked up stays.
#[test]
fn blaze_only_a_get_refreshes_recency() {
    let cache = BoundedCache::new(Some(2));
    cache.put(1u32, "one".to_string());
    cache.put(2, "two".to_string());
    assert_eq!(cache.get_if_present(&1), Some("one".to_string()));
    cache.put(3, "three".to_string());
    assert_eq!(keys(&cache, 0..5), vec![1, 3]);
}

/// Port's own choice: putting an existing key again counts as a use and is not an eviction.
#[test]
fn blaze_only_put_again_replaces_and_refreshes() {
    let cache = BoundedCache::new(Some(2));
    cache.put(1u32, "one".to_string());
    cache.put(2, "two".to_string());
    cache.put(1, "uno".to_string());
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.stats().eviction_count, 0);
    cache.put(3, "three".to_string());
    assert_eq!(keys(&cache, 0..5), vec![1, 3]);
    assert_eq!(cache.get_if_present(&1), Some("uno".to_string()));
}

/// Port's own choice: `contains_key` is not a use and counts nothing.
#[test]
fn blaze_only_contains_key_is_not_a_use() {
    let cache = BoundedCache::new(Some(2));
    cache.put(1u32, "one".to_string());
    cache.put(2, "two".to_string());
    assert!(cache.contains_key(&1));
    assert!(!cache.contains_key(&9));
    cache.put(3, "three".to_string());
    assert_eq!(keys(&cache, 0..5), vec![2, 3]);
    assert_eq!(
        cache.stats(),
        CacheStats {
            hit_count: 0,
            miss_count: 0,
            eviction_count: 1
        }
    );
}

#[test]
fn blaze_only_unbounded_cache_keeps_everything() {
    let cache = BoundedCache::new(None);
    for k in 0..1000u32 {
        cache.put(k, k.to_string());
    }
    assert_eq!(cache.len(), 1000);
    assert_eq!(cache.stats().eviction_count, 0);
    assert_eq!(cache.get_if_present(&0), Some("0".to_string()));
}

/// Port's own choice: with a bound of 0 nothing is kept and each put counts one eviction. No user
/// reads that count: the one cache whose counts are read (DigestUtils) is never made with bound 0
/// (DigestUtils.java:85-86 makes no cache then).
#[test]
fn blaze_only_bound_zero_keeps_nothing() {
    let cache = BoundedCache::new(Some(0));
    cache.put(1u32, "one".to_string());
    cache.put(2, "two".to_string());
    assert!(cache.is_empty());
    assert_eq!(cache.get_if_present(&1), None);
    assert_eq!(
        cache.stats(),
        CacheStats {
            hit_count: 0,
            miss_count: 1,
            eviction_count: 2
        }
    );
}

#[test]
fn blaze_only_remove_and_invalidate_all() {
    let cache = BoundedCache::new(Some(5));
    for k in 0..4u32 {
        cache.put(k, k.to_string());
    }
    assert_eq!(cache.remove(&1), Some("1".to_string()));
    assert_eq!(cache.remove(&1), None);
    assert_eq!(keys(&cache, 0..5), vec![0, 2, 3]);
    cache.invalidate_all();
    assert!(cache.is_empty());
    // Neither removal is an eviction.
    assert_eq!(cache.stats().eviction_count, 0);
    // The freed room is usable: five new entries fit without an eviction.
    for k in 10..15u32 {
        cache.put(k, k.to_string());
    }
    assert_eq!(cache.len(), 5);
    assert_eq!(cache.stats().eviction_count, 0);
}

/// A cache that is not full: a hit is a present key, a miss an absent one, no evictions.
#[test]
fn blaze_only_counts_of_a_cache_that_is_not_full() {
    let cache = BoundedCache::new(Some(10));
    cache.put(1u32, "one".to_string());
    cache.put(2, "two".to_string());
    assert_eq!(cache.get_if_present(&1), Some("one".to_string()));
    assert_eq!(cache.get_if_present(&2), Some("two".to_string()));
    assert_eq!(cache.get_if_present(&1), Some("one".to_string()));
    assert_eq!(cache.get_if_present(&3), None);
    assert_eq!(
        cache.stats(),
        CacheStats {
            hit_count: 3,
            miss_count: 1,
            eviction_count: 0
        }
    );
}

#[test]
fn blaze_only_try_get_or_insert_with_computes_once_per_key() {
    let cache = BoundedCache::new(Some(10));
    let calls = AtomicUsize::new(0);
    let compute = |k: &u32| -> Result<String, ()> {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(format!("v{k}"))
    };
    assert_eq!(
        cache.try_get_or_insert_with(7u32, compute),
        Ok("v7".to_string())
    );
    assert_eq!(
        cache.try_get_or_insert_with(7, compute),
        Ok("v7".to_string())
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        cache.stats(),
        CacheStats {
            hit_count: 1,
            miss_count: 1,
            eviction_count: 0
        }
    );
}

#[test]
fn blaze_only_a_failing_computation_keeps_nothing() {
    let cache: BoundedCache<u32, String> = BoundedCache::new(Some(10));
    assert_eq!(cache.try_get_or_insert_with(7, |_| Err("no")), Err("no"));
    assert!(!cache.contains_key(&7));
    assert_eq!(
        cache.try_get_or_insert_with(7, |k| Ok::<_, &str>(format!("v{k}"))),
        Ok("v7".to_string())
    );
}

/// Eight threads look up a small set of keys at once through `try_get_or_insert_with`, with a
/// pure computation: every thread gets the same value for a key, and the bound holds.
#[test]
fn blaze_only_concurrent_lookups_agree_and_keep_the_bound() {
    const THREADS: usize = 8;
    let cache = Arc::new(BoundedCache::<u32, String>::new(Some(3)));
    let barrier = Arc::new(Barrier::new(THREADS));
    let handles: Vec<_> = (0..THREADS)
        .map(|t| {
            let cache = cache.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                let mut seen = Vec::new();
                for i in 0..200u32 {
                    let key = (i + t as u32) % 5;
                    let value = cache
                        .try_get_or_insert_with(key, |k| Ok::<_, ()>(format!("v{k}")))
                        .unwrap();
                    seen.push((key, value));
                    assert!(cache.len() <= 3);
                }
                seen
            })
        })
        .collect();
    let mut pairs = HashSet::new();
    for handle in handles {
        pairs.extend(handle.join().unwrap());
    }
    let expected: HashSet<(u32, String)> = (0..5u32).map(|k| (k, format!("v{k}"))).collect();
    assert_eq!(pairs, expected);
    assert!(cache.len() <= 3);
}
