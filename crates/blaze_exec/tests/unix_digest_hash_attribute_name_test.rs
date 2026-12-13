//! `UnixDigestHashAttributeNameTest.testFoo` (src/test/java/com/google/devtools/build/lib/unix).
//! It calls `DigestUtils.getDigestWithManualFallback`, which lives in this crate; the test's
//! file system (`FakeAttributeFileSystem`) and the tests it inherits from `FileSystemTest` are in
//! blaze_vfs (`blaze_vfs::testing`, `crates/blaze_vfs/tests/unix_digest_hash_attribute_name_test.rs`).

use blaze_exec::actions::cache::digest_utils::DigestUtils;
use blaze_vfs::testing::{FAKE_DIGEST, FakeAttributeFileSystem};
use blaze_vfs::{DigestHashFunction, FileSystemExt};

/// `DigestHashFunction.getPossibleHashFunctions()`: FileSystemTest runs each test once per hash
/// function (`@TestParameter(valuesProvider = DigestHashFunctionsProvider.class)`).
const POSSIBLE_HASH_FUNCTIONS: [DigestHashFunction; 2] =
    [DigestHashFunction::Sha1, DigestHashFunction::Sha256];

// Java: src/test/java/com/google/devtools/build/lib/unix/UnixDigestHashAttributeNameTest.java:41 UnixDigestHashAttributeNameTest.testFoo
#[test]
fn test_foo() {
    for digest_hash_function in POSSIBLE_HASH_FUNCTIONS {
        // FileSystemTest.createDirectories: testFS = getFreshFileSystem(digestHashFunction);
        // workingDir = testFS.getPath(getTestTmpDir()).
        let fake = FakeAttributeFileSystem::new(digest_hash_function);
        let tmp = tempfile::tempdir().unwrap();
        let working_dir = fake
            .file_system()
            .get_path(&format!("{}/testdir", tmp.path().to_str().unwrap()));
        working_dir.create_directory_and_parents().unwrap();
        // absolutize("myfile")
        let myfile = working_dir.get_relative_str("myfile");

        // Instead of actually trying to access this file, a call to getxattr() should be made. We
        // intercept this call and return a fake extended attribute value, thereby causing the
        // checksum computation to be skipped entirely.
        // DigestUtils.getDigestWithManualFallback(absolutize("myfile"), SyscallCache.NO_CACHE)
        assert_eq!(
            DigestUtils::get_digest_with_manual_fallback(&myfile).unwrap(),
            FAKE_DIGEST
        );
        // The fake getxattr's assertThat(path).isEqualTo(absolutize("myfile").asFragment())
        // (UnixDigestHashAttributeNameTest.java:56).
        assert_eq!(
            fake.getxattr_paths(),
            [myfile.as_fragment().get_path_string().to_owned()]
        );
    }
}
