//! Port of `lib/vfs/FileSystemUtils.java`.
//!
//! PORT: some callers in higher crates still carry local copies of single methods (see the
//! `FileSystemUtils.java` markers across the crates); this module is the crate's port of the
//! class and of the methods its test exercises.

use std::borrow::Cow;
use std::fmt;
use std::io::{self, Read, Write};

use blaze_util::string_encoding::{
    java_new_string_utf8, latin1_decode, latin1_encode_lossy, platform_to_internal,
};

use crate::dirent::DirentType;
use crate::file_status::FileStatus;
use crate::file_system::{FileSystemExt, FileSystemRef, translate_nio_to_io_exception};
use crate::java_exception_class::is_file_not_found_exception;
use crate::path::{NOW_SENTINEL_TIME, Path};
use crate::path_fragment::PathFragment;
use crate::symlinks::Symlinks;
use crate::unix_file_system::NioFileSystemException;

/// The charsets the callers of the charset-taking methods pass (`java.nio.charset.Charset`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charset {
    /// `ISO_8859_1`: one byte per char; a char above U+00FF is written as '?'.
    Iso8859_1,
    /// `UTF_8`: malformed input is read as U+FFFD.
    Utf8,
}

impl Charset {
    /// The bytes a `Writer` with this charset writes for `s`.
    fn encode(self, s: &str) -> Cow<'_, [u8]> {
        match self {
            Charset::Iso8859_1 => latin1_encode_lossy(s),
            Charset::Utf8 => Cow::Borrowed(s.as_bytes()),
        }
    }

    /// `new String(bytes, charset)`.
    fn decode(self, bytes: &[u8]) -> String {
        match self {
            Charset::Iso8859_1 => latin1_decode(bytes).into_owned(),
            Charset::Utf8 => java_new_string_utf8(bytes),
        }
    }
}

// PORT: skipped (dead-at-pin): only FileSystemUtilsTest calls it: FileSystemUtils.relativePath
/// Removes the shortest suffix beginning with '.' from the base name of `filename`; a base name
/// without '.' leaves it unchanged ("foo/bar.x" gives "foo/bar"). A base name made only of '.'
/// loses one '.'.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:128 FileSystemUtils.removeExtension
pub fn remove_extension(filename: &str) -> &str {
    let Some(last_dot_index) = filename.rfind('.') else {
        return filename;
    };
    if let Some(last_slash_index) = filename.rfind('/')
        && last_slash_index > last_dot_index
    {
        return filename;
    }
    &filename[..last_dot_index]
}

/// [`remove_extension`] on the base name of `path`; `None` (Java's null) if `path` has no
/// segments.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:149 FileSystemUtils.removeExtension
pub fn remove_extension_fragment(path: &PathFragment) -> Option<PathFragment> {
    path.replace_name(remove_extension(path.get_base_name()))
}

/// [`remove_extension`] on the base name of `path`, as a path of the same file system.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:164 FileSystemUtils.removeExtension
pub fn remove_extension_path(path: &Path) -> Path {
    // Java passes the null of the fragment version (the root) on to `getPath`, which throws.
    let fragment = remove_extension_fragment(path.as_fragment())
        .unwrap_or_else(|| panic!("NullPointerException: {path} has no base name"));
    path.get_file_system().get_path_fragment(&fragment)
}

/// `path` with the extension of its last segment replaced by `new_extension`; `None` iff `path`
/// has no segments.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:173 FileSystemUtils.replaceExtension
pub fn replace_extension(path: &PathFragment, new_extension: &str) -> Option<PathFragment> {
    path.replace_name(&format!(
        "{}{new_extension}",
        remove_extension(path.get_base_name())
    ))
}

/// `path` with the suffix `old_extension` of its last segment replaced by `new_extension`;
/// `None` if `path` has no segments or its base name does not end with `old_extension`.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:183 FileSystemUtils.replaceExtension
pub fn replace_extension_with_old(
    path: &PathFragment,
    new_extension: &str,
    old_extension: &str,
) -> Option<PathFragment> {
    let base = path.get_base_name();
    let stem = base.strip_suffix(old_extension)?;
    path.replace_name(&format!("{stem}{new_extension}"))
}

