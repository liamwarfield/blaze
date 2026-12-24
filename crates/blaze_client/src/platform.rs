//! Port of `src/main/cpp/blaze_util.cc`, `blaze_util_posix.cc`, `blaze_util_linux.cc`,
//! `get_self_path_linux.cc` and `option_processor_unix.cc` (the Linux paths the client uses).
//!
//! The module is not called `blaze_util` to avoid clashing with the `blaze_util` crate.

use std::ffi::CStr;

use blaze_util::string_encoding::{internal_to_platform, latin1_encode};

use crate::util::errors::{errno, get_last_error_string, strerror};
use crate::util::exit_code;
use crate::util::file::{get_cwd, make_canonical, make_directories_path, read_file};
use crate::util::logging::{self, LogLevel, LoggingDetail, bazel_die, bazel_log};
use crate::util::md5::Md5Digest;
use crate::util::numbers::strto32;
use crate::util::path::{Path, dirname, join_path, make_absolute};
use crate::util::strings::{cstr, from_platform_bytes};

const BLAZE_UTIL_H: &str = "src/main/cpp/blaze_util.h";
const BLAZE_UTIL_POSIX_CC: &str = "src/main/cpp/blaze_util_posix.cc";
const BLAZE_UTIL_LINUX_CC: &str = "src/main/cpp/blaze_util_linux.cc";
const GET_SELF_PATH_LINUX_CC: &str = "src/main/cpp/get_self_path_linux.cc";

// ---------------------------------------------------------------------------------------------
// blaze_util.cc / blaze_util.h

// Java: src/main/cpp/blaze_util.cc:46 kServerPidFile
pub const K_SERVER_PID_FILE: &str = "server.pid.txt";

// Java: src/main/cpp/blaze_util.cc:48 kPostShutdownGracePeriodSeconds
pub const K_POST_SHUTDOWN_GRACE_PERIOD_SECONDS: u32 = 60;

// Java: src/main/cpp/blaze_util.cc:50 kPostKillGracePeriodSeconds
pub const K_POST_KILL_GRACE_PERIOD_SECONDS: u32 = 10;

// Java: src/main/cpp/blaze_util.cc:139 AbsolutePathFromFlag
// PORT: blaze_options::rc::option_processor::ClientEnvironment::absolute_path_from_flag is the
// same function over an injected environment; this one reads the process state like the C++.
pub fn absolute_path_from_flag(value: &str) -> String {
    if value.is_empty() {
        get_cwd()
    } else if let Some(rest) = value.strip_prefix('~') {
        join_path(&get_home_dir(), rest)
    } else {
        make_absolute(value)
    }
}

// Java: src/main/cpp/blaze_util.cc:224 SetDebugLog
pub fn set_debug_log(detail: LoggingDetail) {
    if detail == LoggingDetail::Debug {
        logging::set_logging_detail(LoggingDetail::Debug, Some(Box::new(std::io::stderr())));
    } else {
        logging::set_logging_detail(detail, None);
        // PORT: absl log threshold handling skipped (no absl in Blaze).
    }
}

// Java: src/main/cpp/blaze_util.cc:250 IsRunningWithinTest
pub fn is_running_within_test() -> bool {
    exists_env("TEST_TMPDIR")
}

// Java: src/main/cpp/blaze_util.cc:252 GetOOMFilePath
pub fn get_oom_file_path(output_base: &Path) -> Path {
    output_base.get_relative("blaze_oomed")
}

// Java: src/main/cpp/blaze_util.cc:256 GetAbruptExitFilePath
pub fn get_abrupt_exit_file_path(output_base: &Path) -> Path {
    output_base.get_relative("exit_code_to_use_on_abrupt_exit")
}

// Java: src/main/cpp/blaze_util.cc:149 LogWait
fn log_wait(elapsed_seconds: u32, wait_seconds: u32) {
    crate::signal_handler::sig_print(
        format!(
            "WARNING: Waiting for server process to terminate (waited {} seconds, waiting at \
             most {})\n",
            elapsed_seconds, wait_seconds
        )
        .as_bytes(),
    );
}

// Java: src/main/cpp/blaze_util.cc:157 SignalHandlerGuard
/// Install a signal handler and restore the previous handler after the scope ends.
struct SignalHandlerGuard {
    sig: libc::c_int,
    previous_handler: libc::sighandler_t,
}

impl SignalHandlerGuard {
    fn new(sig: libc::c_int, handler: extern "C" fn(libc::c_int)) -> Self {
        // SAFETY: installs an async-signal-safe handler (it stores to an atomic).
        let previous_handler = unsafe { libc::signal(sig, handler as libc::sighandler_t) };
        SignalHandlerGuard {
            sig,
            previous_handler,
        }
    }
}

impl Drop for SignalHandlerGuard {
    fn drop(&mut self) {
        // SAFETY: restores the handler signal() returned.
        unsafe { libc::signal(self.sig, self.previous_handler) };
    }
}

// Java: src/main/cpp/blaze_util.cc:172 interrupted_during_await_termination
static INTERRUPTED_DURING_AWAIT_TERMINATION: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

// Java: src/main/cpp/blaze_util.cc:174 SignalHandlerDuringAwaitTermination
extern "C" fn signal_handler_during_await_termination(_signal: libc::c_int) {
    INTERRUPTED_DURING_AWAIT_TERMINATION.store(true, std::sync::atomic::Ordering::SeqCst);
}

// Java: src/main/cpp/blaze_util.cc:178 AwaitServerProcessTermination
/// Wait for the specified process to terminate (polling `VerifyServerProcess`) for at most
/// `wait_seconds`. Returns true if the process terminated.
pub fn await_server_process_termination(pid: i32, output_base: &Path, wait_seconds: u32) -> bool {
    let st = get_milliseconds_monotonic();
    let first_seconds: u32 = 5;
    let mut logged_first = false;
    let second_seconds: u32 = 10;
    let mut logged_second = false;
    let third_seconds: u32 = 30;
    let mut logged_third = false;

    // b/428029833: Install signal handlers to make sure the server process is killed upon
    // interruption.
    INTERRUPTED_DURING_AWAIT_TERMINATION.store(false, std::sync::atomic::Ordering::SeqCst);
    let _sigint_handler_guard =
        SignalHandlerGuard::new(libc::SIGINT, signal_handler_during_await_termination);
    let _sigterm_handler_guard =
        SignalHandlerGuard::new(libc::SIGTERM, signal_handler_during_await_termination);
    let _sigquit_handler_guard =
        SignalHandlerGuard::new(libc::SIGQUIT, signal_handler_during_await_termination);

    while verify_server_process(pid, output_base) {
        if INTERRUPTED_DURING_AWAIT_TERMINATION.load(std::sync::atomic::Ordering::SeqCst) {
            return false;
        }
        try_sleep(100);
        let elapsed_millis = get_milliseconds_monotonic() - st;
        if !logged_first && elapsed_millis > first_seconds as u64 * 1000 {
            log_wait(first_seconds, wait_seconds);
            logged_first = true;
        }
        if !logged_second && elapsed_millis > second_seconds as u64 * 1000 {
            log_wait(second_seconds, wait_seconds);
            logged_second = true;
        }
        if !logged_third && elapsed_millis > third_seconds as u64 * 1000 {
            log_wait(third_seconds, wait_seconds);
            logged_third = true;
        }
        if elapsed_millis > wait_seconds as u64 * 1000 {
            crate::signal_handler::sig_print(
                format!(
                    "INFO: Waited {} seconds for server process (pid={}) to terminate.\n",
                    wait_seconds, pid
                )
                .as_bytes(),
            );
            return false;
        }
    }
    true
}

// Java: src/main/cpp/blaze_util.h:111 EnvVarAction
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvVarAction {
    Unset,
    Set,
}

// Java: src/main/cpp/blaze_util.h:114 EnvVarValue
/// What WithEnvVar should do with an environment variable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvVarValue {
    /// What should be done with the given variable.
    pub action: EnvVarAction,
    /// The value of the variable; ignored if action == UNSET.
    pub value: String,
}

impl EnvVarValue {
    pub fn new(action: EnvVarAction, value: impl Into<String>) -> Self {
        EnvVarValue {
            action,
            value: value.into(),
        }
    }
}

// Java: src/main/cpp/blaze_util.h:131 WithEnvVars
/// While this object is alive, the environment variables are set (or unset) as given; the
/// previous values are restored when it is dropped.
pub struct WithEnvVars {
    old_values: std::collections::BTreeMap<String, EnvVarValue>,
}

impl WithEnvVars {
    // Java: src/main/cpp/blaze_util.cc:264 WithEnvVars::SetEnvVars
    fn set_env_vars(vars: &std::collections::BTreeMap<String, EnvVarValue>) {
        for (name, value) in vars {
            // SAFETY: the client calls this on its main thread before exec'ing the server, as
            // the C++ does; no other thread reads the environment then.
            unsafe {
                match value.action {
                    EnvVarAction::Unset => unset_env(name),
                    EnvVarAction::Set => set_env(name, &value.value),
                }
            }
        }
    }

    // Java: src/main/cpp/blaze_util.cc:281 WithEnvVars::WithEnvVars
    pub fn new(vars: &std::collections::BTreeMap<String, EnvVarValue>) -> Self {
        let mut old_values = std::collections::BTreeMap::new();
        for name in vars.keys() {
            if exists_env(name) {
                old_values.insert(
                    name.clone(),
                    EnvVarValue::new(EnvVarAction::Set, get_env(name)),
                );
            } else {
                old_values.insert(name.clone(), EnvVarValue::new(EnvVarAction::Unset, ""));
            }
        }
        Self::set_env_vars(vars);
        WithEnvVars { old_values }
    }
}

