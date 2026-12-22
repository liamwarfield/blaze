//! Blaze's stand-in for `com/google/devtools/build/lib/skyframe/HighWaterMarkLimiter.java`
//! (registered by `MemoryPressureModule.beforeCommand`, MemoryPressureModule.java:44-55).
//!
//! PORT: no Java counterpart in the trigger (Java: MemoryPressureEvent after a GC; here: RSS
//! against MemTotal / cgroup memory.max), performance, c44eaf05. Blaze has no garbage collector
//! to report tenured-space use after a collection, so a thread samples `/proc/self/statm` once a
//! second during analysis (at most one drop per five seconds) and takes the resident set as a
//! percentage of the tightest numeric cgroup v2 `memory.max` along the process's cgroup path,
//! bounded by `/proc/meminfo` `MemTotal`. Each sample is handled as Java handles a minor-GC
//! event ([`DropDecider`]): `--skyframe_high_water_mark_threshold` is the percentage (Java drops
//! when `actual >= threshold`, so a threshold above 100 never drops and 100 drops only when the
//! resident set reaches the whole budget), and `--skyframe_high_water_mark_minor_gc_drops_per_invocation`
//! is the number of drops per invocation. There are no full-GC events, so
//! `--skyframe_high_water_mark_full_gc_drops_per_invocation` has no effect here.
//!
//! `populateStats` (HighWaterMarkLimiter.java:102): Java's `MemoryPressureModule.afterCommand`
//! (and `onCrash`) builds a `MemoryPressureStats` with `minor_gc_drops` and `full_gc_drops` and
//! posts it on the command's event bus (MemoryPressureModule.java:76-87); nothing subscribes to
//! it at the pin (no BEP field, no log line), so nothing is reported, with or without a GC event
//! (a run without one posts zero drops). Blaze reports nothing either.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use blaze_optdefs::command::memory_pressure_options::MemoryPressureOptions;
use blaze_vfs::syscall_cache::SyscallCache;
use parking_lot::{Condvar, Mutex};

