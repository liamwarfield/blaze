//! `java.lang.Character.digit(char, int)` of the JDK 25.0.2 that the pinned Bazel embeds, for
//! the JDK number parsers that are ported (`Long.parseUnsignedLong` in
//! `profiler::network_metrics_collector`). The table lives in `blaze_protos::jdk` (which
//! `JsonFormat`'s parser needs and which cannot depend on this crate); the tests here check it
//! against the JDK general-category table of `java_regex`.

/// `Character.digit(char ch, int radix)`.
// Java (JDK): java/lang/Character.java Character.digit(char, int)
pub use blaze_protos::jdk::character_digit as digit;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::java_regex::java_char::{DECIMAL_DIGIT_NUMBER, get_type};

    #[test]
    fn the_digit_runs_are_the_decimal_digits_of_the_jdk_tables() {
        // In radix 10 the letters are worth 10 and more, so the units with a value are exactly
        // the decimal digits; and each run of ten counts 0 to 9 from its first unit.
        for unit in 0..=u16::MAX {
            let nd = get_type(i32::from(unit)) == DECIMAL_DIGIT_NUMBER;
            assert_eq!(nd, digit(unit, 10).is_some(), "U+{unit:04X}");
            if let Some(d) = digit(unit, 10) {
                let zero = unit - d as u16;
                assert_eq!(digit(zero, 10), Some(0), "U+{unit:04X}");
                assert!(
                    (zero..unit).all(|u| get_type(i32::from(u)) == DECIMAL_DIGIT_NUMBER),
                    "U+{unit:04X}"
                );
            }
        }
    }

    /// Values from `Long.parseUnsignedLong` on the oracle's JDK 25.0.2
    /// (`~/.cache/blaze/work/sweep-2/probe-1213b/long-oracle-jdk.txt`, `long2-oracle-jdk.txt`):
    /// "٠١" is 1, "᪀᪐༩" is 9, fullwidth digits count, and superscript
    /// two, vulgar fraction one fifth, Roman numeral twelve, Ethiopic digit one (all numbers but
    /// not Nd), fullwidth A, Latin a and NUL are no decimal digits.
    #[test]
    fn decimal_digits_the_oracle_jdk_accepts() {
        for (ch, want) in [
            ('0', Some(0)),
            ('9', Some(9)),
            ('\u{660}', Some(0)),
            ('\u{661}', Some(1)),
            ('\u{669}', Some(9)),
            ('\u{1a80}', Some(0)),
            ('\u{1a90}', Some(0)),
            ('\u{f29}', Some(9)),
            ('\u{ff11}', Some(1)),
            ('\u{b2}', None),
            ('\u{2155}', None),
            ('\u{216b}', None),
            ('\u{1369}', None),
            ('\u{ff21}', None),
            ('a', None),
            ('\u{0}', None),
        ] {
            assert_eq!(digit(ch as u16, 10), want, "U+{:04X}", ch as u32);
        }
    }

    /// `Character.digit`'s javadoc: a Latin letter (ASCII or fullwidth) is worth 10 to 35 and
    /// counts when that is below the radix; a radix outside 2..=36 gives -1.
    #[test]
    fn letters_count_from_ten_below_the_radix() {
        assert_eq!(digit(u16::from(b'a'), 16), Some(10));
        assert_eq!(digit(u16::from(b'Z'), 36), Some(35));
        assert_eq!(digit(0xFF41, 11), Some(10));
        assert_eq!(digit(u16::from(b'g'), 16), None);
        assert_eq!(digit(u16::from(b'1'), 1), None);
        assert_eq!(digit(u16::from(b'1'), 37), None);
    }
}
