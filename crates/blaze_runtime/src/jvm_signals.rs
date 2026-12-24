//! The signal behaviour of the JVM that runs Bazel's server (`BlazeRuntime.main`, server and
//! batch mode), as far as a client or `jvm.out` can observe it.
//!
//! PORT: Blaze only: the JVM installs these dispositions before `main`; Blaze's `main` is the
//! process entry, so [`install`] stands for them. The JVM installs handlers rather than ignoring
//! the signals, so a child process (an action, `run`'s binary in batch mode) starts with the
//! default dispositions after `exec`; the handlers here are installed the same way.
//! - `SIGPIPE`: the JVM's handler does nothing, so a write to a closed pipe or socket fails with
//!   `EPIPE` (an `IOException`) and never kills the process. This matters for the gRPC server,
//!   whose socket writes (hyper/h2, vectored without `MSG_NOSIGNAL`) would otherwise kill the
//!   server when a client goes away.
//! - `SIGQUIT`: HotSpot prints a thread dump to stdout (`jvm.out` for a server) and continues:
//!   the "Signal Dispatcher" thread writes "Full thread dump <VM>:" and every thread with its
//!   stack ([`write_full_thread_dump`]). PORT: declared deviation: the header names Blaze and its
//!   version instead of the JVM, and the threads are Blaze's own, with their kernel ids, the
//!   names Blaze gave them (cut to 15 bytes by Linux) and their Rust stacks
//!   (`blaze_util::thread_dumper`).
//! - `SIGTERM`, `SIGHUP`, `SIGINT` (each unless ignored when the process starts, as HotSpot
//!   leaves an ignored shutdown signal ignored): HotSpot's `Terminator` calls
//!   `Shutdown.exit(128 + signal)`:
//!   every shutdown hook runs (`ShutdownHooks` deletes the server's files; the worker processes'
//!   hooks destroy them; `VirtualCgroup`'s hook deletes the server's cgroup), then the process
//!   exits with status 143, 129 or 130. Bazel's own SIGINT handler (`crate::interrupt`,
//!   `BlazeRuntime.captureSigint` in batch mode) replaces the JVM's for a command and reverts to
//!   it after the second interrupt, so a third one is this `Shutdown.exit(130)` (review cgroups
//!   round 1, C1).

use std::sync::Once;
use std::sync::atomic::{AtomicI32, Ordering};

/// The write end of the pipe the terminating-signal handler writes to.
static TERMINATE_PIPE_WRITE: AtomicI32 = AtomicI32::new(-1);

/// The write end of the pipe the SIGQUIT handler writes to (the JVM's "Signal Dispatcher"
/// thread reads it and prints the thread dump).
static QUIT_PIPE_WRITE: AtomicI32 = AtomicI32::new(-1);

/// Wakes the "Signal Dispatcher" thread. Only async-signal-safe calls.
extern "C" fn on_quit(_signal: libc::c_int) {
    let fd = QUIT_PIPE_WRITE.load(Ordering::SeqCst);
    if fd >= 0 {
        let byte = 0u8;
        // SAFETY: write(2) is async-signal-safe; the buffer is one valid byte.
        unsafe {
            libc::write(fd, (&raw const byte).cast::<libc::c_void>(), 1);
        }
    }
}

/// HotSpot's thread dump on SIGQUIT (`VM_PrintThreads`): the "Full thread dump" header, then
/// each thread: `"<name>" #<id> nid=<id>`, its `java.lang.Thread.State`, its frames
/// (`\tat <frame>`) and an empty line. `product` names the program and its version (see the
/// module's note).
// Java (JDK): hotspot/share/runtime/threads.cpp Threads::print_on
pub fn write_full_thread_dump(
    out: &mut dyn std::io::Write,
    product: &str,
    threads: &[blaze_util::thread_dumper::DumpedThread],
) -> std::io::Result<()> {
    write_full_thread_dump_header(out, product)?;
    write_full_thread_dump_threads(out, threads)
}

/// The dump's header ("Full thread dump <product>:" and an empty line), flushed.
pub fn write_full_thread_dump_header(
    out: &mut dyn std::io::Write,
    product: &str,
) -> std::io::Result<()> {
    writeln!(out, "Full thread dump {product}:")?;
    writeln!(out)?;
    out.flush()
}

/// The dump's threads, after [`write_full_thread_dump_header`].
pub fn write_full_thread_dump_threads(
    out: &mut dyn std::io::Write,
    threads: &[blaze_util::thread_dumper::DumpedThread],
) -> std::io::Result<()> {
    for thread in threads {
        writeln!(out, "\"{}\" #{} nid={}", thread.name, thread.id, thread.id)?;
        writeln!(out, "   java.lang.Thread.State: {}", thread.state)?;
        for frame in &thread.frames {
            writeln!(out, "\tat {frame}")?;
        }
        writeln!(out)?;
    }
    out.flush()
}

