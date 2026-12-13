//! Port of `com/google/devtools/build/lib/profiler/ThreadMetadata.java`.

use std::cell::{Cell, RefCell};
use std::io::{self, Write};
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use super::json_writer::JsonWriter;
use super::trace_data::TraceData;

/// The JVM never returns 0 as thread ID, so we use that as fake thread ID for the critical path.
// Java: com/google/devtools/build/lib/profiler/ThreadMetadata.java:47 ThreadMetadata.CRITICAL_PATH_THREAD_ID
pub const CRITICAL_PATH_THREAD_ID: i64 = 0;

static NEXT_THREAD_ID: AtomicI64 = AtomicI64::new(1);

thread_local! {
    /// This OS thread's own id, 0 until it is first asked for. It has no destructor, so it can be
    /// read while the thread's other thread-locals are being destroyed.
    static OWN_THREAD_ID: Cell<i64> = const { Cell::new(0) };
    /// The Java thread this OS thread acts as: its own record (made on first use), or the record
    /// it adopted ([`JavaThread::adopt`]).
    static CURRENT: RefCell<Option<JavaThread>> = const { RefCell::new(None) };
}

/// This OS thread's own id.
///
/// PORT: Rust's `ThreadId::as_u64` is unstable; each thread gets the next number of a process-wide
/// counter the first time it asks (like the JVM, never 0).
// PORT: no Java counterpart (the JVM numbers its threads).
fn own_thread_id() -> i64 {
    OWN_THREAD_ID.with(|id| {
        if id.get() == 0 {
            id.set(NEXT_THREAD_ID.fetch_add(1, Ordering::Relaxed));
        }
        id.get()
    })
}

/// What `Thread.currentThread()` stands for to the profiler and the Starlark debugger: one Java
/// thread's id, its name, and the trace writer's once-per-thread mark.
///
/// PORT: Java evaluates Starlark on the calling Skyframe worker thread. Blaze runs an evaluation
/// on a helper OS thread with a larger stack (blaze_starlark `eval::run_on_evaluation_thread`),
/// which adopts its caller's record for its whole life, so the evaluation's profiler lane, its
/// trace metadata and its debugger thread are the worker's, as in Java. Two OS threads never act
/// as one Java thread at the same time: that helper is the only adopter, and its caller waits in
/// the helper's `join` (in `run_on_evaluation_thread`) from the spawn until after the helper has
/// dropped its [`AdoptedJavaThread`] guard, which lives inside the helper's closure.
// PORT: no Java counterpart (the JVM's `Thread` object).
#[derive(Clone, Debug)]
pub struct JavaThread(Arc<JavaThreadRecord>);

#[derive(Debug)]
struct JavaThreadRecord {
    /// `Thread.getId()`.
    id: i64,
    /// `Thread.getName()`.
    name: String,
    /// The id of the last trace writer this Java thread posted its metadata to, 0 for none
    /// (`JsonTraceFileWriter.metadataPosted`, a `ThreadLocal` of one writer).
    metadata_posted_to: AtomicU64,
}

impl JavaThread {
    /// The record of this OS thread itself.
    ///
    /// PORT: a Rust thread without a name (one started by a library without `Builder::name`) has
    /// the JVM's default name scheme, `Thread-<id>`.
    fn of_this_thread() -> JavaThread {
        let id = own_thread_id();
        let name = match std::thread::current().name() {
            Some(name) => name.to_string(),
            None => format!("Thread-{id}"),
        };
        JavaThread(Arc::new(JavaThreadRecord {
            id,
            name,
            metadata_posted_to: AtomicU64::new(0),
        }))
    }

    /// `Thread.currentThread()`: the record this OS thread acts as.
    pub fn current() -> JavaThread {
        with_current(JavaThread::clone)
    }

    /// Makes this OS thread act as `self` until the returned guard is dropped; then it acts again
    /// as it did before.
    pub fn adopt(&self) -> AdoptedJavaThread {
        let previous = CURRENT.with(|c| c.borrow_mut().replace(self.clone()));
        AdoptedJavaThread {
            previous,
            _not_send: PhantomData,
        }
    }

