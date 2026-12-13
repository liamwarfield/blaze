//! Port of the `@Test` methods of `test/jdk/java/util/regex/RegExTest.java` (JDK 25.0.2) for the
//! engine, after `processFile`'s three (in `tests.rs`). Strings are UTF-16 as in Java: `w("..")`
//! is a Rust string's UTF-16 units, and a Java string with a lone surrogate is built from units.
// Java (JDK): test/jdk/java/util/regex/RegExTest.java RegExTest

#![allow(clippy::bool_assert_comparison)]
// The helpers are shared by tests ported in later batches.
#![allow(dead_code)]

use super::Pattern;
use super::matcher::{Matcher, MatcherError};
use super::{CASE_INSENSITIVE, MULTILINE, UNICODE_CASE};

/// A Rust string as UTF-16 units.
pub(super) fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// UTF-16 units as a Rust string (lossy for a lone surrogate).
pub(super) fn s(u: &[u16]) -> String {
    String::from_utf16_lossy(u)
}

/// `Pattern.compile(regex)`, which must succeed.
pub(super) fn p(regex: &str) -> Pattern {
    pf(regex, 0)
}

/// `Pattern.compile(regex, flags)`, which must succeed.
pub(super) fn pf(regex: &str, flags: i32) -> Pattern {
    Pattern::compile(regex, flags).unwrap_or_else(|e| panic!("{regex:?}: {}", e.get_message()))
}

/// `Pattern.compile(regex, flags)` of UTF-16 units, which must succeed.
pub(super) fn pu(regex: &[u16], flags: i32) -> Pattern {
    Pattern::compile_utf16(regex, flags)
        .unwrap_or_else(|e| panic!("{:?}: {}", s(regex), e.get_message()))
}

/// `m.group()` as a Rust string.
pub(super) fn group(m: &Matcher<'_>) -> String {
    s(&m.group(0).unwrap().unwrap())
}

/// `m.group(name)` as a Rust string (`None` if it did not match).
pub(super) fn group_named(m: &Matcher<'_>, name: &str) -> Option<String> {
    m.group_by_name(name).unwrap().map(|g| s(&g))
}

// Java (JDK): RegExTest.check(Matcher, String)
pub(super) fn check_m(m: &mut Matcher<'_>, expected: &str) {
    m.find();
    assert_eq!(group(m), expected);
}

// Java (JDK): RegExTest.check(Matcher, String, boolean)
pub(super) fn check_mb(m: &mut Matcher<'_>, result: &str, expected: bool) {
    m.find();
    assert_eq!(group(m) == result, expected);
}

// Java (JDK): RegExTest.check(Pattern, String, boolean)
pub(super) fn check_p(p: &Pattern, s: &str, expected: bool) {
    assert_eq!(
        p.matcher_str(s).find(),
        expected,
        "{} on {s:?}",
        p.pattern()
    );
}

// Java (JDK): RegExTest.check(String, String, boolean)
pub(super) fn check(regex: &str, s: &str, expected: bool) {
    let p = p(regex);
    assert_eq!(p.matcher_str(s).find(), expected, "{regex:?} on {s:?}");
}

// Java (JDK): RegExTest.check(String, int, boolean): `\p` or `\P` with the property.
pub(super) fn check_cp(prop: &str, code_point: u32, expected: bool) {
    let property_pattern = if expected {
        format!("\\p{prop}")
    } else {
        format!("\\P{prop}")
    };
    let pattern = p(&property_pattern);
    let c = char::from_u32(code_point).expect("a scalar value");
    assert!(
        pattern.matcher_str(&c.to_string()).find(),
        "{property_pattern} on U+{code_point:04X}"
    );
}

// Java (JDK): RegExTest.check(String, int, String, String, boolean)
pub(super) fn check_f(regex: &str, flag: i32, input: &str, s: &str, expected: bool) {
    let pattern = pf(regex, flag);
    let mut matcher = pattern.matcher_str(input);
    if expected {
        check_mb(&mut matcher, s, expected);
    } else {
        check_p(&pattern, input, expected);
    }
}

