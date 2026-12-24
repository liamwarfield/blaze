//! A regular file as `--repository_cache` makes `BazelRepositoryModule.beforeCommand` throw
//! "could not resolve repo contents cache path" (BazelRepositoryModule.java:358-368) after it set
//! the repo contents cache's path, so its `afterCommand` (:731-742) releases a lock that was
//! never taken, and the lock's checkState (LocalRepoContentsCache.java:194) ends the server.
//! Bazel's server crashes on this input; Blaze's does the same because the Java does.
//!
//! Expected values: the oracle record ~/.cache/blaze/work/server-5/probe-p1/oracle.txt (sha256
//! 2364ede336065bd72496f46276a112c89746f2a3cc8e9e1b5f28ebb4c1cba41e, made by
//! ~/.cache/blaze/work/server-5/probe-p1/run.sh): `info`, `query` and `build` each print
//! "ERROR: could not resolve repo contents cache path: [unix_jni.cc:382] <file>/contents (Not a
//! directory)", then "Server terminated abruptly (error code: 14, error message:
//! 'recvmsg:Connection reset by peer', log file: '<output base>/server/jvm.out')", and exit 37.
//! The test compares the ERROR line whole, the exit code, and the "Server terminated abruptly"
//! line up to its error message: the log file's path is the test's own, and the gRPC status text
//! depends on when the server's connection ends (the client knows "recvmsg:Connection reset by
//! peer" and "Socket closed", blaze_client command_server.rs GrpcStatus::from_tonic), so it is
//! checked to be one of those two.
//!
//! Each command starts a Blaze server (`BLAZE_SERVER_MODE=daemon`, `--max_idle_secs=60`) under
//! the test's own directory in Cargo's target tmp directory; the test waits until each server
//! process is gone, and kills any it started that is still alive when it ends (an assertion that
//! fails included).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// The prefix of blaze.cc:2156's line for UNAVAILABLE (14).
const TERMINATED: &str = "Server terminated abruptly (error code: 14, error message: '";

/// Kills the servers the test started that are still alive, and removes the test's directory.
struct Cleanup {
    base: PathBuf,
    pids: Vec<i32>,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        for pid in &self.pids {
            if alive(*pid) {
                let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
            }
        }
        for pid in &self.pids {
            wait_gone(*pid);
        }
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// Whether the process `pid` exists and is not a zombie.
fn alive(pid: i32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat
            .rsplit_once(") ")
            .is_some_and(|(_, rest)| !rest.starts_with('Z')),
        Err(_) => false,
    }
}

/// Waits up to a minute for `pid` to be gone; whether it is.
fn wait_gone(pid: i32) -> bool {
    let deadline = Instant::now() + Duration::from_secs(60);
    while alive(pid) {
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

/// The pid in `<output_user_root>/*/server/server.pid.txt`, if one is there.
fn server_pid(output_user_root: &Path) -> Option<i32> {
    for entry in std::fs::read_dir(output_user_root).ok()?.flatten() {
        let pid_file = entry.path().join("server/server.pid.txt");
        if let Ok(text) = std::fs::read_to_string(&pid_file) {
            if let Ok(pid) = text.trim().parse() {
                return Some(pid);
            }
        }
    }
    None
}

fn write(path: &Path, contents: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

/// Runs one Blaze command in `workspace`; returns (exit code, stderr).
fn run(workspace: &Path, output_user_root: &Path, args: &[&str]) -> (i32, String) {
    let home = std::env::var("HOME").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_blaze"))
        .current_dir(workspace)
        .env_clear()
        .env("HOME", &home)
        .env("PATH", "/usr/bin:/bin")
        .env("BLAZE_SERVER_MODE", "daemon")
        .env("BLAZE_NO_NETWORK", "1")
        .arg(format!("--output_user_root={}", output_user_root.display()))
        .args(["--max_idle_secs=60", "--nohome_rc", "--nosystem_rc"])
        .args(args)
        .output()
        .unwrap();
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// `afterCommand` releases the repo contents cache's lock whenever the cache has a path
/// (BazelRepositoryModule.java:731-742), also after `beforeCommand` threw before taking it, so a
/// regular file as `--repository_cache` ends the server of `info`, `query` and `build`.
/// PORT: no Java test covers it; the expectations are the oracle record's (see the file's doc).
#[test]
fn blaze_only_regular_file_repository_cache_ends_the_server_in_after_command() {
    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "repo_contents_cache_regular_file_test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    let mut cleanup = Cleanup {
        base: base.clone(),
        pids: Vec::new(),
    };
    let workspace = base.join("ws");
    let output_user_root = base.join("our");
    let not_a_dir = base.join("notadir");
    write(&workspace.join("MODULE.bazel"), "module(name = \"p1\")\n");
    write(&workspace.join("BUILD"), "filegroup(name = 'nothing')\n");
    write(&not_a_dir, "not a directory\n");
    let repository_cache = format!("--repository_cache={}", not_a_dir.display());
    let error = format!(
        "ERROR: could not resolve repo contents cache path: [unix_jni.cc:382] {}/contents (Not a \
         directory)",
        not_a_dir.display()
    );
    let mut failures = Vec::new();
    for args in [
        vec!["info", repository_cache.as_str(), "bazel-bin"],
        vec!["query", repository_cache.as_str(), "//:all"],
        vec!["build", "--jobs=4", repository_cache.as_str(), "//:nothing"],
    ] {
        let (rc, err) = run(&workspace, &output_user_root, &args);
        if let Some(pid) = server_pid(&output_user_root) {
            if !cleanup.pids.contains(&pid) {
                cleanup.pids.push(pid);
            }
            if !wait_gone(pid) {
                failures.push(format!("{}: the server {pid} is still alive", args[0]));
            }
        }
        if rc != 37 {
            failures.push(format!("{}: exit code {rc}, want 37\n{err}", args[0]));
        }
        if !err.lines().any(|line| line == error) {
            failures.push(format!("{}: missing line {error:?}\n{err}", args[0]));
        }
        let terminated = err.lines().find_map(|line| line.strip_prefix(TERMINATED));
        match terminated {
            Some(rest)
                if rest.starts_with("recvmsg:Connection reset by peer', log file: '")
                    || rest.starts_with("Socket closed', log file: '") => {}
            _ => failures.push(format!(
                "{}: no \"Server terminated abruptly\" line of the oracle's form\n{err}",
                args[0]
            )),
        }
    }
    drop(cleanup);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
