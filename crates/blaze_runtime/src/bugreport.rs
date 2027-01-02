//! Ports of `lib/bugreport` (`BugReport`, `Crash`, `CrashContext`) and
//! `lib/util/CrashFailureDetails`, for Rust panics.
//!
//! PORT: Java's crashes are uncaught `Throwable`s, Blaze's are panics. A process-wide panic hook
//! ([`install_panic_hook`], in place of Java's default uncaught exception handler) records each
//! panic's thread, location, message and backtrace instead of printing them. The catches at the
//! command boundary (`BlazeCommandDispatcher.execExclusively`'s `catch (Throwable)` and
//! `BlazeRuntime.main`) turn the panic that reached them into a [`Crash`], and
//! [`BugReport::handle_crash`] prints Bazel's message with the recorded panic where Java prints
//! the stack trace: `thread '<name>' panicked at <file>:<line>:<column>:`, the panic message
//! (for example `blaze: not ported yet: Class.method`), and the backtrace. The text of a stack
//! trace cannot match Java's.
//!
//! A panic is caught where it reaches a command boundary, and where it escapes the body of a
//! thread whose Java counterpart is a plain `Thread` (or a task `execute`d on an executor):
//! those bodies run through `blaze_util::uncaught_exception::run_catching` (the server's
//! `grpc-command-N`, `grpc-timeout-and-memory` and `interrupt-watcher-N` threads through
//! `blaze_server::uncaught_exception`; the UI's `cli-update-thread`, the profiler's writer, the
//! worker threads, the signal threads, ...), which hands it to the handler that `BlazeRuntime`
//! installs (Java's default uncaught exception handler): it halts with the crash
//! ([`BugReport::handle_crash`] with [`CrashContext::halt`]), in every mode. A thread whose Java
//! counterpart keeps the exception in a future is joined and its panic re-raised by whoever
//! waits for it.

use std::any::Any;
use std::backtrace::Backtrace;
use std::sync::{Arc, Once};

use blaze_events::{Event, EventHandler, OutErr};
use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
use parking_lot::{Mutex, ReentrantMutex};

use crate::exit_code::{DetailedExitCode, ExitCode};

/// One panic as the hook saw it.
pub struct PanicRecord {
    thread: String,
    location: String,
    message: String,
    backtrace: Backtrace,
}

impl PanicRecord {
    /// `thread '<name>' panicked at <location>:` and the message: the first lines of Rust's own
    /// panic report (what tools grep for), then the backtrace.
    ///
    /// A panic that ports a Java exception and names its class (`<package>.<Class>: <message>`,
    /// for example `net.starlark.java.eval.Starlark$InvalidStarlarkValueException: ...`) starts
    /// with that text, as Java's `Throwable.toString()` does, without the Rust header.
    fn stack_trace(&self) -> String {
        let backtrace = short_backtrace(&self.backtrace.to_string());
        if names_java_exception_class(&self.message) {
            return format!("{}\nstack backtrace:\n{}", self.message, backtrace);
        }
        format!(
            "thread '{}' panicked at {}:\n{}\nstack backtrace:\n{}",
            self.thread, self.location, self.message, backtrace
        )
    }
}

/// Whether `message` begins with a fully qualified Java exception class name and ": " (or is only
/// that name): `Throwable.toString()` of a ported exception.
fn names_java_exception_class(message: &str) -> bool {
    let first_line = message.lines().next().unwrap_or("");
    let class = first_line.split_once(": ").map_or(first_line, |(c, _)| c);
    let Some((package, simple)) = class.rsplit_once('.') else {
        return false;
    };
    !package.is_empty()
        && package.split('.').all(|p| {
            p.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
        && simple
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase())
        && simple
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

/// The prefix of a crash message that Skyframe made from a function's panic
/// (`AbstractParallelEvaluator.Evaluate.prepareCrashMessage`), which Java throws as a
/// `java.lang.RuntimeException` (its `toString()` prints the class first).
// Java: com/google/devtools/build/skyframe/AbstractParallelEvaluator.java:810 Evaluate.prepareCrashMessage
const SKYFRAME_CRASH_CONTEXT: &str = "Unrecoverable error while evaluating node ";

/// What stands between a throwable's text and its cause's in a crash message, as
/// `Throwable.printStackTrace` prints a cause: Skyframe wraps a function's panic so (blaze_skyframe
/// `wrap_crash`), and a ported exception with a cause panics with it.
const CAUSED_BY: &str = "\nCaused by: ";

/// The frames of `backtrace` (its `Display` text) from the panicking function to the thread's
/// entry, as Rust's own short backtrace: without the frames of the panic machinery and this hook
/// before it (`std::panicking`, `core::panicking`, `rust_begin_unwind`) and without the runtime's
/// frames after `__rust_begin_short_backtrace`.
fn short_backtrace(backtrace: &str) -> String {
    // A frame is a line "<spaces><n>: <symbol>" and the "at <file>" lines that follow it.
    let mut frames: Vec<String> = Vec::new();
    for line in backtrace.lines() {
        let trimmed = line.trim_start();
        let is_header = trimmed
            .split_once(": ")
            .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if is_header || frames.is_empty() {
            frames.push(line.to_owned());
        } else {
            let last = frames.last_mut().expect("not empty");
            last.push('\n');
            last.push_str(line);
        }
    }
    let symbol = |frame: &str| -> String {
        let header = frame.lines().next().unwrap_or("");
        header
            .trim_start()
            .split_once(": ")
            .map(|(_, s)| s.to_owned())
            .unwrap_or_default()
    };
    let machinery = |f: &String| {
        let s = symbol(f);
        // On aarch64 (and inherent impls in v0 mangling), `std::backtrace::Backtrace::create`
        // demangles as `<std::backtrace::Backtrace>::create`.
        let path = s.strip_prefix('<').unwrap_or(&s);
        s.contains("install_panic_hook")
            || s.contains("PanicHookInfo")
            || s.contains("__rust_end_short_backtrace")
            || s.contains("rust_begin_unwind")
            || path.starts_with("std::backtrace")
            || path.starts_with("std::sys::backtrace")
            || path.starts_with("core::panicking::")
            || path.starts_with("std::panicking::")
            || path.starts_with("core::option::expect_failed")
            || path.starts_with("core::result::unwrap_failed")
    };
    let start = frames
        .iter()
        .position(|f| !machinery(f))
        .unwrap_or(frames.len());
    let end = frames
        .iter()
        .position(|f| symbol(f).contains("__rust_begin_short_backtrace"))
        .unwrap_or(frames.len())
        .max(start);
    frames[start..end].join("\n")
}

/// The last panics recorded by the hook, oldest first.
static PANICS: Mutex<Vec<Arc<PanicRecord>>> = Mutex::new(Vec::new());
/// Caught panics (for example the ones `blaze_starlark` turns into evaluation errors) are
/// recorded too; only the last ones are kept.
const MAX_RECORDED_PANICS: usize = 64;

/// The text of a panic payload (`panic!` with a message gives a `&str` or a `String`; the
/// typed payload [`crate::project_options::StopRequestCheckStateCrash`] gives its message).
pub fn payload_message(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&'static str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else if payload.is::<crate::project_options::StopRequestCheckStateCrash>() {
        crate::project_options::StopRequestCheckStateCrash::MESSAGE.to_owned()
    } else {
        "Box<dyn Any>".to_owned()
    }
}

/// Installs the process-wide panic hook that records panics for [`Crash::from_panic`] (once per
/// process).
///
/// Java: `BlazeRuntime.setupUncaughtHandlerAtStartup` and, in `newRuntime`,
/// `Thread.setDefaultUncaughtExceptionHandler`. PORT: the hook only records; see the module
/// documentation.
// Java: com/google/devtools/build/lib/runtime/BlazeRuntime.java:1610 BlazeRuntime.setupUncaughtHandlerAtStartup
pub fn install_panic_hook() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        // In this crate's unit tests the default hook still prints, so that a failing test
        // shows its panic.
        #[cfg(test)]
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            #[cfg(test)]
            previous(info);
            let thread = std::thread::current();
            let record = PanicRecord {
                thread: thread.name().unwrap_or("<unnamed>").to_owned(),
                location: info
                    .location()
                    .map(|l| l.to_string())
                    .unwrap_or_else(|| "<unknown>".to_owned()),
                message: payload_message(info.payload()),
                backtrace: Backtrace::force_capture(),
            };
            let mut panics = PANICS.lock();
            if panics.len() >= MAX_RECORDED_PANICS {
                panics.remove(0);
            }
            panics.push(Arc::new(record));
        }));
    });
}

/// The recorded panic that `message` (the message of a caught payload) comes from: the newest
/// record with that message, or whose message ends `message` as its cause (Skyframe wraps a
/// function's panic as "<context>\nCaused by: <message>"). `None` when no record matches: no
/// other panic stands in for the crash's own.
fn find_record(message: &str) -> Option<Arc<PanicRecord>> {
    let panics = PANICS.lock();
    panics
        .iter()
        .rev()
        .find(|r| r.message == message || message.ends_with(&format!("\nCaused by: {}", r.message)))
        .cloned()
}

/// Encapsulates the panic and [`DetailedExitCode`] for a crash.
// Java: com/google/devtools/build/lib/bugreport/Crash.java:24 Crash
pub struct Crash {
    /// The message of the panic that reached the catch (Java: the throwable).
    message: String,
    record: Option<Arc<PanicRecord>>,
    detailed_exit_code: DetailedExitCode,
}

impl Crash {
    /// Creates a crash caused by the given panic payload.
    ///
    /// The exit code is generated by [`CrashFailureDetails::detailed_exit_code_for_throwable`].
    // Java: com/google/devtools/build/lib/bugreport/Crash.java:36 Crash.from
    pub fn from_panic(payload: &(dyn Any + Send)) -> Crash {
        Self::from_message(payload_message(payload))
    }