/// RAII guard that runs the memory-pressure sampling thread for the duration of a Skyframe
/// analysis evaluation and stops it immediately on drop.
// PORT: no Java counterpart (performance, c44eaf05); see the module comment.
pub struct HighWaterMarkGuard {
    stop: Arc<(Mutex<bool>, Condvar)>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl HighWaterMarkGuard {
    /// Starts sampling memory pressure under the command's `options`. Returns a no-op guard when
    /// no drop can happen (`--skyframe_high_water_mark_minor_gc_drops_per_invocation=0`, or a
    /// threshold above 100) or the memory budget cannot be determined.
    // PORT: no Java counterpart in the trigger (Java: MemoryPressureEvent after a GC; here: RSS
    // against MemTotal / cgroup memory.max), performance, c44eaf05.
    pub fn start(
        skyframe_executor: Arc<crate::skyframe_executor::SkyframeExecutorDropperReceiver>,
        syscall_cache: Arc<dyn SyscallCache>,
        options: &MemoryPressureOptions,
    ) -> HighWaterMarkGuard {
        let decider = DropDecider::new(options);
        if !decider.can_drop() {
            return HighWaterMarkGuard::noop();
        }
        let Some(budget_bytes) = effective_memory_budget_bytes().filter(|b| *b > 0) else {
            return HighWaterMarkGuard::noop();
        };
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let stop_bg = Arc::clone(&stop);
        let handle = std::thread::Builder::new()
            .name("high-water-mark-limiter".to_owned())
            .spawn(move || {
                monitor_loop(
                    stop_bg,
                    skyframe_executor,
                    syscall_cache,
                    budget_bytes,
                    decider,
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

/// The decision of Java `HighWaterMarkLimiter.handle` for a minor-GC event, one per sample.
// Java: com/google/devtools/build/lib/skyframe/HighWaterMarkLimiter.java:62 HighWaterMarkLimiter.handle
// (the `else` branch, :85-94; the full-GC branch has no counterpart, see the module comment)
#[derive(Debug, Clone)]
pub struct DropDecider {
    threshold: i32,
    minor_gc_drops_remaining: i32,
}

impl DropDecider {
    // Java: com/google/devtools/build/lib/skyframe/HighWaterMarkLimiter.java:52 HighWaterMarkLimiter.<init>
    // (`minorGcDropsRemaining`; `fullGcDropsRemaining` has no use here)
    pub fn new(options: &MemoryPressureOptions) -> DropDecider {
        DropDecider {
            threshold: options.skyframe_high_water_mark_memory_threshold,
            minor_gc_drops_remaining: options
                .skyframe_high_water_mark_minor_gc_drops_per_invocation,
        }
    }

    /// Whether any sample can still lead to a drop (`actual` is at most 100).
    // PORT: no Java counterpart (performance, c44eaf05): lets the guard skip its thread.
    fn can_drop(&self) -> bool {
        self.minor_gc_drops_remaining > 0 && self.threshold <= 100
    }

    /// For a sample of `actual` percent: `Some(minorGcDropsRemaining)` after counting a drop
    /// that is to happen now, `None` when nothing is dropped.
    pub fn handle(&mut self, actual: i32) -> Option<i32> {
        if actual < self.threshold {
            return None;
        }
        if self.minor_gc_drops_remaining == 0 {
            return None;
        }
        self.minor_gc_drops_remaining -= 1;
        Some(self.minor_gc_drops_remaining)
    }
}

/// The second half of the sampling thread's drop, in the middle of analysis: Java's
/// `syscallCache.clear();` of `HighWaterMarkLimiter.handle` (HighWaterMarkLimiter.java:98). The
/// first half, `skyframeExecutor.dropUnnecessaryTemporarySkyframeState()` (:97), drops the
/// SkyKeyComputeState of the evaluation in progress; the sampling thread calls it just before
/// this (`SkyframeExecutorDropperReceiver::drop_unnecessary_temporary_skyframe_state`).
///
/// It does not clear state that carries identity: the memo of native sets
/// (`blaze_analysis::rule::depsets`, one `NestedSet` gives one depset node, Depset.java:180)
/// holds its depsets weakly and lives as long as they do (review N-1b), and the memo of Args
/// depsets (`blaze_actions` args.rs, one depset gives one `NestedSet`) is released when the
/// command's arena ends (`blaze_util::build_arena::end_command`); clearing either earlier would
/// give a second node for a set already
/// converted (`dep_a.files == dep_b.files` false where Java says true; NestedSet.java:233-246
/// dedups by children-array identity), also after analysis: `cquery --output=starlark` converts
/// providers' sets once analysis is over (review N-1).
// PORT: no Java counterpart (performance, c44eaf05): Java's `syscallCache.clear()` plus the
// allocator trim.
pub fn drop_unnecessary_temporary_state(syscall_cache: &dyn SyscallCache) {
    static DROPPING: AtomicBool = AtomicBool::new(false);
    if DROPPING
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        return;
    }
    syscall_cache.clear();
    // PORT: no Java counterpart (performance, c44eaf05): returns the allocator's free pages to
    // the OS; Java's garbage collector does its own.
    blaze_util::trim_allocator();
    DROPPING.store(false, Ordering::Release);
}

/// The drop once analysis has finished (before conflict checking allocates its action graph).
/// It keeps the two conversion memos, which carry identity (see
/// [`drop_unnecessary_temporary_state`]).
// PORT: no Java counterpart (performance, c44eaf05): only the syscall cache and the allocator
// trim of `drop_unnecessary_temporary_state`; the memos are not cleared here (root's rulings on
// reviews N-1 and N-1b, 2026-12-12).
pub fn drop_temporary_state_after_analysis(syscall_cache: &dyn SyscallCache) {
    drop_unnecessary_temporary_state(syscall_cache);
}

fn monitor_loop(
    stop: Arc<(Mutex<bool>, Condvar)>,
    skyframe_executor: Arc<crate::skyframe_executor::SkyframeExecutorDropperReceiver>,
    syscall_cache: Arc<dyn SyscallCache>,
    budget_bytes: u64,
    mut decider: DropDecider,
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
        if !decider.can_drop() {
            return;
        }
        let Some(rss_bytes) = current_rss_bytes() else {
            return;
        };
        if let Some(prev) = last_drop
            && prev.elapsed() < MIN_DROP_INTERVAL
        {
            continue;
        }
        let actual =
            i32::try_from(rss_bytes.saturating_mul(100) / budget_bytes).unwrap_or(i32::MAX);
        let threshold = decider.threshold;
        let Some(drops_remaining) = decider.handle(actual) else {
            continue;
        };
        last_drop = Some(Instant::now());
        // PORT: no Java counterpart in the trigger (Java: MemoryPressureEvent after a GC; here:
        // RSS against MemTotal / cgroup memory.max), performance, c44eaf05. The java.log text is
        // Blaze's own, not Java's: Java's lines (:79-83, :89-93) say "in response to minor GC
        // and memory pressure" (or "full GC"), and the trigger here is not a GC.
        blaze_util::server_logger::info(
            "com.google.devtools.build.lib.skyframe.HighWaterMarkLimiter",
            "handle",
            &format!(
                "Dropping unnecessary temporary state in response to memory pressure (resident \
                 set against the memory budget). actual={actual} threshold={threshold} \
                 dropsRemaining={drops_remaining}"
            ),
        );
        // Java: com/google/devtools/build/lib/skyframe/HighWaterMarkLimiter.java:97 HighWaterMarkLimiter.handle
        skyframe_executor.drop_unnecessary_temporary_skyframe_state();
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

    fn options(args: &[&str]) -> MemoryPressureOptions {
        blaze_options::Options::<MemoryPressureOptions>::parse(args)
            .expect("valid options")
            .into_options()
    }

    #[test]
    fn reads_current_rss_and_budget_on_linux() {
        assert!(current_rss_bytes().is_some_and(|b| b > 0));
        assert!(effective_memory_budget_bytes().is_some_and(|b| b > 0));
    }

    #[test]
    fn high_water_mark_guard_starts_and_stops_cleanly() {
        let cache: Arc<dyn SyscallCache> =
            Arc::new(blaze_vfs::syscall_cache::DefaultSyscallCache::new());
        let guard = HighWaterMarkGuard::start(
            Arc::new(crate::skyframe_executor::SkyframeExecutorDropperReceiver::default()),
            cache,
            &MemoryPressureOptions::default(),
        );
        drop(guard);
    }

    // Not a Java test: the executor's receiver (SkyframeExecutor.java:4389-4410) keeps the
    // dropper of the evaluation in progress, drops through it on request and once more when the
    // evaluation finishes, and drops nothing afterwards.
    #[test]
    fn executor_receiver_drops_the_state_of_the_evaluation_in_progress() {
        use blaze_skyframe::{
            UnnecessaryTemporaryStateDropper, UnnecessaryTemporaryStateDropperReceiver,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Counting(AtomicUsize);
        impl UnnecessaryTemporaryStateDropper for Counting {
            fn drop_state(&self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let receiver = crate::skyframe_executor::SkyframeExecutorDropperReceiver::default();
        receiver.drop_unnecessary_temporary_skyframe_state();
        let dropper = Arc::new(Counting(AtomicUsize::new(0)));
        receiver.on_evaluation_started(dropper.clone());
        receiver.drop_unnecessary_temporary_skyframe_state();
        assert_eq!(dropper.0.load(Ordering::SeqCst), 1);
        receiver.on_evaluation_finished();
        assert_eq!(dropper.0.load(Ordering::SeqCst), 2);
        receiver.drop_unnecessary_temporary_skyframe_state();
        assert_eq!(dropper.0.load(Ordering::SeqCst), 2);
    }

    const INTEGER_MAX_VALUE: &str = "2147483647";

    /// Java `createOptions(threshold, minorGcDropLimit, fullGcDropLimit)`.
    fn create_options(
        threshold: i32,
        minor_gc_drop_limit: &str,
        full_gc_drop_limit: &str,
    ) -> DropDecider {
        DropDecider::new(&options(&[
            &format!("--skyframe_high_water_mark_threshold={threshold}"),
            &format!(
                "--skyframe_high_water_mark_minor_gc_drops_per_invocation={minor_gc_drop_limit}"
            ),
            &format!(
                "--skyframe_high_water_mark_full_gc_drops_per_invocation={full_gc_drop_limit}"
            ),
        ]))
    }

    /// Java's `MINOR` event: tenured space 91 of 100 bytes after a minor GC.
    const MINOR: i32 = 91;

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/HighWaterMarkLimiterTest.java:60 HighWaterMarkLimiterTest.testHandle_belowThreshold
    #[test]
    fn test_handle_below_threshold() {
        let mut under_test = create_options(90, INTEGER_MAX_VALUE, INTEGER_MAX_VALUE);
        // belowThreshold: 89 of 100 bytes. Nothing is dropped (no syscall cache clear).
        assert_eq!(under_test.handle(89), None);
        // assertStats: minorGcDrops 0 (fullGcDrops: no full-GC branch here).
        assert_eq!(under_test.minor_gc_drops_remaining, i32::MAX);
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/HighWaterMarkLimiterTest.java:86 HighWaterMarkLimiterTest.testHandle_minorLimitFullUnlimited
    // PORT: the `handle(FULL)` steps have no counterpart (no full-GC events without a garbage
    // collector; root, 2026-12-12); the minor-GC steps are Java's.
    #[test]
    fn test_handle_minor_limit_full_unlimited() {
        let mut under_test = create_options(90, "1", INTEGER_MAX_VALUE);
        // handle(MINOR): one drop.
        assert_eq!(under_test.handle(MINOR), Some(0));
        // handle(MINOR): the minor-GC limit is reached; no further drop.
        assert_eq!(under_test.handle(MINOR), None);
        // assertStats: minorGcDrops 1.
        assert_eq!(under_test.minor_gc_drops_remaining, 0);
    }

    // Java: src/test/java/com/google/devtools/build/lib/skyframe/HighWaterMarkLimiterTest.java:123 HighWaterMarkLimiterTest.testHandle_minorUnlimitedFullLimit
    #[test]
    #[ignore = "not applicable (root, 2026-12-12, no full-GC events): the full-GC branch of HighWaterMarkLimiter.handle has no counterpart in a trigger without a garbage collector"]
    fn test_handle_minor_unlimited_full_limit() {}

    /// `--skyframe_high_water_mark_threshold=100`: no sample below the whole budget drops.
    #[test]
    fn threshold_100_never_drops() {
        let mut decider = DropDecider::new(&options(&["--skyframe_high_water_mark_threshold=100"]));
        for actual in 0..100 {
            assert_eq!(decider.handle(actual), None, "actual={actual}");
        }
        let mut above = DropDecider::new(&options(&["--skyframe_high_water_mark_threshold=101"]));
        assert!(!above.can_drop());
        assert_eq!(above.handle(100), None);
    }

    /// A low threshold drops on every sample at or above it, at most the budget of
    /// `--skyframe_high_water_mark_minor_gc_drops_per_invocation`; the full-GC budget does not
    /// count.
    #[test]
    fn low_threshold_drops_at_most_the_budget() {
        let mut decider = DropDecider::new(&options(&[
            "--skyframe_high_water_mark_threshold=10",
            "--skyframe_high_water_mark_minor_gc_drops_per_invocation=3",
            "--skyframe_high_water_mark_full_gc_drops_per_invocation=7",
        ]));
        assert_eq!(decider.handle(9), None);
        let drops: Vec<Option<i32>> = (0..10).map(|_| decider.handle(50)).collect();
        assert_eq!(
            drops,
            vec![
                Some(2),
                Some(1),
                Some(0),
                None,
                None,
                None,
                None,
                None,
                None,
                None
            ]
        );
        assert!(!decider.can_drop());

        let mut none = DropDecider::new(&options(&[
            "--skyframe_high_water_mark_threshold=0",
            "--skyframe_high_water_mark_minor_gc_drops_per_invocation=0",
        ]));
        assert!(!none.can_drop());
        assert_eq!(none.handle(100), None);
    }

    /// A drop in the middle of analysis keeps the native-set memo: one `NestedSet` reached twice
    /// (`dep_a.files`, `dep_b.files` of one dependency) still converts to one depset node. The
    /// drop after analysis clears it.
    #[test]
    fn mid_analysis_drop_keeps_one_depset_per_nested_set() {
        use blaze_analysis::rule::depsets::nested_set_to_depset;
        let mut builder = blaze_collect::NestedSetBuilder::<String>::stable_order();
        builder.add("a".to_owned()).add("b".to_owned());
        let set = builder.build();
        let convert =
            |s: &String, h: &starlark::values::FrozenHeap| h.alloc_str(s).to_frozen_value();
        let cache: Arc<dyn SyscallCache> =
            Arc::new(blaze_vfs::syscall_cache::DefaultSyscallCache::new());

        let dep_a_files = nested_set_to_depset(&set, "string", &convert);
        drop_unnecessary_temporary_state(cache.as_ref());
        let dep_b_files = nested_set_to_depset(&set, "string", &convert);
        assert!(
            dep_a_files.value().ptr_eq(dep_b_files.value()),
            "a mid-analysis drop gave a second depset node for one NestedSet"
        );

        // Review N-1: the after-analysis drop keeps the identity too (cquery's providers(target)
        // converts after analysis; Depset.java:180, :559).
        drop_temporary_state_after_analysis(cache.as_ref());
        let after = nested_set_to_depset(&set, "string", &convert);
        assert!(
            dep_a_files.value().ptr_eq(after.value()),
            "the after-analysis drop gave a second depset node for one NestedSet"
        );
    }
}
