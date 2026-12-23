//! Port of the build-setting part of `analysis/config/CoreOptionConverters.java`:
//! `BUILD_SETTING_CONVERTERS` (the converters that parse the string form of a Starlark build
//! setting value: on the command line, in `config_setting(flag_values)` and in platform `flags`),
//! its private `StarlarkIntConverter` and `StringSetConverter`, and `StarlarkInt.parse`.
//!
//! PORT: Java keys `BUILD_SETTING_CONVERTERS` by `packages.Type`; this crate does not depend on
//! the packages crate, so the map lookup (`BUILD_SETTING_CONVERTERS.get(type)`) is
//! `blaze_analysis::config::starlark_transition::build_setting_converter(type)`, which returns
//! one of the [`BuildSettingConverter`]s defined here. The option converters shared with native
//! flags (`LabelConverter`, `LabelListConverter`) stay in `blaze_optdefs::fragment::converters`.

use blaze_optdefs::fragment::converters::{LabelConverter, LabelListConverter};
use blaze_options::{
    BooleanConverter, CommaSeparatedOptionListConverter, ConversionContext, OptionsParsingException,
};

use crate::build_options::StarlarkOptionValue;

/// Java `NumberFormatException` (its message).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct NumberFormatException(pub String);

// Java: net/starlark/java/eval/StarlarkInt.java:99 StarlarkInt.parse
/// Returns the int denoted by a literal string in the specified base, as if by the Starlark
/// expression `int(s, base)`. Unbounded, as Java's `StarlarkInt`
/// ([`StarlarkOptionValue::of_starlark_int`] picks the representation).
pub fn starlark_int_parse(s: &str, base: i32) -> Result<num_bigint::BigInt, NumberFormatException> {
    let string_for_errors = s;
    let mut base = base;

    if s.is_empty() {
        return Err(NumberFormatException("empty string".to_string()));
    }

    // +/- prefix?
    let mut is_negative = false;
    let mut s = s;
    // Java: s.charAt(0) (a UTF-16 unit; '+' and '-' are single units).
    if let Some(rest) = s.strip_prefix('+') {
        s = rest;
    } else if let Some(rest) = s.strip_prefix('-') {
        s = rest;
        is_negative = true;
    }

    let mut digits = s;
    let mut prefix_stripped = false;

    // 0b 0o 0x prefix?
    let mut chars = s.chars();
    if let (Some('0'), Some(c)) = (chars.next(), chars.next()) {
        let prefix_base = match c {
            'b' | 'B' => 2,
            'o' | 'O' => 8,
            'x' | 'X' => 16,
            _ => 0,
        };
        if prefix_base != 0 {
            if base == 0 || base == prefix_base {
                base = prefix_base;
                digits = &s[2..]; // strip prefix
                prefix_stripped = true;
            }
        }
    }

    // No prefix, no base? Use decimal.
    if !prefix_stripped && base == 0 {
        // Don't infer base when input starts with '0' due to octal/decimal ambiguity.
        if s.chars().count() > 1 && s.starts_with('0') {
            return Err(NumberFormatException(format!(
                "cannot infer base when string begins with a 0: {}",
                blaze_starlark::printer::quote(string_for_errors)
            )));
        }
        base = 10;
    }
    if !(2..=36).contains(&base) {
        return Err(NumberFormatException(format!(
            "invalid base {} (want 2 <= base <= 36)",
            base
        )));
    }

    let invalid_literal = || {
        NumberFormatException(format!(
            "invalid base-{} literal: {}",
            base,
            blaze_starlark::printer::quote(string_for_errors)
        ))
    };

    // Do not allow Long.parseLong and new BigInteger to accept another +/- sign.
    if digits.starts_with('+') || digits.starts_with('-') {
        return Err(invalid_literal());
    }

    // Long.parseLong(digits, base), then new BigInteger(digits, base).
    if digits.is_empty() {
        return Err(invalid_literal());
    }
    // StarlarkInt.of(Long.parseLong(...)) or StarlarkInt.of(new BigInteger(...)): one value of
    // any size (StarlarkInt.Int32, Int64 or Big; the caller picks the representation).
    let mut magnitude = num_bigint::BigInt::from(0);
    for c in digits.chars() {
        // Long.parseLong and BigInteger read UTF-16 units: a char beyond the BMP is two
        // surrogates, which are no digits.
        let digit = match u16::try_from(c as u32)
            .ok()
            .and_then(|unit| java_character_digit(unit, base as u32))
        {
            Some(d) => d,
            None => return Err(invalid_literal()),
        };
        magnitude = magnitude * base + digit;
    }
    // return isNegative ? StarlarkInt.uminus(result) : result;
    Ok(if is_negative { -magnitude } else { magnitude })
}

