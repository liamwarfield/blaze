//! Port of `packages/util/MockToolsConfig.java` (src/test/java): creates the files of the mock
//! client.
//!
//! PORT: `copyTool` / `copyDirectory` read from the prepared test dependencies
//! (`test_deps.rs`) where Java reads from the runfiles. Java's tests run on an in-memory file
//! system, so `isRealFileSystem()` is false for them.

use blaze_vfs::{Path, PathFragment};

use blaze_util::string_encoding::{latin1_decode, latin1_encode_lossy};

use crate::testing::scratch::{lines_as_string, os};

/// Java `String.trim()`: strips the chars `<= ' '`.
fn java_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

/// Java `MockToolsConfig`.
// Java: src/test/java/com/google/devtools/build/lib/packages/util/MockToolsConfig.java:30 MockToolsConfig
pub struct MockToolsConfig {
    root_directory: Path,
    // Java: src/test/java/com/google/devtools/build/lib/packages/util/MockToolsConfig.java:33 MockToolsConfig.realFileSystem
    real_file_system: bool,
}

impl MockToolsConfig {
    // Java: src/test/java/com/google/devtools/build/lib/packages/util/MockToolsConfig.java:40 MockToolsConfig.<init>
    pub fn new(root_directory: Path) -> MockToolsConfig {
        MockToolsConfig::new_with_real_file_system(root_directory, false)
    }

