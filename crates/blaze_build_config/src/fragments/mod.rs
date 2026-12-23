//! The configuration fragments of Bazel 9.3.2's rule class provider: one module per Java
//! `Fragment` subclass, and their registration by rule set ([`bazel_fragment_registrations`]).

pub mod android_configuration;
pub mod apple_configuration;
pub mod bazel_android_configuration;
pub mod bazel_python_configuration;
pub mod bazel_rule_class_provider;
pub mod config_feature_flag_configuration;
pub mod coverage_configuration;
pub mod cpp_configuration;
pub mod j2objc_configuration;
pub mod java_configuration;
pub mod objc_configuration;
pub mod platform_configuration;
pub mod proto_configuration;
pub mod python_configuration;
pub mod shell_configuration;
pub mod test_configuration;

use crate::fragment::FragmentClass;
use crate::fragment_options_class::{CORE_OPTIONS, FragmentOptionsClass};

use android_configuration::ANDROID_CONFIGURATION;
use apple_configuration::APPLE_CONFIGURATION;
use bazel_android_configuration::BAZEL_ANDROID_CONFIGURATION;
use bazel_python_configuration::BAZEL_PYTHON_CONFIGURATION;
use bazel_rule_class_provider::STRICT_ACTION_ENV_CONFIGURATION;
use config_feature_flag_configuration::CONFIG_FEATURE_FLAG_CONFIGURATION;
use coverage_configuration::COVERAGE_CONFIGURATION;
use cpp_configuration::CPP_CONFIGURATION;
use j2objc_configuration::J2OBJC_CONFIGURATION;
use java_configuration::JAVA_CONFIGURATION;
use objc_configuration::OBJC_CONFIGURATION;
use platform_configuration::PLATFORM_CONFIGURATION;
use proto_configuration::PROTO_CONFIGURATION;
use python_configuration::PYTHON_CONFIGURATION;
use shell_configuration::SHELL_CONFIGURATION;
use test_configuration::TEST_CONFIGURATION;

/// The configuration part of a `ConfiguredRuleClassProvider.Builder`: what its three calls
/// register, in call order (`FragmentRegistry.create` dedups and sorts them). Read back as
/// `(all, universal, options)` with [`FragmentRegistrations::into_parts`].
///
/// PORT: Java's builder keeps sets (`configurationFragmentClasses`, `universalFragments`,
/// `configurationOptions`); these are the same entries in insertion order, duplicates kept.
#[derive(Clone, Debug, Default)]
pub struct FragmentRegistrations {
    /// `configurationFragmentClasses`.
    pub all: Vec<FragmentClass>,
    /// `universalFragments`.
    pub universal: Vec<FragmentClass>,
    /// `configurationOptions`.
    pub options: Vec<FragmentOptionsClass>,
}

