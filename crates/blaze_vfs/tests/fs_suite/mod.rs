//! Port of the shared file system suites `FileSystemTest` and `SymlinkAwareFileSystemTest`
//! (src/test/java/com/google/devtools/build/lib/vfs), run by `in_memory_file_system_suite_test`
//! (`InMemoryFileSystemTest`'s inherited methods), `unix_file_system_suite_test`
//! (`UnixFileSystemTest`'s inherited methods) and `unix_digest_hash_attribute_name_test`
//! (`UnixDigestHashAttributeNameTest`'s inherited methods, `FileSystemTest` only).
//!
//! Each test is a function of an [`FsTest`] (the fields and `@Before` of `FileSystemTest`); the
//! macro [`suite_tests`] makes one `#[test]` per method for a file system factory.
//! `FileSystemTest` is parameterized by `DigestHashFunction.getPossibleHashFunctions()`: in these
//! tests the registry holds SHA-1 and SHA-256 (DigestHashFunction.java:68-69; BLAKE3 registers
//! in `BazelHashFunctions`, which they do not load), so each test runs once per function.

#![allow(dead_code)]

pub mod file_system_test;
pub mod symlink_aware_file_system_test;

use std::cell::Cell;
use std::io::{self, Read, Write};

use blaze_vfs::{
    DigestHashFunction, FileSystemExt, FileSystemRef, Path, PathFragment, Symlinks,
    java_exception_class,
};

/// The two hash functions of `DigestHashFunction.getPossibleHashFunctions()` in these tests.
pub const POSSIBLE_HASH_FUNCTIONS: [DigestHashFunction; 2] =
    [DigestHashFunction::Sha1, DigestHashFunction::Sha256];

/// What a subclass of `FileSystemTest` provides.
pub trait FsFactory {
    /// `getFreshFileSystem(digestHashFunction)`.
    fn get_fresh_file_system(digest_hash_function: DigestHashFunction) -> FileSystemRef;

    /// Whether the file system is on disk: Java's `cleanUpWorkingDirectory` removes the working
    /// directory with `java.nio` (the disk) when the file system shows it exists.
    fn on_disk() -> bool;

    /// Whether the test class extends `SymlinkAwareFileSystemTest`, whose `@Before`
    /// (`createSymbolicLinks`) adds the four links to every fixture. `UnixFileSystemTest` and
    /// `InMemoryFileSystemTest` do; `UnixDigestHashAttributeNameTest` extends `FileSystemTest`.
    fn symlink_aware() -> bool {
        true
    }
}

/// The fixture of `FileSystemTest`.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:73 FileSystemTest
pub struct FsTest {
    saved_time: Cell<i64>,
    pub test_fs: FileSystemRef,
    pub working_dir: Path,

    // Some useful examples of various kinds of files (mnemonic: "x" = "eXample")
    pub x_nothing: Path,
    pub x_link: Path,
    pub x_file: Path,
    pub x_non_empty_directory: Path,
    pub x_file_in_non_empty_directory: Path,
    pub x_empty_directory: Path,

    // The fields of `SymlinkAwareFileSystemTest`: both subclasses here
    // (`InMemoryFileSystemTest`, `UnixFileSystemTest`) extend it, so every test, the inherited
    // `FileSystemTest` ones too, runs with these links in place.
    pub x_link_to_file: Path,
    pub x_link_to_link_to_file: Path,
    pub x_link_to_directory: Path,
    pub x_dangling_link: Path,

    pub digest_hash_function: DigestHashFunction,
    on_disk: bool,
    test_tmp_dir: String,
}

