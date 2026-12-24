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
use blaze_actions::actions::artifact_path_resolver::{
    self, ArtifactPathResolver, ArtifactPathResolverInput,
};
use blaze_actions::{
    ActionLookupData, ActionLookupKeyRef, Artifact, ArtifactRoot, RootType, SpecialArtifactType,
};
use blaze_bep::buildeventstream::{
    ArtifactGroupNamer, ArtifactGroupNode, BuildEvent, BuildEventContext, PathConverter,
};
use blaze_bep::events::completion_context::{ArtifactReceiver, CompletionContext};
use blaze_bep::events::target_complete_event::{
    ArtifactsInOutputGroup, CompletedTargetData, TargetCompleteEvent,
};
use blaze_bep::runtime::{ArtifactSet, NamedArtifactGroup};
use blaze_cmdline::Label;
use blaze_collect::nestedset::{NestedSetBuilder, Order};
use blaze_exec::actions::action_adapters::artifact_input;
use blaze_exec::actions::file_artifact_value::FileArtifactValue;
use blaze_exec::actions::{ActionInputMap, TreeArtifactValue};
use blaze_optdefs::misc::build_event_protocol_options::BuildEventProtocolOptions;
use blaze_protos::build_event_stream::build_event::Payload;
use blaze_protos::build_event_stream::build_event_id::NamedSetOfFilesId;
use blaze_protos::build_event_stream::{self as bes};
use blaze_vfs::{DigestHashFunction, FileSystemExt, FileSystemRef, InMemoryFileSystem, Path, Root};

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
    fs: FileSystemRef,
    input_map: ActionInputMap,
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
            input_map: ActionInputMap::new(),
            output_root: ArtifactRoot::as_derived_root(
                &fs.get_path("/execroot"),
                RootType::OUTPUT,
                &["out"],
            ),
            fs,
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
        CompletionContext::with_path_resolver(
            Arc::new(artifact_path_resolver::IDENTITY.clone()),
            self.input_map.clone(),
            expand_filesets,
        )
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
    f.input_map.put(artifact_input(&file), dummy_metadata());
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
        artifact_input(&tree),
        Arc::new(TreeArtifactValue::build(
            vec![
                (artifact_input(&tree_file1), dummy_metadata()),
                (artifact_input(&tree_file2), dummy_metadata()),
            ],
            None,
            None,
        )),
    );
    let ctx = f.create_completion_context(true);

    assert_eq!(visit(&ctx, &tree), vec![tree_file1, tree_file2]);
}

// ---------------------------------------------------------------------------------------------
// Not from JUnit: no Java test gives CompletionContext a resolver other than IDENTITY. The
// expected paths come from the resolver's contract (ArtifactPathResolver.toPath,
// ArtifactPathResolver.java:33, read through CompletionContext.pathResolver(), :63), not from the
// oracle.
// ---------------------------------------------------------------------------------------------

/// A resolver that moves every input under `/elsewhere`, so a path read through it differs from
/// `Artifact.getPath()`.
#[derive(Debug)]
struct ElsewhereResolver {
    fs: FileSystemRef,
}

impl ArtifactPathResolver for ElsewhereResolver {
    fn to_path(&self, action_input: &dyn ArtifactPathResolverInput) -> Path {
        self.fs
            .get_path("/elsewhere")
            .get_relative(action_input.exec_path())
    }

    fn convert_path(&self, path: &Path) -> Path {
        panic!("the readers do not convert paths: {path}")
    }

    fn transform_root(&self, root: &Root) -> Root {
        panic!("the readers do not transform roots: {root}")
    }
}

/// `Path.toString()` as the URI.
struct PathToString;

impl PathConverter for PathToString {
    fn apply(&self, path: &Path) -> Option<String> {
        Some(path.get_path_string().to_string())
    }
}

/// Names every set "0".
struct NameZero;

impl ArtifactGroupNamer for NameZero {
    fn apply(&self, _node: &ArtifactGroupNode) -> Option<NamedSetOfFilesId> {
        Some(NamedSetOfFilesId {
            id: "0".to_string(),
        })
    }
}

