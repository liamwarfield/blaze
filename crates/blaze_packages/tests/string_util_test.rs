//! Port of the JUnit test `StringUtilTest` (lib/util): the `joinEnglishList` helpers, which
//! live in `blaze_packages::attribute::string_util`.
//!
//! PORT: `listItemsWithLimit` lives with its one caller, as `list_items_with_limit` in
//! `blaze_sky_exec::rewinding::rewindable_graph_inconsistency_receiver`, and the Java test
//! `listItemsWithLimit` is ported beside it there, not here.

use blaze_packages::attribute::string_util::{
    join_english_list, join_english_list_full, join_english_list_single_quoted,
};

const EMPTY: &[&str] = &[];

// Java: src/test/java/com/google/devtools/build/lib/util/StringUtilTest.java:31 StringUtilTest.testJoinEnglishList
#[test]
fn test_join_english_list() {
    assert_eq!(join_english_list(EMPTY), "nothing");
    assert_eq!(join_english_list(&["one"]), "one");
    assert_eq!(join_english_list(&["one", "two"]), "one or two");
    // joinEnglishList(choices, lastSeparator) is joinEnglishList(choices, lastSeparator, "",
    // true) (StringUtil.java:44).
    assert_eq!(
        join_english_list_full(&["one", "two"], "and", "", true),
        "one and two"
    );
    assert_eq!(
        join_english_list(&["one", "two", "three"]),
        "one, two, or three"
    );
    assert_eq!(
        join_english_list_full(&["one", "two", "three"], "and", "", true),
        "one, two, and three"
    );
    assert_eq!(
        join_english_list_full(&["one", "two", "three"], "or even", "\"", true),
        "\"one\", \"two\", or even \"three\""
    );
    assert_eq!(
        join_english_list_full(&["one", "two", "three"], "then", "'", false),
        "'one', 'two' then 'three'"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/util/StringUtilTest.java:47 StringUtilTest.testJoinEnglishListSingleQuoted
#[test]
fn test_join_english_list_single_quoted() {
    assert_eq!(join_english_list_single_quoted(EMPTY), "nothing");
    assert_eq!(join_english_list_single_quoted(&["one"]), "'one'");
    assert_eq!(
        join_english_list_single_quoted(&["one", "two"]),
        "'one' or 'two'"
    );
    assert_eq!(
        join_english_list_single_quoted(&["one", "two", "three"]),
        "'one', 'two', or 'three'"
    );
}