impl Drop for WithEnvVars {
    // Java: src/main/cpp/blaze_util.cc:293 WithEnvVars::~WithEnvVars
    fn drop(&mut self) {
        Self::set_env_vars(&self.old_values);
    }
}

// Java: src/main/cpp/blaze_util.h:142 DurationMillis
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DurationMillis {
    pub millis: u64,
}

impl DurationMillis {
    // Java: src/main/cpp/blaze_util.h:148 DurationMillis::DurationMillis
    pub fn new(start: u64, end: u64) -> Self {
        DurationMillis {
            millis: Self::compute_duration(start, end),
        }
    }

    // Java: src/main/cpp/blaze_util.h:151 DurationMillis::operator+=
    pub fn add_assign(&mut self, other: &DurationMillis) {
        self.millis += other.millis;
    }

    // Java: src/main/cpp/blaze_util.h:157 DurationMillis::ComputeDuration
    fn compute_duration(start: u64, end: u64) -> u64 {
        if end < start {
            bazel_log(
                LogLevel::Warning,
                BLAZE_UTIL_H,
                159,
                format!("Invalid duration: start={}, end={}", start, end),
            );
            return 0;
        }
        end - start
    }
}

// ---------------------------------------------------------------------------------------------
// blaze_util_posix.cc

// Java: src/main/cpp/blaze_util_posix.cc:255 GetProcessIdAsString
pub fn get_process_id_as_string() -> String {
    std::process::id().to_string()
}

// Java: src/main/cpp/blaze_util_posix.cc:257 GetHomeDir
pub fn get_home_dir() -> String {
    get_path_env("HOME")
}

// Java: src/main/cpp/blaze_util_posix.cc:259 GetJavaBinaryUnderJavabase
pub fn get_java_binary_under_javabase() -> String {
    "bin/java".to_string()
}

// Java: src/main/cpp/blaze_util_posix.cc:261 Which
pub fn which(executable: &str) -> String {
    let path = get_path_env("PATH");
    if path.is_empty() {
        return String::new();
    }
    for piece in path.split(':') {
        let piece = if piece.is_empty() { "." } else { piece };
        let candidate = join_path(piece, executable);
        let c = cstr(&candidate);
        // SAFETY: c is NUL-terminated; file_stat is a valid out-parameter.
        let ok = unsafe {
            let mut file_stat: libc::stat = std::mem::zeroed();
            libc::access(c.as_ptr(), libc::X_OK) == 0
                && libc::stat(c.as_ptr(), &mut file_stat) == 0
                && (file_stat.st_mode & libc::S_IFMT) == libc::S_IFREG
        };
        if ok {
            return candidate;
        }
    }
    String::new()
}

// Java: src/main/cpp/blaze_util_posix.cc:362 kListSeparator
pub const K_LIST_SEPARATOR: char = ':';

// Java: src/main/cpp/blaze_util_posix.cc:364 SymlinkDirectories
pub fn symlink_directories(target: &Path, link: &Path) -> bool {
    let t = cstr(&target.as_native_path());
    let l = cstr(&link.as_native_path());
    // SAFETY: both are NUL-terminated.
    unsafe { libc::symlink(t.as_ptr(), l.as_ptr()) == 0 }
}

// Java: src/main/cpp/blaze_util_posix.cc:509 GetHashedBaseDir
pub fn get_hashed_base_dir(root: &Path, hashable: &str) -> Path {
    let mut digest = Md5Digest::new();
    // The C++ hashes the raw bytes of the path.
    digest.update(&latin1_encode(hashable));
    digest.finish();
    root.get_relative(&digest.string())
}

// Java: src/main/cpp/blaze_util_posix.cc:518 CreateSecureDirectory
pub fn create_secure_directory(path: &Path) {
    if !make_directories_path(path, 0o755) {
        let err = get_last_error_string();
        bazel_die(
            exit_code::LOCAL_ENVIRONMENTAL_ERROR,
            BLAZE_UTIL_POSIX_CC,
            524,
            format!("mkdir('{}'): {}", path.as_printable_path(), err),
        );
    }

    // The path already exists.
    // Check ownership and mode, and verify that it is a directory.
    let c = cstr(&path.as_native_path());
    // SAFETY: zeroed stat is a valid out-parameter; c is NUL-terminated.
    let mut fileinfo: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::lstat(c.as_ptr(), &mut fileinfo) } < 0 {
        let err = get_last_error_string();
        bazel_die(
            exit_code::LOCAL_ENVIRONMENTAL_ERROR,
            BLAZE_UTIL_POSIX_CC,
            533,
            format!("lstat('{}'): {}", path.as_printable_path(), err),
        );
    }

    // SAFETY: geteuid has no preconditions.
    if fileinfo.st_uid != unsafe { libc::geteuid() } {
        bazel_die(
            exit_code::LOCAL_ENVIRONMENTAL_ERROR,
            BLAZE_UTIL_POSIX_CC,
            538,
            format!("'{}' is not owned by me", path.as_printable_path()),
        );
    }

    if (fileinfo.st_mode & 0o022) != 0 {
        let new_mode = fileinfo.st_mode & !0o022;
        // SAFETY: c is NUL-terminated.
        if unsafe { libc::chmod(c.as_ptr(), new_mode) } < 0 {
            bazel_die(
                exit_code::LOCAL_ENVIRONMENTAL_ERROR,
                BLAZE_UTIL_POSIX_CC,
                545,
                format!(
                    "'{}' has mode {}, chmod to {} failed",
                    path.as_printable_path(),
                    fileinfo.st_mode & 0o7777,
                    new_mode
                ),
            );
        }
    }

    // SAFETY: as above.
    if unsafe { libc::stat(c.as_ptr(), &mut fileinfo) } < 0 {
        let err = get_last_error_string();
        bazel_die(
            exit_code::LOCAL_ENVIRONMENTAL_ERROR,
            BLAZE_UTIL_POSIX_CC,
            554,
            format!("stat('{}'): {}", path.as_printable_path(), err),
        );
    }

    if (fileinfo.st_mode & libc::S_IFMT) != libc::S_IFDIR {
        bazel_die(
            exit_code::LOCAL_ENVIRONMENTAL_ERROR,
            BLAZE_UTIL_POSIX_CC,
            559,
            format!("'{}' is not a directory", path.as_printable_path()),
        );
    }

    exclude_path_from_backup(path);
}

// Java: src/main/cpp/blaze_util_posix.cc:565 GetEnv
pub fn get_env(name: &str) -> String {
    let c = cstr(name);
    // SAFETY: getenv returns NULL or a NUL-terminated string owned by the environment.
    unsafe {
        let result = libc::getenv(c.as_ptr());
        if result.is_null() {
            String::new()
        } else {
            from_platform_bytes(CStr::from_ptr(result).to_bytes())
        }
    }
}

// Java: src/main/cpp/blaze_util_posix.cc:570 GetPathEnv
pub fn get_path_env(name: &str) -> String {
    get_env(name)
}

// Java: src/main/cpp/blaze_util_posix.cc:572 ExistsEnv
pub fn exists_env(name: &str) -> bool {
    let c = cstr(name);
    // SAFETY: getenv has no preconditions beyond a NUL-terminated name.
    unsafe { !libc::getenv(c.as_ptr()).is_null() }
}

// Java: src/main/cpp/blaze_util_posix.cc:574 SetEnv
/// # Safety
/// Mutates the process environment: no other thread may read or write it concurrently.
pub unsafe fn set_env(name: &str, value: &str) {
    // SAFETY: forwarded to the caller.
    unsafe { std::env::set_var(internal_to_platform(name), internal_to_platform(value)) }
}

// Java: src/main/cpp/blaze_util_posix.cc:578 UnsetEnv
/// # Safety
/// Mutates the process environment: no other thread may read or write it concurrently.
pub unsafe fn unset_env(name: &str) {
    // SAFETY: forwarded to the caller.
    unsafe { std::env::remove_var(internal_to_platform(name)) }
}

// Java: src/main/cpp/blaze_util_posix.cc:322 ExecuteProgram
fn execute_program(exe: &Path, args_vector: &[String], _run_in_user_cgroup: bool) -> ! {
    bazel_log(
        LogLevel::Info,
        file!(),
        line!(),
        format!(
            "Invoking binary {} in {}",
            exe.as_printable_path(),
            get_cwd()
        ),
    );

    // TODO(jmmv): This execution does not respect any settings we might apply to the server
    // process with ConfigureDaemonProcess when executed in the background as a daemon.
    let argv: Vec<std::ffi::CString> = args_vector.iter().map(|a| cstr(a)).collect();
    let mut argv_ptrs: Vec<*const libc::c_char> = argv.iter().map(|a| a.as_ptr()).collect();
    argv_ptrs.push(std::ptr::null());
    let path = cstr(&exe.as_native_path());
    // SAFETY: path and every argv entry are NUL-terminated and outlive the call; argv_ptrs is
    // NULL-terminated.
    unsafe { libc::execv(path.as_ptr(), argv_ptrs.as_ptr()) };
    let err = get_last_error_string();
    bazel_die(
        exit_code::INTERNAL_ERROR,
        file!(),
        line!(),
        format!("execv of '{}' failed: {}", exe.as_printable_path(), err),
    );
}

