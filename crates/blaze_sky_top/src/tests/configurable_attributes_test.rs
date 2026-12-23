//! Port of `src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java`
//! (a `BuildViewTestCase`): integration tests for configurable attributes (`select()`).

use std::sync::Arc;

use blaze_actions::actions::artifact::Artifact;
use blaze_analysis::config::config_matching_provider::ConfigMatchingProvider;
use blaze_analysis::config::configured_attribute_mapper::ConfiguredAttributeMapper;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::configured_target_and_data::ConfiguredTargetAndData;
use blaze_analysis::providers::file_provider::FileProvider;
use blaze_analysis::rule::rule_error_consumer::AnalysisRootCauseEvent;
use blaze_cmdline::Label;
use blaze_packages::attribute::AllowedValueSet;
use blaze_packages::attribute::attribute_map::AttributeMap;
use blaze_packages::attribute::computed_default::ComputedDefault;
use blaze_packages::exceptions::NoSuchThingException;
use blaze_packages::rule_class::ToolchainResolutionMode;
use blaze_packages::target::Target;
use blaze_packages::types::DEFAULT_CONDITION_KEY;
use blaze_packages::types::attr_value::AttrValue;
use blaze_packages::types::file_type::FileTypeSet;
use blaze_packages::types::type_::Type;
use blaze_sky_loading::package_manager::NoSuchThingOrInterrupted;
use indexmap::{IndexMap, IndexSet};

