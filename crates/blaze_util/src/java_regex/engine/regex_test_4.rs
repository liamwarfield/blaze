//! RegExTest (JDK 25.0.2), fourth part: `splitTest` to `groupCaptureTest`.
// Java (JDK): test/jdk/java/util/regex/RegExTest.java RegExTest

use super::matcher::MatcherError;
use super::regex_test::*;
use super::{CASE_INSENSITIVE, MULTILINE, Pattern, UNICODE_CASE, UNIX_LINES};

/// The UTF-16 strings as Rust strings.
fn strs(v: &[Vec<u16>]) -> Vec<String> {
    v.iter().map(|x| s(x)).collect()
}

// Java (JDK): RegExTest.splitTest
#[test]
fn split_test() {
    let pattern = p(":");
    let result = strs(&pattern.split(&w("foo:and:boo"), 2));
    assert_eq!(result[0], "foo");
    assert_eq!(result[1], "and:boo");
    // Supplementary character test
    let pattern_x = pu(&to_supplementaries("X"), 0);
    let result = pattern_x.split(&to_supplementaries("fooXandXboo"), 2);
    assert_eq!(result[0], to_supplementaries("foo"));
    assert_eq!(result[1], to_supplementaries("andXboo"));

    // A CharBuffer holding "foo:and:boo": its chars from position to limit.
    let result = strs(&pattern.split(&w("foo:and:boo"), 0));
    assert_eq!(result[0], "foo");
    assert_eq!(result[1], "and");
    assert_eq!(result[2], "boo");

    // Supplementary character test
    let result = pattern_x.split(&to_supplementaries("fooXandXboo"), 0);
    assert_eq!(result[0], to_supplementaries("foo"));
    assert_eq!(result[1], to_supplementaries("and"));
    assert_eq!(result[2], to_supplementaries("boo"));

    let source = "0123456789";
    for limit in -2..3 {
        for x in 0..10 {
            // source.split(Integer.toString(x), limit)
            let result = strs(&p(&x.to_string()).split(&w(source), limit));
            let expected_length = if limit < 1 { 2 } else { limit as usize };

            if limit == 0 && x == 9 {
                // expected dropping of ""
                assert_eq!(result.len(), 1);
                assert_eq!(result[0], "012345678");
            } else {
                assert_eq!(result.len(), expected_length);
                if result[0] != source[0..x] {
                    assert_eq!(limit, 1);
                    assert_eq!(result[0], &source[0..10]);
                }
                if expected_length > 1 {
                    // Check segment 2
                    assert_eq!(result[1], &source[x + 1..10]);
                }
            }
        }
    }
    // Check the case for no match found
    for limit in -2..3 {
        let result = strs(&p("e").split(&w(source), limit));
        assert_eq!(result.len(), 1);
        assert_eq!(result[0], source);
    }
    // Check the case for limit == 0, source = "";
    // split() now returns 0-length for empty source "" see #6559590
    let source = "";
    let result = strs(&p("e").split(&w(source), 0));
    assert_eq!(result.len(), 1);
    assert_eq!(result[0], source);

    // Check both split() and splitAsStraem(), especially for zero-lenth
    // input and zero-lenth match cases
    let input: [[&str; 2]; 19] = [
        [" ", "Abc Efg Hij"],         // normal non-zero-match
        [" ", " Abc Efg Hij"],        // leading empty str for non-zero-match
        [" ", "Abc  Efg Hij"],        // non-zero-match in the middle
        ["(?=\\p{Lu})", "AbcEfgHij"], // no leading empty str for zero-match
        ["(?=\\p{Lu})", "AbcEfg"],
        ["(?=\\p{Lu})", "Abc"],
        [" ", ""], // zero-length input
        [".*", ""],
        // some tests from PatternStreamTest.java
        ["4", "awgqwefg1fefw4vssv1vvv1"],
        [
            "\u{00a3}a",
            "afbfq\u{00a3}abgwgb\u{00a3}awngnwggw\u{00a3}a\u{00a3}ahjrnhneerh",
        ],
        ["1", "awgqwefg1fefw4vssv1vvv1"],
        [
            "1",
            "a\u{4eba}fg1fefw\u{4eba}4\u{9f9c}vssv\u{9f9c}1v\u{672c}\u{672c}vv",
        ],
        ["\u{56da}", "1\u{56da}23\u{56da}456\u{56da}7890"],
        [
            "\u{56da}",
            "1\u{56da}23\u{9f9c}\u{672c}\u{672c}\u{56da}456\u{56da}\u{9f9c}\u{672c}7890",
        ],
        ["\u{56da}", ""],
        ["[ \t,:.]", "This is,testing: with\tdifferent separators."], // multiple septs
        ["o", "boo:and:foo"],
        ["o", "booooo:and:fooooo"],
        ["o", "fooooo:"],
    ];

    let expected: [&[&str]; 19] = [
        &["Abc", "Efg", "Hij"],
        &["", "Abc", "Efg", "Hij"],
        &["Abc", "", "Efg", "Hij"],
        &["Abc", "Efg", "Hij"],
        &["Abc", "Efg"],
        &["Abc"],
        &[""],
        &[""],
        &["awgqwefg1fefw", "vssv1vvv1"],
        &["afbfq", "bgwgb", "wngnwggw", "", "hjrnhneerh"],
        &["awgqwefg", "fefw4vssv", "vvv"],
        &[
            "a\u{4eba}fg",
            "fefw\u{4eba}4\u{9f9c}vssv\u{9f9c}",
            "v\u{672c}\u{672c}vv",
        ],
        &["1", "23", "456", "7890"],
        &[
            "1",
            "23\u{9f9c}\u{672c}\u{672c}",
            "456",
            "\u{9f9c}\u{672c}7890",
        ],
        &[""],
        &[
            "This",
            "is",
            "testing",
            "",
            "with",
            "different",
            "separators",
        ],
        &["b", "", ":and:f"],
        &["b", "", "", "", "", ":and:f"],
        &["f", "", "", "", "", ":"],
    ];
    for i in 0..input.len() {
        let pattern = p(input[i][0]);
        assert_eq!(
            strs(&pattern.split(&w(input[i][1]), 0)),
            expected[i],
            "split {i}"
        );
        // splitAsStream() return empty resulting array for zero-length input for now
        assert!(
            !(!input[i][1].is_empty()
                && strs(&pattern.split_as_stream(&w(input[i][1]))) != expected[i]),
            "splitAsStream {i}"
        );
    }
}

