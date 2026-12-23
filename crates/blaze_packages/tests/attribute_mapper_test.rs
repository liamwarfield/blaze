//! Ports of the attribute mapper tests whose rules load `//test_defs:foo_binary.bzl`
//! (`analysis/select/AggregatingAttributeMapperTest.java`, `RawAttributeMapperTest.java`). The
//! Java tests extend `BuildViewTestCase`; they run here on blaze_sky_top's
//! [`BuildViewTestCase`] (a dev-dependency, as in blaze_repo_rules). The tests of these classes
//! whose rules load `@rules_cc` run in
//! blaze_sky_top/src/tests/attribute_mapper_and_native_existing_rules_cc_test.rs. Assertions
//! unchanged; `containsExactly` without `inOrder` compares sorted values.

use std::sync::Arc;

use blaze_cmdline::Label;
use blaze_packages::attribute::AttributeMap;
use blaze_packages::attribute::aggregating_attribute_mapper::AggregatingAttributeMapper;
use blaze_packages::attribute::raw_attribute_mapper::RawAttributeMapper;
use blaze_packages::target::Rule;
use blaze_packages::types::AttrValue;
use blaze_packages::types::type_::Type;
use blaze_sky_top::testing::BuildViewTestCase;

/// The message of the panic `f` raises (a Java exception ported as `"<Class>: <message>"`).
fn panic_message(f: impl FnOnce()) -> String {
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .expect_err("expected an exception");
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_default()
}

/// Java `scratchRule(packageName, ruleName, lines...)` as a `Rule`.
fn scratch_rule(t: &mut BuildViewTestCase, package: &str, name: &str, lines: &[&str]) -> Arc<Rule> {
    t.scratch_rule(package, name, lines)
        .as_rule()
        .expect("a rule")
        .clone()
}

fn label(s: &str) -> Label {
    Label::parse_canonical_unchecked(s)
}

fn label_list(labels: &[&str]) -> AttrValue {
    AttrValue::LabelList(labels.iter().map(|l| label(l)).collect())
}

/// Values compared by their Debug form.
fn debug<T: std::fmt::Debug>(values: impl IntoIterator<Item = T>) -> Vec<String> {
    values.into_iter().map(|v| format!("{v:?}")).collect()
}

fn sorted(mut values: Vec<String>) -> Vec<String> {
    values.sort();
    values
}

/// `AbstractAttributeMapperTest.getLabelsForAttribute`.
// Java: com/google/devtools/build/lib/analysis/select/AbstractAttributeMapperTest.java:109 (test) AbstractAttributeMapperTest.getLabelsForAttribute
fn get_labels_for_attribute(attribute_map: &dyn AttributeMap, attribute_name: &str) -> Vec<String> {
    let mut labels = Vec::new();
    attribute_map.visit_labels(attribute_name, &mut |label| labels.push(label.to_string()));
    labels
}

const SELECT_SRCS: &[&str] = &[
    "    srcs = select({",
    "        \"//conditions:a\": [\"a.sh\"],",
    "        \"//conditions:b\": [\"b.sh\"],",
    "        \"//conditions:default\": [\"default.sh\"],",
    "    }),",
];

fn foo_binary(body: &[&str]) -> Vec<String> {
    let mut lines = vec![
        "load('//test_defs:foo_binary.bzl', 'foo_binary')".to_owned(),
        "foo_binary(".to_owned(),
        "    name = \"myrule\",".to_owned(),
    ];
    lines.extend(body.iter().map(|l| (*l).to_owned()));
    lines.push(")".to_owned());
    lines
}

fn scratch_foo_binary(t: &mut BuildViewTestCase, package: &str, body: &[&str]) -> Arc<Rule> {
    let lines = foo_binary(body);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    scratch_rule(t, package, "myrule", &lines)
}

