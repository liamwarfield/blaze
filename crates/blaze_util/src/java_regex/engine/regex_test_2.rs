//! RegExTest (JDK 25.0.2), second part: `literalPatternTest` to `javaCharClassTest`.
// Java (JDK): test/jdk/java/util/regex/RegExTest.java RegExTest

use super::super::java_char as ch;
use super::matcher::{Matcher, MatcherError};
use super::matcher_api::quote_replacement;
use super::regex_test::*;
use super::{CANON_EQ, CASE_INSENSITIVE, DOTALL, LITERAL, MULTILINE, Pattern};

/// `check(Pattern, String, boolean)` with a UTF-16 input.
pub(super) fn check_pu(p: &Pattern, input: &[u16], expected: bool) {
    assert_eq!(
        p.matcher(input.to_vec()).find(),
        expected,
        "{} on {:?}",
        p.pattern(),
        s(input)
    );
}

/// `Pattern.quote(s)` of UTF-16 units.
pub(super) fn quote_u(input: &[u16]) -> Vec<u16> {
    w(&Pattern::quote(&s(input)))
}

/// `a + b` of UTF-16 strings.
pub(super) fn cat(a: &[u16], b: &[u16]) -> Vec<u16> {
    let mut r = a.to_vec();
    r.extend_from_slice(b);
    r
}

/// `java.util.Random` with a fixed seed: the test's `RandomFactory.getRandom()` uses a random
/// seed per run; a fixed one is one of those runs.
// Java (JDK): java/util/Random.java Random
pub(super) struct JavaRandom {
    seed: i64,
}

impl JavaRandom {
    const MULTIPLIER: i64 = 0x5DEECE66D;
    const MASK: i64 = (1 << 48) - 1;

    pub(super) fn new(seed: i64) -> JavaRandom {
        JavaRandom {
            seed: (seed ^ Self::MULTIPLIER) & Self::MASK,
        }
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = (self.seed.wrapping_mul(Self::MULTIPLIER).wrapping_add(0xB)) & Self::MASK;
        (self.seed as u64 >> (48 - bits)) as i64 as i32
    }

    /// `nextInt()`.
    pub(super) fn next_int(&mut self) -> i32 {
        self.next(32)
    }

    /// `nextInt(bound)`.
    pub(super) fn next_int_bound(&mut self, bound: i32) -> i32 {
        let mut r = self.next(31);
        let m = bound - 1;
        if bound & m == 0 {
            r = ((i64::from(bound) * i64::from(r)) >> 31) as i32;
        } else {
            let mut u = r;
            loop {
                r = u % bound;
                if u.wrapping_sub(r).wrapping_add(m) >= 0 {
                    break;
                }
                u = self.next(31);
            }
        }
        r
    }
}

