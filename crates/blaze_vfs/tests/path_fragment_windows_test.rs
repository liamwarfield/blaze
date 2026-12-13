//! Port of `src/test/java/com/google/devtools/build/lib/vfs/PathFragmentWindowsTest.java`.
//!
//! Java runs this class on a Windows host, where `PathFragment.create` uses the Windows policy.
//! On Blaze's Linux host the Windows policy is reached through `PathFragment.createForOs(path,
//! WINDOWS)` (`PathFragment::create_for_os(path, true)`), so `create` here is that. The tests that
//! also need the host's own policy to be Windows (`getRelative`, `relativeTo` and `getChild`
//! normalize their string arguments with the host policy) are `#[ignore]`d with that reason.
// Java: src/test/java/com/google/devtools/build/lib/vfs/PathFragmentWindowsTest.java

use blaze_vfs::PathFragment;
use blaze_vfs::os_path_policy::{
    NEEDS_NORMALIZE, NEEDS_SHORT_PATH_NORMALIZATION, NORMALIZED, OsPathPolicy,
    WINDOWS_CROSS_PLATFORM_INSTANCE, is_short_path,
};

fn create(path: &str) -> PathFragment {
    PathFragment::create_for_os(path, true)
}

fn segments(p: &PathFragment) -> Vec<String> {
    p.segments().map(|s| s.to_string()).collect()
}

#[test]
fn test_windows_separator() {
    assert_eq!(create("bar\\baz").to_string(), "bar/baz");
    assert_eq!(create("c:\\bar\\baz").to_string(), "C:/bar/baz");
}

#[test]
fn test_is_absolute_windows() {
    assert!(create("C:/").is_absolute());
    assert!(create("C:/foo").is_absolute());
    assert!(create("d:/foo/bar").is_absolute());
    assert!(!create("*:/").is_absolute());
}

#[test]
fn test_absolute_and_absolute_looking_paths() {
    assert!(create("/c").is_absolute());
    assert_eq!(segments(&create("/c")), ["c"]);
    assert!(create("/c/").is_absolute());
    assert_eq!(segments(&create("/c/")), ["c"]);
    assert!(create("C:/").is_absolute());
    assert!(segments(&create("C:/")).is_empty());
    let p5 = create("/c:");
    assert!(p5.is_absolute());
    assert_eq!(segments(&p5), ["c:"]);
    assert!(!create("C:").is_absolute());
    assert!(create("/c:").is_absolute());
    assert_eq!(segments(&create("/c:")), ["c:"]);
    assert_eq!(create("/c"), create("/c/"));
    assert_ne!(create("/c"), create("C:/"));
    assert_ne!(create("/c"), create("C:"));
    assert_ne!(create("/c"), create("/c:"));
    assert_ne!(create("C:/"), create("C:"));
    assert_ne!(create("C:/"), create("/c:"));
}

#[test]
fn test_is_absolute_windows_backslash() {
    // new File(s).getPath() of these strings is the string itself.
    assert!(create("C:\\blah").is_absolute());
    assert!(create("C:\\").is_absolute());
    assert!(create("\\blah").is_absolute());
    assert!(create("\\").is_absolute());
}

#[test]
fn test_root_node_returns_root_string_windows() {
    assert_eq!(create("C:/").get_path_string(), "C:/");
}

#[test]
#[ignore = "not applicable (root, 2026-12-04, windows): getRelative normalizes its string argument with the host policy (Windows in Java's run)"]
fn test_get_relative_windows() {
    assert_eq!(
        create("C:/a").get_relative_str("C:/b").get_path_string(),
        "C:/b"
    );
}

#[test]
#[ignore = "not applicable (root, 2026-12-04, windows): getRelative normalizes its string argument with the host policy (Windows in Java's run)"]
fn test_get_relative_mixed() {
    assert_eq!(create("a").get_relative_str("E:/b"), create("E:/b"));
}

#[test]
#[ignore = "not applicable (root, 2026-12-04, windows): relativeTo(String) creates its argument with the host policy (Windows in Java's run)"]
fn test_relative_to() {
    assert!(
        create("C:/")
            .relative_to_str("C:/")
            .get_path_string()
            .is_empty()
    );
}

