//! Ports of `runtime/commands/QueryCommand.java` (`doQuery`) and the query-specific part of
//! `runtime/commands/QueryEnvironmentBasedCommand.java` (`execInternal` after package loading is
//! synced, `newQueryEnvironment`, and `QueryEnvironmentFactory.create`), plus
//! `QueryOptionHelper.readQuery`.
//!
//! PORT: blaze_runtime's `CommandEnvironment` does not own a Skyframe executor yet, so the
//! command takes what it reads from the environment as a [`QueryCommandEnvironment`]; the
//! result is the `DetailedExitCode` of Java's `BlazeCommandResult`. The UI-only steps
//! (`PackageProgressReceiver.reset`, `LoadingPhaseStartedEvent`,
//! `switchToAnsiAllowingHandler`) are not ported here: they belong to the UI.

use std::sync::Arc;

use blaze_cmdline::{RepositoryMapping, TargetPatternParser};
use blaze_events::{Event, EventHandler, ExtendedEventHandler};
use blaze_optdefs::command::query_options::QueryOptions;
use blaze_options::TriState;
use blaze_packages::target::{LabelPrinter, Target};
use blaze_protos::failure_details::{
    FailureDetail, Interrupted, Query, failure_detail::Category, interrupted, query,
};
use blaze_query_engine::callback::IoException;
use blaze_query_engine::query_util::{AggregateAllCallback, AggregateAllOutputFormatterCallback};
use blaze_query_engine::{
    DetailedExitCode, DigraphQueryEvalResult, QueryEvalResult, QueryException, QueryExpression,
    QueryFunction, ThreadSafeOutputFormatterCallback,
};
use blaze_starlark::StarlarkSemantics;
use blaze_util::string_encoding::latin1_decode;
use blaze_vfs::{DigestHashFunction, Path, PathFragment};
use parking_lot::Mutex;

use crate::common::abstract_blaze_query_environment::{
    AbstractBlazeQueryEnvironment, EvaluateQueryError, LabelFilter,
};
use crate::common::query_util_targets::{
    LexicographicallySortedTargetAggregator, new_lexicographically_sorted_target_aggregator,
};
use crate::common::universe_scope::UniverseScope;
use crate::pkgcache::{
    CachingPackageLocator, PackageProvider, QueryTransitivePackagePreloader,
    TargetPatternPreloader, TargetProvider,
};
use crate::query::aspectresolvers::aspect_resolver;
use crate::query::blaze_query_environment::BlazeQueryEnvironment;
use crate::query::graphless_blaze_query_environment::GraphlessBlazeQueryEnvironment;
use crate::query::output::output_formatter::{OutputFormatter, OutputStream};
use crate::query::output::output_formatters;
use crate::query::output::query_options as query_options_util;
use crate::query::output::query_output_utils;

/// `ExitCode.ANALYSIS_FAILURE`.
pub const ANALYSIS_FAILURE: i32 = 7;
/// `(metadata).exit_code` of `Interrupted.Code.INTERRUPTED`.
const INTERRUPTED_EXIT_CODE: i32 = 8;

