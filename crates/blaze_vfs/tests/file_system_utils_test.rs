//! Port of `src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java`.
//!
//! PORT: testCommonAncestor, testRelativePath and testGetFileSystem are dead at the pin
//! (docs/not-ported.md, row at 8c4239a5). The other methods were first left to the crates of
//! their methods under test (root's ruling of 2026-12-22, 23:10); root's list (r) of 2026-12-23
//! has them ported here, with the methods they test in `blaze_vfs::file_system_utils`. The
//! parameterized tests (`@TestParameter`) run every combination of their parameters in one test
//! function, each on a fresh file system.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use blaze_util::testutil::ManualClock;
use blaze_vfs::file_system_utils::{
    Charset, LongReadIOException, MoveResult, ShortReadIOException, append_iso_latin1,
    append_without_extension, copy_file, copy_trees_below, create_empty_file, create_hard_link,
    ensure_symbolic_link, get_working_directory, maybe_update_content, move_file, read_content,
    read_content_as_latin1, read_content_with_charset, read_lines_as_latin1,
    read_with_known_file_size, remove_extension, remove_extension_path,
    rename_tolerating_concurrent_creation, replace_extension, replace_extension_path,
    replace_extension_with_old, starts_with_any_fragment, touch_file, traverse_tree,
    write_content_as_latin1, write_content_with_charset, write_iso_latin1, write_lines_as,
};
use blaze_vfs::java_exception_class::{
    FILE_ACCESS_EXCEPTION, FILE_NOT_FOUND_EXCEPTION, NOT_A_SYMLINK_EXCEPTION,
    vfs_exception_class_name,
};
use blaze_vfs::testing::{FaultInjectingFileSystem, Hooks};
use blaze_vfs::{
    DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem, Path, PathFragment,
    Symlinks, UnixFileSystem,
};

/// The test's fixture: `new InMemoryFileSystem(clock, DigestHashFunction.SHA256)` with a
/// `ManualClock`, and `/workingDir` created.
struct FileSystemUtilsTest {
    clock: Arc<ManualClock>,
    file_system: FileSystemRef,
    working_dir: Path,
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:64 FileSystemUtilsTest.initializeFileSystem
fn initialize_file_system() -> FileSystemUtilsTest {
    let clock = Arc::new(ManualClock::new());
    let file_system: FileSystemRef = Arc::new(InMemoryFileSystem::with_clock(
        clock.clone(),
        DigestHashFunction::Sha256,
    ));
    let working_dir = file_system.get_path("/workingDir");
    working_dir.create_directory().unwrap();
    FileSystemUtilsTest {
        clock,
        file_system,
        working_dir,
    }
}

/// The paths of `createTestDirectoryTree`.
struct TestTree {
    top_dir: Path,
    file1: Path,
    file2: Path,
    a_dir: Path,
    b_dir: Path,
    file3: Path,
    inner_dir: Path,
    link1: Path,
    dir_link: Path,
    file4: Path,
    file5: Path,
}

/// Builds:
///
/// ```text
/// top-dir/
///   file-1
///   file-2
///   a-dir/
///     file-3
///     inner-dir/
///       link-1 => file-4
///       dir-link => b-dir
///   b-dir/
///     file-5
/// file-4
/// ```
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:95 FileSystemUtilsTest.createTestDirectoryTree
fn create_test_directory_tree(fs: &FileSystemRef) -> TestTree {
    let t = TestTree {
        top_dir: fs.get_path("/top-dir"),
        file1: fs.get_path("/top-dir/file-1"),
        file2: fs.get_path("/top-dir/file-2"),
        a_dir: fs.get_path("/top-dir/a-dir"),
        b_dir: fs.get_path("/top-dir/b-dir"),
        file3: fs.get_path("/top-dir/a-dir/file-3"),
        inner_dir: fs.get_path("/top-dir/a-dir/inner-dir"),
        link1: fs.get_path("/top-dir/a-dir/inner-dir/link-1"),
        dir_link: fs.get_path("/top-dir/a-dir/inner-dir/dir-link"),
        file4: fs.get_path("/file-4"),
        file5: fs.get_path("/top-dir/b-dir/file-5"),
    };

    t.top_dir.create_directory().unwrap();
    create_empty_file(&t.file1).unwrap();
    create_empty_file(&t.file2).unwrap();
    t.a_dir.create_directory().unwrap();
    t.b_dir.create_directory().unwrap();
    create_empty_file(&t.file3).unwrap();
    t.inner_dir.create_directory().unwrap();
    t.link1.create_symbolic_link(&t.file4).unwrap(); // simple symlink
    t.dir_link.create_symbolic_link(&t.b_dir).unwrap();
    create_empty_file(&t.file4).unwrap();
    create_empty_file(&t.file5).unwrap();
    t
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:121 FileSystemUtilsTest.checkTestDirectoryTreesBelow
fn check_test_directory_trees_below(to_path: &Path) {
    let copied_file1 = to_path.get_child("file-1");
    assert!(copied_file1.exists());
    assert!(copied_file1.is_file());

    let copied_file2 = to_path.get_child("file-2");
    assert!(copied_file2.exists());
    assert!(copied_file2.is_file());

    let copied_a_dir = to_path.get_child("a-dir");
    assert!(copied_a_dir.exists());
    assert!(copied_a_dir.is_directory());
    let a_dir_entries = copied_a_dir.get_directory_entries().unwrap();
    assert_eq!(a_dir_entries.len(), 2);

    let copied_file3 = copied_a_dir.get_child("file-3");
    assert!(copied_file3.exists());
    assert!(copied_file3.is_file());

    let copied_inner_dir = copied_a_dir.get_child("inner-dir");
    assert!(copied_inner_dir.exists());
    assert!(copied_inner_dir.is_directory());

    let copied_link1 = copied_inner_dir.get_child("link-1");
    assert!(copied_link1.exists());
    assert!(copied_link1.is_symbolic_link());

    let copied_dir_link = copied_inner_dir.get_child("dir-link");
    assert!(copied_dir_link.exists());
    assert!(copied_dir_link.is_symbolic_link());
}

/// `assertThrows(<class>.class, ...)` for the Java class of a file system error.
fn assert_class(e: &io::Error, class_name: &str) {
    assert_eq!(vfs_exception_class_name(e), class_name, "{e}");
}

/// Sorted path strings, for Truth's `containsExactly` (any order).
fn sorted_strings(paths: &[Path]) -> Vec<String> {
    let mut strings: Vec<String> = paths
        .iter()
        .map(|p| p.get_path_string().to_owned())
        .collect();
    strings.sort();
    strings
}

/// `BlazeTestUtils.changeModtime`: advances the modification time of `path` by a second until
/// it differs from the old one.
// Java: src/test/java/com/google/devtools/build/lib/testutil/BlazeTestUtils.java:76 BlazeTestUtils.changeModtime
fn change_modtime(path: &Path) -> io::Result<()> {
    let prev_mtime = path.get_last_modified_time()?;
    let mut new_mtime = prev_mtime;
    loop {
        new_mtime += 1000;
        path.set_last_modified_time(new_mtime)?;
        if path.get_last_modified_time()? != prev_mtime {
            return Ok(());
        }
    }
}

/// A unique, empty directory on the local disk, removed when dropped.
///
/// PORT: `TestUtils.createUniqueTmpDir` makes `<TEST_TMPDIR>/<random UUID>`; here the directory
/// for integration tests stands for `TEST_TMPDIR` (as in `fs_suite`), and the name is the process
/// id and a counter. Java leaves the directory to the test runner's cleanup; here it is removed
/// on drop, after making its directories writable again (some tests make one read-only).
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestUtils.java:79 TestUtils.createUniqueTmpDir
struct UniqueTmpDir {
    root: Path,
    local: std::path::PathBuf,
}

impl Drop for UniqueTmpDir {
    fn drop(&mut self) {
        fn make_writable(dir: &std::path::Path) {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755));
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    if entry.file_type().is_ok_and(|t| t.is_dir()) {
                        make_writable(&entry.path());
                    }
                }
            }
        }
        make_writable(&self.local);
        let _ = std::fs::remove_dir_all(&self.local);
    }
}