/// [`replace_extension`] on a path, as a path of the same file system; `None` iff `path` has no
/// segments.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:198 FileSystemUtils.replaceExtension
pub fn replace_extension_path(path: &Path, new_extension: &str) -> Option<Path> {
    replace_extension(path.as_fragment(), new_extension)
        .map(|fragment| path.get_file_system().get_path_fragment(&fragment))
}

/// `path` with `to_append` added to its last segment before the extension; `None` if `path` has
/// no segments.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:216 FileSystemUtils.appendWithoutExtension
pub fn append_without_extension(path: &PathFragment, to_append: &str) -> Option<PathFragment> {
    path.replace_name(&append_without_extension_to_name(
        path.get_base_name(),
        to_append,
    ))
}

/// `name` with `to_append` inserted before its last '.', or at the end if `name` has no '.' after
/// its first char: ("libfoo.jar", "-src") gives "libfoo-src.jar", ("libfoo", "-src")
/// "libfoo-src".
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:230 FileSystemUtils.appendWithoutExtension
fn append_without_extension_to_name(name: &str, to_append: &str) -> String {
    match name.rfind('.') {
        Some(dot_index) if dot_index > 0 => {
            let (base_name, extension) = name.split_at(dot_index);
            format!("{base_name}{to_append}{extension}")
        }
        _ => format!("{name}{to_append}"),
    }
}

/// Returns the current working directory (Java's system property `user.dir`) as a path of `fs`.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:245 FileSystemUtils.getWorkingDirectory
pub fn get_working_directory(fs: &FileSystemRef) -> Path {
    fs.get_path_fragment(&get_working_directory_fragment())
}

/// Returns the current working directory (Java's system property `user.dir`, "/" when it is not
/// set), reencoded from the platform encoding to the internal representation.
///
/// PORT: `user.dir` is the working directory of the JVM; here it is the process's working
/// directory, read when called. When it cannot be read (`getcwd` fails, for example because the
/// directory was removed), the result is "/", the default Java gives for an unset `user.dir`.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:253 FileSystemUtils.getWorkingDirectory
pub fn get_working_directory_fragment() -> PathFragment {
    match std::env::current_dir() {
        Ok(cwd) => PathFragment::create(&platform_to_internal(cwd.as_os_str())),
        Err(_) => PathFragment::create("/"),
    }
}

/// "Touches" `path`, following symbolic links: creates an empty file if nothing exists there,
/// otherwise sets its modification time to now.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:269 FileSystemUtils.touchFile
pub fn touch_file(path: &Path) -> io::Result<()> {
    if path.exists() {
        path.set_last_modified_time(NOW_SENTINEL_TIME)
    } else {
        create_empty_file(path)
    }
}

/// Creates an empty regular file at `path`, following symbolic links.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:284 FileSystemUtils.createEmptyFile
pub fn create_empty_file(path: &Path) -> io::Result<()> {
    // getOutputStream().close()
    path.get_output_stream()?.flush()
}

/// Creates the symbolic link `link` to `target`, or points an existing one there, creating
/// missing ancestor directories of `link`. Not atomic. A `NotASymlinkException` if something
/// other than a symbolic link exists at `link`.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:329 FileSystemUtils.ensureSymbolicLink
pub fn ensure_symbolic_link(link: &Path, target: &PathFragment) -> io::Result<()> {
    let mut parent_known_to_exist = false;
    // readSymbolicLink throws if the path exists and is not a symbolic link.
    match link.read_symbolic_link() {
        Ok(existing) => {
            if &existing == target {
                return Ok(());
            }
            // The symbolic link exists but points elsewhere.
            link.delete()?;
            parent_known_to_exist = true;
        }
        // Nothing exists at the path.
        Err(e) if is_file_not_found_exception(&e) => {}
        Err(e) => return Err(e),
    }
    if !parent_known_to_exist {
        link.get_parent_directory()
            .unwrap_or_else(|| panic!("NullPointerException: {link} has no parent directory"))
            .create_directory_and_parents()?;
    }
    link.create_symbolic_link_to_fragment(target)
}

/// Copies the file `from` to `to`, replacing `to`; keeps the modification time and the
/// permissions. A symbolic link at `from` is followed, one at `to` replaced. A directory at
/// `from` is refused. `FileNotFoundException` if `from` or the parent directory of `to` does not exist.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:387 FileSystemUtils.copyFile
pub fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    let stat = from.stat()?;
    copy_file_with_stat(from, to, &stat)
}

// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:391 FileSystemUtils.copyFile
fn copy_file_with_stat(from: &Path, to: &Path, stat: &FileStatus) -> io::Result<()> {
    if !stat.is_file() {
        return Err(io::Error::other(format!("don't know how to copy {from}")));
    }
    let from_nio = from.get_file_system().get_nio_path(from.as_fragment());
    let to_nio = to.get_file_system().get_nio_path(to.as_fragment());
    if let (Some(from_nio), Some(to_nio)) = (from_nio, to_nio) {
        // The fast path: Files.copy(fromNio, toNio, REPLACE_EXISTING, COPY_ATTRIBUTES).
        return nio_copy_file(
            from.as_fragment().get_path_string(),
            &from_nio,
            to.as_fragment().get_path_string(),
            &to_nio,
        )
        .map_err(|e| translate_nio_to_io_exception(from.as_fragment(), e));
    }
    // A symbolic link at the target is replaced, not followed.
    to.delete()?;
    {
        let mut input = from.get_input_stream()?;
        let mut out = to.get_output_stream()?;
        io::copy(&mut input, &mut out)?;
        out.flush()?;
    }
    to.set_last_modified_time(stat.get_last_modified_time())?;
    // PORT: Java falls back to setReadable/setWritable/setExecutable when getPermissions() is -1
    // (a status without permissions); a Blaze FileStatus always carries the mode.
    to.chmod(stat.get_permissions())
}

/// `Files.copy(from, to, REPLACE_EXISTING, COPY_ATTRIBUTES)` on the local file system, for a
/// source that is (or links to) a regular file: the JDK's Unix copy. Its errors are the
/// `java.nio.file` exceptions ([`NioFileSystemException`]) naming `from_name` or `to_name`.
///
/// An existing target is removed first (a directory with `rmdir`, anything else with `unlink`;
/// a directory that is not empty is a `DirectoryNotEmptyException`), unless it is the source
/// itself, in which case nothing happens. The new file is created exclusively with the source's
/// mode, the bytes are transferred, then the owner and mode (failures ignored), the extended
/// attributes (failures ignored), and the access and modification times are copied. If anything
/// fails after the target was created, the target is removed again.
// Java (JDK): java.base/sun/nio/fs/UnixFileSystem.java UnixFileSystem.copy
// Java (JDK): java.base/sun/nio/fs/UnixFileSystem.java UnixFileSystem.copyFile
fn nio_copy_file(
    from_name: &str,
    from_nio: &std::path::Path,
    to_name: &str,
    to_nio: &std::path::Path,
) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    // Attributes of the source, following links.
    let source_attrs = std::fs::metadata(from_nio)
        .map_err(|e| NioFileSystemException::from_errno(from_name, &e))?;
    // Attributes of the target, not following links; an error counts as no target.
    if let Ok(target_attrs) = std::fs::symlink_metadata(to_nio) {
        if source_attrs.dev() == target_attrs.dev() && source_attrs.ino() == target_attrs.ino() {
            return Ok(());
        }
        let removed = if target_attrs.is_dir() {
            std::fs::remove_dir(to_nio)
        } else {
            std::fs::remove_file(to_nio)
        };
        if let Err(x) = removed {
            if target_attrs.is_dir()
                && matches!(x.raw_os_error(), Some(libc::EEXIST) | Some(libc::ENOTEMPTY))
            {
                return Err(NioFileSystemException::directory_not_empty(to_name));
            }
            return Err(NioFileSystemException::from_errno(to_name, &x));
        }
    }
    let mut fi = std::fs::File::open(from_nio)
        .map_err(|e| NioFileSystemException::from_errno(from_name, &e))?;
    let mut fo = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(source_attrs.mode() & 0o7777)
        .open(to_nio)
        .map_err(|e| NioFileSystemException::from_errno(to_name, &e))?;
    let mut copy_rest = || -> io::Result<()> {
        io::copy(&mut fi, &mut fo).map_err(|e| {
            NioFileSystemException::from_errno_with_other(from_name, Some(to_name), &e)
        })?;
        // Owner, then mode. Under COPY_ATTRIBUTES only an error on the basic set (times) ends
        // the copy.
        if std::os::unix::fs::fchown(&fo, Some(source_attrs.uid()), Some(source_attrs.gid()))
            .is_ok()
        {
            let _ = fo.set_permissions(std::fs::Permissions::from_mode(source_attrs.mode()));
        }
        copy_extended_attributes(&fi, &fo);
        let times = std::fs::FileTimes::new()
            .set_accessed(source_attrs.accessed()?)
            .set_modified(source_attrs.modified()?);
        fo.set_times(times)
            .map_err(|e| NioFileSystemException::from_errno(to_name, &e))
    };
    let result = copy_rest();
    drop(fo);
    if result.is_err() {
        let _ = std::fs::remove_file(to_nio);
    }
    result
}

