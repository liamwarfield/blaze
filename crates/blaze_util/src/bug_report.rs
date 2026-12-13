//! `BugReport.sendBugReport` for the code below the runtime: an unexpected state that is not a
//! crash is reported and the program continues.
//!
//! PORT: Bazel reports to a remote logging service only from a Google-internal release; in a
//! Bazel release (a binary with a build label, `BlazeVersionInfo.isReleasedBlaze`) the report is
//! the server log records of `logException`, and in a binary without one a single INFO record.
//! In a test (`TestType.isInTest`, unless `ENABLE_BUG_REPORT_LOGGING_IN_TEST` is set) a bug
//! report crashes: Java rethrows the exception, Blaze panics with its text.

use std::sync::OnceLock;

use crate::server_logger;

static RELEASED: OnceLock<bool> = OnceLock::new();

/// `SHOULD_NOT_SEND_BUG_REPORT_BECAUSE_IN_TEST`.
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:78 BugReport.SHOULD_NOT_SEND_BUG_REPORT_BECAUSE_IN_TEST
fn should_not_send_bug_report_because_in_test() -> bool {
    static VALUE: OnceLock<bool> = OnceLock::new();
    *VALUE.get_or_init(|| {
        crate::test_type::TestType::is_in_test()
            && std::env::var_os("ENABLE_BUG_REPORT_LOGGING_IN_TEST").is_none()
    })
}

/// Records `BlazeVersionInfo.instance().isReleasedBlaze()` (set once by the runtime).
pub fn set_released(released: bool) {
    let _ = RELEASED.set(released);
}

const CLASS: &str = "com.google.devtools.build.lib.bugreport.BugReport";

/// `BugReport.sendBugReport(String message, Object... args)`: reports a new
/// `IllegalStateException(message)`.
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:195 BugReport.sendBugReport
pub fn send_bug_report(message: &str) {
    send_bug_report_internal(&format!("java.lang.IllegalStateException: {message}"));
}

/// `BugReport.sendBugReport(Throwable)` of an exception whose `toString()` is `exception`.
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:203 BugReport.sendBugReport
pub fn send_bug_report_throwable(exception: &str) {
    send_bug_report_internal(exception);
}

/// `BugReport.sendNonFatalBugReport(Throwable)` of an exception whose `toString()` is
/// `exception`. PORT: the fatal flag only sets the level of the remote log record, which Bazel
/// does not send (see `log_exception`).
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:219 BugReport.sendNonFatalBugReport
pub fn send_non_fatal_bug_report(exception: &str) {
    send_bug_report_internal(exception);
}

/// `BugReport.logUnexpected(message)`: a bug report in tests, a warning otherwise, logged
/// `atMostEvery(50, MILLISECONDS)` (Flogger: one record per 50 ms for this log statement, the
/// others counted and skipped). Flogger adds the rate limit to the record's context, which the
/// server log prints after the message: `[CONTEXT ratelimit_period="50 MILLISECONDS" ]`, with
/// ` [skipped: N]` inside the quotes when records were skipped since the last one.
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:165 BugReport.logUnexpected
pub fn log_unexpected(message: &str) {
    if should_not_send_bug_report_because_in_test() {
        send_bug_report(message);
    } else if let Some(skipped) = LOG_UNEXPECTED_RATE_LIMIT.check(std::time::Instant::now()) {
        server_logger::warning(
            CLASS,
            "logUnexpected",
            &format!(
                "Unexpected state: {message}{}",
                LOG_UNEXPECTED_RATE_LIMIT.log_context(skipped)
            ),
            None,
        );
    }
}

/// `logger.atWarning().atMostEvery(50, MILLISECONDS)` of `logUnexpected`.
static LOG_UNEXPECTED_RATE_LIMIT: crate::rate_limit::RateLimitPeriod =
    crate::rate_limit::RateLimitPeriod::new(50, crate::rate_limit::TimeUnit::MILLISECONDS);

/// `BugReport.logUnexpected(Exception e, message)` of an exception whose `toString()` is
/// `exception`: a bug report in tests (`new IllegalStateException(message, e)`, whose
/// `toString()` does not show the cause), otherwise a warning with the exception as its cause,
/// logged `atMostEvery(50, MILLISECONDS)`. Flogger keeps a rate limit per log statement, and this
/// overload is a statement of its own: it does not share [`log_unexpected`]'s.
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:178 BugReport.logUnexpected
pub fn log_unexpected_with_cause(exception: &str, message: &str) {
    if should_not_send_bug_report_because_in_test() {
        send_bug_report(message);
    } else if let Some(skipped) =
        LOG_UNEXPECTED_WITH_CAUSE_RATE_LIMIT.check(std::time::Instant::now())
    {
        server_logger::warning(
            CLASS,
            "logUnexpected",
            &format!(
                "Unexpected state: {message}{}",
                LOG_UNEXPECTED_WITH_CAUSE_RATE_LIMIT.log_context(skipped)
            ),
            Some(exception),
        );
    }
}

/// `logger.atWarning().atMostEvery(50, MILLISECONDS).withCause(e)` of
/// `logUnexpected(Exception, ...)`.
static LOG_UNEXPECTED_WITH_CAUSE_RATE_LIMIT: crate::rate_limit::RateLimitPeriod =
    crate::rate_limit::RateLimitPeriod::new(50, crate::rate_limit::TimeUnit::MILLISECONDS);

