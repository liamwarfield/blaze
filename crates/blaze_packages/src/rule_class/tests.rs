//! Ports of `src/test/java/com/google/devtools/build/lib/packages/RuleClassBuilderTest.java`,
//! `RuleClassTest.java` (the tests that need no package loading), `RequiredProvidersTest.java`
//! and `AdvertisedProviderSetTest.java`.

use std::sync::Arc;

use blaze_cmdline::Label;
use indexmap::IndexMap;
use indexmap::IndexSet;

use crate::attribute::attr;
use crate::rule_class::AdvertisedProviderSet;
use crate::rule_class::BuildSetting;
use crate::rule_class::DeclaredExecGroup;
use crate::rule_class::ProviderKey;
use crate::rule_class::RequiredProviders;
use crate::rule_class::RuleClass;
use crate::rule_class::RuleClassBuilder;
use crate::rule_class::RuleClassNamePredicate;
use crate::rule_class::RuleClassType;
use crate::rule_class::StarlarkProviderIdentifier;
use crate::rule_class::ToolchainTypeRequirement;
use crate::rule_class::rule_class::APPLICABLE_METADATA_ATTR;
use crate::rule_class::rule_class::STARLARK_BUILD_SETTING_DEFAULT_ATTR_NAME;
use crate::types::AttrValue;
use crate::types::Type;

const DUMMY_CONFIGURED_TARGET_FACTORY: &str = "DummyConfiguredTargetFactory";

fn label(s: &str) -> Label {
    Label::parse_canonical_unchecked(s)
}

fn builder(name: &str, type_: RuleClassType, parents: &[Arc<RuleClass>]) -> RuleClassBuilder {
    RuleClassBuilder::new(name, type_, false, parents)
}

// ---- RuleClassBuilderTest

#[test]
fn test_rule_class_builder_basics() {
    let rule_class_a = builder("ruleA", RuleClassType::Normal, &[])
        .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
        .add(attr("srcs", Type::LabelList).legacy_allow_any_file_type())
        .add(&attr("tags", Type::StringList))
        .add(attr("X", Type::Integer).mandatory())
        .build();

    assert_eq!(rule_class_a.get_name(), "ruleA");
    let p = rule_class_a.get_attribute_provider();
    assert_eq!(p.get_attribute_count(), 4);
    assert!(rule_class_a.outputs_to_bindir());

    assert_eq!(p.get_attribute_index("srcs"), Some(1));
    assert_eq!(p.get_attribute_by_name("srcs"), p.get_attribute(1));
    assert_eq!(p.get_attribute_index("tags"), Some(2));
    assert_eq!(p.get_attribute_by_name("tags"), p.get_attribute(2));
    assert_eq!(p.get_attribute_index("X"), Some(3));
    assert_eq!(p.get_attribute_by_name("X"), p.get_attribute(3));
}

#[test]
fn test_rule_class_builder_test_is_binary() {
    let rule_class_a = builder("rule_test", RuleClassType::Test, &[])
        .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
        .add(&attr("tags", Type::StringList))
        .add(attr("size", Type::String).value(Some(AttrValue::String("medium".to_owned()))))
        .add(&attr("timeout", Type::String))
        .add(attr("flaky", Type::Boolean).value(Some(AttrValue::Bool(false))))
        .add(attr("shard_count", Type::Integer).value(Some(AttrValue::Int(-1))))
        .add(&attr("local", Type::Boolean))
        .build();
    assert!(rule_class_a.outputs_to_bindir());
}

#[test]
fn test_rule_class_builder_genrule_is_not_binary() {
    let rule_class_a = builder("ruleA", RuleClassType::Normal, &[])
        .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
        .set_output_to_genfiles()
        .add(&attr("tags", Type::StringList))
        .build();
    assert!(!rule_class_a.outputs_to_bindir());
}

#[test]
#[should_panic(expected = "IllegalArgumentException")]
fn test_rule_class_test_name_validity() {
    builder("ruleA", RuleClassType::Test, &[]).build();
}

#[test]
#[should_panic(expected = "IllegalArgumentException")]
fn test_rule_class_normal_name_validity() {
    builder("ruleA_test", RuleClassType::Normal, &[]).build();
}

#[test]
#[should_panic(expected = "IllegalStateException")]
fn test_duplicate_attribute() {
    let mut b = builder("ruleA", RuleClassType::Normal, &[]);
    b.add(&attr("a", Type::String));
    b.add(&attr("a", Type::String));
}

#[test]
fn test_properties_of_abstract_rule_class() {
    let r = std::panic::catch_unwind(|| {
        builder("$ruleA", RuleClassType::Abstract, &[]).set_output_to_genfiles();
    });
    assert!(r.is_err());
    let r = std::panic::catch_unwind(|| {
        builder("$ruleB", RuleClassType::Abstract, &[])
            .set_implicit_outputs_function(crate::attribute::ImplicitOutputsFunction::None);
    });
    assert!(r.is_err());
}

fn rule_with_a(name: &str, value: &str) -> Arc<RuleClass> {
    Arc::new(
        builder(name, RuleClassType::Normal, &[])
            .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
            .add(attr("a", Type::String).value(Some(AttrValue::String(value.to_owned()))))
            .add(&attr("tags", Type::StringList))
            .build(),
    )
}

#[test]
#[should_panic(expected = "Attribute a is inherited multiple times in ruleC ruleclass")]
fn test_duplicate_inherited_attribute() {
    let a = rule_with_a("ruleA", "A");
    let b = rule_with_a("ruleB", "B");
    builder("ruleC", RuleClassType::Normal, &[a, b]).build();
}

#[test]
fn test_remove_attribute() {
    let a = Arc::new(
        builder("rule", RuleClassType::Normal, &[])
            .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
            .add(&attr("a", Type::String))
            .add(&attr("b", Type::String))
            .add(&attr("tags", Type::StringList))
            .build(),
    );
    let mut b = builder("c", RuleClassType::Normal, &[a]);
    b.factory(DUMMY_CONFIGURED_TARGET_FACTORY);
    let c = b
        .remove_attribute("a")
        .add(&attr("a", Type::Integer))
        .remove_attribute("b")
        .build();
    assert!(!c.get_attribute_provider().has_attr("a", Type::String));
    assert!(c.get_attribute_provider().has_attr("a", Type::Integer));
    assert!(!c.get_attribute_provider().has_attr("b", Type::String));

    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        b.remove_attribute("c");
    }));
    assert!(r.is_err());
}

#[test]
fn test_required_toolchains_are_inherited() {
    let mock_toolchain_type = label("//mock_toolchain_type");
    let parent = Arc::new(
        builder("$parent", RuleClassType::Abstract, &[])
            .add(&attr("tags", Type::StringList))
            .add_toolchain_types([ToolchainTypeRequirement::create(
                mock_toolchain_type.clone(),
            )])
            .build(),
    );
    let child = builder("child", RuleClassType::Normal, &[parent])
        .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
        .add(&attr("attr", Type::String))
        .build();
    assert!(
        child
            .get_toolchain_types()
            .iter()
            .any(|t| t.toolchain_type == mock_toolchain_type)
    );
}

