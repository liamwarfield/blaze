//! The native factory of `analysis/BaseRuleClasses.java`: `EmptyRuleConfiguredTargetFactory`, the
//! factory of the rule classes that exist only for documentation (`BaseRuleClasses.EmptyRule`,
//! `cc_toolchain_alias`).

use std::sync::Arc;

use blaze_analysis::configured_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, CreateConfiguredTargetError, RuleConfiguredTargetFactory,
};
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::rule::{RuleContext, RuleErrorConsumer};
use blaze_packages::attribute::AttributeMap;
use blaze_packages::types::Type;

/// Factory used by rules' definitions that exist for the sole purpose of providing documentation.
/// For most of these rules, the actual rule is implemented in Starlark but the documentation
/// generation mechanism does not work yet for Starlark rules.
// Java: com/google/devtools/build/lib/analysis/BaseRuleClasses.java:481 BaseRuleClasses.EmptyRuleConfiguredTargetFactory
pub struct EmptyRuleConfiguredTargetFactory;

impl RuleConfiguredTargetFactory for EmptyRuleConfiguredTargetFactory {
    // Java: com/google/devtools/build/lib/analysis/BaseRuleClasses.java:484 BaseRuleClasses.EmptyRuleConfiguredTargetFactory.create
    fn create(
        &self,
        rule_context: &mut RuleContext,
    ) -> Result<Option<ConfiguredTarget>, CreateConfiguredTargetError> {
        let rule_context: &RuleContext = rule_context;
        let rule_name = rule_context.get_rule().get_rule_class().to_owned();
        let bzl_load_label = rule_context
            .attributes()
            .get_or_default("$bzl_load_label", Type::String, None)
            .and_then(|v| v.as_str().map(str::to_owned));
        match bzl_load_label {
            // A Java text block: the indentation is stripped and the last line ends with a
            // newline.
            Some(bzl_load_label) => rule_context.rule_error(&format!(
                "The {rule_name} rule has been removed, add the following to your BUILD/bzl \
                 file:\n\nload(\"{bzl_load_label}\", \"{rule_name}\")\n"
            )),
            None => rule_context.rule_error(&format!("Rule '{rule_name}' is unimplemented.")),
        }
        Ok(None)
    }
}

/// Registers [`EmptyRuleConfiguredTargetFactory`] under the name the rule classes give it
/// (`blaze_packages::native_rules`: `BaseRuleClasses.EmptyRule.getMetadata`,
/// `CcToolchainAliasRule.getMetadata`).
// PORT: no Java counterpart (Java's rule metadata names the factory class itself,
// `factoryClass(EmptyRuleConfiguredTargetFactory.class)`; Blaze looks the factory up by name).
pub fn register(builder: &mut ConfiguredRuleClassProviderBuilder) {
    builder.add_factory(
        "EmptyRuleConfiguredTargetFactory",
        Arc::new(EmptyRuleConfiguredTargetFactory),
    );
}
