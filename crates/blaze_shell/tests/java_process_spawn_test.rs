//! PORT: Blaze only. How `JavaProcessBuilder.start` launches children: like the JDK's
//! `posix_spawn` launch mechanism, without copying (and accounting) the parent's address space,
//! and optionally in a session of its own (the daemonized server's children).

use std::io::{Read, Write};

use blaze_shell::JavaFile;
use blaze_shell::java_process::{JavaProcessBuilder, set_start_children_in_new_session};

fn run(argv: &[&str]) -> (i32, String) {
    let mut builder = JavaProcessBuilder::new();
    builder.command(argv.iter().map(|s| s.to_string()).collect());
    builder.environment_put("PATH", "/usr/bin:/bin");
    let process = builder.start().expect("start");
    let mut out = String::new();
    process
        .get_input_stream()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    (process.wait_for().unwrap(), out)
}

/// The numbers a child shell prints.
fn own_stat_fields(script: &str) -> Vec<i64> {
    let (code, out) = run(&["/bin/sh", "-c", script]);
    assert_eq!(code, 0, "{out}");
    out.split_whitespace().map(|f| f.parse().unwrap()).collect()
}

// Both cases run in one test: the session setting is process-wide.
#[test]
fn children_start_in_a_new_session_only_when_asked() {
    // pid, sid of the shell itself.
    let script = "read -r line < /proc/$$/stat; set -- ${line##*) }; echo $$ $4";
    // SAFETY: plain syscall.
    let parent_sid = unsafe { libc::getsid(0) } as i64;
    let fields = own_stat_fields(script);
    assert_eq!(fields[1], parent_sid, "default: the parent's session");

    set_start_children_in_new_session(true);
    let fields = own_stat_fields(script);
    set_start_children_in_new_session(false);
    assert_eq!(fields[1], fields[0], "a session leader of its own");
}

#[test]
fn children_start_while_hundreds_of_large_stacks_are_reserved() {
    // 400 parked threads with 256 MB stacks reserve 100 GB of writable private memory; a fork
    // must account all of it under the kernel's heuristic overcommit and fails with ENOMEM on a
    // machine with less RAM + swap. posix_spawn does not copy the address space.
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
    let mut threads = Vec::new();
    for _ in 0..400 {
        let rx = rx.clone();
        threads.push(
            std::thread::Builder::new()
                .stack_size(256 << 20)
                .spawn(move || {
                    let _ = rx.lock().unwrap().recv();
                })
                .expect("thread"),
        );
    }
    let (code, out) = run(&["echo", "started"]);
    assert_eq!((code, out.as_str()), (0, "started\n"));
    drop(tx);
    for t in threads {
        t.join().unwrap();
    }
}

/// The message of a start that fails, for `argv` run in `dir`.
fn start_error(argv: &[&str], dir: Option<&str>) -> String {
    let mut builder = JavaProcessBuilder::new();
    builder.command(argv.iter().map(|s| s.to_string()).collect());
    builder.environment_put("PATH", "/usr/bin:/bin");
    builder.directory(dir.map(JavaFile::new));
    match builder.start() {
        Ok(_) => panic!("{argv:?} started"),
        Err(e) => e.to_string(),
    }
}

/// A program that is not found. The expectation is the oracle's, from exec-6's record
/// (~/.cache/blaze/work/exec-6/probe-winsb-oracle/record.txt, lines 32-35): the same program and
/// working directory, the trailing space included.
#[test]
fn a_missing_program_is_an_exec_failure() {
    assert_eq!(
        start_error(&["BazelSandbox.exe"], Some(".")),
        "Cannot run program \"BazelSandbox.exe\" (in directory \".\"): Exec failed, error: 2 (No such file or directory) "
    );
}

/// A working directory that does not exist: the child's chdir fails and reports its errno like a
/// failed exec (childproc.c:406-407, :426-442; ProcessImpl_md.c:808-812). The form is the
/// JDK-run record's
/// (~/.cache/blaze/work/debugger-fix/jdk-process-errno/record.txt, sha256 fefd85fb…,
/// made by scripts/jdk-process-errno-probe; line 3, another missing
/// directory).
#[test]
fn a_missing_working_directory_is_an_exec_failure() {
    assert_eq!(
        start_error(&["/bin/true"], Some("/nonexistent-blaze-sh1-dir")),
        "Cannot run program \"/bin/true\" (in directory \"/nonexistent-blaze-sh1-dir\"): Exec failed, error: 2 (No such file or directory) "
    );
}

