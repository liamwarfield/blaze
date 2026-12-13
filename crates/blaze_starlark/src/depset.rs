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

use std::alloc::Layout;
use std::collections::HashSet;
use std::fmt;
use std::marker::PhantomData;
use std::ptr::NonNull;
use std::sync::LazyLock;
use std::sync::atomic::AtomicPtr;
use std::sync::atomic::Ordering;

use allocative::Allocative;
use blaze_collect::NestedSet;
use blaze_collect::NestedSetBuilder;
use blaze_collect::Order;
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

use crate::structs::DeeplyImmutable;
use crate::structs::is_immutable;
use crate::thread::ThreadContext;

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
    len: u32,
    /// When `len <= 32`, bit `i` is 1 iff child `i` is `DepsetChild::Array`.
    /// When `len > 32`, the bitmap lives in `[u64; len.div_ceil(64)]` immediately after `[V; len]`.
    inline_mask: u32,
}

/// Compact 8-byte thin pointer to a single-allocation array of depset children:
/// `[DepsetArrayHeader, V; len, optional [u64; ceil(len/64)]]`.
///
/// Stores each `V` in 8 bytes instead of 16 bytes for `DepsetChild<V>`, and stores the
/// `is_array` tag in 1 bit per child (inline in the 8-byte header for `len <= 32`).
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
    fn layout_offsets(len: usize) -> (Layout, usize, usize) {
        assert!(len <= u32::MAX as usize, "depset array too large");
        let header = Layout::new::<DepsetArrayHeader>();
        let items = Layout::array::<V>(len).expect("depset array layout overflow");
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
        let (layout, items_off, bits_off) = Self::layout_offsets(len);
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
        unsafe { (*self.ptr.as_ptr()).len as usize }
    }

    fn items(&self) -> &[V] {
        let len = self.len();
        let (_, items_off, _) = Self::layout_offsets(len);
        unsafe {
            let items_ptr = (self.ptr.as_ptr() as *const u8).add(items_off) as *const V;
            std::slice::from_raw_parts(items_ptr, len)
        }
    }

    fn items_mut(&mut self) -> &mut [V] {
        let len = self.len();
        let (_, items_off, _) = Self::layout_offsets(len);
        unsafe {
            let items_ptr = (self.ptr.as_ptr() as *mut u8).add(items_off) as *mut V;
            std::slice::from_raw_parts_mut(items_ptr, len)
        }
    }

    fn is_array(&self, idx: usize) -> bool {
        let len = self.len();
        debug_assert!(idx < len);
        if len <= 32 {
            let mask = unsafe { (*self.ptr.as_ptr()).inline_mask };
            (mask & (1u32 << idx)) != 0
        } else {
            let (_, _, bits_off) = Self::layout_offsets(len);
            unsafe {
                let bits_ptr = (self.ptr.as_ptr() as *const u8).add(bits_off) as *const u64;
                ((*bits_ptr.add(idx / 64)) & (1u64 << (idx % 64))) != 0
            }
        }
    }

    fn try_map<U: starlark::values::ValueLifetimeless, E>(
        self,
        mut f: impl FnMut(V) -> Result<U, E>,
    ) -> Result<ThinDepsetArray<U>, E>
    where
        V: Copy,
    {
        let len = self.len();
        let (layout, items_off, bits_off) = ThinDepsetArray::<U>::layout_offsets(len);
        let raw = unsafe { std::alloc::alloc(layout) };
        let Some(ptr) = NonNull::new(raw as *mut DepsetArrayHeader) else {
            std::alloc::handle_alloc_error(layout);
        };

        struct Guard<U> {
            raw: *mut u8,
            layout: Layout,
            items_ptr: *mut U,
            written: usize,
        }
        impl<U> Drop for Guard<U> {
            fn drop(&mut self) {
                unsafe {
                    for i in 0..self.written {
                        self.items_ptr.add(i).drop_in_place();
                    }
                    std::alloc::dealloc(self.raw, self.layout);
                }
            }
        }

        unsafe {
            let src_hdr = &*self.ptr.as_ptr();
            ptr.as_ptr().write(DepsetArrayHeader {
                len: src_hdr.len,
                inline_mask: src_hdr.inline_mask,
            });
            if len > 32 {
                let words = len.div_ceil(64);
                let (_, _, src_bits_off) = Self::layout_offsets(len);
                let src_bits = (self.ptr.as_ptr() as *const u8).add(src_bits_off) as *const u64;
                let dst_bits = raw.add(bits_off) as *mut u64;
                std::ptr::copy_nonoverlapping(src_bits, dst_bits, words);
            }
            let items_ptr = raw.add(items_off) as *mut U;
            let mut guard = Guard {
                raw,
                layout,
                items_ptr,
                written: 0,
            };
            for (i, &v) in self.items().iter().enumerate() {
                let u = f(v)?;
                items_ptr.add(i).write(u);
                guard.written = i + 1;
            }
            std::mem::forget(guard);
        }
        Ok(ThinDepsetArray {
            ptr,
            _marker: PhantomData,
        })
    }
}

