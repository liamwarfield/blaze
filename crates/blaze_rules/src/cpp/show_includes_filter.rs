//! Port of `rules/cpp/ShowIncludesFilter.java`: filters the `/showIncludes` lines out of a
//! compiler's output and collects the headers they name.
//!
//! The feature `parse_showincludes` (`CppRuleClasses.PARSE_SHOWINCLUDES`) turns it on; rules_cc
//! defines it only in its Windows toolchain configurations, but any toolchain configuration may
//! define a feature of that name, and the filtering is plain string logic.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use blaze_util::java_regex::Pattern;
use blaze_util::string_encoding::{latin1_decode, unicode_to_internal};
use blaze_vfs::Path;

/// "Note: including file:" in 14 languages; cl.exe will print a different prefix according to
/// the locale configured for MSVC. As internal strings (`StringEncoding.unicodeToInternal`).
// Java: com/google/devtools/build/lib/rules/cpp/ShowIncludesFilter.java:63 FilterShowIncludesOutputStream.SHOW_INCLUDES_PREFIXES
fn show_includes_prefixes() -> &'static [String] {
    static PREFIXES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    PREFIXES.get_or_init(|| {
        [
            // English
            "Note: including file:",
            // Traditional Chinese
            "注意: 包含檔案:",
            // Czech
            "Poznámka: Včetně souboru:",
            // German
            "Hinweis: Einlesen der Datei:",
            // French (non-breaking spaces before the colons)
            "Remarque\u{a0}: inclusion du fichier\u{a0}:",
            // Italian (the missing : is intentional, this appears to be a bug in MSVC)
            "Nota: file incluso",
            // Japanese
            "メモ: インクルード ファイル:",
            // Korean
            "참고: 포함 파일:",
            // Polish
            "Uwaga: w tym pliku:",
            // Portuguese
            "Observação: incluindo arquivo:",
            // Russian
            "Примечание: включение файла:",
            // Turkish
            "Not: eklenen dosya:",
            // Simplified Chinese
            "注意: 包含文件:",
            // Spanish
            "Nota: inclusión del archivo:",
        ]
        .iter()
        .map(|p| unicode_to_internal(p).into_owned())
        .collect()
    })
}

/// Grab everything under the execroot base so that external repository header files are covered
/// in the sibling repository layout.
// Java: com/google/devtools/build/lib/rules/cpp/ShowIncludesFilter.java:100 FilterShowIncludesOutputStream.EXECROOT_BASE_HEADER_PATTERN
fn execroot_base_header_pattern() -> &'static Pattern {
    static PATTERN: std::sync::OnceLock<Pattern> = std::sync::OnceLock::new();
    PATTERN.get_or_init(|| {
        Pattern::compile(".*execroot\\\\(?<headerPath>.*)", 0).expect("a valid pattern")
    })
}

/// Match a line of the form "fooo: bar:   C:\some\path\file.h" (with a drive letter and no
/// digits; see the Java).
// Java: com/google/devtools/build/lib/rules/cpp/ShowIncludesFilter.java:108 FilterShowIncludesOutputStream.POTENTIAL_UNSUPPORTED_SHOW_INCLUDES_LINE
fn potential_unsupported_show_includes_line() -> &'static Pattern {
    static PATTERN: std::sync::OnceLock<Pattern> = std::sync::OnceLock::new();
    PATTERN.get_or_init(|| {
        Pattern::compile(
            "[^:0-9]+:\\s+[^:0-9]+:\\s+[A-Za-z]:\\\\[^:]*\\\\execroot\\\\[^:]*",
            0,
        )
        .expect("a valid pattern")
    })
}

/// `String.trim()`: removes the chars `<= ' '` at both ends.
fn java_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

/// What the filtering stream and the filter share: the dependencies it collected and whether it
/// saw a line that may be a `/showIncludes` line in an unsupported encoding.
#[derive(Default)]
struct FilterState {
    dependencies: Vec<String>,
    saw_potential_unsupported_show_includes_line: bool,
}

/// Filters and collects the headers discovered by the MSVC compiler, and filters out the source
/// file name printed unconditionally by the compiler.
// Java: com/google/devtools/build/lib/rules/cpp/ShowIncludesFilter.java:56 ShowIncludesFilter.FilterShowIncludesOutputStream
pub struct FilterShowIncludesOutputStream<W: Write> {
    out: W,
    buffer: Vec<u8>,
    source_file_name: String,
    state: Arc<Mutex<FilterState>>,
}