/// Copies every extended attribute of the open file `ofd` to `nfd`, ignoring failures: the list
/// of names is read into a buffer of 1024 bytes, doubled on `ERANGE` while below 32 KiB; an
/// attribute that cannot be read or written is skipped.
// Java (JDK): java.base/sun/nio/fs/LinuxUserDefinedFileAttributeView.java LinuxUserDefinedFileAttributeView.copyExtendedAttributes
fn copy_extended_attributes(ofd: &std::fs::File, nfd: &std::fs::File) {
    use std::os::fd::AsRawFd;
    let mut size: usize = 1024;
    loop {
        let mut buffer = vec![0u8; size];
        // SAFETY: the buffer holds `size` writable bytes.
        let n = unsafe { libc::flistxattr(ofd.as_raw_fd(), buffer.as_mut_ptr().cast(), size) };
        if n < 0 {
            if io::Error::last_os_error().raw_os_error() == Some(libc::ERANGE) && size < 32 * 1024 {
                size *= 2;
                continue;
            }
            // The list of attributes cannot be read.
            return;
        }
        for name in buffer[..n as usize].split(|&b| b == 0) {
            if !name.is_empty() {
                let _ = copy_extended_attribute(ofd, name, nfd);
            }
        }
        return;
    }
}

// Java (JDK): java.base/sun/nio/fs/LinuxUserDefinedFileAttributeView.java LinuxUserDefinedFileAttributeView.copyExtendedAttribute
fn copy_extended_attribute(
    ofd: &std::fs::File,
    name: &[u8],
    nfd: &std::fs::File,
) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let name = std::ffi::CString::new(name).map_err(io::Error::other)?;
    // SAFETY: a null buffer of size 0 asks for the value's size.
    let size = unsafe { libc::fgetxattr(ofd.as_raw_fd(), name.as_ptr(), std::ptr::null_mut(), 0) };
    if size < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut buffer = vec![0u8; size as usize];
    // SAFETY: the buffer holds `buffer.len()` writable bytes.
    let size = unsafe {
        libc::fgetxattr(
            ofd.as_raw_fd(),
            name.as_ptr(),
            buffer.as_mut_ptr().cast(),
            buffer.len(),
        )
    };
    if size < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the first `size` bytes of the buffer were written by fgetxattr.
    let r = unsafe {
        libc::fsetxattr(
            nfd.as_raw_fd(),
            name.as_ptr(),
            buffer.as_ptr().cast(),
            size as usize,
            0,
        )
    };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// How [`move_file`] moved the file.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:428 FileSystemUtils.MoveResult
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveResult {
    /// Moved at the file system level.
    FileMoved,
    /// Copied and then deleted, because the move failed.
    FileCopied,
}

/// Moves a file or symbolic link, replacing the destination, without following symbolic links.
/// Not guaranteed to be atomic. When the rename fails (usually across file systems), copies the
/// file (keeping its permissions and modification time) or recreates the symbolic link, then
/// deletes the source, and says so in the result.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:455 FileSystemUtils.moveFile
pub fn move_file(from: &Path, to: &Path) -> io::Result<MoveResult> {
    if from.rename_to(to).is_ok() {
        return Ok(MoveResult::FileMoved);
    }
    // Fall back to a copy.
    let stat = from.stat_with(Symlinks::Nofollow)?;
    if stat.is_file() {
        copy_file_with_stat(from, to, &stat)?;
    } else if stat.is_symbolic_link() {
        let target_path = from.read_symbolic_link()?;
        if to.create_symbolic_link_to_fragment(&target_path).is_err() {
            // May have failed because the target exists and is not a symbolic link.
            to.delete()?;
            to.create_symbolic_link_to_fragment(&target_path)?;
        }
    } else {
        return Err(io::Error::other(format!("Don't know how to move {from}")));
    }
    if let Err(e) = from.delete() {
        // The source could not be deleted: delete the destination.
        // PORT: Java adds a failure of that delete to `e` as a suppressed exception; an
        // `io::Error` has no list of suppressed errors, so it is dropped.
        let _ = to.delete();
        return Err(e);
    }
    Ok(MoveResult::FileCopied)
}

