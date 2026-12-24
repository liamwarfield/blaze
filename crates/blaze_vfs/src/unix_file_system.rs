//! Port of `com.google.devtools.build.lib.unix.UnixFileSystem` using `std` instead of JNI.
//!
//! Error messages follow the native layer (`unix_jni.cc` `POST_EXCEPTION_FROM_ERRNO` and
//! `PostException`): `[unix_jni.cc:<line>] <path> (<strerror>)`; a `java.io` stream's open error
//! has no prefix and is a [`crate::stream_open::StreamOpenFileNotFoundException`].
//!
//! Paths, directory entry names and symlink targets are Bazel's internal strings (one char per
//! byte): each system call gets the path's bytes ([`os`], Java
//! `StringEncoding.internalToPlatform`), and names that come back are decoded one char per byte
//! ([`from_os`], `StringEncoding.platformToInternal`). A file name that is not UTF-8 is therefore
//! an ordinary name, as in Bazel.
//! Not ported: the Profiler (except the `VFS_MD5` and `VFS_XATTR` tasks of `getDigest` and
//! `getxattr`), `Blocker`.

use std::fmt;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::sync::Arc;

use blaze_util::profiler::{Profiler, ProfilerTask};

use crate::digest_hash_function::DigestHashFunction;
use crate::dirent::{Dirent, DirentType};
use crate::file_status::FileStatus;
use crate::file_system::{
    ERR_FILE_EXISTS, FileSymlinkLoopException, FileSystem, FileSystemRef, NotASymlinkException,
    OutputStream, SeekableByteChannel, is_not_found,
};
use crate::java_exception_class::ERR_PERMISSION_DENIED;
use crate::path::NOW_SENTINEL_TIME;
use crate::path_fragment::PathFragment;
use crate::stream_open::{
    StreamOpenFileNotFoundException, open_file_input_stream, open_file_output_stream,
};

/// The platform string of an internal path string: one byte per char.
///
/// A path string that is not internal (a char above U+00FF: "not well-formed but must be
/// tolerated") gets `?` for each UTF-16 unit above 0xFF, as the native layer writes it.
// Java: (native) src/main/native/latin1_jni_path.cc GetStringLatin1Chars
// PORT: skipped (rust-idiom): NativePosixFiles.NativePosixFiles: the private constructor of a static utility class.
pub(crate) fn os(path: &str) -> std::borrow::Cow<'_, std::ffi::OsStr> {
    use std::borrow::Cow;
    use std::ffi::{OsStr, OsString};
    use std::os::unix::ffi::OsStringExt;
    if path.is_ascii() {
        return Cow::Borrowed(OsStr::new(path));
    }
    let mut bytes = Vec::with_capacity(path.len());
    for c in path.chars() {
        if (c as u32) <= 0xff {
            bytes.push(c as u8);
        } else {
            bytes.extend(std::iter::repeat_n(b'?', c.len_utf16()));
        }
    }
    Cow::Owned(OsString::from_vec(bytes))
}

/// `JStringLatin1Holder` of a `NativePosixFiles` call: the platform string of `path` (see
/// [`os`]), after reporting a path string without a Latin-1 coder (a char above U+00FF). Each
/// path string a native function converts is checked, as each `JStringLatin1Holder` is; the
/// paths that reach the system through `java.io` or `java.nio` (stream opens, `getIoFile`,
/// `getNioPath`) are not.
// Java: (native) src/main/native/latin1_jni_path.cc:78 GetStringLatin1Chars
pub(crate) fn jni_path(path: &str) -> std::borrow::Cow<'_, std::ffi::OsStr> {
    if !path.is_ascii() && path.chars().any(|c| (c as u32) > 0xff) {
        // Java: (native) src/main/native/latin1_jni_path.cc:114 LogBadPath
        log_bad_path(path);
    }
    os(path)
}

/// Logs a path string that does not have a Latin-1 coder. Called from JNI.
// Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:248 NativePosixFiles.logBadPath
fn log_bad_path(path: &str) {
    blaze_util::bug_report::send_non_fatal_bug_report(&format!(
        "java.lang.IllegalStateException: Path string does not have a Latin-1 coder: {path}"
    ));
}

/// The internal string of a platform string (a directory entry, a symlink target).
// Java: com/google/devtools/build/lib/util/StringEncoding.java:115 StringEncoding.platformToInternal
fn from_os(name: &std::ffi::OsStr) -> String {
    blaze_util::string_encoding::platform_to_internal(name).into_owned()
}

const EEXIST: i32 = 17;
const EINVAL: i32 = 22;
const EISDIR: i32 = 21;

/// The line of each `POST_EXCEPTION_FROM_ERRNO` in `unix_jni.cc` at the pin: the native
/// function's exception message starts with `[unix_jni.cc:<line>] ` (`FILE_BASENAME` and
/// `__LINE__`). Each number is the one compiled into the oracle's `libunix_jni.so`
/// (`scripts/unix-jni-lines/run`; the compiler records the line where a macro statement ends),
/// not a count of source lines; these calls are one line each, so the two agree.
// Java: (native) src/main/native/unix_jni.cc:151 POST_EXCEPTION_FROM_ERRNO
pub(crate) mod jni_line {
    // Java: (native) src/main/native/unix_jni.cc:262 Java_com_google_devtools_build_lib_unix_NativePosixFiles_readlink
    pub const READLINK: u32 = 262;
    // Java: (native) src/main/native/unix_jni.cc:281 Java_com_google_devtools_build_lib_unix_NativePosixFiles_chmod
    pub const CHMOD: u32 = 281;
    /// `link_common`, of `symlink` and `link`.
    // Java: (native) src/main/native/unix_jni.cc:297 link_common
    pub const LINK_COMMON: u32 = 297;
    /// `StatCommon`, of `stat` and `lstat`.
    // Java: (native) src/main/native/unix_jni.cc:382 StatCommon
    pub const STAT_COMMON: u32 = 382;
    // Java: (native) src/main/native/unix_jni.cc:444 Java_com_google_devtools_build_lib_unix_NativePosixFiles_utimensat
    pub const UTIMENSAT: u32 = 444;
    // Java: (native) src/main/native/unix_jni.cc:471 Java_com_google_devtools_build_lib_unix_NativePosixFiles_mkdir
    pub const MKDIR: u32 = 471;
    /// `readdir`: `opendir` failed.
    // Java: (native) src/main/native/unix_jni.cc:562 Java_com_google_devtools_build_lib_unix_NativePosixFiles_readdir
    pub const READDIR_OPENDIR: u32 = 562;
    /// `readdir`: `readdir` failed.
    // Java: (native) src/main/native/unix_jni.cc:581 Java_com_google_devtools_build_lib_unix_NativePosixFiles_readdir
    pub const READDIR_READDIR: u32 = 581;
    // Java: (native) src/main/native/unix_jni.cc:638 Java_com_google_devtools_build_lib_unix_NativePosixFiles_rename
    pub const RENAME: u32 = 638;
    // Java: (native) src/main/native/unix_jni.cc:660 Java_com_google_devtools_build_lib_unix_NativePosixFiles_remove
    pub const REMOVE: u32 = 660;
    // Java: (native) src/main/native/unix_jni.cc:684 Java_com_google_devtools_build_lib_unix_NativePosixFiles_mkfifo
    #[cfg(any(test, feature = "testing"))]
    pub const MKFIFO: u32 = 684;
    // Java: (native) src/main/native/unix_jni.cc:1041 getxattr_common
    pub const GETXATTR_COMMON: u32 = 1041;
}

