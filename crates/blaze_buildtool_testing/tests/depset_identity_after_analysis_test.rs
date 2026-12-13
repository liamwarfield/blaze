//! A depset made from a native set during analysis equals the depset of the same set made after
//! analysis (`cquery --output=starlark`: `providers(target)` runs once analysis is over). Java:
//! `Depset.equals` is `set.equals(other.set)` and a `Depset` made again from a `NestedSet` wraps
//! the same children, so both are equal whenever they are made. Review finding N-1
//! (docs/reviews/2026-12-12-performance-commits-recheck.md).
//!
//! Expected output from the oracle (Bazel 9.3.2), the same workspace and queries:
//! `~/.cache/blaze/work/ea-8/dsid-oracle` (BUILD, r.bzl), `dsid-oracle.txt`
//! (`~/.cache/blaze/work/ea-8/dsid-run.sh`).
//!
//! The `kept_graph_*` tests run the commands of one server in sequence (review finding N-1b,
//! docs/reviews/2026-12-12-performance-commits-recheck2.md): a depset kept in the graph by an
//! earlier command equals the depset of the same set made in a later one. Expected output from
//! the oracle, the reviewer's workspace and command sequence:
//! `~/.cache/blaze/work/review-n1-recheck2/` (`ws-o`, `probe.sh`, `out-o.txt`).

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

const RES_EXPR: &str =
    r#"[providers(target)["//:r.bzl%Res"].eq, providers(target)["//:r.bzl%Res"].eq_self]"#;

/// The reviewer's workspace (`ws-o`): `cmp` compares a dependency's kept `MyInfo.f` with
/// `DefaultInfo.files` during its own analysis.
fn kept_graph_workspace() -> BuildIntegrationTestCase {
    let t = BuildIntegrationTestCase::new();
    t.write(
        "r.bzl",
        &[
            r#"MyInfo = provider(fields = ["f"])"#,
            r#"Res = provider(fields = ["eq", "eq_self"])"#,
            "",
            "def _fwd_impl(ctx):",
            "    f = ctx.attr.dep[DefaultInfo].files",
            "    return [DefaultInfo(files = f), MyInfo(f = f)]",
            "",
            r#"fwd = rule(implementation = _fwd_impl, attrs = {"dep": attr.label(allow_files = True)})"#,
            "",
            "def _cmp_impl(ctx):",
            "    return [Res(",
            "        eq = ctx.attr.a[MyInfo].f == ctx.attr.b[DefaultInfo].files,",
            "        eq_self = ctx.attr.a[MyInfo].f == ctx.attr.a[DefaultInfo].files,",
            "    )]",
            "",
            r#"cmp = rule(implementation = _cmp_impl, attrs = {"a": attr.label(), "b": attr.label()})"#,
        ],
    );
    t.write("a.txt", &["a"]);
    t.write("b.txt", &["b"]);
    t.write(
        "BUILD",
        &[
            r#"load(":r.bzl", "cmp", "fwd")"#,
            "",
            r#"filegroup(name = "fg", srcs = ["a.txt", "b.txt"])"#,
            "",
            r#"fwd(name = "fw", dep = ":fg")"#,
            "",
            r#"fwd(name = "fw2", dep = ":fw")"#,
            "",
            r#"cmp(name = "c1", a = ":fw", b = ":fg")"#,
        ],
    );
    t
}

/// `cquery <target> --output=starlark --starlark:expr=<expr> <flags>` on `t`'s runtime: the
/// case's line of `probe.sh`.
fn kept_graph_cquery(
    t: &mut BuildIntegrationTestCase,
    target: &str,
    expr: &str,
    flags: &[&str],
) -> String {
    let expr_arg = format!("--starlark:expr={expr}");
    let mut args = vec![target, "--output=starlark", expr_arg.as_str()];
    args.extend_from_slice(flags);
    let result = t.run_command("cquery", &args).clone();
    assert_eq!(
        result.get_exit_code(),
        blaze_util::exit_code::ExitCode::SUCCESS,
        "{:?}",
        result.get_failure_detail()
    );
    t.out_err().out_as_latin1().trim_end().to_owned()
}

fn kept_graph_run(t: &mut BuildIntegrationTestCase, command: &str, args: &[&str]) {
    let result = t.run_command(command, args).clone();
    assert_eq!(
        result.get_exit_code(),
        blaze_util::exit_code::ExitCode::SUCCESS,
        "{command}: {:?}",
        result.get_failure_detail()
    );
}

