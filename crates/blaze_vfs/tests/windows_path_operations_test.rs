//! Port of `src/test/java/com/google/devtools/build/lib/windows/WindowsPathOperationsTest.java`.
//!
//! Java runs the class only on Windows (`@TestSpec(supportedOs = OS.WINDOWS)`, line 32).
//! testShortNameMatcher is a pure string test of `WindowsPathOperations.isShortPath`, which is
//! ported (blaze_vfs os_path_policy), so it runs here by root's ruling (2026-12-22).
//! testGetLongPath (Java line 94) is not ported: `windows` in docs/not-ported.md (root,
//! 2026-12-22), since `WindowsPathOperations.getLongPath` calls the Windows API.

use blaze_vfs::os_path_policy::is_short_path;

// Java: src/test/java/com/google/devtools/build/lib/windows/WindowsPathOperationsTest.java:51 WindowsPathOperationsTest.testShortNameMatcher
#[test]
fn test_short_name_matcher() {
    assert!(!is_short_path("abc")); // no ~ in the name
    assert!(!is_short_path("abc~")); // no number after the ~
    assert!(!is_short_path("~abc")); // no ~ followed by number
    assert!(!is_short_path("too_long_path")); // too long for 8dot3
    assert!(!is_short_path("too_long_path~1")); // too long for 8dot3
    assert!(!is_short_path("abcd~1234")); // too long for 8dot3
    assert!(is_short_path("h~1"));
    assert!(is_short_path("h~12"));
    assert!(is_short_path("h~12."));
    assert!(is_short_path("h~12.a"));
    assert!(is_short_path("h~12.abc"));
    assert!(is_short_path("h~123456"));
    assert!(is_short_path("hellow~1"));
    assert!(is_short_path("hellow~1."));
    assert!(is_short_path("hellow~1.a"));
    assert!(is_short_path("hellow~1.abc"));
    assert!(!is_short_path("hello~1.abcd")); // too long for 8dot3
    assert!(!is_short_path("hellow~1.abcd")); // too long for 8dot3
    assert!(is_short_path("hello~12"));
    assert!(is_short_path("hello~12."));
    assert!(is_short_path("hello~12.a"));
    assert!(is_short_path("hello~12.abc"));
    assert!(!is_short_path("hello~12.abcd")); // too long for 8dot3
    assert!(!is_short_path("hellow~12")); // too long for 8dot3
    assert!(!is_short_path("hellow~12.")); // too long for 8dot3
    assert!(!is_short_path("hellow~12.a")); // too long for 8dot3
    assert!(!is_short_path("hellow~12.ab")); // too long for 8dot3
    assert!(is_short_path("~h~1"));
    assert!(is_short_path("~h~1."));
    assert!(is_short_path("~h~1.a"));
    assert!(is_short_path("~h~1.abc"));
    assert!(!is_short_path("~h~1.abcd")); // too long for 8dot3
    assert!(is_short_path("~h~12"));
    assert!(is_short_path("~h~12~1"));
    assert!(is_short_path("~h~12~1."));
    assert!(is_short_path("~h~12~1.a"));
    assert!(is_short_path("~h~12~1.abc"));
    assert!(!is_short_path("~h~12~1.abcd")); // too long for 8dot3
}
