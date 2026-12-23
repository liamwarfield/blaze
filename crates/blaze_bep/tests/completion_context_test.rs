//! Port of `src/test/java/com/google/devtools/build/lib/actions/CompletionContextTest.java`.
//!
//! fileset_noExpansion and fileset_withExpansion are not ported: filesets are dead at the pin
//! (root's ruling, 2026-12-04: only Google's unreleased fileset rule creates them;
//! `completion_context.rs` checks that no artifact is a fileset; `dead at the pin` in
//! docs/not-ported.md, row of 2026-12-22, 21:58).

use std::any::Any;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use blaze_actions::actions::action_lookup::ActionLookupKey;
use blaze_actions::{
    ActionLookupData, ActionLookupKeyRef, Artifact, ArtifactRoot, RootType, SpecialArtifactType,
};
use blaze_bep::events::completion_context::{
    ArtifactReceiver, CompletionContext, ImportantInputMap,
};
use blaze_cmdline::Label;
use blaze_exec::actions::file_artifact_value::FileArtifactValue;
use blaze_vfs::{DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem};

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
        Some(Label::parse_canonical("//null/action:owner").unwrap())
    }
    fn get_configuration_checksum(&self) -> Option<String> {
        None
    }
    fn function_name(&self) -> &'static str {
        "NULL_ARTIFACT_OWNER"
    }
    fn key_equals(&self, other: &dyn ActionLookupKey) -> bool {
        other.as_any().is::<NullArtifactOwner>()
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

/// The fields of the Java test class: `DUMMY_METADATA`, `inputMap` and `outputRoot`.
struct Fixture {
    input_map: ImportantInputMap,
    output_root: ArtifactRoot,
}

// Java: src/test/java/com/google/devtools/build/lib/actions/CompletionContextTest.java:42 CompletionContextTest.DUMMY_METADATA
fn dummy_metadata() -> FileArtifactValue {
    FileArtifactValue::create_for_remote_file(Vec::new(), 0, 0)
}

impl Fixture {
    fn new() -> Fixture {
        let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        Fixture {
            input_map: ImportantInputMap::new(),
            output_root: ArtifactRoot::as_derived_root(
                &fs.get_path("/execroot"),
                RootType::OUTPUT,
                &["out"],
            ),
        }
    }

    /// `ActionsTestUtil.createArtifact(outputRoot, path)`: a derived artifact.
    fn create_artifact(&self, path: &str) -> Artifact {
        Artifact::create_derived_artifact(
            self.output_root.clone(),
            self.output_root.get_exec_path().get_relative_str(path),
            ActionLookupKeyRef::new(NullArtifactOwner),
        )
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/CompletionContextTest.java:137 CompletionContextTest.createTreeArtifact
    fn create_tree_artifact(&self, root_relative_path: &str) -> Artifact {
        // ActionsTestUtil.createTreeArtifactWithGeneratingAction: NULL_ARTIFACT_OWNER, then
        // NULL_ACTION_LOOKUP_DATA (index 0) as the generating action.
        let tree = Artifact::create_special_artifact(
            self.output_root.clone(),
            self.output_root
                .get_exec_path()
                .get_relative_str(root_relative_path),
            ActionLookupKeyRef::new(NullArtifactOwner),
            SpecialArtifactType::TREE,
        );
        tree.set_generating_action_key(ActionLookupData::create(
            ActionLookupKeyRef::new(NullArtifactOwner),
            0,
        ));
        tree
    }

    // Java: src/test/java/com/google/devtools/build/lib/actions/CompletionContextTest.java:154 CompletionContextTest.createCompletionContext
    fn create_completion_context(&self, expand_filesets: bool) -> CompletionContext {
        CompletionContext::new(self.input_map.clone(), expand_filesets)
    }
}

/// The receiver of `visit`: collects the visited artifacts; a fileset mapping is an error.
struct Visited(Vec<Artifact>);

impl ArtifactReceiver for Visited {
    fn accept(&mut self, artifact: &Artifact, _metadata: &FileArtifactValue) {
        self.0.push(artifact.clone());
    }
    fn accept_fileset_mapping(&mut self, fileset: &Artifact) {
        panic!("AssertionError: {fileset}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/actions/CompletionContextTest.java:119 CompletionContextTest.visit
fn visit(ctx: &CompletionContext, artifact: &Artifact) -> Vec<Artifact> {
    let mut visited = Visited(Vec::new());
    ctx.visit_artifacts([artifact], &mut visited);
    visited.0
}

// Java: src/test/java/com/google/devtools/build/lib/actions/CompletionContextTest.java:54 CompletionContextTest.regularArtifact
#[test]
fn regular_artifact() {
    let mut f = Fixture::new();
    let file = f.create_artifact("file");
    f.input_map.put(file.clone(), dummy_metadata());
    let ctx = f.create_completion_context(true);

    assert_eq!(visit(&ctx, &file), vec![file]);
}

// Java: src/test/java/com/google/devtools/build/lib/actions/CompletionContextTest.java:63 CompletionContextTest.treeArtifact_present
#[test]
fn tree_artifact_present() {
    let mut f = Fixture::new();
    let tree = f.create_tree_artifact("tree");
    let tree_file1 = Artifact::create_tree_output_str(&tree, "file1");
    let tree_file2 = Artifact::create_tree_output_str(&tree, "file2");
    // `TreeArtifactValue.newBuilder(tree).putChild(...)...build()` and
    // `inputMap.putTreeArtifact(tree, treeValue)`: the children sorted (file1 before file2); the
    // tree's own metadata is not read by visitArtifacts.
    f.input_map.put_tree_artifact(
        tree.clone(),
        dummy_metadata(),
        vec![
            (tree_file1.clone(), dummy_metadata()),
            (tree_file2.clone(), dummy_metadata()),
        ],
    );
    let ctx = f.create_completion_context(true);

    assert_eq!(visit(&ctx, &tree), vec![tree_file1, tree_file2]);
}
