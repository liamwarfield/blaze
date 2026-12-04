//! Replicates the iteration order of Java `HashMap`s that Bazel's `mod` command lets reach its
//! output.
//!
//! PORT: java-hash-order. `BazelModuleInspectorFunction.computeAugmentedGraph` collects the
//! augmented graph in a `HashMap<ModuleKey, AugmentedModule.Builder>` and copies it into an
//! `ImmutableMap`, and `compute` groups it by module name with `Collectors.groupingBy` (another
//! `HashMap`). That order reaches the user through `modulesIndex` (error messages such as
//! "available versions: [...]", and the order of resolved `--from` keys, which seeds the BFS of
//! `mod path`). Both maps are filled only through `HashMap.computeIfAbsent`, which the shared
//! port of `java.util.HashMap` (`blaze_util::java_hash_map`) replays, tree bins included.

/// Java `String.hashCode()` over UTF-16 code units.
// Java: java/lang/String.java String.hashCode
pub fn java_string_hash_code(s: &str) -> i32 {
    let mut h: i32 = 0;
    for unit in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(unit as i32);
    }
    h
}

/// Java `Version.hashCode()`: `Objects.hash("version", getNormalized().hashCode())`.
// Java: com/google/devtools/build/lib/bazel/bzlmod/Version.java:204 Version.hashCode
pub fn java_version_hash_code(version: &blaze_bzlmod_model::Version) -> i32 {
    // Arrays.hashCode(new Object[] {"version", Integer.valueOf(h)}).
    let mut result: i32 = 1;
    result = result
        .wrapping_mul(31)
        .wrapping_add(java_string_hash_code("version"));
    result
        .wrapping_mul(31)
        .wrapping_add(java_string_hash_code(version.get_normalized()))
}

/// Java `ModuleKey.hashCode()`: the record's generated hash, `31 * name.hashCode() +
/// version.hashCode()` (`ObjectMethods` combines components as `acc * 31 + h`, starting at 0).
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleKey.java:34 ModuleKey
pub fn java_module_key_hash_code(key: &blaze_bzlmod_model::ModuleKey) -> i32 {
    let mut acc: i32 = 0;
    acc = acc
        .wrapping_mul(31)
        .wrapping_add(java_string_hash_code(key.name()));
    acc.wrapping_mul(31)
        .wrapping_add(java_version_hash_code(key.version()))
}

/// A key of a [`JavaHashMapOrder`]: what `HashMap` reads of it besides `hashCode()` (for keys
/// with equal hash codes in a tree bin).
pub trait JavaOrderKey: PartialEq + Clone + std::fmt::Debug {
    /// `compareComparables` against a key of the same map (`None`: the class is not
    /// `Comparable`).
    fn compare_comparable(&self, other: &Self) -> Option<std::cmp::Ordering>;
    /// `getClass().getName()`.
    fn java_class_name(&self) -> &'static str;
}

impl JavaOrderKey for String {
    // Java: java/lang/String.java String.compareTo
    fn compare_comparable(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.encode_utf16().cmp(other.encode_utf16()))
    }

    fn java_class_name(&self) -> &'static str {
        "java.lang.String"
    }
}

impl JavaOrderKey for blaze_bzlmod_model::ModuleKey {
    /// A record: not `Comparable`.
    fn compare_comparable(&self, _other: &Self) -> Option<std::cmp::Ordering> {
        None
    }

    fn java_class_name(&self) -> &'static str {
        "com.google.devtools.build.lib.bazel.bzlmod.ModuleKey"
    }
}

/// A key with its hash code, as the shared table stores it.
#[derive(Debug, Clone, PartialEq)]
struct Entry<K> {
    key: K,
    hash_code: i32,
}

impl<K: JavaOrderKey> Eq for Entry<K> {}

impl<K: JavaOrderKey> blaze_util::java_hash_map::JavaHashKey for Entry<K> {
    fn java_hash_code(&self) -> i32 {
        self.hash_code
    }

    fn compare_comparable(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.key.compare_comparable(&other.key)
    }

    fn java_class_name(&self) -> &str {
        self.key.java_class_name()
    }
}

/// A `java.util.HashMap` that is only written with `computeIfAbsent`: the shared port
/// (`blaze_util::java_hash_map`, tree bins included). It tracks keys only; callers keep the
/// values in their own map and ask for [`JavaHashMapOrder::iteration_order`].
#[derive(Debug, Clone)]
pub struct JavaHashMapOrder<K: JavaOrderKey> {
    table: blaze_util::java_hash_map::JavaHashTable<Entry<K>, ()>,
}

impl<K: JavaOrderKey> Default for JavaHashMapOrder<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: JavaOrderKey> JavaHashMapOrder<K> {
    /// `new HashMap<>()`: no table until the first insertion.
    pub fn new() -> Self {
        JavaHashMapOrder {
            table: blaze_util::java_hash_map::JavaHashTable::new(),
        }
    }

    /// `HashMap.computeIfAbsent(key, ...)` with a mapping function that returns non-null and
    /// does not touch the map. Returns whether the key was absent (and is now inserted).
    // Java: java/util/HashMap.java HashMap.computeIfAbsent
    pub fn compute_if_absent(&mut self, key: &K, hash_code: i32) -> bool {
        self.table.compute_if_absent(
            Entry {
                key: key.clone(),
                hash_code,
            },
            (),
        )
    }

    /// The keys in the order `HashMap.entrySet()` iterates them.
    pub fn iteration_order(&self) -> Vec<K> {
        self.table.keys().map(|e| e.key.clone()).collect()
    }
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
    fn compute_if_absent_links_new_entries_at_bucket_head() {
        // "a" (97) and "q" (113) share bucket 1 of 16; the later insertion iterates first.
        let mut m: JavaHashMapOrder<String> = JavaHashMapOrder::new();
        for (key, inserted) in [("a", true), ("q", true), ("a", false), ("b", true)] {
            assert_eq!(
                m.compute_if_absent(&key.to_owned(), java_string_hash_code(key)),
                inserted
            );
        }
        assert_eq!(m.iteration_order(), vec!["q", "a", "b"]);
    }
}
