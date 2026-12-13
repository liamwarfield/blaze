//! The test methods of `FileSystemTest`, in Java order.

use std::io::{Read, Write};

use blaze_util::string_encoding::unicode_to_internal;
use blaze_vfs::{
    Dirent, DirentType, FileSystemExt, NOW_SENTINEL_TIME, Path, PathFragment, SeekableByteChannel,
    Symlinks,
};

use super::{
    FsTest, assert_contains_exactly, assert_file_access_exception, assert_file_not_found,
    assert_illegal_argument, assert_io_error, create_empty_file, read_content,
    read_content_as_latin1, touch_file, traverse_tree, write_content, write_content_as_latin1,
};

// Here the tests begin.

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:249 FileSystemTest.testIsFileForNonexistingPath
pub fn test_is_file_for_nonexisting_path(t: &FsTest) {
    let non_existing_path = t.test_fs.get_path("/something/strange");
    assert!(!non_existing_path.is_file());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:255 FileSystemTest.testIsDirectoryForNonexistingPath
pub fn test_is_directory_for_nonexisting_path(t: &FsTest) {
    let non_existing_path = t.test_fs.get_path("/something/strange");
    assert!(!non_existing_path.is_directory());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:261 FileSystemTest.testIsLinkForNonexistingPath
pub fn test_is_link_for_nonexisting_path(t: &FsTest) {
    let non_existing_path = t.test_fs.get_path("/something/strange");
    assert!(!non_existing_path.is_symbolic_link());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:267 FileSystemTest.testExistsForNonexistingPath
pub fn test_exists_for_nonexisting_path(t: &FsTest) {
    let non_existing_path = t.test_fs.get_path("/something/strange");
    assert!(!non_existing_path.exists());
    assert!(
        non_existing_path
            .stat_if_found(Symlinks::Follow)
            .unwrap()
            .is_none()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:274 FileSystemTest.testBadPermissionsThrowsExceptionOnStatIfFound
pub fn test_bad_permissions_throws_exception_on_stat_if_found(t: &FsTest) {
    let inaccessible = t.absolutize("inaccessible");
    inaccessible.create_directory().unwrap();
    let child = inaccessible.get_child("child");
    create_empty_file(&child).unwrap();
    inaccessible.set_executable(false).unwrap();
    assert!(!child.exists());
    assert_io_error(child.stat_if_found(Symlinks::Follow));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:285 FileSystemTest.testStatIfFoundReturnsNullForChildOfNonDir
pub fn test_stat_if_found_returns_null_for_child_of_non_dir(t: &FsTest) {
    let foo = t.absolutize("foo");
    foo.create_directory().unwrap();
    let non_dir = foo.get_relative_str("bar");
    create_empty_file(&non_dir).unwrap();
    assert!(
        non_dir
            .get_relative_str("file")
            .stat_if_found(Symlinks::Follow)
            .unwrap()
            .is_none()
    );
}

// The following tests check the handling of the current working directory.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:295 FileSystemTest.testCreatePathRelativeToWorkingDirectory
pub fn test_create_path_relative_to_working_directory(t: &FsTest) {
    let relative_created_path = t.absolutize("some-file");
    let expected_result = t
        .working_dir
        .get_relative(&PathFragment::create("some-file"));

    assert_eq!(relative_created_path, expected_result);
}

// The following tests check the handling of the root directory
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:304 FileSystemTest.testRootIsDirectory
pub fn test_root_is_directory(t: &FsTest) {
    let root_path = t.test_fs.get_path("/");
    assert!(root_path.is_directory());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:310 FileSystemTest.testRootHasNoParent
pub fn test_root_has_no_parent(t: &FsTest) {
    let root_path = t.test_fs.get_path("/");
    assert!(root_path.get_parent_directory().is_none());
}

// The following functions test the creation of files/links/directories.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:317 FileSystemTest.testFileExists
pub fn test_file_exists(t: &FsTest) {
    let some_file = t.absolutize("some-file");
    create_empty_file(&some_file).unwrap();
    assert!(some_file.exists());
    assert!(some_file.stat_if_found(Symlinks::Follow).unwrap().is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:325 FileSystemTest.testFileIsFile
pub fn test_file_is_file(t: &FsTest) {
    let some_file = t.absolutize("some-file");
    create_empty_file(&some_file).unwrap();
    assert!(some_file.is_file());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:332 FileSystemTest.testFileIsNotDirectory
pub fn test_file_is_not_directory(t: &FsTest) {
    let some_file = t.absolutize("some-file");
    create_empty_file(&some_file).unwrap();
    assert!(!some_file.is_directory());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:339 FileSystemTest.testFileIsNotSymbolicLink
pub fn test_file_is_not_symbolic_link(t: &FsTest) {
    let some_file = t.absolutize("some-file");
    create_empty_file(&some_file).unwrap();
    assert!(!some_file.is_symbolic_link());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:346 FileSystemTest.testDirectoryExists
pub fn test_directory_exists(t: &FsTest) {
    let some_directory = t.absolutize("some-dir");
    some_directory.create_directory().unwrap();
    assert!(some_directory.exists());
    assert!(
        some_directory
            .stat_if_found(Symlinks::Follow)
            .unwrap()
            .is_some()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:354 FileSystemTest.testDirectoryIsDirectory
pub fn test_directory_is_directory(t: &FsTest) {
    let some_directory = t.absolutize("some-dir");
    some_directory.create_directory().unwrap();
    assert!(some_directory.is_directory());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:361 FileSystemTest.testDirectoryIsNotFile
pub fn test_directory_is_not_file(t: &FsTest) {
    let some_directory = t.absolutize("some-dir");
    some_directory.create_directory().unwrap();
    assert!(!some_directory.is_file());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:368 FileSystemTest.testDirectoryIsNotSymbolicLink
pub fn test_directory_is_not_symbolic_link(t: &FsTest) {
    let some_directory = t.absolutize("some-dir");
    some_directory.create_directory().unwrap();
    assert!(!some_directory.is_symbolic_link());
}

fn supports_symlinks(t: &FsTest, path: &Path) -> bool {
    t.test_fs
        .supports_symbolic_links_natively(path.as_fragment())
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:375 FileSystemTest.testSymbolicFileLinkExists
pub fn test_symbolic_file_link_exists(t: &FsTest) {
    let some_link = t.absolutize("some-link");
    if supports_symlinks(t, &some_link) {
        some_link.create_symbolic_link(&t.x_file).unwrap();
        assert!(some_link.exists());
        assert!(some_link.stat_if_found(Symlinks::Follow).unwrap().is_some());
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:385 FileSystemTest.testSymbolicFileLinkIsSymbolicLink
pub fn test_symbolic_file_link_is_symbolic_link(t: &FsTest) {
    let some_link = t.absolutize("some-link");
    if supports_symlinks(t, &some_link) {
        some_link.create_symbolic_link(&t.x_file).unwrap();
        assert!(some_link.is_symbolic_link());
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:394 FileSystemTest.testSymbolicFileLinkIsFile
pub fn test_symbolic_file_link_is_file(t: &FsTest) {
    let some_link = t.absolutize("some-link");
    if supports_symlinks(t, &some_link) {
        some_link.create_symbolic_link(&t.x_file).unwrap();
        assert!(some_link.is_file());
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:403 FileSystemTest.testSymbolicFileLinkIsNotDirectory
pub fn test_symbolic_file_link_is_not_directory(t: &FsTest) {
    let some_link = t.absolutize("some-link");
    if supports_symlinks(t, &some_link) {
        some_link.create_symbolic_link(&t.x_file).unwrap();
        assert!(!some_link.is_directory());
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:412 FileSystemTest.testSymbolicDirLinkExists
pub fn test_symbolic_dir_link_exists(t: &FsTest) {
    let some_link = t.absolutize("some-link");
    if supports_symlinks(t, &some_link) {
        some_link
            .create_symbolic_link(&t.x_empty_directory)
            .unwrap();
        assert!(some_link.exists());
        assert!(some_link.stat_if_found(Symlinks::Follow).unwrap().is_some());
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:422 FileSystemTest.testSymbolicDirLinkIsSymbolicLink
pub fn test_symbolic_dir_link_is_symbolic_link(t: &FsTest) {
    let some_link = t.absolutize("some-link");
    if supports_symlinks(t, &some_link) {
        some_link
            .create_symbolic_link(&t.x_empty_directory)
            .unwrap();
        assert!(some_link.is_symbolic_link());
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:431 FileSystemTest.testSymbolicDirLinkIsDirectory
pub fn test_symbolic_dir_link_is_directory(t: &FsTest) {
    let some_link = t.absolutize("some-link");
    if supports_symlinks(t, &some_link) {
        some_link
            .create_symbolic_link(&t.x_empty_directory)
            .unwrap();
        assert!(some_link.is_directory());
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:440 FileSystemTest.testSymbolicDirLinkIsNotFile
pub fn test_symbolic_dir_link_is_not_file(t: &FsTest) {
    let some_link = t.absolutize("some-link");
    if supports_symlinks(t, &some_link) {
        some_link
            .create_symbolic_link(&t.x_empty_directory)
            .unwrap();
        assert!(!some_link.is_file());
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:449 FileSystemTest.testChildOfNonDirectory
pub fn test_child_of_non_directory(t: &FsTest) {
    let some_path = t.absolutize("file-name");
    create_empty_file(&some_path).unwrap();
    let child_of_non_dir = some_path.get_child("child");
    assert!(!child_of_non_dir.exists());
    assert!(
        child_of_non_dir
            .stat_if_found(Symlinks::Follow)
            .unwrap()
            .is_none()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:458 FileSystemTest.testCreateDirectoryIsEmpty
pub fn test_create_directory_is_empty(t: &FsTest) {
    let new_path = t.x_empty_directory.get_child("new-dir");
    new_path.create_directory().unwrap();
    assert!(new_path.get_directory_entries().unwrap().is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:465 FileSystemTest.testCreateDirectoryIsOnlyChildInParent
pub fn test_create_directory_is_only_child_in_parent(t: &FsTest) {
    let new_path = t.x_empty_directory.get_child("new-dir");
    new_path.create_directory().unwrap();
    let parent = new_path.get_parent_directory().unwrap();
    assert_eq!(parent.get_directory_entries().unwrap().len(), 1);
    assert_contains_exactly(parent.get_directory_entries().unwrap(), &[&new_path]);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:473 FileSystemTest.testCreateDirectoryAndParents
pub fn test_create_directory_and_parents(t: &FsTest) {
    let new_path = t.absolutize("new-dir/sub/directory");
    new_path.create_directory_and_parents().unwrap();
    assert!(new_path.is_directory());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:480 FileSystemTest.testCreateDirectoryAndParentsCreatesEmptyDirectory
pub fn test_create_directory_and_parents_creates_empty_directory(t: &FsTest) {
    let new_path = t.absolutize("new-dir/sub/directory");
    new_path.create_directory_and_parents().unwrap();
    assert!(new_path.get_directory_entries().unwrap().is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:487 FileSystemTest.testCreateDirectoryAndParentsIsOnlyChildInParent
pub fn test_create_directory_and_parents_is_only_child_in_parent(t: &FsTest) {
    let new_path = t.absolutize("new-dir/sub/directory");
    new_path.create_directory_and_parents().unwrap();
    let parent = new_path.get_parent_directory().unwrap();
    assert_eq!(parent.get_directory_entries().unwrap().len(), 1);
    assert_contains_exactly(parent.get_directory_entries().unwrap(), &[&new_path]);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:495 FileSystemTest.testCreateDirectoryAndParentsWhenAlreadyExistsSucceeds
pub fn test_create_directory_and_parents_when_already_exists_succeeds(t: &FsTest) {
    let new_path = t.absolutize("new-dir");
    new_path.create_directory().unwrap();
    new_path.create_directory_and_parents().unwrap();
    assert!(new_path.is_directory());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:503 FileSystemTest.testCreateDirectoryAndParentsWhenAncestorIsFile
pub fn test_create_directory_and_parents_when_ancestor_is_file(t: &FsTest) {
    let path = t.absolutize("somewhere/deep/in");
    path.get_parent_directory()
        .unwrap()
        .create_directory_and_parents()
        .unwrap();
    create_empty_file(&path).unwrap();
    let the_hierarchy = path.get_child("the-hierarchy");
    assert_io_error(the_hierarchy.create_directory_and_parents());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:512 FileSystemTest.testCreateDirectoryAndParentsWhenSymlinkToDir
pub fn test_create_directory_and_parents_when_symlink_to_dir(t: &FsTest) {
    let somewhere_deep_in = t.absolutize("somewhere/deep/in");
    somewhere_deep_in.create_directory_and_parents().unwrap();
    let real_dir = t.absolutize("real/dir");
    real_dir.create_directory_and_parents().unwrap();
    assert!(real_dir.is_directory());
    let the_hierarchy = somewhere_deep_in.get_child("the-hierarchy");
    the_hierarchy.create_symbolic_link(&real_dir).unwrap();
    assert!(the_hierarchy.is_directory());
    the_hierarchy.create_directory_and_parents().unwrap();
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:525 FileSystemTest.testCreateDirectoryAndParentsWhenSymlinkEmbedded
pub fn test_create_directory_and_parents_when_symlink_embedded(t: &FsTest) {
    let somewhere_deep_in = t.absolutize("somewhere/deep/in");
    somewhere_deep_in.create_directory_and_parents().unwrap();
    let real_dir = t.absolutize("real/dir");
    real_dir.create_directory_and_parents().unwrap();
    let the = somewhere_deep_in.get_child("the");
    the.create_symbolic_link(&real_dir).unwrap();
    let the_hierarchy = somewhere_deep_in.get_child("hierarchy");
    the_hierarchy.create_directory_and_parents().unwrap();
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:537 FileSystemTest.testCreateDirectoryAtFileFails
pub fn test_create_directory_at_file_fails(t: &FsTest) {
    let new_path = t.absolutize("file");
    create_empty_file(&new_path).unwrap();
    assert_io_error(new_path.create_directory_and_parents());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:544 FileSystemTest.testCreateEmptyFileIsEmpty
pub fn test_create_empty_file_is_empty(t: &FsTest) {
    let new_path = t.x_empty_directory.get_child("new-file");
    create_empty_file(&new_path).unwrap();
    assert_eq!(new_path.get_file_size().unwrap(), 0);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:552 FileSystemTest.testCreateFileIsOnlyChildInParent
pub fn test_create_file_is_only_child_in_parent(t: &FsTest) {
    let new_path = t.x_empty_directory.get_child("new-file");
    create_empty_file(&new_path).unwrap();
    let parent = new_path.get_parent_directory().unwrap();
    assert_eq!(parent.get_directory_entries().unwrap().len(), 1);
    assert_contains_exactly(parent.get_directory_entries().unwrap(), &[&new_path]);
}

// The following functions test the behavior if errors occur during the
// creation of files/links/directories.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:562 FileSystemTest.testCreateDirectoryWhereDirectoryAlreadyExists
pub fn test_create_directory_where_directory_already_exists(t: &FsTest) {
    assert!(!t.x_empty_directory.create_directory().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:567 FileSystemTest.testCreateDirectoryWhereFileAlreadyExists
pub fn test_create_directory_where_file_already_exists(t: &FsTest) {
    let e = assert_io_error(t.x_file.create_directory());
    assert_eq!(e.to_string(), format!("{} (File exists)", t.x_file));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:573 FileSystemTest.testCannotCreateDirectoryWithoutExistingParent
pub fn test_cannot_create_directory_without_existing_parent(t: &FsTest) {
    let new_path = t.test_fs.get_path("/deep/new-dir");
    let e = assert_file_not_found(new_path.create_directory());
    assert!(
        e.to_string().ends_with(" (No such file or directory)"),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:581 FileSystemTest.testCannotCreateDirectoryWithReadOnlyParent
pub fn test_cannot_create_directory_with_read_only_parent(t: &FsTest) {
    t.x_empty_directory.set_writable(false).unwrap();
    let x_child_of_readonly_dir = t.x_empty_directory.get_child("x");
    let e = assert_io_error(x_child_of_readonly_dir.create_directory());
    assert!(
        e.to_string()
            .ends_with(&format!("{x_child_of_readonly_dir} (Permission denied)")),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:589 FileSystemTest.testCannotCreateFileWithoutExistingParent
pub fn test_cannot_create_file_without_existing_parent(t: &FsTest) {
    let new_path = t.test_fs.get_path("/non-existing-dir/new-file");
    let e = assert_file_not_found(create_empty_file(&new_path));
    assert!(
        e.to_string().ends_with(" (No such file or directory)"),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:597 FileSystemTest.testCannotCreateFileWithReadOnlyParent
pub fn test_cannot_create_file_with_read_only_parent(t: &FsTest) {
    t.x_empty_directory.set_writable(false).unwrap();
    let x_child_of_readonly_dir = t.x_empty_directory.get_child("x");
    let e = assert_io_error(create_empty_file(&x_child_of_readonly_dir));
    assert!(
        e.to_string()
            .ends_with(&format!("{x_child_of_readonly_dir} (Permission denied)")),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:606 FileSystemTest.testCannotCreateFileWithinFile
pub fn test_cannot_create_file_within_file(t: &FsTest) {
    let new_file_path = t.absolutize("some-file");
    create_empty_file(&new_file_path).unwrap();
    let wrong_path = t.absolutize("some-file/new-file");
    let e = assert_io_error(create_empty_file(&wrong_path));
    assert!(e.to_string().ends_with(" (Not a directory)"), "{e}");
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:616 FileSystemTest.testCannotCreateDirectoryWithinFile
pub fn test_cannot_create_directory_within_file(t: &FsTest) {
    let new_file_path = t.absolutize("some-file");
    create_empty_file(&new_file_path).unwrap();
    let wrong_path = t.absolutize("some-file/new-file");
    let e = assert_io_error(wrong_path.create_directory());
    assert!(e.to_string().ends_with(" (Not a directory)"), "{e}");
}

// Test directory contents
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:626 FileSystemTest.testCreateMultipleChildren
pub fn test_create_multiple_children(t: &FsTest) {
    let the_directory = t.absolutize("foo/");
    the_directory.create_directory().unwrap();
    let new_path1 = t.absolutize("foo/new-file-1");
    let new_path2 = t.absolutize("foo/new-file-2");
    let new_path3 = t.absolutize("foo/new-file-3");
    create_empty_file(&new_path1).unwrap();
    create_empty_file(&new_path2).unwrap();
    create_empty_file(&new_path3).unwrap();
    assert_contains_exactly(
        the_directory.get_directory_entries().unwrap(),
        &[&new_path1, &new_path2, &new_path3],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:641 FileSystemTest.testGetDirectoryEntriesThrowsExceptionWhenRunOnFile
pub fn test_get_directory_entries_throws_exception_when_run_on_file(t: &FsTest) {
    let ex = assert_io_error(t.x_file.get_directory_entries());
    if ex.kind() == std::io::ErrorKind::NotFound {
        panic!("The method should throw an object of class IOException.");
    }
    assert!(
        ex.to_string()
            .ends_with(&format!("{} (Not a directory)", t.x_file)),
        "{ex}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:650 FileSystemTest.testGetDirectoryEntriesThrowsExceptionForNonexistingPath
pub fn test_get_directory_entries_throws_exception_for_nonexisting_path(t: &FsTest) {
    let some_path = t.test_fs.get_path("/non-existing-path");
    let x = assert_io_error(some_path.get_directory_entries());
    assert!(
        x.to_string()
            .ends_with(&format!("{some_path} (No such file or directory)")),
        "{x}"
    );
}

// Test the removal of items
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:658 FileSystemTest.testDeleteDirectory
pub fn test_delete_directory(t: &FsTest) {
    assert!(t.x_empty_directory.delete().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:663 FileSystemTest.testDeleteDirectoryIsNotDirectory
pub fn test_delete_directory_is_not_directory(t: &FsTest) {
    t.x_empty_directory.delete().unwrap();
    assert!(!t.x_empty_directory.is_directory());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:669 FileSystemTest.testDeleteDirectoryParentSize
pub fn test_delete_directory_parent_size(t: &FsTest) {
    let parent_size = t.working_dir.get_directory_entries().unwrap().len();
    t.x_empty_directory.delete().unwrap();
    assert_eq!(
        parent_size - 1,
        t.working_dir.get_directory_entries().unwrap().len()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:676 FileSystemTest.testDeleteFile
pub fn test_delete_file(t: &FsTest) {
    assert!(t.x_file.delete().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:681 FileSystemTest.testDeleteFileIsNotFile
pub fn test_delete_file_is_not_file(t: &FsTest) {
    t.x_file.delete().unwrap();
    assert!(!t.x_empty_directory.is_file());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:687 FileSystemTest.testDeleteFileParentSize
pub fn test_delete_file_parent_size(t: &FsTest) {
    let parent_size = t.working_dir.get_directory_entries().unwrap().len();
    t.x_file.delete().unwrap();
    assert_eq!(
        parent_size - 1,
        t.working_dir.get_directory_entries().unwrap().len()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:694 FileSystemTest.testDeleteRemovesCorrectFile
pub fn test_delete_removes_correct_file(t: &FsTest) {
    let new_path1 = t.x_empty_directory.get_child("new-file-1");
    let new_path2 = t.x_empty_directory.get_child("new-file-2");
    let new_path3 = t.x_empty_directory.get_child("new-file-3");
    create_empty_file(&new_path1).unwrap();
    create_empty_file(&new_path2).unwrap();
    create_empty_file(&new_path3).unwrap();
    assert!(new_path2.delete().unwrap());
    assert_contains_exactly(
        t.x_empty_directory.get_directory_entries().unwrap(),
        &[&new_path1, &new_path3],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:708 FileSystemTest.testDeleteNonExistingDir
pub fn test_delete_non_existing_dir(t: &FsTest) {
    let path = t.x_empty_directory.get_relative_str("non-existing-dir");
    assert!(!path.delete().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:714 FileSystemTest.testDeleteNotADirectoryPath
pub fn test_delete_not_a_directory_path(t: &FsTest) {
    let path = t.x_file.get_child("new-file");
    assert!(!path.delete().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:720 FileSystemTest.testDeleteDoesNotFollowSymlink
pub fn test_delete_does_not_follow_symlink(t: &FsTest) {
    let file = t.absolutize("file");
    let symlink = t.absolutize("symlink");
    create_empty_file(&file).unwrap();
    symlink.create_symbolic_link(&file).unwrap();
    assert!(symlink.delete().unwrap());
    assert!(!symlink.exists_with(Symlinks::Nofollow));
    assert!(file.exists());
}

// Here we test the situations where delete should throw exceptions.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:735 FileSystemTest.testDeleteNonEmptyDirectoryThrowsException
pub fn test_delete_non_empty_directory_throws_exception(t: &FsTest) {
    let e = assert_io_error(t.x_non_empty_directory.delete());
    assert!(
        e.to_string().ends_with(&format!(
            "{} (Directory not empty)",
            t.x_non_empty_directory
        )),
        "{e}"
    );
    assert!(t.x_non_empty_directory.is_directory());
    assert!(t.x_file_in_non_empty_directory.is_file());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:743 FileSystemTest.testDeleteFileWithNonWritableParentDirectoryThrowsException
pub fn test_delete_file_with_non_writable_parent_directory_throws_exception(t: &FsTest) {
    t.x_non_empty_directory.chmod(0o555).unwrap();
    let e = assert_io_error(t.x_file_in_non_empty_directory.delete());
    assert!(
        e.to_string().ends_with(&format!(
            "{} (Permission denied)",
            t.x_file_in_non_empty_directory
        )),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:750 FileSystemTest.testDeleteFileWithNonExecutableParentDirectoryThrowsException
pub fn test_delete_file_with_non_executable_parent_directory_throws_exception(t: &FsTest) {
    t.x_non_empty_directory.chmod(0o666).unwrap();
    let e = assert_io_error(t.x_file_in_non_empty_directory.delete());
    assert!(
        e.to_string().ends_with(&format!(
            "{} (Permission denied)",
            t.x_file_in_non_empty_directory
        )),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:757 FileSystemTest.testDeleteTreeDeletesNonEmptyDirectory
pub fn test_delete_tree_deletes_non_empty_directory(t: &FsTest) {
    let top_dir = t.absolutize("top-dir");
    let file1 = t.absolutize("top-dir/file-1");
    let file2 = t.absolutize("top-dir/file-2");
    let a_dir = t.absolutize("top-dir/a-dir");
    let file3 = t.absolutize("top-dir/a-dir/file-3");
    let file4 = t.absolutize("file-4");

    top_dir.create_directory().unwrap();
    create_empty_file(&file1).unwrap();
    create_empty_file(&file2).unwrap();
    a_dir.create_directory().unwrap();
    create_empty_file(&file3).unwrap();
    create_empty_file(&file4).unwrap();

    top_dir.delete_tree().unwrap();
    assert!(file4.exists());
    assert!(!top_dir.exists());
    assert!(!file1.exists());
    assert!(!file2.exists());
    assert!(!a_dir.exists());
    assert!(!file3.exists());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:782 FileSystemTest.testDeleteTreeDeletesFile
pub fn test_delete_tree_deletes_file(t: &FsTest) {
    let file = t.absolutize("file");
    create_empty_file(&file).unwrap();
    file.delete_tree().unwrap();
    assert!(!file.exists());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:790 FileSystemTest.DeleteFunc
#[derive(Clone, Copy)]
enum DeleteFunc {
    DeleteTree,
    DeleteTreesBelow,
}

/// The tree of the `doTestDelete*Directories` cases: `top-dir/{a-dir/{file1,file2},b-dir/file3}`.
fn create_delete_test_tree(t: &FsTest) -> (Path, Path, Path) {
    let top_dir = t.absolutize("top-dir");
    let a_dir = t.absolutize("top-dir/a-dir");
    let file1 = t.absolutize("top-dir/a-dir/file1");
    let file2 = t.absolutize("top-dir/a-dir/file2");
    let b_dir = t.absolutize("top-dir/b-dir");
    let file3 = t.absolutize("top-dir/b-dir/file3");

    top_dir.create_directory().unwrap();
    a_dir.create_directory().unwrap();
    create_empty_file(&file1).unwrap();
    create_empty_file(&file2).unwrap();
    b_dir.create_directory().unwrap();
    create_empty_file(&file3).unwrap();
    (top_dir, a_dir, b_dir)
}

/// The `switch (deleteFunc)` of the `doTestDelete*Directories` cases.
fn delete_and_check(t: &FsTest, top_dir: &Path, delete_func: DeleteFunc) {
    match delete_func {
        DeleteFunc::DeleteTree => {
            top_dir.delete_tree().unwrap();
            assert!(!top_dir.exists());
        }
        DeleteFunc::DeleteTreesBelow => {
            top_dir.delete_trees_below().unwrap();
            t.make_tree_readable(top_dir).unwrap();
            assert!(top_dir.exists());
            assert!(traverse_tree(top_dir, &|_| true).unwrap().is_empty());
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:795 FileSystemTest.doTestDeleteUnreadableDirectories
fn do_test_delete_unreadable_directories(t: &FsTest, delete_func: DeleteFunc) {
    let (top_dir, a_dir, b_dir) = create_delete_test_tree(t);
    // Java skips the test on UnsupportedOperationException; both file systems here support it.
    a_dir.set_readable(false).unwrap();
    b_dir.set_readable(false).unwrap();
    top_dir.set_readable(false).unwrap();
    delete_and_check(t, &top_dir, delete_func);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:834 FileSystemTest.testDeleteTreeDeletesUnreadableDirectories
pub fn test_delete_tree_deletes_unreadable_directories(t: &FsTest) {
    do_test_delete_unreadable_directories(t, DeleteFunc::DeleteTree);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:839 FileSystemTest.testDeleteTreesBelowDeletesUnreadableDirectories
pub fn test_delete_trees_below_deletes_unreadable_directories(t: &FsTest) {
    do_test_delete_unreadable_directories(t, DeleteFunc::DeleteTreesBelow);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:843 FileSystemTest.doTestDeleteUnwritableDirectories
fn do_test_delete_unwritable_directories(t: &FsTest, delete_func: DeleteFunc) {
    let (top_dir, a_dir, b_dir) = create_delete_test_tree(t);
    a_dir.set_writable(false).unwrap();
    b_dir.set_writable(false).unwrap();
    top_dir.set_writable(false).unwrap();
    delete_and_check(t, &top_dir, delete_func);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:882 FileSystemTest.testDeleteTreeDeletesUnwritableDirectories
pub fn test_delete_tree_deletes_unwritable_directories(t: &FsTest) {
    do_test_delete_unwritable_directories(t, DeleteFunc::DeleteTree);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:887 FileSystemTest.testDeleteTreesBelowDeletesUnwritableDirectories
pub fn test_delete_trees_below_deletes_unwritable_directories(t: &FsTest) {
    do_test_delete_unwritable_directories(t, DeleteFunc::DeleteTreesBelow);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:891 FileSystemTest.doTestDeleteReadableUnexecutableDirectories
fn do_test_delete_readable_unexecutable_directories(t: &FsTest, delete_func: DeleteFunc) {
    let (top_dir, a_dir, b_dir) = create_delete_test_tree(t);
    a_dir.set_executable(false).unwrap();
    b_dir.set_executable(false).unwrap();
    top_dir.set_executable(false).unwrap();
    delete_and_check(t, &top_dir, delete_func);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:931 FileSystemTest.testDeleteTreeDeletesReadableUnexecutableDirectories
pub fn test_delete_tree_deletes_readable_unexecutable_directories(t: &FsTest) {
    do_test_delete_readable_unexecutable_directories(t, DeleteFunc::DeleteTree);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:936 FileSystemTest.testDeleteTreesBelowDeletesReadableUnexecutableDirectories
pub fn test_delete_trees_below_deletes_readable_unexecutable_directories(t: &FsTest) {
    do_test_delete_readable_unexecutable_directories(t, DeleteFunc::DeleteTreesBelow);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:940 FileSystemTest.doTestDeleteUnreadableUnexecutableDirectories
fn do_test_delete_unreadable_unexecutable_directories(t: &FsTest, delete_func: DeleteFunc) {
    let (top_dir, a_dir, b_dir) = create_delete_test_tree(t);
    a_dir.set_readable(false).unwrap();
    a_dir.set_executable(false).unwrap();
    b_dir.set_readable(false).unwrap();
    b_dir.set_executable(false).unwrap();
    top_dir.set_readable(false).unwrap();
    top_dir.set_executable(false).unwrap();
    delete_and_check(t, &top_dir, delete_func);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:983 FileSystemTest.testDeleteTreeDeletesUnreadableUnexecutableDirectories
pub fn test_delete_tree_deletes_unreadable_unexecutable_directories(t: &FsTest) {
    do_test_delete_unreadable_unexecutable_directories(t, DeleteFunc::DeleteTree);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:988 FileSystemTest.testDeleteTreesBelowDeletesUnreadableUnexecutableDirectories
pub fn test_delete_trees_below_deletes_unreadable_unexecutable_directories(t: &FsTest) {
    do_test_delete_unreadable_unexecutable_directories(t, DeleteFunc::DeleteTreesBelow);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:993 FileSystemTest.testDeleteTreeDoesNotFollowInnerLinks
pub fn test_delete_tree_does_not_follow_inner_links(t: &FsTest) {
    let top_dir = t.absolutize("top-dir");
    let file = t.absolutize("file");
    let outbound_link = t.absolutize("top-dir/outbound-link");

    top_dir.create_directory().unwrap();
    create_empty_file(&file).unwrap();
    outbound_link.create_symbolic_link(&file).unwrap();

    top_dir.delete_tree().unwrap();
    assert!(file.exists());
    assert!(!top_dir.exists());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1008 FileSystemTest.testDeleteTreeDoesNotFollowTopLink
pub fn test_delete_tree_does_not_follow_top_link(t: &FsTest) {
    let top_dir = t.absolutize("top-dir");
    let file = t.absolutize("file");

    create_empty_file(&file).unwrap();
    top_dir.create_symbolic_link(&file).unwrap();

    top_dir.delete_tree().unwrap();
    assert!(file.exists());
    assert!(!top_dir.exists());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1021 FileSystemTest.testDeleteTreesBelowDeletesContentsOnly
pub fn test_delete_trees_below_deletes_contents_only(t: &FsTest) {
    let top_dir = t.absolutize("top-dir");
    let file = t.absolutize("top-dir/file");
    let subdir = t.absolutize("top-dir/subdir");

    top_dir.create_directory().unwrap();
    create_empty_file(&file).unwrap();
    subdir.create_directory().unwrap();

    top_dir.delete_trees_below().unwrap();
    assert!(top_dir.exists());
    assert!(!file.exists());
    assert!(!subdir.exists());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1037 FileSystemTest.testDeleteTreesBelowIgnoresMissingTopDir
pub fn test_delete_trees_below_ignores_missing_top_dir(t: &FsTest) {
    let top_dir = t.absolutize("top-dir");

    assert!(!top_dir.exists());
    top_dir.delete_trees_below().unwrap(); // Expect no exception.
    assert!(!top_dir.exists());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1046 FileSystemTest.testDeleteTreesBelowIgnoresNonDirectories
pub fn test_delete_trees_below_ignores_non_directories(t: &FsTest) {
    let top_file = t.absolutize("top-file");

    create_empty_file(&top_file).unwrap();

    assert!(top_file.exists());
    top_file.delete_trees_below().unwrap(); // Expect no exception.
    assert!(top_file.exists());
}

/// Executes `deleteTreesBelow` on `top_dir` and tries to race its execution by deleting
/// `file_to_delete` concurrently.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1060 FileSystemTest.deleteTreesBelowRaceTest
fn delete_trees_below_race_test(top_dir: &Path, file_to_delete: &Path) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Barrier};

    let latch = Arc::new(Barrier::new(2));
    let won_race = Arc::new(AtomicBool::new(false));
    let thread = {
        let latch = Arc::clone(&latch);
        let won_race = Arc::clone(&won_race);
        let file_to_delete = file_to_delete.clone();
        std::thread::spawn(move || {
            latch.wait();
            if let Ok(deleted) = file_to_delete.delete() {
                let _ =
                    won_race.compare_exchange(false, deleted, Ordering::SeqCst, Ordering::SeqCst);
            }
            // Don't care about an IOException.
        })
    };
    latch.wait();
    let result = top_dir.delete_trees_below();
    thread.join().unwrap();
    match result {
        Ok(()) => {
            if !won_race.load(Ordering::SeqCst) {
                assert!(top_dir.exists());
            }
        }
        Err(e) => {
            if won_race.load(Ordering::SeqCst) {
                let message = e.to_string();
                assert!(message.contains(&file_to_delete.to_string()), "{message}");
                assert!(message.contains("No such file"), "{message}");
            } else {
                panic!("{e}");
            }
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1097 FileSystemTest.testDeleteTreesBelowFailsGracefullyIfTreeGoesMissing
pub fn test_delete_trees_below_fails_gracefully_if_tree_goes_missing(t: &FsTest) {
    let top_dir = t.absolutize("maybe-missing-dir");
    for _ in 0..1000 {
        top_dir.create_directory().unwrap();
        delete_trees_below_race_test(&top_dir, &top_dir);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1106 FileSystemTest.testDeleteTreesBelowFailsGracefullyIfContentsGoMissing
pub fn test_delete_trees_below_fails_gracefully_if_contents_go_missing(t: &FsTest) {
    let top_dir = t.absolutize("top-dir");
    let file = t.absolutize("top-dir/maybe-missing-file");
    for _ in 0..1000 {
        top_dir.create_directory().unwrap();
        create_empty_file(&file).unwrap();
        delete_trees_below_race_test(&top_dir, &file);
    }
}

// Test the date functions

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1119 FileSystemTest.testSetLastModifiedTime_32bit
pub fn test_set_last_modified_time_32bit(t: &FsTest) {
    let file = t.absolutize("file");
    create_empty_file(&file).unwrap();

    file.set_last_modified_time(1 << 30).unwrap();
    assert_eq!(file.get_last_modified_time().unwrap(), 1 << 30);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1128 FileSystemTest.testSetLastModifiedTime_64bit
pub fn test_set_last_modified_time_64bit(t: &FsTest) {
    let file = t.absolutize("file");
    create_empty_file(&file).unwrap();

    file.set_last_modified_time(1i64 << 34).unwrap();
    assert_eq!(file.get_last_modified_time().unwrap(), 1i64 << 34);
}

fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1137 FileSystemTest.testSetLastModifiedTimeWithSentinel
pub fn test_set_last_modified_time_with_sentinel(t: &FsTest) {
    let file = t.absolutize("file");
    create_empty_file(&file).unwrap();

    // To avoid sleeping, first set the modification time to the past.
    let past_time = now_millis() - 1000;
    file.set_last_modified_time(past_time).unwrap();

    // Even if we get the system time before the setLastModifiedTime call, getLastModifiedTime may
    // return a time which is slightly behind. Simply check that it's greater than the past time.
    file.set_last_modified_time(NOW_SENTINEL_TIME).unwrap();
    assert!(file.get_last_modified_time().unwrap() > past_time);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1152 FileSystemTest.testCreateFileChangesTimeOfDirectory
pub fn test_create_file_changes_time_of_directory(t: &FsTest) {
    t.store_reference_time(t.working_dir.get_last_modified_time().unwrap());
    let new_path = t.absolutize("new-file");
    create_empty_file(&new_path).unwrap();
    assert!(t.is_later_thanreference_time(t.working_dir.get_last_modified_time().unwrap()));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1160 FileSystemTest.testRemoveFileChangesTimeOfDirectory
pub fn test_remove_file_changes_time_of_directory(t: &FsTest) {
    let new_path = t.absolutize("new-file");
    create_empty_file(&new_path).unwrap();
    t.store_reference_time(t.working_dir.get_last_modified_time().unwrap());
    new_path.delete().unwrap();
    assert!(t.is_later_thanreference_time(t.working_dir.get_last_modified_time().unwrap()));
}

// This test is a little bit strange, as we cannot test the progression
// of the time directly. As the Java time and the OS time are slightly different.
// Therefore, we first create an unrelated file to get a notion
// of the current OS time and use that as a baseline.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1173 FileSystemTest.testCreateFileTimestamp
pub fn test_create_file_timestamp(t: &FsTest) {
    let sync_file = t.absolutize("sync-file");
    create_empty_file(&sync_file).unwrap();

    let new_file = t.absolutize("new-file");
    t.store_reference_time(sync_file.get_last_modified_time().unwrap());
    create_empty_file(&new_file).unwrap();
    assert!(t.is_later_thanreference_time(new_file.get_last_modified_time().unwrap()));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1184 FileSystemTest.testCreateDirectoryTimestamp
pub fn test_create_directory_timestamp(t: &FsTest) {
    let sync_file = t.absolutize("sync-file");
    create_empty_file(&sync_file).unwrap();

    let new_path = t.absolutize("new-dir");
    t.store_reference_time(sync_file.get_last_modified_time().unwrap());
    assert!(new_path.create_directory().unwrap());
    assert!(t.is_later_thanreference_time(new_path.get_last_modified_time().unwrap()));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1195 FileSystemTest.testWriteChangesModifiedTime
pub fn test_write_changes_modified_time(t: &FsTest) {
    t.store_reference_time(t.x_file.get_last_modified_time().unwrap());
    write_content_as_latin1(&t.x_file, "abc19").unwrap();
    assert!(t.is_later_thanreference_time(t.x_file.get_last_modified_time().unwrap()));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1202 FileSystemTest.testGetLastModifiedTimeThrowsExceptionForNonexistingPath
pub fn test_get_last_modified_time_throws_exception_for_nonexisting_path(t: &FsTest) {
    let new_path = t.test_fs.get_path("/non-existing-dir");
    let x = assert_file_not_found(new_path.get_last_modified_time());
    assert!(
        x.to_string()
            .ends_with(&format!("{new_path} (No such file or directory)")),
        "{x}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1210 FileSystemTest.testGetLastChangeTime
pub fn test_get_last_change_time(t: &FsTest) {
    let file = t.absolutize("file");
    create_empty_file(&file).unwrap();

    // Expect the change time to be only slightly behind the current time.
    let change_time = file.stat().unwrap().get_last_change_time();
    assert!(now_millis() - change_time < 1000, "{change_time}");
}

// Test file size
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1222 FileSystemTest.testFileSizeThrowsExceptionForNonexistingPath
pub fn test_file_size_throws_exception_for_nonexisting_path(t: &FsTest) {
    let new_path = t.test_fs.get_path("/non-existing-file");
    let e = assert_file_not_found(new_path.get_file_size());
    assert!(
        e.to_string()
            .ends_with(&format!("{new_path} (No such file or directory)")),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1230 FileSystemTest.testFileSizeAfterWrite
pub fn test_file_size_after_write(t: &FsTest) {
    let test_data = "abc19";

    write_content_as_latin1(&t.x_file, test_data).unwrap();
    assert_eq!(t.x_file.get_file_size().unwrap(), test_data.len() as i64);
}

// Testing the input/output routines
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1239 FileSystemTest.testFileWriteAndReadAsLatin1
pub fn test_file_write_and_read_as_latin1(t: &FsTest) {
    let test_data = "abc19";

    write_content_as_latin1(&t.x_file, test_data).unwrap();
    let result_data = read_content_as_latin1(&t.x_file).unwrap();

    assert_eq!(result_data, test_data);
}

/// `InputStream.read()`: the next byte, or -1 at the end.
fn read_byte(in_stream: &mut dyn Read) -> i32 {
    let mut b = [0u8; 1];
    loop {
        match in_stream.read(&mut b) {
            Ok(0) => return -1,
            Ok(_) => return i32::from(b[0]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => panic!("{e}"),
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1249 FileSystemTest.testInputAndOutputStreamEOF
pub fn test_input_and_output_stream_eof(t: &FsTest) {
    {
        let mut out_stream = t.x_file.get_output_stream().unwrap();
        out_stream.write_all(&[1]).unwrap();
    }

    {
        let mut in_stream = t.x_file.get_input_stream().unwrap();
        read_byte(&mut in_stream);
        assert_eq!(read_byte(&mut in_stream), -1);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1261 FileSystemTest.testInputAndOutputStream
pub fn test_input_and_output_stream(t: &FsTest) {
    {
        let mut out_stream = t.x_file.get_output_stream().unwrap();
        for i in 33..126u8 {
            out_stream.write_all(&[i]).unwrap();
        }
    }

    {
        let mut in_stream = t.x_file.get_input_stream().unwrap();
        for i in 33..126 {
            let read_value = read_byte(&mut in_stream);
            assert_eq!(read_value, i);
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1277 FileSystemTest.testInputStreamPermissionError
pub fn test_input_stream_permission_error(t: &FsTest) {
    assert!(t.x_file.exists());
    t.x_file.set_readable(false).unwrap();
    assert_file_access_exception(t.x_file.get_input_stream().map(|_| ()));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1284 FileSystemTest.testOutputStreamPermissionError
pub fn test_output_stream_permission_error(t: &FsTest) {
    assert!(t.x_file.exists());
    t.x_file.set_writable(false).unwrap();
    assert_file_access_exception(t.x_file.get_output_stream().map(|_| ()));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1291 FileSystemTest.testCreateReadWriteByteChannelWrite
pub fn test_create_read_write_byte_channel_write(t: &FsTest, overwrite: bool) {
    let text = "hello";
    let file = if overwrite { &t.x_file } else { &t.x_nothing };
    write_content(&t.x_file, b"goodbye").unwrap(); // longer than hello
    {
        let mut channel = file.create_read_write_byte_channel().unwrap();
        write_to_channel_as_latin1(channel.as_mut(), text);
        assert_eq!(channel.position().unwrap(), text.len() as i64);
    }

    assert_eq!(read_content_as_latin1(file).unwrap(), "hello");
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1305 FileSystemTest.testCreateReadWriteByteChannelWriteAfterSeek
pub fn test_create_read_write_byte_channel_write_after_seek(t: &FsTest) {
    {
        let mut channel = t.x_nothing.create_read_write_byte_channel().unwrap();
        write_to_channel_as_latin1(channel.as_mut(), "01234567890");
        channel.set_position(5).unwrap();
        write_to_channel_as_latin1(channel.as_mut(), "hello!");
        assert_eq!(channel.position().unwrap(), 5 + "hello!".len() as i64);
    }

    assert_eq!(read_content_as_latin1(&t.x_nothing).unwrap(), "01234hello!");
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1317 FileSystemTest.testCreateReadWriteByteChannelSeek
pub fn test_create_read_write_byte_channel_seek(t: &FsTest, seek_position: usize) {
    let text = "hello there!";
    let mut channel = t.x_nothing.create_read_write_byte_channel().unwrap();
    write_to_channel_as_latin1(channel.as_mut(), text);
    channel.set_position(seek_position as i64).unwrap();
    assert_eq!(channel.position().unwrap(), seek_position as i64);
    let read = read_all_as_string(channel.as_mut(), text.len() - seek_position);
    assert_eq!(channel.position().unwrap(), text.len() as i64);
    assert_eq!(read, &text[seek_position..]);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1331 FileSystemTest.testCreateReadWriteByteChannelSeekHole
pub fn test_create_read_write_byte_channel_seek_hole(t: &FsTest, write: bool) {
    let text1 = "goodbye";
    let text2 = "and thanks for all the fish";
    {
        let mut channel = t.x_nothing.create_read_write_byte_channel().unwrap();
        write_to_channel_as_latin1(channel.as_mut(), text1);
        channel.set_position(text1.len() as i64 + 1).unwrap();
        assert_eq!(channel.position().unwrap(), text1.len() as i64 + 1);
        assert_eq!(channel.size().unwrap(), text1.len() as i64);
        // read(ByteBuffer.allocate(1)) == -1: the end of the channel.
        assert_eq!(channel.read(&mut [0u8; 1]).unwrap(), 0);
        if write {
            write_to_channel_as_latin1(channel.as_mut(), text2);
            assert_eq!(
                channel.position().unwrap(),
                (text1.len() + 1 + text2.len()) as i64
            );
        }
    }

    assert_eq!(
        read_content_as_latin1(&t.x_nothing).unwrap(),
        if write {
            format!("{text1}\0{text2}")
        } else {
            text1.to_owned()
        }
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1352 FileSystemTest.testCreateReadWriteByteChannelSeekNegative
pub fn test_create_read_write_byte_channel_seek_negative(t: &FsTest) {
    let mut channel = t.x_nothing.create_read_write_byte_channel().unwrap();
    assert_illegal_argument(|| channel.set_position(-1));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1359 FileSystemTest.testCreateReadWriteByteChannelTruncate
pub fn test_create_read_write_byte_channel_truncate(t: &FsTest, truncate_size: usize) {
    let text = "hello there!";
    let expected_size = truncate_size.min(text.len());
    {
        let mut channel = t.x_nothing.create_read_write_byte_channel().unwrap();
        write_to_channel_as_latin1(channel.as_mut(), text);
        channel.truncate(truncate_size as i64).unwrap();
        assert_eq!(channel.position().unwrap(), expected_size as i64);
        assert_eq!(channel.size().unwrap(), expected_size as i64);
        assert_eq!(channel.read(&mut [0u8; 1]).unwrap(), 0);
    }

    assert_eq!(
        read_content_as_latin1(&t.x_nothing).unwrap(),
        &text[..expected_size]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1376 FileSystemTest.testCreateReadWriteByteChannelTruncateHole
pub fn test_create_read_write_byte_channel_truncate_hole(t: &FsTest, shrink: bool) {
    let text = "hello";
    {
        let mut channel = t.x_nothing.create_read_write_byte_channel().unwrap();
        write_to_channel_as_latin1(channel.as_mut(), text);
        channel.set_position(text.len() as i64 + 5).unwrap();
        assert_eq!(channel.position().unwrap(), text.len() as i64 + 5);
        assert_eq!(channel.size().unwrap(), text.len() as i64);
        let truncate_size = if shrink {
            text.len() - 1
        } else {
            text.len() + 1
        };
        channel.truncate(truncate_size as i64).unwrap();
        assert_eq!(channel.position().unwrap(), truncate_size as i64);
        assert_eq!(
            channel.size().unwrap(),
            if shrink { text.len() - 1 } else { text.len() } as i64
        );
    }

    assert_eq!(
        read_content_as_latin1(&t.x_nothing).unwrap(),
        if shrink { "hell" } else { "hello" }
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1395 FileSystemTest.testCreateReadWriteByteChannelTruncateAndSeekToErase
pub fn test_create_read_write_byte_channel_truncate_and_seek_to_erase(t: &FsTest) {
    {
        let mut channel = t.x_nothing.create_read_write_byte_channel().unwrap();
        write_to_channel_as_latin1(channel.as_mut(), "hello");
        channel.truncate("hello".len() as i64 - 1).unwrap();
        channel.set_position("hello".len() as i64).unwrap();
        write_to_channel_as_latin1(channel.as_mut(), "world");
    }

    assert_eq!(read_content_as_latin1(&t.x_nothing).unwrap(), "hell\0world");
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1407 FileSystemTest.testCreateReadWriteByteChannelTruncateNegative
pub fn test_create_read_write_byte_channel_truncate_negative(t: &FsTest) {
    let mut channel = t.x_nothing.create_read_write_byte_channel().unwrap();
    assert_illegal_argument(|| channel.truncate(-1));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1413 FileSystemTest.writeToChannelAsLatin1
fn write_to_channel_as_latin1(channel: &mut dyn SeekableByteChannel, text: &str) {
    let bytes: Vec<u8> = text.chars().map(|c| c as u32 as u8).collect();
    let mut buffer = &bytes[..];
    let mut to_write = bytes.len();
    while to_write > 0 {
        let written = channel.write(buffer).unwrap();
        to_write -= written;
        buffer = &buffer[written..];
    }
    assert_eq!(to_write, 0);
    assert!(buffer.is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1425 FileSystemTest.readAllAsString
fn read_all_as_string(channel: &mut dyn SeekableByteChannel, expected_size: usize) -> String {
    // +1 to make sure we can observe EOF -- Channel::read will always return 0 for a full buffer.
    let mut buffer = vec![0u8; expected_size + 1];
    let mut total_read = 0;
    loop {
        let read = channel.read(&mut buffer[total_read..]).unwrap();
        if read == 0 {
            assert_eq!(total_read, expected_size);
            return buffer[..expected_size].iter().map(|&b| b as char).collect();
        }
        total_read += read;
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1443 FileSystemTest.testInputAndOutputStreamAppend
pub fn test_input_and_output_stream_append(t: &FsTest) {
    {
        let mut out_stream = t.x_file.get_output_stream().unwrap();
        for i in 33..126u8 {
            out_stream.write_all(&[i]).unwrap();
        }
    }

    {
        let mut append_out = t.x_file.get_output_stream_with(true, false).unwrap();
        for i in 126..155u8 {
            append_out.write_all(&[i]).unwrap();
        }
    }

    {
        let mut in_stream = t.x_file.get_input_stream().unwrap();
        for i in 33..155 {
            let read_value = read_byte(&mut in_stream);
            assert_eq!(read_value, i);
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1465 FileSystemTest.testInputAndOutputStreamNoAppend
pub fn test_input_and_output_stream_no_append(t: &FsTest) {
    {
        let mut out_stream = t.x_file.get_output_stream().unwrap();
        out_stream.write_all(&[1]).unwrap();
    }

    drop(t.x_file.get_output_stream_with(false, false).unwrap());

    {
        let mut in_stream = t.x_file.get_input_stream().unwrap();
        assert_eq!(read_byte(&mut in_stream), -1);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1478 FileSystemTest.testOutputStreamConcurrentAppend
pub fn test_output_stream_concurrent_append(t: &FsTest) {
    {
        let mut s1 = t.x_file.get_output_stream_with(true, false).unwrap();
        let mut s2 = t.x_file.get_output_stream_with(true, false).unwrap();
        s1.write_all(b"hello").unwrap();
        s2.write_all(b"world").unwrap();
        // try-with-resources closes s2, then s1.
        drop(s2);
        drop(s1);
    }

    assert_eq!(read_content(&t.x_file).unwrap(), b"helloworld");
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1489 FileSystemTest.testGetOutputStreamCreatesFile
pub fn test_get_output_stream_creates_file(t: &FsTest) {
    let new_file = t.absolutize("does_not_exist_yet.txt");

    {
        let mut out = new_file.get_output_stream().unwrap();
        out.write_all(&[42]).unwrap();
    }

    assert!(new_file.is_file());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1500 FileSystemTest.testOutputStreamThrowExceptionOnDirectory
pub fn test_output_stream_throw_exception_on_directory(t: &FsTest) {
    let ex = assert_io_error(t.x_empty_directory.get_output_stream().map(|_| ()));
    assert!(
        ex.to_string()
            .ends_with(&format!("{} (Is a directory)", t.x_empty_directory)),
        "{ex}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1506 FileSystemTest.testInputStreamThrowExceptionOnDirectory
pub fn test_input_stream_throw_exception_on_directory(t: &FsTest) {
    let ex = assert_io_error(t.x_empty_directory.get_input_stream().map(|_| ()));
    assert!(
        ex.to_string()
            .ends_with(&format!("{} (Is a directory)", t.x_empty_directory)),
        "{ex}"
    );
}

// Test renaming
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1513 FileSystemTest.testCanRenameFileToUnusedName
pub fn test_can_rename_file_to_unused_name(t: &FsTest) {
    t.x_file.rename_to(&t.x_nothing).unwrap();
    assert!(!t.x_file.exists());
    assert!(t.x_nothing.is_file());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1520 FileSystemTest.testCanRenameFileToExistingFile
pub fn test_can_rename_file_to_existing_file(t: &FsTest, existing_file_is_writable: bool) {
    let other_file = t.absolutize("otherFile");
    create_empty_file(&other_file).unwrap();
    other_file.set_writable(existing_file_is_writable).unwrap();
    t.x_file.rename_to(&other_file).unwrap(); // succeeds
    assert!(!t.x_file.exists());
    assert!(other_file.is_file());
    assert!(other_file.is_writable().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1532 FileSystemTest.testCanRenameFileToExistingSymlink
pub fn test_can_rename_file_to_existing_symlink(t: &FsTest) {
    if !supports_symlinks(t, &t.x_link) {
        return; // assumeTrue
    }

    let symlink = t.absolutize("symlink");
    t.create_symbolic_link_to_fragment(&symlink, &PathFragment::create("something"))
        .unwrap();
    t.x_file.rename_to(&symlink).unwrap(); // succeeds
    assert!(!t.x_file.exists());
    assert!(symlink.is_file_with(Symlinks::Nofollow));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1543 FileSystemTest.testCanRenameFileToExistingSymlinkToNonWritableFile
pub fn test_can_rename_file_to_existing_symlink_to_non_writable_file(t: &FsTest) {
    if !supports_symlinks(t, &t.x_link) {
        return; // assumeTrue
    }

    let non_writable_file = t.absolutize("non-writable-file");
    touch_file(&non_writable_file).unwrap();
    non_writable_file.set_writable(false).unwrap();
    let symlink = t.absolutize("symlink");
    t.create_symbolic_link_to_fragment(&symlink, non_writable_file.as_fragment())
        .unwrap();
    assert!(!symlink.is_writable().unwrap());
    t.x_file.rename_to(&symlink).unwrap(); // succeeds
    assert!(!t.x_file.exists());
    assert!(symlink.is_file_with(Symlinks::Nofollow));
    assert!(symlink.is_writable().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1559 FileSystemTest.testCanRenameSymlinkToExistingFile
pub fn test_can_rename_symlink_to_existing_file(t: &FsTest, existing_file_is_writable: bool) {
    if !supports_symlinks(t, &t.x_link) {
        return; // assumeTrue
    }

    let symlink = t.absolutize("symlink");
    t.create_symbolic_link_to_fragment(&symlink, &PathFragment::create("something"))
        .unwrap();
    t.x_file.set_writable(existing_file_is_writable).unwrap();
    symlink.rename_to(&t.x_file).unwrap(); // succeeds
    assert!(!symlink.exists_with(Symlinks::Nofollow));
    assert!(t.x_file.is_symbolic_link());
    assert_eq!(
        t.x_file.read_symbolic_link().unwrap(),
        PathFragment::create("something")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1573 FileSystemTest.testCanRenameSymlinkToExistingSymlink
pub fn test_can_rename_symlink_to_existing_symlink(t: &FsTest) {
    if !supports_symlinks(t, &t.x_link) {
        return; // assumeTrue
    }

    let symlink = t.absolutize("symlink");
    t.create_symbolic_link_to_fragment(&symlink, &PathFragment::create("something"))
        .unwrap();
    let other_symlink = t.absolutize("otherSymlink");
    t.create_symbolic_link_to_fragment(&other_symlink, &PathFragment::create("other"))
        .unwrap();
    symlink.rename_to(&other_symlink).unwrap(); // succeeds
    assert!(!symlink.exists_with(Symlinks::Nofollow));
    assert!(other_symlink.is_symbolic_link());
    assert_eq!(
        other_symlink.read_symbolic_link().unwrap(),
        PathFragment::create("something")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1587 FileSystemTest.testCanRenameDirToExistingEmptyDir
pub fn test_can_rename_dir_to_existing_empty_dir(t: &FsTest) {
    t.x_non_empty_directory
        .rename_to(&t.x_empty_directory)
        .unwrap(); // succeeds
    assert!(!t.x_non_empty_directory.exists());
    assert!(t.x_empty_directory.is_directory());
    assert!(
        !t.x_empty_directory
            .get_directory_entries()
            .unwrap()
            .is_empty()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1595 FileSystemTest.testCantRenameDirToExistingNonEmptyDir
pub fn test_cant_rename_dir_to_existing_non_empty_dir(t: &FsTest) {
    let e = assert_io_error(t.x_empty_directory.rename_to(&t.x_non_empty_directory));
    let message = e.to_string();
    assert!(
        message.ends_with("(File exists)") || message.ends_with("(Directory not empty)"),
        "{message}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1602 FileSystemTest.testCantRenameDirToExistingNonEmptyDirNothingChanged
pub fn test_cant_rename_dir_to_existing_non_empty_dir_nothing_changed(t: &FsTest) {
    assert_io_error(t.x_empty_directory.rename_to(&t.x_non_empty_directory));

    assert!(t.x_non_empty_directory.is_directory());
    assert!(t.x_empty_directory.is_directory());
    assert!(
        t.x_empty_directory
            .get_directory_entries()
            .unwrap()
            .is_empty()
    );
    assert!(
        !t.x_non_empty_directory
            .get_directory_entries()
            .unwrap()
            .is_empty()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1612 FileSystemTest.testCantRenameDirToExistingFile
pub fn test_cant_rename_dir_to_existing_file(t: &FsTest) {
    let e = assert_io_error(t.x_empty_directory.rename_to(&t.x_file));
    assert!(
        e.to_string().ends_with(&format!(
            "{} -> {} (Not a directory)",
            t.x_empty_directory, t.x_file
        )),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1620 FileSystemTest.testCantRenameDirToExistingFileNothingChanged
pub fn test_cant_rename_dir_to_existing_file_nothing_changed(t: &FsTest) {
    assert_io_error(t.x_empty_directory.rename_to(&t.x_file));

    assert!(t.x_empty_directory.is_directory());
    assert!(t.x_file.is_file());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1628 FileSystemTest.testCantRenameFileToExistingDir
pub fn test_cant_rename_file_to_existing_dir(t: &FsTest) {
    let e = assert_io_error(t.x_file.rename_to(&t.x_empty_directory));
    assert!(
        e.to_string().ends_with(&format!(
            "{} -> {} (Is a directory)",
            t.x_file, t.x_empty_directory
        )),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1634 FileSystemTest.testCantRenameFileToExistingDirNothingChanged
pub fn test_cant_rename_file_to_existing_dir_nothing_changed(t: &FsTest) {
    assert_io_error(t.x_file.rename_to(&t.x_empty_directory));

    assert!(t.x_empty_directory.is_directory());
    assert!(t.x_file.is_file());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1642 FileSystemTest.testCantRenameNonExistingFile
pub fn test_cant_rename_non_existing_file(t: &FsTest) {
    let non_existing_path = t.absolutize("non-existing");
    let target_path = t.absolutize("does-not-matter");
    let e = assert_file_not_found(non_existing_path.rename_to(&target_path));
    assert!(
        e.to_string().ends_with(" (No such file or directory)"),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1651 FileSystemTest.testCantRenameIntoNonExistingDir
pub fn test_cant_rename_into_non_existing_dir(t: &FsTest) {
    let non_existing_path = t.absolutize("non-existing");
    let target_path = non_existing_path.get_child("does-not-matter");
    let e = assert_file_not_found(t.x_file.rename_to(&target_path));
    assert!(
        e.to_string().ends_with(" (No such file or directory)"),
        "{e}"
    );
}

// Test the Paths
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1661 FileSystemTest.testGetPathOnlyAcceptsAbsolutePath
pub fn test_get_path_only_accepts_absolute_path(t: &FsTest) {
    assert_illegal_argument(|| t.test_fs.get_path("not-absolute"));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1666 FileSystemTest.testGetPathOnlyAcceptsAbsolutePathFragment
pub fn test_get_path_only_accepts_absolute_path_fragment(t: &FsTest) {
    assert_illegal_argument(|| {
        t.test_fs
            .get_path_fragment(&PathFragment::create("not-absolute"))
    });
}

// Test the access permissions

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1674 FileSystemTest.testNewFilesAreWritable
pub fn test_new_files_are_writable(t: &FsTest) {
    assert!(t.x_file.is_writable().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1679 FileSystemTest.testNewFilesAreReadable
pub fn test_new_files_are_readable(t: &FsTest) {
    assert!(t.x_file.is_readable().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1684 FileSystemTest.testNewDirsAreWritable
pub fn test_new_dirs_are_writable(t: &FsTest) {
    assert!(t.x_empty_directory.is_writable().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1689 FileSystemTest.testNewDirsAreReadable
pub fn test_new_dirs_are_readable(t: &FsTest) {
    assert!(t.x_empty_directory.is_readable().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1694 FileSystemTest.testNewDirsAreExecutable
pub fn test_new_dirs_are_executable(t: &FsTest) {
    assert!(t.x_empty_directory.is_executable().unwrap());
}

fn assert_no_such_file<T: std::fmt::Debug>(path: &Path, result: std::io::Result<T>) {
    let ex = assert_file_not_found(result);
    assert!(
        ex.to_string()
            .ends_with(&format!("{path} (No such file or directory)")),
        "{ex}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1699 FileSystemTest.testCannotGetReadableOnNonexistingFile
pub fn test_cannot_get_readable_on_nonexisting_file(t: &FsTest) {
    assert_no_such_file(&t.x_nothing, t.x_nothing.is_readable());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1706 FileSystemTest.testCannotSetReadableOnNonexistingFile
pub fn test_cannot_set_readable_on_nonexisting_file(t: &FsTest) {
    assert_no_such_file(&t.x_nothing, t.x_nothing.set_readable(false));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1713 FileSystemTest.testCannotGetWritableOnNonexistingFile
pub fn test_cannot_get_writable_on_nonexisting_file(t: &FsTest) {
    assert_no_such_file(&t.x_nothing, t.x_nothing.is_writable());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1720 FileSystemTest.testCannotSetWritableOnNonexistingFile
pub fn test_cannot_set_writable_on_nonexisting_file(t: &FsTest) {
    assert_no_such_file(&t.x_nothing, t.x_nothing.set_writable(false));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1727 FileSystemTest.testCannotGetExecutableOnNonexistingFile
pub fn test_cannot_get_executable_on_nonexisting_file(t: &FsTest) {
    assert_no_such_file(&t.x_nothing, t.x_nothing.is_executable());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1734 FileSystemTest.testCannotSetExecutableOnNonexistingFile
pub fn test_cannot_set_executable_on_nonexisting_file(t: &FsTest) {
    assert_no_such_file(&t.x_nothing, t.x_nothing.set_executable(true));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1741 FileSystemTest.testSetReadableOnFile
pub fn test_set_readable_on_file(t: &FsTest) {
    t.x_file.set_readable(false).unwrap();
    assert!(!t.x_file.is_readable().unwrap());
    t.x_file.set_readable(true).unwrap();
    assert!(t.x_file.is_readable().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1749 FileSystemTest.testSetWritableOnFile
pub fn test_set_writable_on_file(t: &FsTest) {
    t.x_file.set_writable(false).unwrap();
    assert!(!t.x_file.is_writable().unwrap());
    t.x_file.set_writable(true).unwrap();
    assert!(t.x_file.is_writable().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1757 FileSystemTest.testSetExecutableOnFile
pub fn test_set_executable_on_file(t: &FsTest) {
    t.x_file.set_executable(true).unwrap();
    assert!(t.x_file.is_executable().unwrap());
    t.x_file.set_executable(false).unwrap();
    assert!(!t.x_file.is_executable().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1765 FileSystemTest.testSetExecutableOnDirectory
pub fn test_set_executable_on_directory(t: &FsTest) {
    t.set_executable(&t.x_non_empty_directory, false).unwrap();

    let e = assert_io_error(t.x_file_in_non_empty_directory.is_writable());
    assert!(e.to_string().ends_with(" (Permission denied)"), "{e}");
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1773 FileSystemTest.testWritingToReadOnlyFileThrowsException
pub fn test_writing_to_read_only_file_throws_exception(t: &FsTest) {
    t.x_file.set_writable(false).unwrap();
    let e = assert_io_error(write_content(&t.x_file, b"hello, world!"));
    assert!(
        e.to_string()
            .ends_with(&format!("{} (Permission denied)", t.x_file)),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1783 FileSystemTest.testReadingFromUnreadableFileThrowsException
pub fn test_reading_from_unreadable_file_throws_exception(t: &FsTest) {
    write_content(&t.x_file, b"hello, world!").unwrap();
    t.x_file.set_readable(false).unwrap();
    let e = assert_io_error(read_content(&t.x_file));
    assert!(
        e.to_string()
            .ends_with(&format!("{} (Permission denied)", t.x_file)),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1791 FileSystemTest.testCannotCreateFileInReadOnlyDirectory
pub fn test_cannot_create_file_in_read_only_directory(t: &FsTest) {
    let x_non_empty_directory_bar = t.x_non_empty_directory.get_child("bar");
    t.x_non_empty_directory.set_writable(false).unwrap();

    let e = assert_io_error(create_empty_file(&x_non_empty_directory_bar));
    assert!(
        e.to_string()
            .ends_with(&format!("{x_non_empty_directory_bar} (Permission denied)")),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1802 FileSystemTest.testCannotCreateDirectoryInReadOnlyDirectory
pub fn test_cannot_create_directory_in_read_only_directory(t: &FsTest) {
    let x_non_empty_directory_bar = t.x_non_empty_directory.get_child("bar");
    t.x_non_empty_directory.set_writable(false).unwrap();

    let e = assert_io_error(x_non_empty_directory_bar.create_directory());
    assert!(
        e.to_string()
            .ends_with(&format!("{x_non_empty_directory_bar} (Permission denied)")),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1811 FileSystemTest.testCannotMoveIntoReadOnlyDirectory
pub fn test_cannot_move_into_read_only_directory(t: &FsTest) {
    let x_non_empty_directory_bar = t.x_non_empty_directory.get_child("bar");
    t.x_non_empty_directory.set_writable(false).unwrap();

    let e = assert_io_error(t.x_file.rename_to(&x_non_empty_directory_bar));
    assert!(e.to_string().ends_with(" (Permission denied)"), "{e}");
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1820 FileSystemTest.testCannotMoveFromReadOnlyDirectory
pub fn test_cannot_move_from_read_only_directory(t: &FsTest) {
    t.x_non_empty_directory.set_writable(false).unwrap();

    let e = assert_io_error(t.x_file_in_non_empty_directory.rename_to(&t.x_nothing));
    assert!(e.to_string().ends_with(" (Permission denied)"), "{e}");
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1829 FileSystemTest.testCannotDeleteInReadOnlyDirectory
pub fn test_cannot_delete_in_read_only_directory(t: &FsTest) {
    t.x_non_empty_directory.set_writable(false).unwrap();

    let e = assert_io_error(t.x_file_in_non_empty_directory.delete());
    assert!(
        e.to_string().ends_with(&format!(
            "{} (Permission denied)",
            t.x_file_in_non_empty_directory
        )),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1837 FileSystemTest.testCannotCreatSymbolicLinkInReadOnlyDirectory
pub fn test_cannot_creat_symbolic_link_in_read_only_directory(t: &FsTest) {
    let x_non_empty_directory_bar = t.x_non_empty_directory.get_child("bar");
    t.x_non_empty_directory.set_writable(false).unwrap();

    if supports_symlinks(t, &x_non_empty_directory_bar) {
        let e = assert_io_error(
            t.create_symbolic_link(&x_non_empty_directory_bar, &t.x_file_in_non_empty_directory),
        );
        assert!(
            e.to_string()
                .ends_with(&format!("{x_non_empty_directory_bar} (Permission denied)")),
            "{e}"
        );
    }
}

/// `new Fingerprint(digestHashFunction)`.
fn new_fingerprint(t: &FsTest) -> blaze_util::fingerprint::Fingerprint {
    use blaze_util::fingerprint::{DigestHashFunction as F, Fingerprint};
    Fingerprint::with_digest_function(match t.digest_hash_function {
        blaze_vfs::DigestHashFunction::Sha1 => F::Sha1,
        blaze_vfs::DigestHashFunction::Sha256 => F::Sha256,
        other => panic!("not a hash function of these tests: {other}"),
    })
}

/// `BaseEncoding.base16().lowerCase().encode(bytes)`.
fn base16_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1851 FileSystemTest.testGetDigestForEmptyFile
pub fn test_get_digest_for_empty_file(t: &FsTest) {
    let mut fp = new_fingerprint(t);
    fp.add_bytes(&[]);
    assert_eq!(
        fp.hex_digest_and_reset(),
        base16_lower(&t.x_file.get_digest().unwrap())
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1859 FileSystemTest.testGetDigest
pub fn test_get_digest(t: &FsTest) {
    let buffer = vec![1u8; 500000];
    write_content(&t.x_file, &buffer).unwrap();
    let mut fp = new_fingerprint(t);
    fp.add_bytes(&buffer);
    assert_eq!(
        fp.hex_digest_and_reset(),
        base16_lower(&t.x_file.get_digest().unwrap())
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1872 FileSystemTest.testStatFailsFastOnNonExistingFiles
pub fn test_stat_fails_fast_on_non_existing_files(t: &FsTest) {
    assert_io_error(t.x_nothing.stat());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1877 FileSystemTest.testStatNullableFailsFastOnNonExistingFiles
pub fn test_stat_nullable_fails_fast_on_non_existing_files(t: &FsTest) {
    assert!(t.x_nothing.stat_nullable(Symlinks::Follow).is_none());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1882 FileSystemTest.testResolveSymlinks
pub fn test_resolve_symlinks(t: &FsTest) {
    if !supports_symlinks(t, &t.x_link) {
        return; // assumeTrue
    }

    t.create_symbolic_link(&t.x_link, &t.x_file).unwrap();
    create_empty_file(&t.x_file).unwrap();
    assert_eq!(
        t.test_fs.resolve_one_link(t.x_link.as_fragment()).unwrap(),
        Some(t.x_file.as_fragment().clone())
    );
    assert_eq!(t.x_link.resolve_symbolic_links().unwrap(), t.x_file);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1892 FileSystemTest.testResolveDanglingSymlinks
pub fn test_resolve_dangling_symlinks(t: &FsTest) {
    if !supports_symlinks(t, &t.x_link) {
        return; // assumeTrue
    }

    t.create_symbolic_link(&t.x_link, &t.x_nothing).unwrap();
    assert_eq!(
        t.test_fs.resolve_one_link(t.x_link.as_fragment()).unwrap(),
        Some(t.x_nothing.as_fragment().clone())
    );
    assert_io_error(t.x_link.resolve_symbolic_links());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1901 FileSystemTest.testResolveNonSymlinks
pub fn test_resolve_non_symlinks(t: &FsTest) {
    assert_eq!(
        t.test_fs.resolve_one_link(t.x_file.as_fragment()).unwrap(),
        None
    );
    assert_eq!(t.x_file.resolve_symbolic_links().unwrap(), t.x_file);
}

/// Truth's `containsExactly` (any order) of two lists of dirents.
fn assert_dirents_exactly(actual: Vec<Dirent>, expected: &[(&str, DirentType)]) {
    let mut actual: Vec<(String, DirentType)> = actual
        .iter()
        .map(|d| (d.get_name().to_owned(), d.get_type()))
        .collect();
    let mut expected: Vec<(String, DirentType)> = expected
        .iter()
        .map(|(n, ty)| ((*n).to_owned(), *ty))
        .collect();
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1907 FileSystemTest.testReaddir
pub fn test_readdir(t: &FsTest) {
    let dir = t.working_dir.get_child("readdir");

    if !supports_symlinks(t, &dir) {
        return; // assumeTrue
    }

    dir.get_child("dir").create_directory_and_parents().unwrap();
    create_empty_file(&dir.get_child("file")).unwrap();
    dir.get_child("file_link")
        .create_symbolic_link(&dir.get_child("file"))
        .unwrap();
    dir.get_child("dir_link")
        .create_symbolic_link(&dir.get_child("dir"))
        .unwrap();
    dir.get_child("looping_link")
        .create_symbolic_link(&dir.get_child("looping_link"))
        .unwrap();
    dir.get_child("dangling_link")
        .create_symbolic_link(&t.test_fs.get_path("/does_not_exist"))
        .unwrap();

    assert_contains_exactly(
        dir.get_directory_entries().unwrap(),
        &[
            &dir.get_child("file"),
            &dir.get_child("dir"),
            &dir.get_child("file_link"),
            &dir.get_child("dir_link"),
            &dir.get_child("looping_link"),
            &dir.get_child("dangling_link"),
        ],
    );

    assert_dirents_exactly(
        dir.readdir(Symlinks::Nofollow).unwrap(),
        &[
            ("file", DirentType::File),
            ("dir", DirentType::Directory),
            ("file_link", DirentType::Symlink),
            ("dir_link", DirentType::Symlink),
            ("looping_link", DirentType::Symlink),
            ("dangling_link", DirentType::Symlink),
        ],
    );

    assert_dirents_exactly(
        dir.readdir(Symlinks::Follow).unwrap(),
        &[
            ("file", DirentType::File),
            ("dir", DirentType::Directory),
            ("file_link", DirentType::File),
            ("dir_link", DirentType::Directory),
            ("looping_link", DirentType::Unknown),
            ("dangling_link", DirentType::Unknown),
        ],
    );
}

fn supports_hard_links(t: &FsTest, path: &Path) -> bool {
    t.test_fs.supports_hard_links_natively(path.as_fragment())
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1948 FileSystemTest.testCreateHardLink_success
pub fn test_create_hard_link_success(t: &FsTest) {
    if !supports_hard_links(t, &t.x_file) {
        return;
    }
    t.x_file.create_hard_link(&t.x_link).unwrap();
    assert!(t.x_file.exists());
    assert!(t.x_link.exists());
    assert!(t.x_file.is_file());
    assert!(t.x_link.is_file());
    assert!(is_hard_linked(t, &t.x_file, &t.x_link));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1961 FileSystemTest.testCreateHardLink_neitherOriginalNorLinkExists
pub fn test_create_hard_link_neither_original_nor_link_exists(t: &FsTest) {
    if !supports_hard_links(t, &t.x_file) {
        return;
    }

    /* Neither original file nor link file exists */
    t.x_file.delete().unwrap();
    let expected = assert_file_not_found(t.x_file.create_hard_link(&t.x_link));
    assert_eq!(
        expected.to_string(),
        "File \"xFile\" linked from \"xLink\" does not exist"
    );
    assert!(!t.x_file.exists());
    assert!(!t.x_link.exists());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1978 FileSystemTest.testCreateHardLink_originalDoesNotExistAndLinkExists
pub fn test_create_hard_link_original_does_not_exist_and_link_exists(t: &FsTest) {
    if !supports_hard_links(t, &t.x_file) {
        return;
    }

    /* link file exists and original file does not exist */
    t.x_file.delete().unwrap();
    create_empty_file(&t.x_link).unwrap();

    let expected = assert_file_not_found(t.x_file.create_hard_link(&t.x_link));
    assert_eq!(
        expected.to_string(),
        "File \"xFile\" linked from \"xLink\" does not exist"
    );
    assert!(!t.x_file.exists());
    assert!(t.x_link.exists());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:1998 FileSystemTest.testCreateHardLink_bothOriginalAndLinkExist
pub fn test_create_hard_link_both_original_and_link_exist(t: &FsTest) {
    if !supports_hard_links(t, &t.x_file) {
        return;
    }
    /* Both original file and link file exist */
    create_empty_file(&t.x_link).unwrap();

    // FileAlreadyExistsException: the kind `AlreadyExists`.
    let expected = assert_io_error(t.x_file.create_hard_link(&t.x_link));
    assert_eq!(
        expected.kind(),
        std::io::ErrorKind::AlreadyExists,
        "{expected}"
    );
    assert_eq!(
        expected.to_string(),
        "New link file \"xLink\" already exists"
    );
    assert!(t.x_file.exists());
    assert!(t.x_link.exists());
    assert!(!is_hard_linked(t, &t.x_file, &t.x_link));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:2014 FileSystemTest.isHardLinked
fn is_hard_linked(t: &FsTest, a: &Path, b: &Path) -> bool {
    t.test_fs
        .stat(a.as_fragment(), false)
        .unwrap()
        .get_node_id()
        == t.test_fs
            .stat(b.as_fragment(), false)
            .unwrap()
            .get_node_id()
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:2020 FileSystemTest.testGetNioPath_basic
pub fn test_get_nio_path_basic(t: &FsTest) {
    let Some(java_path) = get_java_path_or_skip_if_unsupported(t, &t.x_file) else {
        return;
    };
    assert!(java_path.is_file());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:2026 FileSystemTest.testGetNioPath_externalUtf8
pub fn test_get_nio_path_external_utf8(t: &FsTest) {
    assume_utf8_compatible_encoding();

    // Simulates a Starlark string constant, which is read from a presumably UTF-8 encoded source
    // file into Bazel's internal representation.
    let utf8_file = t.absolutize(&unicode_to_internal("some_dir/入力_A_🌱.txt"));
    utf8_file
        .get_parent_directory()
        .unwrap()
        .create_directory_and_parents()
        .unwrap();
    // FileSystemUtils.writeContent(utf8File, UTF_8, "hello 入力_A_🌱")
    write_content(&utf8_file, "hello 入力_A_🌱".as_bytes()).unwrap();

    let Some(java_path) = get_java_path_or_skip_if_unsupported(t, &utf8_file) else {
        return;
    };
    assert!(java_path.is_file());
    assert_eq!(
        std::fs::read_to_string(&java_path).unwrap(),
        "hello 入力_A_🌱"
    );

    // Ensure that the view of the file as a directory entry is consistent with how it was created.
    assert_contains_exactly(
        utf8_file
            .get_parent_directory()
            .unwrap()
            .get_directory_entries()
            .unwrap(),
        &[&utf8_file],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:2044 FileSystemTest.testGetNioPath_internalUtf8
pub fn test_get_nio_path_internal_utf8(t: &FsTest) {
    assume_utf8_compatible_encoding();

    let dir_path = t.absolutize("some_dir");
    dir_path.create_directory_and_parents().unwrap();

    // Create a file through Java APIs.
    let Some(java_dir_path) = get_java_path_or_skip_if_unsupported(t, &dir_path) else {
        return;
    };
    // Files.writeString(javaDirPath.resolve(unicodeToPlatform("入力_A_🌱.txt")), ...): the
    // platform name is the UTF-8 bytes of the name.
    std::fs::write(java_dir_path.join("入力_A_🌱.txt"), "hello 入力_A_🌱").unwrap();

    // Retrieve its path through the filesystem API.
    let entries = dir_path.get_directory_entries().unwrap();
    assert_eq!(entries.len(), 1);
    let file_path = &entries[0];
    assert!(file_path.exists());

    // Verify the file content through the Java APIs.
    let java_file_path = get_java_path_or_skip_if_unsupported(t, file_path).unwrap();
    assert!(java_file_path.is_file());
    assert_eq!(
        std::fs::read_to_string(&java_file_path).unwrap(),
        "hello 入力_A_🌱"
    );
}

/// `getJavaPathOrSkipIfUnsupported(path)`: the `java.nio.file.Path` of `path`, or `None` when the
/// file system has none (Java's `assumeTrue` then skips the rest of the test).
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:2066 FileSystemTest.getJavaPathOrSkipIfUnsupported
pub fn get_java_path_or_skip_if_unsupported(t: &FsTest, path: &Path) -> Option<std::path::PathBuf> {
    let java_path = t.test_fs.get_nio_path(path.as_fragment());
    let java_file = t.test_fs.get_io_file(path.as_fragment());

    assert_eq!(java_path.is_none(), java_file.is_none());
    let (java_path, java_file) = (java_path?, java_file?);
    // javaFile.toPath()
    assert_eq!(java_file, java_path);

    Some(java_path)
}

/// `assumeUtf8CompatibleEncoding()`: `sun.jnu.encoding` is UTF-8 or ISO-8859-1. PORT: always
/// true here; a platform path is its bytes, and Blaze passes them through unchanged as Bazel does
/// with ISO-8859-1.
// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:2140 FileSystemTest.assumeUtf8CompatibleEncoding
pub fn assume_utf8_compatible_encoding() {}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:2078 FileSystemTest.testCreateTempDirectory
pub fn test_create_temp_directory(t: &FsTest) {
    let mut temp_dirs: std::collections::HashSet<Path> = std::collections::HashSet::new();
    for i in 0..10 {
        let temp_dir = t
            .working_dir
            .create_temp_directory(&format!("prefix{i}"))
            .unwrap();
        assert!(temp_dir.is_directory());
        assert!(temp_dir.is_readable().unwrap());
        assert!(temp_dir.is_writable().unwrap());
        assert!(temp_dir.get_base_name().starts_with(&format!("prefix{i}")));
        assert!(!temp_dirs.contains(&temp_dir));
        temp_dirs.insert(temp_dir);
    }
}

/// The `@TestParameter` values of `testTypeViaReaddirCache` (`entry`), each with
/// `Normalizer.normalize(entry, NFC).toUpperCase(Locale.ROOT).toLowerCase(Locale.ROOT)` as the
/// oracle's JDK (25.0.2) computes it.
pub const TYPE_VIA_READDIR_CACHE_ENTRIES: [(&str, &str); 16] = [
    ("BUILD", "build"),
    ("\u{c5}", "\u{e5}"),
    ("\u{212a}", "\u{6b}"),
    ("\u{ff21}", "\u{ff41}"),
    ("\u{ff41}", "\u{ff41}"),
    ("\u{ff10}", "\u{ff10}"),
    ("\u{20}\u{1d400}", "\u{20}\u{1d400}"),
    ("\u{1d434}", "\u{1d434}"),
    ("\u{1d49c}", "\u{1d49c}"),
    ("\u{2163}", "\u{2173}"),
    ("\u{24b7}", "\u{24d1}"),
    ("\u{1e9e}", "\u{df}"),
    ("\u{df}", "\u{73}\u{73}"),
    ("\u{c4}", "\u{e4}"),
    ("\u{130}", "\u{69}\u{307}"),
    ("\u{131}", "\u{69}"),
];

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:2092 FileSystemTest.testTypeViaReaddirCache
pub fn test_type_via_readdir_cache(t: &FsTest, entry: (&str, &str)) {
    // assumeUtf8CompatibleEncoding: Bazel runs with sun.jnu.encoding ISO-8859-1.
    let (entry, normalized_entry) = entry;
    validate_get_type_consistency(&t.working_dir, entry, normalized_entry);
    validate_get_type_consistency(&t.working_dir, normalized_entry, entry);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/FileSystemTest.java:2108 FileSystemTest.validateGetTypeConsistency
fn validate_get_type_consistency(base_dir: &Path, entry_to_create: &str, entry_to_check: &str) {
    use blaze_vfs::syscall_cache::{DefaultSyscallCache, SyscallCache};

    let dir = base_dir.create_temp_directory("readdir_cache-").unwrap();
    let path_to_create = dir.get_child(&unicode_to_internal(entry_to_create));
    create_empty_file(&path_to_create).unwrap();

    let syscall_cache = DefaultSyscallCache::new();
    // Prime the cache by reading the parent directory.
    let _unused = syscall_cache.readdir(&dir).unwrap();
    assert!(
        syscall_cache
            .get_type(&path_to_create, Symlinks::Follow)
            .unwrap()
            .is_some(),
        "expecting entry {entry_to_create} to exist"
    );

    let path_to_check = dir.get_child(&unicode_to_internal(entry_to_check));
    let exists_with_cache = syscall_cache
        .get_type(&path_to_check, Symlinks::Follow)
        .unwrap()
        .is_some();
    let exists_without_cache = path_to_check
        .stat_if_found(Symlinks::Follow)
        .unwrap()
        .is_some();
    assert_eq!(
        exists_with_cache, exists_without_cache,
        "created: {entry_to_create}\nchecking: {entry_to_check}\nwith cache: {exists_with_cache}\nw/o cache : {exists_without_cache}"
    );
}
