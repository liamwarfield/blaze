//! RegExTest (JDK 25.0.2), last part: `branchTest` to `iOOBForCIBackrefs`.
// Java (JDK): test/jdk/java/util/regex/RegExTest.java RegExTest

use super::regex_test::*;
use super::regex_test_2::JavaRandom;
use super::{CANON_EQ, CASE_INSENSITIVE, DOTALL, Pattern, UNICODE_CHARACTER_CLASS};

// Java (JDK): RegExTest.branchTest
#[test]
fn branch_test() {
    for (regex, input) in [
        ("(a)?bc|d", "d"), // greedy
        ("(a)+bc|d", "d"),
        ("(a)*bc|d", "d"),
        ("(a)??bc|d", "d"), // reluctant
        ("(a)+?bc|d", "d"),
        ("(a)*?bc|d", "d"),
        ("(a)?+bc|d", "d"), // possessive
        ("(a)++bc|d", "d"),
        ("(a)*+bc|d", "d"),
    ] {
        assert!(p(regex).matcher_str(input).find(), "find {regex}");
    }
    for (regex, input) in [
        ("(a)?bc|d", "d"), // greedy
        ("(a)+bc|d", "d"),
        ("(a)*bc|d", "d"),
        ("(a)??bc|d", "d"), // reluctant
        ("(a)+?bc|d", "d"),
        ("(a)*?bc|d", "d"),
        ("(a)?+bc|d", "d"), // possessive
        ("(a)++bc|d", "d"),
        ("(a)*+bc|d", "d"),
    ] {
        assert!(p(regex).matcher_str(input).matches(), "matches {regex}");
    }
    // others
    assert!(p("(a)?bc|de").matcher_str("de").find());
    assert!(p("(a)??bc|de").matcher_str("de").find());
    assert!(p("(a)?bc|de").matcher_str("de").matches());
    assert!(p("(a)??bc|de").matcher_str("de").matches());
}

// Java (JDK): RegExTest.groupCurlyNotFoundSuppTest
#[test]
fn group_curly_not_found_supp_test() {
    let input = "test this as \u{1f60d}";
    for p_str in [
        "test(.)+(@[a-zA-Z.]+)",
        "test(.)*(@[a-zA-Z.]+)",
        "test([^B])+(@[a-zA-Z.]+)",
        "test([^B])*(@[a-zA-Z.]+)",
        "test(\\P{IsControl})+(@[a-zA-Z.]+)",
        "test(\\P{IsControl})*(@[a-zA-Z.]+)",
    ] {
        let pattern = pf(p_str, CASE_INSENSITIVE);
        let mut m = pattern.matcher_str(input);
        assert!(!m.find(), "{p_str}");
    }
}

/// `input.matches(regex)` (`String.matches`).
fn string_matches(input: &str, regex: &str) -> bool {
    p(regex).matcher_str(input).matches()
}

// Java (JDK): RegExTest.groupCurlyBackoffTest
#[test]
fn group_curly_backoff_test() {
    assert!(!(!string_matches("abc1c", "(\\w)+1\\1") || string_matches("abc11", "(\\w)+1\\1")));
}

// Java (JDK): RegExTest.patternAsPredicate
#[test]
fn pattern_as_predicate() {
    let pattern = p("[a-z]+");
    let p = pattern.as_predicate();
    assert!(!p(&w("")));
    assert!(p(&w("word")));
    assert!(!p(&w("1234")));
    assert!(p(&w("word1234")));
}

// Java (JDK): RegExTest.patternAsMatchPredicate
#[test]
fn pattern_as_match_predicate() {
    let pattern = p("[a-z]+");
    let p = pattern.as_match_predicate();
    assert!(!p(&w("")));
    assert!(p(&w("word")));
    assert!(!p(&w("1234word")));
    assert!(!p(&w("1234")));
}