use crate::testing::BuildViewTestCase;
use crate::testing::dummy_test_fragment::DUMMY_TEST_FRAGMENT;
use crate::testing::mock_java_python_support::BazelMockJavaSupport;
use crate::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, MockRule, TestRuleClassProvider, attribute,
};

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:53 ConfigurableAttributesTest.writeConfigRules
fn write_config_rules(t: &BuildViewTestCase) {
    t.scratch.file(
        "conditions/BUILD",
        &["config_setting(
    name = 'a',
    values = {'foo': 'a'})
config_setting(
    name = 'b',
    values = {'foo': 'b'})
"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:66 ConfigurableAttributesTest.writeHelloRules
fn write_hello_rules(t: &BuildViewTestCase, include_default_condition: bool) {
    let default_line = if include_default_condition {
        format!("        '{DEFAULT_CONDITION_KEY}': [':defaultdep'],")
    } else {
        String::new()
    };
    t.scratch.file(
        "java/hello/BUILD",
        &[
            "load('@rules_java//java:defs.bzl', 'java_binary', 'java_library')",
            "java_binary(",
            "    name = 'hello',",
            "    srcs = ['hello.java'],",
            "    deps = select({",
            "        '//conditions:a': [':adep'],",
            "        '//conditions:b': [':bdep'],",
            &default_line,
            "    }))",
            "",
            "java_library(",
            "    name = 'adep',",
            "    srcs = ['adep.java'])",
            "java_library(",
            "    name = 'bdep',",
            "    srcs = ['bdep.java'])",
            "java_library(",
            "    name = 'defaultdep',",
            "    srcs = ['defaultdep.java'])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:92 ConfigurableAttributesTest.ADEP_INPUT
const ADEP_INPUT: &str = "bin java/hello/libadep.jar";
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:93 ConfigurableAttributesTest.BDEP_INPUT
const BDEP_INPUT: &str = "bin java/hello/libbdep.jar";
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:94 ConfigurableAttributesTest.CDEP_INPUT
const CDEP_INPUT: &str = "bin java/hello/libcdep.jar";
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:95 ConfigurableAttributesTest.DEFAULTDEP_INPUT
const DEFAULTDEP_INPUT: &str = "bin java/hello/libdefaultdep.jar";

/// `getPrerequisiteArtifacts(target, attributeName)`: the files to build of every prerequisite
/// of the attribute that has a `FileProvider`, each once, in order.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:868 BuildViewTestCase.getPrerequisiteArtifacts
fn get_prerequisite_artifacts(
    t: &mut BuildViewTestCase,
    target: &ConfiguredTarget,
    attribute_name: &str,
) -> Vec<Artifact> {
    let mut result: IndexSet<Artifact> = IndexSet::new();
    for prerequisite in t.get_prerequisites(target, attribute_name) {
        if let Some(provider) = prerequisite.get_provider::<FileProvider>() {
            result.extend(provider.get_files_to_build().to_list().iter().cloned());
        }
    }
    result.into_iter().collect()
}

/// Checks that, given the specified configuration parameters, the input rule *has* the expected
/// attribute values and *doesn't have* the unexpected attribute values.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:101 ConfigurableAttributesTest.checkRule
fn check_rule_attr(
    t: &mut BuildViewTestCase,
    rule_label: &str,
    attribute_name: &str,
    options: &[&str],
    expected: &[&str],
    not_expected: &[&str],
) {
    t.use_configuration(options);
    let binary = t.get_configured_target(rule_label);
    assert!(binary.is_some(), "{rule_label} is null");
    let binary = binary.unwrap();
    let artifacts = get_prerequisite_artifacts(t, &binary, attribute_name);
    let actual_deps = t.artifacts_to_strings(artifacts.iter());
    for expected_input in expected {
        assert!(
            actual_deps.contains(*expected_input),
            "{actual_deps:?} should contain {expected_input}"
        );
    }
    for unexpected_input in not_expected {
        assert!(
            !actual_deps.contains(*unexpected_input),
            "{actual_deps:?} should not contain {unexpected_input}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:116 ConfigurableAttributesTest.checkRule
fn check_rule(
    t: &mut BuildViewTestCase,
    rule_label: &str,
    option: &str,
    expected: &[&str],
    not_expected: &[&str],
) {
    check_rule_options(t, rule_label, &[option], expected, not_expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:121 ConfigurableAttributesTest.checkRule
fn check_rule_options(
    t: &mut BuildViewTestCase,
    rule_label: &str,
    options: &[&str],
    expected: &[&str],
    not_expected: &[&str],
) {
    check_rule_attr(t, rule_label, "deps", options, expected, not_expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:130 ConfigurableAttributesTest.RULE_WITH_OUTPUT_ATTR
fn rule_with_output_attr() -> MockRule {
    MockRule::new(|| {
        MockRule::define(
            "rule_with_output_attr",
            vec![attribute("out", Type::Output, |_| {})],
        )
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:133 ConfigurableAttributesTest.RULE_WITH_COMPUTED_DEFAULT
fn rule_with_computed_default() -> MockRule {
    MockRule::new(|| {
        MockRule::define(
            "rule_with_computed_default",
            vec![
                attribute("string_attr", Type::String, |_| {}),
                attribute("$computed_attr", Type::String, |a| {
                    a.value_computed_default(Arc::new(ComputedDefault::new_native(
                        vec!["string_attr".to_owned()],
                        // Java: the anonymous `new ComputedDefault("string_attr") {...}`, the
                        // first anonymous class of ConfigurableAttributesTest.java (:138).
                        "com.google.devtools.build.lib.analysis.ConfigurableAttributesTest$1",
                        // Java: ConfigurableAttributesTest.java:140 getDefault
                        Arc::new(|rule: &dyn AttributeMap| {
                            // Java string concatenation: a null value prints as "null".
                            let value = match rule.get("string_attr", Type::String) {
                                Some(AttrValue::String(s)) => s,
                                None => "null".to_owned(),
                                Some(other) => {
                                    panic!("ClassCastException: {other:?} is not a String")
                                }
                            };
                            Some(AttrValue::String(format!("{value}2")))
                        }),
                    )));
                }),
            ],
        )
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:145 ConfigurableAttributesTest.RULE_WITH_BOOLEAN_ATTR
fn rule_with_boolean_attr() -> MockRule {
    MockRule::new(|| {
        MockRule::define(
            "rule_with_boolean_attr",
            vec![attribute("boolean_attr", Type::Boolean, |_| {})],
        )
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:148 ConfigurableAttributesTest.RULE_WITH_ALLOWED_VALUES
fn rule_with_allowed_values() -> MockRule {
    MockRule::new(|| {
        MockRule::define(
            "rule_with_allowed_values",
            vec![attribute("one_two", Type::String, |a| {
                a.allowed_values(Arc::new(AllowedValueSet::new(vec![
                    AttrValue::String("one".to_owned()),
                    AttrValue::String("two".to_owned()),
                ])));
            })],
        )
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:154 ConfigurableAttributesTest.RULE_WITH_LABEL_DEFAULT
fn rule_with_label_default() -> MockRule {
    MockRule::new(|| {
        MockRule::define_custom(
            "rule_with_label_default",
            Arc::new(|builder, _env| {
                builder.add(&attribute("dep", Type::Label, |a| {
                    a.value(Some(AttrValue::Label(Label::parse_canonical_unchecked(
                        "//foo:default",
                    ))))
                    .allowed_file_types(FileTypeSet::AnyFile);
                }));
            }),
        )
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:164 ConfigurableAttributesTest.RULE_WITH_NO_PLATFORM
fn rule_with_no_platform() -> MockRule {
    MockRule::new(|| {
        MockRule::define_custom(
            "rule_with_no_platform",
            Arc::new(|builder, _env| {
                builder
                    .add(&attribute("deps", Type::LabelList, |a| {
                        // `allowedFileTypes()` with no types: `FileTypeSet.of()`, NO_FILE.
                        a.allowed_file_types(FileTypeSet::NoFile);
                    }))
                    .toolchain_resolution_mode(ToolchainResolutionMode::Disabled);
            }),
        )
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:173 ConfigurableAttributesTest.RULE_WITH_STRING_LIST_DICT_ATTR
fn rule_with_string_list_dict_attr() -> MockRule {
    MockRule::new(|| {
        MockRule::define(
            "rule_with_string_list_dict_attr",
            vec![attribute(
                "string_list_dict_attr",
                Type::StringListDict,
                |_| {},
            )],
        )
    })
}

/// `createRuleClassProvider()` (the mock rules, the standard test rules and `DummyTestFragment`
/// for `--foo`), then `@Before setupStarlarkJavaBinary()`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:180 ConfigurableAttributesTest.createRuleClassProvider
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:197 ConfigurableAttributesTest.setupStarlarkJavaBinary
fn set_up() -> BuildViewTestCase {
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    builder.add_rule_definition(rule_with_output_attr());
    builder.add_rule_definition(rule_with_computed_default());
    builder.add_rule_definition(rule_with_boolean_attr());
    builder.add_rule_definition(rule_with_allowed_values());
    builder.add_rule_definition(rule_with_label_default());
    builder.add_rule_definition(rule_with_no_platform());
    builder.add_rule_definition(rule_with_string_list_dict_attr());
    TestRuleClassProvider::add_standard_rules(&mut builder);
    // Allow use of --foo as a dummy flag
    builder.add_configuration_fragment(&DUMMY_TEST_FRAGMENT);
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());
    t.set_build_language_options(&["--experimental_google_legacy_api"]);
    t
}

/// `ConfiguredTarget.getConfigConditions()` (empty unless the target is a rule or an alias).
fn get_config_conditions(ct: &ConfiguredTarget) -> Arc<IndexMap<Label, ConfigMatchingProvider>> {
    match ct {
        ConfiguredTarget::Rule(t) => t.get_config_conditions().clone(),
        ConfiguredTarget::Alias(t) => t.get_config_conditions().clone(),
        _ => Arc::new(IndexMap::new()),
    }
}

/// `getMapperFromConfiguredTargetAndTarget(ctad)`: `ctad.getAttributeMapperForTesting()`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1789 BuildViewTestCase.getMapperFromConfiguredTargetAndTarget
fn get_mapper_from_configured_target_and_target(
    ctad: &ConfiguredTargetAndData,
) -> ConfiguredAttributeMapper {
    let Target::Rule(rule) = ctad.get_target() else {
        panic!(
            "ClassCastException: {:?} is not a Rule",
            ctad.get_target_label()
        );
    };
    ConfiguredAttributeMapper::of(
        rule.clone(),
        get_config_conditions(ctad.get_configured_target()),
        ctad.get_configuration().expect("configuration"),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:202 ConfigurableAttributesTest.basicConfigurability
#[test]
fn basic_configurability() {
    let mut t = set_up();
    write_hello_rules(&t, /*include_default_condition=*/ true);
    write_config_rules(&t);
    check_rule(
        &mut t,
        "//java/hello:hello",
        "--foo=a",
        /*expected:*/ &[ADEP_INPUT],
        /*not expected:*/ &[BDEP_INPUT, DEFAULTDEP_INPUT],
    );
    check_rule(
        &mut t,
        "//java/hello:hello",
        "--foo=b",
        /*expected:*/ &[BDEP_INPUT],
        /*not expected:*/ &[ADEP_INPUT, DEFAULTDEP_INPUT],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:218 ConfigurableAttributesTest.configurabilityDefaults
#[test]
fn configurability_defaults() {
    let mut t = set_up();
    write_hello_rules(&t, /*include_default_condition=*/ true);
    write_config_rules(&t);
    check_rule(
        &mut t,
        "//java/hello:hello",
        "--foo=something_random",
        /*expected:*/ &[DEFAULTDEP_INPUT],
        /*not expected:*/ &[ADEP_INPUT, BDEP_INPUT],
    );
    check_rule(
        &mut t,
        "//java/hello:hello",
        "",
        /*expected:*/ &[DEFAULTDEP_INPUT],
        /*not expected:*/ &[ADEP_INPUT, BDEP_INPUT],
    );
}

/// Duplicate label definitions are fine as long as they're in different selection branches.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:235 ConfigurableAttributesTest.depsWithDuplicatesInDifferentBranches
#[test]
fn deps_with_duplicates_in_different_branches() {
    let mut t = set_up();
    write_config_rules(&t);
    let default_line = format!("        '{DEFAULT_CONDITION_KEY}': [':defaultdep'],");
    t.scratch.file(
        "java/hello/BUILD",
        &[
            "load('@rules_java//java:defs.bzl', 'java_binary', 'java_library')",
            "java_binary(",
            "    name = 'hello',",
            "    srcs = ['hello.java'],",
            "    deps = select({",
            "        '//conditions:a': [':adep', ':cdep'],",
            "        '//conditions:b': [':bdep', ':cdep'],",
            &default_line,
            "    }))",
            "",
            "java_library(",
            "    name = 'adep',",
            "    srcs = ['adep.java'])",
            "java_library(",
            "    name = 'bdep',",
            "    srcs = ['bdep.java'])",
            "java_library(",
            "    name = 'cdep',",
            "    srcs = ['cdep.java'])",
        ],
    );
    check_rule(
        &mut t,
        "//java/hello:hello",
        "--foo=a",
        /*expected:*/ &[ADEP_INPUT, CDEP_INPUT],
        /*not expected:*/ &[BDEP_INPUT, DEFAULTDEP_INPUT],
    );
}

/// Duplicate label definitions are *not* fine within the same branch.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:269 ConfigurableAttributesTest.depsWithDuplicatesInSameBranch
#[test]
fn deps_with_duplicates_in_same_branch() {
    let mut t = set_up();
    write_config_rules(&t);
    let default_line = format!("        '{DEFAULT_CONDITION_KEY}': [':defaultdep'],");
    t.scratch.file(
        "java/hello/BUILD",
        &[
            "load('@rules_java//java:defs.bzl', 'java_binary', 'java_library')",
            "java_binary(",
            "    name = 'hello',",
            "    srcs = ['hello.java'],",
            "    deps = select({",
            "        '//conditions:a': [':adep', ':cdep', ':adep'],",
            "        '//conditions:b': [':bdep', ':cdep'],",
            &default_line,
            "    }))",
            "",
            "java_library(",
            "    name = 'adep',",
            "    srcs = ['adep.java'])",
            "java_library(",
            "    name = 'bdep',",
            "    srcs = ['bdep.java'])",
            "java_library(",
            "    name = 'cdep',",
            "    srcs = ['cdep.java'])",
        ],
    );

    t.remove_fail_fast_handler(); // Expect errors.
    t.use_configuration(&["--foo=a"]);
    t.get_configured_target("//java/hello:hello");
    t.assert_contains_event(
        "Label '//java/hello:adep' is duplicated in the 'deps' attribute of rule 'hello'",
    );
}

/// When an attribute includes multiple selects, duplicates are not allowed even across selects.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:306 ConfigurableAttributesTest.duplicatesAcrossMultipleSelects
#[test]
fn duplicates_across_multiple_selects() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file(
        "java/hello/BUILD",
        &["load(\"@rules_java//java:defs.bzl\", \"java_binary\")
java_binary(
    name = 'hello',
    srcs = select({
        '//conditions:a': ['a.java'],
        '//conditions:b': ['b.java'],
        })
        + select({
        '//conditions:a': ['a.java'],
        '//conditions:b': ['c.java'],
    }))
"],
    );

    t.remove_fail_fast_handler(); // Expect errors.
    t.use_configuration(&["--foo=a"]);
    t.get_configured_target("//java/hello:hello");
    t.assert_contains_event(
        "in srcs attribute of java_binary rule //java/hello:hello: Label '//java/hello:a.java' is duplicated",
    );
}

/// Even with multiple selects, duplicates are allowed within a *single* select as long as
/// they're in different branches.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:337 ConfigurableAttributesTest.duplicatesInDifferentBranchesMultipleSelects
#[test]
fn duplicates_in_different_branches_multiple_selects() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file(
        "java/hello/BUILD",
        &["load(\"@rules_java//java:defs.bzl\", \"java_binary\")
java_binary(
    name = 'hello',
    srcs = select({
        '//conditions:a': ['a.java'],
        '//conditions:b': ['a.java'],
        })
        + select({
        '//conditions:a': ['b.java'],
        '//conditions:b': ['b.java'],
    }))
"],
    );

    t.use_configuration(&["--foo=a"]);
    t.get_configured_target("//java/hello:hello");
    t.assert_no_events();
}

/// With multiple selects, a single select still can't duplicate labels within the same branch.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:364 ConfigurableAttributesTest.duplicatesInSameBranchMultipleSelects
#[test]
fn duplicates_in_same_branch_multiple_selects() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file(
        "java/hello/BUILD",
        &["load(\"@rules_java//java:defs.bzl\", \"java_binary\")
java_binary(
    name = 'hello',
    srcs = select({
        '//conditions:a': ['a.java', 'a.java'],
        '//conditions:b': ['b.java'],
        })
        + select({
        '//conditions:a': ['c.java'],
        '//conditions:b': ['d.java'],
    }))
"],
    );

    t.remove_fail_fast_handler(); // Expect errors.
    t.use_configuration(&["--foo=a"]);
    t.get_configured_target("//java/hello:hello");
    t.assert_contains_event(
        "Label '//java/hello:a.java' is duplicated in the 'srcs' attribute of rule 'hello'",
    );
}

/// Attributes of type `BuildType.OUTPUT` are not configurable.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:393 ConfigurableAttributesTest.outputTypeNotConfigurable
#[test]
fn output_type_not_configurable() {
    let mut t = set_up();
    write_config_rules(&t);
    let default_line = format!("        '{DEFAULT_CONDITION_KEY}': 'default.out'}})");
    t.scratch.file(
        "foo/BUILD",
        &[
            "rule_with_output_attr(",
            "    name = 'has_an_out',",
            "    out = select({",
            "        '//conditions:a': 'a.out',",
            &default_line,
            ")",
        ],
    );

    t.remove_fail_fast_handler(); // Expect errors.
    t.get_configured_target("//foo:has_an_out");
    t.assert_contains_event("attribute \"out\" is not configurable");
}

/// Attributes of type `BuildType.OUTPUT_LIST` are not configurable.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:412 ConfigurableAttributesTest.outputListTypeNotConfigurable
#[test]
fn output_list_type_not_configurable() {
    let mut t = set_up();
    write_config_rules(&t);
    let default_line = format!("        '{DEFAULT_CONDITION_KEY}': ['default.out']}})");
    t.scratch.file(
        "foo/BUILD",
        &[
            "genrule(",
            "    name = 'generator',",
            "    srcs = [],",
            "    outs = select({",
            "        '//conditions:a': ['a.out'],",
            &default_line,
            ")",
        ],
    );

    t.remove_fail_fast_handler(); // Expect errors.
    t.get_configured_target("//foo:generator");
    t.assert_contains_event("attribute \"outs\" is not configurable");
}

/// `attributes.get(name, Type.STRING)`.
fn get_string(mapper: &ConfiguredAttributeMapper, name: &str) -> Option<String> {
    match mapper.get(name, Type::String) {
        Some(AttrValue::String(s)) => Some(s),
        None => None,
        Some(other) => panic!("ClassCastException: {other:?} is not a String"),
    }
}

/// Tests that computed defaults faithfully reflect the values of the attributes they depend on.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:432 ConfigurableAttributesTest.computedDefaults
#[test]
fn computed_defaults() {
    let mut t = set_up();
    write_config_rules(&t);
    let default_line = format!("        '{DEFAULT_CONDITION_KEY}': 'default',");
    t.scratch.file(
        "test/BUILD",
        &[
            "rule_with_computed_default(",
            "    name = 'the_rule',",
            "    string_attr = select({",
            "        '//conditions:a': 'a',",
            "        '//conditions:b': 'b',",
            &default_line,
            "    }))",
        ],
    );

    // Configuration a:
    t.use_configuration(&["--foo=a"]);
    let binary = t
        .get_configured_target_and_data("//test:the_rule")
        .expect("//test:the_rule");
    let attributes = get_mapper_from_configured_target_and_target(&binary);
    assert_eq!(
        get_string(&attributes, "$computed_attr").as_deref(),
        Some("a2")
    );

    // configuration b:
    t.use_configuration(&["--foo=b"]);
    let binary = t
        .get_configured_target_and_data("//test:the_rule")
        .expect("//test:the_rule");
    let attributes = get_mapper_from_configured_target_and_target(&binary);
    assert_eq!(
        get_string(&attributes, "$computed_attr").as_deref(),
        Some("b2")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:457 ConfigurableAttributesTest.configKeyTypeChecking_Int
#[test]
fn config_key_type_checking_int() {
    let mut t = set_up();
    t.remove_fail_fast_handler(); // Expect errors.
    t.scratch.file(
        "java/foo/BUILD",
        &["load(\"@rules_java//java:defs.bzl\", \"java_library\")
java_library(
    name = 'int_key',
    srcs = select({123: ['a.java']})
)
"],
    );
    t.assert_target_error(
        "//java/foo:int_key",
        "select: got int for dict key, want a Label or label string",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:473 ConfigurableAttributesTest.configKeyTypeChecking_Bool
#[test]
fn config_key_type_checking_bool() {
    let mut t = set_up();
    t.remove_fail_fast_handler(); // Expect errors.
    t.scratch.file(
        "java/foo/BUILD",
        &["load(\"@rules_java//java:defs.bzl\", \"java_library\")
java_library(
    name = 'bool_key',
    srcs = select({True: ['a.java']})
)
"],
    );
    t.assert_target_error(
        "//java/foo:bool_key",
        "select: got bool for dict key, want a Label or label string",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:489 ConfigurableAttributesTest.configKeyTypeChecking_None
#[test]
fn config_key_type_checking_none() {
    let mut t = set_up();
    t.remove_fail_fast_handler(); // Expect errors.
    t.scratch.file(
        "java/foo/BUILD",
        &["load(\"@rules_java//java:defs.bzl\", \"java_library\")
java_library(
    name = 'none_key',
    srcs = select({None: ['a.java']})
)
"],
    );
    t.assert_target_error(
        "//java/foo:none_key",
        "select: got NoneType for dict key, want a Label or label string",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:505 ConfigurableAttributesTest.selectWithoutConditionsMakesNoSense
#[test]
fn select_without_conditions_makes_no_sense() {
    let mut t = set_up();
    t.remove_fail_fast_handler(); // Expect errors.
    t.scratch.file(
        "foo/BUILD",
        &["genrule(
    name = 'nothing',
    srcs = [],
    outs = ['notmuch'],
    cmd = select({})
)
"],
    );
    t.assert_target_error(
        "//foo:nothing",
        "select({}) with an empty dictionary can never resolve because it includes no conditions to match",
    );
}

/// Tests that config keys must resolve to existent targets.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:527 ConfigurableAttributesTest.missingConfigKey
#[test]
fn missing_config_key() {
    let mut t = set_up();
    t.remove_fail_fast_handler(); // Expect errors.
    // Only create one of two necessary configurability rules:
    t.scratch.file(
        "conditions/BUILD",
        &["config_setting(
    name = 'a',
    values = {'foo': 'a'})
"],
    );
    write_hello_rules(&t, /*include_default_condition=*/ true);
    t.get_configured_target("//java/hello:hello");
    t.assert_contains_event("no such target '//conditions:b'");
}

/// Tests that config keys must resolve to config_setting targets.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:546 ConfigurableAttributesTest.invalidConfigKey
#[test]
fn invalid_config_key() {
    let mut t = set_up();
    t.remove_fail_fast_handler(); // Expect errors.
    t.scratch.file(
        "conditions/BUILD",
        &["config_setting(
    name = 'a',
    values = {'foo': 'a'})
rule_with_output_attr(
    name = 'b',
    out = 'b.out')
"],
    );
    write_hello_rules(&t, /*include_default_condition=*/ true);
    assert!(t.get_configured_target("//java/hello:hello").is_none());
    t.assert_contains_event(
        "//conditions:b is not a valid select() condition for //java/hello:hello",
    );
    t.assert_does_not_contain_event("//conditions:a"); // This one is legitimate..
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:565 ConfigurableAttributesTest.configKeyNonexistentTarget
#[test]
fn config_key_nonexistent_target() {
    let mut t = set_up();
    t.remove_fail_fast_handler(); // Expect errors.
    t.scratch.file(
        "foo/BUILD",
        &["genrule(
    name = 'g',
    outs = ['g.out'],
    cmd = select({':fake': ''})
)
"],
    );
    assert!(t.get_configured_target("//foo:g").is_none());
    t.assert_contains_event("//foo:fake is not a valid select() condition for //foo:g");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:581 ConfigurableAttributesTest.configKeyNonexistentTarget_otherPackage
#[test]
fn config_key_nonexistent_target_other_package() {
    let mut t = set_up();
    t.remove_fail_fast_handler(); // Expect errors.
    t.scratch.file(
        "conditions/BUILD",
        &["config_setting(
    name = 'a',
    values = {'foo': 'a'})
"],
    );
    t.scratch.file("bar/BUILD", &[]);
    t.scratch.file(
        "foo/BUILD",
        &["genrule(
    name = 'g',
    outs = ['g.out'],
    # With an invalid target and a real target, validate skyframe error handling.
    # See http://b/162021059 for details.
    cmd = select({'//bar:fake': '', '//conditions:a': ''})
)
"],
    );
    assert!(t.get_configured_target("//foo:g").is_none());
    t.assert_contains_event("bar/BUILD: no such target '//bar:fake'");
    t.assert_contains_event(
        "foo/BUILD:1:8: errors encountered resolving select() keys for //foo:g",
    );
}

/// Tests config keys with multiple requirements.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:611 ConfigurableAttributesTest.multiConditionConfigKeys
#[test]
fn multi_condition_config_keys() {
    let mut t = set_up();
    write_hello_rules(&t, /*include_default_condition=*/ true);
    t.scratch.file(
        "conditions/BUILD",
        &["config_setting(
    name = 'a',
    values = {
        'foo': 'a',
        'compilation_mode': 'dbg'
    })
config_setting(
    name = 'b',
    values = {'foo': 'b'})
"],
    );
    check_rule(
        &mut t,
        "//java/hello:hello",
        "--foo=a",
        /*expected:*/ &[DEFAULTDEP_INPUT],
        /*not expected:*/ &[ADEP_INPUT, BDEP_INPUT],
    );
    check_rule_options(
        &mut t,
        "//java/hello:hello",
        &["--foo=a", "--compilation_mode=dbg"],
        /*expected:*/ &[ADEP_INPUT],
        /*not expected:*/ &[BDEP_INPUT, DEFAULTDEP_INPUT],
    );
}

/// Tests that changing a config_setting invalidates the rule that uses it.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:642 ConfigurableAttributesTest.configKeyInvalidation
#[test]
fn config_key_invalidation() {
    let mut t = set_up();
    write_hello_rules(&t, /*include_default_condition=*/ true);
    write_config_rules(&t);

    // Iteration 1: --test_args=a should apply //conditions:a.
    t.use_configuration(&["--foo=a"]);
    check_rule(
        &mut t,
        "//java/hello:hello",
        "--foo=a",
        /*expected:*/ &[ADEP_INPUT],
        /*not expected:*/ &[BDEP_INPUT, DEFAULTDEP_INPUT],
    );

    // Rewrite the condition for //conditions:a.
    t.scratch.overwrite_file(
        "conditions/BUILD",
        &["config_setting(
    name = 'a',
    values = {'foo': 'c'})
config_setting(
    name = 'b',
    values = {'foo': 'b'})
"],
    );

    // Iteration 2: same exact analysis should now apply the default condition.
    t.invalidate_packages();
    check_rule(
        &mut t,
        "//java/hello:hello",
        "--foo=a",
        /*expected:*/ &[DEFAULTDEP_INPUT],
        /*not expected:*/ &[ADEP_INPUT, BDEP_INPUT],
    );
}

/// Tests that multiple matches are not allowed for conditions where one is not a specialization
/// of the other.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:680 ConfigurableAttributesTest.multipleMatches
#[test]
fn multiple_matches() {
    let mut t = set_up();
    t.remove_fail_fast_handler(); // Expect errors.
    t.scratch.file(
        "conditions/BUILD",
        &["config_setting(
    name = 'dup1',
    values = {'compilation_mode': 'opt'})
config_setting(
    name = 'dup2',
    values = {'define': 'foo=bar'})
"],
    );
    let default_line = format!("        '{DEFAULT_CONDITION_KEY}': [':default.in'],");
    t.scratch.file(
        "a/BUILD",
        &[
            "genrule(",
            "    name = 'gen',",
            "    cmd = '',",
            "    outs = ['gen.out'],",
            "    srcs = select({",
            "        '//conditions:dup1': ['a.in'],",
            "        '//conditions:dup2': ['b.in'],",
            &default_line,
            "    }))",
        ],
    );
    t.use_configuration(&["-c", "opt", "--define", "foo=bar"]);
    assert!(t.get_configured_target("//a:gen").is_none());
    t.assert_contains_event(
        "Illegal ambiguous match on configurable attribute \"srcs\" in //a:gen:\n\
         //conditions:dup1\n\
         //conditions:dup2\n\
         Multiple matches are not allowed unless one is unambiguously more specialized \
         or they resolve to the same value.",
    );
}

/// Tests that when multiple conditions match and for every matching pair, one is a
/// specialization of the other, the most specialized match is chosen.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:717 ConfigurableAttributesTest.multipleMatchesConditionAndSubcondition
#[test]
fn multiple_matches_condition_and_subcondition() {
    let mut t = set_up();
    t.scratch.file(
        "conditions/BUILD",
        &["config_setting(
    name = 'generic',
    values = {'compilation_mode': 'opt'})
config_setting(
    name = 'precise',
    values = {'compilation_mode': 'opt', 'define': 'foo=bar'})
config_setting(
    name = 'most_precise',
    values = {'compilation_mode': 'opt', 'define': 'foo=bar', 'foo': 'baz'})
"],
    );
    t.scratch.file(
        "java/a/BUILD",
        &[
            "load(\"@rules_java//java:defs.bzl\", \"java_binary\", \"java_library\")
java_binary(
    name = 'binary',
    srcs = ['binary.java'],
    deps = select({
        '//conditions:generic': [':generic'],
        '//conditions:precise': [':precise'],
        '//conditions:most_precise': [':most_precise'],
    }))
java_library(
    name = 'generic',
    srcs = ['generic.java'])
java_library(
    name = 'precise',
    srcs = ['precise.java'])
java_library(
    name = 'most_precise',
    srcs = ['most_precise.java'])
",
        ],
    );
    check_rule_options(
        &mut t,
        "//java/a:binary",
        &["-c", "opt", "--define", "foo=bar", "--foo", "baz"],
        /*expected:*/ &["bin java/a/libmost_precise.jar"],
        /*not expected:*/ &["bin java/a/libgeneric.jar", "bin java/a/libprecise.jar"],
    );
}

/// Tests that multiple matches are allowed for conditions where the value is the same.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:763 ConfigurableAttributesTest.multipleMatchesSameValue
#[test]
fn multiple_matches_same_value() {
    let mut t = set_up();
    t.remove_fail_fast_handler(); // Expect errors.
    t.scratch.file(
        "conditions/BUILD",
        &["config_setting(
    name = 'dup1',
    values = {'compilation_mode': 'opt'})
config_setting(
    name = 'dup2',
    values = {'define': 'foo=bar'})
"],
    );
    let default_line = format!("        '{DEFAULT_CONDITION_KEY}': [':default.in'],");
    t.scratch.file(
        "a/BUILD",
        &[
            "genrule(",
            "    name = 'gen',",
            "    cmd = '',",
            "    outs = ['gen.out'],",
            "    srcs = select({",
            "        '//conditions:dup1': ['a.in'],",
            "        '//conditions:dup2': ['a.in'],",
            &default_line,
            "    }))",
        ],
    );
    check_rule_attr(
        &mut t,
        "//a:gen",
        "srcs",
        &["-c", "opt", "--define", "foo=bar"],
        /*expected:*/ &["src a/a.in"],
        /*not expected:*/ &["src a/default.in"],
    );
}

/// Tests that when multiple conditions match but one condition is more specialized than the
/// others, it is chosen and there is no error.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:799 ConfigurableAttributesTest.multipleMatchesUnambiguous
#[test]
fn multiple_matches_unambiguous() {
    let mut t = set_up();
    t.scratch.file(
        "conditions/BUILD",
        &["config_setting(
    name = 'a',
    values = {'define': 'a=1'})
config_setting(
    name = 'b',
    values = {'compilation_mode': 'opt'})
config_setting(
    name = 'c',
    values = {'foo': 'baz'})
config_setting(
    name = 'b_a_c',  # Named to come alphabetically after a and b but before c.
    values = {'define': 'a=1', 'foo': 'baz', 'compilation_mode': 'opt'})
"],
    );
    t.scratch.file(
        "java/a/BUILD",
        &[
            "load(\"@rules_java//java:defs.bzl\", \"java_binary\", \"java_library\")
java_binary(
    name = 'binary',
    srcs = ['binary.java'],
    deps = select({
        '//conditions:a': [':a'],
        '//conditions:b': [':b'],
        '//conditions:c': [':c'],
        '//conditions:b_a_c': [':b_a_c'],
    }))
java_library(
    name = 'a',
    srcs = ['a.java'])
java_library(
    name = 'b',
    srcs = ['b.java'])
java_library(
    name = 'c',
    srcs = ['c.java'])
java_library(
    name = 'b_a_c',
    srcs = ['b_a_c.java'])
",
        ],
    );
    check_rule_options(
        &mut t,
        "//java/a:binary",
        &[
            "--define",
            "a=1",
            "--compilation_mode",
            "opt",
            "--foo",
            "baz",
        ],
        /*expected:*/ &["bin java/a/libb_a_c.jar"],
        /*not expected:*/
        &[
            "bin java/a/liba.jar",
            "bin java/a/libb.jar",
            "bin java/a/libc.jar",
        ],
    );
}

/// Tests that specialization checking works as expected when one user-defined flag is aliased.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:852 ConfigurableAttributesTest.multipleMatchesUnambiguous_aliasedFlagValue
#[test]
fn multiple_matches_unambiguous_aliased_flag_value() {
    let mut t = set_up();
    t.scratch.file(
        "conditions/rules.bzl",
        &[
            "def _build_setting_impl(ctx):",
            "  return []",
            "string_flag = rule(",
            "  implementation = _build_setting_impl,",
            "  build_setting = config.string(flag=True))",
        ],
    );
    t.scratch.file(
        "conditions/BUILD",
        &[
            "load('//conditions:rules.bzl', 'string_flag')",
            "string_flag(name = 'foo_arg', build_setting_default = 'foo')",
            "string_flag(name = 'bar_arg', build_setting_default = 'bar')",
            "alias(",
            "    name = 'foo_alias',",
            "    actual = ':foo_arg')",
            "config_setting(",
            "    name = 'a',",
            "    flag_values = {':foo_arg': 'foo'})",
            "config_setting(",
            "    name = 'b',",
            "    flag_values = {':foo_alias': 'foo', ':bar_arg': 'bar'})",
        ],
    );
    t.scratch.file(
        "a/BUILD",
        &[
            "genrule(",
            "    name = 'gen',",
            "    cmd = '',",
            "    outs = ['gen.out'],",
            "    srcs = select({",
            "        '//conditions:a': ['a.in'],",
            "        '//conditions:b': ['b.in'],",
            "    }))",
        ],
    );
    check_rule_attr(
        &mut t,
        "//a:gen",
        "srcs",
        &[],
        /*expected:*/ &["src a/b.in"],
        /*not expected:*/ &["src a/a.in"],
    );
}

/// Tests that specialization checking works as expected when one constraint is aliased.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:894 ConfigurableAttributesTest.multipleMatchesUnambiguous_aliasedConstraintValue
#[test]
fn multiple_matches_unambiguous_aliased_constraint_value() {
    let mut t = set_up();
    t.scratch.file(
        "conditions/BUILD",
        &[
            "constraint_setting(name = 'foo_con')",
            "constraint_setting(name = 'bar_con')",
            "constraint_value(name = 'foo', constraint_setting = 'foo_con')",
            "constraint_value(name = 'bar', constraint_setting = 'bar_con')",
            "alias(",
            "    name = 'foo_alias',",
            "    actual = ':foo')",
            "platform(",
            "    name = 'specialized_platform',",
            "    constraint_values = [':foo', ':bar'],",
            ")",
            "config_setting(",
            "    name = 'a',",
            "    constraint_values = [':foo'])",
            "config_setting(",
            "    name = 'b',",
            "    constraint_values = [':foo_alias', ':bar'])",
        ],
    );
    t.scratch.file(
        "a/BUILD",
        &[
            "genrule(",
            "    name = 'gen',",
            "    cmd = '',",
            "    outs = ['gen.out'],",
            "    srcs = select({",
            "        '//conditions:a': ['a.in'],",
            "        '//conditions:b': ['b.in'],",
            "    }))",
        ],
    );
    check_rule_attr(
        &mut t,
        "//a:gen",
        "srcs",
        &["--platforms=//conditions:specialized_platform"],
        /*expected:*/ &["src a/b.in"],
        /*not expected:*/ &["src a/a.in"],
    );
}

/// Tests that a condition matching via a refining `constraint_value` is treated as more specific
/// than a condition matching via the refined `constraint_value`, so that both can appear in the
/// same `select()` without producing an "ambiguous match" error.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:938 ConfigurableAttributesTest.multipleMatchesUnambiguous_refinedConstraintValue
#[test]
fn multiple_matches_unambiguous_refined_constraint_value() {
    let mut t = set_up();
    t.scratch.file(
        "conditions/BUILD",
        &[
            "constraint_setting(name = 'libc')",
            "constraint_value(name = 'glibc', constraint_setting = ':libc')",
            "constraint_setting(",
            "    name = 'glibc_version',",
            "    refines_constraint_value = ':glibc')",
            "constraint_value(name = 'glibc_2_42', constraint_setting = ':glibc_version')",
            "platform(",
            "    name = 'specialized_platform',",
            "    constraint_values = [':glibc', ':glibc_2_42'],",
            ")",
            "config_setting(",
            "    name = 'refined',",
            "    constraint_values = [':glibc'])",
            "config_setting(",
            "    name = 'refining',",
            "    constraint_values = [':glibc_2_42'])",
        ],
    );
    t.scratch.file(
        "a/BUILD",
        &[
            "genrule(",
            "    name = 'gen',",
            "    cmd = '',",
            "    outs = ['gen.out'],",
            "    srcs = select({",
            "        '//conditions:refined': ['refined.in'],",
            "        '//conditions:refining': ['refining.in'],",
            "    }))",
        ],
    );
    check_rule_attr(
        &mut t,
        "//a:gen",
        "srcs",
        &["--platforms=//conditions:specialized_platform"],
        /*expected:*/ &["src a/refining.in"],
        /*not expected:*/ &["src a/refined.in"],
    );
}

/// Tests that default conditions are only required when no main condition matches.
// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:977 ConfigurableAttributesTest.noDefaultCondition
#[test]
fn no_default_condition() {
    let mut t = set_up();
    write_hello_rules(&t, /*include_default_condition=*/ false);
    write_config_rules(&t);

    // An explicit configuration matches: all is well.
    check_rule(
        &mut t,
        "//java/hello:hello",
        "--foo=a",
        /*expected:*/ &[ADEP_INPUT],
        /*not expected:*/ &[BDEP_INPUT, DEFAULTDEP_INPUT],
    );

    // Nothing matches: expect an error.
    t.remove_fail_fast_handler();
    t.use_configuration(&[""]);
    assert!(t.get_configured_target("//java/hello:hello").is_none());
    t.assert_contains_event(
        "configurable attribute \"deps\" in //java/hello:hello doesn't match this configuration",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:997 ConfigurableAttributesTest.noMatchCustomErrorMessage
#[test]
fn no_match_custom_error_message() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file(
        "java/hello/BUILD",
        &["load(\"@rules_java//java:defs.bzl\", \"java_binary\")
java_binary(
    name = 'hello_default_no_match_error',
    srcs = select({
        '//conditions:a': ['not_chosen.java'],
    }))
java_binary(
    name = 'hello_custom_no_match_error',
    srcs = select({
        '//conditions:a': ['not_chosen.java'],
    },
    no_match_error = 'You always have to choose condition a!'
))
"],
    );

    t.remove_fail_fast_handler();
    // AnalysisFailureRecorder registered here: the harness's event bus records every posted
    // event, so it starts empty at this point.
    t.event_bus.clear();
    t.use_configuration(&[""]);

    assert!(
        t.get_configured_target("//java/hello:hello_default_no_match_error")
            .is_none()
    );
    t.assert_contains_event(
        "configurable attribute \"srcs\" in //java/hello:hello_default_no_match_error doesn't \
         match this configuration. Would a default condition help?\n\
         \n\
         Conditions checked:",
    );
    // Verify a Root Cause is reported when a target cannot be configured due to no matching config.
    let causes = t.event_bus.get::<AnalysisRootCauseEvent>();
    assert_eq!(causes.len(), 1, "{causes:?}");
    assert_eq!(
        causes[0].label,
        Label::parse_canonical("//java/hello:hello_default_no_match_error").unwrap()
    );

    // A new AnalysisFailureRecorder.
    t.event_bus.clear();
    t.event_collector.clear();

    assert!(
        t.get_configured_target("//java/hello:hello_custom_no_match_error")
            .is_none()
    );
    t.assert_contains_event(
        "configurable attribute \"srcs\" in //java/hello:hello_custom_no_match_error doesn't match \
         this configuration: You always have to choose condition a!",
    );
    // Verify a Root Cause is reported when a target cannot be configured due to no matching config.
    let causes = t.event_bus.get::<AnalysisRootCauseEvent>();
    assert_eq!(causes.len(), 1, "{causes:?}");
    assert_eq!(
        causes[0].label,
        Label::parse_canonical("//java/hello:hello_custom_no_match_error").unwrap()
    );
}

/// The `java/foo/rule.bzl` of the concatenation tests: a rule with a `label_keyed_string_dict`
/// `deps` attribute and an empty implementation.
const MYRULE_BZL: &str = "def _rule_impl(ctx):
    return []
myrule = rule(
    implementation = _rule_impl,
    attrs = {
        'deps': attr.label_keyed_string_dict()
    },
)
";

/// `assertThrows(NoSuchTargetException.class, () -> getTarget(label))`.
fn assert_get_target_throws_no_such_target(t: &mut BuildViewTestCase, label: &str) {
    match t.get_target(label) {
        Err(NoSuchThingOrInterrupted::NoSuchThing(NoSuchThingException::Target(_))) => {}
        Err(other) => panic!("expected NoSuchTargetException, got {other:?}"),
        Ok(_) => panic!("expected NoSuchTargetException, got a target"),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1051 ConfigurableAttributesTest.nativeTypeConcatenatedWithSelect
#[test]
fn native_type_concatenated_with_select() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file("java/foo/rule.bzl", &[MYRULE_BZL]);
    t.scratch.file(
        "java/foo/BUILD",
        &[
            "load(\"@rules_java//java:defs.bzl\", \"java_binary\", \"java_library\")
load(':rule.bzl', 'myrule')
myrule(
    name = 'mytarget',
    deps = {':always': 'always'} | select({
        '//conditions:a': {':a': 'a'},
        '//conditions:b': {':b': 'b'},
    })
)
java_binary(
    name = 'binary',
    srcs = ['binary.java'],
    deps = [':always'] + select({
        '//conditions:a': [':a'],
        '//conditions:b': [':b'],
    })
)
java_library(
    name = 'always',
    srcs = ['always.java'])
java_library(
    name = 'a',
    srcs = ['a.java'])
java_library(
    name = 'b',
    srcs = ['b.java'])
",
        ],
    );

    check_rule(
        &mut t,
        "//java/foo:binary",
        "--foo=b",
        /*expected:*/ &["bin java/foo/libalways.jar", "bin java/foo/libb.jar"],
        /*not expected:*/ &["bin java/foo/liba.jar"],
    );

    check_rule(
        &mut t,
        "//java/foo:mytarget",
        "--foo=b",
        /*expected:*/ &["bin java/foo/libalways.jar", "bin java/foo/libb.jar"],
        /*not expected:*/ &["bin java/foo/liba.jar"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1110 ConfigurableAttributesTest.selectConcatenatedWithNativeType
#[test]
fn select_concatenated_with_native_type() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file("java/foo/rule.bzl", &[MYRULE_BZL]);
    t.scratch.file(
        "java/foo/BUILD",
        &[
            "load(\"@rules_java//java:defs.bzl\", \"java_binary\", \"java_library\")
load(':rule.bzl', 'myrule')
myrule(
    name = 'mytarget',
    deps = select({
        '//conditions:a': {':a': 'a'},
        '//conditions:b': {':b': 'b'},
    }) | {':always': 'always'}
)
java_binary(
    name = 'binary',
    srcs = ['binary.java'],
    deps = select({
        '//conditions:a': [':a'],
        '//conditions:b': [':b'],
    }) + [':always'])
java_library(
    name = 'always',
    srcs = ['always.java'])
java_library(
    name = 'a',
    srcs = ['a.java'])
java_library(
    name = 'b',
    srcs = ['b.java'])
",
        ],
    );

    check_rule(
        &mut t,
        "//java/foo:binary",
        "--foo=b",
        /*expected:*/ &["bin java/foo/libalways.jar", "bin java/foo/libb.jar"],
        /*not expected:*/ &["bin java/foo/liba.jar"],
    );

    check_rule(
        &mut t,
        "//java/foo:mytarget",
        "--foo=b",
        /*expected:*/ &["bin java/foo/libalways.jar", "bin java/foo/libb.jar"],
        /*not expected:*/ &["bin java/foo/liba.jar"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1168 ConfigurableAttributesTest.selectConcatenatedWithSelect
#[test]
fn select_concatenated_with_select() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file("java/foo/rule.bzl", &[MYRULE_BZL]);
    t.scratch.file(
        "java/foo/BUILD",
        &[
            "load(\"@rules_java//java:defs.bzl\", \"java_binary\", \"java_library\")
load(':rule.bzl', 'myrule')
myrule(
    name = 'mytarget',
    deps = select({
        '//conditions:a': {':a': 'a'},
        '//conditions:b': {':b': 'b'},
    }) | select({
        '//conditions:a': {':a2': 'a2'},
        '//conditions:b': {':b2': 'b2'},
    })
)
java_binary(
    name = 'binary',
    srcs = ['binary.java'],
    deps = select({
        '//conditions:a': [':a'],
        '//conditions:b': [':b'],
    }) + select({
        '//conditions:a': [':a2'],
        '//conditions:b': [':b2'],
    })
)
java_library(
    name = 'a',
    srcs = ['a.java'])
java_library(
    name = 'b',
    srcs = ['b.java'])
java_library(
    name = 'a2',
    srcs = ['a2.java'])
java_library(
    name = 'b2',
    srcs = ['b2.java'])
",
        ],
    );

    check_rule(
        &mut t,
        "//java/foo:binary",
        "--foo=b",
        /*expected:*/ &["bin java/foo/libb.jar", "bin java/foo/libb2.jar"],
        /*not expected:*/ &["bin java/foo/liba.jar", "bin java/foo/liba2.jar"],
    );

    check_rule(
        &mut t,
        "//java/foo:mytarget",
        "--foo=b",
        /*expected:*/ &["bin java/foo/libb.jar", "bin java/foo/libb2.jar"],
        /*not expected:*/ &["bin java/foo/liba.jar", "bin java/foo/liba2.jar"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1236 ConfigurableAttributesTest.dictsWithSameKey
#[test]
fn dicts_with_same_key() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file(
        "java/foo/rule.bzl",
        &["def _rule_impl(ctx):
    outputs = []
    for target, value in ctx.attr.deps.items():
        output = ctx.actions.declare_file(target.label.name + value)
        ctx.actions.write(content = value, output = output)
        outputs.append(output)
    return [DefaultInfo(files=depset(outputs))]
myrule = rule(
    implementation = _rule_impl,
    attrs = {
        'deps': attr.label_keyed_string_dict()
    },
)
"],
    );
    t.scratch.file(
        "java/foo/BUILD",
        &["load(\"@rules_java//java:defs.bzl\", \"java_library\")
load(':rule.bzl', 'myrule')
myrule(
    name = 'mytarget',
    deps = select({
        '//conditions:a': {':a': 'a'},
    }) | select({
        '//conditions:a': {':a': 'a2'},
    })
)
java_library(
    name = 'a',
    srcs = ['a.java']
)
filegroup(
    name = 'group',
    srcs = [':mytarget'],
)
"],
    );

    check_rule_attr(
        &mut t,
        "//java/foo:group",
        "srcs",
        &["--foo=a"],
        /*expected:*/ &["bin java/foo/aa2"],
        /*not expected:*/ &["bin java/foo/aa"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1287 ConfigurableAttributesTest.selectConcatenatedWithNonSupportingType
#[test]
fn select_concatenated_with_non_supporting_type() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file(
        "foo/BUILD",
        &["rule_with_boolean_attr(
    name = 'binary',
    boolean_attr = 0 + select({
        '//conditions:a': 0,
        '//conditions:b': 1,
    }))
"],
    );

    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//foo:binary").is_none());
    t.assert_contains_event("type 'boolean' doesn't support select concatenation");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1306 ConfigurableAttributesTest.concatenationWithDifferentTypes
#[test]
fn concatenation_with_different_types() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file(
        "java/foo/BUILD",
        &["load(\"@rules_java//java:defs.bzl\", \"java_binary\")
java_binary(
    name = 'binary',
    srcs = select({
        '//conditions:a': ['a.java'],
        '//conditions:b': ['b.java'],
    }) + 'always.java'
)
"],
    );

    t.remove_fail_fast_handler();
    assert_get_target_throws_no_such_target(&mut t, "//java/foo:binary");
    t.assert_contains_event("Cannot combine incompatible types");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1327 ConfigurableAttributesTest.selectsWithGlobs
#[test]
fn selects_with_globs() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file("java/foo/globbed/ceecee.java", &[]);
    t.scratch.file(
        "java/foo/BUILD",
        &["load(\"@rules_java//java:defs.bzl\", \"java_binary\")
java_binary(
    name = 'binary',
    srcs = glob(['globbed/*.java']) + select({
        '//conditions:a': ['a.java'],
        '//conditions:b': ['b.java'],
    }))
"],
    );

    t.use_configuration(&["--foo=b"]);
    let binary = t.get_configured_target("//java/foo:binary");
    assert!(binary.is_some(), "//java/foo:binary is null");
    let binary = binary.unwrap();
    let artifacts = get_prerequisite_artifacts(&mut t, &binary, "srcs");
    let sources = t.artifacts_to_strings(artifacts.iter());
    assert!(sources.contains("src java/foo/b.java"), "{sources:?}");
    assert!(
        sources.contains("src java/foo/globbed/ceecee.java"),
        "{sources:?}"
    );
    assert!(!sources.contains("src java/foo/a.java"), "{sources:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1352 ConfigurableAttributesTest.selectsWithGlobsWrongType
#[test]
fn selects_with_globs_wrong_type() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file(
        "foo/BUILD",
        &["genrule(
    name = 'gen',
    srcs = [],
    outs = ['gen.out'],
    cmd = 'echo' + select({
        '//conditions:a': 'a',
        '//conditions:b': 'b',
    }) + glob(['globbed.java'], allow_empty = True))
"],
    );

    t.remove_fail_fast_handler();
    assert_get_target_throws_no_such_target(&mut t, "//foo:binary");
    t.assert_contains_event("Cannot combine incompatible types");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1373 ConfigurableAttributesTest.globsInSelect
#[test]
fn globs_in_select() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file("java/foo/globbed/ceecee.java", &[]);
    t.scratch.file(
        "java/foo/BUILD",
        &["load(\"@rules_java//java:defs.bzl\", \"java_binary\")
java_binary(
    name = 'binary',
    srcs = ['binary.java'] + select({
        '//conditions:a': glob(['globbed/*.java']),
        '//conditions:b': ['b.java'],
    }))
"],
    );

    t.use_configuration(&["--foo=a"]);
    let binary = t.get_configured_target("//java/foo:binary");
    assert!(binary.is_some(), "//java/foo:binary is null");
    let binary = binary.unwrap();
    let artifacts = get_prerequisite_artifacts(&mut t, &binary, "srcs");
    let sources = t.artifacts_to_strings(artifacts.iter());
    assert!(sources.contains("src java/foo/binary.java"), "{sources:?}");
    assert!(
        sources.contains("src java/foo/globbed/ceecee.java"),
        "{sources:?}"
    );
    assert!(!sources.contains("src java/foo/b.java"), "{sources:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1398 ConfigurableAttributesTest.selectAcceptedInAttributeWithAllowedValues
#[test]
fn select_accepted_in_attribute_with_allowed_values() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &["rule_with_allowed_values(
    name = 'rule',
    one_two = select({
        '//conditions:default': 'one',
    }))
"],
    );
    assert!(t.get_configured_target("//foo:rule").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1412 ConfigurableAttributesTest.selectWithNonAllowedValueCausesError
#[test]
fn select_with_non_allowed_value_causes_error() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &["rule_with_allowed_values(
    name = 'rule',
    one_two = select({
        '//conditions:default': 'TOTALLY_ILLEGAL_VALUE',
    }))
"],
    );
    t.remove_fail_fast_handler(); // Expect errors.
    t.get_configured_target("//foo:rule");
    t.assert_contains_event(
        "invalid value in 'one_two' attribute: \
         has to be one of 'one' or 'two' instead of 'TOTALLY_ILLEGAL_VALUE'",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1430 ConfigurableAttributesTest.selectWithMultipleNonAllowedValuesCausesMultipleErrors
#[test]
fn select_with_multiple_non_allowed_values_causes_multiple_errors() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &["rule_with_allowed_values(
    name = 'rule',
    one_two = select({
        '//conditions:a': 'TOTALLY_ILLEGAL_VALUE',
        '//conditions:default': 'DIFFERENT_BUT_STILL_ILLEGAL',
    }))
"],
    );
    t.remove_fail_fast_handler(); // Expect errors.
    t.get_configured_target("//foo:rule");
    t.assert_contains_event(
        "invalid value in 'one_two' attribute: \
         has to be one of 'one' or 'two' instead of 'TOTALLY_ILLEGAL_VALUE'",
    );
    t.assert_contains_event(
        "invalid value in 'one_two' attribute: \
         has to be one of 'one' or 'two' instead of 'DIFFERENT_BUT_STILL_ILLEGAL'",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1452 ConfigurableAttributesTest.selectConcatenationWithAllowedValues
#[test]
fn select_concatenation_with_allowed_values() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &["rule_with_allowed_values(
    name = 'rule',
    one_two = 'on' + select({
        '//conditions:default': 'e',
    }))
"],
    );
    assert!(t.get_configured_target("//foo:rule").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1466 ConfigurableAttributesTest.selectConcatenationWithNonAllowedValues
#[test]
fn select_concatenation_with_non_allowed_values() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &["rule_with_allowed_values(
    name = 'rule',
    one_two = 'on' + select({
        '//conditions:default': 'o',
    }))
"],
    );
    t.remove_fail_fast_handler(); // Expect errors.
    t.get_configured_target("//foo:binary");
    t.assert_contains_event(
        "invalid value in 'one_two' attribute: has to be one of 'one' or 'two' instead of 'ono'",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1484 ConfigurableAttributesTest.computedDefaultAttributesCanReferenceConfigurableAttributes
#[test]
fn computed_default_attributes_can_reference_configurable_attributes() {
    let mut t = set_up();
    t.scratch.file(
        "test/selector_rules.bzl",
        &["def _impl(ctx):
  ctx.actions.write(
      output=ctx.outputs.out_file,
      content=ctx.attr.string_value,
  )
  return []

def _derived_value(string_value):
  return Label(\"//test:%s\" % string_value)

selector_rule = rule(
  attrs = {
      \"string_value\": attr.string(default = \"\"),
      \"out_file\": attr.output(),
      \"_derived\": attr.label(default = _derived_value),
  },
implementation = _impl,
)
"],
    );
    t.scratch.file(
        "test/BUILD",
        &["genrule(name = \"foo\", srcs = [], outs = [\"foo.out\"], cmd = \"\")"],
    );
    t.scratch.file(
        "foo/BUILD",
        &["load('//test:selector_rules.bzl', \"selector_rule\")
selector_rule(
    name = \"rule\",
    out_file = \"rule.out\",
    string_value = select({\"//conditions:default\": \"foo\"}),
)
"],
    );
    t.get_configured_target("//foo:rule");
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1524 ConfigurableAttributesTest.selectableDefaultValueWithTypeDefault
#[test]
fn selectable_default_value_with_type_default() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file(
        "srctest/BUILD",
        &["genrule(
    name = 'gen',
    cmd = '',
    outs = ['gen.out'],
    srcs = select({
        '//conditions:a': None,
    }))
"],
    );

    t.use_configuration(&["--foo=a"]);
    let ctad = t
        .get_configured_target_and_data("//srctest:gen")
        .expect("//srctest:gen");
    let attributes = get_mapper_from_configured_target_and_target(&ctad);
    match attributes.get("srcs", Type::LabelList) {
        Some(AttrValue::LabelList(l)) => assert!(l.is_empty(), "{l:?}"),
        other => panic!("ClassCastException: {other:?} is not a label list"),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1545 ConfigurableAttributesTest.selectableDefaultValueWithRuleDefault
#[test]
fn selectable_default_value_with_rule_default() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file(
        "foo/BUILD",
        &["rule_with_label_default(
    name = 'rule',
    dep = select({
        '//conditions:a': None,
    }))
rule_with_boolean_attr(
    name = 'default',
    boolean_attr = 1)
"],
    );

    t.use_configuration(&["--foo=a"]);
    let ctad = t
        .get_configured_target_and_data("//foo:rule")
        .expect("//foo:rule");
    let attributes = get_mapper_from_configured_target_and_target(&ctad);
    match attributes.get("dep", Type::Label) {
        Some(AttrValue::Label(l)) => {
            assert_eq!(l, Label::parse_canonical("//foo:default").unwrap())
        }
        other => panic!("expected //foo:default, got {other:?}"),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1568 ConfigurableAttributesTest.noneValuesWithMultipleSelectsMixedValues
#[test]
fn none_values_with_multiple_selects_mixed_values() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file(
        "a/BUILD",
        &["genrule(
    name = 'gen',
    srcs = [],
    outs = ['out'],
    cmd = '',
    message = select({
        '//conditions:a': 'defined message 1',
        '//conditions:b': None,
    }) + select({
        '//conditions:a': None,
        '//conditions:b': 'defined message 2',
    }),
)
"],
    );

    t.remove_fail_fast_handler();
    t.use_configuration(&["--define", "mode=a"]);
    assert!(t.get_configured_target("//a:gen").is_none());
    t.assert_contains_event(
        "Cannot combine incompatible types (select of string, select of NoneType)",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1595 ConfigurableAttributesTest.emptySelectCannotBeConcatenated
#[test]
fn empty_select_cannot_be_concatenated() {
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &["genrule(
    name = 'gen',
    srcs = [],
    outs = ['out'],
    cmd = select({}) + ' always include'
)
"],
    );

    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//a:gen").is_none());
    t.assert_contains_event(
        "select({}) with an empty dictionary can never resolve because it includes no conditions \
         to match",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1615 ConfigurableAttributesTest.selectOnConstraints
#[test]
fn select_on_constraints() {
    let mut t = set_up();
    // create some useful constraints and platforms.
    t.scratch.file(
        "conditions/BUILD",
        &["constraint_setting(name = 'fruit')
constraint_value(name = 'apple', constraint_setting = 'fruit')
constraint_value(name = 'banana', constraint_setting = 'fruit')
platform(
    name = 'apple_platform',
    constraint_values = [':apple'],
)
platform(
    name = 'banana_platform',
    constraint_values = [':banana'],
)
config_setting(
    name = 'a',
    constraint_values = [':apple']
)
config_setting(
    name = 'b',
    constraint_values = [':banana']
)
"],
    );
    let default_line = format!("        '{DEFAULT_CONDITION_KEY}': [':defaultdep'],");
    t.scratch.file(
        "check/BUILD",
        &[
            "filegroup(name = 'adep', srcs = ['afile'])",
            "filegroup(name = 'bdep', srcs = ['bfile'])",
            "filegroup(name = 'defaultdep', srcs = ['defaultfile'])",
            "filegroup(name = 'hello',",
            "    srcs = select({",
            "        '//conditions:a': [':adep'],",
            "        '//conditions:b': [':bdep'],",
            &default_line,
            "    }))",
        ],
    );
    check_rule_attr(
        &mut t,
        "//check:hello",
        "srcs",
        &["--experimental_platforms=//conditions:apple_platform"],
        /*expected:*/ &["src check/afile"],
        /*not expected:*/ &["src check/bfile", "src check/defaultfile"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1660 ConfigurableAttributesTest.selectDirectlyOnConstraints
#[test]
fn select_directly_on_constraints() {
    let mut t = set_up();
    // Tests select()ing directly on a constraint_value (with no intermediate config_setting).
    t.scratch.file(
        "conditions/BUILD",
        &["constraint_setting(name = 'fruit')
constraint_value(name = 'apple', constraint_setting = 'fruit')
constraint_value(name = 'banana', constraint_setting = 'fruit')
platform(
    name = 'apple_platform',
    constraint_values = [':apple'],
)
platform(
    name = 'banana_platform',
    constraint_values = [':banana'],
)
"],
    );
    t.scratch.file(
        "check/defs.bzl",
        &["def _impl(ctx):
  pass
simple_rule = rule(
  implementation = _impl,
  attrs = {'srcs': attr.label_list(allow_files = True)}
)
"],
    );
    t.scratch.file(
        "check/BUILD",
        &["load('//check:defs.bzl', 'simple_rule')
filegroup(name = 'adep', srcs = ['afile'])
filegroup(name = 'bdep', srcs = ['bfile'])
simple_rule(name = 'hello',
    srcs = select({
        '//conditions:apple': [':adep'],
        '//conditions:banana': [':bdep'],
    }))
"],
    );
    check_rule_attr(
        &mut t,
        "//check:hello",
        "srcs",
        &["--platforms=//conditions:apple_platform"],
        /*expected:*/ &["src check/afile"],
        /*not expected:*/ &["src check/bfile", "src check/defaultfile"],
    );
    check_rule_attr(
        &mut t,
        "//check:hello",
        "srcs",
        &["--platforms=//conditions:banana_platform"],
        /*expected:*/ &["src check/bfile"],
        /*not expected:*/ &["src check/afile", "src check/defaultfile"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1714 ConfigurableAttributesTest.nonToolchainResolvingTargetsCantSelectDirectlyOnConstraints
#[test]
fn non_toolchain_resolving_targets_cant_select_directly_on_constraints() {
    let mut t = set_up();
    // Tests select()ing directly on a constraint_value (with no intermediate config_setting).
    t.scratch.file(
        "conditions/BUILD",
        &["constraint_setting(name = 'fruit')
constraint_value(name = 'apple', constraint_setting = 'fruit')
platform(
    name = 'apple_platform',
    constraint_values = [':apple'],
)
"],
    );
    t.scratch.file(
        "check/BUILD",
        &["filegroup(name = 'adep', srcs = ['afile'])
rule_with_no_platform(name = 'hello',
    deps = select({
        '//conditions:apple': [':adep'],
    })
)
"],
    );
    t.remove_fail_fast_handler();
    t.use_configuration(&["--platforms=//conditions:apple_platform"]);
    assert!(t.get_configured_target("//check:hello").is_none());
    t.assert_contains_event(
        "//conditions:apple is not a valid select() condition for //check:hello",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1743 ConfigurableAttributesTest.selectOnlyToolchainResolvingTargetsCanSelectDirectlyOnConstraints
#[test]
fn select_only_toolchain_resolving_targets_can_select_directly_on_constraints() {
    let mut t = set_up();
    // Tests select()ing directly on a constraint_value when the rule uses toolchain resolution
    // *only if it has a select()*. As of this test, alias() is the only rule that supports that
    // (see Alias#useToolchainResolution(ToolchainResolutionMode.ENABLED_ONLY_FOR_COMMON_LOGIC).
    t.scratch.file(
        "conditions/BUILD",
        &["constraint_setting(name = 'fruit')
constraint_value(name = 'apple', constraint_setting = 'fruit')
constraint_value(name = 'banana', constraint_setting = 'fruit')
platform(
    name = 'apple_platform',
    constraint_values = [':apple'],
)
"],
    );
    t.scratch.file(
        "check/defs.bzl",
        &["def _impl(ctx):
  pass
simple_rule = rule(
  implementation = _impl,
  attrs = {}
)
"],
    );
    t.scratch.file(
        "check/BUILD",
        &["load('//check:defs.bzl', 'simple_rule')
filegroup(name = 'bdep', srcs = ['bfile'])
simple_rule(name = 'hello')
simple_rule(name = 'tere')
alias(
    name = 'selectable_alias',
    actual = select({
        '//conditions:apple': ':hello',
        '//conditions:banana': ':tere',
    }))
"],
    );
    t.use_configuration(&["--platforms=//conditions:apple_platform"]);
    assert_eq!(
        t.get_configured_target("//check:selectable_alias")
            .expect("//check:selectable_alias")
            .get_actual()
            .get_label()
            .get_canonical_form(),
        "//check:hello"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1792 ConfigurableAttributesTest.multipleMatchErrorWhenAliasResolvesToSameSetting
#[test]
fn multiple_match_error_when_alias_resolves_to_same_setting() {
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &["config_setting(
    name = 'foo',
    define_values = { 'foo': '1' })
alias(
    name = 'alias_to_foo',
    actual = ':foo')
rule_with_boolean_attr(
    name = 'binary',
    boolean_attr = select({
        ':foo': 0,
        'alias_to_foo': 1,
    }))
"],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//a:binary").is_none());
    t.assert_contains_event(
        "configurable attribute \"boolean_attr\" in //a:binary doesn't match this configuration. \
         Would a default condition help?\n\n\
         Conditions checked:\n \
         //a:foo\n \
         //a:alias_to_foo",
    );
}

/// The `a/BUILD` of the visibility tests: a `rule_with_boolean_attr` selecting on `//c:foo`.
const BINARY_SELECTING_ON_C_FOO: &str = "rule_with_boolean_attr(
    name = 'binary',
    boolean_attr = select({
        '//c:foo': 0,
        '//conditions:default': 1
    }))
";

/// The `a/BUILD` of the alias visibility tests: a `rule_with_boolean_attr` selecting on
/// `//c:foo_alias`.
const BINARY_SELECTING_ON_C_FOO_ALIAS: &str = "rule_with_boolean_attr(
    name = 'binary',
    boolean_attr = select({
        '//c:foo_alias': 0,
        '//conditions:default': 1
    }))
";

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1820 ConfigurableAttributesTest.defaultVisibilityConfigSetting_noVisibilityEnforcement
#[test]
fn default_visibility_config_setting_no_visibility_enforcement() {
    let mut t = set_up();
    // Production builds default to private visibility, but BuildViewTestCase defaults to public.
    t.set_package_options(&[
        "--default_visibility=private",
        "--incompatible_enforce_config_setting_visibility=false",
    ]);
    t.scratch.file(
        "c/BUILD",
        &["config_setting(name = 'foo', define_values = { 'foo': '1' })"],
    );
    t.scratch.file("a/BUILD", &[BINARY_SELECTING_ON_C_FOO]);
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//a:binary").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1841 ConfigurableAttributesTest.privateVisibilityConfigSetting_noVisibilityEnforcement
#[test]
fn private_visibility_config_setting_no_visibility_enforcement() {
    let mut t = set_up();
    // Production builds default to private visibility, but BuildViewTestCase defaults to public.
    t.set_package_options(&[
        "--default_visibility=private",
        "--incompatible_enforce_config_setting_visibility=false",
    ]);
    t.scratch.file(
        "c/BUILD",
        &["config_setting(
    name = 'foo',
    define_values = { 'foo': '1' },
    visibility = ['//visibility:private']
)
"],
    );
    t.scratch.file("a/BUILD", &[BINARY_SELECTING_ON_C_FOO]);
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//a:binary").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1870 ConfigurableAttributesTest.publicVisibilityConfigSetting_noVisibilityEnforcement
#[test]
fn public_visibility_config_setting_no_visibility_enforcement() {
    let mut t = set_up();
    // Production builds default to private visibility, but BuildViewTestCase defaults to public.
    t.set_package_options(&[
        "--default_visibility=private",
        "--incompatible_enforce_config_setting_visibility=false",
    ]);
    t.scratch.file(
        "c/BUILD",
        &["config_setting(
    name = 'foo',
    define_values = { 'foo': '1' },
    visibility = ['//visibility:public']
)
"],
    );
    t.scratch.file("a/BUILD", &[BINARY_SELECTING_ON_C_FOO]);
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//a:binary").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1898 ConfigurableAttributesTest.defaultVisibilityConfigSetting_defaultIsPublic
#[test]
fn default_visibility_config_setting_default_is_public() {
    let mut t = set_up();
    // Production builds default to private visibility, but BuildViewTestCase defaults to public.
    t.set_package_options(&[
        "--default_visibility=private",
        "--incompatible_enforce_config_setting_visibility=true",
        "--incompatible_config_setting_private_default_visibility=false",
    ]);
    t.scratch.file(
        "c/BUILD",
        &["config_setting(name = 'foo', define_values = { 'foo': '1' })"],
    );
    t.scratch.file("a/BUILD", &[BINARY_SELECTING_ON_C_FOO]);
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//a:binary").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1920 ConfigurableAttributesTest.privateVisibilityConfigSetting_defaultIsPublic
#[test]
fn private_visibility_config_setting_default_is_public() {
    let mut t = set_up();
    // Production builds default to private visibility, but BuildViewTestCase defaults to public.
    t.set_package_options(&[
        "--default_visibility=private",
        "--incompatible_enforce_config_setting_visibility=true",
        "--incompatible_config_setting_private_default_visibility=false",
    ]);
    t.scratch.file(
        "c/BUILD",
        &["config_setting(
    name = 'foo',
    define_values = { 'foo': '1' },
    visibility = ['//visibility:private']
)
"],
    );
    t.scratch.file("a/BUILD", &[BINARY_SELECTING_ON_C_FOO]);
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//a:binary").is_none());
    t.assert_contains_event("'//c:foo' is not visible from\ntarget '//a:binary'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1950 ConfigurableAttributesTest.publicVisibilityConfigSetting_defaultIsPublic
#[test]
fn public_visibility_config_setting_default_is_public() {
    let mut t = set_up();
    // Production builds default to private visibility, but BuildViewTestCase defaults to public.
    t.set_package_options(&[
        "--default_visibility=private",
        "--incompatible_enforce_config_setting_visibility=true",
        "--incompatible_config_setting_private_default_visibility=false",
    ]);
    t.scratch.file(
        "c/BUILD",
        &["config_setting(
    name = 'foo',
    define_values = { 'foo': '1' },
    visibility = ['//visibility:public']
)
"],
    );
    t.scratch.file("a/BUILD", &[BINARY_SELECTING_ON_C_FOO]);
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//a:binary").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:1980 ConfigurableAttributesTest.defaultPublicVisibility_aliasVisibilityIgnored_aliasVisibilityIsDefault
#[test]
fn default_public_visibility_alias_visibility_ignored_alias_visibility_is_default() {
    let mut t = set_up();
    // Production builds default to private visibility, but BuildViewTestCase defaults to public.
    t.set_package_options(&[
        "--default_visibility=private",
        "--incompatible_enforce_config_setting_visibility=true",
        "--incompatible_config_setting_private_default_visibility=false",
    ]);
    t.scratch.file(
        "c/BUILD",
        &["alias(
    name = 'foo_alias',
    actual = ':foo')
config_setting(
    name = 'foo',
    define_values = { 'foo': '1' },
)
"],
    );
    t.scratch
        .file("a/BUILD", &[BINARY_SELECTING_ON_C_FOO_ALIAS]);
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//a:binary").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:2014 ConfigurableAttributesTest.defaultPublicVisibility_aliasVisibilityIgnored_aliasVisibilityIsExplicit
#[test]
fn default_public_visibility_alias_visibility_ignored_alias_visibility_is_explicit() {
    let mut t = set_up();
    // Production builds default to private visibility, but BuildViewTestCase defaults to public.
    t.set_package_options(&[
        "--default_visibility=private",
        "--incompatible_enforce_config_setting_visibility=true",
        "--incompatible_config_setting_private_default_visibility=false",
    ]);
    t.scratch.file(
        "c/BUILD",
        &["alias(
    name = 'foo_alias',
    actual = ':foo',
    # Current flag combo skips this and directly checks the config_setting's visibility.
    visibility = ['//visibility:private']
)
config_setting(
    name = 'foo',
    define_values = { 'foo': '1' },
)
"],
    );
    t.scratch
        .file("a/BUILD", &[BINARY_SELECTING_ON_C_FOO_ALIAS]);
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//a:binary").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:2051 ConfigurableAttributesTest.defaultPublicVisibility_aliasVisibilityIgnored_configSettingVisibilityIsExplicit
#[test]
fn default_public_visibility_alias_visibility_ignored_config_setting_visibility_is_explicit() {
    let mut t = set_up();
    // Production builds default to private visibility, but BuildViewTestCase defaults to public.
    t.set_package_options(&[
        "--default_visibility=private",
        "--incompatible_enforce_config_setting_visibility=true",
        "--incompatible_config_setting_private_default_visibility=false",
    ]);
    t.scratch.file(
        "c/BUILD",
        &["alias(
    name = 'foo_alias',
    actual = ':foo',
    # Current flag combo skips this and directly checks the config_setting's visibility.
    visibility = ['//visibility:public']
)
config_setting(
    name = 'foo',
    define_values = { 'foo': '1' },
    visibility = ['//visibility:private']
)
"],
    );
    t.scratch
        .file("a/BUILD", &[BINARY_SELECTING_ON_C_FOO_ALIAS]);
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//a:binary").is_none());
    t.assert_contains_event("'//c:foo' is not visible from\ntarget '//a:binary'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:2089 ConfigurableAttributesTest.defaultPublicVisibility_trimmedConfigsDontCrash
#[test]
fn default_public_visibility_trimmed_configs_dont_crash() {
    let mut t = set_up();
    // When enforcing config_setting visibility with
    // --incompatible_config_setting_private_default_visibility=false, the alias
    // ConfiguredTargetAndData clones itself with the ConfiguredTargetAndData of the config_setting
    // it refers to. ConfiguredTargetAndData.fromConfiguredTarget has a safety check that both
    // configs are the same. When the target with a select() is a test and --trim_test_configuration
    // is on, the alias takes the parent's config (with TestOptions) but the config_setting has it
    // stripped. This is a regression test that Blaze doesn't crash expecting those configs to be
    // equal.
    t.set_package_options(&[
        "--incompatible_enforce_config_setting_visibility=true",
        "--incompatible_config_setting_private_default_visibility=false",
    ]);
    t.use_configuration(&["--trim_test_configuration=true"]);
    t.scratch.file(
        "c/defs.bzl",
        &["def _impl(ctx):
    output = ctx.outputs.out
    ctx.actions.write(output = output, content = 'hi', is_executable = True)
    return [DefaultInfo(executable = output)]

fake_test = rule(
    attrs = {
        'msg': attr.string(),
    },
    test = True,
    outputs = {'out': 'foo.out'},
    implementation = _impl,
)
"],
    );
    t.scratch.file(
        "c/BUILD",
        &["load(':defs.bzl', 'fake_test')
alias(
    name = 'foo_alias',
    actual = ':foo',
)
config_setting(
    name = 'foo',
    define_values = { 'foo': '1' },
)
fake_test(
    name = 'foo_test',
    msg = select({
        ':foo_alias': 'hi',
        '//conditions:default': 'there'
    }))
"],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//c:foo_test").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:2144 ConfigurableAttributesTest.defaultVisibilityConfigSetting_defaultIsPrivate
#[test]
fn default_visibility_config_setting_default_is_private() {
    let mut t = set_up();
    // Production builds default to private visibility, but BuildViewTestCase defaults to public.
    t.set_package_options(&[
        "--default_visibility=private",
        "--incompatible_enforce_config_setting_visibility=true",
        "--incompatible_config_setting_private_default_visibility=true",
    ]);
    t.scratch.file(
        "c/BUILD",
        &["config_setting(name = 'foo', define_values = { 'foo': '1' })"],
    );
    t.scratch.file("a/BUILD", &[BINARY_SELECTING_ON_C_FOO]);
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//a:binary").is_none());
    t.assert_contains_event("'//c:foo' is not visible from\ntarget '//a:binary'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:2166 ConfigurableAttributesTest.privateVisibilityConfigSetting_defaultIsPrivate
#[test]
fn private_visibility_config_setting_default_is_private() {
    let mut t = set_up();
    // Production builds default to private visibility, but BuildViewTestCase defaults to public.
    t.set_package_options(&[
        "--default_visibility=private",
        "--incompatible_enforce_config_setting_visibility=true",
        "--incompatible_config_setting_private_default_visibility=true",
    ]);
    t.scratch.file(
        "c/BUILD",
        &["config_setting(
    name = 'foo',
    define_values = { 'foo': '1' },
    visibility = ['//visibility:private']
)
"],
    );
    t.scratch.file("a/BUILD", &[BINARY_SELECTING_ON_C_FOO]);
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//a:binary").is_none());
    t.assert_contains_event("'//c:foo' is not visible from\ntarget '//a:binary'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:2196 ConfigurableAttributesTest.publicVisibilityConfigSetting_defaultIsPrivate
#[test]
fn public_visibility_config_setting_default_is_private() {
    let mut t = set_up();
    // Production builds default to private visibility, but BuildViewTestCase defaults to public.
    t.set_package_options(&[
        "--default_visibility=private",
        "--incompatible_enforce_config_setting_visibility=true",
        "--incompatible_config_setting_private_default_visibility=true",
    ]);
    t.scratch.file(
        "c/BUILD",
        &["config_setting(
    name = 'foo',
    define_values = { 'foo': '1' },
    visibility = ['//visibility:public']
)
"],
    );
    t.scratch.file("a/BUILD", &[BINARY_SELECTING_ON_C_FOO]);
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//a:binary").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:2226 ConfigurableAttributesTest.selectWithLabelKeysInMacro
#[test]
fn select_with_label_keys_in_macro() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file("java/BUILD", &[]);
    let load_statement = BazelMockJavaSupport.get_load_statement_for_rule("java_binary");
    t.scratch.file(
        "java/macros.bzl",
        &[
            &load_statement,
            "def my_java_binary(name, deps = [], **kwargs):
    java_binary(
        name = name,
        deps = select({
            Label('//conditions:a'): [Label('//java/foo:a')],
            '//conditions:b': [Label('//java/foo:b')],
        }) + select({
            '//conditions:a': [Label('//java/foo:a2')],
            Label('//conditions:b'): [Label('//java/foo:b2')],
        }),
        **kwargs,
    )
",
        ],
    );
    t.scratch.file(
        "java/foo/BUILD",
        &["load(\"@rules_java//java:defs.bzl\", \"java_library\")
load('//java:macros.bzl', 'my_java_binary')
my_java_binary(
    name = 'binary',
    srcs = ['binary.java'],
)
java_library(
    name = 'a',
    srcs = ['a.java'])
java_library(
    name = 'b',
    srcs = ['b.java'])
java_library(
    name = 'a2',
    srcs = ['a2.java'])
java_library(
    name = 'b2',
    srcs = ['b2.java'])
"],
    );

    check_rule(
        &mut t,
        "//java/foo:binary",
        "--foo=b",
        /*expected:*/ &["bin java/foo/libb.jar", "bin java/foo/libb2.jar"],
        /*not expected:*/ &["bin java/foo/liba.jar", "bin java/foo/liba2.jar"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:2277 ConfigurableAttributesTest.stringListDictTypeConcatConfigurable
#[test]
fn string_list_dict_type_concat_configurable() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file(
        "foo/BUILD",
        &["rule_with_string_list_dict_attr(
    name = 'rule',
    string_list_dict_attr =  {'a': ['a.out']} | select({
        '//conditions:b': {'b': ['b.out']},
    }))
"],
    );

    t.use_configuration(&["--foo=b"]);
    let ctad = t
        .get_configured_target_and_data("//foo:rule")
        .expect("//foo:rule");
    let attributes = get_mapper_from_configured_target_and_target(&ctad);
    let expected: IndexMap<String, Vec<String>> = [
        ("a".to_owned(), vec!["a.out".to_owned()]),
        ("b".to_owned(), vec!["b.out".to_owned()]),
    ]
    .into_iter()
    .collect();
    match attributes.get("string_list_dict_attr", Type::StringListDict) {
        // `containsExactly` on a map: the same entries, in any order.
        Some(AttrValue::StringListDict(d)) => assert_eq!(d, expected),
        other => panic!("ClassCastException: {other:?} is not a string list dict"),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:2297 ConfigurableAttributesTest.assigningSelectToNonconfigurableAttr_fails_evenIfSelectIsSimplifiableUnconditional
#[test]
fn assigning_select_to_nonconfigurable_attr_fails_even_if_select_is_simplifiable_unconditional() {
    let mut t = set_up();
    write_config_rules(&t);
    t.scratch.file(
        "foo/BUILD",
        &["rule_with_output_attr(
    name = \"foo\",
    out = select({\"//conditions:default\": \"default.out\"}),
)
"],
    );

    t.remove_fail_fast_handler(); // Expect errors.
    t.get_configured_target("//foo");
    t.assert_contains_event("attribute \"out\" is not configurable");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:2315 ConfigurableAttributesTest.incompatibleSimplifyUnconditionalSelectsInRuleAttrs_doesNotAffectConfiguredAttrValue
#[test]
fn incompatible_simplify_unconditional_selects_in_rule_attrs_does_not_affect_configured_attr_value()
{
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &["load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")
cc_binary(
    name = \"foo\",
    srcs = select({\"//conditions:default\": [\"foo.cc\"]}),
    link_extra_lib = select({\"//conditions:default\": None}),
)
"],
    );
    t.set_build_language_options(&[
        "--incompatible_simplify_unconditional_selects_in_rule_attrs=false",
    ]);
    let ctad = t.get_configured_target_and_data("//foo").expect("//foo");
    let attributes_from_unsimplified_selects = get_mapper_from_configured_target_and_target(&ctad);

    let unsimplified_srcs = attributes_from_unsimplified_selects.get("srcs", Type::LabelList);
    match &unsimplified_srcs {
        Some(AttrValue::LabelList(l)) => assert_eq!(
            l,
            &vec![Label::parse_canonical_unchecked("//foo:foo.cc")],
            "containsExactly"
        ),
        other => panic!("ClassCastException: {other:?} is not a label list"),
    }
    let unsimplified_link_extra_lib =
        attributes_from_unsimplified_selects.get("link_extra_lib", Type::Label);
    assert_eq!(
        unsimplified_link_extra_lib.as_ref(),
        attributes_from_unsimplified_selects
            .get_attribute_definition("link_extra_lib")
            .expect("link_extra_lib")
            .get_default_value_unchecked()
    );

    t.set_build_language_options(&[
        "--incompatible_simplify_unconditional_selects_in_rule_attrs=true",
    ]);
    let ctad = t.get_configured_target_and_data("//foo").expect("//foo");
    let attributes_from_simplified_selects = get_mapper_from_configured_target_and_target(&ctad);

    assert_eq!(
        attributes_from_simplified_selects.get("srcs", Type::LabelList),
        unsimplified_srcs
    );
    assert_eq!(
        attributes_from_simplified_selects.get("link_extra_lib", Type::Label),
        unsimplified_link_extra_lib
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:2350 ConfigurableAttributesTest.selectOnTestOptions_notTrimmed
#[test]
fn select_on_test_options_not_trimmed() {
    let mut t = set_up();
    write_hello_rules(&t, /* include_default_condition= */ true);
    t.scratch.file(
        "conditions/BUILD",
        &["config_setting(
    name = 'a',
    values = {
        \"test_timeout\": \"10\",
    },
)
config_setting(
    name = 'b',
    values = {
        \"test_timeout\": \"20\",
    },
)
"],
    );
    check_rule(
        &mut t,
        "//java/hello:hello",
        "--trim_test_configuration=false",
        /*expected:*/ &[DEFAULTDEP_INPUT],
        /*not expected:*/ &[ADEP_INPUT, BDEP_INPUT],
    );
    check_rule_options(
        &mut t,
        "//java/hello:hello",
        &["--trim_test_configuration=false", "--test_timeout=10"],
        /*expected:*/ &[ADEP_INPUT],
        /*not expected:*/ &[BDEP_INPUT, DEFAULTDEP_INPUT],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/ConfigurableAttributesTest.java:2381 ConfigurableAttributesTest.selectOnTestOptions_trimmed
#[test]
fn select_on_test_options_trimmed() {
    let mut t = set_up();
    // When --trime_test_configuration is set, all test options are considered to be unset (not
    // their default value).
    write_hello_rules(&t, /* include_default_condition= */ true);
    t.scratch.file(
        "conditions/BUILD",
        &["config_setting(
    name = 'a',
    values = {
        \"test_timeout\": \"10\",
    },
)
config_setting(
    name = 'b',
    values = {
        \"test_timeout\": \"20\",
    },
)
"],
    );
    check_rule(
        &mut t,
        "//java/hello:hello",
        "--trim_test_configuration=true",
        /*expected:*/ &[DEFAULTDEP_INPUT],
        /*not expected:*/ &[ADEP_INPUT, BDEP_INPUT],
    );
    check_rule_options(
        &mut t,
        "//java/hello:hello",
        &["--trim_test_configuration=true", "--test_timeout=10"],
        /*expected:*/ &[DEFAULTDEP_INPUT],
        /*not expected:*/ &[ADEP_INPUT, BDEP_INPUT],
    );
}
