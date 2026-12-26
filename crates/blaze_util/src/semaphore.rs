//! `java.util.concurrent.Semaphore` as Bazel uses it: the CPU-bound semaphore of Skyframe
//! (`SkyframeExecutor`'s `new Semaphore(DEFAULT_SEMAPHORE_SIZE)` and
//! `getUpdatedSkyFunctionsSemaphore`, shared with `PackageFunction`, `EvalMacroFunction` and
//! `ConfiguredTargetFunction`), and the others Bazel makes with a permit count and its defaults.
//!
//! `new Semaphore(permits)` is non-fair (Java's default, `NonfairSync`): an arriving thread may
//! jump the queue when the count is positive; `release` wakes a single waiter, which retries
//! and goes back to sleep if someone else got there first. The count may start negative and grows
//! without bound on `release` (Java checks only for overflow).
//!
//! PORT: Java's `acquire()` throws `InterruptedException` when the thread is interrupted, before
//! or while it waits. [`Semaphore::acquire`] takes the interrupt check as an argument and looks
//! at it before waiting and at least every [`INTERRUPT_POLL`] while it waits. The thread's
//! interrupt status is in this crate's [`crate::thread_interrupt`]; product callers pass its
//! `interrupted`, today through blaze_shell's re-export `blaze_shell::thread_interrupt`, and the
//! tests pass checks of their own.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// How often a waiting [`Semaphore::acquire`] looks at the interrupt check.
pub const INTERRUPT_POLL: Duration = Duration::from_millis(10);

/// Java's `InterruptedException` from [`Semaphore::acquire`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterruptedException;

impl std::fmt::Display for InterruptedException {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("java.lang.InterruptedException")
    }
}

impl std::error::Error for InterruptedException {}

/// A counting semaphore (`java.util.concurrent.Semaphore`, non-fair).
// Java (JDK 25.0.2): java.base java/util/concurrent/Semaphore.java:162 Semaphore
#[derive(Debug)]
pub struct Semaphore {
    permits: Mutex<i64>,
    released: Condvar,
    /// The threads inside a waiting `acquire` or `acquire_uninterruptibly` right now, for
    /// [`Semaphore::has_queued_threads`]; kept by [`Queued`].
    queued: AtomicUsize,
}

/// One thread counted in [`Semaphore::queued`] from its creation, before the thread first waits,
/// until it is dropped, which every way out of the waiting loop does (a permit taken, an
/// interrupt, a panic).
struct Queued<'a>(&'a AtomicUsize);

impl<'a> Queued<'a> {
    fn enter(queued: &'a AtomicUsize) -> Queued<'a> {
        queued.fetch_add(1, Ordering::SeqCst);
        Queued(queued)
    }
}

impl Drop for Queued<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Semaphore {
    /// `new Semaphore(permits)`: non-fair, with `permits` permits (which may be negative).
    // Java (JDK 25.0.2): java.base java/util/concurrent/Semaphore.java:270 Semaphore.<init>
    pub fn new(permits: i32) -> Semaphore {
        Semaphore {
            permits: Mutex::new(i64::from(permits)),
            released: Condvar::new(),
            queued: AtomicUsize::new(0),
        }
    }

    /// `acquire()`: takes a permit, waiting until one is available; `Err` if the thread is
    /// interrupted (`is_interrupted` true) before or while it waits, without taking a permit.
    // Java (JDK 25.0.2): java.base java/util/concurrent/Semaphore.java:317 Semaphore.acquire
    pub fn acquire(&self, is_interrupted: &dyn Fn() -> bool) -> Result<(), InterruptedException> {
        // AbstractQueuedSynchronizer.acquireSharedInterruptibly: an interrupted thread throws
        // before trying.
        if is_interrupted() {
            return Err(InterruptedException);
        }
        let mut permits = self.permits.lock().unwrap_or_else(|e| e.into_inner());
        if *permits > 0 {
            *permits -= 1;
            return Ok(());
        }
        let _queued = Queued::enter(&self.queued);
        loop {
            if *permits > 0 {
                *permits -= 1;
                return Ok(());
            }
            permits = self
                .released
                .wait_timeout(permits, INTERRUPT_POLL)
                .unwrap_or_else(|e| e.into_inner())
                .0;
            if is_interrupted() {
                // AbstractQueuedSynchronizer.cancelAcquire: a waiter that leaves wakes its
                // successor. The wake-up a release sent may have come to this waiter; pass it
                // on while a permit is there, so that a waiter in `acquire_uninterruptibly`
                // (which does not poll) is not left asleep.
                if *permits > 0 {
                    drop(permits);
                    self.released.notify_one();
                }
                return Err(InterruptedException);
            }
        }
    }

