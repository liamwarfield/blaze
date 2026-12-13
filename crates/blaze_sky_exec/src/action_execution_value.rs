//! `ActionExecutionValue`: the metadata of an executed action's outputs.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use blaze_actions::Artifact;
use blaze_actions::actions::action::Action;
use blaze_actions::actions::artifact::OwnerlessArtifactWrapper;
use blaze_exec::actions::action_adapters::{artifact_input, as_blaze_artifact};
use blaze_exec::actions::{FileArtifactValue, RunfilesArtifactValue, TreeArtifactValue};
use indexmap::IndexMap;

/// A value representing an executed action.
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:59 ActionExecutionValue
// PORT: Java's four size-specialized subclasses (a memory optimization) are one struct. The
// "rich artifact data" (`RunfilesArtifactValue` of a runfiles tree action, `FilesetOutputTree`)
// is `rich_artifact_data`. `toString()` is the `Debug` form.
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:350 ActionExecutionValue.SingleOutputFile.<init>
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:379 ActionExecutionValue.WithRichData.<init>
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:417 ActionExecutionValue.MultiOutputFile.<init>
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:434 ActionExecutionValue.SingleTree.<init>
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:466 ActionExecutionValue.MultiTree.<init>
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:224 ActionExecutionValue.toString
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:399 ActionExecutionValue.ModuleDiscovering.<init>
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:406 ActionExecutionValue.ModuleDiscovering.getDiscoveredModules
// PORT: skipped, values are compared (keys.rs values_equal), never hashed: ActionExecutionValue.hashCode
// PORT: skipped, the transform failure is the Err(String) of transform_for_shared_action: ActionExecutionValue.ActionTransformException.<init>
#[derive(Clone, Debug, Default)]
pub struct ActionExecutionValue {
    artifact_data: IndexMap<Artifact, FileArtifactValue>,
    tree_artifact_data: IndexMap<Artifact, Arc<TreeArtifactValue>>,
    rich_artifact_data: Option<Arc<RunfilesArtifactValue>>,
    /// `RunfilesArtifactValue.getMetadata()` of `rich_artifact_data` (Java computes it in the
    /// value's constructor from the producing action's input metadata).
    rich_artifact_metadata: Option<FileArtifactValue>,
    /// `discoveredModules` of a `ModuleDiscovering` value; `None` is Java's empty set.
    ///
    /// PORT: Java's subclass `ModuleDiscovering` is this field.
    discovered_modules: Option<blaze_collect::NestedSet<Artifact>>,
}

/// `TreeArtifactValue.MISSING_TREE_ARTIFACT`: a value that represents a missing tree artifact.
///
/// PORT: Java's marker is an anonymous `TreeArtifactValue` subclass whose `getChildValues`,
/// `getChildren`, `getMetadata` and `getDigest` throw `UnsupportedOperationException` and whose
/// `equals` is identity. Blaze's `TreeArtifactValue` (in `blaze_exec`) has no marker variant, so
/// the marker is this one shared instance, recognized by pointer identity
/// ([`is_missing_tree_artifact`]); code that would call one of the throwing methods on it checks
/// for it first and panics with Java's text.
// Java: com/google/devtools/build/lib/skyframe/TreeArtifactValue.java:428 TreeArtifactValue.MISSING_TREE_ARTIFACT
pub static MISSING_TREE_ARTIFACT: LazyLock<Arc<TreeArtifactValue>> = LazyLock::new(|| {
    // Java: com/google/devtools/build/lib/skyframe/TreeArtifactValue.java:431 TreeArtifactValue.createMarker
    Arc::new(TreeArtifactValue {
        child_values: Vec::new(),
        archived_representation: None,
        metadata: None,
        resolved_path: None,
    })
});

/// `TreeArtifactValue.MISSING_TREE_ARTIFACT.equals(value)` (identity).
pub fn is_missing_tree_artifact(value: &Arc<TreeArtifactValue>) -> bool {
    Arc::ptr_eq(value, &MISSING_TREE_ARTIFACT)
}

