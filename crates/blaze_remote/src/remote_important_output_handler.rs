//! Port of `lib/remote/RemoteImportantOutputHandler.java`.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use blaze_actions::Artifact as BlazeArtifact;
use blaze_actions::actions::action::ActionRef;
use blaze_exec::actions::action_adapters::{ActionMetadataSnapshot, as_blaze_artifact};
use blaze_exec::actions::action_execution_metadata::ActionExecutionMetadata;
use blaze_exec::actions::{
    ActionInputRef, FileArtifactValue, InputMetadataProvider, LostArtifacts, OutputChecker,
};
use blaze_exec::exec::action_execution_context::{
    ImportantOutputError, ImportantOutputException, ImportantOutputHandler,
};
use blaze_protos::failure_details::{
    FailureDetail, RemoteExecution, failure_detail, remote_execution,
};
use futures::future::BoxFuture;

use crate::abstract_action_input_prefetcher::{ActionInputPrefetcher, Priority, Reason};
use crate::common::bulk_transfer_exception::BulkTransferException;
use crate::common::errors;
use crate::remote_action_input_fetcher::RemoteActionInputFetcher;
use crate::remote_output_checker::RemoteOutputChecker;
use crate::runtime::get_from_future;
use crate::util::utils::merge_bulk_transfer;

/// Ensures that top-level outputs the remote output checker wants local are downloaded (for
/// example the outputs of a target that became top-level after it was executed, and source files
/// of repositories that the remote repository contents cache only holds in memory).
// Java: com/google/devtools/build/lib/remote/RemoteImportantOutputHandler.java:53 RemoteImportantOutputHandler
/// `Actions.getGeneratingAction(graph, artifact)` over the command's Skyframe graph
/// (`SkyframeExecutorWrappingWalkableGraph`): the action at `artifact.getGeneratingActionKey()`'s
/// index of the `ActionLookupValue` of its lookup key.
// Java: com/google/devtools/build/lib/actions/Actions.java:401 Actions.getGeneratingAction
pub trait GeneratingActionGraph: Send + Sync {
    /// The generating action of the derived artifact `artifact` (`(ActionExecutionMetadata)
    /// action`; Java's `checkState` fails for an action template).
    fn get_generating_action(&self, artifact: &BlazeArtifact) -> ActionRef;
}

/// `getGeneratingAction`'s `ActionExecutionMetadata`, as the prefetcher takes it: the
/// execution layer's metadata of the action and the action itself.
///
/// PORT: two values for Java's one action (see `ActionInputPrefetcher::prefetch_files` in
/// blaze_exec); the action is what the `ActionProgressEvent` of a download holds.
type GeneratingAction = (Arc<dyn ActionExecutionMetadata>, ActionRef);

/// The handler's `graph`: the build sets it once the command's Skyframe executor exists, which
/// is after the handler is registered.
pub type GeneratingActionGraphSlot =
    Arc<parking_lot::Mutex<Option<Arc<dyn GeneratingActionGraph>>>>;

pub struct RemoteImportantOutputHandler {
    remote_output_checker: Arc<RemoteOutputChecker>,
    action_input_prefetcher: Arc<RemoteActionInputFetcher>,
    /// See [`ImportantOutputHandler::is_registered`]: set once the build knows whether it is a
    /// Skymeld build (`env.withMergedAnalysisAndExecutionSourceOfTruth()`).
    registered: Arc<AtomicBool>,
    /// `rewoundActionSynchronizer` when it is a `RemoteRewoundActionSynchronizer`.
    rewound_action_synchronizer:
        Option<Arc<crate::remote_rewound_action_synchronizer::RemoteRewoundActionSynchronizer>>,
    /// `graph`.
    graph: GeneratingActionGraphSlot,
}

impl RemoteImportantOutputHandler {
    /// `rewoundActionSynchronizer` is the remote one or `None` (Java's `NOOP`).
    // Java: com/google/devtools/build/lib/remote/RemoteImportantOutputHandler.java:60 RemoteImportantOutputHandler.<init>
    pub fn new(
        remote_output_checker: Arc<RemoteOutputChecker>,
        action_input_prefetcher: Arc<RemoteActionInputFetcher>,
        registered: Arc<AtomicBool>,
        rewound_action_synchronizer: Option<
            Arc<crate::remote_rewound_action_synchronizer::RemoteRewoundActionSynchronizer>,
        >,
        graph: GeneratingActionGraphSlot,
    ) -> RemoteImportantOutputHandler {
        RemoteImportantOutputHandler {
            remote_output_checker,
            action_input_prefetcher,
            registered,
            rewound_action_synchronizer,
            graph,
        }
    }

