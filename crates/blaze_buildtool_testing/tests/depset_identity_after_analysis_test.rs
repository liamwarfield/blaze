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
/// On the old per-command memo the second statement prints `False` and the third
/// `[False, False]`
/// (`t.run_command` runs `BlazeCommandDispatcher.exec`, which calls `build_arena::end_command`
/// after each command, dispatcher.rs:341; run of 2026-12-12 23:05,
/// `~/.cache/blaze/work/ea-8/e-tests-before.log`).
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
/// On the old per-command memo lines 5, 7a, 7c and 8 print `False` and line 9 `[False, False]`
/// (`t.run_command` runs `BlazeCommandDispatcher.exec`, which calls `build_arena::end_command`
/// after each command, dispatcher.rs:341; run of 2026-12-12 23:05,
/// `~/.cache/blaze/work/ea-8/e-tests-before.log`).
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
/// On the old per-command memo the second statement prints `[False, False, True, 1]` (`og in d`
/// and `og2 in d` fail)
/// (`t.run_command` runs `BlazeCommandDispatcher.exec`, which calls `build_arena::end_command`
/// after each command, dispatcher.rs:341; run of 2026-12-12 23:05,
/// `~/.cache/blaze/work/ea-8/e-tests-before.log`).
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

/// The workspace of review findings N-4 and N-5
/// (docs/reviews/2026-12-12-performance-commits-recheck3.md): `//:p` puts depsets made in Starlark into `OutputGroupInfo` and compares what the holder hands
/// back (`n4`: one converted before it is hashed, one hashed before it is converted), and makes
/// depsets of another order over one array (`n5`); `//:c` compares, in a later command, the kept
/// `OutputGroupInfo` group with the kept depset. Expected output from the oracle, the same
/// workspace and command sequence: `~/.cache/blaze/work/ea-8/n45t-oracle` (BUILD, r.bzl),
/// `n45t-oracle.txt` (`n45t-run.sh`).
fn starlark_depset_workspace() -> BuildIntegrationTestCase {
    let t = BuildIntegrationTestCase::new();
    t.write(
        "r.bzl",
        &[
            r#"Res = provider(fields = ["d", "og2", "n4", "n5"])"#,
            r#"CRes = provider(fields = ["c"])"#,
            "",
            "def _p_impl(ctx):",
            "    d = depset(ctx.files.srcs)",
            "    og = OutputGroupInfo(g = d)",
            "    h = depset(ctx.files.srcs)",
            "    k = {h: 1}",
            "    ogh = OutputGroupInfo(g = h)",
            r#"    s = depset(["a", "b"])"#,
            r#"    e = depset(transitive = [s], order = "postorder")"#,
            r#"    f2 = depset(transitive = [d], order = "postorder")"#,
            "    og2 = OutputGroupInfo(g1 = d, g2 = f2)",
            "    n4 = [og.g == d, {d: 1}.get(og.g, 0), ogh.g == h, k.get(ogh.g, 0)]",
            "    n5 = [s == e, d == f2, og2.g1 == og2.g2, str(og2.g2)]",
            "    return [og, Res(d = d, og2 = og2, n4 = n4, n5 = n5)]",
            "",
            r#"p = rule(implementation = _p_impl, attrs = {"srcs": attr.label_list(allow_files = True)})"#,
            "",
            "def _c_impl(ctx):",
            "    g = ctx.attr.dep[OutputGroupInfo].g",
            "    d = ctx.attr.dep[Res].d",
            "    return [CRes(c = [g == d, {d: 1}.get(g, 0)])]",
            "",
            r#"c = rule(implementation = _c_impl, attrs = {"dep": attr.label()})"#,
        ],
    );
    t.write("a.txt", &["a"]);
    t.write("b.txt", &["b"]);
    t.write(
        "BUILD",
        &[
            r#"load(":r.bzl", "c", "p")"#,
            "",
            r#"p(name = "p", srcs = ["a.txt", "b.txt"])"#,
            "",
            r#"c(name = "c", dep = ":p")"#,
        ],
    );
    t
}

