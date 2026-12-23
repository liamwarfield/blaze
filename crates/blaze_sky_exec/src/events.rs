//! Events the execution phase posts on the event bus.
//!
//! PORT: Java events hold the `Action` itself; posted values must own their data here, so each
//! event keeps the action as an `ActionRef` (shared) plus the fields consumers read.

// Events and small classes of the execution cluster with nothing to port at the pin:
// PORT: skipped, no class of Bazel 9.3.2 posts or subscribes to it: InjectedActionExecutionEvent.<init> InjectedActionExecutionEvent.getAction
// PORT: skipped, posted with no subscriber in Bazel: BaselineClDiffEvent.<init> BaselineClDiffEvent.getBaselineClDiff WorkspaceInfoFromDiff.getEvaluatingVersion WorkspaceInfoFromDiff.getSnapshot
// PORT: skipped, posted with no subscriber in Bazel (Google-internal consumers): SourceDirectoryEvent.<init> SourceDirectoryEvent.create ActionInputCollectedEvent.<init> ActionInputCollectedEvent.create
// PORT: skipped, no user at the pin: SingleSourcePackageRoots.<init> SingleSourcePackageRoots.getPackageRootsMap SingleSourcePackageRoots.getPackageRootLookup
// PORT: skipped, key interning: InternerWithPresenceCheck.intern InternerWithPresenceCheck.getCanonical
// PORT: skipped, no PRECOMPUTED function is registered: an unset precomputed value fails in the evaluator, as Java's compute throws IllegalStateException (blaze_skyframe precomputed): PrecomputedFunction.compute
// PORT: skipped, private constructors of static classes: ActionUtils.<init> ActionInputMapHelper.<init> PathMapperConstants.<init>

use std::fmt;
use std::sync::Arc;
use std::time::Instant;

use blaze_actions::actions::action::ActionRef;
use blaze_actions::{ActionLookupData, ActionLookupKeyRef, Artifact};
use blaze_cmdline::Label;
use blaze_events::Postable;
use blaze_exec::actions::file_artifact_value::FileArtifactValue;
use blaze_exec::actions::{ActionExecutionException, ActionResult};
use blaze_vfs::{Path, PathFragment};

use crate::analysis_seam::ConfiguredTargetView;

/// A message sent conveying a set of changed files. This is sent over the event bus if a build is
/// discovered to have changed files. If many files have changed, the set of changed files will be
/// empty, but `changed_file_count` will still return the correct number.
// Java: com/google/devtools/build/lib/actions/ChangedFilesMessage.java:37 ChangedFilesMessage
// (the record's accessors are the public fields)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFilesMessage {
    /// One path for each file that was changed since the last build, or an empty set if the set
    /// is unknown or would be too big (an `ImmutableSet`: insertion order, no duplicates).
    pub changed_files: Vec<PathFragment>,
    /// The number of changed files. This will always be the correct number of files, even when
    /// `changed_files` might be empty, because the actual set would be too big.
    pub changed_file_count: i32,
    /// The number of `FileValue` nodes invalidated in the build. This is different from
    /// `changed_files`, in particular a single file change can result with multiple FileValues.
    pub invalidated_file_value_count: i32,
}

impl ChangedFilesMessage {
    /// `ChangedFilesMessage.create(changedFiles, changedFileCount, invalidatedFileValueCount)`:
    /// the set is copied in its iteration order (`ImmutableSet.copyOf`).
    // Java: com/google/devtools/build/lib/actions/ChangedFilesMessage.java:43 ChangedFilesMessage.create
    pub fn create(
        changed_files: impl IntoIterator<Item = PathFragment>,
        changed_file_count: i32,
        invalidated_file_value_count: i32,
    ) -> ChangedFilesMessage {
        let mut copied: Vec<PathFragment> = Vec::new();
        for file in changed_files {
            if !copied.contains(&file) {
                copied.push(file);
            }
        }
        ChangedFilesMessage {
            changed_files: copied,
            changed_file_count,
            invalidated_file_value_count,
        }
    }
}

impl Postable for ChangedFilesMessage {}

