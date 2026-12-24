//! Port of `src/test/java/com/google/devtools/build/lib/analysis/AnalysisFailureReportingTest.java`
//! (an `AnalysisTestCase`): the root causes of the `AnalysisFailureEvent`s the analysis posts.
//!
//! PORT: Java registers `AnalysisFailureEventCollector` on the event bus; the harness's event bus
//! records every posted event, and [`collect`] builds the collector's `HashMultimap` from the
//! recorded `AnalysisFailureEvent`s afterwards. A Java `Cause` compares by class, label,
//! configuration id and `DetailedExitCode` (`AnalysisFailedCause.equals`, `LabelCause.equals`);
//! [`CollectedCause`] keeps those parts.

use blaze_cmdline::Label;
use blaze_packages::exceptions::PackageLoadingCode;
use blaze_protos::failure_details::{self, FailureDetail, failure_detail::Category};
use blaze_sky_analysis::producers::errors::{Cause, configuration_id};
use blaze_util::DetailedExitCode;
use blaze_vfs::PathFragment;

use crate::analysis_failure_event::{AnalysisFailureEvent, AnalysisRootCause};
use crate::build_view::TopLevelConfigurationEvent;
use crate::testing::build_view_test_case::{UpdateError, parse_label};
use crate::testing::{AnalysisTestCase, BuildViewTestCase, Flag, has_error};

/// A root cause as Java's `Cause.equals` sees it.
#[derive(Clone, Debug, PartialEq)]
enum CollectedCause {
    /// `AnalysisFailedCause(label, configurationId, detailedExitCode)`.
    AnalysisFailed {
        label: Label,
        configuration: String,
        detailed_exit_code: DetailedExitCode,
    },
    /// `LoadingFailedCause(label, detailedExitCode)`.
    LoadingFailed {
        label: Label,
        detailed_exit_code: DetailedExitCode,
    },
    /// `LabelCause(label, detailedExitCode)`.
    Label {
        label: Label,
        detailed_exit_code: DetailedExitCode,
    },
}

impl CollectedCause {
    fn of(cause: &AnalysisRootCause) -> CollectedCause {
        match cause {
            AnalysisRootCause::Cause(Cause::AnalysisFailed {
                label,
                configuration,
                detailed_exit_code,
            }) => CollectedCause::AnalysisFailed {
                label: label.clone(),
                configuration: configuration.clone(),
                detailed_exit_code: detailed_exit_code.to_util(),
            },
            AnalysisRootCause::Cause(Cause::LoadingFailed {
                label,
                detailed_exit_code,
            }) => CollectedCause::LoadingFailed {
                label: label.clone(),
                detailed_exit_code: detailed_exit_code.to_util(),
            },
            AnalysisRootCause::Cause(Cause::Label {
                label,
                detailed_exit_code,
            }) => CollectedCause::Label {
                label: label.clone(),
                detailed_exit_code: detailed_exit_code.to_util(),
            },
            AnalysisRootCause::AnalysisFailed {
                label,
                configuration,
                failure_detail,
            } => CollectedCause::AnalysisFailed {
                label: label.clone(),
                configuration: configuration.clone(),
                detailed_exit_code: DetailedExitCode::of(failure_detail.clone()),
            },
            AnalysisRootCause::Label {
                label,
                failure_detail,
            } => CollectedCause::Label {
                label: label.clone(),
                detailed_exit_code: DetailedExitCode::of(failure_detail.clone()),
            },
        }
    }

    fn get_label(&self) -> &Label {
        match self {
            CollectedCause::AnalysisFailed { label, .. }
            | CollectedCause::LoadingFailed { label, .. }
            | CollectedCause::Label { label, .. } => label,
        }
    }

    /// `LabelCause.getMessage`: the failure detail's message.
    fn get_message(&self) -> &str {
        let detailed_exit_code = match self {
            CollectedCause::AnalysisFailed {
                detailed_exit_code, ..
            }
            | CollectedCause::LoadingFailed {
                detailed_exit_code, ..
            }
            | CollectedCause::Label {
                detailed_exit_code, ..
            } => detailed_exit_code,
        };
        &detailed_exit_code
            .get_failure_detail()
            .expect("a cause's DetailedExitCode has a FailureDetail")
            .message
    }
}

