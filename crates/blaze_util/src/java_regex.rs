//! `java.util.regex.Pattern` (JDK 25.0.2, the JDK embedded in Bazel 9.3.2).
//!
//! [`Pattern`] runs on [`engine`], a port of JDK 25.0.2's `Pattern` and `Matcher`: Java's parser
//! builds Java's node graph and Java's `match` methods run it over the input as UTF-16 units,
//! with `Character`'s tables, `Grapheme` and `Normalizer` generated from that JDK
//! (`scripts/java-char-tables/run`). Its tests are the port of `RegExTest`; the tests
//! `java_regex_compare` and `engine::compare_test` check it against the JDK on the cases of
//! `scripts/java-regex-compare/run`. A compiled pattern is immutable and shared: a copy of a
//! [`Pattern`] shares its program (as Java shares a `Pattern` by reference).

use std::fmt;
use std::sync::Arc;

mod case_table;
mod char_name_table;
mod char_tables;
// The engine ports the whole API of `Pattern` and `Matcher`; [`Pattern`] uses part of it, and the
// port of `RegExTest` (the engine's tests) exercises the rest.
#[allow(dead_code)]
pub(crate) mod engine;
// `UnicodeScript.name` is used by the engine's tests only.
// `java_character`'s tests check its digit table against `get_type`.
#[allow(dead_code)]
pub(crate) mod java_char;
// `NORMALIZATION_TESTS` is used by the engine's tests only.
#[allow(dead_code)]
mod normalization_table;

/// `Character.isJavaIdentifierStart(int)` over the JDK 25.0.2 tables; false for a value that is
/// not a code point (Java: above `MAX_CODE_POINT`).
// Java (JDK): java/lang/Character.java Character.isJavaIdentifierStart(int)
pub fn is_java_identifier_start(cp: u32) -> bool {
    i32::try_from(cp).is_ok_and(java_char::is_java_identifier_start)
}

/// `Character.isJavaIdentifierPart(int)` over the JDK 25.0.2 tables; false for a value that is
/// not a code point (Java: above `MAX_CODE_POINT`).
// Java (JDK): java/lang/Character.java Character.isJavaIdentifierPart(int)
pub fn is_java_identifier_part(cp: u32) -> bool {
    i32::try_from(cp).is_ok_and(java_char::is_java_identifier_part)
}

// Java: java/util/regex/Pattern.java Pattern.UNIX_LINES and the other flag constants.
/// `Pattern.UNIX_LINES` (`(?d)`).
pub const UNIX_LINES: i32 = 0x01;
/// `Pattern.CASE_INSENSITIVE` (`(?i)`).
pub const CASE_INSENSITIVE: i32 = 0x02;
/// `Pattern.COMMENTS` (`(?x)`).
pub const COMMENTS: i32 = 0x04;
/// `Pattern.MULTILINE` (`(?m)`).
pub const MULTILINE: i32 = 0x08;
/// `Pattern.LITERAL`.
pub const LITERAL: i32 = 0x10;
/// `Pattern.DOTALL` (`(?s)`).
pub const DOTALL: i32 = 0x20;
/// `Pattern.UNICODE_CASE` (`(?u)`).
pub const UNICODE_CASE: i32 = 0x40;
/// `Pattern.CANON_EQ` (`(?c)`).
pub const CANON_EQ: i32 = 0x80;
/// `Pattern.UNICODE_CHARACTER_CLASS` (`(?U)`).
pub const UNICODE_CHARACTER_CLASS: i32 = 0x100;

/// `java.util.regex.PatternSyntaxException`.
// Java: java/util/regex/PatternSyntaxException.java
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternSyntaxException {
    desc: String,
    pattern: String,
    index: i32,
}

impl PatternSyntaxException {
    /// `getDescription()`.
    pub fn get_description(&self) -> &str {
        &self.desc
    }

    /// `getIndex()`.
    pub fn get_index(&self) -> i32 {
        self.index
    }

    /// `getPattern()`.
    pub fn get_pattern(&self) -> &str {
        &self.pattern
    }

    // Java: java/util/regex/PatternSyntaxException.java:102 PatternSyntaxException.getMessage
    /// `getMessage()`: the description, the index, the pattern and a caret under the index
    /// (`System.lineSeparator()` is `\n`). Lengths and positions count UTF-16 units, as Java.
    pub fn get_message(&self) -> String {
        let mut sb = String::new();
        sb.push_str(&self.desc);
        if self.index >= 0 {
            sb.push_str(" near index ");
            sb.push_str(&self.index.to_string());
        }
        sb.push('\n');
        sb.push_str(&self.pattern);
        let units: Vec<u16> = self.pattern.encode_utf16().collect();
        if self.index >= 0 && (self.index as usize) < units.len() {
            sb.push('\n');
            for &unit in &units[..self.index as usize] {
                sb.push(if unit == u16::from(b'\t') { '\t' } else { ' ' });
            }
            sb.push('^');
        }
        sb
    }
}

