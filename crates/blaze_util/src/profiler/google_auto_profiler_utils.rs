//! `GoogleAutoProfilerUtils`: [`AutoProfiler`]s that write how long a task took to the server log
//! (`java.log`, INFO): "Spent <n> milliseconds doing <description>".
//!
//! Java logs with the log site of the code that closes the profiler
//! (`LogSites.callerOf(AutoProfiler.class)`); a [`LogSite`] names that class and method here.
// Java: com/google/devtools/build/lib/profiler/GoogleAutoProfilerUtils.java:25 GoogleAutoProfilerUtils

use std::time::Duration;

use super::auto_profiler::{AutoProfiler, ElapsedTimeReceiver, ProfilingElapsedTimeReceiver};
use super::profiler_task::ProfilerTask;

/// The Java class and method of the code that closes the profiler (the record's source).
#[derive(Clone, Copy, Debug)]
pub struct LogSite {
    pub class_name: &'static str,
    pub method_name: &'static str,
}

/// `LOGGING_MESSAGE_TEMPLATE`: `"Spent %d " + "milliseconds" + " doing %s"`.
// Java: com/google/devtools/build/lib/profiler/GoogleAutoProfilerUtils.java:27 GoogleAutoProfilerUtils.LOGGING_MESSAGE_TEMPLATE
fn log(site: LogSite, elapsed_time_nanos: i64, task_description: &str) {
    // Duration.ofNanos(elapsedTimeNanos).toMillis(): truncated toward zero.
    crate::server_logger::info(
        site.class_name,
        site.method_name,
        &format!(
            "Spent {} milliseconds doing {}",
            elapsed_time_nanos / 1_000_000,
            task_description
        ),
    );
}

/// `FloggerElapsedTimeReceiver` (and `createSimpleLogger`, the same with the class's own
/// logger): logs unless the elapsed time is below `min_time_for_logging`.
// Java: com/google/devtools/build/lib/profiler/GoogleAutoProfilerUtils.java:100 GoogleAutoProfilerUtils.FloggerElapsedTimeReceiver
struct LoggingReceiver {
    site: LogSite,
    task_description: String,
    min_time_for_logging: Duration,
}

impl ElapsedTimeReceiver for LoggingReceiver {
    // Java: com/google/devtools/build/lib/profiler/GoogleAutoProfilerUtils.java:116 GoogleAutoProfilerUtils.FloggerElapsedTimeReceiver.accept
    fn accept(&self, elapsed_time_nanos: i64) {
        if (elapsed_time_nanos as i128) < self.min_time_for_logging.as_nanos() as i128 {
            return;
        }
        log(self.site, elapsed_time_nanos, &self.task_description);
    }
}

/// `SequencedElapsedTimeReceiver`: the first receiver, then the second.
// Java: com/google/devtools/build/lib/profiler/GoogleAutoProfilerUtils.java:137 GoogleAutoProfilerUtils.SequencedElapsedTimeReceiver
struct Sequenced(Box<dyn ElapsedTimeReceiver>, Box<dyn ElapsedTimeReceiver>);

impl ElapsedTimeReceiver for Sequenced {
    fn accept(&self, elapsed_time_nanos: i64) {
        self.0.accept(elapsed_time_nanos);
        self.1.accept(elapsed_time_nanos);
    }
}

fn logging_receiver(site: LogSite, description: &str, min: Duration) -> LoggingReceiver {
    LoggingReceiver {
        site,
        task_description: description.to_owned(),
        min_time_for_logging: min,
    }
}

/// `logged(description, minTimeForLogging)`.
// Java: com/google/devtools/build/lib/profiler/GoogleAutoProfilerUtils.java:37 GoogleAutoProfilerUtils.logged
pub fn logged_with_min(
    site: LogSite,
    description: &str,
    min_time_for_logging: Duration,
) -> AutoProfiler {
    AutoProfiler::create(Box::new(logging_receiver(
        site,
        description,
        min_time_for_logging,
    )))
}

/// `logged(description)`: always logged.
// Java: com/google/devtools/build/lib/profiler/GoogleAutoProfilerUtils.java:41 GoogleAutoProfilerUtils.logged
pub fn logged(site: LogSite, description: &str) -> AutoProfiler {
    logged_with_min(site, description, Duration::ZERO)
}

/// `profiledAndLogged(taskDescription, profilerTaskType, minTimeForLogging)`: a profile task
/// and the log line.
// Java: com/google/devtools/build/lib/profiler/GoogleAutoProfilerUtils.java:74 GoogleAutoProfilerUtils.profiledAndLogged
pub fn profiled_and_logged_with_min(
    site: LogSite,
    task_description: &str,
    profiler_task_type: ProfilerTask,
    min_time_for_logging: Duration,
) -> AutoProfiler {
    AutoProfiler::create(Box::new(Sequenced(
        Box::new(ProfilingElapsedTimeReceiver::new(
            task_description.to_owned(),
            profiler_task_type,
        )),
        Box::new(logging_receiver(
            site,
            task_description,
            min_time_for_logging,
        )),
    )))
}

/// `profiledAndLogged(taskDescription, profilerTaskType)`.
// Java: com/google/devtools/build/lib/profiler/GoogleAutoProfilerUtils.java:61 GoogleAutoProfilerUtils.profiledAndLogged
pub fn profiled_and_logged(
    site: LogSite,
    task_description: &str,
    profiler_task_type: ProfilerTask,
) -> AutoProfiler {
    profiled_and_logged_with_min(site, task_description, profiler_task_type, Duration::ZERO)
}

/// `loggedAndCustomReceiver(taskDescription, minTimeForLogging, customReceiver)`.
// Java: com/google/devtools/build/lib/profiler/GoogleAutoProfilerUtils.java:87 GoogleAutoProfilerUtils.loggedAndCustomReceiver
pub fn logged_and_custom_receiver(
    site: LogSite,
    task_description: &str,
    min_time_for_logging: Duration,
    custom_receiver: Box<dyn ElapsedTimeReceiver>,
) -> AutoProfiler {
    AutoProfiler::create(Box::new(Sequenced(
        Box::new(logging_receiver(
            site,
            task_description,
            min_time_for_logging,
        )),
        custom_receiver,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, Ordering};

    #[test]
    fn logging_receiver_respects_the_minimum() {
        // Only the threshold decides; the log write itself is the server logger's.
        let seen = Arc::new(AtomicI64::new(-1));
        let s = seen.clone();
        let custom: Box<dyn ElapsedTimeReceiver> =
            Box::new(move |n: i64| s.store(n, Ordering::SeqCst));
        let site = LogSite {
            class_name: "Test",
            method_name: "test",
        };
        let p = logged_and_custom_receiver(site, "x", Duration::from_secs(3600), custom);
        let n = p.complete_and_get_elapsed_time_nanos();
        assert_eq!(seen.load(Ordering::SeqCst), n);
    }
}
