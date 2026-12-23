//! The rule class provider of the Java tests: `testutil/TestRuleClassProvider.java` with the
//! builder the tests hand to `useRuleClassProvider`, `analysis/util/MockRule.java`,
//! `MockRuleCustomBehavior.java`, `MockRuleDefaults.java` and
//! `testutil/UnknownRuleConfiguredTarget.java`.
//!
//! The builder and the provider set are `crate::rule_class_providers` (re-exported here).

use std::sync::Arc;
use std::sync::OnceLock;

use blaze_actions::actions::fail_action::FailAction;
use blaze_actions::analysis::actions::file_write_action::FileWriteAction;
use blaze_actions::analysis::runfiles::Runfiles;
use blaze_analysis::configured_rule_class_provider::{
    CreateConfiguredTargetError, RuleConfiguredTargetFactory,
};
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::info::freeze_native_info;
use blaze_analysis::platform::template_variable_info::TemplateVariableInfo;
use blaze_analysis::provider_map::TransitiveInfoProvider;
use blaze_analysis::providers::file_provider::RunfilesProvider;
use blaze_analysis::rule::{RuleConfiguredTargetBuilder, RuleContext, RuleErrorConsumer};
use blaze_cmdline::Label;
use blaze_collect::{NestedSetBuilder, Order};
use blaze_packages::attribute::{AttributeBuilder, AttributeMap, attr};
use blaze_packages::native_rules::base_rule_classes::{
    MakeVariableExpandingRule, NativeActionCreatingRule, NativeBuildRule,
};
use blaze_packages::native_rules::rule_class_provider::bazel_rule_class_provider_setup;
use blaze_packages::native_rules::{
    RuleDefinition, RuleDefinitionEnvironment, RuleDefinitionMetadata, exec_transition_factory,
    starlark_provider_wrapper_id, template_variable_info_id,
};
use blaze_packages::rule_class::declared_exec_group::ToolchainTypeRequirement;
use blaze_packages::rule_class::rule_class::{
    COMPATIBLE_ENVIRONMENT_ATTR, CONFIG_SETTING_DEPS_ATTRIBUTE, RESTRICTED_ENVIRONMENT_ATTR,
};
use blaze_packages::rule_class::{RuleClass, RuleClassBuilder, RuleClassType};
use blaze_packages::types::{AttrValue, FileTypeSet, Type};

pub use crate::rule_class_providers::{
    ConfiguredRuleClassProviderBuilder, FactoryClass, NativeRuleDefinition, RuleClassProviders,
    StarlarkBootstrap, TestNativeAspect,
};

// ---------------------------------------------------------------------------------------------
// TestRuleClassProvider
// ---------------------------------------------------------------------------------------------

/// Helper class to provide a RuleClassProvider for tests (Java `TestRuleClassProvider`).
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:62 TestRuleClassProvider
pub struct TestRuleClassProvider;

