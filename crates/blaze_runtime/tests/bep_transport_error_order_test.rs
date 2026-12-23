//! PORT: Blaze only. `createBepTransports` reports a file transport that cannot be opened
//! before it creates the Build Event Service transport (BuildEventServiceModule.java:851, :924),
//! and the first exit of the command's modules is the one the command keeps.

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::EventKind;

/// A text file transport at a directory and `--runs_per_test` over the limit with
/// `--bes_backend`. The oracle (9.3.2) prints, in this order, `ERROR: <dir> (Is a directory)`,
/// `ERROR: The value of --runs_per_test is bigger than 100000 ...` and the exit's
/// `ERROR: Unable to write to '<dir>'. Omitting --build_event_text_file. <dir> (Is a
/// directory)`, and exits with 36.
#[test]
fn blaze_only_a_file_transport_error_is_reported_before_the_bes_transport_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_str().unwrap().to_owned();
    let limit = blaze_bes::module::RUNS_PER_TEST_LIMIT;
    let mut t = BuildIntegrationTestCase::new();
    t.add_options(&[
        &format!("--build_event_text_file={path}"),
        "--bes_backend=grpc://localhost:1",
        &format!("--runs_per_test={}", limit + 1),
    ]);
    let (exit_code, failure_message) = {
        let result = t.build_target(&[]);
        (
            result.get_exit_code().get_numeric_exit_code(),
            result
                .get_failure_detail()
                .map(|detail| detail.message.clone()),
        )
    };
    let runs_per_test = format!(
        "The value of --runs_per_test is bigger than {limit} and it will produce build events \
         that are too big for the Build Event Service to handle."
    );
    let is_a_directory = format!("{path} (Is a directory)");
    let errors: Vec<String> = t
        .events()
        .iter()
        .filter(|e| matches!(e.get_kind(), EventKind::Error))
        .map(|e| e.get_message().into_owned())
        .filter(|m| *m == is_a_directory || *m == runs_per_test)
        .collect();
    assert_eq!(errors, [is_a_directory.clone(), runs_per_test]);
    assert_eq!(exit_code, 36);
    assert_eq!(
        failure_message.as_deref(),
        Some(
            format!(
                "Unable to write to '{path}'. Omitting --build_event_text_file. {is_a_directory}"
            )
            .as_str()
        )
    );
}
