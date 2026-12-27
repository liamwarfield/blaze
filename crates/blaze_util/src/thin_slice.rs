//! An immutable, shared slice with a header value, behind one 4-byte pointer.
//!
//! PORT: no Java counterpart (performance). `Arc<[T]>` is two words at every holder,
//! `Arc<Vec<T>>` two allocations; the small lists of variables, structures and command lines
//! exist by the million. See [`crate::thin_str::ThinStr`] for strings.

use std::alloc::{Layout, alloc, dealloc, handle_alloc_error};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering, fence};

use crate::compact::Compact;

/// The start of the allocation; the items follow, at [`ThinSlice::items_offset`].
#[repr(C)]
struct Inner<H> {
    refs: AtomicU32,
    len: u32,
    header: H,
}

/// A shared `[T]` (as `Arc<[T]>`) of one word, with a value `H` before the items.
pub struct ThinSlice<T, H = ()> {
    ptr: Compact<Inner<H>>,
    owns: PhantomData<(Inner<H>, T)>,
}

// SAFETY: as `Arc<(H, [T])>`: the contents are shared immutably, and dropped by any holder.
unsafe impl<T: Send + Sync, H: Send + Sync> Send for ThinSlice<T, H> {}
unsafe impl<T: Send + Sync, H: Send + Sync> Sync for ThinSlice<T, H> {}

impl<T> ThinSlice<T> {
    pub fn new(items: Vec<T>) -> ThinSlice<T> {
        ThinSlice::with_header((), items)
    }
}

impl<T, H> ThinSlice<T, H> {
    pub fn with_header(header: H, mut items: Vec<T>) -> ThinSlice<T, H> {
        let len = items.len();
        let layout = Self::layout(len);
        let stored_len = u32::try_from(len).expect("a slice of less than 2^32 items");
        // SAFETY: the layout is not empty (it has the counts); the header and the items are
        // written inside it before the pointer is used. The items are moved: the vector's length
        // is zero when it is dropped.
        unsafe {
            let Some(ptr) = NonNull::new(alloc(layout).cast::<Inner<H>>()) else {
                handle_alloc_error(layout)
            };
            ptr.write(Inner {
                refs: AtomicU32::new(1),
                len: stored_len,
                header,
            });
            items.set_len(0);
            std::ptr::copy_nonoverlapping(items.as_ptr(), Self::items(ptr), len);
            ThinSlice {
                ptr: Compact::new(ptr),
                owns: PhantomData,
            }
        }
    }

    const fn items_offset() -> usize {
        std::mem::size_of::<Inner<H>>().next_multiple_of(std::mem::align_of::<T>())
    }

    fn layout(len: usize) -> Layout {
        let (layout, offset) = Layout::array::<T>(len)
            .and_then(|items| Layout::new::<Inner<H>>().extend(items))
            .expect("a slice that fits in memory");
        debug_assert_eq!(offset, Self::items_offset());
        layout
    }

    /// The place of the items.
    ///
    /// # Safety
    /// `ptr` is an allocation of [`Self::layout`].
    unsafe fn items(ptr: NonNull<Inner<H>>) -> *mut T {
        // SAFETY: the offset is inside the allocation, or its end for a slice without items.
        unsafe { ptr.as_ptr().byte_add(Self::items_offset()).cast() }
    }

    fn inner(&self) -> &Inner<H> {
        // SAFETY: the allocation lives as long as a holder does.
        unsafe { self.ptr.get().as_ref() }
    }

    pub fn header(&self) -> &H {
        &self.inner().header
    }

    pub fn as_slice(&self) -> &[T] {
        // SAFETY: `with_header` wrote `len` items there; they are not changed while shared.
        unsafe {
            std::slice::from_raw_parts(Self::items(self.ptr.get()), self.inner().len as usize)
        }
    }

    /// How many hold the object now.
    pub fn holders(&self) -> usize {
        self.inner().refs.load(Ordering::Relaxed) as usize
    }

    /// Whether both are the same object.
    pub fn ptr_eq(a: &Self, b: &Self) -> bool {
        a.ptr == b.ptr
    }

