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
use std::mem::ManuallyDrop;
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

/// No word is left for an address. As running out of memory, this ends the process: a caller may
/// be between two steps that a panic must not come between.
#[cold]
fn out_of_words() -> ! {
    // `eprintln!` panics when standard error is closed.
    let _ = std::io::Write::write_all(
        &mut std::io::stderr(),
        b"out of memory: no four-byte pointer is left\n",
    );
    std::process::abort()
}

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
            if chunk >= self.chunks.len() {
                out_of_words();
            }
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
#[repr(transparent)]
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
    ///
    /// # Safety
    /// `word` came from [`Compact::to_bits`] of a pointer that is not released.
    #[inline]
    pub unsafe fn from_bits(word: NonZeroU32) -> Compact<T> {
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

/// An `Arc<T>` of a trait object in eight bytes instead of sixteen: the object and, as its
/// distance from [`IMAGE`], the table of its type.
pub struct SmallDyn<T: ?Sized> {
    object: Compact<()>,
    table: u32,
    owns: PhantomData<Arc<T>>,
}

/// An `Arc<dyn Any + Send + Sync>` in eight bytes.
pub type CompactAny = SmallDyn<dyn Any + Send + Sync>;

// SAFETY: owns an `Arc` of a `Send` and `Sync` type.
unsafe impl<T: ?Sized + Send + Sync> Send for SmallDyn<T> {}
unsafe impl<T: ?Sized + Send + Sync> Sync for SmallDyn<T> {}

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

impl<T: ?Sized> From<Arc<T>> for SmallDyn<T> {
    #[inline]
    fn from(value: Arc<T>) -> Self {
        let (object, table) = split(Arc::into_raw(value));
        SmallDyn {
            object: Compact::new(NonNull::new(object.cast_mut()).expect("not null")),
            table,
            owns: PhantomData,
        }
    }
}

impl<T: ?Sized> SmallDyn<T> {
    #[inline]
    fn raw(&self) -> *const T {
        // SAFETY: `from` split it.
        unsafe { join(self.object.get().as_ptr(), self.table) }
    }

    /// The same object as an [`Arc`] (one more holder).
    #[inline]
    pub fn to_arc(&self) -> Arc<T> {
        Arc::clone(&self.as_arc())
    }

    /// The [`Arc`] this holder stands for.
    #[inline]
    pub fn as_arc(&self) -> BorrowedArc<'_, T> {
        // SAFETY: the pointer came from `Arc::into_raw`, and this holder keeps its count while
        // the borrow lasts, which gives none up.
        BorrowedArc(
            ManuallyDrop::new(unsafe { Arc::from_raw(self.raw()) }),
            PhantomData,
        )
    }
}

impl<T: ?Sized> std::ops::Deref for SmallDyn<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        // SAFETY: this holder keeps the object alive.
        unsafe { &*self.raw() }
    }
}

impl<T: ?Sized> Clone for SmallDyn<T> {
    #[inline]
    fn clone(&self) -> Self {
        // An address in the table of addresses gets a place for each holder.
        SmallDyn::from(self.to_arc())
    }
}

impl<T: ?Sized> Drop for SmallDyn<T> {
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

impl<T: ?Sized + fmt::Debug> fmt::Debug for SmallDyn<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
    }
}

/// An [`Arc`] that a [`SmallArc`] or a [`SmallDyn`] holds.
pub struct BorrowedArc<'a, T: ?Sized>(ManuallyDrop<Arc<T>>, PhantomData<&'a T>);

impl<T: ?Sized> std::ops::Deref for BorrowedArc<'_, T> {
    type Target = Arc<T>;

    #[inline]
    fn deref(&self) -> &Arc<T> {
        &self.0
    }
}

/// An `Arc<T>` in four bytes. Its object is that of the [`Arc`] it was made from (unlike a
/// [`CompactArc`]'s, which has a smaller count beside it), so that it can be handed out as one.
pub struct SmallArc<T> {
    object: Compact<T>,
    owns: PhantomData<Arc<T>>,
}

// SAFETY: owns an `Arc`.
unsafe impl<T: Send + Sync> Send for SmallArc<T> {}
unsafe impl<T: Send + Sync> Sync for SmallArc<T> {}

impl<T> From<Arc<T>> for SmallArc<T> {
    #[inline]
    fn from(value: Arc<T>) -> Self {
        let object = NonNull::new(Arc::into_raw(value).cast_mut()).expect("not null");
        SmallArc {
            object: Compact::new(object),
            owns: PhantomData,
        }
    }
}

