//! Analysis-time resolution of late-bound defaults (Java `LateBoundDefault.resolve` of each
//! late-bound default object).
//!
//! In Java every `LateBoundDefault` carries its own resolver lambda. Blaze's loading-phase
//! `blaze_packages::attribute::LateBoundDefault` only names its resolver
//! (`get_resolver_name()`); the resolvers themselves are ported here, keyed by that name.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, RwLock};

use blaze_build_config::build_configuration_value::BuildConfigurationValue;
use blaze_build_config::build_options::StarlarkOptionValue;
use blaze_build_config::fragment::Fragment;
use blaze_build_config::fragments::android_configuration::AndroidConfiguration;
use blaze_build_config::fragments::apple_configuration::AppleConfiguration;
use blaze_build_config::fragments::bazel_python_configuration::BazelPythonConfiguration;
use blaze_build_config::fragments::coverage_configuration::CoverageConfiguration;
use blaze_build_config::fragments::cpp_configuration::CppConfiguration;
use blaze_build_config::fragments::j2objc_configuration::J2ObjcConfiguration;
use blaze_build_config::fragments::java_configuration::JavaConfiguration;
use blaze_build_config::fragments::proto_configuration::ProtoConfiguration;
use blaze_build_config::fragments::python_configuration::PythonConfiguration;
use blaze_build_config::fragments::test_configuration::TestConfiguration;
use blaze_cmdline::Label;
use blaze_optdefs::fragment::core_options::CoreOptions;
use blaze_optdefs::fragment::run_under::RunUnder;
use blaze_packages::attribute::{AttributeMap, LateBoundDefault};
use blaze_packages::native_rules::config_rule_classes::ConfigSettingRule;
use blaze_packages::rule_class::rule_class::STARLARK_BUILD_SETTING_DEFAULT_ATTR_NAME;
use blaze_packages::target::Rule;
use blaze_packages::types::{AttrValue, Type};

/// The `input` argument of Java `LateBoundDefault.resolve(rule, attributes, input)`: the
/// configuration (`BuildConfigurationValue.class`), a fragment, or null (`Void.class`).
#[derive(Clone, Copy)]
pub enum LateBoundInput<'a> {
    Configuration(&'a BuildConfigurationValue),
    Fragment(&'a dyn Fragment),
    Null,
}

impl<'a> LateBoundInput<'a> {
    fn configuration(self) -> Option<&'a BuildConfigurationValue> {
        match self {
            LateBoundInput::Configuration(c) => Some(c),
            _ => None,
        }
    }

    /// The fragment a resolver of fragment class `T` receives (Java's typed `FragmentT input`).
    pub fn fragment<T: Fragment>(self) -> &'a T {
        match self {
            LateBoundInput::Fragment(f) => f.as_any().downcast_ref::<T>().unwrap_or_else(|| {
                panic!(
                    "ClassCastException: fragment is not a {}",
                    std::any::type_name::<T>()
                )
            }),
            _ => panic!("NullPointerException: late-bound default without its fragment"),
        }
    }
}

fn label(l: Option<&Label>) -> Option<AttrValue> {
    l.cloned().map(AttrValue::Label)
}

/// The ten native late-bound defaults and the tests' constant one, each with an arm in `resolve`.
/// blaze_packages names every `LateBoundDefault` it creates with one of them or with
/// `configuration_field:<fragment>:<name>`, except `alwaysNull` (the server thread's audit, root
/// 2026-12-12); tests name `LateBoundDefault.fromConstantForTesting` themselves.
const NAMED_RESOLVERS: &str = "BaseRuleClasses.ACTION_LISTENER, JavaSemantics.JAVA_PLUGINS, \
     TestAspects.PLUGINS_LABEL_LIST, BaseRuleClasses.coverageSupportAttribute, \
     BaseRuleClasses.coverageReportGeneratorAttribute, BaseRuleClasses.RUN_UNDER_EXEC_CONFIG, \
     BaseRuleClasses.RUN_UNDER_TARGET_CONFIG, LabelBuildSettings.ACTUAL, \
     ConfigSettingRule.FLAG_ALIAS_REFERENCES, CcLibcTopAlias.SYSROOT, \
     LateBoundDefault.fromConstantForTesting";

