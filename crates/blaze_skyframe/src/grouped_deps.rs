//! Port of the parts of `GroupedDeps` a non-incremental evaluator needs.

use crate::SkyKey;
use blaze_util::check_argument;
use indexmap::IndexSet;
use std::alloc::{Layout, alloc, dealloc, handle_alloc_error};
use std::collections::HashSet;
use std::ptr::NonNull;

/// The direct dependencies of a node, in request order, grouped by request: each
/// `get_value` is a group of one, each `get_values_and_exceptions` batch one group. A key appears
/// at most once.
///
/// PORT: Java packs groups into one flat array with size markers between them. Here the keys are
/// one flat list in request order with the end offset of each group beside it (`group_ends`,
/// absent while every group is a singleton), and a node with no deps or one dep holds no list
/// at all. The groups and their order are Java's; only the encoding differs
/// (performance, d52c52e1, baab60e9).
// Java: com/google/devtools/build/skyframe/GroupedDeps.java:52 GroupedDeps
// PORT: skipped, Java's packed array with size markers and its compressed forms (group ends beside a flat list here; `compress` changes it in place instead of returning a compressed object): GroupedDeps.newSmallArrayList, GroupedDeps.compressionCase, GroupedDeps.compressedToIterable, GroupedDeps.castAsCompressed, GroupedDeps.decompress, GroupedDeps.markNextGroup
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
pub struct GroupedDeps(NonNull<()>);

// `GroupedDeps` is one word (a graph holds millions). The low bits say what it is; the rest is a
// pointer, or nothing for `EMPTY`.
/// One dep: the word is its [`SkyKey`] as it is, so there is no room for [`WITH_HASH_SET`] (a
/// `WithHashSet` of one dep is `MULTI`).
const SINGLE: usize = 0b000;
/// No deps.
const EMPTY: usize = 0b010;
/// The deps after [`GroupedDeps::compress`]: a [`PackedHeader`] and what follows it.
const PACKED: usize = 0b100;
/// Deps that can still grow: a `Box<GroupedDepsMulti>`.
const MULTI: usize = 0b110;
const KIND: usize = 0b110;
/// Java's class is `GroupedDeps.WithHashSet`.
const WITH_HASH_SET: usize = 0b001;
const TAGS: usize = KIND | WITH_HASH_SET;

const _: () = assert!(
    size_of::<SkyKey>() == size_of::<NonNull<()>>()
        && SkyKey::ALLOCATION_ALIGN > TAGS
        && align_of::<GroupedDepsMulti>() > TAGS
        && align_of::<PackedHeader>() > TAGS
);

// SAFETY: owns `SkyKey`s and offsets, which are `Send` and `Sync`.
unsafe impl Send for GroupedDeps {}
unsafe impl Sync for GroupedDeps {}

/// The head of a compressed list, followed by `len` keys and then the end offset of each of
/// `group_ends` groups (`u32`); no offsets means every key is its own singleton group.
#[repr(C, align(8))]
struct PackedHeader {
    len: u32,
    group_ends: u32,
}

impl PackedHeader {
    /// The layout of a list, and the offsets of its keys and of its group ends.
    fn layout(len: usize, group_ends: usize) -> (Layout, usize, usize) {
        let header = Layout::new::<PackedHeader>();
        let keys = Layout::array::<SkyKey>(len).expect("deps layout overflow");
        let ends = Layout::array::<u32>(group_ends).expect("deps layout overflow");
        let (layout, keys_offset) = header.extend(keys).expect("deps layout overflow");
        let (layout, ends_offset) = layout.extend(ends).expect("deps layout overflow");
        (layout, keys_offset, ends_offset)
    }

    /// One allocation with these keys and group ends.
    fn allocate(keys: Vec<SkyKey>, group_ends: &[u32]) -> NonNull<PackedHeader> {
        let header = PackedHeader {
            len: u32::try_from(keys.len()).expect("fewer than 2^32 deps"),
            group_ends: u32::try_from(group_ends.len()).expect("fewer than 2^32 groups"),
        };
        let (layout, keys_offset, ends_offset) = Self::layout(keys.len(), group_ends.len());
        // SAFETY: the layout has the size of the header at least; the keys and the ends are
        // written inside it at the offsets `layout` gives.
        unsafe {
            let raw = alloc(layout);
            let Some(ptr) = NonNull::new(raw.cast::<PackedHeader>()) else {
                handle_alloc_error(layout);
            };
            ptr.write(header);
            let slots = raw.add(keys_offset).cast::<SkyKey>();
            for (i, key) in keys.into_iter().enumerate() {
                slots.add(i).write(key);
            }
            std::ptr::copy_nonoverlapping(
                group_ends.as_ptr(),
                raw.add(ends_offset).cast::<u32>(),
                group_ends.len(),
            );
            ptr
        }
    }

