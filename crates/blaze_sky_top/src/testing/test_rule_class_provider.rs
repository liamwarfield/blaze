//! The rule class provider of the Java tests: `testutil/TestRuleClassProvider.java` with the
//! builder the tests hand to `useRuleClassProvider`, `analysis/util/MockRule.java`,
//! `MockRuleCustomBehavior.java`, `MockRuleDefaults.java` and
//! `testutil/UnknownRuleConfiguredTarget.java`.
//!
//! Java's `ConfiguredRuleClassProvider` is one object; Blaze has three parts: the loading
//! provider (`blaze_packages` `RuleClassProvider`: rule classes), the analysis provider
//! (`blaze_analysis` `ConfiguredRuleClassProvider`: configured target factories and native
//! aspects) and the configuration provider (`blaze_build_config` `BazelRuleClassProvider`:
//! fragments and options). [`ConfiguredRuleClassProviderBuilder`] fills all three with Java's
//! builder calls and builds the bundle the executor takes ([`RuleClassProviders`]).

use std::sync::Arc;
use std::sync::OnceLock;

use blaze_actions::actions::fail_action::FailAction;
use blaze_actions::analysis::actions::file_write_action::FileWriteAction;
use blaze_actions::analysis::runfiles::Runfiles;
use blaze_analysis::configured_aspect_factory::ConfiguredAspectFactory;
use blaze_analysis::configured_rule_class_provider::{
    ConfiguredRuleClassProvider, ConfiguredRuleClassProviderBuilder as AnalysisProviderBuilder,
    CreateConfiguredTargetError, RuleConfiguredTargetFactory,
};
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::info::freeze_native_info;
use blaze_analysis::platform::template_variable_info::TemplateVariableInfo;
use blaze_analysis::provider_map::TransitiveInfoProvider;
use blaze_analysis::providers::file_provider::RunfilesProvider;
use blaze_analysis::rule::{RuleConfiguredTargetBuilder, RuleContext, RuleErrorConsumer};
use blaze_build_config::bazel_rule_class_provider::BazelRuleClassProvider;
use blaze_build_config::fragment::FragmentClass;
use blaze_build_config::fragment_options_class::FragmentOptionsClass;
use blaze_cmdline::Label;
use blaze_collect::{NestedSetBuilder, Order};
use blaze_packages::aspect::NativeAspectClass;
use blaze_packages::attribute::{AttributeBuilder, AttributeMap, attr};
use blaze_packages::native_rules::base_rule_classes::{
    MakeVariableExpandingRule, NativeActionCreatingRule, NativeBuildRule,
};
use blaze_packages::native_rules::rule_class_provider::{
    RuleClassProviderBuilder, bazel_rule_class_provider_setup,
};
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

pub use crate::skyframe_executor::RuleClassProviders;

// ---------------------------------------------------------------------------------------------
// The builder (Java `ConfiguredRuleClassProvider.Builder`, as the tests use it).
// ---------------------------------------------------------------------------------------------

/// A native configured target factory class (Java `Class<? extends
/// RuleConfiguredTargetFactory>`): its simple name, which the rule class names, and its no-arg
/// constructor, which `ConfiguredRuleClassProvider.Builder.createFactory` calls reflectively.
#[derive(Clone, Copy)]
pub struct FactoryClass {
    pub name: &'static str,
    pub new_instance: fn() -> Arc<dyn RuleConfiguredTargetFactory>,
}

/// A rule definition of the tests: a [`RuleDefinition`] whose metadata names a factory class,
/// with that class's instance (Java's reflective `createFactory`).
pub trait NativeRuleDefinition: RuleDefinition {
    /// The instance of `get_metadata().factory_class` (`None` for an abstract rule).
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:507 ConfiguredRuleClassProvider.Builder.createFactory
    fn create_factory(&self) -> Option<Arc<dyn RuleConfiguredTargetFactory>>;
}

/// A native aspect class that is also its configured aspect factory (Java's native aspect
/// classes of the tests implement both).
pub trait TestNativeAspect: NativeAspectClass + ConfiguredAspectFactory {}
impl<A: NativeAspectClass + ConfiguredAspectFactory> TestNativeAspect for A {}