impl<V: starlark::values::ValueLifetimeless + Clone> Clone for ThinDepsetArray<V> {
    fn clone(&self) -> Self {
        let len = self.len();
        let (layout, items_off, bits_off) = Self::layout_offsets(len);
        let raw = unsafe { std::alloc::alloc(layout) };
        let Some(ptr) = NonNull::new(raw as *mut DepsetArrayHeader) else {
            std::alloc::handle_alloc_error(layout);
        };
        unsafe {
            let src_hdr = &*self.ptr.as_ptr();
            ptr.as_ptr().write(DepsetArrayHeader {
                len: src_hdr.len,
                inline_mask: src_hdr.inline_mask,
            });
            if len > 32 {
                let words = len.div_ceil(64);
                let src_bits = (self.ptr.as_ptr() as *const u8).add(bits_off) as *const u64;
                let dst_bits = raw.add(bits_off) as *mut u64;
                std::ptr::copy_nonoverlapping(src_bits, dst_bits, words);
            }
            let items_ptr = raw.add(items_off) as *mut V;
            for (i, v) in self.items().iter().enumerate() {
                items_ptr.add(i).write(v.clone());
            }
        }
        Self {
            ptr,
            _marker: PhantomData,
        }
    }
}

impl<V: starlark::values::ValueLifetimeless + fmt::Debug> fmt::Debug for ThinDepsetArray<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut list = f.debug_list();
        for (i, v) in self.items().iter().enumerate() {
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
        let len = self.len();
        let (layout, items_off, _) = Self::layout_offsets(len);
        unsafe {
            if std::mem::needs_drop::<V>() {
                let items_ptr = (self.ptr.as_ptr() as *mut u8).add(items_off) as *mut V;
                for i in 0..len {
                    items_ptr.add(i).drop_in_place();
                }
            }
            std::alloc::dealloc(self.ptr.as_ptr() as *mut u8, layout);
        }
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
        let (layout, _, _) = Self::layout_offsets(self.len());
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

/// Compact cache storage for `NestedSetCache`: almost every depset has 0 or 1 cached `NestedSet`,
/// so storing 0/1 inline avoids allocating a `Vec` on the heap.
///
/// PORT: no Java counterpart (performance, 43a077f9).
#[derive(Default)]
enum CacheEntries {
    #[default]
    Empty,
    One(
        std::any::TypeId,
        std::sync::Arc<dyn std::any::Any + Send + Sync>,
    ),
    Many(
        Box<
            Vec<(
                std::any::TypeId,
                std::sync::Arc<dyn std::any::Any + Send + Sync>,
            )>,
        >,
    ),
}

/// The `NestedSet`s a depset node stands for, one per element type (Java: a `Depset` wraps one
/// `NestedSet` object, and `getSet` returns it).
///
/// PORT: Java's depset holds its set from construction; Blaze builds the set the first time the
/// depset is converted ([`DepsetGen::to_nested_set_cached`]) and keeps it in the node, so that
/// every later conversion, on any thread and in any later command, gives the same `NestedSet`
/// node (`ActionGraphDump`'s `KnownNestedSets` numbers sets by node identity). Freezing moves the
/// cache to the frozen copy, as Java's `Depset` is the same object before and after its
/// `Mutability` is frozen. The cache holds no Starlark value (nothing for the collector to
/// trace).
/// Lazily allocated cache of converted `NestedSet`s: almost all depsets in Starlark rules are
/// never converted to a Rust `NestedSet`, so storing an 8-byte `AtomicPtr` avoids 48 bytes of
/// inline `Mutex<CacheEntries>` per depset on every `FrozenHeap`.
///
/// PORT: no Java counterpart (performance, 43a077f9).
#[derive(Default)]
pub struct NestedSetCache(AtomicPtr<CacheBox>);

/// The lazily allocated part of a depset node: its converted sets and the identity of the
/// `NestedSet` object it stands for (see [`DepsetGen::identity`]).
#[derive(Default)]
struct CacheBox {
    entries: std::sync::Mutex<CacheEntries>,
    /// 0 until fixed: by the first set recorded, or by a hash of a depset not yet converted.
    identity: std::sync::atomic::AtomicUsize,
}

/// Identities handed out to depsets hashed before they were converted (odd, so never a set's
/// address; see [`DepsetGen::identity`]).
static NEXT_IDENTITY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn new_identity() -> usize {
    (NEXT_IDENTITY.fetch_add(1, Ordering::Relaxed) << 2) | 1
}

/// The identity of the empty set of `order` (Java: `Order.emptySet()` is one object per order).
// Java: com/google/devtools/build/lib/collect/nestedset/Order.java:151 Order.emptySet
fn empty_identity(order: Order) -> usize {
    ((order.ordinal() as usize) << 2) | 2
}

/// The sets whose identity is not their own address: a set made from a depset that was hashed
/// before it was converted takes that depset's identity, so that a native holder handing the set
/// back gives a depset equal to it (Java: the holder keeps the depset's own `NestedSet` object).
/// Keyed by [`NestedSet::set_id`]; an entry holds the set weakly, and its address stays reserved
/// while the entry exists.
///
/// PORT: no Java counterpart (Blaze builds a depset's set when it is first converted, Java when
/// the depset is made); entries are rare (a depset hashed, then converted).
struct SetIdentities {
    entries:
        std::collections::HashMap<usize, (std::sync::Weak<dyn std::any::Any + Send + Sync>, usize)>,
    prune_at: usize,
}

static SET_IDENTITIES: std::sync::LazyLock<parking_lot::Mutex<SetIdentities>> =
    std::sync::LazyLock::new(|| {
        parking_lot::Mutex::new(SetIdentities {
            entries: std::collections::HashMap::new(),
            prune_at: 64,
        })
    });

/// Whether [`SET_IDENTITIES`] has ever had an entry (the lookups skip the lock until then).
static SET_IDENTITIES_USED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// The identity of `set`: the one recorded for it in [`SET_IDENTITIES`], else its own address.
fn identity_of_set<E: Send + Sync + 'static>(set: &NestedSet<E>) -> usize {
    let id = set.set_id();
    if !SET_IDENTITIES_USED.load(Ordering::Acquire) {
        return id;
    }
    let table = SET_IDENTITIES.lock();
    match table.entries.get(&id) {
        Some((weak, identity)) if weak.strong_count() > 0 => *identity,
        _ => id,
    }
}

