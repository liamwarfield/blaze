//! Port of `UnixFileSystemTest`: the tests `UnixFileSystemTest` inherits from `FileSystemTest` and
//! `SymlinkAwareFileSystemTest` (src/test/java/com/google/devtools/build/lib/vfs), run by the
//! shared suites in `fs_suite`, and its own tests (`unix_file_system_test`).

mod fs_suite;

use blaze_vfs::{DigestHashFunction, FileSystemRef, UnixFileSystem};
use fs_suite::FsFactory;

/// `UnixFileSystemTest.getFreshFileSystem`: `new UnixFileSystem(digestHashFunction, /* hashAttributeName= */ "")`.
struct Factory;

impl FsFactory for Factory {
    // Java: src/test/java/com/google/devtools/build/lib/unix/UnixFileSystemTest.java:43 UnixFileSystemTest.getFreshFileSystem
    fn get_fresh_file_system(digest_hash_function: DigestHashFunction) -> FileSystemRef {
        UnixFileSystem::create(digest_hash_function)
    }

    fn on_disk() -> bool {
        true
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
        test_utf8_symlink,
    );
}

/// `UnixFileSystemTest`'s own tests, on the fixture of `FileSystemTest`.
mod unix_file_system_test {
    use std::io::{Read, Write};
    use std::sync::{Arc, Barrier, mpsc};

    use blaze_util::thread_interrupt::{ThreadInterrupt, is_current_interrupted};
    use blaze_vfs::unix_file_system::mkfifo;
    use blaze_vfs::{Dirent, DirentType, Symlinks};

    use super::Factory;
    use crate::fs_suite::{
        self, assert_contains_exactly, assert_file_access_exception, assert_io_error,
        create_empty_file, read_content_as_latin1, write_content_as_latin1,
    };

