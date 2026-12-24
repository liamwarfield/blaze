//! Port of `lib/exec/local/LocalSpawnRunner.java`.

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use blaze_optdefs::misc::local_execution_options::LocalExecutionOptions;
use blaze_protos::failure_details::{self, FailureDetail, failure_detail, spawn::Code};
use blaze_shell::{JavaFile, SubprocessBuilder, TerminationStatus};
use blaze_util::concurrent::throwable::Throwable;
use blaze_util::profiler::{Profiler, ProfilerTask};
use blaze_util::server_logger::{self, Level};
use blaze_vfs::Path;

use crate::actions::resource_manager::{ResourceManager, ResourcePriority};
use crate::actions::{
    ExecException, ExecKind, POSIX_TIMEOUT_EXIT_CODE, RunfilesTree, Spawn, SpawnMetrics,
    SpawnResult, Status, spawns,
};
use crate::exec::abstract_spawn_strategy::exec_io_exception;
use crate::exec::bin_tools::BinTools;
use crate::exec::local::local_env_provider::LocalEnvProvider;
use crate::exec::runfiles_tree_updater::{RunfilesTreeUpdater, UpdateRunfilesError};
use crate::exec::spawn_runner::{ProgressStatus, SpawnExecutionContext, SpawnRunner};
use crate::runtime::ProcessWrapper;

// Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:83 LocalSpawnRunner.LOCAL_EXEC_ERROR
const LOCAL_EXEC_ERROR: i32 = -1;

// Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:82 LocalSpawnRunner.UNHANDLED_EXCEPTION_MSG
const UNHANDLED_EXCEPTION_MSG: &str = "Unhandled exception running a local spawn";

/// `LocalSpawnRunner.createActionTemp(execRoot)`, overridable as in Java (tests replace it).
pub type ActionTempCreator = Arc<dyn Fn(&Path) -> io::Result<Path> + Send + Sync>;

/// A class that runs local commands. Each request follows state transitions from "parsing" to
/// completion.
// Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:80 LocalSpawnRunner
pub struct LocalSpawnRunner {
    exec_root: Path,
    resource_manager: Arc<ResourceManager>,
    host_name: String,
    local_execution_options: Arc<LocalExecutionOptions>,
    process_wrapper: Option<ProcessWrapper>,
    local_env_provider: Arc<dyn LocalEnvProvider>,
    bin_tools: Arc<BinTools>,
    runfiles_tree_updater: Arc<RunfilesTreeUpdater>,
    action_temp_creator: Option<ActionTempCreator>,
}

impl LocalSpawnRunner {
    /// `new LocalSpawnRunner(execRoot, localExecutionOptions, resourceManager, localEnvProvider,
    /// binTools, processWrapper, runfilesTreeUpdater)`.
    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:101 LocalSpawnRunner.<init>
    pub fn new(
        exec_root: Path,
        local_execution_options: Arc<LocalExecutionOptions>,
        resource_manager: Arc<ResourceManager>,
        local_env_provider: Arc<dyn LocalEnvProvider>,
        bin_tools: Arc<BinTools>,
        process_wrapper: Option<ProcessWrapper>,
        runfiles_tree_updater: Arc<RunfilesTreeUpdater>,
    ) -> LocalSpawnRunner {
        LocalSpawnRunner {
            exec_root,
            process_wrapper,
            local_execution_options,
            host_name: blaze_util::net_util::get_cached_short_host_name(),
            resource_manager,
            local_env_provider,
            bin_tools,
            runfiles_tree_updater,
            action_temp_creator: None,
        }
    }

    /// Overrides `createActionTemp` (Java subclasses override the protected method).
    pub fn with_action_temp_creator(mut self, creator: ActionTempCreator) -> LocalSpawnRunner {
        self.action_temp_creator = Some(creator);
        self
    }

    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:180 LocalSpawnRunner.createActionTemp
    fn create_action_temp(&self, exec_root: &Path) -> io::Result<Path> {
        if let Some(creator) = &self.action_temp_creator {
            return creator(exec_root);
        }
        exec_root.create_temp_directory("local-spawn-runner.")
    }
}

