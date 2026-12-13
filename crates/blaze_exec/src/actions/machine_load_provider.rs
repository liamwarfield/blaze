//! Port of `lib/actions/MachineLoadProvider.java`.

use std::fmt;
use std::sync::{Arc, OnceLock};

/// A provider that collects the load of a machine for the resource manager.
///
/// PORT: Java's class (which the tests mock) is a trait here; [`instance`] is its singleton.
// Java: com/google/devtools/build/lib/actions/MachineLoadProvider.java:20 MachineLoadProvider
pub trait MachineLoadProvider: Send + Sync + fmt::Debug {
    /// Returns "recent" CPU load of the machine as number between 0 and number of cores.
    // Java: com/google/devtools/build/lib/actions/MachineLoadProvider.java:38 MachineLoadProvider.getCurrentCpuUsage
    fn get_current_cpu_usage(&self) -> f64;
}

/// The singleton's provider: `osBean.getCpuLoad() * Runtime.getRuntime().availableProcessors()`.
// Java: com/google/devtools/build/lib/actions/MachineLoadProvider.java:20 MachineLoadProvider
#[derive(Debug)]
struct OsBeanMachineLoadProvider;

impl MachineLoadProvider for OsBeanMachineLoadProvider {
    // Java: com/google/devtools/build/lib/actions/MachineLoadProvider.java:38 MachineLoadProvider.getCurrentCpuUsage
    fn get_current_cpu_usage(&self) -> f64 {
        // PORT: not applicable (root, 2026-12-12, jdk-internal). `OperatingSystemMXBean
        // .getCpuLoad()` is the JDK's reading (its cgroup CPU metrics and native /proc/stat tick
        // arithmetic; `docs/not-ported.md`). Blaze never enables CPU load scheduling:
        // `configure_resource_manager` warns about the flag and schedules as without it, so the
        // resource manager never asks for a load.
        unreachable!(
            "OperatingSystemMXBean.getCpuLoad is not ported (jdk-internal): CPU load scheduling is \
             never enabled in Blaze"
        )
    }
}

/// Returns singleton instance of the machine load provider.
// Java: com/google/devtools/build/lib/actions/MachineLoadProvider.java:31 MachineLoadProvider.instance
pub fn instance() -> Arc<dyn MachineLoadProvider> {
    static INSTANCE: OnceLock<Arc<dyn MachineLoadProvider>> = OnceLock::new();
    INSTANCE
        .get_or_init(|| Arc::new(OsBeanMachineLoadProvider))
        .clone()
}
