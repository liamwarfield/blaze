//! Port of `java.util.Formatter` (`String.format(format, args)`) for arguments that are all
//! `String`s, the only kind `CustomCommandLine.FormatArg` passes (each argument is expanded to its
//! command-line string first).
//!
//! The source is the JDK's `java.base/java/util/Formatter.java`; line numbers below are those of
//! JDK 21 (the source shipped with the JDK in the repository cache). Bazel 9.3.2 runs on its
//! embedded JDK 25; the expected values of the tests were printed by JDK 25
//! (`~/.cache/blaze/work/debugger-fix/fmt`, `Fmt.java`).
//!
//! A Java exception is a panic whose message is the exception's class name and its
//! `getMessage()`, as elsewhere in this crate (Java lets it escape `CommandLine.arguments`).
//!
//! PORT: no `Locale` is passed, so Java uses `Locale.getDefault(Locale.Category.FORMAT)`; the
//! Bazel client starts the server with `en_US.ISO-8859-1` (no locale-specific case mapping),
//! which `str::to_uppercase` (Unicode's default mapping) matches.

/// The flags of a format specifier.
// Java: java.base/java/util/Formatter.java:4627 Formatter.Flags
mod flags {
    pub const NONE: u32 = 0;
    pub const LEFT_JUSTIFY: u32 = 1 << 0;
    pub const UPPERCASE: u32 = 1 << 1;
    pub const ALTERNATE: u32 = 1 << 2;
    pub const PLUS: u32 = 1 << 3;
    pub const LEADING_SPACE: u32 = 1 << 4;
    pub const ZERO_PAD: u32 = 1 << 5;
    pub const GROUP: u32 = 1 << 6;
    pub const PARENTHESES: u32 = 1 << 7;
    pub const PREVIOUS: u32 = 1 << 8;

    pub fn contains(flags: u32, f: u32) -> bool {
        flags & f == f
    }

    pub fn contains_any(flags: u32, f: u32) -> bool {
        flags & f != 0
    }

    // Java: java.base/java/util/Formatter.java:4662 Formatter.Flags.parse
    pub fn parse(s: &[char]) -> u32 {
        let mut f = 0;
        for &c in s {
            let v = match c {
                '-' => LEFT_JUSTIFY,
                '#' => ALTERNATE,
                '+' => PLUS,
                ' ' => LEADING_SPACE,
                '0' => ZERO_PAD,
                ',' => GROUP,
                '(' => PARENTHESES,
                '<' => PREVIOUS,
                // The specifier's pattern admits no other flag character.
                _ => unreachable!("flag {c:?}"),
            };
            if contains(f, v) {
                panic!(
                    "java.util.DuplicateFormatFlagsException: Flags = '{}'",
                    to_string(v)
                );
            }
            f |= v;
        }
        f
    }

    // Java: java.base/java/util/Formatter.java:4690 Formatter.Flags.toString
    pub fn to_string(f: u32) -> String {
        let mut sb = String::new();
        for (flag, c) in [
            (LEFT_JUSTIFY, '-'),
            (UPPERCASE, '^'),
            (ALTERNATE, '#'),
            (PLUS, '+'),
            (LEADING_SPACE, ' '),
            (ZERO_PAD, '0'),
            (GROUP, ','),
            (PARENTHESES, '('),
            (PREVIOUS, '<'),
        ] {
            if contains(f, flag) {
                sb.push(c);
            }
        }
        sb
    }
}

// Java: java.base/java/util/Formatter.java:4747 Formatter.Conversion.isValid
fn conversion_is_valid(c: char) -> bool {
    matches!(
        c,
        'b' | 'B'
            | 's'
            | 'S'
            | 'h'
            | 'H'
            | 'c'
            | 'C'
            | 'd'
            | 'o'
            | 'x'
            | 'X'
            | 'e'
            | 'E'
            | 'g'
            | 'G'
            | 'f'
            | 'a'
            | 'A'
            | 'n'
            | '%'
    )
}

