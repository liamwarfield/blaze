//! Ports of the Java tests whose rules load `@rules_cc`: the attribute mapper tests
//! (`analysis/select/AbstractAttributeMapperTest.java` and its subclasses
//! `RawAttributeMapperTest`, `AggregatingAttributeMapperTest`, `NonconfigurableAttributeMapperTest`,
//! `ConfiguredAttributeMapperCommonTest`) and the `rules_cc` cases of
//! `packages/NativeExistingRulesTest.java`.
//!
//! PORT: these Java tests extend `BuildViewTestCase` (the mapper tests) or `PackageLoadingTestCase`
//! (NativeExistingRulesTest) with the mock Bzlmod and `BazelMockCcSupport`'s copy of rules_cc; they
//! run here on [`BuildViewTestCase`], which ports that mock (`testing/mock_cc_support.rs`,
//! `testing/test_deps.rs`). Assertions unchanged. JUnit runs the tests of the abstract
//! `AbstractAttributeMapperTest` once per concrete subclass, with that subclass's mapper; the
//! macro below does the same.

use std::sync::Arc;

use blaze_packages::attribute::AttributeMap;
use blaze_packages::attribute::aggregating_attribute_mapper::AggregatingAttributeMapper;
use blaze_packages::attribute::nonconfigurable_attribute_mapper::NonconfigurableAttributeMapper;
use blaze_packages::attribute::raw_attribute_mapper::RawAttributeMapper;
use blaze_packages::target::Rule;
use blaze_packages::types::type_::Type;

use crate::testing::BuildViewTestCase;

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

/// `AbstractAttributeMapperTest.getLabelsForAttribute`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/select/AbstractAttributeMapperTest.java:109 (test) AbstractAttributeMapperTest.getLabelsForAttribute
fn get_labels_for_attribute(attribute_map: &dyn AttributeMap, attribute_name: &str) -> Vec<String> {
    let mut labels = Vec::new();
    attribute_map.visit_labels(attribute_name, &mut |label| labels.push(label.to_string()));
    labels
}

/// `AbstractAttributeMapperTest.initializeRuleAndMapper`: the rule every test of the class reads.
// Java: src/test/java/com/google/devtools/build/lib/analysis/select/AbstractAttributeMapperTest.java:38 (test) AbstractAttributeMapperTest.initializeRuleAndMapper
fn initialize_rule(t: &mut BuildViewTestCase) -> Arc<Rule> {
    scratch_rule(
        t,
        "p",
        "myrule",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "",
            "cc_binary(",
            "    name = \"myrule\",",
            "    srcs = [\"a\", \"b\", \"c\"],",
            ")",
        ],
    )
}

