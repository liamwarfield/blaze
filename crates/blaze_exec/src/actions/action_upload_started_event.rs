//! Port of `lib/actions/ActionUploadStartedEvent.java`.

use blaze_events::Postable;
use blaze_protos::build::bazel::remote::execution::v2::Digest;

use crate::actions::{ActionExecutionMetadata, ActionInputRef, ActionOwner};
use crate::remote::store::Store;

/// The event fired when a resource is about to be uploaded to a remote or disk cache upon
/// completion of a local action.
///
/// PORT: Java keeps a reference to the action; a posted value must own its data here, so the
/// event keeps the parts of the action that consumers read (as `SpawnExecutedEvent` does).
/// `blaze_remote::upload_manifest` posts it and re-exports it.
// Java: com/google/devtools/build/lib/actions/ActionUploadStartedEvent.java:30 ActionUploadStartedEvent
#[derive(Debug, Clone)]
pub struct ActionUploadStartedEvent {
    action_owner: ActionOwner,
    action_mnemonic: String,
    action_progress_message: Option<String>,
    action_primary_output: Option<ActionInputRef>,
    store: Store,
    digest: Digest,
}

impl ActionUploadStartedEvent {
    /// `ActionUploadStartedEvent.create(action, store, digest)`.
    // Java: com/google/devtools/build/lib/actions/ActionUploadStartedEvent.java:38 ActionUploadStartedEvent.create
    pub fn create(
        action: &dyn ActionExecutionMetadata,
        store: Store,
        digest: Digest,
    ) -> ActionUploadStartedEvent {
        ActionUploadStartedEvent {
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

    /// Returns the store that the resource belongs to.
    pub fn store(&self) -> Store {
        self.store
    }

    /// Returns the digest that uniquely identifies the resource.
    pub fn digest(&self) -> &Digest {
        &self.digest
    }
}

impl Postable for ActionUploadStartedEvent {}
