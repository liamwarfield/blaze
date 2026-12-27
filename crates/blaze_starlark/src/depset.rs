//! `depset`: the Starlark face of nested sets.
//!
//! Java: com/google/devtools/build/lib/collect/nestedset/Depset.java (value, `depset()`,
//! element and order checks, repr) and the parts of NestedSet.java / NestedSetBuilder.java that
//! decide structure and iteration order (ported in `blaze_collect`).
//!
//! Representation. Java keeps a `NestedSet<Object>` of Starlark values. In starlark-rust values
//! live in garbage-collected, movable heaps and must be reachable through `Trace`, so they cannot
//! sit inside `blaze_collect::NestedSet` (opaque `Arc` nodes). A depset is therefore a Starlark
//! value whose node structure mirrors NestedSet's exactly: children are either one element, or an
//! array of entries, each an element or another depset node that owns an array (Java shares the
//! child's `Object[]`; here the owning depset value stands for the array, and its identity is the
//! array's identity). Construction ([`Depset::from_direct_and_transitive`]) and flattening
//! ([`DepsetGen::to_list`]) port NestedSetBuilder.build, the NestedSet constructor and
//! NestedSet.expand/walk step for step, so `to_list` orders match Java. Freezing a module freezes
//! its depsets with it; depsets from loaded modules are shared by reference.
//!
//! Rust consumers (analysis, actions) convert with [`DepsetGen::to_nested_set`], which rebuilds an
//! equivalent `blaze_collect::NestedSet<E>` (same structure, hence same order and fingerprints).
//!
//! Identity (the contract; Java: `Depset.equals` and `hashCode`, Depset.java:554-560, delegate
//! to the wrapped `NestedSet`, which has neither, so a depset's identity is its set object's).
//! Every depset node and every `NestedSet` object carries one identity, a token
//! (`blaze_collect::nestedset::new_set_identity`, one process-wide counter, never reused),
//! decided when the object it stands for is made and never changed; the empty set of each order
//! has one identity (Order.java:151). Equality and hash are that token. The routes by which
//! Java makes or hands out a set object, and their counterparts here:
//!
//! - (a) `depset()`: `NestedSetBuilder.build` reuses a lone transitive set of the same order
//!   (NestedSetBuilder.java:192-198); then [`Depset::from_direct_and_transitive`] returns that
//!   depset value itself, with its token. Otherwise Java makes a new object (:203), and the new
//!   node takes a new token.
//! - (b) `Depset.getSet` (Depset.java:207): Java returns the depset's one object. Here each
//!   conversion to an element type ([`DepsetGen::to_nested_set_cached`] and the uncached forms)
//!   makes a new `NestedSet` object (`NestedSetBuilder::build_new_object`, never a transitive
//!   member) stamped with the depset's token, so every element type's object has the depset's
//!   identity. A depset that wraps a set (route (c)) returns that set object itself.
//! - (c) `Depset.of(set)` (Depset.java:161/:180): the depset takes the set's token
//!   ([`FrozenDepset::new_frozen_wrapping`]); a native set is named on first need
//!   (`NestedSet::identity`, compare-and-set).
//! - (d) native `NestedSetBuilder.build`: ported step for step, it returns the existing Rust
//!   object exactly where Java returns the existing object, else a new object with a new token.
//! - (e) the `NestedSet` constructor over a shared array with another order
//!   (NestedSet.java:253-256): a new object, a new token (here a [`DepsetChildren::Shared`]
//!   node, whose conversion makes a new object over its owner's array).
//!
//! No other route makes or hands out a set. Freezing and the collector's copy move a node with
//! its token.

use blaze_util::FastHashSet as HashSet;
use std::alloc::Layout;
use std::any::TypeId;
use std::fmt;
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::mem::MaybeUninit;
use std::ptr::NonNull;
use std::sync::LazyLock;
use std::sync::OnceLock;
use std::sync::atomic::AtomicPtr;
use std::sync::atomic::Ordering;

use allocative::Allocative;
use blaze_collect::NestedSet;
use blaze_collect::NestedSetBuilder;
use blaze_collect::Order;
use blaze_util::compact::Compact;
use starlark::any::ProvidesStaticType;
use starlark::coerce::Coerce;
use starlark::environment::GlobalsBuilder;
use starlark::environment::Methods;
use starlark::environment::MethodsBuilder;
use starlark::environment::MethodsStatic;
use starlark::eval::Evaluator;
use starlark::starlark_complex_value;
use starlark::starlark_module;
use starlark::values::Demand;
use starlark::values::Freeze;
use starlark::values::FreezeResult;
use starlark::values::Freezer;
use starlark::values::FrozenHeap;
use starlark::values::FrozenHeapRef;
use starlark::values::FrozenValue;
use starlark::values::Heap;
use starlark::values::NoSerialize;
use starlark::values::OwnedFrozenValue;
use starlark::values::StarlarkValue;
use starlark::values::Trace;
use starlark::values::UnpackValue;
use starlark::values::Value;
use starlark::values::ValueLike;
use starlark::values::list::AllocList;
use starlark::values::list::ListRef;
use starlark::values::list_or_tuple::UnpackListOrTuple;
use starlark::values::none::NoneOr;
use starlark::values::starlark_value;
use starlark::values::tuple::TupleRef;
use starlark_map::small_set::SmallSet;
use std::num::NonZeroU32;

use crate::structs::DeeplyImmutable;
use crate::structs::is_immutable;
use crate::thread::ThreadContext;
use crate::value_code::ValueCode;

use blaze_collect::nestedset::{NestedSetChild, NestedSetChildren, NestedSetKind};
use blaze_collect::nestedset::{empty_set_identity, new_set_identity};

fn err(msg: String) -> starlark::Error {
    starlark::Error::new_other(anyhow::anyhow!("{msg}"))
}

/// One entry of a node's array (Java: an `Object[]` element — a leaf or a nested `Object[]`).
#[derive(Debug, Clone, Trace, Allocative)]
pub enum DepsetChild<V: starlark::values::ValueLifetimeless> {
    Leaf(V),
    /// A depset whose node owns an array (resolved through `Shared`).
    Array(V),
}

/// PORT: no Java counterpart (performance, baab60e9).
#[repr(C, align(8))]
struct DepsetArrayHeader {
    /// With [`WITH_CODES`] if the children are [`ValueCode`]s: those of a frozen node.
    len: u32,
    /// When `len <= 32`, bit `i` is 1 iff child `i` is `DepsetChild::Array`.
    /// When `len > 32`, the bitmap lives in `[u64; len.div_ceil(64)]` immediately after `[V; len]`.
    inline_mask: u32,
}

const WITH_CODES: u32 = 1 << 31;

/// Compact 8-byte thin pointer to a single-allocation array of depset children:
/// `[DepsetArrayHeader, V; len, optional [u64; ceil(len/64)]]`.
///
/// Stores each `V` in 8 bytes instead of 16 bytes for `DepsetChild<V>` (or its [`ValueCode`] in 4,
/// see [`ThinDepsetArray::freeze`]), and stores the `is_array` tag in 1 bit per child (inline in the 8-byte header for `len <= 32`).
///
/// PORT: no Java counterpart (performance, baab60e9).
#[repr(transparent)]
pub struct ThinDepsetArray<V: starlark::values::ValueLifetimeless> {
    ptr: NonNull<DepsetArrayHeader>,
    _marker: PhantomData<V>,
}

// SAFETY: `ThinDepsetArray<V>` exclusively owns its heap allocation of `V`s.
unsafe impl<V: starlark::values::ValueLifetimeless + Send> Send for ThinDepsetArray<V> {}
unsafe impl<V: starlark::values::ValueLifetimeless + Sync> Sync for ThinDepsetArray<V> {}

impl<V: starlark::values::ValueLifetimeless> ThinDepsetArray<V> {
    /// The layout of an array of `len` children that are `T`s: `V`s or [`ValueCode`]s.
    fn layout_offsets<T>(len: usize) -> (Layout, usize, usize) {
        assert!(len < WITH_CODES as usize, "depset array too large");
        let header = Layout::new::<DepsetArrayHeader>();
        let items = Layout::array::<T>(len).expect("depset array layout overflow");
        let (l1, items_off) = header.extend(items).expect("depset array layout overflow");
        if len <= 32 {
            (l1.pad_to_align(), items_off, 0)
        } else {
            let words = len.div_ceil(64);
            let bits = Layout::array::<u64>(words).expect("depset bitmap layout overflow");
            let (l2, bits_off) = l1.extend(bits).expect("depset bitmap layout overflow");
            (l2.pad_to_align(), items_off, bits_off)
        }
    }

    pub fn from_children(children: Vec<DepsetChild<V>>) -> Self {
        let len = children.len();
        let (layout, items_off, bits_off) = Self::layout_offsets::<V>(len);
        // SAFETY: `layout.size() >= size_of::<DepsetArrayHeader>() > 0`.
        let raw = unsafe { std::alloc::alloc(layout) };
        let Some(ptr) = NonNull::new(raw as *mut DepsetArrayHeader) else {
            std::alloc::handle_alloc_error(layout);
        };
        unsafe {
            ptr.as_ptr().write(DepsetArrayHeader {
                len: len as u32,
                inline_mask: 0,
            });
            let items_ptr = raw.add(items_off) as *mut V;
            if len <= 32 {
                let mut mask: u32 = 0;
                for (i, c) in children.into_iter().enumerate() {
                    let v = match c {
                        DepsetChild::Leaf(v) => v,
                        DepsetChild::Array(v) => {
                            mask |= 1u32 << i;
                            v
                        }
                    };
                    items_ptr.add(i).write(v);
                }
                (*ptr.as_ptr()).inline_mask = mask;
            } else {
                let words = len.div_ceil(64);
                let bits_ptr = raw.add(bits_off) as *mut u64;
                std::ptr::write_bytes(bits_ptr, 0, words);
                for (i, c) in children.into_iter().enumerate() {
                    let v = match c {
                        DepsetChild::Leaf(v) => v,
                        DepsetChild::Array(v) => {
                            *bits_ptr.add(i / 64) |= 1u64 << (i % 64);
                            v
                        }
                    };
                    items_ptr.add(i).write(v);
                }
            }
        }
        Self {
            ptr,
            _marker: PhantomData,
        }
    }

