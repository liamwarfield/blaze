//! Port of the `src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java`
//! methods whose method under test is ported in `blaze_vfs::file_system_utils`.
//!
//! PORT: the other methods of the class are ported beside the crate of their method under test
//! (root's ruling of 2026-12-22, 23:10); testCommonAncestor, testRelativePath and
//! testGetFileSystem are dead at the pin (docs/not-ported.md, row at 8c4239a5).

use std::sync::Arc;

use blaze_util::testutil::ManualClock;
use blaze_vfs::file_system_utils::{
    LongReadIOException, ShortReadIOException, append_iso_latin1, get_working_directory,
    read_with_known_file_size, write_iso_latin1,
};
use blaze_vfs::{DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem, Path};

/// The test's file system: `new InMemoryFileSystem(clock, DigestHashFunction.SHA256)` with a
/// `ManualClock`, and `/workingDir` created.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:64 FileSystemUtilsTest.initializeFileSystem
fn initialize_file_system() -> FileSystemRef {
    let fs: FileSystemRef = Arc::new(InMemoryFileSystem::with_clock(
        Arc::new(ManualClock::new()),
        DigestHashFunction::Sha256,
    ));
    fs.get_path("/workingDir").create_directory().unwrap();
    fs
}

/// `FileSystemUtils.createEmptyFile(path)`: `path.getOutputStream().close()`.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:284 FileSystemUtils.createEmptyFile
fn create_empty_file(path: &Path) {
    drop(path.get_output_stream().unwrap());
}

/// `createTestDirectoryTree`; returns `file1` (`/top-dir/file-1`), the only path these tests use.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:95 FileSystemUtilsTest.createTestDirectoryTree
fn create_test_directory_tree(fs: &FileSystemRef) -> Path {
    let top_dir = fs.get_path("/top-dir");
    let file1 = fs.get_path("/top-dir/file-1");
    let file2 = fs.get_path("/top-dir/file-2");
    let a_dir = fs.get_path("/top-dir/a-dir");
    let b_dir = fs.get_path("/top-dir/b-dir");
    let file3 = fs.get_path("/top-dir/a-dir/file-3");
    let inner_dir = fs.get_path("/top-dir/a-dir/inner-dir");
    let link1 = fs.get_path("/top-dir/a-dir/inner-dir/link-1");
    let dir_link = fs.get_path("/top-dir/a-dir/inner-dir/dir-link");
    let file4 = fs.get_path("/file-4");
    let file5 = fs.get_path("/top-dir/b-dir/file-5");

    top_dir.create_directory().unwrap();
    create_empty_file(&file1);
    create_empty_file(&file2);
    a_dir.create_directory().unwrap();
    b_dir.create_directory().unwrap();
    create_empty_file(&file3);
    inner_dir.create_directory().unwrap();
    link1.create_symbolic_link(&file4).unwrap(); // simple symlink
    dir_link.create_symbolic_link(&b_dir).unwrap();
    create_empty_file(&file4);
    create_empty_file(&file5);
    file1
}

/// `new String(FileSystemUtils.readContentAsLatin1(file))`.
fn read_content_as_latin1(file: &Path) -> String {
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut file.get_input_stream().unwrap(), &mut bytes).unwrap();
    bytes.iter().map(|&b| b as char).collect()
}

/// PORT: Java's `user.dir` is a system property the test sets to a path that does not exist;
/// here it is the process's working directory, which can only be set to an existing directory,
/// so the second half uses "/". No other test in this binary reads the working directory.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:296 FileSystemUtilsTest.testGetWorkingDirectory
#[test]
fn test_get_working_directory() {
    let fs = initialize_file_system();
    let user_dir = std::env::current_dir().unwrap();

    assert_eq!(
        fs.get_path(user_dir.to_str().unwrap()),
        get_working_directory(&fs)
    );

    std::env::set_current_dir("/").unwrap();
    let after = get_working_directory(&fs);
    std::env::set_current_dir(&user_dir).unwrap();
    assert_eq!(fs.get_path("/"), after);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:650 FileSystemUtilsTest.testReadWithKnownFileSize
#[test]
fn test_read_with_known_file_size() {
    let fs = initialize_file_system();
    let file1 = create_test_directory_tree(&fs);
    let str = "this is a test of readContentWithLimit method";
    // FileSystemUtils.writeContent(file1, ISO_8859_1, str)
    std::io::Write::write_all(&mut file1.get_output_stream().unwrap(), str.as_bytes()).unwrap();

    assert_eq!(
        read_with_known_file_size(&file1, str.len() as i64).unwrap(),
        str.as_bytes()
    );
    let e = read_with_known_file_size(&file1, str.len() as i64 - 1).unwrap_err();
    assert!(LongReadIOException::is(&e), "{e}");
    let e = read_with_known_file_size(&file1, str.len() as i64 + 1).unwrap_err();
    assert!(ShortReadIOException::is(&e), "{e}");
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:666 FileSystemUtilsTest.testAppend
#[test]
fn test_append() {
    let fs = initialize_file_system();
    let file1 = create_test_directory_tree(&fs);
    write_iso_latin1(&file1, &["nobody says "]).unwrap();
    write_iso_latin1(&file1, &["mary had"]).unwrap();
    append_iso_latin1(&file1, &["a little lamb"]).unwrap();
    assert_eq!(read_content_as_latin1(&file1), "mary had\na little lamb\n");
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemUtilsTest.java:774 FileSystemUtilsTest.testWriteIsoLatin1
#[test]
fn test_write_iso_latin1() {
    let fs = initialize_file_system();
    let file = fs.get_path("/does/not/exist/yet.txt");
    write_iso_latin1(&file, &["Line 1", "Line 2", "Line 3"]).unwrap();
    let expected = "Line 1\nLine 2\nLine 3\n";
    let actual = read_content_as_latin1(&file);
    assert_eq!(actual, expected);
}
