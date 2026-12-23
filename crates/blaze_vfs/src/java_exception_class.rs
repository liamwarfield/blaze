//! The Java classes of the exceptions Bazel's native file system layer throws, as
//! `Throwable.toString()` prints them, for the errors of `blaze_vfs` operations.
//!
//! Moved here from `blaze_repo_rules::repository::exceptions` (root's ruling of 2026-12-12) so
//! that crates below `blaze_repo_rules` can print a file system error as Java does.

use std::io;

use crate::file_system::{FileSymlinkLoopException, NotASymlinkException};
use crate::file_system_utils::{LongReadIOException, ShortReadIOException};
use crate::stream_open::StreamOpenFileNotFoundException;
use crate::unix_file_system::NioFileSystemException;

/// `java.io.IOException`.
pub const IO_EXCEPTION: &str = "java.io.IOException";
/// `java.io.FileNotFoundException`.
pub const FILE_NOT_FOUND_EXCEPTION: &str = "java.io.FileNotFoundException";
/// `FileAccessException`.
// Java: com/google/devtools/build/lib/vfs/FileAccessException.java:30 FileAccessException
pub const FILE_ACCESS_EXCEPTION: &str = "com.google.devtools.build.lib.vfs.FileAccessException";
/// `InvalidArgumentIOException`.
// Java: com/google/devtools/build/lib/unix/InvalidArgumentIOException.java:23 InvalidArgumentIOException
pub const INVALID_ARGUMENT_IO_EXCEPTION: &str =
    "com.google.devtools.build.lib.unix.InvalidArgumentIOException";
/// `FileSymlinkLoopException`.
// Java: com/google/devtools/build/lib/vfs/FileSymlinkLoopException.java:20 FileSymlinkLoopException
pub const FILE_SYMLINK_LOOP_EXCEPTION: &str =
    "com.google.devtools.build.lib.vfs.FileSymlinkLoopException";
/// `FileSystem.NotASymlinkException` (`Class.getName()` of a nested class).
// Java: com/google/devtools/build/lib/vfs/FileSystem.java:76 FileSystem.NotASymlinkException
pub const NOT_A_SYMLINK_EXCEPTION: &str =
    "com.google.devtools.build.lib.vfs.FileSystem$NotASymlinkException";

/// `FileSystemUtils.ShortReadIOException` (`Class.getName()` of a nested class).
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:829 FileSystemUtils.ShortReadIOException
pub const SHORT_READ_IO_EXCEPTION: &str =
    "com.google.devtools.build.lib.vfs.FileSystemUtils$ShortReadIOException";
/// `FileSystemUtils.LongReadIOException` (`Class.getName()` of a nested class).
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:847 FileSystemUtils.LongReadIOException
pub const LONG_READ_IO_EXCEPTION: &str =
    "com.google.devtools.build.lib.vfs.FileSystemUtils$LongReadIOException";
// Java: com/google/devtools/build/lib/vfs/FileSystem.java:63 FileSystem.ERR_PERMISSION_DENIED
pub const ERR_PERMISSION_DENIED: &str = " (Permission denied)";
/// `strerror(EINVAL)` as the native layer appends it.
pub const ERR_INVALID_ARGUMENT: &str = " (Invalid argument)";

