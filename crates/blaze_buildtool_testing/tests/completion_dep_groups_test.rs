//! The direct dependency groups of the completion and build driver nodes of a top-level target
//! (exec-6, root's S1 of 2026-12-13: the configuration and package requests of the completion
//! functions and BuildDriverFunction). Blaze-only (no JUnit class at the pin checks these edges);
//! the expected groups are the oracle's: `~/.cache/blaze/work/exec-6/cd.sh bazel` (workspace
//! `c4-ws/cd`, one genrule `//cd:g`), `dump --skyframe=deps`, output `cd-bazel.txt`, run on
//! 2026-12-13:
//!
//! - `TARGET_COMPLETION` of `//cd:g`: [CONFIGURED_TARGET], [ACTION_EXECUTION],
//!   [PACKAGE:cd, BUILD_CONFIGURATION]. The third group is one request of
//!   `ConfiguredTargetAndData.fromExistingConfiguredTargetInSkyframe` (ConfiguredTargetAndData
//!   .java:133), from `TargetCompletor.createSucceeded` (TargetCompletor.java:113), after the
//!   artifacts.
//! - `BUILD_DRIVER` of `//cd:g`: [PRECOMPUTED:build_id], [CONFIGURED_TARGET], [PACKAGE:cd],
//!   [BUILD_CONFIGURATION], [TARGET_COMPLETION] (BuildDriverFunction.java:165, :174, :426 and
//!   :439 in announceTopLevelConfiguredTargetAnalyzed; the request at :246 finds the
//!   configuration already requested).
//!
//! Before (execution_seam.rs `get_configured_target` requested the configuration for every
//! caller, the negative control of 2026-12-13): `TARGET_COMPLETION` got [CONFIGURED_TARGET],
//! [BUILD_CONFIGURATION], [ACTION_EXECUTION] (the check stopped there).

use blaze_buildtool_testing::BuildIntegrationTestCase;

/// The direct dep groups of the one done node named `<function>:...` that names `label`, from
/// `dump --skyframe=deps` of the kept graph. Each dep is its function name, plus its argument
/// for `PACKAGE` and `PRECOMPUTED`, where the argument holds no hash.
fn dep_groups(t: &BuildIntegrationTestCase, function: &str, label: &str) -> Vec<Vec<String>> {
    let evaluator = t.get_kept_evaluator().expect("a kept graph");
    let prefix = format!("{function}:");
    let dump = blaze_skyframe::dump::dump_deps(&evaluator, &|name| {
        name.starts_with(&prefix) && name.contains(label)
    });
    let mut nodes = 0;
    let mut groups: Vec<Vec<String>> = Vec::new();
    for line in dump.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if !line.starts_with(' ') {
            nodes += 1;
        } else if line.starts_with("  Group ") {
            groups.push(Vec::new());
        } else if let Some(dep) = line.strip_prefix("    ") {
            let (dep_function, argument) = dep.split_once(':').unwrap_or((dep, ""));
            let dep = match dep_function {
                "PACKAGE" | "PRECOMPUTED" => format!("{dep_function}:{argument}"),
                _ => dep_function.to_owned(),
            };
            groups.last_mut().expect("a group").push(dep);
        } else {
            panic!("unexpected dump line: {line}");
        }
    }
    assert_eq!(nodes, 1, "nodes {function} of {label} in:\n{dump}");
    groups
}

fn groups(expected: &[&[&str]]) -> Vec<Vec<String>> {
    expected
        .iter()
        .map(|g| g.iter().map(|d| d.to_string()).collect())
        .collect()
}

#[test]
fn completion_and_build_driver_dep_groups() {
    let mut t = BuildIntegrationTestCase::new();
    // cd.sh's cd/BUILD.bazel.
    t.write(
        "cd/BUILD",
        &[
            "genrule(",
            "    name = \"g\",",
            "    outs = [\"g.txt\"],",
            "    cmd = \"echo hi > $@\",",
            ")",
        ],
    );
    assert!(t.build_target(&["//cd:g"]).is_success());

    let completion = dep_groups(&t, "TARGET_COMPLETION", "label=//cd:g,");
    let build_driver = dep_groups(&t, "BUILD_DRIVER", "label=//cd:g,");
    assert_eq!(
        completion,
        groups(&[
            &["CONFIGURED_TARGET"],
            &["ACTION_EXECUTION"],
            &["PACKAGE:cd", "BUILD_CONFIGURATION"],
        ]),
        "FAILED TARGET_COMPLETION: got {completion:?}"
    );
    assert_eq!(
        build_driver,
        groups(&[
            &["PRECOMPUTED:build_id"],
            &["CONFIGURED_TARGET"],
            &["PACKAGE:cd"],
            &["BUILD_CONFIGURATION"],
            &["TARGET_COMPLETION"],
        ]),
        "FAILED BUILD_DRIVER: got {build_driver:?}"
    );
}