// Java (JDK): RegExTest.invalidFlags
#[test]
fn invalid_flags() {
    let valid = super::ALL_FLAGS;
    let mut flag: i32 = 1;
    while flag != 0 {
        if flag & valid == 0 {
            let r = std::panic::catch_unwind(|| Pattern::compile(".", flag).is_ok());
            let Err(panic) = r else {
                panic!("flag 0x{flag:x} accepted");
            };
            let text = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            assert!(
                text.starts_with("java.lang.IllegalArgumentException"),
                "{text}"
            );
        }
        flag = flag.wrapping_shl(1);
    }
}

// Java (JDK): RegExTest.embeddedFlags
#[test]
fn embedded_flags() {
    // Runs without exception.
    for regex in [
        "(?i).(?-i).",
        "(?m).(?-m).",
        "(?s).(?-s).",
        "(?d).(?-d).",
        "(?u).(?-u).",
        "(?c).(?-c).",
        "(?x).(?-x).",
        "(?U).(?-U).",
        "(?imsducxU).(?-imsducxU).",
    ] {
        p(regex);
    }
}

fn read_data(path: &str) -> String {
    let home = std::env::var_os("HOME").expect("HOME");
    let path = std::path::Path::new(&home)
        .join(".cache/blaze/src/jdk-25.0.2-regex")
        .join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// `graphemeTestCases()`: the lines of the UCD's GraphemeBreakTest.txt, then of
/// GraphemeTestCases.txt, without empty lines and comments.
fn grapheme_test_cases() -> Vec<String> {
    let ucd = read_data("src/java.base/share/data/unicodedata/auxiliary/GraphemeBreakTest.txt");
    let local = read_data("test/jdk/java/util/regex/GraphemeTestCases.txt");
    ucd.lines()
        .chain(local.lines())
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// `grapheme(line)`, up to the `Scanner` part: the source and its graphemes from the line, then
/// `\X` and `\b{g}` through `Pattern`. Returns the failure, if any.
// Java (JDK): RegExTest.grapheme
fn grapheme_case(line: &str) -> Option<String> {
    let tc_pattern = p("\\s+|\\([a-zA-Z]+\\)|\\[[a-zA-Z]]+]|#.*");
    let tc = tc_pattern.matcher_str(line).replace_all(&[]).unwrap();
    let strs = p("\u{00f7}|\u{00d7}").split(&tc, 0);
    let mut src: Vec<u16> = Vec::new();
    let mut graphemes: Vec<Vec<u16>> = Vec::new();
    let mut buf: Vec<u16> = Vec::new();
    let mut off_bk = 0;
    for str in strs {
        if str.is_empty() {
            // first empty str
            continue;
        }
        let cp = u32::from_str_radix(&s(&str), 16).expect("hex");
        let mut units = [0u16; 2];
        let c = char::from_u32(cp).expect("a scalar value");
        src.extend_from_slice(c.encode_utf16(&mut units));
        buf.extend_from_slice(c.encode_utf16(&mut units));
        off_bk += str.len() + 1;
        if tc[off_bk] == 0x00f7 {
            // DIV
            graphemes.push(std::mem::take(&mut buf));
        }
    }
    let tc = s(&tc);

    let p = p("\\X");
    // (1) test \X directly
    let mut m = p.matcher(src.clone());
    for g in &graphemes {
        let found = m.find();
        let group = if found { m.group(0).unwrap() } else { None };
        if !found || group.as_ref() != Some(g) {
            return Some(format!(
                "Failed pattern \\X [{tc}] : expected: {} - actual: {:?}",
                s(g),
                group.map(|g| s(&g))
            ));
        }
    }
    if m.find() {
        return Some(format!("\\X found more in [{tc}]"));
    }

    // test \b{g} without \X via Pattern
    let pbg = super::regex_test::p("\\b{g}");
    let mut m = pbg.matcher(src.clone());
    m.find();
    let mut prev = m.end().unwrap() as usize;
    for g in &graphemes {
        let found = m.find();
        let group = if found {
            Some(src[prev..m.end().unwrap() as usize].to_vec())
        } else {
            None
        };
        if !found || group.as_ref() != Some(g) {
            return Some(format!(
                "Failed pattern \\b{{g}} [{tc}] : expected: {} - actual: {:?}",
                s(g),
                group.map(|g| s(&g))
            ));
        }
        if m.group(0).unwrap() != Some(Vec::new()) {
            return Some(format!("\\b{{g}} matched text in [{tc}]"));
        }
        prev = m.end().unwrap() as usize;
    }
    if m.find() {
        return Some(format!("\\b{{g}} found more in [{tc}]"));
    }
    None
}

// Java (JDK): RegExTest.grapheme (its `Pattern` part, for every line of the data provider)
#[test]
fn grapheme() {
    let cases = grapheme_test_cases();
    assert!(cases.len() > 600, "{}", cases.len());
    let failures: Vec<String> = cases.iter().filter_map(|l| grapheme_case(l)).collect();
    assert!(
        failures.is_empty(),
        "{} of {} lines fail:\n{}",
        failures.len(),
        cases.len(),
        failures[..failures.len().min(20)].join("\n")
    );
}

// Java (JDK): RegExTest.grapheme, its `Scanner` part ((2): `\b{g}` + `\X` via
// `new Scanner(src).useDelimiter("\\b{g}")`).
#[test]
#[ignore = "java.util.Scanner is not ported (the regex port needs Pattern and Matcher only)"]
fn grapheme_scanner() {}

// Java (JDK): RegExTest.graphemeSanity
#[test]
fn grapheme_sanity() {
    // some sanity checks
    assert!(
        p("\\X{10}").matcher_str("abcdefghij").matches()
            && p("\\b{g}(?:\\X\\b{g}){5}\\b{g}")
                .matcher_str("abcde")
                .matches()
            && p("(?:\\X\\b{g}){2}")
                .matcher(vec![0xd800, 0xdc00, 0xd801, 0xdc02])
                .matches()
    );
    // make sure "\b{n}" still works
    assert!(
        p("\\b{1}hello\\b{1} \\b{1}world\\b{1}")
            .matcher_str("hello world")
            .matches()
    );
}

// Java (JDK): RegExTest.expoBacktracking
#[test]
fn expo_backtracking() {
    let pattern_matchers: &[(&str, &str, bool)] = &[
        // 6328855
        (
            "(.*\n*)*",
            "this little fine string lets\r\njava.lang.String.matches\r\ncrash\r\n(We don't know why but adding \r* to the regex makes it work again)",
            false,
        ),
        // 6192895
        (
            " *([a-zA-Z0-9/\\-\\?:\\(\\)\\.,'\\+\\{\\}]+ *)+",
            "Hello World this is a test this is a test this is a test A",
            true,
        ),
        (
            " *([a-zA-Z0-9/\\-\\?:\\(\\)\\.,'\\+\\{\\}]+ *)+",
            "Hello World this is a test this is a test this is a test \u{4e00} ",
            false,
        ),
        (
            " *([a-z0-9]+ *)+",
            "hello world this is a test this is a test this is a test A",
            false,
        ),
        // 4771934 [FIXED] #5013651?
        (
            "^(\\w+([\\.-]?\\w+)*@\\w+([\\.-]?\\w+)*(\\.\\w{2,4})+[,;]?)+$",
            "abc@efg.abc,efg@abc.abc,abc@xyz.mno;abc@sdfsd.com",
            true,
        ),
        // 4866249 [FIXED]
        (
            "<\\s*(meta|META)(\\s|[^>])+(CHARSET|charset)=(\\s|[^>])+>",
            "<META http-equiv=\"Content-Type\" content=\"text/html; charset=ISO-8859-5\">",
            true,
        ),
        (
            "^(\\w+([\\.-]?\\w+)*@\\w+([\\.-]?\\w+)*(\\.\\w{2,4})+[,;]?)+$",
            "abc@efg.abc,efg@abc.abc,abc@xyz.mno;sdfsd.com",
            false,
        ),
        // 6345469
        (
            "((<[^>]+>)?(((\\s)?)*(\\&nbsp;)?)*((\\s)?)*)+",
            "&nbsp;&nbsp; < br/> &nbsp; < / p> <p> <html> <adfasfdasdf>&nbsp; </p>",
            true,
        ), // --> matched
        (
            "((<[^>]+>)?(((\\s)?)*(\\&nbsp;)?)*((\\s)?)*)+",
            "&nbsp;&nbsp; < br/> &nbsp; < / p> <p> <html> <adfasfdasdf>&nbsp; p </p>",
            false,
        ),
        // 5026912
        (
            "^\\s*(\\w|\\d|[\\xC0-\\xFF]|/)+\\s+|$",
            "156580451111112225588087755221111111566969655555555",
            false,
        ),
        // 6988218
        (
            "^([+-]?((0[xX](\\p{XDigit}+))|(((\\p{Digit}+)(\\.)?((\\p{Digit}+)?)([eE][+-]?(\\p{Digit}+))?)|(\\.((\\p{Digit}+))([eE][+-]?(\\p{Digit}+))?)))|[n|N]?'([^']*(?:'')*[^']*)*')",
            "'%)) order by ANGEBOT.ID",
            false,
        ), // find
        // 6693451
        (
            "^(\\s*foo\\s*)*$",
            "foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo",
            true,
        ),
        (
            "^(\\s*foo\\s*)*$",
            "foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo foo fo",
            false,
        ),
        // 7006761
        (
            "(([0-9A-Z]+)([_]?+)*)*",
            "FOOOOO_BAAAR_FOOOOOOOOO_BA_",
            true,
        ),
        (
            "(([0-9A-Z]+)([_]?+)*)*",
            "FOOOOO_BAAAR_FOOOOOOOOO_BA_ ",
            false,
        ),
        // 8140212
        (
            "(?<before>.*)\\{(?<reflection>\\w+):(?<innerMethod>\\w+(\\.?\\w+(\\(((?<args>(('[^']*')|((/|\\w)+))(,(('[^']*')|((/|\\w)+)))*))?\\))?)*)\\}(?<after>.*)",
            "{CeGlobal:getSodCutoff.getGui.getAmqp.getSimpleModeEnabled()",
            false,
        ),
        ("^(a+)+$", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", true),
        ("^(a+)+$", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa!", false),
        ("(x+)*y", "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxy", true),
        ("(x+)*y", "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxz", false),
        ("(x+x+)+y", "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxy", true),
        ("(x+x+)+y", "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxz", false),
        (
            "(([0-9A-Z]+)([_]?+)*)*",
            "--------------------------------------",
            false,
        ),
    ];
    for &(regex, input, r) in pattern_matchers {
        assert_eq!(r, p(regex).matcher_str(input).matches(), "{regex}");
    }
}

/// `expectThrows(PatternSyntaxException.class, () -> Pattern.compile(pat)).getMessage()`.
fn syntax_message(regex: &str) -> String {
    match Pattern::compile(regex, 0) {
        Ok(_) => panic!("{regex:?} compiled"),
        Err(e) => e.get_message(),
    }
}

// Java (JDK): RegExTest.invalidGroupName
#[test]
fn invalid_group_name() {
    // Invalid start of a group name
    for group_name in [
        "", ".", "0", "\u{0040}", "\u{005b}", "\u{0060}", "\u{007b}", "\u{0416}",
    ] {
        for pat in [format!("(?<{group_name}>)"), format!("\\k<{group_name}>")] {
            let message = syntax_message(&pat);
            assert!(
                message.starts_with("capturing group name does not start with a Latin letter"),
                "{pat}: {message}"
            );
        }
    }
    // Invalid char in a group name
    for group_name in [
        "a.",
        "b\u{0040}",
        "c\u{005b}",
        "d\u{0060}",
        "e\u{007b}",
        "f\u{0416}",
    ] {
        for pat in [format!("(?<{group_name}>)"), format!("\\k<{group_name}>")] {
            let message = syntax_message(&pat);
            assert!(
                message.starts_with("named capturing group is missing trailing '>'"),
                "{pat}: {message}"
            );
        }
    }
}

/// `new BigInteger(numBits, rnd)`: a uniformly random non-negative number below 2^numBits,
/// from `rnd.nextBytes` (big-endian, the excess high bits cleared).
// Java (JDK): java/math/BigInteger.java BigInteger.randomBits
fn random_big_integer(num_bits: u32, rnd: &mut JavaRandom) -> u128 {
    let num_bytes = num_bits.div_ceil(8) as usize;
    let mut bytes = vec![0u8; num_bytes];
    // Random.nextBytes
    let mut i = 0;
    while i < num_bytes {
        let mut r = rnd.next_int();
        let n = (num_bytes - i).min(4);
        for _ in 0..n {
            bytes[i] = r as u8;
            i += 1;
            r >>= 8;
        }
    }
    let excess_bits = 8 * num_bytes as u32 - num_bits;
    bytes[0] &= ((1u32 << (8 - excess_bits)) - 1) as u8;
    bytes
        .iter()
        .fold(0u128, |acc, &b| (acc << 8) | u128::from(b))
}

// Java (JDK): RegExTest.illegalRepetitionRange
#[test]
fn illegal_repetition_range() {
    let mut generator = JavaRandom::new(0x5EED_0006);
    // huge integers > (2^31 - 1)
    let n = (1u128 << 32).to_string();
    let m = ((1u128 << 31) + random_big_integer(80, &mut generator)).to_string();
    for rep in [
        String::new(),
        "x".to_owned(),
        ".".to_owned(),
        ",".to_owned(),
        "-1".to_owned(),
        "2,1".to_owned(),
        n.clone(),
        format!("{n},"),
        format!("0,{n}"),
        format!("{n},{m}"),
        m.clone(),
        format!("{m},"),
        format!("0,{m}"),
    ] {
        let pat = format!(".{{{rep}}}");
        let message = syntax_message(&pat);
        assert!(
            message.starts_with("Illegal repetition"),
            "{pat}: {message}"
        );
    }
}

// Java (JDK): RegExTest.surrogatePairWithCanonEq
#[test]
fn surrogate_pair_with_canon_eq() {
    // Runs without exception
    pf("\u{1d121}", CANON_EQ);
}

/// `s2x(s)`: each char as `\uxxxx`.
// Java (JDK): RegExTest.s2x
fn s2x(s: &[u16]) -> String {
    s.iter().map(|c| format!("\\u{c:04x}")).collect()
}

// Java (JDK): RegExTest.lineBreakWithQuantifier
#[test]
fn line_break_with_quantifier() {
    // key:    pattern
    // value:  lengths of input that must match the pattern
    let cases: &[(&str, &[usize])] = &[
        ("\\R?", &[0, 1]),
        ("\\R*", &[0, 1, 2, 3]),
        ("\\R+", &[1, 2, 3]),
        ("\\R{0}", &[0]),
        ("\\R{1}", &[1]),
        // ("\\R{2}", &[2]),            // 8258259
        // ("\\R{3}", &[3]),            // 8258259
        ("\\R{0,}", &[0, 1, 2, 3]),
        ("\\R{1,}", &[1, 2, 3]),
        // ("\\R{2,}", &[2, 3]),         // 8258259
        // ("\\R{3,}", &[3]),            // 8258259
        ("\\R{0,0}", &[0]),
        ("\\R{0,1}", &[0, 1]),
        ("\\R{0,2}", &[0, 1, 2]),
        ("\\R{0,3}", &[0, 1, 2, 3]),
        ("\\R{1,1}", &[1]),
        ("\\R{1,2}", &[1, 2]),
        ("\\R{1,3}", &[1, 2, 3]),
        // ("\\R{2,2}", &[2]),            // 8258259
        // ("\\R{2,3}", &[2, 3]),         // 8258259
        // ("\\R{3,3}", &[3]),            // 8258259
        ("\\R", &[1]),
        ("\\R\\R", &[2]),
        ("\\R\\R\\R", &[3]),
    ];

    // key:    length of input
    // value:  all possible inputs of given length
    let rs: [&str; 8] = [
        "\r\n", "\r", "\n", "\u{000B}", "\u{000C}", "\u{0085}", "\u{2028}", "\u{2029}",
    ];
    let mut inputs: Vec<Vec<Vec<u16>>> = vec![Vec::new(); 4];
    for len in 0..=3usize {
        let mut idx = vec![0usize; len + 1];
        loop {
            let mut sb = String::new();
            for j in 0..len {
                sb.push_str(rs[idx[j]]);
            }
            inputs[len].push(w(&sb));
            idx[0] += 1;
            for j in 0..len {
                if idx[j] < rs.len() {
                    break;
                }
                idx[j] = 0;
                idx[j + 1] += 1;
            }
            if idx[len] != 0 {
                break;
            }
        }
    }

    // exhaustive testing
    for &(pat_str, lens) in cases {
        let pats: Vec<Pattern> = if pat_str.ends_with('R') {
            vec![p(pat_str)] // no quantifiers
        } else {
            vec![p(pat_str), p(&format!("{pat_str}?"))] // greedy, reluctant
        };
        let mut m = pats[0].matcher(Vec::new());
        for pattern in &pats {
            m.use_pattern(pattern);
            for &len in lens {
                for input in &inputs[len] {
                    m.reset_input(input.clone());
                    assert!(
                        m.matches(),
                        "Expected to match '{}' =~ /{}/",
                        s2x(input),
                        pattern.pattern()
                    );
                }
            }
        }
    }
}

// Java (JDK): RegExTest.caseInsensitivePMatch
#[test]
fn case_insensitive_p_match() {
    for input in ["abcd", "AbCd", "ABCD"] {
        for pattern in [
            "abcd",
            "aBcD",
            "[a-d]{4}",
            "(?:a|b|c|d){4}",
            "\\p{Lower}{4}",
            "\\p{Ll}{4}",
            "\\p{IsLl}{4}",
            "\\p{gc=Ll}{4}",
            "\\p{general_category=Ll}{4}",
            "\\p{IsLowercase}{4}",
            "\\p{javaLowerCase}{4}",
            "\\p{Upper}{4}",
            "\\p{Lu}{4}",
            "\\p{IsLu}{4}",
            "\\p{gc=Lu}{4}",
            "\\p{general_category=Lu}{4}",
            "\\p{IsUppercase}{4}",
            "\\p{javaUpperCase}{4}",
            "\\p{Lt}{4}",
            "\\p{IsLt}{4}",
            "\\p{gc=Lt}{4}",
            "\\p{general_category=Lt}{4}",
            "\\p{IsTitlecase}{4}",
            "\\p{javaTitleCase}{4}",
            "[\\p{Lower}]{4}",
            "[\\p{Ll}]{4}",
            "[\\p{IsLl}]{4}",
            "[\\p{gc=Ll}]{4}",
            "[\\p{general_category=Ll}]{4}",
            "[\\p{IsLowercase}]{4}",
            "[\\p{javaLowerCase}]{4}",
            "[\\p{Upper}]{4}",
            "[\\p{Lu}]{4}",
            "[\\p{IsLu}]{4}",
            "[\\p{gc=Lu}]{4}",
            "[\\p{general_category=Lu}]{4}",
            "[\\p{IsUppercase}]{4}",
            "[\\p{javaUpperCase}]{4}",
            "[\\p{Lt}]{4}",
            "[\\p{IsLt}]{4}",
            "[\\p{gc=Lt}]{4}",
            "[\\p{general_category=Lt}]{4}",
            "[\\p{IsTitlecase}]{4}",
            "[\\p{javaTitleCase}]{4}",
        ] {
            assert!(
                pf(pattern, CASE_INSENSITIVE).matcher_str(input).matches(),
                "Expected to match: '{input}' =~ /{pattern}/"
            );
        }
    }

    for input in ["\u{01c7}", "\u{01c8}", "\u{01c9}"] {
        for pattern in [
            "\u{01c7}",
            "\u{01c8}",
            "\u{01c9}",
            "[\u{01c7}\u{01c8}]",
            "[\u{01c7}\u{01c9}]",
            "[\u{01c8}\u{01c9}]",
            "[\u{01c7}-\u{01c8}]",
            "[\u{01c8}-\u{01c9}]",
            "[\u{01c7}-\u{01c9}]",
            "\\p{Lower}",
            "\\p{Ll}",
            "\\p{IsLl}",
            "\\p{gc=Ll}",
            "\\p{general_category=Ll}",
            "\\p{IsLowercase}",
            "\\p{javaLowerCase}",
            "\\p{Upper}",
            "\\p{Lu}",
            "\\p{IsLu}",
            "\\p{gc=Lu}",
            "\\p{general_category=Lu}",
            "\\p{IsUppercase}",
            "\\p{javaUpperCase}",
            "\\p{Lt}",
            "\\p{IsLt}",
            "\\p{gc=Lt}",
            "\\p{general_category=Lt}",
            "\\p{IsTitlecase}",
            "\\p{javaTitleCase}",
            "[\\p{Lower}]",
            "[\\p{Ll}]",
            "[\\p{IsLl}]",
            "[\\p{gc=Ll}]",
            "[\\p{general_category=Ll}]",
            "[\\p{IsLowercase}]",
            "[\\p{javaLowerCase}]",
            "[\\p{Upper}]",
            "[\\p{Lu}]",
            "[\\p{IsLu}]",
            "[\\p{gc=Lu}]",
            "[\\p{general_category=Lu}]",
            "[\\p{IsUppercase}]",
            "[\\p{javaUpperCase}]",
            "[\\p{Lt}]",
            "[\\p{IsLt}]",
            "[\\p{gc=Lt}]",
            "[\\p{general_category=Lt}]",
            "[\\p{IsTitlecase}]",
            "[\\p{javaTitleCase}]",
        ] {
            assert!(
                pf(pattern, CASE_INSENSITIVE | UNICODE_CHARACTER_CLASS)
                    .matcher_str(input)
                    .matches(),
                "Expected to match: '{input}' =~ /{pattern}/"
            );
        }
    }
}

// Java (JDK): RegExTest.surrogatePairOverlapRegion
#[test]
fn surrogate_pair_overlap_region() {
    let input = vec![0xd801u16, 0xdc37];
    let p1 = p(".+");
    let mut m = p1.matcher(input.clone());
    m.region(0, 1);
    let ok = m.find();
    assert!(
        ok && m.group(0).unwrap() == Some(input[0..1].to_vec()),
        "expected to match the first char"
    );
    assert!(m.hit_end(), "Expected m.hitEnd() == true");

    let p2 = p(".*(.)");
    let mut m = p2.matcher(input.clone());
    m.region(1, 2);
    let ok = m.find();
    assert!(
        ok && m.group(0).unwrap() == Some(input[1..2].to_vec())
            && m.group(1).unwrap() == Some(input[1..2].to_vec()),
        "expected to match the second char"
    );
}

// Java (JDK): RegExTest.droppedClassesWithIntersection
#[test]
fn dropped_classes_with_intersection() {
    let rx = "[A-Z&&[A-Z]0-9]";
    let ry = "[A-Z&&[A-F][G-Z]0-9]";
    // IntStream.range('A', 'Z') and ('0', '9'): the last one excluded
    let letter_chars_match = ('A'..'Z').all(|c| {
        let c = c.to_string();
        string_matches(&c, rx) && string_matches(&c, ry)
    });
    let digit_chars_dont_match = !('0'..'9').any(|c| {
        let c = c.to_string();
        string_matches(&c, rx) && string_matches(&c, ry)
    });
    assert!(
        letter_chars_match,
        "Compiling intersection pattern is dropping a character class in its matcher"
    );
    assert!(
        digit_chars_dont_match,
        "Compiling intersection pattern is matching digits where it should not"
    );
}

// Java (JDK): RegExTest.errorMessageCaretIndentation
#[test]
fn error_message_caret_indentation() {
    let message = syntax_message("\t**");
    assert!(message.contains("\n\t ^"), "{message:?}");
}

// Java (JDK): RegExTest.unescapedBackslash
#[test]
fn unescaped_backslash() {
    let message = syntax_message("\\");
    assert!(
        message.contains("Unescaped trailing backslash"),
        "{message}"
    );
}

// Java (JDK): RegExTest.badIntersectionSyntax
#[test]
fn bad_intersection_syntax() {
    let message = syntax_message("[\u{02dc}\\H +F&&]");
    assert!(message.contains("Bad intersection syntax"), "{message}");
}

/// `cpMatches(p, cp, boundary)`.
// Java (JDK): RegExTest.cpMatches
fn cp_matches(p: &Pattern, cp: i32, boundary: bool) -> bool {
    let mut cp_string: Vec<u16> = Vec::new();
    if cp < 0x10000 {
        cp_string.push(cp as u16);
    } else {
        let v = cp - 0x10000;
        cp_string.push((0xD800 + (v >> 10)) as u16);
        cp_string.push((0xDC00 + (v & 0x3FF)) as u16);
    }
    if boundary {
        let mut s = w(";");
        s.extend(cp_string);
        p.matcher(s).matches()
    } else {
        p.matcher(cp_string).matches()
    }
}

// Java (JDK): RegExTest.wordBoundaryInconsistencies
#[test]
fn word_boundary_inconsistencies() {
    let basic_word_char_pattern = p("\\w");
    let basic_word_char_boundary_pattern = pf(";\\b.", DOTALL);
    let unicode_word_char_pattern = pf("\\w", UNICODE_CHARACTER_CLASS);
    let unicode_word_char_boundary_pattern = pf(";\\b.", DOTALL | UNICODE_CHARACTER_CLASS);

    // basic pattern comparison
    for cp in 0..=0x10FFFF {
        assert_eq!(
            cp_matches(&basic_word_char_pattern, cp, false),
            cp_matches(&basic_word_char_boundary_pattern, cp, true),
            "Codepoint: {cp}"
        );
        assert_eq!(
            cp_matches(&unicode_word_char_pattern, cp, false),
            cp_matches(&unicode_word_char_boundary_pattern, cp, true),
            "Codepoint: {cp}"
        );
    }
}

// Java (JDK): RegExTest.prematureHitEndInNFCCharProperty
#[test]
fn premature_hit_end_in_nfc_char_property() {
    let test_input = "a1a1";
    let pat1 = pf("(a+|1+)", CANON_EQ);
    let pat2 = pf("([a]+|[1]+)", CANON_EQ);
    let mut matcher1 = pat1.matcher_str(test_input);
    let mut matcher2 = pat2.matcher_str(test_input);

    let mut results1 = Vec::new();
    let mut results2 = Vec::new();

    while matcher1.find() {
        results1.push(matcher1.hit_end());
    }

    while matcher2.find() {
        results2.push(matcher2.hit_end());
    }

    assert_eq!(results1, results2);
}

// Java (JDK): RegExTest.iOOBForCIBackrefs
#[test]
fn i_oob_for_ci_backrefs() {
    let line = "\u{1f495}\u{1f495}\u{1f495}";
    let pattern2 = p("(?i)(.)\\1{2,}");
    assert!(pattern2.matcher_str(line).find());
}
