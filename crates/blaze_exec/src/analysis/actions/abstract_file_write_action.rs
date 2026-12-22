//! Execution of `lib/analysis/actions/AbstractFileWriteAction.java` and of its subclasses'
//! `newDeterministicWriter(ActionExecutionContext)`: `FileWriteAction`, `BinaryFileWriteAction`,
//! `ParameterFileWriteAction`, `LazyWritePathsFileAction`, `LazyWriteNestedSetOfTupleAction`,
//! `SourceManifestAction` and `RepoMappingManifestAction`.

use blaze_actions::analysis::actions::abstract_file_write_action::{
    AbstractFileWriteAction, DeterministicWriter, FileWriteExecutionContext,
    NewDeterministicWriterError,
};
use blaze_actions::analysis::actions::binary_file_write_action::BinaryFileWriteAction;
use blaze_actions::analysis::actions::file_write_action::FileWriteAction;
use blaze_actions::analysis::actions::lazy_write_nested_set_of_tuple_action::LazyWriteNestedSetOfTupleAction;
use blaze_actions::analysis::actions::lazy_write_paths_file_action::LazyWritePathsFileAction;
use blaze_actions::analysis::actions::parameter_file_write_action::ParameterFileWriteAction;
use blaze_actions::analysis::repo_mapping_manifest_action::RepoMappingManifestAction;
use blaze_actions::analysis::source_manifest_action::{
    INVALID_RUNFILES_TREE_MESSAGE, SourceManifestAction,
};
use blaze_protos::failure_details::{self, failure_detail::Category};
use blaze_util::profiler::{Profiler, ProfilerTask};

use super::failure_detail;
use super::file_write_action_context::FileWriteActionContext;
use crate::actions::{
    ActionExecutionException, ActionResult, ExecException, ExecutableAction, UserExecException,
};
use crate::exec::action_execution_context::ActionExecutionContext;

/// The execution context as the file write actions' writers read it
/// ([`FileWriteExecutionContext`]): `getInputMetadataProvider()` and `getEventHandler()` of an
/// [`ActionExecutionContext`].
pub struct FileWriteContext<'a> {
    ctx: &'a dyn ActionExecutionContext,
    input_metadata_provider: super::KeyMetadataAdapter<'a>,
}

impl<'a> FileWriteContext<'a> {
    pub fn new(ctx: &'a dyn ActionExecutionContext) -> Self {
        FileWriteContext {
            ctx,
            input_metadata_provider: super::KeyMetadataAdapter(ctx.get_input_metadata_provider()),
        }
    }
}

impl FileWriteExecutionContext for FileWriteContext<'_> {
    // Java: com/google/devtools/build/lib/actions/ActionExecutionContext.java:354 ActionExecutionContext.getInputMetadataProvider
    fn get_input_metadata_provider(
        &self,
    ) -> &dyn blaze_actions::actions::action::InputMetadataProvider {
        &self.input_metadata_provider
    }

    // Java: com/google/devtools/build/lib/actions/ActionExecutionContext.java:432 ActionExecutionContext.getEventHandler
    fn get_event_handler(&self) -> &dyn blaze_events::ExtendedEventHandler {
        self.ctx.get_event_handler()
    }

    // Java: com/google/devtools/build/lib/actions/ActionExecutionContext.java:401 ActionExecutionContext.getInputPath
    fn get_input_path(&self, input: &blaze_actions::Artifact) -> blaze_vfs::Path {
        super::get_input_path(self.ctx, input)
    }
}

/// `AbstractFileWriteAction.execute`, given `newDeterministicWriter(ctx)` (called with the
/// context), for an action that keeps the base class's `afterWrite` (all of them at the pin).
// Java: com/google/devtools/build/lib/analysis/actions/AbstractFileWriteAction.java:60 AbstractFileWriteAction.execute
pub fn execute_file_write<'w, A: AbstractFileWriteAction>(
    action: &A,
    action_execution_context: &dyn ActionExecutionContext,
    new_deterministic_writer: impl FnOnce(
        Option<&dyn FileWriteExecutionContext>,
    )
        -> Result<Box<dyn DeterministicWriter + 'w>, ExecException>,
) -> Result<ActionResult, ActionExecutionException> {
    execute_file_write_with_after_write(
        action,
        action_execution_context,
        new_deterministic_writer,
        after_write,
    )
}

