//! Port of `InMemoryFileSystemTest`: the tests `InMemoryFileSystemTest` inherits from `FileSystemTest` and
//! `SymlinkAwareFileSystemTest` (src/test/java/com/google/devtools/build/lib/vfs), run by the
//! shared suites in `fs_suite`.

mod fs_suite;

use std::sync::Arc;

use blaze_vfs::{DigestHashFunction, FileSystemRef, InMemoryFileSystem};
use fs_suite::FsFactory;

/// `InMemoryFileSystemTest.getFreshFileSystem`: `new InMemoryFileSystem(BlazeClock.instance(), digestHashFunction)`; `BlazeClock.instance()` is the `JavaClock` that `InMemoryFileSystem::new` uses.
struct Factory;

impl FsFactory for Factory {
    // Java: src/test/java/com/google/devtools/build/lib/vfs/inmemoryfs/InMemoryFileSystemTest.java:50 InMemoryFileSystemTest.getFreshFileSystem
    fn get_fresh_file_system(digest_hash_function: DigestHashFunction) -> FileSystemRef {
        Arc::new(InMemoryFileSystem::new(digest_hash_function))
    }

    fn on_disk() -> bool {
        false
    }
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
        #[ignore = "not ported: FileSystem.createReadWriteByteChannel (SeekableByteChannel)"]
        test_create_read_write_byte_channel_write,
        #[ignore = "not ported: FileSystem.createReadWriteByteChannel (SeekableByteChannel)"]
        test_create_read_write_byte_channel_write_after_seek,
        #[ignore = "not ported: FileSystem.createReadWriteByteChannel (SeekableByteChannel)"]
        test_create_read_write_byte_channel_seek,
        #[ignore = "not ported: FileSystem.createReadWriteByteChannel (SeekableByteChannel)"]
        test_create_read_write_byte_channel_seek_hole,
        #[ignore = "not ported: FileSystem.createReadWriteByteChannel (SeekableByteChannel)"]
        test_create_read_write_byte_channel_seek_negative,
        #[ignore = "not ported: FileSystem.createReadWriteByteChannel (SeekableByteChannel)"]
        test_create_read_write_byte_channel_truncate,
        #[ignore = "not ported: FileSystem.createReadWriteByteChannel (SeekableByteChannel)"]
        test_create_read_write_byte_channel_truncate_hole,
        #[ignore = "not ported: FileSystem.createReadWriteByteChannel (SeekableByteChannel)"]
        test_create_read_write_byte_channel_truncate_and_seek_to_erase,
        #[ignore = "not ported: FileSystem.createReadWriteByteChannel (SeekableByteChannel)"]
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
        #[ignore = "not ported: FileSystem.getNioPath and FileSystem.getIoFile"]
        test_get_nio_path_basic,
        #[ignore = "not ported: FileSystem.getNioPath and FileSystem.getIoFile"]
        test_get_nio_path_external_utf8,
        #[ignore = "not ported: FileSystem.getNioPath and FileSystem.getIoFile"]
        test_get_nio_path_internal_utf8,
        test_create_temp_directory,
        test_type_via_readdir_cache(crate::fs_suite::file_system_test::TYPE_VIA_READDIR_CACHE_ENTRIES),
    );
}

mod symlink_aware_file_system_test {
    use super::Factory;

    crate::suite_tests!(
        Factory;
        symlink_aware_file_system_test;
        test_create_link_to_file,
        test_create_link_to_directory,
        test_file_canonical_path,
        test_directory_canonical_path,
        test_create_directory_where_dangling_symlink_already_exists,
        test_create_directory_where_symlink_already_exists,
        test_create_symbolic_link_from_fragment,
        test_link_to_root_resolves_correctly,
        test_link_to_fragment_containing_link_resolves_correctly,
        test_recursive_symbolic_link,
        test_mutually_recursive_symbolic_links,
        test_resolve_symbolic_links_enoent,
        test_resolve_symbolic_links_enotdir,
        test_resolve_symbolic_links_with_uplevel_refs,
        test_read_symbolic_link,
        test_cannot_create_symbolic_link_with_read_only_parent,
        test_can_create_dangling_link,
        test_cannot_create_symbolic_link_without_parent,
        test_create_symbolic_link_where_nothing_exists,
        test_create_symbolic_link_where_directory_already_exists,
        test_create_symbolic_link_where_file_already_exists,
        test_create_symbolic_link_where_dangling_symlink_already_exists,
        test_create_symbolic_link_where_symlink_already_exists,
        test_delete_link,
        test_link_followed_to_directory,
        test_dangling_link_is_no_file,
        test_write_on_link_changes_file,
        test_exists_with_symlinks,
        test_is_directory_with_symlinks,
        test_is_file_with_symlinks,
        test_get_directory_entries_on_link_to_directory,
        test_files_of_linked_directories,
        test_directories_of_linked_directories,
        test_directories_of_linked_directories_of_linked_directories,
        test_reading_file_from_linked_directory,
        test_creating_file_in_linked_directory,
        #[ignore = "not ported: FileSystem.getNioPath and FileSystem.getIoFile"]
        test_utf8_symlink,
    );
}
