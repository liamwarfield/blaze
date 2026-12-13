//! `blaze_util::java_regex::Pattern` against `java.util.regex` of the oracle's JDK 25.0.2 on the
//! cases of `tests/data/java_regex_compare.tsv` (scripts/java-regex-compare/run): the
//! `PatternSyntaxException` message, the spans of every group after `find()`, and `matches()`.
//! A case is equal, loud (Blaze panics with "not ported yet") or different; no case may differ.

use std::panic::{AssertUnwindSafe, catch_unwind};

use blaze_util::java_regex::Pattern;

/// A TSV field: `\\` is a backslash, `\uxxxx` a UTF-16 unit.
fn unescape(field: &str) -> Vec<u16> {
    let b = field.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && b.get(i + 1) == Some(&b'\\') {
            out.push(u16::from(b'\\'));
            i += 2;
        } else if b[i] == b'\\' && b.get(i + 1) == Some(&b'u') {
            out.push(u16::from_str_radix(&field[i + 2..i + 6], 16).expect("four hex digits"));
            i += 6;
        } else {
            out.push(u16::from(b[i]));
            i += 1;
        }
    }
    out
}

fn spans(field: &str, none: &str) -> Option<Vec<(i32, i32)>> {
    (field != none).then(|| {
        field
            .split(';')
            .map(|span| {
                let (s, e) = span.split_once(',').expect("start,end");
                (s.parse().expect("start"), e.parse().expect("end"))
            })
            .collect()
    })
}

/// The UTF-16 index of byte offset `byte` of `s`.
fn utf16_index(s: &str, byte: usize) -> i32 {
    s[..byte].encode_utf16().count() as i32
}

type Outcome = Result<(Option<Vec<(i32, i32)>>, bool), String>;

fn run(pattern: &str, flags: i32, input: &str) -> Outcome {
    let p = match Pattern::compile_with_syntax_exception(pattern, flags) {
        Ok(p) => p,
        Err(e) => return Err(e.get_message()),
    };
    let find = p.find_groups(input).map(|groups| {
        groups
            .iter()
            .map(|g| match g {
                Some((s, e)) => (utf16_index(input, *s), utf16_index(input, *e)),
                None => (-1, -1),
            })
            .collect()
    });
    Ok((find, p.matches(input)))
}

#[test]
fn pattern_follows_the_jdk_on_the_compare_cases() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/java_regex_compare.tsv"
    );
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let (mut equal, mut loud, mut skipped) = (0, 0, 0);
    let mut different = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let f: Vec<&str> = line.split('\t').collect();
        let (Ok(pattern), Ok(input)) = (
            String::from_utf16(&unescape(f[0])),
            String::from_utf16(&unescape(f[2])),
        ) else {
            // A lone surrogate: the public API takes Rust strings.
            skipped += 1;
            continue;
        };
        let flags: i32 = f[1].parse().expect("flags");
        let expected: Outcome = match f[3] {
            "error" => Err(String::from_utf16_lossy(&unescape(f[4]))),
            _ => Ok((spans(f[4], "none"), f[5] != "false")),
        };
        match catch_unwind(AssertUnwindSafe(|| run(&pattern, flags, &input))) {
            Ok(actual) if actual == expected => equal += 1,
            Ok(actual) => different.push(format!(
                "line {}: {pattern:?} flags {flags} on {input:?}:\n  jdk:   {expected:?}\n  blaze: {actual:?}",
                i + 1
            )),
            Err(p) => {
                let text = p
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                if text.contains("not ported yet") {
                    loud += 1;
                } else {
                    different.push(format!("line {}: {pattern:?} panicked: {text}", i + 1));
                }
            }
        }
    }
    eprintln!(
        "java_regex_compare: {equal} equal, {loud} loud, {} different, {skipped} skipped",
        different.len()
    );
    assert!(
        different.is_empty(),
        "{} cases differ:\n{}",
        different.len(),
        different.join("\n")
    );
}
