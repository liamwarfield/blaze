//! `ErrorClassifier`: how severe a throwable of a task is, for `AbstractQueueVisitor`.
// Java: com/google/devtools/build/lib/concurrent/ErrorClassifier.java:19 ErrorClassifier

use super::throwable::Throwable;

/// Classification of an error thrown by an action.
///
/// N.B. - These enum values are ordered from least severe to most severe (the derived order is
/// the declaration order, Java's `Enum.compareTo`).
// Java: com/google/devtools/build/lib/concurrent/ErrorClassifier.java:26 ErrorClassifier.ErrorClassification
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ErrorClassification {
    /// Other running actions should be left alone.
    NotCritical,
    /// Other running actions should be left alone, but the error should be prioritized over
    /// [`ErrorClassification::NotCritical`].
    NotCriticalHigherPriority,
    /// All running actions should be stopped.
    Critical,
    /// Same as [`ErrorClassification::Critical`], but also log the error.
    CriticalAndLog,
    /// Same as [`ErrorClassification::CriticalAndLog`], but is even worse.
    AsCriticalAsPossible,
}

impl ErrorClassification {
    /// `ErrorClassification.values()`, in declaration order.
    pub const VALUES: [ErrorClassification; 5] = [
        ErrorClassification::NotCritical,
        ErrorClassification::NotCriticalHigherPriority,
        ErrorClassification::Critical,
        ErrorClassification::CriticalAndLog,
        ErrorClassification::AsCriticalAsPossible,
    ];
}

/// A classifier for errors and exceptions. Used by `AbstractQueueVisitor`.
// Java: com/google/devtools/build/lib/concurrent/ErrorClassifier.java:19 ErrorClassifier
pub trait ErrorClassifier: Send + Sync {
    /// Used by [`ErrorClassifier::classify`] to classify exceptions. (Note that errors are always
    /// classified as [`ErrorClassification::AsCriticalAsPossible`].)
    // Java: com/google/devtools/build/lib/concurrent/ErrorClassifier.java:57 ErrorClassifier.classifyException
    fn classify_exception(&self, e: &Throwable) -> ErrorClassification;

    /// Classify `e`. If `e` is an error ([`Throwable::is_error`]), it will be classified as
    /// [`ErrorClassification::AsCriticalAsPossible`]. Otherwise, calls
    /// [`ErrorClassifier::classify_exception`].
    ///
    /// PORT: Java's method is `final`; implementations must not override this one.
    /// `Preconditions.checkArgument(e instanceof Exception, e)` has no counterpart: a
    /// [`Throwable`] that is not an error is an exception (see its module's PORT note).
    // Java: com/google/devtools/build/lib/concurrent/ErrorClassifier.java:63 ErrorClassifier.classify
    fn classify(&self, e: &Throwable) -> ErrorClassification {
        if e.is_error() {
            return ErrorClassification::AsCriticalAsPossible;
        }
        self.classify_exception(e)
    }
}

/// `ErrorClassifier.DEFAULT`: always treat exceptions as
/// [`ErrorClassification::NotCritical`].
// Java: com/google/devtools/build/lib/concurrent/ErrorClassifier.java:43 ErrorClassifier.DEFAULT
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultErrorClassifier;

impl ErrorClassifier for DefaultErrorClassifier {
    // Java: com/google/devtools/build/lib/concurrent/ErrorClassifier.java:46 ErrorClassifier.DEFAULT.classifyException
    fn classify_exception(&self, _e: &Throwable) -> ErrorClassification {
        ErrorClassification::NotCritical
    }
}

/// `ErrorClassifier.DEFAULT`.
pub const DEFAULT: DefaultErrorClassifier = DefaultErrorClassifier;

#[cfg(test)]
mod tests {
    // Java: src/test/java/com/google/devtools/build/lib/concurrent/ErrorClassifierTest.java
    use super::*;
    use crate::concurrent::throwable::JavaError;

    // Java: ErrorClassifierTest.testErrorClassificationNaturalOrder
    #[test]
    fn test_error_classification_natural_order() {
        let mut values = ErrorClassification::VALUES;
        values.sort();
        assert_eq!(
            values,
            [
                ErrorClassification::NotCritical,
                ErrorClassification::NotCriticalHigherPriority,
                ErrorClassification::Critical,
                ErrorClassification::CriticalAndLog,
                ErrorClassification::AsCriticalAsPossible,
            ]
        );
    }

    /// Not a Java test: `classify` gives an error the highest classification and hands any other
    /// throwable to `classifyException` (ErrorClassifier.java:63-69).
    #[test]
    fn classify_ranks_an_error_highest_and_asks_for_the_rest() {
        let error = Throwable::from_panic(Box::new(JavaError::new("bad!")));
        let exception = Throwable::from_panic(Box::new("RuntimeException: x"));
        assert_eq!(
            DEFAULT.classify(&error),
            ErrorClassification::AsCriticalAsPossible
        );
        assert_eq!(
            DEFAULT.classify(&exception),
            ErrorClassification::NotCritical
        );
    }
}