/// What the query command reads from Java's `CommandEnvironment` and `BlazeRuntime`.
pub struct QueryCommandEnvironment {
    /// `env.getReporter()`.
    pub reporter: Arc<dyn ExtendedEventHandler>,
    /// `queryRuntimeHelper.getOutputStreamForQueryOutput()` (stdout).
    pub output: OutputStream,
    /// `env.getRuntime().getFileSystem().getDigestFunction()`.
    pub hash_function: DigestHashFunction,
    /// `env.getSkyframeExecutor().getEffectiveStarlarkSemantics(...)`.
    pub starlark_semantics: StarlarkSemantics,
    /// `env.getRelativeWorkingDirectory()`.
    pub relative_working_directory: PathFragment,
    /// `env.getWorkingDirectory()` (`--query_file` is relative to it).
    pub working_directory: Path,
    /// `env.getSkyframeExecutor().getMainRepoMapping(...)` (computed by the caller after
    /// `syncPackageLoading`; its failures are reported there).
    pub main_repo_mapping: RepositoryMapping,
    /// `env.getRuntime().getQueryFunctions()`.
    pub query_functions: Vec<Arc<dyn QueryFunction<Target>>>,
    /// `TargetProviderForQueryEnvironment`.
    pub target_provider: Arc<dyn TargetProvider>,
    /// `env.getPackageManager()` as a `PackageProvider` (the precise aspect resolver's).
    pub package_provider: Arc<dyn PackageProvider>,
    /// `env.getPackageManager()` as a `CachingPackageLocator`.
    pub caching_package_locator: Arc<dyn CachingPackageLocator>,
    /// `new SkyframeTargetPatternEvaluator(env.getSkyframeExecutor())`.
    pub target_pattern_preloader: Arc<dyn TargetPatternPreloader>,
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2762 SkyframeExecutor.getQueryTransitivePackagePreloader
    /// `env.getSkyframeExecutor().getQueryTransitivePackagePreloader()`.
    pub query_transitive_package_preloader: Option<Arc<dyn QueryTransitivePackagePreloader>>,
    /// `env.getSkyframeExecutor()` as SkyQuery's `WalkableGraphFactory`.
    pub graph_factory: Option<Arc<dyn crate::sky_query::WalkableGraphFactory>>,
    /// `env.getPackageManager().getPackagePath().getPathEntries()`; `None` (Java: a null package
    /// path) disables SkyQuery.
    pub package_path: Option<Vec<blaze_vfs::Root>>,
    /// `SkyQueryEnvironment.DEFAULT_THREAD_COUNT` (`Runtime.availableProcessors()`).
    pub query_evaluation_parallelism_level: i32,
}

/// Java `QueryRuntimeHelper` writing to stdout: nothing to do after the output.
fn after_query_output_is_written() {}

// Java: com/google/devtools/build/lib/runtime/commands/QueryEnvironmentBasedCommand.java:299 QueryEnvironmentBasedCommand.createFailureResult
fn failure(message: impl Into<String>, code: query::Code) -> DetailedExitCode {
    DetailedExitCode::of(FailureDetail {
        message: message.into(),
        category: Some(Category::Query(Query { code: code as i32 })),
    })
}

/// Java `InterruptedFailureDetails.detailedExitCode(message)`.
// Java: com/google/devtools/build/lib/util/InterruptedFailureDetails.java:30 InterruptedFailureDetails.detailedExitCode
fn interrupted_detailed_exit_code(message: &str) -> DetailedExitCode {
    DetailedExitCode::of_exit_code(
        INTERRUPTED_EXIT_CODE,
        FailureDetail {
            message: message.to_owned(),
            category: Some(Category::Interrupted(Interrupted {
                code: interrupted::Code::Interrupted as i32,
            })),
        },
    )
}

/// Reads the query for query, cquery and aquery using the `--query_file` option or from the
/// residue of the command line.
///
/// `query_file` is `queryOptions.queryFile`, the only field Java reads from the options (query's
/// options and cquery's and aquery's are different types here); `residue` is
/// `options.getResidue()`, `working_directory` is `env.getWorkingDirectory()` and `product_name`
/// is `env.getRuntime().getProductName()`.
// PORT: skipped, a module of free functions has no instance: QueryOptionHelper.<init>
// Java: com/google/devtools/build/lib/runtime/commands/QueryOptionHelper.java:35 QueryOptionHelper.readQuery
pub fn read_query(
    query_file: &str,
    residue: &[String],
    working_directory: &Path,
    product_name: &str,
    allow_empty_query: bool,
) -> Result<String, QueryException> {
    let mut query = String::new();
    if !residue.is_empty() {
        if !query_file.is_empty() {
            return Err(QueryException::new(
                None,
                "Command-line query and --query_file cannot both be specified",
                query::Code::QueryFileWithCommandLineExpression,
            ));
        }
        query = residue.join(" ");
    } else if !query_file.is_empty() {
        // Works for absolute or relative query file.
        let residue_path = working_directory.get_relative(&PathFragment::create(query_file));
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
                    product_name
                ),
                query::Code::CommandLineExpressionMissing,
            ));
        }
    }
    Ok(query)
}

