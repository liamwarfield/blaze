//! The JDK methods `JsonFormat`'s parser relies on: `Character.digit`, `Double.parseDouble`,
//! `new BigDecimal(String)` with `compareTo` and `doubleValue`, and `java.util.Base64`'s basic and
//! URL decoders.
//!
//! Ported from JDK source: `Double.parseDouble`, from
//! `java.base/jdk/internal/math/FloatingDecimal.java` of JDK 25.0.1 (Azul Zulu 25.30+17): the
//! scanner `readJavaFormatString` (lines 1838-2109: the grammar, the error texts, the hexadecimal
//! conversion) and `buildDouble`, `appendDecDigit`, `isDigit`, `digitFor`, `skipWhitespaces`,
//! `scanSymbolic`, `checkMultiplePoints`, `check` (lines 2234-2326), with the binary64 constants
//! (lines 2361-2440). The source is the `lib/src.zip` of the `remotejdk25_linux` toolchain that
//! Bazel's own tests had already put on disk; the oracle runs JDK 25.0.2.
//!
//! Behaviour recorded from the oracle, no JDK source at hand (PORT): `Character.digit` (its
//! table is checked against the Unicode data of `blaze_util`'s `java_regex`), `BigDecimal`'s
//! grammar and `compareTo`/`doubleValue`, and `Base64`'s decoders and their error texts.
//!
//! Both are checked against recordings made by `scripts/json-parse-errors/record` on the
//! oracle's JDK, in `tests/data/json_parse_errors/` (`expected.txt` through `JsonFormat`,
//! `doubles.txt` for the values).
//!
//! PORT: decimal values (`ASCIIToBinaryBuffer.doubleValue`, not ported) come from Rust's
//! `f64::from_str` on the scanned literal, which rounds correctly like `Double.parseDouble` and
//! `BigDecimal.doubleValue`: the 4,303 strings of `doubles.txt` (random forms, the exact
//! midpoints between adjacent doubles and between adjacent floats and strings just off them,
//! the subnormal and overflow edges, digit strings of up to 800 digits, and as many kinds of
//! hexadecimal strings for the ported conversion) give the same bits for all of them, except
//! that `BigDecimal` has no negative zero (handled below).

use std::cmp::Ordering;

/// Where each block of ten `Nd` code points below U+10000 starts (its zero), per Unicode 16.0,
/// the version JDK 25 uses. Every `Nd` code point below U+10000 lies in one of these blocks, and
/// its digit value is its offset in the run; `blaze_util`'s
/// `java_character` tests check this against the JDK general-category table of its `java_regex`.
const BMP_DECIMAL_DIGIT_ZEROS: [u16; 37] = [
    0x0030, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6,
    0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80,
    0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
    0xFF10,
];

