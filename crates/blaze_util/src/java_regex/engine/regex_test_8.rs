//! RegExTest (JDK 25.0.2), eighth part: `slice`, `namedGroupCaptureTest`,
//! `nonBmpClassComplementTest`, `unicodePropertiesTest`, `unicodeHexNotationTest`.
// Java (JDK): test/jdk/java/util/regex/RegExTest.java RegExTest

use super::super::java_char::{self as ch, UnicodeBlock, UnicodeScript};
use super::matcher::MatcherError;
use super::regex_test::*;
use super::regex_test_2::{JavaRandom, cat, check_pu};
use super::{Pattern, UNICODE_CASE};

/// `sb.append(Character.toChars(cp))` / `sb.append((char) cp)`.
fn push_code_point(sb: &mut Vec<u16>, cp: i32) {
    if cp >= 0x10000 {
        let v = cp - 0x10000;
        sb.push((0xD800 + (v >> 10)) as u16);
        sb.push((0xDC00 + (v & 0x3FF)) as u16);
    } else {
        sb.push(cp as u16);
    }
}

/// A random letter or digit below `max_character` (`generator.nextInt(maxCharacter)` until
/// `Character.isLetterOrDigit`).
fn random_letter_or_digit(generator: &mut JavaRandom, max_character: i32) -> i32 {
    let mut random_char = 0;
    while !ch::is_letter_or_digit(random_char) {
        random_char = generator.next_int_bound(max_character);
    }
    random_char
}

// Java (JDK): RegExTest.doSlice
fn do_slice(generator: &mut JavaRandom, max_character: i32) {
    for _ in 0..100 {
        // Create a short pattern to search for
        let pattern_length = generator.next_int_bound(7) + 4;
        let mut pattern = Vec::new();
        for _ in 0..pattern_length {
            let c = random_letter_or_digit(generator, max_character);
            push_code_point(&mut pattern, c);
        }
        let p = pu(&pattern, UNICODE_CASE);

        // Create a buffer with random chars that does not match the sample
        let mut m = p.matcher(Vec::new());
        let mut s = loop {
            let mut s = Vec::new();
            for _ in 0..100 {
                let c = random_letter_or_digit(generator, max_character);
                push_code_point(&mut s, c);
            }
            m.reset_input(s.clone());
            if !m.find() {
                break s;
            }
        };

        // Insert the pattern at a random spot
        let mut insert_index = generator.next_int_bound(99) as usize;
        if (0xDC00..=0xDFFF).contains(&s[insert_index]) {
            insert_index += 1;
        }
        s.splice(insert_index..insert_index, pattern.iter().copied());

        // Make sure that the pattern is found
        m.reset_input(s);
        assert!(m.find());

        // Make sure that the match text is the pattern
        assert_eq!(m.group(0).unwrap().unwrap(), pattern);

        // Make sure match occured at insertion point
        assert_eq!(m.start().unwrap(), insert_index as i32);
    }
}

// Java (JDK): RegExTest.slice
#[test]
fn slice() {
    let mut generator = JavaRandom::new(0x5EED_0004);
    do_slice(&mut generator, 0xFFFF);
    do_slice(&mut generator, 0x10FFFF);
}

/// `checkReplaceFirst` / `checkReplaceAll` over UTF-16 strings.
fn replace_u(regex: &[u16], s: &[u16], r: &str, expected: &[u16], all: bool) {
    let p = pu(regex, 0);
    let mut m = p.matcher(s.to_vec());
    let result = if all {
        m.replace_all(&w(r)).unwrap()
    } else {
        m.replace_first(&w(r)).unwrap()
    };
    assert_eq!(result, expected, "{:?}", self::s(regex));
}