#[test]
fn test_get_child_works() {
    assert_eq!(
        create("../some/path").get_child("hi"),
        create("../some/path/hi")
    );
    assert_eq!(
        create("../some/path").get_child(".hi"),
        create("../some/path/.hi")
    );
    assert_eq!(
        create("../some/path").get_child("..hi"),
        create("../some/path/..hi")
    );
}

#[test]
#[ignore = "not applicable (root, 2026-12-04, windows): getChild checks the base name with the host policy's separators (Windows in Java's run)"]
fn test_get_child_rejects_invalid_base_names() {
    assert!(std::panic::catch_unwind(|| create("").get_child("multi\\segment")).is_err());
}

#[test]
fn test_empty_path_to_empty_path_windows() {
    assert_eq!(create("C:/"), create("C:/"));
}

#[test]
fn test_windows_volume_uppercase() {
    assert_eq!(create("C:/"), create("c:/"));
}

#[test]
fn test_redundant_slashes_windows() {
    assert_eq!(create("C:/"), create("C:///"));
    assert_eq!(create("C:/foo/bar"), create("C:/foo///bar"));
    assert_eq!(create("C:/foo/bar"), create("C:////foo//bar"));
}

#[test]
fn test_simple_name_to_simple_name_windows() {
    assert_eq!(create("C:/foo"), create("C:/foo"));
}

#[test]
fn test_strips_trailing_slash_windows() {
    assert_eq!(create("C:/foo/bar"), create("C:/foo/bar/"));
}

#[test]
fn test_get_parent_directory_windows() {
    assert_eq!(
        create("C:/foo/bar/wiz").get_parent_directory(),
        Some(create("C:/foo/bar"))
    );
    assert_eq!(
        create("C:/foo/bar").get_parent_directory(),
        Some(create("C:/foo"))
    );
    assert_eq!(create("C:/foo").get_parent_directory(), Some(create("C:/")));
    assert_eq!(create("C:/").get_parent_directory(), None);
}

#[test]
fn test_segments_count_windows() {
    assert_eq!(create("C:/foo").segment_count(), 1);
    assert_eq!(create("C:/").segment_count(), 0);
    // Mix usage of Windows and Unix separator is valid
    assert_eq!(create("C:/foo\\bar").segment_count(), 2);
    assert_eq!(create("C:\\foo\\bar/baz").segment_count(), 3);
}

#[test]
fn test_get_segment_windows() {
    assert_eq!(create("C:/foo/bar").get_segment(0), "foo");
    assert_eq!(create("C:/foo/bar").get_segment(1), "bar");
    assert_eq!(create("C:/foo/").get_segment(0), "foo");
    assert_eq!(create("C:/foo").get_segment(0), "foo");
    // Mix usage of Windows and Unix separator is valid
    assert_eq!(create("C:/foo\\bar").get_segment(0), "foo");
    assert_eq!(create("C:/foo\\bar").get_segment(1), "bar");
    assert_eq!(create("C:\\foo\\bar/baz").get_segment(0), "foo");
    assert_eq!(create("C:\\foo\\bar/baz").get_segment(1), "bar");
    assert_eq!(create("C:\\foo\\bar/baz").get_segment(2), "baz");
}

#[test]
fn test_basename_windows() {
    assert_eq!(create("C:/foo/bar").get_base_name(), "bar");
    assert_eq!(create("C:/foo").get_base_name(), "foo");
    // Never return the drive name as a basename.
    assert_eq!(create("C:/").get_base_name(), "");
    // Mix usage of Windows and Unix separator is valid
    assert_eq!(create("C:/foo\\bar").get_base_name(), "bar");
    assert_eq!(create("C:\\foo\\bar/baz").get_base_name(), "baz");
}

#[test]
fn test_replace_name_windows() {
    assert_eq!(
        create("C:/foo/bar")
            .replace_name("baz")
            .map(|p| p.get_path_string().to_string()),
        Some("C:/foo/baz".to_string())
    );
    assert_eq!(create("C:/").replace_name("baz"), None);
}

