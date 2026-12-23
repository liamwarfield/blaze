//! Port of the JUnit test `QueryTransitivePackagePreloaderTest`. Java's Mockito mocks are
//! fakes here: the evaluator records each `evaluate` call (`verifyNoMoreInteractions` is the
//! exact list of calls) and the bug reporter counts its reports. A `@TestParameter boolean` is
//! a loop over both values.
//!
//! The Java test's `MyDetailedException` is a `DetailedException` with the failure detail
//! `Query.BUILD_FILE_ERROR`. It cannot be used here: Java's `DetailedException` is an interface
//! any class may implement, but the Rust check for `instanceof DetailedException`
//! (`detailed_failure_detail`) is a fixed list of downcasts to the classes TRANSITIVE_TARGET
//! throws, so an error type defined in this test would count as undetailed. The test uses one
//! of those classes instead, with the same message and failure detail: a plain
//! `NoSuchThingException(message, detailedExitCode)`, which Java also treats as a
//! `DetailedException`. The expected values stay the Java test's literals.

use std::fmt;
use std::sync::Arc;

use blaze_cmdline::Label;
use blaze_events::{ExtendedEventHandler, StoredEventHandler};
use blaze_packages::exceptions::{DetailedExitCode, FailureCode, NoSuchThingException};
use blaze_protos::failure_details::{FailureDetail, Query, failure_detail::Category, query};
use blaze_query::common::query_transitive_package_preloader::{
    PreloadEvaluator, SkyframeQueryTransitivePackagePreloader,
};
use blaze_query::pkgcache::QueryTransitivePackagePreloader;
use blaze_query_engine::target_literal::TargetLiteral;
use blaze_query_engine::{QueryError, QueryException, QueryExpression};
use blaze_sky_loading::transitive_target::TransitiveTargetKey;
use blaze_skyframe::{
    CycleInfo, ErrorInfo, EvaluationResult, Interrupted, SkyError, SkyFunctionException, SkyKey,
};
use blaze_util::bug_report::BugReporter;
use parking_lot::Mutex;

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:57 QueryTransitivePackagePreloaderTest.LABEL
fn label() -> Label {
    Label::parse_canonical_unchecked("//my:label")
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:58 QueryTransitivePackagePreloaderTest.LABEL2
fn label2() -> Label {
    Label::parse_canonical_unchecked("//my:label2")
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:59 QueryTransitivePackagePreloaderTest.LABEL3
fn label3() -> Label {
    Label::parse_canonical_unchecked("//my:label3")
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:60 QueryTransitivePackagePreloaderTest.KEY
fn key() -> SkyKey {
    SkyKey::new(TransitiveTargetKey::of(label()))
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:61 QueryTransitivePackagePreloaderTest.KEY2
fn key2() -> SkyKey {
    SkyKey::new(TransitiveTargetKey::of(label2()))
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:62 QueryTransitivePackagePreloaderTest.KEY3
fn key3() -> SkyKey {
    SkyKey::new(TransitiveTargetKey::of(label3()))
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:325 QueryTransitivePackagePreloaderTest.UndetailedException
#[derive(Debug)]
struct UndetailedException(String);

impl fmt::Display for UndetailedException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UndetailedException {}

/// `MyDetailedException.DETAILED_EXIT_CODE.getFailureDetail()`.
// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:332 QueryTransitivePackagePreloaderTest.MyDetailedException.DETAILED_EXIT_CODE
fn my_detailed_failure_detail() -> FailureDetail {
    FailureDetail {
        message: String::new(),
        category: Some(Category::Query(Query {
            code: query::Code::BuildFileError as i32,
        })),
    }
}

/// `new MyDetailedException(message)` (see the file comment).
// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:331 QueryTransitivePackagePreloaderTest.MyDetailedException
fn my_detailed_exception(message: &str) -> NoSuchThingException {
    NoSuchThingException::Other {
        message: message.to_owned(),
        detailed_exit_code: Some(DetailedExitCode {
            message: String::new(),
            code: FailureCode::Other("Query.BUILD_FILE_ERROR".to_owned()),
        }),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:64 QueryTransitivePackagePreloaderTest.DETAILED_ERROR
fn detailed_error() -> ErrorInfo {
    ErrorInfo::from_exception(
        &SkyFunctionException::persistent(my_detailed_exception("bork")),
        /* is_transitively_transient= */ false,
    )
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:70 QueryTransitivePackagePreloaderTest.UNDETAILED_ERROR
fn undetailed_error() -> ErrorInfo {
    ErrorInfo::from_exception(
        &SkyFunctionException::persistent(UndetailedException("bork".to_owned())),
        /* is_transitively_transient= */ false,
    )
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:76 QueryTransitivePackagePreloaderTest.CYCLE_ERROR
fn cycle_error() -> ErrorInfo {
    ErrorInfo::from_cycle(CycleInfo::create_cycle_info_without_path(vec![key()]))
}

fn result(errors: Vec<(SkyKey, ErrorInfo)>, catastrophe: Option<SkyError>) -> EvaluationResult {
    EvaluationResult {
        values: Vec::new(),
        errors,
        catastrophe,
    }
}

/// The mocked `MemoizingEvaluator`: `evaluate(roots, context)` answers the stubbed result
/// for the stubbed roots and an empty result otherwise (Mockito returns null, which the
/// preloader ignores).
struct FakeEvaluator {
    roots: Vec<SkyKey>,
    answer: Mutex<Option<EvaluationResult>>,
    calls: Mutex<Vec<Vec<SkyKey>>>,
}

impl FakeEvaluator {
    fn new(roots: Vec<SkyKey>, answer: EvaluationResult) -> Arc<FakeEvaluator> {
        Arc::new(FakeEvaluator {
            roots,
            answer: Mutex::new(Some(answer)),
            calls: Mutex::new(Vec::new()),
        })
    }

    /// `verify(...)` of each expected call and `verifyNoMoreInteractions` (@After).
    fn verify_calls(&self, expected: &[Vec<SkyKey>]) {
        assert_eq!(*self.calls.lock(), expected);
    }
}

impl PreloadEvaluator for FakeEvaluator {
    fn evaluate(
        &self,
        roots: &[SkyKey],
        _keep_going: bool,
        _parallelism: usize,
        _event_handler: Arc<dyn ExtendedEventHandler>,
    ) -> Result<EvaluationResult, Interrupted> {
        self.calls.lock().push(roots.to_vec());
        if roots == self.roots.as_slice()
            && let Some(answer) = self.answer.lock().take()
        {
            return Ok(answer);
        }
        Ok(result(Vec::new(), None))
    }
}

/// The mocked `BugReporter`: counts `sendNonFatalBugReport`; any other call is an
/// interaction `verifyNoMoreInteractions` rejects.
#[derive(Default)]
struct FakeBugReporter {
    non_fatal_reports: Mutex<Vec<String>>,
}

impl BugReporter for FakeBugReporter {
    fn send_bug_report(&self, exception: &str) {
        panic!("unexpected sendBugReport({exception})");
    }

    fn send_non_fatal_bug_report(&self, exception: &str) {
        self.non_fatal_reports.lock().push(exception.to_owned());
    }
}

struct Fixture {
    evaluator: Arc<FakeEvaluator>,
    bug_reporter: Arc<FakeBugReporter>,
    under_test: SkyframeQueryTransitivePackagePreloader,
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:84 QueryTransitivePackagePreloaderTest.underTest
fn fixture(roots: Vec<SkyKey>, answer: EvaluationResult) -> Fixture {
    let evaluator = FakeEvaluator::new(roots, answer);
    let bug_reporter = Arc::new(FakeBugReporter::default());
    let under_test = SkyframeQueryTransitivePackagePreloader::with_evaluator(
        evaluator.clone(),
        bug_reporter.clone(),
    );
    Fixture {
        evaluator,
        bug_reporter,
        under_test,
    }
}

impl Fixture {
    fn preload(
        &self,
        labels: &[Label],
        keep_going: bool,
        caller_for_error: Option<&QueryExpression>,
    ) -> Result<(), QueryError> {
        let event_handler: Arc<dyn ExtendedEventHandler> = Arc::new(StoredEventHandler::new());
        self.under_test.preload_transitive_targets(
            &event_handler,
            labels,
            keep_going,
            1,
            caller_for_error,
        )
    }

    /// `verifyNoMoreInteractions(bugReporter)` after `times` reports.
    fn verify_bug_reports(&self, times: usize) {
        // One guard: the lock is not reentrant, and the message is built only on failure.
        let reports = self.bug_reporter.non_fatal_reports.lock();
        assert_eq!(reports.len(), times, "{:?}", *reports);
    }
}

/// `mock(QueryExpression.class)`: any expression; only the exception refers to it.
fn caller() -> QueryExpression {
    QueryExpression::TargetLiteral(Arc::new(TargetLiteral::new("//my:label")))
}

fn expect_query_exception(result: Result<(), QueryError>) -> QueryException {
    match result {
        Err(QueryError::Query(e)) => e,
        other => panic!("expected a QueryException, got {other:?}"),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:107 QueryTransitivePackagePreloaderTest.preloadTransitiveTargets_noError
#[test]
fn preload_transitive_targets_no_error() {
    let roots = vec![key()];
    let f = fixture(roots.clone(), result(Vec::new(), None));

    f.preload(
        &[label()],
        /* keep_going= */ true,
        /* caller_for_error= */ None,
    )
    .unwrap();

    f.evaluator.verify_calls(&[roots]);
    f.verify_bug_reports(0);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:124 QueryTransitivePackagePreloaderTest.preloadTransitiveTargets_errorWithNullCallerKeepGoing_doesntCleanGraph
#[test]
fn preload_transitive_targets_error_with_null_caller_keep_going_doesnt_clean_graph() {
    let roots = vec![key()];
    let f = fixture(
        roots.clone(),
        result(vec![(key(), undetailed_error())], None),
    );

    f.preload(
        &[label()],
        /* keep_going= */ true,
        /* caller_for_error= */ None,
    )
    .unwrap();

    f.evaluator.verify_calls(&[roots]);
    f.verify_bug_reports(0);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:142 QueryTransitivePackagePreloaderTest.preloadTransitiveTargets_errorWithNullCallerKeepGoingCatastrophe_cleansGraph
#[test]
fn preload_transitive_targets_error_with_null_caller_keep_going_catastrophe_cleans_graph() {
    let roots = vec![key()];
    let f = fixture(
        roots.clone(),
        result(
            vec![(key(), undetailed_error())],
            Some(Arc::new(UndetailedException("catas".to_owned()))),
        ),
    );

    f.preload(
        &[label()],
        /* keep_going= */ true,
        /* caller_for_error= */ None,
    )
    .unwrap();

    f.evaluator.verify_calls(&[roots, vec![]]);
    f.verify_bug_reports(0);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:165 QueryTransitivePackagePreloaderTest.preloadTransitiveTargets_errorWithNullCallerNoKeepGoing_cleansGraph
#[test]
fn preload_transitive_targets_error_with_null_caller_no_keep_going_cleans_graph() {
    let roots = vec![key()];
    let f = fixture(
        roots.clone(),
        result(vec![(key(), undetailed_error())], None),
    );

    f.preload(
        &[label()],
        /* keep_going= */ false,
        /* caller_for_error= */ None,
    )
    .unwrap();

    f.evaluator.verify_calls(&[roots, vec![]]);
    f.verify_bug_reports(0);
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:184 QueryTransitivePackagePreloaderTest.preloadTransitiveTargets_detailedErrorWithCaller_throwsError
#[test]
fn preload_transitive_targets_detailed_error_with_caller_throws_error() {
    for keep_going in [false, true] {
        let roots = vec![key()];
        let f = fixture(roots.clone(), result(vec![(key(), detailed_error())], None));

        let e = expect_query_exception(f.preload(&[label()], keep_going, Some(&caller())));
        assert!(
            e.get_message().contains("failed: bork"),
            "{}",
            e.get_message()
        );
        assert_eq!(*e.get_failure_detail(), my_detailed_failure_detail());

        f.evaluator.verify_calls(&[roots]);
        f.verify_bug_reports(0);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:209 QueryTransitivePackagePreloaderTest.preloadTransitiveTargets_undetailedErrorWithCaller_throwsErrorAndFilesBugReport
#[test]
fn preload_transitive_targets_undetailed_error_with_caller_throws_error_and_files_bug_report() {
    for keep_going in [false, true] {
        let roots = vec![key()];
        let f = fixture(
            roots.clone(),
            result(vec![(key(), undetailed_error())], None),
        );

        let e = expect_query_exception(f.preload(&[label()], keep_going, Some(&caller())));
        assert!(
            e.get_message().contains("failed: bork"),
            "{}",
            e.get_message()
        );
        // comparingExpectedFieldsOnly: the category and code.
        assert_eq!(
            e.get_failure_detail().category,
            Some(Category::Query(Query {
                code: query::Code::NonDetailedError as i32,
            }))
        );

        f.evaluator.verify_calls(&[roots]);
        f.verify_bug_reports(1);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:243 QueryTransitivePackagePreloaderTest.preloadTransitiveTargets_undetailedCatastropheAndDetailedExceptionWithCaller_throwsErrorAndFilesBugReport
#[test]
fn preload_transitive_targets_undetailed_catastrophe_and_detailed_exception_with_caller_throws_error_and_files_bug_report()
 {
    for keep_going in [false, true] {
        let roots = vec![key()];
        let f = fixture(
            roots.clone(),
            result(
                vec![(key(), detailed_error())],
                Some(Arc::new(UndetailedException("undetailed bok".to_owned()))),
            ),
        );

        let e = expect_query_exception(f.preload(&[label()], keep_going, Some(&caller())));
        assert!(
            e.get_message().contains("failed: undetailed bok"),
            "{}",
            e.get_message()
        );
        // comparingExpectedFieldsOnly: the category and code.
        assert_eq!(
            e.get_failure_detail().category,
            Some(Category::Query(Query {
                code: query::Code::NonDetailedError as i32,
            }))
        );

        f.evaluator.verify_calls(&[roots]);
        f.verify_bug_reports(1);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:280 QueryTransitivePackagePreloaderTest.preloadTransitiveTargets_undetailedAndDetailedExceptionsWithCaller_throwsError
#[test]
fn preload_transitive_targets_undetailed_and_detailed_exceptions_with_caller_throws_error() {
    for keep_going in [false, true] {
        for include_cycle in [false, true] {
            let roots = vec![key(), key2(), key3()];
            let mut errors = vec![(key(), undetailed_error()), (key2(), detailed_error())];
            if include_cycle {
                errors.push((key3(), cycle_error()));
            }
            let f = fixture(roots.clone(), result(errors, None));

            let e = expect_query_exception(f.preload(
                &[label(), label2(), label3()],
                keep_going,
                Some(&caller()),
            ));
            assert!(
                e.get_message().contains("failed: bork"),
                "{}",
                e.get_message()
            );
            assert_eq!(*e.get_failure_detail(), my_detailed_failure_detail());

            f.evaluator.verify_calls(&[roots]);
            f.verify_bug_reports(0);
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloaderTest.java:309 QueryTransitivePackagePreloaderTest.preloadTransitiveTargets_cycleOnly_returns
#[test]
fn preload_transitive_targets_cycle_only_returns() {
    let roots = vec![key()];
    let f = fixture(roots.clone(), result(vec![(key(), cycle_error())], None));

    f.preload(
        &[label()],
        /* keep_going= */ true,
        /* caller_for_error= */ None,
    )
    .unwrap();

    f.evaluator.verify_calls(&[roots]);
    f.verify_bug_reports(0);
}