/// The argument checks at the start of `ActionExecutionValue.create(artifactData,
/// treeArtifactData, richArtifactData, discoveredModules)`, in Java's order.
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:64 ActionExecutionValue.create
fn check_output_data(
    artifact_data: &IndexMap<Artifact, FileArtifactValue>,
    tree_artifact_data: &IndexMap<Artifact, Arc<TreeArtifactValue>>,
) {
    // Use forEach instead of entrySet to avoid instantiating an EntrySet in ImmutableMap.
    for (artifact, value) in artifact_data {
        blaze_util::check_argument!(
            !artifact.is_child_of_declared_directory(),
            "{} should only be stored in a TreeArtifactValue",
            artifact
        );
        blaze_util::check_argument!(
            !value.get_type().is_file() || value.get_digest().is_some(),
            "Missing digest for {}",
            artifact
        );
    }
    for (tree, tree_value) in tree_artifact_data {
        // MISSING_TREE_ARTIFACT.getChildValues() throws.
        // Java: com/google/devtools/build/lib/skyframe/TreeArtifactValue.java:431 TreeArtifactValue.createMarker
        if is_missing_tree_artifact(tree_value) {
            panic!("UnsupportedOperationException: MISSING_TREE_ARTIFACT");
        }
        for (child, child_value) in &tree_value.child_values {
            // Ignore symlinks to directories, which don't have a digest.
            if !(!child_value.get_type().is_file() || child_value.get_digest().is_some()) {
                // PORT: the child is a `TreeFileArtifact`; its `toString` is the blaze_actions
                // artifact's `Display` (the execution-layer input's `Display` is only the exec
                // path).
                let child = match as_blaze_artifact(child) {
                    Some(artifact) => artifact.to_string(),
                    None => child.to_string(),
                };
                panic!(
                    "IllegalArgumentException: Missing digest for file {} in tree artifact {}",
                    child, tree
                );
            }
        }
    }
}

impl PartialEq for ActionExecutionValue {
    /// PORT: Java's `this == obj` shortcut is the structural comparison here (each part equals
    /// itself); the maps compare as maps (`ImmutableMap.equals`, order-independent).
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:232 ActionExecutionValue.equals
    fn eq(&self, other: &Self) -> bool {
        self.get_all_file_values() == other.get_all_file_values()
            && self.get_all_tree_artifact_values() == other.get_all_tree_artifact_values()
            // Objects.equals(getRichArtifactData(), o.getRichArtifactData())
            && self.get_rich_artifact_data() == other.get_rich_artifact_data()
            // We use shallowEquals to avoid materializing the nested sets just for
            // change-pruning. This makes change-pruning potentially less effective, but never
            // incorrect.
            && self
                .get_discovered_modules()
                .shallow_equals(Some(&other.get_discovered_modules()))
    }
}

impl ActionExecutionValue {
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:64 ActionExecutionValue.create
    pub fn create(
        artifact_data: IndexMap<Artifact, FileArtifactValue>,
        tree_artifact_data: IndexMap<Artifact, Arc<TreeArtifactValue>>,
        rich_artifact_data: Option<Arc<RunfilesArtifactValue>>,
    ) -> ActionExecutionValue {
        check_output_data(&artifact_data, &tree_artifact_data);
        if rich_artifact_data.is_some() {
            blaze_util::check_argument!(
                artifact_data.len() == 1,
                "actions with rich artifact data should have a single output file (the \
                 manifest): {:?}",
                artifact_data
            );
            blaze_util::check_argument!(
                tree_artifact_data.is_empty(),
                "actions with rich artifact data do not output tree artifacts: {:?}",
                tree_artifact_data
            );
        }
        ActionExecutionValue {
            artifact_data,
            tree_artifact_data,
            rich_artifact_data,
            rich_artifact_metadata: None,
            discovered_modules: None,
        }
    }

    /// [`ActionExecutionValue::create`] with the rich artifact data's metadata
    /// (`RunfilesArtifactValue.getMetadata()`).
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:64 ActionExecutionValue.create
    pub fn create_with_rich_metadata(
        artifact_data: IndexMap<Artifact, FileArtifactValue>,
        tree_artifact_data: IndexMap<Artifact, Arc<TreeArtifactValue>>,
        rich_artifact_data: Option<(Arc<RunfilesArtifactValue>, FileArtifactValue)>,
    ) -> ActionExecutionValue {
        check_output_data(&artifact_data, &tree_artifact_data);
        if rich_artifact_data.is_some() {
            blaze_util::check_argument!(
                artifact_data.len() == 1,
                "actions with rich artifact data should have a single output file (the \
                 manifest): {:?}",
                artifact_data
            );
            blaze_util::check_argument!(
                tree_artifact_data.is_empty(),
                "actions with rich artifact data do not output tree artifacts: {:?}",
                tree_artifact_data
            );
        }
        let (rich_artifact_data, rich_artifact_metadata) = match rich_artifact_data {
            Some((d, m)) => (Some(d), Some(m)),
            None => (None, None),
        };
        ActionExecutionValue {
            artifact_data,
            tree_artifact_data,
            rich_artifact_data,
            rich_artifact_metadata,
            discovered_modules: None,
        }
    }

