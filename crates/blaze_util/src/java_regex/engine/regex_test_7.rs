//! RegExTest (JDK 25.0.2), seventh part: the `appendReplacement` tests from
//! `stringBufferEscapedDollar` to `stringBuilderCheckIllegalArgumentException`, then
//! `substitutionBasher`, `substitutionBasher2`, `escapes`, `blankInput` and `bm`.
//!
//! Java's `StringBuffer` and `StringBuilder` overloads of `appendReplacement` and `appendTail`
//! are one method here (the buffer is a `Vec<u16>`); each Java test keeps its own test.
// Java (JDK): test/jdk/java/util/regex/RegExTest.java RegExTest

use super::CASE_INSENSITIVE;
use super::matcher::{Matcher, MatcherError};
use super::regex_test::*;
use super::regex_test_2::JavaRandom;

type Ts = fn(&str) -> Vec<u16>;
const BMP: Ts = w;
const SUPP: Ts = to_supplementaries;

/// `appendReplacement` before any match throws IllegalStateException.
fn ise_before_find(m: &mut Matcher<'_>, replacement: &[u16]) {
    let mut result = Vec::new();
    assert!(matches!(
        m.append_replacement(&mut result, replacement),
        Err(MatcherError::IllegalState(_))
    ));
}

/// The literal test: `blah` in `zzzblahzzz` replaced by `blech`.
fn literal(ts: Ts) {
    let p = pu(&ts("blah"), 0);
    let mut m = p.matcher(ts("zzzblahzzz"));
    let mut result = Vec::new();
    ise_before_find(&mut m, &ts("blech"));
    m.find();
    m.append_replacement(&mut result, &ts("blech")).unwrap();
    assert_eq!(result, ts("zzzblech"));
    m.append_tail(&mut result).unwrap();
    assert_eq!(result, ts("zzzblechzzz"));
}

/// `(ab)(cd)*` in `zzzabcdzzz` replaced by `$1`.
fn with_groups(ts: Ts) {
    let p = pu(&ts("(ab)(cd)*"), 0);
    let mut m = p.matcher(ts("zzzabcdzzz"));
    let mut result = Vec::new();
    ise_before_find(&mut m, &w("$1"));
    m.find();
    m.append_replacement(&mut result, &w("$1")).unwrap();
    assert_eq!(result, ts("zzzab"));
    m.append_tail(&mut result).unwrap();
    assert_eq!(result, ts("zzzabzzz"));
}

/// `(ab)(cd)*(ef)` in `zzzabcdcdefzzz` replaced by `$1w$2w$3` (given through `rs`).
fn three_groups(ts: Ts, rs: Ts) {
    let p = pu(&ts("(ab)(cd)*(ef)"), 0);
    let mut m = p.matcher(ts("zzzabcdcdefzzz"));
    let mut result = Vec::new();
    ise_before_find(&mut m, &rs("$1w$2w$3"));
    m.find();
    m.append_replacement(&mut result, &rs("$1w$2w$3")).unwrap();
    assert_eq!(result, ts("zzzabwcdwef"));
    m.append_tail(&mut result).unwrap();
    assert_eq!(result, ts("zzzabwcdwefzzz"));
}

/// Three matches of `(ab)(cd*)`, the middle one skipped.
fn three_matches(ts: Ts) {
    let p = pu(&ts("(ab)(cd*)"), 0);
    let mut m = p.matcher(ts("zzzabcdzzzabcddzzzabcdzzz"));
    let mut result = Vec::new();
    ise_before_find(&mut m, &w("$1"));
    m.find();
    m.append_replacement(&mut result, &w("$1")).unwrap();
    assert_eq!(result, ts("zzzab"));
    m.find();
    m.find();
    m.append_replacement(&mut result, &w("$2")).unwrap();
    assert_eq!(result, ts("zzzabzzzabcddzzzcd"));
    m.append_tail(&mut result).unwrap();
    assert_eq!(result, ts("zzzabzzzabcddzzzcdzzz"));
}

/// An escaped `$` is copied as it is.
fn escaped_dollar(ts: Ts) {
    let p = pu(&ts("(ab)(cd)*(ef)"), 0);
    let mut m = p.matcher(ts("zzzabcdcdefzzz"));
    let mut result = Vec::new();
    m.find();
    m.append_replacement(&mut result, &ts("$1w\\$2w$3"))
        .unwrap();
    assert_eq!(result, ts("zzzabw$2wef"));
    m.append_tail(&mut result).unwrap();
    assert_eq!(result, ts("zzzabw$2wefzzz"));
}

