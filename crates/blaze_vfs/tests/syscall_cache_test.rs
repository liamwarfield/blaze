//! Tests of `blaze_vfs::syscall_cache`. Java has no unit test of these classes at the pin (they
//! are exercised by the Skyframe and query integration tests); these check the Java code's
//! behaviour directly: which calls `DefaultSyscallCache` answers from its caches, and which
//! reach the file system.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use blaze_vfs::syscall_cache::{
    DefaultSyscallCache, DelegatingSyscallCache, DirentTypeWithSkip, NoCache,
    SingleFileSystemSyscallCache, SyscallCache,
};
use blaze_vfs::testing::{FaultInjectingFileSystem, Hooks};
use blaze_vfs::{DigestHashFunction, FileSystemExt, FileSystemRef, Path, Symlinks, UnixFileSystem};

/// A temporary directory on a file system that counts its `stat` and `readdir` calls.
struct Fixture {
    work: Path,
    stats: Arc<AtomicUsize>,
    readdirs: Arc<AtomicUsize>,
    fs: FileSystemRef,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let unix: FileSystemRef = UnixFileSystem::create(DigestHashFunction::Sha256);
        let stats = Arc::new(AtomicUsize::new(0));
        let readdirs = Arc::new(AtomicUsize::new(0));
        let (s, r) = (stats.clone(), readdirs.clone());
        let fs: FileSystemRef = FaultInjectingFileSystem::new(
            unix,
            Hooks {
                stat: Some(Box::new(move |_, _| {
                    s.fetch_add(1, Ordering::SeqCst);
                    None
                })),
                readdir: Some(Box::new(move |_, _| {
                    r.fetch_add(1, Ordering::SeqCst);
                    None
                })),
                ..Hooks::default()
            },
        );
        let tmp = std::env::temp_dir();
        let work = fs
            .get_path(tmp.to_str().expect("utf-8 temp dir"))
            .get_relative_str(&format!(
                "blaze_vfs_syscall_cache_test_{}_{}",
                std::process::id(),
                name
            ));
        let _ = work.delete_tree();
        work.create_directory_and_parents().expect("mkdir");
        Fixture {
            work,
            stats,
            readdirs,
            fs,
        }
    }

    fn write(&self, name: &str) -> Path {
        let p = self.work.get_relative_str(name);
        p.get_output_stream()
            .expect("open")
            .write_all(b"x")
            .expect("write");
        p
    }

    fn counts(&self) -> (usize, usize) {
        (
            self.stats.load(Ordering::SeqCst),
            self.readdirs.load(Ordering::SeqCst),
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.work.delete_tree();
    }
}

#[test]
fn stat_is_cached_until_clear() {
    let f = Fixture::new("stat");
    let file = f.write("a");
    let cache = DefaultSyscallCache::new();
    let before = f.counts();
    let first = cache.stat_if_found(&file, Symlinks::Nofollow).unwrap();
    assert!(first.unwrap().is_file());
    let after_first = f.counts();
    assert_eq!(after_first.0, before.0 + 1);
    // FOLLOW of a non-symlink is answered by the NOFOLLOW entry.
    assert_eq!(cache.stat_if_found(&file, Symlinks::Follow).unwrap(), first);
    assert_eq!(f.counts(), after_first);
    // A deleted file is still seen until the cache is cleared.
    file.delete().unwrap();
    assert_eq!(
        cache.stat_if_found(&file, Symlinks::Nofollow).unwrap(),
        first
    );
    cache.clear();
    assert_eq!(
        cache.stat_if_found(&file, Symlinks::Nofollow).unwrap(),
        None
    );
    // NO_STATUS is cached too.
    let after_missing = f.counts();
    assert_eq!(
        cache.stat_if_found(&file, Symlinks::Nofollow).unwrap(),
        None
    );
    assert_eq!(f.counts(), after_missing);
}

#[test]
fn symlink_followed_with_a_second_stat() {
    let f = Fixture::new("symlink");
    let target = f.write("target");
    let link = f.work.get_relative_str("link");
    link.create_symbolic_link(&target).unwrap();
    let cache = DefaultSyscallCache::new();
    let before = f.counts();
    let followed = cache
        .stat_if_found(&link, Symlinks::Follow)
        .unwrap()
        .unwrap();
    assert!(followed.is_file());
    // statCache.get(NOFOLLOW), then statCache.get(FOLLOW).
    assert_eq!(f.counts().0, before.0 + 2);
    let not_followed = cache
        .stat_if_found(&link, Symlinks::Nofollow)
        .unwrap()
        .unwrap();
    assert!(not_followed.is_symbolic_link());
    assert_eq!(f.counts().0, before.0 + 2);
}

#[test]
fn readdir_is_cached_and_sorted() {
    let f = Fixture::new("readdir");
    for name in ["c", "a", "b"] {
        f.write(name);
    }
    let cache = DefaultSyscallCache::new();
    let before = f.counts();
    let names: Vec<String> = cache
        .readdir(&f.work)
        .unwrap()
        .iter()
        .map(|d| d.get_name().to_owned())
        .collect();
    assert_eq!(names, ["a", "b", "c"]);
    cache.readdir(&f.work).unwrap();
    assert_eq!(f.counts().1, before.1 + 1);
}

