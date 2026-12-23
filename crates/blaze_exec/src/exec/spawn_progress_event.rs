//! Port of `lib/exec/SpawnProgressEvent.java`.

use blaze_actions::actions::action::ActionRef;
use blaze_events::ExtendedEventHandler;
use std::sync::Arc;

use crate::actions::action_progress_event::ActionProgressEvent;

/// The `SpawnRunner` is making some progress.
// Java: com/google/devtools/build/lib/exec/SpawnProgressEvent.java:32 SpawnProgressEvent
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpawnProgressEvent {
    /// The id that uniquely determines the progress among all progress events for this spawn.
    pub progress_id: String,
    /// Human readable description of the progress.
    pub progress: String,
    /// Whether the progress reported about is finished already.
    pub finished: bool,
}

impl SpawnProgressEvent {
    /// `SpawnProgressEvent.create(resourceId, progress, finished)`.
    // Java: com/google/devtools/build/lib/exec/SpawnProgressEvent.java:39 SpawnProgressEvent.create
    pub fn create(resource_id: &str, progress: &str, finished: bool) -> SpawnProgressEvent {
        SpawnProgressEvent {
            progress_id: resource_id.to_string(),
            progress: progress.to_string(),
            finished,
        }
    }

    /// `progressId()`.
    pub fn progress_id(&self) -> &str {
        &self.progress_id
    }

    /// `progress()`.
    pub fn progress(&self) -> &str {
        &self.progress
    }

    /// `finished()`.
    pub fn finished(&self) -> bool {
        self.finished
    }

    /// `postTo(eventHandler, action)`: posts the `ActionProgressEvent` of this progress for
    /// `action`.
    ///
    /// PORT: Java's `action` is an `ActionExecutionMetadata`; the posted event holds the action
    /// itself (`ActionRef`), as the other action events of the progress bar do.
    // Java: com/google/devtools/build/lib/exec/SpawnProgressEvent.java:44 SpawnProgressEvent.postTo
    pub fn post_to(&self, event_handler: &dyn ExtendedEventHandler, action: ActionRef) {
        event_handler.post(Arc::new(ActionProgressEvent {
            action,
            progress_id: self.progress_id.clone(),
            progress: self.progress.clone(),
            finished: self.finished,
        }));
    }
}
