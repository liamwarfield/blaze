//! The profiler lanes of the worker threads of repository fetching and module extension
//! evaluation: Java runs `computeInternal` (RepositoryFetchFunction.java:182-187) and
//! `runInternal` (RegularRunnableExtension.java:234-245) on a virtual thread named
//! `"starlark-repository-" + repositoryName.getName()` and `"module-extension-" + extensionId`
//! (WorkerSkyKeyComputeState.java:161), and the profiler writes that thread's tasks on a lane
//! named from the thread name (Profiler.borrowLane, guessThreadPrefix, LaneGenerator.acquire).
//!
//! Expected lane names follow Java's rule applied to Java's thread name: guessThreadPrefix cuts
//! the name before its trailing digits, or before its last character when that is not a digit;
//! the lane is the prefix, `-` unless the prefix ends with one, the lane's index from 0, and
//! ` (Virtual)`. The oracle's profile of a fetch of brotli's dependencies
//! (~/.cache/blaze/work/sweep-2/probe34/oracle/profile.json, Bazel 9.3.2) shows the same form:
//! the repository `rules_cc+` is on the lane `starlark-repository-rules_cc-0 (Virtual)`, and the
//! extension `@@rules_cc+//cc:extensions.bzl%cc_configure_extension` on
//! `module-extension-@@rules_cc+//cc:extensions.bzl%cc_configure_extensio-0 (Virtual)`.
//!
//! PORT: Java has no test of these lanes at the pin. The profiler is one per process, so these
//! tests have their own test binary and hold `SERIAL`.

mod common;

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use blaze_util::profiler::json_profile::{JsonProfile, TraceEvent};
use blaze_util::profiler::{
    Clock, CounterSeriesCollector, Format, LocalResourceCollector, Profiler, ProfilerTask,
    ProfilerTaskSet,
};
use common::Scratch;
use common::run;

static SERIAL: Mutex<()> = Mutex::new(());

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

struct NoResources;

impl LocalResourceCollector for NoResources {
    fn start(&self) {}
    fn register_counter_series_collector(&self, _collector: Box<dyn CounterSeriesCollector>) {}
    fn stop(&self) {}
}

struct SystemClock;

impl Clock for SystemClock {
    fn current_time_millis(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    }
    fn nano_time(&self) -> i64 {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        START
            .get_or_init(std::time::Instant::now)
            .elapsed()
            .as_nanos() as i64
    }
}

/// Runs `f` with the profiler recording `tasks` (all durations) and returns the trace's events.
fn profile<R>(tasks: &[ProfilerTask], f: impl FnOnce() -> R) -> (R, Vec<TraceEvent>) {
    let profiler = Profiler::instance();
    let _ = profiler.stop();
    profiler.clear();
    let mut set = ProfilerTaskSet::empty();
    for task in tasks {
        set.add(*task);
    }
    let buffer = Buffer::default();
    let clock = Arc::new(SystemClock);
    profiler
        .start(
            set,
            Some(Box::new(buffer.clone())),
            Some(Format::JSON_TRACE_FILE_FORMAT),
            "dummy_output_base".into(),
            "00000000-0000-0000-0000-000000000000".into(),
            /* record_all_durations= */ true,
            clock.clone(),
            clock.nano_time(),
            /* slim_profile= */ false,
            false,
            false,
            false,
            false,
            Arc::new(NoResources),
            "release 9.3.2".into(),
        )
        .unwrap();
    let result = f();
    profiler.stop().unwrap();
    let bytes = buffer.0.lock().unwrap().clone();
    let events = JsonProfile::from_reader(&bytes[..])
        .unwrap()
        .get_trace_events()
        .to_vec();
    (result, events)
}

/// The thread id of the thread record named `name`, if the trace has one.
fn thread_record(events: &[TraceEvent], name: &str) -> Option<i64> {
    events
        .iter()
        .find(|e| {
            e.name() == "thread_name"
                && e.args()
                    .and_then(|a| a.get("name"))
                    .and_then(|n| n.as_str())
                    == Some(name)
        })
        .map(TraceEvent::thread_id)
}

/// The names of all thread records, for failure messages.
fn thread_names(events: &[TraceEvent]) -> Vec<String> {
    events
        .iter()
        .filter(|e| e.name() == "thread_name")
        .filter_map(|e| e.args()?.get("name")?.as_str().map(str::to_string))
        .collect()
}

/// The one event of category `task`'s description named `name`.
fn task_event<'a>(events: &'a [TraceEvent], task: ProfilerTask, name: &str) -> &'a TraceEvent {
    let found: Vec<&TraceEvent> = events
        .iter()
        .filter(|e| e.category() == Some(task.description()) && e.name() == name)
        .collect();
    assert_eq!(found.len(), 1, "{task:?} {name}: {found:?}");
    found[0]
}

