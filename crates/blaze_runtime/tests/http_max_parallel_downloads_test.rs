//! A non-positive `--http_max_parallel_downloads` is refused by the command environment itself
//! (CommandEnvironment.java:308-318, through `BlazeModuleEnvironment.exit`), so every command
//! fails at `beforeCommand`'s `throwPendingException` (CommandEnvironment.java:924), not only a
//! command that creates an executor.

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_protos::failure_details::external_repository::Code;
use blaze_protos::failure_details::failure_detail::Category;
use blaze_runtime::testing::new_command;

#[test]
fn blaze_only_non_positive_http_max_parallel_downloads_sets_the_pending_exception() {
    let t = BuildIntegrationTestCase::new();
    let env = new_command(
        t.get_runtime(),
        "info",
        &["--http_max_parallel_downloads=0"],
    );
    let e = env.get_pending_exception().expect("a pending exception");
    assert_eq!(
        e.get_message(),
        "The maximum number of parallel downloads needs to be a positive number"
    );
    let failure_detail = e
        .get_detailed_exit_code()
        .get_failure_detail()
        .expect("a failure detail");
    match &failure_detail.category {
        Some(Category::ExternalRepository(r)) => {
            assert_eq!(r.code, Code::BadDownloaderConfig as i32)
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn blaze_only_positive_http_max_parallel_downloads_sets_no_pending_exception() {
    let t = BuildIntegrationTestCase::new();
    let env = new_command(
        t.get_runtime(),
        "info",
        &["--http_max_parallel_downloads=1"],
    );
    assert!(env.get_pending_exception().is_none());
}