// Java (JDK): RegExTest.namedGroupCaptureTest
#[test]
fn named_group_capture_test() {
    check_named(&p("x+(?<gname>y+)z+"), "xxxyyyzzz", "gname", "yyy");
    check_named(&p("x+(?<gname8>y+)z+"), "xxxyyyzzz", "gname8", "yyy");

    // backref
    check_p(&p("(a*)bc\\1"), "zzzaabcazzz", true); // found "abca"
    check_p(&p("(?<gname>a*)bc\\k<gname>"), "zzzaabcaazzz", true);
    check_p(&p("(?<gname>abc)(def)\\k<gname>"), "abcdefabc", true);
    check_p(
        &p("(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)(?<gname>k)\\k<gname>"),
        "abcdefghijkk",
        true,
    );

    // Supplementary character tests
    let ts = to_supplementaries;
    let gname = |middle: &str| cat(&cat(&w("(?<gname>"), &ts(middle)), &w("\\k<gname>"));
    check_pu(&pu(&gname("a*)bc"), 0), &ts("zzzaabcazzz"), true);
    check_pu(&pu(&gname("a*)bc"), 0), &ts("zzzaabcaazzz"), true);
    check_pu(&pu(&gname("abc)(def)"), 0), &ts("abcdefabc"), true);
    let r = cat(
        &cat(&ts("(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)"), &w("(?<gname>")),
        &cat(&ts("k)"), &w("\\k<gname>")),
    );
    check_pu(&pu(&r, 0), &ts("abcdefghijkk"), true);

    check_named(
        &p("x+(?<gname>y+)z+\\k<gname>"),
        "xxxyyyzzzyyy",
        "gname",
        "yyy",
    );

    // replaceFirst/All
    check_replace_first(
        "(?<gn>ab)(c*)",
        "abccczzzabcczzzabccc",
        "${gn}",
        "abzzzabcczzzabccc",
    );
    check_replace_all(
        "(?<gn>ab)(c*)",
        "abccczzzabcczzzabccc",
        "${gn}",
        "abzzzabzzzab",
    );
    check_replace_first(
        "(?<gn>ab)(c*)",
        "zzzabccczzzabcczzzabccczzz",
        "${gn}",
        "zzzabzzzabcczzzabccczzz",
    );
    check_replace_all(
        "(?<gn>ab)(c*)",
        "zzzabccczzzabcczzzabccczzz",
        "${gn}",
        "zzzabzzzabzzzabzzz",
    );
    check_replace_first(
        "(?<gn1>ab)(?<gn2>c*)",
        "zzzabccczzzabcczzzabccczzz",
        "${gn2}",
        "zzzccczzzabcczzzabccczzz",
    );
    check_replace_all(
        "(?<gn1>ab)(?<gn2>c*)",
        "zzzabccczzzabcczzzabccczzz",
        "${gn2}",
        "zzzccczzzcczzzccczzz",
    );

    // toSupplementaries("(ab)(c*)"));
    let r = cat(
        &cat(&w("(?<gn1>"), &ts("ab")),
        &cat(&cat(&w(")(?<gn2>"), &ts("c")), &w("*)")),
    );
    replace_u(
        &r,
        &ts("abccczzzabcczzzabccc"),
        "${gn1}",
        &ts("abzzzabcczzzabccc"),
        false,
    );
    replace_u(
        &r,
        &ts("abccczzzabcczzzabccc"),
        "${gn1}",
        &ts("abzzzabzzzab"),
        true,
    );
    replace_u(
        &r,
        &ts("abccczzzabcczzzabccc"),
        "${gn2}",
        &ts("ccczzzabcczzzabccc"),
        false,
    );
    replace_u(
        &r,
        &ts("abccczzzabcczzzabccc"),
        "${gn2}",
        &ts("ccczzzcczzzccc"),
        true,
    );

    check_replace_first(
        "(?<dog>Dog)AndCat",
        "zzzDogAndCatzzzDogAndCatzzz",
        "${dog}",
        "zzzDogzzzDogAndCatzzz",
    );
    check_replace_all(
        "(?<dog>Dog)AndCat",
        "zzzDogAndCatzzzDogAndCatzzz",
        "${dog}",
        "zzzDogzzzDogzzz",
    );

    // backref in Matcher & String
    check_replace_first("cd(?<gn>ef)gh", "abcdefghij", "${gn}", "abefij");
    check_replace_all("(?<gn>[a-e])b", "abbbcbdbefgh", "${gn}", "abcdefgh");

    // negative
    check_expected_fail("(?<groupnamehasnoascii.in>abc)(def)");
    check_expected_fail("(?<groupnamehasnoascii_in>abc)(def)");
    check_expected_fail("(?<6groupnamestartswithdigit>abc)(def)");
    check_expected_fail("(?<gname>abc)(def)\\k<gnameX>");
    check_expected_fail("(?<gname>abc)(?<gname>def)\\k<gnameX>");

    let iae = p("(?<gname>abc)(def)");
    let mut iae_matcher = iae.matcher_str("abcdef");
    iae_matcher.find();
    let is_iae = |r: Result<(), MatcherError>| matches!(r, Err(MatcherError::IllegalArgument(_)));
    assert!(is_iae(iae_matcher.group_by_name("gnameX").map(|_| ())));
    assert!(is_iae(iae_matcher.start_by_name("gnameX").map(|_| ())));
    assert!(is_iae(iae_matcher.start_by_name("gnameX").map(|_| ())));
    // PORT: not applicable: the NullPointerException of group(null), start(null), end(null);
    // the Rust API takes no null name.
}

/// `new String(new int[] {cp}, 0, 1)`.
fn code_point_string(cp: i32) -> Vec<u16> {
    let mut s = Vec::new();
    push_code_point(&mut s, cp);
    s
}

// Java (JDK): RegExTest.nonBmpClassComplementTest
#[test]
fn non_bmp_class_complement_test() {
    let p1 = p("\\P{Lu}");
    let mut m = p1.matcher(code_point_string(0x1d400));
    assert!(!(m.find() && m.start().unwrap() == 1));

    // from a unicode category
    let mut m = p1.matcher(code_point_string(0x1d400));
    assert!(!m.find());
    assert!(m.hit_end());

    // block
    let p2 = p("\\P{InMathematicalAlphanumericSymbols}");
    let mut m = p2.matcher(code_point_string(0x1d400));
    assert!(!(m.find() && m.start().unwrap() == 1));

    let p3 = p("\\P{sc=GRANTHA}");
    let mut m = p3.matcher(code_point_string(0x11350));
    assert!(!(m.find() && m.start().unwrap() == 1));
}

