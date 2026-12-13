//! Port of `ActionConcurrencyMeter` (lib/actions): the meter that limits the number of concurrent
//! actions (`SkyframeActionExecutor.acquireActionExecutionSemaphore`).
//!
//! PORT: the class is in Java's `lib/actions` package; it lives here beside its only user,
//! `SkyframeActionExecutor` (Java: `SkyframeActionExecutor.java:262-272`, `:372-379`).

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use blaze_util::{check_argument, check_state};
use parking_lot::{Condvar, Mutex};

/// A meter used to limit the number of concurrent actions. Use
/// [`ActionConcurrencyMeter::acquire_uninterruptibly`] before executing the action and use
/// [`ActionConcurrencyMeter::release`] after the action is completed.
///
/// The meter is initialized with `minActiveAction` and `maxActiveAction`. At any given time, the
/// meter makes sure `acquire_uninterruptibly` returns immediately if the current number of
/// concurrent actions is less than `minActiveAction`, or waits until it is below
/// `maxActiveAction` after other threads call `release`.
///
/// If `minActiveAction` is equal to `maxActiveAction`, the meter behaves like a `Semaphore` whose
/// permits is initialized to `maxActiveAction`.
///
/// PORT: a wait in the meter is a plain wait that keeps the calling thread's evaluator slot (Java
/// waits in `Semaphore.acquireUninterruptibly` and `Condition.awaitUninterruptibly`; it is the
/// meter, not the evaluator's pool, that bounds the actions, SkyframeActionExecutor.java:262-270).
// Java: com/google/devtools/build/lib/actions/ActionConcurrencyMeter.java:74 ActionConcurrencyMeter
// PORT: skipped, not applicable (docs/not-ported.md, 2026-12-13, ActionConcurrencyMeter.handleNotification): the heap heuristic between the watermarks reads the JVM's garbage-collection notifications, and only a meter with `minActiveAction < maxActiveAction` registers for them, which no valid input makes (`ActionConcurrencyMeter::new`, unreachable!): ActionConcurrencyMeter.handleNotification
pub struct ActionConcurrencyMeter {
    lock: Mutex<()>,
    cond: Condvar,
    active_action: AtomicI32,
    max_total_action_since_last_gc: AtomicI32,
    total_action_since_last_gc: AtomicI32,
    stopped: AtomicBool,
    min_active_action: i32,
    max_active_action_semaphore: Semaphore,
    enabled: bool,
}

impl ActionConcurrencyMeter {
    // Java: com/google/devtools/build/lib/actions/ActionConcurrencyMeter.java:90 ActionConcurrencyMeter.<init>
    // Java: com/google/devtools/build/lib/actions/ActionConcurrencyMeter.java:98 ActionConcurrencyMeter.<init>
    pub fn new(min_active_action: i32, max_active_action: i32) -> ActionConcurrencyMeter {
        check_argument!(min_active_action > 0);
        check_argument!(min_active_action <= max_active_action);

        let enabled = max_active_action > min_active_action;
        if enabled {
            // for (var mxBean : garbageCollectorBeans) addNotificationListener(this, null, null)
            unreachable!(
                "ActionConcurrencyMeter.<init> (ActionConcurrencyMeter.java:112-116) with \
                 minActiveAction < maxActiveAction: only --experimental_async_execution makes \
                 maxActiveAction larger (SkyframeActionExecutor.java:374-377), and that option is \
                 an error in Blaze's dispatcher (docs/not-ported.md 2026-12-12)"
            );
        }
        ActionConcurrencyMeter {
            lock: Mutex::new(()),
            cond: Condvar::new(),
            active_action: AtomicI32::new(0),
            max_total_action_since_last_gc: AtomicI32::new(0),
            total_action_since_last_gc: AtomicI32::new(0),
            stopped: AtomicBool::new(false),
            min_active_action,
            max_active_action_semaphore: Semaphore::new(max_active_action),
            enabled,
        }
    }

