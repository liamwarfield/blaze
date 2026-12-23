//! The test harness's restartable forms: the testers of `tests.rs` with every test function
//! restartable, as in Java's model, for the tests that count or order a function's restarts
//! (restart plan r9 section 10.2, stage 0b). They live under `src/tests/` so that the gate on
//! `EvaluatorBuilder::restartable` (no call outside `crates/blaze_skyframe/src/tests/` while a
//! temporary site of the mode is open) holds for `tests.rs` too.
//!
//! PORT: no Java counterpart (the mode flag goes in stage 7, when every function is restartable
//! and these are the testers themselves).

use super::*;

/// Marks the test functions of [`MemoizingTester`] restartable.
fn mark_restartable(builder: EvaluatorBuilder) -> EvaluatorBuilder {
    builder
        .restartable(T::FUNCTION)
        .restartable(N::FUNCTION)
        .restartable(NotComparableKey::FUNCTION)
}

impl MemoizingTester {
    /// As [`MemoizingTester::new`], with every test function restartable.
    pub(super) fn restartable() -> Self {
        Self::restartable_with_progress_receiver(Arc::new(
            tracking_progress_receiver::TrackingProgressReceiver::new(
                /* check_evaluation_results= */ true,
            ),
        ))
    }

    /// As [`MemoizingTester::with_progress_receiver`], with every test function restartable.
    pub(super) fn restartable_with_progress_receiver(
        progress_receiver: Arc<tracking_progress_receiver::TrackingProgressReceiver>,
    ) -> Self {
        Self::build(
            progress_receiver,
            Arc::new(<dyn EventFilter>::FULL_STORAGE),
            mark_restartable,
        )
    }
}

/// As `tests.rs`'s `tester_evaluator`, with the test functions restartable.
pub(super) fn restartable_tester_evaluator(tester: Arc<Tester>) -> Evaluator {
    EvaluatorBuilder::new()
        .client(tester)
        .function(T::FUNCTION, TestFunction)
        .function(N::FUNCTION, TestFunction)
        .restartable(T::FUNCTION)
        .restartable(N::FUNCTION)
        .build()
}
