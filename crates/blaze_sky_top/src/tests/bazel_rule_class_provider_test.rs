//! Port of `BazelRuleClassProviderTest`: tests consistency of the rule sets of
//! `BazelRuleClassProvider`.

use std::collections::HashSet;
use std::sync::Arc;

use blaze_analysis::rule_sets::{
    ANDROID_RULES, BAZEL_SETUP, CcRules, ConfigRules, CoreRules, GenericRules, JavaRules,
    ObjcRules, PROTO_RULES, PYTHON_RULES, RuleSet, RuleSetBuilder, ToolchainRules,
};
use blaze_build_config::build_options::BuildOptions;
use blaze_build_config::fragment::{FragmentRegistry, required_options};
use blaze_build_config::fragment_options_class::{
    CORE_OPTIONS, SHELL_CONFIGURATION_OPTIONS, STRICT_ACTION_ENV_OPTIONS,
};
use blaze_optdefs::fragment::bazel_rule_class_provider::BazelRuleClassProviderStrictActionEnvOptions;
use blaze_optdefs::fragment::shell_configuration::ShellConfigurationOptions;
use blaze_options::{Foreign, Options};
use blaze_packages::native_rules::rule_class_provider::RuleClassProvider;
use blaze_vfs::PathFragment;

use crate::testing::BuildViewTestCase;
use crate::testing::build_view_test_case::exec_options;

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:52 BazelRuleClassProviderTest.checkConfigConsistency
fn check_config_consistency(provider: &RuleClassProvider, registry: &FragmentRegistry) {
    // Check that every fragment required by a rule is present.
    let configuration_fragments = registry.get_all_fragments();
    for rule_class in provider.get_rule_class_map().values() {
        for fragment in rule_class
            .get_configuration_fragment_policy()
            .get_required_configuration_fragments()
        {
            // PORT: Blaze's policy names a required fragment by its simple class name, and the
            // registry holds fragment classes; Java compares the classes
            // (BazelRuleClassProviderTest.java:58). The names are compared here, and
            // `blaze_only_fragment_simple_names_do_not_collide` shows a name stands for one class.
            assert!(
                configuration_fragments
                    .iter()
                    .any(|f| f.get_simple_name() == fragment),
                "{}: {fragment} is not in {:?}",
                rule_class.get_name(),
                configuration_fragments
                    .iter()
                    .map(|f| f.get_simple_name())
                    .collect::<Vec<_>>()
            );
        }
    }

    let config_options = registry.get_options_classes();
    for fragment_class in configuration_fragments.iter() {
        // Check that every options class required for fragment creation is provided.
        for options in required_options(fragment_class) {
            assert!(
                config_options.contains(&options),
                "{} is not in the options classes",
                options.get_simple_name()
            );
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:72 BazelRuleClassProviderTest.checkModule
fn check_module(top: &'static dyn RuleSet) {
    let mut builder = RuleSetBuilder::new();
    builder
        .rules
        .set_tools_repository(blaze_cmdline::repository_name::BAZEL_TOOLS.clone());
    let mut result: Vec<&'static dyn RuleSet> = Vec::new();
    let mut names: HashSet<&'static str> = HashSet::new();
    names.insert(BAZEL_SETUP.name());
    result.push(&BAZEL_SETUP);
    collect_transitive_closure(&mut result, &mut names, top);
    for module in result {
        module.init(&mut builder);
    }
    let (provider, registry) = builder.build();
    check_config_consistency(&provider, &registry);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:86 BazelRuleClassProviderTest.collectTransitiveClosure
fn collect_transitive_closure(
    result: &mut Vec<&'static dyn RuleSet>,
    names: &mut HashSet<&'static str>,
    module: &'static dyn RuleSet,
) {
    // `Set.add`: a rule set's identity is its name (see `RuleSet::name`).
    if names.insert(module.name()) {
        result.push(module);
        for dep in module.requires() {
            collect_transitive_closure(result, names, dep);
        }
    }
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:95 BazelRuleClassProviderTest.coreConsistency
#[test]
fn core_consistency() {
    check_module(&CoreRules::INSTANCE);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:100 BazelRuleClassProviderTest.genericConsistency
#[test]
fn generic_consistency() {
    check_module(&GenericRules::INSTANCE);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:105 BazelRuleClassProviderTest.configConsistency
#[test]
fn config_consistency() {
    check_module(&ConfigRules::INSTANCE);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:110 BazelRuleClassProviderTest.protoConsistency
#[test]
fn proto_consistency() {
    check_module(&PROTO_RULES);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:115 BazelRuleClassProviderTest.cppConsistency
#[test]
fn cpp_consistency() {
    check_module(&CcRules::INSTANCE);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:120 BazelRuleClassProviderTest.javaConsistency
#[test]
fn java_consistency() {
    check_module(&JavaRules::INSTANCE);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:125 BazelRuleClassProviderTest.pythonConsistency
#[test]
fn python_consistency() {
    check_module(&PYTHON_RULES);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:130 BazelRuleClassProviderTest.androidConsistency
#[test]
fn android_consistency() {
    check_module(&ANDROID_RULES);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:135 BazelRuleClassProviderTest.objcConsistency
#[test]
fn objc_consistency() {
    check_module(&ObjcRules::INSTANCE);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:140 BazelRuleClassProviderTest.toolchainConsistency
#[test]
fn toolchain_consistency() {
    check_module(&ToolchainRules::INSTANCE);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:145 BazelRuleClassProviderTest.strictActionEnv
#[test]
fn strict_action_env() {
    let options = BuildOptions::of_args(
        &[
            &CORE_OPTIONS,
            &SHELL_CONFIGURATION_OPTIONS,
            &STRICT_ACTION_ENV_OPTIONS,
        ],
        &["--experimental_strict_action_env", "--action_env=FOO=bar"],
    )
    .unwrap_or_else(|e| panic!("{}", e.get_message()));

    let env = blaze_build_config::action_environment::shell_action_env(&options);
    assert_eq!(
        env.get_fixed_env().get("PATH").map(String::as_str),
        Some("/bin:/usr/bin:/usr/local/bin")
    );
    assert_eq!(
        env.get_fixed_env().get("FOO").map(String::as_str),
        Some("bar")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:163 BazelRuleClassProviderTest.pathOrDefaultOnLinux
#[test]
fn path_or_default_on_linux() {
    use blaze_build_config::action_environment::path_or_default;
    assert_eq!(path_or_default(None, None), "/bin:/usr/bin:/usr/local/bin");
    assert_eq!(
        path_or_default(Some("/not/bin"), None),
        "/bin:/usr/bin:/usr/local/bin"
    );
}

// BazelRuleClassProviderTest.pathOrDefaultOnWindows (BazelRuleClassProviderTest.java:169) is not
// ported: Blaze runs on Linux only, and `path_or_default` has no Windows part.

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:186 BazelRuleClassProviderTest.optionsAlsoApplyToHost
#[test]
fn options_also_apply_to_host() {
    let mut t = BuildViewTestCase::new();
    let mut options = (**t.get_target_configuration().get_options()).clone();
    let Some(strict_action_env_options) =
        options.get_mut::<BazelRuleClassProviderStrictActionEnvOptions>()
    else {
        // This Bazel build doesn't include StrictActionEnvOptions. Nothing to test.
        return;
    };
    strict_action_env_options.use_strict_action_env = true;

    let handler = t.event_handler();
    let exec = exec_options(t.skyframe_executor(), &Arc::new(options), handler);
    let h = exec
        .get::<BazelRuleClassProviderStrictActionEnvOptions>()
        .expect("StrictActionEnvOptions");

    assert!(h.use_strict_action_env);
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:203 BazelRuleClassProviderTest.getShellExecutableUnset
#[test]
fn get_shell_executable_unset() {
    assert_eq!(
        determine_shell_executable("LINUX", None),
        PathFragment::create("/bin/bash")
    );
    assert_eq!(
        determine_shell_executable("FREEBSD", None),
        PathFragment::create("/usr/local/bin/bash")
    );
    assert_eq!(
        determine_shell_executable("OPENBSD", None),
        PathFragment::create("/usr/local/bin/bash")
    );
    assert_eq!(
        determine_shell_executable("WINDOWS", None),
        PathFragment::create("c:/msys64/usr/bin/bash.exe")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:215 BazelRuleClassProviderTest.getShellExecutableIfSet
#[test]
fn get_shell_executable_if_set() {
    let bin_bash = PathFragment::create("/bin/bash");
    for os in ["LINUX", "FREEBSD", "OPENBSD", "WINDOWS"] {
        assert_eq!(
            determine_shell_executable(os, Some(bin_bash.clone())),
            PathFragment::create("/bin/bash"),
            "{os}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:227 BazelRuleClassProviderTest.determineShellExecutable
fn determine_shell_executable(os: &str, executable_option: Option<PathFragment>) -> PathFragment {
    let mut options: ShellConfigurationOptions = Options::get_defaults();
    options.shell_executable = executable_option.map(Foreign);
    blaze_build_config::fragments::bazel_rule_class_provider::get_shell_executable_for_os(
        os, &options,
    )
}

/// Blaze-only: the simple names of the fragment classes the rule sets register are distinct,
/// so comparing a rule's required fragment by simple name (see `check_config_consistency`) is
/// comparing it by class.
#[test]
fn blaze_only_fragment_simple_names_do_not_collide() {
    let mut builder = RuleSetBuilder::new();
    for rule_set in blaze_analysis::rule_sets::rule_sets() {
        rule_set.init(&mut builder);
    }
    let (all, _, _) = builder.fragments.into_parts();
    let mut seen: std::collections::HashMap<&'static str, &'static str> =
        std::collections::HashMap::new();
    for fragment in all {
        if let Some(other) = seen.insert(fragment.get_simple_name(), fragment.get_name()) {
            assert_eq!(
                other,
                fragment.get_name(),
                "two fragment classes share the simple name {}",
                fragment.get_simple_name()
            );
        }
    }
}

/// Blaze-only drift guard: the rule sets in `RULE_SETS` order register the rule classes of
/// `RuleClassProvider::create_bazel` and the fragments and options of
/// `bazel_fragment_registrations`, in the same order.
#[test]
fn blaze_only_rule_sets_match_the_bazel_providers() {
    let mut builder = RuleSetBuilder::new();
    builder
        .rules
        .set_tools_repository(blaze_cmdline::repository_name::BAZEL_TOOLS.clone());
    for rule_set in blaze_analysis::rule_sets::rule_sets() {
        rule_set.init(&mut builder);
    }
    let fragments = builder.fragments.clone();
    let (provider, _) = builder.build();
    let bazel = RuleClassProvider::create_bazel();
    assert_eq!(
        provider.get_rule_class_map().keys().collect::<Vec<_>>(),
        bazel.get_rule_class_map().keys().collect::<Vec<_>>()
    );
    let names = |r: blaze_build_config::fragments::FragmentRegistrations| {
        let (all, universal, options) = r.into_parts();
        (
            all.iter().map(|f| f.get_name()).collect::<Vec<_>>(),
            universal.iter().map(|f| f.get_name()).collect::<Vec<_>>(),
            options
                .iter()
                .map(|o| o.get_simple_name())
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        names(fragments),
        names(blaze_build_config::fragments::bazel_fragment_registrations())
    );
}