/// `Character.digit(char ch, int radix)`: the value of the UTF-16 unit `ch` in `radix` (a
/// decimal digit, a Latin letter A-Z or a-z, or a fullwidth Latin letter), or `None` (Java -1)
/// when it has none, when the value is not below `radix`, or when `radix` is outside 2..=36.
// Java (JDK): java/lang/Character.java Character.digit(char, int)
pub fn character_digit(ch: u16, radix: u32) -> Option<u32> {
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

/// `Character.digit(c, 10)` of a `char` read as one UTF-16 unit: a character beyond the BMP is
/// two surrogates in Java, neither of them a digit.
fn decimal_digit(c: char) -> Option<u32> {
    u16::try_from(u32::from(c))
        .ok()
        .and_then(|unit| character_digit(unit, 10))
}

/// `Double.parseDouble(s)`: the value, or the `NumberFormatException`'s message
/// (`FloatingDecimal.parseDouble`, `readJavaFormatString(s, BINARY_64_IX).doubleValue()`).
///
/// The scanner and the hexadecimal conversion are ported from the JDK; the decimal conversion
/// (`ASCIIToBinaryBuffer.doubleValue`) is Rust's `f64::from_str` on the scanned literal: both
/// round correctly, and `doubles.txt` (see the module comment) gives the same bits for every
/// string in it. Java scans UTF-16 units and Rust scans UTF-8 bytes here; every unit the scanner
/// acts on is ASCII, and any other character (all bytes of a non-ASCII one are above U+0020 and
/// are no digit, point, sign or letter) stops it the same way.
// Java (JDK 25.0.1 src.zip): java.base/jdk/internal/math/FloatingDecimal.java:109 FloatingDecimal.parseDouble
// Java (JDK 25.0.1 src.zip): java.base/jdk/internal/math/FloatingDecimal.java:1838 FloatingDecimal.readJavaFormatString
pub fn double_parse_double(s: &str) -> Result<f64, String> {
    let b = s.as_bytes();
    let len = b.len();
    let digit = |ch: u8, is_dec: bool| is_digit(ch, is_dec);

    // Whitespace before the number is passed over.
    let mut i = skip_whitespaces(b, 0);
    if i == len {
        return Err("empty String".to_string());
    }

    // An optional `+` or `-` before the digits.
    let mut ssign = b' ';
    if matches!(b[i], b'-' | b'+') {
        ssign = b[i];
        i += 1;
    }
    let negative = ssign == b'-';

    // `Infinity`, `NaN`, a `0x` prefix, or else a decimal number.
    let mut is_dec = true;
    if i < len {
        let ch = b[i];
        if ch == b'I' {
            scan_symbolic(s, i, "Infinity")?;
            return Ok(if negative {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            });
        }
        if ch == b'N' {
            scan_symbolic(s, i, "NaN")?;
            return Ok(f64::NAN); // NaN has no sign
        }
        if ch == b'0' && i < len - 1 && (b[i + 1] | 0b10_0000) == b'x' {
            is_dec = false;
            i += 2;
        }
    }

    let mut pt = 0; // position just past the '.', or 0 without one
    let start = i; // first significand byte (after any sign)
    let literal_start = if ssign == b' ' { start } else { start - 1 };

    // Step over leading '0' and '.' bytes.
    while i < len && matches!(b[i], b'0' | b'.') {
        i += 1;
        if b[i - 1] == b'.' {
            pt = check_multiple_points(pt, i)?;
        }
    }
    let lz = i; // first byte past the leading '0'/'.' bytes

    // Rest of the significand; `tnz` ends up just past its last nonzero digit.
    let mut tnz = 0; // stays 0 when there is no nonzero digit
    while i < len && (digit(b[i], is_dec) || b[i] == b'.') {
        let ch = b[i];
        i += 1;
        if ch == b'.' {
            pt = check_multiple_points(pt, i)?;
        } else if ch != b'0' {
            tnz = i;
        }
    }
    check(s, i - start > usize::from(pt != 0))?; // a lone '.' is not a number
    let stop = i; // first byte past the digits

    // Exponent: `e` may follow a decimal significand; `p` must follow a hex one.
    let mut ep: i64 = 0;
    let mut has_exp = false;
    if i < len && {
        let ch = b[i] | 0b10_0000;
        ch == b'e' && is_dec || ch == b'p' && !is_dec
    } {
        i += 1;
        let mut esign = b' ';
        if i < len && matches!(b[i], b'-' | b'+') {
            esign = b[i];
            i += 1;
        }
        // `ep` saturates at 10^10.
        while i < len && digit(b[i], true) {
            ep = append_dec_digit(ep, b[i]);
            i += 1;
        }
        check(s, i - stop >= 3 || i - stop == 2 && esign == b' ')?;
        if esign == b'-' {
            ep = -ep;
        }
        has_exp = true;
    }
    check(s, is_dec | has_exp)?;
    let literal_end = i;

    // An optional type letter (f, F, d, D) may end it.
    if i < len && matches!(b[i] | 0b10_0000, b'f' | b'd') {
        i += 1;
    }

    // Only whitespace may follow.
    check(s, skip_whitespaces(b, i) == len)?;

    // The literal is well formed from here on.
    if tnz == 0 {
        // No nonzero digit: the value is a signed zero whatever the exponent.
        return Ok(if negative { -0.0 } else { 0.0 });
    }

    if is_dec {
        // PORT: `new ASCIIToBinaryBuffer(...).doubleValue()` is Rust's correctly rounded parse of
        // the same literal (sign, digits with at most one point, exponent; the grammar above
        // is within Rust's), see the function comment.
        return Ok(s[literal_start..literal_end]
            .parse::<f64>()
            .expect("a decimal literal Double.parseDouble accepts"));
    }

    // Fold the '.' position into `ep` so the significand reads as an integer ending at its
    // last nonzero digit; each hex digit is worth 4 in the binary exponent.
    let emult: i64 = 4;
    let mut n = tnz - lz; // digit count, may still include the '.'
    if pt == 0 {
        ep += emult * (stop - tnz) as i64;
    } else {
        ep += emult * (pt as i64 - tnz as i64);
        if pt > tnz {
            // `pt` sits one past the '.', so take that position back out.
            ep -= emult;
        } else if lz < pt {
            // here lz < pt and pt <= tnz
            n -= 1;
        }
    }

    // Only P + 2 bits matter for round-half-even (P, a round bit and a sticky bit), so
    // HEX_COUNT digits are read and any rest only sets the sticky bit.
    let mut j = 0;
    i = lz;
    let mut c: i64 = 0;
    let le = n.min(HEX_COUNT_64);
    while j < le {
        let ch = b[i];
        i += 1;
        if ch != b'.' {
            j += 1;
            c = c << 4 | i64::from(digit_for(ch));
        }
    }
    if n > le {
        c |= 0b1; // keep the dropped digits visible to rounding
        ep += 4 * (n - le) as i64;
    }

    let bl = i64::from(64 - c.leading_zeros()); // significant bits of c
    // x = c 2^ep: below Q_MIN it rounds to zero, above E_MAX to infinity.
    if ep < Q_MIN_64 - bl {
        return Ok(if negative { -0.0 } else { 0.0 });
    }
    if ep > E_MAX_64 - bl + 1 {
        return Ok(if negative {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        });
    }
    let mut q = ep; // fits an int in Java
    let shr; // shift to the right iff shr > 0
    if q > E_MIN_64 - bl {
        shr = bl - P_64;
        q += shr;
    } else {
        shr = Q_MIN_64 - q;
        q = Q_MIN_64;
    }
    if shr > 0 {
        let thr = 1i64 << shr;
        let tail = (c & (thr - 1)) << 1;
        c = ((c as u64) >> shr) as i64;
        if tail > thr || tail == thr && (c & 0b1) != 0 {
            c += 1;
            if c >= 1i64 << P_64 {
                c = ((c as u64) >> 1) as i64;
                q += 1;
            }
        }
    } else {
        c <<= -shr;
    }
    Ok(build_double(negative, q, c))
}

/// `FloatingDecimal.P[BINARY_64_IX]`, the precision of a double.
const P_64: i64 = 53;
/// `FloatingDecimal.E_MAX[BINARY_64_IX]`: `(1 << W - 1) - 1` with `W = (1 << 6) - P = 11`.
const E_MAX_64: i64 = 1023;
/// `FloatingDecimal.E_MIN[BINARY_64_IX]`: `1 - E_MAX`.
const E_MIN_64: i64 = 1 - E_MAX_64;
/// `FloatingDecimal.Q_MIN[BINARY_64_IX]`: `E_MIN - (P - 1)`.
const Q_MIN_64: i64 = E_MIN_64 - (P_64 - 1);
/// `FloatingDecimal.HEX_COUNT[BINARY_64_IX]`: `P / 4 + 2`.
const HEX_COUNT_64: usize = (P_64 / 4 + 2) as usize;

/// `FloatingDecimal.buildDouble(ssign, q, c)`.
// Java (JDK 25.0.1 src.zip): java.base/jdk/internal/math/FloatingDecimal.java:2234 FloatingDecimal.buildDouble
fn build_double(negative: bool, q: i64, c: i64) -> f64 {
    // DoubleConsts.EXP_BIAS = 1023, DoubleConsts.SIGNIF_BIT_MASK = (1L << 52) - 1.
    let be: i64 = if c < 1i64 << (P_64 - 1) {
        0
    } else {
        q + ((1023 - 1) + P_64)
    };
    let bits = (if negative { 1u64 << 63 } else { 0 })
        | (be as u64) << (P_64 - 1)
        | (c as u64) & ((1u64 << 52) - 1);
    f64::from_bits(bits)
}

/// `FloatingDecimal.appendDecDigit`: `10 * v + digit(ch)` for `v >= 0`, saturating at 10^10.
// Java (JDK 25.0.1 src.zip): java.base/jdk/internal/math/FloatingDecimal.java:2265 FloatingDecimal.appendDecDigit
fn append_dec_digit(v: i64, ch: u8) -> i64 {
    if v < 10_000_000_000 / 10 {
        10 * v + i64::from(ch - b'0')
    } else {
        10_000_000_000
    }
}

/// `FloatingDecimal.isDigit`: `0-9`, or also `A-F` and `a-f` when not decimal.
// Java (JDK 25.0.1 src.zip): java.base/jdk/internal/math/FloatingDecimal.java:2270 FloatingDecimal.isDigit
fn is_digit(ch: u8, is_dec: bool) -> bool {
    ch.is_ascii_digit() || !is_dec && (b'a'..=b'f').contains(&(ch | 0b10_0000))
}

/// `FloatingDecimal.digitFor`: the value of the hex digit `ch`.
// Java (JDK 25.0.1 src.zip): java.base/jdk/internal/math/FloatingDecimal.java:2277 FloatingDecimal.digitFor
fn digit_for(ch: u8) -> u8 {
    if ch <= b'9' {
        ch - b'0'
    } else {
        (ch | 0b10_0000) - (b'a' - 10)
    }
}

/// `FloatingDecimal.skipWhitespaces`: the index after the characters in `['\0', ' ']` from `i`.
// Java (JDK 25.0.1 src.zip): java.base/jdk/internal/math/FloatingDecimal.java:2285 FloatingDecimal.skipWhitespaces
fn skip_whitespaces(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i] <= b' ' {
        i += 1;
    }
    i
}

