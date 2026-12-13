//! `cquery --output=starlark` on the multi-command fixture: the format function runs once per
//! target, and `build_options(target)` reaches `CqueryThreadsafeCallback.getConfiguration` for
//! each (through the formatter's scoped thread-local, see blaze_cquery
//! `starlark_output_formatter_callback.rs`).
//!
//! Expected output from the oracle (Bazel 9.3.2), the same workspace and query:
//! `~/.cache/blaze/work/query-6/starlark-file/ws2`, `out-multi-oracle.txt`.

use blaze_buildtool_testing::BuildIntegrationTestCase;

// Java: com/google/devtools/build/lib/query2/cquery/StarlarkOutputFormatterCallback.java:222 StarlarkOutputFormatterCallback.processOutput
// Java: com/google/devtools/build/lib/query2/cquery/CqueryThreadsafeCallback.java:102 CqueryThreadsafeCallback.getConfiguration
#[test]
fn build_options_of_several_targets_in_two_configurations() {
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "p/BUILD",
        &[
            r#"genrule(name = "t", outs = ["t.sh"], cmd = "touch $@", executable = True)"#,
            r#"genrule(name = "b", outs = ["b.o"], cmd = "touch $@")"#,
            r#"genrule(name = "a", srcs = [":b"], tools = [":t"], outs = ["a.o"], cmd = "touch $@")"#,
        ],
    );
    let result = t
        .run_command(
            "cquery",
            &[
                "--output=starlark",
                "--starlark:expr=str(target.label) + ' ' + \
                 str(build_options(target)['//command_line_option:compilation_mode'])",
                "kind(genrule, deps(//p:a))",
            ],
        )
        .clone();
    assert_eq!(
        result.get_exit_code(),
        blaze_util::exit_code::ExitCode::SUCCESS,
        "{:?}",
        result.get_failure_detail()
    );
    assert_eq!(
        t.out_err().out_as_latin1(),
        "@@//p:a fastbuild\n@@//p:t opt\n@@//p:b fastbuild\n"
    );
}

/// A `format` function looping `iterations` times, written to `fmt.cquery`.
fn write_counting_format(t: &mut BuildIntegrationTestCase, iterations: u32) {
    t.write(
        "fmt.cquery",
        &[
            "def format(target):",
            "    n = 0",
            &format!("    for i in range({iterations}):"),
            "        n += 1",
            "    return str(n)",
        ],
    );
}

// Review 2026-12-04 rechecks-56, I1-2: each target's format call runs on a thread limited to
// 500,000 computation steps. Oracle (`~/.cache/blaze/work/review-rechecks-56/outcq/oracle`,
// steps `step` and `step2`): 2,000,000 iterations give no result line and the error "Starlark
// computation cancelled: too many steps" at `n += 1` (exit 0); 1,000 iterations print `1000`.
// Java: com/google/devtools/build/lib/query2/cquery/StarlarkOutputFormatterCallback.java:228 StarlarkOutputFormatterCallback.processOutput
#[test]
fn format_function_is_limited_to_500000_steps() {
    let mut t = BuildIntegrationTestCase::new();
    t.write(
        "p/BUILD",
        &[r#"genrule(name = "x", outs = ["x.o"], cmd = "touch $@")"#],
    );
    write_counting_format(&mut t, 2_000_000);
    t.clear_events();
    let result = t
        .run_command(
            "cquery",
            &["--output=starlark", "--starlark:file=fmt.cquery", "//p:x"],
        )
        .clone();
    assert_eq!(
        result.get_exit_code(),
        blaze_util::exit_code::ExitCode::SUCCESS
    );
    assert_eq!(t.out_err().out_as_latin1(), "");
    let events = t.events();
    let error = events
        .iter()
        .find(|e| {
            e.get_message()
                .starts_with("Starlark evaluation error for //p:x")
        })
        .map(|e| e.get_message().to_owned())
        .expect("the evaluation error");
    assert!(error.contains("line 4, column 11, in format"), "{error}");
    assert!(
        error.ends_with("Error: Starlark computation cancelled: too many steps"),
        "{error}"
    );

    write_counting_format(&mut t, 1000);
    t.out_err().reset();
    let result = t
        .run_command(
            "cquery",
            &["--output=starlark", "--starlark:file=fmt.cquery", "//p:x"],
        )
        .clone();
    assert_eq!(
        result.get_exit_code(),
        blaze_util::exit_code::ExitCode::SUCCESS
    );
    assert_eq!(t.out_err().out_as_latin1(), "1000\n");
}