    /// `Thread.getId()`.
    pub fn id(&self) -> i64 {
        self.0.id
    }

    /// `Thread.getName()`.
    pub fn name(&self) -> &str {
        &self.0.name
    }
}

/// Puts back the Java thread an OS thread acted as before [`JavaThread::adopt`]. It stays on the
/// thread that adopted (it is not `Send`).
pub struct AdoptedJavaThread {
    previous: Option<JavaThread>,
    _not_send: PhantomData<*const ()>,
}

impl Drop for AdoptedJavaThread {
    fn drop(&mut self) {
        let previous = self.previous.take();
        // During the thread's own teardown the slot may be gone already: nothing to put back.
        let _ = CURRENT.try_with(|current| *current.borrow_mut() = previous);
    }
}

/// Runs `f` on the record this OS thread acts as. While the thread's thread-locals are being
/// destroyed, `f` gets a fresh record of the thread itself (the same id and name, no trace mark).
fn with_current<R>(f: impl FnOnce(&JavaThread) -> R) -> R {
    let mut f = Some(f);
    let result = CURRENT.try_with(|current| {
        let mut current = current.borrow_mut();
        let thread = current.get_or_insert_with(JavaThread::of_this_thread);
        (f.take().expect("runs once"))(thread)
    });
    match result {
        Ok(r) => r,
        Err(_) => (f.take().expect("did not run"))(&JavaThread::of_this_thread()),
    }
}

/// `Thread.currentThread().getId()`.
pub fn current_thread_id() -> i64 {
    with_current(|thread| thread.0.id)
}

/// `Thread.currentThread().getName()`.
pub fn current_thread_name() -> String {
    with_current(|thread| thread.0.name.clone())
}

/// `!metadataPosted.get()` followed by `metadataPosted.set(true)` for the writer `writer_id`:
/// whether the current Java thread had not yet posted its metadata to that writer. Marks it as
/// posted.
// Java: com/google/devtools/build/lib/profiler/JsonTraceFileWriter.java:113 JsonTraceFileWriter.enqueue
pub(crate) fn mark_metadata_posted(writer_id: u64) -> bool {
    with_current(|thread| {
        thread
            .0
            .metadata_posted_to
            .swap(writer_id, Ordering::Relaxed)
            != writer_id
    })
}

/// This class is used to insert metadata about threads into the JSON trace profile.
// Java: com/google/devtools/build/lib/profiler/ThreadMetadata.java:24 ThreadMetadata
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadMetadata {
    readable_name: String,
    thread_id: i64,
    sort_index: i64,
}

/// These constants describe ranges of threads. We suppose that there are no more than 10_000
/// threads of each kind, otherwise the profile becomes unreadable anyway. So the sort index of
/// skyframe threads is in range [10_000..20_000) for example.
const SKYFRAME_EVALUATOR_SHIFT: i64 = 10_000;
const SKYFRAME_EVALUATOR_CPU_HEAVY_SHIFT: i64 = 20_000;
const SKYFRAME_EVALUATOR_EXECUTION_SHIFT: i64 = 30_000;
const SKYFRAME_EVALUATOR_MEMOIZING_SHIFT: i64 = 40_000;
const DYNAMIC_EXECUTION_SHIFT: i64 = 100_000;
const INCLUDE_SCANNER_SHIFT: i64 = 200_000;
const CRITICAL_PATH_SORT_INDEX: i64 = 0;
const MAIN_THREAD_SORT_INDEX: i64 = 1;
const GC_THREAD_SORT_INDEX: i64 = 2;
const MAX_SORT_INDEX: i64 = 1_000_000;

impl ThreadMetadata {
    // Java: com/google/devtools/build/lib/profiler/ThreadMetadata.java:29 ThreadMetadata.<init>
    pub fn new(readable_name: impl Into<String>, thread_id: i64) -> Self {
        let readable_name = readable_name.into();
        let sort_index = get_sort_index(&readable_name);
        ThreadMetadata {
            readable_name,
            thread_id,
            sort_index,
        }
    }

