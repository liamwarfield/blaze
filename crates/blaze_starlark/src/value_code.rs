//! Frozen Starlark values of four bytes.
//!
//! PORT: no Java counterpart (memory), see [`blaze_util::compact`]. The values of structs, depsets
//! and command lines are frozen objects at multiples of 8 bytes, or small numbers.
//!
//! A [`ValueCode`] has a segment of 64 MiB in the highest 8 bits, then the place in it in units
//! of 8 bytes, then whether the value is a string (a tag of Starlark's own pointers). The
//! segments get their numbers in the order of their first use: 254 of them, 16 GiB of address
//! space with frozen values in it. A value past that has no code; its holder keeps the value.

use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use parking_lot::Mutex;
use starlark::values::FrozenValue;

const SEGMENT_BITS: u32 = 26;
const ADDRESS_BITS: u32 = 47;
const PLACE_SHIFT: u32 = 24;
/// The "segment" of the numbers, which are in the place.
const NUMBER: u32 = 0xff;

/// The tags of `starlark`'s `RawPointer`: the lowest three bits.
const TAG_MASK: usize = 0b111;
const TAG_STR: usize = 0b100;
const TAG_INT: usize = 0b010;
/// A number is in the high half of its word.
const INT_SHIFT: u32 = 32;
const INT_BITS: u32 = PLACE_SHIFT - 1;

const _: () = assert!(size_of::<FrozenValue>() == size_of::<usize>() && usize::BITS == 64);

/// The address of each numbered segment, written once, before its number is given out.
static SEGMENTS: [AtomicUsize; 256] = [const { AtomicUsize::new(0) }; 256];

/// The number of each segment of the address space, or 0. (Mostly untouched pages.)
static NUMBERS: [AtomicU8; 1 << (ADDRESS_BITS - SEGMENT_BITS)] =
    [const { AtomicU8::new(0) }; 1 << (ADDRESS_BITS - SEGMENT_BITS)];

/// How many segments have a number.
static NUMBERED: Mutex<u8> = Mutex::new(0);

/// The number of a segment, now or from now on; 0 if there is none left.
#[cold]
fn number(segment: usize) -> u8 {
    let mut numbered = NUMBERED.lock();
    let known = &NUMBERS[segment];
    if known.load(Ordering::Relaxed) == 0 && u32::from(*numbered) + 1 < NUMBER {
        *numbered += 1;
        SEGMENTS[usize::from(*numbered)].store(segment << SEGMENT_BITS, Ordering::Relaxed);
        known.store(*numbered, Ordering::Release);
    }
    known.load(Ordering::Relaxed)
}

/// A frozen value in four bytes. It keeps nothing alive, as a [`FrozenValue`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct ValueCode(NonZeroU32);

impl ValueCode {
    /// The code of `value`, if it has one.
    #[inline]
    pub fn new(value: FrozenValue) -> Option<ValueCode> {
        // SAFETY: a `FrozenValue` is one initialized word (the size is asserted above).
        let word = unsafe { std::mem::transmute::<FrozenValue, usize>(value) };
        let tags = word & TAG_MASK;
        if tags == TAG_INT {
            let number = (word as i64 >> INT_SHIFT) as i32;
            let kept = number << (32 - INT_BITS) >> (32 - INT_BITS);
            if kept != number || word as u32 != TAG_INT as u32 {
                return None;
            }
            let place = (number as u32) & ((1 << INT_BITS) - 1);
            return NonZeroU32::new(NUMBER << PLACE_SHIFT | place << 1).map(ValueCode);
        }
        if tags & !TAG_STR != 0 {
            return None;
        }
        let segment = word >> SEGMENT_BITS;
        let mut n = NUMBERS.get(segment)?.load(Ordering::Acquire);
        if n == 0 {
            n = number(segment);
            if n == 0 {
                return None;
            }
        }
        let place = (word & ((1 << SEGMENT_BITS) - 1)) >> 3;
        let string = u32::from(tags == TAG_STR);
        NonZeroU32::new(u32::from(n) << PLACE_SHIFT | (place as u32) << 1 | string).map(ValueCode)
    }

    /// The codes of `values`, if all have one.
    pub fn all(values: &[FrozenValue]) -> Option<Vec<ValueCode>> {
        values.iter().map(|v| ValueCode::new(*v)).collect()
    }

    #[inline]
    pub fn get(self) -> FrozenValue {
        let code = self.0.get();
        let place = code & ((1 << PLACE_SHIFT) - 1);
        let segment = code >> PLACE_SHIFT;
        let word = if segment == NUMBER {
            let number = (place << (32 - PLACE_SHIFT)) as i32 >> (32 - INT_BITS);
            (i64::from(number) << INT_SHIFT) as usize | TAG_INT
        } else {
            // Whoever has a code got it after its segment's address was stored.
            SEGMENTS[segment as usize].load(Ordering::Relaxed)
                | ((place >> 1) as usize) << 3
                | ((place & 1) as usize) * TAG_STR
        };
        // SAFETY: the word of the value that `new` got.
        unsafe { std::mem::transmute::<usize, FrozenValue>(word) }
    }
}

#[cfg(test)]
mod tests {
    use starlark::values::FrozenHeap;

    use super::*;

    fn word(value: FrozenValue) -> usize {
        // SAFETY: as in `ValueCode::new`.
        unsafe { std::mem::transmute(value) }
    }

    #[test]
    fn a_code_gives_its_value_back() {
        let heap = FrozenHeap::new();
        let mut values = vec![
            FrozenValue::new_none(),
            FrozenValue::new_bool(true),
            FrozenValue::new_bool(false),
            heap.alloc(""),
            heap.alloc("a"),
        ];
        for i in 0..20_000 {
            values.push(heap.alloc(format!("a string {i}").as_str()));
            values.push(heap.alloc((i, "x")));
        }
        for i in [0, 1, -1, 77, (1 << 22) - 1, -(1 << 22)] {
            values.push(heap.alloc(i));
        }
        let codes = ValueCode::all(&values).expect("all have a code");
        for (value, code) in values.iter().zip(codes) {
            assert_eq!(word(*value), word(code.get()));
        }
        assert_eq!(values[4].to_value().unpack_str(), Some("a"));
    }

    #[test]
    fn a_large_number_has_no_code() {
        let heap = FrozenHeap::new();
        for i in [1 << 22, -(1 << 22) - 1, i32::MAX, i32::MIN] {
            assert_eq!(None, ValueCode::new(heap.alloc(i)));
        }
    }
}