// Java (JDK): RegExTest.literalPatternTest
#[test]
fn literal_pattern_test() {
    let mut flags = LITERAL;

    let pattern = pf("abc\\t$^", flags);
    check_p(&pattern, "abc\\t$^", true);

    let pattern = p(&Pattern::quote("abc\\t$^"));
    check_p(&pattern, "abc\\t$^", true);

    let pattern = pf("\\Qa^$bcabc\\E", flags);
    check_p(&pattern, "\\Qa^$bcabc\\E", true);
    check_p(&pattern, "a^$bcabc", false);

    let pattern = p("\\\\Q\\\\E");
    check_p(&pattern, "\\Q\\E", true);

    let pattern = p("\\Qabc\\Eefg\\\\Q\\\\Ehij");
    check_p(&pattern, "abcefg\\Q\\Ehij", true);

    let pattern = p("\\\\\\Q\\\\E");
    check_p(&pattern, "\\\\\\\\", true);

    let pattern = p(&Pattern::quote("\\Qa^$bcabc\\E"));
    check_p(&pattern, "\\Qa^$bcabc\\E", true);
    check_p(&pattern, "a^$bcabc", false);

    let pattern = p(&Pattern::quote("\\Qabc\\Edef"));
    check_p(&pattern, "\\Qabc\\Edef", true);
    check_p(&pattern, "abcdef", false);

    let pattern = p(&Pattern::quote("abc\\Edef"));
    check_p(&pattern, "abc\\Edef", true);
    check_p(&pattern, "abcdef", false);

    let pattern = p(&Pattern::quote("\\E"));
    check_p(&pattern, "\\E", true);

    let pattern = pf("((((abc.+?:)", flags);
    check_p(&pattern, "((((abc.+?:)", true);

    flags |= MULTILINE;

    let pattern = pf("^cat$", flags);
    check_p(&pattern, "abc^cat$def", true);
    check_p(&pattern, "cat", false);

    flags |= CASE_INSENSITIVE;

    let pattern = pf("abcdef", flags);
    check_p(&pattern, "ABCDEF", true);
    check_p(&pattern, "AbCdEf", true);

    flags |= DOTALL;

    let pattern = pf("a...b", flags);
    check_p(&pattern, "A...b", true);
    check_p(&pattern, "Axxxb", false);

    flags |= CANON_EQ;
    // Note: Possible issue
    let _p = pf("testa\u{030a}", flags);
    check_p(&pattern, "testa\u{030a}", false);
    check_p(&pattern, "test\u{00e5}", false);

    // Supplementary character test
    let mut flags = LITERAL;

    let pattern = pu(&to_supplementaries("abc\\t$^"), flags);
    check_pu(&pattern, &to_supplementaries("abc\\t$^"), true);

    let pattern = pu(&quote_u(&to_supplementaries("abc\\t$^")), 0);
    check_pu(&pattern, &to_supplementaries("abc\\t$^"), true);

    let pattern = pu(&to_supplementaries("\\Qa^$bcabc\\E"), flags);
    check_pu(&pattern, &to_supplementaries("\\Qa^$bcabc\\E"), true);
    check_pu(&pattern, &to_supplementaries("a^$bcabc"), false);

    let pattern = pu(&quote_u(&to_supplementaries("\\Qa^$bcabc\\E")), 0);
    check_pu(&pattern, &to_supplementaries("\\Qa^$bcabc\\E"), true);
    check_pu(&pattern, &to_supplementaries("a^$bcabc"), false);

    let pattern = pu(&quote_u(&to_supplementaries("\\Qabc\\Edef")), 0);
    check_pu(&pattern, &to_supplementaries("\\Qabc\\Edef"), true);
    check_pu(&pattern, &to_supplementaries("abcdef"), false);

    let pattern = pu(&quote_u(&to_supplementaries("abc\\Edef")), 0);
    check_pu(&pattern, &to_supplementaries("abc\\Edef"), true);
    check_pu(&pattern, &to_supplementaries("abcdef"), false);

    let pattern = pu(&to_supplementaries("((((abc.+?:)"), flags);
    check_pu(&pattern, &to_supplementaries("((((abc.+?:)"), true);

    flags |= MULTILINE;

    let pattern = pu(&to_supplementaries("^cat$"), flags);
    check_pu(&pattern, &to_supplementaries("abc^cat$def"), true);
    check_pu(&pattern, &to_supplementaries("cat"), false);

    flags |= DOTALL;

    // note: this is case-sensitive.
    let pattern = pu(&to_supplementaries("a...b"), flags);
    check_pu(&pattern, &to_supplementaries("a...b"), true);
    check_pu(&pattern, &to_supplementaries("axxxb"), false);

    flags |= CANON_EQ;
    let t = to_supplementaries("test");
    // Note: Possible issue
    let _p = pu(&cat(&t, &w("a\u{030a}")), flags);
    check_pu(&pattern, &cat(&t, &w("a\u{030a}")), false);
    check_pu(&pattern, &cat(&t, &w("\u{00e5}")), false);
}

// Java (JDK): RegExTest.literalReplacementTest
#[test]
fn literal_replacement_test() {
    let flags = LITERAL;

    let pattern = pf("abc", flags);
    let mut matcher = pattern.matcher_str("zzzabczzz");
    let replace_test = "$0";
    let result = matcher.replace_all(&w(replace_test)).unwrap();
    assert_eq!(s(&result), "zzzabczzz");

    matcher.reset();
    let literal_replacement = quote_replacement(&w(replace_test));
    let result = matcher.replace_all(&literal_replacement).unwrap();
    assert_eq!(s(&result), "zzz$0zzz");

    matcher.reset();
    let replace_test = "\\t$\\$";
    let literal_replacement = quote_replacement(&w(replace_test));
    let result = matcher.replace_all(&literal_replacement).unwrap();
    assert_eq!(s(&result), "zzz\\t$\\$zzz");

    // Supplementary character test
    let pattern = pu(&to_supplementaries("abc"), flags);
    let mut matcher = pattern.matcher(to_supplementaries("zzzabczzz"));
    let replace_test = "$0";
    let result = matcher.replace_all(&w(replace_test)).unwrap();
    assert_eq!(result, to_supplementaries("zzzabczzz"));

    matcher.reset();
    let literal_replacement = quote_replacement(&w(replace_test));
    let result = matcher.replace_all(&literal_replacement).unwrap();
    assert_eq!(result, to_supplementaries("zzz$0zzz"));

    matcher.reset();
    let replace_test = "\\t$\\$";
    let literal_replacement = quote_replacement(&w(replace_test));
    let result = matcher.replace_all(&literal_replacement).unwrap();
    assert_eq!(result, to_supplementaries("zzz\\t$\\$zzz"));

    // IAE should be thrown if backslash or '$' is the last character in replacement string
    let p = p("\u{ac00}");
    assert!(matches!(
        p.matcher_str("\u{ac00}").replace_all(&w("$")),
        Err(MatcherError::IllegalArgument(_))
    ));
    assert!(matches!(
        p.matcher_str("\u{ac00}").replace_all(&w("\\")),
        Err(MatcherError::IllegalArgument(_))
    ));
}