    /// [`Crash::from_panic`] for a payload already turned into its message (for example by
    /// `blaze_server::uncaught_exception`, whose handler gets the message).
    // Java: com/google/devtools/build/lib/bugreport/Crash.java:36 Crash.from
    pub fn from_message(message: String) -> Crash {
        let record = find_record(&message);
        let detailed_exit_code = CrashFailureDetails::detailed_exit_code_for_throwable(&message);
        Crash {
            message,
            record,
            detailed_exit_code,
        }
    }

    /// Creates a crash caused by the given panic message with the given [`DetailedExitCode`].
    // Java: com/google/devtools/build/lib/bugreport/Crash.java:44 Crash.from
    pub fn from_message_with_exit_code(
        message: String,
        detailed_exit_code: DetailedExitCode,
    ) -> Crash {
        let record = find_record(&message);
        Crash {
            message,
            record,
            detailed_exit_code,
        }
    }

    /// The message of the panic (Java: the throwable).
    // Java: com/google/devtools/build/lib/bugreport/Crash.java:56 Crash.getThrowable
    pub fn get_throwable(&self) -> &str {
        &self.message
    }

    // PORT: skipped, debug output only (no caller prints it): Crash.toString

    // Java: com/google/devtools/build/lib/bugreport/Crash.java:60 Crash.getDetailedExitCode
    pub fn get_detailed_exit_code(&self) -> &DetailedExitCode {
        &self.detailed_exit_code
    }

    /// `Throwables.getStackTraceAsString(throwable)`.
    ///
    /// PORT: the recorded panic (thread, location, message, backtrace) stands for the Java stack
    /// trace. When the caught message wraps the recorded one (`<context>\nCaused by:
    /// <message>`), the context comes first and the panic follows "Caused by: ", as Java prints
    /// a cause. With no matching record, the crash's own text is all there is to print.
    fn get_stack_trace_as_string(&self) -> String {
        let Some(record) = &self.record else {
            return self.message.clone();
        };
        if record.message == self.message {
            return record.stack_trace();
        }
        let context = self
            .message
            .strip_suffix(&format!("\nCaused by: {}", record.message))
            .unwrap_or(&self.message);
        // new RuntimeException(prepareCrashMessage(...), re): "java.lang.RuntimeException: <msg>".
        let class = if context.starts_with(SKYFRAME_CRASH_CONTEXT) {
            "java.lang.RuntimeException: "
        } else {
            ""
        };
        format!("{class}{context}\nCaused by: {}", record.stack_trace())
    }
}

/// Context describing when a [`Crash`] occurred and how it should be handled.
// Java: com/google/devtools/build/lib/bugreport/CrashContext.java:25 CrashContext
pub struct CrashContext {
    halt_jvm: bool,
    args: Vec<String>,
    extra_oom_info: String,
    event_handler: Arc<dyn EventHandler>,
    /// The Java class of `event_handler`, for [`CrashContext::java_to_string`].
    event_handler_class: &'static str,
    return_if_crash_in_progress: bool,
}

/// The server's `System.out` and `System.err` while the in-process server runs a command:
/// `jvm.out`, as the client sets them up for a server process (daemonize.cc:62 SetupStdio).
/// `None`: this process's own streams.
// PORT: in-process server only (one process is client and server; set by the client through
// `blaze_client::server::InProcessServer::set_crash_report`).
static IN_PROCESS_SERVER_STDIO: Mutex<Option<OutErr>> = Mutex::new(None);

/// What the in-process client does when a crash halts the server: it reports the end of the
/// server's stream (blaze.cc:2155-2158) and returns the exit code of the process.
// PORT: in-process server only (see IN_PROCESS_SERVER_STDIO).
static IN_PROCESS_ABRUPT_EXIT: Mutex<Option<Arc<dyn Fn() -> i32 + Send + Sync>>> = Mutex::new(None);

/// Sets (or, with `None`, clears) the in-process server's `System.out` and `System.err`: the
/// client's `jvm.out`.
// PORT: in-process server only (see IN_PROCESS_SERVER_STDIO).
pub fn set_in_process_server_stdio(stdio: Option<std::fs::File>) {
    *IN_PROCESS_SERVER_STDIO.lock() = stdio.map(|file| {
        let stream: Arc<dyn blaze_events::io::OutputStream> =
            Arc::new(blaze_events::io::WriteOutputStream::new(file));
        OutErr::create(stream.clone(), stream)
    });
}

/// Sets (or, with `None`, clears) what the in-process client does when a crash halts the server.
// PORT: in-process server only (see IN_PROCESS_ABRUPT_EXIT).
pub fn set_in_process_abrupt_exit(abrupt_exit: Option<Arc<dyn Fn() -> i32 + Send + Sync>>) {
    *IN_PROCESS_ABRUPT_EXIT.lock() = abrupt_exit;
}

/// The server's `System.out` and `System.err` as they were when it started: the in-process
/// server's `jvm.out` while it runs a command, this process's own streams otherwise.
// Java: com/google/devtools/build/lib/util/io/OutErr.java:32 OutErr.SYSTEM_OUT_ERR
fn server_system_out_err() -> OutErr {
    IN_PROCESS_SERVER_STDIO
        .lock()
        .clone()
        .unwrap_or_else(|| OutErr::system_out_err().clone())
}

/// The default event handler: `System.err.println(event.getKind() + ": " + event.getMessage())`.
// Java: com/google/devtools/build/lib/bugreport/CrashContext.java:65 CrashContext.eventHandler
struct SystemErrEventHandler;

impl EventHandler for SystemErrEventHandler {
    fn handle(&self, event: &Event) {
        server_system_out_err().print_err_ln(&format!(
            "{}: {}",
            event.get_kind(),
            event.get_message()
        ));
    }
}

impl CrashContext {
    fn new(halt_jvm: bool, return_if_crash_in_progress: bool) -> CrashContext {
        CrashContext {
            halt_jvm,
            args: Vec::new(),
            extra_oom_info: String::new(),
            event_handler: Arc::new(SystemErrEventHandler),
            event_handler_class: "com.google.devtools.build.lib.bugreport.CrashContext$$Lambda",
            return_if_crash_in_progress,
        }
    }

    /// Creates a [`CrashContext`] that halts the process when handling a crash.
    // Java: com/google/devtools/build/lib/bugreport/CrashContext.java:34 CrashContext.halt
    pub fn halt() -> CrashContext {
        CrashContext::new(true, false)
    }

    /// Creates a [`CrashContext`] that does not halt the process; the caller is responsible
    /// for terminating the server with an appropriate exit code.
    // Java: com/google/devtools/build/lib/bugreport/CrashContext.java:44 CrashContext.keepAlive
    pub fn keep_alive() -> CrashContext {
        CrashContext::new(false, false)
    }

    /// Halts if there is no other crash in progress, and returns otherwise.
    // Java: com/google/devtools/build/lib/bugreport/CrashContext.java:56 CrashContext.haltOrReturnIfCrashInProgress
    pub fn halt_or_return_if_crash_in_progress() -> CrashContext {
        CrashContext::new(true, true)
    }

    /// Sets the arguments to include with the bug report.
    // Java: com/google/devtools/build/lib/bugreport/CrashContext.java:76 CrashContext.withArgs
    // Java: com/google/devtools/build/lib/bugreport/CrashContext.java:83 CrashContext.withArgs
    pub fn with_args(mut self, args: &[String]) -> CrashContext {
        self.args = args.to_vec();
        self
    }

    /// Sets a custom additional message for an out-of-memory crash.
    // Java: com/google/devtools/build/lib/bugreport/CrashContext.java:100 CrashContext.withExtraOomInfo
    pub fn with_extra_oom_info(&mut self, extra_oom_info: String) -> &mut CrashContext {
        self.extra_oom_info = extra_oom_info;
        self
    }

    /// Sets the [`EventHandler`] notified about the `FATAL` crash event (default: stderr).
    // Java: com/google/devtools/build/lib/bugreport/CrashContext.java:123 CrashContext.reportingTo
    pub fn reporting_to(&mut self, event_handler: Arc<dyn EventHandler>) -> &mut CrashContext {
        self.event_handler = event_handler;
        // Its only caller, BlazeRuntime.fillInCrashContext, hands the command's Reporter.
        self.event_handler_class = "com.google.devtools.build.lib.events.Reporter";
        self
    }

    /// `toString()`: `MoreObjects.toStringHelper` of the fields. `sendBugReport` is always true
    /// (`withoutBugReport` is not ported).
    /// PORT: the event handler prints as its class name; Java's `Object.toString` adds the
    /// identity hash (text, for the end).
    // Java: com/google/devtools/build/lib/bugreport/CrashContext.java:158 CrashContext.toString
    pub fn java_to_string(&self) -> String {
        format!(
            "CrashContext{{haltJvm={}, args=[{}], sendBugReport=true, extraOomInfo={}, \
             eventHandler={}}}",
            self.halt_jvm,
            self.args.join(", "),
            self.extra_oom_info,
            self.event_handler_class
        )
    }

    // Java: com/google/devtools/build/lib/bugreport/CrashContext.java:132 CrashContext.getArgs
    pub fn get_args(&self) -> &[String] {
        &self.args
    }

    // Java: com/google/devtools/build/lib/bugreport/CrashContext.java:128 CrashContext.shouldHaltJvm
    pub fn should_halt_jvm(&self) -> bool {
        self.halt_jvm
    }

    // Java: com/google/devtools/build/lib/bugreport/CrashContext.java:140 CrashContext.getExtraOomInfo
    pub fn get_extra_oom_info(&self) -> &str {
        &self.extra_oom_info
    }

    // Java: com/google/devtools/build/lib/bugreport/CrashContext.java:149 CrashContext.getEventHandler
    pub fn get_event_handler(&self) -> &Arc<dyn EventHandler> {
        &self.event_handler
    }

    // Java: com/google/devtools/build/lib/bugreport/CrashContext.java:153 CrashContext.returnIfCrashInProgress
    pub fn return_if_crash_in_progress(&self) -> bool {
        self.return_if_crash_in_progress
    }