/// Replaces the current process with the given executable (the `run` command's ExecRequest),
/// with the environment `env` (see [`exec_request_environment`]).
///
/// PORT: `ExecuteProgram`'s `execv` with the process environment becomes `execve` with `env`,
/// the block the C++ client's environment holds at that point.
// Java: src/main/cpp/blaze_util_posix.cc:349 ExecuteRunRequest
pub fn execute_run_request(exe: &Path, run_request_args: &[String], env: &[Vec<u8>]) -> ! {
    bazel_log(
        LogLevel::Info,
        file!(),
        line!(),
        format!(
            "Invoking binary {} in {}",
            exe.as_printable_path(),
            get_cwd()
        ),
    );

    let argv: Vec<std::ffi::CString> = run_request_args.iter().map(|a| cstr(a)).collect();
    let mut argv_ptrs: Vec<*const libc::c_char> = argv.iter().map(|a| a.as_ptr()).collect();
    argv_ptrs.push(std::ptr::null());
    // Every entry is cut at its first NUL already (exec_request_environment, or `environ`).
    let envp: Vec<std::ffi::CString> = env
        .iter()
        .map(|e| std::ffi::CString::new(c_str_bytes(e)).unwrap_or_default())
        .collect();
    let mut envp_ptrs: Vec<*const libc::c_char> = envp.iter().map(|e| e.as_ptr()).collect();
    envp_ptrs.push(std::ptr::null());
    let path = cstr(&exe.as_native_path());
    // SAFETY: path and every argv and envp entry are NUL-terminated and outlive the call; both
    // arrays are NULL-terminated.
    unsafe { libc::execve(path.as_ptr(), argv_ptrs.as_ptr(), envp_ptrs.as_ptr()) };
    let err = get_last_error_string();
    bazel_die(
        exit_code::INTERNAL_ERROR,
        file!(),
        line!(),
        format!("execv of '{}' failed: {}", exe.as_printable_path(), err),
    );
}

// Java: src/main/cpp/blaze_util_posix.cc:343 ExecuteServerJvm
/// Replaces the current process with the server (`exec-server`, `RunServerMode`).
pub fn execute_server_jvm(exe: &Path, server_jvm_args: &[String], run_in_user_cgroup: bool) -> ! {
    execute_program(exe, server_jvm_args, run_in_user_cgroup)
}

// Java: src/main/cpp/blaze_util_platform.h:183 BlazeServerStartup
// Java: src/main/cpp/blaze_util_posix.cc:367 SocketBlazeServerStartup
/// Notifies the client about the death of the server process by keeping a socket open in the
/// server. If the server dies for any reason, the socket will be closed, which can be detected
/// by the client.
pub struct SocketBlazeServerStartup {
    fd: libc::c_int,
}

impl SocketBlazeServerStartup {
    // Java: src/main/cpp/blaze_util_posix.cc:376 SocketBlazeServerStartup::SocketBlazeServerStartup
    fn new(fd: libc::c_int) -> Self {
        SocketBlazeServerStartup { fd }
    }

    // Java: src/main/cpp/blaze_util_posix.cc:380 SocketBlazeServerStartup::IsStillAlive
    pub fn is_still_alive(&self) -> bool {
        let mut pfd = libc::pollfd {
            fd: self.fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let mut result;
        loop {
            // SAFETY: one valid pollfd, timeout 0.
            result = unsafe { libc::poll(&mut pfd, 1, 0) };
            if !(result < 0 && errno() == libc::EINTR) {
                break;
            }
        }
        // Timeout (0): server is still alive. Whether it's an error or pfd.revents & POLLHUP > 0,
        // we assume child is dead.
        result == 0
    }
}

impl Drop for SocketBlazeServerStartup {
    // Java: src/main/cpp/blaze_util_posix.cc:378 SocketBlazeServerStartup::~SocketBlazeServerStartup
    fn drop(&mut self) {
        // SAFETY: fd is the socket this object owns.
        unsafe { libc::close(self.fd) };
    }
}

/// `CharPP(const vector<string>&)`: a NULL-terminated array of C strings.
struct CharPP {
    _strings: Vec<std::ffi::CString>,
    ptrs: Vec<*mut libc::c_char>,
}

impl CharPP {
    // Java: src/main/cpp/blaze_util_posix.cc:269 CharPP::CharPP
    fn from_args(args: &[String]) -> Self {
        let strings: Vec<std::ffi::CString> = args.iter().map(|a| cstr(a)).collect();
        Self::from_cstrings(strings)
    }

    // Java: src/main/cpp/blaze_util_posix.cc:279 CharPP::CharPP
    fn from_env(env: &std::collections::BTreeMap<String, EnvVarValue>) -> Self {
        let mut strings = Vec::new();
        for (var, value) in env {
            match value.action {
                EnvVarAction::Set => strings.push(cstr(&format!("{}={}", var, value.value))),
                EnvVarAction::Unset => {}
            }
        }
        Self::from_cstrings(strings)
    }

    fn from_cstrings(strings: Vec<std::ffi::CString>) -> Self {
        let mut ptrs: Vec<*mut libc::c_char> = strings
            .iter()
            .map(|s| s.as_ptr() as *mut libc::c_char)
            .collect();
        ptrs.push(std::ptr::null_mut());
        CharPP {
            _strings: strings,
            ptrs,
        }
    }

    // Java: src/main/cpp/blaze_util_posix.cc:309 CharPP::get
    fn get(&self) -> *const *mut libc::c_char {
        self.ptrs.as_ptr()
    }
}

// Java: src/main/cpp/blaze_util_linux.cc:183 ConfigureDaemonProcess
/// Sets platform-specific attributes for the creation of the daemon process. Returns zero on
/// success or -1 on error.
fn configure_daemon_process(
    _attrp: &mut libc::posix_spawnattr_t,
    _options: &crate::startup_options::StartupOptions,
) -> i32 {
    // No interesting platform-specific details to configure on this platform.
    0
}

// Java: src/main/cpp/blaze_util_linux.cc:189 WriteSystemSpecificProcessIdentifier
pub fn write_system_specific_process_identifier(server_dir: &Path, server_pid: i32) {
    let pid_string = server_pid.to_string();

    let Some(start_time) = get_start_time(&pid_string) else {
        bazel_die(
            exit_code::LOCAL_ENVIRONMENTAL_ERROR,
            BLAZE_UTIL_LINUX_CC,
            195,
            format!(
                "Cannot get start time of process {}: {}",
                pid_string,
                get_last_error_string()
            ),
        );
    };

    let start_time_file = server_dir.get_relative("server.starttime");
    if !crate::util::file::write_file_path(&latin1_encode(&start_time), &start_time_file, 0o644) {
        bazel_die(
            exit_code::LOCAL_ENVIRONMENTAL_ERROR,
            BLAZE_UTIL_LINUX_CC,
            202,
            format!(
                "Cannot write start time in server dir {}: {}",
                server_dir.as_printable_path(),
                get_last_error_string()
            ),
        );
    }
}

// Java: src/main/cpp/blaze_util_posix.cc:408 ExecuteDaemon
/// Starts the server process as a daemon through `<binaries_dir>/daemonize`. Returns the server's
/// pid and the object that tells whether the server is still alive.
pub fn execute_daemon(
    exe: &Path,
    args_vector: &[String],
    env: &std::collections::BTreeMap<String, EnvVarValue>,
    daemon_output: &Path,
    daemon_output_append: bool,
    binaries_dir: &Path,
    server_dir: &Path,
    options: &crate::startup_options::StartupOptions,
) -> (i32, SocketBlazeServerStartup) {
    let pid_file = server_dir.get_relative(K_SERVER_PID_FILE);
    let daemonize = binaries_dir.get_relative("daemonize").as_native_path();

    let mut daemonize_args: Vec<String> = vec![
        "daemonize".to_string(),
        "-l".to_string(),
        daemon_output.as_native_path(),
        "-p".to_string(),
        pid_file.as_native_path(),
    ];
    if daemon_output_append {
        daemonize_args.push("-a".to_string());
    }
    if !options.cgroup_parent.is_empty() {
        daemonize_args.push("-c".to_string());
        daemonize_args.push(options.cgroup_parent.clone());
    }
    if options.run_in_user_cgroup {
        daemonize_args.push("-s".to_string());
        daemonize_args.push(
            server_dir
                .get_relative("systemd-wrapper.sh")
                .as_native_path(),
        );
    }
    daemonize_args.push("--".to_string());
    daemonize_args.push(exe.as_native_path());
    daemonize_args.extend(args_vector.iter().cloned());

    let mut fds: [libc::c_int; 2] = [-1, -1];
    // SAFETY: fds is a valid array of two ints.
    if unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, fds.as_mut_ptr()) } != 0 {
        bazel_die(
            exit_code::INTERNAL_ERROR,
            BLAZE_UTIL_POSIX_CC,
            442,
            format!("socket creation failed: {}", get_last_error_string()),
        );
    }

    // SAFETY: the posix_spawn objects are initialized before use and destroyed after.
    unsafe {
        let mut file_actions: libc::posix_spawn_file_actions_t = std::mem::zeroed();
        if libc::posix_spawn_file_actions_init(&mut file_actions) != 0 {
            bazel_die(
                exit_code::INTERNAL_ERROR,
                BLAZE_UTIL_POSIX_CC,
                448,
                format!(
                    "Failed to create posix_spawn_file_actions: {}",
                    get_last_error_string()
                ),
            );
        }
        if libc::posix_spawn_file_actions_addclose(&mut file_actions, fds[0]) != 0 {
            bazel_die(
                exit_code::INTERNAL_ERROR,
                BLAZE_UTIL_POSIX_CC,
                453,
                format!(
                    "Failed to modify posix_spawn_file_actions: {}",
                    get_last_error_string()
                ),
            );
        }

        let mut attrp: libc::posix_spawnattr_t = std::mem::zeroed();
        if libc::posix_spawnattr_init(&mut attrp) != 0 {
            bazel_die(
                exit_code::INTERNAL_ERROR,
                BLAZE_UTIL_POSIX_CC,
                460,
                format!(
                    "Failed to create posix_spawnattr: {}",
                    get_last_error_string()
                ),
            );
        }
        if configure_daemon_process(&mut attrp, options) == -1 {
            bazel_die(
                exit_code::INTERNAL_ERROR,
                BLAZE_UTIL_POSIX_CC,
                464,
                format!(
                    "Failed to modify posix_spawnattr: {}",
                    get_last_error_string()
                ),
            );
        }

        let mut transient_pid: libc::pid_t = 0;
        let daemonize_c = cstr(&daemonize);
        let argv = CharPP::from_args(&daemonize_args);
        let envp = CharPP::from_env(env);
        if libc::posix_spawn(
            &mut transient_pid,
            daemonize_c.as_ptr(),
            &file_actions,
            &attrp,
            argv.get(),
            envp.get(),
        ) != 0
        {
            bazel_die(
                exit_code::INTERNAL_ERROR,
                BLAZE_UTIL_POSIX_CC,
                471,
                format!(
                    "Failed to execute JVM via {}: {}",
                    daemonize,
                    get_last_error_string()
                ),
            );
        }
        libc::close(fds[1]);

        libc::posix_spawnattr_destroy(&mut attrp);
        libc::posix_spawn_file_actions_destroy(&mut file_actions);

        // Wait for daemonize to exit. This guarantees that the pid file exists.
        let mut status: libc::c_int = 0;
        if libc::waitpid(transient_pid, &mut status, 0) == -1 {
            bazel_die(
                exit_code::INTERNAL_ERROR,
                BLAZE_UTIL_POSIX_CC,
                483,
                format!("waitpid failed: {}", get_last_error_string()),
            );
        }
        if !libc::WIFEXITED(status) || libc::WEXITSTATUS(status) != libc::EXIT_SUCCESS {
            bazel_die(
                exit_code::INTERNAL_ERROR,
                BLAZE_UTIL_POSIX_CC,
                487,
                format!("daemonize didn't exit cleanly: {}", get_last_error_string()),
            );
        }
    }

    // std::ifstream pid_reader(pid_file); pid_reader >> server_pid;
    let Some(contents) = read_file(&pid_file.as_native_path(), 0) else {
        let err = get_last_error_string();
        bazel_die(
            exit_code::INTERNAL_ERROR,
            BLAZE_UTIL_POSIX_CC,
            494,
            format!("Failed to open {}: {}", pid_file.as_printable_path(), err),
        );
    };
    let Some(server_pid) = istream_read_int(&contents) else {
        bazel_die(
            exit_code::INTERNAL_ERROR,
            BLAZE_UTIL_POSIX_CC,
            500,
            format!("Failed to read pid from: {}", pid_file.as_printable_path()),
        );
    };

    write_system_specific_process_identifier(server_dir, server_pid);

    (server_pid, SocketBlazeServerStartup::new(fds[0]))
}

