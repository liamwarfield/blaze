//! Port of `SyscallCache`, `XattrProvider`, `DelegatingSyscallCache`,
//! `SingleFileSystemSyscallCache`, `FileStatusWithDigestAdapter` (lib/vfs) and
//! `DefaultSyscallCache` (lib/skyframe; it needs only the file system, so it lives here).
//!
//! PORT: `UnixGlob.FilesystemOps`, which Java's `SyscallCache` extends, is a trait of
//! blaze_packages (`build::unix_glob`), above this crate; blaze_packages implements it for
//! `dyn SyscallCache` (`readdir` and `statIfFound(path)`, which follows symlinks).

use blaze_util::FastHashMap as HashMap;
use blaze_util::compact::CompactArc;
use std::io;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use crate::dirent::{Dirent, DirentType};
use crate::file_status::FileStatus;
use crate::file_system::{FileSystemRef, fs_addr};
use crate::path::Path;
use crate::symlinks::Symlinks;

/// A copy of an `IOException` a cache holds, rethrown on each lookup (Java rethrows the same
/// exception object; a Rust `io::Error` is not `Clone`, so each lookup gets an equal copy: the
/// same kind and message, and the same OS error code when the error is a bare one).
fn copy_io_error(e: &io::Error) -> io::Error {
    match (e.raw_os_error(), e.get_ref()) {
        (Some(code), None) => io::Error::from_raw_os_error(code),
        _ => io::Error::new(e.kind(), e.to_string()),
    }
}

/// Java `XattrProvider`: reads extended attributes and the fast digest of a path. The defaults
/// ask the path's file system.
// Java: com/google/devtools/build/lib/vfs/XattrProvider.java:28 XattrProvider
pub trait XattrProvider: Send + Sync {
    /// `getFastDigest(path)`.
    // Java: com/google/devtools/build/lib/vfs/XattrProvider.java:30 XattrProvider.getFastDigest
    fn get_fast_digest(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        path.get_fast_digest()
    }

    /// `getxattr(path, xattrName)`: follows symlinks.
    // Java: com/google/devtools/build/lib/vfs/XattrProvider.java:34 XattrProvider.getxattr
    fn getxattr(&self, path: &Path, xattr_name: &str) -> io::Result<Option<Vec<u8>>> {
        path.getxattr(xattr_name)
    }

    /// `getxattr(path, xattrName, followSymlinks)`.
    // Java: com/google/devtools/build/lib/vfs/XattrProvider.java:38 XattrProvider.getxattr
    fn getxattr_with(
        &self,
        path: &Path,
        xattr_name: &str,
        follow_symlinks: Symlinks,
    ) -> io::Result<Option<Vec<u8>>> {
        path.getxattr_with(xattr_name, follow_symlinks)
    }
}

/// Java `XattrProvider.DelegatingXattrProvider`.
// Java: com/google/devtools/build/lib/vfs/XattrProvider.java:52 XattrProvider.DelegatingXattrProvider
pub struct DelegatingXattrProvider {
    delegate: Arc<dyn XattrProvider>,
}

impl DelegatingXattrProvider {
    // Java: com/google/devtools/build/lib/vfs/XattrProvider.java:55 XattrProvider.DelegatingXattrProvider.<init>
    pub fn new(delegate: Arc<dyn XattrProvider>) -> DelegatingXattrProvider {
        DelegatingXattrProvider { delegate }
    }
}

impl XattrProvider for DelegatingXattrProvider {
    // Java: com/google/devtools/build/lib/vfs/XattrProvider.java:60 XattrProvider.DelegatingXattrProvider.getFastDigest
    fn get_fast_digest(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        self.delegate.get_fast_digest(path)
    }

    // Java: com/google/devtools/build/lib/vfs/XattrProvider.java:56 XattrProvider.DelegatingXattrProvider.getxattr
    fn getxattr(&self, path: &Path, xattr_name: &str) -> io::Result<Option<Vec<u8>>> {
        self.delegate.getxattr(path, xattr_name)
    }

    // Java: com/google/devtools/build/lib/vfs/XattrProvider.java:61 XattrProvider.DelegatingXattrProvider.getxattr
    fn getxattr_with(
        &self,
        path: &Path,
        xattr_name: &str,
        follow_symlinks: Symlinks,
    ) -> io::Result<Option<Vec<u8>>> {
        self.delegate
            .getxattr_with(path, xattr_name, follow_symlinks)
    }
}

/// Java `SyscallCache.DirentTypeWithSkip`: a [`DirentType`] or `FILESYSTEM_OP_SKIPPED`.
// Java: com/google/devtools/build/lib/vfs/SyscallCache.java:91 SyscallCache.DirentTypeWithSkip
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirentTypeWithSkip {
    File,
    Directory,
    Symlink,
    Unknown,
    FilesystemOpSkipped,
}