/// This event is fired during the build, when an action is started.
// Java: com/google/devtools/build/lib/actions/ActionStartedEvent.java:24 ActionStartedEvent
// Java: com/google/devtools/build/lib/actions/ActionStartedEvent.java:39 ActionStartedEvent.getAction
// Java: com/google/devtools/build/lib/actions/ActionStartedEvent.java:43 ActionStartedEvent.getNanoTimeStart
// (the getters are the public fields; `create` is the struct literal)
#[derive(Clone)]
pub struct ActionStartedEvent {
    pub action: ActionRef,
    pub nano_time_start: Instant,
}

/// An event that is fired after an action completes (either successfully or not).
// Java: com/google/devtools/build/lib/actions/ActionCompletionEvent.java:25 ActionCompletionEvent
// Java: com/google/devtools/build/lib/actions/ActionCompletionEvent.java:44 ActionCompletionEvent.getAction
// Java: com/google/devtools/build/lib/actions/ActionCompletionEvent.java:53 ActionCompletionEvent.getRelativeActionStartTimeNanos
// Java: com/google/devtools/build/lib/actions/ActionCompletionEvent.java:57 ActionCompletionEvent.getFinishTimeNanos
// Java: com/google/devtools/build/lib/actions/ActionCompletionEvent.java:61 ActionCompletionEvent.getActionLookupData
// (the getters are the public fields)
#[derive(Clone)]
pub struct ActionCompletionEvent {
    pub related_time_start: Instant,
    pub finish_time: Instant,
    pub action: ActionRef,
    /// `getInputMetadataProvider()`.
    // Java: com/google/devtools/build/lib/actions/ActionCompletionEvent.java:49 ActionCompletionEvent.getInputMetadataProvider
    pub input_metadata_provider:
        Option<std::sync::Arc<dyn blaze_exec::actions::InputMetadataProvider>>,
    pub action_lookup_data: ActionLookupData,
}

/// An event that is fired after an action successfully executes, with its `ActionResult`.
// Java: com/google/devtools/build/lib/actions/ActionResultReceivedEvent.java:22 ActionResultReceivedEvent
// Java: com/google/devtools/build/lib/actions/ActionResultReceivedEvent.java:33 ActionResultReceivedEvent.getAction
// Java: com/google/devtools/build/lib/actions/ActionResultReceivedEvent.java:38 ActionResultReceivedEvent.getActionResult
// (the getters are the public fields; `create` is the struct literal)
#[derive(Clone)]
pub struct ActionResultReceivedEvent {
    pub action: ActionRef,
    pub action_result: ActionResult,
}

/// `ActionExecutedEvent.ErrorTiming`.
// Java: com/google/devtools/build/lib/actions/ActionExecutedEvent.java:56 ActionExecutedEvent.ErrorTiming
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum ErrorTiming {
    NO_ERROR,
    BEFORE_EXECUTION,
    AFTER_EXECUTION,
}

/// This event is fired during the build, when an action is executed. It contains information
/// about the action: the Action itself, and the output file names its stdout and stderr are
/// recorded in.
// Java: com/google/devtools/build/lib/actions/ActionExecutedEvent.java:66 ActionExecutedEvent
#[derive(Clone)]
pub struct ActionExecutedEvent {
    pub action_id: PathFragment,
    pub action: ActionRef,
    pub exception: Option<ActionExecutionException>,
    pub primary_output_path: Path,
    pub output_artifact: Artifact,
    pub stdout: Option<Path>,
    pub stderr: Option<Path>,
    pub error_timing: ErrorTiming,
    /// `getPrimaryOutputMetadata()`: set exactly when there is no exception.
    pub primary_output_metadata: Option<FileArtifactValue>,
    /// The first start time of the action's spawns (`null` without a timed spawn).
    pub start_time: Option<std::time::SystemTime>,
    /// The last end time of the action's spawns (start time plus wall time).
    pub end_time: Option<std::time::SystemTime>,
}

