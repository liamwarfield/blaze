//! Port of `IncrementalInMemoryNodeEntry`.

use crate::SkyKey;
use crate::abstract_in_memory_node_entry::{
    AbstractInMemoryNodeEntry, AbstractInMemoryNodeEntryFields, Nullable,
};
use crate::dirty_building_state::DirtyBuildingState;
use crate::grouped_deps::GroupedDeps;
use crate::key_or_list::{KeyOrList, LIST};
use crate::node_entry::{DependencyState, DirtyType, MarkedDirtyResult, NodeValueAndRdepsToSignal};
use crate::reverse_deps_utility::{KeyToConsolidate, Op, ReverseDepsUtility};
use crate::value_with_metadata::ValueWithMetadata;
use crate::version::{NodeVersion, Version};
use blaze_util::check_state;
use blaze_util::compact::{Compact, CompactBox};
use indexmap::IndexSet;
use std::alloc::{Layout, alloc, dealloc, handle_alloc_error, realloc};
use std::collections::HashSet;
use std::fmt;
use std::mem::ManuallyDrop;
use std::ptr::NonNull;

/// Compact inline-0/1 reverse dependency storage: nothing, a single key or a [`ReverseDepList`].
///
/// PORT: no Java counterpart as a type (performance, 43a077f9). Java's `reverseDeps` field is an
/// `Object` that `ReverseDepsUtility` reads as nothing, a bare `SkyKey` or a list; these are the
/// three cases. The keys and their order are Java's.
pub(crate) struct ReverseDeps(Option<KeyOrList>);

/// Owns a [`ReverseDepList`].
struct ReverseDepListRef(Compact<ReverseDepList>);

/// The head of a list of reverse deps, in one allocation with room for `capacity` keys after it,
/// the first `len` of them written.
#[repr(C)]
struct ReverseDepList {
    /// The number of keys, and the bit [`LIST`] (but not [`DELAYED`]).
    len_and_bit: u32,
    capacity: u32,
}

const _: () =
    assert!(size_of::<ReverseDeps>() == 4 && align_of::<ReverseDepList>() == align_of::<SkyKey>());

// SAFETY: it owns `SkyKey`s, which are `Send` and `Sync`.
unsafe impl Send for ReverseDeps {}
unsafe impl Sync for ReverseDeps {}

impl ReverseDepList {
    fn len(&self) -> usize {
        (self.len_and_bit & !LIST) as usize
    }

    fn layout(capacity: usize) -> Layout {
        let keys = Layout::array::<SkyKey>(capacity).expect("reverse deps layout overflow");
        let head = Layout::new::<ReverseDepList>();
        // The head's alignment is a key's: no space between them.
        head.extend(keys).expect("reverse deps layout overflow").0
    }

    /// The capacity after a full `capacity`: that of the allocator's next size class (four to
    /// each power of two, in steps of 16 bytes at least), as a graph has a million lists and what
    /// they do not use adds up. The head takes the place of two keys.
    fn grown(capacity: u32) -> u32 {
        let words = capacity.checked_add(3).filter(|&n| n < DELAYED);
        let words = words.expect("fewer than 2^30 reverse deps");
        let step = (words.next_power_of_two() / 8).max(4);
        words.next_multiple_of(step) - 2
    }

    /// The first key.
    ///
    /// # Safety
    /// `list` is an allocation of `layout`.
    unsafe fn keys(list: *mut ReverseDepList) -> *mut SkyKey {
        // SAFETY: the keys follow the head (see `layout`).
        unsafe { list.add(1).cast() }
    }
}

impl ReverseDepListRef {
    /// A list of `keys` with room for `capacity` of them (`keys.len()` at least).
    fn new(keys: Vec<SkyKey>, capacity: usize) -> ReverseDepListRef {
        assert!(keys.len() <= capacity && capacity < DELAYED as usize);
        let layout = ReverseDepList::layout(capacity);
        // SAFETY: the layout holds the head and the keys.
        unsafe {
            let Some(list) = NonNull::new(alloc(layout).cast::<ReverseDepList>()) else {
                handle_alloc_error(layout);
            };
            list.write(ReverseDepList {
                len_and_bit: keys.len() as u32 | LIST,
                capacity: capacity as u32,
            });
            for (i, key) in keys.into_iter().enumerate() {
                ReverseDepList::keys(list.as_ptr()).add(i).write(key);
            }
            ReverseDepListRef(Compact::new(list))
        }
    }

