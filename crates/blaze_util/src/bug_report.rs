//! `BugReport.sendBugReport` for the code below the runtime: an unexpected state that is not a
//! crash is reported and the program continues.
//!
//! PORT: in a Bazel release (a binary with a build label, `BlazeVersionInfo.isReleasedBlaze`)
//! the report is the server log records of `logException` and a record to the remote logger
//! ([`crate::logging_util`], which Bazel installs only inside a test); in a binary without a
//! build label it is a single INFO record. In a test (`TestType.isInTest`, unless
//! `ENABLE_BUG_REPORT_LOGGING_IN_TEST` is set) a bug report crashes: Java rethrows the
//! exception, Blaze panics with its text.

use std::sync::{Mutex, OnceLock};

use crate::server_logger;

static RELEASED: OnceLock<bool> = OnceLock::new();

/// `runtime.getProductName()` of the runtime last given to `BugReport.setRuntime`; `None` before
/// one is set.
static PRODUCT_NAME: Mutex<Option<String>> = Mutex::new(None);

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

/// Records the product name of the runtime `BugReport.setRuntime` sets; `None` for no runtime.
///
/// PORT: not ported yet: the caller, blaze_runtime bugreport.rs `BugReport::set_runtime`
/// (BugReport.java:99-104), does not call this yet, so the product name is "<unknown>" until it
/// does.
pub fn set_product_name(name: Option<String>) {
    *PRODUCT_NAME.lock().unwrap_or_else(|e| e.into_inner()) = name;
}

// Java: com/google/devtools/build/lib/bugreport/BugReport.java:106 BugReport.getProductName
fn get_product_name() -> String {
    PRODUCT_NAME
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| "<unknown>".to_owned())
}

const CLASS: &str = "com.google.devtools.build.lib.bugreport.BugReport";

/// `BugReport.sendBugReport(String message, Object... args)`: reports a new
/// `IllegalStateException(message)`.
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:195 BugReport.sendBugReport
pub fn send_bug_report(message: &str) {
    send_bug_report_throwable(&format!("java.lang.IllegalStateException: {message}"));
}

/// `BugReport.sendBugReport(Throwable)` of an exception whose `toString()` is `exception`.
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:203 BugReport.sendBugReport
pub fn send_bug_report_throwable(exception: &str) {
    send_bug_report_with_args(exception, &[], &[]);
}

/// `BugReport.sendBugReport(Throwable, List<String> args, String... values)` of an exception
/// whose `toString()` is `exception`: a crash report with the command's arguments and extra
/// values.
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:214 BugReport.sendBugReport
pub fn send_bug_report_with_args(exception: &str, args: &[String], values: &[&str]) {
    send_bug_report_internal(exception, true, &filter_args(args), values);
}

