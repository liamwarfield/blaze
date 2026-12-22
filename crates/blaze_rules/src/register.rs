//! Registers the native configured target factories (Java: each rule set's `init` adding rule
//! classes with their factories to the `ConfiguredRuleClassProvider`).

use blaze_analysis::configured_rule_class_provider::{
    ConfiguredRuleClassProvider, ConfiguredRuleClassProviderBuilder,
};

/// Adds every native factory ported so far.
pub fn register_factories(builder: &mut ConfiguredRuleClassProviderBuilder) {
    // Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:233 BazelRuleClassProvider.BAZEL_SETUP
    builder.set_prerequisite_validator(std::sync::Arc::new(
        blaze_analysis::rule::common_prerequisite_validator::BazelPrerequisiteValidator,
    ));
    crate::platform::register(builder);
    crate::config::register(builder);
    crate::generic::register(builder);
    crate::genquery::register(builder);
    crate::java::register(builder);
    crate::extra::register(builder);
    crate::rules_core::register(builder);
    crate::starlarkdocextract::register(builder);
    crate::base_rule_classes::register(builder);
}

/// Bazel's analysis rule class provider.
pub fn create_bazel_rule_class_provider() -> ConfiguredRuleClassProvider {
    let mut builder = ConfiguredRuleClassProvider::builder();
    register_factories(&mut builder);
    builder.build()
}

/// Installs the process-wide analysis hooks and registrations (Java: done by the rule class
/// provider's construction): the subrule call, the fragments' Starlark values.
pub fn install_analysis_hooks() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        blaze_analysis::starlark::install_hooks();
        blaze_analysis::starlark::starlark_action_factory::set_transform_build_info_file(
            crate::build_info::transform_build_info_file_deferred,
        );
        crate::fragments::register_fragments();
        crate::cpp::register_fragments();
    });
}

#[cfg(test)]
mod tests {
    /// Every fragment class with a Starlark name (`ctx.fragments.<name>`) has a Starlark value
    /// factory once the hooks are installed, so that `FragmentCollection.getValue` always finds
    /// one (in Java every fragment is itself a Starlark value).
    // PORT: no Java counterpart (a check of Blaze's registration of fragment factories).
    #[test]
    fn every_starlark_fragment_has_a_factory() {
        use blaze_build_config::build_configuration_value::GlobalStateProvider;
        super::install_analysis_hooks();
        let provider =
            blaze_build_config::bazel_rule_class_provider::BazelRuleClassProvider::create();
        let fragments = provider.get_fragment_registry().get_all_fragments();
        let starlark: Vec<_> = fragments
            .iter()
            .filter(|class| class.starlark_name.is_some())
            .collect();
        assert!(!starlark.is_empty());
        let missing: Vec<&str> = starlark
            .into_iter()
            .filter(|class| {
                !blaze_analysis::starlark::fragment_collection::has_fragment_starlark_factory(class)
            })
            .map(|class| class.get_name())
            .collect();
        assert!(
            missing.is_empty(),
            "fragment classes without a Starlark value factory: {missing:?}"
        );
    }

    /// Every factory name a native rule class uses has a registered factory, so that
    /// `ConfiguredTargetFactory.createRule` always finds one (Java's rule class holds the factory
    /// class itself).
    // PORT: no Java counterpart (a check of Blaze's lookup of factories by name).
    #[test]
    fn every_native_rule_class_factory_is_registered() {
        let rule_classes = blaze_packages::native_rules::RuleClassProvider::create_bazel();
        let provider = super::create_bazel_rule_class_provider();
        let mut missing = Vec::new();
        for (name, rule_class) in rule_classes.get_rule_class_map() {
            if let Some(factory) = rule_class.get_configured_target_factory()
                && provider.get_configured_target_factory(factory).is_none()
            {
                missing.push(format!("{name}: {factory}"));
            }
        }
        assert!(missing.is_empty(), "unregistered factories: {missing:?}");
    }
}
