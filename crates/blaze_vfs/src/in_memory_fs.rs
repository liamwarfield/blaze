//! `lib/vfs/inmemoryfs` (`InMemoryFileSystem` and its node classes).
//!
//! The general class is not ported. A Bazel server creates in-memory file systems in six
//! production places at the pin, and each has its own port here:
//! - `ConfiguredRuleClassProvider.BundledFileSystem` (the bundled builtins .bzl files):
//!   `blaze_sky_loading::bundled_fs`;
//! - `RemoteActionFileSystem.RemoteInMemoryFileSystem` (the remote output tree):
//!   `blaze_exec::exec::remote_action_file_system`;
//! - `RemoteExternalOverlayFileSystem` (a `RemoteInMemoryFileSystem` for the remote repository
//!   contents cache): `blaze_repo_rules` and `blaze_runtime`;
//! - `ModuleFileFunction.maybePatchModuleFile` (the `single_version_override` patches applied to a
//!   copy of MODULE.bazel at `/module`): a temporary directory, with Java's `/module` path in the
//!   messages (`blaze_bzlmod::skyframe::module_file_function`);
//! - `BuildStartingEvent.usesInMemoryFileSystem` has no reader, and `ExternalFilesHelper` and
//!   `SerializationRegistrySetupHelpers` name the class in comments only.
//!
//! Blaze's tests run on the Unix file system in a temporary directory, and a test that needs an
//! injected failure wraps the file system or the glob's `FilesystemOps`.

// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): FileInfo.isDirectory, FileInfo.isSymbolicLink, FileInfo.isFile, FileInfo.isSpecialFile
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): FileInfo.createReadWriteByteChannel, FileInfo.getxattr
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryContentInfo.isDirectory, InMemoryContentInfo.isSymbolicLink, InMemoryContentInfo.isFile, InMemoryContentInfo.isSpecialFile
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryContentInfo.getLastModifiedTime, InMemoryContentInfo.getLastChangeTime, InMemoryContentInfo.getNodeId, InMemoryContentInfo.getPermissions
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryContentInfo.inodeOrThrow, InMemoryContentInfo.isReadable, InMemoryContentInfo.setReadable, InMemoryContentInfo.isWritable
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryContentInfo.setWritable, InMemoryContentInfo.isExecutable, InMemoryContentInfo.setExecutable, InMemoryContentInfo.checkPermissions
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryContentInfo.updatePermissions, InMemoryContentInfo.asDirectory
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryDirectoryInfo.getChild, InMemoryDirectoryInfo.getAllChildren, InMemoryDirectoryInfo.isDirectory, InMemoryDirectoryInfo.isSymbolicLink
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryDirectoryInfo.isFile, InMemoryDirectoryInfo.isSpecialFile, InMemoryDirectoryInfo.getSize, InMemoryDirectoryInfo.asDirectory
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryFileInfo.getSize, InMemoryFileInfo.getxattr, InMemoryFileInfo.getFastDigest, InMemoryFileInfo.getInputStream
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryFileInfo.getOutputStream, InMemoryFileInfo.createReadWriteByteChannel, InMemoryFileInfo.ensureOpen, InMemoryFileInfo.ensureReadable
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryFileInfo.ensureWritable, InMemoryFileInfo.checkSize, InMemoryFileInfo.maybeGrow, InMemoryFileInfo.isOpen
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryFileInfo.close, InMemoryFileInfo.read, InMemoryFileInfo.write, InMemoryFileInfo.position
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryFileInfo.size, InMemoryFileInfo.truncate
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryFileSystem.inodeOrThrow, InMemoryFileSystem.getFileSystemType, InMemoryFileSystem.newFile, InMemoryFileSystem.createDirectory
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryFileSystem.createReadWriteByteChannel, InMemoryFileSystem.getxattr, InMemoryFileSystem.getOutputStream, InMemoryFileSystem.baseNameOrWindowsDrive
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryLinkInfo.isDirectory, InMemoryLinkInfo.isSymbolicLink, InMemoryLinkInfo.isFile, InMemoryLinkInfo.isSpecialFile
// PORT: skipped, the general in-memory file system (each production user has its own port, see the module docs; tests use the Unix file system): InMemoryLinkInfo.getLinkContent, InMemoryLinkInfo.getNormalizedLinkContent, InMemoryLinkInfo.toString

// Other classes of `lib/vfs` that a Bazel server does not use.
// PORT: skipped, unused at the pin (no other class refers to it): ReadonlyFileSystem.modificationException, ReadonlyFileSystem.getOutputStream, ReadonlyFileSystem.createReadWriteByteChannel
// PORT: skipped, unused at the pin (no other class refers to it): ReadonlyFileSystem.setReadable, ReadonlyFileSystem.setWritable, ReadonlyFileSystem.setExecutable
// PORT: skipped, unused at the pin (no other class refers to it): ReadonlyFileSystem.supportsModifications, ReadonlyFileSystem.supportsSymbolicLinksNatively
// PORT: skipped, unused at the pin (no other class refers to it): ReadonlyFileSystem.supportsHardLinksNatively, ReadonlyFileSystem.createDirectory, ReadonlyFileSystem.createDirectoryAndParents
// PORT: skipped, unused at the pin (no other class refers to it): ReadonlyFileSystem.createSymbolicLink, ReadonlyFileSystem.createFSDependentHardLink, ReadonlyFileSystem.renameTo
// PORT: skipped, unused at the pin (no other class refers to it): ReadonlyFileSystem.delete, ReadonlyFileSystem.setLastModifiedTime
// PORT: skipped, unused at the pin (no other class refers to it): SearchPath.parse, SearchPath.which
// PORT: skipped, used only by PathTransformingDelegateFileSystem, which nothing uses at the pin: DelegateFileSystem.toDelegatePath, DelegateFileSystem.fromDelegatePath
// PORT: skipped, serialization for remote analysis caching (not ported, ruling 2026-11-19 (1)): FileAccessException.getEncodedClass, FileAccessException.serialize, FileAccessException.deserialize
