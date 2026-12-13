//! `lib/vfs/inmemoryfs`: `InMemoryFileSystem` and its node classes (`InMemoryContentInfo`,
//! `InMemoryDirectoryInfo`, `InMemoryLinkInfo`, `FileInfo`, `InMemoryFileInfo`).
//!
//! Bazel's tests build their file trees on this class. A Bazel server creates in-memory file
//! systems in six production places at the pin; those are subclasses or other classes, and each
//! has its own port:
//! - `ConfiguredRuleClassProvider.BundledFileSystem` (the bundled builtins .bzl files):
//!   `blaze_sky_loading::bundled_fs`;
//! - `RemoteActionFileSystem.RemoteInMemoryFileSystem` (the remote output tree):
//!   `blaze_exec::exec::remote_action_file_system`;
//! - `RemoteExternalOverlayFileSystem` (a `RemoteInMemoryFileSystem` for the remote repository
//!   contents cache): `blaze_repo_rules` and `blaze_runtime`;
//! - `ModuleFileFunction.maybePatchModuleFile` (the `single_version_override` patches applied to a
//!   copy of MODULE.bazel at `/module`): a temporary directory, with Java's `/module` path in the
//!   messages (`blaze_bzlmod::skyframe::module_file_function`);
//! - `BuildStartingEvent.usesInMemoryFileSystem` has no reader, and `ExternalFilesHelper` and
//!   `SerializationRegistrySetupHelpers` name the class in comments only.
//!
//! Locks: Java's `InMemoryFileSystem` monitor is [`InMemoryFileSystem::monitor`] (reentrant, held
//! where Java is `synchronized`). Each node's own monitor guards its times and permissions
//! (`InMemoryContentInfo.state`); a file's contents and a directory's entries have a lock of
//! their own, which may be held while the node's state lock is taken (a write, `addChild`), never
//! the other way round.
//!
//! PORT: Java's `stat` returns the inode itself (a live `FileStatus`); here a stat is a
//! [`FileStatus`] snapshot of the inode, taken field by field as Java's callers read it.
//!
//! PORT: a directory holds its own `"."` entry and its parent's `".."`, as in Java; with
//! reference counting these cycles are never freed, so nodes live as long as the process.

use std::collections::VecDeque;
use std::fmt;
use std::io::{self, Read, Write};
use std::sync::Arc;

use blaze_util::java_hash_map::{JavaHashTable, JavaStringKey};
use blaze_util::profiler::Clock;
use parking_lot::{Mutex, ReentrantMutex};

use crate::digest_hash_function::DigestHashFunction;
use crate::file_status::{FileStatus, StatMetadata};
use crate::file_system::{
    FileSymlinkLoopException, FileSystem, NotASymlinkException, SeekableByteChannel,
};
use crate::path::NOW_SENTINEL_TIME;
use crate::path_fragment::PathFragment;

const S_IFLNK: u32 = 0o120000;
const S_IFREG: u32 = 0o100000;
const S_IFDIR: u32 = 0o040000;

/// The wall clock `new InMemoryFileSystem(hashFunction)` uses (`new JavaClock()`).
///
/// PORT: `blaze_events::ui::JavaClock` sits above this crate and implements another `Clock`
/// trait; this one is its port at this level (the file system itself reads only
/// `currentTimeMillis`).
#[derive(Debug)]
struct WallClock;

impl Clock for WallClock {
    // Java: com/google/devtools/build/lib/clock/JavaClock.java:25 JavaClock.currentTimeMillis
    fn current_time_millis(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }

    /// `System.nanoTime()`, which on Linux is `CLOCK_MONOTONIC` (HotSpot's `os::javaTimeNanos`).
    // Java: com/google/devtools/build/lib/clock/JavaClock.java:31 JavaClock.nanoTime
    fn nano_time(&self) -> i64 {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `ts` is a valid timespec for clock_gettime to write.
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
        ts.tv_sec * 1_000_000_000 + ts.tv_nsec
    }
}

/// The errors that [`InMemoryFileSystem`] might issue for different sorts of IO failures.
// Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:96 InMemoryFileSystem.Errno
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Errno {
    Enoent,
    Eacces,
    Enotdir,
    Eexist,
    Ebusy,
    Enotempty,
    Eisdir,
    Eloop,
}

impl Errno {
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:108 InMemoryFileSystem.Errno.<init>
    fn message(self) -> &'static str {
        match self {
            Errno::Enoent => "No such file or directory",
            Errno::Eacces => "Permission denied",
            Errno::Enotdir => "Not a directory",
            Errno::Eexist => "File exists",
            Errno::Ebusy => "Device or resource busy",
            Errno::Enotempty => "Directory not empty",
            Errno::Eisdir => "Is a directory",
            Errno::Eloop => "Too many levels of symbolic links",
        }
    }

    /// A new error for this errno. The message contains `path`, and is consistent with the
    /// messages of the native file system: `<path> (<message>)`.
    ///
    /// The kind carries Java's class: `FileNotFoundException` is `NotFound`,
    /// `FileAccessException` is `PermissionDenied`, `FileSymlinkLoopException` is its own type;
    /// the rest are plain `IOException`s, with the kind of their errno.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:127 InMemoryFileSystem.Errno.exception
    fn exception(self, path: &PathFragment) -> io::Error {
        let m = format!("{} ({})", path.get_path_string(), self.message());
        match self {
            Errno::Eacces => io::Error::new(io::ErrorKind::PermissionDenied, m),
            Errno::Enoent => io::Error::new(io::ErrorKind::NotFound, m),
            Errno::Eloop => FileSymlinkLoopException::new_error(path),
            Errno::Enotdir => io::Error::new(io::ErrorKind::NotADirectory, m),
            Errno::Eexist => io::Error::new(io::ErrorKind::AlreadyExists, m),
            Errno::Ebusy => io::Error::new(io::ErrorKind::ResourceBusy, m),
            Errno::Enotempty => io::Error::new(io::ErrorKind::DirectoryNotEmpty, m),
            Errno::Eisdir => io::Error::new(io::ErrorKind::IsADirectory, m),
        }
    }
}

impl fmt::Display for Errno {
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:118 InMemoryFileSystem.Errno.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

/// Either an inode or an error.
// Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:780 InMemoryFileSystem.InodeOrErrno
pub(crate) enum InodeOrErrno {
    Inode(Arc<InMemoryContentInfo>),
    Errno(Errno),
}

impl InodeOrErrno {
    /// Returns the inode or throws the error.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:785 InMemoryFileSystem.InodeOrErrno.inodeOrThrow
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:113 InMemoryFileSystem.Errno.inodeOrThrow
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:127 InMemoryContentInfo.inodeOrThrow
    fn inode_or_throw(self, path: &PathFragment) -> io::Result<Arc<InMemoryContentInfo>> {
        match self {
            InodeOrErrno::Inode(inode) => Ok(inode),
            InodeOrErrno::Errno(errno) => Err(errno.exception(path)),
        }
    }
}

/// The times and permissions of an inode, guarded by the inode's monitor.
#[derive(Debug)]
struct ContentState {
    /// Milliseconds since the epoch.
    last_modified_time: i64,
    /// Milliseconds since the epoch.
    last_change_time: i64,
    permissions: i32,
}

/// What kind of inode, with the data of that kind.
enum ContentKind {
    Directory(InMemoryDirectoryInfo),
    Link(InMemoryLinkInfo),
    File(InMemoryFileInfo),
}

/// An inode: the metadata common to all entries of an [`InMemoryFileSystem`] (Java's abstract
/// `InMemoryContentInfo`; its subclasses are [`ContentKind`]).
// Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:34 InMemoryContentInfo
pub(crate) struct InMemoryContentInfo {
    clock: Arc<dyn Clock>,
    state: Mutex<ContentState>,
    kind: ContentKind,
}

impl InMemoryContentInfo {
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:56 InMemoryContentInfo.<init>
    fn new(clock: Arc<dyn Clock>, kind: ContentKind) -> InMemoryContentInfo {
        let info = InMemoryContentInfo {
            clock,
            state: Mutex::new(ContentState {
                last_modified_time: 0,
                last_change_time: 0,
                permissions: 0o644,
            }),
            kind,
        };
        // When we create the file, it is modified.
        info.mark_modification_time();
        info
    }

