//! The order of an action's environment in one server after an edit that only reorders it
//! (review finding N-1, docs/reviews/2026-12-12-performance-rest-recheck.md, series A and B).
//!
//! Java: the weak interners (`ActionEnvironment.create`, ActionEnvironment.java:52-72;
//! `SpawnAction.Builder.setEnvironment`, SpawnAction.java:891-900) give an equal environment the
//! instance still in the table, so the re-analysed action gets the first order and its key does
//! not change.
//!
//! Root's ruling (2026-12-12): both sides delete the dirtied nodes before re-analysis on aquery
//! (AqueryCommand.java:84 → QueryCommandUtils.java:77-83 `evaluator.delete`), so the old order
//! survives in Java only in the weak interner entry, until the collector runs; Blaze collects
//! such entries only at the ports of Java's explicit `System.gc()` calls
//! (`blaze_util::system_gc`).
//!
//! Expected keys from the oracle (Bazel 9.3.2, `aquery --output=text`, one server per series):
//! `~/.cache/blaze/work/review-rest-recheck/out/oracle.{step1,step2,step3,step4,keep1,keep2}.stdout`,
//! workspace `~/.cache/blaze/work/review-rest-recheck/ws-oracle`.

use std::collections::BTreeMap;

use blaze_buildtool_testing::BuildIntegrationTestCase;

/// `defs.v1.bzl`'s environment.
const ENV_V1: &str = r#"_ENV = {"ZED": "1", "ALPHA": "2", "MID": "3"}"#;
/// `defs.v2.bzl`: the same entries in another order (the only line that differs).
const ENV_V2: &str = r#"_ENV = {"ALPHA": "2", "MID": "3", "ZED": "1"}"#;

const P1: &str = "ba5af201d019c73f20d03b97ce452dc829cd5557d74395d38c692d7029b781ff";
const P2: &str = "36fb13af8dc0b8909a2d65cb0549f2eb0f2d0c2c9914edd284cda0fcaa828670";
/// `//:t` with the v1 order (series A steps 1 and 2, series B keep1 and keep2).
const T_ENVF_V1: &str = "032686cc629a1eb7bea51d9548395866f70fa9f2d2f28362c8404bdef191773c";
const T_ENVD_V1: &str = "b9b7895578838f32c58857212a111c891650b15c4a86de97cb3c9d3c93e47dce";
/// `//:t` with the v2 order in a fresh server (series A step 4).
const T_ENVF_V2: &str = "668a13c2b4688d5fc715c9d85f9a14149d5024dace1d926a545da723bf9d3cc4";
const T_ENVD_V2: &str = "98404edc748cac44573df2c1f90b46068cb9988f8a782ac1687ab03f72a665f8";
/// `//:keep` (series B, `keep.bzl` with the v1 order, never edited).
const KEEP_ENVF: &str = "5d69e098cfb2d1574e58f845874e98a0474c68b6dea03fabd4b9c4789678c008";
const KEEP_ENVD: &str = "00a964e85ce36c5b2938364c72a64699ea7d57521e545e37077eb4837c2006c1";

/// `//:t` after `clean` (series C step 3), from the oracle
/// (~/.cache/blaze/work/debugger-fix/gc-probe/run.sh, step c3).
const T_ENVF_CLEAN: &str = "668a13c2b4688d5fc715c9d85f9a14149d5024dace1d926a545da723bf9d3cc4";
const T_ENVD_CLEAN: &str = "98404edc748cac44573df2c1f90b46068cb9988f8a782ac1687ab03f72a665f8";
/// `//:t` after the evaluator resets (series R step 3, after `build --nobuild
/// --notrack_incremental_state` that followed a command that kept state), from the oracle (step
/// r3).
const T_ENVF_RESET: &str = "668a13c2b4688d5fc715c9d85f9a14149d5024dace1d926a545da723bf9d3cc4";
const T_ENVD_RESET: &str = "98404edc748cac44573df2c1f90b46068cb9988f8a782ac1687ab03f72a665f8";

/// Review N-5 (`n5.bzl`): `//:t` (Envf, `env = {"PATH": ..., "A": "1"}`) with
/// `--action_env=A=1`, whose configuration environment `{A, PATH}` is equal to it: the
/// configuration's order (series D, series E step 4), from the oracle
/// (~/.cache/blaze/work/debugger-fix/n5/run.sh, out/oracle.keys, steps d and e4).
const N5_T_ENVF_CONFIG_ORDER: &str =
    "d55e1983a960714122075693d8c31f933152b90c45e226da02564f8da008678d";