    fn push(&mut self, key: SkyKey) {
        let mut list = self.0.get().as_ptr();
        // SAFETY: this value owns the list and is borrowed mutably; `len < capacity` after the
        // reallocation, so the key is written inside the allocation.
        unsafe {
            let (len, capacity) = ((*list).len(), (*list).capacity);
            if len == capacity as usize {
                let grown = ReverseDepList::grown(capacity);
                let layout = ReverseDepList::layout(grown as usize);
                self.0.release();
                let Some(moved) = NonNull::new(
                    realloc(
                        list.cast(),
                        ReverseDepList::layout(capacity as usize),
                        layout.size(),
                    )
                    .cast::<ReverseDepList>(),
                ) else {
                    handle_alloc_error(layout);
                };
                self.0 = Compact::new(moved);
                list = moved.as_ptr();
                (*list).capacity = grown;
            }
            ReverseDepList::keys(list).add(len).write(key);
            (*list).len_and_bit += 1;
        }
    }
}

impl Drop for ReverseDepListRef {
    fn drop(&mut self) {
        let list = self.0.get().as_ptr();
        // SAFETY: this value owns the list and its first `len` keys.
        unsafe {
            self.0.release();
            let (len, capacity) = ((*list).len(), (*list).capacity as usize);
            std::ptr::slice_from_raw_parts_mut(ReverseDepList::keys(list), len).drop_in_place();
            dealloc(list.cast(), ReverseDepList::layout(capacity));
        }
    }
}

impl ReverseDeps {
    pub(crate) const EMPTY: ReverseDeps = ReverseDeps(None);

    /// The list, if it is one; the field keeps it.
    fn list(&self) -> Option<ManuallyDrop<ReverseDepListRef>> {
        let list = self.0.as_ref().filter(|deps| deps.key().is_none())?;
        // SAFETY: a list, and `of_list` makes them of this type only.
        Some(ManuallyDrop::new(ReverseDepListRef(unsafe { list.list() })))
    }

    fn of_list(list: ReverseDepListRef) -> ReverseDeps {
        let list = ManuallyDrop::new(list);
        // SAFETY: the first word of the list has the bit, and the field owns it from here.
        ReverseDeps(Some(unsafe { KeyOrList::of_list(list.0) }))
    }

    pub(crate) fn as_slice(&self) -> &[SkyKey] {
        match &self.0 {
            None => &[],
            Some(deps) => match deps.key() {
                Some(key) => std::slice::from_ref(key),
                None => {
                    // SAFETY: as `list`; the field keeps the list while it is borrowed.
                    let list = unsafe { deps.list::<ReverseDepList>() }.get().as_ptr();
                    unsafe { std::slice::from_raw_parts(ReverseDepList::keys(list), (*list).len()) }
                }
            },
        }
    }

    pub(crate) fn push(&mut self, key: SkyKey) {
        if let Some(mut list) = self.list() {
            list.push(key);
            // The list may have moved: the field gets its new place, and the old one is not
            // dropped.
            let moved = Self::of_list(ManuallyDrop::into_inner(list));
            std::mem::forget(std::mem::replace(self, moved));
            return;
        }
        *self = match self.0.take() {
            // SAFETY: not a list (above).
            Some(first) => Self::of_list(ReverseDepListRef::new(
                vec![unsafe { first.into_key() }, key],
                2,
            )),
            None => ReverseDeps(Some(KeyOrList::of_key(key))),
        };
    }

    pub(crate) fn from_vec(mut v: Vec<SkyKey>) -> ReverseDeps {
        match v.len() {
            0 => Self::EMPTY,
            1 => ReverseDeps(Some(KeyOrList::of_key(v.pop().expect("len == 1")))),
            n => Self::of_list(ReverseDepListRef::new(v, n)),
        }
    }
}

impl Drop for ReverseDeps {
    fn drop(&mut self) {
        if let Some(list) = self.list() {
            drop(ManuallyDrop::into_inner(list));
        } else if let Some(key) = self.0.take() {
            // SAFETY: not a list.
            drop(unsafe { key.into_key() });
        }
    }
}

/// Beside [`LIST`] in the first word: the object is [`DelayedOps`], not a [`ReverseDepList`].
const DELAYED: u32 = 1 << 30;

/// The reverse deps of an entry with the operations on them that wait to be consolidated.
#[repr(C)]
struct DelayedOps {
    /// The bits [`LIST`] and [`DELAYED`].
    bits: u32,
    reverse_deps: ReverseDeps,
    operations: Vec<KeyToConsolidate>,
}

/// Java's fields `reverseDeps` and `reverseDepsDataToConsolidate` in four bytes: the first
/// alone, or both in one object while there are operations.
///
/// PORT: no Java counterpart as a type (performance, 43a077f9): few done nodes have operations.
pub(crate) struct ReverseDepsAndOps(ReverseDeps);

const _: () = assert!(size_of::<ReverseDepsAndOps>() == 4);

impl ReverseDepsAndOps {
    fn delayed(&self) -> Option<NonNull<DelayedOps>> {
        let object = self.0.0.as_ref()?;
        const BITS: u32 = LIST | DELAYED;
        // SAFETY: the bits say that the object is of this type.
        (object.first_word() & BITS == BITS).then(|| unsafe { object.list() }.get())
    }