/// This event is fired after a top-level target is completed (all its requested outputs built).
// Java: com/google/devtools/build/lib/analysis/TargetCompleteEvent.java:83 TargetCompleteEvent
#[derive(Clone, Debug)]
pub struct TargetCompleteEvent {
    pub label: Label,
    pub configuration_checksum: Option<String>,
    /// Root causes of a failure (labels of failed actions' owners), empty on success.
    pub root_causes: Vec<Label>,
    /// The requested output groups and their artifacts, in order.
    pub output_groups: Vec<(String, Vec<Artifact>)>,
    pub is_test: bool,
    pub failed: bool,
    /// `artifactsToBuild.getAllArtifactsByOutputGroup()` (succeeded) or the
    /// `SuccessfulArtifactFilter`-filtered groups (failed), in order.
    pub artifacts_by_output_group: Vec<(String, ArtifactsInOutputGroup)>,
    /// The `CompletionContext`'s important input map: metadata of the built important artifacts.
    pub important_input_map: Vec<(Artifact, FileArtifactValue)>,
    /// Important tree artifacts with their metadata and their children's.
    pub important_tree_artifacts: Vec<(
        Artifact,
        FileArtifactValue,
        Vec<(Artifact, FileArtifactValue)>,
    )>,
    /// `getRootCauses()` with their failure details (failed targets).
    pub root_cause_details: Vec<CompletionRootCause>,
}

/// This event is fired as soon as a top-level aspect is either built or fails.
// Java: com/google/devtools/build/lib/analysis/AspectCompleteEvent.java:44 AspectCompleteEvent
#[derive(Clone, Debug)]
pub struct AspectCompleteEvent {
    /// `getAspectKey()`.
    pub aspect_key: ActionLookupKeyRef,
    /// `getLabel()` (`aspectKey.getLabel()`).
    pub label: Label,
    /// `getAspectName()` (`aspectKey.getAspectDescriptor().getAspectClass().getName()`).
    pub aspect_name: String,
    /// Labels of the root causes of a failure, empty on success.
    pub root_causes: Vec<Label>,
    /// `getRootCauses()` with their failure details (failed aspects).
    pub root_cause_details: Vec<CompletionRootCause>,
    /// The outputs (`artifactOutputGroups`): `artifactsToBuild.getAllArtifactsByOutputGroup()`
    /// (succeeded) or the `SuccessfulArtifactFilter`-filtered groups (failed), in order.
    pub artifacts_by_output_group: Vec<(String, ArtifactsInOutputGroup)>,
    /// The `CompletionContext`'s important input map: metadata of the built important artifacts.
    pub important_input_map: Vec<(Artifact, FileArtifactValue)>,
    /// Important tree artifacts with their metadata and their children's.
    pub important_tree_artifacts: Vec<(
        Artifact,
        FileArtifactValue,
        Vec<(Artifact, FileArtifactValue)>,
    )>,
    /// `printToMasterLog` (`AspectValue.getWritesOutputToMasterLog()`).
    pub print_to_master_log: bool,
}

impl AspectCompleteEvent {
    /// Determines whether the target has failed or succeeded.
    // Java: com/google/devtools/build/lib/analysis/AspectCompleteEvent.java:100 AspectCompleteEvent.failed
    pub fn failed(&self) -> bool {
        !self.root_cause_details.is_empty()
    }
}

/// `TargetCompleteEvent.ArtifactsInOutputGroup`: an output group's artifacts.
// Java: com/google/devtools/build/lib/analysis/TopLevelArtifactHelper.java:51 TopLevelArtifactHelper.ArtifactsInOutputGroup
#[derive(Clone, Debug)]
pub struct ArtifactsInOutputGroup {
    pub artifacts: blaze_collect::NestedSet<Artifact>,
    pub important: bool,
    pub incomplete: bool,
}

/// `TopLevelArtifactHelper.ArtifactsToBuild`: the artifacts to build for a top-level target or
/// aspect, by output group. Groups whose name starts with [`HIDDEN_OUTPUT_GROUP_PREFIX`] hold
/// artifacts the user is not told about (for example baseline coverage); they are built but not
/// listed in console output.
// Java: com/google/devtools/build/lib/analysis/TopLevelArtifactHelper.java:86 TopLevelArtifactHelper.ArtifactsToBuild
#[derive(Clone, Debug)]
pub struct ArtifactsToBuild {
    artifacts: indexmap::IndexMap<String, ArtifactsInOutputGroup>,
    all_output_groups_important: bool,
}

