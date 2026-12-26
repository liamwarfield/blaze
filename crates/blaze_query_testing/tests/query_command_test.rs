//! The I/O error paths of `QueryCommand.doQuery` with a query output stream (the command's
//! stdout) that fails. There is no Java test of these paths, and the server's output stream
//! cannot be made to fail from outside (the client stands between it and the terminal), so the
//! expected lines are read from the Java (QueryCommand.java:150-203) and the JDK 25 sources of
//! the stream layers. The oracle's end-to-end behaviour is recorded in
//! `~/.cache/blaze/work/query-6/devfull/`: with stdout on `/dev/full` the client drops the
//! ENOSPC (blaze.cc:2104, file_posix.cc:331) and the command ends with exit 0; with stdout on a
//! closed pipe the client prints "Cannot write to standard output; exiting..." and cancels the
//! command. In neither case does the server's stream fail, so none of the lines below shows.
//! The paths, as the Java has them:
//!
//! - The command buffers the stream (`formatter.canBeBuffered()`: a 16 KiB
//!   `BufferedOutputStream`), so a write reaches the stream only once the buffer overflows.
//! - The streaming callback's `processOutput` runs inside `EmptinessSensingCallback.process`
//!   (AbstractBlazeQueryEnvironment.java:396, an `OutputFormatterCallback`): the IOException is
//!   stored in that wrapper's `ioException` and an `InterruptedException` ("Interrupting due to a
//!   IOException in the OutputFormatter") ends the evaluation. The command asks the formatter's
//!   own callback for `getIoException()`, which is null, so it reports "query interrupted"
//!   (`reportAndCreateInterruptedResult`), not "I/O error: ...".
//! - `out.flush()` in `finally` writes the bytes the buffer kept; when it fails too, the outer
//!   `catch (IOException e)` replaces the result with "Failed to flush query results: " + the
//!   IOException's message.
//! - Text output (`--output=label`) goes through `TextOutputFormatterCallback`'s
//!   `BufferedWriter(OutputStreamWriter(out))`: 8,192 chars, then an encoder buffer of 8,192
//!   bytes, then the 16 KiB stream. Above those thresholds the write fails during processOutput
//!   (as for streamed_proto); below them nothing is written before the callback's `close`, whose
//!   `writer.flush()` fails, and evaluateQuery throws that IOException: "I/O error: " + its
//!   message.

use std::cell::Cell;
use std::io::{self, Write};
use std::sync::Arc;

use parking_lot::Mutex;

use blaze_events::EventKind;
use blaze_optdefs::command::query_options::{OrderOutput, QueryOptions};
use blaze_options::TriState;
use blaze_protos::failure_details::failure_detail::Category;
use blaze_protos::failure_details::{interrupted, query};
use blaze_query::commands::query_command::exec_internal;
use blaze_query_testing::{EnvironmentKind, QueryHelper};

/// A stream whose writes fail with EPIPE (`Broken pipe`), all of them or only the first.
struct BrokenPipe {
    fail_every_write: bool,
    failed_once: Cell<bool>,
}