/// The program and version the dump's header names: Blaze and its release name (also the
/// third header line of `--experimental_enable_thread_dump`'s files, `crate::thread_dump_module`).
pub(crate) fn thread_dump_product() -> String {
    format!(
        "Blaze ({})",
        crate::version_info::BlazeVersionInfo::instance().get_release_name()
    )
}

/// Starts the "Signal Dispatcher" thread and installs the SIGQUIT handler that wakes it.
fn install_quit_handler() {
    let mut fds: [libc::c_int; 2] = [-1, -1];
    // SAFETY: `fds` is a valid array of two ints.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        panic!(
            "IllegalStateException: pipe2: {}",
            std::io::Error::last_os_error()
        );
    }
    let (read_fd, write_fd) = (fds[0], fds[1]);
    // The handler must never block: with the pipe full (signals faster than the dispatcher
    // reads) a write fails with EAGAIN, and one pending byte already asks for a dump.
    // SAFETY: fcntl on a descriptor this function owns.
    unsafe {
        libc::fcntl(
            write_fd,
            libc::F_SETFL,
            libc::fcntl(write_fd, libc::F_GETFL) | libc::O_NONBLOCK,
        );
    }
    QUIT_PIPE_WRITE.store(write_fd, Ordering::SeqCst);
    std::thread::Builder::new()
        .name("Signal Dispatcher".to_owned())
        .spawn(move || {
            loop {
                let mut byte: u8 = 0;
                // SAFETY: reads one byte into a valid buffer.
                let n = unsafe { libc::read(read_fd, (&raw mut byte).cast::<libc::c_void>(), 1) };
                if n < 0
                    && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
                {
                    continue;
                }
                if n <= 0 {
                    return;
                }
                // The dump goes to the process's stdout (a server's jvm.out), and the process
                // goes on. PORT: HotSpot prints the whole dump within milliseconds, at a
                // safepoint, where no Java thread writes. Collecting the threads here takes longer
                // (the first dump of a process reads the binary's debug information to name the
                // frames, about a second), so the header is written and flushed first: a reader
                // that looks for the dump right after the signal (client_test.sh#test_sigquit
                // greps "Full thread dump" as soon as the command it interrupted returns) finds
                // it. The dump stays one critical section: the locks of stdout and of stderr
                // (which a server also writes to jvm.out) are held from the header to the last
                // thread, so no other output of the process's own writers lands inside it.
                use std::io::Write as _;
                let stdout = std::io::stdout();
                let mut out = stdout.lock();
                let stderr = std::io::stderr();
                let _err = stderr.lock();
                let _ = write_full_thread_dump_header(&mut out, &thread_dump_product());
                match blaze_util::thread_dumper::collect_threads() {
                    // PORT: not applicable, 2026-12-04 (docs/not-ported.md): HotSpot ends the
                    // dump with its VM's own threads ("VM Thread", "GC Thread#0", ...), the line
                    // `JNI global refs: N, weak refs: M` and the `Heap` summary (G1 regions,
                    // Metaspace); Blaze has no JVM and ends with the process's threads.
                    Ok(threads) => {
                        let _ = write_full_thread_dump_threads(&mut out, &threads);
                    }
                    // HotSpot's dump cannot fail; Blaze's collection can (the threads are read
                    // from /proc and interrupted by a signal). The header is not left without a
                    // sign that the dump is incomplete.
                    Err(e) => {
                        let _ = writeln!(out, "Thread dump failed: {e}");
                        let _ = out.flush();
                    }
                }
            }
        })
        .unwrap_or_else(|e| panic!("OutOfMemoryError: unable to create native thread: {e}"));
    set_handler(libc::SIGQUIT, on_quit);
}

extern "C" fn do_nothing(_signal: libc::c_int) {}

/// Wakes the `SIGTERM handler` thread with the signal number. Only async-signal-safe calls.
extern "C" fn on_terminate(signal: libc::c_int) {
    let fd = TERMINATE_PIPE_WRITE.load(Ordering::SeqCst);
    if fd >= 0 {
        let byte = signal as u8;
        // SAFETY: write(2) is async-signal-safe; the buffer is one valid byte.
        unsafe {
            libc::write(fd, (&raw const byte).cast::<libc::c_void>(), 1);
        }
    }
}

fn set_handler(signal: libc::c_int, handler: extern "C" fn(libc::c_int)) {
    // SAFETY: a zeroed sigaction is valid; the handler only calls async-signal-safe functions.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = handler as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut action.sa_mask);
        libc::sigaction(signal, &action, std::ptr::null_mut());
    }
}

