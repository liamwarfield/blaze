//! Port of `UnixDigestHashAttributeNameTest` (src/test/java/com/google/devtools/build/lib/unix):
//! its own test `testFoo`, and the tests it inherits from `FileSystemTest` (it does not extend
//! `SymlinkAwareFileSystemTest`), run by the shared suite in `fs_suite` on its
//! `FakeAttributeFileSystem`.

mod fs_suite;

use std::cell::RefCell;
use std::sync::Arc;

use blaze_vfs::Path;
use blaze_vfs::testing::{FaultInjectingFileSystem, Hooks};
use blaze_vfs::{DigestHashFunction, FileSystemRef, UnixFileSystem};
use fs_suite::{FsFactory, FsTest};

// Java: src/test/java/com/google/devtools/build/lib/unix/UnixDigestHashAttributeNameTest.java:28 UnixDigestHashAttributeNameTest.FAKE_DIGEST
const FAKE_DIGEST: [u8; 32] = [
    0x18, 0x5f, 0x3d, 0x33, 0x22, 0x71, 0x7e, 0x25, 0x55, 0x61, 0x26, 0x0c, 0x03, 0x6b, 0x2e, 0x26,
    0x43, 0x06, 0x7c, 0x30, 0x4e, 0x3a, 0x51, 0x20, 0x07, 0x71, 0x76, 0x48, 0x26, 0x38, 0x19, 0x69,
];