/// `std::istream >> int`: skips leading whitespace, reads an optionally signed decimal number;
/// fails if there is none or it does not fit an `int`.
fn istream_read_int(bytes: &[u8]) -> Option<i32> {
    let mut i = 0;
    // isspace() in the "C" locale: space, \t, \n, \v, \f, \r.
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let start = i;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let digits_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == digits_start {
        return None;
    }
    std::str::from_utf8(&bytes[start..i])
        .ok()?
        .parse::<i32>()
        .ok()
}

// Java: src/main/cpp/blaze_util_posix.cc:580 WarnIfStartedFromDesktop
pub fn warn_if_started_from_desktop() -> bool {
    false
}

// Java: src/main/cpp/blaze_util_posix.cc:582 SetupStdStreams
pub fn setup_std_streams() {
    // Set non-buffered output mode for stderr/stdout. The server already line-buffers messages
    // where it makes sense, so there's no need to do set line-buffering here. On the other hand
    // the server sometimes sends binary output (when for example a query returns results as
    // proto), in which case we must not perform line buffering on the client side. So turn off
    // buffering here completely.
    // These are C stdio's streams, through which the server's output is written
    // (WriteToStdOutErr). PORT: Rust's own stdout (used by the client for its few direct
    // outputs, and by the in-process server) stays line-buffered and is flushed explicitly where
    // it matters.
    // SAFETY: setvbuf on glibc's standard streams before any output through them.
    unsafe {
        crate::util::file::setvbuf_unbuffered_std_streams();
    }

    // Ensure we have three open fds.  Otherwise we can end up with bizarre things like stdout
    // going to the lock file, etc.
    let dev_null = cstr("/dev/null");
    // SAFETY: fcntl/open on standard descriptors and a NUL-terminated path.
    unsafe {
        if libc::fcntl(libc::STDIN_FILENO, libc::F_GETFL) == -1 {
            libc::open(dev_null.as_ptr(), libc::O_RDONLY);
        }
        if libc::fcntl(libc::STDOUT_FILENO, libc::F_GETFL) == -1 {
            libc::open(dev_null.as_ptr(), libc::O_WRONLY);
        }
        if libc::fcntl(libc::STDERR_FILENO, libc::F_GETFL) == -1 {
            libc::open(dev_null.as_ptr(), libc::O_WRONLY);
        }
    }
}

// Java: src/main/cpp/blaze_util_platform.h:211 LockHandle
pub type LockHandle = libc::c_int;

// Java: src/main/cpp/blaze_util_platform.h:213 LockMode
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockMode {
    Shared,
    Exclusive,
}

// Java: src/main/cpp/blaze_util_posix.cc:623 TryLock
fn try_lock(fd: libc::c_int, mode: LockMode, name: &str) -> bool {
    // SAFETY: zeroed flock is valid.
    let mut lock: libc::flock = unsafe { std::mem::zeroed() };
    let l_type = if mode == LockMode::Shared {
        libc::F_RDLCK
    } else {
        libc::F_WRLCK
    };
    lock.l_type = l_type as libc::c_short;
    // Locking is advisory, so any range works as long as it overlaps with the ones requested by
    // other processes.
    lock.l_whence = libc::SEEK_SET as libc::c_short;
    lock.l_start = 0;
    lock.l_len = 1;
    // Prefer OFD locks when available. POSIX locks can be lost "accidentally" due to any close()
    // on the lock file, and are not reliably preserved across execve() on Linux, which we need
    // for --batch mode.
    // SAFETY: fd is open; lock is a valid flock.
    if unsafe { libc::fcntl(fd, libc::F_OFD_SETLK, &lock as *const libc::flock) } == 0 {
        return true;
    }
    let e = errno();
    if e != libc::EINVAL {
        if e != libc::EACCES && e != libc::EAGAIN {
            bazel_die(
                exit_code::LOCAL_ENVIRONMENTAL_ERROR,
                BLAZE_UTIL_POSIX_CC,
                639,
                format!(
                    "fcntl failed for {} lock: {}",
                    name,
                    get_last_error_string()
                ),
            );
        }
        return false;
    }
    // Fall back to POSIX locks on EINVAL.
    // SAFETY: as above.
    if unsafe { libc::fcntl(fd, libc::F_SETLK, &lock as *const libc::flock) } == 0 {
        return true;
    }
    let e = errno();
    if e != libc::EACCES && e != libc::EAGAIN {
        bazel_die(
            exit_code::LOCAL_ENVIRONMENTAL_ERROR,
            BLAZE_UTIL_POSIX_CC,
            650,
            format!(
                "fctnl failed for {} lock: {}",
                name,
                get_last_error_string()
            ),
        );
    }
    false
}

// Java: src/main/cpp/blaze_util_posix.cc:656 StillExists
fn still_exists(fd: libc::c_int, name: &str) -> bool {
    // SAFETY: zeroed stat is a valid out-parameter; fd is open.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd, &mut st) } < 0 {
        bazel_die(
            exit_code::LOCAL_ENVIRONMENTAL_ERROR,
            BLAZE_UTIL_POSIX_CC,
            659,
            format!(
                "fstat failed for {} lock: {}",
                name,
                get_last_error_string()
            ),
        );
    }
    st.st_nlink > 0
}

// Java: src/main/cpp/blaze_util_posix.cc:665 ReadOwnerInformation
fn read_owner_information(fd: libc::c_int, name: &str) -> Vec<u8> {
    // Assume that 4KB are sufficient to fit the owner information.
    let mut buffer = vec![0u8; 4096];
    // SAFETY: buffer has 4096 bytes; fd is open.
    let mut r = unsafe {
        libc::pread(
            fd,
            buffer.as_mut_ptr() as *mut libc::c_void,
            buffer.len(),
            0,
        )
    };
    if r < 0 {
        bazel_log(
            LogLevel::Warning,
            BLAZE_UTIL_POSIX_CC,
            670,
            format!(
                "pread failed for {} lock: {}",
                name,
                get_last_error_string()
            ),
        );
        r = 0;
    }
    buffer.truncate(r as usize);
    buffer
}

fn fd_write(fd: libc::c_int, s: &[u8]) {
    // SAFETY: s is a valid buffer; fd is open.
    unsafe {
        libc::write(fd, s.as_ptr() as *const libc::c_void, s.len());
    }
}

// Java: src/main/cpp/blaze_util_posix.cc:677 WriteOwnerInformation
fn write_owner_information(fd: libc::c_int) {
    // SAFETY: fd is open.
    unsafe {
        let _ = libc::ftruncate(fd, 0);
        libc::lseek(fd, 0, libc::SEEK_SET);
    }
    // Locking is advisory, so it doesn't matter that this may overflow the locked range.
    fd_write(
        fd,
        format!("pid={}\nowner=client\n", std::process::id()).as_bytes(),
    );
    let cwd = get_cwd();
    fd_write(fd, &latin1_encode(&format!("cwd={}\n", cwd)));
    // SAFETY: ttyname returns NULL or a NUL-terminated static buffer.
    let tty = unsafe { libc::ttyname(libc::STDIN_FILENO) };
    if !tty.is_null() {
        // SAFETY: tty is a valid C string.
        let tty = unsafe { CStr::from_ptr(tty) };
        let mut line = b"tty=".to_vec();
        line.extend_from_slice(tty.to_bytes());
        line.push(b'\n');
        fd_write(fd, &line);
    }
}