    pub fn len(&self) -> usize {
        // SAFETY: this array's header.
        unsafe { ((*self.ptr.as_ptr()).len & !WITH_CODES) as usize }
    }

    fn with_codes(&self) -> bool {
        // SAFETY: this array's header.
        unsafe { (*self.ptr.as_ptr()).len & WITH_CODES != 0 }
    }

    /// The layout of this array.
    fn own_layout_offsets(&self) -> (Layout, usize, usize) {
        if self.with_codes() {
            Self::layout_offsets::<ValueCode>(self.len())
        } else {
            Self::layout_offsets::<V>(self.len())
        }
    }

    /// The place of the children. They follow the header, whose alignment is theirs or more.
    fn items_ptr(&self) -> *mut u8 {
        // SAFETY: the end of the header is in the allocation or its end.
        unsafe { self.ptr.as_ptr().add(1).cast() }
    }

    /// Child `i`.
    #[inline]
    fn get(&self, i: usize) -> Option<V>
    where
        V: Copy,
    {
        if i >= self.len() {
            return None;
        }
        // SAFETY: the array has more than `i` children. With codes, `V` is `FrozenValue`
        // ([`Self::freeze`]), or `Value`, which `FrozenValue` coerces to.
        Some(unsafe {
            if self.with_codes() {
                const { assert!(size_of::<V>() == size_of::<FrozenValue>()) };
                let value = self.items_ptr().cast::<ValueCode>().add(i).read().get();
                std::mem::transmute_copy::<FrozenValue, V>(&value)
            } else {
                self.items_ptr().cast::<V>().add(i).read()
            }
        })
    }

    fn items(&self) -> impl ExactSizeIterator<Item = V>
    where
        V: Copy,
    {
        (0..self.len()).map(|i| self.get(i).expect("a child"))
    }

    /// The children of a node that is not frozen.
    fn items_mut(&mut self) -> &mut [V] {
        assert!(!self.with_codes(), "a frozen depset does not change");
        // SAFETY: that many children are there; `self` is borrowed mutably.
        unsafe { std::slice::from_raw_parts_mut(self.items_ptr().cast(), self.len()) }
    }

    fn is_array(&self, idx: usize) -> bool {
        let len = self.len();
        debug_assert!(idx < len);
        if len <= 32 {
            let mask = unsafe { (*self.ptr.as_ptr()).inline_mask };
            (mask & (1u32 << idx)) != 0
        } else {
            let (_, _, bits_off) = self.own_layout_offsets();
            unsafe {
                let bits_ptr = (self.ptr.as_ptr() as *const u8).add(bits_off) as *const u64;
                ((*bits_ptr.add(idx / 64)) & (1u64 << (idx % 64))) != 0
            }
        }
    }

    /// An array of `items` (one for each child of this one) with this one's `is_array` bits.
    fn with_items<T: Copy, U: starlark::values::ValueLifetimeless>(
        &self,
        items: &[T],
        flag: u32,
    ) -> ThinDepsetArray<U> {
        let len = self.len();
        assert_eq!(len, items.len(), "an item for each child");
        let (layout, items_off, bits_off) = Self::layout_offsets::<T>(len);
        // SAFETY: the layout has the header, the items and the bits; all are written.
        unsafe {
            let raw = std::alloc::alloc(layout);
            let Some(ptr) = NonNull::new(raw as *mut DepsetArrayHeader) else {
                std::alloc::handle_alloc_error(layout);
            };
            ptr.as_ptr().write(DepsetArrayHeader {
                len: len as u32 | flag,
                inline_mask: (*self.ptr.as_ptr()).inline_mask,
            });
            std::ptr::copy_nonoverlapping(items.as_ptr(), raw.add(items_off) as *mut T, len);
            if len > 32 {
                let (_, _, own_bits_off) = self.own_layout_offsets();
                let own_bits = (self.ptr.as_ptr() as *const u8).add(own_bits_off) as *const u64;
                let bits = raw.add(bits_off) as *mut u64;
                std::ptr::copy_nonoverlapping(own_bits, bits, len.div_ceil(64));
            }
            ThinDepsetArray {
                ptr,
                _marker: PhantomData,
            }
        }
    }

    /// The array of the frozen children, with their codes if all have one.
    fn freeze<E>(
        self,
        f: impl FnMut(V) -> Result<FrozenValue, E>,
    ) -> Result<ThinDepsetArray<FrozenValue>, E>
    where
        V: Copy,
    {
        let values = self.items().map(f).collect::<Result<Vec<_>, E>>()?;
        Ok(match ValueCode::all(&values) {
            Some(codes) => self.with_items(&codes, WITH_CODES),
            None => self.with_items(&values, 0),
        })
    }
}

impl<V: starlark::values::ValueLifetimeless + Copy> Clone for ThinDepsetArray<V> {
    fn clone(&self) -> Self {
        self.with_items(&self.items().collect::<Vec<V>>(), 0)
    }
}

impl<V: starlark::values::ValueLifetimeless + fmt::Debug + Copy> fmt::Debug for ThinDepsetArray<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut list = f.debug_list();
        for (i, v) in self.items().enumerate() {
            if self.is_array(i) {
                list.entry(&format_args!("Array({v:?})"));
            } else {
                list.entry(&format_args!("Leaf({v:?})"));
            }
        }
        list.finish()
    }
}

impl<V: starlark::values::ValueLifetimeless> Drop for ThinDepsetArray<V> {
    fn drop(&mut self) {
        const { assert!(!std::mem::needs_drop::<V>()) };
        let (layout, _, _) = self.own_layout_offsets();
        // SAFETY: this array's allocation; its children need no drop.
        unsafe { std::alloc::dealloc(self.ptr.as_ptr() as *mut u8, layout) };
    }
}

unsafe impl<'v, V: Trace<'v> + starlark::values::ValueLifetimeless> Trace<'v>
    for ThinDepsetArray<V>
{
    fn trace(&mut self, tracer: &starlark::values::Tracer<'v>) {
        for v in self.items_mut() {
            v.trace(tracer);
        }
    }
}

impl<V: starlark::values::ValueLifetimeless> Allocative for ThinDepsetArray<V> {
    fn visit<'a, 'b: 'a>(&self, visitor: &'a mut allocative::Visitor<'b>) {
        let mut visitor = visitor.enter_self_sized::<Self>();
        let (layout, _, _) = self.own_layout_offsets();
        visitor.visit_simple(allocative::Key::new("data"), layout.size());
        visitor.exit();
    }
}

/// A node's children (Java `NestedSet.children`).
#[derive(Debug, Clone, Trace, Allocative)]
#[repr(C)]
pub enum DepsetChildren<V: starlark::values::ValueLifetimeless> {
    Empty,
    Leaf(V),
    Array(ThinDepsetArray<V>),
    /// Same array as the given depset (Java: a set that dereferenced a single nested array).
    Shared(V),
}

impl<V: starlark::values::ValueLifetimeless> DepsetChildren<V> {
    /// PORT: no Java counterpart (performance, baab60e9).
    pub fn from_array(children: Vec<DepsetChild<V>>) -> Self {
        DepsetChildren::Array(ThinDepsetArray::from_children(children))
    }
}

