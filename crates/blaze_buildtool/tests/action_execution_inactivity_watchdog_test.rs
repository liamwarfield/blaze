//! Port of `src/test/java/com/google/devtools/build/lib/skyframe/ActionExecutionInactivityWatchdogTest.java`.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use blaze_buildtool::buildtool::action_execution_inactivity_watchdog::{
    ActionExecutionInactivityWatchdog, InactivityMonitor, InactivityReporter, Interrupted, Sleep,
    Sleeper,
};
use blaze_util::testutil::ManualClock;
use parking_lot::{Condvar, Mutex};

/// Reported number of action completions in each call to waitForNextCompletion.
const ACTION_COMPLETIONS: [usize; 8] = [1, 0, 3, 0, 0, 0, 0, 2];

/// Simulated delay of action completions in each call to waitForNextCompletion.
const WAITS: [i64; 8] = [5, 10, 3, 10, 30, 60, 60, 1];

/// Java's `ManualClock` as the `lib/clock` `Clock` the watchdog takes.
struct TestClock(ManualClock);

impl blaze_events::ui::Clock for TestClock {
    fn current_time_millis(&self) -> i64 {
        blaze_util::profiler::Clock::current_time_millis(&self.0)
    }
    fn nano_time(&self) -> i64 {
        blaze_util::profiler::Clock::nano_time(&self.0)
    }
}

/// The state the test's monitor, reporter and sleep share (`monitorState`, `sleepsAndWaits`,
/// `inactivityReports`, `didReportInactivity`), under the lock of `monitorFinishedIndicator`.
#[derive(Default)]
struct State {
    /// The monitor implementation below is a state machine. This variable indicates which state
    /// it is in.
    monitor_state: usize,
    /// Log of all Sleep.sleep and InactivityMonitor.waitForNextCompletion calls.
    sleeps_and_waits: Vec<String>,
    inactivity_reports: Vec<String>,
    did_report_inactivity: bool,
    /// Set with `monitorFinishedIndicator.notify()`.
    finished: bool,
}

/// `State` and the condition the test thread waits on (`monitorFinishedIndicator`).
struct Shared {
    state: Mutex<State>,
    monitor_finished_indicator: Condvar,
    clock: Arc<TestClock>,
}

/// Mock monitor for this test.
struct TestMonitor(Arc<Shared>);

impl InactivityMonitor for TestMonitor {
    fn wait_for_next_completion(
        &self,
        _timeout_seconds: i32,
        _current_thread: &Sleeper,
    ) -> Result<usize, Interrupted> {
        // Simulate the following sequence of events (see ACTION_COMPLETIONS):
        // 1. return in 5s (within timeout), 1 action completed; caller will sleep
        // 2. return in 10s (after timeout), 0 action completed; caller will wait
        // 3. return in 3s (within timeout), 3 actions completed (this is possible, since the
        //    waiting (thread doesn't necessarily wake up immediately); caller will sleep
        // 4. return in 10s (after timeout), 0 action completed; caller will wait 30s
        // 5. return in 30s (after timeout), 0 action completed still; caller will wait 60s
        // 6. return in 60s (after timeout), 0 action completed still; caller will wait 60s
        // 7. return in 60s (after timeout), 0 action completed still; caller will wait 60s
        // 8. return in 1s (within timeout), 2 actions completed; caller will sleep, but we
        //    won't record that, because monitor_state reached its maximum
        let mut state = self.0.state.lock();
        if state.monitor_state >= ACTION_COMPLETIONS.len() {
            // Notify the test thread that the test is over.
            state.finished = true;
            self.0.monitor_finished_indicator.notify_one();
            Ok(1)
        } else {
            let index = state.monitor_state;
            let wait = WAITS[index];
            self.0.clock.0.advance_millis(wait * 1000);
            state.sleeps_and_waits.push(format!("wait:{wait}"));
            state.monitor_state += 1;
            Ok(ACTION_COMPLETIONS[index])
        }
    }

    fn has_started(&self) -> bool {
        true
    }

    fn get_pending(&self) -> usize {
        let mut index = self.0.state.lock().monitor_state;
        if index >= ACTION_COMPLETIONS.len() {
            return 0;
        }
        let mut result = ACTION_COMPLETIONS[index];
        while result == 0 {
            index += 1;
            result = ACTION_COMPLETIONS[index];
        }
        result
    }
}