/// Atomically renames `source` to `target`, tolerating a concurrent creation of `target`. The
/// parent directories of `target` must exist.
///
/// PORT: Java catches a `FileAccessException` and, on Windows only, deletes the source when the
/// target exists; Blaze runs on Linux, where the exception is rethrown, so this is the rename.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:509 FileSystemUtils.renameToleratingConcurrentCreation
pub fn rename_tolerating_concurrent_creation(source: &Path, target: &Path) -> io::Result<()> {
    source.rename_to(target)
}

/// All paths below `root` for which `predicate` is true. Symbolic links are not followed and
/// may be in the result. An error if `root` is not a directory.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:536 FileSystemUtils.traverseTree
pub fn traverse_tree(root: &Path, predicate: &dyn Fn(&Path) -> bool) -> io::Result<Vec<Path>> {
    let mut paths = Vec::new();
    traverse_tree_into(&mut paths, root, predicate)?;
    Ok(paths)
}

/// Adds to `paths` all paths below `root` for which `predicate` is true. Symbolic links are not
/// followed and may be added. An error if `root` is not a directory.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:550 FileSystemUtils.traverseTree
pub fn traverse_tree_into(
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

/// Copies all trees below the directory `from` to below `to`, overwriting files there; symbolic
/// links are copied as they are. `to` must not be below `from` (a panic, Java's
/// `IllegalArgumentException`). `FileNotFoundException` if `from` does not exist.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:575 FileSystemUtils.copyTreesBelow
pub fn copy_trees_below(from: &Path, to: &Path) -> io::Result<()> {
    if to.starts_with(from) {
        panic!("IllegalArgumentException: {to} is a subdirectory of {from}");
    }
    for dirent in from.readdir(Symlinks::Nofollow)? {
        let from_child = from.get_child(dirent.get_name());
        let to_child = to.get_child(dirent.get_name());
        match dirent.get_type() {
            DirentType::File => copy_file(&from_child, &to_child)?,
            DirentType::Symlink => {
                ensure_symbolic_link(&to_child, &from_child.read_symbolic_link()?)?
            }
            DirentType::Directory => {
                to_child.create_directory()?;
                copy_trees_below(&from_child, &to_child)?;
            }
            _ => {
                return Err(io::Error::other(format!(
                    "Don't know how to copy {from_child}"
                )));
            }
        }
    }
    Ok(())
}

/// Writes lines to `file` using ISO-8859-1 encoding.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:674 FileSystemUtils.writeIsoLatin1
pub fn write_iso_latin1(file: &Path, lines: &[&str]) -> io::Result<()> {
    write_lines_as(file, Charset::Iso8859_1, lines)
}

/// Appends lines to `file` using ISO-8859-1 encoding.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:682 FileSystemUtils.appendIsoLatin1
pub fn append_iso_latin1(file: &Path, lines: &[&str]) -> io::Result<()> {
    append_lines_as(file, Charset::Iso8859_1, lines)
}

/// Writes `content` to `output_file` as ISO-8859-1 bytes, following symbolic links.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:692 FileSystemUtils.writeContentAsLatin1
pub fn write_content_as_latin1(output_file: &Path, content: &str) -> io::Result<()> {
    write_content_with_charset(output_file, Charset::Iso8859_1, content)
}

/// Writes `content` to `output_file` in `charset`, following symbolic links.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:701 FileSystemUtils.writeContent
pub fn write_content_with_charset(
    output_file: &Path,
    charset: Charset,
    content: &str,
) -> io::Result<()> {
    write_content(output_file, &charset.encode(content))
}

/// Writes `content` to `output_file`, following symbolic links.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:711 FileSystemUtils.writeContent
pub fn write_content(output_file: &Path, content: &[u8]) -> io::Result<()> {
    let mut out = output_file.get_output_stream()?;
    out.write_all(content)?;
    out.flush()
}

/// Writes `lines` to `file` in `charset`, each followed by '\n', after creating the parent
/// directories.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:717 FileSystemUtils.writeLinesAs
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:723 FileSystemUtils.writeLinesAs
pub fn write_lines_as(file: &Path, charset: Charset, lines: &[&str]) -> io::Result<()> {
    write_lines(file, charset, lines, false)
}

/// Appends `lines` to `file` in `charset`, each followed by '\n', after creating the parent
/// directories.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:731 FileSystemUtils.appendLinesAs
pub fn append_lines_as(file: &Path, charset: Charset, lines: &[&str]) -> io::Result<()> {
    write_lines(file, charset, lines, true)
}

/// The body of `writeLinesAs` and `appendLinesAs`: `CharSink.writeLines(lines, "\n")` on the
/// file's byte sink.
fn write_lines(file: &Path, charset: Charset, lines: &[&str], append: bool) -> io::Result<()> {
    if let Some(parent) = file.get_parent_directory() {
        parent.create_directory_and_parents()?;
    }
    let mut out = file.get_output_stream_with(append, false)?;
    for line in lines {
        out.write_all(&charset.encode(line))?;
        out.write_all(b"\n")?;
    }
    out.flush()
}

/// Writes `new_content` to `output_file` only if its contents differ, so that the times stay
/// unchanged otherwise; follows symbolic links. A file that cannot be read counts as different;
/// one that is not writable is deleted before the write.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:745 FileSystemUtils.maybeUpdateContent
pub fn maybe_update_content(output_file: &Path, new_content: &[u8]) -> io::Result<()> {
    // A read error is ignored: the comparison only saves work.
    match read_content(output_file).ok() {
        None => write_content(output_file, new_content),
        Some(current_content) => {
            if new_content != current_content.as_slice() {
                if !output_file.is_writable()? {
                    output_file.delete()?;
                }
                write_content(output_file, new_content)?;
            }
            Ok(())
        }
    }
}

/// The contents of `input_file` decoded as ISO-8859-1 (one char per byte).
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:784 FileSystemUtils.readContentAsLatin1
pub fn read_content_as_latin1(input_file: &Path) -> io::Result<String> {
    Ok(Charset::Iso8859_1.decode(&read_content(input_file)?))
}

/// The lines of the ISO-8859-1 text file `input_file`.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:794 FileSystemUtils.readLinesAsLatin1
pub fn read_lines_as_latin1(input_file: &Path) -> io::Result<Vec<String>> {
    read_lines(input_file, Charset::Iso8859_1)
}

/// The lines of the text file `input_file` in `charset`: `CharSource.readLines`, where a line
/// ends at "\n", "\r\n" or "\r", the terminators are dropped, and a terminator at the end of
/// the file adds no empty line.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:804 FileSystemUtils.readLines
pub fn read_lines(input_file: &Path, charset: Charset) -> io::Result<Vec<String>> {
    let text = read_content_with_charset(input_file, charset)?;
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\n' => lines.push(std::mem::take(&mut current)),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::take(&mut current));
            }
            _ => current.push(c),
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    Ok(lines)
}

