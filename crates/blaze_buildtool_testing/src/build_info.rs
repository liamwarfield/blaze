//! The build info module of `BuildIntegrationTestCase` (`getBuildInfoModule`) and the dummy
//! workspace status action of `AnalysisTestUtil`.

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
use blaze_exec::actions::{ActionExecutionException, ActionResult, ExecutableAction};
use blaze_exec::exec::action_execution_context::ActionExecutionContext;
use blaze_runtime::module::{BlazeModule, OptionsSupplier};
use blaze_util::Fingerprint;

/// A workspace status action that writes two empty files.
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

    // Java: com/google/devtools/build/lib/analysis/WorkspaceStatusAction.java:197 WorkspaceStatusAction.computeKey
    fn compute_key(
        &self,
        _action_key_context: &ActionKeyContext,
        _input_metadata_provider: Option<&dyn InputMetadataProvider>,
        _fp: &mut Fingerprint,
    ) -> Result<(), ComputeKeyError> {
        Ok(())
    }

    /// Some test assertions rely on this action being cached.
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

impl ExecutableAction for DummyWorkspaceStatusAction {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/AnalysisTestUtil.java:240 DummyWorkspaceStatusAction.execute
    fn execute(
        &self,
        ctx: &dyn ActionExecutionContext,
    ) -> Result<ActionResult, ActionExecutionException> {
        for artifact in [&self.stable_status, &self.volatile_status] {
            let path = blaze_exec::analysis::actions::get_input_path(ctx, artifact);
            if let Err(e) =
                blaze_exec::analysis::actions::file_system_utils::write_content(&path, &[])
            {
                // new ActionExecutionException(e, this, true,
                //     CrashFailureDetails.detailedExitCodeForThrowable(e)): the crash failure
                // detail of the IOException (its class is the native layer's, its message
                // `getMessage()`; a native IOException has no cause).
                // Java: com/google/devtools/build/lib/util/CrashFailureDetails.java:67 CrashFailureDetails.detailedExitCodeForThrowable
                let failure_detail = blaze_runtime::bugreport::CrashFailureDetails::for_throwable(
                    &blaze_vfs::java_exception_class::vfs_exception_to_string(&e),
                );
                return Err(ActionExecutionException::with_cause(
                    e.to_string(),
                    &e,
                    Some(self),
                    true,
                    failure_detail,
                ));
            }
        }
        Ok(ActionResult::empty())
    }
}

/// A workspace status action factory that does not do any interaction with the environment.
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

/// `getBuildInfoModule()`: sets the dummy workspace status action factory.
///
/// PORT: Java also registers a `DummyWorkspaceStatusActionContext` (which supports no
/// operation) for `WorkspaceStatusAction.Context`; the dummy action does not read the context,
/// and Bazel's context stays registered by the runtime's modules.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:552 BuildIntegrationTestCase.getBuildInfoModule
pub struct BuildInfoModule;

impl OptionsSupplier for BuildInfoModule {}

impl BlazeModule for BuildInfoModule {
    fn name(&self) -> &'static str {
        "BuildInfoModule"
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:555 BuildIntegrationTestCase.getBuildInfoModule.workspaceInit
    fn workspace_init(
        &self,
        _directories: &blaze_runtime::directories::BlazeDirectories,
        builder: &mut blaze_runtime::workspace::WorkspaceBuilder,
    ) {
        blaze_exec::actions::register_executable_action::<DummyWorkspaceStatusAction>();
        builder.set_workspace_status_action_factory(Arc::new(DummyWorkspaceStatusActionFactory));
    }
}
