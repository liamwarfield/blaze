//! A cache with an optional maximum number of entries, for the places where Bazel's own code
//! gives a cache a maximum size through its cache library.
//!
//! PORT: the bound is Bazel's own; each user passes it and cites the Java line that gives it.
//! Which entry leaves once the bound is reached, and at what moment, belongs to the cache
//! library's inner structure. It changes no result (an entry that is gone is looked up or
//! computed again, giving the same value), so it is not ported, and nothing of the library was
//! read for this type. The port's own choice: the entry used least recently leaves, at once,
//! inside the call that took the cache over its bound. Until a cache is full, hits, misses and
//! evictions are the same under any choice.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

use parking_lot::Mutex;

/// The counters of a [`BoundedCache`]: a hit is a lookup that found its key, a miss one that did
/// not, an eviction an entry removed because the cache went over its bound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub hit_count: u64,
    pub miss_count: u64,
    pub eviction_count: u64,
}

/// A map with an optional maximum number of entries, safe to share between threads.
pub struct BoundedCache<K, V> {
    /// `None`: no bound.
    maximum_size: Option<u64>,
    state: Mutex<State<K, V>>,
}

struct State<K, V> {
    /// Each value with the tick of its last use.
    entries: HashMap<K, (V, u64)>,
    /// The keys by the tick of their last use, oldest first.
    order: BTreeMap<u64, K>,
    next_tick: u64,
    stats: CacheStats,
}

impl<K: Eq + Hash + Clone, V> State<K, V> {
    fn tick(&mut self) -> u64 {
        let tick = self.next_tick;
        self.next_tick += 1;
        tick
    }

    /// Marks `key` (present) as just used.
    fn touch(&mut self, key: &K) {
        let tick = self.tick();
        let entry = self.entries.get_mut(key).expect("a present key");
        let old = std::mem::replace(&mut entry.1, tick);
        let moved = self
            .order
            .remove(&old)
            .expect("each entry has its tick in the order");
        self.order.insert(tick, moved);
    }

    fn insert(&mut self, key: K, value: V, maximum_size: Option<u64>) {
        let tick = self.tick();
        if let Some((_, old)) = self.entries.insert(key.clone(), (value, tick)) {
            self.order.remove(&old);
        }
        self.order.insert(tick, key);
        if let Some(maximum_size) = maximum_size {
            while self.entries.len() as u64 > maximum_size {
                let (_, oldest) = self.order.pop_first().expect("an entry over the bound");
                self.entries.remove(&oldest);
                self.stats.eviction_count += 1;
            }
        }
    }
}

impl<K: Eq + Hash + Clone, V: Clone> BoundedCache<K, V> {
    /// A cache holding at most `maximum_size` entries, or any number for `None`. `Some(0)` holds
    /// nothing: each entry put in leaves at once.
    pub fn new(maximum_size: Option<u64>) -> BoundedCache<K, V> {
        BoundedCache {
            maximum_size,
            state: Mutex::new(State {
                entries: HashMap::new(),
                order: BTreeMap::new(),
                next_tick: 0,
                stats: CacheStats::default(),
            }),
        }
    }

    pub fn maximum_size(&self) -> Option<u64> {
        self.maximum_size
    }

    /// The value of `key`, if present; counts a hit or a miss, and a hit counts as a use.
    pub fn get_if_present(&self, key: &K) -> Option<V> {
        let mut state = self.state.lock();
        if state.entries.contains_key(key) {
            state.stats.hit_count += 1;
            state.touch(key);
            Some(state.entries[key].0.clone())
        } else {
            state.stats.miss_count += 1;
            None
        }
    }

    /// Whether `key` is present; counts nothing and is not a use.
    pub fn contains_key(&self, key: &K) -> bool {
        self.state.lock().entries.contains_key(key)
    }

    /// Puts `value` under `key`, replacing an earlier value; the entry is then the most recently
    /// used, and entries leave if the cache went over its bound.
    pub fn put(&self, key: K, value: V) {
        let mut state = self.state.lock();
        state.insert(key, value, self.maximum_size);
    }

    /// The value of `key`, computing and keeping it when absent (a hit or a miss as in
    /// [`Self::get_if_present`]). An error from `compute` is returned and nothing is kept.
    ///
    /// `compute` runs without the lock, so a slow computation does not hold up other keys. Two
    /// threads missing the same key at once may then both compute it; the value kept, and
    /// returned to both, is the first one stored. That equals computing once only when `compute`
    /// is a pure function of the key, as it is for the one user,
    /// `CcToolchainFeatures.getFeatureConfiguration` (CcToolchainFeatures.java:1266). Both such
    /// lookups count a miss.
    pub fn try_get_or_insert_with<E>(
        &self,
        key: K,
        compute: impl FnOnce(&K) -> Result<V, E>,
    ) -> Result<V, E> {
        if let Some(value) = self.get_if_present(&key) {
            return Ok(value);
        }
        let computed = compute(&key)?;
        let mut state = self.state.lock();
        if state.entries.contains_key(&key) {
            state.touch(&key);
            return Ok(state.entries[&key].0.clone());
        }
        state.insert(key, computed.clone(), self.maximum_size);
        Ok(computed)
    }

    /// Removes `key`, returning its value; not an eviction.
    pub fn remove(&self, key: &K) -> Option<V> {
        let mut state = self.state.lock();
        let (value, tick) = state.entries.remove(key)?;
        state.order.remove(&tick);
        Some(value)
    }

    /// Removes every entry; not evictions, and the counters stay.
    pub fn invalidate_all(&self) {
        let mut state = self.state.lock();
        state.entries.clear();
        state.order.clear();
    }

    pub fn len(&self) -> usize {
        self.state.lock().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn stats(&self) -> CacheStats {
        self.state.lock().stats
    }
}
