//! The configuration parts of Bazel's rule class provider (`BazelRuleClassProvider.setup` and
//! `ConfiguredRuleClassProvider`): the fragment registry, the action environment, the runfiles
//! prefix and reserved mnemonics.
//!
//! PORT: move to the crate that ports `ConfiguredRuleClassProvider` (blaze_rules) when it exists.

use crate::action_environment::{ActionEnvironment, shell_action_env};
use crate::build_configuration_value::GlobalStateProvider;
use crate::build_options::BuildOptions;
use crate::fragment::FragmentRegistry;
use crate::fragment_options_class::FragmentOptionsClass;
use blaze_optdefs::fragment::fragment_options::java_string_compare;

/// `ConfiguredRuleClassProvider` as `BuildConfigurationValue.GlobalStateProvider`.
#[derive(Debug)]
pub struct BazelRuleClassProvider {
    fragment_registry: FragmentRegistry,
    reserved_action_mnemonics: Vec<String>,
    runfiles_prefix: String,
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:171 ConfiguredRuleClassProvider.Builder.actionEnvironmentProvider
    action_environment_provider: fn(&BuildOptions) -> ActionEnvironment,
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
        let mut builder = crate::fragments::bazel_fragment_registrations();
        for fragment_class in extra_fragments {
            builder.add_configuration_fragment(fragment_class);
        }
        for configuration_options in extra_options {
            builder.add_configuration_options(configuration_options);
        }
        let (all, universal, options) = builder.into_parts();
        BazelRuleClassProvider {
            // The rule sets' `addConfigurationFragment` / `addUniversalConfigurationFragment`
            // and `addConfigurationOptions` calls (`bazel_fragment_registrations`).
            // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:284 ConfiguredRuleClassProvider.Builder.addConfigurationFragment
            // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:296 ConfiguredRuleClassProvider.Builder.addConfigurationOptions
            // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:302 ConfiguredRuleClassProvider.Builder.addUniversalConfigurationFragment
            fragment_registry: FragmentRegistry::create(all, universal, options),
            // No rule set of Bazel calls addReservedActionMnemonic, so Bazel's set is empty;
            // `add_reserved_action_mnemonic` adds to it.
            // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:170 ConfiguredRuleClassProvider.Builder.reservedActionMnemonics
            reserved_action_mnemonics: Vec::new(),
            // BAZEL_SETUP: builder.setRunfilesPrefix("_main")
            runfiles_prefix: "_main".to_string(),
            // BAZEL_SETUP: setActionEnvironmentProvider(SHELL_ACTION_ENV)
            // Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:234 BazelRuleClassProvider.setup
            // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:359 ConfiguredRuleClassProvider.Builder.setActionEnvironmentProvider
            action_environment_provider: shell_action_env,
        }
    }

    /// A provider with exactly the given fragments and options and the given runfiles prefix:
    /// what a `ConfiguredRuleClassProvider.Builder` holds after only some rule sets ran on it
    /// (Java tests: `TestRuleClassProvider.addMinimalRules`, which runs CoreRules, PlatformRules
    /// and ConfigRules and adds `CoreOptions`).
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:284 ConfiguredRuleClassProvider.Builder.addConfigurationFragment
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:296 ConfiguredRuleClassProvider.Builder.addConfigurationOptions
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:198 ConfiguredRuleClassProvider.Builder.setRunfilesPrefix
    pub fn create_exactly(
        all_fragments: Vec<crate::fragment::FragmentClass>,
        universal_fragments: Vec<crate::fragment::FragmentClass>,
        options: Vec<FragmentOptionsClass>,
        runfiles_prefix: &str,
    ) -> Self {
        BazelRuleClassProvider {
            fragment_registry: FragmentRegistry::create(
                all_fragments,
                universal_fragments,
                options,
            ),
            reserved_action_mnemonics: Vec::new(),
            runfiles_prefix: runfiles_prefix.to_string(),
            // The builder's default when no rule set calls setActionEnvironmentProvider (the
            // minimal rule sets do not).
            // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:171 ConfiguredRuleClassProvider.Builder.actionEnvironmentProvider
            action_environment_provider: |_| ActionEnvironment::empty(),
        }
    }

    /// `Builder.addReservedActionMnemonic`: the builder keeps a `TreeSet<String>` and `build()`
    /// copies it (`ImmutableSet.copyOf`, :581), so the mnemonics stay without duplicates in
    /// `String.compareTo` order.
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:353 ConfiguredRuleClassProvider.Builder.addReservedActionMnemonic
    pub fn add_reserved_action_mnemonic(&mut self, mnemonic: impl Into<String>) -> &mut Self {
        let mnemonic = mnemonic.into();
        if let Err(at) = self
            .reserved_action_mnemonics
            .binary_search_by(|m| java_string_compare(m, &mnemonic))
        {
            self.reserved_action_mnemonics.insert(at, mnemonic);
        }
        self
    }

    /// `getFragmentRegistry().getOptionsClasses()`.
    pub fn get_options_classes(&self) -> &[FragmentOptionsClass] {
        self.fragment_registry.get_options_classes()
    }
}

impl GlobalStateProvider for BazelRuleClassProvider {
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:878 ConfiguredRuleClassProvider.getActionEnvironment
    fn get_action_environment(&self, options: &BuildOptions) -> ActionEnvironment {
        (self.action_environment_provider)(options)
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

#[cfg(test)]
mod tests {
    use super::*;

    // Bazel's own setup adds no reserved mnemonic; the builder's TreeSet drops duplicates and
    // orders by String.compareTo (UTF-16 code units: U+1F600 is the surrogate pair D83D DE00,
    // so Java puts it before U+FF5E; Rust's code point order would put it after).
    #[test]
    fn reserved_action_mnemonics_are_a_sorted_set() {
        let mut provider = BazelRuleClassProvider::create();
        assert!(provider.get_reserved_action_mnemonics().is_empty());
        provider
            .add_reserved_action_mnemonic("Javac")
            .add_reserved_action_mnemonic("CppCompile")
            .add_reserved_action_mnemonic("Javac")
            .add_reserved_action_mnemonic("\u{1F600}")
            .add_reserved_action_mnemonic("\u{FF5E}");
        assert_eq!(
            provider.get_reserved_action_mnemonics(),
            ["CppCompile", "Javac", "\u{1F600}", "\u{FF5E}"]
        );
    }
}