/// `FloatingDecimal.scanSymbolic`: `sub` at `i`, then only whitespaces to the end.
// Java (JDK 25.0.1 src.zip): java.base/jdk/internal/math/FloatingDecimal.java:2295 FloatingDecimal.scanSymbolic
fn scan_symbolic(s: &str, i: usize, sub: &str) -> Result<(), String> {
    let high = i + sub.len();
    check(
        s,
        high <= s.len()
            && s.as_bytes()[i..high] == *sub.as_bytes()
            && skip_whitespaces(s.as_bytes(), high) == s.len(),
    )
}

/// `FloatingDecimal.checkMultiplePoints`.
// Java (JDK 25.0.1 src.zip): java.base/jdk/internal/math/FloatingDecimal.java:2306 FloatingDecimal.checkMultiplePoints
fn check_multiple_points(pt: usize, i: usize) -> Result<usize, String> {
    if pt != 0 {
        return Err("multiple points".to_string());
    }
    Ok(i)
}

/// `FloatingDecimal.MAX_OUT`, `OMITTED`, `L_HALF`, `R_HALF`.
const MAX_OUT: usize = 1_000;
const OMITTED: &str = " ... ";
const L_HALF: usize = (MAX_OUT - OMITTED.len()) / 2;
const R_HALF: usize = MAX_OUT - (L_HALF + OMITTED.len());

