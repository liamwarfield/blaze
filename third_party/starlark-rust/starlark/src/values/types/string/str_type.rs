/*
 * Copyright 2018 The Starlark in Rust Authors.
 * Copyright (c) Facebook, Inc. and its affiliates.
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *     https://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

use std::cmp;
use std::cmp::Ordering;
use std::fmt;
use std::fmt::Debug;
use std::fmt::Display;
use std::hash::Hash;
use std::hash::Hasher;
use std::mem;
use std::ops::Deref;
use std::slice;
use std::str;
use std::sync::atomic;

use allocative::Allocative;
use serde::Serialize;
use starlark_derive::ProvidesStaticType;
use starlark_derive::starlark_value;
use starlark_map::Hashed;
use starlark_map::StarlarkHashValue;
use starlark_map::StarlarkHasher;
use starlark_syntax::fast_string;
use starlark_syntax::fast_string::CharIndex;
use starlark_syntax::fast_string::StrIndices;

use crate as starlark;
use crate::collections::aligned_padded_str::AlignedPaddedStr;
use crate::environment::Methods;
use crate::private::Private;
use crate::typing::Ty;
use crate::values::Freeze;
use crate::values::FreezeResult;
use crate::values::Freezer;
use crate::values::Heap;
use crate::values::StarlarkValue;
use crate::values::UnpackValue;
use crate::values::Value;
use crate::values::ValueError;
use crate::values::index::apply_slice;
use crate::values::none::NoneOr;
use crate::values::string::interpolation;
use crate::values::string::repr::string_repr;

/// The result of calling `type()` on strings.
pub const STRING_TYPE: &str = "string";

#[repr(C)] // We want the body to come after len
#[derive(ProvidesStaticType, Allocative)]
pub(crate) struct StarlarkStrN<const N: usize> {
    // Lazily-initialized cached hash code.
    pub(crate) hash: atomic::AtomicU32,
    // Length in bytes.
    pub(crate) len: u32,
    // Followed by an unsized block, meaning this type is unsized.
    // But we can't mark it as such since we really want &StarlarkStr to
    // take up only one word.
    pub(crate) body: [usize; N],
}

/// A pointer to this type represents a Starlark string.
/// Use of this type is discouraged and not considered stable.
#[derive(ProvidesStaticType, Allocative)]
#[repr(C)]
pub struct StarlarkStr {
    str: StarlarkStrN<0>,
}

impl<const N: usize> Freeze for StarlarkStrN<N> {
    type Frozen = StarlarkStrN<N>;

    fn freeze(self, _freezer: &Freezer) -> FreezeResult<Self::Frozen> {
        Ok(self)
    }
}

impl Freeze for StarlarkStr {
    type Frozen = StarlarkStr;

    fn freeze(self, _freezer: &Freezer) -> FreezeResult<Self::Frozen> {
        Ok(self)
    }
}

impl Deref for StarlarkStr {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq for StarlarkStr {
    fn eq(&self, other: &Self) -> bool {
        self.as_aligned_padded_str() == other.as_aligned_padded_str()
    }
}

impl Eq for StarlarkStr {}

impl PartialOrd for StarlarkStr {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for StarlarkStr {
    fn cmp(&self, other: &Self) -> Ordering {
        java_string_cmp(self.as_str(), other.as_str()) // BLAZE PATCH 0084
    }
}

impl Debug for StarlarkStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Debug::fmt(self.as_str(), f)
    }
}

impl StarlarkStr {
    /// Hash value when hash field is not initialized.
    pub(crate) const UNINIT_HASH: StarlarkHashValue = StarlarkHashValue::new_unchecked(0);

    /// Used in `const_frozen_string!` macro, so it is public.
    #[doc(hidden)]
    #[inline]
    pub const fn payload_len_for_len(len: usize) -> usize {
        len.div_ceil(mem::size_of::<usize>())
    }

    /// Unsafe because if you do `unpack` on this it will blow up
    #[inline]
    pub(crate) const unsafe fn new(len: usize, hash: StarlarkHashValue) -> Self {
        assert!(len as u32 as usize == len, "len overflow");
        StarlarkStr {
            str: StarlarkStrN {
                hash: atomic::AtomicU32::new(hash.get()),
                len: len as u32,
                body: [],
            },
        }
    }

    /// Get a Rust string reference from this Starlark string.
    pub fn as_str(&self) -> &str {
        unsafe {
            let slice = slice::from_raw_parts(self.str.body.as_ptr() as *const u8, self.len());
            str::from_utf8_unchecked(slice)
        }
    }

    #[inline]
    pub(crate) fn as_aligned_padded_str(&self) -> AlignedPaddedStr<'_> {
        unsafe { AlignedPaddedStr::new(self.len(), self.str.body.as_ptr()) }
    }

    /// Get cached hash value or compute if it is not cached yet.
    pub fn get_hash(&self) -> StarlarkHashValue {
        // Note relaxed load and store are practically non-locking memory operations.
        let hash = self.str.hash.load(atomic::Ordering::Relaxed);
        if hash != 0 {
            StarlarkHashValue::new_unchecked(hash)
        } else {
            let mut s = StarlarkHasher::new();
            hash_string_value(self.as_str(), &mut s);
            let hash = s.finish_small();
            // If hash is zero, we are unlucky, but it is highly improbable.
            self.str.hash.store(hash.get(), atomic::Ordering::Relaxed);
            hash
        }
    }

    /// Rust string reference along with its hash value.
    pub fn as_str_hashed(&self) -> Hashed<&str> {
        Hashed::new_unchecked(self.get_hash(), self.as_str())
    }

    /// String length, in bytes.
    pub fn len(&self) -> usize {
        self.str.len as usize
    }

    /// Is this string empty?
    pub fn is_empty(&self) -> bool {
        self.str.len == 0
    }

    pub(crate) fn offset_of_content() -> usize {
        memoffset::offset_of!(StarlarkStrN<0>, body)
    }

    /// Format a Rust string like `repr(s)`.
    pub fn repr(s: &str) -> String {
        let mut buffer = String::new();
        string_repr(s, &mut buffer);
        buffer
    }
}

/// How to hash a string in a way that is compatible with Value
#[inline]
pub(crate) fn hash_string_value<H: Hasher>(x: &str, state: &mut H) {
    x.hash(state)
}

impl Display for StarlarkStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // We could either accumulate straight into the buffer (can't preallocate, virtual call on each character)
        // or accumulate into a String buffer first. Not sure which is faster, but string buffer lets us
        // share code with collect_repr more easily.
        f.write_str(&StarlarkStr::repr(self.as_str()))
    }
}

starlark::methods_static!(STRING_METHODS = crate::values::types::string::methods::string_methods);

#[starlark_value(type = STRING_TYPE)]
impl<'v> StarlarkValue<'v> for StarlarkStr {
    fn is_special(_: Private) -> bool
    where
        Self: Sized,
    {
        true
    }

    fn get_methods() -> Option<&'static Methods> {
        Some(STRING_METHODS.methods())
    }

    fn collect_repr(&self, buffer: &mut String) {
        // String repr() is quite hot, so optimise it
        string_repr(self, buffer)
    }

    fn collect_str(&self, buffer: &mut String) {
        buffer.push_str(self.as_str())
    }

    fn to_bool(&self) -> bool {
        !self.is_empty()
    }

    fn write_hash(&self, hasher: &mut StarlarkHasher) -> crate::Result<()> {
        // Don't defer to str because we cache the Hash in StarlarkStr
        hasher.write_u32(self.get_hash().get());
        Ok(())
    }

    fn get_hash(&self, _private: Private) -> crate::Result<StarlarkHashValue> {
        Ok(self.get_hash())
    }

    fn equals(&self, other: Value) -> crate::Result<bool> {
        if let Some(other) = other.unpack_starlark_str() {
            Ok(self == other)
        } else {
            Ok(false)
        }
    }

    fn compare(&self, other: Value) -> crate::Result<Ordering> {
        if let Some(other) = other.unpack_str() {
            Ok(java_string_cmp(self.as_str(), other)) // BLAZE PATCH 0084
        } else {
            ValueError::unsupported_with(self, "cmp()", other)
        }
    }

    fn at(&self, index: Value<'v>, heap: Heap<'v>) -> crate::Result<Value<'v>> {
        // This method is disturbingly hot. Use the logic from `convert_index`,
        // but modified to be UTF8 string friendly.
        let i = crate::values::index::java_to_int(index, "string index")?; // BLAZE PATCH 0051
        // BLAZE PATCH 0051: Java EvalUtils.getSequenceIndex's text.
        let out_of_range = |i: i32| {
            crate::values::index::java_sequence_index(i, fast_string::len(self).0 as i32)
                .unwrap_err()
        };
        if i >= 0 {
            match fast_string::at(self, CharIndex(i as usize)) {
                None => Err(out_of_range(i)), // BLAZE PATCH 0051
                Some(c) => Ok(heap.alloc(c)),
            }
        } else {
            let len_chars = fast_string::len(self);
            let ind = CharIndex((-i) as usize); // Index from the end, minimum of 1
            if ind > len_chars {
                Err(out_of_range(i)) // BLAZE PATCH 0051
            } else if len_chars.0 == self.len() {
                // We are a 7bit ASCII string, so take the fast-path
                Ok(heap.alloc(self.as_bytes()[(len_chars - ind).0] as char))
            } else {
                Ok(heap.alloc(fast_string::at(self, len_chars - ind).unwrap()))
            }
        }
    }

    fn length(&self) -> crate::Result<i32> {
        Ok(fast_string::len(self).0 as i32)
    }

    fn is_in(&self, other: Value) -> crate::Result<bool> {
        // BLAZE PATCH 0051: Java's text (EvalUtils.java:384 binaryOp).
        let Some(s) = other.unpack_str() else { // BLAZE PATCH 0051
            return Err(ValueError::Bazel(format!( // BLAZE PATCH 0051
                "'in <string>' requires string as left operand, not '{}'", // BLAZE PATCH 0051
                other.get_type() // BLAZE PATCH 0051
            )) // BLAZE PATCH 0051
            .into()); // BLAZE PATCH 0051
        }; // BLAZE PATCH 0051
        Ok(fast_string::contains(self, s))
    }

    fn slice(
        &self,
        start: Option<Value<'v>>,
        stop: Option<Value<'v>>,
        stride: Option<Value<'v>>,
        heap: Heap<'v>,
    ) -> crate::Result<Value<'v>> {
        let s = self;
        if matches!(stride, Some(stride) if stride.unpack_i32() != Some(1)) {
            // The stride case is super rare and super complex, so let's do something inefficient but safe
            let xs = s.chars().collect::<Vec<_>>();
            let xs = apply_slice(&xs, start, stop, stride)?;
            return Ok(heap.alloc(xs.into_iter().collect::<String>()));
        }

        #[inline(always)]
        fn start_stop_to_none_or(v: Option<Value>, what: &str) -> crate::Result<NoneOr<i32>> { // BLAZE PATCH 0051
            match v {
                None => Ok(NoneOr::None),
                // BLAZE PATCH 0042: an explicit `None` bound is the default (Java
                // Starlark.slice, net/starlark/java/eval/Starlark.java:692, :698).
                Some(v) if v.is_none() => Ok(NoneOr::None), // BLAZE PATCH 0042
                Some(v) => Ok(NoneOr::Other(crate::values::index::java_to_int(v, what)?)), // BLAZE PATCH 0051
            }
        }

        let (start, stop) = ( // BLAZE PATCH 0051
            start_stop_to_none_or(start, "start index")?, // BLAZE PATCH 0051
            start_stop_to_none_or(stop, "stop index")?, // BLAZE PATCH 0051
        ); // BLAZE PATCH 0051

        match fast_string::convert_str_indices(self, start.into_option(), stop.into_option()) {
            Some(StrIndices { haystack, .. }) => Ok(heap.alloc_str(haystack).to_value()),
            None => Ok(heap.alloc_str("").to_value()),
        }
    }

    fn add(&self, other: Value<'v>, heap: Heap<'v>) -> Option<crate::Result<Value<'v>>> {
        if let Some(other_str) = other.unpack_str() {
            if self.is_empty() {
                Some(Ok(other))
            } else {
                Some(Ok(heap.alloc_str_concat(self, other_str).to_value()))
            }
        } else {
            None
        }
    }

    fn mul(&self, other: Value<'v>, heap: Heap<'v>) -> Option<crate::Result<Value<'v>>> {
        // BLAZE PATCH 0051: Java `n.toInt("repeat")` (StarlarkList.java:282, EvalUtils.java:430).
        if crate::values::types::int::int_or_big::StarlarkIntRef::unpack(other).is_some() { // BLAZE PATCH 0051
            if let Err(e) = crate::values::index::java_to_int(other, "repeat") { // BLAZE PATCH 0051
                return Some(Err(e)); // BLAZE PATCH 0051
            } // BLAZE PATCH 0051
        } // BLAZE PATCH 0051
        let l = match i32::unpack_value(other) {
            Ok(Some(l)) => l,
            Ok(None) => return None,
            Err(e) => return Some(Err(e)),
        };
        // BLAZE PATCH 0002: EvalUtils.repeatString limit.
        // BLAZE PATCH 0036: Java's `s.length()` counts chars (EvalUtils.java:433); Blaze's strings
        // are internal (one char per byte), so this is the byte length Bazel sees.
        let chars = fast_string::len(self).0; // BLAZE PATCH 0036
        if l > 0 && (chars as i64) * (l as i64) > i32::MAX as i64 { // BLAZE PATCH 0036
            return Some(Err(crate::Error::new_other(anyhow::anyhow!(
                "excessive repeat ({} * {} characters)",
                chars, // BLAZE PATCH 0036
                l
            ))));
        }
        let mut result = String::with_capacity(self.len() * cmp::max(0, l) as usize);
        for _i in 0..l {
            result.push_str(self)
        }
        Some(Ok(heap.alloc(result)))
    }

    fn rmul(&self, lhs: Value<'v>, heap: Heap<'v>) -> Option<crate::Result<Value<'v>>> {
        self.mul(lhs, heap)
    }

    fn percent(&self, other: Value<'v>, heap: Heap<'v>) -> crate::Result<Value<'v>> {
        Ok(heap.alloc(interpolation::percent(self, other)?))
    }

    fn typechecker_ty(&self) -> Option<Ty> {
        Some(Ty::starlark_value::<Self>())
    }
}

impl Serialize for StarlarkStr {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use crate::assert;
    use crate::values::Heap;
    use crate::values::Value;
    use crate::values::index::apply_slice;

    #[test]
    fn test_string_corruption() {
        assert::fail("'U4V6'[93]", "out of bound");
        assert::fail("''[2]", "out of bound");
    }

    #[test]
    fn test_escape_characters() {
        // Test cases from the Starlark spec
        assert_eq!(
            assert::pass(r#"'\a\b\f\n\r\t\v'"#).unpack_str().unwrap(),
            "\x07\x08\x0C\x0A\x0D\x09\x0B"
        );
        assert_eq!(assert::pass(r#"'\0'"#).unpack_str().unwrap(), "\x00");
        assert_eq!(assert::pass(r#"'\12'"#).unpack_str().unwrap(), "\n");
        assert_eq!(assert::pass(r#"'\101-\132'"#).unpack_str().unwrap(), "A-Z");
        // 9 is not an octal digit, so it terminates early
        assert_eq!(assert::pass(r#"'\119'"#).unpack_str().unwrap(), "\t9");
        assert_eq!(assert::pass(r#"'\117'"#).unpack_str().unwrap(), "O");
        assert_eq!(assert::pass(r#"'\u0041'"#).unpack_str().unwrap(), "A");
        assert_eq!(assert::pass(r#"'\u0414'"#).unpack_str().unwrap(), "Д");
        assert_eq!(assert::pass(r#"'\u754c'"#).unpack_str().unwrap(), "界");
        assert_eq!(assert::pass(r#"'\U0001F600'"#).unpack_str().unwrap(), "😀");
    }

    const EXAMPLES: &[&str] = &[
        "",
        "short",
        "longer string which is all ASCII!#",
        "🤗",
        "mix of prefix ASCII and 🤗 some emjoi",
        "🤗 and the emjoi can go first",
        "😥🍊🍉🫐🥥🥬🥒🥑🍈🍋",
        "© and other characters Ŕ",
        "ça va bien merci",
        "Диана is a name in Russia",
    ];

    #[test]
    fn test_string_hash() {
        Heap::temp(|heap| {
            for x in EXAMPLES {
                assert_eq!(
                    heap.alloc_str(x).get_hashed().hash(),
                    heap.alloc(*x).get_hashed().unwrap().hash()
                );
            }
        });
    }

    // If hash was zero, we'd need to mask the value in the hash cache.

    #[test]
    fn test_zero_length_string_hash_is_not_zero() {
        Heap::temp(|heap| {
            assert_ne!(0, heap.alloc("").get_hash().unwrap().get());
        });
    }

    #[test]
    fn test_string_len() {
        assert::all_true(
            r#"
len("😿") == 1
"#,
        );
    }

    #[test]
    fn test_arithmetic_on_string() {
        assert::all_true(
            r#"
"abc" + "def" == "abcdef"
"abc" * 3 == "abcabcabc"
"#,
        );
    }

    #[test]
    fn test_slice_string() {
        Heap::temp(|heap| {
            for example in EXAMPLES {
                let s = heap.alloc_str(example).to_value();
                for i in -5..=6 {
                    for j in -5..=6 {
                        let start = if i == 6 {
                            None
                        } else {
                            Some(Value::testing_new_int(i))
                        };
                        let stop = if j == 6 {
                            None
                        } else {
                            Some(Value::testing_new_int(j))
                        };
                        // Compare list slicing (comparatively simple) to string slicing (complex unicode)
                        let res1 =
                            apply_slice(&example.chars().collect::<Vec<_>>(), start, stop, None)
                                .unwrap()
                                .iter()
                                .collect::<String>();
                        let res2 = s
                            .slice(start, stop, None, heap)
                            .unwrap()
                            .unpack_str()
                            .unwrap();
                        assert_eq!(
                            &res1,
                            res2,
                            "{:?}[{}:{}]",
                            example,
                            start.map_or("".to_owned(), |x| x.to_string()),
                            stop.map_or("".to_owned(), |x| x.to_string())
                        );
                    }
                }
            }

            assert::all_true(
                r#"
"abc"[1:] == "bc" # Remove the first element
"abc"[:-1] == "ab" # Remove the last element
"abc"[1:-1] == "b" # Remove the first and the last element
"banana"[1::2] == "aaa" # Select one element out of 2, skipping the first
"banana"[4::-2] == "nnb" # Select one element out of 2 in reverse order, starting at index 4
"242"[ -0:-2:-1] == "" # From https://github.com/facebook/starlark-rust/issues/35
"#,
            );
        });
    }

    #[test]
    fn test_string_is_in() {
        assert::all_true(
            r#"
("a" in "abc") == True
("b" in "abc") == True
("bc" in "abc") == True
("bd" in "abc") == False
("z" in "abc") == False
"#,
        );
    }

    #[test]
    fn test_successive_add() {
        // we hope these get optimised away with adjacent plus optimisation
        assert::eq("x = 'c'\n'a' + 'b' + x + 'd' + 'e'", "'abcde'");
    }

    #[test]
    fn test_string_index() -> crate::Result<()> {
        fn test_str(str: &str) -> crate::Result<()> {
            Heap::temp(|heap| {
                let chars = str.chars().collect::<Vec<char>>();
                let val = heap.alloc(str);
                let len = chars.len() as i32;
                assert_eq!(val.length()?, len);
                for (i, char) in chars.iter().enumerate() {
                    let char_str = char.to_string();
                    assert_eq!(
                        val.at(heap.alloc(i), heap)?.unpack_str(),
                        Some(char_str.as_str())
                    );
                    assert_eq!(
                        val.at(heap.alloc(-len + (i as i32)), heap)?.unpack_str(),
                        Some(char_str.as_str())
                    );
                }
                assert!(val.at(heap.alloc(len), heap).is_err());
                assert!(val.at(heap.alloc(-(len + 1)), heap).is_err());
                Ok(())
            })
        }

        for x in EXAMPLES {
            // We use all trailing substrings of the test, for better coverage (especially around smart prefix algorithms)
            let mut it = x.chars();
            loop {
                test_str(it.as_str())?;
                if it.next().is_none() {
                    break;
                }
            }
        }
        Ok(())
    }
}

/// BLAZE PATCH 0084: Java's `String.compareTo` (net/starlark/java/eval/EvalUtils.java
/// `compare`): the order of UTF-16 code units. It is UTF-8's byte order (code point order) except
/// between a supplementary character (two surrogates, D800-DBFF first) and one of U+E000..U+FFFF:
/// at the first differing byte, a lead byte of 0xEE or more means one of them.
pub(crate) fn java_string_cmp(a: &str, b: &str) -> std::cmp::Ordering { // BLAZE PATCH 0084
    let (x, y) = (a.as_bytes(), b.as_bytes()); // BLAZE PATCH 0084
    match x.iter().zip(y).position(|(p, q)| p != q) { // BLAZE PATCH 0084
        None => x.len().cmp(&y.len()), // BLAZE PATCH 0084
        Some(i) if x[i] < 0xEE && y[i] < 0xEE => x[i].cmp(&y[i]), // BLAZE PATCH 0084
        Some(_) => a.encode_utf16().cmp(b.encode_utf16()), // BLAZE PATCH 0084
    } // BLAZE PATCH 0084
} // BLAZE PATCH 0084

/// BLAZE PATCH 0108 (in place of patch 0088's loud check): with
/// `--internal_starlark_utf_8_byte_strings=false` Java's strings are UTF-16: lengths, indices,
/// slices and positions count UTF-16 code units, and a character outside the BMP is two of them.
/// Blaze keeps one string form (code points), the same for every BMP text; an operation on a
/// string that holds a character outside the BMP computes in code units in that mode. With the
/// flag true (the default) the cost is one test of the evaluator's flag.
#[inline(always)] // BLAZE PATCH 0108
pub(crate) fn java_utf16_mode(eval: &crate::eval::Evaluator, s: &str) -> bool { // BLAZE PATCH 0108
    !eval.utf8_byte_strings && java_has_supplementary(s) // BLAZE PATCH 0108
} // BLAZE PATCH 0108

/// BLAZE PATCH 0108: whether `s` holds a character outside the BMP, the only one encoded in four
/// UTF-8 bytes (lead byte 0xF0 or above).
pub(crate) fn java_has_supplementary(s: &str) -> bool { // BLAZE PATCH 0108
    s.as_bytes().iter().any(|b| *b >= 0xF0) // BLAZE PATCH 0108
} // BLAZE PATCH 0108

/// BLAZE PATCH 0108: the UTF-16 code units of `s` (Java's `String`).
pub(crate) fn java_utf16_units(s: &str) -> Vec<u16> { // BLAZE PATCH 0108
    s.encode_utf16().collect() // BLAZE PATCH 0108
} // BLAZE PATCH 0108

/// BLAZE PATCH 0108: the string of the code units `units`, the result of the Java method `java`.
pub(crate) fn java_utf16_string(units: &[u16], java: &str) -> String { // BLAZE PATCH 0108
    match String::from_utf16(units) { // BLAZE PATCH 0108
        Ok(s) => s, // BLAZE PATCH 0108
        Err(_) => java_utf16_unpaired(java), // BLAZE PATCH 0108
    } // BLAZE PATCH 0108
} // BLAZE PATCH 0108

// BLAZE PATCH 0108: PORT: not ported yet: a result that holds an unpaired surrogate. Java's
// strings can hold one (`t[1]` of `"a" + U+1F639 + "b"` is its high surrogate alone); Blaze's
// `str` cannot. Porting it needs a string form that keeps UTF-16 code units (WTF-8 or UTF-16 in
// `StarlarkStr`), which would also cover everything done with such a value afterwards: its
// `json.encode` (U+FFFD, Json.java:306), its printing (`?`), `+`, `==`, `hash`, `find`, `join`
// and `repr`. In Bazel a character outside the BMP gets into a string only through `json.decode`
// of `\u` escapes with the flag false: files are read one char per byte in both modes, and the
// flag is read only at StringModule.java:332 and Json.java:353, :563, :571.
#[cold] // BLAZE PATCH 0108
#[inline(never)] // BLAZE PATCH 0108
fn java_utf16_unpaired(java: &str) -> ! { // BLAZE PATCH 0108
    // BLAZE PATCH 0108: the text of blaze_util's `unported!`.
    panic!( // BLAZE PATCH 0108
        "blaze: not ported yet: {java}: a result that holds an unpaired surrogate (UTF-16) with \
         --internal_starlark_utf_8_byte_strings=false" // BLAZE PATCH 0108
    ) // BLAZE PATCH 0108
} // BLAZE PATCH 0108

/// BLAZE PATCH 0108: Java `StringModule.substringIndices` (StringModule.java:111) for a string of
/// `n` code units: each bound through `EvalUtils.toIndex` (EvalUtils.java:63), then an end before
/// the start is the start.
pub(crate) fn java_substring_indices(n: usize, start: Option<i32>, end: Option<i32>) -> (usize, usize) { // BLAZE PATCH 0108
    let n = n as i64; // BLAZE PATCH 0108
    let to_index = |i: i32| { // BLAZE PATCH 0108
        let i = if i < 0 { i as i64 + n } else { i as i64 }; // BLAZE PATCH 0108
        i.clamp(0, n) as usize // BLAZE PATCH 0108
    }; // BLAZE PATCH 0108
    let lo = start.map_or(0, to_index); // BLAZE PATCH 0108
    let hi = end.map_or(n as usize, to_index).max(lo); // BLAZE PATCH 0108
    (lo, hi) // BLAZE PATCH 0108
} // BLAZE PATCH 0108

/// BLAZE PATCH 0108: the first (`forward`) or the last position of `sub` in `units`, as Java's
/// `String.indexOf(sub, from, to)` and `substring(from, to).lastIndexOf(sub)` relative to `from`
/// (StringModule.java:568 stringFind); an empty `sub` is at the start or at the end.
pub(crate) fn java_utf16_find(units: &[u16], sub: &[u16], forward: bool) -> Option<usize> { // BLAZE PATCH 0108
    if sub.is_empty() { // BLAZE PATCH 0108
        return Some(if forward { 0 } else { units.len() }); // BLAZE PATCH 0108
    } // BLAZE PATCH 0108
    if sub.len() > units.len() { // BLAZE PATCH 0108
        return None; // BLAZE PATCH 0108
    } // BLAZE PATCH 0108
    let mut windows = units.windows(sub.len()); // BLAZE PATCH 0108
    if forward { // BLAZE PATCH 0108
        windows.position(|w| w == sub) // BLAZE PATCH 0108
    } else { // BLAZE PATCH 0108
        windows.rposition(|w| w == sub) // BLAZE PATCH 0108
    } // BLAZE PATCH 0108
} // BLAZE PATCH 0108

/// BLAZE PATCH 0108: Java `StringModule.stringFind` (StringModule.java:568) in code units, for
/// `find`, `rfind`, `index` and `rindex`.
pub(crate) fn java_utf16_string_find( // BLAZE PATCH 0108
    forward: bool, // BLAZE PATCH 0108
    s: &str, // BLAZE PATCH 0108
    sub: &str, // BLAZE PATCH 0108
    start: Option<i32>, // BLAZE PATCH 0108
    end: Option<i32>, // BLAZE PATCH 0108
) -> i32 { // BLAZE PATCH 0108
    let units = java_utf16_units(s); // BLAZE PATCH 0108
    let (lo, hi) = java_substring_indices(units.len(), start, end); // BLAZE PATCH 0108
    java_utf16_find(&units[lo..hi], &java_utf16_units(sub), forward).map_or(-1, |i| (lo + i) as i32) // BLAZE PATCH 0108
} // BLAZE PATCH 0108

/// BLAZE PATCH 0108: Java `StringModule.count` (StringModule.java:906) in code units: an empty
/// `sub` counts `end - start + 1`, else the matches that do not overlap.
pub(crate) fn java_utf16_count(s: &str, sub: &str, start: Option<i32>, end: Option<i32>) -> i32 { // BLAZE PATCH 0108
    let units = java_utf16_units(s); // BLAZE PATCH 0108
    let (lo, hi) = java_substring_indices(units.len(), start, end); // BLAZE PATCH 0108
    if sub.is_empty() { // BLAZE PATCH 0108
        return (hi - lo + 1) as i32; // BLAZE PATCH 0108
    } // BLAZE PATCH 0108
    let sub = java_utf16_units(sub); // BLAZE PATCH 0108
    let (mut count, mut i) = (0, lo); // BLAZE PATCH 0108
    while let Some(p) = java_utf16_find(&units[i..hi], &sub, true) { // BLAZE PATCH 0108
        count += 1; // BLAZE PATCH 0108
        i += p + sub.len(); // BLAZE PATCH 0108
    } // BLAZE PATCH 0108
    count // BLAZE PATCH 0108
} // BLAZE PATCH 0108

/// BLAZE PATCH 0108: Java `substringStartsWith` (StringModule.java:1071, `prefix`) and
/// `substringEndsWith` (:988) in code units: whether `s[start:end]` starts (ends) with an argument.
pub(crate) fn java_utf16_affix( // BLAZE PATCH 0108
    s: &str, // BLAZE PATCH 0108
    start: Option<i32>, // BLAZE PATCH 0108
    end: Option<i32>, // BLAZE PATCH 0108
    prefix: bool, // BLAZE PATCH 0108
) -> impl Fn(&str) -> bool { // BLAZE PATCH 0108
    let units = java_utf16_units(s); // BLAZE PATCH 0108
    let (lo, hi) = java_substring_indices(units.len(), start, end); // BLAZE PATCH 0108
    move |x: &str| { // BLAZE PATCH 0108
        let x = java_utf16_units(x); // BLAZE PATCH 0108
        let hay = &units[lo..hi]; // BLAZE PATCH 0108
        if prefix { hay.starts_with(&x) } else { hay.ends_with(&x) } // BLAZE PATCH 0108
    } // BLAZE PATCH 0108
} // BLAZE PATCH 0108

/// BLAZE PATCH 0108: Java `String.length()` for `len` (MethodLibrary.java:418): code units.
pub(crate) fn java_utf16_len(s: &str) -> i32 { // BLAZE PATCH 0108
    s.encode_utf16().count() as i32 // BLAZE PATCH 0108
} // BLAZE PATCH 0108

/// BLAZE PATCH 0108: Java `EvalUtils.index` of a string (EvalUtils.java:494-497) in code units:
/// the index through `getSequenceIndex` (EvalUtils.java:45), the unit at it.
pub(crate) fn java_utf16_index<'v>(s: &str, index: Value<'v>, heap: Heap<'v>) -> crate::Result<Value<'v>> { // BLAZE PATCH 0108
    let units = java_utf16_units(s); // BLAZE PATCH 0108
    let i = crate::values::index::java_to_int(index, "string index")?; // BLAZE PATCH 0108
    let i = crate::values::index::java_sequence_index(i, units.len() as i32)? as usize; // BLAZE PATCH 0108
    Ok(heap.alloc_str(&java_utf16_string(&units[i..=i], "EvalUtils.index")).to_value()) // BLAZE PATCH 0108
} // BLAZE PATCH 0108

/// BLAZE PATCH 0108: Java `StringModule.slice` (StringModule.java:69, by `Starlark.slice`) in code
/// units.
pub(crate) fn java_utf16_slice<'v>( // BLAZE PATCH 0108
    s: &str, // BLAZE PATCH 0108
    start: Option<Value<'v>>, // BLAZE PATCH 0108
    stop: Option<Value<'v>>, // BLAZE PATCH 0108
    stride: Option<Value<'v>>, // BLAZE PATCH 0108
    heap: Heap<'v>, // BLAZE PATCH 0108
) -> crate::Result<Value<'v>> { // BLAZE PATCH 0108
    let units = apply_slice(&java_utf16_units(s), start, stop, stride)?; // BLAZE PATCH 0108
    Ok(heap.alloc_str(&java_utf16_string(&units, "StringModule.slice")).to_value()) // BLAZE PATCH 0108
} // BLAZE PATCH 0108

/// BLAZE PATCH 0108: Java `StringModule.elems` (StringModule.java:932): one string per code unit.
pub(crate) fn java_utf16_elems(s: &str) -> Vec<String> { // BLAZE PATCH 0108
    java_utf16_units(s) // BLAZE PATCH 0108
        .iter() // BLAZE PATCH 0108
        .map(|u| java_utf16_string(std::slice::from_ref(u), "StringModule.elems")) // BLAZE PATCH 0108
        .collect() // BLAZE PATCH 0108
} // BLAZE PATCH 0108

/// BLAZE PATCH 0108: Java `stringLStrip` (`left`) and `stringRStrip` (`right`)
/// (StringModule.java:213, :222) with `CharMatcher.anyOf(chars)` (:331), which tests code units.
pub(crate) fn java_utf16_strip(s: &str, chars: &str, left: bool, right: bool, java: &str) -> String { // BLAZE PATCH 0108
    let units = java_utf16_units(s); // BLAZE PATCH 0108
    let set = java_utf16_units(chars); // BLAZE PATCH 0108
    let (mut lo, mut hi) = (0, units.len()); // BLAZE PATCH 0108
    while right && hi > 0 && set.contains(&units[hi - 1]) { // BLAZE PATCH 0108
        hi -= 1; // BLAZE PATCH 0108
    } // BLAZE PATCH 0108
    while left && lo < hi && set.contains(&units[lo]) { // BLAZE PATCH 0108
        lo += 1; // BLAZE PATCH 0108
    } // BLAZE PATCH 0108
    java_utf16_string(&units[lo..hi], java) // BLAZE PATCH 0108
} // BLAZE PATCH 0108