// Java (JDK): RegExTest.check(Pattern, String, String, String)
pub(super) fn check_named(p: &Pattern, s: &str, g: &str, expected: &str) {
    let su = w(s);
    let eu = w(expected);
    let mut m = p.matcher(su.clone());
    m.find();
    assert!(
        !(group_named(&m, g).as_deref() != Some(expected)
            || su[m.start_by_name(g).unwrap() as usize] != eu[0]
            || su[m.end_by_name(g).unwrap() as usize - 1] != eu[eu.len() - 1]),
        "{} on {s:?}: group {g}",
        p.pattern()
    );
}

// Java (JDK): RegExTest.checkReplaceFirst
pub(super) fn check_replace_first(regex: &str, s: &str, r: &str, expected: &str) {
    let p = p(regex);
    assert_eq!(
        self::s(&p.matcher_str(s).replace_first(&w(r)).unwrap()),
        expected
    );
}

// Java (JDK): RegExTest.checkReplaceAll
pub(super) fn check_replace_all(regex: &str, s: &str, r: &str, expected: &str) {
    let p = p(regex);
    assert_eq!(
        self::s(&p.matcher_str(s).replace_all(&w(r)).unwrap()),
        expected
    );
}

// Java (JDK): RegExTest.checkExpectedFail(String)
pub(super) fn check_expected_fail(regex: &str) {
    assert!(
        Pattern::compile(regex, 0).is_err(),
        "{regex:?} should not compile"
    );
}

/// `toSupplementaries(s)`: each ASCII letter `c` as the pair `\ud800`, `\udc00 + c`.
// Java (JDK): RegExTest.toSupplementaries
pub(super) fn to_supplementaries(s: &str) -> Vec<u16> {
    let s = w(s);
    let length = s.len();
    let mut sb = Vec::with_capacity(length * 2);
    let mut i = 0;
    while i < length {
        let c = s[i];
        i += 1;
        if c == '\\' as u16 {
            sb.push(c);
            if i < length {
                let c = s[i];
                i += 1;
                sb.push(c);
                if c == 'u' as u16 {
                    // assume no syntax error
                    sb.extend_from_slice(&s[i..i + 4]);
                    i += 4;
                }
            }
        } else if (u16::from(b'A')..=u16::from(b'Z')).contains(&c)
            || (u16::from(b'a')..=u16::from(b'z')).contains(&c)
        {
            sb.push(0xD800);
            sb.push(0xDC00 + c);
        } else {
            sb.push(c);
        }
    }
    sb
}

// PORT: not applicable: RegExTest.nullArgumentTest checks NullPointerException for null
// arguments; the Rust API takes no null.

// Java (JDK): RegExTest.surrogatesInClassTest
#[test]
fn surrogates_in_class_test() {
    let pattern = p("[\\ud834\\udd21-\\ud834\\udd24]");
    let mut matcher = pattern.matcher(vec![0xD834, 0xDD22]);
    assert!(matcher.find(), "Surrogate pair in Unicode escape");
}

// Java (JDK): RegExTest.removeQEQuotingTest
#[test]
fn remove_qe_quoting_test() {
    let pattern = p("\\011\\Q1sometext\\E\\011\\Q2sometext\\E");
    let mut matcher = pattern.matcher_str("\t1sometext\t2sometext");
    assert!(matcher.find(), "Remove Q/E Quoting");
}

// Java (JDK): RegExTest.toMatchResultTest
#[test]
fn to_match_result_test() {
    let pattern = p("squid");
    let mut matcher = pattern.matcher_str("agiantsquidofdestinyasmallsquidoffate");
    matcher.find();
    let matcher_start1 = matcher.start().unwrap();
    let mr = matcher.to_match_result();
    // assertNotSame(mr, matcher): a MatchResult is a separate value.
    let result_start1 = mr.start().unwrap();
    assert_eq!(
        matcher_start1, result_start1,
        "equal matchers don't have equal start indices"
    );
    matcher.find();
    let matcher_start2 = matcher.start().unwrap();
    let result_start2 = mr.start().unwrap();
    assert_ne!(
        matcher_start2, result_start2,
        "Matcher2 and Result2 should not be equal"
    );
    assert_eq!(
        result_start1, result_start2,
        "Second match result should have the same state"
    );
    let mr2 = matcher.to_match_result();
    assert_ne!(
        mr, mr2,
        "Second Matcher copy should not be identical to the first."
    );
    assert_eq!(
        mr2.start().unwrap(),
        matcher_start2,
        "mr2 index should equal matcher index"
    );
}