/// `FloatingDecimal.check(in, expected)`: "For input string: \"<in>\"", the input as given, its
/// middle replaced by `" ... "` when it is longer than `MAX_OUT` UTF-16 units.
// Java (JDK 25.0.1 src.zip): java.base/jdk/internal/math/FloatingDecimal.java:2318 FloatingDecimal.check
fn check(s: &str, expected: bool) -> Result<(), String> {
    if expected {
        return Ok(());
    }
    let units: Vec<u16> = s.encode_utf16().collect();
    let len = units.len();
    if len <= MAX_OUT {
        return Err(format!("For input string: \"{s}\""));
    }
    // PORT: a cut through a surrogate pair leaves an unpaired surrogate in Java's message, which
    // a Rust `String` cannot hold; it is held as `?`, what Java's writers give for it (the rule
    // of `blaze_util::net_util`'s host name, recorded in `tests/data/json_parse_errors/`).
    let text = |units: &[u16]| -> String {
        char::decode_utf16(units.iter().copied())
            .map(|c| c.unwrap_or('?'))
            .collect()
    };
    let (left, right) = (text(&units[..L_HALF]), text(&units[len - R_HALF..]));
    Err(format!("For input string: \"{left}{OMITTED}{right}\""))
}

/// A `java.math.BigDecimal` made by `new BigDecimal(String)`: the unscaled value's decimal
/// digits (ASCII, as written, leading zeros included) and the scale.
#[derive(Clone, Debug)]
pub struct BigDecimal {
    negative: bool,
    digits: String,
    scale: i64,
}

