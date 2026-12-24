//! Port of the parts of `GroupedDeps` a non-incremental evaluator needs.

use crate::SkyKey;
use blaze_util::check_argument;
use indexmap::IndexSet;
use std::collections::HashSet;

/// The direct dependencies of a node, in request order, grouped by request: each
/// `get_value` is a group of one, each `get_values_and_exceptions` batch one group. A key appears
/// at most once.
///
/// PORT: Java packs groups into one flat array with size markers between them. Here the keys are
/// one flat `Vec` in request order with the end offset of each group beside it (`group_ends`,
/// absent while every group is a singleton), and a node with no deps or one dep holds no `Vec`
/// at all (`Empty`, `Single`). The groups and their order are Java's; only the encoding differs
/// (performance, d52c52e1, baab60e9).
// Java: com/google/devtools/build/skyframe/GroupedDeps.java:52 GroupedDeps
// PORT: skipped, Java's packed array with size markers and its compressed forms (group ends beside a flat Vec here; `compress` shrinks it in place instead of returning a compressed object): GroupedDeps.newSmallArrayList, GroupedDeps.compressionCase, GroupedDeps.compressedToIterable, GroupedDeps.castAsCompressed, GroupedDeps.decompress, GroupedDeps.markNextGroup
// PORT: skipped, iterators over the packed array (slices and iterators over the flat Vec here): GroupedDeps.CollectionView.iterator, GroupedDeps.CollectionView.size, GroupedDeps.UngroupedIterator.<init>, GroupedDeps.UngroupedIterator.hasNext, GroupedDeps.UngroupedIterator.next, GroupedDeps.UngroupedIterator.advanceIfSizeMarker, GroupedDeps.GroupedIterator.hasNext, GroupedDeps.GroupedIterator.next, GroupedDeps.iterator
// PORT: Java's WithHashSet (a lookup set beside the array) is this type with `with_hash_set`
// set: `contains` and `to_set` search the groups for both, and the marker only says which of
// Java's two classes the deps are (`is_with_hash_set`, `getTemporaryDirectDeps() instanceof
// GroupedDeps.WithHashSet`).
// Java: com/google/devtools/build/skyframe/GroupedDeps.java:534 GroupedDeps.WithHashSet.appendSingleton
// Java: com/google/devtools/build/skyframe/GroupedDeps.java:540 GroupedDeps.WithHashSet.appendGroup
// Java: com/google/devtools/build/skyframe/GroupedDeps.java:546 GroupedDeps.WithHashSet.appendGroups
// Java: com/google/devtools/build/skyframe/GroupedDeps.java:552 GroupedDeps.WithHashSet.remove
// Java: com/google/devtools/build/skyframe/GroupedDeps.java:558 GroupedDeps.WithHashSet.contains
// Java: com/google/devtools/build/skyframe/GroupedDeps.java:563 GroupedDeps.WithHashSet.toSet
// Java: com/google/devtools/build/skyframe/GroupedDeps.java:252 GroupedDeps.numElements
// Java: com/google/devtools/build/skyframe/GroupedDeps.java:327 GroupedDeps.isEmpty
// Java: com/google/devtools/build/skyframe/GroupedDeps.java:400 GroupedDeps.hashCode
// Java: com/google/devtools/build/skyframe/GroupedDeps.java:498 GroupedDeps.toString
#[derive(Clone, Default)]
pub struct GroupedDeps {
    inner: GroupedDepsInner,
}

/// The `bool` of each form: Java's class is `GroupedDeps.WithHashSet` (in each form, where it
/// takes no room of its own).
#[derive(Clone)]
enum GroupedDepsInner {
    Empty(bool),
    Single(bool, SkyKey),
    Multi(bool, Box<GroupedDepsMulti>),
}

impl Default for GroupedDepsInner {
    fn default() -> Self {
        GroupedDepsInner::Empty(false)
    }
}

#[derive(Clone)]
struct GroupedDepsMulti {
    elements: Vec<SkyKey>,
    /// End offset of each group in `elements`. `None` means every element is its own singleton
    /// group (the common case for single-key `get_value` calls), avoiding any extra allocation.
    group_ends: Option<Box<Vec<u32>>>,
}

impl std::fmt::Debug for GroupedDeps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GroupedDeps")
            .field("groups", &self.groups())
            .finish()
    }
}

/// Two `GroupedDeps` are equal when they have the same groups in the same order; the order of
/// the keys inside a group does not matter.
// Java: com/google/devtools/build/skyframe/GroupedDeps.java:474 GroupedDeps.equals
impl PartialEq for GroupedDeps {
    fn eq(&self, other: &Self) -> bool {
        let n = self.num_groups();
        n == other.num_groups()
            && (0..n).all(|i| {
                check_unordered_equality_of_groups(self.get_dep_group(i), other.get_dep_group(i))
            })
    }
}
impl Eq for GroupedDeps {}

