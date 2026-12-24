//! The bodies of `runtime/commands/CqueryCommand.java` and `runtime/commands/AqueryCommand.java`
//! (and the parts of `QueryOptionHelper` / `QueryCommandUtils` they use), plus the adapters the
//! `query` command uses to reach the executor's package manager.

pub mod aquery_command;
pub mod cquery_command;
pub mod query_adapters;

use std::sync::Arc;

use blaze_events::{Event, ExtendedEventHandler};
use blaze_optdefs::command::keep_going_option::KeepGoingOption;
use blaze_optdefs::command::loading_phase_threads_option::LoadingPhaseThreadsOption;
use blaze_options::OptionsParser;
use blaze_protos::failure_details::{
    FailureDetail, Interrupted, failure_detail::Category, interrupted, query,
};
use blaze_query::compat::failure_details;
use blaze_query::query::output::output_formatter::OutputStream;
use blaze_query_engine::{DetailedExitCode, QueryException};
use blaze_sky_loading::package_manager::RepositoryMappingResolutionOrInterrupted;
use blaze_sky_top::skyframe_executor::SkyframeExecutor;
use blaze_util::string_encoding::latin1_decode;
use blaze_vfs::{Path, PathFragment};

use crate::cquery::cquery_options::CommonQueryOptionsView;

/// `Interrupted.Code.INTERRUPTED` exit code.
const INTERRUPTED_EXIT_CODE: i32 = 8;

/// What the post-analysis query commands read from Java's `CommandEnvironment`.
pub struct PostAnalysisCommandEnvironment<'a> {
    /// `env.getSkyframeExecutor()` (created with the command's build options as baseline).
    pub skyframe_executor: &'a SkyframeExecutor,
    /// `env.getReporter()`.
    pub reporter: Arc<dyn ExtendedEventHandler>,
    /// `queryRuntimeHelper.getOutputStreamForQueryOutput()` (stdout).
    pub output: OutputStream,
    /// `env.getRelativeWorkingDirectory()`.
    pub relative_working_directory: PathFragment,
    /// `env.getWorkingDirectory()`.
    pub working_directory: Path,
    /// `env.getRuntime().getProductName()`.
    pub product_name: String,
    /// `env.getSkyframeExecutor().tracksStateForIncrementality()`: the `trackIncrementalState`
    /// that `SequencedSkyframeExecutor.decideKeepIncrementalState` set for the command (the
    /// dispatcher calls it, with its warnings, before the command runs).
    pub tracks_state_for_incrementality: bool,
    /// `Runtime.getRuntime().availableProcessors()` (`SkyQueryEnvironment.DEFAULT_THREAD_COUNT`).
    pub available_processors: i32,
    /// `BuildTool.stopRequest(result, crash, detailedExitCode)`, called with the exit code of
    /// `BuildTool.processRequest` where Java's `processRequest` calls it (its `finally` block):
    /// the `BuildCompleteEvent` subscribers print the build summary (`BuildSummaryStatsModule`,
    /// the UI's `Build completed successfully` / `Build did NOT complete successfully`). It
    /// returns the result's exit code after the call, which `stopRequest` changes when its
    /// `markPhase(FINISH)` is interrupted (BuildTool.java:1190-1195).
    ///
    /// PORT: blaze_sky_top's `BuildTool.process_request` ends before `stopRequest`; the
    /// subscribers live in the command's crate (blaze_runtime), above this one.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:1155 BuildTool.stopRequest
    pub stop_request: &'a dyn Fn(&DetailedExitCode) -> DetailedExitCode,
    /// The command's options.
    pub options: &'a OptionsParser,
    /// `env.getQuiescingExecutors()`.
    // Java: com/google/devtools/build/lib/runtime/CommandEnvironment.java:1075 CommandEnvironment.getQuiescingExecutors
    pub quiescing_executors:
        Arc<dyn blaze_util::concurrent::quiescing_executors::QuiescingExecutors>,
    /// `new ExecutionTool(env, request)`: `Err` with the exit code of the `AbruptExitException`
    /// its constructor throws (an unknown `--spawn_strategy` / `--strategy`, ...). The command
    /// crate builds the executor setup, above this crate.
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:151 ExecutionTool.<init>
    pub execution_tool: &'a dyn Fn() -> Result<(), DetailedExitCode>,
    /// The build event stream's posting points in `BuildTool` (`None` without a build event
    /// stream; blaze_runtime commands/bep.rs).
    pub build_event_hooks: Option<&'a dyn blaze_sky_top::build_tool::BuildEventHooks>,
    /// What `BuildTool.processRequest(request, validator, options)` gives the request beyond its
    /// targets and options: the project file's flag definitions and the applier that parses a
    /// project file's flags into the command's options parser (BuildTool.buildTargets). The
    /// command crate (blaze_runtime) owns the applier.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:257 BuildTool.buildTargets
    pub configure_request: &'a dyn Fn(&mut blaze_sky_top::build_tool::BuildRequest),
    /// `dumpSkyframeStateAfterBuild` (`--experimental_aquery_dump_after_build_format`): Java's
    /// `BuildTool` runs it for cquery and aquery too, outside `needsExecutionPhase`. The command
    /// crate builds it (its upload comes from the runtime's uploader factories).
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:568 BuildTool.buildTargetsWithoutMergedAnalysisExecution
    pub aquery_dump_after_build: &'a dyn blaze_sky_top::build_tool::AqueryDumpAfterBuild,
    /// `env` as the `catch (InterruptedException e)` block of `BuildTool.processRequest` (the
    /// catch block at :943-960) reads it for cquery and aquery too: the runtime's crash exit code,
    /// the pending exception, the event bus for `BuildInterruptedEvent` and the result's
    /// catastrophe flag. The command crate (blaze_runtime) owns the environment.
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:892 BuildTool.processRequest
    pub command_environment: &'a dyn blaze_sky_top::build_tool::CommandEnvironmentForInterruption,
}

