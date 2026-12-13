//! `ParallelEvaluatorErrorClassifier`: how severe a throwable of an evaluation's task is.
// Java: com/google/devtools/build/skyframe/ParallelEvaluatorErrorClassifier.java:19 ParallelEvaluatorErrorClassifier

use blaze_util::concurrent::error_classifier::{ErrorClassification, ErrorClassifier};
use blaze_util::concurrent::throwable::Throwable;

/// An [`ErrorClassifier`] implementation for the parallel evaluator.
// Java: com/google/devtools/build/skyframe/ParallelEvaluatorErrorClassifier.java:19 ParallelEvaluatorErrorClassifier
#[derive(Clone, Copy, Debug, Default)]
pub struct ParallelEvaluatorErrorClassifier;

impl ParallelEvaluatorErrorClassifier {
    // Java: com/google/devtools/build/skyframe/ParallelEvaluatorErrorClassifier.java:23 ParallelEvaluatorErrorClassifier.instance
    pub fn instance() -> ParallelEvaluatorErrorClassifier {
        ParallelEvaluatorErrorClassifier
    }
}

impl ErrorClassifier for ParallelEvaluatorErrorClassifier {
    // Java: com/google/devtools/build/skyframe/ParallelEvaluatorErrorClassifier.java:30 ParallelEvaluatorErrorClassifier.classifyException
    fn classify_exception(&self, _e: &Throwable) -> ErrorClassification {
        // `e instanceof SchedulerException` (CRITICAL): no throwable is one here. The Rust
        // evaluator ends an evaluation with a `SchedulerError` value that it returns, never a
        // thrown one (evaluator.rs, `SchedulerError` and the PORT line of `SchedulerException`).
        //
        // `e instanceof RuntimeException`: every throwable that is not an `Error` is a panic,
        // Java's unchecked exception (blaze_util throwable.rs). A checked exception cannot leave
        // a task's `Runnable.run`, so the `NOT_CRITICAL` branch has no counterpart.
        //
        // We treat non-SchedulerException RuntimeExceptions as more severe than
        // SchedulerExceptions so that AbstractQueueVisitor will propagate instances of the
        // former. They indicate actual Blaze bugs, rather than normal Skyframe evaluation control
        // flow.
        ErrorClassification::CriticalAndLog
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blaze_util::concurrent::throwable::JavaError;

    #[test]
    fn a_panic_is_critical_and_logged_and_an_error_as_critical_as_possible() {
        let classifier = ParallelEvaluatorErrorClassifier::instance();
        let exception = Throwable::from_panic(Box::new("IllegalStateException: x".to_string()));
        assert_eq!(
            classifier.classify(&exception),
            ErrorClassification::CriticalAndLog
        );
        let error = Throwable::from_panic(Box::new(JavaError::new("boom")));
        assert_eq!(
            classifier.classify(&error),
            ErrorClassification::AsCriticalAsPossible
        );
    }
}