    // The bug report (sent only from a released Google-internal binary) and the JVM heap dump.
    // PORT: skipped, Google-internal bug reports: CrashContext.withoutBugReport, CrashContext.shouldSendBugReport
    // PORT: skipped, JVM-only (heap dump): CrashContext.setHeapDumpPath, CrashContext.getHeapDumpPath
}

/// The narrow interface of `BugReport`'s usage of the runtime.
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:87 BugReport.BlazeRuntimeInterface
pub trait BlazeRuntimeInterface: Send + Sync {
    fn get_product_name(&self) -> String;

    fn fill_in_crash_context(&self, ctx: &mut CrashContext);

    /// Perform all possible clean-up before crashing, posting events etc. so long as crashing
    /// isn't significantly delayed or another crash isn't triggered.
    fn clean_up_for_crash(&self, exit_code: &DetailedExitCode);
}

static RUNTIME: Mutex<Option<Arc<dyn BlazeRuntimeInterface>>> = Mutex::new(None);

/// Global lock held while reporting a crash, so that concurrent crashes produce coherent
/// reports. (Java: a fair `ReentrantLock`.)
static LOCK: ReentrantMutex<()> = ReentrantMutex::new(());

/// Utility methods for handling crashes.
// Java: com/google/devtools/build/lib/bugreport/BugReport.java:53 BugReport
pub struct BugReport;

impl BugReport {
    /// PORT: Java checks that the runtime is set once outside tests; Blaze creates a runtime per
    /// in-process server, and the last one wins.
    // Java: com/google/devtools/build/lib/bugreport/BugReport.java:99 BugReport.setRuntime
    pub fn set_runtime(new_runtime: Arc<dyn BlazeRuntimeInterface>) {
        *RUNTIME.lock() = Some(new_runtime);
    }

    fn runtime() -> Option<Arc<dyn BlazeRuntimeInterface>> {
        RUNTIME.lock().clone()
    }

    // Java: com/google/devtools/build/lib/bugreport/BugReport.java:106 BugReport.getProductName
    fn get_product_name() -> String {
        Self::runtime()
            .map(|r| r.get_product_name())
            .unwrap_or_else(|| "<unknown>".to_owned())
    }

    /// Handles a [`Crash`] according to the given [`CrashContext`]. With
    /// [`CrashContext::halt`] the process exits; with [`CrashContext::keep_alive`] this returns
    /// and the caller is responsible for shutting down the server.
    ///
    /// `sendBugReport` reaches `LoggingUtil.logToRemote`, which has no remote logger in Bazel:
    /// only its java.log records remain (`blaze_util::bug_report`).
    // PORT: skipped, test support (TestType.isInTest): BugReport.getAndResetLastCrashingThrowableIfInTest
    // PORT: skipped, test support (TestType.isInTest): BugReport.maybePropagateLastCrashIfInTest
    // PORT: skipped, the arguments reach only LoggingUtil.logToRemote, which has no remote
    // logger in Bazel (installRemoteLogger is called only by Google-internal modules): BugReport.filterArgs
    // PORT: skipped, JVM-only (heap dump on OOM): BugReport.dumpHeap
    // Google-internal bug reports go to a remote logging service from a released binary only.
    // BugReporter.defaultInstance, logUnexpected and sendBugReport: blaze_util::bug_report.
    // Java: com/google/devtools/build/lib/bugreport/BugReport.java:257 BugReport.handleCrash
    pub fn handle_crash(crash: &Crash, mut ctx: CrashContext) {
        let numeric_exit_code = crash
            .get_detailed_exit_code()
            .get_exit_code()
            .get_numeric_exit_code();
        let runtime = Self::runtime();
        if let Some(runtime) = &runtime {
            runtime.fill_in_crash_context(&mut ctx);
        }

        let _guard = if ctx.return_if_crash_in_progress {
            match LOCK.try_lock() {
                Some(g) => g,
                None => {
                    // logger.atSevere().withCause(throwable).log(...)
                    blaze_util::server_logger::severe(
                        "com.google.devtools.build.lib.bugreport.BugReport",
                        "handleCrash",
                        &format!(
                            "Crash already in progress, not reporting to avoid deadlock: {}",
                            ctx.java_to_string()
                        ),
                        Some(&crash.get_stack_trace_as_string()),
                    );
                    return;
                }
            }
        } else {
            LOCK.lock()
        };
        let reported = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            blaze_util::server_logger::severe(
                "com.google.devtools.build.lib.bugreport.BugReport",
                "handleCrash",
                &format!("Handling crash with {}", ctx.java_to_string()),
                Some(&crash.get_stack_trace_as_string()),
            );
            let is_oom = crash.get_detailed_exit_code().get_exit_code() == ExitCode::OOM_ERROR;
            let mut crash_msg = if is_oom {
                // PORT: no heap dump (--heap_dump_on_oom has no JVM heap to dump).
                Self::construct_oom_exit_message(&ctx.extra_oom_info)
            } else {
                format!(
                    "{} crashed due to an internal error.",
                    Self::get_product_name()
                )
            };
            crash_msg.push_str(" Printing stack trace:\n");
            crash_msg.push_str(&crash.get_stack_trace_as_string());
            ctx.event_handler.handle(&Event::fatal(crash_msg));

            Self::emit_exit_data(crash, &ctx, numeric_exit_code, runtime.as_deref());
            // Skip sending a bug report if the crash is an OOM - attempting an RPC while out of
            // memory can cause issues. Also, don't try to send a bug report during a crash in a
            // test, it will throw itself. (`ctx.shouldSendBugReport()` is always true:
            // `withoutBugReport` is not ported.)
            // PORT: Java's asynchronous log handler can lose these records when the JVM halts
            // right after them (the oracle's java.log of a halting crash ends before them);
            // here they are written.
            if !is_oom && !blaze_util::test_type::TestType::is_in_test() {
                blaze_util::bug_report::send_bug_report_throwable(
                    &crash.get_stack_trace_as_string(),
                );
            }
        }));
        if let Err(t) = reported {
            // logger.atSevere().withCause(t).log("Threw while crashing")
            blaze_util::server_logger::severe(
                "com.google.devtools.build.lib.bugreport.BugReport",
                "handleCrash",
                "Threw while crashing",
                Some(&payload_message(t.as_ref())),
            );
            let product_name = Self::get_product_name();
            let err = server_system_out_err();
            err.print_err_ln(&format!(
                "ERROR: A crash occurred while {product_name} was trying to handle a crash! \
                 Please file a bug against {product_name} and include the information below."
            ));
            err.print_err_ln("Original uncaught exception:");
            err.print_err_ln(&crash.get_stack_trace_as_string());
            err.print_err_ln("Exception encountered during BugReport#handleCrash:");
            err.print_err_ln(&payload_message(t.as_ref()));
        }
        if ctx.halt_jvm {
            Self::halt(numeric_exit_code);
        }
        // BugReport.java:342-346 (return unless halting; otherwise the SEVERE "Failed to crash in
        // handleCrash" and IllegalStateException("Should have halted")) is not reachable: the halt
        // before it never returns (Runtime.halt) or throws (the unit-test intercept). Here `halt`
        // returns `!`, so the method ends after it.
    }

    /// `Runtime.getRuntime().halt(numericExitCode)`.
    // Java: com/google/devtools/build/lib/bugreport/BugReport.java:349 BugReport.halt
    fn halt(numeric_exit_code: i32) -> ! {
        // Java: com/google/devtools/build/lib/bugreport/BugReport.java:350 BugReport.halt
        // Only a unit test (TestType UNKNOWN_TEST) intercepts the halt; a shell integration test
        // halts. The panic stands for the SecurityException whose message BugReportTest reads
        // (BugReportTest.java:71, :427).
        // PORT: `cfg!(test)` intercepts too: Cargo's test processes carry no TEST_TMPDIR unless
        // the caller sets it (scripts/cargo-capped passes it on when set).
        if cfg!(test)
            || blaze_util::test_type::TestType::get_test_type()
                == blaze_util::test_type::TestType::UnknownTest
        {
            panic!("Intercepted call to Runtime.halt with status {numeric_exit_code}");
        }
        let server = server_system_out_err();
        let _ = server.get_error_stream().flush();
        let _ = server.get_output_stream().flush();
        let _ = OutErr::system_out_err().get_error_stream().flush();
        let _ = OutErr::system_out_err().get_output_stream().flush();
        // PORT (in-process server): this process is also the client, whose stream from the
        // server ends here; the client reports it and gives the exit code
        // (set_in_process_abrupt_exit). A server process exits with `numeric_exit_code`.
        let abrupt_exit = IN_PROCESS_ABRUPT_EXIT.lock().clone();
        let exit_code = match abrupt_exit {
            Some(abrupt_exit) => abrupt_exit(),
            None => numeric_exit_code,
        };
        // SAFETY: _exit ends the process without running destructors or exit handlers, as
        // Runtime.halt does.
        unsafe { libc::_exit(exit_code) }
    }

    /// Writes exit status files and calls [`BlazeRuntimeInterface::clean_up_for_crash`].
    ///
    /// PORT: no heap dump (no `--heap_dump_on_oom` crash, see [`BugReport::handle_crash`]).
    // Java: com/google/devtools/build/lib/bugreport/BugReport.java:363 BugReport.emitExitData
    fn emit_exit_data(
        crash: &Crash,
        ctx: &CrashContext,
        numeric_exit_code: i32,
        runtime: Option<&dyn BlazeRuntimeInterface>,
    ) {
        const CLASS: &str = "com.google.devtools.build.lib.bugreport.BugReport";
        // Writing the exit code status file is only necessary if we are halting. Otherwise, the
        // caller is responsible for an orderly shutdown with the proper exit code.
        if ctx.halt_jvm {
            if crate::custom_exit_code_publisher::CustomExitCodePublisher::maybe_write_exit_status_file(
                numeric_exit_code,
            ) {
                blaze_util::server_logger::info(CLASS, "emitExitData", "Wrote exit status file.");
            } else {
                blaze_util::server_logger::warning(
                    CLASS,
                    "emitExitData",
                    "Did not write exit status file; check stderr for errors.",
                    None,
                );
            }
        }

        // A crash's DetailedExitCode always has a FailureDetail (CrashFailureDetails).
        let wrote_failure_detail = crash
            .get_detailed_exit_code()
            .get_failure_detail()
            .is_some_and(|failure_detail| {
                crate::custom_exit_code_publisher::CustomFailureDetailPublisher::maybe_write_failure_detail_file(
                    failure_detail,
                )
            });
        if wrote_failure_detail {
            blaze_util::server_logger::info(CLASS, "emitExitData", "Wrote failure detail file.");
        } else {
            blaze_util::server_logger::warning(
                CLASS,
                "emitExitData",
                "Did not write failure detail file; check stderr for errors.",
                None,
            );
        }

        if let Some(runtime) = runtime {
            runtime.clean_up_for_crash(crash.get_detailed_exit_code());
            blaze_util::server_logger::info(CLASS, "emitExitData", "Cleaned up runtime.");
        } else {
            blaze_util::server_logger::info(CLASS, "emitExitData", "No runtime to clean.");
        }
    }

    // Java: com/google/devtools/build/lib/bugreport/BugReport.java:400 BugReport.constructOomExitMessage
    pub fn construct_oom_exit_message(extra_info: &str) -> String {
        let msg = format!(
            "{} ran out of memory and crashed.",
            Self::get_product_name()
        );
        if extra_info.is_empty() {
            msg
        } else {
            format!("{msg} {extra_info}")
        }
    }
}

