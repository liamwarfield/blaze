//! The open step of `java.io` streams ([`blaze_vfs::stream_open`]) and Bazel's fix-up of its
//! error in `DiskBackedFileSystem`.
//!
//! The expected classes and messages are the oracle JDK's (25.0.2), from
//! `~/.cache/blaze/work/sweep-2/norm-probe/OpenProbe.java` run on the same tree: every failed
//! open is `java.io.FileNotFoundException: <path> (<strerror>)`, and a path with NUL is
//! `java.io.FileNotFoundException: Invalid file path`.

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use blaze_vfs::java_exception_class::{
    FILE_ACCESS_EXCEPTION, FILE_NOT_FOUND_EXCEPTION, IO_EXCEPTION, is_file_not_found_exception,
    vfs_exception_class_name, vfs_exception_to_string,
};
use blaze_vfs::{
    DigestHashFunction, FileSystem, InMemoryFileSystem, PathFragment,
    StreamOpenFileNotFoundException, UnixFileSystem, open_file_input_stream,
    open_file_output_stream,
};

/// The probe's tree: `dir/`, `file`, `loop -> loop`, `rodir/` (0555), `unreadable` (0000).
struct Tree {
    base: String,
}

impl Tree {
    fn new(name: &str) -> Tree {
        let base = format!(
            "{}/stream-open-{}/{name}",
            env!("CARGO_TARGET_TMPDIR"),
            std::process::id()
        );
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(format!("{base}/dir")).unwrap();
        fs::write(format!("{base}/file"), b"content").unwrap();
        std::os::unix::fs::symlink("loop", format!("{base}/loop")).unwrap();
        fs::create_dir(format!("{base}/rodir")).unwrap();
        fs::set_permissions(format!("{base}/rodir"), fs::Permissions::from_mode(0o555)).unwrap();
        fs::write(format!("{base}/unreadable"), b"").unwrap();
        fs::set_permissions(
            format!("{base}/unreadable"),
            fs::Permissions::from_mode(0o000),
        )
        .unwrap();
        Tree { base }
    }

    fn path(&self, rel: &str) -> String {
        format!("{}/{rel}", self.base)
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::set_permissions(self.path("rodir"), fs::Permissions::from_mode(0o755));
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn assert_fnfe(e: &io::Error, message: &str) {
    assert!(StreamOpenFileNotFoundException::is(e), "{e:?}");
    assert!(is_file_not_found_exception(e), "{e:?}");
    assert_eq!(
        vfs_exception_to_string(e),
        format!("{FILE_NOT_FOUND_EXCEPTION}: {message}")
    );
}

/// `new FileInputStream(path)` on the probe's cases.
#[test]
fn file_input_stream_open_failures_are_file_not_found_exceptions() {
    let t = Tree::new("input");
    for (rel, strerror) in [
        ("missing", "No such file or directory"),
        ("dir", "Is a directory"),
        ("file/child", "Not a directory"),
        ("loop", "Too many levels of symbolic links"),
        ("unreadable", "Permission denied"),
    ] {
        let path = t.path(rel);
        let e = open_file_input_stream(&path).unwrap_err();
        assert_fnfe(&e, &format!("{path} ({strerror})"));
    }
    let long = t.path(&"n".repeat(300));
    assert_fnfe(
        &open_file_input_stream(&long).unwrap_err(),
        &format!("{long} (File name too long)"),
    );
    assert_fnfe(
        &open_file_input_stream(&t.path("a\0b")).unwrap_err(),
        "Invalid file path",
    );

    let mut content = String::new();
    open_file_input_stream(&t.path("file"))
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    assert_eq!(content, "content");
}

/// `new FileOutputStream(path, append)` on the probe's cases.
#[test]
fn file_output_stream_open_failures_are_file_not_found_exceptions() {
    let t = Tree::new("output");
    for (rel, append, strerror) in [
        ("dir", false, "Is a directory"),
        ("dir", true, "Is a directory"),
        ("missing/x", false, "No such file or directory"),
        ("rodir/x", false, "Permission denied"),
        ("file/child", false, "Not a directory"),
        ("loop", false, "Too many levels of symbolic links"),
    ] {
        let path = t.path(rel);
        let e = open_file_output_stream(&path, append).unwrap_err();
        assert_fnfe(&e, &format!("{path} ({strerror})"));
    }
    assert_fnfe(
        &open_file_output_stream(&t.path("a\0b"), false).unwrap_err(),
        "Invalid file path",
    );

    // Truncate, then append.
    open_file_output_stream(&t.path("file"), false)
        .unwrap()
        .write_all(b"a")
        .unwrap();
    open_file_output_stream(&t.path("file"), true)
        .unwrap()
        .write_all(b"b")
        .unwrap();
    assert_eq!(fs::read(t.path("file")).unwrap(), b"ab");
}

/// `DiskBackedFileSystem.getInputStream` / `getOutputStream`: a message ending in
/// `(Permission denied)` becomes `FileAccessException`; every other open failure stays a
/// `FileNotFoundException`.
// Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:75 DiskBackedFileSystem.getInputStream
// Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:104 DiskBackedFileSystem.getOutputStream
#[test]
fn unix_file_system_re_classes_permission_denied_only() {
    let t = Tree::new("unixfs");
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    let frag = |rel: &str| PathFragment::create(&t.path(rel));

    let e = fs.get_input_stream(&frag("unreadable")).err().unwrap();
    assert!(!StreamOpenFileNotFoundException::is(&e));
    assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(
        vfs_exception_to_string(&e),
        format!(
            "{FILE_ACCESS_EXCEPTION}: {} (Permission denied)",
            t.path("unreadable")
        )
    );
    let e = fs
        .get_output_stream(&frag("rodir/x"), false, false)
        .err()
        .unwrap();
    assert_eq!(vfs_exception_class_name(&e), FILE_ACCESS_EXCEPTION);
    assert_eq!(
        e.to_string(),
        format!("{} (Permission denied)", t.path("rodir/x"))
    );

    for rel in ["missing", "dir", "file/child", "loop"] {
        let e = fs.get_input_stream(&frag(rel)).err().unwrap();
        assert!(StreamOpenFileNotFoundException::is(&e), "{rel}: {e:?}");
        assert_eq!(vfs_exception_class_name(&e), FILE_NOT_FOUND_EXCEPTION);
    }
    for rel in ["dir", "missing/x", "file/child", "loop"] {
        for append in [false, true] {
            let e = fs
                .get_output_stream(&frag(rel), append, false)
                .err()
                .unwrap();
            assert!(StreamOpenFileNotFoundException::is(&e), "{rel}: {e:?}");
            assert_eq!(vfs_exception_class_name(&e), FILE_NOT_FOUND_EXCEPTION);
        }
    }
}

/// `InMemoryFileSystem` throws its own `Errno` exceptions: only `ENOENT` is a
/// `FileNotFoundException`; a directory is an `IOException` (`EISDIR`).
// Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:127 InMemoryFileSystem.Errno.exception
#[test]
fn in_memory_file_system_stream_errors_keep_their_errno_classes() {
    let fs: Arc<dyn FileSystem> = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
    let dir = PathFragment::create("/dir");
    fs.create_directory(&dir).unwrap();
    let e = fs
        .get_input_stream(&PathFragment::create("/missing"))
        .err()
        .unwrap();
    assert!(!StreamOpenFileNotFoundException::is(&e));
    assert!(is_file_not_found_exception(&e));
    let e = fs.get_input_stream(&dir).err().unwrap();
    assert!(!is_file_not_found_exception(&e));
    assert_eq!(vfs_exception_class_name(&e), IO_EXCEPTION);
}
