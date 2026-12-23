//! Port of `src/test/java/com/google/devtools/build/lib/unsafe/StringUnsafeTest.java`.
//!
//! `StringUnsafe` is ported in `blaze_util::string_encoding`: `getCoder(s) == LATIN1` is
//! [`is_internal`], `newInstance(bytes, LATIN1)` is [`latin1_decode`], and `getByteArray` of a
//! string with the Latin-1 coder is [`latin1_encode`]. `isAscii` is std's `str::is_ascii`.

use blaze_util::string_encoding::{is_internal, latin1_decode, latin1_encode};

// Java: src/test/java/com/google/devtools/build/lib/unsafe/StringUnsafeTest.java:30 StringUnsafeTest.testGetCoder
#[test]
fn test_get_coder() {
    assert!(is_internal(""));
    assert!(is_internal("hello"));
    // The UTF16 coder.
    assert!(!is_internal("lambda \u{3bb}"));
}

// Java: src/test/java/com/google/devtools/build/lib/unsafe/StringUnsafeTest.java:37 StringUnsafeTest.testGetBytes
//
// Only the Latin-1 half (Java lines 38-39) is ported. The UTF-16 half (lines 41-47: the bytes
// of "lambda λ" in the native byte order, UTF_16BE or UTF_16LE) reads the array behind a string
// with the UTF-16 coder, which a Rust `str` does not have (ruled `jvm`, root, 2026-12-22).
#[test]
fn test_get_bytes() {
    // `StandardCharsets.ISO_8859_1.encode("hello")`: one byte per char.
    assert_eq!(&*latin1_encode("hello"), b"hello");
}

// Java: src/test/java/com/google/devtools/build/lib/unsafe/StringUnsafeTest.java:51 StringUnsafeTest.testNewInstance
#[test]
fn test_new_instance() {
    let s = "hello";
    // `getCoder(s)` is LATIN1.
    assert!(is_internal(s));
    assert_eq!(latin1_decode(&latin1_encode(s)), "hello");
}

// Java: src/test/java/com/google/devtools/build/lib/unsafe/StringUnsafeTest.java:58 StringUnsafeTest.testIsAscii
#[test]
fn test_is_ascii() {
    assert!("".is_ascii());
    assert!("hello".is_ascii());
    assert!(!"h\u{e4}llo".is_ascii());
    assert!(!"h\u{e5}llo".is_ascii());
    assert!(!"h\u{1f44b}llo".is_ascii());
}