impl ArtifactsToBuild {
    // Java: com/google/devtools/build/lib/analysis/TopLevelArtifactHelper.java:90 ArtifactsToBuild.<init>
    fn new(
        artifacts: indexmap::IndexMap<String, ArtifactsInOutputGroup>,
        all_output_groups_important: bool,
    ) -> ArtifactsToBuild {
        ArtifactsToBuild {
            artifacts,
            all_output_groups_important,
        }
    }

    /// The artifacts of the important groups, in group order.
    // Java: com/google/devtools/build/lib/analysis/TopLevelArtifactHelper.java:97 ArtifactsToBuild.getImportantArtifacts
    pub fn get_important_artifacts(&self) -> blaze_collect::NestedSet<Artifact> {
        let mut builder = blaze_collect::NestedSetBuilder::stable_order();
        for artifacts_in_output_group in self.artifacts.values() {
            if artifacts_in_output_group.important {
                builder.add_transitive(&artifacts_in_output_group.artifacts);
            }
        }
        builder.build()
    }

    /// The artifacts of every group, in group order.
    // Java: com/google/devtools/build/lib/analysis/TopLevelArtifactHelper.java:108 ArtifactsToBuild.getAllArtifacts
    pub fn get_all_artifacts(&self) -> blaze_collect::NestedSet<Artifact> {
        let mut builder = blaze_collect::NestedSetBuilder::stable_order();
        for artifacts_in_output_group in self.artifacts.values() {
            builder.add_transitive(&artifacts_in_output_group.artifacts);
        }
        builder.build()
    }

    /// Each group with its artifacts; an artifact in several groups is listed under each.
    // Java: com/google/devtools/build/lib/analysis/TopLevelArtifactHelper.java:122 ArtifactsToBuild.getAllArtifactsByOutputGroup
    pub fn get_all_artifacts_by_output_group(
        &self,
    ) -> &indexmap::IndexMap<String, ArtifactsInOutputGroup> {
        &self.artifacts
    }

    /// Whether every group of [`Self::get_all_artifacts_by_output_group`] is important, so that
    /// every artifact is reported in BEP events.
    // Java: com/google/devtools/build/lib/analysis/TopLevelArtifactHelper.java:130 ArtifactsToBuild.areAllOutputGroupsImportant
    pub fn are_all_output_groups_important(&self) -> bool {
        self.all_output_groups_important
    }
}

/// `OutputGroupInfo.DEFAULT`.
// Java: com/google/devtools/build/lib/analysis/OutputGroupInfo.java:148 OutputGroupInfo.DEFAULT
pub const DEFAULT_OUTPUT_GROUP: &str = "default";

/// `OutputGroupInfo.HIDDEN_OUTPUT_GROUP_PREFIX`.
// Java: com/google/devtools/build/lib/analysis/OutputGroupInfo.java:85 OutputGroupInfo.HIDDEN_OUTPUT_GROUP_PREFIX
pub const HIDDEN_OUTPUT_GROUP_PREFIX: &str = "_";

/// All artifacts to build when `target` is requested at top level, by requested output group.
///
/// PORT: Java reads `OutputGroupInfo.get(target)` and `getFilesToBuild(target)` from a
/// `ProviderCollection`. Here the target is the analysis seam's view: its
/// [`ConfiguredTargetView::get_output_groups`] is the `OutputGroupInfo` with the `default` group
/// already holding the files to build, so no separate files to build are passed. Java's
/// `TopLevelArtifactContext` is read only for `outputGroups()`, and that type lives above this
/// crate, so the caller passes the groups.
// Java: com/google/devtools/build/lib/analysis/TopLevelArtifactHelper.java:199 TopLevelArtifactHelper.getAllArtifactsToBuild
pub fn get_all_artifacts_to_build_for_target<'a>(
    target: &dyn ConfiguredTargetView,
    output_groups: impl IntoIterator<Item = &'a String>,
) -> ArtifactsToBuild {
    get_all_artifacts_to_build(Some(&target.get_output_groups()), None, output_groups)
}

