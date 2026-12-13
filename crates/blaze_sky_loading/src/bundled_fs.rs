//! The bundled `@_builtins` .bzl files and the read-only in-memory file system Bazel unpacks them
//! into (`/virtual_builtins_bzl`).
//!
//! The files under `crates/blaze_sky_loading/builtins_bzl/` are the `**/*.bzl` files of Bazel
//! 9.3.2's `src/main/starlark/builtins_bzl` (the contents of Java's `builtins_bzl.zip` resource),
//! copied unmodified from the pinned source tree.
//!
//! Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java
//! (`BundledFileSystem`, `unpackBuiltinsBzlZipResource`, `getBundledBuiltinsRoot`).

use std::fmt;
use std::io::{self, Read, Write};
use std::sync::{Arc, OnceLock};

use blaze_vfs::{
    DigestHashFunction, FileStatus, FileSystem, FileSystemRef, InMemoryFileSystem, Path,
    PathFragment, Root,
};

/// The bundled builtins: path relative to the builtins root, contents.
pub const BUILTINS_BZL_FILES: &[(&str, &str)] = &[
    (
        "bazel/exports.bzl",
        include_str!("../builtins_bzl/bazel/exports.bzl"),
    ),
    (
        "common/builtin_exec_platforms.bzl",
        include_str!("../builtins_bzl/common/builtin_exec_platforms.bzl"),
    ),
    (
        "common/cc/attrs.bzl",
        include_str!("../builtins_bzl/common/cc/attrs.bzl"),
    ),
    (
        "common/cc/cc_binary.bzl",
        include_str!("../builtins_bzl/common/cc/cc_binary.bzl"),
    ),
    (
        "common/cc/cc_common_bazel.bzl",
        include_str!("../builtins_bzl/common/cc/cc_common_bazel.bzl"),
    ),
    (
        "common/cc/cc_common.bzl",
        include_str!("../builtins_bzl/common/cc/cc_common.bzl"),
    ),
    (
        "common/cc/cc_helper.bzl",
        include_str!("../builtins_bzl/common/cc/cc_helper.bzl"),
    ),
    (
        "common/cc/cc_helper_internal.bzl",
        include_str!("../builtins_bzl/common/cc/cc_helper_internal.bzl"),
    ),
    (
        "common/cc/cc_import.bzl",
        include_str!("../builtins_bzl/common/cc/cc_import.bzl"),
    ),
    (
        "common/cc/cc_library.bzl",
        include_str!("../builtins_bzl/common/cc/cc_library.bzl"),
    ),
    (
        "common/cc/cc_shared_library.bzl",
        include_str!("../builtins_bzl/common/cc/cc_shared_library.bzl"),
    ),
    (
        "common/cc/compile/compile_build_variables.bzl",
        include_str!("../builtins_bzl/common/cc/compile/compile_build_variables.bzl"),
    ),
    (
        "common/cc/compile/compile.bzl",
        include_str!("../builtins_bzl/common/cc/compile/compile.bzl"),
    ),
    (
        "common/cc/link/create_extra_link_time_library.bzl",
        include_str!("../builtins_bzl/common/cc/link/create_extra_link_time_library.bzl"),
    ),
    (
        "common/cc/link/lto_backends.bzl",
        include_str!("../builtins_bzl/common/cc/link/lto_backends.bzl"),
    ),
    (
        "common/cc/semantics.bzl",
        include_str!("../builtins_bzl/common/cc/semantics.bzl"),
    ),
    (
        "common/exports.bzl",
        include_str!("../builtins_bzl/common/exports.bzl"),
    ),
    (
        "common/java/java_common.bzl",
        include_str!("../builtins_bzl/common/java/java_common.bzl"),
    ),
    (
        "common/objc/apple_common.bzl",
        include_str!("../builtins_bzl/common/objc/apple_common.bzl"),
    ),
    (
        "common/objc/apple_env.bzl",
        include_str!("../builtins_bzl/common/objc/apple_env.bzl"),
    ),
    (
        "common/objc/apple_platform.bzl",
        include_str!("../builtins_bzl/common/objc/apple_platform.bzl"),
    ),
    (
        "common/objc/apple_toolchain.bzl",
        include_str!("../builtins_bzl/common/objc/apple_toolchain.bzl"),
    ),
    (
        "common/objc/objc_info.bzl",
        include_str!("../builtins_bzl/common/objc/objc_info.bzl"),
    ),
    (
        "common/paths.bzl",
        include_str!("../builtins_bzl/common/paths.bzl"),
    ),
    (
        "common/python/py_internal.bzl",
        include_str!("../builtins_bzl/common/python/py_internal.bzl"),
    ),
    (
        "common/util.bzl",
        include_str!("../builtins_bzl/common/util.bzl"),
    ),
    (
        "common/xcode/providers.bzl",
        include_str!("../builtins_bzl/common/xcode/providers.bzl"),
    ),
    ("exports.bzl", include_str!("../builtins_bzl/exports.bzl")),
];