/// The query part of `QueryEnvironmentBasedCommand.execInternal`, after `syncPackageLoading` and
/// the main repository mapping.
// Java: com/google/devtools/build/lib/runtime/commands/QueryEnvironmentBasedCommand.java:102 QueryEnvironmentBasedCommand.execInternal
pub fn exec_internal(
    env: &QueryCommandEnvironment,
    query_options: &QueryOptions,
    keep_going: bool,
    loading_phase_threads: i32,
    residue: &[String],
) -> DetailedExitCode {
    let main_repo_target_parser = TargetPatternParser::new(
        env.relative_working_directory.clone(),
        blaze_cmdline::repository_name::MAIN.clone(),
        env.main_repo_mapping.clone(),
    );

    let query = match read_query(
        &query_options.query_file,
        residue,
        &env.working_directory,
        // PORT: env.getRuntime().getProductName() (the --product_name startup option,
        // BlazeRuntime.java:1341) is not carried by QueryCommandEnvironment yet; "bazel" is the
        // text this path printed before, and the cquery and aquery paths pass the runtime's name.
        "bazel",
        /* allow_empty_query= */ false,
    ) {
        Ok(query) => query,
        Err(e) => {
            return DetailedExitCode::of(e.get_failure_detail().clone());
        }
    };

    let formatters = output_formatters::get_default_formatters();
    let formatter =
        match output_formatters::get_formatter(&formatters, &query_options.output_format) {
            Some(formatter) => formatter,
            None => {
                let message = format!(
                    "Invalid output format '{}'. Valid values are: {}",
                    query_options.output_format,
                    output_formatters::formatter_names(&formatters)
                );
                // Java: com/google/devtools/build/lib/runtime/commands/QueryEnvironmentBasedCommand.java:293 QueryEnvironmentBasedCommand.reportAndCreateFailureResult
                env.reporter.handle(&Event::error(message.clone()));
                return failure(message, query::Code::OutputFormatInvalid);
            }
        };
    let settings = query_options_util::to_settings(query_options);
    let stream_results = query_output_utils::should_stream_results(query_options, formatter);
    let use_graphless_query = query_options.use_graphless_query == TriState::YES
        || (query_options.use_graphless_query == TriState::AUTO && stream_results);
    if use_graphless_query && !stream_results {
        let message = format!(
            "--experimental_graphless_query requires --order_output=no or --order_output=auto and \
             an --output option that supports streaming; valid values are: {}",
            output_formatters::streaming_formatter_names(&formatters)
        );
        env.reporter.handle(&Event::error(message.clone()));
        return failure(message, query::Code::GraphlessPrereqUnmet);
    }

    let label_printer = query_options_util::get_label_printer(
        query_options,
        &env.starlark_semantics,
        main_repo_target_parser.get_repo_mapping().clone(),
    );

    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:2696 SkyframeExecutor.maybeGetHardcodedUniverseScope
    // PORT: env.getSkyframeExecutor().maybeGetHardcodedUniverseScope() is empty for Bazel.
    let universe_scope = get_universe_scope(query_options);
    let query_env = new_query_environment(
        env,
        keep_going,
        /* ordered_results= */ !stream_results,
        universe_scope,
        loading_phase_threads,
        settings,
        use_graphless_query,
        main_repo_target_parser,
        label_printer,
    );
    let result = do_query(
        &query,
        env,
        query_options,
        stream_results,
        formatter,
        &*query_env,
    );
    query_env.close();
    match result {
        Err(detailed_exit_code) => detailed_exit_code,
        Ok(query_eval_result) => {
            if query_eval_result.is_empty() {
                env.reporter.handle(&Event::info("Empty results"));
            }
            after_query_output_is_written();
            if query_eval_result.get_success() {
                return DetailedExitCode::success();
            }
            partial_failure_result(
                query_eval_result
                    .get_detailed_exit_code()
                    .get_failure_detail()
                    .cloned()
                    .expect("failed query result without FailureDetail"),
            )
        }
    }
}

/// The result of a query that failed under --keep_going: always
/// `ExitCode.PARTIAL_ANALYSIS_FAILURE` itself (TESTS_FAILED has the same number, 3), with the
/// evaluation's failure detail.
// Java: com/google/devtools/build/lib/runtime/commands/QueryEnvironmentBasedCommand.java:210 QueryEnvironmentBasedCommand.execInternal
fn partial_failure_result(failure_detail: FailureDetail) -> DetailedExitCode {
    DetailedExitCode::of_code(
        blaze_util::ExitCode::PARTIAL_ANALYSIS_FAILURE,
        failure_detail,
    )
}

