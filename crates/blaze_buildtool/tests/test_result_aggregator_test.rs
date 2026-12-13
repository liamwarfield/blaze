//! Port of `src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java`.
//!
//! Java feeds `TestResult`s built around a Mockito-mocked `TestRunnerAction` whose only stubbed
//! answers are `getTestOutputsMapping` (empty) and `getShardNum`. The double here is a real
//! [`TestRunnerAction`] with that shard number and fixed other fields; the aggregator reads
//! nothing else of it on these paths (the shard number, and the action itself for the attempts a
//! cached result posts). The mocked `TestParams` are [`StubTarget`]'s.

mod common;

use std::sync::Arc;

use blaze_actions::actions::command_line;
use blaze_actions::{
    ActionEnvironment, ActionLookupKeyRef, ActionOwner, Artifact, ArtifactOwner, ArtifactRoot,
    RootType, SpecialArtifactType,
};
use blaze_buildtool::runtime::test_command_support::UtilDetailedExitCodes;
use blaze_buildtool::runtime::test_result_aggregator::{AggregationPolicy, TestResultAggregator};
use blaze_cmdline::Label;
use blaze_collect::{NestedSetBuilder, Order};
use blaze_events::location::Location;
use blaze_events::{EventBus, Postable};
use blaze_exec::actions::ActionInputRef;
use blaze_exec::analysis::test::test_result::TestResult;
use blaze_exec::analysis::test::test_runner_action::{
    TestRunnerAction, TestRunnerActionConfiguration,
};
use blaze_exec::analysis::test::test_target_execution_settings::TestTargetExecutionSettings;
use blaze_exec::analysis::test::test_target_properties::TestTargetProperties;
use blaze_optdefs::common::test_size::TestSize;
use blaze_optdefs::common::test_timeout::{TestTimeout, TestTimeoutConverter};
use blaze_optdefs::fragment::test_configuration::TestConfigurationTestOptionsCancelConcurrentTests as CancelConcurrentTests;
use blaze_options::TriState;
use blaze_protos::blaze::{BlazeTestStatus, TestResultData};
use blaze_vfs::{DigestHashFunction, FileSystemExt, Path, PathFragment, UnixFileSystem};
use common::{StubKey, StubTarget, configuration};
use indexmap::{IndexMap, IndexSet};

/// Guava's `new EventBus()` with no subscriber: posted events go nowhere.
struct NoSubscriberBus;

impl EventBus for NoSubscriberBus {
    fn post(&self, _event: Arc<dyn Postable>) {}
}

/// The mocked `TestParams` (`configureMockParams`: `runsDetectsFlakes()` false, `getTimeout()`
/// LONG, `getShards()` 1; each test may change them).
struct Params {
    runs_detects_flakes: bool,
    shards: i32,
}

impl Default for Params {
    fn default() -> Params {
        Params {
            runs_detects_flakes: false,
            shards: 1,
        }
    }
}

fn exec_root() -> Path {
    UnixFileSystem::create(DigestHashFunction::Sha256).get_path("/output_base/execroot")
}

fn key() -> ActionLookupKeyRef {
    ActionLookupKeyRef::new(StubKey {
        label: Label::parse_canonical("//pkg:test").unwrap(),
        checksum: "abcdef".to_string(),
    })
}