// Java: java.base/java/util/Formatter.java:4775 Formatter.Conversion.isGeneral
fn conversion_is_general(c: char) -> bool {
    matches!(c, 'b' | 'B' | 's' | 'S' | 'h' | 'H')
}

// Java: java.base/java/util/Formatter.java:4788 Formatter.Conversion.isCharacter
fn conversion_is_character(c: char) -> bool {
    matches!(c, 'c' | 'C')
}

// Java: java.base/java/util/Formatter.java:4797 Formatter.Conversion.isInteger
fn conversion_is_integer(c: char) -> bool {
    matches!(c, 'd' | 'o' | 'x' | 'X')
}

// Java: java.base/java/util/Formatter.java:4808 Formatter.Conversion.isFloat
fn conversion_is_float(c: char) -> bool {
    matches!(c, 'e' | 'E' | 'g' | 'G' | 'f' | 'a' | 'A')
}

// Java: java.base/java/util/Formatter.java:4822 Formatter.Conversion.isText
fn conversion_is_text(c: char) -> bool {
    matches!(c, 'n' | '%')
}

// Java: java.base/java/util/Formatter.java:4868 Formatter.DateTime.isValid
fn date_time_is_valid(c: char) -> bool {
    matches!(
        c,
        'H' | 'I'
            | 'k'
            | 'l'
            | 'M'
            | 'N'
            | 'L'
            | 'Q'
            | 'p'
            | 's'
            | 'S'
            | 'T'
            | 'z'
            | 'Z'
            | 'a'
            | 'A'
            | 'b'
            | 'B'
            | 'C'
            | 'd'
            | 'e'
            | 'h'
            | 'j'
            | 'm'
            | 'y'
            | 'Y'
            | 'r'
            | 'R'
            | 'c'
            | 'D'
            | 'F'
    )
}

/// The parts of a format string.
// Java: java.base/java/util/Formatter.java:2859 Formatter.FormatString
enum FormatString {
    /// Java `FixedString` (index -2).
    Fixed(String),
    Specifier(FormatSpecifier),
}

// Java: java.base/java/util/Formatter.java:2895 Formatter.FormatSpecifier
struct FormatSpecifier {
    /// -2: text (`%n`, `%%`); -1: the previous argument (`<`); 0: the next ordinary argument;
    /// else the explicit 1-based index.
    index: i32,
    flags: u32,
    width: i32,
    precision: i32,
    dt: bool,
    c: char,
}

/// Java `Integer.parseInt(s, 10)` of a run of ASCII digits: `None` on overflow
/// (`NumberFormatException`).
fn parse_int(digits: &[char]) -> Option<i32> {
    let mut v: i32 = 0;
    for d in digits {
        v = v.checked_mul(10)?.checked_add(d.to_digit(10)? as i32)?;
    }
    Some(v)
}

impl FormatSpecifier {
    // Java: java.base/java/util/Formatter.java:2970 FormatSpecifier.<init>(char)
    fn of_conversion(conv: char) -> FormatSpecifier {
        let mut spec = FormatSpecifier {
            index: 0,
            flags: flags::NONE,
            width: -1,
            precision: -1,
            dt: false,
            c: conv,
        };
        if conv.is_uppercase() {
            spec.flags = flags::UPPERCASE;
            spec.c = conv.to_ascii_lowercase();
        }
        if conversion_is_text(conv) {
            spec.index = -2;
        }
        spec
    }

