//! `ActionInput` and the `Artifact` view the execution layer needs (seam with `blaze_actions`).

use std::any::Any;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use blaze_vfs::PathFragment;

use super::virtual_action_input::VirtualActionInput;

/// Port of `ActionInput`: anything a spawn may read (artifacts, virtual inputs, plain paths).
///
/// Seam: `blaze_actions`' `Artifact` must be adapted to this trait (and to [`Artifact`]); the
/// execution layer never constructs artifacts itself.
// Java: com/google/devtools/build/lib/actions/ActionInput.java:27 ActionInput
pub trait ActionInput: Send + Sync + fmt::Debug + Any {
    /// `getExecPath()`: the path relative to the execution root.
    // Java: com/google/devtools/build/lib/actions/ActionInput.java:43 ActionInput.getExecPath
    fn get_exec_path(&self) -> &PathFragment;

    /// `getExecPathString()`.
    // Java: com/google/devtools/build/lib/actions/ActionInput.java:36 ActionInput.getExecPathString
    fn get_exec_path_string(&self) -> String {
        self.get_exec_path().get_path_string().to_string()
    }

    /// `isDirectory()`: whether the input is a directory (tree artifacts, directory sources
    /// declared as such).
    // Java: com/google/devtools/build/lib/actions/ActionInput.java:50 ActionInput.isDirectory
    fn is_directory(&self) -> bool;

    /// `isSymlink()`: whether the input is an unresolved symlink.
    // Java: com/google/devtools/build/lib/actions/ActionInput.java:57 ActionInput.isSymlink
    fn is_symlink(&self) -> bool;

    /// `input instanceof Artifact`.
    fn as_artifact(&self) -> Option<&dyn Artifact> {
        None
    }

    /// `input instanceof VirtualActionInput`.
    fn as_virtual_action_input(&self) -> Option<&dyn VirtualActionInput> {
        None
    }

    /// Downcasting for tests and adapters.
    fn as_any(&self) -> &dyn Any;
}

