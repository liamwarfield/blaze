//! Port of `src/test/java/com/google/devtools/build/lib/util/GccParamFileEscaperTest.java`.

use std::collections::BTreeSet;

use blaze_actions::actions::parameter_file::GccParamFileEscaper;

fn escape_string(s: &str) -> String {
    GccParamFileEscaper::escape_string(s)
}

// Java: src/test/java/com/google/devtools/build/lib/util/GccParamFileEscaperTest.java:32 GccParamFileEscaperTest.testEscapeString
#[test]
fn test_escape_string() {
    assert_eq!(escape_string(""), "''");
    assert_eq!(escape_string("foo"), "foo");
    assert_eq!(escape_string("'foo'"), "\\'foo\\'");
    assert_eq!(escape_string("\"foo\""), "\\\"foo\\\"");
    assert_eq!(escape_string("\\foo"), "\\\\foo");
    assert_eq!(escape_string("foo bar"), "foo\\ bar");
    assert_eq!(escape_string("foo\tbar"), "foo\\\tbar");
    assert_eq!(escape_string("foo\rbar"), "foo\\\rbar");
    assert_eq!(escape_string("foo\n'foo'\n"), "foo\\\n\\'foo\\'\\\n");
    assert_eq!(escape_string("foo\x0cbar"), "foo\\\x0cbar");
    assert_eq!(escape_string("foo\x0bbar"), "foo\\\x0bbar");
    assert_eq!(escape_string("${filename%.c}.o"), "${filename%.c}.o");
}

// Java: src/test/java/com/google/devtools/build/lib/util/GccParamFileEscaperTest.java:48 GccParamFileEscaperTest.testEscapeAll
#[test]
fn test_escape_all() {
    let escaped: BTreeSet<String> = GccParamFileEscaper::escape_all(&["foo", "'foo'", "foo\n"])
        .into_iter()
        .collect();
    let want: BTreeSet<String> = ["foo", "\\'foo\\'", "foo\\\n"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(escaped, want);
}
