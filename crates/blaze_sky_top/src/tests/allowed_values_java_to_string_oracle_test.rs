//! `AllowedValueSet.getErrorReason` lists every allowed value with Java's `toString()`, here for
//! the values whose types the binary's .bzl globals take from the analysis and rules crates (the
//! loading crates' copies are tested in blaze_sky_loading). The expected texts come from the
//! oracle (bazel 9.3.2), ~/.cache/blaze/work/debugger-fix/probe-pa/p1a.txt and p1b.txt (two
//! runs) and p1d.txt; an identity hash differs between JVM runs, so it is masked.
// PORT: no Java test (the expected texts are the oracle's).
// Java: com/google/devtools/build/lib/packages/Attribute.java:233 Attribute.AllowedValueSet.getErrorReason

use crate::testing::BuildViewTestCase;

/// Loads `//p1:bad`, whose rule's attribute `attr_name` allows `'a'` and `expr`, with the value
/// `'zz'`, and returns the text the error lists for `expr`.
fn listed_value(attr_name: &str, expr: &str) -> String {
    listed_value_in(&["def _impl(ctx):", "    pass"], attr_name, expr).0
}

/// [`listed_value`] with `defs` (which defines `_impl`) as the first lines of `p1/defs.bzl`; the
/// rule's line follows them. Returns the test case too (for `ws`).
fn listed_value_in(defs: &[&str], attr_name: &str, expr: &str) -> (String, BuildViewTestCase) {
    let mut t = BuildViewTestCase::new();
    t.remove_fail_fast_handler();
    let rule_line =
        format!("r = rule(_impl, attrs = {{'{attr_name}': attr.string(values = ['a', {expr}])}})");
    let mut lines: Vec<&str> = defs.to_vec();
    lines.push(&rule_line);
    t.scratch.file("p1/defs.bzl", &lines);
    t.scratch.file(
        "p1/BUILD",
        &[
            "load(':defs.bzl', 'r')",
            &format!("r(name = 'bad', {attr_name} = 'zz')"),
        ],
    );
    let _ = t.get_target("//p1:bad");
    let prefix =
        format!("//p1:bad: invalid value in '{attr_name}' attribute: has to be one of 'a' or '");
    let message = t.assert_contains_event(&prefix).get_message().into_owned();
    let rest = &message[message.find(&prefix).unwrap() + prefix.len()..];
    let (listed, _) = rest
        .split_once("' instead of 'zz'")
        .unwrap_or_else(|| panic!("no \"' instead of 'zz'\" after the value in {message:?}"));
    (listed.to_owned(), t)
}