/// Records that `set` stands for the depset identity `identity`.
fn record_identity_of_set<E: Send + Sync + 'static>(set: &NestedSet<E>, identity: usize) {
    let id = set.set_id();
    if identity == id {
        return;
    }
    let weak = set.downgrade_any();
    let stale = {
        let mut table = SET_IDENTITIES.lock();
        SET_IDENTITIES_USED.store(true, Ordering::Release);
        let stale = table.entries.insert(id, (weak, identity));
        let mut dead = Vec::new();
        if table.entries.len() >= table.prune_at {
            table.entries.retain(|_, (w, _)| {
                if w.strong_count() > 0 {
                    true
                } else {
                    dead.push(w.clone());
                    false
                }
            });
            table.prune_at = 64.max(2 * table.entries.len());
        }
        (stale, dead)
    };
    // Dropped after the lock: a dropped weak reference frees its set's allocation.
    drop(stale);
}

// SAFETY: `AtomicPtr` points to a heap-allocated `Mutex<CacheEntries>`, which is `Send + Sync`.
unsafe impl Send for NestedSetCache {}
unsafe impl Sync for NestedSetCache {}

impl Drop for NestedSetCache {
    fn drop(&mut self) {
        let p = *self.0.get_mut();
        if !p.is_null() {
            // SAFETY: `p` was allocated by `Box::into_raw` in `get_or_init`.
            unsafe {
                drop(Box::from_raw(p));
            }
        }
    }
}

impl fmt::Debug for NestedSetCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NestedSetCache")
    }
}

impl NestedSetCache {
    fn get_or_init(&self) -> &CacheBox {
        let p = self.0.load(Ordering::Acquire);
        if !p.is_null() {
            // SAFETY: non-null pointer stays valid until `NestedSetCache::drop`.
            return unsafe { &*p };
        }
        let boxed = Box::into_raw(Box::new(CacheBox::default()));
        match self.0.compare_exchange(
            std::ptr::null_mut(),
            boxed,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => unsafe { &*boxed },
            Err(existing) => {
                // SAFETY: another thread won the race; free our unused allocation.
                unsafe {
                    drop(Box::from_raw(boxed));
                    &*existing
                }
            }
        }
    }

