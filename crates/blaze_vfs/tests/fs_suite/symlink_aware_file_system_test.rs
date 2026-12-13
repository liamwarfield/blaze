//! The test methods of `SymlinkAwareFileSystemTest`, in Java order. Its fixture
//! (`createSymbolicLinks`) is part of [`FsTest`].

use blaze_util::string_encoding::unicode_to_internal;
use blaze_vfs::{FileSystemExt, Path, PathFragment, Symlinks, java_exception_class};

use super::{
    FsTest, assert_contains_exactly, assert_file_not_found, assert_io_error, assert_java_exception,
    create_empty_file, read_content, read_content_as_latin1, write_content,
    write_content_as_latin1,
};

fn supports_symlinks(t: &FsTest, path: &Path) -> bool {
    t.test_fs
        .supports_symbolic_links_natively(path.as_fragment())
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:66 SymlinkAwareFileSystemTest.testCreateLinkToFile
pub fn test_create_link_to_file(t: &FsTest) {
    let new_path = t.x_empty_directory.get_child("new-file");
    create_empty_file(&new_path).unwrap();

    let link_path = t.x_empty_directory.get_child("some-link");

    t.create_symbolic_link(&link_path, &new_path).unwrap();

    assert!(link_path.is_symbolic_link());

    assert!(link_path.is_file());
    assert!(!link_path.is_file_with(Symlinks::Nofollow));
    assert!(link_path.is_file_with(Symlinks::Follow));

    assert!(!link_path.is_directory());
    assert!(!link_path.is_directory_with(Symlinks::Nofollow));
    assert!(!link_path.is_directory_with(Symlinks::Follow));

    if supports_symlinks(t, &link_path) {
        assert_eq!(
            link_path.get_file_size_with(Symlinks::Nofollow).unwrap(),
            new_path.to_string().encode_utf16().count() as i64
        );
        assert_eq!(
            link_path.get_file_size().unwrap(),
            new_path.get_file_size_with(Symlinks::Nofollow).unwrap()
        );
    }
    let parent = link_path.get_parent_directory().unwrap();
    assert_eq!(parent.get_directory_entries().unwrap().len(), 2);
    assert_contains_exactly(
        parent.get_directory_entries().unwrap(),
        &[&new_path, &link_path],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:94 SymlinkAwareFileSystemTest.testCreateLinkToDirectory
pub fn test_create_link_to_directory(t: &FsTest) {
    let new_path = t.x_empty_directory.get_child("new-file");
    new_path.create_directory().unwrap();

    let link_path = t.x_empty_directory.get_child("some-link");

    t.create_symbolic_link(&link_path, &new_path).unwrap();

    assert!(link_path.is_symbolic_link());
    assert!(!link_path.is_file());
    assert!(link_path.is_directory());
    let parent = link_path.get_parent_directory().unwrap();
    assert_eq!(parent.get_directory_entries().unwrap().len(), 2);
    assert_contains_exactly(
        parent.get_directory_entries().unwrap(),
        &[&new_path, &link_path],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:111 SymlinkAwareFileSystemTest.testFileCanonicalPath
pub fn test_file_canonical_path(t: &FsTest) {
    let new_path = t.absolutize("new-file");
    create_empty_file(&new_path).unwrap();
    let new_path = new_path.resolve_symbolic_links().unwrap();

    let link1 = t.absolutize("some-link");
    let link2 = t.absolutize("some-link2");

    t.create_symbolic_link(&link1, &new_path).unwrap();
    t.create_symbolic_link(&link2, &link1).unwrap();

    assert_canonical_paths_match(&new_path, &link1, &link2);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:126 SymlinkAwareFileSystemTest.testDirectoryCanonicalPath
pub fn test_directory_canonical_path(t: &FsTest) {
    let new_path = t.absolutize("new-folder");
    new_path.create_directory().unwrap();
    let new_path = new_path.resolve_symbolic_links().unwrap();

    let new_file = new_path.get_child("file");
    create_empty_file(&new_file).unwrap();

    let link1 = t.absolutize("some-link");
    let link2 = t.absolutize("some-link2");

    t.create_symbolic_link(&link1, &new_path).unwrap();
    t.create_symbolic_link(&link2, &link1).unwrap();

    let link_file1 = link1.get_child("file");
    let link_file2 = link2.get_child("file");

    assert_canonical_paths_match(&new_file, &link_file1, &link_file2);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:146 SymlinkAwareFileSystemTest.assertCanonicalPathsMatch
fn assert_canonical_paths_match(new_path: &Path, link1: &Path, link2: &Path) {
    assert_eq!(&link1.resolve_symbolic_links().unwrap(), new_path);
    assert_eq!(&link2.resolve_symbolic_links().unwrap(), new_path);
}

//
//  createDirectory
//

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:157 SymlinkAwareFileSystemTest.testCreateDirectoryWhereDanglingSymlinkAlreadyExists
pub fn test_create_directory_where_dangling_symlink_already_exists(t: &FsTest) {
    let e = assert_io_error(t.x_dangling_link.create_directory());
    assert_eq!(
        e.to_string(),
        format!("{} (File exists)", t.x_dangling_link)
    );
    assert!(t.x_dangling_link.is_symbolic_link()); // still a symbolic link
    assert!(!t.x_dangling_link.is_directory_with(Symlinks::Follow)); // link still dangles
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:165 SymlinkAwareFileSystemTest.testCreateDirectoryWhereSymlinkAlreadyExists
pub fn test_create_directory_where_symlink_already_exists(t: &FsTest) {
    let e = assert_io_error(t.x_link_to_directory.create_directory());
    assert_eq!(
        e.to_string(),
        format!("{} (File exists)", t.x_link_to_directory)
    );
    assert!(t.x_link_to_directory.is_symbolic_link()); // still a symbolic link
    assert!(t.x_link_to_directory.is_directory_with(Symlinks::Follow)); // link still points to dir
}

//  createSymbolicLink(PathFragment)

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:175 SymlinkAwareFileSystemTest.testCreateSymbolicLinkFromFragment
pub fn test_create_symbolic_link_from_fragment(t: &FsTest) {
    let link_targets = [
        "foo",
        "foo/bar",
        ".",
        "..",
        "../foo",
        "../../foo",
        "../../../../../../../../../../../../../../../../../../../../../foo",
        "/foo",
        "/foo/bar",
        "/..",
        "/foo/../bar",
    ];
    let link_path = t.absolutize("link");
    for link_target in link_targets {
        let relative = PathFragment::create(link_target);
        link_path.delete().unwrap();
        t.create_symbolic_link_to_fragment(&link_path, &relative)
            .unwrap();
        if supports_symlinks(t, &link_path) {
            assert_eq!(
                link_path.get_file_size_with(Symlinks::Nofollow).unwrap(),
                relative.get_safe_path_string().encode_utf16().count() as i64
            );
            assert_eq!(link_path.read_symbolic_link().unwrap(), relative);
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:203 SymlinkAwareFileSystemTest.testLinkToRootResolvesCorrectly
pub fn test_link_to_root_resolves_correctly(t: &FsTest) {
    // OS.getCurrent() is never Windows: Blaze runs on Linux only.
    let root_path = t.test_fs.get_path("/");

    // Do nothing on an IOException. This is a real FS, and we don't have permission.
    let _ = root_path.get_child("testDir").create_directory();

    let link_path = t.absolutize("link");
    t.create_symbolic_link(&link_path, &root_path).unwrap();

    // resolveSymbolicLinks requires an existing path:
    assert_file_not_found(link_path.get_relative_str("test").resolve_symbolic_links());

    // The path may not be a symlink, neither on Darwin nor on Linux.
    let mut non_link_entry = None;
    for child in t
        .test_fs
        .get_directory_entries(root_path.as_fragment())
        .unwrap()
    {
        let p = root_path.get_child(&child);
        if !p.is_symbolic_link() && p.is_directory() {
            non_link_entry = Some(p.get_base_name().to_owned());
            break;
        }
    }

    let non_link_entry = non_link_entry.expect("nonLinkEntry is not null");
    let root_child = t.test_fs.get_path(&format!("/{non_link_entry}"));
    assert_eq!(
        link_path
            .get_relative_str(&non_link_entry)
            .resolve_symbolic_links()
            .unwrap(),
        root_child
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:239 SymlinkAwareFileSystemTest.testLinkToFragmentContainingLinkResolvesCorrectly
pub fn test_link_to_fragment_containing_link_resolves_correctly(t: &FsTest) {
    let link1 = t.absolutize("link1");
    let link1target = PathFragment::create("link2/foo");
    let link2 = t.absolutize("link2");
    let link2target = &t.x_non_empty_directory;

    t.create_symbolic_link_to_fragment(&link1, &link1target)
        .unwrap(); // ln -s link2/foo link1
    t.create_symbolic_link(&link2, link2target).unwrap(); // ln -s xNonEmptyDirectory link2
    // link1 --> xNonEmptyDirectory/foo
    assert_eq!(
        link2target.get_relative_str("foo"),
        link1.resolve_symbolic_links().unwrap()
    );
}

//
//  readSymbolicLink / resolveSymbolicLinks
//

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:256 SymlinkAwareFileSystemTest.testRecursiveSymbolicLink
pub fn test_recursive_symbolic_link(t: &FsTest) {
    let link = t.absolutize("recursive-link");
    t.create_symbolic_link(&link, &link).unwrap();

    if supports_symlinks(t, &link) {
        let e = assert_io_error(link.resolve_symbolic_links());
        assert_eq!(
            e.to_string(),
            format!("{link} (Too many levels of symbolic links)")
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:267 SymlinkAwareFileSystemTest.testMutuallyRecursiveSymbolicLinks
pub fn test_mutually_recursive_symbolic_links(t: &FsTest) {
    let link1 = t.absolutize("link1");
    let link2 = t.absolutize("link2");
    t.create_symbolic_link(&link2, &link1).unwrap();
    t.create_symbolic_link(&link1, &link2).unwrap();

    if supports_symlinks(t, &link1) {
        let e = assert_io_error(link1.resolve_symbolic_links());
        assert_eq!(
            e.to_string(),
            format!("{link1} (Too many levels of symbolic links)")
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:280 SymlinkAwareFileSystemTest.testResolveSymbolicLinksENOENT
pub fn test_resolve_symbolic_links_enoent(t: &FsTest) {
    if supports_symlinks(t, &t.x_dangling_link) {
        let e = assert_io_error(t.x_dangling_link.resolve_symbolic_links());
        assert!(
            e.to_string()
                .ends_with(&format!("{} (No such file or directory)", t.x_nothing)),
            "{e}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:288 SymlinkAwareFileSystemTest.testResolveSymbolicLinksENOTDIR
pub fn test_resolve_symbolic_links_enotdir(t: &FsTest) {
    let bad_link_target = t.x_file.get_child("bad"); // parent is not a directory!
    let bad_link = t.absolutize("badLink");
    if supports_symlinks(t, &bad_link) {
        t.create_symbolic_link(&bad_link, &bad_link_target).unwrap();
        assert_io_error(bad_link.resolve_symbolic_links());
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:298 SymlinkAwareFileSystemTest.testResolveSymbolicLinksWithUplevelRefs
pub fn test_resolve_symbolic_links_with_uplevel_refs(t: &FsTest) {
    if supports_symlinks(t, &t.x_link_to_file) {
        // Create a series of links that refer to xFile as ./xFile,
        // ./../foo/xFile, ./../../bar/foo/xFile, etc.  They should all resolve
        // to xFile.
        let mut ancestor = t.x_file.clone();
        let mut prefix = String::from("./");
        while let Some(parent) = ancestor.get_parent_directory() {
            ancestor = parent;
            t.x_link_to_file.delete().unwrap();
            t.create_symbolic_link_to_fragment(
                &t.x_link_to_file,
                &PathFragment::create(&format!("{prefix}{}", t.x_file.relative_to(&ancestor))),
            )
            .unwrap();
            assert_eq!(t.x_link_to_file.resolve_symbolic_links().unwrap(), t.x_file);

            prefix.push_str("../");
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:316 SymlinkAwareFileSystemTest.testReadSymbolicLink
pub fn test_read_symbolic_link(t: &FsTest) {
    if supports_symlinks(t, &t.x_dangling_link) {
        assert_eq!(
            t.x_dangling_link.read_symbolic_link().unwrap().to_string(),
            t.x_nothing.to_string()
        );
    }

    assert_eq!(
        t.x_link_to_file.read_symbolic_link().unwrap().to_string(),
        t.x_file.to_string()
    );

    assert_eq!(
        t.x_link_to_directory
            .read_symbolic_link()
            .unwrap()
            .to_string(),
        t.x_empty_directory.to_string()
    );

    let nase = assert_java_exception(
        t.x_file.read_symbolic_link(),
        java_exception_class::NOT_A_SYMLINK_EXCEPTION,
    );
    assert_eq!(nase.to_string(), format!("{} is not a symlink", t.x_file));

    let fnfe = assert_file_not_found(t.x_nothing.read_symbolic_link());
    assert!(
        fnfe.to_string()
            .ends_with(&format!("{} (No such file or directory)", t.x_nothing)),
        "{fnfe}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:336 SymlinkAwareFileSystemTest.testCannotCreateSymbolicLinkWithReadOnlyParent
pub fn test_cannot_create_symbolic_link_with_read_only_parent(t: &FsTest) {
    t.x_empty_directory.set_writable(false).unwrap();
    let x_child_of_readonly_dir = t.x_empty_directory.get_child("x");
    if supports_symlinks(t, &x_child_of_readonly_dir) {
        let e = assert_io_error(x_child_of_readonly_dir.create_symbolic_link(&t.x_nothing));
        assert!(
            e.to_string()
                .ends_with(&format!("{x_child_of_readonly_dir} (Permission denied)")),
            "{e}"
        );
    }
}

//
// createSymbolicLink
//

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:352 SymlinkAwareFileSystemTest.testCanCreateDanglingLink
pub fn test_can_create_dangling_link(t: &FsTest) {
    let new_path = t.absolutize("non-existing-dir/new-file");
    let some_link = t.absolutize("dangling-link");
    t.create_symbolic_link(&some_link, &new_path).unwrap();
    assert!(some_link.is_symbolic_link());
    assert!(some_link.exists_with(Symlinks::Nofollow)); // the link itself exists
    assert!(!some_link.exists()); // ...but the referent doesn't
    if supports_symlinks(t, &some_link) {
        let e = assert_file_not_found(some_link.resolve_symbolic_links());
        assert!(
            e.to_string().ends_with(&format!(
                "{} (No such file or directory)",
                new_path.get_parent_directory().unwrap()
            )),
            "{e}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:369 SymlinkAwareFileSystemTest.testCannotCreateSymbolicLinkWithoutParent
pub fn test_cannot_create_symbolic_link_without_parent(t: &FsTest) {
    let x_child_of_missing_dir = t.x_nothing.get_child("x");
    if supports_symlinks(t, &x_child_of_missing_dir) {
        let e = assert_file_not_found(x_child_of_missing_dir.create_symbolic_link(&t.x_file));
        assert!(
            e.to_string().ends_with(" (No such file or directory)"),
            "{e}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:380 SymlinkAwareFileSystemTest.testCreateSymbolicLinkWhereNothingExists
pub fn test_create_symbolic_link_where_nothing_exists(t: &FsTest) {
    t.create_symbolic_link(&t.x_nothing, &t.x_file).unwrap();
    assert!(t.x_nothing.is_symbolic_link());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:386 SymlinkAwareFileSystemTest.testCreateSymbolicLinkWhereDirectoryAlreadyExists
pub fn test_create_symbolic_link_where_directory_already_exists(t: &FsTest) {
    let e = assert_io_error(t.create_symbolic_link(&t.x_empty_directory, &t.x_file));
    assert!(
        e.to_string()
            .ends_with(&format!("{} (File exists)", t.x_empty_directory)),
        "{e}"
    );
    assert!(t.x_empty_directory.is_directory_with(Symlinks::Nofollow));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:394 SymlinkAwareFileSystemTest.testCreateSymbolicLinkWhereFileAlreadyExists
pub fn test_create_symbolic_link_where_file_already_exists(t: &FsTest) {
    let e = assert_io_error(t.create_symbolic_link(&t.x_file, &t.x_empty_directory));
    assert!(
        e.to_string()
            .ends_with(&format!("{} (File exists)", t.x_file)),
        "{e}"
    );
    assert!(t.x_file.is_file_with(Symlinks::Nofollow));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:402 SymlinkAwareFileSystemTest.testCreateSymbolicLinkWhereDanglingSymlinkAlreadyExists
pub fn test_create_symbolic_link_where_dangling_symlink_already_exists(t: &FsTest) {
    let e = assert_io_error(t.create_symbolic_link(&t.x_dangling_link, &t.x_file));
    assert!(
        e.to_string()
            .ends_with(&format!("{} (File exists)", t.x_dangling_link)),
        "{e}"
    );
    assert!(t.x_dangling_link.is_symbolic_link()); // still a symbolic link
    assert!(!t.x_dangling_link.is_directory()); // link still dangles
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:410 SymlinkAwareFileSystemTest.testCreateSymbolicLinkWhereSymlinkAlreadyExists
pub fn test_create_symbolic_link_where_symlink_already_exists(t: &FsTest) {
    let e = assert_io_error(t.create_symbolic_link(&t.x_link_to_directory, &t.x_nothing));
    assert!(
        e.to_string()
            .ends_with(&format!("{} (File exists)", t.x_link_to_directory)),
        "{e}"
    );
    assert!(t.x_link_to_directory.is_symbolic_link()); // still a symbolic link
    assert!(t.x_link_to_directory.is_directory()); // link still points to dir
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:419 SymlinkAwareFileSystemTest.testDeleteLink
pub fn test_delete_link(t: &FsTest) {
    let new_path = t.x_empty_directory.get_child("new-file");
    let some_link = t.x_empty_directory.get_child("a-link");
    create_empty_file(&new_path).unwrap();
    t.create_symbolic_link(&some_link, &new_path).unwrap();

    assert_eq!(
        t.x_empty_directory.get_directory_entries().unwrap().len(),
        2
    );

    assert!(some_link.delete().unwrap());
    assert_eq!(
        t.x_empty_directory.get_directory_entries().unwrap().len(),
        1
    );

    assert_contains_exactly(
        t.x_empty_directory.get_directory_entries().unwrap(),
        &[&new_path],
    );
}

// Testing the links
// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:435 SymlinkAwareFileSystemTest.testLinkFollowedToDirectory
pub fn test_link_followed_to_directory(t: &FsTest) {
    let the_directory = t.absolutize("foo/");
    assert!(the_directory.create_directory().unwrap());
    let new_path1 = t.absolutize("foo/new-file-1");
    let new_path2 = t.absolutize("foo/new-file-2");
    let new_path3 = t.absolutize("foo/new-file-3");

    create_empty_file(&new_path1).unwrap();
    create_empty_file(&new_path2).unwrap();
    create_empty_file(&new_path3).unwrap();

    let link_path = t.absolutize("link");
    t.create_symbolic_link(&link_path, &the_directory).unwrap();

    let result_path1 = t.absolutize("link/new-file-1");
    let result_path2 = t.absolutize("link/new-file-2");
    let result_path3 = t.absolutize("link/new-file-3");
    assert_contains_exactly(
        link_path.get_directory_entries().unwrap(),
        &[&result_path1, &result_path2, &result_path3],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:457 SymlinkAwareFileSystemTest.testDanglingLinkIsNoFile
pub fn test_dangling_link_is_no_file(t: &FsTest) {
    let new_path1 = t.absolutize("new-file-1");
    let new_path2 = t.absolutize("new-file-2");
    create_empty_file(&new_path1).unwrap();
    assert!(new_path2.create_directory().unwrap());

    let link_path1 = t.absolutize("link1");
    let link_path2 = t.absolutize("link2");
    t.create_symbolic_link(&link_path1, &new_path1).unwrap();
    t.create_symbolic_link(&link_path2, &new_path2).unwrap();

    new_path1.delete().unwrap();
    new_path2.delete().unwrap();

    assert!(!link_path1.is_file());
    assert!(!link_path2.is_directory());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:476 SymlinkAwareFileSystemTest.testWriteOnLinkChangesFile
pub fn test_write_on_link_changes_file(t: &FsTest) {
    let test_file = t.absolutize("test-file");
    create_empty_file(&test_file).unwrap();
    let test_data = "abc19";

    let test_link = t.absolutize("a-link");
    t.create_symbolic_link(&test_link, &test_file).unwrap();

    write_content_as_latin1(&test_link, test_data).unwrap();
    let result_data = read_content_as_latin1(&test_file).unwrap();

    assert_eq!(result_data, test_data);
}

//
// Symlink tests:
//

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:496 SymlinkAwareFileSystemTest.testExistsWithSymlinks
pub fn test_exists_with_symlinks(t: &FsTest) {
    let a = t.absolutize("a");
    let b = t.absolutize("b");
    create_empty_file(&b).unwrap();
    t.create_symbolic_link(&a, &b).unwrap(); // ln -sf "b" "a"
    assert!(a.exists()); // = exists(FOLLOW)
    assert!(b.exists()); // = exists(FOLLOW)
    assert!(a.exists_with(Symlinks::Follow));
    assert!(b.exists_with(Symlinks::Follow));
    assert!(a.exists_with(Symlinks::Nofollow));
    assert!(b.exists_with(Symlinks::Nofollow));
    b.delete().unwrap(); // "a" is now a dangling link
    assert!(!a.exists()); // = exists(FOLLOW)
    assert!(!b.exists()); // = exists(FOLLOW)
    assert!(!a.exists_with(Symlinks::Follow));
    assert!(!b.exists_with(Symlinks::Follow));

    assert!(a.exists_with(Symlinks::Nofollow)); // symlink still exists
    assert!(!b.exists_with(Symlinks::Nofollow));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:518 SymlinkAwareFileSystemTest.testIsDirectoryWithSymlinks
pub fn test_is_directory_with_symlinks(t: &FsTest) {
    let a = t.absolutize("a");
    let b = t.absolutize("b");
    b.create_directory().unwrap();
    t.create_symbolic_link(&a, &b).unwrap(); // ln -sf "b" "a"
    assert!(a.is_directory()); // = isDirectory(FOLLOW)
    assert!(b.is_directory()); // = isDirectory(FOLLOW)
    assert!(a.is_directory_with(Symlinks::Follow));
    assert!(b.is_directory_with(Symlinks::Follow));
    assert!(!a.is_directory_with(Symlinks::Nofollow)); // it's a link!
    assert!(b.is_directory_with(Symlinks::Nofollow));
    b.delete().unwrap(); // "a" is now a dangling link
    assert!(!a.is_directory()); // = isDirectory(FOLLOW)
    assert!(!b.is_directory()); // = isDirectory(FOLLOW)
    assert!(!a.is_directory_with(Symlinks::Follow));
    assert!(!b.is_directory_with(Symlinks::Follow));
    assert!(!a.is_directory_with(Symlinks::Nofollow));
    assert!(!b.is_directory_with(Symlinks::Nofollow));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:539 SymlinkAwareFileSystemTest.testIsFileWithSymlinks
pub fn test_is_file_with_symlinks(t: &FsTest) {
    let a = t.absolutize("a");
    let b = t.absolutize("b");
    create_empty_file(&b).unwrap();
    t.create_symbolic_link(&a, &b).unwrap(); // ln -sf "b" "a"
    assert!(a.is_file()); // = isFile(FOLLOW)
    assert!(b.is_file()); // = isFile(FOLLOW)
    assert!(a.is_file_with(Symlinks::Follow));
    assert!(b.is_file_with(Symlinks::Follow));
    assert!(!a.is_file_with(Symlinks::Nofollow)); // it's a link!
    assert!(b.is_file_with(Symlinks::Nofollow));
    b.delete().unwrap(); // "a" is now a dangling link
    assert!(!a.is_file()); // = isFile()
    assert!(!b.is_file()); // = isFile()
    assert!(!a.is_file());
    assert!(!b.is_file());
    assert!(!a.is_file_with(Symlinks::Nofollow));
    assert!(!b.is_file_with(Symlinks::Nofollow));
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:560 SymlinkAwareFileSystemTest.testGetDirectoryEntriesOnLinkToDirectory
pub fn test_get_directory_entries_on_link_to_directory(t: &FsTest) {
    let foo_alias = t.x_nothing.get_child("foo");
    t.create_symbolic_link(&t.x_nothing, &t.x_non_empty_directory)
        .unwrap();
    let dirents = t.x_nothing.get_directory_entries().unwrap();
    assert_contains_exactly(dirents, &[&foo_alias]);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:568 SymlinkAwareFileSystemTest.testFilesOfLinkedDirectories
pub fn test_files_of_linked_directories(t: &FsTest) {
    let child = t.x_empty_directory.get_child("child");
    let alias_to_child = t.x_link_to_directory.get_child("child");

    assert!(!alias_to_child.exists());
    create_empty_file(&child).unwrap();
    assert!(alias_to_child.exists());
    assert!(alias_to_child.is_file());
    assert!(!alias_to_child.is_directory());

    validate_linked_reference_obeys_read_only(&child, &alias_to_child);
    validate_linked_reference_obeys_executable(&child, &alias_to_child);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:583 SymlinkAwareFileSystemTest.testDirectoriesOfLinkedDirectories
pub fn test_directories_of_linked_directories(t: &FsTest) {
    let child_dir = t.x_empty_directory.get_child("childDir");
    let link_to_child_dir = t.x_link_to_directory.get_child("childDir");

    assert!(!link_to_child_dir.exists());
    child_dir.create_directory().unwrap();
    assert!(link_to_child_dir.exists());
    assert!(link_to_child_dir.is_directory());
    assert!(!link_to_child_dir.is_file());

    validate_linked_reference_obeys_read_only(&child_dir, &link_to_child_dir);
    validate_linked_reference_obeys_executable(&child_dir, &link_to_child_dir);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:598 SymlinkAwareFileSystemTest.testDirectoriesOfLinkedDirectoriesOfLinkedDirectories
pub fn test_directories_of_linked_directories_of_linked_directories(t: &FsTest) {
    let child_dir = t.x_empty_directory.get_child("childDir");
    let link_to_link_to_directory = t.absolutize("xLinkToLinkToDirectory");
    t.create_symbolic_link(&link_to_link_to_directory, &t.x_link_to_directory)
        .unwrap();
    let link_to_child_dir = link_to_link_to_directory.get_child("childDir");

    assert!(!link_to_child_dir.exists());
    child_dir.create_directory().unwrap();
    assert!(link_to_child_dir.exists());
    assert!(link_to_child_dir.is_directory());
    assert!(!link_to_child_dir.is_file());

    validate_linked_reference_obeys_read_only(&child_dir, &link_to_child_dir);
    validate_linked_reference_obeys_executable(&child_dir, &link_to_child_dir);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:614 SymlinkAwareFileSystemTest.validateLinkedReferenceObeysReadOnly
fn validate_linked_reference_obeys_read_only(path: &Path, link: &Path) {
    path.set_writable(false).unwrap();
    assert!(!path.is_writable().unwrap());
    assert!(!link.is_writable().unwrap());
    path.set_writable(true).unwrap();
    assert!(path.is_writable().unwrap());
    assert!(link.is_writable().unwrap());
    path.set_writable(false).unwrap();
    assert!(!path.is_writable().unwrap());
    assert!(!link.is_writable().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:626 SymlinkAwareFileSystemTest.validateLinkedReferenceObeysExecutable
fn validate_linked_reference_obeys_executable(path: &Path, link: &Path) {
    path.set_executable(true).unwrap();
    assert!(path.is_executable().unwrap());
    assert!(link.is_executable().unwrap());
    path.set_executable(false).unwrap();
    assert!(!path.is_executable().unwrap());
    assert!(!link.is_executable().unwrap());
    path.set_executable(true).unwrap();
    assert!(path.is_executable().unwrap());
    assert!(link.is_executable().unwrap());
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:639 SymlinkAwareFileSystemTest.testReadingFileFromLinkedDirectory
pub fn test_reading_file_from_linked_directory(t: &FsTest) {
    let linked_to = t.absolutize("linkedTo");
    linked_to.create_directory().unwrap();
    let child = linked_to.get_child("child");
    create_empty_file(&child).unwrap();

    let output_data = b"This is a test";
    write_content(&child, output_data).unwrap();

    let link = t.absolutize("link");
    t.create_symbolic_link(&link, &linked_to).unwrap();
    let linked_child = link.get_child("child");
    let input_data = read_content(&linked_child).unwrap();
    assert_eq!(input_data, output_data);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:656 SymlinkAwareFileSystemTest.testCreatingFileInLinkedDirectory
pub fn test_creating_file_in_linked_directory(t: &FsTest) {
    let linked_to = t.absolutize("linkedTo");
    linked_to.create_directory().unwrap();
    let child = linked_to.get_child("child");

    let link = t.absolutize("link");
    t.create_symbolic_link(&link, &linked_to).unwrap();
    let linked_child = link.get_child("child");
    let output_data = b"This is a test";
    write_content(&linked_child, output_data).unwrap();

    let input_data = read_content(&child).unwrap();
    assert_eq!(input_data, output_data);
}

// Java: src/test/java/com/google/devtools/build/lib/vfs/SymlinkAwareFileSystemTest.java:672 SymlinkAwareFileSystemTest.testUtf8Symlink
pub fn test_utf8_symlink(t: &FsTest) {
    super::file_system_test::assume_utf8_compatible_encoding();

    let target = unicode_to_internal("入力_A_🌱.target");
    let link = t.absolutize(&unicode_to_internal("入力_A_🌱.txt"));
    t.create_symbolic_link_to_fragment(&link, &PathFragment::create(&target))
        .unwrap();
    assert_eq!(link.read_symbolic_link().unwrap().to_string(), target);

    let Some(java_path) = super::file_system_test::get_java_path_or_skip_if_unsupported(t, &link)
    else {
        return;
    };
    // platformToUnicode(Files.readSymbolicLink(javaPath).toString())
    assert_eq!(
        std::fs::read_link(&java_path).unwrap().to_str().unwrap(),
        "入力_A_🌱.target"
    );
}
