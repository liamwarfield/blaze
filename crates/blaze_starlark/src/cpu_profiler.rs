//! The Starlark CPU profiler (`--starlark_cpu_profile`): Java's `CpuProfiler`, its native timer
//! (`cpu_profiler_posix.cc`) and its `PprofWriter`.
//!
//! How ticks are made and attributed, as at the pin:
//! - [`start`] installs a `SIGPROF` handler and arms `setitimer(ITIMER_PROF)` with the period
//!   (10 ms from the dispatcher). The kernel sends `SIGPROF` each time the process has used that
//!   much CPU, to the thread that was running. The handler writes that thread's kernel id
//!   (`gettid`, 4 bytes big-endian) to a non-blocking pipe.
//! - The "SIGPROF router" thread reads the ids and increments the tick counter of the Starlark
//!   thread registered for that OS thread ([`set_starlark_thread`]).
//! - Each evaluation registers itself on its first call-stack push while a profiler runs, and
//!   records its accrued ticks with its current call stack at every push and pop
//!   ([`StarlarkThreadProfiling`], Java's `StarlarkThread.push` and `pop`).
//!
//! Blaze does exactly this, with the same system calls (`libc` in place of JNI), so the
//! attribution is the same: a tick belongs to the OS thread the kernel interrupted, and so to
//! the evaluation running on that thread. The call-stack observation points come from the
//! interpreter (starlark-rust patch 0085, `Evaluator::with_call_stack`, which every call
//! passes through, builtins included, as every Java call passes through `push`/`pop`).
// Java: net/starlark/java/eval/CpuProfiler.java:63 CpuProfiler

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::os::fd::FromRawFd;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// The profiler of the running profile ([`get`]).
static INSTANCE: Mutex<Option<Arc<CpuProfiler>>> = Mutex::new(None);
/// Whether [`INSTANCE`] is set: the push of every Starlark call polls it.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// The registered Starlark threads (their tick counters) by OS thread id.
// Java: net/starlark/java/eval/CpuProfiler.java:101 CpuProfiler.threads
static THREADS: OnceLock<Mutex<HashMap<i32, Arc<AtomicI32>>>> = OnceLock::new();

fn threads() -> &'static Mutex<HashMap<i32, Arc<AtomicI32>>> {
    THREADS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A running profile.
// Java: net/starlark/java/eval/CpuProfiler.java:63 CpuProfiler
pub struct CpuProfiler {
    pprof: Mutex<PprofWriter>,
}

/// One frame of a sampled call stack, as the pprof writer needs it (Java's `Debug.Frame` with
/// its `StarlarkCallable`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileFrame {
    /// `System.identityHashCode(fn)`.
    pub function_identity: i32,
    /// `fn.getName()`, or the file name for a file's top level (`StarlarkThread.TOP_LEVEL`).
    pub function_name: String,
    /// `fn.getLocation().file()`.
    pub function_file: String,
    /// `fn.getLocation().line()`.
    pub function_line: i32,
    /// `fr.getLocation().line()`.
    pub line: i32,
}