    fn get<E: Send + Sync + 'static>(&self) -> Option<NestedSet<E>> {
        let p = self.0.load(Ordering::Acquire);
        if p.is_null() {
            return None;
        }
        let type_id = std::any::TypeId::of::<E>();
        // SAFETY: non-null pointer stays valid until `NestedSetCache::drop`.
        match &*unsafe { &*p }.entries.lock().unwrap() {
            CacheEntries::Empty => None,
            CacheEntries::One(t, set) if *t == type_id => Some(
                set.downcast_ref::<NestedSet<E>>()
                    .expect("keyed by element type")
                    .clone(),
            ),
            CacheEntries::One(..) => None,
            CacheEntries::Many(sets) => sets.iter().find(|(t, _)| *t == type_id).map(|(_, set)| {
                set.downcast_ref::<NestedSet<E>>()
                    .expect("keyed by element type")
                    .clone()
            }),
        }
    }

    /// Records `set` unless a set of its element type is there already (a concurrent
    /// conversion won); returns the recorded one. The node's identity becomes the first set's;
    /// a node whose identity was fixed before (a hash, another element type) gives it to `set`.
    fn put<E: Send + Sync + 'static>(&self, set: NestedSet<E>) -> NestedSet<E> {
        let type_id = std::any::TypeId::of::<E>();
        let cache_box = self.get_or_init();
        let mut guard = cache_box.entries.lock().unwrap();
        let identity = cache_box.identity.load(Ordering::Acquire);
        let recorded = Self::put_entry(&mut guard, type_id, set);
        if identity == 0 {
            cache_box
                .identity
                .store(identity_of_set(&recorded), Ordering::Release);
        } else {
            record_identity_of_set(&recorded, identity);
        }
        recorded
    }

    /// The identity of the node, once fixed (0 before).
    fn identity(&self) -> usize {
        let p = self.0.load(Ordering::Acquire);
        if p.is_null() {
            return 0;
        }
        // SAFETY: non-null pointer stays valid until `NestedSetCache::drop`.
        unsafe { &*p }.identity.load(Ordering::Acquire)
    }

    /// The identity of the node, fixing a new one if it has none yet.
    fn fix_identity(&self) -> usize {
        let cache_box = self.get_or_init();
        let _guard = cache_box.entries.lock().unwrap();
        let identity = cache_box.identity.load(Ordering::Acquire);
        if identity != 0 {
            return identity;
        }
        let identity = new_identity();
        cache_box.identity.store(identity, Ordering::Release);
        identity
    }

    fn put_entry<E: Send + Sync + 'static>(
        guard: &mut CacheEntries,
        type_id: std::any::TypeId,
        set: NestedSet<E>,
    ) -> NestedSet<E> {
        match &mut *guard {
            CacheEntries::Empty => {
                *guard = CacheEntries::One(type_id, std::sync::Arc::new(set.clone()));
                set
            }
            CacheEntries::One(t, existing) if *t == type_id => existing
                .downcast_ref::<NestedSet<E>>()
                .expect("keyed by element type")
                .clone(),
            CacheEntries::One(..) => {
                let CacheEntries::One(old_t, old_set) =
                    std::mem::replace(guard, CacheEntries::Empty)
                else {
                    unreachable!()
                };
                *guard = CacheEntries::Many(Box::new(vec![
                    (old_t, old_set),
                    (type_id, std::sync::Arc::new(set.clone())),
                ]));
                set
            }
            CacheEntries::Many(sets) => {
                if let Some((_, existing)) = sets.iter().find(|(t, _)| *t == type_id) {
                    return existing
                        .downcast_ref::<NestedSet<E>>()
                        .expect("keyed by element type")
                        .clone();
                }
                sets.push((type_id, std::sync::Arc::new(set.clone())));
                set
            }
        }
    }
}

/// The depset value; [`Depset`] when unfrozen, [`FrozenDepset`] when frozen.
#[derive(Debug, Trace, ProvidesStaticType, NoSerialize, Allocative)]
#[repr(C)]
pub struct DepsetGen<V: starlark::values::ValueLifetimeless> {
    #[allocative(skip)]
    #[trace(unsafe_ignore)]
    order: Order,
    /// Starlark type name of the elements, `None` when empty (Java `ElementType`).
    #[allocative(skip)]
    #[trace(unsafe_ignore)]
    elem_type: Option<&'static str>,
    /// Java `NestedSet.getApproxDepth`.
    depth: i32,
    children: DepsetChildren<V>,
    /// See [`NestedSetCache`].
    #[allocative(skip)]
    #[trace(unsafe_ignore)]
    sets: NestedSetCache,
}

starlark_complex_value!(pub Depset);