// Java (JDK): RegExTest.regionTest
#[test]
fn region_test() {
    let pattern = p("abc");
    let mut matcher = pattern.matcher_str("abcdefabc");

    matcher.region(0, 9);
    assert!(matcher.find());
    assert!(matcher.find());
    matcher.region(0, 3);
    assert!(matcher.find());
    matcher.region(3, 6);
    assert!(!matcher.find());
    matcher.region(0, 2);
    assert!(!matcher.find());

    expect_region_fail(&mut matcher, 1, -1);
    expect_region_fail(&mut matcher, -1, -1);
    expect_region_fail(&mut matcher, -1, 1);
    expect_region_fail(&mut matcher, 5, 3);
    expect_region_fail(&mut matcher, 5, 12);
    expect_region_fail(&mut matcher, 12, 12);

    let pattern = p("^abc$");
    let mut matcher = pattern.matcher_str("zzzabczzz");
    matcher.region(0, 9);
    assert!(!matcher.find());
    matcher.region(3, 6);
    assert!(matcher.find());
    matcher.region(3, 6);
    matcher.use_anchoring_bounds(false);
    assert!(!matcher.find());

    // Supplementary character test
    let pattern = pu(&to_supplementaries("abc"), 0);
    let mut matcher = pattern.matcher(to_supplementaries("abcdefabc"));
    matcher.region(0, 9 * 2);
    assert!(matcher.find());
    assert!(matcher.find());
    matcher.region(0, 3 * 2);
    assert!(matcher.find());
    matcher.region(1, 3 * 2);
    assert!(!matcher.find());
    matcher.region(3 * 2, 6 * 2);
    assert!(!matcher.find());
    matcher.region(0, 2 * 2);
    assert!(!matcher.find());
    matcher.region(0, 2 * 2 + 1);
    assert!(!matcher.find());

    expect_region_fail(&mut matcher, 2, -1);
    expect_region_fail(&mut matcher, -1, -1);
    expect_region_fail(&mut matcher, -1, 2);
    expect_region_fail(&mut matcher, 5 * 2, 3 * 2);
    expect_region_fail(&mut matcher, 5 * 2, 12 * 2);
    expect_region_fail(&mut matcher, 12 * 2, 12 * 2);

    let pattern = pu(&to_supplementaries("^abc$"), 0);
    let mut matcher = pattern.matcher(to_supplementaries("zzzabczzz"));
    matcher.region(0, 9 * 2);
    assert!(!matcher.find());
    matcher.region(3 * 2, 6 * 2);
    assert!(matcher.find());
    matcher.region(3 * 2 + 1, 6 * 2);
    assert!(!matcher.find());
    matcher.region(3 * 2, 6 * 2 - 1);
    assert!(!matcher.find());
    matcher.region(3 * 2, 6 * 2);
    matcher.use_anchoring_bounds(false);
    assert!(!matcher.find());

    // JDK-8230829
    let pattern = p("\\ud800\\udc61");
    let mut matcher = pattern.matcher(vec![0xD800, 0xDC61]);
    matcher.region(0, 1);
    assert!(
        !matcher.find(),
        "Matched a surrogate pair that crosses border of region"
    );
    assert!(
        matcher.hit_end(),
        "Expected to hit the end when matching a surrogate pair crossing region"
    );
}

// Java (JDK): RegExTest.expectRegionFail: `region` throws IndexOutOfBoundsException (a panic
// here).
fn expect_region_fail(matcher: &mut Matcher<'_>, index1: i32, index2: i32) {
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        matcher.region(index1, index2)
    }));
    let Err(panic) = r else {
        panic!("region({index1}, {index2}) did not fail");
    };
    let text = panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default();
    assert!(
        text.starts_with("java.lang.IndexOutOfBoundsException"),
        "{text}"
    );
}

