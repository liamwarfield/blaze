//! The environment of the binary that `run` starts, in the default mode and with `--batch`,
//! equals the oracle's (review 59 F4, part 2).
//!
//! Expected values: the P-env probe record of the oracle (Bazel 9.3.2),
//! `~/.cache/blaze/work/server-5/probe-env/oracle-record.txt`, sha256
//! 3eeddaf3c0d39ea279d17bd703fc440541d77701559014f8e106f927b2731757, made 2026-12-23 by
//! `scripts/server/env-prep-probe run oracle` on the workspace and environment below. Only the
//! names, their order and the values that hold no path are taken from it; the record's paths
//! (its home directory among them) are not used, and no line of it is in the tree. Path values
//! are checked against this test's own directories, in the shape the record shows.
//!
//! Starts Blaze in its in-process mode (no server outlives a command) on a workspace under
//! `~/.cache/blaze/work/server-5/itest-env` and reads the shared repository cache
//! (`~/.cache/blaze/repo-cache`), so it is ignored by default:
//! `BLAZE_NO_NETWORK=1 scripts/cargo-capped test -p blaze --test run_environment_test -- --ignored`.
//! It runs without a network: module resolution reads the oracle's lockfile for an empty
//! MODULE.bazel (`data/run_environment/MODULE.bazel.lock`, provenance beside it) with
//! `--lockfile_mode=error` and `--repository_disable_download`. Those two options only govern
//! fetching; the run environment is built from the client's environment and the BUILD_*
//! variables.

use std::ffi::{CString, c_char, c_int, c_void};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

/// The two tests share one workspace and one output root; they run one at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Made once by the oracle for an empty MODULE.bazel (see the provenance file beside it).
const MODULE_BAZEL_LOCK: &str = include_str!("data/run_environment/MODULE.bazel.lock");

/// The probe's rule: an executable that prints its own environment block, NUL-separated.
const DEFS_BZL: &str = r##"def _impl(ctx):
    exe = ctx.actions.declare_file(ctx.label.name + ".sh")
    ctx.actions.write(
        output = exe,
        content = "#!/bin/sh\ncat /proc/$$/environ\n",
        is_executable = True,
    )
    return [DefaultInfo(executable = exe)]

pe = rule(implementation = _impl, executable = True)
"##;

const BUILD: &str = r#"load(":defs.bzl", "pe")

pe(name = "pe")
"#;

/// The binary's environment in the default mode (record case (a)), in its order. `None` is a
/// value that holds a path or an id (see [`check_value`]).
const DEFAULT_MODE: [(&str, Option<&str>); 18] = [
    ("EO_SERVER_TWO", Some("2")),
    ("PWD", None),
    ("BUILD_WORKSPACE_DIRECTORY", None),
    ("BUILD_EXECROOT", None),
    ("LD_PRELOAD", Some("")),
    ("HOME", None),
    ("LANG", Some("C.UTF-8")),
    ("LD_ASSUME_KERNEL", Some("")),
    ("EO_SERVER_ONE", Some("1")),
    ("JAVA_TOOL_OPTIONS", Some("-Dpe=3")),
    ("SHLVL", Some("0")),
    ("JDK_JAVA_OPTIONS", Some("-Dpe=2")),
    ("BUILD_WORKING_DIRECTORY", None),
    ("BLAZE_SERVER_MODE", Some("inprocess")),
    ("PATH", Some("/usr/bin:/bin")),
    ("_JAVA_OPTIONS", Some("-Dpe=1")),
    ("BUILD_ID", None),
    ("_", None),
];

/// The binary's environment with `--batch` (record case (b)), in its order: case (a)'s names
/// with `LC_ALL` (the batch server's own, merged in by RunCommand.java:304-308) between
/// `BLAZE_SERVER_MODE` and `PATH`. Its value is computed (see [`expected_lc_all`]).
const BATCH: [(&str, Option<&str>); 19] = [
    ("EO_SERVER_TWO", Some("2")),
    ("PWD", None),
    ("BUILD_WORKSPACE_DIRECTORY", None),
    ("BUILD_EXECROOT", None),
    ("LD_PRELOAD", Some("")),
    ("HOME", None),
    ("LANG", Some("C.UTF-8")),
    ("LD_ASSUME_KERNEL", Some("")),
    ("EO_SERVER_ONE", Some("1")),
    ("JAVA_TOOL_OPTIONS", Some("-Dpe=3")),
    ("SHLVL", Some("0")),
    ("JDK_JAVA_OPTIONS", Some("-Dpe=2")),
    ("BUILD_WORKING_DIRECTORY", None),
    ("BLAZE_SERVER_MODE", Some("inprocess")),
    ("LC_ALL", None),
    ("PATH", Some("/usr/bin:/bin")),
    ("_JAVA_OPTIONS", Some("-Dpe=1")),
    ("BUILD_ID", None),
    ("_", None),
];