/// The error of a `NativePosixFiles` function: `POST_EXCEPTION_FROM_ERRNO` at `line` of
/// `unix_jni.cc`, so `[unix_jni.cc:<line>] <message> (<strerror>)`.
// Java: (native) src/main/native/unix_jni.cc:151 POST_EXCEPTION_FROM_ERRNO
pub(crate) fn native_error(line: u32, message: &str, e: io::Error) -> io::Error {
    posix_error(&format!("[unix_jni.cc:{line}] {message}"), e)
}

/// Formats an OS error the way Bazel's JNI layer does: `<message> (<strerror>)`. Without a
/// `[unix_jni.cc:<line>] ` prefix it is also the text of `java.io`'s `FileNotFoundException`
/// (`FileInputStream`, `FileOutputStream`: `<path> (<strerror>)`).
// Java: (native) src/main/native/unix_jni.cc PostException
pub(crate) fn posix_error(message: &str, e: io::Error) -> io::Error {
    let strerror = strerror(&e);
    // The native layer throws `FileSymlinkLoopException` for ELOOP.
    if e.raw_os_error() == Some(crate::file_system::ELOOP) {
        return FileSymlinkLoopException::with_message(format!("{} ({})", message, strerror));
    }
    io::Error::new(e.kind(), format!("{} ({})", message, strerror))
}

// The `strerror` text of an OS error (`std` appends ` (os error <n>)`, which is dropped); the
// message of any other error.
pub(crate) use blaze_util::io::io_exception_message as strerror;

/// `DiskBackedFileSystem`'s fix-up of a stream's open error: "FileInputStream throws
/// FileNotFoundException if opening fails for any reason, including permissions"; a message
/// ending in `(Permission denied)` becomes a `FileAccessException` (here a plain error of kind
/// `PermissionDenied`, without the `FileNotFoundException` marker), and the rest is rethrown.
// Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:75 DiskBackedFileSystem.getInputStream
// Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:104 DiskBackedFileSystem.getOutputStream
fn fix_up_stream_open_error(e: io::Error) -> io::Error {
    match StreamOpenFileNotFoundException::get(&e) {
        Some(fnfe) if fnfe.message().ends_with(ERR_PERMISSION_DENIED) => {
            io::Error::new(io::ErrorKind::PermissionDenied, fnfe.message().to_owned())
        }
        _ => e,
    }
}

/// An exception of `java.nio.file` for a failed system call on a file (the class and
/// `getMessage()` of what `UnixException.translateToIOException(file, null)` throws), carried as
/// the inner error of an [`io::Error`] that keeps the errno's kind.
// Java (JDK): java.base/sun/nio/fs/UnixException.java:83 UnixException.translateToIOException
#[derive(Debug, Clone)]
pub struct NioFileSystemException {
    class_name: &'static str,
    message: String,
    /// `FileSystemException.getFile()`; `None` for an exception made by [`Self::new`].
    file: Option<String>,
    /// `FileSystemException.getOtherFile()`.
    other_file: Option<String>,
    /// `FileSystemException.getReason()`.
    reason: Option<String>,
}

impl NioFileSystemException {
    /// `java.nio.file.AccessDeniedException` (`UnixException.translateToIOException`, EACCES).
    pub const ACCESS_DENIED_EXCEPTION: &'static str = "java.nio.file.AccessDeniedException";
    /// `java.nio.file.NoSuchFileException` (`UnixException.translateToIOException`, ENOENT).
    pub const NO_SUCH_FILE_EXCEPTION: &'static str = "java.nio.file.NoSuchFileException";
    /// `java.nio.file.FileAlreadyExistsException` (`UnixException.translateToIOException`,
    /// EEXIST).
    pub const FILE_ALREADY_EXISTS_EXCEPTION: &'static str =
        "java.nio.file.FileAlreadyExistsException";
    /// `java.nio.file.FileSystemException` (`UnixException.translateToIOException`, any other
    /// errno).
    pub const FILE_SYSTEM_EXCEPTION: &'static str = "java.nio.file.FileSystemException";
    /// `java.nio.file.NotDirectoryException`: not a translation of an errno; thrown with the path
    /// as the message where the JDK checks the attributes itself (`LinuxWatchService` register of
    /// a non-directory).
    pub const NOT_DIRECTORY_EXCEPTION: &'static str = "java.nio.file.NotDirectoryException";
    /// `java.nio.file.DirectoryNotEmptyException`: not a translation of an errno; thrown with the
    /// file where the JDK's copy cannot remove a directory at the target (EEXIST or ENOTEMPTY).
    pub const DIRECTORY_NOT_EMPTY_EXCEPTION: &'static str =
        "java.nio.file.DirectoryNotEmptyException";
    /// `java.nio.file.NotLinkException`.
    pub const NOT_LINK_EXCEPTION: &'static str = "java.nio.file.NotLinkException";

    /// An exception of the JDK's file system layer with the given class (one of the constants
    /// above, or `java_exception_class::IO_EXCEPTION`) and `getMessage()`, for a failure the JDK
    /// reports without `UnixException.translateToIOException` (a check of its own, or an errno it
    /// names itself), carried as the inner error of an [`io::Error`] of the given kind.
    pub fn new(class_name: &'static str, message: String, kind: io::ErrorKind) -> io::Error {
        io::Error::new(
            kind,
            NioFileSystemException {
                class_name,
                message,
                file: None,
                other_file: None,
                reason: None,
            },
        )
    }