/// Checks that two dep groups (neither of which may contain duplicates) have the same elements,
/// regardless of order.
// Java: com/google/devtools/build/skyframe/GroupedDeps.java:410 GroupedDeps.checkUnorderedEqualityOfGroups
fn check_unordered_equality_of_groups(group1: &[SkyKey], group2: &[SkyKey]) -> bool {
    if group1.len() != group2.len() {
        return false;
    }
    // The order-sensitive comparison usually returns true. When it does, the set doesn't need to
    // be constructed.
    group1 == group2 || {
        let set: blaze_util::FastHashSet<&SkyKey> = group1.iter().collect();
        group2.iter().all(|k| set.contains(k))
    }
}

impl GroupedDeps {
    pub fn new() -> Self {
        Self::default()
    }

    /// `new GroupedDeps.WithHashSet()`.
    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:531 GroupedDeps.WithHashSet
    pub fn with_hash_set() -> Self {
        GroupedDeps {
            inner: GroupedDepsInner::Empty(true),
        }
    }

    /// `this instanceof GroupedDeps.WithHashSet`.
    pub fn is_with_hash_set(&self) -> bool {
        match &self.inner {
            GroupedDepsInner::Empty(w)
            | GroupedDepsInner::Single(w, _)
            | GroupedDepsInner::Multi(w, _) => *w,
        }
    }

    fn as_slice(&self) -> &[SkyKey] {
        match &self.inner {
            GroupedDepsInner::Empty(_) => &[],
            GroupedDepsInner::Single(_, k) => std::slice::from_ref(k),
            GroupedDepsInner::Multi(_, m) => m.elements.as_slice(),
        }
    }

    fn ensure_multi(&mut self) -> &mut GroupedDepsMulti {
        if !matches!(self.inner, GroupedDepsInner::Multi(..)) {
            let (with_hash_set, elements) = match std::mem::take(&mut self.inner) {
                GroupedDepsInner::Empty(w) => (w, Vec::new()),
                GroupedDepsInner::Single(w, first) => (w, vec![first]),
                GroupedDepsInner::Multi(..) => unreachable!(),
            };
            self.inner = GroupedDepsInner::Multi(
                with_hash_set,
                Box::new(GroupedDepsMulti {
                    elements,
                    group_ends: None,
                }),
            );
        }
        let GroupedDepsInner::Multi(_, m) = &mut self.inner else {
            unreachable!()
        };
        m
    }

    /// Shrinks the storage to its exact size when the node becomes done.
    ///
    /// PORT: Java returns a compressed object (a lone key, or the array) that replaces the list;
    /// here the list itself shrinks in place (no deps: `Empty`; one dep: `Single`), with the same
    /// groups (performance, d52c52e1).
    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:348 GroupedDeps.compress
    pub fn compress(&mut self) {
        // Java's compressed form is not a `GroupedDeps`, nor a `WithHashSet`.
        match &mut self.inner {
            GroupedDepsInner::Empty(w)
            | GroupedDepsInner::Single(w, _)
            | GroupedDepsInner::Multi(w, _) => *w = false,
        }
        if let GroupedDepsInner::Multi(_, m) = &mut self.inner {
            match m.elements.len() {
                0 => self.inner = GroupedDepsInner::Empty(false),
                1 => {
                    let only = m.elements.pop().expect("len == 1");
                    self.inner = GroupedDepsInner::Single(false, only);
                }
                _ => {
                    m.elements.shrink_to_fit();
                    if let Some(ends) = &mut m.group_ends {
                        ends.shrink_to_fit();
                    }
                }
            }
        }
    }

    /// Appends a group. Empty groups are dropped.
    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:133 GroupedDeps.appendGroup
    pub fn append_group(&mut self, group: Vec<SkyKey>) {
        if group.is_empty() {
            return;
        }
        if group.len() == 1 {
            self.append_singleton(group.into_iter().next().expect("len == 1"));
            return;
        }
        let m = self.ensure_multi();
        if m.group_ends.is_none() {
            let mut ends: Vec<u32> = Vec::with_capacity(m.elements.len() + 1);
            ends.extend(1..=(m.elements.len() as u32));
            m.group_ends = Some(Box::new(ends));
        }
        m.elements.extend(group);
        m.group_ends
            .as_mut()
            .expect("initialized above")
            .push(m.elements.len() as u32);
    }

