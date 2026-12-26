//! Port of `NestedSet.java`.

use blaze_util::FastHashSet as HashSet;
use std::alloc::{Layout, alloc, dealloc, handle_alloc_error};
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::marker::PhantomData;
use std::mem::{ManuallyDrop, MaybeUninit};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, Ordering, fence};
use std::sync::{Arc, LazyLock, Weak};

use blaze_util::compact::Compact;
use blaze_util::{check_argument, check_state};
use indexmap::IndexSet;
use parking_lot::Mutex;

use super::{NestedSetBuilder, Order};

#[repr(C)]
struct ThinChildrenHeader {
    refcount: AtomicU32,
    /// The number of entries. Up to [`MAX_INLINE`], it is the low [`LEN_BITS`] bits and the bits
    /// of the entries are above them; else [`BITS_FOLLOW`] is set.
    len_and_bits: u32,
}

const LEN_BITS: u32 = 5;
/// The most entries whose bits fit beside the length.
const MAX_INLINE: usize = 26;
/// The bits are words after the header.
const BITS_FOLLOW: u32 = 1 << 31;

const _: () = assert!(MAX_INLINE < 1 << LEN_BITS && MAX_INLINE as u32 + LEN_BITS == 31);

/// In the reference count of an array: see [`NestedSet::for_each_rare`].
const NONE_RARE: u32 = 1 << 31;

impl ThinChildrenHeader {
    fn len(&self) -> usize {
        let len = if self.len_and_bits & BITS_FOLLOW == 0 {
            self.len_and_bits & ((1 << LEN_BITS) - 1)
        } else {
            self.len_and_bits & !BITS_FOLLOW
        };
        len as usize
    }

    /// The number of words of bits after the header of an array of `len` entries.
    fn words(len: usize) -> usize {
        if len <= MAX_INLINE {
            0
        } else {
            len.div_ceil(32)
        }
    }
}

/// The entry of a [`ThinChildren`] or the single child of a set: an element or an array; which
/// one is stored beside it.
union Slot<E> {
    leaf: ManuallyDrop<E>,
    array: ManuallyDrop<ThinChildren<E>>,
}

/// Thin-pointer reference-counted slice of children: a header, one bit per entry that says
/// whether it is an array (in the header, if they are few), and the entries without a tag (4 bytes for an element that is a
/// compact pointer, where a [`Children`] has 8).
///
/// PORT: Java's `Object[]` tells the entries apart by their class.
pub(crate) struct ThinChildren<E> {
    ptr: Compact<ThinChildrenHeader>,
    _marker: PhantomData<(E, *const [Children<E>])>,
}

// SAFETY: Immutable once constructed; mirrors `Arc<[Children<E>]>`.
unsafe impl<E: Send + Sync> Send for ThinChildren<E> {}
unsafe impl<E: Send + Sync> Sync for ThinChildren<E> {}

impl<E> ThinChildren<E> {
    /// The layout of an array of `len` entries, the offset of its bits and that of its entries.
    fn layout_for(len: usize) -> (Layout, usize, usize) {
        let header = Layout::new::<ThinChildrenHeader>();
        let bits = Layout::array::<u32>(ThinChildrenHeader::words(len))
            .expect("NestedSet array layout overflow");
        let slots = Layout::array::<Slot<E>>(len).expect("NestedSet array layout overflow");
        let (layout, bits_offset) = header
            .extend(bits)
            .expect("NestedSet array layout overflow");
        let (layout, slots_offset) = layout
            .extend(slots)
            .expect("NestedSet array layout overflow");
        (layout.pad_to_align(), bits_offset, slots_offset)
    }

    fn from_vec(vec: Vec<Children<E>>) -> Self {
        let len = vec.len();
        let (layout, bits_offset, slots_offset) = Self::layout_for(len);
        // SAFETY: layout size >= size_of::<ThinChildrenHeader>() > 0.
        let raw = unsafe { alloc(layout) };
        if raw.is_null() {
            handle_alloc_error(layout);
        }
        // SAFETY: the header, the bits and the entries are inside the allocation (`layout_for`).
        unsafe {
            let words = ThinChildrenHeader::words(len);
            let mut inline = 0u32;
            let bits = if words == 0 {
                &raw mut inline
            } else {
                raw.add(bits_offset) as *mut u32
            };
            let slots = raw.add(slots_offset) as *mut Slot<E>;
            ptr::write_bytes(bits, 0, words.max(1));
            for (i, child) in vec.into_iter().enumerate() {
                let slot = match child {
                    Children::Leaf(e) => Slot {
                        leaf: ManuallyDrop::new(e),
                    },
                    Children::Array(a) => {
                        *bits.add(i / 32) |= 1 << (i % 32);
                        Slot {
                            array: ManuallyDrop::new(a),
                        }
                    }
                    Children::Empty => unreachable!("EMPTY_CHILDREN is never nested"),
                };
                ptr::write(slots.add(i), slot);
            }
            // Written last: a panic above leaks the allocation and frees nothing twice.
            ptr::write(
                raw as *mut ThinChildrenHeader,
                ThinChildrenHeader {
                    refcount: AtomicU32::new(1),
                    len_and_bits: if words == 0 {
                        len as u32 | inline << LEN_BITS
                    } else {
                        assert!(len < 1 << 31, "NestedSet array length overflow");
                        len as u32 | BITS_FOLLOW
                    },
                },
            );
            ThinChildren {
                ptr: Compact::new(NonNull::new_unchecked(raw as *mut ThinChildrenHeader)),
                _marker: PhantomData,
            }
        }
    }

    fn header(&self) -> &ThinChildrenHeader {
        // SAFETY: `ptr` points to a live header.
        unsafe { self.ptr.get().as_ref() }
    }

    pub(crate) fn len(&self) -> usize {
        self.header().len()
    }

    /// Whether entry `i` is an array.
    ///
    /// # Safety
    /// `i` is below the length and `bits` is the place of the words after this header.
    unsafe fn is_array(&self, bits: *const u32, i: usize) -> bool {
        let len_and_bits = self.header().len_and_bits;
        if len_and_bits & BITS_FOLLOW == 0 {
            len_and_bits >> LEN_BITS >> i & 1 == 1
        } else {
            // SAFETY: the caller's; `from_vec` wrote the words.
            unsafe { *bits.add(i / 32) >> (i % 32) & 1 == 1 }
        }
    }

    /// The entry at `i`, which must be below [`ThinChildren::len`].
    pub(crate) fn get(&self, i: usize) -> ChildrenRef<'_, E> {
        let len = self.len();
        assert!(i < len);
        let (_, bits_offset, slots_offset) = Self::layout_for(len);
        // SAFETY: `i` is in range; the bit tells which field the entry holds.
        unsafe {
            let raw = self.ptr.get().as_ptr() as *const u8;
            let slot = &*(raw.add(slots_offset) as *const Slot<E>).add(i);
            if self.is_array(raw.add(bits_offset).cast(), i) {
                ChildrenRef::Array(&slot.array)
            } else {
                ChildrenRef::Leaf(&slot.leaf)
            }
        }
    }

    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = ChildrenRef<'_, E>> {
        (0..self.len()).map(|i| self.get(i))
    }

    /// Whether [`ThinChildren::set_none_rare`] was called on this array.
    fn none_rare(&self) -> bool {
        self.header().refcount.load(Ordering::Relaxed) & NONE_RARE != 0
    }

    fn set_none_rare(&self) {
        self.header()
            .refcount
            .fetch_or(NONE_RARE, Ordering::Relaxed);
    }

    fn ptr_eq(&self, other: &Self) -> bool {
        self.ptr == other.ptr
    }

    fn identity(&self) -> usize {
        self.ptr.get().as_ptr() as usize
    }
}

impl<E> Clone for ThinChildren<E> {
    fn clone(&self) -> Self {
        let prev = self.header().refcount.fetch_add(1, Ordering::Relaxed);
        if prev & !NONE_RARE > NONE_RARE / 2 {
            std::process::abort();
        }
        ThinChildren {
            ptr: self.ptr,
            _marker: PhantomData,
        }
    }
}