/// The tests of `AbstractAttributeMapperTest`, for the subclass whose `createMapper` is
/// `$create`. With `overrides_type_checking_and_visitation`, the subclass overrides those two
/// tests with an empty body (Java: "Don't test: fails due to srcs being nonconfigurable").
macro_rules! abstract_attribute_mapper_tests {
    ($module:ident, $create:ident) => {
        abstract_attribute_mapper_tests!(@module $module, $create, {
            // Java: AbstractAttributeMapperTest.testAttributeTypeChecking (run by the subclass)
            #[test]
            fn test_attribute_type_checking() {
                with_mapper(|_rule, mapper| {
                    // Good typing:
                    mapper.get("srcs", Type::LabelList);

                    // Bad typing:
                    let message = panic_message(|| {
                        mapper.get("srcs", Type::Boolean);
                    });
                    assert!(
                        message.starts_with("IllegalArgumentException"),
                        "Expected type mismatch to trigger an exception: {message}"
                    );

                    // Unknown attribute:
                    let message = panic_message(|| {
                        mapper.get("nonsense", Type::Boolean);
                    });
                    assert!(
                        message.starts_with("IllegalArgumentException"),
                        "Expected type mismatch to trigger an exception: {message}"
                    );
                });
            }

            // Java: AbstractAttributeMapperTest.testVisitation (run by the subclass)
            #[test]
            fn test_visitation() {
                with_mapper(|_rule, mapper| {
                    let mut labels = get_labels_for_attribute(mapper, "srcs");
                    labels.sort();
                    assert_eq!(labels, vec!["//p:a", "//p:b", "//p:c"]);
                });
            }
        });
    };
    ($module:ident, $create:ident, overrides_type_checking_and_visitation) => {
        abstract_attribute_mapper_tests!(@module $module, $create, {
            // Java: NonconfigurableAttributeMapperTest.testAttributeTypeChecking (an override)
            #[test]
            fn test_attribute_type_checking() {
                // Don't test: fails due to srcs being nonconfigurable
            }

            // Java: NonconfigurableAttributeMapperTest.testVisitation (an override)
            #[test]
            fn test_visitation() {
                // Don't test: fails due to srcs being nonconfigurable
            }
        });
    };
    (@module $module:ident, $create:ident, { $($tests:item)* }) => {
        mod $module {
            use super::*;

            fn with_mapper(test: impl FnOnce(&Arc<Rule>, &dyn AttributeMap)) {
                let mut t = BuildViewTestCase::new();
                let rule = initialize_rule(&mut t);
                let mapper = super::$create(&rule, &mut t);
                test(&rule, mapper.as_ref());
            }

            // Java: AbstractAttributeMapperTest.testRuleProperties (run by the subclass)
            #[test]
            fn test_rule_properties() {
                with_mapper(|rule, mapper| {
                    assert_eq!(mapper.get_label().get_name(), rule.get_name());
                    assert_eq!(mapper.get_label(), rule.get_label());
                });
            }

            // Java: AbstractAttributeMapperTest.testPackageDefaultProperties (run by the subclass)
            #[test]
            fn test_package_default_properties() {
                with_mapper(|rule, mapper| {
                    // TODO: blaze-configurability-team - write some package args and test them.
                    assert_eq!(
                        mapper.get_package_args(),
                        rule.get_package_declarations().get_package_args()
                    );
                });
            }

            // Java: AbstractAttributeMapperTest.testGetAttributeType (run by the subclass)
            #[test]
            fn test_get_attribute_type() {
                with_mapper(|_rule, mapper| {
                    assert_eq!(mapper.get_attribute_type("srcs"), Some(Type::LabelList));
                    assert_eq!(mapper.get_attribute_type("nonsense"), None);
                });
            }

            // Java: AbstractAttributeMapperTest.testGetAttributeDefinition (run by the subclass)
            #[test]
            fn test_get_attribute_definition() {
                with_mapper(|_rule, mapper| {
                    assert_eq!(
                        mapper.get_attribute_definition("srcs").expect("srcs").get_name(),
                        "srcs"
                    );
                    assert!(mapper.get_attribute_definition("nonsense").is_none());
                });
            }

            // Java: AbstractAttributeMapperTest.testIsAttributeExplicitlySpecified (run by the subclass)
            #[test]
            fn test_is_attribute_explicitly_specified() {
                with_mapper(|_rule, mapper| {
                    assert!(mapper.is_attribute_value_explicitly_specified("srcs"));
                    assert!(!mapper.is_attribute_value_explicitly_specified("deps"));
                    assert!(!mapper.is_attribute_value_explicitly_specified("nonsense"));
                });
            }

            $($tests)*
        }
    };
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/RawAttributeMapperTest.java:36 (test) RawAttributeMapperTest.createMapper
fn create_raw_attribute_mapper<'a>(
    rule: &'a Arc<Rule>,
    _t: &mut BuildViewTestCase,
) -> Box<dyn AttributeMap + 'a> {
    // Run AbstractAttributeMapper tests through a RawAttributeMapper.
    Box::new(RawAttributeMapper::of(rule.as_ref()))
}
abstract_attribute_mapper_tests!(raw_attribute_mapper_test, create_raw_attribute_mapper);

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/AggregatingAttributeMapperTest.java:97 (test) AggregatingAttributeMapperTest.createMapper
fn create_aggregating_attribute_mapper<'a>(
    rule: &'a Arc<Rule>,
    _t: &mut BuildViewTestCase,
) -> Box<dyn AttributeMap + 'a> {
    // Run AbstractAttributeMapper tests through an AggregatingAttributeMapper.
    Box::new(AggregatingAttributeMapper::of(rule.as_ref()))
}
abstract_attribute_mapper_tests!(
    aggregating_attribute_mapper_test,
    create_aggregating_attribute_mapper
);

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/NonconfigurableAttributeMapperTest.java:34 (test) NonconfigurableAttributeMapperTest.createMapper
fn create_nonconfigurable_attribute_mapper<'a>(
    rule: &'a Arc<Rule>,
    _t: &mut BuildViewTestCase,
) -> Box<dyn AttributeMap + 'a> {
    Box::new(NonconfigurableAttributeMapper::of(rule.as_ref()))
}
abstract_attribute_mapper_tests!(
    nonconfigurable_attribute_mapper_test,
    create_nonconfigurable_attribute_mapper,
    overrides_type_checking_and_visitation
);

