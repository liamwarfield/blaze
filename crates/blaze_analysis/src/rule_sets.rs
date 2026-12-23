//! The rule sets of `BazelRuleClassProvider` (Java `ConfiguredRuleClassProvider.RuleSet` and
//! its implementations), over the two halves of Java's one builder.

use blaze_build_config::fragment::FragmentRegistry;
use blaze_build_config::fragments::FragmentRegistrations;
use blaze_packages::native_rules::rule_class_provider::{
    RuleClassProvider, RuleClassProviderBuilder,
};

/// The builder a rule set's `init` adds to.
///
/// PORT: Java's rule sets add to one `ConfiguredRuleClassProvider.Builder`. Blaze keeps its
/// rule classes in blaze_packages' [`RuleClassProviderBuilder`] and its configuration fragments
/// in blaze_build_config's [`FragmentRegistrations`]; a rule set adds to both. The other
/// registrations of each Java `init` (Starlark toplevels and bootstraps, the prerequisite
/// validator, the action environment, the shell executables) are made where
/// `RuleClassProvider::create_bazel` and `BazelRuleClassProvider::create` make them.
// Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:141 ConfiguredRuleClassProvider.Builder
pub struct RuleSetBuilder {
    pub rules: RuleClassProviderBuilder,
    pub fragments: FragmentRegistrations,
}

impl RuleSetBuilder {
    pub fn new() -> RuleSetBuilder {
        RuleSetBuilder {
            rules: RuleClassProviderBuilder::new(),
            fragments: FragmentRegistrations::new(),
        }
    }

    /// `build()`: the rule class provider and its fragment registry
    /// (`getFragmentRegistry()`, `FragmentRegistry.create` of the three registrations).
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:526 ConfiguredRuleClassProvider.Builder.build
    pub fn build(self) -> (RuleClassProvider, FragmentRegistry) {
        let provider = self.rules.build();
        let (all, universal, options) = self.fragments.into_parts();
        (provider, FragmentRegistry::create(all, universal, options))
    }
}

impl Default for RuleSetBuilder {
    fn default() -> RuleSetBuilder {
        RuleSetBuilder::new()
    }
}

/// A set of rules and the configuration they need.
// Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:94 ConfiguredRuleClassProvider.RuleSet
pub trait RuleSet: Sync + 'static {
    /// Add stuff to the configured rule class provider builder.
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:96 ConfiguredRuleClassProvider.RuleSet.init
    fn init(&self, builder: &mut RuleSetBuilder);

    /// List of required modules.
    // Java: com/google/devtools/build/lib/analysis/ConfiguredRuleClassProvider.java:99 ConfiguredRuleClassProvider.RuleSet.requires
    fn requires(&self) -> Vec<&'static dyn RuleSet> {
        Vec::new()
    }

    /// The rule set's Java name, which stands for its identity.
    ///
    /// PORT: each rule set is one object in Java (a singleton `INSTANCE` or a
    /// `BazelRuleClassProvider` constant), compared by identity in a `Set<RuleSet>`
    /// (BazelRuleClassProviderTest.java:87). The Rust rule sets are zero-size statics, which may
    /// share an address, so a pointer comparison cannot stand for that identity; the name does.
    fn name(&self) -> &'static str;
}

/// `BAZEL_SETUP`.
pub struct BazelSetup;

// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:224 BazelRuleClassProvider.BAZEL_SETUP
pub static BAZEL_SETUP: BazelSetup = BazelSetup;

impl RuleSet for BazelSetup {
    // Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:227 BazelRuleClassProvider.BAZEL_SETUP.init
    fn init(&self, builder: &mut RuleSetBuilder) {
        blaze_packages::native_rules::rule_class_provider::bazel_setup(&mut builder.rules);
        blaze_build_config::fragments::bazel_setup(&mut builder.fragments);
    }

    fn name(&self) -> &'static str {
        "BAZEL_SETUP"
    }
}

// Java: com/google/devtools/build/lib/rules/core/CoreRules.java:24 CoreRules
pub struct CoreRules;

impl CoreRules {
    // Java: com/google/devtools/build/lib/rules/core/CoreRules.java:25 CoreRules.INSTANCE
    pub const INSTANCE: CoreRules = CoreRules;
}

