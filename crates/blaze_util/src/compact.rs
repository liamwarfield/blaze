//! Pointers of four bytes.
//!
//! PORT: no Java counterpart (performance). The JVM stores references in 32 bits
//! (`UseCompressedOops`) while its heap is below 32 GiB; an analysis holds hundreds of millions
//! of them, so here the types that exist by the million store theirs the same way.
//!
//! A [`Compact`] is a segment of 256 MiB, in the highest 8 bits, and the place in it in units of
//! 16 bytes. The segments of the address space get their numbers in the order of their first use:
//! 247 of them, 61 GiB of address space with objects in it (the memory of the allocator is not
//! one range, there are the threads' stacks between its parts). An address past that, or not a
//! multiple of 16, is kept in a table and the pointer is its index there: slower, and as correct.

use std::alloc::{Layout, alloc, dealloc, handle_alloc_error};
use std::any::Any;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::num::NonZeroU32;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicPtr, AtomicU8, AtomicU32, AtomicUsize, Ordering, fence};

use parking_lot::Mutex;

const UNIT_BITS: u32 = 4;
const SEGMENT_BITS: u32 = 28;
const PLACE_BITS: u32 = SEGMENT_BITS - UNIT_BITS;
/// The bits of a user-space address.
const ADDRESS_BITS: u32 = 47;

/// The words from here on are indices into [`OUTSIDE`].
const TABLE: u32 = 0xf8 << PLACE_BITS;

/// The address of each numbered segment. Number 0 is none, so no word is 0. An entry is written
/// once, before its number is given out.
static SEGMENTS: [AtomicUsize; 256] = [const { AtomicUsize::new(0) }; 256];

/// The number of each segment of the address space, or 0. (Mostly untouched pages.)
static NUMBERS: [AtomicU8; 1 << (ADDRESS_BITS - SEGMENT_BITS)] =
    [const { AtomicU8::new(0) }; 1 << (ADDRESS_BITS - SEGMENT_BITS)];

/// How many segments have a number.
static NUMBERED: Mutex<u8> = Mutex::new(0);

/// The number of the segment `segment` (an address without its low bits), now or from now on;
/// 0 if there is none left.
#[cold]
fn number(segment: usize) -> u8 {
    let mut numbered = NUMBERED.lock();
    let known = &NUMBERS[segment];
    if known.load(Ordering::Relaxed) == 0 && u32::from(*numbered) + 1 < TABLE >> PLACE_BITS {
        *numbered += 1;
        SEGMENTS[usize::from(*numbered)].store(segment << SEGMENT_BITS, Ordering::Relaxed);
        known.store(*numbered, Ordering::Release);
    }
    known.load(Ordering::Relaxed)
}

/// The word of an address, unless it belongs into the table.
#[inline]
fn word_of(address: usize) -> Option<NonZeroU32> {
    let segment = address >> SEGMENT_BITS;
    let mut n = NUMBERS.get(segment)?.load(Ordering::Acquire);
    if address & ((1 << UNIT_BITS) - 1) != 0 {
        return None;
    }
    if n == 0 {
        n = number(segment);
        if n == 0 {
            return None;
        }
    }
    let place = (address & ((1 << SEGMENT_BITS) - 1)) >> UNIT_BITS;
    NonZeroU32::new(u32::from(n) << PLACE_BITS | place as u32)
}

/// The addresses that have no word. Chunk `i` has `FIRST_CHUNK << i` slots; a
/// chunk is never moved or freed, so a slot is read without a lock.
struct Outside {
    chunks: [AtomicPtr<AtomicUsize>; 15],
    slots: Mutex<Slots>,
}

struct Slots {
    /// The slots never used start here.
    next: u32,
    free: Vec<u32>,
}

const FIRST_CHUNK: usize = 4096;

static OUTSIDE: Outside = Outside {
    chunks: [const { AtomicPtr::new(std::ptr::null_mut()) }; 15],
    slots: Mutex::new(Slots {
        next: 0,
        free: Vec::new(),
    }),
};

impl Outside {
    /// The chunk of a slot and the slot's place in it.
    fn place(index: u32) -> (usize, usize) {
        let n = index as usize / FIRST_CHUNK + 1;
        let chunk = n.ilog2() as usize;
        (chunk, index as usize - FIRST_CHUNK * ((1 << chunk) - 1))
    }