/// `CpuProfiler.get()`: the running profiler, or `None`.
// Java: net/starlark/java/eval/CpuProfiler.java:83 CpuProfiler.get
pub fn get() -> Option<Arc<CpuProfiler>> {
    if !ACTIVE.load(Ordering::Acquire) {
        return None;
    }
    INSTANCE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Associates the current OS thread with a Starlark thread (its tick counter), or removes the
/// association (`None`). Returns the previous association.
// Java: net/starlark/java/eval/CpuProfiler.java:108 CpuProfiler.setStarlarkThread
pub fn set_starlark_thread(thread: Option<Arc<AtomicI32>>) -> Option<Arc<AtomicI32>> {
    let mut threads = threads().lock().unwrap_or_else(|e| e.into_inner());
    match thread {
        None => threads.remove(&gettid()),
        Some(thread) => threads.insert(gettid(), thread),
    }
}

/// `Starlark.startCpuProfile(out, period)`: starts the profiler, writing a gzipped pprof
/// profile to `out`. Returns false where profiling is unsupported (never on Linux).
///
/// Returns `Err` with Java's `IllegalStateException` texts when a profile is already running or
/// when another `SIGPROF` handler is installed.
// Java: net/starlark/java/eval/Starlark.java:1228 Starlark.startCpuProfile
// Java: net/starlark/java/eval/CpuProfiler.java:117 CpuProfiler.start
pub fn start(out: Box<dyn Write + Send>, period: Duration) -> Result<bool, IllegalStateException> {
    let mut instance = INSTANCE.lock().unwrap_or_else(|e| e.into_inner());
    if instance.is_some() {
        return Err(IllegalStateException(
            "profiler started twice without intervening stop".to_owned(),
        ));
    }

    start_router();
    if !start_timer(period.as_nanos() as i64 / 1000) {
        return Err(IllegalStateException(
            "profile signal handler already in use".to_owned(),
        ));
    }

    *instance = Some(Arc::new(CpuProfiler {
        pprof: Mutex::new(PprofWriter::new(out, period)),
    }));
    ACTIVE.store(true, Ordering::Release);
    Ok(true)
}

/// `Starlark.stopCpuProfile()`: stops the profiler and writes the rest of the profile.
// Java: net/starlark/java/eval/Starlark.java:1236 Starlark.stopCpuProfile
// Java: net/starlark/java/eval/CpuProfiler.java:136 CpuProfiler.stop
pub fn stop() -> io::Result<()> {
    let profiler = {
        let mut instance = INSTANCE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(profiler) = instance.take() else {
            panic!("java.lang.IllegalStateException: stop without start");
        };
        ACTIVE.store(false, Ordering::Release);
        profiler
    };
    stop_timer();
    profiler
        .pprof
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .write_end()
}

/// Java's `IllegalStateException` from [`start`], with its message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IllegalStateException(pub String);

impl CpuProfiler {
    /// Records `ticks` against `stack` (bottom first).
    // Java: net/starlark/java/eval/CpuProfiler.java:149 CpuProfiler.addEvent
    pub fn add_event(&self, ticks: i32, stack: &[ProfileFrame]) {
        self.pprof
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .write_event(ticks, stack);
    }
}

/// The CPU-profiler part of one `StarlarkThread` (one evaluation): its tick counter, the
/// profiler it reports to, and the association it replaced.
// Java: net/starlark/java/eval/StarlarkThread.java:61 StarlarkThread.cpuTicks
#[derive(Default)]
pub struct StarlarkThreadProfiling {
    cpu_ticks: Arc<AtomicI32>,
    profiler: Mutex<Option<Arc<CpuProfiler>>>,
    saved_thread: Mutex<Option<Arc<AtomicI32>>>,
}

impl StarlarkThreadProfiling {
    pub fn new() -> Self {
        Self::default()
    }

    /// The end of an evaluation whose frames are not known (see `on_call_stack_event`): its
    /// accrued ticks are dropped and the thread's previous association is restored, as the last
    /// pop does.
    fn abandon(&self) {
        let mut profiler = self.profiler.lock().unwrap_or_else(|e| e.into_inner());
        if profiler.is_some() {
            self.cpu_ticks.swap(0, Ordering::SeqCst);
            let saved = self
                .saved_thread
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take();
            set_starlark_thread(saved);
            *profiler = None;
        }
    }

    /// The profiler part of `StarlarkThread.push`, before the new frame is pushed.
    /// `callstack_is_empty` tells whether the stack holds no frame yet; `callstack` gives the
    /// stack as it stands (bottom first), read only when ticks are recorded.
    // Java: net/starlark/java/eval/StarlarkThread.java:262 StarlarkThread.push
    pub fn before_push(
        &self,
        callstack_is_empty: bool,
        callstack: impl FnOnce() -> Vec<ProfileFrame>,
    ) {
        let mut profiler = self.profiler.lock().unwrap_or_else(|e| e.into_inner());
        // Poll for newly installed CPU profiler.
        if profiler.is_none() {
            *profiler = get();
            if profiler.is_some() {
                // Associated current Java thread with this StarlarkThread.
                // (Save the previous association so we can restore it later.)
                *self.saved_thread.lock().unwrap_or_else(|e| e.into_inner()) =
                    set_starlark_thread(Some(self.cpu_ticks.clone()));
            }
        }

        if let Some(profiler) = profiler.as_ref() {
            if callstack_is_empty {
                // If this is the top-level frame, reset the CPU tick counter.
                self.cpu_ticks.store(0, Ordering::SeqCst);
            } else {
                // Record CPU ticks already accrued by the current frame, as otherwise they'd be
                // misattributed to the next frame.
                let ticks = self.cpu_ticks.swap(0, Ordering::SeqCst);
                if ticks > 0 {
                    profiler.add_event(ticks, &callstack());
                }
            }
        }
    }

    /// The profiler part of `StarlarkThread.pop`, before the top frame is removed.
    /// `last` tells whether the frame popped is the bottom one; `callstack` gives the stack
    /// including it (bottom first).
    // Java: net/starlark/java/eval/StarlarkThread.java:303 StarlarkThread.pop
    pub fn before_pop(&self, last: bool, callstack: impl FnOnce() -> Vec<ProfileFrame>) {
        let mut profiler = self.profiler.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = profiler.as_ref() {
            let ticks = self.cpu_ticks.swap(0, Ordering::SeqCst);
            if ticks > 0 {
                p.add_event(ticks, &callstack());
            }

            // If this is the final pop in this thread,
            // unregister it from the profiler.
            if last {
                // Restore the previous association (in case of reentrant evaluation).
                let saved = self
                    .saved_thread
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take();
                set_starlark_thread(saved);
                *profiler = None;
            }
        }
    }
}

// ---- The evaluator's side: Java's StarlarkThread frames from starlark-rust's call stack ----

/// Installs the CPU profiler's call-stack hook (patch 0085) on `eval`: Java's
/// `StarlarkThread.push`/`pop` for the profiler, with the frames Java's `PprofWriter` reads.
/// Every evaluator gets it (`crate::eval::new_evaluator`), as Java profiles every
/// `StarlarkThread`; while no profile runs the hook returns after one atomic load and one
/// thread-local check.
///
/// Each evaluation's state (Java's per-thread `cpuTicks`, `profiler` and `savedThread`) lives in
/// a thread-local map keyed by the evaluator ([`evaluation_key`]; an evaluator is not `Send`):
/// created at the first push that sees a running profiler (Java polls `CpuProfiler.get()`
/// on every push, so a profile started while evaluations run picks them up at their next call),
/// dropped at the evaluation's last pop.
pub fn install_hook(eval: &mut starlark::eval::Evaluator<'_, '_, '_>) {
    eval.set_call_stack_hook(Some(HOOK));
}

const HOOK: starlark::eval::CallStackHook<'static> = &on_call_stack_event;

/// The key of an evaluation in `EVALUATIONS`: its evaluator's address. An evaluator does not
/// move while it evaluates (the hook gets the evaluator the evaluation borrows mutably). A second
/// evaluator over the same live module (`crate::eval::call_live`, a computed default called while
/// the BUILD file's evaluator is inside a rule call) is a separate evaluation with its own state,
/// as Java runs it on a transient `StarlarkThread` of its own; keyed by the module, the inner
/// evaluation's first push reset the outer's ticks and its last pop removed the outer's state.
// PORT: no Java counterpart (Java keeps the state in the StarlarkThread object).
fn evaluation_key(eval: &starlark::eval::Evaluator<'_, '_, '_>) -> usize {
    eval as *const starlark::eval::Evaluator<'_, '_, '_> as *const () as usize
}

thread_local! {
    /// The profiled evaluations running on this thread, by [`evaluation_key`].
    static EVALUATIONS: std::cell::RefCell<HashMap<usize, Arc<StarlarkThreadProfiling>>> =
        std::cell::RefCell::new(HashMap::new());
}

fn on_call_stack_event(
    event: starlark::eval::CallStackEvent,
    eval: &starlark::eval::Evaluator<'_, '_, '_>,
) {
    let active = ACTIVE.load(Ordering::Acquire);
    if !active && EVALUATIONS.with(|e| e.borrow().is_empty()) {
        return;
    }
    let key = evaluation_key(eval);
    // The top-level frame's identity (Java: the file's toplevel function) comes from the module.
    let module = eval.module() as *const starlark::environment::Module as usize;
    let entries = eval.java_call_stack();
    // The bottom entry (`None`) is the file's top level (Java's `<toplevel>` frame) when the
    // evaluation executes a file, and no Java frame when Rust calls a function (Java's
    // `Starlark.call` pushes only the callee). The top level stands at a call of its file
    // whenever the stack has another entry, or a call is being pushed; a call from Rust has no
    // location.
    let skip = usize::from(entries.first().is_some_and(|e| e.location.is_none()));
    let java_len = entries.len() - skip;
    let state = EVALUATIONS.with(|e| e.borrow().get(&key).cloned());
    let state = match state {
        Some(state) => state,
        None if active && event == starlark::eval::CallStackEvent::BeforePush => {
            let state = Arc::new(StarlarkThreadProfiling::new());
            EVALUATIONS.with(|e| e.borrow_mut().insert(key, state.clone()));
            state
        }
        None => return,
    };
    let frames = || java_frames(&entries, skip, module);
    match event {
        starlark::eval::CallStackEvent::BeforePush => state.before_push(java_len == 0, frames),
        starlark::eval::CallStackEvent::BeforePop => {
            if java_len > 0 {
                state.before_pop(java_len == 1, frames);
            }
            if entries.len() == 1 {
                // The evaluation's last pop. PORT: a file whose top level made no call has no
                // location to tell it from a call from Rust; its own ticks (Java: one last event
                // with the `<toplevel>` frame) are dropped, and its thread association is
                // restored here.
                if java_len == 0 {
                    state.abandon();
                }
                EVALUATIONS.with(|e| e.borrow_mut().remove(&key));
            }
        }
    }
}

/// Java's `callstack` (bottom first) from starlark-rust's entries; `module` (the evaluator's
/// module's address) gives the top-level function's identity.
fn java_frames(
    entries: &[starlark::eval::JavaFrame],
    skip: usize,
    module: usize,
) -> Vec<ProfileFrame> {
    let line_of = |span: &starlark::codemap::FileSpan| span.resolve_span().begin.line as i32 + 1;
    (skip..entries.len())
        .map(|i| {
            let function = &entries[i].function;
            let (identity, name, file, function_line) = if i == 0 {
                // The file's top level: `<toplevel>`, at the file's start (1:1), named after the
                // file by the writer.
                let file = entries[0]
                    .location
                    .as_ref()
                    .map(|l| l.filename().to_owned())
                    .unwrap_or_default();
                (identity_hash_code_of_address(module), file.clone(), file, 1)
            } else {
                let (file, line) = match starlark::eval::DefModule::callable_location(*function) {
                    Some(span) => (span.filename().to_owned(), line_of(&span)),
                    // Location.BUILTIN: "<builtin>", line 0.
                    None => ("<builtin>".to_owned(), 0),
                };
                (
                    callable_identity_hash_code(*function),
                    function.callable_name(),
                    file,
                    line,
                )
            };
            // fr.getLocation(): the `(` of the frame's current call, else (before its first
            // call) the callable's own location.
            let line = match &entries[i].location {
                Some(span) => line_of(span),
                None => function_line,
            };
            ProfileFrame {
                function_identity: identity,
                function_name: name,
                function_file: file,
                function_line,
                line,
            }
        })
        .collect()
}

/// `System.identityHashCode` stand-in: an address-derived 31-bit number (root's ruling of
/// 2026-12-03: accepted where two oracle runs differ), the formula of
/// `blaze_util::java_class::identity_hash_code_of_address`.
fn identity_hash_code_of_address(address: usize) -> i32 {
    blaze_util::java_class::identity_hash_code_of_address(address)
}

/// `System.identityHashCode(fn)`: a 31-bit hash (SipHash with fixed keys) standing for the
/// callable's identity.
///
/// PORT: a `def` is identified by its declaration (file and span), a native callable by its
/// value. starlark-rust gives a `def` a new value when its module is frozen, so the function a
/// file calls while it executes and the one a later file loads (`main()` in the .bzl and in the
/// BUILD file) are two values; in Java they are one `StarlarkFunction`, one pprof Function.
/// Closures made by one nested `def` share its declaration: one Function, where Java has one per
/// closure object.
fn callable_identity_hash_code(function: starlark::values::Value) -> i32 {
    use std::hash::{Hash, Hasher};
    #[allow(deprecated)]
    let mut hasher = std::hash::SipHasher::new();
    match starlark::eval::DefModule::declaration_span(function) {
        Some(span) => {
            span.filename().hash(&mut hasher);
            span.span.begin().get().hash(&mut hasher);
            span.span.end().get().hash(&mut hasher);
        }
        None => function.identity().hash(&mut hasher),
    }
    (hasher.finish() as u32 & 0x7fff_ffff) as i32
}

// ---- The native timer (cpu_profiler_posix.cc) ----

/// The write end of the profile event pipe.
// Java: net/starlark/java/eval/cpu_profiler_posix.cc cpu_profiler::fd
static PIPE_WRITE_FD: AtomicI32 = AtomicI32::new(0);

// Java: net/starlark/java/eval/cpu_profiler_posix.cc cpu_profiler::gettid
fn gettid() -> i32 {
    // SAFETY: gettid has no preconditions and is async-signal-safe.
    unsafe { libc::syscall(libc::SYS_gettid) as i32 }
}

/// Writes `msg` to standard error with `write(2)` (async-signal-safe).
fn write_stderr(msg: &[u8]) {
    // SAFETY: writes a valid buffer to fd 2.
    unsafe {
        libc::write(2, msg.as_ptr().cast(), msg.len());
    }
}

// Java: net/starlark/java/eval/cpu_profiler_posix.cc cpu_profiler::onsigprof
extern "C" fn onsigprof(_sig: libc::c_int) {
    // SAFETY: errno is thread-local; saving and restoring it is what the C handler does.
    let errno = unsafe { libc::__errno_location() };
    let old_errno = unsafe { *errno };
    let fd = PIPE_WRITE_FD.load(Ordering::SeqCst);
    if fd == 0 {
        write_stderr(b"startTimer called before createPipe\n");
        // SAFETY: abort ends the process.
        unsafe { libc::abort() };
    }

    // Send an event containing the int32be-encoded OS thread ID.
    let tid_be = (gettid() as u32).to_be_bytes();
    // SAFETY: writes four valid bytes to the pipe.
    let r = unsafe { libc::write(fd, tid_be.as_ptr().cast(), tid_be.len()) };
    if r < 0 {
        // SAFETY: errno pointer of this thread.
        let e = unsafe { *errno };
        if e == libc::EAGAIN || e == libc::EWOULDBLOCK {
            // The router thread cannot keep up. Rather than block in write(2), print an error
            // and discard the event.
            write_stderr(
                b"Starlark profile event router thread cannot keep up; discarding events\n",
            );
        } else {
            // strerror of the errors write returns is a constant string.
            let mut buf = [0u8; 1024];
            let mut len = 0;
            for part in [b"write: ".as_slice()] {
                buf[len..len + part.len()].copy_from_slice(part);
                len += part.len();
            }
            // SAFETY: strerror returns a valid C string for any errno.
            let message = unsafe { std::ffi::CStr::from_ptr(libc::strerror(e)) }.to_bytes();
            let n = message.len().min(buf.len() - len - 1);
            buf[len..len + n].copy_from_slice(&message[..n]);
            len += n;
            buf[len] = b'\n';
            len += 1;
            write_stderr(&buf[..len]);
            // SAFETY: abort ends the process.
            unsafe { libc::abort() };
        }
    }
    // SAFETY: restores this thread's errno.
    unsafe { *errno = old_errno };
}

/// Creates the event pipe; returns its read end.
// Java: net/starlark/java/eval/cpu_profiler_posix.cc Java_net_starlark_java_eval_CpuProfiler_createPipe
fn create_pipe() -> std::fs::File {
    let mut pipefds = [0 as libc::c_int; 2];
    // SAFETY: pipefds is a valid array of two ints.
    if unsafe { libc::pipe(pipefds.as_mut_ptr()) } < 0 {
        eprintln!("pipe: {}", io::Error::last_os_error());
        std::process::abort();
    }
    let fd = pipefds[1];
    // Make the write end non-blocking so that the signal handler can detect overflow (rather
    // than deadlock).
    // SAFETY: fcntl on a descriptor this function owns.
    unsafe {
        libc::fcntl(
            fd,
            libc::F_SETFL,
            libc::fcntl(fd, libc::F_GETFL) | libc::O_NONBLOCK,
        );
    }
    PIPE_WRITE_FD.store(fd, Ordering::SeqCst);
    // SAFETY: the read end is a new descriptor owned by the returned File.
    unsafe { std::fs::File::from_raw_fd(pipefds[0]) }
}

/// Installs the `SIGPROF` handler and arms the CPU interval timer; false if another handler is
/// installed (it is restored).
// Java: net/starlark/java/eval/cpu_profiler_posix.cc Java_net_starlark_java_eval_CpuProfiler_startTimer
fn start_timer(period_micros: i64) -> bool {
    // SAFETY: zeroed sigaction values are valid; the handler is async-signal-safe.
    unsafe {
        let mut oldact: libc::sigaction = std::mem::zeroed();
        let mut act: libc::sigaction = std::mem::zeroed();
        act.sa_sigaction = onsigprof as *const () as libc::sighandler_t;
        act.sa_flags = libc::SA_RESTART; // the JVM doesn't expect EINTR
        if libc::sigaction(libc::SIGPROF, &act, &mut oldact) < 0 {
            eprintln!("sigaction: {}", io::Error::last_os_error());
            std::process::abort();
        }

        // Is a handler already in effect? (sa_sigaction holds both forms.)
        let prev = oldact.sa_sigaction;
        if prev != libc::SIG_DFL && prev != libc::SIG_IGN {
            // Someone else is profiling this process. Restore their handler and fail.
            libc::sigaction(libc::SIGPROF, &oldact, std::ptr::null_mut());
            return false;
        }

        // Start the CPU interval timer.
        let period = libc::timeval {
            tv_sec: 0,
            tv_usec: period_micros as libc::suseconds_t,
        };
        let timer = libc::itimerval {
            it_interval: period,
            it_value: period,
        };
        if libc::setitimer(libc::ITIMER_PROF, &timer, std::ptr::null_mut()) < 0 {
            eprintln!("setitimer: {}", io::Error::last_os_error());
            std::process::abort();
        }
    }
    true
}

/// Disarms the timer and ignores `SIGPROF`.
// Java: net/starlark/java/eval/cpu_profiler_posix.cc Java_net_starlark_java_eval_CpuProfiler_stopTimer
fn stop_timer() {
    // SAFETY: a zeroed itimerval disarms the timer.
    unsafe {
        let timer: libc::itimerval = std::mem::zeroed();
        if libc::setitimer(libc::ITIMER_PROF, &timer, std::ptr::null_mut()) < 0 {
            eprintln!("setitimer: {}", io::Error::last_os_error());
            std::process::abort();
        }
        // Uninstall signal handler.
        libc::signal(libc::SIGPROF, libc::SIG_IGN);
    }
}

/// Starts the router thread once per process.
// Java: net/starlark/java/eval/CpuProfiler.java:162 CpuProfiler.startRouter
fn start_router() {
    static ROUTER: OnceLock<()> = OnceLock::new();
    ROUTER.get_or_init(|| {
        let pipe = create_pipe();
        std::thread::Builder::new()
            .name("SIGPROF router".to_owned())
            .spawn(move || router(pipe))
            .unwrap_or_else(|e| panic!("OutOfMemoryError: unable to create native thread: {e}"));
    });
}

// Java: net/starlark/java/eval/CpuProfiler.java:174 CpuProfiler.router
fn router(mut pipe: std::fs::File) {
    let mut buf = [0u8; 4];
    loop {
        // FileInputStream.read(buf): one read(2) of up to four bytes.
        let n = loop {
            match pipe.read(&mut buf) {
                Ok(n) => break n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                // `new IllegalStateException("unexpected I/O error", ex)`: the message is the
                // text alone (CpuProfiler.java:212). PORT: the IOException is the Java
                // exception's cause; a panic payload carries no cause, so it is not printed.
                Err(_) => panic!("java.lang.IllegalStateException: unexpected I/O error"),
            }
        };
        if n == 0 {
            panic!("java.lang.IllegalStateException: pipe closed");
        }
        if n != 4 {
            panic!("java.lang.IllegalStateException: short read");
        }
        let tid = i32::from_be_bytes(buf);
        let thread = threads()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&tid)
            .cloned();
        if let Some(thread) = thread {
            thread.fetch_add(1, Ordering::SeqCst);
        }
    }
}

