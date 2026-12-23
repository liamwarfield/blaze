//! What gives a service (the Build Event Service upload) its connectivity status.

use crate::ConnectivityStatus;

// Java: com/google/devtools/build/lib/network/ConnectivityStatusProvider.java:21 ConnectivityStatusProvider
pub trait ConnectivityStatusProvider: Send + Sync {
    /// The current connectivity status of `service`.
    // Java: com/google/devtools/build/lib/network/ConnectivityStatusProvider.java:23 ConnectivityStatusProvider.getStatus
    fn get_status(&self, service: &str) -> ConnectivityStatus;
}
