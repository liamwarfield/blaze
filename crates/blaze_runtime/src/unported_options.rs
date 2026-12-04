//! Options whose implementation lives in a module hook that Blaze has not ported
//! (`crate::bazel_modules` lists the hooks). Each is accepted by the options parser because its
//! options class is registered; a command that sets one of them to a value that needs the
//! missing behaviour fails loudly here, before it runs, instead of running without it.
//!
//! The checks follow the commands the Java hook acts on (the remote cache only matters to commands
//! that execute actions, for example), so that an rc file's `common` options do not stop
//! commands the missing behaviour would not change.
//!
//! Not checked here: options of hooks that PORTING.md allows to skip (profiling and tracing,
//! memory instrumentation, incremental state kept between commands), and options that only
//! select between ported behaviours.

use crate::command::CommandAnnotation;
use crate::options_result::OptionsParsingResult;

/// Fails with `unported!` when `options` asks `command` for behaviour of a module hook that is
/// not ported. With the default value of every option this returns without effect.
///
/// Every hook it guarded is ported now; it stays as the place for the next one.
pub(crate) fn check_unported_options(command: &CommandAnnotation, options: &OptionsParsingResult) {
    let _ = (command, options);

    // RemoteModule.beforeCommand: ported for every command that executes actions (build, test,
    // coverage, run and mobile-install run the remote module: crate::commands::build::run_build).

    // BuildEventServiceModule.beforeCommand: ported for every command of ALLOWED_COMMANDS
    // (crate::commands::bep).

    // ExecutionGraphModule.beforeCommand: ported (execution_graph_module.rs).

    // StarlarkDebuggerModule.beforeCommand: ported (bazel_modules.rs).

    // WorkspaceRuleModule.beforeCommand: ported (bazel_modules.rs).

    // ThreadDumpModule.beforeCommand: ported (thread_dump_module.rs).
}

#[cfg(test)]
mod tests {
    use blaze_optdefs::command::common_command_options::CommonCommandOptions;
    use blaze_optdefs::misc::build_event_service_options::BuildEventServiceOptions;
    use blaze_optdefs::misc::build_event_stream_options::BuildEventStreamOptions;
    use blaze_optdefs::misc::debugging_options::DebuggingOptions;
    use blaze_optdefs::misc::remote_options::RemoteOptions;
    use blaze_optdefs::misc::starlark_debugger_options::StarlarkDebuggerOptions;
    use blaze_options::{OptionsClass, OptionsParser};

    use super::*;
    use crate::command_registry::{
        BUILD_COMMAND, MOBILE_INSTALL_COMMAND, QUERY_COMMAND, RUN_COMMAND, TEST_COMMAND,
    };

    fn parser(args: &[&str]) -> OptionsParser {
        let mut parser = OptionsParser::builder()
            .options_classes(&[
                RemoteOptions::class(),
                BuildEventServiceOptions::class(),
                BuildEventStreamOptions::class(),
                blaze_optdefs::command::execution_graph_module::ExecutionGraphModuleExecutionGraphOptions::class(),
                StarlarkDebuggerOptions::class(),
                DebuggingOptions::class(),
                CommonCommandOptions::class(),
            ])
            .build()
            .unwrap_or_else(|e| e.throw());
        parser
            .parse(args)
            .unwrap_or_else(|e| panic!("{}", e.get_message()));
        parser
    }

    // The option defaults are Bazel's (transcribed options classes): a command without any of
    // these flags must not fail.
    #[test]
    fn default_options_are_accepted() {
        check_unported_options(&BUILD_COMMAND, &parser(&[]));
        check_unported_options(&QUERY_COMMAND, &parser(&[]));
    }

    #[test]
    fn build_event_files_are_accepted_for_build() {
        check_unported_options(
            &BUILD_COMMAND,
            &parser(&["--build_event_json_file=bep.json"]),
        );
    }

    #[test]
    fn build_event_files_are_accepted_for_query() {
        check_unported_options(
            &QUERY_COMMAND,
            &parser(&["--build_event_json_file=bep.json"]),
        );
    }

    // build, test, run and mobile-install run the remote module
    // (crate::commands::build::run_build).
    #[test]
    fn remote_flags_are_accepted_for_build_and_test() {
        for command in [
            &BUILD_COMMAND,
            &TEST_COMMAND,
            &RUN_COMMAND,
            &MOBILE_INSTALL_COMMAND,
        ] {
            check_unported_options(command, &parser(&["--disk_cache=/tmp/cache"]));
            check_unported_options(command, &parser(&["--remote_cache=grpc://localhost:1"]));
            check_unported_options(command, &parser(&["--remote_executor=grpc://localhost:1"]));
        }
    }

    // RemoteModule treats an empty --disk_cache as no disk cache.
    #[test]
    fn empty_disk_cache_is_accepted() {
        check_unported_options(&BUILD_COMMAND, &parser(&["--disk_cache="]));
    }

    /// ThreadDumpModule is ported (crate::thread_dump_module).
    #[test]
    fn thread_dump_passes() {
        check_unported_options(
            &BUILD_COMMAND,
            &parser(&["--experimental_enable_thread_dump"]),
        );
    }

    /// The Build Event Service upload is ported (blaze_bes): `--bes_backend` passes.
    #[test]
    fn bes_backend_passes() {
        check_unported_options(
            &BUILD_COMMAND,
            &parser(&["--bes_backend=grpc://localhost:1"]),
        );
    }
}