/// [`DepsetChildren`], borrowed.
enum DepsetChildrenRef<'a, V: starlark::values::ValueLifetimeless> {
    Empty,
    Leaf(&'a V),
    Array(&'a ThinDepsetArray<V>),
    Shared(&'a V),
    /// See [`NativeElement`].
    Native,
}

/// The word of a [`DepsetNode`]; its `kind` tells which field was written.
#[repr(C)]
union DepsetSlot<V: starlark::values::ValueLifetimeless> {
    value: ManuallyDrop<V>,
    array: ManuallyDrop<ThinDepsetArray<V>>,
}

const EMPTY: u8 = 0;
const LEAF: u8 = 1;
const ARRAY: u8 = 2;
const SHARED: u8 = 3;
/// An array that is only in the node's native set ([`NativeElement`]); the slot is not written.
const NATIVE: u8 = 4;

/// A node's order, element type, depth and [`DepsetChildren`] in two words: the tag of the
/// children shares a word with the other three. A build holds millions of depsets.
///
/// PORT: no Java counterpart (memory).
#[repr(C)]
struct DepsetNode<V: starlark::values::ValueLifetimeless> {
    slot: MaybeUninit<DepsetSlot<V>>,
    /// Java `NestedSet.getApproxDepth`.
    depth: i32,
    elem_type: ElemType,
    order: u8,
    kind: u8,
}

impl<V: starlark::values::ValueLifetimeless> DepsetNode<V> {
    fn new(
        order: Order,
        elem_type: Option<&'static str>,
        depth: i32,
        children: DepsetChildren<V>,
    ) -> Self {
        let value = |v| {
            MaybeUninit::new(DepsetSlot {
                value: ManuallyDrop::new(v),
            })
        };
        let (kind, slot) = match children {
            DepsetChildren::Empty => (EMPTY, MaybeUninit::uninit()),
            DepsetChildren::Leaf(v) => (LEAF, value(v)),
            DepsetChildren::Shared(v) => (SHARED, value(v)),
            DepsetChildren::Array(a) => (
                ARRAY,
                MaybeUninit::new(DepsetSlot {
                    array: ManuallyDrop::new(a),
                }),
            ),
        };
        DepsetNode {
            slot,
            depth,
            elem_type: ElemType::of(elem_type),
            order: order.ordinal() as u8,
            kind,
        }
    }

    /// A node whose array is in its native set ([`NativeElement`]).
    fn native(order: Order, elem_type: ElemType, depth: i32) -> Self {
        DepsetNode {
            slot: MaybeUninit::uninit(),
            depth,
            elem_type,
            order: order.ordinal() as u8,
            kind: NATIVE,
        }
    }

    fn order(&self) -> Order {
        Order::VALUES[self.order as usize]
    }

    fn children(&self) -> DepsetChildrenRef<'_, V> {
        // SAFETY: `kind` tells which field `new` wrote.
        unsafe {
            match self.kind {
                EMPTY => DepsetChildrenRef::Empty,
                LEAF => DepsetChildrenRef::Leaf(&self.slot.assume_init_ref().value),
                ARRAY => DepsetChildrenRef::Array(&self.slot.assume_init_ref().array),
                NATIVE => DepsetChildrenRef::Native,
                _ => DepsetChildrenRef::Shared(&self.slot.assume_init_ref().value),
            }
        }
    }

    fn into_children(self) -> DepsetChildren<V> {
        let mut this = ManuallyDrop::new(self);
        // SAFETY: `kind` tells which field `new` wrote; `this` is not used again.
        unsafe {
            let kind = this.kind;
            match kind {
                EMPTY => DepsetChildren::Empty,
                NATIVE => unreachable!("a native node is frozen as it is"),
                ARRAY => DepsetChildren::Array(ManuallyDrop::take(
                    &mut this.slot.assume_init_mut().array,
                )),
                _ => {
                    let v = ManuallyDrop::take(&mut this.slot.assume_init_mut().value);
                    if kind == LEAF {
                        DepsetChildren::Leaf(v)
                    } else {
                        DepsetChildren::Shared(v)
                    }
                }
            }
        }
    }
}

impl<V: starlark::values::ValueLifetimeless> Drop for DepsetNode<V> {
    fn drop(&mut self) {
        // SAFETY: `kind` tells which field `new` wrote; the slot is not used again.
        unsafe {
            match self.kind {
                EMPTY | NATIVE => {}
                ARRAY => ManuallyDrop::drop(&mut self.slot.assume_init_mut().array),
                _ => ManuallyDrop::drop(&mut self.slot.assume_init_mut().value),
            }
        }
    }
}

// SAFETY: traces the value or the array the slot holds.
unsafe impl<'v, V: Trace<'v> + starlark::values::ValueLifetimeless> Trace<'v> for DepsetNode<V> {
    fn trace(&mut self, tracer: &starlark::values::Tracer<'v>) {
        // SAFETY: `kind` tells which field `new` wrote.
        unsafe {
            match self.kind {
                EMPTY | NATIVE => {}
                ARRAY => {
                    let array: &mut ThinDepsetArray<V> = &mut self.slot.assume_init_mut().array;
                    array.trace(tracer);
                }
                _ => {
                    let value: &mut V = &mut self.slot.assume_init_mut().value;
                    value.trace(tracer);
                }
            }
        }
    }
}

impl<V: starlark::values::ValueLifetimeless> Allocative for DepsetNode<V> {
    fn visit<'a, 'b: 'a>(&self, visitor: &'a mut allocative::Visitor<'b>) {
        let mut visitor = visitor.enter_self_sized::<Self>();
        if let DepsetChildrenRef::Array(a) = self.children() {
            visitor.visit_field(allocative::Key::new("children"), a);
        }
        visitor.exit();
    }
}

impl<V: starlark::values::ValueLifetimeless> fmt::Debug for DepsetNode<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DepsetNode { children: ")?;
        match self.children() {
            DepsetChildrenRef::Empty => f.write_str("Empty")?,
            DepsetChildrenRef::Leaf(v) => write!(f, "Leaf({v:?})")?,
            DepsetChildrenRef::Array(a) => write!(f, "Array({a:?})")?,
            DepsetChildrenRef::Shared(v) => write!(f, "Shared({v:?})")?,
            DepsetChildrenRef::Native => f.write_str("Native")?,
        }
        f.write_str(" }")
    }
}

/// The Starlark type name of a depset's elements (none when it is empty), as an index into the
/// table of the names seen. The names are those of the value types of the process.
///
/// PORT: no Java counterpart (memory).
#[derive(Clone, Copy)]
struct ElemType(u16);

static ELEM_TYPES: [OnceLock<&'static str>; 1024] = [const { OnceLock::new() }; 1024];

/// By the index of an [`ElemType`]: how its depsets are held natively, if they are
/// ([`NativeElement`]); decided by the first element of the type that is seen.
static NATIVE_TYPES: [OnceLock<Option<NativeDepsets>>; 1024] = [const { OnceLock::new() }; 1024];

impl ElemType {
    fn of(name: Option<&'static str>) -> ElemType {
        let Some(name) = name else {
            return ElemType(0);
        };
        let i = ELEM_TYPES
            .iter()
            .position(|slot| *slot.get_or_init(|| name) == name)
            .expect("fewer than 1024 Starlark value types");
        ElemType(i as u16 + 1)
    }

    fn get(self) -> Option<&'static str> {
        let i = self.0.checked_sub(1)?;
        ELEM_TYPES[i as usize].get().copied()
    }

    /// `None` also if no element of the type was seen yet.
    fn native(self) -> Option<&'static NativeDepsets> {
        let i = self.0.checked_sub(1)?;
        NATIVE_TYPES[i as usize].get()?.as_ref()
    }

    fn set_native(self, native: impl FnOnce() -> Option<NativeDepsets>) {
        if let Some(i) = self.0.checked_sub(1) {
            NATIVE_TYPES[i as usize].get_or_init(native);
        }
    }
}

/// The Rust form of the elements of one Starlark type, for depsets that need no Starlark value.
///
/// PORT: no Java counterpart (memory). Java's depset has only its `NestedSet`. Here a depset is
/// made with its elements as Starlark values (module documentation); when a depset of a type
/// that provides [`NativeDepsets`] is frozen and owns or shares an array, its set of
/// [`DepsetGen::to_nested_set_cached`] takes the place of the array (same structure, same
/// identity), and the values of its elements are made again when Starlark reads them. A type
/// can be native if a value made again is the same to Starlark (it is immutable and compared by
/// value).
pub trait NativeElement: Clone + Eq + std::hash::Hash + Send + Sync + 'static {
    /// The Starlark type name of the values ([`DepsetGen::element_type`]).
    const STARLARK_TYPE: &'static str;

    fn from_value(v: Value) -> Option<Self>;

    fn to_value<'v>(&self, heap: Heap<'v>) -> Value<'v>;

    fn to_frozen_value(&self, heap: &FrozenHeap) -> FrozenValue;
}

/// The depsets of a [`NativeElement`]; a value of the type provides it
/// ([`StarlarkValue::provide`]).
#[derive(Clone, Copy, ProvidesStaticType)]
pub struct NativeDepsets {
    /// Makes the set of a depset that is being frozen; whether it has one now.
    freeze: for<'v> fn(&Depset<'v>, &Freezer) -> bool,
    /// The elements, as values of the heap; `None` if one is not of the Rust type.
    to_list: for<'v> fn(&Depset<'v>, Heap<'v>) -> Option<Vec<Value<'v>>>,
    /// The depset with its elements as values.
    to_plain: for<'v> fn(&Depset<'v>) -> OwnedFrozenValue,
}

impl NativeDepsets {
    pub const fn of<E: NativeElement>() -> NativeDepsets {
        NativeDepsets {
            freeze: |d, freezer| native_set_of_freezing::<E>(d, freezer).is_some(),
            to_list: |d, heap| {
                let set = d
                    .to_nested_set_cached::<E>(&mut |v| {
                        E::from_value(v).ok_or_else(|| err("not a native element".to_owned()))
                    })
                    .ok()?;
                Some(set.to_list().iter().map(|e| e.to_value(heap)).collect())
            },
            to_plain: |d| {
                let set = d.sets.get::<E>().expect("the set of a native depset");
                let heap = FrozenHeap::new();
                let mut arrays = blaze_util::FastHashMap::default();
                let plain = plain_depset(&set, &heap, &mut arrays);
                // SAFETY: allocated on this heap.
                unsafe { OwnedFrozenValue::new(heap.into_ref(), plain) }
            },
        }
    }
}