impl BigDecimal {
    /// `new BigDecimal(s)`, or `None` for its `NumberFormatException`: an optional sign, then
    /// decimal digits (`Character.digit(c, 10)`, so non-ASCII decimal digits count) with at most
    /// one point and at least one digit, then optionally `e` or `E`, an optional sign and digits.
    /// No white space. The scale (digits after the point, minus the exponent) must be an `int`;
    /// the exponent's digits, leading zeros aside, are at most ten.
    // Java (JDK): java/math/BigDecimal.java BigDecimal.<init>(String)
    pub fn parse(s: &str) -> Option<BigDecimal> {
        let mut chars = s.chars().peekable();
        let mut negative = false;
        match chars.peek() {
            Some('-') => {
                negative = true;
                chars.next();
            }
            Some('+') => {
                chars.next();
            }
            _ => {}
        }
        let mut digits = String::new();
        let mut fraction_digits: i64 = 0;
        let mut point_seen = false;
        let mut exponent: i64 = 0;
        while let Some(c) = chars.next() {
            if let Some(d) = decimal_digit(c) {
                digits.push(char::from(b'0' + d as u8));
                if point_seen {
                    fraction_digits += 1;
                }
            } else if c == '.' {
                if point_seen {
                    return None;
                }
                point_seen = true;
            } else if c == 'e' || c == 'E' {
                exponent = Self::parse_exponent(chars.by_ref())?;
                break;
            } else {
                return None;
            }
        }
        if digits.is_empty() {
            return None;
        }
        let scale = fraction_digits - exponent;
        i32::try_from(scale).ok()?;
        Some(BigDecimal {
            negative,
            digits,
            scale,
        })
    }

    /// `BigDecimal.parseExp`: what follows `e`, to the end of the string.
    fn parse_exponent(chars: impl Iterator<Item = char>) -> Option<i64> {
        let mut chars = chars.peekable();
        let negative = match chars.peek() {
            Some('-') => {
                chars.next();
                true
            }
            Some('+') => {
                chars.next();
                false
            }
            _ => false,
        };
        let mut value: i64 = 0;
        let mut significant = 0;
        let mut any = false;
        for c in chars {
            let d = decimal_digit(c)?;
            any = true;
            if significant > 0 || d != 0 {
                significant += 1;
                if significant > 10 {
                    return None;
                }
                value = value * 10 + i64::from(d);
            }
        }
        any.then_some(if negative { -value } else { value })
    }

    /// The digits without leading zeros (empty for zero) and the decimal exponent of the first.
    fn significand(&self) -> (&str, i64) {
        let sig = self.digits.trim_start_matches('0');
        (sig, sig.len() as i64 - 1 - self.scale)
    }

    /// `abs().compareTo(other.abs())`.
    pub fn compare_magnitude(&self, other: &BigDecimal) -> Ordering {
        let (a, a_exp) = self.significand();
        let (b, b_exp) = other.significand();
        match (a.is_empty(), b.is_empty()) {
            (true, true) => return Ordering::Equal,
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            (false, false) => {}
        }
        a_exp.cmp(&b_exp).then_with(|| {
            let (a, b) = (a.trim_end_matches('0'), b.trim_end_matches('0'));
            a.cmp(b)
        })
    }

    /// `doubleValue()`: correctly rounded, like Rust's parser; zero is `0.0` (a `BigDecimal` has
    /// no negative zero, so "-0" gives `0.0`), while a negative value too small for a double
    /// gives `-0.0`.
    // Java (JDK): java/math/BigDecimal.java BigDecimal.doubleValue
    pub fn double_value(&self) -> f64 {
        let (sig, _) = self.significand();
        if sig.is_empty() {
            return 0.0;
        }
        let sign = if self.negative { "-" } else { "" };
        format!("{sign}{sig}e{}", -self.scale)
            .parse::<f64>()
            .expect("a decimal literal")
    }
}

