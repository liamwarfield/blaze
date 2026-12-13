//! Port of the own methods of `InMemoryFileSystemTest`
//! (src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystemTest.java).
//!
//! The methods it inherits from `SymlinkAwareFileSystemTest` and `FileSystemTest` are a separate
//! item (the shared file system suites) and are not here.

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use blaze_vfs::{
    DigestHashFunction, FileSymlinkLoopException, FileSystemExt, FileSystemRef, InMemoryFileSystem,
    Path, PathFragment,
};

// Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystemTest.java:57 InMemoryFileSystemTest.NUM_THREADS_FOR_CONCURRENCY_TESTS
const NUM_THREADS_FOR_CONCURRENCY_TESTS: i32 = 10;
// Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystemTest.java:58 InMemoryFileSystemTest.TEST_FILE_DATA
const TEST_FILE_DATA: &str = "data";

/// `getFreshFileSystem`: Java passes `BlazeClock.instance()`, the wall clock by default; the
/// default constructor's clock is that wall clock. `FileSystemTest` runs each test once per
/// hash function (`getPossibleHashFunctions`); these tests read no digest, so they run once, with
/// SHA-256.
// Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystemTest.java:50 InMemoryFileSystemTest.getFreshFileSystem
fn test_fs() -> FileSystemRef {
    Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256))
}

/// Writes the given data to the given file.
// Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystemTest.java:63 InMemoryFileSystemTest.writeToFile
fn write_to_file(path: &Path, data: &str) {
    let mut out = path.get_output_stream().unwrap();
    out.write_all(data.as_bytes()).unwrap();
}

/// The lines of a file as `BufferedReader.readLine` returns them, the file being short.
fn read_lines(path: &Path) -> Vec<String> {
    let mut content = String::new();
    path.get_input_stream()
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    content.lines().map(str::to_owned).collect()
}

