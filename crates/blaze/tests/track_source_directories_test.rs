//! `--host_jvm_args=-DBAZEL_TRACK_SOURCE_DIRECTORIES=...` switches TrackSourceDirectoriesFlag
//! (TrackSourceDirectoriesFlag.java:28-33) for the server it starts, as on the oracle (review 59
//! F3): with tracking off, building a genrule whose srcs names a source directory prints the
//! directory-input warning of SkyframeActionExecutor.checkForUnsoundDirectoryInputs
//! (SkyframeActionExecutor.java:1728).
//!
//! Expected values: the F3 probe record of the oracle (Bazel 9.3.2),
//! `~/.cache/blaze/work/server-5/probe-track/oracle-record.txt`, sha256
//! 1b0bef697016dda58231e6eecfe8519dcd4c5ea92709fa0cbbd16e15e093b53a, made 2026-12-23 by
//! `scripts/server/track-dirs-probe run oracle` (tool sha256
//! 522f67e769dac10e15681978b4da2120f7d6e7c74d41c68d29ff8be8431625e7) on the workspace and
//! cases below. Taken from it: which cases print the warning (each case printed it once or not
//! at all) and the warning's words; the record's workspace path is replaced by this test's.
//!
//! Starts Blaze on a workspace under `~/.cache/blaze/work/server-5/itest-track` and reads the
//! shared repository cache (`~/.cache/blaze/repo-cache`), so it is ignored by default:
//! `BLAZE_NO_NETWORK=1 scripts/cargo-capped test -p blaze --test track_source_directories_test -- --ignored`.
//! It runs without a network: module resolution reads the oracle's lockfile for an empty
//! MODULE.bazel (`data/run_environment/MODULE.bazel.lock`, provenance beside it) with
//! `--lockfile_mode=error` and `--repository_disable_download`.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

/// The two tests share one output root; they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Made once by the oracle for an empty MODULE.bazel (see the provenance file beside it).
const MODULE_BAZEL_LOCK: &str = include_str!("data/run_environment/MODULE.bazel.lock");

/// The startup flag of the cases.
const FLAG: &str = "--host_jvm_args=-DBAZEL_TRACK_SOURCE_DIRECTORIES";

/// The record's cases: the name, the values of the flag in order (`None` is the bare flag),
/// and whether the build printed the warning.
const CASES: [(&str, &[Option<&str>], bool); 7] = [
    ("a", &[], false),
    ("b", &[Some("0")], true),
    ("c", &[Some("1")], false),
    ("d", &[Some("1"), Some("0")], true),
    ("e", &[None], false),
    ("f", &[Some("0"), Some("1")], false),
    ("g", &[Some("0"), None], false),
];

struct Workspace {
    workspace: PathBuf,
    output_user_root: PathBuf,
    home: PathBuf,
}

impl Workspace {
    /// The probe's workspace, written afresh under `itest-track/<mode>` (the output root is
    /// kept).
    fn create(mode: &str) -> Workspace {
        let base = PathBuf::from(std::env::var("HOME").unwrap())
            .join(".cache/blaze/work/server-5/itest-track");
        let workspace = base.join(mode).join("ws");
        let output_user_root = base.join(mode).join("out");
        let home = base.join("home");
        for dir in [&workspace.join("dir"), &output_user_root, &home] {
            std::fs::create_dir_all(dir).unwrap();
        }
        for (name, text) in [
            ("MODULE.bazel", ""),
            ("MODULE.bazel.lock", MODULE_BAZEL_LOCK),
            (".bazelrc", ""),
            ("dir/file.txt", "x\n"),
        ] {
            std::fs::write(workspace.join(name), text).unwrap();
        }
        Workspace {
            workspace: workspace.canonicalize().unwrap(),
            output_user_root: output_user_root.canonicalize().unwrap(),
            home: home.canonicalize().unwrap(),
        }
    }

