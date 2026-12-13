//! Port of `src/test/java/com/google/devtools/build/lib/buildtool/ProgressReportingTest.java`:
//! the progress messages of `ExecutionProgressReceiver`, `ActionExecutionStatusReporter` and
//! `ActionExecutionInactivityWatchdog` through whole builds.
//!
use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::EventKind;

/// The fixture with the class's `additionalEventsToCollect()`: PROGRESS and START.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ProgressReportingTest.java:48 ProgressReportingTest.additionalEventsToCollect
fn new_test_case() -> BuildIntegrationTestCase {
    let mut t = BuildIntegrationTestCase::new();
    t.set_additional_events_to_collect(&[EventKind::Progress, EventKind::Start]);
    t
}

/// Tests that [for tool] tags are added to the progress messages of actions in the exec
/// configuration, but not in the target configuration.
///
/// PORT: `AnalysisMock.get().pySupport().setup(mockToolsConfig)` writes Python mock tools that
/// these genrules do not use; the fixture builds with the real tools.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ProgressReportingTest.java:74 ProgressReportingTest.testAdditionalInfo
#[test]
fn test_additional_info() {
    let mut t = new_test_case();
    t.write(
        "x/BUILD",
        &[
            "genrule(name = 'tool',",
            "          outs = ['sometool'],",
            "          cmd = 'touch $@')",
            "genrule(name = 'x',",
            "        outs = ['out'],        cmd = 'echo test > $@',        tools = [':tool'])",
        ],
    );

    let result = t.build_target(&["//x"]);
    assert!(
        result.is_success(),
        "build //x failed: {:?}",
        result.get_exit_code()
    );

    t.assert_contains_event("Executing genrule //x:tool [for tool]");
    t.assert_contains_event("Executing genrule //x:x");
    t.assert_does_not_contain_event("Executing genrule //x:x [for tool]");
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ProgressReportingTest.java:94 ProgressReportingTest.testPreparingMessage
#[test]
#[ignore = "needs a file system hook in BuildIntegrationTestCase: Java overrides createFileSystem with a UnixFileSystem whose delete of the action's output blocks for 4 s, so that the inactivity watchdog prints \"Preparing:\"; waits on exec-6 (the harness's file system hook is not written yet)"]
fn test_preparing_message() {}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ProgressReportingTest.java:128 ProgressReportingTest.testWaitForResources
#[test]
fn test_wait_for_resources() {
    let mut t = new_test_case();
    t.write(
        "x/BUILD",
        &[
            "genrule(",
            "    name = \"x\",",
            "    outs = [\"x.out\"],",
            "    cmd = \"sleep 3; touch $@\",",
            "    local = 1,",
            ")",
            "",
            "genrule(",
            "    name = \"y\",",
            "    outs = [\"y.out\"],",
            "    cmd = \"sleep 3; touch $@\",",
            "    local = 1,",
            ")",
        ],
    );
    // GenRuleAction currently specifies 300,1.0,0.0. If that changes, this may have to be changed
    // in order to keep exactly one genrule running at a time.
    t.add_options(&[
        "--progress_report_interval=1",
        "--local_resources=cpu=1",
        "--local_resources=memory=1000",
        "--show_progress_rate_limit=-1",
    ]);
    let result = t.build_target(&["//x:x", "//x:y"]);
    assert!(
        result.is_success(),
        "build failed: {:?}",
        result.get_exit_code()
    );

    t.assert_contains_event("Scheduling:");
    t.assert_contains_event("Executing genrule //x:x");
    t.assert_contains_event("Executing genrule //x:y");
}