// ---- PprofWriter ----

// Field numbers from pprof.proto.
const PROFILE_SAMPLE_TYPE: u32 = 1; // repeated ValueType
const PROFILE_SAMPLE: u32 = 2; // repeated Sample
const PROFILE_LOCATION: u32 = 4; // repeated Location
const PROFILE_FUNCTION: u32 = 5; // repeated Function
const PROFILE_STRING_TABLE: u32 = 6; // repeated string
const PROFILE_TIME_NANOS: u32 = 9; // int64
const PROFILE_DURATION_NANOS: u32 = 10; // int64
const PROFILE_PERIOD_TYPE: u32 = 11; // ValueType
const PROFILE_PERIOD: u32 = 12; // int64
const VALUETYPE_TYPE: u32 = 1; // int64
const VALUETYPE_UNIT: u32 = 2; // int64
const SAMPLE_LOCATION_ID: u32 = 1; // repeated uint64
const SAMPLE_VALUE: u32 = 2; // repeated int64
const LOCATION_ID: u32 = 1; // uint64
const LOCATION_ADDRESS: u32 = 3; // uint64
const LOCATION_LINE: u32 = 4; // repeated Line
const LINE_FUNCTION_ID: u32 = 1; // uint64
const LINE_LINE: u32 = 2; // int64
const FUNCTION_ID: u32 = 1; // uint64
const FUNCTION_NAME: u32 = 2; // int64
const FUNCTION_SYSTEM_NAME: u32 = 3; // int64
const FUNCTION_FILENAME: u32 = 4; // int64
const FUNCTION_START_LINE: u32 = 5; // int64