// Java: src/main/cpp/blaze_util_posix.cc:692 AcquireLock
pub fn acquire_lock(
    name: &str,
    path: &Path,
    mode: LockMode,
    batch_mode: bool,
    block: bool,
) -> (LockHandle, DurationMillis) {
    let start_time = get_milliseconds_monotonic();
    let mut multiple_attempts = false;
    let mut owner: Vec<u8> = Vec::new();
    // PORT: no Java counterpart (one process per command: the client holds the lock for the
    // whole command, blaze.rs:570). Whether this wait already preempted the lock holder.
    let mut preempted = false;

    loop {
        let mut flags = libc::O_CREAT
            | if mode == LockMode::Shared {
                libc::O_RDONLY
            } else {
                libc::O_RDWR
            };
        // Keep server from inheriting a useless fd if we are not in batch mode.
        if !batch_mode {
            flags |= libc::O_CLOEXEC;
        }

        let c = cstr(&path.as_native_path());
        // SAFETY: c is NUL-terminated.
        let fd = unsafe { libc::open(c.as_ptr(), flags, 0o644 as libc::c_uint) };
        if fd < 0 {
            bazel_die(
                exit_code::LOCAL_ENVIRONMENTAL_ERROR,
                BLAZE_UTIL_POSIX_CC,
                709,
                format!("open failed for {} lock: {}", name, get_last_error_string()),
            );
        }

        // Attempt to take the lock.
        if try_lock(fd, mode, name) {
            // Check that the lock file was not concurrently deleted.
            if still_exists(fd, name) {
                // If taking an exclusive lock, identify ourselves in the lock file. The contents
                // are printed for human consumption when another client fails to take the lock,
                // but not parsed otherwise.
                if mode == LockMode::Exclusive {
                    write_owner_information(fd);
                }
                // If we succeeded on the first try, report zero wait time to avoid unnecessary
                // noise in the logs. We are interested in how long it took for other commands to
                // complete, not how fast acquiring a lock is.
                let end_time = get_milliseconds_monotonic();
                let wait_time = if multiple_attempts {
                    DurationMillis::new(start_time, end_time)
                } else {
                    DurationMillis::default()
                };
                return (fd, wait_time);
            }
        }

        // Someone else holds the lock. Obtain the identity of the current lock owner and print it
        // out.
        let new_owner = read_owner_information(fd, name);
        if new_owner != owner {
            owner = new_owner;
            bazel_log(
                LogLevel::User,
                BLAZE_UTIL_POSIX_CC,
                739,
                format!(
                    "Another command holds the {} lock: \n{}",
                    name,
                    from_platform_bytes(&owner)
                ),
            );
            if block {
                bazel_log(
                    LogLevel::User,
                    BLAZE_UTIL_POSIX_CC,
                    742,
                    "Waiting for it to complete...",
                );
            }
        }

        // PORT: no Java counterpart (one process per command: the client holds the lock for the
        // whole command, blaze.rs:570). Java's server interrupts a running `--preemptible`
        // command when another command arrives, before that command waits for the server's
        // command lock (GrpcServerImpl.java:578, CommandManager.java:71
        // preemptEligibleCommands). In-process the running command is the lock holder: it is
        // interrupted (SIGUSR2, which its cancel thread turns into the command thread's
        // interrupt) once per wait, and only when the holder named by the lock file published
        // itself as preemptible ([`PreemptibleMarker`]).
        if mode == LockMode::Exclusive && !preempted {
            let marker = std::fs::read_to_string(preemptible_marker_path(path).as_native_path());
            if let Some(pid) = preemption_target(&owner, marker.ok().as_deref(), process_start_time)
            {
                preempted = true;
                bazel_log(
                    LogLevel::Info,
                    file!(),
                    line!(),
                    format!("Preempting the preemptible command of pid={pid}"),
                );
                // SAFETY: plain system call; the pid names the lock holder (see preemption_target).
                unsafe { libc::kill(pid, libc::SIGUSR2) };
            }
        }

        if !block {
            bazel_die(
                exit_code::LOCK_HELD_NOBLOCK_FOR_LOCK,
                BLAZE_UTIL_POSIX_CC,
                748,
                format!(
                    "Exiting because the {} lock is held and --noblock_for_lock was given.",
                    name
                ),
            );
        }

        multiple_attempts = true;

        // SAFETY: fd is open.
        unsafe { libc::close(fd) };
        // PORT: in the default (server in process) mode this poll also stands for the server's
        // command lock (BlazeCommandDispatcher.java:253 `commandLock.wait(500)`, woken at once by
        // the finishing command's `commandLock.notify()`, :336): a waiting command starts up to
        // 500 ms after the lock is released, where the oracle's server starts it at once (timing
        // only; root's ruling, 2026-12-13). With --batch it is the oracle's own poll.
        try_sleep(500);
    }
}

/// The file beside the lock at `lock_path` in which an in-process `--preemptible` command
/// publishes itself ([`PreemptibleMarker`]).
// PORT: no Java counterpart (one process per command: the client holds the lock for the whole command, blaze.rs:570)
pub(crate) fn preemptible_marker_path(lock_path: &Path) -> Path {
    Path::new(&format!("{}.preemptible", lock_path.as_native_path()))
}

/// The start time of process `pid` (field 22 of `/proc/<pid>/stat`, in clock ticks since boot),
/// which tells a process from a later one that reuses its pid.
fn process_start_time(pid: i32) -> Option<u64> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command name (field 2) is in parentheses and may contain spaces.
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(19)?.parse().ok()
}

/// The marker of an in-process `--preemptible` command: its pid and start time, beside the
/// output base lock it holds, removed when the command ends (on drop). A marker left by a
/// holder that was killed is harmless: a waiting client signals only the pid that the lock file
/// names, with the same start time ([`preemption_target`]).
///
/// In Bazel the running command is preempted by the server (GrpcServerImpl.java:578), which
/// knows it from its `RunRequest` (`preemptible`); here the waiting client needs to learn it
/// from the holder.
// PORT: no Java counterpart (one process per command: the client holds the lock for the whole command, blaze.rs:570)
pub(crate) struct PreemptibleMarker {
    path: Path,
}

impl PreemptibleMarker {
    /// Writes the marker beside `lock_path` (atomically: a temporary file renamed into place).
    /// `None`, logged, if it cannot be written: the command then runs as a command that is not
    /// preemptible.
    pub(crate) fn publish(lock_path: &Path) -> Option<PreemptibleMarker> {
        let pid = std::process::id() as i32;
        let path = preemptible_marker_path(lock_path);
        let result = (|| {
            let start_time = process_start_time(pid).ok_or_else(|| {
                std::io::Error::other(format!("cannot read the start time of pid {pid}"))
            })?;
            let tmp = format!("{}.tmp.{pid}", path.as_native_path());
            std::fs::write(&tmp, format!("pid={pid}\nstarttime={start_time}\n"))?;
            std::fs::rename(&tmp, path.as_native_path()).inspect_err(|_| {
                let _ = std::fs::remove_file(&tmp);
            })
        })();
        match result {
            Ok(()) => Some(PreemptibleMarker { path }),
            Err(e) => {
                bazel_log(
                    LogLevel::Info,
                    file!(),
                    line!(),
                    format!(
                        "Cannot write {}: {e}; the command is not preemptible",
                        path.as_native_path()
                    ),
                );
                None
            }
        }
    }
}

impl Drop for PreemptibleMarker {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.path.as_native_path());
    }
}

/// The pid a client waiting for a lock preempts: the pid named by the lock file's owner
/// information (`pid=N`, first line, as `WriteOwnerInformation` writes it), if the marker
/// names the same pid and that process has the start time the marker records. `None` in every
/// other case (no marker, a marker of another or an earlier process, a pid reused since).
fn preemption_target(
    owner: &[u8],
    marker: Option<&str>,
    start_time_of: impl Fn(i32) -> Option<u64>,
) -> Option<i32> {
    let owner = std::str::from_utf8(owner).ok()?;
    let owner_pid: i32 = owner.lines().next()?.strip_prefix("pid=")?.parse().ok()?;
    let mut marker_pid: Option<i32> = None;
    let mut marker_start_time: Option<u64> = None;
    for line in marker?.lines() {
        if let Some(v) = line.strip_prefix("pid=") {
            marker_pid = v.parse().ok();
        } else if let Some(v) = line.strip_prefix("starttime=") {
            marker_start_time = v.parse().ok();
        }
    }
    if owner_pid <= 0 || marker_pid? != owner_pid {
        return None;
    }
    if start_time_of(owner_pid)? != marker_start_time? {
        return None;
    }
    Some(owner_pid)
}

// Java: src/main/cpp/blaze_util_posix.cc:759 ReleaseLock
pub fn release_lock(lock_handle: LockHandle) {
    // SAFETY: lock_handle is an fd returned by acquire_lock.
    unsafe { libc::close(lock_handle) };
}

// Java: src/main/cpp/blaze_util_posix.cc:764 KillServerProcess
/// Kills the server's process group with SIGKILL and waits for it to die. Returns true (the C++
/// dies instead of returning false).
pub fn kill_server_process(pid: i32, output_base: &Path) -> bool {
    // Kill the process and make sure it's dead before proceeding.
    crate::util::errors::set_errno(0);
    // SAFETY: plain system call.
    if unsafe { libc::killpg(pid, libc::SIGKILL) } == -1 {
        bazel_die(
            exit_code::LOCAL_ENVIRONMENTAL_ERROR,
            BLAZE_UTIL_POSIX_CC,
            768,
            format!(
                "Attempted to kill stale server process (pid={}) using SIGKILL: {}",
                pid,
                get_last_error_string()
            ),
        );
    }
    if !await_server_process_termination(pid, output_base, K_POST_KILL_GRACE_PERIOD_SECONDS) {
        bazel_die(
            exit_code::LOCAL_ENVIRONMENTAL_ERROR,
            BLAZE_UTIL_POSIX_CC,
            774,
            format!(
                "Attempted to kill stale server process (pid={}) using SIGKILL, but it did not \
                 die in a timely fashion.",
                pid
            ),
        );
    }
    true
}

