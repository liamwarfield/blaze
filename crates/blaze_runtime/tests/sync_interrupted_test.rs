//! The `InterruptedException` that `syncPackageLoading` throws when the evaluation applying the
//! pending invalidations is interrupted (`applyInvalidation`, SkyframeExecutor.java:4098-4099)
//! reaches the catch of the command that synced: the dispatcher's for the commands that analyze
//! (BlazeCommandDispatcher.java:651-660, which sets the thread's interrupt again), and the
//! commands' own for query (QueryEnvironmentBasedCommand.java:120-121), canonicalize-flags
//! (CanonicalizeCommand.java:175-176), mod (ModCommand.java:324-328) and info
//! (InfoCommand.java:196-200 in its configuration supplier, :274-276 in `exec`).
//!
//! Each test: a `--watchfs` build gives the diff awareness its baseline; `hello/y.txt` is edited,
//! so the next `--watchfs` command's sync has an invalidation to apply; a one-shot hook interrupts
//! the command thread in that command's `beforeCommand`. The sync's evaluation of the ignored
//! subdirectories runs uninterruptibly and sets the interrupt again when it returns
//! (SkyframeExecutor.java:2260-2279), so `applyInvalidation` throws.
//!
//! PORT: no Java counterpart (no Java test interrupts the sync).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::EventKind;
use blaze_protos::failure_details::FailureDetail;
use blaze_protos::failure_details::failure_detail::Category;

/// The options of every command: the fixture's repository cache and its `@bazel_tools` (the
/// harness has no install base's), and `--watchfs`.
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

/// What the interrupted command gave.
#[derive(Debug)]
struct Outcome {
    code: i32,
    detail: FailureDetail,
    errors: Vec<String>,
    /// The thread's interrupt status right after the command (read and cleared).
    interrupt_pending: bool,
}

/// `args[0]` with [`options`], then the rest of `args`, run after a `--watchfs` build and an edit
/// of `hello/y.txt`, with the command thread interrupted in its `beforeCommand`.
fn interrupted_sync(args: &[&str]) -> Outcome {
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
    let armed = Arc::new(AtomicBool::new(false));
    let hook_armed = armed.clone();
    t.on_before_command(move |_env| {
        if hook_armed.swap(false, Ordering::SeqCst) {
            blaze_util::thread_interrupt::interrupt_current();
        }
    });
    let options = options(&t);
    let mut build: Vec<&str> = vec!["build", "--jobs=4"];
    build.extend(options.iter().map(String::as_str));
    build.push("//hello:all");
    let built = t.dispatch(&build).is_success();
    assert!(built, "{}", t.out_err().err_as_latin1());

    t.write("hello/y.txt", &["y2"]);
    armed.store(true, Ordering::SeqCst);
    let mut all: Vec<&str> = vec![args[0]];
    all.extend(options.iter().map(String::as_str));
    all.extend(&args[1..]);
    let code = t.dispatch(&all).get_exit_code().get_numeric_exit_code();
    let interrupt_pending = blaze_util::thread_interrupt::interrupted();
    assert!(!armed.load(Ordering::SeqCst), "the hook did not run");
    let detail = t
        .get_last_command_result()
        .and_then(|r| r.get_failure_detail())
        .cloned()
        .unwrap_or_else(|| panic!("no failure detail; exit {code}"));
    let errors = t
        .events()
        .iter()
        .filter(|e| e.get_kind() == EventKind::Error)
        .map(|e| e.get_message().into_owned())
        .collect();
    Outcome {
        code,
        detail,
        errors,
        interrupt_pending,
    }
}

/// Exit 8 with the `Interrupted.INTERRUPTED` code (InterruptedFailureDetails.detailedExitCode),
/// then the result message, the error events and the thread's interrupt after the command.
fn assert_interrupted(outcome: &Outcome, message: &str, errors: &[&str], interrupt_pending: bool) {
    assert_eq!(outcome.code, 8, "{outcome:?}");
    assert!(
        matches!(
            outcome.detail.category,
            Some(Category::Interrupted(ref i)) if i.code
                == blaze_protos::failure_details::interrupted::Code::Interrupted as i32
        ),
        "{outcome:?}"
    );
    assert_eq!(outcome.detail.message, message, "{outcome:?}");
    assert_eq!(outcome.errors, errors, "{outcome:?}");
    assert_eq!(outcome.interrupt_pending, interrupt_pending, "{outcome:?}");
}

/// BlazeCommandDispatcher.java:651-660: the interrupt is set again and reported.
#[test]
fn blaze_only_build_reports_the_dispatchers_catch_and_keeps_the_interrupt() {
    let outcome = interrupted_sync(&["build", "--jobs=4", "//hello:all"]);
    let message = "command interrupted while syncing package loading";
    assert_interrupted(&outcome, message, &[message], true);
}

/// cquery analyzes, so the dispatcher syncs and catches.
#[test]
fn blaze_only_cquery_reports_the_dispatchers_catch_and_keeps_the_interrupt() {
    let outcome = interrupted_sync(&["cquery", "//hello:all"]);
    let message = "command interrupted while syncing package loading";
    assert_interrupted(&outcome, message, &[message], true);
}

/// QueryEnvironmentBasedCommand.java:120-121 (`reportAndCreateInterruptResult`).
#[test]
fn blaze_only_query_reports_query_interrupted() {
    let outcome = interrupted_sync(&["query", "//hello:all"]);
    assert_interrupted(&outcome, "query interrupted", &["query interrupted"], false);
}

/// CanonicalizeCommand.java:175-176 (`handleInterruptedException`).
#[test]
fn blaze_only_canonicalize_flags_reports_canonicalization_interrupted() {
    let outcome = interrupted_sync(&["canonicalize-flags", "--", "--jobs=4"]);
    assert_interrupted(
        &outcome,
        "canonicalization interrupted",
        &["canonicalization interrupted"],
        false,
    );
}

/// ModCommand.java:324-328: the sync's exception has no message.
#[test]
fn blaze_only_mod_reports_mod_command_interrupted_null() {
    let outcome = interrupted_sync(&["mod", "graph"]);
    assert_interrupted(
        &outcome,
        "mod command interrupted: null",
        &["mod command interrupted: null"],
        false,
    );
}

/// InfoCommand.java:196-200: the configuration supplier, which `info` without keys calls first
/// (:251), reports "interrupted" and fails with the dispatcher's text.
#[test]
fn blaze_only_info_reports_interrupted_from_its_configuration_supplier() {
    let outcome = interrupted_sync(&["info"]);
    assert_interrupted(
        &outcome,
        "command interrupted while syncing package loading",
        &["interrupted"],
        false,
    );
}

/// InfoCommand.java:226, :274-276: `exec` syncs for `build-language` and its catch reports
/// nothing.
#[test]
fn blaze_only_info_build_language_reports_info_interrupted_without_an_event() {
    let outcome = interrupted_sync(&["info", "build-language"]);
    assert_interrupted(&outcome, "info interrupted", &[], false);
}
