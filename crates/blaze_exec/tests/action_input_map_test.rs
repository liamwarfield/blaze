//! Port of `ActionInputMapTest`
//! (src/test/java/com/google/devtools/build/lib/actions/ActionInputMapTest.java).
//!
//! PORT: Java's `TestMetadata.create(id)` is a regular file value whose digest and size are `id`;
//! `isSameInstanceAs` assertions compare values that differ between the candidates.

use std::any::Any;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use blaze_actions::actions::action_lookup::ActionLookupKey;
use blaze_actions::actions::artifact::SpecialArtifactType;
use blaze_actions::{ActionLookupData, ActionLookupKeyRef, Artifact, ArtifactRoot, RootType};
use blaze_cmdline::Label;
use blaze_exec::actions::action_adapters::artifact_input;
use blaze_exec::actions::{
    ActionInputMap, ActionInputRef, BasicActionInput, FileArtifactValue, InputMetadataProvider,
    TreeArtifactValue,
};
use blaze_vfs::{DigestHashFunction, FileSystemExt, PathFragment, UnixFileSystem};

/// The owner of the test's tree artifacts (`ConfiguredTargetKey` of `//foo:bar`).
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

/// `ActionsTestUtil.createTreeArtifactWithGeneratingAction(outputRoot, rootRelativePath)`
/// for the output root `out` of the execroot `exec_root`.
fn create_tree_artifact(exec_root: &str, root_relative_path: &str) -> Artifact {
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    let exec_root = fs.get_path(exec_root);
    let output_root = ArtifactRoot::as_derived_root(&exec_root, RootType::OUTPUT, &["out"]);
    let exec_path = output_root
        .get_exec_path()
        .get_relative_str(root_relative_path);
    let owner = ActionLookupKeyRef::new(Key("//foo:bar".to_string()));
    let tree_artifact = Artifact::create_special_artifact(
        output_root,
        exec_path,
        owner.clone(),
        SpecialArtifactType::TREE,
    );
    tree_artifact.set_generating_action_key(ActionLookupData::create(owner, 0));
    tree_artifact
}

fn new_map() -> ActionInputMap {
    ActionInputMap::new()
}

/// `TestMetadata.create(id)`.
fn test_metadata(id: u8) -> FileArtifactValue {
    FileArtifactValue::create_for_normal_file(Some(vec![id]), None, id as i64)
}

/// `new TestInput(path)` / `ActionInputHelper.fromPath(path)`.
fn from_path(path: &str) -> ActionInputRef {
    ActionInputRef::new(BasicActionInput::from_path(path))
}

fn from_path_fragment(path: &PathFragment) -> ActionInputRef {
    ActionInputRef::new(BasicActionInput::from_path_fragment(path.clone()))
}

/// `createTreeArtifact(rootRelativePath)`.
fn tree_artifact(root_relative_path: &str) -> Artifact {
    create_tree_artifact("/execroot", root_relative_path)
}

/// `TreeArtifactValue.newBuilder(tree).putChild(child, metadata)...build()`.
fn tree_value(children: &[(&Artifact, FileArtifactValue)]) -> Arc<TreeArtifactValue> {
    Arc::new(TreeArtifactValue::build(
        children
            .iter()
            .map(|(child, metadata)| (artifact_input(child), metadata.clone()))
            .collect(),
        None,
        None,
    ))
}

// assertContains / assertContainsFile
fn assert_contains_file(map: &ActionInputMap, input: &ActionInputRef, id: u8) {
    assert_eq!(
        map.get_input_metadata_checked(input).cloned(),
        Some(test_metadata(id))
    );
    assert_eq!(map.get_input(input.get_exec_path()), Some(input.clone()));
}

// assertContainsTree
fn assert_contains_tree(map: &ActionInputMap, tree: &Artifact, value: &Arc<TreeArtifactValue>) {
    let tree_input = artifact_input(tree);
    let got = map.get_tree_metadata(&tree_input).unwrap();
    assert!(Arc::ptr_eq(&got, value));
    assert_eq!(
        map.get_input_metadata_checked(&tree_input).cloned(),
        value.metadata.clone()
    );
    assert_eq!(map.get_input(tree.get_exec_path()), Some(tree_input));
}

// assertDoesNotContain
fn assert_does_not_contain(map: &ActionInputMap, input: &ActionInputRef) {
    assert_eq!(map.get_input_metadata_checked(input).cloned(), None);
    assert_eq!(map.get_input(input.get_exec_path()), None);
}