// Java: src/main/cpp/blaze_util_posix.cc:782 TrySleep
pub fn try_sleep(milliseconds: u32) {
    std::thread::sleep(std::time::Duration::from_millis(milliseconds as u64));
}

// Java: src/main/cpp/blaze_util_posix.cc:789 GetUserName
pub fn get_user_name() -> String {
    let user = get_env("USER");
    if !user.is_empty() {
        return user;
    }
    crate::util::errors::set_errno(0);
    // SAFETY: getpwuid returns NULL or a pointer to a static passwd entry.
    unsafe {
        let pwent = libc::getpwuid(libc::getuid());
        if pwent.is_null() || (*pwent).pw_name.is_null() {
            bazel_die(
                exit_code::LOCAL_ENVIRONMENTAL_ERROR,
                BLAZE_UTIL_POSIX_CC,
                796,
                format!(
                    "$USER is not set, and unable to look up name of current user: {}",
                    get_last_error_string()
                ),
            );
        }
        from_platform_bytes(CStr::from_ptr((*pwent).pw_name).to_bytes())
    }
}

// Java: src/main/cpp/blaze_util_posix.cc:803 IsEmacsTerminal
pub fn is_emacs_terminal() -> bool {
    let emacs = get_env("EMACS");
    // GNU Emacs <25.1 (and ~all non-GNU emacsen) set EMACS=t, but >=25.1 doesn't do that and
    // instead sets INSIDE_EMACS=<stuff> (where <stuff> can look like e.g. "25.1.1,comint").  So
    // we check both variables for maximum compatibility.
    emacs == "t" || exists_env("INSIDE_EMACS")
}

// Java: src/main/cpp/blaze_util_posix.cc:812 IsStandardTerminal
pub fn is_standard_terminal() -> bool {
    let term = get_env("TERM");
    let is_emacs = is_emacs_terminal();

    // Emacs 22+ terminal emulation uses 'eterm-color' as its terminfo name and, more
    // importantly, supports color in terminals.
    if is_emacs && term == "eterm-color" {
        return true;
    }
    if term.is_empty()
        || term == "dumb"
        || term == "emacs"
        || term == "xterm-mono"
        || term == "symbolics"
        || term == "9term"
        || is_emacs
    {
        return false;
    }
    // SAFETY: isatty has no preconditions.
    unsafe { libc::isatty(libc::STDOUT_FILENO) != 0 && libc::isatty(libc::STDERR_FILENO) != 0 }
}

// Java: src/main/cpp/blaze_util_posix.cc:831 GetTerminalColumns
pub fn get_terminal_columns() -> i32 {
    // SAFETY: zeroed winsize is a valid out-parameter.
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    if unsafe {
        libc::ioctl(
            libc::STDOUT_FILENO,
            libc::TIOCGWINSZ,
            &mut ws as *mut libc::winsize,
        )
    } != -1
    {
        return ws.ws_col as i32;
    }
    let columns_env = get_env("COLUMNS");
    if !columns_env.is_empty() {
        let (columns, at_end) = strto32(&columns_env, 10);
        if at_end {
            // $COLUMNS is a valid number
            return columns;
        }
    }
    80 // default if not a terminal.
}

// Java: src/main/cpp/blaze_util_posix.cc:855 UnlimitResource
/// Raises a resource limit to the maximum allowed value. Best-effort: failures are warnings.
fn unlimit_resource(resource: libc::__rlimit_resource_t, allow_infinity: bool) -> bool {
    // SAFETY: zeroed rlimit is a valid out-parameter.
    let mut rl: libc::rlimit = unsafe { std::mem::zeroed() };
    if unsafe { libc::getrlimit(resource, &mut rl) } == -1 {
        bazel_log(
            LogLevel::Warning,
            BLAZE_UTIL_POSIX_CC,
            858,
            format!(
                "failed to get resource limit {}: {}",
                resource,
                strerror(errno())
            ),
        );
        return false;
    }

    if rl.rlim_cur == rl.rlim_max {
        // Nothing to do. Return early to prevent triggering any warnings caused by the code
        // below. This way, we will only show warnings the first time the Blaze server is started
        // and not on each command invocation.
        return true;
    }

    let explicit_limit = get_explicit_system_limit(resource as i32);
    if explicit_limit <= 0 {
        // If not implemented (-1) or on an error (0), do nothing and try to increase the soft
        // limit to the hard one. This might fail, but it's good to try anyway.
        rl.rlim_cur = rl.rlim_max;
    } else if (rl.rlim_max == libc::RLIM_INFINITY && !allow_infinity)
        || rl.rlim_max > explicit_limit as libc::rlim_t
    {
        rl.rlim_cur = explicit_limit as libc::rlim_t;
    } else {
        rl.rlim_cur = rl.rlim_max;
    }

    // SAFETY: rl is a valid rlimit.
    if unsafe { libc::setrlimit(resource, &rl) } == -1 {
        bazel_log(
            LogLevel::Warning,
            BLAZE_UTIL_POSIX_CC,
            886,
            format!(
                "failed to raise resource limit {} to {}: {}",
                resource,
                rl.rlim_cur as i64,
                strerror(errno())
            ),
        );
        return false;
    }
    true
}

// Java: src/main/cpp/blaze_util_posix.cc:895 UnlimitResources
pub fn unlimit_resources() -> bool {
    let mut success = true;
    success &= unlimit_resource(libc::RLIMIT_NOFILE, false);
    success &= unlimit_resource(libc::RLIMIT_NPROC, false);
    success
}

// Java: src/main/cpp/blaze_util_posix.cc:902 UnlimitCoredumps
pub fn unlimit_coredumps() -> bool {
    unlimit_resource(libc::RLIMIT_CORE, true)
}

// ---------------------------------------------------------------------------------------------
// blaze_util_linux.cc

// Java: src/main/cpp/blaze_util_linux.cc:46 GetCacheDir
/// `${XDG_CACHE_HOME}/bazel`, a.k.a. `~/.cache/bazel` by default (which is the fallback when
/// XDG_CACHE_HOME is not set).
pub fn get_cache_dir() -> String {
    let mut xdg_cache_home = get_path_env("XDG_CACHE_HOME");
    if xdg_cache_home.is_empty() {
        let mut home = get_home_dir(); // via $HOME env variable
        if home.is_empty() {
            // Fall back to home dir from password database
            // SAFETY: getpwuid_r with a caller-provided buffer of 2048 bytes.
            unsafe {
                let mut buf = vec![0 as libc::c_char; 2048];
                let mut pwbuf: libc::passwd = std::mem::zeroed();
                let mut pw: *mut libc::passwd = std::ptr::null_mut();
                let uid = libc::getuid();
                let r = libc::getpwuid_r(uid, &mut pwbuf, buf.as_mut_ptr(), 2048, &mut pw);
                if r == 0 && !pw.is_null() {
                    home = from_platform_bytes(CStr::from_ptr((*pw).pw_dir).to_bytes());
                } else {
                    return "/tmp".to_string();
                }
            }
        }
        xdg_cache_home = join_path(&home, ".cache");
    }
    join_path(&xdg_cache_home, "bazel")
}

// Java: linux/magic.h NFS_SUPER_MAGIC
const NFS_SUPER_MAGIC: i64 = 0x6969;

// Java: src/main/cpp/blaze_util_linux.cc:70 WarnFilesystemType
pub fn warn_filesystem_type(output_base: &Path) {
    let c = cstr(&output_base.as_native_path());
    // SAFETY: zeroed statfs is a valid out-parameter; c is NUL-terminated.
    let mut buf: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c.as_ptr(), &mut buf) } < 0 {
        bazel_log(
            LogLevel::Warning,
            BLAZE_UTIL_LINUX_CC,
            73,
            format!(
                "couldn't get file system type information for '{}': {}",
                output_base.as_printable_path(),
                strerror(errno())
            ),
        );
        return;
    }

    if buf.f_type as i64 == NFS_SUPER_MAGIC {
        bazel_log(
            LogLevel::Warning,
            BLAZE_UTIL_LINUX_CC,
            80,
            format!(
                "Output base '{}' is on NFS. This may lead to surprising failures and \
                 undetermined behavior.",
                output_base.as_printable_path()
            ),
        );
    }
}

// Java: src/main/cpp/blaze_util_linux.cc:86 GetMillisecondsMonotonic
pub fn get_milliseconds_monotonic() -> u64 {
    // SAFETY: zeroed timespec is a valid out-parameter.
    let mut ts: libc::timespec = unsafe { std::mem::zeroed() };
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) } != 0 {
        bazel_die(
            exit_code::INTERNAL_ERROR,
            BLAZE_UTIL_LINUX_CC,
            89,
            format!("error calling clock_gettime: {}", get_last_error_string()),
        );
    }
    (ts.tv_sec as u64) * 1000 + (ts.tv_nsec as u64 / 1_000_000)
}

// Java: src/main/cpp/util/port.h IOPRIO_WHO_PROCESS / IOPRIO_CLASS_BE / IOPRIO_PRIO_VALUE
const IOPRIO_WHO_PROCESS: libc::c_int = 1;
const IOPRIO_CLASS_BE: libc::c_int = 2;
const IOPRIO_CLASS_SHIFT: libc::c_int = 13;

