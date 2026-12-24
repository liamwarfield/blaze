//! `ArtifactPathResolver`: the indirection through which the path of an `ActionInput` (or a
//! `Path`, or a `Root`) is resolved, so that the file system under it can be switched.
// Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:28 ArtifactPathResolver

use std::fmt;
use std::sync::Arc;

use blaze_vfs::{FileSystemExt, FileSystemRef, Path, PathFragment, Root};

use crate::actions::artifact::Artifact;

/// What `ArtifactPathResolver.toPath` reads of an `ActionInput`: whether it is an `Artifact` (and
/// then its path), and its exec path.
///
/// PORT: `ActionInput` is ported in blaze_exec, which depends on this crate, so the resolver
/// cannot name it; it takes this view instead. blaze_actions' `Artifact` implements it here; an
/// input type of a crate above implements it there.
pub trait ArtifactPathResolverInput {
    /// `actionInput instanceof Artifact artifact ? artifact.getPath() : <none>`.
    fn artifact_path(&self) -> Option<Path>;

    /// `actionInput.getExecPath()`.
    fn exec_path(&self) -> &PathFragment;
}

impl ArtifactPathResolverInput for Artifact {
    // Java: com/google/devtools/build/lib/actions/Artifact.java:362 Artifact.getPath
    fn artifact_path(&self) -> Option<Path> {
        Some(self.get_path())
    }

    // Java: com/google/devtools/build/lib/actions/Artifact.java:465 Artifact.getExecPath
    fn exec_path(&self) -> &PathFragment {
        self.get_exec_path()
    }
}

/// Port of the interface `ArtifactPathResolver`; other crates hold it as
/// `Arc<dyn ArtifactPathResolver>` (or `&dyn ArtifactPathResolver`).
// Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:28 ArtifactPathResolver
pub trait ArtifactPathResolver: Send + Sync + fmt::Debug {
    /// The resolved path of `action_input`.
    // Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:33 ArtifactPathResolver.toPath
    fn to_path(&self, action_input: &dyn ArtifactPathResolverInput) -> Path;

    /// The resolved path of `path`.
    // Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:38 ArtifactPathResolver.convertPath
    fn convert_path(&self, path: &Path) -> Path;

    /// The resolved root of `root`.
    // Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:41 ArtifactPathResolver.transformRoot
    fn transform_root(&self, root: &Root) -> Root;
}

/// `ArtifactPathResolver.IDENTITY`: an `IdentityResolver` without an exec root.
// Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:43 ArtifactPathResolver.IDENTITY
pub static IDENTITY: IdentityResolver = IdentityResolver { exec_root: None };

/// `ArtifactPathResolver.forExecRoot(execRoot)`.
// Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:45 ArtifactPathResolver.forExecRoot
pub fn for_exec_root(exec_root: Path) -> Arc<dyn ArtifactPathResolver> {
    Arc::new(IdentityResolver {
        exec_root: Some(exec_root),
    })
}

/// `ArtifactPathResolver.withTransformedFileSystem(execRoot)`.
// Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:49 ArtifactPathResolver.withTransformedFileSystem
pub fn with_transformed_file_system(exec_root: Path) -> Arc<dyn ArtifactPathResolver> {
    Arc::new(TransformResolver::new(exec_root))
}

/// `ArtifactPathResolver.createPathResolver(fileSystem, execRoot)`: without a file system the
/// exec root's own resolver, else one onto `file_system` with the exec root moved onto it.
// Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:53 ArtifactPathResolver.createPathResolver
pub fn create_path_resolver(
    file_system: Option<&FileSystemRef>,
    exec_root: &Path,
) -> Arc<dyn ArtifactPathResolver> {
    match file_system {
        None => for_exec_root(exec_root.clone()),
        Some(file_system) => {
            with_transformed_file_system(file_system.get_path_fragment(exec_root.as_fragment()))
        }
    }
}

/// `ArtifactPathResolver.IdentityResolver`: an artifact's own path; any other input's exec path
/// under the exec root.
// Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:67 ArtifactPathResolver.IdentityResolver
#[derive(Clone, Debug)]
pub struct IdentityResolver {
    exec_root: Option<Path>,
}

impl ArtifactPathResolver for IdentityResolver {
    // Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:75 ArtifactPathResolver.IdentityResolver.toPath
    fn to_path(&self, action_input: &dyn ArtifactPathResolverInput) -> Path {
        if let Some(path) = action_input.artifact_path() {
            return path;
        }
        // `IDENTITY` has no exec root; Java dereferences the null there.
        self.exec_root
            .as_ref()
            .expect("NullPointerException: an IdentityResolver without an exec root (IDENTITY)")
            .get_relative(action_input.exec_path())
    }

    // Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:83 ArtifactPathResolver.IdentityResolver.transformRoot
    // (Preconditions.checkNotNull: a reference is never null here)
    fn transform_root(&self, root: &Root) -> Root {
        root.clone()
    }

    // Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:88 ArtifactPathResolver.IdentityResolver.convertPath
    fn convert_path(&self, path: &Path) -> Path {
        path.clone()
    }
}

/// `ArtifactPathResolver.TransformResolver`: every result on the file system of the exec root.
// Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:96 ArtifactPathResolver.TransformResolver
#[derive(Clone)]
pub struct TransformResolver {
    file_system: FileSystemRef,
    exec_root: Path,
}

impl TransformResolver {
    // Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:100 ArtifactPathResolver.TransformResolver.<init>
    fn new(exec_root: Path) -> TransformResolver {
        let file_system = exec_root.get_file_system().clone();
        TransformResolver {
            file_system,
            exec_root,
        }
    }
}

impl fmt::Debug for TransformResolver {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TransformResolver")
            .field("exec_root", &self.exec_root)
            .finish_non_exhaustive()
    }
}

impl ArtifactPathResolver for TransformResolver {
    // Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:106 ArtifactPathResolver.TransformResolver.toPath
    fn to_path(&self, action_input: &dyn ArtifactPathResolverInput) -> Path {
        if let Some(path) = action_input.artifact_path() {
            return self.file_system.get_path_fragment(path.as_fragment());
        }
        self.exec_root.get_relative(action_input.exec_path())
    }

    // Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:114 ArtifactPathResolver.TransformResolver.transformRoot
    fn transform_root(&self, root: &Root) -> Root {
        Root::to_file_system(root, &self.file_system)
    }

    // Java: com/google/devtools/build/lib/actions/ArtifactPathResolver.java:119 ArtifactPathResolver.TransformResolver.convertPath
    fn convert_path(&self, path: &Path) -> Path {
        self.file_system.get_path_fragment(path.as_fragment())
    }
}