impl DirentTypeWithSkip {
    /// `getType()`.
    // Java: com/google/devtools/build/lib/vfs/SyscallCache.java:105 SyscallCache.DirentTypeWithSkip.getType
    pub fn get_type(self) -> DirentType {
        match self {
            DirentTypeWithSkip::File => DirentType::File,
            DirentTypeWithSkip::Directory => DirentType::Directory,
            DirentTypeWithSkip::Symlink => DirentType::Symlink,
            DirentTypeWithSkip::Unknown => DirentType::Unknown,
            DirentTypeWithSkip::FilesystemOpSkipped => {
                panic!("IllegalStateException: No type if filesystem op skipped")
            }
        }
    }

    /// `of(type)` (null for null).
    // Java: com/google/devtools/build/lib/vfs/SyscallCache.java:111 SyscallCache.DirentTypeWithSkip.of
    pub fn of(dirent_type: Option<DirentType>) -> Option<DirentTypeWithSkip> {
        Some(match dirent_type? {
            DirentType::File => DirentTypeWithSkip::File,
            DirentType::Directory => DirentTypeWithSkip::Directory,
            DirentType::Symlink => DirentTypeWithSkip::Symlink,
            DirentType::Unknown => DirentTypeWithSkip::Unknown,
        })
    }
}

/// `SyscallCache.statusToDirentType(status)`.
// Java: com/google/devtools/build/lib/vfs/SyscallCache.java:130 SyscallCache.statusToDirentType
pub fn status_to_dirent_type(status: Option<&FileStatus>) -> Option<DirentType> {
    let status = status?;
    Some(if status.is_file() {
        DirentType::File
    } else if status.is_directory() {
        DirentType::Directory
    } else if status.is_symbolic_link() {
        DirentType::Symlink
    } else {
        DirentType::Unknown
    })
}

/// Java `SyscallCache`: the point through which loading and the file-state functions stat and
/// read directories, so that the calls of one build can be cached. Do not call it on files that
/// may change during a build (outputs, external repository files).
// Java: com/google/devtools/build/lib/vfs/SyscallCache.java:40 SyscallCache
pub trait SyscallCache: XattrProvider {
    /// `readdir(path)` (`UnixGlob.FilesystemOps.readdir`): the entries, not following symlinks.
    fn readdir(&self, path: &Path) -> io::Result<Vec<Dirent>>;

    /// `statIfFound(path, symlinks)`: the stat, or `None` if the path does not exist.
    // Java: com/google/devtools/build/lib/vfs/SyscallCache.java:70 SyscallCache.statIfFound
    fn stat_if_found(&self, path: &Path, symlinks: Symlinks) -> io::Result<Option<FileStatus>>;

    /// `statIfFound(path)` (`UnixGlob.FilesystemOps.statIfFound`): follows symlinks.
    // Java: com/google/devtools/build/lib/vfs/SyscallCache.java:64 SyscallCache.statIfFound
    fn stat_if_found_following(&self, path: &Path) -> io::Result<Option<FileStatus>> {
        self.stat_if_found(path, Symlinks::Follow)
    }

    /// `getType(path, symlinks)`: the type, `None` if the path does not exist, or
    /// `FilesystemOpSkipped` if the cache had no data and did not ask the file system.
    // Java: com/google/devtools/build/lib/vfs/SyscallCache.java:79 SyscallCache.getType
    fn get_type(&self, path: &Path, symlinks: Symlinks) -> io::Result<Option<DirentTypeWithSkip>>;

    /// `clear()`: called before each build.
    // Java: com/google/devtools/build/lib/vfs/SyscallCache.java:82 SyscallCache.clear
    fn clear(&self);

    /// `noteAnalysisPhaseEnded()`: the default clears.
    // Java: com/google/devtools/build/lib/vfs/SyscallCache.java:88 SyscallCache.noteAnalysisPhaseEnded
    fn note_analysis_phase_ended(&self) {
        self.clear();
    }
}

/// Java `SyscallCache.NO_CACHE`: every call asks the file system.
// Java: com/google/devtools/build/lib/vfs/SyscallCache.java:41 SyscallCache.NO_CACHE
pub struct NoCache;

impl XattrProvider for NoCache {}

impl SyscallCache for NoCache {
    fn readdir(&self, path: &Path) -> io::Result<Vec<Dirent>> {
        path.readdir(Symlinks::Nofollow)
    }

    fn stat_if_found(&self, path: &Path, symlinks: Symlinks) -> io::Result<Option<FileStatus>> {
        path.stat_if_found(symlinks)
    }