/// Runs `runnable` on `NUM_THREADS_FOR_CONCURRENCY_TESTS` threads and joins them, failing if
/// one fails (`TestThread.joinAndAssertState(0)`).
fn run_on_threads(runnable: impl Fn() + Send + Sync + 'static) {
    let runnable = Arc::new(runnable);
    let threads: Vec<_> = (0..NUM_THREADS_FOR_CONCURRENCY_TESTS)
        .map(|_| {
            let runnable = runnable.clone();
            std::thread::spawn(move || runnable())
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
}

/// A random name, as Java's `"/" + UUID.randomUUID()` is: only its uniqueness matters.
fn unique_absolute_name(tag: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("/{tag}-{}-{nanos}", std::process::id())
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystemTest.java:70 InMemoryFileSystemTest.testPermissions
#[test]
fn test_permissions() {
    let test_fs = test_fs();
    let file = test_fs.get_path("/file");
    // FileSystemUtils.createEmptyFile
    drop(file.get_output_stream().unwrap());
    for bits in 0..=0o777u32 {
        let msg = format!("for permissions 0{bits:o}");
        file.chmod(bits).unwrap();
        assert_eq!(file.stat().unwrap().get_permissions(), bits, "{msg}");
        assert_eq!(file.is_readable().unwrap(), (bits & 0o400) != 0, "{msg}");
        assert_eq!(file.is_writable().unwrap(), (bits & 0o200) != 0, "{msg}");
        assert_eq!(file.is_executable().unwrap(), (bits & 0o100) != 0, "{msg}");
    }
}

/// Tests concurrent creation of a substantial tree hierarchy including files, directories,
/// symlinks, file contents, and permissions.
// Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystemTest.java:88 InMemoryFileSystemTest.testConcurrentTreeConstruction
#[test]
fn test_concurrent_tree_construction() {
    let test_fs = test_fs();
    let n = 10000;
    let base_selector = Arc::new(AtomicI32::new(0));

    // 1) Define the intended path structure.
    let path_creator = {
        let (test_fs, base_selector) = (test_fs.clone(), base_selector.clone());
        move || {
            let base = test_fs.get_path(&format!(
                "/base{}",
                base_selector.fetch_add(1, Ordering::SeqCst)
            ));
            base.create_directory().unwrap();

            for i in 0..n {
                let subdir1 = base.get_relative_str(&format!("subdir1_{i}"));
                subdir1.create_directory().unwrap();
                let subdir2 = base.get_relative_str(&format!("subdir2_{i}"));
                subdir2.create_directory().unwrap();

                let file = base.get_relative_str(&format!("somefile{i}"));
                write_to_file(&file, TEST_FILE_DATA);

                subdir1.set_readable(true).unwrap();
                subdir2.set_readable(false).unwrap();
                file.set_readable(true).unwrap();

                subdir1.set_writable(false).unwrap();
                subdir2.set_writable(true).unwrap();
                file.set_writable(false).unwrap();

                subdir1.set_executable(false).unwrap();
                subdir2.set_executable(true).unwrap();
                file.set_executable(false).unwrap();

                subdir1.set_last_modified_time(100).unwrap();
                subdir2.set_last_modified_time(200).unwrap();
                file.set_last_modified_time(300).unwrap();

                let symlink = base.get_relative_str(&format!("symlink{i}"));
                symlink.create_symbolic_link(&file).unwrap();
            }
        }
    };

    // 2) Construct the tree.
    run_on_threads(path_creator);

    // 3) Define the validation logic.
    let path_validator = {
        let (test_fs, base_selector) = (test_fs.clone(), base_selector.clone());
        move || {
            let base = test_fs.get_path(&format!(
                "/base{}",
                base_selector.fetch_add(1, Ordering::SeqCst)
            ));
            assert!(base.exists());
            assert!(!base.get_relative_str("notreal").exists());

            for i in 0..n {
                let subdir1 = base.get_relative_str(&format!("subdir1_{i}"));
                assert!(subdir1.exists());
                assert!(subdir1.is_directory());
                assert!(subdir1.is_readable().unwrap());
                assert!(!subdir1.is_writable().unwrap());
                assert!(!subdir1.is_executable().unwrap());
                assert_eq!(subdir1.get_last_modified_time().unwrap(), 100);

                let subdir2 = base.get_relative_str(&format!("subdir2_{i}"));
                assert!(subdir2.exists());
                assert!(subdir2.is_directory());
                assert!(!subdir2.is_readable().unwrap());
                assert!(subdir2.is_writable().unwrap());
                assert!(subdir2.is_executable().unwrap());
                assert_eq!(subdir2.get_last_modified_time().unwrap(), 200);

                let file = base.get_relative_str(&format!("somefile{i}"));
                assert!(file.exists());
                assert!(file.is_file());
                assert!(file.is_readable().unwrap());
                assert!(!file.is_writable().unwrap());
                assert!(!file.is_executable().unwrap());
                assert_eq!(file.get_last_modified_time().unwrap(), 300);
                assert_eq!(read_lines(&file), vec![TEST_FILE_DATA.to_owned()]);

                let symlink = base.get_relative_str(&format!("symlink{i}"));
                assert!(symlink.exists());
                assert!(symlink.is_symbolic_link());
                assert_eq!(&symlink.read_symbolic_link().unwrap(), file.as_fragment());
            }
        }
    };

    // 4) Validate the results.
    base_selector.store(0, Ordering::SeqCst);
    run_on_threads(path_validator);
}

/// Tests concurrent creation of many files, all within the same directory.
// Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystemTest.java:202 InMemoryFileSystemTest.testConcurrentDirectoryConstruction
#[test]
fn test_concurrent_directory_construction() {
    let test_fs = test_fs();
    let n = 10000;
    let base_selector = Arc::new(AtomicI32::new(0));

    // 1) Define the intended path structure.
    let path_creator = {
        let (test_fs, base_selector) = (test_fs.clone(), base_selector.clone());
        move || {
            let thread_id = base_selector.fetch_add(1, Ordering::SeqCst);
            let base = test_fs.get_path("/common_dir");
            base.create_directory().unwrap();

            for i in 0..n {
                let file = base.get_relative_str(&format!("somefile_{thread_id}_{i}"));
                write_to_file(&file, TEST_FILE_DATA);
                file.set_readable(i % 2 == 0).unwrap();
                file.set_writable(i % 3 == 0).unwrap();
                file.set_executable(i % 4 == 0).unwrap();
                file.set_last_modified_time(i).unwrap();
                let symlink = base.get_relative_str(&format!("symlink_{thread_id}_{i}"));
                symlink.create_symbolic_link(&file).unwrap();
            }
        }
    };

    // 2) Create the files.
    run_on_threads(path_creator);

    // 3) Define the validation logic.
    let path_validator = {
        let (test_fs, base_selector) = (test_fs.clone(), base_selector.clone());
        move || {
            let thread_id = base_selector.fetch_add(1, Ordering::SeqCst);
            let base = test_fs.get_path("/common_dir");
            assert!(base.exists());

            for i in 0..n {
                let file = base.get_relative_str(&format!("somefile_{thread_id}_{i}"));
                assert!(file.exists());
                assert!(file.is_file());
                assert_eq!(file.is_readable().unwrap(), i % 2 == 0);
                assert_eq!(file.is_writable().unwrap(), i % 3 == 0);
                assert_eq!(file.is_executable().unwrap(), i % 4 == 0);
                assert_eq!(file.get_last_modified_time().unwrap(), i);
                if file.is_readable().unwrap() {
                    assert_eq!(read_lines(&file), vec![TEST_FILE_DATA.to_owned()]);
                }

                let symlink = base.get_relative_str(&format!("symlink_{thread_id}_{i}"));
                assert!(symlink.exists());
                assert!(symlink.is_symbolic_link());
                assert_eq!(&symlink.read_symbolic_link().unwrap(), file.as_fragment());
            }
        }
    };

    // 4) Validate the results.
    base_selector.store(0, Ordering::SeqCst);
    run_on_threads(path_validator);
}

/// Tests concurrent file deletion.
// Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystemTest.java:285 InMemoryFileSystemTest.testConcurrentDeletion
#[test]
fn test_concurrent_deletion() {
    let test_fs = test_fs();
    let n = 10000;
    let base_selector = Arc::new(AtomicI32::new(0));

    let base = test_fs.get_path("/base");
    base.create_directory().unwrap();

    // 1) Create a bunch of files.
    for i in 0..n {
        write_to_file(&base.get_relative_str(&format!("file{i}")), TEST_FILE_DATA);
    }

    // 2) Define our deletion strategy.
    let file_deleter = {
        let (base, base_selector) = (base.clone(), base_selector.clone());
        move || {
            for _ in 0..n / NUM_THREADS_FOR_CONCURRENCY_TESTS {
                let which_file = base_selector.fetch_add(1, Ordering::SeqCst);
                let file = base.get_relative_str(&format!("file{which_file}"));
                if which_file % 25 != 0 {
                    assert!(file.delete().unwrap());
                } else {
                    // Throw another concurrent access point into the mix.
                    file.set_executable(which_file % 2 == 0).unwrap();
                }
                assert!(
                    !base
                        .get_relative_str(&format!("doesnotexist{which_file}"))
                        .delete()
                        .unwrap()
                );
            }
        }
    };

    // 3) Delete some files.
    run_on_threads(file_deleter);

    // 4) Check the results.
    for i in 0..n {
        let file = base.get_relative_str(&format!("file{i}"));
        if i % 25 != 0 {
            assert!(!file.exists());
        } else {
            assert!(file.exists());
            assert_eq!(file.is_executable().unwrap(), i % 2 == 0);
        }
    }
}

/// Tests concurrent file renaming.
// Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystemTest.java:341 InMemoryFileSystemTest.testConcurrentRenaming
#[test]
fn test_concurrent_renaming() {
    let test_fs = test_fs();
    let n = 10000;
    let base_selector = Arc::new(AtomicI32::new(0));

    let base = test_fs.get_path("/base");
    base.create_directory().unwrap();

    // 1) Create a bunch of files.
    for i in 0..n {
        write_to_file(&base.get_relative_str(&format!("file{i}")), TEST_FILE_DATA);
    }

    // 2) Define our renaming strategy.
    let file_deleter = {
        let (base, base_selector) = (base.clone(), base_selector.clone());
        move || {
            for _ in 0..n / NUM_THREADS_FOR_CONCURRENCY_TESTS {
                let which_file = base_selector.fetch_add(1, Ordering::SeqCst);
                let file = base.get_relative_str(&format!("file{which_file}"));
                if which_file % 25 != 0 {
                    let new_name = base.get_relative_str(&format!("newname{which_file}"));
                    file.rename_to(&new_name).unwrap();
                } else {
                    // Throw another concurrent access point into the mix.
                    file.set_executable(which_file % 2 == 0).unwrap();
                }
                assert!(
                    !base
                        .get_relative_str(&format!("doesnotexist{which_file}"))
                        .delete()
                        .unwrap()
                );
            }
        }
    };

    // 3) Rename some files.
    run_on_threads(file_deleter);

    // 4) Check the results.
    for i in 0..n {
        let file = base.get_relative_str(&format!("file{i}"));
        if i % 25 != 0 {
            assert!(!file.exists());
            assert!(base.get_relative_str(&format!("newname{i}")).exists());
        } else {
            assert!(file.exists());
            assert_eq!(file.is_executable().unwrap(), i % 2 == 0);
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystemTest.java:396 InMemoryFileSystemTest.testEloop
#[test]
fn test_eloop() {
    let test_fs = test_fs();
    // The test assumes that aName and bName is not a prefix of the workingDir.
    let a_name = unique_absolute_name("a");
    let b_name = unique_absolute_name("b");

    let a = test_fs.get_path(&a_name);
    let b = test_fs.get_path(&b_name);
    a.create_symbolic_link_to_fragment(&PathFragment::create(&b_name))
        .unwrap();
    b.create_symbolic_link_to_fragment(&PathFragment::create(&a_name))
        .unwrap();
    let e = a.stat().unwrap_err();
    assert!(FileSymlinkLoopException::is(&e));
    assert_eq!(
        e.to_string(),
        format!("{a_name} (Too many levels of symbolic links)")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystemTest.java:410 InMemoryFileSystemTest.testEloopSelf
#[test]
fn test_eloop_self() {
    let test_fs = test_fs();
    // The test assumes that aName is not a prefix of the workingDir.
    let a_name = unique_absolute_name("a");

    let a = test_fs.get_path(&a_name);
    a.create_symbolic_link_to_fragment(&PathFragment::create(&a_name))
        .unwrap();
    let e = a.stat().unwrap_err();
    assert!(FileSymlinkLoopException::is(&e));
    assert_eq!(
        e.to_string(),
        format!("{a_name} (Too many levels of symbolic links)")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystemTest.java:421 InMemoryFileSystemTest.getxattr_symlink_returnsNull
#[test]
fn getxattr_symlink_returns_null() {
    let test_fs = test_fs();
    let dir = test_fs.get_path("/any/dir");
    dir.create_directory_and_parents().unwrap();
    // FileSystemUtils.writeContentAsLatin1(dir.getRelative("file.txt"), "contents")
    dir.get_relative_str("file.txt")
        .get_output_stream()
        .unwrap()
        .write_all(b"contents")
        .unwrap();
    let symlink = dir.get_relative_str("link");
    symlink
        .create_symbolic_link_to_fragment(&PathFragment::create("file.txt"))
        .unwrap();

    assert_eq!(symlink.getxattr("some.xattr").unwrap(), None);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystemTest.java:432 InMemoryFileSystemTest.testLargeFile
#[test]
fn test_large_file() {
    let test_fs = test_fs();
    let file = test_fs.get_path("/file");

    let large_str = "abcdefghijklmnopqrstuvwxyz".repeat(1000000);
    // FileSystemUtils.writeContent(file, UTF_8, largeStr)
    file.get_output_stream()
        .unwrap()
        .write_all(large_str.as_bytes())
        .unwrap();
    // FileSystemUtils.readContent(file, UTF_8)
    let mut content = Vec::new();
    file.get_input_stream()
        .unwrap()
        .read_to_end(&mut content)
        .unwrap();
    assert!(content == large_str.as_bytes());
}