/// [`DepsetGen::to_nested_set_cached`] of a depset that `freezer` is freezing: a value under it
/// may have been frozen already.
fn native_set_of_freezing<'v, E: NativeElement>(
    d: &Depset<'v>,
    freezer: &Freezer,
) -> Option<NestedSet<E>> {
    let readable = |v: Value<'v>| match freezer.already_frozen(v) {
        Some(frozen) => frozen.to_value(),
        None => v,
    };
    let set_of = |owner: Value<'v>| {
        native_set_of_freezing(
            Depset::from_value(readable(owner)).expect("depset"),
            freezer,
        )
    };
    if let Some(set) = d.sets.get::<E>() {
        return Some(set);
    }
    let set = match d.node.children() {
        DepsetChildrenRef::Shared(owner) => {
            NestedSet::over_children_of(d.order(), d.node.depth, &set_of(*owner)?)
        }
        DepsetChildrenRef::Array(array) => {
            let entries = child_refs(array)
                .map(|child| {
                    Some(match child {
                        ChildRef::Leaf(v) => NestedSetChild::Leaf(E::from_value(readable(v))?),
                        ChildRef::Array(owner) => NestedSetChild::Set(set_of(owner)?),
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            NestedSet::over_array_entries(d.order(), d.node.depth, entries)
        }
        _ => unreachable!("an array, or a set that is there"),
    };
    Some(d.sets.put(set.with_identity(d.identity)))
}

/// The depset of `set` with the elements as values, one node per array in `arrays`.
fn plain_depset<E: NativeElement>(
    set: &NestedSet<E>,
    heap: &FrozenHeap,
    arrays: &mut blaze_util::FastHashMap<usize, FrozenValue>,
) -> FrozenValue {
    if let Some(&node) = arrays.get(&set.node_id()) {
        return node;
    }
    let children = match set.children() {
        NestedSetChildren::Empty => DepsetChildren::Empty,
        NestedSetChildren::Leaf(e) => DepsetChildren::Leaf(e.to_frozen_value(heap)),
        NestedSetChildren::Array(entries) => DepsetChildren::from_array(
            entries
                .into_iter()
                .map(|entry| match entry {
                    NestedSetChild::Leaf(e) => DepsetChild::Leaf(e.to_frozen_value(heap)),
                    NestedSetChild::Set(sub) => {
                        DepsetChild::Array(plain_depset(&sub, heap, arrays))
                    }
                })
                .collect(),
        ),
    };
    let node = heap.alloc(FrozenDepset::new_frozen(
        set.get_order(),
        Some(E::STARLARK_TYPE),
        set.get_approx_depth(),
        children,
    ));
    arrays.insert(set.node_id(), node);
    node
}

/// An element type that sets were kept for ([`NestedSetCache`]).
struct SetType {
    elem: TypeId,
    /// Drops a counted reference.
    drop: unsafe fn(Compact<()>),
}

static SET_TYPES: [OnceLock<SetType>; 256] = [const { OnceLock::new() }; 256];

/// The index of `E` in [`SET_TYPES`].
fn set_type<E: Send + Sync + 'static>() -> usize {
    /// # Safety
    /// See [`NestedSet::from_erased`].
    unsafe fn drop_set<E>(ptr: Compact<()>) {
        // SAFETY: the caller's.
        drop(unsafe { NestedSet::<E>::from_erased(ptr) });
    }
    let elem = TypeId::of::<E>();
    SET_TYPES
        .iter()
        .position(|slot| {
            let this = SetType {
                elem,
                drop: drop_set::<E>,
            };
            slot.get_or_init(|| this).elem == elem
        })
        .expect("fewer than 256 element types")
}

/// One word of a [`NestedSetCache`]: null, or a tag in its top 16 bits (zero in every x86-64 user
/// address) and below it, for `SET_TAG` plus the element type of a set, the set's reference
/// ([`NestedSet::into_erased`]), or for `MORE_TAG` the address of a [`MoreSets`].
type SetWord = *mut ();

const TAG_SHIFT: u32 = 48;
const SET_TAG: usize = 1;
const MORE_TAG: usize = 0xffff;

fn tagged(ptr: *mut (), tag: usize) -> SetWord {
    assert!(ptr.addr() >> TAG_SHIFT == 0, "a user-space address");
    ptr.map_addr(|a| a | tag << TAG_SHIFT)
}

fn tagged_set(set: Compact<()>, tag: usize) -> SetWord {
    tagged(
        std::ptr::without_provenance_mut(set.to_bits().get() as usize),
        tag,
    )
}

/// The reference in a word of [`tagged_set`].
///
/// # Safety
/// The word was made by [`tagged_set`] and its set is not released.
unsafe fn untagged_set(word: SetWord) -> Compact<()> {
    let bits = NonZeroU32::new(untagged(word).addr() as u32);
    // SAFETY: the bits of the reference that `tagged_set` got.
    unsafe { Compact::from_bits(bits.expect("a reference to a set")) }
}

fn tag_of(word: SetWord) -> usize {
    word.addr() >> TAG_SHIFT
}

fn untagged(word: SetWord) -> *mut () {
    word.map_addr(|a| a & ((1 << TAG_SHIFT) - 1))
}

/// The set of one more element type, and the word it was put in front of.
struct MoreSets {
    set: SetWord,
    next: SetWord,
}

/// The `NestedSet`s a depset node has been converted to, one per element type (Java: a `Depset`
/// wraps one `NestedSet` object, and `getSet` returns it).
///
/// PORT: Java's depset holds its set from construction; Blaze keeps a depset's elements as
/// Starlark values (module documentation) and builds a set the first time the depset is
/// converted to an element type ([`DepsetGen::to_nested_set_cached`]), stamped with the depset's
/// identity (route (b)). The identity does not depend on this cache. Freezing moves the cache to
/// the frozen copy. The cache holds no Starlark value (nothing for the collector to trace).
/// One word: almost every depset has no set or one, whose counted address is in the word itself.
///
/// PORT: no Java counterpart (performance, 43a077f9).
#[derive(Default)]
pub struct NestedSetCache(AtomicPtr<()>);

// SAFETY: owns counted references to `NestedSet`s of `Send + Sync` elements (`put`).
unsafe impl Send for NestedSetCache {}
unsafe impl Sync for NestedSetCache {}

impl Drop for NestedSetCache {
    fn drop(&mut self) {
        let mut word = *self.0.get_mut();
        while !word.is_null() {
            let mut set = word;
            word = std::ptr::null_mut();
            if tag_of(set) == MORE_TAG {
                // SAFETY: made by `Box::into_raw` in `put`, freed once.
                let more = unsafe { Box::from_raw(untagged(set).cast::<MoreSets>()) };
                set = more.set;
                word = more.next;
            }
            let of_type = SET_TYPES[tag_of(set) - SET_TAG]
                .get()
                .expect("a tag names a type of the table");
            // SAFETY: the word holds a counted reference to a set of that element type.
            unsafe { (of_type.drop)(untagged_set(set)) };
        }
    }
}

impl fmt::Debug for NestedSetCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NestedSetCache")
    }
}

impl NestedSetCache {
    /// The set of element type `E` among those `word` leads to.
    ///
    /// # Safety
    /// `word` was read from this cache, which lives (nothing is taken out of it before its end).
    unsafe fn find<E: Send + Sync + 'static>(mut word: SetWord) -> Option<NestedSet<E>> {
        if word.is_null() {
            return None;
        }
        let tag = set_type::<E>() + SET_TAG;
        loop {
            let mut set = word;
            word = std::ptr::null_mut();
            if tag_of(set) == MORE_TAG {
                // SAFETY: a `MoreSets` lives as long as the cache and does not change.
                let more = unsafe { &*untagged(set).cast::<MoreSets>() };
                set = more.set;
                word = more.next;
            }
            if tag_of(set) == tag {
                // SAFETY: the tag names the element type; the cache keeps its own reference.
                let held =
                    ManuallyDrop::new(unsafe { NestedSet::<E>::from_erased(untagged_set(set)) });
                return Some(NestedSet::clone(&held));
            }
            if word.is_null() {
                return None;
            }
        }
    }

    /// The set of element type `E`, if the depset was converted to it or wraps it.
    ///
    /// PORT: no Java counterpart (performance, 43a077f9).
    fn get<E: Send + Sync + 'static>(&self) -> Option<NestedSet<E>> {
        // SAFETY: the word is this cache's.
        unsafe { Self::find(self.0.load(Ordering::Acquire)) }
    }

    /// Records `set` unless a set of its element type is there already (a concurrent
    /// conversion won, with an object of the same identity); returns the recorded one.
    ///
    /// PORT: no Java counterpart (performance, 43a077f9).
    fn put<E: Send + Sync + 'static>(&self, set: NestedSet<E>) -> NestedSet<E> {
        let mut old = self.0.load(Ordering::Acquire);
        loop {
            // SAFETY: the word is this cache's.
            if let Some(existing) = unsafe { Self::find(old) } {
                return existing;
            }
            let held = tagged_set(set.clone().into_erased(), set_type::<E>() + SET_TAG);
            let new = if old.is_null() {
                held
            } else {
                let more = Box::into_raw(Box::new(MoreSets {
                    set: held,
                    next: old,
                }));
                tagged(more.cast(), MORE_TAG)
            };
            match self
                .0
                .compare_exchange(old, new, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return set,
                Err(current) => {
                    // SAFETY: `new` was not published; what it owns beyond `old` is freed here.
                    unsafe {
                        if !old.is_null() {
                            drop(Box::from_raw(untagged(new).cast::<MoreSets>()));
                        }
                        drop(NestedSet::<E>::from_erased(untagged_set(held)));
                    }
                    old = current;
                }
            }
        }
    }
}

/// The depset value; [`Depset`] when unfrozen, [`FrozenDepset`] when frozen.
#[derive(Debug, Trace, ProvidesStaticType, NoSerialize, Allocative)]
#[repr(C)]
pub struct DepsetGen<V: starlark::values::ValueLifetimeless> {
    /// The order, the Starlark type name of the elements (`None` when empty, Java
    /// `ElementType`), the depth and the children.
    node: DepsetNode<V>,
    /// See [`NestedSetCache`].
    #[allocative(skip)]
    #[trace(unsafe_ignore)]
    sets: NestedSetCache,
    /// The identity of the `NestedSet` object this depset stands for ([`DepsetGen::identity`]),
    /// decided when the node is made.
    #[allocative(skip)]
    #[trace(unsafe_ignore)]
    identity: u64,
}

starlark_complex_value!(pub Depset);

