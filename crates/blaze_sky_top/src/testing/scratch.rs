//! Port of `testutil/Scratch.java` (src/test/java): files for a test, written under a fresh
//! directory.
//!
//! PORT: Java's tests write into an `InMemoryFileSystem`; Blaze's analysis reads the real file
//! system (repository fetching, symlinks), so the scratch root is a fresh directory under the
//! system temporary directory, removed when the test ends. Java's `Scratch` resolves relative
//! names against `/workspace`; here against the workspace directory given at construction.

use std::sync::atomic::{AtomicUsize, Ordering};

use blaze_util::string_encoding::{
    internal_to_platform, latin1_decode, latin1_encode_lossy, platform_to_internal,
};
use blaze_vfs::{
    DigestHashFunction, FileSystemExt, FileSystemRef, Path, PathFragment, UnixFileSystem,
};

/// The platform form of a path (`internal_to_platform`), for the `std::fs` calls of the test
/// harness.
pub(crate) fn os(path: &Path) -> std::ffi::OsString {
    internal_to_platform(path.get_path_string()).into_owned()
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A fresh directory under the system temporary directory, removed on drop. Holds the
/// workspace, the output base and the other directories of one test (Java
/// `FoundationTestCase.initializeFileSystemAndDirectories`).
pub struct TestDirectory {
    pub fs: FileSystemRef,
    pub root: Path,
}

impl TestDirectory {
    pub fn new() -> TestDirectory {
        let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let base = std::env::temp_dir().join(format!(
            "blaze_build_view_test_{}_{}",
            std::process::id(),
            n
        ));
        // A directory a dead process of the same id left behind.
        remove_test_directory(&fs.get_path(&platform_to_internal(base.as_os_str())))
            .expect("remove a stale test directory");
        std::fs::create_dir_all(&base).expect("create the test directory");
        // The real path, so that paths compare equal to what the file system reports.
        let base = std::fs::canonicalize(&base).expect("canonicalize the test directory");
        let root = fs.get_path(&platform_to_internal(base.as_os_str()));
        TestDirectory { fs, root }
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        // A failure fails the test, except while the test already fails (a second panic would
        // abort the run).
        if let Err(e) = remove_test_directory(&self.root)
            && !std::thread::panicking()
        {
            panic!(
                "removing the test directory {} failed: {e}",
                self.root.get_path_string()
            );
        }
    }
}

/// Removes a test directory and everything under it, if it exists, read-only directories
/// included (`std::fs::remove_dir_all` stops at those and leaves the tree behind).
///
/// PORT: Blaze's own (the directory exists for the PORT of the module documentation; Java's
/// `InMemoryFileSystem` ends with the test, FoundationTestCase.java:116). The removal is
/// `Path.deleteTreesBelow`, as `BuildIntegrationTestCase` empties its root.
// Java: com/google/devtools/build/lib/vfs/Path.java:689 Path.deleteTreesBelow
fn remove_test_directory(root: &Path) -> std::io::Result<()> {
    root.delete_trees_below()?;
    match std::fs::remove_dir(os(root)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

/// `Scratch.linesAsString`: each line followed by a newline.
// Java: src/test/java/com/google/devtools/build/lib/testutil/Scratch.java:230 Scratch.linesAsString
pub fn lines_as_string(lines: &[&str]) -> String {
    let mut s = String::new();
    for line in lines {
        s.push_str(line);
        s.push('\n');
    }
    s
}

/// Java `Scratch`: creates files relative to a working directory.
// Java: src/test/java/com/google/devtools/build/lib/testutil/Scratch.java:34 Scratch
pub struct Scratch {
    fs: FileSystemRef,
    working_dir: Path,
    /// The test directory: nothing outside it is written or deleted (see [`Scratch::writable`]).
    root: Path,
    /// Set whenever a file changes (the harness rebuilds its evaluator before the next request;
    /// see `BuildViewTestCase`).
    modified: std::sync::atomic::AtomicBool,
}

impl Scratch {
    pub fn new(fs: FileSystemRef, working_dir: Path, root: Path) -> Scratch {
        Scratch {
            fs,
            working_dir,
            root,
            modified: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Returns whether a file was written or deleted since the last call, and clears the flag.
    pub fn take_modified(&self) -> bool {
        self.modified.swap(false, Ordering::SeqCst)
    }

    /// `Scratch.resolve`: an absolute name as is, a relative one against the working directory.
    // Java: src/test/java/com/google/devtools/build/lib/testutil/Scratch.java:94 Scratch.resolve
    pub fn resolve(&self, path_name: &str) -> Path {
        if path_name.starts_with('/') {
            return self.fs.get_path(path_name);
        }
        self.working_dir
            .get_relative(&PathFragment::create(path_name))
    }

    /// [`Scratch::resolve`] for a path this scratch writes or deletes: it must lie under the test
    /// directory.
    ///
    /// PORT: Java's absolute scratch paths are on the test's in-memory file system; here they
    /// would be the host's, so a path outside the test directory is refused.
    fn writable(&self, path_name: &str) -> Path {
        let path = self.resolve(path_name);
        if !path.as_fragment().starts_with(self.root.as_fragment()) {
            panic!(
                "Scratch: {} is outside the test directory {}: Java's scratch writes into the \
                 test's in-memory file system; write it under the test directory (see \
                 starlark_rule_context_test.rs outside_workspace)",
                path.get_path_string(),
                self.root.get_path_string()
            );
        }
        path
    }

    /// `Scratch.dir`.
    // Java: src/test/java/com/google/devtools/build/lib/testutil/Scratch.java:110 Scratch.dir
    pub fn dir(&self, path_name: &str) -> Path {
        let dir = self.writable(path_name);
        std::fs::create_dir_all(os(&dir)).expect("create scratch directory");
        dir
    }

    /// `Scratch.file(pathName, lines...)`: fails if the file exists. Written with
    /// `DEFAULT_CHARSET` (ISO-8859-1): a test literal "é" (U+00E9) is the byte E9; pass the
    /// internal form (`latin1_decode("é".as_bytes())`) for the UTF-8 bytes.
    // Java: src/test/java/com/google/devtools/build/lib/testutil/Scratch.java:121 Scratch.file
    pub fn file(&self, path_name: &str, lines: &[&str]) -> Path {
        self.file_bytes(path_name, &latin1_encode_lossy(&lines_as_string(lines)))
    }

    /// `Scratch.file(pathName, byte[] content)`.
    // Java: src/test/java/com/google/devtools/build/lib/testutil/Scratch.java:140 Scratch.file
    pub fn file_bytes(&self, path_name: &str, content: &[u8]) -> Path {
        let file = self.new_file(path_name);
        std::fs::write(os(&file), content).expect("write scratch file");
        self.modified.store(true, Ordering::SeqCst);
        file
    }

    /// `Scratch.overwriteFile`: like [`Scratch::file`], but the file is first deleted if it
    /// already exists.
    // Java: src/test/java/com/google/devtools/build/lib/testutil/Scratch.java:188 Scratch.overwriteFile
    pub fn overwrite_file(&self, path_name: &str, lines: &[&str]) -> Path {
        let old_file = self.writable(path_name);
        let _ = std::fs::remove_file(os(&old_file));
        self.file(path_name, lines)
    }

    /// `Scratch.overwriteFile(pathName, byte[] content)`.
    pub fn overwrite_file_bytes(&self, path_name: &str, content: &[u8]) -> Path {
        let old_file = self.writable(path_name);
        let _ = std::fs::remove_file(os(&old_file));
        self.file_bytes(path_name, content)
    }

    /// `Scratch.appendFile`.
    // Java: src/test/java/com/google/devtools/build/lib/testutil/Scratch.java:163 Scratch.appendFile
    pub fn append_file(&self, path_name: &str, lines: &[&str]) -> Path {
        let path = self.writable(path_name);
        let mut content = String::new();
        if path.exists() {
            content.push_str(&self.read_file(path_name));
            content.push('\n');
        }
        content.push_str(&lines_as_string(lines));
        self.overwrite_file(path_name, &[&content])
    }

    /// `Scratch.deleteFile`.
    // Java: src/test/java/com/google/devtools/build/lib/testutil/Scratch.java:208 Scratch.deleteFile
    pub fn delete_file(&self, path_name: &str) -> bool {
        let deleted = std::fs::remove_file(os(&self.writable(path_name))).is_ok();
        self.modified.store(true, Ordering::SeqCst);
        deleted
    }

    /// `Scratch.readFile`: decoded with `DEFAULT_CHARSET` (ISO-8859-1).
    // Java: src/test/java/com/google/devtools/build/lib/testutil/Scratch.java:146 Scratch.readFile
    pub fn read_file(&self, path_name: &str) -> String {
        let bytes = std::fs::read(os(&self.resolve(path_name))).expect("read scratch file");
        latin1_decode(&bytes).into_owned()
    }

    /// Creates a new scratch file, ensuring parents exist.
    // Java: src/test/java/com/google/devtools/build/lib/testutil/Scratch.java:213 Scratch.newFile
    fn new_file(&self, path_name: &str) -> Path {
        let file = self.writable(path_name);
        let parent = file
            .get_parent_directory()
            .expect("a scratch file has a parent");
        std::fs::create_dir_all(os(&parent)).expect("create parent directories");
        if file.exists() {
            panic!("IOException: Could not create scratch file (file exists) {path_name}");
        }
        file
    }

    /// Sets the executable bits of a scratch file (Java `Path.chmod(0755)` on the result).
    pub fn chmod(&self, path_name: &str, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            os(&self.writable(path_name)),
            std::fs::Permissions::from_mode(mode),
        )
        .expect("chmod scratch file");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A read-only directory with a file in it under the test directory (as a tree artifact
    /// leaves one) does not keep the test directory from being removed.
    #[test]
    fn test_directory_with_a_read_only_directory_is_removed() {
        let dir = TestDirectory::new();
        let root = os(&dir.root);
        let read_only = std::path::Path::new(&root).join("out/tree");
        std::fs::create_dir_all(&read_only).expect("create the directory");
        std::fs::write(read_only.join("file"), "x").expect("write the file");
        std::fs::set_permissions(&read_only, std::fs::Permissions::from_mode(0o555))
            .expect("make the directory read-only");
        drop(dir);
        assert!(
            !std::path::Path::new(&root).exists(),
            "{} is left behind",
            std::path::Path::new(&root).display()
        );
    }

    /// Root's approval (2026-12-23): a write or a delete outside the test directory panics with
    /// the refusal and touches nothing.
    #[test]
    fn blaze_only_a_write_or_delete_outside_the_test_directory_panics() {
        let dir = TestDirectory::new();
        let workspace = dir.root.get_child("workspace");
        let scratch = Scratch::new(dir.fs.clone(), workspace, dir.root.clone());
        // A path beside the test directory, in this test's own name.
        let outside =
            std::env::temp_dir().join(format!("blaze_scratch_outside_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&outside);
        std::fs::create_dir_all(&outside).expect("create the outside directory");
        let kept = outside.join("kept");
        std::fs::write(&kept, "x").expect("write the outside file");
        let name = |n: &str| outside.join(n).to_str().expect("utf-8").to_owned();
        let refusal = |r: std::thread::Result<()>| {
            let e = r.expect_err("a path outside the test directory must be refused");
            let m = e.downcast_ref::<String>().cloned().unwrap_or_default();
            assert!(m.contains("is outside the test directory"), "{m}");
        };
        refusal(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
            || {
                scratch.file(&name("new"), &["x"]);
            },
        )));
        refusal(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
            || {
                scratch.dir(&name("new_dir"));
            },
        )));
        refusal(std::panic::catch_unwind(std::panic::AssertUnwindSafe(
            || {
                scratch.delete_file(&name("kept"));
            },
        )));
        assert!(!outside.join("new").exists());
        assert!(!outside.join("new_dir").exists());
        assert_eq!(std::fs::read_to_string(&kept).expect("still there"), "x");
        std::fs::remove_dir_all(&outside).expect("remove the outside directory");
        // Inside the test directory, absolute or relative, writing works.
        scratch.file("pkg/BUILD", &[]);
        scratch.file(dir.root.get_child("other").get_path_string(), &[]);
    }
}
