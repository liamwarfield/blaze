//! Rule introducing a transition to set feature flags for itself and dependencies (Java
//! `rules/config/FeatureFlagSetterRule.java`, a test rule).

use std::sync::Arc;

use blaze_analysis::config::config_matching_provider::ConfigMatchingProvider;
use blaze_analysis::configured_rule_class_provider::{
    CreateConfiguredTargetError, RuleConfiguredTargetFactory,
};
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::providers::file_provider::RunfilesProvider;
use blaze_analysis::rule::prerequisite_artifacts::PrerequisiteArtifacts;
use blaze_analysis::rule::{RuleConfiguredTargetBuilder, RuleContext};
use blaze_packages::attribute::{TransitionFactory, attr};
use blaze_packages::native_rules::base_rule_classes::NativeBuildRule;
use blaze_packages::native_rules::{
    RuleDefinition, RuleDefinitionEnvironment, RuleDefinitionMetadata,
};
use blaze_packages::rule_class::{RuleClass, RuleClassBuilder};
use blaze_packages::types::{AttrValue, FileTypeSet, Type};
use blaze_rules::config::config_feature_flag_provider::ConfigFeatureFlagProvider;
use indexmap::IndexMap;

use super::test_rule_class_provider::NativeRuleDefinition;

/// Rule introducing a transition to set feature flags for itself and dependencies.
// Java: src/test/java/com/google/devtools/build/lib/rules/config/FeatureFlagSetterRule.java:40 FeatureFlagSetterRule
pub struct FeatureFlagSetterRule;

impl RuleDefinition for FeatureFlagSetterRule {
    // Java: src/test/java/com/google/devtools/build/lib/rules/config/FeatureFlagSetterRule.java:43 FeatureFlagSetterRule.build
    fn build(
        &self,
        builder: &mut RuleClassBuilder,
        _env: &dyn RuleDefinitionEnvironment,
    ) -> RuleClass {
        builder
            .requires_configuration_fragments(&["ConfigFeatureFlagConfiguration"])
            .cfg(TransitionFactory::ConfigFeatureFlag {
                attribute_name: "flag_values".to_owned(),
            })
            .add(attr("deps", Type::LabelList).allowed_file_types(FileTypeSet::NoFile))
            .add(
                attr("exports_setting", Type::Label)
                    .allowed_rule_classes(&["config_setting"])
                    .allowed_file_types(FileTypeSet::NoFile),
            )
            .add(
                attr("exports_flag", Type::Label)
                    .allowed_rule_classes(&["config_feature_flag"])
                    .allowed_file_types(FileTypeSet::NoFile),
            )
            .add(
                attr("flag_values", Type::LabelKeyedStringDict)
                    .allowed_rule_classes(&["config_feature_flag"])
                    .allowed_file_types(FileTypeSet::NoFile)
                    .nonconfigurable("used in RuleTransitionFactory")
                    .value(Some(AttrValue::LabelKeyedStringDict(IndexMap::new()))),
            )
            .build()
    }

    // Java: src/test/java/com/google/devtools/build/lib/rules/config/FeatureFlagSetterRule.java:63 FeatureFlagSetterRule.getMetadata
    fn get_metadata(&self) -> RuleDefinitionMetadata {
        RuleDefinitionMetadata::builder("feature_flag_setter")
            .ancestors(&[NativeBuildRule::CLASS])
            .factory_class("FeatureFlagSetterRule")
    }

    fn definition_class(&self) -> String {
        "FeatureFlagSetterRule".to_owned()
    }
}

impl NativeRuleDefinition for FeatureFlagSetterRule {
    /// The rule is its own factory.
    fn create_factory(&self) -> Option<Arc<dyn RuleConfiguredTargetFactory>> {
        Some(Arc::new(FeatureFlagSetterRule))
    }
}

impl RuleConfiguredTargetFactory for FeatureFlagSetterRule {
    // Java: src/test/java/com/google/devtools/build/lib/rules/config/FeatureFlagSetterRule.java:73 FeatureFlagSetterRule.create
    fn create(
        &self,
        rule_context: &mut RuleContext,
    ) -> Result<Option<ConfiguredTarget>, CreateConfiguredTargetError> {
        let exported_flag = rule_context.get_prerequisite("exports_flag");
        let exported_flag_provider = exported_flag
            .as_ref()
            .and_then(ConfigFeatureFlagProvider::from_target);
        let exported_setting = rule_context.get_prerequisite("exports_setting");
        let exported_setting_provider = exported_setting
            .as_ref()
            .and_then(|s| s.get_provider::<ConfigMatchingProvider>().cloned());

        let files_to_build = PrerequisiteArtifacts::nested_set(
            rule_context.get_rule_prerequisites_collection(),
            "deps",
        );
        let mut builder = RuleConfiguredTargetBuilder::new(rule_context);
        builder
            .set_files_to_build(files_to_build)
            .add_provider(RunfilesProvider::empty());
        if let Some(exported_flag_provider) = exported_flag_provider {
            builder.add_native_declared_provider(exported_flag_provider);
        }
        if let Some(exported_setting_provider) = exported_setting_provider {
            builder.add_provider(exported_setting_provider);
        }
        Ok(builder.build()?)
    }
}
