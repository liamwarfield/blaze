//! Tests of the `logUnexpected` defaults of `blaze_util::bug_report::BugReporter`
//! (BugReporter.java:36, :42). Not from JUnit: BugReporter has no test class of its own. The
//! expected records follow the defaults' contract (each calls `BugReport.logUnexpected`, whose
//! warning is "Unexpected state: " and the message, BugReport.java:165, :178), not the oracle.
//!
//! This binary sets the process-wide server log sink (once per process) to its own capture, so
//! no other test's sink can take its records. Each free function keeps its own 50 ms rate limit;
//! only the default test calls them, once each.

use std::sync::Mutex;

use blaze_util::bug_report::BugReporter;
use blaze_util::server_logger;

type Record = (server_logger::Level, String, String, Option<String>);

static RECORDS: Mutex<Vec<Record>> = Mutex::new(Vec::new());

fn capture(
    level: server_logger::Level,
    _class: &str,
    method: &str,
    message: &str,
    cause: Option<&str>,
) {
    RECORDS.lock().unwrap().push((
        level,
        method.to_owned(),
        message.to_owned(),
        cause.map(str::to_owned),
    ));
}

/// Whether a bug report crashes here (BugReport.java:78), as in the module: under Bazel's test
/// runner (`TEST_TMPDIR` set) unless `ENABLE_BUG_REPORT_LOGGING_IN_TEST` is set.
fn reports_crash() -> bool {
    std::env::var_os("TEST_TMPDIR").is_some()
        && std::env::var_os("ENABLE_BUG_REPORT_LOGGING_IN_TEST").is_none()
}

/// Overrides neither default.
struct PlainReporter;

impl BugReporter for PlainReporter {
    fn send_bug_report(&self, exception: &str) {
        panic!("unexpected send_bug_report: {exception}");
    }

    fn send_non_fatal_bug_report(&self, exception: &str) {
        panic!("unexpected send_non_fatal_bug_report: {exception}");
    }
}

/// Overrides both defaults and records the calls, as BuildIntegrationTestCase's reporter does
/// (BuildIntegrationTestCase.java:1272, :1278).
#[derive(Default)]
struct RecordingReporter {
    calls: Mutex<Vec<(Option<String>, String)>>,
}

impl BugReporter for RecordingReporter {
    fn log_unexpected(&self, message: &str) {
        self.calls.lock().unwrap().push((None, message.to_owned()));
    }

    fn log_unexpected_with_cause(&self, exception: &str, message: &str) {
        self.calls
            .lock()
            .unwrap()
            .push((Some(exception.to_owned()), message.to_owned()));
    }

    fn send_bug_report(&self, exception: &str) {
        panic!("unexpected send_bug_report: {exception}");
    }

    fn send_non_fatal_bug_report(&self, exception: &str) {
        panic!("unexpected send_non_fatal_bug_report: {exception}");
    }
}

#[test]
fn blaze_only_overriding_reporter_gets_both_log_unexpected_calls() {
    server_logger::set_sink(capture);
    let reporter = RecordingReporter::default();
    let dyn_reporter: &dyn BugReporter = &reporter;
    dyn_reporter.log_unexpected("override: //a:plain");
    dyn_reporter.log_unexpected_with_cause("java.io.IOException: disk", "override: //a:cause");
    assert_eq!(
        *reporter.calls.lock().unwrap(),
        vec![
            (None, "override: //a:plain".to_owned()),
            (
                Some("java.io.IOException: disk".to_owned()),
                "override: //a:cause".to_owned()
            ),
        ]
    );
    let leaked: Vec<Record> = RECORDS
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.2.contains("override: "))
        .cloned()
        .collect();
    assert!(leaked.is_empty(), "{leaked:?}");
}

#[test]
fn blaze_only_default_methods_reach_the_free_functions() {
    if reports_crash() {
        // Under Bazel's test runner the report is a crash (a panic), as in Java.
        return;
    }
    server_logger::set_sink(capture);
    let reporter: &dyn BugReporter = &PlainReporter;
    reporter.log_unexpected("default: //a:plain");
    reporter.log_unexpected_with_cause("java.io.IOException: disk", "default: //a:cause");
    let records: Vec<Record> = RECORDS
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.2.contains("default: "))
        .cloned()
        .collect();
    assert_eq!(
        records,
        vec![
            (
                server_logger::Level::Warning,
                "logUnexpected".to_owned(),
                "Unexpected state: default: //a:plain [CONTEXT ratelimit_period=\"50 MILLISECONDS\" ]"
                    .to_owned(),
                None,
            ),
            (
                server_logger::Level::Warning,
                "logUnexpected".to_owned(),
                "Unexpected state: default: //a:cause [CONTEXT ratelimit_period=\"50 MILLISECONDS\" ]"
                    .to_owned(),
                Some("java.io.IOException: disk".to_owned()),
            ),
        ]
    );
}
