//! A canonical `--override_repository` of a repository that no module defines is rejected by
//! REPOSITORY_MAPPING before PACKAGE loads the package (Java `RepositoryMappingFunction.compute`,
//! RepositoryMappingFunction.java:56). This is the evidence for the invariant in
//! `blaze_sky_loading/src/package_function.rs` (`loadPackage` never sees a null repository
//! mapping; root's ruling, 2026-12-04).
//!
//! Expected values: the oracle (Bazel 9.3.2), `build --nobuild` of `@@nonexist//pkg:x` and
//! `@@nonexist//:x` in a workspace with an empty MODULE.bazel and
//! `--override_repository=nonexist=<dir>` (recorded 2026-12-04 by the config-cluster thread,
//! `~/.cache/blaze/work/config-cluster/ws-oracle/nullmap`): exit code 1 and these two lines.
//!
//! Starts a Blaze server on a workspace under `~/.cache/blaze/work/config-cluster/itest-nullmap`
//! and reads the shared repository cache (`~/.cache/blaze/repo-cache`), so it is ignored by
//! default:
//! `scripts/cargo-capped test -p blaze --test override_unknown_repository_test -- --ignored`.

use std::path::{Path, PathBuf};
use std::process::Command;

const ORACLE_ERRORS: [&str; 2] = [
    "ERROR: Skipping '{target}': no such package '@@nonexist//': the repository @@nonexist does \
     not exist, but has been specified as overridden with --override_repository. Use \
     --inject_repository instead to add a new repository.",
    "ERROR: no such package '@@nonexist//': the repository @@nonexist does not exist, but has \
     been specified as overridden with --override_repository. Use --inject_repository instead to \
     add a new repository.",
];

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
#[ignore = "starts a Blaze server with the shared repository cache; run with --ignored"]
fn canonical_override_of_an_unknown_repository_fails_in_the_repository_mapping() {
    let base = PathBuf::from(std::env::var("HOME").unwrap())
        .join(".cache/blaze/work/config-cluster/itest-nullmap");
    let workspace = base.join("ws");
    let external = base.join("ext");
    let output_user_root = base.join("our");
    if workspace.exists() {
        let _ = run(&workspace, &output_user_root, &["shutdown"]);
    }
    let _ = std::fs::remove_dir_all(&base);
    write(&workspace.join("MODULE.bazel"), "");
    write(&external.join("REPO.bazel"), "");
    write(&external.join("BUILD"), "filegroup(name=\"x\")\n");
    write(&external.join("pkg/BUILD"), "filegroup(name=\"x\")\n");

    let repository_cache = format!(
        "--repository_cache={}/.cache/blaze/repo-cache",
        std::env::var("HOME").unwrap()
    );
    let override_repository = format!("--override_repository=nonexist={}", external.display());
    let mut failures = Vec::new();
    for target in ["@@nonexist//pkg:x", "@@nonexist//:x"] {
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
                &override_repository,
                target,
            ],
        );
        if rc != 1 {
            failures.push(format!("{target}: exit code {rc}, want 1\n{err}"));
        }
        for expected in ORACLE_ERRORS {
            let expected = expected.replace("{target}", target);
            if !err.lines().any(|line| line == expected) {
                failures.push(format!("{target}: missing line {expected:?}\n{err}"));
            }
        }
    }
    let _ = run(&workspace, &output_user_root, &["shutdown"]);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