    // Java: java.base/java/util/Formatter.java:2981 FormatSpecifier.<init>(String, Matcher)
    fn of_match(m: &SpecifierMatch<'_>) -> FormatSpecifier {
        let mut spec = FormatSpecifier {
            index: 0,
            flags: flags::NONE,
            width: -1,
            precision: -1,
            dt: false,
            c: m.conversion,
        };
        // Java: java.base/java/util/Formatter.java:2905 FormatSpecifier.index
        if let Some(digits) = m.index {
            match parse_int(digits) {
                Some(index) if index > 0 => spec.index = index,
                Some(index) => panic!(
                    "java.util.IllegalFormatArgumentIndexException: Illegal format argument \
                     index = {index}"
                ),
                None => panic!(
                    "java.util.IllegalFormatArgumentIndexException: Format argument index: (not \
                     representable as int)"
                ),
            }
        }
        // Java: java.base/java/util/Formatter.java:2923 FormatSpecifier.flags
        spec.flags = flags::parse(m.flags);
        if flags::contains(spec.flags, flags::PREVIOUS) {
            spec.index = -1;
        }
        // Java: java.base/java/util/Formatter.java:2929 FormatSpecifier.width
        if let Some(digits) = m.width {
            match parse_int(digits) {
                Some(width) => spec.width = width,
                None => panic!("java.util.IllegalFormatWidthException: {}", i32::MIN),
            }
        }
        // Java: java.base/java/util/Formatter.java:2941 FormatSpecifier.precision
        if let Some(digits) = m.precision {
            match parse_int(digits) {
                Some(precision) => spec.precision = precision,
                None => panic!("java.util.IllegalFormatPrecisionException: {}", i32::MIN),
            }
        }
        if let Some(t) = m.date_time {
            spec.dt = true;
            if t == 'T' {
                spec.flags |= flags::UPPERCASE;
            }
        }
        // Java: java.base/java/util/Formatter.java:2954 FormatSpecifier.conversion
        if !spec.dt {
            if !conversion_is_valid(spec.c) {
                panic!(
                    "java.util.UnknownFormatConversionException: Conversion = '{}'",
                    spec.c
                );
            }
            if spec.c.is_uppercase() {
                spec.flags |= flags::UPPERCASE;
                spec.c = spec.c.to_ascii_lowercase();
            }
            if conversion_is_text(spec.c) {
                spec.index = -2;
            }
        }

        if spec.dt {
            spec.check_date_time();
        } else if conversion_is_general(spec.c) {
            spec.check_general();
        } else if conversion_is_character(spec.c) {
            spec.check_character();
        } else if conversion_is_integer(spec.c) {
            spec.check_integer();
        } else if conversion_is_float(spec.c) {
            spec.check_float();
        } else if conversion_is_text(spec.c) {
            spec.check_text();
        } else {
            panic!(
                "java.util.UnknownFormatConversionException: Conversion = '{}'",
                spec.c
            );
        }
        spec
    }

    // Java: java.base/java/util/Formatter.java:3211 FormatSpecifier.toString
    fn to_java_string(&self) -> String {
        let mut sb = String::from("%");
        sb.push_str(&flags::to_string(self.flags & !flags::UPPERCASE));
        if self.index > 0 {
            sb.push_str(&format!("{}$", self.index));
        }
        if self.width != -1 {
            sb.push_str(&self.width.to_string());
        }
        if self.precision != -1 {
            sb.push_str(&format!(".{}", self.precision));
        }
        let upper = flags::contains(self.flags, flags::UPPERCASE);
        if self.dt {
            sb.push(if upper { 'T' } else { 't' });
        }
        sb.push(if upper {
            self.c.to_ascii_uppercase()
        } else {
            self.c
        });
        sb
    }

    fn missing_width(&self) -> ! {
        panic!(
            "java.util.MissingFormatWidthException: {}",
            self.to_java_string()
        )
    }

    // Java: java.base/java/util/Formatter.java:4509 FormatSpecifier.failMismatch
    fn fail_mismatch(f: u32, c: char) -> ! {
        panic!(
            "java.util.FormatFlagsConversionMismatchException: Conversion = {c}, Flags = {}",
            flags::to_string(f)
        )
    }

    // Java: java.base/java/util/Formatter.java:4514 FormatSpecifier.failConversion
    fn fail_conversion(c: char) -> ! {
        panic!("java.util.IllegalFormatConversionException: {c} != java.lang.String")
    }

