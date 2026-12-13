//! Port of `src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java` (a
//! `BuildViewTestCase`): how the visibility system works with respect to symbolic macros (the
//! Macro-Aware Visibility design).
//!
//! PORT: Java's `@TestParameters` method (run once per parameter set by `TestParameterInjector`)
//! is one Rust test that loops over the same parameter sets in the same order, with a fresh test
//! case per set as the injector gives. Java's overloads (`visibilityErrorMessage`,
//! `assertVisibilityDisallows`) are two functions each; the one with `dependencyIsAlias` has the
//! suffix `_with_alias_flag`.

use crate::testing::BuildViewTestCase;

/// A fresh test case with the class's `getDefaultVisibility()` override.
fn set_up() -> BuildViewTestCase {
    let mut t = BuildViewTestCase::new();
    // We're testing visibility. Avoid having to litter our test cases with `visibility=` attribute
    // declarations, by using the same behavior seen in production.
    // Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:37 MacroVisibilityTest.getDefaultVisibility
    t.set_default_visibility("private");
    t
}

/// Returns a substring expected to be in the error event reported for a visibility violation from
/// `consumer` (expressed as a label string) to `dependency` (expressed as a label string, or for
/// `alias` targets, the string returned by `AliasProvider.describeTargetWithAliases`).
// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:49 MacroVisibilityTest.visibilityErrorMessage
fn visibility_error_message_with_alias_flag(
    consumer: &str,
    dependency: &str,
    dependency_is_alias: bool,
) -> String {
    let dependency = if !dependency_is_alias {
        format!("target '{dependency}'")
    } else {
        dependency.to_string()
    };
    format!("Visibility error:\n{dependency} is not visible from\ntarget '{consumer}'")
}

/// Convenience wrapper for [`visibility_error_message_with_alias_flag`] for when `dependency` is
/// not an `alias`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:62 MacroVisibilityTest.visibilityErrorMessage
fn visibility_error_message(consumer: &str, dependency: &str) -> String {
    visibility_error_message_with_alias_flag(
        consumer, dependency, /* dependency_is_alias= */ false,
    )
}

/// Requests the evaluation of the configured target identified by the label `consumer`, and
/// asserts that the target analyzes successfully and has a dependency on the target identified by
/// the label `dependency`.
///
/// Does not work when `dependency` is an `alias` target.
// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:73 MacroVisibilityTest.assertVisibilityPermits
fn assert_visibility_permits(t: &mut BuildViewTestCase, consumer: &str, dependency: &str) {
    let consumer_target = t.get_configured_target(consumer);
    // If the dependency is in fact *not* visible, consumerTarget will be null. So we assert on the
    // absence of the visibility error event first, to deliver a better error message than just
    // saying consumerTarget was null. (We can't just attach a nicer message to the null check
    // because consumerTarget could be null due to other unexpected errors.)
    //
    // This nicer handling is moot if the failFastHandler is present, in which case we'll see the
    // visibility error event in a traceback.
    t.assert_does_not_contain_event(&visibility_error_message(consumer, dependency));
    let consumer_target = consumer_target.unwrap_or_else(|| {
        panic!("{consumer} had an error (other than a visibility violation on {dependency})")
    });
    assert!(
        t.get_direct_prerequisite(&consumer_target, dependency)
            .is_some(),
        "{consumer} does not have a dependency on {dependency}"
    );
}

/// Requests the evaluation of the configured target identified by the label `consumer`, and
/// asserts that the target is in error due to a visibility violation on the target identified by
/// the label `dependency`.
///
/// Removes the `failFastHandler`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:100 MacroVisibilityTest.assertVisibilityDisallows
fn assert_visibility_disallows_with_alias_flag(
    t: &mut BuildViewTestCase,
    consumer: &str,
    dependency: &str,
    dependency_is_alias: bool,
) {
    t.remove_fail_fast_handler();
    let consumer_target = t.get_configured_target(consumer);
    assert!(
        consumer_target.is_none(),
        "{consumer} unexpectedly did not have an error (no visibility violation due to {dependency})"
    );
    t.assert_contains_event(&visibility_error_message_with_alias_flag(
        consumer,
        dependency,
        dependency_is_alias,
    ));
}

/// Convenience wrapper for [`assert_visibility_disallows_with_alias_flag`] for when `dependency`
/// is not an `alias`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:117 MacroVisibilityTest.assertVisibilityDisallows
fn assert_visibility_disallows(t: &mut BuildViewTestCase, consumer: &str, dependency: &str) {
    assert_visibility_disallows_with_alias_flag(
        t, consumer, dependency, /* dependency_is_alias= */ false,
    );
}

