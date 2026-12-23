//! Tests of `blaze_starlark::syntax::java::FileLocations`.
//!
//! Java: src/test/java/net/starlark/java/syntax/FileLocationsTest.java (all 4 tests).

use blaze_starlark::syntax::java::FileLocations;

// Java: src/test/java/net/starlark/java/syntax/FileLocationsTest.java:25 FileLocationsTest.create
fn create(buffer: &str) -> FileLocations {
    let chars: Vec<char> = buffer.chars().collect();
    FileLocations::new("/fake/file", &chars)
}

// Java: src/test/java/net/starlark/java/syntax/FileLocationsTest.java:30 FileLocationsTest.checkOffset
fn check_offset(table: &FileLocations, offset: usize, want_line_col: &str) {
    let loc = table.location(offset);
    let got = format!("{}:{}", loc.line, loc.column);
    assert_eq!(got, want_line_col, "location({offset})");
}

// Java: src/test/java/net/starlark/java/syntax/FileLocationsTest.java:40 FileLocationsTest.testEmpty
#[test]
fn test_empty() {
    let table = create("");
    check_offset(&table, 0, "1:1");
}

// Java: src/test/java/net/starlark/java/syntax/FileLocationsTest.java:46 FileLocationsTest.testNewline
#[test]
fn test_newline() {
    let table = create("\n");
    check_offset(&table, 0, "1:1");
    check_offset(&table, 1, "2:1"); // end of input
}

// Java: src/test/java/net/starlark/java/syntax/FileLocationsTest.java:53 FileLocationsTest.testOneLiner
#[test]
fn test_one_liner() {
    let table = create("foo");
    check_offset(&table, 0, "1:1");
    check_offset(&table, 1, "1:2");
    check_offset(&table, 2, "1:3");
    check_offset(&table, 3, "1:4"); // end of input
}

// Java: src/test/java/net/starlark/java/syntax/FileLocationsTest.java:62 FileLocationsTest.testMultiLiner
#[test]
fn test_multi_liner() {
    let table = create("\ntwo\nthree\n\nfive\n");

    // the first line, "\n"
    check_offset(&table, 0, "1:1");

    // "two\n"
    check_offset(&table, 1, "2:1");
    check_offset(&table, 2, "2:2");
    check_offset(&table, 3, "2:3");
    check_offset(&table, 4, "2:4");

    // "three\n"
    check_offset(&table, 5, "3:1");
    check_offset(&table, 10, "3:6");

    // the empty line
    check_offset(&table, 11, "4:1");

    // "five\n"
    check_offset(&table, 12, "5:1");
    check_offset(&table, 16, "5:5");

    // the last line, empty: end of input
    check_offset(&table, 17, "6:1");
}