/// The first code point of each run of ten decimal digits (general category Nd) in the Basic
/// Multilingual Plane, in Unicode 16.0, the version of the JDK 25 that the pinned Bazel embeds.
/// Generated with Python 3.14's `unicodedata` (also Unicode 16.0): every Nd code point below
/// U+10000 is one of these runs, and its digit value is its offset in the run.
const BMP_DECIMAL_DIGIT_ZEROS: [u16; 37] = [
    0x0030, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6,
    0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80,
    0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
    0xFF10,
];

/// Java `Character.digit(char ch, int radix)`: the value of `ch` in `radix` (a decimal digit,
/// a Latin letter A-Z or a-z, or a fullwidth Latin letter), or `None` (Java -1) when `ch` has
/// none or it is not below `radix`.
// Java (JDK): java/lang/Character.java Character.digit
fn java_character_digit(ch: u16, radix: u32) -> Option<u32> {
    if !(2..=36).contains(&radix) {
        return None;
    }
    let unit = u32::from(ch);
    let value = match unit {
        0x41..=0x5A => unit - 0x41 + 10,
        0x61..=0x7A => unit - 0x61 + 10,
        0xFF21..=0xFF3A => unit - 0xFF21 + 10,
        0xFF41..=0xFF5A => unit - 0xFF41 + 10,
        _ => BMP_DECIMAL_DIGIT_ZEROS
            .iter()
            .map(|&zero| u32::from(zero))
            .find(|&zero| (zero..zero + 10).contains(&unit))
            .map(|zero| unit - zero)?,
    };
    (value < radix).then_some(value)
}

// Java: com/google/devtools/build/lib/analysis/config/CoreOptionConverters.java:76 CoreOptionConverters.BUILD_SETTING_CONVERTERS
/// The converters used for `BuildSetting` value parsing (the values of
/// `BUILD_SETTING_CONVERTERS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuildSettingConverter {
    /// `INTEGER`: `StarlarkIntConverter`.
    StarlarkInt,
    /// `BOOLEAN`: `Converters.BooleanConverter`.
    Boolean,
    /// `STRING`: `Converters.StringConverter`.
    String,
    /// `STRING_LIST`: `Converters.CommaSeparatedOptionListConverter`.
    CommaSeparatedOptionList,
    /// `STRING_SET`: `StringSetConverter`.
    StringSet,
    /// `LABEL` and `NODEP_LABEL`: `LabelConverter`.
    Label,
    /// `LABEL_LIST`: `LabelListConverter`.
    LabelList,
}

impl BuildSettingConverter {
    /// `converter.convert(input, conversionContext)`: the Java object the converter returns, in
    /// its `BuildOptions` form.
    pub fn convert(
        &self,
        input: &str,
        conversion_context: Option<&ConversionContext>,
    ) -> Result<StarlarkOptionValue, OptionsParsingException> {
        match self {
            // Java: com/google/devtools/build/lib/analysis/config/CoreOptionConverters.java:112 CoreOptionConverters.StarlarkIntConverter.convert
            BuildSettingConverter::StarlarkInt => {
                // Note that Starlark rule attribute values are currently restricted to the
                // signed 32-bit range, but Starlark-based flags may take on any integer value.
                match starlark_int_parse(input, 0) {
                    Ok(i) => Ok(StarlarkOptionValue::of_starlark_int(i)),
                    Err(ex) => Err(OptionsParsingException::new(format!(
                        "invalid int: {}",
                        ex.0
                    ))),
                }
            }
            BuildSettingConverter::Boolean => Ok(StarlarkOptionValue::Bool(
                BooleanConverter.convert_bool(Some(input))?,
            )),
            BuildSettingConverter::String => Ok(StarlarkOptionValue::Str(input.to_string())),
            // An ImmutableList<String>.
            BuildSettingConverter::CommaSeparatedOptionList => Ok(StarlarkOptionValue::list(
                CommaSeparatedOptionListConverter
                    .convert_list(input)?
                    .into_iter()
                    .map(StarlarkOptionValue::Str)
                    .collect(),
            )),
            // Java: com/google/devtools/build/lib/analysis/config/CoreOptionConverters.java:98 CoreOptionConverters.StringSetConverter.convert
            // ImmutableSet.copyOf(result).
            BuildSettingConverter::StringSet => Ok(StarlarkOptionValue::set(
                CommaSeparatedOptionListConverter
                    .convert_list(input)?
                    .into_iter()
                    .map(StarlarkOptionValue::Str)
                    .collect(),
            )),
            BuildSettingConverter::Label => Ok(StarlarkOptionValue::Label(
                LabelConverter.convert_label(input, conversion_context)?,
            )),
            // An ImmutableList<Label>.
            BuildSettingConverter::LabelList => Ok(StarlarkOptionValue::list(
                LabelListConverter
                    .convert_list(input, conversion_context)?
                    .into_iter()
                    .map(StarlarkOptionValue::Label)
                    .collect(),
            )),
        }
    }