/// `AnalysisFailureEventCollector.events`: failed target label → root causes, a `HashMultimap`
/// (an equal label and cause pair is kept once). The order of the keys is the order of first
/// posting; the tests compare sets.
// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisFailureReportingTest.java:306 AnalysisFailureReportingTest.AnalysisFailureEventCollector
struct Collector {
    events: Vec<(Label, Vec<CollectedCause>)>,
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisFailureReportingTest.java:310 AnalysisFailureReportingTest.AnalysisFailureEventCollector.failureEvent
fn collect(t: &AnalysisTestCase) -> Collector {
    let mut events: Vec<(Label, Vec<CollectedCause>)> = Vec::new();
    for event in t.event_bus.get::<AnalysisFailureEvent>() {
        let label = event.get_failed_target().get_label().clone();
        let index = match events.iter().position(|(key, _)| *key == label) {
            Some(index) => index,
            None => {
                events.push((label, Vec::new()));
                events.len() - 1
            }
        };
        for cause in event.get_root_causes() {
            let cause = CollectedCause::of(cause);
            if !events[index].1.contains(&cause) {
                events[index].1.push(cause);
            }
        }
    }
    Collector { events }
}

impl Collector {
    /// `events.keySet()`.
    fn key_set(&self) -> Vec<&Label> {
        self.events.iter().map(|(label, _)| label).collect()
    }

    /// `events.get(label)`: empty for a label without causes.
    fn get(&self, label: &Label) -> &[CollectedCause] {
        self.events
            .iter()
            .find(|(key, _)| key == label)
            .map(|(_, causes)| causes.as_slice())
            .unwrap_or(&[])
    }

