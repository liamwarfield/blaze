//! `NativePosixFiles.logBadPath`: a path string without a Latin-1 coder (a char above U+00FF)
//! that reaches a native function is reported once per conversion with
//! `BugReport.sendNonFatalBugReport`, which throws inside a test (`TestType.isInTest`, from
//! `TEST_TMPDIR`). Blaze-only test: Bazel has none for it.
//!
//! The test binary sets `TEST_TMPDIR` before the first bug report, so the report panics with the
//! exception's text.

use std::sync::Once;

use blaze_vfs::{DigestHashFunction, FileSystem, PathFragment, UnixFileSystem};

static IN_TEST: Once = Once::new();

/// Makes `TestType.isInTest()` true for this process, before anything reads it.
fn set_in_test() {
    IN_TEST.call_once(|| {
        let tmp = env!("CARGO_TARGET_TMPDIR");
        // SAFETY: called before any other thread of this test binary reads the environment
        // (`Once`), and nothing else in this binary sets variables.
        unsafe { std::env::set_var("TEST_TMPDIR", tmp) };
    });
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    match payload.downcast::<String>() {
        Ok(s) => *s,
        Err(payload) => payload
            .downcast::<&str>()
            .map(|s| s.to_string())
            .unwrap_or_default(),
    }
}

// Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:248 NativePosixFiles.logBadPath
#[test]
fn native_call_reports_path_without_latin1_coder() {
    set_in_test();
    let fs = UnixFileSystem::new(DigestHashFunction::Sha256);
    let path = PathFragment::create("/no-such-dir/\u{100}");
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = fs.stat(&path, false);
    }))
    .unwrap_err();
    assert_eq!(
        panic_message(payload),
        "java.lang.IllegalStateException: Path string does not have a Latin-1 coder: \
         /no-such-dir/\u{100}"
    );
}

/// A Latin-1 path string (one byte per char) has a Latin-1 coder: no report.
#[test]
fn latin1_path_is_not_reported() {
    set_in_test();
    let fs = UnixFileSystem::new(DigestHashFunction::Sha256);
    let path = PathFragment::create("/no-such-dir/\u{e9}");
    assert!(fs.stat(&path, false).is_err());
}

/// `getNioPath` converts with `StringEncoding.internalToPlatform`, not through JNI: no report.
#[test]
fn nio_path_is_not_reported() {
    set_in_test();
    let fs = UnixFileSystem::new(DigestHashFunction::Sha256);
    let path = PathFragment::create("/no-such-dir/\u{100}");
    assert!(fs.get_nio_path(&path).is_some());
}
