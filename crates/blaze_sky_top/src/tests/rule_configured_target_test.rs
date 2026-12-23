//! Port of `src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java`:
//! a test for rule ConfiguredTargets.
//!
//! The four attribute-set-to-None tests (Java :660-:711) are in
//! `blaze_sky_loading/src/tests/rule_class_loading_test.rs`.

use std::sync::{Arc, OnceLock};

use crate::rule_class_providers::RuleClassProviders;
use crate::testing::BuildViewTestCase;
use crate::testing::dummy_test_fragment::DUMMY_TEST_FRAGMENT;
use crate::testing::test_rule_class_provider::{
    ConfiguredRuleClassProviderBuilder, LiarRuleWithNativeProvider, LiarRuleWithStarlarkProvider,
    TestRuleClassProvider,
};
use blaze_analysis::configured_target::ConfiguredTarget;

/// PORT: built once per process and shared (the provider has no per-test input), as in
/// `starlark_integration_test.rs`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:52 RuleConfiguredTargetTest.createRuleClassProvider
fn create_rule_class_provider() -> Arc<RuleClassProviders> {
    static RULE_CLASS_PROVIDER: OnceLock<Arc<RuleClassProviders>> = OnceLock::new();
    RULE_CLASS_PROVIDER
        .get_or_init(|| {
            let mut builder = ConfiguredRuleClassProviderBuilder::new();
            TestRuleClassProvider::add_standard_rules(&mut builder);
            builder.add_configuration_fragment(&DUMMY_TEST_FRAGMENT);
            builder
                .add_rule_definition(LiarRuleWithNativeProvider)
                .add_rule_definition(LiarRuleWithStarlarkProvider);
            Arc::new(builder.build())
        })
        .clone()
}

fn set_up() -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();
    t.use_shared_rule_class_provider(create_rule_class_provider());
    t
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:47 RuleConfiguredTargetTest.configure
fn configure(t: &mut BuildViewTestCase, rule_label: &str) -> Option<ConfiguredTarget> {
    t.get_configured_target(rule_label)
}

/// `getRuleContext(configure(label))`'s features and disabled features.
fn features_of(t: &mut BuildViewTestCase, label: &str) -> (Vec<String>, Vec<String>) {
    let target = configure(t, label).unwrap_or_else(|| panic!("no configured target {label}"));
    let rule_context = t.get_rule_context(&target);
    (
        rule_context.get_features().iter().cloned().collect(),
        rule_context
            .get_disabled_features()
            .iter()
            .cloned()
            .collect(),
    )
}

