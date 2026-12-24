//! Tests of `ArtifactPathResolver`. There is no ArtifactPathResolverTest at the pin; every test
//! here is Blaze's own, and each states the Java lines its expectation follows
//! (com/google/devtools/build/lib/actions/ArtifactPathResolver.java).

use std::sync::Arc;

use blaze_actions::actions::artifact_path_resolver::{
    self, ArtifactPathResolver, ArtifactPathResolverInput, IDENTITY,
};
use blaze_actions::{Artifact, ArtifactOwner, ArtifactRoot};
use blaze_vfs::{DigestHashFunction, FileSystemRef, InMemoryFileSystem, Path, PathFragment, Root};

fn file_system() -> FileSystemRef {
    Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256))
}

fn path(fs: &FileSystemRef, p: &str) -> Path {
    Path::create(PathFragment::create(p), fs)
}

/// A source artifact `pkg/a.txt` under the root `/workspace` of `fs`.
fn source_artifact(fs: &FileSystemRef) -> Artifact {
    Artifact::new_source_artifact(
        ArtifactRoot::as_source_root(Root::from_path(path(fs, "/workspace"))),
        PathFragment::create("pkg/a.txt"),
        ArtifactOwner::NullOwner,
    )
}

/// An input that is not an `Artifact`, with only an exec path.
struct ExecPathInput(PathFragment);

impl ArtifactPathResolverInput for ExecPathInput {
    fn artifact_path(&self) -> Option<Path> {
        None
    }

    fn exec_path(&self) -> &PathFragment {
        &self.0
    }
}

fn other_input() -> ExecPathInput {
    ExecPathInput(PathFragment::create("bazel-out/k8-fastbuild/bin/x"))
}

/// IdentityResolver.toPath (:76-77): an artifact resolves to its own path, file system included.
#[test]
fn blaze_only_identity_resolver_gives_an_artifact_its_own_path() {
    let fs = file_system();
    let artifact = source_artifact(&fs);
    let resolver = artifact_path_resolver::for_exec_root(path(&fs, "/execroot/ws"));
    assert_eq!(
        resolver.to_path(&artifact),
        path(&fs, "/workspace/pkg/a.txt")
    );
}

/// IdentityResolver.toPath (:79): any other input is its exec path under the exec root.
#[test]
fn blaze_only_identity_resolver_puts_other_inputs_under_the_exec_root() {
    let fs = file_system();
    let resolver = artifact_path_resolver::for_exec_root(path(&fs, "/execroot/ws"));
    assert_eq!(
        resolver.to_path(&other_input()),
        path(&fs, "/execroot/ws/bazel-out/k8-fastbuild/bin/x")
    );
}

/// IDENTITY (:43) is an IdentityResolver whose exec root is null: an artifact still resolves to
/// its own path (:76-77).
#[test]
fn blaze_only_identity_resolves_an_artifact_without_an_exec_root() {
    let fs = file_system();
    let artifact = source_artifact(&fs);
    assert_eq!(IDENTITY.to_path(&artifact), artifact.get_path());
}

/// IDENTITY (:43) with any other input: `execRoot.getRelative` on a null exec root (:79), Java's
/// NullPointerException.
#[test]
#[should_panic(expected = "NullPointerException")]
fn blaze_only_identity_without_an_exec_root_fails_for_other_inputs() {
    IDENTITY.to_path(&other_input());
}

/// IdentityResolver.transformRoot and convertPath (:82-90) return their argument.
#[test]
fn blaze_only_identity_resolver_returns_roots_and_paths_unchanged() {
    let fs = file_system();
    let p = path(&fs, "/a/b");
    assert_eq!(IDENTITY.convert_path(&p), p);
    let root = IDENTITY.transform_root(&Root::from_path(path(&fs, "/r")));
    assert!(Arc::ptr_eq(root.get_file_system(), &fs));
    assert_eq!(
        root.get_relative(&PathFragment::create("f")),
        path(&fs, "/r/f")
    );
}

/// TransformResolver.toPath (:107-108): an artifact's path, moved onto the exec root's file
/// system (the fragment is kept).
#[test]
fn blaze_only_transform_resolver_moves_an_artifact_onto_its_file_system() {
    let (fs, action_fs) = (file_system(), file_system());
    let artifact = source_artifact(&fs);
    let resolver =
        artifact_path_resolver::with_transformed_file_system(path(&action_fs, "/execroot/ws"));
    assert_eq!(
        resolver.to_path(&artifact),
        path(&action_fs, "/workspace/pkg/a.txt")
    );
}

/// TransformResolver.toPath (:110): any other input is its exec path under the exec root.
#[test]
fn blaze_only_transform_resolver_puts_other_inputs_under_its_exec_root() {
    let action_fs = file_system();
    let resolver =
        artifact_path_resolver::with_transformed_file_system(path(&action_fs, "/execroot/ws"));
    assert_eq!(
        resolver.to_path(&other_input()),
        path(&action_fs, "/execroot/ws/bazel-out/k8-fastbuild/bin/x")
    );
}

/// TransformResolver.convertPath (:119-120) and transformRoot (:114-115, Root.toFileSystem):
/// the same path and root on the exec root's file system; the absolute root becomes that file
/// system's absolute root.
#[test]
fn blaze_only_transform_resolver_moves_paths_and_roots_onto_its_file_system() {
    let (fs, action_fs) = (file_system(), file_system());
    let resolver =
        artifact_path_resolver::with_transformed_file_system(path(&action_fs, "/execroot/ws"));
    assert_eq!(
        resolver.convert_path(&path(&fs, "/a/b")),
        path(&action_fs, "/a/b")
    );
    let root = resolver.transform_root(&Root::from_path(path(&fs, "/r")));
    assert!(Arc::ptr_eq(root.get_file_system(), &action_fs));
    assert_eq!(
        root.get_relative(&PathFragment::create("f")),
        path(&action_fs, "/r/f")
    );
    let absolute = resolver.transform_root(&Root::absolute_root(&fs));
    assert!(Arc::ptr_eq(absolute.get_file_system(), &action_fs));
    assert_eq!(
        absolute.get_relative(&PathFragment::create("/x/y")),
        path(&action_fs, "/x/y")
    );
}

/// createPathResolver (:55-56) without a file system is forExecRoot: artifacts keep their own
/// path, other inputs go under the exec root on its own file system.
#[test]
fn blaze_only_create_path_resolver_without_a_file_system_is_for_the_exec_root() {
    let fs = file_system();
    let artifact = source_artifact(&fs);
    let resolver = artifact_path_resolver::create_path_resolver(None, &path(&fs, "/execroot/ws"));
    assert_eq!(resolver.to_path(&artifact), artifact.get_path());
    assert_eq!(
        resolver.to_path(&other_input()),
        path(&fs, "/execroot/ws/bazel-out/k8-fastbuild/bin/x")
    );
}

/// createPathResolver (:57-59) with a file system: a TransformResolver whose exec root is the
/// same fragment on that file system.
#[test]
fn blaze_only_create_path_resolver_with_a_file_system_moves_the_exec_root_onto_it() {
    let (fs, action_fs) = (file_system(), file_system());
    let artifact = source_artifact(&fs);
    let resolver =
        artifact_path_resolver::create_path_resolver(Some(&action_fs), &path(&fs, "/execroot/ws"));
    assert_eq!(
        resolver.to_path(&artifact),
        path(&action_fs, "/workspace/pkg/a.txt")
    );
    assert_eq!(
        resolver.to_path(&other_input()),
        path(&action_fs, "/execroot/ws/bazel-out/k8-fastbuild/bin/x")
    );
}