impl<W: Write> FilterShowIncludesOutputStream<W> {
    // Java: com/google/devtools/build/lib/rules/cpp/ShowIncludesFilter.java:111 FilterShowIncludesOutputStream.<init>
    fn new(out: W, source_file_name: String, state: Arc<Mutex<FilterState>>) -> Self {
        FilterShowIncludesOutputStream {
            out,
            buffer: Vec::with_capacity(4096),
            source_file_name,
            state,
        }
    }

    // Java: com/google/devtools/build/lib/rules/cpp/ShowIncludesFilter.java:117 FilterShowIncludesOutputStream.write
    fn write_byte(&mut self, b: u8) -> io::Result<()> {
        self.buffer.push(b);
        if b != b'\n' {
            return Ok(());
        }
        // buffer.toString(ISO_8859_1)
        let mut line = latin1_decode(&self.buffer).into_owned();
        let mut prefix_matched = false;
        for prefix in show_includes_prefixes() {
            if line.starts_with(prefix.as_str()) {
                line = java_trim(&line[prefix.len()..]).to_owned();
                let pattern = execroot_base_header_pattern();
                if pattern.matches(&line) {
                    // Prefix the matched header path with "..\".
                    let groups = pattern.find_groups(&line).expect("matched");
                    let index = pattern.group_number("headerPath").expect("named group");
                    let (start, end) = groups[index].expect("headerPath matched");
                    line = format!("..\\{}", &line[start..end]);
                }
                self.state
                    .lock()
                    .expect("filter state")
                    .dependencies
                    .push(line.clone());
                prefix_matched = true;
                break;
            }
        }
        // cl.exe also prints out the file name unconditionally, we need to also filter it out.
        if !prefix_matched && java_trim(&line) != self.source_file_name {
            // When the toolchain definition failed to force an English locale, /showIncludes
            // lines can use non-UTF8 encodings, which the checks above fail to detect.
            if potential_unsupported_show_includes_line().matches(java_trim(&line)) {
                self.state
                    .lock()
                    .expect("filter state")
                    .saw_potential_unsupported_show_includes_line = true;
            }
            self.out.write_all(&self.buffer)?;
        }
        self.buffer.clear();
        Ok(())
    }
}

impl<W: Write> Write for FilterShowIncludesOutputStream<W> {
    /// `FilterOutputStream.write(byte[], int, int)`: each byte through `write(int)`.
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        for &b in buf {
            self.write_byte(b)?;
        }
        Ok(buf.len())
    }

    // Java: com/google/devtools/build/lib/rules/cpp/ShowIncludesFilter.java:154 FilterShowIncludesOutputStream.flush
    fn flush(&mut self) -> io::Result<()> {
        let line = latin1_decode(&self.buffer).into_owned();
        // If this line starts or could start with a prefix.
        let starting_with_any_prefix = show_includes_prefixes()
            .iter()
            .any(|prefix| line.starts_with(prefix.as_str()) || prefix.starts_with(line.as_str()));
        if !starting_with_any_prefix
            // If this line starts or could start with the source file name.
            && !line.starts_with(self.source_file_name.as_str())
            && !self.source_file_name.starts_with(line.as_str())
        {
            self.out.write_all(&self.buffer)?;
            self.buffer.clear();
        }
        self.out.flush()
    }
}

/// Filters the `/showIncludes` output of one compilation.
// Java: com/google/devtools/build/lib/rules/cpp/ShowIncludesFilter.java:43 ShowIncludesFilter
pub struct ShowIncludesFilter {
    source_file_name: String,
    /// The state of the stream `get_filtered_output_stream` made last (Java's
    /// `filterShowIncludesOutputStream`).
    state: Option<Arc<Mutex<FilterState>>>,
}

impl ShowIncludesFilter {
    // Java: com/google/devtools/build/lib/rules/cpp/ShowIncludesFilter.java:48 ShowIncludesFilter.<init>
    pub fn new(source_file_name: &str) -> ShowIncludesFilter {
        ShowIncludesFilter {
            source_file_name: source_file_name.to_owned(),
            state: None,
        }
    }