/// A NUL in the command fails the start before anything is started, with the bare text (no
/// "Cannot run program"): the JDK-run record
/// (~/.cache/blaze/work/debugger-fix/jdk-process-failure/record.txt, sha256 e23547d4…,
/// made by scripts/jdk-process-failure-probe; line 1).
#[test]
fn blaze_only_a_nul_in_the_command_fails_before_the_start() {
    assert_eq!(
        start_error(&["/bin/true\0x"], None),
        "invalid null character in command"
    );
}

/// A program that may not be run (a directory): the exec's EACCES, in the same form
/// (childproc.c:262-335, :426-442). Not oracle-checked.
#[test]
fn a_program_that_may_not_be_run_is_an_exec_failure() {
    assert_eq!(
        start_error(&["/"], None),
        "Cannot run program \"/\": Exec failed, error: 13 (Permission denied) "
    );
}

/// The path of this test binary, a regular file.
fn own_binary() -> String {
    std::env::current_exe()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string()
}

/// A command whose path goes through a regular file: the exec's ENOTDIR. The form is the
/// JDK-run record's
/// (~/.cache/blaze/work/debugger-fix/jdk-process-errno/record.txt, sha256 fefd85fb…,
/// made by scripts/jdk-process-errno-probe; line 1).
#[test]
fn blaze_only_a_command_through_a_regular_file_is_an_exec_failure() {
    let command = format!("{}/x", own_binary());
    assert_eq!(
        start_error(&[&command], None),
        format!("Cannot run program \"{command}\": Exec failed, error: 20 (Not a directory) ")
    );
}

/// A working directory that is a regular file: the child's chdir fails with ENOTDIR. The form is
/// the JDK-run record's
/// (~/.cache/blaze/work/debugger-fix/jdk-process-errno/record.txt, sha256 fefd85fb…,
/// made by scripts/jdk-process-errno-probe; line 2).
#[test]
fn blaze_only_a_working_directory_that_is_a_file_is_an_exec_failure() {
    let dir = own_binary();
    assert_eq!(
        start_error(&["/bin/true"], Some(&dir)),
        format!(
            "Cannot run program \"/bin/true\" (in directory \"{dir}\"): Exec failed, error: 20 (Not a directory) "
        )
    );
}

/// A command that is a symbolic link in a loop: the exec's ELOOP. The form is the JDK-run
/// record's
/// (~/.cache/blaze/work/debugger-fix/jdk-process-errno/record.txt, sha256 fefd85fb…,
/// made by scripts/jdk-process-errno-probe; line 4).
#[test]
fn blaze_only_a_symbolic_link_loop_is_an_exec_failure() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("blaze_pe2_loop");
    std::fs::create_dir_all(&dir).unwrap();
    for (link, target) in [("a", "b"), ("b", "a")] {
        let _ = std::fs::remove_file(dir.join(link));
        std::os::unix::fs::symlink(target, dir.join(link)).unwrap();
    }
    let command = dir.join("a").to_str().unwrap().to_string();
    assert_eq!(
        start_error(&[&command], None),
        format!(
            "Cannot run program \"{command}\": Exec failed, error: 40 (Too many levels of symbolic links) "
        )
    );
}

/// A command whose last component has 300 characters: the exec's ENAMETOOLONG. The form is the
/// JDK-run record's
/// (~/.cache/blaze/work/debugger-fix/jdk-process-errno/record.txt, sha256 fefd85fb…,
/// made by scripts/jdk-process-errno-probe; line 5).
#[test]
fn blaze_only_a_name_too_long_is_an_exec_failure() {
    let command = format!("/{}", "n".repeat(300));
    assert_eq!(
        start_error(&[&command], None),
        format!("Cannot run program \"{command}\": Exec failed, error: 36 (File name too long) ")
    );
}

/// An argument of 200000 characters, over the kernel's limit for one argument: the exec's E2BIG.
/// The text is the JDK-run record's
/// (~/.cache/blaze/work/debugger-fix/jdk-process-errno/record.txt, sha256 fefd85fb…,
/// made by scripts/jdk-process-errno-probe; line 6, the same command).
#[test]
fn blaze_only_an_argument_list_too_long_is_an_exec_failure() {
    let argument = "a".repeat(200000);
    assert_eq!(
        start_error(&["/bin/true", &argument], None),
        "Cannot run program \"/bin/true\": Exec failed, error: 7 (Argument list too long) "
    );
}

