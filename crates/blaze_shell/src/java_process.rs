//! The parts of `java.lang.ProcessBuilder` and `java.lang.Process` (JDK 25.0.1, Linux; the methods
//! ported here are as in 21.0.9 apart from the removed security-manager checks) that
//! `JavaSubprocessFactory` uses, with the JDK's error texts and its PATH search semantics.
//!
//! The JDK child (`childproc.c`) changes directory, closes every inherited descriptor above 2,
//! and then searches the *parent's* `PATH` (not the child's) with `JDK_execvpe`, falling back to
//! `/bin/sh` for `ENOEXEC`. This module reproduces that with `posix_spawn` (see [`ExecPlan`]) so
//! that the same programs are found and the same `errno` is reported.

use std::cmp::Ordering as CmpOrdering;
use std::ffi::{CString, c_char};
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use blaze_util::java_hash_map::{JavaHashKey, JavaHashTable};
use parking_lot::Mutex;

use crate::java_file::JavaFile;
use crate::thread_interrupt::{self, InterruptedException};

/// `strerror(errnum)` from the C library.
pub fn strerror(errnum: i32) -> String {
    let mut buf = [0 as c_char; 256];
    // SAFETY: buf is valid for buf.len() bytes; the XSI strerror_r NUL-terminates on success.
    let rc = unsafe { libc::strerror_r(errnum, buf.as_mut_ptr(), buf.len()) };
    if rc != 0 {
        return format!("Unknown error {errnum}");
    }
    // SAFETY: NUL-terminated by strerror_r.
    let message = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) };
    // A platform string (the JVM decodes it with `sun.jnu.encoding`, ISO-8859-1).
    blaze_util::string_encoding::latin1_decode(message.to_bytes()).into_owned()
}

/// The message Java would carry in an `IOException` for this error (`getMessage()`), or `None`
/// when Java's would be null.
pub fn java_io_message(e: &io::Error) -> Option<String> {
    if let Some(errno) = e.raw_os_error() {
        // Java's native I/O reports strerror(errno) as the message.
        return Some(strerror(errno));
    }
    let s = e.to_string();
    if s.is_empty() { None } else { Some(s) }
}

/// `Throwable.toString()` of an `IOException` carrying `e`: `java.io.IOException[: message]`.
pub fn java_io_exception_to_string(e: &io::Error) -> String {
    match java_io_message(e) {
        Some(m) => format!("java.io.IOException: {m}"),
        None => "java.io.IOException".to_string(),
    }
}

/// Port of `java.lang.ProcessBuilder.Redirect` (the kinds Bazel uses).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Redirect {
    /// `Redirect.PIPE`.
    Pipe,
    /// `Redirect.to(file)`: truncate.
    To(JavaFile),
    /// `Redirect.appendTo(file)`.
    AppendTo(JavaFile),
    /// `Redirect.INHERIT`: the parent's descriptor (set by [`JavaProcessBuilder::inherit_io`]).
    Inherit,
}

/// Port of `java.lang.ProcessBuilder` (Linux, the subset Bazel uses).
#[derive(Clone, Debug)]
pub struct JavaProcessBuilder {
    command: Vec<String>,
    environment: Environment,
    /// The input is `Redirect.INHERIT` (else `Redirect.PIPE`, the default).
    inherit_input: bool,
    redirect_output: Redirect,
    redirect_error: Redirect,
    redirect_error_stream: bool,
    directory: Option<JavaFile>,
}

impl JavaProcessBuilder {
    /// `new ProcessBuilder()` followed by `environment().clear()`.
    // Java (JDK 25.0.2): java.base/java/lang/ProcessBuilder.java:344 ProcessBuilder.environment
    // (the first call makes the copy that `clear` then empties; see [`cleared_copy_length`])
    pub fn new() -> JavaProcessBuilder {
        JavaProcessBuilder {
            command: Vec::new(),
            environment: cleared(cleared_copy_length()),
            inherit_input: false,
            redirect_output: Redirect::Pipe,
            redirect_error: Redirect::Pipe,
            redirect_error_stream: false,
            directory: None,
        }
    }

    /// `new ProcessBuilder()` whose `environment()` is used: the environment starts as a copy of
    /// the process's environment ([`JavaProcessBuilder::new`] starts with none).
    // Java (JDK 25.0.2): java.base/java/lang/ProcessBuilder.java:344 ProcessBuilder.environment,
    // java.base unix ProcessEnvironment.java:96 ProcessEnvironment.environment
    pub fn with_process_environment() -> JavaProcessBuilder {
        let mut builder = JavaProcessBuilder::new();
        builder.environment = hash_map_clone(process_environment());
        builder
    }

    /// `ProcessBuilder.command(List)`.
    pub fn command(&mut self, command: Vec<String>) -> &mut Self {
        self.command = command;
        self
    }

    /// `environment().put(key, value)`, with `ProcessEnvironment`'s validation.
    // Java (JDK 25.0.1): java.base/java/lang/ProcessEnvironment.java:242 StringEnvironment.put,
    // :112 validateVariable, :120 validateValue
    pub fn environment_put(&mut self, key: &str, value: &str) -> &mut Self {
        if key.contains('=') || key.contains('\0') {
            panic!("IllegalArgumentException: Invalid environment variable name: \"{key}\"");
        }
        if value.contains('\0') {
            panic!("IllegalArgumentException: Invalid environment variable value: \"{value}\"");
        }
        // Java (JDK 25.0.2): java.base unix ProcessEnvironment.java:166-173 Variable.valueOf,
        // :199-206 Value.valueOf (the platform charset's bytes), :242-244 StringEnvironment.put
        self.environment.put(
            EnvVariable(platform_bytes(key).into_owned()),
            platform_bytes(value).into_owned(),
        );
        self
    }

    /// `environment().remove(key)`; the name is not validated.
    // Java (JDK 25.0.2): java.base unix ProcessEnvironment.java:246 StringEnvironment.remove
    pub fn environment_remove(&mut self, key: &str) -> &mut Self {
        // Java (JDK 25.0.2): java.base unix ProcessEnvironment.java:166-168
        // Variable.valueOfQueryOnly; the others keep their places (HashMap.removeNode)
        self.environment
            .remove(&EnvVariable(platform_bytes(key).into_owned()));
        self
    }

    pub fn redirect_output(&mut self, r: Redirect) -> &mut Self {
        self.redirect_output = r;
        self
    }

    pub fn redirect_error(&mut self, r: Redirect) -> &mut Self {
        self.redirect_error = r;
        self
    }

    pub fn redirect_error_stream(&mut self, b: bool) -> &mut Self {
        self.redirect_error_stream = b;
        self
    }

    /// `ProcessBuilder.inheritIO()`: the child's stdin, stdout and stderr are the parent's.
    // Java (JDK 25.0.2): java.base/java/lang/ProcessBuilder.java:936 ProcessBuilder.inheritIO
    pub fn inherit_io(&mut self) -> &mut Self {
        self.inherit_input = true;
        self.redirect_output = Redirect::Inherit;
        self.redirect_error = Redirect::Inherit;
        self
    }

    /// `ProcessBuilder.directory(File)`.
    pub fn directory(&mut self, dir: Option<JavaFile>) -> &mut Self {
        self.directory = dir;
        self
    }

