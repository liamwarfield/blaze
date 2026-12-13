//! RegExTest (JDK 25.0.2), fifth part: `backRefTest` to `patternMatchesTest`.
// Java (JDK): test/jdk/java/util/regex/RegExTest.java RegExTest

use super::MULTILINE;
use super::regex_test::*;
use super::regex_test_2::{cat, check_pu};

/// `check(Pattern.compile(regex), input, expected)` over UTF-16 strings.
fn chk(regex: &[u16], input: &[u16], expected: bool) {
    check_pu(&pu(regex, 0), input, expected);
}

// Java (JDK): RegExTest.backRefTest
#[test]
fn back_ref_test() {
    back_ref_cases("");
}

// Java (JDK): RegExTest.ciBackRefTest
#[test]
fn ci_back_ref_test() {
    back_ref_cases("(?i)");
}

/// The cases of `backRefTest`, and of `ciBackRefTest` with the prefix `(?i)`.
fn back_ref_cases(prefix: &str) {
    let r = |regex: &str| w(&format!("{prefix}{regex}"));
    chk(&r("(a*)bc\\1"), &w("zzzaabcazzz"), true);
    chk(&r("(a*)bc\\1"), &w("zzzaabcaazzz"), true);
    chk(&r("(abc)(def)\\1"), &w("abcdefabc"), true);
    chk(&r("(abc)(def)\\3"), &w("abcdefabc"), false);

    for i in 1..10 {
        // Make sure backref 1-9 are always accepted
        // and fail to match if the target group does not exit
        chk(&r(&format!("abcdef\\{i}")), &w("abcdef"), false);
    }

    let p1 = r("(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)\\11");
    chk(&p1, &w("abcdefghija"), false);
    chk(&p1, &w("abcdefghija1"), true);

    chk(
        &r("(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)\\11"),
        &w("abcdefghijkk"),
        true,
    );

    chk(&r("(a)bcdefghij\\11"), &w("abcdefghija1"), true);

    // Supplementary character tests
    let ts = to_supplementaries;
    let r = |regex: &str| cat(&w(prefix), &ts(regex));
    chk(&r("(a*)bc\\1"), &ts("zzzaabcazzz"), true);
    chk(&r("(a*)bc\\1"), &ts("zzzaabcaazzz"), true);
    chk(&r("(abc)(def)\\1"), &ts("abcdefabc"), true);
    chk(&r("(abc)(def)\\3"), &ts("abcdefabc"), false);

    let p2 = r("(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)\\11");
    chk(&p2, &ts("abcdefghija"), false);
    chk(&p2, &ts("abcdefghija1"), true);

    chk(
        &r("(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(k)\\11"),
        &ts("abcdefghijkk"),
        true,
    );
}

// Java (JDK): RegExTest.anchorTest
#[test]
fn anchor_test() {
    for ts in [w as fn(&str) -> Vec<u16>, to_supplementaries] {
        let p1 = pf("^.*$", MULTILINE);
        let mut m = p1.matcher(ts("blah1\r\nblah2"));
        m.find();
        m.find();
        assert_eq!(m.group(0).unwrap().unwrap(), ts("blah2"));

        m.reset_input(ts("blah1\n\rblah2"));
        m.find();
        m.find();
        m.find();
        assert_eq!(m.group(0).unwrap().unwrap(), ts("blah2"));

        // Test behavior of $ with \r\n at end of input
        let p2 = p(".+$");
        let mut m = p2.matcher(ts("blah1\r\n"));
        assert!(m.find());
        assert_eq!(m.group(0).unwrap().unwrap(), ts("blah1"));
        assert!(!m.find());

        // Test behavior of $ with \r\n at end of input in multiline
        let p3 = pf(".+$", MULTILINE);
        let mut m = p3.matcher(ts("blah1\r\n"));
        assert!(m.find());
        assert!(!m.find());

        // Test for $ recognition of \u0085 for bug 4527731
        let mut m = p3.matcher(ts("blah1\u{0085}"));
        assert!(m.find());
    }
}

// Java (JDK): RegExTest.lookingAtTest
#[test]
fn looking_at_test() {
    for ts in [w as fn(&str) -> Vec<u16>, to_supplementaries] {
        let p1 = pu(&ts("(ab)(c*)"), 0);
        let mut m = p1.matcher(ts("abccczzzabcczzzabccc"));
        assert!(m.looking_at());
        // m.group() is m.group(0)
        assert!(m.group(0).unwrap().is_some());

        let mut m = p1.matcher(ts("zzzabccczzzabcczzzabccczzz"));
        assert!(!m.looking_at());
    }
}

// Java (JDK): RegExTest.matchesTest
#[test]
fn matches_test() {
    for ts in [w as fn(&str) -> Vec<u16>, to_supplementaries] {
        // matches()
        let p1 = pu(&ts("ulb(c*)"), 0);
        let mut m = p1.matcher(ts("ulbcccccc"));
        assert!(m.matches());

        // find() but not matches()
        m.reset_input(ts("zzzulbcccccc"));
        assert!(!m.matches());

        // lookingAt() but not matches()
        m.reset_input(ts("ulbccccccdef"));
        assert!(!m.matches());

        // matches()
        let p2 = pu(&ts("a|ad"), 0);
        let mut m = p2.matcher(ts("ad"));
        assert!(m.matches());
    }
}

/// `Pattern.matches(regex, input)` of UTF-16 strings.
fn pattern_matches(regex: &[u16], input: &[u16]) -> bool {
    pu(regex, 0).matcher(input.to_vec()).matches()
}

// Java (JDK): RegExTest.patternMatchesTest
#[test]
fn pattern_matches_test() {
    let ts = to_supplementaries;
    // The test runs its supplementary cases twice.
    for _ in 0..2 {
        // matches()
        assert!(pattern_matches(&ts("ulb(c*)"), &ts("ulbcccccc")));
        // find() but not matches()
        assert!(!pattern_matches(&ts("ulb(c*)"), &ts("zzzulbcccccc")));
        // lookingAt() but not matches()
        assert!(!pattern_matches(&ts("ulb(c*)"), &ts("ulbccccccdef")));
    }
}