/// A command that this process holds open for writing: the exec's ETXTBSY. The form is the
/// JDK-run record's
/// (~/.cache/blaze/work/debugger-fix/jdk-process-errno/record.txt, sha256 fefd85fb…,
/// made by scripts/jdk-process-errno-probe; line 8).
#[test]
fn blaze_only_a_busy_executable_is_an_exec_failure() {
    use std::os::unix::fs::PermissionsExt;
    let busy = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("blaze_pe2_busy_true");
    let _ = std::fs::remove_file(&busy);
    std::fs::copy("/bin/true", &busy).unwrap();
    std::fs::set_permissions(&busy, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _held = std::fs::OpenOptions::new()
        .append(true)
        .open(&busy)
        .unwrap();
    let command = busy.to_str().unwrap().to_string();
    assert_eq!(
        start_error(&[&command], None),
        format!("Cannot run program \"{command}\": Exec failed, error: 26 (Text file busy) ")
    );
}

/// The environment of a child started by `builder`: the lines `/usr/bin/env` prints, run
/// directly (a shell would add variables of its own, such as a default `PATH`, and may drop
/// entries it does not like).
fn env_lines(builder: &mut JavaProcessBuilder) -> Vec<String> {
    builder.command(vec!["/usr/bin/env".into()]);
    let process = builder.start().unwrap();
    let mut out = String::new();
    process
        .get_input_stream()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    assert_eq!(process.wait_for().unwrap(), 0);
    out.lines().map(str::to_string).collect()
}

/// `with_process_environment()` starts from the process's environment (`new ProcessBuilder()`
/// then `environment()`, ProcessBuilder.java:344); puts and removes change only the copy.
/// Not oracle-checked (the JDK's behaviour as its source states it).
#[test]
fn blaze_only_with_process_environment_copies_puts_and_removes() {
    let path = format!(
        "PATH={}",
        std::env::var("PATH").expect("the test runs with PATH set")
    );

    let mut builder = JavaProcessBuilder::with_process_environment();
    builder.environment_put("BLAZE_EP1_X", "y");
    let lines = env_lines(&mut builder);
    assert!(lines.contains(&path), "{lines:?}");
    assert!(lines.contains(&"BLAZE_EP1_X=y".to_string()), "{lines:?}");

    builder.environment_remove("PATH");
    builder.environment_remove("BLAZE_EP1_NOT_SET");
    let lines = env_lines(&mut builder);
    assert!(!lines.iter().any(|l| l.starts_with("PATH=")), "{lines:?}");
    assert!(lines.contains(&"BLAZE_EP1_X=y".to_string()), "{lines:?}");

    // `new()` keeps starting with no environment.
    assert_eq!(
        env_lines(&mut JavaProcessBuilder::new()),
        Vec::<String>::new()
    );
}

/// Runs this test binary again as a child: only the test `name`, with `flag` set in its
/// environment, and returns the child's stdout. The child gets `input` on its stdin; its stdout
/// and stderr are pipes.
fn rerun_self(name: &str, flag: &str, input: &[u8]) -> (String, String) {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture", "--test-threads=1"])
        .env(flag, "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(
        output.status.success(),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(stdout.contains("1 passed"), "stdout: {stdout}");
    (stdout, stderr)
}

/// `inherit_io()` (ProcessBuilder.java:936; ProcessImpl.java:188-191, :199-202, :214-217): the
/// child reads the parent's stdin and writes to the parent's stdout and stderr. The parent is
/// this test run again as a child process (with `BLAZE_EP1_INHERIT`), so that its three streams
/// are pipes the outer run can feed and read. Not oracle-checked.
#[test]
fn blaze_only_inherit_io_gives_the_child_the_parents_streams() {
    if std::env::var_os("BLAZE_EP1_INHERIT").is_some() {
        let mut builder = JavaProcessBuilder::new();
        builder.command(vec![
            "/bin/sh".into(),
            "-c".into(),
            "read line; echo \"in:$line\"; echo err-line >&2".into(),
        ]);
        builder.inherit_io();
        let process = builder.start().unwrap();
        assert!(process.get_output_stream().is_none());
        let mut out = String::new();
        process
            .get_input_stream()
            .unwrap()
            .read_to_string(&mut out)
            .unwrap();
        assert_eq!(out, "");
        assert_eq!(process.wait_for().unwrap(), 0);
        return;
    }
    let (stdout, stderr) = rerun_self(
        "blaze_only_inherit_io_gives_the_child_the_parents_streams",
        "BLAZE_EP1_INHERIT",
        b"hello\n",
    );
    assert!(stdout.contains("in:hello\n"), "stdout: {stdout}");
    assert!(stderr.contains("err-line\n"), "stderr: {stderr}");
}

/// The process environment is split as Java's native reader splits it
/// (ProcessEnvironment_md.c:55-80): the entry `=foo=bar` is the name `` with the value
/// `foo=bar` (so `environment_remove("")` removes it), and an entry without `=` is skipped. The
/// entries reach this test run again as a child process (with `BLAZE_EP1_ENVIRON`), started
/// with `posix_spawn` and an environment made by hand. Not oracle-checked.
#[test]
fn blaze_only_with_process_environment_splits_entries_as_java_does() {
    if std::env::var_os("BLAZE_EP1_ENVIRON").is_some() {
        let mut builder = JavaProcessBuilder::with_process_environment();
        let before = env_lines(&mut builder);
        assert!(before.contains(&"=foo=bar".to_string()), "{before:?}");
        assert!(
            before.contains(&"BLAZE_EP1_ENVIRON=1".to_string()),
            "{before:?}"
        );
        assert!(!before.contains(&"NOEQUALS".to_string()), "{before:?}");
        builder.environment_remove("");
        let after = env_lines(&mut builder);
        assert!(!after.contains(&"=foo=bar".to_string()), "{after:?}");
        assert!(
            after.contains(&"BLAZE_EP1_ENVIRON=1".to_string()),
            "{after:?}"
        );
        return;
    }
    let stdout = spawn_self_with_environment(
        "blaze_only_with_process_environment_splits_entries_as_java_does",
        &["BLAZE_EP1_ENVIRON=1", "=foo=bar", "NOEQUALS"],
    );
    assert!(stdout.contains("1 passed"), "stdout: {stdout}");
}

/// A child's environment block is in the order of Java's `HashMap`, not in the order of the
/// puts. This test runs again as a child process (with `BLAZE_EO_ORDER`) whose environment holds
/// the six names of the oracle's server block and the flag. There it puts the oracle action's
/// 22 names in name order into `new()`'s emptied copy and starts `/usr/bin/env`. Names, count and
/// order from the oracle record ~/.cache/blaze/work/debugger-fix/probe/envorder-record.txt
/// (sha256 49e7597f…, made by scripts/envorder-probe); the values here are placeholders.
#[test]
fn blaze_only_a_childs_environment_is_in_hash_map_order() {
    const ACTION_BLOCK: [&str; 22] = [
        "HOTEL", "LIMA", "DELTA", "ROMEO", "MIKE", "JULIET", "ECHO", "INDIA", "TMPDIR", "CHARLIE",
        "GOLF", "QUEBEC", "NOVEMBER", "PAPA", "ALPHA", "FOXTROT", "KILO", "BRAVO", "PATH", "OSCAR",
        "TANGO", "SIERRA",
    ];
    if std::env::var_os("BLAZE_EO_ORDER").is_some() {
        let mut put_order: Vec<&str> = ACTION_BLOCK.to_vec();
        put_order.sort();
        let mut builder = JavaProcessBuilder::new();
        for name in put_order {
            builder.environment_put(name, "x");
        }
        let names: Vec<String> = env_lines(&mut builder)
            .iter()
            .map(|l| l.split('=').next().unwrap().to_string())
            .collect();
        assert_eq!(names, ACTION_BLOCK);
        return;
    }
    let stdout = spawn_self_with_environment(
        "blaze_only_a_childs_environment_is_in_hash_map_order",
        &[
            "EO_SERVER_ONE=x",
            "EO_SERVER_TWO=x",
            "HOME=x",
            "LANG=x",
            "LC_ALL=x",
            "PATH=x",
            "BLAZE_EO_ORDER=1",
        ],
    );
    assert!(stdout.contains("1 passed"), "stdout: {stdout}");
}

/// Runs this test binary again as a child (only the test `name`), with exactly the environment
/// entries `envp` (which `std::process::Command` cannot make: an entry without `=`), and
/// returns its stdout once it has exited with 0.
fn spawn_self_with_environment(name: &str, envp: &[&str]) -> String {
    use std::ffi::CString;
    use std::os::fd::FromRawFd;
    use std::os::unix::ffi::OsStringExt;
    let exe = CString::new(std::env::current_exe().unwrap().into_os_string().into_vec()).unwrap();
    let argv: Vec<CString> = [
        exe.as_bytes(),
        b"--exact",
        name.as_bytes(),
        b"--test-threads=1",
    ]
    .iter()
    .map(|a| CString::new(*a).unwrap())
    .collect();
    let envp: Vec<CString> = envp.iter().map(|e| CString::new(*e).unwrap()).collect();
    let mut argv_ptrs: Vec<*mut libc::c_char> = argv.iter().map(|a| a.as_ptr() as *mut _).collect();
    argv_ptrs.push(std::ptr::null_mut());
    let mut envp_ptrs: Vec<*mut libc::c_char> = envp.iter().map(|e| e.as_ptr() as *mut _).collect();
    envp_ptrs.push(std::ptr::null_mut());
    let mut fds = [0 as libc::c_int; 2];
    let mut pid: libc::pid_t = 0;
    // SAFETY: plain calls with valid, NUL-terminated arrays that outlive them; the file actions
    // are initialized before use and destroyed after.
    unsafe {
        assert_eq!(libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC), 0);
        let mut actions = std::mem::zeroed::<libc::posix_spawn_file_actions_t>();
        assert_eq!(libc::posix_spawn_file_actions_init(&mut actions), 0);
        assert_eq!(
            libc::posix_spawn_file_actions_adddup2(&mut actions, fds[1], 1),
            0
        );
        let rc = libc::posix_spawn(
            &mut pid,
            exe.as_ptr(),
            &actions,
            std::ptr::null(),
            argv_ptrs.as_ptr(),
            envp_ptrs.as_ptr(),
        );
        libc::posix_spawn_file_actions_destroy(&mut actions);
        libc::close(fds[1]);
        assert_eq!(rc, 0);
    }
    let mut stdout = String::new();
    // SAFETY: the read end is ours alone.
    unsafe { std::fs::File::from_raw_fd(fds[0]) }
        .read_to_string(&mut stdout)
        .unwrap();
    let mut status = 0;
    // SAFETY: our own child.
    assert_eq!(unsafe { libc::waitpid(pid, &mut status, 0) }, pid);
    assert!(
        libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0,
        "stdout: {stdout}"
    );
    stdout
}

/// Lowers this process's soft limit `resource` to `soft` (the hard limit stays).
fn lower_own_soft_limit(resource: libc::__rlimit_resource_t, soft: libc::rlim_t) {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: plain calls with a valid struct.
    unsafe {
        assert_eq!(libc::getrlimit(resource, &mut limit), 0);
        limit.rlim_cur = soft;
        assert_eq!(libc::setrlimit(resource, &limit), 0);
    }
}

/// The message of a start of `/bin/true` that fails.
fn start_error_of_true() -> String {
    let mut builder = JavaProcessBuilder::new();
    builder.command(vec!["/bin/true".into()]);
    match builder.start() {
        Ok(_) => panic!("/bin/true started"),
        Err(e) => e.to_string(),
    }
}

/// A start at the process limit fails in the parent (glibc's clone), not in the child: the
/// outer message in the JDK-run record
/// (~/.cache/blaze/work/debugger-fix/jdk-process-failure/record.txt, sha256 e23547d4…,
/// made by scripts/jdk-process-failure-probe; line 2, the default mechanism). The limit is lowered
/// only in this test run again as a child process (with `BLAZE_B6_NPROC`); it does not run as
/// root, whose process count is not limited.
#[test]
fn blaze_only_a_start_at_the_process_limit_fails_in_the_parent() {
    if std::env::var_os("BLAZE_B6_NPROC").is_some() {
        lower_own_soft_limit(libc::RLIMIT_NPROC, 1);
        assert_eq!(
            start_error_of_true(),
            "Cannot run program \"/bin/true\": posix_spawn failed, error: 11 (Resource temporarily unavailable) \nPossible reasons:\n  - Spawn helper ran into JDK version mismatch\n  - Spawn helper ran into unexpected internal error\n  - Spawn helper was terminated by another process\nPossible solutions:\n  - Restart JVM, especially after in-place JDK updates\n  - Check system logs for JDK-related errors\n  - Re-install JDK to fix permission/versioning problems\n  - Switch to legacy launch mechanism with -Djdk.lang.Process.launchMechanism=FORK\n"
        );
        return;
    }
    rerun_self(
        "blaze_only_a_start_at_the_process_limit_fails_in_the_parent",
        "BLAZE_B6_NPROC",
        b"",
    );
}

/// A start out of descriptors fails at its first pipe: the outer message in
/// the JDK-run record
/// (~/.cache/blaze/work/debugger-fix/jdk-process-failure/record.txt, sha256 e23547d4…,
/// made by scripts/jdk-process-failure-probe; line 3, the default mechanism).
/// The limit is lowered only in this test run again as a child process (with
/// `BLAZE_B6_NOFILE`), to its lowest free descriptor.
#[test]
fn blaze_only_a_start_out_of_descriptors_fails_at_a_pipe() {
    if std::env::var_os("BLAZE_B6_NOFILE").is_some() {
        // The lowest free descriptor (the one the next open gets) becomes the limit, so the
        // start's first descriptor cannot be made.
        let lowest_free = {
            use std::os::fd::AsRawFd;
            std::fs::File::open("/dev/null").unwrap().as_raw_fd()
        };
        lower_own_soft_limit(libc::RLIMIT_NOFILE, lowest_free as libc::rlim_t);
        assert_eq!(
            start_error_of_true(),
            "Cannot run program \"/bin/true\": Bad file descriptor, error: 24 (Too many open files) \nPossible reasons:\n  - Spawn helper ran into JDK version mismatch\n  - Spawn helper ran into unexpected internal error\n  - Spawn helper was terminated by another process\nPossible solutions:\n  - Restart JVM, especially after in-place JDK updates\n  - Check system logs for JDK-related errors\n  - Re-install JDK to fix permission/versioning problems\n  - Switch to legacy launch mechanism with -Djdk.lang.Process.launchMechanism=FORK\n"
        );
        return;
    }
    rerun_self(
        "blaze_only_a_start_out_of_descriptors_fails_at_a_pipe",
        "BLAZE_B6_NOFILE",
        b"",
    );
}

/// This process's address space in bytes (`VmSize` in /proc/self/status).
fn own_address_space() -> libc::rlim_t {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|l| l.starts_with("VmSize:")).unwrap();
    let kib: libc::rlim_t = line
        .trim_start_matches("VmSize:")
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .unwrap();
    kib * 1024
}

