//! One `ActionOutputDirectoryHelper` per command (CommandEnvironment.java:1055-1062): the
//! remote module's action input prefetcher (RemoteModule.java:349) and the action executor
//! (ExecutionTool.java:948, SkyframeActionExecutor.java:359) get the same helper.
//!
//! PORT: no JUnit test at the pin covers the sharing. The remote module takes
//! `env.get_output_directory_helper()`; the execution tool takes the helper from the
//! environment's holder. The first test sees both give one helper by pointer; the second that
//! the executor's output directories went through the environment's helper. The second runs
//! without a remote cache: with one, the output service is `RemoteOutputService`, whose action
//! file system (RemoteOutputService.java:86) makes the executor create output directories with
//! `createActionFsOutputDirectories` (SkyframeActionExecutor.java:1155), which records no
//! directory in the helper when the first attempt succeeds (ActionOutputDirectoryHelper.java:79).

use std::sync::Arc;

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_exec::actions::action_output_directory_helper::ActionOutputDirectoryHelper;
use blaze_runtime::bazel_modules::{
    BlockWaitingModule, BuildSummaryStatsModule, CredentialModule, RemoteModule,
};
use blaze_runtime::module::BlazeModule;
use parking_lot::Mutex;

fn modules() -> Vec<Arc<dyn BlazeModule>> {
    vec![
        Arc::new(CredentialModule),
        Arc::new(RemoteModule::new()),
        Arc::new(BuildSummaryStatsModule),
        Arc::new(BlockWaitingModule::default()),
    ]
}

/// Records the helper `env.get_output_directory_helper()` gives in each command's
/// `beforeCommand`, after checking that the execution tool's holder gives the same object.
fn capture_helper(
    t: &mut BuildIntegrationTestCase,
) -> Arc<Mutex<Option<Arc<ActionOutputDirectoryHelper>>>> {
    let seen: Arc<Mutex<Option<Arc<ActionOutputDirectoryHelper>>>> = Arc::new(Mutex::new(None));
    let seen_in_hook = seen.clone();
    t.on_before_command(move |env| {
        // What RemoteModule.createActionInputFetcher asks for ...
        let remote_side = env.get_output_directory_helper();
        // ... and what ExecutionTool.createBuilder asks for.
        let executor_side = env.output_directory_helper_holder().get();
        assert!(
            Arc::ptr_eq(&remote_side, &executor_side),
            "two helpers in one command"
        );
        *seen_in_hook.lock() = Some(remote_side);
    });
    seen
}

fn build_genrule(t: &mut BuildIntegrationTestCase) {
    t.write(
        "pkg/BUILD",
        &["genrule(name = 'g', outs = ['g.out'], cmd = 'echo hi > $@')"],
    );
    let result = t.build_target(&["//pkg:g"]);
    assert!(
        result.is_success(),
        "{:?}",
        result.get_failure_detail().map(|d| &d.message)
    );
}

/// With `--disk_cache` (so that the remote module makes its prefetcher), one build of a
/// genrule: the helper the remote side gets and the one the execution tool gets are the same
/// object.
#[test]
fn executor_and_remote_module_share_the_command_output_directory_helper() {
    let mut t = BuildIntegrationTestCase::new_with_modules(modules());
    let disk_cache_dir = t
        .get_workspace()
        .parent()
        .expect("the fixture's root")
        .join("disk_cache");
    let option = format!("--disk_cache={}", disk_cache_dir.display());
    t.set_setup_options_override(move |t| t.add_options(&[&option]));
    let seen = capture_helper(&mut t);

    build_genrule(&mut t);

    assert!(seen.lock().is_some(), "the hook ran for the build command");
}

/// Without a remote cache, one build of a genrule: the genrule's output directory is known to
/// the command's helper after the build, so the executor created it through that helper.
#[test]
fn executor_creates_output_directories_through_the_command_helper() {
    let mut t = BuildIntegrationTestCase::new_with_modules(modules());
    let seen = capture_helper(&mut t);

    build_genrule(&mut t);

    let helper = seen
        .lock()
        .clone()
        .expect("the hook ran for the build command");
    let output = t
        .get_artifacts("//pkg:g")
        .into_iter()
        .find(|a| a.get_path().get_path_string().ends_with("pkg/g.out"))
        .expect("the genrule's output");
    let output_directory = output
        .get_path()
        .get_parent_directory()
        .expect("the output's directory");
    assert!(
        helper.is_known_directory(output_directory.as_fragment()),
        "the executor created {} through another helper",
        output_directory.get_path_string()
    );
}