    // Java: java.base/java/util/Formatter.java:3228 FormatSpecifier.checkGeneral
    fn check_general(&self) {
        if (self.c == 'b' || self.c == 'h') && flags::contains(self.flags, flags::ALTERNATE) {
            Self::fail_mismatch(flags::ALTERNATE, self.c);
        }
        // '-' requires a width
        if self.width == -1 && flags::contains(self.flags, flags::LEFT_JUSTIFY) {
            self.missing_width();
        }
        self.check_bad_flags(
            flags::PLUS
                | flags::LEADING_SPACE
                | flags::ZERO_PAD
                | flags::GROUP
                | flags::PARENTHESES,
        );
    }

    // Java: java.base/java/util/Formatter.java:3239 FormatSpecifier.checkDateTime
    fn check_date_time(&self) {
        if self.precision != -1 {
            panic!(
                "java.util.IllegalFormatPrecisionException: {}",
                self.precision
            );
        }
        if !date_time_is_valid(self.c) {
            panic!(
                "java.util.UnknownFormatConversionException: Conversion = 't{}'",
                self.c
            );
        }
        self.check_bad_flags(
            flags::ALTERNATE
                | flags::PLUS
                | flags::LEADING_SPACE
                | flags::ZERO_PAD
                | flags::GROUP
                | flags::PARENTHESES,
        );
        // '-' requires a width
        if self.width == -1 && flags::contains(self.flags, flags::LEFT_JUSTIFY) {
            self.missing_width();
        }
    }

    // Java: java.base/java/util/Formatter.java:3251 FormatSpecifier.checkCharacter
    fn check_character(&self) {
        if self.precision != -1 {
            panic!(
                "java.util.IllegalFormatPrecisionException: {}",
                self.precision
            );
        }
        self.check_bad_flags(
            flags::ALTERNATE
                | flags::PLUS
                | flags::LEADING_SPACE
                | flags::ZERO_PAD
                | flags::GROUP
                | flags::PARENTHESES,
        );
        // '-' requires a width
        if self.width == -1 && flags::contains(self.flags, flags::LEFT_JUSTIFY) {
            self.missing_width();
        }
    }

    // Java: java.base/java/util/Formatter.java:3261 FormatSpecifier.checkInteger
    fn check_integer(&self) {
        self.check_numeric();
        if self.precision != -1 {
            panic!(
                "java.util.IllegalFormatPrecisionException: {}",
                self.precision
            );
        }
        if self.c == 'd' {
            self.check_bad_flags(flags::ALTERNATE);
        } else {
            self.check_bad_flags(flags::GROUP);
        }
    }

    // Java: java.base/java/util/Formatter.java:3274 FormatSpecifier.checkBadFlags
    fn check_bad_flags(&self, bad_flags: u32) {
        if self.flags & bad_flags != 0 {
            Self::fail_mismatch(self.flags & bad_flags, self.c);
        }
    }

    // Java: java.base/java/util/Formatter.java:3280 FormatSpecifier.checkFloat
    fn check_float(&self) {
        self.check_numeric();
        match self.c {
            'f' => {}
            'a' => self.check_bad_flags(flags::PARENTHESES | flags::GROUP),
            'e' => self.check_bad_flags(flags::GROUP),
            'g' => self.check_bad_flags(flags::ALTERNATE),
            _ => {}
        }
    }

    // Java: java.base/java/util/Formatter.java:3292 FormatSpecifier.checkNumeric
    fn check_numeric(&self) {
        // The width and the precision are never negative here: the pattern admits digits only
        // (Java's checks of `width < 0` and `precision < 0` cannot fire).
        // Without a width, the left-justify and zero-pad flags are refused.
        if self.width == -1
            && flags::contains_any(self.flags, flags::LEFT_JUSTIFY | flags::ZERO_PAD)
        {
            self.missing_width();
        }
        // bad combination
        if flags::contains(self.flags, flags::PLUS | flags::LEADING_SPACE)
            || flags::contains(self.flags, flags::LEFT_JUSTIFY | flags::ZERO_PAD)
        {
            panic!(
                "java.util.IllegalFormatFlagsException: Flags = '{}'",
                flags::to_string(self.flags)
            );
        }
    }

