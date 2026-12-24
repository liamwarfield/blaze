//! Port of `buildtool/AqueryProcessor.java` (the post-analysis query path and `--skyframe_state`)
//! and `SequencedSkyframeExecutor.dumpSkyframeState`.

use std::sync::Arc;

use blaze_actions::skyframe::actiongraph::v2::action_graph_dump::{
    ActionGraphDump, ActionGraphDumpError, AqueryActionFilter as AqueryActionFilterTrait,
    DumpedRuleTarget, DumpedTarget,
};
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_protos::failure_details::{ActionQuery, FailureDetail, action_query, failure_detail};

use blaze_cmdline::TargetPatternParser;
use blaze_events::ExtendedEventHandler;
use blaze_optdefs::command::aquery_options::AqueryOptions;
use blaze_query::query::output::output_formatter::OutputStream;
use blaze_query_engine::regex_filter_expression::compile_java_pattern;
use blaze_query_engine::{ArgumentType, FunctionExpression, QueryExpression};
use blaze_sky_top::build_tool::{AnalysisPostProcessor, BuildRequest, BuildToolError};
use blaze_sky_top::build_view::AnalysisResult;
use blaze_sky_top::skyframe_executor::SkyframeExecutor;

use crate::aquery;
use crate::aquery::action_graph_proto_output_formatter_callback::{
    AqueryOutputHandlerRef, RootCause, ShutdownOnDrop, StreamedConsumingOutputHandler,
    TaskException, get_root_cause, run_tasks_with_consumer, throw_unchecked,
};
use crate::aquery::action_graph_query_environment::{
    ActionGraphQueryEnvironment, aquery_functions, new_action_graph_query_environment,
};
use crate::aquery::aquery_action_filter::AqueryActionFilter;
use crate::buildtool::post_analysis_query_processor::{
    before_post_analysis_query, do_post_analysis_query, get_transitive_configurations,
    handle_post_analysis_query_result,
};
use crate::cquery::cquery_options::CommonQueryOptionsView;
use crate::post_analysis_query_environment::TopLevelConfigurations;

/// Custom exception class for aquery filtering.
// Java: com/google/devtools/build/lib/buildtool/AqueryProcessor.java:251 AqueryProcessor.AqueryActionFilterException
#[derive(Debug, Clone, thiserror::Error)]
#[error("{0}")]
pub struct AqueryActionFilterException(pub String);

/// Performs `aquery` processing.
// Java: com/google/devtools/build/lib/buildtool/AqueryProcessor.java:62 AqueryProcessor
pub struct AqueryProcessor {
    query_expression: Option<QueryExpression>,
    main_repo_target_parser: TargetPatternParser,
    action_filters: AqueryActionFilter,
    aquery_options: AqueryOptions,
    reporter: Arc<dyn ExtendedEventHandler>,
    /// `env.getReporter().getOutErr().getOutputStream()` and `env.getWorkingDirectory()`, for
    /// the `QueryRuntimeHelper`.
    output: OutputStream,
    working_directory: blaze_vfs::Path,
    /// `env.getSkyframeExecutor().tracksStateForIncrementality()`.
    tracks_state_for_incrementality: bool,
}

impl AqueryProcessor {
    // Java: com/google/devtools/build/lib/buildtool/AqueryProcessor.java:65 AqueryProcessor.<init>
    pub fn new(
        query_expression: Option<QueryExpression>,
        main_repo_target_parser: TargetPatternParser,
        aquery_options: AqueryOptions,
        reporter: Arc<dyn ExtendedEventHandler>,
        output: OutputStream,
        working_directory: blaze_vfs::Path,
        tracks_state_for_incrementality: bool,
    ) -> Result<Self, AqueryActionFilterException> {
        let action_filters = build_action_filters(query_expression.as_ref())?;
        Ok(AqueryProcessor {
            query_expression,
            main_repo_target_parser,
            action_filters,
            aquery_options,
            reporter,
            output,
            working_directory,
            tracks_state_for_incrementality,
        })
    }