thread_local! {
    /// The paths `FakeAttributeFileSystem.getxattr` was asked for on this test's thread.
    static GETXATTR_PATHS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// `getFreshFileSystem`: a `FakeAttributeFileSystem`, a `UnixFileSystem` with the hash attribute
/// name `user.checksum.sha256` whose `getxattr` returns `FAKE_DIGEST`.
///
/// PORT: Java subclasses `UnixFileSystem` and overrides `getxattr`, which
/// `UnixFileSystem.getFastDigest` calls virtually. Here a `FaultInjectingFileSystem` over that
/// `UnixFileSystem` answers `get_fast_digest` with `UnixFileSystem.getFastDigest`'s body calling
/// the fake `getxattr`. The fake's check of the path (`absolutize("myfile")`) needs the fixture,
/// which the factory does not see: the fake records the path and `test_foo` compares it.
struct Factory;

impl FsFactory for Factory {
    // Java: src/test/java/com/google/devtools/build/lib/unix/UnixDigestHashAttributeNameTest.java:36 UnixDigestHashAttributeNameTest.getFreshFileSystem
    // Java: src/test/java/com/google/devtools/build/lib/unix/UnixDigestHashAttributeNameTest.java:49 UnixDigestHashAttributeNameTest.FakeAttributeFileSystem
    fn get_fresh_file_system(digest_hash_function: DigestHashFunction) -> FileSystemRef {
        let delegate: FileSystemRef = Arc::new(UnixFileSystem::with_hash_attribute_name(
            digest_hash_function,
            "user.checksum.sha256".to_owned(),
        ));
        FaultInjectingFileSystem::new(
            delegate,
            Hooks {
                // UnixFileSystem.getFastDigest: the hash attribute name is not empty, so
                // getxattr(path, hashAttributeName, true).
                // Java: com/google/devtools/build/lib/unix/UnixFileSystem.java:393 UnixFileSystem.getFastDigest
                get_fast_digest: Some(Box::new(|path| {
                    Some(Ok(fake_getxattr(path, "user.checksum.sha256", true)))
                })),
                ..Default::default()
            },
        )
    }

    fn on_disk() -> bool {
        true
    }

    fn symlink_aware() -> bool {
        false
    }
}

// Java: src/test/java/com/google/devtools/build/lib/unix/UnixDigestHashAttributeNameTest.java:55 UnixDigestHashAttributeNameTest.FakeAttributeFileSystem.getxattr
fn fake_getxattr(path: &str, name: &str, follow_symlinks: bool) -> Option<Vec<u8>> {
    // assertThat(path).isEqualTo(absolutize("myfile").asFragment()): checked by test_foo.
    GETXATTR_PATHS.with(|paths| paths.borrow_mut().push(path.to_owned()));
    assert_eq!(name, "user.checksum.sha256");
    assert!(follow_symlinks);
    Some(FAKE_DIGEST.to_vec())
}

/// `DigestUtils.getDigestWithManualFallback(path, SyscallCache.NO_CACHE)`: in blaze_exec, which
/// depends on blaze_vfs, so not reachable from this test.
fn get_digest_with_manual_fallback(path: &Path) -> Vec<u8> {
    let _ = path;
    blaze_util::unported!("DigestUtils.getDigestWithManualFallback (blaze_exec)")
}

// Java: src/test/java/com/google/devtools/build/lib/unix/UnixDigestHashAttributeNameTest.java:41 UnixDigestHashAttributeNameTest.testFoo
#[test]
#[ignore = "not ported here: DigestUtils.getDigestWithManualFallback is in blaze_exec, which depends on blaze_vfs"]
fn test_foo() {
    fs_suite::run::<Factory>("test_foo", |t: &FsTest| {
        // Instead of actually trying to access this file, a call to getxattr() should be made. We
        // intercept this call and return a fake extended attribute value, thereby causing the
        // checksum computation to be skipped entirely.
        let myfile = t.absolutize("myfile");
        let digest = get_digest_with_manual_fallback(&myfile);
        assert_eq!(digest, FAKE_DIGEST);
        GETXATTR_PATHS.with(|paths| {
            assert_eq!(
                paths.borrow().as_slice(),
                [myfile.as_fragment().get_path_string().to_owned()]
            )
        });
    });
}

mod file_system_test {
    use super::Factory;

    crate::suite_tests!(
        Factory;
        file_system_test;
        test_is_file_for_nonexisting_path,
        test_is_directory_for_nonexisting_path,
        test_is_link_for_nonexisting_path,
        test_exists_for_nonexisting_path,
        test_bad_permissions_throws_exception_on_stat_if_found,
        test_stat_if_found_returns_null_for_child_of_non_dir,
        test_create_path_relative_to_working_directory,
        test_root_is_directory,
        test_root_has_no_parent,
        test_file_exists,
        test_file_is_file,
        test_file_is_not_directory,
        test_file_is_not_symbolic_link,
        test_directory_exists,
        test_directory_is_directory,
        test_directory_is_not_file,
        test_directory_is_not_symbolic_link,
        test_symbolic_file_link_exists,
        test_symbolic_file_link_is_symbolic_link,
        test_symbolic_file_link_is_file,
        test_symbolic_file_link_is_not_directory,
        test_symbolic_dir_link_exists,
        test_symbolic_dir_link_is_symbolic_link,
        test_symbolic_dir_link_is_directory,
        test_symbolic_dir_link_is_not_file,
        test_child_of_non_directory,
        test_create_directory_is_empty,
        test_create_directory_is_only_child_in_parent,
        test_create_directory_and_parents,
        test_create_directory_and_parents_creates_empty_directory,
        test_create_directory_and_parents_is_only_child_in_parent,
        test_create_directory_and_parents_when_already_exists_succeeds,
        test_create_directory_and_parents_when_ancestor_is_file,
        test_create_directory_and_parents_when_symlink_to_dir,
        test_create_directory_and_parents_when_symlink_embedded,
        test_create_directory_at_file_fails,
        test_create_empty_file_is_empty,
        test_create_file_is_only_child_in_parent,
        test_create_directory_where_directory_already_exists,
        test_create_directory_where_file_already_exists,
        test_cannot_create_directory_without_existing_parent,
        test_cannot_create_directory_with_read_only_parent,
        test_cannot_create_file_without_existing_parent,
        test_cannot_create_file_with_read_only_parent,
        test_cannot_create_file_within_file,
        test_cannot_create_directory_within_file,
        test_create_multiple_children,
        test_get_directory_entries_throws_exception_when_run_on_file,
        test_get_directory_entries_throws_exception_for_nonexisting_path,
        test_delete_directory,
        test_delete_directory_is_not_directory,
        test_delete_directory_parent_size,
        test_delete_file,
        test_delete_file_is_not_file,
        test_delete_file_parent_size,
        test_delete_removes_correct_file,
        test_delete_non_existing_dir,
        test_delete_not_a_directory_path,
        test_delete_does_not_follow_symlink,
        test_delete_non_empty_directory_throws_exception,
        test_delete_file_with_non_writable_parent_directory_throws_exception,
        test_delete_file_with_non_executable_parent_directory_throws_exception,
        test_delete_tree_deletes_non_empty_directory,
        test_delete_tree_deletes_file,
        test_delete_tree_deletes_unreadable_directories,
        test_delete_trees_below_deletes_unreadable_directories,
        test_delete_tree_deletes_unwritable_directories,
        test_delete_trees_below_deletes_unwritable_directories,
        test_delete_tree_deletes_readable_unexecutable_directories,
        test_delete_trees_below_deletes_readable_unexecutable_directories,
        test_delete_tree_deletes_unreadable_unexecutable_directories,
        test_delete_trees_below_deletes_unreadable_unexecutable_directories,
        test_delete_tree_does_not_follow_inner_links,
        test_delete_tree_does_not_follow_top_link,
        test_delete_trees_below_deletes_contents_only,
        test_delete_trees_below_ignores_missing_top_dir,
        test_delete_trees_below_ignores_non_directories,
        test_delete_trees_below_fails_gracefully_if_tree_goes_missing,
        test_delete_trees_below_fails_gracefully_if_contents_go_missing,
        test_set_last_modified_time_32bit,
        test_set_last_modified_time_64bit,
        test_set_last_modified_time_with_sentinel,
        test_create_file_changes_time_of_directory,
        test_remove_file_changes_time_of_directory,
        test_create_file_timestamp,
        test_create_directory_timestamp,
        test_write_changes_modified_time,
        test_get_last_modified_time_throws_exception_for_nonexisting_path,
        test_get_last_change_time,
        test_file_size_throws_exception_for_nonexisting_path,
        test_file_size_after_write,
        test_file_write_and_read_as_latin1,
        test_input_and_output_stream_eof,
        test_input_and_output_stream,
        test_input_stream_permission_error,
        test_output_stream_permission_error,
        test_create_read_write_byte_channel_write([false, true]),
        test_create_read_write_byte_channel_write_after_seek,
        test_create_read_write_byte_channel_seek([0, 5, 12]),
        test_create_read_write_byte_channel_seek_hole([false, true]),
        test_create_read_write_byte_channel_seek_negative,
        test_create_read_write_byte_channel_truncate([0, 5, 12, 100]),
        test_create_read_write_byte_channel_truncate_hole([false, true]),
        test_create_read_write_byte_channel_truncate_and_seek_to_erase,
        test_create_read_write_byte_channel_truncate_negative,
        test_input_and_output_stream_append,
        test_input_and_output_stream_no_append,
        test_output_stream_concurrent_append,
        test_get_output_stream_creates_file,
        test_output_stream_throw_exception_on_directory,
        test_input_stream_throw_exception_on_directory,
        test_can_rename_file_to_unused_name,
        test_can_rename_file_to_existing_file([false, true]),
        test_can_rename_file_to_existing_symlink,
        test_can_rename_file_to_existing_symlink_to_non_writable_file,
        test_can_rename_symlink_to_existing_file([false, true]),
        test_can_rename_symlink_to_existing_symlink,
        test_can_rename_dir_to_existing_empty_dir,
        test_cant_rename_dir_to_existing_non_empty_dir,
        test_cant_rename_dir_to_existing_non_empty_dir_nothing_changed,
        test_cant_rename_dir_to_existing_file,
        test_cant_rename_dir_to_existing_file_nothing_changed,
        test_cant_rename_file_to_existing_dir,
        test_cant_rename_file_to_existing_dir_nothing_changed,
        test_cant_rename_non_existing_file,
        test_cant_rename_into_non_existing_dir,
        test_get_path_only_accepts_absolute_path,
        test_get_path_only_accepts_absolute_path_fragment,
        test_new_files_are_writable,
        test_new_files_are_readable,
        test_new_dirs_are_writable,
        test_new_dirs_are_readable,
        test_new_dirs_are_executable,
        test_cannot_get_readable_on_nonexisting_file,
        test_cannot_set_readable_on_nonexisting_file,
        test_cannot_get_writable_on_nonexisting_file,
        test_cannot_set_writable_on_nonexisting_file,
        test_cannot_get_executable_on_nonexisting_file,
        test_cannot_set_executable_on_nonexisting_file,
        test_set_readable_on_file,
        test_set_writable_on_file,
        test_set_executable_on_file,
        test_set_executable_on_directory,
        test_writing_to_read_only_file_throws_exception,
        test_reading_from_unreadable_file_throws_exception,
        test_cannot_create_file_in_read_only_directory,
        test_cannot_create_directory_in_read_only_directory,
        test_cannot_move_into_read_only_directory,
        test_cannot_move_from_read_only_directory,
        test_cannot_delete_in_read_only_directory,
        test_cannot_creat_symbolic_link_in_read_only_directory,
        test_get_digest_for_empty_file,
        test_get_digest,
        test_stat_fails_fast_on_non_existing_files,
        test_stat_nullable_fails_fast_on_non_existing_files,
        test_resolve_symlinks,
        test_resolve_dangling_symlinks,
        test_resolve_non_symlinks,
        test_readdir,
        test_create_hard_link_success,
        test_create_hard_link_neither_original_nor_link_exists,
        test_create_hard_link_original_does_not_exist_and_link_exists,
        test_create_hard_link_both_original_and_link_exist,
        test_get_nio_path_basic,
        test_get_nio_path_external_utf8,
        test_get_nio_path_internal_utf8,
        test_create_temp_directory,
        test_type_via_readdir_cache(crate::fs_suite::file_system_test::TYPE_VIA_READDIR_CACHE_ENTRIES),
    );
}
