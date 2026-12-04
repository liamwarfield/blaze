//! `Pattern.CharPredicate` / `BmpCharPredicate`, the predicates `Pattern` makes, `BitClass` and
//! `java.util.regex.CharPredicates` (JDK 25.0.2).
//!
//! A Java predicate is a lambda; here it is a shared closure with a flag for
//! `instanceof BmpCharPredicate`, which decides the node types `Pattern` builds
//! (`BmpCharProperty`, `BmpCharPropertyGreedy`) and the flag of the composed predicates.
// Java (JDK): java/util/regex/Pattern.java Pattern.CharPredicate
// Java (JDK): java/util/regex/CharPredicates.java CharPredicates

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::java_char as ch;
use super::ascii;

/// A `CharPredicate` (`bmp`: a `BmpCharPredicate`).
#[derive(Clone)]
pub(crate) struct CharPredicate {
    f: Arc<dyn Fn(i32) -> bool + Send + Sync>,
    pub(crate) bmp: bool,
}

impl std::fmt::Debug for CharPredicate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "CharPredicate(bmp: {})", self.bmp)
    }
}

impl CharPredicate {
    /// A `CharPredicate` lambda.
    pub(crate) fn new(f: impl Fn(i32) -> bool + Send + Sync + 'static) -> CharPredicate {
        CharPredicate {
            f: Arc::new(f),
            bmp: false,
        }
    }

    /// A `BmpCharPredicate` lambda.
    pub(crate) fn bmp(f: impl Fn(i32) -> bool + Send + Sync + 'static) -> CharPredicate {
        CharPredicate {
            f: Arc::new(f),
            bmp: true,
        }
    }

    /// Whether the two are the same predicate object (Java's `prev != curr` in `clazz`).
    pub(crate) fn same(&self, other: &CharPredicate) -> bool {
        Arc::ptr_eq(&self.f, &other.f)
    }

    /// `is(ch)`.
    #[inline]
    pub(crate) fn is(&self, ch: i32) -> bool {
        (self.f)(ch)
    }

    /// `and(p)`: a `BmpCharPredicate` when both are.
    // Java (JDK): java/util/regex/Pattern.java Pattern.and
    pub(crate) fn and(&self, p: &CharPredicate) -> CharPredicate {
        let (p1, p2) = (self.clone(), p.clone());
        CharPredicate {
            f: Arc::new(move |c| p1.is(c) && p2.is(c)),
            bmp: self.bmp && p.bmp,
        }
    }

    /// `union(p)`: a `BmpCharPredicate` when both are.
    // Java (JDK): java/util/regex/Pattern.java Pattern.union
    pub(crate) fn union(&self, p: &CharPredicate) -> CharPredicate {
        let (p1, p2) = (self.clone(), p.clone());
        CharPredicate {
            f: Arc::new(move |c| p1.is(c) || p2.is(c)),
            bmp: self.bmp && p.bmp,
        }
    }

    /// `union(p1, p2)`: a `BmpCharPredicate` when all three are.
    // Java (JDK): java/util/regex/Pattern.java Pattern.union
    pub(crate) fn union3(&self, a: &CharPredicate, b: &CharPredicate) -> CharPredicate {
        let (p1, p2, p3) = (self.clone(), a.clone(), b.clone());
        CharPredicate {
            f: Arc::new(move |c| p1.is(c) || p2.is(c) || p3.is(c)),
            bmp: self.bmp && a.bmp && b.bmp,
        }
    }

    /// `negate()`: never a `BmpCharPredicate`.
    // Java (JDK): java/util/regex/Pattern.java Pattern.negate
    pub(crate) fn negate(&self) -> CharPredicate {
        let p = self.clone();
        CharPredicate::new(move |c| !p.is(c))
    }
}

// ---- Pattern's predicates ------------------------------------------------------------------

// Java (JDK): java/util/regex/Pattern.java Pattern.VertWS
pub(crate) fn vert_ws() -> CharPredicate {
    CharPredicate::bmp(|cp| {
        (0x0A..=0x0D).contains(&cp) || cp == 0x85 || cp == 0x2028 || cp == 0x2029
    })
}

