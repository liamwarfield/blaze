//! Port of
//! `src/test/java/com/google/devtools/build/lib/analysis/config/transitions/NoConfigTransitionTest.java`
//! (a `BuildViewTestCase`).

use std::sync::Arc;

use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_optdefs::fragment::core_options::CoreOptions;
use blaze_packages::attribute::TransitionFactory;

use crate::testing::BuildViewTestCase;
use crate::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, MockRule, TestRuleClassProvider,
};

// Custom rule that self-transitions to NoConfigTransition.
// Java: src/test/java/com/google/devtools/build/lib/analysis/config/transitions/NoConfigTransitionTest.java:32 NoConfigTransitionTest.NO_CONFIG_RULE
fn no_config_rule() -> MockRule {
    MockRule::new(|| {
        MockRule::define_custom(
            "no_config_rule",
            Arc::new(|builder, _env| {
                builder.cfg(TransitionFactory::no_config_transition());
            }),
        )
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/transitions/NoConfigTransitionTest.java:38 NoConfigTransitionTest.createRuleClassProvider
fn set_up() -> BuildViewTestCase {
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    builder.add_rule_definition(no_config_rule());
    TestRuleClassProvider::add_standard_rules(&mut builder);
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());
    t
}

fn configured_target(t: &mut BuildViewTestCase, label: &str) -> ConfiguredTarget {
    t.get_configured_target(label)
        .unwrap_or_else(|| panic!("NullPointerException: no configured target {label}"))
}

/// Truth's `isSameInstanceAs` on two configured targets: the same object.
fn is_same_instance(a: &ConfiguredTarget, b: &ConfiguredTarget) -> bool {
    match (a, b) {
        (ConfiguredTarget::Rule(a), ConfiguredTarget::Rule(b)) => Arc::ptr_eq(a, b),
        (ConfiguredTarget::InputFile(a), ConfiguredTarget::InputFile(b)) => Arc::ptr_eq(a, b),
        (ConfiguredTarget::OutputFile(a), ConfiguredTarget::OutputFile(b)) => Arc::ptr_eq(a, b),
        (ConfiguredTarget::PackageGroup(a), ConfiguredTarget::PackageGroup(b)) => Arc::ptr_eq(a, b),
        (ConfiguredTarget::EnvironmentGroup(a), ConfiguredTarget::EnvironmentGroup(b)) => {
            Arc::ptr_eq(a, b)
        }
        (ConfiguredTarget::Alias(a), ConfiguredTarget::Alias(b)) => Arc::ptr_eq(a, b),
        (ConfiguredTarget::Merged(a), ConfiguredTarget::Merged(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

fn write_allowlist(t: &BuildViewTestCase) {
    t.scratch.overwrite_file(
        "tools/allowlists/function_transition_allowlist/BUILD",
        &[r#"package_group(
    name = "function_transition_allowlist",
    packages = [
        "//...",
    ],
)
"#],
    );
}

/// Both parents' prerequisite `//foo:config_free_target`, which the Java test dereferences.
fn config_free_prerequisites(
    t: &mut BuildViewTestCase,
    parent1: &ConfiguredTarget,
    parent2: &ConfiguredTarget,
) -> (ConfiguredTarget, ConfiguredTarget) {
    let dep1 = t
        .get_direct_prerequisite(parent1, "//foo:config_free_target")
        .expect("NullPointerException: no prerequisite of parent1");
    let dep2 = t
        .get_direct_prerequisite(parent2, "//foo:config_free_target")
        .expect("NullPointerException: no prerequisite of parent2");
    (dep1, dep2)
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/transitions/NoConfigTransitionTest.java:46 NoConfigTransitionTest.preventsConfiguredTargetForking
#[test]
fn prevents_configured_target_forking() {
    let mut t = set_up();
    // Write a custom Starlark rule that arbitrarily transitions its configuration. Have two
    // instances of that rule transition to different configurations and each depend on the same
    // no_config_rule. We expect there to be only one instance of the no_config_rule.
    write_allowlist(&t);
    t.scratch.file(
        "foo/defs.bzl",
        &[r#"# Define the flag to transition on:
FlagInfo = provider(fields = {"value": "The value."})
custom_flag = rule(
    implementation = lambda ctx: FlagInfo(value = ctx.build_setting_value),
    build_setting = config.string(flag = True),
)

# Define the transitioning rule:
my_transition = transition(
    implementation = lambda settings, attr: {"//foo:my_flag": attr.flag_value},
    inputs = [],
    outputs = ["//foo:my_flag"],
)

transition_rule = rule(
    implementation = lambda ctx: [],
    cfg = my_transition,
    attrs = {
        "flag_value": attr.string(),
        "dep": attr.label(),
    },
)
"#],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":defs.bzl", "custom_flag", "transition_rule")

custom_flag(
    name = "my_flag",
    build_setting_default = "default flag value",
)

no_config_rule(name = "config_free_target")

transition_rule(
    name = "parent1",
    dep = ":config_free_target",
    flag_value = "parent1 setting",
)

transition_rule(
    name = "parent2",
    dep = ":config_free_target",
    flag_value = "parent2 different setting",
)
"#],
    );

    let parent1 = configured_target(&mut t, "//foo:parent1");
    let parent2 = configured_target(&mut t, "//foo:parent2");

    assert!(parent1.get_configuration_key() != parent2.get_configuration_key());
    let (dep1, dep2) = config_free_prerequisites(&mut t, &parent1, &parent2);
    assert!(is_same_instance(&dep1, &dep2));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/config/transitions/NoConfigTransitionTest.java:120 NoConfigTransitionTest.preventsConfiguredTargetForkingOnCoreOptions
#[test]
fn prevents_configured_target_forking_on_core_options() {
    let mut t = set_up();
    // Ideally NoConfigTransition would contain empty BuildOptions. In practice it keeps CoreOptions
    // because core Blaze logic reads CoreOptions (see NoConfigTransition for details). Crucially,
    // it contains CoreOptions default values - not the values inherited from the source config.
    // So we still expect config forking to be impossible.
    write_allowlist(&t);
    t.scratch.file(
        "foo/defs.bzl",
        &[r#"def _my_transition_impl(settings, attr):
    return {"//command_line_option:features": [attr.feature]}

my_transition = transition(
    implementation = _my_transition_impl,
    inputs = [],
    outputs = ["//command_line_option:features"],
)

transition_features_rule = rule(
    implementation = lambda ctx: [],
    cfg = my_transition,
    attrs = {
        "feature": attr.string(),
        "dep": attr.label(),
    },
)
"#],
    );
    t.scratch.file(
        "foo/BUILD",
        &[r#"load(":defs.bzl", "transition_features_rule")

no_config_rule(name = "config_free_target")

transition_features_rule(
    name = "parent1",
    dep = ":config_free_target",
    feature = "one",
)

transition_features_rule(
    name = "parent2",
    dep = ":config_free_target",
    feature = "two",
)
"#],
    );

    let parent1 = configured_target(&mut t, "//foo:parent1");
    let parent2 = configured_target(&mut t, "//foo:parent2");

    // Sanity check: ensure the flag we're changing is actually in CoreOptions. If you're moving the
    // flag out of CoreOptions, replace it with another CoreOptions flag.
    // PORT: Java looks the field `defaultFeatures` up by reflection; here the field access is
    // checked when the test compiles.
    let key1 = parent1
        .get_configuration_key()
        .expect("NullPointerException: no configuration key");
    let options = key1.get_options();
    let core_options = options
        .get::<CoreOptions>()
        .expect("NullPointerException: no CoreOptions");
    let _default_features: &Vec<String> = &core_options.default_features;
    assert!(parent1.get_configuration_key() != parent2.get_configuration_key());
    let (dep1, dep2) = config_free_prerequisites(&mut t, &parent1, &parent2);
    assert!(is_same_instance(&dep1, &dep2));
}
