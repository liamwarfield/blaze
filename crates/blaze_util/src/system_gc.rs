//! Java's `System.gc()` for state Java holds weakly (weak interners): the points at which Java's
//! collector is certain to have run.
//!
//! Java clears a weakly held entry whose last strong holder is gone when the collector runs,
//! and nothing else. Blaze holds such entries strongly and drops the ones no one else holds when
//! [`system_gc`] runs, which the ports of Java's explicit `System.gc()` calls do.
//!
//! PORT: every explicit collection in `src/main/java` at the pin (`System.gc()`, and
//! `MemoryMXBean.gc()`, which its Javadoc calls equivalent), with the Rust site that calls
//! [`system_gc`] for it under Java's condition, or the reason none does (paths relative to
//! `com/google/devtools/build/lib`). The sites in `blaze_runtime` call it through
//! `blaze_runtime::process_memory::system_gc` (the collection, then the freed memory returned to
//! the system, D15); those in `blaze_sky_top` call it directly.
//!
//! - `server/GcAndInternerShrinkingIdleTask.java:52` `GcAndInternerShrinkingIdleTask.run`:
//!   `blaze_runtime::idle_tasks`, `GcAndInternerShrinkingIdleTask::run`.
//! - `runtime/commands/CleanCommand.java:308` `CleanCommand.exec` (not on `--expunge`, :305-307):
//!   `blaze_runtime::commands::clean`, the end of `exec`.
//! - `skyframe/SequencedSkyframeExecutor.java:284` `SequencedSkyframeExecutor.sync` (after
//!   `resetEvaluator`, when `needGcAfterResettingEvaluator`): `blaze_sky_top::incremental`,
//!   `reset_if_needed`.
//! - `skyframe/SkyframeExecutor.java:4703` `SkyframeExecutor.runSkyfocus` (before focusing, when
//!   `dumpPostGcStats`) and `:4755` (after the graph dropped its nodes):
//!   `blaze_sky_top::skyfocus::run_skyfocus`.
//! - `runtime/commands/info/UsedHeapSizeAfterGcInfoItem.java:38` `UsedHeapSizeAfterGcInfoItem.get`:
//!   `blaze_runtime::commands::info::items`, `UsedHeapSizeAfterGcInfoItem`.
//! - `metrics/PostGCMemoryUseRecorder.java:301` `GcAfterBuildModule.afterCommand` (`build` and
//!   `test` with `--experimental_force_gc_after_build`, when no full collection was seen since
//!   the reset of `beforeCommand`, :240, :290-300): `blaze_runtime::bazel_modules`,
//!   `PostGCMemoryUseRecorderGcAfterBuildModule`. "A peak is present" is ported as "a
//!   collection point ran since the reset" ([`collection_count`]; root's ruling 2026-12-12
//!   23:57, docs/decisions.md).
//! - `profiler/MemoryProfiler.java:125` and `:145` `MemoryProfiler.prepareBeanAndGetLocalMinUsage`
//!   (`bean.gc()`, with `--memory_profile`): `blaze_runtime::process_memory`,
//!   `ProcessMemoryBean::gc` (one place for both).
//! - `profiler/memory/AllocationTracker.java:252`, `:287`: none. The allocation tracker exists
//!   only under the JVM's allocation instrumenter agent and has no port
//!   (`blaze_runtime::workspace`, `blaze_runtime::commands::dump`).
//! - `worker/WorkRequestHandler.java:603`, `:661`: none. `WorkRequestHandler` is the library a
//!   persistent worker process links (its own JVM), not the server.
//! - `bugreport/BugReport.java:411` `dumpHeap` (`HotSpotDiagnosticMXBean.dumpHeap(path, live =
//!   true)` collects first): none. It runs only on the way to a crash exit, after which nothing
//!   is interned again.
//!
//! PORT: Java's collector also runs on its own, at times no program decides (allocation
//! pressure); those collections have no port. An entry with no holder left therefore lives
//! until the next explicit point here, where Java's may be cleared earlier (root's ruling
//! 2026-12-12, review N-1 of the rest re-check: collected only where Java's collector is
//! certain to have run).

use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::Mutex;

