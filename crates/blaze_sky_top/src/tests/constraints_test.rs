//! Port of `src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java`
//! with its base `AbstractConstraintsTest.java` (a `BuildViewTestCase`): environment constraint
//! semantics (`restricted_to`, `compatible_with`, environment groups, refinement through
//! `select()`).

use std::sync::Arc;

use blaze_analysis::constraints::rule_context_constraint_semantics::RuleContextConstraintSemantics;
use blaze_cmdline::Label;
use blaze_packages::attribute::computed_default::{LateBoundDefault, LateBoundDefaultKind};
use blaze_packages::native_rules::base_rule_classes::NativeActionCreatingRule;
use blaze_packages::native_rules::{
    RuleDefinition, RuleDefinitionEnvironment, RuleDefinitionMetadata,
};
use blaze_packages::rule_class::{RuleClass, RuleClassBuilder};
use blaze_packages::types::{AttrValue, FileTypeSet, Type};

use crate::testing::BuildViewTestCase;
use crate::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, MockRule, NativeRuleDefinition, TestRuleClassProvider,
    UNKNOWN_RULE_CONFIGURED_TARGET, attribute,
};

// ---------------------------------------------------------------------------------------------
// AbstractConstraintsTest
// ---------------------------------------------------------------------------------------------

/// Creates an environment group on the scratch filesystem consisting of the specified
/// environments and specified defaults, set via a builder-style interface. The package name is
/// the same as the group name.
///
/// PORT: Java keeps the `fulfills` declarations in a `HashMultimap`, whose value order is the
/// hash order; here they keep their declaration order. The order only changes the text of the
/// generated BUILD file, not its meaning.
// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/AbstractConstraintsTest.java:36 AbstractConstraintsTest.EnvironmentGroupMaker
struct EnvironmentGroupMaker {
    name: String,
    environments: Vec<String>,
    defaults: Vec<String>,
    fulfills_map: Vec<(String, String)>,
}

