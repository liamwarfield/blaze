//! Port of `java.util.regex.ASCII` (JDK 25.0.2): the ctype table of the ASCII characters.
// Java (JDK): java/util/regex/ASCII.java ASCII

pub(crate) const UPPER: i32 = 0x0000_0100;
pub(crate) const LOWER: i32 = 0x0000_0200;
pub(crate) const DIGIT: i32 = 0x0000_0400;
pub(crate) const SPACE: i32 = 0x0000_0800;
pub(crate) const PUNCT: i32 = 0x0000_1000;
pub(crate) const CNTRL: i32 = 0x0000_2000;
pub(crate) const BLANK: i32 = 0x0000_4000;
pub(crate) const HEX: i32 = 0x0000_8000;
pub(crate) const UNDER: i32 = 0x0001_0000;
pub(crate) const ALPHA: i32 = UPPER | LOWER;
pub(crate) const ALNUM: i32 = UPPER | LOWER | DIGIT;
pub(crate) const GRAPH: i32 = PUNCT | UPPER | LOWER | DIGIT;
pub(crate) const WORD: i32 = UPPER | LOWER | UNDER | DIGIT;
pub(crate) const XDIGIT: i32 = HEX;

/// `ASCII.ctype`, entry for entry: 00-1F control (09-0D also space, 09 blank), 20 space and
/// blank, the punctuation, the digits and letters with their digit values, 5F punctuation and
/// underscore, 7F control.
const CTYPE: [i32; 128] = {
    let mut t = [0i32; 128];
    let mut c = 0;
    while c < 128 {
        t[c] = match c as u8 {
            0x00..=0x08 | 0x0E..=0x1F | 0x7F => CNTRL,
            0x09 => SPACE + CNTRL + BLANK,
            0x0A..=0x0D => SPACE + CNTRL,
            0x20 => SPACE + BLANK,
            0x21..=0x2F | 0x3A..=0x40 | 0x5B..=0x5E | 0x60 | 0x7B..=0x7E => PUNCT,
            0x5F => PUNCT | UNDER,
            b'0'..=b'9' => DIGIT + HEX + (c as i32 - b'0' as i32),
            b'A'..=b'F' => UPPER + HEX + (c as i32 - b'A' as i32 + 10),
            b'G'..=b'Z' => UPPER + (c as i32 - b'A' as i32 + 10),
            b'a'..=b'f' => LOWER + HEX + (c as i32 - b'a' as i32 + 10),
            b'g'..=b'z' => LOWER + (c as i32 - b'a' as i32 + 10),
            _ => 0,
        };
        c += 1;
    }
    t
};

// Java (JDK): java/util/regex/ASCII.java ASCII.getType
pub(crate) fn get_type(ch: i32) -> i32 {
    if (ch as u32 & 0xFFFF_FF80) == 0 {
        CTYPE[ch as usize]
    } else {
        0
    }
}

pub(crate) fn is_type(ch: i32, ty: i32) -> bool {
    (get_type(ch) & ty) != 0
}

pub(crate) fn is_ascii(ch: i32) -> bool {
    (ch as u32 & 0xFFFF_FF80) == 0
}

pub(crate) fn is_digit(ch: i32) -> bool {
    ((ch.wrapping_sub('0' as i32)) | ('9' as i32).wrapping_sub(ch)) >= 0
}

pub(crate) fn is_space(ch: i32) -> bool {
    is_type(ch, SPACE)
}

pub(crate) fn is_hex_digit(ch: i32) -> bool {
    is_type(ch, HEX)
}

pub(crate) fn is_lower(ch: i32) -> bool {
    ((ch.wrapping_sub('a' as i32)) | ('z' as i32).wrapping_sub(ch)) >= 0
}

pub(crate) fn is_upper(ch: i32) -> bool {
    ((ch.wrapping_sub('A' as i32)) | ('Z' as i32).wrapping_sub(ch)) >= 0
}

pub(crate) fn is_word(ch: i32) -> bool {
    is_type(ch, WORD)
}

pub(crate) fn is_alpha(ch: i32) -> bool {
    is_type(ch, ALPHA)
}

// Java (JDK): java/util/regex/ASCII.java ASCII.toDigit
pub(crate) fn to_digit(ch: i32) -> i32 {
    CTYPE[(ch & 0x7F) as usize] & 0x3F
}

pub(crate) fn to_lower(ch: i32) -> i32 {
    if is_upper(ch) { ch + 0x20 } else { ch }
}

pub(crate) fn to_upper(ch: i32) -> i32 {
    if is_lower(ch) { ch - 0x20 } else { ch }
}
