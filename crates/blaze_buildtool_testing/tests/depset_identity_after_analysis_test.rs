//! A depset made from a native set during analysis equals the depset of the same set made after
//! analysis (`cquery --output=starlark`: `providers(target)` runs once analysis is over). Java:
//! `Depset.equals` is `set.equals(other.set)` and a `Depset` made again from a `NestedSet` wraps
//! the same children, so both are equal whenever they are made. Review finding N-1
//! (docs/reviews/2026-12-12-performance-commits-recheck.md).
//!
//! Expected output from the oracle (Bazel 9.3.2), the same workspace and queries:
//! `~/.cache/blaze/work/ea-8/dsid-oracle` (BUILD, r.bzl), `dsid-oracle.txt`
//! (`~/.cache/blaze/work/ea-8/dsid-run.sh`).

use blaze_buildtool_testing::BuildIntegrationTestCase;

const MY_INFO_EXPR: &str =
    r#"providers(target)["DefaultInfo"].files == providers(target)["//:r.bzl%MyInfo"].f"#;
const DEFAULT_INFO_EXPR: &str =
    r#"providers(target)["DefaultInfo"].files == providers(target)["DefaultInfo"].files"#;

fn cquery_starlark(target: &str, expr: &str) -> String {
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "r.bzl",
        &[
            r#"MyInfo = provider(fields = ["f"])"#,
            "",
            "def _fwd_impl(ctx):",
            "    f = ctx.attr.dep[DefaultInfo].files",
            "    return [DefaultInfo(files = f), MyInfo(f = f)]",
            "",
            r#"fwd = rule(implementation = _fwd_impl, attrs = {"dep": attr.label(allow_files = True)})"#,
        ],
    );
    t.write("a.txt", &["a"]);
    t.write("b.txt", &["b"]);
    t.write(
        "BUILD",
        &[
            r#"load(":r.bzl", "fwd")"#,
            "",
            r#"filegroup(name = "fg", srcs = ["a.txt", "b.txt"])"#,
            "",
            r#"fwd(name = "fw", dep = ":fg")"#,
            "",
            r#"fwd(name = "fw2", dep = ":fw")"#,
        ],
    );
    let expr_arg = format!("--starlark:expr={expr}");
    let result = t
        .run_command("cquery", &[target, "--output=starlark", &expr_arg])
        .clone();
    assert_eq!(
        result.get_exit_code(),
        blaze_util::exit_code::ExitCode::SUCCESS,
        "{:?}",
        result.get_failure_detail()
    );
    t.out_err().out_as_latin1()
}

/// `MyInfo.f` holds the depset the rule got during analysis; `DefaultInfo.files` is converted
/// again from the provider's native set by `providers(target)`.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:559 Depset.equals
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:180 Depset.of
#[test]
fn depset_from_analysis_equals_depset_of_the_same_set_after_analysis() {
    assert_eq!(cquery_starlark("//:fw", MY_INFO_EXPR), "True\n");
}

/// The same through two forwarding rules (`//:fw2` forwards `//:fw`'s `DefaultInfo.files`).
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:559 Depset.equals
#[test]
fn depset_from_analysis_equals_depset_after_analysis_through_two_rules() {
    assert_eq!(cquery_starlark("//:fw2", MY_INFO_EXPR), "True\n");
}

/// Two conversions that are both after analysis.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:559 Depset.equals
#[test]
fn two_depsets_of_the_same_set_after_analysis_are_equal() {
    assert_eq!(cquery_starlark("//:fg", DEFAULT_INFO_EXPR), "True\n");
}
