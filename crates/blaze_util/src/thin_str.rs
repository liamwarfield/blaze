//! An immutable, shared string behind one 4-byte pointer.
//!
//! PORT: no Java counterpart (performance). A Java `String` field is one (compressed) reference;
//! `Arc<str>` is two words and its allocation begins with two more. Paths, label names and
//! command line strings exist by the million, mostly as a field next to a tag, where the second
//! word costs up to 16 bytes per holder.

use std::alloc::{Layout, alloc, dealloc, handle_alloc_error};
use std::borrow::Borrow;
use std::fmt;
use std::hash::BuildHasher;
use std::hash::{Hash, Hasher};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering, fence};

use crate::compact::Compact;
use crate::shared_table::SharedTable;

/// The start of the allocation; the string's bytes follow.
#[repr(C)]
struct Header {
    refs: AtomicU32,
    /// The length in the upper 30 bits, the tag in the lower 2.
    len_and_tag: u32,
}

const TAG_BITS: u32 = 2;

/// A shared `str` (as `Arc<str>`) of one word, with a 2-bit tag of its creator's.
pub struct ThinStr(Compact<Header>);

// SAFETY: as `Arc<str>`: the string is immutable and the count atomic.
unsafe impl Send for ThinStr {}
unsafe impl Sync for ThinStr {}

impl ThinStr {
    pub fn new(s: &str) -> ThinStr {
        ThinStr::with_tag(s, 0)
    }

    /// A copy of a string that many objects hold (an argument, an attribute value): those that
    /// are not long are shared through a table of fixed size.
    pub fn shared(s: &str) -> ThinStr {
        Self::shared_or(s, || ThinStr::new(s))
    }

    /// [`ThinStr::shared`] of a string without a tag that is there already: itself, if the table
    /// has no equal one.
    pub fn into_shared(self) -> ThinStr {
        assert_eq!(0, self.tag(), "the strings of the table have no tag");
        Self::shared_or(&self, || self.clone())
    }

    fn shared_or(s: &str, make: impl Fn() -> ThinStr) -> ThinStr {
        static TABLE: SharedTable<ThinStr, 64, 1024> = SharedTable::new();
        if s.len() > 256 {
            return make();
        }
        TABLE.get_or_insert(
            crate::FastFixedState::default().hash_one(s),
            |existing| existing.as_str() == s,
            |existing| existing.header().refs.load(Ordering::Relaxed) as usize,
            make,
        )
    }

    /// `tag` is kept with the string ([`Self::tag`]) and is no part of its value.
    pub fn with_tag(s: &str, tag: u8) -> ThinStr {
        assert!(u32::from(tag) < 1 << TAG_BITS, "tag {tag}");
        assert!(
            s.len() < 1 << (32 - TAG_BITS),
            "a string of {} bytes",
            s.len()
        );
        let layout = Self::layout(s.len());
        // SAFETY: the layout is not empty (it has the header); the header and the bytes are
        // written inside it before the pointer is used.
        unsafe {
            let Some(p) = NonNull::new(alloc(layout).cast::<Header>()) else {
                handle_alloc_error(layout)
            };
            p.write(Header {
                refs: AtomicU32::new(1),
                len_and_tag: (s.len() as u32) << TAG_BITS | u32::from(tag),
            });
            std::ptr::copy_nonoverlapping(s.as_ptr(), p.add(1).cast::<u8>().as_ptr(), s.len());
            ThinStr(Compact::new(p))
        }
    }

    fn layout(len: usize) -> Layout {
        let align = std::mem::align_of::<Header>();
        Layout::from_size_align(std::mem::size_of::<Header>() + len, align).expect("a short string")
    }

    fn header(&self) -> &Header {
        // SAFETY: the allocation lives as long as a holder does.
        unsafe { self.0.get().as_ref() }
    }

    pub fn as_str(&self) -> &str {
        let len = (self.header().len_and_tag >> TAG_BITS) as usize;
        // SAFETY: `with_tag` wrote `len` bytes of a `str` after the header.
        unsafe {
            let bytes = std::slice::from_raw_parts(self.0.get().add(1).cast::<u8>().as_ptr(), len);
            std::str::from_utf8_unchecked(bytes)
        }
    }

    pub fn tag(&self) -> u8 {
        (self.header().len_and_tag & ((1 << TAG_BITS) - 1)) as u8
    }

    /// Whether both are the same object.
    pub fn ptr_eq(a: &ThinStr, b: &ThinStr) -> bool {
        a.0 == b.0
    }
}

// SAFETY: a `Compact`, whose word is not 0; it does not change while shared.
unsafe impl crate::compact::OneWord for ThinStr {}

impl Clone for ThinStr {
    #[inline]
    fn clone(&self) -> ThinStr {
        // Ordering: as `Arc::clone`. A count that wraps would free a string in use.
        if self.header().refs.fetch_add(1, Ordering::Relaxed) > u32::MAX / 2 {
            std::process::abort();
        }
        ThinStr(self.0)
    }
}

impl Drop for ThinStr {
    #[inline]
    fn drop(&mut self) {
        if self.header().refs.fetch_sub(1, Ordering::Release) != 1 {
            return;
        }
        fence(Ordering::Acquire);
        let layout = Self::layout(self.as_str().len());
        // SAFETY: this was the last holder; the layout is that of the allocation.
        unsafe {
            let ptr = self.0.get();
            self.0.release();
            dealloc(ptr.as_ptr().cast(), layout);
        }
    }
}

impl std::ops::Deref for ThinStr {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for ThinStr {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl Borrow<str> for ThinStr {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl From<&str> for ThinStr {
    fn from(s: &str) -> ThinStr {
        ThinStr::new(s)
    }
}

impl From<String> for ThinStr {
    fn from(s: String) -> ThinStr {
        ThinStr::new(&s)
    }
}

impl PartialEq for ThinStr {
    fn eq(&self, other: &ThinStr) -> bool {
        ThinStr::ptr_eq(self, other) || self.as_str() == other.as_str()
    }
}

impl Eq for ThinStr {}

impl Hash for ThinStr {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl fmt::Display for ThinStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.as_str(), f)
    }
}

impl fmt::Debug for ThinStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thin_str_is_its_string() {
        for s in ["", "a", "a/b/c", "größe", &"x".repeat(5000)] {
            for tag in 0..4 {
                let t = ThinStr::with_tag(s, tag);
                let u = t.clone();
                assert!(ThinStr::ptr_eq(&t, &u));
                drop(t);
                assert_eq!((u.as_str(), u.tag()), (s, tag));
                assert_eq!(u, ThinStr::new(s));
                assert!(!ThinStr::ptr_eq(&u, &ThinStr::new(s)));
            }
        }
        assert_ne!(ThinStr::new("a"), ThinStr::new("b"));
        assert_eq!(std::mem::size_of::<Option<ThinStr>>(), 4);
    }

    #[test]
    fn threads_share_a_thin_str() {
        let t = ThinStr::new("shared");
        std::thread::scope(|s| {
            for _ in 0..4 {
                let t = t.clone();
                s.spawn(move || {
                    for _ in 0..10_000 {
                        assert_eq!(t.clone().as_str(), "shared");
                    }
                });
            }
        });
        assert_eq!(t.header().refs.load(Ordering::Relaxed), 1);
    }
}
