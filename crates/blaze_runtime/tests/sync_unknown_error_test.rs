//! The commands that sync package loading themselves report an `AbruptExitException` of that
//! sync as "Unknown error: " followed by its message, with its detailed exit code
//! (QueryEnvironmentBasedCommand.java:122-123, CanonicalizeCommand.java:180-181,
//! ModCommand.java:329-330). The trigger here is Skyfocus refusing a change outside the active
//! directories (SkyframeExecutor.java:4217), thrown out of the sync. `query` and `mod` never
//! reach it so: after a Skyfocus build, `beforeCommand` refuses a command that loads
//! (CommandEnvironment.java:966-985) before the sync, so canonicalize-flags (and info, which
//! returns the code without the prefix) are what is tested here. Oracle:
//! ~/.cache/blaze/work/server-5/probe-ue/oracle.txt (query and mod: "is not supported after
//! using Skyfocus", exit 2; canonicalize-flags: "ERROR: Unknown error: Skyfocus detected
//! changes outside of the active directories. ...", exit 2; info: exit 2, no error).
//!
//! PORT: no Java counterpart (no Java test asserts the prefix).

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::EventKind;

const REFUSAL: &str = "Skyfocus detected changes outside of the active directories.";

/// A server whose next sync refuses: a Skyfocus build of `//hello/...` with only `hello/x.txt`
/// active, then an edit of `hello/y.txt`.
fn refusing_server() -> BuildIntegrationTestCase {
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
    t.add_options(&[
        "--experimental_enable_skyfocus",
        "--experimental_active_directories=hello/x.txt",
    ]);
    let built = t.build_target(&["//hello/..."]).is_success();
    assert!(built, "{}", t.out_err().err_as_latin1());
    t.write("hello/y.txt", &["y2"]);
    t
}

/// The fixture's `--repository_cache=` option. The harness has no output user root, so a command
/// run without it stops at Blaze's own check of the default repository cache before the sync
/// (exit 36 for canonicalize-flags, 37 for info); the oracle runs with an output user root and
/// needs none.
fn repository_cache_option(t: &BuildIntegrationTestCase) -> String {
    t.get_options()
        .iter()
        .find(|o| o.starts_with("--repository_cache="))
        .cloned()
        .expect("the fixture's --repository_cache option")
}

/// Runs the command `args[0]` with the fixture's repository cache option, then the rest of `args`,
/// and checks Java's report: exit 2 with the Skyfocus failure detail (its message without the
/// prefix), and the error event "Unknown error: " + message.
fn assert_unknown_error(args: &[&str]) {
    let mut t = refusing_server();
    let repository_cache = repository_cache_option(&t);
    let mut all: Vec<&str> = vec![args[0], &repository_cache];
    all.extend(&args[1..]);
    let result = t.dispatch(&all).clone();
    assert_eq!(
        result.get_exit_code().get_numeric_exit_code(),
        2,
        "{args:?}"
    );
    let detail = result.get_failure_detail().expect("a failure detail");
    assert!(detail.message.starts_with(REFUSAL), "{}", detail.message);
    let events = t.events();
    let errors: Vec<String> = events
        .iter()
        .filter(|e| e.get_kind() == EventKind::Error)
        .map(|e| e.get_message().into_owned())
        .collect();
    assert!(
        errors
            .iter()
            .any(|m| *m == format!("Unknown error: {}", detail.message)),
        "{args:?}: {errors:?}"
    );
    assert!(
        !errors.iter().any(|m| m.starts_with(REFUSAL)),
        "{args:?}: {errors:?}"
    );
}

/// `info` gives the sync's exception its detailed exit code and reports no event: the supplier
/// rethrows it (InfoCommand.java:194-195) and `exec` returns its code (InfoCommand.java:265-268).
///
/// PORT: no Java counterpart (no Java test covers it).
#[test]
fn blaze_only_info_returns_a_sync_abrupt_exit_without_an_event() {
    let mut t = refusing_server();
    let bin = format!("{}-bin", t.get_runtime().get_product_name());
    let repository_cache = repository_cache_option(&t);
    let result = t.dispatch(&["info", &repository_cache, &bin]).clone();
    assert_eq!(result.get_exit_code().get_numeric_exit_code(), 2);
    let detail = result.get_failure_detail().expect("a failure detail");
    assert!(detail.message.starts_with(REFUSAL), "{}", detail.message);
    assert!(
        matches!(
            detail.category,
            Some(blaze_protos::failure_details::failure_detail::Category::Skyfocus(_))
        ),
        "{detail:?}"
    );
    let events = t.events();
    let errors: Vec<String> = events
        .iter()
        .filter(|e| e.get_kind() == EventKind::Error)
        .map(|e| e.get_message().into_owned())
        .collect();
    assert!(!errors.iter().any(|m| m.contains(REFUSAL)), "{errors:?}");
}

/// PORT: no Java counterpart (no Java test asserts the prefix).
#[test]
fn blaze_only_canonicalize_flags_reports_a_sync_abrupt_exit_as_unknown_error() {
    assert_unknown_error(&["canonicalize-flags", "--", "--compilation_mode=opt"]);
}