// Java: com/google/devtools/build/lib/runtime/commands/QueryEnvironmentBasedCommand.java:221 QueryEnvironmentBasedCommand.getUniverseScope
fn get_universe_scope(query_options: &QueryOptions) -> UniverseScope {
    if !query_options.universe_scope.is_empty() {
        return UniverseScope::from_universe_scope_list(query_options.universe_scope.clone());
    }
    if query_options.infer_universe_scope {
        UniverseScope::InferFromQueryExpression
    } else {
        UniverseScope::empty()
    }
}

/// Java `QueryEnvironmentBasedCommand.newQueryEnvironment` with
/// `QueryEnvironmentFactory.create`.
// Java: com/google/devtools/build/lib/runtime/commands/QueryEnvironmentBasedCommand.java:239 QueryEnvironmentBasedCommand.newQueryEnvironment
#[allow(clippy::too_many_arguments)]
pub fn new_query_environment(
    env: &QueryCommandEnvironment,
    keep_going: bool,
    ordered_results: bool,
    universe_scope: UniverseScope,
    loading_phase_threads: i32,
    settings: std::collections::HashSet<blaze_query_engine::Setting>,
    use_graphless_query: bool,
    main_repo_target_parser: TargetPatternParser,
    label_printer: LabelPrinter,
) -> Box<dyn AbstractBlazeQueryEnvironment> {
    // PORT: the receiver is the process's PACKAGE_PROGRESS (Java:
    // env.getSkyframeExecutor().getPackageProgressReceiver(), never null in Bazel).
    // Java: com/google/devtools/build/lib/runtime/commands/QueryEnvironmentBasedCommand.java:256 QueryEnvironmentBasedCommand.newQueryEnvironment
    let progress_receiver = &blaze_sky_loading::package_progress_receiver::PACKAGE_PROGRESS;
    progress_receiver.reset();
    env.reporter.post(Arc::new(
        blaze_sky_loading::package_progress_receiver::LoadingPhaseStartedEvent::new(
            progress_receiver,
        ),
    ));

    // Java: com/google/devtools/build/lib/query2/QueryEnvironmentFactory.java:43 QueryEnvironmentFactory.create
    // Java: com/google/devtools/build/lib/query2/QueryEnvironmentFactory.java:110 QueryEnvironmentFactory.canUseSkyQuery
    // (strictScope is true and the label filter is Rule.ALL_LABELS here.)
    if !ordered_results
        && !universe_scope.is_empty()
        && let (Some(graph_factory), Some(package_path)) = (&env.graph_factory, &env.package_path)
    {
        Box::new(crate::sky_query::SkyQueryEnvironment::new(
            keep_going,
            loading_phase_threads,
            env.query_evaluation_parallelism_level,
            env.reporter.clone(),
            settings,
            env.query_functions.clone(),
            main_repo_target_parser,
            env.relative_working_directory.clone(),
            graph_factory.clone(),
            universe_scope,
            package_path.clone(),
            label_printer,
        ))
    } else if use_graphless_query {
        Box::new(GraphlessBlazeQueryEnvironment::new(
            env.query_transitive_package_preloader.clone(),
            env.target_provider.clone(),
            env.caching_package_locator.clone(),
            env.target_pattern_preloader.clone(),
            main_repo_target_parser,
            keep_going,
            /* strict_scope= */ true,
            loading_phase_threads,
            /* label_filter= */ LabelFilter::AllLabels,
            env.reporter.clone(),
            settings,
            env.query_functions.clone(),
            label_printer,
        ))
    } else {
        Box::new(BlazeQueryEnvironment::new(
            env.query_transitive_package_preloader.clone(),
            env.target_provider.clone(),
            env.caching_package_locator.clone(),
            env.target_pattern_preloader.clone(),
            main_repo_target_parser,
            keep_going,
            /* strict_scope= */ true,
            loading_phase_threads,
            /* label_filter= */ LabelFilter::AllLabels,
            env.reporter.clone(),
            settings,
            env.query_functions.clone(),
            label_printer,
        ))
    }
}