    /// A `FileSystemException` (or subclass) made with `(file, otherFile, reason)`; its
    /// `getMessage()` is the file, then " -> " and the other file when given, then ": " and the
    /// reason when given.
    // Java (JDK): java.base/java/nio/file/FileSystemException.java:118 FileSystemException.getMessage
    fn with_files(
        class_name: &'static str,
        file: &str,
        other_file: Option<&str>,
        reason: Option<String>,
        kind: io::ErrorKind,
    ) -> io::Error {
        let mut message = file.to_owned();
        if let Some(other) = other_file {
            message.push_str(" -> ");
            message.push_str(other);
        }
        if let Some(reason) = &reason {
            message.push_str(": ");
            message.push_str(reason);
        }
        io::Error::new(
            kind,
            NioFileSystemException {
                class_name,
                message,
                file: Some(file.to_owned()),
                other_file: other_file.map(str::to_owned),
                reason,
            },
        )
    }

    /// `new DirectoryNotEmptyException(file)`.
    pub fn directory_not_empty(file: &str) -> io::Error {
        Self::with_files(
            Self::DIRECTORY_NOT_EMPTY_EXCEPTION,
            file,
            None,
            None,
            io::ErrorKind::DirectoryNotEmpty,
        )
    }

    /// The exception for `e`, a failed system call on `file`:
    /// `AccessDeniedException` (EACCES), `NoSuchFileException` (ENOENT),
    /// `FileAlreadyExistsException` (EEXIST), with the file as the message; otherwise
    /// `FileSystemException` with `<file>: <strerror>` (ELOOP adds " or unable to access
    /// attributes of symbolic link").
    // Java (JDK): java.base/sun/nio/fs/UnixException.java:83 UnixException.translateToIOException
    // Java (JDK): java.base/java/nio/file/FileSystemException.java:118 FileSystemException.getMessage
    ///
    /// `UnixException.translateToIOException(file, null)` (`UnixException.asIOException(file)`).
    pub fn from_errno(file: &str, e: &io::Error) -> io::Error {
        Self::from_errno_with_other(file, None, e)
    }

    /// `UnixException.translateToIOException(file, other)`: as [`Self::from_errno`], with the
    /// other file of a two-file operation (a copy's transfer) in the message after " -> ".
    // Java (JDK): java.base/sun/nio/fs/UnixException.java:83 UnixException.translateToIOException
    pub fn from_errno_with_other(file: &str, other: Option<&str>, e: &io::Error) -> io::Error {
        let (class_name, reason) = match e.raw_os_error() {
            Some(libc::EACCES) => (Self::ACCESS_DENIED_EXCEPTION, None),
            Some(libc::ENOENT) => (Self::NO_SUCH_FILE_EXCEPTION, None),
            Some(libc::EEXIST) => (Self::FILE_ALREADY_EXISTS_EXCEPTION, None),
            Some(libc::ELOOP) => (
                Self::FILE_SYSTEM_EXCEPTION,
                Some(format!(
                    "{} or unable to access attributes of symbolic link",
                    strerror(e)
                )),
            ),
            _ => (Self::FILE_SYSTEM_EXCEPTION, Some(strerror(e))),
        };
        Self::with_files(class_name, file, other, reason, e.kind())
    }

    /// The `java.nio.file` exception carried by `e`, if any.
    pub fn get(e: &io::Error) -> Option<&NioFileSystemException> {
        e.get_ref()
            .and_then(|r| r.downcast_ref::<NioFileSystemException>())
    }

    /// The Java class of `e` if it is a `java.nio.file` exception.
    pub fn class_name(e: &io::Error) -> Option<&'static str> {
        Self::get(e).map(|n| n.class_name)
    }

    /// The Java class of this exception.
    pub fn java_class_name(&self) -> &'static str {
        self.class_name
    }

    /// `getFile()`.
    pub fn file(&self) -> Option<&str> {
        self.file.as_deref()
    }

    /// `getOtherFile()`.
    pub fn other_file(&self) -> Option<&str> {
        self.other_file.as_deref()
    }

    /// `getReason()`.
    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }
}

impl fmt::Display for NioFileSystemException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for NioFileSystemException {}

/// The channel `Files.newByteChannel` opens on a file of the default file system
/// (`sun.nio.ch.FileChannelImpl`). Closed when dropped.
///
/// PORT: the errors of its reads, writes, seeks and size queries are `IOException`s with the
/// `strerror` text as the message (`UnixFileDispatcherImpl`'s native calls).
// Java (JDK): java.base/sun/nio/ch/FileChannelImpl.java FileChannelImpl
struct FileChannel {
    file: fs::File,
}

/// `IOException(strerror)` of a failed system call of a channel.
// Java (JDK): java.base/unix/native/libnio/ch/UnixFileDispatcherImpl.c (JNU_ThrowIOExceptionWithLastError)
fn channel_error(e: io::Error) -> io::Error {
    io::Error::new(e.kind(), strerror(&e))
}

impl Read for FileChannel {
    // Java (JDK): java.base/sun/nio/ch/FileChannelImpl.java FileChannelImpl.read(ByteBuffer)
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        self.file.read(dst).map_err(channel_error)
    }
}