/// `ActionsTestUtil.createArtifact(root, path)` under `/output_base/execroot`.
fn derived(path: &str) -> Artifact {
    Artifact::create_derived_artifact(
        ArtifactRoot::as_derived_root(&exec_root(), RootType::OUTPUT, &["bazel-out"]),
        PathFragment::create(&format!("bazel-out/{path}")),
        key(),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java:240 TestResultAggregatorTest.createAggregatorWithTestRuns
fn create_aggregator_with_test_runs(params: &Params, test_runs: i32) -> TestResultAggregator {
    let target = Arc::new(StubTarget {
        label: Label::parse_canonical("//pkg:test").unwrap(),
        checksum: "abcdef".to_string(),
        shards: params.shards,
        runs: test_runs,
        runs_detects_flakes: params.runs_detects_flakes,
        timeout: TestTimeout::LONG,
        test_status_artifacts: (0..test_runs)
            .map(|i| derived(&format!("status.{i}")))
            .collect(),
    });
    TestResultAggregator::new(
        target,
        configuration(),
        AggregationPolicy::new(
            Arc::new(NoSubscriberBus),
            /* test_check_up_to_date= */ false,
            /* test_verbose_timeout_warnings= */ false,
            Arc::new(UtilDetailedExitCodes),
        ),
        /* skipped_this_test= */ false,
    )
}

/// The `TestRunnerAction` double: `getShardNum()` is `shard_num`.
fn test_action(shard_num: i32) -> Arc<TestRunnerAction> {
    let label = Label::parse_canonical("//pkg:test").unwrap();
    let owner = ActionOwner::create_dummy(
        Some(label),
        Location::from_file("pkg/BUILD"),
        "foo_test rule",
        "k8-fastbuild",
        "abcdef",
        None,
        false,
        None,
        Vec::new(),
        IndexMap::new(),
    );
    let tool = |p: &str| {
        Artifact::new_source_artifact(
            ArtifactRoot::as_source_root(blaze_vfs::Root::from_path(exec_root())),
            PathFragment::create(&format!("tools/test/{p}")),
            ArtifactOwner::NullOwner,
        )
    };
    let test_setup = tool("test-setup.sh");
    let xml_generator = tool("generate-xml.sh");
    let runfiles_tree = Artifact::create_special_artifact(
        ArtifactRoot::as_derived_root(&exec_root(), RootType::OUTPUT, &["bazel-out"]),
        PathFragment::create("bazel-out/pkg/test.runfiles"),
        key(),
        SpecialArtifactType::RUNFILES,
    );
    let undeclared = Artifact::create_special_artifact(
        ArtifactRoot::as_derived_root(&exec_root(), RootType::OUTPUT, &["bazel-out"]),
        PathFragment::create("bazel-out/testlogs/pkg/test/test.outputs"),
        key(),
        SpecialArtifactType::TREE,
    );
    // A real action checks `shardNum < totalShards` (TestRunnerAction.java:263), which the mock
    // never does: the double declares one more shard than the shard it stands for.
    let total_shards = if shard_num == 0 { 0 } else { shard_num + 1 };
    let settings = TestTargetExecutionSettings::new(
        command_line::empty(),
        None,
        total_shards,
        1,
        None,
        None,
        derived("pkg/test"),
        true,
        None,
        None,
        None,
        false,
        // Java's test mocks the settings; the aggregator never reads getExecutionOs.
        blaze_shell::util::os::OS::Linux,
    );
    let properties = TestTargetProperties::new(
        TestSize::MEDIUM,
        TestTimeout::LONG,
        Vec::new(),
        false,
        false,
        "foo".to_string(),
        TestTargetProperties::compute_execution_info(
            &IndexMap::new(),
            false,
            false,
            false,
            false,
            None,
        ),
        Some(IndexMap::new()),
    );
    let configuration = Arc::new(TestRunnerActionConfiguration {
        checksum: "abcdef".to_string(),
        action_environment: Arc::new(ActionEnvironment::create(IndexMap::new(), IndexSet::new())),
        test_action_environment: Arc::new(ActionEnvironment::Empty),
        code_coverage_enabled: false,
        runfiles_enabled: true,
        test_timeout: TestTimeoutConverter.convert_map("-1").unwrap().0,
        cache_test_results: TriState::AUTO,
        zip_undeclared_test_outputs: false,
        test_runner_fail_fast: false,
        check_sharding_support: true,
        allow_local_tests: true,
    });
    let testlog = |p: &str| derived(&format!("testlogs/pkg/test/shard_{shard_num}/{p}"));
    TestRunnerAction::new(
        owner,
        NestedSetBuilder::create(
            Order::STABLE_ORDER,
            [
                runfiles_tree.clone(),
                test_setup.clone(),
                xml_generator.clone(),
            ],
        ),
        runfiles_tree,
        test_setup,
        xml_generator,
        None,
        testlog("test.log"),
        ActionInputRef::new(testlog("test.xml")),
        testlog("test.cache_status"),
        None,
        None,
        undeclared,
        properties,
        IndexMap::new(),
        Arc::new(ActionEnvironment::Empty),
        settings,
        shard_num,
        0,
        configuration,
        "_main".to_string(),
        Some(PathFragment::create("/bin/bash")),
        CancelConcurrentTests::NEVER,
        false,
        NestedSetBuilder::empty_set(Order::STABLE_ORDER),
        None,
    )
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java:267 TestResultAggregatorTest.testResult
fn test_result(data: TestResultData, locally_cached: bool) -> TestResult {
    TestResult::new(
        test_action(0),
        data,
        Vec::new(),
        locally_cached,
        None,
        /* system_failure= */ None,
    )
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java:279 TestResultAggregatorTest.shardedTestResult
fn sharded_test_result(data: TestResultData, shard_num: i32) -> TestResult {
    TestResult::new(
        test_action(shard_num),
        data,
        Vec::new(),
        /* cached= */ false,
        None,
        /* system_failure= */ None,
    )
}

fn remotely_cached(remotely_cached: bool) -> TestResultData {
    TestResultData {
        remotely_cached: Some(remotely_cached),
        ..Default::default()
    }
}

fn with_status(status: BlazeTestStatus) -> TestResultData {
    let mut data = TestResultData::default();
    data.set_status(status);
    data
}

fn with_test_times(times: &[i64]) -> TestResultData {
    TestResultData {
        test_times: times.to_vec(),
        ..Default::default()
    }
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java:62 TestResultAggregatorTest.nonCachedResult_setsActionRanTrue
#[test]
fn non_cached_result_sets_action_ran_true() {
    let under_test = create_aggregator_with_test_runs(&Params::default(), 1);

    under_test.test_event(&test_result(
        remotely_cached(false),
        /* locally_cached= */ false,
    ));

    assert!(under_test.aggregate_and_report_summary(false).action_ran());
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java:72 TestResultAggregatorTest.locallyCachedTest_setsActionRanFalse
#[test]
fn locally_cached_test_sets_action_ran_false() {
    let under_test = create_aggregator_with_test_runs(&Params::default(), 1);

    under_test.test_event(&test_result(
        remotely_cached(false),
        /* locally_cached= */ true,
    ));

    assert!(!under_test.aggregate_and_report_summary(false).action_ran());
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java:82 TestResultAggregatorTest.remotelyCachedTest_setsActionRanFalse
#[test]
fn remotely_cached_test_sets_action_ran_false() {
    let under_test = create_aggregator_with_test_runs(&Params::default(), 1);

    under_test.test_event(&test_result(
        remotely_cached(true),
        /* locally_cached= */ false,
    ));

    assert!(!under_test.aggregate_and_report_summary(false).action_ran());
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java:92 TestResultAggregatorTest.newCachedResult_keepsActionRanTrueWhenAlreadyTrue
#[test]
fn new_cached_result_keeps_action_ran_true_when_already_true() {
    let under_test = create_aggregator_with_test_runs(&Params::default(), 2);

    under_test.test_event(&test_result(
        remotely_cached(false),
        /* locally_cached= */ false,
    ));
    under_test.test_event(&test_result(
        remotely_cached(true),
        /* locally_cached= */ true,
    ));

    assert!(under_test.aggregate_and_report_summary(false).action_ran());
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java:104 TestResultAggregatorTest.timingAggregation
#[test]
fn timing_aggregation() {
    let under_test = create_aggregator_with_test_runs(&Params::default(), 2);

    under_test.test_event(&test_result(
        TestResultData {
            start_time_millis_epoch: Some(7),
            run_duration_millis: Some(10),
            ..Default::default()
        },
        /* locally_cached= */ true,
    ));
    under_test.test_event(&test_result(
        TestResultData {
            start_time_millis_epoch: Some(12),
            run_duration_millis: Some(1),
            ..Default::default()
        },
        /* locally_cached= */ true,
    ));

    let summary = under_test.aggregate_and_report_summary(false);
    assert_eq!(summary.get_first_start_time_millis(), 7);
    assert_eq!(summary.get_last_stop_time_millis(), 17);
    assert_eq!(summary.get_total_run_duration_millis(), 11);
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java:123 TestResultAggregatorTest.attemptCount_aggregatesSingleShardSingleAttempt
#[test]
fn attempt_count_aggregates_single_shard_single_attempt() {
    let params = Params {
        runs_detects_flakes: true,
        ..Default::default()
    };
    let under_test = create_aggregator_with_test_runs(&params, 1);

    under_test.test_event(&sharded_test_result(
        with_test_times(&[1, 2]),
        /* shard_num= */ 0,
    ));

    assert_eq!(
        under_test
            .aggregate_and_report_summary(false)
            .get_num_attempts(),
        2
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java:136 TestResultAggregatorTest.attemptCount_aggregatesSingleShardMultipleAttempts
#[test]
fn attempt_count_aggregates_single_shard_multiple_attempts() {
    let params = Params {
        runs_detects_flakes: true,
        ..Default::default()
    };
    let under_test = create_aggregator_with_test_runs(&params, 2);

    under_test.test_event(&sharded_test_result(
        with_test_times(&[1, 2]),
        /* shard_num= */ 0,
    ));
    under_test.test_event(&sharded_test_result(
        with_test_times(&[3, 4]),
        /* shard_num= */ 0,
    ));

    assert_eq!(
        under_test
            .aggregate_and_report_summary(false)
            .get_num_attempts(),
        4
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java:153 TestResultAggregatorTest.attemptCount_aggregatesMultipleShardsMultipleAttempts
#[test]
fn attempt_count_aggregates_multiple_shards_multiple_attempts() {
    let params = Params {
        runs_detects_flakes: true,
        shards: 2,
    };
    let under_test = create_aggregator_with_test_runs(&params, 3);

    under_test.test_event(&sharded_test_result(
        with_test_times(&[1, 2, 3]),
        /* shard_num= */ 0,
    ));
    under_test.test_event(&sharded_test_result(
        with_test_times(&[3, 4]),
        /* shard_num= */ 1,
    ));
    under_test.test_event(&sharded_test_result(
        with_test_times(&[3, 4]),
        /* shard_num= */ 1,
    ));

    assert_eq!(
        under_test
            .aggregate_and_report_summary(false)
            .get_num_attempts(),
        4
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java:175 TestResultAggregatorTest.attemptCount_aggregatesMultipleShardsSingleShardHasMostAttempts
#[test]
fn attempt_count_aggregates_multiple_shards_single_shard_has_most_attempts() {
    let params = Params {
        runs_detects_flakes: true,
        shards: 2,
    };
    let under_test = create_aggregator_with_test_runs(&params, 3);

    under_test.test_event(&sharded_test_result(
        with_test_times(&[1, 2, 3, 4, 5]),
        /* shard_num= */ 0,
    ));
    under_test.test_event(&sharded_test_result(
        with_test_times(&[3, 4]),
        /* shard_num= */ 1,
    ));
    under_test.test_event(&sharded_test_result(
        with_test_times(&[3, 4]),
        /* shard_num= */ 1,
    ));

    assert_eq!(
        under_test
            .aggregate_and_report_summary(false)
            .get_num_attempts(),
        5
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java:197 TestResultAggregatorTest.cancelConcurrentTests_cancellationAfterPassIgnored
#[test]
fn cancel_concurrent_tests_cancellation_after_pass_ignored() {
    let params = Params {
        runs_detects_flakes: true,
        ..Default::default()
    };
    let under_test = create_aggregator_with_test_runs(&params, 2);

    under_test.test_event(&test_result(
        with_status(BlazeTestStatus::Passed),
        /* locally_cached= */ true,
    ));
    under_test.test_event(&test_result(
        with_status(BlazeTestStatus::Incomplete),
        /* locally_cached= */ true,
    ));

    assert_eq!(
        under_test.aggregate_and_report_summary(false).get_status(),
        BlazeTestStatus::Passed
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java:215 TestResultAggregatorTest.notAllTestRunsReported_skipTargetsOnFailure_noStatus
#[test]
fn not_all_test_runs_reported_skip_targets_on_failure_no_status() {
    let under_test = create_aggregator_with_test_runs(&Params::default(), 2);

    under_test.test_event(&test_result(
        with_status(BlazeTestStatus::Passed),
        /* locally_cached= */ false,
    ));

    assert_eq!(
        under_test
            .aggregate_and_report_summary(/* skip_targets_on_failure= */ true)
            .get_status(),
        BlazeTestStatus::NoStatus
    );
}

// Java: src/test/java/com/google/devtools/build/lib/runtime/TestResultAggregatorTest.java:228 TestResultAggregatorTest.notAllTestRunsReported_noSkipTargetsOnFailure_incomplete
#[test]
fn not_all_test_runs_reported_no_skip_targets_on_failure_incomplete() {
    let under_test = create_aggregator_with_test_runs(&Params::default(), 2);

    under_test.test_event(&test_result(
        with_status(BlazeTestStatus::Passed),
        /* locally_cached= */ false,
    ));

    assert_eq!(
        under_test
            .aggregate_and_report_summary(/* skip_targets_on_failure= */ false)
            .get_status(),
        BlazeTestStatus::Incomplete
    );
}