/// Factory methods for producing `Crash`-type [`FailureDetail`] messages.
// Java: com/google/devtools/build/lib/util/CrashFailureDetails.java:31 CrashFailureDetails
pub struct CrashFailureDetails;

// forThrowable's WARNING "Classifying non-OOM crash as OOM" (CrashFailureDetails.java:77) is in the
// oomDetected() branch. At the pin only tests call setOomDetector, so the detector stays
// `() -> false` (:53) and the branch is not reached.
// PORT: skipped, no OOM crash or detector in Rust (see for_throwable): CrashFailureDetails.setOomDetector, CrashFailureDetails.oomDetected
// PORT: skipped, it only looks for an OutOfMemoryError root cause, and a Rust allocation failure aborts (see for_throwable): CrashFailureDetails.getRootCauseToleratingCycles

impl CrashFailureDetails {
    /// Max message length in a `FailureDetails.Throwable` submessage; anything beyond this is
    /// truncated.
    const MAX_THROWABLE_MESSAGE_LENGTH: usize = 2000;

    /// At most this many `FailureDetails.Throwable` messages will be specified by a `Crash`
    /// submessage.
    // Java: com/google/devtools/build/lib/util/CrashFailureDetails.java:45 CrashFailureDetails.MAX_CAUSE_CHAIN_SIZE
    const MAX_CAUSE_CHAIN_SIZE: usize = 5;

    // Java: com/google/devtools/build/lib/util/CrashFailureDetails.java:67 CrashFailureDetails.detailedExitCodeForThrowable
    pub fn detailed_exit_code_for_throwable(message: &str) -> DetailedExitCode {
        DetailedExitCode::of(Self::for_throwable(message))
    }

    /// Returns a `Crash`-type [`FailureDetail`] with its cause chain filled out.
    ///
    /// PORT: a Rust allocation failure aborts the process, so there is no out-of-memory crash
    /// (`CRASH_OOM`, exit code 33) to classify and no OOM detector; every crash is
    /// `CRASH_UNKNOWN` (exit code 37).
    ///
    /// PORT: a crash is a panic message, not a throwable object, so the cause chain is read from
    /// the text: each part between [`CAUSED_BY`] separators is one throwable, the outermost first
    /// (`addCause`), at most `MAX_CAUSE_CHAIN_SIZE` of them. No structured chain exists before
    /// the text: blaze_skyframe `wrap_crash` (Java's `new RuntimeException(msg, re)`) and the
    /// ported exceptions that carry a cause build the message with the separator. A message
    /// that itself contains the separator is split there as well, giving one cause more than
    /// Java (test `a_message_containing_the_separator_is_split_there`). Text has no identity, so
    /// `addCause`'s cycle check has nothing to compare; a chain written as text has no cycle.
    /// The `stack_trace` entries stay empty: docs/not-ported.md, the 2026-12-13 row (Java stack
    /// trace elements).
    // Java: com/google/devtools/build/lib/util/CrashFailureDetails.java:72 CrashFailureDetails.forThrowable
    // Java: com/google/devtools/build/lib/util/CrashFailureDetails.java:91 CrashFailureDetails.joinSummarizedCauses
    // Java: com/google/devtools/build/lib/util/CrashFailureDetails.java:97 CrashFailureDetails.summarizeCause
    // Java: com/google/devtools/build/lib/util/CrashFailureDetails.java:102 CrashFailureDetails.addCause
    pub fn for_throwable(message: &str) -> FailureDetail {
        let causes: Vec<failure_details::Throwable> = message
            .split(CAUSED_BY)
            .take(Self::MAX_CAUSE_CHAIN_SIZE)
            .map(Self::get_throwable)
            .collect();
        let summarized = causes
            .iter()
            .map(|cause| format!("({}) {}", cause.throwable_class, cause.message))
            .collect::<Vec<_>>()
            .join(", ");
        FailureDetail {
            message: format!("Crashed: {summarized}"),
            category: Some(Category::Crash(failure_details::Crash {
                code: failure_details::crash::Code::CrashUnknown as i32,
                causes,
                oom_cause_category: failure_details::crash::OomCauseCategory::None as i32,
            })),
        }
    }

    /// One throwable of a crash message's chain: its class is the Java exception class the text
    /// names (`Throwable.toString()` of a ported exception, see
    /// [`java_throwable_of_panic_message`]); Skyframe's context is the `java.lang.RuntimeException`
    /// Java wraps a function's exception in (`AbstractParallelEvaluator.java:548`); any other text
    /// is `panic`.
    // Java: com/google/devtools/build/lib/util/CrashFailureDetails.java:117 CrashFailureDetails.getThrowable
    fn get_throwable(text: &str) -> failure_details::Throwable {
        let (throwable_class, message) = if text.starts_with(SKYFRAME_CRASH_CONTEXT) {
            ("java.lang.RuntimeException".to_owned(), text)
        } else {
            java_throwable_of_panic_message(text)
        };
        failure_details::Throwable {
            throwable_class,
            message: ascii_truncate(message, Self::MAX_THROWABLE_MESSAGE_LENGTH, "[truncated]"),
            stack_trace: Vec::new(),
        }
    }
}

/// The `getClass().getName()` and `getMessage()` of the Java exception a panic message stands
/// for: the message is `Throwable.toString()` (`<class>: <message>`, or the class alone) of a
/// fully qualified class, or of the simple name of one of the JDK and Guava exceptions Blaze's
/// panics name (`NullPointerException: ...`). Any other panic is `("panic", message)`.
fn java_throwable_of_panic_message(message: &str) -> (String, &str) {
    // The simple names Blaze's panics use, with their packages.
    const SIMPLE_NAMES: &[(&str, &str)] = &[
        ("NullPointerException", "java.lang"),
        ("IllegalStateException", "java.lang"),
        ("IllegalArgumentException", "java.lang"),
        ("ClassCastException", "java.lang"),
        ("UnsupportedOperationException", "java.lang"),
        ("IndexOutOfBoundsException", "java.lang"),
        ("NumberFormatException", "java.lang"),
        ("ArithmeticException", "java.lang"),
        ("RuntimeException", "java.lang"),
        ("AssertionError", "java.lang"),
        ("NoSuchElementException", "java.util"),
        ("ConcurrentModificationException", "java.util"),
        ("VerifyException", "com.google.common.base"),
    ];
    let (class, rest) = match message.split_once(": ") {
        Some((class, rest)) if !class.contains('\n') => (class, rest),
        _ if !message.contains(char::is_whitespace) => (message, ""),
        _ => return ("panic".to_owned(), message),
    };
    if names_java_exception_class(class) {
        return (class.to_owned(), rest);
    }
    match SIMPLE_NAMES.iter().find(|(simple, _)| *simple == class) {
        Some((simple, package)) => (format!("{package}.{simple}"), rest),
        None => ("panic".to_owned(), message),
    }
}

/// Guava `Ascii.truncate(seq, maxLength, truncationIndicator)` (lengths in chars).
fn ascii_truncate(seq: &str, max_length: usize, truncation_indicator: &str) -> String {
    let len = seq.chars().count();
    if len <= max_length {
        return seq.to_owned();
    }
    let keep = max_length - truncation_indicator.chars().count();
    let mut out: String = seq.chars().take(keep).collect();
    out.push_str(truncation_indicator);
    out
}

/// Posted during `BlazeRuntime.cleanUpForCrash` just prior to [`CommandCompleteEvent`].
// Java: com/google/devtools/build/lib/runtime/CrashEvent.java:19 CrashEvent
#[derive(Debug)]
pub struct CrashEvent;

impl blaze_events::Postable for CrashEvent {}

/// This event is fired when the Blaze command is complete (clean, build, test, etc.). It is
/// fired even if the command terminated abnormally.
// Java: com/google/devtools/build/lib/runtime/CommandCompleteEvent.java:24 CommandCompleteEvent
#[derive(Debug)]
pub struct CommandCompleteEvent {
    detailed_exit_code: DetailedExitCode,
}

impl CommandCompleteEvent {
    // Java: com/google/devtools/build/lib/runtime/CommandCompleteEvent.java:27 CommandCompleteEvent.<init>
    pub fn new(detailed_exit_code: DetailedExitCode) -> Self {
        CommandCompleteEvent { detailed_exit_code }
    }

