//! `java.io.IOException` and the `lib/io` exceptions that the file functions throw through
//! Skyframe.
//!
//! Java catches these by class (`getValueOrThrow(key, IOException.class)` and then `catch
//! (FileSymlinkException e)` before `catch (IOException e)`). Skyframe here matches a dependency
//! error by its exact Rust type, so every IOException subclass is one type, [`IOException`], and
//! [`IOExceptionKind`] says which Java class it is. Callers `match` on the kind in the order of
//! Java's catch clauses.
//!
//! Java: java/io/IOException, com/google/devtools/build/lib/io/{FileSymlinkException,
//! FileSymlinkCycleException, FileSymlinkInfiniteExpansionException,
//! InconsistentFilesystemException}.java.

use std::fmt;

use blaze_vfs::java_exception_class::{IO_EXCEPTION, vfs_exception_class_name};
use blaze_vfs::{DetailedIOException, RootedPath};

/// `DetailedIOException`'s class.
// Java: com/google/devtools/build/lib/vfs/DetailedIOException.java:27 DetailedIOException
const DETAILED_IO_EXCEPTION: &str = "com.google.devtools.build.lib.vfs.DetailedIOException";

/// Which Java `IOException` class an [`IOException`] stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IOExceptionKind {
    /// `java.io.IOException` itself, or an OS error of the file system layer; the Java class of
    /// the latter (`FileNotFoundException`, `FileAccessException`, ...) is
    /// [`IOException::java_class_name`].
    Plain,
    /// `InconsistentFilesystemException`.
    InconsistentFilesystem,
    // Java: com/google/devtools/build/lib/io/FileSymlinkException.java:20 FileSymlinkException.<init>
    // Java: com/google/devtools/build/lib/io/FileSymlinkCycleException.java:42 FileSymlinkCycleException.getPathToCycle
    // Java: com/google/devtools/build/lib/io/FileSymlinkCycleException.java:50 FileSymlinkCycleException.getCycle
    /// `FileSymlinkCycleException` (a `FileSymlinkException`).
    FileSymlinkCycle {
        path_to_cycle: Vec<RootedPath>,
        cycle: Vec<RootedPath>,
    },
    // Java: com/google/devtools/build/lib/io/FileSymlinkInfiniteExpansionException.java:42 FileSymlinkInfiniteExpansionException.getPathToChain
    // Java: com/google/devtools/build/lib/io/FileSymlinkInfiniteExpansionException.java:51 FileSymlinkInfiniteExpansionException.getChain
    /// `FileSymlinkInfiniteExpansionException` (a `FileSymlinkException`).
    FileSymlinkInfiniteExpansion {
        path_to_chain: Vec<RootedPath>,
        chain: Vec<RootedPath>,
    },
    /// `DetailedIOException` (vfs), thrown by a file system with its own failure detail.
    Detailed(DetailedIOException),
}

/// A Java `IOException` (or subclass, see [`IOExceptionKind`]). `Display` is `getMessage()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IOException {
    kind: IOExceptionKind,
    /// `getClass().getName()`.
    class_name: &'static str,
    message: String,
}

impl IOException {
    /// `new IOException(message)`.
    pub fn new(message: impl Into<String>) -> IOException {
        IOException {
            kind: IOExceptionKind::Plain,
            class_name: IO_EXCEPTION,
            message: message.into(),
        }
    }

    /// An `IOException` thrown by the file system layer: a `DetailedIOException` keeps its class,
    /// and an OS error gets the class the native layer picks from its `errno`.
    // Java: (native) src/main/native/unix_jni.cc:81 PostException
    pub fn from_io(e: &std::io::Error) -> IOException {
        match DetailedIOException::find(e) {
            Some(detailed) => IOException {
                kind: IOExceptionKind::Detailed(detailed.clone()),
                class_name: DETAILED_IO_EXCEPTION,
                message: detailed.get_message().to_owned(),
            },
            None => IOException {
                kind: IOExceptionKind::Plain,
                class_name: vfs_exception_class_name(e),
                message: e.to_string(),
            },
        }
    }

