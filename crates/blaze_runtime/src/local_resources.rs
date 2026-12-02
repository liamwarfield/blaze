//! `LocalHostCapacity` and `LocalHostResource`: the local host's resource capacity (RAM and CPU),
//! detected the way the JVM does on Linux, including cgroup (container) limits.
//!
//! PORT: Java's `ResourceSet` is not ported in this crate; [`LocalResourceSet`] carries the two
//! values the runtime reads (`getMemoryMb`, `getCpuUsage`). The detection and the cached
//! capacity are `blaze_optdefs::common::local_host_capacity` (one class, as in Java).

use blaze_optdefs::common::local_host_capacity;

/// The parts of a `ResourceSet` that describe the local host.
// Java: com/google/devtools/build/lib/actions/ResourceSet.java:42 ResourceSet
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalResourceSet {
    memory_mb: f64,
    cpu_usage: f64,
    local_test_count: i32,
}

impl LocalResourceSet {
    // Java: com/google/devtools/build/lib/actions/ResourceSet.java:59 ResourceSet.create
    pub fn create(memory_mb: f64, cpu_usage: f64, local_test_count: i32) -> LocalResourceSet {
        LocalResourceSet {
            memory_mb,
            cpu_usage,
            local_test_count,
        }
    }

    // Java: com/google/devtools/build/lib/actions/ResourceSet.java:106 ResourceSet.getMemoryMb
    pub fn get_memory_mb(&self) -> f64 {
        self.memory_mb
    }

    // Java: com/google/devtools/build/lib/actions/ResourceSet.java:110 ResourceSet.getCpuUsage
    pub fn get_cpu_usage(&self) -> f64 {
        self.cpu_usage
    }

    // Java: com/google/devtools/build/lib/actions/ResourceSet.java:128 ResourceSet.getLocalTestCount
    pub fn get_local_test_count(&self) -> i32 {
        self.local_test_count
    }
}

/// This class estimates the local host's resource capacity.
///
/// PORT: the one class is `blaze_optdefs::common::local_host_capacity` (the option converters
/// below the runtime read it too); this is its view as a `ResourceSet`.
// Java: com/google/devtools/build/lib/actions/LocalHostCapacity.java:25 LocalHostCapacity
pub struct LocalHostCapacity;

impl LocalHostCapacity {
    // Java: com/google/devtools/build/lib/actions/LocalHostCapacity.java:32 LocalHostCapacity.getLocalHostCapacity
    pub fn get_local_host_capacity() -> LocalResourceSet {
        let capacity = local_host_capacity::get_local_host_capacity();
        // LocalHostResource.DEFAULT_RESOURCES: Integer.MAX_VALUE local tests.
        LocalResourceSet::create(capacity.memory_mb, capacity.cpu_usage, i32::MAX)
    }

    /// Sets the local host capacity to hardcoded values (`None`: the machine's values again).
    // Java: com/google/devtools/build/lib/actions/LocalHostCapacity.java:53 LocalHostCapacity.setLocalHostCapacity
    pub fn set_local_host_capacity(capacity: Option<LocalResourceSet>) {
        local_host_capacity::set_local_host_capacity(capacity.map(|c| {
            local_host_capacity::LocalHostResources {
                memory_mb: c.memory_mb,
                cpu_usage: c.cpu_usage,
            }
        }));
    }
}

pub use local_host_capacity::available_processors;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_local_host_capacity_overrides_and_resets() {
        let fake = LocalResourceSet::create(1024.0, 2.0, i32::MAX);
        LocalHostCapacity::set_local_host_capacity(Some(fake));
        assert_eq!(LocalHostCapacity::get_local_host_capacity(), fake);
        LocalHostCapacity::set_local_host_capacity(None);
        let real = LocalHostCapacity::get_local_host_capacity();
        assert!(real.get_memory_mb() > 0.0);
        assert!(real.get_cpu_usage() >= 1.0);
        assert_eq!(real.get_local_test_count(), i32::MAX);
    }
}
