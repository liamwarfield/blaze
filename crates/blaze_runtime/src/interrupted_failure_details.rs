//! `InterruptedFailureDetails`: the failure detail of an interruption, as a `DetailedExitCode`
//! or an `AbruptExitException`.

use std::sync::Arc;

use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};

use crate::exit_code::DetailedExitCode;
use crate::module::AbruptExitException;

// Java: com/google/devtools/build/lib/util/InterruptedFailureDetails.java:22 InterruptedFailureDetails

/// A `DetailedExitCode` whose failure detail has `message` and the code `INTERRUPTED`.
// Java: com/google/devtools/build/lib/util/InterruptedFailureDetails.java:30 InterruptedFailureDetails.detailedExitCode
pub fn detailed_exit_code(message: &str) -> DetailedExitCode {
    DetailedExitCode::of(FailureDetail {
        message: message.to_owned(),
        category: Some(Category::Interrupted(failure_details::Interrupted {
            code: failure_details::interrupted::Code::Interrupted as i32,
        })),
    })
}

/// An `AbruptExitException` with the exit code of [`detailed_exit_code`].
// Java: com/google/devtools/build/lib/util/InterruptedFailureDetails.java:42 InterruptedFailureDetails.abruptExitException
pub fn abrupt_exit_exception(message: &str) -> AbruptExitException {
    AbruptExitException::new(detailed_exit_code(message))
}

/// An `AbruptExitException` with the exit code of [`detailed_exit_code`] and `cause`.
// Java: com/google/devtools/build/lib/util/InterruptedFailureDetails.java:55 InterruptedFailureDetails.abruptExitException
pub fn abrupt_exit_exception_with_cause(
    message: &str,
    cause: Arc<dyn std::error::Error + Send + Sync>,
) -> AbruptExitException {
    AbruptExitException::with_cause(detailed_exit_code(message), Some(cause))
}

// Java: src/test/java/com/google/devtools/build/lib/util/InterruptedFailureDetailsTest.java:27 InterruptedFailureDetailsTest
#[cfg(test)]
mod tests {
    use super::*;
    use crate::exit_code::ExitCode;

    // Java: src/test/java/com/google/devtools/build/lib/util/InterruptedFailureDetailsTest.java:30 InterruptedFailureDetailsTest.detailedExitCode
    #[test]
    fn detailed_exit_code() {
        let detailed_exit_code = super::detailed_exit_code("myMessage");
        assert_eq!(
            detailed_exit_code,
            DetailedExitCode::of(FailureDetail {
                message: "myMessage".to_owned(),
                category: Some(Category::Interrupted(failure_details::Interrupted {
                    code: failure_details::interrupted::Code::Interrupted as i32,
                })),
            })
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/InterruptedFailureDetailsTest.java:42 InterruptedFailureDetailsTest.abruptExitException
    #[test]
    fn abrupt_exit_exception() {
        let abrupt_exit_exception = super::abrupt_exit_exception("myMessage");
        assert_eq!(abrupt_exit_exception.get_message(), "myMessage");
        assert_eq!(abrupt_exit_exception.get_exit_code(), ExitCode::INTERRUPTED);
        assert_eq!(
            abrupt_exit_exception.get_detailed_exit_code(),
            &super::detailed_exit_code("myMessage")
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/InterruptedFailureDetailsTest.java:52 InterruptedFailureDetailsTest.abruptExitExceptionWithCause
    #[test]
    fn abrupt_exit_exception_with_cause() {
        #[derive(Debug)]
        struct Cause;
        impl std::fmt::Display for Cause {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("java.lang.Exception")
            }
        }
        impl std::error::Error for Cause {}
        let cause: Arc<dyn std::error::Error + Send + Sync> = Arc::new(Cause);
        let abrupt_exit_exception =
            super::abrupt_exit_exception_with_cause("myMessage", cause.clone());
        assert_eq!(abrupt_exit_exception.get_message(), "myMessage");
        assert!(Arc::ptr_eq(
            abrupt_exit_exception.get_cause().expect("a cause"),
            &cause
        ));
        assert_eq!(abrupt_exit_exception.get_exit_code(), ExitCode::INTERRUPTED);
        assert_eq!(
            abrupt_exit_exception.get_detailed_exit_code(),
            &super::detailed_exit_code("myMessage")
        );
    }
}