    fn slot(&self, index: u32) -> &AtomicUsize {
        let (chunk, at) = Self::place(index);
        // SAFETY: `insert` made the chunk, of more than `at` slots, before it gave the index
        // out; a chunk is never freed.
        unsafe { &*self.chunks[chunk].load(Ordering::Acquire).add(at) }
    }

    #[cold]
    fn insert(&self, address: usize) -> u32 {
        let mut slots = self.slots.lock();
        let index = slots.free.pop().unwrap_or_else(|| {
            let index = slots.next;
            let (chunk, _) = Self::place(index);
            assert!(chunk < self.chunks.len(), "too many addresses outside");
            if self.chunks[chunk].load(Ordering::Relaxed).is_null() {
                let new: Box<[AtomicUsize]> = (0..FIRST_CHUNK << chunk)
                    .map(|_| AtomicUsize::new(0))
                    .collect();
                self.chunks[chunk].store(Box::leak(new).as_mut_ptr(), Ordering::Release);
            }
            slots.next += 1;
            index
        });
        self.slot(index).store(address, Ordering::Release);
        index
    }

    #[cold]
    fn remove(&self, index: u32) {
        self.slots.lock().free.push(index);
    }
}

/// The number of pointers kept in the table now.
pub fn in_the_table() -> usize {
    let slots = OUTSIDE.slots.lock();
    slots.next as usize - slots.free.len()
}

/// An address in four bytes, `None` for free in an `Option`. As a raw pointer it owns nothing:
/// whoever made it calls [`Compact::release`] once, when no copy is used any more.
pub struct Compact<T> {
    word: NonZeroU32,
    /// Using the address takes `unsafe`, so the word itself may go to any thread.
    to: PhantomData<fn() -> T>,
}

impl<T> Clone for Compact<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Compact<T> {}

/// Whether both came from one call of [`Compact::new`] (or its copies). Two calls for one
/// address may give different words; compare [`Compact::get`] then.
impl<T> PartialEq for Compact<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.word == other.word
    }
}

impl<T> Eq for Compact<T> {}

/// Of the word, as the equality.
impl<T> Hash for Compact<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.word.hash(state);
    }
}

impl<T> Compact<T> {
    #[inline]
    pub fn new(ptr: NonNull<T>) -> Compact<T> {
        // The provenance is recovered in `get`.
        let address = ptr.as_ptr().expose_provenance();
        Compact {
            word: word_of(address).unwrap_or_else(|| {
                NonZeroU32::new(OUTSIDE.insert(address) + TABLE).expect("not zero")
            }),
            to: PhantomData,
        }
    }

    #[inline]
    pub fn get(self) -> NonNull<T> {
        let word = self.word.get();
        let address = if word < TABLE {
            // Whoever has a word got it after its segment's address was stored.
            SEGMENTS[(word >> PLACE_BITS) as usize].load(Ordering::Relaxed)
                | ((word & ((1 << PLACE_BITS) - 1)) as usize) << UNIT_BITS
        } else {
            Self::from_table(word)
        };
        NonNull::new(std::ptr::with_exposed_provenance_mut(address)).expect("not null")
    }

    #[cold]
    fn from_table(word: u32) -> usize {
        OUTSIDE.slot(word - TABLE).load(Ordering::Acquire)
    }

    /// Gives up the place in the table, if the address has one.
    ///
    /// # Safety
    /// No copy of this pointer is used after the call.
    #[inline]
    pub unsafe fn release(self) {
        let word = self.word.get();
        if word >= TABLE {
            OUTSIDE.remove(word - TABLE);
        }
    }

    /// The word itself, for a holder that keeps it beside a tag.
    #[inline]
    pub fn to_bits(self) -> NonZeroU32 {
        self.word
    }

    /// The inverse of [`Compact::to_bits`].
    #[inline]
    pub fn from_bits(word: NonZeroU32) -> Compact<T> {
        Compact {
            word,
            to: PhantomData,
        }
    }

    #[inline]
    pub fn cast<U>(self) -> Compact<U> {
        Compact {
            word: self.word,
            to: PhantomData,
        }
    }
}

/// The allocation of a [`CompactArc`].
#[repr(C)]
struct Counted<T> {
    refs: AtomicU32,
    value: T,
}

