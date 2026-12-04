//! `ThreadDumpModule`: a `BlazeModule` that dumps the state of all threads periodically
//! (`--experimental_enable_thread_dump`), to `<output_base>/server/thread_dumps/`.
//!
//! The dumps are written by `blaze_util::thread_dumper` (Blaze's threads and their Rust stacks
//! in the JDK's plain-text format; the frames are a declared deviation, see that module) and
//! grouped by `blaze_util::thread_dump_analyzer`, as Java does.
// Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:56 ThreadDumpModule

use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use blaze_buildtool::buildtool::action_execution_inactivity_watchdog::ActionExecutionInactivityEvent;
use blaze_buildtool::buildtool::build_result::BuildToolLogCollection;
use blaze_events::EventHandler;
use blaze_optdefs::command::common_command_options::CommonCommandOptions;
use blaze_optdefs::misc::build_event_protocol_options::BuildEventProtocolOptions;
use blaze_protos::failure_details::FailureDetail;
use blaze_vfs::{Path, PathFragment};
use parking_lot::Mutex;

use crate::command_environment::CommandEnvironment;
use crate::exit_code::{DetailedExitCode, ExitCode};
use crate::module::AbruptExitException;
use crate::profiler_init::{
    BuildEventArtifactInstrumentationOutput, InstrumentationOutput, LocalInstrumentationOutput,
};

/// The module's running task, shared with its subscriber and with [`build_complete`].
static TASK: Mutex<Option<Arc<ThreadDumpTask>>> = Mutex::new(None);

/// `ThreadDumpModule`.
// Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:56 ThreadDumpModule
#[derive(Default)]
pub struct ThreadDumpModule;

impl ThreadDumpModule {
    // Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:64 ThreadDumpModule.beforeCommand
    pub fn before_command(&self, env: &CommandEnvironment) -> Result<(), AbruptExitException> {
        let Some(command_options) = env.get_options().get_options::<CommonCommandOptions>() else {
            return Ok(());
        };
        if !command_options.enable_thread_dump {
            return Ok(());
        }

        if command_options.thread_dump_interval.is_zero()
            && command_options
                .thread_dump_action_execution_inactivity_duration
                .is_zero()
        {
            env.get_reporter().handle(&blaze_events::Event::warn(
                "--experimental_enable_thread_dump is set, but \
                 --experimental_thread_dump_interval and \
                 --experimental_thread_dump_action_execution_inactivity_duration are 0. No \
                 thread dumps will be written.",
            ));
            return Ok(());
        }

        // newUploader(env, bepOptions): the "local" strategy's (and, before RemoteModule's
        // beforeCommand has run, every strategy's) LocalFilesArtifactUploader, whose startUpload
        // is EMPTY_UPLOAD (see profiler_init::BuildEventArtifactInstrumentationOutput).
        // ThreadDumpModule precedes RemoteModule in the module list.
        // Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:100 ThreadDumpModule.newUploader
        let streaming_uploads = env
            .get_options()
            .get_options::<BuildEventProtocolOptions>()
            .is_some_and(|o| o.streaming_log_file_uploads);

        let output_base_relative_dump_directory = prepare_dump_directory(env)?;
        let thread_dump_task = ThreadDumpTask::start(
            std::process::id() as i64,
            output_base_relative_dump_directory,
            env.get_output_base().clone(),
            command_options.thread_dump_action_execution_inactivity_duration,
            command_options.thread_dump_interval,
            streaming_uploads,
            crate::commands::info::items::server_runtime_version(env),
            command_options.redirect_local_instrumentation_output_writes,
            env.get_reporter().clone(),
        );
        let old_thread_dump_task = TASK.lock().replace(thread_dump_task.clone());
        assert!(
            old_thread_dump_task.is_none(),
            "java.lang.IllegalStateException"
        );

        env.get_event_bus().register(Arc::new(ThreadDumpSubscriber {
            task: thread_dump_task,
        }));
        Ok(())
    }

    /// Defensively shut down in case we failed to do so under normal operation.
    // Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:160 ThreadDumpModule.afterCommand
    pub fn after_command(&self) {
        shutdown(None);
    }
}

// Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:108 ThreadDumpModule.prepareDumpDirectory
fn prepare_dump_directory(env: &CommandEnvironment) -> Result<PathFragment, AbruptExitException> {
    let runtime = env.get_runtime();
    let server_directory = runtime.get_server_directory();
    let dump_directory = server_directory.get_child("thread_dumps");
    let prepared = dump_directory
        .delete_tree()
        .and_then(|()| dump_directory.create_directory_and_parents());
    if prepared.is_err() {
        return Err(create_abrupt_exit_exception(
            "Failed to setup thread dump directory",
        ));
    }
    Ok(dump_directory.relative_to(env.get_output_base()))
}

/// `DetailedExitCode.of(LOCAL_ENVIRONMENTAL_ERROR, FailureDetail(message))`; the cause is not
/// part of the message.
// Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:122 ThreadDumpModule.createAbruptExitException
fn create_abrupt_exit_exception(message: &str) -> AbruptExitException {
    AbruptExitException::new(DetailedExitCode::of_exit_code(
        ExitCode::LOCAL_ENVIRONMENTAL_ERROR,
        FailureDetail {
            message: message.to_owned(),
            category: None,
        },
    ))
}

/// `ThreadDumpModule.buildComplete(BuildCompleteEvent)`: stops the task and lists the dumps in
/// the build's tool logs. Its subscriber was registered in `beforeCommand`, before
/// BuildSummaryStatsModule's, so it runs first (the oracle's `buildToolLogs` lists the dumps
/// before `command.profile.gz`).
// Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:145 ThreadDumpModule.buildComplete
pub fn build_complete(logs: &mut BuildToolLogCollection) {
    shutdown(Some(logs));
}

// Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:150 ThreadDumpModule.shutdown
fn shutdown(build_tool_log_collection: Option<&mut BuildToolLogCollection>) {
    // We might get concurrent call to shutdown (via afterCommand).
    let thread_dump_task = TASK.lock().take();
    if let Some(thread_dump_task) = thread_dump_task {
        thread_dump_task.shutdown(build_tool_log_collection);
    }
}

/// The `@Subscribe` methods of [`ThreadDumpModule`] other than `buildComplete`.
struct ThreadDumpSubscriber {
    task: Arc<ThreadDumpTask>,
}

impl blaze_events::EventBus for ThreadDumpSubscriber {
    fn post(&self, event: Arc<dyn blaze_events::Postable>) {
        let event: &dyn std::any::Any = event.as_ref();
        // Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:138 ThreadDumpModule.onActionExecutionInactivityEvent
        if let Some(event) = event.downcast_ref::<ActionExecutionInactivityEvent>() {
            self.task.on_action_execution_inactivity_event(event);
        }
    }
}

/// A request to the task's executor thread.
enum Request {
    /// `scheduledExecutor.schedule(this, 0, MILLISECONDS)`.
    RunNow,
    /// `scheduledExecutor.shutdownNow()`.
    Shutdown,
}

/// What [`ThreadDumpTask::run`] keeps between dumps.
struct TaskState {
    instrumentation_outputs: Vec<InstrumentationOutput>,
    /// `lastDumpAt`, in milliseconds since the epoch (`Instant.EPOCH` at first).
    last_dump_at_millis: i64,
}

// Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:165 ThreadDumpModule.ThreadDumpTask
struct ThreadDumpTask {
    pid: i64,
    output_base_relative_dump_directory: PathFragment,
    output_base: Path,
    thread_dump_action_execution_inactivity_duration: Duration,
    streaming_uploads: bool,
    runtime_version: String,
    /// `--redirect_local_instrumentation_output_writes`, warned about on `reporter` for each
    /// dump (`InstrumentationOutputFactory.createInstrumentationOutput`).
    redirect_local_instrumentation_output_writes: bool,
    reporter: Arc<blaze_events::Reporter>,
    state: Mutex<TaskState>,
    requests: Mutex<Option<mpsc::Sender<Request>>>,
    executor: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl ThreadDumpTask {
    /// The constructor: `Executors.newSingleThreadScheduledExecutor()` and, for a non-zero
    /// interval, `scheduleAtFixedRate(this, interval, interval)`.
    ///
    /// PORT: the executor is one thread that runs the fixed-rate dumps and the requests of
    /// [`Self::on_action_execution_inactivity_event`] in order, one at a time, as Java's
    /// single-thread scheduled executor does (a late fixed-rate run starts at once, never two
    /// at the same time). Its name is Blaze's (Java's default thread factory numbers its pools
    /// across the JVM).
    // Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:177 ThreadDumpModule.ThreadDumpTask.<init>
    fn start(
        pid: i64,
        output_base_relative_dump_directory: PathFragment,
        output_base: Path,
        thread_dump_action_execution_inactivity_duration: Duration,
        thread_dump_interval: Duration,
        streaming_uploads: bool,
        runtime_version: String,
        redirect_local_instrumentation_output_writes: bool,
        reporter: Arc<blaze_events::Reporter>,
    ) -> Arc<ThreadDumpTask> {
        let (sender, receiver) = mpsc::channel();
        let task = Arc::new(ThreadDumpTask {
            pid,
            output_base_relative_dump_directory,
            output_base,
            thread_dump_action_execution_inactivity_duration,
            streaming_uploads,
            runtime_version,
            redirect_local_instrumentation_output_writes,
            reporter,
            state: Mutex::new(TaskState {
                instrumentation_outputs: Vec::new(),
                last_dump_at_millis: 0,
            }),
            requests: Mutex::new(Some(sender)),
            executor: Mutex::new(None),
        });
        let period = (!thread_dump_interval.is_zero())
            .then(|| Duration::from_millis(thread_dump_interval.as_millis() as u64));
        let runner = task.clone();
        let handle = std::thread::Builder::new()
            .name("thread-dump-executor".to_owned())
            .spawn(move || runner.executor_loop(receiver, period))
            .unwrap_or_else(|e| panic!("OutOfMemoryError: unable to create native thread: {e}"));
        *task.executor.lock() = Some(handle);
        task
    }

    fn executor_loop(&self, receiver: mpsc::Receiver<Request>, period: Option<Duration>) {
        let start = Instant::now();
        let mut next_periodic = period.map(|p| start + p);
        loop {
            let request = match next_periodic {
                Some(at) => {
                    match receiver.recv_timeout(at.saturating_duration_since(Instant::now())) {
                        Ok(request) => Some(request),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                None => match receiver.recv() {
                    Ok(request) => Some(request),
                    Err(_) => return,
                },
            };
            match request {
                Some(Request::Shutdown) => return,
                Some(Request::RunNow) => self.run(),
                None => {
                    self.run();
                    // scheduleAtFixedRate: the next run is due one period after the last one
                    // was due.
                    next_periodic = next_periodic.zip(period).map(|(at, p)| at + p);
                }
            }
        }
    }

    // Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:200 ThreadDumpModule.ThreadDumpTask.run
    fn run(&self) {
        let mut bos = Vec::new();
        {
            let _sc = blaze_util::profiler::Profiler::instance().profile_info("Dumping threads");
            if let Err(e) = blaze_util::thread_dumper::dump_threads(&mut bos, &self.runtime_version)
            {
                // logger.atWarning().withCause(e).log("Failed to dump threads.")
                blaze_util::server_logger::warning(
                    "com.google.devtools.build.lib.runtime.ThreadDumpModule$ThreadDumpTask",
                    "run",
                    "Failed to dump threads.",
                    Some(&format!("java.io.IOException: {e}")),
                );
            }
        }

        let formatted_time =
            format_time(blaze_events::blaze_clock::instance().current_time_millis());
        let dump_output = self
            .create_thread_dump_output(&format!("thread_dump.{}.{}.txt", self.pid, formatted_time));
        let mut analyzer = blaze_util::thread_dump_analyzer::ThreadDumpAnalyzer::new();
        {
            let _sc =
                blaze_util::profiler::Profiler::instance().profile_info("Analyzing thread dump");
            let result = dump_output
                .create_output_stream()
                .and_then(|mut out| analyzer.analyze_to(&mut bos.as_slice(), &mut out));
            if let Err(e) = result {
                blaze_util::server_logger::warning(
                    "com.google.devtools.build.lib.runtime.ThreadDumpModule$ThreadDumpTask",
                    "run",
                    "Failed to analyze threads.",
                    Some(&format!("java.io.IOException: {e}")),
                );
            }
        }
        let mut state = self.state.lock();
        state.instrumentation_outputs.push(dump_output);

        state.last_dump_at_millis = blaze_events::blaze_clock::instance().current_time_millis();
    }

    // Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:229 ThreadDumpModule.ThreadDumpTask.shouldDumpForActionExecutionInactivity
    fn should_dump_for_action_execution_inactivity(
        &self,
        event: &ActionExecutionInactivityEvent,
    ) -> bool {
        if self
            .thread_dump_action_execution_inactivity_duration
            .is_zero()
        {
            return false;
        }

        let duration_millis = self
            .thread_dump_action_execution_inactivity_duration
            .as_millis() as i64;
        let now = blaze_events::blaze_clock::instance().current_time_millis();
        let last_action_completed_at = event
            .last_action_completed_at
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        // now.isBefore(lastActionCompletedAt.plus(duration))
        if now < last_action_completed_at + duration_millis {
            return false;
        }

        // now.isAfter(lastDumpAt.plus(duration))
        now > self.state.lock().last_dump_at_millis + duration_millis
    }

    // Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:243 ThreadDumpModule.ThreadDumpTask.onActionExecutionInactivityEvent
    fn on_action_execution_inactivity_event(&self, event: &ActionExecutionInactivityEvent) {
        if self.should_dump_for_action_execution_inactivity(event)
            && let Some(sender) = self.requests.lock().as_ref()
        {
            let _ = sender.send(Request::RunNow);
        }
    }

    // Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:249 ThreadDumpModule.ThreadDumpTask.shutdown
    fn shutdown(&self, build_tool_log_collection: Option<&mut BuildToolLogCollection>) {
        // shutdownNow(): queued runs are dropped; a running dump finishes (awaitTermination).
        if let Some(sender) = self.requests.lock().take() {
            let _ = sender.send(Request::Shutdown);
        }
        {
            let _sc =
                blaze_util::profiler::Profiler::instance().profile_info("Joining dump thread");
            if let Some(handle) = self.executor.lock().take() {
                let _ = handle.join();
            }
        }

        if let Some(logs) = build_tool_log_collection {
            for output in &self.state.lock().instrumentation_outputs {
                output.publish(logs);
            }
        }

        // uploader.release(): the local uploader holds nothing.
    }

    // Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:266 ThreadDumpModule.ThreadDumpTask.createThreadDumpOutput
    fn create_thread_dump_output(&self, name: &str) -> InstrumentationOutput {
        if self.streaming_uploads {
            return InstrumentationOutput::BuildEventArtifact(
                BuildEventArtifactInstrumentationOutput::new(name),
            );
        }
        // createInstrumentationOutput(name, dir.getRelative(name), OUTPUT_BASE, env, reporter,
        // null, null, createParent=true): Bazel has no redirecting builder.
        // Java: com/google/devtools/build/lib/runtime/InstrumentationOutputFactory.java:128 InstrumentationOutputFactory.createInstrumentationOutput
        if self.redirect_local_instrumentation_output_writes {
            self.reporter.handle(&blaze_events::Event::warn(
                "Redirecting to write Instrumentation Output on a different machine is not \
                 supported. Defaulting to writing output locally.",
            ));
        }
        InstrumentationOutput::Local(LocalInstrumentationOutput::new(
            name,
            self.output_base.get_relative(
                &self
                    .output_base_relative_dump_directory
                    .get_relative_str(name),
            ),
            None,
            None,
            None,
            true,
        ))
    }
}

/// `DateTimeFormatter.ofPattern("yyyyMMddHHmmss")` of `Instant.ofEpochMilli(millis)` in UTC.
// Java: com/google/devtools/build/lib/runtime/ThreadDumpModule.java:58 ThreadDumpModule.TIME_FORMAT
fn format_time(millis: i64) -> String {
    let secs = millis.div_euclid(1000);
    let (year, month, day) = blaze_util::thread_dumper::civil_from_days(secs.div_euclid(86_400));
    let sod = secs.rem_euclid(86_400);
    format!(
        "{year:04}{month:02}{day:02}{:02}{:02}{:02}",
        sod / 3600,
        (sod / 60) % 60,
        sod % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_time_is_utc_seconds() {
        // 2026-12-04T00:34:17.999Z
        assert_eq!(format_time(1_796_344_457_999), "20261204003417");
    }
}