    /// Runs one command under `env -i` with the probe's environment; returns (exit code,
    /// stderr).
    fn run(&self, mode: &str, startup: &[String], args: &[&str]) -> (i32, String) {
        let mut command = Command::new("/usr/bin/env");
        command.current_dir(&self.workspace).arg("-i").args([
            format!("HOME={}", self.home.display()),
            "PATH=/usr/bin:/bin".to_string(),
            "LANG=C.UTF-8".to_string(),
            format!("BLAZE_SERVER_MODE={mode}"),
        ]);
        command.arg(env!("CARGO_BIN_EXE_blaze"));
        command.args([
            "--max_idle_secs=60".to_string(),
            format!("--output_user_root={}", self.output_user_root.display()),
        ]);
        command.args(startup);
        command.args(args);
        let output = command.output().unwrap();
        (
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    }

    /// Builds `//:g` for each case in order, the genrule's command naming the case so that
    /// its action runs again, then shuts the server down with the last case's startup
    /// options. Returns, per case, the number of warning lines and the stderr.
    fn build_cases(&self, mode: &str) -> Vec<(usize, String)> {
        let repository_cache = format!(
            "--repository_cache={}/.cache/blaze/repo-cache",
            std::env::var("HOME").unwrap()
        );
        let warning = format!(
            "WARNING: {}/BUILD:1:8: input 'dir' of //:g is a directory; dependency checking of \
             directories is unsound",
            self.workspace.display()
        );
        let mut results = Vec::new();
        let mut startup = Vec::new();
        for (name, values, _) in CASES {
            std::fs::write(
                self.workspace.join("BUILD"),
                format!(
                    "genrule(\n    name = \"g\",\n    srcs = [\"dir\"],\n    outs = \
                     [\"g.txt\"],\n    cmd = \"echo {name} > $@\",\n)\n"
                ),
            )
            .unwrap();
            startup = values
                .iter()
                .map(|value| match value {
                    Some(value) => format!("{FLAG}={value}"),
                    None => FLAG.to_string(),
                })
                .collect();
            let (rc, stderr) = self.run(
                mode,
                &startup,
                &[
                    "build",
                    "--jobs=4",
                    &repository_cache,
                    "--repository_disable_download",
                    "--lockfile_mode=error",
                    "//:g",
                ],
            );
            if rc != 0 {
                let _ = self.run(mode, &startup, &["shutdown"]);
                panic!("case {name}: exit code {rc}\n{stderr}");
            }
            let count = stderr.lines().filter(|line| *line == warning).count();
            results.push((count, stderr));
        }
        let _ = self.run(mode, &startup, &["shutdown"]);
        results
    }

    fn check(&self, mode: &str) {
        let results = self.build_cases(mode);
        let mut wrong = Vec::new();
        for ((name, _, warns), (count, stderr)) in CASES.iter().zip(&results) {
            if *count != usize::from(*warns) {
                wrong.push(format!("case {name}: {count} warning lines\n{stderr}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}

/// Not a Java test. The record's cases with Blaze in its in-process mode: each command is its
/// own process, so each case starts its server afresh, as the oracle's changed startup options
/// restart its server. The flag reaches the in-process server through the server command line
/// the client builds (`InProcessServer::run_command`).
#[test]
#[ignore = "starts Blaze in-process on a workspace under ~/.cache/blaze/work/server-5/itest-track and reads the shared repository cache; run with --ignored"]
fn blaze_only_in_process_server_follows_the_track_source_directories_flag() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    Workspace::create("inprocess").check("inprocess");
}

/// Not a Java test. The record's cases with Blaze's daemon server: the client restarts the
/// server when the startup options change, and the new server reads the flag from its
/// command line before `Bazel.main`.
#[test]
#[ignore = "starts a Blaze server on a workspace under ~/.cache/blaze/work/server-5/itest-track and reads the shared repository cache; run with --ignored"]
fn blaze_only_daemon_server_follows_the_track_source_directories_flag() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    Workspace::create("daemon").check("daemon");
}
