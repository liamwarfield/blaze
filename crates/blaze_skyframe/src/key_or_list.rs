//! One key, or a list of them, behind one 4-byte pointer.
//!
//! PORT: no Java counterpart as a type (performance): the fields of Java's nodes for direct and
//! reverse deps are an `Object` that is a bare `SkyKey` or a list, told apart by `instanceof`.
//! Here the first word of the object tells it: that of a key is its count of holders, below
//! [`LIST`] (`SkyKey::clone` aborts at half the range), and a list sets that bit in its own.

use std::sync::atomic::{AtomicU32, Ordering};

use blaze_util::compact::Compact;

use crate::SkyKey;

/// The bit that the first word of every list has.
pub(crate) const LIST: u32 = 1 << 31;

/// A pointer that owns a key's holder or a list. It has no `Drop`: the field's type frees it.
pub(crate) struct KeyOrList(Compact<AtomicU32>);

const _: () = assert!(size_of::<Option<KeyOrList>>() == 4);

impl KeyOrList {
    pub(crate) fn of_key(key: SkyKey) -> KeyOrList {
        KeyOrList(key.into_compact())
    }

    /// # Safety
    /// `list` begins with a `u32` that has the bit [`LIST`] for as long as this value is used.
    pub(crate) unsafe fn of_list<T>(list: Compact<T>) -> KeyOrList {
        KeyOrList(list.cast())
    }

    /// The first word: of a list, if it has the bit [`LIST`].
    pub(crate) fn first_word(&self) -> u32 {
        // SAFETY: the object lives as long as this value, and begins with a `u32`. A key's
        // changes under other holders, by atomic operations.
        unsafe { self.0.get().as_ref() }.load(Ordering::Relaxed)
    }

    /// The key, unless this is a list.
    pub(crate) fn key(&self) -> Option<&SkyKey> {
        // SAFETY: not a list, so `of_key` made it.
        (self.first_word() & LIST == 0).then(|| unsafe { SkyKey::from_compact_ref(&self.0) })
    }

    /// The pointer that [`Self::of_list`] got.
    ///
    /// # Safety
    /// This is a list, of that type.
    pub(crate) unsafe fn list<T>(&self) -> Compact<T> {
        self.0.cast()
    }

    /// The key, given up by this value.
    ///
    /// # Safety
    /// This is not a list.
    pub(crate) unsafe fn into_key(self) -> SkyKey {
        // SAFETY: the caller's; `of_key` made it and the value is used up.
        unsafe { SkyKey::from_compact(self.0) }
    }
}