fn exec_group(toolchains: &[Label], constraints: &[Label]) -> DeclaredExecGroup {
    DeclaredExecGroup {
        toolchain_types_map: toolchains
            .iter()
            .map(|t| (t.clone(), ToolchainTypeRequirement::create(t.clone())))
            .collect(),
        exec_compatible_with: constraints.iter().cloned().collect(),
        copy_from_default: false,
    }
}

fn groups(entries: &[(&str, DeclaredExecGroup)]) -> IndexMap<String, DeclaredExecGroup> {
    entries
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

#[test]
fn test_exec_groups_are_inherited() {
    let parent_group = exec_group(
        &[label("//mock_toolchain_type")],
        &[label("//mock_constraint")],
    );
    let child_group = exec_group(&[], &[]);
    let parent = Arc::new(
        builder("$parent", RuleClassType::Abstract, &[])
            .add(&attr("tags", Type::StringList))
            .add_exec_groups(&groups(&[("group", parent_group.clone())]), false)
            .build(),
    );
    let child = builder("child", RuleClassType::Normal, &[parent])
        .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
        .add(&attr("attr", Type::String))
        .add_exec_groups(&groups(&[("child-group", child_group.clone())]), false)
        .build();
    assert_eq!(child.get_declared_exec_groups()["group"], parent_group);
    assert_eq!(child.get_declared_exec_groups()["child-group"], child_group);
}

#[test]
fn test_duplicate_exec_groups_that_inherit_from_rule_is_ok() {
    let mk = |name: &str, toolchain: &str| {
        Arc::new(
            builder(name, RuleClassType::Normal, &[])
                .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
                .add_exec_groups(
                    &groups(&[("blueberry", DeclaredExecGroup::copy_from_default_group())]),
                    false,
                )
                .add(&attr("tags", Type::StringList))
                .add_toolchain_types([ToolchainTypeRequirement::create(label(toolchain))])
                .build(),
        )
    };
    let a = mk("ruleA", "//some/toolchain");
    let b = mk("ruleB", "//some/other/toolchain");
    let c = builder("$ruleC", RuleClassType::Abstract, &[a, b])
        .add_toolchain_types([ToolchainTypeRequirement::create(label(
            "//actual/toolchain/we/care/about",
        ))])
        .build();
    assert!(c.get_declared_exec_groups().contains_key("blueberry"));
    assert!(c.get_declared_exec_groups()["blueberry"].copy_from_default);
}

#[test]
#[should_panic(
    expected = "An execution group named 'blueberry' is inherited multiple times with different requirements in ruleC ruleclass"
)]
fn test_duplicate_exec_groups_throws_error() {
    let a = Arc::new(
        builder("ruleA", RuleClassType::Normal, &[])
            .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
            .add_exec_groups(
                &groups(&[("blueberry", exec_group(&[label("//some/toolchain")], &[]))]),
                false,
            )
            .add(&attr("tags", Type::StringList))
            .build(),
    );
    let b = Arc::new(
        builder("ruleB", RuleClassType::Normal, &[])
            .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
            .add_exec_groups(&groups(&[("blueberry", exec_group(&[], &[]))]), false)
            .add(&attr("tags", Type::StringList))
            .build(),
    );
    builder("ruleC", RuleClassType::Normal, &[a, b]).build();
}

#[test]
fn test_duplicate_exec_groups_overwrite() {
    let parent_group = exec_group(
        &[label("//mock_toolchain_type")],
        &[label("//mock_constraint")],
    );
    let child_group = exec_group(&[], &[]);
    let parent = Arc::new(
        builder("$parent", RuleClassType::Abstract, &[])
            .add(&attr("tags", Type::StringList))
            .add_exec_groups(&groups(&[("group", parent_group)]), false)
            .build(),
    );
    let child = builder("child", RuleClassType::Normal, &[parent])
        .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
        .add(&attr("attr", Type::String))
        .add_exec_groups(&groups(&[("group", child_group.clone())]), true)
        .build();
    assert_eq!(child.get_declared_exec_groups()["group"], child_group);
}

#[test]
fn test_basic_rule_name_predicates() {
    let abcdef = RuleClassNamePredicate::only(&["abc", "def"]);
    assert!(abcdef.as_predicate_of_rule_class("abc"));
    assert!(abcdef.as_predicate_of_rule_class("def"));
    assert!(!abcdef.as_predicate_of_rule_class("ghi"));
}

#[test]
fn test_two_rule_name_predicate_factories_equivalent() {
    let a = RuleClassNamePredicate::only(&["abc", "def"]);
    let b = RuleClassNamePredicate::only(&["abc", "def"]);
    assert_eq!(a, b);
    assert_eq!(a.describe(), b.describe());
}

#[test]
fn test_everything_but_rule_name_predicates() {
    let abcdef = RuleClassNamePredicate::all_except(&["abc", "def"]);
    assert!(!abcdef.as_predicate_of_rule_class("abc"));
    assert!(!abcdef.as_predicate_of_rule_class("def"));
    assert!(abcdef.as_predicate_of_rule_class("ghi"));
}

#[test]
fn test_rule_class_name_predicate_intersection() {
    let nothing_but = |n: &[&str]| RuleClassNamePredicate::only(n);
    let all_but = |n: &[&str]| RuleClassNamePredicate::all_except(n);
    // two positives intersect iff they contain any of the same items
    assert!(nothing_but(&["abc", "def"]).considered_overlapping(&nothing_but(&["abc"])));
    assert!(!nothing_but(&["abc", "def"]).considered_overlapping(&nothing_but(&["ghi"])));

    // negatives are never considered to overlap...
    assert!(!all_but(&["abc", "def"]).considered_overlapping(&all_but(&["abc", "def"])));
    assert!(!all_but(&["abc", "def"]).considered_overlapping(&all_but(&["ghi", "jkl"])));

    assert!(!all_but(&["abc", "def"]).considered_overlapping(&nothing_but(&["abc", "def"])));
    assert!(!nothing_but(&["abc", "def"]).considered_overlapping(&all_but(&["abc", "def"])));

    assert!(!all_but(&["abc", "def"]).considered_overlapping(&nothing_but(&["abc"])));
    assert!(!all_but(&["abc"]).considered_overlapping(&nothing_but(&["abc", "def"])));
}

// ---- RuleClassTest

