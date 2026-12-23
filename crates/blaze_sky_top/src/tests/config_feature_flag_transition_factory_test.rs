//! Port of
//! `src/test/java/com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactoryTest.java`
//! (a `BuildViewTestCase`).

use std::sync::Arc;

use blaze_analysis::config::transitions::{
    ConfigurationTransition, RuleTransitionData, create_rule_transition,
};
use blaze_build_config::build_options::{BuildOptions, StarlarkOptionValue};
use blaze_build_config::feature_flag_value::FeatureFlagValue;
use blaze_build_config::fragment_options_class::{CONFIG_FEATURE_FLAG_OPTIONS, CORE_OPTIONS};
use blaze_cmdline::Label;
use blaze_packages::attribute::TransitionFactory;
use blaze_packages::target::{Rule, Target};
use indexmap::IndexMap;

use crate::testing::BuildViewTestCase;
use crate::testing::feature_flag_setter_rule::FeatureFlagSetterRule;
use crate::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, TestRuleClassProvider,
};

// Java: src/test/java/com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactoryTest.java:42 ConfigFeatureFlagTransitionFactoryTest.getOptionsWithoutFlagFragment
fn get_options_without_flag_fragment() -> BuildOptions {
    BuildOptions::of_args(&[&CORE_OPTIONS], &[])
        .unwrap_or_else(|e| panic!("OptionsParsingException: {}", e.get_message()))
}

// Java: src/test/java/com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactoryTest.java:46 ConfigFeatureFlagTransitionFactoryTest.getOptionsWithFlagFragment
fn get_options_with_flag_fragment(values: &IndexMap<Label, String>) -> BuildOptions {
    FeatureFlagValue::replace_flag_values(
        &BuildOptions::of_args(&[&CORE_OPTIONS, &CONFIG_FEATURE_FLAG_OPTIONS], &[])
            .unwrap_or_else(|e| panic!("OptionsParsingException: {}", e.get_message())),
        values,
    )
}

// Java: src/test/java/com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactoryTest.java:53 ConfigFeatureFlagTransitionFactoryTest.convertToFeatureFlagValues
fn convert_to_feature_flag_values(
    values: &IndexMap<Label, String>,
) -> IndexMap<Label, StarlarkOptionValue> {
    get_options_with_flag_fragment(values)
        .get_starlark_options()
        .clone()
}

// Java: src/test/java/com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactoryTest.java:59 ConfigFeatureFlagTransitionFactoryTest.createRuleClassProvider
fn set_up() -> BuildViewTestCase {
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    builder.add_rule_definition(FeatureFlagSetterRule);
    TestRuleClassProvider::add_standard_rules(&mut builder);
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());
    t
}

fn as_rule(target: Target) -> Arc<Rule> {
    match target {
        Target::Rule(rule) => rule,
        other => panic!("ClassCastException: {other:?} is not a Rule"),
    }
}

fn get_rule(t: &mut BuildViewTestCase, label: &str) -> Arc<Rule> {
    as_rule(
        t.get_target(label)
            .unwrap_or_else(|e| panic!("NoSuchThingException for {label}: {e:?}")),
    )
}

/// `new ConfigFeatureFlagTransitionFactory(attributeName)`.
fn factory(attribute_name: &str) -> TransitionFactory {
    TransitionFactory::ConfigFeatureFlag {
        attribute_name: attribute_name.to_owned(),
    }
}

/// `factory.create(RuleTransitionData.create(rule, null, ""))`.
// PORT: Java passes `null` for the config conditions; the Rust record holds a map, so it gets an
// empty one (the factory does not read them).
fn create(factory: &TransitionFactory, rule: &Arc<Rule>) -> ConfigurationTransition {
    create_rule_transition(
        factory,
        &RuleTransitionData::create(rule.clone(), Arc::new(IndexMap::new()), String::new()),
    )
}

/// `transition.patch(new BuildOptionsView(original, transition.requiresOptionFragments()),
/// eventCollector)`.
// PORT: `isSameInstanceAs` needs the options' identity, which the Rust `patch` (owned options in,
// owned options out) does not keep; `apply_arc` is the path that hands back the given options
// when the transition does nothing, so the tests patch through it and compare the `Arc`s.
fn patch(
    t: &BuildViewTestCase,
    transition: &ConfigurationTransition,
    original: &Arc<BuildOptions>,
) -> Arc<BuildOptions> {
    let mut result = transition
        .apply_arc(original, &*t.event_collector)
        .unwrap_or_else(|_| panic!("InterruptedException"));
    assert_eq!(result.len(), 1, "a patch transition has one result");
    result.swap_remove_index(0).unwrap().1
}

