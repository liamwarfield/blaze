//! Port of the parts of `GroupedDeps` a non-incremental evaluator needs.

use crate::SkyKey;
use crate::key_or_list::{KeyOrList, LIST};
use blaze_util::check_argument;
use blaze_util::compact::Compact;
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
///
/// Four bytes (a graph holds millions): `None` for no deps; one dep; a [`PackedDeps`] after
/// [`GroupedDeps::compress`]; or [`GrowingDeps`], which a `WithHashSet` always is.
pub struct GroupedDeps(Option<KeyOrList>);

/// The forms of [`GroupedDeps`].
enum Deps<'a> {
    Empty,
    Single(&'a SkyKey),
    /// The keys and the group ends.
    Packed(&'a [SkyKey], GroupEnds<'a>),
    /// Deps that can still grow.
    Growing(&'a GrowingDeps),
}

const _: () = assert!(size_of::<GroupedDeps>() == 4);

// SAFETY: owns `SkyKey`s and offsets, which are `Send` and `Sync`.
unsafe impl Send for GroupedDeps {}
unsafe impl Sync for GroupedDeps {}

/// Beside [`LIST`] in the first word: the object is a [`GrowingDeps`], not a [`PackedDeps`].
const GROWING: u32 = 1 << 30;
/// Beside [`LIST`] in the first word: the object is a [`PackedDeps`] of the small form.
const SMALL: u32 = 1 << 29;
/// The most keys of a small list.
const SMALL_MAX: usize = u8::MAX as usize;

/// The head of a compressed list, followed by its keys and then the end offset of each group; no
/// offsets means every key is its own singleton group.
///
/// Nearly every list is small ([`SMALL`], at most [`SMALL_MAX`] keys): the low byte of the first
/// word is the number of keys, the next one the number of offsets, and an offset is a `u8`. In a
/// large list the first word has the number of keys, a second word the number of offsets, and an
/// offset is a `u32`.
#[repr(transparent)]
struct PackedDeps(u32);

/// Where the parts of a [`PackedDeps`] are.
struct PackedLayout {
    layout: Layout,
    small: bool,
    len: usize,
    group_ends: usize,
    keys_offset: usize,
    ends_offset: usize,
}

/// The end offset of each group of a list.
#[derive(Clone, Copy)]
enum GroupEnds<'a> {
    Bytes(&'a [u8]),
    Words(&'a [u32]),
}

impl GroupEnds<'_> {
    fn len(self) -> usize {
        match self {
            GroupEnds::Bytes(ends) => ends.len(),
            GroupEnds::Words(ends) => ends.len(),
        }
    }

    fn get(self, i: usize) -> usize {
        match self {
            GroupEnds::Bytes(ends) => usize::from(ends[i]),
            GroupEnds::Words(ends) => ends[i] as usize,
        }
    }

    fn to_vec(self) -> Vec<u32> {
        match self {
            GroupEnds::Bytes(ends) => ends.iter().map(|&end| u32::from(end)).collect(),
            GroupEnds::Words(ends) => ends.to_vec(),
        }
    }
}

impl PackedDeps {
    fn layout(len: usize, group_ends: usize) -> PackedLayout {
        let small = len <= SMALL_MAX;
        let head = Layout::array::<u32>(if small { 1 } else { 2 }).expect("two words");
        let keys = Layout::array::<SkyKey>(len).expect("deps layout overflow");
        let ends = if small {
            Layout::array::<u8>(group_ends)
        } else {
            Layout::array::<u32>(group_ends)
        };
        let ends = ends.expect("deps layout overflow");
        let (layout, keys_offset) = head.extend(keys).expect("deps layout overflow");
        let (layout, ends_offset) = layout.extend(ends).expect("deps layout overflow");
        PackedLayout {
            layout,
            small,
            len,
            group_ends,
            keys_offset,
            ends_offset,
        }
    }

    /// The layout of the list at `ptr`.
    ///
    /// # Safety
    /// `ptr` came from `allocate` and is alive.
    unsafe fn layout_of(ptr: *const PackedDeps) -> PackedLayout {
        // SAFETY: the caller's; a large list has a second word.
        unsafe {
            let word = ptr.cast::<u32>().read();
            if word & SMALL != 0 {
                Self::layout((word & 0xff) as usize, (word >> 8 & 0xff) as usize)
            } else {
                let ends = ptr.cast::<u32>().add(1).read();
                Self::layout((word & !LIST) as usize, ends as usize)
            }
        }
    }

    /// One allocation with these keys and group ends (offsets in the keys, one per group).
    fn allocate(keys: Vec<SkyKey>, group_ends: &[u32]) -> NonNull<PackedDeps> {
        assert!(keys.len() < SMALL as usize, "fewer than 2^29 deps");
        assert!(group_ends.len() <= keys.len(), "a group has a key");
        let parts = Self::layout(keys.len(), group_ends.len());
        let (len, ends) = (keys.len() as u32, group_ends.len() as u32);
        // SAFETY: the layout has one word at least, and two in a large list; the keys and the ends
        // are written inside it at the offsets `layout` gives.
        unsafe {
            let raw = alloc(parts.layout);
            let Some(ptr) = NonNull::new(raw.cast::<PackedDeps>()) else {
                handle_alloc_error(parts.layout);
            };
            let slots = raw.add(parts.keys_offset).cast::<SkyKey>();
            for (i, key) in keys.into_iter().enumerate() {
                slots.add(i).write(key);
            }
            let slots = raw.add(parts.ends_offset);
            if parts.small {
                raw.cast::<u32>().write(LIST | SMALL | ends << 8 | len);
                for (i, &end) in group_ends.iter().enumerate() {
                    slots
                        .add(i)
                        .write(u8::try_from(end).expect("an offset in the keys"));
                }
            } else {
                raw.cast::<u32>().write(LIST | len);
                raw.cast::<u32>().add(1).write(ends);
                std::ptr::copy_nonoverlapping(
                    group_ends.as_ptr(),
                    slots.cast::<u32>(),
                    group_ends.len(),
                );
            }
            ptr
        }
    }

    /// The keys and the group ends of the list at `ptr`.
    ///
    /// # Safety
    /// `ptr` came from `allocate` and lives for `'a`.
    unsafe fn parts<'a>(ptr: *const PackedDeps) -> (&'a [SkyKey], GroupEnds<'a>) {
        // SAFETY: the caller's; the offsets are those of `allocate`.
        unsafe {
            let parts = Self::layout_of(ptr);
            let raw = ptr.cast::<u8>();
            let ends = raw.add(parts.ends_offset);
            (
                std::slice::from_raw_parts(raw.add(parts.keys_offset).cast(), parts.len),
                if parts.small {
                    GroupEnds::Bytes(std::slice::from_raw_parts(ends, parts.group_ends))
                } else {
                    GroupEnds::Words(std::slice::from_raw_parts(ends.cast(), parts.group_ends))
                },
            )
        }
    }

    /// Frees the list and gives its keys and group ends.
    ///
    /// # Safety
    /// `ptr` came from `allocate` and is not used again.
    unsafe fn take(ptr: *mut PackedDeps) -> (Vec<SkyKey>, Vec<u32>) {
        // SAFETY: the caller's; the keys are moved out once, then the memory is freed.
        unsafe {
            let layout = Self::layout_of(ptr).layout;
            let (keys, ends) = Self::parts(ptr);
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
#[repr(C)]
struct GrowingDeps {
    /// The bits [`LIST`] and [`GROWING`].
    bits: u32,
    with_hash_set: bool,
    elements: Vec<SkyKey>,
    /// End offset of each group in `elements`. `None` means every element is its own singleton
    /// group (the common case for single-key `get_value` calls), avoiding any extra allocation.
    group_ends: Option<Vec<u32>>,
}

impl GrowingDeps {
    fn new(
        with_hash_set: bool,
        elements: Vec<SkyKey>,
        group_ends: Option<Vec<u32>>,
    ) -> GrowingDeps {
        GrowingDeps {
            bits: LIST | GROWING,
            with_hash_set,
            elements,
            group_ends,
        }
    }
}

impl Default for GroupedDeps {
    fn default() -> Self {
        GroupedDeps(None)
    }
}

impl Clone for GroupedDeps {
    fn clone(&self) -> Self {
        match self.view() {
            Deps::Empty => GroupedDeps(None),
            Deps::Single(key) => GroupedDeps::of_key(key.clone()),
            Deps::Packed(keys, group_ends) => {
                GroupedDeps::packed(keys.to_vec(), &group_ends.to_vec())
            }
            Deps::Growing(deps) => GroupedDeps::of_growing(deps.clone()),
        }
    }
}

impl Drop for GroupedDeps {
    fn drop(&mut self) {
        if matches!(self.view(), Deps::Single(_)) {
            let key = self.0.take().expect("a key");
            // SAFETY: a key, not a list.
            drop(unsafe { key.into_key() });
        } else if self.0.is_some() {
            drop(self.take());
        }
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

    fn of_key(key: SkyKey) -> GroupedDeps {
        GroupedDeps(Some(KeyOrList::of_key(key)))
    }

    fn packed(keys: Vec<SkyKey>, group_ends: &[u32]) -> GroupedDeps {
        let list = Compact::new(PackedDeps::allocate(keys, group_ends));
        // SAFETY: the first word of the list has the bit.
        GroupedDeps(Some(unsafe { KeyOrList::of_list(list) }))
    }

    fn of_growing(deps: GrowingDeps) -> GroupedDeps {
        let list = Compact::new(NonNull::from(Box::leak(Box::new(deps))));
        // SAFETY: the first word of the deps has the bit.
        GroupedDeps(Some(unsafe { KeyOrList::of_list(list) }))
    }

    fn view(&self) -> Deps<'_> {
        let Some(deps) = &self.0 else {
            return Deps::Empty;
        };
        if let Some(key) = deps.key() {
            return Deps::Single(key);
        }
        // SAFETY: a list, of the type that its first word says; this value keeps it.
        unsafe {
            if deps.first_word() & GROWING != 0 {
                Deps::Growing(deps.list::<GrowingDeps>().get().as_ref())
            } else {
                let list = deps.list::<PackedDeps>().get().as_ptr();
                let (keys, group_ends) = PackedDeps::parts(list);
                Deps::Packed(keys, group_ends)
            }
        }
    }

    /// `new GroupedDeps.WithHashSet()`.
    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:531 GroupedDeps.WithHashSet
    pub fn with_hash_set() -> Self {
        GroupedDeps::of_growing(GrowingDeps::new(true, Vec::new(), None))
    }

    /// `this instanceof GroupedDeps.WithHashSet`.
    pub fn is_with_hash_set(&self) -> bool {
        matches!(self.view(), Deps::Growing(deps) if deps.with_hash_set)
    }

    fn as_slice(&self) -> &[SkyKey] {
        match self.view() {
            Deps::Empty => &[],
            Deps::Single(key) => std::slice::from_ref(key),
            Deps::Packed(keys, _) => keys,
            Deps::Growing(deps) => &deps.elements,
        }
    }

    /// The end offset of each group in the keys, unless every key is its own group.
    fn group_ends(&self) -> Option<GroupEnds<'_>> {
        match self.view() {
            Deps::Empty | Deps::Single(_) => None,
            Deps::Packed(_, ends) => Some(ends).filter(|ends| ends.len() != 0),
            Deps::Growing(deps) => deps.group_ends.as_deref().map(GroupEnds::Words),
        }
    }

    /// The deps, leaving none, as a list that can grow.
    fn take(&mut self) -> GrowingDeps {
        let Some(deps) = self.0.take() else {
            return GrowingDeps::new(false, Vec::new(), None);
        };
        let word = deps.first_word();
        // SAFETY: the first word tells the type, as in `view`; the object is given up once, here.
        unsafe {
            if word & LIST == 0 {
                GrowingDeps::new(false, vec![deps.into_key()], None)
            } else if word & GROWING != 0 {
                let list = deps.list::<GrowingDeps>();
                let growing = Box::from_raw(list.get().as_ptr());
                list.release();
                *growing
            } else {
                let list = deps.list::<PackedDeps>();
                let raw = list.get().as_ptr();
                list.release();
                let (elements, ends) = PackedDeps::take(raw);
                GrowingDeps::new(false, elements, (!ends.is_empty()).then_some(ends))
            }
        }
    }

    fn growing(&mut self) -> &mut GrowingDeps {
        if !matches!(self.view(), Deps::Growing(_)) {
            *self = GroupedDeps::of_growing(self.take());
        }
        let deps = self.0.as_ref().expect("set above");
        // SAFETY: a list that can grow; this value owns it and is borrowed mutably.
        unsafe { deps.list::<GrowingDeps>().get().as_mut() }
    }

    /// Shrinks the storage to its exact size when the node becomes done.
    ///
    /// PORT: Java returns a compressed object (a lone key, or the array) that replaces the list;
    /// here the list becomes one allocation of the keys and the group ends (no deps and one dep
    /// have none), with the same groups (performance, d52c52e1).
    // Java: com/google/devtools/build/skyframe/GroupedDeps.java:348 GroupedDeps.compress
    pub fn compress(&mut self) {
        if !matches!(self.view(), Deps::Growing(_)) {
            return;
        }
        // Java's compressed form is not a `GroupedDeps`, nor a `WithHashSet`.
        let mut deps = self.take();
        *self = match deps.elements.len() {
            0 => GroupedDeps(None),
            1 => GroupedDeps::of_key(deps.elements.pop().expect("len == 1")),
            _ => GroupedDeps::packed(deps.elements, &deps.group_ends.unwrap_or_default()),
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
        let m = self.growing();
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
        if self.0.is_none() {
            *self = GroupedDeps::of_key(key);
            return;
        }
        let m = self.growing();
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
                let start = if i == 0 { 0 } else { ends.get(i - 1) };
                &self.as_slice()[start..ends.get(i)]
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