impl RuleSet for CoreRules {
    // Java: com/google/devtools/build/lib/rules/core/CoreRules.java:32 CoreRules.init
    fn init(&self, builder: &mut RuleSetBuilder) {
        blaze_packages::native_rules::rule_class_provider::core_rules(&mut builder.rules);
        blaze_build_config::fragments::core_rules(&mut builder.fragments);
    }

    fn name(&self) -> &'static str {
        "CoreRules"
    }
}

// Java: com/google/devtools/build/lib/bazel/rules/GenericRules.java:34 GenericRules
pub struct GenericRules;

impl GenericRules {
    // Java: com/google/devtools/build/lib/bazel/rules/GenericRules.java:35 GenericRules.INSTANCE
    pub const INSTANCE: GenericRules = GenericRules;
}

impl RuleSet for GenericRules {
    // Java: com/google/devtools/build/lib/bazel/rules/GenericRules.java:42 GenericRules.init
    fn init(&self, builder: &mut RuleSetBuilder) {
        blaze_packages::native_rules::rule_class_provider::generic_rules(&mut builder.rules);
    }

    // Java: com/google/devtools/build/lib/bazel/rules/GenericRules.java:64 GenericRules.requires
    fn requires(&self) -> Vec<&'static dyn RuleSet> {
        vec![&CoreRules::INSTANCE]
    }

    fn name(&self) -> &'static str {
        "GenericRules"
    }
}

// Java: com/google/devtools/build/lib/rules/config/ConfigRules.java:29 ConfigRules
pub struct ConfigRules;

impl ConfigRules {
    // Java: com/google/devtools/build/lib/rules/config/ConfigRules.java:30 ConfigRules.INSTANCE
    pub const INSTANCE: ConfigRules = ConfigRules;
}

impl RuleSet for ConfigRules {
    // Java: com/google/devtools/build/lib/rules/config/ConfigRules.java:37 ConfigRules.init
    fn init(&self, builder: &mut RuleSetBuilder) {
        blaze_packages::native_rules::rule_class_provider::config_rules(&mut builder.rules);
        blaze_build_config::fragments::config_rules(&mut builder.fragments);
    }

    // Java: com/google/devtools/build/lib/rules/config/ConfigRules.java:57 ConfigRules.requires
    fn requires(&self) -> Vec<&'static dyn RuleSet> {
        vec![&CoreRules::INSTANCE, &PlatformRules::INSTANCE]
    }

    fn name(&self) -> &'static str {
        "ConfigRules"
    }
}

// Java: com/google/devtools/build/lib/rules/platform/PlatformRules.java:26 PlatformRules
pub struct PlatformRules;

impl PlatformRules {
    // Java: com/google/devtools/build/lib/rules/platform/PlatformRules.java:27 PlatformRules.INSTANCE
    pub const INSTANCE: PlatformRules = PlatformRules;
}

impl RuleSet for PlatformRules {
    // Java: com/google/devtools/build/lib/rules/platform/PlatformRules.java:34 PlatformRules.init
    fn init(&self, builder: &mut RuleSetBuilder) {
        blaze_packages::native_rules::rule_class_provider::platform_rules(&mut builder.rules);
        blaze_build_config::fragments::platform_rules(&mut builder.fragments);
    }

    // Java: com/google/devtools/build/lib/rules/platform/PlatformRules.java:47 PlatformRules.requires
    fn requires(&self) -> Vec<&'static dyn RuleSet> {
        vec![&CoreRules::INSTANCE]
    }

    fn name(&self) -> &'static str {
        "PlatformRules"
    }
}

/// `PROTO_RULES`.
pub struct ProtoRules;

// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:253 BazelRuleClassProvider.PROTO_RULES
pub static PROTO_RULES: ProtoRules = ProtoRules;

impl RuleSet for ProtoRules {
    // Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:256 BazelRuleClassProvider.PROTO_RULES.init
    fn init(&self, builder: &mut RuleSetBuilder) {
        // No rule class (blaze_packages registers its Starlark toplevel).
        blaze_build_config::fragments::proto_rules(&mut builder.fragments);
    }

    // Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:262 BazelRuleClassProvider.PROTO_RULES.requires
    fn requires(&self) -> Vec<&'static dyn RuleSet> {
        vec![&CoreRules::INSTANCE]
    }

    fn name(&self) -> &'static str {
        "PROTO_RULES"
    }
}

