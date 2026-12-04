//! Port of `OutputArtifactConflictTest`
//! (src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java).
//!
//! The class's `@TestParameter`s are `skymeld` and `minimizeMemory`; a case's own parameters
//! (`keepGoing`, `modifyBuildFile`) join them in the test names, which follow Java's
//! `<case>[skymeld=..,minimizeMemory=..,keepGoing=..]` in snake case. A case whose Java
//! `assume()` fails for a combination (`unusedActionsStillConflict` with Skymeld,
//! `conflict_noTrackIncrementalState_detected` without minimizeMemory) has no test for it.
//!
//! PORT: Java asserts the class of the exception `buildTarget` throws; here the command's exit
//! code (`ViewCreationFailedException` is `PARSING_FAILURE`, `BuildFailedException` with
//! `--keep_going` is `BUILD_FAILURE`) and the analysis code of its failure detail, which Java's
//! helper reads from the exception too.
//!
//! PORT: Java's `buildTarget` calls `BuildTool.buildTargets`, which throws; the fixture's command
//! goes through `BuildTool.processRequest`, whose `reportExceptionError` reports the exception's
//! message as one more error (BuildTool.java:970). `events.errors()` counts here leave that one
//! report out ([`errors`]).

use std::sync::Arc;

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::EventKind;
use blaze_protos::failure_details::analysis::Code;
use blaze_protos::failure_details::failure_detail::Category;
use blaze_runtime::command::BlazeCommandResult;
use blaze_sky_exec::events::downcast_event;
use blaze_sky_top::analysis_failure_event::AnalysisFailureEvent;
use blaze_util::exit_code::ExitCode;
use parking_lot::Mutex;

/// `AnalysisFailureEventListener`: the labels of the failed targets of `AnalysisFailureEvent`s.
#[derive(Default)]
struct AnalysisFailureEventListener {
    analysis_failures: Mutex<Vec<String>>,
    /// `eventIds`: the aspect of each event's `TargetCompletedId` (empty for a target).
    event_id_aspects: Mutex<Vec<String>>,
}

impl blaze_events::EventBus for AnalysisFailureEventListener {
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:68 AnalysisFailureEventListener.onAnalysisFailure
    fn post(&self, event: Arc<dyn blaze_events::Postable>) {
        if let Some(e) = downcast_event::<AnalysisFailureEvent>(&event) {
            self.event_id_aspects.lock().push(
                e.get_failed_aspect()
                    .map(|a| a.get_aspect_name())
                    .unwrap_or_default(),
            );
            self.analysis_failures
                .lock()
                .push(e.get_failed_target().get_label().to_string());
        }
    }
}

struct Test {
    t: BuildIntegrationTestCase,
    event_listener: Arc<AnalysisFailureEventListener>,
    skymeld: bool,
    minimize_memory: bool,
}

impl Test {
    fn analysis_failures(&self) -> Vec<String> {
        self.event_listener.analysis_failures.lock().clone()
    }

    fn first_event_aspect(&self) -> String {
        self.event_listener.event_id_aspects.lock()[0].clone()
    }

    /// `skipTheRestIfSkymeldAndMinimizeMemory`: whether the rest of the case is skipped.
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:949 OutputArtifactConflictTest.skipTheRestIfSkymeldAndMinimizeMemory
    fn skip_the_rest_if_skymeld_and_minimize_memory(&self) -> bool {
        self.skymeld && self.minimize_memory
    }

