//! RegExTest (JDK 25.0.2), ninth part: `unicodeClassesTest`, `unicodeCharacterNameTest`,
//! `horizontalAndVerticalWSTest`, `linebreakTest`; with the test library's `POSIX_ASCII` and
//! `POSIX_Unicode` (`test/jdk/java/util/regex/POSIX_*.java`), ported here as the test's own
//! reference, independent of the engine's `ASCII`.
// Java (JDK): test/jdk/java/util/regex/RegExTest.java RegExTest

use super::super::java_char as ch;
use super::regex_test::*;
use super::regex_test_2::JavaRandom;
use super::{Pattern, UNICODE_CHARACTER_CLASS};

/// `POSIX_ASCII`: the classes of the ASCII characters.
// Java (JDK): test/jdk/java/util/regex/POSIX_ASCII.java POSIX_ASCII
mod posix_ascii {
    pub(super) const UPPER: i32 = 0x0000_0100;
    pub(super) const LOWER: i32 = 0x0000_0200;
    pub(super) const DIGIT: i32 = 0x0000_0400;
    pub(super) const SPACE: i32 = 0x0000_0800;
    pub(super) const PUNCT: i32 = 0x0000_1000;
    pub(super) const CNTRL: i32 = 0x0000_2000;
    pub(super) const BLANK: i32 = 0x0000_4000;
    pub(super) const HEX: i32 = 0x0000_8000;
    pub(super) const UNDER: i32 = 0x0001_0000;
    pub(super) const ALPHA: i32 = UPPER | LOWER;
    pub(super) const ALNUM: i32 = UPPER | LOWER | DIGIT;
    pub(super) const GRAPH: i32 = PUNCT | UPPER | LOWER | DIGIT;
    pub(super) const WORD: i32 = UPPER | LOWER | UNDER | DIGIT;

    /// `ctype`: the table of the Java file, entry by entry (the low byte is the digit value).
    const CTYPE: [i32; 128] = {
        let mut t = [0i32; 128];
        let mut c = 0;
        while c < 128 {
            t[c] = match c as u8 {
                0x00..=0x08 | 0x0E..=0x1F | 0x7F => CNTRL,
                0x09 => SPACE + CNTRL + BLANK,
                0x0A..=0x0D => SPACE + CNTRL,
                0x20 => SPACE + BLANK,
                b'0'..=b'9' => DIGIT + HEX + (c as i32 - b'0' as i32),
                b'A'..=b'F' => UPPER + HEX + (c as i32 - b'A' as i32 + 10),
                b'G'..=b'Z' => UPPER + (c as i32 - b'A' as i32 + 10),
                b'a'..=b'f' => LOWER + HEX + (c as i32 - b'a' as i32 + 10),
                b'g'..=b'z' => LOWER + (c as i32 - b'a' as i32 + 10),
                b'_' => PUNCT | UNDER,
                _ => PUNCT,
            };
            c += 1;
        }
        t
    };

    pub(super) fn get_type(ch: i32) -> i32 {
        if (ch as u32 & 0xFFFF_FF80) == 0 {
            CTYPE[ch as usize]
        } else {
            0
        }
    }

    pub(super) fn is_type(ch: i32, ty: i32) -> bool {
        (get_type(ch) & ty) != 0
    }

    pub(super) fn is_alpha(ch: i32) -> bool {
        is_type(ch, ALPHA)
    }

    pub(super) fn is_digit(ch: i32) -> bool {
        ((ch - '0' as i32) | ('9' as i32 - ch)) >= 0
    }

    pub(super) fn is_alnum(ch: i32) -> bool {
        is_type(ch, ALNUM)
    }

    pub(super) fn is_graph(ch: i32) -> bool {
        is_type(ch, GRAPH)
    }

    pub(super) fn is_print(ch: i32) -> bool {
        ((ch - 0x20) | (0x7E - ch)) >= 0
    }

    pub(super) fn is_punct(ch: i32) -> bool {
        is_type(ch, PUNCT)
    }