/// Creates definition of `//rules:simple_rule.bzl%simple_rule`, a rule that has a label attribute
/// `dep` and implicit output `<NAME>.bin`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:125 MacroVisibilityTest.defineSimpleRule
fn define_simple_rule(t: &mut BuildViewTestCase) {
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

/// Creates a package `//common` defining several `simple_rule` targets with the given names and
/// visibility declarations.
///
/// The argument list must have even length, and contains pairs of (unquoted) target names and
/// Starlark expression strings that evaluate to visibility lists (e.g. pass the string `"[]"` for
/// no visibility).
// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:149 MacroVisibilityTest.defineCommonPackageWithSimpleTargets
fn define_common_package_with_simple_targets(
    t: &mut BuildViewTestCase,
    target_names_and_visibilities: &[&str],
) {
    // Preconditions.checkArgument
    assert!(
        target_names_and_visibilities.len() % 2 == 0,
        "IllegalArgumentException"
    );
    let mut s = String::new();
    s.push_str(
        r#"load("//rules:simple_rule.bzl", "simple_rule")
"#,
    );
    for pair in target_names_and_visibilities.chunks(2) {
        s.push_str(&format!(
            r#"simple_rule(
    name = "{}",
    visibility = {},
)
"#,
            pair[0], pair[1]
        ));
    }
    t.scratch.file("common/BUILD", &[&s]);
}

/// Defines a macro `name` whose body calls symbol `wraps` to instantiate its main target or
/// submacro, passing along `attr_expr`.
///
/// The new macro is declared in `//${pkg}:macro.bzl`. It takes an optional `dep` attribute.
// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:610 MacroVisibilityTest.defineWrappingMacro
fn define_wrapping_macro(
    t: &mut BuildViewTestCase,
    pkg: &str,
    name: &str,
    wraps: &str,
    attr_expr: &str,
) {
    let i = wraps.find('%');
    // Preconditions.checkArgument(i != -1)
    let i = i.expect("IllegalArgumentException");
    let bzl_to_load = &wraps[..i];
    let symbol_name = &wraps[i + 1..];

    t.scratch.file(&format!("{pkg}/BUILD"), &[]);
    t.scratch.file(
        &format!("{pkg}/macro.bzl"),
        &[&format!(
            r#"load("{1}", "{2}")

def _impl(name, visibility, dep):
    {2}(
        name = name,
        {3},
    )

{0} = macro(
    implementation = _impl,
    attrs = {{"dep": attr.label(mandatory=False)}},
)
"#,
            name, bzl_to_load, symbol_name, attr_expr
        )],
    );
}

/// Defines a macro `name` whose body calls `wraps` to instantiate its main target or submacro,
/// forwarding along the `dep` attribute (if supplied) unchanged.
///
/// The new macro is declared in `//<name>:macro.bzl`.
// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:649 MacroVisibilityTest.defineWrappingMacroWithSameDep
fn define_wrapping_macro_with_same_dep(t: &mut BuildViewTestCase, name: &str, wraps: &str) {
    define_wrapping_macro(t, name, name, wraps, "dep = dep");
}

