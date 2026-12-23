//! Port of `src/test/java/com/google/devtools/build/lib/analysis/VisibilityProviderTest.java`
//! (a `BuildViewTestCase`).

use blaze_analysis::configuredtargets::get_visibility_provider;
use blaze_analysis::providers::visibility::VisibilityProvider;

use crate::testing::BuildViewTestCase;

// Java: src/test/java/com/google/devtools/build/lib/analysis/VisibilityProviderTest.java:33 VisibilityProviderTest.setUp
fn set_up() -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();
    t.set_build_language_options(&[
        // Let's test the case where input files have proper visibilities by default.
        "--incompatible_no_implicit_file_export",
    ]);

    // NB: BuildViewTestCase sets the default_visibility to public unless we opt out. Since we're
    // only testing the visibility provider, and not doing actual visibility checking, we don't opt
    // out. This helps keep our test cases a little more readable.
    t
}

/// Returns the visibility provider of the configured target with the given label.
// Java: src/test/java/com/google/devtools/build/lib/analysis/VisibilityProviderTest.java:44 VisibilityProviderTest.getVisibility
fn get_visibility(t: &mut BuildViewTestCase, label: &str) -> VisibilityProvider {
    let target = t.get_configured_target(label).unwrap_or_else(|| {
        panic!("NullPointerException: Configured target for {label} was unexpectedly null")
    });
    // Every configured target is a VisibilityProvider in Java, so getProvider never answers null
    // for one; `get_visibility_provider` is that lookup.
    get_visibility_provider(&target)
}

/// Returns the packages the given visibility provider names, as `PackageGroupContents
/// .packageStrings` reports them (with the double slash), sorted: the Java assertions compare
/// them without order.
// Java: src/test/java/com/google/devtools/build/lib/analysis/VisibilityProviderTest.java:56 VisibilityProviderTest.getVisibilityStrings
fn get_visibility_strings(provider: &VisibilityProvider) -> Vec<String> {
    let mut strings: Vec<String> = provider
        .get_visibility()
        .to_list()
        .iter()
        .flat_map(|pgc| pgc.get().package_strings(/* include_double_slash= */ true))
        .collect();
    strings.sort();
    strings
}

/// `containsExactly(expected...)` (no order).
fn sorted(expected: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = expected.iter().map(|s| (*s).to_owned()).collect();
    v.sort();
    v
}