/// All artifacts to build for `output_groups` from a target's `OutputGroupInfo` and files to
/// build. Requested groups with no artifacts are left out.
///
/// PORT: `output_groups` stands for Java's `TopLevelArtifactContext`, of which only
/// `outputGroups()` is read (see [`get_all_artifacts_to_build_for_target`]).
// Java: com/google/devtools/build/lib/analysis/TopLevelArtifactHelper.java:204 TopLevelArtifactHelper.getAllArtifactsToBuild
pub fn get_all_artifacts_to_build<'a>(
    output_group_info: Option<&indexmap::IndexMap<String, blaze_collect::NestedSet<Artifact>>>,
    files_to_build: Option<&blaze_collect::NestedSet<Artifact>>,
    output_groups: impl IntoIterator<Item = &'a String>,
) -> ArtifactsToBuild {
    let mut all_output_groups = indexmap::IndexMap::new();
    let mut all_output_groups_important = true;
    for output_group in output_groups {
        let mut results = blaze_collect::NestedSetBuilder::stable_order();

        if output_group == DEFAULT_OUTPUT_GROUP
            && let Some(files_to_build) = files_to_build
        {
            results.add_transitive(files_to_build);
        }

        // OutputGroupInfo.getOutputGroup returns an empty set for a group it does not have.
        if let Some(group) = output_group_info.and_then(|info| info.get(output_group)) {
            results.add_transitive(group);
        }

        // Ignore output groups that have no artifacts.
        if results.is_empty() {
            continue;
        }

        let is_important_group = !output_group.starts_with(HIDDEN_OUTPUT_GROUP_PREFIX);

        all_output_groups_important &= is_important_group;

        let artifacts = ArtifactsInOutputGroup {
            artifacts: results.build(),
            important: is_important_group,
            incomplete: false,
        };

        all_output_groups.insert(output_group.clone(), artifacts);
    }

    ArtifactsToBuild::new(all_output_groups, all_output_groups_important)
}

/// A root cause of a failed top-level target (Java `Cause`: `ActionFailed` or `LabelCause`).
// Java: com/google/devtools/build/lib/causes/Cause.java:26 Cause
#[derive(Clone, Debug, PartialEq)]
pub enum CompletionRootCause {
    ActionFailed {
        exec_path: blaze_vfs::PathFragment,
        label: Option<Label>,
        configuration_checksum: Option<String>,
        failure_detail: blaze_protos::failure_details::FailureDetail,
    },
    Label {
        label: Label,
        failure_detail: blaze_protos::failure_details::FailureDetail,
    },
}

impl TargetCompleteEvent {
    // Java: com/google/devtools/build/lib/analysis/TargetCompleteEvent.java:329 TargetCompleteEvent.failed
    pub fn failed(&self) -> bool {
        self.failed
    }
}

/// Posted when a top-level target or aspect finished analysis (Skymeld), with the packages it
/// transitively loaded, so that the execroot symlinks to their roots can be planted.
// Java: com/google/devtools/build/lib/skyframe/TopLevelStatusEvents.java:68 TopLevelStatusEvents.TopLevelTargetReadyForSymlinkPlanting
// (`create` is the struct literal)
// Java: com/google/devtools/build/lib/skyframe/TopLevelStatusEvents.java:75 TopLevelStatusEvents.TopLevelTargetReadyForSymlinkPlanting.create
#[derive(Clone, Debug)]
pub struct TopLevelTargetReadyForSymlinkPlanting {
    pub transitive_packages_for_symlink_planting: blaze_collect::NestedSet<
        blaze_actions::analysis::repo_mapping_manifest_action::RepoMappingPackageMetadata,
    >,
}

/// Posted when an action's node is change-pruned: its inputs did not change, so the action was
/// not executed again (`ExecutionProgressReceiver.changePruned`).
// Java: com/google/devtools/build/lib/actions/ActionChangePrunedEvent.java:17 ActionChangePrunedEvent
#[derive(Clone, Debug)]
pub struct ActionChangePrunedEvent {
    pub action_lookup_data: blaze_actions::ActionLookupData,
    pub finish_time_nanos: i64,
}

impl Postable for ActionChangePrunedEvent {}

/// Posted when a top-level target finished analysis and starts execution (Skymeld).
// Java: com/google/devtools/build/lib/skyframe/TopLevelStatusEvents.java:80 TopLevelStatusEvents.TopLevelTargetPendingExecutionEvent
// Java: com/google/devtools/build/lib/skyframe/TopLevelStatusEvents.java:134 TopLevelStatusEvents.TopLevelTargetPendingExecutionEvent.create
#[derive(Clone, Debug)]
pub struct TopLevelTargetPendingExecutionEvent {
    pub label: Label,
    pub is_test: bool,
}