/// Defines a macro `name` whose body calls `wraps` to instantiate its main target or submacro,
/// passing `hardcoded_dep` as the value of the `dep` attribute.
///
/// The new macro is declared in `//<name>:macro.bzl`. It takes an optional `dep` attribute
/// itself, which gets ignored.
// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:667 MacroVisibilityTest.defineWrappingMacroWithHardcodedDep
fn define_wrapping_macro_with_hardcoded_dep(
    t: &mut BuildViewTestCase,
    name: &str,
    wraps: &str,
    hardcoded_dep: &str,
) {
    define_wrapping_macro(t, name, name, wraps, &format!("dep = \"{hardcoded_dep}\""));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:172 MacroVisibilityTest.buildFileAccessToMacroTargetsIsControlled
#[test]
fn build_file_access_to_macro_targets_is_controlled() {
    let mut t = set_up();
    define_simple_rule(&mut t);
    t.scratch.file("lib/BUILD", &[]);
    t.scratch.file(
        "lib/macro.bzl",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

def _impl(name, visibility):
    simple_rule(
        name = name + "_exported",
        visibility = ["//pkg:__pkg__"],
    )
    simple_rule(
        name = name + "_internal",
    )
    native.exports_files([name + "_exported_input"], visibility = ["//pkg:__pkg__"])
    native.exports_files([name + "_internal_input"], visibility = ["//visibility:private"])

my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")
load("//lib:macro.bzl", "my_macro")

my_macro(name = "foo")

simple_rule(name = "consumes_exported_ruletarget", dep = ":foo_exported")
simple_rule(name = "consumes_exported_output", dep = ":foo_exported.bin")
simple_rule(name = "consumes_exported_input", dep = ":foo_exported_input")
simple_rule(name = "consumes_internal_ruletarget", dep = ":foo_internal")
simple_rule(name = "consumes_internal_output", dep = ":foo_internal.bin")
simple_rule(name = "consumes_internal_input", dep = ":foo_internal_input")
"#],
    );
    assert_visibility_permits(
        &mut t,
        "//pkg:consumes_exported_ruletarget",
        "//pkg:foo_exported",
    );
    assert_visibility_permits(
        &mut t,
        "//pkg:consumes_exported_output",
        "//pkg:foo_exported.bin",
    );
    assert_visibility_permits(
        &mut t,
        "//pkg:consumes_exported_input",
        "//pkg:foo_exported_input",
    );
    assert_visibility_disallows(
        &mut t,
        "//pkg:consumes_internal_ruletarget",
        "//pkg:foo_internal",
    );
    assert_visibility_disallows(
        &mut t,
        "//pkg:consumes_internal_output",
        "//pkg:foo_internal.bin",
    );
    assert_visibility_disallows(
        &mut t,
        "//pkg:consumes_internal_input",
        "//pkg:foo_internal_input",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:218 MacroVisibilityTest.macroAccessToBuildFileTargetsIsControlled
#[test]
fn macro_access_to_build_file_targets_is_controlled() {
    let mut t = set_up();
    define_simple_rule(&mut t);
    t.scratch.file("lib/BUILD", &[]);
    t.scratch.file(
        "lib/macro.bzl",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

def _impl(name, visibility):
    simple_rule(name = name + "_consumes_exported_ruletarget", dep = "//pkg:exported")
    simple_rule(name = name + "_consumes_exported_output", dep = "//pkg:exported.bin")
    simple_rule(name = name + "_consumes_exported_input", dep = "//pkg:exported_input")
    simple_rule(name = name + "_consumes_internal_ruletarget", dep = "//pkg:internal")
    simple_rule(name = name + "_consumes_internal_output", dep = "//pkg:internal.bin")
    simple_rule(name = name + "_consumes_internal_input", dep = "//pkg:internal_input")

my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")
load("//lib:macro.bzl", "my_macro")

my_macro(name = "foo")

simple_rule(
    name = "exported",
    visibility = ["//lib:__pkg__"],
)
simple_rule(
    name = "internal",
)
exports_files(["exported_input"], visibility = ["//lib:__pkg__"])
exports_files(["internal_input"], visibility = ["//visibility:private"])
"#],
    );
    assert_visibility_permits(
        &mut t,
        "//pkg:foo_consumes_exported_ruletarget",
        "//pkg:exported",
    );
    assert_visibility_permits(
        &mut t,
        "//pkg:foo_consumes_exported_output",
        "//pkg:exported.bin",
    );
    assert_visibility_permits(
        &mut t,
        "//pkg:foo_consumes_exported_input",
        "//pkg:exported_input",
    );
    assert_visibility_disallows(
        &mut t,
        "//pkg:foo_consumes_internal_ruletarget",
        "//pkg:internal",
    );
    assert_visibility_disallows(
        &mut t,
        "//pkg:foo_consumes_internal_output",
        "//pkg:internal.bin",
    );
    assert_visibility_disallows(
        &mut t,
        "//pkg:foo_consumes_internal_input",
        "//pkg:internal_input",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:264 MacroVisibilityTest.macroAccessToOtherMacrosInSameBuildFileIsControlled
#[test]
fn macro_access_to_other_macros_in_same_build_file_is_controlled() {
    let mut t = set_up();
    define_simple_rule(&mut t);
    t.scratch.file("producer/BUILD", &[]);
    t.scratch.file(
        "producer/macro.bzl",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

def _impl(name, visibility):
    simple_rule(
        name = name + "_internal",
    )
    simple_rule(
        name = name + "_visible_to_pkg",
        visibility = ["//pkg:__pkg__"],
    )
    simple_rule(
        name = name + "_visible_to_consumer",
        visibility = ["//consumer:__pkg__"],
    )

producer_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file("consumer/BUILD", &[]);
    t.scratch.file(
        "consumer/macro.bzl",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

def _impl(name, visibility):
    simple_rule(
        name = name + "_consumes_internal",
        dep = "//pkg:foo_internal",
    )
    simple_rule(
        name = name + "_consumes_visible_to_pkg",
        dep = "//pkg:foo_visible_to_pkg",
    )
    simple_rule(
        name = name + "_consumes_visible_to_consumer",
        dep = "//pkg:foo_visible_to_consumer",
    )

consumer_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//producer:macro.bzl", "producer_macro")
load("//consumer:macro.bzl", "consumer_macro")

producer_macro(name = "foo")
consumer_macro(name = "bar")
"#],
    );
    assert_visibility_disallows(&mut t, "//pkg:bar_consumes_internal", "//pkg:foo_internal");
    assert_visibility_disallows(
        &mut t,
        "//pkg:bar_consumes_visible_to_pkg",
        "//pkg:foo_visible_to_pkg",
    );
    assert_visibility_permits(
        &mut t,
        "//pkg:bar_consumes_visible_to_consumer",
        "//pkg:foo_visible_to_consumer",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:326 MacroVisibilityTest.siblingsInSameMacroCanSeeEachOther
#[test]
fn siblings_in_same_macro_can_see_each_other() {
    let mut t = set_up();
    define_simple_rule(&mut t);
    t.scratch.file("lib/BUILD", &[]);
    t.scratch.file(
        "lib/macro.bzl",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

def _impl(name, visibility):
    simple_rule(
        name = name + "_ruletarget",
    )
    simple_rule(
        name = name + "_consumes_ruletarget",
        dep = name + "_ruletarget",
    )
    native.exports_files([name + "_input"], visibility = ["//visibility:private"])
    simple_rule(
        name = name + "_consumes_input",
        dep = name + "_input",
    )

my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")
load("//lib:macro.bzl", "my_macro")

my_macro(name = "foo")

simple_rule(
    name = "control",
    dep = ":foo_ruletarget",
)
"#],
    );
    assert_visibility_permits(
        &mut t,
        "//pkg:foo_consumes_ruletarget",
        "//pkg:foo_ruletarget",
    );
    assert_visibility_permits(&mut t, "//pkg:foo_consumes_input", "//pkg:foo_input");
    assert_visibility_disallows(&mut t, "//pkg:control", "//pkg:foo_ruletarget");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:370 MacroVisibilityTest.buildFileTargetIsVisibleToTargetsDefinedByMacroFromSamePackage
#[test]
fn build_file_target_is_visible_to_targets_defined_by_macro_from_same_package() {
    let mut t = set_up();
    // This test is needed because the declaration location of a target is only materialized in its
    // visibility attribute when the target is declared inside a symbolic macro. We need to
    // confirm that we're still allowing the edge from a target declared by a macro whose code is in
    // //pkg, to a dependency declared in //pkg:BUILD, despite the dependency not materializing
    // //pkg in its own visibility.
    define_simple_rule(&mut t);
    t.scratch.file(
        "pkg/macro.bzl",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

def _impl(name, visibility):
    simple_rule(name = name + "_macro_target", dep = "//pkg:build_target")

my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "other_pkg/BUILD",
        &[r#"load("//pkg:macro.bzl", "my_macro")

my_macro(name = "foo")
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

simple_rule(name = "build_target")
"#],
    );
    // Allowed because my_macro's code was defined in //pkg, even though it was instantiated in
    // //other_pkg.
    assert_visibility_permits(&mut t, "//other_pkg:foo_macro_target", "//pkg:build_target");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:408 MacroVisibilityTest.macroDefinitionLocationIsDeterminedByExportAssignment
#[test]
fn macro_definition_location_is_determined_by_export_assignment() {
    let mut t = set_up();
    // Consider a target declared by a helper func in //A, which is called from an impl func in //B,
    // which is used in a macro() definition in //C, which is loaded and exported by //D, and called
    // by a legacy macro defined in //E, itself called in a BUILD file in //F. Then the declaration
    // location of the target is considered to be //D, where the export occurs, rather than any of
    // those other packages.
    //
    // This test defines six targets in //pkg, visible to each of //A through //F. The helper
    // function in //A declares six targets that try to consume each of the respective targets from
    // //pkg. Only the one that consumes the target visible to //D is allowed to succeed.
    define_simple_rule(&mut t);
    t.scratch.file("A/BUILD", &[]);
    t.scratch.file(
        "A/helper.bzl",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")
def helper(name):
    for c in ["A", "B", "C", "D", "E", "F"]:
      simple_rule(
          name = name + "_wants_vis_to_%s" % c,
          dep = "//pkg:vis_to_%s" % c,
      )
"#],
    );
    t.scratch.file("B/BUILD", &[]);
    t.scratch.file(
        "B/impl.bzl",
        &[r#"load("//A:helper.bzl", "helper")
def impl(name, visibility):
    helper(name)
"#],
    );
    t.scratch.file("C/BUILD", &[]);
    t.scratch.file(
        "C/metamacro.bzl",
        &[r#"load("//B:impl.bzl", "impl")
def metamacro():
    return macro(implementation = impl)
"#],
    );
    t.scratch.file("D/BUILD", &[]);
    t.scratch.file(
        "D/my_macro.bzl",
        &[r#"load("//C:metamacro.bzl", "metamacro")
my_macro = metamacro()
"#],
    );
    t.scratch.file("E/BUILD", &[]);
    t.scratch.file(
        "E/legacy_macro.bzl",
        &[r#"load("//D:my_macro.bzl", "my_macro")
def legacy_macro(name):
    my_macro(name = name)
"#],
    );
    t.scratch.file(
        "F/BUILD",
        &[r#"load("//E:legacy_macro.bzl", "legacy_macro")

legacy_macro(name = "consumer")
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

[
    simple_rule(
        name = "vis_to_%s" % c,
        visibility = ["//%s:__pkg__" % c])
    for c in ["A", "B", "C", "D", "E", "F"]
]
"#],
    );
    assert_visibility_disallows(&mut t, "//F:consumer_wants_vis_to_A", "//pkg:vis_to_A");
    assert_visibility_disallows(&mut t, "//F:consumer_wants_vis_to_B", "//pkg:vis_to_B");
    assert_visibility_disallows(&mut t, "//F:consumer_wants_vis_to_C", "//pkg:vis_to_C");
    assert_visibility_permits(&mut t, "//F:consumer_wants_vis_to_D", "//pkg:vis_to_D");
    assert_visibility_disallows(&mut t, "//F:consumer_wants_vis_to_E", "//pkg:vis_to_E");
    assert_visibility_disallows(&mut t, "//F:consumer_wants_vis_to_F", "//pkg:vis_to_F");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:491 MacroVisibilityTest.locationOfTargetDeclarationIsInnermostMacro
#[test]
fn location_of_target_declaration_is_innermost_macro() {
    let mut t = set_up();
    // The //common package has a target visible to an outer macro and a target visible to an inner
    // macro. In //pkg, the outer macro is instantiated as "foo" and the inner as "foo_inner". We
    // check each combination of foo and foo_inner trying to access the two common targets.
    define_simple_rule(&mut t);
    define_common_package_with_simple_targets(
        &mut t,
        &[
            "vis_to_inner",
            "['//inner:__pkg__']",
            "vis_to_outer",
            "['//outer:__pkg__']",
        ],
    );
    t.scratch.file("inner/BUILD", &[]);
    t.scratch.file(
        "inner/macro.bzl",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

def _impl(name, visibility):
    simple_rule(
        name = name + "_wants_vis_to_inner",
        dep = "//common:vis_to_inner",
    )
    simple_rule(
        name = name + "_wants_vis_to_outer",
        dep = "//common:vis_to_outer",
    )

inner_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file("outer/BUILD", &[]);
    t.scratch.file(
        "outer/macro.bzl",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")
load("//inner:macro.bzl", "inner_macro")

def _impl(name, visibility):
    inner_macro(name = name + "_inner")
    simple_rule(
        name = name + "_wants_vis_to_inner",
        dep = "//common:vis_to_inner",
    )
    simple_rule(
        name = name + "_wants_vis_to_outer",
        dep = "//common:vis_to_outer",
    )

outer_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//outer:macro.bzl", "outer_macro")

outer_macro(name = "foo")
"#],
    );
    assert_visibility_permits(
        &mut t,
        "//pkg:foo_inner_wants_vis_to_inner",
        "//common:vis_to_inner",
    );
    assert_visibility_disallows(
        &mut t,
        "//pkg:foo_inner_wants_vis_to_outer",
        "//common:vis_to_outer",
    );
    assert_visibility_disallows(
        &mut t,
        "//pkg:foo_wants_vis_to_inner",
        "//common:vis_to_inner",
    );
    assert_visibility_permits(
        &mut t,
        "//pkg:foo_wants_vis_to_outer",
        "//common:vis_to_outer",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:555 MacroVisibilityTest.buildFileCanDelegateVisibilityPrivilegesToMacro
#[test]
fn build_file_can_delegate_visibility_privileges_to_macro() {
    // @TestParameters({"{depIsConfigurable: false}", "{depIsConfigurable: true}"})
    for dep_is_configurable in [false, true] {
        let mut t = set_up();
        define_simple_rule(&mut t);
        define_common_package_with_simple_targets(&mut t, &["vis_to_pkg", "['//pkg:__pkg__']"]);
        t.scratch.file("macros/BUILD", &[]);
        t.scratch.file(
            "macros/simple_rule_wrapper.bzl",
            &[&format!(
                r#"load("//rules:simple_rule.bzl", "simple_rule")

def _impl(name, visibility, dep):
    simple_rule(
        name = name,
        dep = dep,
    )

simple_rule_wrapper = macro(
    implementation = _impl,
    attrs = {{"dep": attr.label(configurable={})}},
)
"#,
                if dep_is_configurable { "True" } else { "False" }
            )],
        );
        t.scratch.file(
            "pkg/BUILD",
            &[
                r#"load("//macros:simple_rule_wrapper.bzl", "simple_rule_wrapper")

simple_rule_wrapper(
    name = "foo",
    dep = "//common:vis_to_pkg",
)
"#,
            ],
        );
        // Allowed, even though //pkg:foo's declaration location is not //pkg, because the macro that
        // //pkg:foo is declared in is itself declared in //pkg and passes vis_to_pkg in as an
        // attribute.
        assert_visibility_permits(&mut t, "//pkg:foo", "//common:vis_to_pkg");
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:673 MacroVisibilityTest.outerMacroCanDelegateVisibilityPrivilegesToSubmacro
#[test]
fn outer_macro_can_delegate_visibility_privileges_to_submacro() {
    let mut t = set_up();
    define_simple_rule(&mut t);
    define_common_package_with_simple_targets(&mut t, &["vis_to_outer", "['//outer:__pkg__']"]);
    define_wrapping_macro_with_same_dep(&mut t, "inner", "//rules:simple_rule.bzl%simple_rule");
    define_wrapping_macro_with_hardcoded_dep(
        &mut t,
        "outer",
        "//inner:macro.bzl%inner",
        "//common:vis_to_outer",
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//outer:macro.bzl", "outer")

outer(name = "foo")
"#],
    );
    // Allowed by same reasoning as buildFileCanDelegateVisibilityPrivilegesToMacro(), but with the
    // privilege originating from an outer macro rather than from the BUILD file.
    assert_visibility_permits(&mut t, "//pkg:foo", "//common:vis_to_outer");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:693 MacroVisibilityTest.delegationCanBeTransitiveThroughAnIntermediaryMacro
#[test]
fn delegation_can_be_transitive_through_an_intermediary_macro() {
    let mut t = set_up();
    define_simple_rule(&mut t);
    define_common_package_with_simple_targets(&mut t, &["vis_to_pkg", "['//pkg:__pkg__']"]);
    define_wrapping_macro_with_same_dep(&mut t, "inner", "//rules:simple_rule.bzl%simple_rule");
    define_wrapping_macro_with_same_dep(&mut t, "outer", "//inner:macro.bzl%inner");
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//outer:macro.bzl", "outer")

outer(
    name = "foo",
    dep = "//common:vis_to_pkg",
)
"#],
    );
    // Allowed because the package delegates its privilege to the outer macro, which in turn
    // delegates its privilege to the inner macro.
    assert_visibility_permits(&mut t, "//pkg:foo", "//common:vis_to_pkg");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:715 MacroVisibilityTest.callerPermissionIsCheckedEvenIfCalleeHasItsOwnPermission
#[test]
fn caller_permission_is_checked_even_if_callee_has_its_own_permission() {
    let mut t = set_up();
    define_simple_rule(&mut t);
    define_common_package_with_simple_targets(&mut t, &["vis_to_macro", "['//macros:__pkg__']"]);
    define_wrapping_macro_with_same_dep(&mut t, "my_macro", "//rules:simple_rule.bzl%simple_rule");
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//my_macro:macro.bzl", "my_macro")

my_macro(
    name = "foo",
    dep = "//common:vis_to_macro",
)
"#],
    );
    // Even though the macro has visibility on the dep, we still fail because the caller tried to
    // pass it in and the caller has no such permission.
    assert_visibility_disallows(&mut t, "//pkg:foo", "//common:vis_to_macro");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:736 MacroVisibilityTest.noDelegationIfCallerCannotSeeDep
#[test]
fn no_delegation_if_caller_cannot_see_dep() {
    let mut t = set_up();
    define_simple_rule(&mut t);
    define_common_package_with_simple_targets(&mut t, &["not_visible", "[]"]);
    define_wrapping_macro_with_same_dep(&mut t, "my_macro", "//rules:simple_rule.bzl%simple_rule");
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//my_macro:macro.bzl", "my_macro")

my_macro(
    name = "foo",
    dep = "//common:not_visible",
)
"#],
    );
    // Passed in from caller, but caller had no permission to delegate.
    assert_visibility_disallows(&mut t, "//pkg:foo", "//common:not_visible");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:756 MacroVisibilityTest.noDelegationIfCallerDoesNotPassInTarget
#[test]
fn no_delegation_if_caller_does_not_pass_in_target() {
    let mut t = set_up();
    define_simple_rule(&mut t);
    define_common_package_with_simple_targets(
        &mut t,
        &[
            "v2P_hardcoded",
            "['//pkg:__pkg__']",
            "v2P_implicitdep",
            "['//pkg:__pkg__']",
            "v2M_hardcoded",
            "['//macros:__pkg__']",
            "v2M_implicitdep",
            "['//macros:__pkg__']",
        ],
    );
    t.scratch.file("macros/BUILD", &[]);
    t.scratch.file(
        "macros/my_macro.bzl",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

def _impl(name, visibility, _v2P_implicitdep, _v2M_implicitdep):
    simple_rule(
        name = name + "_consumes_v2P_hardcoded",
        dep = "//common:v2P_hardcoded",
    )
    simple_rule(
        name = name + "_consumes_v2P_implicitdep",
        dep = _v2P_implicitdep,
    )
    simple_rule(
        name = name + "_consumes_v2M_hardcoded",
        dep = "//common:v2M_hardcoded",
    )
    simple_rule(
        name = name + "_consumes_v2M_implicitdep",
        dep = _v2M_implicitdep,
    )

my_macro = macro(
    implementation = _impl,
    attrs = {
        "_v2P_implicitdep": attr.label(
            default="//common:v2P_implicitdep"),
        "_v2M_implicitdep": attr.label(
            default="//common:v2M_implicitdep"),
    },
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//macros:my_macro.bzl", "my_macro")

my_macro(name = "foo")
"#],
    );
    // Macro can't see it. Caller didn't pass it in, so caller's permission is not delegated to the
    // macro.
    assert_visibility_disallows(
        &mut t,
        "//pkg:foo_consumes_v2P_hardcoded",
        "//common:v2P_hardcoded",
    );
    // Having an implicit dep doesn't count as the caller passing it in.
    assert_visibility_disallows(
        &mut t,
        "//pkg:foo_consumes_v2P_implicitdep",
        "//common:v2P_implicitdep",
    );
    // Macro can see it. Caller didn't pass it in, so it's fine that the caller can't see it.
    assert_visibility_permits(
        &mut t,
        "//pkg:foo_consumes_v2M_hardcoded",
        "//common:v2M_hardcoded",
    );
    // Having an implicit dep doesn't count as the caller passing it in.
    assert_visibility_permits(
        &mut t,
        "//pkg:foo_consumes_v2M_implicitdep",
        "//common:v2M_implicitdep",
    );
    // Theoretically another behavior we could try to demonstrate might be that having a label in
    // the "visibility" attribute does not qualify as the caller passing it in. However, the only
    // non-synthetic labels that can appear in visibility are package_groups or rules that imitate
    // them by providing PackageSpecificationProvider. package_groups always have public visibility,
    // so we can't manufacture a situation demonstrating that delegation has failed unless we make
    // an alternate rule class for that purpose, which doens't seem worth it. See also
    // SymbolicMacroTest#labelVisitation which covers this case at a lower level.
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:831 MacroVisibilityTest.delegationCannotSkipOverAGap
#[test]
fn delegation_cannot_skip_over_a_gap() {
    let mut t = set_up();
    // We have a chain of macro calls A -> B -> C -> D, with a target in D consuming a dep passed in
    // by A. But the dep is not actually threaded all the way through; C hardcodes it, instead of
    // taking it as an argument from B.
    //
    // In this case, when validating the dep's visibility w.r.t. D, we don't consider A at all, even
    // though both A and D participate in passing or receiving this dep, respectively. In
    // particular, 1) we don't get the benefit of A's privileges passed on to us, and 2) if A is
    // violating the dep's visibility, we don't actually enforce that check (because macro
    // visibility violations are only discovered when actually relying on them for visibility
    // delegation).
    define_simple_rule(&mut t);
    define_common_package_with_simple_targets(
        &mut t,
        &[
            "some_dep",
            "['//A:__pkg__']",
            "irrelevant",
            "['//B:__pkg__']",
        ],
    );
    // D calls simple_rule with args unchanged.
    define_wrapping_macro_with_same_dep(&mut t, "D", "//rules:simple_rule.bzl%simple_rule");
    // C calls D with hardcoded dep = "//common:some_dep".
    define_wrapping_macro_with_hardcoded_dep(&mut t, "C", "//D:macro.bzl%D", "//common:some_dep");
    // B calls C with a different hardcoded dep = "//common:irrelevant"
    define_wrapping_macro_with_hardcoded_dep(&mut t, "B", "//C:macro.bzl%C", "//common:irrelevant");
    // A calls B with hardcoded dep = "//common:some_dep".
    define_wrapping_macro_with_hardcoded_dep(&mut t, "A", "//B:macro.bzl%B", "//common:some_dep");
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//A:macro.bzl", "A")

A(name = "foo")
"#],
    );
    // No privileges delegated through gap.
    assert_visibility_disallows(&mut t, "//pkg:foo", "//common:some_dep");
    // Let's retry it with the visibility rewritten to allow C, but not A.
    t.scratch.delete_file("common/BUILD");
    define_common_package_with_simple_targets(&mut t, &["some_dep", "['//C:__pkg__']"]);
    t.invalidate_packages();
    // to pick up the changes to common/BUILD
    t.event_collector.clear();
    // to avoid the assertion matching events emitted above
    // Now D has its own privileges, and we *don't* discover that A is illegally referring to it.
    assert_visibility_permits(&mut t, "//pkg:foo", "//common:some_dep");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:876 MacroVisibilityTest.delegationDoesNotFollowAliases
#[test]
fn delegation_does_not_follow_aliases() {
    let mut t = set_up();
    // The whole visibility system considers alias targets to have distinct permissions from the
    // underlying target they refer to. So check that these are separate entities for the purpose
    // of a caller delegating permission to a macro.
    define_simple_rule(&mut t);
    t.scratch.file(
        "common/BUILD",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

simple_rule(
    name = "vis_to_pkg",
    visibility = ["//pkg:__pkg__"],
)

alias(
    name = "aliasof_vis_to_pkg",
    actual = ":vis_to_pkg",
)
"#],
    );
    define_wrapping_macro_with_hardcoded_dep(
        &mut t,
        "my_macro",
        "//rules:simple_rule.bzl%simple_rule",
        "//common:vis_to_pkg",
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//my_macro:macro.bzl", "my_macro")

my_macro(
    name = "foo",
    dep = "//common:aliasof_vis_to_pkg",
)
"#],
    );
    // Delegation doesn't work, needed the actual but passed the alias.
    assert_visibility_disallows(&mut t, "//pkg:foo", "//common:vis_to_pkg");
    // Try it the other way around.
    t.scratch.delete_file("my_macro/BUILD");
    t.scratch.delete_file("my_macro/macro.bzl");
    define_wrapping_macro_with_hardcoded_dep(
        &mut t,
        "my_macro",
        "//rules:simple_rule.bzl%simple_rule",
        "//common:aliasof_vis_to_pkg",
    );
    t.scratch.overwrite_file(
        "pkg/BUILD",
        &[r#"load("//my_macro:macro.bzl", "my_macro")

my_macro(
    name = "foo",
    dep = "//common:vis_to_pkg",
)
"#],
    );
    t.invalidate_packages();
    // to pick up the changes to common/BUILD
    t.event_collector.clear();
    // to avoid the assertion matching events emitted above
    // Delegation doesn't work, needed the alias but passed the actual.
    assert_visibility_disallows_with_alias_flag(
        &mut t,
        "//pkg:foo",
        "alias '//common:aliasof_vis_to_pkg' referring to target '//common:vis_to_pkg'",
        /* dependency_is_alias= */ true,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:938 MacroVisibilityTest.packageDefaultVisibilityDoesNotPropagateToInsideMacro
#[test]
fn package_default_visibility_does_not_propagate_to_inside_macro() {
    let mut t = set_up();
    define_simple_rule(&mut t);
    define_wrapping_macro_with_same_dep(&mut t, "my_macro", "//rules:simple_rule.bzl%simple_rule");
    define_wrapping_macro_with_same_dep(&mut t, "inner", "//rules:simple_rule.bzl%simple_rule");
    define_wrapping_macro_with_same_dep(&mut t, "outer", "//inner:macro.bzl%inner");
    t.scratch.file(
        "lib/BUILD",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")
load("//my_macro:macro.bzl", "my_macro")
load("//outer:macro.bzl", "outer")

package(default_visibility=["//pkg:__pkg__"])

simple_rule(name = "foo")

my_macro(name = "bar")

outer(name = "baz")
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

simple_rule(
    name = "consumes_foo",
    dep = "//lib:foo",
)

simple_rule(
    name = "consumes_bar",
    dep = "//lib:bar",
)

simple_rule(
    name = "consumes_baz",
    dep = "//lib:baz",
)
"#],
    );
    // Not in a macro, default_visibility applies.
    assert_visibility_permits(&mut t, "//pkg:consumes_foo", "//lib:foo");
    // In a macro, default_visibility does not propagate.
    assert_visibility_disallows(&mut t, "//pkg:consumes_bar", "//lib:bar");
    // In more than one macro, default_visibility still does not propagate.
    assert_visibility_disallows(&mut t, "//pkg:consumes_baz", "//lib:baz");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/MacroVisibilityTest.java:988 MacroVisibilityTest.finalizerTargetsCanSeeTargetsVisibleToBuildFileOrFinalizerMacroClassDefinition
#[test]
fn finalizer_targets_can_see_targets_visible_to_build_file_or_finalizer_macro_class_definition() {
    let mut t = set_up();
    define_simple_rule(&mut t);
    // A finalizer which instantiates a simple_rule per each existing rule target in the current
    // package.
    t.scratch.file(
        "finalizer/finalizer.bzl",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

def _impl(name, visibility):
    for r in native.existing_rules():
        simple_rule(
            name = name + "_" + r,
            dep = r,
        )
finalizer = macro(implementation = _impl, finalizer = True)
"#],
    );
    // A non-finalizer macro defined in the same package as the finalizer, which instantiates a
    // simple_rule.
    define_wrapping_macro(
        &mut t,
        "finalizer",
        "finalizer_pkg_macro",
        "//rules:simple_rule.bzl%simple_rule",
        "#",
    );
    t.scratch.file("other/BUILD", &[]);
    // A non-finalizer macro defined in a different package, which instantiates 3 simple_rule
    // targets: a public one (visibility = visibility), an internal one (macro-private visibility),
    // and one explicitly marked visible to the finalizer definition package.
    t.scratch.file(
        "other/macro.bzl",
        &[r#"load("//rules:simple_rule.bzl", "simple_rule")

def _impl(name, visibility):
    simple_rule(
        name = name + "_public",
        visibility = visibility,
    )
    simple_rule(
        name = name + "_visible_to_finalizer_pkg",
        visibility = ["//finalizer:__pkg__"],
    )
    simple_rule(
        name = name + "_internal",
    )

other_macro = macro(implementation = _impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//finalizer:finalizer.bzl", "finalizer")
load("//finalizer:macro.bzl", "finalizer_pkg_macro")
load("//other:macro.bzl", "other_macro")
load("//rules:simple_rule.bzl", "simple_rule")

simple_rule(name = "build_file_target")
finalizer_pkg_macro(name = "finalizer_pkg_macro_target")
other_macro(name = "other_macro_target")

finalizer(name = "f")
"#],
    );
    assert_visibility_permits(
        &mut t,
        "//pkg:f_build_file_target",
        "//pkg:build_file_target",
    );
    assert_visibility_permits(
        &mut t,
        "//pkg:f_finalizer_pkg_macro_target",
        "//pkg:finalizer_pkg_macro_target",
    );
    assert_visibility_permits(
        &mut t,
        "//pkg:f_other_macro_target_public",
        "//pkg:other_macro_target_public",
    );
    assert_visibility_permits(
        &mut t,
        "//pkg:f_other_macro_target_visible_to_finalizer_pkg",
        "//pkg:other_macro_target_visible_to_finalizer_pkg",
    );
    assert_visibility_disallows(
        &mut t,
        "//pkg:f_other_macro_target_internal",
        "//pkg:other_macro_target_internal",
    );
}