impl<E> Drop for ThinChildren<E> {
    fn drop(&mut self) {
        if self.header().refcount.fetch_sub(1, Ordering::Release) & !NONE_RARE != 1 {
            return;
        }
        fence(Ordering::Acquire);
        unsafe {
            let raw = self.ptr.get().as_ptr() as *mut u8;
            let len = self.len();
            let (layout, bits_offset, slots_offset) = Self::layout_for(len);
            let bits = raw.add(bits_offset) as *const u32;
            let slots = raw.add(slots_offset) as *mut Slot<E>;
            for i in 0..len {
                let is_array = self.is_array(bits, i);
                drop((*slots.add(i)).take(is_array));
            }
            self.ptr.release();
            dealloc(raw, layout);
        }
    }
}

impl<E> Slot<E> {
    /// Moves out what the slot holds.
    ///
    /// # Safety
    /// `is_array` tells which field was written, and the slot is not used again.
    unsafe fn take(&mut self, is_array: bool) -> Children<E> {
        // SAFETY: the caller's.
        unsafe {
            if is_array {
                Children::Array(ManuallyDrop::take(&mut self.array))
            } else {
                Children::Leaf(ManuallyDrop::take(&mut self.leaf))
            }
        }
    }
}

/// A borrowed [`Children`]: the children of a set, or an entry of an array (never `Empty`).
pub(crate) enum ChildrenRef<'a, E> {
    Empty,
    Leaf(&'a E),
    Array(&'a ThinChildren<E>),
}

impl<E> Clone for ChildrenRef<'_, E> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E> Copy for ChildrenRef<'_, E> {}

impl<E: Clone> ChildrenRef<'_, E> {
    pub(crate) fn to_children(self) -> Children<E> {
        match self {
            ChildrenRef::Empty => Children::Empty,
            ChildrenRef::Leaf(e) => Children::Leaf(e.clone()),
            ChildrenRef::Array(a) => Children::Array(ThinChildren::clone(a)),
        }
    }
}

/// The physical representation of a NestedSet graph node (Java: the `Object children` field).
///
/// Java stores either `EMPTY_CHILDREN` (the shared empty `Object[]`), a single element, or an
/// `Object[]` whose entries are elements or nested `Object[]`s. Array identity (`==`) is
/// significant; here it is the identity of the `ThinChildren` allocation.
pub(crate) enum Children<E> {
    /// Java: `NestedSet.EMPTY_CHILDREN`. Only ever the top-level children of an empty set.
    Empty,
    /// A single element (a leaf of the graph).
    Leaf(E),
    /// Java: `Object[]` (a non-leaf node).
    Array(ThinChildren<E>),
}

impl<E: Clone> Clone for Children<E> {
    fn clone(&self) -> Self {
        match self {
            Children::Empty => Children::Empty,
            Children::Leaf(e) => Children::Leaf(e.clone()),
            Children::Array(a) => Children::Array(ThinChildren::clone(a)),
        }
    }
}

pub(crate) fn array_identity<E>(a: &ThinChildren<E>) -> usize {
    a.identity()
}

impl<E> Children<E> {
    pub(crate) fn as_ref(&self) -> ChildrenRef<'_, E> {
        match self {
            Children::Empty => ChildrenRef::Empty,
            Children::Leaf(e) => ChildrenRef::Leaf(e),
            Children::Array(a) => ChildrenRef::Array(a),
        }
    }
}

/// Java `Object.equals` on a children value: elements by `equals`, arrays by identity, and the
/// unique `EMPTY_CHILDREN` equal only to itself.
impl<E: PartialEq> PartialEq for ChildrenRef<'_, E> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (ChildrenRef::Empty, ChildrenRef::Empty) => true,
            (ChildrenRef::Leaf(a), ChildrenRef::Leaf(b)) => a == b,
            (ChildrenRef::Array(a), ChildrenRef::Array(b)) => a.ptr_eq(b),
            _ => false,
        }
    }
}

impl<E: PartialEq> PartialEq for Children<E> {
    fn eq(&self, other: &Self) -> bool {
        self.as_ref() == other.as_ref()
    }
}

impl<E: Eq> Eq for Children<E> {}

impl<E: Hash> Hash for ChildrenRef<'_, E> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            ChildrenRef::Empty => state.write_u8(0),
            ChildrenRef::Leaf(e) => {
                state.write_u8(1);
                e.hash(state);
            }
            ChildrenRef::Array(a) => {
                state.write_u8(2);
                state.write_usize(array_identity(a));
            }
        }
    }
}

impl<E: Hash> Hash for Children<E> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_ref().hash(state);
    }
}

/// Which field of its [`Slot`] a set's children are in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ChildrenKind {
    /// Nothing: [`Children::Empty`]. In a node, 3 stands for it too: [`SHARED_EMPTY`].
    Empty = 0,
    Leaf = 1,
    Array = 2,
}

const KIND_SHIFT: u32 = 2;

/// The kind of a node in [`EMPTY_NODES`]: it is not counted and never freed.
const SHARED_EMPTY: u64 = 3 << KIND_SHIFT;

/// One empty node per order, for every element type: a node without children is the same bytes
/// for all of them (`repr(C)`), its [`NestedSetInner::state`] and zeros. An empty node's list is
/// not cached and its identity is its order's, so nothing is ever written here.
// Java: com/google/devtools/build/lib/collect/nestedset/Order.java:151 Order.emptySet
static EMPTY_NODES: LazyLock<[Compact<EmptyNode>; 4]> = LazyLock::new(|| {
    [0, 1, 2, 3].map(|order| {
        let mut words = [const { AtomicU64::new(0) }; 32];
        words[0] = AtomicU64::new(SHARED_EMPTY | order);
        Compact::new(NonNull::from(Box::leak(Box::new(EmptyNode(words)))))
    })
});

#[repr(C, align(16))]
struct EmptyNode([AtomicU64; 32]);

/// Set iff the set has transitive members (a non-leaf array child), i.e. caching `toList` is
/// worthwhile and `memoized_flatten_and_get_size` must flatten.
const HAS_TRANSITIVE: u64 = 1 << 4;

const DEPTH_SHIFT: u32 = 5;
const DEPTH_BITS: u32 = 20;

/// The identity takes the bits above; 2^39 sets are more than a server ever makes.
const IDENTITY_SHIFT: u32 = DEPTH_SHIFT + DEPTH_BITS;

#[repr(C)]
struct NestedSetInner<E> {
    /// The set's order, approximate depth and identity, packed to save space.
    ///
    /// The low 2 bits contain the Order.ordinal value.
    ///
    /// The depth bits, of which only about 12 are really necessary, contain the depth of the
    /// set; see getApproxDepth. Because the union constructor discards the depths of all but the
    /// deepest nonleaf child, the sets returned by getNonLeaves have inaccurate depths that may
    /// overapproximate the true depth.
    ///
    /// PORT: Java's depth has 30 bits, here [`DEPTH_BITS`]; the three before it are the
    /// [`ChildrenKind`] and [`HAS_TRANSITIVE`]. Above it is the identity of this set object
    /// ([`NestedSet::identity`]), 0 until assigned: the only part that changes.
    state: AtomicU64,

    /// The number of [`NodeRef`]s to this node.
    refcount: AtomicU32,

    /// Contains the "direct" elements and "transitive" nested sets.
    ///
    /// Direct elements are never arrays. Transitive elements may be arrays, but singletons are
    /// replaced by their sole element (thus transitive arrays always contain at least two logical
    /// elements).
    ///
    /// The relative order of direct and transitive is determined by the Order.
    ///
    /// All empty sets have the value `EMPTY_CHILDREN` ([`Children::Empty`]).
    ///
    /// PORT: a [`Children`] taken apart, so that its tag shares a word with the fields above.
    children: MaybeUninit<Slot<E>>,
}

/// A node with [`HAS_TRANSITIVE`]: the others have no `cached` field.
#[repr(C)]
struct CachingNode<E> {
    node: NestedSetInner<E>,

