//! Port of `buildtool/ExecutionProgressReceiver.java` and of `ExecutionTool`'s
//! `ExecutionProgressReceiverSetup` (the Skymeld subscriber that creates the receiver on the first
//! `SomeExecutionStartedEvent`).

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use blaze_actions::ActionLookupData;
use blaze_events::{EventBus, Postable};
use blaze_sky_exec::build_driver_function::{BuildDriverValue, TopLevelSkyValue};
use blaze_sky_exec::events::{
    AspectBuiltEvent, SomeExecutionStartedEvent, TopLevelTargetBuiltEvent, downcast_event,
};
use blaze_sky_exec::keys::{
    ActionExecutionKey, AspectCompletionKey, BuildDriverKey, TargetCompletionKey,
};
use blaze_skyframe::{ErrorInfo, EvaluationProgressReceiver, EvaluationState, GroupedDeps};
use blaze_skyframe::{Key, SkyKey, SkyValue};
use parking_lot::Mutex;

use crate::buildtool::buildevent::ExecutionProgressReceiverAvailableEvent;
use crate::runtime::ui_state_tracker::ExecutionProgress;

/// `NumberFormat.getIntegerInstance(Locale.ENGLISH)` with grouping: `12,345`.
// Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:58 ExecutionProgressReceiver.PROGRESS_MESSAGE_NUMBER_FORMATTER
fn format_grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Listener for executed actions and built artifacts. We use a listener so that we have an
/// accurate set of successfully run actions and built artifacts, even if the build is
/// interrupted.
///
// Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:54 ExecutionProgressReceiver
pub struct ExecutionProgressReceiver {
    enqueued_actions: Mutex<HashSet<ActionLookupData>>,
    completed_actions: Mutex<HashSet<ActionLookupData>>,
    /// Number of exclusive tests. To be accounted for in progress messages.
    exclusive_tests_count: i32,
    event_bus: Arc<dyn EventBus>,
}

impl ExecutionProgressReceiver {
    // Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:77 ExecutionProgressReceiver.<init>
    pub fn new(
        exclusive_tests_count: i32,
        event_bus: Arc<dyn EventBus>,
    ) -> ExecutionProgressReceiver {
        ExecutionProgressReceiver {
            enqueued_actions: Mutex::new(HashSet::new()),
            completed_actions: Mutex::new(HashSet::new()),
            exclusive_tests_count,
            event_bus,
        }
    }

    /// This method adds the action lookup data to `completedActions`.
    ///
    /// We could do this only in the `evaluated` method too, but as it happens the action
    /// executor tells the reporter about the completed action before the node is inserted into
    /// the graph, so the reporter would find out about the completed action sooner than we could
    /// have updated `completedActions`, which would result in incorrect numbers on the progress
    /// messages. However we have to store completed actions in `evaluated` too, because that's
    /// the only place we get notified about completed cached actions.
    // Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:175 ExecutionProgressReceiver.actionCompleted
    pub fn action_completed(&self, action_lookup_data: &ActionLookupData) {
        self.enqueued_actions
            .lock()
            .insert(action_lookup_data.clone());
        self.completed_actions
            .lock()
            .insert(action_lookup_data.clone());
    }

    // Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:181 ExecutionProgressReceiver.getProgressString
    pub fn get_progress_string(&self) -> String {
        let completed = self.completed_actions.lock().len();
        let enqueued = self.enqueued_actions.lock().len();
        format!(
            "[{} / {}]",
            format_grouped(completed),
            format_grouped(self.exclusive_tests_count as usize + enqueued)
        )
    }

    // Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:190 ExecutionProgressReceiver.createInactivityMonitor
    pub fn create_inactivity_monitor(
        self: &Arc<Self>,
        status_reporter: Arc<
            crate::buildtool::action_execution_status_reporter::ActionExecutionStatusReporter,
        >,
    ) -> Arc<dyn crate::buildtool::action_execution_inactivity_watchdog::InactivityMonitor> {
        Arc::new(InactivityMonitorImpl {
            receiver: self.clone(),
            status_reporter,
        })
    }

    // Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:219 ExecutionProgressReceiver.createInactivityReporter
    pub fn create_inactivity_reporter(
        self: &Arc<Self>,
        status_reporter: Arc<
            crate::buildtool::action_execution_status_reporter::ActionExecutionStatusReporter,
        >,
        is_building_exclusive_artifacts: Arc<AtomicBool>,
        event_bus: Arc<dyn EventBus>,
    ) -> Arc<dyn crate::buildtool::action_execution_inactivity_watchdog::InactivityReporter> {
        Arc::new(InactivityReporterImpl {
            receiver: self.clone(),
            status_reporter,
            is_building_exclusive_artifacts,
            event_bus,
        })
    }

    // Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:237 ExecutionProgressReceiver.hasActionsInFlight
    pub fn has_actions_in_flight(&self) -> bool {
        let completed = self.completed_actions.lock().len();
        let enqueued = self.enqueued_actions.lock().len();
        completed < self.exclusive_tests_count as usize + enqueued
    }
}

impl EvaluationProgressReceiver for ExecutionProgressReceiver {
    // Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:152 ExecutionProgressReceiver.changePruned
    fn change_pruned(&self, sky_key: &SkyKey) {
        if sky_key.function_name() == ActionExecutionKey::FUNCTION
            && let Some(key) = sky_key.downcast::<ActionExecutionKey>()
        {
            self.event_bus
                .post(Arc::new(blaze_sky_exec::events::ActionChangePrunedEvent {
                    action_lookup_data: key.0.clone(),
                    finish_time_nanos: blaze_events::blaze_clock::nano_time(),
                }));
        }
    }

    // Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:83 ExecutionProgressReceiver.enqueueing
    fn enqueueing(&self, sky_key: &SkyKey) {
        if sky_key.function_name() == ActionExecutionKey::FUNCTION
            && let Some(key) = sky_key.downcast::<ActionExecutionKey>()
        {
            // Remember all enqueued actions for the benefit of progress reporting.
            // We discover most actions early in the build, well before we start executing them.
            // Some of these will be cache hits and won't be executed, so we'll need to account
            // for them in the evaluated method too.
            self.enqueued_actions.lock().insert(key.0.clone());
        }
    }

    // Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:95 ExecutionProgressReceiver.evaluated
    fn evaluated(
        &self,
        sky_key: &SkyKey,
        state: EvaluationState,
        new_value: Option<&SkyValue>,
        _new_error: Option<&ErrorInfo>,
        _direct_deps: Option<&GroupedDeps>,
    ) {
        let type_ = sky_key.function_name();
        if type_ == ActionExecutionKey::FUNCTION {
            if let Some(key) = sky_key.downcast::<ActionExecutionKey>() {
                // Remember all completed actions, even those in error, regardless of having been
                // cached or really executed.
                self.action_completed(&key.0);
            }
            return;
        }

        if !state.succeeded() {
            return;
        }

        if type_ == TargetCompletionKey::FUNCTION {
            let key = sky_key
                .downcast::<TargetCompletionKey>()
                .expect("TARGET_COMPLETION key");
            self.event_bus.post(Arc::new(TopLevelTargetBuiltEvent {
                configured_target_key: key.action_lookup_key.clone(),
            }));
            return;
        }

        if type_ == AspectCompletionKey::FUNCTION {
            let key = sky_key
                .downcast::<AspectCompletionKey>()
                .expect("ASPECT_COMPLETION key");
            self.event_bus.post(Arc::new(AspectBuiltEvent {
                aspect_key: key.action_lookup_key.clone(),
            }));
            return;
        }

        if type_ == BuildDriverKey::FUNCTION {
            // BuildDriverKeys are re-evaluated every build.
            // Java casts, `(BuildDriverValue)`; it cannot fail. The only function for
            // BUILD_DRIVER is the one `register_execution_functions` (blaze_sky_exec) registers
            // typed: `BuildDriverFunction::compute` returns a `BuildDriverValue`.
            let build_driver_value = new_value
                .cloned()
                .unwrap_or_else(|| panic!("NullPointerException: value of {sky_key:?}"))
                .downcast::<BuildDriverValue>()
                .unwrap_or_else(|_| {
                    unreachable!("the value of {sky_key:?} is not a BuildDriverValue")
                });

            if build_driver_value.skipped {
                return;
            }

            match &build_driver_value.top_level_sky_value {
                TopLevelSkyValue::TopLevelAspects(aspects) => {
                    for aspect in aspects {
                        self.event_bus.post(Arc::new(AspectBuiltEvent {
                            aspect_key: aspect.get_aspect_key(),
                        }));
                    }
                }
                // ConfiguredTargetKey.fromConfiguredTarget(...getConfiguredTarget())
                TopLevelSkyValue::ConfiguredTarget(configured_target) => {
                    self.event_bus.post(Arc::new(TopLevelTargetBuiltEvent {
                        configured_target_key: configured_target.get_lookup_key(),
                    }));
                }
            }
        }
    }
}

// Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:54 ExecutionProgressReceiver
// (implements SkyframeActionExecutor.ProgressSupplier)
impl blaze_sky_exec::skyframe_action_executor::ProgressSupplier for ExecutionProgressReceiver {
    // Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:181 ExecutionProgressReceiver.getProgressString
    fn get_progress_string(&self) -> String {
        ExecutionProgressReceiver::get_progress_string(self)
    }
}

// Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:54 ExecutionProgressReceiver
// (implements SkyframeActionExecutor.ActionCompletedReceiver)
impl blaze_sky_exec::skyframe_action_executor::ActionCompletedReceiver
    for ExecutionProgressReceiver
{
    // Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:175 ExecutionProgressReceiver.actionCompleted
    fn action_completed(&self, action_lookup_data: &ActionLookupData) {
        ExecutionProgressReceiver::action_completed(self, action_lookup_data)
    }
}

impl ExecutionProgress for ExecutionProgressReceiver {
    fn get_progress_string(&self) -> String {
        ExecutionProgressReceiver::get_progress_string(self)
    }

    fn has_actions_in_flight(&self) -> bool {
        ExecutionProgressReceiver::has_actions_in_flight(self)
    }

    fn action_completed(&self, action_lookup_data: &ActionLookupData) {
        ExecutionProgressReceiver::action_completed(self, action_lookup_data)
    }
}

/// A listener that prepares the ExecutionProgressReceiver upon receiving the first
/// SomeExecutionStartedEvent. Only activated once a build.
///
/// PORT: `set_execution_progress_receiver` stands for
/// `skyframeExecutor.setExecutionProgressReceiver(executionProgressReceiver)` (the executor
/// sits above this crate). `setActionExecutionProgressReportingObjects` (the action executor's
/// progress supplier and completion receiver, the status reporter) and the inactivity watchdog
/// are not ported; the action completions reach the receiver through the UI's
/// `actionCompletion` and through `evaluated`. Blaze has no `executionUnstartedTimer`. Blaze's
/// build always drives execution with `BuildDriverKey`s, so the setup also serves a build
/// without merged analysis and execution, where Java's `SkyframeBuilder.buildArtifacts` posts
/// the receiver with the count of exclusive tests.
struct InactivityMonitorImpl {
    receiver: Arc<ExecutionProgressReceiver>,
    status_reporter:
        Arc<crate::buildtool::action_execution_status_reporter::ActionExecutionStatusReporter>,
}

