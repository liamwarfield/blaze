//! Port of `lib/actions/ActionUploadFinishedEvent.java`.

use blaze_events::Postable;
use blaze_protos::build::bazel::remote::execution::v2::Digest;

use crate::actions::{ActionExecutionMetadata, ActionInputRef, ActionOwner};
use crate::remote::store::Store;

/// The event fired when a resource is done uploading to a remote or disk cache upon completion
/// of a local action.
///
/// PORT: see
/// [`ActionUploadStartedEvent`](super::action_upload_started_event::ActionUploadStartedEvent).
// Java: com/google/devtools/build/lib/actions/ActionUploadFinishedEvent.java:30 ActionUploadFinishedEvent
#[derive(Debug, Clone)]
pub struct ActionUploadFinishedEvent {
    action_owner: ActionOwner,
    action_mnemonic: String,
    action_progress_message: Option<String>,
    action_primary_output: Option<ActionInputRef>,
    store: Store,
    digest: Digest,
}

impl ActionUploadFinishedEvent {
    /// `ActionUploadFinishedEvent.create(action, store, digest)`.
    // Java: com/google/devtools/build/lib/actions/ActionUploadFinishedEvent.java:38 ActionUploadFinishedEvent.create
    pub fn create(
        action: &dyn ActionExecutionMetadata,
        store: Store,
        digest: Digest,
    ) -> ActionUploadFinishedEvent {
        ActionUploadFinishedEvent {
            action_owner: action.get_owner().clone(),
            action_mnemonic: action.get_mnemonic(),
            action_progress_message: action.get_progress_message(),
            action_primary_output: action.get_primary_output(),
            store,
            digest,
        }
    }

    /// `action().getOwner()`.
    pub fn get_action_owner(&self) -> &ActionOwner {
        &self.action_owner
    }

    /// `action().getMnemonic()`.
    pub fn get_action_mnemonic(&self) -> &str {
        &self.action_mnemonic
    }

    /// `action().getProgressMessage()`.
    pub fn get_action_progress_message(&self) -> Option<&str> {
        self.action_progress_message.as_deref()
    }

    /// `action().getPrimaryOutput()`.
    pub fn get_action_primary_output(&self) -> Option<&ActionInputRef> {
        self.action_primary_output.as_ref()
    }

    /// Returns the `Store` that the resource belongs to.
    pub fn store(&self) -> Store {
        self.store
    }

    /// Returns the `Digest` that uniquely identifies the resource.
    pub fn digest(&self) -> &Digest {
        &self.digest
    }
}

impl Postable for ActionUploadFinishedEvent {}
