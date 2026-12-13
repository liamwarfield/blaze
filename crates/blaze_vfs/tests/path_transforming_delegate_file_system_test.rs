//! Port of `src/test/java/com/google/devtools/build/lib/vfs/PathTransformingDelegateFileSystemTest.java`:
//! every method of the file system that takes a path calls the delegate with the rewritten path.
//!
//! Java finds the methods by reflection (every non-static, non-final method of `FileSystem` with
//! a `PathFragment` parameter) and checks them on a Mockito mock; here the methods of the
//! `FileSystem` trait are listed by hand and the delegate records each call.

use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};

use blaze_vfs::path_transforming_delegate_file_system::{
    PathTransformer, PathTransformingDelegateFileSystem,
};
use blaze_vfs::{
    DigestHashFunction, Dirent, FileStatus, FileSystem, FileSystemRef, PathFragment,
    SeekableByteChannel, StatMetadata,
};

/// `mock(FileSystem.class)`: records each call with its path arguments and answers with
/// defaults; `readSymbolicLink` and `resolveSymbolicLinks` answer what the test stubs.
#[derive(Debug, Default)]
struct RecordingFileSystem {
    calls: Mutex<Vec<(&'static str, Vec<PathFragment>)>>,
    stubbed_link: Mutex<Option<PathFragment>>,
}

impl RecordingFileSystem {
    fn record(&self, method: &'static str, paths: &[&PathFragment]) {
        self.calls
            .lock()
            .unwrap()
            .push((method, paths.iter().map(|p| (*p).clone()).collect()));
    }

