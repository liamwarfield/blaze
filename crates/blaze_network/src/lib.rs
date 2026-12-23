//! Port of `src/main/java/com/google/devtools/build/lib/network/` (the `connectivity_status`
//! target): the connectivity status of a service and the interface that provides it.
//! `NoOpConnectivityModule` (the `noop_connectivity` target, which needs the runtime) is in
//! blaze_runtime's `bazel_modules`.

pub mod connectivity_status;
pub mod connectivity_status_provider;

pub use connectivity_status::{ConnectivityStatus, Status};
pub use connectivity_status_provider::ConnectivityStatusProvider;