// Java: src/test/java/com/google/devtools/build/lib/analysis/select/ConfiguredAttributeMapperCommonTest.java:34 (test) ConfiguredAttributeMapperCommonTest.createMapper
fn create_configured_attribute_mapper<'a>(
    rule: &'a Arc<Rule>,
    t: &mut BuildViewTestCase,
) -> Box<dyn AttributeMap + 'a> {
    let target_config = t.get_target_configuration();
    Box::new(
        blaze_analysis::config::configured_attribute_mapper::ConfiguredAttributeMapper::of(
            rule.clone(),
            Arc::new(indexmap::IndexMap::new()),
            &target_config,
        ),
    )
}
abstract_attribute_mapper_tests!(
    configured_attribute_mapper_common_test,
    create_configured_attribute_mapper
);

// Java: AggregatingAttributeMapperTest.testGetReachableLabels
#[test]
fn test_get_reachable_labels() {
    let mut t = BuildViewTestCase::new();
    let rule = scratch_rule(
        &mut t,
        "x",
        "main",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "cc_binary(",
            "    name = \"main\",",
            "    srcs = select({",
            "        \"//conditions:a\": [\"a.cc\"],",
            "        \"//conditions:b\": [\"b.cc\"],",
            "    }) + [",
            "        \"always.cc\",",
            "    ] + select({",
            "        \"//conditions:c\": [\"c.cc\"],",
            "        \"//conditions:d\": [\"d.cc\"],",
            "        \"//conditions:default\": [\"default.cc\"],",
            "    }),",
            ")",
        ],
    );

    let label = |s: &str| blaze_cmdline::Label::parse_canonical_unchecked(s);
    let value_labels = vec![
        label("//x:a.cc"),
        label("@//x:b.cc"),
        label("//x:always.cc"),
        label("@//x:c.cc"),
        label("//x:d.cc"),
        label("@//x:default.cc"),
    ];
    let key_labels = vec![
        label("@//conditions:a"),
        label("@//conditions:b"),
        label("@//conditions:c"),
        label("@//conditions:d"),
    ];

    let mapper = AggregatingAttributeMapper::of(rule.as_ref());
    // containsExactlyElementsIn: the same elements, any order.
    let sorted = |mut v: Vec<blaze_cmdline::Label>| {
        v.sort_by_key(|l| l.to_string());
        v
    };
    assert_eq!(
        sorted(
            mapper
                .get_reachable_labels("srcs", true)
                .into_iter()
                .collect()
        ),
        sorted(
            value_labels
                .iter()
                .chain(key_labels.iter())
                .cloned()
                .collect()
        )
    );
    assert_eq!(
        sorted(
            mapper
                .get_reachable_labels("srcs", false)
                .into_iter()
                .collect()
        ),
        sorted(value_labels)
    );
}

// Java: NonconfigurableAttributeMapperTest.testGetNonconfigurableAttribute
#[test]
fn test_get_nonconfigurable_attribute() {
    let mut t = BuildViewTestCase::new();
    initialize_rule(&mut t);
    let rule = scratch_rule(
        &mut t,
        "x",
        "myrule",
        &[
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "cc_binary(",
            "    name = \"myrule\",",
            "    srcs = [\"a\", \"b\", \"c\"],",
            "    linkstatic = 1,",
            "    deprecation = \"this rule is deprecated!\",",
            ")",
        ],
    );

    assert_eq!(
        NonconfigurableAttributeMapper::of(rule.as_ref()).get("deprecation", Type::String),
        Some(blaze_packages::types::AttrValue::String(
            "this rule is deprecated!".to_owned()
        ))
    );
}

// Java: NonconfigurableAttributeMapperTest.testGetConfigurableAttribute
#[test]
fn test_get_configurable_attribute() {
    let mut t = BuildViewTestCase::new();
    let rule = initialize_rule(&mut t);
    let message = panic_message(|| {
        NonconfigurableAttributeMapper::of(rule.as_ref()).get("linkstatic", Type::Boolean);
    });
    assert_eq!(
        message,
        "IllegalStateException: Attribute 'linkstatic' is potentially configurable - not allowed \
         here",
        "Expected NonconfigurableAttributeMapper to fail on a configurable attribute type"
    );
}

