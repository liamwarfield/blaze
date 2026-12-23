//! `standalone/StandaloneModule.registerActionContexts`, except its C++ include-scanning dummies
//! (blaze_rules `register_standalone_cpp_contexts`, which the command runs first).
//!
//! PORT: Java keeps `StandaloneModule` in `lib/standalone`; this part lives here, next to the test
//! summary classes of `lib/runtime`, because this crate is the lowest one that sees both
//! `StandaloneTestStrategy` (blaze_exec) and the execution tool that runs the registration.

use std::sync::Arc;

use blaze_exec::analysis::actions::file_write_action_context::FileWriteActionContext;
use blaze_exec::analysis::actions::file_write_strategy::FileWriteStrategy;
use blaze_exec::analysis::actions::local_template_expansion_strategy::{
    LocalTemplateExpansionStrategy, TemplateExpansionContext,
};
use blaze_exec::analysis::test::test_action_context::TestActionContext;
use blaze_exec::analysis::test::test_strategy::TestStrategy;
use blaze_exec::exec::ExecCommandEnvironment;
use blaze_exec::exec::module_action_context_registry::{
    Builder as ModuleActionContextRegistryBuilder, ContextType, RegisteredContext,
};
use blaze_exec::exec::standalone_test_strategy::StandaloneTestStrategy;
use blaze_exec::rules::test::ExclusiveTestStrategy;
use blaze_optdefs::command::test_summary_options::TestSummaryOptions;
use blaze_options::Options;
use blaze_vfs::Path;

use crate::buildtool::execution_tool::test_action_context_type;

/// The identifying type `FileWriteActionContext`, stored as `Arc<dyn FileWriteActionContext>`.
pub fn file_write_action_context_type() -> ContextType {
    ContextType::of::<Arc<dyn FileWriteActionContext>>(
        "interface com.google.devtools.build.lib.analysis.actions.FileWriteActionContext",
        "FileWriteActionContext",
    )
}

/// The identifying type `TemplateExpansionContext`, stored as
/// `Arc<dyn TemplateExpansionContext>`.
pub fn template_expansion_context_type() -> ContextType {
    ContextType::of::<Arc<dyn TemplateExpansionContext>>(
        "interface com.google.devtools.build.lib.analysis.actions.TemplateExpansionContext",
        "TemplateExpansionContext",
    )
}

/// Registers `ExclusiveTestStrategy` ("exclusive") and then `StandaloneTestStrategy`
/// ("standalone", last so that it is the default one) for `TestActionContext`, then
/// `FileWriteStrategy` and `LocalTemplateExpansionStrategy` (both "local"). The execution tool
/// restricts `TestActionContext` to `--test_strategy` afterwards.
///
/// `workspace` is `env.getWorkspace()` (the `--test_tmpdir` base). `test_summary_options` is the
/// command's `TestSummaryOptions`, `None` when the command has none (Java then uses
/// `TestSummaryOptions.DEFAULTS`).
// Java: com/google/devtools/build/lib/standalone/StandaloneModule.java:50 StandaloneModule.registerActionContexts
pub fn register_action_contexts(
    registry_builder: &mut ModuleActionContextRegistryBuilder,
    env: &ExecCommandEnvironment,
    workspace: &Path,
    test_summary_options: Option<Arc<TestSummaryOptions>>,
) {
    let execution_options = env.execution_options.clone();
    // It is possible, though unlikely, that the test summary options have not been set. This can
    // happen if a test runner is being run without the test command having been used.
    let test_summary_options = test_summary_options
        .unwrap_or_else(|| Arc::new(Options::<TestSummaryOptions>::get_defaults()));
    let test_tmp_root = TestStrategy::get_tmp_root(workspace, &env.exec_root, &execution_options);
    let test_strategy: Arc<dyn TestActionContext> = Arc::new(StandaloneTestStrategy::new(
        execution_options,
        test_summary_options,
        test_tmp_root,
    ));
    // Keep the standalone test strategy last so that it is the default one.
    let exclusive: Arc<dyn TestActionContext> =
        Arc::new(ExclusiveTestStrategy::new(test_strategy.clone()));
    registry_builder.register(
        test_action_context_type(),
        RegisteredContext::new(Arc::new(exclusive), "ExclusiveTestStrategy"),
        &["exclusive"],
    );
    registry_builder.register(
        test_action_context_type(),
        RegisteredContext::new(Arc::new(test_strategy), "StandaloneTestStrategy"),
        &["standalone"],
    );
    let file_write: Arc<dyn FileWriteActionContext> = Arc::new(FileWriteStrategy::new());
    registry_builder.register(
        file_write_action_context_type(),
        RegisteredContext::new(Arc::new(file_write), "FileWriteStrategy"),
        &["local"],
    );
    let template: Arc<dyn TemplateExpansionContext> =
        Arc::new(LocalTemplateExpansionStrategy::new());
    registry_builder.register(
        template_expansion_context_type(),
        RegisteredContext::new(Arc::new(template), "LocalTemplateExpansionStrategy"),
        &["local"],
    );
}