// ---- AggregatingAttributeMapperTest

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/AggregatingAttributeMapperTest.java:107 AggregatingAttributeMapperTest.testGetPossibleValuesDirectAttribute
#[test]
fn test_get_possible_values_direct_attribute() {
    let mut t = BuildViewTestCase::new();
    let rule = scratch_foo_binary(&mut t, "a", &["    srcs = [\"a.sh\"],"]);
    assert_eq!(
        debug(
            AggregatingAttributeMapper::of(rule.as_ref()).visit_attribute("srcs", Type::LabelList)
        ),
        debug([Some(label_list(&["//a:a.sh"]))])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/AggregatingAttributeMapperTest.java:128 AggregatingAttributeMapperTest.testGetPossibleValuesConfigurableAttribute
#[test]
fn test_get_possible_values_configurable_attribute() {
    let mut t = BuildViewTestCase::new();
    let rule = scratch_foo_binary(&mut t, "a", SELECT_SRCS);
    assert_eq!(
        sorted(debug(
            AggregatingAttributeMapper::of(rule.as_ref()).visit_attribute("srcs", Type::LabelList)
        )),
        sorted(debug([
            Some(label_list(&["//a:a.sh"])),
            Some(label_list(&["//a:b.sh"])),
            Some(label_list(&["//a:default.sh"])),
        ]))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/AggregatingAttributeMapperTest.java:249 AggregatingAttributeMapperTest.testVisitationConfigurableAttribute
#[test]
fn test_visitation_configurable_attribute() {
    let mut t = BuildViewTestCase::new();
    let rule = scratch_foo_binary(&mut t, "a", SELECT_SRCS);
    assert_eq!(
        sorted(get_labels_for_attribute(
            &AggregatingAttributeMapper::of(rule.as_ref()),
            "srcs"
        )),
        sorted(
            [
                "//a:a.sh",
                "//a:b.sh",
                "//a:default.sh",
                "//conditions:a",
                "//conditions:b"
            ]
            .iter()
            .map(|s| (*s).to_owned())
            .collect()
        )
    );
}

// ---- RawAttributeMapperTest

/// `RawAttributeMapperTest.writeSampleRule`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/select/RawAttributeMapperTest.java:41 (test) RawAttributeMapperTest.writeSampleRule
fn write_sample_rule(t: &mut BuildViewTestCase) -> Arc<Rule> {
    let mut body: Vec<&str> = SELECT_SRCS.to_vec();
    body.extend([
        "    data = [",
        "        \":data_a\",",
        "        \":data_b\",",
        "    ],",
    ]);
    scratch_foo_binary(t, "x", &body)
}

const UNEXPECTED_CONFIGURABLE_SRCS: &str = "Unexpected configurable attribute \"srcs\" in foo_binary \
                                            rule //x:myrule: expected list(label), is select";

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/RawAttributeMapperTest.java:63 RawAttributeMapperTest.testGetAttribute
#[test]
fn test_get_attribute() {
    let mut t = BuildViewTestCase::new();
    let rule = write_sample_rule(&mut t);
    let raw_mapper = RawAttributeMapper::of(rule.as_ref());
    let value = raw_mapper.get("data", Type::LabelList);
    assert!(value.is_some());
    assert_eq!(
        debug(value),
        debug([label_list(&["//x:data_a", "//x:data_b"])])
    );

    // Configurable attribute: trying to directly access from a RawAttributeMapper throws a
    // type mismatch exception.
    let message = panic_message(|| {
        raw_mapper.get("srcs", Type::LabelList);
    });
    assert!(message.starts_with("IllegalArgumentException"), "{message}");
    assert!(message.contains(UNEXPECTED_CONFIGURABLE_SRCS), "{message}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/RawAttributeMapperTest.java:94 RawAttributeMapperTest.testConfigurabilityCheck
#[test]
fn test_configurability_check() {
    let mut t = BuildViewTestCase::new();
    let rule = write_sample_rule(&mut t);
    let raw_mapper = RawAttributeMapper::of(rule.as_ref());
    assert!(!raw_mapper.is_configurable("data"));
    assert!(raw_mapper.is_configurable("srcs"));
}

/// RawAttributeMapper can't handle label visitation with configurable attributes.
// Java: src/test/java/com/google/devtools/build/lib/analysis/select/RawAttributeMapperTest.java:104 RawAttributeMapperTest.testVisitLabels
#[test]
fn test_visit_labels() {
    let mut t = BuildViewTestCase::new();
    let rule = write_sample_rule(&mut t);
    let raw_mapper = RawAttributeMapper::of(rule.as_ref());
    let message = panic_message(|| raw_mapper.visit_all_labels(&mut |_, _| {}));
    assert!(message.starts_with("IllegalArgumentException"), "{message}");
    assert!(message.contains(UNEXPECTED_CONFIGURABLE_SRCS), "{message}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/RawAttributeMapperTest.java:119 RawAttributeMapperTest.testGetConfigurabilityKeys
#[test]
fn test_get_configurability_keys() {
    let mut t = BuildViewTestCase::new();
    let rule = write_sample_rule(&mut t);
    let raw_mapper = RawAttributeMapper::of(rule.as_ref());
    assert_eq!(
        sorted(debug(
            raw_mapper.get_configurability_keys("srcs", Type::LabelList)
        )),
        sorted(debug([
            label("//conditions:a"),
            label("//conditions:b"),
            label("//conditions:default"),
        ]))
    );
    assert!(
        raw_mapper
            .get_configurability_keys("data", Type::LabelList)
            .is_empty()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/RawAttributeMapperTest.java:130 RawAttributeMapperTest.testGetMergedValues
#[test]
fn test_get_merged_values() {
    let mut t = BuildViewTestCase::new();
    let rule = scratch_foo_binary(
        &mut t,
        "x",
        &[
            "    srcs = select({",
            "        \"//conditions:a\": [\"a.sh\", \"b.sh\"],",
            "        \"//conditions:b\": [\"b.sh\", \"c.sh\"],",
            "    }),",
        ],
    );
    let raw_mapper = RawAttributeMapper::of(rule.as_ref());
    assert_eq!(
        debug(raw_mapper.get_merged_values("srcs", Type::LabelList)),
        debug([label_list(&["//x:a.sh", "//x:b.sh", "//x:c.sh"])])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/RawAttributeMapperTest.java:155 RawAttributeMapperTest.testMergedValuesWithConcatenatedSelects
#[test]
fn test_merged_values_with_concatenated_selects() {
    let mut t = BuildViewTestCase::new();
    let rule = scratch_foo_binary(
        &mut t,
        "x",
        &[
            "    srcs = select({",
            "        \"//conditions:a1\": [\"a1.sh\"],",
            "        \"//conditions:b1\": [\"b1.sh\", \"another_b1.sh\"],",
            "    }) + select({",
            "        \"//conditions:a2\": [\"a2.sh\"],",
            "        \"//conditions:b2\": [\"b2.sh\"],",
            "    }),",
        ],
    );
    let raw_mapper = RawAttributeMapper::of(rule.as_ref());
    assert_eq!(
        debug(raw_mapper.get_merged_values("srcs", Type::LabelList)),
        debug([label_list(&[
            "//x:a1.sh",
            "//x:b1.sh",
            "//x:another_b1.sh",
            "//x:a2.sh",
            "//x:b2.sh",
        ])])
    );
}

// ---- AggregatingAttributeMapperTest, the cases on the test's own rule classes

use blaze_packages::attribute::computed_default::ComputedDefault;
use blaze_packages::types::FileTypeSet;
use blaze_sky_top::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, MockRule, TestRuleClassProvider, attribute,
};

/// Java `AggregatingAttributeMapperTest.RULE_WITH_DEFAULT`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/select/AggregatingAttributeMapperTest.java:44 (test) AggregatingAttributeMapperTest.RULE_WITH_DEFAULT
fn rule_with_default() -> MockRule {
    MockRule::new(|| {
        MockRule::define(
            "rule_with_default",
            vec![attribute("attribute", Type::Label, |a| {
                a.value(Some(AttrValue::Label(label("//default:value"))))
                    .allowed_file_types(FileTypeSet::of(Vec::new()));
            })],
        )
    })
}

/// `rule.get(name, STRING)` in the computed defaults below.
fn get_string(rule: &dyn AttributeMap, name: &str) -> String {
    rule.get(name, Type::String)
        .as_ref()
        .and_then(AttrValue::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| panic!("FAILED-DIAG: attribute {name} has no string value"))
}

/// Java `AggregatingAttributeMapperTest.RULE_WITH_COMPUTED_DEFAULT`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/select/AggregatingAttributeMapperTest.java:54 (test) AggregatingAttributeMapperTest.RULE_WITH_COMPUTED_DEFAULT
fn rule_with_computed_default() -> MockRule {
    MockRule::new(|| {
        MockRule::define(
            "rule_with_computed_defaults",
            vec![
                attribute("configurable1", Type::String, |_| {}),
                attribute("configurable2", Type::String, |_| {}),
                attribute("nonconfigurable", Type::String, |a| {
                    a.nonconfigurable("that's the point");
                }),
                attribute(
                    "$computed_default_with_configurable_deps",
                    Type::String,
                    |a| {
                        a.value_computed_default(Arc::new(ComputedDefault::new_native(
                            vec!["configurable1".to_owned(), "configurable2".to_owned()],
                            "com.google.devtools.build.lib.analysis.select.AggregatingAttributeMapperTest$1",
                            Arc::new(|rule: &dyn AttributeMap| {
                                Some(AttrValue::String(format!(
                                    "{} {} {}",
                                    get_string(rule, "configurable1"),
                                    get_string(rule, "configurable2"),
                                    get_string(rule, "nonconfigurable")
                                )))
                            }),
                        )));
                    },
                ),
                attribute(
                    "$computed_default_without_configurable_deps",
                    Type::String,
                    |a| {
                        a.value_computed_default(Arc::new(ComputedDefault::new_native(
                            Vec::new(),
                            "com.google.devtools.build.lib.analysis.select.AggregatingAttributeMapperTest$2",
                            Arc::new(|rule: &dyn AttributeMap| {
                                Some(AttrValue::String(get_string(rule, "nonconfigurable")))
                            }),
                        )));
                    },
                ),
            ],
        )
    })
}

/// A test case on the rule class provider of `AggregatingAttributeMapperTest`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/select/AggregatingAttributeMapperTest.java:87 (test) AggregatingAttributeMapperTest.createRuleClassProvider
fn aggregating_test_case() -> BuildViewTestCase {
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    builder.add_rule_definition(rule_with_default());
    builder.add_rule_definition(rule_with_computed_default());
    TestRuleClassProvider::add_standard_rules(&mut builder);
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());
    t
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/AggregatingAttributeMapperTest.java:317 AggregatingAttributeMapperTest.testVisitationWithDefaultValues
#[test]
fn test_visitation_with_default_values() {
    let mut t = aggregating_test_case();
    let rule = scratch_rule(
        &mut t,
        "a",
        "myrule",
        &[
            "rule_with_default(name = 'myrule',",
            "    attribute = select({",
            "        '//conditions:a': None,",
            "    }))",
        ],
    );
    assert_eq!(
        sorted(get_labels_for_attribute(
            &AggregatingAttributeMapper::of(rule.as_ref()),
            "attribute"
        )),
        sorted(vec![
            "//conditions:a".to_owned(),
            "//default:value".to_owned()
        ])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/AggregatingAttributeMapperTest.java:332 AggregatingAttributeMapperTest.testGetReachableLabelsWithDefaultValues
#[test]
fn test_get_reachable_labels_with_default_values() {
    let mut t = aggregating_test_case();
    let rule = scratch_rule(
        &mut t,
        "a",
        "myrule",
        &[
            "rule_with_default(",
            "    name = \"myrule\",",
            "    attribute = select({",
            "        \"//conditions:a\": None,",
            "    }),",
            ")",
        ],
    );
    let mapper = AggregatingAttributeMapper::of(rule.as_ref());
    assert_eq!(
        sorted(debug(mapper.get_reachable_labels("attribute", true))),
        sorted(debug([label("//default:value"), label("//conditions:a")]))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/AggregatingAttributeMapperTest.java:354 AggregatingAttributeMapperTest.testComputedDefaultWithConfigurableDeps
#[test]
fn test_computed_default_with_configurable_deps() {
    let mut t = aggregating_test_case();
    let rule = scratch_rule(
        &mut t,
        "x",
        "bb",
        &[
            "rule_with_computed_defaults(",
            "    name = \"bb\",",
            "    configurable1 = select({\":a\": \"of\", \":b\": \"from\"}),",
            "    configurable2 = select({\":a\": \"this\", \":b\": \"the\"}),",
            "    nonconfigurable = \"bottom\",",
            ")",
        ],
    );
    assert_eq!(
        sorted(debug(
            AggregatingAttributeMapper::of(rule.as_ref())
                .visit_attribute("$computed_default_with_configurable_deps", Type::String)
        )),
        sorted(debug(
            [
                "of this bottom",
                "from this bottom",
                "of the bottom",
                "from the bottom"
            ]
            .map(|s| Some(AttrValue::String(s.to_owned())))
        ))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/AggregatingAttributeMapperTest.java:373 AggregatingAttributeMapperTest.testComputedDefaultWithoutConfigurableDeps
#[test]
fn test_computed_default_without_configurable_deps() {
    let mut t = aggregating_test_case();
    let rule = scratch_rule(
        &mut t,
        "x",
        "bb",
        &[
            "rule_with_computed_defaults(",
            "    name = \"bb\",",
            "    nonconfigurable = \"swim up\",",
            ")",
        ],
    );
    assert_eq!(
        debug(
            AggregatingAttributeMapper::of(rule.as_ref())
                .visit_attribute("$computed_default_without_configurable_deps", Type::String)
        ),
        debug([Some(AttrValue::String("swim up".to_owned()))])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/RawAttributeMapperTest.java:86 RawAttributeMapperTest.testGetAttributeType
#[test]
fn test_get_attribute_type() {
    let mut t = BuildViewTestCase::new();
    let rule = write_sample_rule(&mut t);
    let raw_mapper = RawAttributeMapper::of(rule.as_ref());
    // not configurable
    assert_eq!(raw_mapper.get_attribute_type("data"), Some(Type::LabelList));
    // configurable
    assert_eq!(raw_mapper.get_attribute_type("srcs"), Some(Type::LabelList));
}
