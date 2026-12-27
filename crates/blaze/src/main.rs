//! The `blaze` binary: the client (`src/main/cpp/main.cc`) and the server (`Bazel.main`) in one
//! executable.
//!
//! The client starts this binary as its server (`BLAZE_SERVER_MODE=daemon`, or Bazel's own
//! client with `--server_javabase=<dir>` whose `bin/java` is this binary) with the argument
//! vector `GetServerExeArgs` builds for the JVM; `main` recognises that vector and runs
//! `Bazel.main`. Otherwise it is the client, whose default server runs in this process
//! ([`InProcessServer`]).

mod embedded;

use std::sync::Arc;

#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

/// Tune jemalloc for Blaze's high-thread-count blocking Skyframe pool (`BatchPool` can spawn
/// 100+ threads, so capping arenas avoids per-thread fragmentation while fast decay returns
/// freed pages promptly). Slabs of several pages: jemalloc keeps a record of 128 bytes for each,
/// and by default the slabs of the sizes that an analysis has by the million are one page.
#[unsafe(export_name = "_rjem_malloc_conf")]
pub static MALLOC_CONF: &[u8] = b"narenas:16,dirty_decay_ms:500,muzzy_decay_ms:500,\
      slab_sizes:1-16:2|17-32:4|33-128:8|129-512:16|513-4096:16\0";

fn trim_jemalloc() {
    // MALLCTL_ARENAS_ALL = 4096: purge dirty/muzzy pages across all arenas immediately.
    let _ = unsafe { tikv_jemalloc_ctl::raw::write::<()>(b"arena.4096.purge\0", ()) };
}

use blaze_client::server::{InProcessServer, ServerStartup};
use blaze_protos::command_server::{RunRequest, RunResponse};
use blaze_runtime::runtime::BlazeRuntime;
use blaze_runtime::version_info::{BlazeVersionInfo, try_get_build_info};

/// `Bazel.main`: the Bazel modules and `BlazeRuntime.main`, called in-process by the client.
// Java: com/google/devtools/build/lib/bazel/Bazel.java:0 Bazel.main
struct BazelServer;

impl BazelServer {
    // Java: com/google/devtools/build/lib/bazel/Bazel.java:109 Bazel.main
    fn init() {
        BlazeVersionInfo::set_build_info(try_get_build_info());
    }
}

impl InProcessServer for BazelServer {
    fn batch_main(&self, startup: &ServerStartup, args: Vec<String>) -> i32 {
        configure_jvm_flags(startup);
        Self::init();
        BlazeRuntime::batch_main(blaze_runtime::bazel_modules::bazel_modules(), args)
    }

    fn run_command(&self, startup: &ServerStartup, request: RunRequest) -> RunResponse {
        configure_jvm_flags(startup);
        Self::init();
        BlazeRuntime::server_main_single_command(
            blaze_runtime::bazel_modules::bazel_modules(),
            startup.startup_args().to_vec(),
            request,
        )
    }

    // PORT: in-process server only (see InProcessServer::set_crash_report).
    fn set_crash_report(
        &self,
        stdio: Option<std::fs::File>,
        abrupt_exit: Option<Arc<dyn Fn() -> i32 + Send + Sync>>,
    ) {
        blaze_runtime::bugreport::set_in_process_server_stdio(stdio);
        blaze_runtime::bugreport::set_in_process_abrupt_exit(abrupt_exit);
    }

    // Java: com/google/devtools/build/lib/server/CommandManager.java:99 CommandManager.doCancel
    fn canceller(&self) -> Arc<dyn Fn() + Send + Sync> {
        // The client calls this on the thread that then runs the command (`run_command`).
        blaze_runtime::interrupt::command_thread_canceller()
    }
}

/// What the JVM does with its flags before `main` that the server can observe
/// ([`blaze_runtime::runtime::configure_from_jvm_flags`]): it configures `java.util.logging`
/// from `-Djava.util.logging.config.file` (the client's `javalog.properties`), so the server
/// log is open before `Bazel.main` logs, and sets the system property
/// `BAZEL_TRACK_SOURCE_DIRECTORIES` from `-DBAZEL_TRACK_SOURCE_DIRECTORIES`.
fn configure_jvm_flags(startup: &ServerStartup) {
    blaze_runtime::runtime::configure_from_jvm_flags(
        &startup.server_exe_args[..startup.first_startup_arg],
    );
}

