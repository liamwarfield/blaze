//! The parts of `java.io.File` (Unix flavour) that `lib/shell` and `lib/util` rely on: path
//! normalization, `getParent`, `getName`, `isAbsolute`, `getAbsolutePath`, `exists`, `delete`
//! and the `File(File, String)` constructor. Ported from JDK 25.0.1 (the oracle runs 25.0.2):
//! `java.base/java/io/File.java` and `UnixFileSystem.java`. Expected values in the tests are from
//! `scripts/jdk-probe` on the oracle's JDK (25.0.2+10).
// PORT: move to blaze_util (java.io.File emulation shared by ports that use File).

use std::fmt;

/// Port of `java.io.File`: an abstract pathname, normalized like `java.io.UnixFileSystem`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JavaFile {
    path: String,
}

// Java (JDK 25.0.1): java.base/java/io/UnixFileSystem.java:93 UnixFileSystem.normalize (and the
// private normalize(String, int) at :71)
fn normalize(pathname: &str) -> String {
    if !pathname.contains("//") && !pathname.ends_with('/') {
        return pathname.to_string();
    }
    let bytes = pathname.as_bytes();
    let mut n = bytes.len();
    while n > 0 && bytes[n - 1] == b'/' {
        n -= 1;
    }
    if n == 0 {
        return if bytes.is_empty() {
            String::new()
        } else {
            "/".to_string()
        };
    }
    let mut out = String::with_capacity(n);
    let mut prev_slash = false;
    for c in pathname[..n].chars() {
        if c == '/' {
            if prev_slash {
                continue;
            }
            prev_slash = true;
        } else {
            prev_slash = false;
        }
        out.push(c);
    }
    out
}

// Java (JDK 25.0.1): java.base/java/io/UnixFileSystem.java:110 UnixFileSystem.trimSeparator
/// `s` without its last char when that is '/' and `s` is longer than one char.
fn trim_separator(s: String) -> String {
    if s.len() > 1 && s.ends_with('/') {
        return s[..s.len() - 1].to_string();
    }
    s
}

// Java (JDK 25.0.1): java.base/java/io/UnixFileSystem.java:118 UnixFileSystem.resolve(String, String)
fn resolve(parent: &str, child: &str) -> String {
    if child.is_empty() {
        return parent.to_string();
    }
    if child.starts_with('/') {
        if parent == "/" {
            return child.to_string();
        }
        return trim_separator(format!("{parent}{child}"));
    }
    if parent == "/" {
        return trim_separator(format!("{parent}{child}"));
    }
    trim_separator(format!("{parent}/{child}"))
}

impl JavaFile {
    /// `new File(String pathname)`.
    // Java (JDK 25.0.1): java.base/java/io/File.java:281 File.<init>(String)
    pub fn new(pathname: &str) -> JavaFile {
        JavaFile {
            path: normalize(pathname),
        }
    }

    /// `new File(File parent, String child)`; `parent` may be null.
    // Java (JDK 25.0.1): java.base/java/io/File.java:364 File.<init>(File, String)
    pub fn new_child(parent: Option<&JavaFile>, child: &str) -> JavaFile {
        match parent {
            Some(parent) => {
                if parent.path.is_empty() {
                    // Java: defaultParent is "/" on Unix.
                    JavaFile {
                        path: resolve("/", &normalize(child)),
                    }
                } else {
                    JavaFile {
                        path: resolve(&parent.path, &normalize(child)),
                    }
                }
            }
            None => JavaFile::new(child),
        }
    }

    /// `File.getPath()`.
    // Java (JDK 25.0.1): java.base/java/io/File.java:521 File.getPath
    pub fn get_path(&self) -> &str {
        &self.path
    }

    // Java (JDK 25.0.1): java.base/java/io/UnixFileSystem.java:105 UnixFileSystem.prefixLength
    fn prefix_length(&self) -> usize {
        if self.path.starts_with('/') { 1 } else { 0 }
    }

    /// `File.isAbsolute()`.
    // Java (JDK 25.0.1): java.base/java/io/File.java:538 File.isAbsolute
    pub fn is_absolute(&self) -> bool {
        self.prefix_length() != 0
    }

    /// `File.getParent()`.
    // Java (JDK 25.0.1): java.base/java/io/File.java:479 File.getParent
    pub fn get_parent(&self) -> Option<String> {
        let prefix_length = self.prefix_length();
        match self.path.rfind('/') {
            Some(index) if index >= prefix_length => Some(self.path[..index].to_string()),
            _ => {
                if prefix_length > 0 && self.path.len() > prefix_length {
                    Some(self.path[..prefix_length].to_string())
                } else {
                    None
                }
            }
        }
    }

    /// `File.getName()`.
    // Java (JDK 25.0.1): java.base/java/io/File.java:460 File.getName
    pub fn get_name(&self) -> &str {
        let prefix_length = self.prefix_length();
        match self.path.rfind('/') {
            Some(index) if index >= prefix_length => &self.path[index + 1..],
            _ => &self.path[prefix_length..],
        }
    }