impl TestRuleClassProvider {
    /// Adds all the rule classes supported internally within the build tool to the given
    /// builder: `TestConstants.TEST_RULE_CLASS_PROVIDER` is `BazelRuleClassProvider`, whose
    /// `setup` runs on each part (the configuration part's fragments and options are Bazel's in
    /// `BazelRuleClassProvider::create_with`).
    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:69 TestRuleClassProvider.addStandardRules
    pub fn add_standard_rules(builder: &mut ConfiguredRuleClassProviderBuilder) {
        bazel_rule_class_provider_setup(builder.loading_builder());
        blaze_rules::register::register_factories(builder.analysis_builder());
        // Add the repository module for any unit tests that test local_repository behavior
        // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:69 TestRuleClassProvider.addStandardRules
        builder.add_starlark_bootstrap(Arc::new(
            blaze_repo_rules::registration::add_repository_module_toplevels,
        ));
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:83 TestRuleClassProvider.createRuleClassProvider
    fn create_rule_class_provider() -> RuleClassProviders {
        let mut builder = ConfiguredRuleClassProviderBuilder::new();
        Self::add_standard_rules(&mut builder);
        // TODO(b/174773026): Eliminate TestingDummyRule/MockToolchainRule from this class, push
        // them down into the tests that use them. It's better for tests to avoid spooky mocks at
        // a distance. If we eliminate it, TestRuleClassProvider probably doesn't need to exist
        // anymore.
        builder.add_rule_definition(TestingDummyRule);
        builder.add_rule_definition(MockToolchainRule);
        builder.build()
    }

    /// Returns a rule class provider (built once, as Java's static field).
    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:95 TestRuleClassProvider.getRuleClassProvider
    pub fn get_rule_class_provider() -> Arc<RuleClassProviders> {
        static RULE_CLASS_PROVIDER: OnceLock<Arc<RuleClassProviders>> = OnceLock::new();
        RULE_CLASS_PROVIDER
            .get_or_init(|| Arc::new(Self::create_rule_class_provider()))
            .clone()
    }

    /// Adds a few essential rules to a builder, such that it is usable but does not contain all
    /// the rule classes known to the production environment.
    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:109 TestRuleClassProvider.addMinimalRules
    ///
    /// PORT: each rule set's `init` is split over Blaze's three provider parts: the rule classes
    /// (blaze_packages), the factories and native aspects (blaze_rules), the fragments (here).
    /// Their other calls need nothing here: the trimming transition factories of CoreRules and
    /// ConfigRules are Blaze's default (`TrimmingTransitionFactory::Bazel`), and so are
    /// `setShouldInvalidateCacheForOptionDiff` and `setToolchainTaggedTrimmingTransition`.
    /// PORT: the Starlark environment keeps Bazel's toplevels (`RuleClassProviderRegistrations::
    /// bazel`; no repository module, as in Java), where Java's minimal provider has only the
    /// bootstraps of these three rule sets.
    pub fn add_minimal_rules(builder: &mut ConfiguredRuleClassProviderBuilder) {
        builder.use_minimal_configuration();
        builder
            .set_tools_repository(blaze_cmdline::repository_name::MAIN.clone())
            .set_runfiles_prefix("test")
            .set_prerequisite_validator(Arc::new(MinimalPrerequisiteValidator));
        // CoreRules.INSTANCE.init(builder)
        // Java: com/google/devtools/build/lib/rules/core/CoreRules.java:32 CoreRules.init
        builder
            .add_configuration_fragment(
                &blaze_build_config::fragments::test_configuration::TEST_CONFIGURATION,
            )
            .add_configuration_fragment(
                &blaze_build_config::fragments::coverage_configuration::COVERAGE_CONFIGURATION,
            );
        blaze_packages::native_rules::rule_class_provider::core_rules(builder.loading_builder());
        blaze_rules::rules_core::register(builder.analysis_builder());
        builder
            .add_configuration_options(&blaze_build_config::fragment_options_class::CORE_OPTIONS);
        // PlatformRules.INSTANCE.init(builder)
        // Java: com/google/devtools/build/lib/rules/platform/PlatformRules.java:34 PlatformRules.init
        builder.add_configuration_fragment(
            &blaze_build_config::fragments::platform_configuration::PLATFORM_CONFIGURATION,
        );
        blaze_packages::native_rules::rule_class_provider::platform_rules(
            builder.loading_builder(),
        );
        blaze_rules::platform::register(builder.analysis_builder());
        // ConfigRules.INSTANCE.init(builder)
        // Java: com/google/devtools/build/lib/rules/config/ConfigRules.java:37 ConfigRules.init
        blaze_packages::native_rules::rule_class_provider::config_rules(builder.loading_builder());
        builder.add_configuration_fragment(
            &blaze_build_config::fragments::config_feature_flag_configuration::CONFIG_FEATURE_FLAG_CONFIGURATION,
        );
        blaze_rules::config::register(builder.analysis_builder());
    }
}

/// The prerequisite validator of [`TestRuleClassProvider::add_minimal_rules`].
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:122 TestRuleClassProvider.MinimalPrerequisiteValidator
pub struct MinimalPrerequisiteValidator;

impl blaze_analysis::rule::rule_context::PrerequisiteValidator for MinimalPrerequisiteValidator {
    // Java: com/google/devtools/build/lib/analysis/CommonPrerequisiteValidator.java:48 CommonPrerequisiteValidator.validate
    fn validate(
        &self,
        context_builder: &blaze_analysis::rule::rule_context::RuleContextBuilder,
        prerequisite: &blaze_analysis::configured_target_and_data::ConfiguredTargetAndData,
        attribute: &blaze_packages::attribute::Attribute,
    ) {
        blaze_analysis::rule::common_prerequisite_validator::CommonPrerequisiteValidator::validate(
            self,
            context_builder,
            prerequisite,
            attribute,
        );
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:130 TestRuleClassProvider.MinimalPrerequisiteValidator.packageUnderExperimental
    fn package_under_experimental(
        &self,
        _package_identifier: &blaze_cmdline::PackageIdentifier,
    ) -> bool {
        false
    }
}

impl blaze_analysis::rule::common_prerequisite_validator::CommonPrerequisiteValidator
    for MinimalPrerequisiteValidator
{
    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:124 TestRuleClassProvider.MinimalPrerequisiteValidator.isSameLogicalPackage
    fn is_same_logical_package(
        &self,
        this_package: &blaze_cmdline::PackageIdentifier,
        prerequisite_package: &blaze_cmdline::PackageIdentifier,
    ) -> bool {
        this_package == prerequisite_package
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:135 TestRuleClassProvider.MinimalPrerequisiteValidator.checkVisibilityForExperimental
    fn check_visibility_for_experimental(
        &self,
        _context: &blaze_analysis::rule::rule_context::RuleContextBuilder,
    ) -> bool {
        // It does not matter whether we return true or false here if packageUnderExperimental
        // always returns false.
        true
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:142 TestRuleClassProvider.MinimalPrerequisiteValidator.allowExperimentalDeps
    fn allow_experimental_deps(
        &self,
        _context: &blaze_analysis::rule::rule_context::RuleContextBuilder,
    ) -> bool {
        // It does not matter whether we return true or false here if packageUnderExperimental
        // always returns false.
        false
    }
}

/// A dummy rule with some dummy attributes.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:150 TestRuleClassProvider.TestingDummyRule
pub struct TestingDummyRule;

impl RuleDefinition for TestingDummyRule {
    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:152 TestRuleClassProvider.TestingDummyRule.build
    fn build(
        &self,
        builder: &mut RuleClassBuilder,
        _env: &dyn RuleDefinitionEnvironment,
    ) -> RuleClass {
        builder
            .set_undocumented()
            .add(attr("srcs", Type::LabelList).allowed_file_types(FileTypeSet::AnyFile))
            .add(&attr("outs", Type::OutputList))
            .add(&attr("dummystrings", Type::StringList))
            .add(&attr("dummyinteger", Type::Integer))
            .build()
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:163 TestRuleClassProvider.TestingDummyRule.getMetadata
    fn get_metadata(&self) -> RuleDefinitionMetadata {
        RuleDefinitionMetadata::builder("testing_dummy_rule")
            .ancestors(&[NativeActionCreatingRule::CLASS])
            .factory_class(UNKNOWN_RULE_CONFIGURED_TARGET.name)
    }

    fn definition_class(&self) -> String {
        "TestRuleClassProvider$TestingDummyRule".to_owned()
    }
}

impl NativeRuleDefinition for TestingDummyRule {
    fn create_factory(&self) -> Option<Arc<dyn RuleConfiguredTargetFactory>> {
        Some((UNKNOWN_RULE_CONFIGURED_TARGET.new_instance)())
    }
}

/// Stub rule to test Make variable expansion.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:173 TestRuleClassProvider.MakeVariableTester
pub struct MakeVariableTester;

impl RuleConfiguredTargetFactory for MakeVariableTester {
    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:177 TestRuleClassProvider.MakeVariableTester.create
    fn create(
        &self,
        rule_context: &mut RuleContext,
    ) -> Result<Option<ConfiguredTarget>, CreateConfiguredTargetError> {
        let variables = rule_context
            .attributes()
            .get("variables", Type::StringDict)
            .and_then(|v| v.as_string_dict().cloned())
            .unwrap_or_default();
        let mut builder = RuleConfiguredTargetBuilder::new(rule_context);
        builder
            .set_files_to_build(NestedSetBuilder::empty_set(Order::STABLE_ORDER))
            .add_provider(RunfilesProvider::empty())
            // Location.BUILTIN
            .add_native_declared_provider(freeze_native_info(TemplateVariableInfo::new(
                variables, None,
            )));
        Ok(builder.build()?)
    }
}

/// Definition of a stub rule to test Make variable expansion.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:190 TestRuleClassProvider.MakeVariableTesterRule
pub struct MakeVariableTesterRule;

impl RuleDefinition for MakeVariableTesterRule {
    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:192 TestRuleClassProvider.MakeVariableTesterRule.build
    fn build(
        &self,
        builder: &mut RuleClassBuilder,
        _env: &dyn RuleDefinitionEnvironment,
    ) -> RuleClass {
        builder
            .advertise_starlark_provider(vec![template_variable_info_id()])
            .add(&attr("variables", Type::StringDict))
            .build()
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:201 TestRuleClassProvider.MakeVariableTesterRule.getMetadata
    fn get_metadata(&self) -> RuleDefinitionMetadata {
        RuleDefinitionMetadata::builder("make_variable_tester")
            .ancestors(&[NativeBuildRule::CLASS, MakeVariableExpandingRule::CLASS])
            .factory_class("MakeVariableTester")
    }

    fn definition_class(&self) -> String {
        "TestRuleClassProvider$MakeVariableTesterRule".to_owned()
    }
}

impl NativeRuleDefinition for MakeVariableTesterRule {
    fn create_factory(&self) -> Option<Arc<dyn RuleConfiguredTargetFactory>> {
        Some(Arc::new(MakeVariableTester))
    }
}

/// A mock rule that requires a toolchain.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:213 TestRuleClassProvider.MockToolchainRule
pub struct MockToolchainRule;

impl RuleDefinition for MockToolchainRule {
    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:216 TestRuleClassProvider.MockToolchainRule.build
    fn build(
        &self,
        builder: &mut RuleClassBuilder,
        _env: &dyn RuleDefinitionEnvironment,
    ) -> RuleClass {
        builder
            .requires_configuration_fragments(&["PlatformConfiguration"])
            .add_toolchain_types([ToolchainTypeRequirement::create(
                Label::parse_canonical_unchecked("//toolchain:test_toolchain"),
            )])
            .build()
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:225 TestRuleClassProvider.MockToolchainRule.getMetadata
    fn get_metadata(&self) -> RuleDefinitionMetadata {
        RuleDefinitionMetadata::builder("mock_toolchain_rule")
            .factory_class(UNKNOWN_RULE_CONFIGURED_TARGET.name)
            .ancestors(&[NativeActionCreatingRule::CLASS])
    }

    fn definition_class(&self) -> String {
        "TestRuleClassProvider$MockToolchainRule".to_owned()
    }
}

impl NativeRuleDefinition for MockToolchainRule {
    fn create_factory(&self) -> Option<Arc<dyn RuleConfiguredTargetFactory>> {
        Some((UNKNOWN_RULE_CONFIGURED_TARGET.new_instance)())
    }
}

/// A simple provider for testing.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:235 TestRuleClassProvider.FooProvider
#[derive(Debug)]
pub struct FooProvider;

impl TransitiveInfoProvider for FooProvider {
    fn java_class_name(&self) -> &'static str {
        "FooProvider"
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

// Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:237 TestRuleClassProvider.FAKE_LABEL
const FAKE_LABEL: &str = "//fake/label.bzl";

/// Definition of a rule that advertises a native provider that it does not return.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:244 TestRuleClassProvider.LiarRuleWithNativeProvider
pub struct LiarRuleWithNativeProvider;

impl RuleDefinition for LiarRuleWithNativeProvider {
    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:246 TestRuleClassProvider.LiarRuleWithNativeProvider.build
    fn build(
        &self,
        builder: &mut RuleClassBuilder,
        _env: &dyn RuleDefinitionEnvironment,
    ) -> RuleClass {
        builder.advertise_provider(&["FooProvider"]).build()
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:251 TestRuleClassProvider.LiarRuleWithNativeProvider.getMetadata
    fn get_metadata(&self) -> RuleDefinitionMetadata {
        RuleDefinitionMetadata::builder("liar_rule_with_native_provider")
            .ancestors(&[NativeBuildRule::CLASS])
            .factory_class(UNKNOWN_RULE_CONFIGURED_TARGET.name)
    }

    fn definition_class(&self) -> String {
        "TestRuleClassProvider$LiarRuleWithNativeProvider".to_owned()
    }
}

impl NativeRuleDefinition for LiarRuleWithNativeProvider {
    fn create_factory(&self) -> Option<Arc<dyn RuleConfiguredTargetFactory>> {
        Some((UNKNOWN_RULE_CONFIGURED_TARGET.new_instance)())
    }
}

/// Definition of a rule that advertises a Starlark provider that it does not return.
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:261 TestRuleClassProvider.LiarRuleWithStarlarkProvider
pub struct LiarRuleWithStarlarkProvider;

impl RuleDefinition for LiarRuleWithStarlarkProvider {
    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:263 TestRuleClassProvider.LiarRuleWithStarlarkProvider.build
    fn build(
        &self,
        builder: &mut RuleClassBuilder,
        _env: &dyn RuleDefinitionEnvironment,
    ) -> RuleClass {
        // Java: TestRuleClassProvider.STARLARK_P1 (StarlarkProvider.Key(keyForBuild(FAKE_LABEL),
        // "STARLARK_P1")).
        builder
            .advertise_starlark_provider(vec![starlark_provider_wrapper_id(
                FAKE_LABEL,
                "STARLARK_P1",
            )])
            .build()
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:268 TestRuleClassProvider.LiarRuleWithStarlarkProvider.getMetadata
    fn get_metadata(&self) -> RuleDefinitionMetadata {
        RuleDefinitionMetadata::builder("liar_rule_with_starlark_provider")
            .ancestors(&[NativeBuildRule::CLASS])
            .factory_class(UNKNOWN_RULE_CONFIGURED_TARGET.name)
    }

    fn definition_class(&self) -> String {
        "TestRuleClassProvider$LiarRuleWithStarlarkProvider".to_owned()
    }
}

impl NativeRuleDefinition for LiarRuleWithStarlarkProvider {
    fn create_factory(&self) -> Option<Arc<dyn RuleConfiguredTargetFactory>> {
        Some((UNKNOWN_RULE_CONFIGURED_TARGET.new_instance)())
    }
}

// ---------------------------------------------------------------------------------------------
// UnknownRuleConfiguredTarget
// ---------------------------------------------------------------------------------------------

/// A configured target factory for rules that cannot be built: a warning and a failing action.
// Java: src/test/java/com/google/devtools/build/lib/testutil/UnknownRuleConfiguredTarget.java:37 UnknownRuleConfiguredTarget
pub struct UnknownRuleConfiguredTarget;

fn new_unknown_rule_configured_target() -> Arc<dyn RuleConfiguredTargetFactory> {
    Arc::new(UnknownRuleConfiguredTarget)
}

/// `UnknownRuleConfiguredTarget.class`.
pub const UNKNOWN_RULE_CONFIGURED_TARGET: FactoryClass = FactoryClass {
    name: "UnknownRuleConfiguredTarget",
    new_instance: new_unknown_rule_configured_target,
};

impl RuleConfiguredTargetFactory for UnknownRuleConfiguredTarget {
    // Java: src/test/java/com/google/devtools/build/lib/testutil/UnknownRuleConfiguredTarget.java:41 UnknownRuleConfiguredTarget.create
    fn create(
        &self,
        context: &mut RuleContext,
    ) -> Result<Option<ConfiguredTarget>, CreateConfiguredTargetError> {
        let rule = context.get_rule().clone();
        context.rule_warning(&format!("cannot build {} rules", rule.get_rule_class()));
        let output_artifacts = context.get_output_artifacts();
        let files_to_build = if output_artifacts.is_empty() {
            NestedSetBuilder::wrap(Order::STABLE_ORDER, [context.create_output_artifact()])
        } else {
            NestedSetBuilder::wrap(Order::STABLE_ORDER, output_artifacts)
        };
        context.register_action(Arc::new(FailAction::new(
            context.get_action_owner(),
            files_to_build.to_list().iter().cloned(),
            &format!(
                "cannot build {} rules such as {}",
                rule.get_rule_class(),
                rule.get_label()
            ),
            blaze_protos::failure_details::fail_action::Code::FailActionUnknown,
        )));
        let mut builder = RuleConfiguredTargetBuilder::new(context);
        builder
            .set_files_to_build(files_to_build)
            .add_provider(RunfilesProvider::simple(Runfiles::empty()));
        Ok(builder.build()?)
    }
}

// ---------------------------------------------------------------------------------------------
// MockRule, MockRuleCustomBehavior, MockRuleDefaults
// ---------------------------------------------------------------------------------------------

/// Java `MockRuleCustomBehavior`: customizes the rule class builder of a mock rule.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRuleCustomBehavior.java:25 MockRuleCustomBehavior
pub type MockRuleCustomBehavior =
    Arc<dyn Fn(&mut RuleClassBuilder, &dyn RuleDefinitionEnvironment) + Send + Sync>;

/// Java `MockRuleCustomBehavior.CustomAttributes`: adds the attributes.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRuleCustomBehavior.java:37 MockRuleCustomBehavior.CustomAttributes
pub fn custom_attributes(attributes: Vec<AttributeBuilder>) -> MockRuleCustomBehavior {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRuleCustomBehavior.java:45 MockRuleCustomBehavior.CustomAttributes.customize
    Arc::new(move |builder, _env| {
        for attribute in &attributes {
            builder.add(attribute);
        }
    })
}

/// Container for the desired name and custom settings for this rule class (Java
/// `MockRule.State`).
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:104 MockRule.State
#[derive(Clone)]
pub struct MockRuleState {
    name: String,
    custom_behavior: MockRuleCustomBehavior,
    factory: FactoryClass,
    /// The definition classes of the ancestors.
    ancestors: Vec<String>,
    type_: RuleClassType,
}

/// Java `MockRule.State.Builder`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:129 MockRule.State.Builder
#[derive(Clone)]
pub struct MockRuleStateBuilder {
    factory: FactoryClass,
    ancestors: Vec<String>,
    type_: RuleClassType,
}

impl Default for MockRuleStateBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl MockRuleStateBuilder {
    pub fn new() -> Self {
        MockRuleStateBuilder {
            // The default RuleConfiguredTargetFactory for this rule class.
            // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:112 MockRule.State.DEFAULT_FACTORY
            factory: DEFAULT_CONFIGURED_TARGET_FACTORY,
            // The default RuleDefinition for this rule class.
            // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:115 MockRule.State.DEFAULT_ANCESTORS
            ancestors: Vec::new(),
            type_: RuleClassType::Normal,
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:107 MockRule.State.Builder.factory
    pub fn factory(mut self, factory: FactoryClass) -> Self {
        self.factory = factory;
        self
    }

    /// The ancestors' definition classes.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:141 MockRule.State.Builder.ancestor
    pub fn ancestor(mut self, ancestors: &[&str]) -> Self {
        self.ancestors = ancestors.iter().map(|a| (*a).to_owned()).collect();
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:109 MockRule.State.Builder.type
    pub fn type_(mut self, type_: RuleClassType) -> Self {
        self.type_ = type_;
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:152 MockRule.State.Builder.define
    pub fn define(self, rule_class_name: &str, attributes: Vec<AttributeBuilder>) -> MockRuleState {
        self.build(rule_class_name, custom_attributes(attributes))
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:152 MockRule.State.Builder.define
    pub fn define_custom(
        self,
        rule_class_name: &str,
        custom_behavior: MockRuleCustomBehavior,
    ) -> MockRuleState {
        self.build(rule_class_name, custom_behavior)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:161 MockRule.State.Builder.build
    fn build(
        self,
        rule_class_name: &str,
        custom_behavior: MockRuleCustomBehavior,
    ) -> MockRuleState {
        MockRuleState {
            name: rule_class_name.to_owned(),
            custom_behavior,
            factory: self.factory,
            ancestors: self.ancestors,
            type_: self.type_,
        }
    }
}

/// Provides a simple way to define a mock rule (Java `MockRule`, a functional interface whose
/// one method returns the rule's [`MockRuleState`]; Java's tests write it as a lambda).
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:95 MockRule
#[derive(Clone)]
pub struct MockRule {
    define: Arc<dyn Fn() -> MockRuleState + Send + Sync>,
}

impl MockRule {
    /// A mock rule from its `define()` (Java: the lambda `() -> MockRule.define(...)`).
    pub fn new(define: impl Fn() -> MockRuleState + Send + Sync + 'static) -> MockRule {
        MockRule {
            define: Arc::new(define),
        }
    }

    /// Sets a custom configured target factory for this mock rule.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:119 MockRule.factory
    pub fn factory(factory: FactoryClass) -> MockRuleStateBuilder {
        MockRuleStateBuilder::new().factory(factory)
    }

    /// Sets a custom ancestor rule definition for this mock rule.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:141 MockRule.ancestor
    pub fn ancestor(ancestors: &[&str]) -> MockRuleStateBuilder {
        MockRuleStateBuilder::new().ancestor(ancestors)
    }

    /// Returns a new state for this rule class with custom attributes.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:152 MockRule.define
    pub fn define(rule_class_name: &str, attributes: Vec<AttributeBuilder>) -> MockRuleState {
        MockRuleStateBuilder::new().define(rule_class_name, attributes)
    }

    /// Returns a new state for this rule class with arbitrary custom behavior.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:152 MockRule.define
    pub fn define_custom(
        rule_class_name: &str,
        custom_behavior: MockRuleCustomBehavior,
    ) -> MockRuleState {
        MockRuleStateBuilder::new().define_custom(rule_class_name, custom_behavior)
    }

    /// The rule's state (Java's one abstract method, `define()`).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:157 MockRule.define
    pub fn state(&self) -> MockRuleState {
        (self.define)()
    }
}

impl RuleDefinition for MockRule {
    /// Builds out this rule with default attributes Blaze expects of all rules
    /// ([`default_attributes`]) plus the custom attributes defined by this implementation's
    /// state.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:161 MockRule.build
    fn build(
        &self,
        builder: &mut RuleClassBuilder,
        environment: &dyn RuleDefinitionEnvironment,
    ) -> RuleClass {
        let state = self.state();
        if state.ancestors.is_empty() {
            for attribute in default_attributes() {
                builder.add(&attribute);
            }
        }
        (state.custom_behavior)(builder, environment);
        builder.build()
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:241 MockRule.getMetadata
    fn get_metadata(&self) -> RuleDefinitionMetadata {
        let state = self.state();
        let ancestors: Vec<&str> = state.ancestors.iter().map(String::as_str).collect();
        RuleDefinitionMetadata::builder(&state.name)
            .type_(state.type_)
            .factory_class(state.factory.name)
            .ancestors(&ancestors)
    }

    /// Java: the lambda's class, one per mock rule.
    fn definition_class(&self) -> String {
        format!("MockRule:{}", self.state().name)
    }
}

impl NativeRuleDefinition for MockRule {
    fn create_factory(&self) -> Option<Arc<dyn RuleConfiguredTargetFactory>> {
        Some((self.state().factory.new_instance)())
    }
}

/// An attribute builder from a configuring closure (Java's chained `attr(...)...` expression).
pub fn attribute(
    name: &str,
    type_: Type,
    configure: impl FnOnce(&mut AttributeBuilder),
) -> AttributeBuilder {
    let mut builder = attr(name, type_);
    configure(&mut builder);
    builder
}

/// Java `MockRuleDefaults.DEPS_ATTRIBUTE`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRuleDefaults.java:52 MockRuleDefaults.DEPS_ATTRIBUTE
pub fn deps_attribute() -> AttributeBuilder {
    attribute("deps", Type::LabelList, |a| {
        a.allowed_file_types(FileTypeSet::NoFile);
    })
}

/// Java `MockRuleDefaults.DEFAULT_ATTRIBUTES`: the attributes Blaze expects of all rules.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRuleDefaults.java:60 MockRuleDefaults.DEFAULT_ATTRIBUTES
pub fn default_attributes() -> Vec<AttributeBuilder> {
    vec![
        attribute("testonly", Type::Boolean, |a| {
            a.nonconfigurable("test")
                .value(Some(AttrValue::Bool(false)));
        }),
        attribute("deprecation", Type::String, |a| {
            a.nonconfigurable("test").value(None);
        }),
        attribute("tags", Type::StringList, |a| {
            a.nonconfigurable("test");
        }),
        attribute("visibility", Type::NodepLabelList, |a| {
            a.order_independent()
                .cfg(exec_transition_factory())
                .nonconfigurable("test");
        }),
        attribute(COMPATIBLE_ENVIRONMENT_ATTR, Type::LabelList, |a| {
            a.allowed_file_types(FileTypeSet::NoFile)
                .dont_check_constraints();
        }),
        attribute(RESTRICTED_ENVIRONMENT_ATTR, Type::LabelList, |a| {
            a.allowed_file_types(FileTypeSet::NoFile)
                .dont_check_constraints();
        }),
        attribute(CONFIG_SETTING_DEPS_ATTRIBUTE, Type::LabelList, |a| {
            a.nonconfigurable("stores configurability keys");
        }),
    ]
}

/// The default configured target factory of mock rules: an empty file for each output.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRuleDefaults.java:83 MockRuleDefaults.DefaultConfiguredTargetFactory
pub struct DefaultConfiguredTargetFactory;

fn new_default_configured_target_factory() -> Arc<dyn RuleConfiguredTargetFactory> {
    Arc::new(DefaultConfiguredTargetFactory)
}

/// `MockRuleDefaults.DefaultConfiguredTargetFactory.class`.
pub const DEFAULT_CONFIGURED_TARGET_FACTORY: FactoryClass = FactoryClass {
    name: "DefaultConfiguredTargetFactory",
    new_instance: new_default_configured_target_factory,
};

impl RuleConfiguredTargetFactory for DefaultConfiguredTargetFactory {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRuleDefaults.java:86 MockRuleDefaults.DefaultConfiguredTargetFactory.create
    fn create(
        &self,
        rule_context: &mut RuleContext,
    ) -> Result<Option<ConfiguredTarget>, CreateConfiguredTargetError> {
        let output_artifacts = rule_context.get_output_artifacts();
        let files_to_build = NestedSetBuilder::wrap(Order::STABLE_ORDER, output_artifacts.clone());
        for artifact in output_artifacts {
            rule_context.register_action(Arc::new(FileWriteAction::create_empty_with_inputs(
                rule_context.get_action_owner(),
                NestedSetBuilder::empty_set(Order::STABLE_ORDER),
                artifact,
            )));
        }
        let mut builder = RuleConfiguredTargetBuilder::new(rule_context);
        builder
            .set_files_to_build(files_to_build)
            .set_runfiles_support(None, None)
            .add_provider(RunfilesProvider::simple(Runfiles::empty()));
        Ok(builder.build()?)
    }
}

#[cfg(test)]
mod minimal_rules_tests {
    use super::*;
    use blaze_build_config::build_configuration_value::GlobalStateProvider;

    /// Blaze's own test (no Java counterpart; Java's only user is BuiltinsInjectionTest): the
    /// provider `addMinimalRules` makes has the rule classes of CoreRules, PlatformRules and
    /// ConfigRules only, the main repository as its tools repository, the runfiles prefix
    /// `test` on every part, and a prerequisite validator.
    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:109 TestRuleClassProvider.addMinimalRules
    #[test]
    fn add_minimal_rules_has_only_the_three_rule_sets() {
        let mut builder = ConfiguredRuleClassProviderBuilder::new();
        TestRuleClassProvider::add_minimal_rules(&mut builder);
        let providers = builder.build();
        let rule_classes = providers.loading.get_rule_class_map();
        for name in [
            "config_setting",
            "config_feature_flag",
            "constraint_setting",
            "constraint_value",
            "platform",
            "toolchain",
        ] {
            assert!(rule_classes.contains_key(name), "{name} missing");
        }
        for name in ["cc_library", "filegroup", "genrule", "alias"] {
            assert!(!rule_classes.contains_key(name), "{name} present");
        }
        assert_eq!(providers.loading.get_runfiles_prefix(), Some("test"));
        assert_eq!(
            providers.loading.get_tools_repository(),
            &*blaze_cmdline::repository_name::MAIN
        );
        assert_eq!(
            providers.analysis.tools_repository,
            *blaze_cmdline::repository_name::MAIN
        );
        assert_eq!(providers.configuration.get_runfiles_prefix(), "test");
        assert!(providers.analysis.get_prerequisite_validator().is_some());
    }
}