impl SpawnRunner for LocalSpawnRunner {
    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:120 LocalSpawnRunner.getName
    fn get_name(&self) -> String {
        "local".to_string()
    }

    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:125 LocalSpawnRunner.exec
    fn exec(
        &self,
        spawn: &dyn Spawn,
        context: &dyn SpawnExecutionContext,
    ) -> Result<SpawnResult, ExecException> {
        let mut spawn_metrics = SpawnMetrics::for_exec(ExecKind::Local);
        let total_time_stopwatch = Instant::now();
        let setup_time_stopwatch = Instant::now();
        if spawns::should_prefetch_inputs_for_local_execution(spawn) {
            context.prefetch_inputs_and_wait()?;
        }
        spawn_metrics.setup_time_in_ms += to_ms(setup_time_stopwatch.elapsed());

        // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:135 LocalSpawnRunner.exec
        let _c = Profiler::instance().profile(
            ProfilerTask::LOCAL_EXECUTION,
            &spawn.get_resource_owner().get_mnemonic(),
        );
        let owner = spawn.get_resource_owner();
        context.report(ProgressStatus::Scheduling(self.get_name()));

        let queue_stopwatch = Instant::now();
        let handle = self.resource_manager.acquire_resources(
            owner,
            &spawn.get_local_resources()?,
            if context.speculating() {
                ResourcePriority::DynamicStandalone
            } else {
                ResourcePriority::Local
            },
        )?;
        let body: Result<SpawnResult, ExecException> = (|| {
            spawn_metrics.queue_time_in_ms = to_ms(queue_stopwatch.elapsed());
            context.report(ProgressStatus::Executing(self.get_name()));
            if !self.local_execution_options.local_lockfree_output {
                // Without local-lockfree, we grab the lock before running the action, so we can't
                // check for failures while taking the lock.
                context.lock_output_files(0, "", Some(context.get_file_out_err()))?;
            }
            let result = SubprocessHandler::new(
                self,
                spawn,
                context,
                &mut spawn_metrics,
                total_time_stopwatch,
            )
            .run()?;
            if result.exit_code() != 0
                && self.local_execution_options.local_lockfree_output
                && context.speculating()
            {
                // We aren't going to write any output, but we should either abort the remote
                // branch early or let it finish if this error can be ignored. If the latter, this
                // call will throw DynamicInterruptedException.
                context.lock_output_files(
                    result.exit_code(),
                    "",
                    Some(context.get_file_out_err()),
                )?;
            }
            Ok(result)
        })();
        match body {
            Ok(result) => {
                handle.close()?;
                Ok(result)
            }
            Err(e) => {
                // try-with-resources: the handle is closed; its failure would be suppressed.
                let _ = handle.close();
                Err(e)
            }
        }
    }

    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:171 LocalSpawnRunner.canExec
    fn can_exec(&self, spawn: &dyn Spawn) -> bool {
        !spawns::uses_path_mapping(spawn)
    }

    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:176 LocalSpawnRunner.handlesCaching
    fn handles_caching(&self) -> bool {
        false
    }
}

/// `Ints.saturatedCast(duration.toMillis())` (`SpawnMetrics.Builder.toMs`).
// Java: com/google/devtools/build/lib/actions/SpawnMetrics.java:628 SpawnMetrics.Builder.toMs
fn to_ms(duration: Duration) -> i32 {
    duration.as_millis().min(i32::MAX as u128) as i32
}

/// The class of the handler's log records (`Class.getName()` of the nested class).
const SUBPROCESS_HANDLER: &str =
    "com.google.devtools.build.lib.exec.local.LocalSpawnRunner$SubprocessHandler";

/// What `start()` throws: an `ExecException`, or an `IOException` that `runOnce` logs before it
/// leaves the runner (it becomes the strategy's exec failure, [`exec_io_exception`]).
// Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:309 LocalSpawnRunner.SubprocessHandler.start
enum StartError {
    Exec(ExecException),
    Io(Arc<io::Error>),
}

impl From<ExecException> for StartError {
    fn from(e: ExecException) -> StartError {
        StartError::Exec(e)
    }
}

impl From<io::Error> for StartError {
    fn from(e: io::Error) -> StartError {
        StartError::Io(Arc::new(e))
    }
}

// Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:184 LocalSpawnRunner.SubprocessHandler
// PORT: the per-state timing (setState/stateTimes) is not kept: nothing reads it. A bare-name
// grep (`grep -rlw stateTimes`) over the whole pinned source tree finds one file,
// LocalSpawnRunner.java: the field (:193), its get (:292) and its put (:294), all inside
// setState (:287); `currentState` and `stateStartTime` appear only at :191-192 and :289-296,
// and no other file names SubprocessHandler.
struct SubprocessHandler<'a> {
    runner: &'a LocalSpawnRunner,
    spawn: &'a dyn Spawn,
    context: &'a dyn SpawnExecutionContext,
    spawn_metrics: &'a mut SpawnMetrics,
    total_time_stopwatch: Instant,
    /// `context.getId()`, named in every step log line.
    id: i32,
    /// If true, the local subprocess has already started, which means we need to clean up the
    /// output tree once we get interrupted.
    need_cleanup: bool,
}

impl<'a> SubprocessHandler<'a> {
    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:203 LocalSpawnRunner.SubprocessHandler.<init>
    fn new(
        runner: &'a LocalSpawnRunner,
        spawn: &'a dyn Spawn,
        context: &'a dyn SpawnExecutionContext,
        spawn_metrics: &'a mut SpawnMetrics,
        total_time_stopwatch: Instant,
    ) -> SubprocessHandler<'a> {
        blaze_util::check_argument!(!spawn.get_arguments().is_empty());
        let id = context.get_id();
        SubprocessHandler {
            runner,
            spawn,
            context,
            spawn_metrics,
            total_time_stopwatch,
            id,
            need_cleanup: false,
        }
    }

    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:217 LocalSpawnRunner.SubprocessHandler.run
    fn run(&mut self) -> Result<SpawnResult, ExecException> {
        let local_retries_on_crash = self.runner.local_execution_options.local_retries_on_crash;
        if local_retries_on_crash == 0 {
            self.run_once()
        } else {
            let mut attempts = 0;
            loop {
                // Assume that any exceptions from runOnce() come from the Java side of things,
                // not the subprocess, so let them bubble up on first occurrence. In particular, we
                // need this to be true for InterruptedException to ensure that the dynamic
                // scheduler can stop us quickly.
                let retry_stopwatch = Instant::now();
                let result = self.run_once()?;
                if attempts == local_retries_on_crash
                    || !TerminationStatus::crashed(result.exit_code())
                {
                    return Ok(result);
                }
                // The stepLog call at :233.
                self.step_log(
                    Level::Severe,
                    None,
                    &format!(
                        "Retrying crashed subprocess due to exit code {} (attempt {})",
                        result.exit_code(),
                        attempts
                    ),
                );
                // Thread.sleep at :238: an interrupt ends run() with the InterruptedException,
                // with no stepLog line (that line belongs to runOnce).
                blaze_util::concurrent::interruptible_wait::sleep(Duration::from_millis(
                    attempts as u64 * 1000,
                ))
                .map_err(|_| ExecException::Interrupted)?;
                *self
                    .spawn_metrics
                    .retry_time_in_ms
                    .entry(result.exit_code())
                    .or_insert(0) += to_ms(retry_stopwatch.elapsed());
                attempts += 1;
            }
        }
    }

    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:246 LocalSpawnRunner.SubprocessHandler.runOnce
    //
    // A panic in start() is Java's `Error` (:255) or `RuntimeException` (:261), told apart by
    // its payload (blaze_util's Throwable). Both write the stepLog line with the throwable as
    // the cause.
    fn run_once(&mut self) -> Result<SpawnResult, ExecException> {
        let started = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.start()))
        {
            Ok(started) => started,
            Err(payload) => {
                let throwable = Throwable::from_panic(payload);
                self.step_log(
                    Level::Severe,
                    Some(&throwable.message()),
                    UNHANDLED_EXCEPTION_MSG,
                );
                if throwable.is_error() {
                    throwable.rethrow();
                }
                // PORT: Java throws `new RuntimeException(UNHANDLED_EXCEPTION_MSG, e)` here
                // (:263). No panic payload in the tree carries a cause, so the throwable is
                // rethrown unchanged and the wrap's message is not in it.
                throwable.rethrow();
            }
        };
        match started {
            Ok(result) => Ok(result),
            // An interrupted I/O (`InterruptedIOException`) is caught with the interrupt.
            Err(StartError::Exec(ExecException::Interrupted)) => self.interrupted(),
            Err(StartError::Io(e)) if e.kind() == io::ErrorKind::Interrupted => self.interrupted(),
            Err(StartError::Io(e)) => {
                // The stepLog call at :259.
                self.step_log(
                    Level::Severe,
                    Some(&blaze_vfs::java_exception_class::vfs_exception_to_string(
                        &e,
                    )),
                    "Local I/O error",
                );
                Err(exec_io_exception(&e))
            }
            Err(StartError::Exec(e)) => Err(e),
        }
    }

    /// `runOnce`'s interrupt branch: the cleanup, then the log line; the interrupt goes on.
    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:249 LocalSpawnRunner.SubprocessHandler.runOnce
    fn interrupted(&self) -> Result<SpawnResult, ExecException> {
        self.maybe_cleanup_on_interrupt();
        // Logging the exception causes a lot of noise in builds using the dynamic scheduler, and
        // the information is not very interesting, so avoid that.
        // The stepLog call at :253.
        self.step_log(Level::Severe, None, "Interrupted (and cleanup finished)");
        Err(ExecException::Interrupted)
    }

    /// `stepLog(level, cause, fmt, args)`: the formatted message, then the handler's id and
    /// description in parentheses.
    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:268 LocalSpawnRunner.SubprocessHandler.stepLog
    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:273 LocalSpawnRunner.SubprocessHandler.stepLog
    fn step_log(&self, level: Level, cause: Option<&str>, msg: &str) {
        let to_log = format!("{} (#{} {})", msg, self.id, self.desc());
        server_logger::log(level, SUBPROCESS_HANDLER, "stepLog", &to_log, cause);
    }

    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:280 LocalSpawnRunner.SubprocessHandler.desc
    fn desc(&self) -> String {
        let owner = self.spawn.get_resource_owner();
        match owner.get_progress_message() {
            Some(progress_message) => progress_message,
            None => format!("ActionType={}", owner.get_mnemonic()),
        }
    }

    /// The arguments joined by spaces; past 500 chars (UTF-16 units, Java's `length()`) the
    /// first and last 250 with "..." between them. A surrogate pair the cut splits leaves an
    /// unpaired half in Java's string, which the log's encoder writes as '?'; so does this.
    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:299 LocalSpawnRunner.SubprocessHandler.debugCmdString
    fn debug_cmd_string(&self) -> String {
        let cmd = self.spawn.get_arguments().join(" ");
        let units: Vec<u16> = cmd.encode_utf16().collect();
        if units.len() > 500 {
            // Shrink argstr by replacing middle of string with "...".
            let text = |units: &[u16]| -> String {
                char::decode_utf16(units.iter().copied())
                    .map(|c| c.unwrap_or('?'))
                    .collect()
            };
            return format!(
                "{}...{}",
                text(&units[..250]),
                text(&units[units.len() - 250..])
            );
        }
        cmd
    }

    /// Parse the request and run it locally.
    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:309 LocalSpawnRunner.SubprocessHandler.start
    fn start(&mut self) -> Result<SpawnResult, StartError> {
        // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:310 LocalSpawnRunner.SubprocessHandler.start
        // The joined arguments are built only for a level the logger logs.
        if server_logger::is_loggable(Level::Info, SUBPROCESS_HANDLER) {
            server_logger::info(
                SUBPROCESS_HANDLER,
                "start",
                &format!(
                    "starting local subprocess #{}, argv: {}",
                    self.id,
                    self.debug_cmd_string()
                ),
            );
        }

        let runner = self.runner;
        let spawn = self.spawn;
        let context = self.context;
        let exec_root = &runner.exec_root;

        let mut spawn_result_builder = runner.get_spawn_result_builder(context);
        spawn_result_builder.set_executor_hostname(runner.host_name.clone());

        let out_err = context.get_file_out_err();
        let action_type = spawn.get_resource_owner().get_mnemonic();
        if let Some(allowed_local_action) = &runner.local_execution_options.allowed_local_action
            && !allowed_local_action.matches(&action_type)
        {
            // Java writes `(... + actionType + ... + unicodeToInternal(pattern) + "\n")
            // .getBytes(UTF_8)`: the UTF-8 encoding of an internal string. The pattern is a
            // Unicode string (the option's converter compiles `internalToUnicode` of the value).
            // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:326
            let message = format!(
                "Action type {} is not allowed to run locally due to regex filter: {}\n",
                action_type,
                blaze_util::string_encoding::unicode_to_internal(allowed_local_action.pattern())
            );
            out_err.write_err(message.as_bytes())?;
            self.spawn_metrics.total_time_in_ms = to_ms(self.total_time_stopwatch.elapsed());
            return Ok(spawn_result_builder
                .set_status(Status::ExecutionDenied)
                .set_exit_code(LOCAL_EXEC_ERROR)
                .set_failure_detail(make_failure_detail(
                    LOCAL_EXEC_ERROR,
                    Status::ExecutionDenied,
                    &action_type,
                ))
                .set_spawn_metrics(self.spawn_metrics.clone())
                .build());
        }

        self.spawn_metrics.input_files =
            spawn.get_input_files().memoized_flatten_and_get_size() as i64;
        let setup_time_stopwatch = Instant::now();
        let mut runfiles_trees: Vec<Arc<dyn RunfilesTree>> = Vec::new();

        for input in spawn.get_input_files().to_list().iter() {
            if let Some(virtual_action_input) = input.as_virtual_action_input() {
                virtual_action_input.atomically_write_relative_to(exec_root)?;
            } else if input.as_artifact().is_some_and(|a| a.is_runfiles_tree()) {
                let runfiles = context
                    .get_input_metadata_provider()
                    .get_runfiles_metadata(input)
                    .unwrap_or_else(|| {
                        panic!("NullPointerException: no runfiles metadata for {input}")
                    });
                runfiles_trees.push(runfiles.get_runfiles_tree().clone());
            }
        }

        // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:353 LocalSpawnRunner.SubprocessHandler.start
        let updated = {
            let _s = Profiler::instance().profile(ProfilerTask::INFO, "updateRunfiles");
            runner
                .runfiles_tree_updater
                .update_runfiles(&runfiles_trees)
        };
        updated.map_err(|e| match e {
            UpdateRunfilesError::Exec(e) => StartError::Exec(e),
            UpdateRunfilesError::Io(e) => StartError::Io(e),
        })?;

        // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:357 LocalSpawnRunner.SubprocessHandler.start
        self.step_log(Level::Info, None, "running locally");

        let tmp_dir = runner.create_action_temp(exec_root)?;
        // try { ... } finally { tmpDir.deleteTree() } (:362, :467-483): the directory goes on a panic
        // too, and the panic goes on after it.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.run_in_tmp_dir(
                &tmp_dir,
                spawn_result_builder,
                &action_type,
                setup_time_stopwatch,
            )
        }));
        // Delete the temp directory tree, so the next action that this thread executes will get a
        // fresh, empty temp directory.
        if tmp_dir.delete_tree().is_err() {
            // We can't handle this exception in any meaningful way, nor should we, but let's log
            // it.
            // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:476 LocalSpawnRunner.SubprocessHandler.start
            self.step_log(
                Level::Warning,
                None,
                &format!(
                    "failed to delete temp directory '{}'; this might indicate that the action \
                     created subprocesses that didn't terminate and hold files open in that \
                     directory",
                    tmp_dir
                ),
            );
        }
        match result {
            Ok(result) => result,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }

    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:362 LocalSpawnRunner.SubprocessHandler.start
    fn run_in_tmp_dir(
        &mut self,
        tmp_dir: &Path,
        mut spawn_result_builder: crate::actions::SpawnResultBuilder,
        action_type: &str,
        setup_time_stopwatch: Instant,
    ) -> Result<SpawnResult, StartError> {
        let runner = self.runner;
        let spawn = self.spawn;
        let context = self.context;
        let exec_root = &runner.exec_root;
        let out_err = context.get_file_out_err();
        let mut statistics_path: Option<Path> = None;

        let command_tmp_dir = tmp_dir.get_relative_str("work");
        command_tmp_dir.create_directory()?;
        let environment = runner.local_env_provider.rewrite_local_env(
            spawn.get_environment(),
            &runner.bin_tools,
            command_tmp_dir.get_path_string(),
        )?;

        let mut subprocess_builder = SubprocessBuilder::new(context.get_client_env());
        subprocess_builder.set_working_directory(Some(JavaFile::new(exec_root.get_path_string())));
        subprocess_builder
            .set_stdout_file(JavaFile::new(out_err.get_output_path().get_path_string()));
        subprocess_builder
            .set_stderr_file(JavaFile::new(out_err.get_error_path().get_path_string()));
        subprocess_builder.set_env(Some(environment));
        let mut args: Vec<String>;
        if let Some(process_wrapper) = &runner.process_wrapper {
            // If the process wrapper is enabled, we use its timeout feature, which first
            // interrupts the subprocess and only kills it after a grace period so that the
            // subprocess can output a stack trace, test log or similar, which is incredibly
            // helpful for debugging.
            let mut command_line_builder =
                process_wrapper.command_line_builder(spawn.get_arguments().to_vec());
            command_line_builder
                .add_execution_info(spawn.get_execution_info())
                .set_timeout(context.get_timeout());
            let stats = tmp_dir.get_relative_str("stats.out");
            command_line_builder.set_statistics_path(stats.as_fragment().clone());
            statistics_path = Some(stats);
            args = command_line_builder.build();
        } else {
            subprocess_builder.set_timeout_millis(context.get_timeout().to_millis());
            args = spawn.get_arguments().to_vec();
        }
        // SubprocessBuilder does not accept relative paths for the first argument, even though
        // Command does. We sometimes get relative paths here, so we need to handle it.
        let argv0 = JavaFile::new(&args[0]);
        if !argv0.is_absolute() && argv0.get_parent().is_some() {
            args[0] =
                JavaFile::new_child(Some(&JavaFile::new(exec_root.get_path_string())), &args[0])
                    .get_absolute_path();
        }
        subprocess_builder.set_argv(args);
        self.spawn_metrics.setup_time_in_ms += to_ms(setup_time_stopwatch.elapsed());

        spawn_result_builder.set_start_time(SystemTime::now());
        let execution_stopwatch = Instant::now();
        // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:405 LocalSpawnRunner.SubprocessHandler.start
        let process_time_scope = Profiler::instance().profile(
            ProfilerTask::LOCAL_PROCESS_TIME,
            &self.spawn.get_resource_owner().get_mnemonic(),
        );
        self.need_cleanup = true;
        let started = subprocess_builder.start();
        let termination_status = match started {
            Ok(subprocess) => {
                // subprocess.getOutputStream().close()
                drop(subprocess.get_output_stream());
                if subprocess.wait_for().is_err() {
                    subprocess.destroy_and_wait();
                    return Err(ExecException::Interrupted.into());
                }
                let termination_status =
                    TerminationStatus::new(subprocess.exit_value(), subprocess.timedout());
                if blaze_shell::thread_interrupt::interrupted() {
                    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:420 LocalSpawnRunner.SubprocessHandler.start
                    self.step_log(
                        Level::Severe,
                        None,
                        &format!(
                            "Interrupted but didn't throw; status {}",
                            termination_status
                        ),
                    );
                    return Err(ExecException::Interrupted.into());
                }
                drop(process_time_scope);
                termination_status
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                return Err(ExecException::Interrupted.into());
            }
            Err(e) => {
                // The catch clause runs after the try-with-resources scope is closed.
                drop(process_time_scope);
                // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:426 LocalSpawnRunner.SubprocessHandler.start
                let msg = blaze_shell::java_process::java_io_message(&e)
                    .unwrap_or_else(|| "java.io.IOException".to_owned());
                out_err.write_err(
                    format!("Action failed to execute: java.io.IOException: {msg}\n").as_bytes(),
                )?;
                self.spawn_metrics.total_time_in_ms = to_ms(self.total_time_stopwatch.elapsed());
                return Ok(spawn_result_builder
                    .set_status(Status::ExecutionFailed)
                    .set_exit_code(LOCAL_EXEC_ERROR)
                    .set_failure_detail(make_failure_detail(
                        LOCAL_EXEC_ERROR,
                        Status::ExecutionFailed,
                        action_type,
                    ))
                    .set_spawn_metrics(self.spawn_metrics.clone())
                    .build());
            }
        };
        // TODO(b/62588075): Calculate wall time inside commands instead?
        let wall_time = execution_stopwatch.elapsed();
        self.spawn_metrics.execution_wall_time_in_ms = to_ms(wall_time);

        let was_timeout = termination_status.timed_out()
            || (runner.process_wrapper.is_some()
                && SubprocessHandler::was_timeout(context.get_timeout(), wall_time));
        let exit_code = if was_timeout {
            POSIX_TIMEOUT_EXIT_CODE
        } else {
            termination_status.get_raw_exit_code()
        };
        let status = if was_timeout {
            Status::Timeout
        } else if exit_code == 0 {
            Status::Success
        } else {
            Status::NonZeroExit
        };
        spawn_result_builder
            .set_status(status)
            .set_exit_code(exit_code)
            .set_wall_time_in_ms(wall_time.as_millis() as i32);
        if status != Status::Success {
            spawn_result_builder.set_failure_detail(make_failure_detail(
                exit_code,
                status,
                action_type,
            ));
        }
        if let Some(statistics_path) = &statistics_path {
            spawn_result_builder.set_resource_usage_from_proto(statistics_path)?;
        }
        self.spawn_metrics.total_time_in_ms = to_ms(self.total_time_stopwatch.elapsed());
        spawn_result_builder.set_spawn_metrics(self.spawn_metrics.clone());
        Ok(spawn_result_builder.build())
    }

    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:486 LocalSpawnRunner.SubprocessHandler.wasTimeout
    fn was_timeout(timeout: blaze_util::java_duration::JavaDuration, wall_time: Duration) -> bool {
        // wallTime.compareTo(timeout) > 0: a negative timeout is always exceeded.
        !timeout.is_zero() && blaze_util::java_duration::JavaDuration::from(wall_time) > timeout
    }

    /// Clean up any known side-effects that the running spawn may have had on the output tree.
    ///
    /// This is supposed to leave the output tree as it was right after the action executor
    /// created the output directories for the spawn, which means that any outputs have to be
    /// deleted but any top-level directory for tree artifacts has to be kept behind (and empty).
    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:498 LocalSpawnRunner.SubprocessHandler.maybeCleanupOnInterrupt
    fn maybe_cleanup_on_interrupt(&self) {
        if !self.runner.local_execution_options.local_lockfree_output {
            // If we don't allow lockfree executions of local subprocesses, there is no need to
            // clean up anything: we would have already locked the output tree upfront, so we "own"
            // it.
            return;
        }
        if !self.need_cleanup {
            // If the subprocess has not yet started, there is no need to worry about checking
            // on-disk state.
            return;
        }

        for output in self.spawn.get_output_files() {
            // PORT: context.getPathResolver() is ArtifactPathResolver.IDENTITY outside of action
            // file systems: an output's path is the exec root joined with its exec path.
            let path = self.runner.exec_root.get_relative(output.get_exec_path());
            if path.exists() {
                // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:514 LocalSpawnRunner.SubprocessHandler.maybeCleanupOnInterrupt
                self.step_log(
                    Level::Info,
                    None,
                    &format!("Clearing output {} after interrupt", path),
                );
                let deleted = if output.as_artifact().is_some_and(|a| a.is_tree_artifact()) {
                    path.delete_trees_below()
                } else {
                    path.delete_tree()
                };
                if let Err(e) = deleted {
                    // Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:522 LocalSpawnRunner.SubprocessHandler.maybeCleanupOnInterrupt
                    self.step_log(
                        Level::Severe,
                        Some(&blaze_vfs::java_exception_class::vfs_exception_to_string(
                            &e,
                        )),
                        &format!("Cannot delete local output {} after interrupt", path),
                    );
                }
            }
        }
    }
}

