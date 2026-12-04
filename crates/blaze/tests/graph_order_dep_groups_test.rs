//! The Skyframe dependency groups of `//pkg:top` in the graph-order scenario equal the oracle's
//! (`scripts/w4/scenarios/graph-order`): one group per request of the CONFIGURED_TARGET node, in
//! order, so the state-machine driver's passes (lookups of values that are not done stay pending
//! until the restart, `Environment::lookup_deferring`) are Java's.
//!
//! Replaces the Blaze-own unit test `configured_target_lookups_follow_the_rounds_of_the_oracle_dump`
//! (dependency_map_producer.rs until checkpoint 53), which checked a simulation of the rounds that
//! the driver conversion removed. This one runs the real evaluation.
//!
//! Expected values: `scripts/w4/scenarios/graph-order/DEPS.txt`, the oracle's (Bazel 9.3.2)
//! `dump --skyframe=deps` after `cquery "deps(//pkg:top)"` in a fresh output base, with the flag
//! alias map of PLATFORM keys elided and the identity hash of the BUILD_OPTIONS_SCOPE key
//! replaced. Blaze's dump gets the same normalizations; the BUILD_OPTIONS_SCOPE key's text itself
//! (Java prints `Object.toString`) is an open text item, so that key is compared by its position
//! only.
//!
//! Starts a Blaze server on a copy of the scenario workspace under
//! `~/.cache/blaze/work/config-cluster/itest` and reads the shared repository cache
//! (`~/.cache/blaze/repo-cache`), so it is ignored by default:
//! `scripts/cargo-capped test -p blaze --test graph_order_dep_groups_test -- --ignored`.

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

struct Blaze {
    workspace: PathBuf,
    output_user_root: PathBuf,
}

impl Blaze {
    /// Runs one command; returns (exit code, stdout, stderr).
    fn run(&self, args: &[&str]) -> (i32, String, String) {
        let home = std::env::var("HOME").unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_blaze"))
            .current_dir(&self.workspace)
            .env_clear()
            .env("HOME", &home)
            .env("PATH", "/usr/bin:/bin")
            // One server for the cquery and the dump: the dump reads the graph the cquery left.
            .env("BLAZE_SERVER_MODE", "daemon")
            .arg(format!(
                "--output_user_root={}",
                self.output_user_root.display()
            ))
            .args(["--max_idle_secs=60", "--nohome_rc", "--nosystem_rc"])
            .args(args)
            .output()
            .unwrap();
        (
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    }
}

/// One dependency key line as DEPS.txt writes it: the flag alias map of a PLATFORM key elided,
/// and any BUILD_OPTIONS_SCOPE key as one placeholder (see the module documentation).
fn normalize_key(key: &str) -> String {
    if key.starts_with("BUILD_OPTIONS_SCOPE:") {
        return "BUILD_OPTIONS_SCOPE:<key>".to_owned();
    }
    const ALIASES: &str = "flagAliasMappings={";
    if let Some(start) = key.find(ALIASES) {
        let rest = &key[start + ALIASES.len()..];
        let end = rest.find('}').expect("the alias map ends");
        return format!("{}{ALIASES}...{}", &key[..start], &rest[end..]);
    }
    key.to_owned()
}

/// The groups of the node whose key line is `node` in a `dump --skyframe=deps` text: one entry
/// per "Group" line, with its keys in order.
fn groups_of(dump: &str, node: &str) -> Vec<Vec<String>> {
    let mut groups: Vec<Vec<String>> = Vec::new();
    let mut in_node = false;
    for line in dump.lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        if !line.starts_with(' ') {
            if in_node {
                break;
            }
            in_node = line == node;
            continue;
        }
        if !in_node {
            continue;
        }
        if line.trim_start().starts_with("Group ") {
            groups.push(Vec::new());
            continue;
        }
        groups
            .last_mut()
            .expect("a key after a Group line")
            .push(normalize_key(line.trim_start()));
    }
    groups
}

#[test]
#[ignore = "starts a Blaze server on the graph-order scenario with the shared repository cache; run with --ignored"]
fn configured_target_dep_groups_of_pkg_top_equal_the_oracle_dump() {
    let scenario = repo_root().join("scripts/w4/scenarios/graph-order");
    let base = PathBuf::from(std::env::var("HOME").unwrap())
        .join(".cache/blaze/work/config-cluster/itest");
    let workspace = base.join("ws");
    let output_user_root = base.join("our");
    let blaze = Blaze {
        workspace: workspace.clone(),
        output_user_root: output_user_root.clone(),
    };
    // A fresh output base, as the oracle's recording.
    if workspace.exists() {
        let _ = blaze.run(&["shutdown"]);
    }
    let _ = std::fs::remove_dir_all(&workspace);
    let _ = std::fs::remove_dir_all(&output_user_root);
    copy_dir(&scenario.join("ws"), &workspace);

    let repository_cache = format!(
        "--repository_cache={}/.cache/blaze/repo-cache",
        std::env::var("HOME").unwrap()
    );
    let (rc, _, err) = blaze.run(&["cquery", "--jobs=4", &repository_cache, "deps(//pkg:top)"]);
    assert_eq!(rc, 0, "{err}");
    let (rc, dump, err) = blaze.run(&["dump", "--skyframe=deps"]);
    assert_eq!(rc, 0, "{err}");
    let _ = blaze.run(&["shutdown"]);

    let expected_dump = std::fs::read_to_string(scenario.join("DEPS.txt")).unwrap();
    let node = "CONFIGURED_TARGET:ConfiguredTargetKey{label=//pkg:top, \
                config=BuildConfigurationKey[a7a71fd16b14112464272f754633480c74c664f2488224c592ebf2dfc7a06b18]}";
    let expected = groups_of(&expected_dump, node);
    assert!(!expected.is_empty(), "DEPS.txt has no entry {node}");
    let got = groups_of(&dump, node);
    assert_eq!(got, expected);
}