    // Java: com/google/devtools/build/lib/remote/RemoteImportantOutputHandler.java:134 RemoteImportantOutputHandler.maybeEnterProcessOutputsAndGetLostArtifacts
    fn maybe_enter_process_outputs_and_get_lost_artifacts(
        &self,
        important_outputs: &[ActionInputRef],
        metadata_provider: &dyn InputMetadataProvider,
    ) -> Result<
        blaze_exec::exec::rewound_action_synchronizer::SilentCloseable,
        blaze_shell::InterruptedException,
    > {
        match &self.rewound_action_synchronizer {
            Some(synchronizer) => synchronizer
                .enter_process_outputs_and_get_lost_artifacts(important_outputs, metadata_provider),
            None => Ok(blaze_exec::exec::rewound_action_synchronizer::SilentCloseable::noop()),
        }
    }

    // Java: com/google/devtools/build/lib/remote/RemoteImportantOutputHandler.java:146 RemoteImportantOutputHandler.ensureToplevelArtifacts
    fn ensure_toplevel_artifacts(
        &self,
        important_artifacts: &[ActionInputRef],
        runfiles_tree_artifacts: &[ActionInputRef],
        metadata_provider: &dyn InputMetadataProvider,
    ) -> io::Result<()> {
        let mut downloads: Vec<(Option<GeneratingAction>, Vec<ActionInputRef>)> = Vec::new();
        let mut ensured_output_metadata: Vec<FileArtifactValue> = Vec::new();

        for artifact in important_artifacts {
            self.download_artifact(
                metadata_provider,
                artifact,
                &mut downloads,
                &mut ensured_output_metadata,
            )?;
        }

        for artifact in runfiles_tree_artifacts {
            self.download_artifact(
                metadata_provider,
                artifact,
                &mut downloads,
                &mut ensured_output_metadata,
            )?;
        }

        // TODO: Only wait for failed futures to complete as long as they can all be explained by
        // lost outputs.
        let prefetcher = &*self.action_input_prefetcher;
        let futures: Vec<BoxFuture<'_, io::Result<()>>> = downloads
            .iter()
            .map(|(action, files)| {
                Box::pin(prefetcher.prefetch_files(
                    action.as_ref().map(|(metadata, _)| &**metadata),
                    action.as_ref().map(|(_, action)| action),
                    files,
                    metadata_provider,
                    Priority::LOW,
                    Reason::OUTPUTS,
                )) as BoxFuture<'_, io::Result<()>>
            })
            .collect();
        get_from_future(merge_bulk_transfer(futures))?;

        // These outputs are now present in the local filesystem, but their generating actions
        // were not reexecuted, so the metadata tracked for them in Skyframe remains remote.
        // Record the materialization on the metadata so that if such a file is deleted locally, a
        // later invocation reruns the generating action to restore it.
        // PORT: the record is a cell the clones of a metadata value share (the graph's value
        // and the copies the metadata provider hands out).
        // Java: com/google/devtools/build/lib/remote/RemoteImportantOutputHandler.java:178 RemoteImportantOutputHandler.ensureToplevelArtifacts
        for metadata in &ensured_output_metadata {
            metadata.set_materialized_as_toplevel_output(true);
        }
        Ok(())
    }

    // Java: com/google/devtools/build/lib/remote/RemoteImportantOutputHandler.java:196 RemoteImportantOutputHandler.downloadArtifact
    fn download_artifact(
        &self,
        metadata_provider: &dyn InputMetadataProvider,
        artifact: &ActionInputRef,
        downloads: &mut Vec<(Option<GeneratingAction>, Vec<ActionInputRef>)>,
        ensured_output_metadata: &mut Vec<FileArtifactValue>,
    ) -> io::Result<()> {
        if !RemoteOutputChecker::may_be_remote(&**artifact) {
            return Ok(());
        }

        // Metadata can be null during error bubbling, only download outputs that are already
        // generated. b/342188273
        if artifact
            .as_artifact()
            .is_some_and(|artifact| artifact.is_tree_artifact())
        {
            let Some(tree_artifact_value) = metadata_provider.get_tree_metadata(artifact) else {
                return Ok(());
            };

            let mut files_to_download: Vec<ActionInputRef> =
                Vec::with_capacity(tree_artifact_value.child_values.len());
            for (child, metadata) in &tree_artifact_value.child_values {
                if self
                    .remote_output_checker
                    .should_download_output(&**child, metadata)
                {
                    files_to_download.push(child.clone());
                }
            }
            if !files_to_download.is_empty() {
                // derivedArtifact's generating action may be an action template, which doesn't
                // implement the required ActionExecutionMetadata.
                let action = self.get_generating_action(&files_to_download[0]);
                downloads.push((Some(action), files_to_download));
            }
        } else {
            let Some(metadata) = metadata_provider.get_input_metadata(artifact)? else {
                return Ok(());
            };

            if self
                .remote_output_checker
                .should_download_output(&**artifact, &metadata)
            {
                ensured_output_metadata.push(metadata);
                // artifact instanceof DerivedArtifact ? getGeneratingAction(derivedArtifact) : null
                let action = as_blaze_artifact(artifact)
                    .is_some_and(|a| !a.is_source_artifact())
                    .then(|| self.get_generating_action(artifact));
                downloads.push((action, vec![artifact.clone()]));
            }
        }
        Ok(())
    }
}

