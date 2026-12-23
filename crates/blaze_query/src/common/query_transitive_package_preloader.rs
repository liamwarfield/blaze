//! Port of `query2/common/QueryTransitivePackagePreloader.java` over blaze_sky_loading's
//! `SkyframePackageManager` (TRANSITIVE_TARGET).

use std::sync::Arc;

use blaze_cmdline::Label;
use blaze_events::ExtendedEventHandler;
use blaze_packages::exceptions::{
    NoSuchPackageException, NoSuchTargetException, NoSuchThingException,
};
use blaze_protos::failure_details::{FailureDetail, Query, failure_detail::Category, query};
use blaze_query_engine::{InterruptedException, QueryError, QueryException, QueryExpression};
use blaze_sky_loading::package_manager::SkyframePackageManager;
use blaze_sky_loading::transitive_target::TransitiveTargetKey;
use blaze_skyframe::{EvaluationResult, Interrupted, SkyError, SkyKey};
use blaze_util::bug_report::{self, BugReporter};

use crate::compat::failure_details;
use crate::pkgcache::QueryTransitivePackagePreloader;

/// Preloads transitive packages for query: prepopulates Skyframe with `TransitiveTargetValue`
/// objects for the transitive closure of requested targets. To be used when doing a large
/// traversal that benefits from loading parallelism.
// Java: com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloader.java:44 QueryTransitivePackagePreloader
pub struct SkyframeQueryTransitivePackagePreloader {
    // Java: com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloader.java:45 QueryTransitivePackagePreloader.memoizingEvaluatorSupplier
    // Java: com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloader.java:46 QueryTransitivePackagePreloader.evaluationContextBuilderSupplier
    evaluator: Arc<dyn PreloadEvaluator>,
    // Java: com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloader.java:47 QueryTransitivePackagePreloader.bugReporter
    bug_reporter: Arc<dyn BugReporter>,
}

/// The evaluation the preloader asks for: Java's `Supplier<MemoizingEvaluator>` with its
/// `Supplier<EvaluationContext.Builder>`, of which the preloader sets keep-going, parallelism
/// and the event handler before `evaluate(roots, context)`.
///
/// PORT: the two suppliers are one evaluation entry point, the one `SkyframePackageManager`
/// already has (the `SkyframeExecutor.evaluate` the Java suppliers lead to). Java also sets
/// `detectCycles(false)` on the context; the evaluator here reports the cycles it finds.
pub trait PreloadEvaluator: Send + Sync {
    // Java: com/google/devtools/build/skyframe/MemoizingEvaluator.java:49 MemoizingEvaluator.evaluate
    fn evaluate(
        &self,
        roots: &[SkyKey],
        keep_going: bool,
        parallelism: usize,
        event_handler: Arc<dyn ExtendedEventHandler>,
    ) -> Result<EvaluationResult, Interrupted>;
}

impl PreloadEvaluator for SkyframePackageManager {
    fn evaluate(
        &self,
        roots: &[SkyKey],
        keep_going: bool,
        parallelism: usize,
        event_handler: Arc<dyn ExtendedEventHandler>,
    ) -> Result<EvaluationResult, Interrupted> {
        SkyframePackageManager::evaluate(self, roots, keep_going, parallelism, event_handler)
    }
}

impl SkyframeQueryTransitivePackagePreloader {
    /// The preloader `SkyframeExecutor` makes: its own evaluator and its bug reporter, which is
    /// `BugReporter.defaultInstance()` unless a builder sets another (BlazeRuntime.java:1674,
    /// SequencedSkyframeExecutor.java:838; Bazel sets none).
    // Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:709 SkyframeExecutor.<init>
    pub fn new(package_manager: Arc<SkyframePackageManager>) -> Self {
        SkyframeQueryTransitivePackagePreloader::with_evaluator(
            package_manager,
            bug_report::default_instance(),
        )
    }

    // Java: com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloader.java:49 QueryTransitivePackagePreloader.<init>
    pub fn with_evaluator(
        evaluator: Arc<dyn PreloadEvaluator>,
        bug_reporter: Arc<dyn BugReporter>,
    ) -> Self {
        SkyframeQueryTransitivePackagePreloader {
            evaluator,
            bug_reporter,
        }
    }
}