// Java: com/google/devtools/build/lib/bazel/rules/CcRules.java:31 CcRules
pub struct CcRules;

impl CcRules {
    // Java: com/google/devtools/build/lib/bazel/rules/CcRules.java:32 CcRules.INSTANCE
    pub const INSTANCE: CcRules = CcRules;
}

impl RuleSet for CcRules {
    // Java: com/google/devtools/build/lib/bazel/rules/CcRules.java:39 CcRules.init
    fn init(&self, builder: &mut RuleSetBuilder) {
        blaze_packages::native_rules::rule_class_provider::cc_rules(&mut builder.rules);
        blaze_build_config::fragments::cc_rules(&mut builder.fragments);
    }

    // Java: com/google/devtools/build/lib/bazel/rules/CcRules.java:75 CcRules.requires
    fn requires(&self) -> Vec<&'static dyn RuleSet> {
        vec![&CoreRules::INSTANCE, &PlatformRules::INSTANCE]
    }

    fn name(&self) -> &'static str {
        "CcRules"
    }
}

// Java: com/google/devtools/build/lib/bazel/rules/JavaRules.java:30 JavaRules
pub struct JavaRules;

impl JavaRules {
    // Java: com/google/devtools/build/lib/bazel/rules/JavaRules.java:31 JavaRules.INSTANCE
    pub const INSTANCE: JavaRules = JavaRules;
}

impl RuleSet for JavaRules {
    // Java: com/google/devtools/build/lib/bazel/rules/JavaRules.java:38 JavaRules.init
    fn init(&self, builder: &mut RuleSetBuilder) {
        blaze_packages::native_rules::rule_class_provider::java_rules(&mut builder.rules);
        blaze_build_config::fragments::java_rules(&mut builder.fragments);
    }

    // Java: com/google/devtools/build/lib/bazel/rules/JavaRules.java:69 JavaRules.requires
    fn requires(&self) -> Vec<&'static dyn RuleSet> {
        vec![&CoreRules::INSTANCE, &CcRules::INSTANCE]
    }

    fn name(&self) -> &'static str {
        "JavaRules"
    }
}

/// `ANDROID_RULES`.
pub struct AndroidRules;

// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:267 BazelRuleClassProvider.ANDROID_RULES
pub static ANDROID_RULES: AndroidRules = AndroidRules;

impl RuleSet for AndroidRules {
    // Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:273 BazelRuleClassProvider.ANDROID_RULES.init
    fn init(&self, builder: &mut RuleSetBuilder) {
        // No rule class (blaze_packages registers its Starlark toplevels).
        blaze_build_config::fragments::android_rules(&mut builder.fragments);
    }

    // Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:287 BazelRuleClassProvider.ANDROID_RULES.requires
    fn requires(&self) -> Vec<&'static dyn RuleSet> {
        vec![
            &CoreRules::INSTANCE,
            &CcRules::INSTANCE,
            &JavaRules::INSTANCE,
        ]
    }

    fn name(&self) -> &'static str {
        "ANDROID_RULES"
    }
}

/// `PYTHON_RULES`.
pub struct PythonRules;

// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:292 BazelRuleClassProvider.PYTHON_RULES
pub static PYTHON_RULES: PythonRules = PythonRules;

impl RuleSet for PythonRules {
    // Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:302 BazelRuleClassProvider.PYTHON_RULES.init
    fn init(&self, builder: &mut RuleSetBuilder) {
        // No rule class (blaze_packages registers its Starlark toplevels).
        blaze_build_config::fragments::python_rules(&mut builder.fragments);
    }

    // Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:314 BazelRuleClassProvider.PYTHON_RULES.requires
    fn requires(&self) -> Vec<&'static dyn RuleSet> {
        vec![&CoreRules::INSTANCE, &CcRules::INSTANCE]
    }

    fn name(&self) -> &'static str {
        "PYTHON_RULES"
    }
}

// Java: com/google/devtools/build/lib/bazel/rules/ObjcRules.java:28 ObjcRules
pub struct ObjcRules;

impl ObjcRules {
    // Java: com/google/devtools/build/lib/bazel/rules/ObjcRules.java:29 ObjcRules.INSTANCE
    pub const INSTANCE: ObjcRules = ObjcRules;
}