/// Checks that the error lists `class@`, then a lowercase hexadecimal hash code.
fn assert_lists_object(attr_name: &str, expr: &str, class: &str) {
    let listed = listed_value(attr_name, expr);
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

// Java: com/google/devtools/build/lib/packages/NativeInfo.java:140 NativeInfo.toString
#[test]
fn default_info_is_listed_as_its_repr() {
    assert_eq!(
        listed_value("x_default_info", "DefaultInfo()"),
        "struct(data_runfiles = None, default_runfiles = None, files = None, files_to_run = None)"
    );
}

// Java: com/google/devtools/build/lib/packages/StructImpl.java:165 StructImpl.toString
#[test]
fn output_group_info_is_listed_as_its_repr() {
    assert_eq!(
        listed_value("x_output_group_info", "OutputGroupInfo()"),
        "struct()"
    );
}

// Java: com/google/devtools/build/lib/packages/NativeInfo.java:140 NativeInfo.toString
#[test]
fn execution_info_is_listed_as_its_repr() {
    assert_eq!(
        listed_value("x_execution_info", "testing.ExecutionInfo({})"),
        "struct(exec_group = \"test\", requirements = {})"
    );
}

// Java: com/google/devtools/build/lib/packages/NativeInfo.java:140 NativeInfo.toString
#[test]
fn run_environment_info_is_listed_as_its_repr() {
    assert_eq!(
        listed_value("x_run_environment_info", "RunEnvironmentInfo()"),
        "struct(environment = {}, inherited_environment = [])"
    );
}

/// The first lines of p1d's defs.bzl (the oracle's file, ws/p1d/defs.bzl, lines 1-26).
const P1D_DEFS: &[&str] = &[
    "def _impl(ctx):",
    "    pass",
    "",
    "def _impl2(module_ctx, extra = 1, *args, **kwargs):",
    "    pass",
    "",
    "tc = tag_class(",
    "    attrs = {",
    "        \"s\": attr.string(),",
    "        \"ll\": attr.label_list(),",
    "        \"sd\": attr.string_dict(),",
    "        \"b\": attr.bool(),",
    "        \"i\": attr.int(),",
    "        \"sl\": attr.string_list(),",
    "    },",
    "    doc = \"A tag.\",",
    ")",
    "",
    "ext = module_extension(",
    "    implementation = _impl2,",
    "    tag_classes = {\"t\": tc, \"u\": tag_class()},",
    "    doc = \"An extension.\",",
    "    environ = [\"A\", \"B\"],",
    "    os_dependent = True,",
    "    arch_dependent = True,",
    ")",
];

const P1D_TAG_CLASS: &str = "TagClass[attributes=[Attribute(s, string), Attribute(ll, list(label)), \
    Attribute(sd, dict(string, string)), Attribute(b, boolean), Attribute(i, int), \
    Attribute(sl, list(string))], doc=Optional[A tag.], \
    attributeIndices={s=0, ll=1, sd=2, b=3, i=4, sl=5}]";

// p1d.txt (x_tag_class); p1a.txt lists an empty one as
// "TagClass[attributes=[], doc=Optional.empty, attributeIndices={}]".
// Java: com/google/devtools/build/lib/bazel/bzlmod/TagClass.java:28 TagClass
#[test]
fn tag_class_is_listed_as_its_record_string() {
    let (listed, _) = listed_value_in(P1D_DEFS, "x_tag_class", "tc");
    assert_eq!(listed, P1D_TAG_CLASS);
    assert_eq!(
        listed_value("x_tag_class", "tag_class()"),
        "TagClass[attributes=[], doc=Optional.empty, attributeIndices={}]"
    );
}

// p1d.txt (x_module_extension), with the package p1 for p1d.
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleExtension.java:37 ModuleExtension
#[test]
fn module_extension_is_listed_as_its_record_string() {
    let (listed, t) = listed_value_in(P1D_DEFS, "x_module_extension", "ext");
    assert_eq!(
        listed,
        format!(
            "ModuleExtension[implementation=_impl2(module_ctx, extra, args, kwargs), \
             tagClasses={{t={P1D_TAG_CLASS}, \
             u=TagClass[attributes=[], doc=Optional.empty, attributeIndices={{}}]}}, \
             doc=Optional[An extension.], definingBzlFileLabel=//p1:defs.bzl, location={}, \
             envVariables=[A, B], osDependent=true, archDependent=true, factsVersion=0]",
            t.ws("/workspace/p1/defs.bzl:19:23")
        )
    );
}

// p1d.txt (x_lambda_extension): a lambda prints as `lambda(c)`, and the location is the call's
// opening parenthesis (there line 31, column 70; here on the rule's line).
// Java: com/google/devtools/build/lib/bazel/bzlmod/ModuleExtension.java:37 ModuleExtension
// Java: net/starlark/java/eval/StarlarkFunction.java:238 StarlarkFunction.toString
#[test]
fn lambda_module_extension_is_listed_as_its_record_string() {
    let expr = "module_extension(implementation = lambda c: None)";
    let (listed, t) = listed_value_in(&["def _impl(ctx):", "    pass"], "x_lambda_extension", expr);
    let rule_line = format!(
        "r = rule(_impl, attrs = {{'x_lambda_extension': attr.string(values = ['a', {expr}])}})"
    );
    let column = rule_line.find("module_extension(").unwrap() + "module_extension(".len();
    assert_eq!(
        listed,
        format!(
            "ModuleExtension[implementation=lambda(c), tagClasses={{}}, doc=Optional.empty, \
             definingBzlFileLabel=//p1:defs.bzl, location={}, envVariables=[], \
             osDependent=false, archDependent=false, factsVersion=0]",
            t.ws(&format!("/workspace/p1/defs.bzl:3:{column}"))
        )
    );
}

// p1a.txt and p1d.txt: "'com.google.devtools.build.lib.bazel.repository.starlark.
// StarlarkRepositoryModule$StarlarkRepoRule@4ffb415e'".
// Java: com/google/devtools/build/lib/bazel/repository/starlark/StarlarkRepositoryModule.java:122 StarlarkRepositoryModule.StarlarkRepoRule
#[test]
fn repository_rule_is_listed_as_class_and_hash() {
    assert_lists_object(
        "x_repository_rule",
        "repository_rule(implementation = _impl)",
        "com.google.devtools.build.lib.bazel.repository.starlark.StarlarkRepositoryModule$StarlarkRepoRule",
    );
}