// SAFETY: `repr(C)`; `FrozenValue` and `Value` have the same size and alignment, `DepsetNode`
// and its slot are `repr(C)`, and `ThinDepsetArray<V>` is `repr(transparent)` over a `NonNull` pointer to an
// identically laid out heap buffer.
const _: () = {
    assert!(std::mem::size_of::<Value<'static>>() == std::mem::size_of::<FrozenValue>());
    assert!(std::mem::align_of::<Value<'static>>() == std::mem::align_of::<FrozenValue>());
};
unsafe impl<'v> Coerce<DepsetGen<Value<'v>>> for DepsetGen<FrozenValue> {}

impl FrozenDepset {
    /// A frozen depset node from its parts (for converting a `blaze_collect::NestedSet` into a
    /// depset with the same structure). `children` must mirror NestedSet's node shape.
    // W4-analysis: needed by blaze_analysis::rule::depsets (NestedSet -> depset).
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:120 Depset.<init>
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:161 Depset.of
    pub fn new_frozen(
        order: Order,
        elem_type: Option<&'static str>,
        depth: i32,
        children: DepsetChildren<FrozenValue>,
    ) -> FrozenDepset {
        // Route (c) for a wrap (`new_frozen_wrapping` renames it); else a node of a structure.
        let identity = match children {
            DepsetChildren::Empty => empty_set_identity(order),
            _ => new_set_identity(),
        };
        DepsetGen {
            node: DepsetNode::new(order, elem_type, depth, children),
            sets: NestedSetCache::default(),
            identity,
        }
    }

    /// [`FrozenDepset::new_frozen`] for a depset that wraps `set` (Java `Depset.of`: the
    /// depset's `getSet` gives `set` back).
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:161 Depset.of
    pub fn new_frozen_wrapping<E: Send + Sync + 'static>(
        order: Order,
        elem_type: Option<&'static str>,
        depth: i32,
        children: DepsetChildren<FrozenValue>,
        set: NestedSet<E>,
    ) -> FrozenDepset {
        let mut depset = Self::new_frozen(order, elem_type, depth, children);
        // Route (c): the depset is the set's (`getSet` gives `set` back, route (b)).
        depset.identity = set.identity();
        depset.sets.put(set);
        depset
    }
}

impl<V: starlark::values::ValueLifetimeless> DepsetGen<V> {
    /// The depset of a set that has an array.
    fn native_node<E: NativeElement>(set: &NestedSet<E>) -> DepsetGen<V> {
        let elem_type = ElemType::of(Some(E::STARLARK_TYPE));
        elem_type.set_native(|| Some(NativeDepsets::of::<E>()));
        let sets = NestedSetCache::default();
        sets.put(set.clone());
        DepsetGen {
            node: DepsetNode::native(set.get_order(), elem_type, set.get_approx_depth()),
            sets,
            identity: set.identity(),
        }
    }
}

impl FrozenDepset {
    /// [`Depset::of_native`] on a frozen heap.
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:161 Depset.of
    pub fn of_native_frozen<E: NativeElement>(
        heap: &FrozenHeap,
        set: &NestedSet<E>,
    ) -> FrozenValue {
        let children = match set.children_kind() {
            NestedSetKind::Empty => DepsetChildren::Empty,
            NestedSetKind::Leaf(e) => DepsetChildren::Leaf(e.to_frozen_value(heap)),
            NestedSetKind::Array => return heap.alloc(Self::native_node(set)),
        };
        let elem_type = (!set.is_empty()).then_some(E::STARLARK_TYPE);
        heap.alloc(Self::new_frozen_wrapping(
            set.get_order(),
            elem_type,
            set.get_approx_depth(),
            children,
            set.clone(),
        ))
    }
}

impl<'v> Freeze for Depset<'v> {
    type Frozen = FrozenDepset;
    fn freeze(self, freezer: &Freezer) -> FreezeResult<FrozenDepset> {
        let native = match self.node.kind {
            NATIVE => true,
            ARRAY | SHARED => {
                let native = self.node.elem_type.native();
                native.is_some_and(|native| (native.freeze)(&self, freezer))
            }
            _ => false,
        };
        if native {
            let DepsetNode {
                elem_type, depth, ..
            } = self.node;
            return Ok(DepsetGen {
                node: DepsetNode::native(self.node.order(), elem_type, depth),
                sets: self.sets,
                identity: self.identity,
            });
        }
        let f = |v: Value<'v>| freezer.freeze(v);
        let (order, elem_type) = (self.node.order(), self.node.elem_type.get());
        let depth = self.node.depth;
        let children = match self.node.into_children() {
            DepsetChildren::Empty => DepsetChildren::Empty,
            DepsetChildren::Leaf(v) => DepsetChildren::Leaf(f(v)?),
            DepsetChildren::Shared(v) => DepsetChildren::Shared(f(v)?),
            DepsetChildren::Array(a) => DepsetChildren::Array(a.freeze(f)?),
        };
        Ok(DepsetGen {
            node: DepsetNode::new(order, elem_type, depth, children),
            // The frozen copy is the same Java object: it keeps the sets and the identity.
            sets: self.sets,
            identity: self.identity,
        })
    }
}

/// A child, as a borrowed view over either representation.
#[derive(Clone, Copy)]
enum ChildRef<'v> {
    Leaf(Value<'v>),
    Array(Value<'v>),
}

/// The children of `array`, in order.
fn child_refs<'v, V: ValueLike<'v>>(
    array: &ThinDepsetArray<V>,
) -> impl ExactSizeIterator<Item = ChildRef<'v>> {
    array.items().enumerate().map(|(i, v)| {
        if array.is_array(i) {
            ChildRef::Array(v.to_value())
        } else {
            ChildRef::Leaf(v.to_value())
        }
    })
}

impl<'v, V: ValueLike<'v>> DepsetGen<V> {
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:309 Depset.getOrder
    pub fn order(&self) -> Order {
        self.node.order()
    }

    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:283 Depset.isEmpty
    pub fn is_empty(&self) -> bool {
        self.node.kind == EMPTY
    }

    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:361 NestedSet.isSingleton
    pub fn is_singleton(&self) -> bool {
        self.node.kind == LEAF
    }

    /// Java `Depset.getElementType().toString()`: "empty" or the element type name.
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:292 Depset.getElementType
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:441 Depset.ElementType.toString
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:451 Depset.ElementType.of
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:463 Depset.ElementType.getTypeClass
    pub fn element_type(&self) -> &'static str {
        self.node.elem_type.get().unwrap_or("empty")
    }

    /// Java `NestedSet.getApproxDepth`.
    pub fn approx_depth(&self) -> i32 {
        self.node.depth
    }

    /// The identity of the `NestedSet` object this depset wraps: what `Depset.equals` and
    /// `hashCode` compare (they delegate to the set, which has neither, so they are the set
    /// object's identity). Decided when the node was made (module documentation, routes (a) to
    /// (e)); an empty depset has its order's empty-set identity.
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:559 Depset.equals
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:554 Depset.hashCode
    pub fn identity(&self) -> u64 {
        self.identity
    }

    /// The array this node's children resolve to, with the identity of its owner, if any.
    fn array(&self) -> Option<(usize, Vec<ChildRef<'v>>)> {
        match self.node.children() {
            DepsetChildrenRef::Array(a) => {
                Some((self as *const Self as usize, child_refs(a).collect()))
            }
            DepsetChildrenRef::Shared(owner) => {
                Depset::from_value(owner.to_value()).and_then(|d| d.array())
            }
            DepsetChildrenRef::Native => unreachable!("read through `plain` or `native`"),
            _ => None,
        }
    }

    /// This depset, frozen or not.
    fn as_unfrozen(&self) -> &Depset<'v> {
        // SAFETY: `V` is `Value` or `FrozenValue`; see `Coerce` for `DepsetGen`.
        unsafe { &*std::ptr::from_ref(self).cast::<Depset<'v>>() }
    }

    /// How this depset's elements are held natively, if its elements are in an array and their
    /// type is a [`NativeElement`].
    fn native(&self) -> Option<&'static NativeDepsets> {
        match self.node.kind {
            ARRAY | SHARED | NATIVE => self.node.elem_type.native(),
            _ => None,
        }
    }

    /// For a depset that has only its native set, the same depset with its elements as values.
    fn plain(&self) -> Option<OwnedFrozenValue> {
        (self.node.kind == NATIVE).then(|| {
            let native = self.native().expect("the type of a native depset");
            (native.to_plain)(self.as_unfrozen())
        })
    }

    fn single_leaf(&self) -> Option<Value<'v>> {
        match self.node.children() {
            DepsetChildrenRef::Leaf(v) => Some(v.to_value()),
            _ => None,
        }
    }

    /// Java `Depset.toList` / `NestedSet.toList`: unique elements in traversal order. Those of a
    /// [`NativeElement`] type are values of `heap`.
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:245 Depset.toList
    pub fn to_list(&self, heap: Heap<'v>) -> starlark::Result<Vec<Value<'v>>> {
        if let Some(native) = self.native()
            && let Some(list) = (native.to_list)(self.as_unfrozen(), heap)
        {
            return Ok(list);
        }
        self.values_to_list()
    }

    /// `f` of each element of [`DepsetGen::to_list`], for a caller without a heap.
    pub fn map_elements<R>(
        &self,
        mut f: impl for<'x> FnMut(Value<'x>) -> R,
    ) -> starlark::Result<Vec<R>> {
        Heap::temp(|heap| {
            if let Some(native) = self.native() {
                // SAFETY: only the lifetime of the depset's own values changes, which outlive
                // this call; `f` keeps none of them.
                let this =
                    unsafe { std::mem::transmute::<&Depset<'v>, &Depset<'_>>(self.as_unfrozen()) };
                if let Some(list) = (native.to_list)(this, heap) {
                    return Ok(list.into_iter().map(&mut f).collect());
                }
            }
            Ok(self.values_to_list()?.into_iter().map(&mut f).collect())
        })
    }

    /// [`DepsetGen::to_list`] of a depset whose elements are values.
    fn values_to_list(&self) -> starlark::Result<Vec<Value<'v>>> {
        match self.node.children() {
            DepsetChildrenRef::Empty => Ok(Vec::new()),
            DepsetChildrenRef::Leaf(v) => Ok(vec![v.to_value()]),
            _ => {
                let (id, array) = self.array().expect("array");
                array_to_list(id, array, self.order())
            }
        }
    }

    /// Java `Depset.getDebugAttributes`: the order's Starlark name, the direct elements
    /// (`NestedSet.getLeaves`) and the depsets whose arrays are the transitive members
    /// (`NestedSet.getNonLeaves`, each Java's `new NestedSet<>(getOrder(), depth, array)`; see
    /// [`nested_set_of_array_to_list`]). Values that the depset does not have are on `heap`.
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:331 Depset.getDebugAttributes
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:713 NestedSet.getLeaves
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:693 NestedSet.getNonLeaves
    pub fn debug_attributes(
        &self,
        heap: Heap<'v>,
    ) -> (&'static str, Vec<Value<'v>>, Vec<Value<'v>>) {
        if let Some(plain) = self.plain() {
            let plain = heap.access_owned_frozen_value(&plain);
            let plain = Depset::from_value(plain).expect("depset");
            return plain.debug_attributes(heap);
        }
        let order = self.order().get_starlark_name();
        match self.node.children() {
            // EMPTY_CHILDREN is an empty array.
            DepsetChildrenRef::Empty => (order, Vec::new(), Vec::new()),
            // A singleton: `ImmutableList.of(children)`, and no non-leaves.
            DepsetChildrenRef::Leaf(v) => (order, vec![v.to_value()], Vec::new()),
            _ => {
                let (_, array) = self.array().expect("array");
                let mut leaves = Vec::new();
                let mut non_leaves = Vec::new();
                for child in array {
                    match child {
                        ChildRef::Leaf(v) => leaves.push(v),
                        // A frozen child of an unfrozen depset may be native.
                        ChildRef::Array(d) => non_leaves.push(
                            match Depset::from_value(d).expect("depset child").plain() {
                                Some(plain) => heap.access_owned_frozen_value(&plain),
                                None => d,
                            },
                        ),
                    }
                }
                (order, leaves, non_leaves)
            }
        }
    }
}