    /// `assertThat(dirents).containsExactly(expected...)`: in any order.
    fn assert_dirents_exactly(actual: Vec<Dirent>, expected: &[Dirent]) {
        assert_eq!(actual.len(), expected.len(), "{actual:?}");
        for e in expected {
            assert!(actual.contains(e), "{actual:?} lacks {e:?}");
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/unix/UnixFileSystemTest.java:55 UnixFileSystemTest.testPermissions
    #[test]
    fn test_permissions() {
        fs_suite::run::<Factory>("test_permissions", |t| {
            let file = t.absolutize("file");
            create_empty_file(&file).unwrap();
            for bits in 0..=0o777u32 {
                let msg = format!("for permissions 0{bits:o}");
                file.chmod(bits).unwrap();
                assert_eq!(file.stat().unwrap().get_permissions(), bits, "{msg}");
                assert_eq!(file.is_readable().unwrap(), (bits & 0o400) != 0, "{msg}");
                assert_eq!(file.is_writable().unwrap(), (bits & 0o200) != 0, "{msg}");
                assert_eq!(file.is_executable().unwrap(), (bits & 0o100) != 0, "{msg}");
            }
        });
    }

    // Java: src/test/java/com/google/devtools/build/lib/unix/UnixFileSystemTest.java:69 UnixFileSystemTest.testPermissionsError
    #[test]
    fn test_permissions_error() {
        fs_suite::run::<Factory>("test_permissions_error", |t| {
            let file = t.absolutize("/");
            assert_io_error(file.chmod(0o777));
        });
    }

    // Java: src/test/java/com/google/devtools/build/lib/unix/UnixFileSystemTest.java:75 UnixFileSystemTest.testCircularSymlinkFound
    #[test]
    fn test_circular_symlink_found() {
        fs_suite::run::<Factory>("test_circular_symlink_found", |t| {
            let link_a = t.absolutize("link-a");
            let link_b = t.absolutize("link-b");
            link_a.create_symbolic_link(&link_b).unwrap();
            link_b.create_symbolic_link(&link_a).unwrap();
            assert!(!link_a.exists_with(Symlinks::Follow));
            assert_io_error(link_a.stat_if_found(Symlinks::Follow));
        });
    }

    // Java: src/test/java/com/google/devtools/build/lib/unix/UnixFileSystemTest.java:85 UnixFileSystemTest.testIsSpecialFile
    #[test]
    fn test_is_special_file() {
        fs_suite::run::<Factory>("test_is_special_file", |t| {
            let regular = t.absolutize("regular");
            let fifo = t.absolutize("fifo");
            create_empty_file(&regular).unwrap();
            mkfifo(fifo.get_path_string(), 0o777).unwrap();

            assert!(regular.is_file());
            assert!(!regular.is_special_file());
            assert!(regular.stat().unwrap().is_file());
            assert!(!regular.stat().unwrap().is_special_file());
            assert!(fifo.is_file());
            assert!(fifo.is_special_file());
            assert!(fifo.stat().unwrap().is_file());
            assert!(fifo.stat().unwrap().is_special_file());
        });
    }

    // Java: src/test/java/com/google/devtools/build/lib/unix/UnixFileSystemTest.java:102 UnixFileSystemTest.testReaddirSpecialFile
    #[test]
    fn test_readdir_special_file() {
        fs_suite::run::<Factory>("test_readdir_special_file", |t| {
            let dir = t.absolutize("dir");
            let symlink = dir.get_child("symlink");
            let fifo = dir.get_child("fifo");
            dir.create_directory_and_parents().unwrap();
            t.create_symbolic_link_to_fragment(&symlink, fifo.as_fragment())
                .unwrap();
            mkfifo(fifo.get_path_string(), 0o777).unwrap();

            assert_contains_exactly(dir.get_directory_entries().unwrap(), &[&symlink, &fifo]);

            assert_dirents_exactly(
                dir.readdir(Symlinks::Nofollow).unwrap(),
                &[
                    Dirent::new("symlink", DirentType::Symlink),
                    Dirent::new("fifo", DirentType::Unknown),
                ],
            );

            assert_dirents_exactly(
                dir.readdir(Symlinks::Follow).unwrap(),
                &[
                    Dirent::new("symlink", DirentType::Unknown),
                    Dirent::new("fifo", DirentType::Unknown),
                ],
            );
        });
    }

    // Java: src/test/java/com/google/devtools/build/lib/unix/UnixFileSystemTest.java:122 UnixFileSystemTest.testReaddirPermissionError
    #[test]
    fn test_readdir_permission_error() {
        fs_suite::run::<Factory>("test_readdir_permission_error", |t| {
            let dir = t.absolutize("dir");
            dir.create_directory_and_parents().unwrap();
            dir.chmod(0o333).unwrap(); // unreadable

            assert_file_access_exception(dir.get_directory_entries());
            assert_file_access_exception(dir.readdir(Symlinks::Nofollow));
        });
    }

    /// Java guards a JDK 25 change: `FileInputStream.transferTo(FileOutputStream)` closes the
    /// streams' channels when the thread's interrupt bit is set. Blaze's interrupt bit is
    /// `blaze_util::thread_interrupt`; the test checks the same things: the copy succeeds with the
    /// bit set, the bit stays set, and both streams are still open afterwards (`getChannel().isOpen()`:
    /// the input still reads, at its end, and the output still flushes).
    // Java: src/test/java/com/google/devtools/build/lib/unix/UnixFileSystemTest.java:132 UnixFileSystemTest.testTransferToWorksWhenCallingThreadHasInterruptBitSet
    #[test]
    fn test_transfer_to_works_when_calling_thread_has_interrupt_bit_set() {
        fs_suite::run::<Factory>(
            "test_transfer_to_works_when_calling_thread_has_interrupt_bit_set",
            |t| {
                let src = t.absolutize("src");
                let dst = t.absolutize("dst");

                // FileSystemUtils.writeContent(src, UTF_8, "hello world"): ASCII, so Latin-1 too.
                write_content_as_latin1(&src, "hello world").unwrap();

                let ready = Arc::new(Barrier::new(2));
                let (handle_sender, handle_receiver) = mpsc::channel();
                let thread = {
                    let (src, dst, ready) = (src.clone(), dst.clone(), Arc::clone(&ready));
                    std::thread::spawn(move || {
                        handle_sender.send(ThreadInterrupt::current()).unwrap();
                        let mut input = src.get_input_stream().unwrap();
                        let mut out = dst.get_output_stream().unwrap();
                        // Uninterruptibles.awaitUninterruptibly(ready)
                        ready.wait();
                        assert!(is_current_interrupted());
                        std::io::copy(&mut input, &mut out).unwrap();
                        assert!(is_current_interrupted());
                        assert_eq!(input.read(&mut [0u8; 1]).unwrap(), 0);
                        out.flush().unwrap();
                    })
                };

                // thread.start(); thread.interrupt(); ready.countDown(); thread.join()
                handle_receiver.recv().unwrap().interrupt();
                ready.wait();
                if let Err(caught_exception) = thread.join() {
                    std::panic::resume_unwind(caught_exception);
                }
                assert!(dst.exists());
                assert_eq!(read_content_as_latin1(&dst).unwrap(), "hello world");
            },
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/unix/UnixFileSystemTest.java:169 UnixFileSystemTest.testInputStreamIsFileInputStream
    #[test]
    #[ignore = "not applicable (root's ruling 2026-12-13, row in docs/not-ported.md): asserts the JVM class of the stream; `assertThat(in).isInstanceOf(FileInputStream.class)`; Path::get_input_stream returns an opaque Box<dyn Read + Send> with no runtime class, and the Java callers' `instanceof FileInputStream` branches (DiskCacheClient.syncFile, ChunkedBlobUploader, HttpCacheClient) are ported without the class test"]
    fn test_input_stream_is_file_input_stream() {
        fs_suite::run::<Factory>("test_input_stream_is_file_input_stream", |t| {
            let _in = t.x_file.get_input_stream().unwrap();
        });
    }

    // Java: src/test/java/com/google/devtools/build/lib/unix/UnixFileSystemTest.java:176 UnixFileSystemTest.testOutputStreamIsFileOutputStream
    #[test]
    #[ignore = "not applicable (root's ruling 2026-12-13, row in docs/not-ported.md): asserts the JVM class of the stream; `assertThat(out).isInstanceOf(FileOutputStream.class)`; Path::get_output_stream returns an opaque Box<dyn Write + Send> with no runtime class, and the Java callers' `instanceof FileOutputStream` branches (DiskCacheClient, LazyFileOutputStream.syncIfPossible) are ported without the class test"]
    fn test_output_stream_is_file_output_stream() {
        fs_suite::run::<Factory>("test_output_stream_is_file_output_stream", |t| {
            let _out = t.x_file.get_output_stream().unwrap();
        });
    }
}