/// Java `exception instanceof DetailedException`: the `FailureDetail` of the loading exceptions
/// TRANSITIVE_TARGET throws, or `None` for another exception.
pub(crate) fn detailed_failure_detail(exception: &SkyError) -> Option<FailureDetail> {
    let e: &(dyn std::error::Error + 'static) = &**exception;
    if let Some(e) =
        e.downcast_ref::<blaze_sky_loading::prepare_deps::PrepareDepsOfPatternException>()
    {
        return Some(failure_details::packages_failure_detail(
            &e.get_detailed_exit_code(),
        ));
    }
    if let Some(e) = e.downcast_ref::<NoSuchPackageException>() {
        return Some(failure_details::packages_failure_detail(
            &e.get_detailed_exit_code(),
        ));
    }
    if let Some(e) = e.downcast_ref::<NoSuchTargetException>() {
        return Some(failure_details::packages_failure_detail(
            &e.get_detailed_exit_code(),
        ));
    }
    if let Some(e) = e.downcast_ref::<NoSuchThingException>() {
        return Some(failure_details::packages_failure_detail(
            &e.get_detailed_exit_code(),
        ));
    }
    None
}

/// Unless every top-level key in error depends on a cycle, returns a `QueryException` derived
/// from an error in `result`.
// Java: com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloader.java:62 QueryTransitivePackagePreloader.maybeThrowQueryExceptionForResultWithError
pub fn maybe_throw_query_exception_for_result_with_error(
    result: &EvaluationResult,
    roots: &[SkyKey],
    caller: &QueryExpression,
    operation: &str,
) -> Result<(), QueryException> {
    maybe_throw_query_exception_for_result_with_error_reporting_to(
        result,
        roots,
        caller,
        operation,
        bug_report::default_instance().as_ref(),
    )
}

// Java: com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloader.java:73 QueryTransitivePackagePreloader.maybeThrowQueryExceptionForResultWithError
pub fn maybe_throw_query_exception_for_result_with_error_reporting_to(
    result: &EvaluationResult,
    roots: &[SkyKey],
    caller: &QueryExpression,
    operation: &str,
    bug_reporter: &dyn BugReporter,
) -> Result<(), QueryException> {
    if let Some(exception) = result.get_catastrophe() {
        return Err(throw_exception(
            exception,
            caller,
            operation,
            result,
            bug_reporter,
        ));
    }
    let mut found_cycle = false;
    let mut exception: Option<&SkyError> = None;
    for (_, error_info) in result.error_map() {
        if !error_info.get_cycle_info().is_empty() {
            found_cycle = true;
        } else {
            exception = error_info.get_exception();
            if let Some(e) = exception
                && detailed_failure_detail(e).is_some()
            {
                break;
            }
        }
    }
    if let Some(exception) = exception {
        return Err(throw_exception(
            exception,
            caller,
            operation,
            result,
            bug_reporter,
        ));
    }
    blaze_util::check_state!(
        found_cycle,
        "No cycle or exception found in result with error: {:?} {:?}",
        result,
        roots
    );
    Ok(())
}

// Java: com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloader.java:105 QueryTransitivePackagePreloader.throwException
fn throw_exception(
    exception: &SkyError,
    caller: &QueryExpression,
    operation: &str,
    result_for_debugging: &EvaluationResult,
    bug_reporter: &dyn BugReporter,
) -> QueryException {
    let failure_detail = match detailed_failure_detail(exception) {
        Some(failure_detail) => failure_detail,
        None => {
            // The report is the `toString()` of the IllegalStateException Java builds (its
            // cause, the exception, is not part of that text).
            // Java: com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloader.java:114 QueryTransitivePackagePreloader.throwException
            bug_reporter.send_non_fatal_bug_report(&format!(
                "java.lang.IllegalStateException: Non-detailed exception found for {operation}: \
                 {result_for_debugging:?}"
            ));
            FailureDetail {
                message: String::new(),
                category: Some(Category::Query(Query {
                    code: query::Code::NonDetailedError as i32,
                })),
            }
        }
    };
    QueryException::with_cause(
        Some(caller),
        format!("{operation} failed: {exception}"),
        exception.clone(),
        failure_detail,
    )
}

impl QueryTransitivePackagePreloader for SkyframeQueryTransitivePackagePreloader {
    /// Unconditionally evaluates the transitive closure of the given labels; on errors throws a
    /// `QueryException` attributed to `caller_for_error` when it is set.
    // Java: com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloader.java:132 QueryTransitivePackagePreloader.preloadTransitiveTargets
    fn preload_transitive_targets(
        &self,
        event_handler: &Arc<dyn ExtendedEventHandler>,
        labels_to_visit: &[Label],
        keep_going: bool,
        parallel_threads: i32,
        caller_for_error: Option<&QueryExpression>,
    ) -> Result<(), QueryError> {
        let value_names: Vec<SkyKey> = labels_to_visit
            .iter()
            .map(|label| SkyKey::new(TransitiveTargetKey::of(label.clone())))
            .collect();
        // PORT: Java's EvaluationContext sets detectCycles(false); the blocking evaluator
        // reports what it finds.
        // Java: com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloader.java:159 QueryTransitivePackagePreloader.preloadTransitiveTargets
        let result = self
            .evaluator
            .evaluate(
                &value_names,
                keep_going,
                parallel_threads.max(1) as usize,
                event_handler.clone(),
            )
            .map_err(|_| QueryError::Interrupted(InterruptedException::new()))?;
        if !result.has_error() {
            return Ok(());
        }
        if let Some(caller_for_error) = caller_for_error {
            maybe_throw_query_exception_for_result_with_error_reporting_to(
                &result,
                &value_names,
                caller_for_error,
                "preloading transitive closure",
                self.bug_reporter.as_ref(),
            )?;
            return Ok(());
        }
        if keep_going && result.get_catastrophe().is_none() {
            return Ok(());
        }
        // At the beginning of every Skyframe evaluation, the evaluator first deletes nodes that
        // were incomplete in the previous evaluation. The query may do later Skyframe evaluations
        // (possibly because this pre-evaluation failed!), so we prevent the first such evaluation
        // from doing unexpected deletions, which can lead to subtle threadpool issues.
        //
        // This is unnecessary in case there is a cycle, but not worth optimizing for.
        // Java: com/google/devtools/build/lib/query2/common/QueryTransitivePackagePreloader.java:179 QueryTransitivePackagePreloader.preloadTransitiveTargets
        self.evaluator
            .evaluate(
                &[],
                keep_going,
                parallel_threads.max(1) as usize,
                event_handler.clone(),
            )
            .map_err(|_| QueryError::Interrupted(InterruptedException::new()))?;
        Ok(())
    }
}