    /// Outputs the current action graph from Skyframe.
    // Java: com/google/devtools/build/lib/buildtool/AqueryProcessor.java:78 AqueryProcessor.dumpActionGraphFromSkyframe
    pub fn dump_action_graph_from_skyframe(
        &self,
        skyframe_executor: &SkyframeExecutor,
    ) -> blaze_query_engine::DetailedExitCode {
        // Java: com/google/devtools/build/lib/buildtool/AqueryProcessor.java:73 AqueryProcessor.getQueryOptions
        // (env.getOptions().getOptions(AqueryOptions.class), passed to the constructor here).
        let aquery_options = &self.aquery_options;
        // env.getRuntime().getQueryRuntimeHelperFactory().create(env, aqueryOptions)
        let output = match blaze_query::query::output::query_runtime_helper::create(
            &self.output,
            &self.working_directory,
            &aquery_options.output_file,
        ) {
            Ok(output) => output,
            Err(e) => {
                self.reporter
                    .handle(&blaze_events::Event::error(e.get_message().to_owned()));
                return blaze_query_engine::DetailedExitCode::of(e.get_failure_detail());
            }
        };

        let output_type = match blaze_actions::skyframe::actiongraph::v2::aquery_output_handler::OutputType::from_string(
            &aquery_options.output_format,
        ) {
            Ok(t) => t,
            Err(e) => {
                let message = format!(
                    "--skyframe_state must be used with --output=proto|textproto|jsonproto. {e}"
                );
                self.reporter
                    .handle(&blaze_events::Event::error(message.clone()));
                return get_failure_result(&message, action_query::Code::SkyframeStatePrereqUnmet);
            }
        };
        let aquery_output_handler =
            crate::aquery::action_graph_proto_output_formatter_callback::construct_aquery_output_handler(
                output_type,
                output.clone(),
            );
        let result = (|| -> Result<(), ActionGraphDumpError> {
            // PORT: Java's dump keeps the filter object it is given (ActionGraphDump.java:71);
            // the dump's tasks outlive a borrow, so it gets a shared copy of the (immutable)
            // filter.
            let action_filters: Arc<dyn AqueryActionFilterTrait + Send + Sync> =
                Arc::new(self.action_filters.clone());
            let action_graph_dump = Arc::new(ActionGraphDump::new(
                aquery_options.include_commandline,
                aquery_options.include_artifacts,
                aquery_options.include_pruned_inputs,
                Some(action_filters),
                aquery_options.include_param_files,
                aquery_options.include_file_write_contents,
                aquery_output_handler.as_output_handler(),
            ));
            let dumped = dump_action_graph(
                skyframe_executor,
                &aquery_output_handler,
                &action_graph_dump,
            );
            drop(action_graph_dump);
            // try (AqueryOutputHandler aqueryOutputHandler = ...): the handler is closed whether
            // the dump ended normally or threw, before the outer try's catch clauses report the
            // error (:113-128). The dump's exception wins; close's is then suppressed into it.
            // Java: com/google/devtools/build/lib/buildtool/AqueryProcessor.java:88 AqueryProcessor.dumpActionGraphFromSkyframe
            let closed = aquery_output_handler.close();
            dumped?;
            closed?;
            Ok(())
        })();
        let flushed = output.lock().flush();
        match result.and(flushed.map_err(ActionGraphDumpError::Io)) {
            Ok(()) => blaze_query_engine::DetailedExitCode::success(),
            Err(ActionGraphDumpError::CommandLineExpansion(m)) => {
                let message = format!("Error while parsing command: {m}");
                self.reporter
                    .handle(&blaze_events::Event::error(message.clone()));
                get_failure_result(&message, action_query::Code::CommandLineExpansionFailure)
            }
            // catch (TemplateExpansionException e) at AqueryProcessor.java:117-120: the message is
            // `e.getMessage()`, the user-visible message `dumpSingleAction` gives the exception for
            // a substitution's EvalException at ActionGraphDump.java:290 ("Failed to expand
            // template", the error's Display), not the cause's text.
            Err(e @ ActionGraphDumpError::TemplateExpansion(_)) => {
                let message = format!("Error while expanding template: {e}");
                self.reporter
                    .handle(&blaze_events::Event::error(message.clone()));
                get_failure_result(&message, action_query::Code::TemplateExpansionFailure)
            }
            Err(ActionGraphDumpError::Io(e)) => {
                let message = format!("Error while emitting output: {e}");
                self.reporter
                    .handle(&blaze_events::Event::error(message.clone()));
                get_failure_result(&message, action_query::Code::OutputFailure)
            }
            // dumpSkyframeState catches the InterruptedException of a value's dump and rethrows
            // it unchecked; nothing above catches it (the command crashes).
            // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:656 SequencedSkyframeExecutor.dumpSkyframeState
            Err(ActionGraphDumpError::Interrupted) => {
                panic!("IllegalStateException: No interruption in sequenced evaluation")
            }
        }
    }

    // Java: com/google/devtools/build/lib/buildtool/AqueryProcessor.java:146 AqueryProcessor.getQueryEnvironment
    fn get_query_environment(
        &self,
        request: &BuildRequest,
        skyframe_executor: &SkyframeExecutor,
        top_level_configurations: TopLevelConfigurations,
        transitive_configurations: indexmap::IndexMap<
            String,
            Arc<blaze_build_config::build_configuration_value::BuildConfigurationValue>,
        >,
        walkable_graph: Arc<dyn blaze_skyframe::WalkableGraph>,
    ) -> ActionGraphQueryEnvironment {
        // PORT: env.getRuntime().getQueryFunctions() is empty for Bazel.
        let extra_functions = aquery_functions();
        let starlark_semantics = skyframe_executor.get_effective_starlark_semantics();
        // queryEnvironment.setActionFilters(actionFilters): the filters are handed to the output
        // callbacks directly (get_default_output_formatters).
        new_action_graph_query_environment(
            request.keep_going,
            self.reporter.clone(),
            extra_functions,
            top_level_configurations,
            transitive_configurations,
            self.main_repo_target_parser.clone(),
            skyframe_executor.get_package_path().clone(),
            walkable_graph,
            &self.aquery_options,
            self.aquery_options.get_label_printer(
                starlark_semantics,
                self.main_repo_target_parser.get_repo_mapping().clone(),
            ),
        )
    }
}

