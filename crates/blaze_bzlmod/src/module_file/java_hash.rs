//! Java `HashMap` / `HashSet` iteration order for `String` keys.
//!
//! PORT: java-hash-order. `ModuleThreadContext` keeps several `java.util.HashMap`s whose
//! iteration order reaches output (`ModuleExtensionUsage.getRepoOverrides()` is copied from one,
//! error messages pick the first match from another, and spelling suggestions iterate a
//! `HashSet`). This module reproduces OpenJDK's order for maps that only ever grow (no removals),
//! which is all these maps do, with the shared port of `java.util.HashMap`
//! (`blaze_util::java_hash_map`, tree bins included).

use indexmap::IndexMap;

/// Returns `keys` (distinct, in insertion order) in the order a Java `HashMap`/`HashSet` that
/// received them in that order iterates them: the shared port of `java.util.HashMap`
/// (`blaze_util::java_hash_map`, tree bins included).
// Java: java/util/HashMap.java HashMap.putVal, HashMap.HashIterator
pub(crate) fn java_hash_order<'a>(keys: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let keys: Vec<&'a str> = keys.into_iter().collect();
    let mut table: blaze_util::java_hash_map::JavaHashTable<
        blaze_util::java_hash_map::JavaStringKey,
        usize,
    > = blaze_util::java_hash_map::JavaHashTable::new();
    for (i, k) in keys.iter().enumerate() {
        table.put(blaze_util::java_hash_map::JavaStringKey((*k).to_owned()), i);
    }
    table.iter().map(|(_, i)| keys[*i]).collect()
}

/// A `java.util.HashMap<String, V>` that is never shrunk: storage in insertion order, iteration
/// in Java's order.
#[derive(Debug, Clone)]
pub(crate) struct JavaHashMap<V> {
    entries: IndexMap<String, V>,
}

impl<V> Default for JavaHashMap<V> {
    fn default() -> Self {
        JavaHashMap {
            entries: IndexMap::new(),
        }
    }
}

impl<V> JavaHashMap<V> {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Java `put`: replaces the value of an existing key (keeping its position) and returns the
    /// previous value.
    pub(crate) fn put(&mut self, key: impl Into<String>, value: V) -> Option<V> {
        self.entries.insert(key.into(), value)
    }

    pub(crate) fn get(&self, key: &str) -> Option<&V> {
        self.entries.get(key)
    }

    pub(crate) fn contains_key(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    /// Keys in Java iteration order (`keySet()`).
    pub(crate) fn key_set(&self) -> Vec<&str> {
        java_hash_order(self.entries.keys().map(|k| k.as_str()))
    }

    /// Entries in Java iteration order (`entrySet()`).
    pub(crate) fn entry_set(&self) -> Vec<(&str, &V)> {
        self.key_set()
            .into_iter()
            .map(|k| {
                let v = self.entries.get(k).expect("key from key_set");
                (k, v)
            })
            .collect()
    }
}
