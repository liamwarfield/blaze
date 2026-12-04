//! Port of `OutputArtifactConflictTest`
//! (src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java): the
//! cases that build conflicting targets across commands of one server, which exercise the inputs
//! of `SkyframeBuildView.shouldCheckForConflicts` that outlive a command (review of the Skymeld
//! port, round 2, R2-1).
//!
//! The class's `@TestParameter`s are `skymeld` and `minimizeMemory`; the cases' own `keepGoing`
//! joins them in the test names. Ported so far: `minimizeMemory = false` (the server keeps its
//! graph; with `true` the state is not kept and a server behaves as one process per command).
//! The other cases of the class (prefix conflicts within one build, aspects, directories,
//! unfinished aspect analysis) are not ported yet.
//!
//! PORT: Java asserts the class of the exception `buildTarget` throws; here the command's failure
//! detail (its analysis code, which Java's helper reads from the exception too).

use std::sync::Arc;

use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::EventKind;
use blaze_protos::failure_details::analysis::Code;
use blaze_protos::failure_details::failure_detail::Category;
use blaze_runtime::command::BlazeCommandResult;
use blaze_sky_exec::events::downcast_event;
use blaze_sky_top::analysis_failure_event::AnalysisFailureEvent;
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
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:82 OutputArtifactConflictTest.setup
fn set_up(skymeld: bool) -> Test {
    let mut t = BuildIntegrationTestCase::new();
    let event_listener = Arc::new(AnalysisFailureEventListener::default());
    t.register_subscriber(event_listener.clone());
    t.add_options(&[&format!(
        "--experimental_merged_skyframe_analysis_execution={skymeld}"
    )]);
    Test { t, event_listener }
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
        blaze_util::exit_code::ExitCode::BUILD_FAILURE
    } else {
        blaze_util::exit_code::ExitCode::PARSING_FAILURE
    };
    assert_eq!(
        result.get_exit_code(),
        expected,
        "{:?}",
        result.get_failure_detail()
    );
    analysis_code(&result)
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
        "no error containing {expected:?}"
    );
}

