//! `SingleBuildFileCacheTest.testUnreadableFileWhenFileSystemSupportsDigest`: the test of
//! `SingleBuildFileCacheTest` that needs a file system whose `getDigest` is overridden (the other
//! tests run in `src/exec/single_build_file_cache.rs`).
//!
//! PORT: Java uses an `InMemoryFileSystem` subclass rooted at `/`; this test uses the real file
//! system (`HookFs`, whose `getFastDigest` answers nothing, as Java's override does) under a
//! fresh temporary directory as the exec root.

use std::sync::Arc;

use blaze_exec::actions::{ActionInputRef, BasicActionInput, InputMetadataProvider};
use blaze_exec::exec::single_build_file_cache::SingleBuildFileCache;
use blaze_vfs::{FileSystemExt, FileSystemRef, PathFragment};

mod hook_fs;
use hook_fs::HookFs;

// Java: src/test/java/com/google/devtools/build/lib/exec/SingleBuildFileCacheTest.java:122 SingleBuildFileCacheTest.testUnreadableFileWhenFileSystemSupportsDigest
#[test]
fn test_unreadable_file_when_file_system_supports_digest() {
    let dir = tempfile::tempdir().unwrap();
    let hook_fs = Arc::new(HookFs::new());
    let fs: FileSystemRef = hook_fs.clone();
    let exec_root = fs.get_path(dir.path().to_str().unwrap());
    let under_test =
        SingleBuildFileCache::new(exec_root.clone(), PathFragment::create("dummy-output-path"));
    let expected_digest = b"expected".to_vec();
    let file = exec_root.get_relative(&PathFragment::create("unreadable"));
    hook_fs
        .digest_overrides
        .lock()
        .unwrap()
        .insert(file.get_path_string().to_string(), expected_digest.clone());

    let input = ActionInputRef::new(BasicActionInput::from_path("unreadable"));
    std::fs::write(file.get_path_string(), b"").unwrap();
    file.chmod(0).unwrap();
    let actual_digest = under_test
        .get_input_metadata(&input)
        .unwrap()
        .unwrap()
        .get_digest()
        .map(<[u8]>::to_vec);
    assert_eq!(actual_digest, Some(expected_digest));
}