/// `NestedSet.toList` of the set Java's `getNonLeaves` makes of a nested array: the elements of
/// the array `owner` (a depset node owning or sharing it) in the traversal of `order` (the
/// parent's order, not the owner's). `owner` is one of [`DepsetGen::debug_attributes`].
// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:693 NestedSet.getNonLeaves
pub fn nested_set_of_array_to_list<'v>(
    owner: Value<'v>,
    order: Order,
) -> starlark::Result<Vec<Value<'v>>> {
    match Depset::from_value(owner).and_then(|d| d.array()) {
        Some((id, array)) => array_to_list(id, array, order),
        None => Ok(Vec::new()),
    }
}

/// The array of depset node `d` (see [`DepsetGen::array`]) with its first child's index, unless
/// `sets` has it already.
fn unvisited_array<'v>(
    d: Value<'v>,
    sets: &mut SmallSet<usize>,
) -> Option<(&'v ThinDepsetArray<Value<'v>>, usize)> {
    let mut d = Depset::from_value(d).expect("depset child");
    loop {
        match d.node.children() {
            DepsetChildrenRef::Array(array) => {
                return sets
                    .insert(d as *const Depset<'v> as usize)
                    .then_some((array, 0));
            }
            DepsetChildrenRef::Shared(owner) => d = Depset::from_value(*owner)?,
            _ => return None,
        }
    }
}

/// The unique elements of the array `id` in the traversal of `order` (Java `NestedSet.toList`).
// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java NestedSet.toList
fn array_to_list<'v>(
    id: usize,
    array: Vec<ChildRef<'v>>,
    order: Order,
) -> starlark::Result<Vec<Value<'v>>> {
    // Java: NestedSet.expand / walk (iterative, same visiting order).
    let mut members: SmallSet<Value<'v>> = SmallSet::new();
    let mut sets: SmallSet<usize> = SmallSet::new();
    sets.insert(id);
    let mut stack: Vec<(&'v ThinDepsetArray<Value<'v>>, usize)> = Vec::new();
    for child in array {
        match child {
            ChildRef::Array(d) => stack.extend(unvisited_array(d, &mut sets)),
            ChildRef::Leaf(e) => {
                members.insert_hashed(e.get_hashed()?);
            }
        }
        while let Some((array, next)) = stack.last_mut() {
            let i = *next;
            let Some(child) = array.get(i) else {
                stack.pop();
                continue;
            };
            *next += 1;
            if array.is_array(i) {
                stack.extend(unvisited_array(child, &mut sets));
            } else {
                members.insert_hashed(child.get_hashed()?);
            }
        }
    }
    let mut list: Vec<Value<'v>> = members.into_iter().collect();
    if order == Order::LINK_ORDER {
        list.reverse();
    }
    Ok(list)
}

/// The memo of [`DepsetGen::to_nested_set_with_memo`]: the conversion of each depset node, keyed
/// by the node's identity token ([`DepsetGen::identity`], never reused), and the heaps that keep
/// those nodes alive, pinned once each until [`DepsetMemo::clear`]. Memory: no cost per entry beyond the entry itself; one `FrozenHeapRef`
/// (a pointer, plus its set slot) per distinct owner heap, and that heap is kept alive until the
/// memo is cleared.
///
/// PORT: no Java counterpart (performance, 43a077f9).
pub struct DepsetMemo<E> {
    map: blaze_util::FastHashMap<u64, NestedSet<E>>,
    pins: blaze_util::FastHashSet<FrozenHeapRef>,
}

impl<E> Default for DepsetMemo<E> {
    fn default() -> Self {
        DepsetMemo {
            map: blaze_util::FastHashMap::default(),
            pins: blaze_util::FastHashSet::default(),
        }
    }
}

impl<E> DepsetMemo<E> {
    /// Drops every entry, then the pinned heaps.
    pub fn clear(&mut self) {
        self.map.clear();
        self.pins.clear();
    }

    /// Whether the memo pins `heap`.
    pub fn pins(&self, heap: &FrozenHeapRef) -> bool {
        self.pins.contains(heap)
    }

    /// The number of memoized depset nodes.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Whether no depset node is memoized.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// In the [`NestedSetCache`] of a native depset that was converted to another element type: the
/// same depset with its elements as values ([`DepsetGen::plain`]). Kept so that an element given
/// to a conversion function does not end before the depset. Its heap references no other one.
#[derive(Clone)]
struct PlainForm(OwnedFrozenValue);

impl PartialEq for PlainForm {
    fn eq(&self, other: &Self) -> bool {
        self.0.value().ptr_eq(other.0.value())
    }
}

impl Eq for PlainForm {}

impl std::hash::Hash for PlainForm {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.owner().hash(state);
    }
}

impl<'v, V: ValueLike<'v>> DepsetGen<V> {
    /// `convert` of a native depset to another element type, through its elements as values. The
    /// values live as long as the depset's node, as the elements of any other depset do
    /// ([`PlainForm`]); a heap that is not the node's does not keep them. The result is not the depset's: the caller names it.
    fn convert_plain<E: Clone>(
        &self,
        convert: &mut dyn FnMut(&'v Depset<'v>) -> starlark::Result<NestedSet<E>>,
    ) -> starlark::Result<NestedSet<E>> {
        let plain = self.sets.get::<PlainForm>().unwrap_or_else(|| {
            let mut b = NestedSetBuilder::new_builder(Order::STABLE_ORDER);
            b.add(PlainForm(self.plain().expect("a native depset")));
            // The one that is kept, if another thread was first.
            self.sets.put(b.build_new_object())
        });
        // SAFETY: the node's cache keeps the value's heap until the node's own end.
        let value: Value<'v> =
            unsafe { plain.get_singleton().0.unchecked_frozen_value() }.to_value();
        let set = convert(Depset::from_value(value).expect("depset"))?;
        // Another object over the same children.
        let depth = set.get_approx_depth();
        Ok(NestedSet::over_children_of(self.order(), depth, &set))
    }

    /// Rebuilds this depset as a `blaze_collect::NestedSet<E>` with the same structure (so the
    /// same `to_list` order), converting each element with `f`. Shared sub-depsets are converted
    /// once per call.
    pub fn to_nested_set<E: Clone + Eq + std::hash::Hash + 'static>(
        &self,
        f: &mut dyn FnMut(Value<'v>) -> starlark::Result<E>,
    ) -> starlark::Result<NestedSet<E>> {
        let mut memo: blaze_util::FastHashMap<u64, NestedSet<E>> =
            blaze_util::FastHashMap::default();
        self.to_nested_set_memo(f, &mut memo)
    }

    /// Like [`DepsetGen::to_nested_set`], with a memo kept across calls ([`DepsetMemo`]),
    /// preserving `NestedSet` DAG sharing without creating `FrozenHeap` reference cycles.
    ///
    /// `owner` must keep this depset alive (the heap of a frozen value that holds it, or that
    /// references the heap holding it): every node the conversion visits is reachable from this
    /// depset, so it lives as long as `owner`. The memo pins `owner` until it is cleared (review
    /// 2026-12-12 F-9). The entries are keyed by identity tokens, which are never reused, so a
    /// freed node's entry can no longer be taken by another node; the pin now only keeps the
    /// visited nodes alive while their entries exist. The condition on `owner` is not asserted:
    /// starlark-rust cannot tell whether an address belongs to a heap, and the one caller
    /// converts only a frozen root under that root's own heap (`args.rs`, a runtime condition
    /// there).
    ///
    /// PORT: no Java counterpart (performance, 43a077f9).
    pub fn to_nested_set_with_memo<E: Clone + Eq + std::hash::Hash + 'static>(
        &self,
        owner: &FrozenHeapRef,
        memo: &mut DepsetMemo<E>,
        f: &mut dyn FnMut(Value<'v>) -> starlark::Result<E>,
    ) -> starlark::Result<NestedSet<E>> {
        if !memo.pins.contains(owner) {
            memo.pins.insert(owner.clone());
        }
        self.to_nested_set_memo(f, &mut memo.map)
    }