/// Posted when a top-level test target finished analysis (Skymeld), before its tests are
/// requested; `AggregatingTestListener.populateTest` creates the target's aggregator from it.
///
/// PORT: Java holds the `BuildConfigurationValue`; the test summary classes read its
/// `checksum()` and `getMnemonic()` only (`ConfigurationView`), and this crate sits below the
/// configuration crate, so the event carries those two values.
// Java: com/google/devtools/build/lib/skyframe/TopLevelStatusEvents.java:185 TopLevelStatusEvents.TestAnalyzedEvent
// Java: com/google/devtools/build/lib/skyframe/TopLevelStatusEvents.java:195 TopLevelStatusEvents.TestAnalyzedEvent.create
#[derive(Clone, Debug)]
pub struct TestAnalyzedEvent {
    pub configured_target: Arc<dyn ConfiguredTargetView>,
    /// `buildConfigurationValue().checksum()`.
    pub configuration_checksum: String,
    /// `buildConfigurationValue().getMnemonic()`.
    pub configuration_mnemonic: String,
    pub is_skipped: bool,
}

/// Posted when a top-level target was built (Skymeld).
// Java: com/google/devtools/build/lib/skyframe/TopLevelStatusEvents.java:171 TopLevelStatusEvents.TopLevelTargetBuiltEvent
// Java: com/google/devtools/build/lib/skyframe/TopLevelStatusEvents.java:174 TopLevelStatusEvents.TopLevelTargetBuiltEvent.create
#[derive(Clone, Debug)]
pub struct TopLevelTargetBuiltEvent {
    /// `configuredTargetKey()`.
    pub configured_target_key: ActionLookupKeyRef,
}

/// Posted when a top-level aspect was built.
// Java: com/google/devtools/build/lib/skyframe/TopLevelStatusEvents.java:228 TopLevelStatusEvents.AspectBuiltEvent
// Java: com/google/devtools/build/lib/skyframe/TopLevelStatusEvents.java:231 TopLevelStatusEvents.AspectBuiltEvent.create
#[derive(Clone, Debug)]
pub struct AspectBuiltEvent {
    /// `aspectKey()`.
    pub aspect_key: ActionLookupKeyRef,
}

/// Notifies that an in-flight action is running input discovery.
// Java: com/google/devtools/build/lib/actions/ScanningActionEvent.java:24 ScanningActionEvent
// Java: com/google/devtools/build/lib/actions/ScanningActionEvent.java:34 ScanningActionEvent.getActionMetadata
// (the getters are the public fields; `create` is the struct literal)
#[derive(Clone)]
pub struct ScanningActionEvent {
    /// `getActionMetadata()`.
    pub action: ActionRef,
}

/// Notifies that an in-flight action stopped running input discovery.
// Java: com/google/devtools/build/lib/actions/StoppedScanningActionEvent.java:20 StoppedScanningActionEvent
// Java: com/google/devtools/build/lib/actions/StoppedScanningActionEvent.java:27 StoppedScanningActionEvent.getAction
// (the getters are the public fields; `create` is the struct literal)
#[derive(Clone)]
pub struct StoppedScanningActionEvent {
    /// `getAction()`.
    pub action: ActionRef,
}

/// Notifies that an in-flight action is checking the cache.
// Java: com/google/devtools/build/lib/actions/CachingActionEvent.java:27 CachingActionEvent
// Java: com/google/devtools/build/lib/actions/CachingActionEvent.java:34 CachingActionEvent.create
// (the getters are the public fields; `create` is the struct literal)
#[derive(Clone)]
pub struct CachingActionEvent {
    pub action: ActionRef,
    pub strategy: String,
}