/// Java's `BuildTool.buildTargetsWithoutMergedAnalysisExecution` constructs the
/// `ExecutionTool` after the analysis and before `analysisPostProcessor.process` (it sets up the
/// tools' symlinks), for cquery and aquery too; an `AbruptExitException` from its constructor
/// ends the request (`BuildTool.processRequest` reports its message).
// Java: com/google/devtools/build/lib/buildtool/BuildTool.java:496 BuildTool.buildTargetsWithoutMergedAnalysisExecution
struct ExecutionToolConstruction<'a> {
    execution_tool: &'a dyn Fn() -> Result<(), DetailedExitCode>,
    post_processor: &'a dyn blaze_sky_top::build_tool::AnalysisPostProcessor,
    /// `result` of `processRequest`, whose catastrophe flag its `catch (AbruptExitException e)`
    /// block sets.
    command_environment: &'a dyn blaze_sky_top::build_tool::CommandEnvironmentForInterruption,
}

/// The `processRequest` catch block an exception of `new ExecutionTool(env, request)` reaches
/// (the constructor declares both, ExecutionTool.java:150-151): an `InterruptedException` (an
/// interrupted sandbox probe, which the exec crate hands over as the failure detail with the
/// `Interrupted` category, see blaze_exec's executor_setup.rs) goes to `catch
/// (InterruptedException e)` (BuildTool.java:943-960), as for `build` (blaze_runtime's
/// commands/build.rs); an `AbruptExitException` goes to `catch (AbruptExitException e)`
/// (:987-990), which reports its message, returns its exit code and sets the result's
/// catastrophe flag.
fn execution_tool_failure(
    detailed_exit_code: DetailedExitCode,
    command_environment: &dyn blaze_sky_top::build_tool::CommandEnvironmentForInterruption,
) -> blaze_sky_top::build_tool::BuildToolError {
    if matches!(
        detailed_exit_code
            .get_failure_detail()
            .and_then(|failure_detail| failure_detail.category.as_ref()),
        Some(Category::Interrupted(_))
    ) {
        return blaze_sky_top::build_tool::BuildToolError::Interrupted;
    }
    // result.setCatastrophe(): set here, where the exception becomes an `Exit`, because
    // blaze_sky_top's `process_request` gives `ExitException` and `AbruptExitException` one arm
    // and cannot tell them apart. Nothing reads the flag before `stopRequest`.
    command_environment.set_catastrophe();
    blaze_sky_top::build_tool::BuildToolError::Exit(detailed_exit_code)
}

impl blaze_sky_top::build_tool::AnalysisPostProcessor for ExecutionToolConstruction<'_> {
    fn process(
        &self,
        request: &blaze_sky_top::build_tool::BuildRequest,
        skyframe_executor: &SkyframeExecutor,
        analysis_result: &blaze_sky_top::build_view::AnalysisResult,
    ) -> Result<(), blaze_sky_top::build_tool::BuildToolError> {
        // executionTool = new ExecutionTool(env, request);
        (self.execution_tool)().map_err(|detailed_exit_code| {
            execution_tool_failure(detailed_exit_code, self.command_environment)
        })?;
        self.post_processor
            .process(request, skyframe_executor, analysis_result)
    }
}

