//! `AnsiTerminal.writeString` of characters above U+00FF. The server writes `text.getBytes()` in
//! its default charset, ISO-8859-1 (blaze.cc:431 passes `-Dfile.encoding=ISO-8859-1`). That is the
//! path a Starlark `print` takes to the terminal: a debug event that UiEventHandler.java:478 writes
//! with `terminal.writeString`.
//!
//! Expected bytes: a run on the oracle's embedded JDK 25.0.2 with `-Dfile.encoding=ISO-8859-1`
//! (the X5 probe record, `~/.cache/blaze/work/debugger-fix/x5/latin1-probe.txt` sha256
//! 78619f6c4e15e8782644e4d6449edd21d55064bc757e0611bb273265328f032c, `getBytes()` of each
//! string). Its rows for a lone high and a lone low
//! surrogate are not here: a Rust string cannot hold one.

use std::sync::Arc;

use blaze_events::{AnsiTerminal, ByteArrayOutputStream};

fn written(text: &str) -> Vec<u8> {
    let stream = Arc::new(ByteArrayOutputStream::new());
    AnsiTerminal::new(stream.clone())
        .write_string(text)
        .unwrap();
    stream.to_byte_array()
}

/// Record row `pair`: a character outside the BMP (U+1F639) becomes one `?`.
#[test]
fn blaze_only_a_character_outside_the_bmp_is_written_as_one_question_mark() {
    assert_eq!(written("a\u{1F639}b"), [0x61, 0x3f, 0x62]);
}

/// Record row `e-acute`: U+00E9 is its own byte.
#[test]
fn blaze_only_a_latin_1_character_is_written_as_its_byte() {
    assert_eq!(written("a\u{e9}b"), [0x61, 0xe9, 0x62]);
}

/// Record row `euro`: a BMP character above U+00FF (U+20AC) becomes `?`.
#[test]
fn blaze_only_a_bmp_character_above_latin_1_is_written_as_a_question_mark() {
    assert_eq!(written("a\u{20ac}b"), [0x61, 0x3f, 0x62]);
}

/// Record row `two-pairs`: U+10400 U+10428 become two `?`, one per character.
#[test]
fn blaze_only_two_characters_outside_the_bmp_are_written_as_two_question_marks() {
    assert_eq!(written("\u{10400}\u{10428}"), [0x3f, 0x3f]);
}