/// The same without `--action_env` (the environments differ: the rule's own order), step d0.
const N5_T_ENVF_OWN_ORDER: &str =
    "986d95ad8c93784724612cc7438b8bd37637140844458226d52ab054fd20ae30";
/// `//:d` (Envd, the default environment) with `--action_env=A=1`, series E step 1 (step e1).
const N5_D_ENVD: &str = "64dd8c2e30b03ac16526f9ac989a9d3e1d4c444682a827ffa6be63aa7e79137f";

/// The probe's rule file with the environment line `env` (`defs.bzl`, or `keep.bzl` with the
/// rule named `keep_envs`).
fn rules(env: &str, envs_rule: &str) -> Vec<String> {
    let mut lines: Vec<String> = vec![
        env,
        "",
        "def _impl(ctx):",
        "    outs = []",
        r#"    for name, dflt in [("f", False), ("d", True)]:"#,
        r#"        o = ctx.actions.declare_file(ctx.label.name + "." + name)"#,
        "        ctx.actions.run_shell(",
        "            outputs = [o],",
        r#"            command = "env > $1","#,
        "            arguments = [o.path],",
        "            env = _ENV,",
        "            use_default_shell_env = dflt,",
        r#"            mnemonic = "Env" + name,"#,
        "        )",
        "        outs.append(o)",
        "    return [DefaultInfo(files = depset(outs))]",
        "",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    lines.push(format!("{envs_rule} = rule(implementation = _impl)"));
    lines.extend(
        [
            "",
            "def _one(ctx):",
            r#"    o = ctx.actions.declare_file(ctx.label.name + ".o")"#,
            r#"    ctx.actions.run_shell(outputs = [o], command = "touch $1", arguments = [o.path], mnemonic = "Props")"#,
            "    return [DefaultInfo(files = depset([o]))]",
            "",
            "one = rule(implementation = _one)",
        ]
        .into_iter()
        .map(str::to_owned),
    );
    lines
}

fn write_lines(t: &BuildIntegrationTestCase, path: &str, lines: &[String]) {
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    t.write(path, &refs);
}

/// The probe's `BUILD.bazel`, with `keep_envs(name = "keep")` for series B.
fn write_build(t: &BuildIntegrationTestCase, with_keep: bool) {
    let mut lines = vec![r#"load(":defs.bzl", "one", "envs")"#];
    if with_keep {
        lines.push(r#"load(":keep.bzl", "keep_envs")"#);
    }
    lines.push(r#"one(name = "p1", exec_properties = {"zed": "1", "alpha": "2"})"#);
    lines.push(r#"one(name = "p2", exec_properties = {"alpha": "2", "zed": "1"})"#);
    lines.push(r#"envs(name = "t")"#);
    if with_keep {
        lines.push(r#"keep_envs(name = "keep")"#);
    }
    t.write("BUILD.bazel", &lines);
}

/// Review N-5's rule file (`n5.bzl`): `envs` with an `env` of `{PATH, A}` (Envf), or the
/// default environment with `dflt = True` (Envd).
fn write_n5(t: &BuildIntegrationTestCase, build: &[&str]) {
    t.write(
        "n5.bzl",
        &[
            "def _impl(ctx):",
            r#"    o = ctx.actions.declare_file(ctx.label.name + ".out")"#,
            "    if ctx.attr.dflt:",
            r#"        ctx.actions.run_shell(outputs = [o], command = "env > $1", arguments = [o.path], use_default_shell_env = True, mnemonic = "Envd")"#,
            "    else:",
            r#"        ctx.actions.run_shell(outputs = [o], command = "env > $1", arguments = [o.path], env = {"PATH": "/bin:/usr/bin:/usr/local/bin", "A": "1"}, mnemonic = "Envf")"#,
            "    return [DefaultInfo(files = depset([o]))]",
            "",
            r#"envs = rule(implementation = _impl, attrs = {"dflt": attr.bool()})"#,
        ],
    );
    t.write("BUILD.bazel", build);
}

/// A fresh server in place of `old`: `old` is dropped, the new fixture's runtime replaces the
/// last runtime `BugReport.setRuntime` holds (the old server's last holder), then `system_gc()`.
fn fresh_server(old: BuildIntegrationTestCase) -> BuildIntegrationTestCase {
    drop(old);
    let t = BuildIntegrationTestCase::new();
    blaze_util::system_gc::system_gc();
    t
}

/// `aquery --output=text [extra...] //:all`: each action's `(target, mnemonic)` and `ActionKey`.
fn aquery_keys(
    t: &mut BuildIntegrationTestCase,
    extra: &[&str],
) -> BTreeMap<(String, String), String> {
    // The fixture's options are build options; a command dispatched with its own arguments gets
    // the shared repository cache and the terminal options only (as in
    // action_conflict_across_commands_test).
    let repository_cache = format!(
        "--repository_cache={}/.cache/blaze/repo-cache",
        std::env::var("HOME").expect("HOME")
    );
    let mut args = vec![
        "aquery",
        repository_cache.as_str(),
        "--color=no",
        "--curses=no",
        "--output=text",
    ];
    args.extend_from_slice(extra);
    args.push("//:all");
    let result = t.dispatch(&args).clone();
    assert!(result.is_success(), "{:?}", result.get_failure_detail());
    let out = t.out_err().out_as_latin1();
    let mut keys = BTreeMap::new();
    let (mut mnemonic, mut target) = (String::new(), String::new());
    for line in out.lines() {
        let line = line.trim_start();
        if let Some(m) = line.strip_prefix("Mnemonic: ") {
            mnemonic = m.to_owned();
        } else if let Some(l) = line.strip_prefix("Target: ") {
            target = l.to_owned();
        } else if let Some(k) = line.strip_prefix("ActionKey: ") {
            keys.insert((target.clone(), mnemonic.clone()), k.to_owned());
        }
    }
    keys
}

fn expected(entries: &[(&str, &str, &str)]) -> BTreeMap<(String, String), String> {
    entries
        .iter()
        .map(|(t, m, k)| ((t.to_string(), m.to_string()), k.to_string()))
        .collect()
}

/// One server per series, as the reviewer ran them. One test, because the interners are
/// process-wide: another test of this binary running at the same time would share their
/// entries. A fresh server (a new process, empty interners) is [`fresh_server`]: the previous
/// fixture is dropped, a new one is made (its runtime replaces the last one that
/// `BugReport.setRuntime` holds, so nothing of the old server is left), and `system_gc()` then
/// collects the entries no one holds.
///
/// Series A: step 1 with v1; step 2 after the edit to v2, same server (Bazel keeps the old order:
/// the dirtied nodes are deleted before re-analysis on both sides, aquery `evaluator.delete`, so
/// only the interner entry keeps it, and no collection point ran); step 3 the same with
/// `--define=probe=1` (the analysis cache is discarded; still no collection point: the old
/// order); step 4 a fresh server with v2 (the new order). Series B: steps 1 and 2 of series A
/// with `//:keep` in the same package (its rule, `keep.bzl`, has the v1 order and is never
/// edited): every key stays. Series C and R: the edit to v2, then a collection point of Java's
/// (`clean`; the evaluator reset of the next command that turns incremental tracking off): the
/// new order, as the oracle. Keys of series C and R from the oracle:
/// `~/.cache/blaze/work/debugger-fix/gc-probe/run.sh` (out/oracle.keys, steps c1, c3, r1, r3).
/// In series R the reset comes from `build --nobuild --notrack_incremental_state` and the keys from
/// the aquery after it: the oracle refuses `aquery --notrack_incremental_state` with exit 2,
/// "Queries based on analysis results are not allowed if incrementality state is not being kept"
/// (gc-probe/out/oracle.aquery-notrack.stderr).
///
/// The idle task's collection (GcAndInternerShrinkingIdleTask.java:52) is not a series here:
/// `BlazeRuntime.afterCommand` only records the task (BlazeRuntime.java:657), the gRPC server's
/// `CommandManager` runs it between commands (CommandManager.java:181, `IdleTaskManager`), and
/// this in-process fixture dispatches commands without that server. The oracle's recording of
/// it (series I: v1, remove `//:t`, wait past the task's delay, put `//:t` back with v2: the new
/// order) is kept as evidence in the same file (steps i1, i2, i3).
///
/// Series D and E (review N-5): the configuration's environment against an equal rule
/// environment in another order, on a fresh server (D) and after a collection while the
/// configuration lives but no action holds its environment (E); keys from the oracle
/// (`~/.cache/blaze/work/debugger-fix/n5/run.sh`, out/oracle.keys).
#[test]
fn order_only_edit_keeps_the_old_order_until_a_collection() {
    let v1 = expected(&[
        ("//:p1", "Props", P1),
        ("//:p2", "Props", P2),
        ("//:t", "Envf", T_ENVF_V1),
        ("//:t", "Envd", T_ENVD_V1),
    ]);

    // Series A, steps 1 to 3: one server.
    let mut t = BuildIntegrationTestCase::new();
    write_lines(&t, "defs.bzl", &rules(ENV_V1, "envs"));
    write_build(&t, false);
    assert_eq!(aquery_keys(&mut t, &[]), v1, "series A step 1 (v1)");
    write_lines(&t, "defs.bzl", &rules(ENV_V2, "envs"));
    assert_eq!(
        aquery_keys(&mut t, &[]),
        v1,
        "series A step 2 (v2, same server)"
    );
    assert_eq!(
        aquery_keys(&mut t, &["--define=probe=1"]),
        v1,
        "series A step 3 (v2, analysis cache discarded)"
    );
    // Series A, step 4: a fresh server with v2.
    let mut t = fresh_server(t);
    write_lines(&t, "defs.bzl", &rules(ENV_V2, "envs"));
    write_build(&t, false);
    assert_eq!(
        aquery_keys(&mut t, &["--define=probe=1"]),
        expected(&[
            ("//:p1", "Props", P1),
            ("//:p2", "Props", P2),
            ("//:t", "Envf", T_ENVF_V2),
            ("//:t", "Envd", T_ENVD_V2),
        ]),
        "series A step 4 (v2, fresh server)"
    );
    // Series B: a fresh server, v1 with `//:keep`, then the edit.
    let mut t = fresh_server(t);
    write_lines(&t, "defs.bzl", &rules(ENV_V1, "envs"));
    write_lines(&t, "keep.bzl", &rules(ENV_V1, "keep_envs"));
    write_build(&t, true);
    let keep = expected(&[
        ("//:keep", "Envf", KEEP_ENVF),
        ("//:keep", "Envd", KEEP_ENVD),
        ("//:p1", "Props", P1),
        ("//:p2", "Props", P2),
        ("//:t", "Envf", T_ENVF_V1),
        ("//:t", "Envd", T_ENVD_V1),
    ]);
    assert_eq!(aquery_keys(&mut t, &[]), keep, "series B keep1");
    write_lines(&t, "defs.bzl", &rules(ENV_V2, "envs"));
    assert_eq!(
        aquery_keys(&mut t, &[]),
        keep,
        "series B keep2 (v2, same server)"
    );

    // Series C: `clean` collects (CleanCommand.java:276 resets the evaluator, :308 System.gc()).
    let mut t = fresh_server(t);
    write_lines(&t, "defs.bzl", &rules(ENV_V1, "envs"));
    write_build(&t, false);
    assert_eq!(aquery_keys(&mut t, &[]), v1, "series C step 1 (v1)");
    write_lines(&t, "defs.bzl", &rules(ENV_V2, "envs"));
    let clean = t.dispatch(&["clean", "--color=no", "--curses=no"]).clone();
    assert!(clean.is_success(), "{:?}", clean.get_failure_detail());
    assert_eq!(
        aquery_keys(&mut t, &[]),
        expected(&[
            ("//:p1", "Props", P1),
            ("//:p2", "Props", P2),
            ("//:t", "Envf", T_ENVF_CLEAN),
            ("//:t", "Envd", T_ENVD_CLEAN),
        ]),
        "series C step 3 (v2 after clean)"
    );

    // Series R: the evaluator reset collects (SequencedSkyframeExecutor.java:274-284: the command
    // after one that kept state turns incremental tracking off, :448-455). aquery refuses
    // `--notrack_incremental_state` ("Queries based on analysis results are not allowed if
    // incrementality state is not being kept", on the oracle too), so step 2 is a build without
    // execution and step 3 (tracking on again, another reset) gives the keys.
    let mut t = fresh_server(t);
    write_lines(&t, "defs.bzl", &rules(ENV_V1, "envs"));
    write_build(&t, false);
    assert_eq!(aquery_keys(&mut t, &[]), v1, "series R step 1 (v1)");
    write_lines(&t, "defs.bzl", &rules(ENV_V2, "envs"));
    let repository_cache = format!(
        "--repository_cache={}/.cache/blaze/repo-cache",
        std::env::var("HOME").expect("HOME")
    );
    let reset = t
        .dispatch(&[
            "build",
            repository_cache.as_str(),
            "--color=no",
            "--curses=no",
            "--notrack_incremental_state",
            "--nobuild",
            "//:all",
        ])
        .clone();
    assert!(reset.is_success(), "{:?}", reset.get_failure_detail());
    assert_eq!(
        aquery_keys(&mut t, &[]),
        expected(&[
            ("//:p1", "Props", P1),
            ("//:p2", "Props", P2),
            ("//:t", "Envf", T_ENVF_RESET),
            ("//:t", "Envd", T_ENVD_RESET),
        ]),
        "series R step 3 (v2 after the evaluator reset)"
    );

    // Series D (review N-5): the configuration's environment is interned when the configuration
    // value is created (BuildConfigurationValue.java:228, ActionEnvironment.split :90 -> :72),
    // so `//:t`'s equal environment gets the configuration's order. The oracle ran
    // `aquery //:t` with `//:d` also in the package; `//:all` of a package with `//:t` alone
    // analyses the same one target. Before the repair (the tree of 2026-12-13 00:50, the
    // configuration's environment interned only when an action asked for it): series D gave
    // 986d95ad… (the rule's order) and failed here; blaze-7a01607 gives the same in the probe.
    let mut t = fresh_server(t);
    write_n5(&t, &[r#"load(":n5.bzl", "envs")"#, r#"envs(name = "t")"#]);
    assert_eq!(
        aquery_keys(&mut t, &[]),
        expected(&[("//:t", "Envf", N5_T_ENVF_OWN_ORDER)]),
        "series D control (no --action_env: not equal, the rule's order)"
    );
    let mut t = fresh_server(t);
    write_n5(&t, &[r#"load(":n5.bzl", "envs")"#, r#"envs(name = "t")"#]);
    assert_eq!(
        aquery_keys(&mut t, &["--action_env=A=1"]),
        expected(&[("//:t", "Envf", N5_T_ENVF_CONFIG_ORDER)]),
        "series D (--action_env=A=1: the configuration's order)"
    );

    // Series E (review N-5, second form): the configuration lives while no action holds its
    // environment (the only default-environment target is gone), a collection runs
    // (`info used-heap-size-after-gc`, UsedHeapSizeAfterGcInfoItem.java:38, the graph kept),
    // then `//:t` gets the configuration's order: the configuration value holds its environment.
    // Before the repair, blaze-7a01607 gave 986d95ad… at step 4 in the probe (n5/out/blaze.keys,
    // step e4): the cache's entry went at the collection.
    let mut t = fresh_server(t);
    write_n5(
        &t,
        &[
            r#"load(":n5.bzl", "envs")"#,
            r#"envs(name = "d", dflt = True)"#,
        ],
    );
    assert_eq!(
        aquery_keys(&mut t, &["--action_env=A=1"]),
        expected(&[("//:d", "Envd", N5_D_ENVD)]),
        "series E step 1 (//:d, the default environment)"
    );
    write_n5(&t, &[r#"filegroup(name = "x")"#]);
    assert_eq!(
        aquery_keys(&mut t, &["--action_env=A=1"]),
        expected(&[]),
        "series E step 2 (no action)"
    );
    let info = t
        .dispatch(&[
            "info",
            "--color=no",
            "--curses=no",
            "--action_env=A=1",
            "used-heap-size-after-gc",
        ])
        .clone();
    assert!(info.is_success(), "{:?}", info.get_failure_detail());
    write_n5(&t, &[r#"load(":n5.bzl", "envs")"#, r#"envs(name = "t")"#]);
    assert_eq!(
        aquery_keys(&mut t, &["--action_env=A=1"]),
        expected(&[("//:t", "Envf", N5_T_ENVF_CONFIG_ORDER)]),
        "series E step 4 (after the collection: the configuration's order)"
    );
}