impl fmt::Display for PatternSyntaxException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.get_message())
    }
}

impl std::error::Error for PatternSyntaxException {}

/// Why a match boundary inside a surrogate pair, and so a result with a lone surrogate, cannot
/// come from a call site of Bazel 9.3.2 (`docs/decisions.md`, entry of 2026-12-12 21:24, ruling
/// (A): unreachable by Java's own code). Evidence: probes run on the oracle's embedded JDK
/// 25.0.2, record `~/.cache/blaze/work/sweep-2/probe-surrogate-2/surrogate-output.txt` sha256
/// 00008ff7ab00c2846f22a807912b5265f8c40995b9fcaa749cf549ff7f2c2b78 (the output of
/// `SplitProbe.java`, `AlignedProbe.java` and `SurrogateProbe.java`, each named in it with its
/// sha256).
///
/// - In Java a boundary falls between the two units of a supplementary char only where the
///   matcher starts a match at the low surrogate's index or steps past an empty match into it:
///   `Start` moves its start index on by one char (`java/util/regex/Pattern.java:3786, JDK
///   25.0.2`, in `Start.match` at :3780), and `find()` after an empty match moves on by one char
///   (`java/util/regex/Matcher.java:773, JDK 25.0.2`, in `Matcher.find` at :770). On
///   `"a\u{1F600}b"`, `\B` finds `[2,2)` and `split("")` gives the two halves.
/// - A lone surrogate in a pattern does not match half of a pair. The parser counts it with the
///   supplementary chars (`java/util/regex/Pattern.java:2224, JDK 25.0.2`, `isSupplementary`;
///   :2952 in `single`), so its node reads a whole code point (:4106 to :4107 in
///   `CharProperty.match`) and the pattern starts with `StartS`, which does not start a match at
///   a low surrogate that follows a high one (:3830 to :3833 in `StartS.match`; chosen at :1963
///   and :1968). `.` reads a whole code point too (a `CharProperty`, :2357 to :2365). A class
///   built only from BMP chars that are not surrogates reads one char (:4131 to :4134 in
///   `BmpCharProperty.match`), so it never matches a surrogate. In the record, `\uDE00`,
///   `[\uD83D]` and `(?<=\uD83D)` find nothing; after `matches()` succeeds, `replaceFirst` and
///   the groups of `find()` are aligned (`(\B|.)*` gives group 1 `[3,4)`).
/// - So the input must hold a supplementary char. Every input of a call site is an internal
///   string (one char per byte, U+0000 to U+00FF) except one: Starlark strings
///   (`--internal_starlark_utf_8_byte_strings`, default true,
///   `lib/packages/semantics/BuildLanguageOptions.java:802`; with false, Blaze stops loudly at
///   the site of starlark-rust patch 0088), paths, option values and spawn arguments, at
///   `RegexPatternOption`, `RegexFilter`, `OutputFilter`, `Scrubber.java:180` (find on a spawn
///   argument), `PyBuiltins`, `CcCommon`, `AqueryActionFilter`, `IncludeParser.java:285`/`:406`
///   (path strings).
/// - The exception is `UrlRewriter.applyRewriteRules`: the URI may come from a registry's
///   `source.json` decoded as UTF-8 (`lib/bazel/bzlmod/IndexRegistry.java:311`), but
///   `UrlRewriter.java:270` calls `matches()` before `replaceFirst` at `:274`, so the match starts
///   at 0 and stays aligned; its replacements come from a UTF-8 reader (`UrlRewriter.java:125`),
///   which never yields a lone surrogate (nor do `IncludeParser.java:214`'s hints).
/// - The fixed patterns put every boundary next to an ASCII char or at an end of the input:
///   `ThreadDumpAnalyzer.java:38`, `RegexUtil.java:33`, `ShowIncludesFilter.java:99`,
///   `DocstringUtils.java:336`, `CommandLinePathFactory.java:47`, the JDK's
///   `CgroupSubsystemFactory.MOUNTINFO_PATTERN`.
/// - `split` and `replaceAll`, which step past empty matches, have one call site,
///   `DocstringUtils.java:340` (`\s*,\s*`), which cannot match empty.
fn split_surrogate_pair(pattern: &str, what: &str) -> ! {
    unreachable!(
        "java.util.regex.Pattern: {what} in '{pattern}': no call site of Bazel 9.3.2 gives a \
         supplementary char where a match can split it (see `split_surrogate_pair`)"
    )
}