/// Return the action filters in the form { inputs: <pattern>, outputs: <pattern>, ... }.
///
/// Fails if an aquery filter function is preceded by any other function types.
// Java: com/google/devtools/build/lib/buildtool/AqueryProcessor.java:190 AqueryProcessor.buildActionFilters
fn build_action_filters(
    query_expression: Option<&QueryExpression>,
) -> Result<AqueryActionFilter, AqueryActionFilterException> {
    let mut action_filters_builder = AqueryActionFilter::builder();

    let Some(QueryExpression::Function(function_expression)) = query_expression else {
        return Ok(action_filters_builder.build());
    };

    let mut function_expression_optional: Option<Arc<FunctionExpression>> =
        Some(function_expression.clone());

    let mut non_aquery_filter_function_expression: Option<Arc<FunctionExpression>> = None;

    // Unwrap the function layers
    // Validate that aquery filter functions (inputs, outputs, mnemonics) are not preceded by any
    // other function types
    while let Some(function_expression) = function_expression_optional {
        let function_name = function_expression.get_function().get_name();
        // PORT: Java tests `getFunction() instanceof ActionFilterFunction`; the aquery functions
        // map holds exactly the three ActionFilterFunctions under these names.
        if is_action_filter_function(&function_name) {
            if let Some(non_aquery) = &non_aquery_filter_function_expression {
                return Err(AqueryActionFilterException(format!(
                    "aquery filter functions (inputs, outputs, mnemonic) produce actions, and \
                     therefore can't be the input of other function types: {}",
                    non_aquery.get_function().get_name()
                )));
            }

            let pattern_string = function_expression.get_args()[0].get_word();
            match compile_java_pattern(pattern_string) {
                Ok(pattern) => {
                    action_filters_builder.put(&function_name, pattern);
                }
                Err(e) => {
                    return Err(AqueryActionFilterException(format!(
                        "Wrong query syntax: {}",
                        e
                    )));
                }
            }
        } else {
            non_aquery_filter_function_expression = Some(function_expression.clone());
        }

        function_expression_optional = get_next_function_expression(&function_expression);
    }

    Ok(action_filters_builder.build())
}

fn is_action_filter_function(name: &str) -> bool {
    matches!(name, "inputs" | "outputs" | "mnemonic")
}

/// Unwrap input `function_expression` to get the next FunctionExpression in the query.
// Java: com/google/devtools/build/lib/buildtool/AqueryProcessor.java:239 AqueryProcessor.getNextFunctionExpression
fn get_next_function_expression(
    function_expression: &FunctionExpression,
) -> Option<Arc<FunctionExpression>> {
    for arg in function_expression.get_args() {
        if arg.get_type() == ArgumentType::Expression {
            if let QueryExpression::Function(f) = arg.get_expression() {
                return Some(f.clone());
            }
        }
    }
    None
}

impl AnalysisPostProcessor for AqueryProcessor {
    // Java: com/google/devtools/build/lib/buildtool/PostAnalysisQueryProcessor.java:72 PostAnalysisQueryProcessor.process
    fn process(
        &self,
        request: &BuildRequest,
        skyframe_executor: &SkyframeExecutor,
        analysis_result: &AnalysisResult,
    ) -> Result<(), BuildToolError> {
        let Some(query_expression) = &self.query_expression else {
            return Ok(());
        };
        before_post_analysis_query(
            self.tracks_state_for_incrementality,
            Some((skyframe_executor, self.reporter.clone())),
        )?;

        // doPostAnalysisQuery
        let walkable_graph = skyframe_executor.get_walkable_graph();
        let transitive_configurations = get_transitive_configurations(
            &skyframe_executor.get_transitive_configuration_keys(),
            &*walkable_graph,
        );
        let env = self.get_query_environment(
            request,
            skyframe_executor,
            TopLevelConfigurations::new(analysis_result.get_top_level_targets_with_configs()),
            transitive_configurations,
            walkable_graph,
        );
        // env.getRuntime().getQueryRuntimeHelperFactory().create(env, getQueryOptions(env))
        let query_output = super::post_analysis_query_processor::create_query_runtime_helper(
            &self.output,
            &self.working_directory,
            &self.aquery_options.output_file,
        )?;
        let callbacks = aquery::get_default_output_formatters(
            &env,
            &self.aquery_options,
            self.reporter.clone(),
            query_output,
            &self.action_filters,
        );
        let result = do_post_analysis_query(
            &env,
            &callbacks,
            &self.aquery_options.output_format,
            query_expression,
            &self.reporter,
        );
        handle_post_analysis_query_result(result, request.keep_going, &self.reporter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_expression_has_no_filters() {
        let filters = build_action_filters(None).unwrap();
        assert!(!filters.has_filter_for_function("mnemonic"));
    }

    use blaze_actions::skyframe::actiongraph::v2::aquery_output_handler::{
        AqueryOutputHandler, OutputType,
    };
    use blaze_query::query::output::output_formatter::OutputStream;
    use blaze_util::concurrent::blocking_queue::LinkedBlockingQueue;
    use blaze_util::concurrent::fork_join_pool::Callable;
    use std::time::Duration;

    fn text_handler() -> (
        Arc<parking_lot::Mutex<Vec<u8>>>,
        Arc<StreamedConsumingOutputHandler>,
    ) {
        let sink = Arc::new(parking_lot::Mutex::new(Vec::<u8>::new()));
        let out: OutputStream = sink.clone();
        let handler = Arc::new(StreamedConsumingOutputHandler::new(
            OutputType::TEXT,
            out,
            Box::new(LinkedBlockingQueue::with_capacity(64)),
        ));
        (sink, handler)
    }

    fn task(
        f: impl FnOnce() -> Result<(), TaskException> + Send + 'static,
    ) -> Callable<Result<(), TaskException>> {
        Box::new(f)
    }

    #[test]
    fn blaze_only_skyframe_state_interrupted_exception_sets_the_flag_and_returns() {
        let (_sink, h) = text_handler();
        let result =
            run_skyframe_state_tasks(&h, 4, vec![task(|| Err(TaskException::Interrupted))]);
        assert!(result.is_ok());
        assert!(blaze_util::thread_interrupt::interrupted());
    }

    #[test]
    fn blaze_only_skyframe_state_command_line_expansion_exception_is_thrown() {
        let (_sink, h) = text_handler();
        let result = run_skyframe_state_tasks(
            &h,
            4,
            vec![task(|| {
                Err(TaskException::CommandLineExpansion(
                    "bad command line".to_owned(),
                ))
            })],
        );
        match result {
            Err(ActionGraphDumpError::CommandLineExpansion(m)) => assert_eq!(m, "bad command line"),
            other => panic!("expected the CommandLineExpansionException, got {other:?}"),
        }
    }

    #[test]
    fn blaze_only_skyframe_state_io_exception_keeps_its_errno() {
        let (_sink, h) = text_handler();
        let result = run_skyframe_state_tasks(
            &h,
            4,
            vec![task(|| {
                Err(TaskException::Io(Arc::new(
                    std::io::Error::from_raw_os_error(libc::EPIPE),
                )))
            })],
        );
        match result {
            Err(ActionGraphDumpError::Io(e)) => assert_eq!(e.raw_os_error(), Some(libc::EPIPE)),
            other => panic!("expected the IOException, got {other:?}"),
        }
    }

    // Not oracle-checked: no oracle record of a failing `map_each` substitution under
    // `--skyframe_state` was made. The text is Java's (SequencedSkyframeExecutor.java:621): the
    // root cause of a TemplateExpansionException is its EvalException, which :616-620 do not name.
    #[test]
    #[should_panic(expected = "IllegalStateException: Unexpected exception type: ")]
    fn blaze_only_skyframe_state_template_expansion_exception_is_unexpected() {
        let (_sink, h) = text_handler();
        let _ = run_skyframe_state_tasks(
            &h,
            4,
            vec![task(|| {
                Err(TaskException::TemplateExpansion(
                    "map_each failed".to_owned(),
                ))
            })],
        );
    }

    // Review F1: with one slot the consumer holds the only worker while it waits in take; Java's
    // queue wait goes through the pool's managed block, which starts a spare worker.
    #[test]
    fn blaze_only_skyframe_state_one_slot_pool_prints_the_output() {
        let (sink, h) = text_handler();
        let producer = h.clone();
        let consumer_side = h.clone();
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = run_skyframe_state_tasks(
                &consumer_side,
                1,
                vec![task(move || {
                    producer.output_artifact(blaze_protos::analysis::Artifact {
                        id: 1,
                        ..Default::default()
                    });
                    Ok(())
                })],
            );
            let _ = send.send(result.is_ok());
        });
        assert!(
            receive
                .recv_timeout(Duration::from_secs(120))
                .expect("the dump did not finish: the pool hangs")
        );
        h.close().unwrap();
        // Not oracle-checked: the text is written from the Java, PrintTask.java:134 with the
        // artifact in protobuf's text format.
        assert_eq!(
            String::from_utf8(sink.lock().clone()).unwrap(),
            "artifacts {\nid: 1\n}\n"
        );
    }

