//! Port of `src/test/java/com/google/devtools/build/lib/util/regex/RegexUtilTest.java`.

use blaze_options::converters::RegexPatternOption;

// The two @TestParameter lists of the Java test, in its order (the string literals as written
// there; Java and Rust read their escapes `\\` and `\n` the same way).
const HAYSTACKS: [&str; 20] = [
    "",
    ".",
    "a",
    "foo",
    "foofoo",
    "coverage.dat",
    "/coverage.dat",
    "/coverage.data",
    "/coverage1dat",
    "/coverage1data",
    "foo/coverage.dat",
    "foo/coverage.data",
    "foo/coverage1dat",
    "foo/coverage1data",
    "foo/test/a/coverage.dat",
    "foo/test/.*/coverage.dat",
    "]]\n",
    "()",
    "+",
    "|",
];

const NEEDLES: [&str; 22] = [
    ".*",
    ".*?foo",
    ".*+foo",
    "^foo$",
    "coverage\\.dat",
    ".*/coverage.dat",
    ".*/coverage\\.dat",
    ".*/test/.*/coverage\\.dat",
    "$|",
    "^",
    ".]",
    ".*]",
    ".*^?^\\Q",
    "foo|/coverage.dat",
    ".*^|.*a",
    "\\Q.",
    ".*.",
    ".*\\\\",
    ".*()",
    ".*|",
    ".*^",
    ".*+",
];

// Java: src/test/java/com/google/devtools/build/lib/util/regex/RegexUtilTest.java:30 RegexUtilTest.optimizedMatchingPredicate
//
// Java runs one case per (haystack, needle) pair; here every pair runs in one test, and a
// failure names the pair.
#[test]
fn optimized_matching_predicate() {
    for needle in NEEDLES {
        // `Pattern.compile(needle, Pattern.DOTALL)` and
        // `RegexUtil.asOptimizedMatchingPredicate(originalPattern)`.
        let option = RegexPatternOption::compile(needle, RegexPatternOption::DOTALL)
            .unwrap_or_else(|e| panic!("{needle:?}: {e}"));
        for haystack in HAYSTACKS {
            // The haystacks are ASCII, so the internal and the Unicode string are the same.
            assert_eq!(
                option.matches(haystack),
                option.pattern_matches(haystack),
                "haystack {haystack:?}, needle {needle:?}"
            );
        }
    }
}