    /// `ProcessBuilder.start()`.
    // Java (JDK 25.0.1): java.base/java/lang/ProcessBuilder.java:1045 ProcessBuilder.start (and
    // the private start(Redirect[]) at :1057)
    pub fn start(&self) -> io::Result<JavaProcess> {
        if self.command.is_empty() {
            panic!("IndexOutOfBoundsException: Index 0 out of bounds for length 0");
        }
        for arg in &self.command {
            if arg.contains('\0') {
                return Err(io::Error::other(nul_in_command_message()));
            }
        }
        let prog = &self.command[0];
        let dir = self.directory.as_ref().map(|d| d.to_string());
        match self.start_impl() {
            Ok(p) => Ok(p),
            Err(detail) => {
                // The message names the program and directory here, where both are known.
                Err(io::Error::other(cannot_run_program(
                    prog,
                    dir.as_deref(),
                    &detail,
                )))
            }
        }
    }

    // Java (JDK 25.0.1): java.base/java/lang/ProcessImpl.java:147 ProcessImpl.start and :291
    // ProcessImpl.<init> (forkAndExec, :282), Linux. Returns the
    // low-level exception message on failure.
    fn start_impl(&self) -> Result<JavaProcess, String> {
        // The child's end of each stream; `None` for an inherited stream, which the child keeps
        // as the parent's descriptor (ProcessImpl.java:188-191, :199-202, :214-217: the
        // descriptor number itself is passed down, and moving a descriptor onto itself does
        // nothing in the child).
        // stdin
        let (stdin_read, stdin_write): (Option<OwnedFd>, Option<File>) = if self.inherit_input {
            (None, None)
        } else {
            let (r, w) = pipe().map_err(|e| pipe_failed_message(&e))?;
            (Some(OwnedFd::from(r)), Some(File::from(w)))
        };

        // stdout
        let (stdout_read, stdout_write): (Option<File>, Option<OwnedFd>) =
            match &self.redirect_output {
                Redirect::Pipe => {
                    let (r, w) = pipe().map_err(|e| pipe_failed_message(&e))?;
                    (Some(r), Some(w))
                }
                Redirect::To(f) => (None, Some(open_redirect(f, false)?)),
                Redirect::AppendTo(f) => (None, Some(open_redirect(f, true)?)),
                Redirect::Inherit => (None, None),
            };
        // stderr; `stderr_fd` is the descriptor the child's stderr is moved from.
        let (stderr_read, stderr_write, stderr_fd): (Option<File>, Option<OwnedFd>, Option<i32>) =
            if self.redirect_error_stream {
                match &stdout_write {
                    // The JDK's child moves the descriptor (childproc.c:380-383); this dup is
                    // Blaze's.
                    // PORT: deviation: Java makes no descriptor here; out of descriptors, its
                    // start fails at one of its own pipes (ProcessImpl_md.c:729-736), with the
                    // same message, which the record shows for a merged error stream too.
                    Some(w) => {
                        let w = w.try_clone().map_err(|e| pipe_failed_message(&e))?;
                        let fd = w.as_raw_fd();
                        (None, Some(w), Some(fd))
                    }
                    // An inherited stdout: the child's stderr is moved from its descriptor 1,
                    // which is the parent's (childproc.c:380-383).
                    None => (None, None, Some(1)),
                }
            } else {
                match &self.redirect_error {
                    Redirect::Pipe => {
                        let (r, w) = pipe().map_err(|e| pipe_failed_message(&e))?;
                        let fd = w.as_raw_fd();
                        (Some(r), Some(w), Some(fd))
                    }
                    Redirect::To(f) => {
                        let w = open_redirect(f, false)?;
                        let fd = w.as_raw_fd();
                        (None, Some(w), Some(fd))
                    }
                    Redirect::AppendTo(f) => {
                        let w = open_redirect(f, true)?;
                        let fd = w.as_raw_fd();
                        (None, Some(w), Some(fd))
                    }
                    Redirect::Inherit => (None, None, None),
                }
            };

        let exec = ExecPlan::new(&self.command, &self.environment);
        let dir = self
            .directory
            .as_ref()
            .map(|d| cstring(&platform_bytes(d.get_path())));
        let spawned = exec.spawn(
            dir.as_deref(),
            [
                stdin_read.as_ref().map(|fd| fd.as_raw_fd()),
                stdout_write.as_ref().map(|fd| fd.as_raw_fd()),
                stderr_fd,
            ],
        );
        // The parent's copies of the child's ends are closed.
        drop((stdin_read, stdout_write, stderr_write));
        let pid = spawned.map_err(|failure| match failure {
            // The file actions and attributes are Blaze's; Java has no such step.
            // PORT: deviation: their failure (ENOMEM) is reported as Java reports a spawn that
            // fails in the parent under the default mechanism (ProcessImpl_md.c:774-775).
            SpawnFailure::Setup(e) => internal_error_message("posix_spawn failed", os_errno(&e)),
            // EAGAIN is glibc's clone failing in the parent, never the child: posix_spawn(3)
            // fails with the error of its clone (clone(2): EAGAIN, too many processes); of the
            // calls the child makes before the exec, dup2(2), chdir(2), close_range(2),
            // setsid(2), sigprocmask(2) and sigaction(2) list no EAGAIN, and execve(2) gives it
            // only after the real user ID was changed by a set*uid call, which Blaze never makes
            // (the manual pages of the build machine, glibc 2.43). Java reports a start that
            // fails in the parent under the default mechanism so.
            // Java (JDK 25.0.2): java.base unix/native/libjava/ProcessImpl_md.c:766-777
            // forkAndExec (:774-775)
            SpawnFailure::Child(libc::EAGAIN) => {
                internal_error_message("posix_spawn failed", libc::EAGAIN)
            }
            // ENOMEM: glibc's posix_spawn cannot map the child's stack, or its clone fails, in
            // the parent. The JDK-run record
            // (~/.cache/blaze/work/debugger-fix/jdk-process-errno/record.txt, sha256
            // fefd85fb…, made by scripts/jdk-process-errno-probe; lines 9 and 10) shows Java's
            // form for a start out of address space: its own posix_spawn of the helper fails
            // (ProcessImpl_md.c:585-588) and the errno glibc left is reported at :775.
            // PORT: deviation: the child's exec can fail with ENOMEM too (execve(2), kernel
            // memory), which Java reports as an exec failure (:808-812); glibc's posix_spawn
            // returns both alike, so the recorded parent form is kept. No record holds the
            // child's text.
            SpawnFailure::Child(libc::ENOMEM) => {
                internal_error_message("posix_spawn failed", libc::ENOMEM)
            }
            // Java (JDK 25.0.2): java.base unix/native/libjava/ProcessImpl_md.c:808-812 forkAndExec
            // (the errno the child writes at childproc.c:426-442)
            // PORT: the failures of the default mechanism's spawn helper (ProcessImpl_md.c:397-412
            // and :786-799) cannot happen: Blaze starts no helper.
            SpawnFailure::Child(errnum) => exec_failed_message(errnum),
        })?;

        // SAFETY: plain syscall; the result is checked.
        let pidfd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        let pidfd = if pidfd >= 0 {
            // SAFETY: fresh descriptor we own.
            Some(unsafe { OwnedFd::from_raw_fd(pidfd as i32) })
        } else {
            None
        };
        Ok(JavaProcess {
            pid: pid as u32,
            pidfd,
            state: Mutex::new(ProcState {
                reaped: false,
                exit_code: None,
            }),
            // PORT: for an inherited stdin Java returns its null output stream, whose writes
            // fail (ProcessImpl.java:330-332); here `get_output_stream` returns `None`.
            stdin: Mutex::new(stdin_write),
            stdout: Mutex::new(Some(match stdout_read {
                Some(f) => Box::new(f),
                None => Box::new(io::empty()),
            })),
            stderr: Mutex::new(Some(match stderr_read {
                Some(f) => Box::new(f),
                None => Box::new(io::empty()),
            })),
        })
    }
}

