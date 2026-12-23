//! The one method of Java's `ArtifactFactoryTest`
//! (src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java) that needs an
//! action graph: `MapBasedActionGraph` and `ActionConflictException` live in this crate and
//! blaze_analysis, above blaze_actions, where the rest of the class is ported
//! (crates/blaze_actions/tests/artifact_factory_test.rs). Root's grant, 2026-12-22 19:18.

use std::sync::Arc;

use blaze_actions::actions::action_lookup::ActionLookupData;
use blaze_actions::actions::artifact_factory::ArtifactFactory;
use blaze_actions::{
    ActionKeyContext, ActionLookupKeyRef, ActionRef, Artifact, ArtifactRoot, RootType,
};
use blaze_vfs::{DigestHashFunction, FileSystemRef, InMemoryFileSystem, Path, PathFragment};

use crate::artifact_conflict_finder::{MapBasedActionGraph, RegisterActionError};
use crate::testing::actions_test_util::{
    NullAction, NullArtifactOwner, null_action_owner, null_artifact_owner,
};

/// `ActionsTestUtil.NULL_ACTION_LOOKUP_DATA`.
// Java: src/test/java/com/google/devtools/build/lib/actions/util/ActionsTestUtil.java:437 ActionsTestUtil.NULL_ACTION_LOOKUP_DATA
fn null_action_lookup_data() -> ActionLookupData {
    ActionLookupData::create(ActionLookupKeyRef::new(NullArtifactOwner), 0)
}

/// The parts of `createFiles` (`@Before`) this method reads: the exec root, `outRoot`,
/// `fooRelative`, `barRelative` and the factory. The package roots of `setupRoots` play no part
/// in derived artifacts.
// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:73 ArtifactFactoryTest.createFiles
struct Fixture {
    out_root: ArtifactRoot,
    foo_relative: PathFragment,
    bar_relative: PathFragment,
    artifact_factory: ArtifactFactory,
}

fn scratch_dir(fs: &FileSystemRef, path: &str) -> Path {
    let p = Path::create(PathFragment::create(path), fs);
    p.create_directory_and_parents().expect("scratch.dir");
    p
}

impl Fixture {
    fn new() -> Fixture {
        let fs: FileSystemRef = Arc::new(InMemoryFileSystem::new(DigestHashFunction::Sha256));
        let exec_root = scratch_dir(&fs, "/output/workspace");
        let out_root =
            ArtifactRoot::as_derived_root(&exec_root, RootType::OUTPUT, &["out-root", "x", "bin"]);
        let foo_relative =
            PathFragment::create("foo").get_relative(&PathFragment::create("foosource.txt"));
        let bar_relative =
            PathFragment::create("foo/bar").get_relative(&PathFragment::create("barsource.txt"));
        let artifact_factory =
            ArtifactFactory::new(exec_root.get_parent_directory().unwrap(), "bazel-out");
        Fixture {
            out_root,
            foo_relative,
            bar_relative,
            artifact_factory,
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/actions/ArtifactFactoryTest.java:249 ArtifactFactoryTest.testSetGeneratingActionIdempotenceNewActionGraph
#[test]
fn test_set_generating_action_idempotence_new_action_graph() {
    let f = Fixture::new();
    let a = f.artifact_factory.get_derived_artifact(
        &f.foo_relative,
        &f.out_root,
        null_artifact_owner(),
    );
    let b = f.artifact_factory.get_derived_artifact(
        &f.bar_relative,
        &f.out_root,
        null_artifact_owner(),
    );
    a.set_generating_action_key(null_action_lookup_data());
    b.set_generating_action_key(null_action_lookup_data());
    let action_key_context = ActionKeyContext::new();
    let mut action_graph = MapBasedActionGraph::new(&action_key_context);
    let original_action: ActionRef = Arc::new(NullAction::with_owner_and_outputs(
        null_action_owner(),
        vec![a.clone()],
    ));
    action_graph
        .register_action(&original_action)
        .expect("the first registration");

    // Creating a second Action referring to the Artifact should create a conflict.
    let action: ActionRef = Arc::new(NullAction::with_owner_and_outputs(
        null_action_owner(),
        vec![a.clone(), b.clone()],
    ));
    let e = match action_graph.register_action(&action) {
        Err(RegisterActionError::ActionConflict(e)) => e,
        Err(RegisterActionError::Interrupted) => panic!("InterruptedException"),
        Ok(()) => panic!("expected ActionConflictException"),
    };
    assert!(Artifact::ptr_eq(e.get_artifact(), &a));
    assert!(Arc::ptr_eq(
        action_graph
            .get_generating_action(&a)
            .expect("a generating action"),
        &original_action
    ));
}