// Java: com/google/devtools/build/lib/exec/local/LocalSpawnRunner.java:528 LocalSpawnRunner.makeFailureDetail
fn make_failure_detail(exit_code: i32, status: Status, action_type: &str) -> FailureDetail {
    let mut spawn_failure = failure_details::Spawn::default();
    match status {
        Status::Success => {
            panic!("AssertionError: makeFailureDetail() called with Status == SUCCESS")
        }
        Status::NonZeroExit => {
            spawn_failure.code = Code::NonZeroExit as i32;
            spawn_failure.spawn_exit_code = exit_code;
        }
        Status::Timeout => spawn_failure.code = Code::Timeout as i32,
        Status::OutOfMemory => spawn_failure.code = Code::OutOfMemory as i32,
        Status::ExecutionFailed => spawn_failure.code = Code::ExecutionFailed as i32,
        Status::ExecutionFailedCatastrophically => {
            spawn_failure.code = Code::ExecutionFailed as i32;
            spawn_failure.catastrophic = true;
        }
        Status::ExecutionDenied => spawn_failure.code = Code::ExecutionDenied as i32,
        Status::ExecutionDeniedCatastrophically => {
            spawn_failure.code = Code::ExecutionDenied as i32;
            spawn_failure.catastrophic = true;
        }
        Status::RemoteCacheFailed => spawn_failure.code = Code::RemoteCacheFailed as i32,
    }
    FailureDetail {
        message: format!("local spawn failed for {action_type}"),
        category: Some(failure_detail::Category::Spawn(spawn_failure)),
    }
}