/// The query command, which evaluates a query and outputs its result.
// Java: com/google/devtools/build/lib/runtime/commands/QueryCommand.java:76 QueryCommand.doQuery
pub fn do_query(
    query: &str,
    env: &QueryCommandEnvironment,
    query_options: &QueryOptions,
    stream_results: bool,
    formatter: &dyn OutputFormatter,
    query_env: &dyn AbstractBlazeQueryEnvironment,
) -> Result<QueryEvalResult, DetailedExitCode> {
    let mut expr = match QueryExpression::parse(query, query_env.as_query_environment()) {
        Ok(expr) => expr,
        Err(e) => {
            let message = format!(
                "Error while parsing '{}': {}",
                QueryExpression::truncate(query),
                e.get_message()
            );
            env.reporter.handle(&Event::error_at(None, message));
            return Err(failure(e.get_message(), query::Code::SyntaxError));
        }
    };

    if let Err(e) = formatter.verify_compatible(query_env, &expr) {
        env.reporter
            .handle(&Event::error(e.get_message().to_owned()));
        return Err(DetailedExitCode::of(e.get_failure_detail().clone()));
    }

    expr = query_env.transform_parsed_query(expr);

    let lexicographically_sort_output =
        query_output_utils::lexicographically_sort_output(query_options, formatter)
            && !expr.is_top_level_some_path_function();

    // There is no particular reason for the 16384 constant here, except its a multiple of the
    // gRPC buffer size. We mainly don't want to send each label individually because the output
    // stream is connected to gRPC, and every write gets converted to one gRPC call.
    let out: OutputStream = if formatter.can_be_buffered() {
        Arc::new(Mutex::new(BufferedOutputStream::new(
            env.output.clone(),
            16384,
        )))
    } else {
        env.output.clone()
    };

    let callback: QueryCallback = if stream_results {
        // disableAnsiCharactersFiltering(env): PORT: UI, see the module documentation.
        let streamed_formatter = formatter
            .as_streamed_formatter()
            .expect("StreamedFormatter");
        streamed_formatter.set_options(
            query_options,
            aspect_resolver::create_resolver(
                query_options.aspect_deps,
                env.package_provider.clone(),
                env.reporter.clone(),
            ),
            env.hash_function,
        );
        streamed_formatter.set_event_handler(Some(event_handler_arc(env)));
        if lexicographically_sort_output {
            QueryCallback::Lexicographic(new_lexicographically_sorted_target_aggregator())
        } else {
            QueryCallback::Streamed(streamed_formatter.create_stream_callback(
                out.clone(),
                query_options,
                query_env,
            ))
        }
    } else {
        QueryCallback::Ordered(
            blaze_query_engine::query_util::new_ordered_aggregate_all_output_formatter_callback(
                query_env.as_query_environment(),
            ),
        )
    };

    // try { ... } finally { if (!catastrophe) out.flush(); }: every outcome below is not a
    // catastrophe, so the stream is flushed after it, and an IOException of that flush replaces
    // what the outcome returns (the outer catch, QueryCommand.java:202).
    let evaluated = match query_env.evaluate_query(&expr, callback.as_callback()) {
        Ok(result) => Ok(result),
        Err(EvaluateQueryError::Query(e)) => {
            env.reporter
                .handle(&Event::error(e.get_message().to_owned()));
            Err(finalize_blaze_command_result(ANALYSIS_FAILURE, &e))
        }
        Err(EvaluateQueryError::Interrupted(e)) => {
            let io_exception = callback.as_callback().get_io_exception();
            Err(match io_exception {
                // PORT: ClosedByInterruptException cannot occur here.
                None => report_and_create_interrupted_result(env),
                // Java passes the InterruptedException's message ("I/O error: " + null is
                // "I/O error: null"). An IOException of the formatter's processOutput is kept by
                // EmptinessSensingCallback, not by this callback, so streamed output that fails
                // to write ends in "query interrupted" (tests/query_command_test.rs).
                // Java: com/google/devtools/build/lib/runtime/commands/QueryCommand.java:170 QueryCommand.doQuery
                Some(_) => {
                    report_and_create_io_exception_result(env, e.get_message().unwrap_or("null"))
                }
            })
        }
        Err(EvaluateQueryError::Io(e)) => {
            Err(report_and_create_io_exception_result(env, &io_message(&e)))
        }
    };
    // Java: com/google/devtools/build/lib/runtime/commands/QueryCommand.java:176 QueryCommand.doQuery
    let flushed = out.lock().flush();
    if let Err(e) = flushed {
        return Err(report_and_create_flush_failure_result(
            env,
            &blaze_util::io::io_exception_message(&e),
        ));
    }
    let result = evaluated?;

    if !stream_results || lexicographically_sort_output {
        // ((AggregateAllOutputFormatterCallback<Target, ?>) callback).getResult()
        let targets = callback.get_result();
        let digraph_result = query_env
            .get_result_graph()
            .map(|graph| DigraphQueryEvalResult::new(result.clone(), graph));
        let output_result = query_output_utils::output(
            query_options,
            digraph_result.as_ref(),
            &targets,
            formatter,
            out.clone(),
            aspect_resolver::create_resolver(
                query_options.aspect_deps,
                env.package_provider.clone(),
                env.reporter.clone(),
            ),
            Some(event_handler_arc(env)),
            env.hash_function,
            query_env.get_label_printer(),
        );
        let output_failure = match output_result {
            Ok(()) => None,
            Err(blaze_query_engine::OutputFormatterError::Interrupted(_)) => {
                Some(report_and_create_interrupted_result(env))
            }
            Err(blaze_query_engine::OutputFormatterError::Io(e)) => {
                Some(report_and_create_io_exception_result(env, &io_message(&e)))
            }
        };
        // finally { out.flush(); }: an IOException of the flush replaces the outcome above.
        // Java: com/google/devtools/build/lib/runtime/commands/QueryCommand.java:199 QueryCommand.doQuery
        let flushed = out.lock().flush();
        if let Err(e) = flushed {
            return Err(report_and_create_flush_failure_result(
                env,
                &blaze_util::io::io_exception_message(&e),
            ));
        }
        if let Some(failure) = output_failure {
            return Err(failure);
        }
    }

    Ok(result)
}