// Java (JDK): RegExTest.negationTest
#[test]
fn negation_test() {
    for regex in ["[\\[@^]+", "[@\\[^]+", "[@\\[^@]+"] {
        let pattern = p(regex);
        let mut matcher = pattern.matcher_str("@@@@[[[[^^^^");
        assert!(matcher.find());
        assert_eq!(group(&matcher), "@@@@[[[[^^^^");
    }
    let pattern = p("\\)");
    let mut matcher = pattern.matcher_str("xxx)xxx");
    assert!(matcher.find());
}

// Java (JDK): RegExTest.ampersandTest
#[test]
fn ampersand_test() {
    check_p(&p("[&@]+"), "@@@@&&&&", true);
    check_p(&p("[@&]+"), "@@@@&&&&", true);
    check_p(&p("[@\\&]+"), "@@@@&&&&", true);
}

// Java (JDK): RegExTest.octalTest
#[test]
fn octal_test() {
    for (regex, input) in [
        ("\\u0007", "\u{0007}"),
        ("\\07", "\u{0007}"),
        ("\\007", "\u{0007}"),
        ("\\0007", "\u{0007}"),
        ("\\040", "\u{0020}"),
        ("\\0403", "\u{0020}3"),
        ("\\0103", "\u{0043}"),
    ] {
        let pattern = p(regex);
        let mut matcher = pattern.matcher_str(input);
        assert!(matcher.matches(), "{regex}");
    }
}

// Java (JDK): RegExTest.longPatternTest
#[test]
fn long_pattern_test() {
    p("a 32-character-long pattern xxxx");
    p("a 33-character-long pattern xxxxx");
    p("a thirty four character long regex");
    let pattern_to_be: String = (0..100).map(|i| (97 + i % 26) as u8 as char).collect();
    p(&pattern_to_be);

    // Supplementary character test
    pu(&to_supplementaries("a 32-character-long pattern xxxx"), 0);
    pu(&to_supplementaries("a 33-character-long pattern xxxxx"), 0);
    pu(&to_supplementaries("a thirty four character long regex"), 0);
    let pattern_to_be: String = (0..100)
        .map(|i| char::from_u32(0x10000 + 97 + i % 26).unwrap())
        .collect();
    p(&pattern_to_be);
}

