//! Port of `src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java` (an
//! `AnalysisTestCase` through `BuildViewTestBase`).

use indexmap::IndexSet;

use crate::analysis_failure_event::{AnalysisFailureEvent, LoadingFailureEvent};
use crate::build_view::AnalysisResult;
use crate::build_view::filter_tests_by_targets;
use crate::testing::build_view_test_case::parse_label;
use crate::testing::build_view_test_case::{UpdateError, get_files_to_build};
use crate::testing::test_rule_class_provider::{MockRule, TestRuleClassProvider};
use crate::testing::{AnalysisTestCase, BuildViewTestCase, Flag, has_error};
use blaze_actions::actions::fail_action::FailAction;
use blaze_analysis::configured_target::ConfiguredTarget;
use blaze_analysis::rule::actions_util::can_be_shared;
use blaze_analysis::rule::artifact_roots::to_actions_root;
use blaze_analysis::rule::rule_error_consumer::AnalysisRootCauseEvent;
use blaze_cmdline::Label;
use blaze_cmdline::repository_name::MAIN;
use blaze_events::RegexOutputFilter;
use blaze_packages::attribute::attr;
use blaze_packages::types::{AttrValue, FileTypeSet, Type};
use blaze_util::java_regex::Pattern;
use blaze_vfs::PathFragment;

fn new_test() -> AnalysisTestCase {
    BuildViewTestCase::analysis_test_case()
}

// Java: BuildViewTest.directoryArtifactInRoot
#[test]
fn directory_artifact_in_root() {
    let mut t = new_test();
    t.scratch.file(
        "BUILD",
        &["genrule(name = 'slurps_dir', srcs = ['.'], outs = ['out'], cmd = 'touch $@')"],
    );
    // Expect no errors.
    t.update(&["//:slurps_dir"]).unwrap();
}

// Java: BuildViewTest.testRuleConfiguredTarget
#[test]
fn test_rule_configured_target() {
    let mut t = new_test();
    t.scratch.file(
        "pkg/BUILD",
        &["genrule(name='foo',\n        cmd = '',\n        srcs=['a.src'],\n        outs=['a.out'])\n"],
    );
    t.update(&["//pkg:foo"]).unwrap();
    let rule_target = t.get_target("//pkg:foo").unwrap();
    assert_eq!(rule_target.as_rule().unwrap().get_rule_class(), "genrule");

    let rule_ctat = t.get_configured_target_and_data("//pkg:foo").unwrap();

    // PORT: isSameInstanceAs: the same rule of the same loaded package.
    assert!(std::sync::Arc::ptr_eq(
        rule_ctat.get_target().as_rule().unwrap(),
        rule_target.as_rule().unwrap()
    ));
}