impl RemoteImportantOutputHandler {
    // Java: com/google/devtools/build/lib/remote/RemoteImportantOutputHandler.java:238 RemoteImportantOutputHandler.getGeneratingAction
    fn get_generating_action(&self, artifact: &ActionInputRef) -> GeneratingAction {
        let artifact = as_blaze_artifact(artifact).expect("ClassCastException: a derived artifact");
        let graph = self
            .graph
            .lock()
            .clone()
            .expect("NullPointerException: the handler's graph is not set");
        let action = graph.get_generating_action(artifact);
        let metadata: Arc<dyn ActionExecutionMetadata> =
            ActionMetadataSnapshot::of(action.as_ref());
        (metadata, action)
    }
}

// PORT: skipped, empty in this handler (and `blaze_exec`'s trait has no such methods): RemoteImportantOutputHandler.processTestOutputs, RemoteImportantOutputHandler.processWorkspaceStatusOutputs, RemoteImportantOutputHandler.processTooLargeStdoutErr
// PORT: skipped, throws UnsupportedOperationException ("Unused in Bazel, runfiles are processed in processOutputsAndGetLostArtifacts"): RemoteImportantOutputHandler.processRunfilesAndGetLostArtifacts
impl ImportantOutputHandler for RemoteImportantOutputHandler {
    fn is_registered(&self) -> bool {
        self.registered.load(Ordering::SeqCst)
    }

    // Java: com/google/devtools/build/lib/remote/RemoteImportantOutputHandler.java:72 RemoteImportantOutputHandler.requiresHiddenOutputMetadata
    fn requires_hidden_output_metadata(&self) -> bool {
        // We want to process top-level runfiles in processOutputsAndGetLostArtifacts.
        true
    }

    // Java: com/google/devtools/build/lib/remote/RemoteImportantOutputHandler.java:78 RemoteImportantOutputHandler.processOutputsAndGetLostArtifacts
    fn process_outputs_and_get_lost_artifacts(
        &self,
        important_outputs: &[ActionInputRef],
        runfiles_tree_artifacts: &[ActionInputRef],
        metadata_provider: &dyn InputMetadataProvider,
    ) -> Result<LostArtifacts, ImportantOutputError> {
        // ensureToplevelArtifacts also downloads the artifacts of every runfiles tree known to the
        // metadata provider. Runfiles trees are hidden top-level outputs and thus not among the
        // important outputs, but the producers of the artifacts they contain must be guarded from
        // rewinding during the download just like those of the important outputs.
        let artifacts_to_guard: Vec<ActionInputRef> = important_outputs
            .iter()
            .chain(runfiles_tree_artifacts.iter())
            .cloned()
            .collect();
        let _lock = self
            .maybe_enter_process_outputs_and_get_lost_artifacts(
                &artifacts_to_guard,
                metadata_provider,
            )
            .map_err(|_| ImportantOutputError::Interrupted)?;
        match self.ensure_toplevel_artifacts(
            important_outputs,
            runfiles_tree_artifacts,
            metadata_provider,
        ) {
            Ok(()) => Ok(LostArtifacts::empty()),
            // InterruptedException leaves processOutputsAndGetLostArtifacts as it is.
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                Err(ImportantOutputError::Interrupted)
            }
            Err(e) => {
                if let Some(bulk_transfer_exception) =
                    errors::downcast_ref::<BulkTransferException>(&e)
                {
                    let lost_artifacts = bulk_transfer_exception
                        .get_lost_artifacts(&|exec_path| metadata_provider.get_input(exec_path));
                    if !lost_artifacts.is_empty() {
                        return Ok(lost_artifacts);
                    }
                }
                // e.getMessage()
                let message = e.to_string();
                Err(ImportantOutputError::Exception(ImportantOutputException {
                    message: message.clone(),
                    failure_detail: FailureDetail {
                        message,
                        category: Some(failure_detail::Category::RemoteExecution(
                            RemoteExecution {
                                code: remote_execution::Code::ToplevelOutputsDownloadFailure as i32,
                            },
                        )),
                    },
                }))
            }
        }
    }
}