    fn to_nested_set_memo<E: Clone + Eq + std::hash::Hash + 'static>(
        &self,
        f: &mut dyn FnMut(Value<'v>) -> starlark::Result<E>,
        memo: &mut blaze_util::FastHashMap<u64, NestedSet<E>>,
    ) -> starlark::Result<NestedSet<E>> {
        // Keyed by the node's identity (never reused; the empty depsets of an order share one,
        // and all convert to the empty set).
        let key = self.identity;
        if let Some(s) = memo.get(&key) {
            return Ok(s.clone());
        }
        let s = match self.node.children() {
            DepsetChildrenRef::Native => {
                self.convert_plain(&mut |plain| plain.to_nested_set_memo(f, memo))?
            }
            DepsetChildrenRef::Empty => self.order().empty_set(),
            DepsetChildrenRef::Leaf(v) => {
                let mut b = NestedSetBuilder::new_builder(self.order());
                b.add(f(v.to_value())?);
                b.build_new_object()
            }
            DepsetChildrenRef::Shared(owner) => {
                let owner_set = Depset::from_value(owner.to_value())
                    .unwrap()
                    .to_nested_set_memo(f, memo)?;
                NestedSet::over_children_of(self.order(), self.node.depth, &owner_set)
            }
            DepsetChildrenRef::Array(array) => {
                let array = child_refs(array);
                let mut entries = Vec::with_capacity(array.len());
                for c in array {
                    entries.push(match c {
                        ChildRef::Leaf(e) => NestedSetChild::Leaf(f(e)?),
                        ChildRef::Array(d) => NestedSetChild::Set(
                            Depset::from_value(d).unwrap().to_nested_set_memo(f, memo)?,
                        ),
                    });
                }
                NestedSet::over_array_entries(self.order(), self.node.depth, entries)
            }
        };
        // Route (b): a new object named with the depset's identity.
        let s = s.with_identity(self.identity);
        memo.insert(key, s.clone());
        Ok(s)
    }

    /// [`DepsetGen::to_nested_set`] that keeps the result in the depset node
    /// ([`NestedSetCache`]), so that one depset node always converts to the same `NestedSet` node
    /// (Java: a `Depset` wraps one `NestedSet` object and `getSet` returns it; sub-depsets share
    /// their `Object[]`). The node is made over its own array, entry by entry in order, with the
    /// arrays of the converted sub-depsets ([`NestedSet::over_array_entries`]); a node whose
    /// children are another depset's array ([`DepsetChildren::Shared`]) is a new object over that
    /// depset's converted children ([`NestedSet::over_children_of`]), as the Java constructor
    /// dereferences a lone nested array. Neither deduplicates entries or checks orders: Java made
    /// the array once, when the depset was made (review 2026-12-13, N-9 and N-10).
    // W4-analysis: needed by blaze_analysis::rule::depsets (Depset.getSet identity reaches
    // aquery through ActionGraphDump's KnownNestedSets).
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:207 Depset.getSet
    pub fn to_nested_set_cached<E: Clone + Eq + std::hash::Hash + Send + Sync + 'static>(
        &self,
        f: &mut dyn FnMut(Value<'v>) -> starlark::Result<E>,
    ) -> starlark::Result<NestedSet<E>> {
        if let Some(s) = self.sets.get::<E>() {
            return Ok(s);
        }
        let s = match self.node.children() {
            DepsetChildrenRef::Native => {
                self.convert_plain(&mut |plain| plain.to_nested_set_cached(f))?
            }
            DepsetChildrenRef::Empty => self.order().empty_set(),
            DepsetChildrenRef::Leaf(v) => {
                let mut b = NestedSetBuilder::new_builder(self.order());
                b.add(f(v.to_value())?);
                b.build_new_object()
            }
            DepsetChildrenRef::Shared(owner) => {
                let owner_set = Depset::from_value(owner.to_value())
                    .unwrap()
                    .to_nested_set_cached(f)?;
                NestedSet::over_children_of(self.order(), self.node.depth, &owner_set)
            }
            DepsetChildrenRef::Array(array) => {
                let array = child_refs(array);
                let mut entries = Vec::with_capacity(array.len());
                for c in array {
                    entries.push(match c {
                        ChildRef::Leaf(e) => NestedSetChild::Leaf(f(e)?),
                        ChildRef::Array(d) => NestedSetChild::Set(
                            Depset::from_value(d).unwrap().to_nested_set_cached(f)?,
                        ),
                    });
                }
                NestedSet::over_array_entries(self.order(), self.node.depth, entries)
            }
        };
        // Route (b): a new object named with the depset's identity (a wrap returned its set
        // above).
        Ok(self.sets.put(s.with_identity(self.identity)))
    }
}

// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:318 Depset.repr
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:304 Depset.toString
impl<'v, V: ValueLike<'v>> fmt::Display for DepsetGen<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "depset([")?;
        if let Ok(list) = self.map_elements(|v| v.to_repr()) {
            write!(f, "{}", list.join(", "))?;
        }
        write!(f, "]")?;
        if self.order() != Order::STABLE_ORDER {
            write!(f, ", order = \"{}\"", self.order().get_starlark_name())?;
        }
        write!(f, ")")
    }
}

#[starlark_value(type = "depset")]
impl<'v, V: ValueLike<'v>> StarlarkValue<'v> for DepsetGen<V>
where
    Self: ProvidesStaticType<'v>,
{
    fn get_methods() -> Option<&'static Methods> {
        static RES: MethodsStatic = MethodsStatic::new("depset", depset_methods);
        Some(RES.methods())
    }

    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:287 Depset.truth
    fn to_bool(&self) -> bool {
        !self.is_empty()
    }

    // Java: Depset.equals is the identity of the wrapped NestedSet object.
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:559 Depset.equals
    fn equals(&self, other: Value<'v>) -> starlark::Result<bool> {
        let Some(o) = Depset::from_value(other) else {
            return Ok(false);
        };
        Ok(self.identity == o.identity)
    }

    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:554 Depset.hashCode
    fn write_hash(&self, hasher: &mut starlark_map::StarlarkHasher) -> starlark::Result<()> {
        use std::hash::Hash;
        self.identity.hash(hasher);
        Ok(())
    }

    fn compare(&self, other: Value<'v>) -> starlark::Result<std::cmp::Ordering> {
        Err(err(format!(
            "unsupported comparison: depset <=> {}",
            other.get_type()
        )))
    }

    fn provide(&'v self, demand: &mut Demand<'_, 'v>) {
        // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:313 Depset.isImmutable
        demand.provide_value(DeeplyImmutable);
    }
}

#[starlark_module]
fn depset_methods(builder: &mut MethodsBuilder) {
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:338 Depset.toListForStarlark
    fn to_list<'v>(this: Value<'v>, heap: Heap<'v>) -> starlark::Result<Value<'v>> {
        let d = Depset::from_value(this).expect("depset");
        Ok(heap.alloc(AllocList(d.to_list(heap)?)))
    }
}

// -------------------------------------------------------------------------------------------
// Construction

/// Empty depsets, one per order, shared like Java's `Order.emptyDepset()`.
static EMPTY_DEPSETS: LazyLock<Vec<OwnedFrozenValue>> = LazyLock::new(|| {
    let heap = FrozenHeap::new();
    let values: Vec<FrozenValue> = Order::VALUES
        .iter()
        .map(|o| {
            heap.alloc(DepsetGen::<FrozenValue> {
                node: DepsetNode::new(*o, None, 0, DepsetChildren::Empty),
                sets: NestedSetCache::default(),
                identity: empty_set_identity(*o),
            })
        })
        .collect();
    let heap = heap.into_ref();
    values
        .into_iter()
        // SAFETY: the values live on `heap`, which each OwnedFrozenValue keeps alive.
        .map(|v| unsafe { OwnedFrozenValue::new(heap.clone(), v) })
        .collect()
});

/// Java `Order.emptyDepset()` for an evaluation's heap.
pub fn empty_depset<'v>(order: Order, eval: &Evaluator<'v, '_, '_>) -> Value<'v> {
    let owned = &EMPTY_DEPSETS[order.ordinal() as usize];
    // SAFETY: adds the static heap as a reference of the evaluation's frozen heap.
    Value::new_frozen(unsafe { owned.owned_frozen_value(eval.frozen_heap()) })
}

// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:125 Depset.checkElement
fn check_element(x: Value, strict: bool) -> starlark::Result<()> {
    if strict && !is_immutable(x) {
        return Err(err("depset elements must not be mutable values".to_owned()));
    }
    let t = x.get_type();
    if t == "list" || t == "dict" {
        return Err(err(format!("depsets cannot contain items of type '{t}'")));
    }
    Ok(())
}

// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:181 Depset.checkType
fn check_type(
    existing: Option<&'static str>,
    new: &'static str,
) -> starlark::Result<Option<&'static str>> {
    match existing {
        None => Ok(Some(new)),
        Some(e) if e == new => Ok(Some(new)),
        Some(e) => Err(err(format!(
            "cannot add an item of type '{new}' to a depset of '{e}'"
        ))),
    }
}