#[test]
fn blaze_only_starlark_repository_fetch_runs_on_a_virtual_lane() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    run(|| {
        let s = Scratch::new();
        s.file(
            "MODULE.bazel",
            "my_rule = use_repo_rule('//:rule.bzl', 'my_rule')\n\
             my_rule(name = 'foo')\n",
        );
        s.file("BUILD", "");
        s.file(
            "rule.bzl",
            "def _impl(rctx):\n\
             \x20 rctx.file('BUILD', 'filegroup(name = \"bar\")\\n')\n\
             my_rule = repository_rule(implementation = _impl)\n",
        );
        let ev = s.evaluator(&[]);
        let (fetched, events) = profile(
            &[
                ProfilerTask::REPOSITORY_FETCH,
                ProfilerTask::STARLARK_REPOSITORY_FN,
            ],
            || s.fetch(&ev, "+my_rule+foo"),
        );
        fetched.unwrap_or_else(|e| panic!("{e}\n{:?}", s.events()));

        // Thread name "starlark-repository-+my_rule+foo": it ends in a non-digit, so the prefix
        // is the name without its last character; the prefix does not end with '-'.
        let lane = thread_record(&events, "starlark-repository-+my_rule+fo-0 (Virtual)")
            .unwrap_or_else(|| panic!("no lane; thread records: {:?}", thread_names(&events)));
        // Profiler.java:1006: lane ids start at 1_000_000.
        assert!(lane >= 1_000_000, "{lane}");

        // The Starlark function runs on the worker thread (RepositoryFetchFunction.java:677),
        // so on its lane; the event's name is the repository's name.
        let call = task_event(
            &events,
            ProfilerTask::STARLARK_REPOSITORY_FN,
            "+my_rule+foo",
        );
        assert_eq!(call.thread_id(), lane);

        // REPOSITORY_FETCH is profiled around the worker, on the SkyFunction's thread
        // (RepositoryFetchFunction.java:156-157): not on the lane, and on a thread whose record
        // is not a virtual lane's.
        let fetch = task_event(&events, ProfilerTask::REPOSITORY_FETCH, "@@+my_rule+foo");
        assert_ne!(fetch.thread_id(), lane);
        assert!(
            events.iter().all(|e| e.name() != "thread_name"
                || e.thread_id() != fetch.thread_id()
                || !e
                    .args()
                    .and_then(|a| a.get("name"))
                    .and_then(|n| n.as_str())
                    .unwrap_or("")
                    .ends_with(" (Virtual)")),
            "{:?}",
            thread_names(&events)
        );
    })
}

#[test]
fn blaze_only_module_extension_runs_on_a_virtual_lane() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    run(|| {
        let s = Scratch::new();
        s.file(
            "MODULE.bazel",
            "ext = use_extension('//:defs.bzl', 'ext')\n\
             use_repo(ext, 'foo')\n",
        );
        s.file("BUILD", "");
        s.file(
            "defs.bzl",
            "def _data_repo_impl(rctx):\n\
             \x20 rctx.file('BUILD', 'filegroup(name = \"x\")')\n\
             data_repo = repository_rule(implementation = _data_repo_impl)\n\
             def _ext_impl(mctx):\n\
             \x20 data_repo(name = 'foo')\n\
             ext = module_extension(implementation = _ext_impl)\n",
        );
        let ev = s.evaluator(&[]);
        let (fetched, events) = profile(&[ProfilerTask::BZLMOD], || s.fetch(&ev, "+ext+foo"));
        fetched.unwrap_or_else(|e| panic!("{e}\n{:?}", s.events()));

        // Thread name "module-extension-" + ModuleExtensionId.toString(), the label's
        // unambiguous canonical form, '%' and the extension's name: "module-extension-
        // @@//:defs.bzl%ext". It ends in a non-digit, so the prefix is the name without its last
        // character; the prefix does not end with '-'.
        let lane = thread_record(&events, "module-extension-@@//:defs.bzl%ex-0 (Virtual)")
            .unwrap_or_else(|| panic!("no lane; thread records: {:?}", thread_names(&events)));
        assert!(lane >= 1_000_000, "{lane}");

        // The implementation function runs on the worker thread
        // (RegularRunnableExtension.java:293), so on its lane.
        let evaluate = task_event(
            &events,
            ProfilerTask::BZLMOD,
            "evaluate module extension: @@//:defs.bzl%ext",
        );
        assert_eq!(evaluate.thread_id(), lane);
    })
}
