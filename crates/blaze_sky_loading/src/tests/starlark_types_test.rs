//! Port of `StarlarkTypesTest` (its cases on a scratch workspace without Bzlmod overrides).
//!
//! Java: src/test/java/com/google/devtools/build/lib/starlark/StarlarkTypesTest.java. The Java
//! class extends `BuildViewTestCase`, but every assertion is about loading (`getTarget`,
//! `checkLoadingPhaseError`, events), so the cases run on [`PackageLoadingTestCase`].
//! `starlarkTypesAllowedPath_externalPath_allowsTypeAnnotations` needs a Bzlmod
//! `local_path_override`, which this harness has not (see the ignored stub).

use crate::tests::package_loading_test_case::{PackageLoadingTestCase, assert_contains_event};

/// Java `checkLoadingPhaseError(label, expectedMessage)` for the target `//test:BUILD`: loading
/// the package fails (or the package is in error) and an event contains the message. Returns the
/// events for further assertions.
// Java: com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:1380 (test) BuildViewTestCase.checkLoadingPhaseError
fn check_loading_phase_error(
    t: &PackageLoadingTestCase,
    expected: &str,
) -> Vec<blaze_events::Event> {
    let events = t.load_failure_events("test");
    assert_contains_event(&events, expected);
    events
}

const TYPED_F: &[&str] = &["def f(a: int):", "  pass"];

// Java: StarlarkTypesTest.experimentalStarlarkTypes_on_allowsTypeAnnotations
#[test]
fn experimental_starlark_types_on_allows_type_annotations() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&[
        "--experimental_starlark_type_syntax",
        "--experimental_starlark_types_allowed_paths=//test",
    ]);
    t.scratch_file("test/foo.bzl", TYPED_F);
    t.scratch_file("test/BUILD", &["load(':foo.bzl', 'f')"]);

    let pkg = t.get_package("test");
    let _ = pkg.target("BUILD");

    pkg.assert_no_events();
}

// Java: StarlarkTypesTest.experimentalStarlarkTypes_off_disallowsTypeAnnotations
#[test]
fn experimental_starlark_types_off_disallows_type_annotations() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&[
        "--noexperimental_starlark_type_syntax",
        "--experimental_starlark_types_allowed_paths=//test",
    ]);
    t.scratch_file("test/foo.bzl", TYPED_F);
    t.scratch_file("test/BUILD", &["load(':foo.bzl', 'f')"]);

    let events =
        check_loading_phase_error(&t, "syntax error at ':': type annotations are disallowed");
    assert_contains_event(
        &events,
        "Type annotations syntax can be enabled with --experimental_starlark_type_syntax and/or \
         --experimental_starlark_types_allowed_paths.",
    );
}

// Java: StarlarkTypesTest.experimentalStarlarkTypes_prohibitedInSclRegardlessOfFlag
#[test]
fn experimental_starlark_types_prohibited_in_scl_regardless_of_flag() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_starlark_type_syntax"]);
    t.scratch_file("test/foo.scl", TYPED_F);
    t.scratch_file("test/BUILD", &["load(':foo.scl', 'f')"]);

    let events =
        check_loading_phase_error(&t, "syntax error at ':': type annotations are disallowed");
    assert_contains_event(&events, "Type annotations are not permitted in .scl files.");
}

// Java: StarlarkTypesTest.starlarkTypesAllowedPath_notOnPath_disallowsTypeAnnotations
#[test]
fn starlark_types_allowed_path_not_on_path_disallows_type_annotations() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&[
        "--experimental_starlark_type_syntax",
        "--experimental_starlark_types_allowed_paths=//main",
    ]);
    t.scratch_file("test/foo.bzl", TYPED_F);
    t.scratch_file("test/BUILD", &["load(':foo.bzl', 'f')"]);

    let events =
        check_loading_phase_error(&t, "syntax error at ':': type annotations are disallowed");
    assert_contains_event(
        &events,
        "Type annotations syntax can be enabled with --experimental_starlark_type_syntax and/or \
         --experimental_starlark_types_allowed_paths.",
    );
}

