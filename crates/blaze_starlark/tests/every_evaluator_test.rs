//! Every evaluator Blaze creates outside tests comes from `blaze_starlark::eval::new_evaluator`,
//! which installs what Java gives every `StarlarkThread`: the CPU profiler's call-stack hook,
//! the debugger's hook and the semantics (review 2026-12-03 CP-1: evaluators made elsewhere were
//! never profiled).

use std::path::{Path, PathBuf};

/// Files that are test-only modules (`#[cfg(test)] mod ...` in their parent) or are not Blaze's
/// runtime (the conformance harness runs Bazel's ScriptTest files on a bare interpreter).
const ALLOWED: &[&str] = &[
    "crates/blaze_starlark/src/eval.rs",
    "crates/blaze_packages/src/types/test_util.rs",
    "crates/starlark_conformance/",
];

/// Whether `relative` lies in a crate's `src/tests/` directory and that crate's `lib.rs` declares
/// the module only for tests (`#[cfg(test)]` on the line before `mod tests;`).
// PORT: no Java counterpart
fn in_test_only_tests_module(workspace: &Path, relative: &str) -> bool {
    let Some(rest) = relative.strip_prefix("crates/") else {
        return false;
    };
    let Some((krate, below)) = rest.split_once('/') else {
        return false;
    };
    if !below.starts_with("src/tests/") {
        return false;
    }
    let Ok(lib) = std::fs::read_to_string(workspace.join("crates").join(krate).join("src/lib.rs"))
    else {
        return false;
    };
    let lines: Vec<&str> = lib.lines().map(str::trim).collect();
    lines
        .windows(2)
        .any(|w| w[0] == "#[cfg(test)]" && w[1] == "mod tests;")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_evaluator_is_made_by_new_evaluator() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for krate in std::fs::read_dir(workspace.join("crates"))
        .unwrap()
        .flatten()
    {
        rust_files(&krate.path().join("src"), &mut files);
    }
    let mut offenders = Vec::new();
    for file in files {
        let relative = file
            .strip_prefix(&workspace)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if ALLOWED.iter().any(|a| relative.starts_with(a))
            || in_test_only_tests_module(&workspace, &relative)
        {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        // Code after a top-level `#[cfg(test)]` is a test module.
        let mut in_tests = false;
        for (i, line) in text.lines().enumerate() {
            if line.starts_with("#[cfg(test)]") {
                in_tests = true;
            }
            if !in_tests && line.contains("Evaluator::new(") && !line.trim_start().starts_with("//")
            {
                offenders.push(format!("{relative}:{}", i + 1));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "evaluators not made by blaze_starlark::eval::new_evaluator: {offenders:?}"
    );
}
