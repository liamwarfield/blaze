//! A rule's `ActionOwner` holds the `BuildConfigurationValue` it was made from (Java's owner holds
//! the configuration itself, `ActionOwner.getBuildConfigurationInfo()`, which
//! TestActionBuilderTest.java:1142 casts back to `BuildConfigurationValue`), and
//! `SYSTEM_ACTION_OWNER` holds an `AutoBuildConfigurationInfo`.
//!
//! PORT: no Java test of its own; it checks the shape TestActionBuilderTest.java:1142 relies on.

use std::sync::Arc;

use blaze_actions::AutoBuildConfigurationInfo;
use blaze_actions::analysis::workspace_status_action::system_action_owner;
use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_sky_top::testing::build_view_test_case::BuildViewTestCase;

#[test]
fn rule_action_owner_holds_its_configuration_value() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "own/BUILD",
        &["genrule(name = 'g', outs = ['g.out'], cmd = 'touch $@')"],
    );
    let ct = t.get_configured_target("//own:g").expect("//own:g");
    let config = t.get_configuration(&ct).expect("a configuration");
    let artifact = t.get_bin_artifact("g.out", &ct);
    let action = t
        .get_generating_action(&artifact)
        .expect("a generating action");
    let held = action
        .get_owner()
        .get_build_configuration_info()
        .as_any()
        .downcast_ref::<BuildConfigurationValue>()
        .expect("the owner holds a BuildConfigurationValue");
    assert!(std::ptr::eq(held, Arc::as_ptr(&config)));
}

#[test]
fn system_action_owner_holds_an_auto_build_configuration_info() {
    let owner = system_action_owner();
    let info = owner.get_build_configuration_info().as_any();
    assert!(info.downcast_ref::<BuildConfigurationValue>().is_none());
    assert!(info.downcast_ref::<AutoBuildConfigurationInfo>().is_some());
}
