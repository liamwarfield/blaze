//! Port of `test/jdk/java/util/regex/RegExTest.java` (JDK 25.0.2), for the engine: the cases of
//! `TestCases.txt`, `BMPTestCases.txt` and `SupplementaryTestCases.txt` (`processFile`) first.
//! The data files are read from the JDK sources fetched for the port
//! (`~/.cache/blaze/src/jdk-25.0.2-regex`); they are not copied into the tree.
// Java (JDK): test/jdk/java/util/regex/RegExTest.java RegExTest

use super::Pattern;
use super::matcher::MatcherError;
use super::{CASE_INSENSITIVE, MULTILINE};

fn data_dir() -> std::path::PathBuf {
    let home = std::env::var_os("HOME").expect("HOME");
    std::path::Path::new(&home).join(".cache/blaze/src/jdk-25.0.2-regex/test/jdk/java/util/regex")
}

/// The file's lines as UTF-16 (`BufferedReader.readLine`; the files are ASCII).
fn read_lines(file_name: &str) -> Vec<Vec<u16>> {
    let path = data_dir().join(file_name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e} (the JDK 25.0.2 regex test data; fetched with the regex port's sources)",
            path.display()
        )
    });
    text.lines().map(|l| l.encode_utf16().collect()).collect()
}

/// `grabLine(r)`: the next line that is not empty and not a `//` comment, with `\n` replaced by
/// a newline and `\uxxxx` by that UTF-16 unit.
// Java (JDK): test/jdk/java/util/regex/RegExTest.java RegExTest.grabLine
fn grab_line(lines: &[Vec<u16>], at: &mut usize) -> Vec<u16> {
    let slash = '/' as u16;
    let mut line = loop {
        let l = &lines[*at];
        *at += 1;
        if !(l.len() >= 2 && l[0] == slash && l[1] == slash) && !l.is_empty() {
            break l.clone();
        }
    };
    let bs = '\\' as u16;
    while let Some(i) = line
        .windows(2)
        .position(|w| w[0] == bs && w[1] == 'n' as u16)
    {
        line.splice(i..i + 2, ['\n' as u16]);
    }
    while let Some(i) = line
        .windows(2)
        .position(|w| w[0] == bs && w[1] == 'u' as u16)
    {
        let hex = String::from_utf16_lossy(&line[i + 2..i + 6]);
        let unit = u16::from_str_radix(&hex, 16).expect("four hex digits");
        line.splice(i..i + 6, [unit]);
    }
    line
}

/// `compileTestPattern(patternString)`: `'pattern'flags` with the flags `i` or `m`.
// Java (JDK): test/jdk/java/util/regex/RegExTest.java RegExTest.compileTestPattern
fn compile_test_pattern(
    pattern: &[u16],
) -> Result<Pattern, crate::java_regex::PatternSyntaxException> {
    let quote = '\'' as u16;
    if pattern.first() != Some(&quote) {
        return Pattern::compile_utf16(pattern, 0);
    }
    let break1 = pattern.iter().rposition(|&c| c == quote).expect("a quote");
    let flags = String::from_utf16_lossy(&pattern[break1 + 1..]);
    let pattern = &pattern[1..break1];
    match flags.as_str() {
        "i" => Pattern::compile_utf16(pattern, CASE_INSENSITIVE),
        "m" => Pattern::compile_utf16(pattern, MULTILINE),
        _ => Pattern::compile_utf16(pattern, 0),
    }
}