impl<T> SmallArc<T> {
    pub fn new(value: T) -> SmallArc<T> {
        Arc::new(value).into()
    }

    /// The same object as an [`Arc`] (one more holder).
    #[inline]
    pub fn to_arc(&self) -> Arc<T> {
        Arc::clone(&self.as_arc())
    }

    /// The [`Arc`] this holder stands for.
    #[inline]
    pub fn as_arc(&self) -> BorrowedArc<'_, T> {
        // SAFETY: the pointer came from `Arc::into_raw`, and this holder keeps its count while
        // the borrow lasts, which gives none up.
        BorrowedArc(
            ManuallyDrop::new(unsafe { Arc::from_raw(self.object.get().as_ptr()) }),
            PhantomData,
        )
    }

    #[inline]
    pub fn ptr_eq(a: &Self, b: &Self) -> bool {
        a.object.get() == b.object.get()
    }
}

impl<T> std::ops::Deref for SmallArc<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        // SAFETY: this holder keeps the object alive.
        unsafe { self.object.get().as_ref() }
    }
}

impl<T> Clone for SmallArc<T> {
    #[inline]
    fn clone(&self) -> Self {
        self.to_arc().into()
    }
}

impl<T> Drop for SmallArc<T> {
    #[inline]
    fn drop(&mut self) {
        let raw = self.object.get().as_ptr();
        // SAFETY: this holder's word and its count are given up once.
        unsafe {
            self.object.release();
            drop(Arc::from_raw(raw));
        }
    }
}

impl<T: PartialEq> PartialEq for SmallArc<T> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T: Eq> Eq for SmallArc<T> {}

impl<T: Hash> Hash for SmallArc<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (**self).hash(state);
    }
}