/// A reference to a group that does not exist throws IndexOutOfBoundsException.
fn nonexistent_group(ts: Ts) {
    let p = pu(&ts("(ab)(cd)*(ef)"), 0);
    let mut m = p.matcher(ts("zzzabcdcdefzzz"));
    let mut result = Vec::new();
    m.find();
    assert!(matches!(
        m.append_replacement(&mut result, &ts("$1w$5w$3")),
        Err(MatcherError::IndexOutOfBounds(_))
    ));
}

/// `$11` names group 11.
fn double_digit(ts: Ts) {
    let p = p("(1)(2)(3)(4)(5)(6)(7)(8)(9)(10)(11)");
    let mut m = p.matcher(ts("zzz123456789101112zzz"));
    let mut result = Vec::new();
    m.find();
    m.append_replacement(&mut result, &ts("$1w$11w$3")).unwrap();
    assert_eq!(result, ts("zzz1w11w3"));
}

/// `$15` backs off to `$1` and `5` when there are only three groups.
fn backoff(ts: Ts) {
    let p = pu(&ts("(ab)(cd)*(ef)"), 0);
    let mut m = p.matcher(ts("zzzabcdcdefzzz"));
    let mut result = Vec::new();
    m.find();
    m.append_replacement(&mut result, &ts("$1w$15w$3")).unwrap();
    assert_eq!(result, ts("zzzabwab5wef"));
}

/// Nothing is appended when the replacement throws IllegalArgumentException.
fn append_exception() {
    let p = p("(abc)");
    let mut m = p.matcher_str("abcd");
    let mut result = Vec::new();
    m.find();
    assert!(matches!(
        m.append_replacement(&mut result, &w("xyz$g")),
        Err(MatcherError::IllegalArgument(_))
    ));
    assert_eq!(result.len(), 0);
}

// Java (JDK): RegExTest.stringBufferEscapedDollar
#[test]
fn string_buffer_escaped_dollar() {
    escaped_dollar(BMP);
}

// Java (JDK): RegExTest.stringBufferNonExistentGroup
#[test]
fn string_buffer_non_existent_group() {
    nonexistent_group(BMP);
}

// Java (JDK): RegExTest.stringBufferCheckDoubleDigitGroupReferences
#[test]
fn string_buffer_check_double_digit_group_references() {
    double_digit(BMP);
}

// Java (JDK): RegExTest.stringBufferBackoff
#[test]
fn string_buffer_backoff() {
    backoff(BMP);
}

// Java (JDK): RegExTest.stringBufferSupplementaryCharacter
#[test]
fn string_buffer_supplementary_character() {
    literal(SUPP);
}

// Java (JDK): RegExTest.stringBufferSubstitutionWithGroups
#[test]
fn string_buffer_substitution_with_groups() {
    with_groups(SUPP);
}

// Java (JDK): RegExTest.stringBufferSubstituteWithThreeGroups
#[test]
fn string_buffer_substitute_with_three_groups() {
    three_groups(SUPP, SUPP);
}

// Java (JDK): RegExTest.stringBufferWithGroupsAndThreeMatches
#[test]
fn string_buffer_with_groups_and_three_matches() {
    three_matches(SUPP);
}

// Java (JDK): RegExTest.stringBufferEnsureDollarIgnored
#[test]
fn string_buffer_ensure_dollar_ignored() {
    escaped_dollar(SUPP);
}

// Java (JDK): RegExTest.stringBufferCheckNonexistentGroupReference
#[test]
fn string_buffer_check_nonexistent_group_reference() {
    nonexistent_group(SUPP);
}

// Java (JDK): RegExTest.stringBufferCheckSupplementalDoubleDigitGroupReferences
#[test]
fn string_buffer_check_supplemental_double_digit_group_references() {
    double_digit(SUPP);
}

// Java (JDK): RegExTest.stringBufferBackoffSupplemental
#[test]
fn string_buffer_backoff_supplemental() {
    backoff(SUPP);
}

// Java (JDK): RegExTest.stringBufferCheckAppendException
#[test]
fn string_buffer_check_append_exception() {
    append_exception();
}