/// `processFile(fileName)`: the failures, as messages, and the number of cases run.
// Java (JDK): test/jdk/java/util/regex/RegExTest.java RegExTest.processFile
fn process_file(file_name: &str) -> (Vec<String>, usize) {
    let lines = read_lines(file_name);
    let mut failures = Vec::new();
    let mut cases = 0;
    let mut at = 0;
    let s = |u: &[u16]| String::from_utf16_lossy(u);
    // while ((aLine = r.readLine()) != null): one line read and dropped before each case
    while at < lines.len() {
        at += 1;
        // grabLine at the end of the file: Java's readLine returns null and line.startsWith
        // throws; the files end after a case, so stop when no case is left.
        if !lines[at..]
            .iter()
            .any(|l| !l.is_empty() && !(l.len() >= 2 && l[0] == '/' as u16 && l[1] == '/' as u16))
        {
            break;
        }
        cases += 1;
        let pattern_string = grab_line(&lines, &mut at);
        let compiled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            compile_test_pattern(&pattern_string)
        }));
        let p = match compiled {
            Ok(Ok(p)) => p,
            Ok(Err(_)) => {
                let data_string = grab_line(&lines, &mut at);
                let expected_result = grab_line(&lines, &mut at);
                if !s(&expected_result).starts_with("error") {
                    failures.push(format!(
                        "Pattern = {}\nData = {}\n(compile error)",
                        s(&pattern_string),
                        s(&data_string)
                    ));
                }
                continue;
            }
            Err(panic) => {
                let data_string = grab_line(&lines, &mut at);
                let _expected = grab_line(&lines, &mut at);
                failures.push(format!(
                    "Pattern = {}\nData = {}\n(compile panicked: {})",
                    s(&pattern_string),
                    s(&data_string),
                    panic_text(&panic)
                ));
                continue;
            }
        };
        let data_string = grab_line(&lines, &mut at);
        let expected_result = grab_line(&lines, &mut at);
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut m = p.matcher(data_string.clone());
            let mut errors = Vec::new();
            // preMatchInvariants: IllegalStateException before a match
            if !matches!(m.start(), Err(MatcherError::IllegalState(_)))
                || !matches!(m.end(), Err(MatcherError::IllegalState(_)))
                || !matches!(m.group(0), Err(MatcherError::IllegalState(_)))
            {
                errors.push("preMatchInvariants".to_string());
            }
            let found = m.find();
            if found {
                // postTrueMatchInvariants
                if m.start() != m.start_of(0)
                    || m.group(0).is_err()
                    || !matches!(m.group(50), Err(MatcherError::IndexOutOfBounds(_)))
                {
                    errors.push("postTrueMatchInvariants".to_string());
                }
            } else if !matches!(m.group(0), Err(MatcherError::IllegalState(_)))
                || !matches!(m.start(), Err(MatcherError::IllegalState(_)))
                || !matches!(m.end(), Err(MatcherError::IllegalState(_)))
            {
                errors.push("postFalseMatchInvariants".to_string());
            }
            let mut result: Vec<u16> = Vec::new();
            let mut push = |t: &[u16]| result.extend_from_slice(t);
            if found {
                push(&"true ".encode_utf16().collect::<Vec<_>>());
                push(&m.group(0).unwrap().unwrap());
                push(&[' ' as u16]);
            } else {
                push(&"false ".encode_utf16().collect::<Vec<_>>());
            }
            push(
                &m.group_count()
                    .to_string()
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            );
            if found {
                for i in 1..=m.group_count() as i32 {
                    if let Some(g) = m.group(i).unwrap() {
                        push(&[' ' as u16]);
                        push(&g);
                    }
                }
            }
            (result, errors)
        }));
        match run {
            Ok((result, errors)) => {
                if result != expected_result || !errors.is_empty() {
                    failures.push(format!(
                        "Pattern = {}\nData = {}\nExpected = {}\nActual   = {}{}",
                        s(&pattern_string),
                        s(&data_string),
                        s(&expected_result),
                        s(&result),
                        if errors.is_empty() {
                            String::new()
                        } else {
                            format!("\nInvariants: {errors:?}")
                        }
                    ));
                }
            }
            Err(panic) => failures.push(format!(
                "Pattern = {}\nData = {}\n(match panicked: {})",
                s(&pattern_string),
                s(&data_string),
                panic_text(&panic)
            )),
        }
    }
    (failures, cases)
}

fn panic_text(p: &Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<String>()
        .cloned()
        .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_else(|| "?".to_string())
}

fn run_file(file_name: &str) {
    let (failures, cases) = process_file(file_name);
    eprintln!(
        "{file_name}: {} of {cases} cases pass",
        cases - failures.len()
    );
    assert!(
        failures.is_empty(),
        "{} of {cases} cases fail in {file_name}:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

// Java: RegExTest.processTestCases (TestCases.txt)
#[test]
fn process_test_cases() {
    run_file("TestCases.txt");
}

// Java: RegExTest.processBMPTestCases (BMPTestCases.txt)
#[test]
fn process_bmp_test_cases() {
    run_file("BMPTestCases.txt");
}

// Java: RegExTest.processSupplementaryTestCases (SupplementaryTestCases.txt)
#[test]
fn process_supplementary_test_cases() {
    run_file("SupplementaryTestCases.txt");
}