/// Cases 1 to 3 of `probe.sh` (one server): `//:fw` twice, then `//:c1` analysed while `//:fw`
/// is kept from the first command. Oracle (`out-o.txt`): `True`, `True`, `[True, True]`.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:559 Depset.equals
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:180 Depset.of
#[test]
fn kept_graph_depset_equals_depset_of_a_later_command() {
    let mut t = kept_graph_workspace();
    let lines = vec![
        kept_graph_cquery(&mut t, "//:fw", MY_INFO_EXPR, &[]),
        kept_graph_cquery(&mut t, "//:fw", MY_INFO_EXPR, &[]),
        kept_graph_cquery(&mut t, "//:c1", RES_EXPR, &[]),
    ];
    assert_eq!(lines, ["True", "True", "[True, True]"]);
}

/// Cases 4 to 9 of `probe.sh` (a new server): `//:c1`, `//:fw` kept from it, `clean`,
/// `--discard_analysis_cache`, `--nokeep_state_after_build`, a `build` of `//:fw2`, then
/// `//:fw2` and `//:c1`. Oracle (`out-o.txt`): every line `True` (`[True, True]` for `//:c1`).
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:559 Depset.equals
#[test]
fn kept_graph_depset_equality_across_clean_discard_and_build() {
    let mut t = kept_graph_workspace();
    let mut lines = Vec::new();
    // 4, 5
    lines.push(kept_graph_cquery(&mut t, "//:c1", RES_EXPR, &[]));
    lines.push(kept_graph_cquery(&mut t, "//:fw", MY_INFO_EXPR, &[]));
    // 6
    kept_graph_run(&mut t, "clean", &[]);
    lines.push(kept_graph_cquery(&mut t, "//:fw", MY_INFO_EXPR, &[]));
    // 7a to 7d
    lines.push(kept_graph_cquery(
        &mut t,
        "//:fw",
        MY_INFO_EXPR,
        &["--discard_analysis_cache"],
    ));
    lines.push(kept_graph_cquery(&mut t, "//:fw", MY_INFO_EXPR, &[]));
    lines.push(kept_graph_cquery(
        &mut t,
        "//:fw",
        MY_INFO_EXPR,
        &["--nokeep_state_after_build"],
    ));
    lines.push(kept_graph_cquery(&mut t, "//:fw", MY_INFO_EXPR, &[]));
    // 8, 9
    kept_graph_run(&mut t, "build", &["//:fw2"]);
    lines.push(kept_graph_cquery(&mut t, "//:fw2", MY_INFO_EXPR, &[]));
    lines.push(kept_graph_cquery(&mut t, "//:c1", RES_EXPR, &[]));
    assert_eq!(
        lines,
        [
            "[True, True]", // 4
            "True",         // 5
            "True",         // 6
            "True",         // 7a
            "True",         // 7b
            "True",         // 7c
            "True",         // 7d
            "True",         // 8
            "[True, True]", // 9
        ]
    );
}

/// An `OutputGroupInfo` kept as a dict key in a provider of the graph is found in a later command,
/// by itself and by an equal `OutputGroupInfo` of the same depset. Java: `isImmutable()` (hashable,
/// OutputGroupInfo.java:317), `StructImpl.equals`/`hashCode` over the groups' depsets, whose
/// equality and hash are the identity of their nested set (Depset.java:553-560). Expected output
/// from the oracle: `~/.cache/blaze/work/ea-8/ogh-oracle.txt` (`ogh-run.sh`, workspace `ogh-oracle`).
// Java: com/google/devtools/build/lib/packages/StructImpl.java:122 StructImpl.hashCode
// Java: com/google/devtools/build/lib/packages/StructImpl.java:98 StructImpl.equals
#[test]
fn kept_graph_output_group_info_in_a_kept_dict() {
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "r.bzl",
        &[
            r#"Holder = provider(fields = ["og", "og2", "d"])"#,
            "",
            "def _og_impl(ctx):",
            "    files = depset(ctx.files.srcs)",
            "    og = OutputGroupInfo(g = files)",
            "    og2 = OutputGroupInfo(g = files)",
            "    return [Holder(og = og, og2 = og2, d = {og: True})]",
            "",
            r#"ogr = rule(implementation = _og_impl, attrs = {"srcs": attr.label_list(allow_files = True)})"#,
        ],
    );
    t.write("a.txt", &["a"]);
    t.write("b.txt", &["b"]);
    t.write(
        "BUILD",
        &[
            r#"load(":r.bzl", "ogr")"#,
            "",
            r#"ogr(name = "o", srcs = ["a.txt", "b.txt"])"#,
        ],
    );
    let h = r#"providers(target)["//:r.bzl%Holder"]"#;
    let expr = format!(
        "[{h}.og in {h}.d, {h}.og2 in {h}.d, {h}.og == {h}.og2, {{{h}.og2: 1}}.get({h}.og, 0)]"
    );
    let lines = vec![
        kept_graph_cquery(&mut t, "//:o", &expr, &[]),
        kept_graph_cquery(&mut t, "//:o", &expr, &[]),
    ];
    assert_eq!(lines, ["[True, True, True, 1]", "[True, True, True, 1]"]);
}
