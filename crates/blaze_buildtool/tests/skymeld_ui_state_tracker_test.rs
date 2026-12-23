//! Port of `runtime/SkymeldUiStateTrackerTest.java` (src/test/java). The Skymeld tracker is
//! `UiStateTracker::new_skymeld`; the events of the Java test are the arguments of the tracker's
//! methods (see `ui_state_tracker.rs`).

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use blaze_actions::ActionLookupData;
use blaze_buildtool::runtime::ui_state_tracker::{
    AnalysisProgress, BuildStatus, ExecutionProgress, PackageProgress, UiStateTracker,
};
use blaze_events::Clock;
use blaze_events::terminal_writers::{LoggingTerminalWriter, PositionAwareAnsiTerminalWriter};

// Java: src/test/java/com/google/devtools/build/lib/runtime/SkymeldUiStateTrackerTest.java:47 SkymeldUiStateTrackerTest

/// `testutil/ManualClock`: a clock that moves only when told to.
// Java: src/test/java/com/google/devtools/build/lib/testutil/ManualClock.java:26 ManualClock
#[derive(Default)]
struct ManualClock {
    current_time_millis: AtomicI64,
}

impl Clock for ManualClock {
    // Java: src/test/java/com/google/devtools/build/lib/testutil/ManualClock.java:30 ManualClock.currentTimeMillis
    fn current_time_millis(&self) -> i64 {
        self.current_time_millis.load(Ordering::SeqCst)
    }

    /// Shifted by 1000 s, so that callers cannot take nano time for wall time.
    // Java: src/test/java/com/google/devtools/build/lib/testutil/ManualClock.java:40 ManualClock.nanoTime
    fn nano_time(&self) -> i64 {
        self.current_time_millis.load(Ordering::SeqCst) * 1_000_000 + 1000 * 1_000_000_000
    }
}

fn new_tracker(clock: &Arc<ManualClock>) -> UiStateTracker {
    UiStateTracker::new_skymeld(clock.clone(), 0)
}

/// `new ExecutionProgressReceiver(0, null)`: nothing completed of nothing.
struct DummyExecutionProgressReceiver;

impl ExecutionProgress for DummyExecutionProgressReceiver {
    fn get_progress_string(&self) -> String {
        "[0 / 0]".into()
    }
    fn has_actions_in_flight(&self) -> bool {
        false
    }
    fn action_completed(&self, _action_lookup_data: &ActionLookupData) {}
}

/// `mockPackageProgressReceiver(state, activity)`: `progressState()` returns the pair.
// Java: src/test/java/com/google/devtools/build/lib/runtime/SkymeldUiStateTrackerTest.java:259 SkymeldUiStateTrackerTest.mockPackageProgressReceiver
struct FixedPackageProgress(String, String);

impl PackageProgress for FixedPackageProgress {
    fn progress_state(&self) -> (String, String) {
        (self.0.clone(), self.1.clone())
    }
}

fn mock_package_progress_receiver(state: &str, activity: &str) -> Arc<dyn PackageProgress> {
    Arc::new(FixedPackageProgress(state.into(), activity.into()))
}

/// `mockAnalysisProgressReceiver(progress)`: `getProgressString()` returns it.
// Java: src/test/java/com/google/devtools/build/lib/runtime/SkymeldUiStateTrackerTest.java:266 SkymeldUiStateTrackerTest.mockAnalysisProgressReceiver
struct FixedAnalysisProgress(String);

impl AnalysisProgress for FixedAnalysisProgress {
    fn get_progress_string(&self) -> String {
        self.0.clone()
    }
}

