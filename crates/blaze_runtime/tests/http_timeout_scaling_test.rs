//! A non-positive `--http_timeout_scaling` gives no warning on the console.
//!
//! PORT: no Java counterpart (no Java test asserts this warning).

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::EventKind;

const WARNING: &str = "Ignoring request to scale http timeouts by a non-positive factor";

/// Java gives the warning in one place, the command environment (CommandEnvironment.java:303),
/// to the environment's new reporter, which has no handler yet (CommandEnvironment.java:253;
/// the dispatcher adds its stored handler only at BlazeCommandDispatcher.java:489), so it is not
/// shown; the downloader then takes the factor of 1 without a warning of its own. The oracle,
/// `build --nobuild --http_timeout_scaling=0 //:foo`, prints no such warning (exit 0).
///
/// PORT: no Java counterpart (no Java test asserts this warning).
#[test]
fn blaze_only_a_non_positive_http_timeout_scaling_gives_no_warning() {
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "foo/BUILD",
        &["genrule(name = 'foo', outs = ['out'], cmd = 'touch $@')"],
    );
    t.add_options(&["--nobuild", "--http_timeout_scaling=0"]);
    let built = t.build_target(&["//foo:foo"]).is_success();
    assert!(built, "{}", t.out_err().err_as_latin1());
    let events = t.events();
    let warnings = events
        .iter()
        .filter(|e| e.get_kind() == EventKind::Warning && e.get_message() == WARNING)
        .count();
    assert_eq!(warnings, 0, "{events:?}");
}