    pub(super) fn is_space(ch: i32) -> bool {
        is_type(ch, SPACE)
    }

    pub(super) fn is_hex_digit(ch: i32) -> bool {
        is_type(ch, HEX)
    }

    pub(super) fn is_cntrl(ch: i32) -> bool {
        is_type(ch, CNTRL)
    }

    pub(super) fn is_lower(ch: i32) -> bool {
        ((ch - 'a' as i32) | ('z' as i32 - ch)) >= 0
    }

    pub(super) fn is_upper(ch: i32) -> bool {
        ((ch - 'A' as i32) | ('Z' as i32 - ch)) >= 0
    }

    pub(super) fn is_word(ch: i32) -> bool {
        is_type(ch, WORD)
    }
}

/// `POSIX_Unicode`: the POSIX classes of Unicode TR #18.
// Java (JDK): test/jdk/java/util/regex/POSIX_Unicode.java POSIX_Unicode
mod posix_unicode {
    use super::ch;

    fn type_in(ch: i32, types: &[i32]) -> bool {
        let mask = types.iter().fold(0i32, |m, t| m | (1 << t));
        ((mask >> ch::get_type(ch)) & 1) != 0
    }

    pub(super) fn is_alpha(ch: i32) -> bool {
        ch::is_alphabetic(ch)
    }

    pub(super) fn is_upper(ch: i32) -> bool {
        ch::is_upper_case(ch)
    }

    pub(super) fn is_space(ch: i32) -> bool {
        type_in(
            ch,
            &[
                ch::SPACE_SEPARATOR,
                ch::LINE_SEPARATOR,
                ch::PARAGRAPH_SEPARATOR,
            ],
        ) || (0x9..=0xd).contains(&ch)
            || ch == 0x85
    }

    pub(super) fn is_cntrl(ch: i32) -> bool {
        ch::get_type(ch) == ch::CONTROL
    }

    pub(super) fn is_punct(ch: i32) -> bool {
        type_in(
            ch,
            &[
                ch::CONNECTOR_PUNCTUATION,
                ch::DASH_PUNCTUATION,
                ch::START_PUNCTUATION,
                ch::END_PUNCTUATION,
                ch::OTHER_PUNCTUATION,
                ch::INITIAL_QUOTE_PUNCTUATION,
                ch::FINAL_QUOTE_PUNCTUATION,
            ],
        )
    }

    pub(super) fn is_hex_digit(ch: i32) -> bool {
        ch::is_digit(ch)
            || (0x0030..=0x0039).contains(&ch)
            || (0x0041..=0x0046).contains(&ch)
            || (0x0061..=0x0066).contains(&ch)
            || (0xFF10..=0xFF19).contains(&ch)
            || (0xFF21..=0xFF26).contains(&ch)
            || (0xFF41..=0xFF46).contains(&ch)
    }

    pub(super) fn is_digit(ch: i32) -> bool {
        ch::is_digit(ch)
    }

    pub(super) fn is_alnum(ch: i32) -> bool {
        ch::is_alphabetic(ch) || ch::is_digit(ch)
    }

    pub(super) fn is_blank(ch: i32) -> bool {
        let ty = ch::get_type(ch);
        is_space(ch)
            && ch != 0xa
            && ch != 0xb
            && ch != 0xc
            && ch != 0xd
            && ch != 0x85
            && ty != ch::LINE_SEPARATOR
            && ty != ch::PARAGRAPH_SEPARATOR
    }

    pub(super) fn is_graph(ch: i32) -> bool {
        let ty = ch::get_type(ch);
        !(is_space(ch) || ch::CONTROL == ty || ch::SURROGATE == ty || ch::UNASSIGNED == ty)
    }

    pub(super) fn is_print(ch: i32) -> bool {
        (is_graph(ch) || is_blank(ch)) && !is_cntrl(ch)
    }

    pub(super) fn is_noncharacter_code_point(ch: i32) -> bool {
        (ch & 0xfffe) == 0xfffe || (0xfdd0..=0xfdef).contains(&ch)
    }

