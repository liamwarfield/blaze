//! Port of `ActionInputMap`: the metadata of an action's inputs (files, tree artifacts and
//! runfiles trees) by exec path.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use blaze_util::check_argument;
use blaze_util::java_class::class_cast_exception_message;
use blaze_vfs::PathFragment;

use crate::actions::{
    ActionInputRef, FileArtifactValue, FilesetOutputTree, InputMetadataProvider,
    RunfilesArtifactValue, TreeArtifactValue,
};

/// One value of an `ActionInputMap` (`values[index]`).
#[derive(Clone, Debug)]
enum ActionInputMapValue {
    File(FileArtifactValue),
    Tree(Arc<TreeArtifactValue>),
    Runfiles(Arc<RunfilesArtifactValue>),
}

/// A helper for `InputMetadataProvider` implementations: it finds an input's metadata by the
/// input or by its exec path, and an input by its exec path.
///
/// PORT: Java's `ActionInputMap` is an open-addressed table plus a trie of the tree artifacts'
/// exec paths; here it is one hash map from exec path to key and value, and the trie lookups walk
/// the ancestors of the path.
// Java: com/google/devtools/build/lib/actions/ActionInputMap.java:51 ActionInputMap
//
// PORT: skipped, Filesets: only the non-open-sourced fileset rule creates Fileset artifacts (RuleClass.setOutputFileKind), so no input is one: ActionInputMap.getFilesets ActionInputMap.putFileset ActionInputMap.isFileset
// PORT: skipped, no caller at the pin outside the metadata providers' own delegation: ActionInputMap.forEachTreeArtifact ActionInputMap.TrieArtifact.forEachTreeArtifact
// PORT: skipped, debugging and capacity management of the open-addressed table (a HashMap here): ActionInputMap.toString ActionInputMap.resize
#[derive(Clone, Debug, Default)]
pub struct ActionInputMap {
    /// `paths[index]` to `(keys[index], values[index])`; a lookup is `getIndex(execPath)`.
    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:188 ActionInputMap.getIndex
    map: HashMap<PathFragment, (ActionInputRef, ActionInputMapValue)>,
    /// `runfilesTrees`: the runfiles trees in the order they were put, by the exec path of
    /// their entry in `map`.
    runfiles_trees: Vec<PathFragment>,
}

impl ActionInputMap {
    /// `new ActionInputMap(sizeHint)`; the size hint sizes Java's table and is not kept.
    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:174 ActionInputMap.<init>
    pub fn new() -> ActionInputMap {
        ActionInputMap::default()
    }

    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:420 ActionInputMap.putIfAbsent
    fn put_if_absent(
        &mut self,
        input: ActionInputRef,
        value: ActionInputMapValue,
    ) -> Option<ActionInputRef> {
        match self.map.get(input.get_exec_path()) {
            Some((old_key, _)) => Some(old_key.clone()),
            None => {
                self.map
                    .insert(input.get_exec_path().clone(), (input, value));
                None
            }
        }
    }

    /// `sizeForDebugging()`: the number of entries (files, tree artifacts and runfiles trees;
    /// a tree's children are reached through its entry).
    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:367 ActionInputMap.sizeForDebugging
    pub fn size_for_debugging(&self) -> usize {
        self.map.len()
    }

