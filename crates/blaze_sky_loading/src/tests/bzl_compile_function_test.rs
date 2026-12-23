//! Port of BzlCompileFunctionTest.
//!
//! Java: src/test/java/com/google/devtools/build/lib/skyframe/BzlCompileFunctionTest.java.

use std::sync::Arc;

use blaze_cmdline::Label;
use blaze_events::{EventKind, StoredEventHandler};
use blaze_skyframe::SkyKey;
use blaze_starlark::semantics::Utf8EnforcementMode;
use blaze_vfs::{DigestHashFunction, Root, RootedPath};

use crate::bzl_compile::{BzlCompileKey, BzlCompileValue, FailedIOException};
use crate::file::FileKey;
use crate::test_util::{FakeRepos, TestSetup, evaluate, value_of};

/// Evaluates the FileValue of `//pkg:foo.bzl` (6 bytes), rewrites the file with `rewritten`
/// without invalidating that value, then compiles the file on the same graph: returns the
/// message of the compile's error and the file's path.
///
/// PORT: no Java counterpart; it checks that the read uses the size of the FileValue
/// (BzlCompileFunction.java:121-123, FileSystemUtils.java:868).
fn compile_error_after_unseen_rewrite(rewritten: &str) -> (String, String) {
    let setup = TestSetup::new(FakeRepos::default());
    setup.scratch.file(&setup.ws("pkg/BUILD"), "");
    let path = setup.scratch.file(&setup.ws("pkg/foo.bzl"), "x = 1\n");
    let root = Root::from_path(setup.workspace().clone());
    let label = Label::parse_canonical_unchecked("//pkg:foo.bzl");
    let file_key = FileKey::key(RootedPath::to_rooted_path(
        root.clone(),
        &label.to_path_fragment(),
    ));
    let evaluator = setup.evaluator();
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(file_key)],
        false,
        Arc::new(StoredEventHandler::new()),
    );
    assert!(!result.has_error(), "{:?}", result);
    setup.scratch.file(&setup.ws("pkg/foo.bzl"), rewritten);
    let key = BzlCompileKey::key(root, label);
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(key.clone())],
        false,
        Arc::new(StoredEventHandler::new()),
    );
    assert!(result.has_error(), "{:?}", result);
    let error = result.get_error(&SkyKey::new(key)).expect("an error entry");
    let e = error
        .exception_as::<FailedIOException>()
        .expect("a FailedIOException");
    (e.to_string(), path.get_path_string().to_owned())
}

// No Java test; the text is FileSystemUtils.java:829 ShortReadIOException, read as
// BzlCompileFunction.java:119-123 reads a file that is not special.
#[test]
fn blaze_only_file_shorter_than_its_file_value_fails_with_a_short_read() {
    let (message, path) = compile_error_after_unseen_rewrite("x\n");
    assert_eq!(
        message,
        format!("Unexpected short read from file '{path}' (expected 6, got 2 bytes)")
    );
}

// No Java test; the text is FileSystemUtils.java:847 LongReadIOException, read as
// BzlCompileFunction.java:119-123 reads a file that is not special.
#[test]
fn blaze_only_file_longer_than_its_file_value_fails_with_a_long_read() {
    let (message, path) = compile_error_after_unseen_rewrite("x = 12\n");
    assert_eq!(
        message,
        format!("File '{path}' is unexpectedly longer than 6 bytes)")
    );
}

fn compile_value(
    setup: &TestSetup,
    key: BzlCompileKey,
) -> (Arc<BzlCompileValue>, Arc<StoredEventHandler>) {
    let evaluator = setup.evaluator();
    let events = Arc::new(StoredEventHandler::new());
    let result = evaluate(
        &evaluator,
        vec![SkyKey::new(key.clone())],
        false,
        events.clone(),
    );
    assert!(!result.has_error(), "{:?}", result);
    (result.get(&key).unwrap(), events)
}