fn flag_map(entries: &[(&str, &str)]) -> IndexMap<Label, String> {
    entries
        .iter()
        .map(|(label, value)| (Label::parse_canonical_unchecked(label), (*value).to_owned()))
        .collect()
}

/// Guava's `EqualsTester`: every item equals every item of its group and no item of another
/// group, and equal items hash alike. Items here are their equality keys.
fn equals_tester(groups: &[Vec<String>]) {
    for (i, group) in groups.iter().enumerate() {
        for a in group {
            for b in group {
                assert_eq!(a, b, "items of group {i} are not equal");
            }
            for (j, other) in groups.iter().enumerate() {
                if i == j {
                    continue;
                }
                for b in other {
                    assert_ne!(a, b, "an item of group {i} equals an item of group {j}");
                }
            }
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactoryTest.java:67 ConfigFeatureFlagTransitionFactoryTest.emptyTransition_returnsOriginalOptionsIfFragmentNotPresent
#[test]
fn empty_transition_returns_original_options_if_fragment_not_present() {
    let mut t = set_up();
    let rule = as_rule(t.scratch_rule(
        "a",
        "empty",
        &["feature_flag_setter(name = 'empty', flag_values = {})"],
    ));
    let transition = create(&factory("flag_values"), &rule);

    let original = Arc::new(get_options_without_flag_fragment());
    let converted = patch(&t, &transition, &original);

    assert!(Arc::ptr_eq(&converted, &original));
    assert!(!original.contains(&CONFIG_FEATURE_FLAG_OPTIONS));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactoryTest.java:83 ConfigFeatureFlagTransitionFactoryTest.populatedTransition_returnsOriginalOptionsIfFragmentNotPresent
#[test]
fn populated_transition_returns_original_options_if_fragment_not_present() {
    let mut t = set_up();
    let rule = as_rule(t.scratch_rule(
        "a",
        "flag_setter_a",
        &[
            "feature_flag_setter(",
            "    name = 'flag_setter_a',",
            "    flag_values = {':flag': 'a'})",
            "config_feature_flag(",
            "    name = 'flag',",
            "    allowed_values = ['a', 'b'],",
            "    default_value = 'a')",
        ],
    ));
    let transition = create(&factory("flag_values"), &rule);

    let original = Arc::new(get_options_without_flag_fragment());
    let converted = patch(&t, &transition, &original);

    assert!(Arc::ptr_eq(&converted, &original));
    assert!(!original.contains(&CONFIG_FEATURE_FLAG_OPTIONS));
}

// Java: src/test/java/com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactoryTest.java:109 ConfigFeatureFlagTransitionFactoryTest.emptyTransition_returnsClearedOptionsIfFragmentPresent
#[test]
fn empty_transition_returns_cleared_options_if_fragment_present() {
    let mut t = set_up();
    let rule = as_rule(t.scratch_rule(
        "a",
        "empty",
        &["feature_flag_setter(name = 'empty', flag_values = {})"],
    ));
    let transition = create(&factory("flag_values"), &rule);
    let original_flag_map = flag_map(&[("//a:flag", "value")]);

    let original = Arc::new(get_options_with_flag_fragment(&original_flag_map));
    let converted = patch(&t, &transition, &original);

    assert!(!Arc::ptr_eq(&converted, &original));
    assert_eq!(
        original.get_starlark_options(),
        &convert_to_feature_flag_values(&original_flag_map)
    );
    assert!(converted.get_starlark_options().is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactoryTest.java:128 ConfigFeatureFlagTransitionFactoryTest.populatedTransition_setsOptionsAndClearsNonPresentOptionsIfFragmentPresent
#[test]
fn populated_transition_sets_options_and_clears_non_present_options_if_fragment_present() {
    let mut t = set_up();
    let rule = as_rule(t.scratch_rule(
        "a",
        "flag_setter_a",
        &[
            "feature_flag_setter(",
            "    name = 'flag_setter_a',",
            "    flag_values = {':flag': 'a'})",
            "config_feature_flag(",
            "    name = 'flag',",
            "    allowed_values = ['a', 'b'],",
            "    default_value = 'a')",
        ],
    ));
    let transition = create(&factory("flag_values"), &rule);
    let original_flag_map = flag_map(&[("//a:old", "value")]);
    let expected_flag_map = flag_map(&[("//a:flag", "a")]);

    let original = Arc::new(get_options_with_flag_fragment(&original_flag_map));
    let converted = patch(&t, &transition, &original);

    assert!(!Arc::ptr_eq(&converted, &original));
    assert_eq!(
        original.get_starlark_options(),
        &convert_to_feature_flag_values(&original_flag_map)
    );
    assert_eq!(
        converted.get_starlark_options(),
        &convert_to_feature_flag_values(&expected_flag_map)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactoryTest.java:160 ConfigFeatureFlagTransitionFactoryTest.transition_equalsTester
#[test]
fn transition_equals_tester() {
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &[r#"filegroup(
    name = "not_a_flagsetter",
    srcs = [],
)

feature_flag_setter(
    name = "empty",
    flag_values = {},
)

feature_flag_setter(
    name = "empty2",
    flag_values = {},
)

feature_flag_setter(
    name = "flag_setter_a",
    flag_values = {":flag": "a"},
)

feature_flag_setter(
    name = "flag_setter_a2",
    flag_values = {":flag": "a"},
)

feature_flag_setter(
    name = "flag_setter_b",
    flag_values = {":flag": "b"},
)

feature_flag_setter(
    name = "flag2_setter",
    flag_values = {":flag2": "a"},
)

feature_flag_setter(
    name = "both_setter",
    flag_values = {
        ":flag": "a",
        ":flag2": "a",
    },
)

config_feature_flag(
    name = "flag",
    allowed_values = [
        "a",
        "b",
    ],
    default_value = "a",
)

config_feature_flag(
    name = "flag2",
    allowed_values = [
        "a",
        "b",
    ],
    default_value = "a",
)
"#],
    );

    let nonflag = get_rule(&mut t, "//a:not_a_flagsetter");
    let empty = get_rule(&mut t, "//a:empty");
    let empty2 = get_rule(&mut t, "//a:empty2");
    let flag_setter_a = get_rule(&mut t, "//a:flag_setter_a");
    let flag_setter_a2 = get_rule(&mut t, "//a:flag_setter_a2");
    let flag_setter_b = get_rule(&mut t, "//a:flag_setter_b");
    let flag2_setter = get_rule(&mut t, "//a:flag2_setter");
    let both_setter = get_rule(&mut t, "//a:both_setter");

    let factory1 = factory("flag_values");
    let factory2 = factory("flag_values");

    // PORT: the transitions' Java `equals`/`hashCode` are `cache_key` here (its doc says so), so
    // the groups compare those keys.
    let key = |f: &TransitionFactory, rule: &Arc<Rule>| create(f, rule).cache_key();
    equals_tester(&[
        vec![
            // transition for non flags target
            key(&factory1, &nonflag),
            ConfigurationTransition::NoTransition.cache_key(),
        ],
        vec![
            // transition with empty map
            key(&factory1, &empty),
            // transition produced by same factory on same rule
            key(&factory1, &empty),
            // transition produced by similar factory on same rule
            key(&factory2, &empty),
            // transition produced by same factory on similar rule
            key(&factory1, &empty2),
            // transition produced by similar factory on similar rule
            key(&factory2, &empty2),
        ],
        vec![
            // transition with flag -> a
            key(&factory1, &flag_setter_a),
            // same map, different rule
            key(&factory1, &flag_setter_a2),
            // same map, different factory
            key(&factory2, &flag_setter_a),
        ],
        vec![
            // transition with flag set to different value
            key(&factory1, &flag_setter_b),
        ],
        vec![
            // transition with different flag set to same value
            key(&factory1, &flag2_setter),
        ],
        vec![
            // transition with more flags set
            key(&factory1, &both_setter),
        ],
    ]);
}

// Java: src/test/java/com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactoryTest.java:275 ConfigFeatureFlagTransitionFactoryTest.factory_equalsTester
#[test]
fn factory_equals_tester() {
    let groups = [
        vec![factory("flag_values"), factory("flag_values")],
        vec![factory("other_flag_values")],
    ];
    for (i, group) in groups.iter().enumerate() {
        for a in group {
            for b in group {
                assert_eq!(a, b, "items of group {i} are not equal");
            }
            for (j, other) in groups.iter().enumerate() {
                if i != j {
                    for b in other {
                        assert_ne!(a, b, "an item of group {i} equals an item of group {j}");
                    }
                }
            }
        }
    }
}