// Java (JDK): java/util/regex/Pattern.java Pattern.HorizWS
pub(crate) fn horiz_ws() -> CharPredicate {
    CharPredicate::bmp(|cp| {
        cp == 0x09
            || cp == 0x20
            || cp == 0xa0
            || cp == 0x1680
            || cp == 0x180e
            || (0x2000..=0x200a).contains(&cp)
            || cp == 0x202f
            || cp == 0x205f
            || cp == 0x3000
    })
}

// Java (JDK): java/util/regex/Pattern.java Pattern.ALL
pub(crate) fn all() -> CharPredicate {
    CharPredicate::new(|_| true)
}

// Java (JDK): java/util/regex/Pattern.java Pattern.DOT
pub(crate) fn dot() -> CharPredicate {
    CharPredicate::new(|c| c != '\n' as i32 && c != '\r' as i32 && (c | 1) != 0x2029 && c != 0x85)
}

// Java (JDK): java/util/regex/Pattern.java Pattern.UNIXDOT
pub(crate) fn unix_dot() -> CharPredicate {
    CharPredicate::new(|c| c != '\n' as i32)
}

// Java (JDK): java/util/regex/Pattern.java Pattern.SingleS
pub(crate) fn single_s(c: i32) -> CharPredicate {
    CharPredicate::new(move |x| x == c)
}

// Java (JDK): java/util/regex/Pattern.java Pattern.Single
pub(crate) fn single(c: i32) -> CharPredicate {
    CharPredicate::bmp(move |x| x == c)
}

// Java (JDK): java/util/regex/Pattern.java Pattern.SingleI
pub(crate) fn single_i(lower: i32, upper: i32) -> CharPredicate {
    CharPredicate::bmp(move |x| x == lower || x == upper)
}

// Java (JDK): java/util/regex/Pattern.java Pattern.SingleU
pub(crate) fn single_u(lower: i32) -> CharPredicate {
    CharPredicate::new(move |x| lower == x || lower == ch::to_lower_case(ch::to_upper_case(x)))
}

fn in_range(lower: i32, c: i32, upper: i32) -> bool {
    lower <= c && c <= upper
}

// Java (JDK): java/util/regex/Pattern.java Pattern.Range
pub(crate) fn range(lower: i32, upper: i32) -> CharPredicate {
    if upper < ch::MIN_HIGH_SURROGATE
        || (lower > ch::MAX_LOW_SURROGATE && upper < ch::MIN_SUPPLEMENTARY_CODE_POINT)
    {
        return CharPredicate::bmp(move |c| in_range(lower, c, upper));
    }
    CharPredicate::new(move |c| in_range(lower, c, upper))
}

// Java (JDK): java/util/regex/Pattern.java Pattern.CIRange
pub(crate) fn ci_range(lower: i32, upper: i32) -> CharPredicate {
    CharPredicate::new(move |c| {
        in_range(lower, c, upper)
            || (ascii::is_ascii(c)
                && (in_range(lower, ascii::to_upper(c), upper)
                    || in_range(lower, ascii::to_lower(c), upper)))
    })
}

// Java (JDK): java/util/regex/Pattern.java Pattern.CIRangeU
pub(crate) fn ci_range_u(lower: i32, upper: i32) -> CharPredicate {
    CharPredicate::new(move |c| {
        if in_range(lower, c, upper) {
            return true;
        }
        let up = ch::to_upper_case(c);
        in_range(lower, up, upper) || in_range(lower, ch::to_lower_case(up), upper)
    })
}

/// `Pattern.BitClass`: a `BmpCharPredicate` over the chars 0-255 whose bits the parser keeps
/// adding to after it has been composed into other predicates (they see the later bits too, as
/// in Java).
// Java (JDK): java/util/regex/Pattern.java Pattern.BitClass
#[derive(Clone)]
pub(crate) struct BitClass {
    bits: Arc<[AtomicBool; 256]>,
    /// The class as one predicate object (Java's `BitClass` is itself the predicate).
    predicate: CharPredicate,
}

