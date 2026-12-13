//! RegExTest (JDK 25.0.2), third part: `caretBetweenTerminatorsTest` to `appendTest`.
// Java (JDK): test/jdk/java/util/regex/RegExTest.java RegExTest

use super::regex_test::*;
use super::regex_test_2::cat;
use super::{CASE_INSENSITIVE, COMMENTS, DOTALL, MULTILINE, UNICODE_CASE, UNIX_LINES};

/// A Java string in a test: a Rust string or UTF-16 units.
pub(super) trait J {
    fn u(&self) -> Vec<u16>;
}

impl J for &str {
    fn u(&self) -> Vec<u16> {
        w(self)
    }
}

impl J for String {
    fn u(&self) -> Vec<u16> {
        w(self)
    }
}

impl J for Vec<u16> {
    fn u(&self) -> Vec<u16> {
        self.clone()
    }
}

/// `check(String p, int flag, String input, String s, boolean expected)` over Java strings.
// Java (JDK): RegExTest.check(String, int, String, String, boolean)
pub(super) fn checkj(regex: impl J, flag: i32, input: impl J, s: impl J, expected: bool) {
    let (regex, input, s) = (regex.u(), input.u(), s.u());
    let pattern = pu(&regex, flag);
    let mut matcher = pattern.matcher(input.clone());
    if expected {
        // check(Matcher, String, boolean)
        matcher.find();
        assert_eq!(
            matcher.group(0).unwrap().unwrap() == s,
            expected,
            "{:?} on {:?}",
            self::s(&regex),
            self::s(&input)
        );
    } else {
        // check(Pattern, String, boolean)
        assert_eq!(
            pattern.matcher(input.clone()).find(),
            expected,
            "{:?} on {:?}",
            self::s(&regex),
            self::s(&input)
        );
    }
}

/// `t + "..."` and similar concatenations.
fn c(parts: &[&dyn J]) -> Vec<u16> {
    parts.iter().fold(Vec::new(), |acc, p| cat(&acc, &p.u()))
}

// Java (JDK): RegExTest.caretBetweenTerminatorsTest
#[test]
fn caret_between_terminators_test() {
    let flags1 = DOTALL;
    let flags2 = DOTALL | UNIX_LINES;
    let flags3 = DOTALL | UNIX_LINES | MULTILINE;
    let flags4 = DOTALL | MULTILINE;

    checkj("^....", flags1, "test\ntest", "test", true);
    checkj(".....^", flags1, "test\ntest", "test", false);
    checkj(".....^", flags1, "test\n", "test", false);
    checkj("....^", flags1, "test\r\n", "test", false);

    checkj("^....", flags2, "test\ntest", "test", true);
    checkj("....^", flags2, "test\ntest", "test", false);
    checkj(".....^", flags2, "test\n", "test", false);
    checkj("....^", flags2, "test\r\n", "test", false);

    checkj("^....", flags3, "test\ntest", "test", true);
    checkj(".....^", flags3, "test\ntest", "test\n", true);
    checkj(".....^", flags3, "test\u{0085}test", "test\u{0085}", false);
    checkj(".....^", flags3, "test\n", "test", false);
    checkj(".....^", flags3, "test\r\n", "test", false);
    checkj("......^", flags3, "test\r\ntest", "test\r\n", true);

    checkj("^....", flags4, "test\ntest", "test", true);
    checkj(".....^", flags3, "test\ntest", "test\n", true);
    checkj(".....^", flags4, "test\u{0085}test", "test\u{0085}", true);
    checkj(".....^", flags4, "test\n", "test\n", false);
    checkj(".....^", flags4, "test\r\n", "test\r", false);

    // Supplementary character test
    let t = to_supplementaries("test");
    checkj("^....", flags1, c(&[&t, &"\n", &t]), t.clone(), true);
    checkj(".....^", flags1, c(&[&t, &"\n", &t]), t.clone(), false);
    checkj(".....^", flags1, c(&[&t, &"\n"]), t.clone(), false);
    checkj("....^", flags1, c(&[&t, &"\r\n"]), t.clone(), false);

    checkj("^....", flags2, c(&[&t, &"\n", &t]), t.clone(), true);
    checkj("....^", flags2, c(&[&t, &"\n", &t]), t.clone(), false);
    checkj(".....^", flags2, c(&[&t, &"\n"]), t.clone(), false);
    checkj("....^", flags2, c(&[&t, &"\r\n"]), t.clone(), false);

    checkj("^....", flags3, c(&[&t, &"\n", &t]), t.clone(), true);
    checkj(".....^", flags3, c(&[&t, &"\n", &t]), c(&[&t, &"\n"]), true);
    checkj(
        ".....^",
        flags3,
        c(&[&t, &"\u{0085}", &t]),
        c(&[&t, &"\u{0085}"]),
        false,
    );
    checkj(".....^", flags3, c(&[&t, &"\n"]), t.clone(), false);
    checkj(".....^", flags3, c(&[&t, &"\r\n"]), t.clone(), false);
    checkj(
        "......^",
        flags3,
        c(&[&t, &"\r\n", &t]),
        c(&[&t, &"\r\n"]),
        true,
    );

    checkj("^....", flags4, c(&[&t, &"\n", &t]), t.clone(), true);
    checkj(".....^", flags3, c(&[&t, &"\n", &t]), c(&[&t, &"\n"]), true);
    checkj(
        ".....^",
        flags4,
        c(&[&t, &"\u{0085}", &t]),
        c(&[&t, &"\u{0085}"]),
        true,
    );
    checkj(".....^", flags4, c(&[&t, &"\n"]), c(&[&t, &"\n"]), false);
    checkj(".....^", flags4, c(&[&t, &"\r\n"]), c(&[&t, &"\r"]), false);
}

