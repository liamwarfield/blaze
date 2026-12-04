//! Oracle cases for `--max_computation_steps` (Java `PackageFactory.afterDoneLoadingPackage`,
//! PackageFactory.java:381) with the step counts of interpreter patch 0074: a BUILD file over and
//! under the limit, and the limit reached inside a legacy macro and a symbolic macro from a .bzl
//! (the count is the BUILD thread's steps including the functions it calls; a symbolic macro's
//! thread continues the package's count, TargetDefinitionContext's step updaters).
//!
//! Expected values are the oracle's (Bazel 9.3.2, server-5 ws6, 2026-12-03, `bazel query
//! //<pkg>:all --max_computation_steps=N`):
//!   p over the limit:  ERROR: no such package 'p': BUILD file computation took 40 steps, but
//!                      --max_computation_steps=1   (exit 7)
//!   p under the limit (1000000): //p:a
//!   m (legacy macro):  "... took 115 steps, but --max_computation_steps=1" and =50; 1000: //m:b
//!   s (symbolic macro): "... took 115 steps, but --max_computation_steps=1"; 1000: //s:c

use crate::tests::package_loading_test_case::PackageLoadingTestCase;

fn case(max_steps: i64) -> PackageLoadingTestCase {
    let mut t = PackageLoadingTestCase::new();
    t.set_build_language_options(&[&format!("--max_computation_steps={max_steps}")]);
    t.scratch_file(
        "p/BUILD",
        &[
            "x = [i * 2 for i in range(10)]",
            "filegroup(name = \"a\", srcs = [])",
        ],
    );
    t.scratch_file(
        "m/defs.bzl",
        &[
            "def mac(name):",
            "    for i in range(100):",
            "        pass",
            "    native.filegroup(name = name, srcs = [])",
        ],
    );
    t.scratch_file(
        "m/BUILD",
        &["load(\":defs.bzl\", \"mac\")", "mac(name = \"b\")"],
    );
    t.scratch_file(
        "s/defs.bzl",
        &[
            "def _impl(name, visibility):",
            "    for i in range(100):",
            "        pass",
            "    native.filegroup(name = name, srcs = [])",
            "",
            "smac = macro(implementation = _impl)",
        ],
    );
    t.scratch_file(
        "s/BUILD",
        &["load(\":defs.bzl\", \"smac\")", "smac(name = \"c\")"],
    );
    t
}

fn assert_over_limit(pkg: &str, max_steps: i64, steps: i64) {
    let t = case(max_steps);
    let exception = t.get_package_exception(pkg);
    assert_eq!(
        exception.get_message(),
        format!(
            "no such package '{pkg}': BUILD file computation took {steps} steps, but \
             --max_computation_steps={max_steps}"
        )
    );
    // Oracle (`build --nobuild -k --max_computation_steps=1`): "ERROR:
    // com.google.devtools.build.lib.packages.PackageValidator$InvalidPackageException: no such
    // package '@@bazel_tools//tools': ..." (Throwable.toString of PackageFactory.java:389's
    // exception).
    assert_eq!(
        exception.kind().java_class_name(),
        "com.google.devtools.build.lib.packages.PackageValidator$InvalidPackageException"
    );
}

fn assert_under_limit(pkg: &str, max_steps: i64, target: &str) {
    let t = case(max_steps);
    let loaded = t.get_package_without_errors(pkg);
    loaded.target(target);
}

#[test]
fn build_file_over_the_limit() {
    assert_over_limit("p", 1, 40);
}

#[test]
fn build_file_under_the_limit() {
    assert_under_limit("p", 1_000_000, "a");
}

#[test]
fn limit_reached_inside_a_legacy_macro() {
    assert_over_limit("m", 1, 115);
    assert_over_limit("m", 50, 115);
    assert_under_limit("m", 1000, "b");
}

#[test]
fn limit_reached_inside_a_symbolic_macro() {
    assert_over_limit("s", 1, 115);
    assert_under_limit("s", 1000, "c");
}