/// Java `lateBoundDefault.resolve(rule, attributes, input)`.
// Java: com/google/devtools/build/lib/packages/Attribute.java:1594 Attribute.LateBoundDefault.resolve
pub fn resolve(
    late_bound_default: &LateBoundDefault,
    rule: Option<&Rule>,
    attributes: &dyn AttributeMap,
    input: LateBoundInput<'_>,
) -> Option<AttrValue> {
    let Some(name) = late_bound_default.get_resolver_name() else {
        // `LateBoundDefault.alwaysNull()` and defaults whose resolver is not named.
        if late_bound_default.kind() == blaze_packages::attribute::LateBoundDefaultKind::AlwaysNull
        {
            // Java: com/google/devtools/build/lib/packages/Attribute.java:1594 Attribute.AlwaysNullLateBoundDefault.resolve
            return None;
        }
        unreachable!(
            "late-bound default without a resolver {late_bound_default:?}: blaze_packages names \
             the resolver of every LateBoundDefault it creates ({NAMED_RESOLVERS}, or a \
             configuration field) except alwaysNull (Attribute.java:1640), handled above"
        );
    };
    if let Some(field) = name.strip_prefix("configuration_field:") {
        let (fragment, field_name) = field
            .split_once(':')
            .expect("configuration_field:<fragment>:<name>");
        return resolve_configuration_field(fragment, field_name, input);
    }
    match name {
        // Java: com/google/devtools/build/lib/analysis/BaseRuleClasses.java:120 BaseRuleClasses.ACTION_LISTENER
        "BaseRuleClasses.ACTION_LISTENER" => {
            let configuration = input.configuration()?;
            Some(AttrValue::LabelList(get_action_listeners(configuration)))
        }
        // Java: com/google/devtools/build/lib/rules/java/JavaSemantics.java:50 JavaSemantics.JAVA_PLUGINS
        "JavaSemantics.JAVA_PLUGINS" => Some(AttrValue::LabelList(
            input.fragment::<JavaConfiguration>().get_plugins().to_vec(),
        )),
        // The late-bound default of the tests' `late_bound_dep` mock rule
        // (blaze_sky_top testing/test_aspects.rs).
        // Java: src/test/java/com/google/devtools/build/lib/analysis/util/TestAspects.java:1133 TestAspects.PLUGINS_LABEL_LIST
        "TestAspects.PLUGINS_LABEL_LIST" => Some(AttrValue::LabelList(
            input.fragment::<JavaConfiguration>().get_plugins().to_vec(),
        )),
        // Java: com/google/devtools/build/lib/analysis/BaseRuleClasses.java:128 BaseRuleClasses.COVERAGE_SUPPORT_CONFIGURATION_RESOLVER
        "BaseRuleClasses.coverageSupportAttribute" => Some(AttrValue::Label(
            input
                .fragment::<TestConfiguration>()
                .get_coverage_support()
                .clone(),
        )),
        // Java: com/google/devtools/build/lib/analysis/BaseRuleClasses.java:142 BaseRuleClasses.COVERAGE_REPORT_GENERATOR_CONFIGURATION_RESOLVER
        "BaseRuleClasses.coverageReportGeneratorAttribute" => {
            label(input.fragment::<CoverageConfiguration>().report_generator())
        }
        // Java: com/google/devtools/build/lib/analysis/BaseRuleClasses.java:162 BaseRuleClasses.RUN_UNDER_EXEC_CONFIG
        "BaseRuleClasses.RUN_UNDER_EXEC_CONFIG" => {
            let config = input.configuration()?;
            if config.is_exec_configuration()
                // This is the opposite of RUN_UNDER_TARGET_CONFIG, so both can't be non-null.
                || !run_under_exec_config_for_tests(config)
                || get_run_under(config).is_none()
            {
                return None;
            }
            run_under_label(config)
        }
        // Java: com/google/devtools/build/lib/analysis/BaseRuleClasses.java:184 BaseRuleClasses.RUN_UNDER_TARGET_CONFIG
        "BaseRuleClasses.RUN_UNDER_TARGET_CONFIG" => {
            let config = input.configuration()?;
            if config.is_exec_configuration()
                // This is the opposite of RUN_UNDER_EXEC_CONFIG, so both can't be non-null.
                || run_under_exec_config_for_tests(config)
                || get_run_under(config).is_none()
            {
                return None;
            }
            run_under_label(config)
        }
        // Java: com/google/devtools/build/lib/rules/LabelBuildSettings.java:62 LabelBuildSettings.ACTUAL
        "LabelBuildSettings.ACTUAL" => {
            let (Some(rule), Some(configuration)) = (rule, input.configuration()) else {
                return attributes.get(STARLARK_BUILD_SETTING_DEFAULT_ATTR_NAME, Type::NodepLabel);
            };
            let command_line_value = configuration
                .get_options()
                .get_starlark_options()
                .get(rule.get_label());
            let Some(command_line_value) = command_line_value else {
                return attributes.get(STARLARK_BUILD_SETTING_DEFAULT_ATTR_NAME, Type::NodepLabel);
            };
            match command_line_value {
                StarlarkOptionValue::Label(l) => Some(AttrValue::Label(l.clone())),
                other => panic!(
                    "the value of {} should have been converted to a label already, but its type is {:?}",
                    rule.get_label(),
                    other
                ),
            }
        }
        // Java: com/google/devtools/build/lib/rules/config/ConfigRuleClasses.java:172 ConfigRuleClasses.ConfigSettingRule.FLAG_ALIAS_REFERENCES
        "ConfigSettingRule.FLAG_ALIAS_REFERENCES" => {
            let configuration = input.configuration()?;
            let Some(AttrValue::StringDict(settings)) =
                attributes.get(ConfigSettingRule::SETTINGS_ATTRIBUTE, Type::StringDict)
            else {
                // Only true for tests.
                return Some(AttrValue::LabelList(Vec::new()));
            };
            let command_line_flag_aliases = configuration
                .get_options()
                .get::<CoreOptions>()
                .expect("CoreOptions")
                .get_command_line_flag_aliases();
            let mut user_defined_flags = Vec::new();
            for flag_name in settings.keys() {
                if let Some((_, user_defined_flag)) = command_line_flag_aliases
                    .iter()
                    .find(|(k, _)| k == flag_name)
                {
                    user_defined_flags.push(user_defined_flag.clone());
                }
            }
            Some(AttrValue::LabelList(user_defined_flags))
        }
        // Java: com/google/devtools/build/lib/rules/cpp/CcLibcTopAlias.java:30 CcLibcTopAlias.getSysrootAttribute
        "CcLibcTopAlias.SYSROOT" => {
            label(input.fragment::<CppConfiguration>().get_libc_top_label())
        }
        // `(rule, attributes, unused) -> defaultValue`: the constant, which is also what the
        // default's evaluator returns (`(rule) -> checkNotNull(defaultValue)`).
        // Java: com/google/devtools/build/lib/packages/Attribute.java:1637 Attribute.LateBoundDefault.fromConstantForTesting
        "LateBoundDefault.fromConstantForTesting" => {
            late_bound_default.get_default(rule.map(|r| {
                r as &dyn blaze_packages::target::rule_or_macro_instance::RuleOrMacroInstance
            }))
        }
        other => {
            if let Some(resolver) = resolver_for_testing(other) {
                return resolver(rule, attributes, input);
            }
            unreachable!(
                "resolver {other}: blaze_packages names only the resolvers above \
                 ({NAMED_RESOLVERS}), and no test registered it"
            )
        }
    }
}