/// A compiled `java.util.regex.Pattern`, run by the port of `Pattern` and `Matcher`
/// ([`engine`]): `Matcher.find()`, `matches()` and the replacement methods on a fresh matcher
/// over the whole input. Inputs and results are Rust strings; offsets are byte offsets into the
/// input (the engine works on UTF-16 units, as Java does).
///
/// Equality: `Pattern` does not override `equals`; callers compare [`Pattern::pattern`].
#[derive(Clone)]
pub struct Pattern {
    engine: Arc<engine::Pattern>,
}

/// An exception `Matcher.replaceFirst` throws on a bad replacement string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplacementException {
    /// `IllegalArgumentException` with this message.
    IllegalArgument(String),
    /// `IndexOutOfBoundsException` with this message.
    IndexOutOfBounds(String),
}

impl fmt::Display for ReplacementException {
    /// `Throwable.toString()`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReplacementException::IllegalArgument(m) => {
                write!(f, "java.lang.IllegalArgumentException: {m}")
            }
            ReplacementException::IndexOutOfBounds(m) => {
                write!(f, "java.lang.IndexOutOfBoundsException: {m}")
            }
        }
    }
}

impl From<engine::matcher::MatcherError> for ReplacementException {
    fn from(e: engine::matcher::MatcherError) -> Self {
        use engine::matcher::MatcherError;
        match e {
            MatcherError::IllegalArgument(m) => ReplacementException::IllegalArgument(m),
            MatcherError::IndexOutOfBounds(m) => ReplacementException::IndexOutOfBounds(m),
            // The replacement methods match first; they never see a matcher without a match.
            MatcherError::IllegalState(m) => panic!("java.lang.IllegalStateException: {m}"),
        }
    }
}

/// A Rust string as the UTF-16 text the engine matches, with the byte offset of each UTF-16
/// index.
struct Utf16Input<'a> {
    input: &'a str,
    units: Vec<u16>,
    /// `byte_at[i]`: the byte offset of UTF-16 index `i` (`usize::MAX` inside a surrogate pair);
    /// `byte_at[units.len()]` is `input.len()`.
    byte_at: Vec<usize>,
}

impl<'a> Utf16Input<'a> {
    fn new(input: &'a str) -> Utf16Input<'a> {
        let mut units = Vec::with_capacity(input.len());
        let mut byte_at = Vec::with_capacity(input.len() + 1);
        let mut buf = [0u16; 2];
        for (byte, c) in input.char_indices() {
            let encoded = c.encode_utf16(&mut buf);
            byte_at.push(byte);
            if encoded.len() == 2 {
                byte_at.push(usize::MAX);
            }
            units.extend_from_slice(encoded);
        }
        byte_at.push(input.len());
        Utf16Input {
            input,
            units,
            byte_at,
        }
    }

    /// The byte offset of UTF-16 index `i` of a match. Java's match can start or end between
    /// the two units of a supplementary char, where a Rust string cannot be cut; no call site
    /// of Bazel's gives such an input ([`split_surrogate_pair`]).
    fn byte(&self, pattern: &str, i: i32) -> usize {
        let b = self.byte_at[i as usize];
        if b == usize::MAX {
            split_surrogate_pair(
                pattern,
                &format!(
                    "a match boundary inside a surrogate pair (UTF-16 index {i} of {:?})",
                    self.input
                ),
            );
        }
        b
    }

    /// The spans of groups 0..=n of a successful match, as byte offsets.
    fn spans(
        &self,
        pattern: &str,
        m: &engine::matcher::Matcher<'_>,
    ) -> Vec<Option<(usize, usize)>> {
        (0..=m.group_count())
            .map(|g| {
                let (s, e) = m.group_span(g);
                (s >= 0 && e >= 0).then(|| (self.byte(pattern, s), self.byte(pattern, e)))
            })
            .collect()
    }
}

/// UTF-16 units of a result the engine built from the input and a replacement (both valid
/// strings) as a Rust string. A lone surrogate (a group boundary inside a surrogate pair)
/// cannot be in a Rust string; no call site of Bazel's gives one ([`split_surrogate_pair`]).
fn utf16_result(pattern: &str, units: &[u16]) -> String {
    String::from_utf16(units).unwrap_or_else(|_| {
        split_surrogate_pair(
            pattern,
            "a result with a lone surrogate (a group inside a surrogate pair)",
        )
    })
}

impl Pattern {
    // Java: java/util/regex/Pattern.java Pattern.compile(String, int)
    /// `Pattern.compile(pattern, flags)`; the error is `PatternSyntaxException.getMessage()`.
    pub fn compile(pattern: &str, flags: i32) -> Result<Pattern, String> {
        Pattern::compile_with_syntax_exception(pattern, flags).map_err(|e| e.get_message())
    }