// PORT: Java's createParentRuleClass calls the RuleClass constructor directly (with
// DummyFragment); here the parent is built through the builder.
fn create_parent_rule_class() -> Arc<RuleClass> {
    Arc::new(
        builder("parent_rule", RuleClassType::Normal, &[])
            .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
            .requires_configuration_fragments(&["DummyFragment"])
            .add(&attr("tags", Type::StringList))
            .add(&attr("attr", Type::String))
            .build(),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1273 RuleClassTest.testOverrideWithWrongType
#[test]
#[should_panic(
    expected = "The type of the new attribute 'int' is different from the original one 'string'."
)]
fn test_override_with_wrong_type() {
    let parent_rule_class = create_parent_rule_class();
    let mut child = builder("child_rule", RuleClassType::Normal, &[parent_rule_class]);
    child.override_(&attr("attr", Type::Integer));
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1290 RuleClassTest.testOverrideWithRightType
#[test]
fn test_override_with_right_type() {
    let parent_rule_class = create_parent_rule_class();
    let mut child = builder("child_rule", RuleClassType::Normal, &[parent_rule_class]);
    child.override_(&attr("attr", Type::String));
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1401 RuleClassTest.createParentRuleClass
// PORT: Java's parent comes from the RuleClass constructor, with the attributes `name` and
// `attr` only; `create_parent_rule_class` (built through the builder) also has `tags`, which the
// child below adds itself. `new_rule_class_for_test` takes no required fragments: Java's
// DummyFragment is read only by testRequiredFragmentInheritance, which keeps the other parent.
fn create_parent_rule_class_from_constructor() -> Arc<RuleClass> {
    Arc::new(crate::rule_class::rule_class::new_rule_class_for_test(
        "parent_rule",
        false,
        false,
        false,
        false,
        false,
        crate::attribute::ImplicitOutputsFunction::None,
        DUMMY_CONFIGURED_TARGET_FACTORY,
        true,
        vec![attr("attr", Type::String).build()],
    ))
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1419 RuleClassTest.createChildRuleClass
fn create_child_rule_class(parent_rule_class: Arc<RuleClass>) -> Arc<RuleClass> {
    let mut child_rule_class_builder =
        builder("child_rule", RuleClassType::Normal, &[parent_rule_class]);
    child_rule_class_builder.factory(DUMMY_CONFIGURED_TARGET_FACTORY);
    let mut copied = child_rule_class_builder.copy("attr");
    copied.mandatory();
    child_rule_class_builder.override_(&copied);
    child_rule_class_builder.add(&attr("tags", Type::StringList));
    Arc::new(child_rule_class_builder.build())
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1299 RuleClassTest.testCopyAndOverrideAttribute
#[test]
fn test_copy_and_override_attribute() {
    let parent_rule_class = create_parent_rule_class_from_constructor();
    let child_rule_class = create_child_rule_class(parent_rule_class.clone());

    let (_, parent_events) = create_rule_events(&parent_rule_class, "parent_rule", |_| vec![]);
    let (_, child_events) = create_rule_events(&child_rule_class, "child_rule", |heap| {
        vec![("attr", heap.alloc_str("somevalue").to_value())]
    });
    // The fail-fast handler: no error event.
    for event in parent_events.iter().chain(child_events.iter()) {
        assert_ne!(event.get_kind(), blaze_events::EventKind::Error, "{event}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1311 RuleClassTest.testCopyAndOverrideAttributeMandatoryMissing
#[test]
fn test_copy_and_override_attribute_mandatory_missing() {
    let parent_rule_class = create_parent_rule_class_from_constructor();
    let child_rule_class = create_child_rule_class(parent_rule_class);

    let (_, events) = create_rule_events(&child_rule_class, "child_rule", |_| vec![]);

    assert_eq!(events.len(), 1, "{events:?}");
    assert_contains_event(
        &events,
        "//testpackage:child_rule: missing value for mandatory attribute 'attr' in 'child_rule' rule",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1325 RuleClassTest.testRequiredFragmentInheritance
#[test]
fn test_required_fragment_inheritance() {
    let parent_rule_class = create_parent_rule_class();
    let mut child = builder(
        "child_rule",
        RuleClassType::Normal,
        std::slice::from_ref(&parent_rule_class),
    );
    let mut copied = child.factory(DUMMY_CONFIGURED_TARGET_FACTORY).copy("attr");
    copied.mandatory();
    let child_rule_class = child.override_(&copied).build();
    assert_eq!(
        parent_rule_class
            .get_configuration_fragment_policy()
            .get_required_configuration_fragments()
            .iter()
            .collect::<Vec<_>>(),
        vec!["DummyFragment"]
    );
    assert_eq!(
        child_rule_class
            .get_configuration_fragment_policy()
            .get_required_configuration_fragments()
            .iter()
            .collect::<Vec<_>>(),
        vec!["DummyFragment"]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1431 RuleClassTest.testBadRuleClassNames
#[test]
fn test_bad_rule_class_names() {
    for name in ["8abc", "!abc", "a b"] {
        let r = std::panic::catch_unwind(|| RuleClassType::Normal.check_name(name));
        assert!(r.is_err(), "{name}");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1442 RuleClassTest.testToolchainTypes
#[test]
fn test_toolchain_types() {
    let mut b = builder("ruleClass", RuleClassType::Normal, &[]);
    b.factory(DUMMY_CONFIGURED_TARGET_FACTORY)
        .add(&attr("tags", Type::StringList));
    b.add_toolchain_types([
        ToolchainTypeRequirement::create(label("//toolchain:tc1")),
        ToolchainTypeRequirement::create(label("//toolchain:tc2")),
    ]);
    let rule_class = b.build();
    let types: Vec<Label> = rule_class
        .get_toolchain_types()
        .iter()
        .map(|t| t.toolchain_type.clone())
        .collect();
    assert!(types.contains(&label("//toolchain:tc1")));
    assert!(types.contains(&label("//toolchain:tc2")));
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1459 RuleClassTest.testExecutionPlatformConstraints
#[test]
fn test_execution_platform_constraints() {
    let mut b = builder("ruleClass", RuleClassType::Normal, &[]);
    b.factory(DUMMY_CONFIGURED_TARGET_FACTORY)
        .add(&attr("tags", Type::StringList));
    b.add_execution_platform_constraints([label("//constraints:cv1"), label("//constraints:cv2")]);
    let rule_class = b.build();
    assert_eq!(
        rule_class.get_execution_platform_constraints(),
        &IndexSet::from([label("//constraints:cv1"), label("//constraints:cv2")])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1476 RuleClassTest.testExecutionPlatformConstraints_inheritConstraintsFromParent
#[test]
fn test_execution_platform_constraints_inherit_constraints_from_parent() {
    let parent = Arc::new(
        builder("$parentRuleClass", RuleClassType::Abstract, &[])
            .add(&attr("tags", Type::StringList))
            .add_execution_platform_constraints([
                label("//constraints:cv1"),
                label("//constraints:cv2"),
            ])
            .build(),
    );
    let child = builder("childRuleClass", RuleClassType::Normal, &[parent])
        .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
        .build();
    assert_eq!(
        child.get_execution_platform_constraints(),
        &IndexSet::from([label("//constraints:cv1"), label("//constraints:cv2")])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1496 RuleClassTest.testExecutionPlatformConstraints_inheritAndAddConstraints
#[test]
fn test_execution_platform_constraints_inherit_and_add_constraints() {
    let parent = Arc::new(
        builder("$parentRuleClass", RuleClassType::Abstract, &[])
            .add(&attr("tags", Type::StringList))
            .build(),
    );
    let child = builder("childRuleClass", RuleClassType::Normal, &[parent])
        .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
        .add_execution_platform_constraints([
            label("//constraints:cv1"),
            label("//constraints:cv2"),
        ])
        .build();
    assert_eq!(
        child.get_execution_platform_constraints(),
        &IndexSet::from([label("//constraints:cv1"), label("//constraints:cv2")])
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1517 RuleClassTest.testDeclaredExecGroups
#[test]
fn test_declared_exec_groups() {
    let toolchain = label("//toolchain");
    let constraint = label("//constraint");
    let mut b = builder("ruleClass", RuleClassType::Normal, &[]);
    b.factory(DUMMY_CONFIGURED_TARGET_FACTORY)
        .add(&attr("tags", Type::StringList));
    b.add_exec_groups(
        &groups(&[(
            "cherry",
            exec_group(
                std::slice::from_ref(&toolchain),
                std::slice::from_ref(&constraint),
            ),
        )]),
        false,
    );
    let rule_class = b.build();
    assert_eq!(rule_class.get_declared_exec_groups().len(), 1);
    let cherry = &rule_class.get_declared_exec_groups()["cherry"];
    assert!(cherry.toolchain_type(&toolchain).is_some());
    assert!(cherry.toolchain_type(&toolchain).unwrap().mandatory);
    assert!(cherry.exec_compatible_with.contains(&constraint));
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1547 RuleClassTest.testBuildSetting_createsDefaultAttribute
#[test]
fn test_build_setting_creates_default_attribute() {
    let label_flag = builder("label_flag", RuleClassType::Normal, &[])
        .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
        .add(&attr("tags", Type::StringList))
        .set_build_setting(BuildSetting::create(true, Type::NodepLabel))
        .build();
    let string_setting = builder("string_setting", RuleClassType::Normal, &[])
        .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
        .add(&attr("tags", Type::StringList))
        .set_build_setting(BuildSetting::create(false, Type::String))
        .build();
    assert!(
        label_flag
            .get_attribute_provider()
            .has_attr(STARLARK_BUILD_SETTING_DEFAULT_ATTR_NAME, Type::NodepLabel)
    );
    assert!(
        string_setting
            .get_attribute_provider()
            .has_attr(STARLARK_BUILD_SETTING_DEFAULT_ATTR_NAME, Type::String)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1574 RuleClassTest.testBuildSetting_doesNotCreateDefaultAttributeIfNotBuildSetting
#[test]
fn test_build_setting_does_not_create_default_attribute_if_not_build_setting() {
    let string_setting = builder("non_build_setting", RuleClassType::Normal, &[])
        .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
        .add(&attr("tags", Type::StringList))
        .build();
    assert!(
        !string_setting
            .get_attribute_provider()
            .has_attr(STARLARK_BUILD_SETTING_DEFAULT_ATTR_NAME, Type::Label)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1589 RuleClassTest.testBuildTooManyAttributesRejected
#[test]
#[should_panic(expected = "Rule class myclass declared too many attributes (202 > 200)")]
fn test_build_too_many_attributes_rejected() {
    let mut b = builder("myclass", RuleClassType::Normal, &[]);
    b.factory(DUMMY_CONFIGURED_TARGET_FACTORY)
        .add(&attr("tags", Type::StringList));
    for i in 0..200 {
        b.add(&attr(&format!("attr{i}"), Type::String));
    }
    b.build();
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1607 RuleClassTest.testBuildTooLongAttributeNameRejected
#[test]
fn test_build_too_long_attribute_name_rejected() {
    let r = std::panic::catch_unwind(|| {
        builder("myclass", RuleClassType::Normal, &[])
            .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
            .add(&attr("tags", Type::StringList))
            .add(&attr(&"x".repeat(150), Type::String))
            .build();
    });
    let e = r.unwrap_err();
    let msg = e.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(
        msg.ends_with(&format!(
            "Attribute myclass.{}'s name is too long (150 > 128)",
            "x".repeat(150)
        )),
        "{msg}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1624 RuleClassTest.testPackageMetadataAlternateName
#[test]
fn test_package_metadata_alternate_name() {
    let noop_class = Arc::new(
        builder("noop", RuleClassType::Normal, &[])
            .factory(DUMMY_CONFIGURED_TARGET_FACTORY)
            .add(&attr("tags", Type::StringList))
            .add(attr(APPLICABLE_METADATA_ATTR, Type::LabelList).legacy_allow_any_file_type())
            .build(),
    );
    let (noop_rule, _) = create_rule(&noop_class, "noop", |heap| {
        vec![(
            "applicable_licenses",
            heap.alloc(starlark::values::list::AllocList([":info"])),
        )]
    });

    use crate::target::rule_or_macro_instance::RuleOrMacroInstance;
    assert_eq!(
        noop_rule.get_attr_typed(APPLICABLE_METADATA_ATTR, Type::LabelList),
        Some(AttrValue::LabelList(vec![
            Label::parse_canonical("//testpackage:info").unwrap()
        ]))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:100 RuleClassTest.createRuleClassA
fn create_rule_class_a() -> RuleClass {
    crate::rule_class::rule_class::new_rule_class_for_test(
        "ruleA",
        false,
        false,
        false,
        false,
        false,
        crate::attribute::ImplicitOutputsFunction::None,
        DUMMY_CONFIGURED_TARGET_FACTORY,
        true,
        vec![
            attr("my-string-attr", Type::String).mandatory().build(),
            attr("my-label-attr", Type::Label)
                .mandatory()
                .legacy_allow_any_file_type()
                .value(Some(AttrValue::Label(label("//default:label"))))
                .build(),
            attr("my-labellist-attr", Type::LabelList)
                .mandatory()
                .legacy_allow_any_file_type()
                .build(),
            attr("my-integer-attr", Type::Integer)
                .value(Some(AttrValue::Int(42)))
                .build(),
            attr("my-string-attr2", Type::String)
                .mandatory()
                .value(None)
                .build(),
            attr("my-stringlist-attr", Type::StringList).build(),
            attr("my-sorted-stringlist-attr", Type::StringList)
                .order_independent()
                .build(),
        ],
    )
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:128 RuleClassTest.createRuleClassB
fn create_rule_class_b(rule_class_a: &RuleClass) -> RuleClass {
    // emulates attribute inheritance
    let mut attributes: Vec<crate::attribute::Attribute> = rule_class_a
        .get_attribute_provider()
        .get_attributes()
        .to_vec();
    attributes.push(
        attr("another-string-attr", Type::String)
            .mandatory()
            .build(),
    );
    crate::rule_class::rule_class::new_rule_class_for_test(
        "ruleB",
        false,
        false,
        false,
        false,
        false,
        crate::attribute::ImplicitOutputsFunction::None,
        DUMMY_CONFIGURED_TARGET_FACTORY,
        true,
        attributes,
    )
}

const RULE_CLASS_A_ATTRIBUTES: [&str; 8] = [
    "name",
    "my-string-attr",
    "my-label-attr",
    "my-labellist-attr",
    "my-integer-attr",
    "my-string-attr2",
    "my-stringlist-attr",
    "my-sorted-stringlist-attr",
];

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:164 RuleClassTest.testRuleClassBasics
#[test]
fn test_rule_class_basics() {
    let rule_class_a = create_rule_class_a();

    assert_eq!(rule_class_a.get_name(), "ruleA");
    let p = rule_class_a.get_attribute_provider();
    assert_eq!(p.get_attribute_count(), 8);
    for (i, name) in RULE_CLASS_A_ATTRIBUTES.iter().enumerate() {
        assert_eq!(p.get_attribute_index(name), Some(i), "{name}");
        assert_eq!(p.get_attribute_by_name(name), p.get_attribute(i), "{name}");
    }

    // default based on type
    let default = |i: usize| p.get_attribute(i).get_default_value(None);
    assert_eq!(default(0), Some(AttrValue::String(String::new())));
    assert_eq!(default(1), Some(AttrValue::String(String::new())));
    assert_eq!(default(2), Some(AttrValue::Label(label("//default:label"))));
    assert_eq!(default(3), Some(AttrValue::LabelList(Vec::new())));
    assert_eq!(default(4), Some(AttrValue::Int(42)));
    // default explicitly specified
    assert_eq!(default(5), None);
    assert_eq!(default(6), Some(AttrValue::StringList(Vec::new())));
    assert_eq!(default(7), Some(AttrValue::StringList(Vec::new())));
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:219 RuleClassTest.testRuleClassInheritance
#[test]
fn test_rule_class_inheritance() {
    let rule_class_a = create_rule_class_a();
    let rule_class_b = create_rule_class_b(&rule_class_a);

    assert_eq!(rule_class_b.get_name(), "ruleB");
    let p = rule_class_b.get_attribute_provider();
    assert_eq!(p.get_attribute_count(), 9);
    let names: Vec<&str> = RULE_CLASS_A_ATTRIBUTES
        .iter()
        .copied()
        .chain(["another-string-attr"])
        .collect();
    for (i, name) in names.iter().enumerate() {
        assert_eq!(p.get_attribute_index(name), Some(i), "{name}");
        assert_eq!(p.get_attribute_by_name(name), p.get_attribute(i), "{name}");
    }
}

// ---- RuleClassTest.createRule: a rule of a test rule class on a dummy package builder.

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:260 RuleClassTest.TEST_PACKAGE_NAME
const TEST_PACKAGE_NAME: &str = "testpackage";
const TEST_RULE_NAME: &str = "my-rule-A";
const TEST_RULE_DEFINED_AT_LINE: usize = 42;
/// `TEST_RULE_LABEL.substring(1)`.
const TEST_RULE_LABEL_NO_AT: &str = "//testpackage:my-rule-A";
/// `root.getRelative("testpackage/BUILD")` (PackageLoadingTestCase's root is `/workspace`).
const TEST_BUILDFILE_PATH: &str = "/workspace/testpackage/BUILD";

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:278 RuleClassTest.createDummyPackageBuilder
fn create_dummy_package_builder() -> crate::package::TargetDefinitionContext {
    let fs =
        blaze_vfs::unix_file_system::UnixFileSystem::create(blaze_vfs::DigestHashFunction::Sha256);
    let root = blaze_vfs::Root::from_path(blaze_vfs::Path::create_from_str("/workspace", &fs));
    let build_file = blaze_vfs::RootedPath::to_rooted_path(
        root,
        &blaze_vfs::PathFragment::create(&format!("{TEST_PACKAGE_NAME}/BUILD")),
    );
    crate::package::Package::new_package_builder(
        crate::package::PackageSettings::default(),
        blaze_cmdline::PackageIdentifier::create_in_main_repo_str(TEST_PACKAGE_NAME),
        build_file,
        "_main".to_owned(),
        None,
        None,
        /* no_implicit_file_export= */ false,
        /* simplify_unconditional_selects_in_rule_attrs= */ true,
        blaze_cmdline::repository_mapping::EMPTY.clone(),
        blaze_cmdline::repository_mapping::EMPTY.clone(),
        crate::package::package_overhead_estimator::NOOP_ESTIMATOR.clone(),
        None,
        None,
        None,
        /* enable_name_conflict_checking= */ true,
        /* track_full_macro_information= */ true,
        crate::package::PackageLimits::default(),
    )
}

/// Java `createRule(ruleClass, name, attributeValues)`: the rule and the builder's error events
/// (Java replays the local events on the reporter, whose collector keeps the errors). `values`
/// builds the attribute values on a heap; `name` is added as `my-name` unless given
/// (`ensureNameAttrValuePresent`).
// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1250 RuleClassTest.createRule
fn create_rule_events(
    rule_class: &Arc<RuleClass>,
    name: &str,
    values: impl for<'v> FnOnce(
        starlark::values::Heap<'v>,
    ) -> Vec<(&'static str, starlark::values::Value<'v>)>,
) -> (crate::target::Rule, Vec<blaze_events::Event>) {
    let pkg_builder = create_dummy_package_builder();
    let rule_label = pkg_builder
        .create_label(name)
        .unwrap_or_else(|e| panic!("IllegalArgumentException: Rule has illegal label: {e:?}"));
    let rule = starlark::environment::Module::with_temp_heap(|module| {
        let heap = module.heap();
        let mut attribute_values: IndexMap<String, starlark::values::Value> = values(heap)
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect();
        if !attribute_values.contains_key("name") {
            attribute_values.insert("name".to_owned(), heap.alloc_str("my-name").to_value());
        }
        rule_class
            .create_rule(
                &pkg_builder,
                rule_label,
                &crate::package::rule_factory::BuildLangTypedAttributeValuesMap::new(
                    attribute_values,
                ),
                true,
                &[blaze_starlark::error::StackEntry {
                    name: "<toplevel>".to_owned(),
                    location: Some(blaze_starlark::Location {
                        file: TEST_BUILDFILE_PATH.to_owned(),
                        line: TEST_RULE_DEFINED_AT_LINE,
                        column: 0,
                    }),
                    source_line: None,
                }],
            )
            .unwrap_or_else(|e| panic!("{e}"))
    });
    // pkgBuilder.getLocalEventHandler().replayOn(reporter): the reporter's collector keeps
    // EventKind.ERRORS_WARNINGS_AND_INFO (FoundationTestCase.initializeLogging).
    let events = pkg_builder
        .get_local_event_handler()
        .get_events()
        .into_iter()
        .filter(|e| blaze_events::EventKind::ERRORS_WARNINGS_AND_INFO.contains(e.get_kind()))
        .collect();
    (rule, events)
}

/// [`create_rule_events`] keeping only the error events.
fn create_rule(
    rule_class: &Arc<RuleClass>,
    name: &str,
    values: impl for<'v> FnOnce(
        starlark::values::Heap<'v>,
    ) -> Vec<(&'static str, starlark::values::Value<'v>)>,
) -> (crate::target::Rule, Vec<blaze_events::Event>) {
    let (rule, events) = create_rule_events(rule_class, name, values);
    let errors = events
        .into_iter()
        .filter(|e| e.get_kind() == blaze_events::EventKind::Error)
        .collect();
    (rule, errors)
}

/// `MoreAsserts.assertContainsEvent(eventCollector, expected)`: an event whose `toString()`
/// contains `expected`.
// Java: com/google/devtools/build/lib/testutil/MoreAsserts.java:286 MoreAsserts.assertContainsEvent
fn assert_contains_event(events: &[blaze_events::Event], expected_event: &str) {
    assert!(
        events
            .iter()
            .any(|event| event.to_string().contains(expected_event)),
        "Event '{expected_event}' not found; found these though: {events:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:329 RuleClassTest.assertDupError
fn assert_dup_error(events: &[blaze_events::Event], label: &str, attr_name: &str, rule_name: &str) {
    assert_contains_event(
        events,
        &format!(
            "Label '{label}' is duplicated in the '{attr_name}' attribute of rule '{rule_name}'"
        ),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:294 RuleClassTest.testDuplicatedDeps
#[test]
fn test_duplicated_deps() {
    let deps_rule_class = Arc::new(crate::rule_class::rule_class::new_rule_class_for_test(
        "ruleDeps",
        false,
        false,
        false,
        false,
        false,
        crate::attribute::ImplicitOutputsFunction::None,
        DUMMY_CONFIGURED_TARGET_FACTORY,
        true,
        vec![
            attr("list1", Type::LabelList)
                .mandatory()
                .legacy_allow_any_file_type()
                .build(),
            attr("list2", Type::LabelList)
                .mandatory()
                .legacy_allow_any_file_type()
                .build(),
            attr("list3", Type::LabelList)
                .mandatory()
                .legacy_allow_any_file_type()
                .build(),
        ],
    ));

    // LinkedHashMap -> predictable iteration order for testing
    let (_, events) = create_rule_events(&deps_rule_class, "depsRule", |heap| {
        vec![
            (
                "list1",
                heap.alloc(starlark::values::list::AllocList([
                    "//testpackage:dup1",
                    ":dup1",
                    ":nodup",
                ])),
            ),
            (
                "list2",
                heap.alloc(starlark::values::list::AllocList([":nodup1", ":nodup2"])),
            ),
            (
                "list3",
                heap.alloc(starlark::values::list::AllocList([
                    ":dup1", ":dup1", ":dup2", ":dup2",
                ])),
            ),
        ]
    });

    assert_eq!(events.len(), 3, "{events:?}");
    assert_dup_error(&events, "//testpackage:dup1", "list1", "depsRule");
    assert_dup_error(&events, "//testpackage:dup1", "list3", "depsRule");
    assert_dup_error(&events, "//testpackage:dup2", "list3", "depsRule");
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:824 RuleClassTest.testCreateRule
#[test]
fn test_create_rule() {
    let rule_class_a = Arc::new(create_rule_class_a());

    let (rule, errors) = create_rule(&rule_class_a, TEST_RULE_NAME, |heap| {
        vec![
            ("my-labellist-attr", heap.alloc_str("foobar").to_value()), // wrong type
            ("bogus-attr", heap.alloc_str("foobar").to_value()),        // no such attr
            (
                "my-stringlist-attr",
                heap.alloc(starlark::values::list::AllocList(["foo", "bar"])),
            ),
        ]
    });

    let expected_messages = [
        "expected value of type 'list(label)' for attribute 'my-labellist-attr' of 'ruleA', but \
         got \"foobar\" (string)",
        "no such attribute 'bogus-attr' in 'ruleA' rule",
        "missing value for mandatory attribute 'my-string-attr' in 'ruleA' rule",
        "missing value for mandatory attribute 'my-label-attr' in 'ruleA' rule",
        "missing value for mandatory attribute 'my-labellist-attr' in 'ruleA' rule",
        "missing value for mandatory attribute 'my-string-attr2' in 'ruleA' rule",
    ];
    // Java iterates the collected events with the expected messages (an extra event fails on
    // `expectedMessages.next()`).
    assert!(errors.len() <= expected_messages.len(), "{errors:?}");
    for (event, expected) in errors.iter().zip(expected_messages) {
        let location = event.get_location().expect("a location");
        assert_eq!(location.line(), TEST_RULE_DEFINED_AT_LINE as i32);
        assert_eq!(location.file(), TEST_BUILDFILE_PATH);
        assert_eq!(
            event.get_message(),
            format!("{TEST_RULE_LABEL_NO_AT}: {expected}")
        );
    }

    // Test basic rule properties:
    assert_eq!(rule.get_rule_class(), "ruleA");
    assert_eq!(rule.get_name(), TEST_RULE_NAME);
    assert_eq!(rule.get_label().to_string(), TEST_RULE_LABEL_NO_AT);

    // Test attribute access:
    use crate::attribute::AttributeMap;
    let attributes = crate::attribute::raw_attribute_mapper::RawAttributeMapper::of(&rule);
    assert_eq!(
        attributes.get("my-label-attr", Type::Label),
        Some(AttrValue::Label(label("//default:label")))
    );
    assert_eq!(
        attributes.get("my-integer-attr", Type::Integer),
        Some(AttrValue::Int(42))
    );
    // missing attribute -> default chosen based on type
    assert_eq!(
        attributes.get("my-string-attr", Type::String),
        Some(AttrValue::String(String::new()))
    );
    assert_eq!(
        attributes.get("my-labellist-attr", Type::LabelList),
        Some(AttrValue::LabelList(Vec::new()))
    );
    assert_eq!(
        attributes.get("my-stringlist-attr", Type::StringList),
        Some(AttrValue::StringList(vec![
            "foo".to_owned(),
            "bar".to_owned()
        ]))
    );
    let e = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        attributes.get("my-labellist-attr", Type::String)
    }))
    .unwrap_err();
    let message = e
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_default();
    assert!(
        message.ends_with(
            "Attribute my-labellist-attr is of type list(label) and not of type string in ruleA \
             rule //testpackage:my-rule-A"
        ),
        "{message}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:886 RuleClassTest.testImplicitOutputs
#[test]
fn test_implicit_outputs() {
    let rule_class_c = Arc::new(crate::rule_class::rule_class::new_rule_class_for_test(
        "ruleC",
        false,
        false,
        false,
        false,
        false,
        crate::attribute::ImplicitOutputsFunction::from_templates(&[
            "foo-%{name}.bar",
            "lib%{name}-wazoo-%{name}.mumble",
            "stuff-%{outs}-bar",
        ]),
        DUMMY_CONFIGURED_TARGET_FACTORY,
        true,
        vec![attr("outs", Type::OutputList).build()],
    ));

    let (rule, _) = create_rule(&rule_class_c, "myrule", |heap| {
        vec![
            (
                "outs",
                heap.alloc(starlark::values::list::AllocList(["explicit_out"])),
            ),
            ("name", heap.alloc_str("myrule").to_value()),
        ]
    });
    let rule = Arc::new(rule);

    let mut set: IndexSet<String> = IndexSet::new();
    for output_file in rule.get_output_files() {
        set.insert(output_file.get_name().to_owned());
        assert!(Arc::ptr_eq(output_file.get_generating_rule(), &rule));
    }
    let mut actual: Vec<String> = set.into_iter().collect();
    actual.sort();
    let mut expected = vec![
        "foo-myrule.bar",
        "libmyrule-wazoo-myrule.mumble",
        "stuff-explicit_out-bar",
        "explicit_out",
    ];
    expected.sort();
    assert_eq!(actual, expected);
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:982 RuleClassTest.getRuleClassWithComputedDefault
fn get_rule_class_with_computed_default(
    computed_default: crate::attribute::Attribute,
) -> Arc<RuleClass> {
    Arc::new(crate::rule_class::rule_class::new_rule_class_for_test(
        "ruleClass",
        false,
        false,
        false,
        false,
        false,
        crate::attribute::ImplicitOutputsFunction::from_templates(&["empty"]),
        DUMMY_CONFIGURED_TARGET_FACTORY,
        true,
        vec![
            attr("condition", Type::Boolean)
                .value(Some(AttrValue::Bool(false)))
                .build(),
            attr("declared1", Type::Boolean)
                .value(Some(AttrValue::Bool(false)))
                .build(),
            attr("declared2", Type::Boolean)
                .value(Some(AttrValue::Bool(false)))
                .build(),
            attr("nonconfigurable", Type::Boolean)
                .nonconfigurable("test")
                .value(Some(AttrValue::Bool(false)))
                .build(),
            computed_default,
        ],
    ))
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1007 RuleClassTest.checkValidComputedDefault
fn check_valid_computed_default(
    expected_value: AttrValue,
    computed_default: &crate::attribute::Attribute,
    attr_value_map: impl for<'v> FnOnce(
        starlark::values::Heap<'v>,
    ) -> Vec<(&'static str, starlark::values::Value<'v>)>,
) {
    assert!(
        matches!(
            computed_default.get_default_value_unchecked(),
            Some(AttrValue::ComputedDefault(_))
        ),
        "{:?}",
        computed_default.get_default_value_unchecked()
    );
    let (rule, _) = create_rule(
        &get_rule_class_with_computed_default(computed_default.clone()),
        "myRule",
        attr_value_map,
    );
    use crate::attribute::AttributeMap;
    let attributes = crate::attribute::raw_attribute_mapper::RawAttributeMapper::of(&rule);
    assert_eq!(
        attributes.get(computed_default.get_name(), computed_default.get_type()),
        Some(expected_value)
    );
}

/// Tests computed default values are computed as expected.
// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1034 RuleClassTest.testComputedDefault
#[test]
fn test_computed_default() {
    let mut computed_default_builder = attr("$result", Type::Boolean);
    computed_default_builder.value_computed_default(Arc::new(
        crate::attribute::ComputedDefault::new_native(
            vec!["condition".to_owned()],
            // Java: the anonymous `new Attribute.ComputedDefault("condition") {...}` of
            // RuleClassTest.java:1038, the class's first anonymous class.
            "com.google.devtools.build.lib.packages.RuleClassTest$1",
            Arc::new(|rule: &dyn crate::attribute::AttributeMap| {
                rule.get("condition", Type::Boolean)
            }),
        ),
    ));
    let computed_default = computed_default_builder.build();

    check_valid_computed_default(AttrValue::Bool(false), &computed_default, |_| {
        vec![("condition", starlark::values::Value::new_bool(false))]
    });
    check_valid_computed_default(AttrValue::Bool(true), &computed_default, |_| {
        vec![("condition", starlark::values::Value::new_bool(true))]
    });
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1148 RuleClassTest.testOutputsAreOrdered
#[test]
fn test_outputs_are_ordered() {
    let rule_class_c = Arc::new(crate::rule_class::rule_class::new_rule_class_for_test(
        "ruleC",
        false,
        false,
        false,
        false,
        false,
        crate::attribute::ImplicitOutputsFunction::from_templates(&[
            "first-%{name}",
            "second-%{name}",
            "out-%{outs}",
        ]),
        DUMMY_CONFIGURED_TARGET_FACTORY,
        true,
        vec![attr("outs", Type::OutputList).build()],
    ));

    let (rule, _) = create_rule(&rule_class_c, "myrule", |heap| {
        vec![
            (
                "outs",
                heap.alloc(starlark::values::list::AllocList(["third", "fourth"])),
            ),
            ("name", heap.alloc_str("myrule").to_value()),
        ]
    });
    let rule = Arc::new(rule);

    let mut actual: Vec<String> = Vec::new();
    for output_file in rule.get_output_files() {
        actual.push(output_file.get_name().to_owned());
        assert!(Arc::ptr_eq(output_file.get_generating_rule(), &rule));
    }
    let expected = [
        "first-myrule",
        "second-myrule",
        "out-third",
        "out-fourth",
        "third",
        "fourth",
    ];
    let mut actual_sorted = actual.clone();
    actual_sorted.sort();
    let mut expected_sorted = expected.to_vec();
    expected_sorted.sort();
    assert_eq!(actual_sorted, expected_sorted, "unexpected output set");
    assert_eq!(actual, expected, "invalid output ordering");
}

// Java: src/test/java/com/google/devtools/build/lib/packages/RuleClassTest.java:1227 RuleClassTest.testOrderIndependentAttribute
#[test]
fn test_order_independent_attribute() {
    let rule_class_a = Arc::new(create_rule_class_a());

    let list = ["foo", "bar", "baz"];
    let (rule, _) = create_rule(&rule_class_a, "testrule", |heap| {
        vec![
            // mandatory values
            ("my-string-attr", heap.alloc_str("").to_value()),
            ("my-label-attr", heap.alloc_str("//project").to_value()),
            ("my-string-attr2", heap.alloc_str("").to_value()),
            (
                "my-labellist-attr",
                heap.alloc(starlark::values::list::AllocList::EMPTY),
            ),
            // to compare the effect of .orderIndependent()
            (
                "my-stringlist-attr",
                heap.alloc(starlark::values::list::AllocList(list)),
            ),
            (
                "my-sorted-stringlist-attr",
                heap.alloc(starlark::values::list::AllocList(list)),
            ),
        ]
    });
    use crate::attribute::AttributeMap;
    let attributes = crate::attribute::raw_attribute_mapper::RawAttributeMapper::of(&rule);

    assert_eq!(
        attributes.get("my-stringlist-attr", Type::StringList),
        Some(AttrValue::StringList(
            list.iter().map(|s| (*s).to_owned()).collect()
        ))
    );
    assert_eq!(
        attributes.get("my-sorted-stringlist-attr", Type::StringList),
        Some(AttrValue::StringList(vec![
            "bar".to_owned(),
            "baz".to_owned(),
            "foo".to_owned()
        ]))
    );
}

// ---- RequiredProvidersTest

fn id_native() -> StarlarkProviderIdentifier {
    StarlarkProviderIdentifier::for_key(ProviderKey::Builtin {
        name: "p_native".to_owned(),
        provider_class: "p_native".to_owned(),
    })
}

fn id_starlark() -> StarlarkProviderIdentifier {
    StarlarkProviderIdentifier::for_key(ProviderKey::Starlark {
        extension_label: Label::create("foo/bar", "x.bzl").unwrap(),
        exported_name: "p_starlark".to_owned(),
    })
}

fn satisfies(providers: &AdvertisedProviderSet, required: &RequiredProviders) -> bool {
    let result = required.is_satisfied_by(providers);
    assert_eq!(
        required
            .is_satisfied_by_predicates(&|p| providers.get_builtin_providers().contains(p), &|p| {
                providers.get_starlark_providers().contains(p)
            },),
        result
    );
    result
}

fn builtin_set(names: &[&str]) -> AdvertisedProviderSet {
    let mut b = AdvertisedProviderSet::builder();
    for n in names {
        b.add_builtin(n);
    }
    b.build()
}

#[test]
fn any() {
    let any = RequiredProviders::accept_any_builder().build();
    assert!(satisfies(&AdvertisedProviderSet::empty(), &any));
    assert!(satisfies(&AdvertisedProviderSet::any(), &any));
    assert!(satisfies(&builtin_set(&["P1"]), &any));
}

#[test]
fn none() {
    let none = RequiredProviders::accept_none_builder().build();
    assert!(!satisfies(&AdvertisedProviderSet::empty(), &none));
    assert!(!satisfies(&AdvertisedProviderSet::any(), &none));
    assert!(!satisfies(&builtin_set(&["P1"]), &none));
    assert!(!satisfies(&AdvertisedProviderSet::builder().build(), &none));
}

fn validate_native(provider_set: &AdvertisedProviderSet, missing: &str, sets: &[&[&str]]) -> bool {
    let mut any_builder = RequiredProviders::accept_any_builder();
    let mut none_builder = RequiredProviders::accept_none_builder();
    for set in sets {
        any_builder.add_builtin_set(set.iter().map(|s| (*s).to_owned()).collect());
        none_builder.add_builtin_set(set.iter().map(|s| (*s).to_owned()).collect());
    }
    let rp_any = any_builder.build();
    let result = satisfies(provider_set, &rp_any);
    assert_eq!(rp_any.get_missing(provider_set).get_description(), missing);
    let rp_none = none_builder.build();
    assert_eq!(satisfies(provider_set, &rp_none), result);
    assert_eq!(rp_none.get_missing(provider_set).get_description(), missing);
    result
}

fn validate_starlark(
    provider_set: &AdvertisedProviderSet,
    missing: &str,
    sets: &[Vec<StarlarkProviderIdentifier>],
) -> bool {
    let mut any_builder = RequiredProviders::accept_any_builder();
    let mut none_builder = RequiredProviders::accept_none_builder();
    for set in sets {
        any_builder.add_starlark_set(set.clone());
        none_builder.add_starlark_set(set.clone());
    }
    let rp_any = any_builder.build();
    let result = satisfies(provider_set, &rp_any);
    assert_eq!(rp_any.get_missing(provider_set).get_description(), missing);
    let rp_none = none_builder.build();
    assert_eq!(satisfies(provider_set, &rp_none), result);
    assert_eq!(rp_none.get_missing(provider_set).get_description(), missing);
    result
}

const NO_PROVIDERS_REQUIRED: &str = "no providers required";

#[test]
fn builtin_providers_all_match() {
    assert!(validate_native(
        &builtin_set(&["P1", "P2"]),
        NO_PROVIDERS_REQUIRED,
        &[&["P1", "P2"]]
    ));
}

#[test]
fn builtin_providers_branch_match() {
    assert!(validate_native(
        &builtin_set(&["P1"]),
        NO_PROVIDERS_REQUIRED,
        &[&["P1"], &["P2"]]
    ));
}

#[test]
fn builtins_providers_no_match() {
    assert!(!validate_native(
        &builtin_set(&["P3"]),
        "P1 or P2",
        &[&["P1"], &["P2"]]
    ));
}

#[test]
fn starlark_providers_all_match() {
    let mut b = AdvertisedProviderSet::builder();
    b.add_starlark(id_native()).add_starlark(id_starlark());
    let provider_set = b.build();
    assert!(validate_starlark(
        &provider_set,
        NO_PROVIDERS_REQUIRED,
        &[vec![id_starlark(), id_native()]]
    ));
}

#[test]
fn check_descriptions() {
    assert_eq!(
        RequiredProviders::accept_any_builder()
            .build()
            .get_description(),
        "no providers required"
    );
    assert_eq!(
        RequiredProviders::accept_none_builder()
            .build()
            .get_description(),
        "no providers accepted"
    );
    let mut b = RequiredProviders::accept_any_builder();
    b.add_starlark_set(vec![id_starlark()])
        .add_builtin_set(vec!["P1".to_owned(), "P2".to_owned()]);
    assert_eq!(b.build().get_description(), "[P1, P2] or 'p_starlark'");
}

#[test]
fn get_starlark_providers() {
    assert!(
        RequiredProviders::accept_any_builder()
            .build()
            .get_starlark_providers()
            .is_empty()
    );
    assert!(
        RequiredProviders::accept_none_builder()
            .build()
            .get_starlark_providers()
            .is_empty()
    );
    let mut b = RequiredProviders::accept_any_builder();
    b.add_starlark_set(vec![id_starlark()])
        .add_builtin_set(vec!["P1".to_owned(), "P2".to_owned()])
        .add_builtin_set(vec!["P3".to_owned()]);
    let rp = b.build();
    assert_eq!(rp.get_starlark_providers().len(), 1);
    assert_eq!(
        rp.get_starlark_providers()[0],
        IndexSet::from([id_starlark()])
    );
}

// ---- AdvertisedProviderSetTest

fn get_fingerprint(set: &AdvertisedProviderSet) -> String {
    let mut fp = blaze_util::Fingerprint::new();
    set.fingerprint(&mut fp);
    hex::encode(fp.digest_and_reset())
}

fn starlark_id(bzl: &str, name: &str) -> StarlarkProviderIdentifier {
    StarlarkProviderIdentifier::for_key(ProviderKey::Starlark {
        extension_label: label(bzl),
        exported_name: name.to_owned(),
    })
}

#[test]
fn fingerprints_match_exactly() {
    // PORT: the builtin-provider cases (String.class, Integer.class) are fingerprinted by Java
    // canonical class name, which builtin providers here do not carry.
    assert_eq!(
        get_fingerprint(&AdvertisedProviderSet::any()),
        "4bf5122f344554c53bde2ebb8cd2b7e3d1600ad631c385a5d7cce23c7785459a"
    );
    assert_eq!(
        get_fingerprint(&AdvertisedProviderSet::empty()),
        "6e340b9cffb37a989ca544e6bb780a2c78901d3fb33738768511a30617afa01d"
    );
    let mut b = AdvertisedProviderSet::builder();
    b.add_starlark(starlark_id("//my:label1.bzl", "exportedName1"));
    assert_eq!(
        get_fingerprint(&b.build()),
        "a17a99d19f39ae61e927da9169d42274b7121fa0fbc79bbb85cce7b199576a42"
    );
    let mut b = AdvertisedProviderSet::builder();
    b.add_starlark(starlark_id("//my:label1.bzl", "exportedName1"))
        .add_starlark(starlark_id("//my:label2.bzl", "exportedName2"));
    assert_eq!(
        get_fingerprint(&b.build()),
        "2909013264231d50a3550d41e2eaf0fbd501bfffacf6303019cc8a93e187bf68"
    );
    let mut b = AdvertisedProviderSet::builder();
    b.add_starlark(starlark_id("//my:label2.bzl", "exportedName2"));
    assert_eq!(
        get_fingerprint(&b.build()),
        "4d5efc81e801feaeef6b5549d2c4b9d943ae673c76456f85631dc61cae698e4c"
    );
}

#[test]
fn predicate_describe() {
    // Java RuleClassNamePredicate.toString (used in attribute error messages).
    assert_eq!(
        RuleClassNamePredicate::only(&["a", "b", "c"]).describe(),
        "a, b, or c"
    );
    assert_eq!(
        RuleClassNamePredicate::all_except(&["a"]).describe(),
        "all but a"
    );
}