    // Review N1: the product's queue at one processor holds two tasks
    // (ActionGraphProtoOutputFormatterCallback.java:51), and one action gives more messages
    // than that, so the task waits in put and the consumer in take, in turn, on one slot.
    #[test]
    fn blaze_only_skyframe_state_one_slot_pool_with_a_full_queue_prints_every_message_in_order() {
        let sink = Arc::new(parking_lot::Mutex::new(Vec::<u8>::new()));
        let out: OutputStream = sink.clone();
        let h = Arc::new(StreamedConsumingOutputHandler::new(
            OutputType::BINARY,
            out,
            Box::new(LinkedBlockingQueue::with_capacity(2)),
        ));
        let producer = h.clone();
        let consumer_side = h.clone();
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = run_skyframe_state_tasks(
                &consumer_side,
                1,
                vec![task(move || {
                    for id in 1..=10 {
                        producer.output_artifact(blaze_protos::analysis::Artifact {
                            id,
                            ..Default::default()
                        });
                    }
                    Ok(())
                })],
            );
            let _ = send.send(result.is_ok());
        });
        assert!(
            receive
                .recv_timeout(Duration::from_secs(120))
                .expect("the dump did not finish: the pool hangs")
        );
        h.close().unwrap();
        // Not oracle-checked: the bytes are written from Java's ProtoPrintTask.print
        // (PrintTask.java:59-61): the tag of field 1 with wire type 2 (0x0a), the length (2),
        // then the artifact's field 1 as a varint (0x08, id).
        let expected: Vec<u8> = (1..=10u8).flat_map(|id| [0x0a, 0x02, 0x08, id]).collect();
        assert_eq!(*sink.lock(), expected);
    }
}

// Java: com/google/devtools/build/lib/buildtool/AqueryProcessor.java:257 AqueryProcessor.getFailureResult
fn get_failure_result(
    message: &str,
    detailed_code: action_query::Code,
) -> blaze_query_engine::DetailedExitCode {
    blaze_query_engine::DetailedExitCode::of(FailureDetail {
        message: message.to_owned(),
        category: Some(failure_detail::Category::ActionQuery(ActionQuery {
            code: detailed_code as i32,
        })),
    })
}