    /// `Pattern.compile(pattern, flags)` with the `PatternSyntaxException` itself (for callers
    /// that print its description and index).
    // Java: java/util/regex/Pattern.java Pattern.compile(String, int)
    pub fn compile_with_syntax_exception(
        pattern: &str,
        flags: i32,
    ) -> Result<Pattern, PatternSyntaxException> {
        Ok(Pattern {
            engine: Arc::new(engine::Pattern::compile(pattern, flags)?),
        })
    }

    /// `pattern()`.
    pub fn pattern(&self) -> &str {
        self.engine.pattern()
    }

    /// Same as [`Pattern::pattern`].
    pub fn as_str(&self) -> &str {
        self.engine.pattern()
    }

    /// `flags()`: the flags given to [`Pattern::compile`] with the inline flags of the
    /// pattern's top level applied (Java's `flags0`).
    pub fn flags(&self) -> i32 {
        self.engine.flags()
    }

    /// `matcher(input).find()`: the `start()` and `end()` of the first match, as byte offsets
    /// into `input`.
    pub fn find(&self, input: &str) -> Option<(usize, usize)> {
        let text = Utf16Input::new(input);
        let mut m = self.engine.matcher(text.units.clone());
        if !m.find() {
            return None;
        }
        let (s, e) = m.group_span(0);
        Some((text.byte(self.pattern(), s), text.byte(self.pattern(), e)))
    }

    /// `matcher(input).find()`.
    pub fn is_match(&self, input: &str) -> bool {
        self.engine.matcher_str(input).find()
    }

    /// `matcher().groupCount()`.
    // Java: java/util/regex/Matcher.java:738 Matcher.groupCount
    pub fn group_count(&self) -> usize {
        self.engine.capturing_group_count - 1
    }

    /// `namedGroups().get(name)`.
    pub fn group_number(&self, name: &str) -> Option<usize> {
        self.engine.named_groups().get(name).copied()
    }

    /// `matcher(input).find()` and, if it found a match, `start(g)` and `end(g)` of each group
    /// `g` from 0 to `groupCount()` as byte offsets (`None` for a group that did not match).
    pub fn find_groups(&self, input: &str) -> Option<Vec<Option<(usize, usize)>>> {
        let text = Utf16Input::new(input);
        let mut m = self.engine.matcher(text.units.clone());
        m.find().then(|| text.spans(self.pattern(), &m))
    }

    /// `matcher(input).matches()` and, if it matched, the spans of each group as in
    /// [`Pattern::find_groups`].
    pub fn matches_groups(&self, input: &str) -> Option<Vec<Option<(usize, usize)>>> {
        let text = Utf16Input::new(input);
        let mut m = self.engine.matcher(text.units.clone());
        m.matches().then(|| text.spans(self.pattern(), &m))
    }

    /// `matcher(input).replaceFirst(replacement)`.
    // Java: java/util/regex/Matcher.java:1437 Matcher.replaceFirst
    pub fn replace_first(
        &self,
        input: &str,
        replacement: &str,
    ) -> Result<String, ReplacementException> {
        let replacement: Vec<u16> = replacement.encode_utf16().collect();
        let units = self.engine.matcher_str(input).replace_first(&replacement)?;
        Ok(utf16_result(self.pattern(), &units))
    }

    /// `matcher(input).replaceAll(replacement)`.
    // Java: java/util/regex/Matcher.java:1221 Matcher.replaceAll
    pub fn replace_all(
        &self,
        input: &str,
        replacement: &str,
    ) -> Result<String, ReplacementException> {
        let replacement: Vec<u16> = replacement.encode_utf16().collect();
        let units = self.engine.matcher_str(input).replace_all(&replacement)?;
        Ok(utf16_result(self.pattern(), &units))
    }