/// The process's environment as Java reads it once (`ProcessEnvironment`'s static
/// initializer), from the C library's `environ`: the name of an entry ends at its first `=`
/// (which may be its first byte), an entry without `=` is skipped, each name and value is
/// kept as its bytes (Java's `String` view of them uses the platform charset, ISO-8859-1 for
/// Bazel's server), and of two entries with the same name the first one's value is kept.
// Java (JDK 25.0.2): java.base unix/native/libjava/ProcessEnvironment_md.c:55-80
// ProcessEnvironment.environ; java.base unix ProcessEnvironment.java:68-81 (the static
// initializer, back to front), :175-176 Variable.valueOf(byte[]), :208-209 Value.valueOf(byte[])
fn process_environment() -> &'static Environment {
    static ENVIRONMENT: OnceLock<Environment> = OnceLock::new();
    ENVIRONMENT.get_or_init(|| {
        unsafe extern "C" {
            static environ: *const *const c_char;
        }
        let mut entries: Vec<Vec<u8>> = Vec::new();
        // SAFETY: `environ` is the C library's NULL-terminated array of NUL-terminated strings,
        // read here once. Blaze changes the process environment only in blaze_client, in three
        // places, each before a server runs: start_server_and_connect points `environ` at the
        // server's block (platform.rs replace_environ_with_server_environment) before the
        // in-process server starts; run_batch_mode sets and unsets entries (WithEnvVars, never
        // undone) before the in-process batch server starts; and run_server_mode sets and
        // unsets entries (WithEnvVars) in the client's own process right before it execs the
        // server. No code changes it after a server has started.
        unsafe {
            let mut entry = environ;
            if !entry.is_null() {
                while !(*entry).is_null() {
                    entries.push(std::ffi::CStr::from_ptr(*entry).to_bytes().to_vec());
                    entry = entry.add(1);
                }
            }
        }
        environment_snapshot(&entries)
    })
}

/// `ProcessEnvironment`'s static map from the entries of `environ`, in their order: the entries
/// without `=` are dropped (ProcessEnvironment_md.c), the map is presized for the number left
/// plus 3, and they are put back to front, so of two entries with the same name the first one's
/// value stays (in the place the later one took).
// Java (JDK 25.0.2): java.base unix/native/libjava/ProcessEnvironment_md.c:55-80
// ProcessEnvironment.environ; java.base unix ProcessEnvironment.java:68-77 (the static
// initializer)
fn environment_snapshot(entries: &[Vec<u8>]) -> Environment {
    let split: Vec<(&[u8], &[u8])> = entries
        .iter()
        .filter_map(|entry| {
            let end = entry.iter().position(|&b| b == b'=')?;
            Some((&entry[..end], &entry[end + 1..]))
        })
        .collect();
    let mut environment = JavaHashTable::with_initial_capacity(split.len() + 3);
    for (name, value) in split.iter().rev() {
        environment.put(EnvVariable(name.to_vec()), value.to_vec());
    }
    environment
}

/// `HashMap.clone()`: a new map presized for the size (`putMapEntries`), then the entries put in
/// the original's iteration order.
// Java (JDK 25.0.2): java.base/java/util/HashMap.java HashMap.clone, HashMap.putMapEntries;
// java.base unix ProcessEnvironment.java:96-99 ProcessEnvironment.environment
fn hash_map_clone(m: &Environment) -> Environment {
    let mut copy = JavaHashTable::new();
    copy.presize_for_put_all(m.len());
    for (name, value) in m.iter() {
        copy.put(name.clone(), value.clone());
    }
    copy
}

/// The table length of `environment()`'s copy of the process's environment, which `clear()`
/// keeps (0 when the copy has no table: an empty process environment).
fn cleared_copy_length() -> usize {
    static LENGTH: OnceLock<usize> = OnceLock::new();
    *LENGTH.get_or_init(|| hash_map_clone(process_environment()).capacity())
}

/// An empty map that grows as a `HashMap` emptied by `clear()` whose table has `length` slots:
/// for a length above 0, `new HashMap<>(length)` allocates that length on its first put with the
/// threshold the copy's own first put gave it (the same branch of `HashMap.resize`), and `clear`
/// changes neither; for 0 (no table), `new HashMap<>()`.
// Java (JDK 25.0.2): java.base/java/util/HashMap.java HashMap.clear, HashMap.resize
fn cleared(length: usize) -> Environment {
    if length == 0 {
        JavaHashTable::new()
    } else {
        JavaHashTable::with_initial_capacity(length)
    }
}

/// `ProcessEnvironment`'s map: `HashMap<Variable, Value>`, each as the platform bytes.
type Environment = JavaHashTable<EnvVariable, Vec<u8>>;

/// `ProcessEnvironment.Variable`: a name as its platform bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct EnvVariable(Vec<u8>);

impl JavaHashKey for EnvVariable {
    // Java (JDK 25.0.2): java.base unix ProcessEnvironment.java:150-152 ExternalData.hashCode
    // (Arrays.hashCode(byte[]): signed bytes)
    fn java_hash_code(&self) -> i32 {
        self.0.iter().fold(1i32, |h, &b| {
            h.wrapping_mul(31).wrapping_add(b as i8 as i32)
        })
    }

    // Java (JDK 25.0.2): java.base unix ProcessEnvironment.java:179-181 Variable.compareTo
    // (Arrays.compare(byte[], byte[]): signed bytes, then the length)
    fn compare_comparable(&self, other: &Self) -> Option<CmpOrdering> {
        for (a, b) in self.0.iter().zip(other.0.iter()) {
            let c = (*a as i8).cmp(&(*b as i8));
            if c != CmpOrdering::Equal {
                return Some(c);
            }
        }
        Some(self.0.len().cmp(&other.0.len()))
    }

    fn java_class_name(&self) -> &str {
        "java.lang.ProcessEnvironment$Variable"
    }
}

/// Children are started in a new session (see [`set_start_children_in_new_session`]).
static NEW_SESSION: AtomicBool = AtomicBool::new(false);

/// Starts every later child in a session of its own (`setsid`), without a controlling terminal.
///
/// PORT: Blaze only. Outside `--batch` Bazel's server is a daemon: the client starts it with
/// `ExecuteDaemon` (`src/main/tools/daemonize.cc`: `setsid`), so the processes the server starts
/// have no controlling terminal and do not receive the terminal's signals; a Ctrl-C reaches only
/// the client, which cancels the command. Blaze runs that server in the client's process, so the
/// in-process server calls this to give its children the session Bazel's server would have. In
/// `--batch` mode the JVM is the client's process (`execv`) and its children share its terminal,
/// as here by default.
pub fn set_start_children_in_new_session(new_session: bool) {
    NEW_SESSION.store(new_session, Ordering::SeqCst);
}

