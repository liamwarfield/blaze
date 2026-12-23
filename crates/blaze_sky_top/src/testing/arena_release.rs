//! A quiescent release of the build arena in the test harness.
//!
//! PORT: Blaze-only (decision D7; root's ruling of 2026-12-23 on the harness's memory). A test
//! binary never ends a command, so the process arena (`blaze_util::build_arena`) keeps every
//! fixture's `@_builtins` modules (BZL_LOAD's keep-alive) and per-command memos until the process
//! ends. The server releases the arena once a command has ended and no evaluator is left; the
//! harness does the same once no fixture is alive:
//!
//! - every [`crate::testing::BuildViewTestCase`] registers here when it is created and
//!   unregisters when it is dropped (a [`FixtureRegistration`] field declared last, so it drops
//!   after the fixture's executors and kept evaluator);
//! - when the process's resident memory passes the trigger (at first [`RELEASE_RSS_LIMIT_KB`]),
//!   a release is pending: a
//!   thread that holds no live fixture waits at fixture creation until no fixture is alive and no
//!   build-arena lease is held, then ends the per-command slots and releases the arena
//!   (`build_arena::end_command`, `build_arena::release_if_unused`), gives the freed pages back
//!   to the system (`blaze_util::trim_allocator`: without it the resident memory stays near the
//!   limit after a release, and every creation would start the next one), and sets the next
//!   trigger to the larger of the limit and the memory left plus [`RELEASE_HEADROOM_KB`];
//!   creation then continues;
//! - a thread that already holds a live fixture never waits (it would wait on itself);
//! - tests that build an executor without a fixture do not register but hold a lease, so the wait
//!   is bounded ([`RELEASE_WAIT`]): when it runs out, the release is skipped for this round and
//!   counted, and the next creation above the limit tries again. A release never fails a test.
//!
//! `BLAZE_TEST_NO_ARENA_RELEASE=1` turns the barrier off (registration still counts fixtures).
//! Each release or skipped release writes one line on stderr with the counts and the peak RSS.

use std::cell::Cell;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The resident memory above which a release is pending: 3 GiB. A fixture keeps about 10-14 MB
/// of builtins modules and analysis heaps (the 2026-12-23 probe: 8.34 GB after 587 fixtures), so
/// a release comes every 200-300 fixtures in a whole-lib run, and never in a filtered run of a
/// few test classes, which stays below the limit.
pub const RELEASE_RSS_LIMIT_KB: u64 = 3 * 1024 * 1024;

/// The growth after a release that starts the next one when the memory left after the release
/// is already near the limit: 1 GiB.
pub const RELEASE_HEADROOM_KB: u64 = 1024 * 1024;

/// How long a pending release waits for the live fixtures and the leases to end.
pub const RELEASE_WAIT: Duration = Duration::from_secs(30);

struct State {
    live: usize,
    pending: bool,
    releases: usize,
    skipped: usize,
    /// The KeepAlive module counts just before and just after the last release.
    last_release_keep_alive: (usize, usize),
    /// The resident memory (kB) above which a release becomes pending.
    trigger_kb: u64,
}

static STATE: Mutex<State> = Mutex::new(State {
    live: 0,
    pending: false,
    releases: 0,
    skipped: 0,
    last_release_keep_alive: (0, 0),
    trigger_kb: RELEASE_RSS_LIMIT_KB,
});
static CHANGED: Condvar = Condvar::new();

thread_local! {
    /// The live fixtures this thread holds.
    static HELD: Cell<usize> = const { Cell::new(0) };
}

/// A live fixture's registration; dropping it unregisters the fixture.
pub struct FixtureRegistration {
    _private: (),
}

impl std::fmt::Debug for FixtureRegistration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FixtureRegistration")
    }
}

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn disabled() -> bool {
    static OFF: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        std::env::var_os("BLAZE_TEST_NO_ARENA_RELEASE").is_some_and(|v| v == "1")
    });
    *OFF
}

/// `(VmRSS, VmHWM)` of this process in kB (0 when unknown).
fn memory_kb() -> (u64, u64) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let field = |name: &str| {
        status
            .lines()
            .find_map(|l| l.strip_prefix(name))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(0)
    };
    (field("VmRSS:"), field("VmHWM:"))
}

/// Registers a new fixture; first performs a pending release when this thread holds no fixture.
pub fn register() -> FixtureRegistration {
    let mut st = state();
    if !disabled() && HELD.with(Cell::get) == 0 {
        if !st.pending && memory_kb().0 > st.trigger_kb {
            st.pending = true;
        }
        if st.pending {
            st = release_when_quiescent(st);
        }
    }
    st.live += 1;
    HELD.with(|h| h.set(h.get() + 1));
    FixtureRegistration { _private: () }
}