/// The parts of `Artifact` (and its subclasses `SourceArtifact`, `DerivedArtifact`,
/// `SpecialArtifact`, `TreeFileArtifact`, `ArchivedTreeArtifact`) that the execution layer reads.
// Java: com/google/devtools/build/lib/actions/Artifact.java Artifact
pub trait Artifact: ActionInput {
    /// `isSourceArtifact()` (`instanceof SourceArtifact`).
    fn is_source_artifact(&self) -> bool;
    /// `isTreeArtifact()`.
    fn is_tree_artifact(&self) -> bool;
    /// `isRunfilesTree()`.
    fn is_runfiles_tree(&self) -> bool;
    /// `isFileset()`.
    fn is_fileset(&self) -> bool;
    /// `isConstantMetadata()`.
    fn is_constant_metadata(&self) -> bool {
        false
    }
    /// `isChildOfDeclaredDirectory()`: `instanceof TreeFileArtifact`.
    fn is_child_of_declared_directory(&self) -> bool {
        false
    }
    /// `instanceof ArchivedTreeArtifact`.
    fn is_archived_tree_artifact(&self) -> bool {
        false
    }
    /// `TreeFileArtifact.getParent()`.
    fn get_parent(&self) -> Option<ActionInputRef> {
        None
    }
    /// `TreeFileArtifact.getParentRelativePath()`.
    fn get_parent_relative_path(&self) -> Option<PathFragment> {
        None
    }
    /// `getRootRelativePath()`.
    fn get_root_relative_path(&self) -> PathFragment;
    /// `getRoot().getExecPath()`.
    fn get_root_exec_path(&self) -> PathFragment;
    /// `getRoot()`: the root the artifact lies under (for a test double, the root Java's test
    /// artifact has: `ArtifactRoot.asSourceRoot` or `asDerivedRoot` under its exec root).
    // Java: com/google/devtools/build/lib/actions/Artifact.java:455 Artifact.getRoot
    fn get_root(&self) -> blaze_actions::ArtifactRoot;
    /// `getOwner()`: the label of the artifact's owner (`getOwnerLabel()`); `None` where Java
    /// returns null (a source artifact without an owner, an owner without a label; the test
    /// artifacts' `NULL_ARTIFACT_OWNER`).
    // Java: com/google/devtools/build/lib/actions/Artifact.java:437 Artifact.getOwner
    fn get_owner(&self) -> Option<blaze_cmdline::Label>;
    /// `getRunfilesPath()`: the path relative to the runfiles tree root ("short path"). Java's
    /// method is `final`, computed from the root and the paths.
    // Java: com/google/devtools/build/lib/actions/Artifact.java:636 Artifact.getRunfilesPath
    fn get_runfiles_path(&self) -> PathFragment {
        use blaze_cmdline::label_constants::{EXTERNAL_PATH_PREFIX, EXTERNAL_RUNFILES_PATH_PREFIX};
        let root = self.get_root();
        let mut relative_path = self.get_root_relative_path();
        // Runfile paths for external artifacts should be prefixed with "../<repo name>".
        if root.is_legacy() {
            // Root-relative paths of external artifacts under legacy roots are already prefixed
            // with "external/<repo name>". Just replace "external" with "..".
            if relative_path.starts_with(&EXTERNAL_PATH_PREFIX) {
                relative_path = relative_path.relative_to(&EXTERNAL_PATH_PREFIX);
                relative_path = EXTERNAL_RUNFILES_PATH_PREFIX.get_relative(&relative_path);
            }
        } else if root.is_external() {
            // Both external source artifacts and external derived artifacts have their repo name
            // as the second segment of their exec path.
            let repo_name = self.get_exec_path().get_segment(1);
            relative_path = EXTERNAL_RUNFILES_PATH_PREFIX
                .get_relative_str(repo_name)
                .get_relative(&relative_path);
        }
        relative_path
    }
    /// `getRoot().isExternal()`.
    // Java: com/google/devtools/build/lib/actions/ArtifactRoot.java:238 ArtifactRoot.isExternal
    fn is_root_external(&self) -> bool {
        self.get_root().is_external()
    }
    /// `getPath()`: the root's path joined with the root-relative path (Java's `final` method).
    // Java: com/google/devtools/build/lib/actions/Artifact.java:362 Artifact.getPath
    fn get_path(&self) -> blaze_vfs::Path {
        self.get_root()
            .get_root()
            .get_relative(&self.get_root_relative_path())
    }
    /// `toString()`: `"File:" + toDetailString()` (Java's `final` methods).
    // Java: com/google/devtools/build/lib/actions/Artifact.java:706 Artifact.toString
    // Java: com/google/devtools/build/lib/actions/Artifact.java:722 Artifact.toDetailString
    fn to_java_string(&self) -> String {
        let root = self.get_root();
        let root_relative = self.get_root_relative_path();
        if self.is_source_artifact() {
            // Source Artifact: relPath == execPath, & real path is not under execRoot
            format!("File:[{}]{}", root, root_relative.get_path_string())
        } else {
            // Derived Artifact: path and root are under execRoot
            format!(
                "File:[[<execution_root>]{}]{}",
                root.get_exec_path(),
                root_relative.get_path_string()
            )
        }
    }
}

/// The root of a test or replay artifact under `exec_root`, as Java's test artifacts have one:
/// `ArtifactRoot.asSourceRoot(Root.fromPath(execRoot))` for an empty root exec path, else
/// `ArtifactRoot.asDerivedRoot(execRoot, RootType.OUTPUT, rootExecPath)`.
// Java: com/google/devtools/build/lib/actions/ArtifactRoot.java:102 ArtifactRoot.asSourceRoot
// Java: com/google/devtools/build/lib/actions/ArtifactRoot.java:152 ArtifactRoot.asDerivedRoot
pub fn artifact_root_under(
    exec_root: &blaze_vfs::Path,
    root_exec_path: &PathFragment,
) -> blaze_actions::ArtifactRoot {
    if root_exec_path.is_empty() {
        blaze_actions::ArtifactRoot::as_source_root(blaze_vfs::Root::from_path(exec_root.clone()))
    } else {
        blaze_actions::ArtifactRoot::as_derived_root_fragment(
            exec_root,
            blaze_actions::RootType::OUTPUT,
            root_exec_path.clone(),
        )
    }
}

/// A shared `ActionInput`, with Java's `equals`/`hashCode` (inputs are equal when their exec
/// paths and kinds are equal), so it can live in `NestedSet`s, maps and sets.
// PORT: Java compares artifacts by exec path, root and owner; inputs of one spawn never share an
// exec path with different roots or owners, so exec path plus kind is an equivalent identity here.
#[derive(Clone)]
pub struct ActionInputRef(pub Arc<dyn ActionInput>);

impl ActionInputRef {
    /// Wraps an input.
    pub fn new<T: ActionInput>(input: T) -> ActionInputRef {
        ActionInputRef(Arc::new(input))
    }