/// Writes a pprof profile (gzipped protocol buffer) incrementally.
// Java: net/starlark/java/eval/CpuProfiler.java:225 CpuProfiler.PprofWriter
struct PprofWriter {
    period: Duration,
    start_nano: Instant,
    gz: Option<flate2::write::GzEncoder<Box<dyn Write + Send>>>,
    /// The first write error, if any; reported during stop().
    error: Option<io::Error>,
    string_ids: HashMap<String, i64>,
    /// Key is "address" of function.
    function_ids: HashMap<i64, i64>,
    /// Key is "address" of PC location.
    location_ids: HashMap<i64, i64>,
}

impl PprofWriter {
    // Java: net/starlark/java/eval/CpuProfiler.java:233 CpuProfiler.PprofWriter.<init>
    fn new(out: Box<dyn Write + Send>, period: Duration) -> PprofWriter {
        let mut w = PprofWriter {
            period,
            start_nano: Instant::now(),
            // new GZIPOutputStream(out): Java's header (no name, mtime 0, OS 255 "unknown")
            // and Deflater.DEFAULT_COMPRESSION.
            gz: Some(
                flate2::GzBuilder::new()
                    .mtime(0)
                    .operating_system(255)
                    .write(out, flate2::Compression::default()),
            ),
            error: None,
            string_ids: HashMap::new(),
            function_ids: HashMap::new(),
            location_ids: HashMap::new(),
        };
        let header = (|| -> io::Result<()> {
            w.get_string_id("")?; // entry 0 is always ""

            // dimension and unit
            let mut unit = Vec::new();
            write_long(&mut unit, VALUETYPE_TYPE, w.get_string_id("CPU")?)?;
            write_long(&mut unit, VALUETYPE_UNIT, w.get_string_id("microseconds")?)?;

            // informational fields of Profile
            let gz = w.gz();
            write_byte_array(gz, PROFILE_SAMPLE_TYPE, &unit)?;
            write_long(gz, PROFILE_PERIOD, period.as_nanos() as i64 / 1000)?;
            write_byte_array(gz, PROFILE_PERIOD_TYPE, &unit)?;
            // start time (now)
            let now_millis = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            write_long(w.gz(), PROFILE_TIME_NANOS, now_millis * 1_000_000)
        })();
        if let Err(e) = header {
            w.error = Some(e);
        }
        w
    }

