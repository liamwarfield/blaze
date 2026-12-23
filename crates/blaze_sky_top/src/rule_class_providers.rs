//! Java's `ConfiguredRuleClassProvider` and its builder over Blaze's three provider parts: the
//! loading provider (`blaze_packages` `RuleClassProvider`: rule classes), the analysis provider
//! (`blaze_analysis` `ConfiguredRuleClassProvider`: configured target factories and native
//! aspects) and the configuration provider (`blaze_build_config` `BazelRuleClassProvider`:
//! fragments and options). [`ConfiguredRuleClassProviderBuilder`] fills all three with Java's
//! builder calls and builds the bundle the executor takes ([`RuleClassProviders`]).

use std::sync::Arc;

use blaze_analysis::configured_aspect_factory::ConfiguredAspectFactory;
use blaze_analysis::configured_rule_class_provider::{
    ConfiguredRuleClassProvider, ConfiguredRuleClassProviderBuilder as AnalysisProviderBuilder,
    RuleConfiguredTargetFactory,
};
use blaze_build_config::bazel_rule_class_provider::BazelRuleClassProvider;
use blaze_build_config::fragment::FragmentClass;
use blaze_build_config::fragment_options_class::FragmentOptionsClass;
use blaze_buildtool::buildtool::config_symlink::SymlinkDefinition;
use blaze_packages::aspect::NativeAspectClass;
use blaze_packages::builtins::registered::RuleClassProviderRegistrations;
use blaze_packages::builtins::{BazelStarlarkEnvironment, EnvEntry};
use blaze_packages::native_rules::rule_class_provider::RuleClassProviderBuilder;
use blaze_packages::native_rules::{
    RuleDefinition, RuleDefinitionEnvironment, RuleDefinitionMetadata,
};
use blaze_packages::rule_class::{RuleClass, RuleClassBuilder};

/// Java `ConfiguredRuleClassProvider`, in Blaze's three parts: the loading provider (rule
/// classes), the analysis provider (configured target factories, native aspects) and the
/// configuration provider (fragments, options), with the .bzl environment and the symlink
/// definitions the provider holds. Built by [`ConfiguredRuleClassProviderBuilder`]; the tests
/// build one with `blaze_sky_top::testing::test_rule_class_provider` (Java
/// `useRuleClassProvider`).
// Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:96 ConfiguredRuleClassProvider
pub struct RuleClassProviders {
    pub loading: Arc<blaze_packages::native_rules::RuleClassProvider>,
    pub analysis: Arc<ConfiguredRuleClassProvider>,
    pub configuration: Arc<BazelRuleClassProvider>,
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:652 ConfiguredRuleClassProvider.bazelStarlarkEnvironment
    bazel_starlark_environment: Arc<BazelStarlarkEnvironment>,
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:654 ConfiguredRuleClassProvider.symlinkDefinitions
    // PORT: the field is here and not on one of the three parts because `SymlinkDefinition` is
    // blaze_buildtool's, which none of their crates depends on.
    symlink_definitions: Vec<Arc<dyn SymlinkDefinition>>,
}

