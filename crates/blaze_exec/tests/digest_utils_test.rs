//! Tests for `DigestUtils`.
// Java: src/test/java/com/google/devtools/build/lib/vfs/DigestUtilsTest.java:28 DigestUtilsTest

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use blaze_exec::actions::cache::digest_utils::DigestUtils;
use blaze_vfs::testing::{FaultInjectingFileSystem, Hooks};
use blaze_vfs::{DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem, Path};

/// JUnit runs the methods of the class one at a time; the digest cache is global, so the tests
/// of this binary take this lock for their whole run.
static SERIAL: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// `@After tearDown()`: runs when the test ends, however it ends.
// Java: src/test/java/com/google/devtools/build/lib/vfs/DigestUtilsTest.java:31 DigestUtilsTest.tearDown
struct TearDown<'a> {
    _serial: parking_lot::MutexGuard<'a, ()>,
}

impl Drop for TearDown<'_> {
    fn drop(&mut self) {
        DigestUtils::configure_cache(/* maximum_size= */ 0);
    }
}

fn set_up() -> TearDown<'static> {
    TearDown {
        _serial: SERIAL.lock(),
    }
}

/// `FileSystemUtils.writeContentAsLatin1(path, content)` (the contents are ASCII).
fn write_content_as_latin1(path: &Path, content: &str) {
    let mut out = path.get_output_stream().unwrap();
    out.write_all(content.as_bytes()).unwrap();
    out.flush().unwrap();
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/DigestUtilsTest.java:36 DigestUtilsTest.testCache
#[test]
fn test_cache() {
    let _tear_down = set_up();
    let get_fast_digest_counter = Arc::new(AtomicI32::new(0));
    let get_digest_counter = Arc::new(AtomicI32::new(0));

    // An InMemoryFileSystem whose getFastDigest counts and returns null, and whose getDigest
    // counts and answers with super.getDigest(path).
    let tracing_file_system: FileSystemRef = {
        let get_fast_digest_counter = Arc::clone(&get_fast_digest_counter);
        let get_digest_counter = Arc::clone(&get_digest_counter);
        FaultInjectingFileSystem::new(
            Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256)),
            Hooks {
                get_fast_digest: Some(Box::new(move |_path| {
                    get_fast_digest_counter.fetch_add(1, Ordering::SeqCst);
                    Some(Ok(None))
                })),
                get_digest: Some(Box::new(move |_path| {
                    get_digest_counter.fetch_add(1, Ordering::SeqCst);
                    None
                })),
                ..Default::default()
            },
        )
    };

    DigestUtils::configure_cache(/* maximum_size= */ 100);

    let file = tracing_file_system.get_path("/file.txt");
    write_content_as_latin1(&file, "some contents");

    // SyscallCache.NO_CACHE: the Rust method takes no syscall cache.
    let digest = DigestUtils::get_digest_with_manual_fallback(&file).unwrap();
    assert_eq!(get_fast_digest_counter.load(Ordering::SeqCst), 1);
    assert_eq!(get_digest_counter.load(Ordering::SeqCst), 1);

    assert_eq!(
        DigestUtils::get_digest_with_manual_fallback(&file).unwrap(),
        digest
    );
    assert_eq!(get_fast_digest_counter.load(Ordering::SeqCst), 2);
    assert_eq!(get_digest_counter.load(Ordering::SeqCst), 1); // Cached.

    DigestUtils::clear_cache();

    assert_eq!(
        DigestUtils::get_digest_with_manual_fallback(&file).unwrap(),
        digest
    );
    assert_eq!(get_fast_digest_counter.load(Ordering::SeqCst), 3);
    assert_eq!(get_digest_counter.load(Ordering::SeqCst), 2); // Not cached.
}

/// Not in Java's tests: a negative size reaches the cache builder's maximumSize, which refuses
/// it. The oracle crashes with java.lang.IllegalArgumentException "maximum size must not be
/// negative" for `--cache_computed_file_digests=-1`.
#[test]
#[should_panic(expected = "IllegalArgumentException: maximum size must not be negative")]
fn blaze_only_negative_maximum_size_is_refused() {
    let _tear_down = set_up();
    DigestUtils::configure_cache(/* maximum_size= */ -1);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/DigestUtilsTest.java:78 DigestUtilsTest.manuallyComputeDigest
#[test]
fn manually_compute_digest() {
    let _tear_down = set_up();
    let digest: Vec<u8> = vec![1, 2, 3];
    let no_digest_file_system: FileSystemRef = {
        let digest = digest.clone();
        FaultInjectingFileSystem::new(
            Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256)),
            Hooks {
                get_fast_digest: Some(Box::new(|_path| {
                    panic!("AssertionError: Unexpected call to getFastDigest")
                })),
                get_digest: Some(Box::new(move |_path| Some(Ok(digest.clone())))),
                ..Default::default()
            },
        )
    };
    let file = no_digest_file_system.get_path("/f.txt");
    write_content_as_latin1(&file, "contents");

    assert_eq!(
        DigestUtils::manually_compute_digest(&file, None).unwrap(),
        digest
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/DigestUtilsTest.java:99 DigestUtilsTest.combineUnordered_commutative
#[test]
fn combine_unordered_commutative() {
    let _tear_down = set_up();
    let a: Vec<u8> = vec![1, 2, 3];
    let b: Vec<u8> = vec![4, 5, 6];
    assert_eq!(
        DigestUtils::combine_unordered(a.clone(), b.clone()),
        DigestUtils::combine_unordered(b.clone(), a.clone())
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/DigestUtilsTest.java:107 DigestUtilsTest.combineUnordered_noCancellation
#[test]
fn combine_unordered_no_cancellation() {
    let _tear_down = set_up();
    let a: Vec<u8> = vec![1, 2, 3];
    assert_ne!(
        DigestUtils::combine_unordered(a.clone(), a.clone()),
        vec![0, 0, 0]
    );
}
