//! Ports of `PathTransformingDelegateFileSystem` (a file system that delegates every call to
//! another one after transforming the paths) and `DelegateFileSystem` (the one whose transform
//! is the identity).
//!
//! At the pin only test code extends them (Bazel's tests, and `lib/testing`'s `SpiedFileSystem`);
//! they are here so that tests that subclass them can.

use std::io::{self, Read, Write};
use std::sync::{Arc, RwLock};

use crate::digest_hash_function::DigestHashFunction;
use crate::dirent::Dirent;
use crate::file_status::{FileStatus, StatMetadata};
use crate::file_system::{FileSystem, FileSystemRef};
use crate::path_fragment::PathFragment;

/// The abstract methods of `PathTransformingDelegateFileSystem`: how a path of this file system
/// becomes one of the delegate and back, and the hook called when the delegate changes.
// Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:327 PathTransformingDelegateFileSystem.toDelegatePath
pub trait PathTransformer: Send + Sync + std::fmt::Debug + 'static {
    /// Transforms a path from this file system to the delegate file system.
    fn to_delegate_path(&self, path: &PathFragment) -> PathFragment;

    /// Transforms a path from the delegate file system to this one.
    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:335 PathTransformingDelegateFileSystem.fromDelegatePath
    fn from_delegate_path(&self, delegate_path: &PathFragment) -> PathFragment;

    /// `onDelegateFsChange(delegateFs)`: called after a new delegate is set; nothing by default.
    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:71 PathTransformingDelegateFileSystem.onDelegateFsChange
    fn on_delegate_fs_change(&self, _delegate_fs: &FileSystemRef) {}
}

/// FileSystem implementation which delegates all operations to a provided instance with a
/// transformed path.
///
/// Please consider using [`DelegateFileSystem`] if you don't need to transform the paths.
///
/// `set_delegate_fs` must be called prior to any operation when the file system was created
/// without a delegate.
// Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:35 PathTransformingDelegateFileSystem
#[derive(Debug)]
pub struct PathTransformingDelegateFileSystem<T: PathTransformer> {
    digest_function: DigestHashFunction,
    delegate_fs: RwLock<Option<FileSystemRef>>,
    transformer: T,
}