/// A shared `T`, as [`Arc`], in four bytes and with a count of four bytes (and no weak holders).
pub struct CompactArc<T> {
    ptr: Compact<Counted<T>>,
    owns: PhantomData<Counted<T>>,
}

// SAFETY: as `Arc`.
unsafe impl<T: Send + Sync> Send for CompactArc<T> {}
unsafe impl<T: Send + Sync> Sync for CompactArc<T> {}

impl<T> CompactArc<T> {
    pub fn new(value: T) -> CompactArc<T> {
        let new = Box::leak(Box::new(Counted {
            refs: AtomicU32::new(1),
            value,
        }));
        CompactArc {
            ptr: Compact::new(new.into()),
            owns: PhantomData,
        }
    }

    #[inline]
    fn counted(&self) -> &Counted<T> {
        // SAFETY: this holder keeps the object alive.
        unsafe { self.ptr.get().as_ref() }
    }

    /// Whether both are the same object.
    #[inline]
    pub fn ptr_eq(a: &Self, b: &Self) -> bool {
        // Every holder has a copy of the one word `new` made.
        a.ptr == b.ptr
    }

    #[inline]
    pub fn as_ptr(this: &Self) -> *const T {
        &raw const this.counted().value
    }

    pub fn strong_count(this: &Self) -> usize {
        this.counted().refs.load(Ordering::Relaxed) as usize
    }
}

impl<T> Clone for CompactArc<T> {
    #[inline]
    fn clone(&self) -> Self {
        // Ordering: as `Arc::clone`. A count that wraps would free an object in use.
        if self.counted().refs.fetch_add(1, Ordering::Relaxed) > u32::MAX / 2 {
            std::process::abort();
        }
        CompactArc {
            ptr: self.ptr,
            owns: PhantomData,
        }
    }
}

impl<T> Drop for CompactArc<T> {
    #[inline]
    fn drop(&mut self) {
        if self.counted().refs.fetch_sub(1, Ordering::Release) != 1 {
            return;
        }
        fence(Ordering::Acquire);
        let ptr = self.ptr.get().as_ptr();
        // SAFETY: this was the last holder; the pointer came from a `Box`.
        unsafe {
            self.ptr.release();
            drop(Box::from_raw(ptr));
        }
    }
}

impl<T> std::ops::Deref for CompactArc<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        &self.counted().value
    }
}

impl<T> AsRef<T> for CompactArc<T> {
    fn as_ref(&self) -> &T {
        self
    }
}

impl<T: PartialEq> PartialEq for CompactArc<T> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T: Eq> Eq for CompactArc<T> {}

impl<T: PartialOrd> PartialOrd for CompactArc<T> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        (**self).partial_cmp(&**other)
    }
}

impl<T: Ord> Ord for CompactArc<T> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (**self).cmp(&**other)
    }
}

impl<T: Hash> Hash for CompactArc<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (**self).hash(state);
    }
}

impl<T: fmt::Debug> fmt::Debug for CompactArc<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

impl<T: fmt::Display> fmt::Display for CompactArc<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

type AnyArc = Arc<dyn Any + Send + Sync>;

/// An `Arc<dyn Any + Send + Sync>` in eight bytes instead of sixteen: the object and, as its
/// distance from [`IMAGE`], the table of its type.
pub struct CompactAny {
    object: Compact<()>,
    table: u32,
}

// SAFETY: owns an `Arc` of a `Send` and `Sync` type.
unsafe impl Send for CompactAny {}
unsafe impl Sync for CompactAny {}

/// A place in the program's image. A table of a type lies less than 2 GiB from it, as the
/// compiler's code model asks of every static; [`split`] checks it.
static IMAGE: u64 = 0;

/// The two words of a pointer to a trait object; [`split`] checks the order.
#[repr(C)]
#[derive(Clone, Copy)]
struct DynParts {
    object: *const (),
    table: *const (),
}

/// The object of a pointer to a trait object, and the distance of its table from [`IMAGE`].
#[inline]
fn split<T: ?Sized>(raw: *const T) -> (*const (), u32) {
    const {
        assert!(
            size_of::<*const T>() == size_of::<DynParts>(),
            "a trait object"
        );
    }
    // SAFETY: a pointer to a trait object is a pointer to the object and one to the table; the
    // sizes are equal.
    let parts: DynParts = unsafe { std::mem::transmute_copy(&raw) };
    assert!(std::ptr::eq(parts.object, raw.cast()), "the words' order");
    let table = parts.table.expose_provenance() as isize - (&raw const IMAGE).addr() as isize;
    let table = i32::try_from(table).expect("a table in the program's image");
    (parts.object, table as u32)
}