/// The message of an exception the JDK's native process start throws for a failure the child
/// reports: `Exec failed, error: <errno> (<detail>) `, with an empty internal detail at the end.
// Java (JDK 25.0.2): java.base unix/native/libjava/ProcessImpl_md.c:812 forkAndExec, :389
// throwIOException, :334 throwIOExceptionImpl (the format at :320)
fn exec_failed_message(errnum: i32) -> String {
    format!("Exec failed, error: {errnum} ({}) ", error_detail(errnum))
}

/// The message of the IOException `ProcessBuilder.start` throws when the child reports `errnum`,
/// for callers that start a process without [`JavaProcessBuilder`].
// Java (JDK 25.0.1): java.base/java/lang/ProcessBuilder.java:1110-1111 ProcessBuilder.start, with
// the detail of exec_failed_message
pub fn exec_failed_start_message(program: &str, directory: Option<&str>, errnum: i32) -> String {
    cannot_run_program(program, directory, &exec_failed_message(errnum))
}

/// `Cannot run program "<program>"`, the working directory if there is one, and `detail`.
// Java (JDK 25.0.1): java.base/java/lang/ProcessBuilder.java:1110-1111 ProcessBuilder.start
fn cannot_run_program(program: &str, directory: Option<&str>, detail: &str) -> String {
    format!(
        "Cannot run program \"{program}\"{}: {detail}",
        match directory {
            None => String::new(),
            Some(d) => format!(" (in directory \"{d}\")"),
        }
    )
}

/// The error text in that message: the system's for `errnum`, and `unknown` for a number the
/// system does not know.
// Java (JDK 25.0.2): java.base unix/native/libjava/ProcessImpl_md.c:342-351
// throwIOExceptionImpl, jni_util_md.c:64 getErrorString (the XSI strerror_r, which libc's
// strerror_r is on Linux)
fn error_detail(errnum: i32) -> String {
    // PORT: Java prints `none` for errno 0 (ProcessImpl_md.c:349-350). Its callers that pass 0
    // are all the default mechanism's spawn helper or its fail pipe: the literal zeros at :412
    // (by way of :789) and :796, and the sites that pass `errno` where no failed call need have
    // set it after :694 cleared it: :775 after :585-588, and the short reads of the fail pipe
    // at :803 and :815. Blaze starts the program with posix_spawn and has neither the helper
    // nor its pipe (the deviation at ExecPlan). Each caller here passes the errno of a call
    // that failed: os_errno (a failed call's raw errno), the two SpawnFailure::Child arms of
    // JavaProcessBuilder::start_impl (posix_spawn's result, or ENAMETOOLONG or ENOENT), and the
    // raw errno of std's failed spawn at blaze_runtime runtime.rs and blaze_remote
    // google_credentials.rs.
    if errnum == 0 {
        unreachable!("errno 0 has no caller: the JDK's `none` comes only from its spawn helper");
    }
    let mut buf = [0 as c_char; 1024];
    // SAFETY: buf is valid for buf.len() bytes; the XSI strerror_r NUL-terminates it.
    let rc = unsafe { libc::strerror_r(errnum, buf.as_mut_ptr(), buf.len()) };
    if rc == libc::EINVAL {
        return "unknown".to_string();
    }
    // SAFETY: NUL-terminated by strerror_r.
    let message = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) };
    // A platform string (JNU_NewStringPlatform; ISO-8859-1 for Bazel's server).
    blaze_util::string_encoding::latin1_decode(message.to_bytes()).into_owned()
}

/// The detail the JDK adds to an internal error of a start under the default launch mechanism
/// (`POSIX_SPAWN`; Bazel does not set `jdk.lang.Process.launchMechanism`). The text is from
/// the JDK-run record
/// (~/.cache/blaze/work/debugger-fix/jdk-process-failure/record.txt, sha256 e23547d4…,
/// made by scripts/jdk-process-failure-probe; lines 2, 3 and 19).
// Java (JDK 25.0.2): java.base unix/native/libjava/ProcessImpl_md.c:322-331, :374-378
// throwInternalIOException
const SPAWN_HELPER_INTERNAL_ERROR_DETAIL: &str = "\nPossible reasons:\n  - Spawn helper ran into JDK version mismatch\n  - Spawn helper ran into unexpected internal error\n  - Spawn helper was terminated by another process\nPossible solutions:\n  - Restart JVM, especially after in-place JDK updates\n  - Check system logs for JDK-related errors\n  - Re-install JDK to fix permission/versioning problems\n  - Switch to legacy launch mechanism with -Djdk.lang.Process.launchMechanism=FORK\n";

/// The message of an exception the JDK's native process start throws for a failure in the
/// parent: `<what>, error: <errno> (<detail>) ` and the default mechanism's internal detail.
// Java (JDK 25.0.2): java.base unix/native/libjava/ProcessImpl_md.c:374 throwInternalIOException,
// :334 throwIOExceptionImpl (the format at :320)
// PORT: the records hold errno 24 (the pipes), errno 11 (the spawn; jdk-process-failure) and
// errno 12 (the spawn; jdk-process-errno, sha256 fefd85fb…); any other errno is written in
// the same layout, which no record checks.
fn internal_error_message(what: &str, errnum: i32) -> String {
    format!(
        "{what}, error: {errnum} ({}) {SPAWN_HELPER_INTERNAL_ERROR_DETAIL}",
        error_detail(errnum)
    )
}

/// The message for a pipe the parent cannot make: the words are `Bad file descriptor` whatever
/// the errno is.
// Java (JDK 25.0.2): java.base unix/native/libjava/ProcessImpl_md.c:729-736 forkAndExec
fn pipe_failed_message(e: &io::Error) -> String {
    internal_error_message("Bad file descriptor", os_errno(e))
}

/// The errno of a failed system call (`pipe2`, `fcntl`, the `posix_spawn` preparation all
/// report one).
fn os_errno(e: &io::Error) -> i32 {
    e.raw_os_error()
        .expect("a failed system call carries its errno")
}

/// The message of the IOException `ProcessBuilder.start` throws for a command with a NUL
/// character in it, before anything is started, for callers that start a process without
/// [`JavaProcessBuilder`], the same under every launch mechanism. The text is from
/// the JDK-run record
/// (~/.cache/blaze/work/debugger-fix/jdk-process-failure/record.txt, sha256 e23547d4…,
/// made by scripts/jdk-process-failure-probe; line 1).
// Java (JDK 25.0.1): java.base/java/lang/ProcessBuilder.java:1073 ProcessBuilder.start
pub fn nul_in_command_message() -> &'static str {
    "invalid null character in command"
}

fn pipe() -> io::Result<(File, OwnedFd)> {
    // Both ends are close-on-exec; the child gets its end through a `dup2` file action.
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: fds is a valid 2-element array.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: both descriptors are fresh and owned here.
    unsafe { Ok((File::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1]))) }
}

// Java: java/io/FileOutputStream.java <init>(File, boolean); the FileNotFoundException message is
// "<path> (<reason>)".
fn open_redirect(f: &JavaFile, append: bool) -> Result<OwnedFd, String> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).mode(0o666);
    if append {
        options.append(true);
    } else {
        options.truncate(true);
    }
    match options.open(blaze_util::string_encoding::internal_to_platform(
        f.get_path(),
    )) {
        Ok(file) => Ok(OwnedFd::from(file)),
        Err(e) => Err(format!(
            "{} ({})",
            f.get_path(),
            match e.raw_os_error() {
                Some(errno) => strerror(errno),
                None => e.to_string(),
            }
        )),
    }
}