impl EnvironmentGroupMaker {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/AbstractConstraintsTest.java:42 AbstractConstraintsTest.EnvironmentGroupMaker.<init>
    fn new(name: &str) -> EnvironmentGroupMaker {
        EnvironmentGroupMaker {
            name: name.to_string(),
            environments: Vec::new(),
            defaults: Vec::new(),
            fulfills_map: Vec::new(),
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/AbstractConstraintsTest.java:47 AbstractConstraintsTest.EnvironmentGroupMaker.setEnvironments
    fn set_environments(mut self, environments: &[&str]) -> Self {
        self.environments = dedup(environments);
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/AbstractConstraintsTest.java:53 AbstractConstraintsTest.EnvironmentGroupMaker.setDefaults
    fn set_defaults(mut self, environments: &[&str]) -> Self {
        self.defaults = dedup(environments);
        self
    }

    /// Declares that env1 fulfills env2.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/AbstractConstraintsTest.java:60 AbstractConstraintsTest.EnvironmentGroupMaker.setFulfills
    fn set_fulfills(mut self, env1: &str, env2: &str) -> Self {
        let entry = (env1.to_string(), env2.to_string());
        if !self.fulfills_map.contains(&entry) {
            self.fulfills_map.push(entry);
        }
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/AbstractConstraintsTest.java:65 AbstractConstraintsTest.EnvironmentGroupMaker.make
    fn make(self, t: &BuildViewTestCase) {
        let mut builder = String::new();
        for env in &self.environments {
            let fulfills: Vec<&str> = self
                .fulfills_map
                .iter()
                .filter(|(e, _)| e == env)
                .map(|(_, f)| f.as_str())
                .collect();
            builder.push_str(&format!("environment(name = '{env}',\n"));
            builder.push_str(&get_attr_def("fulfills", &fulfills));
            builder.push_str(")\n");
        }
        let env_group_name = match self.name.rfind('/') {
            Some(i) => &self.name[i + 1..],
            None => self.name.as_str(),
        };
        let environments: Vec<&str> = self.environments.iter().map(String::as_str).collect();
        let defaults: Vec<&str> = self.defaults.iter().map(String::as_str).collect();
        builder.push_str("environment_group(\n");
        builder.push_str(&format!("    name = '{env_group_name}',\n"));
        builder.push_str(&(get_attr_def("environments", &environments) + ",\n"));
        builder.push_str(&(get_attr_def("defaults", &defaults) + ",\n"));
        builder.push(')');
        t.scratch.file(&format!("{}/BUILD", self.name), &[&builder]);
    }
}

/// `ImmutableSet.copyOf(values)`: the values in first-occurrence order.
fn dedup(values: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for v in values {
        if !out.iter().any(|o| o == v) {
            out.push(v.to_string());
        }
    }
    out
}

/// Returns a rule definition of the given name, type and custom attribute settings.
// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/AbstractConstraintsTest.java:85 AbstractConstraintsTest.getRuleDef
fn get_rule_def(rule_type: &str, rule_name: &str, custom_attributes: &[String]) -> String {
    let mut rule_def = format!("{rule_type}(name = '{rule_name}',");
    for custom_attribute in custom_attributes {
        rule_def += &format!("    {custom_attribute},");
    }
    rule_def += ")";
    rule_def
}

/// Given the inputs, returns the string "attrName = [':label1', ':label2', etc.]".
// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/AbstractConstraintsTest.java:97 AbstractConstraintsTest.getAttrDef
fn get_attr_def(attr_name: &str, labels: &[&str]) -> String {
    let mut attr_def = format!("    {attr_name} = [");
    for label in labels {
        attr_def += &format!("'{label}', ");
    }
    attr_def += "]";
    attr_def
}

/// The "depending" rule (A in "A depends on B"), named `main`, depending on `dep`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/AbstractConstraintsTest.java:115 AbstractConstraintsTest.getDependingRule
fn get_depending_rule(custom_attributes: &[String]) -> String {
    let mut attrs_as_list = custom_attributes.to_vec();
    attrs_as_list.push(get_attr_def("srcs", &["dep"]));
    get_rule_def("filegroup", "main", &attrs_as_list)
}

/// The rule [`get_depending_rule`] depends on, named `dep`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/AbstractConstraintsTest.java:126 AbstractConstraintsTest.getDependencyRule
fn get_dependency_rule(custom_attributes: &[String]) -> String {
    get_rule_def("filegroup", "dep", custom_attributes)
}

/// The attribute definition that constrains a rule to the given environments.
// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/AbstractConstraintsTest.java:134 AbstractConstraintsTest.constrainedTo
fn constrained_to(environments: &[&str]) -> String {
    get_attr_def("restricted_to", environments)
}

/// The attribute definition that designates a rule compatible with the given environments.
// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/AbstractConstraintsTest.java:141 AbstractConstraintsTest.compatibleWith
fn compatible_with(environments: &[&str]) -> String {
    get_attr_def("compatible_with", environments)
}

/// Returns the environments supported by a rule.
// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/AbstractConstraintsTest.java:148 AbstractConstraintsTest.supportedEnvironments
fn supported_environments(
    t: &mut BuildViewTestCase,
    rule_name: &str,
    rule_def: &str,
) -> Vec<Label> {
    let target = t
        .scratch_configured_target("hello", rule_name, &[rule_def])
        .unwrap_or_else(|| panic!("no configured target for {rule_def}"));
    let rule_context = t.get_rule_context(&target);
    RuleContextConstraintSemantics::get_supported_environments(&rule_context)
        .expect("getSupportedEnvironments returned null")
        .get_environments()
}

/// `asLabelSet(labels...)` (FoundationTestCase).
fn label_set(labels: &[&str]) -> Vec<Label> {
    labels
        .iter()
        .map(|l| Label::parse_canonical_unchecked(l))
        .collect()
}

/// The labels as sorted strings, for `containsExactlyElementsIn` (order-insensitive, duplicates
/// count).
fn label_strings(labels: Vec<Label>) -> Vec<String> {
    let mut out: Vec<String> = labels.iter().map(|l| l.to_string()).collect();
    out.sort();
    out
}

/// `scratch.file(path, lines...)` with lines built from strings and helper results.
fn file(t: &BuildViewTestCase, path: &str, lines: &[String]) {
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    t.scratch.file(path, &lines);
}

// ---------------------------------------------------------------------------------------------
// ConstraintsTest: rule classes and setup
// ---------------------------------------------------------------------------------------------

/// Dummy rule class for testing rule class defaults. This class applies valid defaults. Note
/// that the specified environments must be independently created.
// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:62 ConstraintsTest.RuleClassDefaultRule
struct RuleClassDefaultRule;

impl RuleDefinition for RuleClassDefaultRule {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:64 ConstraintsTest.RuleClassDefaultRule.build
    fn build(
        &self,
        builder: &mut RuleClassBuilder,
        _env: &dyn RuleDefinitionEnvironment,
    ) -> RuleClass {
        builder
            .set_undocumented()
            .compatible_with(&[Label::parse_canonical_unchecked(
                "//buildenv/rule_class_compat:b",
            )])
            .restricted_to(
                Label::parse_canonical_unchecked("//buildenv/rule_class_restrict:d"),
                &[],
            )
            .build()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:73 ConstraintsTest.RuleClassDefaultRule.getMetadata
    fn get_metadata(&self) -> RuleDefinitionMetadata {
        RuleDefinitionMetadata::builder("rule_class_default")
            .ancestors(&[NativeActionCreatingRule::CLASS])
            .factory_class(UNKNOWN_RULE_CONFIGURED_TARGET.name)
    }

    fn definition_class(&self) -> String {
        "ConstraintsTest$RuleClassDefaultRule".to_owned()
    }
}

impl NativeRuleDefinition for RuleClassDefaultRule {
    fn create_factory(
        &self,
    ) -> Option<Arc<dyn blaze_analysis::configured_rule_class_provider::RuleConfiguredTargetFactory>>
    {
        Some((UNKNOWN_RULE_CONFIGURED_TARGET.new_instance)())
    }
}

/// Dummy rule class for testing rule class defaults. This class applies invalid defaults. Note
/// that the specified environments must be independently created.
// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:86 ConstraintsTest.BAD_RULE_CLASS_DEFAULT_RULE
fn bad_rule_class_default_rule() -> MockRule {
    MockRule::new(|| {
        MockRule::define_custom(
            "bad_rule_class_default",
            Arc::new(|builder, _env| {
                builder
                    .set_undocumented()
                    // These defaults are invalid since compatibleWith and restrictedTo can't mix
                    // environments from the same group.
                    .compatible_with(&[Label::parse_canonical_unchecked(
                        "//buildenv/rule_class_compat:a",
                    )])
                    .restricted_to(
                        Label::parse_canonical_unchecked("//buildenv/rule_class_compat:b"),
                        &[],
                    );
            }),
        )
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:100 ConstraintsTest.RULE_WITH_IMPLICIT_AND_LATEBOUND_DEFAULTS
fn rule_with_implicit_and_latebound_defaults() -> MockRule {
    MockRule::new(|| {
        MockRule::define_custom(
            "rule_with_implicit_and_latebound_deps",
            Arc::new(|builder, _env| {
                builder
                    .set_undocumented()
                    .add(&attribute("$implicit", Type::Label, |a| {
                        a.value(Some(AttrValue::Label(Label::parse_canonical_unchecked(
                            "//helpers:implicit",
                        ))));
                    }))
                    .add(&attribute(":latebound", Type::Label, |a| {
                        // Attribute.LateBoundDefault.fromConstantForTesting(//helpers:latebound)
                        // Java: com/google/devtools/build/lib/packages/Attribute.java:1637 Attribute.LateBoundDefault.fromConstantForTesting
                        let latebound = Label::parse_canonical_unchecked("//helpers:latebound");
                        a.value_late_bound(Arc::new(
                            LateBoundDefault::new(
                                None,
                                Arc::new(move |_| Some(AttrValue::Label(latebound.clone()))),
                                LateBoundDefaultKind::Label,
                            )
                            .with_resolver_name("LateBoundDefault.fromConstantForTesting"),
                        ));
                    }))
                    .add(&attribute("normal", Type::Label, |a| {
                        a.allowed_file_types(FileTypeSet::NoFile)
                            .value(Some(AttrValue::Label(Label::parse_canonical_unchecked(
                                "//helpers:default",
                            ))));
                    }));
            }),
        )
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:120 ConstraintsTest.RULE_WITH_ENFORCED_IMPLICIT_ATTRIBUTE
fn rule_with_enforced_implicit_attribute() -> MockRule {
    MockRule::new(|| {
        MockRule::define_custom(
            "rule_with_enforced_implicit_deps",
            Arc::new(|builder, _env| {
                builder
                    .set_undocumented()
                    .add(&attribute("$implicit", Type::Label, |a| {
                        a.value(Some(AttrValue::Label(Label::parse_canonical_unchecked(
                            "//helpers:implicit",
                        ))))
                        .check_constraints();
                    }));
            }),
        )
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:132 ConstraintsTest.RULE_WITH_SKIPPED_ATTRIBUTE
fn rule_with_skipped_attribute() -> MockRule {
    MockRule::new(|| {
        MockRule::define_custom(
            "rule_with_skipped_attr",
            Arc::new(|builder, _env| {
                builder
                    .set_undocumented()
                    .add(&attribute("some_attr", Type::Label, |a| {
                        a.allowed_file_types(FileTypeSet::NoFile)
                            .dont_check_constraints();
                    }));
            }),
        )
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:142 ConstraintsTest.CONSTRAINT_EXEMPT_RULE_CLASS
fn constraint_exempt_rule_class() -> MockRule {
    MockRule::new(|| {
        MockRule::define_custom(
            "totally_free_rule",
            Arc::new(|builder, _env| {
                builder.set_undocumented().exempt_from_constraint_checking(
                    "for testing removal of restricted_to / compatible_with",
                );
            }),
        )
    })
}

/// Injects the rule class default rules into the default test rule class provider
/// (`createRuleClassProvider`), then the `@Before` method `createBuildFile`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:152 ConstraintsTest.createRuleClassProvider
// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:41 ConstraintsTest.createBuildFile
fn set_up() -> BuildViewTestCase {
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    TestRuleClassProvider::add_standard_rules(&mut builder);
    builder.add_rule_definition(RuleClassDefaultRule);
    builder.add_rule_definition(bad_rule_class_default_rule());
    builder.add_rule_definition(rule_with_implicit_and_latebound_defaults());
    builder.add_rule_definition(rule_with_enforced_implicit_attribute());
    builder.add_rule_definition(rule_with_skipped_attribute());
    builder.add_rule_definition(constraint_exempt_rule_class());
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());

    // Support files for RuleClassWithImplicitAndLateBoundDefaults:
    t.scratch.file(
        "helpers/BUILD",
        &[
            "filegroup(name = 'implicit', srcs = ['implicit.sh'])",
            "filegroup(name = 'latebound', srcs = ['latebound.sh'])",
            "filegroup(name = 'default', srcs = ['default.sh'])",
        ],
    );
    t.scratch.file(
        "config/BUILD",
        &[
            "config_setting(name = 'a', values = {'define': 'mode=a'})",
            "config_setting(name = 'b', values = {'define': 'mode=b'})",
        ],
    );
    t
}

/// Writes the environments and environment groups referred to by the rule class defaults.
// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:167 ConstraintsTest.writeRuleClassDefaultEnvironments
fn write_rule_class_default_environments(t: &BuildViewTestCase) {
    EnvironmentGroupMaker::new("buildenv/rule_class_compat")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(t);
    EnvironmentGroupMaker::new("buildenv/rule_class_restrict")
        .set_environments(&["c", "d"])
        .set_defaults(&["c"])
        .make(t);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1049 ConstraintsTest.writeDepsForSelectTests
fn write_deps_for_select_tests(t: &BuildViewTestCase) {
    t.scratch.file(
        "deps/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
            "cc_library(",
            "    name = 'dep_a',",
            "    srcs = [],",
            "    restricted_to = ['//buildenv/foo:a'])",
            "cc_library(",
            "    name = 'dep_b',",
            "    srcs = [],",
            "    restricted_to = ['//buildenv/foo:b'])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1499 ConstraintsTest.writeRulesForRefiningSubsetTests
fn write_rules_for_refining_subset_tests(t: &BuildViewTestCase, top_level_restricted_to: &str) {
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "all"])
        .set_fulfills("all", "a")
        .set_fulfills("all", "b")
        .set_defaults(&[])
        .make(t);
    let restricted_to =
        format!("    restricted_to = ['//buildenv/foo:{top_level_restricted_to}'])");
    t.scratch.file(
        "hello/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(",
            "    name = 'lib',",
            "    srcs = [],",
            "    deps = [':dep1'],",
            &restricted_to,
            "cc_library(",
            "    name = 'dep1',",
            "    srcs = [],",
            // This is technically illegal because "dep1" declares support for both "a" and "b"
            // but no dependency under the select can provide "b". This is known as "static
            // select constraint checking" and is currently an unimplemented Bazel TODO.
            "    deps = select({",
            "        '//config:a': [':dep2'],",
            "        '//conditions:default': [':dep2'],",
            "    }),",
            "    restricted_to = ['//buildenv/foo:all'])",
            "cc_library(",
            "    name = 'dep2',",
            "    srcs = [],",
            "    compatible_with = ['//buildenv/foo:a'])",
        ],
    );
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:175 ConstraintsTest.packageErrorOnEnvironmentGroupWithMissingEnvironments
#[test]
fn package_error_on_environment_group_with_missing_environments() {
    let mut t = set_up();
    file(
        &t,
        "buildenv/envs/BUILD",
        &[
            "environment(name = 'env1')".to_string(),
            "environment(name = 'env2')".to_string(),
            "environment_group(".to_string(),
            "    name = 'envs',".to_string(),
            "    environments = [':env1', ':en2'],".to_string(),
            "    defaults = [':env1'])".to_string(),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.scratch_configured_target("foo", "g", &[&"genrule(    name = 'g',    srcs = [],    outs = ['g.out'],    cmd = '',    restricted_to = ['//buildenv/envs:env1'])".to_string()]).is_none());
    t.assert_contains_event("environment //buildenv/envs:en2 does not exist");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:203 ConstraintsTest.defaultSupportedEnvironments
#[test]
fn default_supported_environments() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    let rule_def = get_dependency_rule(&[]);
    assert!(supported_environments(&mut t, "dep", &rule_def.clone()).is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:213 ConstraintsTest.constrainedSupportedEnvironments
#[test]
fn constrained_supported_environments() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_defaults(&["a"])
        .make(&t);
    let rule_def = get_dependency_rule(&[constrained_to(&["//buildenv/foo:c"])]);
    assert_eq!(
        label_strings(supported_environments(&mut t, "dep", &rule_def.clone())),
        label_strings(label_set(&["//buildenv/foo:c"]))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:225 ConstraintsTest.compatibleSupportedEnvironments
#[test]
fn compatible_supported_environments() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_defaults(&["a"])
        .make(&t);
    let rule_def = get_dependency_rule(&[compatible_with(&["//buildenv/foo:c"])]);
    assert_eq!(
        label_strings(supported_environments(&mut t, "dep", &rule_def.clone())),
        label_strings(label_set(&["//buildenv/foo:a", "//buildenv/foo:c"]))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:237 ConstraintsTest.supportedEnvironmentsConstrainedtoNothing
#[test]
fn supported_environments_constrainedto_nothing() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    t.remove_fail_fast_handler();
    let rule_def = get_dependency_rule(&[constrained_to(&[])]);
    assert!(
        t.scratch_configured_target("hello", "dep", &[&rule_def.clone()])
            .is_none()
    );
    t.assert_contains_event("attribute cannot be empty");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:249 ConstraintsTest.supportedEnvironmentsInMultipleGroups
#[test]
fn supported_environments_in_multiple_groups() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    EnvironmentGroupMaker::new("buildenv/bar")
        .set_environments(&["c", "d"])
        .set_defaults(&["c"])
        .make(&t);
    let rule_def = get_dependency_rule(&[
        constrained_to(&["//buildenv/foo:b"]),
        compatible_with(&["//buildenv/bar:d"]),
    ]);
    assert_eq!(
        label_strings(supported_environments(&mut t, "dep", &rule_def.clone())),
        label_strings(label_set(&[
            "//buildenv/foo:b",
            "//buildenv/bar:c",
            "//buildenv/bar:d"
        ]))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:263 ConstraintsTest.sameEnvironmentCompatibleAndRestricted
#[test]
fn same_environment_compatible_and_restricted() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    t.remove_fail_fast_handler();
    let rule_def = get_dependency_rule(&[
        constrained_to(&["//buildenv/foo:b"]),
        compatible_with(&["//buildenv/foo:b"]),
    ]);
    assert!(
        t.scratch_configured_target("hello", "dep", &[&rule_def.clone()])
            .is_none()
    );
    t.assert_contains_event("//buildenv/foo:b cannot appear both here and in restricted_to");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:276 ConstraintsTest.sameGroupCompatibleAndRestricted
#[test]
fn same_group_compatible_and_restricted() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    t.remove_fail_fast_handler();
    let rule_def = get_dependency_rule(&[
        constrained_to(&["//buildenv/foo:a"]),
        compatible_with(&["//buildenv/foo:b"]),
    ]);
    assert!(
        t.scratch_configured_target("hello", "dep", &[&rule_def.clone()])
            .is_none()
    );
    t.assert_contains_event(
        "//buildenv/foo:b and //buildenv/foo:a belong to the same environment group",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:290 ConstraintsTest.supportedEnvironmentsRuleClassDefaults
#[test]
fn supported_environments_rule_class_defaults() {
    let mut t = set_up();
    write_rule_class_default_environments(&t);
    let rule_def = "rule_class_default(name = 'a')".to_string();
    let expected_environments = label_set(&[
        "//buildenv/rule_class_compat:a",
        "//buildenv/rule_class_compat:b",
        "//buildenv/rule_class_restrict:d",
    ]);
    assert_eq!(
        label_strings(supported_environments(&mut t, "a", &rule_def.clone())),
        label_strings(expected_environments.clone())
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:302 ConstraintsTest.explicitAttributesOverrideRuleClassDefaults
#[test]
fn explicit_attributes_override_rule_class_defaults() {
    let mut t = set_up();
    write_rule_class_default_environments(&t);
    let rule_def = "rule_class_default(    name = 'a',    compatible_with = ['//buildenv/rule_class_restrict:c'],    restricted_to = ['//buildenv/rule_class_compat:a'],)".to_string();
    let expected_environments = label_set(&[
        "//buildenv/rule_class_compat:a",
        "//buildenv/rule_class_restrict:c",
        "//buildenv/rule_class_restrict:d",
    ]);
    assert_eq!(
        label_strings(supported_environments(&mut t, "a", &rule_def.clone())),
        label_strings(expected_environments.clone())
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:319 ConstraintsTest.knownEnvironmentsIncludesThoseFromRuleClassDefaults
#[test]
fn known_environments_includes_those_from_rule_class_defaults() {
    let mut t = set_up();
    write_rule_class_default_environments(&t);
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    let rule_def =
        "rule_class_default(    name = 'a',    restricted_to = ['//buildenv/foo:b'],)".to_string();
    let expected_environments = label_set(&[
        "//buildenv/rule_class_compat:a",
        "//buildenv/rule_class_compat:b",
        "//buildenv/rule_class_restrict:d",
        "//buildenv/foo:b",
    ]);
    assert_eq!(
        label_strings(supported_environments(&mut t, "a", &rule_def.clone())),
        label_strings(expected_environments.clone())
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:337 ConstraintsTest.sameEnvironmentRuleClassCompatibleAndRestricted
#[test]
fn same_environment_rule_class_compatible_and_restricted() {
    let mut t = set_up();
    write_rule_class_default_environments(&t);
    t.remove_fail_fast_handler();
    let rule_def = "bad_rule_class_default(name = 'a')".to_string();
    assert!(
        t.scratch_configured_target("hello", "a", &[&rule_def.clone()])
            .is_none()
    );
    t.assert_contains_event("//buildenv/rule_class_compat:a and //buildenv/rule_class_compat:b belong to the same environment group");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:350 ConstraintsTest.allDefaults
#[test]
fn all_defaults() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[get_dependency_rule(&[]), get_depending_rule(&[])],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:363 ConstraintsTest.sameConstraintsDeclaredExplicitly
#[test]
fn same_constraints_declared_explicitly() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[constrained_to(&["//buildenv/foo:b"])]),
            get_depending_rule(&[constrained_to(&["//buildenv/foo:b"])]),
        ],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:377 ConstraintsTest.validConstraintsDeclaredExplicitly
#[test]
fn valid_constraints_declared_explicitly() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[constrained_to(&["//buildenv/foo:a", "//buildenv/foo:b"])]),
            get_depending_rule(&[constrained_to(&["//buildenv/foo:b"])]),
        ],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:391 ConstraintsTest.invalidConstraintsDeclaredExplicitly
#[test]
fn invalid_constraints_declared_explicitly() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[constrained_to(&["//buildenv/foo:b"])]),
            get_depending_rule(&[constrained_to(&["//buildenv/foo:a", "//buildenv/foo:b"])]),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:main").is_none());
    t.assert_contains_event(
        "dependency //hello:dep doesn't support expected environment: //buildenv/foo:a",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:407 ConstraintsTest.sameCompatibilityConstraints
#[test]
fn same_compatibility_constraints() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[compatible_with(&["//buildenv/foo:b", "//buildenv/foo:c"])]),
            get_depending_rule(&[compatible_with(&["//buildenv/foo:b", "//buildenv/foo:c"])]),
        ],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:422 ConstraintsTest.validCompatibilityConstraints
#[test]
fn valid_compatibility_constraints() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[compatible_with(&["//buildenv/foo:b", "//buildenv/foo:c"])]),
            get_depending_rule(&[compatible_with(&["//buildenv/foo:c"])]),
        ],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:437 ConstraintsTest.invalidCompatibilityConstraints
#[test]
fn invalid_compatibility_constraints() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[compatible_with(&["//buildenv/foo:c"])]),
            get_depending_rule(&[compatible_with(&["//buildenv/foo:b", "//buildenv/foo:c"])]),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:main").is_none());
    t.assert_contains_event(
        "dependency //hello:dep doesn't support expected environment: //buildenv/foo:b",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:453 ConstraintsTest.multipleMissingEnvironments
#[test]
fn multiple_missing_environments() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[]),
            get_depending_rule(&[compatible_with(&["//buildenv/foo:b", "//buildenv/foo:c"])]),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:main").is_none());
    t.assert_contains_event("dependency //hello:dep doesn't support expected environments: //buildenv/foo:b, //buildenv/foo:c");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:469 ConstraintsTest.validMultigroupConstraints
#[test]
fn valid_multigroup_constraints() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_defaults(&["a"])
        .make(&t);
    EnvironmentGroupMaker::new("buildenv/bar")
        .set_environments(&["d", "e", "f"])
        .set_defaults(&["d"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[
                constrained_to(&["//buildenv/foo:b", "//buildenv/foo:c"]),
                compatible_with(&["//buildenv/bar:e"]),
            ]),
            get_depending_rule(&[
                constrained_to(&["//buildenv/foo:c"]),
                compatible_with(&["//buildenv/bar:e"]),
            ]),
        ],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:486 ConstraintsTest.invalidMultigroupConstraints
#[test]
fn invalid_multigroup_constraints() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_defaults(&["a"])
        .make(&t);
    EnvironmentGroupMaker::new("buildenv/bar")
        .set_environments(&["d", "e", "f"])
        .set_defaults(&["d"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[
                constrained_to(&["//buildenv/foo:c"]),
                compatible_with(&["//buildenv/bar:e"]),
            ]),
            get_depending_rule(&[
                constrained_to(&["//buildenv/foo:b", "//buildenv/foo:c"]),
                compatible_with(&["//buildenv/bar:e"]),
            ]),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:main").is_none());
    t.assert_contains_event(
        "dependency //hello:dep doesn't support expected environment: //buildenv/foo:b",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:506 ConstraintsTest.validConstraintsUnknownEnvironmentToDependency
#[test]
fn valid_constraints_unknown_environment_to_dependency() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_defaults(&["a", "b"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[]),
            get_depending_rule(&[constrained_to(&["//buildenv/foo:b"])]),
        ],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:521 ConstraintsTest.invalidConstraintsUnknownEnvironmentToDependency
#[test]
fn invalid_constraints_unknown_environment_to_dependency() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_defaults(&["a", "b"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[]),
            get_depending_rule(&[constrained_to(&["//buildenv/foo:c"])]),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:main").is_none());
    t.assert_contains_event(
        "dependency //hello:dep doesn't support expected environment: //buildenv/foo:c",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:539 ConstraintsTest.validConstraintsUnknownEnvironmentToDependender
#[test]
fn valid_constraints_unknown_environment_to_dependender() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[constrained_to(&["//buildenv/foo:a", "//buildenv/foo:b"])]),
            get_depending_rule(&[]),
        ],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:555 ConstraintsTest.invalidConstraintsUnknownEnvironmentToDependender
#[test]
fn invalid_constraints_unknown_environment_to_dependender() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[constrained_to(&["//buildenv/foo:b"])]),
            get_depending_rule(&[]),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:main").is_none());
    t.assert_contains_event(
        "dependency //hello:dep doesn't support expected environment: //buildenv/foo:a",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:571 ConstraintsTest.oneDependencyIsInvalid
#[test]
fn one_dependency_is_invalid() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_rule_def(
                "filegroup",
                "bad_dep",
                &[constrained_to(&["//buildenv/foo:b"])],
            ),
            get_rule_def(
                "filegroup",
                "good_dep",
                &[compatible_with(&["//buildenv/foo:b"])],
            ),
            get_rule_def(
                "filegroup",
                "depender",
                &[
                    constrained_to(&["//buildenv/foo:a", "//buildenv/foo:b"]),
                    get_attr_def("srcs", &["good_dep", "bad_dep"]),
                ],
            ),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:depender").is_none());
    t.assert_contains_event(
        "//hello:bad_dep doesn't support expected environment: //buildenv/foo:a",
    );
    t.assert_does_not_contain_event("//hello:good_dep");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:589 ConstraintsTest.constraintEnforcementDisabled
#[test]
fn constraint_enforcement_disabled() {
    let mut t = set_up();
    t.use_configuration(&["--enforce_constraints=0"]);
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[]),
            get_depending_rule(&[compatible_with(&["//buildenv/foo:b", "//buildenv/foo:c"])]),
        ],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:601 ConstraintsTest.constraintEnforcementDisabledExecConfig
#[test]
fn constraint_enforcement_disabled_exec_config() {
    let mut t = set_up();
    t.use_configuration(&["--enforce_constraints=0"]);
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_defaults(&[])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "genrule(".to_string(),
            "    name = 'gen',".to_string(),
            "    srcs = [],".to_string(),
            "    outs = ['gen.out'],".to_string(),
            "    cmd = '',".to_string(),
            "    tools = [':main'])".to_string(),
            get_dependency_rule(&[]),
            get_depending_rule(&[compatible_with(&["//buildenv/foo:a"])]),
        ],
    );
    assert!(t.get_configured_target("//hello:gen").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:623 ConstraintsTest.compatibilityPackageDefaults
#[test]
fn compatibility_package_defaults() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "package(default_compatible_with = ['//buildenv/foo:b'])".to_string(),
            get_dependency_rule(&[]),
            get_depending_rule(&[compatible_with(&["//buildenv/foo:b"])]),
        ],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:637 ConstraintsTest.packageDefaultsCompatibilityOverride
#[test]
fn package_defaults_compatibility_override() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    // We intentionally create an invalid dependency structure vs. a valid one. If we tested on
    // a valid one, this test wouldn't be able to distinguish between rule declarations overriding
    // package defaults and package defaults overriding rule declarations.
    file(
        &t,
        "hello/BUILD",
        &[
            "package(default_compatible_with = ['//buildenv/foo:b'])".to_string(),
            get_dependency_rule(&[compatible_with(&["//buildenv/foo:a"])]),
            get_depending_rule(&[compatible_with(&["//buildenv/foo:a", "//buildenv/foo:b"])]),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:main").is_none());
    t.assert_contains_event(
        "dependency //hello:dep doesn't support expected environment: //buildenv/foo:b",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:657 ConstraintsTest.restrictionPackageDefaults
#[test]
fn restriction_package_defaults() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a", "b"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "package(default_restricted_to = ['//buildenv/foo:b'])".to_string(),
            get_dependency_rule(&[constrained_to(&["//buildenv/foo:b"])]),
            get_depending_rule(&[]),
        ],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:672 ConstraintsTest.packageDefaultsRestrictionOverride
#[test]
fn package_defaults_restriction_override() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    // We intentionally create an invalid dependency structure vs. a valid one. If we tested on
    // a valid one, this test wouldn't be able to distinguish between rule declarations overriding
    // package defaults and package defaults overriding rule declarations.
    file(
        &t,
        "hello/BUILD",
        &[
            "package(default_restricted_to = ['//buildenv/foo:b'])".to_string(),
            get_dependency_rule(&[constrained_to(&["//buildenv/foo:a"])]),
            get_depending_rule(&[constrained_to(&["//buildenv/foo:a", "//buildenv/foo:b"])]),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:main").is_none());
    t.assert_contains_event(
        "dependency //hello:dep doesn't support expected environment: //buildenv/foo:b",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:694 ConstraintsTest.packageDefaultsDirectlyFillRuleAttributes
#[test]
fn package_defaults_directly_fill_rule_attributes() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "package(default_restricted_to = ['//buildenv/foo:b'])".to_string(),
            get_dependency_rule(&[compatible_with(&["//buildenv/foo:a"])]),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:dep").is_none());
    t.assert_contains_event("//buildenv/foo:a and //buildenv/foo:b belong to the same environment group. They should be declared together either here or in restricted_to");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:706 ConstraintsTest.hostDependenciesAreNotChecked
#[test]
fn host_dependencies_are_not_checked() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load('//test_defs:foo_binary.bzl', 'foo_binary')".to_string(),
            "foo_binary(name = 'host_tool',".to_string(),
            "    srcs = ['host_tool.sh'],".to_string(),
            "    restricted_to = ['//buildenv/foo:b'])".to_string(),
            "genrule(".to_string(),
            "    name = 'hello',".to_string(),
            "    srcs = [],".to_string(),
            "    outs = ['hello.out'],".to_string(),
            "    cmd = '',".to_string(),
            "    tools = [':host_tool'],".to_string(),
            "    compatible_with = ['//buildenv/foo:a'])".to_string(),
        ],
    );
    assert!(t.get_configured_target("//hello:hello").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:728 ConstraintsTest.hostDependenciesAreNotChecked_customRule
#[test]
fn host_dependencies_are_not_checked_custom_rule() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/rule.bzl",
        &[
            "def _impl(ctx):".to_string(),
            "    pass".to_string(),
            "my_rule = rule(".to_string(),
            "    implementation = _impl,".to_string(),
            "    attrs = {".to_string(),
            "        'tool': attr.label(cfg = 'exec',),".to_string(),
            "    },".to_string(),
            ")".to_string(),
        ],
    );
    file(
        &t,
        "hello/BUILD",
        &[
            "load(':rule.bzl', 'my_rule')".to_string(),
            "load('//test_defs:foo_binary.bzl', 'foo_binary')".to_string(),
            "foo_binary(name = 'host_tool',".to_string(),
            "    srcs = ['host_tool.sh'],".to_string(),
            "    restricted_to = ['//buildenv/foo:b'])".to_string(),
            "my_rule(".to_string(),
            "    name = 'hello',".to_string(),
            "    tool = ':host_tool',".to_string(),
            "    compatible_with = ['//buildenv/foo:a'])".to_string(),
        ],
    );
    assert!(t.get_configured_target("//hello:hello").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:760 ConstraintsTest.execDependenciesAreNotChecked
#[test]
fn exec_dependencies_are_not_checked() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load('//test_defs:foo_binary.bzl', 'foo_binary')".to_string(),
            "foo_binary(name = 'tool',".to_string(),
            "    srcs = ['tool.sh'],".to_string(),
            "    restricted_to = ['//buildenv/foo:b'])".to_string(),
            "genrule(".to_string(),
            "    name = 'hello',".to_string(),
            "    srcs = [],".to_string(),
            "    outs = ['hello.out'],".to_string(),
            "    cmd = '',".to_string(),
            "    tools = [':tool'],".to_string(),
            "    compatible_with = ['//buildenv/foo:a'])".to_string(),
        ],
    );
    assert!(t.get_configured_target("//hello:hello").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:782 ConstraintsTest.execDependenciesAreNotChecked_customRule
#[test]
fn exec_dependencies_are_not_checked_custom_rule() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/rule.bzl",
        &[
            "def _impl(ctx):".to_string(),
            "    pass".to_string(),
            "my_rule = rule(".to_string(),
            "    implementation = _impl,".to_string(),
            "    attrs = {".to_string(),
            "        'tool': attr.label(cfg = 'exec',),".to_string(),
            "    },".to_string(),
            ")".to_string(),
        ],
    );
    file(
        &t,
        "hello/BUILD",
        &[
            "load(':rule.bzl', 'my_rule')".to_string(),
            "load('//test_defs:foo_binary.bzl', 'foo_binary')".to_string(),
            "foo_binary(name = 'exec_tool',".to_string(),
            "    srcs = ['exec_tool.sh'],".to_string(),
            "    restricted_to = ['//buildenv/foo:b'])".to_string(),
            "my_rule(".to_string(),
            "    name = 'hello',".to_string(),
            "    tool = ':exec_tool',".to_string(),
            "    compatible_with = ['//buildenv/foo:a'])".to_string(),
        ],
    );
    assert!(t.get_configured_target("//hello:hello").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:814 ConstraintsTest.implicitAndLateBoundDependenciesAreNotChecked
#[test]
fn implicit_and_late_bound_dependencies_are_not_checked() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "rule_with_implicit_and_latebound_deps(".to_string(),
            "    name = 'hi',".to_string(),
            "    compatible_with = ['//buildenv/foo:b'])".to_string(),
        ],
    );
    assert!(t.get_configured_target("//hello:hi").is_some());
    // Note that the event "cannot build rule_with_implicit_and_latebound_deps" *does* occur
    // because of the implementation of UnknownRuleConfiguredTarget.
    t.assert_does_not_contain_event(":implicit doesn't support expected environment");
    t.assert_does_not_contain_event(":latebound doesn't support expected environment");
    t.assert_does_not_contain_event("normal doesn't support expected environment");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:832 ConstraintsTest.implicitDepsWithWhiteListedAttributeAreChecked
#[test]
fn implicit_deps_with_white_listed_attribute_are_checked() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "rule_with_enforced_implicit_deps(".to_string(),
            "    name = 'hi',".to_string(),
            "    compatible_with = ['//buildenv/foo:b'])".to_string(),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:hi").is_none());
    t.assert_contains_event(
        "dependency //helpers:implicit doesn't support expected environment: //buildenv/foo:b",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:848 ConstraintsTest.explicitDepWithEnforcementSkipOverride
#[test]
fn explicit_dep_with_enforcement_skip_override() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "rule_with_skipped_attr(".to_string(),
            "    name = 'hi',".to_string(),
            "    some_attr = '//helpers:default',".to_string(),
            "    compatible_with = ['//buildenv/foo:b'])".to_string(),
        ],
    );
    assert!(t.get_configured_target("//hello:hi").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:863 ConstraintsTest.javaDataAndResourcesAttributesSkipped
#[test]
fn java_data_and_resources_attributes_skipped() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load(\"@rules_java//java:defs.bzl\", \"java_library\")".to_string(),
            "java_library(".to_string(),
            "    name = 'hi',".to_string(),
            "    data = ['//helpers:default'],".to_string(),
            "    resources = ['//helpers:default'],".to_string(),
            "    compatible_with = ['//buildenv/foo:b'])".to_string(),
        ],
    );
    assert!(t.get_configured_target("//hello:hi").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:880 ConstraintsTest.filegroupDataAttributesSkipped
#[test]
fn filegroup_data_attributes_skipped() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "filegroup(".to_string(),
            "    name = 'hi',".to_string(),
            "    data = ['//helpers:default'],".to_string(),
            "    compatible_with = ['//buildenv/foo:b'])".to_string(),
        ],
    );
    assert!(t.get_configured_target("//hello:hi").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:895 ConstraintsTest.outputFilesAreChecked
#[test]
fn output_files_are_checked() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load('//test_defs:foo_binary.bzl', 'foo_binary')".to_string(),
            "genrule(name = 'gen', srcs = [], outs = ['shlib.sh'], cmd = '')".to_string(),
            "foo_binary(".to_string(),
            "    name = 'shlib',".to_string(),
            "    srcs = ['shlib.sh'],".to_string(),
            "    data = ['whatever.txt'],".to_string(),
            "    compatible_with = ['//buildenv/foo:a'])".to_string(),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:shlib").is_none());
    t.assert_contains_event(
        "dependency //hello:gen doesn't support expected environment: //buildenv/foo:a",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:915 ConstraintsTest.configSettingRulesAreNotChecked
#[test]
fn config_setting_rules_are_not_checked() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "filegroup(".to_string(),
            "    name = 'shlib',".to_string(),
            "    srcs = select({".to_string(),
            "        '//config:a': ['shlib.sh'],".to_string(),
            "    }),".to_string(),
            "    compatible_with = ['//buildenv/foo:a'])".to_string(),
        ],
    );
    t.use_configuration(&["--define", "mode=a"]);
    assert!(t.get_configured_target("//hello:shlib").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:933 ConstraintsTest.fulfills
#[test]
fn fulfills() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_fulfills("a", "b")
        .set_defaults(&[])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[constrained_to(&["//buildenv/foo:a"])]),
            get_depending_rule(&[constrained_to(&["//buildenv/foo:b"])]),
        ],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:947 ConstraintsTest.fulfillsIsNotSymmetric
#[test]
fn fulfills_is_not_symmetric() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_fulfills("a", "b")
        .set_defaults(&[])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[constrained_to(&["//buildenv/foo:b"])]),
            get_depending_rule(&[constrained_to(&["//buildenv/foo:a"])]),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:main").is_none());
    t.assert_contains_event(
        "dependency //hello:dep doesn't support expected environment: //buildenv/foo:a",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:963 ConstraintsTest.fulfillsIsTransitive
#[test]
fn fulfills_is_transitive() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_fulfills("a", "b")
        .set_fulfills("b", "c")
        .set_defaults(&[])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[constrained_to(&["//buildenv/foo:a"])]),
            get_depending_rule(&[constrained_to(&["//buildenv/foo:c"])]),
        ],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:978 ConstraintsTest.defaultEnvironmentDirectlyFulfills
#[test]
fn default_environment_directly_fulfills() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_fulfills("a", "b")
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[]),
            get_depending_rule(&[constrained_to(&["//buildenv/foo:b"])]),
        ],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:992 ConstraintsTest.defaultEnvironmentIndirectlyFulfills
#[test]
fn default_environment_indirectly_fulfills() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_fulfills("a", "b")
        .set_fulfills("b", "c")
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[]),
            get_depending_rule(&[constrained_to(&["//buildenv/foo:c"])]),
        ],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1007 ConstraintsTest.environmentFulfillsExpectedDefault
#[test]
fn environment_fulfills_expected_default() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_fulfills("a", "b")
        .set_defaults(&["b"])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            get_dependency_rule(&[constrained_to(&["//buildenv/foo:a"])]),
            get_depending_rule(&[]),
        ],
    );
    assert!(t.get_configured_target("//hello:main").is_some());
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1021 ConstraintsTest.constraintExemptRulesDontHaveConstraintAttributes
#[test]
fn constraint_exempt_rules_dont_have_constraint_attributes() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    file(
        &t,
        "ihave/BUILD",
        &[
            "totally_free_rule(".to_string(),
            "    name = 'nolimits',".to_string(),
            "    restricted_to = ['//buildenv/foo:b']".to_string(),
            ")".to_string(),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//ihave:nolimits").is_none());
    t.assert_contains_event("no such attribute 'restricted_to' in 'totally_free_rule'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1041 ConstraintsTest.buildingEnvironmentGroupDirectlyDoesntCrash
#[test]
fn building_environment_group_directly_doesnt_crash() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["a"])
        .make(&t);
    assert!(t.get_configured_target("//buildenv/foo:foo").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1066 ConstraintsTest.selectableDepsCanMissEnvironments
#[test]
fn selectable_deps_can_miss_environments() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    write_deps_for_select_tests(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")".to_string(),
            "cc_library(".to_string(),
            "    name = 'lib',".to_string(),
            "    srcs = [],".to_string(),
            "    deps = select({".to_string(),
            "        '//config:a': ['//deps:dep_a'],".to_string(),
            "        '//config:b': ['//deps:dep_b'],".to_string(),
            "    }),".to_string(),
            "    compatible_with = ['//buildenv/foo:a', '//buildenv/foo:b'])".to_string(),
        ],
    );
    t.use_configuration(&["--define", "mode=a"]);
    assert!(t.get_configured_target("//hello:lib").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1087 ConstraintsTest.selectableAliasDepsTreatedLikeOtherDeps
#[test]
fn selectable_alias_deps_treated_like_other_deps() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    write_deps_for_select_tests(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")".to_string(),
            "alias(".to_string(),
            "    name = 'deps_a_alias',".to_string(),
            "    actual = '//deps:dep_a')".to_string(),
            "cc_library(".to_string(),
            "    name = 'lib',".to_string(),
            "    srcs = [],".to_string(),
            "    deps = select({".to_string(),
            "        '//config:a': [':deps_a_alias'],".to_string(),
            "        '//config:b': ['//deps:dep_b'],".to_string(),
            "    }),".to_string(),
            "    compatible_with = ['//buildenv/foo:a', '//buildenv/foo:b'])".to_string(),
        ],
    );
    t.use_configuration(&["--define", "mode=a"]);
    assert!(t.get_configured_target("//hello:lib").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1111 ConstraintsTest.selectableOutputFileDepsTreatedLikeOtherDeps
#[test]
fn selectable_output_file_deps_treated_like_other_deps() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    write_deps_for_select_tests(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")".to_string(),
            "genrule(".to_string(),
            "    name = 'src_a',".to_string(),
            "    outs = ['src_a.c'],".to_string(),
            "    cmd = 'touch $@',".to_string(),
            "    restricted_to = ['//buildenv/foo:a'])".to_string(),
            "cc_library(".to_string(),
            "    name = 'lib',".to_string(),
            "    srcs = select({".to_string(),
            "        '//config:a': [':src_a.c'],".to_string(),
            "        '//config:b': [],".to_string(),
            "    }),".to_string(),
            "    compatible_with = ['//buildenv/foo:a', '//buildenv/foo:b'])".to_string(),
        ],
    );
    t.use_configuration(&["--define", "mode=a"]);
    assert!(t.get_configured_target("//hello:lib").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1136 ConstraintsTest.staticCheckingOnSelectsTemporarilyDisabled
#[test]
fn static_checking_on_selects_temporarily_disabled() {
    let mut t = set_up();
    // TODO(bazel-team): update this test once static checking on selects is implemented. When
    // that happens, the union of all deps in the select must support the environments in the
    // depending rule. So the logic here is constraint-invalid because //buildenv/foo:c isn't
    // fulfilled by any of the deps.
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b", "c"])
        .set_defaults(&[])
        .make(&t);
    write_deps_for_select_tests(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")".to_string(),
            "cc_library(".to_string(),
            "    name = 'lib',".to_string(),
            "    srcs = [],".to_string(),
            "    deps = select({".to_string(),
            "        '//config:a': ['//deps:dep_a'],".to_string(),
            "        '//config:b': ['//deps:dep_b'],".to_string(),
            "    }),".to_string(),
            "    compatible_with = ['//buildenv/foo:a', '//buildenv/foo:b', '//buildenv/foo:c'])"
                .to_string(),
        ],
    );
    t.use_configuration(&["--define", "mode=a"]);
    assert!(t.get_configured_target("//hello:lib").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1161 ConstraintsTest.depInBothSelectAndUnconditionalListIsAlwaysChecked
#[test]
fn dep_in_both_select_and_unconditional_list_is_always_checked() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    write_deps_for_select_tests(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")".to_string(),
            "cc_library(".to_string(),
            "    name = 'lib',".to_string(),
            "    srcs = [],".to_string(),
            "    deps = select({".to_string(),
            "        '//config:a': ['//deps:dep_a'],".to_string(),
            "        '//config:b': ['//deps:dep_b'],".to_string(),
            "    }),".to_string(),
            "    hdrs = ['//deps:dep_a'],".to_string(),
            "    compatible_with = ['//buildenv/foo:a', '//buildenv/foo:b'])".to_string(),
        ],
    );
    t.use_configuration(&["--define", "mode=a"]);
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:lib").is_none());
    t.assert_contains_event(
        "dependency //deps:dep_a doesn't support expected environment: //buildenv/foo:b",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1186 ConstraintsTest.unconditionalSelectsAlwaysChecked
#[test]
fn unconditional_selects_always_checked() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    write_deps_for_select_tests(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")".to_string(),
            "cc_library(".to_string(),
            "    name = 'lib',".to_string(),
            "    srcs = [],".to_string(),
            "    deps = select({".to_string(),
            "        '//conditions:default': ['//deps:dep_a'],".to_string(),
            "    }),".to_string(),
            "    compatible_with = ['//buildenv/foo:a', '//buildenv/foo:b'])".to_string(),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:lib").is_none());
    t.assert_contains_event(
        "dependency //deps:dep_a doesn't support expected environment: //buildenv/foo:b",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1208 ConstraintsTest.refinedEnvironmentCheckingValidCaseDirect
#[test]
fn refined_environment_checking_valid_case_direct() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    write_deps_for_select_tests(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")".to_string(),
            "cc_library(".to_string(),
            "    name = 'lib',".to_string(),
            "    srcs = [],".to_string(),
            "    deps = select({".to_string(),
            "        '//config:a': ['//deps:dep_a'],".to_string(),
            "        '//config:b': ['//deps:dep_b'],".to_string(),
            "    }),".to_string(),
            "    compatible_with = ['//buildenv/foo:a'])".to_string(),
        ],
    );
    t.use_configuration(&["--define", "mode=a"]);
    // Valid because "--define mode=a" refines :lib to "compatible_with = ['//buildenv/foo:a']".
    assert!(t.get_configured_target("//hello:lib").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1230 ConstraintsTest.refinedEnvironmentCheckingBadCaseDirect
#[test]
fn refined_environment_checking_bad_case_direct() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    write_deps_for_select_tests(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")".to_string(),
            "cc_library(".to_string(),
            "    name = 'lib',".to_string(),
            "    srcs = [],".to_string(),
            "    deps = select({".to_string(),
            "        '//config:a': ['//deps:dep_a'],".to_string(),
            "        '//config:b': ['//deps:dep_b'],".to_string(),
            "    }),".to_string(),
            "    compatible_with = ['//buildenv/foo:b'])".to_string(),
        ],
    );
    t.use_configuration(&["--define", "mode=a"]);
    t.remove_fail_fast_handler();
    // Invalid because "--define mode=a" refines :lib to "compatible_with = []" (empty).
    assert!(t.get_configured_target("//hello:lib").is_none());
    t.assert_contains_event(&t.ws("//hello:lib: the current command line flags disqualify all supported environments because of incompatible select() paths:\n \n  environment: //buildenv/foo:b\n    removed by: //hello:lib (/workspace/hello/BUILD:2:11)\n    because of a select() that chooses dep: //deps:dep_a\n    which lacks: //buildenv/foo:b"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1262 ConstraintsTest.refinedEnvironmentCheckingValidCaseTransitive
#[test]
fn refined_environment_checking_valid_case_transitive() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    write_deps_for_select_tests(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")".to_string(),
            "cc_library(".to_string(),
            "    name = 'lib',".to_string(),
            "    srcs = [],".to_string(),
            "    deps = select({".to_string(),
            "        '//config:a': ['//deps:dep_a'],".to_string(),
            "        '//config:b': ['//deps:dep_b'],".to_string(),
            "    }),".to_string(),
            "    compatible_with = ['//buildenv/foo:a', '//buildenv/foo:b'])".to_string(),
            "cc_library(".to_string(),
            "    name = 'depender',".to_string(),
            "    srcs = [],".to_string(),
            "    deps = [':lib'],".to_string(),
            "    compatible_with = ['//buildenv/foo:a'])".to_string(),
        ],
    );
    t.use_configuration(&["--define", "mode=a"]);
    // Valid because "--define mode=a" refines :lib to "compatible_with = ['//buildenv/foo:a']".
    assert!(t.get_configured_target("//hello:depender").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1289 ConstraintsTest.refinedEnvironmentCheckingBadCaseTransitive
#[test]
fn refined_environment_checking_bad_case_transitive() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    write_deps_for_select_tests(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")".to_string(),
            "cc_library(".to_string(),
            "    name = 'lib',".to_string(),
            "    srcs = [],".to_string(),
            "    deps = select({".to_string(),
            "        '//config:a': ['//deps:dep_a'],".to_string(),
            "        '//config:b': ['//deps:dep_b'],".to_string(),
            "    }),".to_string(),
            "    compatible_with = ['//buildenv/foo:a', '//buildenv/foo:b'])".to_string(),
            "cc_library(".to_string(),
            "    name = 'depender',".to_string(),
            "    srcs = [],".to_string(),
            "    deps = [':lib'],".to_string(),
            "    compatible_with = ['//buildenv/foo:b'])".to_string(),
        ],
    );
    t.use_configuration(&["--define", "mode=a"]);
    t.remove_fail_fast_handler();
    // Invalid because "--define mode=a" refines :lib to "compatible_with = ['//buildenv/foo:a']".
    assert!(t.get_configured_target("//hello:depender").is_none());
    t.assert_contains_event(&t.ws("//hello:depender: the current command line flags disqualify all supported environments because of incompatible select() paths:\n \n  environment: //buildenv/foo:b\n    removed by: //hello:lib (/workspace/hello/BUILD:2:11)\n    because of a select() that chooses dep: //deps:dep_a\n    which lacks: //buildenv/foo:b"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1325 ConstraintsTest.refinedEnvironmentCheckingBadCaseChooseLowestLevelCulprit
#[test]
fn refined_environment_checking_bad_case_choose_lowest_level_culprit() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    write_deps_for_select_tests(&t);
    file(&t, "hello/BUILD", &["load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")".to_string(), "cc_library(".to_string(), "    name = 'lib2',  # Even though both lib1 and lib2 refine away b, lib2 is the culprit.".to_string(), "    srcs = [],".to_string(), "    deps = select({".to_string(), "        '//config:a': ['//deps:dep_a'],".to_string(), "        '//config:b': ['//deps:dep_b'],".to_string(), "    }),".to_string(), "    compatible_with = ['//buildenv/foo:a', '//buildenv/foo:b'])".to_string(), "cc_library(".to_string(), "    name = 'lib1',".to_string(), "    srcs = [],".to_string(), "    deps = select({".to_string(), "        '//config:a': [':lib2'],".to_string(), "        '//config:b': ['//deps:dep_b'],".to_string(), "    }),".to_string(), "    compatible_with = ['//buildenv/foo:a', '//buildenv/foo:b'])".to_string(), "cc_library(".to_string(), "    name = 'depender',".to_string(), "    srcs = [],".to_string(), "    deps = [':lib1'],".to_string(), "    compatible_with = ['//buildenv/foo:b'])".to_string()]);
    t.use_configuration(&["--define", "mode=a"]);
    t.remove_fail_fast_handler();
    // Invalid because "--define mode=a" refines :lib to "compatible_with = ['//buildenv/foo:a']".
    assert!(t.get_configured_target("//hello:depender").is_none());
    t.assert_contains_event(&t.ws("//hello:depender: the current command line flags disqualify all supported environments because of incompatible select() paths:\n \n  environment: //buildenv/foo:b\n    removed by: //hello:lib2 (/workspace/hello/BUILD:2:11)\n    because of a select() that chooses dep: //deps:dep_a\n    which lacks: //buildenv/foo:b"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1369 ConstraintsTest.environmentRefiningAccountsForImplicitDefaults
#[test]
fn environment_refining_accounts_for_implicit_defaults() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&["b"])
        .make(&t);
    write_deps_for_select_tests(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")".to_string(),
            "cc_library(".to_string(),
            "    name = 'lib',".to_string(),
            "    srcs = [],".to_string(),
            "    deps = select({".to_string(),
            "        '//config:a': ['//deps:dep_a'],".to_string(),
            "        '//config:b': ['//deps:dep_b'],".to_string(),
            "    }))".to_string(),
        ],
    );
    t.use_configuration(&["--define", "mode=a"]);
    t.remove_fail_fast_handler();
    // Invalid because :lib has an implicit default of ['//buildenv/foo:b'] and "--define mode=a"
    // refines it to "compatible_with = []" (empty).
    assert!(t.get_configured_target("//hello:lib").is_none());
    t.assert_contains_event(&t.ws("//hello:lib: the current command line flags disqualify all supported environments because of incompatible select() paths:\n \n  environment: //buildenv/foo:b\n    removed by: //hello:lib (/workspace/hello/BUILD:2:11)\n    because of a select() that chooses dep: //deps:dep_a\n    which lacks: //buildenv/foo:b"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1401 ConstraintsTest.environmentRefiningChecksAllEnvironmentGroups
#[test]
fn environment_refining_checks_all_environment_groups() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    EnvironmentGroupMaker::new("buildenv/bar")
        .set_environments(&["c", "d"])
        .set_defaults(&[])
        .make(&t);
    file(
        &t,
        "deps/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")".to_string(),
            "cc_library(".to_string(),
            "    name = 'dep_a',".to_string(),
            "    srcs = [],".to_string(),
            "    restricted_to = ['//buildenv/foo:a', '//buildenv/bar:d'])".to_string(),
            "cc_library(".to_string(),
            "    name = 'dep_b',".to_string(),
            "    srcs = [],".to_string(),
            "    restricted_to = ['//buildenv/foo:b', '//buildenv/bar:c'])".to_string(),
        ],
    );
    file(
        &t,
        "hello/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")".to_string(),
            "cc_library(".to_string(),
            "    name = 'lib',".to_string(),
            "    srcs = [],".to_string(),
            "    deps = select({".to_string(),
            "        '//config:a': ['//deps:dep_a'],".to_string(),
            "        '//config:b': ['//deps:dep_b'],".to_string(),
            "    }),".to_string(),
            "    compatible_with = ['//buildenv/foo:a', '//buildenv/bar:c'])".to_string(),
        ],
    );
    t.use_configuration(&["--define", "mode=a"]);
    t.remove_fail_fast_handler();
    // Invalid because while the //buildenv/foo refinement successfully refines :lib to
    // ['//buildenv/foo:a'], the bar refinement refines it to [].
    assert!(t.get_configured_target("//hello:lib").is_none());
    t.assert_contains_event(&t.ws("//hello:lib: the current command line flags disqualify all supported environments because of incompatible select() paths:\n \n  environment: //buildenv/bar:c\n    removed by: //hello:lib (/workspace/hello/BUILD:2:11)\n    because of a select() that chooses dep: //deps:dep_a\n    which lacks: //buildenv/bar:c"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1451 ConstraintsTest.refinedEnvironmentCheckingPartitionsErrorsbyEnvironmentGroup
#[test]
fn refined_environment_checking_partitions_errorsby_environment_group() {
    let mut t = set_up();
    EnvironmentGroupMaker::new("buildenv/foo")
        .set_environments(&["a", "b"])
        .set_defaults(&[])
        .make(&t);
    EnvironmentGroupMaker::new("buildenv/bar")
        .set_environments(&["c", "d"])
        .set_defaults(&[])
        .make(&t);
    file(
        &t,
        "hello/BUILD",
        &[
            "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")".to_string(),
            "cc_library(".to_string(),
            "    name = 'all_groups_gone',".to_string(),
            "    srcs = [],".to_string(),
            "    restricted_to = ['//buildenv/foo:b', '//buildenv/bar:d'])".to_string(),
            "cc_library(".to_string(),
            "    name = 'all_groups_there',".to_string(),
            "    srcs = [],".to_string(),
            "    restricted_to = ['//buildenv/foo:a', '//buildenv/bar:c'])".to_string(),
            "cc_library(".to_string(),
            "    name = 'lib',".to_string(),
            "    srcs = [],".to_string(),
            "    deps = select({".to_string(),
            "        '//config:a': [':all_groups_gone'],".to_string(),
            "        '//config:b': [':all_groups_there'],".to_string(),
            "    }),".to_string(),
            "    compatible_with = ['//buildenv/foo:a', '//buildenv/bar:c'])".to_string(),
        ],
    );
    t.use_configuration(&["--define", "mode=a"]);
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:lib").is_none());
    t.assert_contains_event(&t.ws("//hello:lib: the current command line flags disqualify all supported environments because of incompatible select() paths:\n \nenvironment group: //buildenv/foo:foo:\n \n  environment: //buildenv/foo:a\n    removed by: //hello:lib (/workspace/hello/BUILD:10:11)\n    because of a select() that chooses dep: //hello:all_groups_gone\n    which lacks: //buildenv/foo:a\n"));
    t.assert_contains_event(&t.ws("environment group: //buildenv/bar:bar:\n \n  environment: //buildenv/bar:c\n    removed by: //hello:lib (/workspace/hello/BUILD:10:11)\n    because of a select() that chooses dep: //hello:all_groups_gone\n    which lacks: //buildenv/bar:c"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1532 ConstraintsTest.refiningReplacesRemovedEnvironmentWithValidFulfillingSubset
#[test]
fn refining_replaces_removed_environment_with_valid_fulfilling_subset() {
    let mut t = set_up();
    write_rules_for_refining_subset_tests(&t, "a");
    assert!(t.get_configured_target("//hello:lib").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1538 ConstraintsTest.refiningReplacesRemovedEnvironmentWithInvalidFulfillingSubset
#[test]
fn refining_replaces_removed_environment_with_invalid_fulfilling_subset() {
    let mut t = set_up();
    write_rules_for_refining_subset_tests(&t, "b");
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello:lib").is_none());
    t.assert_contains_event("//hello:lib: the current command line flags disqualify all supported environments because of incompatible select() paths");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/constraints/ConstraintsTest.java:1547 ConstraintsTest.invalidSelectKeyError
#[test]
fn invalid_select_key_error() {
    let mut t = set_up();
    file(
        &t,
        "hello/a/BUILD",
        &[
            "load(\"@rules_java//java:defs.bzl\", \"java_library\")".to_string(),
            "java_library(".to_string(),
            "    name = 'a',".to_string(),
            "    runtime_deps = ['//hello/b'],".to_string(),
            ")".to_string(),
        ],
    );
    file(
        &t,
        "hello/b/BUILD",
        &[
            "load(\"@rules_java//java:defs.bzl\", \"java_library\")".to_string(),
            "java_library(".to_string(),
            "    name = 'b',".to_string(),
            "    runtime_deps = select({'//hello/c': []}),".to_string(),
            ")".to_string(),
        ],
    );
    t.remove_fail_fast_handler();
    assert!(t.get_configured_target("//hello/a").is_none());
    t.assert_contains_event("no such package 'hello/c': BUILD file not found in any of the following directories. Add a BUILD file to a directory to mark it as a package");
    t.assert_contains_event("errors encountered resolving select() keys for //hello/b:b");
}