/// The lines of `n45t-run.sh`: per command, `//:p`'s `n4` and `n5` expressions, twice, then
/// `//:c`'s, on one runtime.
fn starlark_depset_lines(t: &mut BuildIntegrationTestCase) -> Vec<String> {
    let p = "providers(target)";
    let r = format!(r#"{p}["//:r.bzl%Res"]"#);
    let n4 = format!(
        r#"[{p}["OutputGroupInfo"].g == {r}.d, {{{r}.d: 1}}.get({p}["OutputGroupInfo"].g, 0), {r}.n4]"#
    );
    let n5 = format!("[{r}.og2.g1 == {r}.og2.g2, str({r}.og2.g2), {r}.n5]");
    let c = format!(r#"{p}["//:r.bzl%CRes"].c"#);
    let mut lines = Vec::new();
    for _ in 0..2 {
        lines.push(kept_graph_cquery(t, "//:p", &n4, &[]));
        lines.push(kept_graph_cquery(t, "//:p", &n5, &[]));
    }
    lines.push(kept_graph_cquery(t, "//:c", &c, &[]));
    lines
}

/// N-4: a depset made in Starlark and the depset a native holder (`OutputGroupInfo`) hands back
/// for its set are one identity, in the rule, after analysis and in a later command; also when
/// the depset was hashed before it was converted. Oracle (`n45t-oracle.txt`): `[True, 1, [True,
/// 1, True, 1]]` in both commands, `[True, 1]` for `//:c`.
/// Before the repair (identity of the children array) every statement is `False` or `0`:
/// `[False, 0, [False, 0, False, 0]]` in both commands and `[False, 0]` for `//:c`, because the
/// holder's depset was a new node over an array of its own (run of 2026-12-13 00:40).
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:559 Depset.equals
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:207 Depset.getSet
// Java: com/google/devtools/build/lib/analysis/OutputGroupInfo.java:342 OutputGroupInfo.getValue
#[test]
fn starlark_depset_equals_its_set_handed_back_by_a_native_holder() {
    let mut t = starlark_depset_workspace();
    let lines = starlark_depset_lines(&mut t);
    assert_eq!(
        [&lines[0], &lines[2], &lines[4]],
        [
            "[True, 1, [True, 1, True, 1]]",
            "[True, 1, [True, 1, True, 1]]",
            "[True, 1]"
        ]
    );
}

/// N-5: a depset of another order over the same array is another set (Java: a new `NestedSet`
/// object that shares the children array, NestedSet.java:253-256), in Starlark and when a native
/// holder hands it back; that depset keeps its own order. Oracle (`n45t-oracle.txt`), both
/// commands: `[False, "depset([<source file a.txt>, <source file b.txt>], order = \"postorder\")",
/// [False, False, False, "depset([...], order = \"postorder\")"]]`.
/// Before the repair every comparison is `True` and both `str` lines lose
/// `order = \"postorder\"`: the two sets shared one array, and the holder handed back the first
/// set's depset (run of 2026-12-13 00:40).
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:559 Depset.equals
// Java: com/google/devtools/build/lib/collect/nestedset/NestedSetBuilder.java:192 NestedSetBuilder.buildInternal
#[test]
fn depset_of_another_order_over_one_array_is_another_set() {
    let mut t = starlark_depset_workspace();
    let lines = starlark_depset_lines(&mut t);
    let n5 = r#"[False, "depset([<source file a.txt>, <source file b.txt>], order = \"postorder\")", [False, False, False, "depset([<source file a.txt>, <source file b.txt>], order = \"postorder\")"]]"#;
    assert_eq!([&lines[1], &lines[3]], [n5, n5]);
}

/// The workspace of the depset reviewer's probe of 2026-12-13 (fourth re-check,
/// docs/reviews/2026-12-13-performance-commits-recheck4.md): `r.bzl` verbatim from
/// `~/.cache/blaze/work/review-performance-commits-57e/`, whose `oracle.txt` (Bazel 9.3.2, one
/// `cquery //:q --output=starlark` of `providers(target)["//:r.bzl%Res"].r`) gives the expected
/// lines.
fn review_probe_workspace() -> BuildIntegrationTestCase {
    let t = BuildIntegrationTestCase::new();
    t.write(
        "r.bzl",
        &[
            r#"Res = provider(fields = ["r"])"#,
            r#""#,
            r#"def _q_impl(ctx):"#,
            r#"    # A: a third set over d's array, of d's own order, reached through another order."#,
            r#"    d = depset(ctx.files.srcs)"#,
            r#"    e = depset(transitive = [d], order = "postorder")"#,
            r#"    g = depset(transitive = [e])"#,
            r#"    a0 = [g == d, g == e]"#,
            r#"    og = OutputGroupInfo(a = d, b = g)"#,
            r#"    a1 = [g == d, og.a == og.b, og.a == d, og.b == g, {d: 1}.get(g, 0)]"#,
            r#""#,
            r#"    # B: the same, the third set hashed before it is converted."#,
            r#"    d2 = depset(ctx.files.srcs)"#,
            r#"    e2 = depset(transitive = [d2], order = "postorder")"#,
            r#"    g2 = depset(transitive = [e2])"#,
            r#"    k = {g2: 1}"#,
            r#"    og2 = OutputGroupInfo(a = d2, b = g2)"#,
            r#"    b1 = [g2 == d2, og2.a == d2, og2.b == g2, og2.a == og2.b, k.get(og2.b, 0), k.get(og2.a, 0), {d2: 1}.get(og2.a, 0)]"#,
            r#""#,
            r#"    # C: typed order, through the default order and back."#,
            r#"    d3 = depset(ctx.files.srcs, order = "postorder")"#,
            r#"    e3 = depset(transitive = [d3])"#,
            r#"    g3 = depset(transitive = [e3], order = "postorder")"#,
            r#"    og3 = OutputGroupInfo(a = d3, b = g3)"#,
            r#"    c1 = [g3 == d3, og3.a == og3.b, og3.a == d3, og3.b == g3]"#,
            r#""#,
            r#"    # E: a depset converted for Args and for a holder."#,
            r#"    d4 = depset(ctx.files.srcs)"#,
            r#"    args = ctx.actions.args()"#,
            r#"    args.add_all(d4)"#,
            r#"    out = ctx.actions.declare_file(ctx.label.name + ".out")"#,
            r#"    ctx.actions.run_shell(outputs = [out], inputs = d4, arguments = [args], command = "touch " + out.path)"#,
            r#"    og4 = OutputGroupInfo(a = d4)"#,
            r#"    e1 = [og4.a == d4, {d4: 1}.get(og4.a, 0)]"#,
            r#""#,
            r#"    # F: empty sets."#,
            r#"    f1 = ["#,
            r#"        depset() == depset(),"#,
            r#"        depset(order = "postorder") == depset(),"#,
            r#"        OutputGroupInfo(a = depset()).a == depset(),"#,
            r#"        OutputGroupInfo(a = depset(order = "postorder")).a == depset(),"#,
            r#"        OutputGroupInfo(a = depset(order = "postorder")).a == depset(order = "postorder"),"#,
            r#"        {depset(): 1}.get(depset(), 0),"#,
            r#"    ]"#,
            r#"    return [DefaultInfo(files = depset([out])), Res(r = [a0, a1, b1, c1, e1, f1])]"#,
            r#""#,
            r#"q = rule(implementation = _q_impl, attrs = {"srcs": attr.label_list(allow_files = True)})"#,
        ],
    );
    t.write("a.txt", &["a"]);
    t.write("b.txt", &["b"]);
    t.write(
        "BUILD",
        &[
            r#"load(":r.bzl", "q")"#,
            "",
            r#"q(name = "q", srcs = ["a.txt", "b.txt"])"#,
        ],
    );
    t
}

/// Element `index` of the probe's result list `r` (`a0, a1, b1, c1, e1, f1`).
fn review_probe_line(t: &mut BuildIntegrationTestCase, index: usize) -> String {
    let expr = format!(r#"providers(target)["//:r.bzl%Res"].r[{index}]"#);
    kept_graph_cquery(t, "//:q", &expr, &[])
}

/// N-7: an `OutputGroupInfo` whose groups are all empty hands back the stable-order empty set
/// (Java `EmptyFiles.getOutputGroup` returns `EMPTY_FILES`) for a group given an empty set of
/// another order. Oracle (`oracle.txt`, `f1`): `[True, False, True, True, False, 1]`.
/// Before the repair: `[True, False, True, False, True, 1]` (the stored postorder empty set came
/// back; reviewer's `blaze.txt` at f4e0f01b).
// Java: com/google/devtools/build/lib/analysis/OutputGroupInfo.java:286 OutputGroupInfo.createInternal
// Java: com/google/devtools/build/lib/analysis/OutputGroupInfo.java:375 OutputGroupInfo.EmptyFiles.getOutputGroup
#[test]
fn output_group_info_of_empty_groups_hands_back_the_stable_order_empty_set() {
    let mut t = review_probe_workspace();
    assert_eq!(
        review_probe_line(&mut t, 5),
        "[True, False, True, True, False, 1]"
    );
}

/// N-6, case A: a depset of `d`'s order over `d`'s array, reached through another order, is a
/// set of its own (Java: `new NestedSet` when it was made, NestedSetBuilder.java:203), before and
/// after the depsets are converted for a native holder. Oracle (`oracle.txt`, `a0` and `a1`):
/// `[False, False]`, `[False, False, True, True, 0]`. Before the repair `a1` was
/// `[True, True, True, True, 1]` (the conversion returned `d`'s set; reviewer's `blaze.txt` at
/// f4e0f01b).
// Java: com/google/devtools/build/lib/collect/nestedset/NestedSetBuilder.java:203 NestedSetBuilder.buildInternal
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:559 Depset.equals
#[test]
fn depset_of_one_order_over_another_depsets_array_is_its_own_set() {
    let mut t = review_probe_workspace();
    assert_eq!(review_probe_line(&mut t, 0), "[False, False]");
    assert_eq!(
        review_probe_line(&mut t, 1),
        "[False, False, True, True, 0]"
    );
}

/// N-6, case B: the same, the third depset hashed before it is converted: one set keeps one
/// identity. Oracle (`oracle.txt`, `b1`): `[False, True, True, False, 1, 0, 1]`. Before the
/// repair: `[False, False, True, True, 1, 1, 0]`.
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:554 Depset.hashCode
#[test]
fn depset_hashed_before_conversion_keeps_one_identity() {
    let mut t = review_probe_workspace();
    assert_eq!(
        review_probe_line(&mut t, 2),
        "[False, True, True, False, 1, 0, 1]"
    );
}

/// N-6, case C: a postorder depset through the default order and back. Oracle (`oracle.txt`,
/// `c1`): `[False, False, True, True]`. Before the repair: `[True, True, True, True]`.
// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:253 NestedSet.<init>
#[test]
fn typed_order_through_the_default_order_and_back_is_another_set() {
    let mut t = review_probe_workspace();
    assert_eq!(review_probe_line(&mut t, 3), "[False, False, True, True]");
}

/// A depset given to `Args.add_all`, to an action's inputs and to a holder is one identity.
/// Oracle (`oracle.txt`, `e1`): `[True, 1]` (also Blaze before the repair).
// Java: com/google/devtools/build/lib/collect/nestedset/Depset.java:207 Depset.getSet
#[test]
fn depset_converted_for_args_and_a_holder_is_one_identity() {
    let mut t = review_probe_workspace();
    assert_eq!(review_probe_line(&mut t, 4), "[True, 1]");
}

/// The workspace of the probe for depset re-check 5's N-9 and N-10
/// (docs/reviews/2026-12-13-performance-commits-recheck5.md): `r.bzl` and `BUILD` verbatim from
/// `~/.cache/blaze/work/ea-8/n9-oracle/ws/`, whose `oracle.txt` (Bazel 9.3.2) gives the expected
/// lines below.
fn n9_probe_workspace() -> BuildIntegrationTestCase {
    let t = BuildIntegrationTestCase::new();
    t.write(
        "r.bzl",
        &[
            r#"def _n9_impl(ctx):"#,
            r#"    d = depset(ctx.files.srcs)"#,
            r#"    e = depset(transitive = [d], order = "postorder")"#,
            r#"    z = depset(transitive = [d, e])"#,
            r#"    out = ctx.actions.declare_file(ctx.label.name + ".out")"#,
            r#"    args = ctx.actions.args()"#,
            r#"    args.add_all(z)"#,
            r#"    ctx.actions.run_shell("#,
            r#"        inputs = z,"#,
            r#"        outputs = [out],"#,
            r#"        arguments = [args],"#,
            r#"        command = "touch " + out.path,"#,
            r#"        mnemonic = "NineProbe","#,
            r#"    )"#,
            r#"    return [DefaultInfo(files = depset([out]))]"#,
            r#""#,
            r#"n9 = rule(_n9_impl, attrs = {"srcs": attr.label_list(allow_files = True)})"#,
            r#""#,
            r#"def _n10_impl(ctx):"#,
            r#"    x = depset(ctx.files.srcs, order = "preorder")"#,
            r#"    y = depset(transitive = [x])"#,
            r#"    z = depset(transitive = [y], order = "postorder")"#,
            r#"    return [DefaultInfo(files = z)]"#,
            r#""#,
            r#"n10 = rule(_n10_impl, attrs = {"srcs": attr.label_list(allow_files = True)})"#,
        ],
    );
    t.write("a.txt", &["a"]);
    t.write("b.txt", &["b"]);
    t.write(
        "BUILD",
        &[
            r#"load(":r.bzl", "n10", "n9")"#,
            r#""#,
            r#"n9(name = "n9", srcs = ["a.txt", "b.txt"])"#,
            r#""#,
            r#"n10(name = "n10", srcs = ["a.txt", "b.txt"])"#,
        ],
    );
    t
}

/// `<command> --color=no --curses=no [extra...] <target>` with the shared repository cache: its
/// stdout, after asserting success.
fn n9_dispatch(
    t: &mut BuildIntegrationTestCase,
    command: &str,
    extra: &[&str],
    target: &str,
) -> String {
    let repository_cache = format!(
        "--repository_cache={}/.cache/blaze/repo-cache",
        std::env::var("HOME").expect("HOME")
    );
    let mut args = vec![
        command,
        repository_cache.as_str(),
        "--color=no",
        "--curses=no",
    ];
    args.extend_from_slice(extra);
    args.push(target);
    let result = t.dispatch(&args).clone();
    assert!(result.is_success(), "{:?}", result.get_failure_detail());
    t.out_err().out_as_latin1()
}

/// N-9: `z = depset(transitive = [d, e])`, `e` another order over `d`'s array, is the set of
/// children `[A, A]` (NestedSet.java:236). aquery prints it as its own set over `A`'s set, and the
/// action key digests it. Oracle (`oracle.txt`): set 1 `{"transitiveDepSetIds": [2]}` over set 2
/// `{"directArtifactIds": [1, 2]}`, `ActionKey: 63f6f8f9...`. Before the repair the action's
/// input set was `A` itself (one set).
// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:236 NestedSet.<init>
#[test]
fn depset_holding_one_array_twice_is_its_own_set_in_aquery() {
    let mut t = n9_probe_workspace();
    let json = n9_dispatch(&mut t, "aquery", &["--output=jsonproto"], "//:n9");
    let start = json.find("\"depSetOfFiles\": [").expect("depSetOfFiles");
    let end = start + json[start..].find("\n  }],").expect("end of depSetOfFiles");
    assert_eq!(
        &json[start..end],
        "\"depSetOfFiles\": [{\n    \"id\": 2,\n    \"directArtifactIds\": [1, 2]\n  }, {\n    \"id\": 1,\n    \"transitiveDepSetIds\": [2]"
    );
    assert!(json.contains("\"inputDepSetIds\": [1],"), "{json}");
    let text = n9_dispatch(&mut t, "aquery", &["--output=text"], "//:n9");
    assert!(
        text.contains(
            "  ActionKey: 63f6f8f904cfb761451ac97b503a0d614e245631606b82231100c751fb6cae85\n"
        ),
        "{text}"
    );
}

/// N-10: `z` (postorder) over the array of `x` (preorder) through `y` (default order) builds:
/// `depset()` checks only its direct transitive members (Order.java:185-187). Oracle
/// (`oracle.txt`): `build //:n10` exits 0. Before the repair the conversion for `DefaultInfo`
/// panicked ("Order mismatch: preorder != postorder").
// Java: com/google/devtools/build/lib/collect/nestedset/NestedSet.java:253 NestedSet.<init>
#[test]
fn depset_over_the_array_of_an_incompatible_order_builds() {
    let mut t = n9_probe_workspace();
    n9_dispatch(&mut t, "build", &[], "//:n10");
}