/// `IOException.getMessage()`: the error's text without std's ` (os error N)` suffix.
fn io_message(e: &IoException) -> String {
    blaze_util::io::io_exception_message(e)
}

fn event_handler_arc(env: &QueryCommandEnvironment) -> Arc<dyn EventHandler> {
    struct Forward(Arc<dyn ExtendedEventHandler>);
    impl EventHandler for Forward {
        fn handle(&self, event: &Event) {
            self.0.handle(event);
        }
    }
    Arc::new(Forward(env.reporter.clone()))
}

/// The callback `doQuery` evaluates into.
enum QueryCallback {
    Streamed(Box<dyn ThreadSafeOutputFormatterCallback<Target>>),
    Lexicographic(LexicographicallySortedTargetAggregator),
    Ordered(Box<dyn AggregateAllOutputFormatterCallback<Target, Vec<Target>>>),
}

impl QueryCallback {
    fn as_callback(&self) -> &dyn ThreadSafeOutputFormatterCallback<Target> {
        match self {
            QueryCallback::Streamed(c) => &**c,
            QueryCallback::Lexicographic(c) => c,
            QueryCallback::Ordered(c) => &**c,
        }
    }

    fn get_result(&self) -> Vec<Target> {
        match self {
            QueryCallback::Streamed(_) => {
                panic!("ClassCastException: not an AggregateAllOutputFormatterCallback")
            }
            QueryCallback::Lexicographic(c) => c.get_result(),
            QueryCallback::Ordered(c) => c.get_result(),
        }
    }
}

// Java: com/google/devtools/build/lib/runtime/commands/QueryCommand.java:219 QueryCommand.reportAndCreateFlushFailureResult
fn report_and_create_flush_failure_result(
    env: &QueryCommandEnvironment,
    e: &str,
) -> DetailedExitCode {
    let message = format!("Failed to flush query results: {e}");
    env.reporter.handle(&Event::error(message.clone()));
    failure(message, query::Code::QueryResultsFlushFailure)
}

// Java: com/google/devtools/build/lib/runtime/commands/QueryCommand.java:231 QueryCommand.reportAndCreateInterruptedResult
fn report_and_create_interrupted_result(env: &QueryCommandEnvironment) -> DetailedExitCode {
    let message = "query interrupted";
    env.reporter.handle(&Event::error(message));
    interrupted_detailed_exit_code(message)
}