    /// The `discoveredModules` argument of `create(..., discoveredModules)`:
    /// `action instanceof IncludeScannable ? getDiscoveredModules() : emptySet` (Java checks it
    /// with the other arguments).
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:145 ActionExecutionValue.create
    pub fn with_discovered_modules(
        mut self,
        discovered_modules: Option<blaze_collect::NestedSet<Artifact>>,
    ) -> ActionExecutionValue {
        let Some(discovered_modules) = discovered_modules.filter(|m| !m.is_empty()) else {
            return self;
        };
        if self.rich_artifact_data.is_some() {
            blaze_util::check_argument!(
                false,
                "actions with rich artifact data do not discover modules: {}",
                discovered_modules
            );
        }
        blaze_util::check_argument!(
            self.artifact_data.len() == 1,
            "Module-discovering actions should have a single output file (the .pcm file): {:?}",
            self.artifact_data
        );
        blaze_util::check_argument!(
            self.tree_artifact_data.is_empty(),
            "Module-discovering actions do not output tree artifacts: {:?}",
            self.tree_artifact_data
        );
        self.discovered_modules = Some(discovered_modules);
        self
    }

    /// `getDiscoveredModules()`: empty unless the value is a `ModuleDiscovering` one.
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:219 ActionExecutionValue.getDiscoveredModules
    pub fn get_discovered_modules(&self) -> blaze_collect::NestedSet<Artifact> {
        self.discovered_modules.clone().unwrap_or_else(|| {
            blaze_collect::NestedSetBuilder::empty_set(blaze_collect::Order::STABLE_ORDER)
        })
    }

    /// Returns metadata for a given artifact, if that metadata is cached in this value.
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:164 ActionExecutionValue.getExistingFileArtifactValue
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:359 ActionExecutionValue.SingleOutputFile.getExistingFileArtifactValue
    pub fn get_existing_file_artifact_value(
        &self,
        artifact: &Artifact,
    ) -> Option<&FileArtifactValue> {
        if artifact.is_child_of_declared_directory() {
            let tree = self.get_tree_artifact_value(artifact.get_parent()?)?;
            return tree
                .child_values
                .iter()
                .find(|(child, _)| child.get_exec_path() == artifact.get_exec_path())
                .map(|(_, value)| value);
        }
        self.artifact_data.get(artifact)
    }

    /// `getTreeArtifactValue(Artifact)`.
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:199 ActionExecutionValue.getTreeArtifactValue
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:441 ActionExecutionValue.SingleTree.getTreeArtifactValue
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:475 ActionExecutionValue.MultiTree.getTreeArtifactValue
    pub fn get_tree_artifact_value(&self, artifact: &Artifact) -> Option<&Arc<TreeArtifactValue>> {
        self.tree_artifact_data.get(artifact)
    }

    /// `getAllFileValues()`.
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:208 ActionExecutionValue.getAllFileValues
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:368 ActionExecutionValue.SingleOutputFile.getAllFileValues
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:422 ActionExecutionValue.MultiOutputFile.getAllFileValues
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:452 ActionExecutionValue.SingleTree.getAllFileValues
    pub fn get_all_file_values(&self) -> &IndexMap<Artifact, FileArtifactValue> {
        &self.artifact_data
    }

    /// `getAllTreeArtifactValues()`.
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:211 ActionExecutionValue.getAllTreeArtifactValues
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:447 ActionExecutionValue.SingleTree.getAllTreeArtifactValues
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:481 ActionExecutionValue.MultiTree.getAllTreeArtifactValues
    pub fn get_all_tree_artifact_values(&self) -> &IndexMap<Artifact, Arc<TreeArtifactValue>> {
        &self.tree_artifact_data
    }

    /// `getRichArtifactData()` (a runfiles tree's `RunfilesArtifactValue`).
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:215 ActionExecutionValue.getRichArtifactData
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:385 ActionExecutionValue.WithRichData.getRichArtifactData
    pub fn get_rich_artifact_data(&self) -> Option<&Arc<RunfilesArtifactValue>> {
        self.rich_artifact_data.as_ref()
    }

    /// Creates a new `ActionExecutionValue` by transforming this one's outputs so that artifact
    /// owners match the given action's outputs.
    ///
    /// The given action must be shareable (`Actions.canBeShared`) with the action that originally
    /// produced this `ActionExecutionValue`. `Err` is Java's `ActionTransformException` message.
    // Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:310 ActionExecutionValue.transformForSharedAction
    pub fn transform_for_shared_action(
        &self,
        action: &dyn Action,
    ) -> Result<ActionExecutionValue, String> {
        let outputs = action.get_outputs();
        if outputs.len() != self.artifact_data.len() + self.tree_artifact_data.len() {
            return Err(format!(
                "Cannot share {:?} with {}",
                self,
                action.to_string_java()
            ));
        }
        // Maps.uniqueIndex: duplicate keys are an IllegalArgumentException.
        let mut new_artifact_map: HashMap<OwnerlessArtifactWrapper, Artifact> = HashMap::new();
        for output in &outputs {
            if new_artifact_map
                .insert(OwnerlessArtifactWrapper(output.clone()), output.clone())
                .is_some()
            {
                panic!(
                    "IllegalArgumentException: Multiple entries with same key: {}",
                    output
                );
            }
        }
        Ok(ActionExecutionValue {
            artifact_data: transform_map(
                &self.artifact_data,
                &new_artifact_map,
                action,
                |_, v| v.clone(),
            )?,
            tree_artifact_data: transform_map(
                &self.tree_artifact_data,
                &new_artifact_map,
                action,
                |new_artifact, tree| Arc::new(transform_shared_tree(new_artifact, tree)),
            )?,
            rich_artifact_data: self.rich_artifact_data.clone(),
            rich_artifact_metadata: self.rich_artifact_metadata.clone(),
            discovered_modules: self.discovered_modules.clone(),
        })
    }