fn has(set: &[String], s: &str) -> bool {
    set.iter().any(|f| f == s)
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:62 RuleConfiguredTargetTest.smokeNonexistentFailure
#[test]
fn smoke_nonexistent_failure() {
    let mut t = set_up();
    t.scratch.file("a/BUILD", &[""]);
    t.remove_fail_fast_handler();
    t.get_configured_target("//a:a");
    t.assert_contains_event("target 'a' not declared in package 'a'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:70 RuleConfiguredTargetTest.testFeatureEnabledOnCommandLine
#[test]
fn test_feature_enabled_on_command_line() {
    let mut t = set_up();
    t.use_configuration(&["--features=feature"]);
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'a')",
        ],
    );
    let (features, _) = features_of(&mut t, "//a");
    assert!(has(&features, "feature"), "{features:?}");
    assert!(!has(&features, "other"), "{features:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:82 RuleConfiguredTargetTest.testTargetIgnoresHostFeatures
#[test]
fn test_target_ignores_host_features() {
    let mut t = set_up();
    t.use_configuration(&["--features=feature", "--host_features=host_feature"]);
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'a')",
        ],
    );
    let (features, _) = features_of(&mut t, "//a");
    assert!(has(&features, "feature"), "{features:?}");
    assert!(!has(&features, "host_feature"), "{features:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:94 RuleConfiguredTargetTest.testHostFeatures
#[test]
fn test_host_features() {
    let mut t = set_up();
    t.use_configuration(&["--features=feature", "--host_features=host_feature"]);
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'a')",
        ],
    );
    let exec = t.get_exec_configuration();
    let target = t
        .get_configured_target_in("//a", Some(&exec))
        .expect("//a in the exec configuration");
    let features: Vec<String> = t
        .get_rule_context(&target)
        .get_features()
        .iter()
        .cloned()
        .collect();
    assert!(has(&features, "host_feature"), "{features:?}");
    assert!(!has(&features, "feature"), "{features:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:106 RuleConfiguredTargetTest.testFeatureDisabledOnCommandLine
#[test]
fn test_feature_disabled_on_command_line() {
    let mut t = set_up();
    t.use_configuration(&["--features=-feature"]);
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'a')",
        ],
    );
    let (_, disabled_features) = features_of(&mut t, "//a");
    assert!(has(&disabled_features, "feature"), "{disabled_features:?}");
    assert!(!has(&disabled_features, "other"), "{disabled_features:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:118 RuleConfiguredTargetTest.testFeatureEnabledInPackage
#[test]
fn test_feature_enabled_in_package() {
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
package(features = ["feature"])

cc_library(name = "a")
"#],
    );
    let (features, _) = features_of(&mut t, "//a");
    assert!(has(&features, "feature"), "{features:?}");
    assert!(!has(&features, "other"), "{features:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:133 RuleConfiguredTargetTest.testFeatureDisableddInPackage
#[test]
fn test_feature_disabledd_in_package() {
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
package(features = ["-feature"])

cc_library(name = "a")
"#],
    );
    let (_, disabled_features) = features_of(&mut t, "//a");
    assert!(has(&disabled_features, "feature"), "{disabled_features:?}");
    assert!(!has(&disabled_features, "other"), "{disabled_features:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:148 RuleConfiguredTargetTest.testFeatureEnabledInRule
#[test]
fn test_feature_enabled_in_rule() {
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'a', features = ['feature'])",
        ],
    );
    let (features, _) = features_of(&mut t, "//a");
    assert!(has(&features, "feature"), "{features:?}");
    assert!(!has(&features, "other"), "{features:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:159 RuleConfiguredTargetTest.testFeatureDisabledInRule
#[test]
fn test_feature_disabled_in_rule() {
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'a', features = ['-feature'])",
        ],
    );
    let (_, disabled_features) = features_of(&mut t, "//a");
    assert!(has(&disabled_features, "feature"), "{disabled_features:?}");
    assert!(!has(&disabled_features, "other"), "{disabled_features:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:170 RuleConfiguredTargetTest.testFeaturesInPackageOverrideFeaturesFromCommandLine
#[test]
fn test_features_in_package_override_features_from_command_line() {
    let mut t = set_up();
    t.use_configuration(&["--features=feature"]);
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
package(features = ["-feature"])

cc_library(name = "a")
"#],
    );
    let (features, disabled_features) = features_of(&mut t, "//a");
    assert!(!has(&features, "feature"), "{features:?}");
    assert!(has(&disabled_features, "feature"), "{disabled_features:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:188 RuleConfiguredTargetTest.testFeaturesInRuleOverrideFeaturesFromCommandLine
#[test]
fn test_features_in_rule_override_features_from_command_line() {
    let mut t = set_up();
    t.use_configuration(&["--features=feature"]);
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'a', features = ['-feature'])",
        ],
    );
    let (features, disabled_features) = features_of(&mut t, "//a");
    assert!(!has(&features, "feature"), "{features:?}");
    assert!(has(&disabled_features, "feature"), "{disabled_features:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:202 RuleConfiguredTargetTest.testFeaturesInRuleOverrideFeaturesFromPackage
#[test]
fn test_features_in_rule_override_features_from_package() {
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
package(features = [
    "a",
    "-b",
    "c",
])

cc_library(
    name = "a",
    features = [
        "b",
        "-c",
        "d",
    ],
)
"#],
    );
    let (features, disabled_features) = features_of(&mut t, "//a");
    for f in ["a", "b", "d"] {
        assert!(has(&features, f), "{f} not in {features:?}");
    }
    assert!(has(&disabled_features, "c"), "{disabled_features:?}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:230 RuleConfiguredTargetTest.testFeaturesDisabledFromCommandLineOverrideAll
#[test]
fn test_features_disabled_from_command_line_override_all() {
    let mut t = set_up();
    t.use_configuration(&["--features=-package_feature", "--features=-rule_feature"]);
    t.scratch.file(
        "a/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
package(features = ["package_feature"])

cc_library(
    name = "a",
    features = ["rule_feature"],
)
"#],
    );
    let (features, disabled_features) = features_of(&mut t, "//a");
    assert!(!has(&features, "package_feature"), "{features:?}");
    assert!(!has(&features, "rule_feature"), "{features:?}");
    assert!(
        has(&disabled_features, "package_feature"),
        "{disabled_features:?}"
    );
    assert!(
        has(&disabled_features, "rule_feature"),
        "{disabled_features:?}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:253 RuleConfiguredTargetTest.testExperimentalDependenciesOnThirdPartyExperimentalAllowed
#[test]
fn test_experimental_dependencies_on_third_party_experimental_allowed() {
    let mut t = set_up();
    t.scratch.file(
        "third_party/experimental/p1/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
licenses(["unencumbered"])

exports_files(["p1.cc"])

cc_library(name = "p1")
"#],
    );
    t.scratch.file(
        "experimental/p2/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
exports_files(["p2.cc"])

cc_library(
    name = "p2",
    deps = ["//third_party/experimental/p1"],
)
"#],
    );

    t.get_configured_target("//experimental/p2:p2"); // No errors.
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:280 RuleConfiguredTargetTest.testThirdPartyExperimentalDependenciesOnExperimentalAllowed
#[test]
fn test_third_party_experimental_dependencies_on_experimental_allowed() {
    let mut t = set_up();
    t.scratch.file(
        "experimental/p1/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
exports_files(["p1.cc"])

cc_library(name = "p1")
"#],
    );
    t.scratch.file(
        "third_party/experimental/p2/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
licenses(["unencumbered"])

exports_files(["p2.cc"])

cc_library(
    name = "p2",
    deps = ["//experimental/p1"],
)
"#],
    );

    t.get_configured_target("//third_party/experimental/p2:p2"); // No errors.
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:307 RuleConfiguredTargetTest.testDependencyOnTestOnlyAllowed
#[test]
fn test_dependency_on_test_only_allowed() {
    let mut t = set_up();
    t.scratch.file(
        "testonly/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "testutil",
    testonly = 1,
    srcs = ["testutil.cc"],
)
"#],
    );

    t.scratch.file(
        "util/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "util",
    srcs = ["util.cc"],
)
"#],
    );

    t.scratch.file(
        "cc/common/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
# testonly=1 -> testonly=1
cc_library(
    name = "lib1",
    testonly = 1,
    srcs = ["foo1.cc"],
    deps = ["//testonly:testutil"],
)

# testonly=0 -> testonly=0
cc_library(
    name = "lib2",
    testonly = 0,
    srcs = ["foo2.cc"],
    deps = ["//util"],
)

# testonly=1 -> testonly=0
cc_library(
    name = "lib3",
    testonly = 1,
    srcs = ["foo3.cc"],
    deps = [":lib2"],
)
"#],
    );
    t.get_configured_target("//cc/common:lib1"); // No errors.
    t.get_configured_target("//cc/common:lib2"); // No errors.
    t.get_configured_target("//cc/common:lib3"); // No errors.
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:363 RuleConfiguredTargetTest.testDependsOnTestOnlyDisallowed
#[test]
fn test_depends_on_test_only_disallowed() {
    let mut t = set_up();
    t.scratch.file(
        "testonly/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(
    name = "testutil",
    testonly = 1,
    srcs = ["testutil.cc"],
)
"#],
    );
    t.check_error(
        "cc/error",
        "cclib",
        // error:
        "non-test target '//cc/error:cclib' depends on testonly target '//testonly:testutil' and \
         doesn't have testonly attribute set",
        // build file: testonly=0 -> testonly=1
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'cclib',",
            "           srcs  = ['foo.cc'],",
            "           deps = ['//testonly:testutil'],",
            "           testonly = 0)",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:389 RuleConfiguredTargetTest.testDependsOnTestOnlyOutputFileDisallowed
#[test]
fn test_depends_on_test_only_output_file_disallowed() {
    let mut t = set_up();
    t.use_configuration(&["--incompatible_check_testonly_for_output_files"]);
    t.scratch.file(
        "testonly/BUILD",
        &[r#"genrule(
    name = "testutil",
    testonly = 1,
    srcs = [],
    outs = ["testutil.cc"],
    cmd = "touch testutil.cc",
)
"#],
    );
    t.check_error(
        "cc/error",
        "cclib",
        // error:
        "non-test target '//cc/error:cclib' depends on the output file target \
         '//testonly:testutil.cc' of a testonly rule //testonly:testutil and doesn't have \
         testonly attribute set",
        // build file: testonly=0 -> testonly=1
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name = 'cclib',",
            "           srcs  = ['//testonly:testutil.cc'],",
            "           testonly = 0)",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:417 RuleConfiguredTargetTest.testDependenceOnDeprecatedRule
#[test]
fn test_dependence_on_deprecated_rule() {
    let mut t = set_up();
    t.scratch.file(
        "p/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='p', deps=['//q'])",
        ],
    );
    t.scratch.file(
        "q/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='q', deprecation='Obsolete!')",
        ],
    );

    t.remove_fail_fast_handler(); // expect errors
    let p = t.get_configured_target("//p");
    assert!(!BuildViewTestCase::has_errors(p.as_ref()));
    t.assert_contains_event("target '//p:p' depends on deprecated target '//q:q': Obsolete!");
    assert_eq!(t.event_collector.count(), 1);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:436 RuleConfiguredTargetTest.testDependenceOnDeprecatedRuleEmptyExplanation
#[test]
fn test_dependence_on_deprecated_rule_empty_explanation() {
    let mut t = set_up();
    t.scratch.file(
        "p/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='p', deps=['//q'])",
        ],
    );
    t.scratch.file(
        "q/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='q', deprecation='')",
        ],
    ); // explicitly specified; still counts!

    t.remove_fail_fast_handler(); // expect errors
    let p = t.get_configured_target("//p");
    assert!(!BuildViewTestCase::has_errors(p.as_ref()));
    t.assert_contains_event("target '//p:p' depends on deprecated target '//q:q'");
    assert_eq!(t.event_collector.count(), 1);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:454 RuleConfiguredTargetTest.testNoWarningWhenDeprecatedDependsOnDeprecatedRule
#[test]
fn test_no_warning_when_deprecated_depends_on_deprecated_rule() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &[
            "load('@rules_java//java:defs.bzl', 'java_library')",
            "java_library(name='foo', srcs=['foo.java'], deps=['//bar:bar'])",
        ],
    );
    t.scratch.file(
        "bar/BUILD",
        &[
            "load('@rules_java//java:defs.bzl', 'java_library')",
            "java_library(name='bar', srcs=['bar.java'], deps=['//baz:baz'], deprecation='BAR')",
        ],
    );
    t.scratch.file(
        "baz/BUILD",
        &[
            "load('@rules_java//java:defs.bzl', 'java_library')",
            "java_library(name='baz', srcs=['baz.java'], deprecation='BAZ')",
        ],
    );

    t.remove_fail_fast_handler(); // expect errors
    t.get_configured_target("//foo");
    t.assert_contains_event("target '//foo:foo' depends on deprecated target '//bar:bar': BAR");
    t.assert_does_not_contain_event(
        "target '//bar:bar' depends on deprecated target '//baz:baz': BAZ",
    );
    assert_eq!(t.event_collector.count(), 1);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:478 RuleConfiguredTargetTest.testAttributeErrorContainsLocationOfRule
#[test]
fn test_attribute_error_contains_location_of_rule() {
    let mut t = set_up();
    let e = t.check_error(
        "x",
        "x",
        // error:
        &BuildViewTestCase::get_error_non_existing_target(
            "srcs",
            "java_library",
            "//x:x",
            "//x:a.cc",
        ),
        // build file:
        &[
            "load('@rules_java//java:defs.bzl', 'java_library')",
            "# blank line",
            "java_library(name = 'x',",
            "           srcs = ['a.cc'])",
        ],
    );
    assert_eq!(
        e.get_location().expect("event location").to_string(),
        t.ws("/workspace/x/BUILD:3:13")
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:494 RuleConfiguredTargetTest.testJavatestsIsTestonly
#[test]
fn test_javatests_is_testonly() {
    let mut t = set_up();
    t.scratch.file(
        "java/x/BUILD",
        &[
            "load('@rules_java//java:defs.bzl', 'java_library')",
            "java_library(name='x', exports=['//javatests/y'])",
        ],
    );
    t.scratch.file(
        "javatests/y/BUILD",
        &[
            "load('@rules_java//java:defs.bzl', 'java_library')",
            "java_library(name='y')",
        ],
    );
    t.remove_fail_fast_handler(); // expect warning
    let target = t.get_configured_target("//java/x");
    t.assert_contains_event(
        "non-test target '//java/x:x' depends on testonly target '//javatests/y:y' and doesn't \
         have testonly attribute set",
    );
    assert!(BuildViewTestCase::has_errors(target.as_ref()));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:511 RuleConfiguredTargetTest.testDependenceOfJavaProductionCodeOnTestPackageGroups
#[test]
fn test_dependence_of_java_production_code_on_test_package_groups() {
    let mut t = set_up();
    t.scratch.file(
        "java/banana/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
java_library(
    name = "banana",
    visibility = ["//javatests/plantain:chips"],
)
"#],
    );
    t.scratch.file(
        "javatests/plantain/BUILD",
        &[r#"package_group(
    name = "chips",
    packages = ["//javatests/plantain"],
)
"#],
    );

    t.get_configured_target("//java/banana");
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:535 RuleConfiguredTargetTest.testUnexpectedSourceFileInDeps
#[test]
fn test_unexpected_source_file_in_deps() {
    let mut t = set_up();
    t.scratch.file("x/y.java", &["foo"]);
    t.check_error(
        "x",
        "x",
        &BuildViewTestCase::get_error_msg_misplaced_files(
            "deps",
            "java_library",
            "//x:x",
            "//x:y.java",
        ),
        &[
            "load('@rules_java//java:defs.bzl', 'java_library')",
            "java_library(name='x', srcs=['x.java'], deps=['y.java'])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:546 RuleConfiguredTargetTest.testUnexpectedButExistingSourceFileDependency
#[test]
fn test_unexpected_but_existing_source_file_dependency() {
    let mut t = set_up();
    t.scratch.file("x/y.java", &[]);
    t.check_error(
        "x",
        "x",
        &BuildViewTestCase::get_error_msg_misplaced_files(
            "deps",
            "java_library",
            "//x:x",
            "//x:y.java",
        ),
        &[
            "load('@rules_java//java:defs.bzl', 'java_library')",
            "java_library(name='x', srcs=['x.java'], deps=['y.java'])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:557 RuleConfiguredTargetTest.testGetArtifactForImplicitOutput
#[test]
fn test_get_artifact_for_implicit_output() {
    let mut t = set_up();
    t.scratch.file(
        "java/x/BUILD",
        &[
            "load('@rules_java//java:defs.bzl', 'java_binary')",
            "java_binary(name='x', srcs=['x.java'])",
        ],
    );

    let java_binary = t.get_configured_target("//java/x:x").expect("//java/x:x");
    let class_jar_artifact = file_artifact(&t.get_file_configured_target("//java/x:x.jar"));
    // Checks if the deploy jar is generated
    file_artifact(&t.get_file_configured_target("//java/x:x_deploy.jar"));

    assert_eq!(
        crate::testing::build_view_test_case::get_output_group(
            &java_binary,
            blaze_analysis::providers::output_group_info::FILES_TO_COMPILE
        )
        .to_list()
        .as_slice(),
        [class_jar_artifact]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:573 RuleConfiguredTargetTest.testSelfEdgeInRule
#[test]
fn test_self_edge_in_rule() {
    let mut t = set_up();
    t.scratch.file(
        "x/BUILD",
        &["genrule(name='x', srcs=['x'], outs=['out'], cmd=':')"],
    );
    t.remove_fail_fast_handler(); // expect errors
    t.get_configured_target("//x");
    t.assert_contains_self_edge_event("//x:x");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:583 RuleConfiguredTargetTest.testNegativeShardCount
#[test]
fn test_negative_shard_count() {
    let mut t = set_up();
    t.check_error(
        "foo",
        "bar",
        "Must not be negative.",
        &[
            "load('//test_defs:foo_test.bzl', 'foo_test')",
            "foo_test(name='bar', srcs=['mockingbird.sh'], shard_count=-1)",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:593 RuleConfiguredTargetTest.testExcessiveShardCount
#[test]
fn test_excessive_shard_count() {
    let mut t = set_up();
    t.check_error(
        "foo",
        "bar",
        "indicative of poor test organization",
        &[
            "load('//test_defs:foo_test.bzl', 'foo_test')",
            "foo_test(name='bar', srcs=['mockingbird.sh'], shard_count=51)",
        ],
    );
}

/// `((FileConfiguredTarget) target).getArtifact()`.
fn file_artifact(ct: &ConfiguredTarget) -> blaze_actions::Artifact {
    match ct {
        ConfiguredTarget::InputFile(t) => t.get_artifact().clone(),
        ConfiguredTarget::OutputFile(t) => t.get_artifact().clone(),
        _ => panic!("ClassCastException: not a FileConfiguredTarget"),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:603 RuleConfiguredTargetTest.testNonexistingTargetErrorMsg
#[test]
fn test_nonexisting_target_error_msg() {
    let mut t = set_up();
    t.check_error(
        "foo",
        "foo",
        &BuildViewTestCase::get_error_non_existing_target(
            "deps",
            "cc_binary",
            "//foo:foo",
            "//foo:nonesuch",
        ),
        &[
            "load('@rules_cc//cc:cc_binary.bzl', 'cc_binary')",
            "cc_binary(name = 'foo',",
            "srcs = ['foo.cc'],",
            "deps = [':nonesuch'])",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:615 RuleConfiguredTargetTest.testRulesDontProvideRequiredFragmentsByDefault
#[test]
fn test_rules_dont_provide_required_fragments_by_default() {
    use blaze_analysis::providers::required_config_fragments_provider::RequiredConfigFragmentsProvider;
    let mut t = set_up();
    t.scratch.file(
        "a/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
config_setting(
    name = "config",
    values = {"start_end_lib": "1"},
)

foo_library(
    name = "pylib",
    srcs = ["pylib.py"],
)

foo_library(
    name = "a",
    srcs = ["A.cc"],
    deps = [":pylib"],
)
"#],
    );
    assert!(
        t.get_configured_target("//a:a")
            .expect("//a:a")
            .get_provider::<RequiredConfigFragmentsProvider>()
            .is_none()
    );
    assert!(
        t.get_configured_target("//a:config")
            .expect("//a:config")
            .get_provider::<RequiredConfigFragmentsProvider>()
            .is_none()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:643 RuleConfiguredTargetTest.findArtifactByOutputLabel_twoOutputsWithSameBasename
#[test]
fn find_artifact_by_output_label_two_outputs_with_same_basename() {
    let mut t = set_up();
    t.scratch.file(
        "foo/BUILD",
        &["genrule(name = 'gen', outs = ['sub/out', 'out'], cmd = 'touch $(OUTS)')"],
    );
    let target = t.get_configured_target("//foo:gen").expect("//foo:gen");
    let ConfiguredTarget::Rule(foo) = &target else {
        panic!("ClassCastException: not a RuleConfiguredTarget");
    };
    assert_eq!(
        foo.find_artifact_by_output_label(
            &blaze_cmdline::Label::parse_canonical("//foo:sub/out").unwrap()
        )
        .get_repository_relative_path()
        .get_path_string(),
        "foo/sub/out"
    );
    assert_eq!(
        foo.find_artifact_by_output_label(
            &blaze_cmdline::Label::parse_canonical("//foo:out").unwrap()
        )
        .get_repository_relative_path()
        .get_path_string(),
        "foo/out"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:736 RuleConfiguredTargetTest.testNativeRuleNotReturnNativeAdvertisedProviderFail
#[test]
fn test_native_rule_not_return_native_advertised_provider_fail() {
    let mut t = set_up();
    t.scratch.file(
        "p/BUILD",
        &[r#"liar_rule_with_native_provider(
    name = "my_target",
  )
"#],
    );

    t.remove_fail_fast_handler();
    let _unused = configure(&mut t, "//p:my_target");

    t.assert_contains_event(
        "in liar_rule_with_native_provider rule //p:my_target: rule advertised the 'FooProvider' \
         provider, but this provider was not among those returned",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/RuleConfiguredTargetTest.java:754 RuleConfiguredTargetTest.testNativeRuleNotReturnStarlarkAdvertisedProviderFail
#[test]
fn test_native_rule_not_return_starlark_advertised_provider_fail() {
    let mut t = set_up();
    t.scratch.file(
        "p/BUILD",
        &[r#"liar_rule_with_starlark_provider(
    name = "my_target",
  )
"#],
    );

    t.remove_fail_fast_handler();
    let _unused = configure(&mut t, "//p:my_target");

    t.assert_contains_event(
        "in liar_rule_with_starlark_provider rule //p:my_target: rule advertised the \
         'STARLARK_P1' provider, but this provider was not among those returned",
    );
}

// RuleConfiguredTargetTest.testCodec (RuleConfiguredTargetTest.java:772) is not ported: it is
// serialization, docs/not-ported.md paragraph "Added on 2026-12-23, 04:19".