/// The parent's `PATH` split as the JDK does (`ProcessImpl_md.c` `effectivePathv`): taken once,
/// `":/bin:/usr/bin"` when unset, empty components become `"./"`.
fn parent_pathv() -> &'static [Vec<u8>] {
    static PATHV: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    PATHV.get_or_init(|| {
        use std::os::unix::ffi::OsStrExt;
        let path: Vec<u8> = match std::env::var_os("PATH") {
            Some(p) => p.as_bytes().to_vec(),
            None => b":/bin:/usr/bin".to_vec(),
        };
        path.split(|b| *b == b':')
            .map(|c| {
                if c.is_empty() {
                    b"./".to_vec()
                } else {
                    c.to_vec()
                }
            })
            .collect()
    })
}

enum Candidate {
    Exec {
        file: CString,
        sh_argv: Vec<CString>,
    },
    TooLong,
}

/// Everything the child needs to run `JDK_execvpe`, prepared in the parent.
///
/// PORT: the JDK on Linux starts children with `posix_spawn` (`jdk.lang.Process.launchMechanism`
/// defaults to `POSIX_SPAWN`; the spawned `jspawnhelper` runs `childproc.c`), which never copies
/// the parent's address space: the kernel's overcommit heuristic does not account the parent's
/// mappings, so a server with hundreds of large thread stacks can still start children (`fork`
/// fails with ENOMEM there). Blaze calls glibc's `posix_spawn` directly (also `CLONE_VM |
/// CLONE_VFORK`) with `childproc.c`'s steps as file actions (redirections, `chdir`, closing every
/// descriptor above 2) and runs `JDK_execvpe`'s search in the parent, one `posix_spawn` per
/// candidate: a candidate that fails to exec leaves no child (glibc reaps it) and reports the
/// `errno` the child's `execve` got, so the same program is found and the same error is
/// reported.
struct ExecPlan {
    search: bool,
    empty_file: bool,
    candidates: Vec<Candidate>,
    _argv: Vec<CString>,
    argv_ptrs: Vec<*const c_char>,
    _envp: Vec<CString>,
    envp_ptrs: Vec<*const c_char>,
    sh_argv_ptrs: Vec<Vec<*const c_char>>,
}

// SAFETY: the raw pointers point into CStrings owned by the same struct; they are only read.
unsafe impl Send for ExecPlan {}
// SAFETY: as above.
unsafe impl Sync for ExecPlan {}

fn cstring(s: &[u8]) -> CString {
    CString::new(s).expect("NUL checked by caller")
}

/// The bytes the JVM passes to the system for a Java `String` (argv, environment, a directory):
/// encoded with `sun.jnu.encoding`, which is ISO-8859-1 for Bazel's server (`blaze.cc` starts it
/// in the `en_US.ISO-8859-1` locale), so that an internal string reaches the system as its bytes.
// Java: com/google/devtools/build/lib/util/StringEncoding.java:104 StringEncoding.internalToPlatform
// (the identity in that locale; the encoding itself is the JDK's, here)
fn platform_bytes(s: &str) -> std::borrow::Cow<'_, [u8]> {
    blaze_util::string_encoding::latin1_encode_lossy(s)
}

impl ExecPlan {
    fn new(argv: &[String], env: &Environment) -> ExecPlan {
        let argv_c: Vec<CString> = argv.iter().map(|a| cstring(&platform_bytes(a))).collect();
        // The block in the map's iteration order, `name=value` each.
        // PORT: exact for a given process environment (its size sets the copy's table length,
        // see `cleared_copy_length`). Whether Blaze's process holds the environment Bazel's
        // server JVM holds (the client starts the server, blaze.cc) is outside this module.
        // Java (JDK 25.0.2): java.base unix ProcessEnvironment.java:271-293
        // StringEnvironment.toEnvironmentBlock
        let envp_c: Vec<CString> = env
            .iter()
            .map(|(k, v)| {
                let mut entry = Vec::with_capacity(k.0.len() + 1 + v.len());
                entry.extend_from_slice(&k.0);
                entry.push(b'=');
                entry.extend_from_slice(v);
                cstring(&entry)
            })
            .collect();
        let file = platform_bytes(&argv[0]);
        let file: &[u8] = &file;
        let empty_file = file.is_empty();
        let search = !file.contains(&b'/');
        let mut candidates = Vec::new();
        let make_sh_argv = |f: &CString| -> Vec<CString> {
            let mut v = vec![cstring(b"/bin/sh"), f.clone()];
            v.extend(argv_c[1..].iter().cloned());
            v
        };
        if !empty_file {
            if search {
                let path_max = libc::PATH_MAX as usize;
                for dir in parent_pathv() {
                    if file.len() + dir.len() + 2 >= path_max {
                        candidates.push(Candidate::TooLong);
                        continue;
                    }
                    let mut expanded = dir.clone();
                    if expanded.last() != Some(&b'/') {
                        expanded.push(b'/');
                    }
                    expanded.extend_from_slice(file);
                    let f = cstring(&expanded);
                    let sh_argv = make_sh_argv(&f);
                    candidates.push(Candidate::Exec { file: f, sh_argv });
                }
            } else {
                let f = cstring(file);
                let sh_argv = make_sh_argv(&f);
                candidates.push(Candidate::Exec { file: f, sh_argv });
            }
        }
        let mut argv_ptrs: Vec<*const c_char> = argv_c.iter().map(|c| c.as_ptr()).collect();
        argv_ptrs.push(std::ptr::null());
        let mut envp_ptrs: Vec<*const c_char> = envp_c.iter().map(|c| c.as_ptr()).collect();
        envp_ptrs.push(std::ptr::null());
        let sh_argv_ptrs = candidates
            .iter()
            .map(|c| match c {
                Candidate::Exec { sh_argv, .. } => {
                    let mut v: Vec<*const c_char> = sh_argv.iter().map(|c| c.as_ptr()).collect();
                    v.push(std::ptr::null());
                    v
                }
                Candidate::TooLong => Vec::new(),
            })
            .collect();
        ExecPlan {
            search,
            empty_file,
            candidates,
            _argv: argv_c,
            argv_ptrs,
            _envp: envp_c,
            envp_ptrs,
            sh_argv_ptrs,
        }
    }