impl RuleClassProviders {
    /// The provider set, with its .bzl environment built once: Bazel's registrations, then the
    /// provider's `addBzlToplevel` entries and its `addStarlarkBuiltinsInternal` entries (the
    /// `_builtins.internal` symbols), then each Starlark bootstrap's symbols.
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:715 ConfiguredRuleClassProvider.<init>
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:814 ConfiguredRuleClassProvider.createRegisteredBzlToplevels
    // PORT: `ImmutableMap.Builder.buildOrThrow`'s check for a name given twice is not made, for
    // the toplevels nor for the `_builtins.internal` symbols: the registrations Blaze starts from
    // already hold Bazel's own toplevels (Java adds those through the rule sets' bootstraps) and
    // Bazel's own internals (Java adds those through `addStarlarkBuiltinsInternal` too:
    // CcRules.java:70, JavaRules.java:64, ObjcRules.java:45, BazelRuleClassProvider.java:240
    // and :310; Blaze fills them in blaze_packages builtins/registered.rs), so a name given again
    // replaces the earlier entry where Java throws. No test at the pin gives a name twice.
    pub fn new(
        loading: Arc<blaze_packages::native_rules::RuleClassProvider>,
        analysis: Arc<ConfiguredRuleClassProvider>,
        configuration: Arc<BazelRuleClassProvider>,
        bzl_toplevels: &[(String, EnvEntry)],
        starlark_builtins_internals: &[(String, EnvEntry)],
        starlark_bootstraps: &[StarlarkBootstrap],
        symlink_definitions: Vec<Arc<dyn SymlinkDefinition>>,
    ) -> RuleClassProviders {
        let bazel_starlark_environment =
            blaze_rules::bazel_environment::bazel_starlark_environment_with(
                &loading,
                &|registrations| {
                    // bindings.putAll(starlarkAccessibleTopLevels)
                    for (name, entry) in bzl_toplevels {
                        registrations
                            .registered_bzl_toplevels
                            .insert(name.clone(), entry.clone());
                    }
                    // new BazelStarlarkEnvironment(..., builtinsInternals = starlarkBuiltinsInternals)
                    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:722 ConfiguredRuleClassProvider.<init>
                    for (name, entry) in starlark_builtins_internals {
                        registrations
                            .builtins_internals
                            .insert(name.clone(), entry.clone());
                    }
                    // bootstrap.addBindingsToBuilder(bindings), in order
                    for bootstrap in starlark_bootstraps {
                        bootstrap(registrations);
                    }
                },
            );
        RuleClassProviders {
            loading,
            analysis,
            configuration,
            bazel_starlark_environment,
            symlink_definitions,
        }
    }