    /// `getClass().getName()`.
    pub fn java_class_name(&self) -> &'static str {
        self.class_name
    }

    /// `e instanceof DetailedIOException ? (DetailedIOException) e : null`.
    pub fn as_detailed(&self) -> Option<&DetailedIOException> {
        match &self.kind {
            IOExceptionKind::Detailed(detailed) => Some(detailed),
            _ => None,
        }
    }

    /// Used to indicate a filesystem inconsistency, e.g. file 'a/b' exists but directory 'a'
    /// doesn't exist. This generally means the result of the build is undefined but we shouldn't
    /// crash hard.
    // Java: com/google/devtools/build/lib/io/InconsistentFilesystemException.java:24 InconsistentFilesystemException.<init>
    pub fn inconsistent_filesystem(inconsistency_message: impl fmt::Display) -> IOException {
        IOException {
            kind: IOExceptionKind::InconsistentFilesystem,
            class_name: "com.google.devtools.build.lib.io.InconsistentFilesystemException",
            message: format!(
                "Inconsistent filesystem operations. {} The results of the build are not \
                 guaranteed to be correct. You should probably run 'bazel clean' and investigate \
                 the filesystem inconsistency (likely due to filesystem updates concurrent with \
                 the build)",
                inconsistency_message
            ),
        }
    }

    /// Exception indicating that a cycle was found in the filesystem.
    // Java: com/google/devtools/build/lib/io/FileSymlinkCycleException.java:30 FileSymlinkCycleException.<init>
    pub fn file_symlink_cycle(path_to_cycle: Vec<RootedPath>, cycle: Vec<RootedPath>) -> Self {
        // The cycle itself has already been reported by FileSymlinkCycleUniquenessValue, but we
        // still want to have a readable #getMessage.
        IOException {
            kind: IOExceptionKind::FileSymlinkCycle {
                path_to_cycle,
                cycle,
            },
            class_name: "com.google.devtools.build.lib.io.FileSymlinkCycleException",
            message: "Symlink cycle".to_owned(),
        }
    }

    /// Exception indicating that a symlink has an unbounded expansion on resolution.
    // Java: com/google/devtools/build/lib/io/FileSymlinkInfiniteExpansionException.java:30 FileSymlinkInfiniteExpansionException.<init>
    pub fn file_symlink_infinite_expansion(
        path_to_chain: Vec<RootedPath>,
        chain: Vec<RootedPath>,
    ) -> Self {
        // The infinite expansion has already been reported by
        // FileSymlinkInfiniteExpansionUniquenessValue, but we still want to have a readable
        // #getMessage.
        IOException {
            kind: IOExceptionKind::FileSymlinkInfiniteExpansion {
                path_to_chain,
                chain,
            },
            class_name: "com.google.devtools.build.lib.io.FileSymlinkInfiniteExpansionException",
            message: "Infinite symlink expansion".to_owned(),
        }
    }

    pub fn kind(&self) -> &IOExceptionKind {
        &self.kind
    }

    /// Java `Throwable.getMessage()`.
    pub fn get_message(&self) -> &str {
        &self.message
    }

    /// `e instanceof InconsistentFilesystemException`.
    pub fn is_inconsistent_filesystem(&self) -> bool {
        self.kind == IOExceptionKind::InconsistentFilesystem
    }

    /// `e instanceof FileSymlinkException`.
    pub fn is_file_symlink_exception(&self) -> bool {
        matches!(
            self.kind,
            IOExceptionKind::FileSymlinkCycle { .. }
                | IOExceptionKind::FileSymlinkInfiniteExpansion { .. }
        )
    }

    /// `FileSymlinkException.getUserFriendlyMessage()`: a description of the problem that is
    /// suitable for printing to users. `None` for other kinds.
    // Java: com/google/devtools/build/lib/io/FileSymlinkCycleException.java:59 FileSymlinkCycleException.getUserFriendlyMessage
    // Java: com/google/devtools/build/lib/io/FileSymlinkInfiniteExpansionException.java:59 FileSymlinkInfiniteExpansionException.getUserFriendlyMessage
    pub fn get_user_friendly_message(&self) -> Option<String> {
        let (prefix, chain) = match &self.kind {
            IOExceptionKind::FileSymlinkCycle { cycle, .. } => ("Symlink cycle: ", cycle),
            IOExceptionKind::FileSymlinkInfiniteExpansion { chain, .. } => {
                ("Infinite symlink expansion: ", chain)
            }
            _ => return None,
        };
        let joined: Vec<String> = chain.iter().map(|p| p.as_path().to_string()).collect();
        Some(format!("{}{}", prefix, joined.join("- > ")))
    }
}

impl fmt::Display for IOException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for IOException {}

#[cfg(test)]
mod tests {
    use super::IOException;
    use blaze_vfs::RootedPath;
    use std::io;

    /// unix_jni.cc:91: `ENOENT` is thrown as `java.io.FileNotFoundException`.
    #[test]
    fn blaze_only_enoent_is_file_not_found_exception() {
        let e = io::Error::new(
            io::ErrorKind::NotFound,
            "/w/BUILD (No such file or directory)",
        );
        let ioe = IOException::from_io(&e);
        assert_eq!(ioe.java_class_name(), "java.io.FileNotFoundException");
        assert_eq!(ioe.get_message(), "/w/BUILD (No such file or directory)");
    }

    /// unix_jni.cc:94: `EACCES` is thrown as `FileAccessException`.
    #[test]
    fn blaze_only_eacces_is_file_access_exception() {
        let e = io::Error::new(
            io::ErrorKind::PermissionDenied,
            "/w/BUILD (Permission denied)",
        );
        assert_eq!(
            IOException::from_io(&e).java_class_name(),
            "com.google.devtools.build.lib.vfs.FileAccessException"
        );
    }

    /// unix_jni.cc:136: the default arm (here `EIO`) is a plain `java.io.IOException`, and so is
    /// `new IOException(message)`.
    #[test]
    fn blaze_only_other_errno_and_new_are_io_exception() {
        let e = io::Error::other("/w/BUILD (Input/output error)");
        assert_eq!(
            IOException::from_io(&e).java_class_name(),
            "java.io.IOException"
        );
        assert_eq!(
            IOException::new("m").java_class_name(),
            "java.io.IOException"
        );
    }

    /// The `lib/io` subclasses keep their own class (FileSymlinkCycleException.java:30,
    /// InconsistentFilesystemException.java:24).
    #[test]
    fn blaze_only_io_subclasses_keep_their_class() {
        let cycle: Vec<RootedPath> = Vec::new();
        assert_eq!(
            IOException::file_symlink_cycle(Vec::new(), cycle).java_class_name(),
            "com.google.devtools.build.lib.io.FileSymlinkCycleException"
        );
        assert_eq!(
            IOException::inconsistent_filesystem("x").java_class_name(),
            "com.google.devtools.build.lib.io.InconsistentFilesystemException"
        );
    }
}