/// Notifies that an in-flight action is being scheduled (waiting for resources).
// Java: com/google/devtools/build/lib/actions/SchedulingActionEvent.java:28 SchedulingActionEvent
// Java: com/google/devtools/build/lib/actions/SchedulingActionEvent.java:40 SchedulingActionEvent.getActionMetadata
// Java: com/google/devtools/build/lib/actions/SchedulingActionEvent.java:45 SchedulingActionEvent.getStrategy
// (the getters are the public fields; `create` is the struct literal)
#[derive(Clone)]
pub struct SchedulingActionEvent {
    /// `getActionMetadata()`.
    pub action: ActionRef,
    /// `getStrategy()`.
    pub strategy: String,
}

/// Notifies that an in-flight action is running.
// Java: com/google/devtools/build/lib/actions/RunningActionEvent.java:29 RunningActionEvent
// Java: com/google/devtools/build/lib/actions/RunningActionEvent.java:41 RunningActionEvent.getActionMetadata
// Java: com/google/devtools/build/lib/actions/RunningActionEvent.java:46 RunningActionEvent.getStrategy
// (the getters are the public fields; `create` is the struct literal)
#[derive(Clone)]
pub struct RunningActionEvent {
    /// `getActionMetadata()`.
    pub action: ActionRef,
    /// `getStrategy()`.
    pub strategy: String,
}

/// Notifies that an in-flight action has made progress.
// Java: com/google/devtools/build/lib/actions/ActionProgressEvent.java:29 ActionProgressEvent
// Java: com/google/devtools/build/lib/actions/ActionProgressEvent.java:38 ActionProgressEvent.create
// (the getters are the public fields; `create` is the struct literal)
#[derive(Clone)]
pub struct ActionProgressEvent {
    pub action: ActionRef,
    pub progress_id: String,
    pub progress: String,
    pub finished: bool,
}

/// Event for an action that has finished input discovery (the action of a shared action that
/// discovers inputs).
// Java: com/google/devtools/build/lib/actions/ActionScanningCompletedEvent.java:23 ActionScanningCompletedEvent
// Java: com/google/devtools/build/lib/actions/ActionScanningCompletedEvent.java:33 ActionScanningCompletedEvent.getAction
// Java: com/google/devtools/build/lib/actions/ActionScanningCompletedEvent.java:37 ActionScanningCompletedEvent.getActionLookupData
// (the getters are the public fields; `create` is the struct literal)
#[derive(Clone)]
pub struct ActionScanningCompletedEvent {
    pub action: ActionRef,
    pub action_lookup_data: ActionLookupData,
}

/// Event for the metrics of input discovery of an action.
// Java: com/google/devtools/build/lib/actions/DiscoveredInputsEvent.java:20 DiscoveredInputsEvent
// Java: com/google/devtools/build/lib/actions/DiscoveredInputsEvent.java:31 DiscoveredInputsEvent.getMetrics
// Java: com/google/devtools/build/lib/actions/DiscoveredInputsEvent.java:35 DiscoveredInputsEvent.getAction
// Java: com/google/devtools/build/lib/actions/DiscoveredInputsEvent.java:39 DiscoveredInputsEvent.getStartTimeNanos
// (the getters are the public fields; `create` is the struct literal)
#[derive(Clone)]
pub struct DiscoveredInputsEvent {
    /// `getMetrics()`.
    pub metrics: blaze_exec::actions::spawn_metrics::SpawnMetrics,
    /// `getAction()`.
    pub action: ActionRef,
    /// `getStartTimeNanos()`.
    pub start_time_nanos: Instant,
}

/// An event that marks the conclusion of the analysis of a top level target/aspect, successful
/// or otherwise.
// Java: com/google/devtools/build/lib/skyframe/TopLevelStatusEvents.java:107 TopLevelStatusEvents.TopLevelEntityAnalysisConcludedEvent
// Java: com/google/devtools/build/lib/skyframe/TopLevelStatusEvents.java:113 TopLevelStatusEvents.TopLevelEntityAnalysisConcludedEvent.create
// (the getters are the public fields)
#[derive(Clone, Debug)]
pub struct TopLevelEntityAnalysisConcludedEvent {
    /// `getAnalyzedTopLevelKey()`: the `BuildDriverKey`.
    pub analyzed_top_level_key: crate::keys::BuildDriverKey,
    /// `succeeded()`.
    pub succeeded: bool,
}

impl blaze_events::Postable for TopLevelEntityAnalysisConcludedEvent {}