    // Java: com/google/devtools/build/lib/profiler/ThreadMetadata.java:35 ThreadMetadata.<init>
    pub fn with_sort_index(
        readable_name: impl Into<String>,
        thread_id: i64,
        sort_index: i64,
    ) -> Self {
        ThreadMetadata {
            readable_name: readable_name.into(),
            thread_id,
            sort_index,
        }
    }

    /// The metadata of the current thread.
    // Java: com/google/devtools/build/lib/profiler/ThreadMetadata.java:41 ThreadMetadata.<init>
    pub fn current() -> Self {
        let name = current_thread_name();
        ThreadMetadata {
            readable_name: get_readable_name(&name),
            thread_id: current_thread_id(),
            sort_index: get_sort_index(&name),
        }
    }

    /// In order to display the actions on the critical path in a nice way, we fake a thread for
    /// them.
    // Java: com/google/devtools/build/lib/profiler/ThreadMetadata.java:50 ThreadMetadata.createFakeThreadMetadataForCriticalPath
    pub fn create_fake_thread_metadata_for_critical_path() -> Self {
        Self::with_sort_index(
            "Critical Path",
            CRITICAL_PATH_THREAD_ID,
            CRITICAL_PATH_SORT_INDEX,
        )
    }

    pub fn get_readable_name(&self) -> &str {
        &self.readable_name
    }

    pub fn get_thread_id(&self) -> i64 {
        self.thread_id
    }

    pub fn get_sort_index(&self) -> i64 {
        self.sort_index
    }
}

// Java: com/google/devtools/build/lib/profiler/ThreadMetadata.java:54 ThreadMetadata.isMainThread
fn is_main_thread(thread_name: &str) -> bool {
    thread_name.starts_with("grpc-command")
}

// Java: com/google/devtools/build/lib/profiler/ThreadMetadata.java:58 ThreadMetadata.isGCThread
fn is_gc_thread(thread_name: &str) -> bool {
    thread_name == "Notification Thread"
}

// Java: com/google/devtools/build/lib/profiler/ThreadMetadata.java:62 ThreadMetadata.getReadableName
fn get_readable_name(thread_name: &str) -> String {
    if is_main_thread(thread_name) {
        return "Main Thread".to_string();
    }

    if is_gc_thread(thread_name) {
        return "Garbage Collector".to_string();
    }

    thread_name.to_string()
}

/// `NUMBER_PATTERN.matcher(threadName).find()` with `\d+` (ASCII digits) and
/// `Long.parseLong(group)`; `None` when there is no number or it does not fit a long.
fn first_number(thread_name: &str) -> Option<Option<i64>> {
    let start = thread_name.find(|c: char| c.is_ascii_digit())?;
    let rest = &thread_name[start..];
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    Some(rest[..end].parse::<i64>().ok())
}

// Java: com/google/devtools/build/lib/profiler/ThreadMetadata.java:95 ThreadMetadata.getSortIndex
fn get_sort_index(thread_name: &str) -> i64 {
    if is_main_thread(thread_name) {
        return MAIN_THREAD_SORT_INDEX;
    }

    if is_gc_thread(thread_name) {
        return GC_THREAD_SORT_INDEX;
    }

    let extracted_number = match first_number(thread_name) {
        None => return MAX_SORT_INDEX,
        // If the number cannot be parsed, e.g. is larger than a long, the actual position is
        // not really relevant.
        Some(None) => return MAX_SORT_INDEX,
        Some(Some(n)) => n,
    };

    if thread_name.starts_with("skyframe-evaluator") {
        if thread_name.starts_with("skyframe-evaluator-cpu-heavy") {
            return SKYFRAME_EVALUATOR_CPU_HEAVY_SHIFT.wrapping_add(extracted_number);
        }
        if thread_name.starts_with("skyframe-evaluator-execution") {
            return SKYFRAME_EVALUATOR_EXECUTION_SHIFT.wrapping_add(extracted_number);
        }
        if thread_name.starts_with("skyframe-evaluator-memoizing") {
            return SKYFRAME_EVALUATOR_MEMOIZING_SHIFT.wrapping_add(extracted_number);
        }
        return SKYFRAME_EVALUATOR_SHIFT.wrapping_add(extracted_number);
    }

    if thread_name.starts_with("dynamic-execution") {
        return DYNAMIC_EXECUTION_SHIFT.wrapping_add(extracted_number);
    }

    if thread_name.starts_with("Include scanner") {
        return INCLUDE_SCANNER_SHIFT.wrapping_add(extracted_number);
    }

    MAX_SORT_INDEX
}

