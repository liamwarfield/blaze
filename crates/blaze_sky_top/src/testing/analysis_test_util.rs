//! The workspace status action and its factory of `AnalysisTestUtil`, which the analysis test
//! cases give their executor.
//!
//! blaze_buildtool_testing holds a second port of the same Java classes
//! (`crates/blaze_buildtool_testing/src/build_info.rs:24-160`), for the build integration test
//! cases, which execute it. This one cannot execute the action: `execute` builds its failure
//! detail with `CrashFailureDetails` (blaze_runtime), and blaze_runtime depends on this crate.

use std::any::Any;
use std::collections::BTreeMap;
use std::sync::Arc;

use blaze_actions::Artifact;
use blaze_actions::actions::action::{
    AbstractAction, Action, ComputeKeyError, InputMetadataProvider,
};
use blaze_actions::actions::action_key_context::ActionKeyContext;
use blaze_actions::analysis::workspace_status_action::{
    WorkspaceStatusAction, WorkspaceStatusActionEnvironment, WorkspaceStatusActionFactory,
    new_workspace_status_action, system_action_owner,
};
use blaze_collect::{NestedSetBuilder, Order};
use blaze_util::Fingerprint;

/// A dummy `WorkspaceStatusAction`.
///
/// PORT: `execute` (AnalysisTestUtil.java:240, writing the two files empty) is not here (see
/// the module documentation): the analysis test cases never execute an action.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:225 AnalysisTestUtil.DummyWorkspaceStatusAction
pub struct DummyWorkspaceStatusAction {
    base: AbstractAction,
    stable_status: Artifact,
    volatile_status: Artifact,
}

impl DummyWorkspaceStatusAction {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:229 DummyWorkspaceStatusAction.<init>
    pub fn new(stable_status: Artifact, volatile_status: Artifact) -> DummyWorkspaceStatusAction {
        DummyWorkspaceStatusAction {
            // super(SYSTEM_ACTION_OWNER, emptySet(STABLE_ORDER), {stableStatus, volatileStatus},
            // "workspace status")
            base: new_workspace_status_action(
                system_action_owner(),
                NestedSetBuilder::empty_set(Order::STABLE_ORDER),
                vec![stable_status.clone(), volatile_status.clone()],
            ),
            stable_status,
            volatile_status,
        }
    }
}

impl std::fmt::Debug for DummyWorkspaceStatusAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DummyWorkspaceStatusAction")
    }
}