    /// `((RunfilesArtifactValue) getRichArtifactData()).getMetadata()`, if known.
    // Java: com/google/devtools/build/lib/actions/RunfilesArtifactValue.java:125 RunfilesArtifactValue.getMetadata
    pub fn get_rich_artifact_metadata(&self) -> Option<&FileArtifactValue> {
        self.rich_artifact_metadata.as_ref()
    }
}

// Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:255 ActionExecutionValue.transformMap
fn transform_map<V>(
    data: &IndexMap<Artifact, V>,
    new_artifact_map: &HashMap<OwnerlessArtifactWrapper, Artifact>,
    action: &dyn Action,
    transform: impl Fn(&Artifact, &V) -> V,
) -> Result<IndexMap<Artifact, V>, String> {
    let mut result = IndexMap::with_capacity(data.len());
    for (artifact, value) in data {
        let Some(new_artifact) = new_artifact_map.get(&OwnerlessArtifactWrapper(artifact.clone()))
        else {
            return Err(format!(
                "No output matching {}, cannot share with {}",
                artifact,
                action.to_string_java()
            ));
        };
        let transformed = transform(new_artifact, value);
        if result.insert(new_artifact.clone(), transformed).is_some() {
            panic!(
                "IllegalArgumentException: Multiple entries with same key: {}",
                new_artifact
            );
        }
    }
    Ok(result)
}

/// Transforms the children of a `TreeArtifactValue` so that owners are consistent.
// Java: com/google/devtools/build/lib/skyframe/ActionExecutionValue.java:279 ActionExecutionValue.transformSharedTree
fn transform_shared_tree(new_artifact: &Artifact, tree: &TreeArtifactValue) -> TreeArtifactValue {
    blaze_util::check_state!(
        new_artifact.is_tree_artifact(),
        "Expected tree artifact, got {}",
        new_artifact
    );
    let mut children = Vec::with_capacity(tree.child_values.len());
    for (child, value) in &tree.child_values {
        let parent_relative_path = child
            .as_artifact()
            .and_then(|a| a.get_parent_relative_path())
            .unwrap_or_else(|| panic!("tree artifact child {child} is not a TreeFileArtifact"));
        children.push((
            artifact_input(&Artifact::create_tree_output(
                new_artifact,
                parent_relative_path,
            )),
            value.clone(),
        ));
    }
    let archived_representation =
        tree.archived_representation
            .as_ref()
            .map(|(_, archived_file_value)| {
                (
                    artifact_input(&Artifact::create_archived_tree_artifact_for_tree(
                        new_artifact,
                    )),
                    archived_file_value.clone(),
                )
            });
    TreeArtifactValue::build(children, archived_representation, None)
}

#[cfg(test)]
mod transform_for_shared_action_tests {
    //! `transformForSharedAction` re-keys the outputs to the second owner's artifacts (Java
    //! `ActionExecutionValueTest` covers equality only; these check the transform itself).

    use std::any::Any;
    use std::fmt;
    use std::hash::{DefaultHasher, Hash, Hasher};

    use blaze_actions::actions::action::Action;
    use blaze_actions::actions::action_lookup::ActionLookupKey;
    use blaze_actions::actions::platform_info::empty_platform_info;
    use blaze_actions::analysis::actions::file_write_action::{Compression, FileWriteAction};
    use blaze_actions::{ActionLookupKeyRef, ActionOwner, Artifact, ArtifactRoot, RootType};
    use blaze_cmdline::Label;
    use blaze_events::location::Location;
    use blaze_exec::actions::FileArtifactValue;
    use blaze_vfs::{DigestHashFunction, FileSystemExt, UnixFileSystem};
    use indexmap::IndexMap;

    use super::ActionExecutionValue;

    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    struct Key(String);

