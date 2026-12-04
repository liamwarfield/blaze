//! Analyzes thread dumps from `jcmd Thread.dump_to_file`, or [`crate::thread_dumper`].
//!
//! The analyzer groups threads with the same stack trace and sorts them by name.
// Java: com/google/devtools/build/lib/util/ThreadDumpAnalyzer.java:37 ThreadDumpAnalyzer

use std::io::{self, Read, Write};
use std::sync::LazyLock;

use crate::java_regex::Pattern;
use crate::profiler::java_hash_order::{Insertion, java_hash_map_order, string_hash_code};

// Java: com/google/devtools/build/lib/util/ThreadDumpAnalyzer.java:38 ThreadDumpAnalyzer.THREAD_PATTERN
static THREAD_PATTERN: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::compile("#(\\d+)\\s\"([^\"]+)\".*", 0).expect("THREAD_PATTERN compiles")
});
// Java: com/google/devtools/build/lib/util/ThreadDumpAnalyzer.java:39 ThreadDumpAnalyzer.THREAD_STATE_PATTERN
static THREAD_STATE_PATTERN: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::compile("\\s+-\\s(locked|lock|parking|waiting).*", 0)
        .expect("THREAD_STATE_PATTERN compiles")
});

// Java: com/google/devtools/build/lib/util/ThreadDumpAnalyzer.java:44 ThreadDumpAnalyzer.ThreadLine
#[derive(Debug, Clone)]
struct ThreadLine {
    raw: String,
    #[allow(dead_code)]
    id: String,
    name: String,
    states: Vec<String>,
}

/// The result of the thread dump analysis: the lines that are not related to threads, and the
/// stack traces of the threads that have the same stack trace (the threads in each sorted by
/// name).
// Java: com/google/devtools/build/lib/util/ThreadDumpAnalyzer.java:53 ThreadDumpAnalyzer.AnalyzedThreadDump
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyzedThreadDump {
    pub other_lines: Vec<String>,
    pub grouped_stack_traces: Vec<String>,
}

/// `BufferedReader.readLine` over UTF-8 text: lines end at `\n`, `\r` or `\r\n`; a last line
/// without a terminator counts.
struct LineReader<'a> {
    text: &'a str,
}

impl LineReader<'_> {
    fn read_line(&mut self) -> Option<String> {
        if self.text.is_empty() {
            return None;
        }
        match self.text.find(['\n', '\r']) {
            None => {
                let line = self.text.to_owned();
                self.text = "";
                Some(line)
            }
            Some(i) => {
                let line = self.text[..i].to_owned();
                let skip = if self.text[i..].starts_with("\r\n") {
                    2
                } else {
                    1
                };
                self.text = &self.text[i + skip..];
                Some(line)
            }
        }
    }
}

/// `String.isBlank()`: empty or only `Character.isWhitespace` code points.
fn is_blank(line: &str) -> bool {
    line.chars().all(|c| {
        matches!(
            c,
            '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | '\u{1C}'..='\u{1F}'
        ) || (c.is_whitespace() && !matches!(c, '\u{85}' | '\u{A0}' | '\u{2007}' | '\u{202F}'))
    })
}

/// `ThreadDumpAnalyzer`: one analysis (Java keeps the groups in the instance).
#[derive(Default)]
pub struct ThreadDumpAnalyzer {
    /// `threadsPerStackTrace`, a `HashMap`: the stack traces in first-insertion order, each
    /// with its threads; [`java_hash_map_order`] gives Java's iteration order.
    threads_per_stack_trace: Vec<(String, Vec<ThreadLine>)>,
}