    // Java: java.base/java/util/Formatter.java:3310 FormatSpecifier.checkText
    fn check_text(&self) {
        if self.precision != -1 {
            panic!(
                "java.util.IllegalFormatPrecisionException: {}",
                self.precision
            );
        }
        match self.c {
            '%' => {
                if self.flags != flags::LEFT_JUSTIFY && self.flags != flags::NONE {
                    panic!(
                        "java.util.IllegalFormatFlagsException: Flags = '{}'",
                        flags::to_string(self.flags)
                    );
                }
                // '-' requires a width
                if self.width == -1 && flags::contains(self.flags, flags::LEFT_JUSTIFY) {
                    self.missing_width();
                }
            }
            'n' => {
                if self.width != -1 {
                    panic!("java.util.IllegalFormatWidthException: {}", self.width);
                }
                if self.flags != flags::NONE {
                    panic!(
                        "java.util.IllegalFormatFlagsException: Flags = '{}'",
                        flags::to_string(self.flags)
                    );
                }
            }
            _ => unreachable!("text conversion {:?}", self.c),
        }
    }

    /// Prints the specifier with the argument `arg` (`None` for text: `%n`, `%%`).
    // Java: java.base/java/util/Formatter.java:3012 FormatSpecifier.print
    fn print(&self, out: &mut String, arg: Option<&str>) {
        if self.dt {
            // Java: printDateTime: a String is none of Long, Date, Calendar, TemporalAccessor.
            Self::fail_conversion(self.c);
        }
        match self.c {
            // Java: printInteger, printFloat, printCharacter: a String is none of their types.
            'd' | 'o' | 'x' | 'e' | 'g' | 'f' | 'a' | 'c' => Self::fail_conversion(self.c),
            // Java: java.base/java/util/Formatter.java:3162 FormatSpecifier.printBoolean (a
            // non-null argument that is not a Boolean).
            'b' => self.print_string(out, "true"),
            // Java: java.base/java/util/Formatter.java:3147 FormatSpecifier.printString (a
            // String is not Formattable).
            's' => {
                if flags::contains(self.flags, flags::ALTERNATE) {
                    Self::fail_mismatch(flags::ALTERNATE, 's');
                }
                self.print_string(out, arg.expect("an argument"));
            }
            // Java: java.base/java/util/Formatter.java:3173 FormatSpecifier.printHashCode
            'h' => {
                let hex = format!("{:x}", java_string_hash_code(arg.expect("an argument")));
                self.print_string(out, &hex);
            }
            // System.lineSeparator() on Linux.
            'n' => out.push('\n'),
            '%' => self.print_string(out, "%"),
            _ => unreachable!("conversion {:?}", self.c),
        }
    }

    // Java: java.base/java/util/Formatter.java:3180 FormatSpecifier.print(Formatter, String, Locale)
    fn print_string(&self, out: &mut String, s: &str) {
        let mut s = s.to_owned();
        if self.precision != -1 && (self.precision as usize) < utf16_len(&s) {
            s = utf16_prefix(&s, self.precision as usize);
        }
        if flags::contains(self.flags, flags::UPPERCASE) {
            s = s.to_uppercase();
        }
        self.append_justified(out, &s);
    }

    // Java: java.base/java/util/Formatter.java:3193 FormatSpecifier.appendJustified
    fn append_justified(&self, out: &mut String, cs: &str) {
        if self.width == -1 {
            out.push_str(cs);
            return;
        }
        let pad_right = flags::contains(self.flags, flags::LEFT_JUSTIFY);
        let sp = self.width as i64 - utf16_len(cs) as i64;
        if pad_right {
            out.push_str(cs);
        }
        for _ in 0..sp.max(0) {
            out.push(' ');
        }
        if !pad_right {
            out.push_str(cs);
        }
    }
}

