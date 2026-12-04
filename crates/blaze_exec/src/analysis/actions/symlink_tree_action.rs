//! Execution of `lib/analysis/actions/SymlinkTreeAction.java`, and
//! `lib/analysis/actions/SymlinkTreeActionContext.java`.

use blaze_actions::analysis::actions::symlink_tree_action::SymlinkTreeAction;

use crate::actions::{ActionExecutionException, ActionResult, ExecutableAction};
use crate::exec::action_execution_context::ActionExecutionContext;

/// Action context for symlink tree actions (an action that creates a tree of symlinks).
///
/// Register as `Arc<dyn SymlinkTreeActionContext>` (see [`super::default_action_contexts`]).
// Java: com/google/devtools/build/lib/analysis/actions/SymlinkTreeActionContext.java:22 SymlinkTreeActionContext
pub trait SymlinkTreeActionContext: Send + Sync {
    /// Creates the symlink tree.
    // Java: com/google/devtools/build/lib/analysis/actions/SymlinkTreeActionContext.java:25 SymlinkTreeActionContext.createSymlinks
    fn create_symlinks(
        &self,
        action: &SymlinkTreeAction,
        action_execution_context: &dyn ActionExecutionContext,
    ) -> Result<(), ActionExecutionException>;
}

impl ExecutableAction for SymlinkTreeAction {
    // Java: com/google/devtools/build/lib/analysis/actions/SymlinkTreeAction.java:237 SymlinkTreeAction.execute
    fn execute(
        &self,
        ctx: &dyn ActionExecutionContext,
    ) -> Result<ActionResult, ActionExecutionException> {
        super::get_required_context::<dyn SymlinkTreeActionContext>(
            ctx,
            "SymlinkTreeActionContext",
        )
        .create_symlinks(self, ctx)?;
        // PORT: Java then forwards the Fileset metadata when the primary output isFileset()
        // (ctx.setRichArtifactData(FilesetOutputTree.forward(...))): dead at the pin
        // (decisions.md 2026-12-04 01:36, fileset sites): a fileset artifact comes only from
        // RuleContext.java:668 for an output of kind FILESET, which only
        // RuleClass.Builder.setOutputFileKind sets, and nothing in the source at the pin
        // calls it (packages/OutputFile.java:123: "only supported for a non-open-sourced
        // fileset rule").
        Ok(ActionResult::empty())
    }
}
