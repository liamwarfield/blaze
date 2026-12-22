//! The analysis half of `analysis/ConfiguredRuleClassProvider.java`: native configured target
//! factories by name (Java `RuleClass.getConfiguredTargetFactory()`), plus what analysis reads
//! from the provider (the Starlark environment, the tools repository).

use std::sync::Arc;

use blaze_build_config::build_options::BuildOptions;
use blaze_build_config::fragment_options_class::FragmentOptionsClass;
use blaze_build_config::options_diff_predicate::{ALWAYS_INVALIDATE, OptionsDiffPredicate};
use blaze_cmdline::RepositoryName;
use blaze_options::Value;
use blaze_options::definition::OptionDefinitionRef;
use indexmap::IndexMap;

use crate::config::transitions::TrimmingTransitionFactory;
use crate::configured_target::ConfiguredTarget;
use crate::rule::rule_context::PrerequisiteValidator;
use crate::rule::{RuleContext, RuleErrorException};

/// Errors of `RuleConfiguredTargetFactory.create` (Java: `InterruptedException`,
/// `RuleErrorException`, `ActionConflictException`).
#[derive(Debug, thiserror::Error)]
pub enum CreateConfiguredTargetError {
    #[error(transparent)]
    RuleError(#[from] RuleErrorException),
    /// Java `ActionConflictException` (message).
    #[error("{0}")]
    ActionConflict(crate::rule::action_conflict_exception::ActionConflictException),
    #[error("interrupted")]
    Interrupted,
    /// Java `CachingAnalysisEnvironment.MissingDepException` (a RuntimeException that leaves a
    /// rule implementation when a Skyframe value it needs is missing): the configured target
    /// function returns null for a restart (`ConfiguredTargetFunction.createConfiguredTarget`,
    /// `AspectFunction.createAspect`, after `checkState(env.valuesMissing())`).
    // Java: com/google/devtools/build/lib/analysis/CachingAnalysisEnvironment.java:383 CachingAnalysisEnvironment.MissingDepException
    #[error(transparent)]
    MissingDep(#[from] crate::rule::analysis_environment::MissingDepException),
}

/// Integration adapter: `RuleConfiguredTargetBuilder.build()`'s exceptions propagate unchanged
/// out of `create` in Java.
impl From<crate::rule::rule_configured_target_builder::RuleConfiguredTargetBuildError>
    for CreateConfiguredTargetError
{
    fn from(
        e: crate::rule::rule_configured_target_builder::RuleConfiguredTargetBuildError,
    ) -> Self {
        use crate::rule::rule_configured_target_builder::RuleConfiguredTargetBuildError as E;
        match e {
            E::ActionConflict(m) => CreateConfiguredTargetError::ActionConflict(m),
            E::Interrupted => CreateConfiguredTargetError::Interrupted,
        }
    }
}

/// A native rule's analysis implementation (Java `RuleConfiguredTargetFactory`).
// Java: com/google/devtools/build/lib/analysis/RuleConfiguredTargetFactory.java:124 RuleConfiguredTargetFactory
pub trait RuleConfiguredTargetFactory: Send + Sync {
    /// Java `create(RuleContext)`: `Ok(None)` where Java returns null (errors were reported on
    /// the rule context).
    fn create(
        &self,
        rule_context: &mut RuleContext,
    ) -> Result<Option<ConfiguredTarget>, CreateConfiguredTargetError>;

    /// Adds any rule implementation-specific requirements to the given builder (Java's default
    /// does nothing).
    // Java: com/google/devtools/build/lib/analysis/RuleConfiguredTargetFactory.java:129 RuleConfiguredTargetFactory.addRuleImplSpecificRequiredConfigFragments
    fn add_rule_impl_specific_required_config_fragments(
        &self,
        _required_fragments: &mut crate::providers::required_config_fragments_provider::RequiredConfigFragmentsProviderBuilder,
        _attributes: &crate::config::configured_attribute_mapper::ConfiguredAttributeMapper,
        _configuration: &blaze_build_config::build_configuration_value::BuildConfigurationValue,
    ) {
    }
}

/// The analysis view of Bazel's `ConfiguredRuleClassProvider`.
pub struct ConfiguredRuleClassProvider {
    factories: IndexMap<String, Arc<dyn RuleConfiguredTargetFactory>>,
    /// Java `nativeAspectClassMap`: the native aspect classes by key (`getName()`), with the
    /// `ConfiguredAspectFactory` the Java class also implements.
    native_aspect_classes: IndexMap<String, NativeAspectEntry>,
    /// Java `getToolsRepository()` (`@bazel_tools`).
    pub tools_repository: RepositoryName,
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:789 ConfiguredRuleClassProvider.getTrimmingTransitionFactory
    trimming_transition_factory: TrimmingTransitionFactory,
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:650 ConfiguredRuleClassProvider.prerequisiteValidator
    prerequisite_validator: Option<Arc<dyn PrerequisiteValidator>>,
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:648 ConfiguredRuleClassProvider.shouldInvalidateCacheForOptionDiff
    should_invalidate_cache_for_option_diff: OptionsDiffPredicate,
}

impl ConfiguredRuleClassProvider {
    pub fn builder() -> ConfiguredRuleClassProviderBuilder {
        ConfiguredRuleClassProviderBuilder {
            factories: IndexMap::new(),
            native_aspect_classes: IndexMap::new(),
            trimming_transition_factory: TrimmingTransitionFactory::Bazel,
            prerequisite_validator: None,
            should_invalidate_cache_for_option_diff: ALWAYS_INVALIDATE.clone(),
            tools_repository: blaze_cmdline::repository_name::BAZEL_TOOLS.clone(),
        }
    }

    /// The prerequisite validator (Java's may be null: a builder that never set one).
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:725 ConfiguredRuleClassProvider.getPrerequisiteValidator
    pub fn get_prerequisite_validator(&self) -> Option<&Arc<dyn PrerequisiteValidator>> {
        self.prerequisite_validator.as_ref()
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:735 ConfiguredRuleClassProvider.isPackageUnderExperimental
    pub fn is_package_under_experimental(
        &self,
        package_identifier: &blaze_cmdline::PackageIdentifier,
    ) -> bool {
        self.prerequisite_validator
            .as_ref()
            .expect(
                "NullPointerException: no prerequisite validator \
                 (ConfiguredRuleClassProvider.java:736)",
            )
            .package_under_experimental(package_identifier)
    }

    /// The native aspect classes by key.
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:767 ConfiguredRuleClassProvider.getNativeAspectClassMap
    pub fn get_native_aspect_class_map(
        &self,
    ) -> IndexMap<String, Arc<dyn blaze_packages::aspect::NativeAspectClass>> {
        self.native_aspect_classes
            .iter()
            .map(|(k, e)| (k.clone(), e.aspect_class.clone()))
            .collect()
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:772 ConfiguredRuleClassProvider.getNativeAspectClass
    pub fn get_native_aspect_class(
        &self,
        key: &str,
    ) -> Option<Arc<dyn blaze_packages::aspect::NativeAspectClass>> {
        self.native_aspect_classes
            .get(key)
            .map(|e| e.aspect_class.clone())
    }

    /// `(ConfiguredAspectFactory) nativeAspectClass`: the factory of a registered native aspect
    /// class (Java's class implements both interfaces).
    pub fn get_native_aspect_factory(
        &self,
        aspect_class: &dyn blaze_packages::aspect::NativeAspectClass,
    ) -> Option<Arc<dyn crate::configured_aspect_factory::ConfiguredAspectFactory>> {
        self.native_aspect_classes
            .get(&aspect_class.get_key())
            .map(|e| e.factory.clone())
    }

    /// Returns whether the analysis cache should be invalidated for the given option diff.
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:804 ConfiguredRuleClassProvider.shouldInvalidateCacheForOptionDiff
    pub fn should_invalidate_cache_for_option_diff(
        &self,
        new_options: &BuildOptions,
        changed_option_class: FragmentOptionsClass,
        changed_option: OptionDefinitionRef,
        old_value: &Option<Value>,
        new_value: &Option<Value>,
    ) -> bool {
        (self.should_invalidate_cache_for_option_diff)(
            new_options,
            changed_option_class,
            changed_option,
            old_value,
            new_value,
        )
    }

    /// The trimming transition factory (never null in Bazel).
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:789 ConfiguredRuleClassProvider.getTrimmingTransitionFactory
    pub fn get_trimming_transition_factory(&self) -> &TrimmingTransitionFactory {
        &self.trimming_transition_factory
    }

    /// The factory registered under `name` (the native rule class's
    /// `get_configured_target_factory()`).
    pub fn get_configured_target_factory(
        &self,
        name: &str,
    ) -> Option<&Arc<dyn RuleConfiguredTargetFactory>> {
        self.factories.get(name)
    }
}

pub struct ConfiguredRuleClassProviderBuilder {
    factories: IndexMap<String, Arc<dyn RuleConfiguredTargetFactory>>,
    native_aspect_classes: IndexMap<String, NativeAspectEntry>,
    trimming_transition_factory: TrimmingTransitionFactory,
    prerequisite_validator: Option<Arc<dyn PrerequisiteValidator>>,
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:159 ConfiguredRuleClassProvider.Builder.shouldInvalidateCacheForOptionDiff
    should_invalidate_cache_for_option_diff: OptionsDiffPredicate,
    /// `toolsRepository` (Bazel's setup leaves `@bazel_tools`).
    tools_repository: RepositoryName,
}

/// A registered native aspect: its class and its factory.
#[derive(Clone)]
struct NativeAspectEntry {
    aspect_class: Arc<dyn blaze_packages::aspect::NativeAspectClass>,
    factory: Arc<dyn crate::configured_aspect_factory::ConfiguredAspectFactory>,
}

impl ConfiguredRuleClassProviderBuilder {
    /// Replaces the trimming transition factories with `factory` alone.
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:414 ConfiguredRuleClassProvider.Builder.overrideTrimmingTransitionFactoryForTesting
    pub fn override_trimming_transition_factory_for_testing(
        &mut self,
        factory: blaze_packages::attribute::TransitionFactory,
    ) -> &mut Self {
        // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:387 ConfiguredRuleClassProvider.Builder.addTrimmingTransitionFactory
        blaze_util::check_argument!(!factory.is_split());
        self.trimming_transition_factory = TrimmingTransitionFactory::OverriddenForTesting(factory);
        self
    }

    /// Sets the predicate which determines whether the analysis cache should be invalidated for
    /// the given options diff (once: [`ALWAYS_INVALIDATE`] until then, compared by identity).
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:425 ConfiguredRuleClassProvider.Builder.setShouldInvalidateCacheForOptionDiff
    pub fn set_should_invalidate_cache_for_option_diff(
        &mut self,
        should_invalidate_cache_for_option_diff: OptionsDiffPredicate,
    ) -> &mut Self {
        blaze_util::check_state!(
            Arc::ptr_eq(
                &self.should_invalidate_cache_for_option_diff,
                &*ALWAYS_INVALIDATE
            ),
            "Cache invalidation function was already set"
        );
        self.should_invalidate_cache_for_option_diff = should_invalidate_cache_for_option_diff;
        self
    }

    /// Overrides the predicate which determines whether the analysis cache should be invalidated
    /// for the given options diff.
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:439 ConfiguredRuleClassProvider.Builder.overrideShouldInvalidateCacheForOptionDiffForTesting
    pub fn override_should_invalidate_cache_for_option_diff_for_testing(
        &mut self,
        should_invalidate_cache_for_option_diff: OptionsDiffPredicate,
    ) -> &mut Self {
        self.should_invalidate_cache_for_option_diff = ALWAYS_INVALIDATE.clone();
        self.set_should_invalidate_cache_for_option_diff(should_invalidate_cache_for_option_diff)
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:204 ConfiguredRuleClassProvider.Builder.setToolsRepository
    pub fn set_tools_repository(&mut self, tools_repository: RepositoryName) -> &mut Self {
        self.tools_repository = tools_repository;
        self
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:254 ConfiguredRuleClassProvider.Builder.setPrerequisiteValidator
    pub fn set_prerequisite_validator(
        &mut self,
        prerequisite_validator: Arc<dyn PrerequisiteValidator>,
    ) -> &mut Self {
        self.prerequisite_validator = Some(prerequisite_validator);
        self
    }

    pub fn add_factory(
        &mut self,
        name: &str,
        factory: Arc<dyn RuleConfiguredTargetFactory>,
    ) -> &mut Self {
        self.factories.insert(name.to_owned(), factory);
        self
    }

    /// Adds a native aspect class (Java's `NativeAspectClass` that is also its
    /// `ConfiguredAspectFactory`).
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:272 ConfiguredRuleClassProvider.Builder.addNativeAspectClass
    pub fn add_native_aspect_class(
        &mut self,
        aspect_class: Arc<dyn blaze_packages::aspect::NativeAspectClass>,
        factory: Arc<dyn crate::configured_aspect_factory::ConfiguredAspectFactory>,
    ) -> &mut Self {
        self.native_aspect_classes.insert(
            aspect_class.get_key(),
            NativeAspectEntry {
                aspect_class,
                factory,
            },
        );
        self
    }

    pub fn build(self) -> ConfiguredRuleClassProvider {
        ConfiguredRuleClassProvider {
            factories: self.factories,
            native_aspect_classes: self.native_aspect_classes,
            tools_repository: self.tools_repository,
            trimming_transition_factory: self.trimming_transition_factory,
            prerequisite_validator: self.prerequisite_validator,
            should_invalidate_cache_for_option_diff: self.should_invalidate_cache_for_option_diff,
        }
    }
}

#[cfg(test)]
mod option_diff_predicate_tests {
    use super::*;

    // Not a Java test: the builder's check of ConfiguredRuleClassProvider.java:428 and the
    // override of :439.
    #[test]
    fn set_twice_fails_and_override_replaces() {
        let mut builder = ConfiguredRuleClassProvider::builder();
        let never: OptionsDiffPredicate = Arc::new(|_, _, _, _, _| false);
        builder.set_should_invalidate_cache_for_option_diff(never.clone());
        let again = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut builder = ConfiguredRuleClassProvider::builder();
            builder.set_should_invalidate_cache_for_option_diff(never.clone());
            builder.set_should_invalidate_cache_for_option_diff(never.clone());
        }));
        let payload = again.expect_err("a second set fails");
        let message = payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        assert!(
            message.contains("Cache invalidation function was already set"),
            "{message}"
        );
        builder.override_should_invalidate_cache_for_option_diff_for_testing(
            ALWAYS_INVALIDATE.clone(),
        );
        let provider = builder.build();
        let options = BuildOptions::get_default_build_options_for_fragments(&[
            &blaze_build_config::fragment_options_class::CORE_OPTIONS,
        ]);
        let cpu = blaze_build_config::fragment_options_class::CORE_OPTIONS
            .options_class()
            .definitions()
            .find(|d| d.get_option_name() == "cpu")
            .unwrap();
        assert!(provider.should_invalidate_cache_for_option_diff(
            &options,
            &blaze_build_config::fragment_options_class::CORE_OPTIONS,
            cpu,
            &None,
            &None
        ));
    }
}
