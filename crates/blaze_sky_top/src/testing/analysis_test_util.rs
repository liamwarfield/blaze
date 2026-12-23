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
