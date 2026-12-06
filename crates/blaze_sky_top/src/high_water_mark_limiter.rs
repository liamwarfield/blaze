//! Port of `com/google/devtools/build/lib/skyframe/HighWaterMarkLimiter.java`, adapted to Linux
//! process RSS and cgroup v2 memory limits (Blaze has no JVM GC notifications).
//!
//! Periodically samples `/proc/self/statm` during analysis; when RSS exceeds the configured
//! percentage of the effective memory budget (the tightest numeric cgroup v2 `memory.max` along
//! the process's cgroup hierarchy, bounded by `/proc/meminfo` `MemTotal`), drops temporary
//! caches (`SyscallCache`, `native_set_memo`, `arg_depset_memo`) and returns freed allocator
//! pages to the OS via [`blaze_util::trim_allocator`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use blaze_optdefs::command::memory_pressure_options::MemoryPressureOptions;
use blaze_vfs::syscall_cache::SyscallCache;
use parking_lot::{Condvar, Mutex};

/// RAII guard that runs a lightweight [`HighWaterMarkLimiter`] polling thread for the duration
/// of a Skyframe analysis evaluation and stops it immediately on drop.
// Java: com/google/devtools/build/lib/skyframe/HighWaterMarkLimiter.java:43 HighWaterMarkLimiter
pub struct HighWaterMarkGuard {
    stop: Arc<(Mutex<bool>, Condvar)>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl HighWaterMarkGuard {
    /// Starts monitoring memory pressure for `syscall_cache` under `options`.
    /// Returns a no-op guard when `threshold >= 100` or `drops_per_invocation == 0` or the
    /// memory budget cannot be determined.
    // Java: com/google/devtools/build/lib/skyframe/HighWaterMarkLimiter.java:52 HighWaterMarkLimiter.<init>
    pub fn start(
        syscall_cache: Arc<dyn SyscallCache>,
        options: &MemoryPressureOptions,
    ) -> HighWaterMarkGuard {
        let threshold = options.skyframe_high_water_mark_memory_threshold;
        let max_drops = options.skyframe_high_water_mark_minor_gc_drops_per_invocation;
        let Some(budget_bytes) = effective_memory_budget_bytes() else {
            return HighWaterMarkGuard::noop();
        };
        if threshold <= 0 || threshold >= 100 || max_drops <= 0 || budget_bytes == 0 {
            return HighWaterMarkGuard::noop();
        }
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let stop_bg = Arc::clone(&stop);
        let handle = std::thread::Builder::new()
            .name("high-water-mark-limiter".to_owned())
            .spawn(move || {
                monitor_loop(
                    stop_bg,
                    syscall_cache,
                    budget_bytes,
                    threshold as u64,
                    max_drops,
                );
            })
            .ok();
        HighWaterMarkGuard {
            stop,
            thread: handle,
        }
    }

    fn noop() -> HighWaterMarkGuard {
        HighWaterMarkGuard {
            stop: Arc::new((Mutex::new(true), Condvar::new())),
            thread: None,
        }
    }
}

impl Drop for HighWaterMarkGuard {
    fn drop(&mut self) {
        let (lock, cv) = &*self.stop;
        *lock.lock() = true;
        cv.notify_all();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

/// Drops unnecessary temporary caches and asks the allocator to purge freed pages back to the OS.
// Java: com/google/devtools/build/lib/skyframe/HighWaterMarkLimiter.java:97 HighWaterMarkLimiter.handle
// Java: com/google/devtools/build/lib/skyframe/SkyframeExecutor.java:4408 SkyframeExecutor.dropUnnecessaryTemporarySkyframeState
pub fn drop_unnecessary_temporary_state(syscall_cache: &dyn SyscallCache) {
    static DROPPING: AtomicBool = AtomicBool::new(false);
    if DROPPING
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    syscall_cache.clear();
    blaze_analysis::rule::depsets::clear_native_set_memo();
    blaze_actions::analysis::starlark::args::clear_arg_depset_memo();
    blaze_util::trim_allocator();
    DROPPING.store(false, Ordering::Release);
}

fn monitor_loop(
    stop: Arc<(Mutex<bool>, Condvar)>,
    syscall_cache: Arc<dyn SyscallCache>,
    budget_bytes: u64,
    threshold_pct: u64,
    mut drops_remaining: i32,
) {
    const POLL_INTERVAL: Duration = Duration::from_secs(1);
    const MIN_DROP_INTERVAL: Duration = Duration::from_secs(5);
    let mut last_drop: Option<Instant> = None;

    let (lock, cv) = &*stop;
    loop {
        {
            let mut stopped = lock.lock();
            if *stopped {
                return;
            }
            let _ = cv.wait_for(&mut stopped, POLL_INTERVAL);
            if *stopped {
                return;
            }
        }
        if drops_remaining <= 0 {
            return;
        }
        let Some(rss_bytes) = current_rss_bytes() else {
            return;
        };
        let actual_pct = (rss_bytes.saturating_mul(100)) / budget_bytes;
        if actual_pct < threshold_pct {
            continue;
        }
        if let Some(prev) = last_drop
            && prev.elapsed() < MIN_DROP_INTERVAL
        {
            continue;
        }
        drops_remaining -= 1;
        last_drop = Some(Instant::now());
        blaze_util::server_logger::info(
            "com.google.devtools.build.lib.skyframe.HighWaterMarkLimiter",
            "handle",
            &format!(
                "Dropping unnecessary temporary state in response to memory pressure. actual={actual_pct} threshold={threshold_pct} dropsRemaining={drops_remaining}"
            ),
        );
        drop_unnecessary_temporary_state(syscall_cache.as_ref());
    }
}

/// Current process resident set size in bytes from `/proc/self/statm`.
fn current_rss_bytes() -> Option<u64> {
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    let rss_pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    // SAFETY: `sysconf(_SC_PAGESIZE)` is a standard POSIX query with no preconditions.
    let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if page_size <= 0 {
        return None;
    }
    Some(rss_pages.saturating_mul(page_size as u64))
}

/// Effective memory budget in bytes: minimum of `/proc/meminfo` `MemTotal` and every numeric
/// cgroup v2 `memory.max` ancestor limit.
fn effective_memory_budget_bytes() -> Option<u64> {
    let mem_total = read_mem_total_bytes();
    let cgroup_max = read_cgroup_v2_memory_max();
    match (mem_total, cgroup_max) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn read_mem_total_bytes() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb.saturating_mul(1024));
        }
    }
    None
}