    /// `File.getAbsolutePath()`: resolves a relative path against `user.dir` (the process's
    /// working directory).
    // Java (JDK 25.0.1): java.base/java/io/File.java:562 File.getAbsolutePath, which is
    // UnixFileSystem.java:157 UnixFileSystem.resolve(File)
    pub fn get_absolute_path(&self) -> String {
        if self.is_absolute() {
            return self.path.clone();
        }
        // PORT: `user.dir` is the JVM's startup working directory; Blaze never changes its working
        // directory, so the current one is the same.
        let user_dir = std::env::current_dir().expect("user.dir");
        // A platform string, decoded with `sun.jnu.encoding` (ISO-8859-1). `userDir` is the
        // property as it is (UnixFileSystem.java:48), not normalized.
        let user_dir =
            blaze_util::string_encoding::platform_to_internal(user_dir.as_os_str()).into_owned();
        resolve(&user_dir, &self.path)
    }

    /// The path as the JVM passes it to the system: encoded with `sun.jnu.encoding`
    /// (ISO-8859-1 for Bazel's server), one byte per char. The empty path is the current
    /// directory, `FileSystem.getCWD()` = `new File(".")` (FileSystem.java:48).
    // Java (JDK 25.0.1): java.base/java/io/UnixFileSystem.java:40 UnixFileSystem.getFileForSysCalls
    fn os_path(&self) -> std::borrow::Cow<'_, std::ffi::OsStr> {
        if self.path.is_empty() {
            return std::borrow::Cow::Borrowed(std::ffi::OsStr::new("."));
        }
        blaze_util::string_encoding::internal_to_platform(&self.path)
    }

    /// `File.exists()`. A path with a NUL char is invalid (`isInvalid`, false); the system call
    /// fails on it the same way.
    // Java (JDK 25.0.1): java.base/java/io/File.java:786 File.exists (UnixFileSystem.java:179
    // hasBooleanAttributes on the path for system calls)
    pub fn exists(&self) -> bool {
        std::fs::metadata(self.os_path()).is_ok()
    }

    /// `File.delete()`: the native `remove(3)` on the path for system calls.
    // Java (JDK 25.0.1): java.base/java/io/File.java:966 File.delete (UnixFileSystem.java:224
    // delete)
    pub fn delete(&self) -> bool {
        match std::fs::symlink_metadata(self.os_path()) {
            Ok(m) if m.is_dir() => std::fs::remove_dir(self.os_path()).is_ok(),
            Ok(_) => std::fs::remove_file(self.os_path()).is_ok(),
            Err(_) => false,
        }
    }
}