    /// `clear()`: removes every entry and starts a new list of runfiles trees. Java also resets
    /// its tree-artifact trie, which here is read from the same map.
    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:450 ActionInputMap.clear
    pub fn clear(&mut self) {
        self.map.clear();
        self.runfiles_trees.clear();
    }

    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:371 ActionInputMap.put
    pub fn put(&mut self, input: ActionInputRef, metadata: FileArtifactValue) {
        check_argument!(
            !is_tree_artifact(&input),
            "Can't add tree artifact: {} using put -- please use putTreeArtifact for that",
            input
        );
        check_argument!(
            !is_runfiles_tree(&input),
            "Can't add runfiles tree: {} using put -- please use putRunfilesMetadata for that",
            input
        );

        let display = input.clone();
        let old_key = self.put_if_absent(input, ActionInputMapValue::File(metadata));
        check_argument!(
            old_key.as_ref().is_none_or(|k| !is_tree_artifact(k)),
            "Tried to overwrite tree artifact with a file: '{}' with the same exec path",
            display
        );
    }

    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:394 ActionInputMap.putRunfilesMetadata
    pub fn put_runfiles_metadata(
        &mut self,
        input: ActionInputRef,
        metadata: Arc<RunfilesArtifactValue>,
    ) {
        check_argument!(is_runfiles_tree(&input), "{}", input);

        let exec_path = input.get_exec_path().clone();
        let old_key = self.put_if_absent(input, ActionInputMapValue::Runfiles(metadata));
        blaze_util::check_state!(old_key.is_none());

        // runfilesTrees.add(metadata.getRunfilesTree()): the tree is kept by its entry's exec
        // path; get_runfiles_trees reads the entry back.
        self.runfiles_trees.push(exec_path);
    }

    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:403 ActionInputMap.putTreeArtifact
    pub fn put_tree_artifact(
        &mut self,
        tree: ActionInputRef,
        tree_artifact_value: Arc<TreeArtifactValue>,
    ) {
        check_argument!(is_tree_artifact(&tree), "{}", tree);
        let display = tree.clone();
        let old_key = self.put_if_absent(tree, ActionInputMapValue::Tree(tree_artifact_value));
        if let Some(old_key) = old_key {
            check_argument!(
                is_tree_artifact(&old_key),
                "Tried to overwrite file with a tree artifact: '{}' with the same exec path",
                display
            );
        }
    }