impl Write for FileChannel {
    // Java (JDK): java.base/sun/nio/ch/FileChannelImpl.java FileChannelImpl.write(ByteBuffer)
    fn write(&mut self, src: &[u8]) -> io::Result<usize> {
        self.file.write(src).map_err(channel_error)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl SeekableByteChannel for FileChannel {
    // Java (JDK): java.base/sun/nio/ch/FileChannelImpl.java FileChannelImpl.position()
    fn position(&mut self) -> io::Result<i64> {
        Ok(self.file.stream_position().map_err(channel_error)? as i64)
    }

    // Java (JDK): java.base/sun/nio/ch/FileChannelImpl.java:460 FileChannelImpl.position(long)
    fn set_position(&mut self, new_position: i64) -> io::Result<()> {
        if new_position < 0 {
            panic!("IllegalArgumentException");
        }
        self.file
            .seek(SeekFrom::Start(new_position as u64))
            .map_err(channel_error)?;
        Ok(())
    }

    // Java (JDK): java.base/sun/nio/ch/FileChannelImpl.java FileChannelImpl.size
    fn size(&mut self) -> io::Result<i64> {
        Ok(self.file.metadata().map_err(channel_error)?.len() as i64)
    }

    // Java (JDK): java.base/sun/nio/ch/FileChannelImpl.java:551 FileChannelImpl.truncate
    fn truncate(&mut self, new_size: i64) -> io::Result<()> {
        if new_size < 0 {
            panic!("IllegalArgumentException: Negative size");
        }
        // the file's length now
        let size = self.size()?;
        // the read/write offset now
        let mut p = self.position()?;
        // Shrink only; a larger size leaves the file as it is.
        if new_size < size {
            self.file.set_len(new_size as u64).map_err(channel_error)?;
        }
        // Clamp the position to the new end.
        if p > new_size {
            p = new_size;
        }
        self.set_position(p)
    }
}

/// `NativePosixFiles.getxattr` / `lgetxattr` (`getxattr_common` with a 4096-byte buffer):
/// `Ok(None)` when the attribute does not exist (ENODATA); the raw OS error otherwise.
// Java: (native) src/main/native/unix_jni.cc getxattr_common
// Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:223 NativePosixFiles.getxattr
// Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:235 NativePosixFiles.lgetxattr
fn native_getxattr(path: &str, name: &str, follow_symlinks: bool) -> io::Result<Option<Vec<u8>>> {
    let invalid = || io::Error::from_raw_os_error(libc::EINVAL);
    let c_path = std::ffi::CString::new(jni_path(path).as_bytes()).map_err(|_| invalid())?;
    let c_name = std::ffi::CString::new(jni_path(name).as_bytes()).map_err(|_| invalid())?;
    let mut value = [0u8; 4096];
    loop {
        // SAFETY: both strings are NUL-terminated and `value` is a writable buffer of the given
        // length.
        let size = unsafe {
            if follow_symlinks {
                libc::getxattr(
                    c_path.as_ptr(),
                    c_name.as_ptr(),
                    value.as_mut_ptr().cast(),
                    value.len(),
                )
            } else {
                libc::lgetxattr(
                    c_path.as_ptr(),
                    c_name.as_ptr(),
                    value.as_mut_ptr().cast(),
                    value.len(),
                )
            }
        };
        if size >= 0 {
            return Ok(Some(value[..size as usize].to_vec()));
        }
        let e = io::Error::last_os_error();
        match e.raw_os_error() {
            // RESTARTABLE
            Some(libc::EINTR) => continue,
            // portable_getxattr: attr_not_found = (errno == ENODATA)
            Some(libc::ENODATA) => return Ok(None),
            _ => return Err(e),
        }
    }
}

/// `NativePosixFiles.mkfifo`: creates the FIFO special file `path` with `mode` (less the umask),
/// retrying on EINTR. Only the tests call it (`@VisibleForTesting`), so it exists with the
/// `testing` feature.
///
/// The native side copies the path into a NUL-terminated buffer (`JStringLatin1Holder`), so the
/// system call and the error message see the path up to its first NUL.
// Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:206 NativePosixFiles.mkfifo
// Java: (native) src/main/native/unix_jni.cc:673 Java_com_google_devtools_build_lib_unix_NativePosixFiles_mkfifo
#[cfg(any(test, feature = "testing"))]
pub fn mkfifo(path: &str, mode: i32) -> io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let os_path = jni_path(path);
    let bytes = os_path.as_bytes();
    let bytes = &bytes[..bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len())];
    let path_chars: String = bytes.iter().map(|&b| b as char).collect();
    let c_path = std::ffi::CString::new(bytes).expect("the path was cut at its first NUL");
    loop {
        // SAFETY: `c_path` is a NUL-terminated string.
        if unsafe { libc::mkfifo(c_path.as_ptr(), mode as libc::mode_t) } == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        match e.raw_os_error() {
            // RESTARTABLE
            Some(libc::EINTR) => continue,
            // POST_EXCEPTION_FROM_ERRNO(env, errno, path_chars)
            _ => return Err(native_error(jni_line::MKFIFO, &path_chars, e)),
        }
    }
}

/// The real Unix file system (Java `UnixFileSystem`).
// Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:43 UnixFileSystem
#[derive(Debug)]
pub struct UnixFileSystem {
    digest_function: DigestHashFunction,
    /// `hashAttributeName` (`--unix_digest_hash_attribute_name`; empty: none).
    hash_attribute_name: String,
}

impl UnixFileSystem {
    /// Creates a Unix file system with the given digest function (no hash xattr).
    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:48 UnixFileSystem.<init>
    pub fn new(digest_function: DigestHashFunction) -> UnixFileSystem {
        UnixFileSystem::with_hash_attribute_name(digest_function, String::new())
    }

    /// `new UnixFileSystem(hashFunction, hashAttributeName)`: the digest of a file may come from
    /// its extended attribute `hash_attribute_name` (see [`FileSystem::get_fast_digest`]).
    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:48 UnixFileSystem.<init>
    pub fn with_hash_attribute_name(
        digest_function: DigestHashFunction,
        hash_attribute_name: String,
    ) -> UnixFileSystem {
        UnixFileSystem {
            digest_function,
            hash_attribute_name,
        }
    }