impl<T: PathTransformer> PathTransformingDelegateFileSystem<T> {
    /// Creates a file system with the digest function only; the delegate is set later.
    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:44 PathTransformingDelegateFileSystem.<init>
    pub fn with_digest_function(
        hash_function: DigestHashFunction,
        transformer: T,
    ) -> PathTransformingDelegateFileSystem<T> {
        PathTransformingDelegateFileSystem {
            digest_function: hash_function,
            delegate_fs: RwLock::new(None),
            transformer,
        }
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:49 PathTransformingDelegateFileSystem.<init>
    pub fn new(
        delegate_fs: FileSystemRef,
        transformer: T,
    ) -> PathTransformingDelegateFileSystem<T> {
        let fs = Self::with_digest_function(delegate_fs.get_digest_function(), transformer);
        fs.set_delegate_fs(delegate_fs);
        fs
    }

    /// The transform (the subclass's own state).
    pub fn transformer(&self) -> &T {
        &self.transformer
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:54 PathTransformingDelegateFileSystem.getDelegateFs
    pub fn get_delegate_fs(&self) -> FileSystemRef {
        match &*self.delegate_fs.read().unwrap_or_else(|e| e.into_inner()) {
            Some(delegate_fs) => delegate_fs.clone(),
            None => panic!("NullPointerException: delegateFs"),
        }
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:58 PathTransformingDelegateFileSystem.setDelegateFs
    pub fn set_delegate_fs(&self, delegate_fs: FileSystemRef) {
        if delegate_fs.get_digest_function() != self.digest_function {
            // PORT: the delegate is printed with its Debug text (Java: its toString()).
            panic!(
                "IllegalArgumentException: Digest function mismatch: initialized with {}, but delegate {:?} has {}",
                self.digest_function,
                delegate_fs,
                delegate_fs.get_digest_function()
            );
        }
        *self.delegate_fs.write().unwrap_or_else(|e| e.into_inner()) = Some(delegate_fs.clone());
        self.transformer.on_delegate_fs_change(&delegate_fs);
    }

    fn delegate(&self) -> FileSystemRef {
        self.get_delegate_fs()
    }

    fn to_delegate_path(&self, path: &PathFragment) -> PathFragment {
        self.transformer.to_delegate_path(path)
    }

    fn from_delegate_path(&self, delegate_path: &PathFragment) -> PathFragment {
        self.transformer.from_delegate_path(delegate_path)
    }
}

// PORT: skipped (rust-idiom): the one-argument exists is `exists(path, true)` (FileSystem.java:576); its only overrides forward it (PathTransformingDelegateFileSystem.java:161, RemoteExternalOverlayFileSystem.java:676), so blaze_vfs's callers pass follow_symlinks to the one trait method: PathTransformingDelegateFileSystem.exists
// PORT: skipped (dead-at-pin): the file system type's only use is BlazeWorkspace.java:190 (FileSystemUtils.getFileSystem), read by CommandEnvironment.java:989 determineOutputFileSystem into BuildStartingEvent.outputFileSystem, which has no reader (`outputFileSystem()` appears only at its declaration, BuildStartingEvent.java:45): PathTransformingDelegateFileSystem.getFileSystemType
// PORT: skipped (dead-at-pin): FileSystem.prefetchPackageAsync is a no-op (FileSystem.java:802) and its only overrides forward to it (PathTransformingDelegateFileSystem.java:305, RemoteExternalOverlayFileSystem.java:828), so GlobCache.java:170's call does nothing: PathTransformingDelegateFileSystem.prefetchPackageAsync
impl<T: PathTransformer> FileSystem for PathTransformingDelegateFileSystem<T> {
    fn get_digest_function(&self) -> DigestHashFunction {
        self.digest_function
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:74 PathTransformingDelegateFileSystem.supportsModifications
    fn supports_modifications(&self, path: &PathFragment) -> bool {
        self.delegate()
            .supports_modifications(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:79 PathTransformingDelegateFileSystem.supportsSymbolicLinksNatively
    fn supports_symbolic_links_natively(&self, path: &PathFragment) -> bool {
        self.delegate()
            .supports_symbolic_links_natively(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:84 PathTransformingDelegateFileSystem.supportsHardLinksNatively
    fn supports_hard_links_natively(&self, path: &PathFragment) -> bool {
        self.delegate()
            .supports_hard_links_natively(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:89 PathTransformingDelegateFileSystem.mayBeCaseOrNormalizationInsensitive
    fn may_be_case_or_normalization_insensitive(&self) -> bool {
        self.delegate().may_be_case_or_normalization_insensitive()
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:94 PathTransformingDelegateFileSystem.createDirectory
    fn create_directory(&self, path: &PathFragment) -> io::Result<bool> {
        self.delegate()
            .create_directory(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:99 PathTransformingDelegateFileSystem.createDirectoryAndParents
    fn create_directory_and_parents(&self, path: &PathFragment) -> io::Result<()> {
        self.delegate()
            .create_directory_and_parents(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:104 PathTransformingDelegateFileSystem.getFileSize
    fn get_file_size(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<i64> {
        self.delegate()
            .get_file_size(&self.to_delegate_path(path), follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:109 PathTransformingDelegateFileSystem.delete
    fn delete(&self, path: &PathFragment) -> io::Result<bool> {
        self.delegate().delete(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:233 PathTransformingDelegateFileSystem.deleteTree
    fn delete_tree(&self, path: &PathFragment) -> io::Result<()> {
        self.delegate().delete_tree(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:238 PathTransformingDelegateFileSystem.deleteTreesBelow
    fn delete_trees_below(&self, dir: &PathFragment) -> io::Result<()> {
        self.delegate()
            .delete_trees_below(&self.to_delegate_path(dir))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:114 PathTransformingDelegateFileSystem.getLastModifiedTime
    fn get_last_modified_time(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<i64> {
        self.delegate()
            .get_last_modified_time(&self.to_delegate_path(path), follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:119 PathTransformingDelegateFileSystem.setLastModifiedTime
    fn set_last_modified_time(&self, path: &PathFragment, new_time: i64) -> io::Result<()> {
        self.delegate()
            .set_last_modified_time(&self.to_delegate_path(path), new_time)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:249 PathTransformingDelegateFileSystem.getFastDigest
    fn get_fast_digest(&self, path: &PathFragment) -> io::Result<Option<Vec<u8>>> {
        self.delegate()
            .get_fast_digest(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:254 PathTransformingDelegateFileSystem.getDigest
    fn get_digest(&self, path: &PathFragment) -> io::Result<Vec<u8>> {
        self.delegate().get_digest(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:259 PathTransformingDelegateFileSystem.resolveOneLink
    fn resolve_one_link(&self, path: &PathFragment) -> io::Result<Option<PathFragment>> {
        self.delegate()
            .resolve_one_link(&self.to_delegate_path(path))
    }

    /// The delegate's resolution, transformed back (Java: a `Path` of this file system).
    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:264 PathTransformingDelegateFileSystem.resolveSymbolicLinks
    fn resolve_symbolic_links(&self, path: &PathFragment) -> io::Result<PathFragment> {
        Ok(self.from_delegate_path(
            &self
                .delegate()
                .resolve_symbolic_links(&self.to_delegate_path(path))?,
        ))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:270 PathTransformingDelegateFileSystem.stat
    fn stat(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<FileStatus> {
        self.delegate()
            .stat(&self.to_delegate_path(path), follow_symlinks)
    }

    /// PORT: not in Java's FileSystem (the metadata of an in-memory stat); delegated as `stat`.
    fn stat_metadata(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<Option<Arc<dyn StatMetadata>>> {
        self.delegate()
            .stat_metadata(&self.to_delegate_path(path), follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:275 PathTransformingDelegateFileSystem.statNullable
    fn stat_nullable(&self, path: &PathFragment, follow_symlinks: bool) -> Option<FileStatus> {
        self.delegate()
            .stat_nullable(&self.to_delegate_path(path), follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:280 PathTransformingDelegateFileSystem.statIfFound
    fn stat_if_found(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<Option<FileStatus>> {
        self.delegate()
            .stat_if_found(&self.to_delegate_path(path), follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:134 PathTransformingDelegateFileSystem.isFile
    fn is_file(&self, path: &PathFragment, follow_symlinks: bool) -> bool {
        self.delegate()
            .is_file(&self.to_delegate_path(path), follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:139 PathTransformingDelegateFileSystem.isSpecialFile
    fn is_special_file(&self, path: &PathFragment, follow_symlinks: bool) -> bool {
        self.delegate()
            .is_special_file(&self.to_delegate_path(path), follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:124 PathTransformingDelegateFileSystem.isSymbolicLink
    fn is_symbolic_link(&self, path: &PathFragment) -> bool {
        self.delegate()
            .is_symbolic_link(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:129 PathTransformingDelegateFileSystem.isDirectory
    fn is_directory(&self, path: &PathFragment, follow_symlinks: bool) -> bool {
        self.delegate()
            .is_directory(&self.to_delegate_path(path), follow_symlinks)
    }

    /// The link's path is transformed, its target is not.
    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:144 PathTransformingDelegateFileSystem.createSymbolicLink
    fn create_symbolic_link(
        &self,
        link_path: &PathFragment,
        target_fragment: &PathFragment,
    ) -> io::Result<()> {
        self.delegate()
            .create_symbolic_link(&self.to_delegate_path(link_path), target_fragment)
    }

    /// The delegate's target, transformed back.
    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:151 PathTransformingDelegateFileSystem.readSymbolicLink
    fn read_symbolic_link(&self, path: &PathFragment) -> io::Result<PathFragment> {
        Ok(self.from_delegate_path(
            &self
                .delegate()
                .read_symbolic_link(&self.to_delegate_path(path))?,
        ))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:285 PathTransformingDelegateFileSystem.readSymbolicLinkUnchecked
    fn read_symbolic_link_unchecked(&self, path: &PathFragment) -> io::Result<PathFragment> {
        self.delegate()
            .read_symbolic_link_unchecked(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:156 PathTransformingDelegateFileSystem.exists
    fn exists(&self, path: &PathFragment, follow_symlinks: bool) -> bool {
        self.delegate()
            .exists(&self.to_delegate_path(path), follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:166 PathTransformingDelegateFileSystem.getDirectoryEntries
    fn get_directory_entries(&self, path: &PathFragment) -> io::Result<Vec<String>> {
        self.delegate()
            .get_directory_entries(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:290 PathTransformingDelegateFileSystem.readdir
    fn readdir(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<Vec<Dirent>> {
        self.delegate()
            .readdir(&self.to_delegate_path(path), follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:171 PathTransformingDelegateFileSystem.isReadable
    fn is_readable(&self, path: &PathFragment) -> io::Result<bool> {
        self.delegate().is_readable(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:176 PathTransformingDelegateFileSystem.setReadable
    fn set_readable(&self, path: &PathFragment, readable: bool) -> io::Result<()> {
        self.delegate()
            .set_readable(&self.to_delegate_path(path), readable)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:181 PathTransformingDelegateFileSystem.isWritable
    fn is_writable(&self, path: &PathFragment) -> io::Result<bool> {
        self.delegate().is_writable(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:186 PathTransformingDelegateFileSystem.setWritable
    fn set_writable(&self, path: &PathFragment, writable: bool) -> io::Result<()> {
        self.delegate()
            .set_writable(&self.to_delegate_path(path), writable)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:191 PathTransformingDelegateFileSystem.isExecutable
    fn is_executable(&self, path: &PathFragment) -> io::Result<bool> {
        self.delegate().is_executable(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:196 PathTransformingDelegateFileSystem.setExecutable
    fn set_executable(&self, path: &PathFragment, executable: bool) -> io::Result<()> {
        self.delegate()
            .set_executable(&self.to_delegate_path(path), executable)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:295 PathTransformingDelegateFileSystem.chmod
    fn chmod(&self, path: &PathFragment, mode: u32) -> io::Result<()> {
        self.delegate().chmod(&self.to_delegate_path(path), mode)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:201 PathTransformingDelegateFileSystem.getInputStream
    fn get_input_stream(&self, path: &PathFragment) -> io::Result<Box<dyn Read + Send>> {
        self.delegate()
            .get_input_stream(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:206 PathTransformingDelegateFileSystem.createReadWriteByteChannel
    fn create_read_write_byte_channel(
        &self,
        path: &PathFragment,
    ) -> io::Result<Box<dyn crate::file_system::SeekableByteChannel>> {
        self.delegate()
            .create_read_write_byte_channel(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:211 PathTransformingDelegateFileSystem.getOutputStream
    fn get_output_stream(
        &self,
        path: &PathFragment,
        append: bool,
        internal: bool,
    ) -> io::Result<Box<dyn Write + Send>> {
        self.delegate()
            .get_output_stream(&self.to_delegate_path(path), append, internal)
    }

    fn get_output_stream_for_close(
        &self,
        path: &PathFragment,
        append: bool,
        internal: bool,
    ) -> io::Result<Box<dyn crate::file_system::OutputStream>> {
        self.delegate()
            .get_output_stream_for_close(&self.to_delegate_path(path), append, internal)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:243 PathTransformingDelegateFileSystem.getxattr
    fn getxattr(
        &self,
        path: &PathFragment,
        name: &str,
        follow_symlinks: bool,
    ) -> io::Result<Option<Vec<u8>>> {
        self.delegate()
            .getxattr(&self.to_delegate_path(path), name, follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:311 PathTransformingDelegateFileSystem.getIoFile
    fn get_io_file(&self, path: &PathFragment) -> Option<std::path::PathBuf> {
        self.delegate().get_io_file(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:317 PathTransformingDelegateFileSystem.getNioPath
    fn get_nio_path(&self, path: &PathFragment) -> Option<std::path::PathBuf> {
        self.delegate().get_nio_path(&self.to_delegate_path(path))
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:217 PathTransformingDelegateFileSystem.renameTo
    fn rename_to(&self, source_path: &PathFragment, target_path: &PathFragment) -> io::Result<()> {
        self.delegate().rename_to(
            &self.to_delegate_path(source_path),
            &self.to_delegate_path(target_path),
        )
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:300 PathTransformingDelegateFileSystem.createHardLink
    fn create_hard_link(
        &self,
        link_path: &PathFragment,
        original_path: &PathFragment,
    ) -> io::Result<()> {
        self.delegate().create_hard_link(
            &self.to_delegate_path(link_path),
            &self.to_delegate_path(original_path),
        )
    }

    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:222 PathTransformingDelegateFileSystem.createFSDependentHardLink
    fn create_fs_dependent_hard_link(
        &self,
        link_path: &PathFragment,
        original_path: &PathFragment,
    ) -> io::Result<()> {
        self.delegate().create_fs_dependent_hard_link(
            &self.to_delegate_path(link_path),
            &self.to_delegate_path(original_path),
        )
    }

    /// The delegate's directory, not transformed back (as in Java).
    // Java: com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystem.java:322 PathTransformingDelegateFileSystem.createTempDirectory
    fn create_temp_directory(
        &self,
        parent: &PathFragment,
        prefix: &str,
    ) -> io::Result<PathFragment> {
        self.delegate()
            .create_temp_directory(&self.to_delegate_path(parent), prefix)
    }
}

/// The transform of `DelegateFileSystem`: none.
// Java: com/google/devtools/build/lib/vfs/DelegateFileSystem.java:36 DelegateFileSystem
#[derive(Debug, Clone, Copy, Default)]
pub struct NoPathTransform;

impl PathTransformer for NoPathTransform {
    // Java: com/google/devtools/build/lib/vfs/DelegateFileSystem.java:43 DelegateFileSystem.toDelegatePath
    fn to_delegate_path(&self, path: &PathFragment) -> PathFragment {
        path.clone()
    }

    // Java: com/google/devtools/build/lib/vfs/DelegateFileSystem.java:48 DelegateFileSystem.fromDelegatePath
    fn from_delegate_path(&self, delegate_path: &PathFragment) -> PathFragment {
        delegate_path.clone()
    }
}

/// A file system that delegates all operations to another one, paths unchanged.
// Java: com/google/devtools/build/lib/vfs/DelegateFileSystem.java:36 DelegateFileSystem
pub type DelegateFileSystem = PathTransformingDelegateFileSystem<NoPathTransform>;

impl DelegateFileSystem {
    // Java: com/google/devtools/build/lib/vfs/DelegateFileSystem.java:38 DelegateFileSystem.<init>
    pub fn of(delegate_fs: FileSystemRef) -> DelegateFileSystem {
        PathTransformingDelegateFileSystem::new(delegate_fs, NoPathTransform)
    }
}
