//! Port of `src/test/java/com/google/devtools/build/lib/rules/LateBoundAliasTest.java`: a
//! `CommonAliasRule` whose late-bound `:alias` resolves to nothing.
//!
//! PORT: Java's `TestLateBoundDefault` carries its resolver; Blaze names a late-bound default's
//! resolver and looks it up, so the test registers its resolver under a name of its own through
//! blaze_sky_analysis's test seam (`register_resolver_for_testing`).

// Java: src/test/java/com/google/devtools/build/lib/rules/LateBoundAliasTest.java:39 LateBoundAliasTest

use std::any::Any;
use std::sync::Arc;

use blaze_analysis::configured_rule_class_provider::RuleConfiguredTargetFactory;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::providers::alias_provider::LateBoundAliasProvider;
use blaze_build_config::build_options::BuildOptions;
use blaze_build_config::fragment::{
    Fragment, FragmentClass, FragmentClassInfo, InvalidConfigurationException,
};
use blaze_packages::attribute::LateBoundDefault;
use blaze_packages::native_rules::base_rule_classes::NativeBuildRule;
use blaze_packages::native_rules::cc_rules::common_alias_rule_build;
use blaze_packages::native_rules::{
    RuleDefinition, RuleDefinitionEnvironment, RuleDefinitionMetadata,
};
use blaze_packages::rule_class::{RuleClass, RuleClassBuilder};
use blaze_rules::config::alias::LateBoundAlias;
use blaze_sky_analysis::late_bound_defaults::register_resolver_for_testing;

use crate::rule_class_providers::NativeRuleDefinition;
use crate::testing::BuildViewTestCase;
use crate::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, TestRuleClassProvider,
};

/// `TestFragment.class`.
// Java: src/test/java/com/google/devtools/build/lib/rules/LateBoundAliasTest.java:42 LateBoundAliasTest.TestFragment
static TEST_FRAGMENT: FragmentClassInfo = FragmentClassInfo {
    java_name: "com.google.devtools.build.lib.rules.LateBoundAliasTest$TestFragment",
    starlark_name: None,
    // No @RequiresOptions.
    required_options: Vec::new,
    requires_starlark_options: false,
    constructor: create_test_fragment,
};

fn create_test_fragment(
    options: &BuildOptions,
) -> Result<Arc<dyn Fragment>, InvalidConfigurationException> {
    let fragment: Arc<dyn Fragment> = Arc::new(TestFragment::new(options));
    Ok(fragment)
}

/// Test fragment.
// Java: src/test/java/com/google/devtools/build/lib/rules/LateBoundAliasTest.java:42 LateBoundAliasTest.TestFragment
#[derive(Debug)]
struct TestFragment;

impl TestFragment {
    // Java: src/test/java/com/google/devtools/build/lib/rules/LateBoundAliasTest.java:43 LateBoundAliasTest.TestFragment.<init>
    fn new(_build_options: &BuildOptions) -> TestFragment {
        TestFragment
    }
}