/// Waits (bounded) for no live fixture and no lease, then releases; otherwise counts a skip.
/// The pending flag is cleared either way.
fn release_when_quiescent(mut st: MutexGuard<'static, State>) -> MutexGuard<'static, State> {
    let deadline = Instant::now() + RELEASE_WAIT;
    loop {
        if !st.pending {
            // Another waiting thread released or gave up meanwhile.
            return st;
        }
        if st.live == 0 && blaze_util::build_arena::active_leases() == 0 {
            let before = keep_alive_count();
            blaze_util::build_arena::end_command();
            if blaze_util::build_arena::release_if_unused() {
                st.releases += 1;
                st.last_release_keep_alive = (before, keep_alive_count());
                blaze_util::trim_allocator();
                st.trigger_kb = RELEASE_RSS_LIMIT_KB.max(memory_kb().0 + RELEASE_HEADROOM_KB);
                report(&st, "released");
            } else {
                st.skipped += 1;
                report(&st, "skipped (a lease was taken)");
            }
            break;
        }
        let now = Instant::now();
        if now >= deadline {
            st.skipped += 1;
            report(&st, "skipped (live fixtures or leases after the wait)");
            break;
        }
        // Woken by a fixture's drop; leases end without a notification, so poll as well.
        let wait = (deadline - now).min(Duration::from_millis(100));
        st = CHANGED
            .wait_timeout(st, wait)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
    st.pending = false;
    CHANGED.notify_all();
    st
}

/// The `@_builtins` modules BZL_LOAD's keep-alive holds in the current arena.
fn keep_alive_count() -> usize {
    blaze_util::build_arena::slot_counts()
        .into_iter()
        .find(|(name, _)| name.ends_with("::KeepAlive"))
        .map_or(0, |(_, count)| count)
}

fn report(st: &State, what: &str) {
    use std::io::Write as _;
    let (rss, hwm) = memory_kb();
    // On the stderr handle, not `eprintln!`: the test runner captures the macro's output inside
    // a test and shows it only for a failing test.
    let _ = writeln!(
        std::io::stderr().lock(),
        "blaze test harness: build arena {what}: releases {}, skipped {}, RSS {rss} kB, peak RSS {hwm} kB, next trigger {} kB",
        st.releases,
        st.skipped,
        st.trigger_kb
    );
}

impl Drop for FixtureRegistration {
    fn drop(&mut self) {
        let mut st = state();
        st.live -= 1;
        HELD.with(|h| h.set(h.get() - 1));
        drop(st);
        CHANGED.notify_all();
    }
}

/// Marks a release pending, as passing the memory limit does (for tests).
#[cfg(test)]
pub fn request_release_for_testing() {
    state().pending = true;
}

/// `(releases, skipped)` so far (for tests).
#[cfg(test)]
pub fn counts_for_testing() -> (usize, usize) {
    let st = state();
    (st.releases, st.skipped)
}

/// The KeepAlive counts just before and just after the last release (for tests).
#[cfg(test)]
pub fn last_release_keep_alive_for_testing() -> (usize, usize) {
    state().last_release_keep_alive
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::BuildViewTestCase;

    fn analyze_one_target() {
        let mut t = BuildViewTestCase::new();
        t.scratch.file("a/BUILD", &["filegroup(name = 'a')"]);
        t.get_configured_target("//a:a").expect("//a:a");
    }

    /// Blaze-only: a pending release, once no fixture is alive, empties the builtins keep-alive
    /// that fixtures filled. Other tests of the binary may hold fixtures or leases, so a round may
    /// be skipped; the test tries again until a release is counted.
    #[test]
    fn blaze_only_a_pending_release_frees_the_builtins_keep_alive() {
        if disabled() {
            return;
        }
        analyze_one_target();
        assert!(
            keep_alive_count() > 0,
            "the fixture loaded no builtins module"
        );
        let (releases, _) = counts_for_testing();
        let mut released = false;
        for _ in 0..20 {
            request_release_for_testing();
            // This thread holds no fixture: creating one performs the pending release.
            let t = BuildViewTestCase::new();
            if counts_for_testing().0 > releases {
                released = true;
                let (before, after) = last_release_keep_alive_for_testing();
                assert!(before > 0, "the released arena held no builtins module");
                assert_eq!(
                    after, 0,
                    "the new arena still holds {after} builtins modules"
                );
                drop(t);
                break;
            }
            drop(t);
        }
        assert!(released, "no release in 20 rounds");
    }

    /// Blaze-only: a thread that holds a live fixture is never made to wait, and no release runs
    /// while its fixture is alive.
    #[test]
    fn blaze_only_a_thread_holding_a_fixture_does_not_wait() {
        let first = BuildViewTestCase::new();
        let (releases, _) = counts_for_testing();
        request_release_for_testing();
        let start = Instant::now();
        let second = BuildViewTestCase::new();
        assert!(
            start.elapsed() < RELEASE_WAIT,
            "the second fixture waited {:?}",
            start.elapsed()
        );
        assert_eq!(
            counts_for_testing().0,
            releases,
            "a release ran under a live fixture"
        );
        drop(second);
        drop(first);
        // Leave no release pending for the other tests' first fixture of this thread.
        state().pending = false;
    }
}