// Java (JDK): RegExTest.unicodePropertiesTest
#[test]
fn unicode_properties_test() {
    // different forms
    for (regex, input) in [
        ("\\p{IsLu}", "A"),
        ("\\p{Lu}", "A"),
        ("\\p{gc=Lu}", "A"),
        ("\\p{general_category=Lu}", "A"),
        ("\\p{IsLatin}", "B"),
        ("\\p{sc=Latin}", "B"),
        ("\\p{script=Latin}", "B"),
        ("\\p{InBasicLatin}", "c"),
        ("\\p{blk=BasicLatin}", "c"),
        ("\\p{block=BasicLatin}", "c"),
    ] {
        assert!(p(regex).matcher_str(input).matches(), "{regex}");
    }

    let common = p("\\p{script=Common}");
    let unknown = p("\\p{IsUnknown}");
    let latin = p("\\p{block=basic_latin}");
    let greek = p("\\p{InGreek}");
    let common_script = UnicodeScript::for_name("COMMON").unwrap();
    let basic_latin = UnicodeBlock::for_name("BASIC_LATIN").unwrap();

    // The patterns of the last script and block (Java reuses the last matcher; the first ones
    // are `common` and `latin`).
    let mut last_script = UnicodeScript::of(0);
    let mut last_sp: Pattern = p("\\p{script=Common}");
    let mut last_block = UnicodeBlock::of(0);
    let mut last_bp: Pattern = p("\\p{block=basic_latin}");
    for cp in 1..0x10FFFF {
        if cp >= 0x30000 && (cp & 0x70) == 0 {
            continue; // only pick couple code points, they are the same
        }
        // Unicode Script
        let script = UnicodeScript::of(cp);
        let str = code_point_string(cp);
        if script != last_script {
            last_sp = p(&format!("\\p{{Is{}}}", script.name()));
        }
        let sp = &last_sp;
        assert!(
            sp.matcher(str.clone()).matches(),
            "U+{cp:04X} {}",
            script.name()
        );
        let other = if script == common_script {
            &unknown
        } else {
            &common
        };
        assert!(!other.matcher(str.clone()).matches(), "U+{cp:04X}");
        last_script = script;

        // Unicode Block
        let Some(block) = UnicodeBlock::of(cp) else {
            continue;
        };
        if Some(block) != last_block {
            last_bp = p(&format!("\\p{{block={}}}", block.name()));
        }
        let bp = &last_bp;
        assert!(
            bp.matcher(str.clone()).matches(),
            "U+{cp:04X} {}",
            block.name()
        );
        let other = if block == basic_latin { &greek } else { &latin };
        assert!(!other.matcher(str).matches(), "U+{cp:04X}");
        last_block = Some(block);
    }
}

// Java (JDK): RegExTest.unicodeHexNotationTest
#[test]
fn unicode_hex_notation_test() {
    // negative
    check_expected_fail("\\x{-23}");
    check_expected_fail("\\x{110000}");
    check_expected_fail("\\x{}");
    check_expected_fail("\\x{AB[ef]");

    let pair = [0xD800u16, 0xDF3C];
    let reversed = [0xDF3Cu16, 0xD800];
    let chk = |regex: &str, input: &[u16], expected: bool| check_pu(&p(regex), input, expected);
    // codepoint
    chk("^\\x{1033c}$", &pair, true);
    chk("^\\xF0\\x90\\x8C\\xBC$", &pair, false);
    chk("^\\x{D800}\\x{DF3c}+$", &pair, false);
    chk("^\\xF0\\x90\\x8C\\xBC$", &pair, false);

    // in class
    chk("^[\\x{D800}\\x{DF3c}]+$", &pair, false);
    chk("^[\\xF0\\x90\\x8C\\xBC]+$", &pair, false);
    chk("^[\\x{D800}\\x{DF3C}]+$", &pair, false);
    chk("^[\\x{DF3C}\\x{D800}]+$", &pair, false);
    chk("^[\\x{D800}\\x{DF3C}]+$", &reversed, true);
    chk("^[\\x{DF3C}\\x{D800}]+$", &reversed, true);

    for cp in 0..=0x10FFFF {
        let s = cat(&cat(&w("A"), &code_point_string(cp)), &w("B"));
        let units = code_point_string(cp);
        let hex_utf16 = units
            .iter()
            .map(|u| format!("\\u{u:04x}"))
            .collect::<String>();
        let hex_code_point = format!("\\x{{{cp:x}}}");
        for regex in [
            format!("A{hex_utf16}B"),
            format!("A[{hex_utf16}]B"),
            format!("A{hex_code_point}B"),
            format!("A[{hex_code_point}]B"),
        ] {
            // Pattern.matches(regex, s)
            assert!(p(&regex).matcher(s.clone()).matches(), "{regex}");
        }
    }
}