// Java (JDK): RegExTest.stringBuilderSubstitutionWithLiteral
#[test]
fn string_builder_substitution_with_literal() {
    literal(BMP);
}

// Java (JDK): RegExTest.stringBuilderSubstitutionWithGroups
#[test]
fn string_builder_substitution_with_groups() {
    with_groups(BMP);
}

// Java (JDK): RegExTest.stringBuilderSubstitutionWithThreeGroups
#[test]
fn string_builder_substitution_with_three_groups() {
    three_groups(BMP, BMP);
}

// Java (JDK): RegExTest.stringBuilderSubstitutionThreeMatch
#[test]
fn string_builder_substitution_three_match() {
    three_matches(BMP);
}

// Java (JDK): RegExTest.stringBuilderSubtituteCheckEscapedDollar
#[test]
fn string_builder_subtitute_check_escaped_dollar() {
    escaped_dollar(BMP);
}

// Java (JDK): RegExTest.stringBuilderNonexistentGroupError
#[test]
fn string_builder_nonexistent_group_error() {
    nonexistent_group(BMP);
}

// Java (JDK): RegExTest.stringBuilderDoubleDigitGroupReferences
#[test]
fn string_builder_double_digit_group_references() {
    double_digit(BMP);
}

// Java (JDK): RegExTest.stringBuilderCheckBackoff
#[test]
fn string_builder_check_backoff() {
    backoff(BMP);
}

// Java (JDK): RegExTest.stringBuilderSupplementalLiteralSubstitution
#[test]
fn string_builder_supplemental_literal_substitution() {
    literal(SUPP);
}

// Java (JDK): RegExTest.stringBuilderSupplementalSubstitutionWithGroups
#[test]
fn string_builder_supplemental_substitution_with_groups() {
    with_groups(SUPP);
}

// Java (JDK): RegExTest.stringBuilderSupplementalSubstitutionThreeGroups
#[test]
fn string_builder_supplemental_substitution_three_groups() {
    three_groups(SUPP, SUPP);
}

// Java (JDK): RegExTest.stringBuilderSubstitutionSupplementalSkipMiddleThreeMatch
#[test]
fn string_builder_substitution_supplemental_skip_middle_three_match() {
    three_matches(SUPP);
}

// Java (JDK): RegExTest.stringBuilderSupplementalEscapedDollar
#[test]
fn string_builder_supplemental_escaped_dollar() {
    escaped_dollar(SUPP);
}

// Java (JDK): RegExTest.stringBuilderSupplementalNonExistentGroupError
#[test]
fn string_builder_supplemental_non_existent_group_error() {
    nonexistent_group(SUPP);
}

// Java (JDK): RegExTest.stringBuilderSupplementalCheckDoubleDigitGroupReferences
#[test]
fn string_builder_supplemental_check_double_digit_group_references() {
    double_digit(SUPP);
}

// Java (JDK): RegExTest.stringBuilderSupplementalCheckBackoff
#[test]
fn string_builder_supplemental_check_backoff() {
    backoff(SUPP);
}

// Java (JDK): RegExTest.stringBuilderCheckIllegalArgumentException
#[test]
fn string_builder_check_illegal_argument_exception() {
    append_exception();
}

/// `getRandomAlphaString(length)`.
// Java (JDK): RegExTest.getRandomAlphaString
pub(super) fn get_random_alpha_string(generator: &mut JavaRandom, length: i32) -> String {
    (0..length)
        .map(|_| (97 + generator.next_int_bound(26)) as u8 as char)
        .collect()
}