// Java: NonconfigurableAttributeMapperTest.testGet_nonexistentAttribute
#[test]
fn test_get_nonexistent_attribute() {
    let mut t = BuildViewTestCase::new();
    let rule = initialize_rule(&mut t);
    let message = panic_message(|| {
        NonconfigurableAttributeMapper::of(rule.as_ref()).get("nonexistent-attr", Type::String);
    });
    assert!(
        message.starts_with("IllegalArgumentException")
            && message.contains("No such attribute nonexistent-attr in cc_binary"),
        "Expected NonconfigurableAttributeMapper to fail on nonexistent attribute name: {message}"
    );
}

// ---- NativeExistingRulesTest, the cases that load @rules_cc

/// Java `NativeExistingRulesTest.createRuleClassProvider`: `TestRuleClassProvider
/// .addStandardRules(builder)` and `builder.addBzlToplevel("test", testStarlarkBuiltin)`.
/// Returns the test case and the values `test.save` keeps.
// Java: src/test/java/com/google/devtools/build/lib/packages/NativeExistingRulesTest.java:63 (test) NativeExistingRulesTest.createRuleClassProvider
fn native_existing_rules_test_case() -> (
    BuildViewTestCase,
    crate::testing::test_starlark_builtin::Saved,
) {
    use crate::testing::test_rule_class_provider::{
        ConfiguredRuleClassProviderBuilder, TestRuleClassProvider,
    };
    let builtin = crate::testing::test_starlark_builtin::TestStarlarkBuiltin::default();
    let saved = builtin.saved.clone();
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    TestRuleClassProvider::add_standard_rules(&mut builder);
    builder.add_bzl_toplevel(
        "test",
        blaze_packages::builtins::EnvEntry::plain(blaze_packages::builtins::env::freeze_value(
            move |m| m.heap().alloc(builtin),
        )),
    );
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());
    (t, saved)
}

use crate::testing::test_starlark_builtin::{SavedValue, s as saved_str};

/// `getSaved(name)`.
fn get_saved(saved: &crate::testing::test_starlark_builtin::Saved, name: &str) -> SavedValue {
    saved
        .lock()
        .get(name)
        .cloned()
        .unwrap_or_else(|| panic!("nothing saved as {name:?}"))
}

/// `assertThat(map).containsAtLeast(k1, v1, ...)` over `Dict.cast(getSaved(name), ...)`.
fn assert_saved_dict_contains_at_least(
    saved: &crate::testing::test_starlark_builtin::Saved,
    name: &str,
    expected: &[(&str, SavedValue)],
) {
    let actual = get_saved(saved, name).as_dict();
    for (k, v) in expected {
        assert!(
            actual.iter().any(|(ak, av)| ak == k && av == v),
            "({k:?}, {v:?}) not in {name}: {actual:?}"
        );
    }
}

// Java: NativeExistingRulesTest.existingRule_handlesSelect
#[test]
fn existing_rule_handles_select() {
    let (mut t, _saved) = native_existing_rules_test_case();
    t.scratch.file("test/starlark/BUILD", &[]);
    t.scratch.file(
        "test/starlark/rulestr.bzl",
        &[
            "def rule_dict(name):",
            "    return native.existing_rule(name)",
        ],
    );
    t.scratch.file(
        "test/getrule/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "load(\"//test/starlark:rulestr.bzl\", \"rule_dict\")",
            "",
            "cc_library(",
            "    name = \"x\",",
            "    srcs = select({\"//conditions:default\": []}),",
            ")",
            "",
            "rule_dict(\"x\")",
        ],
    );

    // Parse the BUILD file, to make sure select() makes it out of native.existing_rule().
    assert!(t.get_configured_target("//test/getrule:x").is_some());
}

// Java: NativeExistingRulesTest.existingRule_returnsNone
#[test]
fn existing_rule_returns_none() {
    let (mut t, _saved) = native_existing_rules_test_case();
    t.scratch.file(
        "test/rulestr.bzl",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "def test_rule(name, x):",
            "    print(native.existing_rule(x))",
            "    if native.existing_rule(x) == None:",
            "        cc_library(name = name)",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(\"//test:rulestr.bzl\", \"test_rule\")",
            "",
            "test_rule(\"a\", \"does not exist\")",
            "",
            "test_rule(\"b\", \"BUILD\")",
        ],
    ); // exists, but as a target and not a rule

    assert!(t.get_configured_target("//test:a").is_some());
    assert!(t.get_configured_target("//test:b").is_some());
}

