//! PORT: Blaze only. The records `BuildEventServiceModule` writes to the server log when a
//! build event transport cannot be created (`reportError`, BuildEventServiceModule.java:189:
//! the message, with the exception as the cause).

use std::sync::Once;

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_util::server_logger::Level;
use parking_lot::Mutex;

/// `(level, source class, source method, message, cause)` of a record.
type Record = (Level, String, String, String, Option<String>);

static RECORDS: Mutex<Vec<Record>> = Mutex::new(Vec::new());

const BES_MODULE: &str = "com.google.devtools.build.lib.buildeventservice.BuildEventServiceModule";

fn capture(level: Level, class: &str, method: &str, message: &str, cause: Option<&str>) {
    RECORDS.lock().push((
        level,
        class.to_owned(),
        method.to_owned(),
        message.to_owned(),
        cause.map(str::to_owned),
    ));
}

/// Installs the capture before a runtime installs the server log's sink (the first sink set
/// stays for the process).
fn install_capture() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| blaze_util::server_logger::set_sink(capture));
}

/// The records with this message.
fn records_with_message(message: &str) -> Vec<Record> {
    RECORDS
        .lock()
        .iter()
        .filter(|record| record.3 == message)
        .cloned()
        .collect()
}

/// A text file transport whose path is a directory cannot be opened: one SEVERE record of
/// `reportError` with the message and the `FileNotFoundException` the open throws.
#[test]
fn blaze_only_a_file_transport_that_cannot_be_opened_is_logged_with_its_exception() {
    install_capture();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_str().unwrap().to_owned();
    let mut t = BuildIntegrationTestCase::new();
    t.add_options(&[&format!("--build_event_text_file={path}")]);
    t.build_target(&[]);
    let message = format!("Unable to write to '{path}'. Omitting --build_event_text_file.");
    assert_eq!(
        records_with_message(&message),
        vec![(
            Level::Severe,
            BES_MODULE.to_owned(),
            "reportError".to_owned(),
            message.clone(),
            Some(format!(
                "java.io.FileNotFoundException: {path} (Is a directory)"
            )),
        )]
    );
}

/// `--runs_per_test` over the limit with `--bes_backend`: one SEVERE record of `reportError`
/// with the message and the `OptionsParsingException` made of it (before any connection).
#[test]
fn blaze_only_the_runs_per_test_refusal_is_logged_with_an_options_parsing_exception() {
    install_capture();
    let limit = blaze_bes::module::RUNS_PER_TEST_LIMIT;
    let mut t = BuildIntegrationTestCase::new();
    t.add_options(&[
        "--bes_backend=grpc://localhost:1",
        &format!("--runs_per_test={}", limit + 1),
    ]);
    t.build_target(&[]);
    let message = format!(
        "The value of --runs_per_test is bigger than {limit} and it will produce build events \
         that are too big for the Build Event Service to handle."
    );
    assert_eq!(
        records_with_message(&message),
        vec![(
            Level::Severe,
            BES_MODULE.to_owned(),
            "reportError".to_owned(),
            message.clone(),
            Some(format!(
                "com.google.devtools.common.options.OptionsParsingException: {message}"
            )),
        )]
    );
}