    /// The keys and the group ends of the list at `ptr`.
    ///
    /// # Safety
    /// `ptr` came from `allocate` and lives for `'a`.
    unsafe fn parts<'a>(ptr: *const PackedHeader) -> (&'a [SkyKey], &'a [u32]) {
        // SAFETY: the caller's; the offsets are those of `allocate`.
        unsafe {
            let (len, ends) = ((*ptr).len as usize, (*ptr).group_ends as usize);
            let (_, keys_offset, ends_offset) = Self::layout(len, ends);
            let raw = ptr.cast::<u8>();
            (
                std::slice::from_raw_parts(raw.add(keys_offset).cast(), len),
                std::slice::from_raw_parts(raw.add(ends_offset).cast(), ends),
            )
        }
    }

    /// Frees the list and gives its keys and group ends.
    ///
    /// # Safety
    /// `ptr` came from `allocate` and is not used again.
    unsafe fn take(ptr: *mut PackedHeader) -> (Vec<SkyKey>, Vec<u32>) {
        // SAFETY: the caller's; the keys are moved out once, then the memory is freed.
        unsafe {
            let (keys, ends) = Self::parts(ptr);
            let (layout, ..) = Self::layout(keys.len(), ends.len());
            let keys = (0..keys.len())
                .map(|i| keys.as_ptr().add(i).read())
                .collect();
            let ends = ends.to_vec();
            dealloc(ptr.cast(), layout);
            (keys, ends)
        }
    }
}

#[derive(Clone)]
struct GroupedDepsMulti {
    elements: Vec<SkyKey>,
    /// End offset of each group in `elements`. `None` means every element is its own singleton
    /// group (the common case for single-key `get_value` calls), avoiding any extra allocation.
    group_ends: Option<Vec<u32>>,
}

/// [`GroupedDeps`], taken apart.
enum Owned {
    Empty,
    Single(SkyKey),
    Multi(Box<GroupedDepsMulti>),
}

impl Default for GroupedDeps {
    fn default() -> Self {
        GroupedDeps::from_owned(false, Owned::Empty)
    }
}

impl Clone for GroupedDeps {
    fn clone(&self) -> Self {
        let with_hash_set = self.is_with_hash_set();
        match self.kind() {
            EMPTY => GroupedDeps::from_owned(with_hash_set, Owned::Empty),
            SINGLE => {
                GroupedDeps::from_owned(with_hash_set, Owned::Single(self.as_slice()[0].clone()))
            }
            PACKED => {
                let ptr = PackedHeader::allocate(
                    self.as_slice().to_vec(),
                    self.group_ends().unwrap_or_default(),
                );
                GroupedDeps::tagged(ptr.as_ptr().cast(), PACKED, with_hash_set)
            }
            _ => {
                // SAFETY: the kind is `MULTI`, whose pointer is this box's.
                let multi = unsafe { &*self.untagged().cast::<GroupedDepsMulti>() };
                GroupedDeps::from_owned(with_hash_set, Owned::Multi(Box::new(multi.clone())))
            }
        }
    }
}