// Java: BuildViewTest.testFilterByTargets
#[test]
fn test_filter_by_targets() {
    let mut t = new_test();
    t.scratch.file(
        "tests/BUILD",
        &[r#"load('//test_defs:foo_test.bzl', 'foo_test')
foo_test(name = 'small_test_1',
        srcs = ['small_test_1.sh'],
        data = [':xUnit'],
        size = 'small',
        tags = ['tag1'])

foo_test(name = 'small_test_2',
        srcs = ['small_test_2.sh'],
        size = 'small',
        tags = ['tag2'])


test_suite( name = 'smallTests', tags=['small'])
"#],
    );
    //scratch.file("tests/small_test_1.py");

    t.update(&["//tests:smallTests"]).unwrap();
    let test1 = t
        .get_configured_target_and_data("//tests:small_test_1")
        .unwrap();
    let test2 = t
        .get_configured_target_and_data("//tests:small_test_2")
        .unwrap();
    let suite = t
        .get_configured_target_and_data("//tests:smallTests")
        .unwrap();

    let test1_ct = test1.get_configured_target().clone();
    let test2_ct = test2.get_configured_target().clone();
    let suite_ct = suite.get_configured_target().clone();
    t.assert_no_events(); // start from a clean slate

    let targets = vec![test1_ct, test2_ct, suite_ct];
    let allowed: IndexSet<_> = [test1.get_target_label(), suite.get_target_label()]
        .into_iter()
        .collect();
    let targets = filter_tests_by_targets(&targets, &allowed);
    let labels: Vec<String> = targets
        .iter()
        .map(|ct| ct.get_label().get_canonical_form())
        .collect();
    assert_eq!(labels, vec!["//tests:small_test_1", "//tests:smallTests"]);
}

// Java: BuildViewTest.testSourceArtifact
#[test]
fn test_source_artifact() {
    let mut t = new_test();
    use_test_rule_class_provider(&mut t);
    setup_dummy_rule(&mut t);
    t.update(&["//pkg:a.src"]).unwrap();
    // getInputFileConfiguredTarget("//pkg:a.src")
    let ConfiguredTarget::InputFile(input_ct) =
        t.get_configured_target_in("//pkg:a.src", None).unwrap()
    else {
        panic!("ClassCastException: //pkg:a.src is not an InputFileConfiguredTarget");
    };
    let input_artifact = input_ct.get_artifact().clone();
    assert!(t.get_generating_action(&input_artifact).is_none());
    assert_eq!(input_artifact.get_exec_path_string(), "pkg/a.src");
}

// Java: BuildViewTest.testGeneratedArtifact
#[test]
fn test_generated_artifact() {
    let mut t = new_test();
    use_test_rule_class_provider(&mut t);
    setup_dummy_rule(&mut t);
    t.update(&["//pkg:a.out"]).unwrap();
    let ctad = t.get_configured_target_and_data("//pkg:a.out").unwrap();
    let ConfiguredTarget::OutputFile(output) = ctad.get_configured_target() else {
        panic!("ClassCastException: //pkg:a.out is not an OutputFileConfiguredTarget");
    };
    let output_artifact = output.get_artifact().clone();
    let configuration = ctad.get_configuration().unwrap();
    assert_eq!(
        output_artifact.get_root(),
        &to_actions_root(
            &configuration.get_bin_directory(
                ctad.get_configured_target()
                    .get_label()
                    .get_package_identifier()
                    .get_repository()
            )
        )
    );
    assert_eq!(
        output_artifact.get_exec_path(),
        &configuration
            .get_bin_fragment(&MAIN)
            .get_relative_str("pkg/a.out")
    );
    assert_eq!(
        output_artifact.get_root_relative_path(),
        PathFragment::create("pkg/a.out")
    );

    let action = t.get_generating_action(&output_artifact).unwrap();
    assert!(
        action.as_any().is::<FailAction>(),
        "{}",
        action.get_mnemonic()
    );
}

// Java: BuildViewTest.testGetArtifactOwnerInStarlark
#[test]
fn test_get_artifact_owner_in_starlark() {
    let mut t = new_test();
    t.scratch.file(
        "foo/rule.bzl",
        &[r#"def _impl(ctx):
  f = ctx.actions.declare_file('rule_output')
  print('f owner is ' + str(f.owner))
  ctx.actions.write(
    output = f,
    content = 'foo',
  )
gen = rule(implementation = _impl)
"#],
    );
    t.scratch.file(
        "foo/BUILD",
        &["load(':rule.bzl', 'gen')\ngen(name = 'a')\n"],
    );

    t.update(&["//foo:a"]).unwrap();
    let expected = t.ws("DEBUG /workspace/foo/rule.bzl:3:8: f owner is @@//foo:a");
    t.assert_contains_event(&expected);
}

// Java: BuildViewTest.testSyntaxErrorInDepPackage
#[test]
fn test_syntax_error_in_dep_package() {
    let mut t = new_test();
    // Check that a loading error in a dependency is properly reported.
    t.scratch.file(
        "a/BUILD",
        &[
            "genrule(name='x',",
            "        srcs = ['file.txt'],",
            "        outs = ['foo'],",
            "        cmd = 'echo')",
            "@", // syntax error
        ],
    );

    t.scratch.file(
        "b/BUILD",
        &["genrule(name= 'cc',\n        tools = ['//a:x'],\n        outs = ['bar'],\n        cmd = 'echo')\n"],
    );

    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let result = t.update_with(&flags, &[], &["//b:cc"]).unwrap();
    let error = has_error(result);

    t.assert_contains_event("invalid character: '@'");
    assert!(error);
}

// Java: BuildViewTest.testReportsVisibilityAnalysisRootCauses
#[test]
fn test_reports_visibility_analysis_root_causes() {
    let mut t = new_test();
    t.scratch.file(
        "private/BUILD",
        &["genrule(\n    name='private',\n    outs=['private.out'],\n    cmd='',\n    visibility=['//visibility:private'])\n"],
    );
    t.scratch.file(
        "foo/BUILD",
        &["genrule(\n    name='foo',\n    tools=[':bar'],\n    outs=['foo.out'],\n    cmd='')\ngenrule(\n    name='bar',\n    tools=['//private'],\n    outs=['bar.out'],\n    cmd='')\n"],
    );

    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let result = t.update_with(&flags, &[], &["//foo"]).unwrap();
    assert!(has_error(result));

    let events = t.event_bus.get::<AnalysisFailureEvent>();
    assert_eq!(events.len(), 1, "{events:?}");
    let event = &events[0];
    assert_eq!(
        event
            .get_legacy_failure_reason()
            .unwrap()
            .get_canonical_form(),
        "//foo:bar"
    );
    assert_eq!(
        event.get_failed_target().get_label().get_canonical_form(),
        "//foo:foo"
    );

    let causes = t.event_bus.get::<AnalysisRootCauseEvent>();
    assert_eq!(causes.len(), 1, "{causes:?}");
    assert_eq!(causes[0].label.get_canonical_form(), "//foo:bar");
}

// Java: BuildViewTest.testReportsNonExistentPackageAnalysisRootCausesNoKeepGoing
#[test]
fn test_reports_non_existent_package_analysis_root_causes_no_keep_going() {
    let mut t = new_test();
    // Regression test for b/153480748, content taken from:
    // //devtools/builddoctor/projects/invalid/java/library_invalid_dep/BUILD#2
    scratch_library_invalid_dep(&mut t);

    t.remove_fail_fast_handler();
    // AnalysisFailureRecorder: the harness's event bus records every posted event.
    let e = assert_view_creation_failed(t.update(&["//java:library_invalid_dep"]));
    assert!(
        e.contains("Analysis of target '//java:library_invalid_dep' failed; build aborted"),
        "{e}"
    );

    assert_one_analysis_failure(
        &t,
        "//non/existent/package:target",
        "//java:library_invalid_dep",
    );
}

// Java: BuildViewTest.testReportsNonExistentPackageAnalysisRootCausesKeepGoing
#[test]
fn test_reports_non_existent_package_analysis_root_causes_keep_going() {
    let mut t = new_test();
    // Regression test for b/153480748, content taken from:
    // //devtools/builddoctor/projects/invalid/java/library_invalid_dep/BUILD#2
    scratch_library_invalid_dep(&mut t);

    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let result = t
        .update_with(&flags, &[], &["//java:library_invalid_dep"])
        .unwrap();
    assert!(has_error(result));

    assert_one_analysis_failure(
        &t,
        "//non/existent/package:target",
        "//java:library_invalid_dep",
    );
}

// Java: BuildViewTest.testReportsNonExistentPackageInPackageGroupKeepGoing
#[test]
fn test_reports_non_existent_package_in_package_group_keep_going() {
    let mut t = new_test();
    // Regression test for b/155669924, a missed edge case from the fix to b/153480748.
    t.scratch.file(
        "java/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
package_group(name = 'group', includes=['//non/existent/package:othergroup'])
java_library(
    name='library_invalid_visibility',
    srcs=['NoOp.java'],
    deps=[':other'],
    visibility=[':group'])
java_library(
    name='other',
    srcs=['NoOp.java'],
    deps=[])
"#],
    );
    t.scratch
        .file("java/NoOp.java", &["class NoOp { private NoOp() {} }"]);

    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let result = t
        .update_with(&flags, &[], &["//java:library_invalid_visibility"])
        .unwrap();
    assert!(has_error(result));

    assert_one_analysis_failure(
        &t,
        "//non/existent/package:othergroup",
        "//java:library_invalid_visibility",
    );
}

// Java: BuildViewTest.testTestOnlyFailureReported
#[test]
fn test_test_only_failure_reported() {
    let mut t = new_test();
    t.scratch.file(
        "foo/BUILD",
        &["genrule(\n    name='foo',\n    tools=[':bar'],\n    outs=['foo.out'],\n    cmd='')\ngenrule(\n    name='bar',\n    outs=['bar.out'],\n    testonly=1,\n    cmd='')\n"],
    );

    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let result = t.update_with(&flags, &[], &["//foo"]).unwrap();
    assert!(has_error(result));

    let events = t.event_bus.get::<AnalysisFailureEvent>();
    assert_eq!(events.len(), 1, "{events:?}");
    let event = &events[0];
    assert_eq!(
        event
            .get_legacy_failure_reason()
            .unwrap()
            .get_canonical_form(),
        "//foo:foo"
    );
    assert_eq!(
        event.get_failed_target().get_label().get_canonical_form(),
        "//foo:foo"
    );

    let causes = t.event_bus.get::<AnalysisRootCauseEvent>();
    assert_eq!(causes.len(), 1, "{causes:?}");
    assert_eq!(causes[0].label.get_canonical_form(), "//foo:foo");
}

// Java: BuildViewTest.testAnalysisReportsDependencyCycle
#[test]
fn test_analysis_reports_dependency_cycle() {
    let mut t = new_test();
    t.scratch.file(
        "foo/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name='foo',deps=['//bar'])",
        ],
    );
    t.scratch.file(
        "bar/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name='bar',deps=[':bar'])",
        ],
    );

    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let result = t.update_with(&flags, &[], &["//foo"]).unwrap();
    assert!(has_error(result));
    let events = t.event_bus.get::<AnalysisFailureEvent>();
    assert_eq!(events.len(), 1, "{events:?}");
    // getConfigurationId() is not the null configuration's.
    assert!(
        events[0]
            .get_failed_target()
            .get_configuration_key()
            .is_some(),
        "{:?}",
        events[0]
    );
}

// Java: BuildViewTest.testReportsLoadingRootCauses
#[test]
fn test_reports_loading_root_causes() {
    let mut t = new_test();
    // This test checks that two simultaneous errors are both reported:
    // - missing outs attribute,
    // - package referenced in tools does not exist
    t.scratch.file(
        "pkg/BUILD",
        &["genrule(name='foo',\n        tools=['//nopackage:missing'],\n        cmd='')\n"],
    );

    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let result = t.update_with(&flags, &[], &["//pkg:foo"]).unwrap();
    assert!(has_error(result));

    let analysis_events = t.event_bus.get::<AnalysisFailureEvent>();
    assert_eq!(analysis_events.len(), 1, "{analysis_events:?}");
    let analysis_failure_event = &analysis_events[0];
    assert_eq!(
        analysis_failure_event
            .get_failed_target()
            .get_label()
            .get_canonical_form(),
        "//pkg:foo"
    );
    let analysis_failure_causes = analysis_failure_event.get_root_causes();
    let missing_package_cause = if matches!(
        analysis_failure_causes[0],
        crate::analysis_failure_event::AnalysisRootCause::AnalysisFailed { .. }
    ) {
        &analysis_failure_causes[0]
    } else {
        &analysis_failure_causes[1]
    };
    assert_eq!(
        missing_package_cause.get_label(),
        &parse_label("//nopackage:missing")
    );
    t.assert_contains_event("missing value for mandatory attribute 'outs'");
    t.assert_contains_event("no such package 'nopackage'");
    // Skyframe correctly reports the other root cause as the genrule itself (since it is
    // missing attributes).
    let loading_events = t.event_bus.get::<LoadingFailureEvent>();
    assert_eq!(loading_events.len(), 1, "{loading_events:?}");
    assert!(loading_events.contains(&LoadingFailureEvent::new(
        parse_label("//pkg:foo"),
        parse_label("//pkg:foo")
    )));
}

