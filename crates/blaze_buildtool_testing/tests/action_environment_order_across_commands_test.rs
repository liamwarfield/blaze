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

/// Review N-7 (`n7.bzl`), from the oracle (~/.cache/blaze/work/debugger-fix/n7/run.sh,
/// out/oracle.txt, steps k1, k2, f): step k1's rule environments, `//:t` (Envf,
/// `{PATH, C, A}`) and `//:t2` (Envf, `{B, A}`).
const N7_T_ENVF: &str = "baec6ea4b26488111cdb773e338ebe7a713045d2c9f0928f27eaa21126ccccfc";
const N7_T2_ENVF: &str = "7381d47590357622fe149fe1f96f0b8e48f9e3a28d7887fe8bdd097bec3b26f4";
/// Step k2 (same server): `//:p_test`'s Envp (both maps in the rule environments' order).
const N7_K2_P_ENVP: &str = "82dee99c3bfe8e05e97c8526b9410e2b04237e28f103ccdb8da15d420af2401f";
/// Step k2: `//:p_test`'s TestRunner (the configuration's environments in the
/// rule environments' order, TestRunnerAction.java:542-543).
const N7_K2_P_TESTRUNNER: &str = "182da9f34bb148a6901e5630b161d183d0314ac91628ac7488b95ee9db82b258";
/// Step f (fresh server): `//:p_test`'s Envp and TestRunner (the flags' order).
const N7_F_P_ENVP: &str = "84af5b352b501a3014dd94210a81888c15c3803c632895ce937353968594bed8";
const N7_F_P_TESTRUNNER: &str = "fa636f8a714acaaf25084b2e1bc90385309a1265697ddd6c04ea86aaf9f97b5b";
/// `ctx.configuration.default_shell_env` and `test_env` as `//:p_test` prints them (and puts
/// them into Envp's arguments): step k2 (the rule environments' order), step f (the flags').
const N7_K2_SHELL: [&str; 3] = ["PATH=/bin:/usr/bin:/usr/local/bin", "C=3", "A=1"];
const N7_K2_TEST: [&str; 2] = ["B=2", "A=1"];
const N7_F_SHELL: [&str; 3] = ["A=1", "C=3", "PATH=/bin:/usr/bin:/usr/local/bin"];
const N7_F_TEST: [&str; 2] = ["A=1", "B=2"];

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
    parse_keys(&aquery_out(t, extra, "//:all"))
}

/// The output of `aquery --output=text [extra...] <expr>`.
fn aquery_out(t: &mut BuildIntegrationTestCase, extra: &[&str], expr: &str) -> String {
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
    args.push(expr);
    let result = t.dispatch(&args).clone();
    assert!(result.is_success(), "{:?}", result.get_failure_detail());
    t.out_err().out_as_latin1()
}