impl Write for BrokenPipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.fail_every_write || !self.failed_once.replace(true) {
            return Err(io::Error::from_raw_os_error(32));
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Runs `query //foo:all --output=streamed_proto --order_output=no` on a package whose targets
/// make more than the 16 KiB the command buffers, so a write reaches the stream while the
/// streaming callback processes targets. Returns the error events and the failure detail.
fn run_streamed_query(
    fail_every_write: bool,
    use_graphless_query: TriState,
) -> (Vec<String>, String, Option<Category>) {
    run_query("streamed_proto", 400, fail_every_write, use_graphless_query)
}

/// Runs `query //foo:all --output=<output_format> --order_output=no` on a package of
/// `num_targets` filegroups to a stream that fails. Returns the error events and the failure
/// detail.
fn run_query(
    output_format: &str,
    num_targets: usize,
    fail_every_write: bool,
    use_graphless_query: TriState,
) -> (Vec<String>, String, Option<Category>) {
    let mut helper = QueryHelper::new(EnvironmentKind::Standard);
    let lines: Vec<String> = (0..num_targets)
        .map(|i| format!("filegroup(name = 'a_filegroup_with_a_rather_long_name_{i:04}')"))
        .collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    helper.write_file("foo/BUILD", &lines);
    let output = Arc::new(Mutex::new(BrokenPipe {
        fail_every_write,
        failed_once: Cell::new(false),
    }));
    let env = helper.query_command_environment(output);
    let query_options = QueryOptions {
        output_format: output_format.to_owned(),
        order_output: OrderOutput::NO,
        use_graphless_query,
        ..QueryOptions::default()
    };
    let detailed_exit_code = exec_internal(
        &env,
        &query_options,
        /* keep_going= */ false,
        /* loading_phase_threads= */ 1,
        &["//foo:all".to_owned()],
    );
    let errors = helper
        .get_events()
        .iter()
        .filter(|e| e.get_kind() == EventKind::Error)
        .map(|e| e.get_message().into_owned())
        .collect();
    let failure_detail = detailed_exit_code
        .get_failure_detail()
        .expect("a failure detail")
        .clone();
    (errors, failure_detail.message, failure_detail.category)
}

fn query_code(code: query::Code) -> Option<Category> {
    Some(Category::Query(blaze_protos::failure_details::Query {
        code: code as i32,
    }))
}

/// The write fails while the streaming callback processes targets, and the flush in `finally`
/// fails again on the bytes the buffer kept: the flush failure replaces the interrupted result.
fn check_every_write_fails(use_graphless_query: TriState) {
    let (errors, message, category) = run_streamed_query(true, use_graphless_query);
    assert_eq!(
        errors,
        vec![
            "query interrupted".to_owned(),
            "Failed to flush query results: Broken pipe".to_owned(),
        ]
    );
    assert_eq!(message, "Failed to flush query results: Broken pipe");
    assert_eq!(category, query_code(query::Code::QueryResultsFlushFailure));
}

/// When the flush in `finally` succeeds, the result is the interrupted evaluation's.
fn check_one_write_fails(use_graphless_query: TriState) {
    let (errors, message, category) = run_streamed_query(false, use_graphless_query);
    assert_eq!(errors, vec!["query interrupted".to_owned()]);
    assert_eq!(message, "query interrupted");
    assert_eq!(
        category,
        Some(Category::Interrupted(
            blaze_protos::failure_details::Interrupted {
                code: interrupted::Code::Interrupted as i32,
            }
        ))
    );
}

// --order_output=no with a streamed formatter: graphless query (--experimental_graphless_query
// auto).
#[test]
fn streamed_output_to_a_broken_pipe_ends_in_the_flush_failure() {
    check_every_write_fails(TriState::AUTO);
}

#[test]
fn streamed_output_with_one_failed_write_ends_interrupted() {
    check_one_write_fails(TriState::AUTO);
}

// The same with the graph-backed environment (--experimental_graphless_query=no).
#[test]
fn streamed_output_to_a_broken_pipe_ends_in_the_flush_failure_without_graphless_query() {
    check_every_write_fails(TriState::NO);
}

#[test]
fn streamed_output_with_one_failed_write_ends_interrupted_without_graphless_query() {
    check_one_write_fails(TriState::NO);
}

// --output=label above the thresholds: each label line is 47 bytes, so 1,000 targets make
// 47,000 bytes and the fourth hand-on of 8,192 bytes overflows the 16 KiB stream while the
// callback processes targets; the flush in `finally` fails again.
#[test]
fn label_output_to_a_broken_pipe_ends_in_the_flush_failure() {
    let (errors, message, category) = run_query("label", 1000, true, TriState::AUTO);
    assert_eq!(
        errors,
        vec![
            "query interrupted".to_owned(),
            "Failed to flush query results: Broken pipe".to_owned(),
        ]
    );
    assert_eq!(message, "Failed to flush query results: Broken pipe");
    assert_eq!(category, query_code(query::Code::QueryResultsFlushFailure));
}

// --output=label below the thresholds: nothing is written before the callback's close, whose
// flush fails; evaluateQuery throws that IOException ("I/O error: Broken pipe"), and the flush
// in `finally` fails again.
#[test]
fn short_label_output_to_a_broken_pipe_fails_at_close() {
    let (errors, message, category) = run_query("label", 10, true, TriState::AUTO);
    assert_eq!(
        errors,
        vec![
            "I/O error: Broken pipe".to_owned(),
            "Failed to flush query results: Broken pipe".to_owned(),
        ]
    );
    assert_eq!(message, "Failed to flush query results: Broken pipe");
    assert_eq!(category, query_code(query::Code::QueryResultsFlushFailure));
}

// The same with one failed write: the close flush of the callback is the failed write, and the
// flush in `finally` succeeds, so the result is the I/O error.
#[test]
fn short_label_output_with_one_failed_write_ends_in_the_io_error() {
    let (errors, message, category) = run_query("label", 10, false, TriState::AUTO);
    assert_eq!(errors, vec!["I/O error: Broken pipe".to_owned()]);
    assert_eq!(message, "I/O error: Broken pipe");
    assert_eq!(
        category,
        query_code(query::Code::OutputFormatterIoException)
    );
}

/// Not a Java test. The "missing query expression" text names the product the runtime carries
/// (`env.getRuntime().getProductName()`, QueryOptionHelper.java:63-67), which comes from the
/// `--product_name` startup option (BlazeRuntime.java:1341), so a name other than "bazel" is
/// printed as given.
#[test]
fn blaze_only_missing_query_expression_names_the_runtime_product() {
    let mut helper = QueryHelper::new(EnvironmentKind::Standard);
    let output: blaze_query::query::output::output_formatter::OutputStream =
        Arc::new(Mutex::new(Vec::<u8>::new()));
    let mut env = helper.query_command_environment(output);
    env.product_name = "otherproduct".to_owned();
    let detailed_exit_code = exec_internal(
        &env,
        &QueryOptions::default(),
        /* keep_going= */ false,
        /* loading_phase_threads= */ 1,
        &[],
    );
    let failure_detail = detailed_exit_code
        .get_failure_detail()
        .expect("a failure detail")
        .clone();
    assert_eq!(
        failure_detail.message,
        "missing query expression. Type 'otherproduct help query' for syntax and help"
    );
    assert_eq!(
        failure_detail.category,
        query_code(query::Code::CommandLineExpressionMissing)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/commands/QueryCommandTest.java:51 QueryCommandTest
mod query_command_java_test {
    use blaze_optdefs::command::query_options::QueryOptions;
    use blaze_protos::failure_details::query;
    use blaze_query::commands::query_command::do_query;
    use blaze_query::query::output::label_output_formatter::LabelOutputFormatter;
    use blaze_query_testing::{EnvironmentKind, QueryHelper};
    use blaze_util::ExitCode;

    use super::query_code;

    // Java: src/test/java/com/google/devtools/build/lib/runtime/commands/QueryCommandTest.java:66 QueryCommandTest.testQuerySyntaxErrorResultsInCommandLineExitStatusWithDetails
    //
    // The Java passes Mockito mocks for the output formatter and the query environment (whose
    // getFunctions() is empty); the parse fails before either is used. Here the helper's real
    // query environment and a label formatter stand in for them.
    #[test]
    fn test_query_syntax_error_results_in_command_line_exit_status_with_details() {
        let mut helper = QueryHelper::new(EnvironmentKind::Standard);
        let query_env = helper.get_query_environment();
        let output: blaze_query::query::output::output_formatter::OutputStream =
            std::sync::Arc::new(parking_lot::Mutex::new(Vec::<u8>::new()));
        let env = helper.query_command_environment(output);
        let formatter = LabelOutputFormatter::new(false);

        let result = do_query(
            "terrible syntax",
            &env,
            &QueryOptions::default(),
            /* stream_results= */ false,
            &formatter,
            query_env.as_ref(),
        );

        let detailed_exit_code = match result {
            Err(detailed_exit_code) => detailed_exit_code,
            Ok(_) => panic!("Expected to contain BlazeCommandResult, got a QueryEvalResult"),
        };
        assert_eq!(
            detailed_exit_code.get_exit_code_value(),
            ExitCode::COMMAND_LINE_ERROR
        );
        assert_eq!(
            detailed_exit_code
                .get_failure_detail()
                .expect("a failure detail")
                .category,
            query_code(query::Code::SyntaxError)
        );

        let events = helper.get_events();
        assert_eq!(events.len(), 1, "events: {events:?}");
        assert!(
            events[0]
                .get_message()
                .starts_with("Error while parsing 'terrible syntax'"),
            "message: {}",
            events[0].get_message()
        );
    }
}