impl<'v> Depset<'v> {
    /// `Depset.of(set)`: the depset of a native set, as a value of `heap`. It has the set's
    /// identity, and its set is `set`.
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:161 Depset.of
    pub fn of_native<E: NativeElement>(heap: Heap<'v>, set: &NestedSet<E>) -> Value<'v> {
        let children = match set.children_kind() {
            NestedSetKind::Empty => DepsetChildren::Empty,
            NestedSetKind::Leaf(e) => DepsetChildren::Leaf(e.to_value(heap)),
            NestedSetKind::Array => return heap.alloc(Self::native_node(set)),
        };
        let elem_type = (!set.is_empty()).then_some(E::STARLARK_TYPE);
        let depset = DepsetGen {
            node: DepsetNode::new(set.get_order(), elem_type, set.get_approx_depth(), children),
            sets: NestedSetCache::default(),
            identity: set.identity(),
        };
        depset.sets.put(set.clone());
        heap.alloc(depset)
    }

    /// Java: Depset.fromDirectAndTransitive, followed by NestedSetBuilder.build and the
    /// NestedSet constructor.
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:353 Depset.fromDirectAndTransitive
    pub fn from_direct_and_transitive(
        order: Order,
        direct: &[Value<'v>],
        transitive: &[Value<'v>],
        strict: bool,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let mut elem_type: Option<&'static str> = None;
        for x in direct {
            check_element(*x, strict)?;
            elem_type = check_type(elem_type, x.get_type())?;
        }
        if let Some(x) = direct.first() {
            ElemType::of(elem_type).set_native(|| x.request_value::<NativeDepsets>());
        }
        // NestedSetBuilder.addAll: a LinkedHashSet of direct items.
        let mut items: SmallSet<Value<'v>> = SmallSet::new();
        for x in direct {
            items.insert_hashed(x.get_hashed()?);
        }
        // NestedSetBuilder.addTransitive: deduplicated by identity; LINK_ORDER reverses.
        let mut trans: Vec<(Value<'v>, &'v Depset<'v>)> = Vec::new();
        let mut seen: HashSet<u64> = HashSet::default();
        for x in transitive {
            let d = Depset::from_value(*x).ok_or_else(|| {
                err(format!(
                    "at index 0 of transitive, got element of type {}, want depset",
                    x.get_type()
                ))
            })?;
            if d.is_empty() {
                continue;
            }
            elem_type = check_type(elem_type, d.element_type())?;
            if !order.is_compatible(d.order()) {
                return Err(err(format!(
                    "Order '{}' is incompatible with order '{}'",
                    order.get_starlark_name(),
                    d.order().get_starlark_name()
                )));
            }
            // Java: DefaultNestedSetBuilder keys a LinkedHashSet by NestedSet equality (the set
            // object's identity); LinkOrderNestedSetBuilder keeps a list.
            let id = d.identity();
            if order == Order::LINK_ORDER || seen.insert(id) {
                trans.push((*x, d));
            }
        }
        if order == Order::LINK_ORDER && trans.len() > 1 {
            // Java: LinkOrderNestedSetBuilder.getTransitive — reversed, then deduplicated.
            let mut out = Vec::new();
            let mut seen = HashSet::default();
            for &(v, d) in trans.iter().rev() {
                let id = d.identity();
                if seen.insert(id) {
                    out.push((v, d));
                }
            }
            trans = out;
        }
        if items.is_empty() && trans.is_empty() {
            return Ok(empty_depset(order, eval));
        }

        // NestedSetBuilder.build: reuse a single transitive set.
        if trans.len() == 1 && items.len() <= 1 {
            let (val, c) = trans[0];
            if c.order() == order
                && (items.is_empty()
                    || c.single_leaf()
                        .is_some_and(|l| l.equals(*items.iter().next().unwrap()).unwrap_or(false)))
            {
                return Ok(val);
            }
        }

        // NestedSet.<init>(order, direct, transitive)
        let direct_order: Vec<Value<'v>> = if order == Order::LINK_ORDER {
            items.iter().rev().copied().collect()
        } else {
            items.iter().copied().collect()
        };
        let preorder = order == Order::NAIVE_LINK_ORDER;
        enum Already<'v> {
            Nothing,
            Direct,
            Hoisted(SmallSet<Value<'v>>),
        }
        let mut already = Already::Nothing;
        let mut children: Vec<DepsetChild<Value<'v>>> = Vec::new();
        let mut approx_depth = 0;
        for pass in 0..=1 {
            if (pass == 0) == preorder && !items.is_empty() {
                for m in &direct_order {
                    let contained = match &already {
                        Already::Nothing => false,
                        Already::Direct => items.contains_hashed(m.get_hashed()?.as_ref()),
                        Already::Hoisted(h) => h.contains_hashed(m.get_hashed()?.as_ref()),
                    };
                    if !contained {
                        children.push(DepsetChild::Leaf(*m));
                        approx_depth = approx_depth.max(2);
                    }
                }
                already = Already::Direct;
            } else if (pass == 1) == preorder && !trans.is_empty() {
                let mut hoisted: Option<SmallSet<Value<'v>>> = None;
                for &(val, d) in &trans {
                    approx_depth = approx_depth.max(1 + d.approx_depth());
                    match d.node.children() {
                        DepsetChildrenRef::Array(_) | DepsetChildrenRef::Native => {
                            children.push(DepsetChild::Array(val))
                        }
                        DepsetChildrenRef::Shared(owner) => {
                            children.push(DepsetChild::Array(*owner))
                        }
                        DepsetChildrenRef::Leaf(c) => {
                            let hashed_c = c.get_hashed()?;
                            let contained = match &already {
                                Already::Nothing => false,
                                Already::Direct => items.contains_hashed(hashed_c.as_ref()),
                                Already::Hoisted(h) => h.contains_hashed(hashed_c.as_ref()),
                            };
                            if !contained {
                                let h = hoisted.get_or_insert_with(SmallSet::new);
                                if h.insert_hashed(hashed_c) {
                                    children.push(DepsetChild::Leaf(*c));
                                }
                            }
                        }
                        DepsetChildrenRef::Empty => {
                            unreachable!("empty transitive sets are skipped")
                        }
                    }
                }
                already = match hoisted {
                    None => Already::Nothing,
                    Some(h) => Already::Hoisted(h),
                };
            }
        }
        let children = match children.len() {
            0 => {
                approx_depth = 0;
                DepsetChildren::Empty
            }
            1 => {
                approx_depth -= 1;
                match children.pop().unwrap() {
                    DepsetChild::Leaf(v) => DepsetChildren::Leaf(v),
                    DepsetChild::Array(owner) => DepsetChildren::Shared(owner),
                }
            }
            _ => DepsetChildren::from_array(children),
        };
        // Route (a): not a reuse, so a new set object.
        let identity = match children {
            DepsetChildren::Empty => empty_set_identity(order),
            _ => new_set_identity(),
        };
        Ok(eval.heap().alloc(DepsetGen {
            node: DepsetNode::new(order, elem_type, approx_depth, children),
            sets: NestedSetCache::default(),
            identity,
        }))
    }
}

/// `x` as a sequence for `depset()`'s `direct`/`transitive` (Java `Sequence.noneableCast`).
fn sequence<'v>(x: Value<'v>, what: &str) -> starlark::Result<Vec<Value<'v>>> {
    if x.is_none() {
        return Ok(Vec::new());
    }
    if let Some(l) = ListRef::from_value(x) {
        return Ok(l.content().to_vec());
    }
    if let Some(t) = TupleRef::from_value(x) {
        return Ok(t.content().to_vec());
    }
    // A binding error (Java checkParamValue): Bazel locates it at the call's enclosing statement
    // when the call has named arguments (starlark patch 0061).
    Err(starlark::values::bazel_argument_binding_error(format!(
        "in call to depset(), parameter '{what}' got value of type '{}', want 'sequence or NoneType'",
        x.get_type()
    )))
}

/// Registers `depset` (Java `Depset.DepsetLibrary`, in the BUILD and .bzl environments).
#[starlark_module]
// PORT: skipped (rust-idiom): a depset's element type is its elements' Starlark type name here; the typed views are checked by their users ("got a depset of ..."): Depset.getSet, Depset.toList, Depset.cast, Depset.noneableCast
// PORT: skipped (rust-idiom): a depset's element type is its elements' Starlark type name here; the typed views are checked by their users ("got a depset of ..."): Depset.getElementClass, Depset.canBeCastTo
// PORT: skipped (rust-idiom): the element type is a &'static str compared by string equality (Depset.java:512/:517; the depset's own equals and hashCode, Depset.java:554/:559, are ported on its identity token): Depset.ElementType.equals, Depset.ElementType.hashCode
pub fn register_depset(builder: &mut GlobalsBuilder) {
    /// Java: Depset.java DepsetLibrary.depset and Depset.depset
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:571 Depset.DepsetLibrary.depset
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:523 Depset.depset
    fn depset<'v>(
        #[starlark(default = NoneOr::None)] direct: NoneOr<Value<'v>>,
        #[starlark(default = "default")] order: &str,
        #[starlark(require = named, default = NoneOr::None)] transitive: NoneOr<Value<'v>>,
        eval: &mut Evaluator<'v, '_, '_>,
    ) -> starlark::Result<Value<'v>> {
        let order = Order::parse(order).map_err(|e| err(e.to_string()))?;
        let direct = sequence(direct.into_option().unwrap_or(Value::new_none()), "direct")?;
        let transitive_v = transitive.into_option().unwrap_or(Value::new_none());
        let transitive = if transitive_v.is_none() {
            Vec::new()
        } else {
            let items = UnpackListOrTuple::<Value>::unpack_value_opt(transitive_v).ok_or_else(
                || {
                    // Java checkParamValue: `@Param(allowedTypes = {Sequence, NoneType})`
                    // (StarlarkBuiltinsApi DepsetLibrary.depset; the generated table's text).
                    starlark::values::bazel_argument_binding_error(format!(
                        "in call to depset(), parameter 'transitive' got value of type '{}', want 'sequence or NoneType'",
                        transitive_v.get_type()
                    ))
                },
            )?;
            for (i, t) in items.items.iter().enumerate() {
                if Depset::from_value(*t).is_none() {
                    return Err(err(format!(
                        "at index {i} of transitive, got element of type {}, want depset",
                        t.get_type()
                    )));
                }
            }
            items.items
        };
        let (strict, limit) = match ThreadContext::get(eval) {
            Ok(cx) => (
                cx.semantics.incompatible_always_check_depset_elements,
                cx.semantics.nested_set_depth_limit,
            ),
            Err(_) => (true, 3500),
        };
        let result = Depset::from_direct_and_transitive(order, &direct, &transitive, strict, eval)?;
        let depth = Depset::from_value(result).unwrap().approx_depth();
        if depth > limit {
            return Err(err(format!("depset depth {depth} exceeds limit ({limit})")));
        }
        Ok(result)
    }
}