    /// Appends the keys of `deps` in iteration order, split into groups of the given sizes. A
    /// size of 0 adds no group. The sizes must add up to the number of keys.
    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:149 GroupedDeps.appendGroups
    pub fn append_groups(&mut self, deps: &IndexSet<SkyKey>, group_sizes: &[i32]) {
        let mut it = deps.iter();
        for &size in group_sizes {
            self.append_next_group(&mut it, size);
        }
        check_argument!(
            it.next().is_none(),
            "size(deps) != sum(groupSizes) (deps={:?}, groupSizes={:?})",
            deps,
            group_sizes
        );
    }

    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:164 GroupedDeps.appendNextGroup
    fn append_next_group<'a>(
        &mut self,
        it: &mut impl Iterator<Item = &'a SkyKey>,
        group_size: i32,
    ) {
        if group_size == 0 {
            return;
        }
        // Java: Iterator.next() throws NoSuchElementException when the deps are exhausted.
        let mut next = || {
            it.next()
                .cloned()
                .unwrap_or_else(|| panic!("NoSuchElementException"))
        };
        if group_size == 1 {
            let key = next();
            self.append_singleton(key);
            return;
        }
        let group: Vec<SkyKey> = (0..group_size).map(|_| next()).collect();
        self.append_group(group);
    }

    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:121 GroupedDeps.appendSingleton
    pub fn append_singleton(&mut self, key: SkyKey) {
        if let GroupedDepsInner::Empty(with_hash_set) = self.inner {
            self.inner = GroupedDepsInner::Single(with_hash_set, key);
            return;
        }
        let m = self.ensure_multi();
        m.elements.push(key);
        if let Some(ends) = &mut m.group_ends {
            ends.push(m.elements.len() as u32);
        }
    }

    /// Number of keys in all groups.
    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:248 GroupedDeps.numElements
    pub fn num_elements(&self) -> usize {
        self.as_slice().len()
    }

    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:322 GroupedDeps.isEmpty
    pub fn is_empty(&self) -> bool {
        self.as_slice().is_empty()
    }

    /// All keys, in request order.
    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:469 GroupedDeps.getAllElementsAsIterable
    pub fn get_all_elements_as_iterable(&self) -> std::slice::Iter<'_, SkyKey> {
        self.as_slice().iter()
    }

    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:336 GroupedDeps.contains
    pub fn contains(&self, key: &SkyKey) -> bool {
        self.as_slice().iter().any(|k| k == key)
    }

    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:359 GroupedDeps.toSet
    pub fn to_set(&self) -> HashSet<SkyKey> {
        self.as_slice().iter().cloned().collect()
    }

    /// The groups, in request order.
    pub fn groups(&self) -> Vec<Vec<SkyKey>> {
        (0..self.num_groups())
            .map(|i| self.get_dep_group(i).to_vec())
            .collect()
    }

    /// Returns the group at position `i`.
    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:226 GroupedDeps.getDepGroup
    pub fn get_dep_group(&self, i: usize) -> &[SkyKey] {
        match &self.inner {
            GroupedDepsInner::Empty(_) => &[][i..i + 1],
            GroupedDepsInner::Single(_, k) => &std::slice::from_ref(k)[i..i + 1],
            GroupedDepsInner::Multi(_, m) => match &m.group_ends {
                None => &m.elements[i..i + 1],
                Some(ends) => {
                    let start = if i == 0 { 0 } else { ends[i - 1] as usize };
                    let end = ends[i] as usize;
                    &m.elements[start..end]
                }
            },
        }
    }

    /// Returns the number of dependency groups.
    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:238 GroupedDeps.numGroups
    pub fn num_groups(&self) -> usize {
        match &self.inner {
            GroupedDepsInner::Empty(_) => 0,
            GroupedDepsInner::Single(..) => 1,
            GroupedDepsInner::Multi(_, m) => match &m.group_ends {
                None => m.elements.len(),
                Some(ends) => ends.len(),
            },
        }
    }

    /// Removes the given keys, dropping groups that become empty.
    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:193 GroupedDeps.remove
    pub fn remove(&mut self, to_remove: &HashSet<SkyKey>) {
        if to_remove.is_empty() {
            return;
        }
        let size = self.num_elements();
        let mut new_deps = GroupedDeps::new();
        for i in 0..self.num_groups() {
            let group = self.get_dep_group(i);
            let new_group: Vec<SkyKey> = group
                .iter()
                .filter(|k| !to_remove.contains(*k))
                .cloned()
                .collect();
            if !new_group.is_empty() {
                new_deps.append_group(new_group);
            }
        }
        let new_size = new_deps.num_elements();
        check_argument!(
            new_size + to_remove.len() == size,
            "Requested removal of absent element(s) (toRemove={:?}, elements={:?})",
            to_remove,
            self.groups()
        );
        *self = new_deps;
    }
}
