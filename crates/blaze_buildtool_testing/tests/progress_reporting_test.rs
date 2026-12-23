//! Port of `src/test/java/com/google/devtools/build/lib/buildtool/ProgressReportingTest.java`:
//! the progress messages of `ExecutionProgressReceiver`, `ActionExecutionStatusReporter` and
//! `ActionExecutionInactivityWatchdog` through whole builds.
//!
use std::sync::{Arc, Mutex};
use std::time::Duration;

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::EventKind;
use blaze_vfs::testing::{FaultInjectingFileSystem, Hooks};
use blaze_vfs::{DigestHashFunction, FileSystemRef, UnixFileSystem};

/// The file operations the test's file system reports.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ProgressReportingTest.java:36 ProgressReportingTest.PathOp
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PathOp {
    Delete,
}

/// What the test's file system calls before an operation (Java: the `receiver` field, a
/// no-op until a test sets it).
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ProgressReportingTest.java:41 ProgressReportingTest.Receiver
type Receiver = Arc<dyn Fn(&str, PathOp) + Send + Sync>;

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

/// The fixture with the class's `createFileSystem()` override: a Unix file system whose
/// `delete` first reports the path to the test's receiver, then deletes. Returns the receiver's
/// slot, which a test replaces.
///
/// PORT: Java subclasses `UnixFileSystem`; here the test-only delegating file system of
/// blaze_vfs (`FaultInjectingFileSystem`) gives the delete hook, which answers `None` so that
/// the delegate deletes (Java's `super.delete`).
// Java: src/test/java/com/google/devtools/build/lib/buildtool/ProgressReportingTest.java:53 ProgressReportingTest.createFileSystem
fn new_test_case_reporting_deletes() -> (BuildIntegrationTestCase, Arc<Mutex<Receiver>>) {
    let receiver: Arc<Mutex<Receiver>> = Arc::new(Mutex::new(Arc::new(|_, _| {})));
    let hook_receiver = receiver.clone();
    let hooks = Hooks {
        // Java: src/test/java/com/google/devtools/build/lib/buildtool/ProgressReportingTest.java:62 ProgressReportingTest.createFileSystem
        delete: Some(Box::new(move |path| {
            // recordAccess(PathOp.DELETE, path); the lock is not held while the receiver runs.
            let receiver = hook_receiver.lock().unwrap().clone();
            receiver(path, PathOp::Delete);
            None
        })),
        ..Default::default()
    };
    let file_system: FileSystemRef = FaultInjectingFileSystem::new(
        Arc::new(UnixFileSystem::with_hash_attribute_name(
            DigestHashFunction::Sha256,
            String::new(),
        )),
        hooks,
    );
    let mut t = BuildIntegrationTestCase::new_with_file_system(file_system);
    t.set_additional_events_to_collect(&[EventKind::Progress, EventKind::Start]);
    (t, receiver)
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/ProgressReportingTest.java:94 ProgressReportingTest.testPreparingMessage
#[test]
fn test_preparing_message() {
    let (mut t, receiver) = new_test_case_reporting_deletes();
    t.write(
        "x/BUILD",
        &[
            "genrule(",
            "    name = \"x\",",
            "    outs = [\"slowdelete\"],",
            "    cmd = \"touch $@\",",
            ")",
        ],
    );
    let result = t.build_target(&["//x"]);
    assert!(
        result.is_success(),
        "build //x failed: {:?}",
        result.get_exit_code()
    );
    let artifacts = t.get_artifacts("//x:x");
    assert_eq!(artifacts.len(), 1, "{artifacts:?}");
    let output = artifacts[0].get_path();
    assert!(output.delete().unwrap());
    let output_path = output.get_path_string().to_owned();
    *receiver.lock().unwrap() = Arc::new(move |path, op| {
        if path == output_path && op == PathOp::Delete {
            // The action deletes its output while it prepares; holding that delete for 4 s
            // gives the status reporter time to print a "Preparing:" message.
            std::thread::sleep(Duration::from_secs(4));
        }
    });
    t.add_options(&["--progress_report_interval=1"]);

    let result = t.build_target(&["//x"]);
    assert!(
        result.is_success(),
        "build //x failed: {:?}",
        result.get_exit_code()
    );
    t.assert_contains_event("Preparing:");
    t.assert_contains_event("Executing genrule //x:x");
}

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