/// Each action's `(target, mnemonic)` and `ActionKey` in an `aquery --output=text` output.
fn parse_keys(out: &str) -> BTreeMap<(String, String), String> {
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

/// Review N-7's rule file (`n7.bzl`, the probe's `defs.bzl`): `envs` (Envf) with an `env` equal
/// to the configuration's environment in another order (`kind = "action"`: `{PATH, C, A}`
/// against `default_shell_env`; otherwise `{B, A}` against `test_env`); `p_test` prints
/// `ctx.configuration.default_shell_env` and `test_env` and puts their items into Envp's
/// arguments; `u_test`'s deps go through a transition setting `action_env = ["A=1", "C=3"]`
/// and `test_env = ["B=2", "A=1"]` (test rules: the test options are trimmed from others).
fn write_n7(t: &BuildIntegrationTestCase, with_tests: bool) {
    t.write(
        "n7.bzl",
        &[
            "def _envs_impl(ctx):",
            r#"    o = ctx.actions.declare_file(ctx.label.name + ".out")"#,
            r#"    env = {"PATH": "/bin:/usr/bin:/usr/local/bin", "C": "3", "A": "1"} if ctx.attr.kind == "action" else {"B": "2", "A": "1"}"#,
            r#"    ctx.actions.run_shell(outputs = [o], command = "env > $1", arguments = [o.path], env = env, mnemonic = "Envf")"#,
            "    return [DefaultInfo(files = depset([o]))]",
            "",
            r#"envs = rule(implementation = _envs_impl, attrs = {"kind": attr.string()})"#,
            "",
            "def _tr_impl(settings, attr):",
            "    return {",
            r#"        "//command_line_option:action_env": ["A=1", "C=3"],"#,
            r#"        "//command_line_option:test_env": ["B=2", "A=1"],"#,
            "    }",
            "",
            "tr = transition(",
            "    implementation = _tr_impl,",
            "    inputs = [],",
            r#"    outputs = ["//command_line_option:action_env", "//command_line_option:test_env"],"#,
            ")",
            "",
            "def _exe(ctx):",
            r#"    x = ctx.actions.declare_file(ctx.label.name + ".sh")"#,
            r##"    ctx.actions.write(x, "#!/bin/sh\nexit 0\n", is_executable = True)"##,
            "    return x",
            "",
            "def _p_impl(ctx):",
            "    shell = ctx.configuration.default_shell_env",
            "    test = ctx.configuration.test_env",
            r#"    print("default_shell_env", shell)"#,
            r#"    print("test_env", test)"#,
            r#"    o = ctx.actions.declare_file(ctx.label.name + ".out")"#,
            "    ctx.actions.run_shell(",
            "        outputs = [o],",
            r#"        command = "env > $1","#,
            r#"        arguments = [o.path] + ["%s=%s" % (k, v) for k, v in shell.items()] + ["%s=%s" % (k, v) for k, v in test.items()],"#,
            "        use_default_shell_env = True,",
            r#"        mnemonic = "Envp","#,
            "    )",
            "    return [DefaultInfo(files = depset([o]), executable = _exe(ctx))]",
            "",
            "p_test = rule(implementation = _p_impl, test = True)",
            "",
            "def _u_impl(ctx):",
            "    return [DefaultInfo(files = depset(transitive = [d[DefaultInfo].files for d in ctx.attr.deps]), executable = _exe(ctx))]",
            "",
            r#"u_test = rule(implementation = _u_impl, test = True, attrs = {"deps": attr.label_list(cfg = tr)})"#,
        ],
    );
    let mut build = vec![
        r#"load(":n7.bzl", "envs", "p_test", "u_test")"#,
        r#"envs(name = "t", kind = "action")"#,
        r#"envs(name = "t2", kind = "test")"#,
    ];
    if with_tests {
        build.push(r#"p_test(name = "p_test")"#);
        build.push(r#"u_test(name = "u_test", deps = [":p_test"])"#);
    }
    t.write("BUILD.bazel", &build);
}

/// The items `//:p_test`'s Envp puts after its output path (`default_shell_env`'s, then
/// `test_env`'s), from its `Command Line` in an `aquery --output=text` output.
fn envp_arguments(out: &str) -> Vec<String> {
    let mut lines = out.lines().skip_while(|l| l.trim() != "Mnemonic: Envp");
    let mut args = Vec::new();
    let mut after_output = false;
    for line in lines.by_ref() {
        let line = line.trim();
        if line.ends_with("/p_test.out \\") {
            after_output = true;
            continue;
        }
        if after_output {
            let arg = line.trim_end_matches(" \\").trim_end_matches(')');
            args.push(arg.trim_matches('\'').to_owned());
            if line.ends_with(')') {
                break;
            }
        }
    }
    args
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
///
/// Series K (review N-7): the Starlark readers of a configuration's environments
/// (`ctx.configuration.default_shell_env`, BuildConfigurationValue.java:556; `test_env`,
/// :710-711) return the interned instance's map, so after equal rule environments in another
/// order were interned (step k1) a configuration made later on the same server (step k2) shows
/// their order; series F, a fresh server, the flags' order. From the oracle
/// (`~/.cache/blaze/work/debugger-fix/n7/run.sh`, out/oracle.txt).
/// The order of the inherited set (`TestRunnerAction`'s `requiredClientEnvVariables`,
/// test_runner_action.rs) is not visible: `TestRunnerAction.computeKey` adds no inherited set
/// ("The 'requiredClientEnvVariables' are handled by Skyframe", TestRunnerAction.java:544), the
/// action cache digests the client environment with `combineUnordered`
/// (`ActionCache.computeMapDigest`, ActionCache.java:419-427), and
/// `ActionExecutionFunction` copies the variables into an `ImmutableSet` for its Skyframe keys
/// (ActionExecutionFunction.java:221-233). The fixed environments' order is visible, in the
/// TestRunner key (`getActionEnvironment().addTo`, `getTestActionEnvironment().addTo`,
/// TestRunnerAction.java:542-543).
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

    // Series K (review N-7). Before the repair (blaze-2a0b980, the probe's out/blaze.txt): step
    // k2 printed both maps sorted, `{A, C, PATH}` and `{A, B}` (the configuration value's sorted
    // copy), and Envp's key was d850ed5d…; on the tree with get_test_env already reading the
    // interned instance, the default_shell_env half failed here (n7/before/swap.log).
    let mut t = fresh_server(t);
    write_n7(&t, false);
    let k1 = parse_keys(&aquery_out(&mut t, &[], "//:t + //:t2"));
    assert_eq!(
        k1,
        expected(&[("//:t", "Envf", N7_T_ENVF), ("//:t2", "Envf", N7_T2_ENVF)]),
        "series K step k1 (the rule environments)"
    );
    write_n7(&t, true);
    let k2 = aquery_out(&mut t, &[], "deps(//:u_test)");
    let args = envp_arguments(&k2);
    assert_eq!(
        args.get(..3),
        Some(&N7_K2_SHELL.map(str::to_owned)[..]),
        "series K step k2: default_shell_env in //:t's order ({args:?})"
    );
    assert_eq!(
        args.get(3..),
        Some(&N7_K2_TEST.map(str::to_owned)[..]),
        "series K step k2: test_env in //:t2's order ({args:?})"
    );
    let keys = parse_keys(&k2);
    assert_eq!(
        (
            keys.get(&("//:p_test".to_owned(), "Envp".to_owned())),
            keys.get(&("//:p_test".to_owned(), "TestRunner".to_owned()))
        ),
        (
            Some(&N7_K2_P_ENVP.to_owned()),
            Some(&N7_K2_P_TESTRUNNER.to_owned())
        ),
        "series K step k2: //:p_test Envp and TestRunner"
    );
    let mut t = fresh_server(t);
    write_n7(&t, true);
    let f = aquery_out(&mut t, &[], "deps(//:u_test)");
    let args = envp_arguments(&f);
    assert_eq!(
        (args.get(..3), args.get(3..)),
        (
            Some(&N7_F_SHELL.map(str::to_owned)[..]),
            Some(&N7_F_TEST.map(str::to_owned)[..])
        ),
        "series F: the flags' order ({args:?})"
    );
    let keys = parse_keys(&f);
    assert_eq!(
        (
            keys.get(&("//:p_test".to_owned(), "Envp".to_owned())),
            keys.get(&("//:p_test".to_owned(), "TestRunner".to_owned()))
        ),
        (
            Some(&N7_F_P_ENVP.to_owned()),
            Some(&N7_F_P_TESTRUNNER.to_owned())
        ),
        "series F: //:p_test Envp and TestRunner"
    );
}