    // Java (JDK 25.0.2): java.base unix/native/libjava/childproc.c:262-335 JDK_execvpe and
    // :238 execve_with_shell_fallback. Returns the child's pid, or why no child started: the
    // `errno` of the last attempt as the JDK child reports it, or a failure to prepare the spawn.
    fn spawn(
        &self,
        dir: Option<&std::ffi::CStr>,
        stdio: [Option<libc::c_int>; 3],
    ) -> Result<i32, SpawnFailure> {
        if self.empty_file {
            return Err(SpawnFailure::Child(libc::ENOENT));
        }
        let actions = SpawnActions::new(dir, stdio).map_err(SpawnFailure::Setup)?;
        let attr = SpawnAttr::new().map_err(SpawnFailure::Setup)?;
        let mut errno = 0;
        let mut sticky_errno = 0;
        for (i, cand) in self.candidates.iter().enumerate() {
            match cand {
                Candidate::TooLong => {
                    errno = libc::ENAMETOOLONG;
                    continue;
                }
                Candidate::Exec { file, .. } => {
                    match posix_spawn(file, &actions, &attr, &self.argv_ptrs, &self.envp_ptrs) {
                        Ok(pid) => return Ok(pid),
                        Err(e) => errno = e,
                    }
                    if errno == libc::ENOEXEC {
                        match posix_spawn(
                            c"/bin/sh",
                            &actions,
                            &attr,
                            &self.sh_argv_ptrs[i],
                            &self.envp_ptrs,
                        ) {
                            Ok(pid) => return Ok(pid),
                            Err(e) => errno = e,
                        }
                    }
                }
            }
            if !self.search {
                break;
            }
            // There are 3 responses to various classes of errno: return immediately, continue
            // (especially for ENOENT), or continue with "sticky" errno.
            match errno {
                libc::EACCES => sticky_errno = errno,
                libc::ENOENT
                | libc::ENOTDIR
                | libc::ELOOP
                | libc::ESTALE
                | libc::ENODEV
                | libc::ETIMEDOUT => {}
                _ => return Err(SpawnFailure::Child(errno)),
            }
        }
        if sticky_errno != 0 {
            errno = sticky_errno;
        }
        Err(SpawnFailure::Child(errno))
    }
}

/// Why [`ExecPlan::spawn`] started no child.
enum SpawnFailure {
    /// Preparing the file actions or attributes failed, in the parent (Blaze only).
    Setup(io::Error),
    /// The `errno` of the failed step, as the JDK's child reports it to the parent.
    Child(i32),
}

/// `posix_spawn(3)`: the child's pid, or the error number (of a failed file action or exec).
fn posix_spawn(
    file: &std::ffi::CStr,
    actions: &SpawnActions,
    attr: &SpawnAttr,
    argv: &[*const c_char],
    envp: &[*const c_char],
) -> Result<i32, i32> {
    let mut pid: libc::pid_t = 0;
    // SAFETY: all pointers are valid, NUL-terminated as posix_spawn requires, and outlive the
    // call; the actions and attributes are initialized.
    let rc = unsafe {
        libc::posix_spawn(
            &mut pid,
            file.as_ptr(),
            &actions.0,
            &attr.0,
            argv.as_ptr() as *const *mut c_char,
            envp.as_ptr() as *const *mut c_char,
        )
    };
    if rc == 0 { Ok(pid) } else { Err(rc) }
}

/// `childproc.c`'s steps before the exec, as `posix_spawn` file actions: stdin, stdout and
/// stderr from the given descriptors (`None`: the child keeps the parent's), `chdir` to the
/// working directory, and every other descriptor closed (`closeDescriptors`).
struct SpawnActions(libc::posix_spawn_file_actions_t);

impl SpawnActions {
    fn new(
        dir: Option<&std::ffi::CStr>,
        stdio: [Option<libc::c_int>; 3],
    ) -> io::Result<SpawnActions> {
        let mut actions = std::mem::MaybeUninit::<libc::posix_spawn_file_actions_t>::uninit();
        // SAFETY: initializes the value.
        check_rc(unsafe { libc::posix_spawn_file_actions_init(actions.as_mut_ptr()) })?;
        // SAFETY: initialized above.
        let mut actions = SpawnActions(unsafe { actions.assume_init() });
        for (target, fd) in stdio.into_iter().enumerate() {
            let Some(fd) = fd else { continue };
            // SAFETY: initialized actions; plain integers.
            check_rc(unsafe {
                libc::posix_spawn_file_actions_adddup2(&mut actions.0, fd, target as libc::c_int)
            })?;
        }
        if let Some(dir) = dir {
            // SAFETY: initialized actions; NUL-terminated path (copied by glibc).
            check_rc(unsafe {
                libc::posix_spawn_file_actions_addchdir_np(&mut actions.0, dir.as_ptr())
            })?;
        }
        // SAFETY: initialized actions.
        check_rc(unsafe { libc::posix_spawn_file_actions_addclosefrom_np(&mut actions.0, 3) })?;
        Ok(actions)
    }
}

impl Drop for SpawnActions {
    fn drop(&mut self) {
        // SAFETY: initialized in `new`.
        unsafe {
            libc::posix_spawn_file_actions_destroy(&mut self.0);
        }
    }
}

/// The child's signal state: an empty signal mask and `SIGPIPE` at its default (Rust ignores
/// it in the parent; the JVM's children get the default disposition), and a new session when
/// [`set_start_children_in_new_session`] asked for one.
struct SpawnAttr(libc::posix_spawnattr_t);

impl SpawnAttr {
    fn new() -> io::Result<SpawnAttr> {
        let mut attr = std::mem::MaybeUninit::<libc::posix_spawnattr_t>::uninit();
        // SAFETY: initializes the value.
        check_rc(unsafe { libc::posix_spawnattr_init(attr.as_mut_ptr()) })?;
        // SAFETY: initialized above.
        let mut attr = SpawnAttr(unsafe { attr.assume_init() });
        // SAFETY: sigset_t values are initialized by sigemptyset before use; attr is valid.
        unsafe {
            let mut empty = std::mem::zeroed::<libc::sigset_t>();
            libc::sigemptyset(&mut empty);
            check_rc(libc::posix_spawnattr_setsigmask(&mut attr.0, &empty))?;
            let mut default = std::mem::zeroed::<libc::sigset_t>();
            libc::sigemptyset(&mut default);
            libc::sigaddset(&mut default, libc::SIGPIPE);
            check_rc(libc::posix_spawnattr_setsigdefault(&mut attr.0, &default))?;
        }
        let mut flags = libc::POSIX_SPAWN_SETSIGMASK | libc::POSIX_SPAWN_SETSIGDEF;
        if NEW_SESSION.load(Ordering::SeqCst) {
            flags |= libc::POSIX_SPAWN_SETSID as libc::c_int;
        }
        // SAFETY: initialized attr.
        check_rc(unsafe { libc::posix_spawnattr_setflags(&mut attr.0, flags as libc::c_short) })?;
        Ok(attr)
    }
}

impl Drop for SpawnAttr {
    fn drop(&mut self) {
        // SAFETY: initialized in `new`.
        unsafe {
            libc::posix_spawnattr_destroy(&mut self.0);
        }
    }
}

fn check_rc(rc: libc::c_int) -> io::Result<()> {
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(rc))
    }
}

struct ProcState {
    /// The child was handed to a reaper thread (see `Drop`); nobody else may wait for it.
    reaped: bool,
    exit_code: Option<i32>,
}

impl ProcState {
    // Java: java/lang/ProcessImpl.java hasExited (set by the reaper; here we reap on demand).
    fn has_exited(&mut self, pid: u32) -> bool {
        if self.exit_code.is_some() {
            return true;
        }
        if self.reaped {
            return false;
        }
        let mut status: libc::c_int = 0;
        // SAFETY: plain syscall on our own, not yet reaped child.
        let rc = unsafe { libc::waitpid(pid as libc::pid_t, &mut status, libc::WNOHANG) };
        if rc == pid as libc::pid_t {
            // Java: ProcessHandleImpl_unix.c waitForProcessExit: WIFEXITED -> WEXITSTATUS,
            // WIFSIGNALED -> 0x80 + WTERMSIG.
            let code = if libc::WIFEXITED(status) {
                libc::WEXITSTATUS(status)
            } else if libc::WIFSIGNALED(status) {
                0x80 + libc::WTERMSIG(status)
            } else {
                status
            };
            self.exit_code = Some(code);
            return true;
        }
        false
    }
}

