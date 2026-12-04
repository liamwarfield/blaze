//! The `deleteTree` and `deleteTreesBelow` tests of `FileSystemTest.java`, run on
//! `UnixFileSystem` (whose `deleteTreesBelow` is the native `DeleteTreesBelow`).
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};

use blaze_vfs::{DigestHashFunction, FileSystemExt, FileSystemRef, Path, Symlinks, UnixFileSystem};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// `FileSystemTest`'s working directory: a fresh directory under Cargo's test temp dir.
struct Fixture {
    work: Path,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let fs: FileSystemRef = UnixFileSystem::create(DigestHashFunction::Sha256);
        let work = fs
            .get_path(env!("CARGO_TARGET_TMPDIR"))
            .get_relative_str(&format!(
                "file_system_delete_tree_{}_{}_{}",
                std::process::id(),
                name,
                COUNTER.fetch_add(1, Ordering::SeqCst)
            ));
        let _ = work.delete_tree();
        work.create_directory_and_parents().expect("mkdir");
        Fixture { work }
    }

    /// `absolutize(relative)`.
    fn absolutize(&self, relative: &str) -> Path {
        self.work.get_relative_str(relative)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = make_tree_readable(&self.work);
        let _ = self.work.delete_tree();
    }
}

/// `FileSystemUtils.createEmptyFile`.
fn create_empty_file(p: &Path) {
    drop(p.get_output_stream().expect("create"));
}

// Java: FileSystemTest.makeTreeReadable
fn make_tree_readable(path: &Path) -> std::io::Result<()> {
    if path.is_directory_with(Symlinks::Nofollow) {
        path.set_readable(true)?;
        path.set_executable(true)?;
        for entry in path.get_directory_entries()? {
            make_tree_readable(&entry)?;
        }
    } else {
        path.set_readable(true)?;
    }
    Ok(())
}

/// `FileSystemUtils.traverseTree(topDir, unused -> true)`: every path below `dir`.
fn traverse_tree(dir: &Path) -> Vec<Path> {
    let mut out = Vec::new();
    for entry in dir.get_directory_entries().expect("readdir") {
        if entry.is_directory_with(Symlinks::Nofollow) {
            out.extend(traverse_tree(&entry));
        }
        out.push(entry);
    }
    out
}

// Java: FileSystemTest.testDeleteTreeDeletesNonEmptyDirectory
#[test]
fn test_delete_tree_deletes_non_empty_directory() {
    let f = Fixture::new("nonempty");
    let top_dir = f.absolutize("top-dir");
    let file1 = f.absolutize("top-dir/file-1");
    let file2 = f.absolutize("top-dir/file-2");
    let a_dir = f.absolutize("top-dir/a-dir");
    let file3 = f.absolutize("top-dir/a-dir/file-3");
    let file4 = f.absolutize("file-4");

    top_dir.create_directory().unwrap();
    create_empty_file(&file1);
    create_empty_file(&file2);
    a_dir.create_directory().unwrap();
    create_empty_file(&file3);
    create_empty_file(&file4);

    top_dir.delete_tree().unwrap();
    assert!(file4.exists());
    assert!(!top_dir.exists());
    assert!(!file1.exists());
    assert!(!file2.exists());
    assert!(!a_dir.exists());
    assert!(!file3.exists());
}

// Java: FileSystemTest.testDeleteTreeDeletesFile
#[test]
fn test_delete_tree_deletes_file() {
    let f = Fixture::new("file");
    let file = f.absolutize("file");
    create_empty_file(&file);

    file.delete_tree().unwrap();
    assert!(!file.exists());
}

#[derive(Clone, Copy)]
enum DeleteFunc {
    DeleteTree,
    DeleteTreesBelow,
}

