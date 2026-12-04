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
        let skipped = if skipped > 0 {
            format!(" [skipped: {skipped}]")
        } else {
            String::new()
        };
        server_logger::warning(
            CLASS,
            "logUnexpected",
            &format!(
                "Unexpected state: {message} [CONTEXT ratelimit_period=\"50 MILLISECONDS{skipped}\" ]"
            ),
            None,
        );
    }
}

static LOG_UNEXPECTED_RATE_LIMIT: RateLimit = RateLimit::new(std::time::Duration::from_millis(50));

/// Flogger's `atMostEvery` state of one log statement: when it last logged and how many records
/// it skipped since.
// Java (Flogger): com/google/common/flogger/RateLimitPeriod.java RateLimitPeriod
struct RateLimit {
    period: std::time::Duration,
    state: std::sync::Mutex<(Option<std::time::Instant>, u64)>,
}

impl RateLimit {
    const fn new(period: std::time::Duration) -> RateLimit {
        RateLimit {
            period,
            state: std::sync::Mutex::new((None, 0)),
        }
    }

    /// `Some(skipped)` when a record at `now` is logged (the count of records skipped since the
    /// last logged one), `None` when it is skipped.
    fn check(&self, now: std::time::Instant) -> Option<u64> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match state.0 {
            Some(last) if now.duration_since(last) < self.period => {
                state.1 += 1;
                None
            }
            _ => {
                let skipped = state.1;
                *state = (Some(now), 0);
                Some(skipped)
            }
        }
    }
}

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
mod tests {
    use super::*;

    #[test]
    fn rate_limit_logs_once_per_period_and_counts_skips() {
        let limit = RateLimit::new(std::time::Duration::from_millis(50));
        let t0 = std::time::Instant::now();
        let ms = std::time::Duration::from_millis;
        assert_eq!(limit.check(t0), Some(0));
        assert_eq!(limit.check(t0 + ms(10)), None);
        assert_eq!(limit.check(t0 + ms(49)), None);
        assert_eq!(limit.check(t0 + ms(50)), Some(2));
        assert_eq!(limit.check(t0 + ms(120)), Some(0));
    }
}
