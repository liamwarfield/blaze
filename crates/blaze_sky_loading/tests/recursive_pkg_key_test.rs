//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/RecursivePkgKeyTest.java`.
//!
//! PORT: the Java class extends `BuildViewTestCase` only for its `rootDirectory`. Making a key
//! does no IO, so the root here is a directory of an in-memory file system.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use blaze_cmdline::RepositoryName;
use blaze_cmdline::repository_name;
use blaze_sky_loading::ignored_subdirectories::IgnoredSubdirectories;
use blaze_sky_loading::recursive_pkg::RecursivePkgKey;
use blaze_vfs::{
    DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem, PathFragment, Root,
    RootedPath,
};
use indexmap::IndexSet;

fn root_directory() -> Root {
    let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
    Root::from_path(fs.get_path("/workspace"))
}

fn set(paths: &[&str]) -> IndexSet<PathFragment> {
    paths.iter().map(|p| PathFragment::create(p)).collect()
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RecursivePkgKeyTest.java:34 RecursivePkgKeyTest.buildRecursivePkgKey
fn build_recursive_pkg_key(
    repository: RepositoryName,
    root_relative_path: PathFragment,
    excluded_paths: IndexSet<PathFragment>,
) -> RecursivePkgKey {
    let rooted_path = RootedPath::to_rooted_path(root_directory(), &root_relative_path);
    RecursivePkgKey::key(
        repository,
        rooted_path,
        IgnoredSubdirectories::of(excluded_paths, Vec::new()),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RecursivePkgKeyTest.java:42 RecursivePkgKeyTest.invalidHelper
fn invalid_helper(root_relative_path: PathFragment, excluded_paths: IndexSet<PathFragment>) {
    let err = catch_unwind(AssertUnwindSafe(|| {
        build_recursive_pkg_key(
            repository_name::MAIN.clone(),
            root_relative_path,
            excluded_paths,
        )
    }))
    .expect_err("IllegalArgumentException expected");
    let message = err
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| err.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default();
    // assertThrows(IllegalArgumentException.class, ...): the class is the message's prefix.
    assert!(
        message.starts_with("IllegalArgumentException"),
        "FAILED: panic was {message:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RecursivePkgKeyTest.java:50 RecursivePkgKeyTest.testValidRecursivePkgKeys
#[test]
fn test_valid_recursive_pkg_keys() {
    let main = || repository_name::MAIN.clone();
    build_recursive_pkg_key(main(), PathFragment::create(""), set(&[]));
    build_recursive_pkg_key(main(), PathFragment::create(""), set(&["a"]));

    build_recursive_pkg_key(main(), PathFragment::create("a"), set(&[]));
    build_recursive_pkg_key(main(), PathFragment::create("a"), set(&["a/b"]));

    build_recursive_pkg_key(main(), PathFragment::create("a/b"), set(&[]));
    build_recursive_pkg_key(main(), PathFragment::create("a/b"), set(&["a/b/c"]));
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/RecursivePkgKeyTest.java:80 RecursivePkgKeyTest.testInvalidRecursivePkgKeys
#[test]
fn test_invalid_recursive_pkg_keys() {
    invalid_helper(PathFragment::create(""), set(&[""]));
    invalid_helper(PathFragment::create("a"), set(&["a"]));
    invalid_helper(PathFragment::create("a"), set(&["b"]));
    invalid_helper(PathFragment::create("a/b"), set(&["a"]));
}