    /// Lazily allocated cache for `toList`; null until first flattened, avoiding a mutex slot on
    /// unflattened sets.
    // PORT: Java caches the un-reversed expansion in a WeakReference and reverses LINK_ORDER
    // lists on each call; this port caches the final (already reversed) list, which is not
    // observable. A Rust `Weak` drops the list as soon as the last caller drops it (Java keeps it
    // until the next GC), so cache hits are rarer; contents are identical.
    cached: AtomicPtr<Mutex<Weak<Vec<E>>>>,
}

impl<E> Drop for CachingNode<E> {
    fn drop(&mut self) {
        let ptr = *self.cached.get_mut();
        if !ptr.is_null() {
            // SAFETY: `ptr` was created with `Box::into_raw` in `get_or_init_cache`.
            unsafe {
                drop(Box::from_raw(ptr));
            }
        }
    }
}

impl<E> Drop for NestedSetInner<E> {
    fn drop(&mut self) {
        if self.kind() != ChildrenKind::Empty {
            // SAFETY: `kind` tells which field `new` wrote; the slot is not used again.
            unsafe {
                let is_array = self.kind() == ChildrenKind::Array;
                drop(self.children.assume_init_mut().take(is_array));
            }
        }
    }
}

impl<E> NestedSetInner<E> {
    fn new(order: Order, depth: i32, has_transitive: bool, children: Children<E>) -> Self {
        let (kind, children) = match children {
            Children::Empty => (ChildrenKind::Empty, MaybeUninit::uninit()),
            Children::Leaf(e) => (
                ChildrenKind::Leaf,
                MaybeUninit::new(Slot {
                    leaf: ManuallyDrop::new(e),
                }),
            ),
            Children::Array(a) => (
                ChildrenKind::Array,
                MaybeUninit::new(Slot {
                    array: ManuallyDrop::new(a),
                }),
            ),
        };
        let depth = u64::from(depth as u32).min((1 << DEPTH_BITS) - 1);
        NestedSetInner {
            state: AtomicU64::new(
                depth << DEPTH_SHIFT
                    | if has_transitive { HAS_TRANSITIVE } else { 0 }
                    | (kind as u64) << KIND_SHIFT
                    | order.ordinal() as u64,
            ),
            refcount: AtomicU32::new(1),
            children,
        }
    }

    /// The state for its parts that never change.
    fn fixed(&self) -> u64 {
        self.state.load(Ordering::Relaxed)
    }

    /// The identity, or 0 if none is assigned.
    fn identity(&self) -> u64 {
        self.state.load(Ordering::Acquire) >> IDENTITY_SHIFT
    }

    /// Assigns the identity `token` unless there is one; returns that.
    fn assign_identity(&self, token: u64) -> Result<(), u64> {
        assert!(
            token != 0 && token >> (64 - IDENTITY_SHIFT) == 0,
            "a set identity"
        );
        let old = self.fixed();
        let assigned = old >> IDENTITY_SHIFT;
        if assigned != 0 {
            return Err(assigned);
        }
        // Only the identity changes: a failure is another thread's assignment.
        self.state
            .compare_exchange(
                old,
                old | token << IDENTITY_SHIFT,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .map(drop)
            .map_err(|now| now >> IDENTITY_SHIFT)
    }

    fn kind(&self) -> ChildrenKind {
        match self.fixed() >> KIND_SHIFT & 3 {
            1 => ChildrenKind::Leaf,
            2 => ChildrenKind::Array,
            _ => ChildrenKind::Empty,
        }
    }

    fn has_transitive(&self) -> bool {
        self.fixed() & HAS_TRANSITIVE != 0
    }

    fn children(&self) -> ChildrenRef<'_, E> {
        // SAFETY: `kind` tells which field `new` wrote.
        unsafe {
            match self.kind() {
                ChildrenKind::Empty => ChildrenRef::Empty,
                ChildrenKind::Leaf => ChildrenRef::Leaf(&self.children.assume_init_ref().leaf),
                ChildrenKind::Array => ChildrenRef::Array(&self.children.assume_init_ref().array),
            }
        }
    }
}

impl<E> CachingNode<E> {
    fn get_or_init_cache(&self) -> &Mutex<Weak<Vec<E>>> {
        let ptr = self.cached.load(Ordering::Acquire);
        if !ptr.is_null() {
            // SAFETY: non-null pointers stored in `self.cached` live until `self` is dropped.
            return unsafe { &*ptr };
        }
        let fresh = Box::into_raw(Box::new(Mutex::new(Weak::new())));
        match self.cached.compare_exchange(
            ptr::null_mut(),
            fresh,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => unsafe { &*fresh },
            Err(existing) => {
                // SAFETY: another thread won the race; free our unused allocation.
                unsafe {
                    drop(Box::from_raw(fresh));
                    &*existing
                }
            }
        }
    }
}

/// A counted reference to a node: an `Arc` without the weak count, whose count shares a word with
/// the node's depth. A build holds millions of nodes.
///
/// PORT: no Java counterpart (memory).
struct NodeRef<E> {
    ptr: Compact<NestedSetInner<E>>,
    _marker: PhantomData<NestedSetInner<E>>,
}

// SAFETY: as for `Arc<NestedSetInner<E>>`; the node is not changed but through atomics and the
// mutex of its cached list.
unsafe impl<E: Send + Sync> Send for NodeRef<E> {}
unsafe impl<E: Send + Sync> Sync for NodeRef<E> {}

impl<E> NodeRef<E> {
    fn new(inner: NestedSetInner<E>) -> Self {
        let ptr = if inner.has_transitive() {
            let node = Box::new(CachingNode {
                node: inner,
                cached: AtomicPtr::new(ptr::null_mut()),
            });
            NonNull::from(Box::leak(node)).cast()
        } else {
            NonNull::from(Box::leak(Box::new(inner)))
        };
        NodeRef {
            ptr: Compact::new(ptr),
            _marker: PhantomData,
        }
    }

    /// The node with its cache; `None` for a node without transitive members.
    fn caching(&self) -> Option<&CachingNode<E>> {
        // SAFETY: `new` made a `CachingNode` of a node with this bit; it begins with the node
        // (`repr(C)`).
        self.has_transitive()
            .then(|| unsafe { self.ptr.get().cast().as_ref() })
    }

    /// The empty node of `order`.
    fn empty(order: Order) -> Self {
        if size_of::<NestedSetInner<E>>() > size_of::<EmptyNode>()
            || align_of::<NestedSetInner<E>>() > align_of::<EmptyNode>()
        {
            return NodeRef::new(NestedSetInner::new(order, 0, false, Children::Empty));
        }
        NodeRef {
            // The memory is a valid `NestedSetInner<E>` without children (`EMPTY_NODES`).
            ptr: EMPTY_NODES[order.ordinal() as usize].cast(),
            _marker: PhantomData,
        }
    }

    fn is_shared_empty(&self) -> bool {
        self.fixed() & SHARED_EMPTY == SHARED_EMPTY
    }

    fn ptr_eq(&self, other: &Self) -> bool {
        self.ptr == other.ptr
    }
}

impl<E> std::ops::Deref for NodeRef<E> {
    type Target = NestedSetInner<E>;

    fn deref(&self) -> &NestedSetInner<E> {
        // SAFETY: the node lives while a reference to it does.
        unsafe { self.ptr.get().as_ref() }
    }
}

impl<E> Clone for NodeRef<E> {
    fn clone(&self) -> Self {
        if !self.is_shared_empty()
            && self.refcount.fetch_add(1, Ordering::Relaxed) > i32::MAX as u32
        {
            std::process::abort();
        }
        NodeRef {
            ptr: self.ptr,
            _marker: PhantomData,
        }
    }
}

impl<E> Drop for NodeRef<E> {
    fn drop(&mut self) {
        if self.is_shared_empty() || self.refcount.fetch_sub(1, Ordering::Release) != 1 {
            return;
        }
        fence(Ordering::Acquire);
        let caching = self.has_transitive();
        let ptr = self.ptr.get().as_ptr();
        // SAFETY: made by `Box::leak` in `new`, of this type; this was the last reference.
        unsafe {
            self.ptr.release();
            if caching {
                drop(Box::from_raw(ptr.cast::<CachingNode<E>>()));
            } else {
                drop(Box::from_raw(ptr));
            }
        }
    }
}