impl Action for DummyWorkspaceStatusAction {
    fn java_class_name(&self) -> &'static str {
        "com.google.devtools.build.lib.analysis.util.AnalysisTestUtil$DummyWorkspaceStatusAction"
    }

    fn abstract_action(&self) -> &AbstractAction {
        &self.base
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:265 DummyWorkspaceStatusAction.getMnemonic
    fn get_mnemonic(&self) -> String {
        "DummyBuildInfoAction".to_owned()
    }

    /// The superclass's key: nothing is added.
    // Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:197 WorkspaceStatusAction.computeKey
    fn compute_key(
        &self,
        _action_key_context: &ActionKeyContext,
        _input_metadata_provider: Option<&dyn InputMetadataProvider>,
        _fp: &mut Fingerprint,
    ) -> Result<(), ComputeKeyError> {
        Ok(())
    }

    /// False: some test assertions need this action to be cached.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:255 DummyWorkspaceStatusAction.executeUnconditionally
    fn execute_unconditionally(&self) -> bool {
        false
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:260 DummyWorkspaceStatusAction.isVolatile
    fn is_volatile(&self) -> bool {
        false
    }
}

impl WorkspaceStatusAction for DummyWorkspaceStatusAction {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:270 DummyWorkspaceStatusAction.getVolatileStatus
    fn get_volatile_status(&self) -> Artifact {
        self.volatile_status.clone()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:275 DummyWorkspaceStatusAction.getStableStatus
    fn get_stable_status(&self) -> Artifact {
        self.stable_status.clone()
    }

    fn get_workspace_status_description(&self) -> &str {
        "workspace status"
    }
}

/// A workspace status action factory that reads nothing from the environment.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:300 AnalysisTestUtil.DummyWorkspaceStatusActionFactory
pub struct DummyWorkspaceStatusActionFactory;

impl WorkspaceStatusActionFactory for DummyWorkspaceStatusActionFactory {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:304 DummyWorkspaceStatusActionFactory.createWorkspaceStatusAction
    fn create_workspace_status_action(
        &self,
        env: &dyn WorkspaceStatusActionEnvironment,
    ) -> Arc<dyn WorkspaceStatusAction> {
        let stable_status = env.create_stable_artifact("build-info.txt");
        let volatile_status = env.create_volatile_artifact("build-changelist.txt");
        Arc::new(DummyWorkspaceStatusAction::new(
            stable_status,
            volatile_status,
        ))
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:312 DummyWorkspaceStatusActionFactory.createDummyWorkspaceStatus
    fn create_dummy_workspace_status(&self) -> BTreeMap<String, String> {
        BTreeMap::new()
    }
}

/// An analysis environment that keeps every action registered through it and passes every call
/// on to the environment it wraps.
///
/// PORT: Java's `AnalysisEnvironment` is an interface; Blaze's is `CachingAnalysisEnvironment`
/// (`blaze_analysis::rule::AnalysisEnvironment` is an alias of it), so this wrapper is a struct
/// with the same methods, not a second implementation of a trait. Java's `getSkyframeEnv()`
/// returns null here; Blaze's stand-in for it (`get_already_loaded_package`) is not offered, so a
/// caller cannot reach it through this wrapper, as a Java caller would fail on the null.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:92 AnalysisTestUtil.CollectingAnalysisEnvironment
pub struct CollectingAnalysisEnvironment {
    actions: parking_lot::Mutex<Vec<blaze_actions::ActionRef>>,
    original: Arc<blaze_analysis::rule::AnalysisEnvironment>,
}

impl CollectingAnalysisEnvironment {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:96 CollectingAnalysisEnvironment.<init>
    pub fn new(
        original: Arc<blaze_analysis::rule::AnalysisEnvironment>,
    ) -> CollectingAnalysisEnvironment {
        CollectingAnalysisEnvironment {
            actions: parking_lot::Mutex::new(Vec::new()),
            original,
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:100 CollectingAnalysisEnvironment.clear
    pub fn clear(&self) {
        self.actions.lock().clear();
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:105 CollectingAnalysisEnvironment.registerAction
    pub fn register_action(&self, action: blaze_actions::ActionRef) {
        self.actions.lock().push(action.clone());
        self.original.register_action(action);
    }

    /// Calls `MutableActionGraph.registerAction` for all collected actions.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:111 CollectingAnalysisEnvironment.registerWith
    pub fn register_with(
        &self,
        action_graph: &mut crate::artifact_conflict_finder::MapBasedActionGraph<'_>,
    ) {
        for action in self.actions.lock().iter() {
            match action_graph.register_action(action) {
                Ok(()) => {}
                Err(crate::artifact_conflict_finder::RegisterActionError::ActionConflict(e)) => {
                    // throw new ActionsTestUtil.UncheckedActionConflictException(e)
                    panic!("UncheckedActionConflictException: {e}")
                }
                Err(crate::artifact_conflict_finder::RegisterActionError::Interrupted) => {
                    panic!("InterruptedException")
                }
            }
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:122 CollectingAnalysisEnvironment.getEventHandler
    pub fn get_event_handler(&self) -> &Arc<blaze_events::StoredEventHandler> {
        self.original.get_event_handler()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:127 CollectingAnalysisEnvironment.hasErrors
    pub fn has_errors(&self) -> bool {
        self.original.has_errors()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:132 CollectingAnalysisEnvironment.getDerivedArtifact
    pub fn get_derived_artifact(
        &self,
        root_relative_path: &blaze_vfs::PathFragment,
        root: &blaze_actions::ArtifactRoot,
    ) -> Artifact {
        self.original.get_derived_artifact(root_relative_path, root)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:138 CollectingAnalysisEnvironment.getConstantMetadataArtifact
    pub fn get_constant_metadata_artifact(
        &self,
        root_relative_path: &blaze_vfs::PathFragment,
        root: &blaze_actions::ArtifactRoot,
    ) -> Artifact {
        self.original
            .get_constant_metadata_artifact(root_relative_path, root)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:143 CollectingAnalysisEnvironment.getRunfilesArtifact
    pub fn get_runfiles_artifact(
        &self,
        root_relative_path: &blaze_vfs::PathFragment,
        root: &blaze_actions::ArtifactRoot,
    ) -> Artifact {
        self.original
            .get_runfiles_artifact(root_relative_path, root)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:148 CollectingAnalysisEnvironment.getTreeArtifact
    pub fn get_tree_artifact(
        &self,
        root_relative_path: &blaze_vfs::PathFragment,
        root: &blaze_actions::ArtifactRoot,
    ) -> Artifact {
        self.original.get_tree_artifact(root_relative_path, root)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:153 CollectingAnalysisEnvironment.getSymlinkArtifact
    pub fn get_symlink_artifact(
        &self,
        root_relative_path: &blaze_vfs::PathFragment,
        root: &blaze_actions::ArtifactRoot,
    ) -> Artifact {
        self.original.get_symlink_artifact(root_relative_path, root)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:158 CollectingAnalysisEnvironment.getFilesetArtifact
    pub fn get_fileset_artifact(
        &self,
        root_relative_path: &blaze_vfs::PathFragment,
        root: &blaze_actions::ArtifactRoot,
    ) -> Artifact {
        self.original.get_fileset_artifact(root_relative_path, root)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:163 CollectingAnalysisEnvironment.getLocalGeneratingAction
    pub fn get_local_generating_action(
        &self,
        artifact: &Artifact,
    ) -> Option<blaze_actions::ActionRef> {
        self.original.get_local_generating_action(artifact)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:168 CollectingAnalysisEnvironment.getRegisteredActions
    pub fn get_registered_actions(&self) -> Vec<blaze_actions::ActionRef> {
        self.original.get_registered_actions()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:178 CollectingAnalysisEnvironment.getStarlarkSemantics
    pub fn get_starlark_semantics(&self) -> &Arc<blaze_starlark::StarlarkSemantics> {
        self.original.get_starlark_semantics()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:183 CollectingAnalysisEnvironment.getStarlarkDefinedBuiltins
    pub fn get_starlark_defined_builtins(
        &self,
    ) -> &indexmap::IndexMap<String, starlark::values::OwnedFrozenValue> {
        self.original.get_starlark_defined_builtins()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:188 CollectingAnalysisEnvironment.getStableWorkspaceStatusArtifact
    pub fn get_stable_workspace_status_artifact(
        &self,
    ) -> Result<Artifact, blaze_analysis::rule::analysis_environment::MissingDepException> {
        self.original.get_stable_workspace_status_artifact()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:193 CollectingAnalysisEnvironment.getVolatileWorkspaceStatusArtifact
    pub fn get_volatile_workspace_status_artifact(
        &self,
    ) -> Result<Artifact, blaze_analysis::rule::analysis_environment::MissingDepException> {
        self.original.get_volatile_workspace_status_artifact()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:198 CollectingAnalysisEnvironment.getOwner
    pub fn get_owner(&self) -> &blaze_actions::ActionLookupKeyRef {
        self.original.get_owner()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:203 CollectingAnalysisEnvironment.getOrphanArtifacts
    pub fn get_orphan_artifacts(&self) -> indexmap::IndexSet<Artifact> {
        self.original.get_orphan_artifacts()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:208 CollectingAnalysisEnvironment.getTreeArtifactsConflictingWithFiles
    pub fn get_tree_artifacts_conflicting_with_files(&self) -> indexmap::IndexSet<Artifact> {
        self.original.get_tree_artifacts_conflicting_with_files()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:213 CollectingAnalysisEnvironment.getActionKeyContext
    pub fn get_action_key_context(&self) -> &Arc<ActionKeyContext> {
        self.original.get_action_key_context()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:218 CollectingAnalysisEnvironment.getMainRepoMapping
    pub fn get_main_repo_mapping(
        &self,
    ) -> Result<
        &blaze_cmdline::RepositoryMapping,
        blaze_analysis::rule::analysis_environment::MissingDepException,
    > {
        self.original.get_main_repo_mapping()
    }
}
