//! Java's interruptible waits on a condition (`Condition.await`, `Object.wait`), for the classes
//! of this module.
//!
//! PORT: JDK classes `Condition` and `Thread` (`sleep`), behaviour from their documented
//! contract; not a port of their source. Here: a wait while a condition holds, with or without
//! a deadline, interruptible or not, and `Thread.sleep`.
//!
//! PORT: a Java thread blocked in `Condition.await` or `BlockingQueue.take` is woken by
//! `Thread.interrupt()` and throws `InterruptedException`, clearing its interrupt status. A Rust
//! condition variable knows nothing of interrupts, so a wait here registers an interrupt listener
//! ([`crate::thread_interrupt::ThreadInterrupt::add_interrupt_listener`]) that takes the
//! monitor's lock and wakes its waiters; the waiter looks at its interrupt status under the lock
//! before each wait and after each wake-up. The listener takes the lock before it notifies, so a
//! wake-up cannot fall between the waiter's look and its wait.
//!
//! Java tells apart a thread interrupted before it was signalled (it throws) from one interrupted
//! after (it returns and keeps its status set). Here a waiter that finds its status set when it
//! wakes reports the interrupt either way; the two differ only when the interrupt and the signal
//! race.

use std::sync::Arc;
use std::time::Instant;

use parking_lot::{Condvar, Mutex, MutexGuard};

use crate::thread_interrupt::{self, InterruptedException, ThreadInterrupt};

/// A lock and its condition: Java's `ReentrantLock` with one `Condition`, or an object's monitor.
pub struct Monitor<S> {
    state: Mutex<S>,
    cond: Condvar,
}

impl<S: Send + 'static> Monitor<S> {
    pub fn new(state: S) -> Arc<Monitor<S>> {
        Arc::new(Monitor {
            state: Mutex::new(state),
            cond: Condvar::new(),
        })
    }

    /// `lock.lock()`.
    pub fn lock(&self) -> MutexGuard<'_, S> {
        self.state.lock()
    }

    /// `condition.signal()`. Java's `signal` wakes one waiter; every waiter of this module
    /// rechecks its condition, so waking all of them is the same.
    pub fn signal_all(&self) {
        self.cond.notify_all();
    }

    /// Waits, holding `guard` between waits, while `waiting(&state)` holds, at most until
    /// `deadline`. `Ok(true)` once `waiting` no longer holds, `Ok(false)` at the deadline, and
    /// `Err` if the thread is interrupted before or while it waits (its interrupt status is
    /// cleared, as Java's `InterruptedException` does).
    pub fn wait_while_interruptibly(
        self: &Arc<Self>,
        guard: &mut MutexGuard<'_, S>,
        mut waiting: impl FnMut(&mut S) -> bool,
        deadline: Option<Instant>,
    ) -> Result<bool, InterruptedException> {
        if !waiting(guard) {
            return Ok(true);
        }
        let me = Arc::clone(self);
        // Registered without the lock: the listener runs at once on this thread if the thread is
        // interrupted already, and it takes the lock.
        let _registration = MutexGuard::unlocked(guard, || {
            ThreadInterrupt::current().add_interrupt_listener(Arc::new(move || {
                let _g = me.state.lock();
                me.cond.notify_all();
            }))
        });
        loop {
            if thread_interrupt::is_current_interrupted() {
                thread_interrupt::interrupted();
                return Err(InterruptedException);
            }
            if !waiting(guard) {
                return Ok(true);
            }
            match deadline {
                None => self.cond.wait(guard),
                Some(deadline) => {
                    if Instant::now() >= deadline {
                        return Ok(false);
                    }
                    let _ = self.cond.wait_until(guard, deadline);
                }
            }
        }
    }

    /// Like [`Monitor::wait_while_interruptibly`] without a deadline, but an interrupt does not
    /// end the wait (Guava's `Uninterruptibles`): it is remembered and the interrupt status is
    /// set again on return, as Java's uninterruptible waits do. Returns whether the thread was
    /// interrupted while it waited.
    pub fn wait_while_uninterruptibly(
        self: &Arc<Self>,
        guard: &mut MutexGuard<'_, S>,
        mut waiting: impl FnMut(&mut S) -> bool,
    ) -> bool {
        let mut interrupted = false;
        loop {
            match self.wait_while_interruptibly(guard, &mut waiting, None) {
                Ok(_) => break,
                Err(InterruptedException) => interrupted = true,
            }
        }
        if interrupted {
            thread_interrupt::interrupt_current();
        }
        interrupted
    }
}

/// `Thread.sleep(millis)`: `Err` if the thread is interrupted before or while it sleeps.
// PORT: JDK class Thread, behaviour from its documented contract; not a port of its source
pub fn sleep(duration: std::time::Duration) -> Result<(), InterruptedException> {
    let monitor = Monitor::new(());
    let deadline = Instant::now() + duration;
    let mut guard = monitor.lock();
    monitor
        .wait_while_interruptibly(&mut guard, |_| true, Some(deadline))
        .map(|_| ())
}
