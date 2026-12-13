//! The open step of `java.io.FileInputStream` and `java.io.FileOutputStream`, and the
//! `FileNotFoundException` it throws.
//!
//! In the JDK every failure of a stream constructor's open throws `FileNotFoundException`,
//! whatever the errno (`ENOENT`, `ENOTDIR`, `ELOOP`, `EACCES`, `ENAMETOOLONG`, `EMFILE`, `EROFS`,
//! `EIO`, ...), with the message `<path> (<strerror>)`; a directory opened for reading fails the
//! same way with `EISDIR`, and a path containing NUL with the message `Invalid file path`. Errors
//! of the reads and writes on an open stream are plain `IOException`s.
//!
//! [`open_file_input_stream`] and [`open_file_output_stream`] are that open step; they are the
//! only producers of [`StreamOpenFileNotFoundException`], so the marker cannot be put on an error
//! of a later read or write. Bazel's own re-classing (`DiskBackedFileSystem` turns a message
//! ending in `(Permission denied)` into `FileAccessException`) is done by the callers that port
//! it: [`crate::UnixFileSystem`]'s `get_input_stream` and `get_output_stream`.
//!
//! Evidence: the Java side read in the JDK 25 sources (`java.base/java/io/FileInputStream.java`,
//! `FileOutputStream.java`, `File.java`, `UnixFileSystem.java`); the native side
//! (`io_util_md.c` `handleOpen`, `fileOpen`) is not in `src.zip` and is taken from a probe with
//! the oracle's JDK (25.0.2), `~/.cache/blaze/work/sweep-2/norm-probe/OpenProbe.java`, whose
//! outputs the tests in `tests/stream_open_test.rs` repeat.

use std::fmt;
use std::fs;
use std::io;
use std::os::unix::fs::OpenOptionsExt;

use crate::unix_file_system::{os, strerror};

/// The `java.io.FileNotFoundException` a `FileInputStream` or `FileOutputStream` constructor
/// throws when its open fails, for any reason. Carried as the inner error of an [`io::Error`]
/// that keeps the errno's kind; detect it with [`StreamOpenFileNotFoundException::is`] (or
/// [`crate::java_exception_class::is_file_not_found_exception`], which also covers the
/// `FileNotFoundException`s of Bazel's own file system code).
///
/// Only [`open_file_input_stream`] and [`open_file_output_stream`] create it.
// Java (JDK): java.base/java/io/FileInputStream.java:177 FileInputStream.open0
// Java (JDK): java.base/java/io/FileOutputStream.java:245 FileOutputStream.open0
#[derive(Debug, Clone)]
pub struct StreamOpenFileNotFoundException {
    message: String,
}

impl StreamOpenFileNotFoundException {
    /// The error of a failed open: `<path> (<strerror>)`, with the kind of `e`.
    ///
    /// PORT: the message holds Bazel's internal string of the path; Java's holds the platform
    /// string `getIoFile` makes of it (`StringEncoding.internalToPlatform`). They differ only
    /// for a path that is not ASCII.
    // Java (JDK): java.base/unix/native/libjava/io_util_md.c fileOpen (throwFileNotFoundException)
    fn from_open_error(path: &str, e: &io::Error) -> io::Error {
        io::Error::new(
            e.kind(),
            StreamOpenFileNotFoundException {
                message: format!("{path} ({})", strerror(e)),
            },
        )
    }

    /// `File.isInvalid`: a path containing NUL is refused before the open.
    // Java (JDK): java.base/java/io/FileInputStream.java:134 FileInputStream.<init>
    // Java (JDK): java.base/java/io/FileOutputStream.java:203 FileOutputStream.<init>
    fn invalid_file_path() -> io::Error {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            StreamOpenFileNotFoundException {
                message: "Invalid file path".to_owned(),
            },
        )
    }

    /// Whether `e` is the `FileNotFoundException` of a stream's open.
    pub fn is(e: &io::Error) -> bool {
        Self::get(e).is_some()
    }

    /// The marker of `e`, if `e` is the `FileNotFoundException` of a stream's open.
    pub fn get(e: &io::Error) -> Option<&StreamOpenFileNotFoundException> {
        e.get_ref()
            .and_then(|r| r.downcast_ref::<StreamOpenFileNotFoundException>())
    }

    /// The exception's message (`Throwable.getMessage`).
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for StreamOpenFileNotFoundException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StreamOpenFileNotFoundException {}

/// `File.isInvalid` on Unix: the path contains NUL.
// Java (JDK): java.base/java/io/UnixFileSystem.java:152 UnixFileSystem.isInvalid
fn is_invalid(path: &str) -> bool {
    path.contains('\0')
}

/// The check `handleOpen` makes after `open(2)`: a directory opens for reading, but the JDK
/// closes it and fails with `EISDIR` (`FileNotFoundException: <path> (Is a directory)`).
// Java (JDK): java.base/unix/native/libjava/io_util_md.c handleOpen
fn reject_directory(file: fs::File) -> io::Result<fs::File> {
    if file.metadata()?.is_dir() {
        return Err(io::Error::from_raw_os_error(libc::EISDIR));
    }
    Ok(file)
}

/// `new FileInputStream(new File(path))`: opens `path` (an internal string) for reading. Every
/// failure is a [`StreamOpenFileNotFoundException`].
// Java (JDK): java.base/java/io/FileInputStream.java:132 FileInputStream.<init>
// Java (JDK): java.base/java/io/FileInputStream.java:184 FileInputStream.open
pub fn open_file_input_stream(path: &str) -> io::Result<fs::File> {
    if is_invalid(path) {
        return Err(StreamOpenFileNotFoundException::invalid_file_path());
    }
    // open0: open(path, O_RDONLY), then handleOpen's directory check.
    fs::File::open(os(path))
        .and_then(reject_directory)
        .map_err(|e| StreamOpenFileNotFoundException::from_open_error(path, &e))
}

/// `new FileOutputStream(new File(path), append)`: opens `path` (an internal string) for
/// writing, creating it with mode 0666 (less the umask), appending or truncating. Every failure
/// is a [`StreamOpenFileNotFoundException`].
// Java (JDK): java.base/java/io/FileOutputStream.java:199 FileOutputStream.<init>
// Java (JDK): java.base/java/io/FileOutputStream.java:254 FileOutputStream.open
pub fn open_file_output_stream(path: &str, append: bool) -> io::Result<fs::File> {
    if is_invalid(path) {
        return Err(StreamOpenFileNotFoundException::invalid_file_path());
    }
    // open0: open(path, O_WRONLY | O_CREAT | (append ? O_APPEND : O_TRUNC), 0666), then
    // handleOpen's directory check.
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).mode(0o666);
    if append {
        options.append(true);
    } else {
        options.truncate(true);
    }
    options
        .open(os(path))
        .and_then(reject_directory)
        .map_err(|e| StreamOpenFileNotFoundException::from_open_error(path, &e))
}