// Java (JDK 25.0.1): java.base/java/io/File.java:2006 File.toString
impl fmt::Display for JavaFile {
    /// `File.toString()` is `getPath()`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_like_java() {
        assert_eq!(JavaFile::new("a//b/").get_path(), "a/b");
        assert_eq!(JavaFile::new("///").get_path(), "/");
        assert_eq!(JavaFile::new("").get_path(), "");
        assert_eq!(JavaFile::new("/foo").get_parent().as_deref(), Some("/"));
        assert_eq!(JavaFile::new("/").get_parent(), None);
        assert_eq!(JavaFile::new("foo").get_parent(), None);
        assert_eq!(JavaFile::new("a/b").get_parent().as_deref(), Some("a"));
        assert_eq!(JavaFile::new("/bin/sh").get_name(), "sh");
        assert_eq!(JavaFile::new("sh").get_name(), "sh");
        assert_eq!(
            JavaFile::new_child(Some(&JavaFile::new("/w/d")), "rel/bin").get_path(),
            "/w/d/rel/bin"
        );
    }

    // Expected values: scripts/jdk-probe on the oracle's JDK 25.0.2+10, inputs and outputs in
    // ~/.cache/blaze/work/sweep-2/fileprobe/ (inputs.txt, out-oracle.txt; JDK 11.0.33 in
    // out-jdk11.txt differs in the empty path's exists/delete and in the trailing separator).

    /// (path, getPath, isAbsolute, getParent, getName); getAbsolutePath is checked against the
    /// working directory separately.
    const FILE_ROWS: &[(&str, &str, bool, Option<&str>, &str)] = &[
        ("", "", false, None, ""),
        (".", ".", false, None, "."),
        ("./f", "./f", false, Some("."), "f"),
        ("f", "f", false, None, "f"),
        ("d/", "d", false, None, "d"),
        ("/", "/", true, None, ""),
        ("///", "/", true, None, ""),
        ("a//b/", "a/b", false, Some("a"), "b"),
        ("a\0b", "a\0b", false, None, "a\0b"),
        ("/foo", "/foo", true, Some("/"), "foo"),
        ("/foo/bar", "/foo/bar", true, Some("/foo"), "bar"),
        ("foo/bar", "foo/bar", false, Some("foo"), "bar"),
    ];

    #[test]
    fn path_operations_like_jdk_25() {
        for &(input, path, absolute, parent, name) in FILE_ROWS {
            let f = JavaFile::new(input);
            assert_eq!(f.get_path(), path, "{input:?}");
            assert_eq!(f.is_absolute(), absolute, "{input:?}");
            assert_eq!(f.get_parent().as_deref(), parent, "{input:?}");
            assert_eq!(f.get_name(), name, "{input:?}");
        }
    }

    #[test]
    fn absolute_path_like_jdk_25() {
        let cwd = std::env::current_dir()
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        // abspath on the oracle, with the probe's working directory as <cwd>.
        for (input, expected) in [
            ("", "<cwd>"),
            (".", "<cwd>/."),
            ("./f", "<cwd>/./f"),
            ("d/", "<cwd>/d"),
            ("a//b/", "<cwd>/a/b"),
            ("foo/bar", "<cwd>/foo/bar"),
            ("/", "/"),
            ("///", "/"),
            ("/foo/bar", "/foo/bar"),
        ] {
            assert_eq!(
                JavaFile::new(input).get_absolute_path(),
                expected.replace("<cwd>", &cwd),
                "{input:?}"
            );
        }
    }

    #[test]
    fn child_constructor_like_jdk_25() {
        // (parent, child, getPath); None is a null parent. JDK 11 gives "/w/", "/w/" and "w/"
        // for the three rows with a child "/" or "//" under a parent other than "/".
        for (parent, child, expected) in [
            (None, "a", "a"),
            (Some(""), "a", "/a"),
            (Some(""), "", "/"),
            (Some(""), "/", "/"),
            (Some("/w"), "/", "/w"),
            (Some("/"), "/", "/"),
            (Some("/"), "//", "/"),
            (Some("/w"), "//", "/w"),
            (Some("/w"), "b//", "/w/b"),
            (Some("/w"), "/x", "/w/x"),
            (Some("w"), "/", "w"),
            (Some("w"), "x", "w/x"),
            (Some("w/"), "x/", "w/x"),
            (Some("/w"), "", "/w"),
        ] {
            let parent = parent.map(JavaFile::new);
            assert_eq!(
                JavaFile::new_child(parent.as_ref(), child).get_path(),
                expected,
                "{parent:?} {child:?}"
            );
        }
    }

    /// The probe's tree: f, f2 files; d a directory holding x; e an empty directory; l, l2
    /// symbolic links to f; dl, dl2 links to a missing name.
    fn probe_tree() -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!(
            "blaze-java-file-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("d")).unwrap();
        std::fs::create_dir(root.join("e")).unwrap();
        std::fs::write(root.join("f"), "").unwrap();
        std::fs::write(root.join("f2"), "").unwrap();
        std::fs::write(root.join("d/x"), "").unwrap();
        for (link, target) in [
            ("l", "f"),
            ("l2", "f"),
            ("dl", "nowhere"),
            ("dl2", "nowhere"),
        ] {
            std::os::unix::fs::symlink(target, root.join(link)).unwrap();
        }
        root
    }

    #[test]
    fn exists_like_jdk_25() {
        let root = probe_tree();
        let at = |name: &str| JavaFile::new(&format!("{}/{name}", root.to_str().unwrap()));
        for (name, expected) in [
            ("f", true),
            ("d", true),
            ("d/", true),
            ("e", true),
            ("nope", false),
            ("l", true),
            ("dl", false),
            ("a\0b", false),
        ] {
            assert_eq!(at(name).exists(), expected, "{name:?}");
        }
        // JDK 25: the empty path is the current directory (JDK 11: false).
        assert!(JavaFile::new("").exists());
        assert!(JavaFile::new(".").exists());
        assert!(JavaFile::new("/").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn delete_like_jdk_25() {
        let root = probe_tree();
        let at = |name: &str| JavaFile::new(&format!("{}/{name}", root.to_str().unwrap()));
        // (name, delete(), exists() afterwards), in the probe's order.
        for (name, deleted, exists) in [
            ("nope", false, false),
            ("e", true, false),
            ("f2", true, false),
            ("d", false, true),
            ("l2", true, false),
            ("dl2", true, false),
            ("a\0b", false, false),
        ] {
            let f = at(name);
            assert_eq!(f.delete(), deleted, "{name:?}");
            assert_eq!(f.exists(), exists, "{name:?}");
        }
        // The link's target stays.
        assert!(at("f").exists());
        // JDK 25: the empty path is the current directory, which `remove` refuses; it still
        // exists afterwards (JDK 11: false, false).
        let empty = JavaFile::new("");
        assert!(!empty.delete());
        assert!(empty.exists());
        let dot = JavaFile::new(".");
        assert!(!dot.delete());
        assert!(dot.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