/// `BugReport.sendNonFatalBugReport(Throwable)` of an exception whose `toString()` is
/// `exception`.
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:219 BugReport.sendNonFatalBugReport
pub fn send_non_fatal_bug_report(exception: &str) {
    send_bug_report_internal(exception, false, &[], &[]);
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
fn send_bug_report_internal(exception: &str, is_fatal: bool, args: &[String], values: &[&str]) {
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
    log_exception(exception, is_fatal, &filter_args(args), values);
}

/// Removes the arguments a report leaves out: the client's environment (`--client_env=`, which
/// may hold secrets) and `--default_override=`. PORT: a Rust slice is never null and holds no
/// null element, so Java's two null checks have nothing to test.
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:423 BugReport.filterArgs
fn filter_args(args: &[String]) -> Vec<String> {
    args.iter()
        .filter(|arg| !arg.starts_with("--client_env=") && !arg.starts_with("--default_override="))
        .cloned()
        .collect()
}

/// Logs the exception to the server log, then sends it to the remote logger
/// ([`crate::logging_util`]) at SEVERE for a crash and WARNING otherwise, with the product name,
/// the kind of report and the arguments as its message and `values` as its parameters.
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:447 BugReport.logException
fn log_exception(exception: &str, is_crash: bool, args: &[String], values: &[&str]) {
    server_logger::severe(CLASS, "logException", "Exception", Some(exception));
    // PORT: skipped, Rust has no OOM detector (blaze_runtime bugreport.rs:716), so the "While OOMing, " preamble (:451) is never chosen: CrashFailureDetails.oomDetected
    let mut preamble = get_product_name();
    let level = if is_crash {
        server_logger::Level::Severe
    } else {
        server_logger::Level::Warning
    };
    if !is_crash {
        preamble.push_str(" had a non fatal error with args: ");
    } else {
        // PORT: skipped, Rust has no OutOfMemoryError (blaze_runtime bugreport.rs:716), so the " OOMError: " branch (:455-456) is never taken: BugReport.logException
        preamble.push_str(" crashed with args: ");
    }

    server_logger::info(CLASS, "logException", "Calling logToRemote");
    crate::logging_util::log_to_remote_with_values(
        level,
        &format!("{preamble}{}", args.join(" ")),
        Some(exception),
        values,
    );
    server_logger::info(CLASS, "logException", "Call to logToRemote complete");
}

/// Logs bug reports.
///
/// This interface is generally fulfilled by [`default_instance`]. It exists to facilitate
/// alternate implementations in tests that intentionally send bug reports, since the default
/// instance throws (panics) if invoked during a test case.
///
/// PORT: an exception is its `toString()` text (the reports carry no Java exception object), and
/// a message is the text after `String.format` (the caller formats it); `handleCrash` is not
/// ported here (its callers use the runtime's crash handling).
// Java: com/google/devtools/build/lib/bugreport/BugReporter.java:28 BugReporter
pub trait BugReporter: Send + Sync {
    /// Reports an unexpected state through [`log_unexpected`] (the default).
    // Java: com/google/devtools/build/lib/bugreport/BugReporter.java:36 BugReporter.logUnexpected
    fn log_unexpected(&self, message: &str) {
        log_unexpected(message);
    }

    /// Reports an unexpected state with the exception whose `toString()` is `exception` through
    /// [`log_unexpected_with_cause`] (the default).
    // Java: com/google/devtools/build/lib/bugreport/BugReporter.java:42 BugReporter.logUnexpected
    fn log_unexpected_with_cause(&self, exception: &str, message: &str) {
        log_unexpected_with_cause(exception, message);
    }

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

#[cfg(test)]
mod log_exception_tests {
    use std::sync::Arc;

    use super::*;
    use crate::logging_util::capture::Capture;
    use crate::logging_util::install_remote_logger_for_testing;

    // The cases of BugReportTest.logException with oomDetectorOverride=true, and the
    // ExceptionType.OOM case, are not ported: Rust has no OOM detector or OutOfMemoryError
    // (docs/not-ported.md).

    // Java: com/google/devtools/build/lib/bugreport/BugReportTest.java:191 BugReportTest.logException
    fn log_exception_case(
        exception: &str,
        is_fatal: bool,
        level: server_logger::Level,
        expected_message: &str,
    ) {
        let _guard = crate::logging_util::TEST_SLOT_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let capture = Arc::new(Capture::default());
        install_remote_logger_for_testing(Some(capture.clone()));
        set_product_name(Some("myProductName".to_owned()));

        log_exception(
            exception,
            is_fatal,
            &["arg".to_owned(), "foo".to_owned()],
            &[],
        );
        install_remote_logger_for_testing(None);
        set_product_name(None);

        let got = capture.0.lock().unwrap()[0].clone();
        assert_eq!(got.message, expected_message);
        assert_eq!(got.thrown.as_deref(), Some(exception));
        assert_eq!(got.level, level);
    }

    /// `logException[FATAL]`.
    #[test]
    fn log_exception_fatal() {
        log_exception_case(
            "java.lang.RuntimeException: fatal exception",
            true,
            server_logger::Level::Severe,
            "myProductName crashed with args: arg foo",
        );
    }

    /// `logException[NONFATAL]`.
    #[test]
    fn log_exception_nonfatal() {
        log_exception_case(
            "java.lang.IllegalStateException: bug report",
            false,
            server_logger::Level::Warning,
            "myProductName had a non fatal error with args: arg foo",
        );
    }
}