struct TestReporter {
    shared: Arc<Shared>,
    start: SystemTime,
    should_report: bool,
}

impl InactivityReporter for TestReporter {
    fn maybe_report_inactivity(&self, last_action_completed_at: SystemTime) {
        // Duration.between(start, lastActionCompletedAt).toSeconds()
        let since_start = last_action_completed_at
            .duration_since(self.start)
            .expect("lastActionCompletedAt before start");
        let mut state = self.shared.state.lock();
        state
            .inactivity_reports
            .push(format!("inactivity:{}", since_start.as_secs()));
        if self.should_report {
            state.did_report_inactivity = true;
        }
    }
}

/// Mock sleep object; just logs how much the caller's thread would've slept.
struct TestSleep(Arc<Shared>);

impl Sleep for TestSleep {
    fn sleep(
        &self,
        duration_milliseconds: i32,
        _current_thread: &Sleeper,
    ) -> Result<(), Interrupted> {
        let mut state = self.0.state.lock();
        if state.monitor_state < ACTION_COMPLETIONS.len() {
            state
                .sleeps_and_waits
                .push(format!("sleep:{duration_milliseconds}"));
            self.0
                .clock
                .0
                .advance_millis(i64::from(duration_milliseconds));
        }
        Ok(())
    }
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/ActionExecutionInactivityWatchdogTest.java:34 ActionExecutionInactivityWatchdogTest.assertInactivityWatchdogReports
fn assert_inactivity_watchdog_reports(should_report: bool) {
    let clock = Arc::new(TestClock(ManualClock::new()));
    let start = SystemTime::UNIX_EPOCH
        + Duration::from_millis(blaze_events::ui::Clock::current_time_millis(&*clock) as u64);
    let shared = Arc::new(Shared {
        state: Mutex::new(State::default()),
        monitor_finished_indicator: Condvar::new(),
        clock: clock.clone(),
    });

    let watchdog = ActionExecutionInactivityWatchdog::new_with_sleeper_and_clock(
        Arc::new(TestMonitor(shared.clone())),
        Arc::new(TestReporter {
            shared: shared.clone(),
            start,
            should_report,
        }),
        0,
        Arc::new(TestSleep(shared.clone())),
        clock,
    );
    {
        let mut state = shared.state.lock();
        watchdog.start();

        let start_time = Instant::now();
        let deadline = start_time + Duration::from_millis(5000);
        while !state.finished {
            if shared
                .monitor_finished_indicator
                .wait_until(&mut state, deadline)
                .timed_out()
            {
                break;
            }
        }
        let elapsed = start_time.elapsed();
        drop(state);
        if elapsed >= Duration::from_millis(5000) {
            watchdog.stop();
            panic!("test didn't finish under 5 seconds");
        }
    }
    watchdog.stop();

    let state = shared.state.lock();
    assert_eq!(state.did_report_inactivity, should_report);
    assert_eq!(
        state.sleeps_and_waits,
        vec![
            "wait:5",
            "sleep:1000",
            "wait:10",
            "wait:3",
            "sleep:1000",
            "wait:10",
            "wait:30",
            "wait:60",
            "wait:60",
            "wait:1",
        ]
    );
    assert_eq!(
        state.inactivity_reports,
        vec![
            "inactivity:5",
            "inactivity:19",
            "inactivity:19",
            "inactivity:19",
            "inactivity:19",
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/ActionExecutionInactivityWatchdogTest.java:177 ActionExecutionInactivityWatchdogTest.testInactivityWatchdogReportsWhenItShould
#[test]
fn test_inactivity_watchdog_reports_when_it_should() {
    assert_inactivity_watchdog_reports(true);
}

// Java: src/test/java/com/google/devtools/build/lib/skyframe/ActionExecutionInactivityWatchdogTest.java:182 ActionExecutionInactivityWatchdogTest.testInactivityWatchdogDoesNotReportWhenItShouldNot
#[test]
fn test_inactivity_watchdog_does_not_report_when_it_should_not() {
    assert_inactivity_watchdog_reports(false);
}
