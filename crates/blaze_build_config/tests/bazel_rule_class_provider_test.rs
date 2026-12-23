//! Port of `src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java`
//! (a `BuildViewTestCase`).

use std::sync::Arc;

use blaze_build_config::action_environment::{path_or_default, shell_action_env};
use blaze_build_config::build_options::BuildOptions;
use blaze_build_config::fragment_options_class::{
    CORE_OPTIONS, SHELL_CONFIGURATION_OPTIONS, STRICT_ACTION_ENV_OPTIONS,
};
use blaze_build_config::fragments::bazel_rule_class_provider::get_shell_executable_for_os;
use blaze_optdefs::fragment::bazel_rule_class_provider::BazelRuleClassProviderStrictActionEnvOptions;
use blaze_optdefs::fragment::shell_configuration::ShellConfigurationOptions;
use blaze_options::{Foreign, Options};
use blaze_sky_top::testing::BuildViewTestCase;
use blaze_sky_top::testing::build_view_test_case::exec_options;
use blaze_vfs::PathFragment;

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:95 BazelRuleClassProviderTest.coreConsistency
#[test]
#[ignore = "needs the rule sets as objects with requires() (checkModule builds a provider from BAZEL_SETUP and one rule set's requirement closure); here they are functions run in RULE_SETS order with requires() skipped (blaze_packages native_rules/rule_class_provider.rs:330)"]
fn core_consistency() {
    panic!("FAILED: not ported: see the ignore reason");
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:100 BazelRuleClassProviderTest.genericConsistency
#[test]
#[ignore = "needs the rule sets as objects with requires() (checkModule builds a provider from BAZEL_SETUP and one rule set's requirement closure); here they are functions run in RULE_SETS order with requires() skipped (blaze_packages native_rules/rule_class_provider.rs:330)"]
fn generic_consistency() {
    panic!("FAILED: not ported: see the ignore reason");
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:105 BazelRuleClassProviderTest.configConsistency
#[test]
#[ignore = "needs the rule sets as objects with requires() (checkModule builds a provider from BAZEL_SETUP and one rule set's requirement closure); here they are functions run in RULE_SETS order with requires() skipped (blaze_packages native_rules/rule_class_provider.rs:330)"]
fn config_consistency() {
    panic!("FAILED: not ported: see the ignore reason");
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:110 BazelRuleClassProviderTest.protoConsistency
#[test]
#[ignore = "needs the rule sets as objects with requires() (checkModule builds a provider from BAZEL_SETUP and one rule set's requirement closure); here they are functions run in RULE_SETS order with requires() skipped (blaze_packages native_rules/rule_class_provider.rs:330)"]
fn proto_consistency() {
    panic!("FAILED: not ported: see the ignore reason");
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:115 BazelRuleClassProviderTest.cppConsistency
#[test]
#[ignore = "needs the rule sets as objects with requires() (checkModule builds a provider from BAZEL_SETUP and one rule set's requirement closure); here they are functions run in RULE_SETS order with requires() skipped (blaze_packages native_rules/rule_class_provider.rs:330)"]
fn cpp_consistency() {
    panic!("FAILED: not ported: see the ignore reason");
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:120 BazelRuleClassProviderTest.javaConsistency
#[test]
#[ignore = "needs the rule sets as objects with requires() (checkModule builds a provider from BAZEL_SETUP and one rule set's requirement closure); here they are functions run in RULE_SETS order with requires() skipped (blaze_packages native_rules/rule_class_provider.rs:330)"]
fn java_consistency() {
    panic!("FAILED: not ported: see the ignore reason");
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:125 BazelRuleClassProviderTest.pythonConsistency
#[test]
#[ignore = "needs the rule sets as objects with requires() (checkModule builds a provider from BAZEL_SETUP and one rule set's requirement closure); here they are functions run in RULE_SETS order with requires() skipped (blaze_packages native_rules/rule_class_provider.rs:330)"]
fn python_consistency() {
    panic!("FAILED: not ported: see the ignore reason");
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:130 BazelRuleClassProviderTest.androidConsistency
#[test]
#[ignore = "needs the rule sets as objects with requires() (checkModule builds a provider from BAZEL_SETUP and one rule set's requirement closure); here they are functions run in RULE_SETS order with requires() skipped (blaze_packages native_rules/rule_class_provider.rs:330)"]
fn android_consistency() {
    panic!("FAILED: not ported: see the ignore reason");
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:135 BazelRuleClassProviderTest.objcConsistency
#[test]
#[ignore = "needs the rule sets as objects with requires() (checkModule builds a provider from BAZEL_SETUP and one rule set's requirement closure); here they are functions run in RULE_SETS order with requires() skipped (blaze_packages native_rules/rule_class_provider.rs:330)"]
fn objc_consistency() {
    panic!("FAILED: not ported: see the ignore reason");
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:140 BazelRuleClassProviderTest.toolchainConsistency
#[test]
#[ignore = "needs the rule sets as objects with requires() (checkModule builds a provider from BAZEL_SETUP and one rule set's requirement closure); here they are functions run in RULE_SETS order with requires() skipped (blaze_packages native_rules/rule_class_provider.rs:330)"]
fn toolchain_consistency() {
    panic!("FAILED: not ported: see the ignore reason");
}

// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:145 BazelRuleClassProviderTest.strictActionEnv
#[test]
fn strict_action_env() {
    // (Java returns early on Windows; Blaze runs on Linux only.)
    let options = BuildOptions::of_args(
        &[
            &CORE_OPTIONS,
            &SHELL_CONFIGURATION_OPTIONS,
            &STRICT_ACTION_ENV_OPTIONS,
        ],
        &["--experimental_strict_action_env", "--action_env=FOO=bar"],
    )
    .unwrap_or_else(|e| panic!("FAILED: {e:?}"));

    let env = shell_action_env(&options);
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
    assert_eq!(path_or_default(None, None), "/bin:/usr/bin:/usr/local/bin");
    assert_eq!(
        path_or_default(Some("/not/bin"), None),
        "/bin:/usr/bin:/usr/local/bin"
    );
}

// PORT: skipped (platform): src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:169 BazelRuleClassProviderTest.pathOrDefaultOnWindows tests the Windows (MSYS) branch of pathOrDefault, which Blaze, Linux only, does not have (action_environment.rs `path_or_default`)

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
        .expect("StrictActionEnvOptions in the exec configuration");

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
    assert_eq!(
        determine_shell_executable("LINUX", Some(bin_bash.clone())),
        PathFragment::create("/bin/bash")
    );
    assert_eq!(
        determine_shell_executable("FREEBSD", Some(bin_bash.clone())),
        PathFragment::create("/bin/bash")
    );
    assert_eq!(
        determine_shell_executable("OPENBSD", Some(bin_bash.clone())),
        PathFragment::create("/bin/bash")
    );
    assert_eq!(
        determine_shell_executable("WINDOWS", Some(bin_bash)),
        PathFragment::create("/bin/bash")
    );
}

/// `os` is the `OS` enum constant's name (fragments/bazel_rule_class_provider.rs:92).
// Java: src/test/java/com/google/devtools/build/lib/bazel/rules/BazelRuleClassProviderTest.java:227 BazelRuleClassProviderTest.determineShellExecutable
fn determine_shell_executable(os: &str, executable_option: Option<PathFragment>) -> PathFragment {
    let mut options = Options::<ShellConfigurationOptions>::get_defaults();
    options.shell_executable = executable_option.map(Foreign);
    get_shell_executable_for_os(os, &options)
}