// Java: NativeExistingRulesTest.existingRule_roundTripsSelect
#[test]
fn existing_rule_round_trips_select() {
    let (mut t, saved) = native_existing_rules_test_case();
    t.scratch.file(
        "test/existing_rule.bzl",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "def macro():",
            "    s = select({\"//foo\": [\"//bar\"]})",
            "    test.save(\"passed\", s)",
            "    cc_library(name = \"x\", srcs = s)",
            "    test.save(\"returned\", native.existing_rule(\"x\")[\"srcs\"])",
            "",
            "    # The value returned here should round-trip fine.",
            "    cc_library(name = \"y\", srcs = native.existing_rule(\"x\")[\"srcs\"])",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "load(\"//test:existing_rule.bzl\", \"macro\")",
            "",
            "macro()",
            "",
            "cc_library(",
            "    name = \"a\",",
            "    srcs = [],",
            ")",
        ],
    );
    t.get_configured_target("//test:a");
    // SelectorList.of(new SelectorValue(ImmutableMap.of("//foo", StarlarkList.of(.., "//bar")), ""))
    assert_eq!(
        get_saved(&saved, "passed"),
        SavedValue::SelectorList {
            type_name: "list".to_owned(),
            elements: vec![SavedValue::SelectorValue {
                dictionary: vec![(
                    saved_str("//foo"),
                    SavedValue::List(vec![saved_str("//bar")])
                )],
                type_name: "list".to_owned(),
                no_match_error: String::new(),
            }],
        }
    );
    // The select key is now a label, the short label string is in canonical form, and the sequence
    // is represented as tuple instead of list, but the meaning is unchanged.
    assert_eq!(
        get_saved(&saved, "returned"),
        SavedValue::SelectorList {
            type_name: "tuple".to_owned(),
            elements: vec![SavedValue::SelectorValue {
                dictionary: vec![(
                    SavedValue::Label(blaze_cmdline::Label::parse_canonical_unchecked("//foo:foo")),
                    SavedValue::Tuple(vec![saved_str("//bar:bar")])
                )],
                type_name: "tuple".to_owned(),
                no_match_error: String::new(),
            }],
        }
    );
}