fn read_cgroup_v2_memory_max() -> Option<u64> {
    let cgroup = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let rel_path = cgroup
        .lines()
        .find_map(|line| line.strip_prefix("0::"))?
        .trim();
    let mut best: Option<u64> = None;
    let mut cur = std::path::PathBuf::from("/sys/fs/cgroup");
    if let Some(stripped) = rel_path.strip_prefix('/')
        && !stripped.is_empty()
    {
        cur.push(stripped);
    }
    loop {
        if let Ok(val) = std::fs::read_to_string(cur.join("memory.max"))
            && let Ok(bytes) = val.trim().parse::<u64>()
        {
            best = Some(best.map_or(bytes, |b| b.min(bytes)));
        }
        if cur == std::path::Path::new("/sys/fs/cgroup") || !cur.pop() {
            break;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_current_rss_and_budget_on_linux() {
        assert!(current_rss_bytes().is_some_and(|b| b > 0));
        assert!(effective_memory_budget_bytes().is_some_and(|b| b > 0));
    }

    #[test]
    fn high_water_mark_guard_starts_and_stops_cleanly() {
        let cache: Arc<dyn SyscallCache> =
            Arc::new(blaze_vfs::syscall_cache::DefaultSyscallCache::new());
        let opts = MemoryPressureOptions::default();
        let guard = HighWaterMarkGuard::start(cache, &opts);
        drop(guard);
    }
}
