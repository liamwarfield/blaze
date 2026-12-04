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