    fn gz(&mut self) -> &mut flate2::write::GzEncoder<Box<dyn Write + Send>> {
        self.gz.as_mut().expect("open until writeEnd")
    }

    // Java: net/starlark/java/eval/CpuProfiler.java:256 CpuProfiler.PprofWriter.writeEvent
    fn write_event(&mut self, ticks: i32, stack: &[ProfileFrame]) {
        if self.error.is_none() {
            let result = (|| -> io::Result<()> {
                let mut sample = Vec::new();
                write_long(
                    &mut sample,
                    SAMPLE_VALUE,
                    ticks as i64 * self.period.as_nanos() as i64 / 1000,
                )?;
                for fr in stack.iter().rev() {
                    let id = self.get_location_id(fr)?;
                    write_long(&mut sample, SAMPLE_LOCATION_ID, id)?;
                }
                write_byte_array(self.gz(), PROFILE_SAMPLE, &sample)
            })();
            if let Err(e) = result {
                self.error = Some(e);
            }
        }
    }

    // Java: net/starlark/java/eval/CpuProfiler.java:272 CpuProfiler.PprofWriter.writeEnd
    fn write_end(&mut self) -> io::Result<()> {
        let end_nano = Instant::now();
        let duration = end_nano.duration_since(self.start_nano).as_nanos() as i64;
        let written = write_long(self.gz(), PROFILE_DURATION_NANOS, duration);
        let earlier = self.error.take();
        // finally { gz.close() }
        let closed = self
            .gz
            .take()
            .expect("writeEnd once")
            .finish()
            .and_then(|mut out| out.flush());
        written?;
        if let Some(e) = earlier {
            return Err(e); // retained from an earlier error
        }
        closed
    }

