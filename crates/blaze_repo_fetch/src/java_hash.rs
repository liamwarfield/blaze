//! Replicates the iteration order of a Java `HashSet<String>`, for messages that print one.
//!
//! PORT: java-hash-order. `CouldNotFindPrefixException` prints the archive's candidate prefixes
//! from a `HashSet<String>`, so Blaze reproduces its order with the shared port of
//! `java.util.HashMap` (`blaze_util::java_hash_map`).

/// Java `String.hashCode()` over UTF-16 code units.
pub fn java_string_hash_code(s: &str) -> i32 {
    let mut h: i32 = 0;
    for unit in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(unit as i32);
    }
    h
}

/// Inserts `items` (in order) into a `HashSet<String>` and returns its iteration order: the
/// shared port of `java.util.HashMap` (`blaze_util::java_hash_map`, tree bins included).
// Java: java/util/HashMap.java HashMap.putVal, HashMap.HashIterator
pub fn java_hash_set_order<I, S>(items: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut table: blaze_util::java_hash_map::JavaHashTable<
        blaze_util::java_hash_map::JavaStringKey,
        (),
    > = blaze_util::java_hash_map::JavaHashTable::new();
    for item in items {
        // HashSet.add: a key already present changes nothing.
        let key = blaze_util::java_hash_map::JavaStringKey(item.into());
        if !table.contains_key(&key) {
            table.put(key, ());
        }
    }
    table
        .into_entries()
        .into_iter()
        .map(|(k, ())| k.0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_hash_code_matches_java() {
        assert_eq!(java_string_hash_code(""), 0);
        assert_eq!(java_string_hash_code("a"), 97);
        assert_eq!(java_string_hash_code("abc"), 96354);
        // "polygenelubricants".hashCode() == Integer.MIN_VALUE
        assert_eq!(java_string_hash_code("polygenelubricants"), i32::MIN);
    }

    #[test]
    fn hash_set_order_matches_java() {
        // new HashSet<>(List.of("b", "a", "c")) iterates a, b, c (hashes 97, 98, 99).
        assert_eq!(java_hash_set_order(["b", "a", "c"]), vec!["a", "b", "c"]);
        // "foo" (101574) and "bar" (97299): buckets 6 and 3 of 16.
        assert_eq!(java_hash_set_order(["foo", "bar"]), vec!["bar", "foo"]);
    }
}
