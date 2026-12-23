//! Port of `src/test/java/net/starlark/java/syntax/StarlarkFileTest.java`: parsing a file's
//! statements and the errors of a badly separated or concatenated text.
// Java: src/test/java/net/starlark/java/syntax/StarlarkFileTest.java:26 StarlarkFileTest

use blaze_starlark::error::SyntaxError;
use blaze_starlark::syntax::java::{JavaOptions, ParsedFile, parse_file};

/// The lines joined by newlines, parsed as the file `foo.star`.
// Java: src/test/java/net/starlark/java/syntax/StarlarkFileTest.java:32 StarlarkFileTest.parseFile
fn parse_file_lines(lines: &[&str]) -> ParsedFile {
    parse_file("foo.star", &lines.join("\n"), JavaOptions::DEFAULT)
}

// Java: src/test/java/net/starlark/java/syntax/LexerTest.java:709 LexerTest.assertContainsError
fn assert_contains_error<'e>(errors: &'e [SyntaxError], substr: &str) -> &'e SyntaxError {
    if let Some(error) = errors.iter().find(|e| e.to_string().contains(substr)) {
        return error;
    }
    if errors.is_empty() {
        panic!("no errors, want '{substr}'");
    }
    let texts: Vec<String> = errors.iter().map(ToString::to_string).collect();
    panic!(
        "error '{substr}' not found, but got these:\n{}",
        texts.join("\n")
    );
}

// Java: src/test/java/net/starlark/java/syntax/StarlarkFileTest.java:39 StarlarkFileTest.testParsesFineWithNewlines
#[test]
fn test_parses_fine_with_newlines() {
    let file = parse_file_lines(&["foo()", "bar()", "something = baz()", "bar()"]);
    assert_eq!(file.statements.len(), 4);
}

// Java: src/test/java/net/starlark/java/syntax/StarlarkFileTest.java:45 StarlarkFileTest.testFailsIfNewlinesAreMissing
#[test]
fn test_fails_if_newlines_are_missing() {
    let file = parse_file_lines(&["foo() bar() something = baz() bar()"]);
    let error = assert_contains_error(&file.errors, "syntax error at 'bar': expected newline");
    assert_eq!(error.location.to_string(), "foo.star:1:7");
}

// Java: src/test/java/net/starlark/java/syntax/StarlarkFileTest.java:54 StarlarkFileTest.testImplicitStringConcatenationFails
#[test]
fn test_implicit_string_concatenation_fails() {
    let file = parse_file_lines(&["a = 'foo' 'bar'"]);
    let error = assert_contains_error(
        &file.errors,
        "Implicit string concatenation is forbidden, use the + operator",
    );
    // The start of 'bar'.
    assert_eq!(error.location.to_string(), "foo.star:1:11");
}

// Java: src/test/java/net/starlark/java/syntax/StarlarkFileTest.java:64 StarlarkFileTest.testImplicitStringConcatenationAcrossLinesIsIllegal
#[test]
fn test_implicit_string_concatenation_across_lines_is_illegal() {
    let file = parse_file_lines(&["a = 'foo'\n  'bar'"]);
    let error = assert_contains_error(&file.errors, "indentation error");
    assert_eq!(error.location.to_string(), "foo.star:2:2");
}