impl FsTest {
    // Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:98 FileSystemTest.createDirectories
    fn create_directories<F: FsFactory>(
        digest_hash_function: DigestHashFunction,
        test_name: &str,
    ) -> FsTest {
        let test_fs = F::get_fresh_file_system(digest_hash_function);
        let test_tmp_dir = get_test_tmp_dir(test_name, digest_hash_function);
        let working_dir = test_fs.get_path(&test_tmp_dir);
        let absolutize = |name: &str| working_dir.get_relative_str(name);
        let x_nothing = absolutize("xNothing");
        let x_link = absolutize("xLink");
        let x_file = absolutize("xFile");
        let x_non_empty_directory = absolutize("xNonEmptyDirectory");
        let x_file_in_non_empty_directory = x_non_empty_directory.get_child("foo");
        let x_empty_directory = absolutize("xEmptyDirectory");
        let x_link_to_file = absolutize("xLinkToFile");
        let x_link_to_link_to_file = absolutize("xLinkToLinkToFile");
        let x_link_to_directory = absolutize("xLinkToDirectory");
        let x_dangling_link = absolutize("xDanglingLink");
        let t = FsTest {
            saved_time: Cell::new(0),
            test_fs,
            working_dir,
            x_nothing,
            x_link,
            x_file,
            x_non_empty_directory,
            x_file_in_non_empty_directory,
            x_empty_directory,
            x_link_to_file,
            x_link_to_link_to_file,
            x_link_to_directory,
            x_dangling_link,
            digest_hash_function,
            on_disk: F::on_disk(),
            test_tmp_dir,
        };
        t.clean_up_working_directory();

        // % ls -lR
        // -rw-rw-r-- xFile
        // drwxrwxr-x xNonEmptyDirectory
        // -rw-rw-r-- xNonEmptyDirectory/foo
        // drwxrwxr-x xEmptyDirectory
        create_empty_file(&t.x_file).unwrap();
        t.x_non_empty_directory.create_directory().unwrap();
        create_empty_file(&t.x_file_in_non_empty_directory).unwrap();
        t.x_empty_directory.create_directory().unwrap();
        if F::symlink_aware() {
            t.create_symbolic_links();
        }
        t
    }

    // Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:43 SymlinkAwareFileSystemTest.createSymbolicLinks
    fn create_symbolic_links(&self) {
        // % ls -lR
        // -rw-rw-r-- xFile
        // drwxrwxr-x xNonEmptyDirectory
        // -rw-rw-r-- xNonEmptyDirectory/foo
        // drwxrwxr-x xEmptyDirectory
        // lrwxrwxr-x xLinkToFile -> xFile
        // lrwxrwxr-x xLinkToDirectory -> xEmptyDirectory
        // lrwxrwxr-x xLinkToLinkToFile -> xLinkToFile
        // lrwxrwxr-x xDanglingLink -> xNothing
        self.create_symbolic_link(&self.x_link_to_file, &self.x_file)
            .unwrap();
        self.create_symbolic_link(&self.x_link_to_link_to_file, &self.x_link_to_file)
            .unwrap();
        self.create_symbolic_link(&self.x_link_to_directory, &self.x_empty_directory)
            .unwrap();
        self.create_symbolic_link(&self.x_dangling_link, &self.x_nothing)
            .unwrap();
    }

    /// Cleans up the working directory by removing everything.
    // Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:138 FileSystemTest.cleanUpWorkingDirectory
    fn clean_up_working_directory(&self) {
        if self.working_dir.exists() && self.on_disk {
            remove_entire_directory(std::path::Path::new(&self.test_tmp_dir)).unwrap();
        }
        self.working_dir.create_directory_and_parents().unwrap();
    }

    /// Recursively make directories readable/executable and files readable.
    // Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:184 FileSystemTest.makeTreeReadable
    pub fn make_tree_readable(&self, path: &Path) -> io::Result<()> {
        if path.is_directory_with(Symlinks::Nofollow) {
            path.set_readable(true)?;
            path.set_executable(true)?;
            for entry in path.get_directory_entries()? {
                self.make_tree_readable(&entry)?;
            }
        } else {
            path.set_readable(true)?;
        }
        Ok(())
    }

    // Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:209 FileSystemTest.createSymbolicLink
    pub fn create_symbolic_link(&self, link: &Path, target: &Path) -> io::Result<()> {
        self.create_symbolic_link_to_fragment(link, target.as_fragment())
    }

    // Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:218 FileSystemTest.createSymbolicLink
    pub fn create_symbolic_link_to_fragment(
        &self,
        link: &Path,
        target: &PathFragment,
    ) -> io::Result<()> {
        link.create_symbolic_link_to_fragment(target)
    }

    // Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:227 FileSystemTest.setExecutable
    pub fn set_executable(&self, target: &Path, mode: bool) -> io::Result<()> {
        target.set_executable(mode)
    }

    // Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:234 FileSystemTest.storeReferenceTime
    pub fn store_reference_time(&self, time_to_mark: i64) {
        self.saved_time.set(time_to_mark);
    }

    // Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:238 FileSystemTest.isLaterThanreferenceTime
    pub fn is_later_thanreference_time(&self, test_time: i64) -> bool {
        self.saved_time.get() <= test_time
    }

    // Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:242 FileSystemTest.absolutize
    pub fn absolutize(&self, relative_path_name: &str) -> Path {
        self.working_dir.get_relative_str(relative_path_name)
    }
}

impl Drop for FsTest {
    /// Java's subclasses keep the working directory (`destroyFileSystem` does nothing) and the
    /// next `@Before` removes it; here each test has a directory of its own (the tests run in
    /// parallel), removed when the test ends.
    fn drop(&mut self) {
        if self.on_disk {
            let root = std::path::Path::new(&self.test_tmp_dir);
            if root.exists() {
                let _ = remove_entire_directory(root);
            }
        }
    }
}

/// `getTestTmpDir()`: `TestUtils.tmpDir()` canonicalized, then `/testdir`. Cargo's temporary
/// directory for integration tests stands for `TEST_TMPDIR`, with one directory per test and
/// hash function under it, as the tests run in parallel.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:200 FileSystemTest.getTestTmpDir
fn get_test_tmp_dir(test_name: &str, digest_hash_function: DigestHashFunction) -> String {
    let base = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "fs-suite-{}/{test_name}-{}",
        std::process::id(),
        digest_hash_function.name()
    ));
    std::fs::create_dir_all(&base).unwrap();
    let canonical = base.canonicalize().unwrap();
    format!("{}/testdir", canonical.to_str().unwrap())
}

/// Removes an entire directory and all of its contents (`rm -rf`), with the standard library
/// only, so that the file system under test cannot leak from one test to another.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:152 FileSystemTest.removeEntireDirectory
fn remove_entire_directory(directory_to_remove: &std::path::Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    // Some tests change permissions on directories, so override them.
    let mode = std::fs::symlink_metadata(directory_to_remove)?
        .permissions()
        .mode();
    std::fs::set_permissions(
        directory_to_remove,
        std::fs::Permissions::from_mode(mode | 0o700),
    )?;
    for entry in std::fs::read_dir(directory_to_remove)? {
        let entry = entry?.path();
        let meta = std::fs::symlink_metadata(&entry)?;
        if !meta.file_type().is_symlink() && meta.is_dir() {
            remove_entire_directory(&entry)?;
        } else {
            std::fs::remove_file(&entry)?;
        }
    }
    std::fs::remove_dir(directory_to_remove)
}

/// Runs `test` once per possible hash function, each on a fresh fixture.
pub fn run<F: FsFactory>(test_name: &str, test: fn(&FsTest)) {
    for digest_hash_function in POSSIBLE_HASH_FUNCTIONS {
        let t = FsTest::create_directories::<F>(digest_hash_function, test_name);
        test(&t);
    }
}

/// Runs a `@TestParameter` test once per parameter value and possible hash function, each on a
/// fresh fixture.
pub fn run_with<F: FsFactory, P: Copy>(
    test_name: &str,
    params: impl IntoIterator<Item = P>,
    test: fn(&FsTest, P),
) {
    for param in params {
        for digest_hash_function in POSSIBLE_HASH_FUNCTIONS {
            let t = FsTest::create_directories::<F>(digest_hash_function, test_name);
            test(&t, param);
        }
    }
}