// Java (JDK): RegExTest.dollarAtEndTest
#[test]
fn dollar_at_end_test() {
    let flags1 = DOTALL;
    let flags2 = DOTALL | UNIX_LINES;
    let flags3 = DOTALL | MULTILINE;

    checkj("....$", flags1, "test\n", "test", true);
    checkj("....$", flags1, "test\r\n", "test", true);
    checkj(".....$", flags1, "test\n", "test\n", true);
    checkj(".....$", flags1, "test\u{0085}", "test\u{0085}", true);
    checkj("....$", flags1, "test\u{0085}", "test", true);

    checkj("....$", flags2, "test\n", "test", true);
    checkj(".....$", flags2, "test\n", "test\n", true);
    checkj(".....$", flags2, "test\u{0085}", "test\u{0085}", true);
    checkj("....$", flags2, "test\u{0085}", "est\u{0085}", true);

    checkj("....$.blah", flags3, "test\nblah", "test\nblah", true);
    checkj(".....$.blah", flags3, "test\n\nblah", "test\n\nblah", true);
    checkj("....$blah", flags3, "test\nblah", "!!!!", false);
    checkj(".....$blah", flags3, "test\nblah", "!!!!", false);

    // Supplementary character test
    let t = to_supplementaries("test");
    let b = to_supplementaries("blah");
    checkj("....$", flags1, c(&[&t, &"\n"]), t.clone(), true);
    checkj("....$", flags1, c(&[&t, &"\r\n"]), t.clone(), true);
    checkj(".....$", flags1, c(&[&t, &"\n"]), c(&[&t, &"\n"]), true);
    checkj(
        ".....$",
        flags1,
        c(&[&t, &"\u{0085}"]),
        c(&[&t, &"\u{0085}"]),
        true,
    );
    checkj("....$", flags1, c(&[&t, &"\u{0085}"]), t.clone(), true);

    checkj("....$", flags2, c(&[&t, &"\n"]), t.clone(), true);
    checkj(".....$", flags2, c(&[&t, &"\n"]), c(&[&t, &"\n"]), true);
    checkj(
        ".....$",
        flags2,
        c(&[&t, &"\u{0085}"]),
        c(&[&t, &"\u{0085}"]),
        true,
    );
    checkj(
        "....$",
        flags2,
        c(&[&t, &"\u{0085}"]),
        to_supplementaries("est\u{0085}"),
        true,
    );

    checkj(
        c(&[&"....$.", &b]),
        flags3,
        c(&[&t, &"\n", &b]),
        c(&[&t, &"\n", &b]),
        true,
    );
    checkj(
        c(&[&".....$.", &b]),
        flags3,
        c(&[&t, &"\n\n", &b]),
        c(&[&t, &"\n\n", &b]),
        true,
    );
    checkj(
        c(&[&"....$", &b]),
        flags3,
        c(&[&t, &"\n", &b]),
        "!!!!",
        false,
    );
    checkj(
        c(&[&".....$", &b]),
        flags3,
        c(&[&t, &"\n", &b]),
        "!!!!",
        false,
    );
}