/// The body of `substitutionBasher` and `substitutionBasher2` (the same test).
fn substitution_basher_runs(seed: i64) {
    let mut generator = JavaRandom::new(seed);
    for _ in 0..1000 {
        // Create a base string to work in
        let leading_chars = generator.next_int_bound(10);
        let leading_string = get_random_alpha_string(&mut generator, leading_chars);
        let mut base_buffer = leading_string.clone();

        // Create 5 groups of random number of random chars
        // Create the string to substitute
        // Create the pattern string to search for
        let mut buffer_to_sub = String::new();
        let mut buffer_to_pat = String::new();
        let mut groups = Vec::new();
        for _ in 0..5 {
            let a_group_size = generator.next_int_bound(5) + 1;
            let g = get_random_alpha_string(&mut generator, a_group_size);
            buffer_to_sub.push_str(&g);
            buffer_to_pat.push('(');
            buffer_to_pat.push_str(&g);
            buffer_to_pat.push(')');
            groups.push(g);
        }

        // Place sub string into working string at random index
        base_buffer.push_str(&buffer_to_sub);

        // Append random chars to end
        let trailing_chars = generator.next_int_bound(10);
        let trailing_string = get_random_alpha_string(&mut generator, trailing_chars);
        base_buffer.push_str(&trailing_string);

        // Create test pattern and matcher
        let p = p(&buffer_to_pat);
        let mut m = p.matcher_str(&base_buffer);

        // Reject candidate if pattern happens to start early
        m.find();
        if m.start().unwrap() < leading_chars {
            continue;
        }

        // Reject candidate if more than one match
        if m.find() {
            continue;
        }

        // Construct a replacement string with :
        // random group + random string + random group
        let group_index1 = generator.next_int_bound(5);
        let random_mid_string = get_random_alpha_string(&mut generator, 5);
        let group_index2 = generator.next_int_bound(5);
        let replacement = format!(
            "${}{random_mid_string}${}",
            group_index1 + 1,
            group_index2 + 1
        );

        // Do the replacement
        let result = m.replace_all(&w(&replacement)).unwrap();

        // Construct expected result
        let expected_result = format!(
            "{leading_string}{}{random_mid_string}{}{trailing_string}",
            groups[group_index1 as usize], groups[group_index2 as usize]
        );

        // Check results
        assert_eq!(s(&result), expected_result);
    }
}

// Java (JDK): RegExTest.substitutionBasher
#[test]
fn substitution_basher() {
    substitution_basher_runs(0x5EED_0001);
}

// Java (JDK): RegExTest.substitutionBasher2
#[test]
fn substitution_basher2() {
    substitution_basher_runs(0x5EED_0002);
}

// Java (JDK): RegExTest.escapes
#[test]
fn escapes() {
    for regex in ["\\043", "\\x23", "\\u0023"] {
        let p = p(regex);
        let mut m = p.matcher_str("#");
        assert!(m.find(), "{regex}");
    }
}

// Java (JDK): RegExTest.blankInput
#[test]
fn blank_input() {
    for (regex, flags, found) in [
        ("abc", CASE_INSENSITIVE, false),
        ("a*", CASE_INSENSITIVE, true),
        ("abc", 0, false),
        ("a*", 0, true),
    ] {
        let p = pf(regex, flags);
        let mut m = p.matcher_str("");
        assert_eq!(m.find(), found, "{regex}");
    }
}

/// `sb.append(ch)` of a code point (`Character.toChars` for a supplementary one).
fn push_code_point(sb: &mut Vec<u16>, ch: i32) {
    let c = char::from_u32(ch as u32).expect("a scalar value");
    let mut buf = [0u16; 2];
    sb.extend_from_slice(c.encode_utf16(&mut buf));
}

// Java (JDK): RegExTest.doBnM
fn do_bn_m(generator: &mut JavaRandom, base_character: i32) {
    for _ in 0..100 {
        // Create a short pattern to search for
        let pattern_length = generator.next_int_bound(7) + 4;
        // As in Java, the buffer is not cleared when a pattern is retried.
        let mut pattern_buffer: Vec<u16> = Vec::new();
        let pattern = 'retry: loop {
            for _ in 0..pattern_length {
                let ch = base_character + generator.next_int_bound(26);
                push_code_point(&mut pattern_buffer, ch);
            }
            let pattern = pattern_buffer.clone();
            // Avoid patterns that start and end with the same substring
            // See JDK-6854417
            for x in 1..pattern.len() {
                if pattern.starts_with(&pattern[x..]) {
                    continue 'retry;
                }
            }
            break pattern;
        };

        let p = pu(&pattern, 0);

        // Create a buffer with random ASCII chars that does
        // not match the sample
        let mut m = p.matcher(Vec::new());
        let mut s = loop {
            let mut s = Vec::new();
            for _ in 0..100 {
                let ch = base_character + generator.next_int_bound(26);
                push_code_point(&mut s, ch);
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

// Java (JDK): RegExTest.bm
#[test]
fn bm() {
    let mut generator = JavaRandom::new(0x5EED_0003);
    do_bn_m(&mut generator, 'a' as i32);
    do_bn_m(&mut generator, 0x10000 - 10);
}
