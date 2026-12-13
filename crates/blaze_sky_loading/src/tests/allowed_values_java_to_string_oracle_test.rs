//! `AllowedValueSet.getErrorReason` lists every allowed value with Java's `toString()`; for an
//! object that does not override it that is `class@hash`, where the hash differs between JVM runs
//! (Blaze: an address-derived stand-in, PORT: java-identity-hash). The expected texts come from
//! the oracle (bazel 9.3.2), ~/.cache/blaze/work/debugger-fix/probe-pa/p1a.txt and p1b.txt (two
//! runs), with the hash masked, and p1sr3.txt (exact texts: an exported subrule's hash and an
//! overridden toString do not depend on the JVM run).
// Java: com/google/devtools/build/lib/packages/Attribute.java:233 Attribute.AllowedValueSet.getErrorReason

use super::package_loading_test_case::PackageLoadingTestCase;

/// Loads `pkg/BUILD`, whose rule's attribute `attr_name` allows `'a'` and `expr` (`prelude` goes
/// at the top of `pkg/defs.bzl`), with the value `'zz'`, and returns the text the error lists for
/// `expr`.
fn listed_value(pkg: &str, prelude: &[&str], attr_name: &str, expr: &str) -> String {
    let t = PackageLoadingTestCase::new();
    let mut defs: Vec<String> = prelude.iter().map(|l| l.to_string()).collect();
    defs.push("def _impl(ctx):".to_owned());
    defs.push("    pass".to_owned());
    defs.push(format!(
        "r = rule(_impl, attrs = {{'{attr_name}': attr.string(values = ['a', {expr}])}})"
    ));
    let defs: Vec<&str> = defs.iter().map(String::as_str).collect();
    t.scratch_file(&format!("{pkg}/defs.bzl"), &defs);
    t.scratch_file(
        &format!("{pkg}/BUILD"),
        &[
            "load(':defs.bzl', 'r')",
            &format!("r(name = 'bad', {attr_name} = 'zz')"),
        ],
    );
    let package = t.get_package(pkg);
    let prefix =
        format!("//{pkg}:bad: invalid value in '{attr_name}' attribute: has to be one of 'a' or '");
    let messages = package.messages();
    let message = messages
        .iter()
        .find(|m| m.contains(&prefix))
        .unwrap_or_else(|| panic!("no event contains {prefix:?}; events: {messages:#?}"));
    let rest = &message[message.find(&prefix).unwrap() + prefix.len()..];
    let (listed, _) = rest
        .split_once("' instead of 'zz'")
        .unwrap_or_else(|| panic!("no \"' instead of 'zz'\" after the value in {message:?}"));
    listed.to_owned()
}

/// Checks that the error for the attribute `attr_name` whose allowed values are `'a'` and `expr`
/// lists `class@`, then a lowercase hexadecimal hash code.
fn assert_lists_object(attr_name: &str, expr: &str, class: &str) {
    let listed = listed_value("p1", &[], attr_name, expr);
    let hash = listed
        .strip_prefix(&format!("{class}@"))
        .unwrap_or_else(|| panic!("{listed:?} does not start with {class:?}@"));
    assert!(
        !hash.is_empty()
            && hash.len() <= 8
            && hash
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
        "not a hash code in hex: {hash:?} in {listed:?}"
    );
}

// p1a.txt: "... has to be one of 'a' or 'net.starlark.java.lib.json.Json@4d79fcd7' instead of
// 'zz'".
// Java: net/starlark/java/lib/json/Json.java:58 Json
#[test]
fn json_module_is_listed_as_class_and_hash() {
    assert_lists_object("x_json_module", "json", "net.starlark.java.lib.json.Json");
}

// p1a.txt: "'com.google.devtools.build.lib.analysis.starlark.StarlarkAttrModule@54be1292'".
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkAttrModule.java:91 StarlarkAttrModule
#[test]
fn attr_module_is_listed_as_class_and_hash() {
    assert_lists_object(
        "x_attr_module",
        "attr",
        "com.google.devtools.build.lib.analysis.starlark.StarlarkAttrModule",
    );
}

// p1a.txt: "'com.google.devtools.build.lib.analysis.starlark.StarlarkAttrModule$Descriptor@254bef14'".
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkAttrModule.java:1192 StarlarkAttrModule.Descriptor
#[test]
fn attr_descriptor_is_listed_as_class_and_hash() {
    assert_lists_object(
        "x_attr_descriptor",
        "attr.string()",
        "com.google.devtools.build.lib.analysis.starlark.StarlarkAttrModule$Descriptor",
    );
}

