//! Tests of the Java-style Starlark parser's syntax tree, printer and internal errors,
//! `blaze_starlark::syntax::java::parser`.
//!
//! Java: src/test/java/net/starlark/java/syntax/ParserTest.java, the methods not in
//! `parser_test.rs` (that file has the 69 that check only errors or that a text parses). This
//! file is being filled in steps; it holds the two stack overflow tests and a blaze-only check of
//! the parser's stack budget so far.

use blaze_starlark::error::SyntaxError;
use blaze_starlark::syntax::java::JavaOptions;
use blaze_starlark::syntax::java::parse_expression;
use blaze_starlark::syntax::java::parse_file;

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

fn assert_contains(got: &str, want: &str) {
    assert!(got.contains(want), "{got:?} does not contain {want:?}");
}

/// 5,000 `{` in a file named `foo.star`.
// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2225 ParserTest.veryDeepExpression
fn very_deep_expression() -> String {
    "{".repeat(5000)
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2206 ParserTest.testParseFileStackOverflow
#[test]
fn test_parse_file_stack_overflow() {
    let file = parse_file("foo.star", &very_deep_expression(), JavaOptions::DEFAULT);
    let ex = assert_contains_error(&file.errors, "internal error: stack overflow");
    // Java also asserts `contains("parseDictEntry")`, a frame of the JVM stack trace that Java
    // appends to the message; the port has no stack trace to append.
    assert_contains(&ex.message, "Please report the bug");
    assert_contains(&ex.message, "include the text of foo.star");
}

// Java: src/test/java/net/starlark/java/syntax/ParserTest.java:2215 ParserTest.testParseExpressionStackOverflow
#[test]
fn test_parse_expression_stack_overflow() {
    // Java: assertThrows(SyntaxError.Exception.class, ...): the errors are not empty.
    let errors = parse_expression("foo.star", &very_deep_expression(), JavaOptions::DEFAULT);
    let err = assert_contains_error(&errors, "internal error: stack overflow");
    // Java also asserts `contains("parseDictEntry")`, a frame of the JVM stack trace that Java
    // appends to the message; the port has no stack trace to append.
    assert_contains(&err.message, "while parsing Starlark expression <<{{{{");
    assert_contains(&err.message, "Please report the bug");
}

/// Blaze-only: on an evaluation thread (`blaze_starlark::eval::run_on_evaluation_thread`, the
/// stack Skyframe's threads have), every nesting that Java's parser takes in its warm state on a
/// 1 MiB stack parses without the stack overflow error, and Java's 5,000 `{` still gets it. The
/// depths are the largest of file and expression parses on the oracle's JDK with Bazel's jar
/// (`debugger-fix/sd1/depth.txt`, warm); Parser.java:278 and :1371 catch the overflow.
#[test]
fn blaze_only_java_warm_depths_parse_on_an_evaluation_thread() {
    let shapes: [(&str, String); 9] = [
        ("lbrace", "{".repeat(1175)),
        ("list", "[".repeat(1402) + &"]".repeat(1402)),
        ("paren", "(".repeat(1635) + "1" + &")".repeat(1635)),
        ("minus", "-".repeat(9808) + "1"),
        ("not", "not ".repeat(19617) + "x"),
        ("dict", "{1: ".repeat(1176) + "1" + &"}".repeat(1176)),
        ("call", "f(".repeat(1201) + &")".repeat(1201)),
        ("lambda", "lambda: ".repeat(16815) + "1"),
        ("cond", "1 if x else ".repeat(16812) + "1"),
    ];
    blaze_starlark::eval::run_on_evaluation_thread(move || {
        for (name, src) in &shapes {
            let file = parse_file("foo.star", src, JavaOptions::DEFAULT);
            let expr = parse_expression("foo.star", src, JavaOptions::DEFAULT);
            for (kind, errors) in [("file", &file.errors), ("expr", &expr)] {
                assert!(
                    !errors
                        .iter()
                        .any(|e| e.to_string().contains("internal error: stack overflow")),
                    "{name} {kind}: stack overflow error at Java's warm depth"
                );
            }
        }
        let file = parse_file("foo.star", &very_deep_expression(), JavaOptions::DEFAULT);
        assert_contains_error(&file.errors, "internal error: stack overflow");
        let expr = parse_expression("foo.star", &very_deep_expression(), JavaOptions::DEFAULT);
        assert_contains_error(&expr, "internal error: stack overflow");
    });
}