// Java: BzlCompileFunctionTest.testIOExceptionOccursDuringReading
#[test]
fn test_io_exception_occurs_during_reading() {
    // Java MockFileSystem.throwIOExceptionFor: statIfFound of that path throws "bork".
    let throw_io_exception_for: Arc<parking_lot::Mutex<Option<String>>> = Arc::default();
    let hook = throw_io_exception_for.clone();
    let scratch = crate::test_util::Scratch::with_file_system(move |unix| {
        blaze_vfs::testing::FaultInjectingFileSystem::new(
            unix,
            blaze_vfs::testing::Hooks {
                stat: Some(Box::new(move |path, _follow| {
                    (hook.lock().as_deref() == Some(path))
                        .then(|| Err(std::io::Error::other("bork")))
                })),
                ..Default::default()
            },
        )
    });
    let t = crate::tests::package_loading_test_case::PackageLoadingTestCase::with_scratch(scratch);
    t.scratch_file("tools/test_build_rules/BUILD", &[]);
    t.scratch_file(
        "foo/BUILD",
        &[
            "genrule(",
            "    name = \"foo\",",
            "    outs = [\"out.txt\"],",
            "    cmd = \"echo hello >@\",",
            ")",
        ],
    );
    *throw_io_exception_for.lock() = Some(t.workspace_path("foo/BUILD"));

    let e = t.get_package_exception("foo");
    assert!(e.get_message().contains("bork"), "{}", e.get_message());
}

#[test]
fn test_load_from_file_in_remote_repo() {
    let setup = TestSetup::new(FakeRepos::default());
    let repo_path = setup.scratch.dir("a_remote_repo");
    setup.scratch.file("a_remote_repo/REPO.bazel", "");
    setup.scratch.file("a_remote_repo/remote_pkg/BUILD", "");
    setup.scratch.file(
        "a_remote_repo/remote_pkg/foo.bzl",
        "load(':bar.bzl', 'CONST')",
    );
    setup
        .scratch
        .file("a_remote_repo/remote_pkg/bar.bzl", "CONST = 17");

    // PORT: Java parses "@a_remote_repo//..." with the main repo mapping of its test setup,
    // which maps it to the canonical name "a_remote_repo".
    let key = BzlCompileKey::key(
        Root::from_path(repo_path),
        Label::parse_canonical_unchecked("@@a_remote_repo//remote_pkg:foo.bzl"),
    );
    let (value, _) = compile_value(&setup, key);
    let loads: Vec<&str> = value
        .get_program()
        .loads
        .iter()
        .map(|l| l.module.as_str())
        .collect();
    assert_eq!(loads, vec![":bar.bzl"]);
}

#[test]
fn test_load_of_nonexistent_file() {
    let setup = TestSetup::new(FakeRepos::default());
    let key = BzlCompileKey::key(
        Root::from_path(setup.workspace().clone()),
        Label::parse_canonical_unchecked("//pkg:foo.bzl"),
    );
    let evaluator = setup.evaluator();
    let value = value_of(&evaluator, key);
    assert!(!value.lookup_successful());
    assert!(
        value
            .get_error()
            .contains("cannot load '//pkg:foo.bzl': no such file")
    );
}

#[test]
fn test_big_integer_literals() {
    // This test ensures that numerical literals with values that can't be expressed as Java
    // longs can be compiled. Regression test for b/217548647.
    let setup = TestSetup::new(FakeRepos::default());
    let key = BzlCompileKey::key(
        Root::from_path(setup.workspace().clone()),
        Label::parse_canonical_unchecked("//pkg:bigint.bzl"),
    );
    setup.scratch.file(&setup.ws("pkg/BUILD"), "");
    setup.scratch.file(
        &setup.ws("pkg/bigint.bzl"),
        "[-9223372036854775809, 9223372036854775808]",
    );
    let (value, _) = compile_value(&setup, key);
    assert!(value.lookup_successful());
    // PORT: Java also executes the program and checks its value; execution is BZL_LOAD's
    // (blaze_starlark) concern.
}

#[test]
fn test_invalid_utf8_enforcement_off() {
    let mut setup = TestSetup::new(FakeRepos::default());
    setup.semantics.incompatible_enforce_starlark_utf8 = Utf8EnforcementMode::Off;
    setup.scratch.file(&setup.ws("pkg/BUILD"), "");
    setup
        .scratch
        .file_bytes(&setup.ws("pkg/foo.bzl"), &[b'#', b' ', 0x80]);

    let key = BzlCompileKey::key(
        Root::from_path(setup.workspace().clone()),
        Label::parse_canonical_unchecked("//pkg:foo.bzl"),
    );
    let (value, events) = compile_value(&setup, key);
    assert!(value.lookup_successful());
    assert!(events.get_events().is_empty(), "{:?}", events.get_events());
}