    /// PORT: Java's runfiles directory (the third constructor argument) is not kept: `copyTool`
    /// reads the prepared test dependencies (see the module comment).
    // Java: src/test/java/com/google/devtools/build/lib/packages/util/MockToolsConfig.java:44 MockToolsConfig.<init>
    // Java: src/test/java/com/google/devtools/build/lib/packages/util/MockToolsConfig.java:48 MockToolsConfig.<init>
    pub fn new_with_real_file_system(
        root_directory: Path,
        real_file_system: bool,
    ) -> MockToolsConfig {
        MockToolsConfig {
            root_directory,
            real_file_system,
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/util/MockToolsConfig.java:66 MockToolsConfig.getPath
    pub fn get_path(&self, relative_path: &str) -> Path {
        blaze_util::check_state!(!relative_path.starts_with('/'), "{}", relative_path);
        self.root_directory
            .get_relative(&PathFragment::create(relative_path))
    }

    /// Creates the file with the given lines; an existing file must have the same content.
    // Java: src/test/java/com/google/devtools/build/lib/packages/util/MockToolsConfig.java:71 MockToolsConfig.create
    pub fn create(&self, relative_path: &str, lines: &[&str]) -> Path {
        let path = self.get_path(relative_path);
        if !path.exists() {
            write_lines(&path, lines);
        } else if !lines.is_empty() {
            // new String(FileSystemUtils.readContentAsLatin1(path))
            let existing_content =
                latin1_decode(&std::fs::read(os(&path)).expect("read mock file")).into_owned();
            let new_content = lines_as_string(lines);
            if java_trim(&new_content) != java_trim(&existing_content) {
                panic!(
                    "IOException: Conflict: '{relative_path}':\n'{new_content}'\n vs \n'{existing_content}'"
                );
            }
        }
        path
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/util/MockToolsConfig.java:98 MockToolsConfig.overwrite
    pub fn overwrite(&self, relative_path: &str, lines: &[&str]) -> Path {
        let path = self.get_path(relative_path);
        if path.exists() {
            let p = os(&path);
            if std::path::Path::new(&p).is_dir() {
                std::fs::remove_dir_all(p).expect("delete mock tree");
            } else {
                std::fs::remove_file(p).expect("delete mock file");
            }
        }
        self.create(relative_path, lines)
    }

    // Java: src/test/java/com/google/devtools/build/lib/packages/util/MockToolsConfig.java:106 MockToolsConfig.append
    pub fn append(&self, relative_path: &str, lines: &[&str]) -> Path {
        if relative_path == "WORKSPACE" {
            panic!(
                "IllegalArgumentException: DO NOT write into the WORKSPACE file in mocks. Use \
                 MODULE.bazel instead"
            );
        }
        let path = self.get_path(relative_path);
        if !path.exists() {
            return self.create(relative_path, lines);
        }
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(os(&path))
            .expect("open mock file");
        // FileSystemUtils.appendIsoLatin1
        f.write_all(&latin1_encode_lossy(&lines_as_string(lines)))
            .expect("append to mock file");
        path
    }

    /// `isRealFileSystem()`: false for the analysis tests (an in-memory file system in Java),
    /// true for the integration tests' workspace (BuildIntegrationTestCase.java:271).
    // Java: src/test/java/com/google/devtools/build/lib/packages/util/MockToolsConfig.java:62 MockToolsConfig.isRealFileSystem
    pub fn is_real_file_system(&self) -> bool {
        self.real_file_system
    }

    /// `linkTool(relativePath)`: [`link_tool`](Self::link_tool) to the same relative path in
    /// the workspace as in the runfiles tree.
    // Java: src/test/java/com/google/devtools/build/lib/packages/util/MockToolsConfig.java:129 MockToolsConfig.linkTool
    pub fn link_tool_same_path(&self, relative_path: &str) {
        blaze_util::check_state!(self.real_file_system);
        self.link_tool(relative_path, relative_path);
    }

    /// `linkTool(relativePath, dest)`: makes `dest` in the workspace a symbolic link to
    /// `relative_path` of the main repository in the runfiles tree, or, when that does not exist,
    /// in `../READONLY/` next to the workspace.
    ///
    /// PORT: Java's constructor fixes the runfiles directory (on a real file system and with
    /// none passed in, `rootDirectory.getRelative(BlazeTestUtils.runfilesDir())`); the Rust
    /// constructors keep none, so it is computed here the same way.
    // Java: src/test/java/com/google/devtools/build/lib/packages/util/MockToolsConfig.java:141 MockToolsConfig.linkTool
    // Java: src/test/java/com/google/devtools/build/lib/packages/util/MockToolsConfig.java:48 MockToolsConfig.<init>
    pub fn link_tool(&self, relative_path: &str, dest: &str) {
        blaze_util::check_state!(self.real_file_system);
        let runfiles_directory = self
            .root_directory
            .get_relative(&PathFragment::create(&blaze_test_utils_runfiles_dir()));
        let in_repository = format!(
            "{}/{relative_path}",
            crate::testing::test_constants::WORKSPACE_NAME
        );
        let mut target = runfiles_directory.get_relative(&PathFragment::create(&in_repository));
        if !target.exists() {
            let read_only_client_path = self.get_path(&format!("../READONLY/{in_repository}"));
            if !read_only_client_path.exists() {
                panic!(
                    "IOException: target does not exist {}",
                    target.get_path_string()
                );
            } else {
                target = read_only_client_path;
            }
        }
        let path = self.get_path(dest);
        path.get_parent_directory()
            .expect("a mock file has a parent")
            .create_directory_and_parents()
            .unwrap_or_else(|e| panic!("IOException: {e}"));
        path.delete().unwrap_or_else(|e| panic!("IOException: {e}"));
        path.create_symbolic_link(&target)
            .unwrap_or_else(|e| panic!("IOException: {e}"));
    }

    /// `copyTool(rlocationPath, dest)`: overwrites `dest` with the lines of `source` (read as
    /// Latin-1).
    // Java: src/test/java/com/google/devtools/build/lib/packages/util/MockToolsConfig.java:171 MockToolsConfig.copyTool
    pub fn copy_tool(&self, source: &std::path::Path, dest: &str) {
        let bytes = std::fs::read(source)
            .unwrap_or_else(|e| panic!("IOException: {}: {e}", source.display()));
        let content = latin1_decode(&bytes);
        let lines = guava_read_lines(&content);
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        self.overwrite(dest, &lines);
    }

    /// `copyDirectory(path, to, depth, useEmptyBuildFiles)`: copies every file under `source`
    /// (up to `depth` levels) to `to`; a file whose name ends in `BUILD` is created empty when
    /// `use_empty_build_files`.
    // Java: src/test/java/com/google/devtools/build/lib/packages/util/MockToolsConfig.java:214 MockToolsConfig.copyDirectory
    pub fn copy_directory(
        &self,
        source: &std::path::Path,
        to: &str,
        depth: usize,
        use_empty_build_files: bool,
    ) {
        for (relative, content) in directory_files(source, depth).iter() {
            if relative.is_empty() {
                continue;
            }
            let dest = format!("{to}/{relative}");
            if relative.ends_with("BUILD") && use_empty_build_files {
                self.create(&dest, &[]);
            } else {
                // copyTool(path.getRelative(f), to + "/" + f)
                let lines = guava_read_lines(content);
                let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
                self.overwrite(&dest, &lines);
            }
        }
    }

    /// `create(...).chmod(mode)`.
    pub fn chmod(&self, relative_path: &str, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            os(&self.get_path(relative_path)),
            std::fs::Permissions::from_mode(mode),
        )
        .expect("chmod mock file");
    }
}

/// `FileSystemUtils.writeIsoLatin1`: every line followed by `\n`.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:723 FileSystemUtils.writeLinesAs
fn write_lines(path: &Path, lines: &[&str]) {
    let parent = path
        .get_parent_directory()
        .expect("a mock file has a parent");
    std::fs::create_dir_all(os(&parent)).expect("create mock directories");
    std::fs::write(os(path), latin1_encode_lossy(&lines_as_string(lines)))
        .expect("write mock file");
}

/// Guava `CharSource.readLines()`: the lines without their terminators (`\r\n`, `\n` or `\r`);
/// a final terminator does not start another line.
fn guava_read_lines(content: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = content.chars().peekable();
    let mut pending = false;
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::take(&mut current));
                pending = false;
            }
            '\n' => {
                lines.push(std::mem::take(&mut current));
                pending = false;
            }
            _ => {
                current.push(c);
                pending = true;
            }
        }
    }
    if pending {
        lines.push(current);
    }
    lines
}