/// Java `String.length()`: UTF-16 units.
fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// Java `s.substring(0, n)` for `n` below `s.length()`.
///
/// PORT: a Rust `str` cannot hold the lone high surrogate Java keeps when `n` splits a character
/// outside the BMP; that case fails loudly. (Blaze's internal strings hold one byte per char, all
/// in the BMP, so it does not arise from them.)
fn utf16_prefix(s: &str, n: usize) -> String {
    let mut units = 0;
    let mut out = String::new();
    for c in s.chars() {
        if units + c.len_utf16() > n {
            if units < n {
                panic!(
                    "String.format: the precision {n} splits the character {c:?} of {s:?} (a \
                     lone UTF-16 surrogate)"
                );
            }
            break;
        }
        units += c.len_utf16();
        out.push(c);
    }
    out
}

/// Java `String.hashCode()`: `s[0]*31^(n-1) + ... + s[n-1]` over UTF-16 units, in `int`
/// arithmetic.
fn java_string_hash_code(s: &str) -> u32 {
    let mut h: i32 = 0;
    for u in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(u as i32);
    }
    h as u32
}

/// A match of Java's `FORMAT_SPECIFIER` pattern at a `%`:
/// its parts in order, each optional but the last: an argument index closed by `$`; flags
/// drawn from `-#+ 0,(<`; a width; a `.` with a precision; a `t` or `T`; one conversion
/// letter, or `%`.
struct SpecifierMatch<'a> {
    index: Option<&'a [char]>,
    flags: &'a [char],
    width: Option<&'a [char]>,
    /// The digits after the `.`.
    precision: Option<&'a [char]>,
    date_time: Option<char>,
    conversion: char,
    /// The position after the match.
    end: usize,
}

/// Java `FORMAT_SPECIFIER_PATTERN.matcher(s).find(n) && m.start() == n`, `n` at a `%`.
///
/// The regex's backtracking reduces to two choices: the index group exists only when its digits
/// are followed by `$` (otherwise the flags and width groups cannot reach a conversion through
/// the `$`); and `[tT]` is taken only when a conversion character follows it (otherwise the
/// `t`/`T` is the conversion). Giving fewer `0` flags to the width group never changes whether
/// the rest matches.
fn match_specifier(s: &[char], n: usize) -> Option<SpecifierMatch<'_>> {
    let digits_end = |from: usize| {
        let mut i = from;
        while i < s.len() && s[i].is_ascii_digit() {
            i += 1;
        }
        i
    };
    let is_conversion = |c: char| c.is_ascii_alphabetic() || c == '%';
    let mut i = n + 1;
    let mut index = None;
    let d = digits_end(i);
    if d > i && d < s.len() && s[d] == '$' {
        index = Some(&s[i..d]);
        i = d + 1;
    }
    let flags_start = i;
    while i < s.len() && "-#+ 0,(<".contains(s[i]) {
        i += 1;
    }
    let flags = &s[flags_start..i];
    let mut width = None;
    let d = digits_end(i);
    if d > i {
        width = Some(&s[i..d]);
        i = d;
    }
    let mut precision = None;
    if i < s.len() && s[i] == '.' {
        let d = digits_end(i + 1);
        if d > i + 1 {
            precision = Some(&s[i + 1..d]);
            i = d;
        }
    }
    let mut date_time = None;
    if i + 1 < s.len() && (s[i] == 't' || s[i] == 'T') && is_conversion(s[i + 1]) {
        date_time = Some(s[i]);
        i += 1;
    }
    if i < s.len() && is_conversion(s[i]) {
        Some(SpecifierMatch {
            index,
            flags,
            width,
            precision,
            date_time,
            conversion: s[i],
            end: i + 1,
        })
    } else {
        None
    }
}