    /// The address of the object, its identity while it lives.
    pub fn address(&self) -> usize {
        self.ptr.get().as_ptr() as usize
    }
}

// SAFETY: a `Compact`, whose word is not 0; it does not change while shared.
unsafe impl<T, H> crate::compact::OneWord for ThinSlice<T, H> {}

impl<T, H> Clone for ThinSlice<T, H> {
    #[inline]
    fn clone(&self) -> Self {
        // Ordering: as `Arc::clone`. A count that wraps would free a slice in use.
        if self.inner().refs.fetch_add(1, Ordering::Relaxed) > u32::MAX / 2 {
            std::process::abort();
        }
        ThinSlice {
            ptr: self.ptr,
            owns: PhantomData,
        }
    }
}

impl<T, H> Drop for ThinSlice<T, H> {
    #[inline]
    fn drop(&mut self) {
        if self.inner().refs.fetch_sub(1, Ordering::Release) != 1 {
            return;
        }
        fence(Ordering::Acquire);
        let (len, ptr) = (self.inner().len as usize, self.ptr.get());
        // SAFETY: this was the last holder; the contents are dropped once, and the layout is
        // that of the allocation.
        unsafe {
            std::ptr::drop_in_place(std::ptr::slice_from_raw_parts_mut(Self::items(ptr), len));
            std::ptr::drop_in_place(&raw mut (*ptr.as_ptr()).header);
            self.ptr.release();
            dealloc(ptr.as_ptr().cast(), Self::layout(len));
        }
    }
}

impl<T, H> std::ops::Deref for ThinSlice<T, H> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T: PartialEq, H: PartialEq> PartialEq for ThinSlice<T, H> {
    fn eq(&self, other: &Self) -> bool {
        ThinSlice::ptr_eq(self, other)
            || self.header() == other.header() && self.as_slice() == other.as_slice()
    }
}

impl<T: Eq, H: Eq> Eq for ThinSlice<T, H> {}

impl<T: Hash, H: Hash> Hash for ThinSlice<T, H> {
    fn hash<S: Hasher>(&self, state: &mut S) {
        self.header().hash(state);
        self.as_slice().hash(state);
    }
}

impl<T: fmt::Debug, H> fmt::Debug for ThinSlice<T, H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_slice().fmt(f)
    }
}

impl<T> FromIterator<T> for ThinSlice<T> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        ThinSlice::new(items.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::ThinSlice;

    #[test]
    fn a_thin_slice_is_its_items_and_header() {
        assert_eq!(std::mem::size_of::<Option<ThinSlice<String, u64>>>(), 4);
        let a = ThinSlice::with_header(7u64, vec!["a".to_owned(), "b".to_owned()]);
        let b = a.clone();
        assert!(ThinSlice::ptr_eq(&a, &b));
        drop(a);
        assert_eq!((*b.header(), &b[..]), (7, &["a".into(), "b".into()][..]));
        assert_eq!(b, ThinSlice::with_header(7, b.to_vec()));
        assert_ne!(b, ThinSlice::with_header(8, b.to_vec()));
        assert!(ThinSlice::<u128>::new(Vec::new()).is_empty());
        assert_eq!(&ThinSlice::new(vec![1u128, 2])[..], &[1, 2]);
        assert_eq!(
            &ThinSlice::with_header(1u8, vec![1u8, 2, 3])[..],
            &[1, 2, 3]
        );
    }

    #[test]
    fn the_last_holder_drops_the_contents_once() {
        let item = Arc::new(());
        let slice = ThinSlice::with_header(item.clone(), vec![item.clone(), item.clone()]);
        assert_eq!(Arc::strong_count(&item), 4);
        std::thread::scope(|s| {
            for _ in 0..4 {
                let mine = slice.clone();
                s.spawn(move || assert_eq!(mine.len(), 2));
            }
        });
        assert_eq!(Arc::strong_count(&item), 4);
        drop(slice);
        assert_eq!(Arc::strong_count(&item), 1);
    }
}
