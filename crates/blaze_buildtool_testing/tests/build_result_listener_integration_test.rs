//! Port of `BuildResultListenerIntegrationTest`
//! (src/test/java/com/google/devtools/build/lib/buildtool/BuildResultListenerIntegrationTest.java):
//! integration test for `com.google.devtools.build.lib.skyframe.BuildResultListener`.
//!
//! The class's `@TestParameter boolean mergedAnalysisExecution` and the cases' own parameters
//! give one Rust test per combination, named `<case>_<parameter>_<value>...`.
//!
//! PORT: Java asserts the class of the exception `BuildTool.buildTargets` throws; here the
//! command's exit code (see `skymeld_build_integration_test.rs`).

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_runtime::command::BlazeCommandResult;
use blaze_util::exit_code::ExitCode;

/// The fixture with the class's `@Before setUp`.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/BuildResultListenerIntegrationTest.java:35 BuildResultListenerIntegrationTest.setUp
fn set_up(merged_analysis_execution: bool) -> BuildIntegrationTestCase {
    let mut t = BuildIntegrationTestCase::new();
    t.add_options(&[&format!(
        "--experimental_merged_skyframe_analysis_execution={merged_analysis_execution}"
    )]);
    t
}

/// A simple rule that has srcs, deps and writes these attributes to its output.
fn write_my_rule_bzl(t: &BuildIntegrationTestCase) {
    t.write(
        "foo/my_rule.bzl",
        &[
            "def _path(file):",
            "    return file.path",
            "",
            "def _impl(ctx):",
            "    inputs = depset(",
            "        ctx.files.srcs,",
            "        transitive = [dep[DefaultInfo].files for dep in ctx.attr.deps],",
            "    )",
            "    output = ctx.actions.declare_file(ctx.attr.name + \".out\")",
            "    command = \"echo $@ > %s\" % (output.path)",
            "    args = ctx.actions.args()",
            "    args.add_all(inputs, map_each = _path)",
            "    ctx.actions.run_shell(",
            "        inputs = inputs,",
            "        outputs = [output],",
            "        command = command,",
            "        arguments = [args],",
            "    )",
            "    return DefaultInfo(files = depset([output]))",
            "",
            "my_rule = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "        \"srcs\": attr.label_list(allow_files = True),",
            "        \"deps\": attr.label_list(),",
            "    },",
            ")",
        ],
    );
}

fn write_analysis_failure_aspect_bzl(t: &BuildIntegrationTestCase) {
    t.write(
        "foo/aspect.bzl",
        &[
            "def _aspect_impl(target, ctx):",
            "    malformed",
            "",
            "analysis_err_aspect = aspect(implementation = _aspect_impl)",
        ],
    );
}

fn write_execution_failure_aspect_bzl(t: &BuildIntegrationTestCase) {
    t.write(
        "foo/aspect.bzl",
        &[
            "def _aspect_impl(target, ctx):",
            "    output = ctx.actions.declare_file(\"aspect_output\")",
            "    ctx.actions.run_shell(",
            "        outputs = [output],",
            "        command = \"false\",",
            "    )",
            "    return [OutputGroupInfo(",
            "        files = depset([output]),",
            "    )]",
            "",
            "execution_err_aspect = aspect(implementation = _aspect_impl)",
        ],
    );
}

fn write_successful_aspect_bzl(t: &BuildIntegrationTestCase) {
    t.write(
        "foo/aspect.bzl",
        &[
            "def _aspect_impl(target, ctx):",
            "    print(\"hello\")",
            "    return []",
            "",
            "successful_aspect = aspect(implementation = _aspect_impl)",
        ],
    );
}

const MY_RULE_FOO: &[&str] = &[
    "load(\"//foo:my_rule.bzl\", \"my_rule\")",
    "",
    "my_rule(",
    "    name = \"foo\",",
    "    srcs = [\"foo.in\"],",
    ")",
];

fn assert_contains_exactly(actual: &[String], expected: &[&str]) {
    let mut a: Vec<&str> = actual.iter().map(String::as_str).collect();
    let mut e: Vec<&str> = expected.to_vec();
    a.sort();
    e.sort();
    assert_eq!(a, e);
}

fn assert_success(result: &BlazeCommandResult) {
    assert!(
        result.is_success(),
        "{:?}",
        result.get_failure_detail().map(|d| &d.message)
    );
}

/// `assertThrows(BuildFailedException.class, ...)`.
fn assert_build_failed(result: &BlazeCommandResult) {
    assert_eq!(
        result.get_exit_code(),
        ExitCode::BUILD_FAILURE,
        "{:?}",
        result.get_failure_detail()
    );
}