/// A NestedSet is an immutable ordered set of element values of type `E`.
///
/// Conceptually, NestedSet values form a directed acyclic graph (DAG). Each leaf node represents
/// a set containing a single element; there is also a distinguished leaf node representing the
/// empty set. Each non-leaf node represents the union of the sets represented by its successors.
///
/// A NestedSet value represents a node in this graph. The elements of a NestedSet may be
/// enumerated by traversing the complete DAG, eliminating duplicates using an ephemeral hash
/// table. The `to_list` and `to_set` methods provide the result of this traversal as a list or a
/// set, respectively. These operations, which are relatively expensive, are known as "flattening".
/// Computing the size of the set requires flattening.
///
/// By contrast, construction of a new set as a union of existing sets is relatively cheap. The
/// constructor accepts a list of "direct" elements and list of "transitive" nodes. The resulting
/// NestedSet refers to a new graph node representing their union. The relative order of direct
/// and transitive successors is governed by the Order parameter. Duplicates among the "direct"
/// elements are eliminated at construction, again with an ephemeral hash table. If after
/// duplicate elimination the new node would have exactly one successor, whether "direct" or
/// "transitive", the resulting NestedSet reuses the existing node for the sole successor.
///
/// Cloning a `NestedSet` is cheap and yields the *same instance* (Java reference). Like Java,
/// `==` ([`PartialEq`]) and [`Hash`] on `NestedSet` are reference identity; use
/// [`NestedSet::shallow_equals`] or compare [`NestedSet::to_list`] for value comparisons.
///
/// The element type only needs `Clone + Eq + Hash`; a Starlark `depset` supplies its own
/// equality/hash through a wrapper element type.
/// The next identity a set object is named with ([`NestedSet::identity`]); the values below the
/// first are the empty sets' ([`empty_set_identity`]). One counter for the process, never reset.
///
/// PORT: no Java counterpart (Java's identity is the object's).
static NEXT_SET_IDENTITY: AtomicU64 = AtomicU64::new(Order::VALUES.len() as u64);

/// A new set identity, never handed out before.
///
/// PORT: no Java counterpart (see [`NestedSet::identity`]).
pub fn new_set_identity() -> u64 {
    NEXT_SET_IDENTITY.fetch_add(1, Ordering::Relaxed)
}

/// The identity of the empty set of `order`: Java has one empty set object per order.
// Java: com/google/devtools/build/lib/collect/nestedset/Order.java:151 Order.emptySet
pub fn empty_set_identity(order: Order) -> u64 {
    order.ordinal() as u64
}

// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:82 NestedSet
pub struct NestedSet<E> {
    inner: NodeRef<E>,
}

impl<E> Clone for NestedSet<E> {
    fn clone(&self) -> Self {
        NestedSet {
            inner: self.inner.clone(),
        }
    }
}

// The only interior mutability is the toList cache, which is always either empty or a complete
// list, so observing a NestedSet after a panic is safe.
impl<E: std::panic::RefUnwindSafe> std::panic::RefUnwindSafe for NestedSet<E> {}
impl<E: std::panic::RefUnwindSafe> std::panic::UnwindSafe for NestedSet<E> {}

/// Java: `NestedSet` does not override `equals`, so equality is reference identity: here the
/// object's identity token ([`NestedSet::identity`]), the one identity a set has. The Rust objects
/// made from one depset for one element type, in one command or several, are Java's one object.
// Java: java/lang/Object.java Object.equals
impl<E> PartialEq for NestedSet<E> {
    fn eq(&self, other: &Self) -> bool {
        self.inner.ptr_eq(&other.inner) || self.identity() == other.identity()
    }
}

impl<E> Eq for NestedSet<E> {}

/// Java: identity hash code, here of the identity token.
// Java: java/lang/Object.java Object.hashCode
impl<E> Hash for NestedSet<E> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.identity());
    }
}

// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:562 MAX_ELEMENTS_TO_STRING
pub const MAX_ELEMENTS_TO_STRING: usize = 1_000_000;

/// Remembers children extracted from one-element subsets (see the union constructor).
enum AlreadyInserted<'a, E> {
    /// Java: `ImmutableSet.of()`.
    Nothing,
    /// Java: `alreadyInserted = direct`.
    Direct,
    /// Java: `alreadyInserted = hoisted`.
    Hoisted(HashSet<&'a E>),
}

impl<E> NestedSet<E> {
    /// Returns a new builder.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:91 NestedSet.builder
    pub fn builder(order: Order) -> NestedSetBuilder<E> {
        NestedSetBuilder::new_builder(order)
    }

    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:99 NestedSet.withFuture
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:106 NestedSet.forDeserialization
    // PORT: skipped, serialization (deserialization futures are never created, so every
    // `children instanceof ListenableFuture` branch below is dropped).

    /// Constructs an empty NestedSet. Should only be called by Order.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:163 NestedSet.<init>
    pub(crate) fn new_empty(order: Order) -> Self {
        NestedSet {
            inner: NodeRef::empty(order),
        }
    }

    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:168 NestedSet.<init>
    pub(crate) fn with_children(order: Order, depth: i32, children: Children<E>) -> Self {
        // expandWithCaching() assumes that !has_transitive means there are no transitive members.
        // We could use depth, but that's an approximation in some cases, so avoid relying on it.
        let has_transitive = match &children {
            Children::Array(array) => Self::has_transitive_member(array),
            _ => false,
        };
        NestedSet {
            inner: NodeRef::new(NestedSetInner::new(order, depth, has_transitive, children)),
        }
    }

    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:272 NestedSet.hasTransitiveMember
    fn has_transitive_member(children: &ThinChildren<E>) -> bool {
        children.iter().any(|c| matches!(c, ChildrenRef::Array(_)))
    }

    /// The identity of this set's node (Java: the identity of its `children` object): the
    /// address of its children array, or of the set itself for an empty or singleton set.
    // W4-analysis: needed to convert NestedSets to Starlark depsets with the same structure.
    pub fn node_id(&self) -> usize {
        match self.inner.children() {
            ChildrenRef::Array(array) => array.identity(),
            _ => self.inner.ptr.get().as_ptr() as usize,
        }
    }

    /// The identity of this set object: what `Depset.equals` and `Depset.hashCode` compare
    /// (`NestedSet` overrides neither, so they are the object's identity). Two sets of different
    /// order over one children array (NestedSet.java:253-256) are two objects.
    ///
    /// A token of [`new_set_identity`], never reused, assigned once to the object: when it is
    /// made from a depset ([`NestedSet::with_identity`]), else the first time it is asked for, by
    /// compare-and-set (threads asking at once get the same token). An empty set has its order's
    /// identity ([`empty_set_identity`]): Java has one empty set object per order.
    ///
    /// PORT: Java's identity is the object's; Blaze names the object with a token, carried in it,
    /// because one Java set object can be several Rust objects (one per element type, see
    /// `blaze_starlark::depset`).
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:559 Depset.equals
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:554 Depset.hashCode
    pub fn identity(&self) -> u64 {
        if self.is_empty() {
            return empty_set_identity(self.get_order());
        }
        let current = self.inner.identity();
        if current != 0 {
            return current;
        }
        let token = new_set_identity();
        match self.inner.assign_identity(token) {
            Ok(()) => token,
            Err(existing) => existing,
        }
    }

    /// This reference as a word, for a table that holds sets of any element type; it is still
    /// counted.
    ///
    /// PORT: no Java counterpart (memory).
    pub fn into_erased(self) -> Compact<()> {
        ManuallyDrop::new(self).inner.ptr.cast()
    }

    /// The reference [`NestedSet::into_erased`] took apart.
    ///
    /// # Safety
    /// `ptr` came from `into_erased` of a `NestedSet<E>` of the same `E`, and is used here once.
    pub unsafe fn from_erased(ptr: Compact<()>) -> NestedSet<E> {
        NestedSet {
            inner: NodeRef {
                ptr: ptr.cast(),
                _marker: PhantomData,
            },
        }
    }