// Java: com/google/devtools/build/lib/runtime/commands/QueryCommand.java:239 QueryCommand.reportAndCreateIOExceptionResult
fn report_and_create_io_exception_result(
    env: &QueryCommandEnvironment,
    message: &str,
) -> DetailedExitCode {
    let prefixed_message = format!("I/O error: {message}");
    env.reporter.handle(&Event::error(prefixed_message.clone()));
    failure(prefixed_message, query::Code::OutputFormatterIoException)
}

// Java: com/google/devtools/build/lib/runtime/commands/QueryCommand.java:251 QueryCommand.finalizeBlazeCommandResult
fn finalize_blaze_command_result(exit_code: i32, e: &QueryException) -> DetailedExitCode {
    DetailedExitCode::of_exit_code(exit_code, e.get_failure_detail().clone())
}

/// `java.io.BufferedOutputStream` over the query output stream: bytes reach the stream when the
/// buffer has no room left, when one write is at least the buffer's size, and on `flush`; a
/// failed write keeps the buffered bytes.
// Java (JDK): java/io/BufferedOutputStream.java BufferedOutputStream
struct BufferedOutputStream {
    out: OutputStream,
    buf: Vec<u8>,
    size: usize,
}

impl BufferedOutputStream {
    // Java (JDK): java/io/BufferedOutputStream.java BufferedOutputStream.<init>(OutputStream, int)
    fn new(out: OutputStream, size: usize) -> BufferedOutputStream {
        BufferedOutputStream {
            out,
            buf: Vec::with_capacity(size),
            size,
        }
    }

    /// Flush the internal buffer (`count = 0` only after a successful write).
    // Java (JDK): java/io/BufferedOutputStream.java BufferedOutputStream.flushBuffer
    fn flush_buffer(&mut self) -> std::io::Result<()> {
        if !self.buf.is_empty() {
            self.out.lock().write_all(&self.buf)?;
            self.buf.clear();
        }
        Ok(())
    }
}

impl std::io::Write for BufferedOutputStream {
    // Java (JDK): java/io/BufferedOutputStream.java BufferedOutputStream.write(byte[], int, int)
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if b.len() >= self.size {
            // One write of at least the buffer's size: empty the buffer, then pass the bytes on
            // unbuffered (a chain of buffered streams then copies them only once).
            self.flush_buffer()?;
            self.out.lock().write_all(b)?;
            return Ok(b.len());
        }
        if b.len() > self.size - self.buf.len() {
            self.flush_buffer()?;
        }
        self.buf.extend_from_slice(b);
        Ok(b.len())
    }

    // Java (JDK): java/io/BufferedOutputStream.java BufferedOutputStream.flush
    fn flush(&mut self) -> std::io::Result<()> {
        self.flush_buffer()?;
        self.out.lock().flush()
    }
}

/// A shared, in-memory output stream (for tests and the dev binary).
pub fn new_output_stream<W: std::io::Write + Send + 'static>(w: W) -> OutputStream {
    Arc::new(Mutex::new(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The name, not only the number: the oracle's server log for `query --keep_going` over a
    /// package with a syntax error says `Exit status was
    /// DetailedExitCode{exitCode=PARTIAL_ANALYSIS_FAILURE, ...` (Bazel 9.3.2, 2026-12-13,
    /// ~/.cache/blaze/work/query-6/dp2-broken-oracle-server.log:44); Blaze's said TESTS_FAILED.
    #[test]
    fn partial_failure_result_is_partial_analysis_failure() {
        let result = partial_failure_result(FailureDetail::default());
        assert_eq!(
            result.get_exit_code_value().name(),
            "PARTIAL_ANALYSIS_FAILURE"
        );
        assert_eq!(result.get_exit_code(), 3);
    }

    // Java prints `e.getMessage()` of the IOException in "I/O error: ..." and "Failed to flush
    // query results: ..." (QueryCommand.java:170/:173/:197/:221): the OS error's text, without
    // an error number.
    #[test]
    fn io_message_is_the_io_exception_message() {
        assert_eq!(
            io_message(&Arc::new(std::io::Error::from_raw_os_error(32))),
            "Broken pipe"
        );
        assert_eq!(
            io_message(&Arc::new(std::io::Error::other("stream closed"))),
            "stream closed"
        );
    }
}