/// Finds the format specifiers of a format string.
// Java: java.base/java/util/Formatter.java:2816 Formatter.parse
fn parse(s: &[char]) -> Vec<FormatString> {
    let mut al = Vec::new();
    let mut i = 0;
    let max = s.len();
    while i < max {
        let Some(n) = s[i..].iter().position(|&c| c == '%').map(|p| p + i) else {
            // Nothing from i up to max holds a `%`: all of it is kept as fixed text.
            al.push(FormatString::Fixed(s[i..max].iter().collect()));
            break;
        };
        if i != n {
            // Whatever lies between i and this `%` is kept as fixed text.
            al.push(FormatString::Fixed(s[i..n].iter().collect()));
        }
        i = n + 1;
        if i >= max {
            // Trailing %
            panic!("java.util.UnknownFormatConversionException: Conversion = '%'");
        }
        let c = s[i];
        if conversion_is_valid(c) {
            al.push(FormatString::Specifier(FormatSpecifier::of_conversion(c)));
            i += 1;
        } else {
            match match_specifier(s, n) {
                Some(m) => {
                    al.push(FormatString::Specifier(FormatSpecifier::of_match(&m)));
                    i = m.end;
                }
                None => panic!("java.util.UnknownFormatConversionException: Conversion = '{c}'"),
            }
        }
    }
    al
}

/// Java `String.format(format, args)` with `String` arguments.
// Java: java.base/java/util/Formatter.java:2766 Formatter.format
pub fn java_string_format(format: &str, args: &[String]) -> String {
    let chars: Vec<char> = format.chars().collect();
    let mut out = String::with_capacity(format.len());
    // The argument that a `<` index means: the one used most recently.
    let mut last: i64 = -1;
    // last ordinary index
    let mut lasto: i64 = -1;
    for fs in parse(&chars) {
        let spec = match fs {
            FormatString::Fixed(text) => {
                out.push_str(&text);
                continue;
            }
            FormatString::Specifier(spec) => spec,
        };
        let missing = || -> ! {
            panic!(
                "java.util.MissingFormatArgumentException: Format specifier '{}'",
                spec.to_java_string()
            )
        };
        match spec.index {
            // fixed string, "%n", or "%%"
            -2 => spec.print(&mut out, None),
            // relative index
            -1 => {
                if last < 0 || last > args.len() as i64 - 1 {
                    missing();
                }
                spec.print(&mut out, Some(&args[last as usize]));
            }
            // ordinary index
            0 => {
                lasto += 1;
                last = lasto;
                if lasto > args.len() as i64 - 1 {
                    missing();
                }
                spec.print(&mut out, Some(&args[lasto as usize]));
            }
            // explicit index
            index => {
                last = index as i64 - 1;
                if last > args.len() as i64 - 1 {
                    missing();
                }
                spec.print(&mut out, Some(&args[last as usize]));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::java_string_format;

    /// `String.format(spec, "ab", "Cd", "e")` on JDK 25 (`Fmt.java`): the result in brackets
    /// (`\n` written as `\\n`), or the exception's simple class name and message.
    const JAVA: &str = include_str!("java_formatter_jdk25.txt");

    #[test]
    fn string_arguments_as_jdk25() {
        let args = ["ab".to_owned(), "Cd".to_owned(), "e".to_owned()];
        let mut rows = 0;
        for line in JAVA.lines() {
            let (spec, want) = line.split_once('\t').expect("SPEC<TAB>RESULT");
            let got = std::panic::catch_unwind(|| java_string_format(spec, &args));
            let got = match got {
                Ok(s) => format!("[{}]", s.replace('\n', "\\n")),
                Err(p) => {
                    let msg = p
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap();
                    msg.strip_prefix("java.util.").unwrap_or(&msg).to_owned()
                }
            };
            assert_eq!(got, want, "{spec}");
            rows += 1;
        }
        assert_eq!(rows, 119);
    }

    #[test]
    fn hash_code_and_uppercase_outside_ascii() {
        // Java: "ß".toUpperCase() is "SS" (two units: the width counts them).
        assert_eq!(java_string_format("%-3S|", &["ß".to_owned()]), "SS |");
        // Java: "\u{e9}".hashCode() == 233.
        assert_eq!(java_string_format("%h", &["\u{e9}".to_owned()]), "e9");
    }
}