impl BitClass {
    pub(crate) fn new() -> BitClass {
        let bits: Arc<[AtomicBool; 256]> =
            Arc::new(std::array::from_fn(|_| AtomicBool::new(false)));
        let b = bits.clone();
        let predicate = CharPredicate::bmp(move |c| {
            (0..256).contains(&c) && b[c as usize].load(Ordering::Relaxed)
        });
        BitClass { bits, predicate }
    }

    // Java (JDK): java/util/regex/Pattern.java Pattern.BitClass.add
    pub(crate) fn add(&self, c: i32, flags: i32) -> &BitClass {
        debug_assert!((0..=255).contains(&c));
        let set = |i: i32| self.bits[i as usize].store(true, Ordering::Relaxed);
        if (flags & super::CASE_INSENSITIVE) != 0 {
            if ascii::is_ascii(c) {
                set(ascii::to_upper(c));
                set(ascii::to_lower(c));
            } else if (flags & super::UNICODE_CASE) != 0 {
                set(ch::to_lower_case(c));
                set(ch::to_upper_case(c));
            }
        }
        set(c);
        self
    }

    /// The class as a `BmpCharPredicate` (the same object each time).
    pub(crate) fn predicate(&self) -> CharPredicate {
        self.predicate.clone()
    }
}

// ---- CharPredicates ------------------------------------------------------------------------

fn type_mask(types: &[i32]) -> i32 {
    types.iter().fold(0, |m, t| m | (1 << t))
}

fn type_in(mask: i32, c: i32) -> bool {
    ((mask >> ch::get_type(c)) & 1) != 0
}

pub(crate) fn alphabetic() -> CharPredicate {
    CharPredicate::new(ch::is_alphabetic)
}
pub(crate) fn digit() -> CharPredicate {
    CharPredicate::new(ch::is_digit)
}
pub(crate) fn letter() -> CharPredicate {
    CharPredicate::new(ch::is_letter)
}
pub(crate) fn ideographic() -> CharPredicate {
    CharPredicate::new(ch::is_ideographic)
}
pub(crate) fn lowercase() -> CharPredicate {
    CharPredicate::new(ch::is_lower_case)
}
pub(crate) fn uppercase() -> CharPredicate {
    CharPredicate::new(ch::is_upper_case)
}
pub(crate) fn titlecase() -> CharPredicate {
    CharPredicate::new(ch::is_title_case)
}

// Java (JDK): java/util/regex/CharPredicates.java CharPredicates.WHITE_SPACE
pub(crate) fn white_space() -> CharPredicate {
    let mask = type_mask(&[
        ch::SPACE_SEPARATOR,
        ch::LINE_SEPARATOR,
        ch::PARAGRAPH_SEPARATOR,
    ]);
    CharPredicate::new(move |c| type_in(mask, c) || (0x9..=0xd).contains(&c) || c == 0x85)
}

pub(crate) fn control() -> CharPredicate {
    CharPredicate::new(|c| ch::get_type(c) == ch::CONTROL)
}

// Java (JDK): java/util/regex/CharPredicates.java CharPredicates.PUNCTUATION
pub(crate) fn punctuation() -> CharPredicate {
    let mask = type_mask(&[
        ch::CONNECTOR_PUNCTUATION,
        ch::DASH_PUNCTUATION,
        ch::START_PUNCTUATION,
        ch::END_PUNCTUATION,
        ch::OTHER_PUNCTUATION,
        ch::INITIAL_QUOTE_PUNCTUATION,
        ch::FINAL_QUOTE_PUNCTUATION,
    ]);
    CharPredicate::new(move |c| type_in(mask, c))
}