/// Where Bazel unpacks the bundled builtins.
// Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:539 ConfiguredRuleClassProvider.Builder.build
pub const BUILTINS_PATH: &str = "/virtual_builtins_bzl";

/// An `InMemoryFileSystem` for bundled builtins .bzl files.
///
/// Java pretends the digest of a bundled file is uniquely determined by its name, not its
/// contents: the contents are guaranteed to not change throughout the lifetime of the server, and
/// different bundled files must have different digests (bzl environment hashes of rule classes
/// defined in two bundled files must differ). So the digest and the fast digest of a file are the
/// hash of its path string.
///
/// PORT: Java's class extends `InMemoryFileSystem` and overrides only `getFastDigest` and
/// `getDigest`. Here it holds one and forwards every method `InMemoryFileSystem` implements; the
/// `FileSystem` methods neither class implements keep their trait defaults, which dispatch on
/// this file system as Java's do.
// Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:105 ConfiguredRuleClassProvider.BundledFileSystem
pub struct BundledFileSystem {
    in_memory: InMemoryFileSystem,
}

impl fmt::Debug for BundledFileSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BundledFileSystem").finish_non_exhaustive()
    }
}

impl BundledFileSystem {
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:106 ConfiguredRuleClassProvider.BundledFileSystem.<init>
    fn new() -> BundledFileSystem {
        BundledFileSystem {
            in_memory: InMemoryFileSystem::new(DigestHashFunction::Sha256),
        }
    }

    /// Writes `files` (root-relative path, contents) under `root`, as Java unpacks the entries of
    /// the builtins zip resource.
    ///
    /// PORT: the zip resource's entries are compiled in ([`BUILTINS_BZL_FILES`]).
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:502 ConfiguredRuleClassProvider.Builder.unpackBuiltinsBzlZipResource
    fn unpack(&self, root: &PathFragment, files: &[(&'static str, &'static str)]) {
        let unpack_entry = |rel: &str, contents: &str| -> io::Result<()> {
            let dest = root.get_relative_str(rel);
            self.create_directory_and_parents(
                &dest.get_parent_directory().expect("an entry has a parent"),
            )?;
            let mut os = self.get_output_stream(&dest, false, false)?;
            os.write_all(contents.as_bytes())?;
            os.flush()
        };
        for (rel, contents) in files {
            if let Err(ex) = unpack_entry(rel, contents) {
                panic!("Error while unpacking builtins_bzl zip resource file: {ex}");
            }
        }
    }
}

