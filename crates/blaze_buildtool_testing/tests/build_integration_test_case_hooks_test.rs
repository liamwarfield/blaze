//! BuildIntegrationTestCase's `createRuntimeWrapper`, its `setupOptions()` override and
//! `assertContainsInfo`, as the remote integration tests use them (DiskCacheIntegrationTest:
//! `cleanAndRestartServer`, `setupOptions` adding `--disk_cache`, `events.assertContainsInfo`).
//!
//! PORT: no Java counterpart (BuildIntegrationTestCase has no test of its own); the names say
//! `blaze_`.

use std::sync::Arc;

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_runtime::command::BlazeCommandResult;
use blaze_runtime::module::BlazeModule;

fn assert_success(result: &BlazeCommandResult) {
    assert!(
        result.is_success(),
        "{:?}",
        result.get_failure_detail().map(|d| &d.message)
    );
}

/// A restart makes a new runtime on the same output base, sets the options up again (an option
/// added before is gone) and builds again.
#[test]
fn blaze_create_runtime_wrapper_makes_a_new_server_on_the_same_output_base() {
    let mut t = BuildIntegrationTestCase::new();
    t.add_options(&["--jobs=4"]);
    t.write(
        "a/BUILD",
        &["genrule(name = 'g', outs = ['g.out'], cmd = 'echo hi > $@')"],
    );
    let result = t.build_target(&["//a:g"]).clone();
    assert_success(&result);
    let options_before_restart = t.get_options().to_vec();
    let runtime_before_restart = t.get_runtime().clone();
    let output_base = t.get_output_base().to_path_buf();

    t.create_runtime_wrapper();

    assert!(!Arc::ptr_eq(&runtime_before_restart, t.get_runtime()));
    assert_eq!(t.get_output_base(), output_base);
    assert!(!t.get_options().iter().any(|o| o == "--jobs=4"));
    assert_eq!(
        t.get_options(),
        &options_before_restart[..options_before_restart.len() - 1]
    );
    t.add_options(&["--jobs=4"]);
    let result = t.build_target(&["//a:g"]).clone();
    assert_success(&result);
}

/// The override runs after the fixture's own options, at once and again after a restart.
#[test]
fn blaze_setup_options_override_runs_after_the_fixtures_options() {
    let mut t = BuildIntegrationTestCase::new();
    let mut expected = t.get_options().to_vec();
    expected.push("--disk_cache=/nonexistent/disk_cache".to_string());
    t.set_setup_options_override(|t| t.add_options(&["--disk_cache=/nonexistent/disk_cache"]));
    assert_eq!(t.get_options(), &expected[..]);
    t.add_options(&["--jobs=4"]);
    t.create_runtime_wrapper();
    assert_eq!(t.get_options(), &expected[..]);
}

/// INFO events are found by their text; an event of another kind is not.
#[test]
fn blaze_assert_contains_info_finds_only_info_events() {
    let mut t = BuildIntegrationTestCase::new();
    t.add_options(&["--jobs=4"]);
    t.write(
        "a/BUILD",
        &[
            "print('printed from a BUILD file')",
            "genrule(name = 'g', outs = ['g.out'], cmd = 'echo hi > $@')",
        ],
    );
    let result = t.build_target(&["//a:g"]).clone();
    assert_success(&result);
    // The spawn summary ("N processes: ..."), an INFO event of BuildSummaryStatsModule
    // (BuildSummaryStatsModule.java:239); "Analyzed target ..." is the UI's, not an event.
    t.assert_contains_info("processes:");
    // `print` is a DEBUG event.
    t.assert_contains_event("printed from a BUILD file");
    let not_info = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        t.assert_contains_info("printed from a BUILD file");
    }));
    let message = not_info.expect_err("a DEBUG event is not an INFO event");
    let message = message
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_default();
    assert!(
        message.starts_with("Event 'printed from a BUILD file' not found"),
        "{message}"
    );
}

/// The test's startup options reach the runtime's startup options, and a restart keeps them.
#[test]
fn blaze_startup_options_reach_the_runtime_and_survive_a_restart() {
    let mut t = BuildIntegrationTestCase::new_with_modules_and_startup_options(
        Vec::new(),
        &["--max_idle_secs=17"],
    );
    let explicit = |t: &BuildIntegrationTestCase| -> Vec<String> {
        t.get_runtime()
            .get_startup_options_provider()
            .as_list_of_explicit_options()
            .iter()
            .map(|o| o.get_canonical_form())
            .collect()
    };
    assert!(
        explicit(&t).contains(&"--max_idle_secs=17".to_string()),
        "{:?}",
        explicit(&t)
    );
    t.create_runtime_wrapper();
    assert!(
        explicit(&t).contains(&"--max_idle_secs=17".to_string()),
        "{:?}",
        explicit(&t)
    );
}

/// A test's module takes the place of Bazel's module of the same name: the runtime has it once,
/// the test's own instance, after the fixture's modules, and keeps it across a restart (Java's
/// RemoteModuleIntegrationTest adds the same `remoteModule` field to every runtime).
#[test]
fn blaze_a_test_module_replaces_bazels_module_of_that_name() {
    let remote: Arc<dyn BlazeModule> = Arc::new(blaze_runtime::bazel_modules::RemoteModule::new());
    let mut t = BuildIntegrationTestCase::new_with_modules(vec![remote.clone()]);
    let check = |t: &BuildIntegrationTestCase| {
        let modules = t.get_runtime().get_blaze_modules();
        let remotes: Vec<usize> = modules
            .iter()
            .enumerate()
            .filter(|(_, m)| m.name() == "RemoteModule")
            .map(|(i, _)| i)
            .collect();
        assert_eq!(remotes.len(), 1, "{remotes:?}");
        let i = remotes[0];
        assert!(std::ptr::eq(
            Arc::as_ptr(&modules[i]) as *const (),
            Arc::as_ptr(&remote) as *const ()
        ));
        let build_info = modules
            .iter()
            .position(|m| m.name() == "BuildInfoModule")
            .expect("BuildInfoModule");
        assert!(build_info < i, "{build_info} {i}");
    };
    check(&t);
    t.create_runtime_wrapper();
    check(&t);
}