// Java (JDK): RegExTest.multilineDollarTest
#[test]
fn multiline_dollar_test() {
    let find_cr = pf("$", MULTILINE);
    let mut matcher = find_cr.matcher_str("first bit\nsecond bit");
    matcher.find();
    assert_eq!(matcher.start().unwrap(), 9);
    matcher.find();
    assert_eq!(matcher.start_of(0).unwrap(), 20);

    // Supplementary character test
    let mut matcher = find_cr.matcher(to_supplementaries("first  bit\n second  bit")); // double BMP chars
    matcher.find();
    assert_eq!(matcher.start_of(0).unwrap(), 9 * 2);
    matcher.find();
    assert_eq!(matcher.start_of(0).unwrap(), 20 * 2);
}

// Java (JDK): RegExTest.reluctantRepetitionTest
#[test]
fn reluctant_repetition_test() {
    let p1 = p("1(\\s\\S+?){1,3}?[\\s,]2");
    check_p(&p1, "1 word word word 2", true);
    check_p(&p1, "1 wor wo w 2", true);
    check_p(&p1, "1 word word 2", true);
    check_p(&p1, "1 word 2", true);
    check_p(&p1, "1 wo w w 2", true);
    check_p(&p1, "1 wo w 2", true);
    check_p(&p1, "1 wor w 2", true);

    let p2 = p("([a-z])+?c");
    let mut m = p2.matcher_str("ababcdefdec");
    check_m(&mut m, "ababc");

    // Supplementary character test
    let p3 = pu(&to_supplementaries("([a-z])+?c"), 0);
    let mut m = p3.matcher(to_supplementaries("ababcdefdec"));
    m.find();
    assert_eq!(m.group(0).unwrap().unwrap(), to_supplementaries("ababc"));
}

// Java (JDK): RegExTest.serializeTest. PORT: Java serialization writes the pattern string and
// the field `flags`, and `readObject` recompiles from them: `Pattern::serialized`.
#[test]
fn serialize_test() {
    let pattern_str = "(b)";
    let match_str = "b";
    let pattern = p(pattern_str);
    let serialized_pattern = pattern.serialized();
    let mut matcher = serialized_pattern.matcher_str(match_str);
    assert!(matcher.matches());
    assert_eq!(matcher.group_count(), 1);

    let pattern = pf("a(?-i)b", CASE_INSENSITIVE);
    let serialized_pattern = pattern.serialized();
    assert!(serialized_pattern.matcher_str("Ab").matches());
    assert!(!serialized_pattern.matcher_str("AB").matches());
}

// Java (JDK): RegExTest.gTest
#[test]
fn g_test() {
    let pattern = p("\\G\\w");
    let mut matcher = pattern.matcher_str("abc#x#x");
    matcher.find();
    matcher.find();
    matcher.find();
    assert!(!matcher.find());

    let pattern = p("\\GA*");
    let mut matcher = pattern.matcher_str("1A2AA3");
    matcher.find();
    assert!(!matcher.find());

    let pattern = p("\\GA*");
    let mut matcher = pattern.matcher_str("1A2AA3");
    assert!(matcher.find_from(1));
    matcher.find();
    assert!(!matcher.find());
}