impl FragmentRegistrations {
    pub fn new() -> Self {
        FragmentRegistrations::default()
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:284 ConfiguredRuleClassProvider.Builder.addConfigurationFragment
    pub fn add_configuration_fragment(&mut self, fragment_class: FragmentClass) -> &mut Self {
        self.all.push(fragment_class);
        self
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:296 ConfiguredRuleClassProvider.Builder.addConfigurationOptions
    pub fn add_configuration_options(
        &mut self,
        configuration_options: FragmentOptionsClass,
    ) -> &mut Self {
        self.options.push(configuration_options);
        self
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:302 ConfiguredRuleClassProvider.Builder.addUniversalConfigurationFragment
    pub fn add_universal_configuration_fragment(&mut self, fragment: FragmentClass) -> &mut Self {
        self.universal.push(fragment);
        self.add_configuration_fragment(fragment);
        self
    }

    /// `(all, universal, options)`.
    pub fn into_parts(
        self,
    ) -> (
        Vec<FragmentClass>,
        Vec<FragmentClass>,
        Vec<FragmentOptionsClass>,
    ) {
        (self.all, self.universal, self.options)
    }
}

/// The fragment part of `BAZEL_SETUP.init`.
// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:227 BazelRuleClassProvider.BAZEL_SETUP.init
pub fn bazel_setup(builder: &mut FragmentRegistrations) {
    // Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:235
    builder
        .add_universal_configuration_fragment(&SHELL_CONFIGURATION)
        .add_universal_configuration_fragment(&PLATFORM_CONFIGURATION)
        .add_universal_configuration_fragment(&STRICT_ACTION_ENV_CONFIGURATION)
        .add_configuration_options(&CORE_OPTIONS);
}

/// The fragment part of `CoreRules.init`.
// Java: com/google/devtools/build/lib/rules/core/CoreRules.java:32 CoreRules.init
pub fn core_rules(builder: &mut FragmentRegistrations) {
    // Java: com/google/devtools/build/lib/rules/core/CoreRules.java:35
    builder.add_configuration_fragment(&TEST_CONFIGURATION);
    builder.add_configuration_fragment(&COVERAGE_CONFIGURATION);
}

/// The fragment part of `ConfigRules.init`.
// Java: com/google/devtools/build/lib/rules/config/ConfigRules.java:37 ConfigRules.init
pub fn config_rules(builder: &mut FragmentRegistrations) {
    // Java: com/google/devtools/build/lib/rules/config/ConfigRules.java:48
    builder.add_configuration_fragment(&CONFIG_FEATURE_FLAG_CONFIGURATION);
}

/// The fragment part of `PlatformRules.init`.
// Java: com/google/devtools/build/lib/rules/platform/PlatformRules.java:34 PlatformRules.init
pub fn platform_rules(builder: &mut FragmentRegistrations) {
    builder.add_configuration_fragment(&PLATFORM_CONFIGURATION);
}

/// The fragment part of `PROTO_RULES.init`.
// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:256 BazelRuleClassProvider.PROTO_RULES.init
pub fn proto_rules(builder: &mut FragmentRegistrations) {
    builder.add_configuration_fragment(&PROTO_CONFIGURATION);
}

/// The fragment part of `CcRules.init`.
// Java: com/google/devtools/build/lib/bazel/rules/CcRules.java:39 CcRules.init
pub fn cc_rules(builder: &mut FragmentRegistrations) {
    // Java: com/google/devtools/build/lib/bazel/rules/CcRules.java:41
    builder.add_configuration_fragment(&CPP_CONFIGURATION);
}

/// The fragment part of `JavaRules.init`.
// Java: com/google/devtools/build/lib/bazel/rules/JavaRules.java:38 JavaRules.init
pub fn java_rules(builder: &mut FragmentRegistrations) {
    builder.add_configuration_fragment(&JAVA_CONFIGURATION);
}

/// The fragment part of `ANDROID_RULES.init`.
// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:273 BazelRuleClassProvider.ANDROID_RULES.init
pub fn android_rules(builder: &mut FragmentRegistrations) {
    // Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:275
    builder.add_configuration_fragment(&ANDROID_CONFIGURATION);
    builder.add_configuration_fragment(&BAZEL_ANDROID_CONFIGURATION);
}

/// The fragment part of `PYTHON_RULES.init`.
// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:302 BazelRuleClassProvider.PYTHON_RULES.init
pub fn python_rules(builder: &mut FragmentRegistrations) {
    builder.add_configuration_fragment(&PYTHON_CONFIGURATION);
    builder.add_configuration_fragment(&BAZEL_PYTHON_CONFIGURATION);
}

/// The fragment part of `ObjcRules.init`.
// Java: com/google/devtools/build/lib/bazel/rules/ObjcRules.java:36 ObjcRules.init
pub fn objc_rules(builder: &mut FragmentRegistrations) {
    builder.add_configuration_fragment(&OBJC_CONFIGURATION);
    builder.add_configuration_fragment(&APPLE_CONFIGURATION);
    // j2objc shouldn't be here!
    builder.add_configuration_fragment(&J2OBJC_CONFIGURATION);
}

/// The fragments and options `BazelRuleClassProvider.setup` registers: the rule sets of
/// `RULE_SETS` in order. `GenericRules`, `TestingSupportRules`, `PACKAGING_RULES` and
/// `ToolchainRules` register none.
// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:208 BazelRuleClassProvider.setup
// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:327 BazelRuleClassProvider.RULE_SETS
pub fn bazel_fragment_registrations() -> FragmentRegistrations {
    let mut builder = FragmentRegistrations::new();
    bazel_setup(&mut builder);
    core_rules(&mut builder);
    config_rules(&mut builder);
    platform_rules(&mut builder);
    proto_rules(&mut builder);
    cc_rules(&mut builder);
    java_rules(&mut builder);
    android_rules(&mut builder);
    python_rules(&mut builder);
    objc_rules(&mut builder);
    builder
}

/// The fragments `BazelRuleClassProvider.setup` registers, as
/// `(configurationFragmentClasses, universalFragments)` of `ConfiguredRuleClassProvider.Builder`
/// (both in registration order; `FragmentRegistry.create` dedups and sorts them). See
/// [`bazel_fragment_registrations`].
// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:208 BazelRuleClassProvider.setup
pub fn bazel_fragments() -> (Vec<FragmentClass>, Vec<FragmentClass>) {
    let (all, universal, _) = bazel_fragment_registrations().into_parts();
    (all, universal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_options::BuildOptions;
    use crate::fragment::{FragmentFactory, FragmentRegistry};
    use crate::fragment_options_class::{CORE_OPTIONS, all_known_fragment_options_classes};

    #[test]
    fn registry_options_match_known_options_classes() {
        let (all, universal) = bazel_fragments();
        let registry = FragmentRegistry::create(all, universal, vec![&CORE_OPTIONS]);
        assert_eq!(registry.get_all_fragments().len(), 16);
        assert_eq!(registry.get_universal_fragments().len(), 3);
        let names: Vec<&str> = registry
            .get_options_classes()
            .iter()
            .map(|c| c.get_name())
            .collect();
        let mut expected: Vec<&str> = all_known_fragment_options_classes()
            .iter()
            .map(|c| c.get_name())
            .collect();
        expected.sort();
        assert_eq!(names, expected);
    }

    #[test]
    fn every_fragment_builds_from_default_options() {
        let options = BuildOptions::get_default_build_options_for_fragments(
            &all_known_fragment_options_classes(),
        );
        let (all, _) = bazel_fragments();
        let factory = FragmentFactory::default();
        for fragment_class in all {
            let fragment = factory
                .create_fragment(&options, fragment_class)
                .unwrap_or_else(|e| panic!("{:?}: {}", fragment_class, e.get_message()));
            if let Some(fragment) = fragment {
                assert!(std::ptr::eq(fragment.fragment_class(), fragment_class));
            }
        }
    }
}