#[test]
fn get_type_answers_from_a_cached_parent_listing() {
    let f = Fixture::new("gettype");
    let file = f.write("a");
    f.work.get_relative_str("d").create_directory().unwrap();
    let cache = DefaultSyscallCache::new();
    cache.readdir(&f.work).unwrap();
    let before = f.counts();
    assert_eq!(
        cache.get_type(&file, Symlinks::Nofollow).unwrap(),
        Some(DirentTypeWithSkip::File)
    );
    assert_eq!(
        cache
            .get_type(&f.work.get_relative_str("d"), Symlinks::Follow)
            .unwrap(),
        Some(DirentTypeWithSkip::Directory)
    );
    // Not in the listing of a case-sensitive file system: nonexistent, without a stat.
    assert_eq!(
        cache
            .get_type(&f.work.get_relative_str("missing"), Symlinks::Nofollow)
            .unwrap(),
        None
    );
    assert_eq!(f.counts(), before);
}

#[test]
fn get_type_without_cached_data_stats() {
    let f = Fixture::new("gettype_stat");
    let file = f.write("a");
    let cache = DefaultSyscallCache::new();
    let before = f.counts();
    assert_eq!(
        cache.get_type(&file, Symlinks::Nofollow).unwrap(),
        Some(DirentTypeWithSkip::File)
    );
    assert_eq!(f.counts().0, before.0 + 1);
    // The stat is now cached under (path, NOFOLLOW); FOLLOW reads it through statIfFound.
    assert_eq!(
        cache.get_type(&file, Symlinks::Follow).unwrap(),
        Some(DirentTypeWithSkip::File)
    );
    assert_eq!(f.counts().0, before.0 + 1);
}

#[test]
fn no_cache_skips_get_type_and_always_asks() {
    let f = Fixture::new("nocache");
    let file = f.write("a");
    assert_eq!(
        NoCache.get_type(&file, Symlinks::Nofollow).unwrap(),
        Some(DirentTypeWithSkip::FilesystemOpSkipped)
    );
    let before = f.counts();
    NoCache.stat_if_found(&file, Symlinks::Nofollow).unwrap();
    NoCache.stat_if_found(&file, Symlinks::Nofollow).unwrap();
    assert_eq!(f.counts().0, before.0 + 2);
}

#[test]
fn single_file_system_cache_bypasses_other_file_systems() {
    let f = Fixture::new("singlefs");
    let file = f.write("a");
    let other: FileSystemRef = UnixFileSystem::create(DigestHashFunction::Sha256);
    let delegate = Arc::new(DefaultSyscallCache::new());
    // The cache is for another file system: the fixture's paths go to NO_CACHE.
    let cache = SingleFileSystemSyscallCache::new(delegate.clone(), other);
    let before = f.counts();
    cache.stat_if_found(&file, Symlinks::Nofollow).unwrap();
    cache.stat_if_found(&file, Symlinks::Nofollow).unwrap();
    assert_eq!(f.counts().0, before.0 + 2);
    // For the fixture's own file system it caches.
    let cache = SingleFileSystemSyscallCache::new(delegate, f.fs.clone());
    let before = f.counts();
    cache.stat_if_found(&file, Symlinks::Nofollow).unwrap();
    cache.stat_if_found(&file, Symlinks::Nofollow).unwrap();
    assert_eq!(f.counts().0, before.0 + 1);
}

#[test]
fn delegating_cache_is_no_cache_until_set() {
    let f = Fixture::new("delegating");
    let file = f.write("a");
    let cache = DelegatingSyscallCache::new();
    assert_eq!(
        cache.get_type(&file, Symlinks::Nofollow).unwrap(),
        Some(DirentTypeWithSkip::FilesystemOpSkipped)
    );
    cache.set_delegate(Arc::new(DefaultSyscallCache::new()));
    assert_eq!(
        cache.get_type(&file, Symlinks::Nofollow).unwrap(),
        Some(DirentTypeWithSkip::File)
    );
}

/// Review R-2 of 2026-12-12 (performance-rest): Java's cache has no maximum size
/// (`DefaultSyscallCache.Builder.build` sets one only on `setMaxStats`/`setMaxReaddirs`, which
/// Bazel never calls), so after more distinct paths than the bound the performance commits had
/// added (two generations of 32,768 stats and 16,384 readdirs) the first path still gets its
/// first answer, with no second call to the file system.
#[test]
fn an_entry_stays_until_clear_however_many_paths_follow() {
    let f = Fixture::new("unbounded");
    let file = f.write("first");
    let cache = DefaultSyscallCache::new();
    let first = cache.stat_if_found(&file, Symlinks::Nofollow).unwrap();
    assert!(first.unwrap().is_file());
    let names = |dirents: Vec<blaze_vfs::Dirent>| -> Vec<String> {
        dirents.iter().map(|d| d.get_name().to_owned()).collect()
    };
    let first_listing = names(cache.readdir(&f.work).unwrap());
    assert_eq!(first_listing, vec!["first".to_owned()]);
    for i in 0..70_000 {
        let p = f.work.get_relative_str(&format!("missing{i}"));
        assert_eq!(cache.stat_if_found(&p, Symlinks::Nofollow).unwrap(), None);
    }
    for i in 0..40_000 {
        let p = f.work.get_relative_str(&format!("missing{i}"));
        assert!(cache.readdir(&p).is_err());
    }
    let counts = f.counts();
    // A fresh stat or listing would now see the file gone.
    file.delete().unwrap();
    assert_eq!(
        cache.stat_if_found(&file, Symlinks::Nofollow).unwrap(),
        first
    );
    assert_eq!(names(cache.readdir(&f.work).unwrap()), first_listing);
    assert_eq!(f.counts(), counts);
}
