//! Port of `NativePosixFilesTest` (src/test/java/com/google/devtools/build/lib/unix).
//!
//! `NativePosixFiles`' functions are the system calls inside `UnixFileSystem`'s methods
//! (`unix_file_system.rs`), so the tests reach them through `UnixFileSystem`: `readlink` through
//! `read_symbolic_link` (`UnixFileSystem.readSymbolicLink`), `getxattr` and `lgetxattr` through
//! `getxattr(path, name, follow_symlinks)` (`UnixFileSystem.getxattr`, which adds only "ENOTSUP is
//! null").

use blaze_vfs::java_exception_class::{FILE_NOT_FOUND_EXCEPTION, vfs_exception_class_name};
use blaze_vfs::{DigestHashFunction, FileSystem, PathFragment, UnixFileSystem};

/// `createFileSystem`: `new UnixFileSystem(DigestHashFunction.SHA256, /*hashAttributeName=*/ "")`
/// and the working directory `new File(TestUtils.tmpDir()).getCanonicalPath()`.
// Java: src/test/java/com/google/devtools/build/lib/unix/NativePosixFilesTest.java:42 NativePosixFilesTest.createFileSystem
fn create_file_system() -> (UnixFileSystem, PathFragment) {
    let test_fs = UnixFileSystem::new(DigestHashFunction::Sha256);
    let tmp_dir = std::fs::canonicalize(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let working_dir = PathFragment::create(tmp_dir.to_str().unwrap());
    (test_fs, working_dir)
}

// Java: src/test/java/com/google/devtools/build/lib/unix/NativePosixFilesTest.java:48 NativePosixFilesTest.nativeExceptionContainsFileAndLine
#[test]
fn native_exception_contains_file_and_line() {
    let (test_fs, _) = create_file_system();
    let e = test_fs
        .read_symbolic_link(&PathFragment::create("/non-existent"))
        .unwrap_err();
    let message = e.to_string();
    assert!(message.starts_with("[unix_jni.cc:"), "{message}");
    assert!(
        message.ends_with("/non-existent (No such file or directory)"),
        "{message}"
    );
}

/// Skips the test if the file system does not support extended attributes: Java assumes it only
/// on macOS ("For other systems, we currently don't have a mechanism to validate this so the
/// tests are skipped unconditionally"), so on Linux the test is skipped.
// Java: src/test/java/com/google/devtools/build/lib/unix/NativePosixFilesTest.java:56 NativePosixFilesTest.assumeXattrsSupported
fn assume_xattrs_supported() -> bool {
    cfg!(target_os = "macos")
}

// Java: src/test/java/com/google/devtools/build/lib/unix/NativePosixFilesTest.java:64 NativePosixFilesTest.testGetxattr_attributeFound
#[test]
fn test_getxattr_attribute_found() {
    if !assume_xattrs_supported() {
        return;
    }
    let (test_fs, working_dir) = create_file_system();
    // Files.createTempFile("getxattrtest", null)
    let myfile = working_dir.get_child("getxattrtest.tmp");
    std::fs::write(myfile.get_path_string(), b"").unwrap();
    let status = std::process::Command::new("xattr")
        .args(["-w", "foo", "bar", myfile.get_path_string()])
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(0));

    assert_eq!(
        test_fs.getxattr(&myfile, "foo", true).unwrap().as_deref(),
        Some(&b"bar"[..])
    );
    assert_eq!(
        test_fs.getxattr(&myfile, "foo", false).unwrap().as_deref(),
        Some(&b"bar"[..])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/unix/NativePosixFilesTest.java:76 NativePosixFilesTest.testGetxattr_attributeNotFoundReturnsNull
#[test]
fn test_getxattr_attribute_not_found_returns_null() {
    if !assume_xattrs_supported() {
        return;
    }
    let (test_fs, working_dir) = create_file_system();
    // Files.createTempFile("getxattrtest", null)
    let myfile = working_dir.get_child("getxattrtest-absent.tmp");
    std::fs::write(myfile.get_path_string(), b"").unwrap();

    assert_eq!(test_fs.getxattr(&myfile, "foo", true).unwrap(), None);
    assert_eq!(test_fs.getxattr(&myfile, "foo", false).unwrap(), None);
}

// Java: src/test/java/com/google/devtools/build/lib/unix/NativePosixFilesTest.java:86 NativePosixFilesTest.testGetxattr_fileNotFound
#[test]
fn test_getxattr_file_not_found() {
    let (test_fs, working_dir) = create_file_system();
    let nonexistent_file = working_dir.get_child("nonexistent");

    for follow_symlinks in [true, false] {
        let e = test_fs
            .getxattr(&nonexistent_file, "foo", follow_symlinks)
            .unwrap_err();
        assert_eq!(
            vfs_exception_class_name(&e),
            FILE_NOT_FOUND_EXCEPTION,
            "{e}"
        );
    }
}