impl FileSystem for BundledFileSystem {
    // Java: com/google/devtools/build/lib/vfs/FileSystem.java:71 FileSystem.getDigestFunction
    fn get_digest_function(&self) -> DigestHashFunction {
        self.in_memory.get_digest_function()
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:454 InMemoryFileSystem.supportsModifications
    fn supports_modifications(&self, path: &PathFragment) -> bool {
        self.in_memory.supports_modifications(path)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:459 InMemoryFileSystem.supportsSymbolicLinksNatively
    fn supports_symbolic_links_natively(&self, path: &PathFragment) -> bool {
        self.in_memory.supports_symbolic_links_natively(path)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:464 InMemoryFileSystem.supportsHardLinksNatively
    fn supports_hard_links_natively(&self, path: &PathFragment) -> bool {
        self.in_memory.supports_hard_links_natively(path)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:469 InMemoryFileSystem.mayBeCaseOrNormalizationInsensitive
    fn may_be_case_or_normalization_insensitive(&self) -> bool {
        self.in_memory.may_be_case_or_normalization_insensitive()
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:474 InMemoryFileSystem.createDirectory
    fn create_directory(&self, path: &PathFragment) -> io::Result<bool> {
        self.in_memory.create_directory(path)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:517 InMemoryFileSystem.createDirectoryAndParents
    fn create_directory_and_parents(&self, path: &PathFragment) -> io::Result<()> {
        self.in_memory.create_directory_and_parents(path)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:553 InMemoryFileSystem.getFileSize
    fn get_file_size(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<i64> {
        self.in_memory.get_file_size(path, follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:575 InMemoryFileSystem.delete
    fn delete(&self, path: &PathFragment) -> io::Result<bool> {
        self.in_memory.delete(path)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:607 InMemoryFileSystem.getLastModifiedTime
    fn get_last_modified_time(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<i64> {
        self.in_memory.get_last_modified_time(path, follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:612 InMemoryFileSystem.setLastModifiedTime
    fn set_last_modified_time(&self, path: &PathFragment, new_time: i64) -> io::Result<()> {
        self.in_memory.set_last_modified_time(path, new_time)
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:127 ConfiguredRuleClassProvider.BundledFileSystem.getFastDigest
    fn get_fast_digest(&self, path: &PathFragment) -> io::Result<Option<Vec<u8>>> {
        self.get_digest(path).map(Some)
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:132 ConfiguredRuleClassProvider.BundledFileSystem.getDigest
    fn get_digest(&self, path: &PathFragment) -> io::Result<Vec<u8>> {
        // `hashBytes(StringUnsafe.getInternalStringBytes(path.getPathString()))`: one byte per
        // char of the internal path string.
        self.get_digest_function()
            .hash_reader(&mut &*blaze_util::string_encoding::latin1_encode(
                path.get_path_string(),
            ))
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:399 InMemoryFileSystem.resolveOneLink
    fn resolve_one_link(&self, path: &PathFragment) -> io::Result<Option<PathFragment>> {
        self.in_memory.resolve_one_link(path)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:347 InMemoryFileSystem.stat
    fn stat(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<FileStatus> {
        self.in_memory.stat(path, follow_symlinks)
    }

    // PORT: no Java method; a file system that wraps another forwards it (FileSystem.stat_metadata).
    fn stat_metadata(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<Option<Arc<dyn blaze_vfs::StatMetadata>>> {
        self.in_memory.stat_metadata(path, follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:363 InMemoryFileSystem.statNullable
    fn stat_nullable(&self, path: &PathFragment, follow_symlinks: bool) -> Option<FileStatus> {
        self.in_memory.stat_nullable(path, follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:353 InMemoryFileSystem.statIfFound
    fn stat_if_found(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<Option<FileStatus>> {
        self.in_memory.stat_if_found(path, follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:526 InMemoryFileSystem.createSymbolicLink
    fn create_symbolic_link(
        &self,
        path: &PathFragment,
        target_fragment: &PathFragment,
    ) -> io::Result<()> {
        self.in_memory.create_symbolic_link(path, target_fragment)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:543 InMemoryFileSystem.readSymbolicLink
    fn read_symbolic_link(&self, path: &PathFragment) -> io::Result<PathFragment> {
        self.in_memory.read_symbolic_link(path)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:407 InMemoryFileSystem.exists
    fn exists(&self, path: &PathFragment, follow_symlinks: bool) -> bool {
        self.in_memory.exists(path, follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:558 InMemoryFileSystem.getDirectoryEntries
    fn get_directory_entries(&self, path: &PathFragment) -> io::Result<Vec<String>> {
        self.in_memory.get_directory_entries(path)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:418 InMemoryFileSystem.isReadable
    fn is_readable(&self, path: &PathFragment) -> io::Result<bool> {
        self.in_memory.is_readable(path)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:424 InMemoryFileSystem.setReadable
    fn set_readable(&self, path: &PathFragment, readable: bool) -> io::Result<()> {
        self.in_memory.set_readable(path, readable)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:430 InMemoryFileSystem.isWritable
    fn is_writable(&self, path: &PathFragment) -> io::Result<bool> {
        self.in_memory.is_writable(path)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:436 InMemoryFileSystem.setWritable
    fn set_writable(&self, path: &PathFragment, writable: bool) -> io::Result<()> {
        self.in_memory.set_writable(path, writable)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:442 InMemoryFileSystem.isExecutable
    fn is_executable(&self, path: &PathFragment) -> io::Result<bool> {
        self.in_memory.is_executable(path)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:448 InMemoryFileSystem.setExecutable
    fn set_executable(&self, path: &PathFragment, executable: bool) -> io::Result<()> {
        self.in_memory.set_executable(path, executable)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:412 InMemoryFileSystem.chmod
    fn chmod(&self, path: &PathFragment, mode: u32) -> io::Result<()> {
        self.in_memory.chmod(path, mode)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:619 InMemoryFileSystem.getInputStream
    fn get_input_stream(&self, path: &PathFragment) -> io::Result<Box<dyn Read + Send>> {
        self.in_memory.get_input_stream(path)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:649 InMemoryFileSystem.getxattr
    fn getxattr(
        &self,
        path: &PathFragment,
        name: &str,
        follow_symlinks: bool,
    ) -> io::Result<Option<Vec<u8>>> {
        self.in_memory.getxattr(path, name, follow_symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:624 InMemoryFileSystem.createReadWriteByteChannel
    fn create_read_write_byte_channel(
        &self,
        path: &PathFragment,
    ) -> io::Result<Box<dyn blaze_vfs::SeekableByteChannel>> {
        self.in_memory.create_read_write_byte_channel(path)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:683 InMemoryFileSystem.getOutputStream
    fn get_output_stream(
        &self,
        path: &PathFragment,
        append: bool,
        internal: bool,
    ) -> io::Result<Box<dyn Write + Send>> {
        self.in_memory.get_output_stream(path, append, internal)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:690 InMemoryFileSystem.renameTo
    fn rename_to(&self, source_path: &PathFragment, target_path: &PathFragment) -> io::Result<()> {
        self.in_memory.rename_to(source_path, target_path)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:738 InMemoryFileSystem.createFSDependentHardLink
    fn create_fs_dependent_hard_link(
        &self,
        link_path: &PathFragment,
        original_path: &PathFragment,
    ) -> io::Result<()> {
        self.in_memory
            .create_fs_dependent_hard_link(link_path, original_path)
    }
}

static BUNDLED_FS: OnceLock<FileSystemRef> = OnceLock::new();

/// The process-wide bundled file system holding [`BUILTINS_BZL_FILES`] under
/// [`BUILTINS_PATH`].
pub fn bundled_file_system() -> &'static FileSystemRef {
    BUNDLED_FS.get_or_init(|| {
        let fs = BundledFileSystem::new();
        fs.unpack(&PathFragment::create(BUILTINS_PATH), BUILTINS_BZL_FILES);
        Arc::new(fs)
    })
}

/// Java `rootedPath.getRoot().getFileSystem() instanceof BundledFileSystem`.
pub fn is_bundled_file_system(fs: &FileSystemRef) -> bool {
    BUNDLED_FS.get().is_some_and(|b| Arc::ptr_eq(b, fs))
}

/// Java `ConfiguredRuleClassProvider.getBundledBuiltinsRoot()`.
// Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:751 ConfiguredRuleClassProvider.getBundledBuiltinsRoot
pub fn bundled_builtins_root() -> Root {
    Root::from_path(Path::create_from_str(BUILTINS_PATH, bundled_file_system()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The positions of `name` as a whole identifier in `text`.
    fn identifier_positions(text: &str, name: &str) -> Vec<usize> {
        let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
        text.match_indices(name)
            .map(|(i, _)| i)
            .filter(|&i| {
                !text[..i].chars().next_back().is_some_and(is_ident)
                    && !text[i + name.len()..].chars().next().is_some_and(is_ident)
            })
            .collect()
    }

    /// The native `cc_common` (`BazelCcModule`) is bound only as `_builtins.internal.cc_common`
    /// (CcRules.java:71). Every builtins file that uses it binds it to a name and only ever reads
    /// attributes off that name (never passes it on), and none of them is `CcToolchainInfo`
    /// (`CcModule.getCcToolchainProvider`, which Blaze leaves `unreachable!` in blaze_rules
    /// cc_module.rs).
    #[test]
    fn bundled_builtins_never_read_cc_toolchain_info_off_the_native_cc_common() {
        const NATIVE: &str = "_builtins.internal.cc_common";
        let mut bindings = 0;
        for (file, contents) in BUILTINS_BZL_FILES {
            let mut aliases = Vec::new();
            for (i, _) in contents.match_indices(NATIVE) {
                let line_start = contents[..i].rfind('\n').map_or(0, |n| n + 1);
                let line_end = contents[i..].find('\n').map_or(contents.len(), |n| i + n);
                let line = &contents[line_start..line_end];
                // Only `<alias> = _builtins.internal.cc_common`, nothing read off it directly.
                let (alias, value) = line
                    .split_once('=')
                    .unwrap_or_else(|| panic!("{file}: {line:?} is no binding"));
                assert_eq!(value.trim(), NATIVE, "{file}: {line:?}");
                let alias = alias.trim();
                assert!(
                    !alias.is_empty()
                        && alias.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
                    "{file}: {line:?}"
                );
                aliases.push(alias.to_owned());
                bindings += 1;
            }
            for alias in &aliases {
                for i in identifier_positions(contents, alias) {
                    let rest = &contents[i + alias.len()..];
                    if rest.trim_start().starts_with('=') && !rest.trim_start().starts_with("==") {
                        continue; // the binding
                    }
                    let attribute = rest.strip_prefix('.').unwrap_or_else(|| {
                        panic!("{file}: `{alias}` is used other than by reading an attribute")
                    });
                    let name: String = attribute
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    assert_ne!(name, "CcToolchainInfo", "{file}: `{alias}.CcToolchainInfo`");
                }
            }
        }
        // cc_common.bzl, cc_common_bazel.bzl, compile_build_variables.bzl, lto_backends.bzl.
        assert_eq!(bindings, 4);
    }

    fn bundled_file() -> PathFragment {
        PathFragment::create(BUILTINS_PATH).get_relative_str("bazel/exports.bzl")
    }

    // A bundled file's digest is the hash of its path string, not of its contents.
    #[test]
    fn digest_is_the_hash_of_the_path_string() {
        let fs = bundled_file_system();
        let path = bundled_file();
        let expected = DigestHashFunction::Sha256
            .hash_reader(&mut path.get_path_string().as_bytes())
            .unwrap();
        assert_eq!(fs.get_digest(&path).unwrap(), expected);
        assert_eq!(fs.get_fast_digest(&path).unwrap(), Some(expected));
    }

    // Java inherits createReadWriteByteChannel and getxattr from InMemoryFileSystem.
    #[test]
    fn inherited_methods_are_the_in_memory_file_systems() {
        let fs = BundledFileSystem::new();
        let root = PathFragment::create(BUILTINS_PATH);
        fs.unpack(&root, &[("a/b.bzl", "x = 1\n")]);
        let file = root.get_relative_str("a/b.bzl");

        // The channel truncates the file (FileSystem.java:744, InMemoryFileInfo.java:100).
        let mut channel = fs.create_read_write_byte_channel(&file).unwrap();
        assert_eq!(fs.get_file_size(&file, true).unwrap(), 0);
        channel.write_all(b"y = 2\n").unwrap();
        channel.set_position(0).unwrap();
        let mut buf = [0u8; 16];
        let n = channel.read(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"y = 2\n");
        drop(channel);
        assert_eq!(fs.get_file_size(&file, true).unwrap(), 6);

        assert_eq!(fs.getxattr(&file, "user.foo", true).unwrap(), None);
        let dir_err = fs.getxattr(&root.get_relative_str("a"), "user.foo", true);
        assert!(
            dir_err
                .unwrap_err()
                .to_string()
                .contains("(Is a directory)")
        );
        assert!(fs.supports_modifications(&file));
        assert_eq!(
            fs.get_directory_entries(&root).unwrap(),
            vec!["a".to_owned()]
        );
    }
}
