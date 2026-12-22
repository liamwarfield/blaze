//! `PackageOverheadEstimator` (Java `packages/PackageOverheadEstimator.java`).

use std::sync::Arc;
use std::sync::LazyLock;

use parking_lot::RwLock;

use crate::package::packageoid::Packageoid;

/// Estimates "package overhead", which is a rough approximation of the memory and general
/// accounting costs associated with a loaded package or package piece.
///
/// Estimates are not intended to be perfect but should be reproducible. Some things may be
/// over-accounted, some things under, with the expectation that it all comes out roughly even in
/// the end.
// Java: com/google/devtools/build/lib/packages/PackageOverheadEstimator.java:26 PackageOverheadEstimator
pub trait PackageOverheadEstimator: Send + Sync {
    /// Returns the estimated package overhead, or empty if not calculated.
    // Java: com/google/devtools/build/lib/packages/PackageOverheadEstimator.java:31 PackageOverheadEstimator.estimatePackageOverhead
    fn estimate_package_overhead(&self, pkg: &Packageoid) -> Option<i64>;
}

/// The estimator of `NOOP_ESTIMATOR`: never calculates.
struct NoopEstimator;

impl PackageOverheadEstimator for NoopEstimator {
    fn estimate_package_overhead(&self, _pkg: &Packageoid) -> Option<i64> {
        None
    }
}

// Java: com/google/devtools/build/lib/packages/PackageOverheadEstimator.java:28 PackageOverheadEstimator.NOOP_ESTIMATOR
pub static NOOP_ESTIMATOR: LazyLock<Arc<dyn PackageOverheadEstimator>> =
    LazyLock::new(|| Arc::new(NoopEstimator));

/// The server's estimator, which `BlazeRuntime` computes once from its modules.
///
/// PORT: Java's runtime passes it to the one `PackageFactory` it builds; the port's package
/// factories are built per command, so the runtime's estimator is the process's (as the package
/// loading listener, `package_loading_listener.rs`).
static ESTIMATOR: RwLock<Option<Arc<dyn PackageOverheadEstimator>>> = RwLock::new(None);

/// Sets the server's estimator (`BlazeRuntime.getPackageOverheadEstimator(modules)`).
// Java: com/google/devtools/build/lib/runtime/BlazeRuntime.java:1737 BlazeRuntime.Builder.build
pub fn set_package_overhead_estimator(estimator: Arc<dyn PackageOverheadEstimator>) {
    *ESTIMATOR.write() = Some(estimator);
}

/// The server's estimator, `NOOP_ESTIMATOR` when no runtime set one (tests, tools).
pub fn package_overhead_estimator() -> Arc<dyn PackageOverheadEstimator> {
    ESTIMATOR
        .read()
        .clone()
        .unwrap_or_else(|| NOOP_ESTIMATOR.clone())
}
