//! Flags ruled not ported (docs/not-ported.md): each is refused as an option error naming it,
//! exit code 2, on every command whose options have it. Blaze-only tests (the rulings have no
//! Java test).

use blaze_buildtool_testing::BuildIntegrationTestCase;

const ASYNC_EXECUTION_ERROR: &str = "--experimental_async_execution cannot be honoured in Blaze: it runs actions on JVM virtual \
     threads";

/// `--experimental_async_execution` (BuildRequestOptions) runs actions on JVM virtual threads:
/// refused on a build (ruling of 2026-12-12).
#[test]
fn async_execution_is_an_option_error() {
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "x/BUILD",
        &["genrule(name = 'x', outs = ['x.out'], cmd = 'touch $@')"],
    );
    t.add_options(&["--experimental_async_execution"]);
    let result = t.build_target(&["//x"]);
    assert_eq!(result.get_exit_code().get_numeric_exit_code(), 2);
    // An option error exits before the command's reporter exists: the dispatcher replays the
    // stored ERROR to the client's stderr (replay_early_exit_events).
    let stderr = t.out_err().err_as_latin1();
    assert!(
        stderr.contains(&format!("ERROR: {ASYNC_EXECUTION_ERROR}")),
        "{stderr}"
    );
}

/// A command whose options do not include BuildRequestOptions (`version`) is not affected.
#[test]
fn a_command_without_build_request_options_is_unaffected() {
    let mut t = BuildIntegrationTestCase::new();
    let result = t.dispatch(&["version"]);
    assert_eq!(result.get_exit_code().get_numeric_exit_code(), 0);
    t.assert_does_not_contain_event(ASYNC_EXECUTION_ERROR);
}