/// The tree of the `doTestDelete...Directories` helpers, with `restrict` applied to `a-dir`,
/// `b-dir` and `top-dir` in that order, then deleted with `delete_func`.
fn do_test_delete_restricted_directories(name: &str, delete_func: DeleteFunc, restrict: fn(&Path)) {
    let f = Fixture::new(name);
    let top_dir = f.absolutize("top-dir");
    let a_dir = f.absolutize("top-dir/a-dir");
    let file1 = f.absolutize("top-dir/a-dir/file1");
    let file2 = f.absolutize("top-dir/a-dir/file2");
    let b_dir = f.absolutize("top-dir/b-dir");
    let file3 = f.absolutize("top-dir/b-dir/file3");

    top_dir.create_directory().unwrap();
    a_dir.create_directory().unwrap();
    create_empty_file(&file1);
    create_empty_file(&file2);
    b_dir.create_directory().unwrap();
    create_empty_file(&file3);

    restrict(&a_dir);
    restrict(&b_dir);
    restrict(&top_dir);

    match delete_func {
        DeleteFunc::DeleteTree => {
            top_dir.delete_tree().unwrap();
            assert!(!top_dir.exists());
        }
        DeleteFunc::DeleteTreesBelow => {
            top_dir.delete_trees_below().unwrap();
            make_tree_readable(&top_dir).unwrap();
            assert!(top_dir.exists());
            assert!(traverse_tree(&top_dir).is_empty());
        }
    }
}

fn unreadable(p: &Path) {
    p.set_readable(false).unwrap();
}

fn unwritable(p: &Path) {
    p.set_writable(false).unwrap();
}

fn unexecutable(p: &Path) {
    p.set_executable(false).unwrap();
}

fn unreadable_unexecutable(p: &Path) {
    p.set_readable(false).unwrap();
    p.set_executable(false).unwrap();
}

// Java: FileSystemTest.testDeleteTreeDeletesUnreadableDirectories
#[test]
fn test_delete_tree_deletes_unreadable_directories() {
    do_test_delete_restricted_directories("t_unread", DeleteFunc::DeleteTree, unreadable);
}

// Java: FileSystemTest.testDeleteTreesBelowDeletesUnreadableDirectories
#[test]
fn test_delete_trees_below_deletes_unreadable_directories() {
    do_test_delete_restricted_directories("b_unread", DeleteFunc::DeleteTreesBelow, unreadable);
}

// Java: FileSystemTest.testDeleteTreeDeletesUnwritableDirectories
#[test]
fn test_delete_tree_deletes_unwritable_directories() {
    do_test_delete_restricted_directories("t_unwrite", DeleteFunc::DeleteTree, unwritable);
}

// Java: FileSystemTest.testDeleteTreesBelowDeletesUnwritableDirectories
#[test]
fn test_delete_trees_below_deletes_unwritable_directories() {
    do_test_delete_restricted_directories("b_unwrite", DeleteFunc::DeleteTreesBelow, unwritable);
}

// Java: FileSystemTest.testDeleteTreeDeletesReadableUnexecutableDirectories
#[test]
fn test_delete_tree_deletes_readable_unexecutable_directories() {
    do_test_delete_restricted_directories("t_unexec", DeleteFunc::DeleteTree, unexecutable);
}

// Java: FileSystemTest.testDeleteTreesBelowDeletesReadableUnexecutableDirectories
#[test]
fn test_delete_trees_below_deletes_readable_unexecutable_directories() {
    do_test_delete_restricted_directories("b_unexec", DeleteFunc::DeleteTreesBelow, unexecutable);
}

// Java: FileSystemTest.testDeleteTreeDeletesUnreadableUnexecutableDirectories
#[test]
fn test_delete_tree_deletes_unreadable_unexecutable_directories() {
    do_test_delete_restricted_directories(
        "t_unreadexec",
        DeleteFunc::DeleteTree,
        unreadable_unexecutable,
    );
}

// Java: FileSystemTest.testDeleteTreesBelowDeletesUnreadableUnexecutableDirectories
#[test]
fn test_delete_trees_below_deletes_unreadable_unexecutable_directories() {
    do_test_delete_restricted_directories(
        "b_unreadexec",
        DeleteFunc::DeleteTreesBelow,
        unreadable_unexecutable,
    );
}

// Java: FileSystemTest.testDeleteTreeDoesNotFollowInnerLinks
#[test]
fn test_delete_tree_does_not_follow_inner_links() {
    let f = Fixture::new("innerlink");
    let top_dir = f.absolutize("top-dir");
    let file = f.absolutize("file");
    let outbound_link = f.absolutize("top-dir/outbound-link");

    top_dir.create_directory().unwrap();
    create_empty_file(&file);
    outbound_link.create_symbolic_link(&file).unwrap();

    top_dir.delete_tree().unwrap();
    assert!(file.exists());
    assert!(!top_dir.exists());
}

