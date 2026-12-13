//! The engine against `java.util.regex` of the oracle's JDK 25.0.2 on the cases of
//! `tests/data/java_regex_compare.tsv` (scripts/java-regex-compare/run): the
//! `PatternSyntaxException` message, or the spans of every group after `find()` and after
//! `matches()`.

use super::Pattern;

/// A TSV field: `\\` is a backslash, `\uxxxx` a UTF-16 unit.
pub(crate) fn unescape(field: &str) -> Vec<u16> {
    let b = field.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && b.get(i + 1) == Some(&b'\\') {
            out.push(u16::from(b'\\'));
            i += 2;
        } else if b[i] == b'\\' && b.get(i + 1) == Some(&b'u') {
            let hex = &field[i + 2..i + 6];
            out.push(u16::from_str_radix(hex, 16).expect("four hex digits"));
            i += 6;
        } else {
            out.push(u16::from(b[i]));
            i += 1;
        }
    }
    out
}

/// One case of the file.
pub(crate) struct Case {
    pub(crate) line: usize,
    pub(crate) pattern: Vec<u16>,
    pub(crate) flags: i32,
    pub(crate) input: Vec<u16>,
    /// `Err(message)` or `Ok((find spans, matches spans))`, the spans of groups 0..n.
    pub(crate) expected: Result<(Option<Vec<(i32, i32)>>, Option<Vec<(i32, i32)>>), String>,
}

fn spans(field: &str, none: &str) -> Option<Vec<(i32, i32)>> {
    if field == none {
        return None;
    }
    Some(
        field
            .split(';')
            .map(|span| {
                let (s, e) = span.split_once(',').expect("start,end");
                (s.parse().expect("start"), e.parse().expect("end"))
            })
            .collect(),
    )
}

/// The cases of `tests/data/java_regex_compare.tsv`.
pub(crate) fn cases() -> Vec<Case> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/java_regex_compare.tsv"
    );
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    text.lines()
        .enumerate()
        .map(|(i, line)| {
            let f: Vec<&str> = line.split('\t').collect();
            let expected = match f[3] {
                "error" => Err(String::from_utf16_lossy(&unescape(f[4]))),
                "ok" => Ok((spans(f[4], "none"), spans(f[5], "false"))),
                other => panic!("line {}: {other}", i + 1),
            };
            Case {
                line: i + 1,
                pattern: unescape(f[0]),
                flags: f[1].parse().expect("flags"),
                input: unescape(f[2]),
                expected,
            }
        })
        .collect()
}

/// The spans of groups 0..groupCount() after a successful match.
fn group_spans(m: &super::matcher::Matcher<'_>) -> Vec<(i32, i32)> {
    (0..=m.group_count()).map(|g| m.group_span(g)).collect()
}

#[test]
fn engine_follows_the_jdk_on_the_compare_cases() {
    let cases = cases();
    assert!(cases.len() >= 200, "{}", cases.len());
    let mut failures = Vec::new();
    for case in &cases {
        let actual = match Pattern::compile_utf16(&case.pattern, case.flags) {
            Err(e) => Err(e.get_message()),
            Ok(p) => {
                let mut m = p.matcher(case.input.clone());
                let find = m.find().then(|| group_spans(&m));
                let mut mm = p.matcher(case.input.clone());
                let matches = mm.matches().then(|| group_spans(&mm));
                Ok((find, matches))
            }
        };
        if actual != case.expected {
            failures.push(format!(
                "line {}: {:?} flags {} on {:?}:\n  jdk:   {:?}\n  blaze: {:?}",
                case.line,
                String::from_utf16_lossy(&case.pattern),
                case.flags,
                String::from_utf16_lossy(&case.input),
                case.expected,
                actual
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} cases differ:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}