    fn get_type(
        &self,
        _path: &Path,
        _symlinks: Symlinks,
    ) -> io::Result<Option<DirentTypeWithSkip>> {
        Ok(Some(DirentTypeWithSkip::FilesystemOpSkipped))
    }

    fn clear(&self) {}
}

/// `SyscallCache.NO_CACHE` as a shared reference.
pub fn no_cache() -> Arc<dyn SyscallCache> {
    static NO_CACHE: OnceLock<Arc<dyn SyscallCache>> = OnceLock::new();
    NO_CACHE.get_or_init(|| Arc::new(NoCache)).clone()
}

/// Java `DelegatingSyscallCache`: forwards to a delegate set later (`NO_CACHE` until then).
// Java: com/google/devtools/build/lib/vfs/DelegatingSyscallCache.java:26 DelegatingSyscallCache
pub struct DelegatingSyscallCache {
    delegate: Mutex<Arc<dyn SyscallCache>>,
}

impl Default for DelegatingSyscallCache {
    fn default() -> Self {
        DelegatingSyscallCache {
            delegate: Mutex::new(no_cache()),
        }
    }
}

impl DelegatingSyscallCache {
    pub fn new() -> DelegatingSyscallCache {
        DelegatingSyscallCache::default()
    }

    // Java: com/google/devtools/build/lib/vfs/DelegatingSyscallCache.java:29 DelegatingSyscallCache.setDelegate
    pub fn set_delegate(&self, syscall_cache: Arc<dyn SyscallCache>) {
        *self.delegate.lock().unwrap() = syscall_cache;
    }

    fn delegate(&self) -> Arc<dyn SyscallCache> {
        self.delegate.lock().unwrap().clone()
    }
}

impl XattrProvider for DelegatingSyscallCache {
    // Java: com/google/devtools/build/lib/vfs/DelegatingSyscallCache.java:50 DelegatingSyscallCache.getFastDigest
    fn get_fast_digest(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        self.delegate().get_fast_digest(path)
    }

    // Java: com/google/devtools/build/lib/vfs/DelegatingSyscallCache.java:54 DelegatingSyscallCache.getxattr
    fn getxattr(&self, path: &Path, xattr_name: &str) -> io::Result<Option<Vec<u8>>> {
        self.delegate().getxattr(path, xattr_name)
    }

    // Java: com/google/devtools/build/lib/vfs/DelegatingSyscallCache.java:59 DelegatingSyscallCache.getxattr
    fn getxattr_with(
        &self,
        path: &Path,
        xattr_name: &str,
        follow_symlinks: Symlinks,
    ) -> io::Result<Option<Vec<u8>>> {
        self.delegate()
            .getxattr_with(path, xattr_name, follow_symlinks)
    }
}

impl SyscallCache for DelegatingSyscallCache {
    // Java: com/google/devtools/build/lib/vfs/DelegatingSyscallCache.java:34 DelegatingSyscallCache.readdir
    fn readdir(&self, path: &Path) -> io::Result<Vec<Dirent>> {
        self.delegate().readdir(path)
    }