impl<T: fmt::Debug> fmt::Debug for SmallArc<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (**self).fmt(f)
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
    ///
    /// # Safety
    /// `as_dyn` gives back the pointer it gets, as a pointer to the trait object of `V`.
    pub unsafe fn new<V>(value: V, as_dyn: fn(*const V) -> *const T) -> CompactDyn<T> {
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

/// A type that is one word, as a [`Compact`] is.
///
/// # Safety
/// A value has the size and the alignment of a `u32`, is never 0, and does not change through a
/// shared reference.
pub unsafe trait OneWord {}

// SAFETY: each is a `Compact` (whose word is not 0) beside a `PhantomData`.
unsafe impl<T> OneWord for CompactArc<T> {}
// SAFETY: as above.
unsafe impl<T> OneWord for SmallArc<T> {}
// SAFETY: as above.
unsafe impl<T: ?Sized> OneWord for CompactDyn<T> {}
// SAFETY: as above.
unsafe impl<T> OneWord for CompactBox<T> {}

/// A [`std::sync::OnceLock`] of a one-word value, itself of one word.
pub struct CompactOnce<T: OneWord> {
    /// The value, or 0 before it is set.
    word: AtomicU32,
    /// It is shared between threads on the conditions of the standard cell.
    owns: PhantomData<std::sync::OnceLock<T>>,
}

impl<T: OneWord> CompactOnce<T> {
    pub const fn new() -> CompactOnce<T> {
        const {
            assert!(std::mem::size_of::<T>() == 4 && std::mem::align_of::<T>() == 4);
        }
        CompactOnce {
            word: AtomicU32::new(0),
            owns: PhantomData,
        }
    }

    #[inline]
    pub fn get(&self) -> Option<&T> {
        // Ordering: with the store of `set`, whose thread wrote what the value points to.
        if self.word.load(Ordering::Acquire) == 0 {
            return None;
        }
        // SAFETY: the word is a value moved in by `set`; it does not change any more while
        // `self` is shared.
        Some(unsafe { &*(&raw const self.word).cast::<T>() })
    }

    /// Stores the value, or gives it back if there is one already.
    pub fn set(&self, value: T) -> Result<(), T> {
        let value = ManuallyDrop::new(value);
        // SAFETY: `new` checked the size, and the trait promises a value of one plain word.
        let word = unsafe { std::mem::transmute_copy::<ManuallyDrop<T>, u32>(&value) };
        debug_assert_ne!(word, 0);
        match self
            .word
            .compare_exchange(0, word, Ordering::AcqRel, Ordering::Acquire)
        {
            Ok(_) => Ok(()),
            Err(_) => Err(ManuallyDrop::into_inner(value)),
        }
    }

    /// The value; `make` gives it if there is none (and is dropped if another thread was first).
    pub fn get_or_init(&self, make: impl FnOnce() -> T) -> &T {
        if self.get().is_none() {
            let _ = self.set(make());
        }
        self.get().expect("a value that was just set")
    }
}

impl<T: OneWord> Drop for CompactOnce<T> {
    fn drop(&mut self) {
        if *self.word.get_mut() != 0 {
            // SAFETY: the word is a value that `set` moved in; nobody else has the cell.
            unsafe { std::ptr::drop_in_place((&raw mut self.word).cast::<T>()) };
        }
    }
}

impl<T: OneWord> Default for CompactOnce<T> {
    fn default() -> Self {
        CompactOnce::new()
    }
}

impl<T: OneWord + Clone> Clone for CompactOnce<T> {
    fn clone(&self) -> Self {
        let copy = CompactOnce::new();
        if let Some(value) = self.get() {
            let _ = copy.set(value.clone());
        }
        copy
    }
}

impl<T: OneWord + fmt::Debug> fmt::Debug for CompactOnce<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.get().fmt(f)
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

impl<T: Hash> Hash for CompactBox<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (**self).hash(state)
    }
}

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
        let number = CompactAny::from(Arc::new(7u64) as Arc<dyn Any + Send + Sync>);
        let pair = CompactAny::from(Arc::new((item.clone(), 8u8)) as Arc<dyn Any + Send + Sync>);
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
        // SAFETY (both): `|p| p` is the conversion alone.
        let of =
            |n: u8| unsafe { CompactDyn::<dyn Any + Send + Sync>::new((item.clone(), n), |p| p) };
        let (a, b) = (of(1), of(2));
        let c = b.clone();
        assert!(CompactDyn::ptr_eq(&b, &c) && !CompactDyn::ptr_eq(&a, &b));
        assert_eq!(c.downcast_ref::<(Arc<()>, u8)>().unwrap().1, 2);
        drop((a, b));
        assert_eq!(Arc::strong_count(&item), 2);
        drop(c);
        assert_eq!(Arc::strong_count(&item), 1);
        let nothing = unsafe { CompactDyn::<dyn fmt::Debug>::new((), |p| p) };
        assert_eq!(format!("{nothing:?}"), "()");
    }

    #[test]
    fn a_once_cell_keeps_its_first_value() {
        assert_eq!(size_of::<CompactOnce<CompactArc<u64>>>(), 4);
        let first = CompactArc::new(1u64);
        let cell = CompactOnce::new();
        assert!(cell.get().is_none());
        assert!(cell.set(first.clone()).is_ok());
        assert_eq!(cell.set(CompactArc::new(2)).map_err(|v| *v), Err(2));
        assert_eq!(**cell.get_or_init(|| unreachable!()), 1);
        assert_eq!(CompactArc::strong_count(&first), 2);
        let copy = cell.clone();
        assert_eq!(CompactArc::strong_count(&first), 3);
        drop((cell, copy));
        assert_eq!(CompactArc::strong_count(&first), 1);
    }

    #[test]
    fn a_once_cell_is_set_by_one_of_many_threads() {
        for _ in 0..200 {
            let cell = CompactOnce::new();
            let seen: Vec<usize> = std::thread::scope(|scope| {
                let threads: Vec<_> = (0..4usize)
                    .map(|i| {
                        scope.spawn({
                            let cell = &cell;
                            move || **cell.get_or_init(|| CompactArc::new(i))
                        })
                    })
                    .collect();
                threads.into_iter().map(|t| t.join().unwrap()).collect()
            });
            assert!(seen.iter().all(|&v| v == seen[0]), "{seen:?}");
        }
    }

    #[test]
    fn small_arcs_hold_and_give_back_their_arc() {
        let arc = Arc::new(String::from("shared"));
        let small = SmallArc::from(arc.clone());
        assert_eq!(size_of::<Option<SmallArc<String>>>(), 4);
        assert!(Arc::ptr_eq(&arc, &small.as_arc()));
        assert_eq!(Arc::strong_count(&arc), 2);
        let other = small.clone();
        assert!(SmallArc::ptr_eq(&small, &other));
        assert_eq!(Arc::strong_count(&small.as_arc()), 3);
        assert_eq!(*other, "shared");
        drop((small, other));
        assert_eq!(Arc::strong_count(&arc), 1);

        let shown: Arc<dyn std::fmt::Display + Send + Sync> = arc.clone();
        let small = SmallDyn::from(shown);
        assert_eq!(size_of_val(&small), 8);
        assert_eq!(small.clone().to_string(), "shared");
        assert_eq!(small.to_arc().to_string(), "shared");
        drop(small);
        assert_eq!(Arc::strong_count(&arc), 1);
    }
}
