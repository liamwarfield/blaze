//! `LocalHostCapacity`: the local host's resource capacity (RAM and CPU), detected the way the
//! JVM does on Linux, including cgroup (container) limits.
//!
//! The detection and the cached capacity are `blaze_optdefs::common::local_host_capacity` (one
//! class, as in Java; the option converters below the runtime read it too); this is its view as
//! a `ResourceSet` (blaze_exec's port of the Java class).

use blaze_exec::actions::resource_set::ResourceSet;
use blaze_optdefs::common::local_host_capacity;

/// This class estimates the local host's resource capacity.
// Java: com/google/devtools/build/lib/actions/LocalHostCapacity.java:25 LocalHostCapacity
pub struct LocalHostCapacity;

impl LocalHostCapacity {
    // Java: com/google/devtools/build/lib/actions/LocalHostCapacity.java:32 LocalHostCapacity.getLocalHostCapacity
    pub fn get_local_host_capacity() -> ResourceSet {
        let capacity = local_host_capacity::get_local_host_capacity();
        // LocalHostResource.DEFAULT_RESOURCES: Integer.MAX_VALUE local tests.
        ResourceSet::create(capacity.memory_mb, capacity.cpu_usage, i32::MAX)
    }

    /// Sets the local host capacity to hardcoded values (`None`: the machine's values again).
    // Java: com/google/devtools/build/lib/actions/LocalHostCapacity.java:53 LocalHostCapacity.setLocalHostCapacity
    pub fn set_local_host_capacity(capacity: Option<&ResourceSet>) {
        local_host_capacity::set_local_host_capacity(capacity.map(|c| {
            local_host_capacity::LocalHostResources {
                memory_mb: c.get_memory_mb(),
                cpu_usage: c.get_cpu_usage(),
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
        let fake = ResourceSet::create(1024.0, 2.0, i32::MAX);
        LocalHostCapacity::set_local_host_capacity(Some(&fake));
        assert_eq!(LocalHostCapacity::get_local_host_capacity(), fake);
        LocalHostCapacity::set_local_host_capacity(None);
        let real = LocalHostCapacity::get_local_host_capacity();
        assert!(real.get_memory_mb() > 0.0);
        assert!(real.get_cpu_usage() >= 1.0);
        assert_eq!(real.get_local_test_count(), i32::MAX);
    }
}
