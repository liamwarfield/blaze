//! Test support for the crate's own tests and for other crates' tests (feature `testing`).
//!
//! [`new_command`] makes a command environment outside the dispatcher, as the Java tests'
//! `BlazeRuntimeWrapper.newCommand` does (`BuildIntegrationTestCase.runtimeWrapper`).

use std::sync::Arc;

use blaze_events::Clock as _;
use blaze_options::OptionsParser;
use blaze_options::invocation_policy::InvocationPolicyEnforcer;
use blaze_protos::blaze::invocation_policy::InvocationPolicy;

use crate::command_environment::CommandEnvironment;
use crate::runtime::BlazeRuntime;

/// `runtimeWrapper.newCommand(<command class>)` with `optionsToParse`: the options parser of the
/// command, the options parsed and edited by the command, the module invocation policy enforced,
/// then `runtime.getWorkspace().initCommand(...)` (no extensions, attempt 1, start time now).
///
/// PORT: Java's parser has a fixed list of option classes (BlazeRuntimeWrapper.java:367-381)
/// besides the command's own (`BlazeCommandUtils.getOptions`), the option suppliers' common and
/// command options and the fragments' options; here the classes are the command's
/// (`command_registry::get_options`) and the fragments' options. For `build` the fixed list is
/// among them.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BlazeRuntimeWrapper.java:192 BlazeRuntimeWrapper.newCommand
// Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BlazeRuntimeWrapper.java:206 BlazeRuntimeWrapper.newCustomCommandWithExtensions
pub fn new_command(
    runtime: &Arc<BlazeRuntime>,
    command_name: &str,
    options_to_parse: &[&str],
) -> CommandEnvironment {
    let command = runtime
        .get_command_map()
        .get(command_name)
        .unwrap_or_else(|| panic!("no command {command_name:?} in the runtime"))
        .clone();
    let command_annotation = command.annotation();

    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BlazeRuntimeWrapper.java:330 BlazeRuntimeWrapper.initializeOptionsParser
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/util/BlazeRuntimeWrapper.java:364 BlazeRuntimeWrapper.createOptionsParser
    let mut options_classes = crate::command_registry::get_options(
        command_annotation,
        runtime.get_blaze_modules(),
        &runtime.get_rule_class_provider().configuration,
    );
    // options.addAll(runtime.getRuleClassProvider().getFragmentRegistry().getOptionsClasses())
    for class in crate::fragment_options::fragment_options_classes(
        &runtime.get_rule_class_provider().configuration,
    ) {
        if !options_classes.iter().any(|c| std::ptr::eq(*c, class)) {
            options_classes.push(class);
        }
    }
    // The tests' options have no sources, so ignoreUserOptions (BlazeRuntimeWrapper.java:390).
    let mut options_parser = OptionsParser::builder()
        .options_classes(&options_classes)
        .ignore_user_options()
        .skip_starlark_option_prefixes()
        .build()
        .unwrap_or_else(|e| e.throw());
    options_parser
        .parse(options_to_parse)
        .unwrap_or_else(|e| panic!("OptionsParsingException: {e}"));
    // Allow the command to edit the options.
    command.edit_options(&mut options_parser);
    // Enforce the test invocation policy once the options have been added.
    let options_policy_enforcer = InvocationPolicyEnforcer::new(
        runtime.get_module_invocation_policy(),
        blaze_util::server_logger::Level::Fine,
        None,
    );
    if let Err(e) = options_policy_enforcer.enforce(
        &mut options_parser,
        command_annotation.name(),
        &mut Vec::new(),
    ) {
        panic!("IllegalStateException: {e}");
    }

    let mut workspace_setup_warnings = Vec::new();
    CommandEnvironment::new(
        runtime.clone(),
        runtime.get_workspace().clone(),
        command_annotation,
        Arc::new(options_parser),
        InvocationPolicy::default(),
        &mut workspace_setup_warnings,
        /* wait_time_in_ms= */ 0,
        /* command_start_time= */ blaze_events::JavaClock.current_time_millis(),
        /* attempt_number= */ 1,
        /* build_request_id_override= */ None,
    )
}