    /// This set object, named `identity` (the identity of the depset it is made from). The
    /// object must be new (no identity assigned yet); an empty set keeps its order's identity.
    ///
    /// PORT: no Java counterpart (see [`NestedSet::identity`]).
    pub fn with_identity(self, identity: u64) -> NestedSet<E> {
        if !self.is_empty() {
            let assigned = self.inner.assign_identity(identity);
            check_state!(
                assigned.is_ok(),
                "a set object made from a depset already has an identity"
            );
        }
        self
    }

    /// A public view of this set's node (Java `NestedSet.getChildren` walked one level): its
    /// direct leaves and sub-arrays in array order. A sub-array is returned as a set sharing the
    /// array, so its [`NestedSet::node_id`] is the array's identity.
    // W4-analysis: needed to convert NestedSets to Starlark depsets with the same structure.
    pub fn children(&self) -> NestedSetChildren<E>
    where
        E: Clone,
    {
        let order = self.get_order();
        let depth = self.get_approx_depth();
        match self.inner.children() {
            ChildrenRef::Empty => NestedSetChildren::Empty,
            ChildrenRef::Leaf(e) => NestedSetChildren::Leaf(e.clone()),
            ChildrenRef::Array(array) => NestedSetChildren::Array(
                array
                    .iter()
                    .map(|c| match c {
                        ChildrenRef::Leaf(e) => NestedSetChild::Leaf(e.clone()),
                        ChildrenRef::Array(a) => NestedSetChild::Set(Self::with_children(
                            order,
                            (depth - 1).max(1),
                            Children::Array(a.clone()),
                        )),
                        ChildrenRef::Empty => unreachable!("empty child in an array"),
                    })
                    .collect(),
            ),
        }
    }

    /// A new set object of `order` over an array that a depset holds: Java's constructor
    /// `NestedSet(order, depth, children)` with the `Object[]` the depset's set was made with.
    /// `entries` are the array's entries in order; a `Set` entry stands for its children array
    /// (Java: a nested `Object[]`, of at least two entries). Entries are neither deduplicated nor
    /// checked for order: Java made the array once, when the depset was made, adding each
    /// transitive member's array as it came (NestedSet.java:227-237, `children[n++] = a` at :236),
    /// so one array may appear twice, and an array may belong to a set of any order.
    ///
    /// PORT: a depset's array lives on the Starlark heap; a conversion rebuilds it here with the
    /// converted elements and the arrays of the converted sub-depsets.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:168 NestedSet.<init>
    pub fn over_array_entries(
        order: Order,
        depth: i32,
        entries: Vec<NestedSetChild<E>>,
    ) -> NestedSet<E> {
        // PORT: Blaze's invariant, no Java check: a depset node over an array holds at least two
        // entries (with fewer it is empty, a leaf or a dereferenced set, NestedSet.java:257-259).
        assert!(
            entries.len() >= 2,
            "a depset array has at least two entries: {}",
            entries.len()
        );
        let children: Vec<Children<E>> = entries
            .into_iter()
            .map(|entry| match entry {
                NestedSetChild::Leaf(e) => Children::Leaf(e),
                NestedSetChild::Set(set) => match set.get_children() {
                    ChildrenRef::Array(a) if a.len() >= 2 => {
                        Children::Array(ThinChildren::clone(a))
                    }
                    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:233 NestedSet.<init>
                    ChildrenRef::Array(a) => panic!("AssertionError: {}", a.len()),
                    // PORT: Blaze's invariant, no Java check: a nested array of a depset converts
                    // to an array (Java's entry is the `Object[]` itself, not a set).
                    ChildrenRef::Empty | ChildrenRef::Leaf(_) => {
                        panic!("a nested depset array converts to an array of two or more")
                    }
                },
            })
            .collect();
        Self::with_children(
            order,
            depth,
            Children::Array(ThinChildren::from_vec(children)),
        )
    }

    /// A new set object of `order` over the children of `other`: Java's constructor when it
    /// wraps exactly one other set ("dereference it", NestedSet.java:253-256), whose children it
    /// takes whatever that set's order. No order check.
    ///
    /// PORT: Java leaves the new set's `cached` non-null whenever the wrapped set's children are
    /// an array (`shallow = false`, NestedSet.java:237 and :269), also a flat one; here
    /// `with_children` derives `has_transitive` from the children, so a set over a flat array
    /// does not cache its list. Not observable: the cache only memoizes the expansion
    /// (NestedSet.java:582 expandWithCaching), whose result is equal either way.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:253 NestedSet.<init>
    pub fn over_children_of(order: Order, depth: i32, other: &NestedSet<E>) -> NestedSet<E>
    where
        E: Clone,
    {
        if other.is_empty() {
            return order.empty_set();
        }
        Self::with_children(order, depth, other.get_children().to_children())
    }

    /// Clears the cached list representation to free up memory when no other traversal of the
    /// NestedSet is expected.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:288 NestedSet.clearCachedListRepresentation
    pub fn clear_cached_list_representation(&self) {
        let Some(node) = self.inner.caching() else {
            return;
        };
        let ptr = node.cached.load(Ordering::Acquire);
        if !ptr.is_null() {
            // SAFETY: non-null pointers stored in `cached` live until the node drops.
            *unsafe { &*ptr }.lock() = Weak::new();
        }
    }

    /// Returns the ordering of this nested set.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:295 NestedSet.getOrder
    pub fn get_order(&self) -> Order {
        Order::get_order((self.inner.fixed() & 3) as i32)
    }

    /// Returns the internal item or array. For use only by NestedSetVisitor and the fingerprint
    /// cache.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:308 NestedSet.getChildren
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:313 NestedSet.getChildrenInterruptibly
    // PORT: skipped, serialization (no futures, so this never blocks or is interrupted; the children are a future only while a deserialized set is filled in): NestedSet.getChildrenUninterruptibly
    pub(crate) fn get_children(&self) -> ChildrenRef<'_, E> {
        self.inner.children()
    }

    /// Returns true if the set is empty. Runs in O(1) time (i.e. does not flatten the set).
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:363 NestedSet.isEmpty
    pub fn is_empty(&self) -> bool {
        self.inner.kind() == ChildrenKind::Empty
    }

    /// Returns true if the set has exactly one element.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:370 NestedSet.isSingleton
    pub fn is_singleton(&self) -> bool {
        Self::is_singleton_children(self.inner.children())
    }

    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:374 NestedSet.isSingleton
    fn is_singleton_children(children: ChildrenRef<'_, E>) -> bool {
        matches!(children, ChildrenRef::Leaf(_))
    }

    /// Returns the approximate depth of the nested set graph. The empty set has depth zero. A
    /// leaf node with a single element has depth 1. A non-leaf node has a depth one greater than
    /// its deepest successor.
    ///
    /// This function may return an overapproximation of the true depth if the NestedSet was
    /// derived from the result of calling `get_non_leaves` or `split_if_exceeds_maximum_size`.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:388 NestedSet.getApproxDepth
    pub fn get_approx_depth(&self) -> i32 {
        (self.inner.fixed() >> DEPTH_SHIFT & ((1 << DEPTH_BITS) - 1)) as i32
    }

    /// Returns true if this set depends on data from storage.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:393 NestedSet.isFromStorage
    // PORT: skipped, serialization (never from storage).
    pub fn is_from_storage(&self) -> bool {
        false
    }

    /// Returns true if the contents of this set are currently available in memory.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:403 NestedSet.isReady
    // PORT: skipped, serialization (always in memory).
    pub fn is_ready(&self) -> bool {
        true
    }

    /// Returns the single element; only call this if `is_singleton` returns true.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:420 NestedSet.getSingleton
    pub fn get_singleton(&self) -> &E {
        check_state!(self.is_singleton());
        match self.inner.children() {
            ChildrenRef::Leaf(e) => e,
            _ => unreachable!(),
        }
    }

    /// Returns a Node, an opaque reference to the logical node of the DAG that this NestedSet
    /// represents.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:731 NestedSet.toNode
    pub fn to_node(&self) -> NestedSetNode<E>
    where
        E: Clone,
    {
        NestedSetNode(self.inner.children().to_children())
    }
}