/// `new BuildTool(env, processor).processRequest(request, null, options).getDetailedExitCode()`:
/// `BuildTool.processRequest` with the `stopRequest` of its `finally` block.
// Java: com/google/devtools/build/lib/buildtool/BuildTool.java:892 BuildTool.processRequest
pub(crate) fn process_request(
    env: &PostAnalysisCommandEnvironment<'_>,
    request: &blaze_sky_top::build_tool::BuildRequest,
    post_processor: &dyn blaze_sky_top::build_tool::AnalysisPostProcessor,
) -> DetailedExitCode {
    let post_processor = ExecutionToolConstruction {
        execution_tool: env.execution_tool,
        post_processor,
        command_environment: env.command_environment,
    };
    let build_tool = blaze_sky_top::build_tool::BuildTool::new(
        env.skyframe_executor,
        env.reporter.clone(),
        env.relative_working_directory.clone(),
        &post_processor,
        env.tracks_state_for_incrementality,
    )
    .with_quiescing_executors(env.quiescing_executors.clone())
    .with_command_environment(env.command_environment);
    let build_tool = match env.build_event_hooks {
        Some(hooks) => build_tool.with_build_event_hooks(hooks),
        None => build_tool,
    };
    let build_tool = build_tool.with_aquery_dump_after_build(env.aquery_dump_after_build);
    let detailed_exit_code = build_tool.process_request(request);
    // processRequest(...).getDetailedExitCode(): the result's code after stopRequest, which the
    // commands return (AqueryCommand.java:168, CqueryCommand.java:197).
    (env.stop_request)(&detailed_exit_code)
}

/// The main repository mapping as the post-analysis commands compute it, or the command's
/// result.
// Java: com/google/devtools/build/lib/runtime/commands/CqueryCommand.java:120 CqueryCommand.exec
pub(crate) fn main_repo_target_parser(
    env: &PostAnalysisCommandEnvironment<'_>,
) -> Result<blaze_cmdline::TargetPatternParser, DetailedExitCode> {
    let keep_going = env
        .options
        .get_options::<KeepGoingOption>()
        .expect("KeepGoingOption")
        .keep_going;
    let threads = env
        .options
        .get_options::<LoadingPhaseThreadsOption>()
        .expect("LoadingPhaseThreadsOption")
        .threads;
    match env.skyframe_executor.get_main_repo_mapping(
        keep_going,
        threads.max(1) as usize,
        env.reporter.clone(),
    ) {
        Ok(repo_mapping) => Ok(blaze_cmdline::TargetPatternParser::new(
            env.relative_working_directory.clone(),
            blaze_cmdline::repository_name::MAIN.clone(),
            repo_mapping,
        )),
        Err(RepositoryMappingResolutionOrInterrupted::Resolution(e)) => {
            env.reporter.handle(&Event::error(e.to_string()));
            Err(failure_details::from_packages(&e.detailed_exit_code))
        }
        Err(RepositoryMappingResolutionOrInterrupted::Interrupted) => {
            // InterruptedException.getMessage() is null here.
            let error_message = "Fetch interrupted: null";
            env.reporter.handle(&Event::error(error_message));
            Err(DetailedExitCode::of_exit_code(
                INTERRUPTED_EXIT_CODE,
                FailureDetail {
                    message: error_message.to_owned(),
                    category: Some(Category::Interrupted(Interrupted {
                        code: interrupted::Code::Interrupted as i32,
                    })),
                },
            ))
        }
    }
}

/// Reads the query for query, cquery and aquery using the `--query_file` option or from the
/// residue of the command line.
// Java: com/google/devtools/build/lib/runtime/commands/QueryOptionHelper.java:35 QueryOptionHelper.readQuery
pub(crate) fn read_query(
    query_options: &dyn CommonQueryOptionsView,
    env: &PostAnalysisCommandEnvironment<'_>,
    allow_empty_query: bool,
) -> Result<String, QueryException> {
    let mut query = String::new();
    let residue = env.options.get_residue();
    if !residue.is_empty() {
        if !query_options.query_file().is_empty() {
            return Err(QueryException::new(
                None,
                "Command-line query and --query_file cannot both be specified",
                query::Code::QueryFileWithCommandLineExpression,
            ));
        }
        query = residue.join(" ");
    } else if !query_options.query_file().is_empty() {
        // Works for absolute or relative query file.
        let residue_path = env
            .working_directory
            .get_relative(&PathFragment::create(query_options.query_file()));
        // PORT: skipped, Google-internal: InputFileEvent ("query_file", size) has no subscriber
        // in Bazel.
        // FileSystemUtils.readContent(residuePath): the whole file through the VFS.
        let content = residue_path.get_input_stream().and_then(|mut stream| {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut stream, &mut bytes).map(|_| bytes)
        });
        match content {
            // new String(bytes, ISO_8859_1): the internal string, one char per byte.
            Ok(bytes) => query = latin1_decode(&bytes).into_owned(),
            Err(_) => {
                return Err(QueryException::new(
                    None,
                    format!("I/O error reading from {}", residue_path.get_path_string()),
                    query::Code::QueryFileReadFailure,
                ));
            }
        }
    } else {
        // When querying for the state of Skyframe, it's possible to omit the query expression.
        if !allow_empty_query {
            return Err(QueryException::new(
                None,
                format!(
                    "missing query expression. Type '{} help query' for syntax and help",
                    env.product_name
                ),
                query::Code::CommandLineExpressionMissing,
            ));
        }
    }
    Ok(query)
}