    /// Returns the exit code of the blaze command.
    // Java: com/google/devtools/build/lib/runtime/CommandCompleteEvent.java:32 CommandCompleteEvent.getExitCode
    pub fn get_exit_code(&self) -> &DetailedExitCode {
        &self.detailed_exit_code
    }
}

impl blaze_events::Postable for CommandCompleteEvent {}

/// `BlazeCommandDispatcher.execExclusively`'s `catch (Throwable e)`: runs the command; a panic
/// that reaches here is handled as a crash (`bugReporter.handleCrash(crash,
/// CrashContext.keepAlive().withArgs(args))`) and gives `BlazeCommandResult.createShutdown(crash)`
/// as the `Err`.
// Java: com/google/devtools/build/lib/runtime/BlazeCommandDispatcher.java:862 BlazeCommandDispatcher.execExclusively
#[cfg(test)]
pub(crate) fn catch_crash(
    args: &[String],
    exec: impl FnOnce() -> crate::command::BlazeCommandResult,
) -> Result<crate::command::BlazeCommandResult, crate::command::BlazeCommandResult> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(exec)).map_err(|payload| {
        let crash = Crash::from_panic(payload.as_ref());
        BugReport::handle_crash(&crash, CrashContext::keep_alive().with_args(args));
        crate::command::create_shutdown(&crash)
    })
}