/// The warning lines PrepareEnvironmentForJvm writes for the names it unsets, in its order
/// (`BAZEL_LOG(WARNING)`: blaze.cc:1355, :1360, and :1368 for each of the last three); the
/// record shows them in this order in both cases.
const UNSET_FOR_JVM_WARNINGS: [&str; 5] = [
    "WARNING: ignoring LD_ASSUME_KERNEL in environment.",
    "WARNING: ignoring LD_PRELOAD in environment.",
    "WARNING: ignoring _JAVA_OPTIONS in environment.",
    "WARNING: ignoring JDK_JAVA_OPTIONS in environment.",
    "WARNING: ignoring JAVA_TOOL_OPTIONS in environment.",
];

// The C library's locale functions (glibc locale.h:141, :180). The crate has no libc
// dependency; these two are declared here.
unsafe extern "C" {
    fn newlocale(category_mask: c_int, locale: *const c_char, base: *mut c_void) -> *mut c_void;
    fn freelocale(locale: *mut c_void);
}

/// `LC_CTYPE_MASK`: `1 << __LC_CTYPE`, and `__LC_CTYPE` is 0 (glibc locale.h:148,
/// bits/locale.h:26).
const LC_CTYPE_MASK: c_int = 1 << 0;

/// The `LC_ALL` value PrepareEnvironmentForJvm picks on this machine: the first of its
/// candidates for which `newlocale(LC_CTYPE_MASK, ...)` succeeds (blaze.cc:1383-1395), or none.
fn expected_lc_all() -> Option<String> {
    for candidate in ["en_US.ISO-8859-1", "C.UTF-8", "en_US.UTF-8"] {
        let name = CString::new(candidate).unwrap();
        // SAFETY: a NUL-terminated name and no base locale; the result is freed at once.
        let locale = unsafe { newlocale(LC_CTYPE_MASK, name.as_ptr(), std::ptr::null_mut()) };
        if !locale.is_null() {
            // SAFETY: locale came from newlocale.
            unsafe { freelocale(locale) };
            return Some(candidate.to_string());
        }
    }
    None
}

struct Workspace {
    workspace: PathBuf,
    output_user_root: PathBuf,
    home: PathBuf,
}

impl Workspace {
    /// The probe's workspace, written afresh under `itest-env` (the output root is kept).
    fn create() -> Workspace {
        let base = PathBuf::from(std::env::var("HOME").unwrap())
            .join(".cache/blaze/work/server-5/itest-env");
        let workspace = base.join("ws");
        let output_user_root = base.join("out");
        let home = base.join("home");
        for dir in [&workspace, &output_user_root, &home] {
            std::fs::create_dir_all(dir).unwrap();
        }
        for (name, text) in [
            ("MODULE.bazel", ""),
            ("MODULE.bazel.lock", MODULE_BAZEL_LOCK),
            (".bazelrc", ""),
            ("defs.bzl", DEFS_BZL),
            ("BUILD", BUILD),
        ] {
            std::fs::write(workspace.join(name), text).unwrap();
        }
        Workspace {
            workspace: workspace.canonicalize().unwrap(),
            output_user_root: output_user_root.canonicalize().unwrap(),
            home: home.canonicalize().unwrap(),
        }
    }