    fn take_calls(&self) -> Vec<(&'static str, Vec<PathFragment>)> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }

    fn link(&self) -> io::Result<PathFragment> {
        Ok(self
            .stubbed_link
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(PathFragment::empty_fragment))
    }
}

fn status() -> FileStatus {
    FileStatus::new(0o100644, 0, 0, 0, 0)
}

impl FileSystem for RecordingFileSystem {
    fn get_digest_function(&self) -> DigestHashFunction {
        DigestHashFunction::Sha256
    }
    fn supports_modifications(&self, path: &PathFragment) -> bool {
        self.record("supportsModifications", &[path]);
        false
    }
    fn supports_symbolic_links_natively(&self, path: &PathFragment) -> bool {
        self.record("supportsSymbolicLinksNatively", &[path]);
        false
    }
    fn supports_hard_links_natively(&self, path: &PathFragment) -> bool {
        self.record("supportsHardLinksNatively", &[path]);
        false
    }
    fn may_be_case_or_normalization_insensitive(&self) -> bool {
        false
    }
    fn create_directory(&self, path: &PathFragment) -> io::Result<bool> {
        self.record("createDirectory", &[path]);
        Ok(false)
    }
    fn create_directory_and_parents(&self, path: &PathFragment) -> io::Result<()> {
        self.record("createDirectoryAndParents", &[path]);
        Ok(())
    }
    fn get_file_size(&self, path: &PathFragment, _follow_symlinks: bool) -> io::Result<i64> {
        self.record("getFileSize", &[path]);
        Ok(0)
    }
    fn delete(&self, path: &PathFragment) -> io::Result<bool> {
        self.record("delete", &[path]);
        Ok(false)
    }
    fn delete_tree(&self, path: &PathFragment) -> io::Result<()> {
        self.record("deleteTree", &[path]);
        Ok(())
    }
    fn delete_trees_below(&self, dir: &PathFragment) -> io::Result<()> {
        self.record("deleteTreesBelow", &[dir]);
        Ok(())
    }
    fn get_last_modified_time(
        &self,
        path: &PathFragment,
        _follow_symlinks: bool,
    ) -> io::Result<i64> {
        self.record("getLastModifiedTime", &[path]);
        Ok(0)
    }
    fn set_last_modified_time(&self, path: &PathFragment, _new_time: i64) -> io::Result<()> {
        self.record("setLastModifiedTime", &[path]);
        Ok(())
    }
    fn get_fast_digest(&self, path: &PathFragment) -> io::Result<Option<Vec<u8>>> {
        self.record("getFastDigest", &[path]);
        Ok(None)
    }
    fn get_digest(&self, path: &PathFragment) -> io::Result<Vec<u8>> {
        self.record("getDigest", &[path]);
        Ok(Vec::new())
    }
    fn resolve_one_link(&self, path: &PathFragment) -> io::Result<Option<PathFragment>> {
        self.record("resolveOneLink", &[path]);
        Ok(None)
    }
    fn resolve_symbolic_links(&self, path: &PathFragment) -> io::Result<PathFragment> {
        self.record("resolveSymbolicLinks", &[path]);
        self.link()
    }
    fn stat(&self, path: &PathFragment, _follow_symlinks: bool) -> io::Result<FileStatus> {
        self.record("stat", &[path]);
        Ok(status())
    }
    fn stat_metadata(
        &self,
        path: &PathFragment,
        _follow_symlinks: bool,
    ) -> io::Result<Option<Arc<dyn StatMetadata>>> {
        self.record("statMetadata", &[path]);
        Ok(None)
    }
    fn stat_nullable(&self, path: &PathFragment, _follow_symlinks: bool) -> Option<FileStatus> {
        self.record("statNullable", &[path]);
        None
    }
    fn stat_if_found(
        &self,
        path: &PathFragment,
        _follow_symlinks: bool,
    ) -> io::Result<Option<FileStatus>> {
        self.record("statIfFound", &[path]);
        Ok(None)
    }
    fn is_file(&self, path: &PathFragment, _follow_symlinks: bool) -> bool {
        self.record("isFile", &[path]);
        false
    }
    fn is_special_file(&self, path: &PathFragment, _follow_symlinks: bool) -> bool {
        self.record("isSpecialFile", &[path]);
        false
    }
    fn is_symbolic_link(&self, path: &PathFragment) -> bool {
        self.record("isSymbolicLink", &[path]);
        false
    }
    fn is_directory(&self, path: &PathFragment, _follow_symlinks: bool) -> bool {
        self.record("isDirectory", &[path]);
        false
    }
    fn create_symbolic_link(
        &self,
        link_path: &PathFragment,
        target_fragment: &PathFragment,
    ) -> io::Result<()> {
        self.record("createSymbolicLink", &[link_path, target_fragment]);
        Ok(())
    }
    fn read_symbolic_link(&self, path: &PathFragment) -> io::Result<PathFragment> {
        self.record("readSymbolicLink", &[path]);
        self.link()
    }
    fn read_symbolic_link_unchecked(&self, path: &PathFragment) -> io::Result<PathFragment> {
        self.record("readSymbolicLinkUnchecked", &[path]);
        Ok(PathFragment::empty_fragment())
    }
    fn exists(&self, path: &PathFragment, _follow_symlinks: bool) -> bool {
        self.record("exists", &[path]);
        false
    }
    fn get_directory_entries(&self, path: &PathFragment) -> io::Result<Vec<String>> {
        self.record("getDirectoryEntries", &[path]);
        Ok(Vec::new())
    }
    fn readdir(&self, path: &PathFragment, _follow_symlinks: bool) -> io::Result<Vec<Dirent>> {
        self.record("readdir", &[path]);
        Ok(Vec::new())
    }
    fn is_readable(&self, path: &PathFragment) -> io::Result<bool> {
        self.record("isReadable", &[path]);
        Ok(false)
    }
    fn set_readable(&self, path: &PathFragment, _readable: bool) -> io::Result<()> {
        self.record("setReadable", &[path]);
        Ok(())
    }
    fn is_writable(&self, path: &PathFragment) -> io::Result<bool> {
        self.record("isWritable", &[path]);
        Ok(false)
    }
    fn set_writable(&self, path: &PathFragment, _writable: bool) -> io::Result<()> {
        self.record("setWritable", &[path]);
        Ok(())
    }
    fn is_executable(&self, path: &PathFragment) -> io::Result<bool> {
        self.record("isExecutable", &[path]);
        Ok(false)
    }
    fn set_executable(&self, path: &PathFragment, _executable: bool) -> io::Result<()> {
        self.record("setExecutable", &[path]);
        Ok(())
    }
    fn chmod(&self, path: &PathFragment, _mode: u32) -> io::Result<()> {
        self.record("chmod", &[path]);
        Ok(())
    }
    fn get_input_stream(&self, path: &PathFragment) -> io::Result<Box<dyn Read + Send>> {
        self.record("getInputStream", &[path]);
        Ok(Box::new(io::empty()))
    }
    fn get_output_stream(
        &self,
        path: &PathFragment,
        _append: bool,
        _internal: bool,
    ) -> io::Result<Box<dyn Write + Send>> {
        self.record("getOutputStream", &[path]);
        Ok(Box::new(io::sink()))
    }
    fn create_read_write_byte_channel(
        &self,
        path: &PathFragment,
    ) -> io::Result<Box<dyn SeekableByteChannel>> {
        self.record("createReadWriteByteChannel", &[path]);
        // Mockito's default answer is null; the test reads only the recorded call.
        Err(io::Error::other("mock"))
    }
    fn rename_to(&self, source_path: &PathFragment, target_path: &PathFragment) -> io::Result<()> {
        self.record("renameTo", &[source_path, target_path]);
        Ok(())
    }
    fn create_hard_link(
        &self,
        link_path: &PathFragment,
        original_path: &PathFragment,
    ) -> io::Result<()> {
        self.record("createHardLink", &[link_path, original_path]);
        Ok(())
    }
    fn create_fs_dependent_hard_link(
        &self,
        link_path: &PathFragment,
        original_path: &PathFragment,
    ) -> io::Result<()> {
        self.record("createFSDependentHardLink", &[link_path, original_path]);
        Ok(())
    }
    fn create_temp_directory(
        &self,
        parent: &PathFragment,
        _prefix: &str,
    ) -> io::Result<PathFragment> {
        self.record("createTempDirectory", &[parent]);
        Ok(PathFragment::empty_fragment())
    }
}

/// `TestDelegateFileSystem`: `/original/...` is `/transformed/...` of the delegate.
#[derive(Debug)]
struct TestTransform;

impl PathTransformer for TestTransform {
    fn to_delegate_path(&self, path: &PathFragment) -> PathFragment {
        PathFragment::create("/transformed")
            .get_relative(&path.relative_to(&PathFragment::create("/original")))
    }
    fn from_delegate_path(&self, delegate_path: &PathFragment) -> PathFragment {
        PathFragment::create("/original")
            .get_relative(&delegate_path.relative_to(&PathFragment::create("/transformed")))
    }
}

struct Fixture {
    delegate: Arc<RecordingFileSystem>,
    file_system: PathTransformingDelegateFileSystem<TestTransform>,
}

fn set_up() -> Fixture {
    let delegate = Arc::new(RecordingFileSystem::default());
    let file_system =
        PathTransformingDelegateFileSystem::new(delegate.clone() as FileSystemRef, TestTransform);
    Fixture {
        delegate,
        file_system,
    }
}

/// `pathAndDefaultArgs(method, path)`: the i-th parameter of a path is `path` with the base name
/// suffixed by i.
fn path_arg(path: &str, i: usize) -> PathFragment {
    let path = PathFragment::create(path);
    path.replace_name(&format!("{}{i}", path.get_base_name()))
        .unwrap()
}

type Call = fn(&dyn FileSystem, &str);

/// The methods of `FileSystem` with a path parameter, but those of `IGNORED` (`getPath`,
/// `readSymbolicLink`, `resolveSymbolicLinks`, `createSymbolicLink`), each called with
/// `pathAndDefaultArgs`.
fn simple_path_methods() -> Vec<(&'static str, Call)> {
    vec![
        ("supportsModifications", |fs, a| {
            fs.supports_modifications(&path_arg(a, 0));
        }),
        ("supportsSymbolicLinksNatively", |fs, a| {
            fs.supports_symbolic_links_natively(&path_arg(a, 0));
        }),
        ("supportsHardLinksNatively", |fs, a| {
            fs.supports_hard_links_natively(&path_arg(a, 0));
        }),
        ("createDirectory", |fs, a| {
            let _ = fs.create_directory(&path_arg(a, 0));
        }),
        ("createDirectoryAndParents", |fs, a| {
            let _ = fs.create_directory_and_parents(&path_arg(a, 0));
        }),
        ("getFileSize", |fs, a| {
            let _ = fs.get_file_size(&path_arg(a, 0), false);
        }),
        ("delete", |fs, a| {
            let _ = fs.delete(&path_arg(a, 0));
        }),
        ("deleteTree", |fs, a| {
            let _ = fs.delete_tree(&path_arg(a, 0));
        }),
        ("deleteTreesBelow", |fs, a| {
            let _ = fs.delete_trees_below(&path_arg(a, 0));
        }),
        ("getLastModifiedTime", |fs, a| {
            let _ = fs.get_last_modified_time(&path_arg(a, 0), false);
        }),
        ("setLastModifiedTime", |fs, a| {
            let _ = fs.set_last_modified_time(&path_arg(a, 0), 0);
        }),
        ("getFastDigest", |fs, a| {
            let _ = fs.get_fast_digest(&path_arg(a, 0));
        }),
        ("getDigest", |fs, a| {
            let _ = fs.get_digest(&path_arg(a, 0));
        }),
        ("resolveOneLink", |fs, a| {
            let _ = fs.resolve_one_link(&path_arg(a, 0));
        }),
        ("stat", |fs, a| {
            let _ = fs.stat(&path_arg(a, 0), false);
        }),
        ("statMetadata", |fs, a| {
            let _ = fs.stat_metadata(&path_arg(a, 0), false);
        }),
        ("statNullable", |fs, a| {
            let _ = fs.stat_nullable(&path_arg(a, 0), false);
        }),
        ("statIfFound", |fs, a| {
            let _ = fs.stat_if_found(&path_arg(a, 0), false);
        }),
        ("isFile", |fs, a| {
            fs.is_file(&path_arg(a, 0), false);
        }),
        ("isSpecialFile", |fs, a| {
            fs.is_special_file(&path_arg(a, 0), false);
        }),
        ("isSymbolicLink", |fs, a| {
            fs.is_symbolic_link(&path_arg(a, 0));
        }),
        ("isDirectory", |fs, a| {
            fs.is_directory(&path_arg(a, 0), false);
        }),
        ("readSymbolicLinkUnchecked", |fs, a| {
            let _ = fs.read_symbolic_link_unchecked(&path_arg(a, 0));
        }),
        ("exists", |fs, a| {
            fs.exists(&path_arg(a, 0), false);
        }),
        ("getDirectoryEntries", |fs, a| {
            let _ = fs.get_directory_entries(&path_arg(a, 0));
        }),
        ("readdir", |fs, a| {
            let _ = fs.readdir(&path_arg(a, 0), false);
        }),
        ("isReadable", |fs, a| {
            let _ = fs.is_readable(&path_arg(a, 0));
        }),
        ("setReadable", |fs, a| {
            let _ = fs.set_readable(&path_arg(a, 0), false);
        }),
        ("isWritable", |fs, a| {
            let _ = fs.is_writable(&path_arg(a, 0));
        }),
        ("setWritable", |fs, a| {
            let _ = fs.set_writable(&path_arg(a, 0), false);
        }),
        ("isExecutable", |fs, a| {
            let _ = fs.is_executable(&path_arg(a, 0));
        }),
        ("setExecutable", |fs, a| {
            let _ = fs.set_executable(&path_arg(a, 0), false);
        }),
        ("chmod", |fs, a| {
            let _ = fs.chmod(&path_arg(a, 0), 0);
        }),
        ("getInputStream", |fs, a| {
            let _ = fs.get_input_stream(&path_arg(a, 0));
        }),
        ("getOutputStream", |fs, a| {
            let _ = fs.get_output_stream(&path_arg(a, 0), false, false);
        }),
        ("createReadWriteByteChannel", |fs, a| {
            let _ = fs.create_read_write_byte_channel(&path_arg(a, 0));
        }),
        ("renameTo", |fs, a| {
            let _ = fs.rename_to(&path_arg(a, 0), &path_arg(a, 1));
        }),
        ("createHardLink", |fs, a| {
            let _ = fs.create_hard_link(&path_arg(a, 0), &path_arg(a, 1));
        }),
        ("createFSDependentHardLink", |fs, a| {
            let _ = fs.create_fs_dependent_hard_link(&path_arg(a, 0), &path_arg(a, 1));
        }),
        ("createTempDirectory", |fs, a| {
            let _ = fs.create_temp_directory(&path_arg(a, 0), "");
        }),
    ]
}

#[test]
fn simple_path_method_calls_delegate_with_rewritten_path() {
    let mut failures = Vec::new();
    for (method, call) in simple_path_methods() {
        let f = set_up();
        call(&f.file_system, "/original/dir/file");
        // method.invoke(verify(delegateFileSystem), pathAndDefaultArgs(method, transformed));
        // verifyNoMoreInteractions(delegateFileSystem)
        let calls = f.delegate.take_calls();
        let transformed = RecordingFileSystem::default();
        call(&transformed, "/transformed/dir/file");
        let expected = transformed.take_calls();
        if calls != expected {
            failures.push(format!("{method}: {calls:?}, expected {expected:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn read_symbolic_link_calls_delegate_with_rewritten_path_and_transforms_it_back() {
    let f = set_up();
    let path = PathFragment::create("/original/dir/file");
    *f.delegate.stubbed_link.lock().unwrap() = Some(PathFragment::create("/transformed/resolved"));

    let resolved_path = f.file_system.read_symbolic_link(&path).unwrap();

    assert_eq!(resolved_path, PathFragment::create("/original/resolved"));
    assert_eq!(
        f.delegate.take_calls(),
        vec![(
            "readSymbolicLink",
            vec![PathFragment::create("/transformed/dir/file")]
        )]
    );
}

#[test]
fn resolve_symbolic_links_calls_delegate_with_rewritten_path_and_transforms_it_back() {
    let f = set_up();
    let path = PathFragment::create("/original/dir/file");
    *f.delegate.stubbed_link.lock().unwrap() = Some(PathFragment::create("/transformed/resolved"));

    let resolved_path = f.file_system.resolve_symbolic_links(&path).unwrap();

    // PORT: the trait returns the path's fragment; Java's `getFileSystem()` is the file system
    // the caller resolved on.
    assert_eq!(resolved_path, PathFragment::create("/original/resolved"));
    assert_eq!(
        f.delegate.take_calls(),
        vec![(
            "resolveSymbolicLinks",
            vec![PathFragment::create("/transformed/dir/file")]
        )]
    );
}

#[test]
fn create_symbolic_link_calls_delegate_with_rewritten_path_not_target() {
    let f = set_up();
    let target = PathFragment::create("/original/target");

    f.file_system
        .create_symbolic_link(&PathFragment::create("/original/dir/file"), &target)
        .unwrap();

    assert_eq!(
        f.delegate.take_calls(),
        vec![(
            "createSymbolicLink",
            vec![PathFragment::create("/transformed/dir/file"), target]
        )]
    );
}

#[test]
#[should_panic(expected = "IllegalArgumentException: Digest function mismatch")]
fn set_delegate_fs_with_another_digest_function_fails() {
    // PORT: not in the Java test; `setDelegateFs`'s checkArgument.
    let file_system = PathTransformingDelegateFileSystem::with_digest_function(
        DigestHashFunction::Sha1,
        TestTransform,
    );
    file_system.set_delegate_fs(Arc::new(RecordingFileSystem::default()));
}
