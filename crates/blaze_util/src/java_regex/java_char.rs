//! `java.lang.Character` (JDK 25.0.2) as `java.util.regex` uses it, over the generated tables of
//! [`super::char_tables`] and [`super::case_table`]. Code points are `i32`, as in Java; a value
//! outside `0..=0x10FFFF` has no properties (Java's `getType` is `UNASSIGNED` there).
// Java (JDK): java/lang/Character.java Character

use super::case_table::JAVA_CASE;
use super::char_tables as t;

/// `Character.MIN_HIGH_SURROGATE`.
pub(crate) const MIN_HIGH_SURROGATE: i32 = 0xD800;
/// `Character.MAX_HIGH_SURROGATE`.
pub(crate) const MAX_HIGH_SURROGATE: i32 = 0xDBFF;
/// `Character.MIN_LOW_SURROGATE`.
pub(crate) const MIN_LOW_SURROGATE: i32 = 0xDC00;
/// `Character.MAX_LOW_SURROGATE`.
pub(crate) const MAX_LOW_SURROGATE: i32 = 0xDFFF;
/// `Character.MIN_SUPPLEMENTARY_CODE_POINT`.
pub(crate) const MIN_SUPPLEMENTARY_CODE_POINT: i32 = 0x10000;
/// `Character.MAX_CODE_POINT`.
pub(crate) const MAX_CODE_POINT: i32 = 0x10FFFF;

// `Character.getType` values.
pub(crate) const UNASSIGNED: i32 = 0;
pub(crate) const UPPERCASE_LETTER: i32 = 1;
pub(crate) const LOWERCASE_LETTER: i32 = 2;
pub(crate) const TITLECASE_LETTER: i32 = 3;
pub(crate) const MODIFIER_LETTER: i32 = 4;
pub(crate) const OTHER_LETTER: i32 = 5;
pub(crate) const NON_SPACING_MARK: i32 = 6;
pub(crate) const ENCLOSING_MARK: i32 = 7;
pub(crate) const COMBINING_SPACING_MARK: i32 = 8;
pub(crate) const DECIMAL_DIGIT_NUMBER: i32 = 9;
pub(crate) const LETTER_NUMBER: i32 = 10;
pub(crate) const OTHER_NUMBER: i32 = 11;
pub(crate) const SPACE_SEPARATOR: i32 = 12;
pub(crate) const LINE_SEPARATOR: i32 = 13;
pub(crate) const PARAGRAPH_SEPARATOR: i32 = 14;
pub(crate) const CONTROL: i32 = 15;
pub(crate) const FORMAT: i32 = 16;
pub(crate) const PRIVATE_USE: i32 = 18;
pub(crate) const SURROGATE: i32 = 19;
pub(crate) const DASH_PUNCTUATION: i32 = 20;
pub(crate) const START_PUNCTUATION: i32 = 21;
pub(crate) const END_PUNCTUATION: i32 = 22;
pub(crate) const CONNECTOR_PUNCTUATION: i32 = 23;
pub(crate) const OTHER_PUNCTUATION: i32 = 24;
pub(crate) const MATH_SYMBOL: i32 = 25;
pub(crate) const CURRENCY_SYMBOL: i32 = 26;
pub(crate) const MODIFIER_SYMBOL: i32 = 27;
pub(crate) const OTHER_SYMBOL: i32 = 28;
pub(crate) const INITIAL_QUOTE_PUNCTUATION: i32 = 29;
pub(crate) const FINAL_QUOTE_PUNCTUATION: i32 = 30;

fn valid(cp: i32) -> Option<u32> {
    (0..=MAX_CODE_POINT).contains(&cp).then_some(cp as u32)
}