// Java: NativeExistingRulesTest.existingRule_labelStringification
#[test]
fn existing_rule_label_stringification() {
    let (mut t, saved) = native_existing_rules_test_case();
    t.scratch.file(
        "test/existing_rule.bzl",
        &[
            "def save_deps():",
            "    r = native.existing_rule(\"b\")",
            "    test.save(\"r['deps']\", r[\"deps\"])",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(\"//test:existing_rule.bzl\", \"save_deps\")",
            "load(\"@rules_cc//cc:cc_binary.bzl\", \"cc_binary\")",
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "",
            "cc_library(",
            "    name = \"a\",",
            "    srcs = [],",
            ")",
            "",
            "cc_binary(",
            "    name = \"b\",",
            "    deps = [",
            "        \"//test:a\",",
            "        \"//other_package:a\",",
            "        \"@bazel_tools//test:a\",",
            "    ],",
            ")",
            "",
            "save_deps()",
        ],
    );
    let _ = t.get_target("//test:b");
    // containsExactly(...).inOrder()
    assert_eq!(
        get_saved(&saved, "r['deps']").to_iterable(),
        vec![
            saved_str(":a"),
            saved_str("//other_package:a"),
            saved_str("@@bazel_tools//test:a")
        ]
    );
}

// Java: NativeExistingRulesTest.existingRule_asDictArgument
#[test]
fn existing_rule_as_dict_argument() {
    let (mut t, saved) = native_existing_rules_test_case();
    t.scratch.file(
        "test/test.bzl",
        &[
            "def save_as_dict(r):",
            "    test.save(\"type(dict(r))\", type(dict(r)))",
            "    test.save('dict(r)[\"name\"]', dict(r)[\"name\"])",
            "    test.save('dict(r)[\"kind\"]', dict(r)[\"kind\"])",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "load(\"//test:test.bzl\", \"save_as_dict\")",
            "",
            "cc_library(",
            "    name = \"rulename\",",
            ")",
            "",
            "save_as_dict(existing_rule(\"rulename\"))",
        ],
    );
    t.get_configured_target("//test:rulename");
    assert_eq!(get_saved(&saved, "type(dict(r))"), saved_str("dict"));
    assert_eq!(
        get_saved(&saved, "dict(r)[\"name\"]"),
        saved_str("rulename")
    );
    assert_eq!(
        get_saved(&saved, "dict(r)[\"kind\"]"),
        saved_str("cc_library")
    );
}

// Java: NativeExistingRulesTest.existingRule_asDictUpdateArgument
#[test]
fn existing_rule_as_dict_update_argument() {
    let (mut t, saved) = native_existing_rules_test_case();
    // We do not test `existing_rule(r).update({...})` because `existing_rule(r)` may be immutable
    // (as verified by other test cases).
    t.scratch.file(
        "test/test.bzl",
        &[
            "def save_as_updated_dict(r):",
            "    updated_dict = {\"name\": \"dictname\", \"dictkey\": 1}",
            "    updated_dict.update(r)",
            "    test.save('updated_dict[\"name\"]', updated_dict[\"name\"])",
            "    test.save('updated_dict[\"kind\"]', updated_dict[\"kind\"])",
            "    test.save('updated_dict[\"dictkey\"]', updated_dict[\"dictkey\"])",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "load(\"//test:test.bzl\", \"save_as_updated_dict\")",
            "",
            "cc_library(",
            "    name = \"rulename\",",
            ")",
            "",
            "save_as_updated_dict(existing_rule(\"rulename\"))",
        ],
    );
    t.get_configured_target("//test:rulename");
    assert_eq!(
        get_saved(&saved, "updated_dict[\"name\"]"),
        saved_str("rulename")
    );
    assert_eq!(
        get_saved(&saved, "updated_dict[\"kind\"]"),
        saved_str("cc_library")
    );
    assert_eq!(
        get_saved(&saved, "updated_dict[\"dictkey\"]"),
        SavedValue::Int(1)
    );
}

// Java: NativeExistingRulesTest.existingRule_unionableWithDict
#[test]
fn existing_rule_unionable_with_dict() {
    let (mut t, saved) = native_existing_rules_test_case();
    t.scratch.file(
        "test/test.bzl",
        &[
            "def save_as_union(dict_val, r):",
            "    test.save(\"dict_val | r\", dict_val | r)",
            "    test.save(\"r | dict_val\", r | dict_val)",
            "    dict_val |= r",
            "    test.save(\"dict_val |= r\", dict_val)",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "load(\"//test:test.bzl\", \"save_as_union\")",
            "",
            "cc_library(",
            "    name = \"rulename\",",
            ")",
            "",
            "save_as_union(",
            "    {",
            "        \"name\": \"dictname\",",
            "        \"dictkey\": 1,",
            "    },",
            "    existing_rule(\"rulename\"),",
            ")",
        ],
    );
    t.get_configured_target("//test:rulename");
    assert_saved_dict_contains_at_least(
        &saved,
        "dict_val | r",
        &[
            ("name", saved_str("rulename")),
            ("dictkey", SavedValue::Int(1)),
            ("kind", saved_str("cc_library")),
        ],
    );
    assert_saved_dict_contains_at_least(
        &saved,
        "r | dict_val",
        &[
            ("name", saved_str("dictname")),
            ("dictkey", SavedValue::Int(1)),
            ("kind", saved_str("cc_library")),
        ],
    );
    assert_saved_dict_contains_at_least(
        &saved,
        "dict_val |= r",
        &[
            ("name", saved_str("rulename")),
            ("dictkey", SavedValue::Int(1)),
            ("kind", saved_str("cc_library")),
        ],
    );
}

// Java: NativeExistingRulesTest.existingRule_asKwargs
#[test]
fn existing_rule_as_kwargs() {
    let (mut t, saved) = native_existing_rules_test_case();
    t.scratch.file(
        "test/test.bzl",
        &[
            "def save_kwargs(**kwargs):",
            "    test.save('kwargs[\"name\"]', kwargs[\"name\"])",
            "    test.save('kwargs[\"kind\"]', kwargs[\"kind\"])",
            "",
            "def save_kwargs_of_existing_rule(name):",
            "    save_kwargs(**native.existing_rule(name))",
        ],
    );
    t.scratch.file(
        "test/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "load(\"//test:test.bzl\", \"save_kwargs_of_existing_rule\")",
            "",
            "cc_library(",
            "    name = \"rulename\",",
            ")",
            "",
            "save_kwargs_of_existing_rule(\"rulename\")",
        ],
    );
    t.get_configured_target("//test:rulename");
    assert_eq!(get_saved(&saved, "kwargs[\"name\"]"), saved_str("rulename"));
    assert_eq!(
        get_saved(&saved, "kwargs[\"kind\"]"),
        saved_str("cc_library")
    );
}