    pub(super) fn is_join_control(ch: i32) -> bool {
        ch == 0x200C || ch == 0x200D
    }

    pub(super) fn is_word(ch: i32) -> bool {
        is_alpha(ch)
            || type_in(
                ch,
                &[
                    ch::NON_SPACING_MARK,
                    ch::ENCLOSING_MARK,
                    ch::COMBINING_SPACING_MARK,
                    ch::CONNECTOR_PUNCTUATION,
                ],
            )
            || is_digit(ch)
            || is_join_control(ch)
    }
}

/// `new String(Character.toChars(cp))`.
fn to_chars(cp: i32) -> Vec<u16> {
    let c = char::from_u32(cp as u32);
    match c {
        Some(c) => {
            let mut buf = [0u16; 2];
            c.encode_utf16(&mut buf).to_vec()
        }
        // A surrogate code point is one char.
        None => vec![cp as u16],
    }
}

// Java (JDK): RegExTest.unicodeClassesTest
#[test]
fn unicode_classes_test() {
    let uc = UNICODE_CHARACTER_CLASS;
    let lower = p("\\p{Lower}");
    let upper = p("\\p{Upper}");
    let alpha = p("\\p{Alpha}");
    let digit = p("\\p{Digit}");
    let alnum = p("\\p{Alnum}");
    let punct = p("\\p{Punct}");
    let graph = p("\\p{Graph}");
    let print = p("\\p{Print}");
    let blank = p("\\p{Blank}");
    let cntrl = p("\\p{Cntrl}");
    let xdigit = p("\\p{XDigit}");
    let space = p("\\p{Space}");
    let word = p("\\w++");
    // UNICODE_CHARACTER_CLASS
    let lower_u = pf("\\p{Lower}", uc);
    let upper_u = pf("\\p{Upper}", uc);
    let alpha_u = pf("\\p{Alpha}", uc);
    let digit_u = pf("\\p{Digit}", uc);
    let alnum_u = pf("\\p{Alnum}", uc);
    let punct_u = pf("\\p{Punct}", uc);
    let graph_u = pf("\\p{Graph}", uc);
    let print_u = pf("\\p{Print}", uc);
    let blank_u = pf("\\p{Blank}", uc);
    let cntrl_u = pf("\\p{Cntrl}", uc);
    let xdigit_u = pf("\\p{XDigit}", uc);
    let space_u = pf("\\p{Space}", uc);
    let bound_u = pf("\\b", uc);
    let word_u = pf("\\w", uc);
    // RegExTest.java:3797
    let lower_eu = pf("(?U)\\p{Lower}", uc);
    let graph_eu = pf("(?U)\\p{Graph}", uc);
    let word_eu = pf("(?U)\\w", uc);

    let bwb = p("\\b\\w\\b");
    let bwb_u = pf("\\b\\w++\\b", uc);
    let bwb_eu = pf("(?U)\\b\\w++\\b", uc);
    // properties
    let lower_p = p("\\p{IsLowerCase}");
    let upper_p = p("\\p{IsUpperCase}");
    let title_p = p("\\p{IsTitleCase}");
    let letter_p = p("\\p{IsLetter}");
    let alpha_p = p("\\p{IsAlphabetic}");
    let ideog_p = p("\\p{IsIdeographic}");
    let cntrl_p = p("\\p{IsControl}");
    let space_p = p("\\p{IsWhiteSpace}");
    let defined_p = p("\\p{IsAssigned}");
    let non_ccpp = p("\\p{IsNoncharacterCodePoint}");
    let join_crtl = p("\\p{IsJoinControl}");
    // RegExTest.java:3817
    let emoji_p = p("\\p{IsEmoji}");
    let emoji_pp = p("\\p{IsEmoji_Presentation}");
    let emoji_mp = p("\\p{IsEmoji_Modifier}");
    let emoji_mbp = p("\\p{IsEmoji_Modifier_Base}");
    let emoji_cp = p("\\p{IsEmoji_Component}");
    let ext_pp = p("\\p{IsExtended_Pictographic}");
    // javaMethod
    let lower_j = p("\\p{javaLowerCase}");
    let upper_j = p("\\p{javaUpperCase}");
    let alpha_j = p("\\p{javaAlphabetic}");
    let ideog_j = p("\\p{javaIdeographic}");
    // RegExTest.java:3829
    let gc_c = p("\\p{C}");

    let mut failures = Vec::new();
    for cp in 1..0x30000 {
        let str = to_chars(cp);
        let ty = ch::get_type(cp);
        let m = |pattern: &Pattern| pattern.matcher(str.clone()).matches();
        let checks: [(&str, bool, &Pattern); 51] = [
            // lower
            ("lower", posix_ascii::is_lower(cp), &lower),
            ("lowerU", ch::is_lower_case(cp), &lower_u),
            ("lowerP", ch::is_lower_case(cp), &lower_p),
            ("lowerEU", ch::is_lower_case(cp), &lower_eu),
            ("lowerJ", ch::is_lower_case(cp), &lower_j),
            // upper
            ("upper", posix_ascii::is_upper(cp), &upper),
            ("upperU", posix_unicode::is_upper(cp), &upper_u),
            ("upperP", ch::is_upper_case(cp), &upper_p),
            ("upperJ", ch::is_upper_case(cp), &upper_j),
            // alpha
            ("alpha", posix_ascii::is_alpha(cp), &alpha),
            ("alphaU", posix_unicode::is_alpha(cp), &alpha_u),
            ("alphaP", ch::is_alphabetic(cp), &alpha_p),
            ("alphaJ", ch::is_alphabetic(cp), &alpha_j),
            // digit
            ("digit", posix_ascii::is_digit(cp), &digit),
            ("digitU", ch::is_digit(cp), &digit_u),
            // alnum
            ("alnum", posix_ascii::is_alnum(cp), &alnum),
            ("alnumU", posix_unicode::is_alnum(cp), &alnum_u),
            // punct
            ("punct", posix_ascii::is_punct(cp), &punct),
            ("punctU", posix_unicode::is_punct(cp), &punct_u),
            // graph
            ("graph", posix_ascii::is_graph(cp), &graph),
            ("graphU", posix_unicode::is_graph(cp), &graph_u),
            ("graphEU", posix_unicode::is_graph(cp), &graph_eu),
            // blank
            (
                "blank",
                posix_ascii::is_type(cp, posix_ascii::BLANK),
                &blank,
            ),
            ("blankU", posix_unicode::is_blank(cp), &blank_u),
            // print
            ("print", posix_ascii::is_print(cp), &print),
            ("printU", posix_unicode::is_print(cp), &print_u),
            // cntrl
            ("cntrl", posix_ascii::is_cntrl(cp), &cntrl),
            ("cntrlU", posix_unicode::is_cntrl(cp), &cntrl_u),
            ("cntrlP", ch::CONTROL == ty, &cntrl_p),
            // hexdigit
            ("xdigit", posix_ascii::is_hex_digit(cp), &xdigit),
            ("xdigitU", posix_unicode::is_hex_digit(cp), &xdigit_u),
            // space
            ("space", posix_ascii::is_space(cp), &space),
            ("spaceU", posix_unicode::is_space(cp), &space_u),
            ("spaceP", posix_unicode::is_space(cp), &space_p),
            // word
            ("word", posix_ascii::is_word(cp), &word),
            ("wordU", posix_unicode::is_word(cp), &word_u),
            ("wordEU", posix_unicode::is_word(cp), &word_eu),
            // bwordb
            ("bwb", posix_ascii::is_word(cp), &bwb),
            ("bwbU", posix_unicode::is_word(cp), &bwb_u),
            // properties
            ("titleP", ch::is_title_case(cp), &title_p),
            ("letterP", ch::is_letter(cp), &letter_p),
            ("ideogP", ch::is_ideographic(cp), &ideog_p),
            ("ideogJ", ch::is_ideographic(cp), &ideog_j),
            // (Character.UNASSIGNED == type) == definedP.matches(): fails when equal
            ("definedP", ch::UNASSIGNED != ty, &defined_p),
            (
                "nonCCPP",
                posix_unicode::is_noncharacter_code_point(cp),
                &non_ccpp,
            ),
            ("joinCrtl", posix_unicode::is_join_control(cp), &join_crtl),
            // RegExTest.java:3817
            ("emojiP", ch::is_emoji(cp), &emoji_p),
            ("emojiPP", ch::is_emoji_presentation(cp), &emoji_pp),
            ("emojiMP", ch::is_emoji_modifier(cp), &emoji_mp),
            ("emojiMBP", ch::is_emoji_modifier_base(cp), &emoji_mbp),
            ("emojiCP", ch::is_emoji_component(cp), &emoji_cp),
        ];
        for (name, want, pattern) in checks {
            if want != m(pattern) {
                failures.push(format!("U+{cp:04X} {name}"));
            }
        }
        if ch::is_extended_pictographic(cp) != m(&ext_pp) {
            failures.push(format!("U+{cp:04X} extPP"));
        }
        // gc_C
        let gc_c_want = ch::CONTROL == ty
            || ch::FORMAT == ty
            || ch::PRIVATE_USE == ty
            || ch::SURROGATE == ty
            || ch::UNASSIGNED == ty;
        if gc_c_want != m(&gc_c) {
            failures.push(format!("U+{cp:04X} gcC"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} failures, first: {:?}",
        failures.len(),
        &failures[..failures.len().min(20)]
    );

    // RegExTest.java:3913
    let two_find_indexes = |input: &str, a: i32, b: i32| {
        let mut m = bound_u.matcher_str(input);
        m.find();
        assert_eq!(m.start().unwrap(), a, "{input:?}");
        m.find();
        assert_eq!(m.start().unwrap(), b, "{input:?}");
    };
    two_find_indexes(" \u{0180}sherman\u{0400} ", 1, 10);
    assert!(bwb_u.matcher_str("\u{0180}sherman\u{0400}").matches());
    two_find_indexes(" \u{0180}sh\u{0345}erman\u{0400} ", 1, 11);
    assert!(
        bwb_u
            .matcher_str("\u{0180}sh\u{0345}erman\u{0400}")
            .matches()
    );
    two_find_indexes(" \u{0724}\u{0739}\u{0724} ", 1, 4);
    assert!(bwb_u.matcher_str("\u{0724}\u{0739}\u{0724}").matches());
    assert!(bwb_eu.matcher_str("\u{0724}\u{0739}\u{0724}").matches());
}

/// `Character.isValidCodePoint(cp) && Character.getType(cp) != UNASSIGNED`.
fn named(cp: i32) -> bool {
    (0..=0x10FFFF).contains(&cp) && ch::get_type(cp) != ch::UNASSIGNED
}

/// `Character.getName(cp)` of an assigned code point.
fn name_of(cp: i32) -> String {
    ch::get_name(cp).expect("an assigned code point has a name")
}

// Java (JDK): RegExTest.unicodeCharacterNameTest
#[test]
fn unicode_character_name_test() {
    for cp in 0..0x10FFFF {
        if !named(cp) {
            continue;
        }
        let str = to_chars(cp);
        // single
        let regex = format!("\\N{{{}}}", name_of(cp));
        assert!(p(&regex).matcher(str.clone()).matches(), "{regex}");
        // RegExTest.java:3934
        let regex = format!("[\\N{{{}}}]", name_of(cp));
        assert!(p(&regex).matcher(str).matches(), "{regex}");
    }

    let mut generator = JavaRandom::new(0x5EED_0005);
    // range
    for _ in 0..10 {
        let start = generator.next_int_bound(20);
        let end = start + generator.next_int_bound(200);
        let regex = format!("[\\N{{{}}}-\\N{{{}}}]", name_of(start), name_of(end));
        let pattern = p(&regex);
        for cp in start..end {
            assert!(
                pattern.matcher(to_chars(cp)).matches(),
                "{regex} U+{cp:04X}"
            );
        }
        assert!(!pattern.matcher(to_chars(end + 10)).matches(), "{regex}");
    }

    // slice
    for _ in 0..10 {
        let n = generator.next_int_bound(256);
        let mut sb = String::new();
        let mut str = Vec::new();
        for _ in 0..n {
            let mut cp = generator.next_int_bound(1000);
            if !named(cp) {
                cp = 0x4e00; // RegExTest.java:3962
            }
            sb.push_str(&format!("\\N{{{}}}", name_of(cp)));
            str.extend(to_chars(cp));
        }
        assert!(p(&sb).matcher(str).matches(), "{sb}");
    }
}

// Java (JDK): RegExTest.horizontalAndVerticalWSTest
#[test]
fn horizontal_and_vertical_ws_test() {
    let hws: Vec<u16> = vec![
        0x09, 0x20, 0xa0, 0x1680, 0x180e, 0x2000, 0x2001, 0x2002, 0x2003, 0x2004, 0x2005, 0x2006,
        0x2007, 0x2008, 0x2009, 0x200a, 0x202f, 0x205f, 0x3000,
    ];
    let vws: Vec<u16> = vec![0x0a, 0x0b, 0x0c, 0x0d, 0x85, 0x2028, 0x2029];
    let matches = |regex: &str, input: &[u16]| p(regex).matcher(input.to_vec()).matches();
    let find = |regex: &str, input: &[u16]| p(regex).matcher(input.to_vec()).find();
    assert!(matches("\\h+", &hws) && matches("[\\h]+", &hws));
    assert!(!find("\\H", &hws) && !find("[\\H]", &hws));
    assert!(matches("\\v+", &vws) && matches("[\\v]+", &vws));
    assert!(!find("\\V", &vws) && !find("[\\V]", &vws));
    let prefix = w("abcd");
    let suffix = w("efgh");
    let ng = w("A");
    for (ws, class, not_class) in [(&hws, "h", "H"), (&vws, "v", "V")] {
        for i in 0..ws.len() {
            let c = vec![ws[i]];
            let input = [prefix.clone(), c.clone(), suffix.clone()].concat();
            for regex in [format!("\\{class}"), format!("[\\{class}]")] {
                let pattern = p(&regex);
                let mut m = pattern.matcher(input.clone());
                assert!(
                    m.find() && m.group(0).unwrap() == Some(c.clone()),
                    "{regex}"
                );
            }
            let matcher_substring = [&ws[..i], &ng[..], &ws[i..]].concat();
            for regex in [format!("\\{not_class}"), format!("[\\{not_class}]")] {
                let pattern = p(&regex);
                let mut m = pattern.matcher(matcher_substring.clone());
                assert!(
                    m.find() && m.group(0).unwrap() == Some(ng.clone()),
                    "{regex}"
                );
            }
        }
    }
    // as a range end `\v` is U+000B
    assert!(matches("[\\v-\\v]", &[0x0B]));
}

// Java (JDK): RegExTest.linebreakTest
#[test]
fn linebreak_test() {
    let linebreaks: Vec<u16> = vec![0x0A, 0x0B, 0x0C, 0x0D, 0x85, 0x2028, 0x2029];
    let crnl = w("\r\n");
    let matches = |regex: &str, input: &[u16]| p(regex).matcher(input.to_vec()).matches();
    assert!(
        (matches("\\R+", &linebreaks)
            && matches("\\R", &crnl)
            && matches("\\Rabc", &w("\r\nabc"))
            && matches("\\Rabc", &w("\rabc"))
            && matches("\\R\\R", &crnl) // backtracking
            && matches("\\R\\n", &crnl)) // backtracking
            || matches("((?<!\\R)\\s)*", &crnl) // #8176029
    );
}