/// The Java class of the exception Bazel's file system layer throws for `e`, an error of a
/// `blaze_vfs` operation.
///
/// The open of a `java.io` stream throws `FileNotFoundException` for every failure (a
/// [`StreamOpenFileNotFoundException`]), except where Bazel re-classes it. Otherwise the native
/// layer picks the class from `errno`: `ENOENT` is `FileNotFoundException`, `EACCES`
/// `FileAccessException`, `EINVAL` `InvalidArgumentIOException`, `ELOOP`
/// `FileSymlinkLoopException`, `ETIMEDOUT` `SocketTimeoutException`, and the rest `IOException`.
///
/// PORT: `blaze_vfs` keeps the `io::ErrorKind` and the `<path> (<strerror>)` message but not
/// `errno`, so `EACCES` and `EINVAL` are recognised by the `strerror` suffix (as
/// `DiskBackedFileSystem.getInputStream` itself does for "Permission denied"). `EFAULT`,
/// `ENOSYS` and `ENOTSUP` are unchecked exceptions in Java (a crash); they print as
/// `java.io.IOException` here.
// Java: (native) src/main/native/unix_jni.cc:81 PostException
pub fn vfs_exception_class_name(e: &io::Error) -> &'static str {
    if StreamOpenFileNotFoundException::is(e) {
        return FILE_NOT_FOUND_EXCEPTION;
    }
    if let Some(class_name) = NioFileSystemException::class_name(e) {
        return class_name;
    }
    if FileSymlinkLoopException::is(e) {
        return FILE_SYMLINK_LOOP_EXCEPTION;
    }
    if NotASymlinkException::is(e) {
        return NOT_A_SYMLINK_EXCEPTION;
    }
    if ShortReadIOException::is(e) {
        return SHORT_READ_IO_EXCEPTION;
    }
    if LongReadIOException::is(e) {
        return LONG_READ_IO_EXCEPTION;
    }
    let message = e.to_string();
    match e.kind() {
        io::ErrorKind::NotFound => FILE_NOT_FOUND_EXCEPTION,
        io::ErrorKind::PermissionDenied if message.ends_with(ERR_PERMISSION_DENIED) => {
            FILE_ACCESS_EXCEPTION
        }
        io::ErrorKind::InvalidInput if message.ends_with(ERR_INVALID_ARGUMENT) => {
            INVALID_ARGUMENT_IO_EXCEPTION
        }
        io::ErrorKind::TimedOut => "java.net.SocketTimeoutException",
        _ => IO_EXCEPTION,
    }
}

/// Whether Java's `catch (FileNotFoundException e)` catches the exception Bazel throws for `e`,
/// an error of a `blaze_vfs` operation or of [`crate::open_file_input_stream`] /
/// [`crate::open_file_output_stream`]: the open of a stream that failed (and that Bazel did not
/// re-class), or `ENOENT`.
pub fn is_file_not_found_exception(e: &io::Error) -> bool {
    vfs_exception_class_name(e) == FILE_NOT_FOUND_EXCEPTION
}

/// `Throwable.toString()` of the exception the native layer throws for `e`: its class, then
/// `": "` and the message. A bare OS error (a stream's failed read or write: the JDK's
/// `IOException` with the OS error text alone) has its `strerror` text as the message.
// Java: java/lang/Throwable.java Throwable.toString
pub fn vfs_exception_to_string(e: &io::Error) -> String {
    format!(
        "{}: {}",
        vfs_exception_class_name(e),
        crate::unix_file_system::strerror(e)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `blaze_vfs` error: `<path> (<strerror>)` with the kind `std` gives the errno.
    fn vfs_error(kind: io::ErrorKind, message: &str) -> io::Error {
        io::Error::new(kind, message.to_owned())
    }

    /// The class the native layer throws for an errno.
    // Java: (native) src/main/native/unix_jni.cc:81 PostException
    #[test]
    fn file_system_errors_name_the_class_the_native_layer_throws() {
        let cases = [
            // ENOENT
            (
                io::ErrorKind::NotFound,
                "/a/b (No such file or directory)",
                FILE_NOT_FOUND_EXCEPTION,
            ),
            // EACCES
            (
                io::ErrorKind::PermissionDenied,
                "/a/b (Permission denied)",
                FILE_ACCESS_EXCEPTION,
            ),
            // EPERM: same kind as EACCES in std, but IOException in Java.
            (
                io::ErrorKind::PermissionDenied,
                "/a/b (Operation not permitted)",
                IO_EXCEPTION,
            ),
            // EINVAL
            (
                io::ErrorKind::InvalidInput,
                "/a/b (Invalid argument)",
                INVALID_ARGUMENT_IO_EXCEPTION,
            ),
            // ETIMEDOUT
            (
                io::ErrorKind::TimedOut,
                "/a/b (Connection timed out)",
                "java.net.SocketTimeoutException",
            ),
            // EEXIST
            (
                io::ErrorKind::AlreadyExists,
                "/a/b (File exists)",
                IO_EXCEPTION,
            ),
        ];
        for (kind, message, class) in cases {
            assert_eq!(
                vfs_exception_class_name(&vfs_error(kind, message)),
                class,
                "{message}"
            );
        }
        assert_eq!(
            vfs_exception_to_string(&vfs_error(
                io::ErrorKind::AlreadyExists,
                "/a/b (File exists)"
            )),
            "java.io.IOException: /a/b (File exists)"
        );
        // A stream write to a full device (FileOutputStream: the OS error text alone).
        assert_eq!(
            vfs_exception_to_string(&io::Error::from_raw_os_error(28)),
            "java.io.IOException: No space left on device"
        );
    }
}