// Java (JDK): RegExTest.group0Test
#[test]
fn group0_test() {
    let pattern = p("(tes)ting");
    let mut matcher = pattern.matcher_str("testing");
    check_m(&mut matcher, "testing");

    matcher.reset_input(w("testing"));
    assert!(matcher.looking_at());
    assert_eq!(group(&matcher), "testing");

    matcher.reset_input(w("testing"));
    assert!(matcher.matches());
    assert_eq!(group(&matcher), "testing");

    let pattern = p("(tes)ting");
    let mut matcher = pattern.matcher_str("testing");
    assert!(matcher.looking_at());
    assert_eq!(group(&matcher), "testing");

    let pattern = p("^(tes)ting");
    let mut matcher = pattern.matcher_str("testing");
    assert!(matcher.matches());
    assert_eq!(group(&matcher), "testing");

    // Supplementary character test
    let ts = to_supplementaries;
    let pattern = pu(&ts("(tes)ting"), 0);
    let mut matcher = pattern.matcher(ts("testing"));
    matcher.find();
    assert_eq!(matcher.group(0).unwrap().unwrap(), ts("testing"));

    matcher.reset_input(ts("testing"));
    assert!(matcher.looking_at());
    assert_eq!(matcher.group(0).unwrap().unwrap(), ts("testing"));

    matcher.reset_input(ts("testing"));
    assert!(matcher.matches());
    assert_eq!(matcher.group(0).unwrap().unwrap(), ts("testing"));

    let pattern = pu(&ts("(tes)ting"), 0);
    let mut matcher = pattern.matcher(ts("testing"));
    assert!(matcher.looking_at());
    assert_eq!(matcher.group(0).unwrap().unwrap(), ts("testing"));

    let pattern = pu(&ts("^(tes)ting"), 0);
    let mut matcher = pattern.matcher(ts("testing"));
    assert!(matcher.matches());
    assert_eq!(matcher.group(0).unwrap().unwrap(), ts("testing"));
}

// Java (JDK): RegExTest.findIntTest
#[test]
fn find_int_test() {
    let p1 = p("blah");
    let mut m = p1.matcher_str("zzzzblahzzzzzblah");
    assert!(m.find_from(2));

    let p2 = p("$");
    let mut m2 = p2.matcher_str("1234567890");
    assert!(m2.find_from(10));
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| m2.find_from(11)));
    assert!(r.is_err(), "find(11) throws IndexOutOfBoundsException");

    // Supplementary character test
    let p3 = pu(&to_supplementaries("blah"), 0);
    let mut m = p3.matcher(to_supplementaries("zzzzblahzzzzzblah"));
    assert!(m.find_from(2));
}

// Java (JDK): RegExTest.emptyPatternTest
#[test]
fn empty_pattern_test() {
    let p1 = p("");
    let mut m = p1.matcher_str("foo");

    // Should find empty pattern at beginning of input
    assert!(m.find());
    assert_eq!(m.start().unwrap(), 0);

    // Should not match entire input if input is not empty
    m.reset();
    assert!(!m.matches());
    assert!(matches!(m.start_of(0), Err(MatcherError::IllegalState(_))));

    // Should match entire input if input is empty
    m.reset_input(w(""));
    assert!(m.matches());

    assert!(Pattern::matches_static("", &w("")).unwrap());
    assert!(!Pattern::matches_static("", &w("foo")).unwrap());
}