// Java (JDK): RegExTest.zTest
#[test]
fn z_test() {
    let pattern = p("foo\\Z");
    // Positives
    check_p(&pattern, "foo\u{0085}", true);
    check_p(&pattern, "foo\u{2028}", true);
    check_p(&pattern, "foo\u{2029}", true);
    check_p(&pattern, "foo\n", true);
    check_p(&pattern, "foo\r", true);
    check_p(&pattern, "foo\r\n", true);
    // Negatives
    check_p(&pattern, "fooo", false);
    check_p(&pattern, "foo\n\r", false);

    let pattern = pf("foo\\Z", UNIX_LINES);
    // Positives
    check_p(&pattern, "foo", true);
    check_p(&pattern, "foo\n", true);
    // Negatives
    check_p(&pattern, "foo\r", false);
    check_p(&pattern, "foo\u{0085}", false);
    check_p(&pattern, "foo\u{2028}", false);
    check_p(&pattern, "foo\u{2029}", false);
}

// Java (JDK): RegExTest.replaceFirstTest
#[test]
fn replace_first_test() {
    let pattern = p("(ab)(c*)");
    let mut matcher = pattern.matcher_str("abccczzzabcczzzabccc");
    assert_eq!(
        s(&matcher.replace_first(&w("test")).unwrap()),
        "testzzzabcczzzabccc"
    );

    matcher.reset_input(w("zzzabccczzzabcczzzabccczzz"));
    assert_eq!(
        s(&matcher.replace_first(&w("test")).unwrap()),
        "zzztestzzzabcczzzabccczzz"
    );

    matcher.reset_input(w("zzzabccczzzabcczzzabccczzz"));
    let result = matcher.replace_first(&w("$1")).unwrap();
    assert_eq!(s(&result), "zzzabzzzabcczzzabccczzz");

    matcher.reset_input(w("zzzabccczzzabcczzzabccczzz"));
    let result = matcher.replace_first(&w("$2")).unwrap();
    assert_eq!(s(&result), "zzzccczzzabcczzzabccczzz");

    let pattern = p("a*");
    let mut matcher = pattern.matcher_str("aaaaaaaaaa");
    assert_eq!(s(&matcher.replace_first(&w("test")).unwrap()), "test");

    let pattern = p("a+");
    let mut matcher = pattern.matcher_str("zzzaaaaaaaaaa");
    assert_eq!(s(&matcher.replace_first(&w("test")).unwrap()), "zzztest");

    // Supplementary character test
    let ts = to_supplementaries;
    let pattern = pu(&ts("(ab)(c*)"), 0);
    let mut matcher = pattern.matcher(ts("abccczzzabcczzzabccc"));
    let result = matcher.replace_first(&ts("test")).unwrap();
    assert_eq!(result, ts("testzzzabcczzzabccc"));

    matcher.reset_input(ts("zzzabccczzzabcczzzabccczzz"));
    let result = matcher.replace_first(&ts("test")).unwrap();
    assert_eq!(result, ts("zzztestzzzabcczzzabccczzz"));

    matcher.reset_input(ts("zzzabccczzzabcczzzabccczzz"));
    let result = matcher.replace_first(&w("$1")).unwrap();
    assert_eq!(result, ts("zzzabzzzabcczzzabccczzz"));

    matcher.reset_input(ts("zzzabccczzzabcczzzabccczzz"));
    let result = matcher.replace_first(&w("$2")).unwrap();
    assert_eq!(result, ts("zzzccczzzabcczzzabccczzz"));

    let pattern = pu(&ts("a*"), 0);
    let mut matcher = pattern.matcher(ts("aaaaaaaaaa"));
    let result = matcher.replace_first(&ts("test")).unwrap();
    assert_eq!(result, ts("test"));

    let pattern = pu(&ts("a+"), 0);
    let mut matcher = pattern.matcher(ts("zzzaaaaaaaaaa"));
    let result = matcher.replace_first(&ts("test")).unwrap();
    assert_eq!(result, ts("zzztest"));
}