    /// `new InMemoryDirectoryInfo(clock, expectedChildCount)`.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryDirectoryInfo.java:43 InMemoryDirectoryInfo.<init>
    fn new_directory(clock: Arc<dyn Clock>, expected_child_count: i32) -> Arc<InMemoryContentInfo> {
        let directory_content = if expected_child_count < 0 {
            JavaHashTable::new()
        } else {
            // HashMap.newHashMap(n) is new HashMap((int) Math.ceil(n / 0.75)).
            let n = expected_child_count as f64 + 2.0;
            JavaHashTable::with_initial_capacity((n / 0.75).ceil() as usize)
        };
        let info = InMemoryContentInfo::new(
            clock,
            ContentKind::Directory(InMemoryDirectoryInfo {
                directory_content: Mutex::new(directory_content),
            }),
        );
        info.set_executable(true);
        Arc::new(info)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryLinkInfo.java:32 InMemoryLinkInfo.<init>
    fn new_link(clock: Arc<dyn Clock>, link_content: PathFragment) -> Arc<InMemoryContentInfo> {
        Arc::new(InMemoryContentInfo::new(
            clock,
            ContentKind::Link(InMemoryLinkInfo {
                normalized_link_content: link_content.clone(),
                link_content,
            }),
        ))
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:56 InMemoryFileInfo.<init>
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/FileInfo.java:30 FileInfo.<init>
    fn new_file(clock: Arc<dyn Clock>) -> Arc<InMemoryContentInfo> {
        Arc::new(InMemoryContentInfo::new(
            clock,
            ContentKind::File(InMemoryFileInfo {
                // New files start out empty.
                data: Mutex::new(FileData {
                    content: vec![0; MIN_SIZE],
                    size: 0,
                }),
            }),
        ))
    }

    /// Returns true if the current object is a directory.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryDirectoryInfo.java:86 InMemoryDirectoryInfo.isDirectory
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryLinkInfo.java:39 InMemoryLinkInfo.isDirectory
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/FileInfo.java:35 FileInfo.isDirectory
    fn is_directory(&self) -> bool {
        matches!(self.kind, ContentKind::Directory(_))
    }

    /// Returns true if the current object is a symbolic link.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryDirectoryInfo.java:91 InMemoryDirectoryInfo.isSymbolicLink
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryLinkInfo.java:44 InMemoryLinkInfo.isSymbolicLink
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/FileInfo.java:40 FileInfo.isSymbolicLink
    fn is_symbolic_link(&self) -> bool {
        matches!(self.kind, ContentKind::Link(_))
    }

    /// The mode bits of the kind (Java's `isFile`, `isDirectory`, `isSymbolicLink`; no inode is
    /// a special file: `isSpecialFile` is false for every kind).
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryDirectoryInfo.java:96 InMemoryDirectoryInfo.isFile
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryDirectoryInfo.java:101 InMemoryDirectoryInfo.isSpecialFile
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryLinkInfo.java:49 InMemoryLinkInfo.isFile
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryLinkInfo.java:54 InMemoryLinkInfo.isSpecialFile
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/FileInfo.java:45 FileInfo.isFile
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/FileInfo.java:50 FileInfo.isSpecialFile
    fn type_bits(&self) -> u32 {
        match self.kind {
            ContentKind::Directory(_) => S_IFDIR,
            ContentKind::Link(_) => S_IFLNK,
            ContentKind::File(_) => S_IFREG,
        }
    }

    /// Returns the size of the entity denoted by the current object. For files, this is the
    /// length in bytes, for directories the number of children (including "." and ".."), for
    /// symlinks the length of the target name.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryDirectoryInfo.java:110 InMemoryDirectoryInfo.getSize
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryLinkInfo.java:59 InMemoryLinkInfo.getSize
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:64 InMemoryFileInfo.getSize
    fn get_size(&self) -> i64 {
        match &self.kind {
            ContentKind::Directory(dir) => dir.directory_content.lock().len() as i64,
            // String.length() counts UTF-16 units.
            ContentKind::Link(link) => link
                .link_content
                .get_safe_path_string()
                .encode_utf16()
                .count() as i64,
            ContentKind::File(file) => file.data.lock().size as i64,
        }
    }

    /// Returns the time when the entity denoted by the current object was last modified.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:99 InMemoryContentInfo.getLastModifiedTime
    fn get_last_modified_time(&self) -> i64 {
        self.state.lock().last_modified_time
    }

    /// Returns the time when the entity denoted by the current object was last changed.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:108 InMemoryContentInfo.getLastChangeTime
    fn get_last_change_time(&self) -> i64 {
        self.state.lock().last_change_time
    }

    /// Returns the file node id for the given instance, emulated by the identity hash code.
    ///
    /// PORT: `System.identityHashCode` stands for the object's identity; the address of the
    /// inode is that identity here (unique while the inode lives, and inodes are never freed).
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:117 InMemoryContentInfo.getNodeId
    fn get_node_id(&self) -> i64 {
        self as *const InMemoryContentInfo as usize as i64
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:122 InMemoryContentInfo.getPermissions
    fn get_permissions(&self) -> i32 {
        self.state.lock().permissions
    }

    /// The inode as the `FileStatus` Java's `stat` returns, read field by field.
    ///
    /// PORT: the mode keeps the permission bits below the file type bits (`& 0o7777`); Java's
    /// `getPermissions` returns the whole value `chmod` was given.
    fn status(&self) -> FileStatus {
        let mtime = self.get_last_modified_time();
        let ctime = self.get_last_change_time();
        let permissions = self.get_permissions() as u32 & 0o7777;
        let size = self.get_size();
        FileStatus::new(
            self.type_bits() | permissions,
            mtime,
            ctime,
            size,
            self.get_node_id(),
        )
    }

    /// Sets the last modification and change times.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:135 InMemoryContentInfo.setLastModifiedTime
    fn set_last_modified_time(&self, new_time: i64) {
        let mut state = self.state.lock();
        state.last_modified_time = new_time;
        // markChangeTime()
        state.last_change_time = self.clock.current_time_millis();
    }

    /// Sets the last modification and change times to the current time.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:141 InMemoryContentInfo.markModificationTime
    fn mark_modification_time(&self) {
        let mut state = self.state.lock();
        state.last_modified_time = self.clock.current_time_millis();
        state.last_change_time = state.last_modified_time;
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:147 InMemoryContentInfo.markChangeTime
    fn mark_change_time(state: &mut ContentState, clock: &dyn Clock) {
        state.last_change_time = clock.current_time_millis();
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:152 InMemoryContentInfo.isReadable
    fn is_readable(&self) -> bool {
        self.check_permissions(0o400)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:157 InMemoryContentInfo.setReadable
    fn set_readable(&self, readable: bool) {
        self.update_permissions(0o400, readable);
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:162 InMemoryContentInfo.isWritable
    fn is_writable(&self) -> bool {
        self.check_permissions(0o200)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:167 InMemoryContentInfo.setWritable
    fn set_writable(&self, writable: bool) {
        self.update_permissions(0o200, writable);
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:172 InMemoryContentInfo.isExecutable
    fn is_executable(&self) -> bool {
        self.check_permissions(0o100)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:177 InMemoryContentInfo.setExecutable
    fn set_executable(&self, executable: bool) {
        self.update_permissions(0o111, executable);
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:182 InMemoryContentInfo.chmod
    fn chmod(&self, permissions: i32) {
        let mut state = self.state.lock();
        state.permissions = permissions;
        InMemoryContentInfo::mark_change_time(&mut state, &*self.clock);
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:187 InMemoryContentInfo.checkPermissions
    fn check_permissions(&self, mask: i32) -> bool {
        (self.state.lock().permissions & mask) != 0
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:191 InMemoryContentInfo.updatePermissions
    fn update_permissions(&self, mask: i32, set: bool) {
        let mut state = self.state.lock();
        state.permissions = if set {
            state.permissions | mask
        } else {
            state.permissions & !mask
        };
        InMemoryContentInfo::mark_change_time(&mut state, &*self.clock);
    }

    /// The inode as a directory; `IllegalStateException` (a panic) if it is not one.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfo.java:195 InMemoryContentInfo.asDirectory
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryDirectoryInfo.java:115 InMemoryDirectoryInfo.asDirectory
    fn as_directory(&self) -> &InMemoryDirectoryInfo {
        match &self.kind {
            ContentKind::Directory(dir) => dir,
            _ => panic!("IllegalStateException: Not a directory: {self}"),
        }
    }

    /// The inode as a link (Java's cast to `InMemoryLinkInfo`).
    fn as_link(&self) -> &InMemoryLinkInfo {
        match &self.kind {
            ContentKind::Link(link) => link,
            _ => panic!("ClassCastException: {self} is not an InMemoryLinkInfo"),
        }
    }

    /// The inode as a file (Java's cast to `FileInfo`).
    fn as_file(&self) -> &InMemoryFileInfo {
        match &self.kind {
            ContentKind::File(file) => file,
            _ => panic!("ClassCastException: {self} is not a FileInfo"),
        }
    }

    /// Adds a new child to this directory under the name `name` (Java's
    /// `InMemoryDirectoryInfo.addChild` on `this.asDirectory()`). Throws an exception if a child
    /// of that name already exists.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryDirectoryInfo.java:54 InMemoryDirectoryInfo.addChild
    fn add_child(&self, name: &str, inode: Option<Arc<InMemoryContentInfo>>) {
        let Some(inode) = inode else {
            panic!("NullPointerException");
        };
        let mut content = self.as_directory().directory_content.lock();
        if content.put(JavaStringKey(name.to_owned()), inode).is_some() {
            panic!("IllegalArgumentException: File already exists: {name}");
        }
        self.mark_modification_time();
    }

    /// Returns the child of this directory named `name`, or `None` if it does not exist.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryDirectoryInfo.java:68 InMemoryDirectoryInfo.getChild
    fn get_child(&self, name: &str) -> Option<Arc<InMemoryContentInfo>> {
        self.as_directory()
            .directory_content
            .lock()
            .get(&JavaStringKey(name.to_owned()))
            .cloned()
    }

    /// Removes a previously existing child from this directory.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryDirectoryInfo.java:73 InMemoryDirectoryInfo.removeChild
    fn remove_child(&self, name: &str) {
        let mut content = self.as_directory().directory_content.lock();
        if !content.remove(&JavaStringKey(name.to_owned())) {
            panic!("IllegalArgumentException: {name} is not a member of this directory");
        }
        self.mark_modification_time();
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryDirectoryInfo.java:81 InMemoryDirectoryInfo.getAllChildren
    fn get_all_children(&self) -> Vec<String> {
        self.as_directory()
            .directory_content
            .lock()
            .keys()
            .map(|k| k.0.clone())
            .collect()
    }

    /// Java's simple class name of the inode.
    fn class_name(&self) -> &'static str {
        match self.kind {
            ContentKind::Directory(_) => "InMemoryDirectoryInfo",
            ContentKind::Link(_) => "InMemoryLinkInfo",
            ContentKind::File(_) => "InMemoryFileInfo",
        }
    }
}

impl fmt::Display for InMemoryContentInfo {
    /// `Object.toString()`: the class name, `@`, and the identity hash in hex (see
    /// [`InMemoryContentInfo::get_node_id`]); a link adds ` -> <target>`.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryLinkInfo.java:79 InMemoryLinkInfo.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "com.google.devtools.build.lib.vfs.inmemoryfs.{}@{:x}",
            self.class_name(),
            self.get_node_id()
        )?;
        if let ContentKind::Link(link) = &self.kind {
            write!(f, " -> {}", link.link_content.get_path_string())?;
        }
        Ok(())
    }
}

impl fmt::Debug for InMemoryContentInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// The data of a directory inode: its entries, `"."` and `".."` included.
///
/// Java guards the map by the file system's monitor alone (a plain `HashMap`); here it also has
/// a lock of its own, uncontended under that monitor.
// Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryDirectoryInfo.java:29 InMemoryDirectoryInfo
struct InMemoryDirectoryInfo {
    directory_content: Mutex<JavaHashTable<JavaStringKey, Arc<InMemoryContentInfo>>>,
}

/// The data of a symbolic link inode.
// Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryLinkInfo.java:27 InMemoryLinkInfo
struct InMemoryLinkInfo {
    link_content: PathFragment,
    normalized_link_content: PathFragment,
}

impl InMemoryLinkInfo {
    /// Returns the content of the symbolic link.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryLinkInfo.java:66 InMemoryLinkInfo.getLinkContent
    fn get_link_content(&self) -> &PathFragment {
        &self.link_content
    }

    /// Returns the content of the symbolic link, with ".." and "." removed (except for the
    /// possibility of necessary ".." segments at the beginning).
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryLinkInfo.java:74 InMemoryLinkInfo.getNormalizedLinkContent
    fn get_normalized_link_content(&self) -> &PathFragment {
        &self.normalized_link_content
    }
}

// Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:43 InMemoryFileInfo.MIN_SIZE
const MIN_SIZE: usize = 32;
// Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:46 InMemoryFileInfo.MAX_SIZE
const MAX_SIZE: i64 = 1 << 30;

/// The contents of a file, guarded by the file's monitor.
struct FileData {
    /// The file contents, possibly with extra unused bytes at the end.
    content: Vec<u8>,
    /// The file size.
    size: i32,
}

/// The data of a regular file inode, its contents held in memory.
// Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:40 InMemoryFileInfo
struct InMemoryFileInfo {
    data: Mutex<FileData>,
}

impl InMemoryFileInfo {
    /// Always `None`: the file has no fast digest.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:74 InMemoryFileInfo.getFastDigest
    fn get_fast_digest(&self) -> Option<Vec<u8>> {
        None
    }
}

/// A channel on the contents of a file inode; Java's `Channels.newInputStream` and
/// `Channels.newOutputStream` over it are its [`Read`] and [`Write`], and
/// `createReadWriteByteChannel` returns it as a [`SeekableByteChannel`].
///
/// PORT: the channel is closed by dropping it, so `isOpen`, `close` and `ensureOpen`
/// (`ClosedChannelException`) have no case. A stream returned for reading is never written and
/// the other way round, so `ensureReadable` and `ensureWritable` only guard against a misuse
/// inside this module.
// Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:110 InMemoryFileInfo.InMemoryByteChannel
struct InMemoryByteChannel {
    inode: Arc<InMemoryContentInfo>,
    readable: bool,
    writable: bool,
    append: bool,
    position: i32,
}

impl InMemoryByteChannel {
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:117 InMemoryFileInfo.InMemoryByteChannel.<init>
    fn new(
        inode: Arc<InMemoryContentInfo>,
        readable: bool,
        writable: bool,
        append: bool,
        truncate: bool,
    ) -> InMemoryByteChannel {
        if truncate {
            inode.as_file().data.lock().size = 0;
        }
        InMemoryByteChannel {
            inode,
            readable,
            writable,
            append,
            position: 0,
        }
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:135 InMemoryFileInfo.InMemoryByteChannel.ensureReadable
    fn ensure_readable(&self) {
        if !self.readable {
            panic!("NonReadableChannelException");
        }
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:141 InMemoryFileInfo.InMemoryByteChannel.ensureWritable
    fn ensure_writable(&self) {
        if !self.writable {
            panic!("NonWritableChannelException");
        }
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:147 InMemoryFileInfo.InMemoryByteChannel.checkSize
    fn check_size(size: i64) -> io::Result<i32> {
        if size > MAX_SIZE {
            return Err(io::Error::other(
                "InMemoryFileSystem does not support files larger than 1GB",
            ));
        }
        Ok(size as i32)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:154 InMemoryFileInfo.InMemoryByteChannel.maybeGrow
    fn maybe_grow(data: &mut FileData, new_size: i32) {
        let new_size = new_size as usize;
        if new_size <= data.content.len() {
            return;
        }
        // IntMath.ceilingPowerOfTwo
        data.content.resize(new_size.next_power_of_two(), 0);
    }
}

impl SeekableByteChannel for InMemoryByteChannel {
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:220 InMemoryFileInfo.InMemoryByteChannel.position
    fn position(&mut self) -> io::Result<i64> {
        Ok(self.position as i64)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:226 InMemoryFileInfo.InMemoryByteChannel.position
    fn set_position(&mut self, new_position: i64) -> io::Result<()> {
        if new_position < 0 {
            panic!("IllegalArgumentException: new position must be non-negative: {new_position}");
        }
        self.position = InMemoryByteChannel::check_size(new_position)?;
        Ok(())
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:234 InMemoryFileInfo.InMemoryByteChannel.size
    fn size(&mut self) -> io::Result<i64> {
        Ok(self.inode.as_file().data.lock().size as i64)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:241 InMemoryFileInfo.InMemoryByteChannel.truncate
    fn truncate(&mut self, new_size: i64) -> io::Result<()> {
        if new_size < 0 {
            panic!("IllegalArgumentException: new size must be non-negative: {new_size}");
        }
        self.ensure_writable();
        let truncated_size = InMemoryByteChannel::check_size(new_size)?;
        let mut data = self.inode.as_file().data.lock();
        if truncated_size < data.size {
            data.size = truncated_size;
            self.inode.mark_modification_time();
        }
        if self.position > truncated_size {
            self.position = truncated_size;
        }
        Ok(())
    }
}

impl Read for InMemoryByteChannel {
    /// `read(ByteBuffer)`; Java's -1 at the end of the file is `Ok(0)`.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:174 InMemoryFileInfo.InMemoryByteChannel.read
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        self.ensure_readable();
        let data = self.inode.as_file().data.lock();
        if self.position >= data.size {
            // End of file.
            return Ok(0);
        }
        let len = dst.len().min((data.size - self.position) as usize);
        if len == 0 {
            return Ok(0);
        }
        let start = self.position as usize;
        dst[..len].copy_from_slice(&data.content[start..start + len]);
        self.position += len as i32;
        Ok(len)
    }
}

impl Write for InMemoryByteChannel {
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:193 InMemoryFileInfo.InMemoryByteChannel.write
    fn write(&mut self, src: &[u8]) -> io::Result<usize> {
        self.ensure_writable();
        let mut data = self.inode.as_file().data.lock();
        if self.append {
            self.position = data.size;
        }
        let len = src.len();
        if len == 0 {
            // Zero write should not cause hole to be filled below.
            return Ok(0);
        }
        let new_size = InMemoryByteChannel::check_size(
            (data.size as i64).max(self.position as i64 + len as i64),
        )?;
        InMemoryByteChannel::maybe_grow(&mut data, new_size);
        if self.position > data.size {
            // Fill hole left by previous seek, as it's not guaranteed to have been freshly
            // allocated.
            let (from, to) = (data.size as usize, self.position as usize);
            data.content[from..to].fill(0);
        }
        let start = self.position as usize;
        data.content[start..start + len].copy_from_slice(src);
        self.position += len as i32;
        data.size = new_size;
        self.inode.mark_modification_time();
        Ok(len)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What to do when a path walk meets a missing entry.
// Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:216 InMemoryFileSystem.OnEnoent
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OnEnoent {
    /// Return `ENOENT`.
    Halt,
    /// Create a new file if the last segment is missing.
    CreateFile,
    /// Create each missing directory.
    CreateDirectoryAndParents,
}

// Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:70 InMemoryFileSystem.MAX_TRAVERSALS
const MAX_TRAVERSALS: i32 = 256;

/// A file system whose contents are held in memory.
// Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:62 InMemoryFileSystem
pub struct InMemoryFileSystem {
    digest_function: DigestHashFunction,
    clock: Arc<dyn Clock>,
    /// The root inode (a directory).
    root_inode: Arc<InMemoryContentInfo>,
    /// Java's monitor of the file system object (`synchronized` methods and blocks).
    monitor: ReentrantMutex<()>,
}

impl fmt::Debug for InMemoryFileSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InMemoryFileSystem")
            .field("digest_function", &self.digest_function)
            .finish_non_exhaustive()
    }
}

impl InMemoryFileSystem {
    /// Creates a new `InMemoryFileSystem` with the default clock and the given hash function.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:77 InMemoryFileSystem.<init>
    pub fn new(hash_function: DigestHashFunction) -> InMemoryFileSystem {
        InMemoryFileSystem::with_clock(Arc::new(WallClock), hash_function)
    }

    /// Creates a new `InMemoryFileSystem` with the given clock and hash function.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:82 InMemoryFileSystem.<init>
    pub fn with_clock(
        clock: Arc<dyn Clock>,
        hash_function: DigestHashFunction,
    ) -> InMemoryFileSystem {
        let root_inode = InMemoryFileSystem::new_root_inode(clock.clone());
        InMemoryFileSystem {
            digest_function: hash_function,
            clock,
            root_inode,
            monitor: ReentrantMutex::new(()),
        }
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:88 InMemoryFileSystem.newRootInode
    fn new_root_inode(clock: Arc<dyn Clock>) -> Arc<InMemoryContentInfo> {
        let root_inode = InMemoryContentInfo::new_directory(clock, -1);
        root_inode.add_child(".", Some(root_inode.clone()));
        root_inode.add_child("..", Some(root_inode.clone()));
        root_inode
    }

    // "Kernel" primitives: basic directory lookup primitives, in topological order.

    /// Unlinks the entry `child` from its existing parent directory `dir`. Dual to insert. This
    /// succeeds even if `child` names a non-empty directory; we need that for renameTo. `child`
    /// must be a member of its parent directory, however. Fails if the directory was read-only.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:162 InMemoryFileSystem.unlink
    fn unlink(dir: &InMemoryContentInfo, child: &str, error_path: &PathFragment) -> io::Result<()> {
        if !dir.is_executable() || !dir.is_writable() {
            return Err(Errno::Eacces.exception(error_path));
        }
        dir.remove_child(child);
        Ok(())
    }

    /// Inserts inode `child_inode` into the existing directory `dir` under the specified `name`.
    /// Dual to unlink. Fails if the directory was read-only.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:176 InMemoryFileSystem.insert
    fn insert(
        dir: &InMemoryContentInfo,
        child: &str,
        child_inode: Option<Arc<InMemoryContentInfo>>,
    ) -> Option<Errno> {
        if !dir.is_writable() {
            return Some(Errno::Eacces);
        }
        dir.add_child(child, child_inode);
        None
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:185 InMemoryFileSystem.insert
    fn insert_or_throw(
        dir: &InMemoryContentInfo,
        child: &str,
        child_inode: Option<Arc<InMemoryContentInfo>>,
        error_path: &PathFragment,
    ) -> io::Result<()> {
        match InMemoryFileSystem::insert(dir, child, child_inode) {
            Some(error) => Err(error.exception(error_path)),
            None => Ok(()),
        }
    }

    /// Given an existing directory `dir`, looks up `name` within it and returns its inode. May
    /// fail with ENOTDIR, EACCES, ENOENT.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:201 InMemoryFileSystem.directoryLookupErrno
    fn directory_lookup_errno(dir: &InMemoryContentInfo, name: &str) -> InodeOrErrno {
        if !dir.is_directory() {
            return InodeOrErrno::Errno(Errno::Enotdir);
        }
        if !dir.is_executable() {
            return InodeOrErrno::Errno(Errno::Eacces);
        }
        match dir.get_child(name) {
            Some(child) => InodeOrErrno::Inode(child),
            None => InodeOrErrno::Errno(Errno::Enoent),
        }
    }

    /// A new file inode.
    ///
    /// PORT: Java's subclasses override `newFile`; the subclass at the pin
    /// (`RemoteInMemoryFileSystem`) has its own port (see the module docs).
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:211 InMemoryFileSystem.newFile
    fn new_file(&self, _path: &PathFragment) -> Arc<InMemoryContentInfo> {
        InMemoryContentInfo::new_file(self.clock.clone())
    }

    /// Low-level path-to-inode lookup routine. Analogous to path_walk() in many UNIX kernels.
    /// Follows symlinks as needed, ENOENT behavior by `behavior`.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:237 InMemoryFileSystem.pathWalkErrno
    fn path_walk_errno(&self, path: &PathFragment, behavior: OnEnoent) -> InodeOrErrno {
        let _monitor = self.monitor.lock();
        let mut it: Box<dyn Iterator<Item = &str>> = Box::new(path.segments());

        // Prepend the Windows drive if there is one.
        if path.get_drive_str_length() > 1 {
            it = Box::new(std::iter::once(path.get_drive_str()).chain(it));
        }
        let mut it = it.peekable();

        let mut inode = self.root_inode.clone();
        let mut traversals = 0;

        // Stack of symlink targets.
        let mut symlinks: VecDeque<String> = VecDeque::new();

        while it.peek().is_some() || !symlinks.is_empty() {
            traversals += 1;

            let name: String = match symlinks.pop_front() {
                Some(name) => name,
                None => it.next().unwrap().to_owned(),
            };

            let child = match InMemoryFileSystem::directory_lookup_errno(&inode, &name) {
                InodeOrErrno::Inode(child_inode) => child_inode,
                InodeOrErrno::Errno(Errno::Enoent) if behavior != OnEnoent::Halt => {
                    let parent = &inode;
                    let (child, error) = if behavior == OnEnoent::CreateDirectoryAndParents {
                        // ENOENT anywhere with Create.DIRECTORY_AND_PARENTS => create a new
                        // directory.
                        let new_dir = InMemoryContentInfo::new_directory(self.clock.clone(), -1);
                        let error =
                            InMemoryFileSystem::insert_child_directory(parent, &new_dir, &name);
                        (new_dir, error)
                    } else if it.peek().is_none() && symlinks.is_empty() {
                        // ENOENT on last segment with Create.FILE => create a new file.
                        let child = self.new_file(path);
                        let error = InMemoryFileSystem::insert(parent, &name, Some(child.clone()));
                        (child, error)
                    } else {
                        return InodeOrErrno::Errno(Errno::Enoent);
                    };
                    if let Some(error) = error {
                        return InodeOrErrno::Errno(error);
                    }
                    child
                }
                other => return other,
            };

            if !child.is_symbolic_link() {
                inode = child;
            } else {
                let link_target = child.as_link().get_normalized_link_content();
                if link_target.is_absolute() {
                    inode = self.root_inode.clone();
                }
                if traversals > MAX_TRAVERSALS {
                    return InodeOrErrno::Errno(Errno::Eloop);
                }

                // May include ".." segments.
                let segments = link_target.split_to_list_of_segments();
                for segment in segments.into_iter().rev() {
                    symlinks.push_front(segment);
                }
                // Push Windows drive if there is one.
                if link_target.get_drive_str_length() > 1 {
                    symlinks.push_front(link_target.get_drive_str().to_owned());
                }
            }
        }
        InodeOrErrno::Inode(inode)
    }

    /// Given `path`, returns the existing directory inode it designates, following symbolic
    /// links. May fail with ENOTDIR, or any exception from `path_walk_errno`.
    ///
    /// PORT: Java walks a null path when given the root's parent (a `NullPointerException`);
    /// here that is a panic with the same name.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:316 InMemoryFileSystem.getDirectoryErrno
    fn get_directory_errno(&self, path: Option<&PathFragment>) -> InodeOrErrno {
        let Some(path) = path else {
            panic!("NullPointerException: path walk of the parent of the root directory");
        };
        match self.path_walk_errno(path, OnEnoent::Halt) {
            InodeOrErrno::Errno(error) => InodeOrErrno::Errno(error),
            InodeOrErrno::Inode(dir_info) => {
                if dir_info.is_directory() {
                    InodeOrErrno::Inode(dir_info)
                } else {
                    InodeOrErrno::Errno(Errno::Enotdir)
                }
            }
        }
    }

    /// Like `get_directory_errno`, but throws the error.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:328 InMemoryFileSystem.getDirectory
    fn get_directory(&self, path: Option<&PathFragment>) -> io::Result<Arc<InMemoryContentInfo>> {
        let result = self.get_directory_errno(path);
        let path = path.unwrap();
        let dir = result.inode_or_throw(path)?;
        dir.as_directory();
        Ok(dir)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:333 InMemoryFileSystem.noFollowStatErrno
    fn no_follow_stat_errno(&self, path: &PathFragment) -> InodeOrErrno {
        let _monitor = self.monitor.lock();
        match self.get_directory_errno(path.get_parent_directory().as_ref()) {
            InodeOrErrno::Errno(error) => InodeOrErrno::Errno(error),
            InodeOrErrno::Inode(dir_info) => InMemoryFileSystem::directory_lookup_errno(
                &dir_info,
                InMemoryFileSystem::base_name_or_windows_drive(path),
            ),
        }
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:372 InMemoryFileSystem.inodeStatErrno
    fn inode_stat_errno(&self, path: &PathFragment, follow_symlinks: bool) -> InodeOrErrno {
        if follow_symlinks {
            return self.path_walk_errno(path, OnEnoent::Halt);
        }
        if InMemoryFileSystem::is_root_directory(Some(path)) {
            InodeOrErrno::Inode(self.root_inode.clone())
        } else {
            self.no_follow_stat_errno(path)
        }
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:379 InMemoryFileSystem.inodeStat
    fn inode_stat(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<Arc<InMemoryContentInfo>> {
        self.inode_stat_errno(path, follow_symlinks)
            .inode_or_throw(path)
    }

    /// `createDirectory(path, expectedChildCount)`: the new directory's table is sized for
    /// `expected_child_count` entries (and `"."` and `".."`); a negative count means unknown.
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:482 InMemoryFileSystem.createDirectory
    pub fn create_directory_with_expected_child_count(
        &self,
        path: &PathFragment,
        expected_child_count: i32,
    ) -> io::Result<bool> {
        if InMemoryFileSystem::is_root_directory(Some(path)) {
            return Err(Errno::Eacces.exception(path));
        }

        let parent_dir = path.get_parent_directory();
        let name = InMemoryFileSystem::base_name_or_windows_drive(path);
        let error = {
            let _monitor = self.monitor.lock();
            let parent = self.get_directory(parent_dir.as_ref())?;
            if let Some(child) = parent.get_child(name) {
                // already exists
                if !child.is_directory() {
                    return Err(Errno::Eexist.exception(path));
                }
                return Ok(false);
            }
            InMemoryFileSystem::insert_child_directory(
                &parent,
                &InMemoryContentInfo::new_directory(self.clock.clone(), expected_child_count),
                name,
            )
        };
        if let Some(error) = error {
            return Err(error.exception(path));
        }
        Ok(true)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:509 InMemoryFileSystem.insertChildDirectory
    fn insert_child_directory(
        parent: &Arc<InMemoryContentInfo>,
        new_dir: &Arc<InMemoryContentInfo>,
        name: &str,
    ) -> Option<Errno> {
        new_dir.add_child(".", Some(new_dir.clone()));
        new_dir.add_child("..", Some(parent.clone()));
        InMemoryFileSystem::insert(parent, name, Some(new_dir.clone()))
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:635 InMemoryFileSystem.statFile
    fn stat_file(&self, path: &PathFragment) -> io::Result<Arc<InMemoryContentInfo>> {
        let status = self.inode_stat(path, /* follow_symlinks= */ true)?;
        if status.is_directory() {
            return Err(Errno::Eisdir.exception(path));
        }
        if !status.is_readable() {
            return Err(Errno::Eacces.exception(path));
        }
        status.as_file();
        Ok(status)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:666 InMemoryFileSystem.getOrCreateWritableInode
    fn get_or_create_writable_inode(
        &self,
        path: &PathFragment,
    ) -> io::Result<Arc<InMemoryContentInfo>> {
        // open(WR_ONLY) of a dangling link writes through the link.  That means
        // that the usual path lookup operations have to behave differently when
        // resolving a path with the intent to create it: instead of failing with
        // ENOENT they have to return an open file.  This is exactly how UNIX
        // kernels do it, which is what we're trying to emulate.
        let child = self
            .path_walk_errno(path, OnEnoent::CreateFile)
            .inode_or_throw(path)?;
        if child.is_directory() {
            return Err(Errno::Eisdir.exception(path));
        }
        if !child.is_writable() {
            return Err(Errno::Eacces.exception(path));
        }
        Ok(child)
    }

    /// Returns true if the path is the root directory (or the parent of the root, `None`).
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:765 InMemoryFileSystem.isRootDirectory
    fn is_root_directory(path: Option<&PathFragment>) -> bool {
        path.is_none_or(|p| p.get_path_string() == "/")
    }

    /// Returns the base name, or the drive if the path is the root of a drive (Windows).
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:774 InMemoryFileSystem.baseNameOrWindowsDrive
    fn base_name_or_windows_drive(path: &PathFragment) -> &str {
        let name = path.get_base_name();
        if !name.is_empty() {
            name
        } else {
            path.get_drive_str()
        }
    }
}

impl FileSystem for InMemoryFileSystem {
    fn get_digest_function(&self) -> DigestHashFunction {
        self.digest_function
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:454 InMemoryFileSystem.supportsModifications
    fn supports_modifications(&self, _path: &PathFragment) -> bool {
        true
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:459 InMemoryFileSystem.supportsSymbolicLinksNatively
    fn supports_symbolic_links_natively(&self, _path: &PathFragment) -> bool {
        true
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:464 InMemoryFileSystem.supportsHardLinksNatively
    fn supports_hard_links_natively(&self, _path: &PathFragment) -> bool {
        true
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:469 InMemoryFileSystem.mayBeCaseOrNormalizationInsensitive
    fn may_be_case_or_normalization_insensitive(&self) -> bool {
        false
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:474 InMemoryFileSystem.createDirectory
    fn create_directory(&self, path: &PathFragment) -> io::Result<bool> {
        self.create_directory_with_expected_child_count(path, /* expected_child_count= */ -1)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:517 InMemoryFileSystem.createDirectoryAndParents
    fn create_directory_and_parents(&self, path: &PathFragment) -> io::Result<()> {
        let result = self
            .path_walk_errno(path, OnEnoent::CreateDirectoryAndParents)
            .inode_or_throw(path)?;
        if !result.is_directory() {
            return Err(io::Error::other(format!(
                "Not a directory: {}",
                path.get_path_string()
            )));
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:553 InMemoryFileSystem.getFileSize
    fn get_file_size(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<i64> {
        Ok(self.stat(path, follow_symlinks)?.get_size())
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:575 InMemoryFileSystem.delete
    fn delete(&self, path: &PathFragment) -> io::Result<bool> {
        if InMemoryFileSystem::is_root_directory(Some(path)) {
            return Err(Errno::Ebusy.exception(path));
        }

        let _monitor = self.monitor.lock();
        match self.get_directory_errno(path.get_parent_directory().as_ref()) {
            InodeOrErrno::Inode(parent) => {
                let name = InMemoryFileSystem::base_name_or_windows_drive(path);
                let Some(child) = parent.get_child(name) else {
                    return Ok(false);
                };
                if child.is_directory() && child.get_size() > 2 {
                    return Err(Errno::Enotempty.exception(path));
                }
                InMemoryFileSystem::unlink(&parent, name, path)?;
                Ok(true)
            }
            InodeOrErrno::Errno(Errno::Enoent | Errno::Enotdir) => Ok(false),
            InodeOrErrno::Errno(error) => Err(error.exception(path)),
        }
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:607 InMemoryFileSystem.getLastModifiedTime
    fn get_last_modified_time(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<i64> {
        Ok(self.stat(path, follow_symlinks)?.get_last_modified_time())
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:612 InMemoryFileSystem.setLastModifiedTime
    fn set_last_modified_time(&self, path: &PathFragment, new_time: i64) -> io::Result<()> {
        let _monitor = self.monitor.lock();
        let status = self.inode_stat(path, true)?;
        status.set_last_modified_time(if new_time == NOW_SENTINEL_TIME {
            self.clock.current_time_millis()
        } else {
            new_time
        });
        Ok(())
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:631 InMemoryFileSystem.getFastDigest
    fn get_fast_digest(&self, path: &PathFragment) -> io::Result<Option<Vec<u8>>> {
        let _monitor = self.monitor.lock();
        Ok(self.stat_file(path)?.as_file().get_fast_digest())
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:399 InMemoryFileSystem.resolveOneLink
    fn resolve_one_link(&self, path: &PathFragment) -> io::Result<Option<PathFragment>> {
        // Beware, this seemingly simple code belies the complex specification of
        // FileSystem.resolveOneLink().
        let status = self.inode_stat(path, false)?;
        Ok(if status.is_symbolic_link() {
            Some(status.as_link().get_link_content().clone())
        } else {
            None
        })
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:347 InMemoryFileSystem.stat
    fn stat(&self, path: &PathFragment, follow_symlinks: bool) -> io::Result<FileStatus> {
        Ok(self
            .inode_stat_errno(path, follow_symlinks)
            .inode_or_throw(path)?
            .status())
    }

    /// No metadata: an in-memory stat is a plain `FileStatus`.
    fn stat_metadata(
        &self,
        _path: &PathFragment,
        _follow_symlinks: bool,
    ) -> io::Result<Option<Arc<dyn StatMetadata>>> {
        Ok(None)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:363 InMemoryFileSystem.statNullable
    fn stat_nullable(&self, path: &PathFragment, follow_symlinks: bool) -> Option<FileStatus> {
        match self.inode_stat_errno(path, follow_symlinks) {
            InodeOrErrno::Inode(inode) => Some(inode.status()),
            InodeOrErrno::Errno(_) => None,
        }
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:353 InMemoryFileSystem.statIfFound
    fn stat_if_found(
        &self,
        path: &PathFragment,
        follow_symlinks: bool,
    ) -> io::Result<Option<FileStatus>> {
        match self.inode_stat_errno(path, follow_symlinks) {
            InodeOrErrno::Inode(inode) => Ok(Some(inode.status())),
            InodeOrErrno::Errno(Errno::Enoent | Errno::Enotdir) => Ok(None),
            InodeOrErrno::Errno(error) => Err(error.exception(path)),
        }
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:526 InMemoryFileSystem.createSymbolicLink
    fn create_symbolic_link(
        &self,
        path: &PathFragment,
        target_fragment: &PathFragment,
    ) -> io::Result<()> {
        if InMemoryFileSystem::is_root_directory(Some(path)) {
            return Err(Errno::Eacces.exception(path));
        }

        let _monitor = self.monitor.lock();
        let parent = self.get_directory(path.get_parent_directory().as_ref())?;
        let name = InMemoryFileSystem::base_name_or_windows_drive(path);
        if parent.get_child(name).is_some() {
            return Err(Errno::Eexist.exception(path));
        }
        InMemoryFileSystem::insert_or_throw(
            &parent,
            name,
            Some(InMemoryContentInfo::new_link(
                self.clock.clone(),
                target_fragment.clone(),
            )),
            path,
        )
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:543 InMemoryFileSystem.readSymbolicLink
    fn read_symbolic_link(&self, path: &PathFragment) -> io::Result<PathFragment> {
        let status = self.inode_stat(path, false)?;
        if status.is_symbolic_link() {
            return Ok(status.as_link().get_link_content().clone());
        }
        Err(NotASymlinkException::new_error(path))
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:407 InMemoryFileSystem.exists
    fn exists(&self, path: &PathFragment, follow_symlinks: bool) -> bool {
        self.stat_nullable(path, follow_symlinks).is_some()
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:558 InMemoryFileSystem.getDirectoryEntries
    fn get_directory_entries(&self, path: &PathFragment) -> io::Result<Vec<String>> {
        let _monitor = self.monitor.lock();
        let dir_info = self.get_directory(Some(path))?;
        if !dir_info.is_readable() {
            return Err(Errno::Eacces.exception(path));
        }

        let all_children = dir_info.get_all_children();
        let mut result = Vec::with_capacity(all_children.len());
        for child in all_children {
            if child != "." && child != ".." {
                result.push(child);
            }
        }
        Ok(result)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:418 InMemoryFileSystem.isReadable
    fn is_readable(&self, path: &PathFragment) -> io::Result<bool> {
        Ok(self.inode_stat(path, true)?.is_readable())
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:424 InMemoryFileSystem.setReadable
    fn set_readable(&self, path: &PathFragment, readable: bool) -> io::Result<()> {
        let _monitor = self.monitor.lock();
        self.inode_stat(path, true)?.set_readable(readable);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:430 InMemoryFileSystem.isWritable
    fn is_writable(&self, path: &PathFragment) -> io::Result<bool> {
        Ok(self.inode_stat(path, true)?.is_writable())
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:436 InMemoryFileSystem.setWritable
    fn set_writable(&self, path: &PathFragment, writable: bool) -> io::Result<()> {
        let _monitor = self.monitor.lock();
        self.inode_stat(path, true)?.set_writable(writable);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:442 InMemoryFileSystem.isExecutable
    fn is_executable(&self, path: &PathFragment) -> io::Result<bool> {
        Ok(self.inode_stat(path, true)?.is_executable())
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:448 InMemoryFileSystem.setExecutable
    fn set_executable(&self, path: &PathFragment, executable: bool) -> io::Result<()> {
        let _monitor = self.monitor.lock();
        self.inode_stat(path, true)?.set_executable(executable);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:412 InMemoryFileSystem.chmod
    fn chmod(&self, path: &PathFragment, mode: u32) -> io::Result<()> {
        self.inode_stat(path, true)?.chmod(mode as i32);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:619 InMemoryFileSystem.getInputStream
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:79 InMemoryFileInfo.getInputStream
    fn get_input_stream(&self, path: &PathFragment) -> io::Result<Box<dyn Read + Send>> {
        let _monitor = self.monitor.lock();
        let file = self.stat_file(path)?;
        Ok(Box::new(InMemoryByteChannel::new(
            file, /* readable= */ true, /* writable= */ false, /* append= */ false,
            /* truncate= */ false,
        )))
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:649 InMemoryFileSystem.getxattr
    fn getxattr(
        &self,
        path: &PathFragment,
        name: &str,
        follow_symlinks: bool,
    ) -> io::Result<Option<Vec<u8>>> {
        let _ = name;
        let _monitor = self.monitor.lock();
        let status = self.inode_stat(path, follow_symlinks)?;
        if status.is_directory() {
            return Err(Errno::Eisdir.exception(path));
        }
        if !self.is_readable(path)? {
            return Err(Errno::Eacces.exception(path));
        }
        if !follow_symlinks && status.is_symbolic_link() {
            return Ok(None); // xattr on symlinks not supported.
        }
        blaze_util::check_state!(matches!(status.kind, ContentKind::File(_)), "{status}");
        // ((FileInfo) status).getxattr(name)
        // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:69 InMemoryFileInfo.getxattr
        Ok(None)
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:624 InMemoryFileSystem.createReadWriteByteChannel
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:99 InMemoryFileInfo.createReadWriteByteChannel
    fn create_read_write_byte_channel(
        &self,
        path: &PathFragment,
    ) -> io::Result<Box<dyn SeekableByteChannel>> {
        let _monitor = self.monitor.lock();
        let status = self.get_or_create_writable_inode(path)?;
        // ((FileInfo) status)
        status.as_file();
        Ok(Box::new(InMemoryByteChannel::new(
            status, /* readable= */ true, /* writable= */ true, /* append= */ false,
            /* truncate= */ true,
        )))
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:683 InMemoryFileSystem.getOutputStream
    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileInfo.java:89 InMemoryFileInfo.getOutputStream
    fn get_output_stream(
        &self,
        path: &PathFragment,
        append: bool,
        _internal: bool,
    ) -> io::Result<Box<dyn Write + Send>> {
        let _monitor = self.monitor.lock();
        let status = self.get_or_create_writable_inode(path)?;
        status.as_file();
        Ok(Box::new(InMemoryByteChannel::new(
            status, /* readable= */ false, /* writable= */ true, append,
            /* truncate= */ !append,
        )))
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:690 InMemoryFileSystem.renameTo
    fn rename_to(&self, source_path: &PathFragment, target_path: &PathFragment) -> io::Result<()> {
        if InMemoryFileSystem::is_root_directory(Some(source_path)) {
            return Err(Errno::Eacces.exception(source_path));
        }
        if InMemoryFileSystem::is_root_directory(Some(target_path)) {
            return Err(Errno::Eacces.exception(target_path));
        }
        let _monitor = self.monitor.lock();
        let source_parent = self.get_directory(source_path.get_parent_directory().as_ref())?;
        let target_parent = self.get_directory(target_path.get_parent_directory().as_ref())?;
        let source_name = InMemoryFileSystem::base_name_or_windows_drive(source_path);
        let target_name = InMemoryFileSystem::base_name_or_windows_drive(target_path);

        let Some(source_inode) = source_parent.get_child(source_name) else {
            return Err(Errno::Enoent.exception(source_path));
        };
        let target_inode = target_parent.get_child(target_name);

        InMemoryFileSystem::unlink(&source_parent, source_name, source_path)?;
        let result = (|| -> io::Result<()> {
            // TODO(bazel-team): (2009) test with symbolic links.

            // Precondition checks:
            if let Some(target_inode) = &target_inode {
                // already exists
                if target_inode.is_directory() {
                    if !source_inode.is_directory() {
                        return Err(io::Error::other(format!(
                            "{} -> {} ({})",
                            source_path.get_path_string(),
                            target_path.get_path_string(),
                            Errno::Eisdir
                        )));
                    }
                    if target_inode.get_size() > 2 {
                        return Err(Errno::Enotempty.exception(target_path));
                    }
                } else if source_inode.is_directory() {
                    return Err(io::Error::other(format!(
                        "{} -> {} ({})",
                        source_path.get_path_string(),
                        target_path.get_path_string(),
                        Errno::Enotdir
                    )));
                }
                InMemoryFileSystem::unlink(&target_parent, target_name, target_path)?;
            }
            InMemoryFileSystem::insert_or_throw(
                &target_parent,
                target_name,
                Some(source_inode.clone()),
                target_path,
            )
        })();
        if let Err(e) = result {
            // restore source
            InMemoryFileSystem::insert_or_throw(
                &source_parent,
                source_name,
                Some(source_inode),
                source_path,
            )?;
            return Err(e);
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystem.java:738 InMemoryFileSystem.createFSDependentHardLink
    fn create_fs_dependent_hard_link(
        &self,
        link_path: &PathFragment,
        original_path: &PathFragment,
    ) -> io::Result<()> {
        // Same check used when creating a symbolic link
        if InMemoryFileSystem::is_root_directory(Some(original_path)) {
            return Err(Errno::Eacces.exception(original_path));
        }

        let _monitor = self.monitor.lock();
        let link_parent = self.get_directory(link_path.get_parent_directory().as_ref())?;
        let link_name = InMemoryFileSystem::base_name_or_windows_drive(link_path);
        // Same check used when creating a symbolic link
        if link_parent.get_child(link_name).is_some() {
            return Err(Errno::Eexist.exception(link_path));
        }
        let original = self
            .get_directory(original_path.get_parent_directory().as_ref())?
            .get_child(InMemoryFileSystem::base_name_or_windows_drive(
                original_path,
            ));
        InMemoryFileSystem::insert_or_throw(&link_parent, link_name, original, link_path)
    }
}

// Not in the Rust `FileSystem` trait (no caller in Blaze reaches them):
// PORT: skipped (dead-at-pin): no getFileSystemType in the Rust FileSystem trait: InMemoryFileSystem.getFileSystemType
// PORT: skipped (rust-idiom): a channel is closed by dropping it (see InMemoryByteChannel): InMemoryFileInfo.InMemoryByteChannel.isOpen, InMemoryFileInfo.InMemoryByteChannel.close, InMemoryFileInfo.InMemoryByteChannel.ensureOpen
// PORT: skipped (rust-idiom): an abstract declaration; its one implementation, InMemoryFileInfo.createReadWriteByteChannel, is ported in InMemoryFileSystem::create_read_write_byte_channel: FileInfo.createReadWriteByteChannel
// PORT: skipped (rust-idiom): an abstract declaration; its one implementation, InMemoryFileInfo.getxattr (null), is ported in InMemoryFileSystem::getxattr: FileInfo.getxattr

// Other classes of `lib/vfs` that a Bazel server does not use.
// PORT: skipped (dead-at-pin): unused at the pin (no other class refers to it): ReadonlyFileSystem.modificationException, ReadonlyFileSystem.getOutputStream, ReadonlyFileSystem.createReadWriteByteChannel
// PORT: skipped (dead-at-pin): unused at the pin (no other class refers to it): ReadonlyFileSystem.setReadable, ReadonlyFileSystem.setWritable, ReadonlyFileSystem.setExecutable
// PORT: skipped (dead-at-pin): unused at the pin (no other class refers to it): ReadonlyFileSystem.supportsModifications, ReadonlyFileSystem.supportsSymbolicLinksNatively
// PORT: skipped (dead-at-pin): unused at the pin (no other class refers to it): ReadonlyFileSystem.supportsHardLinksNatively, ReadonlyFileSystem.createDirectory, ReadonlyFileSystem.createDirectoryAndParents
// PORT: skipped (dead-at-pin): unused at the pin (no other class refers to it): ReadonlyFileSystem.createSymbolicLink, ReadonlyFileSystem.createFSDependentHardLink, ReadonlyFileSystem.renameTo
// PORT: skipped (dead-at-pin): unused at the pin (no other class refers to it): ReadonlyFileSystem.delete, ReadonlyFileSystem.setLastModifiedTime
// PORT: skipped (dead-at-pin): unused at the pin (no other class refers to it): SearchPath.parse, SearchPath.which
// PORT: skipped (serialization): serialization for remote analysis caching (not ported, ruling 2026-11-19 (1)): FileAccessException.getEncodedClass, FileAccessException.serialize, FileAccessException.deserialize

#[cfg(test)]
mod tests {
    // Port of InMemoryContentInfoTest
    // (src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfoTest.java).
    // Java's clock is `BlazeClock.instance()`, the wall clock by default; the tests read no time.
    use super::*;

    fn clock() -> Arc<dyn Clock> {
        Arc::new(WallClock)
    }

    /// The default clock's `nanoTime` is monotonic, as `System.nanoTime()` is.
    #[test]
    fn the_default_clock_nano_time_does_not_go_back() {
        let clock = WallClock;
        let first = clock.nano_time();
        let second = clock.nano_time();
        assert!(first > 0 && second >= first, "{first} {second}");
    }

    fn panic_message(f: impl FnOnce()) -> String {
        let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_err();
        match payload.downcast::<String>() {
            Ok(s) => *s,
            Err(payload) => (*payload.downcast::<&str>().unwrap()).to_owned(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfoTest.java:36 InMemoryContentInfoTest.testDirectoryCannotAddNullChild
    #[test]
    fn test_directory_cannot_add_null_child() {
        let directory = InMemoryContentInfo::new_directory(clock(), -1);

        let message = panic_message(|| directory.add_child("bar", None));
        assert!(message.starts_with("NullPointerException"), "{message}");
    }

    // Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfoTest.java:43 InMemoryContentInfoTest.testDirectoryCannotAddChildTwice
    #[test]
    fn test_directory_cannot_add_child_twice() {
        let directory = InMemoryContentInfo::new_directory(clock(), -1);
        let other_file = InMemoryContentInfo::new_file(clock());
        directory.add_child("bar", Some(other_file.clone()));

        let message = panic_message(|| directory.add_child("bar", Some(other_file)));
        assert!(message.starts_with("IllegalArgumentException"), "{message}");
    }

    // Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryContentInfoTest.java:52 InMemoryContentInfoTest.testDirectoryRemoveNonExistingChild
    #[test]
    fn test_directory_remove_non_existing_child() {
        let directory = InMemoryContentInfo::new_directory(clock(), -1);

        let message = panic_message(|| directory.remove_child("bar"));
        assert!(message.starts_with("IllegalArgumentException"), "{message}");
    }
}