impl Fragment for TestFragment {
    fn fragment_class(&self) -> FragmentClass {
        &TEST_FRAGMENT
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The resolver name under which [`test_late_bound_default`] registers its resolver.
const TEST_LATE_BOUND_DEFAULT_RESOLVER: &str = "LateBoundAliasTest.TestLateBoundDefault";

/// `new TestLateBoundDefault()`: a label default of `TestFragment` (default value null) whose
/// `resolve` returns null.
// Java: src/test/java/com/google/devtools/build/lib/rules/LateBoundAliasTest.java:46 LateBoundAliasTest.TestLateBoundDefault
fn test_late_bound_default() -> Arc<LateBoundDefault> {
    // Java: src/test/java/com/google/devtools/build/lib/rules/LateBoundAliasTest.java:53 LateBoundAliasTest.TestLateBoundDefault.resolve
    register_resolver_for_testing(
        TEST_LATE_BOUND_DEFAULT_RESOLVER,
        Arc::new(|_rule, _attributes, _input| None),
    );
    Arc::new(
        LateBoundDefault::label_from_target_configuration(TEST_FRAGMENT.get_simple_name(), None)
            .with_resolver_name(TEST_LATE_BOUND_DEFAULT_RESOLVER),
    )
}

/// `MyTestRule`: `CommonAliasRule("test_rule_name", env -> new TestLateBoundDefault(),
/// TestFragment.class)`.
// Java: src/test/java/com/google/devtools/build/lib/rules/LateBoundAliasTest.java:58 LateBoundAliasTest.MyTestRule
struct MyTestRule;

impl RuleDefinition for MyTestRule {
    // Java: com/google/devtools/build/lib/rules/LateBoundAlias.java:115 LateBoundAlias.CommonAliasRule.build
    fn build(
        &self,
        builder: &mut RuleClassBuilder,
        _env: &dyn RuleDefinitionEnvironment,
    ) -> RuleClass {
        common_alias_rule_build(
            builder,
            test_late_bound_default(),
            TEST_FRAGMENT.get_simple_name(),
        )
    }

    // Java: com/google/devtools/build/lib/rules/LateBoundAlias.java:138 LateBoundAlias.AbstractAliasRule.getMetadata
    fn get_metadata(&self) -> RuleDefinitionMetadata {
        RuleDefinitionMetadata::builder("test_rule_name")
            .ancestors(&[NativeBuildRule::CLASS])
            .factory_class("LateBoundAlias")
    }

    fn definition_class(&self) -> String {
        "LateBoundAliasTest$MyTestRule".to_owned()
    }
}

impl NativeRuleDefinition for MyTestRule {
    fn create_factory(&self) -> Option<Arc<dyn RuleConfiguredTargetFactory>> {
        Some(Arc::new(LateBoundAlias))
    }
}

/// Java `BuildViewTestCase` with this class's `createRuleClassProvider()`.
// Java: src/test/java/com/google/devtools/build/lib/rules/LateBoundAliasTest.java:65 LateBoundAliasTest.createRuleClassProvider
fn new_test_case() -> BuildViewTestCase {
    let mut builder = ConfiguredRuleClassProviderBuilder::new();
    TestRuleClassProvider::add_standard_rules(&mut builder);
    builder.add_configuration_fragment(&TEST_FRAGMENT);
    builder.add_rule_definition(MyTestRule);
    let mut t = BuildViewTestCase::new();
    t.use_rule_class_provider(builder.build());
    t
}

// Java: src/test/java/com/google/devtools/build/lib/rules/LateBoundAliasTest.java:74 LateBoundAliasTest.testResolveNullTarget
#[test]
fn test_resolve_null_target() {
    let mut t = new_test_case();
    t.scratch.file("a/BUILD", &["test_rule_name(name='alias')"]);

    let alias: Option<ConfiguredTarget> = t.get_configured_target("//a:alias");

    assert!(alias.is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/rules/LateBoundAliasTest.java:83 LateBoundAliasTest.testNullTargetCanBeDependant
#[test]
fn test_null_target_can_be_dependant() {
    let mut t = new_test_case();
    t.scratch.file(
        "a/BUILD",
        &[r#"test_rule_name(name = "alias")

filegroup(
    name = "my_filegroup",
    srcs = [":alias"],
)
"#],
    );

    let my_filegroup = t.get_configured_target("//a:my_filegroup");

    assert!(my_filegroup.is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/rules/LateBoundAliasTest.java:101 LateBoundAliasTest.testNullTargetHasLateBoundAliasProvider
#[test]
fn test_null_target_has_late_bound_alias_provider() {
    let mut t = new_test_case();
    t.scratch.file("a/BUILD", &["test_rule_name(name='alias')"]);

    let alias = t.get_configured_target("//a:alias").expect("//a:alias");

    assert!(alias.get_provider::<LateBoundAliasProvider>().is_some());
}
