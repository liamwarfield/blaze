//! Tests for `VirtualActionInput.atomicallyWriteRelativeTo`. The `@TestParameter
//! FileSystemType` of each Java method is one Rust test per value.
// Java: src/test/java/com/google/devtools/build/lib/actions/cache/VirtualActionInputTest.java:39 VirtualActionInputTest

use std::io::Read;
use std::sync::Arc;

use blaze_exec::actions::virtual_action_input::{BasicVirtualActionInput, VirtualActionInput};
use blaze_vfs::{
    DigestHashFunction, Dirent, DirentType, FileSystemExt, FileSystemRef, InMemoryFileSystem, Path,
    PathFragment, Symlinks, UnixFileSystem,
};

/// `FileSystemType.getFileSystem()`.
// Java: src/test/java/com/google/devtools/build/lib/actions/cache/VirtualActionInputTest.java:47 VirtualActionInputTest.FileSystemType.getFileSystem
enum FileSystemType {
    InMemory,
    // JAVA (`new JavaIoFileSystem(SHA256)`): not applicable, Bazel's fallback when its JNI library
    // is missing; docs/not-ported.md, paragraph "Added on 2026-12-23, 02:12" (category `jvm`).
    Native,
}

impl FileSystemType {
    fn get_file_system(&self) -> FileSystemRef {
        match self {
            FileSystemType::InMemory => {
                Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256))
            }
            // `new UnixFileSystem(SHA256, "hash")` (not Windows).
            FileSystemType::Native => UnixFileSystem::create(DigestHashFunction::Sha256),
        }
    }
}

/// `ActionsTestUtil.createVirtualActionInput(execPath, contents)`.
fn create_virtual_action_input(exec_path: &str, contents: &str) -> BasicVirtualActionInput {
    BasicVirtualActionInput::new(
        PathFragment::create(exec_path),
        contents.as_bytes().to_vec(),
    )
}

/// `FileSystemUtils.readLines(path, UTF_8)`: the file's lines without their terminators.
fn read_lines(path: &Path) -> Vec<String> {
    let mut content = String::new();
    path.get_input_stream()
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    content.lines().map(str::to_string).collect()
}

/// `SHA256.getHashFunction().hashString("hello", UTF_8).asBytes()`.
fn hello_digest() -> Vec<u8> {
    DigestHashFunction::Sha256.hash_bytes("hello".as_bytes())
}

// Java: src/test/java/com/google/devtools/build/lib/actions/cache/VirtualActionInputTest.java:60 VirtualActionInputTest.testAtomicallyWriteRelativeTo
fn test_atomically_write_relative_to(file_system_type: FileSystemType) {
    let temp_folder = tempfile::tempdir().unwrap();
    let fs = file_system_type.get_file_system();
    let exec_root = fs.get_path(temp_folder.path().to_str().unwrap());

    let output_file = exec_root.get_relative_str("some/file");
    let input = create_virtual_action_input(
        &output_file.relative_to(&exec_root).get_path_string(),
        "hello",
    );

    let digest = input.atomically_write_relative_to(&exec_root).unwrap();

    assert_eq!(
        output_file
            .get_parent_directory()
            .unwrap()
            .readdir(Symlinks::Nofollow)
            .unwrap(),
        vec![Dirent::new("file", DirentType::File)]
    );
    assert_eq!(read_lines(&output_file), vec!["hello"]);
    assert!(output_file.is_executable().unwrap());
    assert_eq!(digest, hello_digest());
}

#[test]
fn test_atomically_write_relative_to_in_memory() {
    test_atomically_write_relative_to(FileSystemType::InMemory);
}

#[test]
fn test_atomically_write_relative_to_native() {
    test_atomically_write_relative_to(FileSystemType::Native);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/cache/VirtualActionInputTest.java:80 VirtualActionInputTest.testAtomicallyWriteRelativeTo_concurrentRead
fn test_atomically_write_relative_to_concurrent_read(file_system_type: FileSystemType) {
    let temp_folder = tempfile::tempdir().unwrap();
    let fs = file_system_type.get_file_system();
    let exec_root = fs.get_path(temp_folder.path().to_str().unwrap());

    let output_file = exec_root.get_relative_str("some/file");
    let input = create_virtual_action_input(
        &output_file.relative_to(&exec_root).get_path_string(),
        "hello",
    );

    input.atomically_write_relative_to(&exec_root).unwrap();
    let digest;
    let mut bytes = Vec::new();
    {
        let mut in_ = output_file.get_input_stream().unwrap();
        digest = input.atomically_write_relative_to(&exec_root).unwrap();
        in_.read_to_end(&mut bytes).unwrap();
    }

    assert_eq!(
        output_file
            .get_parent_directory()
            .unwrap()
            .readdir(Symlinks::Nofollow)
            .unwrap(),
        vec![Dirent::new("file", DirentType::File)]
    );
    assert_eq!(read_lines(&output_file), vec!["hello"]);
    assert!(output_file.is_executable().unwrap());
    assert_eq!(digest, hello_digest());
    assert_eq!(bytes, "hello".as_bytes());
}

#[test]
fn test_atomically_write_relative_to_concurrent_read_in_memory() {
    test_atomically_write_relative_to_concurrent_read(FileSystemType::InMemory);
}

#[test]
fn test_atomically_write_relative_to_concurrent_read_native() {
    test_atomically_write_relative_to_concurrent_read(FileSystemType::Native);
}