/// `AbstractFileWriteAction.afterWrite`: the base class's hook does nothing.
// Java: com/google/devtools/build/lib/analysis/actions/AbstractFileWriteAction.java:92 AbstractFileWriteAction.afterWrite
pub fn after_write(_action_execution_context: &dyn ActionExecutionContext) {}

/// `AbstractFileWriteAction.execute` of an action whose class overrides `afterWrite`: `after_write`
/// runs once the output is written, and not when writing it fails.
///
/// PORT: `afterWrite` is a protected method in Java; the action trait lives in `blaze_actions`,
/// which does not know the execution context, so the override is passed here instead.
// Java: com/google/devtools/build/lib/analysis/actions/AbstractFileWriteAction.java:60 AbstractFileWriteAction.execute
pub fn execute_file_write_with_after_write<'w, A: AbstractFileWriteAction>(
    action: &A,
    action_execution_context: &dyn ActionExecutionContext,
    new_deterministic_writer: impl FnOnce(
        Option<&dyn FileWriteExecutionContext>,
    )
        -> Result<Box<dyn DeterministicWriter + 'w>, ExecException>,
    after_write: impl FnOnce(&dyn ActionExecutionContext),
) -> Result<ActionResult, ActionExecutionException> {
    let run = || -> Result<ActionResult, ExecException> {
        // Java: com/google/devtools/build/lib/analysis/actions/AbstractFileWriteAction.java:64 AbstractFileWriteAction.execute
        let deterministic_writer = {
            let _c = Profiler::instance().profile(ProfilerTask::INFO, "setupDeterministicWriter");
            new_deterministic_writer(Some(&FileWriteContext::new(action_execution_context)))?
        };
        let context = super::get_required_context::<dyn FileWriteActionContext>(
            action_execution_context,
            "FileWriteActionContext",
        );
        let result = context.write_output_to_file(
            action,
            action_execution_context,
            &*deterministic_writer,
            action.make_executable(),
            action.is_remotable(),
        )?;
        // Java: com/google/devtools/build/lib/analysis/actions/AbstractFileWriteAction.java:72 AbstractFileWriteAction.execute
        after_write(action_execution_context);
        Ok(ActionResult::create(result))
    };
    run().map_err(|e| ActionExecutionException::from_exec_exception(&e, None, action))
}

/// `newDeterministicWriter(ctx)` of the subclasses whose writer does not read the context.
fn analysis_writer<'a, A: AbstractFileWriteAction>(
    action: &'a A,
    ctx: Option<&dyn FileWriteExecutionContext>,
) -> Result<Box<dyn DeterministicWriter + 'a>, ExecException> {
    action.new_deterministic_writer(ctx).map_err(|e| match e {
        NewDeterministicWriterError::Interrupted => ExecException::Interrupted,
        // Invariant: the overrides of the six callers below declare no checked exception
        // (FileWriteAction.java:271 and :341, BinaryFileWriteAction.java:71,
        // LazyWritePathsFileAction.java:61, LazyWriteNestedSetOfTupleAction.java:52,
        // RepoMappingManifestAction.java:186 `newDeterministicWriter(ActionExecutionContext ctx)`),
        // so Java cannot throw an ExecException here.
        NewDeterministicWriterError::Exec(m) => unreachable!(
            "{}.newDeterministicWriter declares no ExecException, got: {}",
            action.get_mnemonic(),
            m
        ),
    })
}

// Java: com/google/devtools/build/lib/analysis/actions/FileWriteAction.java:271 RegularFileWriteAction.newDeterministicWriter
// Java: com/google/devtools/build/lib/analysis/actions/FileWriteAction.java:341 CompressedFileWriteAction.newDeterministicWriter
impl ExecutableAction for FileWriteAction {
    fn execute(
        &self,
        ctx: &dyn ActionExecutionContext,
    ) -> Result<ActionResult, ActionExecutionException> {
        execute_file_write(self, ctx, |ctx| analysis_writer(self, ctx))
    }
}

// Java: com/google/devtools/build/lib/analysis/actions/BinaryFileWriteAction.java:71 BinaryFileWriteAction.newDeterministicWriter
impl ExecutableAction for BinaryFileWriteAction {
    fn execute(
        &self,
        ctx: &dyn ActionExecutionContext,
    ) -> Result<ActionResult, ActionExecutionException> {
        execute_file_write(self, ctx, |ctx| analysis_writer(self, ctx))
    }
}

