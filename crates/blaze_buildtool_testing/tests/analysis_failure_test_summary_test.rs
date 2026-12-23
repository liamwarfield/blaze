//! `AggregatingTestListener.analysisFailure` (AggregatingTestListener.java:217-220): an
//! `AnalysisFailureEvent` for a test target whose aggregator exists (made from its
//! `TestAnalyzedEvent`) calls `targetFailure` (:163-168), which marks the target unbuilt and posts
//! its summary at once (TestResultAggregator.java:109-121); a test result that arrives later is
//! ignored (`summaryPosted`), so the summary line reads `FAILED TO BUILD`
//! (TestSummaryPrinter.java:106).
//!
//! PORT: Blaze-only test. The oracle probe of 2026-12-23 10:12 (scripts/exec/test-summary-probe,
//! an action conflict between two test targets, with and without Skymeld) shows no difference
//! with or without the subscription, because the target that loses the conflict is never posted
//! as an analyzed test. Here the test posts the failure itself, for a test target that was
//! analyzed: on the target's `TopLevelTargetBuiltEvent`, which comes after its
//! `TestAnalyzedEvent` and before its test runs (a subscriber registered by a hook gets each post
//! before the listener does, so it cannot post on the `TestAnalyzedEvent` itself). The event is
//! made as an action conflict makes it (`AnalysisFailureEvent.actionConflict`,
//! AnalysisFailureEvent.java:62).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::{EventBus, Postable};
use blaze_runtime::command_environment::CommandEventBus;
use blaze_sky_exec::events::{TopLevelTargetBuiltEvent, downcast_event};
use blaze_sky_top::analysis_failure_event::AnalysisFailureEvent;

/// Posts one `AnalysisFailureEvent` for `//:t` when the target has been built.
struct FailAfterBuilt {
    bus: Weak<CommandEventBus>,
    posted: AtomicBool,
}

impl EventBus for FailAfterBuilt {
    fn post(&self, event: Arc<dyn Postable>) {
        let Some(built) = downcast_event::<TopLevelTargetBuiltEvent>(&event) else {
            return;
        };
        let key = &built.configured_target_key;
        if key.get_label().is_none_or(|label| label.get_name() != "t") {
            return;
        }
        if self.posted.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(bus) = self.bus.upgrade() {
            bus.post(Arc::new(AnalysisFailureEvent::action_conflict(
                key,
                Vec::new(),
            )));
        }
    }
}

const DEFS: &[&str] = &[
    "def _t_impl(ctx):",
    r#"    executable = ctx.actions.declare_file(ctx.attr.name + ".sh")"#,
    r##"    ctx.actions.write(executable, "#!/bin/sh\nsleep 1\nexit 0\n", is_executable = True)"##,
    "    return [DefaultInfo(executable = executable)]",
    "",
    "t_test = rule(implementation = _t_impl, test = True)",
];

#[test]
fn blaze_only_analysis_failure_after_test_analyzed_marks_the_test_failed_to_build() {
    let mut t = BuildIntegrationTestCase::new();
    t.add_options(&["--experimental_merged_skyframe_analysis_execution=true"]);
    t.write("defs.bzl", DEFS);
    t.write(
        "BUILD.bazel",
        &[r#"load(":defs.bzl", "t_test")"#, r#"t_test(name = "t")"#],
    );
    t.on_before_command(|env| {
        let bus = env.get_event_bus().clone();
        bus.register(Arc::new(FailAfterBuilt {
            bus: Arc::downgrade(&bus),
            posted: AtomicBool::new(false),
        }));
    });

    t.run_command("test", &["//:t"]);
    let out = t.out_err().out_as_latin1();
    let line = out
        .lines()
        .find(|line| line.starts_with("//:t "))
        .unwrap_or_else(|| {
            panic!(
                "no summary line for //:t; stdout:\n{out}\nstderr:\n{}",
                t.out_err().err_as_latin1()
            )
        });
    assert!(
        line.contains("FAILED TO BUILD"),
        "the listener did not mark //:t failed to build: {line:?}; stdout:\n{out}\nstderr:\n{}",
        t.out_err().err_as_latin1()
    );
}