/// The files under `source` (up to `depth` levels; Java `Files.walk(source, depth)` filtered to
/// regular files, which does not follow symbolic links to directories), relative to `source`,
/// with their contents decoded as Latin-1.
///
/// PORT: the prepared test dependencies do not change while a test process runs, so each
/// directory is read once per process and its decoded contents are kept (the analysis tests
/// copy the same rules into every test's workspace).
fn directory_files(
    source: &std::path::Path,
    depth: usize,
) -> std::sync::Arc<Vec<(String, String)>> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex, OnceLock};
    type Cache = Mutex<HashMap<(std::path::PathBuf, usize), Arc<Vec<(String, String)>>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let key = (source.to_path_buf(), depth);
    if let Some(files) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return files.clone();
    }
    fn walk(dir: &std::path::Path, depth: usize, out: &mut Vec<std::path::PathBuf>) {
        if depth == 0 {
            return;
        }
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("IOException: {}: {e}", dir.display()))
            .map(|e| e.expect("directory entry").path())
            .collect();
        entries.sort();
        for entry in entries {
            let meta = std::fs::symlink_metadata(&entry).expect("metadata");
            if meta.is_dir() {
                walk(&entry, depth - 1, out);
            } else if entry.is_file() {
                out.push(entry);
            }
        }
    }
    let mut paths = Vec::new();
    walk(source, depth, &mut paths);
    let files: Vec<(String, String)> = paths
        .into_iter()
        .map(|file| {
            let relative = file
                .strip_prefix(source)
                .expect("under the source")
                .to_str()
                .expect("an ASCII path of the prepared test dependencies")
                .to_string();
            let bytes = std::fs::read(&file)
                .unwrap_or_else(|e| panic!("IOException: {}: {e}", file.display()));
            (relative, latin1_decode(&bytes).into_owned())
        })
        .collect();
    let files = Arc::new(files);
    cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, files.clone());
    files
}

/// `BlazeTestUtils.runfilesDir()`: the absolute form of `TEST_SRCDIR`, which must be set and not
/// empty.
// Java: src/test/java/com/google/devtools/build/lib/testutil/BlazeTestUtils.java:57 BlazeTestUtils.runfilesDir
fn blaze_test_utils_runfiles_dir() -> String {
    let runfiles_dir_str = test_utils_get_user_value("TEST_SRCDIR");
    blaze_util::check_state!(
        runfiles_dir_str.as_deref().is_some_and(|s| !s.is_empty()),
        "TEST_SRCDIR unset or empty"
    );
    let runfiles_dir_str = runfiles_dir_str.expect("checked above");
    // `new File(s).getAbsolutePath()`: a relative path is resolved against the working
    // directory, without normalization.
    if runfiles_dir_str.starts_with('/') {
        runfiles_dir_str
    } else {
        let cwd = std::env::current_dir().expect("the working directory");
        format!("{}/{runfiles_dir_str}", cwd.display())
    }
}

/// `TestUtils.getUserValue(key)`: the system property, else the environment variable.
///
/// PORT: there are no JVM system properties, so only the environment is read.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestUtils.java:49 TestUtils.getUserValue
fn test_utils_get_user_value(key: &str) -> Option<String> {
    std::env::var(key).ok()
}