fn create_unique_tmp_dir(fs: FileSystemRef) -> UniqueTmpDir {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let local = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "file-system-utils-test-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&local).unwrap();
    let local = local.canonicalize().unwrap();
    let root = fs.get_path(local.to_str().unwrap());
    UniqueTmpDir { root, local }
}

/// The kind of file system for the copyFile tests, to test both the fast and the slow path.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:342 FileSystemUtilsTest.CopyFileSystem
#[derive(Clone, Copy, Debug)]
enum CopyFileSystem {
    InMemory,
    OnDisk,
}

impl CopyFileSystem {
    const VALUES: [CopyFileSystem; 2] = [CopyFileSystem::InMemory, CopyFileSystem::OnDisk];

    /// The root for one test; the guard of an on-disk directory comes with it.
    // Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:346 CopyFileSystem.root
    fn root(self) -> (Path, Option<UniqueTmpDir>) {
        match self {
            CopyFileSystem::InMemory => {
                let fs: FileSystemRef =
                    Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
                (fs.get_path("/"), None)
            }
            CopyFileSystem::OnDisk => {
                let fs: FileSystemRef = Arc::new(UnixFileSystem::new(DigestHashFunction::Sha256));
                let dir = create_unique_tmp_dir(fs);
                (dir.root.clone(), Some(dir))
            }
        }
    }
}

/// The state of the source path of a copy or move.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:360 FileSystemUtilsTest.SourceState
#[derive(Clone, Copy, Debug)]
enum SourceState {
    /// A regular file.
    File,
    /// A symbolic link to an existing file.
    Symlink,
}

impl SourceState {
    const VALUES: [SourceState; 2] = [SourceState::File, SourceState::Symlink];

    // Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:366 SourceState.create
    fn create(self, source: &Path, contents: &str, perms: u32, last_modified_time: i64) {
        match self {
            SourceState::File => {
                write_content_with_charset(source, Charset::Utf8, contents).unwrap();
                source.chmod(perms).unwrap();
                source.set_last_modified_time(last_modified_time).unwrap();
            }
            SourceState::Symlink => {
                let actual_source = source
                    .get_parent_directory()
                    .unwrap()
                    .get_child("actual-source");
                source
                    .create_symbolic_link_to_fragment(actual_source.as_fragment())
                    .unwrap();
                write_content_with_charset(&actual_source, Charset::Utf8, contents).unwrap();
                actual_source.chmod(perms).unwrap();
                actual_source
                    .set_last_modified_time(last_modified_time)
                    .unwrap();
            }
        }
    }
}

/// The state of the target path of a copy or move.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:385 FileSystemUtilsTest.TargetState
#[derive(Clone, Copy, Debug)]
enum TargetState {
    /// Nothing exists at the target.
    Missing,
    /// A regular file.
    File,
    /// A symbolic link to an existing file.
    Symlink,
    /// A dangling symbolic link.
    DanglingSymlink,
}

impl TargetState {
    const VALUES: [TargetState; 4] = [
        TargetState::Missing,
        TargetState::File,
        TargetState::Symlink,
        TargetState::DanglingSymlink,
    ];

    // Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:395 TargetState.create
    fn create(self, target: &Path, contents: &str) {
        match self {
            TargetState::Missing => {}
            TargetState::File => write_content_as_latin1(target, contents).unwrap(),
            TargetState::Symlink => {
                let actual_target = target
                    .get_parent_directory()
                    .unwrap()
                    .get_child("actual-target");
                target
                    .create_symbolic_link_to_fragment(actual_target.as_fragment())
                    .unwrap();
                write_content_with_charset(&actual_target, Charset::Utf8, contents).unwrap();
            }
            TargetState::DanglingSymlink => target
                .create_symbolic_link_to_fragment(&PathFragment::create("actual-target"))
                .unwrap(),
        }
    }
}

/// `MultipleDeviceFS`: an in-memory file system whose rename fails with "EXDEV" unless the
/// source starts with the first segment of the target.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:1111 FileSystemUtilsTest.MultipleDeviceFS
fn multiple_device_fs() -> FileSystemRef {
    FaultInjectingFileSystem::new(
        Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256)),
        Hooks {
            rename_to: Some(Box::new(|source, target| {
                let source = PathFragment::create(source);
                let target = PathFragment::create(target);
                if !source.starts_with(&target.sub_fragment(0, 1)) {
                    return Some(Err(io::Error::other("EXDEV")));
                }
                None
            })),
            ..Default::default()
        },
    )
}

/// `FileAccessExceptionOnRenameFs`: an in-memory file system whose rename always fails with
/// `FileAccessException("Access denied (simulated Windows behavior)")`.
///
/// PORT: blaze_vfs recognises a `FileAccessException` by its kind `PermissionDenied` and the
/// native " (Permission denied)" suffix of its message; this message has no such suffix, so the
/// tests that use it check the kind and the message of the error that comes back.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:1100 FileSystemUtilsTest.FileAccessExceptionOnRenameFs
fn file_access_exception_on_rename_fs() -> FileSystemRef {
    FaultInjectingFileSystem::new(
        Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256)),
        Hooks {
            rename_to: Some(Box::new(|_, _| {
                Some(Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    FILE_ACCESS_ON_RENAME_MESSAGE,
                )))
            })),
            ..Default::default()
        },
    )
}