    /// `buildTarget(targets)` that Java expects not to throw.
    fn build_ok(&mut self, targets: &[&str]) {
        let result = self.t.build_target(targets).clone();
        assert!(
            result.is_success(),
            "build {targets:?}: {:?}\n{:#?}",
            result.get_failure_detail(),
            errors(&self.t)
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:82 OutputArtifactConflictTest.setup
fn set_up(skymeld: bool, minimize_memory: bool) -> Test {
    let mut t = BuildIntegrationTestCase::new();
    let event_listener = Arc::new(AnalysisFailureEventListener::default());
    t.register_subscriber(event_listener.clone());
    t.add_options(&[&format!(
        "--experimental_merged_skyframe_analysis_execution={skymeld}"
    )]);
    if minimize_memory {
        t.add_options(&[
            "--notrack_incremental_state",
            "--discard_analysis_cache",
            "--nokeep_state_after_build",
            "--heuristically_drop_nodes",
            "--nouse_action_cache",
        ]);
    }
    Test {
        t,
        event_listener,
        skymeld,
        minimize_memory,
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:94 OutputArtifactConflictTest.writeConflictBzl
fn write_conflict_bzl(t: &BuildIntegrationTestCase) {
    t.write(
        "foo/conflict.bzl",
        &[
            "def _conflict_impl(ctx):",
            "    inputs = depset(",
            "        ctx.files.srcs,",
            "        transitive = [dep[DefaultInfo].files for dep in ctx.attr.deps],",
            "    )",
            "    conflict_output = ctx.actions.declare_file(\"conflict_output\")",
            "    other = ctx.actions.declare_file(\"other\" + ctx.attr.name)",
            "    ctx.actions.run_shell(",
            "        inputs = inputs,",
            "        outputs = [conflict_output, other],",
            "        command = \"touch %s %s\" % (conflict_output.path, other.path),",
            "    )",
            "    return [DefaultInfo(files = depset([conflict_output, other]))]",
            "",
            "my_rule = rule(",
            "    implementation = _conflict_impl,",
            "    attrs = {",
            "        \"srcs\": attr.label_list(allow_files = True),",
            "        \"deps\": attr.label_list(providers = [DefaultInfo]),",
            "    },",
            ")",
        ],
    );
}

fn write_first_and_second(t: &BuildIntegrationTestCase) {
    t.write(
        "foo/BUILD",
        &[
            "load(\"//foo:conflict.bzl\", \"my_rule\")",
            "",
            "my_rule(name = \"first\")",
            "",
            "my_rule(name = \"second\")",
        ],
    );
}

/// The aspect of `testAspectArtifactSharesPrefixWithTargetArtifact`,
/// `testConflictErrorAndUnfinishedAspectAnalysis_mergedAnalysisExecution` and
/// `testConflictAfterNullBuild`: for an output `<c>.bad` it declares `<c>`.
const BAD_ASPECT: &[&str] = &[
    "def _aspect_impl(target, ctx):",
    "    if not getattr(ctx.rule.attr, \"outs\", None):",
    "        return [OutputGroupInfo()]",
    "    conflict_outputs = list()",
    "    for out in ctx.rule.attr.outs:",
    "        if out.name[1:] == \".bad\":",
    "            aspect_out = ctx.actions.declare_file(out.name[:1])",
    "            conflict_outputs.append(aspect_out)",
    "            cmd = \"echo %s > %s\" % (out.name, aspect_out.path)",
    "            ctx.actions.run_shell(",
    "                outputs = [aspect_out],",
    "                command = cmd,",
    "            )",
    "    return [OutputGroupInfo(",
    "        files = depset(conflict_outputs),",
    "    )]",
    "",
    "my_aspect = aspect(implementation = _aspect_impl)",
];

fn analysis_code(result: &BlazeCommandResult) -> Option<Code> {
    match result.get_failure_detail()?.category.as_ref()? {
        Category::Analysis(a) => Code::try_from(a.code).ok(),
        _ => None,
    }
}

/// `assertThrowsExceptionWhenBuildingTargets`: the build fails (`BuildFailedException` with
/// `--keep_going`, `ViewCreationFailedException` without); returns the analysis code of its
/// failure detail.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:127 OutputArtifactConflictTest.assertThrowsExceptionWhenBuildingTargets
fn assert_throws_exception_when_building_targets(
    t: &mut BuildIntegrationTestCase,
    keep_going: bool,
    targets: &[&str],
) -> Option<Code> {
    let result = t.build_target(targets).clone();
    let expected = if keep_going {
        ExitCode::BUILD_FAILURE
    } else {
        ExitCode::PARSING_FAILURE
    };
    assert_eq!(
        result.get_exit_code(),
        expected,
        "{:?}\n{:#?}",
        result.get_failure_detail(),
        errors(t)
    );
    analysis_code(&result)
}

/// `events.errors()`, without the error report of `BuildTool.processRequest` (see the module
/// comment).
fn errors(t: &BuildIntegrationTestCase) -> Vec<String> {
    let mut errors: Vec<String> = t
        .events()
        .iter()
        .filter(|e| e.get_kind() == EventKind::Error)
        .map(|e| e.get_message().to_string())
        .collect();
    let failure_message = t
        .get_last_command_result()
        .and_then(|r| r.get_failure_detail())
        .map(|d| d.message.clone());
    if let Some(m) = failure_message
        && let Some(i) = errors.iter().rposition(|e| *e == m)
    {
        errors.remove(i);
    }
    errors
}

fn assert_no_errors(t: &BuildIntegrationTestCase) {
    let errors = errors(t);
    assert!(errors.is_empty(), "{errors:#?}");
}

fn assert_no_warnings_or_errors(t: &BuildIntegrationTestCase) {
    let bad: Vec<String> = t
        .events()
        .iter()
        .filter(|e| matches!(e.get_kind(), EventKind::Error | EventKind::Warning))
        .map(|e| e.get_message().to_string())
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
}

fn assert_contains_error(t: &BuildIntegrationTestCase, expected: &str) {
    assert!(
        t.events()
            .iter()
            .any(|e| e.get_kind() == EventKind::Error && e.get_message().contains(expected)),
        "no error containing {expected:?} among {:#?}",
        errors(t)
    );
}

fn assert_errors_size(t: &BuildIntegrationTestCase, n: usize) {
    let errors = errors(t);
    assert_eq!(errors.len(), n, "{errors:#?}");
}

fn contains_any_of(actual: &[String], expected: &[&str]) -> bool {
    actual.iter().any(|a| expected.contains(&a.as_str()))
}

fn assert_contains_any_of(actual: &[String], expected: &[&str]) {
    assert!(
        contains_any_of(actual, expected),
        "{actual:?} vs {expected:?}"
    );
}

fn assert_contains_exactly(actual: &[String], expected: &[&str]) {
    let mut a: Vec<&str> = actual.iter().map(String::as_str).collect();
    let mut e: Vec<&str> = expected.to_vec();
    a.sort();
    e.sort();
    assert_eq!(a, e);
}

fn assert_contains_at_least(actual: &[String], expected: &[&str]) {
    for e in expected {
        assert!(actual.iter().any(|a| a == e), "{actual:?} lacks {e}");
    }
}

/// The four errors of an artifact prefix conflict between `//x/y:y` and `//x:y`.
fn assert_x_y_prefix_conflict(t: &BuildIntegrationTestCase) {
    // TestConstants.PRODUCT_NAME is "bazel".
    assert_contains_error(t, "One of the output paths 'bazel-out/");
    assert_contains_error(t, "/bin/x/y/whatever' (belonging to //x/y:y)");
    assert_contains_error(t, "/bin/x/y' (belonging to //x:y)");
    assert_contains_error(t, "is a prefix of the other");
}

fn prefix_or_analysis_code(keep_going: bool) -> Option<Code> {
    Some(if keep_going {
        Code::NotAllTargetsAnalyzed
    } else {
        Code::ArtifactPrefixConflict
    })
}

fn action_conflict_code(keep_going: bool) -> Option<Code> {
    Some(if keep_going {
        Code::NotAllTargetsAnalyzed
    } else {
        Code::ActionConflict
    })
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:139 OutputArtifactConflictTest.testArtifactPrefix
fn test_artifact_prefix(
    skymeld: bool,
    minimize_memory: bool,
    keep_going: bool,
    modify_build_file: bool,
) {
    let mut s = set_up(skymeld, minimize_memory);
    s.t.write(
        "x/y/BUILD",
        &["genrule(name = 'y', outs = ['whatever'], cmd = 'touch $@')"],
    );
    if modify_build_file {
        s.t.write(
            "x/BUILD",
            &["genrule(name = 'y', outs = ['not_y'], cmd = 'touch $@')"],
        );
        s.build_ok(&["//x:y", "//x/y:y"]);
        s.t.write(
            "x/BUILD",
            &["genrule(name = 'y', outs = ['y'], cmd = 'touch $@')"],
        );
    } else {
        s.t.write(
            "x/BUILD",
            &["genrule(name = 'y', outs = ['y'], cmd = 'touch $@')"],
        );
        s.build_ok(&["//x/y:y"]);
    }

    assert_no_errors(&s.t);
    assert!(s.analysis_failures().is_empty());

    s.t.add_options(&[&format!("--keep_going={keep_going}")]);
    let error_code =
        assert_throws_exception_when_building_targets(&mut s.t, keep_going, &["//x/y:y", "//x:y"]);
    assert_eq!(error_code, prefix_or_analysis_code(keep_going));

    if keep_going {
        assert_contains_exactly(&s.analysis_failures(), &["//x:y", "//x/y:y"]);
    } else {
        assert_contains_any_of(&s.analysis_failures(), &["//x:y", "//x/y:y"]);
    }

    assert_x_y_prefix_conflict(&s.t);
    assert_errors_size(&s.t, 1);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:173 OutputArtifactConflictTest.testAspectArtifactSharesPrefixWithTargetArtifact
fn test_aspect_artifact_shares_prefix_with_target_artifact(
    skymeld: bool,
    minimize_memory: bool,
    keep_going: bool,
    modify_build_file: bool,
) {
    let mut s = set_up(skymeld, minimize_memory);
    if modify_build_file {
        s.t.write(
            "x/BUILD",
            &["genrule(name = 'y', outs = ['y.out'], cmd = 'touch $@')"],
        );
    } else {
        s.t.write(
            "x/BUILD",
            &["genrule(name = 'y', outs = ['y.bad'], cmd = 'touch $@')"],
        );
    }
    s.t.write(
        "x/y/BUILD",
        &["genrule(name = 'y', outs = ['whatever'], cmd = 'touch $@')"],
    );
    s.t.write("x/aspect.bzl", BAD_ASPECT);

    if modify_build_file {
        s.build_ok(&["//x/y", "//x:y"]);
        s.t.write(
            "x/BUILD",
            &["genrule(name = 'y', outs = ['y.bad'], cmd = 'touch $@')"],
        );
    } else {
        s.build_ok(&["//x/y"]);
    }
    assert_no_errors(&s.t);
    assert!(s.analysis_failures().is_empty());

    s.t.add_options(&[
        "--aspects=//x:aspect.bzl%my_aspect",
        "--output_groups=files",
    ]);
    s.t.add_options(&[&format!("--keep_going={keep_going}")]);
    let error_code =
        assert_throws_exception_when_building_targets(&mut s.t, keep_going, &["//x/y", "//x:y"]);
    assert_eq!(error_code, prefix_or_analysis_code(keep_going));
    assert_x_y_prefix_conflict(&s.t);
    assert_errors_size(&s.t, 1);
    assert_contains_any_of(&s.analysis_failures(), &["//x:y", "//x/y:y"]);

    // We can't be sure if aspect(//x:y) or //x/y:y would trigger the conflict.
    if s.skip_the_rest_if_skymeld_and_minimize_memory() {
        return;
    }
    // As we have --output_groups=file, the CTs won't actually be built. Only the
    // AnalysisFailureEvent from Aspect(//x:y) is expected even though there are 2 conflicting
    // actions.
    assert_eq!(s.first_event_aspect(), "//x:aspect.bzl%my_aspect");
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:234 OutputArtifactConflictTest.testAspectArtifactPrefix
fn test_aspect_artifact_prefix(
    skymeld: bool,
    minimize_memory: bool,
    keep_going: bool,
    modify_build_file: bool,
) {
    let mut s = set_up(skymeld, minimize_memory);
    let x_build = |y_out: &str| {
        vec![
            "genrule(".to_owned(),
            "    name = \"y\",".to_owned(),
            format!("    outs = [\"{y_out}\"],"),
            "    cmd = \"touch $@\",".to_owned(),
            ")".to_owned(),
            "".to_owned(),
            "genrule(".to_owned(),
            "    name = \"ydir\",".to_owned(),
            "    outs = [\"y.dir\"],".to_owned(),
            "    cmd = \"touch $@\",".to_owned(),
            ")".to_owned(),
        ]
    };
    let write_x_build = |t: &BuildIntegrationTestCase, y_out: &str| {
        let lines = x_build(y_out);
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        t.write("x/BUILD", &lines);
    };
    write_x_build(&s.t, if modify_build_file { "y.out" } else { "y.bad" });
    s.t.write(
        "x/aspect.bzl",
        &[
            "def _aspect_impl(target, ctx):",
            "    if not getattr(ctx.rule.attr, \"outs\", None):",
            "        return [OutputGroupInfo()]",
            "    conflict_outputs = list()",
            "    for out in ctx.rule.attr.outs:",
            "        if out.name[1:] == \".bad\":",
            "            aspect_out = ctx.actions.declare_file(out.name[:1])",
            "            conflict_outputs.append(aspect_out)",
            "            cmd = \"echo %s > %s\" % (out.name, aspect_out.path)",
            "            ctx.actions.run_shell(",
            "                outputs = [aspect_out],",
            "                command = cmd,",
            "            )",
            "        elif out.name[1:] == \".dir\":",
            "            aspect_out = ctx.actions.declare_file(out.name[:1] + \"/\" + out.name)",
            "            conflict_outputs.append(aspect_out)",
            "            out_dir = aspect_out.path[:len(aspect_out.path) - len(out.name) + 1]",
            "            cmd = \"mkdir %s && echo %s > %s\" % (out_dir, out.name, aspect_out.path)",
            "            ctx.actions.run_shell(",
            "                outputs = [aspect_out],",
            "                command = cmd,",
            "            )",
            "    return [OutputGroupInfo(",
            "        files = depset(conflict_outputs),",
            "    )]",
            "",
            "my_aspect = aspect(implementation = _aspect_impl)",
        ],
    );

    if modify_build_file {
        s.build_ok(&["//x:y", "//x:ydir"]);
        write_x_build(&s.t, "y.bad");
    } else {
        s.build_ok(&["//x:y"]);
    }
    assert_no_errors(&s.t);
    assert!(s.analysis_failures().is_empty());

    s.t.add_options(&[
        "--aspects=//x:aspect.bzl%my_aspect",
        "--output_groups=files",
    ]);
    s.t.add_options(&[&format!("--keep_going={keep_going}")]);
    let error_code =
        assert_throws_exception_when_building_targets(&mut s.t, keep_going, &["//x:ydir", "//x:y"]);
    assert_eq!(error_code, prefix_or_analysis_code(keep_going));
    assert_contains_error(&s.t, "One of the output paths 'bazel-out/");
    assert_contains_error(&s.t, "bin/x/y' (belonging to //x:y)");
    assert_contains_error(&s.t, "bin/x/y/y.dir' (belonging to //x:ydir)");
    assert_contains_error(&s.t, "is a prefix of the other");
    assert_errors_size(&s.t, 1);
    assert_eq!(s.first_event_aspect(), "//x:aspect.bzl%my_aspect");
    if keep_going {
        assert_contains_exactly(&s.analysis_failures(), &["//x:y", "//x:ydir"]);
    } else {
        assert_contains_any_of(&s.analysis_failures(), &["//x:y", "//x:ydir"]);
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:343 OutputArtifactConflictTest.testInvalidatedConflict
fn test_invalidated_conflict(skymeld: bool, minimize_memory: bool) {
    let mut s = set_up(skymeld, minimize_memory);
    write_conflict_bzl(&s.t);
    write_first_and_second(&s.t);

    let result = s.t.build_target(&["//foo:first", "//foo:second"]).clone();
    assert_eq!(
        result.get_exit_code(),
        ExitCode::PARSING_FAILURE,
        "ViewCreationFailedException: {:?}",
        result.get_failure_detail()
    );
    assert_contains_any_of(&s.analysis_failures(), &["//foo:first", "//foo:second"]);

    s.t.write(
        "foo/BUILD",
        &[
            "load(\"//foo:conflict.bzl\", \"my_rule\")",
            "",
            "my_rule(name = \"first\")",
        ],
    );
    s.build_ok(&["//foo:first"]);

    assert_no_warnings_or_errors(&s.t);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:372 OutputArtifactConflictTest.testNewTargetConflict
fn test_new_target_conflict(skymeld: bool, minimize_memory: bool, keep_going: bool) {
    let mut s = set_up(skymeld, minimize_memory);
    s.t.add_options(&[&format!("--keep_going={keep_going}")]);
    write_conflict_bzl(&s.t);
    write_first_and_second(&s.t);
    s.build_ok(&["//foo:first"]);
    assert_no_warnings_or_errors(&s.t);

    let error_code = assert_throws_exception_when_building_targets(
        &mut s.t,
        keep_going,
        &["//foo:first", "//foo:second"],
    );
    assert_eq!(error_code, action_conflict_code(keep_going));
    assert_contains_error(
        &s.t,
        "file 'foo/conflict_output' is generated by these conflicting actions:",
    );
    let failures = s.analysis_failures();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert_contains_any_of(&failures, &["//foo:first", "//foo:second"]);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:398 OutputArtifactConflictTest.testTwoOverlappingBuildsHasNoConflict
fn test_two_overlapping_builds_has_no_conflict(
    skymeld: bool,
    minimize_memory: bool,
    keep_going: bool,
) {
    let mut s = set_up(skymeld, minimize_memory);
    s.t.add_options(&[&format!("--keep_going={keep_going}")]);
    write_conflict_bzl(&s.t);
    write_first_and_second(&s.t);

    // Verify that together they fail, even though no new targets have been analyzed
    let error_code = assert_throws_exception_when_building_targets(
        &mut s.t,
        keep_going,
        &["//foo:first", "//foo:second"],
    );
    assert_eq!(error_code, action_conflict_code(keep_going));

    // Verify that they still don't fail individually, so no state remains
    s.build_ok(&["//foo:first"]);
    assert_no_warnings_or_errors(&s.t);
    s.build_ok(&["//foo:second"]);
    assert_no_warnings_or_errors(&s.t);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:426 OutputArtifactConflictTest.testFailingTargetsDoNotCauseActionConflicts
fn test_failing_targets_do_not_cause_action_conflicts(skymeld: bool, minimize_memory: bool) {
    let mut s = set_up(skymeld, minimize_memory);
    s.t.add_options(&["--keep_going"]);
    s.t.write(
        "x/bad_rule.bzl",
        &[
            "def _impl(ctx):",
            "    return list().this_method_does_not_exist()",
            "",
            "bad_rule = rule(_impl, attrs = {\"deps\": attr.label_list()})",
        ],
    );
    s.t.write(
        "x/BUILD",
        &[
            "load(\"//x:bad_rule.bzl\", \"bad_rule\")",
            "",
            "cc_binary(",
            "    name = \"y\",",
            "    srcs = [\"y.cc\"],",
            "    malloc = \"//base:system_malloc\",",
            ")",
            "",
            "bad_rule(",
            "    name = \"bad\",",
            "    deps = [\":y\"],",
            ")",
        ],
    );
    s.t.write("x/y/y.cc", &[""]);
    s.t.write("x/y/BUILD", &["cc_library(name = 'y', srcs=['y.cc'])"]);
    s.t.write("x/y.cc", &["int main() { return 0; }"]);

    // Java: `fail()` on success, `fail("Unexpected artifact prefix conflict")` on a
    // ViewCreationFailedException, a BuildFailedException expected.
    let result = s.t.build_target(&["//x:y", "//x/y"]).clone();
    assert_eq!(
        result.get_exit_code(),
        ExitCode::BUILD_FAILURE,
        "{:?}\n{:#?}",
        result.get_failure_detail(),
        errors(&s.t)
    );
    assert!(
        !errors(&s.t)
            .iter()
            .any(|e| e.contains("is a prefix of the other")),
        "Unexpected artifact prefix conflict: {:#?}",
        errors(&s.t)
    );
}

// Regression test for b/184944522.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:468 OutputArtifactConflictTest.testConflictErrorAndAnalysisError
fn test_conflict_error_and_analysis_error(skymeld: bool, minimize_memory: bool) {
    let mut s = set_up(skymeld, minimize_memory);
    s.t.add_options(&["--keep_going"]);
    write_conflict_bzl(&s.t);
    write_first_and_second(&s.t);
    s.t.write(
        "x/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'x', deps = ['//y:y'])",
        ],
    );
    s.t.write(
        "y/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'y', visibility = ['//visibility:private'])",
        ],
    );

    let result =
        s.t.build_target(&["//x:x", "//foo:first", "//foo:second"])
            .clone();
    assert_eq!(
        result.get_exit_code(),
        ExitCode::BUILD_FAILURE,
        "BuildFailedException: {:?}",
        result.get_failure_detail()
    );
    assert_contains_error(
        &s.t,
        "file 'foo/conflict_output' is generated by these conflicting actions:",
    );
    // When targets have conflicting artifacts, one of them "wins" and is successfully built. All
    // of the other targets with conflicting artifacts fail.
    let failures = s.analysis_failures();
    assert!(failures.iter().any(|f| f == "//x:x"), "{failures:?}");
    assert_eq!(failures.len(), 2, "{failures:?}");
    assert_contains_any_of(&failures, &["//foo:first", "//foo:second"]);
}

// Verify that an aspect whose analysis is unfinished doesn't fail the conflict reporting process.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:502 OutputArtifactConflictTest.testConflictErrorAndUnfinishedAspectAnalysis_mergedAnalysisExecution
fn test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution(
    skymeld: bool,
    minimize_memory: bool,
    keep_going: bool,
) {
    let mut s = set_up(skymeld, minimize_memory);
    s.t.add_options(&[&format!("--keep_going={keep_going}")]);
    s.t.write("x/aspect.bzl", BAD_ASPECT);
    s.t.write(
        "x/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "genrule(",
            "    name = \"y\",",
            "    outs = [\"y.bad\"],",
            "    cmd = \"touch $@\",",
            ")",
            "",
            "foo_library(",
            "    name = \"fail_analysis\",",
            "    deps = [\"//private:y\"],",
            ")",
        ],
    );
    s.t.write(
        "x/y/BUILD",
        &["genrule(name = 'y', outs = ['whatever'], cmd = 'touch $@')"],
    );
    s.t.write(
        "private/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'y', visibility = ['//visibility:private'])",
        ],
    );
    s.t.add_options(&[
        "--aspects=//x:aspect.bzl%my_aspect",
        "--output_groups=files",
    ]);

    let error_code = assert_throws_exception_when_building_targets(
        &mut s.t,
        keep_going,
        &["//x/y:y", "//x:y", "//x:fail_analysis"],
    );
    if keep_going {
        assert_eq!(error_code, Some(Code::NotAllTargetsAnalyzed));
        assert_contains_error(&s.t, "One of the output paths 'bazel-out/");
        assert_contains_error(&s.t, "/bin/x/y/whatever' (belonging to //x/y:y)");
        assert_contains_error(&s.t, "/bin/x/y' (belonging to //x:y)");
        assert_contains_error(&s.t, "is a prefix of the other");
        assert_contains_error(&s.t, "Analysis of target '//x:fail_analysis' (config: ");
        assert_contains_error(&s.t, ") failed");

        assert_contains_at_least(&s.analysis_failures(), &["//x:y", "//x:fail_analysis"]);
    } else {
        assert!(
            matches!(
                error_code,
                Some(Code::ArtifactPrefixConflict | Code::ConfiguredValueCreationFailed)
            ),
            "{error_code:?}"
        );
        if minimize_memory {
            // When in minimize-memory mode, the action conflicts are counted as failed analysis,
            // since conflict checking happens during the analysis of each target.
            assert_contains_any_of(
                &s.analysis_failures(),
                &["//x:y", "//x/y:y", "//x:fail_analysis"],
            );
        }
    }
}

// This test is documenting current behavior more than enforcing a contract: it might be ok for
// Bazel to suppress the error message about an action conflict, since the relevant actions are
// not run in this build. (Java's comment continues.) `assume().that(skymeld).isFalse()`
// (b/245923465): no Skymeld variants.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:587 OutputArtifactConflictTest.unusedActionsStillConflict
fn unused_actions_still_conflict(skymeld: bool, minimize_memory: bool) {
    assert!(!skymeld, "assume().that(skymeld).isFalse()");
    let mut s = set_up(skymeld, minimize_memory);
    s.t.write(
        "foo/aspect.bzl",
        &[
            "def _aspect1_impl(target, ctx):",
            "  outfile = ctx.actions.declare_file('aspect.out')",
            "  ctx.actions.run_shell(",
            "    outputs = [outfile],",
            "    progress_message = 'Action for aspect 1',",
            "    command = 'echo \"1\" > ' + outfile.path,",
            "  )",
            "  return [OutputGroupInfo(files1 = [outfile])]",
            "",
            "def _aspect2_impl(target, ctx):",
            "  outfile = ctx.actions.declare_file('aspect.out')",
            "  ctx.actions.run_shell(",
            "    outputs = [outfile],",
            "    progress_message = 'Action for aspect 2',",
            "    command = 'echo \"2\" > ' + outfile.path,",
            "  )",
            "  return [OutputGroupInfo(files2 = [outfile])]",
            "",
            "def _rule_impl(ctx):",
            "  outfile = ctx.actions.declare_file('file.out')",
            "  ctx.actions.run_shell(",
            "    outputs = [outfile],",
            "    progress_message = 'Action for target',",
            "    command = 'touch ' + outfile.path,",
            "  )",
            "  return [DefaultInfo(files = depset([outfile]))]",
            "aspect1 = aspect(implementation = _aspect1_impl)",
            "aspect2 = aspect(implementation = _aspect2_impl)",
            "",
            "bad_rule = rule(implementation = _rule_impl, attrs = {'deps' : attr.label_list(aspects = [aspect1, aspect2])})",
        ],
    );
    s.t.write(
        "foo/BUILD",
        &[
            "load(\"//foo:aspect.bzl\", \"bad_rule\")",
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "",
            "foo_library(",
            "    name = \"dep\",",
            "    srcs = [\"dep.sh\"],",
            ")",
            "",
            "bad_rule(",
            "    name = \"foo\",",
            "    deps = [\":dep\"],",
            ")",
        ],
    );
    s.t.add_options(&["--keep_going"]);
    // If Bazel decides to permit this scenario, the build should succeed instead of throwing here.
    let result = s.t.build_target(&["//foo:foo"]).clone();
    assert_eq!(
        result.get_exit_code(),
        ExitCode::BUILD_FAILURE,
        "BuildFailedException: {:?}",
        result.get_failure_detail()
    );
    let message = result
        .get_failure_detail()
        .map(|d| d.message.clone())
        .unwrap_or_default();
    assert!(
        message.contains("command succeeded, but not all targets were analyzed"),
        "{message}"
    );
    // We successfully built the output file despite the supposed failure.
    let artifacts = s.t.get_artifacts("//foo:foo");
    assert_eq!(artifacts.len(), 1, "{artifacts:?}");
    assert!(
        std::path::Path::new(artifacts[0].get_path().get_path_string()).exists(),
        "{artifacts:?}"
    );
    assert_eq!(analysis_code(&result), Some(Code::NotAllTargetsAnalyzed));
    assert_contains_error(
        &s.t,
        "file 'foo/aspect.out' is generated by these conflicting actions:",
    );
    // Pattern "Aspects: \[//foo:aspect.bzl%aspect[12]], \[//foo:aspect.bzl%aspect[12]]".
    let aspects = |a: &str, b: &str| format!("Aspects: [{a}], [{b}]");
    let a1 = "//foo:aspect.bzl%aspect1";
    let a2 = "//foo:aspect.bzl%aspect2";
    let candidates = [
        aspects(a1, a1),
        aspects(a1, a2),
        aspects(a2, a1),
        aspects(a2, a2),
    ];
    assert!(
        s.t.events().iter().any(|e| e.get_kind() == EventKind::Error
            && candidates
                .iter()
                .any(|c| e.get_message().contains(c.as_str()))),
        "no error matching the aspects pattern among {:#?}",
        errors(&s.t)
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:660 OutputArtifactConflictTest.testMultipleConflictErrors
fn test_multiple_conflict_errors(skymeld: bool, minimize_memory: bool) {
    let mut s = set_up(skymeld, minimize_memory);
    write_conflict_bzl(&s.t);
    write_first_and_second(&s.t);
    s.t.write(
        "x/BUILD",
        &["genrule(name = 'y', outs = ['y'], cmd = 'touch $@')"],
    );
    s.t.write(
        "x/y/BUILD",
        &["genrule(name = 'y', outs = ['whatever'], cmd = 'touch $@')"],
    );

    s.t.add_options(&["--keep_going"]);

    let result =
        s.t.build_target(&["//x/y", "//x:y", "//foo:first", "//foo:second"])
            .clone();
    assert_eq!(
        result.get_exit_code(),
        ExitCode::BUILD_FAILURE,
        "BuildFailedException: {:?}",
        result.get_failure_detail()
    );
    assert_contains_error(
        &s.t,
        "file 'foo/conflict_output' is generated by these conflicting actions:",
    );
    assert_contains_error(&s.t, "One of the output paths 'bazel-out/");
    assert_contains_error(&s.t, "bin/x/y' (belonging to //x:y)");
    assert_contains_error(&s.t, "is a prefix of the other");
    // When targets have conflicting artifacts, one of them "wins" and is successfully built. All
    // of the other targets with conflicting artifacts fail.
    let failures = s.analysis_failures();
    assert_contains_at_least(&failures, &["//x:y", "//x/y:y"]);
    assert_eq!(failures.len(), 3, "{failures:?}");
    assert_contains_any_of(&failures, &["//foo:first", "//foo:second"]);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:692 OutputArtifactConflictTest.repeatedConflictBuild
fn repeated_conflict_build(skymeld: bool, minimize_memory: bool) {
    let mut s = set_up(skymeld, minimize_memory);
    write_conflict_bzl(&s.t);
    write_first_and_second(&s.t);
    for _ in 0..2 {
        // ViewCreationFailedException caused by an ActionConflictException.
        let result = s.t.build_target(&["//foo:first", "//foo:second"]).clone();
        assert_eq!(
            result.get_exit_code(),
            ExitCode::PARSING_FAILURE,
            "ViewCreationFailedException: {:?}",
            result.get_failure_detail()
        );
        assert_eq!(analysis_code(&result), Some(Code::ActionConflict));
        assert_contains_any_of(&s.analysis_failures(), &["//foo:first", "//foo:second"]);
        s.event_listener.analysis_failures.lock().clear();
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:718 OutputArtifactConflictTest.testConflictAfterNullBuild
fn test_conflict_after_null_build(skymeld: bool, minimize_memory: bool, keep_going: bool) {
    let mut s = set_up(skymeld, minimize_memory);
    s.t.add_options(&[
        "--aspects=//x:aspect.bzl%my_aspect",
        "--output_groups=files",
    ]);
    s.t.add_options(&[&format!("--keep_going={keep_going}")]);
    s.t.write(
        "x/BUILD",
        &["genrule(name = 'y', outs = ['y.out'], cmd = 'touch $@')"],
    );
    s.t.write(
        "x/y/BUILD",
        &["genrule(name = 'y', outs = ['whatever'], cmd = 'touch $@')"],
    );
    s.t.write("x/aspect.bzl", BAD_ASPECT);
    // First build: no conflict expected.
    s.build_ok(&["//x/y", "//x:y"]);
    // Null build
    s.build_ok(&["//x/y", "//x:y"]);
    assert_no_errors(&s.t);
    assert!(s.analysis_failures().is_empty());

    // Modify BUILD file to introduce a conflict.
    s.t.write(
        "x/BUILD",
        &["genrule(name = 'y', outs = ['y.bad'], cmd = 'touch $@')"],
    );

    let error_code =
        assert_throws_exception_when_building_targets(&mut s.t, keep_going, &["//x/y", "//x:y"]);
    assert_eq!(error_code, prefix_or_analysis_code(keep_going));
    assert_x_y_prefix_conflict(&s.t);
    assert_errors_size(&s.t, 1);
    assert_contains_any_of(&s.analysis_failures(), &["//x:y", "//x/y:y"]);
    // We don't know if the conflict is triggered by the aspect(//x:y) or //x/y:y
    if s.skip_the_rest_if_skymeld_and_minimize_memory() {
        return;
    }
    assert_eq!(s.first_event_aspect(), "//x:aspect.bzl%my_aspect");
}

// There exists a discrepancy between skymeld and noskymeld modes in case of --keep_going.
// noskymeld: bazel would stop at the end of the analysis phase and build nothing.
// skymeld: we either finish building one of the 2 conflicting artifacts, or none at all.
//
// The overall build would still fail in both cases.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:775 OutputArtifactConflictTest.testTwoConflictingTargets_keepGoing_behaviorDifferences
fn test_two_conflicting_targets_keep_going_behavior_differences(
    skymeld: bool,
    minimize_memory: bool,
) {
    let mut s = set_up(skymeld, minimize_memory);
    s.t.add_options(&["--keep_going"]);
    s.t.write(
        "x/BUILD",
        &["genrule(name = 'y', outs = ['y'], cmd = 'touch $@')"],
    );
    s.t.write(
        "x/y/BUILD",
        &["genrule(name = 'y', outs = ['whatever'], cmd = 'touch $@')"],
    );

    let error_code =
        assert_throws_exception_when_building_targets(&mut s.t, true, &["//x:y", "//x/y:y"]);
    assert_eq!(error_code, Some(Code::NotAllTargetsAnalyzed));

    if minimize_memory {
        // The states might have been dropped, so we can't check further here.
        return;
    }

    let only_path = |target: &str| {
        let artifacts = s.t.get_artifacts(target);
        assert_eq!(artifacts.len(), 1, "{target}: {artifacts:?}");
        std::path::PathBuf::from(artifacts[0].get_path().get_path_string())
    };
    let output_xy = only_path("//x:y");
    let output_xyy = only_path("//x/y:y");

    if skymeld {
        // Verify that these 2 conflicting artifacts can't both exist.
        assert!(!(output_xyy.is_file() && output_xy.is_file()));
    } else {
        // Verify that none of the output artifacts were built.
        assert!(!output_xy.exists(), "{}", output_xy.display());
        assert!(!output_xyy.exists(), "{}", output_xyy.display());
    }
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:804 OutputArtifactConflictTest.dependencyHasConflict_keepGoing_bothTopLevelTargetsFail
fn dependency_has_conflict_keep_going_both_top_level_targets_fail(
    skymeld: bool,
    minimize_memory: bool,
) {
    let mut s = set_up(skymeld, minimize_memory);
    s.t.add_options(&["--keep_going"]);
    write_conflict_bzl(&s.t);
    s.t.write(
        "foo/dummy.bzl",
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
            "    return [DefaultInfo(files = depset([output]))]",
            "",
            "dummy = rule(",
            "    implementation = _impl,",
            "    attrs = {",
            "        \"srcs\": attr.label_list(allow_files = True),",
            "        \"deps\": attr.label_list(providers = [DefaultInfo]),",
            "    },",
            ")",
        ],
    );
    s.t.write(
        "foo/BUILD",
        &[
            "load(\"//foo:conflict.bzl\", \"my_rule\")",
            "load(\"//foo:dummy.bzl\", \"dummy\")",
            "",
            "my_rule(name = \"conflict_first\")",
            "",
            "my_rule(",
            "    name = \"conflict_second\",",
            "    deps = [\":conflict_first\"],",
            ")",
            "",
            "dummy(",
            "    name = \"top_level_a\",",
            "    deps = [\":conflict_second\"],",
            ")",
            "",
            "dummy(",
            "    name = \"top_level_b\",",
            "    deps = [\":conflict_second\"],",
            ")",
        ],
    );
    let result =
        s.t.build_target(&["//foo:top_level_a", "//foo:top_level_b"])
            .clone();
    assert_eq!(
        result.get_exit_code(),
        ExitCode::BUILD_FAILURE,
        "BuildFailedException: {:?}",
        result.get_failure_detail()
    );
    assert_contains_error(
        &s.t,
        "file 'foo/conflict_output' is generated by these conflicting actions:",
    );
    assert_contains_exactly(
        &s.analysis_failures(),
        &["//foo:top_level_a", "//foo:top_level_b"],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:870 OutputArtifactConflictTest.conflict_noTrackIncrementalState_detected
fn conflict_no_track_incremental_state_detected(skymeld: bool, minimize_memory: bool) {
    assert!(minimize_memory, "assume().that(minimizeMemory).isTrue()");
    let mut s = set_up(skymeld, minimize_memory);
    write_conflict_bzl(&s.t);
    write_first_and_second(&s.t);

    let result = s.t.build_target(&["//foo:first", "//foo:second"]).clone();
    assert_eq!(
        result.get_exit_code(),
        ExitCode::PARSING_FAILURE,
        "ViewCreationFailedException: {:?}",
        result.get_failure_detail()
    );
    assert_contains_error(
        &s.t,
        "file 'foo/conflict_output' is generated by these conflicting actions:",
    );
}

fn directory_with_nested(skymeld: bool, minimize_memory: bool, bzl: &[&str]) {
    let mut s = set_up(skymeld, minimize_memory);
    s.t.write("foo/conflict.bzl", bzl);
    s.t.write(
        "foo/BUILD",
        &[
            "load(\":conflict.bzl\", \"my_rule\")",
            "",
            "my_rule(name = \"bar\")",
        ],
    );

    let result = s.t.build_target(&["//foo:bar"]).clone();
    assert_eq!(
        result.get_exit_code(),
        ExitCode::PARSING_FAILURE,
        "ViewCreationFailedException: {:?}",
        result.get_failure_detail()
    );
    assert_contains_error(&s.t, "One of the output paths");
    assert_contains_error(&s.t, "is a prefix of the other");
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:890 OutputArtifactConflictTest.directoryWithNestedFile
fn directory_with_nested_file(skymeld: bool, minimize_memory: bool) {
    directory_with_nested(
        skymeld,
        minimize_memory,
        &[
            "def _impl(ctx):",
            "    dir = ctx.actions.declare_directory(ctx.label.name + \".dir\")",
            "    file = ctx.actions.declare_file(ctx.label.name + \".dir/file.txt\")",
            "    ctx.actions.run_shell(",
            "        outputs = [dir, file],",
            "        command = \"mkdir -p $1 && touch $2\",",
            "        arguments = [dir.path, file.path],",
            "    )",
            "    return [DefaultInfo(files = depset([dir, file]))]",
            "",
            "my_rule = rule(implementation = _impl)",
        ],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:920 OutputArtifactConflictTest.directoryWithNestedDirectory
fn directory_with_nested_directory(skymeld: bool, minimize_memory: bool) {
    directory_with_nested(
        skymeld,
        minimize_memory,
        &[
            "def _impl(ctx):",
            "    dir = ctx.actions.declare_directory(ctx.label.name + \".dir\")",
            "    subdir = ctx.actions.declare_directory(ctx.label.name + \".dir/subdir\")",
            "    ctx.actions.run_shell(",
            "        outputs = [dir, subdir],",
            "        command = \"mkdir -p $1 && mkdir -p $2\",",
            "        arguments = [dir.path, subdir.path],",
            "    )",
            "    return [DefaultInfo(files = depset([dir, subdir]))]",
            "",
            "my_rule = rule(implementation = _impl)",
        ],
    );
}

/// The `@TestParameter` combinations: `name => case(skymeld, minimizeMemory, ...)`.
macro_rules! parameterized {
    ($($name:ident => $case:ident($($arg:expr),*);)*) => {
        $(
            #[test]
            fn $name() {
                $case($($arg),*);
            }
        )*
    };
}

parameterized! {
    test_artifact_prefix_skymeld_true_minimize_memory_true_keep_going_true_modify_build_file_true => test_artifact_prefix(true, true, true, true);
    test_artifact_prefix_skymeld_true_minimize_memory_true_keep_going_true_modify_build_file_false => test_artifact_prefix(true, true, true, false);
    test_artifact_prefix_skymeld_true_minimize_memory_true_keep_going_false_modify_build_file_true => test_artifact_prefix(true, true, false, true);
    test_artifact_prefix_skymeld_true_minimize_memory_true_keep_going_false_modify_build_file_false => test_artifact_prefix(true, true, false, false);
    test_artifact_prefix_skymeld_true_minimize_memory_false_keep_going_true_modify_build_file_true => test_artifact_prefix(true, false, true, true);
    test_artifact_prefix_skymeld_true_minimize_memory_false_keep_going_true_modify_build_file_false => test_artifact_prefix(true, false, true, false);
    test_artifact_prefix_skymeld_true_minimize_memory_false_keep_going_false_modify_build_file_true => test_artifact_prefix(true, false, false, true);
    test_artifact_prefix_skymeld_true_minimize_memory_false_keep_going_false_modify_build_file_false => test_artifact_prefix(true, false, false, false);
    test_artifact_prefix_skymeld_false_minimize_memory_true_keep_going_true_modify_build_file_true => test_artifact_prefix(false, true, true, true);
    test_artifact_prefix_skymeld_false_minimize_memory_true_keep_going_true_modify_build_file_false => test_artifact_prefix(false, true, true, false);
    test_artifact_prefix_skymeld_false_minimize_memory_true_keep_going_false_modify_build_file_true => test_artifact_prefix(false, true, false, true);
    test_artifact_prefix_skymeld_false_minimize_memory_true_keep_going_false_modify_build_file_false => test_artifact_prefix(false, true, false, false);
    test_artifact_prefix_skymeld_false_minimize_memory_false_keep_going_true_modify_build_file_true => test_artifact_prefix(false, false, true, true);
    test_artifact_prefix_skymeld_false_minimize_memory_false_keep_going_true_modify_build_file_false => test_artifact_prefix(false, false, true, false);
    test_artifact_prefix_skymeld_false_minimize_memory_false_keep_going_false_modify_build_file_true => test_artifact_prefix(false, false, false, true);
    test_artifact_prefix_skymeld_false_minimize_memory_false_keep_going_false_modify_build_file_false => test_artifact_prefix(false, false, false, false);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_true_minimize_memory_true_keep_going_true_modify_build_file_true => test_aspect_artifact_shares_prefix_with_target_artifact(true, true, true, true);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_true_minimize_memory_true_keep_going_true_modify_build_file_false => test_aspect_artifact_shares_prefix_with_target_artifact(true, true, true, false);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_true_minimize_memory_true_keep_going_false_modify_build_file_true => test_aspect_artifact_shares_prefix_with_target_artifact(true, true, false, true);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_true_minimize_memory_true_keep_going_false_modify_build_file_false => test_aspect_artifact_shares_prefix_with_target_artifact(true, true, false, false);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_true_minimize_memory_false_keep_going_true_modify_build_file_true => test_aspect_artifact_shares_prefix_with_target_artifact(true, false, true, true);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_true_minimize_memory_false_keep_going_true_modify_build_file_false => test_aspect_artifact_shares_prefix_with_target_artifact(true, false, true, false);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_true_minimize_memory_false_keep_going_false_modify_build_file_true => test_aspect_artifact_shares_prefix_with_target_artifact(true, false, false, true);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_true_minimize_memory_false_keep_going_false_modify_build_file_false => test_aspect_artifact_shares_prefix_with_target_artifact(true, false, false, false);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_false_minimize_memory_true_keep_going_true_modify_build_file_true => test_aspect_artifact_shares_prefix_with_target_artifact(false, true, true, true);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_false_minimize_memory_true_keep_going_true_modify_build_file_false => test_aspect_artifact_shares_prefix_with_target_artifact(false, true, true, false);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_false_minimize_memory_true_keep_going_false_modify_build_file_true => test_aspect_artifact_shares_prefix_with_target_artifact(false, true, false, true);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_false_minimize_memory_true_keep_going_false_modify_build_file_false => test_aspect_artifact_shares_prefix_with_target_artifact(false, true, false, false);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_false_minimize_memory_false_keep_going_true_modify_build_file_true => test_aspect_artifact_shares_prefix_with_target_artifact(false, false, true, true);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_false_minimize_memory_false_keep_going_true_modify_build_file_false => test_aspect_artifact_shares_prefix_with_target_artifact(false, false, true, false);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_false_minimize_memory_false_keep_going_false_modify_build_file_true => test_aspect_artifact_shares_prefix_with_target_artifact(false, false, false, true);
    test_aspect_artifact_shares_prefix_with_target_artifact_skymeld_false_minimize_memory_false_keep_going_false_modify_build_file_false => test_aspect_artifact_shares_prefix_with_target_artifact(false, false, false, false);
    test_aspect_artifact_prefix_skymeld_true_minimize_memory_true_keep_going_true_modify_build_file_true => test_aspect_artifact_prefix(true, true, true, true);
    test_aspect_artifact_prefix_skymeld_true_minimize_memory_true_keep_going_true_modify_build_file_false => test_aspect_artifact_prefix(true, true, true, false);
    test_aspect_artifact_prefix_skymeld_true_minimize_memory_true_keep_going_false_modify_build_file_true => test_aspect_artifact_prefix(true, true, false, true);
    test_aspect_artifact_prefix_skymeld_true_minimize_memory_true_keep_going_false_modify_build_file_false => test_aspect_artifact_prefix(true, true, false, false);
    test_aspect_artifact_prefix_skymeld_true_minimize_memory_false_keep_going_true_modify_build_file_true => test_aspect_artifact_prefix(true, false, true, true);
    test_aspect_artifact_prefix_skymeld_true_minimize_memory_false_keep_going_true_modify_build_file_false => test_aspect_artifact_prefix(true, false, true, false);
    test_aspect_artifact_prefix_skymeld_true_minimize_memory_false_keep_going_false_modify_build_file_true => test_aspect_artifact_prefix(true, false, false, true);
    test_aspect_artifact_prefix_skymeld_true_minimize_memory_false_keep_going_false_modify_build_file_false => test_aspect_artifact_prefix(true, false, false, false);
    test_aspect_artifact_prefix_skymeld_false_minimize_memory_true_keep_going_true_modify_build_file_true => test_aspect_artifact_prefix(false, true, true, true);
    test_aspect_artifact_prefix_skymeld_false_minimize_memory_true_keep_going_true_modify_build_file_false => test_aspect_artifact_prefix(false, true, true, false);
    test_aspect_artifact_prefix_skymeld_false_minimize_memory_true_keep_going_false_modify_build_file_true => test_aspect_artifact_prefix(false, true, false, true);
    test_aspect_artifact_prefix_skymeld_false_minimize_memory_true_keep_going_false_modify_build_file_false => test_aspect_artifact_prefix(false, true, false, false);
    test_aspect_artifact_prefix_skymeld_false_minimize_memory_false_keep_going_true_modify_build_file_true => test_aspect_artifact_prefix(false, false, true, true);
    test_aspect_artifact_prefix_skymeld_false_minimize_memory_false_keep_going_true_modify_build_file_false => test_aspect_artifact_prefix(false, false, true, false);
    test_aspect_artifact_prefix_skymeld_false_minimize_memory_false_keep_going_false_modify_build_file_true => test_aspect_artifact_prefix(false, false, false, true);
    test_aspect_artifact_prefix_skymeld_false_minimize_memory_false_keep_going_false_modify_build_file_false => test_aspect_artifact_prefix(false, false, false, false);
    test_invalidated_conflict_skymeld_true_minimize_memory_true => test_invalidated_conflict(true, true);
    test_invalidated_conflict_skymeld_true_minimize_memory_false => test_invalidated_conflict(true, false);
    test_invalidated_conflict_skymeld_false_minimize_memory_true => test_invalidated_conflict(false, true);
    test_invalidated_conflict_skymeld_false_minimize_memory_false => test_invalidated_conflict(false, false);
    test_new_target_conflict_skymeld_true_minimize_memory_true_keep_going_true => test_new_target_conflict(true, true, true);
    test_new_target_conflict_skymeld_true_minimize_memory_true_keep_going_false => test_new_target_conflict(true, true, false);
    test_new_target_conflict_skymeld_true_minimize_memory_false_keep_going_true => test_new_target_conflict(true, false, true);
    test_new_target_conflict_skymeld_true_minimize_memory_false_keep_going_false => test_new_target_conflict(true, false, false);
    test_new_target_conflict_skymeld_false_minimize_memory_true_keep_going_true => test_new_target_conflict(false, true, true);
    test_new_target_conflict_skymeld_false_minimize_memory_true_keep_going_false => test_new_target_conflict(false, true, false);
    test_new_target_conflict_skymeld_false_minimize_memory_false_keep_going_true => test_new_target_conflict(false, false, true);
    test_new_target_conflict_skymeld_false_minimize_memory_false_keep_going_false => test_new_target_conflict(false, false, false);
    test_two_overlapping_builds_has_no_conflict_skymeld_true_minimize_memory_true_keep_going_true => test_two_overlapping_builds_has_no_conflict(true, true, true);
    test_two_overlapping_builds_has_no_conflict_skymeld_true_minimize_memory_true_keep_going_false => test_two_overlapping_builds_has_no_conflict(true, true, false);
    test_two_overlapping_builds_has_no_conflict_skymeld_true_minimize_memory_false_keep_going_true => test_two_overlapping_builds_has_no_conflict(true, false, true);
    test_two_overlapping_builds_has_no_conflict_skymeld_true_minimize_memory_false_keep_going_false => test_two_overlapping_builds_has_no_conflict(true, false, false);
    test_two_overlapping_builds_has_no_conflict_skymeld_false_minimize_memory_true_keep_going_true => test_two_overlapping_builds_has_no_conflict(false, true, true);
    test_two_overlapping_builds_has_no_conflict_skymeld_false_minimize_memory_true_keep_going_false => test_two_overlapping_builds_has_no_conflict(false, true, false);
    test_two_overlapping_builds_has_no_conflict_skymeld_false_minimize_memory_false_keep_going_true => test_two_overlapping_builds_has_no_conflict(false, false, true);
    test_two_overlapping_builds_has_no_conflict_skymeld_false_minimize_memory_false_keep_going_false => test_two_overlapping_builds_has_no_conflict(false, false, false);
    test_failing_targets_do_not_cause_action_conflicts_skymeld_true_minimize_memory_true => test_failing_targets_do_not_cause_action_conflicts(true, true);
    test_failing_targets_do_not_cause_action_conflicts_skymeld_true_minimize_memory_false => test_failing_targets_do_not_cause_action_conflicts(true, false);
    test_failing_targets_do_not_cause_action_conflicts_skymeld_false_minimize_memory_true => test_failing_targets_do_not_cause_action_conflicts(false, true);
    test_failing_targets_do_not_cause_action_conflicts_skymeld_false_minimize_memory_false => test_failing_targets_do_not_cause_action_conflicts(false, false);
    test_conflict_error_and_analysis_error_skymeld_true_minimize_memory_true => test_conflict_error_and_analysis_error(true, true);
    test_conflict_error_and_analysis_error_skymeld_true_minimize_memory_false => test_conflict_error_and_analysis_error(true, false);
    test_conflict_error_and_analysis_error_skymeld_false_minimize_memory_true => test_conflict_error_and_analysis_error(false, true);
    test_conflict_error_and_analysis_error_skymeld_false_minimize_memory_false => test_conflict_error_and_analysis_error(false, false);
    test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution_skymeld_true_minimize_memory_true_keep_going_true => test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution(true, true, true);
    test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution_skymeld_true_minimize_memory_true_keep_going_false => test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution(true, true, false);
    test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution_skymeld_true_minimize_memory_false_keep_going_true => test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution(true, false, true);
    test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution_skymeld_true_minimize_memory_false_keep_going_false => test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution(true, false, false);
    test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution_skymeld_false_minimize_memory_true_keep_going_true => test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution(false, true, true);
    test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution_skymeld_false_minimize_memory_true_keep_going_false => test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution(false, true, false);
    test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution_skymeld_false_minimize_memory_false_keep_going_true => test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution(false, false, true);
    test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution_skymeld_false_minimize_memory_false_keep_going_false => test_conflict_error_and_unfinished_aspect_analysis_merged_analysis_execution(false, false, false);
    unused_actions_still_conflict_skymeld_false_minimize_memory_true => unused_actions_still_conflict(false, true);
    unused_actions_still_conflict_skymeld_false_minimize_memory_false => unused_actions_still_conflict(false, false);
    test_multiple_conflict_errors_skymeld_true_minimize_memory_true => test_multiple_conflict_errors(true, true);
    test_multiple_conflict_errors_skymeld_true_minimize_memory_false => test_multiple_conflict_errors(true, false);
    test_multiple_conflict_errors_skymeld_false_minimize_memory_true => test_multiple_conflict_errors(false, true);
    test_multiple_conflict_errors_skymeld_false_minimize_memory_false => test_multiple_conflict_errors(false, false);
    repeated_conflict_build_skymeld_true_minimize_memory_true => repeated_conflict_build(true, true);
    repeated_conflict_build_skymeld_true_minimize_memory_false => repeated_conflict_build(true, false);
    repeated_conflict_build_skymeld_false_minimize_memory_true => repeated_conflict_build(false, true);
    repeated_conflict_build_skymeld_false_minimize_memory_false => repeated_conflict_build(false, false);
    test_conflict_after_null_build_skymeld_true_minimize_memory_true_keep_going_true => test_conflict_after_null_build(true, true, true);
    test_conflict_after_null_build_skymeld_true_minimize_memory_true_keep_going_false => test_conflict_after_null_build(true, true, false);
    test_conflict_after_null_build_skymeld_true_minimize_memory_false_keep_going_true => test_conflict_after_null_build(true, false, true);
    test_conflict_after_null_build_skymeld_true_minimize_memory_false_keep_going_false => test_conflict_after_null_build(true, false, false);
    test_conflict_after_null_build_skymeld_false_minimize_memory_true_keep_going_true => test_conflict_after_null_build(false, true, true);
    test_conflict_after_null_build_skymeld_false_minimize_memory_true_keep_going_false => test_conflict_after_null_build(false, true, false);
    test_conflict_after_null_build_skymeld_false_minimize_memory_false_keep_going_true => test_conflict_after_null_build(false, false, true);
    test_conflict_after_null_build_skymeld_false_minimize_memory_false_keep_going_false => test_conflict_after_null_build(false, false, false);
    test_two_conflicting_targets_keep_going_behavior_differences_skymeld_true_minimize_memory_true => test_two_conflicting_targets_keep_going_behavior_differences(true, true);
    test_two_conflicting_targets_keep_going_behavior_differences_skymeld_true_minimize_memory_false => test_two_conflicting_targets_keep_going_behavior_differences(true, false);
    test_two_conflicting_targets_keep_going_behavior_differences_skymeld_false_minimize_memory_true => test_two_conflicting_targets_keep_going_behavior_differences(false, true);
    test_two_conflicting_targets_keep_going_behavior_differences_skymeld_false_minimize_memory_false => test_two_conflicting_targets_keep_going_behavior_differences(false, false);
    dependency_has_conflict_keep_going_both_top_level_targets_fail_skymeld_true_minimize_memory_true => dependency_has_conflict_keep_going_both_top_level_targets_fail(true, true);
    dependency_has_conflict_keep_going_both_top_level_targets_fail_skymeld_true_minimize_memory_false => dependency_has_conflict_keep_going_both_top_level_targets_fail(true, false);
    dependency_has_conflict_keep_going_both_top_level_targets_fail_skymeld_false_minimize_memory_true => dependency_has_conflict_keep_going_both_top_level_targets_fail(false, true);
    dependency_has_conflict_keep_going_both_top_level_targets_fail_skymeld_false_minimize_memory_false => dependency_has_conflict_keep_going_both_top_level_targets_fail(false, false);
    conflict_no_track_incremental_state_detected_skymeld_true_minimize_memory_true => conflict_no_track_incremental_state_detected(true, true);
    conflict_no_track_incremental_state_detected_skymeld_false_minimize_memory_true => conflict_no_track_incremental_state_detected(false, true);
    directory_with_nested_file_skymeld_true_minimize_memory_true => directory_with_nested_file(true, true);
    directory_with_nested_file_skymeld_true_minimize_memory_false => directory_with_nested_file(true, false);
    directory_with_nested_file_skymeld_false_minimize_memory_true => directory_with_nested_file(false, true);
    directory_with_nested_file_skymeld_false_minimize_memory_false => directory_with_nested_file(false, false);
    directory_with_nested_directory_skymeld_true_minimize_memory_true => directory_with_nested_directory(true, true);
    directory_with_nested_directory_skymeld_true_minimize_memory_false => directory_with_nested_directory(true, false);
    directory_with_nested_directory_skymeld_false_minimize_memory_true => directory_with_nested_directory(false, true);
    directory_with_nested_directory_skymeld_false_minimize_memory_false => directory_with_nested_directory(false, false);
}