static SWEEPS: Mutex<Vec<fn() -> bool>> = Mutex::new(Vec::new());

/// The number of [`system_gc`] calls that have finished.
static COLLECTIONS: AtomicU64 = AtomicU64::new(0);

/// Registers `sweep`, run by every [`system_gc`] from now on (once, however often it is
/// registered). A sweep drops the weakly held entries that no one else holds.
pub fn register(sweep: fn() -> bool) {
    let mut sweeps = SWEEPS.lock();
    if !sweeps.iter().any(|s| std::ptr::fn_addr_eq(*s, sweep)) {
        sweeps.push(sweep);
    }
}

/// `System.gc()`: runs every registered sweep (outside the registry's lock), and again while a
/// pass released anything. A sweep returns whether it released an entry.
///
/// PORT: Java's collector clears every weakly held entry that is no longer strongly reachable in
/// one collection, also one that only another weakly held entry held (an interned
/// `ActionEnvironment` holds the map `SpawnAction`'s environment interner holds). A sweep sees
/// only its own table, so the passes repeat until none releases anything.
// Java: java/lang/System.gc
pub fn system_gc() {
    let sweeps: Vec<fn() -> bool> = SWEEPS.lock().clone();
    loop {
        let mut released = false;
        for sweep in &sweeps {
            released |= sweep();
        }
        if !released {
            break;
        }
    }
    COLLECTIONS.fetch_add(1, Ordering::SeqCst);
}

/// The number of collections so far: one per [`system_gc`] call, however many passes it took.
///
/// PORT: Java has no such counter. `PostGCMemoryUseRecorder` asks whether a full collection was
/// seen since its reset (`getPeakPostGcHeap().isPresent()`, PostGCMemoryUseRecorder.java:300);
/// Blaze's only collections are [`system_gc`]'s, so "a peak is present" is "the count changed
/// since the reset" (root's ruling 2026-12-12 23:57, docs/decisions.md).
pub fn collection_count() -> u64 {
    COLLECTIONS.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    static RUNS: AtomicUsize = AtomicUsize::new(0);

    fn count() -> bool {
        RUNS.fetch_add(1, Ordering::SeqCst);
        false
    }

    // A chain: the outer entry holds the inner one, and the inner sweep runs first (registered
    // first), so the inner entry is released only by a second pass.
    static INNER_HELD: AtomicUsize = AtomicUsize::new(0);
    static OUTER_LIVE: AtomicUsize = AtomicUsize::new(0);
    static INNER_LIVE: AtomicUsize = AtomicUsize::new(0);

    fn sweep_inner() -> bool {
        if INNER_LIVE.load(Ordering::SeqCst) == 1 && INNER_HELD.load(Ordering::SeqCst) == 0 {
            INNER_LIVE.store(0, Ordering::SeqCst);
            return true;
        }
        false
    }

    fn sweep_outer() -> bool {
        if OUTER_LIVE.load(Ordering::SeqCst) == 1 {
            OUTER_LIVE.store(0, Ordering::SeqCst);
            INNER_HELD.store(0, Ordering::SeqCst);
            return true;
        }
        false
    }

    // One test: the registry is process-wide, and a collection of another test running at the
    // same time would count as a run here.
    #[test]
    fn a_sweep_runs_once_per_pass_and_the_passes_repeat_until_none_releases() {
        register(count);
        register(count);
        let before = RUNS.load(Ordering::SeqCst);
        let collections = collection_count();
        system_gc();
        assert_eq!(RUNS.load(Ordering::SeqCst) - before, 1);
        assert_eq!(collection_count(), collections + 1);

        INNER_LIVE.store(1, Ordering::SeqCst);
        INNER_HELD.store(1, Ordering::SeqCst);
        OUTER_LIVE.store(1, Ordering::SeqCst);
        register(sweep_inner);
        register(sweep_outer);
        let collections = collection_count();
        system_gc();
        assert_eq!(OUTER_LIVE.load(Ordering::SeqCst), 0);
        assert_eq!(INNER_LIVE.load(Ordering::SeqCst), 0);
        // Three passes, one collection.
        assert_eq!(collection_count(), collections + 1);
    }
}