/// Signals that the first target finished analysis and execution is about to start (or, not
/// counted in execution time, that the workspace status actions of a Skymeld build may run).
// Java: com/google/devtools/build/lib/skyframe/TopLevelStatusEvents.java:151 TopLevelStatusEvents.SomeExecutionStartedEvent
#[derive(Clone, Copy)]
pub struct SomeExecutionStartedEvent {
    pub counted_in_execution_time: bool,
}

impl SomeExecutionStartedEvent {
    // Java: com/google/devtools/build/lib/skyframe/TopLevelStatusEvents.java:154 TopLevelStatusEvents.SomeExecutionStartedEvent.create
    pub fn create() -> SomeExecutionStartedEvent {
        SomeExecutionStartedEvent {
            counted_in_execution_time: true,
        }
    }

    // Java: com/google/devtools/build/lib/skyframe/TopLevelStatusEvents.java:158 TopLevelStatusEvents.SomeExecutionStartedEvent.notCountedInExecutionTime
    pub fn not_counted_in_execution_time() -> SomeExecutionStartedEvent {
        SomeExecutionStartedEvent {
            counted_in_execution_time: false,
        }
    }
}

macro_rules! postable {
    ($($t:ty => $name:literal),* $(,)?) => {
        $(
            impl fmt::Debug for $t {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    f.write_str($name)
                }
            }
            impl Postable for $t {}
        )*
    };
}

postable! {
    ActionStartedEvent => "ActionStartedEvent",
    ActionCompletionEvent => "ActionCompletionEvent",
    ActionResultReceivedEvent => "ActionResultReceivedEvent",
    ActionExecutedEvent => "ActionExecutedEvent",
    ScanningActionEvent => "ScanningActionEvent",
    StoppedScanningActionEvent => "StoppedScanningActionEvent",
    CachingActionEvent => "CachingActionEvent",
    SchedulingActionEvent => "SchedulingActionEvent",
    RunningActionEvent => "RunningActionEvent",
    ActionProgressEvent => "ActionProgressEvent",
    ActionScanningCompletedEvent => "ActionScanningCompletedEvent",
    DiscoveredInputsEvent => "DiscoveredInputsEvent",
    SomeExecutionStartedEvent => "SomeExecutionStartedEvent",
}

impl Postable for TargetCompleteEvent {
    // Java: com/google/devtools/build/lib/analysis/TargetCompleteEvent.java:478 TargetCompleteEvent.storeForReplay
    fn store_for_replay(&self) -> bool {
        true
    }
}
impl Postable for AspectCompleteEvent {
    // Java: com/google/devtools/build/lib/analysis/AspectCompleteEvent.java:182 AspectCompleteEvent.storeForReplay
    fn store_for_replay(&self) -> bool {
        true
    }
}
impl Postable for TopLevelTargetPendingExecutionEvent {}
impl Postable for TopLevelTargetBuiltEvent {}
impl Postable for AspectBuiltEvent {}
impl Postable for TopLevelTargetReadyForSymlinkPlanting {}
impl Postable for TestAnalyzedEvent {}

/// Downcasts a posted event (`Arc<dyn Postable>`) to `T`.
pub fn downcast_event<T: 'static>(event: &Arc<dyn Postable>) -> Option<&T> {
    let any: &dyn std::any::Any = &**event;
    any.downcast_ref::<T>()
}

/// An event that is fired when a shared action's value is the transformed value of the action
/// that executed (its owner's artifacts re-keyed).
// Java: com/google/devtools/build/lib/actions/SharedActionEvent.java:23 SharedActionEvent
// Java: com/google/devtools/build/lib/actions/SharedActionEvent.java:28 SharedActionEvent.<init>
// Java: com/google/devtools/build/lib/actions/SharedActionEvent.java:34 SharedActionEvent.getExecuted
// Java: com/google/devtools/build/lib/actions/SharedActionEvent.java:42 SharedActionEvent.getTransformed
// (the getters are the public fields)
#[derive(Clone, Debug)]
pub struct SharedActionEvent {
    pub executed: crate::action_execution_value::ActionExecutionValue,
    pub transformed: crate::action_execution_value::ActionExecutionValue,
}

impl Postable for SharedActionEvent {}