    /// Creates a new instance behind a shared [`FileSystemRef`]. Each call yields a distinct file
    /// system identity.
    pub fn create(digest_function: DigestHashFunction) -> FileSystemRef {
        Arc::new(UnixFileSystem::new(digest_function))
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:200 UnixFileSystem.modifyPermissionBits
    fn modify_permission_bits(
        &self,
        path: &PathFragment,
        permission_bits: u32,
        add: bool,
    ) -> io::Result<()> {
        let old_mode = self.stat(path, true)?.get_permissions();
        let new_mode = if add {
            old_mode | permission_bits
        } else {
            old_mode & !permission_bits
        };
        self.chmod(path, new_mode)
    }
}

impl UnixFileSystem {
    /// The body of `getOutputStream`: opens the file as a `PatchedFileOutputStream`, profiled
    /// unless `internal`.
    // Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:104 DiskBackedFileSystem.getOutputStream
    fn open_output_stream(
        &self,
        path: &PathFragment,
        append: bool,
        internal: bool,
    ) -> io::Result<UnixOutputStream> {
        let name = path.get_path_string();
        let profiler = Profiler::instance();
        let profile_open =
            !internal && profiler.is_active() && profiler.is_profiling(ProfilerTask::VFS_OPEN);
        let profile_write =
            !internal && profiler.is_active() && profiler.is_profiling(ProfilerTask::VFS_WRITE);
        let start_time = Profiler::nano_time_maybe();
        // new PatchedFileOutputStream(getIoFile(path), append): the open of
        // `new FileOutputStream(file, append)`.
        let f = open_file_output_stream(name, append).map_err(fix_up_stream_open_error);
        // finally: profiler.logSimpleTask(startTime, ProfilerTask.VFS_OPEN, path.getPathString())
        if profile_open {
            profiler.log_simple_task(start_time, ProfilerTask::VFS_OPEN, name);
        }
        let f = f?;
        Ok(if profile_write {
            UnixOutputStream::Profiled(ProfiledPatchedFileOutputStream {
                file: f,
                name: name.to_string(),
            })
        } else {
            UnixOutputStream::Plain(f)
        })
    }
}

impl FileSystem for UnixFileSystem {
    // Java: com/google/devtools/build/lib/vfs/FileSystem.java:71 FileSystem.getDigestFunction
    fn get_digest_function(&self) -> DigestHashFunction {
        self.digest_function
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:372 UnixFileSystem.getxattr
    fn getxattr(
        &self,
        path: &PathFragment,
        name: &str,
        follow_symlinks: bool,
    ) -> io::Result<Option<Vec<u8>>> {
        let path_name = path.get_path_string();
        let start_time = blaze_util::profiler::profiler::Profiler::nano_time_maybe();
        let result = native_getxattr(path_name, name, follow_symlinks);
        blaze_util::profiler::profiler::Profiler::instance().log_simple_task(
            start_time,
            blaze_util::profiler::profiler_task::ProfilerTask::VFS_XATTR,
            path_name,
        );
        match result {
            // getxattr() syscall is not supported by the underlying filesystem (it returned
            // ENOTSUP). Per method contract, treat this as ENODATA.
            Err(e) if e.raw_os_error() == Some(libc::ENOTSUP) => Ok(None),
            Err(e) => Err(native_error(jni_line::GETXATTR_COMMON, path_name, e)),
            Ok(value) => Ok(value),
        }
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:393 UnixFileSystem.getFastDigest
    fn get_fast_digest(&self, path: &PathFragment) -> io::Result<Option<Vec<u8>>> {
        // Attempt to obtain the digest from an extended attribute attached to the file. This is
        // much faster than reading and digesting the file's contents on the fly, especially for
        // large files.
        if self.hash_attribute_name.is_empty() {
            return Ok(None);
        }
        self.getxattr(path, &self.hash_attribute_name, true)
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:400 UnixFileSystem.getDigest
    fn get_digest(&self, path: &PathFragment) -> io::Result<Vec<u8>> {
        let name = path.get_path_string();
        let start_time = blaze_util::profiler::profiler::Profiler::nano_time_maybe();
        // super.getDigest(path)
        // Java: com/google/devtools/build/lib/vfs/FileSystem.java:367 FileSystem.getDigest
        let result = self
            .get_input_stream(path)
            .and_then(|mut input| self.get_digest_function().hash_reader(&mut input));
        blaze_util::profiler::profiler::Profiler::instance().log_simple_task(
            start_time,
            blaze_util::profiler::profiler_task::ProfilerTask::VFS_MD5,
            name,
        );
        result
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:238 UnixFileSystem.supportsModifications
    fn supports_modifications(&self, _path: &PathFragment) -> bool {
        true
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:243 UnixFileSystem.supportsSymbolicLinksNatively
    fn supports_symbolic_links_natively(&self, _path: &PathFragment) -> bool {
        true
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:248 UnixFileSystem.supportsHardLinksNatively
    fn supports_hard_links_natively(&self, _path: &PathFragment) -> bool {
        true
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:253 UnixFileSystem.mayBeCaseOrNormalizationInsensitive
    fn may_be_case_or_normalization_insensitive(&self) -> bool {
        // OS.getCurrent() == OS.DARWIN; Blaze is Linux-only.
        false
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:258 UnixFileSystem.createDirectory
    // Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:145 NativePosixFiles.mkdir
    fn create_directory(&self, path: &PathFragment) -> io::Result<bool> {
        match fs::DirBuilder::new()
            .mode(0o777)
            .create(jni_path(path.get_path_string()))
        {
            Ok(()) => return Ok(true), // successfully created
            Err(e) if e.raw_os_error() == Some(EEXIST) => {}
            Err(e) => return Err(native_error(jni_line::MKDIR, path.get_path_string(), e)),
        }
        if self.is_directory(path, false) {
            Ok(false) // directory already existed
        } else {
            Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{}{}", path, ERR_FILE_EXISTS),
            ))
        }
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:280 UnixFileSystem.createDirectoryAndParents
    fn create_directory_and_parents(&self, path: &PathFragment) -> io::Result<()> {
        let mut dirs_to_create = Vec::new();
        let mut dir = Some(path.clone());
        while let Some(d) = dir {
            if let Some(stat) = self.stat_if_found(&d, true)? {
                if stat.is_directory() {
                    break;
                } else {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        format!("{}{}", path, ERR_FILE_EXISTS),
                    ));
                }
            }
            dir = d.get_parent_directory();
            dirs_to_create.push(d);
        }
        while let Some(d) = dirs_to_create.pop() {
            let _ = self.create_directory(&d)?;
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:338 UnixFileSystem.getFileSize
    fn get_file_size(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<i64> {
        Ok(self.stat(path, follow_symlinks)?.get_size())
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:343 UnixFileSystem.delete
    // Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:196 NativePosixFiles.remove
    fn delete(&self, path: &PathFragment) -> io::Result<bool> {
        // remove(3): unlink, or rmdir for directories.
        let name = path.get_path_string();
        let result = match fs::remove_file(jni_path(name)) {
            Err(e) if e.raw_os_error() == Some(EISDIR) => fs::remove_dir(os(name)),
            r => r,
        };
        match result {
            Ok(()) => Ok(true),
            Err(e) if is_not_found(&e) => Ok(false),
            Err(e) => Err(native_error(jni_line::REMOVE, name, e)),
        }
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:422 UnixFileSystem.deleteTreesBelow
    fn delete_trees_below(&self, dir: &PathFragment) -> io::Result<()> {
        if self.is_directory(dir, false) {
            let start_time = Profiler::nano_time_maybe();
            let result = crate::delete_trees_below::delete_trees_below(dir.get_path_string());
            // finally: profiler.logSimpleTask(startTime, ProfilerTask.VFS_DELETE, dir.toString())
            Profiler::instance().log_simple_task(
                start_time,
                ProfilerTask::VFS_DELETE,
                dir.get_path_string(),
            );
            result?;
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:356 UnixFileSystem.getLastModifiedTime
    fn get_last_modified_time(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<i64> {
        Ok(self.stat(path, follow_symlinks)?.get_last_modified_time())
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:361 UnixFileSystem.setLastModifiedTime
    // Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:131 NativePosixFiles.utimensat
    fn set_last_modified_time(&self, path: &PathFragment, new_time: i64) -> io::Result<()> {
        // NativePosixFiles.utimensat(path, now, millis): utimensat(AT_FDCWD, path, {t, t}, 0),
        // following symlinks; `now` is UTIME_NOW (the kernel's clock, and only write access is
        // needed, not ownership).
        // Java: (native) src/main/native/unix_jni.cc Java_com_google_devtools_build_lib_unix_NativePosixFiles_utimensat
        let name = path.get_path_string();
        let c_name = std::ffi::CString::new(jni_path(name).as_bytes()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{name} (Invalid argument)"),
            )
        })?;
        let t = if new_time == NOW_SENTINEL_TIME {
            libc::timespec {
                tv_sec: 0,
                tv_nsec: libc::UTIME_NOW,
            }
        } else {
            libc::timespec {
                tv_sec: new_time.div_euclid(1000) as libc::time_t,
                tv_nsec: (new_time.rem_euclid(1000) * 1_000_000) as libc::c_long,
            }
        };
        let times = [t, t];
        // SAFETY: `c_name` is a NUL-terminated string and `times` two valid timespecs, both
        // alive for the call.
        let rc = unsafe { libc::utimensat(libc::AT_FDCWD, c_name.as_ptr(), times.as_ptr(), 0) };
        if rc != 0 {
            return Err(native_error(
                jni_line::UTIMENSAT,
                name,
                io::Error::last_os_error(),
            ));
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:118 UnixFileSystem.stat
    // Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:92 NativePosixFiles.stat
    // Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:104 NativePosixFiles.stat
    // Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:106 NativePosixFiles.lstat
    // Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:118 NativePosixFiles.lstat
    /// A plain stat: no file here is remote.
    fn stat_metadata(
        &self,
        _path: &PathFragment,
        _follow_symlinks: bool,
    ) -> io::Result<Option<std::sync::Arc<dyn crate::StatMetadata>>> {
        Ok(None)
    }
    // PORT: skipped (rust-idiom): the trait's stat_nullable calls this stat (one VFS_STAT task) and maps every error to None, as StatErrorHandling.NEVER_THROW does: UnixFileSystem.statNullable
    fn stat(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<FileStatus> {
        let name = path.get_path_string();
        let start_time = Profiler::nano_time_maybe();
        let m = if follow_symlinks {
            fs::metadata(jni_path(name))
        } else {
            fs::symlink_metadata(jni_path(name))
        };
        // finally: profiler.logSimpleTask(startTime, ProfilerTask.VFS_STAT, name)
        Profiler::instance().log_simple_task(start_time, ProfilerTask::VFS_STAT, name);
        m.map(|m| FileStatus::from_metadata(&m))
            .map_err(|e| native_error(jni_line::STAT_COMMON, name, e))
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:164 UnixFileSystem.statIfFound
    fn stat_if_found(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<Option<FileStatus>> {
        match self.stat(path, follow_symlinks) {
            Ok(s) => Ok(Some(s)),
            Err(e) if is_not_found(&e) => Ok(None),
            Err(e) => Err(e),
        }
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:71 UnixFileSystem.resolveOneLink
    fn resolve_one_link(&self, path: &PathFragment) -> io::Result<Option<PathFragment>> {
        if self.stat(path, false)?.is_symbolic_link() {
            Ok(Some(self.read_symbolic_link(path)?))
        } else {
            Ok(None)
        }
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:299 UnixFileSystem.createSymbolicLink
    // Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:61 NativePosixFiles.symlink
    fn create_symbolic_link(
        &self,
        link_path: &PathFragment,
        target_fragment: &PathFragment,
    ) -> io::Result<()> {
        std::os::unix::fs::symlink(
            jni_path(target_fragment.get_safe_path_string()),
            jni_path(link_path.get_path_string()),
        )
        .map_err(|e| native_error(jni_line::LINK_COMMON, link_path.get_path_string(), e))
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:311 UnixFileSystem.readSymbolicLink
    // Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:42 NativePosixFiles.readlink
    fn read_symbolic_link(&self, path: &PathFragment) -> io::Result<PathFragment> {
        let name = path.get_path_string();
        match fs::read_link(jni_path(name)) {
            Ok(target) => Ok(PathFragment::create(&from_os(target.as_os_str()))),
            Err(e) if e.raw_os_error() == Some(EINVAL) => {
                Err(NotASymlinkException::new_error(path))
            }
            Err(e) => Err(native_error(jni_line::READLINK, name, e)),
        }
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:154 UnixFileSystem.exists
    fn exists(&self, path: &PathFragment, follow_symlinks: bool) -> bool {
        self.stat_nullable(path, follow_symlinks).is_some()
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:54 UnixFileSystem.getDirectoryEntries
    fn get_directory_entries(&self, path: &PathFragment) -> io::Result<Vec<String>> {
        let name = path.get_path_string();
        let start_time = Profiler::nano_time_maybe();
        let result = (|| {
            let mut result = Vec::new();
            for entry in fs::read_dir(jni_path(name))
                .map_err(|e| native_error(jni_line::READDIR_OPENDIR, name, e))?
            {
                let entry = entry.map_err(|e| native_error(jni_line::READDIR_READDIR, name, e))?;
                result.push(from_os(&entry.file_name()));
            }
            Ok(result)
        })();
        // finally: profiler.logSimpleTask(startTime, ProfilerTask.VFS_DIR, name)
        Profiler::instance().log_simple_task(start_time, ProfilerTask::VFS_DIR, name);
        result
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:88 UnixFileSystem.readdir
    fn readdir(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<Vec<Dirent>> {
        let name = path.get_path_string();
        let start_time = Profiler::nano_time_maybe();
        let result = self.readdir_unprofiled(path, follow_symlinks);
        // finally: profiler.logSimpleTask(startTime, ProfilerTask.VFS_DIR, name)
        Profiler::instance().log_simple_task(start_time, ProfilerTask::VFS_DIR, name);
        result
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:179 UnixFileSystem.isReadable
    fn is_readable(&self, path: &PathFragment) -> io::Result<bool> {
        Ok((self.stat(path, true)?.get_permissions() & 0o400) != 0)
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:213 UnixFileSystem.setReadable
    fn set_readable(&self, path: &PathFragment, readable: bool) -> io::Result<()> {
        self.modify_permission_bits(path, 0o400, readable)
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:184 UnixFileSystem.isWritable
    fn is_writable(&self, path: &PathFragment) -> io::Result<bool> {
        Ok((self.stat(path, true)?.get_permissions() & 0o200) != 0)
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:218 UnixFileSystem.setWritable
    fn set_writable(&self, path: &PathFragment, writable: bool) -> io::Result<()> {
        self.modify_permission_bits(path, 0o200, writable)
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:189 UnixFileSystem.isExecutable
    fn is_executable(&self, path: &PathFragment) -> io::Result<bool> {
        Ok((self.stat(path, true)?.get_permissions() & 0o100) != 0)
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:223 UnixFileSystem.setExecutable
    fn set_executable(&self, path: &PathFragment, executable: bool) -> io::Result<()> {
        self.modify_permission_bits(path, 0o111, executable)
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:228 UnixFileSystem.chmod
    // Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:52 NativePosixFiles.chmod
    fn chmod(&self, path: &PathFragment, mode: u32) -> io::Result<()> {
        let name = path.get_path_string();
        fs::set_permissions(jni_path(name), fs::Permissions::from_mode(mode))
            .map_err(|e| native_error(jni_line::CHMOD, name, e))
    }

    // Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:64 DiskBackedFileSystem.getInputStream
    fn get_input_stream(&self, path: &PathFragment) -> io::Result<Box<dyn Read + Send>> {
        let name = path.get_path_string();
        let profiler = Profiler::instance();
        let profile_open = profiler.is_active() && profiler.is_profiling(ProfilerTask::VFS_OPEN);
        let profile_read = profiler.is_active() && profiler.is_profiling(ProfilerTask::VFS_READ);
        let start_time = Profiler::nano_time_maybe();
        // new PatchedFileInputStream(getIoFile(path)): the open of `new FileInputStream(file)`.
        let f = open_file_input_stream(name).map_err(fix_up_stream_open_error);
        // finally: profiler.logSimpleTask(startTime, ProfilerTask.VFS_OPEN, path.getPathString())
        if profile_open {
            profiler.log_simple_task(start_time, ProfilerTask::VFS_OPEN, name);
        }
        let f = f?;
        // PORT: the stream that is not profiled is buffered (callers read it in small pieces);
        // the profiled one is not, so that each read is one VFS_READ task, as each read of Java's
        // FileInputStream is.
        Ok(if profile_read {
            Box::new(ProfiledPatchedFileInputStream {
                file: f,
                name: name.to_string(),
            })
        } else {
            Box::new(io::BufReader::new(f))
        })
    }

    // Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:90 DiskBackedFileSystem.getOutputStream
    fn get_output_stream(
        &self,
        path: &PathFragment,
        append: bool,
        internal: bool,
    ) -> io::Result<Box<dyn Write + Send>> {
        Ok(match self.open_output_stream(path, append, internal)? {
            UnixOutputStream::Plain(f) => Box::new(f),
            UnixOutputStream::Profiled(p) => Box::new(p),
        })
    }

    // Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:104 DiskBackedFileSystem.getOutputStream
    fn get_output_stream_for_close(
        &self,
        path: &PathFragment,
        append: bool,
        internal: bool,
    ) -> io::Result<Box<dyn OutputStream>> {
        Ok(Box::new(self.open_output_stream(path, append, internal)?))
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:436 UnixFileSystem.getIoFile
    fn get_io_file(&self, path: &PathFragment) -> Option<std::path::PathBuf> {
        // new File(StringEncoding.internalToPlatform(path.getPathString()))
        Some(std::path::PathBuf::from(
            os(path.get_path_string()).into_owned(),
        ))
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:441 UnixFileSystem.getNioPath
    fn get_nio_path(&self, path: &PathFragment) -> Option<std::path::PathBuf> {
        let name = path.get_path_string();
        // java.nio.file.Path.of(StringEncoding.internalToPlatform(path.getPathString())): a NUL
        // in the path is an InvalidPathException (unchecked).
        // Java (JDK): java.base/sun/nio/fs/UnixPath.java UnixPath.normalizeAndCheck
        if name.contains('\0') {
            panic!("java.nio.file.InvalidPathException: Nul character not allowed: {name}");
        }
        Some(std::path::PathBuf::from(os(name).into_owned()))
    }

    // Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:119 DiskBackedFileSystem.createReadWriteByteChannel
    fn create_read_write_byte_channel(
        &self,
        path: &PathFragment,
    ) -> io::Result<Box<dyn SeekableByteChannel>> {
        let name = path.get_path_string();
        // checkNotNull(getNioPath(path), "getNioPath() must not be null")
        let nio_path = self
            .get_nio_path(path)
            .expect("getNioPath() must not be null");
        let profiler = Profiler::instance();
        let profile_open = profiler.is_active() && profiler.is_profiling(ProfilerTask::VFS_OPEN);
        let start_time = Profiler::nano_time_maybe();
        // Files.newByteChannel(nioPath, READ_WRITE_BYTE_CHANNEL_OPEN_OPTIONS): open(2) with
        // O_RDWR | O_CREAT | O_TRUNC and mode 0666.
        // Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:44 DiskBackedFileSystem.READ_WRITE_BYTE_CHANNEL_OPEN_OPTIONS
        let f = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o666)
            .open(nio_path)
            .map_err(|e| NioFileSystemException::from_errno(name, &e));
        // finally: profiler.logSimpleTask(startTime, ProfilerTask.VFS_OPEN, path.toString())
        if profile_open {
            profiler.log_simple_task(start_time, ProfilerTask::VFS_OPEN, name);
        }
        Ok(Box::new(FileChannel { file: f? }))
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:328 UnixFileSystem.renameTo
    // Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:187 NativePosixFiles.rename
    fn rename_to(&self, source_path: &PathFragment, target_path: &PathFragment) -> io::Result<()> {
        fs::rename(
            jni_path(source_path.get_path_string()),
            jni_path(target_path.get_path_string()),
        )
        .map_err(|e| {
            native_error(
                jni_line::RENAME,
                &format!(
                    "{} -> {}",
                    source_path.get_path_string(),
                    target_path.get_path_string()
                ),
                e,
            )
        })
    }

    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:411 UnixFileSystem.createFSDependentHardLink
    // Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:70 NativePosixFiles.link
    fn create_fs_dependent_hard_link(
        &self,
        link_path: &PathFragment,
        original_path: &PathFragment,
    ) -> io::Result<()> {
        // link_common in unix_jni.cc reports the new path.
        fs::hard_link(
            jni_path(original_path.get_path_string()),
            jni_path(link_path.get_path_string()),
        )
        .map_err(|e| native_error(jni_line::LINK_COMMON, link_path.get_path_string(), e))
    }
}

impl UnixFileSystem {
    /// The body of `readdir`, without its `VFS_DIR` profiler event.
    // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:88 UnixFileSystem.readdir
    // Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:155 NativePosixFiles.readdir
    fn readdir_unprofiled(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<Vec<Dirent>> {
        let name = path.get_path_string();
        let mut result = Vec::new();
        for entry in fs::read_dir(jni_path(name))
            .map_err(|e| native_error(jni_line::READDIR_OPENDIR, name, e))?
        {
            let entry = entry.map_err(|e| native_error(jni_line::READDIR_READDIR, name, e))?;
            // PORT: Java takes the type from the entry's d_type; std looks a DT_UNKNOWN entry up
            // with lstat, whose error is reported as readdir's.
            let file_type = entry
                .file_type()
                .map_err(|e| native_error(jni_line::READDIR_READDIR, name, e))?;
            let child = from_os(&entry.file_name());
            // std resolves an unknown d_type with lstat, so "UNKNOWN" here means special file.
            let native_type = if file_type.is_file() {
                DirentType::File
            } else if file_type.is_dir() {
                DirentType::Directory
            } else if file_type.is_symlink() {
                DirentType::Symlink
            } else {
                DirentType::Unknown
            };
            let t = if native_type == DirentType::Unknown
                || (follow_symlinks && native_type == DirentType::Symlink)
            {
                // NativePosixFiles.stat/lstat, not this.stat: no VFS_STAT event of its own.
                match self.stat_if_found_unprofiled(&path.get_relative_str(&child), follow_symlinks)
                {
                    Ok(Some(stat)) => stat.get_dirent_type(),
                    Ok(None) => DirentType::Unknown,
                    Err(e) if FileSymlinkLoopException::is(&e) => DirentType::Unknown,
                    Err(e) => return Err(e),
                }
            } else {
                native_type
            };
            result.push(Dirent::new(child, t));
        }
        Ok(result)
    }

    /// `NativePosixFiles.stat`/`lstat` with `THROW_UNLESS_NOT_FOUND` (no profiler event).
    // Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:87 NativePosixFiles.StatErrorHandling.getCode
    // Java: com/google/devtools/build/lib/unix/NativePosixFiles.java:83 NativePosixFiles.StatErrorHandling.StatErrorHandling
    fn stat_if_found_unprofiled(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<Option<FileStatus>> {
        let name = path.get_path_string();
        let m = if follow_symlinks {
            fs::metadata(jni_path(name))
        } else {
            fs::symlink_metadata(jni_path(name))
        };
        match m {
            Ok(m) => Ok(Some(FileStatus::from_metadata(&m))),
            Err(e) => {
                let e = native_error(jni_line::STAT_COMMON, name, e);
                if is_not_found(&e) { Ok(None) } else { Err(e) }
            }
        }
    }
}

// PORT: skipped (rust-idiom): a JDK 25 work-around (FileChannel close-on-interrupt of FileInputStream and FileOutputStream); a Rust file has no channel that an interrupt closes: DiskBackedFileSystem.PatchedFileInputStream.getChannel, DiskBackedFileSystem.PatchedFileOutputStream.getChannel
// PORT: skipped (rust-idiom): the plain streams are std's File (the patch above is all they add): DiskBackedFileSystem.PatchedFileInputStream.<init>, DiskBackedFileSystem.PatchedFileOutputStream.<init>
// PORT: skipped (rust-idiom): abstract declarations; UnixFileSystem::get_io_file and get_nio_path implement them: DiskBackedFileSystem.getIoFile, DiskBackedFileSystem.getNioPath
// PORT: skipped (rust-idiom): an abstract class's constructor (UnixFileSystem::create takes the digest function): DiskBackedFileSystem.<init>

/// A file input stream that adds profile traces (`VFS_READ`, with the path) around reads.
// Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:206 DiskBackedFileSystem.ProfiledPatchedFileInputStream
// Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:209 DiskBackedFileSystem.ProfiledPatchedFileInputStream.<init>
struct ProfiledPatchedFileInputStream {
    file: fs::File,
    name: String,
}

impl Read for ProfiledPatchedFileInputStream {
    // `read()` and `read(byte[])` are `read(byte[], int, int)` here.
    // Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:214 DiskBackedFileSystem.ProfiledPatchedFileInputStream.read
    // Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:224 DiskBackedFileSystem.ProfiledPatchedFileInputStream.read
    // Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:229 DiskBackedFileSystem.ProfiledPatchedFileInputStream.read
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let start_time = Profiler::nano_time_maybe();
        let result = self.file.read(buf);
        // finally
        Profiler::instance().log_simple_task(start_time, ProfilerTask::VFS_READ, &self.name);
        result
    }
}

/// A file output stream that adds profile traces (`VFS_WRITE`, with the path) around writes.
// Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:272 DiskBackedFileSystem.ProfiledPatchedFileOutputStream
// Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:275 DiskBackedFileSystem.ProfiledPatchedFileOutputStream.<init>
struct ProfiledPatchedFileOutputStream {
    file: fs::File,
    name: String,
}

impl Write for ProfiledPatchedFileOutputStream {
    // Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:296 DiskBackedFileSystem.ProfiledPatchedFileOutputStream.write
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let start_time = Profiler::nano_time_maybe();
        let result = self.file.write(buf);
        // finally
        Profiler::instance().log_simple_task(start_time, ProfilerTask::VFS_WRITE, &self.name);
        result
    }

    /// Java's `write(byte[], int, int)` writes every byte in one call: one task.
    // Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:281 DiskBackedFileSystem.ProfiledPatchedFileOutputStream.write
    // Java: com/google/devtools/build/lib/vfs/DiskBackedFileSystem.java:291 DiskBackedFileSystem.ProfiledPatchedFileOutputStream.write
    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        let start_time = Profiler::nano_time_maybe();
        let result = self.file.write_all(buf);
        // finally
        Profiler::instance().log_simple_task(start_time, ProfilerTask::VFS_WRITE, &self.name);
        result
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// The stream `getOutputStream` returns: a `PatchedFileOutputStream` (here the file itself) or,
/// when writes are profiled, a `ProfiledPatchedFileOutputStream`.
enum UnixOutputStream {
    Plain(fs::File),
    Profiled(ProfiledPatchedFileOutputStream),
}

impl Write for UnixOutputStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            UnixOutputStream::Plain(f) => f.write(buf),
            UnixOutputStream::Profiled(p) => p.write(buf),
        }
    }

    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        match self {
            UnixOutputStream::Plain(f) => f.write_all(buf),
            UnixOutputStream::Profiled(p) => p.write_all(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            UnixOutputStream::Plain(f) => f.flush(),
            UnixOutputStream::Profiled(p) => p.flush(),
        }
    }
}

impl OutputStream for UnixOutputStream {
    /// `FileOutputStream.close()`: closes the file descriptor; a failed close(2) other than
    /// `EINTR` is an `IOException` with the OS error text.
    // Java (JDK): java.base/unix/native/libjava/io_util_md.c fileDescriptorClose
    fn close(self: Box<Self>) -> io::Result<()> {
        use std::os::fd::IntoRawFd;
        let file = match *self {
            UnixOutputStream::Plain(f) => f,
            UnixOutputStream::Profiled(p) => p.file,
        };
        let fd = file.into_raw_fd();
        // SAFETY: `fd` was just released by the `File`, which owned it; nothing else closes it.
        if unsafe { libc::close(fd) } == -1 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::EINTR) {
                return Err(e);
            }
        }
        Ok(())
    }
}