/// The entire contents of `input_file`.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:814 FileSystemUtils.readContent
pub fn read_content(input_file: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input_file.get_input_stream()?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The entire contents of `input_file` decoded in `charset`.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:821 FileSystemUtils.readContent
pub fn read_content_with_charset(input_file: &Path, charset: Charset) -> io::Result<String> {
    Ok(charset.decode(&read_content(input_file)?))
}

/// Reads the contents of `path`, which must be exactly `file_size` bytes long.
///
/// The check is meant to catch a file system that returns truncated contents, or a file that
/// was truncated or appended to concurrently: fewer bytes is a [`ShortReadIOException`], more a
/// [`LongReadIOException`].
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:868 FileSystemUtils.readWithKnownFileSize
pub fn read_with_known_file_size(path: &Path, file_size: i64) -> io::Result<Vec<u8>> {
    assert!(
        file_size >= 0,
        "IllegalArgumentException: fileSize needs to be >=0, but it is {file_size}"
    );
    if file_size > i32::MAX as i64 {
        return Err(io::Error::other(
            "Cannot read file with size larger than 2GB",
        ));
    }
    let size = file_size as usize;
    let mut bytes = vec![0u8; size];
    let mut input = io::BufReader::new(path.get_input_stream()?);
    // ByteStreams.read: reads until `size` bytes or the end of the stream.
    let mut read = 0;
    while read < size {
        match input.read(&mut bytes[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    if read != size {
        return Err(io::Error::other(ShortReadIOException {
            path: path.get_path_string().to_owned(),
            file_size: size as i32,
            num_bytes_read: read as i32,
        }));
    }
    let mut eof = [0u8; 1];
    let more = loop {
        match input.read(&mut eof) {
            Ok(n) => break n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    };
    if more != 0 {
        return Err(io::Error::other(LongReadIOException {
            path: path.get_path_string().to_owned(),
            file_size: size as i32,
        }));
    }
    Ok(bytes)
}

/// The error of [`read_with_known_file_size`] when fewer bytes than expected are read. Carried
/// as the inner error of an [`io::Error`]; detect it with [`ShortReadIOException::is`].
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:829 FileSystemUtils.ShortReadIOException
#[derive(Debug, Clone)]
pub struct ShortReadIOException {
    pub path: String,
    pub file_size: i32,
    pub num_bytes_read: i32,
}

impl ShortReadIOException {
    /// Whether `e` is a `ShortReadIOException`.
    pub fn is(e: &io::Error) -> bool {
        e.get_ref()
            .is_some_and(|r| r.downcast_ref::<ShortReadIOException>().is_some())
    }
}

impl fmt::Display for ShortReadIOException {
    // Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:834 ShortReadIOException.<init>
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Unexpected short read from file '{}' (expected {}, got {} bytes)",
            self.path, self.file_size, self.num_bytes_read
        )
    }
}

impl std::error::Error for ShortReadIOException {}

/// The error of [`read_with_known_file_size`] when more bytes than expected could be read.
/// Carried as the inner error of an [`io::Error`]; detect it with [`LongReadIOException::is`].
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:847 FileSystemUtils.LongReadIOException
#[derive(Debug, Clone)]
pub struct LongReadIOException {
    pub path: String,
    pub file_size: i32,
}

impl LongReadIOException {
    /// Whether `e` is a `LongReadIOException`.
    pub fn is(e: &io::Error) -> bool {
        e.get_ref()
            .is_some_and(|r| r.downcast_ref::<LongReadIOException>().is_some())
    }
}

impl fmt::Display for LongReadIOException {
    // Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:851 LongReadIOException.<init>
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "File '{}' is unexpectedly longer than {} bytes)",
            self.path, self.file_size
        )
    }
}

impl std::error::Error for LongReadIOException {}

/// Whether `path` starts with any of `prefixes`.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:919 FileSystemUtils.startsWithAny
pub fn starts_with_any_fragment(path: &PathFragment, prefixes: &[PathFragment]) -> bool {
    prefixes.iter().any(|prefix| path.starts_with(prefix))
}

/// Creates the hard link `link_path` to the file `original_path`; for a directory, creates a
/// link below `link_path` for every file below it, recursively (an empty directory creates
/// nothing). Missing parent directories of a link are created.
// Java: com/google/devtools/build/lib/vfs/FileSystemUtils.java:937 FileSystemUtils.createHardLink
pub fn create_hard_link(link_path: &Path, original_path: &Path) -> io::Result<()> {
    if original_path.is_directory() {
        for original_subpath in original_path.get_directory_entries()? {
            let link_subpath = link_path.get_relative(&original_subpath.relative_to(original_path));
            create_hard_link(&link_subpath, &original_subpath)?;
        }
    } else {
        let parent_dir = link_path
            .get_parent_directory()
            .unwrap_or_else(|| panic!("NullPointerException: {link_path} has no parent directory"));
        if !parent_dir.exists() {
            parent_dir.create_directory_and_parents()?;
        }
        original_path.create_hard_link(link_path)?;
    }
    Ok(())
}
