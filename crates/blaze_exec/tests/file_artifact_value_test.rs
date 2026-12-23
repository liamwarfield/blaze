//! Port of `skyframe/FileArtifactValueTest.java`, on a temporary directory of the Unix file
//! system instead of Java's in-memory one (the manual clock: see `advance`).

use blaze_exec::actions::FileArtifactValue;
use blaze_exec::actions::file_artifact_value::FileStateType;
use blaze_vfs::{DigestHashFunction, FileSystemExt, PathFragment, UnixFileSystem};

fn to_bytes(hex: &str) -> Vec<u8> {
    hex::decode(hex).unwrap()
}

/// `EqualsTester`: every member equals the members of its group and no member of another group.
/// PORT: `hashCode` has no counterpart (`FileArtifactValue` does not implement `Hash`).
fn test_equals(groups: &[Vec<FileArtifactValue>]) {
    for (i, group) in groups.iter().enumerate() {
        for (j, other_group) in groups.iter().enumerate() {
            for a in group {
                for b in other_group {
                    if i == j {
                        assert_eq!(a, b, "group {i}");
                    } else {
                        assert_ne!(a, b, "groups {i} and {j}");
                    }
                }
            }
        }
    }
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:80 FileArtifactValueTest.testEqualsAndHashCode
#[test]
fn test_equals_and_hash_code() {
    test_equals(&[
        vec![
            FileArtifactValue::create_for_normal_file(
                Some(to_bytes("00112233445566778899AABBCCDDEEFF")),
                /* proxy= */ None,
                1,
            ),
            FileArtifactValue::create_for_normal_file(
                Some(to_bytes("00112233445566778899AABBCCDDEEFF")),
                /* proxy= */ None,
                1,
            ),
        ],
        vec![FileArtifactValue::create_for_normal_file(
            Some(to_bytes("00112233445566778899AABBCCDDEEFF")),
            /* proxy= */ None,
            2,
        )],
        vec![FileArtifactValue::create_for_directory_with_mtime(1)],
        vec![FileArtifactValue::create_for_normal_file(
            Some(to_bytes("FFFFFF00000000000000000000000000")),
            /* proxy= */ None,
            1,
        )],
        vec![
            FileArtifactValue::create_for_directory_with_mtime(2),
            FileArtifactValue::create_for_directory_with_mtime(2),
        ],
        // expireAtEpochMilli doesn't contribute to the equality
        vec![
            FileArtifactValue::create_for_remote_file_with_materialization_data(
                to_bytes("00112233445566778899AABBCCDDEEFF"),
                /* size= */ 1,
                /* location_index= */ 1,
                /* expiration_time= */ Some(1),
                /* in_memory_output= */ false,
            ),
            FileArtifactValue::create_for_remote_file_with_materialization_data(
                to_bytes("00112233445566778899AABBCCDDEEFF"),
                /* size= */ 1,
                /* location_index= */ 1,
                /* expiration_time= */ Some(2),
                /* in_memory_output= */ false,
            ),
        ],
        // A ResolvedSymlinkArtifactValue is not equal to the FileArtifactValue it wraps.
        vec![FileArtifactValue::create_from_existing_with_resolved_path(
            FileArtifactValue::create_for_normal_file(
                Some(to_bytes("00112233445566778899AABBCCDDEEFF")),
                /* proxy= */ None,
                1,
            ),
            PathFragment::create("/some/path"),
        )],
        vec![FileArtifactValue::MissingFileMarker],
        vec![FileArtifactValue::RunfilesTreeMarker],
        // PORT: the `"a string"` group has no counterpart (Rust equality is typed).
    ]);
}

/// A fresh directory of the Unix file system standing for Java's in-memory file system root.
fn scratch_root() -> (tempfile::TempDir, blaze_vfs::Path) {
    let dir = tempfile::tempdir().unwrap();
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    let root = fs.get_path(dir.path().to_str().unwrap());
    (dir, root)
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:190 FileArtifactValueTest.testUnresolvedSymlink
#[test]
fn test_unresolved_symlink() {
    let (_dir, root) = scratch_root();
    // scratchSymlink("/sym", "/some/path")
    let path = root.get_relative_str("sym");
    path.create_symbolic_link_to_fragment(&PathFragment::create("/some/path"))
        .unwrap();
    let value = FileArtifactValue::create_for_unresolved_symlink(&path).unwrap();
    let value2 = FileArtifactValue::create_for_unresolved_symlink(&path).unwrap();
    assert_eq!(value.get_type(), FileStateType::Symlink);
    assert_eq!(value.get_unresolved_symlink_target(), Some("/some/path"));
    test_equals(&[vec![value, value2]]);
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:441 FileArtifactValueTest.testUptodateUnresolvedSymlink
#[test]
fn test_uptodate_unresolved_symlink() {
    let (_dir, root) = scratch_root();
    let path = root.get_relative_str("dir/symlink");
    path.get_parent_directory()
        .unwrap()
        .create_directory_and_parents()
        .unwrap();
    path.create_symbolic_link_to_fragment(&PathFragment::create("target_path"))
        .unwrap();
    let value = FileArtifactValue::create_for_unresolved_symlink(&path).unwrap();

    // PORT: clock.advanceMillis(1) has no counterpart (the digest does not depend on time).
    assert!(!value.was_modified_since_digest(&path).unwrap());

    path.delete().unwrap();
    path.create_symbolic_link_to_fragment(&PathFragment::create("modified_target_path"))
        .unwrap();

    assert!(value.was_modified_since_digest(&path).unwrap());
}

/// The digest is the digest of the target string with its first byte inverted, so a symlink and
/// a file holding the target text differ (`UnresolvedSymlinkArtifactValue.<init>`).
// Java: com/google/devtools/build/lib/actions/FileArtifactValue.java:1149 UnresolvedSymlinkArtifactValue.<init>
#[test]
fn unresolved_symlink_digest_is_tweaked_target_digest() {
    let (_dir, root) = scratch_root();
    let path = root.get_relative_str("sym");
    path.create_symbolic_link_to_fragment(&PathFragment::create("data.txt"))
        .unwrap();
    let value = FileArtifactValue::create_for_unresolved_symlink(&path).unwrap();
    let mut expected = DigestHashFunction::Sha256
        .hash_reader(&mut &b"data.txt"[..])
        .unwrap();
    expected[0] ^= 0xff;
    assert_eq!(value.get_digest(), Some(&expected[..]));
    assert_eq!(value.get_size(), 0);

    // A path that is not a symlink: NotASymlinkException.
    let file = root.get_relative_str("file");
    std::fs::write(file.get_path_string(), "data.txt").unwrap();
    let e = FileArtifactValue::create_for_unresolved_symlink(&file).unwrap_err();
    assert!(blaze_vfs::NotASymlinkException::is(&e), "{e}");
    assert_eq!(
        e.to_string(),
        format!("{} is not a symlink", file.get_path_string())
    );
}
/// `hashString(symlinkTarget, ISO_8859_1)`: the target is an internal string, so its digest is
/// over the target's bytes on disk (`é/ü` = C3 A9 2F C3 BC, and a lone FF stays one byte), not
/// over their UTF-8 re-encoding.
// Java: com/google/devtools/build/lib/actions/FileArtifactValue.java:1157 UnresolvedSymlinkArtifactValue.<init>
#[test]
fn unresolved_symlink_digest_hashes_the_internal_target_bytes() {
    let (_dir, root) = scratch_root();
    for (name, target_bytes) in [
        ("sym1", &b"\xc3\xa9/\xc3\xbc"[..]),
        ("sym2", &b"\xf0\x9f\x90\xb7"[..]),
        ("sym3", &b"a\xffb"[..]),
    ] {
        let target = blaze_util::string_encoding::latin1_decode(target_bytes);
        let path = root.get_relative_str(name);
        path.create_symbolic_link_to_fragment(&PathFragment::create(&target))
            .unwrap();
        let value = FileArtifactValue::create_for_unresolved_symlink(&path).unwrap();
        assert_eq!(value.get_unresolved_symlink_target(), Some(&*target));
        let mut expected = DigestHashFunction::Sha256
            .hash_reader(&mut &target_bytes[..])
            .unwrap();
        expected[0] ^= 0xff;
        assert_eq!(value.get_digest(), Some(&expected[..]));
    }
}

// ---------------------------------------------------------------------------------------------
// The tests on files, directories and their changes.
//
// PORT: Java's in-memory file system takes its timestamps from a manual clock, and the tests
// advance it (`clock.advanceMillis(1)`) so that a change gets a new ctime. Here the files are on
// the Unix file system, whose ctime has the kernel's coarse clock (a few milliseconds), so each
// advance is a sleep longer than that.

/// `clock.advanceMillis(1)`.
fn advance() {
    std::thread::sleep(std::time::Duration::from_millis(20));
}

/// `scratchFile(name, mtime, content)`: a file with the content (Latin-1) and mtime.
fn scratch_file(root: &blaze_vfs::Path, name: &str, mtime: i64, content: &str) -> blaze_vfs::Path {
    let path = root.get_relative_str(name);
    path.get_parent_directory()
        .unwrap()
        .create_directory_and_parents()
        .unwrap();
    write_content(&path, content);
    path.set_last_modified_time(mtime).unwrap();
    path
}

/// `scratchDir(name, mtime)`.
fn scratch_dir(root: &blaze_vfs::Path, name: &str, mtime: i64) -> blaze_vfs::Path {
    let path = root.get_relative_str(name);
    path.create_directory_and_parents().unwrap();
    path.set_last_modified_time(mtime).unwrap();
    path
}

/// `FileSystemUtils.writeContentAsLatin1(path, content)`.
fn write_content(path: &blaze_vfs::Path, content: &str) {
    use std::io::Write;
    let mut out = path.get_output_stream().unwrap();
    out.write_all(content.as_bytes()).unwrap();
    out.flush().unwrap();
}

fn create(path: &blaze_vfs::Path) -> FileArtifactValue {
    FileArtifactValue::create_for_testing(path).unwrap()
}

fn modified(value: &FileArtifactValue, path: &blaze_vfs::Path) -> bool {
    value.was_modified_since_digest(path).unwrap()
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:126 FileArtifactValueTest.testEquality
#[test]
fn test_equality() {
    let (_tmp, root) = scratch_root();
    let path1 = scratch_file(&root, "dir/artifact1", 0, "content");
    let path2 = scratch_file(&root, "dir/artifact2", 0, "content");
    let digest_path = scratch_file(&root, "dir/diffDigest", 0, "1234567");
    let mtime_path = scratch_file(&root, "dir/diffMtime", 1, "content");

    let empty1 = scratch_file(&root, "dir/empty1", 0, "");
    let empty2 = scratch_file(&root, "dir/empty2", 1, "");
    let empty3 = scratch_file(&root, "dir/empty3", 1, "");

    let dir1 = scratch_dir(&root, "dir1", 0);
    let dir2 = scratch_dir(&root, "dir2", 1);
    let dir3 = scratch_dir(&root, "dir3", 1);

    test_equals(&[
        // We check for ctime and inode equality for paths.
        vec![create(&path1)],
        vec![create(&path2)],
        vec![create(&mtime_path)],
        vec![create(&digest_path)],
        vec![create(&empty1)],
        vec![create(&empty2)],
        vec![create(&empty3)],
        // We check for mtime equality for directories.
        vec![create(&dir1)],
        vec![create(&dir2), create(&dir3)],
        // A ResolvedSymlinkArtifactValue is not equal to the FileArtifactValue it wraps.
        vec![FileArtifactValue::create_from_existing_with_resolved_path(
            create(&path1),
            PathFragment::create("/some/path"),
        )],
    ]);
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:160 FileArtifactValueTest.testCtimeInEquality
#[test]
fn test_ctime_in_equality() {
    let (_tmp, root) = scratch_root();
    let path = scratch_file(&root, "dir/artifact1", 0, "content");
    let before = create(&path);
    advance();
    path.chmod(0o777).unwrap();
    let after = create(&path);
    assert_ne!(before, after);
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:170 FileArtifactValueTest.testNoMtimeIfNonemptyFile
#[test]
fn test_no_mtime_if_nonempty_file() {
    let (_tmp, root) = scratch_root();
    let path = scratch_file(&root, "root/non-empty", 1, "abc");
    let value = create(&path);
    assert_eq!(
        value.get_digest(),
        Some(path.get_digest().unwrap().as_slice())
    );
    assert_eq!(value.get_size(), 3);
    // "mtime for non-empty file should not be stored."
    let thrown =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| value.get_modified_time()))
            .unwrap_err();
    let message = thrown.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(
        message.starts_with("UnsupportedOperationException"),
        "{message}"
    );
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:182 FileArtifactValueTest.testDirectory
#[test]
fn test_directory() {
    let (_tmp, root) = scratch_root();
    let path = scratch_dir(&root, "dir", /* mtime= */ 1);
    let value = create(&path);
    assert_eq!(value.get_digest(), None);
    assert_eq!(value.get_modified_time(), 1);
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:200 FileArtifactValueTest.testResolvedSymlinkToFile
#[test]
fn test_resolved_symlink_to_file() {
    let (_tmp, root) = scratch_root();
    let path = scratch_file(&root, "file", 1, "content");
    let delegate = create(&path);
    let value = FileArtifactValue::create_from_existing_with_resolved_path(
        delegate.clone(),
        PathFragment::create("/file"),
    );
    assert_eq!(value.get_type(), FileStateType::RegularFile);
    assert_eq!(
        value.get_resolved_path(),
        Some(&PathFragment::create("/file"))
    );
    assert_eq!(value.get_digest(), delegate.get_digest());
    assert_eq!(value.get_size(), delegate.get_size());
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:213 FileArtifactValueTest.testResolvedSymlinkToDirectory
#[test]
fn test_resolved_symlink_to_directory() {
    let (_tmp, root) = scratch_root();
    let path = scratch_dir(&root, "dir", 1);
    let delegate = create(&path);
    let value = FileArtifactValue::create_from_existing_with_resolved_path(
        delegate.clone(),
        PathFragment::create("/file"),
    );
    assert_eq!(value.get_type(), FileStateType::Directory);
    assert_eq!(
        value.get_resolved_path(),
        Some(&PathFragment::create("/file"))
    );
    assert_eq!(value.get_modified_time(), delegate.get_modified_time());
}

/// The first part of every up-to-date test: a file `content` at mtime 0, its value, and two
/// checks after advancing the clock that it is not modified.
fn uptodate_start(root: &blaze_vfs::Path) -> (blaze_vfs::Path, FileArtifactValue) {
    let path = scratch_file(root, "dir/artifact1", 0, "content");
    let value = create(&path);
    advance();
    assert!(!modified(&value, &path));
    advance();
    assert!(!modified(&value, &path));
    advance();
    (path, value)
}

// Empty files are the same as normal files -- mtime is not stored.
// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:226 FileArtifactValueTest.testEmptyFile
#[test]
fn test_empty_file() {
    let (_tmp, root) = scratch_root();
    let path = scratch_file(&root, "root/empty", 1, "");
    path.set_last_modified_time(1).unwrap();
    let value = create(&path);
    assert_eq!(
        value.get_digest(),
        Some(path.get_digest().unwrap().as_slice())
    );
    assert_eq!(value.get_size(), 0);
    // "mtime for non-empty file should not be stored."
    let thrown =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| value.get_modified_time()))
            .unwrap_err();
    let message = thrown.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(
        message.starts_with("UnsupportedOperationException"),
        "{message}"
    );
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:239 FileArtifactValueTest.testIOException
#[test]
fn test_io_exception() {
    use blaze_vfs::testing::{FaultInjectingFileSystem, Hooks};
    use std::sync::Arc;

    // An InMemoryFileSystem whose getDigest and getFastDigest throw `exception`. PORT: Java
    // checks that the same instance is thrown; an io::Error is not shared, so the test checks
    // that the error with the injected message comes back.
    let exception = || std::io::Error::other("beep");
    let fs: blaze_vfs::FileSystemRef = FaultInjectingFileSystem::new(
        Arc::new(blaze_vfs::InMemoryFileSystem::new(
            DigestHashFunction::Sha256,
        )),
        Hooks {
            get_digest: Some(Box::new(move |_path| Some(Err(exception())))),
            get_fast_digest: Some(Box::new(move |_path| Some(Err(exception())))),
            ..Default::default()
        },
    );
    let path = fs.get_path("/some/path");
    path.get_parent_directory()
        .unwrap()
        .create_directory_and_parents()
        .unwrap();
    write_content(&path, "content");
    let e = FileArtifactValue::create_for_testing(&path).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::Other);
    assert_eq!(e.to_string(), "beep");
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:262 FileArtifactValueTest.testUptodateCheckChangeMetadata
#[test]
fn test_uptodate_check_change_metadata() {
    let (_tmp, root) = scratch_root();
    let (path, value) = uptodate_start(&root);
    path.set_last_modified_time(123).unwrap();
    assert!(modified(&value, &path));
    advance();
    assert!(modified(&value, &path));
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:277 FileArtifactValueTest.testUptodateCheckChangeContent
#[test]
fn test_uptodate_check_change_content() {
    let (_tmp, root) = scratch_root();
    let (path, value) = uptodate_start(&root);
    write_content(&path, "new content");
    assert!(modified(&value, &path));
    advance();
    assert!(modified(&value, &path));
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:292 FileArtifactValueTest.testUptodateCheckChangeContentAndResetMetadata
#[test]
fn test_uptodate_check_change_content_and_reset_metadata() {
    let (_tmp, root) = scratch_root();
    let (path, value) = uptodate_start(&root);
    write_content(&path, "new content");
    path.set_last_modified_time(0).unwrap();
    assert!(modified(&value, &path));
    advance();
    assert!(modified(&value, &path));
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:308 FileArtifactValueTest.testUptodateCheckChangeContentAndResetMetadataWithMatchingSize
#[test]
fn test_uptodate_check_change_content_and_reset_metadata_with_matching_size() {
    let (_tmp, root) = scratch_root();
    let (path, value) = uptodate_start(&root);
    write_content(&path, "cOntent");
    path.set_last_modified_time(0).unwrap();
    assert!(modified(&value, &path));
    advance();
    assert!(modified(&value, &path));
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:324 FileArtifactValueTest.testUptodateCheckChangeContentAndReset
#[test]
fn test_uptodate_check_change_content_and_reset() {
    let (_tmp, root) = scratch_root();
    let (path, value) = uptodate_start(&root);
    write_content(&path, "new content");
    write_content(&path, "content");
    assert!(modified(&value, &path));
    advance();
    assert!(modified(&value, &path));
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:340 FileArtifactValueTest.testUptodateCheckChangeContentAndResetIncludingMetadata
#[test]
fn test_uptodate_check_change_content_and_reset_including_metadata() {
    let (_tmp, root) = scratch_root();
    let (path, value) = uptodate_start(&root);
    write_content(&path, "new content");
    write_content(&path, "content");
    path.set_last_modified_time(0).unwrap();
    // This is not necessarily the intended behavior, but a consequence of the need to avoid
    // false positives due to hard link creation/deletion.
    assert!(!modified(&value, &path));
    advance();
    assert!(!modified(&value, &path));
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:360 FileArtifactValueTest.testUptodateCheckReplaceWithMove
#[test]
fn test_uptodate_check_replace_with_move() {
    let (_tmp, root) = scratch_root();
    let new_path = scratch_file(&root, "dir/artifact2", 0, "new content");
    let (path, value) = uptodate_start(&root);
    new_path.rename_to(&path).unwrap();
    assert!(modified(&value, &path));
    advance();
    assert!(modified(&value, &path));
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:384 FileArtifactValueTest.testUptodateCheckCreateHardlink
#[test]
fn test_uptodate_check_create_hardlink() {
    let (_tmp, root) = scratch_root();
    let (path, value) = uptodate_start(&root);
    path.create_hard_link(&root.get_relative_str("dir/artifact1_link"))
        .unwrap();
    assert!(!modified(&value, &path));
    advance();
    assert!(!modified(&value, &path));
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:407 FileArtifactValueTest.testUptodateCheckDeleteFile
#[test]
fn test_uptodate_check_delete_file() {
    let (_tmp, root) = scratch_root();
    let path = scratch_file(&root, "dir/artifact1", 0, "content");
    let value = create(&path);
    assert!(!modified(&value, &path));
    path.delete().unwrap();
    assert!(modified(&value, &path));
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:416 FileArtifactValueTest.testUptodateCheckDirectory
#[test]
fn test_uptodate_check_directory() {
    // For now, we don't attempt to detect changes to directories.
    let (_tmp, root) = scratch_root();
    let path = scratch_dir(&root, "dir", 0);
    let value = create(&path);
    assert!(!modified(&value, &path));
    path.delete().unwrap();
    advance();
    assert!(!modified(&value, &path));
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:427 FileArtifactValueTest.testUptodateChangeFileToDirectory
#[test]
fn test_uptodate_change_file_to_directory() {
    // For now, we don't attempt to detect changes to directories.
    let (_tmp, root) = scratch_root();
    let path = scratch_file(&root, "dir/file", 0, "");
    let value = create(&path);
    assert!(!modified(&value, &path));
    // If we only check ctime, then we need to change the clock here, or we get a ctime match on
    // the stat.
    path.delete().unwrap();
    path.create_directory_and_parents().unwrap();
    advance();
    assert!(modified(&value, &path));
}

/// `value1.addTo(fingerprint1)`, `value2.addTo(fingerprint2)`, the two digests.
fn fingerprints(value1: &FileArtifactValue, value2: &FileArtifactValue) -> (Vec<u8>, Vec<u8>) {
    let mut fingerprint1 = blaze_util::Fingerprint::new();
    let mut fingerprint2 = blaze_util::Fingerprint::new();
    value1.add_to(&mut fingerprint1);
    value2.add_to(&mut fingerprint2);
    (
        fingerprint1.digest_and_reset(),
        fingerprint2.digest_and_reset(),
    )
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:458 FileArtifactValueTest.addToFingerprint_equalByDigest
#[test]
fn add_to_fingerprint_equal_by_digest() {
    let (_tmp, root) = scratch_root();
    let value1 = create(&scratch_file(&root, "dir/file1", 1, "content"));
    let value2 = create(&scratch_file(&root, "dir/file2", 2, "content"));
    let (f1, f2) = fingerprints(&value1, &value2);
    assert!(value1.get_digest().is_some());
    assert!(value2.get_digest().is_some());
    assert_eq!(f1, f2);
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:475 FileArtifactValueTest.addToFingerprint_notEqualByDigest
#[test]
fn add_to_fingerprint_not_equal_by_digest() {
    let (_tmp, root) = scratch_root();
    let value1 = create(&scratch_file(&root, "dir/file1", 1, "content1"));
    let value2 = create(&scratch_file(&root, "dir/file2", 1, "content2"));
    let (f1, f2) = fingerprints(&value1, &value2);
    assert!(value1.get_digest().is_some());
    assert!(value2.get_digest().is_some());
    assert_ne!(f1, f2);
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:492 FileArtifactValueTest.addToFingerprint_equalByMtime
#[test]
fn add_to_fingerprint_equal_by_mtime() {
    let (_tmp, root) = scratch_root();
    let value1 = create(&scratch_dir(&root, "dir1", 1));
    let value2 = create(&scratch_dir(&root, "dir2", 1));
    let (f1, f2) = fingerprints(&value1, &value2);
    assert!(value1.get_digest().is_none());
    assert!(value2.get_digest().is_none());
    assert_eq!(f1, f2);
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:509 FileArtifactValueTest.addToFingerprint_notEqualByMtime
#[test]
fn add_to_fingerprint_not_equal_by_mtime() {
    let (_tmp, root) = scratch_root();
    let value1 = create(&scratch_dir(&root, "dir1", 1));
    let value2 = create(&scratch_dir(&root, "dir2", 2));
    let (f1, f2) = fingerprints(&value1, &value2);
    assert!(value1.get_digest().is_none());
    assert!(value2.get_digest().is_none());
    assert_ne!(f1, f2);
}

// Java: com/google/devtools/build/lib/skyframe/FileArtifactValueTest.java:526 FileArtifactValueTest.addToFingerprint_fileWithDigestNotEqualToFileWithOnlyMtime
#[test]
fn add_to_fingerprint_file_with_digest_not_equal_to_file_with_only_mtime() {
    let (_tmp, root) = scratch_root();
    let value1 = create(&scratch_dir(&root, "dir", 1));
    let value2 = create(&scratch_file(&root, "dir/file", 1, "contents"));
    let (f1, f2) = fingerprints(&value1, &value2);
    assert!(value1.get_digest().is_none());
    assert!(value2.get_digest().is_some());
    assert_ne!(f1, f2);
}

/// Not a Java test: the remote values' `equals` tests the class of its argument only. A plain
/// `RemoteFileArtifactValue` equals one with materialization data (it is an instance of
/// `RemoteFileArtifactValue`); the subclass equals only its own class. Before: both directions
/// were equal (the merged variant compared digest, size and location index only).
// Java: com/google/devtools/build/lib/actions/FileArtifactValue.java:756 RemoteFileArtifactValue.equals
// Java: com/google/devtools/build/lib/actions/FileArtifactValue.java:903 RemoteFileArtifactValueWithMaterializationData.equals
#[test]
fn remote_equals_tests_the_class_of_its_argument_only() {
    let digest = to_bytes("00112233445566778899AABBCCDDEEFF");
    let plain = FileArtifactValue::create_for_remote_file(digest.clone(), 1, 1);
    let with_materialization_data =
        FileArtifactValue::create_for_remote_file_with_materialization_data(
            digest.clone(),
            1,
            1,
            Some(1),
            false,
        );
    assert!(plain == plain.clone());
    assert!(with_materialization_data == with_materialization_data.clone());
    assert!(plain == with_materialization_data);
    assert!(with_materialization_data != plain);
    // The delegating values compare their delegates the same way
    // (ResolvedSymlinkArtifactValue.equals: delegate.equals(that.delegate)).
    let path = PathFragment::create("/some/path");
    assert!(
        FileArtifactValue::create_from_existing_with_resolved_path(plain.clone(), path.clone())
            == FileArtifactValue::create_from_existing_with_resolved_path(
                with_materialization_data.clone(),
                path.clone()
            )
    );
    assert!(
        FileArtifactValue::create_from_existing_with_resolved_path(
            with_materialization_data,
            path.clone()
        ) != FileArtifactValue::create_from_existing_with_resolved_path(plain, path)
    );
    // A different digest, size or location index is unequal in both classes.
    assert!(
        FileArtifactValue::create_for_remote_file(digest.clone(), 1, 1)
            != FileArtifactValue::create_for_remote_file(digest, 1, 2)
    );
}