#[test]
fn test_starts_with_windows() {
    assert!(create("C:/foo/bar").starts_with(&create("C:/foo")));
    assert!(create("C:/foo/bar").starts_with(&create("C:/")));
    assert!(create("C:/").starts_with(&create("C:/")));
    // The first path is absolute, the second is not.
    assert!(!create("C:/foo/bar").starts_with(&create("C:")));
    assert!(!create("C:/").starts_with(&create("C:")));
}

#[test]
fn test_ends_with_windows() {
    assert!(create("C:/foo/bar").ends_with(&create("bar")));
    assert!(create("C:/foo/bar").ends_with(&create("foo/bar")));
    assert!(create("C:/foo/bar").ends_with(&create("C:/foo/bar")));
    assert!(create("C:/").ends_with(&create("C:/")));
}

#[test]
fn test_get_safe_path_string_windows() {
    assert_eq!(create("C:/").get_safe_path_string(), "C:/");
    assert_eq!(create("C:/abc").get_safe_path_string(), "C:/abc");
    assert_eq!(create("C:/abc/def").get_safe_path_string(), "C:/abc/def");
}

#[test]
fn test_normalize_windows() {
    assert_eq!(create("C:/a/b"), create("C:/a/b"));
    assert_eq!(create("C:/a/./b"), create("C:/a/b"));
    assert_eq!(create("C:/a/../b"), create("C:/b"));
    assert_eq!(create("C:/../b"), create("C:/../b"));
}

#[test]
fn test_windows_drive_relative_paths() {
    // Bazel doesn't resolve paths like "C:foo"; it takes them literally like normal segments.
    assert!(!create("C:").is_absolute());
    assert_eq!(segments(&create("C:")), ["C:"]);
}

#[test]
fn test_to_relative() {
    assert_eq!(create("C:/foo/bar").to_relative(), create("foo/bar"));
    assert_eq!(create("C:/").to_relative(), create(""));
    assert!(std::panic::catch_unwind(|| create("foo").to_relative()).is_err());
}

#[test]
fn test_get_drive_str() {
    assert_eq!(create("C:/foo/bar").get_drive_str(), "C:/");
    assert_eq!(create("C:/").get_drive_str(), "C:/");
    assert!(std::panic::catch_unwind(|| create("foo").get_drive_str().to_string()).is_err());
}

// The policy's own cases (WindowsOsPathPolicy, WindowsPathOperations.isShortPath).

#[test]
fn short_path_segments() {
    for s in ["progra~1", "micros~1", "abcdef~1.txt", "a~123456", "ab~1.x"] {
        assert!(is_short_path(s), "{s}");
    }
    // Too long, no digits, groups 1 and 2 of 8 or more, more than three extension chars.
    for s in [
        "abcdefg~1",
        "progra~",
        "abcdef~12",
        "a~1.text",
        "plain",
        "abcdef~1.txtx",
    ] {
        assert!(!is_short_path(s), "{s}");
    }
}

#[test]
fn needs_to_normalize_levels() {
    let p = &WINDOWS_CROSS_PLATFORM_INSTANCE;
    assert_eq!(p.needs_to_normalize("C:/foo/bar"), NORMALIZED);
    assert_eq!(p.needs_to_normalize("C:\\foo"), NEEDS_NORMALIZE);
    assert_eq!(p.needs_to_normalize("C:/foo//bar"), NEEDS_NORMALIZE);
    assert_eq!(p.needs_to_normalize("C:/foo/"), NEEDS_NORMALIZE);
    assert_eq!(
        p.needs_to_normalize("C:/progra~1/foo"),
        NEEDS_SHORT_PATH_NORMALIZATION
    );
    // Off a Windows host a short path is kept (CrossPlatformShortPathResolver).
    assert_eq!(
        create("C:/progra~1/foo").get_path_string(),
        "C:/progra~1/foo"
    );
    assert_eq!(
        p.post_process_path_string_for_execution("C:/a/b.bat"),
        "C:\\a\\b.bat"
    );
}