/// What the children of a set are, with a lone element.
pub enum NestedSetKind<'a, E> {
    Empty,
    Leaf(&'a E),
    Array,
}

impl<E> NestedSet<E> {
    /// Calls `each` once for each element that `rare` accepts, in the order of
    /// [`NestedSet::to_list`]. An array in which none is found is
    /// marked so, and skipped by later calls: an element type has one `rare` function, whose
    /// answer for an element never changes.
    ///
    /// PORT: no Java counterpart (performance).
    pub fn for_each_rare(&self, rare: fn(&E) -> bool, each: &mut dyn FnMut(&E))
    where
        E: Eq + Hash,
    {
        fn walk<'a, E: Eq + Hash>(
            array: &'a ThinChildren<E>,
            rare: fn(&E) -> bool,
            seen: &mut HashSet<usize>,
            found: &mut IndexSet<&'a E>,
        ) -> bool {
            if array.none_rare() {
                return false;
            }
            if !seen.insert(array.identity()) {
                return true;
            }
            let mut any = false;
            for child in array.iter() {
                any |= match child {
                    ChildrenRef::Array(a) => walk(a, rare, seen, found),
                    ChildrenRef::Leaf(e) if rare(e) => {
                        found.insert(e);
                        true
                    }
                    _ => false,
                };
            }
            if !any {
                array.set_none_rare();
            }
            any
        }
        match self.get_children() {
            ChildrenRef::Empty => {}
            ChildrenRef::Leaf(e) if rare(e) => each(e),
            ChildrenRef::Leaf(_) => {}
            ChildrenRef::Array(a) => {
                // As the walk of `to_list`: the first of equal elements counts, and link order is
                // the reverse of what is left.
                let mut found = IndexSet::new();
                walk(a, rare, &mut HashSet::default(), &mut found);
                if self.get_order() == Order::LINK_ORDER {
                    found.reverse();
                }
                found.into_iter().for_each(each);
            }
        }
    }

    pub fn children_kind(&self) -> NestedSetKind<'_, E> {
        match self.get_children() {
            ChildrenRef::Empty => NestedSetKind::Empty,
            ChildrenRef::Leaf(e) => NestedSetKind::Leaf(e),
            ChildrenRef::Array(_) => NestedSetKind::Array,
        }
    }
}

impl<E: Clone + Eq + Hash> NestedSet<E> {
    /// The union constructor (Java: `NestedSet(Order, Set<E>, Collection<NestedSet<E>>,
    /// InterruptStrategy)`). `direct` iterates in insertion order.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:181 NestedSet.<init>
    // PORT: skipped, serialization (InterruptStrategy only matters for deserialization futures).
    pub(crate) fn from_direct_and_transitive(
        order: Order,
        direct: &IndexSet<E>,
        transitive: &[NestedSet<E>],
    ) -> Self {
        // The iteration order of these collections is the order in which we add the items.
        let direct_order: Vec<&E> = match order {
            Order::LINK_ORDER => direct.iter().rev().collect(),
            Order::STABLE_ORDER | Order::COMPILE_ORDER | Order::NAIVE_LINK_ORDER => {
                direct.iter().collect()
            }
        };
        // True if we visit the direct members before the transitive members.
        let preorder = match order {
            Order::LINK_ORDER | Order::STABLE_ORDER | Order::COMPILE_ORDER => false,
            Order::NAIVE_LINK_ORDER => true,
        };

        // Remember children we extracted from one-element subsets. Otherwise we can end up with
        // two of the same child, which is a problem for the fast path in toList().
        let mut already_inserted: AlreadyInserted<'_, E> = AlreadyInserted::Nothing;
        // The candidate array of children.
        let mut children: Vec<Children<E>> = Vec::with_capacity(direct.len() + transitive.len());
        let mut approx_depth: i32 = 0;
        let mut shallow = true; // whether true depth < 3

        for pass in 0..=1 {
            if (pass == 0) == preorder && !direct.is_empty() {
                // PORT: Java rejects Object[] and ByteString members at runtime; the Rust type
                // system keeps elements and arrays apart, so there is nothing to check.
                for member in &direct_order {
                    let contained = match &already_inserted {
                        AlreadyInserted::Nothing => false,
                        AlreadyInserted::Direct => direct.contains(*member),
                        AlreadyInserted::Hoisted(h) => h.contains(*member),
                    };
                    if !contained {
                        children.push(Children::Leaf((*member).clone()));
                        approx_depth = approx_depth.max(2);
                    }
                }
                already_inserted = AlreadyInserted::Direct;
            } else if (pass == 1) == preorder && !transitive.is_empty() {
                let mut hoisted: Option<HashSet<&E>> = None;
                for subset in transitive {
                    approx_depth = approx_depth.max(1 + subset.get_approx_depth());
                    match subset.get_children() {
                        ChildrenRef::Array(a) => {
                            if a.len() < 2 {
                                panic!("AssertionError: {}", a.len());
                            }
                            children.push(Children::Array(ThinChildren::clone(a)));
                            shallow = false;
                        }
                        ChildrenRef::Empty => {
                            // Java: EMPTY_CHILDREN is an Object[] of length 0.
                            panic!("AssertionError: 0");
                        }
                        ChildrenRef::Leaf(c) => {
                            let contained = match &already_inserted {
                                AlreadyInserted::Nothing => false,
                                AlreadyInserted::Direct => direct.contains(c),
                                AlreadyInserted::Hoisted(h) => h.contains(c),
                            };
                            if !contained && hoisted.get_or_insert_with(HashSet::default).insert(c)
                            {
                                children.push(Children::Leaf(c.clone()));
                            }
                        }
                    }
                }
                already_inserted = match hoisted {
                    None => AlreadyInserted::Nothing,
                    Some(h) => AlreadyInserted::Hoisted(h),
                };
            }
        }

        // n == |successors|
        let n = children.len();
        let final_children = if n == 0 {
            approx_depth = 0;
            Children::Empty
        } else if n == 1 {
            // If we ended up wrapping exactly one item or one other set, dereference it.
            approx_depth -= 1;
            children.pop().unwrap()
        } else {
            Children::Array(ThinChildren::from_vec(children))
        };
        NestedSet {
            inner: NodeRef::new(NestedSetInner::new(
                order,
                approx_depth,
                !shallow,
                final_children,
            )),
        }
    }

    /// Same as [`NestedSet::to_list`].
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:430 NestedSet.toListInterruptibly
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:455 NestedSet.toListWithTimeout
    // PORT: skipped, serialization (InterruptedException, TimeoutException and
    // MissingFingerprintValueException only arise from deserialization futures; toListWithTimeout
    // is therefore not ported separately).
    pub fn to_list_interruptibly(&self) -> Arc<Vec<E>> {
        self.to_list()
    }

    /// Returns an immutable list of all unique elements of this set (including subsets) in an
    /// implementation-specified order.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:481 NestedSet.toList
    pub fn to_list(&self) -> Arc<Vec<E>> {
        self.actual_children_to_list(self.inner.children())
    }

    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:489 NestedSet.actualChildrenToList
    fn actual_children_to_list(&self, actual_children: ChildrenRef<'_, E>) -> Arc<Vec<E>> {
        match actual_children {
            ChildrenRef::Empty => Arc::new(Vec::new()),
            ChildrenRef::Leaf(e) => Arc::new(vec![e.clone()]),
            // PORT: the LINK_ORDER reversal (`list.reverse()`) happens inside expand_with_caching
            // so that the cached list is the final one.
            ChildrenRef::Array(array) => self.expand_with_caching(array),
        }
    }

    /// Returns an immutable set of all unique elements of this set (including subsets) in an
    /// implementation-specified order.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:504 NestedSet.toSet
    pub fn to_set(&self) -> IndexSet<E> {
        self.to_list().iter().cloned().collect()
    }

    /// Important: This does a full traversal of the nested set if it's not been previously
    /// traversed.
    ///
    /// Returns the size of the nested set.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:513 NestedSet.memoizedFlattenAndGetSize
    pub fn memoized_flatten_and_get_size(&self) -> i32 {
        if !self.inner.has_transitive() {
            return match self.inner.children() {
                ChildrenRef::Array(array) => array.len() as i32,
                // Java: EMPTY_CHILDREN is an Object[] of length 0.
                ChildrenRef::Empty => 0,
                ChildrenRef::Leaf(_) => 1,
            };
        }
        self.to_list().len() as i32
    }