    // Java: net/starlark/java/eval/CpuProfiler.java:384 CpuProfiler.PprofWriter.getStringID
    fn get_string_id(&mut self, s: &str) -> io::Result<i64> {
        if let Some(i) = self.string_ids.get(s) {
            return Ok(*i);
        }
        let i = self.string_ids.len() as i64;
        self.string_ids.insert(s.to_owned(), i);
        write_string(self.gz(), PROFILE_STRING_TABLE, s)?;
        Ok(i)
    }

    // Java: net/starlark/java/eval/CpuProfiler.java:396 CpuProfiler.PprofWriter.getFunctionID
    fn get_function_id(&mut self, fr: &ProfileFrame, addr: i64) -> io::Result<i64> {
        if let Some(id) = self.function_ids.get(&addr) {
            return Ok(*id);
        }
        let id = addr;

        let filename = fr.function_file.as_str(); // TODO(adonovan): make WORKSPACE-relative
        let name = fr.function_name.as_str();
        let name_id = self.get_string_id(name)?;

        let mut fun = Vec::new();
        write_long(&mut fun, FUNCTION_ID, id)?;
        write_long(&mut fun, FUNCTION_NAME, name_id)?;
        write_long(&mut fun, FUNCTION_SYSTEM_NAME, name_id)?;
        let filename_id = self.get_string_id(filename)?;
        write_long(&mut fun, FUNCTION_FILENAME, filename_id)?;
        write_long(&mut fun, FUNCTION_START_LINE, fr.function_line as i64)?;
        write_byte_array(self.gz(), PROFILE_FUNCTION, &fun)?;
        self.function_ids.insert(addr, id);
        Ok(id)
    }

    // Java: net/starlark/java/eval/CpuProfiler.java:436 CpuProfiler.PprofWriter.getLocationID
    fn get_location_id(&mut self, fr: &ProfileFrame) -> io::Result<i64> {
        let fn_addr = fr.function_identity; // very imperfect
        let pc_addr = fn_addr as i64;

        if let Some(id) = self.location_ids.get(&pc_addr) {
            return Ok(*id);
        }
        let id = pc_addr;

        let mut line = Vec::new();
        let function_id = self.get_function_id(fr, fn_addr as i64)?;
        write_long(&mut line, LINE_FUNCTION_ID, function_id)?;
        write_long(&mut line, LINE_LINE, fr.line as i64)?;

        let mut loc = Vec::new();
        write_long(&mut loc, LOCATION_ID, id)?;
        write_long(&mut loc, LOCATION_ADDRESS, pc_addr)?;
        write_byte_array(&mut loc, LOCATION_LINE, &line)?;
        write_byte_array(self.gz(), PROFILE_LOCATION, &loc)?;
        self.location_ids.insert(pc_addr, id);
        Ok(id)
    }
}

// Java: net/starlark/java/eval/CpuProfiler.java:286 CpuProfiler.PprofWriter.writeLong
fn write_long(out: &mut dyn Write, field_number: u32, x: i64) -> io::Result<()> {
    write_varint(out, ((field_number << 3) | 0) as i64)?; // wire type 0 = varint
    write_varint(out, x)
}

// Java: net/starlark/java/eval/CpuProfiler.java:291 CpuProfiler.PprofWriter.writeString
fn write_string(out: &mut dyn Write, field_number: u32, x: &str) -> io::Result<()> {
    write_byte_array(out, field_number, x.as_bytes())
}

// Java: net/starlark/java/eval/CpuProfiler.java:296 CpuProfiler.PprofWriter.writeByteArray
fn write_byte_array(out: &mut dyn Write, field_number: u32, x: &[u8]) -> io::Result<()> {
    write_varint(out, ((field_number << 3) | 2) as i64)?; // wire type 2 = length-delimited
    write_varint(out, x.len() as i64)?;
    out.write_all(x)
}

