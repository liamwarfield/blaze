//! The profile traces of `DiskBackedFileSystem` (the base of the Unix file system): `VFS_OPEN`
//! when a file is opened, `VFS_READ` around each read and `VFS_WRITE` around each write, each
//! with the path, when those tasks are profiled; none for an internal output stream.
//!
//! PORT: Java has no test of these traces at the pin; this one checks the port of
//! `DiskBackedFileSystem.getInputStream`, `getOutputStream` and the profiled streams.

use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};

use blaze_util::profiler::json_profile::JsonProfile;
use blaze_util::profiler::{
    Clock, CounterSeriesCollector, Format, LocalResourceCollector, Profiler, ProfilerTask,
    ProfilerTaskSet,
};
use blaze_vfs::{DigestHashFunction, Path, UnixFileSystem};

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

/// Runs `f` with the profiler recording `tasks` (all durations) and returns the trace's events
/// as `(category, name)`.
fn profile(tasks: &[ProfilerTask], f: impl FnOnce()) -> Vec<(String, String)> {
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
    f();
    profiler.stop().unwrap();
    let bytes = buffer.0.lock().unwrap().clone();
    JsonProfile::from_reader(&bytes[..])
        .unwrap()
        .get_trace_events()
        .iter()
        .filter_map(|event| Some((event.category()?.to_string(), event.name().to_string())))
        .collect()
}

fn count(events: &[(String, String)], category: &str, name: &str) -> usize {
    events
        .iter()
        .filter(|(c, n)| c == category && n == name)
        .count()
}

fn temp_dir(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "blaze-vfs-profile-test-{}-{name}",
        std::process::id()
    ))
}

fn temp_file(name: &str) -> Path {
    let dir = temp_dir(name);
    std::fs::create_dir_all(&dir).unwrap();
    let fs = UnixFileSystem::create(DigestHashFunction::Sha256);
    Path::create_from_str(dir.join("file").to_str().unwrap(), &fs)
}

// One test, as the profiler is a process-wide instance.
#[test]
fn open_read_and_write_are_profiled_with_the_path() {
    let file = temp_file("all");
    let name = file.get_path_string().to_string();
    let events = profile(
        &[
            ProfilerTask::VFS_OPEN,
            ProfilerTask::VFS_READ,
            ProfilerTask::VFS_WRITE,
        ],
        || {
            let mut out = file.get_output_stream().unwrap();
            out.write_all(b"hello").unwrap();
            out.write_all(b" world").unwrap();
            drop(out);
            let mut input = file.get_input_stream().unwrap();
            let mut buf = [0u8; 4];
            input.read_exact(&mut buf).unwrap();
            let mut rest = Vec::new();
            input.read_to_end(&mut rest).unwrap();
        },
    );
    // One VFS_OPEN for the output stream and one for the input stream.
    assert_eq!(count(&events, "VFS open", &name), 2, "{events:?}");
    // Two writes of the whole buffer: two VFS_WRITE tasks.
    assert_eq!(count(&events, "VFS write", &name), 2, "{events:?}");
    // The input stream is not buffered when it is profiled: each read is a task (at least the
    // first read and the read that finds the end of the file).
    assert!(count(&events, "VFS read", &name) >= 2, "{events:?}");

    // Not profiled: no task, and the streams still work.
    let file = temp_file("none");
    let name = file.get_path_string().to_string();
    let events = profile(&[ProfilerTask::VFS_STAT], || {
        let mut out = file.get_output_stream().unwrap();
        out.write_all(b"data").unwrap();
        drop(out);
        let mut s = String::new();
        file.get_input_stream()
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        assert_eq!(s, "data");
    });
    assert_eq!(count(&events, "VFS open", &name), 0, "{events:?}");
    assert_eq!(count(&events, "VFS read", &name), 0, "{events:?}");
    assert_eq!(count(&events, "VFS write", &name), 0, "{events:?}");

    for test in ["all", "none"] {
        let _ = std::fs::remove_dir_all(temp_dir(test));
    }
}
