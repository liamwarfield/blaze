//! `java.util.concurrent.BlockingQueue` and `LinkedBlockingQueue`, as far as the executors of
//! this module use them.
//!
//! PORT: JDK interface `BlockingQueue` and class `LinkedBlockingQueue`, behaviour from their
//! documented contract; not a port of their source, except the bounded queue and the interrupt
//! checks on entry, which cite the JDK 25.0.1 source lines they follow. Here: `offer`, `put`,
//! `take`, `poll`, `poll` with a timeout, `size`, `isEmpty`, `remainingCapacity`, `drainTo`, and
//! the bounded constructor (the queue of aquery's streamed output,
//! StreamedConsumingOutputHandler.java:51, :95). Left out: `add`, `remove`, `element`, `peek`
//! (Bazel's `BlockingStack` has its own), `contains`, `iterator`, `toArray`.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::fork_join_pool::managed_block;
use super::interruptible_wait::Monitor;
use crate::thread_interrupt::{self, InterruptedException};

/// `java.util.concurrent.BlockingQueue<E>`.
// PORT: JDK class BlockingQueue, behaviour from its documented contract; not a port of its source
pub trait BlockingQueue<E>: Send + Sync {
    /// `offer(e)`: inserts `e` if there is room at once; `true` if inserted.
    fn offer(&self, e: E) -> bool {
        self.offer_or_return(e).is_ok()
    }

    /// `offer(e)`, with `e` given back when it is not inserted: Java's caller still holds it
    /// after a `false` (a `ThreadPoolExecutor` hands the task on to a new thread or to its
    /// rejection handler).
    fn offer_or_return(&self, e: E) -> Result<(), E>;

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

    /// `put(e)` of a bounded queue: waits while the queue holds `capacity` elements. `Err` if the
    /// thread is interrupted on entry (the put lock is taken interruptibly, which clears the flag) or
    /// while it waits.
    // Java (JDK 25.0.1): java.base java/util/concurrent/LinkedBlockingQueue.java:326 LinkedBlockingQueue.put
    pub(super) fn put_bounded(&self, e: E, capacity: usize) -> Result<(), InterruptedException> {
        // The lock is taken interruptibly (:332): an interrupt already set ends the call, room or
        // not.
        if thread_interrupt::interrupted() {
            return Err(InterruptedException);
        }
        // Waits for room while the queue is full (:342-343), then inserts.
        self.wait_untimed(|q| q.len() >= capacity, |q| q.push_back(e))?;
        self.monitor.signal_all();
        Ok(())
    }

    /// Runs `then` on the elements once `waiting` no longer holds, waiting with no time limit
    /// while it does: the JDK's untimed wait on a lock's condition (`ConditionObject.await`,
    /// locks/AbstractQueuedSynchronizer.java:1734). On a thread that holds a slot of a pool the
    /// wait is a managed block ([`managed_block`]), as the JDK's await blocks through
    /// `ForkJoinPool.managedBlock` (:1747-1752; ForkJoinPool.java:4303-4311): the thread gives
    /// its slot back while it waits, and the pool may start a worker for its queued tasks.
    /// Elsewhere, and inside another block, it just waits. `Err` if the thread is interrupted
    /// when the wait begins (await checks the flag first, :1735-1736) or while it waits.
    ///
    /// The block begins only when a wait is needed (Java calls await only inside its loop on the
    /// guard) and after the lock is released (`enableWait`, :1604, releases it before the block);
    /// `waiting` is checked again under the lock when the block has begun. The timed wait
    /// (`awaitNanos`, :1786) parks without a managed block, so [`Elements::poll_front_timeout`]
    /// does not use this.
    // PORT: managed_block stands for the JDK's managedBlock here; its spare-worker policy is the
    // pool's (fork_join_pool.rs, module note), not tryCompensate's (ForkJoinPool.java:2186). The
    // pool may start a worker for the queued tasks when the thread gives back its slot, but none
    // while the pool's SpareThreadBudget is at its cap: this block is not forced.
    // After the block the thread waits for a free slot before it runs on, where Java's thread
    // adds its active count back and runs on at once (ForkJoinPool.java:4314-4333).
    fn wait_untimed<R>(
        &self,
        mut waiting: impl FnMut(&mut VecDeque<E>) -> bool,
        then: impl FnOnce(&mut VecDeque<E>) -> R,
    ) -> Result<R, InterruptedException> {
        {
            let mut q = self.monitor.lock();
            if !waiting(&mut q) {
                return Ok(then(&mut q));
            }
        }
        if thread_interrupt::interrupted() {
            return Err(InterruptedException);
        }
        managed_block(false, || {
            let mut q = self.monitor.lock();
            self.monitor
                .wait_while_interruptibly(&mut q, &mut waiting, None)?;
            Ok(then(&mut q))
        })
    }