    pub(crate) fn reverse_deps(&self) -> &ReverseDeps {
        match self.delayed() {
            // SAFETY: this value owns the object and is borrowed.
            Some(delayed) => unsafe { &delayed.as_ref().reverse_deps },
            None => &self.0,
        }
    }

    pub(crate) fn reverse_deps_mut(&mut self) -> &mut ReverseDeps {
        match self.delayed() {
            // SAFETY: this value owns the object and is borrowed mutably.
            Some(mut delayed) => unsafe { &mut delayed.as_mut().reverse_deps },
            None => &mut self.0,
        }
    }

    pub(crate) fn operations(&self) -> Option<&Vec<KeyToConsolidate>> {
        // SAFETY: as `reverse_deps`.
        self.delayed()
            .map(|delayed| unsafe { &delayed.as_ref().operations })
    }

    pub(crate) fn operations_mut(&mut self) -> Option<&mut Vec<KeyToConsolidate>> {
        // SAFETY: as `reverse_deps_mut`.
        self.delayed()
            .map(|mut delayed| unsafe { &mut delayed.as_mut().operations })
    }

    pub(crate) fn take_operations(&mut self) -> Option<Vec<KeyToConsolidate>> {
        let delayed = self.delayed()?;
        let word = self.0.0.take().expect("an object");
        // SAFETY: the object came from a `Box` in `set_operations`, and the field gave it up.
        let delayed = unsafe {
            word.list::<DelayedOps>().release();
            *Box::from_raw(delayed.as_ptr())
        };
        self.0 = delayed.reverse_deps;
        Some(delayed.operations)
    }

    pub(crate) fn set_operations(&mut self, operations: Option<Vec<KeyToConsolidate>>) {
        drop(self.take_operations());
        if let Some(operations) = operations {
            let delayed = Box::new(DelayedOps {
                bits: LIST | DELAYED,
                reverse_deps: std::mem::replace(&mut self.0, ReverseDeps::EMPTY),
                operations,
            });
            let delayed = Compact::new(NonNull::from(Box::leak(delayed)));
            // SAFETY: the first word has the bit.
            self.0.0 = Some(unsafe { KeyOrList::of_list(delayed) });
        }
    }
}

impl Drop for ReverseDepsAndOps {
    fn drop(&mut self) {
        // What is left is a `ReverseDeps`, which drops itself.
        drop(self.take_operations());
    }
}

/// An `InMemoryNodeEntry` that `keepsEdges` for use in incremental evaluations.
// Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:32 IncrementalInMemoryNodeEntry
pub(crate) struct IncrementalInMemoryNodeEntry {
    pub(crate) base: AbstractInMemoryNodeEntryFields<DirtyBuildingState>,

    pub(crate) version: NodeVersion,

    /// This object represents the direct deps of the node, in groups if the `SkyFunction`
    /// requested them that way. It contains either the in-progress direct deps before the node
    /// is finished building, or the full direct deps after the node is done.
    ///
    /// It is initialized lazily in getTemporaryDirectDeps() to save a little memory.
    ///
    /// PORT: Java's `null` is the empty list here, which holds no memory either.
    direct_deps: GroupedDeps,

    /// This list stores the reverse dependencies of this node that have been declared so far.
    ///
    /// When an entry is being re-evaluated, this object stores the reverse deps from the previous
    /// evaluation. At the end of evaluation, the changed reverse dep operations from
    /// `reverseDepsDataToConsolidate` are merged in here.
    ///
    /// PORT: Java stores a single key unwrapped (memory format); [`ReverseDeps`] names the cases
    /// (empty, a single key, a list).
    ///
    /// `reverseDepsDataToConsolidate` is here too (`operations`). This list stores `KeyToConsolidate` operations. Created lazily to save memory.
    ///
    /// This list serves double duty. For a done node, when a reverse dep is removed, checked for
    /// presence, or possibly added, we store the mutation in this object instead of immediately
    /// doing the operation. That is because removals/checks in reverseDeps are O(N). Originally
    /// reverseDeps was a HashSet, but because of memory consumption we switched to a list.
    ///
    /// Internally, `ReverseDepsUtility` consolidates this data periodically, and when the set of
    /// reverse deps is requested. While this operation is not free, it can be done more
    /// effectively than trying to remove/check each dirty reverse dependency individually (O(N)
    /// each time).
    ///
    /// When the node entry is evaluating, this list serves to declare the reverse dep operations
    /// that have taken place on it during this evaluation. When evaluation finishes, this list
    /// will be merged into the existing reverse deps if any, but furthermore, this list will also
    /// be used to calculate the set of reverse deps to signal when this entry finishes
    /// evaluating. That is done by `ReverseDepsUtility.consolidateDataAndReturnNewElements`.
    pub(crate) reverse_deps: ReverseDepsAndOps,
}

