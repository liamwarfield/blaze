//! Port of `src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java` (a
//! `BuildViewTestCase`): the execution of symbolic macro implementations.
//!
//! PORT: Java's `@TestParameters` methods (run once per parameter set by
//! `TestParameterInjector`) are one Rust test each that loops over the same parameter sets in
//! the same order, with a fresh test case per set as the injector gives.

use std::sync::Arc;

use blaze_analysis::info::downcast_info;
use blaze_analysis::test::analysis_failure_info::AnalysisFailureInfo;
use blaze_cmdline::{Label, PackageIdentifier};
use blaze_packages::macros::MacroInstance;
use blaze_packages::package::Package;
use blaze_packages::rule_class::{RuleClass, RuleClassType};
use blaze_packages::starlark_defs::builtin_providers::ANALYSIS_FAILURE_INFO;
use blaze_packages::target::RuleOrMacroInstance;
use blaze_packages::types::{AttrValue, Type};
use blaze_sky_loading::package_manager::NoSuchPackageOrInterrupted;
use blaze_starlark::Location;
use blaze_starlark::error::StackEntry;

use crate::testing::BuildViewTestCase;

/// Returns a package by the given name (no leading "//"), or None upon `NoSuchPackageException`.
///
/// PORT: Java's fail-fast handler throws while the package loads; here the recorded error is
/// raised right after `getPackage` returns (`check_fail_fast`), before the result is looked at.
// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:59 SymbolicMacroTest.getPackage
fn get_package(t: &mut BuildViewTestCase, pkg_name: &str) -> Option<Arc<Package>> {
    let reporter = t.event_handler();
    let result = t.skyframe_executor().get_package_manager().get_package(
        reporter,
        &PackageIdentifier::create_in_main_repo_str(pkg_name),
    );
    t.check_fail_fast();
    match result {
        Ok(pkg) => Some(pkg),
        Err(NoSuchPackageOrInterrupted::NoSuchPackage(_unused)) => None,
        Err(NoSuchPackageOrInterrupted::Interrupted) => panic!("InterruptedException"),
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:67 SymbolicMacroTest.assertPackageNotInError
fn assert_package_not_in_error(pkg: Option<Arc<Package>>) -> Arc<Package> {
    let pkg = pkg.expect("expected a package, got null");
    assert!(
        !pkg.contains_errors(),
        "package {} contains errors",
        pkg.get_name()
    );
    pkg
}

/// Retrieves the macro with the given id, which must exist in the package.
// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:73 SymbolicMacroTest.getMacroById
fn get_macro_by_id<'p>(pkg: &'p Package, id: &str) -> &'p Arc<MacroInstance> {
    pkg.get_macros_by_id()
        .get(id)
        .unwrap_or_else(|| panic!("no macro with id {id}"))
}

/// Maps a list of labels to a more convenient list of strings.
// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:80 SymbolicMacroTest.asStringList
fn as_string_list(label_list: &[Label]) -> Vec<String> {
    label_list.iter().map(Label::get_canonical_form).collect()
}

/// Retrieves the visibility labels of the target with the given name, which must exist in the
/// package.
// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:88 SymbolicMacroTest.getTargetVisibility
fn get_target_visibility(pkg: &Package, name: &str) -> Vec<String> {
    let target = pkg
        .get_target(name)
        .unwrap_or_else(|e| panic!("NoSuchTargetException: {e:?}"));
    as_string_list(&target.get_actual_visibility().get_declared_labels())
}

/// Retrieves the visibility labels of the macro with the given id, which must exist in the
/// package.
// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:99 SymbolicMacroTest.getMacroVisibility
fn get_macro_visibility(pkg: &Package, id: &str) -> Vec<String> {
    as_string_list(&get_macro_by_id(pkg, id).get_actual_visibility())
}

/// Truth `assertThat(actual).containsExactly(expected...)` (any order, multiplicity counts).
fn assert_contains_exactly(actual: Vec<String>, expected: &[&str]) {
    let mut a: Vec<&str> = actual.iter().map(String::as_str).collect();
    let mut e: Vec<&str> = expected.to_vec();
    a.sort_unstable();
    e.sort_unstable();
    assert_eq!(
        a, e,
        "containsExactly: actual {actual:?}, expected {expected:?}"
    );
}

/// Convenience method for asserting that a package evaluates in error and produces an event
/// containing the given substring.
// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:111 SymbolicMacroTest.assertGetPackageFailsWithEvent
fn assert_get_package_fails_with_event(t: &mut BuildViewTestCase, pkg_name: &str, msg: &str) {
    t.remove_fail_fast_handler();
    let pkg = get_package(t, pkg_name).expect("expected a package, got null");
    assert!(
        pkg.contains_errors(),
        "package {pkg_name} does not contain errors"
    );
    t.assert_contains_event(msg);
}