    /// `offer(e)` of a bounded queue: `e` given back if the queue holds `capacity` elements.
    // Java (JDK 25.0.1): java.base java/util/concurrent/LinkedBlockingQueue.java:403 LinkedBlockingQueue.offer
    pub(super) fn offer_bounded(&self, e: E, capacity: usize) -> Result<(), E> {
        let mut q = self.monitor.lock();
        if q.len() >= capacity {
            return Err(e);
        }
        q.push_back(e);
        drop(q);
        self.monitor.signal_all();
        Ok(())
    }

    /// Wakes the threads that wait for room after an element left (`signalNotFull`). One
    /// condition serves both waits here; every waiter rechecks its own.
    // Java (JDK 25.0.1): java.base java/util/concurrent/LinkedBlockingQueue.java:186 LinkedBlockingQueue.signalNotFull
    pub(super) fn signal_not_full(&self) {
        self.monitor.signal_all();
    }

    /// Removes the head, waiting while there is none: `LinkedBlockingQueue.take` (:434-436) and
    /// `LinkedBlockingDeque.takeFirst` (:485-486) wait on their `notEmpty` condition with no time
    /// limit ([`Elements::wait_untimed`]).
    pub(super) fn take_front(&self) -> Result<E, InterruptedException> {
        self.wait_untimed(|q| q.is_empty(), |q| q.pop_front().expect("not empty"))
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

/// `java.util.concurrent.LinkedBlockingQueue<E>`, unbounded (`new LinkedBlockingQueue<>()`) or
/// bounded (`new LinkedBlockingQueue<>(capacity)`): elements are taken in the order they were
/// put.
// PORT: JDK class LinkedBlockingQueue, behaviour from its documented contract; not a port of its source
pub struct LinkedBlockingQueue<E> {
    elements: Elements<E>,
    /// `capacity`; `None` for the unbounded queue (`Integer.MAX_VALUE`).
    capacity: Option<usize>,
}

impl<E: Send + 'static> LinkedBlockingQueue<E> {
    /// `new LinkedBlockingQueue<>()`.
    pub fn new() -> LinkedBlockingQueue<E> {
        LinkedBlockingQueue {
            elements: Elements::new(),
            capacity: None,
        }
    }

    /// `new LinkedBlockingQueue<>(capacity)`: `put` waits while the queue holds `capacity`
    /// elements and `offer` refuses then.
    // Java (JDK 25.0.1): java.base java/util/concurrent/LinkedBlockingQueue.java:255 LinkedBlockingQueue.<init>
    pub fn with_capacity(capacity: usize) -> LinkedBlockingQueue<E> {
        // A capacity that is not positive is refused (:256).
        crate::check_argument!(capacity > 0);
        LinkedBlockingQueue {
            elements: Elements::new(),
            capacity: Some(capacity),
        }
    }

    /// After an element left a bounded queue: wake the threads waiting for room.
    fn after_removal(&self) {
        if self.capacity.is_some() {
            self.elements.signal_not_full();
        }
    }
}

impl<E: Send + 'static> Default for LinkedBlockingQueue<E> {
    fn default() -> Self {
        LinkedBlockingQueue::new()
    }
}

