//! Port of src/test/java/com/google/devtools/common/options/ShellQuotedParamsFilePreProcessorTest.java.
// Java: src/test/java/com/google/devtools/common/options/ShellQuotedParamsFilePreProcessorTest.java

mod params_support;

use blaze_options::params_file_pre_processor::{
    ShellQuotedParamsFilePreProcessor, error_message, unfinished_quote_message,
};
use params_support::{new_file_system, pre_process, write_lines};

/// `setup()` plus the test body's `Files.write` and `preProcess(..., "@" + paramsFile)`.
fn run(name: &str, lines: &[&str]) -> Result<Vec<String>, blaze_options::OptionsParsingException> {
    let file_system = new_file_system(name);
    let params_file = file_system.get_path("paramsFile");
    write_lines(&file_system, "paramsFile", lines);
    let params_file_pre_processor = ShellQuotedParamsFilePreProcessor::new(file_system);
    pre_process(&params_file_pre_processor, &[&format!("@{params_file}")])
}

// Java: ShellQuotedParamsFilePreProcessorTest.testUnquotedWhitespaceSeparated
#[test]
fn test_unquoted_whitespace_separated() {
    let args = run(
        "test_unquoted_whitespace_separated",
        &["arg1 arg2  arg3\targ4\\ arg5"],
    )
    .unwrap();
    assert_eq!(args, ["arg1", "arg2", "", "arg3", "arg4\\", "arg5"]);
}

// Java: ShellQuotedParamsFilePreProcessorTest.testUnquotedNewlineSeparated
#[test]
fn test_unquoted_newline_separated() {
    let args = run(
        "test_unquoted_newline_separated",
        &["arg1\narg2\rarg3\r\narg4\n\rarg5"],
    )
    .unwrap();
    assert_eq!(args, ["arg1", "arg2", "arg3", "arg4", "", "arg5"]);
}

// Java: ShellQuotedParamsFilePreProcessorTest.testQuotedWhitespaceSeparated
#[test]
fn test_quoted_whitespace_separated() {
    let args = run(
        "test_quoted_whitespace_separated",
        &["'arg1' 'arg2' '' 'arg3'\t'arg4'\\ 'arg5'"],
    )
    .unwrap();
    assert_eq!(args, ["arg1", "arg2", "", "arg3", "arg4\\", "arg5"]);
}

// Java: ShellQuotedParamsFilePreProcessorTest.testQuotedNewlineSeparated
#[test]
fn test_quoted_newline_separated() {
    let args = run(
        "test_quoted_newline_separated",
        &["'arg1'\n'arg2'\r'arg3'\r\n'arg4'\n''\r'arg5'"],
    )
    .unwrap();
    assert_eq!(args, ["arg1", "arg2", "arg3", "arg4", "", "arg5"]);
}

// Java: ShellQuotedParamsFilePreProcessorTest.testQuotedContainingWhitespace
#[test]
fn test_quoted_containing_whitespace() {
    let args = run(
        "test_quoted_containing_whitespace",
        &["'arg1 arg2  arg3\targ4'"],
    )
    .unwrap();
    assert_eq!(args, ["arg1 arg2  arg3\targ4"]);
}

// Java: ShellQuotedParamsFilePreProcessorTest.testQuotedContainingNewline
#[test]
fn test_quoted_containing_newline() {
    let args = run(
        "test_quoted_containing_newline",
        &["'arg1\narg2\rarg3\r\narg4\n\rarg5'"],
    )
    .unwrap();
    assert_eq!(args, ["arg1\narg2\rarg3\r\narg4\n\rarg5"]);
}

// Java: ShellQuotedParamsFilePreProcessorTest.testQuotedContainingQuotes
#[test]
fn test_quoted_containing_quotes() {
    let args = run(
        "test_quoted_containing_quotes",
        &["'ar'\\''g1'", "'a'\\''rg'\\''2'"],
    )
    .unwrap();
    assert_eq!(args, ["ar'g1", "a'rg'2"]);
}

// Java: ShellQuotedParamsFilePreProcessorTest.testPartialQuoting
#[test]
fn test_partial_quoting() {
    let args = run("test_partial_quoting", &["ar'g1 ar'g2 arg3"]).unwrap();
    assert_eq!(args, ["arg1 arg2", "arg3"]);
}

// Java: ShellQuotedParamsFilePreProcessorTest.testUnfinishedQuote
#[test]
fn test_unfinished_quote() {
    let expected = run("test_unfinished_quote", &["ar'g1"]).unwrap_err();
    assert_eq!(
        expected.get_message(),
        error_message(&"paramsFile", &unfinished_quote_message("'", 2))
    );
    assert_eq!(
        expected.get_message(),
        "Error reading params file: paramsFile Unfinished quote ' at 2"
    );
}

// Java: ShellQuotedParamsFilePreProcessorTest.testUnquotedEscapedQuote
#[test]
fn test_unquoted_escaped_quote() {
    let args = run("test_unquoted_escaped_quote", &["ar\\'g1'"]).unwrap();
    assert_eq!(args, ["ar\\g1"]);
}