impl RuleSet for ObjcRules {
    // Java: com/google/devtools/build/lib/bazel/rules/ObjcRules.java:36 ObjcRules.init
    fn init(&self, builder: &mut RuleSetBuilder) {
        blaze_packages::native_rules::rule_class_provider::objc_rules(&mut builder.rules);
        blaze_build_config::fragments::objc_rules(&mut builder.fragments);
    }

    // Java: com/google/devtools/build/lib/bazel/rules/ObjcRules.java:50 ObjcRules.requires
    fn requires(&self) -> Vec<&'static dyn RuleSet> {
        vec![&CoreRules::INSTANCE, &CcRules::INSTANCE]
    }

    fn name(&self) -> &'static str {
        "ObjcRules"
    }
}

// Java: com/google/devtools/build/lib/rules/test/TestingSupportRules.java:27 TestingSupportRules
pub struct TestingSupportRules;

impl TestingSupportRules {
    // Java: com/google/devtools/build/lib/rules/test/TestingSupportRules.java:28 TestingSupportRules.INSTANCE
    pub const INSTANCE: TestingSupportRules = TestingSupportRules;
}

impl RuleSet for TestingSupportRules {
    // Java: com/google/devtools/build/lib/rules/test/TestingSupportRules.java:35 TestingSupportRules.init
    fn init(&self, _builder: &mut RuleSetBuilder) {
        // No rule class and no fragment (blaze_packages registers its Starlark bootstrap).
    }

    // Java: com/google/devtools/build/lib/rules/test/TestingSupportRules.java:46 TestingSupportRules.requires
    fn requires(&self) -> Vec<&'static dyn RuleSet> {
        vec![&CoreRules::INSTANCE]
    }

    fn name(&self) -> &'static str {
        "TestingSupportRules"
    }
}

/// `PACKAGING_RULES`.
pub struct PackagingRules;

// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:319 BazelRuleClassProvider.PACKAGING_RULES
pub static PACKAGING_RULES: PackagingRules = PackagingRules;

impl RuleSet for PackagingRules {
    // Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:322 BazelRuleClassProvider.PACKAGING_RULES.init
    fn init(&self, _builder: &mut RuleSetBuilder) {
        // No rule class and no fragment (blaze_packages registers its Starlark toplevels).
    }

    fn name(&self) -> &'static str {
        "PACKAGING_RULES"
    }
}

// Java: com/google/devtools/build/lib/bazel/rules/ToolchainRules.java:25 ToolchainRules
pub struct ToolchainRules;

impl ToolchainRules {
    // Java: com/google/devtools/build/lib/bazel/rules/ToolchainRules.java:26 ToolchainRules.INSTANCE
    pub const INSTANCE: ToolchainRules = ToolchainRules;
}

impl RuleSet for ToolchainRules {
    // Java: com/google/devtools/build/lib/bazel/rules/ToolchainRules.java:33 ToolchainRules.init
    fn init(&self, builder: &mut RuleSetBuilder) {
        blaze_packages::native_rules::rule_class_provider::toolchain_rules(&mut builder.rules);
    }

    // Java: com/google/devtools/build/lib/bazel/rules/ToolchainRules.java:40 ToolchainRules.requires
    fn requires(&self) -> Vec<&'static dyn RuleSet> {
        vec![
            &CoreRules::INSTANCE,
            &CcRules::INSTANCE,
            &JavaRules::INSTANCE,
        ]
    }

    fn name(&self) -> &'static str {
        "ToolchainRules"
    }
}

/// `RULE_SETS`, in their order.
// Java: com/google/devtools/build/lib/bazel/rules/BazelRuleClassProvider.java:327 BazelRuleClassProvider.RULE_SETS
pub fn rule_sets() -> [&'static dyn RuleSet; 14] {
    [
        &BAZEL_SETUP,
        &CoreRules::INSTANCE,
        &GenericRules::INSTANCE,
        &ConfigRules::INSTANCE,
        &PlatformRules::INSTANCE,
        &PROTO_RULES,
        &CcRules::INSTANCE,
        &JavaRules::INSTANCE,
        &ANDROID_RULES,
        &PYTHON_RULES,
        &ObjcRules::INSTANCE,
        &TestingSupportRules::INSTANCE,
        &PACKAGING_RULES,
        // This rule set is a little special: it needs to depend on every configuration fragment
        // that has Make variables, so we put it last.
        &ToolchainRules::INSTANCE,
    ]
}