// Java: FileSystemTest.testDeleteTreeDoesNotFollowTopLink
#[test]
fn test_delete_tree_does_not_follow_top_link() {
    let f = Fixture::new("toplink");
    let top_dir = f.absolutize("top-dir");
    let file = f.absolutize("file");

    create_empty_file(&file);
    top_dir.create_symbolic_link(&file).unwrap();

    top_dir.delete_tree().unwrap();
    assert!(file.exists());
    assert!(!top_dir.exists());
}

// Java: FileSystemTest.testDeleteTreesBelowDeletesContentsOnly
#[test]
fn test_delete_trees_below_deletes_contents_only() {
    let f = Fixture::new("contents");
    let top_dir = f.absolutize("top-dir");
    let file = f.absolutize("top-dir/file");
    let subdir = f.absolutize("top-dir/subdir");

    top_dir.create_directory().unwrap();
    create_empty_file(&file);
    subdir.create_directory().unwrap();

    top_dir.delete_trees_below().unwrap();
    assert!(top_dir.exists());
    assert!(!file.exists());
    assert!(!subdir.exists());
}

// Java: FileSystemTest.testDeleteTreesBelowIgnoresMissingTopDir
#[test]
fn test_delete_trees_below_ignores_missing_top_dir() {
    let f = Fixture::new("missingtop");
    let top_dir = f.absolutize("top-dir");

    assert!(!top_dir.exists());
    top_dir.delete_trees_below().unwrap(); // Expect no exception.
    assert!(!top_dir.exists());
}

// Java: FileSystemTest.testDeleteTreesBelowIgnoresNonDirectories
#[test]
fn test_delete_trees_below_ignores_non_directories() {
    let f = Fixture::new("nondir");
    let top_file = f.absolutize("top-file");

    create_empty_file(&top_file);

    assert!(top_file.exists());
    top_file.delete_trees_below().unwrap(); // Expect no exception.
    assert!(top_file.exists());
}

/// Executes `deleteTreesBelow` on `top_dir` and tries to race its execution by deleting
/// `file_to_delete` concurrently.
// Java: FileSystemTest.deleteTreesBelowRaceTest
fn delete_trees_below_race_test(top_dir: &Path, file_to_delete: &Path) {
    let latch = Arc::new(Barrier::new(2));
    let won_race = Arc::new(AtomicBool::new(false));
    let t = {
        let (latch, won_race, file_to_delete) =
            (latch.clone(), won_race.clone(), file_to_delete.clone());
        std::thread::spawn(move || {
            latch.wait();
            if let Ok(deleted) = file_to_delete.delete() {
                let _ =
                    won_race.compare_exchange(false, deleted, Ordering::SeqCst, Ordering::SeqCst);
            }
        })
    };
    latch.wait();
    let result = top_dir.delete_trees_below();
    t.join().unwrap();
    match result {
        Ok(()) => {
            if !won_race.load(Ordering::SeqCst) {
                assert!(top_dir.exists());
            }
        }
        Err(e) => {
            if won_race.load(Ordering::SeqCst) {
                assert!(e.to_string().contains(&file_to_delete.to_string()), "{e}");
                assert!(e.to_string().contains("No such file"), "{e}");
            } else {
                panic!("{e}");
            }
        }
    }
}

// Java: FileSystemTest.testDeleteTreesBelowFailsGracefullyIfTreeGoesMissing
#[test]
fn test_delete_trees_below_fails_gracefully_if_tree_goes_missing() {
    let f = Fixture::new("racetree");
    let top_dir = f.absolutize("maybe-missing-dir");
    for _ in 0..1000 {
        top_dir.create_directory().unwrap();
        delete_trees_below_race_test(&top_dir, &top_dir);
    }
}

// Java: FileSystemTest.testDeleteTreesBelowFailsGracefullyIfContentsGoMissing
#[test]
fn test_delete_trees_below_fails_gracefully_if_contents_go_missing() {
    let f = Fixture::new("racecontents");
    let top_dir = f.absolutize("top-dir");
    let file = f.absolutize("top-dir/maybe-missing-file");
    for _ in 0..1000 {
        top_dir.create_directory().unwrap();
        create_empty_file(&file);
        delete_trees_below_race_test(&top_dir, &file);
    }
}