/// Dumps the action graph of every done configured target and aspect of the graph.
// Java: com/google/devtools/build/lib/buildtool/AqueryProcessor.java:131 AqueryProcessor.dumpActionGraph
pub fn dump_action_graph(
    skyframe_executor: &SkyframeExecutor,
    aquery_output_handler: &AqueryOutputHandlerRef,
    action_graph_dump: &Arc<ActionGraphDump>,
) -> Result<(), ActionGraphDumpError> {
    if let Some(aquery_consuming_output_handler) = aquery_output_handler.as_consuming() {
        dump_skyframe_state_in_parallel(
            skyframe_executor,
            action_graph_dump,
            aquery_consuming_output_handler,
        )
    } else {
        dump_skyframe_state(skyframe_executor, action_graph_dump)
    }
}

/// The keys of the done values that can be dumped (configured targets and aspects), in the
/// order the dumps visit them.
///
/// PORT: java-hash-order, not reproduced. Java iterates memoizingEvaluator.getDoneValues(), the
/// entries of the in-memory graph's ConcurrentHashMap in its table order, which depends on the
/// table's size (every key of the graph, past commands included) and on the hashCode of every
/// key class; Blaze's graph is hashed with RandomState. So the keys that can be dumped are
/// visited sorted by their Java toString (their Debug form), which makes the order of the
/// messages and their ids the same for every run of the same graph in `dump_skyframe_state`.
/// The order and ids differ from Bazel's when several targets have actions. In
/// `dump_skyframe_state_in_parallel` the tasks run in parallel, so the order of their messages
/// is not fixed in Java either.
fn dump_keys(skyframe_executor: &SkyframeExecutor) -> Vec<blaze_skyframe::SkyKey> {
    let evaluator = skyframe_executor.get_evaluator();
    let mut keys: Vec<(String, blaze_skyframe::SkyKey)> = evaluator
        .get_all_keys_for_testing()
        .into_iter()
        .filter(|key| {
            key.downcast::<blaze_analysis::configured_target_key::ConfiguredTargetKey>()
                .is_some()
                || key
                    .downcast::<blaze_analysis::aspect_key_creator::AspectKey>()
                    .is_some()
        })
        .map(|key| (format!("{key:?}"), key))
        .collect();
    keys.sort_by(|a, b| a.0.cmp(&b.0));
    keys.into_iter().map(|(_, key)| key).collect()
}

/// `configuredTarget.getConfiguredTarget().getLookupKey().equals(key)`, then
/// `actionGraphDump.dumpConfiguredTarget(configuredTarget)` for a `RuleConfiguredTargetValue`.
fn dump_rule_configured_target_value(
    action_graph_dump: &ActionGraphDump,
    key: &blaze_skyframe::SkyKey,
    configured_target_value: &blaze_analysis::configured_target_value::ConfiguredTargetValue,
) -> Result<(), ActionGraphDumpError> {
    let configured_target = &configured_target_value.get_configured_target();
    // Only dumps the value for non-delegating keys.
    let lookup_key = configured_target
        .get_lookup_key()
        .as_any()
        .downcast_ref::<blaze_analysis::configured_target_key::ConfiguredTargetKey>();
    if lookup_key.is_some()
        && lookup_key
            == key.downcast::<blaze_analysis::configured_target_key::ConfiguredTargetKey>()
    {
        let actions: Vec<Arc<dyn blaze_actions::Action>> =
            configured_target_value.get_actions().to_vec();
        action_graph_dump.dump_configured_target(&dumped_target(configured_target), &actions)?;
    }
    Ok(())
}

/// `actionGraphDump.dumpAspect(aspectValue, configuredTargetValue)`; a missing base value is
/// the `NullPointerException` of `configuredTargetValue.getConfiguredTarget()`.
fn dump_aspect_value(
    action_graph_dump: &ActionGraphDump,
    aspect_value: &blaze_analysis::aspect_value::AspectValue,
    configured_target_value: Option<
        &blaze_analysis::configured_target_value::ConfiguredTargetValue,
    >,
) -> Result<(), ActionGraphDumpError> {
    let configured_target_value = configured_target_value
        .expect("NullPointerException: the base configured target of an aspect");
    let actions: Vec<Arc<dyn blaze_actions::Action>> = aspect_value.get_actions().to_vec();
    action_graph_dump.dump_aspect(
        Some(&actions),
        &dumped_target(&configured_target_value.get_configured_target()),
    )
}

/// `(ConfiguredTargetValue) memoizingEvaluator.getExistingValue(aspectKey
/// .getBaseConfiguredTargetKey())`: `None` for a missing value.
fn get_base_configured_target_value(
    skyframe_executor: &SkyframeExecutor,
    aspect_key: &blaze_analysis::aspect_key_creator::AspectKey,
) -> Option<blaze_skyframe::SkyValue> {
    let value =
        skyframe_executor
            .get_evaluator()
            .get_existing_value(&blaze_skyframe::SkyKey::new(
                aspect_key.get_base_configured_target_key().clone(),
            ))?;
    // The cast.
    value
        .downcast_ref::<blaze_analysis::configured_target_value::ConfiguredTargetValue>()
        .expect("ClassCastException: ConfiguredTargetValue");
    Some(value)
}

fn as_configured_target_value(
    value: &blaze_skyframe::SkyValue,
) -> &blaze_analysis::configured_target_value::ConfiguredTargetValue {
    value
        .downcast_ref::<blaze_analysis::configured_target_value::ConfiguredTargetValue>()
        .expect("ClassCastException: ConfiguredTargetValue")
}