/// The `String[] args` of the server's `main` if `argv` is the argument vector a client starts
/// its server with (`GetServerExeArgs`: `argv[0]`, the JVM flags, `-jar <server jar>`, then the
/// startup options and, in `--batch` mode, the command): the arguments after `-jar <path>`.
///
/// PORT: Blaze only (lead's rule). A JVM reads its own flags up to `-jar`; the vector is a
/// server start iff some argument equals `-jar`, every argument between `argv[0]` and it
/// starts with `-` (every JVM flag `GetServerExeArgs` writes does), and among them is
/// [`ADD_OPENS_FLAG`], which `GetServerExeArgs` always writes and which is not a Bazel startup
/// option, so that a client invocation such as `blaze --batch -jar x build` stays a client
/// invocation (Bazel's client rejects `-jar` as an unknown startup option).
fn server_args(argv: &[String]) -> Option<Vec<String>> {
    let jar = argv.iter().skip(1).position(|a| a == "-jar")? + 1;
    if !argv[1..jar].iter().all(|a| a.starts_with('-')) {
        return None;
    }
    if !argv[1..jar].iter().any(|a| a == ADD_OPENS_FLAG) {
        return None;
    }
    // `-jar` is followed by the jar's path; the JVM's `main` gets what comes after it.
    // PORT: the JVM flags before `-jar` (`--host_jvm_args`, `-Xverify:none`, `-D...`, ...) are
    // skipped: the Blaze server is not a JVM. A flag the JVM rejects (`--host_jvm_args=-Xbogus`:
    // "Unrecognized option", the JVM exits 1 and the client prints "Server crashed during
    // startup" and exits 37) starts a Blaze server normally (recorded deviation; the
    // `startup-crash` case of scripts/server/interop-client reports it by name).
    if jar + 1 >= argv.len() {
        return None;
    }
    Some(argv[jar + 2..].to_vec())
}

/// The first JVM flag `GetServerExeArgs` writes after the prefix, unconditionally.
// Java: src/main/cpp/blaze.cc:390 GetServerExeArgs
const ADD_OPENS_FLAG: &str = "--add-opens=java.base/java.lang=ALL-UNNAMED";

fn main() {
    blaze_util::register_allocator_trim_hook(trim_jemalloc);
    // The raw bytes of each argument, as internal strings (one char per byte), as the C++
    // `main` gets them.
    // Java: src/main/cpp/main.cc:24 main
    let argv = blaze_client::argv_from_os();
    if let Some(args) = server_args(&argv) {
        // The JVM applies its flags (the flags before `-jar`): the logging configuration
        // and the system properties the server reads.
        let jar = argv.iter().position(|a| a == "-jar").expect("-jar");
        blaze_runtime::runtime::configure_from_jvm_flags(&argv[1..jar]);
        // The JVM: `Bazel.main(args)`.
        // Java: com/google/devtools/build/lib/bazel/Bazel.java:109 Bazel.main
        BazelServer::init();
        BlazeRuntime::main(blaze_runtime::bazel_modules::bazel_modules(), args);
    }
    // The in-process server's stdout and stderr are the client's: an EPIPE there is the
    // client's failed write of the command's output (blaze_events::io::set_broken_pipe_listener).
    blaze_events::io::set_broken_pipe_listener(blaze_client::blaze::in_process_broken_pipe);
    blaze_runtime::runtime::set_single_shot_fast_exit(true);
    let code = blaze_client::main(argv, &BazelServer, &embedded::archive());
    // Java's batch mode ends in `exit(batchMain(...))`: SIGKILL of every child process, then
    // `System.exit`, which runs the shutdown hooks.
    // Java: com/google/devtools/build/lib/runtime/BlazeRuntime.java:922 BlazeRuntime.main
    BlazeRuntime::exit(code);
}

#[cfg(test)]
mod tests {
    use super::server_args;

    fn v(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn server_args_after_the_jar() {
        assert_eq!(
            server_args(&v(&[
                "bazel(ws)",
                "--add-opens=java.base/java.lang=ALL-UNNAMED",
                "-Xverify:none",
                "-Djava.library.path=/ib",
                "-jar",
                "/ib/A-server.jar",
                "--max_idle_secs=10800",
                "--output_base=/ob",
            ])),
            Some(v(&["--max_idle_secs=10800", "--output_base=/ob"]))
        );
        assert_eq!(
            server_args(&v(&[
                "java",
                "--add-opens=java.base/java.lang=ALL-UNNAMED",
                "-Xverify:none",
                "-jar",
                "/j",
                "--batch",
                "--x",
                "build",
                "//:a"
            ])),
            Some(v(&["--batch", "--x", "build", "//:a"]))
        );
    }

    #[test]
    fn client_invocations_are_not_server_starts() {
        assert_eq!(server_args(&v(&["blaze", "build", "-jar", "x"])), None);
        assert_eq!(
            server_args(&v(&["blaze", "--batch", "build", "//:a"])),
            None
        );
        assert_eq!(server_args(&v(&["blaze"])), None);
        assert_eq!(server_args(&v(&["blaze", "-jar"])), None);
        // Startup options before `-jar`, but not the JVM flags of GetServerExeArgs.
        assert_eq!(
            server_args(&v(&["blaze", "--batch", "-jar", "x", "build"])),
            None
        );
        assert_eq!(
            server_args(&v(&["java", "-jar", "/j", "--batch", "build", "//:a"])),
            None
        );
    }
}
