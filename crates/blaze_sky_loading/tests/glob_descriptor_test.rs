//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/GlobDescriptorTest.java`.
//!
//! `testSerialization` is not ported: Skyframe serialization (docs/not-ported.md, category
//! `serialization`).

use std::sync::Arc;

use blaze_cmdline::{PackageIdentifier, RepositoryName};
use blaze_packages::package::GlobberOperation;
use blaze_sky_loading::globs::GlobDescriptor;
use blaze_vfs::{
    DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem, PathFragment, Root,
};

// Java: src/test/java/com/google/devtools/build/lib/skyframe/GlobDescriptorTest.java:59 GlobDescriptorTest.testCreateReturnsInternedInstances
#[test]
fn test_create_returns_interned_instances() {
    // FsUtils.TEST_FILESYSTEM: an in-memory file system.
    let test_filesystem: FileSystemRef =
        Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
    let original = GlobDescriptor::create(
        PackageIdentifier::create(
            RepositoryName::create("foo").expect("a valid repository name"),
            PathFragment::create("//bar"),
        ),
        Root::from_path(test_filesystem.get_path("/packageRoot")),
        PathFragment::create("subdir"),
        "pattern",
        GlobberOperation::FilesAndDirs,
    );

    // PORT: skipped (rust-idiom): GlobDescriptorTest.java:75 asserts that an equal copy is the same instance; GlobDescriptor keys are not interned (globs.rs:939), so there is no instance identity to check

    let diff_copy = GlobDescriptor::create(
        original.get_package_id().clone(),
        original.get_package_root().clone(),
        original.get_subdir().clone(),
        original.get_pattern(),
        GlobberOperation::Files,
    );
    assert_ne!(diff_copy, original);
}