/// The inverse of [`split`].
///
/// # Safety
/// The parts came from `split::<T>`.
#[inline]
unsafe fn join<T: ?Sized>(object: *const (), table: u32) -> *const T {
    let table = (&raw const IMAGE)
        .addr()
        .wrapping_add_signed(table as i32 as isize);
    let parts = DynParts {
        object,
        table: std::ptr::with_exposed_provenance(table),
    };
    // SAFETY: the caller's; the sizes are equal (`split`).
    unsafe { std::mem::transmute_copy(&parts) }
}

impl From<AnyArc> for CompactAny {
    #[inline]
    fn from(value: AnyArc) -> Self {
        let (object, table) = split(Arc::into_raw(value));
        CompactAny {
            object: Compact::new(NonNull::new(object.cast_mut()).expect("not null")),
            table,
        }
    }
}

impl CompactAny {
    #[inline]
    fn raw(&self) -> *const (dyn Any + Send + Sync) {
        // SAFETY: `from` split it.
        unsafe { join(self.object.get().as_ptr(), self.table) }
    }

    /// The same object as an [`Arc`] (one more holder).
    #[inline]
    pub fn to_arc(&self) -> AnyArc {
        let raw = self.raw();
        // SAFETY: the pointer came from `Arc::into_raw` and this holder keeps the object alive.
        unsafe {
            Arc::increment_strong_count(raw);
            Arc::from_raw(raw)
        }
    }
}

impl std::ops::Deref for CompactAny {
    type Target = dyn Any + Send + Sync;

    #[inline]
    fn deref(&self) -> &Self::Target {
        // SAFETY: this holder keeps the object alive.
        unsafe { &*self.raw() }
    }
}

impl Clone for CompactAny {
    #[inline]
    fn clone(&self) -> Self {
        // An address in the table of addresses gets a place for each holder.
        CompactAny::from(self.to_arc())
    }
}

impl Drop for CompactAny {
    #[inline]
    fn drop(&mut self) {
        let raw = self.raw();
        // SAFETY: this holder's word and its count are given up once.
        unsafe {
            self.object.release();
            drop(Arc::from_raw(raw));
        }
    }
}

/// The start of the allocation of a [`CompactDyn`]; the object follows.
#[repr(C, align(8))]
struct DynHeader {
    refs: AtomicU32,
    table: u32,
}

/// A shared trait object, as `Arc<dyn Trait>`, in four bytes: the table is beside the count.
pub struct CompactDyn<T: ?Sized> {
    ptr: Compact<DynHeader>,
    owns: PhantomData<Arc<T>>,
}

// SAFETY: as `Arc`.
unsafe impl<T: ?Sized + Send + Sync> Send for CompactDyn<T> {}
unsafe impl<T: ?Sized + Send + Sync> Sync for CompactDyn<T> {}

impl<T: ?Sized> CompactDyn<T> {
    /// `as_dyn` is `|p| p`, the conversion that the compiler inserts for an `Arc`.
    pub fn new<V>(value: V, as_dyn: fn(*const V) -> *const T) -> CompactDyn<T> {
        const {
            assert!(align_of::<V>() <= align_of::<DynHeader>());
        }
        let layout = Self::layout(size_of::<V>());
        // SAFETY: the layout is not empty; the object and the header are written inside it. The
        // object follows the header without a gap: its alignment is not greater.
        unsafe {
            let Some(ptr) = NonNull::new(alloc(layout).cast::<DynHeader>()) else {
                handle_alloc_error(layout)
            };
            let object = ptr.add(1).cast::<V>();
            object.write(value);
            let (_, table) = split(as_dyn(object.as_ptr()));
            ptr.write(DynHeader {
                refs: AtomicU32::new(1),
                table,
            });
            CompactDyn {
                ptr: Compact::new(ptr),
                owns: PhantomData,
            }
        }
    }

    fn layout(object: usize) -> Layout {
        Layout::from_size_align(size_of::<DynHeader>() + object, align_of::<DynHeader>())
            .expect("an object in memory")
    }

