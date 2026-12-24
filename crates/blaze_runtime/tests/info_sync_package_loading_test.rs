//! `blaze info`'s configuration supplier syncs package loading through the command's own flag
//! (InfoCommand.java:181, `ensureSyncPackageLoading` at :281-285), so an item that needs the sync
//! afterwards (`build-language`, BuildLanguageInfoItem.java:66) finds it done, and a second
//! `syncPackageLoading` in the same command fails its check (CommandEnvironment.java:856-859).
//!
//! The command gets the fixture's options (`--override_repository=bazel_tools=embedded_tools` and
//! the fixture's `--repository_cache`). Without them, in this fixture, the supplier's configuration
//! does not load: the exec transition's reference into `@bazel_tools` fails.

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_runtime::command_environment::CommandEnvironment;
use blaze_runtime::commands::info::BuildConfigurationSupplier;
use blaze_runtime::info_item::ConfigurationSupplier;
use blaze_runtime::testing::new_command;

/// An `info` command environment with the fixture's options.
fn new_info_command(t: &BuildIntegrationTestCase) -> CommandEnvironment {
    let options: Vec<&str> = t.get_options().iter().map(String::as_str).collect();
    new_command(t.get_runtime(), "info", &options)
}

#[test]
fn blaze_only_configuration_supplier_marks_package_loading_synced() {
    let t = BuildIntegrationTestCase::new();
    let env = new_info_command(&t);
    let options = env.get_options().clone();
    let mut supplier = BuildConfigurationSupplier::new(&env, &options);
    assert!(!env.has_synced_package_loading());
    supplier.get().expect("the configuration");
    assert!(env.has_synced_package_loading());
}

#[test]
#[should_panic(expected = "IllegalStateException: We should never call this method more than once")]
fn blaze_only_sync_after_configuration_supplier_is_a_second_sync() {
    let t = BuildIntegrationTestCase::new();
    let mut env = new_info_command(&t);
    let options = env.get_options().clone();
    let mut supplier = BuildConfigurationSupplier::new(&env, &options);
    supplier.get().expect("the configuration");
    let _ = env.sync_package_loading(&options);
}
