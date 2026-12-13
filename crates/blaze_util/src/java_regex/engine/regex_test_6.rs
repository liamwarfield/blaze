//! RegExTest (JDK 25.0.2), sixth part: `ceTest` to `stringBufferSubstituteGroupsThreeMatches`.
// Java (JDK): test/jdk/java/util/regex/RegExTest.java RegExTest

use super::CANON_EQ;
use super::matcher::MatcherError;
use super::regex_test::*;

// Java (JDK): RegExTest.ceTest
#[test]
fn ce_test() {
    // Decomposed char outside char classes
    let p1 = pf("testa\u{030a}", CANON_EQ);
    let mut m = p1.matcher_str("test\u{00e5}");
    assert!(m.matches());

    m.reset_input(w("testa\u{030a}"));
    assert!(m.matches());

    // Composed char outside char classes
    let p2 = pf("test\u{00e5}", CANON_EQ);
    let mut m = p2.matcher_str("test\u{00e5}");
    assert!(m.matches());

    m.reset_input(w("testa\u{030a}"));
    assert!(m.find());

    // Decomposed char inside a char class
    let p3 = pf("test[abca\u{030a}]", CANON_EQ);
    let mut m = p3.matcher_str("test\u{00e5}");
    assert!(m.find());

    m.reset_input(w("testa\u{030a}"));
    assert!(m.find());

    // Composed char inside a char class
    let p4 = pf("test[abc\u{00e5}def\u{00e0}]", CANON_EQ);
    let mut m = p4.matcher_str("test\u{00e5}");
    assert!(m.find());

    m.reset_input(w("testa\u{0300}"));
    assert!(m.find());

    m.reset_input(w("testa\u{030a}"));
    assert!(m.find());

    // Marks that cannot legally change order and be equivalent
    let p5 = pf("testa\u{0308}\u{0300}", CANON_EQ);
    check_p(&p5, "testa\u{0308}\u{0300}", true);
    check_p(&p5, "testa\u{0300}\u{0308}", false);

    // Marks that can legally change order and be equivalent
    let p6 = pf("testa\u{0308}\u{0323}", CANON_EQ);
    check_p(&p6, "testa\u{0308}\u{0323}", true);
    check_p(&p6, "testa\u{0323}\u{0308}", true);

    // Test all equivalences of the sequence ạ̈̀
    let p7 = pf("testa\u{0308}\u{0323}\u{0300}", CANON_EQ);
    check_p(&p7, "testa\u{0308}\u{0323}\u{0300}", true);
    check_p(&p7, "testa\u{0323}\u{0308}\u{0300}", true);
    check_p(&p7, "testa\u{0308}\u{0300}\u{0323}", true);
    check_p(&p7, "test\u{00e4}\u{0323}\u{0300}", true);
    check_p(&p7, "test\u{00e4}\u{0300}\u{0323}", true);

    let data: &[(&str, &str, &str, bool)] = &[
        // JDK-4867170
        ("[\u{1f80}-\u{1f82}]", "ab\u{1f80}cd", "f", true),
        ("[\u{1f80}-\u{1f82}]", "ab\u{1f81}cd", "f", true),
        ("[\u{1f80}-\u{1f82}]", "ab\u{1f82}cd", "f", true),
        (
            "[\u{1f80}-\u{1f82}]",
            "ab\u{03b1}\u{0314}\u{0345}cd",
            "f",
            true,
        ),
        (
            "[\u{1f80}-\u{1f82}]",
            "ab\u{03b1}\u{0345}\u{0314}cd",
            "f",
            true,
        ),
        ("[\u{1f80}-\u{1f82}]", "ab\u{1f01}\u{0345}cd", "f", true),
        ("[\u{1f80}-\u{1f82}]", "ab\u{1f00}\u{0345}cd", "f", true),
        ("\\p{IsGreek}", "ab\u{1f80}cd", "f", true),
        ("\\p{IsGreek}", "ab\u{1f81}cd", "f", true),
        ("\\p{IsGreek}", "ab\u{1f82}cd", "f", true),
        ("\\p{IsGreek}", "ab\u{03b1}\u{0314}\u{0345}cd", "f", true),
        ("\\p{IsGreek}", "ab\u{1f01}\u{0345}cd", "f", true),
        // backtracking, force to match "ᾀ", instead of ᾂ"
        (
            "ab\\p{IsGreek}\u{0300}cd",
            "ab\u{03b1}\u{0313}\u{0345}\u{0300}cd",
            "m",
            true,
        ),
        ("[\\p{IsGreek}]", "\u{03b1}\u{0314}\u{0345}", "m", true),
        ("\\p{IsGreek}", "\u{03b1}\u{0314}\u{0345}", "m", true),
        ("[^\u{1f80}-\u{1f82}]", "\u{1f81}", "m", false),
        (
            "[^\u{1f80}-\u{1f82}]",
            "\u{03b1}\u{0314}\u{0345}",
            "m",
            false,
        ),
        ("[^\u{1f01}\u{0345}]", "\u{1f81}", "f", false),
        ("[^\u{1f81}]+", "\u{1f80}\u{1f82}", "f", true),
        ("[\u{1f80}]", "ab\u{1f80}cd", "f", true),
        ("\u{1f80}", "ab\u{1f80}cd", "f", true),
        ("\u{1f00}\u{0345}\u{0300}", "\u{1f82}", "m", true),
        ("\u{1f80}", "-\u{1f00}\u{0345}\u{0300}-", "f", true),
        ("\u{1f82}", "\u{1f00}\u{0345}\u{0300}", "m", true),
        ("\u{1f82}", "\u{1f80}\u{0300}", "m", true),
        // JDK-7080302       # compile failed
        (
            "a(\u{0041}\u{0301}\u{0328})",
            "a\u{0041}\u{0301}\u{0328}",
            "m",
            true,
        ),
        // JDK-6728861, same cause as above one
        ("\u{00e9}\u{00e9}n", "e\u{0301}e\u{0301}n", "m", true),
        // JDK-6995635
        ("(\u{00e9})", "e\u{0301}", "m", true),
        // JDK-6736245
        // intereting special case, nfc(u2add+u0338) -> u2add+u0338) NOT u2adc
        ("\u{2ADC}", "\u{2ADC}", "m", true),         // NFC
        ("\u{2ADC}", "\u{2ADD}\u{0338}", "m", true), // NFD
        //  4916384.
        // Decomposed hangul (jamos) works inside clazz
        ("[\u{1100}\u{1161}]", "\u{1100}\u{1161}", "m", true),
        ("[\u{1100}\u{1161}]", "\u{ac00}", "m", true),
        ("[\u{ac00}]", "\u{1100}\u{1161}", "m", true),
        ("[\u{ac00}]", "\u{ac00}", "m", true),
        // Decomposed hangul (jamos)
        ("\u{1100}\u{1161}", "\u{1100}\u{1161}", "m", true),
        ("\u{1100}\u{1161}", "\u{ac00}", "m", true),
        // Composed hangul
        ("\u{ac00}", "\u{1100}\u{1161}", "m", true),
        ("\u{ac00}", "\u{ac00}", "m", true),
        // Need a NFDSlice to nfd the source to solve this issue (see the Java test)
        (
            "test\u{1d1bc}\u{1d16f}",
            "test\u{1d1bc}\u{1d16f}",
            "m",
            true,
        ),
        ("test\u{1d1c0}", "test\u{1d1c0}", "m", true),
    ];

    let mut failures = Vec::new();
    for &(pn, tt, mode, expected) in data {
        let is_find = mode == "f";
        let pattern = pf(pn, CANON_EQ);
        let ret = if is_find {
            pattern.matcher_str(tt).find()
        } else {
            pattern.matcher_str(tt).matches()
        };
        if ret != expected {
            failures.push(format!(
                "pn: {pn:?}\ntt: {tt:?}\nexpected: {expected}\nret: {ret}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

// Java (JDK): RegExTest.globalSubstitute
#[test]
fn global_substitute() {
    for ts in [w as fn(&str) -> Vec<u16>, to_supplementaries] {
        // Global substitution with a literal
        let p1 = pu(&ts("(ab)(c*)"), 0);
        let mut m = p1.matcher(ts("abccczzzabcczzzabccc"));
        assert_eq!(
            m.replace_all(&ts("test")).unwrap(),
            ts("testzzztestzzztest")
        );

        m.reset_input(ts("zzzabccczzzabcczzzabccczzz"));
        assert_eq!(
            m.replace_all(&ts("test")).unwrap(),
            ts("zzztestzzztestzzztestzzz")
        );

        // Global substitution with groups
        m.reset_input(ts("zzzabccczzzabcczzzabccczzz"));
        let result = m.replace_all(&w("$1")).unwrap();
        assert_eq!(result, ts("zzzabzzzabzzzabzzz"));
    }
}

/// `appendReplacement` before any match throws IllegalStateException.
fn append_before_match_fails(m: &mut super::matcher::Matcher<'_>, replacement: &str) {
    let mut result = Vec::new();
    assert!(matches!(
        m.append_replacement(&mut result, &w(replacement)),
        Err(MatcherError::IllegalState(_))
    ));
}

// Java (JDK): RegExTest.stringBufferSubstituteLiteral
#[test]
fn string_buffer_substitute_literal() {
    // SB substitution with literal
    let blah = "zzzblahzzz";
    let p = p("blah");
    let mut m = p.matcher_str(blah);
    let mut result = Vec::new();
    append_before_match_fails(&mut m, "blech");
    m.find();
    m.append_replacement(&mut result, &w("blech")).unwrap();
    assert_eq!(s(&result), "zzzblech");

    m.append_tail(&mut result).unwrap();
    assert_eq!(s(&result), "zzzblechzzz");
}

// Java (JDK): RegExTest.stringBufferSubtituteWithGroups
#[test]
fn string_buffer_subtitute_with_groups() {
    // SB substitution with groups
    let blah = "zzzabcdzzz";
    let p = p("(ab)(cd)*");
    let mut m = p.matcher_str(blah);
    let mut result = Vec::new();
    append_before_match_fails(&mut m, "$1");
    m.find();
    m.append_replacement(&mut result, &w("$1")).unwrap();
    assert_eq!(s(&result), "zzzab");

    m.append_tail(&mut result).unwrap();
    assert_eq!(s(&result), "zzzabzzz");
}

// Java (JDK): RegExTest.stringBufferThreeSubstitution
#[test]
fn string_buffer_three_substitution() {
    // SB substitution with 3 groups
    let blah = "zzzabcdcdefzzz";
    let p = p("(ab)(cd)*(ef)");
    let mut m = p.matcher_str(blah);
    let mut result = Vec::new();
    append_before_match_fails(&mut m, "$1w$2w$3");
    m.find();
    m.append_replacement(&mut result, &w("$1w$2w$3")).unwrap();
    assert_eq!(s(&result), "zzzabwcdwef");

    m.append_tail(&mut result).unwrap();
    assert_eq!(s(&result), "zzzabwcdwefzzz");
}

// Java (JDK): RegExTest.stringBufferSubstituteGroupsThreeMatches
#[test]
fn string_buffer_substitute_groups_three_matches() {
    // SB substitution with groups and three matches
    // skipping middle match
    let blah = "zzzabcdzzzabcddzzzabcdzzz";
    let p = p("(ab)(cd*)");
    let mut m = p.matcher_str(blah);
    let mut result = Vec::new();
    append_before_match_fails(&mut m, "$1");
    m.find();
    m.append_replacement(&mut result, &w("$1")).unwrap();
    assert_eq!(s(&result), "zzzab");

    m.find();
    m.find();
    m.append_replacement(&mut result, &w("$2")).unwrap();
    assert_eq!(s(&result), "zzzabzzzabcddzzzcd");

    m.append_tail(&mut result).unwrap();
    assert_eq!(s(&result), "zzzabzzzabcddzzzcdzzz");
}