    /// `acquireUninterruptibly()`: takes a permit, waiting until one is available.
    // Java (JDK 25.0.2): java.base java/util/concurrent/Semaphore.java:340 Semaphore.acquireUninterruptibly
    pub fn acquire_uninterruptibly(&self) {
        let mut permits = self.permits.lock().unwrap_or_else(|e| e.into_inner());
        let _queued = (*permits <= 0).then(|| Queued::enter(&self.queued));
        while *permits <= 0 {
            permits = self
                .released
                .wait(permits)
                .unwrap_or_else(|e| e.into_inner());
        }
        *permits -= 1;
    }

    /// `tryAcquire()`: true and the count lowered by one if it is positive; never blocks, and
    /// ignores any queue of waiters.
    // Java (JDK 25.0.2): java.base java/util/concurrent/Semaphore.java:368 Semaphore.tryAcquire
    pub fn try_acquire(&self) -> bool {
        let mut permits = self.permits.lock().unwrap_or_else(|e| e.into_inner());
        if *permits > 0 {
            *permits -= 1;
            true
        } else {
            false
        }
    }

    /// `release()`: returns a permit (also one that was never acquired) and wakes a waiter.
    ///
    /// When the count is already `Integer.MAX_VALUE` the permit is refused: the JDK's release
    /// step sees the sum wrap (`Sync.tryReleaseShared`, `java/util/concurrent/Semaphore.java:193,
    /// JDK 25.0.2`, the check at :196 to :197) and throws an `Error` at :198, so the count stays.
    /// The panic text is that `Error`'s `toString()` as the oracle's embedded JDK 25.0.2 prints it
    /// (record `~/.cache/blaze/work/sweep-2/probe-semaphore/semaphore-output.txt` sha256
    /// ca0896737d561cce604ebedff07c530fdb7fa7a74d558bc6b680e3f17e38f377, row `past-max`).
    // Java (JDK 25.0.2): java.base java/util/concurrent/Semaphore.java:431 Semaphore.release
    pub fn release(&self) {
        let mut permits = self.permits.lock().unwrap_or_else(|e| e.into_inner());
        if *permits >= i64::from(i32::MAX) {
            panic!("java.lang.Error: Maximum permit count exceeded");
        }
        *permits += 1;
        drop(permits);
        self.released.notify_one();
    }

    /// `availablePermits()`.
    // Java (JDK 25.0.2): java.base java/util/concurrent/Semaphore.java:629 Semaphore.availablePermits
    pub fn available_permits(&self) -> i32 {
        *self.permits.lock().unwrap_or_else(|e| e.into_inner()) as i32
    }