struct Converters {
    options: BuildEventProtocolOptions,
}

impl BuildEventContext for Converters {
    fn path_converter(&self) -> &dyn PathConverter {
        &PathToString
    }

    fn artifact_group_namer(&self) -> &dyn ArtifactGroupNamer {
        &NameZero
    }

    fn get_options(&self) -> &BuildEventProtocolOptions {
        &self.options
    }
}

fn uri(file: &bes::File) -> &str {
    match &file.file {
        Some(bes::file::File::Uri(u)) => u,
        other => panic!("not a URI: {other:?}"),
    }
}

/// The three readers of `CompletionContext.pathResolver()` (CompletionContext.java:63) go through
/// the context's resolver: `TargetCompleteEvent.addFilesDirectlyToProtoField`
/// (TargetCompleteEvent.java:313), `TargetCompleteEvent.referencedLocalFiles` (:407) and
/// `NamedArtifactGroup` (NamedArtifactGroup.java:79, :106).
#[test]
fn blaze_only_readers_resolve_through_the_path_resolver() {
    let mut f = Fixture::new();
    let file = f.create_artifact("file");
    f.input_map.put(artifact_input(&file), dummy_metadata());
    let ctx = Arc::new(CompletionContext::with_path_resolver(
        Arc::new(ElsewhereResolver { fs: f.fs.clone() }),
        f.input_map.clone(),
        false,
    ));
    let moved = "/elsewhere/out/file";
    assert_ne!(file.get_path().get_path_string(), moved);

    let mut builder = NestedSetBuilder::new_builder(Order::STABLE_ORDER);
    builder.add(file.clone());
    let set = builder.build();
    let mut options = BuildEventProtocolOptions::default();
    options.legacy_important_outputs = true;
    let converters = Converters { options };

    let mut outputs = indexmap::IndexMap::new();
    outputs.insert(
        "default".to_string(),
        ArtifactsInOutputGroup::new(set.clone(), true, false),
    );
    #[allow(deprecated)]
    let data = CompletedTargetData {
        label: Label::parse_canonical("//pkg:target").unwrap(),
        original_label: Label::parse_canonical("//pkg:target").unwrap(),
        configuration_checksum: None,
        configuration_event: None,
        rule_tags: Vec::new(),
        test_runs: 1,
        test_shards: 0,
        test_timeout_seconds: None,
    };
    let event = TargetCompleteEvent::successful_build(data, ctx.clone(), outputs, false);
    let local: Vec<String> = event
        .referenced_local_files()
        .iter()
        .map(|l| l.path.get_path_string().to_string())
        .collect();
    assert_eq!(local, vec![moved.to_string()]);
    let Some(Payload::Completed(completed)) = event.as_stream_proto(&converters).unwrap().payload
    else {
        panic!("not a TargetComplete payload");
    };
    // `important_output` is deprecated in the proto, and is what addFilesDirectlyToProtoField
    // fills under --legacy_important_outputs (TargetCompleteEvent.java:313).
    #[allow(deprecated)]
    let important: Vec<&str> = completed.important_output.iter().map(uri).collect();
    assert_eq!(important, vec![moved]);

    // The group holds an expanded set, as BuildEventStreamer.maybeReportArtifactSet
    // (BuildEventStreamer.java:488) builds it with expandSet (NamedArtifactGroup.java:136).
    let expanded = NamedArtifactGroup::expand_set(&ctx, &ArtifactSet::Artifacts(set));
    let group = NamedArtifactGroup::new("0".to_string(), ctx, expanded);
    let local: Vec<String> = group
        .referenced_local_files()
        .iter()
        .map(|l| l.path.get_path_string().to_string())
        .collect();
    assert_eq!(local, vec![moved.to_string()]);
    let Some(Payload::NamedSetOfFiles(named)) = group.as_stream_proto(&converters).unwrap().payload
    else {
        panic!("not a NamedSetOfFiles payload");
    };
    let files: Vec<&str> = named.files.iter().map(uri).collect();
    assert_eq!(files, vec![moved]);
}