/// `assertThrows(ViewCreationFailedException.class, ...)`.
fn assert_view_creation_failed(result: &BlazeCommandResult) {
    assert_eq!(
        result.get_exit_code(),
        ExitCode::PARSING_FAILURE,
        "{:?}",
        result.get_failure_detail()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/BuildResultListenerIntegrationTest.java:116 BuildResultListenerIntegrationTest.multiTargetBuild_success
fn multi_target_build_success(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    write_my_rule_bzl(&t);
    write_successful_aspect_bzl(&t);
    t.write(
        "foo/BUILD",
        &[
            "load(\"//foo:my_rule.bzl\", \"my_rule\")",
            "",
            "my_rule(",
            "    name = \"bar\",",
            "    srcs = [\"bar.in\"],",
            ")",
            "",
            "my_rule(",
            "    name = \"foo\",",
            "    srcs = [\"foo.in\"],",
            ")",
        ],
    );
    t.write("foo/foo.in", &[]);
    t.write("foo/bar.in", &[]);
    t.add_options(&["--aspects=//foo:aspect.bzl%successful_aspect"]);

    let result = t.build_target(&["//foo:foo", "//foo:bar"]).clone();

    assert_success(&result);
    assert_contains_exactly(
        &t.get_labels_of_analyzed_targets(),
        &["//foo:foo", "//foo:bar"],
    );
    assert_contains_exactly(
        &t.get_labels_of_built_targets(),
        &["//foo:foo", "//foo:bar"],
    );
    assert_contains_exactly(
        &t.get_labels_of_analyzed_aspects(),
        &["//foo:foo", "//foo:bar"],
    );
    assert_contains_exactly(
        &t.get_labels_of_built_aspects(),
        &["//foo:foo", "//foo:bar"],
    );
}

#[test]
fn multi_target_build_success_merged_analysis_execution_true() {
    multi_target_build_success(true);
}

#[test]
fn multi_target_build_success_merged_analysis_execution_false() {
    multi_target_build_success(false);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/BuildResultListenerIntegrationTest.java:148 BuildResultListenerIntegrationTest.aspectAnalysisFailure_consistentWithNonSkymeld
fn aspect_analysis_failure_consistent_with_non_skymeld(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    write_my_rule_bzl(&t);
    write_analysis_failure_aspect_bzl(&t);
    t.write("foo/BUILD", MY_RULE_FOO);
    t.write("foo/foo.in", &[]);

    t.add_options(&[
        "--aspects=//foo:aspect.bzl%analysis_err_aspect",
        "--output_groups=files",
    ]);

    let result = t.build_target(&["//foo:foo"]).clone();
    assert_view_creation_failed(&result);

    assert!(t.get_labels_of_analyzed_aspects().is_empty());
}

#[test]
fn aspect_analysis_failure_consistent_with_non_skymeld_merged_analysis_execution_true() {
    aspect_analysis_failure_consistent_with_non_skymeld(true);
}

#[test]
fn aspect_analysis_failure_consistent_with_non_skymeld_merged_analysis_execution_false() {
    aspect_analysis_failure_consistent_with_non_skymeld(false);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/BuildResultListenerIntegrationTest.java:171 BuildResultListenerIntegrationTest.aspectExecutionFailure_consistentWithNonSkymeld
fn aspect_execution_failure_consistent_with_non_skymeld(
    merged_analysis_execution: bool,
    keep_going: bool,
) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[&format!("--keep_going={keep_going}")]);
    write_my_rule_bzl(&t);
    write_execution_failure_aspect_bzl(&t);
    t.write("foo/BUILD", MY_RULE_FOO);
    t.write("foo/foo.in", &[]);

    t.add_options(&[
        "--aspects=//foo:aspect.bzl%execution_err_aspect",
        "--output_groups=files",
    ]);

    let result = t.build_target(&["//foo:foo"]).clone();
    assert_build_failed(&result);

    assert!(
        t.get_labels_of_analyzed_aspects()
            .contains(&"//foo:foo".to_owned())
    );
    assert!(t.get_labels_of_built_aspects().is_empty());
}

#[test]
fn aspect_execution_failure_consistent_with_non_skymeld_merged_analysis_execution_true_keep_going_true()
 {
    aspect_execution_failure_consistent_with_non_skymeld(true, true);
}

#[test]
fn aspect_execution_failure_consistent_with_non_skymeld_merged_analysis_execution_true_keep_going_false()
 {
    aspect_execution_failure_consistent_with_non_skymeld(true, false);
}

#[test]
fn aspect_execution_failure_consistent_with_non_skymeld_merged_analysis_execution_false_keep_going_true()
 {
    aspect_execution_failure_consistent_with_non_skymeld(false, true);
}

#[test]
fn aspect_execution_failure_consistent_with_non_skymeld_merged_analysis_execution_false_keep_going_false()
 {
    aspect_execution_failure_consistent_with_non_skymeld(false, false);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/BuildResultListenerIntegrationTest.java:197 BuildResultListenerIntegrationTest.targetExecutionFailure_consistentWithNonSkymeld
fn target_execution_failure_consistent_with_non_skymeld(
    merged_analysis_execution: bool,
    keep_going: bool,
) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[&format!("--keep_going={keep_going}")]);
    write_my_rule_bzl(&t);
    t.write(
        "foo/BUILD",
        &[
            "load(\"//foo:my_rule.bzl\", \"my_rule\")",
            "",
            "my_rule(",
            "    name = \"execution_failure\",",
            "    srcs = [\"missing\"],",
            ")",
            "",
            "my_rule(",
            "    name = \"foo\",",
            "    srcs = [\"foo.in\"],",
            ")",
        ],
    );
    t.write("foo/foo.in", &[]);

    let result = t
        .build_target(&["//foo:foo", "//foo:execution_failure"])
        .clone();
    assert_build_failed(&result);

    assert!(
        t.get_labels_of_analyzed_targets()
            .contains(&"//foo:execution_failure".to_owned())
    );
    if keep_going {
        assert_contains_exactly(
            &t.get_labels_of_analyzed_targets(),
            &["//foo:foo", "//foo:execution_failure"],
        );
        assert_contains_exactly(&t.get_labels_of_built_targets(), &["//foo:foo"]);
    }
}

#[test]
fn target_execution_failure_consistent_with_non_skymeld_merged_analysis_execution_true_keep_going_true()
 {
    target_execution_failure_consistent_with_non_skymeld(true, true);
}

#[test]
fn target_execution_failure_consistent_with_non_skymeld_merged_analysis_execution_true_keep_going_false()
 {
    target_execution_failure_consistent_with_non_skymeld(true, false);
}

#[test]
fn target_execution_failure_consistent_with_non_skymeld_merged_analysis_execution_false_keep_going_true()
 {
    target_execution_failure_consistent_with_non_skymeld(false, true);
}

#[test]
fn target_execution_failure_consistent_with_non_skymeld_merged_analysis_execution_false_keep_going_false()
 {
    target_execution_failure_consistent_with_non_skymeld(false, false);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/BuildResultListenerIntegrationTest.java:230 BuildResultListenerIntegrationTest.targetAnalysisFailure_consistentWithNonSkymeld
fn target_analysis_failure_consistent_with_non_skymeld(
    merged_analysis_execution: bool,
    keep_going: bool,
) {
    let mut t = set_up(merged_analysis_execution);
    t.add_options(&[&format!("--keep_going={keep_going}")]);
    write_my_rule_bzl(&t);
    t.write(
        "foo/BUILD",
        &[
            "load(\"//foo:my_rule.bzl\", \"my_rule\")",
            "",
            "my_rule(",
            "    name = \"analysis_failure\",",
            "    srcs = [\"foo.in\"],",
            "    deps = [\":missing\"],",
            ")",
            "",
            "my_rule(",
            "    name = \"foo\",",
            "    srcs = [\"foo.in\"],",
            ")",
        ],
    );
    t.write("foo/foo.in", &[]);

    let result = t
        .build_target(&["//foo:foo", "//foo:analysis_failure"])
        .clone();
    if keep_going {
        assert_build_failed(&result);
        assert!(
            t.get_labels_of_analyzed_targets()
                .contains(&"//foo:foo".to_owned())
        );
        assert_contains_exactly(&t.get_labels_of_built_targets(), &["//foo:foo"]);
    } else {
        assert_view_creation_failed(&result);
        assert!(t.get_build_result_listener().get_built_targets().is_empty());
    }
}

#[test]
fn target_analysis_failure_consistent_with_non_skymeld_merged_analysis_execution_true_keep_going_true()
 {
    target_analysis_failure_consistent_with_non_skymeld(true, true);
}

#[test]
fn target_analysis_failure_consistent_with_non_skymeld_merged_analysis_execution_true_keep_going_false()
 {
    target_analysis_failure_consistent_with_non_skymeld(true, false);
}

#[test]
fn target_analysis_failure_consistent_with_non_skymeld_merged_analysis_execution_false_keep_going_true()
 {
    target_analysis_failure_consistent_with_non_skymeld(false, true);
}

#[test]
fn target_analysis_failure_consistent_with_non_skymeld_merged_analysis_execution_false_keep_going_false()
 {
    target_analysis_failure_consistent_with_non_skymeld(false, false);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/BuildResultListenerIntegrationTest.java:266 BuildResultListenerIntegrationTest.nullIncrementalBuild_correctAnalyzedAndBuiltTargets
fn null_incremental_build_correct_analyzed_and_built_targets(merged_analysis_execution: bool) {
    let mut t = set_up(merged_analysis_execution);
    write_my_rule_bzl(&t);
    t.write("foo/BUILD", MY_RULE_FOO);
    t.write("foo/foo.in", &[]);

    let result = t.build_target(&["//foo:foo"]).clone();

    assert_success(&result);
    assert_contains_exactly(&t.get_labels_of_analyzed_targets(), &["//foo:foo"]);
    assert_contains_exactly(&t.get_labels_of_built_targets(), &["//foo:foo"]);

    let result = t.build_target(&["//foo:foo"]).clone();

    assert_success(&result);
    assert_contains_exactly(&t.get_labels_of_analyzed_targets(), &["//foo:foo"]);
    assert_contains_exactly(&t.get_labels_of_built_targets(), &["//foo:foo"]);
}

#[test]
fn null_incremental_build_correct_analyzed_and_built_targets_merged_analysis_execution_true() {
    null_incremental_build_correct_analyzed_and_built_targets(true);
}

#[test]
fn null_incremental_build_correct_analyzed_and_built_targets_merged_analysis_execution_false() {
    null_incremental_build_correct_analyzed_and_built_targets(false);
}