/// Installs the JVM's dispositions for `SIGPIPE`, `SIGQUIT`, `SIGTERM` and `SIGHUP` (once per
/// process).
pub fn install() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        set_handler(libc::SIGPIPE, do_nothing);
        install_quit_handler();

        let mut fds: [libc::c_int; 2] = [-1, -1];
        // SAFETY: `fds` is a valid array of two ints.
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            panic!(
                "IllegalStateException: pipe2: {}",
                std::io::Error::last_os_error()
            );
        }
        let (read_fd, write_fd) = (fds[0], fds[1]);
        TERMINATE_PIPE_WRITE.store(write_fd, Ordering::SeqCst);
        std::thread::Builder::new()
            .name("SIGTERM handler".to_owned())
            .spawn(move || {
                // An exception of the shutdown hooks reaches the default uncaught exception
                // handler.
                blaze_util::uncaught_exception::run_catching(|| {
                    loop {
                        let mut byte: u8 = 0;
                        // SAFETY: reads one byte into a valid buffer.
                        let n = unsafe {
                            libc::read(read_fd, (&raw mut byte).cast::<libc::c_void>(), 1)
                        };
                        if n < 0
                            && std::io::Error::last_os_error().kind()
                                == std::io::ErrorKind::Interrupted
                        {
                            continue;
                        }
                        if n <= 0 {
                            return;
                        }
                        // Shutdown.exit(128 + signal): the shutdown hooks, then halt; blocks
                        // for good if a normal exit is already running the hooks.
                        blaze_exec::worker::shutdown_hooks::begin_shutdown();
                        run_all_shutdown_hooks();
                        let _ = blaze_events::OutErr::system_out_err()
                            .get_error_stream()
                            .flush();
                        let _ = blaze_events::OutErr::system_out_err()
                            .get_output_stream()
                            .flush();
                        // SAFETY: _exit ends the process, as Runtime.halt does after the hooks.
                        unsafe { libc::_exit(128 + byte as libc::c_int) }
                    }
                });
            })
            .unwrap_or_else(|e| panic!("OutOfMemoryError: unable to create native thread: {e}"));
        // java.lang.Terminator.setup registers HUP, INT and TERM; HotSpot's JVM_RegisterSignal
        // leaves a shutdown signal that is ignored at startup ignored (the server started by
        // `daemonize` inherits SIGHUP ignored, so Bazel's server survives a SIGHUP).
        // Java: java/lang/Terminator.java Terminator.setup (JDK)
        for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGTERM] {
            if !is_ignored(signal) {
                set_handler(signal, on_terminate);
            }
        }
    });
}

/// `os::Posix::is_sig_ignored(sig)`: whether the current disposition of `signal` is `SIG_IGN`.
pub(crate) fn is_ignored(signal: libc::c_int) -> bool {
    // SAFETY: a zeroed sigaction is valid output storage; a null new action only queries.
    unsafe {
        let mut old: libc::sigaction = std::mem::zeroed();
        libc::sigaction(signal, std::ptr::null(), &mut old) == 0
            && old.sa_sigaction == libc::SIG_IGN
    }
}

/// Every hook `Runtime.addShutdownHook` would hold in Java: the server's `ShutdownHooks` (its
/// files) and the hooks of the worker processes and of `VirtualCgroup` (registered in
/// `blaze_exec`, which an `atexit` handler runs on a normal exit; `_exit` skips that handler, so
/// they run here).
///
/// PORT: the JVM starts all hooks at once, in no order; here the `blaze_exec` hooks run first
/// (newest first, see `blaze_exec::worker::shutdown_hooks::run_shutdown_hooks`), then the
/// server's files are deleted.
// Java: java/lang/Shutdown.java Shutdown.exit (JDK)
pub fn run_all_shutdown_hooks() {
    // A panic in one list does not keep the other from running (each Java hook is a thread).
    let exec_hooks =
        std::panic::catch_unwind(blaze_exec::worker::shutdown_hooks::run_shutdown_hooks);
    let server_hooks =
        std::panic::catch_unwind(blaze_server::shutdown_hooks::run_registered_shutdown_hooks);
    for result in [exec_hooks, server_hooks] {
        if let Err(payload) = result {
            blaze_exec::worker::shutdown_hooks::report_hook_panic(&*payload);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Not a Java test: the shape of the SIGQUIT dump that `client_test.sh#test_sigquit` greps
    // ("Full thread dump"), on this process's own threads.
    #[test]
    fn full_thread_dump_names_blaze_and_lists_every_thread() {
        // The worker is alive and named while the threads are collected: its body (which runs
        // after the thread's name is set) reports that it runs, then waits for the release.
        let (running_tx, running_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let worker = std::thread::Builder::new()
            .name("dump-me".to_owned())
            .spawn(move || {
                running_tx.send(()).unwrap();
                let _ = release_rx.recv();
            })
            .unwrap();
        running_rx.recv().unwrap();
        let threads = blaze_util::thread_dumper::collect_threads().unwrap();
        release_tx.send(()).unwrap();
        let mut out = Vec::new();
        write_full_thread_dump(&mut out, &thread_dump_product(), &threads).unwrap();
        worker.join().unwrap();
        let text = String::from_utf8(out).unwrap();
        let first = text.lines().next().unwrap();
        assert!(first.starts_with("Full thread dump Blaze ("), "{first}");
        assert!(text.contains("\"dump-me\" #"), "{text}");
        assert!(text.contains("   java.lang.Thread.State: "), "{text}");
    }
}