/// `assertThrows(AssertionError.class, f)`: the fail-fast handler's panic message.
fn assert_throws_assertion_error(f: impl FnOnce()) -> String {
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .expect_err("expected an AssertionError");
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

/// Convenience method for asserting that a package evaluates without error, but that the given
/// target cannot be configured due to violating macro naming rules.
// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:123 SymbolicMacroTest.assertPackageLoadsButGetConfiguredTargetFailsMacroNamingCheck
fn assert_package_loads_but_get_configured_target_fails_macro_naming_check(
    t: &mut BuildViewTestCase,
    pkg_name: &str,
    macro_name: &str,
    target_name: &str,
) {
    let pkg = get_package(t, pkg_name);
    let pkg = assert_package_not_in_error(pkg);
    assert!(pkg.get_targets().contains_key(target_name), "{target_name}");

    let label_string = format!("//{pkg_name}:{target_name}");
    let error = assert_throws_assertion_error(|| {
        t.get_configured_target(&label_string);
    });
    let expected = format!(
        "Target {label_string} declared in symbolic macro '{macro_name}' violates macro naming \
         rules"
    );
    assert!(
        error.contains(&expected),
        "expected message to contain {expected:?}; message: {error:?}"
    );
}

/// Writes source files for package with a given name such that there is a macro by the given
/// name declaring a target by the given name.
// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:249 SymbolicMacroTest.setupForMacroWithSingleTarget
fn setup_for_macro_with_single_target(
    t: &mut BuildViewTestCase,
    pkg_name: &str,
    macro_name: &str,
    target_name: &str,
) {
    t.scratch.file(
        &format!("{pkg_name}/foo.bzl"),
        &[&format!(
            "def _impl(name, visibility):\n    native.filegroup(name=\"{target_name}\")\nmy_macro = \
             macro(implementation=_impl)\n"
        )],
    );
    t.scratch.file(
        &format!("{pkg_name}/BUILD"),
        &[&format!(
            "load(\":foo.bzl\", \"my_macro\")\nmy_macro(name=\"{macro_name}\")\n"
        )],
    );
}

/// Implementation of a test that ensures a given API cannot be called from inside a symbolic
/// macro. (Java's two-argument overload passes "used".)
// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:731 SymbolicMacroTest.doCannotCallApiTest
fn do_cannot_call_api_test(
    t: &mut BuildViewTestCase,
    api_name: &str,
    usage_line: &str,
    error_message_participle: &str,
) {
    t.scratch.file(
        "pkg/foo.bzl",
        &[&format!(
            "def _impl(name, visibility):\n    {usage_line}\nmy_macro = macro(implementation=_impl)\n"
        )],
    );
    t.scratch.file(
        "pkg/BUILD",
        &["load(\":foo.bzl\", \"my_macro\")\nmy_macro(name=\"abc\")\n"],
    );

    assert_get_package_fails_with_event(
        t,
        "pkg",
        // The error also has one of the following suffixes:
        //   - " or a legacy macro"
        //   - ", a rule finalizer, a legacy macro, or a WORKSPACE file"
        &format!("{api_name} can only be {error_message_participle} while evaluating a BUILD file"),
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:2346 SymbolicMacroTest.assertMacroHasAttributes
fn assert_macro_has_attributes(r#macro: &MacroInstance, attribute_names: &[&str]) {
    for attribute_name in attribute_names {
        assert!(
            r#macro
                .get_macro_class()
                .get_attribute_provider()
                .get_attribute_by_name_maybe(attribute_name)
                .is_some(),
            "macro {} lacks attribute {attribute_name}",
            r#macro.get_id()
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:2355 SymbolicMacroTest.assertMacroDoesNotHaveAttributes
fn assert_macro_does_not_have_attributes(r#macro: &MacroInstance, attribute_names: &[&str]) {
    for attribute_name in attribute_names {
        assert!(
            r#macro
                .get_macro_class()
                .get_attribute_provider()
                .get_attribute_by_name_maybe(attribute_name)
                .is_none(),
            "macro {} has attribute {attribute_name}",
            r#macro.get_id()
        );
    }
}

/// `Location.fromFileLineColumn(file, line, column)`.
// Java: net/starlark/java/syntax/Location.java Location.fromFileLineColumn
fn location_from_file_line_column(file: &str, line: usize, column: usize) -> Location {
    Location {
        file: file.to_owned(),
        line,
        column,
    }
}

/// `StarlarkThread.callStackEntry(name, location)`: an entry without a source line.
// Java: net/starlark/java/eval/StarlarkThread.java StarlarkThread.callStackEntry
fn call_stack_entry(name: &str, location: Location) -> StackEntry {
    StackEntry {
        name: name.to_owned(),
        location: Some(location),
        source_line: None,
    }
}

/// `StarlarkThread.TOP_LEVEL`.
const TOP_LEVEL: &str = blaze_packages::package::call_stack::TOP_LEVEL;

/// `rule.getAttr(name, Type.STRING)`.
fn string_attr(rule: &dyn RuleOrMacroInstance, name: &str) -> Option<String> {
    match rule.get_attr(name) {
        Some(AttrValue::String(s)) => Some(s),
        None => None,
        Some(other) => panic!("ClassCastException: {name} is {other:?}"),
    }
}

/// `getBuiltinRuleClasses(includeMacroWrappedRules)`: the sorted list of all rule classes
/// available in builtins, following the logic of `bazel info build-language`.
///
/// PORT: `RuleClassUtils.getBuiltinRuleClasses` is ported in
/// `blaze_runtime::commands::info::build_language`, a crate that depends on this one.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:729 BuildViewTestCase.getBuiltinRuleClasses
fn get_builtin_rule_classes(
    _t: &mut BuildViewTestCase,
    _include_macro_wrapped_rules: bool,
) -> Vec<Arc<RuleClass>> {
    blaze_util::unported!("BuildViewTestCase.getBuiltinRuleClasses")
}

/// Truth `containsMatch("computation took 1\\d{3} steps, but --max_computation_steps=100")`.
///
/// PORT: blaze_sky_top has no regex dependency; this matches exactly that one pattern.
fn contains_computation_steps_match(message: &str) -> bool {
    let prefix = "computation took 1";
    let suffix = " steps, but --max_computation_steps=100";
    message.match_indices(prefix).any(|(i, _)| {
        let rest = &message[i + prefix.len()..];
        rest.len() >= 3
            && rest.as_bytes()[..3].iter().all(u8::is_ascii_digit)
            && rest[3..].starts_with(suffix)
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:141 SymbolicMacroTest.macroCanBeDefinedUsingFactory
#[test]
fn macro_can_be_defined_using_factory() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility):
    pass

def macro_factory():
    return macro(implementation=_impl)

my_macro = macro_factory()
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name = "abc")
"#],
    );
    assert_package_not_in_error(get_package(&mut t, "pkg"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:165 SymbolicMacroTest.macroCannotBeDefinedInBuildFileThread
#[test]
fn macro_cannot_be_defined_in_build_file_thread() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility):
    pass

def macro_factory():
    return macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "macro_factory")
my_macro = macro_factory()
"#],
    );
    assert_get_package_fails_with_event(
        &mut t,
        "pkg",
        "macro() can only be used during .bzl initialization",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:186 SymbolicMacroTest.implementationIsInvokedWithNameParam
#[test]
fn implementation_is_invoked_with_name_param() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility):
    print("my_macro called with name = %s" % name)
my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    assert_package_not_in_error(pkg);
    t.assert_contains_event("called with name = abc");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:207 SymbolicMacroTest.implementationFailsDueToBadSignature
#[test]
fn implementation_fails_due_to_bad_signature() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl():
    pass
my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
"#],
    );
    assert_get_package_fails_with_event(
        &mut t,
        "pkg",
        "_impl() got unexpected keyword arguments: name, visibility",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:227 SymbolicMacroTest.implementationMustNotReturnAValue
#[test]
fn implementation_must_not_return_avalue() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility):
    return True
my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
"#],
    );
    assert_get_package_fails_with_event(
        &mut t,
        "pkg",
        "macro 'abc' may not return a non-None value (got True)",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:271 SymbolicMacroTest.macroTargetName_canBeNamePlusSeparatorPlusSomething
#[test]
fn macro_target_name_can_be_name_plus_separator_plus_something() {
    // @TestParameters({"{separator: '_'}", "{separator: '-'}", "{separator: '.'}"})
    for separator in ["_", "-", "."] {
        let mut t = BuildViewTestCase::new();
        let target_name = format!("abc{separator}lib");
        setup_for_macro_with_single_target(&mut t, "pkg", "abc", &target_name);

        let pkg = get_package(&mut t, "pkg");
        let pkg = assert_package_not_in_error(pkg);
        assert!(pkg.get_targets().contains_key(&target_name));
        assert!(
            t.get_configured_target(&format!("//pkg:{target_name}"))
                .is_some()
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:284 SymbolicMacroTest.macroTargetName_canBeJustNameForMainTarget
#[test]
fn macro_target_name_can_be_just_name_for_main_target() {
    let mut t = BuildViewTestCase::new();
    setup_for_macro_with_single_target(&mut t, "pkg", "abc", "abc");
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    assert!(pkg.get_targets().contains_key("abc"));
    assert!(t.get_configured_target("//pkg:abc").is_some());
    assert!(pkg.get_macros_by_id().contains_key("abc:1"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:295 SymbolicMacroTest.macroTargetName_cannotBeNonSuffixOfName
#[test]
fn macro_target_name_cannot_be_non_suffix_of_name() {
    let mut t = BuildViewTestCase::new();
    setup_for_macro_with_single_target(&mut t, "pkg", "abc", "xyz");
    assert_package_loads_but_get_configured_target_fails_macro_naming_check(
        &mut t, "pkg", "abc", "xyz",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:302 SymbolicMacroTest.macroTargetName_cannotBeLibPrefixOfName
#[test]
fn macro_target_name_cannot_be_lib_prefix_of_name() {
    let mut t = BuildViewTestCase::new();
    setup_for_macro_with_single_target(&mut t, "pkg", "abc", "libabc.so");
    assert_package_loads_but_get_configured_target_fails_macro_naming_check(
        &mut t,
        "pkg",
        "abc",
        "libabc.so",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:309 SymbolicMacroTest.macroTargetName_cannotBeInvalidSeparatorPlusSomething
#[test]
fn macro_target_name_cannot_be_invalid_separator_plus_something() {
    // @TestParameters({"{separator: ''}", "{separator: '@'}"})
    for separator in ["", "@"] {
        let mut t = BuildViewTestCase::new();
        let target_name = format!("abc{separator}xyz");
        setup_for_macro_with_single_target(&mut t, "pkg", "abc", &target_name);

        assert_package_loads_but_get_configured_target_fails_macro_naming_check(
            &mut t,
            "pkg",
            "abc",
            &target_name,
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:319 SymbolicMacroTest.macroTargetName_cannotBeNamePlusSeparatorPlusNothing
#[test]
fn macro_target_name_cannot_be_name_plus_separator_plus_nothing() {
    // @TestParameters({"{separator: '_'}", "{separator: '-'}", "{separator: '.'}"})
    for separator in ["_", "-", "."] {
        let mut t = BuildViewTestCase::new();
        let target_name = format!("abc{separator}");
        setup_for_macro_with_single_target(&mut t, "pkg", "abc", &target_name);

        assert_package_loads_but_get_configured_target_fails_macro_naming_check(
            &mut t,
            "pkg",
            "abc",
            &target_name,
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:329 SymbolicMacroTest.illegallyNamedExportsFilesDoNotBreakPackageLoadingButCannotBeConfigured
#[test]
fn illegally_named_exports_files_do_not_break_package_loading_but_cannot_be_configured() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility):
    # valid names
    native.exports_files(srcs=["abc_txt"])
    native.exports_files(srcs=["abc-txt"])
    native.exports_files(srcs=["abc.txt"])
    # allowed during package loading, but cannot be configured
    native.exports_files(srcs=["xyz.txt"])
my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
"#],
    );
    assert_package_loads_but_get_configured_target_fails_macro_naming_check(
        &mut t, "pkg", "abc", "xyz.txt",
    );
    assert!(t.get_configured_target("//pkg:abc_txt").is_some());
    assert!(t.get_configured_target("//pkg:abc-txt").is_some());
    assert!(t.get_configured_target("//pkg:abc.txt").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:357 SymbolicMacroTest.illegallyNamedOutputsDoNotBreakPackageLoadingButCannotBeConfigured
#[test]
fn illegally_named_outputs_do_not_break_package_loading_but_cannot_be_configured() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _my_rule_impl(ctx):
    ctx.actions.write(ctx.outputs.out1, "")
    ctx.actions.write(ctx.outputs.out2, "")
    ctx.actions.write(ctx.outputs.out3, "")
    ctx.actions.write(ctx.outputs.out4, "")
    return []
my_rule = rule(
    implementation = _my_rule_impl,
    outputs = {
      # valid names
      "out1": "%{name}_out1",
      "out2": "%{name}-out2",
      "out3": "%{name}.out3",
      # allowed during package loading, but cannot be configured
      "out4": "lib%{name}.so",
    },
)
def _my_macro_impl(name, visibility):
    my_rule(name=name)
my_macro = macro(implementation=_my_macro_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
"#],
    );
    assert_package_loads_but_get_configured_target_fails_macro_naming_check(
        &mut t,
        "pkg",
        "abc",
        "libabc.so",
    );
    assert!(t.get_configured_target("//pkg:abc").is_some());
    assert!(t.get_configured_target("//pkg:abc_out1").is_some());
    assert!(t.get_configured_target("//pkg:abc-out2").is_some());
    assert!(t.get_configured_target("//pkg:abc.out3").is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:398 SymbolicMacroTest.illegallyNamedTargetsProvideAnalysisFailureInfo
#[test]
fn illegally_named_targets_provide_analysis_failure_info() {
    let mut t = BuildViewTestCase::new();
    t.use_configuration(&["--allow_analysis_failures=true"]);
    setup_for_macro_with_single_target(&mut t, "pkg", "abc", "libabc.so");
    let pkg = get_package(&mut t, "pkg");
    assert_package_not_in_error(pkg);

    let target = t
        .get_configured_target("//pkg:libabc.so")
        .expect("//pkg:libabc.so");
    let info = target
        .get(&ANALYSIS_FAILURE_INFO.key())
        .expect("AnalysisFailureInfo");
    let info = downcast_info::<AnalysisFailureInfo>(&info).expect("ClassCastException");
    // PORT: Java reads `getCauses().getSet(AnalysisFailure.class)`, the depset view of the same
    // nested set.
    let failure = info.get_causes_nested_set().to_list()[0].clone();
    assert!(
        failure.get_message().contains(
            "Target //pkg:libabc.so declared in symbolic macro 'abc' violates macro naming rules \
             and cannot be built."
        ),
        "{}",
        failure.get_message()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:415 SymbolicMacroTest.targetOutsideMacroMayInvadeMacroNamespace
#[test]
fn target_outside_macro_may_invade_macro_namespace() {
    let mut t = BuildViewTestCase::new();
    // Targets outside a macro may have names that would be valid for targets inside the macro.
    // This is not an error so long as no actual target inside the macro clashes on that name.
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility):
    native.filegroup(name = name + "_inside_macro")
my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
filegroup(name = "abc_outside_macro")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    for name in ["abc_inside_macro", "abc_outside_macro"] {
        assert!(pkg.get_targets().contains_key(name), "{name}");
    }
    assert!(pkg.get_macros_by_id().contains_key("abc:1"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:441 SymbolicMacroTest.targetOutsideMacroMayNotClashWithTargetInsideMacro
#[test]
fn target_outside_macro_may_not_clash_with_target_inside_macro() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility):
    native.filegroup(name = name + "_target")
my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
filegroup(name = "abc_target")
"#],
    );
    assert_get_package_fails_with_event(
        &mut t,
        "pkg",
        "filegroup rule 'abc_target' conflicts with existing filegroup rule",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:462 SymbolicMacroTest.macroCanReferToInputFile
#[test]
fn macro_can_refer_to_input_file() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility):
    native.filegroup(
        name = name,
        srcs = [
            "explicit_input.cc",
            # This usage does not cause implicit_input.cc to be created since we're inside
            # a symbolic macro. We force the input's creation by referring to it from bar
            # in the BUILD file.
            "implicit_input.cc",
        ],
    )
my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
exports_files(["explicit_input.cc"])
filegroup(name = "bar", srcs = ["implicit_input.cc"])
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    assert!(pkg.get_targets().contains_key("abc"));
    assert!(pkg.get_targets().contains_key("implicit_input.cc"));
    assert!(pkg.get_targets().contains_key("explicit_input.cc"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:496 SymbolicMacroTest.macroCannotForceCreationOfImplicitInputFileOnItsOwn
#[test]
fn macro_cannot_force_creation_of_implicit_input_file_on_its_own() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _sub_impl(name, visibility):
    native.filegroup(
        name = name + "_target",
        srcs = ["implicit_input.cc"],
    )

my_submacro = macro(implementation=_sub_impl)

def _impl(name, visibility):
    native.filegroup(
        name = name + "_target",
        srcs = ["implicit_input.cc"],
    )
    my_submacro(name = name + "_submacro")
my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    // Confirm that implicit_input.cc is not a target of the package, despite being used inside a
    // symbolic macro (and not by anything at the top level) for both a target and a submacro.
    //
    // It'd be an execution time error to attempt to build the declared rule targets, but the
    // package still loads just fine.
    let pkg = assert_package_not_in_error(pkg);
    assert!(pkg.get_targets().contains_key("abc_target"));
    assert!(pkg.get_targets().contains_key("abc_submacro_target"));
    assert!(!pkg.get_targets().contains_key("implicit_input.cc"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:536 SymbolicMacroTest.macroCanDeclareSubmacros
#[test]
fn macro_can_declare_submacros() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _inner_impl(name, visibility):
    native.filegroup(name = name + "_lib")
inner_macro = macro(implementation=_inner_impl)
def _impl(name, visibility):
    inner_macro(name = name + "_inner")
my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    assert!(pkg.get_targets().contains_key("abc_inner_lib"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:560 SymbolicMacroTest.submacroNameMustFollowPrefixNamingConvention
#[test]
fn submacro_name_must_follow_prefix_naming_convention() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file("pkg/BUILD", &[]);
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _inner_impl(name, visibility):
    pass
inner_macro = macro(implementation=_inner_impl)
def _impl(name, visibility, sep):
    inner_macro(name = name + sep + "inner")
my_macro = macro(implementation=_impl, attrs={"sep": attr.string(configurable=False)})
"#],
    );
    t.scratch.file(
        "good/BUILD",
        &[r#"load("//pkg:foo.bzl", "my_macro")
my_macro(name="abc", sep = "_")  # ok
my_macro(name="def", sep = "-")  # ok
my_macro(name="ghi", sep = ".")  # ok
"#],
    );
    t.scratch.file(
        "bad/BUILD",
        &[r#"load("//pkg:foo.bzl", "my_macro")
my_macro(name="jkl", sep = "$")  # bad
"#],
    );
    let good = get_package(&mut t, "good");
    assert_package_not_in_error(good);
    assert_get_package_fails_with_event(
        &mut t,
        "bad",
        "macro 'jkl' cannot declare submacro named 'jkl$inner'",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:593 SymbolicMacroTest.submacroMayHaveSameNameAsAncestorMacros
#[test]
fn submacro_may_have_same_name_as_ancestor_macros() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _inner_impl(name, visibility):
    native.filegroup(name = name)
inner_macro = macro(implementation=_inner_impl)

def _middle_impl(name, visibility):
    inner_macro(name = name)
middle_macro = macro(implementation=_middle_impl)

def _outer_impl(name, visibility):
    middle_macro(name = name)
outer_macro = macro(implementation = _outer_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "outer_macro")
outer_macro(name="abc")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    assert!(pkg.get_targets().contains_key("abc"));
    assert!(pkg.get_macros_by_id().contains_key("abc:1"));
    assert!(pkg.get_macros_by_id().contains_key("abc:2"));
    assert!(pkg.get_macros_by_id().contains_key("abc:3"));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:625 SymbolicMacroTest.cannotHaveTwoMainTargets
#[test]
fn cannot_have_two_main_targets() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility):
    native.filegroup(name = name)
    native.filegroup(name = name)
my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
"#],
    );
    assert_get_package_fails_with_event(
        &mut t,
        "pkg",
        "filegroup rule 'abc' conflicts with existing filegroup rule",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:646 SymbolicMacroTest.cannotHaveTwoMainSubmacros
#[test]
fn cannot_have_two_main_submacros() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _inner_impl(name, visibility):
    pass
inner_macro = macro(implementation=_inner_impl)

def _impl(name, visibility):
    inner_macro(name = name)
    inner_macro(name = name)
my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
"#],
    );
    assert_get_package_fails_with_event(
        &mut t,
        "pkg",
        "macro 'abc' conflicts with an existing macro (and was not created by it)",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:671 SymbolicMacroTest.cannotHaveBothMainTargetAndMainSubmacro_submacroDeclaredFirst
#[test]
fn cannot_have_both_main_target_and_main_submacro_submacro_declared_first() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _inner_impl(name, visibility):
    # Don't define a main target; we don't want to trigger a name conflict between this and
    # the outer target.
    pass
inner_macro = macro(implementation=_inner_impl)

def _impl(name, visibility):
    inner_macro(name = name)
    native.filegroup(name = name)
my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
"#],
    );
    assert_get_package_fails_with_event(
        &mut t,
        "pkg",
        "target 'abc' conflicts with an existing macro (and was not created by it)",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:698 SymbolicMacroTest.cannotHaveBothMainTargetAndMainSubmacro_targetDeclaredFirst
#[test]
fn cannot_have_both_main_target_and_main_submacro_target_declared_first() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _inner_impl(name, visibility):
    # Don't define a main target; we don't want to trigger a name conflict between this and
    # the outer target.
    pass
inner_macro = macro(implementation=_inner_impl)

def _impl(name, visibility):
    native.filegroup(name = name)
    inner_macro(name = name)
my_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
"#],
    );
    assert_get_package_fails_with_event(
        &mut t,
        "pkg",
        "macro 'abc' conflicts with an existing target",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:759 SymbolicMacroTest.macroCannotCallPackage
#[test]
fn macro_cannot_call_package() {
    let mut t = BuildViewTestCase::new();
    do_cannot_call_api_test(
        &mut t,
        "package()",
        "native.package(default_visibility = ['//visibility:public'])",
        "used",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:765 SymbolicMacroTest.macroCannotCallGlob
#[test]
fn macro_cannot_call_glob() {
    let mut t = BuildViewTestCase::new();
    do_cannot_call_api_test(&mut t, "glob()", "native.glob(['foo*'])", "used");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:770 SymbolicMacroTest.macroCannotCallSubpackages
#[test]
fn macro_cannot_call_subpackages() {
    let mut t = BuildViewTestCase::new();
    do_cannot_call_api_test(
        &mut t,
        "subpackages()",
        "native.subpackages(include = ['*'])",
        "used",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:775 SymbolicMacroTest.macroCannotCallExistingRule
#[test]
fn macro_cannot_call_existing_rule() {
    let mut t = BuildViewTestCase::new();
    do_cannot_call_api_test(
        &mut t,
        "existing_rule()",
        "native.existing_rule('foo')",
        "used",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:780 SymbolicMacroTest.macroCannotCallExistingRules
#[test]
fn macro_cannot_call_existing_rules() {
    let mut t = BuildViewTestCase::new();
    do_cannot_call_api_test(
        &mut t,
        "existing_rules()",
        "native.existing_rules()",
        "used",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:785 SymbolicMacroTest.macroCannotCallEnvironmentRuleFunction
#[test]
fn macro_cannot_call_environment_rule_function() {
    let mut t = BuildViewTestCase::new();
    do_cannot_call_api_test(
        &mut t,
        "environment rule",
        "native.environment(name = 'foo')",
        "instantiated",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:802 SymbolicMacroTest.existingRules_canSeeTargetsCreatedByOrdinaryMacros
#[test]
fn existing_rules_can_see_targets_created_by_ordinary_macros() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility):
    native.filegroup(name = name + "_lib")
my_macro = macro(implementation=_impl)
def query():
    print("existing_rules() keys: %s" % native.existing_rules().keys())
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro", "query")
filegroup(name = "outer_target")
my_macro(name="abc")
query()
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    assert_package_not_in_error(pkg);
    t.assert_contains_event(r#"existing_rules() keys: ["outer_target", "abc_lib"]"#);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:827 SymbolicMacroTest.existingRules_cannotSeeTargetsCreatedByFinalizers
#[test]
fn existing_rules_cannot_see_targets_created_by_finalizers() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility):
    native.filegroup(name = name + "_lib")
my_macro = macro(implementation=_impl, finalizer=True)
def query():
    print("existing_rules() keys: %s" % native.existing_rules().keys())
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro", "query")
filegroup(name = "outer_target")
my_macro(name="abc")
query()
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    assert_package_not_in_error(pkg);
    t.assert_contains_event(r#"existing_rules() keys: ["outer_target"]"#);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:852 SymbolicMacroTest.hardcodedDefaultAttrValue_isUsedWhenNotOverriddenAndAttrHasNoUserSpecifiedDefault
#[test]
fn hardcoded_default_attr_value_is_used_when_not_overridden_and_attr_has_no_user_specified_default()
{
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[
            r#"def _impl(name, visibility, dep_nonconfigurable, dep_configurable, xyz_configurable):
    print("dep_nonconfigurable is %s" % dep_nonconfigurable)
    print("dep_configurable is %s" % dep_configurable)
    print("xyz_configurable is %s" % xyz_configurable)
my_macro = macro(
    implementation = _impl,
    attrs = {
      # Test label type, since LabelType#getDefaultValue returns null.
      "dep_nonconfigurable": attr.label(configurable=False),
      # Try it again, this time configurable. Select()-promotion doesn't apply to None.
      "dep_configurable": attr.label(),
      # Now do it for a value besides None. Select()-promotion applies.
      "xyz_configurable": attr.string(),
    },
)
"#,
        ],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    assert_package_not_in_error(pkg);
    t.assert_contains_event("dep_nonconfigurable is None");
    t.assert_contains_event("dep_configurable is None");
    t.assert_contains_event(r#"xyz_configurable is select({"//conditions:default": ""})"#);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:889 SymbolicMacroTest.defaultAttrValue_isUsedWhenNotOverridden
#[test]
fn default_attr_value_is_used_when_not_overridden() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility, xyz):
    print("xyz is %s" % xyz)
my_macro = macro(
    implementation = _impl,
    attrs = {
      "xyz": attr.string(default="DEFAULT", configurable=False)
    },
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    assert_package_not_in_error(pkg);
    t.assert_contains_event("xyz is DEFAULT");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:915 SymbolicMacroTest.defaultAttrValue_canBeOverridden
#[test]
fn default_attr_value_can_be_overridden() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility, xyz):
    print("xyz is %s" % xyz)
my_macro = macro(
    implementation = _impl,
    attrs = {
      "xyz": attr.string(default="DEFAULT", configurable=False)
    },
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(
    name = "abc",
    xyz = "OVERRIDDEN",
)
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    assert_package_not_in_error(pkg);
    t.assert_contains_event("xyz is OVERRIDDEN");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:944 SymbolicMacroTest.defaultAttrValue_isUsed_whenAttrIsImplicit
#[test]
fn default_attr_value_is_used_when_attr_is_implicit() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility, _xyz):
    print("xyz is %s" % _xyz)
my_macro = macro(
    implementation = _impl,
    attrs = {
      "_xyz": attr.string(default="IMPLICIT", configurable=False)
    },
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    assert_package_not_in_error(pkg);
    t.assert_contains_event("xyz is IMPLICIT");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:970 SymbolicMacroTest.defaultAttrValue_wrappingMacroTakesPrecedenceOverWrappedRule
#[test]
fn default_attr_value_wrapping_macro_takes_precedence_over_wrapped_rule() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _rule_impl(ctx):
    pass

my_rule = rule(
    implementation = _rule_impl,
    attrs = {"dep": attr.label(default="//common:rule_default")},
)

def _macro_impl(name, visibility, dep):
    my_rule(name = name, dep = dep)

my_macro = macro(
    implementation = _macro_impl,
    attrs = {"dep": attr.label(default="//common:macro_default")},
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name="abc")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    let rule = pkg.get_rule("abc");
    let rule = rule.expect("rule abc");
    assert_eq!(
        rule.get_attr("dep"),
        Some(AttrValue::Label(Label::parse_canonical_unchecked(
            "//common:macro_default"
        )))
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1006 SymbolicMacroTest.noneAttrValue_doesNotOverrideDefault
#[test]
fn none_attr_value_does_not_override_default() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility, xyz):
    print("xyz is %s" % xyz)
my_macro = macro(
    implementation = _impl,
    attrs = {
      "xyz": attr.string(default="DEFAULT", configurable=False)
    },
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(
    name = "abc",
    xyz = None,
)
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    assert_package_not_in_error(pkg);
    t.assert_contains_event("xyz is DEFAULT");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1035 SymbolicMacroTest.noneAttrValue_doesNotSatisfyMandatoryRequirement
#[test]
fn none_attr_value_does_not_satisfy_mandatory_requirement() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility):
    pass
my_macro = macro(
    implementation = _impl,
    attrs = {
        "xyz": attr.string(mandatory=True),
    },
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(
    name = "abc",
    xyz = None,
)
"#],
    );
    assert_get_package_fails_with_event(
        &mut t,
        "pkg",
        "missing value for mandatory attribute 'xyz' in 'my_macro' macro",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1063 SymbolicMacroTest.noneAttrValue_disallowedWhenAttrDoesNotExist
#[test]
fn none_attr_value_disallowed_when_attr_does_not_exist() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility):
    pass
my_macro = macro(
    implementation = _impl,
    attrs = {
        "xzz": attr.string(doc="This attr is public"),
    },
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(
    name = "abc",
    xyz = None,
)
"#],
    );
    assert_get_package_fails_with_event(
        &mut t,
        "pkg",
        "no such attribute 'xyz' in 'my_macro' macro (did you mean 'xzz'?)",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1091 SymbolicMacroTest.stringAttrsAreConvertedToLabelsAndInRightContext
#[test]
fn string_attrs_are_converted_to_labels_and_in_right_context() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file("lib/BUILD", &[]);
    t.scratch.file(
        "lib/foo.bzl",
        &[r#"def _impl(name, visibility, xyz, _xyz):
    print("xyz is %s" % xyz)
    print("_xyz is %s" % _xyz)
my_macro = macro(
    implementation = _impl,
    attrs = {
      "xyz": attr.label(configurable = False),
      "_xyz": attr.label(default=":BUILD", configurable=False)
    },
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//lib:foo.bzl", "my_macro")
my_macro(
    name = "abc",
    xyz = ":BUILD",  # Should be parsed relative to //pkg, not //lib
)
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    assert_package_not_in_error(pkg);
    t.assert_contains_event("xyz is @@//pkg:BUILD");
    t.assert_contains_event("_xyz is @@//lib:BUILD");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1124 SymbolicMacroTest.cannotMutateAttrValues
#[test]
fn cannot_mutate_attr_values() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility, xyz):
    xyz.append(4)
my_macro = macro(
    implementation = _impl,
    attrs = {
      "xyz": attr.int_list(configurable=False),
    },
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(
    name = "abc",
    xyz = [1, 2, 3],
)
"#],
    );
    assert_get_package_fails_with_event(
        &mut t,
        "pkg",
        "Error in append: trying to mutate a frozen list value",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1151 SymbolicMacroTest.attrsAllowSelectsByDefault
#[test]
fn attrs_allow_selects_by_default() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility, xyz):
    print("xyz is %s" % xyz)
my_macro = macro(
    implementation = _impl,
    attrs = {
      "xyz": attr.string(),
    },
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(
    name = "abc",
    xyz = select({"//some:condition": ":target1", "//some:other_condition": ":target2"}),
)
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    assert_package_not_in_error(pkg);
    t.assert_contains_event(r#"xyz is select({Label("//some:condition"): ":target1", Label("//some:other_condition"): ":target2"})"#);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1182 SymbolicMacroTest.noneAttrValue_canAppearInSelects
#[test]
fn none_attr_value_can_appear_in_selects() {
    let mut t = BuildViewTestCase::new();
    // None can appear as a value in a select() entry, and its meaning is "in this case, use
    // whatever default would've been chosen if this attribute weren't specified" -- i.e. the same
    // behavior as when None is used as the whole attribute value.
    //
    // The three cases for using a default value are 1) the attribute schema specifies a default, or
    // else 2) the attribute type specifies a hardcoded default that is a valid value for the type
    // (e.g. the empty string for StringType), or 3) the attribute type uses null as its hardcoded
    // default, which we represent in Starlark as None at rule analysis time. We exercise all three
    // cases here.
    t.scratch.file("pkg/foo.bzl", &[r#"def _impl(name, visibility, attr_using_schema_default, attr_using_hardcoded_nonnull_default,
          attr_using_hardcoded_null_default):
    print("attr_using_schema_default is %s" % attr_using_schema_default)
    print("attr_using_hardcoded_nonnull_default is %s"
              % attr_using_hardcoded_nonnull_default)
    print("attr_using_hardcoded_null_default is %s" % attr_using_hardcoded_null_default)
my_macro = macro(
    implementation = _impl,
    attrs = {
      "attr_using_schema_default": attr.string(default="some_default"),
      "attr_using_hardcoded_nonnull_default": attr.string(),
      "attr_using_hardcoded_null_default": attr.label(),
    },
)
"#]);
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(
    name = "abc",
    attr_using_schema_default = select({
        "//common:some_configsetting": None,
        "//conditions:default": None,
    }),
    attr_using_hardcoded_nonnull_default = select({
        "//common:some_configsetting": None,
        "//conditions:default": None,
    }),
    attr_using_hardcoded_null_default = select({
        "//common:some_configsetting": None,
        "//conditions:default": None,
    }),
)
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    assert_package_not_in_error(pkg);
    // From the macro implementation's point of view, the select() entries are still None,
    // regardless of how they are represented and transformed internally.
    t.assert_contains_event(r#"attr_using_schema_default is select({Label("//common:some_configsetting"): None, Label("//conditions:default"): None})"#);
    t.assert_contains_event(r#"attr_using_hardcoded_nonnull_default is select({Label("//common:some_configsetting"): None, Label("//conditions:default"): None})"#);
    t.assert_contains_event(r#"attr_using_hardcoded_null_default is select({Label("//common:some_configsetting"): None, Label("//conditions:default"): None})"#);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1253 SymbolicMacroTest.configurableAttrValuesArePromotedToSelects
#[test]
fn configurable_attr_values_are_promoted_to_selects() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility,
          configurable_xyz, nonconfigurable_xyz, configurable_default_xyz):
    print("configurable_xyz is '%s' (type %s)" %
        (str(configurable_xyz), type(configurable_xyz)))
    print("nonconfigurable_xyz is '%s' (type %s)" %
            (str(nonconfigurable_xyz), type(nonconfigurable_xyz)))
    print("configurable_default_xyz is '%s' (type %s)" %
        (str(configurable_default_xyz), type(configurable_default_xyz)))

my_macro = macro(
    implementation = _impl,
    attrs = {
      "configurable_xyz": attr.string(),
      "nonconfigurable_xyz": attr.string(configurable=False),
      "configurable_default_xyz": attr.string(default = "xyz"),
    },
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(
    name = "abc",
    configurable_xyz = "configurable",
    nonconfigurable_xyz = "nonconfigurable",
    # configurable_default_xyz not set
)
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    assert_package_not_in_error(pkg);
    t.assert_contains_event(
        r#"configurable_xyz is 'select({"//conditions:default": "configurable"})' (type select)"#,
    );
    t.assert_contains_event("nonconfigurable_xyz is 'nonconfigurable' (type string)");
    t.assert_contains_event(
        r#"configurable_default_xyz is 'select({"//conditions:default": "xyz"})' (type select)"#,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1297 SymbolicMacroTest.nonconfigurableAttrValuesProhibitSelects
#[test]
fn nonconfigurable_attr_values_prohibit_selects() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility, xyz):
    print("xyz is %s" % xyz)
my_macro = macro(
    implementation = _impl,
    attrs = {
      "xyz": attr.string(configurable=False),
    },
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(
    name = "abc",
    xyz = select({"//some:condition": ":target1", "//some:other_condition": ":target2"}),
)
"#],
    );
    assert_get_package_fails_with_event(&mut t, "pkg", r#"attribute "xyz" is not configurable"#);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1325 SymbolicMacroTest.selectableAttrCanBeEvaluatedAsBool
#[test]
fn selectable_attr_can_be_evaluated_as_bool() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility, xyz):
    # Allowed for now when xyz is a select().
    # In the future, we'll ban implicit conversion and only allow
    # if there's an explicit bool(xyz).
    if xyz:
      print("xyz evaluates to True")
    else:
      print("xyz evaluates to False")

my_macro = macro(
    implementation = _impl,
    attrs = {
      "xyz": attr.string(),
    },
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(
    name = "abc",
    xyz = select({"//conditions:default" :"False"}),
)
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    assert_package_not_in_error(pkg);
    t.assert_contains_event("xyz evaluates to True");
    t.assert_does_not_contain_event("xyz evaluates to False");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1362 SymbolicMacroTest.labelVisitation
#[test]
fn label_visitation() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility, **kwargs):
    pass
my_macro = macro(
    implementation = _impl,
    attrs = {
      "singular": attr.label(configurable=False),
      "list": attr.label_list(configurable=False),
      "not_a_label": attr.string_list(configurable=False),
      "output": attr.output(),  # (always nonconfigurable)
      "configurable": attr.label(),
      "configurable_withdefault": attr.label(default="//common:configurable_withdefault"),
      # These are not passed in below.
      "omitted": attr.label(configurable=False),
      "_implicit_default": attr.label(default="//common:implicit_default"),
      "explicit_default": attr.label(default="//common:explicit_default"),
    },
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(
    name = "abc",
    singular = "//A:A",
    list = ["//A:A", "//B:B"], # duplicate with previous attr
    not_a_label = ["qwerty"],
    output = "out.txt",
    configurable = select({
        "//Q:cond1": "//C:C",
        "//Q:cond2": None,
        "//conditions:default": "//D:D",
    }),
    configurable_withdefault = select({"//Q:cond": "//E:E", "//conditions:default": None}),
    visibility = ["//common:my_package_group"],
)
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    let macro_instance = get_macro_by_id(&pkg, "abc:1");
    let mut labels: Vec<Label> = Vec::new();
    macro_instance.visit_explicit_attribute_labels(&mut |l: &Label| labels.push(l.clone()));
    // Order is the same as the attribute definition order.
    assert_eq!(
        as_string_list(&labels),
        vec![
            "//A:A",
            "//A:A", // duplicate not pruned
            "//B:B",
            // `not_a_label` and `output` are skipped
            "//C:C",
            // //Q:cond2 maps to default, which doesn't exist for that attr
            "//D:D",
            "//E:E",
            "//common:configurable_withdefault", // from attr default
            // `omitted` ignored, it has no default
            // `_implicit_default` ignored because it's implicit
            "//common:explicit_default", // from attr default
                                         // `visibility` ignored, it's a NODEP label list
        ]
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1430 SymbolicMacroTest.macrosThreadVisibilityAttrThroughWithCallsiteLocationAdded
#[test]
fn macros_thread_visibility_attr_through_with_callsite_location_added() {
    let mut t = BuildViewTestCase::new();
    // Don't use test machinery's convenience setup that makes everything public by default.
    t.set_package_options(&["--default_visibility=private"]);
    // Submacro defines two targets, one exported (visibility = visibility) and one internal
    // (private to the submacro's package).
    t.scratch.file("lib1/BUILD", &[]);
    t.scratch.file(
        "lib1/macro.bzl",
        &[r#"def _impl(name, visibility):
    native.filegroup(
        name = name + "_exported",
        visibility = visibility)
    native.filegroup(name = name + "_internal")

submacro = macro(implementation=_impl)
"#],
    );
    // Outer macro also defines two targets, but in addition calls the submacro twice, as an
    // exported submacro and an internal one. So a total of six targets across three macro
    // instances.
    t.scratch.file("lib2/BUILD", &[]);
    t.scratch.file(
        "lib2/macro.bzl",
        &[r#"load("//lib1:macro.bzl", "submacro")

def _impl(name, visibility):
    native.filegroup(
        name = name + "_exported",
        visibility = visibility)
    native.filegroup(name = name + "_internal")
    submacro(name=name + "_subexported", visibility = visibility)
    submacro(name=name + "_subinternal")


outer_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//lib2:macro.bzl", "outer_macro")
outer_macro(name="abc")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    // Outer macro visible to BUILD file.
    assert_contains_exactly(get_macro_visibility(&pkg, "abc:1"), &["//pkg:__pkg__"]);
    // The outer macro's exported target and the exported submacro are visible to both the BUILD
    // file and the outer macro.
    assert_contains_exactly(
        get_target_visibility(&pkg, "abc_exported"),
        &["//pkg:__pkg__", "//lib2:__pkg__"],
    );
    assert_contains_exactly(
        get_macro_visibility(&pkg, "abc_subexported:1"),
        &["//pkg:__pkg__", "//lib2:__pkg__"],
    );
    // The outer macro's internal target and the internal submacro are visible only to the outer
    // macro.
    assert_contains_exactly(
        get_target_visibility(&pkg, "abc_internal"),
        &["//lib2:__pkg__"],
    );
    assert_contains_exactly(
        get_macro_visibility(&pkg, "abc_subinternal:1"),
        &["//lib2:__pkg__"],
    );
    // The exported submacro's exported target is visible to everything (exports all the way down).
    assert_contains_exactly(
        get_target_visibility(&pkg, "abc_subexported_exported"),
        &["//pkg:__pkg__", "//lib2:__pkg__", "//lib1:__pkg__"],
    );
    // The internal submacro's exported target is visible to the outer macro and submacro.
    assert_contains_exactly(
        get_target_visibility(&pkg, "abc_subinternal_exported"),
        &["//lib2:__pkg__", "//lib1:__pkg__"],
    );
    // Finally, the internal targets of both the exported and internal submacros are visible only to
    // the submacro.
    assert_contains_exactly(
        get_target_visibility(&pkg, "abc_subexported_internal"),
        &["//lib1:__pkg__"],
    );
    assert_contains_exactly(
        get_target_visibility(&pkg, "abc_subinternal_internal"),
        &["//lib1:__pkg__"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1510 SymbolicMacroTest.defaultVisibilityAppliesOnlyToTopLevelMacros
#[test]
fn default_visibility_applies_only_to_top_level_macros() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file("lib/BUILD", &[]);
    t.scratch.file(
        "lib/macro.bzl",
        &[r#"def _sub_impl(name, visibility):
    pass

submacro = macro(implementation=_sub_impl)

def _impl(name, visibility):
    submacro(name=name + "_sub")

outer_macro = macro(implementation=_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load("//lib:macro.bzl", "outer_macro")

package(default_visibility=["//defaulted:__pkg__"])

outer_macro(
    name = "macro_with_explicit_vis",
    visibility = ["//explicit:__pkg__"],
)
outer_macro(name="macro_without_explicit_vis")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    // Default visibility only applies when visibility is not specified.
    assert_contains_exactly(
        get_macro_visibility(&pkg, "macro_with_explicit_vis:1"),
        &["//explicit:__pkg__", "//pkg:__pkg__"],
    );
    // When it does apply, we still append the callsite location.
    assert_contains_exactly(
        get_macro_visibility(&pkg, "macro_without_explicit_vis:1"),
        &["//defaulted:__pkg__", "//pkg:__pkg__"],
    );
    // Default visibility never applies inside a symbolic macro (i.e. to submacros).
    assert_contains_exactly(
        get_macro_visibility(&pkg, "macro_with_explicit_vis_sub:1"),
        &["//lib:__pkg__"],
    );
    assert_contains_exactly(
        get_macro_visibility(&pkg, "macro_without_explicit_vis_sub:1"),
        &["//lib:__pkg__"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1556 SymbolicMacroTest.wrongKeyTypeInAttrsDict_detected
#[test]
fn wrong_key_type_in_attrs_dict_detected() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility, **kwargs):
    pass

my_macro = macro(
    implementation = _impl,
    attrs = {123: attr.string()},
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name = "abc")
"#],
    );
    t.remove_fail_fast_handler();
    assert!(get_package(&mut t, "pkg").is_none());
    t.assert_contains_event(
        "got dict<int, Attribute> for 'attrs', want dict<string, Attribute|None>",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1580 SymbolicMacroTest.wrongKeyValueInAttrsDict_detected
#[test]
fn wrong_key_value_in_attrs_dict_detected() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility, **kwargs):
    pass

my_macro = macro(
    implementation = _impl,
    attrs = {"bad attr": None},
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name = "abc")
"#],
    );
    t.remove_fail_fast_handler();
    assert!(get_package(&mut t, "pkg").is_none());
    t.assert_contains_event("attribute name `bad attr` is not a valid identifier");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1604 SymbolicMacroTest.wrongValueTypeInAttrsDict_detected
#[test]
fn wrong_value_type_in_attrs_dict_detected() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility, **kwargs):
    pass

my_macro = macro(
    implementation = _impl,
    attrs = {"bad": 123},
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name = "abc")
"#],
    );
    t.remove_fail_fast_handler();
    assert!(get_package(&mut t, "pkg").is_none());
    t.assert_contains_event("got dict<string, int> for 'attrs', want dict<string, Attribute|None>");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1628 SymbolicMacroTest.noneValueInAttrsDict_ignored
#[test]
fn none_value_in_attrs_dict_ignored() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _impl(name, visibility, **kwargs):
    pass

my_macro = macro(
    implementation = _impl,
    attrs = {"disabled_attr": None},
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
my_macro(name = "abc")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    assert_macro_does_not_have_attributes(get_macro_by_id(&pkg, "abc:1"), &["disabled_attr"]);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1652 SymbolicMacroTest.inheritAttrs_fromInvalidSource_fails
#[test]
fn inherit_attrs_from_invalid_source_fails() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _my_macro_impl(name, visibility, **kwargs):
    pass

my_macro = macro(
    implementation = _my_macro_impl,
    inherit_attrs = "???",
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
"#],
    );
    t.remove_fail_fast_handler();
    assert!(get_package(&mut t, "pkg").is_none());
    t.assert_contains_event(
        r#"Invalid 'inherit_attrs' value "???"; expected a rule, a macro, or "common""#,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1676 SymbolicMacroTest.inheritAttrs_withoutKwargsInImplementation_fails
#[test]
fn inherit_attrs_without_kwargs_in_implementation_fails() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/foo.bzl",
        &[r#"def _my_macro_impl(name, visibility, tags):
    pass

my_macro = macro(
    implementation = _my_macro_impl,
    inherit_attrs = "common"
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":foo.bzl", "my_macro")
"#],
    );
    t.remove_fail_fast_handler();
    assert!(get_package(&mut t, "pkg").is_none());
    t.assert_contains_event(
        "If inherit_attrs is set, implementation function must have a **kwargs parameter",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1700 SymbolicMacroTest.inheritAttrs_fromCommon_withOverrides
#[test]
fn inherit_attrs_from_common_with_overrides() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/my_macro.bzl",
        &[r#"def _my_macro_impl(name, visibility, **kwargs):
    pass

my_macro = macro(
    implementation = _my_macro_impl,
    attrs = {
        # add a new attr
        "new_attr": attr.string(),
        # override an inherited attr
        "tags": attr.string_list(default = ["foo"]),
        # remove an inherited attr
        "features": None,
    },
    inherit_attrs = "common",
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":my_macro.bzl", "my_macro")
my_macro(name = "abc")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    // inherited attrs
    let macro_instance = get_macro_by_id(&pkg, "abc:1");
    assert_macro_has_attributes(
        &macro_instance,
        &["compatible_with", "testonly", "toolchains"],
    );
    // overridden attr
    assert_eq!(
        macro_instance
            .get_macro_class()
            .get_attribute_provider()
            .get_attribute_by_name("tags")
            .get_default_value_unchecked(),
        Some(&AttrValue::StringList(vec!["foo".to_owned()]))
    );
    // non-inherited attr
    assert_macro_does_not_have_attributes(&macro_instance, &["features"]);
    // internal public attrs which macro machinery must avoid inheriting
    assert_macro_does_not_have_attributes(
        &macro_instance,
        &["generator_name", "generator_location", "generator_function"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1749 SymbolicMacroTest.inheritAttrs_fromAnyNativeRule
#[test]
#[ignore = "waits on BuildViewTestCase.getBuiltinRuleClasses: RuleClassUtils.getBuiltinRuleClasses is in blaze_runtime, which depends on blaze_sky_top"]
fn inherit_attrs_from_any_native_rule() {
    let mut t = BuildViewTestCase::new();
    // Ensure that a symbolic macro can inherit attributes from (and thus, can conveniently wrap)
    // any native rule. Native rules may use attribute definitions which are unavailable to Starlark
    // rules, so to verify that we handle the native attribute corner cases, we exhaustively test
    // wrapping of all builtin rule classes which are accessible from Starlark. We do not test rule
    // classes which are exposed to Starlark via macro wrappers in @_builtins, because Starlark code
    // typically cannot get at the wrapped native rule's rule class symbol from which to inherit
    // attributes. We also do not test rule target instantiation (and thus, do not test whether such
    // a target would pass analysis) because declaring arbitrary native rule targets is difficult to
    // automate.
    //
    // This test is expected to fail if:
    // * a native rule adds a mandatory attribute of a type which is not supported by this test's
    // fakeMandatoryArgs mechanism below (to fix, add support for it to fakeMandatoryArgs); or
    // * a new AttributeValueSource or a new attribute type is introduced, and symbolic macros
    // cannot inherit an attribute with a default with this source or of such a type (to fix, add
    // a check for it in MacroClass#forceDefaultToNone).
    for rule_class in get_builtin_rule_classes(&mut t, false) {
        if rule_class
            .get_attribute_provider()
            .get_attributes()
            .is_empty()
        {
            continue;
        }
        if !(rule_class.get_rule_class_type() == RuleClassType::Normal
            || rule_class.get_rule_class_type() == RuleClassType::Test)
        {
            continue;
        }
        let pkg_name = format!("pkg_{}", rule_class.get_name());
        let macro_name = format!("my_{}", rule_class.get_name());
        // Provide fake values for mandatory attributes in macro invocation
        let mut fake_mandatory_args = String::new();
        for attr in rule_class.get_attribute_provider().get_attributes() {
            let mut fake_value: Option<&str> = None;
            if attr.is_public() && attr.is_mandatory() && attr.get_name() != "name" {
                let type_ = attr.get_type();
                if matches!(
                    type_,
                    Type::String
                        | Type::Output
                        | Type::Label
                        | Type::NodepLabel
                        | Type::DormantLabel
                        | Type::GenqueryScopeType
                ) {
                    fake_value = Some("\":fake\"");
                } else if matches!(
                    type_,
                    Type::StringList
                        | Type::OutputList
                        | Type::LabelList
                        | Type::NodepLabelList
                        | Type::DormantLabelList
                        | Type::GenqueryScopeTypeList
                ) {
                    fake_value = Some("[\":fake\"]");
                } else if matches!(type_, Type::LabelDictUnary | Type::LabelKeyedStringDict) {
                    fake_value = Some("{\":fake\": \":fake\"}");
                }
            }
            if let Some(fake_value) = fake_value {
                fake_mandatory_args.push_str(&format!(", {} = {fake_value}", attr.get_name()));
            }
        }

        t.scratch.file(
            &format!("{pkg_name}/macro.bzl"),
            &[&format!(
                "def _impl(name, visibility, **kwargs):\n    pass\n\n{macro_name} = macro(\n    \
                 implementation = _impl,\n    inherit_attrs = native.{},\n)\n",
                rule_class.get_name()
            )],
        );
        t.scratch.file(
            &format!("{pkg_name}/BUILD"),
            &[&format!(
                "load(\":macro.bzl\", \"{macro_name}\")\n{macro_name}(name = \"abc\"{fake_mandatory_args})\n"
            )],
        );
        let pkg = get_package(&mut t, &pkg_name);
        let pkg = assert_package_not_in_error(pkg);
        let public_documented: Vec<&str> = rule_class
            .get_attribute_provider()
            .get_attributes()
            .iter()
            .filter(|a| a.is_public() && a.is_documented())
            .map(|a| a.get_name())
            .collect();
        assert_macro_has_attributes(get_macro_by_id(&pkg, "abc:1"), &public_documented);
        assert_macro_does_not_have_attributes(
            get_macro_by_id(&pkg, "abc:1"),
            &[
                "generator_name",
                "generator_location",
                "generator_function",
                "generator_location",
            ],
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1843 SymbolicMacroTest.inheritAttrs_fromGenrule_producesTargetThatPassesAnalysis
#[test]
fn inherit_attrs_from_genrule_produces_target_that_passes_analysis() {
    let mut t = BuildViewTestCase::new();
    // inheritAttrs_fromAnyNativeRule() above is loading-phase only; by contrast, this test verifies
    // that we can wrap a native rule (in this case, genrule) in a macro with inherit_attrs, and
    // that the macro-wrapped rule target passes analysis.
    t.scratch.file(
        "pkg/my_genrule.bzl",
        &[r#"def _my_genrule_impl(name, visibility, tags, **kwargs):
    print("my_genrule: tags = %s" % tags)
    for k in kwargs:
        print("my_genrule: kwarg %s = %s" % (k, kwargs[k]))
    native.genrule(name = name + "_wrapped_genrule", visibility = visibility, **kwargs)

my_genrule = macro(
    implementation = _my_genrule_impl,
    inherit_attrs = native.genrule,
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":my_genrule.bzl", "my_genrule")
my_genrule(
    name = "abc",
    outs = ["out.txt"],
    cmd = "touch $@",
)
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    assert_package_not_in_error(pkg);
    assert!(
        t.get_configured_target("//pkg:abc_wrapped_genrule")
            .is_some()
    );
    t.assert_contains_event("my_genrule: tags = None");
    // Not []
    t.assert_contains_event("my_genrule: kwarg srcs = None");
    // Not select({"//conditions:default": []})
    t.assert_contains_event("my_genrule: kwarg testonly = None");
    // Not select({"//conditions:default": False})
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1883 SymbolicMacroTest.inheritAttrs_fromExportedStarlarkRule
#[test]
fn inherit_attrs_from_exported_starlark_rule() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/my_macro.bzl",
        &[r#"def _my_rule_impl(ctx):
    pass

_my_rule = rule(
    implementation = _my_rule_impl,
    attrs = {
        "srcs": attr.label_list(),
    },
)

def _my_macro_impl(name, visibility, **kwargs):
    _my_rule(name = name + "_my_rule", visibility = visibility, **kwargs)

my_macro = macro(
    implementation = _my_macro_impl,
    inherit_attrs = _my_rule,
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":my_macro.bzl", "my_macro")
my_macro(name = "abc")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    assert_macro_has_attributes(get_macro_by_id(&pkg, "abc:1"), &["srcs", "tags"]);
    assert_macro_does_not_have_attributes(
        get_macro_by_id(&pkg, "abc:1"),
        &["generator_name", "generator_location", "generator_function"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1920 SymbolicMacroTest.inheritAttrs_fromUnexportedStarlarkRule_fails
#[test]
fn inherit_attrs_from_unexported_starlark_rule_fails() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/my_macro.bzl",
        &[r#"def _my_rule_impl(ctx):
    pass

_unexported = struct(
    rule = rule(
        implementation = _my_rule_impl,
        attrs = {
            "srcs": attr.label_list(),
        },
    ),
)

def _my_macro_impl(name, visibility, **kwargs):
    pass

my_macro = macro(
    implementation = _my_macro_impl,
    inherit_attrs = _unexported.rule,
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":my_macro.bzl", "my_macro")
my_macro(name = "abc")
"#],
    );
    t.remove_fail_fast_handler();
    assert!(get_package(&mut t, "pkg").is_none());
    t.assert_contains_event("a rule or macro callable must be assigned to a global variable in a .bzl file before it can be inherited from");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:1958 SymbolicMacroTest.inheritAttrs_fromExportedMacro
#[test]
fn inherit_attrs_from_exported_macro() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/my_macro.bzl",
        &[r#"def _other_macro_impl(name, visibility, **kwargs):
    pass

_other_macro = macro(
    implementation = _other_macro_impl,
    attrs = {
        "srcs": attr.label_list(),
        "tags": attr.string_list(configurable = False),
    },
)

def _my_macro_impl(name, visibility, tags, **kwargs):
    print("my_macro: tags = %s" % tags)
    for k in kwargs:
        print("my_macro: kwarg %s = %s" % (k, kwargs[k]))
    _other_macro(name = name + "_other_macro", visibility = visibility, tags = tags, **kwargs)

my_macro = macro(
    implementation = _my_macro_impl,
    inherit_attrs = _other_macro,
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":my_macro.bzl", "my_macro")
my_macro(name = "abc")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    assert_macro_has_attributes(
        get_macro_by_id(&pkg, "abc:1"),
        &["name", "visibility", "srcs", "tags"],
    );
    assert_eq!(
        get_macro_by_id(&pkg, "abc:1")
            .get_macro_class()
            .get_attribute_provider()
            .get_attribute_count(),
        4
    );
    t.assert_contains_event("my_macro: tags = None");
    // Not []
    t.assert_contains_event("my_macro: kwarg srcs = None");
    // Not select({"//conditions:default": []})
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:2002 SymbolicMacroTest.inheritAttrs_fromUnexportedMacro_fails
#[test]
fn inherit_attrs_from_unexported_macro_fails() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/my_macro.bzl",
        &[r#"def _other_macro_impl(name, visibility, **kwargs):
    pass

_unexported = struct(
    macro = macro(
        implementation = _other_macro_impl,
        attrs = {
            "srcs": attr.label_list(),
        },
    ),
)

def _my_macro_impl(name, visibility, **kwargs):
    pass

my_macro = macro(
    implementation = _my_macro_impl,
    inherit_attrs = _unexported.macro,
)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":my_macro.bzl", "my_macro")
my_macro(name = "abc")
"#],
    );
    t.remove_fail_fast_handler();
    assert!(get_package(&mut t, "pkg").is_none());
    t.assert_contains_event("a rule or macro callable must be assigned to a global variable in a .bzl file before it can be inherited from");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:2040 SymbolicMacroTest.generatorInfoAndCallStack_atTopLevel
#[test]
fn generator_info_and_call_stack_at_top_level() {
    let mut t = BuildViewTestCase::new();
    // filegroup_legacy_macro is a legacy macro instantiating a filegroup rule.
    t.scratch.file(
        "pkg/inner_legacy_macro.bzl",
        &[r#"def inner_legacy_macro(name, **kwargs):
      native.filegroup(name = name, **kwargs)
"#],
    );
    // my_macro is a symbolic macro that instantiates 2 filegroup rules: one directly, and one
    // wrapped by filegroup_legacy_macro.
    t.scratch.file(
        "pkg/my_macro.bzl",
        &[r#"load(":inner_legacy_macro.bzl", "inner_legacy_macro")

def _impl(name, visibility, **kwargs):
    native.filegroup(name = name + "_lib")
    inner_legacy_macro(name  = name + "_legacy_macro_lib")

my_macro = macro(implementation = _impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":my_macro.bzl", "my_macro")

my_macro(name = "foo")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    let foo = get_macro_by_id(&pkg, "foo:1");
    assert_eq!(foo.get_generator_name(), Some("foo"));
    assert_eq!(
        foo.get_build_file_location(),
        &location_from_file_line_column(&t.ws("/workspace/pkg/BUILD"), 3, 9)
    );
    assert_eq!(
        foo.reconstruct_parent_call_stack(),
        vec![
            call_stack_entry(TOP_LEVEL, foo.get_build_file_location().clone()),
            call_stack_entry(
                "my_macro",
                location_from_file_line_column(&t.ws("/workspace/pkg/my_macro.bzl"), 7, 1)
            ),
        ]
    );

    let foo_lib = pkg.get_rule("foo_lib").expect("foo_lib");
    assert!(foo_lib.is_rule_created_in_macro());
    assert_eq!(&foo_lib.get_location(), foo.get_build_file_location());
    assert_eq!(
        string_attr(&**foo_lib, "generator_name").as_deref(),
        Some("foo")
    );
    assert_eq!(
        string_attr(&**foo_lib, "generator_function").as_deref(),
        Some("my_macro")
    );
    assert_eq!(
        string_attr(&**foo_lib, "generator_location").as_deref(),
        Some("pkg/BUILD:3:9")
    );
    let mut expected = foo.reconstruct_parent_call_stack();
    expected.push(call_stack_entry(
        "_impl",
        location_from_file_line_column(&t.ws("/workspace/pkg/my_macro.bzl"), 4, 21),
    ));
    assert_eq!(foo_lib.reconstruct_call_stack(), expected);

    let foo_legacy_lib = pkg
        .get_rule("foo_legacy_macro_lib")
        .expect("foo_legacy_macro_lib");
    assert!(foo_legacy_lib.is_rule_created_in_macro());
    assert_eq!(
        &foo_legacy_lib.get_location(),
        foo.get_build_file_location()
    );
    assert_eq!(
        string_attr(&**foo_legacy_lib, "generator_name").as_deref(),
        Some("foo")
    );
    assert_eq!(
        string_attr(&**foo_legacy_lib, "generator_function").as_deref(),
        Some("my_macro")
    );
    assert_eq!(
        string_attr(&**foo_legacy_lib, "generator_location").as_deref(),
        Some("pkg/BUILD:3:9")
    );
    let mut expected = foo.reconstruct_parent_call_stack();
    expected.push(call_stack_entry(
        "_impl",
        location_from_file_line_column(&t.ws("/workspace/pkg/my_macro.bzl"), 5, 23),
    ));
    expected.push(call_stack_entry(
        "inner_legacy_macro",
        location_from_file_line_column(&t.ws("/workspace/pkg/inner_legacy_macro.bzl"), 2, 23),
    ));
    assert_eq!(foo_legacy_lib.reconstruct_call_stack(), expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:2119 SymbolicMacroTest.generatorInfoAndCallStack_withLegacyWrapperWithoutName
#[test]
fn generator_info_and_call_stack_with_legacy_wrapper_without_name() {
    let mut t = BuildViewTestCase::new();
    // my_macro is a symbolic macro that instantiates a filegroup rule
    t.scratch.file(
        "pkg/my_macro.bzl",
        &[r#"def _impl(name, visibility, **kwargs):
    native.filegroup(name = name + "_bin")

my_macro = macro(implementation = _impl)
"#],
    );
    // legacy_wrapper is a legacy wrapper of my_macro which doesn't have a `name` parameter
    t.scratch.file(
        "pkg/legacy_nameless_wrapper.bzl",
        &[r#"load(":my_macro.bzl", "my_macro")

def legacy_nameless_wrapper(praenomen):
    my_macro(name = praenomen)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[
            r#"load(":legacy_nameless_wrapper.bzl", "legacy_nameless_wrapper")

legacy_nameless_wrapper(praenomen = "foo")
"#,
        ],
    );
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    let foo = get_macro_by_id(&pkg, "foo:1");
    assert_eq!(foo.get_generator_name(), None);
    assert_eq!(
        foo.get_build_file_location(),
        &location_from_file_line_column(&t.ws("/workspace/pkg/BUILD"), 3, 24)
    );
    assert_eq!(
        foo.reconstruct_parent_call_stack(),
        vec![
            call_stack_entry(TOP_LEVEL, foo.get_build_file_location().clone()),
            call_stack_entry(
                "legacy_nameless_wrapper",
                location_from_file_line_column(
                    &t.ws("/workspace/pkg/legacy_nameless_wrapper.bzl"),
                    4,
                    13
                )
            ),
            call_stack_entry(
                "my_macro",
                location_from_file_line_column(&t.ws("/workspace/pkg/my_macro.bzl"), 4, 1)
            ),
        ]
    );

    let foo_bin = pkg.get_rule("foo_bin").expect("foo_bin");
    assert!(foo_bin.is_rule_created_in_macro());
    assert_eq!(&foo_bin.get_location(), foo.get_build_file_location());
    assert_eq!(
        string_attr(&**foo_bin, "generator_name").as_deref(),
        Some("foo_bin")
    );
    assert_eq!(
        string_attr(&**foo_bin, "generator_function").as_deref(),
        Some("legacy_nameless_wrapper")
    );
    assert_eq!(
        string_attr(&**foo_bin, "generator_location").as_deref(),
        Some("pkg/BUILD:3:24")
    );
    let mut expected = foo.reconstruct_parent_call_stack();
    expected.push(call_stack_entry(
        "_impl",
        location_from_file_line_column(&t.ws("/workspace/pkg/my_macro.bzl"), 2, 21),
    ));
    assert_eq!(foo_bin.reconstruct_call_stack(), expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:2180 SymbolicMacroTest.generatorInfoAndCallStack_nestedMacros
#[test]
fn generator_info_and_call_stack_nested_macros() {
    let mut t = BuildViewTestCase::new();
    // inner_legacy_wrapper is a legacy macro wrapper around inner_macro, which is a symbolic macro
    // that instantiates a filegroup rule.
    t.scratch.file(
        "pkg/inner.bzl",
        &[r#"def _inner_impl(name, visibility, **kwargs):
    native.filegroup(name = name, **kwargs)

inner_macro = macro(implementation = _inner_impl)

def inner_legacy_wrapper(name, **kwargs):
    inner_macro(name = name, **kwargs)
"#],
    );
    // outer_legacy_wrapper is a legacy wrapper around outer_macro, which is a symbolic macro that
    // invokes inner_legacy_wrapper.
    t.scratch.file(
        "pkg/outer.bzl",
        &[r#"load(":inner.bzl", "inner_legacy_wrapper")

def _outer_impl(name, visibility, **kwargs):
    inner_legacy_wrapper(name  = name + "_inner", **kwargs)

outer_macro = macro(implementation = _outer_impl)

def outer_legacy_wrapper(name, **kwargs):
    outer_macro(name = name, **kwargs)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":outer.bzl", "outer_legacy_wrapper")

outer_legacy_wrapper(name = "foo")
"#],
    );
    let pkg = get_package(&mut t, "pkg");
    let pkg = assert_package_not_in_error(pkg);
    let foo = get_macro_by_id(&pkg, "foo:1");
    assert_eq!(foo.get_generator_name(), Some("foo"));
    assert_eq!(
        foo.get_build_file_location(),
        &location_from_file_line_column(&t.ws("/workspace/pkg/BUILD"), 3, 21)
    );
    assert_eq!(
        foo.reconstruct_parent_call_stack(),
        vec![
            call_stack_entry(TOP_LEVEL, foo.get_build_file_location().clone()),
            call_stack_entry(
                "outer_legacy_wrapper",
                location_from_file_line_column(&t.ws("/workspace/pkg/outer.bzl"), 9, 16)
            ),
            call_stack_entry(
                "outer_macro",
                location_from_file_line_column(&t.ws("/workspace/pkg/outer.bzl"), 6, 1)
            ),
        ]
    );

    let foo_inner = get_macro_by_id(&pkg, "foo_inner:1");
    assert_eq!(foo_inner.get_generator_name(), foo.get_generator_name());
    assert_eq!(
        foo_inner.get_build_file_location(),
        foo.get_build_file_location()
    );
    assert_eq!(
        foo_inner.reconstruct_parent_call_stack(),
        vec![
            call_stack_entry(
                "_outer_impl",
                location_from_file_line_column(&t.ws("/workspace/pkg/outer.bzl"), 4, 25)
            ),
            call_stack_entry(
                "inner_legacy_wrapper",
                location_from_file_line_column(&t.ws("/workspace/pkg/inner.bzl"), 7, 16)
            ),
            call_stack_entry(
                "inner_macro",
                location_from_file_line_column(&t.ws("/workspace/pkg/inner.bzl"), 4, 1)
            ),
        ]
    );

    let foo_lib = pkg.get_rule("foo_inner").expect("foo_inner");
    assert!(foo_lib.is_rule_created_in_macro());
    assert_eq!(&foo_lib.get_location(), foo.get_build_file_location());
    assert_eq!(
        string_attr(&**foo_lib, "generator_name").as_deref(),
        Some("foo")
    );
    assert_eq!(
        string_attr(&**foo_lib, "generator_function").as_deref(),
        Some("outer_legacy_wrapper")
    );
    assert_eq!(
        string_attr(&**foo_lib, "generator_location").as_deref(),
        Some("pkg/BUILD:3:21")
    );
    let mut expected = foo.reconstruct_parent_call_stack();
    expected.extend(foo_inner.reconstruct_parent_call_stack());
    expected.push(call_stack_entry(
        "_inner_impl",
        location_from_file_line_column(&t.ws("/workspace/pkg/inner.bzl"), 2, 21),
    ));
    assert_eq!(foo_lib.reconstruct_call_stack(), expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:2266 SymbolicMacroTest.maxComputationSteps_enforcedInMacros
#[test]
fn max_computation_steps_enforced_in_macros() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/my_macro.bzl",
        &[r#"def _impl(name, visibility):
    # exceed max_computation_steps
    for i in range(1000):
        pass
    native.filegroup(name = name, visibility = visibility)

my_macro = macro(implementation = _impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":my_macro.bzl", "my_macro")
my_macro(name = "foo")
"#],
    );
    t.set_build_language_options(&["--max_computation_steps=100"]);
    // sufficient for BUILD but not my_macro
    t.remove_fail_fast_handler();
    let reporter = t.event_handler();
    let exception = match t
        .skyframe_executor()
        .get_package_manager()
        .get_package(reporter, &PackageIdentifier::create_in_main_repo_str("pkg"))
    {
        Err(NoSuchPackageOrInterrupted::NoSuchPackage(e)) => e,
        Err(NoSuchPackageOrInterrupted::Interrupted) => panic!("InterruptedException"),
        Ok(_) => panic!("expected NoSuchPackageException"),
    };
    let message = exception.get_message();
    assert!(contains_computation_steps_match(&message), "{message}");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/SymbolicMacroTest.java:2298 SymbolicMacroTest.failingMacro_immediatelyThrowsEvalExceptionWithFullCallStack
#[test]
fn failing_macro_immediately_throws_eval_exception_with_full_call_stack() {
    let mut t = BuildViewTestCase::new();
    t.scratch.file(
        "pkg/inner.bzl",
        &[r#"def _inner_impl(name, visibility, **kwargs):
    fail("Inner macro failed")

inner_macro = macro(implementation = _inner_impl)
"#],
    );
    t.scratch.file(
        "pkg/outer.bzl",
        &[r#"load(":inner.bzl", "inner_macro")

def _outer_impl(name, visibility, **kwargs):
    inner_macro(name  = name + "_inner", **kwargs)
    fail("This should not be reached")

outer_macro = macro(implementation = _outer_impl)
"#],
    );
    t.scratch.file(
        "pkg/BUILD",
        &[r#"load(":outer.bzl", "outer_macro")

outer_macro(name = "foo")
fail("This should not be reached")
"#],
    );
    t.remove_fail_fast_handler();
    let pkg = get_package(&mut t, "pkg");
    assert!(pkg.expect("NullPointerException").contains_errors());
    t.assert_does_not_contain_event("This should not be reached");
    t.assert_contains_event(&t.ws("\tFile \"/workspace/pkg/BUILD\", line 3, column 12, in <toplevel>\n\t\touter_macro(name = \"foo\")\n\tFile \"/workspace/pkg/outer.bzl\", line 7, column 1, in outer_macro\n\t\touter_macro = macro(implementation = _outer_impl)\n\tFile \"/workspace/pkg/outer.bzl\", line 4, column 16, in _outer_impl\n\t\tinner_macro(name  = name + \"_inner\", **kwargs)\n\tFile \"/workspace/pkg/inner.bzl\", line 4, column 1, in inner_macro\n\t\tinner_macro = macro(implementation = _inner_impl)\n\tFile \"/workspace/pkg/inner.bzl\", line 2, column 9, in _inner_impl\n\t\tfail(\"Inner macro failed\")\n"));
}