/// Whether `cp` is in one of the sorted, disjoint `ranges`.
fn in_ranges(ranges: &[(u32, u32)], cp: i32) -> bool {
    let Some(cp) = valid(cp) else {
        return false;
    };
    match ranges.binary_search_by(|&(lo, hi)| {
        if hi < cp {
            std::cmp::Ordering::Less
        } else if lo > cp {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    }) {
        Ok(_) => true,
        Err(_) => false,
    }
}

/// The value of the run holding `cp` in a `(first code point, value)` run table.
fn run_value<T: Copy>(runs: &[(u32, T)], cp: u32) -> T {
    let i = runs.partition_point(|&(start, _)| start <= cp);
    runs[i - 1].1
}

/// `Character.getType(int)`.
pub(crate) fn get_type(cp: i32) -> i32 {
    match valid(cp) {
        Some(cp) => i32::from(run_value(t::GENERAL_CATEGORY, cp)),
        None => UNASSIGNED,
    }
}

/// `Character.toUpperCase(int)`.
pub(crate) fn to_upper_case(cp: i32) -> i32 {
    match valid(cp) {
        Some(c) => match JAVA_CASE.binary_search_by_key(&c, |&(x, _, _)| x) {
            Ok(i) => JAVA_CASE[i].1 as i32,
            Err(_) => cp,
        },
        None => cp,
    }
}

/// `Character.toLowerCase(int)`.
pub(crate) fn to_lower_case(cp: i32) -> i32 {
    match valid(cp) {
        Some(c) => match JAVA_CASE.binary_search_by_key(&c, |&(x, _, _)| x) {
            Ok(i) => JAVA_CASE[i].2 as i32,
            Err(_) => cp,
        },
        None => cp,
    }
}

macro_rules! properties {
    ($($(#[$doc:meta])* $name:ident => $table:ident;)*) => {$(
        $(#[$doc])*
        pub(crate) fn $name(cp: i32) -> bool {
            in_ranges(t::$table, cp)
        }
    )*};
}

properties! {
    /// `Character.isAlphabetic(int)`.
    is_alphabetic => ALPHABETIC;
    /// `Character.isIdeographic(int)`.
    is_ideographic => IDEOGRAPHIC;
    /// `Character.isLowerCase(int)`.
    is_lower_case => LOWER_CASE;
    /// `Character.isUpperCase(int)`.
    is_upper_case => UPPER_CASE;
    /// `Character.isTitleCase(int)`.
    is_title_case => TITLE_CASE;
    /// `Character.isDigit(int)`.
    is_digit => DIGIT;
    /// `Character.isDefined(int)`.
    is_defined => DEFINED;
    /// `Character.isLetter(int)`.
    is_letter => LETTER;
    /// `Character.isLetterOrDigit(int)`.
    is_letter_or_digit => LETTER_OR_DIGIT;
    /// `Character.isJavaIdentifierStart(int)`.
    is_java_identifier_start => JAVA_IDENTIFIER_START;
    /// `Character.isJavaIdentifierPart(int)`.
    is_java_identifier_part => JAVA_IDENTIFIER_PART;
    /// `Character.isUnicodeIdentifierStart(int)`.
    is_unicode_identifier_start => UNICODE_IDENTIFIER_START;
    /// `Character.isUnicodeIdentifierPart(int)`.
    is_unicode_identifier_part => UNICODE_IDENTIFIER_PART;
    /// `Character.isIdentifierIgnorable(int)`.
    is_identifier_ignorable => IDENTIFIER_IGNORABLE;
    /// `Character.isSpaceChar(int)`.
    is_space_char => SPACE_CHAR;
    /// `Character.isWhitespace(int)`.
    is_whitespace => WHITESPACE;
    /// `Character.isISOControl(int)`.
    is_iso_control => ISO_CONTROL;
    /// `Character.isMirrored(int)`.
    is_mirrored => MIRRORED;
    /// `Character.isEmoji(int)`.
    is_emoji => EMOJI;
    /// `Character.isEmojiPresentation(int)`.
    is_emoji_presentation => EMOJI_PRESENTATION;
    /// `Character.isEmojiModifier(int)`.
    is_emoji_modifier => EMOJI_MODIFIER;
    /// `Character.isEmojiModifierBase(int)`.
    is_emoji_modifier_base => EMOJI_MODIFIER_BASE;
    /// `Character.isEmojiComponent(int)`.
    is_emoji_component => EMOJI_COMPONENT;
    /// `Character.isExtendedPictographic(int)`.
    is_extended_pictographic => EXTENDED_PICTOGRAPHIC;
}

/// A `Character.UnicodeBlock` (its index in `BLOCK_NAMES`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UnicodeBlock(u16);

impl UnicodeBlock {
    /// `UnicodeBlock.of(int)`: `None` for a code point in no block.
    pub(crate) fn of(cp: i32) -> Option<UnicodeBlock> {
        let cp = valid(cp)?;
        let i = run_value(t::BLOCK_RUNS, cp);
        (i >= 0).then_some(UnicodeBlock(i as u16))
    }

    /// `UnicodeBlock.forName(name)`: `None` where Java throws `IllegalArgumentException`.
    // Java (JDK): java/lang/Character.java Character.UnicodeBlock.forName
    pub(crate) fn for_name(name: &str) -> Option<UnicodeBlock> {
        let key = java_to_upper_case_root(name);
        t::BLOCK_FOR_NAME
            .binary_search_by(|&(k, _)| k.cmp(key.as_str()))
            .ok()
            .map(|i| UnicodeBlock(t::BLOCK_FOR_NAME[i].1))
    }

    /// `toString()`.
    pub(crate) fn name(self) -> &'static str {
        t::BLOCK_NAMES[self.0 as usize]
    }
}

/// A `Character.UnicodeScript` (its ordinal).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UnicodeScript(u16);

impl UnicodeScript {
    /// `UnicodeScript.of(int)`; Java throws `IllegalArgumentException` for an invalid code
    /// point, which no caller here passes.
    pub(crate) fn of(cp: i32) -> UnicodeScript {
        let cp = valid(cp).unwrap_or_else(|| {
            panic!("java.lang.IllegalArgumentException: Not a valid Unicode code point: 0x{cp:X}")
        });
        UnicodeScript(run_value(t::SCRIPT_RUNS, cp))
    }

    /// `UnicodeScript.forName(name)`: the aliases, then `valueOf` of the upper-cased name;
    /// `None` where Java throws `IllegalArgumentException`.
    // Java (JDK): java/lang/Character.java Character.UnicodeScript.forName
    pub(crate) fn for_name(name: &str) -> Option<UnicodeScript> {
        let key = java_to_upper_case_root(name);
        if let Ok(i) = t::SCRIPT_ALIASES.binary_search_by(|&(k, _)| k.cmp(key.as_str())) {
            return Some(UnicodeScript(t::SCRIPT_ALIASES[i].1));
        }
        t::SCRIPT_NAMES
            .iter()
            .position(|n| *n == key)
            .map(|i| UnicodeScript(i as u16))
    }

    /// `name()`.
    pub(crate) fn name(self) -> &'static str {
        t::SCRIPT_NAMES[self.0 as usize]
    }
}

/// `String.toUpperCase(Locale.ENGLISH / US / ROOT)`: Java's full upper-casing of a string (the
/// special cases that expand, `ß` to `SS` and the like, included through `char::to_uppercase`,
/// which follows the same SpecialCasing data). Only ASCII names can match a table key; a
/// non-ASCII name only needs to come out different from every key.
pub(crate) fn java_to_upper_case_root(s: &str) -> String {
    s.chars().flat_map(char::to_uppercase).collect()
}

/// `IndicConjunctBreak.isLinker` (JDK internal, generated from Unicode's InCB property).
pub(crate) fn is_indic_conjunct_break_linker(cp: i32) -> bool {
    in_ranges(t::INDIC_CONJUNCT_BREAK_LINKER, cp)
}

/// `IndicConjunctBreak.isConsonant`.
pub(crate) fn is_indic_conjunct_break_consonant(cp: i32) -> bool {
    in_ranges(t::INDIC_CONJUNCT_BREAK_CONSONANT, cp)
}

/// `IndicConjunctBreak.isExtend`.
pub(crate) fn is_indic_conjunct_break_extend(cp: i32) -> bool {
    in_ranges(t::INDIC_CONJUNCT_BREAK_EXTEND, cp)
}

/// `CharacterName.getName(cp)`: the name `uniName.dat` holds for `cp`.
fn character_name(cp: u32) -> Option<&'static str> {
    use super::char_name_table::CHARACTER_NAMES;
    CHARACTER_NAMES
        .binary_search_by_key(&cp, |&(c, _)| c)
        .ok()
        .map(|i| CHARACTER_NAMES[i].1)
}