/// A resolver a test registers: Java's `Resolver<FragmentT, ValueT>` lambda,
/// `(rule, attributes, input) -> value`.
// Java: com/google/devtools/build/lib/packages/Attribute.java:1623 Attribute.LateBoundDefault.Resolver
pub type ResolverForTesting = Arc<
    dyn Fn(Option<&Rule>, &dyn AttributeMap, LateBoundInput<'_>) -> Option<AttrValue> + Send + Sync,
>;

static RESOLVERS_FOR_TESTING: LazyLock<RwLock<HashMap<String, ResolverForTesting>>> =
    LazyLock::new(Default::default);

/// Registers `resolver` under `name`, the resolver name of a test's `LateBoundDefault`
/// (`with_resolver_name`); [`resolve`] calls it for that name.
///
/// PORT: test seam (class B, root 2026-12-13). A Java test passes its resolver lambda into the
/// `LateBoundDefault` (`SimpleLateBoundDefault.resolver`, Attribute.java:1582); the port names
/// resolvers instead, because the resolver's input types (`Fragment`,
/// `BuildConfigurationValue`) are in crates above blaze_packages, so a test registers its
/// lambda here under a name of its own. Not for product code: every product resolver is an arm
/// of [`resolve`].
#[doc(hidden)]
pub fn register_resolver_for_testing(name: &str, resolver: ResolverForTesting) {
    RESOLVERS_FOR_TESTING
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(name.to_owned(), resolver);
}

/// The resolver a test registered under `name` (see [`register_resolver_for_testing`]).
fn resolver_for_testing(name: &str) -> Option<ResolverForTesting> {
    RESOLVERS_FOR_TESTING
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(name)
        .cloned()
}

/// Java `StarlarkLateBoundDefault.resolve`: invokes the fragment's
/// `@StarlarkConfigurationField(name = field_name)` method.
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkLateBoundDefault.java:58 StarlarkLateBoundDefault.resolve
fn resolve_configuration_field(
    fragment: &str,
    field_name: &str,
    input: LateBoundInput<'_>,
) -> Option<AttrValue> {
    match (fragment, field_name) {
        // Java: com/google/devtools/build/lib/analysis/test/CoverageConfiguration.java:90 CoverageConfiguration.outputGenerator
        ("coverage", "output_generator") => {
            label(input.fragment::<CoverageConfiguration>().output_generator())
        }
        // Java: com/google/devtools/build/lib/rules/apple/AppleConfiguration.java:325 AppleConfiguration.getXcodeConfigLabel
        ("apple", "xcode_config_label") => label(Some(
            input
                .fragment::<AppleConfiguration>()
                .get_xcode_config_label(),
        )),
        ("cpp", _) => {
            let cpp = input.fragment::<CppConfiguration>();
            match field_name {
                // Java: com/google/devtools/build/lib/rules/cpp/CppConfiguration.java:310 CppConfiguration.getFdoZipper
                "zipper" => cpp.get_fdo_zipper().map(AttrValue::Label),
                // Java: com/google/devtools/build/lib/rules/cpp/CppConfiguration.java:428 CppConfiguration.customMalloc
                "custom_malloc" => label(cpp.custom_malloc()),
                // Java: com/google/devtools/build/lib/rules/cpp/CppConfiguration.java:633 CppConfiguration.getFdoOptimizeLabel
                "fdo_optimize" => label(cpp.get_fdo_optimize_label()),
                // Java: com/google/devtools/build/lib/rules/cpp/CppConfiguration.java:692 CppConfiguration.getFdoPrefetchHintsLabel
                "fdo_prefetch_hints" => label(cpp.get_fdo_prefetch_hints_label()),
                // Java: com/google/devtools/build/lib/rules/cpp/CppConfiguration.java:312 CppConfiguration.getFdoProfileLabel
                "fdo_profile" => label(cpp.get_fdo_profile_label()),
                // Java: com/google/devtools/build/lib/rules/cpp/CppConfiguration.java:704 CppConfiguration.getCSFdoProfileLabel
                "cs_fdo_profile" => label(cpp.get_cs_fdo_profile_label()),
                // Java: com/google/devtools/build/lib/rules/cpp/CppConfiguration.java:712 CppConfiguration.getPropellerOptimizeLabel
                "propeller_optimize" => label(cpp.get_propeller_optimize_label()),
                // Java: com/google/devtools/build/lib/rules/cpp/CppConfiguration.java:315 CppConfiguration.getXFdoProfileLabel
                "xbinary_fdo" => label(cpp.get_x_fdo_profile_label()),
                // Java: com/google/devtools/build/lib/rules/cpp/CppConfiguration.java:314 CppConfiguration.getMemProfProfileLabel
                "memprof_profile" => label(cpp.get_mem_prof_profile_label()),
                // Java: com/google/devtools/build/lib/rules/cpp/CppConfiguration.java:757 CppConfiguration.getLibcTopLabel
                "libc_top" => label(cpp.get_libc_top_label()),
                // Java: com/google/devtools/build/lib/rules/cpp/CppConfiguration.java:959 CppConfiguration.getProtoProfilePath
                "proto_profile_path" => label(cpp.get_proto_profile_path()),
                other => unreachable!(
                    "configuration field {fragment}.{other}: configuration_field() accepts only \
                     the fields of CONFIGURATION_FIELDS (blaze_packages bzl_globals.rs), each of \
                     which has an arm here; Java rejects any other name when the attribute is \
                     defined (StarlarkLateBoundDefault.java:239 forConfigurationField)"
                ),
            }
        }
        ("java", _) => {
            let java = input.fragment::<JavaConfiguration>();
            match field_name {
                // Java: com/google/devtools/build/lib/rules/java/JavaConfiguration.java:241 JavaConfiguration.getJavaLauncherLabel
                "launcher" => label(java.get_java_launcher_label()),
                // Java: com/google/devtools/build/lib/rules/java/JavaConfiguration.java:251 JavaConfiguration.getProguardBinary
                "proguard_top" => label(java.get_proguard_binary()),
                // Java: com/google/devtools/build/lib/rules/java/JavaConfiguration.java:309 JavaConfiguration.getBytecodeOptimizerLabel
                "bytecode_optimizer" => label(java.get_bytecode_optimizer_label()),
                // Java: com/google/devtools/build/lib/rules/java/JavaConfiguration.java:323 JavaConfiguration.getBytecodeOptimizerLabelForJavaToolchain
                "java_toolchain_bytecode_optimizer" => {
                    label(java.get_bytecode_optimizer_label_for_java_toolchain())
                }
                // Java: com/google/devtools/build/lib/rules/java/JavaConfiguration.java:334 JavaConfiguration.getLocalJavaOptimizationConfiguration
                "local_java_optimization_configuration" => {
                    label(java.get_local_java_optimization_configuration())
                }
                other => unreachable!(
                    "configuration field {fragment}.{other}: configuration_field() accepts only \
                     the fields of CONFIGURATION_FIELDS (blaze_packages bzl_globals.rs), each of \
                     which has an arm here; Java rejects any other name when the attribute is \
                     defined (StarlarkLateBoundDefault.java:239 forConfigurationField)"
                ),
            }
        }
        // Java: com/google/devtools/build/lib/bazel/rules/python/BazelPythonConfiguration.java:127 BazelPythonConfiguration.getPythonTop
        ("bazel_py", "python_top") => label(
            input
                .fragment::<BazelPythonConfiguration>()
                .get_python_top(),
        ),
        // Java: com/google/devtools/build/lib/rules/objc/J2ObjcConfiguration.java:106 J2ObjcConfiguration.deadCodeReport
        ("j2objc", "dead_code_report") => {
            label(input.fragment::<J2ObjcConfiguration>().dead_code_report())
        }
        ("proto", _) => {
            let proto = input.fragment::<ProtoConfiguration>();
            match field_name {
                // Java: com/google/devtools/build/lib/rules/proto/ProtoConfiguration.java:193 ProtoConfiguration.protoCompiler
                "proto_compiler" => label(proto.proto_compiler()),
                // Java: com/google/devtools/build/lib/rules/proto/ProtoConfiguration.java:202 ProtoConfiguration.protoToolchainForJava
                "proto_toolchain_for_java" => label(proto.proto_toolchain_for_java()),
                // Java: com/google/devtools/build/lib/rules/proto/ProtoConfiguration.java:211 ProtoConfiguration.protoToolchainForJ2objc
                "proto_toolchain_for_j2objc" => label(proto.proto_toolchain_for_j2objc()),
                // Java: com/google/devtools/build/lib/rules/proto/ProtoConfiguration.java:220 ProtoConfiguration.protoToolchainForJavaLite
                "proto_toolchain_for_java_lite" => label(proto.proto_toolchain_for_java_lite()),
                // Java: com/google/devtools/build/lib/rules/proto/ProtoConfiguration.java:229 ProtoConfiguration.protoToolchainForCc
                "proto_toolchain_for_cc" => label(proto.proto_toolchain_for_cc()),
                other => unreachable!(
                    "configuration field {fragment}.{other}: configuration_field() accepts only \
                     the fields of CONFIGURATION_FIELDS (blaze_packages bzl_globals.rs), each of \
                     which has an arm here; Java rejects any other name when the attribute is \
                     defined (StarlarkLateBoundDefault.java:239 forConfigurationField)"
                ),
            }
        }
        ("android", _) => {
            let android = input.fragment::<AndroidConfiguration>();
            match field_name {
                // Java: com/google/devtools/build/lib/rules/android/AndroidConfiguration.java:1390 AndroidConfiguration.getLegacyMainDexListGenerator
                "legacy_main_dex_list_generator" => {
                    label(android.get_legacy_main_dex_list_generator())
                }
                // Java: com/google/devtools/build/lib/rules/android/AndroidConfiguration.java:1399 AndroidConfiguration.getOptimizingDexer
                "optimizing_dexer" => label(android.get_optimizing_dexer()),
                other => unreachable!(
                    "configuration field {fragment}.{other}: configuration_field() accepts only \
                     the fields of CONFIGURATION_FIELDS (blaze_packages bzl_globals.rs), each of \
                     which has an arm here; Java rejects any other name when the attribute is \
                     defined (StarlarkLateBoundDefault.java:239 forConfigurationField)"
                ),
            }
        }
        // Java: com/google/devtools/build/lib/rules/python/PythonConfiguration.java:151 PythonConfiguration.getNativeRulesAllowlist
        ("py", "native_rules_allowlist") => label(
            input
                .fragment::<PythonConfiguration>()
                .get_native_rules_allowlist(),
        ),
        (fragment, field) => unreachable!(
            "configuration field {fragment}.{field}: configuration_field() accepts only \
             the fields of CONFIGURATION_FIELDS (blaze_packages bzl_globals.rs), each of \
             which has an arm here; Java rejects any other name when the attribute is \
             defined (StarlarkLateBoundDefault.java:239 forConfigurationField)"
        ),
    }
}

/// Java `BuildConfigurationValue.getActionListeners`.
// Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationValue.java:796 BuildConfigurationValue.getActionListeners
fn get_action_listeners(configuration: &BuildConfigurationValue) -> Vec<Label> {
    core_options(configuration)
        .action_listeners
        .iter()
        .map(|l| l.get().clone())
        .collect()
}

/// Java `BuildConfigurationValue.getRunUnder`.
// Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationValue.java:741 BuildConfigurationValue.getRunUnder
fn get_run_under(configuration: &BuildConfigurationValue) -> Option<&RunUnder> {
    core_options(configuration).run_under.as_ref()
}

/// Java `BuildConfigurationValue.runUnderExecConfigForTests`.
// Java: com/google/devtools/build/lib/analysis/config/BuildConfigurationValue.java:746 BuildConfigurationValue.runUnderExecConfigForTests
fn run_under_exec_config_for_tests(configuration: &BuildConfigurationValue) -> bool {
    core_options(configuration).bazel_test_exec_run_under
}

/// `config.getRunUnder() instanceof LabelRunUnder runUnder ? runUnder.label() : null`.
fn run_under_label(configuration: &BuildConfigurationValue) -> Option<AttrValue> {
    match get_run_under(configuration) {
        Some(RunUnder::LabelRunUnder { label, .. }) => Some(AttrValue::Label(label.clone())),
        _ => None,
    }
}

fn core_options(configuration: &BuildConfigurationValue) -> &CoreOptions {
    configuration
        .get_options()
        .get::<CoreOptions>()
        .expect("CoreOptions")
}

#[cfg(test)]
mod tests {
    use super::*;

    use blaze_packages::attribute::{Attribute, DependencyFilter};
    use blaze_packages::package::PackageArgs;

    /// An attribute map the seam's resolver does not read.
    struct NoAttributes(Label);

    impl AttributeMap for NoAttributes {
        fn get_label(&self) -> &Label {
            &self.0
        }
        fn has(&self, _: &str) -> bool {
            false
        }
        fn has_typed(&self, _: &str, _: Type) -> bool {
            false
        }
        fn get(&self, _: &str, _: Type) -> Option<AttrValue> {
            None
        }
        fn is_configurable(&self, _: &str) -> bool {
            false
        }
        fn get_attribute_names(&self) -> Vec<String> {
            Vec::new()
        }
        fn get_attribute_type(&self, _: &str) -> Option<Type> {
            None
        }
        fn get_attribute_definition(&self, _: &str) -> Option<&Attribute> {
            None
        }
        fn is_attribute_value_explicitly_specified(&self, _: &str) -> bool {
            false
        }
        fn visit_all_labels(&self, _: &mut dyn FnMut(&Attribute, &Label)) {}
        fn visit_labels(&self, _: &str, _: &mut dyn FnMut(&Label)) {}
        fn visit_labels_with_filter(
            &self,
            _: &DependencyFilter,
            _: &mut dyn FnMut(&Attribute, &Label),
        ) {
        }
        fn get_package_args(&self) -> PackageArgs {
            unreachable!("the seam's resolver reads no package args")
        }
    }

    #[test]
    fn a_registered_resolver_resolves_its_named_default() {
        let dep = Label::parse_canonical("//pkg:dep").unwrap();
        let resolved = dep.clone();
        register_resolver_for_testing(
            "LateBoundDefaultsTest.registered",
            Arc::new(move |rule, _attributes, input| {
                assert!(rule.is_none());
                assert!(matches!(input, LateBoundInput::Null));
                Some(AttrValue::Label(resolved.clone()))
            }),
        );
        let late_bound_default = LateBoundDefault::label_from_target_configuration("Void", None)
            .with_resolver_name("LateBoundDefaultsTest.registered");
        let attributes = NoAttributes(Label::parse_canonical("//pkg:x").unwrap());
        assert_eq!(
            resolve(&late_bound_default, None, &attributes, LateBoundInput::Null),
            Some(AttrValue::Label(dep))
        );
    }

    #[test]
    #[should_panic(expected = "resolver LateBoundDefaultsTest.unregistered")]
    fn an_unregistered_resolver_name_is_unreachable() {
        let late_bound_default = LateBoundDefault::label_from_target_configuration("Void", None)
            .with_resolver_name("LateBoundDefaultsTest.unregistered");
        let attributes = NoAttributes(Label::parse_canonical("//pkg:x").unwrap());
        resolve(&late_bound_default, None, &attributes, LateBoundInput::Null);
    }
}