impl Drop for GroupedDeps {
    fn drop(&mut self) {
        drop(self.take());
    }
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
        GroupedDeps::from_owned(true, Owned::Empty)
    }

    /// `this instanceof GroupedDeps.WithHashSet`.
    pub fn is_with_hash_set(&self) -> bool {
        self.0.addr().get() & WITH_HASH_SET != 0
    }

    fn tagged(ptr: *mut (), kind: usize, with_hash_set: bool) -> GroupedDeps {
        let tags = kind | if with_hash_set { WITH_HASH_SET } else { 0 };
        GroupedDeps(NonNull::new(ptr.map_addr(|a| a | tags)).expect("only `EMPTY` has no pointer"))
    }

    fn from_owned(with_hash_set: bool, deps: Owned) -> GroupedDeps {
        let (ptr, kind) = match deps {
            Owned::Empty => (std::ptr::null_mut(), EMPTY),
            // SAFETY: a key is one word, the pointer to its allocation (asserted above).
            Owned::Single(key) if !with_hash_set => (
                unsafe { std::mem::transmute::<SkyKey, *mut ()>(key) },
                SINGLE,
            ),
            Owned::Single(key) => {
                let m = Box::new(GroupedDepsMulti {
                    elements: vec![key],
                    group_ends: None,
                });
                (Box::into_raw(m).cast(), MULTI)
            }
            Owned::Multi(m) => (Box::into_raw(m).cast(), MULTI),
        };
        GroupedDeps::tagged(ptr, kind, with_hash_set)
    }

    fn kind(&self) -> usize {
        self.0.addr().get() & KIND
    }

    fn untagged(&self) -> *mut () {
        self.0.as_ptr().map_addr(|a| a & !TAGS)
    }

    /// The deps, leaving none (and the class `GroupedDeps`).
    fn take(&mut self) -> Owned {
        let (kind, ptr) = (self.kind(), self.untagged());
        self.0 = NonNull::new(std::ptr::without_provenance_mut(EMPTY)).expect("not zero");
        // SAFETY: the kind tells what `from_owned` or `compress` took the pointer from; `self`
        // does not own it any more.
        unsafe {
            match kind {
                EMPTY => Owned::Empty,
                SINGLE => Owned::Single(std::mem::transmute::<*mut (), SkyKey>(ptr)),
                PACKED => {
                    let (elements, ends) = PackedHeader::take(ptr.cast());
                    Owned::Multi(Box::new(GroupedDepsMulti {
                        elements,
                        group_ends: (!ends.is_empty()).then_some(ends),
                    }))
                }
                _ => Owned::Multi(Box::from_raw(ptr.cast())),
            }
        }
    }

    fn as_slice(&self) -> &[SkyKey] {
        let ptr = self.untagged();
        match self.kind() {
            EMPTY => &[],
            // SAFETY: without a tag the word is the `SkyKey` that `from_owned` was given.
            SINGLE => std::slice::from_ref(unsafe { &*std::ptr::from_ref(&self.0).cast() }),
            // SAFETY: the kind tells what the pointer is; `self` owns it.
            PACKED => unsafe { PackedHeader::parts(ptr.cast()).0 },
            _ => unsafe { &(*ptr.cast::<GroupedDepsMulti>()).elements },
        }
    }

    /// The end offset of each group in the keys, unless every key is its own group.
    fn group_ends(&self) -> Option<&[u32]> {
        let ptr = self.untagged();
        match self.kind() {
            EMPTY | SINGLE => None,
            // SAFETY: the kind tells what the pointer is; `self` owns it.
            PACKED => Some(unsafe { PackedHeader::parts(ptr.cast()).1 }).filter(|e| !e.is_empty()),
            _ => unsafe { (*ptr.cast::<GroupedDepsMulti>()).group_ends.as_deref() },
        }
    }

    fn ensure_multi(&mut self) -> &mut GroupedDepsMulti {
        if self.kind() != MULTI {
            let with_hash_set = self.is_with_hash_set();
            let multi = match self.take() {
                Owned::Multi(m) => m,
                Owned::Empty => Box::new(GroupedDepsMulti {
                    elements: Vec::new(),
                    group_ends: None,
                }),
                Owned::Single(key) => Box::new(GroupedDepsMulti {
                    elements: vec![key],
                    group_ends: None,
                }),
            };
            *self = GroupedDeps::from_owned(with_hash_set, Owned::Multi(multi));
        }
        // SAFETY: the kind is `MULTI`, whose pointer is this box's; `self` is borrowed mutably.
        unsafe { &mut *self.untagged().cast() }
    }

    /// Shrinks the storage to its exact size when the node becomes done.
    ///
    /// PORT: Java returns a compressed object (a lone key, or the array) that replaces the list;
    /// here the list becomes one allocation of the keys and the group ends (no deps and one dep
    /// have none), with the same groups (performance, d52c52e1).
    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:348 GroupedDeps.compress
    pub fn compress(&mut self) {
        if self.kind() == PACKED {
            return;
        }
        // Java's compressed form is not a `GroupedDeps`, nor a `WithHashSet`.
        *self = match self.take() {
            Owned::Multi(mut m) => match m.elements.len() {
                0 => GroupedDeps::from_owned(false, Owned::Empty),
                1 => {
                    let only = m.elements.pop().expect("len == 1");
                    GroupedDeps::from_owned(false, Owned::Single(only))
                }
                _ => {
                    let ends = m.group_ends.unwrap_or_default();
                    let ptr = PackedHeader::allocate(m.elements, &ends);
                    GroupedDeps::tagged(ptr.as_ptr().cast(), PACKED, false)
                }
            },
            deps => GroupedDeps::from_owned(false, deps),
        };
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
            m.group_ends = Some(ends);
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
        if self.kind() == EMPTY {
            *self = GroupedDeps::from_owned(self.is_with_hash_set(), Owned::Single(key));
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
        match self.group_ends() {
            None => &self.as_slice()[i..i + 1],
            Some(ends) => {
                let start = if i == 0 { 0 } else { ends[i - 1] as usize };
                &self.as_slice()[start..ends[i] as usize]
            }
        }
    }

    /// Returns the number of dependency groups.
    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:238 GroupedDeps.numGroups
    pub fn num_groups(&self) -> usize {
        match self.group_ends() {
            None => self.as_slice().len(),
            Some(ends) => ends.len(),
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
