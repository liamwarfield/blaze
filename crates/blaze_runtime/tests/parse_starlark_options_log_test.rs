//! The server-log record of a Starlark option that fails to parse:
//! `BlazeOptionHandler.parseStarlarkOptions` logs `logMessage` at INFO with the
//! `OptionsParsingException` as its cause (BlazeOptionHandler.java:445), and the command fails with
//! `logMessage + ": " + e.getMessage()` (`processOptionsParsingException`, :639).
//!
//! Not a Java test (Java does not test this log line). The records are captured by the process's
//! one sink, set before the runtime is made (a sink set first stays). This binary has this one
//! test, so the records are told apart by class and method.

use std::sync::Mutex;

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_util::server_logger::{self, Level};

type Record = (Level, String, String, String, Option<String>);

static RECORDS: Mutex<Vec<Record>> = Mutex::new(Vec::new());

fn capture(level: Level, class: &str, method: &str, message: &str, cause: Option<&str>) {
    RECORDS.lock().unwrap().push((
        level,
        class.to_owned(),
        method.to_owned(),
        message.to_owned(),
        cause.map(str::to_owned),
    ));
}

#[test]
fn blaze_only_a_starlark_option_that_fails_to_parse_is_logged_with_its_exception() {
    server_logger::set_sink(capture);
    let mut t = BuildIntegrationTestCase::new();
    let result = t.run_command("build", &["--nobuild", "--//fake_flag=blahblahblah"]);
    assert!(!result.is_success());
    let detail_message = result
        .get_failure_detail()
        .expect("a failed command has a failure detail")
        .message
        .clone();
    let exception_message = detail_message
        .strip_prefix("Error parsing Starlark options: ")
        .unwrap_or_else(|| panic!("not a Starlark option failure: {detail_message}"))
        .to_owned();
    let records: Vec<Record> = RECORDS
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, class, method, _, _)| {
            class == "com.google.devtools.build.lib.runtime.BlazeOptionHandler"
                && method == "parseStarlarkOptions"
        })
        .cloned()
        .collect();
    assert_eq!(
        records,
        vec![(
            Level::Info,
            "com.google.devtools.build.lib.runtime.BlazeOptionHandler".to_owned(),
            "parseStarlarkOptions".to_owned(),
            "Error parsing Starlark options".to_owned(),
            Some(format!(
                "com.google.devtools.common.options.OptionsParsingException: {exception_message}"
            )),
        )]
    );
}