thread_local! {
    /// The command running on this thread reached `execExclusively`'s `try`.
    static IN_COMMAND_TRY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Marks that the command reached the `try` of `execExclusively` (BlazeCommandDispatcher.java
/// :486): from here on a crash is handled by its `catch (Throwable e)`
/// ([`catch_command_crash`]).
// Java: com/google/devtools/build/lib/runtime/BlazeCommandDispatcher.java:486 BlazeCommandDispatcher.execExclusively
pub(crate) fn enter_command_try() {
    IN_COMMAND_TRY.with(|c| c.set(true));
}

/// Marks that the command left the `try` of `execExclusively` for its `finally` block
/// (BlazeCommandDispatcher.java:869-899): a crash there, such as one in the `afterCommand` of an
/// early return (:884-889), is not handled by the `catch (Throwable e)`
/// ([`catch_command_crash`]); it leaves `exec` and reaches the command thread's
/// uncaught-exception handler, which halts the server.
// Java: com/google/devtools/build/lib/runtime/BlazeCommandDispatcher.java:869 BlazeCommandDispatcher.execExclusively
pub(crate) fn leave_command_try() {
    IN_COMMAND_TRY.with(|c| c.set(false));
}

/// [`catch_crash`] for the dispatcher's command: only a panic raised inside `execExclusively`'s
/// `try` ([`enter_command_try`]) is handled there. One raised before it (the profiler's or the
/// Starlark CPU profile's start, the options' handling) leaves `exec` as Java's exception does
/// and goes on unwinding to the thread's uncaught-exception handler, which halts the server
/// (`BugReport.handleCrash` with `CrashContext.halt()`): the client sees its stream break.
// Java: com/google/devtools/build/lib/runtime/BlazeCommandDispatcher.java:862 BlazeCommandDispatcher.execExclusively
pub(crate) fn catch_command_crash(
    args: &[String],
    exec: impl FnOnce() -> crate::command::BlazeCommandResult,
) -> Result<crate::command::BlazeCommandResult, crate::command::BlazeCommandResult> {
    IN_COMMAND_TRY.with(|c| c.set(false));
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(exec)) {
        Ok(result) => {
            IN_COMMAND_TRY.with(|c| c.set(false));
            Ok(result)
        }
        Err(payload) => {
            if !IN_COMMAND_TRY.with(|c| c.replace(false)) {
                std::panic::resume_unwind(payload);
            }
            let crash = Crash::from_panic(payload.as_ref());
            BugReport::handle_crash(&crash, CrashContext::keep_alive().with_args(args));
            Err(crate::command::create_shutdown(&crash))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A runtime whose crash context reports to a collector (Java: `fillInCrashContext` with the
    /// command's reporter).
    struct TestRuntime {
        events: Arc<blaze_events::StoredEventHandler>,
        cleaned_up: Mutex<Vec<i32>>,
    }

    impl BlazeRuntimeInterface for TestRuntime {
        fn get_product_name(&self) -> String {
            "bazel".to_owned()
        }
        fn fill_in_crash_context(&self, ctx: &mut CrashContext) {
            ctx.reporting_to(self.events.clone());
        }
        fn clean_up_for_crash(&self, exit_code: &DetailedExitCode) {
            self.cleaned_up
                .lock()
                .push(exit_code.get_exit_code().get_numeric_exit_code());
        }
    }

    /// A runtime before any command: no command environment, so no reporter for the crash
    /// context (Java `fillInCrashContext` with `env == null`, BlazeRuntime.java:1622).
    struct NoCommandRuntime;

    impl BlazeRuntimeInterface for NoCommandRuntime {
        fn get_product_name(&self) -> String {
            "bazel".to_owned()
        }
        fn fill_in_crash_context(&self, _ctx: &mut CrashContext) {}
        fn clean_up_for_crash(&self, _exit_code: &DetailedExitCode) {}
    }

    /// Not a Java test (root's crash row, 2026-12-13): while the in-process server runs a command
    /// its `System.err` is the client's `jvm.out`, so the report of a crash with no command's
    /// reporter (CrashContext's default handler, CrashContext.java:65) goes there, as in the
    /// oracle, whose first line this is (~/.cache/blaze/work/sweep-2/crashcmp2/oracle/
    /// cold.jvm.out, line 2; line 1 is the JVM's own warning).
    #[test]
    fn crash_without_a_command_reporter_goes_to_the_in_process_server_stdio() {
        let _serial = SERIAL.lock();
        install_panic_hook();
        let saved_runtime = RUNTIME.lock().take();
        BugReport::set_runtime(Arc::new(NoCommandRuntime));
        let dir = tempfile::tempdir().unwrap();
        let jvm_out = dir.path().join("jvm.out");
        set_in_process_server_stdio(Some(std::fs::File::create(&jvm_out).unwrap()));
        let crash = Crash::from_message("IllegalStateException: before the command".to_owned());
        BugReport::handle_crash(&crash, CrashContext::keep_alive());
        set_in_process_server_stdio(None);
        *RUNTIME.lock() = saved_runtime;
        let text = std::fs::read_to_string(&jvm_out).unwrap();
        assert_eq!(
            text.lines().next(),
            Some("FATAL: bazel crashed due to an internal error. Printing stack trace:"),
            "{text}"
        );
    }

    /// Not a Java test (root's crash row, 2026-12-13, the guard case): a crash once the command
    /// environment exists is reported to the command's reporter (BlazeRuntime.java:1634), and
    /// the command ends with its exit code (keepAlive), so the in-process `jvm.out` stays empty
    /// and the client's abrupt-exit report is not made. Oracle
    /// (~/.cache/blaze/work/server-5/crashcmp-cfg/oracle/cold.err, line 10, and warm.err): the
    /// FATAL text in the command's output, no "Server terminated abruptly"; the event's message
    /// is that line without the "FATAL: " the terminal printer adds.
    #[test]
    fn crash_with_a_command_reporter_stays_out_of_the_in_process_server_stdio() {
        let _serial = SERIAL.lock();
        install_panic_hook();
        let saved_runtime = RUNTIME.lock().take();
        let runtime = Arc::new(TestRuntime {
            events: Arc::new(blaze_events::StoredEventHandler::new()),
            cleaned_up: Mutex::new(Vec::new()),
        });
        BugReport::set_runtime(runtime.clone());
        let dir = tempfile::tempdir().unwrap();
        let jvm_out = dir.path().join("jvm.out");
        set_in_process_server_stdio(Some(std::fs::File::create(&jvm_out).unwrap()));
        let abrupt_exits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = abrupt_exits.clone();
        set_in_process_abrupt_exit(Some(Arc::new(move || {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            37
        })));
        let crash = Crash::from_message("IllegalStateException: in the command".to_owned());
        BugReport::handle_crash(&crash, CrashContext::keep_alive());
        set_in_process_server_stdio(None);
        set_in_process_abrupt_exit(None);
        *RUNTIME.lock() = saved_runtime;
        let fatal = fatal_events(&runtime.events);
        assert_eq!(fatal.len(), 1);
        assert_eq!(
            fatal[0].lines().next(),
            Some("bazel crashed due to an internal error. Printing stack trace:")
        );
        assert_eq!(std::fs::read_to_string(&jvm_out).unwrap(), "");
        assert_eq!(abrupt_exits.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    fn fatal_events(events: &blaze_events::StoredEventHandler) -> Vec<String> {
        events
            .get_events()
            .iter()
            .filter(|e| e.get_kind() == blaze_events::EventKind::Fatal)
            .map(|e| e.get_message().to_string())
            .collect()
    }

    /// One test: the runtime and the panic hook are process-wide.
    #[test]
    fn crash_in_command_and_on_worker_thread() {
        let _serial = SERIAL.lock();
        install_panic_hook();
        let runtime = Arc::new(TestRuntime {
            events: Arc::new(blaze_events::StoredEventHandler::new()),
            cleaned_up: Mutex::new(Vec::new()),
        });
        BugReport::set_runtime(runtime.clone());
        let args = vec!["build".to_owned()];

        // A panic on the command thread: BugReportTest's crash (CrashType.CRASH,
        // BugReportTest.java:101).
        let result = catch_crash(&args, || {
            panic!("IllegalStateException: Crashed");
        })
        .unwrap_err();
        assert_eq!(result.get_exit_code().get_numeric_exit_code(), 37);
        assert!(result.shutdown());
        assert_eq!(
            result.get_failure_detail().map(|f| f.message.as_str()),
            Some("Crashed: (java.lang.IllegalStateException) Crashed")
        );
        let fatal = fatal_events(&runtime.events);
        assert_eq!(fatal.len(), 1);
        let lines: Vec<&str> = fatal[0].lines().collect();
        assert_eq!(
            lines[0],
            "bazel crashed due to an internal error. Printing stack trace:"
        );
        assert!(
            lines[1].starts_with("thread '") && lines[1].contains("' panicked at crates/"),
            "{}",
            lines[1]
        );
        assert_eq!(lines[2], "IllegalStateException: Crashed");
        assert_eq!(lines[3], "stack backtrace:");
        // The backtrace starts at the panicking function, not in the hook.
        assert!(
            lines[4].contains("crash_in_command_and_on_worker_thread"),
            "{}",
            lines[4]
        );
        assert_eq!(*runtime.cleaned_up.lock(), [37]);

        // A panic on a worker thread, re-raised on the command thread where the worker is
        // joined (as the Skyframe evaluator and the subprocess threads do).
        let result = catch_crash(&args, || {
            let worker = std::thread::Builder::new()
                .name("worker".to_owned())
                .spawn(|| panic!("IllegalStateException: on a worker"))
                .unwrap();
            match worker.join() {
                Ok(()) => unreachable!(),
                Err(payload) => std::panic::resume_unwind(payload),
            }
        })
        .unwrap_err();
        assert_eq!(result.get_exit_code().get_numeric_exit_code(), 37);
        let fatal = fatal_events(&runtime.events);
        assert_eq!(fatal.len(), 2);
        let lines: Vec<&str> = fatal[1].lines().collect();
        assert_eq!(
            lines[0],
            "bazel crashed due to an internal error. Printing stack trace:"
        );
        assert!(
            lines[1].starts_with("thread 'worker' panicked at crates/"),
            "{}",
            lines[1]
        );
        assert_eq!(lines[2], "IllegalStateException: on a worker");

        // A worker's panic that Skyframe wrapped with its context: the context, then the panic
        // as its cause.
        let result = catch_crash(&args, || {
            let worker = std::thread::Builder::new()
                .name("skyframe-evaluator".to_owned())
                .spawn(|| panic!("blaze: not ported yet: Baz.qux"))
                .unwrap();
            let payload = worker.join().unwrap_err();
            let cause = payload_message(payload.as_ref());
            std::panic::resume_unwind(Box::new(format!(
                "Unrecoverable error while evaluating node 'K' (requested by nodes )\nCaused by: {cause}"
            )))
        })
        .unwrap_err();
        assert_eq!(result.get_exit_code().get_numeric_exit_code(), 37);
        let fatal = fatal_events(&runtime.events);
        let lines: Vec<&str> = fatal[2].lines().collect();
        assert_eq!(
            lines[1],
            "java.lang.RuntimeException: Unrecoverable error while evaluating node 'K' (requested by nodes )"
        );
        assert!(
            lines[2].starts_with("Caused by: thread 'skyframe-evaluator' panicked at crates/"),
            "{}",
            lines[2]
        );
        assert_eq!(lines[3], "blaze: not ported yet: Baz.qux");
    }

    // Not a Java test: the crash text of a panic that ports a Java exception (oracle: a function
    // default of a repo rule attribute, "Caused by: net.starlark.java.eval.Starlark$
    // InvalidStarlarkValueException: invalid Starlark value: class ...").
    // The crash's failure detail names the Java exception class a panic stands for (oracle
    // java.log, `--starlark_cpu_profile` error then a second command: throwable_class
    // "java.lang.IllegalStateException", message "Profiler already active"; the remote
    // thread's gdch credentials case: "java.lang.NullPointerException").
    #[test]
    fn crash_failure_detail_names_the_java_exception_class() {
        let cause = |message: &str| {
            let detail = CrashFailureDetails::for_throwable(message);
            let Some(Category::Crash(crash)) = detail.category else {
                panic!("not a crash: {detail:?}");
            };
            let throwable = crash.causes[0].clone();
            (throwable.throwable_class, throwable.message, detail.message)
        };
        assert_eq!(
            cause("IllegalStateException: Profiler already active"),
            (
                "java.lang.IllegalStateException".to_owned(),
                "Profiler already active".to_owned(),
                "Crashed: (java.lang.IllegalStateException) Profiler already active".to_owned()
            )
        );
        assert_eq!(
            cause("java.lang.NullPointerException: Audience are not configured").0,
            "java.lang.NullPointerException"
        );
        assert_eq!(
            cause("VerifyException").0,
            "com.google.common.base.VerifyException"
        );
        assert_eq!(
            cause("index out of bounds: the len is 1"),
            (
                "panic".to_owned(),
                "index out of bounds: the len is 1".to_owned(),
                "Crashed: (panic) index out of bounds: the len is 1".to_owned()
            )
        );
    }

    #[test]
    fn names_java_exception_class_matches_qualified_exception_names() {
        assert!(names_java_exception_class(
            "net.starlark.java.eval.Starlark$InvalidStarlarkValueException: invalid Starlark \
             value: class com.google.devtools.build.lib.packages.Attribute$StarlarkComputedDefaultTemplate"
        ));
        assert!(names_java_exception_class(
            "java.lang.IllegalStateException"
        ));
        assert!(!names_java_exception_class(
            "IllegalStateException: on a worker"
        ));
        assert!(!names_java_exception_class(
            "blaze: not ported yet: Baz.qux"
        ));
        assert!(!names_java_exception_class(
            "index out of bounds: the len is 3"
        ));
    }

    #[test]
    fn short_backtrace_drops_panic_machinery_and_runtime_frames() {
        let bt = "   0: <std::backtrace::Backtrace>::create\n\
                  \x20            at library/std/src/backtrace.rs:331:13\n\
                  \x20  1: blaze_runtime::bugreport::install_panic_hook::{closure#0}\n\
                  \x20            at src/bugreport.rs:1:1\n\
                  \x20  2: std::panicking::panic_with_hook\n\
                  \x20  3: core::panicking::panic_fmt\n\
                  \x20  4: my_crate::f\n\
                  \x20            at src/f.rs:2:3\n\
                  \x20  5: std::panicking::catch_unwind::<x>\n\
                  \x20  6: my_crate::main\n\
                  \x20  7: std::sys::backtrace::__rust_begin_short_backtrace::<x>\n\
                  \x20  8: std::rt::lang_start\n";
        assert_eq!(
            short_backtrace(bt),
            "   4: my_crate::f\n\
             \x20            at src/f.rs:2:3\n\
             \x20  5: std::panicking::catch_unwind::<x>\n\
             \x20  6: my_crate::main"
        );
    }

    /// The tests that set the process-wide runtime run one at a time.
    use crate::custom_exit_code_publisher::TEST_SERIAL as SERIAL;

    /// Java's mock runtime: product name "myProductName", no crash context.
    struct MockRuntime {
        cleaned_up: Mutex<Vec<DetailedExitCode>>,
        handler: Option<Arc<dyn EventHandler>>,
    }

    impl BlazeRuntimeInterface for MockRuntime {
        fn get_product_name(&self) -> String {
            "myProductName".to_owned()
        }
        fn fill_in_crash_context(&self, ctx: &mut CrashContext) {
            if let Some(handler) = &self.handler {
                ctx.with_extra_oom_info("Build fewer targets!".to_owned())
                    .reporting_to(handler.clone());
            }
        }
        fn clean_up_for_crash(&self, exit_code: &DetailedExitCode) {
            self.cleaned_up.lock().push(exit_code.clone());
        }
    }

    fn mock_runtime(handler: Option<Arc<dyn EventHandler>>) -> Arc<MockRuntime> {
        let runtime = Arc::new(MockRuntime {
            cleaned_up: Mutex::new(Vec::new()),
            handler,
        });
        BugReport::set_runtime(runtime.clone());
        runtime
    }

    /// The text of a panic that was caught and dropped before a crash. A crash's trace must not
    /// name it.
    const LEFTOVER: &str = "leftover panic, caught and dropped";

    /// A crash prints its own throwable's stack trace and that throwable's own causes
    /// (BugReport.java:259 and :296, `crash.getThrowable()` and
    /// `Throwables.getStackTraceAsString(throwable)`), never an earlier exception that some code
    /// of the same thread caught and dropped. Not oracle-checked: the expectation rests on those
    /// Java lines alone.
    #[test]
    fn a_crash_does_not_print_a_panic_its_thread_caught_before() {
        let _serial = SERIAL.lock();
        install_panic_hook();
        drop(std::panic::catch_unwind(|| panic!("{LEFTOVER}")));
        let crash = Crash::from_message("IllegalStateException: unrelated".to_owned());
        let trace = crash.get_stack_trace_as_string();
        assert!(!trace.contains(LEFTOVER), "{trace}");
    }

    /// As [`a_crash_does_not_print_a_panic_its_thread_caught_before`], with the earlier panic on
    /// another thread, which ended before the crash. Not oracle-checked either.
    #[test]
    fn a_crash_does_not_print_a_panic_of_another_thread() {
        let _serial = SERIAL.lock();
        install_panic_hook();
        let other = std::thread::spawn(|| panic!("{LEFTOVER}"));
        drop(other.join());
        let crash = Crash::from_message("IllegalStateException: unrelated".to_owned());
        let trace = crash.get_stack_trace_as_string();
        assert!(!trace.contains(LEFTOVER), "{trace}");
    }

    /// `CrashType.CRASH.createThrowable()`: `new IllegalStateException("Crashed")`, as a panic.
    fn crash_from_panic() -> Crash {
        install_panic_hook();
        let payload = std::panic::catch_unwind(|| {
            blaze_util::check_state!(false, "Crashed");
        })
        .unwrap_err();
        Crash::from_panic(payload.as_ref())
    }

    // Java: src/test/java/com/google/devtools/build/lib/bugreport/BugReportTest.java:261 BugReportTest.keepAlive
    #[test]
    fn keep_alive() {
        let _serial = SERIAL.lock();
        let runtime = mock_runtime(None);
        let crash = crash_from_panic();
        let expected = crash.get_detailed_exit_code().clone();
        assert_eq!(
            expected.get_failure_detail().map(|f| f.message.as_str()),
            Some("Crashed: (java.lang.IllegalStateException) Crashed")
        );

        BugReport::handle_crash(&crash, CrashContext::keep_alive());

        assert_eq!(*runtime.cleaned_up.lock(), [expected]);
        assert_eq!(
            runtime.cleaned_up.lock()[0]
                .get_exit_code()
                .get_numeric_exit_code(),
            ExitCode::BLAZE_INTERNAL_ERROR.get_numeric_exit_code()
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/bugreport/BugReportTest.java:332 BugReportTest.customContext_setUpFront
    #[test]
    fn custom_context_set_up_front() {
        let _serial = SERIAL.lock();
        mock_runtime(None);
        let crash = crash_from_panic();
        let handler = Arc::new(blaze_events::StoredEventHandler::new());
        let mut ctx = CrashContext::keep_alive();
        ctx.with_extra_oom_info("Build fewer targets!".to_owned())
            .reporting_to(handler.clone());

        BugReport::handle_crash(&crash, ctx);

        let events = handler.get_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].get_kind(), blaze_events::EventKind::Fatal);
        assert!(
            events[0]
                .get_message()
                .contains(&crash.get_stack_trace_as_string())
        );
        assert!(!events[0].get_message().contains("Build fewer targets!"));
    }

    // Java: src/test/java/com/google/devtools/build/lib/bugreport/BugReportTest.java:354 BugReportTest.customContext_filledInByRuntime
    #[test]
    fn custom_context_filled_in_by_runtime() {
        let _serial = SERIAL.lock();
        let handler = Arc::new(blaze_events::StoredEventHandler::new());
        mock_runtime(Some(handler.clone()));
        let crash = crash_from_panic();

        BugReport::handle_crash(&crash, CrashContext::keep_alive());

        let events = handler.get_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].get_kind(), blaze_events::EventKind::Fatal);
        assert!(events[0].get_message().starts_with(
            "myProductName crashed due to an internal error. Printing stack trace:\n"
        ));
        assert!(
            events[0]
                .get_message()
                .contains(&crash.get_stack_trace_as_string())
        );
        assert!(!events[0].get_message().contains("Build fewer targets!"));
    }

    #[test]
    #[ignore = "not applicable (root, 2026-12-04, jvm): needs an OOM detector: a Rust allocation failure aborts, there is no OOM crash"]
    fn maybe_set_oom_detector() {}

    #[test]
    #[ignore = "not applicable (root, 2026-12-04, google): logging only: logException reports to a remote logging service in released Google builds"]
    fn log_exception() {}

    /// `setup`'s publishers: the abrupt exit code file and the failure detail file, each in a
    /// new scratch folder; `resetPublishers` when dropped.
    // Java: src/test/java/com/google/devtools/build/lib/bugreport/BugReportTest.java:173 BugReportTest.setup
    // Java: src/test/java/com/google/devtools/build/lib/bugreport/BugReportTest.java:185 BugReportTest.resetPublishers
    struct Publishers {
        _exit_code_dir: tempfile::TempDir,
        _failure_detail_dir: tempfile::TempDir,
        exit_code_file: std::path::PathBuf,
        failure_detail_file: std::path::PathBuf,
    }

    impl Publishers {
        fn set_up() -> Publishers {
            let exit_code_dir = tempfile::tempdir().unwrap();
            let failure_detail_dir = tempfile::tempdir().unwrap();
            let exit_code_file = exit_code_dir.path().join("exit_code_to_use_on_abrupt_exit");
            let failure_detail_file = failure_detail_dir.path().join("failure_detail");
            crate::custom_exit_code_publisher::CustomExitCodePublisher::set_abrupt_exit_status_file_dir(
                exit_code_dir.path().to_str().unwrap(),
            );
            crate::custom_exit_code_publisher::CustomFailureDetailPublisher::set_failure_detail_file_path(
                failure_detail_file.to_str().unwrap(),
            );
            Publishers {
                _exit_code_dir: exit_code_dir,
                _failure_detail_dir: failure_detail_dir,
                exit_code_file,
                failure_detail_file,
            }
        }

        // Java: src/test/java/com/google/devtools/build/lib/bugreport/BugReportTest.java:381 BugReportTest.verifyExitCodeWritten
        fn verify_exit_code_written(&self, exit_code: i32) {
            let content = std::fs::read_to_string(&self.exit_code_file).unwrap();
            assert_eq!(content.lines().collect::<Vec<_>>(), [exit_code.to_string()]);
        }

        // Java: src/test/java/com/google/devtools/build/lib/bugreport/BugReportTest.java:389 BugReportTest.verifyFailureDetailWritten
        fn verify_failure_detail_written(&self, expected: &FailureDetail) {
            use prost::Message as _;
            let bytes = std::fs::read(&self.failure_detail_file).unwrap();
            assert_eq!(&FailureDetail::decode(bytes.as_slice()).unwrap(), expected);
        }
    }

    impl Drop for Publishers {
        fn drop(&mut self) {
            crate::custom_exit_code_publisher::CustomExitCodePublisher::reset_abrupt_exit_status_file();
            crate::custom_exit_code_publisher::CustomFailureDetailPublisher::reset_failure_detail_file_path();
        }
    }

    /// `assertThrows(SecurityException.class, f)` and `haltCode(e)`: `f` halts, which a unit test
    /// intercepts as a panic (see `BugReport::halt`); returns the status it was called with.
    // Java: src/test/java/com/google/devtools/build/lib/bugreport/BugReportTest.java:429 BugReportTest.haltCode
    fn halt_code(f: impl FnOnce()) -> i32 {
        let payload =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).expect_err("expected a halt");
        let message = payload_message(payload.as_ref());
        let status = message
            .strip_prefix("Intercepted call to Runtime.halt with status ")
            .unwrap_or_else(|| panic!("not an intercepted halt: {message}"));
        assert!(
            !status.is_empty() && status.bytes().all(|b| b.is_ascii_digit()),
            "{message}"
        );
        status.parse().unwrap()
    }

    /// A panic with the message of `new IllegalStateException(message)`, as a crash.
    fn crash_from_panic_with(message: &'static str) -> Crash {
        install_panic_hook();
        let payload = std::panic::catch_unwind(|| {
            blaze_util::check_state!(false, "{}", message);
        })
        .unwrap_err();
        Crash::from_panic(payload.as_ref())
    }

    // Java: src/test/java/com/google/devtools/build/lib/bugreport/BugReportTest.java:210 BugReportTest.convenienceMethod
    // PORT: for CrashType.CRASH without the OOM detector override, as keep_alive (an OOM crash
    // and the detector are not applicable, see maybe_set_oom_detector);
    // getAndResetLastCrashingThrowableIfInTest is not ported (see handle_crash).
    #[test]
    fn convenience_method() {
        let _serial = SERIAL.lock();
        let publishers = Publishers::set_up();
        let runtime = mock_runtime(None);
        let crash = crash_from_panic();
        let expected = crash.get_detailed_exit_code().clone();

        let code = halt_code(|| BugReport::handle_crash(&crash, CrashContext::halt()));
        assert_eq!(code, ExitCode::BLAZE_INTERNAL_ERROR.get_numeric_exit_code());

        assert_eq!(*runtime.cleaned_up.lock(), [expected.clone()]);
        publishers.verify_exit_code_written(ExitCode::BLAZE_INTERNAL_ERROR.get_numeric_exit_code());
        publishers.verify_failure_detail_written(expected.get_failure_detail().unwrap());
    }

    // Java: src/test/java/com/google/devtools/build/lib/bugreport/BugReportTest.java:235 BugReportTest.halt
    // PORT: CrashType.CRASH without the OOM detector override (see convenience_method).
    #[test]
    fn halt() {
        let _serial = SERIAL.lock();
        let publishers = Publishers::set_up();
        let runtime = mock_runtime(None);
        let crash = crash_from_panic();
        let expected = crash.get_detailed_exit_code().clone();

        let code = halt_code(|| BugReport::handle_crash(&crash, CrashContext::halt()));
        assert_eq!(code, ExitCode::BLAZE_INTERNAL_ERROR.get_numeric_exit_code());
        assert_eq!(*runtime.cleaned_up.lock(), [expected.clone()]);
        publishers.verify_exit_code_written(ExitCode::BLAZE_INTERNAL_ERROR.get_numeric_exit_code());
        publishers.verify_failure_detail_written(expected.get_failure_detail().unwrap());
    }

    /// The mock runtime of haltOrReturnIfCrashInProgress: its first cleanUpForCrash reports that
    /// it began and waits until it may finish (`doAnswer` with the two latches).
    struct BlockingRuntime {
        cleanup_begun: Mutex<Option<std::sync::mpsc::Sender<()>>>,
        cleanup_may_finish: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    }

    impl BlazeRuntimeInterface for BlockingRuntime {
        fn get_product_name(&self) -> String {
            "myProductName".to_owned()
        }
        fn fill_in_crash_context(&self, _ctx: &mut CrashContext) {}
        fn clean_up_for_crash(&self, _exit_code: &DetailedExitCode) {
            // cleanupBegunLatch.countDown(); cleanupMayFinishLatch.await()
            if let Some(begun) = self.cleanup_begun.lock().take() {
                begun.send(()).unwrap();
            }
            let may_finish = self.cleanup_may_finish.lock().take();
            if let Some(may_finish) = may_finish {
                may_finish.recv().unwrap();
            }
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/bugreport/BugReportTest.java:279 BugReportTest.haltOrReturnIfCrashInProgress_otherCrashInProgress_returnsEagerly
    // PORT: CrashType.CRASH without the OOM detector override (see convenience_method).
    #[test]
    fn halt_or_return_if_crash_in_progress_other_crash_in_progress_returns_eagerly() {
        let _serial = SERIAL.lock();
        let _publishers = Publishers::set_up();
        // Arrange: a first thread crashes with CrashContext::halt() and is held inside
        // clean_up_for_crash, so it keeps BugReport's global lock.
        let (begun_tx, begun_rx) = std::sync::mpsc::channel();
        let (may_finish_tx, may_finish_rx) = std::sync::mpsc::channel();
        BugReport::set_runtime(Arc::new(BlockingRuntime {
            cleanup_begun: Mutex::new(Some(begun_tx)),
            cleanup_may_finish: Mutex::new(Some(may_finish_rx)),
        }));
        let first_thrown = crash_from_panic_with("second crash in background thread");
        let first_crash_thread = std::thread::spawn(move || {
            halt_code(|| BugReport::handle_crash(&first_thrown, CrashContext::halt()))
        });
        begun_rx.recv().unwrap();

        // Act: a crash here with halt_or_return_if_crash_in_progress() finds the lock taken and
        // returns instead of halting.
        let second_thrown = crash_from_panic();
        BugReport::handle_crash(
            &second_thrown,
            CrashContext::halt_or_return_if_crash_in_progress(),
        );

        // Assert: the first thread halts once released; afterwards the lock is free and the
        // same context halts.
        may_finish_tx.send(()).unwrap();
        let first_code = first_crash_thread.join().unwrap();
        assert_eq!(
            first_code,
            ExitCode::BLAZE_INTERNAL_ERROR.get_numeric_exit_code()
        );

        let second_code = halt_code(|| {
            BugReport::handle_crash(
                &second_thrown,
                CrashContext::halt_or_return_if_crash_in_progress(),
            )
        });
        assert_eq!(
            second_code,
            ExitCode::BLAZE_INTERNAL_ERROR.get_numeric_exit_code()
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/CrashFailureDetailsTest.java:102 CrashFailureDetailsTest.testMessageLimit
    #[test]
    fn test_message_limit() {
        let detail = CrashFailureDetails::for_throwable(&"x".repeat(5000));
        let Some(Category::Crash(crash)) = &detail.category else {
            panic!("not a crash");
        };
        let crash_message = &crash.causes[0].message;
        assert_eq!(crash_message.chars().count(), 2000);
        assert!(crash_message.ends_with("[truncated]"));
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/CrashFailureDetailsTest.java:163 CrashFailureDetailsTest.detailedExitConstruction_otherCrash
    #[test]
    fn detailed_exit_construction_other_crash() {
        let detailed_exit_code =
            CrashFailureDetails::detailed_exit_code_for_throwable("IllegalStateException");
        assert_eq!(
            detailed_exit_code.get_exit_code(),
            ExitCode::BLAZE_INTERNAL_ERROR
        );
        let Some(Category::Crash(crash)) = &detailed_exit_code
            .get_failure_detail()
            .expect("detail")
            .category
        else {
            panic!("not a crash");
        };
        assert_eq!(
            crash.oom_cause_category,
            failure_details::crash::OomCauseCategory::None as i32
        );
    }

    /// The causes of `message`'s crash failure detail as (class, message), and its message.
    fn crash_causes(message: &str) -> (Vec<(String, String)>, String) {
        let detail = CrashFailureDetails::for_throwable(message);
        let Some(Category::Crash(crash)) = detail.category else {
            panic!("not a crash: {detail:?}");
        };
        assert_eq!(
            crash.code,
            failure_details::crash::Code::CrashUnknown as i32
        );
        assert_eq!(
            crash.oom_cause_category,
            failure_details::crash::OomCauseCategory::None as i32
        );
        let causes = crash
            .causes
            .into_iter()
            .map(|cause| {
                assert!(cause.stack_trace.is_empty());
                (cause.throwable_class, cause.message)
            })
            .collect();
        (causes, detail.message)
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/CrashFailureDetailsTest.java:45 CrashFailureDetailsTest.nestedThrowables
    // PORT: the stack frame assertions are not applicable (docs/not-ported.md, 2026-12-13 row:
    // Java stack trace elements); the messages, classes and order are checked. The test's
    // exception with a cause is a panic whose text names the class, then its cause after the
    // separator.
    #[test]
    fn nested_throwables() {
        const TEST_EXCEPTION_NAME: &str =
            "com.google.devtools.build.lib.util.CrashFailureDetailsTest$TestException";
        let (causes, message) = crash_causes(&format!(
            "{TEST_EXCEPTION_NAME}: myMessage_A\nCaused by: {TEST_EXCEPTION_NAME}: myMessage_B"
        ));
        assert_eq!(
            message,
            format!(
                "Crashed: ({TEST_EXCEPTION_NAME}) myMessage_A, ({TEST_EXCEPTION_NAME}) myMessage_B"
            )
        );
        assert_eq!(
            causes,
            vec![
                (TEST_EXCEPTION_NAME.to_owned(), "myMessage_A".to_owned()),
                (TEST_EXCEPTION_NAME.to_owned(), "myMessage_B".to_owned()),
            ]
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/util/CrashFailureDetailsTest.java:89 CrashFailureDetailsTest.causeLimit
    #[test]
    fn cause_limit() {
        // This test confirms that at most 5 throwables are recorded.
        let message = ["outer", "inner1", "inner2", "inner3", "inner4", "inner5"]
            .map(|m| format!("IllegalStateException: {m}"))
            .join("\nCaused by: ");
        let (causes, _) = crash_causes(&message);
        assert_eq!(
            causes.iter().map(|(_, m)| m.as_str()).collect::<Vec<_>>(),
            ["outer", "inner1", "inner2", "inner3", "inner4"]
        );
    }

    #[test]
    #[ignore = "not applicable (jvm): a cause chain read from a crash's text has no throwable identity to revisit, so no cycle (CrashFailureDetails.forThrowable PORT)"]
    fn cause_cycle() {}

    #[test]
    #[ignore = "not applicable (root, 2026-12-13, jvm): the stack_trace entries are Java stack trace elements (docs/not-ported.md, 2026-12-13 row)"]
    fn deep_stack() {}

    // Not a Java test: a Skyframe crash with a cause chain (server-5's crash comparison,
    // ~/.cache/blaze/work/server-5/crashcmp4/cfg: a transition stores range(3) where a Label is
    // expected). The message is the one Blaze's panic carries (blaze_skyframe `wrap_crash` around
    // blaze_build_config fragment.rs's panic), with the oracle's key text; the expected failure
    // message is the oracle's (cfg/oracle.failure_detail.txt).
    #[test]
    fn crash_failure_detail_of_a_skyframe_crash_has_a_cause_per_throwable() {
        let key = "BuildConfigurationKey[bd8296935b544f6e2fa013b2dfd819663ae5140dd353dd61ce0dbd1bbdb11be6]";
        let unrecoverable = format!(
            "Unrecoverable error while evaluating node '{key}' (requested by nodes \
             'ConfiguredTargetKey{{label=//tp:leaf, config={key}}}')"
        );
        let not_a_constructor = "class com.google.devtools.build.lib.rules.java.JavaConfiguration \
                                 lacks constructor(BuildOptions)";
        let class_cast = "class net.starlark.java.eval.RangeList cannot be cast to class \
                          com.google.devtools.build.lib.cmdline.Label \
                          (net.starlark.java.eval.RangeList and \
                          com.google.devtools.build.lib.cmdline.Label are in unnamed module of \
                          loader 'app')";
        let (causes, message) = crash_causes(&format!(
            "{unrecoverable}\nCaused by: IllegalStateException: {not_a_constructor}\n\
             Caused by: java.lang.reflect.InvocationTargetException\n\
             Caused by: java.lang.ClassCastException: {class_cast}"
        ));
        assert_eq!(
            causes,
            vec![
                (
                    "java.lang.RuntimeException".to_owned(),
                    unrecoverable.clone()
                ),
                (
                    "java.lang.IllegalStateException".to_owned(),
                    not_a_constructor.to_owned()
                ),
                (
                    "java.lang.reflect.InvocationTargetException".to_owned(),
                    String::new()
                ),
                (
                    "java.lang.ClassCastException".to_owned(),
                    class_cast.to_owned()
                ),
            ]
        );
        assert_eq!(
            message,
            format!(
                "Crashed: (java.lang.RuntimeException) {unrecoverable}, \
                 (java.lang.IllegalStateException) {not_a_constructor}, \
                 (java.lang.reflect.InvocationTargetException) , \
                 (java.lang.ClassCastException) {class_cast}"
            )
        );
    }

    // Not a Java test: a crash without a cause has one throwable.
    #[test]
    fn crash_failure_detail_of_a_crash_without_a_cause_has_one_throwable() {
        assert_eq!(
            crash_causes("IllegalStateException: Profiler already active"),
            (
                vec![(
                    "java.lang.IllegalStateException".to_owned(),
                    "Profiler already active".to_owned()
                )],
                "Crashed: (java.lang.IllegalStateException) Profiler already active".to_owned()
            )
        );
    }

    // Not a Java test: what the text-based chain does with a message that itself contains the
    // separator (CrashFailureDetails.forThrowable PORT). Java would record one throwable with the
    // whole message; the port records a second, a `panic` with the text after the separator.
    #[test]
    fn a_message_containing_the_separator_is_split_there() {
        assert_eq!(
            crash_causes("IllegalStateException: first line\nCaused by: more of the message").0,
            vec![
                (
                    "java.lang.IllegalStateException".to_owned(),
                    "first line".to_owned()
                ),
                ("panic".to_owned(), "more of the message".to_owned()),
            ]
        );
    }

    #[test]
    #[ignore = "not applicable (root, 2026-12-04, jvm): needs OutOfMemoryError: a Rust allocation failure aborts"]
    fn detailed_exit_construction_oom() {}

    #[test]
    #[ignore = "not applicable (root, 2026-12-04, jvm): needs OutOfMemoryError: a Rust allocation failure aborts"]
    fn detailed_exit_construction_wrapped_oom() {}

    #[test]
    #[ignore = "not applicable (root, 2026-12-04, jvm): needs an OOM detector: a Rust allocation failure aborts"]
    fn detail_exit_construction_crash_with_oom_detector_returns_oom_crash() {}
}