// Java (JDK): RegExTest.unixLinesTest
#[test]
fn unix_lines_test() {
    let pattern = p(".*");
    let mut matcher = pattern.matcher_str("aa\u{2028}blah");
    matcher.find();
    assert_eq!(group(&matcher), "aa");

    let pattern = pf(".*", UNIX_LINES);
    let mut matcher = pattern.matcher_str("aa\u{2028}blah");
    matcher.find();
    assert_eq!(group(&matcher), "aa\u{2028}blah");

    let pattern = pf("[az]$", MULTILINE | UNIX_LINES);
    let mut matcher = pattern.matcher_str("aa\u{2028}zz");
    check_mb(&mut matcher, "a\u{2028}", false);

    // Supplementary character test
    let pattern = p(".*");
    let mut matcher = pattern.matcher(to_supplementaries("aa\u{2028}blah"));
    matcher.find();
    assert_eq!(matcher.group(0).unwrap().unwrap(), to_supplementaries("aa"));

    let pattern = pf(".*", UNIX_LINES);
    let mut matcher = pattern.matcher(to_supplementaries("aa\u{2028}blah"));
    matcher.find();
    assert_eq!(
        matcher.group(0).unwrap().unwrap(),
        to_supplementaries("aa\u{2028}blah")
    );

    let pattern = pu(&to_supplementaries("[az]$"), MULTILINE | UNIX_LINES);
    let mut matcher = pattern.matcher(to_supplementaries("aa\u{2028}zz"));
    matcher.find();
    assert!(matcher.group(0).unwrap().unwrap() != to_supplementaries("a\u{2028}"));
}

// Java (JDK): RegExTest.commentsTest
#[test]
fn comments_test() {
    let flags = COMMENTS;
    let cases = [
        ("aa \\# aa", "aa#aa"),
        ("aa  # blah", "aa"),
        ("aa blah", "aablah"),
        ("aa  # blah blech  ", "aa"),
        ("aa  # blah\n  ", "aa"),
        ("aa  # blah\nbc # blech", "aabc"),
        ("aa  # blah\nbc# blech", "aabc"),
        ("aa  # blah\nbc\\# blech", "aabc#blech"),
    ];
    for (pattern, input) in cases {
        let pattern = pf(pattern, flags);
        let mut matcher = pattern.matcher_str(input);
        assert!(matcher.matches(), "{:?} on {input:?}", pattern.pattern());
    }

    // Supplementary character test
    for (pattern, input) in cases {
        let pattern = pu(&to_supplementaries(pattern), flags);
        let mut matcher = pattern.matcher(to_supplementaries(input));
        assert!(matcher.matches(), "{:?} on {input:?}", pattern.pattern());
    }
}