fn mock_analysis_progress_receiver(progress: &str) -> Arc<dyn AnalysisProgress> {
    Arc::new(FixedAnalysisProgress(progress.into()))
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/SkymeldUiStateTrackerTest.java:252 SkymeldUiStateTrackerTest.assertOutputContainsBaseProgress
fn assert_output_contains_base_progress(output: &str, status: &str, message: &str, ok: bool) {
    let ok_indicator = if ok {
        LoggingTerminalWriter::OK
    } else {
        LoggingTerminalWriter::FAIL
    };
    let expected = format!(
        "{ok_indicator}{status}:{} {message}",
        LoggingTerminalWriter::NORMAL
    );
    assert!(output.contains(&expected), "{output:?} lacks {expected:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/SkymeldUiStateTrackerTest.java:50 SkymeldUiStateTrackerTest.buildStarted_stateChanges
#[test]
fn build_started_state_changes() {
    let clock = Arc::new(ManualClock::default());
    let ui_state_tracker = new_tracker(&clock);

    assert_eq!(
        ui_state_tracker.get_build_status(),
        BuildStatus::BUILD_NOT_STARTED
    );
    ui_state_tracker.build_started();
    assert_eq!(
        ui_state_tracker.get_build_status(),
        BuildStatus::BUILD_STARTED
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/SkymeldUiStateTrackerTest.java:60 SkymeldUiStateTrackerTest.loadingStarted_stateChanges
#[test]
fn loading_started_state_changes() {
    let clock = Arc::new(ManualClock::default());
    let ui_state_tracker = new_tracker(&clock);

    // `new LoadingPhaseStartedEvent(mock(PackageProgressReceiver.class))`: the receiver is not
    // read here.
    ui_state_tracker.loading_started(Some(mock_package_progress_receiver("", "")));

    assert_eq!(
        ui_state_tracker.get_build_status(),
        BuildStatus::TARGET_PATTERN_PARSING
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/SkymeldUiStateTrackerTest.java:71 SkymeldUiStateTrackerTest.loadingComplete_stateChanges
#[test]
fn loading_complete_state_changes() {
    let clock = Arc::new(ManualClock::default());
    let ui_state_tracker = new_tracker(&clock);

    ui_state_tracker.loading_complete(&[], Some(blaze_cmdline::repository_mapping::EMPTY.clone()));

    assert_eq!(
        ui_state_tracker.get_build_status(),
        BuildStatus::LOADING_COMPLETE
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/SkymeldUiStateTrackerTest.java:83 SkymeldUiStateTrackerTest.configurationStarted_stateChanges
#[test]
fn configuration_started_state_changes() {
    let clock = Arc::new(ManualClock::default());
    let ui_state_tracker = new_tracker(&clock);

    // `new ConfigurationPhaseStartedEvent(mock(AnalysisProgressReceiver.class))`: the receiver is
    // not read here.
    ui_state_tracker.configuration_started(Some(mock_analysis_progress_receiver("")));

    assert_eq!(
        ui_state_tracker.get_build_status(),
        BuildStatus::CONFIGURATION
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/SkymeldUiStateTrackerTest.java:94 SkymeldUiStateTrackerTest.analysisAndExecution_stateChangesAndWriteProgressBar
#[test]
fn analysis_and_execution_state_changes_and_write_progress_bar() {
    let clock = Arc::new(ManualClock::default());
    let ui_state_tracker = new_tracker(&clock);
    let additional_message = "5 targets";
    ui_state_tracker.set_build_status_for_testing_only(BuildStatus::CONFIGURATION);
    ui_state_tracker.set_additional_message_for_testing(additional_message);

    // First we need to set up the state tracker to already be analysing.
    let loading_state = "42 packages loaded";
    let loading_activity = "currently loading //src/foo/bar and 17 more";
    ui_state_tracker.set_package_progress_receiver_for_testing(Some(
        mock_package_progress_receiver(loading_state, loading_activity),
    ));

    let analysis_progress_string = "5 targets and 0 aspects configured";
    ui_state_tracker.set_analysis_progress_receiver_for_testing(Some(
        mock_analysis_progress_receiver(analysis_progress_string),
    ));

    // Mock starting execution while configuring (before analysis complete).
    ui_state_tracker.progress_receiver_available(Arc::new(DummyExecutionProgressReceiver));

    assert_eq!(
        ui_state_tracker.get_build_status(),
        BuildStatus::ANALYSIS_AND_EXECUTION
    );

    let mut terminal_writer = LoggingTerminalWriter::new(/* discard_highlight= */ true);
    // `writeProgressBar(terminalWriter)`: the long version, without a timestamp.
    ui_state_tracker
        .write_progress_bar(&mut terminal_writer, false, None)
        .expect("write the progress bar");
    let output = terminal_writer.get_transcript();
    // Should write analysis and execution information.
    assert!(output.contains("Analyzing"), "{output}");
    assert!(output.contains(additional_message), "{output}");
    assert!(output.contains(loading_state), "{output}");
    assert!(output.contains(loading_activity), "{output}");
    assert!(output.contains(analysis_progress_string), "{output}");
    assert!(!output.contains("[0 / 0]"), "{output}");
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/SkymeldUiStateTrackerTest.java:130 SkymeldUiStateTrackerTest.executionFromAnalysisAndExecution_stateChanges
#[test]
fn execution_from_analysis_and_execution_state_changes() {
    let clock = Arc::new(ManualClock::default());
    let ui_state_tracker = new_tracker(&clock);

    let _ = ui_state_tracker.analysis_complete();

    assert_eq!(ui_state_tracker.get_build_status(), BuildStatus::EXECUTION);
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/SkymeldUiStateTrackerTest.java:140 SkymeldUiStateTrackerTest.buildCompleted_stateChanges
#[test]
fn build_completed_state_changes() {
    let clock = Arc::new(ManualClock::default());
    let ui_state_tracker = new_tracker(&clock);

    // PORT: `buildComplete(BuildCompleteEvent)` takes the result's success; Java's result has
    // `DetailedExitCode.success()` and start and stop times one second apart on the clock, which
    // the tracker does not read.
    let _unused = ui_state_tracker.build_complete_event(/* success= */ true);

    assert_eq!(
        ui_state_tracker.get_build_status(),
        BuildStatus::BUILD_COMPLETED
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/SkymeldUiStateTrackerTest.java:154 SkymeldUiStateTrackerTest.testWriteBaseProgress
#[test]
fn test_write_base_progress() {
    let clock = Arc::new(ManualClock::default());
    let ui_state_tracker = new_tracker(&clock);
    let status = "status";
    let message = "hello";

    ui_state_tracker.build_started();
    ui_state_tracker.set_ok_for_testing(true);
    let mut ok_terminal_writer = LoggingTerminalWriter::new(/* discard_highlight= */ false);
    ui_state_tracker
        .write_base_progress_for_testing(
            status,
            message,
            &mut PositionAwareAnsiTerminalWriter::new(&mut ok_terminal_writer),
        )
        .expect("write");
    assert_output_contains_base_progress(
        ok_terminal_writer.get_transcript(),
        status,
        message,
        /* ok= */ true,
    );

    ui_state_tracker.set_ok_for_testing(false);
    let mut not_ok_terminal_writer =
        LoggingTerminalWriter::new(/* discard_highlight= */ false);
    ui_state_tracker
        .write_base_progress_for_testing(
            status,
            message,
            &mut PositionAwareAnsiTerminalWriter::new(&mut not_ok_terminal_writer),
        )
        .expect("write");
    assert_output_contains_base_progress(
        not_ok_terminal_writer.get_transcript(),
        status,
        message,
        /* ok= */ false,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/SkymeldUiStateTrackerTest.java:178 SkymeldUiStateTrackerTest.testWriteLoadingAnalysisPhaseProgress
#[test]
fn test_write_loading_analysis_phase_progress() {
    let clock = Arc::new(ManualClock::default());
    let ui_state_tracker = new_tracker(&clock);
    ui_state_tracker.set_ok_for_testing(true);
    let status = "status";
    let message = "message";
    let loading_state = "42 packages loaded";
    let loading_activity = "currently loading //src/foo/bar and 17 more";
    let analysis_progress_string = "5 targets and 0 aspects configured";

    // Mock starting loading.
    let mut terminal_writer = LoggingTerminalWriter::new(/* discard_highlight= */ false);
    ui_state_tracker.set_package_progress_receiver_for_testing(Some(
        mock_package_progress_receiver(loading_state, loading_activity),
    ));

    // Output should only contain loading-related output.
    ui_state_tracker
        .write_loading_analysis_phase_progress_for_testing(
            status,
            message,
            &mut PositionAwareAnsiTerminalWriter::new(&mut terminal_writer),
            /* short_version= */ false,
        )
        .expect("write");
    let loading_output = terminal_writer.get_transcript().to_owned();
    assert_output_contains_base_progress(&loading_output, status, message, /* ok= */ true);
    assert!(
        loading_output.contains(&format!("({loading_state})")),
        "{loading_output}"
    );
    assert!(
        loading_output.contains(loading_activity),
        "{loading_output}"
    );
    assert!(
        !loading_output.contains(analysis_progress_string),
        "{loading_output}"
    );

    terminal_writer.reset();
    // When there is an empty message (only happens during target pattern parsing).
    ui_state_tracker
        .write_loading_analysis_phase_progress_for_testing(
            status,
            /* message= */ "",
            &mut PositionAwareAnsiTerminalWriter::new(&mut terminal_writer),
            /* short_version= */ false,
        )
        .expect("write");
    let empty_message_loading_output = terminal_writer.get_transcript().to_owned();
    assert_output_contains_base_progress(
        &empty_message_loading_output,
        status,
        /* message= */ "",
        /* ok= */ true,
    );
    // The loading state should not be parenthesized.
    assert!(
        !empty_message_loading_output.contains(&format!("({loading_state})")),
        "{empty_message_loading_output}"
    );
    assert!(
        empty_message_loading_output.contains(loading_state),
        "{empty_message_loading_output}"
    );
    assert!(
        empty_message_loading_output.contains(loading_activity),
        "{empty_message_loading_output}"
    );
    assert!(
        !empty_message_loading_output.contains(analysis_progress_string),
        "{empty_message_loading_output}"
    );

    terminal_writer.reset();
    // When writing as a short version.
    ui_state_tracker
        .write_loading_analysis_phase_progress_for_testing(
            status,
            message,
            &mut PositionAwareAnsiTerminalWriter::new(&mut terminal_writer),
            /* short_version= */ true,
        )
        .expect("write");
    let short_version_loading_output = terminal_writer.get_transcript().to_owned();
    assert_output_contains_base_progress(
        &short_version_loading_output,
        status,
        message,
        /* ok= */ true,
    );
    // Output should only contain the loading state but not the activity.
    assert!(
        short_version_loading_output.contains(loading_state),
        "{short_version_loading_output}"
    );
    assert!(
        !short_version_loading_output.contains(loading_activity),
        "{short_version_loading_output}"
    );
    // Java checks the empty-message output again here (`emptyMessageLoadingOutput`, :233).
    assert!(
        !empty_message_loading_output.contains(analysis_progress_string),
        "{empty_message_loading_output}"
    );

    terminal_writer.reset();
    // Mock starting configuration.
    ui_state_tracker.set_analysis_progress_receiver_for_testing(Some(
        mock_analysis_progress_receiver(analysis_progress_string),
    ));

    // Output should contain both loading and analysis related output.
    ui_state_tracker
        .write_loading_analysis_phase_progress_for_testing(
            status,
            message,
            &mut PositionAwareAnsiTerminalWriter::new(&mut terminal_writer),
            /* short_version= */ false,
        )
        .expect("write");
    let loading_analysis_output = terminal_writer.get_transcript().to_owned();
    assert_output_contains_base_progress(
        &loading_analysis_output,
        status,
        message,
        /* ok= */ true,
    );
    assert!(
        loading_analysis_output.contains(loading_state),
        "{loading_analysis_output}"
    );
    assert!(
        loading_analysis_output.contains(loading_activity),
        "{loading_analysis_output}"
    );
    assert!(
        loading_analysis_output.contains(analysis_progress_string),
        "{loading_analysis_output}"
    );
}