// Java (JDK): RegExTest.charClassTest
#[test]
fn char_class_test() {
    check_p(&p("blah[ab]]blech"), "blahb]blech", true);
    check_p(&p("[abc[def]]"), "b", true);

    // Supplementary character tests
    let pattern = pu(&to_supplementaries("blah[ab]]blech"), 0);
    assert!(pattern.matcher(to_supplementaries("blahb]blech")).find());
    let pattern = pu(&to_supplementaries("[abc[def]]"), 0);
    assert!(pattern.matcher(to_supplementaries("b")).find());

    // u00ff when UNICODE_CASE
    let pattern = pf("[ab\u{00ff}cd]", CASE_INSENSITIVE | UNICODE_CASE);
    check_p(&pattern, "ab\u{00ff}cd", true);
    check_p(&pattern, "Ab\u{0178}Cd", true);

    // u00b5 when UNICODE_CASE
    let pattern = pf("[ab\u{00b5}cd]", CASE_INSENSITIVE | UNICODE_CASE);
    check_p(&pattern, "ab\u{00b5}cd", true);
    check_p(&pattern, "Ab\u{039c}Cd", true);

    // Special cases
    //  (1)LatinSmallLetterLongS u+017f
    //  (2)LatinSmallLetterDotlessI u+0131
    //  (3)LatineCapitalLetterIWithDotAbove u+0130
    //  (4)KelvinSign u+212a
    //  (5)AngstromSign u+212b
    let flags = UNICODE_CASE | CASE_INSENSITIVE;
    let pattern = pf("[sik\u{00c5}]+", flags);
    assert!(
        pattern
            .matcher_str("\u{017f}\u{0130}\u{0131}\u{212a}\u{212b}")
            .matches()
    );
}

// Java (JDK): RegExTest.caretTest
#[test]
fn caret_test() {
    let pattern = p("\\w*");
    let mut matcher = pattern.matcher_str("a#bc#def##g");
    for g in ["a", "", "bc", "", "def", "", "", "g", ""] {
        check_m(&mut matcher, g);
    }
    assert!(!matcher.find());

    let pattern = p("^\\w*");
    let mut matcher = pattern.matcher_str("a#bc#def##g");
    check_m(&mut matcher, "a");
    assert!(!matcher.find());

    let pattern = p("\\w");
    let mut matcher = pattern.matcher_str("abc##x");
    for g in ["a", "b", "c", "x"] {
        check_m(&mut matcher, g);
    }
    assert!(!matcher.find());

    let pattern = p("^\\w");
    let mut matcher = pattern.matcher_str("abc##x");
    check_m(&mut matcher, "a");
    assert!(!matcher.find());

    let pattern = p("\\A\\p{Alpha}{3}");
    let mut matcher = pattern.matcher_str("abcdef-ghi\njklmno");
    check_m(&mut matcher, "abc");
    assert!(!matcher.find());

    let pattern = pf("^\\p{Alpha}{3}", MULTILINE);
    let mut matcher = pattern.matcher_str("abcdef-ghi\njklmno");
    check_m(&mut matcher, "abc");
    check_m(&mut matcher, "jkl");
    assert!(!matcher.find());

    let pattern = pf("^", MULTILINE);
    let mut matcher = pattern.matcher_str("this is some text");
    let result = matcher.replace_all(&w("X")).unwrap();
    assert_eq!(s(&result), "Xthis is some text");

    let pattern = p("^");
    let mut matcher = pattern.matcher_str("this is some text");
    let result = matcher.replace_all(&w("X")).unwrap();
    assert_eq!(s(&result), "Xthis is some text");

    let pattern = pf("^", MULTILINE | UNIX_LINES);
    let mut matcher = pattern.matcher_str("this is some text\n");
    let result = matcher.replace_all(&w("X")).unwrap();
    assert_eq!(s(&result), "Xthis is some text\n");
}

// Java (JDK): RegExTest.groupCaptureTest
#[test]
fn group_capture_test() {
    let ioobe = |regex: Vec<u16>, input: Vec<u16>| {
        let pattern = pu(&regex, 0);
        let mut matcher = pattern.matcher(input);
        matcher.find();
        assert!(matches!(
            matcher.group(1),
            Err(MatcherError::IndexOutOfBounds(_))
        ));
    };
    // Independent group
    ioobe(w("x+(?>y+)z+"), w("xxxyyyzzz"));
    // Pure group
    ioobe(w("x+(?:y+)z+"), w("xxxyyyzzz"));

    // Supplementary character tests
    // Independent group
    ioobe(
        to_supplementaries("x+(?>y+)z+"),
        to_supplementaries("xxxyyyzzz"),
    );
    // Pure group
    ioobe(
        to_supplementaries("x+(?:y+)z+"),
        to_supplementaries("xxxyyyzzz"),
    );
}