    #[inline]
    fn header(&self) -> &DynHeader {
        // SAFETY: this holder keeps the object alive.
        unsafe { self.ptr.get().as_ref() }
    }

    #[inline]
    fn raw(&self) -> *const T {
        // SAFETY: `new` split a pointer to this object.
        unsafe { join(self.ptr.get().add(1).as_ptr().cast(), self.header().table) }
    }

    /// Whether both are the same object.
    #[inline]
    pub fn ptr_eq(a: &Self, b: &Self) -> bool {
        a.ptr == b.ptr
    }
}

impl<T: ?Sized> std::ops::Deref for CompactDyn<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        // SAFETY: this holder keeps the object alive.
        unsafe { &*self.raw() }
    }
}

impl<T: ?Sized> Clone for CompactDyn<T> {
    #[inline]
    fn clone(&self) -> Self {
        // Ordering: as `Arc::clone`. A count that wraps would free an object in use.
        if self.header().refs.fetch_add(1, Ordering::Relaxed) > u32::MAX / 2 {
            std::process::abort();
        }
        CompactDyn {
            ptr: self.ptr,
            owns: PhantomData,
        }
    }
}

impl<T: ?Sized> Drop for CompactDyn<T> {
    #[inline]
    fn drop(&mut self) {
        if self.header().refs.fetch_sub(1, Ordering::Release) != 1 {
            return;
        }
        fence(Ordering::Acquire);
        let ptr = self.ptr.get();
        let object = self.raw().cast_mut();
        // SAFETY: this was the last holder; the layout is that of `new`.
        unsafe {
            let layout = Self::layout(size_of_val(&*object));
            std::ptr::drop_in_place(object);
            self.ptr.release();
            dealloc(ptr.as_ptr().cast(), layout);
        }
    }
}

impl<T: ?Sized + fmt::Debug> fmt::Debug for CompactDyn<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

impl<T: ?Sized + fmt::Display> fmt::Display for CompactDyn<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

/// A [`Box`] of four bytes.
pub struct CompactBox<T> {
    ptr: Compact<T>,
    owns: PhantomData<Box<T>>,
}

// SAFETY: as `Box`.
unsafe impl<T: Send> Send for CompactBox<T> {}
unsafe impl<T: Sync> Sync for CompactBox<T> {}

impl<T> CompactBox<T> {
    pub fn new(value: T) -> CompactBox<T> {
        CompactBox {
            ptr: Compact::new(Box::leak(Box::new(value)).into()),
            owns: PhantomData,
        }
    }

    pub fn into_inner(this: Self) -> T {
        let this = std::mem::ManuallyDrop::new(this);
        // SAFETY: `this` is given up here, once.
        unsafe { *this.take_box() }
    }

    /// # Safety
    /// This box is not used, nor dropped, after the call.
    unsafe fn take_box(&self) -> Box<T> {
        let ptr = self.ptr.get().as_ptr();
        // SAFETY: the pointer came from a `Box`; the caller's promise.
        unsafe {
            self.ptr.release();
            Box::from_raw(ptr)
        }
    }
}

impl<T> Drop for CompactBox<T> {
    fn drop(&mut self) {
        // SAFETY: dropped once.
        drop(unsafe { self.take_box() });
    }
}

impl<T> std::ops::Deref for CompactBox<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        // SAFETY: this value owns the object.
        unsafe { self.ptr.get().as_ref() }
    }
}

impl<T> std::ops::DerefMut for CompactBox<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: this value owns the object and is borrowed mutably.
        unsafe { self.ptr.get().as_mut() }
    }
}

impl<T: Default> Default for CompactBox<T> {
    fn default() -> Self {
        CompactBox::new(T::default())
    }
}

impl<T: Clone> Clone for CompactBox<T> {
    fn clone(&self) -> Self {
        CompactBox::new((**self).clone())
    }
}

impl<T: PartialEq> PartialEq for CompactBox<T> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T: Eq> Eq for CompactBox<T> {}