    // Java: com/google/devtools/build/lib/rules/cpp/ShowIncludesFilter.java:185 ShowIncludesFilter.getFilteredOutputStream
    pub fn get_filtered_output_stream<W: Write>(
        &mut self,
        output_stream: W,
    ) -> FilterShowIncludesOutputStream<W> {
        let state = Arc::new(Mutex::new(FilterState::default()));
        self.state = Some(state.clone());
        FilterShowIncludesOutputStream::new(output_stream, self.source_file_name.clone(), state)
    }

    /// The dependencies found, resolved against `root`.
    // Java: com/google/devtools/build/lib/rules/cpp/ShowIncludesFilter.java:191 ShowIncludesFilter.getDependencies
    pub fn get_dependencies_in(&self, root: &Path) -> Vec<Path> {
        match &self.state {
            Some(state) => state
                .lock()
                .expect("filter state")
                .dependencies
                .iter()
                .map(|dep| root.get_relative_str(dep))
                .collect(),
            None => Vec::new(),
        }
    }

    // Java: com/google/devtools/build/lib/rules/cpp/ShowIncludesFilter.java:201 ShowIncludesFilter.sawPotentialUnsupportedShowIncludesLine
    pub fn saw_potential_unsupported_show_includes_line(&self) -> bool {
        self.state.as_ref().is_some_and(|state| {
            state
                .lock()
                .expect("filter state")
                .saw_potential_unsupported_show_includes_line
        })
    }