#[test]
fn test_invalid_utf8_enforcement_warning() {
    let mut setup = TestSetup::new(FakeRepos::default());
    setup.semantics.incompatible_enforce_starlark_utf8 = Utf8EnforcementMode::Warning;
    setup.scratch.file(&setup.ws("pkg/BUILD"), "");
    let bzl = setup
        .scratch
        .file_bytes(&setup.ws("pkg/foo.bzl"), &[b'#', b' ', 0x80]);

    let key = BzlCompileKey::key(
        Root::from_path(setup.workspace().clone()),
        Label::parse_canonical_unchecked("//pkg:foo.bzl"),
    );
    let (value, events) = compile_value(&setup, key);
    assert!(value.lookup_successful());
    let events = events.get_events();
    assert!(
        events.iter().any(|e| {
            e.get_kind() == EventKind::Warning
                && e.get_location().map(|l| l.file().to_owned()) == Some(bzl.to_string())
                && e.get_message()
                    == "not a valid UTF-8 encoded file; this can lead to inconsistent behavior \
                        and will be disallowed in a future version of Bazel"
        }),
        "{events:?}"
    );
}

// Not a Java test: the program text of a file that is not UTF-8 is its bytes, one char each
// (`ParserInput.fromLatin1`), so a string literal holding the byte FF is the one char U+00FF and
// `é` (C3 A9) is two chars.
#[test]
fn non_utf8_file_compiles_with_latin1_text() {
    let setup = TestSetup::new(FakeRepos::default());
    setup.scratch.file(&setup.ws("pkg/BUILD"), "");
    setup
        .scratch
        .file_bytes(&setup.ws("pkg/foo.bzl"), b"X = '\xff'\nE = '\xc3\xa9'\n");
    let key = BzlCompileKey::key(
        Root::from_path(setup.workspace().clone()),
        Label::parse_canonical_unchecked("//pkg:foo.bzl"),
    );
    let (value, events) = compile_value(&setup, key);
    assert!(value.lookup_successful(), "{}", value.get_error());
    assert!(
        events
            .get_events()
            .iter()
            .any(|e| e.get_kind() == EventKind::Warning),
        "the default enforcement mode warns"
    );
    let digest = DigestHashFunction::Sha256
        .hash_reader(&mut &b"X = '\xff'\nE = '\xc3\xa9'\n"[..])
        .unwrap();
    assert_eq!(value.get_digest(), digest.as_slice());
}

#[test]
fn test_invalid_utf8_enforcement_error() {
    let mut setup = TestSetup::new(FakeRepos::default());
    setup.semantics.incompatible_enforce_starlark_utf8 = Utf8EnforcementMode::Error;
    setup.scratch.file(&setup.ws("pkg/BUILD"), "");
    let bzl = setup
        .scratch
        .file_bytes(&setup.ws("pkg/foo.bzl"), &[b'#', b' ', 0x80]);

    let key = BzlCompileKey::key(
        Root::from_path(setup.workspace().clone()),
        Label::parse_canonical_unchecked("//pkg:foo.bzl"),
    );
    let (value, events) = compile_value(&setup, key);
    assert!(!value.lookup_successful());
    assert_eq!(
        value.get_error(),
        format!("compilation of '{}' failed", bzl)
    );
    let events = events.get_events();
    assert!(events.iter().any(|e| {
        e.get_kind() == EventKind::Error
            && e.get_location().map(|l| l.file().to_owned()) == Some(bzl.to_string())
            && e.get_message()
                == "not a valid UTF-8 encoded file; this can lead to inconsistent behavior and \
                    will be disallowed in a future version of Bazel. For a temporary workaround, \
                    see the --incompatible_enforce_starlark_utf8 flag."
    }));
}

// Not a Java test: the digest of a successful compile is the SHA-256 of the file's bytes, as
// Java's `hashFunction.hashBytes(bytes)` (fast digests are unavailable on Linux file systems).
#[test]
fn digest_is_sha256_of_file_bytes() {
    let setup = TestSetup::new(FakeRepos::default());
    let contents = "X = 1\n";
    setup.scratch.file(&setup.ws("pkg/BUILD"), "");
    setup.scratch.file(&setup.ws("pkg/x.bzl"), contents);
    let key = BzlCompileKey::key(
        Root::from_path(setup.workspace().clone()),
        Label::parse_canonical_unchecked("//pkg:x.bzl"),
    );
    let (value, _) = compile_value(&setup, key.clone());
    let expected = DigestHashFunction::Sha256
        .hash_reader(&mut contents.as_bytes())
        .unwrap();
    assert_eq!(value.get_digest(), expected.as_slice());
    assert_eq!(
        format!("{:?}", key),
        format!("BZL_COMPILE:[{}]//pkg:x.bzl", setup.workspace())
    );
}