impl<T: fmt::Debug> fmt::Debug for CompactBox<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compact_pointer_gives_the_address_back() {
        assert_eq!(size_of::<Option<Compact<u64>>>(), 4);
        let boxes: Vec<Box<[u64; 2]>> = (0..10_000).map(|i| Box::new([i, i])).collect();
        for b in &boxes {
            let p = NonNull::from(&**b);
            assert_eq!(Compact::new(p).get(), p);
        }
        // Not a multiple of 16, and no address of a user's.
        let near = NonNull::from(&boxes[0][1]).as_ptr().addr();
        for address in [near, 8, 1 << ADDRESS_BITS, usize::MAX & !15] {
            let p = NonNull::new(std::ptr::without_provenance_mut::<u64>(address)).unwrap();
            let c = Compact::new(p);
            assert!(c.word.get() >= TABLE);
            assert_eq!(c.get(), p);
            // SAFETY: `c` is not used again.
            unsafe { c.release() };
        }
    }

    #[test]
    fn the_table_grows_and_reuses_places() {
        let odd = |i: usize| NonNull::new(std::ptr::without_provenance_mut::<u8>(i * 2 + 1));
        let all: Vec<_> = (0..3 * FIRST_CHUNK + 5)
            .map(|i| Compact::new(odd(i).unwrap()))
            .collect();
        assert!(in_the_table() >= all.len());
        for (i, c) in all.iter().enumerate() {
            assert_eq!(c.get(), odd(i).unwrap());
        }
        for c in all {
            // SAFETY: `c` is not used again.
            unsafe { c.release() };
        }
        assert_eq!(Outside::place(0), (0, 0));
        assert_eq!(Outside::place(4095), (0, 4095));
        assert_eq!(Outside::place(4096), (1, 0));
        assert_eq!(Outside::place(12287), (1, 8191));
        assert_eq!(Outside::place(12288), (2, 0));
    }

    #[test]
    fn a_compact_arc_is_an_arc() {
        let item = Arc::new(());
        let a = CompactArc::new((item.clone(), 7u64));
        let b = a.clone();
        assert!(CompactArc::ptr_eq(&a, &b) && a.1 == 7);
        assert_eq!(CompactArc::strong_count(&a), 2);
        drop(a);
        assert_eq!(
            (CompactArc::strong_count(&b), Arc::strong_count(&item)),
            (1, 2)
        );
        drop(b);
        assert_eq!(Arc::strong_count(&item), 1);
        let mut boxed = CompactBox::new((item.clone(), 1));
        boxed.1 = 2;
        assert_eq!(CompactBox::into_inner(boxed.clone()).1, 2);
        drop(boxed);
        assert_eq!(Arc::strong_count(&item), 1);
    }
    #[test]
    fn a_compact_any_keeps_the_type() {
        assert_eq!(size_of::<Option<CompactAny>>(), 8);
        let item = Arc::new(());
        let number = CompactAny::from(Arc::new(7u64) as AnyArc);
        let pair = CompactAny::from(Arc::new((item.clone(), 8u8)) as AnyArc);
        assert_eq!(number.downcast_ref::<u64>(), Some(&7));
        assert!(number.downcast_ref::<i64>().is_none());
        let again = pair.clone();
        assert_eq!(again.downcast_ref::<(Arc<()>, u8)>().unwrap().1, 8);
        let arc = pair.to_arc().downcast::<(Arc<()>, u8)>().unwrap();
        drop((pair, again));
        assert_eq!((Arc::strong_count(&arc), Arc::strong_count(&item)), (1, 2));
        drop(arc);
        assert_eq!(Arc::strong_count(&item), 1);
    }
    #[test]
    fn a_compact_dyn_calls_its_type() {
        assert_eq!(size_of::<Option<CompactDyn<dyn Any>>>(), 4);
        let item = Arc::new(());
        let of = |n: u8| CompactDyn::<dyn Any + Send + Sync>::new((item.clone(), n), |p| p);
        let (a, b) = (of(1), of(2));
        let c = b.clone();
        assert!(CompactDyn::ptr_eq(&b, &c) && !CompactDyn::ptr_eq(&a, &b));
        assert_eq!(c.downcast_ref::<(Arc<()>, u8)>().unwrap().1, 2);
        drop((a, b));
        assert_eq!(Arc::strong_count(&item), 2);
        drop(c);
        assert_eq!(Arc::strong_count(&item), 1);
        let nothing = CompactDyn::<dyn fmt::Debug>::new((), |p| p);
        assert_eq!(format!("{nothing:?}"), "()");
    }
}
