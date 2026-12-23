//! A file system for tests that delegates to another one and lets a test replace single
//! operations, the role of the `FileSystem` subclasses Bazel's tests write over an
//! `InMemoryFileSystem` (overridden `statIfFound`, `readdir`, `getInputStream`, `getDigest`,
//! `readSymbolicLink`, ...).
//!
//! A hook returns `Some(result)` to answer the operation itself, or `None` to delegate. Every
//! other operation, the defaulted ones included, is delegated, so a default method of
//! [`FileSystem`] never bypasses a hook through the wrapper's own implementation.

use std::fmt;
use std::io::{self, Read, Write};
use std::sync::Arc;

use crate::digest_hash_function::DigestHashFunction;
use crate::dirent::Dirent;
use crate::file_status::FileStatus;
use crate::file_system::{FileSystem, FileSystemRef, OutputStream};
use crate::path_fragment::PathFragment;

/// A hook of an operation on a path (its path string): `Some` answers it, `None` delegates.
pub type PathHook<R> = Box<dyn for<'a> Fn(&'a str) -> Option<R> + Send + Sync>;

/// A hook of an operation on a path that may follow symbolic links.
pub type PathFollowHook<R> = Box<dyn for<'a> Fn(&'a str, bool) -> Option<R> + Send + Sync>;

/// A hook of `get_output_stream_for_close(path, append, internal)`: `Some` answers it, `None`
/// delegates.
pub type OutputStreamHook = Box<
    dyn for<'a> Fn(&'a str, bool, bool) -> Option<io::Result<Box<dyn OutputStream>>> + Send + Sync,
>;

/// The operations a test can replace.
#[derive(Default)]
pub struct Hooks {
    /// `stat(path, follow_symlinks)`, also asked by `stat_if_found`, `stat_nullable`,
    /// `exists`, `is_file`, `is_directory` and `is_symbolic_link`.
    pub stat: Option<PathFollowHook<io::Result<FileStatus>>>,
    /// `readdir(path, follow_symlinks)`, also asked by `get_directory_entries`.
    pub readdir: Option<PathFollowHook<io::Result<Vec<Dirent>>>>,
    /// `get_input_stream(path)`.
    pub get_input_stream: Option<PathHook<io::Result<Box<dyn Read + Send>>>>,
    /// `get_output_stream_for_close(path, append, internal)`: the role of a Java test file
    /// system that stubs `getOutputStream` (FileWriteStrategyTest's `SpiedFileSystem` at
    /// FileWriteStrategyTest.java:86-104: an open that throws, or a stream whose close throws).
    /// The hook sees `append` and `internal`, on which the Java stubs match.
    pub get_output_stream_for_close: Option<OutputStreamHook>,
    /// `get_digest(path)`.
    pub get_digest: Option<PathHook<io::Result<Vec<u8>>>>,
    /// `get_fast_digest(path)`: the role of a Java test file system that overrides
    /// `getFastDigest` (FileFunctionTest's `CustomInMemoryFs`: `fastDigest ? getDigest(path) :
    /// null`). Without a hook the delegate answers; Java's own `InMemoryFileSystem` has no fast
    /// digest (`InMemoryFileInfo.getFastDigest` returns null).
    pub get_fast_digest: Option<PathHook<io::Result<Option<Vec<u8>>>>>,
    /// `read_symbolic_link(path)`, also asked by `read_symbolic_link_unchecked` and
    /// `resolve_one_link`.
    pub read_symbolic_link: Option<PathHook<io::Result<PathFragment>>>,
    /// `is_readable(path)`: the role of a Java test file system that overrides `isReadable`
    /// (FileFunctionTest.testFilesystemInconsistencies_GetFastDigestAndIsReadableFailure throws
    /// `IOException("isReadable failed")` for one base name).
    pub is_readable: Option<PathHook<io::Result<bool>>>,
    /// `delete(path)`: the role of a Java test file system that overrides `delete`
    /// (ProgressReportingTest's `createFileSystem` at ProgressReportingTest.java:53, whose
    /// `delete` at :62 reports the path to the test before deleting). A hook that only observes
    /// the call returns `None`, so the delegate still deletes.
    pub delete: Option<PathHook<io::Result<bool>>>,
    /// `rename_to(source, target)` (their path strings): the role of a Java test file system
    /// that overrides `renameTo` (FileSystemUtilsTest's `FileAccessExceptionOnRenameFs` at
    /// FileSystemUtilsTest.java:1100 and `MultipleDeviceFS` at :1111).
    pub rename_to: Option<RenameHook>,
}

