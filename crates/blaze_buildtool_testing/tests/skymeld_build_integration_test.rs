//! Port of `SkymeldBuildIntegrationTest`
//! (src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java):
//! integration tests for project Skymeld, interleaving Skyframe's analysis and execution phases.
//!
//! Each Java case with `@TestParameter`s is one Rust test per combination, named
//! `<case>_<parameter>_<value>...`.
//!
//! PORT: Java calls `BuildTool.buildTargets` and asserts the class of the exception it throws;
//! here the command runs through the dispatcher, and `BuildTool.processRequest` maps the
//! exception to the command's exit code: `ViewCreationFailedException` to `PARSING_FAILURE`,
//! `BuildFailedException` to the exit code of its failure detail (`BUILD_FAILURE` in these
//! cases). The tests assert those exit codes (Java `BuildTool.java:968`).

use std::sync::Arc;

use blaze_buildtool::buildtool::buildevent::AnalysisPhaseCompleteEvent;
use blaze_buildtool_testing::BuildIntegrationTestCase;
use blaze_events::EventKind;
use blaze_runtime::command::BlazeCommandResult;
use blaze_sky_exec::events::{TopLevelEntityAnalysisConcludedEvent, downcast_event};
use blaze_util::exit_code::ExitCode;
use parking_lot::Mutex;

// -------------------------------------------------------------------------------------------
// The server log records of `SkymeldModule` (Java `divertLogging(Level.INFO, outErr,
// Logger.getLogger(SkymeldModule.class.getName()))`).

static LOG_RECORDS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn capture_log(
    _level: blaze_util::server_logger::Level,
    class: &str,
    _method: &str,
    message: &str,
    _cause: Option<&str>,
) {
    LOG_RECORDS
        .lock()
        .push((class.to_owned(), message.to_owned()));
}

/// `divertInfoLogToOutErr()`: from now on the info records of `SkymeldModule` are collected;
/// the returned closure gives their text (Java `recordedOutput.errAsLatin1()`).
///
/// PORT: the records go to a process-wide sink (`blaze_util::server_logger`), which every
/// test's fixture sets before it creates its runtime (the first one set in a process stays).
fn divert_info_log_to_out_err() -> impl Fn() -> String {
    LOG_RECORDS.lock().clear();
    || {
        LOG_RECORDS
            .lock()
            .iter()
            .filter(|(class, _)| class == "com.google.devtools.build.lib.skyframe.SkymeldModule")
            .map(|(_, message)| format!("{message}\n"))
            .collect()
    }
}

// -------------------------------------------------------------------------------------------
// The test class.

/// `EventsSubscriber`: the `TopLevelEntityAnalysisConcludedEvent`s and
/// `AnalysisPhaseCompleteEvent`s of the commands.
#[derive(Default)]
struct EventsSubscriber {
    top_level_entity_analysis_concluded_events: Mutex<usize>,
    /// (original labels of the top-level targets, time in ms) of each event.
    analysis_phase_complete_events: Mutex<Vec<(Vec<String>, i64)>>,
}

impl blaze_events::EventBus for EventsSubscriber {
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:1061 EventsSubscriber.recordTopLevelEntityAnalysisConcludedEvent
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:1066 EventsSubscriber.recordAnalysisPhaseCompleteEvent
    fn post(&self, event: Arc<dyn blaze_events::Postable>) {
        if downcast_event::<TopLevelEntityAnalysisConcludedEvent>(&event).is_some() {
            *self.top_level_entity_analysis_concluded_events.lock() += 1;
        }
        if let Some(e) = downcast_event::<AnalysisPhaseCompleteEvent>(&event) {
            self.analysis_phase_complete_events.lock().push((
                e.get_top_level_target_original_labels()
                    .iter()
                    .map(|l| l.get_canonical_form())
                    .collect(),
                e.get_time_in_ms(),
            ));
        }
    }
}

/// The fixture with the class's `@Before setUp`.
struct Test {
    t: BuildIntegrationTestCase,
    events_subscriber: Arc<EventsSubscriber>,
}

impl Test {
    // Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:69 SkymeldBuildIntegrationTest.setUp
    fn new() -> Test {
        // The capture sink is set before the first runtime of the process, which would set its
        // own otherwise (see `divert_info_log_to_out_err`).
        blaze_util::server_logger::set_sink(capture_log);
        let mut t = BuildIntegrationTestCase::new();
        t.add_options(&["--experimental_merged_skyframe_analysis_execution"]);
        let events_subscriber = Arc::new(EventsSubscriber::default());
        t.register_subscriber(events_subscriber.clone());
        Test {
            t,
            events_subscriber,
        }
    }