// Java: BuildViewTest.testMultipleRootCauseReporting
#[test]
fn test_multiple_root_cause_reporting() {
    let mut t = new_test();
    t.scratch.file(
        "gp/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'gp', deps = ['//p:p'])",
        ],
    );
    t.scratch.file(
        "p/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'p', deps = ['//c1:not', '//c2:not'])",
        ],
    );
    t.scratch.file("c1/BUILD", &[]);
    t.scratch.file("c2/BUILD", &[]);
    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let result = t.update_with(&flags, &[], &["//gp"]).unwrap();
    assert!(has_error(result));
    let events = t.event_bus.get::<LoadingFailureEvent>();
    assert_eq!(events.len(), 2, "{events:?}");
    assert!(events.contains(&LoadingFailureEvent::new(
        parse_label("//gp"),
        parse_label("//c1:not")
    )));
    assert!(events.contains(&LoadingFailureEvent::new(
        parse_label("//gp"),
        parse_label("//c2:not")
    )));
}

/// Regression test for: "Package group includes are broken"
// Java: BuildViewTest.testTopLevelPackageGroup
#[test]
fn test_top_level_package_group() {
    let mut t = new_test();
    t.scratch.file(
        "tropical/BUILD",
        &["package_group(name='guava', includes=[':mango'])\npackage_group(name='mango')\n"],
    );

    // If the analysis phase results in an error, this will throw an exception
    t.update(&["//tropical:guava"]).unwrap();

    // Check if the included package group also got analyzed
    assert!(
        t.get_configured_target_in("//tropical:mango", None)
            .is_some()
    );
}

// Java: BuildViewTest.testTopLevelInputFile
#[test]
fn test_top_level_input_file() {
    let mut t = new_test();
    t.scratch
        .file("tropical/BUILD", &["exports_files(['file.txt'])"]);
    t.update(&["//tropical:file.txt"]).unwrap();
    assert!(
        t.get_configured_target_in("//tropical:file.txt", None)
            .is_some()
    );
}