// Java: src/main/cpp/blaze_util_linux.cc:95 SetScheduling
pub fn set_scheduling(batch_cpu_scheduling: bool, io_nice_level: i32) {
    if batch_cpu_scheduling {
        // SAFETY: zeroed sched_param is valid; pid 0 is the calling process.
        let param: libc::sched_param = unsafe { std::mem::zeroed() };
        if unsafe { libc::sched_setscheduler(0, libc::SCHED_BATCH, &param) } != 0 {
            bazel_die(
                exit_code::INTERNAL_ERROR,
                BLAZE_UTIL_LINUX_CC,
                100,
                format!(
                    "sched_setscheduler(SCHED_BATCH) failed: {}",
                    get_last_error_string()
                ),
            );
        }
    }

    if io_nice_level >= 0 {
        // SAFETY: ioprio_set syscall with plain integer arguments.
        let r = unsafe {
            libc::syscall(
                libc::SYS_ioprio_set,
                IOPRIO_WHO_PROCESS,
                libc::getpid(),
                (IOPRIO_CLASS_BE << IOPRIO_CLASS_SHIFT) | io_nice_level,
            )
        };
        if r < 0 {
            bazel_die(
                exit_code::INTERNAL_ERROR,
                BLAZE_UTIL_LINUX_CC,
                109,
                format!(
                    "ioprio_set() with class {} and level {} failed: {}",
                    IOPRIO_CLASS_BE,
                    io_nice_level,
                    get_last_error_string()
                ),
            );
        }
    }
}

// Java: src/main/cpp/blaze_util_linux.cc:116 GetProcessCWD
/// The working directory of process `pid` (`readlink /proc/<pid>/cwd`), or `None` if it cannot
/// be read.
pub fn get_process_cwd(pid: i32) -> Option<Path> {
    let link = cstr(&format!("/proc/{}/cwd", pid));
    let mut server_cwd = [0u8; libc::PATH_MAX as usize];
    // SAFETY: link is NUL-terminated; the buffer is PATH_MAX bytes, as in the C++ (which keeps
    // the zero-initialized buffer's last byte as terminator only if the link is shorter).
    let len = unsafe {
        libc::readlink(
            link.as_ptr(),
            server_cwd.as_mut_ptr().cast(),
            server_cwd.len(),
        )
    };
    if len < 0 {
        return None;
    }
    // string(server_cwd): up to the first NUL.
    let bytes = &server_cwd[..len as usize];
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    Some(Path::new(&from_platform_bytes(&bytes[..end])))
}

// Java: src/main/cpp/blaze_util_linux.cc:129 IsSharedLibrary
pub fn is_shared_library(filename: &str) -> bool {
    filename.ends_with(".so")
}

// Java: src/main/cpp/blaze_util_linux.cc:133 GetSystemJavabase
pub fn get_system_javabase() -> String {
    // if JAVA_HOME is defined, then use it as default.
    let javahome = get_path_env("JAVA_HOME");
    if !javahome.is_empty() {
        let javac = join_path(&javahome, "bin/javac");
        let c = cstr(&javac);
        // SAFETY: c is NUL-terminated.
        if unsafe { libc::access(c.as_ptr(), libc::X_OK) } == 0 {
            return javahome;
        }
        bazel_log(
            LogLevel::Warning,
            BLAZE_UTIL_LINUX_CC,
            140,
            "Ignoring JAVA_HOME, because it must point to a JDK, not a JRE.",
        );
    }

    // which javac
    let javac_dir = which("javac");
    if javac_dir.is_empty() {
        return String::new();
    }

    // Resolve all symlinks.
    let javac_dir = make_canonical(&javac_dir);
    if javac_dir.is_empty() {
        return String::new();
    }

    // dirname dirname
    dirname(&dirname(&javac_dir))
}

// Java: src/main/cpp/blaze_util_linux.cc:162 GetStartTime
fn get_start_time(pid: &str) -> Option<String> {
    let statfile = format!("/proc/{}/stat", pid);
    let statline = read_file(&statfile, 0)?;
    let statline = from_platform_bytes(&statline);
    let stat_entries: Vec<&str> = statline.split(' ').collect();
    if stat_entries.len() < 22 {
        bazel_die(
            exit_code::LOCAL_ENVIRONMENTAL_ERROR,
            BLAZE_UTIL_LINUX_CC,
            172,
            format!(
                "Format of stat file at {} is unknown: {}",
                statfile,
                get_last_error_string()
            ),
        );
    }
    // Start time since startup in jiffies. This combined with the PID should be unique.
    Some(stat_entries[21].to_string())
}

// Java: src/main/cpp/blaze_util_linux.cc:212 VerifyServerProcess
/// On Linux we use a combination of PID and start time to identify the server process.
pub fn verify_server_process(pid: i32, output_base: &Path) -> bool {
    let Some(start_time) = get_start_time(&pid.to_string()) else {
        // Cannot read PID file from /proc . Process died meantime, all is good. No stale server
        // is present.
        return false;
    };
    let recorded_start_time = read_file(
        &output_base
            .get_relative("server/server.starttime")
            .as_native_path(),
        0,
    );
    // If start time file got deleted, but PID file didn't, assume that this is an old Blaze
    // process that doesn't know how to write start time files yet.
    match recorded_start_time {
        None => true,
        Some(r) => r == *latin1_encode(&start_time),
    }
}

// Java: src/main/cpp/blaze_util_linux.cc:229 ExcludePathFromBackup
/// Not supported.
pub fn exclude_path_from_backup(_path: &Path) {}

// Java: src/main/cpp/blaze_util_linux.cc:231 GetExplicitSystemLimit
pub fn get_explicit_system_limit(_resource: i32) -> i32 {
    -1
}

// Java: src/main/cpp/get_self_path_linux.cc:27 GetSelfPath
pub fn get_self_path(_argv0: &str) -> String {
    let mut buffer = vec![0u8; libc::PATH_MAX as usize];
    let path = cstr("/proc/self/exe");
    // SAFETY: buffer has PATH_MAX bytes.
    let mut bytes = unsafe {
        libc::readlink(
            path.as_ptr(),
            buffer.as_mut_ptr() as *mut libc::c_char,
            buffer.len(),
        )
    };
    if bytes == buffer.len() as isize {
        // symlink contents truncated
        bytes = -1;
        crate::util::errors::set_errno(libc::ENAMETOOLONG);
    }
    if bytes == -1 {
        bazel_die(
            exit_code::INTERNAL_ERROR,
            GET_SELF_PATH_LINUX_CC,
            37,
            format!("error reading /proc/self/exe: {}", get_last_error_string()),
        );
    }
    buffer.truncate(bytes as usize);
    from_platform_bytes(&buffer)
}

// Java: src/main/cpp/option_processor_unix.cc:31 GetProcessedEnv
pub fn get_processed_env() -> Vec<String> {
    environ_entries()
        .iter()
        .map(|entry| from_platform_bytes(entry))
        .collect()
}

unsafe extern "C" {
    /// The C library's environment: a NULL-terminated array of NUL-terminated `NAME=value`.
    static mut environ: *mut *mut libc::c_char;
}

/// The entries of the C library's `environ`, as bytes, in their order.
fn environ_entries() -> Vec<Vec<u8>> {
    let mut entries = Vec::new();
    // SAFETY: environ is a NULL-terminated array of NUL-terminated strings. The client writes
    // the environment only from its main thread before any other thread exists (WithEnvVars,
    // replace_environ_with_server_environment); the `run` exec builds its block aside.
    unsafe {
        let mut env = environ as *const *const libc::c_char;
        while !env.is_null() && !(*env).is_null() {
            entries.push(CStr::from_ptr(*env).to_bytes().to_vec());
            env = env.add(1);
        }
    }
    entries
}

/// The client's own environment entries, saved when the in-process server's environment took
/// the place of `environ` (daemon mode with the server in this process). The C++ client never
/// changes its own environment in that mode: the server gets its block through `posix_spawn`.
static CLIENT_ENVIRON: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();

/// Gives the in-process server the environment `ExecuteDaemon` gives the server process: the
/// block `CharPP(env)` builds from `PrepareEnvironmentForJvm`'s map (its names in order, the
/// UNSET ones left out), which the C++ hands to `posix_spawn` as the daemon's `envp`. The
/// client's own entries are saved first (once); [`exec_request_environment`] starts from them.
///
/// PORT: the server runs in this process, so the block becomes this process's `environ`
/// instead of a child's; the array is leaked, as the process lives on it until it exits.
///
/// # Safety
/// Replaces the process environment: no other thread may read or write it meanwhile. The
/// client calls it from `StartServerAndConnect`, before it starts any thread of its own and
/// before the in-process server has run.
///
/// The C++ passes the map as `ExecuteDaemon`'s third argument (blaze.cc:983-984), and
/// `ExecuteDaemon` hands `CharPP(env)` to `posix_spawn` as the `envp` (blaze_util_posix.cc:469).
// Java: src/main/cpp/blaze.cc:936 StartServerAndConnect
// Java: src/main/cpp/blaze_util_posix.cc:408 ExecuteDaemon
pub unsafe fn replace_environ_with_server_environment(
    env: &std::collections::BTreeMap<String, EnvVarValue>,
) {
    let _ = CLIENT_ENVIRON.set(environ_entries());
    let block: &'static CharPP = Box::leak(Box::new(CharPP::from_env(env)));
    // SAFETY: forwarded to the caller (single-threaded); the block is NULL-terminated, its
    // strings NUL-terminated, and it lives until the process exits.
    unsafe { environ = block.get() as *mut *mut libc::c_char };
}

