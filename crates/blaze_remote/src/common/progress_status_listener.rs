//! Port of `lib/remote/common/ProgressStatusListener.java`. The `SpawnProgressEvent` it
//! receives is `blaze_exec`'s, re-exported here.

use std::sync::Arc;

pub use blaze_exec::exec::spawn_progress_event::SpawnProgressEvent;

/// An interface that is used to receive `ProgressStatus` updates during spawn execution.
///
/// Java's `@FunctionalInterface`: every `Fn(SpawnProgressEvent) + Send + Sync` is a listener.
// Java: com/google/devtools/build/lib/remote/common/ProgressStatusListener.java:21 ProgressStatusListener
pub trait ProgressStatusListener: Send + Sync {
    /// `onProgressStatus(progress)`.
    // Java: com/google/devtools/build/lib/remote/common/ProgressStatusListener.java:23 ProgressStatusListener.onProgressStatus
    fn on_progress_status(&self, progress: SpawnProgressEvent);
}

impl<F> ProgressStatusListener for F
where
    F: Fn(SpawnProgressEvent) + Send + Sync,
{
    fn on_progress_status(&self, progress: SpawnProgressEvent) {
        self(progress)
    }
}

/// A `ProgressStatusListener` that does nothing (`ProgressStatusListener.NO_ACTION`).
// Java: com/google/devtools/build/lib/remote/common/ProgressStatusListener.java:26 ProgressStatusListener.NO_ACTION
pub fn no_action() -> Arc<dyn ProgressStatusListener> {
    Arc::new(|_progress: SpawnProgressEvent| {
        // Intentionally left empty
    })
}