    /// Bazel's provider set: `BazelRuleClassProvider.setup` on each part and
    /// `BazelRepositoryModule`'s bootstrap (`repository_rule`, `module_extension`, `tag_class`).
    /// What an executor uses when no provider set is given.
    // Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:208 BazelRuleClassProvider.setup
    // Java: com/google/devtools/build/lib/bazel/BazelRepositoryModule.java:271 BazelRepositoryModule.initializeRuleClasses
    pub fn bazel() -> RuleClassProviders {
        let mut builder = ConfiguredRuleClassProviderBuilder::new();
        blaze_packages::native_rules::rule_class_provider::bazel_rule_class_provider_setup(
            builder.loading_builder(),
        );
        blaze_rules::register::register_factories(builder.analysis_builder());
        builder.add_starlark_bootstrap(Arc::new(
            blaze_repo_rules::registration::add_repository_module_toplevels,
        ));
        builder.build()
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:838 ConfiguredRuleClassProvider.getBazelStarlarkEnvironment
    pub fn get_bazel_starlark_environment(&self) -> &Arc<BazelStarlarkEnvironment> {
        &self.bazel_starlark_environment
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:858 ConfiguredRuleClassProvider.getSymlinkDefinitions
    pub fn get_symlink_definitions(&self) -> &[Arc<dyn SymlinkDefinition>] {
        &self.symlink_definitions
    }
}

/// A Starlark bootstrap (Java `Bootstrap`): adds its symbols to the registrations the .bzl
/// environment is built from.
// Java: com/google/devtools/build/lib/starlarkbuildapi/core/Bootstrap.java:27 Bootstrap
pub type StarlarkBootstrap = Arc<dyn Fn(&mut RuleClassProviderRegistrations) + Send + Sync>;

// ---------------------------------------------------------------------------------------------
// The builder (Java `ConfiguredRuleClassProvider.Builder`).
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
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:445 ConfiguredRuleClassProvider.Builder.createFactory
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
///
/// PORT: Java's one builder is Blaze's three parts plus what the provider itself holds: the
/// loading part (`blaze_packages` `RuleClassProviderBuilder`: rule classes, prelude, tools
/// repository), the analysis part (`blaze_analysis` `ConfiguredRuleClassProviderBuilder`:
/// configured target factories, native aspects, the prerequisite validator) and the
/// configuration part (`blaze_build_config` `BazelRuleClassProvider`: fragments, options); the
/// .bzl toplevels, Starlark bootstraps and symlink definitions are kept here and go to
/// [`RuleClassProviders`].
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
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:166 ConfiguredRuleClassProvider.Builder.starlarkBuiltinsInternals
    starlark_builtins_internals: Vec<(String, blaze_packages::builtins::EnvEntry)>,
    /// Whether `TestRuleClassProvider.addMinimalRules` made this builder: its configuration
    /// part then has exactly the fragments and options added to it, else Bazel's and those.
    // PORT: Java's builder starts empty and `addStandardRules` adds Bazel's fragments; Blaze's
    // configuration part starts from Bazel's unless `addMinimalRules` ran.
    minimal_configuration: bool,
    /// `setRunfilesPrefix` (only `addMinimalRules` sets it here; Bazel's setup sets `_main`).
    runfiles_prefix: Option<String>,
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:163 ConfiguredRuleClassProvider.Builder.starlarkBootstraps
    starlark_bootstraps: Vec<StarlarkBootstrap>,
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:168 ConfiguredRuleClassProvider.Builder.symlinkDefinitions
    symlink_definitions: Vec<Arc<dyn SymlinkDefinition>>,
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
            starlark_builtins_internals: Vec::new(),
            minimal_configuration: false,
            runfiles_prefix: None,
            starlark_bootstraps: Vec::new(),
            symlink_definitions: Vec::new(),
        }
    }

    /// Makes the configuration part hold exactly the fragments and options added to this
    /// builder (`TestRuleClassProvider.addMinimalRules`).
    pub fn use_minimal_configuration(&mut self) -> &mut Self {
        self.minimal_configuration = true;
        self
    }

    /// Sets the tools repository of the loading and analysis parts.
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:204 ConfiguredRuleClassProvider.Builder.setToolsRepository
    pub fn set_tools_repository(
        &mut self,
        tools_repository: blaze_cmdline::RepositoryName,
    ) -> &mut Self {
        self.loading.set_tools_repository(tools_repository.clone());
        self.analysis.set_tools_repository(tools_repository);
        self
    }

    /// Sets the runfiles prefix of the loading and configuration parts.
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:198 ConfiguredRuleClassProvider.Builder.setRunfilesPrefix
    pub fn set_runfiles_prefix(&mut self, runfiles_prefix: &str) -> &mut Self {
        self.loading.set_runfiles_prefix(runfiles_prefix);
        self.runfiles_prefix = Some(runfiles_prefix.to_owned());
        self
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

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:254 ConfiguredRuleClassProvider.Builder.setPrerequisiteValidator
    pub fn set_prerequisite_validator(
        &mut self,
        prerequisite_validator: Arc<dyn blaze_analysis::rule::rule_context::PrerequisiteValidator>,
    ) -> &mut Self {
        self.analysis
            .set_prerequisite_validator(prerequisite_validator);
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

    /// Registers a new symbol for `@_builtins` .bzl files, to be made available under the
    /// `_builtins.internal` object.
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:341 ConfiguredRuleClassProvider.Builder.addStarlarkBuiltinsInternal
    pub fn add_starlark_builtins_internal(
        &mut self,
        name: &str,
        object: blaze_packages::builtins::EnvEntry,
    ) -> &mut Self {
        self.starlark_builtins_internals
            .push((name.to_owned(), object));
        self
    }

    /// Adds a Starlark bootstrap: its symbols join the .bzl environment.
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:324 ConfiguredRuleClassProvider.Builder.addStarlarkBootstrap
    pub fn add_starlark_bootstrap(&mut self, bootstrap: StarlarkBootstrap) -> &mut Self {
        self.starlark_bootstraps.push(bootstrap);
        self
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:347 ConfiguredRuleClassProvider.Builder.addSymlinkDefinition
    pub fn add_symlink_definition(
        &mut self,
        symlink_definition: Arc<dyn SymlinkDefinition>,
    ) -> &mut Self {
        self.symlink_definitions.push(symlink_definition);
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

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:526 ConfiguredRuleClassProvider.Builder.build
    pub fn build(self) -> RuleClassProviders {
        RuleClassProviders::new(
            Arc::new(self.loading.build()),
            Arc::new(self.analysis.build()),
            Arc::new(if self.minimal_configuration {
                BazelRuleClassProvider::create_exactly(
                    self.configuration_fragments,
                    // No universal fragment: only BAZEL_SETUP adds them.
                    Vec::new(),
                    self.configuration_options,
                    self.runfiles_prefix
                        .as_deref()
                        .expect("addMinimalRules sets the runfiles prefix"),
                )
            } else {
                BazelRuleClassProvider::create_with(
                    self.configuration_fragments,
                    self.configuration_options,
                )
            }),
            &self.bzl_toplevels,
            &self.starlark_builtins_internals,
            &self.starlark_bootstraps,
            self.symlink_definitions,
        )
    }
}