// Java (JDK): java/util/regex/CharPredicates.java CharPredicates.HEX_DIGIT
pub(crate) fn hex_digit() -> CharPredicate {
    digit().union(&CharPredicate::new(|c| {
        (0x0030..=0x0039).contains(&c)
            || (0x0041..=0x0046).contains(&c)
            || (0x0061..=0x0066).contains(&c)
            || (0xFF10..=0xFF19).contains(&c)
            || (0xFF21..=0xFF26).contains(&c)
            || (0xFF41..=0xFF46).contains(&c)
    }))
}

pub(crate) fn assigned() -> CharPredicate {
    CharPredicate::new(|c| ch::get_type(c) != ch::UNASSIGNED)
}

pub(crate) fn noncharacter_code_point() -> CharPredicate {
    CharPredicate::new(|c| (c & 0xfffe) == 0xfffe || (0xfdd0..=0xfdef).contains(&c))
}

pub(crate) fn alnum() -> CharPredicate {
    alphabetic().union(&digit())
}

pub(crate) fn blank() -> CharPredicate {
    CharPredicate::new(|c| ch::get_type(c) == ch::SPACE_SEPARATOR || c == 0x9)
}

// Java (JDK): java/util/regex/CharPredicates.java CharPredicates.GRAPH
pub(crate) fn graph() -> CharPredicate {
    let mask = type_mask(&[
        ch::SPACE_SEPARATOR,
        ch::LINE_SEPARATOR,
        ch::PARAGRAPH_SEPARATOR,
        ch::CONTROL,
        ch::SURROGATE,
        ch::UNASSIGNED,
    ]);
    CharPredicate::new(move |c| !type_in(mask, c))
}

pub(crate) fn print() -> CharPredicate {
    graph().union(&blank()).and(&control().negate())
}

pub(crate) fn join_control() -> CharPredicate {
    CharPredicate::new(|c| c == 0x200C || c == 0x200D)
}

// Java (JDK): java/util/regex/CharPredicates.java CharPredicates.WORD
pub(crate) fn word() -> CharPredicate {
    let mask = type_mask(&[
        ch::NON_SPACING_MARK,
        ch::ENCLOSING_MARK,
        ch::COMBINING_SPACING_MARK,
        ch::DECIMAL_DIGIT_NUMBER,
        ch::CONNECTOR_PUNCTUATION,
    ]);
    alphabetic().union3(
        &CharPredicate::new(move |c| type_in(mask, c)),
        &join_control(),
    )
}

// Java (JDK): java/util/regex/CharPredicates.java CharPredicates.getPosixPredicate
fn get_posix_predicate(name: &str, case_ins: bool) -> Option<CharPredicate> {
    Some(match name {
        "ALPHA" => alphabetic(),
        "LOWER" => {
            if case_ins {
                lowercase().union3(&uppercase(), &titlecase())
            } else {
                lowercase()
            }
        }
        "UPPER" => {
            if case_ins {
                uppercase().union3(&lowercase(), &titlecase())
            } else {
                uppercase()
            }
        }
        "SPACE" => white_space(),
        "PUNCT" => punctuation(),
        "XDIGIT" => hex_digit(),
        "ALNUM" => alnum(),
        "CNTRL" => control(),
        "DIGIT" => digit(),
        "BLANK" => blank(),
        "GRAPH" => graph(),
        "PRINT" => print(),
        _ => return None,
    })
}