impl ThreadDumpAnalyzer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Analyzes the given thread dump.
    // Java: com/google/devtools/build/lib/util/ThreadDumpAnalyzer.java:60 ThreadDumpAnalyzer.analyze
    pub fn analyze(&mut self, input: &[u8]) -> AnalyzedThreadDump {
        let mut other_lines = Vec::new();

        // InputStreamReader(in, UTF_8): malformed input becomes U+FFFD.
        let text = String::from_utf8_lossy(input);
        let mut reader = LineReader { text: &text };
        while let Some(line) = reader.read_line() {
            if THREAD_PATTERN.matches(&line) {
                let groups = THREAD_PATTERN
                    .find_groups(&line)
                    .expect("a line that matches has a match");
                let group = |g: usize| {
                    groups[g]
                        .map(|(s, e)| line[s..e].to_owned())
                        .unwrap_or_default()
                };
                let thread_line = ThreadLine {
                    id: group(1),
                    name: group(2),
                    raw: line.clone(),
                    states: Vec::new(),
                };
                if self.group_stack_trace(thread_line, &mut reader) {
                    break;
                }
            } else {
                other_lines.push(line);
            }
        }

        // Sort the threads with the same stack trace by name.
        for (_, threads) in &mut self.threads_per_stack_trace {
            threads.sort_by(|a, b| java_compare(&a.name, &b.name));
        }

        // new ArrayList<>(threadsPerStackTrace.entrySet()): the HashMap's iteration order
        // (computeIfAbsent puts a new key at the head of its bucket).
        let keys: Vec<String> = self
            .threads_per_stack_trace
            .iter()
            .map(|(k, _)| k.clone())
            .collect();
        let ordered =
            java_hash_map_order(&keys, |k| string_hash_code(k), Insertion::ComputeIfAbsent);
        let mut sorted_entries: Vec<&(String, Vec<ThreadLine>)> = ordered
            .iter()
            .map(|k| {
                self.threads_per_stack_trace
                    .iter()
                    .find(|(key, _)| key == k)
                    .expect("ordered keys come from the map")
            })
            .collect();
        // Sort the entries by the first thread's name in the group (a stable sort).
        sorted_entries.sort_by(|a, b| java_compare(&a.1[0].name, &b.1[0].name));

        let mut grouped_stack_traces = Vec::new();
        for (stack_trace, threads) in sorted_entries {
            let mut sb = String::new();
            for thread in threads {
                sb.push_str(&thread.raw);
                sb.push('\n');
                for state in &thread.states {
                    sb.push_str(state);
                    sb.push('\n');
                }
            }
            sb.push_str(stack_trace);
            grouped_stack_traces.push(sb);
        }

        AnalyzedThreadDump {
            other_lines,
            grouped_stack_traces,
        }
    }

    /// Analyzes the given thread dump and writes the analysis to `out`.
    // Java: com/google/devtools/build/lib/util/ThreadDumpAnalyzer.java:110 ThreadDumpAnalyzer.analyze
    pub fn analyze_to(&mut self, input: &mut dyn Read, out: &mut dyn Write) -> io::Result<()> {
        let mut bytes = Vec::new();
        input.read_to_end(&mut bytes)?;
        let analyzed = self.analyze(&bytes);
        // PrintWriter(out, false, UTF_8): println ends each line with the line separator.
        let mut text = String::new();
        for line in &analyzed.other_lines {
            text.push_str(line);
            text.push('\n');
        }
        for stack_trace in &analyzed.grouped_stack_traces {
            text.push_str(stack_trace);
            text.push('\n');
        }
        out.write_all(text.as_bytes())?;
        out.flush()
    }

    /// Groups the stack trace of the given thread with other threads having the same stack
    /// trace. Returns true if it reached EOF.
    // Java: com/google/devtools/build/lib/util/ThreadDumpAnalyzer.java:128 ThreadDumpAnalyzer.groupStackTrace
    fn group_stack_trace(&mut self, mut thread_line: ThreadLine, reader: &mut LineReader) -> bool {
        let mut sb = String::new();
        let mut eof = false;
        loop {
            let Some(line) = reader.read_line() else {
                eof = true;
                break;
            };

            if is_blank(&line) {
                break;
            }

            if THREAD_STATE_PATTERN.matches(&line) {
                thread_line.states.push(line);
            } else {
                sb.push_str(&line);
                sb.push('\n');
            }
        }
        match self
            .threads_per_stack_trace
            .iter_mut()
            .find(|(k, _)| *k == sb)
        {
            Some((_, threads)) => threads.push(thread_line),
            None => self.threads_per_stack_trace.push((sb, vec![thread_line])),
        }
        eof
    }
}