impl TraceData for ThreadMetadata {
    // Java: com/google/devtools/build/lib/profiler/ThreadMetadata.java:146 ThreadMetadata.writeTraceData
    fn write_trace_data(
        &self,
        json_writer: &mut JsonWriter<&mut dyn Write>,
        _profile_start_time_nanos: i64,
    ) -> io::Result<()> {
        json_writer.set_indent("  ");
        json_writer.begin_object()?;
        json_writer.set_indent("");
        json_writer.name("name")?.value_str("thread_name")?;
        json_writer.name("ph")?.value_str("M")?;
        json_writer.name("pid")?.value_long(1)?;
        json_writer.name("tid")?.value_long(self.thread_id)?;
        json_writer.name("args")?;

        json_writer.begin_object()?;
        json_writer.name("name")?.value_str(&self.readable_name)?;
        json_writer.end_object()?;

        json_writer.end_object()?;

        json_writer.set_indent("  ");
        json_writer.begin_object()?;
        json_writer.set_indent("");
        json_writer.name("name")?.value_str("thread_sort_index")?;
        json_writer.name("ph")?.value_str("M")?;
        json_writer.name("pid")?.value_long(1)?;
        json_writer.name("tid")?.value_long(self.thread_id)?;
        json_writer.name("args")?;

        json_writer.begin_object()?;
        json_writer
            .name("sort_index")?
            .value_long(self.sort_index)?;
        json_writer.end_object()?;

        json_writer.end_object()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_indices_follow_the_thread_kinds() {
        assert_eq!(get_sort_index("grpc-command-3"), 1);
        assert_eq!(get_sort_index("Notification Thread"), 2);
        assert_eq!(get_sort_index("skyframe-evaluator-12"), 10_012);
        assert_eq!(get_sort_index("skyframe-evaluator-memoizing-3"), 40_003);
        assert_eq!(get_sort_index("skyframe-evaluator"), 1_000_000);
        assert_eq!(get_sort_index("collect-local-resources"), 1_000_000);
        assert_eq!(get_readable_name("grpc-command-0"), "Main Thread");
    }

    /// A thread that adopts another's record has that thread's id and name (and so its lane in
    /// the profile) until the guard is dropped; then its own again.
    // PORT: no Java counterpart (JavaThread::adopt).
    #[test]
    fn an_adopted_thread_has_the_callers_id_and_name() {
        let caller_id = current_thread_id();
        let caller_name = current_thread_name();
        let caller = JavaThread::current();
        assert_eq!(
            (caller.id(), caller.name()),
            (caller_id, caller_name.as_str())
        );
        std::thread::Builder::new()
            .name("adopting-helper".to_owned())
            .spawn(move || {
                let own_id = current_thread_id();
                assert_ne!(own_id, caller_id);
                {
                    let _adopted = caller.adopt();
                    assert_eq!(current_thread_id(), caller_id);
                    assert_eq!(current_thread_name(), caller_name);
                    let metadata = ThreadMetadata::current();
                    assert_eq!(metadata.get_thread_id(), caller_id);
                    assert_eq!(metadata.get_readable_name(), caller_name);
                }
                assert_eq!(current_thread_id(), own_id);
                assert_eq!(current_thread_name(), "adopting-helper");
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
