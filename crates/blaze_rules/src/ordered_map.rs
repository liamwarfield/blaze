//! Order-sensitive comparison of `IndexMap`s, for the interners of action maps.
//!
//! PORT: no Java counterpart (performance, the interners of `c44eaf05`/`baab60e9`). Java keeps
//! each action's own `ImmutableMap`, whose iteration order reaches the action key
//! (`Fingerprint.addStringMap`) and the aquery proto (`ActionGraphDump`); `IndexMap`'s `==`
//! ignores order, so an interner keyed by it could hand one action another's order.

use indexmap::IndexMap;

/// Whether `a` and `b` hold the same entries in the same order.
pub(crate) fn same_entries_in_order<K: PartialEq, V: PartialEq>(
    a: &IndexMap<K, V>,
    b: &IndexMap<K, V>,
) -> bool {
    a.len() == b.len() && a.iter().eq(b.iter())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(entries: &[(&str, &str)]) -> IndexMap<String, String> {
        entries
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn equal_as_sets_but_in_another_order_are_not_the_same() {
        let a = map(&[("x", "1"), ("y", "2")]);
        let b = map(&[("y", "2"), ("x", "1")]);
        assert_eq!(a, b, "IndexMap == ignores order");
        assert!(!same_entries_in_order(&a, &b));
        assert!(same_entries_in_order(&a, &a.clone()));
    }
}