/// `String.compareTo`: UTF-16 code units, lexicographically.
fn java_compare(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze(input: &str) -> String {
        let mut out = Vec::new();
        ThreadDumpAnalyzer::new()
            .analyze_to(&mut input.as_bytes(), &mut out)
            .unwrap();
        String::from_utf8(out).unwrap()
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/ThreadDumpAnalyzerTest.java ThreadDumpAnalyzerTest.analyze_groupsThreadsWithSameStackTrace
    #[test]
    fn analyze_groups_threads_with_same_stack_trace() {
        let input = "#1 \"Thread 1\"\n    at Test.foo(Test.java:1)\n    at Test.bar(Test.java:2)\n\n\
                     #2 \"Thread 2\"\n    at Test.baz(Test.java:1)\n\n\
                     #3 \"Thread 3\"\n    at Test.foo(Test.java:1)\n    at Test.bar(Test.java:2)\n\n";
        assert_eq!(
            analyze(input),
            "#1 \"Thread 1\"\n#3 \"Thread 3\"\n    at Test.foo(Test.java:1)\n    at Test.bar(Test.java:2)\n\n\
             #2 \"Thread 2\"\n    at Test.baz(Test.java:1)\n\n"
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/ThreadDumpAnalyzerTest.java ThreadDumpAnalyzerTest.analyze_sortsThreadsByName
    #[test]
    fn analyze_sorts_threads_by_name() {
        let input = "#1 \"Thread 4\"\n    at Test.foo(Test.java:1)\n    at Test.bar(Test.java:2)\n\n\
                     #2 \"Thread 2\"\n    at Test.baz(Test.java:1)\n\n\
                     #3 \"Thread 3\"\n    at Test.foo(Test.java:1)\n    at Test.bar(Test.java:2)\n\n";
        assert_eq!(
            analyze(input),
            "#2 \"Thread 2\"\n    at Test.baz(Test.java:1)\n\n\
             #3 \"Thread 3\"\n#1 \"Thread 4\"\n    at Test.foo(Test.java:1)\n    at Test.bar(Test.java:2)\n\n"
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/ThreadDumpAnalyzerTest.java ThreadDumpAnalyzerTest.analyze_groupsThreadsWithEmptyStackTrace
    #[test]
    fn analyze_groups_threads_with_empty_stack_trace() {
        let input = "#1 \"Thread 1\"\n\n#2 \"Thread 2\"\n    at Test.baz(Test.java:1)\n\n#3 \"Thread 3\"\n\n";
        assert_eq!(
            analyze(input),
            "#1 \"Thread 1\"\n#3 \"Thread 3\"\n\n#2 \"Thread 2\"\n    at Test.baz(Test.java:1)\n\n"
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/ThreadDumpAnalyzerTest.java ThreadDumpAnalyzerTest.analyze_keepsNonThreadLines
    #[test]
    fn analyze_keeps_non_thread_lines() {
        let input = "#1 \"Thread 1\"\n\n#2 \"Thread 2\"\n\nfoo\n    bar\n\n#3 \"Thread 3\"\n\n";
        assert_eq!(
            analyze(input),
            "foo\n    bar\n\n#1 \"Thread 1\"\n#2 \"Thread 2\"\n#3 \"Thread 3\"\n\n"
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/ThreadDumpAnalyzerTest.java ThreadDumpAnalyzerTest.analyze_groupsThreadsWithSameStackTraceButDifferentStates
    #[test]
    fn analyze_groups_threads_with_same_stack_trace_but_different_states() {
        let input = "#1 \"Thread 1\" WAITING\n    at Test.foo(Test.java:1)\n    - waiting on <Object@1>\n    at Test.bar(Test.java:2)\n\n\
                     #2 \"Thread 2\" RUNNABLE\n    at Test.foo(Test.java:1)\n    - locked <Object@1>\n    at Test.bar(Test.java:2)\n\n\
                     #3 \"Thread 3\" RUNNABLE\n    at Test.baz(Test.java:1)\n\n";
        assert_eq!(
            analyze(input),
            "#1 \"Thread 1\" WAITING\n    - waiting on <Object@1>\n#2 \"Thread 2\" RUNNABLE\n    - locked <Object@1>\n    at Test.foo(Test.java:1)\n    at Test.bar(Test.java:2)\n\n\
             #3 \"Thread 3\" RUNNABLE\n    at Test.baz(Test.java:1)\n\n"
        );
    }

    /// Groups whose first threads share a name keep the `HashMap`'s order (a stable sort).
    #[test]
    fn analyze_ties_keep_hash_map_order() {
        let input = "#1 \"w\"\n    at A.a(A.java:1)\n\n#2 \"w\"\n    at B.b(B.java:1)\n\n";
        let keys = vec![
            "    at A.a(A.java:1)\n".to_owned(),
            "    at B.b(B.java:1)\n".to_owned(),
        ];
        let order = java_hash_map_order(&keys, |k| string_hash_code(k), Insertion::ComputeIfAbsent);
        let expected: String = order
            .iter()
            .map(|k| {
                let id = if k.contains("A.a") { 1 } else { 2 };
                format!("#{id} \"w\"\n{k}\n")
            })
            .collect();
        assert_eq!(analyze(input), expected);
    }
}