impl crate::buildtool::action_execution_inactivity_watchdog::InactivityMonitor
    for InactivityMonitorImpl
{
    // Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:195 ExecutionProgressReceiver.createInactivityMonitor.hasStarted
    fn has_started(&self) -> bool {
        !self.receiver.enqueued_actions.lock().is_empty()
    }

    // Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:200 ExecutionProgressReceiver.createInactivityMonitor.getPending
    fn get_pending(&self) -> usize {
        self.status_reporter.get_count()
    }

    // Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:205 ExecutionProgressReceiver.createInactivityMonitor.waitForNextCompletion
    fn wait_for_next_completion(
        &self,
        timeout_seconds: i32,
        sleeper: &crate::buildtool::action_execution_inactivity_watchdog::Sleeper,
    ) -> Result<usize, crate::buildtool::action_execution_inactivity_watchdog::Interrupted> {
        let before = self.receiver.completed_actions.lock().len();
        // Otherwise, wake up once per second to see whether something completed.
        for _ in 0..timeout_seconds {
            sleeper.sleep(1000)?;
            let count = self.receiver.completed_actions.lock().len() - before;
            if count > 0 {
                return Ok(count);
            }
        }
        Ok(0)
    }
}

struct InactivityReporterImpl {
    receiver: Arc<ExecutionProgressReceiver>,
    status_reporter:
        Arc<crate::buildtool::action_execution_status_reporter::ActionExecutionStatusReporter>,
    is_building_exclusive_artifacts: Arc<AtomicBool>,
    event_bus: Arc<dyn EventBus>,
}

impl crate::buildtool::action_execution_inactivity_watchdog::InactivityReporter
    for InactivityReporterImpl
{
    // Java: com/google/devtools/build/lib/buildtool/ExecutionProgressReceiver.java:224 ExecutionProgressReceiver.createInactivityReporter.maybeReportInactivity
    fn maybe_report_inactivity(&self, last_action_completed_at: std::time::SystemTime) {
        // Do not report inactivity if we are currently running an exclusive test or a streaming
        // action (in practice only tests can stream and it implicitly makes them exclusive).
        if !self.is_building_exclusive_artifacts.load(Ordering::SeqCst) {
            self.status_reporter
                .show_currently_executing_actions(&format!(
                    "{} ",
                    self.receiver.get_progress_string()
                ));
            self.event_bus.post(Arc::new(
                crate::buildtool::action_execution_inactivity_watchdog::ActionExecutionInactivityEvent {
                    last_action_completed_at,
                },
            ));
        }
    }
}

// Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:1030 ExecutionTool.ExecutionProgressReceiverSetup
pub struct ExecutionProgressReceiverSetup {
    event_bus: Arc<dyn EventBus>,
    set_execution_progress_receiver: Box<dyn Fn(Arc<ExecutionProgressReceiver>) + Send + Sync>,
    progress_receiver_started: AtomicBool,
    /// The `exclusiveTestsCount` of the receiver: 0 with merged analysis and execution (Java's
    /// TODO); see [`ExecutionProgressReceiverSetup::set_exclusive_tests_count`].
    exclusive_tests_count: std::sync::atomic::AtomicI32,
}

impl ExecutionProgressReceiverSetup {
    pub fn new(
        event_bus: Arc<dyn EventBus>,
        set_execution_progress_receiver: Box<dyn Fn(Arc<ExecutionProgressReceiver>) + Send + Sync>,
    ) -> ExecutionProgressReceiverSetup {
        ExecutionProgressReceiverSetup {
            event_bus,
            set_execution_progress_receiver,
            progress_receiver_started: AtomicBool::new(false),
            exclusive_tests_count: std::sync::atomic::AtomicI32::new(0),
        }
    }

    /// Without merged analysis and execution, Java's `SkyframeBuilder.buildArtifacts` creates
    /// the build's receiver itself, with `countTestActions(exclusiveTests)` (the test status
    /// artifacts of the exclusive tests, which run after the main evaluation).
    ///
    /// PORT: Blaze creates the receiver of both paths here, on the first
    /// `SomeExecutionStartedEvent`; the path without merged analysis and execution sets the count
    /// before its evaluation starts.
    // Java: com/google/devtools/build/lib/buildtool/SkyframeBuilder.java:133 SkyframeBuilder.buildArtifacts
    pub fn set_exclusive_tests_count(&self, exclusive_tests_count: i32) {
        self.exclusive_tests_count
            .store(exclusive_tests_count, Ordering::SeqCst);
    }