/// Port of `java.lang.Process` (Linux `ProcessImpl`).
pub struct JavaProcess {
    pid: u32,
    pidfd: Option<OwnedFd>,
    state: Mutex<ProcState>,
    stdin: Mutex<Option<File>>,
    stdout: Mutex<Option<Box<dyn Read + Send>>>,
    stderr: Mutex<Option<Box<dyn Read + Send>>>,
}

impl JavaProcess {
    /// `Process.pid()`.
    pub fn pid(&self) -> i64 {
        self.pid as i64
    }

    /// `Process.getOutputStream()`. PORT: ownership moves to the caller on the first call; later
    /// calls return `None`.
    pub fn get_output_stream(&self) -> Option<Box<dyn io::Write + Send>> {
        self.stdin
            .lock()
            .take()
            .map(|s| Box::new(s) as Box<dyn io::Write + Send>)
    }

    /// `Process.getInputStream()` (the child's stdout). PORT: ownership moves on the first call.
    pub fn get_input_stream(&self) -> Option<Box<dyn Read + Send>> {
        self.stdout.lock().take()
    }

    /// `Process.getErrorStream()`. PORT: ownership moves on the first call.
    pub fn get_error_stream(&self) -> Option<Box<dyn Read + Send>> {
        self.stderr.lock().take()
    }

    /// `Process.isAlive()`.
    pub fn is_alive(&self) -> bool {
        !self.state.lock().has_exited(self.pid)
    }

    /// `Process.exitValue()`.
    pub fn exit_value(&self) -> i32 {
        let mut state = self.state.lock();
        if !state.has_exited(self.pid) {
            panic!("IllegalThreadStateException: process hasn't exited");
        }
        state.exit_code.unwrap()
    }

    // Java (JDK 25.0.1): java.base/java/lang/ProcessImpl.java:458 ProcessImpl.destroy(boolean),
    // Linux
    fn destroy_impl(&self, force: bool) {
        // Signal only a child not yet reaped: once reaped, its pid may belong to another
        // process. The reap takes the same lock, so the pid stays ours while we hold it.
        let mut state = self.state.lock();
        if !state.has_exited(self.pid) {
            // SAFETY: plain syscall on a pid we have not reaped.
            unsafe {
                libc::kill(
                    self.pid as libc::pid_t,
                    if force { libc::SIGKILL } else { libc::SIGTERM },
                );
            }
        }
        // PORT: the JDK also closes the parent's ends of stdin/stdout/stderr here. Ownership of
        // those streams has moved to their readers/writers already, so they are not closed; the
        // readers see EOF when the process dies, as Java's blocked readers do.
    }

    /// `Process.destroy()`: SIGTERM.
    pub fn destroy(&self) {
        self.destroy_impl(false);
    }

    /// `Process.destroyForcibly()`: SIGKILL.
    pub fn destroy_forcibly(&self) {
        self.destroy_impl(true);
    }

    /// `Process.waitFor()`.
    // Java (JDK 25.0.1): java.base/java/lang/ProcessImpl.java:419 ProcessImpl.waitFor
    pub fn wait_for(&self) -> Result<i32, InterruptedException> {
        loop {
            {
                let mut state = self.state.lock();
                if state.has_exited(self.pid) {
                    return Ok(state.exit_code.unwrap());
                }
            }
            thread_interrupt::wait_readable(self.pidfd.as_ref().map(|f| f.as_raw_fd()), None)?;
        }
    }

    /// `Process.waitFor(long, TimeUnit.MILLISECONDS)`.
    // Java (JDK 25.0.1): java.base/java/lang/ProcessImpl.java:431 ProcessImpl.waitFor(long,
    // TimeUnit)
    pub fn wait_for_millis(&self, timeout_millis: i64) -> Result<bool, InterruptedException> {
        if self.state.lock().has_exited(self.pid) {
            return Ok(true);
        }
        if timeout_millis <= 0 {
            return Ok(false);
        }
        let deadline = Instant::now().checked_add(Duration::from_millis(timeout_millis as u64));
        loop {
            let remaining = deadline.map(|d| d.saturating_duration_since(Instant::now()));
            thread_interrupt::wait_readable(self.pidfd.as_ref().map(|f| f.as_raw_fd()), remaining)?;
            if self.state.lock().has_exited(self.pid) {
                return Ok(true);
            }
            if let Some(d) = deadline
                && Instant::now() >= d
            {
                return Ok(false);
            }
        }
    }
}

impl Drop for JavaProcess {
    fn drop(&mut self) {
        // The JDK's process reaper thread reaps every child whether or not anyone waits for it.
        // Do the same for a child that is still running when its Process goes away.
        let pid = self.pid;
        let mut state = self.state.lock();
        if !state.has_exited(pid) && !state.reaped {
            state.reaped = true;
            let _ = std::thread::Builder::new()
                .name("process reaper".to_string())
                .spawn(move || {
                    let mut status: libc::c_int = 0;
                    // SAFETY: blocking wait for our own child, which nobody else waits for.
                    unsafe {
                        libc::waitpid(pid as libc::pid_t, &mut status, 0);
                    }
                });
        }
    }
}

#[cfg(test)]
mod environment_tests {
    use super::{EnvVariable, cleared, environment_snapshot, hash_map_clone};

    fn names(n: usize) -> Vec<Vec<u8>> {
        (0..n)
            .map(|i| format!("VAR_{i}=v{i}").into_bytes())
            .collect()
    }

    /// `cleared` stands for a copy emptied by `clear()`. Removing every key empties a
    /// `HashMap` the way `clear` does as far as its table goes (neither shrinks it nor changes its
    /// threshold), so a copy with every key removed must grow, and iterate, as `cleared` of its
    /// length does. Not oracle-checked (HashMap.java's own rules on both sides).
    #[test]
    fn blaze_only_cleared_copy_and_presized_table_agree() {
        for size in [0usize, 1, 12, 13, 47, 100] {
            let snapshot = environment_snapshot(&names(size));
            let mut emptied = hash_map_clone(&snapshot);
            let length = emptied.capacity();
            for i in 0..size {
                assert!(emptied.remove(&EnvVariable(format!("VAR_{i}").into_bytes())));
            }
            let mut fresh = cleared(length);
            for k in 0..(3 * length.max(16)) {
                let key = format!("PUT_{k}").into_bytes();
                emptied.put(EnvVariable(key.clone()), Vec::new());
                fresh.put(EnvVariable(key), Vec::new());
                assert_eq!(emptied.capacity(), fresh.capacity(), "size {size}, put {k}");
            }
            let a: Vec<&Vec<u8>> = emptied.iter().map(|(k, _)| &k.0).collect();
            let b: Vec<&Vec<u8>> = fresh.iter().map(|(k, _)| &k.0).collect();
            assert_eq!(a, b, "size {size}");
        }
    }

