//! `java.util.concurrent.BlockingQueue` and `LinkedBlockingQueue`, as far as the executors of
//! this module use them.
//!
//! PORT: JDK interface `BlockingQueue` and class `LinkedBlockingQueue`, behaviour from their
//! documented contract; not a port of their source. Here: `offer`, `put`, `take`, `poll`,
//! `poll` with a timeout, `size`, `isEmpty`, `remainingCapacity`, `drainTo`. Left out: `add`,
//! `remove`, `element`, `peek` (Bazel's `BlockingStack` has its own), `contains`, `iterator`,
//! `toArray`, the bounded constructor (Bazel's executors use only the unbounded one).

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::interruptible_wait::Monitor;
use crate::thread_interrupt::InterruptedException;

/// `java.util.concurrent.BlockingQueue<E>`.
// PORT: JDK class BlockingQueue, behaviour from its documented contract; not a port of its source
pub trait BlockingQueue<E>: Send + Sync {
    /// `offer(e)`: inserts `e` if there is room at once; `true` if inserted.
    fn offer(&self, e: E) -> bool;

    /// `put(e)`: inserts `e`, waiting for room; `Err` if interrupted.
    fn put(&self, e: E) -> Result<(), InterruptedException>;

    /// `take()`: removes the head, waiting for one; `Err` if interrupted.
    fn take(&self) -> Result<E, InterruptedException>;

    /// `poll()`: removes the head if there is one.
    fn poll(&self) -> Option<E>;

    /// `poll(timeout, unit)`: removes the head, waiting at most `timeout`; `Ok(None)` at the
    /// timeout, `Err` if interrupted.
    fn poll_timeout(&self, timeout: Duration) -> Result<Option<E>, InterruptedException>;

    /// `size()`.
    fn size(&self) -> usize;

    /// `isEmpty()`.
    fn is_empty(&self) -> bool {
        self.size() == 0
    }

    /// `remainingCapacity()`: `Integer.MAX_VALUE` for an unbounded queue.
    fn remaining_capacity(&self) -> usize;

    /// `drainTo(c)`: removes every element, in the queue's order, into `c`; their count.
    fn drain_to(&self, c: &mut Vec<E>) -> usize;
}

/// The elements of an unbounded queue taken from one end, with its condition.
pub(super) struct Elements<E> {
    monitor: Arc<Monitor<VecDeque<E>>>,
}

impl<E: Send + 'static> Elements<E> {
    pub(super) fn new() -> Elements<E> {
        Elements {
            monitor: Monitor::new(VecDeque::new()),
        }
    }

    pub(super) fn insert(&self, e: E, at_front: bool) {
        let mut q = self.monitor.lock();
        if at_front {
            q.push_front(e);
        } else {
            q.push_back(e);
        }
        drop(q);
        self.monitor.signal_all();
    }

    pub(super) fn take_front(&self) -> Result<E, InterruptedException> {
        let mut q = self.monitor.lock();
        self.monitor
            .wait_while_interruptibly(&mut q, |q| q.is_empty(), None)?;
        Ok(q.pop_front().expect("not empty"))
    }

    pub(super) fn poll_front(&self) -> Option<E> {
        self.monitor.lock().pop_front()
    }

    pub(super) fn poll_front_timeout(
        &self,
        timeout: Duration,
    ) -> Result<Option<E>, InterruptedException> {
        let deadline = Instant::now() + timeout;
        let mut q = self.monitor.lock();
        if !self
            .monitor
            .wait_while_interruptibly(&mut q, |q| q.is_empty(), Some(deadline))?
        {
            return Ok(None);
        }
        Ok(q.pop_front())
    }

    pub(super) fn size(&self) -> usize {
        self.monitor.lock().len()
    }

    pub(super) fn drain_front(&self, c: &mut Vec<E>) -> usize {
        let mut q = self.monitor.lock();
        let n = q.len();
        c.extend(q.drain(..));
        n
    }

    pub(super) fn with_front<R>(&self, f: impl FnOnce(Option<&E>) -> R) -> R {
        f(self.monitor.lock().front())
    }

    pub(super) fn snapshot(&self) -> Vec<E>
    where
        E: Clone,
    {
        self.monitor.lock().iter().cloned().collect()
    }
}

/// `java.util.concurrent.LinkedBlockingQueue<E>`, unbounded (`new LinkedBlockingQueue<>()`):
/// elements are taken in the order they were put.
// PORT: JDK class LinkedBlockingQueue, behaviour from its documented contract; not a port of its source
pub struct LinkedBlockingQueue<E> {
    elements: Elements<E>,
}

impl<E: Send + 'static> LinkedBlockingQueue<E> {
    /// `new LinkedBlockingQueue<>()`.
    pub fn new() -> LinkedBlockingQueue<E> {
        LinkedBlockingQueue {
            elements: Elements::new(),
        }
    }
}

impl<E: Send + 'static> Default for LinkedBlockingQueue<E> {
    fn default() -> Self {
        LinkedBlockingQueue::new()
    }
}

impl<E: Send + 'static> BlockingQueue<E> for LinkedBlockingQueue<E> {
    fn offer(&self, e: E) -> bool {
        self.elements.insert(e, false);
        true
    }

    fn put(&self, e: E) -> Result<(), InterruptedException> {
        self.elements.insert(e, false);
        Ok(())
    }

    fn take(&self) -> Result<E, InterruptedException> {
        self.elements.take_front()
    }

    fn poll(&self) -> Option<E> {
        self.elements.poll_front()
    }

    fn poll_timeout(&self, timeout: Duration) -> Result<Option<E>, InterruptedException> {
        self.elements.poll_front_timeout(timeout)
    }

    fn size(&self) -> usize {
        self.elements.size()
    }

    fn remaining_capacity(&self) -> usize {
        i32::MAX as usize
    }

    fn drain_to(&self, c: &mut Vec<E>) -> usize {
        self.elements.drain_front(c)
    }
}
