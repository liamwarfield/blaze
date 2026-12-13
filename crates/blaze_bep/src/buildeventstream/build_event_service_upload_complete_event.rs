//! `BuildEventServiceUploadCompleteEvent`.

use std::time::Duration;

use blaze_events::Postable;

/// An event signalling that the Build Event Service upload has completed: the time
/// `waitForBuildEventTransportsToClose` waited for the transports to close.
// Java: com/google/devtools/build/lib/buildeventstream/BuildEventServiceUploadCompleteEvent.java:20 BuildEventServiceUploadCompleteEvent
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildEventServiceUploadCompleteEvent {
    duration: Duration,
}

impl BuildEventServiceUploadCompleteEvent {
    // Java: com/google/devtools/build/lib/buildeventstream/BuildEventServiceUploadCompleteEvent.java:20 BuildEventServiceUploadCompleteEvent.<init>
    pub fn new(duration: Duration) -> Self {
        BuildEventServiceUploadCompleteEvent { duration }
    }

    // Java: com/google/devtools/build/lib/buildeventstream/BuildEventServiceUploadCompleteEvent.java:20 BuildEventServiceUploadCompleteEvent.duration
    pub fn duration(&self) -> Duration {
        self.duration
    }
}

impl Postable for BuildEventServiceUploadCompleteEvent {}