fn contains_any_of(actual: &[String], expected: &[&str]) -> bool {
    actual.iter().any(|a| expected.contains(&a.as_str()))
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:343 OutputArtifactConflictTest.testInvalidatedConflict
fn test_invalidated_conflict(skymeld: bool) {
    let Test {
        mut t,
        event_listener,
    } = set_up(skymeld);
    write_conflict_bzl(&t);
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

    let result = t.build_target(&["//foo:first", "//foo:second"]).clone();
    assert_eq!(
        result.get_exit_code(),
        blaze_util::exit_code::ExitCode::PARSING_FAILURE,
        "ViewCreationFailedException: {:?}",
        result.get_failure_detail()
    );
    assert!(contains_any_of(
        &event_listener.analysis_failures.lock(),
        &["//foo:first", "//foo:second"]
    ));

    t.write(
        "foo/BUILD",
        &[
            "load(\"//foo:conflict.bzl\", \"my_rule\")",
            "",
            "my_rule(name = \"first\")",
        ],
    );
    t.clear_events();
    let result = t.build_target(&["//foo:first"]).clone();
    assert!(result.is_success(), "{:?}", result.get_failure_detail());

    assert_no_warnings_or_errors(&t);
}

#[test]
fn test_invalidated_conflict_skymeld_true_minimize_memory_false() {
    test_invalidated_conflict(true);
}

#[test]
fn test_invalidated_conflict_skymeld_false_minimize_memory_false() {
    test_invalidated_conflict(false);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:372 OutputArtifactConflictTest.testNewTargetConflict
fn test_new_target_conflict(skymeld: bool, keep_going: bool) {
    let Test {
        mut t,
        event_listener,
    } = set_up(skymeld);
    t.add_options(&[&format!("--keep_going={keep_going}")]);
    write_conflict_bzl(&t);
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
    let result = t.build_target(&["//foo:first"]).clone();
    assert!(result.is_success(), "{:?}", result.get_failure_detail());
    assert_no_warnings_or_errors(&t);

    let error_code = assert_throws_exception_when_building_targets(
        &mut t,
        keep_going,
        &["//foo:first", "//foo:second"],
    );
    assert_eq!(
        error_code,
        Some(if keep_going {
            Code::NotAllTargetsAnalyzed
        } else {
            Code::ActionConflict
        })
    );
    assert_contains_error(
        &t,
        "file 'foo/conflict_output' is generated by these conflicting actions:",
    );
    let failures = event_listener.analysis_failures.lock();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(contains_any_of(&failures, &["//foo:first", "//foo:second"]));
}

#[test]
fn test_new_target_conflict_skymeld_true_minimize_memory_false_keep_going_true() {
    test_new_target_conflict(true, true);
}

#[test]
fn test_new_target_conflict_skymeld_true_minimize_memory_false_keep_going_false() {
    test_new_target_conflict(true, false);
}

#[test]
fn test_new_target_conflict_skymeld_false_minimize_memory_false_keep_going_true() {
    test_new_target_conflict(false, true);
}

#[test]
fn test_new_target_conflict_skymeld_false_minimize_memory_false_keep_going_false() {
    test_new_target_conflict(false, false);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/OutputArtifactConflictTest.java:718 OutputArtifactConflictTest.testConflictAfterNullBuild
fn test_conflict_after_null_build(skymeld: bool, keep_going: bool) {
    let Test {
        mut t,
        event_listener,
    } = set_up(skymeld);
    t.add_options(&[
        "--aspects=//x:aspect.bzl%my_aspect",
        "--output_groups=files",
    ]);
    t.add_options(&[&format!("--keep_going={keep_going}")]);
    t.write(
        "x/BUILD",
        &["genrule(name = 'y', outs = ['y.out'], cmd = 'touch $@')"],
    );
    t.write(
        "x/y/BUILD",
        &["genrule(name = 'y', outs = ['whatever'], cmd = 'touch $@')"],
    );
    t.write(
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
            "    return [OutputGroupInfo(",
            "        files = depset(conflict_outputs),",
            "    )]",
            "",
            "my_aspect = aspect(implementation = _aspect_impl)",
        ],
    );
    // First build: no conflict expected.
    t.build_target(&["//x/y", "//x:y"]);
    // Null build
    t.build_target(&["//x/y", "//x:y"]);
    let errors: Vec<String> = t
        .events()
        .iter()
        .filter(|e| e.get_kind() == EventKind::Error)
        .map(|e| e.get_message().to_string())
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(event_listener.analysis_failures.lock().is_empty());

    // Modify BUILD file to introduce a conflict.
    t.write(
        "x/BUILD",
        &["genrule(name = 'y', outs = ['y.bad'], cmd = 'touch $@')"],
    );

    let error_code =
        assert_throws_exception_when_building_targets(&mut t, keep_going, &["//x/y", "//x:y"]);
    let failure_message = t
        .get_last_command_result()
        .and_then(|r| r.get_failure_detail())
        .map(|d| d.message.clone())
        .unwrap_or_default();
    assert_eq!(
        error_code,
        Some(if keep_going {
            Code::NotAllTargetsAnalyzed
        } else {
            Code::ArtifactPrefixConflict
        })
    );
    // TestConstants.PRODUCT_NAME is "bazel".
    assert_contains_error(&t, "One of the output paths 'bazel-out/");
    assert_contains_error(&t, "/bin/x/y/whatever' (belonging to //x/y:y)");
    assert_contains_error(&t, "/bin/x/y' (belonging to //x:y)");
    assert_contains_error(&t, "is a prefix of the other");
    let mut errors: Vec<String> = t
        .events()
        .iter()
        .filter(|e| e.get_kind() == EventKind::Error)
        .map(|e| e.get_message().to_string())
        .collect();
    // PORT: Java's `buildTarget` calls `BuildTool.buildTargets`, which throws; the fixture's
    // command goes through `BuildTool.processRequest`, whose `reportExceptionError` reports the
    // exception's message as one more error (BuildTool.java:970). That report is not counted.
    if let Some(i) = errors.iter().rposition(|m| *m == failure_message) {
        errors.remove(i);
    }
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(contains_any_of(
        &event_listener.analysis_failures.lock(),
        &["//x:y", "//x/y:y"]
    ));
    // We don't know if the conflict is triggered by the aspect(//x:y) or //x/y:y
    // (skipTheRestIfSkymeldAndMinimizeMemory: minimizeMemory is false here.)
    assert_eq!(
        event_listener.event_id_aspects.lock()[0],
        "//x:aspect.bzl%my_aspect"
    );
}

#[test]
fn test_conflict_after_null_build_skymeld_true_minimize_memory_false_keep_going_true() {
    test_conflict_after_null_build(true, true);
}

#[test]
fn test_conflict_after_null_build_skymeld_true_minimize_memory_false_keep_going_false() {
    test_conflict_after_null_build(true, false);
}

#[test]
fn test_conflict_after_null_build_skymeld_false_minimize_memory_false_keep_going_true() {
    test_conflict_after_null_build(false, true);
}

#[test]
fn test_conflict_after_null_build_skymeld_false_minimize_memory_false_keep_going_false() {
    test_conflict_after_null_build(false, false);
}
