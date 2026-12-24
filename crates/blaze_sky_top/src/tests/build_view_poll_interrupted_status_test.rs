//! `BuildView.update`'s first step: `pollInterruptedStatus()` (BuildView.java:248, :935-939).
//!
//! PORT: Blaze-only test; no Java test at the pin interrupts `BuildView.update` before it
//! starts. Java's `update` logs "Starting analysis", then a pending interrupt of the thread is
//! cleared and thrown as `InterruptedException`, before `resetProgressReceiver` (:250) and
//! before `AnalysisPhaseStartedEvent` is posted (:253). The test sets the interrupt after
//! loading, as the harness's loading would itself stop at a pending interrupt.

use indexmap::{IndexMap, IndexSet};

use blaze_analysis::analysis_phase_started_event::AnalysisPhaseStartedEvent;
use blaze_optdefs::command::analysis_options::AnalysisOptions;
use blaze_optdefs::command::loading_options::LoadingOptions;
use blaze_options::Options;
use blaze_vfs::PathFragment;

use crate::build_view::{self, BuildViewError, BuildViewUpdateOptions};
use crate::skyframe_executor::TargetPatternPhaseError;
use crate::testing::BuildViewTestCase;
use crate::testing::build_view_test_case::LOADING_PHASE_THREADS;

#[test]
fn blaze_only_a_pending_interrupt_ends_update_before_the_analysis_phase_starts() {
    let mut t = BuildViewTestCase::analysis_test_case();
    t.scratch.file("a/BUILD", &["filegroup(name = 'a')"]);
    t.event_bus.clear();
    let handler = t.event_handler();
    let build_options = t.get_build_options();
    let loading_options: LoadingOptions = Options::<LoadingOptions>::get_defaults();
    let analysis_options: AnalysisOptions = Options::<AnalysisOptions>::get_defaults();
    let executor = t.skyframe_executor();
    let loading_result = match executor.load_target_patterns_with_filters(
        handler.clone(),
        &["//a:a".to_string()],
        &PathFragment::create(""),
        &loading_options,
        LOADING_PHASE_THREADS,
        /* keep_going= */ false,
        /* determine_tests= */ false,
    ) {
        Ok(v) => v,
        Err(TargetPatternPhaseError::TargetParsing(e)) => {
            panic!("TargetParsingException: {}", e.get_message())
        }
        Err(TargetPatternPhaseError::Interrupted) => panic!("InterruptedException in loading"),
    };
    let options = BuildViewUpdateOptions {
        keep_going: false,
        check_for_action_conflicts: true,
        aspects: Vec::new(),
        explicit_target_patterns: IndexSet::new(),
        skip_incompatible_explicit_targets: analysis_options.skip_incompatible_explicit_targets,
        report_incompatible_targets: true,
        include_execution_phase: false,
        extra_action_top_level_only: false,
        extra_action_filter: analysis_options.extra_action_filter.clone(),
        coverage_artifacts: None,
    };
    blaze_shell::thread_interrupt::interrupt_current();
    let result = build_view::update_with_aspects_parameters(
        executor,
        &loading_result,
        &build_options,
        &options,
        &IndexMap::new(),
        &*crate::testing::quiescing_executors_for_testing::for_testing(),
        handler,
    );
    let still_pending = blaze_shell::thread_interrupt::is_current_interrupted();
    // Clear it in any case, so a failure here leaves no interrupt to the next test on this thread.
    blaze_shell::thread_interrupt::interrupted();
    match &result {
        Err(BuildViewError::Interrupted) => {}
        Err(e) => panic!("expected InterruptedException, got: {e}"),
        Ok(_) => panic!("expected InterruptedException, the update succeeded"),
    }
    assert!(!still_pending, "the pending interrupt was not cleared");
    assert_eq!(
        t.event_bus.count::<AnalysisPhaseStartedEvent>(),
        0,
        "AnalysisPhaseStartedEvent was posted before the interrupt was polled"
    );
}