    /// `hasQueuedThreads()`: whether some thread is waiting in `acquire` or
    /// `acquire_uninterruptibly` for a permit at this moment. As in Java, the answer may be out
    /// of date as soon as it is given; it serves monitoring and tests, not synchronization.
    // Java (JDK 25.0.2): java.base java/util/concurrent/Semaphore.java:679 Semaphore.hasQueuedThreads
    pub fn has_queued_threads(&self) -> bool {
        self.queued.load(Ordering::SeqCst) > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    fn never() -> bool {
        false
    }

    #[test]
    fn acquire_and_release_count_permits() {
        let s = Semaphore::new(2);
        s.acquire(&never).unwrap();
        s.acquire(&never).unwrap();
        assert_eq!(s.available_permits(), 0);
        assert!(!s.try_acquire());
        s.release();
        assert_eq!(s.available_permits(), 1);
        assert!(s.try_acquire());
        // A release without an acquire adds a permit.
        s.release();
        s.release();
        assert_eq!(s.available_permits(), 2);
    }

    #[test]
    fn a_negative_count_needs_releases_first() {
        let s = Semaphore::new(-1);
        assert!(!s.try_acquire());
        s.release();
        assert!(!s.try_acquire());
        s.release();
        assert!(s.try_acquire());
    }

    #[test]
    fn at_most_permits_holders_at_once() {
        let s = Arc::new(Semaphore::new(3));
        let inside = Arc::new(AtomicUsize::new(0));
        let max = Arc::new(AtomicUsize::new(0));
        let threads: Vec<_> = (0..12)
            .map(|_| {
                let (s, inside, max) = (s.clone(), inside.clone(), max.clone());
                std::thread::spawn(move || {
                    for _ in 0..20 {
                        s.acquire(&never).unwrap();
                        let n = inside.fetch_add(1, Ordering::SeqCst) + 1;
                        max.fetch_max(n, Ordering::SeqCst);
                        std::thread::yield_now();
                        inside.fetch_sub(1, Ordering::SeqCst);
                        s.release();
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert!(max.load(Ordering::SeqCst) <= 3);
        assert_eq!(s.available_permits(), 3);
    }

    /// A thread is queued only while it waits: not before, not after it got its permit, and not
    /// after it left on an interrupt.
    #[test]
    fn has_queued_threads_while_a_thread_waits() {
        let s = Arc::new(Semaphore::new(1));
        assert!(!s.has_queued_threads());
        // A permit there: no wait, never queued.
        s.acquire(&never).unwrap();
        assert!(!s.has_queued_threads());

        let s2 = s.clone();
        let t = std::thread::spawn(move || s2.acquire_uninterruptibly());
        while !s.has_queued_threads() {
            std::thread::yield_now();
        }
        s.release();
        t.join().unwrap();
        assert!(!s.has_queued_threads());

        let stop = Arc::new(AtomicBool::new(false));
        let (s2, stop2) = (s.clone(), stop.clone());
        let t = std::thread::spawn(move || s2.acquire(&|| stop2.load(Ordering::SeqCst)));
        while !s.has_queued_threads() {
            std::thread::yield_now();
        }
        stop.store(true, Ordering::SeqCst);
        assert_eq!(t.join().unwrap(), Err(InterruptedException));
        assert!(!s.has_queued_threads());
        assert_eq!(s.available_permits(), 0);
    }

    #[test]
    fn a_waiter_wakes_on_release() {
        let s = Arc::new(Semaphore::new(0));
        let s2 = s.clone();
        let t = std::thread::spawn(move || s2.acquire_uninterruptibly());
        std::thread::sleep(Duration::from_millis(20));
        s.release();
        t.join().unwrap();
        assert_eq!(s.available_permits(), 0);
    }

    /// Review finding F4.2: a release whose wake-up goes to an `acquire` waiter that then
    /// leaves on an interrupt still reaches an `acquire_uninterruptibly` waiter. Repeated, since
    /// which waiter a release wakes is up to the condition variable.
    #[test]
    fn a_release_is_not_lost_when_the_woken_waiter_is_interrupted() {
        use std::sync::mpsc;
        for _ in 0..50 {
            let s = Arc::new(Semaphore::new(0));
            let flag = Arc::new(AtomicBool::new(false));
            let (s1, f1) = (s.clone(), flag.clone());
            let interruptible =
                std::thread::spawn(move || s1.acquire(&|| f1.load(Ordering::SeqCst)));
            let (done_tx, done_rx) = mpsc::channel();
            let s2 = s.clone();
            let uninterruptible = std::thread::spawn(move || {
                s2.acquire_uninterruptibly();
                done_tx.send(()).unwrap();
            });
            std::thread::sleep(Duration::from_millis(5));
            flag.store(true, Ordering::SeqCst);
            s.release();
            // The interruptible waiter may take the permit before it sees the interrupt (Java's
            // can too); then the other waiter needs one more release. If it left on the
            // interrupt instead, the permit must still reach the other waiter.
            if interruptible.join().unwrap().is_ok() {
                s.release();
            }
            assert!(
                done_rx.recv_timeout(Duration::from_secs(5)).is_ok(),
                "the uninterruptible waiter did not get the released permit"
            );
            uninterruptible.join().unwrap();
            assert_eq!(s.available_permits(), 0);
        }
    }

    /// An interrupt before or while waiting ends `acquire` with InterruptedException and no
    /// permit is taken.
    #[test]
    fn acquire_is_interruptible() {
        let s = Arc::new(Semaphore::new(0));
        assert_eq!(s.acquire(&|| true), Err(InterruptedException));
        let flag = Arc::new(AtomicBool::new(false));
        let (s2, f2) = (s.clone(), flag.clone());
        let t = std::thread::spawn(move || s2.acquire(&|| f2.load(Ordering::SeqCst)));
        std::thread::sleep(Duration::from_millis(30));
        flag.store(true, Ordering::SeqCst);
        assert_eq!(t.join().unwrap(), Err(InterruptedException));
        assert_eq!(s.available_permits(), 0);
    }

    /// Not a Java test: a release when the count is already `Integer.MAX_VALUE` panics with the
    /// `Error`'s text and leaves the count, as the oracle's embedded JDK 25.0.2 shows (record
    /// `~/.cache/blaze/work/sweep-2/probe-semaphore/semaphore-output.txt` sha256
    /// ca0896737d561cce604ebedff07c530fdb7fa7a74d558bc6b680e3f17e38f377, rows `to-max` and
    /// `past-max`).
    #[test]
    fn blaze_only_a_release_past_the_maximum_panics_with_javas_error() {
        let s = Semaphore::new(i32::MAX - 1);
        s.release();
        assert_eq!(s.available_permits(), 2147483647);
        let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| s.release()))
            .expect_err("a release past the maximum panics");
        let text = payload
            .downcast_ref::<&str>()
            .map(|t| t.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .expect("a text payload");
        assert_eq!(text, "java.lang.Error: Maximum permit count exceeded");
        assert_eq!(s.available_permits(), 2147483647);
    }
}