/// Any rule definition of the tests (Java `RuleDefinition... rules`).
impl RuleDefinition for Box<dyn NativeRuleDefinition> {
    fn build(
        &self,
        builder: &mut RuleClassBuilder,
        env: &dyn RuleDefinitionEnvironment,
    ) -> RuleClass {
        (**self).build(builder, env)
    }

    fn get_metadata(&self) -> RuleDefinitionMetadata {
        (**self).get_metadata()
    }

    fn definition_class(&self) -> String {
        (**self).definition_class()
    }
}

impl NativeRuleDefinition for Box<dyn NativeRuleDefinition> {
    fn create_factory(&self) -> Option<Arc<dyn RuleConfiguredTargetFactory>> {
        (**self).create_factory()
    }
}

/// Java `ConfiguredRuleClassProvider.Builder`, over Blaze's three provider parts.
// Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:141 ConfiguredRuleClassProvider.Builder
pub struct ConfiguredRuleClassProviderBuilder {
    loading: RuleClassProviderBuilder,
    analysis: AnalysisProviderBuilder,
    /// `addConfigurationFragment` calls beyond Bazel's.
    configuration_fragments: Vec<FragmentClass>,
    /// `addConfigurationOptions` calls beyond Bazel's.
    configuration_options: Vec<FragmentOptionsClass>,
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:164 ConfiguredRuleClassProvider.Builder.starlarkAccessibleTopLevels
    bzl_toplevels: Vec<(String, blaze_packages::builtins::EnvEntry)>,
}

impl Default for ConfiguredRuleClassProviderBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl ConfiguredRuleClassProviderBuilder {
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:141 ConfiguredRuleClassProvider.Builder.<init>
    pub fn new() -> Self {
        ConfiguredRuleClassProviderBuilder {
            loading: RuleClassProviderBuilder::new(),
            analysis: ConfiguredRuleClassProvider::builder(),
            configuration_fragments: Vec::new(),
            configuration_options: Vec::new(),
            bzl_toplevels: Vec::new(),
        }
    }

    /// Registers a rule definition and its factory.
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:260 ConfiguredRuleClassProvider.Builder.addRuleDefinition
    pub fn add_rule_definition(
        &mut self,
        rule_definition: impl NativeRuleDefinition + 'static,
    ) -> &mut Self {
        if let (Some(name), Some(factory)) = (
            rule_definition.get_metadata().factory_class,
            rule_definition.create_factory(),
        ) {
            self.analysis.add_factory(name, factory);
        }
        self.loading.add_rule_definition(rule_definition);
        self
    }