/// A hook of `rename_to(source, target)`: `Some` answers it, `None` delegates.
pub type RenameHook = Box<dyn for<'a> Fn(&'a str, &'a str) -> Option<io::Result<()>> + Send + Sync>;

/// A [`FileSystem`] that delegates to `delegate` except where a [`Hooks`] entry answers.
pub struct FaultInjectingFileSystem {
    delegate: FileSystemRef,
    hooks: Hooks,
}

impl FaultInjectingFileSystem {
    pub fn new(delegate: FileSystemRef, hooks: Hooks) -> Arc<FaultInjectingFileSystem> {
        Arc::new(FaultInjectingFileSystem { delegate, hooks })
    }

    fn hooked_stat(&self, path: &PathFragment, follow: bool) -> Option<io::Result<FileStatus>> {
        self.hooks
            .stat
            .as_ref()
            .and_then(|h| h(path.get_path_string(), follow))
    }
}

impl fmt::Debug for FaultInjectingFileSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FaultInjectingFileSystem")
            .field("delegate", &self.delegate)
            .finish_non_exhaustive()
    }
}

impl FileSystem for FaultInjectingFileSystem {
    fn get_digest_function(&self) -> DigestHashFunction {
        self.delegate.get_digest_function()
    }

    fn get_host_file_system(&self) -> Option<FileSystemRef> {
        self.delegate.get_host_file_system()
    }

    fn supports_modifications(&self, path: &PathFragment) -> bool {
        self.delegate.supports_modifications(path)
    }

    fn supports_symbolic_links_natively(&self, path: &PathFragment) -> bool {
        self.delegate.supports_symbolic_links_natively(path)
    }

    fn supports_hard_links_natively(&self, path: &PathFragment) -> bool {
        self.delegate.supports_hard_links_natively(path)
    }

    fn may_be_case_or_normalization_insensitive(&self) -> bool {
        self.delegate.may_be_case_or_normalization_insensitive()
    }

    fn create_directory(&self, path: &PathFragment) -> io::Result<bool> {
        self.delegate.create_directory(path)
    }

    fn create_directory_and_parents(&self, path: &PathFragment) -> io::Result<()> {
        self.delegate.create_directory_and_parents(path)
    }