// Java (JDK): RegExTest.toMatchResultTest2
#[test]
fn to_match_result_test2() {
    let ise = |r: Result<_, MatcherError>| matches!(r, Err(MatcherError::IllegalState(_)));
    let ioobe = |r: Result<_, MatcherError>| matches!(r, Err(MatcherError::IndexOutOfBounds(_)));
    let pattern = p("nomatch");
    let mut matcher = pattern.matcher_str("hello world");
    matcher.find();
    let mr = matcher.to_match_result();
    assert!(ise(mr.start()));
    assert!(ise(mr.start_of(2)));
    assert!(ise(mr.end()));
    assert!(ise(mr.end_of(2)));
    assert!(ise(mr.group(0).map(|_| 0)));
    assert!(ise(mr.group(2).map(|_| 0)));

    let pattern = p("(match)");
    let mut matcher = pattern.matcher_str("there is a match");
    matcher.find();
    let mr2 = matcher.to_match_result();
    assert!(ioobe(mr2.start_of(2)));
    assert!(ioobe(mr2.end_of(2)));
    assert!(ioobe(mr2.group(2).map(|_| 0)));
}

// Java (JDK): RegExTest.hitEndTest
#[test]
fn hit_end_test() {
    // Basic test of Slice node
    let p1 = p("^squidattack");
    let mut m = p1.matcher_str("squack");
    m.find();
    assert!(!m.hit_end(), "Matcher should not be at end of sequence");
    m.reset_input(w("squid"));
    m.find();
    assert!(m.hit_end(), "Matcher should be at the end of sequence");

    // Test Slice, SliceA and SliceU nodes
    for i in 0..3 {
        let mut flags = 0;
        if i == 1 {
            flags = CASE_INSENSITIVE;
        }
        if i == 2 {
            flags = UNICODE_CASE;
        }
        let p2 = pf("^abc", flags);
        let mut m = p2.matcher_str("ad");
        m.find();
        assert!(!m.hit_end(), "Slice node test");
        m.reset_input(w("ab"));
        m.find();
        assert!(m.hit_end(), "Slice node test");
    }

    // Test Boyer-Moore node
    let p3 = p("catattack");
    let mut m = p3.matcher_str("attack");
    m.find();
    assert!(m.hit_end(), "Boyer-Moore node test");

    let mut m = p3.matcher_str("attackattackattackcatatta");
    m.find();
    assert!(m.hit_end(), "Boyer-More node test");

    // 8184706: Matching u+0d at EOL against \R should hit-end
    let p4 = p("...\\R");
    let mut m = p4.matcher_str("cat\n");
    m.find();
    assert!(!m.hit_end());

    let mut m = p4.matcher_str("cat\r");
    m.find();
    assert!(m.hit_end());

    let mut m = p4.matcher_str("cat\r\n");
    m.find();
    assert!(!m.hit_end());
}

// Java (JDK): RegExTest.wordSearchTest
#[test]
fn word_search_test() {
    let test_string = "word1 word2 word3";
    let p = p("\\b");
    let mut m = p.matcher_str(test_string);
    let mut position = 0;
    while m.find_from(position) {
        let start = m.start().unwrap();
        if start == test_string.len() as i32 {
            break;
        }
        if m.find_from(start + 1) {
            position = m.start().unwrap();
        } else {
            position = test_string.len() as i32;
        }
        if &test_string[start as usize..position as usize] == " " {
            continue;
        }
        assert!(test_string[start as usize..position as usize - 1].starts_with("word"));
    }
}

// Java (JDK): RegExTest.caretAtEndTest
#[test]
fn caret_at_end_test() {
    // Problem only occurs with multiline patterns containing a beginning-of-line caret "^"
    // followed by an expression that also matches the empty string.
    let pattern = pf("^x?", MULTILINE);
    let mut matcher = pattern.matcher_str("\r");
    matcher.find();
    matcher.find();
}