    /// The exec path, or `None` for `VirtualActionInput.EMPTY_MARKER` (which has none).
    pub fn exec_path_or_none(&self) -> Option<&PathFragment> {
        match self.0.as_virtual_action_input() {
            Some(v) if v.is_empty_action_input() => None,
            _ => Some(self.0.get_exec_path()),
        }
    }

    fn kind_tag(&self) -> u8 {
        if self.0.as_virtual_action_input().is_some() {
            1
        } else if let Some(a) = self.0.as_artifact() {
            if a.is_tree_artifact() {
                2
            } else if a.is_runfiles_tree() {
                3
            } else {
                4
            }
        } else {
            0
        }
    }
}

impl std::ops::Deref for ActionInputRef {
    type Target = dyn ActionInput;
    fn deref(&self) -> &Self::Target {
        &*self.0
    }
}

impl fmt::Debug for ActionInputRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.0, f)
    }
}

impl fmt::Display for ActionInputRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.exec_path_or_none() {
            Some(p) => f.write_str(p.get_path_string()),
            None => f.write_str("EmptyActionInput"),
        }
    }
}

impl PartialEq for ActionInputRef {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
            || (self.kind_tag() == other.kind_tag()
                && self.exec_path_or_none() == other.exec_path_or_none())
    }
}

impl Eq for ActionInputRef {}

impl Hash for ActionInputRef {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.exec_path_or_none().hash(state);
    }
}

/// Port of `ActionInputHelper.BasicActionInput` (`ActionInputHelper.fromPath`): a plain input
/// identified only by its exec path.
// Java: com/google/devtools/build/lib/actions/ActionInputHelper.java:40 ActionInputHelper.BasicActionInput
// (equality and hash are the exec path's, as Java's on getExecPathString())
// Java: com/google/devtools/build/lib/actions/ActionInputHelper.java:44 ActionInputHelper.BasicActionInput.hashCode
// Java: com/google/devtools/build/lib/actions/ActionInputHelper.java:49 ActionInputHelper.BasicActionInput.equals
// PORT: skipped, debugging text ("BasicActionInput: <path>"; messages print an input's exec path): ActionInputHelper.BasicActionInput.toString
// PORT: skipped, the private constructor of a static class: ActionInputHelper.<init>
// PORT: skipped, its one caller (SpawnAction's ExtraActionInfo output files) maps the outputs' exec paths itself: ActionInputHelper.toExecPaths
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BasicActionInput {
    exec_path: PathFragment,
}

impl BasicActionInput {
    /// `ActionInputHelper.fromPath(String)`.
    // Java: com/google/devtools/build/lib/actions/ActionInputHelper.java:95 ActionInputHelper.fromPath
    // Java: com/google/devtools/build/lib/actions/ActionInputHelper.java:72 ActionInputHelper.fromPath
    pub fn from_path(path: &str) -> BasicActionInput {
        BasicActionInput {
            exec_path: PathFragment::create(path),
        }
    }

    /// `ActionInputHelper.fromPath(PathFragment)`.
    // Java: com/google/devtools/build/lib/actions/ActionInputHelper.java:103 ActionInputHelper.fromPath
    pub fn from_path_fragment(exec_path: PathFragment) -> BasicActionInput {
        BasicActionInput { exec_path }
    }
}

impl ActionInput for BasicActionInput {
    fn get_exec_path(&self) -> &PathFragment {
        &self.exec_path
    }
    // Java: com/google/devtools/build/lib/actions/ActionInputHelper.java:39 ActionInputHelper.BasicActionInput.isDirectory
    fn is_directory(&self) -> bool {
        false
    }
    // Java: com/google/devtools/build/lib/actions/ActionInputHelper.java:34 ActionInputHelper.BasicActionInput.isSymlink
    fn is_symlink(&self) -> bool {
        false
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A `PathFragment` ordered by `PathFragment.HIERARCHICAL_COMPARATOR` (children directly after
/// their parent), the key order of spawn input mappings.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HierarchicalPath(pub PathFragment);

impl Ord for HierarchicalPath {
    fn cmp(&self, other: &Self) -> Ordering {
        PathFragment::hierarchical_compare(&self.0, &other.0)
    }
}

impl PartialOrd for HierarchicalPath {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// `SortedMap<PathFragment, ActionInput>` as returned by
/// `SpawnExecutionContext.getInputMapping` (sorted by `HIERARCHICAL_COMPARATOR`).
pub type InputMapping = std::collections::BTreeMap<HierarchicalPath, ActionInputRef>;