// p1a.txt: "'com.google.devtools.build.lib.analysis.starlark.StarlarkConfig@4c730c1e'".
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkConfig.java:34 StarlarkConfig
#[test]
fn config_module_is_listed_as_class_and_hash() {
    assert_lists_object(
        "x_config_module",
        "config",
        "com.google.devtools.build.lib.analysis.starlark.StarlarkConfig",
    );
}

// p1a.txt: "'com.google.devtools.build.lib.packages.BuildSetting@19334eb2'".
// Java: com/google/devtools/build/lib/packages/BuildSetting.java:26 BuildSetting
#[test]
fn build_setting_is_listed_as_class_and_hash() {
    assert_lists_object(
        "x_build_setting",
        "config.int(flag = True)",
        "com.google.devtools.build.lib.packages.BuildSetting",
    );
}

// p1a.txt: "'com.google.devtools.build.lib.rules.config.ConfigStarlarkCommon@29d0cd9f'".
// Java: com/google/devtools/build/lib/rules/config/ConfigStarlarkCommon.java:30 ConfigStarlarkCommon
#[test]
fn config_common_is_listed_as_class_and_hash() {
    assert_lists_object(
        "x_config_common",
        "config_common",
        "com.google.devtools.build.lib.rules.config.ConfigStarlarkCommon",
    );
}

// p1a.txt: "'com.google.devtools.build.lib.rules.platform.PlatformCommon@c985348'".
// Java: com/google/devtools/build/lib/rules/platform/PlatformCommon.java:26 PlatformCommon
#[test]
fn platform_common_is_listed_as_class_and_hash() {
    assert_lists_object(
        "x_platform_common",
        "platform_common",
        "com.google.devtools.build.lib.rules.platform.PlatformCommon",
    );
}

// p1a.txt: "'com.google.devtools.build.lib.rules.test.StarlarkTestingModule@a9e9062'".
// Java: com/google/devtools/build/lib/rules/test/StarlarkTestingModule.java:41 StarlarkTestingModule
#[test]
fn testing_module_is_listed_as_class_and_hash() {
    assert_lists_object(
        "x_testing_module",
        "testing",
        "com.google.devtools.build.lib.rules.test.StarlarkTestingModule",
    );
}

// p1a.txt: "'com.google.devtools.build.lib.packages.StarlarkDefinedAspect@a2ebfb02'" (a negative
// hash: Objects.hash of its fields, not an identity hash).
// Java: com/google/devtools/build/lib/packages/StarlarkDefinedAspect.java:459 StarlarkDefinedAspect.hashCode
#[test]
fn aspect_is_listed_as_class_and_hash() {
    assert_lists_object(
        "x_aspect",
        "aspect(implementation = _impl)",
        "com.google.devtools.build.lib.packages.StarlarkDefinedAspect",
    );
}

// p1a.txt: "'com.google.devtools.build.lib.analysis.starlark.StarlarkSubrule@4ff957ef'" (not
// exported: an identity hash).
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkSubrule.java:127 StarlarkSubrule.hashCode
#[test]
fn unexported_subrule_is_listed_as_class_and_hash() {
    assert_lists_object(
        "x_subrule",
        "subrule(implementation = _impl)",
        "com.google.devtools.build.lib.analysis.starlark.StarlarkSubrule",
    );
}

// p1sr3.txt (two JVM runs give the same text): an exported subrule hashes as
// Objects.hash(extensionLabel, exportedName), here //p1sr:defs.bzl and "sr".
// Java: com/google/devtools/build/lib/analysis/starlark/StarlarkSubrule.java:127 StarlarkSubrule.hashCode
#[test]
fn exported_subrule_is_listed_with_the_hash_of_its_label_and_name() {
    let listed = listed_value(
        "p1sr",
        &[
            "def _sr_impl(ctx):",
            "    pass",
            "sr = subrule(implementation = _sr_impl)",
        ],
        "x_exported_subrule",
        "sr",
    );
    assert_eq!(
        listed,
        "com.google.devtools.build.lib.analysis.starlark.StarlarkSubrule@6ee990d1"
    );
}

// p1sr3.txt: "'ConfigFeatureFlagTransitionFactory{attributeName=flags}'".
// Java: com/google/devtools/build/lib/rules/config/ConfigFeatureFlagTransitionFactory.java:172 ConfigFeatureFlagTransitionFactory.toString
#[test]
fn config_feature_flag_transition_is_listed_with_its_attribute_name() {
    let listed = listed_value(
        "p1sr",
        &[],
        "x_feature_flag_transition",
        "config_common.config_feature_flag_transition('flags')",
    );
    assert_eq!(
        listed,
        "ConfigFeatureFlagTransitionFactory{attributeName=flags}"
    );
}