    /// Returns true if this set is equal to `other` based on the top-level elements and object
    /// identity (==) of direct subsets. As such, this function can fail to equate `self` with
    /// another `NestedSet` that holds the same elements. It will never fail to detect that two
    /// `NestedSet`s are different, however.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:532 NestedSet.shallowEquals
    pub fn shallow_equals(&self, other: Option<&NestedSet<E>>) -> bool {
        let Some(other) = other else {
            return false;
        };
        if self == other {
            return true;
        }
        self.get_order() == other.get_order()
            && (self.inner.children() == other.inner.children()
                || (!self.is_singleton()
                    && !other.is_singleton()
                    && Self::arrays_equal(self.inner.children(), other.inner.children())))
    }

    /// Java `Arrays.equals((Object[]) children, (Object[]) other.children)`, where both values
    /// are `Object[]` (EMPTY_CHILDREN included).
    fn arrays_equal(a: ChildrenRef<'_, E>, b: ChildrenRef<'_, E>) -> bool {
        match (a, b) {
            (ChildrenRef::Array(x), ChildrenRef::Array(y)) => {
                x.len() == y.len() && x.iter().zip(y.iter()).all(|(c, d)| c == d)
            }
            (ChildrenRef::Empty, ChildrenRef::Empty) => true,
            // An `Array` holds two entries or more, EMPTY_CHILDREN none.
            _ => false,
        }
    }

    /// Returns a hash code that produces a notion of identity that is consistent with
    /// `shallow_equals`. In other words, if two `NestedSet`s are equal according to
    /// `shallow_equals`, then they return the same `shallow_hash_code`.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:556 NestedSet.shallowHashCode
    // PORT: Java's value mixes identity hash codes and is not reproducible; any hash consistent
    // with shallow_equals is equivalent.
    pub fn shallow_hash_code(&self) -> i32 {
        let mut hasher = DefaultHasher::new();
        self.get_order().hash(&mut hasher);
        match self.inner.children() {
            ChildrenRef::Leaf(e) => e.hash(&mut hasher),
            ChildrenRef::Empty => {}
            ChildrenRef::Array(array) => {
                for c in array.iter() {
                    c.hash(&mut hasher);
                }
            }
        }
        hasher.finish() as i32
    }

    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:582 NestedSet.expandWithCaching
    fn expand_with_caching(&self, children: &ThinChildren<E>) -> Arc<Vec<E>> {
        if !self.inner.has_transitive() {
            // Java: ImmutableList.copyOf(new ArraySharingCollection<>(children)). Without
            // transitive members every child is an element.
            let mut list: Vec<E> = children
                .iter()
                .map(|c| match c {
                    ChildrenRef::Leaf(e) => e.clone(),
                    _ => unreachable!("array without transitive members holds only elements"),
                })
                .collect();
            if self.get_order() == Order::LINK_ORDER {
                list.reverse();
            }
            return Arc::new(list);
        }

        // Java: synchronized (this), with the field read again under the lock.
        let node = self.inner.caching().expect("a set with transitive members");
        let cached = node.get_or_init_cache();
        let mut guard = cached.lock();
        if let Some(result) = guard.upgrade() {
            return result;
        }
        let mut list = Self::expand(children);
        if self.get_order() == Order::LINK_ORDER {
            list.reverse();
        }
        let result = Arc::new(list);
        *guard = Arc::downgrade(&result);
        result
    }

    /// Implementation of `to_list` for sets with > 1 element.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:606 NestedSet.expand
    fn expand(children: &ThinChildren<E>) -> Vec<E> {
        let mut out: Vec<E> = Vec::with_capacity(128);
        let mut members: HashSet<&E> = HashSet::with_capacity_and_hasher(128, Default::default());
        let mut sets: HashSet<usize> = HashSet::with_capacity_and_hasher(128, Default::default());
        sets.insert(array_identity(children));
        Self::walk(&mut sets, &mut members, &mut out, children);
        out
    }

    /// Performs a depth-first traversal of `children`, tracking visited arrays in `sets` and
    /// visited leaves in `members`.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:618 NestedSet.walk
    // PORT: Java recurses; this uses an explicit stack (same visiting order) so that deep sets
    // cannot overflow the native stack.
    fn walk<'a>(
        sets: &mut HashSet<usize>,
        members: &mut HashSet<&'a E>,
        out: &mut Vec<E>,
        children: &'a ThinChildren<E>,
    ) {
        let mut stack: Vec<(&'a ThinChildren<E>, usize)> = vec![(children, 0)];
        while let Some(top) = stack.last_mut() {
            let array: &'a ThinChildren<E> = top.0;
            if top.1 == array.len() {
                stack.pop();
                continue;
            }
            let child = array.get(top.1);
            top.1 += 1;
            match child {
                ChildrenRef::Array(a) => {
                    if sets.insert(array_identity(a)) {
                        stack.push((a, 0));
                    }
                }
                ChildrenRef::Leaf(e) => {
                    if members.insert(e) {
                        out.push(e.clone());
                    }
                }
                ChildrenRef::Empty => unreachable!("EMPTY_CHILDREN is never nested"),
            }
        }
    }

    /// Returns a new NestedSet containing the same elements, but represented using a graph node
    /// whose out-degree does not exceed `max_degree`, which must be at least 2. The operation is
    /// shallow, not deeply recursive. The resulting set's iteration order is undefined.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:666 NestedSet.splitIfExceedsMaximumSize
    pub fn split_if_exceeds_maximum_size(&self, max_degree: i32) -> NestedSet<E> {
        check_argument!(max_degree >= 2, "maxDegree must be at least 2");
        let succs = match self.inner.children() {
            ChildrenRef::Array(succs) => succs,
            // Java: EMPTY_CHILDREN is an Object[] of length 0 <= maxDegree.
            ChildrenRef::Empty | ChildrenRef::Leaf(_) => return self.clone(),
        };
        let nsuccs = succs.len();
        let max_degree = max_degree as usize;
        if nsuccs <= max_degree {
            return self.clone();
        }
        let pieces: Vec<Children<E>> = (0..nsuccs)
            .step_by(max_degree)
            .map(|from| {
                let piece = from..nsuccs.min(from + max_degree);
                Children::Array(ThinChildren::from_vec(
                    piece.map(|i| succs.get(i).to_children()).collect(),
                ))
            })
            .collect();
        let depth = self.get_approx_depth() + 1; // may be an overapproximation

        // TODO(adonovan): (preexisting): if the last piece is a singleton, it must be inlined.

        // Each piece is now smaller than maxDegree, but there may be many pieces.
        // Recursively split pieces. (The recursion affects only the root; it
        // does not traverse into successors.) In practice, maxDegree is large
        // enough that the recursion rarely does any work.
        NestedSet::with_children(
            self.get_order(),
            depth,
            Children::Array(ThinChildren::from_vec(pieces)),
        )
        .split_if_exceeds_maximum_size(max_degree as i32)
    }

    /// Returns the list of this node's successors that are themselves non-leaf nodes.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:693 NestedSet.getNonLeaves
    pub fn get_non_leaves(&self) -> Vec<NestedSet<E>> {
        let ChildrenRef::Array(array) = self.inner.children() else {
            return Vec::new();
        };
        let mut res = Vec::new();
        for c in array.iter() {
            if let ChildrenRef::Array(_) = c {
                let depth = self.get_approx_depth() - 1; // possible overapproximation
                res.push(NestedSet::with_children(
                    self.get_order(),
                    depth,
                    c.to_children(),
                ));
            }
        }
        res
    }

    /// Returns the list of elements (leaf nodes) of this set that are reached by following at
    /// most one graph edge.
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:713 NestedSet.getLeaves
    pub fn get_leaves(&self) -> Vec<E> {
        match self.inner.children() {
            ChildrenRef::Leaf(e) => vec![e.clone()],
            ChildrenRef::Empty => Vec::new(),
            ChildrenRef::Array(array) => array
                .iter()
                .filter_map(|c| match c {
                    ChildrenRef::Leaf(e) => Some(e.clone()),
                    _ => None,
                })
                .collect(),
        }
    }
}

// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:565 NestedSet.toString
impl<E: Clone + Eq + Hash + fmt::Display> fmt::Display for NestedSet<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let ChildrenRef::Leaf(e) = self.inner.children() {
            return write!(f, "[{e}]");
        }
        let elems = self.to_list();
        let write_list = |f: &mut fmt::Formatter<'_>, items: &[E]| -> fmt::Result {
            f.write_str("[")?;
            for (i, e) in items.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{e}")?;
            }
            f.write_str("]")
        };
        if elems.len() <= MAX_ELEMENTS_TO_STRING {
            return write_list(f, &elems);
        }
        write_list(f, &elems[..MAX_ELEMENTS_TO_STRING])?;
        write!(f, " (truncated, full size {})", elems.len())
    }
}

impl<E: Clone + Eq + Hash + fmt::Debug> fmt::Debug for NestedSet<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NestedSet({}, ", self.get_order())?;
        f.debug_list().entries(self.to_list().iter()).finish()?;
        f.write_str(")")
    }
}

/// A Node is an opaque reference to a logical node of the NestedSet DAG.
///
/// The only operation it supports is equality. Branch nodes are equal if and only if they refer
/// to the same logical graph node. Leaf nodes are equal if they refer to equal elements. Two
/// distinct NestedSets may have equal elements.
///
/// Node is provided so that clients can implement their own traversals and detect when they have
/// encountered a subgraph already visited.
// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:745 NestedSet.Node
pub struct NestedSetNode<E>(pub(crate) Children<E>);

impl<E: Clone> Clone for NestedSetNode<E> {
    fn clone(&self) -> Self {
        NestedSetNode(self.0.clone())
    }
}

// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:758 Node.equals
impl<E: PartialEq> PartialEq for NestedSetNode<E> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<E: Eq> Eq for NestedSetNode<E> {}

// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:753 Node.hashCode
impl<E: Hash> Hash for NestedSetNode<E> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:763 Node.toString
impl<E: Hash> fmt::Debug for NestedSetNode<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut hasher = DefaultHasher::new();
        self.0.hash(&mut hasher);
        // intentionally opaque
        write!(f, "NestedSet.Node@{}", hasher.finish() as i32)
    }
}

impl<E> NestedSetNode<E> {
    /// Returns the element if this node is a leaf (Java: `!(node instanceof Object[])`).
    pub fn as_leaf(&self) -> Option<&E> {
        match &self.0 {
            Children::Leaf(e) => Some(e),
            _ => None,
        }
    }
}

/// One level of a [`NestedSet`]'s node, see [`NestedSet::children`].
// W4-analysis: needed to convert NestedSets to Starlark depsets with the same structure.
#[derive(Clone)]
pub enum NestedSetChildren<E> {
    Empty,
    Leaf(E),
    Array(Vec<NestedSetChild<E>>),
}

/// An entry of a node's array, see [`NestedSet::children`].
// W4-analysis: needed to convert NestedSets to Starlark depsets with the same structure.
#[derive(Clone)]
pub enum NestedSetChild<E> {
    Leaf(E),
    Set(NestedSet<E>),
}

#[cfg(test)]
mod identity_tests {
    use super::*;

    /// Threads asking a native set for its identity at once get the same token; another set
    /// gets another; an empty set has its order's identity.
    #[test]
    fn identity_is_assigned_once_under_concurrency() {
        for _ in 0..50 {
            let set: NestedSet<String> = NestedSetBuilder::stable_order()
                .add("a".to_owned())
                .add("b".to_owned())
                .build();
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    let set = set.clone();
                    let barrier = barrier.clone();
                    std::thread::spawn(move || {
                        barrier.wait();
                        set.identity()
                    })
                })
                .collect();
            let ids: Vec<u64> = handles.into_iter().map(|h| h.join().unwrap()).collect();
            assert!(ids.iter().all(|id| *id == ids[0]), "{ids:?}");
            assert_eq!(set.identity(), ids[0]);
            let other: NestedSet<String> = NestedSetBuilder::stable_order()
                .add("a".to_owned())
                .add("b".to_owned())
                .build();
            assert_ne!(other.identity(), ids[0]);
            assert!(ids[0] >= Order::VALUES.len() as u64);
        }
        for order in Order::VALUES {
            assert_eq!(
                order.empty_set::<String>().identity(),
                empty_set_identity(order)
            );
        }
    }

    /// A set made from a depset takes the depset's identity; it cannot be named twice.
    #[test]
    fn with_identity_names_a_new_object() {
        let set: NestedSet<String> = NestedSetBuilder::stable_order()
            .add("a".to_owned())
            .build_new_object()
            .with_identity(1_000_000_007);
        assert_eq!(set.identity(), 1_000_000_007);
        let named = std::panic::catch_unwind(|| set.clone().with_identity(5));
        assert!(named.is_err());
    }
}

#[cfg(test)]
mod children_tests {
    use super::*;

    // PORT: no Java counterpart (the bits of the entries, inline and in words).
    #[test]
    fn entries_keep_their_kind_at_every_length() {
        for len in [1, 2, 25, 26, 27, 32, 33, 64, 65, 200] {
            let nested = ThinChildren::from_vec(vec![Children::Leaf(-1), Children::Leaf(-2)]);
            let is_array = |i: usize| i % 3 == 1 || i + 1 == len;
            let array = ThinChildren::from_vec(
                (0..len)
                    .map(|i| match is_array(i) {
                        true => Children::Array(nested.clone()),
                        false => Children::Leaf(i as i32),
                    })
                    .collect(),
            );
            assert_eq!(array.len(), len);
            for (i, entry) in array.iter().enumerate() {
                match entry {
                    ChildrenRef::Array(a) => assert!(is_array(i) && a.ptr_eq(&nested)),
                    ChildrenRef::Leaf(e) => assert!(!is_array(i) && *e == i as i32),
                    ChildrenRef::Empty => unreachable!(),
                }
            }
        }
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    /// The entries of an array keep their kind and order across the words of its bits, and each
    /// element is dropped once.
    #[test]
    fn arrays_of_mixed_entries_round_trip_and_drop_once() {
        for len in [2usize, 63, 64, 65, 130] {
            let elements: Vec<Arc<usize>> = (0..len).map(Arc::new).collect();
            let sub = NestedSetBuilder::create(
                Order::STABLE_ORDER,
                [Arc::new(1000), Arc::new(1001), Arc::new(1002)],
            );
            let entries = |from: usize| -> Vec<NestedSetChild<Arc<usize>>> {
                elements
                    .iter()
                    .enumerate()
                    .map(|(i, e)| match (i + from) % 3 {
                        0 => NestedSetChild::Set(sub.clone()),
                        _ => NestedSetChild::Leaf(e.clone()),
                    })
                    .collect()
            };
            for from in 0..3 {
                let set = NestedSet::over_array_entries(Order::STABLE_ORDER, 3, entries(from));
                let NestedSetChildren::Array(read) = set.children() else {
                    panic!("an array");
                };
                assert_eq!(read.len(), len);
                for (i, child) in read.iter().enumerate() {
                    match child {
                        NestedSetChild::Set(s) => {
                            assert_eq!((i + from) % 3, 0);
                            assert_eq!(s.node_id(), sub.node_id());
                        }
                        NestedSetChild::Leaf(e) => assert!(Arc::ptr_eq(e, &elements[i])),
                    }
                }
                drop((read, set));
            }
            assert!(elements.iter().all(|e| Arc::strong_count(e) == 1));
            assert!(sub.to_list().iter().all(|e| Arc::strong_count(e) == 2));
        }
    }

    /// A set of pointers takes 32 bytes with its count, a set or array entry 8.
    #[test]
    fn sets_of_pointers_are_compact() {
        assert!(size_of::<NestedSetInner<Arc<usize>>>() <= 32);
        assert_eq!(size_of::<Slot<Arc<usize>>>(), 8);
    }
}
