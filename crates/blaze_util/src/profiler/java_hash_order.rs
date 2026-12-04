//! `// PORT: java-hash-order` helpers: the iteration order of a `java.util.HashMap` whose keys
//! were inserted (never removed) in a given order.
//!
//! The table itself is the shared port of `java.util.HashMap` (`crate::java_hash_map`): `put`
//! appends a new entry to its bin, `computeIfAbsent` puts it at the head; tree bins included.

/// `Long.hashCode(value)`.
pub fn long_hash_code(value: i64) -> i32 {
    (value ^ ((value as u64) >> 32) as i64) as i32
}

/// `String.hashCode()` of a string whose chars are UTF-16 code units (internal strings and the
/// ASCII names the profiler uses).
pub fn string_hash_code(value: &str) -> i32 {
    let mut h: i32 = 0;
    let mut buf = [0u16; 2];
    for c in value.chars() {
        for unit in c.encode_utf16(&mut buf) {
            h = h.wrapping_mul(31).wrapping_add(*unit as i32);
        }
    }
    h
}

/// How the map's entries were added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Insertion {
    /// `put`, `putIfAbsent`: a new entry goes to the tail of its bucket.
    Put,
    /// `HashMap.computeIfAbsent` (and so `Collectors.groupingBy`): a new entry goes to the head.
    ComputeIfAbsent,
}

/// The keys of `insertion_order` (distinct) in the order a `new HashMap<>()` iterates them:
/// the shared port of `java.util.HashMap` (`crate::java_hash_map`, tree bins included). Two keys
/// with equal hash codes in a tree bin are ordered by `tieBreakOrder`, which is `unported!` for
/// keys of one class (identity hash codes).
// Java: java/util/HashMap.java HashMap.putVal, HashMap.computeIfAbsent, HashMap.HashIterator
pub fn java_hash_map_order<K: Clone>(
    insertion_order: &[K],
    hash_code: impl Fn(&K) -> i32,
    insertion: Insertion,
) -> Vec<K> {
    let mut table: crate::java_hash_map::JavaHashTable<crate::java_hash_map::IndexKey, ()> =
        crate::java_hash_map::JavaHashTable::new();
    for (index, key) in insertion_order.iter().enumerate() {
        let key = crate::java_hash_map::IndexKey {
            hash_code: hash_code(key),
            index,
        };
        match insertion {
            Insertion::Put => {
                table.put(key, ());
            }
            Insertion::ComputeIfAbsent => {
                table.compute_if_absent(key, ());
            }
        }
    }
    table
        .keys()
        .map(|k| insertion_order[k.index].clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lane order Bazel 9.3.2 wrote (oracle profile of brotli `build //...`): the counter
    /// groups of `CollectLocalResourceUsage.logCollectedData`, a `groupingBy` into a HashMap.
    #[test]
    fn lane_names_iterate_like_the_oracle() {
        let inserted = [
            "CPU usage (Bazel)",
            "Memory usage (Bazel)",
            "CPU usage (total)",
            "Memory usage (total)",
            "Total worker memory usage",
            "System load average",
            "Network Up usage (total)",
            "Network Down usage (total)",
        ];
        let order = java_hash_map_order(
            &inserted,
            |s| string_hash_code(s),
            Insertion::ComputeIfAbsent,
        );
        assert_eq!(
            order,
            vec![
                "Network Up usage (total)",
                "System load average",
                "CPU usage (total)",
                "Total worker memory usage",
                "CPU usage (Bazel)",
                "Memory usage (total)",
                "Network Down usage (total)",
                "Memory usage (Bazel)",
            ]
        );
    }
}
