//! The part of `src/test/java/com/google/devtools/build/lib/actions/ArtifactTest.java` that needs
//! file types the rules define (`JavaSemantics.JAVA_SOURCE`, `CppFileTypes`). blaze_rules sits
//! above blaze_actions, where the rest of the class is ported
//! (`crates/blaze_actions/tests/artifact_test.rs`).

use blaze_actions::actions::artifact::Artifact;
use blaze_actions::{ArtifactOwner, ArtifactRoot};
use blaze_packages::types::FileType;
use blaze_rules::cpp::cpp_file_types::{CPP_HEADER, CPP_SOURCE};
use blaze_vfs::{DigestHashFunction, FileSystemRef, Path, PathFragment, Root, UnixFileSystem};

fn path(fs: &FileSystemRef, p: &str) -> Path {
    Path::create(PathFragment::create(p), fs)
}

/// `ActionsTestUtil.createArtifact(root, path)` for a source root.
fn create_artifact(root: &ArtifactRoot, p: &Path) -> Artifact {
    let exec_path = root
        .get_exec_path()
        .get_relative(&root.get_root().relativize(p));
    Artifact::new_source_artifact(root.clone(), exec_path, ArtifactOwner::NullOwner)
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactTest.java:139 ArtifactTest.testGetFilename
#[test]
fn test_get_filename() {
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    let root = ArtifactRoot::as_source_root(Root::from_path(path(&fs, "/foo")));
    let java_file = create_artifact(&root, &path(&fs, "/foo/Bar.java"));
    let generated_header = create_artifact(&root, &path(&fs, "/foo/bar.proto.h"));
    let generated_cc = create_artifact(&root, &path(&fs, "/foo/bar.proto.cc"));
    let a_c_plus_plus_file = create_artifact(&root, &path(&fs, "/foo/bar.cc"));
    // JavaSemantics.JAVA_SOURCE is `FileType.of(".java")` (JavaSemantics.java:34). blaze_rules
    // keeps it as a private function of java_target_attributes.rs, so the test builds the same
    // file type.
    let java_source = FileType::of(&[".java"]);
    assert!(java_source.apply(java_file.get_filename()));
    assert!(CPP_HEADER.matches(generated_header.get_filename()));
    assert!(CPP_SOURCE.matches(generated_cc.get_filename()));
    assert!(CPP_SOURCE.matches(a_c_plus_plus_file.get_filename()));
}