/// A start out of address space fails in the parent (glibc's posix_spawn cannot map the child's
/// stack): the outer message in the JDK-run record
/// (~/.cache/blaze/work/debugger-fix/jdk-process-errno/record.txt, sha256 fefd85fb…,
/// made by scripts/jdk-process-errno-probe; line 9, the limit at the address space
/// the process has). The limit is lowered only in this test run again as a child process (with
/// `BLAZE_PE2_AS`).
#[test]
fn blaze_only_a_start_out_of_address_space_fails_in_the_parent() {
    if std::env::var_os("BLAZE_PE2_AS").is_some() {
        let expected = "Cannot run program \"/bin/true\": posix_spawn failed, error: 12 (Cannot allocate memory) \nPossible reasons:\n  - Spawn helper ran into JDK version mismatch\n  - Spawn helper ran into unexpected internal error\n  - Spawn helper was terminated by another process\nPossible solutions:\n  - Restart JVM, especially after in-place JDK updates\n  - Check system logs for JDK-related errors\n  - Re-install JDK to fix permission/versioning problems\n  - Switch to legacy launch mechanism with -Djdk.lang.Process.launchMechanism=FORK\n";
        let mut builder = JavaProcessBuilder::new();
        builder.command(vec!["/bin/true".into()]);
        lower_own_soft_limit(libc::RLIMIT_AS, own_address_space());
        let message = match builder.start() {
            Ok(_) => "started".to_string(),
            Err(e) => e.to_string(),
        };
        assert_eq!(message, expected);
        return;
    }
    rerun_self(
        "blaze_only_a_start_out_of_address_space_fails_in_the_parent",
        "BLAZE_PE2_AS",
        b"",
    );
}