// Java (JDK): RegExTest.unicodeWordBoundsTest
#[test]
fn unicode_word_bounds_test() {
    let spaces = "  ";
    let word_char = "a";
    let nsm = "\u{030a}";

    let pattern = p("\\b");
    let mut matcher = pattern.matcher_str("");
    // S=other B=word character N=non spacing mark .=word boundary
    // SS.BB.SS
    let input = format!("{spaces}{word_char}{word_char}{spaces}");
    two_find_indexes(&input, &mut matcher, 2, 4);
    // SS.BBN.SS
    let input = format!("{spaces}{word_char}{word_char}{nsm}{spaces}");
    two_find_indexes(&input, &mut matcher, 2, 5);
    // SS.BN.SS
    let input = format!("{spaces}{word_char}{nsm}{spaces}");
    two_find_indexes(&input, &mut matcher, 2, 4);
    // SS.BNN.SS
    let input = format!("{spaces}{word_char}{nsm}{nsm}{spaces}");
    two_find_indexes(&input, &mut matcher, 2, 5);
    // SSN.BB.SS
    let input = format!("{spaces}{nsm}{word_char}{word_char}{spaces}");
    two_find_indexes(&input, &mut matcher, 3, 5);
    // SS.BNB.SS
    let input = format!("{spaces}{word_char}{nsm}{word_char}{spaces}");
    two_find_indexes(&input, &mut matcher, 2, 5);
    // SSNNSS
    let input = format!("{spaces}{nsm}{nsm}{spaces}");
    matcher.reset_input(w(&input));
    assert!(!matcher.find());
    // SSN.BBN.SS
    let input = format!("{spaces}{nsm}{word_char}{word_char}{nsm}{spaces}");
    two_find_indexes(&input, &mut matcher, 3, 6);
}

// Java (JDK): RegExTest.twoFindIndexes
fn two_find_indexes(input: &str, matcher: &mut Matcher<'_>, a: i32, b: i32) {
    matcher.reset_input(w(input));
    matcher.find();
    assert_eq!(matcher.start().unwrap(), a);
    matcher.find();
    assert_eq!(matcher.start().unwrap(), b);
}

// Java (JDK): RegExTest.check(String, String, String[])
pub(super) fn check_all(regex: &str, input: &str, expected: &[&str]) {
    let p = p(regex);
    let mut m = p.matcher_str(input);
    let mut result = Vec::new();
    while m.find() {
        result.push(group(&m));
    }
    assert_eq!(result, expected, "{regex:?} on {input:?}");
}

// Java (JDK): RegExTest.lookbehindTest
#[test]
fn lookbehind_test() {
    // Positive
    check_all(
        "(?<=%.{0,5})foo\\d",
        "%foo1\n%bar foo2\n%bar  foo3\n%blahblah foo4\nfoo5",
        &["foo1", "foo2", "foo3"],
    );

    // boundary at end of the lookbehind sub-regex should work consistently with the boundary
    // just after the lookbehind sub-regex
    check_all("(?<=.*\\b)foo", "abcd foo", &["foo"]);
    check_all("(?<=.*)\\bfoo", "abcd foo", &["foo"]);
    check_all("(?<!abc )\\bfoo", "abc foo", &[]);
    check_all("(?<!abc \\b)foo", "abc foo", &[]);

    // Negative
    check_all(
        "(?<!%.{0,5})foo\\d",
        "%foo1\n%bar foo2\n%bar  foo3\n%blahblah foo4\nfoo5",
        &["foo4", "foo5"],
    );

    // Positive greedy
    check_all("(?<=%b{1,4})foo", "%bbbbfoo", &["foo"]);

    // Positive reluctant
    check_all("(?<=%b{1,4}?)foo", "%bbbbfoo", &["foo"]);

    // supplementary
    check_all(
        "(?<=%b{1,4})fo\u{10000}o",
        "%bbbbfo\u{10000}o",
        &["fo\u{10000}o"],
    );
    check_all(
        "(?<=%b{1,4}?)fo\u{10000}o",
        "%bbbbfo\u{10000}o",
        &["fo\u{10000}o"],
    );
    check_all(
        "(?<!%b{1,4})fo\u{10000}o",
        "%afo\u{10000}o",
        &["fo\u{10000}o"],
    );
    check_all(
        "(?<!%b{1,4}?)fo\u{10000}o",
        "%afo\u{10000}o",
        &["fo\u{10000}o"],
    );
}

