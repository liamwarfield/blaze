//! `java.util.concurrent.CountDownLatch`, and Guava's `Uninterruptibles.awaitUninterruptibly` on
//! one.
//!
//! PORT: JDK class `CountDownLatch`, behaviour from its documented contract; not a port of its
//! source. Here: `countDown`, `getCount`, `await`, `await(timeout, unit)`. Left out: `toString`.
//! Guava's `Uninterruptibles.awaitUninterruptibly(latch, timeout, unit)` is
//! [`CountDownLatch::await_uninterruptibly`], from Guava's documented contract.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::interruptible_wait::Monitor;
use crate::thread_interrupt::InterruptedException;

/// A latch released once its count reaches zero.
// PORT: JDK class CountDownLatch, behaviour from its documented contract; not a port of its source
pub struct CountDownLatch {
    count: Arc<Monitor<u64>>,
}

impl CountDownLatch {
    /// `new CountDownLatch(count)`.
    pub fn new(count: u64) -> CountDownLatch {
        CountDownLatch {
            count: Monitor::new(count),
        }
    }

    /// `countDown()`: lowers the count; at zero, releases every waiter. Nothing at zero.
    pub fn count_down(&self) {
        let mut c = self.count.lock();
        if *c > 0 {
            *c -= 1;
            if *c == 0 {
                drop(c);
                self.count.signal_all();
            }
        }
    }

    /// `getCount()`.
    pub fn get_count(&self) -> u64 {
        *self.count.lock()
    }

    /// `await()`: waits until the count is zero; `Err` if the thread is interrupted before or
    /// while it waits.
    pub fn await_(&self) -> Result<(), InterruptedException> {
        let mut c = self.count.lock();
        self.count
            .wait_while_interruptibly(&mut c, |c| *c > 0, None)
            .map(|_| ())
    }

    /// `await(timeout, unit)`: `Ok(true)` once the count is zero, `Ok(false)` at the timeout,
    /// `Err` if the thread is interrupted before or while it waits.
    pub fn await_timeout(&self, timeout: Duration) -> Result<bool, InterruptedException> {
        let deadline = Instant::now().checked_add(timeout);
        let mut c = self.count.lock();
        self.count
            .wait_while_interruptibly(&mut c, |c| *c > 0, deadline)
    }

    /// Guava's `Uninterruptibles.awaitUninterruptibly(latch, timeout, unit)`: like
    /// [`CountDownLatch::await_timeout`], but an interrupt does not end the wait; the thread's
    /// interrupt status is set again on return if it was interrupted.
    // PORT: Guava class Uninterruptibles, behaviour from its documented contract; not a port of its source
    pub fn await_uninterruptibly(&self, timeout: Duration) -> bool {
        let deadline = Instant::now().checked_add(timeout);
        let mut interrupted = false;
        let released = loop {
            let mut c = self.count.lock();
            match self
                .count
                .wait_while_interruptibly(&mut c, |c| *c > 0, deadline)
            {
                Ok(released) => break released,
                Err(InterruptedException) => interrupted = true,
            }
        };
        if interrupted {
            crate::thread_interrupt::interrupt_current();
        }
        released
    }
}

impl std::fmt::Debug for CountDownLatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CountDownLatch")
            .field("count", &self.get_count())
            .finish()
    }
}