/// The environment the `run` command's binary gets: the client's entries (saved by
/// [`replace_environ_with_server_environment`] when the in-process server's environment took
/// their place, else `environ` as it is), with each name of `to_clear` unset and then each
/// variable of `to_set` set, as `UnsetEnv` and `SetEnv` (`unsetenv`, `setenv(name, value, 1)`)
/// change the C++ client's own environment before its `execv`.
///
/// PORT: the C++ changes its process environment and then calls `execv`; here the block is
/// built aside and handed to `execve`, so nothing writes the shared environment while other
/// threads of the process may still run. The C library's rules are kept: a name is cut at its
/// first NUL byte (`c_str()`); an empty name or one with `=` changes nothing; an unset removes
/// every entry of that name; a set replaces the first entry of that name in place, or else adds
/// the entry at the end. Recorded in the oracle's P-env record (sha256
/// 3eeddaf3c0d39ea279d17bd703fc440541d77701559014f8e106f927b2731757), where the batch server's
/// block is its client's environment after these calls: an unset removes the name and the
/// other entries keep their order, and a set of a name not present adds it at the end. Not
/// recorded: a set of a name already present, a repeated name, an empty name, a name with `=`
/// and a NUL in a name; those follow the C library's rules as this port reads them.
///
/// The clear and set loops are blaze.cc:2175-2184.
// Java: src/main/cpp/blaze.cc:2018 BlazeServer::Communicate
pub fn exec_request_environment(
    to_clear: &[Vec<u8>],
    to_set: &[(Vec<u8>, Vec<u8>)],
) -> Vec<Vec<u8>> {
    let base = match CLIENT_ENVIRON.get() {
        Some(saved) => saved.clone(),
        None => environ_entries(),
    };
    apply_unset_and_set(base, to_clear, to_set)
}

/// The bytes of a C string built from `bytes`: up to the first NUL.
fn c_str_bytes(bytes: &[u8]) -> &[u8] {
    match bytes.iter().position(|&b| b == 0) {
        Some(end) => &bytes[..end],
        None => bytes,
    }
}

/// Whether `entry` (`NAME=value`) is an entry of `name`.
fn is_entry_of(entry: &[u8], name: &[u8]) -> bool {
    entry.len() > name.len() && entry.starts_with(name) && entry[name.len()] == b'='
}

/// `entries` after `unsetenv` of each name of `to_clear`, then `setenv(name, value, 1)` of each
/// pair of `to_set`, in that order (see [`exec_request_environment`]).
fn apply_unset_and_set(
    mut entries: Vec<Vec<u8>>,
    to_clear: &[Vec<u8>],
    to_set: &[(Vec<u8>, Vec<u8>)],
) -> Vec<Vec<u8>> {
    let valid = |name: &[u8]| !name.is_empty() && !name.contains(&b'=');
    for name in to_clear {
        let name = c_str_bytes(name);
        if valid(name) {
            entries.retain(|entry| !is_entry_of(entry, name));
        }
    }
    for (name, value) in to_set {
        let name = c_str_bytes(name);
        if !valid(name) {
            continue;
        }
        let mut entry = name.to_vec();
        entry.push(b'=');
        entry.extend_from_slice(c_str_bytes(value));
        match entries.iter_mut().find(|e| is_entry_of(e, name)) {
            Some(existing) => *existing = entry,
            None => entries.push(entry),
        }
    }
    entries
}

#[cfg(test)]
mod char_pp_env_tests {
    use super::{CharPP, EnvVarAction, EnvVarValue};

    /// `CharPP(const std::map<string, EnvVarValue>&)` (blaze_util_posix.cc:279-300): one
    /// `name=value` per SET entry, in the map's name order; UNSET entries are left out; an empty
    /// name stays (`=value`).
    #[test]
    fn blaze_only_char_pp_of_an_environment_map() {
        let mut env = std::collections::BTreeMap::new();
        for (name, action, value) in [
            ("PATH", EnvVarAction::Set, "/usr/bin:/bin"),
            ("LD_PRELOAD", EnvVarAction::Unset, ""),
            ("EO_SERVER_TWO", EnvVarAction::Set, "2"),
            ("", EnvVarAction::Set, "empty name"),
            ("LC_ALL", EnvVarAction::Set, "C.UTF-8"),
            ("EO_SERVER_ONE", EnvVarAction::Set, "1"),
        ] {
            env.insert(name.to_string(), EnvVarValue::new(action, value));
        }
        let block = CharPP::from_env(&env);
        let entries: Vec<&str> = block._strings.iter().map(|s| s.to_str().unwrap()).collect();
        assert_eq!(
            entries,
            vec![
                "=empty name",
                "EO_SERVER_ONE=1",
                "EO_SERVER_TWO=2",
                "LC_ALL=C.UTF-8",
                "PATH=/usr/bin:/bin",
            ]
        );
        // NULL-terminated.
        assert_eq!(block.ptrs.len(), entries.len() + 1);
        assert!(block.ptrs[entries.len()].is_null());
    }
}

#[cfg(test)]
mod exec_request_environment_tests {
    use super::apply_unset_and_set;

    fn v(entries: &[&str]) -> Vec<Vec<u8>> {
        entries.iter().map(|e| e.as_bytes().to_vec()).collect()
    }

    fn pairs(entries: &[(&str, &str)]) -> Vec<(Vec<u8>, Vec<u8>)> {
        entries
            .iter()
            .map(|(n, val)| (n.as_bytes().to_vec(), val.as_bytes().to_vec()))
            .collect()
    }

    /// blaze.cc:2175-2184: the cleared names go first, then the set ones; a set name that
    /// exists keeps its place, a new one is added at the end, a cleared one is gone (every entry
    /// of it), and a name cleared and then set comes back at the end. Recorded in the oracle's
    /// P-env record (sha256 3eeddaf3c0d39ea279d17bd703fc440541d77701559014f8e106f927b2731757):
    /// an unset removes the name with the other entries in their order, and a set of a name not
    /// present adds it at the end. Not recorded: a set of a name already present, a repeated
    /// name, and a name cleared and then set; those follow the C library's rules as this port
    /// reads them.
    #[test]
    fn blaze_only_exec_request_environment_follows_unsetenv_then_setenv() {
        let entries = v(&["B=1", "A=2", "C=3", "A=4", "NOEQUALS", "D=5"]);
        let result = apply_unset_and_set(
            entries,
            &v(&["A", "D"]),
            &pairs(&[("C", "30"), ("E", "6"), ("D", "50")]),
        );
        assert_eq!(result, v(&["B=1", "C=30", "NOEQUALS", "E=6", "D=50"]));
    }

    /// The C library refuses an empty name or one with `=` (no change), and a C string ends at
    /// its first NUL byte (blaze.cc passes `c_str()`). Not recorded: these are the C library's
    /// setenv and unsetenv rules as this port reads them; the oracle's P-env record (sha256
    /// 3eeddaf3c0d39ea279d17bd703fc440541d77701559014f8e106f927b2731757) has none of these cases.
    #[test]
    fn blaze_only_exec_request_environment_keeps_the_c_library_rules() {
        let entries = v(&["A=1", "B=2"]);
        let result = apply_unset_and_set(
            entries,
            &v(&["", "A=1", "B\0IGNORED"]),
            &pairs(&[("", "x"), ("X=Y", "z"), ("A", "new\0cut")]),
        );
        assert_eq!(result, v(&["A=new"]));
    }
}

#[cfg(test)]
mod preemption_tests {
    use super::*;

    const OWNER: &[u8] = b"pid=4242\nowner=client\ncwd=/ws\n";

    #[test]
    fn the_lock_holder_is_preempted_when_its_marker_names_it() {
        let target = preemption_target(OWNER, Some("pid=4242\nstarttime=77\n"), |pid| {
            (pid == 4242).then_some(77)
        });
        assert_eq!(target, Some(4242));
    }

    #[test]
    fn no_marker_means_no_preemption() {
        assert_eq!(preemption_target(OWNER, None, |_| Some(77)), None);
    }

    #[test]
    fn a_marker_of_another_process_is_ignored() {
        // A marker left by a killed preemptible holder; the lock is now held by pid 4242.
        let target = preemption_target(OWNER, Some("pid=1717\nstarttime=77\n"), |_| Some(77));
        assert_eq!(target, None);
    }

    #[test]
    fn a_reused_pid_is_not_signalled() {
        // The marker's process died and its pid now names a process started later.
        let target = preemption_target(OWNER, Some("pid=4242\nstarttime=77\n"), |_| Some(90));
        assert_eq!(target, None);
        let gone = preemption_target(OWNER, Some("pid=4242\nstarttime=77\n"), |_| None);
        assert_eq!(gone, None);
    }

    #[test]
    fn a_pid_named_only_by_the_marker_is_not_signalled() {
        let target = preemption_target(b"", Some("pid=4242\nstarttime=77\n"), |_| Some(77));
        assert_eq!(target, None);
        let garbled =
            preemption_target(b"owner=client\n", Some("pid=4242\nstarttime=77\n"), |_| {
                Some(77)
            });
        assert_eq!(garbled, None);
    }

    #[test]
    fn the_marker_is_published_with_this_process_and_removed_on_drop() {
        let dir = std::env::temp_dir().join(format!("blaze-preempt-marker-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lock = Path::new(&dir.join("lock").to_string_lossy());
        let marker_path = preemptible_marker_path(&lock);
        {
            let _marker = PreemptibleMarker::publish(&lock).expect("marker written");
            let content = std::fs::read_to_string(marker_path.as_native_path()).unwrap();
            let owner = format!("pid={}\nowner=client\n", std::process::id());
            assert_eq!(
                preemption_target(owner.as_bytes(), Some(&content), process_start_time),
                Some(std::process::id() as i32)
            );
        }
        assert!(!std::path::Path::new(&marker_path.as_native_path()).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
