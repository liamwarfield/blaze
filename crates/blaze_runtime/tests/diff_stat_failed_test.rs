//! A stat that fails while `handleDiffs` checks the files a `--watchfs` diff names throws an
//! `AbruptExitException` (DIFF_STAT_FAILED) out of the sync, and the command fails
//! (FileSystemValueCheckerInferringAncestors.java:216-233, SkyframeExecutor.java:3935); query and
//! canonicalize-flags report it as "Unknown error: " followed by its message
//! (QueryEnvironmentBasedCommand.java:122-123, CanonicalizeCommand.java:180-181).
//!
//! The test replays the oracle's probe sequence: a `--watchfs` build, then for each command an
//! edit of `hello/y.txt` and `hello` made unreadable (mode 000), the command, and `hello`
//! restored. Oracle record: ~/.cache/blaze/work/server-5/diff-stat-failed-results.txt (sha256
//! 3cabd73280fd109081103c25f4b1fe51039d32925f40f6a4b970bb81a134575b), made by
//! ~/.cache/blaze/work/server-5/probe-ds/run.sh: query exit 36 and canonicalize-flags exit 36,
//! each with "ERROR: Unknown error: Failed to check dirtiness of <ws>/hello/y.txt:
//! [unix_jni.cc:382] <ws>/hello/y.txt (Permission denied)"; mod and info exit 0. mod and info
//! do not fail because each runs right after a failed sync: the failed sync did not mark its
//! diff processed, so the next view is not in sequence with the last processed one
//! (LocalDiffAwareness.java:131 areInSequence), the diff treats everything as modified, and the
//! full check of such a sync does not throw on a failed stat.
//!
//! PORT: no Java counterpart (no Java test covers DIFF_STAT_FAILED).

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::EventKind;
use blaze_protos::failure_details::failure_detail::Category;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

/// Makes `hello` readable again when dropped (also when an assertion fails), so the fixture's
/// directory can be removed.
struct Restore(PathBuf);

impl Drop for Restore {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
    }
}

/// The options of every command of the sequence: the fixture's repository cache and its
/// `@bazel_tools` (the harness has no install base's), and `--watchfs`. The build gets the same,
/// so that every command's loading inputs are the build's (the probe gave every command the
/// repository cache and `--watchfs` only).
fn options(t: &BuildIntegrationTestCase) -> Vec<String> {
    let repository_cache = t
        .get_options()
        .iter()
        .find(|o| o.starts_with("--repository_cache="))
        .cloned()
        .expect("the fixture's --repository_cache option");
    vec![
        repository_cache,
        "--override_repository=bazel_tools=embedded_tools".to_owned(),
        "--watchfs".to_owned(),
    ]
}

/// `args[0]` with [`options`], then the rest of `args`; before it `hello/y.txt` is edited and
/// `hello` made unreadable, after it `hello` is restored. Returns the exit code and the error
/// events.
fn run_unreadable(t: &mut BuildIntegrationTestCase, n: usize, args: &[&str]) -> (i32, Vec<String>) {
    let hello = t.get_workspace().join("hello");
    std::fs::set_permissions(&hello, std::fs::Permissions::from_mode(0o755)).unwrap();
    t.write("hello/y.txt", &[&format!("y{n}")]);
    std::fs::set_permissions(&hello, std::fs::Permissions::from_mode(0o000)).unwrap();
    let _restore = Restore(hello);
    let options = options(t);
    let mut all: Vec<&str> = vec![args[0]];
    all.extend(options.iter().map(String::as_str));
    all.extend(&args[1..]);
    let code = t.dispatch(&all).get_exit_code().get_numeric_exit_code();
    let errors = t
        .events()
        .iter()
        .filter(|e| e.get_kind() == EventKind::Error)
        .map(|e| e.get_message().into_owned())
        .collect();
    (code, errors)
}

#[test]
fn blaze_only_a_failed_stat_of_a_watchfs_diff_fails_the_command() {
    let mut t = BuildIntegrationTestCase::new();
    t.write("hello/x.txt", &["x"]);
    t.write("hello/y.txt", &["y"]);
    t.write(
        "hello/BUILD",
        &[
            "genrule(",
            "    name = 'target',",
            "    srcs = ['x.txt', 'y.txt'],",
            "    outs = ['out'],",
            "    cmd = 'cat $(SRCS) > $@',",
            ")",
        ],
    );
    let options = options(&t);
    let mut build: Vec<&str> = vec!["build", "--jobs=4"];
    build.extend(options.iter().map(String::as_str));
    build.push("//hello/...");
    let built = t.dispatch(&build).is_success();
    assert!(built, "{}", t.out_err().err_as_latin1());

    let y = t.get_workspace().join("hello/y.txt");
    let unknown_error = format!(
        "Unknown error: Failed to check dirtiness of {}: [unix_jni.cc:382] {} (Permission denied)",
        y.display(),
        y.display()
    );

    // Oracle 2: query, exit 36, "ERROR: Unknown error: Failed to check dirtiness of ...".
    let (code, errors) = run_unreadable(&mut t, 2, &["query", "//hello/..."]);
    assert_eq!(code, 36, "query: {errors:?}");
    assert_eq!(errors, vec![unknown_error.clone()], "query");
    let detail = t
        .get_last_command_result()
        .and_then(|r| r.get_failure_detail())
        .cloned()
        .expect("a failure detail");
    // FileSystemValueCheckerInferringAncestors.java:226-229: the DIFF_STAT_FAILED detail, its
    // message without the prefix.
    assert!(
        matches!(
            detail.category,
            Some(Category::DiffAwareness(ref d)) if d.code
                == blaze_protos::failure_details::diff_awareness::Code::DiffStatFailed as i32
        ),
        "{detail:?}"
    );
    assert_eq!(
        format!("Unknown error: {}", detail.message),
        unknown_error,
        "query"
    );

    // Oracle 3: mod right after the failed sync, exit 0.
    let (code, errors) = run_unreadable(&mut t, 3, &["mod", "graph"]);
    assert_eq!(code, 0, "mod: {errors:?}");

    // Oracle 4: canonicalize-flags after mod's sync, exit 36 with the same text.
    let (code, errors) = run_unreadable(
        &mut t,
        4,
        &["canonicalize-flags", "--", "--compilation_mode=opt"],
    );
    assert_eq!(code, 36, "canonicalize-flags: {errors:?}");
    assert_eq!(errors, vec![unknown_error], "canonicalize-flags");

    // Oracle 5: info right after the failed sync, exit 0.
    let bin = format!("{}-bin", t.get_runtime().get_product_name());
    let (code, errors) = run_unreadable(&mut t, 5, &["info", &bin]);
    assert_eq!(code, 0, "info: {errors:?}");
}