    /// The configuration id of the only cause (Java reads it from the cause's event id,
    /// `configuredLabel.configuration`).
    // Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisFailureReportingTest.java:315 AnalysisFailureReportingTest.AnalysisFailureEventCollector.getOnlyConfigurationId
    fn get_only_configuration_id(&self) -> String {
        let entries: Vec<&CollectedCause> = self
            .events
            .iter()
            .flat_map(|(_, causes)| causes.iter())
            .collect();
        assert_eq!(entries.len(), 1, "getOnlyElement: {entries:?}");
        match entries[0] {
            CollectedCause::AnalysisFailed { configuration, .. } => configuration.clone(),
            other => panic!("the only cause has no configured label id: {other:?}"),
        }
    }
}

/// `assertThat(causes).containsExactly(expected)` for one expected cause.
fn assert_contains_exactly(causes: &[CollectedCause], expected: CollectedCause) {
    assert_eq!(causes, &[expected]);
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisFailureReportingTest.java:57 AnalysisFailureReportingTest.setup
fn new_test() -> AnalysisTestCase {
    let t = BuildViewTestCase::analysis_test_case();
    // We only test failure cases in this class.
    t.remove_fail_fast_handler();
    t
}

/// `update(eventBus, defaultFlags().with(Flag.KEEP_GOING), label)`; asserts
/// `result.hasError()`.
fn update_keep_going_with_error(t: &mut AnalysisTestCase, label: &str) {
    let flags = t.default_flags().with(Flag::KeepGoing);
    let result = t.update_with(&flags, &[], &[label]).unwrap();
    assert!(has_error(result));
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisFailureReportingTest.java:64 AnalysisFailureReportingTest.testMissingRequiredAttribute
#[test]
fn test_missing_required_attribute() {
    let mut t = new_test();
    t.scratch.file(
        "foo/BUILD",
        &[r#"genrule(
    name = "foo",  # missing "out" attribute
    cmd = "",
)
"#],
    );
    update_keep_going_with_error(&mut t, "//foo");
    let top_level = parse_label("//foo");

    let collector = collect(&t);
    assert_eq!(collector.key_set(), vec![&top_level]);

    let top_level_causes = collector.get(&top_level);
    assert_eq!(top_level_causes.len(), 1, "{top_level_causes:?}");

    let cause = &top_level_causes[0];
    assert!(
        matches!(cause, CollectedCause::LoadingFailed { .. }),
        "{cause:?}"
    );
    assert_eq!(cause.get_label(), &top_level);
    assert_eq!(
        cause.get_message(),
        "Target '//foo:foo' contains an error and its package is in error: //foo:foo: missing \
         value for mandatory attribute 'outs' in 'genrule' rule"
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisFailureReportingTest.java:92 AnalysisFailureReportingTest.testMissingDependency
#[test]
fn test_missing_dependency() {
    let mut t = new_test();
    t.scratch.file(
        "foo/BUILD",
        &[r#"genrule(
    name = "foo",
    outs = ["foo.txt"],
    cmd = "command",
    tools = ["//bar"],
)
"#],
    );
    update_keep_going_with_error(&mut t, "//foo");
    let top_level = parse_label("//foo");
    let cause_label = parse_label("//bar");
    let collector = collect(&t);
    assert_eq!(collector.key_set(), vec![&top_level]);
    assert_contains_exactly(
        collector.get(&top_level),
        CollectedCause::AnalysisFailed {
            label: cause_label,
            configuration: collector.get_only_configuration_id(),
            detailed_exit_code: create_package_loading_detailed_exit_code(
                "BUILD file not found in any of the following directories. Add a BUILD file to \
                 a directory to mark it as a package.\n - bar",
                PackageLoadingCode::BuildFileMissing,
            ),
        },
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisFailureReportingTest.java:122 AnalysisFailureReportingTest.testExpanderFailure
#[test]
fn test_expander_failure() {
    let mut t = new_test();
    t.scratch.file(
        "test/BUILD",
        &[r#"genrule(
    name = "bad",
    outs = ["bad.out"],
    cmd = "cp $< $@",  # Error to use $< with no srcs
)
"#],
    );
    update_keep_going_with_error(&mut t, "//test:bad");
    let top_level = parse_label("//test:bad");
    let collector = collect(&t);
    assert_eq!(collector.key_set(), vec![&top_level]);
    assert_contains_exactly(
        collector.get(&top_level),
        CollectedCause::AnalysisFailed {
            label: top_level.clone(),
            configuration: collector.get_only_configuration_id(),
            detailed_exit_code: create_analysis_detailed_exit_code(
                "in cmd attribute of genrule rule //test:bad: variable '$<' : no input file",
            ),
        },
    );
}

/// This error gets reported twice - once when we try to analyze the //cycles1 target, and the
/// other time when we analyze the //c target (which depends on //cycles1). This test checks that
/// both use the same error message.
// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisFailureReportingTest.java:152 AnalysisFailureReportingTest.testSymlinkCycleReportedExactlyOnce
#[test]
fn test_symlink_cycle_reported_exactly_once() {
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
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'c', deps = ['//cycles1'])",
        ],
    );
    let cycles1_build_file_path = t.scratch.file(
        "cycles1/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'cycles1', srcs = glob(['*.sh']))",
        ],
    );
    cycles1_build_file_path
        .get_parent_directory()
        .unwrap()
        .get_relative_str("cycles1.sh")
        .create_symbolic_link_to_fragment(&PathFragment::create("cycles1.sh"))
        .unwrap();

    update_keep_going_with_error(&mut t, "//gp");

    let top_level = parse_label("//gp");
    // Java's root directory is `/workspace`; `ws` puts the harness's root in its place.
    let message =
        t.ws("Symlink issue while evaluating globs: Symlink cycle: /workspace/cycles1/cycles1.sh");
    let code = PackageLoadingCode::EvalGlobsSymlinkError;
    let collector = collect(&t);
    assert_contains_exactly(
        collector.get(&top_level),
        CollectedCause::AnalysisFailed {
            label: parse_label("//cycles1"),
            configuration: collector.get_only_configuration_id(),
            detailed_exit_code: create_package_loading_detailed_exit_code(&message, code),
        },
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisFailureReportingTest.java:191 AnalysisFailureReportingTest.testVisibilityError
#[test]
fn test_visibility_error() {
    let mut t = new_test();
    t.scratch.file(
        "foo/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'foo', deps = ['//bar'])",
        ],
    );
    t.scratch.file(
        "bar/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'bar', visibility = ['//visibility:private'])",
        ],
    );

    update_keep_going_with_error(&mut t, "//foo");

    let top_level = parse_label("//foo");
    let collector = collect(&t);
    assert_contains_exactly(
        collector.get(&top_level),
        CollectedCause::AnalysisFailed {
            label: parse_label("//foo"),
            configuration: collector.get_only_configuration_id(),
            detailed_exit_code: create_analysis_detailed_exit_code(&format!(
                "in foo_library rule //foo:foo: {}",
                create_visibility_error_message("target '//bar:bar'", "target '//foo:foo'")
            )),
        },
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisFailureReportingTest.java:217 AnalysisFailureReportingTest.testFileVisibilityError
#[test]
fn test_file_visibility_error() {
    let mut t = new_test();
    t.scratch.file(
        "foo/BUILD",
        &["filegroup(name = 'foo', srcs = ['//bar:bar.sh'])"],
    );
    t.scratch.file(
        "bar/BUILD",
        &["exports_files(['bar.sh'], visibility = ['//visibility:private'])"],
    );
    t.scratch.file("bar/bar.sh", &[]);

    update_keep_going_with_error(&mut t, "//foo");

    let top_level = parse_label("//foo");
    let collector = collect(&t);
    assert_contains_exactly(
        collector.get(&top_level),
        CollectedCause::AnalysisFailed {
            label: parse_label("//foo"),
            configuration: collector.get_only_configuration_id(),
            detailed_exit_code: DetailedExitCode::of(FailureDetail {
                message: format!(
                    "in filegroup rule //foo:foo: {}. To set the visibility of that source file \
                     target, use the exports_files() function",
                    create_visibility_error_message("target '//bar:bar.sh'", "target '//foo:foo'")
                ),
                category: Some(Category::Analysis(failure_details::Analysis {
                    code: failure_details::analysis::Code::ConfiguredValueCreationFailed as i32,
                })),
            }),
        },
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisFailureReportingTest.java:247 AnalysisFailureReportingTest.testVisibilityErrorNoKeepGoing
#[test]
fn test_visibility_error_no_keep_going() {
    let mut t = new_test();
    t.scratch.file(
        "foo/BUILD",
        &[
            "load('//test_defs:foo_test.bzl', 'foo_test')",
            "foo_test(name = 'foo', srcs = ['test.sh'], deps = ['//bar'])",
        ],
    );
    t.scratch.file(
        "bar/BUILD",
        &[
            "load('//test_defs:foo_library.bzl', 'foo_library')",
            "foo_library(name = 'bar', visibility = ['//visibility:private'])",
        ],
    );

    // Java ignores a ViewCreationFailedException here; we check for the correct event bus event
    // below.
    let flags = t.default_flags();
    match t.update_with(&flags, &[], &["//foo"]) {
        Ok(_) | Err(UpdateError::ViewCreationFailed { .. }) => {}
        Err(e) => panic!("not a ViewCreationFailedException: {e:?}"),
    }

    let top_level = parse_label("//foo");
    // `skyframeExecutor.getSkyframeBuildView().getBuildConfiguration()`: the top-level
    // configuration `BuildView.update` hands to `SkyframeBuildView.setConfiguration`
    // (BuildView.java:347), which it also posts as the `TopLevelConfigurationEvent`
    // (BuildView.java:350).
    let top_level_configs = t.event_bus.get::<TopLevelConfigurationEvent>();
    assert_eq!(top_level_configs.len(), 1);
    let expected_config = configuration_id(Some(&top_level_configs[0].configuration))
        .expect("configurationIdMessage of a configuration");
    let message = format!(
        "in foo_test rule //foo:foo: {}",
        create_visibility_error_message("target '//bar:bar'", "target '//foo:foo'")
    );
    let collector = collect(&t);
    assert_contains_exactly(
        collector.get(&top_level),
        CollectedCause::AnalysisFailed {
            label: parse_label("//foo"),
            configuration: expected_config,
            detailed_exit_code: create_analysis_detailed_exit_code(&message),
        },
    );
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisFailureReportingTest.java:277 AnalysisFailureReportingTest.createPackageLoadingDetailedExitCode
fn create_package_loading_detailed_exit_code(
    message: &str,
    code: PackageLoadingCode,
) -> DetailedExitCode {
    DetailedExitCode::of(FailureDetail {
        message: message.to_owned(),
        category: Some(Category::PackageLoading(failure_details::PackageLoading {
            code: code as i32,
        })),
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisFailureReportingTest.java:285 AnalysisFailureReportingTest.createAnalysisDetailedExitCode
fn create_analysis_detailed_exit_code(message: &str) -> DetailedExitCode {
    DetailedExitCode::of(FailureDetail {
        message: message.to_owned(),
        category: Some(Category::Analysis(failure_details::Analysis {
            code: failure_details::analysis::Code::ConfiguredValueCreationFailed as i32,
        })),
    })
}

// Java: src/test/java/com/google/devtools/build/lib/analysis/AnalysisFailureReportingTest.java:327 AnalysisFailureReportingTest.createVisibilityErrorMessage
fn create_visibility_error_message(from: &str, to: &str) -> String {
    format!(
        "Visibility error:\n{from} is not visible from\n{to}\nRecommendation: modify the \
         visibility declaration if you think the dependency is legitimate. For more info see \
         https://bazel.build/concepts/visibility"
    )
}