// Java: BuildViewTest.testAnalysisErrorMessageWithKeepGoing
#[test]
fn test_analysis_error_message_with_keep_going() {
    let mut t = new_test();
    t.scratch.file(
        "a/foo_one.bzl",
        &[r#"def _impl(ctx):
  if len(ctx.files.srcs) != 1:
     fail("you must specify exactly one file in 'srcs'", attr = "srcs")
foo_one = rule(
  implementation = _impl,
  attrs = {
    "srcs": attr.label_list(allow_files=True),
  },
)
"#],
    );
    t.scratch.file(
        "a/BUILD",
        &[
            "load(':foo_one.bzl', 'foo_one')",
            "foo_one(name='a', srcs=['a1.sh', 'a2.sh'])",
        ],
    );
    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let result = t.update_with(&flags, &[], &["//a"]).unwrap();
    assert!(has_error(result));
    t.assert_contains_event("errors encountered while analyzing target '//a:a'");
}

/// Regression test: Exception in ConfiguredTargetGraph.checkForCycles() when multiple top-level
/// targets depend on the same cycle.
// Java: BuildViewTest.testCircularDependencyBelowTwoTargets
#[test]
fn test_circular_dependency_below_two_targets() {
    let mut t = new_test();
    t.scratch.file(
        "foo/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
foo_library(name = 'top1', srcs = ['top1.sh'], deps = [':rec1'])
foo_library(name = 'top2', srcs = ['top2.sh'], deps = [':rec1'])
foo_library(name = 'rec1', srcs = ['rec1.sh'], deps = [':rec2'])
foo_library(name = 'rec2', srcs = ['rec2.sh'], deps = [':rec1'])
"#],
    );
    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let result = t
        .update_with(&flags, &[], &["//foo:top1", "//foo:top2"])
        .unwrap();
    assert!(has_error(result));
    t.assert_contains_event("in foo_library rule //foo:rec1: cycle in dependency graph:\n");
    t.assert_contains_event("in foo_library rule //foo:top");
}

// Java: BuildViewTest.testErrorBelowCycleKeepGoing
#[test]
fn test_error_below_cycle_keep_going() {
    let mut t = new_test();
    t.scratch.file(
        "foo/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
foo_library(name = 'top', deps = ['mid'])
foo_library(name = 'mid', deps = ['bad', 'cycle1'])
foo_library(name = 'bad', srcs = ['//badbuild:isweird'])
foo_library(name = 'cycle1', deps = ['cycle2', 'mid'])
foo_library(name = 'cycle2', deps = ['cycle1'])
"#],
    );
    t.scratch.file("badbuild/BUILD", &[""]);
    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let _ = t.update_with(&flags, &[], &["//foo:top"]);
    t.assert_contains_event(
        "no such target '//badbuild:isweird': target 'isweird' not declared in package 'badbuild'",
    );
    t.assert_contains_event("and referenced by '//foo:bad'");
    t.assert_contains_event("in foo_library rule //foo");
    t.assert_contains_event("cycle in dependency graph");
}

// BuildViewTest cases added after the audit of ignored tests (2026-12-04, S2-3): one test
// per Java test method, with what it needs.

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:539 BuildViewTest.testGetDirectPrerequisites
#[test]
fn test_get_direct_prerequisites() {
    let mut t = new_test();
    t.scratch.file(
        "package/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
filegroup(name='top', srcs=[':inner', 'file'])
foo_library(name='inner', srcs=['script.sh'])
"#],
    );
    t.update(&["//package:top"]).unwrap();
    let config = t.get_target_configuration();
    let top = t
        .get_configured_target_in("//package:top", Some(&config))
        .unwrap();
    // getView().getDirectPrerequisitesForTesting(reporter, top)
    let targets = t.get_direct_prerequisites(&top);
    let labels: Vec<_> = targets.iter().map(|ct| ct.get_label()).collect();
    assert_contains_exactly_labels(&labels, &["//package:inner", "//package:file"]);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:559 BuildViewTest.testOutputFilterSeeWarning
#[test]
#[ignore = "Java @Ignore at the pin (BuildViewTest.java:558)"]
fn test_output_filter_see_warning() {}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:566 BuildViewTest.testOutputFilter
/// Regression test: "output_filter broken (but in a different way)"
#[test]
fn test_output_filter() {
    let mut t = new_test();
    run_analysis_with_output_filter(&mut t, "^//java/c");
    t.assert_no_events();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:576 BuildViewTest.testOutputFilterWithDebug
#[test]
fn test_output_filter_with_debug() {
    let mut t = new_test();
    t.scratch.file(
        "java/a/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
java_library(name = 'a',
  srcs = ['A.java'],
  deps = ['//java/b'])
"#],
    );
    t.scratch.file(
        "java/b/rules.bzl",
        &[r#"def _impl(ctx):
  print('debug in b')
  ctx.actions.write(
    output = ctx.outputs.my_output,
    content = 'foo',
  )
gen = rule(implementation = _impl, outputs = {'my_output': 'B.java'})
"#],
    );
    t.scratch.file(
        "java/b/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
load(':rules.bzl', 'gen')
gen(name='src')
java_library(name = 'b', srcs = [':src'])
"#],
    );
    t.reporter
        .set_output_filter(RegexOutputFilter::for_regex("^//java/a").unwrap());

    t.update(&["//java/a:a"]).unwrap();
    let expected = t.ws("DEBUG /workspace/java/b/rules.bzl:2:8: debug in b");
    t.assert_contains_event(&expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:722 BuildViewTest.testAnalysisEntryHasActionsEvenWithError
#[test]
fn test_analysis_entry_has_actions_even_with_error() {
    let mut t = new_test();
    t.scratch.file(
        "foo/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
genquery(name = 'foo',
         expression = 'deps(//foo:nosuchtarget)',
         scope = ['//foo:a'])
foo_library(name = 'a')
"#],
    );
    t.remove_fail_fast_handler();
    assert_view_creation_failed(t.update(&["//foo:foo"]));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:737 BuildViewTest.testHelpfulErrorForWrongPackageLabels
#[test]
fn test_helpful_error_for_wrong_package_labels() {
    let mut t = new_test();
    t.remove_fail_fast_handler();

    t.scratch.file(
        "x/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='x', srcs=['x.cc'])",
        ],
    );
    t.scratch.file(
        "y/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='y', srcs=['y.cc'], deps=['//x:z'])",
        ],
    );

    let flags = t.default_flags().with(Flag::KeepGoing);
    let result = t.update_with(&flags, &[], &["//y:y"]).unwrap();
    assert!(has_error(result));
    let expected = t.ws(
        "no such target '//x:z': target 'z' not declared in package 'x' defined by /workspace/x/BUILD",
    );
    t.assert_contains_event(&expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:757 BuildViewTest.testNewActionsAreDifferentAndDontConflict
#[test]
fn test_new_actions_are_different_and_dont_conflict() {
    let mut t = new_test();
    t.scratch.file(
        "pkg/BUILD",
        &[r#"genrule(name='a',
        cmd='',
        outs=['a.out'])
"#],
    );
    let targets = t
        .update(&["//pkg:a.out"])
        .unwrap()
        .get_targets_to_build()
        .to_vec();
    assert_eq!(targets.len(), 1, "{targets:?}");
    let ConfiguredTarget::OutputFile(output_ct) = &targets[0] else {
        panic!(
            "ClassCastException: {:?} is not an OutputFileConfiguredTarget",
            targets[0]
        );
    };
    let output_artifact = output_ct.get_artifact().clone();
    let action = t.get_generating_action(&output_artifact);
    assert!(action.is_some());
    let action = action.unwrap();
    t.scratch.overwrite_file(
        "pkg/BUILD",
        &[r#"genrule(name='a',
        cmd='false',
        outs=['a.out'])
"#],
    );
    t.update(&["//pkg:a.out"]).unwrap();
    let new_action = t.get_generating_action(&output_artifact).unwrap();
    let action_key_context = t
        .skyframe_executor()
        .get_action_key_context()
        .expect("the analysis services")
        .clone();
    assert!(
        !can_be_shared(&action_key_context, &action, &new_action)
            .unwrap_or_else(|_| panic!("InterruptedException")),
        "Actions should not be compatible"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:798 BuildViewTest.testMultiBuildInvalidationRevalidation
/// This test exercises the case where we invalidate (mark dirty) a node in one build command
/// invocation and the revalidation (because it did not change) happens in a subsequent build
/// command call.
///
/// - In the first update call we construct A.
///
/// - Then we construct B and we make the glob get invalidated. We do that by deleting a file
///   because it depends on the directory listing. Because of that A gets invalidated.
///
/// - Then we construct A again. The glob gets revalidated because it is still matching just
///   A.java and A configured target gets revalidated too. At the end of the analysis A java
///   action should be in the action graph.
#[test]
fn test_multi_build_invalidation_revalidation() {
    let mut t = new_test();
    t.scratch.file("java/a/A.java", &["bla1"]);
    t.scratch.file("java/a/C.java", &["bla2"]);
    t.scratch.file(
        "java/a/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_test")
java_test(name = 'A',
          srcs = glob(['A*.java']))
java_test(name = 'B',
          srcs = ['B.java'])
"#],
    );
    t.use_configuration(&["--experimental_google_legacy_api"]);
    let targets = t
        .update(&["//java/a:A"])
        .unwrap()
        .get_targets_to_build()
        .to_vec();
    assert_eq!(targets.len(), 1, "{targets:?}");
    let ct = targets[0].clone();
    t.scratch.delete_file("java/a/C.java");
    t.update(&["//java/a:B"]).unwrap();
    t.update(&["//java/a:A"]).unwrap();
    let artifact = t.get_bin_artifact("A.jar", &ct);
    assert!(t.get_generating_action(&artifact).is_some());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:820 BuildViewTest.testDepOnGoodTargetInBadPkgAndTransitivelyBadTarget
/// Regression test for b/14248208.
#[test]
fn test_dep_on_good_target_in_bad_pkg_and_transitively_bad_target() {
    let mut t = new_test();
    t.remove_fail_fast_handler();
    t.scratch.file(
        "parent/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
foo_library(name = 'foo',
           srcs = ['//badpkg1:okay-target', '//okaypkg:transitively-bad-target'])
"#],
    );
    let badpkg1_build_file = t.scratch.file(
        "badpkg1/BUILD",
        &["exports_files(['okay-target'])\nfail()\n"],
    );
    t.scratch.file(
        "okaypkg/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
foo_library(name = 'transitively-bad-target',
           srcs = ['//badpkg2:bad-target'])
"#],
    );
    let badpkg2_build_file = t.scratch.file(
        "badpkg2/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
foo_library(name = 'bad-target')
fail()
"#],
    );
    let flags = t.default_flags().with(Flag::KeepGoing);
    let _ = t.update_with(&flags, &[], &["//parent:foo"]);
    // Each event string may contain stack traces and error messages with multiple file names.
    t.assert_contains_event_with_frequency(badpkg1_build_file.as_fragment().get_path_string(), 1);
    t.assert_contains_event_with_frequency(badpkg2_build_file.as_fragment().get_path_string(), 1);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:858 BuildViewTest.testDepOnGoodTargetInBadPkgAndTransitiveCycle_notIncremental
#[test]
fn test_dep_on_good_target_in_bad_pkg_and_transitive_cycle_not_incremental() {
    let mut t = new_test();
    run_test_dep_on_good_target_in_bad_pkg_and_transitive_cycle(
        &mut t, /* incremental= */ false,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:863 BuildViewTest.testDepOnGoodTargetInBadPkgAndTransitiveCycle_incremental
#[test]
fn test_dep_on_good_target_in_bad_pkg_and_transitive_cycle_incremental() {
    let mut t = new_test();
    run_test_dep_on_good_target_in_bad_pkg_and_transitive_cycle(
        &mut t, /* incremental= */ true,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:876 BuildViewTest.testCycleReporting_targetCycleWhenPackageInError
/// Regression test: in keep_going mode, cycles in target graph are reported even if the package
/// is in error.
#[test]
fn test_cycle_reporting_target_cycle_when_package_in_error() {
    let mut t = new_test();
    t.remove_fail_fast_handler();
    t.scratch.file(
        "cycles/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
foo_library(name = 'a', deps = [':b'])
foo_library(name = 'b', deps = [':a'])
x = 1//0
"#],
    ); // dynamic error
    let flags = t.default_flags().with(Flag::KeepGoing);
    let _ = t.update_with(&flags, &[], &["//cycles:a"]);
    t.assert_contains_event("division by zero");
    t.assert_contains_event("cycle in dependency graph");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:896 BuildViewTest.testTransitiveLoadingDoesntShortCircuitInKeepGoing
#[test]
fn test_transitive_loading_doesnt_short_circuit_in_keep_going() {
    let mut t = new_test();
    t.remove_fail_fast_handler();
    t.scratch.file(
        "parent/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
foo_library(name = 'a', deps = ['//child:b'])
fail('parentisbad')
"#],
    );
    t.scratch.file(
        "child/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
foo_library(name = 'b')
fail('childisbad')
"#],
    );
    let flags = t.default_flags().with(Flag::KeepGoing);
    let _ = t.update_with(&flags, &[], &["//parent:a"]);
    t.assert_contains_event_with_frequency("parentisbad", 1);
    t.assert_contains_event_with_frequency("childisbad", 1);
    t.assert_contains_event_with_frequency("and referenced by '//parent:a'", 1);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:946 BuildViewTest.testActionsNotRegisteredInLegacyWhenError
/// ConfiguredTargetFunction should not register actions in legacy Blaze ActionGraph unless the
/// creation of the node is successful.
#[test]
fn test_actions_not_registered_in_legacy_when_error() {
    let mut t = new_test();

    // First find the artifact we want to make sure is not generated by an action with an error.
    // Then update the BUILD file and re-analyze.
    t.scratch.file(
        "foo/failer.bzl",
        &[r#"def _impl(ctx):
  if ctx.attr.fail:
    fail('failing')
  ctx.actions.run_shell(outputs=[ctx.outputs.out], command='null')
failer = rule(
  _impl,
  attrs = {
    'fail': attr.bool(),
    'out': attr.output(),
  },
)
"#],
    );
    t.scratch.overwrite_file(
        "foo/BUILD",
        &[r#"load(':failer.bzl', 'failer')
failer(name = 'foo', fail = False, out = 'foo.txt')
"#],
    );
    let targets = t
        .update(&["//foo:foo"])
        .unwrap()
        .get_targets_to_build()
        .to_vec();
    assert_eq!(targets.len(), 1, "{targets:?}");
    let foo_out = get_files_to_build(&targets[0]).get_singleton().clone();
    assert!(t.get_action_graph_generating_action(&foo_out).is_some());
    t.clear_analysis_result();

    // Overwrite with an analysis-time error.
    t.scratch.overwrite_file(
        "foo/BUILD",
        &[r#"load(':failer.bzl', 'failer')
failer(name = 'foo', fail = True, out = 'foo.txt')
"#],
    );

    t.remove_fail_fast_handler();

    assert_view_creation_failed(t.update(&["//foo:foo"]));
    assert!(t.get_action_graph_generating_action(&foo_out).is_none());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:995 BuildViewTest.testSkyframeAnalyzeRuleThenItsOutputFile
/// Regression test: "skyframe: ArtifactFactory and ConfiguredTargets out of sync".
#[test]
fn test_skyframe_analyze_rule_then_its_output_file() {
    let mut t = new_test();
    use_test_rule_class_provider(&mut t);
    t.scratch.file(
        "pkg/BUILD",
        &[r#"testing_dummy_rule(name='foo',
                   srcs=['a.src'],
                   outs=['a.out'])
"#],
    );

    t.scratch.file(
        "pkg2/BUILD",
        &[r#"testing_dummy_rule(name='foo',
                   srcs=['a.src'],
                   outs=['a.out'])
"#],
    );
    let aout_label = "//pkg:a.out";

    t.update(&["//pkg2:foo"]).unwrap();
    t.update(&["//pkg:foo"]).unwrap();
    t.scratch.overwrite_file(
        "pkg2/BUILD",
        &[r#"testing_dummy_rule(name='foo',
                   srcs=['a.src'],
                   outs=['a.out'])
# Comment
"#],
    );

    t.update(&["//pkg:a.out"]).unwrap();

    // However, a ConfiguredTarget was actually produced.
    let targets = t.get_analysis_result().get_targets_to_build().to_vec();
    assert_eq!(targets.len(), 1, "{targets:?}");
    let target = &targets[0];
    assert_eq!(target.get_label().to_string(), aout_label);

    let aout = get_files_to_build(target).get_singleton().clone();
    let action = t.get_generating_action(&aout).unwrap();
    assert!(
        action.as_any().is::<FailAction>(),
        "{}",
        action.get_mnemonic()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1040 BuildViewTest.testRootCauseReportingFileSymlinks
/// Tests that skyframe reports the root cause as being the target that depended on the symlink
/// cycle.
#[test]
fn test_root_cause_reporting_file_symlinks() {
    let mut t = new_test();
    t.scratch.file(
        "gp/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'gp', deps = ['//p'])",
        ],
    );
    t.scratch.file(
        "p/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'p', deps = ['//c'])",
        ],
    );
    t.scratch.file(
        "c/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
foo_library(name = 'c', deps = [':c1', ':c2'])
foo_library(name = 'c1', deps = ['//cycles1'])
foo_library(name = 'c2', deps = ['//cycles2'])
"#],
    );
    let cycles1_build_file_path = t.scratch.file(
        "cycles1/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'cycles1', srcs = glob(['*.sh']))",
        ],
    );
    let cycles2_build_file_path = t.scratch.file(
        "cycles2/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'cycles2', srcs = glob(['*.sh']))",
        ],
    );
    cycles1_build_file_path
        .get_parent_directory()
        .unwrap()
        .get_relative_str("cycles1.sh")
        .create_symbolic_link_to_fragment(&PathFragment::create("cycles1.sh"))
        .unwrap();
    cycles2_build_file_path
        .get_parent_directory()
        .unwrap()
        .get_relative_str("cycles2.sh")
        .create_symbolic_link_to_fragment(&PathFragment::create("cycles2.sh"))
        .unwrap();
    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let result = t.update_with(&flags, &[], &["//gp"]).unwrap();
    assert!(has_error(result));
    let events = t.event_bus.get::<AnalysisFailureEvent>();
    let event = &events[0];
    assert_eq!(event.get_failed_target().get_label().to_string(), "//gp:gp");
    let root_cause_labels: Vec<Label> = event
        .get_root_causes()
        .iter()
        .map(|cause| cause.get_label().clone())
        .collect();
    assert_contains_exactly_labels(&root_cause_labels, &["//cycles1", "//cycles2"]);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1092 BuildViewTest.testGenQueryWithBadTargetAndUnfinishedTarget
/// Regression test for bug when a configured target has missing deps, but also depends
/// transitively on an error. We build //foo:query, which depends on a valid and an invalid target
/// pattern. We ensure that by the time it requests its dependent target patterns, the invalid one
/// is ready, and throws (though not before the request is registered). Then, when bubbling the
/// invalid target pattern error up, //foo:query must cope with the combination of an error and a
/// missing dep.
#[test]
fn test_gen_query_with_bad_target_and_unfinished_target() {
    let mut t = new_test();
    // The target //foo:zquery is used to force evaluation of //foo:nosuchtarget before the target
    // patterns in //foo:query are enqueued for evaluation. That way, //foo:query will depend on
    // one invalid target pattern and two target patterns that haven't been evaluated yet.
    // It is important that a missing target pattern is requested before the exception is thrown,
    // so we have both //foo:b and //foo:z missing from the deps, in the hopes that at least one
    // of them will come before //foo:nosuchtarget.
    t.scratch.file(
        "foo/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
genquery(name = 'query',
         expression = 'deps(//foo:b) except //foo:nosuchtarget except //foo:z',
         scope = ['//foo:a'])
genquery(name = 'zquery',
         expression = 'deps(//foo:nosuchtarget)',
         scope = ['//foo:a'])
foo_library(name = 'a')
foo_library(name = 'b')
foo_library(name = 'z')
"#],
    );
    t.remove_fail_fast_handler();
    let e = assert_view_creation_failed(t.update(&["//foo:zquery"]));
    assert!(
        e.contains("Analysis of target '//foo:zquery' failed; build aborted"),
        "{e}"
    );
    let e = assert_view_creation_failed(t.update(&["//foo:query"]));
    assert!(
        e.contains("Analysis of target '//foo:query' failed; build aborted"),
        "{e}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1130 BuildViewTest.testPostProcessedConfigurableAttributes
/// Tests that rules with configurable attributes can be accessed through
/// ActionLookupConflictFindingFunction. This is a regression test for a Bazel crash.
#[test]
fn test_post_processed_configurable_attributes() {
    let mut t = new_test();
    t.use_configuration(&["--compilation_mode=fastbuild"]);
    t.remove_fail_fast_handler(); // Expect errors from action conflicts.
    t.scratch.file(
        "conflict/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("@rules_cc//cc:cc_library.bzl", "cc_library")
config_setting(name = 'a', values = {'compilation_mode': 'dbg'})
cc_library(name='x', srcs=select({':a': ['a.cc'], '//conditions:default': ['foo.cc']}))
cc_binary(name='_objs/x/foo.o', srcs=['bar.cc'])
"#],
    );
    let flags = t.default_flags().with(Flag::KeepGoing);
    let result = t
        .update_with(&flags, &[], &["//conflict:_objs/x/foo.o", "//conflict:x"])
        .unwrap();
    assert!(has_error(result));
    // Expect to reach this line without a Precondition-triggered NullPointerException.
    t.assert_contains_event(
        "file 'conflict/_objs/x/foo.o' is generated by these conflicting actions",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1154 BuildViewTest.testCycleDueToJavaLauncherConfiguration
#[test]
fn test_cycle_due_to_java_launcher_configuration() {
    let mut t = new_test();
    t.scratch.file(
        "foo/BUILD",
        &[r#"load("@rules_cc//cc:cc_binary.bzl", "cc_binary")
load("@rules_java//java:defs.bzl", "java_binary")
java_binary(name = 'java', srcs = ['DoesntMatter.java'])
cc_binary(name = 'cpp', data = [':java'])
"#],
    );
    // Everything is fine - the dependency graph is acyclic.
    t.update(&["//foo:java", "//foo:cpp"]).unwrap();

    // Now there will be an analysis-phase cycle because the java_binary now has an implicit dep
    // on the cc_binary launcher.
    t.use_configuration(&["--java_launcher=//foo:cpp"]);
    t.remove_fail_fast_handler();
    let expected = assert_view_creation_failed(t.update(&["//foo:java", "//foo:cpp"]));
    assert!(
        Pattern::compile(
            r"Analysis of target '//foo:(java|cpp)' failed; build aborted.*",
            0
        )
        .unwrap()
        .matches(&expected),
        "{expected}"
    );
    t.assert_contains_event("cycle in dependency graph");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1183 BuildViewTest.testDependsOnBrokenTarget
#[test]
fn test_depends_on_broken_target() {
    let mut t = new_test();
    t.scratch.file(
        "foo/BUILD",
        &[
            "load('//test_defs:foo_test.bzl', 'foo_test')",
            "foo_test(name = 'test', srcs = ['test.sh'], data = ['//bar:data'])",
        ],
    );
    t.scratch.file("bar/BUILD", &["BROKEN BROKEN BROKEN!!!"]);
    t.remove_fail_fast_handler();
    let expected = assert_view_creation_failed(t.update(&["//foo:test"]));
    assert!(
        Pattern::compile(
            r"Analysis of target '//foo:test' failed; build aborted.*",
            0
        )
        .unwrap()
        .matches(&expected),
        "{expected}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1228 BuildViewTest.testCircularDependencyWithKeepGoing
/// Regression test: IllegalStateException in BuildView.update() on circular dependency instead
/// of graceful failure.
#[test]
fn test_circular_dependency_with_keep_going() {
    let mut t = new_test();
    t.scratch.file(
        "cycle/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(name = 'foo', srcs = ['foo.cc'], deps = [':bar'])
cc_library(name = 'bar', srcs = ['bar.cc'], deps = [':foo'])
cc_library(name = 'bat', srcs = ['bat.cc'], deps = [':bas'])
cc_library(name = 'bas', srcs = ['bas.cc'], deps = [':bau'])
cc_library(name = 'bau', srcs = ['bas.cc'], deps = [':bas'])
cc_library(name = 'baz', srcs = ['baz.cc'])
"#],
    );
    t.remove_fail_fast_handler();
    // LoadingFailureRecorder and AnalysisFailureRecorder: the harness's event bus records every
    // posted event.
    let flags = t.default_flags().with(Flag::KeepGoing);
    let _ = t.update_with(&flags, &[], &["//cycle:foo", "//cycle:bat", "//cycle:baz"]);
    t.assert_contains_event("in cc_library rule //cycle:foo: cycle in dependency graph:");
    t.assert_contains_event("in cc_library rule //cycle:bas: cycle in dependency graph:");
    t.assert_contains_event(
        "errors encountered while analyzing target '//cycle:foo', it will not be built",
    );
    t.assert_contains_event(
        "errors encountered while analyzing target '//cycle:bat', it will not be built",
    );
    // With interleaved loading and analysis, we can no longer distinguish loading-phase cycles
    // and analysis-phase cycles. This was previously reported as a loading-phase cycle, as it
    // happens with any configuration (cycle is hard-coded in the BUILD files). Also see the
    // test below.
    // ANALYSIS_EVENT_TO_STRING_PAIR: (failed target label, legacy failure reason).
    let pairs: Vec<(String, String)> = t
        .event_bus
        .get::<AnalysisFailureEvent>()
        .iter()
        .map(|event| {
            (
                event.get_failed_target().get_label().to_string(),
                event
                    .get_legacy_failure_reason()
                    .map(|l| l.to_string())
                    .unwrap_or_else(|| "null".to_owned()),
            )
        })
        .collect();
    assert_eq!(pairs.len(), 2, "{pairs:?}");
    for expected in [
        ("//cycle:foo", "//cycle:foo"),
        ("//cycle:bat", "//cycle:bas"),
    ] {
        assert!(
            pairs
                .iter()
                .any(|(a, b)| a == expected.0 && b == expected.1),
            "{pairs:?} does not contain {expected:?}"
        );
    }
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1269 BuildViewTest.testLoadingErrorReportedCorrectly
#[test]
fn test_loading_error_reported_correctly() {
    let mut t = new_test();
    t.scratch.file(
        "a/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='a')",
        ],
    );
    t.scratch.file(
        "b/BUILD",
        &[
            "load('@rules_cc//cc:cc_library.bzl', 'cc_library')",
            "cc_library(name='b', deps = ['//missing:lib'])",
        ],
    );

    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let result = t.update_with(&flags, &[], &["//a", "//b"]).unwrap();
    assert!(has_error(result));
    let message = &result.get_failure_detail().unwrap().message;
    assert!(
        message.contains("command succeeded, but not all targets were analyzed"),
        "{message}"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1287 BuildViewTest.testVisibilityReferencesNonexistentPackage
#[test]
fn test_visibility_references_nonexistent_package() {
    let mut t = new_test();
    t.scratch.file(
        "z/a/BUILD",
        &["filegroup(name='a', visibility=['//nonexistent:nothing'])"],
    );
    t.scratch
        .file("z/b/BUILD", &["filegroup(name='b', srcs=['//z/a:a'])"]);
    t.remove_fail_fast_handler();
    assert_view_creation_failed(t.update(&["//z/b:b"]));
    t.assert_contains_event("no such package 'nonexistent'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1297 BuildViewTest.testDefaultVisibilityInNonexistentPackage
/// regression test ("java.lang.IllegalStateException: cannot happen")
#[test]
fn test_default_visibility_in_nonexistent_package() {
    let mut t = new_test();
    t.scratch.file(
        "z/a/BUILD",
        &["package(default_visibility=['//b'])\nfilegroup(name='alib')\n"],
    );
    t.scratch
        .file("z/b/BUILD", &["filegroup(name='b', srcs=['//z/a:alib'])"]);
    t.remove_fail_fast_handler();
    assert_view_creation_failed(t.update(&["//z/b:b"]));
    t.assert_contains_event("no such package 'b'");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1311 BuildViewTest.testNonTopLevelErrorsPrintedExactlyOnce
#[test]
fn test_non_top_level_errors_printed_exactly_once() {
    let mut t = new_test();
    scratch_parent_and_bad_child(&mut t);
    t.remove_fail_fast_handler();
    assert_view_creation_failed(t.update(&["//parent:a"]));
    assert_child_error_printed_once(&t);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1336 BuildViewTest.testNonTopLevelErrorsPrintedExactlyOnce_keepGoing
#[test]
fn test_non_top_level_errors_printed_exactly_once_keep_going() {
    let mut t = new_test();
    scratch_parent_and_bad_child(&mut t);
    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let _ = t.update_with(&flags, &[], &["//parent:a"]);
    assert_child_error_printed_once(&t);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1361 BuildViewTest.testNonTopLevelErrorsPrintedExactlyOnce_actionListener
#[test]
fn test_non_top_level_errors_printed_exactly_once_action_listener() {
    let mut t = new_test();
    scratch_parent_and_bad_child(&mut t);
    t.scratch.file(
        "okay/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'okay', srcs = ['okay.sh'])",
        ],
    );
    t.use_configuration(&["--experimental_action_listener=//parent:a"]);
    t.remove_fail_fast_handler();
    assert_view_creation_failed(t.update(&["//okay"]));
    assert_child_error_printed_once(&t);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1391 BuildViewTest.testNonTopLevelErrorsPrintedExactlyOnce_actionListener_keepGoing
#[test]
fn test_non_top_level_errors_printed_exactly_once_action_listener_keep_going() {
    let mut t = new_test();
    scratch_parent_and_bad_child(&mut t);
    t.scratch.file(
        "okay/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'okay', srcs = ['okay.sh'])",
        ],
    );
    t.use_configuration(&["--experimental_action_listener=//parent:a"]);
    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let _ = t.update_with(&flags, &[], &["//okay"]);
    assert_child_error_printed_once(&t);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1428 BuildViewTest.ruleExtraActionsDontHideAspectExtraActions
/// Here, injecting_rule injects an aspect which acts on a action_rule() and registers an action.
/// The action_rule() registers another action of its own.
///
/// This test asserts that both actions are reported.
#[test]
#[ignore = "BLAZE GAP: unported AnalysisResult.getArtifactsToBuild (blaze_sky_top build_view.rs create_result: BuildView.createResult's artifactsToBuild, with addExtraActionsIfRequested, the coverage artifacts and filterActionConflictsForTopLevelArtifacts)"]
fn rule_extra_actions_dont_hide_aspect_extra_actions() {
    let mut t = new_test();
    t.use_configuration(&["--experimental_action_listener=//pkg:listener"]);

    t.scratch.file(
        "x/BUILD",
        &[r#"load(':extension.bzl', 'injecting_rule', 'action_rule')
injecting_rule(name='a', deps=[':b'])
action_rule(name='b')
"#],
    );

    t.scratch.file(
        "x/extension.bzl",
        &[r#"def _aspect1_impl(target, ctx):
  ctx.actions.do_nothing(mnemonic='Mnemonic')
  return []
aspect1 = aspect(_aspect1_impl, attr_aspects=['deps'])

def _injecting_rule_impl(ctx):
  return []
injecting_rule = rule(_injecting_rule_impl,
    attrs = { 'deps' : attr.label_list(aspects = [aspect1]) })

def _action_rule_impl(ctx):
  out = ctx.actions.declare_file(ctx.label.name)
  ctx.actions.run_shell(outputs = [out], command = 'dontcare', mnemonic='Mnemonic')
  return []
action_rule = rule(_action_rule_impl, attrs = { 'deps' : attr.label_list() })
"#],
    );

    t.scratch.file(
        "pkg/BUILD",
        &[r#"extra_action(name='xa', cmd='echo dont-care')
action_listener(name='listener', mnemonics=['Mnemonic'], extra_actions=[':xa'])
"#],
    );

    t.update(&["//x:a"]).unwrap();

    // Java: for (Artifact artifact : analysisResult.getArtifactsToBuild()) { if ("xa".equals(
    // artifact.getExtension())) owners.add(artifact.getOwnerLabel().toString()); }
    // assertThat(owners).containsExactly("//x:b", "//x:b");
    blaze_util::unported!("AnalysisResult.getArtifactsToBuild");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1478 BuildViewTest.testErrorMessageForMissingPackageGroup
#[test]
fn test_error_message_for_missing_package_group() {
    let mut t = new_test();
    t.scratch.file(
        "apple/BUILD",
        &["filegroup(name='apple', srcs=['x.txt'], visibility=['//non:existent'])"],
    );
    t.remove_fail_fast_handler();
    assert_view_creation_failed(t.update(&["//apple"]));
    t.assert_does_not_contain_event("implicitly depends upon");
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1487 BuildViewTest.allowedRuleClassesAndAllowedRuleClassesWithWarning
#[test]
fn allowed_rule_classes_and_allowed_rule_classes_with_warning() {
    let mut t = new_test();
    t.set_rules_available_in_tests(vec![Box::new(MockRule::new(|| {
        let mut deps = attr("deps", Type::LabelList);
        deps.allowed_file_types(FileTypeSet::NoFile)
            .allowed_rule_classes(&["java_library", "java_binary"])
            .allowed_rule_classes_with_warning(&["genrule"]);
        MockRule::define("custom_rule", vec![deps])
    }))]);

    t.scratch.file(
        "foo/BUILD",
        &[r#"genrule(
    name = 'genlib',
    srcs = [],
    outs = ['genlib.out'],
    cmd = 'echo hi > $@')
custom_rule(
    name = 'foo',
    deps = [':genlib'])
"#],
    );

    t.update(&["//foo"]).unwrap();
    let expected = t.ws(
        "WARNING /workspace/foo/BUILD:6:12: in deps attribute of custom_rule rule //foo:foo: \
         genrule rule '//foo:genlib' is unexpected here (expected java_library or java_binary); \
         continuing anyway",
    );
    t.assert_contains_event(&expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1517 BuildViewTest.errorInImplicitDeps
#[test]
fn error_in_implicit_deps() {
    let mut t = new_test();
    t.set_rules_available_in_tests(vec![Box::new(MockRule::new(|| {
        let mut implicit1 = attr("$implicit1", Type::LabelList);
        implicit1.value(Some(AttrValue::LabelList(vec![
            Label::parse_canonical_unchecked("//bad2:label"),
            Label::parse_canonical_unchecked("//foo:dep"),
        ])));
        let mut implicit2 = attr("$implicit2", Type::Label);
        implicit2.value(Some(AttrValue::Label(Label::parse_canonical_unchecked(
            "//bad:label",
        ))));
        MockRule::define("custom_rule", vec![implicit1, implicit2])
    }))]);
    t.scratch.file(
        "foo/BUILD",
        &["custom_rule(name = 'foo')\nfilegroup(name = 'dep')\n"],
    );
    t.scratch.file(
        "bad/BUILD",
        &["filegroup(name = 'other_label', nonexistent_attribute = 'blah')\nfilegroup(name = 'label')\n"],
    );
    // bad2/BUILD is completely missing.
    t.remove_fail_fast_handler();
    let flags = t.default_flags().with(Flag::KeepGoing);
    let _ = t.update_with(&flags, &[], &["//foo:foo"]);
    t.assert_contains_event(
        "every rule of type custom_rule implicitly depends upon the target '//bad2:label', but \
         this target could not be found because of: no such package 'bad2': BUILD file not found",
    );
    t.assert_contains_event(
        "every rule of type custom_rule implicitly depends upon the target '//bad:label', but this \
         target could not be found because of: Target '//bad:label' contains an error and its \
         package is in error",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1561 BuildViewTest.onlyAllowedRuleClassesWithWarning
#[test]
fn only_allowed_rule_classes_with_warning() {
    let mut t = new_test();
    t.set_rules_available_in_tests(vec![Box::new(MockRule::new(|| {
        let mut deps = attr("deps", Type::LabelList);
        deps.allowed_file_types(FileTypeSet::NoFile)
            .allowed_rule_classes_with_warning(&["genrule"]);
        MockRule::define("custom_rule", vec![deps])
    }))]);

    t.scratch.file(
        "foo/BUILD",
        &[r#"genrule(
    name = 'genlib',
    srcs = [],
    outs = ['genlib.out'],
    cmd = 'echo hi > $@')
custom_rule(
    name = 'foo',
    deps = [':genlib'])
"#],
    );

    t.update(&["//foo"]).unwrap();
    let expected = t.ws(
        "WARNING /workspace/foo/BUILD:6:12: in deps attribute of custom_rule rule //foo:foo: \
         genrule rule '//foo:genlib' is unexpected here; continuing anyway",
    );
    t.assert_contains_event(&expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1589 BuildViewTest.testExistingRule
#[test]
fn test_existing_rule() {
    let mut t = new_test();
    t.scratch.file(
        "pkg/BUILD",
        &[r#"genrule(name='foo',
        cmd = '',
        srcs=['a.src'],
        outs=['a.out'])
print(existing_rule('foo')['kind'])
print(existing_rule('bar'))
"#],
    );
    t.reporter
        .set_output_filter(RegexOutputFilter::for_regex("^//pkg").unwrap());
    t.update(&["//pkg:foo"]).unwrap();
    let expected = t.ws("DEBUG /workspace/pkg/BUILD:5:6: genrule");
    t.assert_contains_event(&expected);
    let expected = t.ws("DEBUG /workspace/pkg/BUILD:6:6: None");
    t.assert_contains_event(&expected);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1607 BuildViewTest.testExistingRules
#[test]
fn test_existing_rules() {
    let mut t = new_test();
    t.scratch.file(
        "pkg/BUILD",
        &[r#"genrule(name='foo',
        cmd = '',
        srcs=['a.src'],
        outs=['a.out'])
print(existing_rules().keys())
"#],
    );
    t.reporter
        .set_output_filter(RegexOutputFilter::for_regex("^//pkg").unwrap());
    t.update(&["//pkg:foo"]).unwrap();
    let expected = t.ws("DEBUG /workspace/pkg/BUILD:5:6: [\"foo\"]");
    t.assert_contains_event(&expected);
}

/// Smoke test for the Skyframe code path.
// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:926 BuildViewTest.testSkyframe
#[test]
fn test_skyframe() {
    let mut t = new_test();
    use_test_rule_class_provider(&mut t);
    setup_dummy_rule(&mut t);
    let aout_label = "//pkg:a.out";

    t.update(&[aout_label]).unwrap();

    // However, a ConfiguredTarget was actually produced.
    let targets = t.get_analysis_result().get_targets_to_build().to_vec();
    assert_eq!(targets.len(), 1, "{targets:?}");
    let target = &targets[0];
    assert_eq!(target.get_label().to_string(), aout_label);

    let aout = get_files_to_build(target).get_singleton().clone();
    let action = t.get_generating_action(&aout).unwrap();
    assert!(
        action.as_any().is::<FailAction>(),
        "{}",
        action.get_mnemonic()
    );
}

/// Regression test: IllegalStateException in BuildView.update() on circular dependency instead
/// of graceful failure.
// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:1202 BuildViewTest.testCircularDependency
#[test]
fn test_circular_dependency() {
    let mut t = new_test();
    t.scratch.file(
        "cycle/BUILD",
        &[r#"load("@rules_cc//cc:cc_library.bzl", "cc_library")
cc_library(name = 'foo', srcs = ['foo.cc'], deps = [':bar'])
cc_library(name = 'bar', srcs = ['bar.cc'], deps = [':foo'])
"#],
    );
    t.remove_fail_fast_handler();
    let expected = assert_view_creation_failed(t.update(&["//cycle:foo"]));
    t.assert_contains_event("in cc_library rule //cycle:foo: cycle in dependency graph:");
    assert!(
        expected.contains("Analysis of target '//cycle:foo' failed; build aborted"),
        "{expected}"
    );
}

/// Regression test: cycle node depends on error.
// Java: src/test/java/com/google/devtools/build/lib/analysis/BuildViewTest.java:662 BuildViewTest.testErrorBelowCycle
#[test]
#[ignore = "needs BuildViewTestBase.injectGraphListenerForTesting (InMemoryMemoizingEvaluator.injectGraphTransformerForTesting with DeterministicHelper.makeTransformer) in the harness"]
fn test_error_below_cycle() {}

/// `assertThrows(ViewCreationFailedException.class, () -> update(...))`: the exception's message.
fn assert_view_creation_failed(result: Result<&AnalysisResult, UpdateError>) -> String {
    match result {
        Err(UpdateError::ViewCreationFailed { message, .. }) => message,
        Err(e) => panic!("expected ViewCreationFailedException, got {e:?}"),
        Ok(_) => panic!("expected ViewCreationFailedException, but nothing was thrown"),
    }
}

/// `assertThat(labels).containsExactly(...)` of `Label.parseCanonical(...)`s.
fn assert_contains_exactly_labels(labels: &[Label], expected: &[&str]) {
    let expected: Vec<Label> = expected.iter().map(|l| parse_label(l)).collect();
    assert_eq!(labels.len(), expected.len(), "{labels:?} vs {expected:?}");
    for label in &expected {
        assert!(
            labels.contains(label),
            "{labels:?} does not contain {label}"
        );
    }
}

/// `useRuleClassProvider(TestRuleClassProvider.getRuleClassProvider())`.
///
/// PORT: Java's `AnalysisTestCase` uses this provider by default
/// (`analysisMock.createRuleClassProvider()` is `LoadingMock.createRuleClassProvider`); the
/// harness's default is Bazel's, so the tests that need `testing_dummy_rule` ask for it.
// Java: src/test/java/com/google/devtools/build/lib/packages/util/LoadingMock.java:39 LoadingMock.createRuleClassProvider
fn use_test_rule_class_provider(t: &mut AnalysisTestCase) {
    t.use_shared_rule_class_provider(TestRuleClassProvider::get_rule_class_provider());
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestBase.java:41 BuildViewTestBase.setupDummyRule
fn setup_dummy_rule(t: &mut AnalysisTestCase) {
    t.scratch.file(
        "pkg/BUILD",
        &[r#"testing_dummy_rule(
    name = "foo",
    srcs = ["a.src"],
    outs = ["a.out"],
)
"#],
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestBase.java:53 BuildViewTestBase.runAnalysisWithOutputFilter
fn run_analysis_with_output_filter(t: &mut AnalysisTestCase, output_filter: &str) {
    t.scratch
        .file("java/a/BUILD", &["exports_files(['A.java'])"]);
    t.scratch.file(
        "java/b/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
java_library(name = 'b', srcs = ['//java/a:A.java'])
"#],
    );
    t.scratch.file(
        "java/c/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
java_library(name = 'c', exports = ['//java/b:b'])
"#],
    );
    t.reporter
        .set_output_filter(RegexOutputFilter::for_regex(output_filter).unwrap());
    t.update(&["//java/c:c"]).unwrap();
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestBase.java:79 BuildViewTestBase.runTestDepOnGoodTargetInBadPkgAndTransitiveCycle
fn run_test_dep_on_good_target_in_bad_pkg_and_transitive_cycle(
    t: &mut AnalysisTestCase,
    incremental: bool,
) {
    t.remove_fail_fast_handler();
    t.scratch.file(
        "parent/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
foo_library(
    name = "foo",
    srcs = [
        "//badpkg:okay-target",
        "//okaypkg:transitively-a-cycle",
    ],
)
"#],
    );
    let symlinkcycle_build_file = t.scratch.file(
        "symlinkcycle/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'cycle', srcs = glob(['*.sh']))",
        ],
    );
    let dir_path = symlinkcycle_build_file.get_parent_directory().unwrap();
    dir_path
        .get_relative_str("foo.sh")
        .create_symbolic_link_to_fragment(&PathFragment::create("foo.sh"))
        .unwrap();
    t.scratch.file(
        "okaypkg/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
foo_library(
    name = "transitively-a-cycle",
    srcs = ["//symlinkcycle:cycle"],
)
"#],
    );
    let badpkg_build_file = t.scratch.file(
        "badpkg/BUILD",
        &["exports_files([\"okay-target\"])\n\nfail()\n"],
    );
    if incremental {
        let flags = t.default_flags().with(Flag::KeepGoing);
        let _ = t.update_with(&flags, &[], &["//okaypkg:transitively-a-cycle"]);
        t.assert_contains_event("circular symlinks detected");
        t.event_collector.clear();
    }
    let flags = t.default_flags().with(Flag::KeepGoing);
    let _ = t.update_with(&flags, &[], &["//parent:foo"]);
    // Each event string may contain stack traces and error messages with multiple file names.
    t.assert_contains_event_with_frequency(badpkg_build_file.as_fragment().get_path_string(), 1);
    // TODO(nharmata): This test currently only works because each BuildViewTest#update call
    // dirties all FileNodes that are in error. There is actually a skyframe bug with cycle
    // reporting on incremental builds (see b/14622820).
    t.assert_contains_event("circular symlinks detected");
}

/// The `parent` and `child` packages of the `testNonTopLevelErrorsPrintedExactlyOnce` cases.
fn scratch_parent_and_bad_child(t: &mut AnalysisTestCase) {
    t.scratch.file(
        "parent/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'a', deps = ['//child:b'])",
        ],
    );
    t.scratch.file(
        "child/BUILD",
        &[r#"load('//test_defs:foo_library.bzl', 'foo_library')
foo_library(name = 'b')
fail('some error')
"#],
    );
}

/// The assertions of the `testNonTopLevelErrorsPrintedExactlyOnce` cases.
fn assert_child_error_printed_once(t: &AnalysisTestCase) {
    t.assert_contains_event_with_frequency("some error", 1);
    t.assert_contains_event_with_frequency(
        "Target '//child:b' contains an error and its package is in error and referenced by '//parent:a'",
        1,
    );
}

/// The `java` package of the `testReportsNonExistentPackageAnalysisRootCauses` cases.
fn scratch_library_invalid_dep(t: &mut AnalysisTestCase) {
    t.scratch.file(
        "java/BUILD",
        &[r#"load("@rules_java//java:defs.bzl", "java_library")
java_library(
    name='library_invalid_dep',
    srcs=['NoOp.java'],
    deps=['//non/existent/package:target'])
java_library(
    name='other',
    srcs=['NoOp.java'],
    deps=[])
"#],
    );
    t.scratch
        .file("java/NoOp.java", &["class NoOp { private NoOp() {} }"]);
}

/// The `AnalysisFailureRecorder` assertions: one `AnalysisFailureEvent` of `failed_target` with
/// the legacy failure reason `reason`, and one `AnalysisRootCauseEvent` of `reason`.
fn assert_one_analysis_failure(t: &AnalysisTestCase, reason: &str, failed_target: &str) {
    let events = t.event_bus.get::<AnalysisFailureEvent>();
    assert_eq!(events.len(), 1, "{events:?}");
    let event = &events[0];
    assert_eq!(
        event.get_legacy_failure_reason().unwrap().to_string(),
        reason
    );
    assert_eq!(
        event.get_failed_target().get_label().to_string(),
        failed_target
    );

    let causes = t.event_bus.get::<AnalysisRootCauseEvent>();
    assert_eq!(causes.len(), 1, "{causes:?}");
    assert_eq!(causes[0].label.to_string(), reason);
}