    /// `@Subscribe setupExecutionProgressReceiver(SomeExecutionStartedEvent)`.
    // Java: com/google/devtools/build/lib/buildtool/ExecutionTool.java:1051 ExecutionTool.ExecutionProgressReceiverSetup.setupExecutionProgressReceiver
    pub fn setup_execution_progress_receiver(&self) {
        if self
            .progress_receiver_started
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            // TODO(leba): count test actions
            let execution_progress_receiver = Arc::new(ExecutionProgressReceiver::new(
                self.exclusive_tests_count.load(Ordering::SeqCst),
                self.event_bus.clone(),
            ));
            self.event_bus
                .post(Arc::new(ExecutionProgressReceiverAvailableEvent::new(
                    execution_progress_receiver.clone(),
                )));
            (self.set_execution_progress_receiver)(execution_progress_receiver);
        }
    }
}

impl EventBus for ExecutionProgressReceiverSetup {
    fn post(&self, event: Arc<dyn Postable>) {
        if downcast_event::<SomeExecutionStartedEvent>(&event).is_some() {
            self.setup_execution_progress_receiver();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_numbers_are_grouped_as_locale_english() {
        assert_eq!(format_grouped(0), "0");
        assert_eq!(format_grouped(999), "999");
        assert_eq!(format_grouped(1000), "1,000");
        assert_eq!(format_grouped(1234567), "1,234,567");
        struct NoBus;
        impl EventBus for NoBus {
            fn post(&self, _event: Arc<dyn Postable>) {}
        }
        let receiver = ExecutionProgressReceiver::new(0, Arc::new(NoBus));
        assert_eq!(receiver.get_progress_string(), "[0 / 0]");
        assert!(!receiver.has_actions_in_flight());
    }

    /// Blaze-only test: `changePruned` posts an `ActionChangePrunedEvent` for an action node
    /// and nothing for another key (ExecutionProgressReceiver.java:152-157).
    #[test]
    fn change_pruned_posts_the_event_for_action_nodes_only() {
        #[derive(Default)]
        struct RecordingBus(parking_lot::Mutex<Vec<Arc<dyn Postable>>>);
        impl EventBus for RecordingBus {
            fn post(&self, event: Arc<dyn Postable>) {
                self.0.lock().push(event);
            }
        }
        #[derive(Debug, PartialEq, Eq, Hash)]
        struct Owner;
        impl std::fmt::Display for Owner {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("Owner")
            }
        }
        impl blaze_actions::actions::action_lookup::ActionLookupKey for Owner {
            fn get_label(&self) -> Option<blaze_cmdline::Label> {
                None
            }
            fn get_configuration_checksum(&self) -> Option<String> {
                None
            }
            fn function_name(&self) -> &'static str {
                "OWNER"
            }
            fn key_equals(
                &self,
                other: &dyn blaze_actions::actions::action_lookup::ActionLookupKey,
            ) -> bool {
                other.as_any().is::<Owner>()
            }
            fn key_hash(&self) -> u64 {
                1
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
        let bus = Arc::new(RecordingBus::default());
        let receiver = ExecutionProgressReceiver::new(0, bus.clone());
        let data = ActionLookupData::create(blaze_actions::ActionLookupKeyRef::new(Owner), 3);
        receiver.change_pruned(&SkyKey::new(ActionExecutionKey(data.clone())));
        receiver.change_pruned(&SkyKey::new(
            blaze_sky_exec::keys::ArtifactNestedSetKey::create(
                blaze_collect::NestedSetBuilder::empty_set(blaze_collect::Order::STABLE_ORDER),
            ),
        ));
        let posted = bus.0.lock();
        assert_eq!(posted.len(), 1);
        let event = blaze_sky_exec::events::downcast_event::<
            blaze_sky_exec::events::ActionChangePrunedEvent,
        >(&posted[0])
        .expect("an ActionChangePrunedEvent");
        assert_eq!(event.action_lookup_data, data);
    }
}