// Java: com/google/devtools/build/lib/bugreport/BugReport.java:223 BugReport.sendBugReportInternal
fn send_bug_report_internal(exception: &str) {
    if should_not_send_bug_report_because_in_test() {
        // `Throwables.throwIfUnchecked(exception)`: the exception (an IllegalStateException) is
        // rethrown. PORT: a panic with its text.
        panic!("{exception}");
    }
    if !RELEASED.get().copied().unwrap_or(false) {
        server_logger::info(
            CLASS,
            "sendBugReportInternal",
            "(Not a released binary; not logged.)",
        );
        return;
    }
    log_exception(exception);
}

/// PORT: `LoggingUtil.logToRemote` has no remote logger in Bazel (`installRemoteLogger` is
/// called only by Google-internal modules), so only the local records remain.
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:447 BugReport.logException
fn log_exception(exception: &str) {
    server_logger::severe(CLASS, "logException", "Exception", Some(exception));
    server_logger::info(CLASS, "logException", "Calling logToRemote");
    server_logger::info(CLASS, "logException", "Call to logToRemote complete");
}

/// Logs bug reports.
///
/// This interface is generally fulfilled by [`default_instance`]. It exists to facilitate
/// alternate implementations in tests that intentionally send bug reports, since the default
/// instance throws (panics) if invoked during a test case.
///
/// PORT: an exception is its `toString()` text (the reports carry no Java exception object);
/// `handleCrash` and the `logUnexpected` defaults are not ported here (their callers use the
/// process-wide functions of this module and the runtime's crash handling).
// Java: com/google/devtools/build/lib/bugreport/BugReporter.java:28 BugReporter
pub trait BugReporter: Send + Sync {
    /// `sendBugReport(Throwable exception)` of an exception whose `toString()` is `exception`.
    // Java: com/google/devtools/build/lib/bugreport/BugReporter.java:53 BugReporter.sendBugReport
    // Java: com/google/devtools/build/lib/bugreport/BugReporter.java:58 BugReporter.sendBugReport
    fn send_bug_report(&self, exception: &str);

    /// Reports a non-fatal exception.
    // Java: com/google/devtools/build/lib/bugreport/BugReporter.java:61 BugReporter.sendNonFatalBugReport
    fn send_non_fatal_bug_report(&self, exception: &str);
}

/// `BugReport.REPORTER_INSTANCE`: reports through the process-wide functions above.
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:57 BugReport.REPORTER_INSTANCE
pub struct DefaultBugReporter;

impl BugReporter for DefaultBugReporter {
    fn send_bug_report(&self, exception: &str) {
        send_bug_report_throwable(exception);
    }

    fn send_non_fatal_bug_report(&self, exception: &str) {
        send_non_fatal_bug_report(exception);
    }
}

// Java: com/google/devtools/build/lib/bugreport/BugReporter.java:30 BugReporter.defaultInstance
pub fn default_instance() -> std::sync::Arc<dyn BugReporter> {
    static INSTANCE: OnceLock<std::sync::Arc<dyn BugReporter>> = OnceLock::new();
    INSTANCE
        .get_or_init(|| std::sync::Arc::new(DefaultBugReporter))
        .clone()
}

#[cfg(test)]
mod log_unexpected_with_cause_tests {
    use std::sync::Mutex;

    use super::*;

    type Record = (server_logger::Level, String, String, String, Option<String>);

    static RECORDS: Mutex<Vec<Record>> = Mutex::new(Vec::new());

    fn capture(
        level: server_logger::Level,
        class: &str,
        method: &str,
        message: &str,
        cause: Option<&str>,
    ) {
        RECORDS.lock().unwrap().push((
            level,
            class.to_owned(),
            method.to_owned(),
            message.to_owned(),
            cause.map(str::to_owned),
        ));
    }

    /// Outside a test binary (`TEST_TMPDIR` unset, as under `cargo test`): one WARNING record with
    /// the cause, then nothing within the 50 ms; the next record counts the skipped one.
    #[test]
    fn logs_a_warning_with_its_cause_at_most_every_50_milliseconds() {
        if should_not_send_bug_report_because_in_test() {
            // Under Bazel's test runner the report is a crash (a panic), as in Java.
            return;
        }
        server_logger::set_sink(capture);
        log_unexpected_with_cause("java.io.IOException: disk", "Unexpected cause: //a:b");
        log_unexpected_with_cause("java.io.IOException: disk", "Unexpected cause: //a:c");
        std::thread::sleep(std::time::Duration::from_millis(60));
        log_unexpected_with_cause("java.io.IOException: disk", "Unexpected cause: //a:d");
        let records: Vec<Record> = RECORDS
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.3.starts_with("Unexpected state: Unexpected cause"))
            .cloned()
            .collect();
        assert_eq!(records.len(), 2, "{records:?}");
        assert_eq!(
            records[0],
            (
                server_logger::Level::Warning,
                CLASS.to_owned(),
                "logUnexpected".to_owned(),
                "Unexpected state: Unexpected cause: //a:b [CONTEXT ratelimit_period=\"50 MILLISECONDS\" ]"
                    .to_owned(),
                Some("java.io.IOException: disk".to_owned()),
            )
        );
        assert_eq!(
            records[1].3,
            "Unexpected state: Unexpected cause: //a:d [CONTEXT ratelimit_period=\"50 MILLISECONDS [skipped: 1]\" ]"
        );
    }
}