// Java (JDK): RegExTest.escapedSegmentTest
#[test]
fn escaped_segment_test() {
    let pattern = p("\\Qdir1\\dir2\\E");
    check_p(&pattern, "dir1\\dir2", true);

    let pattern = p("\\Qdir1\\dir2\\\\E");
    check_p(&pattern, "dir1\\dir2\\", true);

    let pattern = p("(\\Qdir1\\dir2\\\\E)");
    check_p(&pattern, "dir1\\dir2\\", true);

    // Supplementary character test
    let pattern = pu(&to_supplementaries("\\Qdir1\\dir2\\E"), 0);
    check_pu(&pattern, &to_supplementaries("dir1\\dir2"), true);

    let pattern = pu(&cat(&to_supplementaries("\\Qdir1\\dir2"), &w("\\\\E")), 0);
    check_pu(&pattern, &to_supplementaries("dir1\\dir2\\"), true);

    let pattern = pu(&cat(&to_supplementaries("(\\Qdir1\\dir2"), &w("\\\\E)")), 0);
    check_pu(&pattern, &to_supplementaries("dir1\\dir2\\"), true);
}

// Java (JDK): RegExTest.nonCaptureRepetitionTest
#[test]
fn non_capture_repetition_test() {
    let input = "abcdefgh;";

    let patterns = [
        "(?:\\w{4})+;",
        "(?:\\w{8})*;",
        "(?:\\w{2}){2,4};",
        "(?:\\w{4}){2,};", // only matches the
        ".*?(?:\\w{5})+;", //     specified minimum
        ".*?(?:\\w{9})*;", //     number of reps - OK
        "(?:\\w{4})+?;",   // lazy repetition - OK
        "(?:\\w{4})++;",   // possessive repetition - OK
        "(?:\\w{2,}?)+;",  // non-deterministic - OK
        "(\\w{4})+;",      // capturing group - OK
    ];

    for pattern in patterns {
        // Check find()
        check_f(pattern, 0, input, input, true);
        // Check matches()
        let p = p(pattern);
        let mut m = p.matcher_str(input);
        assert!(m.matches(), "{pattern}");
        assert_eq!(group(&m), input);
    }
}

// Java (JDK): RegExTest.notCapturedGroupCurlyMatchTest
#[test]
fn not_captured_group_curly_match_test() {
    let pattern = p("(abc)+|(abcd)+");
    let mut matcher = pattern.matcher_str("abcd");
    let condition = !matcher.matches()
        || matcher.group(1).unwrap().is_some()
        || matcher.group(2).unwrap() != Some(w("abcd"));
    assert!(!condition);
}

/// `check(String p, char c, boolean expected)`: `\p` or `\P` with the property finds `c`.
// Java (JDK): RegExTest.check(String, char, boolean)
fn check_c(prop: &str, c: u16, expected: bool) {
    let property_pattern = if expected {
        format!("\\p{prop}")
    } else {
        format!("\\P{prop}")
    };
    let pattern = p(&property_pattern);
    assert!(
        pattern.matcher(vec![c]).find(),
        "{property_pattern} on \\u{c:04X}"
    );
}

// Java (JDK): RegExTest.javaCharClassTest
#[test]
fn java_char_class_test() {
    let checks: [(&str, fn(i32) -> bool); 17] = [
        ("{javaLowerCase}", ch::is_lower_case),
        ("{javaUpperCase}", ch::is_upper_case),
        ("{javaUpperCase}+", ch::is_upper_case),
        ("{javaTitleCase}", ch::is_title_case),
        ("{javaDigit}", ch::is_digit),
        ("{javaDefined}", ch::is_defined),
        ("{javaLetter}", ch::is_letter),
        ("{javaLetterOrDigit}", ch::is_letter_or_digit),
        ("{javaJavaIdentifierStart}", ch::is_java_identifier_start),
        ("{javaJavaIdentifierPart}", ch::is_java_identifier_part),
        (
            "{javaUnicodeIdentifierStart}",
            ch::is_unicode_identifier_start,
        ),
        (
            "{javaUnicodeIdentifierPart}",
            ch::is_unicode_identifier_part,
        ),
        ("{javaIdentifierIgnorable}", ch::is_identifier_ignorable),
        ("{javaSpaceChar}", ch::is_space_char),
        ("{javaWhitespace}", ch::is_whitespace),
        ("{javaISOControl}", ch::is_iso_control),
        ("{javaMirrored}", ch::is_mirrored),
    ];
    let mut generator = JavaRandom::new(0x5EED);
    for _ in 0..1000 {
        let c = generator.next_int() as u16;
        for (prop, f) in checks {
            check_c(prop, c, f(i32::from(c)));
        }
    }

    // Supplementary character test
    for _ in 0..1000 {
        let c = generator.next_int_bound(0x10FFFF - 0x10000) + 0x10000;
        for (prop, f) in checks {
            check_cp(prop, c as u32, f(c));
        }
    }
}
