//! Oracle cases for `native.existing_rule()` / `native.existing_rules()` under lazy macro
//! expansion (Java `StarlarkNativeModule.existingRule`/`existingRules`, StarlarkNativeModule.java
//! :443/:515: a legacy macro or BUILD file evaluated in a `PackagePiece.ForBuildFile.Builder`
//! fails; a finalizer runs on the full package and may call them), and the
//! `--max_computation_steps` error of a package piece as it reaches the package.
//!
//! Expected values are the oracle's (Bazel 9.3.2, server-5 `probe-st.sh` in ws9, 2026-12-03,
//! `bazel query --output=label [--experimental_lazy_macro_expansion_packages=*] //<pkg>:all`):
//!   lazy a:  Error in existing_rules: under lazy macro expansion, existing_rules() is supported
//!            only in finalizer macros; "<ws>/a/BUILD: cannot compute package //a: error in
//!            top-level package piece defined by //a:BUILD" (exit 7)
//!   lazy b:  the same for existing_rule() ("Error in existing_rule: ...")
//!   lazy c:  //c:f //c:s //c:x (the finalizer calls both)
//!   eager a: //a:l1 //a:l1_s; eager b: //b:l //b:x
//!   lazy e, --max_computation_steps=5: "ERROR: no such package 'e': cannot compute package //e:
//!            no such package piece <PackagePieceIdentifier.ForBuildFile pkg=//e>: BUILD file
//!            computation without expanding symbolic macros took 40 computation steps, but
//!            --max_computation_steps=5" (exit 7); in `build -k` the class printed for such a
//!            package is com.google.devtools.build.lib.packages.NoSuchPackageException.

use crate::tests::package_loading_test_case::PackageLoadingTestCase;

fn case(lazy: bool, build_language_options: &[&str]) -> PackageLoadingTestCase {
    let mut t = PackageLoadingTestCase::new();
    if lazy {
        t.set_package_options(|o| {
            o.lazy_macro_expansion_packages =
                blaze_optdefs::command::package_options::LazyMacroExpansionPackages::All;
        });
    }
    if !build_language_options.is_empty() {
        t.set_build_language_options(build_language_options);
    }
    t.scratch_file(
        "a/defs.bzl",
        &[
            "def _sym(name, visibility):",
            "    native.genrule(name = name, outs = [name + \".o\"], cmd = \"touch $@\")",
            "sym = macro(implementation = _sym)",
            "def leg(name):",
            "    sym(name = name + \"_s\")",
            "    n = len(native.existing_rules())",
            "    native.genrule(name = name, outs = [name + \".o\"], cmd = \"echo %d > $@\" % n)",
            "def leg1(name):",
            "    r = native.existing_rule(\"x\")",
            "    native.genrule(name = name, outs = [name + \".o\"], cmd = \"echo %s > $@\" % (r != None))",
            "def _fin(name, visibility):",
            "    n = len(native.existing_rules())",
            "    r = native.existing_rule(\"x\")",
            "    native.genrule(name = name, outs = [name + \".o\"], cmd = \"echo %d %s > $@\" % (n, r != None))",
            "fin = macro(implementation = _fin, finalizer = True)",
        ],
    );
    t.scratch_file(
        "a/BUILD",
        &["load(\"//a:defs.bzl\", \"leg\")", "leg(name = \"l1\")"],
    );
    t.scratch_file(
        "b/BUILD",
        &[
            "load(\"//a:defs.bzl\", \"leg1\")",
            "genrule(name = \"x\", outs = [\"x.o\"], cmd = \"touch $@\")",
            "leg1(name = \"l\")",
        ],
    );
    t.scratch_file(
        "c/BUILD",
        &[
            "load(\"//a:defs.bzl\", \"fin\", \"sym\")",
            "genrule(name = \"x\", outs = [\"x.o\"], cmd = \"touch $@\")",
            "sym(name = \"s\")",
            "fin(name = \"f\")",
        ],
    );
    t.scratch_file(
        "e/BUILD",
        &[
            "load(\"//a:defs.bzl\", \"sym\")",
            "sym(name = \"z\")",
            "x = [i for i in range(30)]",
        ],
    );
    t
}

/// The rule names of `pkg` (what `//pkg:all` names), sorted as `query --output=label` prints them.
fn rule_names(t: &PackageLoadingTestCase, pkg: &str) -> Vec<String> {
    let loaded = t.get_package_without_errors(pkg);
    let mut names: Vec<String> = loaded
        .package
        .get_targets()
        .keys()
        .map(str::to_owned)
        .collect();
    names.retain(|n| loaded.package.get_rule(n).is_some());
    names.sort();
    names
}

fn assert_fails_under_lazy_expansion(pkg: &str, function: &str, line: u32, column: u32) {
    let t = case(true, &[]);
    let loaded = t.get_package(pkg);
    assert!(loaded.package.contains_errors());
    loaded.assert_contains_event(&format!(
        "\tFile \"{bzl}\", line {line}, column {column}, in ",
        bzl = t.workspace_path("a/defs.bzl"),
    ));
    loaded.assert_contains_event(&format!(
        "Error in {function}: under lazy macro expansion, {function}() is supported only in \
         finalizer macros"
    ));
    loaded.assert_contains_event(&format!(
        "cannot compute package //{pkg}: error in top-level package piece defined by //{pkg}:BUILD"
    ));
}

#[test]
fn existing_rules_in_legacy_macro_fails_under_lazy_expansion() {
    assert_fails_under_lazy_expansion("a", "existing_rules", 6, 34);
}

#[test]
fn existing_rule_in_legacy_macro_fails_under_lazy_expansion() {
    assert_fails_under_lazy_expansion("b", "existing_rule", 9, 29);
}

#[test]
fn existing_rules_in_finalizer_under_lazy_expansion() {
    assert_eq!(rule_names(&case(true, &[]), "c"), ["f", "s", "x"]);
}

#[test]
fn existing_rules_in_legacy_macro_without_lazy_expansion() {
    let t = case(false, &[]);
    assert_eq!(rule_names(&t, "a"), ["l1", "l1_s"]);
    assert_eq!(rule_names(&t, "b"), ["l", "x"]);
}

#[test]
fn max_computation_steps_of_a_package_piece() {
    let t = case(true, &["--max_computation_steps=5"]);
    let exception = t.get_package_exception("e");
    assert_eq!(
        exception.get_message(),
        "no such package 'e': cannot compute package //e: no such package piece \
         <PackagePieceIdentifier.ForBuildFile pkg=//e>: BUILD file computation without expanding \
         symbolic macros took 40 computation steps, but --max_computation_steps=5"
    );
    assert_eq!(
        exception.kind().java_class_name(),
        "com.google.devtools.build.lib.packages.NoSuchPackageException"
    );
}