    /// A simple rule that has srcs, deps and writes these attributes to its output.
    fn write_my_rule_bzl(&self) {
        self.t.write(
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

    fn write_analysis_failure_aspect_bzl(&self) {
        self.t.write(
            "foo/aspect.bzl",
            &[
                "def _aspect_impl(target, ctx):",
                "    malformed",
                "",
                "analysis_err_aspect = aspect(implementation = _aspect_impl)",
            ],
        );
    }

    fn write_execution_failure_aspect_bzl(&self) {
        self.t.write(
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

    fn write_environment_rules(&self, defaults: &[&str]) {
        let mut defaults_builder = String::new();
        for default_env in defaults {
            defaults_builder.push_str(&format!("'{default_env}', "));
        }
        let defaults_line = format!("    defaults = [{defaults_builder}])");
        self.t.write(
            "buildenv/BUILD",
            &[
                "environment_group(",
                "    name = 'group',",
                "    environments = [':one', ':two'],",
                &defaults_line,
                "environment(name = 'one')",
                "environment(name = 'two')",
            ],
        );
    }

    /// PORT: Java's mock module setup makes `@rules_cc` visible; here the workspace's
    /// `MODULE.bazel` adds the real module (from the shared repository cache) next to the
    /// fixture's `platforms`, and the autoconfigured C++ toolchain gets a `PATH` (the fixture's
    /// command has no client environment), as in the RewindingTest port.
    fn use_rules_cc(&mut self) {
        self.t.write(
            "MODULE.bazel",
            &[
                "bazel_dep(name = \"platforms\", version = \"1.0.0\")",
                "bazel_dep(name = \"rules_cc\", version = \"0.2.17\")",
            ],
        );
        self.t.add_options(&["--repo_env=PATH=/usr/bin:/bin"]);
    }

    fn write_foo_build(&self, lines: &[&str]) {
        self.t.write("foo/BUILD", lines);
    }

    fn build_target(&mut self, targets: &[&str]) -> BlazeCommandResult {
        self.t.build_target(targets).clone()
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:156 SkymeldBuildIntegrationTest.assertSingleOutputBuilt
    fn assert_single_output_built(&self, target: &str) -> std::path::PathBuf {
        let artifacts = self.t.get_artifacts(target);
        assert_eq!(artifacts.len(), 1, "{target}: {artifacts:?}");
        let single_output = std::path::PathBuf::from(artifacts[0].get_path().get_path_string());
        assert!(single_output.is_file(), "{}", single_output.display());
        single_output
    }

    // Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:1026 SkymeldBuildIntegrationTest.assertSingleAnalysisPhaseCompleteEventWithLabels
    fn assert_single_analysis_phase_complete_event_with_labels(&self, labels: &[&str]) {
        let events = self.events_subscriber.analysis_phase_complete_events.lock();
        assert_eq!(events.len(), 1);
        let (event_labels, time_in_ms) = &events[0];
        assert!(*time_in_ms > 0, "getTimeInMs() = {time_in_ms}");
        assert_contains_exactly(event_labels, labels);
    }

    fn top_level_entity_analysis_concluded_events(&self) -> usize {
        *self
            .events_subscriber
            .top_level_entity_analysis_concluded_events
            .lock()
    }

    fn analysis_phase_complete_events(&self) -> usize {
        self.events_subscriber
            .analysis_phase_complete_events
            .lock()
            .len()
    }

    /// `events.assertContainsError(expected)`.
    fn assert_contains_error(&self, expected: &str) {
        self.assert_contains(EventKind::Error, expected);
    }

    fn assert_contains_warning(&self, expected: &str) {
        self.assert_contains(EventKind::Warning, expected);
    }

    fn assert_contains(&self, kind: EventKind, expected: &str) {
        let events = self.t.events();
        assert!(
            events
                .iter()
                .any(|e| e.get_kind() == kind && e.get_message().contains(expected)),
            "no {kind:?} event containing {expected:?} among {:?}",
            events
                .iter()
                .map(|e| (e.get_kind(), e.get_message()))
                .collect::<Vec<_>>()
        );
    }

    fn assert_no_warnings(&self) {
        let warnings: Vec<String> = self
            .t
            .events()
            .iter()
            .filter(|e| e.get_kind() == EventKind::Warning)
            .map(|e| e.get_message().to_string())
            .collect();
        assert!(warnings.is_empty(), "warnings: {warnings:?}");
    }
}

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

/// `assertThrows(BuildFailedException.class, ...)` (see the module documentation).
fn assert_build_failed(result: &BlazeCommandResult) {
    assert_eq!(
        result.get_exit_code(),
        ExitCode::BUILD_FAILURE,
        "{:?}",
        result.get_failure_detail()
    );
}

/// `assertThrows(ViewCreationFailedException.class, ...)` (see the module documentation).
fn assert_view_creation_failed(result: &BlazeCommandResult) {
    assert_eq!(
        result.get_exit_code(),
        ExitCode::PARSING_FAILURE,
        "{:?}",
        result.get_failure_detail()
    );
}

const MY_RULE_BAR_AND_FOO: &[&str] = &[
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
];

const MY_RULE_FOO: &[&str] = &[
    "load(\"//foo:my_rule.bzl\", \"my_rule\")",
    "",
    "my_rule(",
    "    name = \"foo\",",
    "    srcs = [\"foo.in\"],",
    ")",
];

const EXECUTION_FAILURE_AND_FOO: &[&str] = &[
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
];

const ANALYSIS_FAILURE_AND_FOO: &[&str] = &[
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
];

const CC_FOO_BAR: &[&str] = &[
    "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
    "cc_library(",
    "    name = \"foo\",",
    "    srcs = [\"foo.cc\"],",
    "    deps = [\":bar\"],",
    ")",
    "",
    "cc_library(",
    "    name = \"bar\",",
    "    srcs = [\"bar.cc\"],",
    ")",
];

// -------------------------------------------------------------------------------------------
// The tests.

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:164 SkymeldBuildIntegrationTest.nobuild_warning
#[test]
fn nobuild_warning() {
    let recorded_output = divert_info_log_to_out_err();
    let mut t = Test::new();
    t.write_my_rule_bzl();
    t.write_foo_build(MY_RULE_FOO);
    t.t.write("foo/foo.in", &[]);
    t.t.add_options(&["--nobuild"]);

    let result = t.build_target(&["//foo:foo"]);

    assert_success(&result);
    assert!(
        recorded_output().contains(
            "--experimental_merged_skyframe_analysis_execution is incompatible with --nobuild \
             and will be ignored"
        ),
        "{}",
        recorded_output()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:190 SkymeldBuildIntegrationTest.multiTargetBuild_success
#[test]
fn multi_target_build_success() {
    let mut t = Test::new();
    t.write_my_rule_bzl();
    t.write_foo_build(MY_RULE_BAR_AND_FOO);
    t.t.write("foo/foo.in", &[]);
    t.t.write("foo/bar.in", &[]);

    let result = t.build_target(&["//foo:foo", "//foo:bar"]);

    assert_success(&result);
    t.assert_single_output_built("//foo:foo");
    t.assert_single_output_built("//foo:bar");

    assert_contains_exactly(
        &t.t.get_labels_of_analyzed_targets(),
        &["//foo:foo", "//foo:bar"],
    );
    assert_contains_exactly(
        &t.t.get_labels_of_built_targets(),
        &["//foo:foo", "//foo:bar"],
    );

    assert_eq!(t.top_level_entity_analysis_concluded_events(), 2);
    t.assert_single_analysis_phase_complete_event_with_labels(&["//foo:foo", "//foo:bar"]);

    assert!(t.t.get_output_path().join("build-info.txt").is_file());
    assert!(t.t.get_output_path().join("build-changelist.txt").is_file());
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:230 SkymeldBuildIntegrationTest.multiTargetNullIncrementalBuild_success
#[test]
fn multi_target_null_incremental_build_success() {
    let mut t = Test::new();
    t.write_my_rule_bzl();
    t.write_foo_build(MY_RULE_BAR_AND_FOO);
    t.t.write("foo/foo.in", &[]);
    t.t.write("foo/bar.in", &[]);

    // First build, ignored.
    t.build_target(&["//foo:foo", "//foo:bar"]);
    let result = t.build_target(&["//foo:foo", "//foo:bar"]);

    assert_success(&result);
    t.assert_single_output_built("//foo:foo");
    t.assert_single_output_built("//foo:bar");

    assert!(t.t.get_output_path().join("build-info.txt").is_file());
    assert!(t.t.get_output_path().join("build-changelist.txt").is_file());
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:266 SkymeldBuildIntegrationTest.sequentialBuilds_verifyNodesAreDone
fn sequential_builds_verify_nodes_are_done(merged_analysis_execution: bool) {
    let mut t = Test::new();
    t.t.add_options(&[&format!(
        "--experimental_merged_skyframe_analysis_execution={merged_analysis_execution}"
    )]);
    // PORT: Java's mock MODULE.bazel has no bazel_dep, so its lockfiles equal the empty one and
    // are never written (BazelLockFileModule.afterCommand writes them only when they change).
    // This fixture's MODULE.bazel depends on `platforms` from the registry, so the first build
    // would create MODULE.bazel.lock (workspace and output base), and the next one would see both
    // files changed and dirty everything that depends on them. Without a lockfile, as in Java's
    // environment, the builds change only what Java's do (`build_id`).
    t.t.add_options(&["--lockfile_mode=off"]);
    t.t.write("hello/x.txt", &["x"]);
    t.t.write(
        "hello/BUILD",
        &[
            "genrule(",
            "    name = \"target\",",
            "    srcs = [\"x.txt\"],",
            "    outs = [\"out\"],",
            "    cmd = \"cat $< > $@\",",
            ")",
            "",
            "genrule(",
            "    name = \"target2\",",
            "    srcs = [\"x.txt\"],",
            "    outs = [\"out2\"],",
            "    cmd = \"cat $< > $@\",",
            ")",
        ],
    );

    t.build_target(&["//hello:target"]);
    // getDoneValues() containsExactlyEntriesIn getValues() (IS_EQUIVALENT_SKY_VALUE: the same
    // value objects).
    let assert_all_done = |t: &Test| {
        let evaluator =
            t.t.get_kept_evaluator()
                .expect("the graph kept by the server");
        let done = evaluator.get_done_values();
        let values = evaluator.get_values();
        // PORT: without Skymeld Blaze builds through BuildDriverKeys too (blaze_runtime
        // `commands/build.rs`, a declared deviation); Java's path has none. Such a key of an
        // earlier build is dirtied by the next build's `BUILD_ID` and not evaluated again, as the
        // Skymeld path's is (the case below); it is not counted here.
        let not_done: Vec<String> = values
            .keys()
            .filter(|k| !done.contains_key(*k))
            .filter(|k| merged_analysis_execution || k.function_name().0 != "BUILD_DRIVER")
            .map(|k| format!("{}:{k:?}", k.function_name().0))
            .collect();
        let not_in_values: Vec<String> = done
            .keys()
            .filter(|k| !values.contains_key(*k))
            .map(|k| format!("{k:?}"))
            .collect();
        assert!(
            not_done.is_empty() && not_in_values.is_empty(),
            "values not done: {not_done:?}; done values not in getValues: {not_in_values:?}"
        );
        for (key, value) in &values {
            // (The not-done keys are checked above.)
            if let Some(done_value) = done.get(key) {
                assert!(Arc::ptr_eq(value, done_value), "{key:?}");
            }
        }
    };
    assert_all_done(&t);

    t.build_target(&["//hello:target2"]);

    if merged_analysis_execution {
        // BuildDriverKey of the previous build with be marked dirty from its child BUILD_ID dep.
        // However, only the new BuildDriverKey will be evaluated and marked done.
        let evaluator =
            t.t.get_kept_evaluator()
                .expect("the graph kept by the server");
        let done = evaluator.get_done_values();
        let dirty: Vec<blaze_skyframe::SkyKey> = evaluator
            .get_values()
            .into_keys()
            .filter(|k| !done.contains_key(k))
            .collect();
        assert_eq!(
            dirty.len(),
            1,
            "{:?}",
            dirty
                .iter()
                .map(|k| format!("{}:{k:?}", k.function_name().0))
                .collect::<Vec<_>>()
        );
        let dirty_key = &dirty[0];
        // dirtyKey.getCanonicalName()
        let canonical_name = format!("{}:{:?}", dirty_key.function_name().0, dirty_key);
        assert!(
            canonical_name.contains(
                "BUILD_DRIVER:BuildDriverKey of ActionLookupKey: \
                 ConfiguredTargetKey{label=//hello:target"
            ),
            "{canonical_name}"
        );
        assert!(
            evaluator.get_lifecycle_state_for_testing(dirty_key)
                == Some(blaze_skyframe::LifecycleState::CheckDependencies)
        );
    } else {
        // This doesn't happen for non-Skymeld builds.
        assert_all_done(&t);
    }
}

#[test]
fn sequential_builds_verify_nodes_are_done_merged_analysis_execution_true() {
    sequential_builds_verify_nodes_are_done(true);
}

#[test]
fn sequential_builds_verify_nodes_are_done_merged_analysis_execution_false() {
    sequential_builds_verify_nodes_are_done(false);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:324 SkymeldBuildIntegrationTest.aspectAnalysisFailure_consistentWithNonSkymeld
fn aspect_analysis_failure_consistent_with_non_skymeld(
    keep_going: bool,
    merged_analysis_execution: bool,
) {
    let mut t = Test::new();
    t.t.add_options(&[&format!("--keep_going={keep_going}")]);
    t.t.add_options(&[&format!(
        "--experimental_merged_skyframe_analysis_execution={merged_analysis_execution}"
    )]);
    t.write_my_rule_bzl();
    t.write_analysis_failure_aspect_bzl();
    t.write_foo_build(MY_RULE_FOO);
    t.t.write("foo/foo.in", &[]);

    t.t.add_options(&[
        "--aspects=//foo:aspect.bzl%analysis_err_aspect",
        "--output_groups=files",
    ]);
    let result = t.build_target(&["//foo:foo"]);
    if keep_going {
        assert_build_failed(&result);
    } else {
        assert_view_creation_failed(&result);
    }
    t.assert_contains_error("compilation of module 'foo/aspect.bzl' failed");
}

#[test]
fn aspect_analysis_failure_consistent_with_non_skymeld_keep_going_true_merged_analysis_execution_true()
 {
    aspect_analysis_failure_consistent_with_non_skymeld(true, true);
}

#[test]
fn aspect_analysis_failure_consistent_with_non_skymeld_keep_going_true_merged_analysis_execution_false()
 {
    aspect_analysis_failure_consistent_with_non_skymeld(true, false);
}

#[test]
fn aspect_analysis_failure_consistent_with_non_skymeld_keep_going_false_merged_analysis_execution_true()
 {
    aspect_analysis_failure_consistent_with_non_skymeld(false, true);
}

#[test]
fn aspect_analysis_failure_consistent_with_non_skymeld_keep_going_false_merged_analysis_execution_false()
 {
    aspect_analysis_failure_consistent_with_non_skymeld(false, false);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:353 SkymeldBuildIntegrationTest.aspectExecutionFailure_consistentWithNonSkymeld
fn aspect_execution_failure_consistent_with_non_skymeld(
    keep_going: bool,
    merged_analysis_execution: bool,
) {
    let mut t = Test::new();
    t.t.add_options(&[&format!("--keep_going={keep_going}")]);
    t.t.add_options(&[&format!(
        "--experimental_merged_skyframe_analysis_execution={merged_analysis_execution}"
    )]);
    t.write_my_rule_bzl();
    t.write_execution_failure_aspect_bzl();
    t.write_foo_build(MY_RULE_FOO);
    t.t.write("foo/foo.in", &[]);

    t.t.add_options(&[
        "--aspects=//foo:aspect.bzl%execution_err_aspect",
        "--output_groups=files",
    ]);
    let result = t.build_target(&["//foo:foo"]);
    assert_build_failed(&result);
    t.assert_contains_error(
        "Action foo/aspect_output failed: (Exit 1): bash failed: error executing Action command",
    );
}

#[test]
fn aspect_execution_failure_consistent_with_non_skymeld_keep_going_true_merged_analysis_execution_true()
 {
    aspect_execution_failure_consistent_with_non_skymeld(true, true);
}

#[test]
fn aspect_execution_failure_consistent_with_non_skymeld_keep_going_true_merged_analysis_execution_false()
 {
    aspect_execution_failure_consistent_with_non_skymeld(true, false);
}

#[test]
fn aspect_execution_failure_consistent_with_non_skymeld_keep_going_false_merged_analysis_execution_true()
 {
    aspect_execution_failure_consistent_with_non_skymeld(false, true);
}

#[test]
fn aspect_execution_failure_consistent_with_non_skymeld_keep_going_false_merged_analysis_execution_false()
 {
    aspect_execution_failure_consistent_with_non_skymeld(false, false);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:379 SkymeldBuildIntegrationTest.targetExecutionFailure_consistentWithNonSkymeld
fn target_execution_failure_consistent_with_non_skymeld(
    keep_going: bool,
    merged_analysis_execution: bool,
) {
    let mut t = Test::new();
    t.t.add_options(&[&format!("--keep_going={keep_going}")]);
    t.t.add_options(&[&format!(
        "--experimental_merged_skyframe_analysis_execution={merged_analysis_execution}"
    )]);
    t.write_my_rule_bzl();
    t.write_foo_build(EXECUTION_FAILURE_AND_FOO);
    t.t.write("foo/foo.in", &[]);

    let result = t.build_target(&["//foo:foo", "//foo:execution_failure"]);
    assert_build_failed(&result);
    if keep_going {
        t.assert_single_output_built("//foo:foo");
    }
    t.assert_contains_error(
        "Action foo/execution_failure.out failed: missing input file '//foo:missing'",
    );
}

#[test]
fn target_execution_failure_consistent_with_non_skymeld_keep_going_true_merged_analysis_execution_true()
 {
    target_execution_failure_consistent_with_non_skymeld(true, true);
}

#[test]
fn target_execution_failure_consistent_with_non_skymeld_keep_going_true_merged_analysis_execution_false()
 {
    target_execution_failure_consistent_with_non_skymeld(true, false);
}

#[test]
fn target_execution_failure_consistent_with_non_skymeld_keep_going_false_merged_analysis_execution_true()
 {
    target_execution_failure_consistent_with_non_skymeld(false, true);
}

#[test]
fn target_execution_failure_consistent_with_non_skymeld_keep_going_false_merged_analysis_execution_false()
 {
    target_execution_failure_consistent_with_non_skymeld(false, false);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:412 SkymeldBuildIntegrationTest.targetAnalysisFailure_consistentWithNonSkymeld
fn target_analysis_failure_consistent_with_non_skymeld(
    keep_going: bool,
    merged_analysis_execution: bool,
) {
    let mut t = Test::new();
    t.t.add_options(&[&format!("--keep_going={keep_going}")]);
    t.t.add_options(&[&format!(
        "--experimental_merged_skyframe_analysis_execution={merged_analysis_execution}"
    )]);
    t.write_my_rule_bzl();
    t.write_foo_build(ANALYSIS_FAILURE_AND_FOO);
    t.t.write("foo/foo.in", &[]);

    let result = t.build_target(&["//foo:foo", "//foo:analysis_failure"]);
    if keep_going {
        assert_build_failed(&result);
        t.assert_single_output_built("//foo:foo");
    } else {
        assert_view_creation_failed(&result);
    }
    t.assert_contains_error("rule '//foo:missing' does not exist");
}

#[test]
fn target_analysis_failure_consistent_with_non_skymeld_keep_going_true_merged_analysis_execution_true()
 {
    target_analysis_failure_consistent_with_non_skymeld(true, true);
}

#[test]
fn target_analysis_failure_consistent_with_non_skymeld_keep_going_true_merged_analysis_execution_false()
 {
    target_analysis_failure_consistent_with_non_skymeld(true, false);
}

#[test]
fn target_analysis_failure_consistent_with_non_skymeld_keep_going_false_merged_analysis_execution_true()
 {
    target_analysis_failure_consistent_with_non_skymeld(false, true);
}

#[test]
fn target_analysis_failure_consistent_with_non_skymeld_keep_going_false_merged_analysis_execution_false()
 {
    target_analysis_failure_consistent_with_non_skymeld(false, false);
}

// Regression test for https://github.com/bazelbuild/bazel/issues/20443
// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:450 SkymeldBuildIntegrationTest.testKeepGoingWarningContainsDetails
#[test]
fn test_keep_going_warning_contains_details() {
    let mut t = Test::new();
    t.use_rules_cc();
    t.t.add_options(&["--keep_going"]);
    t.write_foo_build(&[
        "load(\"@rules_cc//cc:cc_library.bzl\", \"cc_library\")",
        "constraint_setting(name = \"incompatible_setting\")",
        "",
        "constraint_value(",
        "    name = \"incompatible\",",
        "    constraint_setting = \":incompatible_setting\",",
        "    visibility = [\"//visibility:public\"],",
        ")",
        "",
        "cc_library(",
        "    name = \"foo\",",
        "    srcs = [\"foo.cc\"],",
        "    target_compatible_with = [\"//foo:incompatible\"],",
        ")",
    ]);
    let result = t.build_target(&["//foo:foo"]);
    assert_build_failed(&result);
    t.assert_contains_warning(
        "errors encountered while analyzing target '//foo:foo', it will not be built.",
    );
    // The details.
    t.assert_contains_warning("Dependency chain:");
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:478 SkymeldBuildIntegrationTest.analysisAndExecutionFailure_keepGoing_bothReported
#[test]
fn analysis_and_execution_failure_keep_going_both_reported() {
    let mut t = Test::new();
    t.t.add_options(&["--keep_going"]);
    t.write_my_rule_bzl();
    t.write_foo_build(&[
        "load(\"//foo:my_rule.bzl\", \"my_rule\")",
        "",
        "my_rule(",
        "    name = \"execution_failure\",",
        "    srcs = [\"missing\"],",
        ")",
        "",
        "my_rule(",
        "    name = \"analysis_failure\",",
        "    srcs = [\"foo.in\"],",
        "    deps = [\":missing\"],",
        ")",
    ]);
    t.t.write("foo/foo.in", &[]);

    let result = t.build_target(&["//foo:analysis_failure", "//foo:execution_failure"]);
    assert_build_failed(&result);
    t.assert_contains_error(
        "Action foo/execution_failure.out failed: missing input file '//foo:missing'",
    );
    t.assert_contains_error("rule '//foo:missing' does not exist");

    assert!(
        t.t.get_labels_of_analyzed_targets()
            .contains(&"//foo:execution_failure".to_owned())
    );
    assert!(t.t.get_labels_of_built_targets().is_empty());
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:511 SkymeldBuildIntegrationTest.symlinkPlantedLocalAction_success
#[test]
fn symlink_planted_local_action_success() {
    let mut t = Test::new();
    t.t.add_options(&["--spawn_strategy=standalone"]);
    t.write_foo_build(&[
        "genrule(",
        "    name = \"foo\",",
        "    srcs = [\"foo.in\"],",
        "    outs = [\"foo.out\"],",
        "    cmd = \"cp $< $@\",",
        ")",
    ]);
    t.t.write("foo/foo.in", &[]);

    let result = t.build_target(&["//foo:foo"]);

    assert_success(&result);
    t.assert_single_output_built("//foo:foo");
}

fn resolve(path: &std::path::Path) -> std::path::PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:532 SkymeldBuildIntegrationTest.symlinksPlanted
#[test]
fn symlinks_planted() {
    let mut t = Test::new();
    let execroot = t.t.get_exec_root();
    t.write_my_rule_bzl();
    let foo_dir =
        t.t.write("foo/BUILD", MY_RULE_FOO)
            .parent()
            .unwrap()
            .to_owned();
    t.t.write("foo/foo.in", &[]);
    let unused_dir = t.t.write("unused/dummy", &[]).parent().unwrap().to_owned();

    // Before the build: no symlink.
    assert!(!execroot.join("foo").exists());

    t.build_target(&["//foo:foo"]);

    // After the build: symlinks to the source directory, even unused packages.
    assert_eq!(resolve(&execroot.join("foo")), resolve(&foo_dir));
    assert_eq!(resolve(&execroot.join("unused")), resolve(&unused_dir));
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:561 SkymeldBuildIntegrationTest.symlinksPlantedExceptProductNamePrefixAndIgnoredPaths
#[test]
fn symlinks_planted_except_product_name_prefix_and_ignored_paths() {
    let mut t = Test::new();
    let product_name = t.t.get_runtime().get_product_name().to_owned();
    let execroot = t.t.get_exec_root();
    t.write_my_rule_bzl();
    let foo_dir =
        t.t.write("foo/BUILD", MY_RULE_FOO)
            .parent()
            .unwrap()
            .to_owned();
    t.t.write("foo/foo.in", &[]);
    let unused_dir = t.t.write("unused/dummy", &[]).parent().unwrap().to_owned();
    t.t.write(".bazelignore", &["ignored"]);
    t.t.write("ignored/dummy", &[]);
    t.t.write(&format!("{product_name}-dir/dummy"), &[]);

    // Before the build: no symlink.
    assert!(!execroot.join("foo").exists());

    t.build_target(&["//foo:foo"]);

    // After the build: symlinks to the source directory, even unused packages, except for those
    // in the .bazelignore file and those with the bazel- prefix.
    assert_eq!(resolve(&execroot.join("foo")), resolve(&foo_dir));
    assert_eq!(resolve(&execroot.join("unused")), resolve(&unused_dir));
    assert!(!execroot.join("ignored").exists());
    assert!(!execroot.join(format!("{product_name}-dir")).exists());
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:597 SkymeldBuildIntegrationTest.symlinksReplantedEachBuild
#[test]
fn symlinks_replanted_each_build() {
    let mut t = Test::new();
    let execroot = t.t.get_exec_root();
    t.write_my_rule_bzl();
    let foo_dir =
        t.t.write("foo/BUILD", MY_RULE_FOO)
            .parent()
            .unwrap()
            .to_owned();
    t.t.write("foo/foo.in", &[]);
    let unused_dir = t.t.write("unused/dummy", &[]).parent().unwrap().to_owned();

    t.build_target(&["//foo:foo"]);

    // After the 1st build: symlinks to the source directory, even unused packages.
    assert_eq!(resolve(&execroot.join("foo")), resolve(&foo_dir));
    assert_eq!(resolve(&execroot.join("unused")), resolve(&unused_dir));

    std::fs::remove_dir_all(&unused_dir).unwrap();

    t.build_target(&["//foo:foo"]);

    // After the 2nd build: symlink to unusedDir is gone, since the package itself was deleted.
    assert_eq!(resolve(&execroot.join("foo")), resolve(&foo_dir));
    // Path.exists() follows the symlink.
    assert!(!execroot.join("unused").exists());
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:631 SkymeldBuildIntegrationTest.targetAnalysisFailure_skymeld_correctAnalysisEvents
fn target_analysis_failure_skymeld_correct_analysis_events(keep_going: bool) {
    let mut t = Test::new();
    t.t.add_options(&[&format!("--keep_going={keep_going}")]);
    t.write_my_rule_bzl();
    t.write_foo_build(ANALYSIS_FAILURE_AND_FOO);
    t.t.write("foo/foo.in", &[]);

    let result = t.build_target(&["//foo:foo", "//foo:analysis_failure"]);
    if keep_going {
        assert_build_failed(&result);

        assert_eq!(t.top_level_entity_analysis_concluded_events(), 2);
        t.assert_single_analysis_phase_complete_event_with_labels(&["//foo:foo"]);
    } else {
        assert_view_creation_failed(&result);
        assert_eq!(t.analysis_phase_complete_events(), 0);
    }
}

#[test]
fn target_analysis_failure_skymeld_correct_analysis_events_keep_going_true() {
    target_analysis_failure_skymeld_correct_analysis_events(true);
}

#[test]
fn target_analysis_failure_skymeld_correct_analysis_events_keep_going_false() {
    target_analysis_failure_skymeld_correct_analysis_events(false);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:668 SkymeldBuildIntegrationTest.aspectAnalysisFailure_skymeld_correctAnalysisEvents
fn aspect_analysis_failure_skymeld_correct_analysis_events(keep_going: bool) {
    let mut t = Test::new();
    t.t.add_options(&[&format!("--keep_going={keep_going}")]);
    t.write_my_rule_bzl();
    t.write_analysis_failure_aspect_bzl();
    t.write_foo_build(MY_RULE_FOO);
    t.t.write("foo/foo.in", &[]);

    t.t.add_options(&[
        "--aspects=//foo:aspect.bzl%analysis_err_aspect",
        "--output_groups=files",
    ]);
    let result = t.build_target(&["//foo:foo"]);
    if keep_going {
        assert_build_failed(&result);
        assert_eq!(t.top_level_entity_analysis_concluded_events(), 2);
        t.assert_single_analysis_phase_complete_event_with_labels(&["//foo:foo"]);
    } else {
        assert_view_creation_failed(&result);
        assert_eq!(t.analysis_phase_complete_events(), 0);
    }
    t.assert_contains_error("compilation of module 'foo/aspect.bzl' failed");
}

#[test]
fn aspect_analysis_failure_skymeld_correct_analysis_events_keep_going_true() {
    aspect_analysis_failure_skymeld_correct_analysis_events(true);
}

#[test]
fn aspect_analysis_failure_skymeld_correct_analysis_events_keep_going_false() {
    aspect_analysis_failure_skymeld_correct_analysis_events(false);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:698 SkymeldBuildIntegrationTest.targetSkipped_skymeld_correctAnalysisEvents
fn target_skipped_skymeld_correct_analysis_events(keep_going: bool) {
    let mut t = Test::new();
    t.write_environment_rules(&[]);
    t.t.add_options(&[&format!("--keep_going={keep_going}")]);
    t.write_foo_build(&[
        "filegroup(",
        "    name = \"good_bar\",",
        "    srcs = [\"bar.sh\"],",
        "    compatible_with = [\"//buildenv:one\"],",
        ")",
        "",
        "filegroup(",
        "    name = \"bad_bar\",",
        "    srcs = [\"bar.sh\"],",
        "    compatible_with = [\"//buildenv:two\"],",
        ")",
    ]);
    t.t.write("foo/bar.sh", &[]);
    t.t.add_options(&["--target_environment=//buildenv:one"]);
    let result = t.build_target(&["//foo:good_bar", "//foo:bad_bar"]);
    if keep_going {
        assert_build_failed(&result);

        assert_eq!(t.top_level_entity_analysis_concluded_events(), 2);
        t.assert_single_analysis_phase_complete_event_with_labels(&[
            "//foo:good_bar",
            "//foo:bad_bar",
        ]);
    } else {
        assert_view_creation_failed(&result);
        assert_eq!(t.analysis_phase_complete_events(), 0);
    }
}

#[test]
fn target_skipped_skymeld_correct_analysis_events_keep_going_true() {
    target_skipped_skymeld_correct_analysis_events(true);
}

#[test]
fn target_skipped_skymeld_correct_analysis_events_keep_going_false() {
    target_skipped_skymeld_correct_analysis_events(false);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:738 SkymeldBuildIntegrationTest.targetWithNoConfiguration_success
#[test]
fn target_with_no_configuration_success() {
    let mut t = Test::new();
    t.t.write("foo/BUILD", &["exports_files(['bar.txt'])"]);
    t.t.write(
        "foo/bar.txt",
        &["This is just a test file to pretend to build."],
    );
    let result = t.build_target(&["//foo:bar.txt"]);

    assert_success(&result);
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:747 SkymeldBuildIntegrationTest.explain_ignoreSkymeldWithWarning
#[test]
fn explain_ignore_skymeld_with_warning() {
    let recorded_output = divert_info_log_to_out_err();
    let mut t = Test::new();
    t.t.add_options(&["--explain=/dev/null"]);
    t.t.write(
        "foo/BUILD",
        &["genrule(name = 'foo', outs = ['foo.out'], cmd = 'touch $@')"],
    );
    let build_result = t.build_target(&["//foo"]);

    assert_success(&build_result);

    assert!(
        recorded_output().contains(
            "--experimental_merged_skyframe_analysis_execution is incompatible with --explain \
             and will be ignored."
        ),
        "{}",
        recorded_output()
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:762 SkymeldBuildIntegrationTest.multiplePackagePath_ignoreSkymeldWithWarning
#[test]
fn multiple_package_path_ignore_skymeld_with_warning() {
    let recorded_output = divert_info_log_to_out_err();
    let mut t = Test::new();
    t.t.write(
        "foo/BUILD",
        &["genrule(name = 'foo', outs = ['foo.out'], cmd = 'touch $@')"],
    );
    t.t.write(
        "otherroot/bar/BUILD",
        &["genrule(name = 'bar', outs = ['bar.out'], cmd = 'touch $@')"],
    );
    t.t.add_options(&["--package_path=%workspace%:otherroot"]);

    let build_result = t.build_target(&["//foo", "//bar"]);

    assert_success(&build_result);

    // containsMatch("... is incompatible with multiple --package_path.*and its value will be
    // ignored.")
    let output = recorded_output();
    let start = output
        .find(
            "--experimental_merged_skyframe_analysis_execution is incompatible with multiple \
             --package_path",
        )
        .unwrap_or_else(|| panic!("{output}"));
    assert!(
        output[start..]
            .lines()
            .next()
            .unwrap()
            .contains("and its value will be ignored."),
        "{output}"
    );
}

// Regression test for b/245919888.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:780 SkymeldBuildIntegrationTest.outputFileRemoved_regeneratedWithIncrementalBuild
#[test]
fn output_file_removed_regenerated_with_incremental_build() {
    let mut t = Test::new();
    t.write_my_rule_bzl();
    t.write_foo_build(MY_RULE_FOO);
    t.t.write("foo/foo.in", &[]);

    let result = t.build_target(&["//foo:foo"]);

    assert_success(&result);
    let foo_out = t.assert_single_output_built("//foo:foo");

    std::fs::remove_file(&foo_out).unwrap();

    let incremental_build = t.build_target(&["//foo:foo"]);

    assert_success(&incremental_build);
    t.assert_single_output_built("//foo:foo");
}

// Regression test for b/245922900.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:809 SkymeldBuildIntegrationTest.executionFailure_discardAnalysisCache_doesNotCrash
#[test]
fn execution_failure_discard_analysis_cache_does_not_crash() {
    let mut t = Test::new();
    t.use_rules_cc();
    t.t.add_options(&[
        "--experimental_merged_skyframe_analysis_execution",
        "--discard_analysis_cache",
    ]);
    t.write_execution_failure_aspect_bzl();
    t.write_foo_build(CC_FOO_BAR);
    t.t.write("foo/foo.cc", &[]);
    t.t.write("foo/bar.cc", &[]);
    t.t.add_options(&[
        "--aspects=//foo:aspect.bzl%execution_err_aspect",
        "--output_groups=files",
    ]);

    // Verify that the build did not crash.
    let result = t.build_target(&["//foo:foo"]);
    assert_build_failed(&result);
    t.assert_contains_error(
        "Action foo/aspect_output failed: (Exit 1): bash failed: error executing Action command",
    );
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:838 SkymeldBuildIntegrationTest.targetCycle_doesNotCrash
#[test]
fn target_cycle_does_not_crash() {
    let mut t = Test::new();
    t.t.write(
        "a/BUILD",
        &[
            "alias(",
            "    name = \"a\",",
            "    actual = \":b\",",
            ")",
            "",
            "alias(",
            "    name = \"b\",",
            "    actual = \":c\",",
            ")",
            "",
            "alias(",
            "    name = \"c\",",
            "    actual = \":a\",",
            ")",
            "",
            "filegroup(",
            "    name = \"d\",",
            "    srcs = [\":c\"],",
            ")",
        ],
    );
    let result = t.build_target(&["//a:d"]);
    assert_view_creation_failed(&result);
    t.assert_contains_error("cycle in dependency graph");
}

// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:867 SkymeldBuildIntegrationTest.analysisOverlapPercentageSanityCheck_success
#[test]
fn analysis_overlap_percentage_sanity_check_success() {
    let mut t = Test::new();
    t.write_my_rule_bzl();
    t.write_foo_build(MY_RULE_BAR_AND_FOO);
    t.t.write("foo/foo.in", &[]);
    t.t.write("foo/bar.in", &[]);

    t.t.add_options(&["--experimental_skymeld_analysis_overlap_percentage=5"]);
    let result = t.build_target(&["//foo:foo", "//foo:bar"]);

    assert_success(&result);
    t.assert_single_output_built("//foo:foo");
    t.assert_single_output_built("//foo:bar");

    assert_contains_exactly(
        &t.t.get_labels_of_analyzed_targets(),
        &["//foo:foo", "//foo:bar"],
    );
    assert_contains_exactly(
        &t.t.get_labels_of_built_targets(),
        &["//foo:foo", "//foo:bar"],
    );

    assert_eq!(t.top_level_entity_analysis_concluded_events(), 2);
    t.assert_single_analysis_phase_complete_event_with_labels(&["//foo:foo", "//foo:bar"]);
}

// Regression test for b/277783687.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:903 SkymeldBuildIntegrationTest.targetAnalysisFailureNullBuild_correctErrorsPropagated
fn target_analysis_failure_null_build_correct_errors_propagated(keep_going: bool) {
    let mut t = Test::new();
    t.t.add_options(&[&format!("--keep_going={keep_going}")]);
    t.write_my_rule_bzl();
    t.write_foo_build(&[
        "load(\"//foo:my_rule.bzl\", \"my_rule\")",
        "",
        "my_rule(",
        "    name = \"analysis_failure\",",
        "    srcs = [\"foo.in\"],",
        "    deps = [\":missing\"],",
        ")",
    ]);
    t.t.write("foo/foo.in", &[]);

    let check = |t: &mut Test| {
        let result = t.build_target(&["//foo:analysis_failure"]);
        if keep_going {
            assert_build_failed(&result);
        } else {
            assert_view_creation_failed(&result);
        }
        t.assert_contains_error(
            "in deps attribute of my_rule rule //foo:analysis_failure: rule '//foo:missing' does \
             not exist",
        );
    };
    check(&mut t);

    // Null build (Java's event collector keeps the first build's events).
    check(&mut t);
}

#[test]
fn target_analysis_failure_null_build_correct_errors_propagated_keep_going_true() {
    target_analysis_failure_null_build_correct_errors_propagated(true);
}

#[test]
fn target_analysis_failure_null_build_correct_errors_propagated_keep_going_false() {
    target_analysis_failure_null_build_correct_errors_propagated(false);
}

// Regression test for b/300391729.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:944 SkymeldBuildIntegrationTest.executionFailure_keepGoing_doesNotSpamWarnings
#[test]
fn execution_failure_keep_going_does_not_spam_warnings() {
    let mut t = Test::new();
    t.use_rules_cc();
    t.t.add_options(&["--keep_going"]);
    t.write_execution_failure_aspect_bzl();
    t.write_foo_build(CC_FOO_BAR);
    t.t.write("foo/foo.cc", &[]);
    t.t.write("foo/bar.cc", &[]);
    t.t.add_options(&[
        "--aspects=//foo:aspect.bzl%execution_err_aspect",
        "--output_groups=files",
    ]);

    let result = t.build_target(&["//foo/..."]);
    assert_build_failed(&result);
    // No warnings.
    t.assert_no_warnings();
}

// Regression test for b/301289073.
// Java: src/test/java/com/google/devtools/build/lib/buildtool/SkymeldBuildIntegrationTest.java:973 SkymeldBuildIntegrationTest.conflictCheck_doesNotTimeout
#[test]
fn conflict_check_does_not_timeout() {
    let mut t = Test::new();
    t.t.add_options(&["--keep_going"]);
    t.write_foo_build(&[
        "BASE_SIZE = 500",
        "",
        "TOP_SIZE = 100",
        "",
        "genrule(",
        "    name = \"base_0\",",
        "    outs = [\"base_0.txt\"],",
        "    cmd = \"touch $@\",",
        ")",
        "",
        "[genrule(",
        "    name = \"base_%s\" % x,",
        "    srcs = [\"base_%s.txt\" % (x - 1)],",
        "    outs = [\"base_%s.txt\" % x],",
        "    cmd = \"touch $@\",",
        ") for x in range(1, BASE_SIZE)]",
        "",
        "[genrule(",
        "    name = \"level_%s\" % y,",
        "    srcs = [\"base_%s.txt\" % (",
        "        x,",
        "    ) for x in range(0, BASE_SIZE)],",
        "    outs = [\"level_%s.txt\" % y],",
        "    cmd = \"touch $@\",",
        ") for y in range(0, TOP_SIZE)]",
        "",
        "genrule(",
        "    name = \"conflict\",",
        "    outs = [\"conflict\"],",
        "    cmd = \"touch $@\",",
        ")",
    ]);
    t.t.write(
        "foo/conflict/BUILD",
        &[
            "genrule(",
            "    name = \"conflict\",",
            "    outs = [\"conflict\"],",
            "    cmd = \"touch $@\",",
            ")",
        ],
    );

    // Building a set of targets with recursive dependencies that would trivially finish in time
    // with memoization and time out without.
    let result = t.build_target(&["//foo/..."]);
    assert_build_failed(&result);
    t.assert_contains_error("is a prefix of the other");
}