    /// Runs one command under `env -i` with the probe's environment, in the probe's order;
    /// returns (exit code, stdout, stderr).
    fn run(&self, batch: bool, args: &[&str]) -> (i32, Vec<u8>, String) {
        let mut command = Command::new("/usr/bin/env");
        command.current_dir(&self.workspace).arg("-i").args([
            format!("HOME={}", self.home.display()),
            "PATH=/usr/bin:/bin".to_string(),
            "LANG=C.UTF-8".to_string(),
            "EO_SERVER_ONE=1".to_string(),
            "EO_SERVER_TWO=2".to_string(),
            "BLAZE_SERVER_MODE=inprocess".to_string(),
            "_JAVA_OPTIONS=-Dpe=1".to_string(),
            "JDK_JAVA_OPTIONS=-Dpe=2".to_string(),
            "JAVA_TOOL_OPTIONS=-Dpe=3".to_string(),
            "LD_ASSUME_KERNEL=".to_string(),
            "LD_PRELOAD=".to_string(),
        ]);
        command.arg(env!("CARGO_BIN_EXE_blaze"));
        if batch {
            command.arg("--batch");
        }
        command.args([
            "--max_idle_secs=60".to_string(),
            format!("--output_user_root={}", self.output_user_root.display()),
        ]);
        command.args(args);
        let output = command.output().unwrap();
        (
            output.status.code().unwrap_or(-1),
            output.stdout,
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    }

    /// `run //:pe` with the probe's options; returns the binary's environment entries.
    fn run_pe(&self, batch: bool) -> (Vec<String>, String) {
        let repository_cache = format!(
            "--repository_cache={}/.cache/blaze/repo-cache",
            std::env::var("HOME").unwrap()
        );
        let (rc, stdout, stderr) = self.run(
            batch,
            &[
                "run",
                "--jobs=4",
                &repository_cache,
                "--repository_disable_download",
                "--lockfile_mode=error",
                "//:pe",
            ],
        );
        let _ = self.run(false, &["shutdown"]);
        assert_eq!(rc, 0, "exit code\n{stderr}");
        let entries = stdout
            .split(|b| *b == 0)
            .filter(|entry| !entry.is_empty())
            .map(|entry| String::from_utf8_lossy(entry).into_owned())
            .collect();
        (entries, stderr)
    }

    /// The value of a path or id entry, in the shape the record shows.
    fn check_value(&self, name: &str, value: &str, execroot: &str) -> Result<(), String> {
        let workspace = self.workspace.display().to_string();
        let ok = match name {
            "HOME" => value == self.home.display().to_string(),
            "BUILD_WORKSPACE_DIRECTORY" | "BUILD_WORKING_DIRECTORY" => value == workspace,
            "BUILD_EXECROOT" => {
                value.starts_with(&format!("{}/", self.output_user_root.display()))
                    && value.ends_with("/execroot/_main")
            }
            "PWD" => value == format!("{execroot}/bazel-out/k8-fastbuild/bin/pe.sh.runfiles/_main"),
            "_" => value == format!("{execroot}/bazel-out/k8-fastbuild/bin/pe.sh"),
            "LC_ALL" => Some(value.to_string()) == expected_lc_all(),
            "BUILD_ID" => {
                let parts: Vec<&str> = value.split('-').collect();
                parts.iter().map(|p| p.len()).collect::<Vec<_>>() == [8usize, 4, 4, 4, 12]
                    && value
                        .chars()
                        .all(|c| c == '-' || c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            }
            _ => false,
        };
        if ok {
            Ok(())
        } else {
            Err(format!("{name}={value}"))
        }
    }

    fn check(&self, entries: &[String], expected: &[(&str, Option<&str>)], stderr: &str) {
        let names: Vec<&str> = entries
            .iter()
            .map(|entry| entry.split_once('=').map_or(entry.as_str(), |(n, _)| n))
            .collect();
        let expected_names: Vec<&str> = expected.iter().map(|(n, _)| *n).collect();
        assert_eq!(names, expected_names, "names in order\n{stderr}");
        let execroot = entries
            .iter()
            .find_map(|entry| entry.strip_prefix("BUILD_EXECROOT="))
            .unwrap()
            .to_string();
        let mut wrong = Vec::new();
        for (entry, (name, value)) in entries.iter().zip(expected) {
            let actual = &entry[name.len() + 1..];
            match value {
                Some(value) if actual != *value => wrong.push(entry.clone()),
                Some(_) => {}
                None => {
                    if let Err(e) = self.check_value(name, actual, &execroot) {
                        wrong.push(e);
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "wrong values: {wrong:?}\n{stderr}");
        let warnings: Vec<&str> = stderr
            .lines()
            .filter(|line| UNSET_FOR_JVM_WARNINGS.contains(line))
            .collect();
        assert_eq!(warnings, UNSET_FOR_JVM_WARNINGS, "warnings\n{stderr}");
    }
}

/// Not a Java test. `run //:pe` in the default mode: the client execs the binary with the
/// request's environment (blaze.cc:2175-2184), the oracle's 18 entries in its order, without
/// `LC_ALL`.
#[test]
#[ignore = "starts Blaze in-process on a workspace under ~/.cache/blaze/work/server-5/itest-env and reads the shared repository cache; run with --ignored"]
fn blaze_only_default_mode_run_binary_gets_the_oracle_environment() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let workspace = Workspace::create();
    let (entries, stderr) = workspace.run_pe(false);
    workspace.check(&entries, &DEFAULT_MODE, &stderr);
}

/// Not a Java test. `--batch run //:pe`: the batch server starts the binary with its own
/// environment merged in (RunCommand.java:304-308), the oracle's 19 entries in its order,
/// `LC_ALL` among them.
#[test]
#[ignore = "starts Blaze in-process on a workspace under ~/.cache/blaze/work/server-5/itest-env and reads the shared repository cache; run with --ignored"]
fn blaze_only_batch_run_binary_gets_the_oracle_environment() {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let workspace = Workspace::create();
    let (entries, stderr) = workspace.run_pe(true);
    assert!(
        expected_lc_all().is_some(),
        "no locale PrepareEnvironmentForJvm accepts on this machine"
    );
    workspace.check(&entries, &BATCH, &stderr);
}