// Java (JDK): RegExTest.caseFoldingTest
#[test]
fn case_folding_test() {
    // bug 4504687
    let flags = CASE_INSENSITIVE | UNICODE_CASE;
    let pattern = pf("aa", flags);
    let mut matcher = pattern.matcher_str("ab");
    assert!(!matcher.matches());

    let pattern = pf("aA", flags);
    let mut matcher = pattern.matcher_str("ab");
    assert!(!matcher.matches());

    let pattern = pf("aa", flags);
    let mut matcher = pattern.matcher_str("aB");
    assert!(!matcher.matches());
    let mut matcher = pattern.matcher_str("Ab");
    assert!(!matcher.matches());

    // Each pattern kind three times: in Basic Latin, Latin-1 and Cyrillic; texts in upper case.
    let patterns = [
        // single
        "a",
        "\u{00e0}",
        "\u{0430}",
        // slice
        "ab",
        "\u{00e0}\u{00e1}",
        "\u{0430}\u{0431}",
        // class single
        "[a]",
        "[\u{00e0}]",
        "[\u{0430}]",
        // class range
        "[a-b]",
        "[\u{00e0}-\u{00e5}]",
        "[\u{0430}-\u{0431}]",
        // back reference
        "(a)\\1",
        "(\u{00e0})\\1",
        "(\u{0430})\\1",
    ];

    let texts = [
        "A",
        "\u{00c0}",
        "\u{0410}",
        "AB",
        "\u{00c0}\u{00c1}",
        "\u{0410}\u{0411}",
        "A",
        "\u{00c0}",
        "\u{0410}",
        "B",
        "\u{00c2}",
        "\u{0411}",
        "aA",
        "\u{00e0}\u{00c0}",
        "\u{0430}\u{0410}",
    ];

    let expected = [
        true, false, false, true, false, false, true, false, false, true, false, false, true,
        false, false,
    ];

    let flags = CASE_INSENSITIVE;
    for i in 0..patterns.len() {
        let pattern = pf(patterns[i], flags);
        let mut matcher = pattern.matcher_str(texts[i]);
        assert_eq!(matcher.matches(), expected[i], "<1> Failed at {i}");
    }

    let flags = CASE_INSENSITIVE | UNICODE_CASE;
    for i in 0..patterns.len() {
        let pattern = pf(patterns[i], flags);
        let mut matcher = pattern.matcher_str(texts[i]);
        assert!(matcher.matches(), "<2> Failed at {i}");
    }
    // UNICODE_CASE without CASE_INSENSITIVE changes nothing
    let flags = UNICODE_CASE;
    for i in 0..patterns.len() {
        let pattern = pf(patterns[i], flags);
        let mut matcher = pattern.matcher_str(texts[i]);
        assert!(!matcher.matches(), "<3> Failed at {i}");
    }

    // dotless i (U+0131) and dotted I (U+0130) against the range h-j
    let flags = UNICODE_CASE | CASE_INSENSITIVE;
    let pattern = pf("[h-j]+", flags);
    assert!(pattern.matcher_str("\u{0131}\u{0130}").matches());
}

// Java (JDK): RegExTest.appendTest
#[test]
fn append_test() {
    let pattern = p("(ab)(cd)");
    let mut matcher = pattern.matcher_str("abcd");
    let result = matcher.replace_all(&w("$2$1")).unwrap();
    assert_eq!(s(&result), "cdab");

    let s1 = "Swap all: first = 123, second = 456";
    let s2 = "Swap one: first = 123, second = 456";
    let r = "$3$2$1";
    let pattern = p("([a-z]+)( *= *)([0-9]+)");
    let mut matcher = pattern.matcher_str(s1);

    let result = matcher.replace_all(&w(r)).unwrap();
    assert_eq!(s(&result), "Swap all: 123 = first, 456 = second");

    let mut matcher = pattern.matcher_str(s2);

    if matcher.find() {
        let mut sb = Vec::new();
        matcher.append_replacement(&mut sb, &w(r)).unwrap();
        matcher.append_tail(&mut sb).unwrap();
        assert_eq!(s(&sb), "Swap one: 123 = first, second = 456");
    }

    // Supplementary character test
    let ts = to_supplementaries;
    let pattern = pu(&ts("(ab)(cd)"), 0);
    let mut matcher = pattern.matcher(ts("abcd"));
    let result = matcher.replace_all(&w("$2$1")).unwrap();
    assert_eq!(result, ts("cdab"));

    let s1 = ts("Swap all: first = 123, second = 456");
    let s2 = ts("Swap one: first = 123, second = 456");
    let r = ts("$3$2$1");
    let pattern = pu(&ts("([a-z]+)( *= *)([0-9]+)"), 0);
    let mut matcher = pattern.matcher(s1);

    let result = matcher.replace_all(&r).unwrap();
    assert_eq!(result, ts("Swap all: 123 = first, 456 = second"));

    let mut matcher = pattern.matcher(s2);

    if matcher.find() {
        let mut sb = Vec::new();
        matcher.append_replacement(&mut sb, &r).unwrap();
        matcher.append_tail(&mut sb).unwrap();
        assert_eq!(sb, ts("Swap one: 123 = first, second = 456"));
    }
}