/// An `IOException` thrown again: the same message, and the same errno for an OS error (which
/// `java_io_message` reads).
fn io_exception_from_shared(e: &Arc<std::io::Error>) -> std::io::Error {
    match e.raw_os_error() {
        Some(errno) => std::io::Error::from_raw_os_error(errno),
        None => std::io::Error::new(e.kind(), e.clone()),
    }
}

// Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:564 SequencedSkyframeExecutor.dumpSkyframeStateInParallel
fn dump_skyframe_state_in_parallel(
    skyframe_executor: &SkyframeExecutor,
    action_graph_dump: &Arc<ActionGraphDump>,
    aquery_consuming_output_handler: &StreamedConsumingOutputHandler,
) -> Result<(), ActionGraphDumpError> {
    let mut tasks: Vec<
        blaze_util::concurrent::fork_join_pool::Callable<Result<(), TaskException>>,
    > = Vec::new();
    let evaluator = skyframe_executor.get_evaluator();
    for key in dump_keys(skyframe_executor) {
        let Some(sky_value) = evaluator.get_existing_value(&key) else {
            // The skyValue may be null in case analysis of the previous build failed.
            continue;
        };
        let is_rule_configured_target_value = sky_value
            .downcast_ref::<blaze_analysis::configured_target_value::ConfiguredTargetValue>()
            .is_some_and(|v| matches!(v.get_configured_target(), ConfiguredTarget::Rule(_)));
        if is_rule_configured_target_value {
            let action_graph_dump = action_graph_dump.clone();
            tasks.push(Box::new(move || {
                dump_rule_configured_target_value(
                    &action_graph_dump,
                    &key,
                    as_configured_target_value(&sky_value),
                )
                .map_err(TaskException::from)
            }));
        } else if let Some(aspect_key) =
            key.downcast::<blaze_analysis::aspect_key_creator::AspectKey>()
        {
            // AspectValue aspectValue = (AspectValue) skyValue;
            sky_value
                .downcast_ref::<blaze_analysis::aspect_value::AspectValue>()
                .expect("ClassCastException: AspectValue");
            let configured_target_value =
                get_base_configured_target_value(skyframe_executor, aspect_key);
            let action_graph_dump = action_graph_dump.clone();
            tasks.push(Box::new(move || {
                let aspect_value = sky_value
                    .downcast_ref::<blaze_analysis::aspect_value::AspectValue>()
                    .expect("ClassCastException: AspectValue");
                dump_aspect_value(
                    &action_graph_dump,
                    aspect_value,
                    configured_target_value
                        .as_ref()
                        .map(as_configured_target_value),
                )
                .map_err(TaskException::from)
            }));
        }
    }
    run_skyframe_state_tasks(
        aquery_consuming_output_handler,
        blaze_optdefs::common::local_host_capacity::available_processors() as usize,
        tasks,
    )
}

/// `dumpSkyframeStateInParallel` from the pool on (SequencedSkyframeExecutor.java:601-627): the
/// pool "action-graph-dump" of `parallelism` slots (Java passes `availableProcessors()`), the tasks
/// through the consumer, the catch block's mapping of what they threw, and the outer catch of
/// an `InterruptedException`, which sets the thread's interrupt flag and returns normally
/// (:625-626).
fn run_skyframe_state_tasks(
    aquery_consuming_output_handler: &StreamedConsumingOutputHandler,
    parallelism: usize,
    tasks: Vec<blaze_util::concurrent::fork_join_pool::Callable<Result<(), TaskException>>>,
) -> Result<(), ActionGraphDumpError> {
    let executor = blaze_util::concurrent::named_fork_join_pool::new_named_pool(
        "action-graph-dump",
        parallelism,
    );
    let _finally = ShutdownOnDrop(executor.clone());
    let interrupted = || {
        blaze_util::thread_interrupt::ThreadInterrupt::current().interrupt();
        Ok(())
    };
    let failure =
        match run_tasks_with_consumer(&executor, aquery_consuming_output_handler, move || tasks) {
            Ok(None) => return Ok(()),
            Ok(Some(failure)) => failure,
            Err(_) => return interrupted(),
        };
    // catch (ExecutionException e): stopConsumer(true) at SequencedSkyframeExecutor.java:614.
    if aquery_consuming_output_handler
        .stop_consumer(/* discard_remaining_tasks= */ true)
        .is_err()
    {
        return interrupted();
    }
    // Throwables.getRootCause(e) (SequencedSkyframeExecutor.java:615); a
    // TemplateExpansionException cannot be the root cause, so throwIfInstanceOf(cause,
    // TemplateExpansionException.class) (:617) never throws (see get_root_cause).
    let cause = get_root_cause(failure);
    // SequencedSkyframeExecutor.java:616: throwIfInstanceOf(cause, CommandLineExpansionException.class).
    if let RootCause::CommandLineExpansion(message) = &cause {
        return Err(ActionGraphDumpError::CommandLineExpansion(message.clone()));
    }
    // SequencedSkyframeExecutor.java:618: throwIfInstanceOf(cause, IOException.class).
    if let RootCause::Io(e) = &cause {
        return Err(ActionGraphDumpError::Io(io_exception_from_shared(e)));
    }
    // SequencedSkyframeExecutor.java:619: throwIfInstanceOf(cause, InterruptedException.class),
    // caught by the outer catch.
    if let RootCause::Interrupted = &cause {
        return interrupted();
    }
    // SequencedSkyframeExecutor.java:620: throwIfUnchecked(cause).
    if let RootCause::Unchecked(c) = cause {
        throw_unchecked(c);
    }
    // SequencedSkyframeExecutor.java:621.
    panic!("IllegalStateException: Unexpected exception type: ")
}

// Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:631 SequencedSkyframeExecutor.dumpSkyframeState
fn dump_skyframe_state(
    skyframe_executor: &SkyframeExecutor,
    action_graph_dump: &ActionGraphDump,
) -> Result<(), ActionGraphDumpError> {
    let evaluator = skyframe_executor.get_evaluator();
    for key in dump_keys(skyframe_executor) {
        let Some(sky_value) = evaluator.get_existing_value(&key) else {
            // The skyValue may be null in case analysis of the previous build failed.
            continue;
        };
        if let Some(configured_target_value) =
            sky_value
                .downcast_ref::<blaze_analysis::configured_target_value::ConfiguredTargetValue>()
        {
            // RuleConfiguredTargetValue
            if !matches!(
                configured_target_value.get_configured_target(),
                ConfiguredTarget::Rule(_)
            ) {
                continue;
            }
            dump_rule_configured_target_value(action_graph_dump, &key, configured_target_value)?;
        } else if let Some(aspect_key) =
            key.downcast::<blaze_analysis::aspect_key_creator::AspectKey>()
        {
            let aspect_value = sky_value
                .downcast_ref::<blaze_analysis::aspect_value::AspectValue>()
                .expect("ClassCastException: AspectValue");
            let configured_target_value =
                get_base_configured_target_value(skyframe_executor, aspect_key);
            dump_aspect_value(
                action_graph_dump,
                aspect_value,
                configured_target_value
                    .as_ref()
                    .map(as_configured_target_value),
            )?;
        }
    }
    Ok(())
}

/// The configured target `dumpAspect` and `dumpConfiguredTarget` pass on: its `getLabel()`
/// (their filter, ActionGraphDump.java:311, :325) and its actual target (aliases dereferenced,
/// :164) when that is a rule. Nothing is checked here: `dumpSingleAction` checks the actual
/// target only for an action that passed the filters (:166), so an aspect over a file or
/// package-group base, whose `AspectValue` has no actions (AspectFunction.java:332-340), dumps
/// nothing.
// Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/ActionGraphDump.java:310 ActionGraphDump.dumpAspect
fn dumped_target(configured_target: &ConfiguredTarget) -> DumpedTarget {
    DumpedTarget {
        label: configured_target.get_label().to_string(),
        actual_rule: dumped_rule_target(&configured_target.get_actual()),
    }
}

/// The target identifier of `dumpSingleAction` (ActionGraphDump.java:167-170) for an actual
/// target that is a `RuleConfiguredTarget`; `None` for any other.
// Java: com/google/devtools/build/lib/skyframe/actiongraph/v2/ActionGraphDump.java:164 ActionGraphDump.dumpSingleAction
pub(crate) fn dumped_rule_target(actual: &ConfiguredTarget) -> Option<DumpedRuleTarget> {
    let ConfiguredTarget::Rule(rule_configured_target) = actual else {
        return None;
    };
    Some(DumpedRuleTarget {
        label: actual.get_label().to_string(),
        rule_class_string: Some(rule_configured_target.get_rule_class_string().to_owned()),
    })
}

/// `BuildTool.dumpSkyframeStateAfterBuild` (the build command's
/// `--experimental_aquery_dump_after_build_format`).
// Java: com/google/devtools/build/lib/buildtool/BuildTool.java:774 BuildTool.dumpSkyframeStateAfterBuild
pub struct DumpSkyframeStateAfterBuild {
    pub reporter: Arc<dyn ExtendedEventHandler>,
    /// `env.getOutputBase()`.
    pub output_base: blaze_vfs::Path,
    /// `besOptions.streamingLogFileUploads` (`--experimental_stream_log_file_uploads`).
    pub streaming_log_file_uploads: bool,
    /// `runtime.getBuildEventArtifactUploaderFactoryMap().select(besOptions.buildEventUploadStrategy)
    /// .create(env).startUpload(LocalFileType.PERFORMANCE_LOG, /* inputSupplier= */ null)`, made
    /// by the command, which has the uploader factories.
    pub start_streaming_upload:
        Box<dyn Fn() -> blaze_bep::buildeventstream::artifact_uploader::UploadContext>,
}

// Java: com/google/devtools/build/lib/buildtool/BuildTool.java:834 BuildTool.getDefaultOutputFileName
fn get_default_output_file_name(format: &str) -> &'static str {
    match format {
        "proto" => "aquery_dump.proto",
        "streamed_proto" => "aquery_dump.pb",
        "textproto" => "aquery_dump.textproto",
        "jsonproto" => "aquery_dump.json",
        _ => panic!("IllegalArgumentException: Unsupported format type: {format}"),
    }
}