// Java: StarlarkTypesTest.starlarkTypesAllowedPath_externalPath_allowsTypeAnnotations
#[test]
#[ignore = "needs a Bzlmod local_path_override of module 'r' (MODULE.bazel with bazel_dep and \
            local_path_override, invalidatePackages(true)): PackageLoadingTestCase has no Bzlmod; \
            the case belongs on blaze_sky_top's BuildViewTestCase"]
fn starlark_types_allowed_path_external_path_allows_type_annotations() {}

const REDEFINED_G: &[&str] = &[
    "def f() -> None:",
    "    def g():",
    "        pass",
    "    def g():",
    "        pass",
];

// Java: StarlarkTypesTest.typeResolverDoesNotRunByDefault
#[test]
fn type_resolver_does_not_run_by_default() {
    // If the type resolver were running, it'd complain about the redefinition of g.
    //
    // We need a type annotation in f()'s signature to ensure its body is considered typed code.
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_starlark_type_syntax"]);
    t.scratch_file("test/foo.bzl", REDEFINED_G);
    t.scratch_file("test/BUILD", &["load(\":foo.bzl\", \"f\")"]);

    let pkg = t.get_package("test");
    let _ = pkg.target("BUILD");
    pkg.assert_no_events();
}

// Java: StarlarkTypesTest.typeResolverDoesRunWithTypeCheckingFlag
#[test]
fn type_resolver_does_run_with_type_checking_flag() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&[
        "--experimental_starlark_type_syntax",
        "--experimental_starlark_type_checking",
    ]);
    t.scratch_file("test/foo.bzl", REDEFINED_G);
    t.scratch_file("test/BUILD", &["load(\":foo.bzl\", \"f\")"]);

    // TODO: #27728 -- Replace this exception/crash with an error on the StarlarkFile that we can
    // assert on as an ordinary Event.
    // assertThrows(RuntimeException.class, () -> getTarget("//test:BUILD")): the type resolver's
    // unchecked exception leaves the evaluation (a crash).
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        t.get_package("test");
    }))
    .expect_err("expected a RuntimeException");
    let message = payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_default();
    let expected = format!(
        "Expected type of binding local[0] g @ {}:2:9 to be null but was Callable[[], Any]",
        t.workspace_path("test/foo.bzl")
    );
    assert!(message.contains(&expected), "{message}");
}

// Java: StarlarkTypesTest.dynamicTypeCheckingDoesNotRunByDefault
#[test]
fn dynamic_type_checking_does_not_run_by_default() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_starlark_type_syntax"]);
    t.scratch_file("test/foo.bzl", &["def f(x: int):", "    pass"]);
    t.scratch_file("test/BUILD", &["load(\":foo.bzl\", \"f\")", "f(\"abc\")"]);

    let pkg = t.get_package("test");
    let _ = pkg.target("BUILD");
    pkg.assert_no_events();
}

// Java: StarlarkTypesTest.dynamicTypeCheckingDoesRunWithTypeCheckingFlag
#[test]
#[ignore = "waits on the interpreter's runtime type-check hook (starlark-rust patch owner)"]
fn dynamic_type_checking_does_run_with_type_checking_flag() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&[
        "--experimental_starlark_type_syntax",
        "--experimental_starlark_type_checking",
    ]);
    t.scratch_file("test/foo.bzl", &["def f(x: int):", "    pass"]);
    t.scratch_file("test/BUILD", &["load(\":foo.bzl\", \"f\")", "f(\"abc\")"]);

    let pkg = t.get_package("test");
    let _ = pkg.target("BUILD");
    pkg.assert_contains_event("in call to f(), parameter 'x' got value of type 'str', want 'int'");
}