// SAFETY: `repr(C)`; `FrozenValue` and `Value` have the same size and alignment, `DepsetChildren`
// is `repr(C)`, and `ThinDepsetArray<V>` is `repr(transparent)` over a `NonNull` pointer to an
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
        DepsetGen {
            order,
            elem_type,
            depth,
            children,
            sets: NestedSetCache::default(),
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
        let depset = Self::new_frozen(order, elem_type, depth, children);
        depset.sets.put(set);
        depset
    }
}

impl<'v> Freeze for Depset<'v> {
    type Frozen = FrozenDepset;
    fn freeze(self, freezer: &Freezer) -> FreezeResult<FrozenDepset> {
        let f = |v: Value<'v>| freezer.freeze(v);
        let children = match self.children {
            DepsetChildren::Empty => DepsetChildren::Empty,
            DepsetChildren::Leaf(v) => DepsetChildren::Leaf(f(v)?),
            DepsetChildren::Shared(v) => DepsetChildren::Shared(f(v)?),
            DepsetChildren::Array(a) => DepsetChildren::Array(a.try_map(f)?),
        };
        Ok(DepsetGen {
            order: self.order,
            elem_type: self.elem_type,
            depth: self.depth,
            children,
            // The frozen copy is the same Java object: it keeps the sets.
            sets: self.sets,
        })
    }
}

/// A child, as a borrowed view over either representation.
#[derive(Clone, Copy)]
enum ChildRef<'v> {
    Leaf(Value<'v>),
    Array(Value<'v>),
}

impl<'v, V: ValueLike<'v>> DepsetGen<V> {
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:309 Depset.getOrder
    pub fn order(&self) -> Order {
        self.order
    }

    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:283 Depset.isEmpty
    pub fn is_empty(&self) -> bool {
        matches!(self.children, DepsetChildren::Empty)
    }

    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:361 NestedSet.isSingleton
    pub fn is_singleton(&self) -> bool {
        matches!(self.children, DepsetChildren::Leaf(_))
    }

    /// Java `Depset.getElementType().toString()`: "empty" or the element type name.
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:292 Depset.getElementType
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:441 Depset.ElementType.toString
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:451 Depset.ElementType.of
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:463 Depset.ElementType.getTypeClass
    pub fn element_type(&self) -> &'static str {
        self.elem_type.unwrap_or("empty")
    }

    /// Java `NestedSet.getApproxDepth`.
    pub fn approx_depth(&self) -> i32 {
        self.depth
    }

    /// The identity of the `NestedSet` object this depset wraps (Java: `Depset.equals` and
    /// `hashCode` delegate to the set, which has neither, so they are the set object's identity).
    /// - An empty depset: the empty set of its order (one object per order).
    /// - A depset that wraps a set (made from a native set, or converted): that set's identity
    ///   (its address, or the depset identity it was made from, see [`SET_IDENTITIES`]).
    /// - A depset never converted: fixed when it is first hashed; until then (`None`) it is a set
    ///   no other depset wraps, so its node is its identity ([`Self::identity_or_node`]).
    ///
    /// A depset made with another order over one array (`DepsetChildren::Shared`) is another
    /// set, as in Java (NestedSet.java:253-256); one made with the same order is the same value
    /// (NestedSetBuilder.java:192-198).
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:559 Depset.equals
    fn identity(&self) -> Option<usize> {
        if self.is_empty() {
            return Some(empty_identity(self.order));
        }
        match self.sets.identity() {
            0 => None,
            identity => Some(identity),
        }
    }

    /// [`Self::identity`], or the node's address while it has none.
    fn identity_or_node(&self) -> usize {
        self.identity()
            .unwrap_or(self as *const Self as *const u8 as usize)
    }

    /// The array this node's children resolve to, with the identity of its owner, if any.
    fn array(&self) -> Option<(usize, Vec<ChildRef<'v>>)> {
        match &self.children {
            DepsetChildren::Array(a) => Some((
                self as *const Self as usize,
                a.items()
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        if a.is_array(i) {
                            ChildRef::Array(v.to_value())
                        } else {
                            ChildRef::Leaf(v.to_value())
                        }
                    })
                    .collect(),
            )),
            DepsetChildren::Shared(owner) => {
                Depset::from_value(owner.to_value()).and_then(|d| d.array())
            }
            _ => None,
        }
    }

    fn single_leaf(&self) -> Option<Value<'v>> {
        match &self.children {
            DepsetChildren::Leaf(v) => Some(v.to_value()),
            _ => None,
        }
    }

    /// Java `Depset.toList` / `NestedSet.toList`: unique elements in traversal order.
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:245 Depset.toList
    pub fn to_list(&self) -> starlark::Result<Vec<Value<'v>>> {
        match &self.children {
            DepsetChildren::Empty => Ok(Vec::new()),
            DepsetChildren::Leaf(v) => Ok(vec![v.to_value()]),
            _ => {
                let (id, array) = self.array().expect("array");
                array_to_list(id, array, self.order)
            }
        }
    }

    /// Java `Depset.getDebugAttributes`: the order's Starlark name, the direct elements
    /// (`NestedSet.getLeaves`) and the depsets whose arrays are the transitive members
    /// (`NestedSet.getNonLeaves`, each Java's `new NestedSet<>(getOrder(), depth, array)`; see
    /// [`nested_set_of_array_to_list`]).
    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:331 Depset.getDebugAttributes
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:713 NestedSet.getLeaves
    // Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:693 NestedSet.getNonLeaves
    pub fn debug_attributes(&self) -> (&'static str, Vec<Value<'v>>, Vec<Value<'v>>) {
        let order = self.order.get_starlark_name();
        match &self.children {
            // EMPTY_CHILDREN is an empty array.
            DepsetChildren::Empty => (order, Vec::new(), Vec::new()),
            // A singleton: `ImmutableList.of(children)`, and no non-leaves.
            DepsetChildren::Leaf(v) => (order, vec![v.to_value()], Vec::new()),
            _ => {
                let (_, array) = self.array().expect("array");
                let mut leaves = Vec::new();
                let mut non_leaves = Vec::new();
                for child in array {
                    match child {
                        ChildRef::Leaf(v) => leaves.push(v),
                        ChildRef::Array(d) => non_leaves.push(d),
                    }
                }
                (order, leaves, non_leaves)
            }
        }
    }
}