// Java: com/google/devtools/build/lib/analysis/actions/LazyWritePathsFileAction.java:61 LazyWritePathsFileAction.newDeterministicWriter
impl ExecutableAction for LazyWritePathsFileAction {
    fn execute(
        &self,
        ctx: &dyn ActionExecutionContext,
    ) -> Result<ActionResult, ActionExecutionException> {
        execute_file_write(self, ctx, |ctx| analysis_writer(self, ctx))
    }
}

// Java: com/google/devtools/build/lib/analysis/actions/LazyWriteNestedSetOfTupleAction.java:52 LazyWriteNestedSetOfTupleAction.newDeterministicWriter
impl ExecutableAction for LazyWriteNestedSetOfTupleAction {
    fn execute(
        &self,
        ctx: &dyn ActionExecutionContext,
    ) -> Result<ActionResult, ActionExecutionException> {
        execute_file_write(self, ctx, |ctx| analysis_writer(self, ctx))
    }
}

// Java: com/google/devtools/build/lib/analysis/RepoMappingManifestAction.java:187 RepoMappingManifestAction.newDeterministicWriter
impl ExecutableAction for RepoMappingManifestAction {
    fn execute(
        &self,
        ctx: &dyn ActionExecutionContext,
    ) -> Result<ActionResult, ActionExecutionException> {
        execute_file_write(self, ctx, |ctx| analysis_writer(self, ctx))
    }
}

impl ExecutableAction for ParameterFileWriteAction {
    fn execute(
        &self,
        ctx: &dyn ActionExecutionContext,
    ) -> Result<ActionResult, ActionExecutionException> {
        execute_file_write(self, ctx, |ctx| parameter_file_writer(self, ctx))
    }
}

/// `ParameterFileWriteAction.newDeterministicWriter(ctx)`, its `CommandLineExpansionException`
/// turned into Java's `UserExecException`.
// Java: com/google/devtools/build/lib/analysis/actions/ParameterFileWriteAction.java:196 ParameterFileWriteAction.newDeterministicWriter
fn parameter_file_writer<'a>(
    action: &'a ParameterFileWriteAction,
    ctx: Option<&dyn FileWriteExecutionContext>,
) -> Result<Box<dyn DeterministicWriter + 'a>, ExecException> {
    action.new_deterministic_writer(ctx).map_err(|e| match e {
        NewDeterministicWriterError::Interrupted => ExecException::Interrupted,
        NewDeterministicWriterError::Exec(message) => {
            // new UserExecException(e, FailureDetail(message, Spawn.COMMAND_LINE_EXPANSION_FAILURE))
            UserExecException::with_cause(
                &message,
                failure_detail(
                    &message,
                    Category::Spawn(failure_details::Spawn {
                        code: failure_details::spawn::Code::CommandLineExpansionFailure as i32,
                        ..Default::default()
                    }),
                ),
            )
            .into()
        }
    })
}

impl ExecutableAction for SourceManifestAction {
    fn execute(
        &self,
        ctx: &dyn ActionExecutionContext,
    ) -> Result<ActionResult, ActionExecutionException> {
        execute_file_write(self, ctx, |ctx| source_manifest_writer(self, ctx))
    }
}

/// `SourceManifestAction.newDeterministicWriter(ctx)`: its only `ExecException` is the
/// `UserExecException` with `Analysis.Code.INVALID_RUNFILES_TREE`.
// Java: com/google/devtools/build/lib/analysis/SourceManifestAction.java:233 SourceManifestAction.newDeterministicWriter
fn source_manifest_writer<'a>(
    action: &'a SourceManifestAction,
    ctx: Option<&dyn FileWriteExecutionContext>,
) -> Result<Box<dyn DeterministicWriter + 'a>, ExecException> {
    action.new_deterministic_writer(ctx).map_err(|e| match e {
        NewDeterministicWriterError::Interrupted => ExecException::Interrupted,
        NewDeterministicWriterError::Exec(message) => {
            debug_assert_eq!(message, INVALID_RUNFILES_TREE_MESSAGE);
            let failure_detail = failure_detail(
                &message,
                Category::Analysis(failure_details::Analysis {
                    code: failure_details::analysis::Code::InvalidRunfilesTree as i32,
                }),
            );
            UserExecException::new(failure_detail).into()
        }
    })
}