    // Java: com/google/devtools/build/lib/rules/cpp/ShowIncludesFilter.java:207 ShowIncludesFilter.getDependencies
    #[cfg(test)]
    fn get_dependencies(&self) -> Vec<String> {
        self.state
            .as_ref()
            .expect("NullPointerException: filterShowIncludesOutputStream")
            .lock()
            .expect("filter state")
            .dependencies
            .clone()
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/cpp/ShowIncludesFilterTest.java
#[cfg(test)]
mod tests {
    use super::*;

    /// `setUpOutputStreams`: a filter for "foo.cpp" writing to a byte buffer.
    struct Fixture {
        filter: ShowIncludesFilter,
        output: Arc<Mutex<Vec<u8>>>,
        stream: FilterShowIncludesOutputStream<SharedBuffer>,
    }

    #[derive(Clone)]
    struct SharedBuffer(Arc<Mutex<Vec<u8>>>);

    impl Write for SharedBuffer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn set_up() -> Fixture {
        let mut filter = ShowIncludesFilter::new("foo.cpp");
        let output = Arc::new(Mutex::new(Vec::new()));
        let stream = filter.get_filtered_output_stream(SharedBuffer(output.clone()));
        Fixture {
            filter,
            output,
            stream,
        }
    }

    impl Fixture {
        fn write(&mut self, s: &str) {
            // getBytes(str): UTF-8.
            self.stream.write_all(s.as_bytes()).unwrap();
        }
        /// `output.toString()`: the platform charset (UTF-8 here).
        fn output(&self) -> String {
            String::from_utf8_lossy(&self.output.lock().unwrap()).into_owned()
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/ShowIncludesFilterTest.java:48 ShowIncludesFilterTest.testNotMatch
    #[test]
    fn test_not_match() {
        let mut t = set_up();
        t.write("I am compiling\n");
        assert_eq!(t.output(), "I am compiling\n");
        assert!(!t.filter.saw_potential_unsupported_show_includes_line());
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/ShowIncludesFilterTest.java:56 ShowIncludesFilterTest.testNotMatchThenFlushing
    #[test]
    fn test_not_match_then_flushing() {
        let mut t = set_up();
        t.write("Still compiling");
        assert_eq!(t.output(), "");
        t.stream.flush().unwrap();
        assert_eq!(t.output(), "Still compiling");
        assert!(!t.filter.saw_potential_unsupported_show_includes_line());
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/ShowIncludesFilterTest.java:67 ShowIncludesFilterTest.testMatchPartOfNotePrefix
    #[test]
    fn test_match_part_of_note_prefix() {
        let mut t = set_up();
        t.write("Note: ");
        t.stream.flush().unwrap();
        assert_eq!(t.output(), "");
        t.write("other info");
        t.stream.flush().unwrap();
        assert_eq!(t.output(), "Note: other info");
        assert!(!t.filter.saw_potential_unsupported_show_includes_line());
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/ShowIncludesFilterTest.java:81 ShowIncludesFilterTest.testMatchAllOfNotePrefix
    #[test]
    fn test_match_all_of_note_prefix() {
        let mut t = set_up();
        t.write("Note: including file: bar.h");
        t.stream.flush().unwrap();
        assert_eq!(t.output(), "");
        t.write("\n");
        assert_eq!(t.output(), "");
        assert!(t.filter.get_dependencies().contains(&"bar.h".to_owned()));
        assert!(!t.filter.saw_potential_unsupported_show_includes_line());
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/ShowIncludesFilterTest.java:96 ShowIncludesFilterTest.testFindHeaderFromAbsolutePathUnderExecrootBase
    #[test]
    fn test_find_header_from_absolute_path_under_execroot_base() {
        let mut t = set_up();
        t.write("Note: including file: C:\\tmp\\xxxx\\execroot\\__main__\\foo\\bar\\bar.h");
        t.stream.flush().unwrap();
        assert_eq!(t.output(), "");
        t.write("\n");
        assert_eq!(t.output(), "");
        assert!(
            t.filter
                .get_dependencies()
                .contains(&"..\\__main__\\foo\\bar\\bar.h".to_owned())
        );
        assert!(!t.filter.saw_potential_unsupported_show_includes_line());
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/ShowIncludesFilterTest.java:111 ShowIncludesFilterTest.testFindHeaderFromAbsolutePathOutsideExecroot
    #[test]
    fn test_find_header_from_absolute_path_outside_execroot() {
        let mut t = set_up();
        t.write("Note: including file: C:\\system\\foo\\bar\\bar.h");
        t.stream.flush().unwrap();
        assert_eq!(t.output(), "");
        t.write("\n");
        assert_eq!(t.output(), "");
        assert!(
            t.filter
                .get_dependencies()
                .contains(&"C:\\system\\foo\\bar\\bar.h".to_owned())
        );
        assert!(!t.filter.saw_potential_unsupported_show_includes_line());
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/ShowIncludesFilterTest.java:125 ShowIncludesFilterTest.testMatchSourceFileName
    #[test]
    fn test_match_source_file_name() {
        let mut t = set_up();
        t.write("foo.cpp\n");
        assert_eq!(t.output(), "");
        assert!(t.filter.get_dependencies().is_empty());
        assert!(!t.filter.saw_potential_unsupported_show_includes_line());
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/ShowIncludesFilterTest.java:134 ShowIncludesFilterTest.testMatchPartOfSourceFileName
    #[test]
    fn test_match_part_of_source_file_name() {
        let mut t = set_up();
        t.write("foo");
        t.stream.flush().unwrap();
        assert_eq!(t.output(), "");
        t.write(".h");
        t.stream.flush().unwrap();
        assert_eq!(t.output(), "foo.h");
        assert!(!t.filter.saw_potential_unsupported_show_includes_line());
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/ShowIncludesFilterTest.java:146 ShowIncludesFilterTest.testSawPotentialUnsupportedShowIncludesLine
    #[test]
    fn test_saw_potential_unsupported_show_includes_line() {
        let mut t = set_up();
        // MSVC output with French non-UTF-8 locale.
        t.write("Remarque");
        t.stream.write_all(&[0xFF]).unwrap();
        t.write(": inclusion du fichier");
        t.stream.write_all(&[0xFF]).unwrap();
        t.write(":  C:\\bazel\\execroot\\foo\n");
        t.stream.flush().unwrap();
        assert!(!t.output.lock().unwrap().is_empty());
        assert!(t.filter.get_dependencies().is_empty());
        assert!(t.filter.saw_potential_unsupported_show_includes_line());
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/cpp/ShowIncludesFilterTest.java:161 ShowIncludesFilterTest.testSawPotentialUnsupportedShowIncludesLine_nearMatches
    #[test]
    fn test_saw_potential_unsupported_show_includes_line_near_matches() {
        let mut t = set_up();
        t.write("foo: bar: C:\\bazel\\foo\n");
        t.write("foo: C:\\bazel\\execroot\\foo\n");
        t.write("foo: bar: baz: C:\\bazel\\execroot\\foo\n");
        t.write("foo: bar(123): C:\\bazel\\execroot\\foo\n");
        t.write("foo: bar: C:\\bazel\\execroot\\foo: baz\n");
        t.write("foo: bar: bazel\\execroot\\foo\n");
        t.stream.flush().unwrap();
        assert!(!t.output.lock().unwrap().is_empty());
        assert!(t.filter.get_dependencies().is_empty());
        assert!(!t.filter.saw_potential_unsupported_show_includes_line());
    }
}