impl<E: Send + 'static> BlockingQueue<E> for LinkedBlockingQueue<E> {
    fn offer_or_return(&self, e: E) -> Result<(), E> {
        match self.capacity {
            None => {
                self.elements.insert(e, false);
                Ok(())
            }
            Some(capacity) => self.elements.offer_bounded(e, capacity),
        }
    }

    fn put(&self, e: E) -> Result<(), InterruptedException> {
        match self.capacity {
            None => {
                // The unbounded queue is the same class with capacity `Integer.MAX_VALUE`, and its
                // put lock is taken interruptibly as well (LinkedBlockingQueue.java:332, JDK
                // 25.0.1): an interrupt already set ends the call and is cleared, and nothing is
                // inserted.
                if thread_interrupt::interrupted() {
                    return Err(InterruptedException);
                }
                self.elements.insert(e, false);
                Ok(())
            }
            Some(capacity) => self.elements.put_bounded(e, capacity),
        }
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/LinkedBlockingQueue.java:427 LinkedBlockingQueue.take
    fn take(&self) -> Result<E, InterruptedException> {
        // The take lock is taken interruptibly (:432): an interrupt already set ends the call and
        // is cleared, even when an element is there; the element stays.
        if thread_interrupt::interrupted() {
            return Err(InterruptedException);
        }
        let e = self.elements.take_front()?;
        self.after_removal();
        Ok(e)
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/LinkedBlockingQueue.java:474 LinkedBlockingQueue.poll
    fn poll(&self) -> Option<E> {
        let e = self.elements.poll_front();
        if e.is_some() {
            self.after_removal();
        }
        e
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/LinkedBlockingQueue.java:449 LinkedBlockingQueue.poll
    fn poll_timeout(&self, timeout: Duration) -> Result<Option<E>, InterruptedException> {
        // The take lock is taken interruptibly (:455): an interrupt already set ends the call and
        // is cleared, even when an element is there; the element stays.
        if thread_interrupt::interrupted() {
            return Err(InterruptedException);
        }
        let e = self.elements.poll_front_timeout(timeout)?;
        if e.is_some() {
            self.after_removal();
        }
        Ok(e)
    }

    fn size(&self) -> usize {
        self.elements.size()
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/LinkedBlockingQueue.java:315 LinkedBlockingQueue.remainingCapacity
    fn remaining_capacity(&self) -> usize {
        match self.capacity {
            None => i32::MAX as usize,
            Some(capacity) => capacity - self.elements.size(),
        }
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/LinkedBlockingQueue.java:688 LinkedBlockingQueue.drainTo
    fn drain_to(&self, c: &mut Vec<E>) -> usize {
        let n = self.elements.drain_front(c);
        if n > 0 {
            self.after_removal();
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use std::sync::atomic::{AtomicBool, Ordering};

    use super::{BlockingQueue, LinkedBlockingQueue};
    use crate::concurrent::executor::{Executor, ExecutorService};
    use crate::concurrent::fork_join_pool::{ForkJoinPool, managed_block};
    use crate::concurrent::named_fork_join_pool::new_named_pool;
    use crate::thread_interrupt::{self, InterruptedException, ThreadInterrupt};

    /// Waits until `f` holds, failing after ten seconds.
    fn eventually(f: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !f() {
            assert!(
                std::time::Instant::now() < deadline,
                "condition not reached"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    // LinkedBlockingQueue.java:342-343 (JDK 25.0.1): put waits while the queue is full; a take
    // makes room (:186-190 signalNotFull).
    #[test]
    fn blaze_only_bounded_put_waits_for_a_take() {
        let queue = Arc::new(LinkedBlockingQueue::with_capacity(1));
        queue.put("a").unwrap();
        let putter = {
            let queue = queue.clone();
            std::thread::spawn(move || queue.put("b"))
        };
        std::thread::sleep(Duration::from_millis(100));
        assert!(!putter.is_finished());
        assert_eq!(queue.size(), 1);
        assert_eq!(queue.take(), Ok("a"));
        assert_eq!(putter.join().unwrap(), Ok(()));
        assert_eq!(queue.take(), Ok("b"));
    }

    // LinkedBlockingQueue.java:332 (JDK 25.0.1): put takes its lock interruptibly, so an
    // interrupt already set ends it even when there is room, and the flag is cleared.
    #[test]
    fn blaze_only_bounded_put_fails_at_once_when_the_flag_is_set() {
        let queue = LinkedBlockingQueue::with_capacity(2);
        thread_interrupt::interrupt_current();
        assert_eq!(queue.put(1), Err(InterruptedException));
        assert!(!thread_interrupt::is_current_interrupted());
        assert_eq!(queue.size(), 0);
        assert_eq!(queue.put(2), Ok(()));
        assert_eq!(queue.size(), 1);
    }

    // LinkedBlockingQueue.java:343 (JDK 25.0.1): an interrupt while put waits for room ends it.
    #[test]
    fn blaze_only_bounded_put_is_interrupted_while_it_waits() {
        let queue = Arc::new(LinkedBlockingQueue::with_capacity(1));
        queue.put(1).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let putter = {
            let queue = queue.clone();
            std::thread::spawn(move || {
                tx.send(ThreadInterrupt::current()).unwrap();
                queue.put(2)
            })
        };
        let handle = rx.recv().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        handle.interrupt();
        assert_eq!(putter.join().unwrap(), Err(InterruptedException));
        eventually(|| queue.size() == 1);
        assert_eq!(queue.poll(), Some(1));
        assert_eq!(queue.poll(), None);
    }

    // LinkedBlockingQueue.java:403 and :315 (JDK 25.0.1): offer refuses on a full queue, and the
    // remaining capacity is the capacity less the size.
    #[test]
    fn blaze_only_bounded_offer_on_a_full_queue_returns_false() {
        let queue = LinkedBlockingQueue::with_capacity(1);
        assert_eq!(queue.remaining_capacity(), 1);
        assert!(queue.offer('a'));
        assert!(!queue.offer('b'));
        assert_eq!(queue.remaining_capacity(), 0);
        let mut drained = Vec::new();
        assert_eq!(queue.drain_to(&mut drained), 1);
        assert_eq!(drained, vec!['a']);
        assert_eq!(queue.remaining_capacity(), 1);
    }

    // LinkedBlockingQueue.java:332 (JDK 25.0.1): the unbounded queue's put also takes its lock
    // interruptibly, so an interrupt already set ends it, clears the flag and inserts nothing.
    #[test]
    fn blaze_only_unbounded_put_fails_at_once_when_the_flag_is_set() {
        let queue = LinkedBlockingQueue::new();
        thread_interrupt::interrupt_current();
        assert_eq!(queue.put(1), Err(InterruptedException));
        assert!(!thread_interrupt::is_current_interrupted());
        assert_eq!(queue.size(), 0);
        assert_eq!(queue.put(2), Ok(()));
        assert_eq!(queue.size(), 1);
    }

    // LinkedBlockingQueue.java:432 (JDK 25.0.1): take takes its lock interruptibly, so an
    // interrupt already set ends it although an element is there; the flag is cleared and the
    // element stays.
    #[test]
    fn blaze_only_take_fails_at_once_when_the_flag_is_set() {
        let queue = LinkedBlockingQueue::new();
        queue.put(1).unwrap();
        thread_interrupt::interrupt_current();
        assert_eq!(queue.take(), Err(InterruptedException));
        assert!(!thread_interrupt::is_current_interrupted());
        assert_eq!(queue.size(), 1);
        assert_eq!(queue.take(), Ok(1));
    }

    // LinkedBlockingQueue.java:455 (JDK 25.0.1): poll with a timeout takes its lock
    // interruptibly, so an interrupt already set ends it although an element is there; the flag
    // is cleared and the element stays.
    #[test]
    fn blaze_only_timed_poll_fails_at_once_when_the_flag_is_set() {
        let queue = LinkedBlockingQueue::new();
        queue.put(1).unwrap();
        thread_interrupt::interrupt_current();
        assert_eq!(
            queue.poll_timeout(Duration::from_secs(10)),
            Err(InterruptedException)
        );
        assert!(!thread_interrupt::is_current_interrupted());
        assert_eq!(queue.size(), 1);
        assert_eq!(queue.poll_timeout(Duration::ZERO), Ok(Some(1)));
    }

    /// Ends `pool` and waits until it has terminated.
    fn shut_down(pool: &ForkJoinPool) {
        pool.shutdown();
        assert!(
            pool.await_termination(Some(Duration::from_secs(30)))
                .expect("not interrupted"),
            "the pool terminates"
        );
    }

    /// Runs `task` on `pool` and returns once it has begun.
    fn run_and_await_start(pool: &ForkJoinPool, task: impl FnOnce() + Send + 'static) {
        let started = Arc::new(AtomicBool::new(false));
        let flag = started.clone();
        pool.execute(Box::new(move || {
            flag.store(true, Ordering::SeqCst);
            task();
        }));
        eventually(|| started.load(Ordering::SeqCst));
    }

    // locks/AbstractQueuedSynchronizer.java:1747-1752 and ForkJoinPool.java:4303-4311 (JDK
    // 25.0.1): a pool worker that waits in take (LinkedBlockingQueue.java:434-435) blocks through
    // the pool's managed block, so a task queued behind it on a pool of one slot runs (review
    // 2026-12-23-aquery-parallel-output-d3, F1).
    #[test]
    fn blaze_only_a_pool_worker_waiting_in_take_lets_a_queued_task_run() {
        let pool = new_named_pool("queue-take-test", 1);
        let queue = Arc::new(LinkedBlockingQueue::new());
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let queue = queue.clone();
            run_and_await_start(&pool, move || {
                let _ = tx.send(queue.take());
            });
        }
        {
            let queue = queue.clone();
            pool.execute(Box::new(move || queue.put(7).unwrap()));
        }
        let got = rx.recv_timeout(Duration::from_secs(10));
        if got.is_err() {
            // Frees the waiting task, so that the pool can end.
            queue.put(0).unwrap();
        }
        assert_eq!(got, Ok(Ok(7)), "the task queued behind the waiting one ran");
        shut_down(&pool);
    }

    // The same for a bounded put that waits for room (LinkedBlockingQueue.java:342-343).
    #[test]
    fn blaze_only_a_pool_worker_waiting_in_a_bounded_put_lets_a_queued_task_run() {
        let pool = new_named_pool("queue-put-test", 1);
        let queue = Arc::new(LinkedBlockingQueue::with_capacity(1));
        queue.put(1).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let queue = queue.clone();
            run_and_await_start(&pool, move || {
                let _ = tx.send(queue.put(2));
            });
        }
        {
            let queue = queue.clone();
            pool.execute(Box::new(move || {
                let _ = queue.take();
            }));
        }
        let got = rx.recv_timeout(Duration::from_secs(10));
        if got.is_err() {
            // Makes room for the waiting task, so that the pool can end.
            let _ = queue.poll();
        }
        assert_eq!(
            got,
            Ok(Ok(())),
            "the task queued behind the waiting one ran"
        );
        shut_down(&pool);
        assert_eq!(queue.poll(), Some(2));
    }

    // locks/AbstractQueuedSynchronizer.java:1786-1805 (JDK 25.0.1): the timed wait parks with no
    // managed block, so a pool worker in a timed poll keeps its slot, and a task queued behind it
    // on a pool of one slot runs only after the poll has timed out.
    #[test]
    fn blaze_only_a_pool_worker_in_a_timed_poll_keeps_its_slot() {
        let pool = new_named_pool("queue-poll-test", 1);
        let queue = Arc::new(LinkedBlockingQueue::new());
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let queue = queue.clone();
            run_and_await_start(&pool, move || {
                let _ = tx.send(queue.poll_timeout(Duration::from_millis(300)));
            });
        }
        {
            let queue = queue.clone();
            pool.execute(Box::new(move || queue.put(5).unwrap()));
        }
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Ok(Ok(None)));
        shut_down(&pool);
        assert_eq!(queue.poll(), Some(5));
    }

    // A take inside a managed block the caller began itself blocks once: the inner block just
    // waits (fork_join_pool.rs, `managed_block`: inside another block `f` just runs).
    #[test]
    fn blaze_only_a_take_inside_a_managed_block_blocks_once() {
        let pool = new_named_pool("queue-nested-test", 1);
        let queue = Arc::new(LinkedBlockingQueue::new());
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let queue = queue.clone();
            run_and_await_start(&pool, move || {
                let _ = tx.send(managed_block(false, || queue.take()));
            });
        }
        {
            let queue = queue.clone();
            pool.execute(Box::new(move || queue.put(7).unwrap()));
        }
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Ok(Ok(7)));
        shut_down(&pool);
        assert_eq!(pool.measurements().peak_blocked, 1);
    }

    // LinkedBlockingQueue.java:256 (JDK 25.0.1): a capacity that is not positive is refused.
    #[test]
    #[should_panic(expected = "IllegalArgumentException")]
    fn blaze_only_bounded_queue_of_capacity_zero_is_refused() {
        let _ = LinkedBlockingQueue::<u8>::with_capacity(0);
    }
}