// Java (JDK): java/util/regex/CharPredicates.java CharPredicates.getUnicodePredicate
fn get_unicode_predicate(name: &str, case_ins: bool) -> Option<CharPredicate> {
    Some(match name {
        "ALPHABETIC" => alphabetic(),
        "ASSIGNED" => assigned(),
        "CONTROL" => control(),
        "EMOJI" => CharPredicate::new(ch::is_emoji),
        "EMOJI_PRESENTATION" => CharPredicate::new(ch::is_emoji_presentation),
        "EMOJI_MODIFIER" => CharPredicate::new(ch::is_emoji_modifier),
        "EMOJI_MODIFIER_BASE" => CharPredicate::new(ch::is_emoji_modifier_base),
        "EMOJI_COMPONENT" => CharPredicate::new(ch::is_emoji_component),
        "EXTENDED_PICTOGRAPHIC" => CharPredicate::new(ch::is_extended_pictographic),
        "HEXDIGIT" | "HEX_DIGIT" => hex_digit(),
        "IDEOGRAPHIC" => ideographic(),
        "JOINCONTROL" | "JOIN_CONTROL" => join_control(),
        "LETTER" => letter(),
        "LOWERCASE" => {
            if case_ins {
                lowercase().union3(&uppercase(), &titlecase())
            } else {
                lowercase()
            }
        }
        "NONCHARACTERCODEPOINT" | "NONCHARACTER_CODE_POINT" => noncharacter_code_point(),
        "TITLECASE" => {
            if case_ins {
                titlecase().union3(&lowercase(), &uppercase())
            } else {
                titlecase()
            }
        }
        "PUNCTUATION" => punctuation(),
        "UPPERCASE" => {
            if case_ins {
                uppercase().union3(&lowercase(), &titlecase())
            } else {
                uppercase()
            }
        }
        "WHITESPACE" | "WHITE_SPACE" => white_space(),
        "WORD" => word(),
        _ => return None,
    })
}

/// `forUnicodeProperty(propName, caseIns)` (the name upper-cased with `Locale.ROOT`).
// Java (JDK): java/util/regex/CharPredicates.java CharPredicates.forUnicodeProperty
pub(crate) fn for_unicode_property(prop_name: &str, case_ins: bool) -> Option<CharPredicate> {
    let prop_name = ch::java_to_upper_case_root(prop_name);
    get_unicode_predicate(&prop_name, case_ins)
        .or_else(|| get_posix_predicate(&prop_name, case_ins))
}

/// `forPOSIXName(propName, caseIns)`.
// Java (JDK): java/util/regex/CharPredicates.java CharPredicates.forPOSIXName
pub(crate) fn for_posix_name(prop_name: &str, case_ins: bool) -> Option<CharPredicate> {
    get_posix_predicate(&ch::java_to_upper_case_root(prop_name), case_ins)
}

// Java (JDK): java/util/regex/CharPredicates.java CharPredicates.forUnicodeScript
pub(crate) fn for_unicode_script(name: &str) -> Option<CharPredicate> {
    let script = ch::UnicodeScript::for_name(name)?;
    Some(CharPredicate::new(move |c| {
        // UnicodeScript.of throws for an invalid code point; the matcher only passes valid ones.
        (0..=ch::MAX_CODE_POINT).contains(&c) && ch::UnicodeScript::of(c) == script
    }))
}

// Java (JDK): java/util/regex/CharPredicates.java CharPredicates.forUnicodeBlock
pub(crate) fn for_unicode_block(name: &str) -> Option<CharPredicate> {
    let block = ch::UnicodeBlock::for_name(name)?;
    Some(CharPredicate::new(move |c| {
        ch::UnicodeBlock::of(c) == Some(block)
    }))
}

fn category(type_mask: i32) -> CharPredicate {
    CharPredicate::new(move |c| (type_mask & (1 << ch::get_type(c))) != 0)
}

fn bmp_range(lower: i32, upper: i32) -> CharPredicate {
    CharPredicate::bmp(move |c| lower <= c && c <= upper)
}

fn ctype(ctype: i32) -> CharPredicate {
    CharPredicate::bmp(move |c| c < 128 && ascii::is_type(c, ctype))
}