impl blaze_sky_top::build_tool::AqueryDumpAfterBuild for DumpSkyframeStateAfterBuild {
    // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:774 BuildTool.dumpSkyframeStateAfterBuild
    fn dump_skyframe_state_after_build(
        &self,
        skyframe_executor: &SkyframeExecutor,
        _request: &BuildRequest,
        format: &str,
        output_file_path_fragment: Option<&blaze_vfs::PathFragment>,
    ) -> Result<(), String> {
        // UploadContext streamingContext = null; Path localOutputFilePath = null;
        let mut streaming_context: Option<
            blaze_bep::buildeventstream::artifact_uploader::UploadContext,
        > = None;
        let local_output_file_path: Option<blaze_vfs::Path> = match output_file_path_fragment {
            None => {
                let output_file_name = get_default_output_file_name(format);
                if self.streaming_log_file_uploads {
                    streaming_context = Some((self.start_streaming_upload)());
                    None
                } else {
                    Some(self.output_base.get_relative_str(output_file_name))
                }
            }
            Some(fragment) => Some(self.output_base.get_relative(fragment)),
        };

        match &local_output_file_path {
            Some(path) => self.reporter.handle(&blaze_events::Event::info(format!(
                "Writing aquery dump to {path}"
            ))),
            None => self
                .reporter
                .handle(&blaze_events::Event::info("Streaming aquery dump.")),
        }
        // PORT: getReporter().post(new StartingAqueryDumpAfterBuildEvent(...)) is not posted: no
        // module of Bazel subscribes to it.

        // initOutputStream(streamingContext, localOutputFilePath): the upload's stream, or the
        // file's.
        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:844 BuildTool.initOutputStream
        let output_stream: Box<dyn std::io::Write + Send> =
            match (streaming_context, &local_output_file_path) {
                (Some(context), _) => context.output_stream,
                (None, Some(local_output_file_path)) => {
                    match local_output_file_path.get_output_stream() {
                        Ok(s) => s,
                        // The file system's error already carries FileOutputStream's message,
                        // `<path> (<strerror>)` (blaze_vfs `posix_error`); a raw OS error is formatted so.
                        // `catch (IOException e) { throw new PostExecutionDumpException(e); }` takes the
                        // cause's `toString()` as its message. Oracle: "java.io.FileNotFoundException:
                        // <output base>/nodir/x.proto (No such file or directory)", "... (Is a directory)"
                        // (`~/.cache/blaze/work/query-6/starlark-file/aquery-dump.sh`).
                        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:578 BuildTool.buildTargets
                        Err(e) => {
                            let message = match e.raw_os_error() {
                                Some(errno) => format!(
                                    "{local_output_file_path} ({})",
                                    blaze_shell::java_process::strerror(errno)
                                ),
                                None => e.to_string(),
                            };
                            return Err(format!("java.io.FileNotFoundException: {message}"));
                        }
                    }
                }
                (None, None) => unreachable!("no streaming context means a local file"),
            };
        let output: OutputStream = std::sync::Arc::new(parking_lot::Mutex::new(
            std::io::BufWriter::new(output_stream),
        ));
        let output_type =
            match blaze_actions::skyframe::actiongraph::v2::aquery_output_handler::OutputType::from_string(
                format,
            ) {
                Ok(t) => t,
                Err(_) => {
                    // catch (InvalidAqueryOutputFormatException e); try-with-resources closes
                    // the output stream it opened.
                    let _ = output.lock().flush();
                    return Err(
                        "--skyframe_state must be used with --output=proto|streamed_proto|textproto|jsonproto."
                            .to_owned(),
                    );
                }
            };
        let aquery_output_handler =
            crate::aquery::action_graph_proto_output_formatter_callback::construct_aquery_output_handler(
                output_type,
                output.clone(),
            );
        let result = (|| -> Result<(), ActionGraphDumpError> {
            // These options are fixed for simplicity. We'll add more configurability if the need
            // arises.
            let action_graph_dump = Arc::new(ActionGraphDump::new(
                /* include_action_cmd_line= */ false,
                /* include_artifacts= */ true,
                /* include_pruned_inputs= */ true,
                /* action_filters= */ None,
                /* include_param_files= */ false,
                /* include_file_write_contents= */ false,
                aquery_output_handler.as_output_handler(),
            ));
            let dumped = dump_action_graph(
                skyframe_executor,
                &aquery_output_handler,
                &action_graph_dump,
            );
            drop(action_graph_dump);
            // The handler is the last resource of the try-with-resources, so it is closed first,
            // whether the dump ended normally or threw; then the print stream and the output
            // stream (the flush below). The dump's exception wins; close's is then suppressed
            // into it.
            // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:814 BuildTool.dumpSkyframeStateAfterBuild
            let closed = aquery_output_handler.close();
            dumped?;
            closed?;
            Ok(())
        })();
        let flushed = output.lock().flush();
        // catch (CommandLineExpansionException | IOException | TemplateExpansionException e)
        // { throw new PostExecutionDumpException(e); }: the message is the cause's toString().
        // Java: com/google/devtools/build/lib/buildtool/BuildTool.java:577 BuildTool.buildTargets
        match result.and(flushed.map_err(ActionGraphDumpError::Io)) {
            Ok(()) => Ok(()),
            Err(ActionGraphDumpError::CommandLineExpansion(message)) => Err(format!(
                "com.google.devtools.build.lib.actions.CommandLineExpansionException: {message}"
            )),
            Err(ActionGraphDumpError::TemplateExpansion(_)) => Err(
                "com.google.devtools.build.lib.analysis.actions.TemplateExpansionException: \
                 Failed to expand template"
                    .to_owned(),
            ),
            // Throwable.toString: the class name, then ": " and the message when there is one.
            Err(ActionGraphDumpError::Io(e)) => {
                Err(blaze_shell::java_process::java_io_exception_to_string(&e))
            }
            // dumpSkyframeState rethrows an interruption unchecked; nothing catches it.
            // Java: com/google/devtools/build/lib/skyframe/SequencedSkyframeExecutor.java:656 SequencedSkyframeExecutor.dumpSkyframeState
            Err(ActionGraphDumpError::Interrupted) => {
                panic!("IllegalStateException: No interruption in sequenced evaluation")
            }
        }
    }
}