// Java (JDK): RegExTest.boundsTest
#[test]
fn bounds_test() {
    let full_message = "catdogcat";
    let pattern = p("(?<=cat)dog(?=cat)");
    let mut matcher = pattern.matcher_str("catdogca");
    matcher.use_transparent_bounds(true);
    assert!(!matcher.find());
    matcher.reset_input(w("atdogcat"));
    assert!(!matcher.find());
    matcher.reset_input(w(full_message));
    assert!(matcher.find());
    matcher.reset_input(w(full_message));
    matcher.region(0, 9);
    assert!(matcher.find());
    matcher.reset_input(w(full_message));
    matcher.region(0, 6);
    assert!(matcher.find());
    matcher.reset_input(w(full_message));
    matcher.region(3, 6);
    assert!(matcher.find());
    matcher.use_transparent_bounds(false);
    assert!(!matcher.find());

    // Negative lookahead/lookbehind
    let pattern = p("(?<!cat)dog(?!cat)");
    let mut matcher = pattern.matcher_str("dogcat");
    matcher.use_transparent_bounds(true);
    matcher.region(0, 3);
    assert!(!matcher.find());
    matcher.reset_input(w("catdog"));
    matcher.region(3, 6);
    assert!(!matcher.find());
    matcher.use_transparent_bounds(false);
    matcher.reset_input(w("dogcat"));
    matcher.region(0, 3);
    assert!(matcher.find());
    matcher.reset_input(w("catdog"));
    matcher.region(3, 6);
    assert!(matcher.find());
}

// Java (JDK): RegExTest.findFromTest
#[test]
fn find_from_test() {
    let message = "This is 40 $0 message.";
    let pat = p("\\$0");
    let mut m = pat.matcher_str(message);
    assert!(m.find());
    assert!(!m.find());
    assert!(!m.find());
}

/// `String.split(regex)` (no fast path applies to the patterns used here).
pub(super) fn string_split(input: &str, regex: &str) -> Vec<String> {
    p(regex).split(&w(input), 0).iter().map(|x| s(x)).collect()
}

// Java (JDK): RegExTest.negatedCharClassTest
#[test]
fn negated_char_class_test() {
    let pattern = p("[^>]");
    let mut matcher = pattern.matcher_str("\u{203A}");
    assert!(matcher.matches());
    let pattern = p("[^fr]");
    let mut matcher = pattern.matcher_str("a");
    assert!(matcher.find());
    matcher.reset_input(w("\u{203A}"));
    assert!(matcher.find());
    let result = string_split("for", "[^fr]");
    assert_eq!(result[0], "f");
    assert_eq!(result[1], "r");
    let result = string_split("f\u{203A}r", "[^fr]");
    assert_eq!(result[0], "f");
    assert_eq!(result[1], "r");

    // Test adding to bits, subtracting a node, then adding to bits again
    let pattern = p("[^f\u{203A}r]");
    let mut matcher = pattern.matcher_str("a");
    assert!(matcher.find());
    for (input, found) in [
        ("f", false),
        ("\u{203A}", false),
        ("r", false),
        ("\u{203B}", true),
    ] {
        matcher.reset_input(w(input));
        assert_eq!(matcher.find(), found, "{input:?}");
    }

    // Test subtracting a node, adding to bits, subtracting again
    let pattern = p("[^\u{203A}r\u{203B}]");
    let mut matcher = pattern.matcher_str("a");
    assert!(matcher.find());
    for (input, found) in [
        ("\u{203A}", false),
        ("r", false),
        ("\u{203B}", false),
        ("\u{203C}", true),
    ] {
        matcher.reset_input(w(input));
        assert_eq!(matcher.find(), found, "{input:?}");
    }
}

// Java (JDK): RegExTest.toStringTest
#[test]
fn to_string_test() {
    let pattern = p("b+");
    assert_eq!(pattern.pattern(), "b+");
    let mut matcher = pattern.matcher_str("aaabbbccc");
    let _matcher_string = matcher.to_java_string(); // unspecified
    matcher.find();
    let _ = matcher.to_java_string(); // unspecified
    matcher.region(0, 3);
    let _ = matcher.to_java_string(); // unspecified
    matcher.reset();
    let _ = matcher.to_java_string(); // unspecified
}
