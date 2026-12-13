//! A transition that writes a Starlark value into `--experimental_bytecode_optimizers`, where
//! `JavaConfiguration.<init>` casts it to `Label` (JavaConfiguration.java:143). The JVM throws a
//! `ClassCastException` that names the value's Java class, and Bazel crashes with exit code 37.
//!
//! Expected values come from the oracle (Bazel 9.3.2, 2026-12-13, config-cluster
//! types-probe/step3, `build --nobuild //tp:c_<case>` with the same files):
//! - `c_range` (`range(3)`): exit code 37, the line `FATAL: bazel crashed due to an internal
//!   error. Printing stack trace:` and the `Caused by:` line in `RANGE_CAUSE`.
//! - `c_provider_schema` (a `provider(fields = ["a"])`): exit code 37 and the same `FATAL` line;
//!   the oracle names `com.google.devtools.build.lib.packages.StarlarkProvider`. Blaze can't
//!   decide that class from the value, so it names the ruled marker (PORT: not applicable, root
//!   2026-12-13; docs/not-ported.md, "Object.getClass() of a Starlark value"). The marker line in
//!   `PROVIDER_CAUSE` is that ruling, not oracle output.
//!
//! Starts a Blaze server on a workspace under
//! `~/.cache/blaze/work/config-cluster/itest-bytecode-optimizer`. It runs without a network
//! (`BLAZE_NO_NETWORK=1`): module resolution reads the oracle's lockfile for this workspace
//! (`data/bytecode_optimizer_class_cast/MODULE.bazel.lock`, provenance beside it; registry file
//! URLs and hashes only) with `--lockfile_mode=error` and `--repository_disable_download`, and
//! the registry files from the shared repository cache (`~/.cache/blaze/repo-cache`). The oracle
//! runs offline with the same lockfile, cache and flags and prints the same lines (2026-12-13,
//! config-cluster lockprobe/out/oracle-oracle-error-*.err).

use std::path::{Path, PathBuf};
use std::process::Command;

const FATAL: &str = "FATAL: bazel crashed due to an internal error. Printing stack trace:";

/// The oracle's line (types-probe/step3/range.err:111).
const RANGE_CAUSE: &str = "Caused by: java.lang.ClassCastException: class \
     net.starlark.java.eval.RangeList cannot be cast to class \
     com.google.devtools.build.lib.cmdline.Label (net.starlark.java.eval.RangeList and \
     com.google.devtools.build.lib.cmdline.Label are in unnamed module of loader 'app')";

/// The ruled marker in place of the oracle's `com.google.devtools.build.lib.packages.StarlarkProvider`
/// (types-probe/step3/provider_schema.err).
const PROVIDER_CAUSE: &str = "Caused by: java.lang.ClassCastException: class <Starlark value of \
     type 'Provider'; Java class not applicable> cannot be cast to class \
     com.google.devtools.build.lib.cmdline.Label (<Starlark value of type 'Provider'; Java class \
     not applicable> and com.google.devtools.build.lib.cmdline.Label are in unnamed module of \
     loader 'app')";

/// types-probe/pkg/cases.bzl, cut down to the two cases.
const CASES_BZL: &str = r#"def _impl(ctx):
    return []

MyInfo = provider(fields = ["a"])

CASES = {
    "provider_schema": MyInfo,
    "range": range(3),
}

_O = "//command_line_option:bytecode_optimizers"

def _cast_tr_impl(settings, attr):
    return {"k": {_O: {"Opt": CASES[attr.case]}}}

_cast_tr = transition(implementation = _cast_tr_impl, inputs = [], outputs = [_O])

leaf = rule(implementation = _impl)

cast_top = rule(implementation = _impl, attrs = {"case": attr.string(), "dep": attr.label(cfg = _cast_tr)})
"#;

/// Made once by the oracle for this workspace (see the provenance file beside it).
const MODULE_BAZEL_LOCK: &str =
    include_str!("data/bytecode_optimizer_class_cast/MODULE.bazel.lock");

const BUILD: &str = r#"load(":cases.bzl", "CASES", "cast_top", "leaf")

leaf(name = "leaf")

[cast_top(name = "c_" + k, case = k, dep = ":leaf") for k in CASES]
"#;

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

#[test]
fn bytecode_optimizer_of_a_starlark_value_crashes_with_its_class_cast_exception() {
    let base = PathBuf::from(std::env::var("HOME").unwrap())
        .join(".cache/blaze/work/config-cluster/itest-bytecode-optimizer");
    let workspace = base.join("ws");
    let output_user_root = base.join("our");
    if workspace.exists() {
        let _ = run(&workspace, &output_user_root, &["shutdown"]);
    }
    let _ = std::fs::remove_dir_all(&base);
    write(&workspace.join("MODULE.bazel"), "");
    write(&workspace.join("MODULE.bazel.lock"), MODULE_BAZEL_LOCK);
    write(&workspace.join("tp/cases.bzl"), CASES_BZL);
    write(&workspace.join("tp/BUILD"), BUILD);

    let repository_cache = format!(
        "--repository_cache={}/.cache/blaze/repo-cache",
        std::env::var("HOME").unwrap()
    );
    let mut failures = Vec::new();
    for (target, cause) in [
        ("//tp:c_range", RANGE_CAUSE),
        ("//tp:c_provider_schema", PROVIDER_CAUSE),
    ] {
        let (rc, err) = run(
            &workspace,
            &output_user_root,
            &[
                "build",
                "--jobs=4",
                "--nobuild",
                "--color=no",
                "--curses=no",
                &repository_cache,
                "--repository_disable_download",
                "--lockfile_mode=error",
                target,
            ],
        );
        if rc != 37 {
            failures.push(format!("{target}: exit code {rc}, want 37\n{err}"));
        }
        for expected in [FATAL, cause] {
            if !err.lines().any(|line| line == expected) {
                failures.push(format!("{target}: missing line {expected:?}\n{err}"));
            }
        }
    }
    let _ = run(&workspace, &output_user_root, &["shutdown"]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
