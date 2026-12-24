//! Tests of `BuildIntegrationTestCase.RecordingBugReporter`
//! (src/test/java/com/google/devtools/build/lib/buildtool/util/BuildIntegrationTestCase.java:1255):
//! its two `logUnexpected` overrides (:1272, :1278) report through its own `sendBugReport`, so
//! the recording reporter keeps them. Java has no test of this class; these are blaze_only.

use blaze_buildtool_testing::RecordingBugReporter;
use blaze_util::bug_report::BugReporter;

/// `logUnexpected(message, args)` records `new IllegalStateException(message)`, whose
/// `toString()` is the class name, ": " and the message (Throwable.toString).
#[test]
fn blaze_only_log_unexpected_is_recorded_as_an_illegal_state_exception() {
    let reporter = RecordingBugReporter::default();
    reporter.log_unexpected("Non-source artifact had SourceArtifactException: //foo:bar");
    assert_eq!(
        reporter.get_exceptions(),
        vec![
            "java.lang.IllegalStateException: Non-source artifact had \
             SourceArtifactException: //foo:bar"
                .to_owned()
        ]
    );
}

/// `logUnexpected(e, message, args)` records `new IllegalStateException(message, e)`; the cause
/// is not part of its `toString()`.
#[test]
fn blaze_only_log_unexpected_with_cause_records_the_message_without_the_cause() {
    let reporter = RecordingBugReporter::default();
    reporter.log_unexpected_with_cause(
        "java.io.IOException: disk on fire",
        "Unexpected failure reading foo",
    );
    assert_eq!(
        reporter.get_exceptions(),
        vec!["java.lang.IllegalStateException: Unexpected failure reading foo".to_owned()]
    );
}