/// `CharacterName.getCodePoint(name)`: the code point named `name` (the last one, by code point,
/// if two had the same name: the lookup chain starts at the latest added); the name is compared
/// as its ISO-8859-1 bytes, so a char past U+00FF (`?`) matches no name.
fn character_name_code_point(name: &str) -> Option<i32> {
    use super::char_name_table::CHARACTER_NAMES;
    static BY_NAME: std::sync::OnceLock<std::collections::HashMap<&'static str, u32>> =
        std::sync::OnceLock::new();
    let map = BY_NAME.get_or_init(|| {
        let mut m = std::collections::HashMap::with_capacity(CHARACTER_NAMES.len());
        for &(cp, n) in CHARACTER_NAMES {
            m.insert(n, cp);
        }
        m
    });
    if !name.is_ascii() {
        return None;
    }
    map.get(name).map(|&cp| cp as i32)
}

/// `Character.getName(codePoint)`: the Unicode name, the block name and the hexadecimal code
/// point for a code point without a name of its own, `None` for an unassigned one.
// Java (JDK): java/lang/Character.java Character.getName
pub(crate) fn get_name(code_point: i32) -> Option<String> {
    let cp = valid(code_point).unwrap_or_else(|| {
        panic!(
            "java.lang.IllegalArgumentException: Not a valid Unicode code point: 0x{code_point:X}"
        )
    });
    if let Some(name) = character_name(cp) {
        return Some(name.to_string());
    }
    if get_type(code_point) == UNASSIGNED {
        return None;
    }
    if let Some(block) = UnicodeBlock::of(code_point) {
        return Some(format!("{} {:X}", block.name().replace('_', " "), cp));
    }
    // fallback: the code point in hex
    Some(format!("{cp:X}"))
}

/// `Character.codePointOf(name)`: `None` where Java throws `IllegalArgumentException`.
// Java (JDK): java/lang/Character.java Character.codePointOf
pub(crate) fn code_point_of(name: &str) -> Option<i32> {
    // name.trim().toUpperCase(Locale.ROOT)
    let name = java_to_upper_case_root(name.trim_matches(|c: char| c <= ' '));
    if let Some(cp) = character_name_code_point(&name) {
        return Some(cp);
    }
    let off = name.rfind(' ')?;
    let cp = java_parse_int_radix16(&name[off + 1..])?;
    if (0..=MAX_CODE_POINT).contains(&cp) && get_name(cp).as_deref() == Some(name.as_str()) {
        return Some(cp);
    }
    None
}

/// `Integer.parseInt(s, 16)`: an optional sign and hexadecimal digits; `None` for Java's
/// `NumberFormatException`.
fn java_parse_int_radix16(s: &str) -> Option<i32> {
    let (negative, digits) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let v = i64::from_str_radix(digits, 16).ok()?;
    let v = if negative { -v } else { v };
    i32::try_from(v).ok()
}