/// Creates definition of `//rules:simple_rule.bzl%simple_rule`, a rule that has a label
/// attribute `dep` and implicit output `<NAME>.bin`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/VisibilityProviderTest.java:66 VisibilityProviderTest.defineSimpleRule
fn define_simple_rule(t: &BuildViewTestCase) {
    t.scratch.file("rules/BUILD", &[]);
    t.scratch.file(
        "rules/simple_rule.bzl",
        &[r#"def _impl(ctx):
    ctx.actions.write(ctx.outputs.out, "")

simple_rule = rule(
    implementation = _impl,
    attrs = {"dep": attr.label(mandatory=False, allow_files=True)},
    outputs = {"out": "%{name}.bin"},
)
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/VisibilityProviderTest.java:83 VisibilityProviderTest.providerValueForTargetsInBuildFile
#[test]
fn provider_value_for_targets_in_build_file() {
    let mut t = set_up();
    define_simple_rule(&t);
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

package(default_visibility=["//default:__pkg__"])

simple_rule(
    name = "rule_target",
    dep = "implicit_input.cc",
    visibility = ["//client:__pkg__"],
)

package_group(
    name = "pkg_group",
)

exports_files(["explicit_input.txt"])
exports_files(["explicit_input_with_vis.txt"], visibility=["//client:__pkg__"])
"#],
    );

    let rule_target_visibility = get_visibility(&mut t, "//pkg:rule_target");
    // The declaration location //pkg is not appended to visibility, but the visibility check will
    // treat it as if it were there. Same below.
    assert_eq!(
        get_visibility_strings(&rule_target_visibility),
        sorted(&["//client"])
    );
    assert!(!rule_target_visibility.is_created_in_symbolic_macro());

    let pkg_group_visibility = get_visibility(&mut t, "//pkg:pkg_group");
    assert_eq!(
        get_visibility_strings(&pkg_group_visibility),
        sorted(&["public"])
    );
    assert!(!pkg_group_visibility.is_created_in_symbolic_macro());

    let explicit_input_visibility = get_visibility(&mut t, "//pkg:explicit_input.txt");
    assert_eq!(
        get_visibility_strings(&explicit_input_visibility),
        sorted(&["public"])
    );
    assert!(!explicit_input_visibility.is_created_in_symbolic_macro());

    let explicit_input_with_vis_visibility =
        get_visibility(&mut t, "//pkg:explicit_input_with_vis.txt");
    assert_eq!(
        get_visibility_strings(&explicit_input_with_vis_visibility),
        sorted(&["//client"])
    );
    assert!(!explicit_input_with_vis_visibility.is_created_in_symbolic_macro());

    let implicit_input_visibility = get_visibility(&mut t, "//pkg:implicit_input.cc");
    // Private (not public, not default_visibility), due to --incompatible_no_implicit_file_export.
    assert_eq!(
        get_visibility_strings(&implicit_input_visibility),
        Vec::<String>::new()
    );
    assert!(!implicit_input_visibility.is_created_in_symbolic_macro());

    let output_visibility = get_visibility(&mut t, "//pkg:rule_target.bin");
    assert_eq!(
        get_visibility_strings(&output_visibility),
        sorted(&["//client"])
    );
    assert!(!output_visibility.is_created_in_symbolic_macro());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/VisibilityProviderTest.java:136 VisibilityProviderTest.providerValueForTargetsInMacro
#[test]
fn provider_value_for_targets_in_macro() {
    let mut t = set_up();
    define_simple_rule(&t);
    t.scratch.file("lib/BUILD", &[]);
    t.scratch.file(
        "lib/macro.bzl",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

def _impl(name, visibility):
    simple_rule(
        name = name + "_rule_target",
        # No implicit input file, because they can only be created outside a symbolic
        # macro, and anyway that would be redundant with the above test case.
        visibility = ["//client:__pkg__"],
    )
    native.package_group(
        name = name + "_pkg_group",
    )
    native.exports_files([name + "_explicit_input.txt"])
    native.exports_files(
        [name + "_explicit_input_with_vis.txt"],
        visibility=["//client:__pkg__"])

my_macro = macro(implementation = _impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//lib:macro.bzl", "my_macro")

package(default_visibility=["//default:__pkg__"])

my_macro(name = "foo")
"#],
    );

    let rule_target_visibility = get_visibility(&mut t, "//pkg:foo_rule_target");
    // The declaration location //lib comes from the visibility attribute (after it has been
    // processed in RuleFactory). Same below.
    assert_eq!(
        get_visibility_strings(&rule_target_visibility),
        sorted(&["//client", "//lib"])
    );
    assert!(rule_target_visibility.is_created_in_symbolic_macro());

    let pkg_group_visibility = get_visibility(&mut t, "//pkg:foo_pkg_group");
    assert_eq!(
        get_visibility_strings(&pkg_group_visibility),
        sorted(&["public"])
    );
    // This is actually incorrect, but we don't care because package groups are always public.
    // (Storing the correct value would require a bool, so we don't bother.)
    assert!(!pkg_group_visibility.is_created_in_symbolic_macro());

    let explicit_input_visibility = get_visibility(&mut t, "//pkg:foo_explicit_input.txt");
    assert_eq!(
        get_visibility_strings(&explicit_input_visibility),
        sorted(&["public"])
    );
    assert!(explicit_input_visibility.is_created_in_symbolic_macro());

    let explicit_input_with_vis_visibility =
        get_visibility(&mut t, "//pkg:foo_explicit_input_with_vis.txt");
    assert_eq!(
        get_visibility_strings(&explicit_input_with_vis_visibility),
        sorted(&["//client", "//lib"])
    );
    assert!(explicit_input_with_vis_visibility.is_created_in_symbolic_macro());

    let output_visibility = get_visibility(&mut t, "//pkg:foo_rule_target.bin");
    assert_eq!(
        get_visibility_strings(&output_visibility),
        sorted(&["//client", "//lib"])
    );
    assert!(output_visibility.is_created_in_symbolic_macro());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/VisibilityProviderTest.java:199 VisibilityProviderTest.providerValueForAlias
#[test]
fn provider_value_for_alias() {
    let mut t = set_up();
    // Check the provider of an alias target declared in a BUILD file referencing an actual target
    // in a macro, and vice versa.
    define_simple_rule(&t);
    t.scratch.file(
        // Put the .bzl in //pkg so we don't have to declare //pkg:__pkg__ in visibility.
        "pkg/macro.bzl",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

def _impl(name, visibility):
    simple_rule(
        name = name + "_actual",
        visibility = ["//actual_client:__pkg__"])
    native.alias(
        name = name + "_alias",
        actual = "//pkg:actual",
        visibility = ["//alias_client:__pkg__"],
    )

my_macro = macro(implementation = _impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")
load("//pkg:macro.bzl", "my_macro")

my_macro(name = "foo")

simple_rule(
    name = "actual",
    visibility = ["//actual_client:__pkg__"],
)

alias(
    name = "alias",
    actual = ":foo_actual",
    visibility = ["//alias_client:__pkg__"],
)
"#],
    );

    let build_file_alias_visibility = get_visibility(&mut t, "//pkg:alias");
    assert_eq!(
        get_visibility_strings(&build_file_alias_visibility),
        sorted(&["//alias_client"])
    );
    assert!(!build_file_alias_visibility.is_created_in_symbolic_macro());

    let macro_alias_visibility = get_visibility(&mut t, "//pkg:foo_alias");
    assert_eq!(
        get_visibility_strings(&macro_alias_visibility),
        sorted(&["//alias_client", "//pkg"])
    );
    assert!(macro_alias_visibility.is_created_in_symbolic_macro());
}