// Java: net/starlark/java/eval/CpuProfiler.java:303 CpuProfiler.PprofWriter.writeVarint
fn write_varint(out: &mut dyn Write, value: i64) -> io::Result<()> {
    let mut value = value as u64;
    while value & !0x7f != 0 {
        out.write_all(&[((value & 0x7f) | 0x80) as u8])?;
        value >>= 7;
    }
    out.write_all(&[value as u8])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One profile at a time in this process: the tests that start one hold this lock.
    static PROFILE: Mutex<()> = Mutex::new(());

    /// A writer whose bytes the test reads back after `write_end`.
    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn gunzip(bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(bytes)
            .read_to_end(&mut out)
            .unwrap();
        out
    }

    /// The fields of a protobuf message: (field number, varint value or bytes).
    fn fields(mut b: &[u8]) -> Vec<(u32, Result<u64, Vec<u8>>)> {
        fn varint(b: &mut &[u8]) -> u64 {
            let mut v = 0u64;
            let mut shift = 0;
            loop {
                let byte = b[0];
                *b = &b[1..];
                v |= ((byte & 0x7f) as u64) << shift;
                if byte & 0x80 == 0 {
                    return v;
                }
                shift += 7;
            }
        }
        let mut out = Vec::new();
        while !b.is_empty() {
            let key = varint(&mut b);
            let (field, wire) = ((key >> 3) as u32, key & 7);
            if wire == 0 {
                out.push((field, Ok(varint(&mut b))));
            } else {
                assert_eq!(wire, 2);
                let len = varint(&mut b) as usize;
                out.push((field, Err(b[..len].to_vec())));
                b = &b[len..];
            }
        }
        out
    }

    fn frame(identity: i32, name: &str, file: &str, fn_line: i32, line: i32) -> ProfileFrame {
        ProfileFrame {
            function_identity: identity,
            function_name: name.to_owned(),
            function_file: file.to_owned(),
            function_line: fn_line,
            line,
        }
    }

    /// The profile's structure as Java writes it: string 0 empty, sample type and period type
    /// (CPU, microseconds), the period in microseconds, one Function and one Location per
    /// callable (keyed by identity), samples leaf first with value ticks * period.
    #[test]
    fn pprof_structure_matches_java() {
        let shared = Shared::default();
        let mut w = PprofWriter::new(Box::new(shared.clone()), Duration::from_millis(10));
        let top = frame(11, "test/BUILD", "test/BUILD", 1, 2);
        let main = frame(22, "main", "test/inc.bzl", 6, 7);
        let sorted = frame(33, "sorted", "<builtin>", 0, 0);
        w.write_event(3, &[top.clone(), main.clone(), sorted.clone()]);
        w.write_event(1, &[top.clone(), main.clone()]);
        w.write_end().unwrap();
        let profile = fields(&gunzip(&shared.0.lock().unwrap()));

        let strings: Vec<String> = profile
            .iter()
            .filter(|(f, _)| *f == PROFILE_STRING_TABLE)
            .map(|(_, v)| String::from_utf8(v.clone().unwrap_err()).unwrap())
            .collect();
        assert_eq!(
            strings,
            [
                "",
                "CPU",
                "microseconds",
                "sorted",
                "<builtin>",
                "main",
                "test/inc.bzl",
                "test/BUILD"
            ]
        );
        let unit = vec![(1, Ok(1)), (2, Ok(2))];
        let get = |n: u32| -> Vec<&Result<u64, Vec<u8>>> {
            profile
                .iter()
                .filter(|(f, _)| *f == n)
                .map(|(_, v)| v)
                .collect()
        };
        assert_eq!(
            fields(get(PROFILE_SAMPLE_TYPE)[0].as_ref().unwrap_err()),
            unit
        );
        assert_eq!(
            fields(get(PROFILE_PERIOD_TYPE)[0].as_ref().unwrap_err()),
            unit
        );
        assert_eq!(get(PROFILE_PERIOD), [&Ok(10_000)]);
        assert_eq!(get(PROFILE_TIME_NANOS).len(), 1);
        assert_eq!(get(PROFILE_DURATION_NANOS).len(), 1);

        let samples: Vec<_> = get(PROFILE_SAMPLE)
            .iter()
            .map(|s| fields(s.as_ref().unwrap_err()))
            .collect();
        assert_eq!(
            samples,
            [
                vec![(2, Ok(30_000)), (1, Ok(33)), (1, Ok(22)), (1, Ok(11))],
                vec![(2, Ok(10_000)), (1, Ok(22)), (1, Ok(11))],
            ]
        );
        let functions: Vec<_> = get(PROFILE_FUNCTION)
            .iter()
            .map(|s| fields(s.as_ref().unwrap_err()))
            .collect();
        assert_eq!(
            functions[0],
            vec![(1, Ok(33)), (2, Ok(3)), (3, Ok(3)), (4, Ok(4)), (5, Ok(0))]
        );
        assert_eq!(functions.len(), 3);
        let locations: Vec<_> = get(PROFILE_LOCATION)
            .iter()
            .map(|s| fields(s.as_ref().unwrap_err()))
            .collect();
        assert_eq!(
            locations[1],
            vec![(1, Ok(22)), (3, Ok(22)), (4, Err(vec![0x08, 22, 0x10, 7]))]
        );
        assert_eq!(locations.len(), 3);
    }

    /// loading_phase_test.sh `test_starlark_cpu_profile`: a profile of code that loops over
    /// `sorted(range(10000))` names the builtin `sorted` (its ticks are recorded at its pop, with
    /// it on the stack), and its samples' stacks end at the file's top level.
    #[test]
    fn profile_of_a_starlark_loop_names_the_builtin() {
        use starlark::environment::{Globals, Module};
        use starlark::eval::Evaluator;
        use starlark::syntax::{AstModule, Dialect};

        let _profile = PROFILE.lock().unwrap_or_else(|e| e.into_inner());

        let shared = Shared::default();
        assert_eq!(
            start(Box::new(shared.clone()), Duration::from_millis(10)),
            Ok(true)
        );
        let source = "def foo():\n    list(range(10000))\n    sorted(range(10000))\n\n\
                      def main():\n    for x in range(2000):\n        foo()\n\nmain()\n";
        let ast = AstModule::parse("test/BUILD", source.to_owned(), &Dialect::Standard).unwrap();
        let globals = Globals::standard();
        Module::with_temp_heap(|module| {
            let mut eval = Evaluator::new(&module);
            install_hook(&mut eval);
            eval.eval_module(ast, &globals).unwrap();
        });
        stop().unwrap();

        let profile = fields(&gunzip(&shared.0.lock().unwrap()));
        let strings: Vec<String> = profile
            .iter()
            .filter(|(f, _)| *f == PROFILE_STRING_TABLE)
            .map(|(_, v)| String::from_utf8(v.clone().unwrap_err()).unwrap())
            .collect();
        assert!(strings.contains(&"sorted".to_owned()), "{strings:?}");
        assert!(strings.contains(&"test/BUILD".to_owned()), "{strings:?}");
        assert!(strings.contains(&"main".to_owned()), "{strings:?}");
        // The period is 10 ms in microseconds; every sample value is a multiple of it.
        for (_, sample) in profile.iter().filter(|(f, _)| *f == PROFILE_SAMPLE) {
            let sample = fields(sample.as_ref().unwrap_err());
            let (_, value) = sample.iter().find(|(f, _)| *f == SAMPLE_VALUE).unwrap();
            assert_eq!(value.as_ref().unwrap() % 10_000, 0);
        }
    }

    use starlark::environment::GlobalsBuilder;
    use starlark::eval::Evaluator;
    use starlark::starlark_module;
    use starlark::values::Value;
    use starlark::values::none::NoneType;

    #[starlark_module]
    fn nested_evaluation_globals(builder: &mut GlobalsBuilder) {
        /// Runs `f` on a second evaluator over the calling evaluator's module (as
        /// `crate::eval::call_live` does) and checks the caller's profile state around it.
        fn run_inner<'v>(
            f: Value<'v>,
            eval: &mut Evaluator<'v, '_, '_>,
        ) -> anyhow::Result<NoneType> {
            let key = evaluation_key(eval);
            let outer = EVALUATIONS
                .with(|e| e.borrow().get(&key).cloned())
                .expect("the outer evaluation has profile state");
            outer.cpu_ticks.store(12345, Ordering::SeqCst);
            {
                let mut inner = Evaluator::new(eval.module());
                install_hook(&mut inner);
                inner
                    .eval_function(f, &[], &[])
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
            }
            let after = EVALUATIONS
                .with(|e| e.borrow().get(&key).cloned())
                .expect("the outer evaluation's state survives the inner one");
            assert!(Arc::ptr_eq(&outer, &after), "the outer state was replaced");
            // A SIGPROF between the inner evaluation's pushes may add to the outer's counter;
            // the inner evaluation must not reset it.
            assert!(outer.cpu_ticks.load(Ordering::SeqCst) >= 12345);
            assert!(outer.profiler.lock().unwrap().is_some());
            Ok(NoneType)
        }
    }

    // PORT: no Java counterpart (Java's transient StarlarkThread of a computed default has its
    // own profiler state; here a second evaluator over the same module must have its own too).
    #[test]
    fn inner_evaluation_on_the_same_module_keeps_the_outer_state() {
        use starlark::environment::Module;
        use starlark::syntax::{AstModule, Dialect};

        let _profile = PROFILE.lock().unwrap_or_else(|e| e.into_inner());
        let shared = Shared::default();
        assert_eq!(
            start(Box::new(shared.clone()), Duration::from_millis(10)),
            Ok(true)
        );
        let source = "def g():\n    return len(sorted(range(1000)))\n\n\
                      def main():\n    run_inner(g)\n    run_inner(g)\n\nmain()\n";
        let ast = AstModule::parse("test/BUILD", source.to_owned(), &Dialect::Standard).unwrap();
        let globals = GlobalsBuilder::standard()
            .with(nested_evaluation_globals)
            .build();
        let result = Module::with_temp_heap(|module| {
            let mut eval = Evaluator::new(&module);
            install_hook(&mut eval);
            eval.eval_module(ast, &globals).map(|_| ())
        });
        stop().unwrap();
        result.unwrap();
    }

    /// Starts a profile, evaluates `source` as a file with the hook installed, stops the
    /// profile, and returns the evaluation's error (if any) and the number of evaluations whose
    /// state is still in the thread's map.
    fn entries_left_after_module(source: &str) -> (Option<String>, usize) {
        use starlark::environment::Module;
        use starlark::syntax::{AstModule, Dialect};

        let _profile = PROFILE.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(
            start(Box::new(Shared::default()), Duration::from_millis(10)),
            Ok(true)
        );
        let ast = AstModule::parse("test/BUILD", source.to_owned(), &Dialect::Standard).unwrap();
        let globals = GlobalsBuilder::standard()
            .with(nested_evaluation_globals)
            .build();
        let error = Module::with_temp_heap(|module| {
            let mut eval = Evaluator::new(&module);
            install_hook(&mut eval);
            eval.eval_module(ast, &globals).err().map(|e| e.to_string())
        });
        stop().unwrap();
        (error, EVALUATIONS.with(|e| e.borrow().len()))
    }

    // PORT: no Java counterpart (Java's state lives in the StarlarkThread and ends at its last
    // pop, StarlarkThread.java:309-321; here the map entry must end with the evaluation).
    #[test]
    fn module_evaluation_leaves_no_state() {
        assert_eq!(entries_left_after_module("x = 1\n"), (None, 0));
        assert_eq!(
            entries_left_after_module("def f():\n    return 1\n\nf()\n"),
            (None, 0)
        );
        assert_eq!(entries_left_after_module("len([1])\n"), (None, 0));
        assert_eq!(
            entries_left_after_module(
                "def g():\n    return len(sorted(range(1000)))\n\n\
                 def main():\n    run_inner(g)\n\nmain()\n"
            ),
            (None, 0)
        );
    }

    // PORT: no Java counterpart (the top level's pop also when it fails: Java's `fastcall` pops
    // in a `finally`, Starlark.java:820).
    #[test]
    fn failing_module_evaluation_leaves_no_state() {
        let (error, left) = entries_left_after_module("def f():\n    return 1 // 0\n\nf()\n");
        assert!(error.is_some_and(|e| e.contains("zero")));
        assert_eq!(left, 0);
    }

    #[test]
    fn write_varint_is_unsigned_leb128_of_the_long() {
        let mut out = Vec::new();
        write_varint(&mut out, 300).unwrap();
        assert_eq!(out, [0xac, 0x02]);
        let mut out = Vec::new();
        write_varint(&mut out, -1).unwrap();
        assert_eq!(out.len(), 10);
    }
}
