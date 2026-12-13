//! The configuration parts of Bazel's rule class provider (`BazelRuleClassProvider.setup` and
//! `ConfiguredRuleClassProvider`): the fragment registry, the action environment, the runfiles
//! prefix and reserved mnemonics.
//!
//! PORT: move to the crate that ports `ConfiguredRuleClassProvider` (blaze_rules) when it exists.

use crate::action_environment::{ActionEnvironment, shell_action_env};
use crate::build_configuration_value::GlobalStateProvider;
use crate::build_options::BuildOptions;
use crate::fragment::FragmentRegistry;
use crate::fragment_options_class::{CORE_OPTIONS, FragmentOptionsClass};

/// `ConfiguredRuleClassProvider` as `BuildConfigurationValue.GlobalStateProvider`.
#[derive(Debug)]
pub struct BazelRuleClassProvider {
    fragment_registry: FragmentRegistry,
    reserved_action_mnemonics: Vec<String>,
    runfiles_prefix: String,
}

impl BazelRuleClassProvider {
    // Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:208 BazelRuleClassProvider.setup
    pub fn create() -> Self {
        Self::create_with(Vec::new(), Vec::new())
    }

    /// Bazel's provider with the test's `addConfigurationFragment` and
    /// `addConfigurationOptions` calls after Bazel's (Java tests:
    /// `TestRuleClassProvider.addStandardRules` and then the test's own calls on the builder).
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:284 ConfiguredRuleClassProvider.Builder.addConfigurationFragment
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:296 ConfiguredRuleClassProvider.Builder.addConfigurationOptions
    pub fn create_with(
        extra_fragments: Vec<crate::fragment::FragmentClass>,
        extra_options: Vec<FragmentOptionsClass>,
    ) -> Self {
        let (mut all, universal) = crate::fragments::bazel_fragments();
        all.extend(extra_fragments);
        let mut options: Vec<FragmentOptionsClass> = vec![&CORE_OPTIONS];
        options.extend(extra_options);
        BazelRuleClassProvider {
            // The rule sets' `addConfigurationFragment` / `addUniversalConfigurationFragment`
            // calls (`bazel_fragments`) and BAZEL_SETUP's `addConfigurationOptions`.
            // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:284 ConfiguredRuleClassProvider.Builder.addConfigurationFragment
            // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:296 ConfiguredRuleClassProvider.Builder.addConfigurationOptions
            // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:302 ConfiguredRuleClassProvider.Builder.addUniversalConfigurationFragment
            // BAZEL_SETUP: builder.addConfigurationOptions(CoreOptions.class)
            fragment_registry: FragmentRegistry::create(all, universal, options),
            // No rule set of Bazel calls addReservedActionMnemonic.
            // PORT: skipped, no rule set of Bazel calls it (the list stays empty): ConfiguredRuleClassProvider.Builder.addReservedActionMnemonic
            reserved_action_mnemonics: Vec::new(),
            // BAZEL_SETUP: builder.setRunfilesPrefix("_main")
            runfiles_prefix: "_main".to_string(),
        }
    }

    /// `getFragmentRegistry().getOptionsClasses()`.
    pub fn get_options_classes(&self) -> &[FragmentOptionsClass] {
        self.fragment_registry.get_options_classes()
    }
}

impl GlobalStateProvider for BazelRuleClassProvider {
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:878 ConfiguredRuleClassProvider.getActionEnvironment
    fn get_action_environment(&self, options: &BuildOptions) -> ActionEnvironment {
        // BAZEL_SETUP: setActionEnvironmentProvider(SHELL_ACTION_ENV)
        // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:359 ConfiguredRuleClassProvider.Builder.setActionEnvironmentProvider
        shell_action_env(options)
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:777 ConfiguredRuleClassProvider.getFragmentRegistry
    fn get_fragment_registry(&self) -> &FragmentRegistry {
        &self.fragment_registry
    }

    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:873 ConfiguredRuleClassProvider.getReservedActionMnemonics
    fn get_reserved_action_mnemonics(&self) -> &[String] {
        &self.reserved_action_mnemonics
    }

    fn get_runfiles_prefix(&self) -> &str {
        &self.runfiles_prefix
    }
}
