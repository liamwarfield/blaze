//! The profiler sees an evaluation on its caller's lane: a task recorded on the helper thread of
//! `eval::run_on_evaluation_thread` carries the caller's thread id, and the lane's metadata
//! names the caller's thread.
//!
//! PORT: no Java counterpart (Java evaluates on the caller's thread). A test binary of its own:
//! the profiler is a process-wide singleton.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use blaze_starlark::eval::run_on_evaluation_thread;
use blaze_util::profiler::json_profile::JsonProfile;
use blaze_util::profiler::thread_metadata::{current_thread_id, current_thread_name};
use blaze_util::profiler::{
    Clock, CounterSeriesCollector, Format, LocalResourceCollector, Profiler, ProfilerTask,
    ProfilerTaskSet,
};

struct SystemClock;

impl Clock for SystemClock {
    fn current_time_millis(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    }

    fn nano_time(&self) -> i64 {
        static START: std::sync::LazyLock<std::time::Instant> =
            std::sync::LazyLock::new(std::time::Instant::now);
        START.elapsed().as_nanos() as i64 + 1
    }
}

struct NoResources;

impl LocalResourceCollector for NoResources {
    fn start(&self) {}
    fn register_counter_series_collector(&self, _collector: Box<dyn CounterSeriesCollector>) {}
    fn stop(&self) {}
}

#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Write for Buffer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_task_on_the_evaluation_thread_is_on_the_callers_lane() {
    let profiler = Profiler::instance();
    let buffer = Buffer::default();
    let clock = Arc::new(SystemClock);
    let start = clock.nano_time();
    profiler
        .start(
            ProfilerTaskSet::all(),
            Some(Box::new(buffer.clone())),
            Some(Format::JSON_TRACE_FILE_FORMAT),
            "output_base".into(),
            "00000000-0000-0000-0000-000000000000".into(),
            true,
            clock,
            start,
            false,
            false,
            false,
            false,
            false,
            Arc::new(NoResources),
            "release 9.3.2".into(),
        )
        .unwrap();
    let caller_id = current_thread_id();
    let caller_name = current_thread_name();
    run_on_evaluation_thread(|| {
        let _task = Profiler::instance().profile(ProfilerTask::STARLARK_USER_FN, "on the helper");
    });
    profiler.stop().unwrap();

    let bytes = buffer.0.lock().unwrap().clone();
    let profile = JsonProfile::from_reader(&bytes[..]).unwrap();
    let events = profile.get_trace_events();
    let task = events
        .iter()
        .find(|e| e.name() == "on the helper")
        .expect("the task is in the profile");
    assert_eq!(task.thread_id(), caller_id);
    let lane_names: Vec<&str> = events
        .iter()
        .filter(|e| e.name() == "thread_name" && e.thread_id() == caller_id)
        .filter_map(|e| e.args()?.get("name")?.as_str())
        .collect();
    assert_eq!(lane_names, vec![caller_name.as_str()]);
    assert!(
        !events
            .iter()
            .filter(|e| e.name() == "thread_name")
            .any(|e| e.args().and_then(|a| a.get("name")?.as_str()) == Some("starlark-eval")),
        "no starlark-eval lane"
    );
}
