//! Execution of `lib/analysis/actions/SymlinkTreeAction.java`, and
//! `lib/analysis/actions/SymlinkTreeActionContext.java`.

use blaze_actions::actions::action::Action;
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
        // Java: com/google/devtools/build/lib/analysis/actions/SymlinkTreeAction.java:242 SymlinkTreeAction.execute (getPrimaryOutput().isFileset(): FilesetOutputTree.forward)
        // PORT: skipped (dead-at-pin): grep -rn setOutputFileKind src/main/java at the pin finds only
        // its declaration, RuleClass.java:1517 (javadoc: it exists only for the non-open-sourced
        // fileset rule); no rule class gives an output the FILESET kind, so RuleContext.java:668
        // never creates a fileset artifact.
        if self.get_primary_output().is_fileset() {
            unreachable!(
                "fileset output {}: no rule class at the pin sets the FILESET output kind \
                 (RuleClass.java:1517 RuleClass.Builder.setOutputFileKind)",
                self.get_primary_output()
            );
        }
        Ok(ActionResult::empty())
    }
}