impl AbstractInMemoryNodeEntry for IncrementalInMemoryNodeEntry {
    type D = DirtyBuildingState;

    fn base(&self) -> &AbstractInMemoryNodeEntryFields<DirtyBuildingState> {
        &self.base
    }

    fn base_mut(&mut self) -> &mut AbstractInMemoryNodeEntryFields<DirtyBuildingState> {
        &mut self.base
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:385 IncrementalInMemoryNodeEntry.getNumTemporaryDirectDeps
    fn get_num_temporary_direct_deps(&self) -> i32 {
        if self.direct_deps.is_empty() {
            return 0;
        }
        // Java: getTemporaryDirectDeps().numElements().
        check_state!(!self.is_done(), "temporary shouldn't be done: {:?}", self);
        self.direct_deps.num_elements() as i32
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:370 IncrementalInMemoryNodeEntry.getTemporaryDirectDeps
    fn get_temporary_direct_deps(&mut self) -> &mut GroupedDeps {
        check_state!(!self.is_done(), "temporary shouldn't be done: {:?}", self);
        if self.direct_deps.is_empty() && !self.direct_deps.is_with_hash_set() {
            // Initialize lazily, to save a little memory.
            self.direct_deps = self.new_grouped_deps();
        }
        &mut self.direct_deps
    }
}

impl IncrementalInMemoryNodeEntry {
    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:82 IncrementalInMemoryNodeEntry.<init>
    pub(crate) fn new(key: SkyKey) -> IncrementalInMemoryNodeEntry {
        IncrementalInMemoryNodeEntry {
            base: AbstractInMemoryNodeEntryFields::new(key),
            version: NodeVersion::from(Version::minimal()),
            direct_deps: GroupedDeps::new(),
            reverse_deps: ReverseDepsAndOps(ReverseDeps::EMPTY),
        }
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:87 IncrementalInMemoryNodeEntry.keepsEdges
    pub(crate) fn keeps_edges(&self) -> bool {
        true
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:92 IncrementalInMemoryNodeEntry.getDirectDeps
    pub(crate) fn get_direct_deps(&self) -> Vec<SkyKey> {
        self.get_compressed_direct_deps_for_done_entry()
            .get_all_elements_as_iterable()
            .cloned()
            .collect()
    }

    pub(crate) fn for_each_direct_dep(&self, f: &mut dyn FnMut(&SkyKey)) {
        for dep in self
            .get_compressed_direct_deps_for_done_entry()
            .get_all_elements_as_iterable()
        {
            f(dep);
        }
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:97 IncrementalInMemoryNodeEntry.hasAtLeastOneDep
    pub(crate) fn has_at_least_one_dep(&self) -> bool {
        !self.get_compressed_direct_deps_for_done_entry().is_empty()
    }

    /// PORT: returns the deps uncompressed (see `direct_deps`).
    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:102 IncrementalInMemoryNodeEntry.getCompressedDirectDepsForDoneEntry
    pub(crate) fn get_compressed_direct_deps_for_done_entry(&self) -> &GroupedDeps {
        check_state!(self.is_done(), "no deps until done. NodeEntry: {:?}", self);
        &self.direct_deps
    }

    /// Puts entry in "done" state, as checked by `isDone`. Subclasses that override one may need
    /// to override the other.
    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:113 IncrementalInMemoryNodeEntry.markDone
    fn mark_done(&mut self) {
        self.base.dirty_building_state = None;
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:117 IncrementalInMemoryNodeEntry.setStateFinishedAndReturnReverseDepsToSignal
    fn set_state_finished_and_return_reverse_deps_to_signal(&mut self) -> IndexSet<SkyKey> {
        let reverse_deps_to_signal =
            ReverseDepsUtility::consolidate_data_and_return_new_elements(self);
        // Java: directDeps = getTemporaryDirectDeps().compress().
        self.get_temporary_direct_deps().compress();
        self.mark_done();
        reverse_deps_to_signal
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:125 IncrementalInMemoryNodeEntry.getInProgressReverseDeps
    pub(crate) fn get_in_progress_reverse_deps(&self) -> IndexSet<SkyKey> {
        check_state!(!self.is_done(), "{:?}", self);
        ReverseDepsUtility::return_new_elements(self)
    }

    /// In this method it is crucial that `version` is set prior to `value` because although this
    /// method itself is synchronized, there are unsynchronized consumers of the version and the
    /// value.
    ///
    /// PORT: `max_transitive_source_version` is ignored, as in Java.
    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:139 IncrementalInMemoryNodeEntry.setValue
    pub(crate) fn set_value(
        &mut self,
        value: ValueWithMetadata,
        graph_version: Version,
        _max_transitive_source_version: Option<Version>,
    ) -> IndexSet<SkyKey> {
        check_state!(
            !self.has_unsignaled_deps(),
            "Has unsignaled deps (this={:?}, value={:?})",
            self,
            value
        );
        check_state!(
            self.version.last_changed().at_most(&graph_version)
                && self.version.last_evaluated().at_most(&graph_version),
            "Bad version (this={:?}, version={:?}, value={:?})",
            self,
            graph_version,
            value
        );

        let dirty_building_state = check_not_null!(self.base.dirty_building_state.as_ref());
        if dirty_building_state.unchanged_from_last_build(&self.base.key, &value) {
            // If the value is the same as before, just use the old value. Note that we don't use
            // the new value, because preserving == equality is even better than .equals()
            // equality.
            let last_changed = *self.version.last_changed();
            self.version = NodeVersion::of(last_changed, graph_version);
            self.base.value = dirty_building_state.get_last_build_value().cloned();
        } else {
            // If this is a new value, or it has changed since the last build, set the version to
            // the current graph version.
            self.version = NodeVersion::from(graph_version);
            self.base.value = Some(value);
        }
        self.set_state_finished_and_return_reverse_deps_to_signal()
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:167 IncrementalInMemoryNodeEntry.addReverseDepAndCheckIfDone
    pub(crate) fn add_reverse_dep_and_check_if_done(
        &mut self,
        reverse_dep: Option<SkyKey>,
    ) -> DependencyState {
        if reverse_dep.is_none() && self.is_done() {
            return DependencyState::Done;
        }

        let done = self.is_done();
        if !done && self.base.dirty_building_state.is_none() {
            self.base.dirty_building_state = Some(CompactBox::new(
                DirtyBuildingState::new_initial_building_state(),
            ));
        }
        if let Some(reverse_dep) = reverse_dep {
            if done {
                ReverseDepsUtility::add_reverse_dep(self, reverse_dep);
            } else {
                self.append_to_reverse_dep_operations(reverse_dep, Op::Add);
            }
        }
        if done {
            return DependencyState::Done;
        }
        let dirty_building_state = self.base.dirty_building_state.as_mut().expect("set above");
        if dirty_building_state.is_evaluating() {
            return DependencyState::AlreadyEvaluating;
        }
        dirty_building_state.start_evaluating();
        DependencyState::NeedsScheduling
    }

    /// Sets `reverseDeps`. Does not alter `reverseDepsDataToConsolidate`.
    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:196 IncrementalInMemoryNodeEntry.setReverseDepsForReverseDepsUtil
    pub(crate) fn set_reverse_deps_for_reverse_deps_util(&mut self, reverse_deps: Vec<SkyKey>) {
        *self.reverse_deps.reverse_deps_mut() = ReverseDeps::from_vec(reverse_deps);
    }

    /// Sets `reverseDepsDataToConsolidate`. Does not alter `reverseDeps`.
    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:201 IncrementalInMemoryNodeEntry.setReverseDepsDataToConsolidateForReverseDepsUtil
    pub(crate) fn set_reverse_deps_data_to_consolidate_for_reverse_deps_util(
        &mut self,
        data_to_consolidate: Option<Vec<KeyToConsolidate>>,
    ) {
        self.reverse_deps.set_operations(data_to_consolidate);
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:206 IncrementalInMemoryNodeEntry.getReverseDepsRawForReverseDepsUtil
    pub(crate) fn get_reverse_deps_raw_for_reverse_deps_util(&self) -> &[SkyKey] {
        self.reverse_deps.reverse_deps().as_slice()
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:210 IncrementalInMemoryNodeEntry.getReverseDepsDataToConsolidateForReverseDepsUtil
    pub(crate) fn get_reverse_deps_data_to_consolidate_for_reverse_deps_util(
        &self,
    ) -> Option<&Vec<KeyToConsolidate>> {
        self.reverse_deps.operations()
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:214 IncrementalInMemoryNodeEntry.appendToReverseDepOperations
    fn append_to_reverse_dep_operations(&mut self, reverse_dep: SkyKey, op: Op) {
        check_state!(
            !self.is_done(),
            "Don't append to done {:?} {:?} {:?}",
            self,
            reverse_dep,
            op
        );
        if self.reverse_deps.operations().is_none() {
            self.reverse_deps.set_operations(Some(Vec::new()));
        }
        check_state!(
            self.is_dirty() || op != Op::Check,
            "Not dirty check {:?} {:?}",
            self,
            reverse_dep
        );
        let key_to_consolidate = KeyToConsolidate::create(reverse_dep, op, self);
        self.reverse_deps
            .operations_mut()
            .expect("set above")
            .push(key_to_consolidate);
    }

    /// Takes back the last `CHECK` operation of `reverse_dep` on this in-flight entry, which that
    /// reverse dep's [`Self::check_if_done_for_dirty_reverse_dep`] appended: the reverse dep of
    /// the last build is again as if this evaluation had not registered it.
    ///
    /// PORT: no Java counterpart (blocking engine, review F-3 of 2026-12-04). Java registers a
    /// function's newly requested deps only once its run is over, and never those of a run that
    /// returns a `Reset` (AbstractParallelEvaluator.java:569-579); a deferred request
    /// (`Environment::lookup_deferring`) registers at once, and its registration is taken back.
    /// The operations of an in-flight entry are not consolidated before its commit, so the
    /// operation is still in the list. Returns false if there is none (the reverse dep found
    /// this entry done when it registered, and it was rewound since).
    pub(crate) fn take_back_check(&mut self, reverse_dep: &SkyKey) -> bool {
        check_state!(
            !self.is_done(),
            "Take back a CHECK on a done entry: {:?} {:?}",
            self,
            reverse_dep
        );
        let op_to_store_bare = ReverseDepsUtility::get_op_to_store_bare(self);
        let position = self.reverse_deps.operations().and_then(|ops| {
            ops.iter()
                .rposition(|op| op.key() == reverse_dep && op.op(op_to_store_bare) == Op::Check)
        });
        let Some(position) = position else {
            return false;
        };
        self.reverse_deps
            .operations_mut()
            .expect("found above")
            .remove(position);
        true
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:224 IncrementalInMemoryNodeEntry.checkIfDoneForDirtyReverseDep
    pub(crate) fn check_if_done_for_dirty_reverse_dep(
        &mut self,
        reverse_dep: SkyKey,
    ) -> DependencyState {
        if self.is_done() {
            return DependencyState::Done;
        }
        self.append_to_reverse_dep_operations(reverse_dep, Op::Check);
        self.add_reverse_dep_and_check_if_done(None)
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:234 IncrementalInMemoryNodeEntry.removeReverseDep
    pub(crate) fn remove_reverse_dep(&mut self, reverse_dep: SkyKey) {
        if self.is_done() {
            ReverseDepsUtility::remove_reverse_dep(self, reverse_dep);
        } else {
            // Removing a reverse dep from an in-flight node is rare -- it should only happen when
            // there is a cycle or this node is about to be cleaned from the graph.
            self.append_to_reverse_dep_operations(reverse_dep, Op::Remove);
        }
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:245 IncrementalInMemoryNodeEntry.removeReverseDepsFromDoneEntryDueToDeletion
    pub(crate) fn remove_reverse_deps_from_done_entry_due_to_deletion(
        &mut self,
        deleted_keys: &HashSet<SkyKey>,
    ) {
        check_state!(self.is_done(), "{:?}", self);
        ReverseDepsUtility::remove_reverse_deps_matching(self, deleted_keys);
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:251 IncrementalInMemoryNodeEntry.getReverseDepsForDoneEntry
    pub(crate) fn get_reverse_deps_for_done_entry(&mut self) -> Vec<SkyKey> {
        check_state!(self.is_done(), "Called on not done {:?}", self);
        ReverseDepsUtility::consolidate_and_get_reverse_deps(
            self, /* check_consistency= */ true,
        )
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:257 IncrementalInMemoryNodeEntry.getAllReverseDepsForNodeBeingDeleted
    pub(crate) fn get_all_reverse_deps_for_node_being_deleted(&mut self) -> Vec<SkyKey> {
        if !self.is_done() {
            // This consolidation loses information about pending reverse deps to signal, but that
            // is unimportant since this node is being deleted.
            ReverseDepsUtility::consolidate_data_and_return_new_elements(self);
        }
        ReverseDepsUtility::consolidate_and_get_reverse_deps(
            self, /* check_consistency= */ false,
        )
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:267 IncrementalInMemoryNodeEntry.signalDep
    pub(crate) fn signal_dep(
        &mut self,
        child_version: Version,
        child_for_debugging: Option<&SkyKey>,
    ) -> bool {
        check_state!(
            !self.is_done(),
            "Value must not be done in signalDep {:?} child={:?}",
            self,
            Nullable(child_for_debugging)
        );
        let dirty_building_state = check_not_null!(
            self.base.dirty_building_state.as_ref(),
            "{:?} {:?}",
            self,
            Nullable(child_for_debugging)
        );
        // Java: the first check of DirtyBuildingState.signalDep (see its PORT note).
        check_state!(
            dirty_building_state.is_evaluating(),
            "{:?} {:?}",
            self,
            Nullable(child_for_debugging)
        );
        let num_temporary_direct_deps = self.get_num_temporary_direct_deps();
        self.base
            .dirty_building_state
            .as_mut()
            .expect("checked above")
            .signal_dep(
                num_temporary_direct_deps,
                &self.version,
                &child_version,
                child_for_debugging,
            );
        !self.has_unsignaled_deps()
    }

    /// Creates a `DirtyBuildingState` for the case where this node is done and is being marked
    /// dirty.
    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:280 IncrementalInMemoryNodeEntry.createDirtyBuildingStateForDoneNode
    fn create_dirty_building_state_for_done_node(
        &self,
        dirty_type: DirtyType,
        direct_deps: GroupedDeps,
        value: ValueWithMetadata,
    ) -> DirtyBuildingState {
        DirtyBuildingState::new_incremental_building_state(dirty_type, direct_deps, value)
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:287 IncrementalInMemoryNodeEntry.markDirty
    pub(crate) fn mark_dirty(&mut self, dirty_type: DirtyType) -> Option<MarkedDirtyResult> {
        if self.is_done() {
            if dirty_type == DirtyType::Rewind && self.get_error_info().is_some() {
                return None; // Rewinding errors is no-op.
            }
            let direct_deps = self.get_compressed_direct_deps_for_done_entry().clone();
            check_state!(
                dirty_type != DirtyType::Dirty || !direct_deps.is_empty(),
                "{:?} is being marked dirty but has no children that could have dirtied it",
                self.get_key()
            );
            let value = self.base.value.take().expect("done");
            self.base.dirty_building_state = Some(CompactBox::new(
                self.create_dirty_building_state_for_done_node(dirty_type, direct_deps, value),
            ));
            // Java: value = null (taken above).
            self.direct_deps = GroupedDeps::new();
            if dirty_type == DirtyType::Rewind {
                // For rewinding, the reverse deps don't need to be included in the
                // MarkedDirtyResult, but they do need to be consolidated so that
                // ReverseDepsUtility considers only rdep operations that occur after the rewind
                // to be "new elements." This is important because only rdeps registered after the
                // rewind should be signalled when the rewound evaluation completes.
                ReverseDepsUtility::consolidate_data(self);
                return Some(MarkedDirtyResult::for_rewinding());
            }
            return Some(MarkedDirtyResult::with_reverse_deps(
                ReverseDepsUtility::consolidate_and_get_reverse_deps(
                    self, /* check_consistency= */ true,
                ),
            ));
        }

        // The caller may be simultaneously trying to mark this node dirty and changed, and the
        // dirty thread may have lost the race, but it is the caller's responsibility not to try to
        // mark this node changed twice. The end result of racing markers must be a changed node,
        // since one of the markers is trying to mark the node changed.
        check_state!(
            self.base.value.is_none(),
            "Value should have been reset already {:?}",
            self
        );
        match dirty_type {
            DirtyType::Change => {
                check_state!(
                    !self.is_changed(),
                    "Cannot mark node changed twice: {:?}",
                    self
                );
                check_not_null!(self.base.dirty_building_state.as_ref(), "{:?}", self);
                self.base
                    .dirty_building_state
                    .as_mut()
                    .expect("checked")
                    .mark_changed();
            }
            DirtyType::Dirty => {
                check_state!(
                    self.is_changed(),
                    "Cannot mark node dirty twice: {:?}",
                    self
                );
            }
            DirtyType::Rewind => {
                // Rewinding is legal at any time in the node's lifecycle, but is no-op when it is
                // not done.
            }
        }
        None
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:336 IncrementalInMemoryNodeEntry.markClean
    pub(crate) fn mark_clean(&mut self) -> NodeValueAndRdepsToSignal {
        let dirty_building_state =
            check_not_null!(self.base.dirty_building_state.as_ref(), "{:?}", self);
        let last_build_value = check_not_null!(dirty_building_state.get_last_build_value()).clone();
        self.base.value = Some(last_build_value);
        check_state!(!self.has_unsignaled_deps(), "{:?}", self);
        // Java evaluates the argument getTemporaryDirectDeps() (which creates the deps lazily)
        // before depsUnchangedFromLastBuild.
        self.get_temporary_direct_deps();
        let deps_unchanged = self
            .base
            .dirty_building_state
            .as_ref()
            .expect("checked above")
            .deps_unchanged_from_last_build(&self.direct_deps);
        check_state!(
            deps_unchanged,
            "Direct deps must be the same as those found last build for node to be marked clean: {:?}",
            self
        );
        check_state!(self.is_dirty(), "{:?}", self);
        check_state!(
            !self
                .base
                .dirty_building_state
                .as_ref()
                .expect("checked above")
                .is_changed(),
            "shouldn't be changed: {:?}",
            self
        );
        let r_deps_to_signal = self.set_state_finished_and_return_reverse_deps_to_signal();
        NodeValueAndRdepsToSignal::new(
            self.base.value.clone().expect("set above"),
            r_deps_to_signal,
        )
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:351 IncrementalInMemoryNodeEntry.getVersion
    pub(crate) fn get_version(&self) -> Version {
        *self.version.last_changed()
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:356 IncrementalInMemoryNodeEntry.getAllDirectDepsForIncompleteNode
    pub(crate) fn get_all_direct_deps_for_incomplete_node(&mut self) -> IndexSet<SkyKey> {
        check_state!(!self.is_done(), "{:?}", self);
        if self.base.dirty_building_state.is_none() {
            return IndexSet::new();
        }
        let mut result: IndexSet<SkyKey> = IndexSet::new();
        result.extend(
            self.get_temporary_direct_deps()
                .get_all_elements_as_iterable()
                .cloned(),
        );
        result.extend(
            self.base
                .dirty_building_state
                .as_mut()
                .expect("checked above")
                .get_all_remaining_dirty_direct_deps(/* preserve_position= */ false),
        );
        result.extend(self.get_reset_direct_deps());
        result
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:380 IncrementalInMemoryNodeEntry.forceRebuild
    pub(crate) fn force_rebuild(&mut self) {
        check_not_null!(self.base.dirty_building_state.as_ref(), "{:?}", self);
        let num_temporary_direct_deps = self.get_num_temporary_direct_deps();
        self.base
            .dirty_building_state
            .as_mut()
            .expect("checked above")
            .force_rebuild(num_temporary_direct_deps);
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:390 IncrementalInMemoryNodeEntry.resetEvaluationFromScratch
    pub(crate) fn reset_evaluation_from_scratch(&mut self) {
        check_state!(!self.has_unsignaled_deps(), "{:?}", self);

        let mut reset_deps: IndexSet<SkyKey> = self.get_reset_direct_deps(); // In case this isn't the first reset.
        reset_deps.extend(
            self.get_temporary_direct_deps()
                .get_all_elements_as_iterable()
                .cloned(),
        );

        let dirty_building_state = self
            .base
            .dirty_building_state
            .take()
            .expect("checked by getResetDirectDeps");
        self.base.dirty_building_state = Some(CompactBox::new(
            match CompactBox::into_inner(dirty_building_state).take_incremental_parts() {
                Some((last_build_direct_deps, last_build_value, dirty_direct_dep_index)) => {
                    DirtyBuildingState::new_reset_incremental_building_state(
                        last_build_direct_deps,
                        last_build_value,
                        dirty_direct_dep_index,
                        reset_deps,
                    )
                }
                None => DirtyBuildingState::new_reset_initial_building_state(reset_deps),
            },
        ));
        self.direct_deps = GroupedDeps::new();
    }

    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:414 IncrementalInMemoryNodeEntry.getResetDirectDeps
    pub(crate) fn get_reset_direct_deps(&self) -> IndexSet<SkyKey> {
        check_not_null!(self.base.dirty_building_state.as_ref(), "{:?}", self)
            .get_reset_direct_deps()
    }

    /// For Skyfocus only: clears out all direct dep edges of this node. It is not safe to call
    /// this otherwise.
    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:422 IncrementalInMemoryNodeEntry.clearDirectDepsForSkyfocus
    pub(crate) fn clear_direct_deps_for_skyfocus(&mut self) {
        check_state!(self.is_done(), "{:?}", self);
        // GroupedDeps.EMPTY_COMPRESSED
        self.direct_deps = GroupedDeps::new();
    }

    /// Flushes pending reverse dep operations, which potentially saves memory.
    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:429 IncrementalInMemoryNodeEntry.consolidateReverseDeps
    pub(crate) fn consolidate_reverse_deps(&mut self) {
        check_state!(self.is_done(), "{:?}", self);
        ReverseDepsUtility::consolidate_data(self);
    }
}

impl fmt::Debug for IncrementalInMemoryNodeEntry {
    // Java: com/google/devtools/build/skyframe/IncrementalInMemoryNodeEntry.java:436 IncrementalInMemoryNodeEntry.toStringHelper
    // Java: com/google/devtools/build/skyframe/AbstractInMemoryNodeEntry.java:258 AbstractInMemoryNodeEntry.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("IncrementalInMemoryNodeEntry{")?;
        self.fmt_to_string_helper_fields(f)?;
        write!(
            f,
            ", version={:?}, directDeps={:?}, reverseDeps={}}}",
            self.version,
            Nullable((self.is_done() || !self.direct_deps.is_empty()).then_some(&self.direct_deps)),
            ReverseDepsUtility::to_string(self)
        )
    }
}

#[cfg(test)]
mod reverse_deps_tests {
    use super::ReverseDeps;
    use crate::SkyKey;
    use crate::tests::in_memory_node_entry_test::key;

    #[test]
    fn the_forms_hold_their_keys_in_order_and_drop_them_once() {
        let keys: Vec<SkyKey> = ["a", "b", "c", "d"].map(key).into();
        for n in 0..=keys.len() {
            let mut pushed = ReverseDeps::EMPTY;
            keys[..n].iter().for_each(|k| pushed.push(k.clone()));
            let made = ReverseDeps::from_vec(keys[..n].to_vec());
            assert_eq!(pushed.as_slice(), &keys[..n]);
            assert_eq!(made.as_slice(), &keys[..n]);
            assert!(keys[..n].iter().all(|k| k.holders() == 3));
            drop((pushed, made));
            assert!(keys.iter().all(|k| k.holders() == 1));
        }
    }
}
