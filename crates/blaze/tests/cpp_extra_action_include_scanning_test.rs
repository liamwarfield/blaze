//! The inputs an extra action sees of a `CppCompileAction` it shadows
//! (`CppCompileAction.getInputFilesForExtraAction`, CppCompileAction.java:1927): with include
//! scanning (`--experimental_unsupported_and_brittle_include_scanning
//! --features=cc_include_scanning`) the headers the scanner finds, without it every declared
//! header. `//p:lib` is a `cc_library` whose `lib.cc` includes `p/a.h` of its two headers `a.h`
//! and `b.h`; `//p:al` listens to `CppCompile` with an `extra_action` that lists the headers
//! visible in its sandbox (`--spawn_strategy=sandboxed`), which are its inputs.
//!
//! Expected values come from the oracle (Bazel 9.3.2, 2026-12-13, config-cluster
//! xa-probe/run.sh, the same workspace, flags, lockfile and repository cache; see
//! `data/cpp_extra_action_include_scanning/PROVENANCE`): `scan` lists `p/a.h`, `noscan` lists
//! `p/a.h` and `p/b.h`, both builds exit 0.
//!
//! Starts a Blaze server on a workspace under
//! `~/.cache/blaze/work/config-cluster/itest-cpp-extra-action` (`--max_idle_secs=60`,
//! `--jobs=4`, shut down at the end, also when the test fails). It runs without a network
//! (`BLAZE_NO_NETWORK=1`): module resolution reads the oracle's lockfile for this workspace
//! (`data/cpp_extra_action_include_scanning/MODULE.bazel.lock`, as the oracle wrote it) with
//! `--lockfile_mode=error` and `--repository_disable_download`, and the repositories come from
//! the shared repository cache (`~/.cache/blaze/repo-cache`). It needs `gcc` on the PATH it
//! gives Blaze (`/usr/bin:/bin`) and `linux-sandbox` in Blaze's install base; without either it
//! fails naming what is missing.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Made once by the oracle for this workspace (see the provenance file beside it).
const MODULE_BAZEL_LOCK: &str =
    include_str!("data/cpp_extra_action_include_scanning/MODULE.bazel.lock");

const MODULE_BAZEL: &str = "bazel_dep(name = \"rules_cc\", version = \"0.2.17\")\n";

const BUILD: &str = r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")

cc_library(
    name = "lib",
    srcs = ["lib.cc"],
    hdrs = ["a.h", "b.h"],
)

extra_action(
    name = "list_inputs",
    cmd = "find . -name '*.h' -path '*p/*' | sed 's|^.*/p/|p/|' | sort > $(output $(ACTION_ID).txt)",
    out_templates = ["$(ACTION_ID).txt"],
)

action_listener(
    name = "al",
    extra_actions = [":list_inputs"],
    mnemonics = ["CppCompile"],
)
"#;

/// The extra action outputs of each case, each followed by a line `--` (the oracle's
/// xa-probe/expect/oracle-offline-<case>.txt).
const CASES: [(&str, &[&str], &str); 2] = [
    (
        "scan",
        &[
            "--experimental_unsupported_and_brittle_include_scanning",
            "--features=cc_include_scanning",
        ],
        "p/a.h\n--\n",
    ),
    ("noscan", &[], "p/a.h\np/b.h\n--\n"),
];

fn write(path: &Path, contents: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

/// Runs one Blaze command in `workspace`; returns (exit code, stdout, stderr).
fn run(workspace: &Path, output_user_root: &Path, args: &[&str]) -> (i32, String, String) {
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
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Shuts the server down when the test ends, also when it fails.
struct Server<'a> {
    workspace: &'a Path,
    output_user_root: &'a Path,
}

impl Drop for Server<'_> {
    fn drop(&mut self) {
        let _ = run(self.workspace, self.output_user_root, &["shutdown"]);
    }
}

/// The files under `dir` whose path has a component `extra_actions` and that end in `.txt`,
/// sorted.
fn extra_action_outputs(dir: &Path, under_extra_actions: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        let here = under_extra_actions || path.file_name().is_some_and(|n| n == "extra_actions");
        if path.is_dir() && !path.is_symlink() {
            extra_action_outputs(&path, here, out);
        } else if here && path.extension().is_some_and(|e| e == "txt") {
            out.push(path);
        }
    }
    out.sort();
}

#[test]
fn extra_action_of_cpp_compile_sees_the_scanned_headers() {
    let home = std::env::var("HOME").unwrap();
    let base = PathBuf::from(&home).join(".cache/blaze/work/config-cluster/itest-cpp-extra-action");
    let workspace = base.join("ws");
    let output_user_root = base.join("our");
    write(&workspace.join("MODULE.bazel"), MODULE_BAZEL);
    write(&workspace.join("MODULE.bazel.lock"), MODULE_BAZEL_LOCK);
    write(&workspace.join("p/BUILD"), BUILD);
    write(
        &workspace.join("p/lib.cc"),
        "#include \"p/a.h\"\nint f() { return A; }\n",
    );
    write(&workspace.join("p/a.h"), "#define A 1\n");
    write(&workspace.join("p/b.h"), "#define B 2\n");

    assert!(
        ["/usr/bin/gcc", "/bin/gcc"]
            .iter()
            .any(|p| Path::new(p).exists()),
        "missing: gcc on the PATH /usr/bin:/bin (the C++ toolchain this test compiles with)"
    );

    let _server = Server {
        workspace: &workspace,
        output_user_root: &output_user_root,
    };
    let (rc, install_base, err) = run(&workspace, &output_user_root, &["info", "install_base"]);
    assert_eq!(rc, 0, "info install_base: exit code {rc}\n{err}");
    let linux_sandbox = PathBuf::from(install_base.trim()).join("linux-sandbox");
    assert!(
        linux_sandbox.exists(),
        "missing: {} (linux-sandbox of Blaze's install base)",
        linux_sandbox.display()
    );

    let repository_cache = format!("--repository_cache={home}/.cache/blaze/repo-cache");
    let mut failures = Vec::new();
    for (case, flags, expected) in CASES {
        let (rc, _, err) = run(&workspace, &output_user_root, &["clean"]);
        assert_eq!(rc, 0, "{case}: clean: exit code {rc}\n{err}");
        let mut args: Vec<&str> = vec![
            "build",
            "--jobs=4",
            "--color=no",
            "--curses=no",
            repository_cache.as_str(),
            "--repository_disable_download",
            "--lockfile_mode=error",
            "--spawn_strategy=sandboxed",
            "--experimental_action_listener=//p:al",
        ];
        args.extend_from_slice(flags);
        args.push("//p:lib");
        let (rc, _, err) = run(&workspace, &output_user_root, &args);
        if rc != 0 {
            failures.push(format!("{case}: exit code {rc}, want 0\n{err}"));
            continue;
        }
        let (rc, output_path, err) = run(&workspace, &output_user_root, &["info", "output_path"]);
        assert_eq!(rc, 0, "{case}: info output_path: exit code {rc}\n{err}");
        let mut outputs = Vec::new();
        extra_action_outputs(Path::new(output_path.trim()), false, &mut outputs);
        let mut listed = String::new();
        for output in &outputs {
            listed.push_str(&std::fs::read_to_string(output).unwrap());
            listed.push_str("--\n");
        }
        if listed != expected {
            failures.push(format!(
                "{case}: the extra action listed {listed:?}, want {expected:?} ({outputs:?})"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
