//! Port of `lib/actions/ActionProgressEvent.java`.
//!
//! PORT: the record lives with the action execution seam (here, as in Java's `lib/actions`)
//! rather than with the other action events in `blaze_sky_exec::events`, because the remote
//! prefetcher (`blaze_remote`) posts it as well (`SpawnProgressEvent.postTo`); `blaze_sky_exec`
//! re-exports it.

use std::fmt;

use blaze_actions::actions::action::ActionRef;
use blaze_events::Postable;

/// Notifications for the progress of an in-flight action.
// Java: com/google/devtools/build/lib/actions/ActionProgressEvent.java:29 ActionProgressEvent
// Java: com/google/devtools/build/lib/actions/ActionProgressEvent.java:38 ActionProgressEvent.create
// (the getters are the public fields; `create` is the struct literal)
#[derive(Clone)]
pub struct ActionProgressEvent {
    /// The metadata of the action being scheduled.
    pub action: ActionRef,
    /// The id that uniquely determines the progress among all progress events within an action.
    pub progress_id: String,
    /// Human readable description of the progress.
    pub progress: String,
    /// Whether the progress reported about is finished already.
    pub finished: bool,
}

impl fmt::Debug for ActionProgressEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ActionProgressEvent")
    }
}

impl Postable for ActionProgressEvent {}