    fn get_file_size(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<i64> {
        self.delegate.get_file_size(path, follow_symlinks)
    }

    fn delete(&self, path: &PathFragment) -> io::Result<bool> {
        if let Some(r) = self
            .hooks
            .delete
            .as_ref()
            .and_then(|h| h(path.get_path_string()))
        {
            return r;
        }
        self.delegate.delete(path)
    }

    fn delete_tree(&self, path: &PathFragment) -> io::Result<()> {
        self.delegate.delete_tree(path)
    }

    fn delete_trees_below(&self, dir: &PathFragment) -> io::Result<()> {
        self.delegate.delete_trees_below(dir)
    }

    fn get_last_modified_time(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<i64> {
        self.delegate.get_last_modified_time(path, follow_symlinks)
    }

    fn set_last_modified_time(&self, path: &PathFragment, new_time: i64) -> io::Result<()> {
        self.delegate.set_last_modified_time(path, new_time)
    }

    fn get_fast_digest(&self, path: &PathFragment) -> io::Result<Option<Vec<u8>>> {
        if let Some(r) = self
            .hooks
            .get_fast_digest
            .as_ref()
            .and_then(|h| h(path.get_path_string()))
        {
            return r;
        }
        self.delegate.get_fast_digest(path)
    }

    fn get_digest(&self, path: &PathFragment) -> io::Result<Vec<u8>> {
        if let Some(r) = self
            .hooks
            .get_digest
            .as_ref()
            .and_then(|h| h(path.get_path_string()))
        {
            return r;
        }
        self.delegate.get_digest(path)
    }

    fn resolve_one_link(&self, path: &PathFragment) -> io::Result<Option<PathFragment>> {
        if let Some(r) = self
            .hooks
            .read_symbolic_link
            .as_ref()
            .and_then(|h| h(path.get_path_string()))
        {
            return r.map(Some);
        }
        self.delegate.resolve_one_link(path)
    }

    fn resolve_symbolic_links(&self, path: &PathFragment) -> io::Result<PathFragment> {
        self.delegate.resolve_symbolic_links(path)
    }

    fn stat(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<FileStatus> {
        if let Some(r) = self.hooked_stat(path, follow_symlinks) {
            return r;
        }
        self.delegate.stat(path, follow_symlinks)
    }

    fn stat_metadata(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<Option<std::sync::Arc<dyn crate::file_status::StatMetadata>>> {
        self.delegate.stat_metadata(path, follow_symlinks)
    }

    fn stat_nullable(&self, path: &PathFragment, follow_symlinks: bool) -> Option<FileStatus> {
        match self.hooked_stat(path, follow_symlinks) {
            Some(r) => r.ok(),
            None => self.delegate.stat_nullable(path, follow_symlinks),
        }
    }

    fn stat_if_found(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<Option<FileStatus>> {
        match self.hooked_stat(path, follow_symlinks) {
            Some(Ok(status)) => Ok(Some(status)),
            Some(Err(e)) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Some(Err(e)) => Err(e),
            None => self.delegate.stat_if_found(path, follow_symlinks),
        }
    }

    fn is_file(&self, path: &PathFragment, follow_symlinks: bool) -> bool {
        match self.hooked_stat(path, follow_symlinks) {
            Some(r) => r.is_ok_and(|s| s.is_file()),
            None => self.delegate.is_file(path, follow_symlinks),
        }
    }

    fn is_special_file(&self, path: &PathFragment, follow_symlinks: bool) -> bool {
        self.delegate.is_special_file(path, follow_symlinks)
    }

    fn is_symbolic_link(&self, path: &PathFragment) -> bool {
        match self.hooked_stat(path, false) {
            Some(r) => r.is_ok_and(|s| s.is_symbolic_link()),
            None => self.delegate.is_symbolic_link(path),
        }
    }

    fn is_directory(&self, path: &PathFragment, follow_symlinks: bool) -> bool {
        match self.hooked_stat(path, follow_symlinks) {
            Some(r) => r.is_ok_and(|s| s.is_directory()),
            None => self.delegate.is_directory(path, follow_symlinks),
        }
    }

    fn create_symbolic_link(
        &self,
        link_path: &PathFragment,
        target_fragment: &PathFragment,
    ) -> io::Result<()> {
        self.delegate
            .create_symbolic_link(link_path, target_fragment)
    }

    fn read_symbolic_link(&self, path: &PathFragment) -> io::Result<PathFragment> {
        if let Some(r) = self
            .hooks
            .read_symbolic_link
            .as_ref()
            .and_then(|h| h(path.get_path_string()))
        {
            return r;
        }
        self.delegate.read_symbolic_link(path)
    }

    fn read_symbolic_link_unchecked(&self, path: &PathFragment) -> io::Result<PathFragment> {
        if let Some(r) = self
            .hooks
            .read_symbolic_link
            .as_ref()
            .and_then(|h| h(path.get_path_string()))
        {
            return r;
        }
        self.delegate.read_symbolic_link_unchecked(path)
    }

    fn exists(&self, path: &PathFragment, follow_symlinks: bool) -> bool {
        match self.hooked_stat(path, follow_symlinks) {
            Some(r) => r.is_ok(),
            None => self.delegate.exists(path, follow_symlinks),
        }
    }

    fn get_directory_entries(&self, path: &PathFragment) -> io::Result<Vec<String>> {
        if let Some(r) = self
            .hooks
            .readdir
            .as_ref()
            .and_then(|h| h(path.get_path_string(), false))
        {
            return r.map(|dirents| dirents.iter().map(|d| d.get_name().to_owned()).collect());
        }
        self.delegate.get_directory_entries(path)
    }

    fn readdir(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<Vec<Dirent>> {
        if let Some(r) = self
            .hooks
            .readdir
            .as_ref()
            .and_then(|h| h(path.get_path_string(), follow_symlinks))
        {
            return r;
        }
        self.delegate.readdir(path, follow_symlinks)
    }

    fn is_readable(&self, path: &PathFragment) -> io::Result<bool> {
        if let Some(r) = self
            .hooks
            .is_readable
            .as_ref()
            .and_then(|h| h(path.get_path_string()))
        {
            return r;
        }
        self.delegate.is_readable(path)
    }

    fn set_readable(&self, path: &PathFragment, readable: bool) -> io::Result<()> {
        self.delegate.set_readable(path, readable)
    }

    fn is_writable(&self, path: &PathFragment) -> io::Result<bool> {
        self.delegate.is_writable(path)
    }

    fn set_writable(&self, path: &PathFragment, writable: bool) -> io::Result<()> {
        self.delegate.set_writable(path, writable)
    }

    fn is_executable(&self, path: &PathFragment) -> io::Result<bool> {
        self.delegate.is_executable(path)
    }

    fn set_executable(&self, path: &PathFragment, executable: bool) -> io::Result<()> {
        self.delegate.set_executable(path, executable)
    }

    fn chmod(&self, path: &PathFragment, mode: u32) -> io::Result<()> {
        self.delegate.chmod(path, mode)
    }

    fn get_input_stream(&self, path: &PathFragment) -> io::Result<Box<dyn Read + Send>> {
        if let Some(r) = self
            .hooks
            .get_input_stream
            .as_ref()
            .and_then(|h| h(path.get_path_string()))
        {
            return r;
        }
        self.delegate.get_input_stream(path)
    }

    fn get_output_stream(
        &self,
        path: &PathFragment,
        append: bool,
        internal: bool,
    ) -> io::Result<Box<dyn Write + Send>> {
        self.delegate.get_output_stream(path, append, internal)
    }

    fn get_output_stream_for_close(
        &self,
        path: &PathFragment,
        append: bool,
        internal: bool,
    ) -> io::Result<Box<dyn OutputStream>> {
        if let Some(r) = self
            .hooks
            .get_output_stream_for_close
            .as_ref()
            .and_then(|h| h(path.get_path_string(), append, internal))
        {
            return r;
        }
        self.delegate
            .get_output_stream_for_close(path, append, internal)
    }

    fn create_read_write_byte_channel(
        &self,
        path: &PathFragment,
    ) -> io::Result<Box<dyn crate::file_system::SeekableByteChannel>> {
        self.delegate.create_read_write_byte_channel(path)
    }

    fn get_io_file(&self, path: &PathFragment) -> Option<std::path::PathBuf> {
        self.delegate.get_io_file(path)
    }

    fn getxattr(
        &self,
        path: &PathFragment,
        name: &str,
        follow_symlinks: bool,
    ) -> io::Result<Option<Vec<u8>>> {
        self.delegate.getxattr(path, name, follow_symlinks)
    }

    fn get_nio_path(&self, path: &PathFragment) -> Option<std::path::PathBuf> {
        self.delegate.get_nio_path(path)
    }

    fn rename_to(&self, source_path: &PathFragment, target_path: &PathFragment) -> io::Result<()> {
        if let Some(result) = self
            .hooks
            .rename_to
            .as_ref()
            .and_then(|h| h(source_path.get_path_string(), target_path.get_path_string()))
        {
            return result;
        }
        self.delegate.rename_to(source_path, target_path)
    }

    fn create_hard_link(
        &self,
        link_path: &PathFragment,
        original_path: &PathFragment,
    ) -> io::Result<()> {
        self.delegate.create_hard_link(link_path, original_path)
    }

    fn create_fs_dependent_hard_link(
        &self,
        link_path: &PathFragment,
        original_path: &PathFragment,
    ) -> io::Result<()> {
        self.delegate
            .create_fs_dependent_hard_link(link_path, original_path)
    }

    fn create_temp_directory(
        &self,
        parent: &PathFragment,
        prefix: &str,
    ) -> io::Result<PathFragment> {
        self.delegate.create_temp_directory(parent, prefix)
    }
}

/// `UnixDigestHashAttributeNameTest.FAKE_DIGEST`: the digest [`FakeAttributeFileSystem`]'s
/// `getxattr` returns.
// Java: src/test/java/com/google/devtools/build/lib/unix/UnixDigestHashAttributeNameTest.java:28 UnixDigestHashAttributeNameTest.FAKE_DIGEST
#[cfg(any(test, feature = "testing"))]
pub const FAKE_DIGEST: [u8; 32] = [
    0x18, 0x5f, 0x3d, 0x33, 0x22, 0x71, 0x7e, 0x25, 0x55, 0x61, 0x26, 0x0c, 0x03, 0x6b, 0x2e, 0x26,
    0x43, 0x06, 0x7c, 0x30, 0x4e, 0x3a, 0x51, 0x20, 0x07, 0x71, 0x76, 0x48, 0x26, 0x38, 0x19, 0x69,
];

/// `UnixDigestHashAttributeNameTest.FakeAttributeFileSystem`: a `UnixFileSystem` with the hash
/// attribute name `user.checksum.sha256` whose `getxattr` returns [`FAKE_DIGEST`].
///
/// PORT: Java subclasses `UnixFileSystem` and overrides `getxattr`, which
/// `UnixFileSystem.getFastDigest` calls virtually. Here a [`FaultInjectingFileSystem`] over that
/// `UnixFileSystem` answers `get_fast_digest` with `UnixFileSystem.getFastDigest`'s body calling
/// the fake `getxattr`. The fake's own check of the path (`absolutize("myfile")`) needs the test's
/// fixture, which the file system does not see: the fake records each path it is asked for, in
/// order, and the test compares them ([`FakeAttributeFileSystem::getxattr_paths`]). It still
/// asserts the attribute name and that symbolic links are followed.
// Java: src/test/java/com/google/devtools/build/lib/unix/UnixDigestHashAttributeNameTest.java:49 UnixDigestHashAttributeNameTest.FakeAttributeFileSystem
#[cfg(any(test, feature = "testing"))]
pub struct FakeAttributeFileSystem {
    file_system: FileSystemRef,
    getxattr_paths: Arc<parking_lot::Mutex<Vec<String>>>,
}

#[cfg(any(test, feature = "testing"))]
impl FakeAttributeFileSystem {
    /// `new FakeAttributeFileSystem(digestHashFunction)`.
    // Java: src/test/java/com/google/devtools/build/lib/unix/UnixDigestHashAttributeNameTest.java:50 UnixDigestHashAttributeNameTest.FakeAttributeFileSystem.<init>
    pub fn new(digest_hash_function: DigestHashFunction) -> FakeAttributeFileSystem {
        const HASH_ATTRIBUTE_NAME: &str = "user.checksum.sha256";
        let delegate: FileSystemRef = Arc::new(
            crate::unix_file_system::UnixFileSystem::with_hash_attribute_name(
                digest_hash_function,
                HASH_ATTRIBUTE_NAME.to_owned(),
            ),
        );
        let getxattr_paths = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let recorded = Arc::clone(&getxattr_paths);
        // Java: src/test/java/com/google/devtools/build/lib/unix/UnixDigestHashAttributeNameTest.java:55 UnixDigestHashAttributeNameTest.FakeAttributeFileSystem.getxattr
        let fake_getxattr = move |path: &str, name: &str, follow_symlinks: bool| {
            // assertThat(path).isEqualTo(absolutize("myfile").asFragment()): recorded for the test.
            recorded.lock().push(path.to_owned());
            assert_eq!(name, HASH_ATTRIBUTE_NAME);
            assert!(follow_symlinks);
            Some(FAKE_DIGEST.to_vec())
        };
        let file_system: FileSystemRef = FaultInjectingFileSystem::new(
            delegate,
            Hooks {
                // UnixFileSystem.getFastDigest: the hash attribute name is not empty, so
                // getxattr(path, hashAttributeName, true).
                // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:393 UnixFileSystem.getFastDigest
                get_fast_digest: Some(Box::new(move |path| {
                    Some(Ok(fake_getxattr(path, HASH_ATTRIBUTE_NAME, true)))
                })),
                ..Default::default()
            },
        );
        FakeAttributeFileSystem {
            file_system,
            getxattr_paths,
        }
    }

    /// The file system (a clone of the shared reference).
    pub fn file_system(&self) -> FileSystemRef {
        Arc::clone(&self.file_system)
    }

    /// The path strings the fake `getxattr` was asked for so far, in order (from any thread).
    pub fn getxattr_paths(&self) -> Vec<String> {
        self.getxattr_paths.lock().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_system::FileSystemExt;
    use crate::in_memory_fs::InMemoryFileSystem;

    /// A stream whose close fails: the role of FileWriteStrategyTest's mocked `OutputStream`
    /// whose `close()` throws (FileWriteStrategyTest.java:100-104).
    struct FailingClose;

    impl Write for FailingClose {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl OutputStream for FailingClose {
        fn close(self: Box<Self>) -> io::Result<()> {
            Err(io::Error::other("injected close"))
        }
    }

    /// Not in Java's tests: the `get_output_stream_for_close` hook answers the open (an error,
    /// or a stream of its own) for the paths it matches, and the delegate opens the rest.
    #[test]
    fn get_output_stream_for_close_hook_answers_open_and_close() {
        let fs: FileSystemRef = FaultInjectingFileSystem::new(
            Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256)),
            Hooks {
                get_output_stream_for_close: Some(Box::new(|path, append, internal| {
                    match (path, append, internal) {
                        ("/open-failure", false, false) => {
                            Some(Err(io::Error::other("injected open")))
                        }
                        ("/close-failure", false, false) => Some(Ok(Box::new(FailingClose))),
                        _ => None,
                    }
                })),
                ..Default::default()
            },
        );

        let e = fs
            .get_path("/open-failure")
            .get_output_stream_for_close()
            .err()
            .expect("the open fails");
        assert_eq!(e.to_string(), "injected open");

        let mut out = fs
            .get_path("/close-failure")
            .get_output_stream_for_close()
            .expect("open");
        out.write_all(b"x").unwrap();
        assert_eq!(out.close().unwrap_err().to_string(), "injected close");

        // Not matched: the in-memory stream, whose close flushes and succeeds.
        let other = fs.get_path("/other");
        let mut out = other.get_output_stream_for_close().expect("open");
        out.write_all(b"y").unwrap();
        out.close().unwrap();
        let mut content = String::new();
        other
            .get_input_stream()
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "y");
    }
}