    /// `split(input, limit)`.
    // Java: java/util/regex/Pattern.java:1305 Pattern.split
    pub fn split(&self, input: &str, limit: i32) -> Vec<String> {
        let units: Vec<u16> = input.encode_utf16().collect();
        self.engine
            .split(&units, limit)
            .iter()
            .map(|part| utf16_result(self.pattern(), part))
            .collect()
    }

    /// `matcher(input).matches()`.
    pub fn matches(&self, input: &str) -> bool {
        self.engine.matcher_str(input).matches()
    }
}

impl fmt::Debug for Pattern {
    /// `Pattern.toString()` (the pattern).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.pattern())
    }
}

impl fmt::Display for Pattern {
    /// `Pattern.toString()` (the pattern).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.pattern())
    }
}

#[cfg(test)]
mod tests {
    // The oracle JDK 25.0.2 on "a\u{1F600}b" (the surrogate record named on
    // `split_surrogate_pair`'s doc, rows of AlignedProbe.java and SplitProbe.java): after
    // `matches()`, `replaceFirst` and `find()`'s groups stay on code point boundaries, as at
    // `UrlRewriter.java:270`/`:274`.
    #[test]
    fn replace_first_after_matches_stays_on_code_point_boundaries() {
        let input = "a\u{1F600}b";
        for (pattern, expected) in [
            (r"(\B|.)*", "<b>"),
            (r"(.*?)(?<!a).*", "<>"),
            (r"(a?)(\B?)(.*)", "<a>"),
        ] {
            let p = Pattern::compile(pattern, 0).unwrap();
            assert!(p.matches(input), "{pattern}");
            assert_eq!(
                p.replace_first(input, "<$1>").unwrap(),
                expected,
                "{pattern}"
            );
        }
        // Lone-surrogate literals and classes do not match half of a pair.
        for pattern in [r"\uDE00", r"[\uD83D]", r"(?<=\uD83D)", r"(?=\uDE00)"] {
            assert_eq!(
                Pattern::compile(pattern, 0).unwrap().find(input),
                None,
                "{pattern}"
            );
        }
    }

    // Java: `\B` finds [2,2) in "a\u{1F600}b", between the two surrogates (the SplitProbe.java
    // rows of the record named on `split_surrogate_pair`'s doc); no call site of Bazel's gives
    // such an input, and the port refuses it.
    #[test]
    #[should_panic(expected = "no call site of Bazel 9.3.2 gives a supplementary char")]
    fn a_match_inside_a_surrogate_pair_is_unreachable() {
        Pattern::compile(r"\B", 0).unwrap().find("a\u{1F600}b");
    }

    // Character.isJavaIdentifierStart/Part as the oracle's embedded JDK 25.0.2 answers them
    // (record `~/.cache/blaze/work/sweep-2/probe-jid/jid-output.txt` sha256
    // e85355c7bf28c81eba5d032835068a1c37820e97cc852bcf9010500e8c92f4d6, one row per code point
    // in hex): '$' and '_' start and continue an identifier, '7' only continues one, U+0100
    // does both, and U+00B7, U+00A0, U+110000 and -1 (row `ffffffff`; u32::MAX here) do neither.
    #[test]
    fn java_identifier_start_and_part_are_reachable_and_follow_the_jdk() {
        for (cp, start, part) in [
            ('$' as u32, true, true),
            ('_' as u32, true, true),
            ('7' as u32, false, true),
            (0xB7, false, false),
            (0x100, true, true),
            (0xA0, false, false),
            (0x11_0000, false, false),
            (u32::MAX, false, false),
        ] {
            assert_eq!(super::is_java_identifier_start(cp), start, "{cp:#x}");
            assert_eq!(super::is_java_identifier_part(cp), part, "{cp:#x}");
        }
    }

    use super::Pattern;

    /// A copy of a compiled pattern shares the compiled program (as Java shares an immutable
    /// `Pattern` by reference): copying options that hold patterns (`--per_file_copt`'s
    /// `RegexFilter`s in every configuration) must not copy programs (the workerd OOM of
    /// checkpoint 51, where a copy rebuilt its program and cache pool).
    #[test]
    fn a_pattern_copy_shares_the_compiled_program() {
        let p = Pattern::compile("(?<=a)b+|c(?=d)", 0).unwrap();
        let q = p.clone();
        assert!(std::sync::Arc::ptr_eq(&p.engine, &q.engine));
        // Matching keeps no state in the shared part: both copies match independently.
        assert_eq!(p.find("xabb"), Some((2, 4)));
        assert_eq!(q.find("cd"), Some((0, 1)));
        assert_eq!(p.find("xabb"), Some((2, 4)));
    }
}
