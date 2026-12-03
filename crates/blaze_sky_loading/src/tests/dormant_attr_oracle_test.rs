//! Oracle cases for `attr.dormant_label` / `attr.dormant_label_list` without
//! `--experimental_dormant_deps` (Java `@StarlarkMethod(enableOnlyWithFlag =
//! EXPERIMENTAL_DORMANT_DEPS)`, StarlarkAttrModuleApi.java:354 and :477: the method is absent
//! from `attr`, so the error is the dot's "has no field or method", at the dot).
//!
//! Expected values are the oracle's (Bazel 9.3.2, server-5 ws5, 2026-12-03): `r.bzl` line 4 is
//! `r = rule(_impl, attrs = {"d": attr.dormant_label_list()})` and `bazel query //:all` prints
//!   ERROR: Traceback (most recent call last):
//!   	File "<WS>/r.bzl", line 4, column 35, in <toplevel>
//!   		r = rule(_impl, attrs = {"d": attr.dormant_label_list()})
//!   Error: 'attr' value has no field or method 'dormant_label_list'
//!   ERROR: error loading package '': initialization of module 'r.bzl' failed
//! (exit 7; likewise for `attr.dormant_label()`); with `--experimental_dormant_deps`:
//!   Error in rule: Has dormant attributes ('d') but is not marked as allowed in materializers

use crate::tests::package_loading_test_case::PackageLoadingTestCase;

fn write_case(t: &PackageLoadingTestCase, method: &str) {
    t.scratch_file("test/BUILD", &["load(\":r.bzl\", \"r\")"]);
    t.scratch_file(
        "test/r.bzl",
        &[
            "def _impl(ctx):",
            "    pass",
            "",
            &format!("r = rule(_impl, attrs = {{\"d\": attr.{method}()}})"),
        ],
    );
}

fn assert_no_field_or_method(t: &PackageLoadingTestCase, method: &str) {
    let messages: Vec<String> = t
        .load_failure_events("test")
        .iter()
        .map(|e| e.get_message().to_string())
        .collect();
    let expected = format!(
        "Traceback (most recent call last):\n\tFile \"{}\", line 4, column 35, in <toplevel>\n\t\tr = rule(_impl, attrs = {{\"d\": attr.{method}()}})\nError: 'attr' value has no field or method '{method}'",
        t.workspace_path("test/r.bzl")
    );
    assert!(
        messages.iter().any(|m| m == &expected),
        "no event {expected:?} among {messages:#?}"
    );
}

#[test]
fn dormant_label_list_without_flag_has_no_such_method() {
    let t = PackageLoadingTestCase::new();
    write_case(&t, "dormant_label_list");
    assert_no_field_or_method(&t, "dormant_label_list");
}

#[test]
fn dormant_label_without_flag_has_no_such_method() {
    let t = PackageLoadingTestCase::new();
    write_case(&t, "dormant_label");
    assert_no_field_or_method(&t, "dormant_label");
}

#[test]
fn dormant_label_list_with_flag_exists() {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&["--experimental_dormant_deps"]);
    write_case(&t, "dormant_label_list");
    let messages: Vec<String> = t
        .load_failure_events("test")
        .iter()
        .map(|e| e.get_message().to_string())
        .collect();
    assert!(
        messages.iter().any(|m| m.ends_with(
            "Error in rule: Has dormant attributes ('d') but is not marked as allowed in materializers"
        )),
        "{messages:#?}"
    );
}