    // Java: com/google/devtools/build/lib/vfs/DelegatingSyscallCache.java:40 DelegatingSyscallCache.statIfFound
    fn stat_if_found(&self, path: &Path, symlinks: Symlinks) -> io::Result<Option<FileStatus>> {
        self.delegate().stat_if_found(path, symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/DelegatingSyscallCache.java:46 DelegatingSyscallCache.getType
    fn get_type(&self, path: &Path, symlinks: Symlinks) -> io::Result<Option<DirentTypeWithSkip>> {
        self.delegate().get_type(path, symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/DelegatingSyscallCache.java:64 DelegatingSyscallCache.noteAnalysisPhaseEnded
    fn note_analysis_phase_ended(&self) {
        self.delegate().note_analysis_phase_ended();
    }

    // Java: com/google/devtools/build/lib/vfs/DelegatingSyscallCache.java:69 DelegatingSyscallCache.clear
    fn clear(&self) {
        self.delegate().clear();
    }
}

/// Java `SingleFileSystemSyscallCache`: the delegate for paths of one file system, `NO_CACHE`
/// for the others.
// Java: com/google/devtools/build/lib/vfs/SingleFileSystemSyscallCache.java:24 SingleFileSystemSyscallCache
pub struct SingleFileSystemSyscallCache {
    delegate: Arc<dyn SyscallCache>,
    fs: FileSystemRef,
}

impl SingleFileSystemSyscallCache {
    // Java: com/google/devtools/build/lib/vfs/SingleFileSystemSyscallCache.java:28 SingleFileSystemSyscallCache.<init>
    pub fn new(delegate: Arc<dyn SyscallCache>, fs: FileSystemRef) -> SingleFileSystemSyscallCache {
        SingleFileSystemSyscallCache { delegate, fs }
    }

    /// `path.getFileSystem().equals(fs) ? delegate : NO_CACHE` (file systems are equal by
    /// identity).
    // Java: com/google/devtools/build/lib/vfs/SingleFileSystemSyscallCache.java:92 SingleFileSystemSyscallCache.delegateFor
    fn delegate_for(&self, path: &Path) -> Arc<dyn SyscallCache> {
        if std::ptr::addr_eq(Arc::as_ptr(path.get_file_system()), Arc::as_ptr(&self.fs)) {
            self.delegate.clone()
        } else {
            no_cache()
        }
    }
}

impl XattrProvider for SingleFileSystemSyscallCache {
    // Java: com/google/devtools/build/lib/vfs/SingleFileSystemSyscallCache.java:65 SingleFileSystemSyscallCache.getFastDigest
    fn get_fast_digest(&self, path: &Path) -> io::Result<Option<Vec<u8>>> {
        self.delegate_for(path).get_fast_digest(path)
    }

    // Java: com/google/devtools/build/lib/vfs/SingleFileSystemSyscallCache.java:73 SingleFileSystemSyscallCache.getxattr
    fn getxattr(&self, path: &Path, xattr_name: &str) -> io::Result<Option<Vec<u8>>> {
        self.delegate_for(path).getxattr(path, xattr_name)
    }

    // Java: com/google/devtools/build/lib/vfs/SingleFileSystemSyscallCache.java:78 SingleFileSystemSyscallCache.getxattr
    fn getxattr_with(
        &self,
        path: &Path,
        xattr_name: &str,
        follow_symlinks: Symlinks,
    ) -> io::Result<Option<Vec<u8>>> {
        self.delegate_for(path)
            .getxattr_with(path, xattr_name, follow_symlinks)
    }
}

impl SyscallCache for SingleFileSystemSyscallCache {
    // Java: com/google/devtools/build/lib/vfs/SingleFileSystemSyscallCache.java:48 SingleFileSystemSyscallCache.readdir
    fn readdir(&self, path: &Path) -> io::Result<Vec<Dirent>> {
        self.delegate_for(path).readdir(path)
    }

    // Java: com/google/devtools/build/lib/vfs/SingleFileSystemSyscallCache.java:54 SingleFileSystemSyscallCache.statIfFound
    fn stat_if_found(&self, path: &Path, symlinks: Symlinks) -> io::Result<Option<FileStatus>> {
        self.delegate_for(path).stat_if_found(path, symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/SingleFileSystemSyscallCache.java:60 SingleFileSystemSyscallCache.getType
    fn get_type(&self, path: &Path, symlinks: Symlinks) -> io::Result<Option<DirentTypeWithSkip>> {
        self.delegate_for(path).get_type(path, symlinks)
    }

    // Java: com/google/devtools/build/lib/vfs/SingleFileSystemSyscallCache.java:82 SingleFileSystemSyscallCache.noteAnalysisPhaseEnded
    fn note_analysis_phase_ended(&self) {
        self.delegate.note_analysis_phase_ended();
    }

    // Java: com/google/devtools/build/lib/vfs/SingleFileSystemSyscallCache.java:87 SingleFileSystemSyscallCache.clear
    fn clear(&self) {
        self.delegate.clear();
    }
}

/// Java `FileStatusWithDigestAdapter`: a [`FileStatus`] seen as a `FileStatusWithDigest` whose
/// digest is null.
// Java: com/google/devtools/build/lib/vfs/FileStatusWithDigestAdapter.java:23 FileStatusWithDigestAdapter
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStatusWithDigestAdapter {
    stat: FileStatus,
}

impl FileStatusWithDigestAdapter {
    /// `maybeAdapt(stat)`.
    ///
    /// PORT: Blaze's `FileStatus` is one struct (no `FileStatusWithDigest` subtype), so every
    /// non-null status is adapted.
    // Java: com/google/devtools/build/lib/vfs/FileStatusWithDigestAdapter.java:27 FileStatusWithDigestAdapter.maybeAdapt
    pub fn maybe_adapt(stat: Option<FileStatus>) -> Option<FileStatusWithDigestAdapter> {
        // Java: com/google/devtools/build/lib/vfs/FileStatusWithDigestAdapter.java:33 FileStatusWithDigestAdapter.<init>
        stat.map(|stat| FileStatusWithDigestAdapter { stat })
    }

    // Java: com/google/devtools/build/lib/vfs/FileStatusWithDigestAdapter.java:39 FileStatusWithDigestAdapter.getDigest
    pub fn get_digest(&self) -> Option<&[u8]> {
        None
    }

    /// The adapted status (the delegating getters of Java's adapter).
    // Java: com/google/devtools/build/lib/vfs/FileStatusWithDigestAdapter.java:44 FileStatusWithDigestAdapter.isFile
    // Java: com/google/devtools/build/lib/vfs/FileStatusWithDigestAdapter.java:49 FileStatusWithDigestAdapter.isSpecialFile
    // Java: com/google/devtools/build/lib/vfs/FileStatusWithDigestAdapter.java:54 FileStatusWithDigestAdapter.isDirectory
    // Java: com/google/devtools/build/lib/vfs/FileStatusWithDigestAdapter.java:59 FileStatusWithDigestAdapter.isSymbolicLink
    // Java: com/google/devtools/build/lib/vfs/FileStatusWithDigestAdapter.java:64 FileStatusWithDigestAdapter.getSize
    // Java: com/google/devtools/build/lib/vfs/FileStatusWithDigestAdapter.java:69 FileStatusWithDigestAdapter.getLastModifiedTime
    // Java: com/google/devtools/build/lib/vfs/FileStatusWithDigestAdapter.java:74 FileStatusWithDigestAdapter.getLastChangeTime
    // Java: com/google/devtools/build/lib/vfs/FileStatusWithDigestAdapter.java:79 FileStatusWithDigestAdapter.getNodeId
    // Java: com/google/devtools/build/lib/vfs/FileStatusWithDigestAdapter.java:84 FileStatusWithDigestAdapter.getPermissions
    pub fn status(&self) -> &FileStatus {
        &self.stat
    }
}

/// Java `CompactSortedDirents` as `DefaultSyscallCache` keeps it: the entries sorted by name.
// Java: com/google/devtools/build/lib/vfs/Dirents.java Dirents
#[derive(Debug)]
struct SortedDirents(Vec<Dirent>);

impl SortedDirents {
    // Java: com/google/devtools/build/lib/vfs/CompactSortedDirents.java CompactSortedDirents.create
    fn create(mut dirents: Vec<Dirent>) -> SortedDirents {
        // Names are internal strings (one char per byte): String.compareTo is byte order.
        dirents.sort_by(|a, b| a.get_name().cmp(b.get_name()));
        SortedDirents(dirents)
    }

    // Java: com/google/devtools/build/lib/vfs/Dirents.java Dirents.maybeGetDirent
    fn maybe_get_dirent(&self, base_name: &str) -> Option<&Dirent> {
        self.0
            .binary_search_by(|d| d.get_name().cmp(base_name))
            .ok()
            .map(|i| &self.0[i])
    }
}

/// A Caffeine `LoadingCache` as `DefaultSyscallCache.Builder.build` makes it at the pin: no
/// maximum size (Bazel never calls `setMaxStats`/`setMaxReaddirs`), so an entry stays until
/// `clear()`.
///
/// PORT: no Java counterpart (performance, baab60e9): a finished entry holds its value without
/// the `Arc<OnceLock>` wrapper of the computation, which is in a map of its own while it runs. It
/// changes no answer: each key is computed once and keeps its first value until `clear()`, as in
/// Caffeine.
// Java: com/google/devtools/build/lib/skyframe/DefaultSyscallCache.java:135 DefaultSyscallCache.Builder.build
struct LoadingCache<K, V> {
    ready: HashMap<K, V>,
    /// The keys being computed; none of them is in `ready`.
    computing: HashMap<K, Arc<OnceLock<V>>>,
}

impl<K: Eq + std::hash::Hash + Clone, V: Clone> LoadingCache<K, V> {
    fn new() -> Self {
        Self {
            ready: HashMap::default(),
            computing: HashMap::default(),
        }
    }

    /// `getIfPresent(key)`: `None` while the key is still being computed.
    fn get_if_present(&self, key: &K) -> Option<V> {
        let ready = self.ready.get(key).cloned();
        ready.or_else(|| self.computing.get(key)?.get().cloned())
    }

    /// The first half of `get(key)`: the value, or the computation to wait on (`true` when
    /// this caller started it and must [`finish`](Self::finish) it).
    fn start_or_get(&mut self, key: &K) -> Result<V, (Arc<OnceLock<V>>, bool)> {
        if let Some(v) = self.ready.get(key) {
            return Ok(v.clone());
        }
        if let Some(lock) = self.computing.get(key) {
            return Err((Arc::clone(lock), false));
        }
        let lock = Arc::new(OnceLock::new());
        self.computing.insert(key.clone(), Arc::clone(&lock));
        Err((lock, true))
    }

    /// Makes the computed value ready, for this computation only: after a `clear()` (Java
    /// replaces the cache, and a load still running finishes into the old one) the key is absent
    /// or belongs to a newer computation, which keeps its own value.
    fn finish(&mut self, key: &K, lock: &Arc<OnceLock<V>>, value: V) {
        if self
            .computing
            .get(key)
            .is_some_and(|l| Arc::ptr_eq(l, lock))
        {
            self.computing.remove(key);
            self.ready.insert(key.clone(), value);
        }
    }
}

/// The number of shards of a [`ShardedCache`].
const CACHE_SHARDS: usize = 64;

/// A [`LoadingCache`] in locked shards.
///
/// PORT: no Java counterpart (performance): Caffeine's cache is a `ConcurrentHashMap`; one lock
/// over the whole map is contended when every evaluator thread stats files.
struct ShardedCache<K, V>(Box<[Mutex<LoadingCache<K, V>>]>);

impl<K, V> ShardedCache<K, V>
where
    K: Eq + std::hash::Hash + Clone + Send + 'static,
    V: Clone + Send + Sync + 'static,
{
    fn new() -> Self {
        ShardedCache(
            (0..CACHE_SHARDS)
                .map(|_| Mutex::new(LoadingCache::new()))
                .collect(),
        )
    }

    fn lock(&self, key: &K) -> std::sync::MutexGuard<'_, LoadingCache<K, V>> {
        // The high bits: the map uses the low ones (and the top seven) of the same hash.
        let shard = (blaze_util::fast_hash_one(key) >> 40) as usize % CACHE_SHARDS;
        self.0[shard].lock().unwrap()
    }

    /// `invalidateAll()`, dropping the maps' memory too. Many entries are dropped on a thread of
    /// their own: the caller does not need the memory now (Java leaves it to the collector).
    fn clear(&self) {
        let maps: Vec<_> = self
            .0
            .iter()
            .map(|shard| {
                let mut shard = shard.lock().unwrap();
                shard.computing.clear();
                std::mem::take(&mut shard.ready)
            })
            .collect();
        if maps.iter().map(HashMap::len).sum::<usize>() < 4096 {
            return;
        }
        // If the thread cannot be started, the closure (and the maps with it) is dropped here.
        let _ = std::thread::Builder::new()
            .name("syscall-cache-clear".to_owned())
            .spawn(move || drop(maps));
    }
}

/// `FileStatus` or `IOException` (`NO_STATUS` is `Ok(None)`).
type StatResult = Result<Option<FileStatus>, Arc<io::Error>>;
/// `Collection<Dirent>` or `IOException`.
type ReaddirResult = Result<Arc<SortedDirents>, Arc<io::Error>>;

/// The key of a cached stat: the first 16 bytes of the BLAKE3 of the path, its file system and the
/// [`Symlinks`]. Most files are statted once and their paths kept by nobody else, and a path
/// takes about 130 bytes.
///
/// PORT: no Java counterpart (memory): Java's key is the path. Two paths with one key would take
/// a collision of BLAKE3 cut to 128 bits.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct StatKey([u64; 2]);

impl StatKey {
    fn new(path: &Path, symlinks: Symlinks) -> StatKey {
        let mut hasher = blake3::Hasher::new();
        hasher.update(&[symlinks as u8]);
        hasher.update(&fs_addr(path.get_file_system()).to_le_bytes());
        hasher.update(path.get_path_string().as_bytes());
        let hash = hasher.finalize();
        let word = |i: usize| u64::from_le_bytes(hash.as_bytes()[i..i + 8].try_into().expect("8"));
        StatKey([word(0), word(8)])
    }
}

/// A [`StatResult`] in the cache: the status is on the heap, as many files looked for are absent.
///
/// PORT: no Java counterpart (memory).
#[derive(Clone)]
enum CachedStat {
    Absent,
    Present(CompactArc<FileStatus>),
    Failed(CompactArc<Arc<io::Error>>),
}

// There is one for every file and every file looked for.
const _: () = assert!(std::mem::size_of::<CachedStat>() == 8);

impl CachedStat {
    fn new(result: StatResult) -> CachedStat {
        match result {
            Ok(None) => CachedStat::Absent,
            Ok(Some(status)) => CachedStat::Present(CompactArc::new(status)),
            Err(e) => CachedStat::Failed(CompactArc::new(e)),
        }
    }

    fn get(self) -> StatResult {
        match self {
            CachedStat::Absent => Ok(None),
            CachedStat::Present(status) => Ok(Some(*status)),
            CachedStat::Failed(e) => Err(Arc::clone(&e)),
        }
    }
}

/// Java `DefaultSyscallCache`: caches `stat` and `readdir`, and answers `getType` from a cached
/// stat or a cached listing of the parent when it can.
///
/// PORT: the bounds (`setMaxStats`, `setMaxReaddirs`) and the metric exporters of the builder
/// are not ported: Bazel never sets them (`WorkspaceBuilder` sets only the initial capacity,
/// which is a sizing hint).
// Java: com/google/devtools/build/lib/skyframe/DefaultSyscallCache.java:45 DefaultSyscallCache
// PORT: skipped (dead-at-pin): no caller at the pin (each name appears only at its declaration): DefaultSyscallCache.Builder.setMaxStats, DefaultSyscallCache.Builder.setMaxReaddirs, DefaultSyscallCache.Builder.setStatCacheMetricExporter, DefaultSyscallCache.Builder.setReaddirCacheMetricExporter
// PORT: skipped (rust-idiom): a sizing hint nobody can observe (its value's source is skipped at blaze_runtime/src/workspace.rs:28): DefaultSyscallCache.Builder.setInitialCapacity
// PORT: skipped (rust-idiom): the NO_STATUS sentinel is `Ok(None)` (`StatResult`), and the sentinel's methods are never called: DefaultSyscallCache.FakeFileStatus.getLastChangeTime, DefaultSyscallCache.FakeFileStatus.getNodeId, DefaultSyscallCache.FakeFileStatus.getLastModifiedTime, DefaultSyscallCache.FakeFileStatus.getSize, DefaultSyscallCache.FakeFileStatus.isDirectory, DefaultSyscallCache.FakeFileStatus.isFile, DefaultSyscallCache.FakeFileStatus.isSpecialFile, DefaultSyscallCache.FakeFileStatus.isSymbolicLink
pub struct DefaultSyscallCache {
    stat_cache: ShardedCache<StatKey, CachedStat>,
    /// The file systems of the paths in `stat_cache`, whose keys have only their addresses: kept
    /// so that no other file system gets such an address.
    stat_file_systems: RwLock<Vec<FileSystemRef>>,
    /// Caches the result of `readdir(<path>, Symlinks.NOFOLLOW)` calls.
    readdir_cache: ShardedCache<Path, ReaddirResult>,
}

// Java: com/google/devtools/build/lib/skyframe/DefaultSyscallCache.java:61 DefaultSyscallCache.<init>
impl Default for DefaultSyscallCache {
    fn default() -> Self {
        DefaultSyscallCache {
            stat_cache: ShardedCache::new(),
            stat_file_systems: RwLock::default(),
            readdir_cache: ShardedCache::new(),
        }
    }
}

impl DefaultSyscallCache {
    /// `newBuilder().build()` (with or without `setInitialCapacity`).
    // Java: com/google/devtools/build/lib/skyframe/DefaultSyscallCache.java:73 DefaultSyscallCache.newBuilder
    // Java: com/google/devtools/build/lib/skyframe/DefaultSyscallCache.java:135 DefaultSyscallCache.Builder.build
    // Java: com/google/devtools/build/lib/skyframe/DefaultSyscallCache.java:86 DefaultSyscallCache.Builder.<init>
    pub fn new() -> DefaultSyscallCache {
        DefaultSyscallCache::default()
    }

    /// `statCache.get(key)`.
    // Java: com/google/devtools/build/lib/skyframe/DefaultSyscallCache.java:319 DefaultSyscallCache.statImpl
    fn stat_get(&self, path: &Path, symlinks: Symlinks) -> StatResult {
        let key = StatKey::new(path, symlinks);
        let (lock, owner) = match self.stat_cache.lock(&key).start_or_get(&key) {
            Ok(v) => return v.get(),
            Err(pair) => pair,
        };
        let res = lock
            .get_or_init(|| {
                self.keep_file_system(path.get_file_system());
                CachedStat::new(path.stat_if_found(symlinks).map_err(Arc::new))
            })
            .clone();
        if owner {
            self.stat_cache.lock(&key).finish(&key, &lock, res.clone());
        }
        res.get()
    }

    fn keep_file_system(&self, file_system: &FileSystemRef) {
        let addr = fs_addr(file_system);
        let has = |kept: &[FileSystemRef]| kept.iter().any(|f| fs_addr(f) == addr);
        if has(&self.stat_file_systems.read().unwrap()) {
            return;
        }
        let mut kept = self.stat_file_systems.write().unwrap();
        if !has(&kept) {
            kept.push(file_system.clone());
        }
    }

    /// `statCache.getIfPresent(key)`.
    fn stat_get_if_present(&self, path: &Path, symlinks: Symlinks) -> Option<StatResult> {
        let key = StatKey::new(path, symlinks);
        let cached = self.stat_cache.lock(&key).get_if_present(&key);
        cached.map(CachedStat::get)
    }

    /// `readdirCache.get(path)`.
    // Java: com/google/devtools/build/lib/skyframe/DefaultSyscallCache.java:329 DefaultSyscallCache.readdirImpl
    fn readdir_get(&self, path: &Path) -> ReaddirResult {
        let (lock, owner) = match self.readdir_cache.lock(path).start_or_get(path) {
            Ok(v) => return v,
            Err(pair) => pair,
        };
        let res = lock
            .get_or_init(|| {
                path.readdir(Symlinks::Nofollow)
                    .map(|d| Arc::new(SortedDirents::create(d)))
                    .map_err(Arc::new)
            })
            .clone();
        if owner {
            self.readdir_cache
                .lock(path)
                .finish(path, &lock, res.clone());
        }
        res
    }

    /// `readdirCache.getIfPresent(path)`.
    fn readdir_get_if_present(&self, path: &Path) -> Option<ReaddirResult> {
        self.readdir_cache.lock(path).get_if_present(path)
    }

    // Java: com/google/devtools/build/lib/skyframe/DefaultSyscallCache.java:258 DefaultSyscallCache.ofStat
    fn of_stat(status: Option<FileStatus>) -> Option<DirentTypeWithSkip> {
        DirentTypeWithSkip::of(status_to_dirent_type(status.as_ref()))
    }
}

impl XattrProvider for DefaultSyscallCache {}

impl SyscallCache for DefaultSyscallCache {
    // Java: com/google/devtools/build/lib/skyframe/DefaultSyscallCache.java:164 DefaultSyscallCache.readdir
    fn readdir(&self, path: &Path) -> io::Result<Vec<Dirent>> {
        match self.readdir_get(path) {
            Ok(dirents) => Ok(dirents.0.clone()),
            Err(e) => Err(copy_io_error(&e)),
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/DefaultSyscallCache.java:174 DefaultSyscallCache.statIfFound
    fn stat_if_found(&self, path: &Path, symlinks: Symlinks) -> io::Result<Option<FileStatus>> {
        // Try to load a Symlinks.NOFOLLOW result first. Symlinks are rare and this enables sharing
        // the cache for all non-symlink paths.
        let mut status = self
            .stat_get(path, Symlinks::Nofollow)
            .map_err(|e| copy_io_error(&e))?;
        if let Some(s) = status
            && symlinks == Symlinks::Follow
            && s.is_symbolic_link()
        {
            status = self
                .stat_get(path, Symlinks::Follow)
                .map_err(|e| copy_io_error(&e))?;
        }
        Ok(status)
    }

    // Java: com/google/devtools/build/lib/skyframe/DefaultSyscallCache.java:194 DefaultSyscallCache.getType
    fn get_type(&self, path: &Path, symlinks: Symlinks) -> io::Result<Option<DirentTypeWithSkip>> {
        // Use a cached stat call if we have one. This is done first so that we don't need to
        // iterate over a list of directory entries as we do for cached readdir() entries. We don't
        // ever expect to get a cache hit if symlinks == Symlinks.NOFOLLOW and so we don't bother
        // to check.
        if symlinks == Symlinks::Follow
            && let Some(Ok(status)) = self.stat_get_if_present(path, symlinks)
        {
            return Ok(Self::of_stat(status));
        }
        // If this is a root directory, we must stat, there is no parent.
        let Some(parent) = path.get_parent_directory() else {
            return Ok(Self::of_stat(self.stat_if_found(path, symlinks)?));
        };
        // Answer based on a cached readdir() call if possible (see the Java comment: readdir
        // does not follow symlinks; a symlink asked for with FOLLOW falls back to a stat).
        if let Some(Ok(dirents)) = self.readdir_get_if_present(&parent) {
            let base_name = path.get_base_name();
            if let Some(dirent) = dirents.maybe_get_dirent(base_name) {
                if dirent.get_type() == DirentType::Symlink && symlinks == Symlinks::Follow {
                    return Ok(Self::of_stat(self.stat_if_found(path, Symlinks::Follow)?));
                }
                return Ok(DirentTypeWithSkip::of(Some(dirent.get_type())));
            }
            if !path
                .get_file_system()
                .may_be_case_or_normalization_insensitive()
            {
                return Ok(None);
            }
            // The filesystem may be case-insensitive or normalization-insensitive; pure ASCII
            // components are assumed to be normalized only by ASCII case insensitivity.
            if base_name.is_ascii() {
                let may_have_found_match = dirents.0.iter().any(|d| {
                    !d.get_name().is_ascii() || d.get_name().eq_ignore_ascii_case(base_name)
                });
                if !may_have_found_match {
                    return Ok(None);
                }
            }
            // Fall back to stat() if we might have found a match.
        }
        Ok(Self::of_stat(self.stat_if_found(path, symlinks)?))
    }

    // Java: com/google/devtools/build/lib/skyframe/DefaultSyscallCache.java:263 DefaultSyscallCache.clear
    fn clear(&self) {
        // Drop not just the memory of the FileStatus objects but the maps themselves.
        self.stat_cache.clear();
        self.readdir_cache.clear();
    }
}