/// Delete any keys that have been deserialized by Skycache from the evaluator so that query
/// commands evaluate them again. We know which keys have been deserialized because they are
/// instances of `DeserializedSkyValue`.
///
/// `MemoizingEvaluator.delete` also marks every dirty node for deletion whatever the predicate
/// (`MemoizingEvaluator.java:58-69`), so a query command after a change deletes what the change
/// dirtied, with its reverse deps, and analyses it again (`Evaluator::delete`).
///
/// PORT: Blaze has no remote analysis cache (Skycache), so no done value is a
/// `DeserializedSkyValue` and the set is empty, as in Bazel without Skycache.
// Java: com/google/devtools/build/lib/runtime/commands/QueryCommandUtils.java:77 QueryCommandUtils.resetDeserializedKeysFromRemoteAnalysisCache
pub fn reset_deserialized_keys_from_remote_analysis_cache(skyframe_executor: &SkyframeExecutor) {
    let evaluator = skyframe_executor.get_evaluator();
    // evaluator.getDoneValues().entrySet().stream()
    //     .filter(e -> e.getValue() instanceof DeserializedSkyValue)
    let deserialized_keys_to_delete: std::collections::HashSet<blaze_skyframe::SkyKey> =
        std::collections::HashSet::new();
    evaluator.delete(|key, _| deserialized_keys_to_delete.contains(key));
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Arc;

    use blaze_protos::failure_details::{
        ExecutionOptions, FailureDetail, Interrupted, execution_options, failure_detail::Category,
        interrupted,
    };
    use blaze_query_engine::DetailedExitCode;
    use blaze_sky_top::build_tool::{
        BuildToolError, CommandEnvironmentForInterruption, PendingException,
    };

    use super::execution_tool_failure;

    /// Records `result.setCatastrophe()`; the other reads belong to the interrupted arm, which
    /// blaze_sky_top's `process_request` runs, not this function.
    struct Environment {
        catastrophe: Cell<bool>,
    }

    impl CommandEnvironmentForInterruption for Environment {
        fn get_crash_exit_code(&self) -> Option<DetailedExitCode> {
            unreachable!("read by the interrupted arm only")
        }

        fn get_pending_exception(&self) -> Option<PendingException> {
            unreachable!("read by the interrupted arm only")
        }

        fn get_event_bus(&self) -> Arc<dyn blaze_events::EventBus> {
            unreachable!("read by the interrupted arm only")
        }

        fn set_catastrophe(&self) {
            self.catastrophe.set(true);
        }
    }

    /// An `AbruptExitException` of the constructor (here the shape of the action context
    /// registry's, `RESTRICTION_UNMATCHED_TO_ACTION_CONTEXT`): `catch (AbruptExitException e)`
    /// returns its exit code and sets the catastrophe (BuildTool.java:987-990).
    #[test]
    fn blaze_only_execution_tool_abrupt_exit_sets_the_catastrophe() {
        let env = Environment {
            catastrophe: Cell::new(false),
        };
        let failure_detail = FailureDetail {
            message: "an abrupt exit".to_owned(),
            category: Some(Category::ExecutionOptions(ExecutionOptions {
                code: execution_options::Code::RestrictionUnmatchedToActionContext as i32,
            })),
        };
        let detailed_exit_code = DetailedExitCode::of_exit_code(
            DetailedExitCode::get_exit_code_for(&failure_detail),
            failure_detail,
        );
        match execution_tool_failure(detailed_exit_code.clone(), &env) {
            BuildToolError::Exit(returned) => assert_eq!(returned, detailed_exit_code),
            other => panic!("not an exit: {other:?}"),
        }
        assert!(env.catastrophe.get(), "the catastrophe is not set");
    }

    /// An interrupted sandbox probe: `catch (InterruptedException e)` (BuildTool.java:943-960),
    /// with no catastrophe set here.
    #[test]
    fn blaze_only_execution_tool_interruption_is_an_interrupted_build() {
        let env = Environment {
            catastrophe: Cell::new(false),
        };
        let failure_detail = FailureDetail {
            message: "build interrupted".to_owned(),
            category: Some(Category::Interrupted(Interrupted {
                code: interrupted::Code::Interrupted as i32,
            })),
        };
        let detailed_exit_code = DetailedExitCode::of_exit_code(
            DetailedExitCode::get_exit_code_for(&failure_detail),
            failure_detail,
        );
        assert!(matches!(
            execution_tool_failure(detailed_exit_code, &env),
            BuildToolError::Interrupted
        ));
        assert!(!env.catastrophe.get(), "the catastrophe is set");
    }
}