    impl fmt::Display for Key {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "ConfiguredTargetKey{{label={}}}", self.0)
        }
    }

    impl ActionLookupKey for Key {
        fn get_label(&self) -> Option<Label> {
            Some(Label::parse_canonical(&self.0).unwrap())
        }
        fn get_configuration_checksum(&self) -> Option<String> {
            Some("abc".to_string())
        }
        fn function_name(&self) -> &'static str {
            "CONFIGURED_TARGET"
        }
        fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
            other.as_any().downcast_ref::<Key>() == Some(self)
        }
        fn key_hash(&self) -> u64 {
            let mut h = DefaultHasher::new();
            self.hash(&mut h);
            h.finish()
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    fn artifact(fs: &blaze_vfs::FileSystemRef, owner: &str) -> Artifact {
        let exec_root = fs.get_path("/execroot");
        let root =
            ArtifactRoot::as_derived_root(&exec_root, RootType::OUTPUT, &["bazel-out", "bin"]);
        let exec_path = root.get_exec_path().get_relative_str("p/out");
        Artifact::create_derived_artifact(
            root,
            exec_path,
            ActionLookupKeyRef::new(Key(owner.to_string())),
        )
    }

    fn write_action(output: &Artifact) -> FileWriteAction {
        FileWriteAction::create(
            ActionOwner::create_dummy(
                Some(Label::parse_canonical("//p:t").unwrap()),
                Location::from_file_line_column("/ws/BUILD", 1, 1),
                "genrule rule",
                "k8-fastbuild",
                "abc",
                None,
                false,
                Some(empty_platform_info()),
                Vec::new(),
                IndexMap::new(),
            ),
            output.clone(),
            "x".to_string(),
            false,
            Compression::DISALLOW,
        )
    }

    #[test]
    fn transform_for_shared_action_rekeys_outputs_to_the_second_owner() {
        // One file system: paths of different file system instances never compare equal.
        let fs: blaze_vfs::FileSystemRef = UnixFileSystem::create(DigestHashFunction::Sha256);
        let first = artifact(&fs, "//p:a");
        let second = artifact(&fs, "//p:b");
        let value = FileArtifactValue::create_for_normal_file(Some(vec![1]), None, 1);
        let mut data = IndexMap::new();
        data.insert(first.clone(), value.clone());
        let v = ActionExecutionValue::create(data, IndexMap::new(), None);

        let shared = v
            .transform_for_shared_action(&write_action(&second) as &dyn Action)
            .unwrap();
        assert_eq!(
            shared.get_existing_file_artifact_value(&second),
            Some(&value)
        );
        assert_eq!(shared.get_all_file_values().len(), 1);
        assert!(
            shared
                .get_all_file_values()
                .keys()
                .next()
                .unwrap()
                .get_artifact_owner()
                == second.get_artifact_owner()
        );
    }
}

#[cfg(test)]
mod action_execution_value_test {
    //! Port of `ActionExecutionValueTest`
    //! (src/test/java/com/google/devtools/build/lib/skyframe/ActionExecutionValueTest.java): its
    //! two `@Test` methods, `equality` (:62) and `serialization` (:135), both ignored (see the
    //! reasons). Neither covers the "Missing digest" checks of `ActionExecutionValue.create`
    //! (skyframe/ActionExecutionValue.java:70-93); the tests below them check those against the
    //! Java lines and are marked as not from Java.

    use std::any::Any;
    use std::fmt;
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::panic::AssertUnwindSafe;
    use std::sync::Arc;

    use blaze_actions::actions::action_lookup::ActionLookupKey;
    use blaze_actions::actions::artifact::SpecialArtifactType;
    use blaze_actions::{ActionLookupData, ActionLookupKeyRef, Artifact, ArtifactRoot, RootType};
    use blaze_cmdline::Label;
    use blaze_collect::{NestedSet, NestedSetBuilder, Order};
    use blaze_exec::actions::action_adapters::artifact_input;
    use blaze_exec::actions::{FileArtifactValue, TreeArtifactValue};
    use blaze_vfs::{DigestHashFunction, FileSystemExt, FileSystemRef, UnixFileSystem};
    use indexmap::IndexMap;

    use super::{ActionExecutionValue, MISSING_TREE_ARTIFACT};

    /// `ActionsTestUtil.NULL_ARTIFACT_OWNER`.
    #[derive(Clone, Debug, PartialEq, Eq, Hash)]
    struct NullArtifactOwner;