#[test]
fn basic_put_and_lookup() {
    let mut map = new_map();
    let input = from_path("/abc/def");
    map.put(input.clone(), test_metadata(5));
    assert_contains_file(&map, &input, 5);
    assert_eq!(
        map.get_metadata(&PathFragment::create("blah")).cloned(),
        None
    );
    assert_eq!(map.get_input(&PathFragment::create("blah")), None);
}

#[test]
fn put_ignores_subsequent_puts() {
    let mut map = new_map();
    let abc = from_path("/abc/def");
    let ghi = from_path("/ghi/jkl");
    map.put(abc.clone(), test_metadata(5));
    map.put(abc.clone(), test_metadata(6));
    map.put(ghi.clone(), test_metadata(7));
    map.put(ghi.clone(), test_metadata(8));
    assert_eq!(map.size_for_debugging(), 2);
    assert_contains_file(&map, &abc, 5);
    assert_contains_file(&map, &ghi, 7);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ActionInputMapTest.java:78 ActionInputMapTest.clear_removesAllElements
#[test]
fn clear_removes_all_elements() {
    let mut map = new_map();
    let input1 = from_path("/abc/def");
    let input2 = from_path("/ghi/jkl");
    let tree = tree_artifact("tree");
    let tree_child = Artifact::create_tree_output_str(&tree, "child");
    map.put(input1.clone(), test_metadata(1));
    map.put(input2.clone(), test_metadata(2));
    map.put_tree_artifact(
        artifact_input(&tree),
        tree_value(&[(&tree_child, test_metadata(3))]),
    );
    // Sanity check
    assert_eq!(map.size_for_debugging(), 3);

    map.clear();

    assert_eq!(map.size_for_debugging(), 0);
    assert_does_not_contain(&map, &input1);
    assert_does_not_contain(&map, &input2);
    assert_does_not_contain(&map, &artifact_input(&tree));
    assert_does_not_contain(&map, &artifact_input(&tree_child));
}

#[test]
fn put_tree_artifact_adds_empty_tree_artifact() {
    let mut map = new_map();
    let tree = tree_artifact("tree");
    let empty = tree_value(&[]);

    map.put_tree_artifact(artifact_input(&tree), empty.clone());

    assert_eq!(map.size_for_debugging(), 1);
    assert_contains_tree(&map, &tree, &empty);
}

#[test]
fn put_tree_artifact_adds_tree_artifact_and_all_children() {
    let mut map = new_map();
    let tree = tree_artifact("tree");
    let child1 = Artifact::create_tree_output_str(&tree, "child1");
    let child2 = Artifact::create_tree_output_str(&tree, "child2");
    let value = tree_value(&[(&child1, test_metadata(1)), (&child2, test_metadata(2))]);

    map.put_tree_artifact(artifact_input(&tree), value.clone());

    assert_eq!(map.size_for_debugging(), 1);
    assert_contains_tree(&map, &tree, &value);
    assert_contains_file(&map, &artifact_input(&child1), 1);
    assert_contains_file(&map, &artifact_input(&child2), 2);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ActionInputMapTest.java:132 ActionInputMapTest.putTreeArtifact_mixedTreeAndFiles_addsTreeAndChildren
#[test]
fn put_tree_artifact_mixed_tree_and_files_adds_tree_and_children() {
    let mut map = new_map();
    let tree = tree_artifact("tree");
    let child = Artifact::create_tree_output_str(&tree, "child");
    let file = from_path("file");
    map.put(file.clone(), test_metadata(2));
    let tree_value = tree_value(&[(&child, test_metadata(1))]);

    map.put_tree_artifact(artifact_input(&tree), tree_value.clone());

    assert_contains_tree(&map, &tree, &tree_value);
    assert_contains_file(&map, &artifact_input(&child), 1);
    assert_contains_file(&map, &file, 2);
}

#[test]
fn put_tree_artifact_multiple_trees_adds_all_trees_and_children() {
    let mut map = new_map();
    let tree1 = tree_artifact("tree1");
    let tree1_file = Artifact::create_tree_output_str(&tree1, "file");
    let tree1_value = tree_value(&[(&tree1_file, test_metadata(1))]);
    let tree2 = tree_artifact("tree2");
    let tree2_file = Artifact::create_tree_output_str(&tree2, "file");
    let tree2_value = tree_value(&[(&tree2_file, test_metadata(2))]);

    map.put_tree_artifact(artifact_input(&tree1), tree1_value.clone());
    map.put_tree_artifact(artifact_input(&tree2), tree2_value.clone());

    assert_eq!(map.size_for_debugging(), 2);
    assert_contains_tree(&map, &tree1, &tree1_value);
    assert_contains_file(&map, &artifact_input(&tree1_file), 1);
    assert_contains_tree(&map, &tree2, &tree2_value);
    assert_contains_file(&map, &artifact_input(&tree2_file), 2);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ActionInputMapTest.java:172 ActionInputMapTest.putTreeArtifact_multipleTreesUnderSameDirectory_addsAllTrees
#[test]
fn put_tree_artifact_multiple_trees_under_same_directory_adds_all_trees() {
    let mut map = new_map();
    let tree1 = tree_artifact("dir/tree1");
    let tree2 = tree_artifact("dir/tree2");
    let tree3 = tree_artifact("dir/tree3");
    // TreeArtifactValue.empty(): one value.
    let empty = tree_value(&[]);

    map.put_tree_artifact(artifact_input(&tree1), empty.clone());
    map.put_tree_artifact(artifact_input(&tree2), empty.clone());
    map.put_tree_artifact(artifact_input(&tree3), empty.clone());

    assert_contains_tree(&map, &tree1, &empty);
    assert_contains_tree(&map, &tree2, &empty);
    assert_contains_tree(&map, &tree3, &empty);
}

#[test]
fn put_tree_artifact_after_put_tree_artifact_with_same_exec_path_does_nothing() {
    let mut map = new_map();
    let tree1 = tree_artifact("tree");
    let tree2 = tree_artifact("tree");
    let tree2_file = Artifact::create_tree_output_str(&tree2, "file");
    let tree1_value = tree_value(&[]);
    let tree2_value = tree_value(&[(&tree2_file, test_metadata(1))]);
    map.put_tree_artifact(artifact_input(&tree1), tree1_value.clone());

    map.put_tree_artifact(artifact_input(&tree2), tree2_value);

    assert_contains_tree(&map, &tree1, &tree1_value);
    assert_does_not_contain(&map, &artifact_input(&tree2_file));
}

#[test]
#[should_panic(expected = "IllegalArgumentException")]
fn put_tree_artifact_same_exec_path_as_a_regular_file_fails() {
    let mut map = new_map();
    let tree = tree_artifact("tree");
    let file = from_path_fragment(tree.get_exec_path());
    map.put(file, test_metadata(1));

    map.put_tree_artifact(artifact_input(&tree), tree_value(&[]));
}

// Java: @TestParameter PutOrder (DECLARED, REVERSE).
fn put_tree_artifact_nested_file_returns_nested_file_from_exec_path(reverse: bool) {
    let mut map = new_map();
    let tree = tree_artifact("tree");
    let tree_file = Artifact::create_tree_output_str(&tree, "file");
    let file = from_path_fragment(tree_file.get_exec_path());
    let value = tree_value(&[(&tree_file, test_metadata(1))]);

    if reverse {
        map.put_tree_artifact(artifact_input(&tree), value);
        map.put(file.clone(), test_metadata(2));
    } else {
        map.put(file.clone(), test_metadata(2));
        map.put_tree_artifact(artifact_input(&tree), value);
    }

    assert_eq!(
        map.get_input_metadata_checked(&file).cloned(),
        Some(test_metadata(2))
    );
    assert_eq!(
        map.get_input_metadata_checked(&artifact_input(&tree_file))
            .cloned(),
        Some(test_metadata(1))
    );
    let input = map.get_input(tree_file.get_exec_path()).unwrap();
    // isSameInstanceAs(file): the plain input, not the tree file artifact.
    assert!(input.as_artifact().is_none());
}

#[test]
fn put_tree_artifact_nested_file_returns_nested_file_from_exec_path_declared() {
    put_tree_artifact_nested_file_returns_nested_file_from_exec_path(false);
}

#[test]
fn put_tree_artifact_nested_file_returns_nested_file_from_exec_path_reverse() {
    put_tree_artifact_nested_file_returns_nested_file_from_exec_path(true);
}

#[test]
fn put_tree_file_artifact_adds_entry() {
    let mut map = new_map();
    let tree_file = Artifact::create_tree_output_str(&tree_artifact("tree"), "file");

    map.put(artifact_input(&tree_file), test_metadata(1));

    // PORT: Java's assertContainsFile also looks the tree file up as an input
    // (getInputMetadata), which finds it by its own exec path because its parent is not in
    // the map.
    assert_contains_file(&map, &artifact_input(&tree_file), 1);
}

#[test]
#[should_panic(expected = "IllegalArgumentException")]
fn put_same_exec_path_as_a_tree_fails() {
    let mut map = new_map();
    let tree = tree_artifact("tree");
    let file = from_path_fragment(tree.get_exec_path());
    map.put_tree_artifact(artifact_input(&tree), tree_value(&[]));

    map.put(file, test_metadata(1));
}

#[test]
#[should_panic(expected = "IllegalArgumentException")]
fn put_tree_artifact_fails() {
    let mut map = new_map();
    let tree = tree_artifact("tree");

    map.put(artifact_input(&tree), test_metadata(1));
}

#[test]
fn get_metadata_action_input_with_tree_exec_path_returns_tree_artifact_entries() {
    let mut map = new_map();
    let tree = tree_artifact("tree");
    let empty = tree_value(&[]);
    map.put_tree_artifact(artifact_input(&tree), empty.clone());
    let input = from_path_fragment(tree.get_exec_path());

    assert_eq!(
        map.get_input_metadata_checked(&input).cloned(),
        empty.metadata.clone()
    );
}

#[test]
fn get_metadata_action_input_with_tree_file_exec_path_returns_tree_artifact_entries() {
    let mut map = new_map();
    let tree = tree_artifact("tree");
    let tree_file = Artifact::create_tree_output_str(&tree, "file");
    map.put_tree_artifact(
        artifact_input(&tree),
        tree_value(&[(&tree_file, test_metadata(1))]),
    );
    let input = from_path_fragment(tree_file.get_exec_path());

    assert_eq!(
        map.get_input_metadata_checked(&input).cloned(),
        Some(test_metadata(1))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ActionInputMapTest.java:305 ActionInputMapTest.getMetadata_artifactWithTreeFileExecPath_returnsNull
#[test]
fn get_metadata_artifact_with_tree_file_exec_path_returns_null() {
    let mut map = new_map();
    let tree = tree_artifact("tree");
    let tree_file = Artifact::create_tree_output_str(&tree, "file");
    map.put_tree_artifact(
        artifact_input(&tree),
        tree_value(&[(&tree_file, test_metadata(1))]),
    );
    // ActionsTestUtil.createArtifactWithExecPath(artifactRoot, treeFile.getExecPath()): an
    // output root, so DerivedArtifact.create(root, execPath, NULL_ARTIFACT_OWNER)
    // (ActionsTestUtil.java:274). The owner plays no part in the lookup; the tree's owner
    // stands for NULL_ARTIFACT_OWNER.
    let artifact = Artifact::create_derived_artifact(
        tree.get_root().clone(),
        tree_file.get_exec_path().clone(),
        tree.get_action_lookup_key().clone(),
    );

    // Even though we could match the artifact by exec path, it was not registered as a nested
    // artifact -- only the tree file was.
    assert_eq!(
        map.get_input_metadata_checked(&artifact_input(&artifact))
            .cloned(),
        None
    );
}

#[test]
fn get_metadata_missing_file_within_tree_returns_null() {
    let mut map = new_map();
    let tree = tree_artifact("tree");
    let file = Artifact::create_tree_output_str(&tree, "file");
    map.put_tree_artifact(
        artifact_input(&tree),
        tree_value(&[(&file, test_metadata(1))]),
    );
    let nonexistent_tree_file = Artifact::create_tree_output_str(&tree, "nonexistent");

    assert_does_not_contain(&map, &artifact_input(&nonexistent_tree_file));
}

#[test]
#[should_panic(expected = "IllegalArgumentException")]
fn get_input_metadata_tree_file_under_file_fails() {
    let mut map = new_map();
    let tree = tree_artifact("tree");
    let child = Artifact::create_tree_output_str(&tree, "file");
    let file = from_path_fragment(tree.get_exec_path());
    map.put(file, test_metadata(1));

    map.get_input_metadata_checked(&artifact_input(&child));
}

#[test]
fn get_tree_metadata_for_prefix_non_tree() {
    let mut map = new_map();
    let file = from_path("some/file");
    map.put(file.clone(), test_metadata(1));

    let path = file.get_exec_path();
    assert!(map.get_enclosing_tree_metadata(path).cloned().is_none());
    assert!(
        map.get_enclosing_tree_metadata(&path.get_parent_directory().unwrap())
            .cloned()
            .is_none()
    );
    assert!(
        map.get_enclosing_tree_metadata(&path.get_child("under"))
            .cloned()
            .is_none()
    );
}

#[test]
fn get_tree_metadata_for_prefix_empty_tree() {
    let mut map = new_map();
    let tree = tree_artifact("a/tree");
    let value = tree_value(&[]);
    map.put_tree_artifact(artifact_input(&tree), value.clone());

    let path = tree.get_exec_path();
    assert!(
        map.get_enclosing_tree_metadata(&path.get_parent_directory().unwrap())
            .cloned()
            .is_none()
    );
    assert!(Arc::ptr_eq(
        &map.get_enclosing_tree_metadata(path).cloned().unwrap(),
        &value
    ));
    assert!(Arc::ptr_eq(
        &map.get_enclosing_tree_metadata(&path.get_child("under"))
            .cloned()
            .unwrap(),
        &value
    ));
}

#[test]
fn get_tree_metadata_for_prefix_non_empty_tree() {
    let mut map = new_map();
    let tree = tree_artifact("a/tree");
    let child = Artifact::create_tree_output_str(&tree, "some/child");
    let value = tree_value(&[(&child, test_metadata(1))]);
    map.put_tree_artifact(artifact_input(&tree), value.clone());

    let tree_path = tree.get_exec_path();
    let child_path = child.get_exec_path();
    assert!(
        map.get_enclosing_tree_metadata(&tree_path.get_parent_directory().unwrap())
            .cloned()
            .is_none()
    );
    for path in [
        tree_path.clone(),
        child_path.clone(),
        child_path.get_parent_directory().unwrap(),
        child_path.get_child("under"),
    ] {
        assert!(Arc::ptr_eq(
            &map.get_enclosing_tree_metadata(&path).cloned().unwrap(),
            &value
        ));
    }
}

#[test]
fn getters_missing_tree_return_null() {
    let mut map = new_map();
    map.put_tree_artifact(artifact_input(&tree_artifact("tree")), tree_value(&[]));
    let other_tree = tree_artifact("other");

    let other_tree_input = artifact_input(&other_tree);
    assert_eq!(
        map.get_input_metadata_checked(&other_tree_input).cloned(),
        None
    );
    assert!(map.get_tree_metadata(&other_tree_input).is_none());
    assert_does_not_contain(
        &map,
        &artifact_input(&Artifact::create_tree_output_str(&other_tree, "child")),
    );
}

/// Run against the map that replaces Java's open-addressed table. Java's `new Random()` is
/// unseeded; a fixed seed here (splitmix64).
// Java: src/test/java/com/google/devtools/build/lib/actions/ActionInputMapTest.java:391 ActionInputMapTest.stress
#[test]
fn stress() {
    let mut state: u64 = 0x5eed_1234_abcd_0001;
    let mut next = move || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    // `TestMetadata.create(i)` for i up to 100000.
    let metadata =
        |i: u32| FileArtifactValue::create_for_normal_file(Some(i.to_be_bytes().to_vec()), None, 1);
    let mut data: Vec<(ActionInputRef, u32)> = Vec::new();
    {
        let mut deduper: std::collections::HashSet<PathFragment> = std::collections::HashSet::new();
        for i in 0..100_000u32 {
            let bytes: Vec<u8> = (0..80).map(|_| (next() as u8) & 0x7f).collect();
            let next_input = from_path(std::str::from_utf8(&bytes).unwrap());
            if deduper.insert(next_input.get_exec_path().clone()) {
                data.push((next_input, i));
            }
        }
    }
    let mut map = new_map();
    for _iteration in 0..20 {
        map.clear();
        // Collections.shuffle(data)
        for i in (1..data.len()).rev() {
            let j = (next() % (i as u64 + 1)) as usize;
            data.swap(i, j);
        }
        for (input, i) in &data {
            map.put(input.clone(), metadata(*i));
        }
        assert_eq!(map.size_for_debugging(), data.len());
        for (input, i) in &data {
            assert_eq!(
                map.get_input_metadata_checked(input).cloned(),
                Some(metadata(*i))
            );
        }
    }
}