    /// `getRunfilesTrees()` with each tree's input (`getInput(runfilesTree.getExecPath())`) and
    /// metadata (`getRunfilesMetadata`): the runfiles trees of the map, in the order they were
    /// put.
    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:274 ActionInputMap.getRunfilesTrees
    pub fn get_runfiles_trees(&self) -> Vec<(ActionInputRef, Arc<RunfilesArtifactValue>)> {
        self.runfiles_trees
            .iter()
            .filter_map(|exec_path| match self.map.get(exec_path) {
                Some((input, ActionInputMapValue::Runfiles(runfiles))) => {
                    Some((input.clone(), runfiles.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// The tree artifact of the map whose exec path is a prefix of `exec_path`
    /// (`treeArtifactsRoot.findTreeArtifactNodeAtPrefix(execPath)`).
    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:116 TrieArtifact.findTreeArtifactNodeAtPrefix
    // (The trie's nodes are the map's tree entries: `TrieArtifact.add`/`put` are
    // `put_tree_artifact`.)
    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:76 ActionInputMap.TrieArtifact.add
    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:99 ActionInputMap.TrieArtifact.put
    fn find_tree_artifact_node_at_prefix(
        &self,
        exec_path: &PathFragment,
    ) -> Option<&Arc<TreeArtifactValue>> {
        // The trie is walked from the root: the shortest prefix that is a tree artifact wins.
        let mut prefixes = Vec::new();
        let mut prefix = Some(exec_path.clone());
        while let Some(p) = prefix {
            prefix = p.get_parent_directory();
            prefixes.push(p);
        }
        for p in prefixes.iter().rev() {
            if let Some((_, ActionInputMapValue::Tree(tree))) = self.map.get(p) {
                return Some(tree);
            }
        }
        None
    }

    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:212 ActionInputMap.getInputMetadataChecked
    pub fn get_input_metadata_checked(&self, input: &ActionInputRef) -> Option<&FileArtifactValue> {
        if is_runfiles_tree(input) {
            return self
                .get_runfiles_metadata_ref(input)
                .map(|runfiles_metadata| runfiles_metadata.get_metadata());
        }

        let artifact = input.as_artifact();
        // `input instanceof TreeFileArtifact`: every tree file artifact (`getParent()` is set),
        // also one owned by an action template expansion, not only `isChildOfDeclaredDirectory()`.
        if let Some(parent) = artifact.and_then(|a| a.get_parent()) {
            if let Some((_, value)) = self.map.get(parent.get_exec_path()) {
                let ActionInputMapValue::Tree(tree) = value else {
                    panic!(
                        "IllegalArgumentException: Requested tree file artifact under \
                         non-tree/omitted tree artifact: {input}"
                    );
                };
                return tree
                    .find_child_entry_by_exec_path(input.get_exec_path())
                    .map(|(_, child_value)| child_value);
            }
        }
        if let Some((_, value)) = self.map.get(input.get_exec_path()) {
            return match value {
                ActionInputMapValue::Tree(tree_value) => Some(tree_metadata(tree_value, input)),
                ActionInputMapValue::File(value) => Some(value),
                ActionInputMapValue::Runfiles(_) => panic!(
                    "ClassCastException: {}",
                    class_cast_exception_message(
                        RUNFILES_ARTIFACT_VALUE_CLASS,
                        FILE_ARTIFACT_VALUE_CLASS
                    )
                ),
            };
        }
        if artifact.is_some() {
            // Non tree artifacts cannot overlap with tree files, therefore we can skip searching
            // the parents.
            return None;
        }

        // Check the trees in case input is a non-Artifact ActionInput pointing to a tree artifact
        // file. This can happen if both a TreeArtifact and a Fileset containing the TreeArtifact
        // are inputs to the same action.
        self.get_metadata_from_tree_artifacts(input.get_exec_path())
    }

    /// Returns metadata for the given exec path (less direct than
    /// [`ActionInputMap::get_input_metadata_checked`] for an action input).
    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:293 ActionInputMap.getMetadata
    pub fn get_metadata(&self, exec_path: &PathFragment) -> Option<&FileArtifactValue> {
        if let Some((_, value)) = self.map.get(exec_path) {
            return match value {
                ActionInputMapValue::Tree(tree_value) => Some(tree_metadata(tree_value, exec_path)),
                ActionInputMapValue::File(value) => Some(value),
                ActionInputMapValue::Runfiles(_) => panic!(
                    "ClassCastException: {}",
                    class_cast_exception_message(
                        RUNFILES_ARTIFACT_VALUE_CLASS,
                        FILE_ARTIFACT_VALUE_CLASS
                    )
                ),
            };
        }

        // Fall back to searching the tree artifacts.
        self.get_metadata_from_tree_artifacts(exec_path)
    }

    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:307 ActionInputMap.getMetadataFromTreeArtifacts
    fn get_metadata_from_tree_artifacts(
        &self,
        exec_path: &PathFragment,
    ) -> Option<&FileArtifactValue> {
        let tree = self.find_tree_artifact_node_at_prefix(exec_path)?;
        tree.find_child_entry_by_exec_path(exec_path)
            .map(|(_, value)| value)
    }

    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:336 ActionInputMap.getEnclosingTreeMetadata
    pub fn get_enclosing_tree_metadata(
        &self,
        exec_path: &PathFragment,
    ) -> Option<&Arc<TreeArtifactValue>> {
        self.find_tree_artifact_node_at_prefix(exec_path)
    }

    /// `getRunfilesMetadata(input)` without the clone of the trait method.
    fn get_runfiles_metadata_ref(
        &self,
        input: &ActionInputRef,
    ) -> Option<&Arc<RunfilesArtifactValue>> {
        check_argument!(is_runfiles_tree(input), "{}", input);

        match self.map.get(input.get_exec_path()) {
            None => None,
            Some((_, ActionInputMapValue::Runfiles(value))) => Some(value),
            Some((_, value)) => panic!(
                "ClassCastException: {}",
                class_cast_exception_message(java_class_of(value), RUNFILES_ARTIFACT_VALUE_CLASS)
            ),
        }
    }
}

impl InputMetadataProvider for ActionInputMap {
    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:206 ActionInputMap.getInputMetadata
    fn get_input_metadata(
        &self,
        input: &ActionInputRef,
    ) -> std::io::Result<Option<FileArtifactValue>> {
        Ok(self.get_input_metadata_checked(input).cloned())
    }

    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:319 ActionInputMap.getTreeMetadata
    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:325 ActionInputMap.getTreeMetadata
    fn get_tree_metadata(&self, input: &ActionInputRef) -> Option<Arc<TreeArtifactValue>> {
        check_argument!(is_tree_artifact(input), "{}", input);
        match self.map.get(input.get_exec_path()) {
            Some((_, ActionInputMapValue::Tree(tree_value))) => Some(tree_value.clone()),
            _ => None,
        }
    }

    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:249 ActionInputMap.getFileset
    fn get_fileset(&self, _input: &ActionInputRef) -> Option<Arc<FilesetOutputTree>> {
        // No fileset is ever put in the map (see the PORT note on the type).
        None
    }

    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:262 ActionInputMap.getRunfilesMetadata
    fn get_runfiles_metadata(&self, input: &ActionInputRef) -> Option<Arc<RunfilesArtifactValue>> {
        self.get_runfiles_metadata_ref(input).cloned()
    }

    // Java: com/google/devtools/build/lib/actions/ActionInputMap.java:342 ActionInputMap.getInput
    fn get_input(&self, exec_path: &PathFragment) -> Option<ActionInputRef> {
        if let Some((key, _)) = self.map.get(exec_path) {
            return Some(key.clone());
        }

        // Search ancestor paths since execPathString may point to a TreeFileArtifact within one of
        // the tree artifacts.
        let tree = self.find_tree_artifact_node_at_prefix(exec_path)?;

        // We must return an entry from the map since a duplicate would not have the generating
        // action key set.
        tree.find_child_entry_by_exec_path(exec_path)
            .map(|(key, _)| key.clone())
    }
}

/// `treeValue.getMetadata()`, the read of a tree's metadata in both `getInputMetadataChecked`
/// (ActionInputMap.java:232) and `getMetadata` (:298). Java's tree value always has its
/// metadata but for the `MISSING_TREE_ARTIFACT` marker, whose `getMetadata()` throws; Blaze's
/// lacks it as that marker and in test fixtures built with `TreeArtifactValue::default()`.
fn tree_metadata<'a>(
    tree_value: &'a TreeArtifactValue,
    what: &dyn fmt::Display,
) -> &'a FileArtifactValue {
    tree_value.metadata.as_ref().unwrap_or_else(|| {
        panic!("NullPointerException: TreeArtifactValue.getMetadata() of {what}")
    })
}

/// The binary name of `FileArtifactValue` (FileArtifactValue.java:84), the class
/// `getInputMetadataChecked` and `getMetadata` cast a value to that is not a tree value
/// (ActionInputMap.java:233, :298). The message of a failed cast is the JVM's, from
/// [`class_cast_exception_message`]; its form for two application classes is recorded in
/// ~/.cache/blaze/work/sweep-2/probe-class-cast/class-cast-output.txt (sha256 5af59f0f, lines 2-3).
const FILE_ARTIFACT_VALUE_CLASS: &str = "com.google.devtools.build.lib.actions.FileArtifactValue";

/// The binary name of `RunfilesArtifactValue` (RunfilesArtifactValue.java:37, a final class): the
/// class of every runfiles value of the map, and the class `getRunfilesMetadata` casts to
/// (ActionInputMap.java:270).
const RUNFILES_ARTIFACT_VALUE_CLASS: &str =
    "com.google.devtools.build.lib.actions.RunfilesArtifactValue";

/// The binary name of the Java class of `value` (`values[index].getClass().getName()`), for the
/// message of the cast at ActionInputMap.java:270. Each name is read from Bazel's source; a
/// nested class's binary name is its outer class's, `$`, and its own name:
///
/// - `RegularFile`: `FileArtifactValue$RegularFileArtifactValue` (FileArtifactValue.java:580)
/// - `Directory`: `FileArtifactValue$DirectoryArtifactValue` (:462)
/// - `HashedDirectory`: `FileArtifactValue$HashedDirectoryArtifactValue` (:523)
/// - `UnresolvedSymlink`: `FileArtifactValue$UnresolvedSymlinkArtifactValue` (:1145)
/// - `RemoteFile`: `FileArtifactValue$RemoteFileArtifactValue` (:744), or
///   `FileArtifactValue$RemoteFileArtifactValueWithMaterializationData` (:828) when it carries
///   the materialization data (`contents_proxy`)
/// - `ResolvedSymlink`: `FileArtifactValue$ResolvedSymlinkArtifactValue` (:943)
/// - `RunfilesProxy`: `FileArtifactValue$RunfilesProxyArtifactValue` (:688)
/// - `ConstantMetadata`: `FileArtifactValue$ConstantMetadataValue` (:1431)
/// - `Proxy`: `FileArtifactValue$ProxyFileArtifactValue` (:1301)
/// - `RunfilesTreeMarker`, `MissingFileMarker`: `FileArtifactValue$SingletonMarkerValue` (:1390;
///   the two constants at :313 and :317)
/// - `TreeArtifactComposite`: `TreeArtifactValue$TreeArtifactCompositeFileArtifactValue`
///   (TreeArtifactValue.java:224, package `skyframe`)
/// - a tree value: `TreeArtifactValue` (TreeArtifactValue.java:75, package `skyframe`)
/// - a runfiles value: `RunfilesArtifactValue` (never cast here: it is the target class)
///
/// PORT: in two places one Rust form stands for two Java classes; the name above is the form's
/// usual class. `HashedDirectory` is also a local tree's aggregate metadata without a resolved path
/// (Java's `TreeArtifactCompositeFileArtifactValue`; see the variant's PORT note). The
/// `MISSING_TREE_ARTIFACT` marker is an instance of an anonymous subclass of `TreeArtifactValue`
/// (TreeArtifactValue.java:432, `createMarker`), whose binary name the source does not give; this
/// crate cannot tell the marker apart, so it is named `TreeArtifactValue`.
fn java_class_of(value: &ActionInputMapValue) -> &'static str {
    match value {
        ActionInputMapValue::File(value) => match value {
            FileArtifactValue::RegularFile { .. } => {
                "com.google.devtools.build.lib.actions.FileArtifactValue$RegularFileArtifactValue"
            }
            FileArtifactValue::Directory { .. } => {
                "com.google.devtools.build.lib.actions.FileArtifactValue$DirectoryArtifactValue"
            }
            FileArtifactValue::HashedDirectory { .. } => {
                "com.google.devtools.build.lib.actions.FileArtifactValue$HashedDirectoryArtifactValue"
            }
            FileArtifactValue::UnresolvedSymlink { .. } => {
                "com.google.devtools.build.lib.actions.FileArtifactValue$UnresolvedSymlinkArtifactValue"
            }
            FileArtifactValue::RemoteFile { contents_proxy, .. } if contents_proxy.0.is_some() => {
                "com.google.devtools.build.lib.actions.FileArtifactValue$RemoteFileArtifactValueWithMaterializationData"
            }
            FileArtifactValue::RemoteFile { .. } => {
                "com.google.devtools.build.lib.actions.FileArtifactValue$RemoteFileArtifactValue"
            }
            FileArtifactValue::ResolvedSymlink { .. } => {
                "com.google.devtools.build.lib.actions.FileArtifactValue$ResolvedSymlinkArtifactValue"
            }
            FileArtifactValue::RunfilesProxy { .. } => {
                "com.google.devtools.build.lib.actions.FileArtifactValue$RunfilesProxyArtifactValue"
            }
            FileArtifactValue::ConstantMetadata => {
                "com.google.devtools.build.lib.actions.FileArtifactValue$ConstantMetadataValue"
            }
            FileArtifactValue::Proxy { .. } => {
                "com.google.devtools.build.lib.actions.FileArtifactValue$ProxyFileArtifactValue"
            }
            FileArtifactValue::RunfilesTreeMarker | FileArtifactValue::MissingFileMarker => {
                "com.google.devtools.build.lib.actions.FileArtifactValue$SingletonMarkerValue"
            }
            FileArtifactValue::TreeArtifactComposite { .. } => {
                "com.google.devtools.build.lib.skyframe.TreeArtifactValue$TreeArtifactCompositeFileArtifactValue"
            }
        },
        ActionInputMapValue::Tree(_) => "com.google.devtools.build.lib.skyframe.TreeArtifactValue",
        ActionInputMapValue::Runfiles(_) => RUNFILES_ARTIFACT_VALUE_CLASS,
    }
}

// Java: com/google/devtools/build/lib/actions/ActionInputMap.java:492 ActionInputMap.isTreeArtifact
fn is_tree_artifact(input: &ActionInputRef) -> bool {
    input.as_artifact().is_some_and(|a| a.is_tree_artifact())
}

// Java: com/google/devtools/build/lib/actions/ActionInputMap.java:496 ActionInputMap.isRunfilesTree
fn is_runfiles_tree(input: &ActionInputRef) -> bool {
    input.as_artifact().is_some_and(|a| a.is_runfiles_tree())
}