/// `Base64.getDecoder().decode(s)` (`url == false`) or `Base64.getUrlDecoder().decode(s)`:
/// the bytes, or the `IllegalArgumentException`'s message.
///
/// The string is first `s.getBytes(ISO_8859_1)`: a character above U+00FF, a surrogate pair
/// included, is one `?`. Padding is optional and the bits after the last full byte are not
/// checked ("AB" is one zero byte). The messages: "Input byte[] should at least have 2 bytes
/// for base64 bytes" (one byte); "Illegal base64 character <Integer.toString(byte, 16)>" (the
/// byte signed: 0xE9 is "-17"); "Input byte array has wrong 4-byte ending unit" (`=` where no
/// padding can stand, or a single `=` after two characters that is not last or not doubled);
/// "Last unit does not have enough valid bits" (one character in the last unit); "Input byte
/// array has incorrect ending byte at <index>" (anything after the padding).
// Java (JDK): java/util/Base64.java Base64.Decoder.decode(String)
// Java (JDK): java/util/Base64.java Base64.Decoder.decode0
pub fn base64_decode(s: &str, url: bool) -> Result<Vec<u8>, String> {
    let src: Vec<u8> = s
        .chars()
        .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?'))
        .collect();
    // decodedOutLength
    if src.is_empty() {
        return Ok(Vec::new());
    }
    if src.len() < 2 {
        return Err("Input byte[] should at least have 2 bytes for base64 bytes".to_string());
    }
    let value = |b: u8| -> Option<u32> {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' if !url => 62,
            b'/' if !url => 63,
            b'-' if url => 62,
            b'_' if url => 63,
            _ => return None,
        };
        Some(u32::from(v))
    };
    let mut dst = Vec::with_capacity(src.len() / 4 * 3 + 3);
    let mut bits: u32 = 0;
    let mut shift_to: i32 = 18;
    let mut sp = 0;
    while sp < src.len() {
        let b = src[sp];
        sp += 1;
        let Some(v) = value(b) else {
            if b == b'=' {
                // '=' ends the data. Refused here: at the start of a unit (18), or after two
                // symbols without a second '=' (6). After one symbol (12) the match below the
                // loop refuses it; after three (0) one '=' is right.
                let doubled = shift_to == 6 && sp < src.len() && {
                    sp += 1;
                    src[sp - 1] == b'='
                };
                if shift_to == 6 && !doubled || shift_to == 18 {
                    return Err("Input byte array has wrong 4-byte ending unit".to_string());
                }
                break;
            }
            return Err(format!(
                "Illegal base64 character {}",
                java_integer_to_string_16(b as i8)
            ));
        };
        bits |= v << shift_to;
        shift_to -= 6;
        if shift_to < 0 {
            dst.extend_from_slice(&[(bits >> 16) as u8, (bits >> 8) as u8, bits as u8]);
            shift_to = 18;
            bits = 0;
        }
    }
    match shift_to {
        6 => dst.push((bits >> 16) as u8),
        0 => dst.extend_from_slice(&[(bits >> 16) as u8, (bits >> 8) as u8]),
        12 => return Err("Last unit does not have enough valid bits".to_string()),
        _ => {}
    }
    if sp < src.len() {
        return Err(format!(
            "Input byte array has incorrect ending byte at {sp}"
        ));
    }
    Ok(dst)
}

/// `Integer.toString(b, 16)` of a byte widened to `int`: lower-case hex with a minus sign.
fn java_integer_to_string_16(b: i8) -> String {
    if b < 0 {
        format!("-{:x}", -i32::from(b))
    } else {
        format!("{b:x}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The number of strings `scripts/json-parse-errors/gen-doubles.py` writes.
    const DOUBLES_COUNT: usize = 4303;

    /// `doubles.txt`: each string, `Double.parseDouble`'s raw bits and those of the float it
    /// casts to (or `E` and the exception), and `new BigDecimal(s).doubleValue()`'s raw bits (or
    /// `E`), from the oracle's JDK. Decimal and hexadecimal forms, some with a suffix or
    /// surrounding whitespace (which `BigDecimal` refuses).
    #[test]
    fn double_values_match_the_oracle_jdk() {
        let data = include_str!("../tests/data/json_parse_errors/doubles.txt");
        let mut n = 0;
        for line in data.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            let s = f[0];
            assert_ne!(f[1], "E", "{s}: every generated string is valid");
            let want = u64::from_str_radix(f[1], 16).unwrap();
            let want_float = u32::from_str_radix(f[2], 16).unwrap();
            let got = double_parse_double(s).unwrap();
            assert_eq!(got.to_bits(), want, "Double.parseDouble({s})");
            assert_eq!((got as f32).to_bits(), want_float, "(float) of {s}");
            if f[3] == "E" {
                assert!(
                    BigDecimal::parse(s).is_none(),
                    "new BigDecimal({s:?}) throws"
                );
            } else {
                let big = BigDecimal::parse(s).expect(s).double_value();
                assert_eq!(
                    big.to_bits(),
                    u64::from_str_radix(f[3], 16).unwrap(),
                    "BigDecimal({s}).doubleValue()"
                );
            }
            n += 1;
        }
        assert_eq!(n, DOUBLES_COUNT);
    }

    #[test]
    fn the_double_range_constant_is_the_exact_product() {
        // new BigDecimal("1.7976931348623157E308").multiply(new BigDecimal("1.000001"))
        assert_eq!(17976931348623157u128 * 1000001, 17976949325554505623157u128);
    }

    #[test]
    fn signed_byte_hex() {
        assert_eq!(java_integer_to_string_16(0x2b), "2b");
        assert_eq!(java_integer_to_string_16(-23), "-17");
        assert_eq!(java_integer_to_string_16(-1), "-1");
        assert_eq!(java_integer_to_string_16(-128), "-80");
    }
}
