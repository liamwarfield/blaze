//! Port of `src/test/java/com/google/devtools/build/lib/util/WindowsParamFileEscaperTest.java`.
//! The `@TestParameter({"1", "2", "3"}) int count` methods run their body for each count.

use std::collections::BTreeSet;

use blaze_actions::actions::parameter_file::WindowsParamFileEscaper;

fn escape_string(s: &str) -> String {
    WindowsParamFileEscaper::escape_string(s)
}

// Java: src/test/java/com/google/devtools/build/lib/util/WindowsParamFileEscaperTest.java:33 WindowsParamFileEscaperTest.testEscapeString
#[test]
fn test_escape_string() {
    assert_eq!(escape_string(""), "\"\"");
    assert_eq!(escape_string("foo"), "foo");
    assert_eq!(escape_string("'foo'"), "'foo'");
    assert_eq!(escape_string("\"foo\""), "\\\"foo\\\"");
    assert_eq!(escape_string("\\foo"), "\\foo");
    assert_eq!(escape_string("foo bar"), "\"foo bar\"");
    assert_eq!(escape_string("foo\tbar"), "\"foo\tbar\"");
    assert_eq!(escape_string("foo\rbar"), "\"foo\rbar\"");
    assert_eq!(escape_string("foo\n'foo'\n"), "\"foo\n'foo'\n\"");
    assert_eq!(escape_string("foo\x0cbar"), "foo\x0cbar");
    assert_eq!(escape_string("foo\x0bbar"), "foo\x0bbar");
    assert_eq!(escape_string("${filename%.c}.o"), "${filename%.c}.o");
}

// Java: src/test/java/com/google/devtools/build/lib/util/WindowsParamFileEscaperTest.java:49 WindowsParamFileEscaperTest.escapesBackslashesBeforeQuotes
#[test]
fn escapes_backslashes_before_quotes() {
    for count in [1, 2, 3] {
        let backslashes = "\\".repeat(count);
        let escaped_backslashes = "\\".repeat(2 * count + 1);
        assert_eq!(
            escape_string(&format!("foo{backslashes}\"bar")),
            format!("foo{escaped_backslashes}\"bar"),
            "count {count}"
        );
        assert_eq!(
            escape_string(&format!("foo {backslashes}\"bar")),
            format!("\"foo {escaped_backslashes}\"bar\""),
            "count {count}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/util/WindowsParamFileEscaperTest.java:59 WindowsParamFileEscaperTest.escapesTrailingBackslashesInQuotedArguments
#[test]
fn escapes_trailing_backslashes_in_quoted_arguments() {
    for count in [1, 2, 3] {
        assert_eq!(
            escape_string(&format!("C:\\Program Files\\SDK{}", "\\".repeat(count))),
            format!("\"C:\\Program Files\\SDK{}\"", "\\".repeat(2 * count)),
            "count {count}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/util/WindowsParamFileEscaperTest.java:66 WindowsParamFileEscaperTest.preservesBackslashesWithoutFollowingQuotes
#[test]
fn preserves_backslashes_without_following_quotes() {
    assert_eq!(escape_string("C:\\SDK\\"), "C:\\SDK\\");
    assert_eq!(escape_string("\\\\server\\share\\"), "\\\\server\\share\\");
    assert_eq!(
        escape_string("C:\\Program Files\\SDK"),
        "\"C:\\Program Files\\SDK\""
    );
}

// Java: src/test/java/com/google/devtools/build/lib/util/WindowsParamFileEscaperTest.java:73 WindowsParamFileEscaperTest.escapeAllPreservesArgumentBoundaries
#[test]
fn escape_all_preserves_argument_boundaries() {
    assert_eq!(
        WindowsParamFileEscaper::escape_all(&["", "C:\\Program Files\\SDK\\", "next", ""]),
        vec!["\"\"", "\"C:\\Program Files\\SDK\\\\\"", "next", "\"\""]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/util/WindowsParamFileEscaperTest.java:82 WindowsParamFileEscaperTest.testEscapeAll
#[test]
fn test_escape_all() {
    let escaped: BTreeSet<String> =
        WindowsParamFileEscaper::escape_all(&["foo", "'foo'", "foo\n", "\"foo", "foo \tbar"])
            .into_iter()
            .collect();
    let want: BTreeSet<String> = ["foo", "'foo'", "\"foo\n\"", "\\\"foo", "\"foo \tbar\""]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(escaped, want);
}