/// One `#[test]` per suite function, for the factory `$factory`. A function with a
/// `@TestParameter` is listed as `name(values)`.
#[macro_export]
macro_rules! suite_tests {
    ($factory:ty; $module:ident; $( $(#[$attr:meta])* $name:ident $(($params:expr))? ),* $(,)?) => {
        $(
            #[test]
            $(#[$attr])*
            fn $name() {
                $crate::suite_test_body!($factory; $module; $name $(; $params)?);
            }
        )*
    };
}

/// The body of one test of [`suite_tests`].
#[macro_export]
macro_rules! suite_test_body {
    ($factory:ty; $module:ident; $name:ident) => {
        $crate::fs_suite::run::<$factory>(stringify!($name), $crate::fs_suite::$module::$name)
    };
    ($factory:ty; $module:ident; $name:ident; $params:expr) => {
        $crate::fs_suite::run_with::<$factory, _>(
            stringify!($name),
            $params,
            $crate::fs_suite::$module::$name,
        )
    };
}

// FileSystemUtils, the methods the suites use.

/// `FileSystemUtils.createEmptyFile(path)`: `path.getOutputStream().close()`.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:284 FileSystemUtils.createEmptyFile
pub fn create_empty_file(path: &Path) -> io::Result<()> {
    drop(path.get_output_stream()?);
    Ok(())
}

/// `FileSystemUtils.writeContent(path, content)` (and its charset forms, the caller encoding).
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:711 FileSystemUtils.writeContent
pub fn write_content(output_file: &Path, content: &[u8]) -> io::Result<()> {
    let mut out = output_file.get_output_stream()?;
    out.write_all(content)?;
    out.flush()
}

/// `FileSystemUtils.writeContentAsLatin1(path, content)`: each char as one byte.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:692 FileSystemUtils.writeContentAsLatin1
pub fn write_content_as_latin1(output_file: &Path, content: &str) -> io::Result<()> {
    let bytes: Vec<u8> = content.chars().map(|c| c as u32 as u8).collect();
    write_content(output_file, &bytes)
}

/// `FileSystemUtils.readContent(path)`.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:814 FileSystemUtils.readContent
pub fn read_content(input_file: &Path) -> io::Result<Vec<u8>> {
    let mut content = Vec::new();
    input_file.get_input_stream()?.read_to_end(&mut content)?;
    Ok(content)
}

/// `FileSystemUtils.readContentAsLatin1(path)`: each byte as one char.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:784 FileSystemUtils.readContentAsLatin1
pub fn read_content_as_latin1(input_file: &Path) -> io::Result<String> {
    Ok(read_content(input_file)?
        .into_iter()
        .map(|b| b as char)
        .collect())
}

/// `FileSystemUtils.traverseTree(root, predicate)`: the paths below `root` for which the
/// predicate holds; symbolic links are not followed.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:536 FileSystemUtils.traverseTree
pub fn traverse_tree(root: &Path, predicate: &dyn Fn(&Path) -> bool) -> io::Result<Vec<Path>> {
    let mut paths = Vec::new();
    traverse_tree_into(&mut paths, root, predicate)?;
    Ok(paths)
}

// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:550 FileSystemUtils.traverseTree
fn traverse_tree_into(
    paths: &mut Vec<Path>,
    root: &Path,
    predicate: &dyn Fn(&Path) -> bool,
) -> io::Result<()> {
    for p in root.get_directory_entries()? {
        if predicate(&p) {
            paths.push(p.clone());
        }
        if p.is_directory_with(Symlinks::Nofollow) {
            traverse_tree_into(paths, &p, predicate)?;
        }
    }
    Ok(())
}

/// Truth's `containsExactly` (any order) of two lists of paths.
pub fn assert_contains_exactly(actual: Vec<Path>, expected: &[&Path]) {
    let mut actual: Vec<String> = actual.iter().map(|p| p.to_string()).collect();
    let mut expected: Vec<String> = expected.iter().map(|p| p.to_string()).collect();
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected);
}

/// `assertThrows(IOException.class, ...)` returning the error.
pub fn assert_io_error<T: std::fmt::Debug>(result: io::Result<T>) -> io::Error {
    match result {
        Ok(v) => panic!("expected an IOException, got {v:?}"),
        Err(e) => e,
    }
}

/// `assertThrows(FileNotFoundException.class, ...)`.
pub fn assert_file_not_found<T: std::fmt::Debug>(result: io::Result<T>) -> io::Error {
    assert_java_exception(result, java_exception_class::FILE_NOT_FOUND_EXCEPTION)
}

/// `assertThrows(FileAccessException.class, ...)`.
pub fn assert_file_access_exception<T: std::fmt::Debug>(result: io::Result<T>) -> io::Error {
    assert_java_exception(result, java_exception_class::FILE_ACCESS_EXCEPTION)
}

/// `assertThrows(<class>.class, ...)` for a subclass of `IOException`, by the class the native
/// layer would throw.
pub fn assert_java_exception<T: std::fmt::Debug>(
    result: io::Result<T>,
    class_name: &str,
) -> io::Error {
    let e = assert_io_error(result);
    assert_eq!(
        java_exception_class::vfs_exception_class_name(&e),
        class_name,
        "{e}"
    );
    e
}

/// `assertThrows(IllegalArgumentException.class, ...)`: the Rust port panics.
pub fn assert_illegal_argument<T>(f: impl FnOnce() -> T) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    assert!(result.is_err(), "expected an IllegalArgumentException");
}

/// `FileSystemUtils.touchFile(path)`.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:269 FileSystemUtils.touchFile
pub fn touch_file(path: &Path) -> io::Result<()> {
    if path.exists() {
        path.set_last_modified_time(blaze_vfs::NOW_SENTINEL_TIME)
    } else {
        create_empty_file(path)
    }
}