const FILE_ACCESS_ON_RENAME_MESSAGE: &str = "Access denied (simulated Windows behavior)";

/// The error of a rename on [`file_access_exception_on_rename_fs`].
fn assert_file_access_exception_on_rename(e: &io::Error) {
    assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
    assert_eq!(e.to_string(), FILE_ACCESS_ON_RENAME_MESSAGE);
}

// tests

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:156 FileSystemUtilsTest.testChangeModtime
#[test]
fn test_change_modtime() {
    let t = initialize_file_system();
    let file = t.file_system.get_path("/my-file");
    let e = change_modtime(&file).unwrap_err();
    assert_class(&e, FILE_NOT_FOUND_EXCEPTION);
    create_empty_file(&file).unwrap();
    let prev_mtime = file.get_last_modified_time().unwrap();
    change_modtime(&file).unwrap();
    assert_ne!(prev_mtime, file.get_last_modified_time().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:201 FileSystemUtilsTest.testRemoveExtension_strings
#[test]
fn test_remove_extension_strings() {
    assert_eq!(remove_extension("foo.c"), "foo");
    assert_eq!(remove_extension("a/foo.c"), "a/foo");
    assert_eq!(remove_extension("a.b/foo"), "a.b/foo");
    assert_eq!(remove_extension("foo"), "foo");
    assert_eq!(remove_extension("foo."), "foo");
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:210 FileSystemUtilsTest.testRemoveExtension_paths
#[test]
fn test_remove_extension_paths() {
    let t = initialize_file_system();
    let fs = &t.file_system;
    assert_path("/foo", &remove_extension_path(&fs.get_path("/foo.c")));
    assert_path("/a/foo", &remove_extension_path(&fs.get_path("/a/foo.c")));
    assert_path("/a.b/foo", &remove_extension_path(&fs.get_path("/a.b/foo")));
    assert_path("/foo", &remove_extension_path(&fs.get_path("/foo")));
    assert_path("/foo", &remove_extension_path(&fs.get_path("/foo.")));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:222 FileSystemUtilsTest.assertPath
fn assert_path(expected: &str, actual: &Path) {
    assert_eq!(actual.get_path_string(), expected);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:218 FileSystemUtilsTest.assertPath
fn assert_fragment(expected: &str, actual: Option<PathFragment>) {
    assert_eq!(actual.expect("null").get_path_string(), expected);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:227 FileSystemUtilsTest.testReplaceExtension_path
#[test]
fn test_replace_extension_path() {
    let t = initialize_file_system();
    let fs = &t.file_system;
    let replace = |path: &str| replace_extension_path(&fs.get_path(path), ".baz");
    assert_path("/foo/bar.baz", &replace("/foo/bar").unwrap());
    assert_path("/foo/bar.baz", &replace("/foo/bar.cc").unwrap());
    assert_path("/foo.baz", &replace("/foo/").unwrap());
    assert_path("/foo.baz", &replace("/foo.cc/").unwrap());
    assert_path("/foo.baz", &replace("/foo").unwrap());
    assert_path("/foo.baz", &replace("/foo.cc").unwrap());
    assert_path("/.baz", &replace("/.cc").unwrap());
    assert!(replace("/").is_none());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:242 FileSystemUtilsTest.testReplaceExtension_pathFragment
#[test]
fn test_replace_extension_path_fragment() {
    let replace = |path: &str| replace_extension(&PathFragment::create(path), ".baz");
    assert_fragment("foo/bar.baz", replace("foo/bar"));
    assert_fragment("foo/bar.baz", replace("foo/bar.cc"));
    assert_fragment("/foo/bar.baz", replace("/foo/bar"));
    assert_fragment("/foo/bar.baz", replace("/foo/bar.cc"));
    assert_fragment("foo.baz", replace("foo/"));
    assert_fragment("foo.baz", replace("foo.cc/"));
    assert_fragment("/foo.baz", replace("/foo/"));
    assert_fragment("/foo.baz", replace("/foo.cc/"));
    assert_fragment("foo.baz", replace("foo"));
    assert_fragment("foo.baz", replace("foo.cc"));
    assert_fragment("/foo.baz", replace("/foo"));
    assert_fragment("/foo.baz", replace("/foo.cc"));
    assert_fragment(".baz", replace(".cc"));
    assert!(replace("/").is_none());
    assert!(replace("").is_none());
    assert_fragment(
        "foo/bar.baz",
        replace_extension_with_old(&PathFragment::create("foo/bar.pony"), ".baz", ".pony"),
    );
    assert_fragment(
        "foo/bar.baz",
        replace_extension_with_old(&PathFragment::create("foo/bar"), ".baz", ""),
    );
    assert!(replace_extension_with_old(&PathFragment::create(""), ".baz", ".pony").is_none());
    assert!(
        replace_extension_with_old(&PathFragment::create("foo/bar.pony"), ".baz", ".unicorn")
            .is_none()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:276 FileSystemUtilsTest.testAppendWithoutExtension
#[test]
fn test_append_without_extension() {
    let append = |path: &str, to_append: &str| {
        append_without_extension(&PathFragment::create(path), to_append)
    };
    assert_fragment("libfoo-src.jar", append("libfoo.jar", "-src"));
    assert_fragment("foo/libfoo-src.jar", append("foo/libfoo.jar", "-src"));
    assert_fragment(
        "java/com/google/foo/libfoo-src.jar",
        append("java/com/google/foo/libfoo.jar", "-src"),
    );
    assert_fragment("libfoo.bar-src.jar", append("libfoo.bar.jar", "-src"));
    assert_fragment("libfoo-src", append("libfoo", "-src"));
    assert_fragment("libfoo-src.jar", append("libfoo.jar/", "-src"));
    assert_fragment("libfoo.src.jar", append("libfoo.jar", ".src"));
    assert!(append("/", "-src").is_none());
    assert!(append("", "-src").is_none());
}

/// PORT: Java's `user.dir` is a system property the test sets to a path that does not exist;
/// here it is the process's working directory, which can only be set to an existing directory,
/// so the second half uses "/". No other test in this binary reads the working directory.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:296 FileSystemUtilsTest.testGetWorkingDirectory
#[test]
fn test_get_working_directory() {
    let t = initialize_file_system();
    let fs = &t.file_system;
    let user_dir = std::env::current_dir().unwrap();

    assert_eq!(
        fs.get_path(user_dir.to_str().unwrap()),
        get_working_directory(fs)
    );

    // Puts the working directory back when the test ends, also when an assertion panics.
    struct RestoreWorkingDirectory(std::path::PathBuf);
    impl Drop for RestoreWorkingDirectory {
        fn drop(&mut self) {
            let _ = std::env::set_current_dir(&self.0);
        }
    }
    let _restore = RestoreWorkingDirectory(user_dir);

    std::env::set_current_dir("/").unwrap();
    assert_eq!(fs.get_path("/"), get_working_directory(fs));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:310 FileSystemUtilsTest.testResolveRelativeToFilesystemWorkingDir
#[test]
fn test_resolve_relative_to_filesystem_working_dir() {
    let t = initialize_file_system();
    let relative_path = PathFragment::create("relative/path");
    assert_eq!(
        t.working_dir.get_relative(&relative_path),
        t.working_dir.get_relative(&relative_path)
    );

    let absolute_path = PathFragment::create("/absolute/path");
    assert_eq!(
        t.working_dir.get_relative(&absolute_path),
        t.file_system.get_path_fragment(&absolute_path)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:320 FileSystemUtilsTest.testTouchFileCreatesFile
#[test]
fn test_touch_file_creates_file() {
    let t = initialize_file_system();
    create_test_directory_tree(&t.file_system);
    let non_existing_file = t.file_system.get_path("/previously-non-existing");
    assert!(!non_existing_file.exists());
    touch_file(&non_existing_file).unwrap();

    assert!(non_existing_file.exists());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:330 FileSystemUtilsTest.testTouchFileAdjustsFileTime
#[test]
fn test_touch_file_adjusts_file_time() {
    let t = initialize_file_system();
    let tree = create_test_directory_tree(&t.file_system);
    let test_file = &tree.file4;
    let old_time = test_file.get_last_modified_time().unwrap();
    test_file.set_last_modified_time(42).unwrap();
    touch_file(test_file).unwrap();

    assert!(test_file.get_last_modified_time().unwrap() >= old_time);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:410 FileSystemUtilsTest.testCopyFile
#[test]
fn test_copy_file() {
    for fs in CopyFileSystem::VALUES {
        for source_state in SourceState::VALUES {
            for target_state in TargetState::VALUES {
                let case = format!("{fs:?} {source_state:?} {target_state:?}");
                let (root, _guard) = fs.root();
                let source = root.get_relative_str("source");
                let target = root.get_relative_str("target");

                source_state.create(&source, "hello world", 0o555, 12345);
                target_state.create(&target, "bad contents");

                copy_file(&source, &target).unwrap_or_else(|e| panic!("{case}: {e}"));

                assert!(target.is_file_with(Symlinks::Nofollow), "{case}");
                assert_eq!(
                    read_content_with_charset(&target, Charset::Utf8).unwrap(),
                    "hello world",
                    "{case}"
                );
                assert_eq!(target.stat().unwrap().get_permissions(), 0o555, "{case}");
                assert_eq!(target.get_last_modified_time().unwrap(), 12345, "{case}");
                assert!(source.exists(), "{case}");
            }
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:433 FileSystemUtilsTest.testCopyFileWithSourceDirectoryFails
#[test]
fn test_copy_file_with_source_directory_fails() {
    for fs in CopyFileSystem::VALUES {
        let (root, _guard) = fs.root();
        let source = root.get_relative_str("source");
        let target = root.get_relative_str("target");

        source.create_directory().unwrap();

        let e = copy_file(&source, &target).unwrap_err();
        assert!(
            e.to_string().contains("don't know how to copy"),
            "{fs:?}: {e}"
        );
    }
}

/// Windows has no read-only directories (the test's assumption); Blaze runs on Linux.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:446 FileSystemUtilsTest.testCopyFileIntoUnwritableDirectoryFails
#[test]
fn test_copy_file_into_unwritable_directory_fails() {
    for fs in CopyFileSystem::VALUES {
        let (root, _guard) = fs.root();
        let source = root.get_relative_str("source");
        let target = root.get_relative_str("subdir/target");

        create_empty_file(&source).unwrap();
        target
            .get_parent_directory()
            .unwrap()
            .create_directory()
            .unwrap();
        create_empty_file(&target).unwrap();
        target
            .get_parent_directory()
            .unwrap()
            .set_writable(false)
            .unwrap();

        let e = copy_file(&source, &target).unwrap_err();
        assert_eq!(
            vfs_exception_class_name(&e),
            FILE_ACCESS_EXCEPTION,
            "{fs:?}: {e}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:464 FileSystemUtilsTest.testCopyFileOntoNonEmptyDirectoryFails
#[test]
fn test_copy_file_onto_non_empty_directory_fails() {
    for fs in CopyFileSystem::VALUES {
        let (root, _guard) = fs.root();
        let source = root.get_relative_str("source");
        let target = root.get_relative_str("target");

        create_empty_file(&source).unwrap();
        target.create_directory().unwrap();
        create_empty_file(&target.get_child("foo")).unwrap();

        let e = copy_file(&source, &target).unwrap_err();
        assert!(
            e.to_string().contains("(Directory not empty)"),
            "{fs:?}: {e}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:479 FileSystemUtilsTest.testCopyFileWithNonExistingSourceFails
#[test]
fn test_copy_file_with_non_existing_source_fails() {
    for fs in CopyFileSystem::VALUES {
        let (root, _guard) = fs.root();
        let source = root.get_relative_str("/source");
        let target = root.get_relative_str("/target");

        let e = copy_file(&source, &target).unwrap_err();
        assert_eq!(
            vfs_exception_class_name(&e),
            FILE_NOT_FOUND_EXCEPTION,
            "{fs:?}: {e}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:489 FileSystemUtilsTest.testCopyFileWithDanglingSymlinkSourceFails
#[test]
fn test_copy_file_with_dangling_symlink_source_fails() {
    for fs in CopyFileSystem::VALUES {
        let (root, _guard) = fs.root();
        let source = root.get_relative_str("source");
        let target = root.get_relative_str("target");

        source
            .create_symbolic_link_to_fragment(&PathFragment::create("does-not-exist"))
            .unwrap();

        let e = copy_file(&source, &target).unwrap_err();
        assert_eq!(
            vfs_exception_class_name(&e),
            FILE_NOT_FOUND_EXCEPTION,
            "{fs:?}: {e}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:501 FileSystemUtilsTest.testCopyFileWithNonExistingTargetParentFails
#[test]
fn test_copy_file_with_non_existing_target_parent_fails() {
    for fs in CopyFileSystem::VALUES {
        let (root, _guard) = fs.root();
        let source = root.get_relative_str("source");
        let target = root.get_relative_str("subdir/target");

        create_empty_file(&source).unwrap();

        let e = copy_file(&source, &target).unwrap_err();
        assert_eq!(
            vfs_exception_class_name(&e),
            FILE_NOT_FOUND_EXCEPTION,
            "{fs:?}: {e}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:513 FileSystemUtilsTest.testMoveFileSameDevice
#[test]
fn test_move_file_same_device() {
    for target_state in TargetState::VALUES {
        let t = initialize_file_system();
        let source = t.file_system.get_path("/source");
        let target = t.file_system.get_path("/target");
        write_content_with_charset(&source, Charset::Utf8, "hello world").unwrap();

        target_state.create(&target, "bad contents");

        assert_eq!(
            move_file(&source, &target).unwrap(),
            MoveResult::FileMoved,
            "{target_state:?}"
        );

        assert!(target.is_file_with(Symlinks::Nofollow), "{target_state:?}");
        assert_eq!(
            read_content_with_charset(&target, Charset::Utf8).unwrap(),
            "hello world"
        );
        assert!(!source.exists(), "{target_state:?}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:529 FileSystemUtilsTest.testMoveSymbolicLinkSameDevice
#[test]
fn test_move_symbolic_link_same_device() {
    for target_state in TargetState::VALUES {
        let t = initialize_file_system();
        let source = t.file_system.get_path("/source");
        let target = t.file_system.get_path("/target");

        source
            .create_symbolic_link_to_fragment(&PathFragment::create("/some/path"))
            .unwrap();
        target_state.create(&target, "bad contents");

        move_file(&source, &target).unwrap();

        assert!(target.is_symbolic_link(), "{target_state:?}");
        assert_eq!(
            target.read_symbolic_link().unwrap(),
            PathFragment::create("/some/path")
        );
        assert!(!source.exists_with(Symlinks::Nofollow), "{target_state:?}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:546 FileSystemUtilsTest.testMoveFileAcrossDevices
#[test]
fn test_move_file_across_devices() {
    for target_state in TargetState::VALUES {
        let fs = multiple_device_fs();
        let source = fs.get_path("/fs1/source");
        source
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        let target = fs.get_path("/fs2/target");
        target
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();

        write_content_with_charset(&source, Charset::Utf8, "hello world").unwrap();
        source.chmod(0o555).unwrap();
        source.set_last_modified_time(12345).unwrap();

        target_state.create(&target, "bad contents");

        assert_eq!(
            move_file(&source, &target).unwrap(),
            MoveResult::FileCopied,
            "{target_state:?}"
        );

        assert!(target.is_file_with(Symlinks::Nofollow), "{target_state:?}");
        assert_eq!(
            read_content_with_charset(&target, Charset::Utf8).unwrap(),
            "hello world"
        );
        assert_eq!(target.stat().unwrap().get_permissions(), 0o555);
        assert_eq!(target.get_last_modified_time().unwrap(), 12345);
        assert!(!source.exists(), "{target_state:?}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:569 FileSystemUtilsTest.testMoveSymlinkAcrossDevices
#[test]
fn test_move_symlink_across_devices() {
    for target_state in TargetState::VALUES {
        let fs = multiple_device_fs();
        let source = fs.get_path("/fs1/source");
        source
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();
        let target = fs.get_path("/fs2/target");
        target
            .get_parent_directory()
            .unwrap()
            .create_directory_and_parents()
            .unwrap();

        source
            .create_symbolic_link_to_fragment(&PathFragment::create("/some/path"))
            .unwrap();

        target_state.create(&target, "bad contents");

        move_file(&source, &target).unwrap();

        assert!(target.is_symbolic_link(), "{target_state:?}");
        assert_eq!(
            target.read_symbolic_link().unwrap(),
            PathFragment::create("/some/path")
        );
        assert!(!source.exists_with(Symlinks::Nofollow), "{target_state:?}");
    }
}

/// Windows has no read-only directories (the test's assumption); Blaze runs on Linux.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:589 FileSystemUtilsTest.testMoveFileFromNonWritableDirectoryFails
#[test]
fn test_move_file_from_non_writable_directory_fails() {
    let t = initialize_file_system();
    let source = t.file_system.get_path("/source");
    let target = t.file_system.get_path("/subdir/target");

    create_empty_file(&source).unwrap();
    target
        .get_parent_directory()
        .unwrap()
        .create_directory()
        .unwrap();
    source
        .get_parent_directory()
        .unwrap()
        .set_writable(false)
        .unwrap();

    let e = move_file(&source, &target).unwrap_err();
    assert_class(&e, FILE_ACCESS_EXCEPTION);
}

/// Windows has no read-only directories (the test's assumption); Blaze runs on Linux.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:604 FileSystemUtilsTest.testMoveFileIntoNonWritableDirectoryFails
#[test]
fn test_move_file_into_non_writable_directory_fails() {
    let t = initialize_file_system();
    let source = t.file_system.get_path("/source");
    let target = t.file_system.get_path("/subdir/target");

    create_empty_file(&source).unwrap();
    target
        .get_parent_directory()
        .unwrap()
        .create_directory()
        .unwrap();
    target
        .get_parent_directory()
        .unwrap()
        .set_writable(false)
        .unwrap();

    let e = move_file(&source, &target).unwrap_err();
    assert_class(&e, FILE_ACCESS_EXCEPTION);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:619 FileSystemUtilsTest.testMoveFileOntoNonEmptyDirectoryFails
#[test]
fn test_move_file_onto_non_empty_directory_fails() {
    let t = initialize_file_system();
    let source = t.file_system.get_path("/source");
    let target = t.file_system.get_path("/target");

    create_empty_file(&source).unwrap();
    target.create_directory().unwrap();
    create_empty_file(&target.get_child("foo")).unwrap();

    let e = move_file(&source, &target).unwrap_err();
    assert!(e.to_string().contains("(Directory not empty)"), "{e}");
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:632 FileSystemUtilsTest.testMoveFileWithNonExistingSourceFails
#[test]
fn test_move_file_with_non_existing_source_fails() {
    let t = initialize_file_system();
    let source = t.file_system.get_path("/source");
    let target = t.file_system.get_path("/target");

    let e = move_file(&source, &target).unwrap_err();
    assert_class(&e, FILE_NOT_FOUND_EXCEPTION);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:640 FileSystemUtilsTest.testMoveFileWithNonExistingTargetParentFails
#[test]
fn test_move_file_with_non_existing_target_parent_fails() {
    let t = initialize_file_system();
    let source = t.file_system.get_path("/source");
    let target = t.file_system.get_path("/subdir/target");

    write_content_with_charset(&source, Charset::Utf8, "hello world").unwrap();

    let e = move_file(&source, &target).unwrap_err();
    assert_class(&e, FILE_NOT_FOUND_EXCEPTION);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:650 FileSystemUtilsTest.testReadWithKnownFileSize
#[test]
fn test_read_with_known_file_size() {
    let t = initialize_file_system();
    let tree = create_test_directory_tree(&t.file_system);
    let file1 = &tree.file1;
    let str = "this is a test of readContentWithLimit method";
    write_content_with_charset(file1, Charset::Iso8859_1, str).unwrap();

    assert_eq!(
        read_with_known_file_size(file1, str.len() as i64).unwrap(),
        str.as_bytes()
    );
    let e = read_with_known_file_size(file1, str.len() as i64 - 1).unwrap_err();
    assert!(LongReadIOException::is(&e), "{e}");
    let e = read_with_known_file_size(file1, str.len() as i64 + 1).unwrap_err();
    assert!(ShortReadIOException::is(&e), "{e}");
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:666 FileSystemUtilsTest.testAppend
#[test]
fn test_append() {
    let t = initialize_file_system();
    let tree = create_test_directory_tree(&t.file_system);
    let file1 = &tree.file1;
    write_iso_latin1(file1, &["nobody says "]).unwrap();
    write_iso_latin1(file1, &["mary had"]).unwrap();
    append_iso_latin1(file1, &["a little lamb"]).unwrap();
    assert_eq!(
        read_content_as_latin1(file1).unwrap(),
        "mary had\na little lamb\n"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:676 FileSystemUtilsTest.testCopyTreesBelow
#[test]
fn test_copy_trees_below() {
    let t = initialize_file_system();
    let tree = create_test_directory_tree(&t.file_system);
    let to_path = t.file_system.get_path("/copy-here");
    to_path.create_directory().unwrap();

    copy_trees_below(&tree.top_dir, &to_path).unwrap();
    check_test_directory_trees_below(&to_path);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:686 FileSystemUtilsTest.testCopyTreesBelowToSubtree
#[test]
fn test_copy_trees_below_to_subtree() {
    let t = initialize_file_system();
    let tree = create_test_directory_tree(&t.file_system);
    let expected = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        copy_trees_below(&tree.top_dir, &tree.a_dir)
    }))
    .expect_err("IllegalArgumentException");
    let message = expected
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| expected.downcast_ref::<&str>().copied())
        .unwrap();
    assert_eq!(
        message.strip_prefix("IllegalArgumentException: "),
        Some("/top-dir/a-dir is a subdirectory of /top-dir")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:695 FileSystemUtilsTest.testCopyFileAsDirectoryTree
#[test]
fn test_copy_file_as_directory_tree() {
    let t = initialize_file_system();
    let tree = create_test_directory_tree(&t.file_system);
    let expected = copy_trees_below(&tree.file1, &tree.a_dir).unwrap_err();
    assert_eq!(expected.to_string(), "/top-dir/file-1 (Not a directory)");
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:703 FileSystemUtilsTest.testCopyTreesBelowToFile
#[test]
fn test_copy_trees_below_to_file() {
    let t = initialize_file_system();
    let tree = create_test_directory_tree(&t.file_system);
    let copy_dir = t.file_system.get_path("/my-dir");
    let copy_sub_dir = t.file_system.get_path("/my-dir/subdir");
    copy_sub_dir.create_directory_and_parents().unwrap();
    let expected = copy_trees_below(&copy_dir, &tree.file4).unwrap_err();
    assert_eq!(expected.to_string(), "/file-4 (Not a directory)");
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:714 FileSystemUtilsTest.testCopyTreesBelowFromUnexistingDir
#[test]
fn test_copy_trees_below_from_unexisting_dir() {
    let t = initialize_file_system();
    let tree = create_test_directory_tree(&t.file_system);

    let unexisting_dir = t.file_system.get_path("/unexisting-dir");
    let expected = copy_trees_below(&unexisting_dir, &tree.a_dir).unwrap_err();
    assert_class(&expected, FILE_NOT_FOUND_EXCEPTION);
    assert_eq!(
        expected.to_string(),
        "/unexisting-dir (No such file or directory)"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:725 FileSystemUtilsTest.testTraverseTree
#[test]
fn test_traverse_tree() {
    let t = initialize_file_system();
    let tree = create_test_directory_tree(&t.file_system);

    let paths = traverse_tree(&tree.top_dir, &|p| !p.get_path_string().contains("a-dir")).unwrap();
    assert_eq!(
        sorted_strings(&paths),
        sorted_strings(&[tree.file1, tree.file2, tree.b_dir, tree.file5])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:733 FileSystemUtilsTest.testTraverseTreeDeep
#[test]
fn test_traverse_tree_deep() {
    let t = initialize_file_system();
    let tree = create_test_directory_tree(&t.file_system);

    let paths = traverse_tree(&tree.top_dir, &|_| true).unwrap();
    assert_eq!(
        sorted_strings(&paths),
        sorted_strings(&[
            tree.a_dir,
            tree.file3,
            tree.inner_dir,
            tree.link1,
            tree.file1,
            tree.file2,
            tree.dir_link,
            tree.b_dir,
            tree.file5,
        ])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:749 FileSystemUtilsTest.testTraverseTreeLinkDir
#[test]
fn test_traverse_tree_link_dir() {
    let t = initialize_file_system();
    let fs = &t.file_system;
    // A new little tree for this test:
    //  top-dir/
    //    dir-link2 => linked-dir
    //  linked-dir/
    //    file
    let top_dir = fs.get_path("/top-dir");
    let dir_link2 = fs.get_path("/top-dir/dir-link2");
    let linked_dir = fs.get_path("/linked-dir");
    let linked_dir_file = fs.get_path("/top-dir/dir-link2/file");

    top_dir.create_directory().unwrap();
    linked_dir.create_directory().unwrap();
    dir_link2.create_symbolic_link(&linked_dir).unwrap(); // simple symlink
    create_empty_file(&linked_dir_file).unwrap(); // created through the link

    // traverseTree doesn't follow links:
    let paths = traverse_tree(&top_dir, &|_| true).unwrap();
    assert_eq!(sorted_strings(&paths), sorted_strings(&[dir_link2]));

    let paths = traverse_tree(&linked_dir, &|_| true).unwrap();
    assert_eq!(
        sorted_strings(&paths),
        sorted_strings(&[fs.get_path("/linked-dir/file")])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:774 FileSystemUtilsTest.testWriteIsoLatin1
#[test]
fn test_write_iso_latin1() {
    let t = initialize_file_system();
    let file = t.file_system.get_path("/does/not/exist/yet.txt");
    write_iso_latin1(&file, &["Line 1", "Line 2", "Line 3"]).unwrap();
    let expected = "Line 1\nLine 2\nLine 3\n";
    let actual = read_content_as_latin1(&file).unwrap();
    assert_eq!(actual, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:783 FileSystemUtilsTest.testWriteLinesAs
#[test]
fn test_write_lines_as() {
    let t = initialize_file_system();
    let file = t.file_system.get_path("/does/not/exist/yet.txt");
    write_lines_as(&file, Charset::Utf8, &["\u{00F6}"]).unwrap(); // an oe umlaut
    let expected: [u8; 3] = [0xC3, 0xB6, 0x0A]; // "ö\n"
    let actual = read_content(&file).unwrap();
    assert_eq!(actual, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:792 FileSystemUtilsTest.testUpdateContent
#[test]
fn test_update_content() {
    let t = initialize_file_system();
    let file = t.file_system.get_path("/test.txt");

    t.clock.advance_millis(1000);

    let mut content: Vec<u8> = vec![b'a', b'b', b'c', 23, 42];
    maybe_update_content(&file, &content).unwrap();
    let actual = read_content(&file).unwrap();
    assert_eq!(actual, content);
    let stat = file.stat().unwrap();
    assert_eq!(stat.get_last_change_time(), 1000);
    assert_eq!(stat.get_last_modified_time(), 1000);

    t.clock.advance_millis(1000);

    // Update with same contents; should not write anything.
    maybe_update_content(&file, &content).unwrap();
    assert_eq!(actual, content);
    let stat = file.stat().unwrap();
    assert_eq!(stat.get_last_change_time(), 1000);
    assert_eq!(stat.get_last_modified_time(), 1000);

    t.clock.advance_millis(1000);

    // Update with different contents; file should be rewritten.
    content[0] = b'b';
    file.chmod(0o400).unwrap(); // Protect the file to ensure we can rewrite it.
    maybe_update_content(&file, &content).unwrap();
    let actual = read_content(&file).unwrap();
    assert_eq!(actual, content);
    let stat = file.stat().unwrap();
    assert_eq!(stat.get_last_change_time(), 3000);
    assert_eq!(stat.get_last_modified_time(), 3000);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:875 FileSystemUtilsTest.testStartsWithAnySuccess
#[test]
fn test_starts_with_any_success() {
    let a = PathFragment::create("a");
    assert!(starts_with_any_fragment(
        &a,
        &[PathFragment::create("b"), PathFragment::create("a")]
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:884 FileSystemUtilsTest.testStartsWithAnyNotFound
#[test]
fn test_starts_with_any_not_found() {
    let a = PathFragment::create("a");
    assert!(!starts_with_any_fragment(
        &a,
        &[PathFragment::create("b"), PathFragment::create("c")]
    ));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:893 FileSystemUtilsTest.testReadLines
#[test]
fn test_read_lines() {
    let t = initialize_file_system();
    let file = t.file_system.get_path("/test.txt");
    write_content_with_charset(&file, Charset::Iso8859_1, "a\nb").unwrap();
    assert_eq!(read_lines_as_latin1(&file).unwrap(), ["a", "b"]);

    write_content_with_charset(&file, Charset::Iso8859_1, "a\rb").unwrap();
    assert_eq!(read_lines_as_latin1(&file).unwrap(), ["a", "b"]);

    write_content_with_charset(&file, Charset::Iso8859_1, "a\r\nb").unwrap();
    assert_eq!(read_lines_as_latin1(&file).unwrap(), ["a", "b"]);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:906 FileSystemUtilsTest.testEnsureSymbolicLinkCreatesNewLink
#[test]
fn test_ensure_symbolic_link_creates_new_link() {
    let t = initialize_file_system();
    let target = PathFragment::create("/b");
    let link = t.file_system.get_path("/a");
    ensure_symbolic_link(&link, &target).unwrap();
    assert!(link.is_symbolic_link());
    assert_eq!(link.read_symbolic_link().unwrap(), target);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:915 FileSystemUtilsTest.testEnsureSymbolicLinkReplacesExistingLink
#[test]
fn test_ensure_symbolic_link_replaces_existing_link() {
    let t = initialize_file_system();
    let target = PathFragment::create("/b");
    let link = t.file_system.get_path("/a");
    link.create_symbolic_link_to_fragment(&PathFragment::create("/c"))
        .unwrap();
    ensure_symbolic_link(&link, &target).unwrap();
    assert!(link.is_symbolic_link());
    assert_eq!(link.read_symbolic_link().unwrap(), target);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:925 FileSystemUtilsTest.testEnsureSymbolicLinkKeepsUpToDateLink
#[test]
fn test_ensure_symbolic_link_keeps_up_to_date_link() {
    let t = initialize_file_system();
    let target = PathFragment::create("/b");
    let link = t.file_system.get_path("/a");
    link.create_symbolic_link_to_fragment(&target).unwrap();
    ensure_symbolic_link(&link, &target).unwrap();
    assert!(link.is_symbolic_link());
    assert_eq!(link.read_symbolic_link().unwrap(), target);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:935 FileSystemUtilsTest.testEnsureSymbolicLinkCreatesParentDirectories
#[test]
fn test_ensure_symbolic_link_creates_parent_directories() {
    let t = initialize_file_system();
    let target = PathFragment::create("/b");
    let link = t.file_system.get_path("/a/b/c");
    ensure_symbolic_link(&link, &target).unwrap();
    assert!(link.is_symbolic_link());
    assert_eq!(link.read_symbolic_link().unwrap(), target);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:944 FileSystemUtilsTest.testEnsureSymbolicLinkFailsForExistingDirectory
#[test]
fn test_ensure_symbolic_link_fails_for_existing_directory() {
    let t = initialize_file_system();
    let target = PathFragment::create("/b");
    let link = t.file_system.get_path("/a");
    link.create_directory().unwrap();
    let e = ensure_symbolic_link(&link, &target).unwrap_err();
    assert_class(&e, NOT_A_SYMLINK_EXCEPTION);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:953 FileSystemUtilsTest.testEnsureSymbolicLinkFailsForExistingFile
#[test]
fn test_ensure_symbolic_link_fails_for_existing_file() {
    let t = initialize_file_system();
    let target = PathFragment::create("/b");
    let link = t.file_system.get_path("/a");
    create_empty_file(&link).unwrap();
    let e = ensure_symbolic_link(&link, &target).unwrap_err();
    assert_class(&e, NOT_A_SYMLINK_EXCEPTION);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:962 FileSystemUtilsTest.testCreateHardLinkForFile_success
#[test]
fn test_create_hard_link_for_file_success() {
    let t = initialize_file_system();
    // Original file exists and link file does not exist
    let original_path = t.working_dir.get_relative_str("original");
    let link_path = t.working_dir.get_relative_str("link");
    create_empty_file(&original_path).unwrap();
    create_hard_link(&link_path, &original_path).unwrap();
    assert!(original_path.exists());
    assert!(link_path.exists());
    assert_eq!(
        link_path
            .stat_with(Symlinks::Nofollow)
            .unwrap()
            .get_node_id(),
        original_path
            .stat_with(Symlinks::Nofollow)
            .unwrap()
            .get_node_id()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:976 FileSystemUtilsTest.testCreateHardLinkForEmptyDirectory_success
#[test]
fn test_create_hard_link_for_empty_directory_success() {
    let t = initialize_file_system();
    let original_dir = t.working_dir.get_relative_str("originalDir");
    let link_path = t.working_dir.get_relative_str("link");

    original_dir.create_directory_and_parents().unwrap();

    // Original directory is empty, no link to be created.
    create_hard_link(&link_path, &original_dir).unwrap();
    assert!(!link_path.exists());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:989 FileSystemUtilsTest.testCreateHardLinkForNonEmptyDirectory_success
#[test]
fn test_create_hard_link_for_non_empty_directory_success() {
    let t = initialize_file_system();
    // Test when original path is a directory
    let original_dir = t.working_dir.get_relative_str("originalDir");
    let link_path = t.working_dir.get_relative_str("link");
    let original_path1 = original_dir.get_relative_str("original1");
    let original_path2 = original_dir.get_relative_str("original2");
    let original_path3 = original_dir.get_relative_str("original3");
    let link_path1 = link_path.get_relative_str("original1");
    let link_path2 = link_path.get_relative_str("original2");
    let link_path3 = link_path.get_relative_str("original3");

    original_dir.create_directory_and_parents().unwrap();
    create_empty_file(&original_path1).unwrap();
    create_empty_file(&original_path2).unwrap();
    create_empty_file(&original_path3).unwrap();

    // Three link files created under linkPath
    create_hard_link(&link_path, &original_dir).unwrap();
    assert!(link_path.exists());
    assert!(link_path1.exists());
    assert!(link_path2.exists());
    assert!(link_path3.exists());
    let node_id = |p: &Path| p.stat_with(Symlinks::Nofollow).unwrap().get_node_id();
    assert_eq!(node_id(&link_path1), node_id(&original_path1));
    assert_eq!(node_id(&link_path2), node_id(&original_path2));
    assert_eq!(node_id(&link_path3), node_id(&original_path3));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:1021 FileSystemUtilsTest.testRenameToleratingConcurrentCreation_success
#[test]
fn test_rename_tolerating_concurrent_creation_success() {
    let t = initialize_file_system();
    let source = t.file_system.get_path("/source");
    let target = t.file_system.get_path("/target");
    target
        .get_parent_directory()
        .unwrap()
        .create_directory_and_parents()
        .unwrap();

    write_content_with_charset(&source, Charset::Utf8, "hello world").unwrap();

    rename_tolerating_concurrent_creation(&source, &target).unwrap();

    assert!(!source.exists());
    assert!(target.exists());
    assert_eq!(
        read_content_with_charset(&target, Charset::Utf8).unwrap(),
        "hello world"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:1036 FileSystemUtilsTest.testRenameToleratingConcurrentCreation_sourceDoesNotExist
#[test]
fn test_rename_tolerating_concurrent_creation_source_does_not_exist() {
    let t = initialize_file_system();
    let source = t.file_system.get_path("/source");
    let target = t.file_system.get_path("/target");
    target
        .get_parent_directory()
        .unwrap()
        .create_directory_and_parents()
        .unwrap();

    let e = rename_tolerating_concurrent_creation(&source, &target).unwrap_err();
    assert_class(&e, FILE_NOT_FOUND_EXCEPTION);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:1046 FileSystemUtilsTest.testRenameToleratingConcurrentCreation_targetParentDoesNotExist
#[test]
fn test_rename_tolerating_concurrent_creation_target_parent_does_not_exist() {
    let t = initialize_file_system();
    let source = t.file_system.get_path("/source");
    let target = t.file_system.get_path("/nonexistent/target");

    write_content_with_charset(&source, Charset::Utf8, "hello world").unwrap();

    let e = rename_tolerating_concurrent_creation(&source, &target).unwrap_err();
    assert_class(&e, FILE_NOT_FOUND_EXCEPTION);
}

/// Blaze runs on Linux only, so this is the test's non-Windows branch.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:1057 FileSystemUtilsTest.testRenameToleratingConcurrentCreation_toleratesFileAccessExceptionOnWindows
#[test]
fn test_rename_tolerating_concurrent_creation_tolerates_file_access_exception_on_windows() {
    let fs = file_access_exception_on_rename_fs();
    let source = fs.get_path("/source");
    let target = fs.get_path("/target");
    source
        .get_parent_directory()
        .unwrap()
        .create_directory_and_parents()
        .unwrap();
    target
        .get_parent_directory()
        .unwrap()
        .create_directory_and_parents()
        .unwrap();

    write_content_with_charset(&source, Charset::Utf8, "hello world").unwrap();
    write_content_with_charset(&target, Charset::Utf8, "existing content").unwrap();

    let e = rename_tolerating_concurrent_creation(&source, &target).unwrap_err();
    assert_file_access_exception_on_rename(&e);

    assert!(source.exists());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:1083 FileSystemUtilsTest.testRenameToleratingConcurrentCreation_throwsIfTargetDoesNotExistAfterException
#[test]
fn test_rename_tolerating_concurrent_creation_throws_if_target_does_not_exist_after_exception() {
    let fs = file_access_exception_on_rename_fs();
    let source = fs.get_path("/source");
    let target = fs.get_path("/target");
    source
        .get_parent_directory()
        .unwrap()
        .create_directory_and_parents()
        .unwrap();
    target
        .get_parent_directory()
        .unwrap()
        .create_directory_and_parents()
        .unwrap();

    write_content_with_charset(&source, Charset::Utf8, "hello world").unwrap();

    let e = rename_tolerating_concurrent_creation(&source, &target).unwrap_err();
    assert_file_access_exception_on_rename(&e);

    assert!(source.exists());
}
