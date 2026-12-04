//! Port of `com/google/devtools/build/lib/actions/LocalHostCapacity.java` and
//! `LocalHostResource.java`: the local machine's CPU and RAM, detected as the JDK does on Linux
//! (cgroup limits included). The one copy of the class: `ResourceConverter`, the runtime
//! (`blaze_runtime::local_resources`) and the resource manager read it.
//!
//! PORT: Java recomputes (and logs) after `setLocalHostCapacity(null)`; here the machine's
//! value is computed once per process.

use std::cell::Cell;
use std::sync::OnceLock;

/// The two `ResourceSet` fields `ResourceConverter` reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalHostResources {
    /// `ResourceSet.getMemoryMb()`.
    pub memory_mb: f64,
    /// `ResourceSet.getCpuUsage()`.
    pub cpu_usage: f64,
}

/// The local host's resource capacity: the value set by [`set_local_host_capacity`], else the
/// machine's, computed (and logged) once.
// Java: com/google/devtools/build/lib/actions/LocalHostCapacity.java:32 LocalHostCapacity.getLocalHostCapacity
pub fn get_local_host_capacity() -> LocalHostResources {
    if let Some(capacity) = OVERRIDE.with(Cell::get) {
        return capacity;
    }
    static CAPACITY: OnceLock<LocalHostResources> = OnceLock::new();
    *CAPACITY.get_or_init(get_new_local_host_capacity)
}

// Java: com/google/devtools/build/lib/actions/LocalHostCapacity.java:39 LocalHostCapacity.getNewLocalHostCapacity
fn get_new_local_host_capacity() -> LocalHostResources {
    let local_resources = LocalHostResource::get();
    // PORT: Java's %.1f rounds HALF_UP, Rust's {:.1} half to even; CPU counts are whole
    // numbers, so the two agree.
    blaze_util::server_logger::info(
        "com.google.devtools.build.lib.actions.LocalHostCapacity",
        "getNewLocalHostCapacity",
        &format!(
            "Determined local resources: RAM={}MB, CPU={:.1}",
            local_resources.memory_mb as i32, local_resources.cpu_usage
        ),
    );
    local_resources
}

thread_local! {
    static OVERRIDE: Cell<Option<LocalHostResources>> = const { Cell::new(None) };
}

// Java: com/google/devtools/build/lib/actions/LocalHostCapacity.java:53 LocalHostCapacity.setLocalHostCapacity
/// Sets the local host capacity to hardcoded values (`None`: use the machine-specific values
/// again).
// PORT: Java's override is a process-wide static; it is per thread here so that tests running in
// parallel do not see each other's values.
pub fn set_local_host_capacity(capacity: Option<LocalHostResources>) {
    OVERRIDE.with(|o| o.set(capacity));
}

/// This class computes the local host's resource capacity.
// Java: com/google/devtools/build/lib/actions/LocalHostResource.java:21 LocalHostResource
struct LocalHostResource;

impl LocalHostResource {
    /// The memory and CPU of `DEFAULT_RESOURCES` (its local test count is `Integer.MAX_VALUE`).
    // Java: com/google/devtools/build/lib/actions/LocalHostResource.java:36 LocalHostResource.get
    fn get() -> LocalHostResources {
        // Java: com/google/devtools/build/lib/actions/LocalHostResource.java:23 LocalHostResource.DEFAULT_RESOURCES
        static DEFAULT_RESOURCES: OnceLock<LocalHostResources> = OnceLock::new();
        *DEFAULT_RESOURCES.get_or_init(|| {
            LocalHostResources {
                // Only com.sun.management.OperatingSystemMXBean provides the total physical
                // memory size. This bean is container-aware as of JDK 14.
                memory_mb: get_total_physical_memory_size() as f64 / (1024.0 * 1024.0),
                // As of JDK 11, availableProcessors is aware of cgroups as commonly used by
                // containers.
                cpu_usage: available_processors() as f64,
            }
        })
    }
}

/// `com.sun.management.OperatingSystemMXBean.getTotalPhysicalMemorySize()` on Linux (JDK 25,
/// `OperatingSystemImpl.getTotalMemorySize`): the container memory limit the JDK reads from
/// cgroup v1 or v2 when there is one and it is lower than the host's memory, else the host's
/// memory (`sysconf(_SC_PHYS_PAGES) * sysconf(_SC_PAGESIZE)`).
// Java (JDK): jdk.management/unix/classes/com/sun/management/internal/OperatingSystemImpl.java OperatingSystemImpl.getTotalMemorySize
fn get_total_physical_memory_size() -> i64 {
    super::container::get_total_memory_size(&super::container::Fs::host(), host_physical_memory())
}

/// `getTotalMemorySize0()` / `os::Linux::physical_memory()`.
fn host_physical_memory() -> i64 {
    // SAFETY: sysconf has no preconditions.
    unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) as i64 * libc::sysconf(libc::_SC_PAGESIZE) as i64 }
}

/// `Runtime.availableProcessors()` on Linux: HotSpot's `os::active_processor_count()` with
/// container support (JDK 25): the cgroup v1 or v2 CPU quota along the process's cgroup
/// hierarchy when the JVM counts as containerized, else the CPUs in the affinity mask.
// Java (JDK): hotspot/os/linux/os_linux.cpp os::active_processor_count
pub fn available_processors() -> i32 {
    let host = super::container::HostInfo {
        active_processor_count: host_active_processor_count(),
        physical_memory: host_physical_memory() as u64,
    };
    super::container::active_processor_count(
        &super::container::Fs::host(),
        super::container::sys_fs_cgroup_is_v2(),
        &host,
    )
}

/// `os::Linux::active_processor_count()` (`get_active_processor_count`): the CPUs in this
/// process's affinity mask, sized for the configured processors (`CPU_ALLOC` past
/// `CPU_SETSIZE`), or the online processors when `sched_getaffinity` fails.
// Java (JDK): hotspot/os/linux/os_linux.cpp get_active_processor_count
fn host_active_processor_count() -> i32 {
    // os::processor_count(): the configured processors.
    // SAFETY: sysconf has no preconditions.
    let configured_cpus = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_CONF) }.max(1) as usize;
    let setsize = libc::CPU_SETSIZE as usize;
    // CPU_ALLOC(configured_cpus) when configured_cpus >= CPU_SETSIZE, else a cpu_set_t.
    let bits = if configured_cpus >= setsize {
        configured_cpus
    } else {
        setsize
    };
    let words = bits.div_ceil(64);
    let mut mask = vec![0u64; words];
    // SAFETY: the buffer holds `words * 8` bytes, which sched_getaffinity may write.
    let rc = unsafe {
        libc::sched_getaffinity(0, words * 8, mask.as_mut_ptr().cast::<libc::cpu_set_t>())
    };
    if rc == 0 {
        mask.iter().map(|w| w.count_ones() as i32).sum()
    } else {
        // SAFETY: sysconf has no preconditions.
        unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) as i32 }
    }
}

/// Runs `f` with the local host capacity set to `(memory_mb, cpu_usage)` (Java tests call
/// `LocalHostCapacity.setLocalHostCapacity` before and `setLocalHostCapacity(null)` after).
#[cfg(test)]
pub(crate) fn with_local_host_capacity<R>(capacity: (f64, f64), f: impl FnOnce() -> R) -> R {
    set_local_host_capacity(Some(LocalHostResources {
        memory_mb: capacity.0,
        cpu_usage: capacity.1,
    }));
    let r = f();
    set_local_host_capacity(None);
    r
}
