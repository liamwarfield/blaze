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

/// Where the scan of a file is (see [`non_test_lines`]).
// PORT: no Java counterpart
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scan {
    /// Outside test-only items: the lines are scanned.
    Outside,
    /// After a `#[cfg(test)]` attribute, before the first line of its item.
    Attribute,
    /// Inside the test-only item, before its closing line.
    Item,
}

/// The state after the first line of a test-only item: a line that ends with `;` or `}` is the
/// whole item (`mod tests;`, `use super::*;`, `fn f() {}`).
// PORT: no Java counterpart
fn after_first_line(first: &str) -> Scan {
    let first = first.trim_end();
    if first.ends_with(';') || first.ends_with('}') {
        Scan::Outside
    } else {
        Scan::Item
    }
}

/// The lines of `text` (numbered from 1) outside test-only items. A test-only item is the item
/// under a `#[cfg(test)]` attribute at column 0, with the attributes, comments and blank lines
/// between them. It ends at its first line when that line ends with `;` or `}`, else at the
/// first later line at column 0 that closes it (rustfmt puts an item's closing line there): a
/// line that starts with `}`, or with `)` or `]` and ends with `;`. A closing line that is
/// really inside a string ends the item early, so the rest is scanned: that can report too
/// much, never too little.
// PORT: no Java counterpart
fn non_test_lines(text: &str) -> Vec<(usize, &str)> {
    let mut scan = Scan::Outside;
    let mut lines = Vec::new();
    for (i, line) in text.lines().enumerate() {
        match scan {
            Scan::Outside => {
                if let Some(rest) = line.strip_prefix("#[cfg(test)]") {
                    let rest = rest.trim();
                    scan = if rest.is_empty() || rest.starts_with("//") {
                        Scan::Attribute
                    } else {
                        after_first_line(rest)
                    };
                } else {
                    lines.push((i + 1, line));
                }
            }
            Scan::Attribute => {
                let t = line.trim_start();
                if !(t.is_empty() || t.starts_with("#[") || t.starts_with("//")) {
                    scan = after_first_line(line);
                }
            }
            Scan::Item => {
                if line.starts_with('}')
                    || ((line.starts_with(')') || line.starts_with(']'))
                        && line.trim_end().ends_with(';'))
                {
                    scan = Scan::Outside;
                }
            }
        }
    }
    lines
}

/// The lines of `text` that make an evaluator, as `<relative>:<line>`.
// PORT: no Java counterpart
fn offenders_in(relative: &str, text: &str) -> Vec<String> {
    non_test_lines(text)
        .into_iter()
        .filter(|(_, line)| {
            line.contains("Evaluator::new(") && !line.trim_start().starts_with("//")
        })
        .map(|(n, _)| format!("{relative}:{n}"))
        .collect()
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
        offenders.extend(offenders_in(&relative, &text));
    }
    assert!(
        offenders.is_empty(),
        "evaluators not made by blaze_starlark::eval::new_evaluator: {offenders:?}"
    );
}

/// The guard's scan of one file: code after a test module, a test-only function or a test-only
/// `use` is scanned again (engine review 2026-12-22 B-1); the test-only items are not.
#[test]
fn only_test_only_items_are_skipped() {
    let text = "\
use a::b;

#[cfg(test)]
mod tests {
    fn t() {
        let _ = Evaluator::new(&module);
    }
}

#[cfg(test)]
use c::d;
#[cfg(test)]
#[allow(dead_code)]
// A test helper.
fn helper(
    x: u8,
) -> u8 {
    let _ = Evaluator::new(&module);
    x
}
#[cfg(test)]
mod more_tests;
#[cfg(test)]
const TABLE: &[&str] = &[
    \"Evaluator::new(\",
];

fn product() {
    let _ = Evaluator::new(&module);
}
";
    assert_eq!(offenders_in("f.rs", text), ["f.rs:29"]);
    let scanned: Vec<usize> = non_test_lines(text).into_iter().map(|(n, _)| n).collect();
    assert_eq!(scanned, [1, 2, 9, 27, 28, 29, 30]);
}

/// The same on a copy of a file of the tree with a test module in the middle, an evaluator
/// planted after the module (in the copy, not in the tree): the old rule, which stopped at the
/// first `#[cfg(test)]`, did not see it.
#[test]
fn planted_evaluator_after_a_test_module_is_found() {
    let relative = "crates/blaze_sky_loading/src/debug_print.rs";
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let text = std::fs::read_to_string(workspace.join(relative)).unwrap();
    assert!(offenders_in(relative, &text).is_empty());
    let first_test = text
        .lines()
        .position(|l| l.starts_with("#[cfg(test)]"))
        .expect("a test module in the copied file");
    let text = text.trim_end();
    let planted_line = text.lines().count() + 2;
    let copy = format!("{text}\nfn planted() {{\n    let _ = Evaluator::new(&module);\n}}\n");
    assert!(first_test + 1 < planted_line);
    assert_eq!(
        offenders_in(relative, &copy),
        [format!("{relative}:{planted_line}")]
    );
}