    impl fmt::Display for NullArtifactOwner {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("NULL_ARTIFACT_OWNER")
        }
    }

    impl ActionLookupKey for NullArtifactOwner {
        fn get_label(&self) -> Option<Label> {
            None
        }
        fn get_configuration_checksum(&self) -> Option<String> {
            None
        }
        fn function_name(&self) -> &'static str {
            "NULL_ARTIFACT_OWNER"
        }
        fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
            other.as_any().downcast_ref::<NullArtifactOwner>().is_some()
        }
        fn key_hash(&self) -> u64 {
            let mut h = DefaultHasher::new();
            self.hash(&mut h);
            h.finish()
        }
        fn as_any(&self) -> &dyn Any {
            self
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/ActionExecutionValueTest.java:58 ActionExecutionValueTest.OUTPUT_ROOT
    fn output_root() -> ArtifactRoot {
        let fs: FileSystemRef = UnixFileSystem::create(DigestHashFunction::Sha256);
        ArtifactRoot::as_derived_root(&fs.get_path("/execroot"), RootType::OUTPUT, &["out"])
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/ActionExecutionValueTest.java:214 ActionExecutionValueTest.output
    fn output(root: &ArtifactRoot, root_relative_path: &str) -> Artifact {
        Artifact::create_derived_artifact(
            root.clone(),
            root.get_exec_path().get_relative_str(root_relative_path),
            ActionLookupKeyRef::new(NullArtifactOwner),
        )
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/ActionExecutionValueTest.java:229 ActionExecutionValueTest.tree
    fn tree(root: &ArtifactRoot, root_relative_path: &str) -> Artifact {
        let result = Artifact::create_special_artifact(
            root.clone(),
            root.get_exec_path().get_relative_str(root_relative_path),
            ActionLookupKeyRef::new(NullArtifactOwner),
            SpecialArtifactType::TREE,
        );
        // ACTION_LOOKUP_DATA_1 = ActionLookupData.create(KEY, 1)
        result.set_generating_action_key(ActionLookupData::create(
            ActionLookupKeyRef::new(NullArtifactOwner),
            1,
        ));
        result
    }

    fn panic_message(f: impl FnOnce()) -> String {
        let payload = std::panic::catch_unwind(AssertUnwindSafe(f))
            .expect_err("expected a panic, nothing was thrown");
        payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default()
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/ActionExecutionValueTest.java:62 ActionExecutionValueTest.equality
    ///
    /// PORT: Guava's `EqualsTester` is `equals_tester` (each member equals the members of its
    /// group, and no member of another group; hashes are not compared: Blaze never hashes these
    /// values). The three `outputSymlinks` groups are `equality_fileset_output_groups`. Java adds
    /// three groups that are bare `ImmutableMap`s of tree values (no `ActionExecutionValue`):
    /// unequal to every value by type, they test the maps' (and so `TreeArtifactValue`'s)
    /// equality, which `equals_tester` checks here on the maps themselves.
    #[test]
    fn equality() {
        let root = output_root();
        let value_1_remote = || FileArtifactValue::create_for_remote_file(vec![], 0, 1);
        let value_2_remote = || FileArtifactValue::create_for_remote_file(vec![], 0, 2);
        // output(rootRelativePath, generatingAction): ACTION_LOOKUP_DATA_1 or _2.
        let output_of = |name: &str, index: i32| {
            let result = output(&root, name);
            result.set_generating_action_key(ActionLookupData::create(
                ActionLookupKeyRef::new(NullArtifactOwner),
                index,
            ));
            result
        };
        let out = |name: &str| output_of(name, 1);
        let tree1 = tree(&root, "tree1");
        let tree_value = |value: FileArtifactValue| {
            Arc::new(TreeArtifactValue::build(
                vec![(
                    artifact_input(&Artifact::create_tree_output_str(&tree1, "file1")),
                    value,
                )],
                None,
                None,
            ))
        };
        let tree1_value1 = tree_value(value_1_remote());
        let tree1_value2 = tree_value(value_2_remote());
        // TreeArtifactValue.empty()
        let empty = || Arc::new(TreeArtifactValue::build(vec![], None, None));

        let with_artifact_data = |entries: Vec<(Artifact, FileArtifactValue)>| {
            ActionExecutionValue::create(entries.into_iter().collect(), IndexMap::new(), None)
        };
        let with_tree_artifact_data = |entries: Vec<(Artifact, Arc<TreeArtifactValue>)>| {
            ActionExecutionValue::create(IndexMap::new(), entries.into_iter().collect(), None)
        };
        let with_discovered_modules = |modules: NestedSet<Artifact>| {
            ActionExecutionValue::create(
                [(out("modules.pcm"), value_1_remote())]
                    .into_iter()
                    .collect(),
                IndexMap::new(),
                None,
            )
            .with_discovered_modules(Some(modules))
        };
        let file1_set = || NestedSetBuilder::create(Order::STABLE_ORDER, [out("file1")]);

        equals_tester(&[
            vec![with_artifact_data(vec![(out("file1"), value_1_remote())])],
            vec![with_artifact_data(vec![(out("file1"), value_2_remote())])],
            vec![with_artifact_data(vec![(
                output_of("file1", 2),
                value_1_remote(),
            )])],
            vec![with_artifact_data(vec![(out("file2"), value_1_remote())])],
            vec![with_artifact_data(vec![
                (out("file1"), value_1_remote()),
                (out("file2"), value_2_remote()),
            ])],
            // treeArtifactData
            vec![with_tree_artifact_data(vec![(tree1.clone(), empty())])],
            vec![with_tree_artifact_data(vec![(
                tree(&root, "tree2"),
                empty(),
            )])],
            // discoveredModules
            vec![
                with_discovered_modules(file1_set()),
                with_discovered_modules(file1_set()),
            ],
            vec![with_discovered_modules(NestedSetBuilder::create(
                Order::STABLE_ORDER,
                [output_of("file1", 2)],
            ))],
            vec![with_discovered_modules(
                NestedSetBuilder::stable_order().add(out("file2")).build(),
            )],
            vec![with_discovered_modules(
                NestedSetBuilder::stable_order()
                    .add(out("file1"))
                    .add(out("file2"))
                    .build(),
            )],
            // Does not detect equality for identical sets with different shape.
            vec![with_discovered_modules(
                NestedSetBuilder::stable_order()
                    .add(out("file1"))
                    .add_transitive(&NestedSetBuilder::create(
                        Order::STABLE_ORDER,
                        [out("file2")],
                    ))
                    .build(),
            )],
        ]);
        // The bare-map groups.
        let tree_map = |entries: Vec<(Artifact, Arc<TreeArtifactValue>)>| {
            entries.into_iter().collect::<IndexMap<_, _>>()
        };
        equals_tester(&[
            vec![tree_map(vec![
                (tree1.clone(), empty()),
                (tree(&root, "tree2"), empty()),
            ])],
            vec![tree_map(vec![(tree1.clone(), tree1_value1)])],
            vec![tree_map(vec![(tree1.clone(), tree1_value2)])],
        ]);
    }

    /// Guava's `EqualsTester.testEquals` without the hash checks: every member equals itself and
    /// the members of its group, and no member of another group.
    fn equals_tester<T: PartialEq + fmt::Debug>(groups: &[Vec<T>]) {
        for (i, group) in groups.iter().enumerate() {
            for (j, other) in groups.iter().enumerate() {
                for a in group {
                    for b in other {
                        assert_eq!(a == b, i == j, "group {i} vs group {j}:\n{a:?}\n{b:?}");
                    }
                }
            }
        }
    }

    /// The three `outputSymlinks` equality groups of `equality` (`createWithFilesetOutput` of
    /// `FilesetOutputTree`s of `symlink1`, `symlink2` and both). They stay ignored when the rest
    /// of `equality` is ported. (`serialization`'s fileset value is inside that ignored test.)
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/ActionExecutionValueTest.java:103 ActionExecutionValueTest.equality
    #[test]
    #[ignore = "skipped (dead-at-pin): grep -rn setOutputFileKind src/main/java at the pin finds only its declaration, RuleClass.java:1517 (javadoc: it exists only for the non-open-sourced fileset rule); no rule class gives an output the FILESET kind, so RuleContext.java:668 never creates a fileset artifact; a fileset symlink tree reaching the rich data panics (skyframe_action_executor.rs, SymlinkTreeAction.reconstructRichDataOnActionCacheHit)"]
    fn equality_fileset_output_groups() {}

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/ActionExecutionValueTest.java:135 ActionExecutionValueTest.serialization
    #[test]
    #[ignore = "not applicable (root, 2026-12-04, serialization): out of scope: Skyframe serialization for remote analysis caching (decisions 2026-11-19)"]
    fn serialization() {}

    /// Package I2: `ActionExecutionValueTest.equality`'s groups of output files, over
    /// `Key::values_equal`, with local file values; then the remote values' `equals`, which tests
    /// the class of its argument only (FileArtifactValue.java:756, :903): a plain remote value
    /// equals one with materialization data, not the reverse. Before (remote values never
    /// pruned): the plain remote value was not equal to itself.
    // Java: src/test/java/com/google/devtools/build/lib/skyframe/ActionExecutionValueTest.java:62 ActionExecutionValueTest.equality
    #[test]
    fn values_equal_of_output_files() {
        use crate::keys::ActionExecutionKey;
        use blaze_skyframe::Key;
        use blaze_skyframe::testing::values_equal_tester;
        let root = output_root();
        let local = |d: u8| FileArtifactValue::create_for_normal_file(Some(vec![d]), None, 1);
        let with = |entries: &[(&str, FileArtifactValue)]| {
            ActionExecutionValue::create(
                entries
                    .iter()
                    .map(|(name, value)| (output(&root, name), value.clone()))
                    .collect(),
                IndexMap::new(),
                None,
            )
        };
        values_equal_tester::<ActionExecutionKey>(&[
            vec![with(&[("file1", local(1))]), with(&[("file1", local(1))])],
            vec![with(&[("file1", local(2))])],
            vec![with(&[("file2", local(1))])],
            vec![with(&[("file1", local(1)), ("file2", local(2))])],
        ]);
        let remote = with(&[(
            "file1",
            FileArtifactValue::create_for_remote_file(vec![1], 1, 1),
        )]);
        let with_materialization_data = with(&[(
            "file1",
            FileArtifactValue::create_for_remote_file_with_materialization_data(
                vec![1],
                1,
                1,
                None,
                false,
            ),
        )]);
        assert!(ActionExecutionKey::values_equal(&remote, &remote));
        assert!(ActionExecutionKey::values_equal(
            &remote,
            &with_materialization_data
        ));
        assert!(!ActionExecutionKey::values_equal(
            &with_materialization_data,
            &remote
        ));
    }

    /// Package I2: an output artifact recomputed to equal local metadata prunes its parent; a
    /// completion value (a Java singleton) always does.
    #[test]
    fn recomputed_equal_artifact_and_completion_prune_parent() {
        use crate::artifact_function::ArtifactValue;
        use crate::completion_function::TargetCompletionValue;
        use crate::keys::{ArtifactKey, TargetCompletionKey};
        use blaze_skyframe::testing::parent_rebuilt;
        let root = output_root();
        let key = ArtifactKey(output(&root, "file1"));
        let local = |d: u8| {
            ArtifactValue::File(FileArtifactValue::create_for_normal_file(
                Some(vec![d]),
                None,
                1,
            ))
        };
        assert!(!parent_rebuilt(key.clone(), local(1), local(1)));
        assert!(parent_rebuilt(key, local(1), local(2)));
        let completion = TargetCompletionKey {
            action_lookup_key: ActionLookupKeyRef::new(NullArtifactOwner),
            output_groups: Default::default(),
            context_flags: Default::default(),
            will_test: false,
        };
        assert!(!parent_rebuilt(
            completion,
            TargetCompletionValue::default(),
            TargetCompletionValue::default()
        ));
    }

    /// Not a Java test: the first `checkArgument` of `ActionExecutionValue.create`
    /// (skyframe/ActionExecutionValue.java:72-75).
    #[test]
    fn create_rejects_tree_child_in_artifact_data() {
        let root = output_root();
        let tree = tree(&root, "tree");
        let child = Artifact::create_tree_output_str(&tree, "file1");
        let mut data = IndexMap::new();
        data.insert(
            child.clone(),
            FileArtifactValue::create_for_remote_file(vec![1], 1, 1),
        );
        assert_eq!(
            panic_message(|| {
                ActionExecutionValue::create(data, IndexMap::new(), None);
            }),
            format!(
                "IllegalArgumentException: {child} should only be stored in a TreeArtifactValue"
            )
        );
    }

    /// Not a Java test: the "Missing digest" check of `ActionExecutionValue.create` for an output
    /// file (skyframe/ActionExecutionValue.java:76-79).
    #[test]
    fn create_rejects_file_without_digest() {
        let root = output_root();
        let file = output(&root, "file1");
        let mut data = IndexMap::new();
        data.insert(
            file.clone(),
            FileArtifactValue::create_for_normal_file(None, None, 1),
        );
        assert_eq!(
            panic_message(|| {
                ActionExecutionValue::create(data, IndexMap::new(), None);
            }),
            format!("IllegalArgumentException: Missing digest for {file}")
        );
    }

    /// Not a Java test: a value that is not a file needs no digest
    /// (skyframe/ActionExecutionValue.java:77 `!value.getType().isFile()`).
    #[test]
    fn create_accepts_non_file_without_digest() {
        let root = output_root();
        let mut data = IndexMap::new();
        data.insert(
            output(&root, "dir"),
            FileArtifactValue::create_for_directory_with_mtime(0),
        );
        let value = ActionExecutionValue::create(data, IndexMap::new(), None);
        assert_eq!(value.get_all_file_values().len(), 1);
    }

    /// Not a Java test: the "Missing digest" check for a tree artifact child
    /// (skyframe/ActionExecutionValue.java:80-92).
    #[test]
    fn create_rejects_tree_child_without_digest() {
        let root = output_root();
        let tree = tree(&root, "tree");
        let child = Artifact::create_tree_output_str(&tree, "file1");
        let tree_value = TreeArtifactValue {
            child_values: vec![(
                artifact_input(&child),
                FileArtifactValue::create_for_normal_file(None, None, 1),
            )],
            archived_representation: None,
            metadata: None,
            resolved_path: None,
        };
        let mut tree_data = IndexMap::new();
        tree_data.insert(tree.clone(), Arc::new(tree_value));
        assert_eq!(
            panic_message(|| {
                ActionExecutionValue::create(IndexMap::new(), tree_data, None);
            }),
            format!(
                "IllegalArgumentException: Missing digest for file {child} in tree artifact {tree}"
            )
        );
    }

    /// Not a Java test: `MISSING_TREE_ARTIFACT.getChildValues()` throws
    /// (skyframe/TreeArtifactValue.java:445) when `ActionExecutionValue.create` visits the tree
    /// values (skyframe/ActionExecutionValue.java:81-83).
    #[test]
    fn create_with_missing_tree_artifact_throws() {
        let root = output_root();
        let mut tree_data = IndexMap::new();
        tree_data.insert(tree(&root, "tree"), MISSING_TREE_ARTIFACT.clone());
        assert_eq!(
            panic_message(|| {
                ActionExecutionValue::create(IndexMap::new(), tree_data, None);
            }),
            "UnsupportedOperationException: MISSING_TREE_ARTIFACT"
        );
    }
}
