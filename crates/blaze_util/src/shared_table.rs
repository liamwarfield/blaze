//! A table of fixed size through which equal immutable objects are shared.
//!
//! PORT: no Java counterpart (memory). Java shares such objects with weak interners, which keep
//! every value in use; this table forgets values, and so costs no memory for those met once.

use parking_lot::RwLock;

/// Each hash has two places in one of `SHARDS` arrays. A new value takes the one whose value has
/// the fewer holders, so that values met once do not drive out one that many objects hold.
pub struct SharedTable<T, const SHARDS: usize, const PLACES: usize> {
    shards: [RwLock<[Option<T>; PLACES]>; SHARDS],
}

impl<T: Clone, const SHARDS: usize, const PLACES: usize> SharedTable<T, SHARDS, PLACES> {
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        SharedTable {
            shards: [const { RwLock::new([const { None }; PLACES]) }; SHARDS],
        }
    }

    /// The value of the table that `is` accepts, else the one `make` gives, which is put there.
    /// `hash` is that of the value (all 64 bits are used); `holders` counts those who have it.
    pub fn get_or_insert(
        &self,
        hash: u64,
        is: impl Fn(&T) -> bool,
        holders: impl Fn(&T) -> usize,
        make: impl FnOnce() -> T,
    ) -> T {
        let shard = &self.shards[(hash >> 56) as usize % SHARDS];
        let first = (hash >> 32) as usize % PLACES;
        let second = (hash >> 12) as usize % PLACES;
        {
            let places = shard.read();
            for place in [first, second] {
                if let Some(value) = &places[place]
                    && is(value)
                {
                    return value.clone();
                }
            }
        }
        let new = make();
        let mut places = shard.write();
        let count = |place: usize| places[place].as_ref().map_or(0, &holders);
        let taken = match count(first).cmp(&count(second)) {
            std::cmp::Ordering::Less => first,
            std::cmp::Ordering::Greater => second,
            std::cmp::Ordering::Equal => [first, second][(hash & 1) as usize],
        };
        let old = places[taken].replace(new.clone());
        drop(places);
        // Not under the lock.
        drop(old);
        new
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::SharedTable;

    #[test]
    fn a_value_with_holders_stays() {
        let table: SharedTable<Arc<u64>, 1, 1> = SharedTable::new();
        let get = |n: u64| table.get_or_insert(n, |v| **v == n, Arc::strong_count, || Arc::new(n));
        let a = get(1);
        assert!(Arc::ptr_eq(&a, &get(1)));
        // One place: the next value takes it.
        let b = get(2);
        assert!(!Arc::ptr_eq(&a, &get(1)));
        assert_eq!((*a, *b), (1, 2));

        let table: SharedTable<Arc<u64>, 1, 2> = SharedTable::new();
        // The first place is 0 (`hash >> 32`) and the second 1 (`hash >> 12`).
        let get = |n: u64| {
            table.get_or_insert(1 << 12 | n, |v| **v == n, Arc::strong_count, || Arc::new(n))
        };
        let held: Vec<_> = (0..8).map(|_| get(1)).collect();
        for n in 2..100 {
            get(n);
        }
        assert!(Arc::ptr_eq(&held[0], &get(1)));
    }
}