    /// `converter.getTypeDescription()`.
    pub fn get_type_description(&self) -> &'static str {
        match self {
            BuildSettingConverter::StarlarkInt => "an int",
            BuildSettingConverter::Boolean => "a boolean",
            BuildSettingConverter::String => "a string",
            BuildSettingConverter::CommaSeparatedOptionList => "comma-separated list of options",
            BuildSettingConverter::StringSet => "comma-separated set of strings",
            BuildSettingConverter::Label | BuildSettingConverter::LabelList => {
                "a build target label"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(s: &str) -> String {
        starlark_int_parse(s, 0).unwrap_err().0
    }

    // Expected values: net/starlark/java/eval/StarlarkInt.java:99 StarlarkInt.parse (the Java
    // algorithm and its messages) and src/test/java/net/starlark/java/eval/testdata/int.star
    // (`int("0x10", 0)`, `int("010", 0)`, `int("")`).
    #[test]
    fn starlark_int_parse_base_0() {
        assert_eq!(starlark_int_parse("7", 0), Ok(num_bigint::BigInt::from(7)));
        assert_eq!(starlark_int_parse("0", 0), Ok(num_bigint::BigInt::from(0)));
        assert_eq!(
            starlark_int_parse("-12", 0),
            Ok(num_bigint::BigInt::from(-12))
        );
        assert_eq!(
            starlark_int_parse("+12", 0),
            Ok(num_bigint::BigInt::from(12))
        );
        assert_eq!(
            starlark_int_parse("0x10", 0),
            Ok(num_bigint::BigInt::from(16))
        );
        assert_eq!(
            starlark_int_parse("0XfF", 0),
            Ok(num_bigint::BigInt::from(255))
        );
        assert_eq!(
            starlark_int_parse("-0x10", 0),
            Ok(num_bigint::BigInt::from(-16))
        );
        assert_eq!(
            starlark_int_parse("0o17", 0),
            Ok(num_bigint::BigInt::from(15))
        );
        assert_eq!(
            starlark_int_parse("0b101", 0),
            Ok(num_bigint::BigInt::from(5))
        );
        assert_eq!(
            starlark_int_parse("9223372036854775807", 0),
            Ok(num_bigint::BigInt::from(i64::MAX))
        );
        assert_eq!(
            starlark_int_parse("-9223372036854775808", 0),
            Ok(num_bigint::BigInt::from(i64::MIN))
        );
        // Beyond 64 bits, as Java's StarlarkInt (StarlarkInt.Big): the oracle accepts
        // `--//ud:i=99999999999999999999` and prints it back (ws-oracle/ud).
        assert_eq!(
            starlark_int_parse("99999999999999999999", 0),
            Ok("99999999999999999999"
                .parse::<num_bigint::BigInt>()
                .unwrap())
        );
        assert_eq!(
            StarlarkOptionValue::of_starlark_int(
                starlark_int_parse("99999999999999999999", 0).unwrap()
            )
            .java_to_string(),
            "99999999999999999999"
        );
        assert_eq!(
            StarlarkOptionValue::of_starlark_int(starlark_int_parse("-0x10", 0).unwrap()),
            StarlarkOptionValue::Int(-16)
        );
    }

    #[test]
    fn starlark_int_parse_errors() {
        assert_eq!(err(""), "empty string");
        assert_eq!(
            err("010"),
            "cannot infer base when string begins with a 0: \"010\""
        );
        assert_eq!(
            err("-010"),
            "cannot infer base when string begins with a 0: \"-010\""
        );
        assert_eq!(err("abc"), "invalid base-10 literal: \"abc\"");
        assert_eq!(err(" 5"), "invalid base-10 literal: \" 5\"");
        assert_eq!(err("5 "), "invalid base-10 literal: \"5 \"");
        assert_eq!(err("--5"), "invalid base-10 literal: \"--5\"");
        assert_eq!(err("-"), "invalid base-10 literal: \"-\"");
        assert_eq!(err("0x"), "invalid base-16 literal: \"0x\"");
        assert_eq!(err("0xg"), "invalid base-16 literal: \"0xg\"");
        assert_eq!(err("0b2"), "invalid base-2 literal: \"0b2\"");
    }

    // Expected: the oracle (`cquery //ud:i --//ud:i=<v>` on an int build setting,
    // ~/.cache/blaze/work/config-cluster/ws-oracle/ud) rejects every non-ASCII value: `١٢`,
    // `１２`, `0xＦＦ`, `ＦＦ`, `𝟙`, `²`, `꘣` all give "'<v>' is not a int". The command line is
    // an internal string (one char per byte), and no Latin-1 char is a digit to Character.digit.
    #[test]
    fn starlark_int_parse_non_ascii_command_line_values() {
        for v in ["١٢", "１２", "ＦＦ", "𝟙", "²", "꘣"] {
            let internal = blaze_util::string_encoding::unicode_to_internal(v);
            assert_eq!(
                err(&internal),
                format!(
                    "invalid base-10 literal: {}",
                    blaze_starlark::printer::quote(&internal)
                ),
                "{v}"
            );
        }
        let internal = blaze_util::string_encoding::unicode_to_internal("0xＦＦ");
        assert_eq!(
            err(&internal),
            format!(
                "invalid base-16 literal: {}",
                blaze_starlark::printer::quote(&internal)
            )
        );
    }

    // Java `Character.digit(char, radix)` on the units the table and the letter ranges cover.
    #[test]
    fn java_character_digit_ranges() {
        assert_eq!(java_character_digit(u16::from(b'7'), 10), Some(7));
        assert_eq!(java_character_digit(u16::from(b'z'), 36), Some(35));
        assert_eq!(java_character_digit(u16::from(b'z'), 35), None);
        assert_eq!(java_character_digit(0x0663, 10), Some(3)); // ARABIC-INDIC DIGIT THREE
        assert_eq!(java_character_digit(0xFF19, 10), Some(9)); // FULLWIDTH DIGIT NINE
        assert_eq!(java_character_digit(0xFF26, 16), Some(15)); // FULLWIDTH LATIN CAPITAL F
        assert_eq!(java_character_digit(0xFF46, 16), Some(15)); // FULLWIDTH LATIN SMALL F
        assert_eq!(java_character_digit(0x00B2, 10), None); // SUPERSCRIPT TWO (No)
        assert_eq!(java_character_digit(0xD835, 10), None); // half of a surrogate pair
        assert_eq!(java_character_digit(u16::from(b'5'), 1), None);
    }

    #[test]
    fn starlark_int_parse_explicit_base() {
        assert_eq!(
            starlark_int_parse("ff", 16),
            Ok(num_bigint::BigInt::from(255))
        );
        assert_eq!(
            starlark_int_parse("0xff", 16),
            Ok(num_bigint::BigInt::from(255))
        );
        assert_eq!(
            starlark_int_parse("010", 8),
            Ok(num_bigint::BigInt::from(8))
        );
        assert_eq!(
            starlark_int_parse("1", 1).unwrap_err().0,
            "invalid base 1 (want 2 <= base <= 36)"
        );
    }

    // Expected values: the converters of CoreOptionConverters.BUILD_SETTING_CONVERTERS
    // (CommaSeparatedOptionListConverter: "" is the empty list; BooleanConverter's
    // representations) and the class-specific toString() of their results.
    #[test]
    fn build_setting_converters_convert() {
        assert_eq!(
            BuildSettingConverter::StarlarkInt.convert("0x10", None),
            Ok(StarlarkOptionValue::Int(16))
        );
        assert_eq!(
            BuildSettingConverter::StarlarkInt
                .convert("abc", None)
                .unwrap_err()
                .get_message(),
            "invalid int: invalid base-10 literal: \"abc\""
        );
        assert_eq!(
            BuildSettingConverter::Boolean.convert("0", None),
            Ok(StarlarkOptionValue::Bool(false))
        );
        assert_eq!(
            BuildSettingConverter::Boolean
                .convert("maybe", None)
                .unwrap_err()
                .get_message(),
            "'maybe' is not a boolean"
        );
        assert_eq!(
            BuildSettingConverter::String.convert("a,b", None),
            Ok(StarlarkOptionValue::Str("a,b".to_string()))
        );
        let list = BuildSettingConverter::CommaSeparatedOptionList
            .convert("a,b", None)
            .unwrap();
        assert_eq!(list.java_to_string(), "[a, b]");
        let empty = BuildSettingConverter::CommaSeparatedOptionList
            .convert("", None)
            .unwrap();
        assert_eq!(empty, StarlarkOptionValue::list(Vec::new()));
        let set = BuildSettingConverter::StringSet
            .convert("b,a,b", None)
            .unwrap();
        assert_eq!(set.java_to_string(), "[b, a]");
        assert_eq!(
            BuildSettingConverter::Label
                .convert("//pkg:t", None)
                .unwrap()
                .java_to_string(),
            "//pkg:t"
        );
    }
}
