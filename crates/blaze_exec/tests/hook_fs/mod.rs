//! `CustomInMemoryFileSystem` of the sandbox tests (`SandboxHelpersTest`,
//! `AbstractContainerizingSandboxedSpawnTest`'s `MultipleDeviceFS`): the real file system, with
//! `renameTo` failing on request and an optional hook before `setExecutable`.
#![allow(dead_code)]

use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use blaze_vfs::{DigestHashFunction, Dirent, FileStatus, FileSystem, PathFragment, UnixFileSystem};

/// `CustomInMemoryFileSystem`: the real file system, with `renameTo` failing on request and an
/// optional hook before `setExecutable`.
pub struct HookFs {
    pub inner: UnixFileSystem,
    pub forbid_rename_to: AtomicBool,
    #[allow(clippy::type_complexity)]
    pub set_executable_hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// `SingleBuildFileCacheTest`'s `digestOverrides`: `getDigest` of these paths answers the
    /// given bytes without reading the file.
    pub digest_overrides: Mutex<std::collections::HashMap<String, Vec<u8>>>,
}

impl std::fmt::Debug for HookFs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HookFs")
    }
}

impl HookFs {
    pub fn new() -> HookFs {
        HookFs {
            inner: UnixFileSystem::new(DigestHashFunction::Sha256),
            forbid_rename_to: AtomicBool::new(false),
            set_executable_hook: Mutex::new(None),
            digest_overrides: Mutex::new(std::collections::HashMap::new()),
        }
    }
}

impl FileSystem for HookFs {
    // CustomInMemoryFileSystem inherits InMemoryFileSystem's; the stand-in forwards to the real
    // file system.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:624 InMemoryFileSystem.createReadWriteByteChannel
    fn create_read_write_byte_channel(
        &self,
        path: &blaze_vfs::PathFragment,
    ) -> std::io::Result<Box<dyn blaze_vfs::SeekableByteChannel>> {
        self.inner.create_read_write_byte_channel(path)
    }
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:649 InMemoryFileSystem.getxattr
    fn getxattr(
        &self,
        path: &blaze_vfs::PathFragment,
        name: &str,
        follow_symlinks: bool,
    ) -> std::io::Result<Option<Vec<u8>>> {
        self.inner.getxattr(path, name, follow_symlinks)
    }
    fn get_digest_function(&self) -> DigestHashFunction {
        self.inner.get_digest_function()
    }
    // Java: src/test/java/com/google/devtools/build/lib/exec/SingleBuildFileCacheTest.java:64 SingleBuildFileCacheTest.setUp (getDigest)
    fn get_digest(&self, path: &PathFragment) -> io::Result<Vec<u8>> {
        let digest_override = self
            .digest_overrides
            .lock()
            .unwrap()
            .get(path.get_path_string())
            .cloned();
        match digest_override {
            Some(digest) => Ok(digest),
            None => self.inner.get_digest(path),
        }
    }
    fn supports_modifications(&self, path: &PathFragment) -> bool {
        self.inner.supports_modifications(path)
    }
    fn supports_symbolic_links_natively(&self, path: &PathFragment) -> bool {
        self.inner.supports_symbolic_links_natively(path)
    }
    fn supports_hard_links_natively(&self, path: &PathFragment) -> bool {
        self.inner.supports_hard_links_natively(path)
    }
    fn may_be_case_or_normalization_insensitive(&self) -> bool {
        self.inner.may_be_case_or_normalization_insensitive()
    }
    fn create_directory(&self, path: &PathFragment) -> io::Result<bool> {
        self.inner.create_directory(path)
    }
    fn create_directory_and_parents(&self, path: &PathFragment) -> io::Result<()> {
        self.inner.create_directory_and_parents(path)
    }
    fn get_file_size(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<i64> {
        self.inner.get_file_size(path, follow_symlinks)
    }
    fn delete(&self, path: &PathFragment) -> io::Result<bool> {
        self.inner.delete(path)
    }
    fn get_last_modified_time(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<i64> {
        self.inner.get_last_modified_time(path, follow_symlinks)
    }
    fn set_last_modified_time(&self, path: &PathFragment, new_time: i64) -> io::Result<()> {
        self.inner.set_last_modified_time(path, new_time)
    }
    fn resolve_one_link(&self, path: &PathFragment) -> io::Result<Option<PathFragment>> {
        self.inner.resolve_one_link(path)
    }
    fn stat(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<FileStatus> {
        self.inner.stat(path, follow_symlinks)
    }
    fn stat_metadata(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<Option<std::sync::Arc<dyn blaze_vfs::StatMetadata>>> {
        self.inner.stat_metadata(path, follow_symlinks)
    }
    fn stat_if_found(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<Option<FileStatus>> {
        self.inner.stat_if_found(path, follow_symlinks)
    }
    fn create_symbolic_link(
        &self,
        link_path: &PathFragment,
        target_fragment: &PathFragment,
    ) -> io::Result<()> {
        self.inner.create_symbolic_link(link_path, target_fragment)
    }
    fn read_symbolic_link(&self, path: &PathFragment) -> io::Result<PathFragment> {
        self.inner.read_symbolic_link(path)
    }
    fn exists(&self, path: &PathFragment, follow_symlinks: bool) -> bool {
        self.inner.exists(path, follow_symlinks)
    }
    fn get_directory_entries(&self, path: &PathFragment) -> io::Result<Vec<String>> {
        self.inner.get_directory_entries(path)
    }
    fn readdir(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<Vec<Dirent>> {
        self.inner.readdir(path, follow_symlinks)
    }
    fn is_readable(&self, path: &PathFragment) -> io::Result<bool> {
        self.inner.is_readable(path)
    }
    fn set_readable(&self, path: &PathFragment, readable: bool) -> io::Result<()> {
        self.inner.set_readable(path, readable)
    }
    fn is_writable(&self, path: &PathFragment) -> io::Result<bool> {
        self.inner.is_writable(path)
    }
    fn set_writable(&self, path: &PathFragment, writable: bool) -> io::Result<()> {
        self.inner.set_writable(path, writable)
    }
    fn is_executable(&self, path: &PathFragment) -> io::Result<bool> {
        self.inner.is_executable(path)
    }
    fn set_executable(&self, path: &PathFragment, executable: bool) -> io::Result<()> {
        let hook = self.set_executable_hook.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook();
        }
        self.inner.set_executable(path, executable)
    }
    fn chmod(&self, path: &PathFragment, mode: u32) -> io::Result<()> {
        self.inner.chmod(path, mode)
    }
    fn get_input_stream(&self, path: &PathFragment) -> io::Result<Box<dyn Read + Send>> {
        self.inner.get_input_stream(path)
    }
    fn get_output_stream(
        &self,
        path: &PathFragment,
        append: bool,
        internal: bool,
    ) -> io::Result<Box<dyn Write + Send>> {
        self.inner.get_output_stream(path, append, internal)
    }
    fn rename_to(&self, source_path: &PathFragment, target_path: &PathFragment) -> io::Result<()> {
        if self.forbid_rename_to.load(Ordering::SeqCst) {
            return Err(io::Error::other("error injected by test"));
        }
        self.inner.rename_to(source_path, target_path)
    }
    fn create_fs_dependent_hard_link(
        &self,
        link_path: &PathFragment,
        original_path: &PathFragment,
    ) -> io::Result<()> {
        self.inner
            .create_fs_dependent_hard_link(link_path, original_path)
    }
}