    // Java: com/google/devtools/build/lib/actions/ActionConcurrencyMeter.java:119 ActionConcurrencyMeter.stop
    pub fn stop(&self) {
        if self
            .stopped
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            panic!("IllegalStateException: Already stopped");
        }
        // `enabled` (the listeners' removal) cannot be true: see `new`.
    }

    /// Acquire a permit to execute an action, blocking until one is available.
    // Java: com/google/devtools/build/lib/actions/ActionConcurrencyMeter.java:135 ActionConcurrencyMeter.acquireUninterruptibly
    pub fn acquire_uninterruptibly(&self) {
        check_state!(!self.stopped.load(Ordering::SeqCst), "Already stopped");

        self.max_active_action_semaphore.acquire_uninterruptibly();

        // If current number of active actions exceeds the min watermark, queue the action.
        if self.active_action.fetch_add(1, Ordering::SeqCst) + 1 > self.min_active_action {
            self.active_action.fetch_sub(1, Ordering::SeqCst);

            let mut guard = self.lock.lock();
            // Queue the action until:
            //    1. number of active actions is below the min watermark, or
            //    2. we are allowed to schedule more actions based on memory estimation.
            loop {
                let current_active_action = self.active_action.fetch_add(1, Ordering::SeqCst) + 1;
                if current_active_action <= self.min_active_action {
                    break;
                }

                if self.enabled
                    && self.total_action_since_last_gc.load(Ordering::SeqCst)
                        < self.max_total_action_since_last_gc.load(Ordering::SeqCst)
                {
                    break;
                }

                self.active_action.fetch_sub(1, Ordering::SeqCst);
                self.cond.wait(&mut guard);
            }
        }

        self.total_action_since_last_gc
            .fetch_add(1, Ordering::SeqCst);
    }

    /// Releases a permit, allowing other threads blocking on
    /// [`ActionConcurrencyMeter::acquire_uninterruptibly`] to continue.
    // Java: com/google/devtools/build/lib/actions/ActionConcurrencyMeter.java:174 ActionConcurrencyMeter.release
    pub fn release(&self) {
        // If current number of active actions is below the minimal watermark, wake up one action
        // in the queue.
        if self.active_action.fetch_sub(1, Ordering::SeqCst) - 1 < self.min_active_action {
            let _guard = self.lock.lock();
            self.cond.notify_one();
        }

        self.max_active_action_semaphore.release();
    }

    /// The number of permits taken and not given back (`activeAction`).
    #[cfg(test)]
    pub(crate) fn active_action_for_testing(&self) -> i32 {
        self.active_action.load(Ordering::SeqCst)
    }
}

/// A counting semaphore: `new Semaphore(permits)` (non-fair), `acquireUninterruptibly()` and
/// `release()`.
// PORT: JDK class java.util.concurrent.Semaphore, behaviour from its documented contract; not a port of its source
struct Semaphore {
    permits: Mutex<i32>,
    available: Condvar,
}

impl Semaphore {
    fn new(permits: i32) -> Semaphore {
        Semaphore {
            permits: Mutex::new(permits),
            available: Condvar::new(),
        }
    }

    /// Acquires a permit, blocking until one is available; an interrupt does not end the wait.
    fn acquire_uninterruptibly(&self) {
        let mut permits = self.permits.lock();
        while *permits <= 0 {
            self.available.wait(&mut permits);
        }
        *permits -= 1;
    }

    /// Releases a permit (the count may go above the initial permits, as in the JDK).
    fn release(&self) {
        let mut permits = self.permits.lock();
        *permits += 1;
        self.available.notify_one();
    }
}

#[cfg(test)]
mod tests {
    //! No JUnit test of `ActionConcurrencyMeter` at the pin; these see its documented bound.
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    /// "If minActiveAction is equal to maxActiveAction, the meter behaves like a Semaphore whose
    /// permits is initialized to maxActiveAction": N threads that hold a permit while they block
    /// never exceed it, and all of them get one.
    #[test]
    fn a_meter_with_equal_watermarks_admits_at_most_its_permits_at_once() {
        const PERMITS: i32 = 3;
        const THREADS: usize = 12;
        let meter = Arc::new(ActionConcurrencyMeter::new(PERMITS, PERMITS));
        let running = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(AtomicUsize::new(0));
        let threads: Vec<_> = (0..THREADS)
            .map(|_| {
                let (meter, running, peak, done) =
                    (meter.clone(), running.clone(), peak.clone(), done.clone());
                std::thread::spawn(move || {
                    meter.acquire_uninterruptibly();
                    let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(30));
                    running.fetch_sub(1, Ordering::SeqCst);
                    meter.release();
                    done.fetch_add(1, Ordering::SeqCst);
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(done.load(Ordering::SeqCst), THREADS);
        let peak = peak.load(Ordering::SeqCst);
        assert!(peak <= PERMITS as usize, "{peak} permits held at once");
        assert_eq!(meter.active_action.load(Ordering::SeqCst), 0);
    }

    /// `checkArgument(minActiveAction > 0)`.
    #[test]
    #[should_panic]
    fn a_meter_needs_a_positive_min_watermark() {
        ActionConcurrencyMeter::new(0, 1);
    }

    /// `checkArgument(minActiveAction <= maxActiveAction)`.
    #[test]
    #[should_panic]
    fn a_meter_needs_its_min_watermark_at_most_its_max() {
        ActionConcurrencyMeter::new(2, 1);
    }

    /// `minActiveAction < maxActiveAction`: no valid input (only async execution, an option
    /// error) makes such a meter.
    #[test]
    #[should_panic(expected = "only --experimental_async_execution")]
    fn a_meter_with_a_wider_max_watermark_is_unreachable() {
        ActionConcurrencyMeter::new(1, 2);
    }

    /// `stop` twice: `IllegalStateException("Already stopped")`.
    #[test]
    #[should_panic(expected = "Already stopped")]
    fn a_meter_stops_once() {
        let meter = ActionConcurrencyMeter::new(1, 1);
        meter.stop();
        meter.stop();
    }

    /// `acquireUninterruptibly` after `stop`: `checkState(!stopped.get(), "Already stopped")`.
    #[test]
    #[should_panic(expected = "Already stopped")]
    fn a_stopped_meter_admits_nothing() {
        let meter = ActionConcurrencyMeter::new(1, 1);
        meter.stop();
        meter.acquire_uninterruptibly();
    }
}