    /// Adds a native aspect class, which is also its configured aspect factory.
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:272 ConfiguredRuleClassProvider.Builder.addNativeAspectClass
    pub fn add_native_aspect_class(&mut self, aspect: Arc<dyn TestNativeAspect>) -> &mut Self {
        let aspect_class: Arc<dyn NativeAspectClass> = aspect.clone();
        let factory: Arc<dyn ConfiguredAspectFactory> = aspect;
        self.analysis.add_native_aspect_class(aspect_class, factory);
        self
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:284 ConfiguredRuleClassProvider.Builder.addConfigurationFragment
    pub fn add_configuration_fragment(&mut self, fragment: FragmentClass) -> &mut Self {
        self.configuration_fragments.push(fragment);
        self
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:296 ConfiguredRuleClassProvider.Builder.addConfigurationOptions
    pub fn add_configuration_options(&mut self, options: FragmentOptionsClass) -> &mut Self {
        self.configuration_options.push(options);
        self
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:331 ConfiguredRuleClassProvider.Builder.addBzlToplevel
    pub fn add_bzl_toplevel(
        &mut self,
        name: &str,
        object: blaze_packages::builtins::EnvEntry,
    ) -> &mut Self {
        self.bzl_toplevels.push((name.to_owned(), object));
        self
    }

    /// The loading part, for Bazel's own rule sets.
    pub fn loading_builder(&mut self) -> &mut RuleClassProviderBuilder {
        &mut self.loading
    }

    /// The analysis part, for Bazel's own factories.
    pub fn analysis_builder(&mut self) -> &mut AnalysisProviderBuilder {
        &mut self.analysis
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:525 ConfiguredRuleClassProvider.Builder.build
    pub fn build(self) -> RuleClassProviders {
        RuleClassProviders {
            loading: Arc::new(self.loading.build()),
            analysis: Arc::new(self.analysis.build()),
            configuration: Arc::new(BazelRuleClassProvider::create_with(
                self.configuration_fragments,
                self.configuration_options,
            )),
            bzl_toplevels: self.bzl_toplevels,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// TestRuleClassProvider
// ---------------------------------------------------------------------------------------------

/// Helper class to provide a RuleClassProvider for tests (Java `TestRuleClassProvider`).
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:63 TestRuleClassProvider
pub struct TestRuleClassProvider;

impl TestRuleClassProvider {
    /// Adds all the rule classes supported internally within the build tool to the given
    /// builder: `TestConstants.TEST_RULE_CLASS_PROVIDER` is `BazelRuleClassProvider`, whose
    /// `setup` runs on each part (the configuration part's fragments and options are Bazel's in
    /// `BazelRuleClassProvider::create_with`).
    // PORT: skipped, `addStarlarkBootstrap(new RepositoryBootstrap(new StarlarkRepositoryModule()))`: the executor's Starlark environment always has the repository module's symbols (blaze_repo_rules registration add_repository_module_toplevels, in skyframe_executor.rs): TestRuleClassProvider.addStandardRules
    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:70 TestRuleClassProvider.addStandardRules
    pub fn add_standard_rules(builder: &mut ConfiguredRuleClassProviderBuilder) {
        bazel_rule_class_provider_setup(builder.loading_builder());
        blaze_rules::register::register_factories(builder.analysis_builder());
    }

    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:84 TestRuleClassProvider.createRuleClassProvider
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
    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:96 TestRuleClassProvider.getRuleClassProvider
    pub fn get_rule_class_provider() -> Arc<RuleClassProviders> {
        static RULE_CLASS_PROVIDER: OnceLock<Arc<RuleClassProviders>> = OnceLock::new();
        RULE_CLASS_PROVIDER
            .get_or_init(|| Arc::new(Self::create_rule_class_provider()))
            .clone()
    }

    /// Adds a few essential rules to a builder, such that it is usable but does not contain all
    /// the rule classes known to the production environment.
    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:111 TestRuleClassProvider.addMinimalRules
    pub fn add_minimal_rules(_builder: &mut ConfiguredRuleClassProviderBuilder) {
        // Needs `CoreRules.init`, `PlatformRules.init` and `ConfigRules.init` on their own
        // (private in blaze_packages rule_class_provider.rs) and a provider with
        // `setPrerequisiteValidator(new MinimalPrerequisiteValidator())`.
        blaze_util::unported!("TestRuleClassProvider.addMinimalRules");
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
    // Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:175 TestRuleClassProvider.MakeVariableTester.create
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
// Java: src/test/java/com/google/devtools/build/lib/testutil/TestRuleClassProvider.java:214 TestRuleClassProvider.MockToolchainRule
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
// Java: src/test/java/com/google/devtools/build/lib/testutil/UnknownRuleConfiguredTarget.java:39 UnknownRuleConfiguredTarget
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
    // Java: src/test/java/com/google/devtools/build/lib/testutil/UnknownRuleConfiguredTarget.java:42 UnknownRuleConfiguredTarget.create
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
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRuleCustomBehavior.java:22 MockRuleCustomBehavior
pub type MockRuleCustomBehavior =
    Arc<dyn Fn(&mut RuleClassBuilder, &dyn RuleDefinitionEnvironment) + Send + Sync>;

/// Java `MockRuleCustomBehavior.CustomAttributes`: adds the attributes.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRuleCustomBehavior.java:33 MockRuleCustomBehavior.CustomAttributes
pub fn custom_attributes(attributes: Vec<AttributeBuilder>) -> MockRuleCustomBehavior {
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRuleCustomBehavior.java:40 MockRuleCustomBehavior.CustomAttributes.customize
    Arc::new(move |builder, _env| {
        for attribute in &attributes {
            builder.add(attribute);
        }
    })
}

/// Container for the desired name and custom settings for this rule class (Java
/// `MockRule.State`).
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:52 MockRule.State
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
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:76 MockRule.State.Builder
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
            // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:60 MockRule.State.DEFAULT_FACTORY
            factory: DEFAULT_CONFIGURED_TARGET_FACTORY,
            // The default RuleDefinition for this rule class.
            // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:63 MockRule.State.DEFAULT_ANCESTORS
            ancestors: Vec::new(),
            type_: RuleClassType::Normal,
        }
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:81 MockRule.State.Builder.factory
    pub fn factory(mut self, factory: FactoryClass) -> Self {
        self.factory = factory;
        self
    }

    /// The ancestors' definition classes.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:87 MockRule.State.Builder.ancestor
    pub fn ancestor(mut self, ancestors: &[&str]) -> Self {
        self.ancestors = ancestors.iter().map(|a| (*a).to_owned()).collect();
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:93 MockRule.State.Builder.type
    pub fn type_(mut self, type_: RuleClassType) -> Self {
        self.type_ = type_;
        self
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:98 MockRule.State.Builder.define
    pub fn define(self, rule_class_name: &str, attributes: Vec<AttributeBuilder>) -> MockRuleState {
        self.build(rule_class_name, custom_attributes(attributes))
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:103 MockRule.State.Builder.define
    pub fn define_custom(
        self,
        rule_class_name: &str,
        custom_behavior: MockRuleCustomBehavior,
    ) -> MockRuleState {
        self.build(rule_class_name, custom_behavior)
    }

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:107 MockRule.State.Builder.build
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
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:48 MockRule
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
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:117 MockRule.factory
    pub fn factory(factory: FactoryClass) -> MockRuleStateBuilder {
        MockRuleStateBuilder::new().factory(factory)
    }

    /// Sets a custom ancestor rule definition for this mock rule.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:126 MockRule.ancestor
    pub fn ancestor(ancestors: &[&str]) -> MockRuleStateBuilder {
        MockRuleStateBuilder::new().ancestor(ancestors)
    }

    /// Returns a new state for this rule class with custom attributes.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:139 MockRule.define
    pub fn define(rule_class_name: &str, attributes: Vec<AttributeBuilder>) -> MockRuleState {
        MockRuleStateBuilder::new().define(rule_class_name, attributes)
    }

    /// Returns a new state for this rule class with arbitrary custom behavior.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:153 MockRule.define
    pub fn define_custom(
        rule_class_name: &str,
        custom_behavior: MockRuleCustomBehavior,
    ) -> MockRuleState {
        MockRuleStateBuilder::new().define_custom(rule_class_name, custom_behavior)
    }

    /// The rule's state (Java's one abstract method, `define()`).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:161 MockRule.define
    pub fn state(&self) -> MockRuleState {
        (self.define)()
    }
}

impl RuleDefinition for MockRule {
    /// Builds out this rule with default attributes Blaze expects of all rules
    /// ([`default_attributes`]) plus the custom attributes defined by this implementation's
    /// state.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:172 MockRule.build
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

    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRule.java:188 MockRule.getMetadata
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
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRuleDefaults.java:47 MockRuleDefaults.DEPS_ATTRIBUTE
pub fn deps_attribute() -> AttributeBuilder {
    attribute("deps", Type::LabelList, |a| {
        a.allowed_file_types(FileTypeSet::NoFile);
    })
}

/// Java `MockRuleDefaults.DEFAULT_ATTRIBUTES`: the attributes Blaze expects of all rules.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRuleDefaults.java:54 MockRuleDefaults.DEFAULT_ATTRIBUTES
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
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRuleDefaults.java:78 MockRuleDefaults.DefaultConfiguredTargetFactory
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
    // Java: src/test/java/com/google/devtools/build/lib/analysis/util/MockRuleDefaults.java:80 MockRuleDefaults.DefaultConfiguredTargetFactory.create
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