/// `NestedSet.toList` of the set Java's `getNonLeaves` makes of a nested array: the elements of
/// the array `owner` (a depset node owning or sharing it) in the traversal of `order` (the
/// parent's order, not the owner's).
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

/// The unique elements of the array `id` in the traversal of `order` (Java `NestedSet.toList`).
// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java NestedSet.toList
fn array_to_list<'v>(
    id: usize,
    array: Vec<ChildRef<'v>>,
    order: Order,
) -> starlark::Result<Vec<Value<'v>>> {
    // Java: NestedSet.expand / walk (iterative, same visiting order).
    let mut members: SmallSet<Value<'v>> = SmallSet::new();
    let mut sets: HashSet<usize> = HashSet::new();
    sets.insert(id);
    let mut stack: Vec<(Vec<ChildRef<'v>>, usize)> = vec![(array, 0)];
    while let Some(top) = stack.last_mut() {
        if top.1 == top.0.len() {
            stack.pop();
            continue;
        }
        let child = top.0[top.1];
        top.1 += 1;
        match child {
            ChildRef::Array(d) => {
                let d = Depset::from_value(d).expect("depset child");
                if let Some((id, a)) = d.array()
                    && sets.insert(id)
                {
                    stack.push((a, 0));
                }
            }
            ChildRef::Leaf(e) => {
                members.insert_hashed(e.get_hashed()?);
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
/// by the node's address, and the heaps that keep those nodes alive, pinned once each until
/// [`DepsetMemo::clear`]. Memory: no cost per entry beyond the entry itself; one `FrozenHeapRef`
/// (a pointer, plus its set slot) per distinct owner heap, and that heap is kept alive until the
/// memo is cleared.
///
/// PORT: no Java counterpart (performance, 43a077f9).
pub struct DepsetMemo<E> {
    map: blaze_util::FastHashMap<usize, NestedSet<E>>,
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

impl<'v, V: ValueLike<'v>> DepsetGen<V> {
    /// Rebuilds this depset as a `blaze_collect::NestedSet<E>` with the same structure (so the
    /// same `to_list` order), converting each element with `f`. Shared sub-depsets are converted
    /// once per call.
    pub fn to_nested_set<E: Clone + Eq + std::hash::Hash>(
        &self,
        f: &mut dyn FnMut(Value<'v>) -> starlark::Result<E>,
    ) -> starlark::Result<NestedSet<E>> {
        let mut memo: blaze_util::FastHashMap<usize, NestedSet<E>> =
            blaze_util::FastHashMap::default();
        self.to_nested_set_memo(f, &mut memo)
    }

    /// Like [`DepsetGen::to_nested_set`], with a memo kept across calls ([`DepsetMemo`]),
    /// preserving `NestedSet` DAG sharing without creating `FrozenHeap` reference cycles.
    ///
    /// `owner` must keep this depset alive (the heap of a frozen value that holds it, or that
    /// references the heap holding it): every node the conversion visits is reachable from this
    /// depset, so it lives as long as `owner`. The memo pins `owner` until it is cleared, so no
    /// visited node can be freed, and its address reused by another depset node, while its entry
    /// exists (review 2026-12-12 F-9). The condition on `owner` is not asserted: starlark-rust
    /// cannot tell whether an address belongs to a heap, and the one caller converts only a
    /// frozen root under that root's own heap (`args.rs`, a runtime condition there).
    ///
    /// PORT: no Java counterpart (performance, 43a077f9).
    pub fn to_nested_set_with_memo<E: Clone + Eq + std::hash::Hash>(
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

    fn to_nested_set_memo<E: Clone + Eq + std::hash::Hash>(
        &self,
        f: &mut dyn FnMut(Value<'v>) -> starlark::Result<E>,
        memo: &mut blaze_util::FastHashMap<usize, NestedSet<E>>,
    ) -> starlark::Result<NestedSet<E>> {
        let key = self as *const Self as usize;
        if let Some(s) = memo.get(&key) {
            return Ok(s.clone());
        }
        let mut b = NestedSetBuilder::new_builder(self.order);
        match &self.children {
            DepsetChildren::Empty => {}
            DepsetChildren::Leaf(v) => {
                b.add(f(v.to_value())?);
            }
            _ => {
                // One node of the Java DAG. Every entry is re-added as a transitive member, in
                // array order (LINK_ORDER's builder reverses its transitive list, so add those
                // reversed): singleton sets are hoisted back to leaves at the same positions and
                // arrays stay arrays, so the rebuilt children array is identical.
                let (_, array) = self.array().unwrap();
                let mut parts = Vec::with_capacity(array.len());
                for c in array {
                    parts.push(match c {
                        ChildRef::Leaf(e) => NestedSetBuilder::create(self.order, [f(e)?]),
                        ChildRef::Array(d) => {
                            Depset::from_value(d).unwrap().to_nested_set_memo(f, memo)?
                        }
                    });
                }
                if self.order == Order::LINK_ORDER {
                    parts.reverse();
                }
                for p in &parts {
                    b.add_transitive(p);
                }
            }
        }
        let s = b.build();
        memo.insert(key, s.clone());
        Ok(s)
    }

    /// [`DepsetGen::to_nested_set`] that keeps the result in the depset node
    /// ([`NestedSetCache`]), so that one depset node always converts to the same `NestedSet` node
    /// (Java: a `Depset` wraps one `NestedSet` object and `getSet` returns it; sub-depsets share
    /// their `Object[]`). A node whose children are another depset's array
    /// ([`DepsetChildren::Shared`]) is rebuilt around that depset's set, as the Java constructor
    /// dereferences a lone nested array.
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
        let mut b = NestedSetBuilder::new_builder(self.order);
        match &self.children {
            DepsetChildren::Empty => {}
            DepsetChildren::Leaf(v) => {
                b.add(f(v.to_value())?);
            }
            DepsetChildren::Shared(owner) => {
                let owner_set = Depset::from_value(owner.to_value())
                    .unwrap()
                    .to_nested_set_cached(f)?;
                b.add_transitive(&owner_set);
            }
            DepsetChildren::Array(_) => {
                // As in to_nested_set_memo.
                let (_, array) = self.array().unwrap();
                let mut parts = Vec::with_capacity(array.len());
                for c in array {
                    parts.push(match c {
                        ChildRef::Leaf(e) => NestedSetBuilder::create(self.order, [f(e)?]),
                        ChildRef::Array(d) => {
                            Depset::from_value(d).unwrap().to_nested_set_cached(f)?
                        }
                    });
                }
                if self.order == Order::LINK_ORDER {
                    parts.reverse();
                }
                for p in &parts {
                    b.add_transitive(p);
                }
            }
        }
        Ok(self.sets.put(b.build()))
    }

    /// Like [`DepsetGen::to_nested_set_cached`], keeping only elements for which `f` returns
    /// `Some(e)` and memoizing the filtered `NestedSet<E>` per depset node.
    ///
    /// PORT: no Java counterpart (performance, d52c52e1).
    pub fn to_nested_set_filtered_cached<
        E: Clone + Eq + std::hash::Hash + Send + Sync + 'static,
    >(
        &self,
        f: &mut dyn FnMut(Value<'v>) -> starlark::Result<Option<E>>,
    ) -> starlark::Result<NestedSet<E>> {
        if let Some(s) = self.sets.get::<E>() {
            return Ok(s);
        }
        let mut b = NestedSetBuilder::new_builder(self.order);
        match &self.children {
            DepsetChildren::Empty => {}
            DepsetChildren::Leaf(v) => {
                if let Some(e) = f(v.to_value())? {
                    b.add(e);
                }
            }
            DepsetChildren::Shared(owner) => {
                let owner_set = Depset::from_value(owner.to_value())
                    .unwrap()
                    .to_nested_set_filtered_cached(f)?;
                if !owner_set.is_empty() {
                    b.add_transitive(&owner_set);
                }
            }
            DepsetChildren::Array(_) => {
                let (_, array) = self.array().unwrap();
                let mut parts = Vec::with_capacity(array.len());
                for c in array {
                    match c {
                        ChildRef::Leaf(e) => {
                            if let Some(v) = f(e)? {
                                parts.push(NestedSetBuilder::create(self.order, [v]));
                            }
                        }
                        ChildRef::Array(d) => {
                            let sub = Depset::from_value(d)
                                .unwrap()
                                .to_nested_set_filtered_cached(f)?;
                            if !sub.is_empty() {
                                parts.push(sub);
                            }
                        }
                    }
                }
                if self.order == Order::LINK_ORDER {
                    parts.reverse();
                }
                for p in &parts {
                    b.add_transitive(p);
                }
            }
        }
        Ok(self.sets.put(b.build()))
    }
}

// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:318 Depset.repr
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:304 Depset.toString
impl<'v, V: ValueLike<'v>> fmt::Display for DepsetGen<V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "depset([")?;
        if let Ok(list) = self.to_list() {
            for (i, v) in list.iter().enumerate() {
                if i > 0 {
                    write!(f, ", ")?;
                }
                write!(f, "{}", v.to_repr())?;
            }
        }
        write!(f, "]")?;
        if self.order != Order::STABLE_ORDER {
            write!(f, ", order = \"{}\"", self.order.get_starlark_name())?;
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
        Ok(self.identity_or_node() == o.identity_or_node())
    }

    // Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:554 Depset.hashCode
    fn write_hash(&self, hasher: &mut starlark_map::StarlarkHasher) -> starlark::Result<()> {
        use std::hash::Hash;
        // A hash must not change while the depset lives (a dict keeps it), so a depset not yet
        // converted fixes its identity now; its set, when made, takes it.
        let id = match self.identity() {
            Some(id) => id,
            None => self.sets.fix_identity(),
        };
        id.hash(hasher);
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
        Ok(heap.alloc(AllocList(d.to_list()?)))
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
                order: *o,
                elem_type: None,
                depth: 0,
                children: DepsetChildren::Empty,
                sets: NestedSetCache::default(),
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
        // NestedSetBuilder.addAll: a LinkedHashSet of direct items.
        let mut items: SmallSet<Value<'v>> = SmallSet::new();
        for x in direct {
            items.insert_hashed(x.get_hashed()?);
        }
        // NestedSetBuilder.addTransitive: deduplicated by identity; LINK_ORDER reverses.
        let mut trans: Vec<(Value<'v>, &'v Depset<'v>)> = Vec::new();
        let mut seen: HashSet<usize> = HashSet::new();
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
            let id = d.identity_or_node();
            if order == Order::LINK_ORDER || seen.insert(id) {
                trans.push((*x, d));
            }
        }
        if order == Order::LINK_ORDER && trans.len() > 1 {
            // Java: LinkOrderNestedSetBuilder.getTransitive — reversed, then deduplicated.
            let mut out = Vec::new();
            let mut seen = HashSet::new();
            for &(v, d) in trans.iter().rev() {
                let id = d.identity_or_node();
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
                    match &d.children {
                        DepsetChildren::Array(_) => children.push(DepsetChild::Array(val)),
                        DepsetChildren::Shared(owner) => children.push(DepsetChild::Array(*owner)),
                        DepsetChildren::Leaf(c) => {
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
                        DepsetChildren::Empty => unreachable!("empty transitive sets are skipped"),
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
        Ok(eval.heap().alloc(DepsetGen {
            order,
            elem_type,
            depth: approx_depth,
            children,
            sets: NestedSetCache::default(),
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
// PORT: skipped, a depset's element type is its elements' Starlark type name here; the typed views are checked by their users ("got a depset of ..."): Depset.getSet, Depset.toList, Depset.cast, Depset.noneableCast
// PORT: skipped, a depset's element type is its elements' Starlark type name here; the typed views are checked by their users ("got a depset of ..."): Depset.getElementClass, Depset.canBeCastTo
// PORT: skipped, the element type is a &'static str (string equality) (ElementType.equals, hashCode): Depset.equals, Depset.hashCode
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