    /// Two entries with one name: the first one's value stays; an entry without `=` is dropped.
    /// Not oracle-checked (ProcessEnvironment.java:68-77).
    #[test]
    fn blaze_only_snapshot_keeps_the_first_value_of_a_name() {
        let entries = vec![b"A=1".to_vec(), b"NOEQUALS".to_vec(), b"A=2".to_vec()];
        let snapshot = environment_snapshot(&entries);
        assert_eq!(snapshot.len(), 1);
        assert_eq!(
            snapshot.get(&EnvVariable(b"A".to_vec())),
            Some(&b"1".to_vec())
        );
    }

    /// The order of the oracle's action block: the server held 6 entries, the action's 22 were
    /// put in name order into the emptied copy, and the block came out in this order. Names,
    /// count and order from the oracle record
    /// ~/.cache/blaze/work/debugger-fix/probe/envorder-record.txt (sha256 49e7597f…, made by
    /// scripts/envorder-probe); the values here are placeholders.
    #[test]
    fn blaze_only_block_order_of_the_oracle_record() {
        let server: Vec<Vec<u8>> = SERVER_NAMES
            .iter()
            .map(|n| format!("{n}=x").into_bytes())
            .collect();
        let snapshot = environment_snapshot(&server);
        let mut environment = cleared(hash_map_clone(&snapshot).capacity());
        let mut put_order: Vec<&str> = ACTION_BLOCK.to_vec();
        put_order.sort();
        for name in put_order {
            environment.put(EnvVariable(name.as_bytes().to_vec()), b"x".to_vec());
        }
        let block: Vec<String> = environment
            .iter()
            .map(|(k, _)| String::from_utf8(k.0.clone()).unwrap())
            .collect();
        assert_eq!(block, ACTION_BLOCK);
    }

    /// The server block's names in the record (envorder-record.txt).
    const SERVER_NAMES: [&str; 6] = [
        "EO_SERVER_ONE",
        "EO_SERVER_TWO",
        "HOME",
        "LANG",
        "LC_ALL",
        "PATH",
    ];

    /// The action block's names in block order in the record (envorder-record.txt).
    const ACTION_BLOCK: [&str; 22] = [
        "HOTEL", "LIMA", "DELTA", "ROMEO", "MIKE", "JULIET", "ECHO", "INDIA", "TMPDIR", "CHARLIE",
        "GOLF", "QUEBEC", "NOVEMBER", "PAPA", "ALPHA", "FOXTROT", "KILO", "BRAVO", "PATH", "OSCAR",
        "TANGO", "SIERRA",
    ];

    /// `Arrays.hashCode(byte[])` over signed bytes. Not oracle-checked: values worked out from
    /// the definition (31 * h + b, starting at 1).
    #[test]
    fn blaze_only_variable_hash_code_uses_signed_bytes() {
        use blaze_util::java_hash_map::JavaHashKey;
        assert_eq!(EnvVariable(Vec::new()).java_hash_code(), 1);
        assert_eq!(EnvVariable(b"A".to_vec()).java_hash_code(), 31 + 65);
        assert_eq!(EnvVariable(vec![0xe9]).java_hash_code(), 31 - 23);
    }
}

#[cfg(test)]
mod exec_failed_tests {
    use super::{
        error_detail, exec_failed_message, exec_failed_start_message, internal_error_message,
        nul_in_command_message,
    };

    /// A pipe that cannot be made, out of descriptors: the cause's message in
    /// the JDK-run record
    /// (~/.cache/blaze/work/debugger-fix/jdk-process-failure/record.txt, sha256 e23547d4…,
    /// made by scripts/jdk-process-failure-probe; line 3, the default mechanism; the same at
    /// line 19 with a merged error stream).
    #[test]
    fn blaze_only_internal_error_message_of_a_pipe_out_of_descriptors() {
        assert_eq!(
            internal_error_message("Bad file descriptor", libc::EMFILE),
            "Bad file descriptor, error: 24 (Too many open files) \nPossible reasons:\n  - Spawn helper ran into JDK version mismatch\n  - Spawn helper ran into unexpected internal error\n  - Spawn helper was terminated by another process\nPossible solutions:\n  - Restart JVM, especially after in-place JDK updates\n  - Check system logs for JDK-related errors\n  - Re-install JDK to fix permission/versioning problems\n  - Switch to legacy launch mechanism with -Djdk.lang.Process.launchMechanism=FORK\n"
        );
    }

    /// A spawn that fails at the process limit: the cause's message in
    /// the JDK-run record
    /// (~/.cache/blaze/work/debugger-fix/jdk-process-failure/record.txt, sha256 e23547d4…,
    /// made by scripts/jdk-process-failure-probe; line 2, the default mechanism).
    #[test]
    fn blaze_only_internal_error_message_of_a_spawn_at_the_process_limit() {
        assert_eq!(
            internal_error_message("posix_spawn failed", libc::EAGAIN),
            "posix_spawn failed, error: 11 (Resource temporarily unavailable) \nPossible reasons:\n  - Spawn helper ran into JDK version mismatch\n  - Spawn helper ran into unexpected internal error\n  - Spawn helper was terminated by another process\nPossible solutions:\n  - Restart JVM, especially after in-place JDK updates\n  - Check system logs for JDK-related errors\n  - Re-install JDK to fix permission/versioning problems\n  - Switch to legacy launch mechanism with -Djdk.lang.Process.launchMechanism=FORK\n"
        );
    }

    /// A NUL in the command: the JDK-run record
    /// (~/.cache/blaze/work/debugger-fix/jdk-process-failure/record.txt, sha256 e23547d4…,
    /// made by scripts/jdk-process-failure-probe; line 1).
    #[test]
    fn blaze_only_nul_in_command_message() {
        assert_eq!(
            nul_in_command_message(),
            "invalid null character in command"
        );
    }

    /// The detail of a known errno is the system's text, as in exec-6's oracle record
    /// (~/.cache/blaze/work/exec-6/probe-winsb-oracle/record.txt, lines 32-35).
    #[test]
    fn exec_failed_message_of_enoent() {
        assert_eq!(
            exec_failed_message(libc::ENOENT),
            "Exec failed, error: 2 (No such file or directory) "
        );
    }

    /// With a working directory: the whole line of exec-6's oracle record
    /// (~/.cache/blaze/work/exec-6/probe-winsb-oracle/record.txt, lines 32-35).
    #[test]
    fn exec_failed_start_message_with_a_directory() {
        assert_eq!(
            exec_failed_start_message("BazelSandbox.exe", Some("."), libc::ENOENT),
            "Cannot run program \"BazelSandbox.exe\" (in directory \".\"): Exec failed, error: 2 (No such file or directory) "
        );
    }

    /// Without a working directory (ProcessBuilder.java:1110-1111). Not oracle-checked.
    #[test]
    fn exec_failed_start_message_without_a_directory() {
        assert_eq!(
            exec_failed_start_message("thisisnotreal", None, libc::ENOENT),
            "Cannot run program \"thisisnotreal\": Exec failed, error: 2 (No such file or directory) "
        );
    }

    /// Not oracle-checked: a number the C library does not know (ProcessImpl_md.c:344-347,
    /// jni_util_md.c:64).
    #[test]
    fn error_detail_of_an_unknown_errno_is_unknown() {
        assert_eq!(error_detail(4000), "unknown");
    }
}
