//! Not a Java test: `setBaselineConfiguration` sets both baseline precomputed values and computes
//! the exec baseline again on every call (SkyframeExecutor.java:1537-1541), so an edit to the
//! Starlark exec transition reaches the exec baseline of the next build with the same options.

use blaze_build_config::build_options::BuildOptions;
use blaze_build_config::skyframe::{BASELINE_CONFIGURATION, BASELINE_EXEC_CONFIGURATION};
use blaze_optdefs::fragment::core_options::CoreOptions;
use blaze_options::OptionScalar;

use crate::testing::{AnalysisTestCase, BuildViewTestCase};

/// The `--compilation_mode` of the exec baseline the graph holds.
fn exec_baseline_compilation_mode(t: &mut AnalysisTestCase) -> String {
    let evaluator = t.skyframe_executor().get_evaluator().clone();
    let baseline =
        crate::skyframe_executor::graph_precomputed(&evaluator, &BASELINE_EXEC_CONFIGURATION)
            .expect("the graph holds the exec baseline");
    baseline
        .get::<CoreOptions>()
        .expect("NullPointerException: no CoreOptions")
        .compilation_mode
        .java_to_string()
}

/// `//test:defs.bzl%exec_transition`, an exec transition that sets `--compilation_mode=<mode>`.
fn write_exec_transition(t: &AnalysisTestCase, mode: &str) {
    t.scratch.overwrite_file(
        "test/defs.bzl",
        &[&format!(
            r#"def _transition_impl(settings, attr):
    return {{
        "//command_line_option:compilation_mode": "{mode}",
        "//command_line_option:is exec configuration": True,
    }}

exec_transition = transition(
    implementation = _transition_impl,
    inputs = [],
    outputs = [
        "//command_line_option:compilation_mode",
        "//command_line_option:is exec configuration",
    ],
)
"#
        )],
    );
}

#[test]
fn edited_exec_transition_changes_the_exec_baseline_of_the_same_options() {
    let mut t = BuildViewTestCase::analysis_test_case();
    write_exec_transition(&t, "dbg");
    t.scratch.file("test/BUILD", &["filegroup(name = 'g')\n"]);
    t.use_configuration(&["--experimental_exec_config=//test:defs.bzl%exec_transition"]);
    if let Err(e) = t.update(&["//test:g"]) {
        panic!("update: {e}");
    }
    assert_eq!(exec_baseline_compilation_mode(&mut t), "dbg");

    write_exec_transition(&t, "opt");
    if let Err(e) = t.update(&["//test:g"]) {
        panic!("update: {e}");
    }
    assert_eq!(exec_baseline_compilation_mode(&mut t), "opt");
}

/// The `--compilation_mode` of `options`.
fn compilation_mode_of(options: &BuildOptions) -> String {
    options
        .get::<CoreOptions>()
        .expect("NullPointerException: no CoreOptions")
        .compilation_mode
        .java_to_string()
}

/// Reviewer finding S2-2 (docs/reviews/2026-12-22-analysis-config-57p.md):
/// `setBaselineConfiguration` injects BASELINE_CONFIGURATION before `adjustForExec`
/// (SkyframeExecutor.java:1539-1541), so when the exec transition fails to load the new baseline
/// is in place (the failing load's evaluation applies the injection) and the exec baseline is
/// the previous one.
#[test]
fn failing_exec_transition_load_leaves_the_new_baseline_injected() {
    let mut t = BuildViewTestCase::analysis_test_case();
    write_exec_transition(&t, "dbg");
    t.scratch.file("test/BUILD", &["filegroup(name = 'g')\n"]);
    t.use_configuration(&[
        "--experimental_exec_config=//test:defs.bzl%exec_transition",
        "--compilation_mode=fastbuild",
    ]);
    if let Err(e) = t.update(&["//test:g"]) {
        panic!("update: {e}");
    }
    assert_eq!(exec_baseline_compilation_mode(&mut t), "dbg");

    let options = t
        .create_build_options(&[
            "--experimental_exec_config=//test:missing.bzl%exec_transition",
            "--compilation_mode=opt",
        ])
        .unwrap_or_else(|e| panic!("createBuildOptions: {e:?}"));
    t.remove_fail_fast_handler(); // expect errors
    let handler = t.event_handler();
    let result = t
        .skyframe_executor()
        .set_baseline_configuration(&options, handler);
    assert!(
        matches!(
            result,
            Err(crate::skyframe_executor::AdjustForExecError::InvalidConfiguration(_))
        ),
        "the exec transition of a missing file must fail to load"
    );

    let evaluator = t.skyframe_executor().get_evaluator().clone();
    let baseline = crate::skyframe_executor::graph_precomputed(&evaluator, &BASELINE_CONFIGURATION)
        .expect("the graph holds the baseline");
    assert_eq!(compilation_mode_of(&baseline), "opt");
    let client_baseline = t
        .skyframe_executor()
        .get_baseline_configuration()
        .expect("the client's copy of the baseline");
    assert_eq!(compilation_mode_of(&client_baseline), "opt");
    assert_eq!(exec_baseline_compilation_mode(&mut t), "dbg");
}