/// `forProperty(name, caseIns)`.
// Java (JDK): java/util/regex/CharPredicates.java CharPredicates.forProperty
pub(crate) fn for_property(name: &str, case_ins: bool) -> Option<CharPredicate> {
    let cased = |only: i32| {
        if case_ins {
            (1 << ch::LOWERCASE_LETTER) | (1 << ch::UPPERCASE_LETTER) | (1 << ch::TITLECASE_LETTER)
        } else {
            1 << only
        }
    };
    let java_cased = |f: fn(i32) -> bool| {
        if case_ins {
            CharPredicate::new(|c| {
                ch::is_lower_case(c) || ch::is_upper_case(c) || ch::is_title_case(c)
            })
        } else {
            CharPredicate::new(f)
        }
    };
    Some(match name {
        "Cn" => category(1 << ch::UNASSIGNED),
        "Lu" => category(cased(ch::UPPERCASE_LETTER)),
        "Ll" => category(cased(ch::LOWERCASE_LETTER)),
        "Lt" => category(cased(ch::TITLECASE_LETTER)),
        "Lm" => category(1 << ch::MODIFIER_LETTER),
        "Lo" => category(1 << ch::OTHER_LETTER),
        "Mn" => category(1 << ch::NON_SPACING_MARK),
        "Me" => category(1 << ch::ENCLOSING_MARK),
        "Mc" => category(1 << ch::COMBINING_SPACING_MARK),
        "Nd" => category(1 << ch::DECIMAL_DIGIT_NUMBER),
        "Nl" => category(1 << ch::LETTER_NUMBER),
        "No" => category(1 << ch::OTHER_NUMBER),
        "Zs" => category(1 << ch::SPACE_SEPARATOR),
        "Zl" => category(1 << ch::LINE_SEPARATOR),
        "Zp" => category(1 << ch::PARAGRAPH_SEPARATOR),
        "Cc" => category(1 << ch::CONTROL),
        "Cf" => category(1 << ch::FORMAT),
        "Co" => category(1 << ch::PRIVATE_USE),
        "Cs" => category(1 << ch::SURROGATE),
        "Pd" => category(1 << ch::DASH_PUNCTUATION),
        "Ps" => category(1 << ch::START_PUNCTUATION),
        "Pe" => category(1 << ch::END_PUNCTUATION),
        "Pc" => category(1 << ch::CONNECTOR_PUNCTUATION),
        "Po" => category(1 << ch::OTHER_PUNCTUATION),
        "Sm" => category(1 << ch::MATH_SYMBOL),
        "Sc" => category(1 << ch::CURRENCY_SYMBOL),
        "Sk" => category(1 << ch::MODIFIER_SYMBOL),
        "So" => category(1 << ch::OTHER_SYMBOL),
        "Pi" => category(1 << ch::INITIAL_QUOTE_PUNCTUATION),
        "Pf" => category(1 << ch::FINAL_QUOTE_PUNCTUATION),
        "L" => category(type_mask(&[
            ch::UPPERCASE_LETTER,
            ch::LOWERCASE_LETTER,
            ch::TITLECASE_LETTER,
            ch::MODIFIER_LETTER,
            ch::OTHER_LETTER,
        ])),
        "M" => category(type_mask(&[
            ch::NON_SPACING_MARK,
            ch::ENCLOSING_MARK,
            ch::COMBINING_SPACING_MARK,
        ])),
        "N" => category(type_mask(&[
            ch::DECIMAL_DIGIT_NUMBER,
            ch::LETTER_NUMBER,
            ch::OTHER_NUMBER,
        ])),
        "Z" => category(type_mask(&[
            ch::SPACE_SEPARATOR,
            ch::LINE_SEPARATOR,
            ch::PARAGRAPH_SEPARATOR,
        ])),
        "C" => category(type_mask(&[
            ch::CONTROL,
            ch::FORMAT,
            ch::PRIVATE_USE,
            ch::SURROGATE,
            ch::UNASSIGNED,
        ])),
        "P" => category(type_mask(&[
            ch::DASH_PUNCTUATION,
            ch::START_PUNCTUATION,
            ch::END_PUNCTUATION,
            ch::CONNECTOR_PUNCTUATION,
            ch::OTHER_PUNCTUATION,
            ch::INITIAL_QUOTE_PUNCTUATION,
            ch::FINAL_QUOTE_PUNCTUATION,
        ])),
        "S" => category(type_mask(&[
            ch::MATH_SYMBOL,
            ch::CURRENCY_SYMBOL,
            ch::MODIFIER_SYMBOL,
            ch::OTHER_SYMBOL,
        ])),
        "LC" => category(type_mask(&[
            ch::UPPERCASE_LETTER,
            ch::LOWERCASE_LETTER,
            ch::TITLECASE_LETTER,
        ])),
        "LD" => category(type_mask(&[
            ch::UPPERCASE_LETTER,
            ch::LOWERCASE_LETTER,
            ch::TITLECASE_LETTER,
            ch::MODIFIER_LETTER,
            ch::OTHER_LETTER,
            ch::DECIMAL_DIGIT_NUMBER,
        ])),
        "L1" => bmp_range(0x00, 0xFF),
        "all" => all(),
        "ASCII" => bmp_range(0x00, 0x7F),
        "Alnum" => ctype(ascii::ALNUM),
        "Alpha" => ctype(ascii::ALPHA),
        "Blank" => ctype(ascii::BLANK),
        "Cntrl" => ctype(ascii::CNTRL),
        "Digit" => bmp_range('0' as i32, '9' as i32),
        "Graph" => ctype(ascii::GRAPH),
        "Lower" => {
            if case_ins {
                ctype(ascii::ALPHA)
            } else {
                bmp_range('a' as i32, 'z' as i32)
            }
        }
        "Print" => bmp_range(0x20, 0x7E),
        "Punct" => ctype(ascii::PUNCT),
        "Space" => ctype(ascii::SPACE),
        "Upper" => {
            if case_ins {
                ctype(ascii::ALPHA)
            } else {
                bmp_range('A' as i32, 'Z' as i32)
            }
        }
        "XDigit" => ctype(ascii::XDIGIT),
        "javaLowerCase" => java_cased(ch::is_lower_case),
        "javaUpperCase" => java_cased(ch::is_upper_case),
        "javaAlphabetic" => CharPredicate::new(ch::is_alphabetic),
        "javaIdeographic" => CharPredicate::new(ch::is_ideographic),
        "javaTitleCase" => java_cased(ch::is_title_case),
        "javaDigit" => CharPredicate::new(ch::is_digit),
        "javaDefined" => CharPredicate::new(ch::is_defined),
        "javaLetter" => CharPredicate::new(ch::is_letter),
        "javaLetterOrDigit" => CharPredicate::new(ch::is_letter_or_digit),
        "javaJavaIdentifierStart" => CharPredicate::new(ch::is_java_identifier_start),
        "javaJavaIdentifierPart" => CharPredicate::new(ch::is_java_identifier_part),
        "javaUnicodeIdentifierStart" => CharPredicate::new(ch::is_unicode_identifier_start),
        "javaUnicodeIdentifierPart" => CharPredicate::new(ch::is_unicode_identifier_part),
        "javaIdentifierIgnorable" => CharPredicate::new(ch::is_identifier_ignorable),
        "javaSpaceChar" => CharPredicate::new(ch::is_space_char),
        "javaWhitespace" => CharPredicate::new(ch::is_whitespace),
        "javaISOControl" => CharPredicate::new(ch::is_iso_control),
        "javaMirrored" => CharPredicate::new(ch::is_mirrored),
        _ => return None,
    })
}

// Java (JDK): java/util/regex/CharPredicates.java CharPredicates.ASCII_DIGIT
pub(crate) fn ascii_digit() -> CharPredicate {
    CharPredicate::bmp(|c| c < 128 && ascii::is_digit(c))
}

// Java (JDK): java/util/regex/CharPredicates.java CharPredicates.ASCII_WORD
pub(crate) fn ascii_word() -> CharPredicate {
    CharPredicate::bmp(|c| c < 128 && ascii::is_word(c))
}

// Java (JDK): java/util/regex/CharPredicates.java CharPredicates.ASCII_SPACE
pub(crate) fn ascii_space() -> CharPredicate {
    CharPredicate::bmp(|c| c < 128 && ascii::is_space(c))
}
