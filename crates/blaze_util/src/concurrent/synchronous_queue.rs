//! `java.util.concurrent.SynchronousQueue` with the default policy (not fair), as a
//! [`BlockingQueue`]: a queue of no capacity, where every insertion is handed to a removal.
//!
//! PORT: JDK class `SynchronousQueue` (JDK 25.0.1 src.zip, SynchronousQueue.java); its results
//! are ported, not its structure. A call is matched with the waiting call of the other kind that
//! came last: the default constructor (:241) picks the stack transfer (`xferLifo`, :167). A call
//! that finds no partner fails at once (`offer`, `poll`, and `poll` with a zero timeout) or
//! waits on top of the waiting calls (`put`, `take`, `poll` with a timeout) until a partner takes
//! it, the thread is interrupted, or the timeout passes. A match that came first wins over an
//! interrupt, which then stays set. Left out: the fair mode, `offer` with a timeout, and the
//! `Collection` methods other than `drainTo`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::blocking_queue::BlockingQueue;
use super::fork_join_pool::managed_block;
use super::interruptible_wait::Monitor;
use crate::thread_interrupt::{self, InterruptedException};

/// A call that waits for its partner.
struct Waiter<E> {
    id: u64,
    /// An insertion (`put`) waits with its element; a removal waits with `None`.
    is_data: bool,
    item: Option<E>,
}

struct State<E> {
    /// The waiting calls, all of one kind, the latest last.
    waiting: Vec<Waiter<E>>,
    /// The waiting calls a partner has matched, by id: the element handed to a removal, `None`
    /// for an insertion whose element was taken.
    matched: HashMap<u64, Option<E>>,
    next_id: u64,
}

/// How long a call with no partner waits.
enum Wait {
    No,
    Untimed,
    Until(Instant),
}

/// The end of a transfer.
enum Transfer<E> {
    /// Matched: the element a removal got, `None` for an insertion.
    Matched(Option<E>),
    /// No partner in time: the insertion's element back.
    Failed(Option<E>),
    /// Interrupted while it waited (the interrupt status cleared): the insertion's element back.
    Interrupted(Option<E>),
}

/// `java.util.concurrent.SynchronousQueue<E>`, `new SynchronousQueue<>()` (see the module note).
// Java (JDK 25.0.1): java.base java/util/concurrent/SynchronousQueue.java:93 SynchronousQueue
pub struct SynchronousQueue<E> {
    monitor: Arc<Monitor<State<E>>>,
}

impl<E: Send + 'static> SynchronousQueue<E> {
    /// `new SynchronousQueue<>()`: the policy that is not fair.
    // Java (JDK 25.0.1): java.base java/util/concurrent/SynchronousQueue.java:241 SynchronousQueue.<init>
    pub fn new() -> SynchronousQueue<E> {
        SynchronousQueue {
            monitor: Monitor::new(State {
                waiting: Vec::new(),
                matched: HashMap::new(),
                next_id: 0,
            }),
        }
    }

    /// The transfer of an insertion (`e` set) or a removal (`e` empty): matched with the latest
    /// waiting call of the other kind, else failed or waiting as `wait` says.
    // Java (JDK 25.0.1): java.base java/util/concurrent/SynchronousQueue.java:167 SynchronousQueue.Transferer.xferLifo
    fn transfer(&self, e: Option<E>, wait: Wait) -> Transfer<E> {
        let is_data = e.is_some();
        let (id, deadline) = {
            let mut st = self.monitor.lock();
            if st.waiting.last().is_some_and(|top| top.is_data != is_data) {
                let top = st.waiting.pop().expect("a waiting call");
                let got = if is_data {
                    st.matched.insert(top.id, e);
                    None
                } else {
                    st.matched.insert(top.id, None);
                    top.item
                };
                drop(st);
                self.monitor.signal_all();
                return Transfer::Matched(got);
            }
            let deadline = match wait {
                Wait::No => return Transfer::Failed(e),
                Wait::Untimed => None,
                Wait::Until(deadline) => Some(deadline),
            };
            let id = st.next_id;
            st.next_id += 1;
            st.waiting.push(Waiter {
                id,
                is_data,
                item: e,
            });
            (id, deadline)
        };
        match deadline {
            // The untimed wait blocks through `ForkJoinPool.managedBlock` on a worker of a pool,
            // the timed one parks (LinkedTransferQueue.java:448-458 `DualNode.await`).
            None => managed_block(false, || self.await_match(id, None)),
            Some(_) => self.await_match(id, deadline),
        }
    }

    /// Waits until the waiting call `id` is matched, its thread is interrupted, or `deadline`
    /// passes; an unmatched call leaves the waiting calls.
    // Java (JDK 25.0.1): java.base java/util/concurrent/LinkedTransferQueue.java:423 LinkedTransferQueue.DualNode.await
    fn await_match(&self, id: u64, deadline: Option<Instant>) -> Transfer<E> {
        let mut st = self.monitor.lock();
        let waited = self.monitor.wait_while_interruptibly(
            &mut st,
            |st| !st.matched.contains_key(&id),
            deadline,
        );
        // The match is looked for first (:432): a match wins over an interrupt, and the
        // interrupt status, cleared by the wait, is set again.
        if let Some(got) = st.matched.remove(&id) {
            if waited.is_err() {
                thread_interrupt::interrupt_current();
            }
            return Transfer::Matched(got);
        }
        // Cancelled (:443-446).
        let position = st
            .waiting
            .iter()
            .position(|w| w.id == id)
            .expect("an unmatched call is still waiting");
        let item = st.waiting.remove(position).item;
        match waited {
            Err(InterruptedException) => Transfer::Interrupted(item),
            Ok(_) => Transfer::Failed(item),
        }
    }
}

impl<E: Send + 'static> SynchronousQueue<E> {
    /// The calls waiting for a partner (for tests).
    #[cfg(test)]
    fn waiting_for_testing(&self) -> usize {
        self.monitor.lock().waiting.len()
    }
}

impl<E: Send + 'static> Default for SynchronousQueue<E> {
    fn default() -> Self {
        SynchronousQueue::new()
    }
}

impl<E: Send + 'static> BlockingQueue<E> for SynchronousQueue<E> {
    /// Hands `e` to a waiting removal, if there is one.
    // Java (JDK 25.0.1): java.base java/util/concurrent/SynchronousQueue.java:302 SynchronousQueue.offer
    fn offer_or_return(&self, e: E) -> Result<(), E> {
        match self.transfer(Some(e), Wait::No) {
            Transfer::Matched(_) => Ok(()),
            Transfer::Failed(item) | Transfer::Interrupted(item) => {
                Err(item.expect("an insertion has its element"))
            }
        }
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/SynchronousQueue.java:263 SynchronousQueue.put
    fn put(&self, e: E) -> Result<(), InterruptedException> {
        // An interrupt already set ends the call (:265).
        if thread_interrupt::interrupted() {
            return Err(InterruptedException);
        }
        match self.transfer(Some(e), Wait::Untimed) {
            Transfer::Matched(_) => Ok(()),
            Transfer::Interrupted(_) => Err(InterruptedException),
            Transfer::Failed(_) => unreachable!("an untimed wait ends matched or interrupted"),
        }
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/SynchronousQueue.java:315 SynchronousQueue.take
    fn take(&self) -> Result<E, InterruptedException> {
        // An interrupt already set ends the call (:317).
        if thread_interrupt::interrupted() {
            return Err(InterruptedException);
        }
        match self.transfer(None, Wait::Untimed) {
            Transfer::Matched(got) => Ok(got.expect("a removal gets an element")),
            Transfer::Interrupted(_) => Err(InterruptedException),
            Transfer::Failed(_) => unreachable!("an untimed wait ends matched or interrupted"),
        }
    }

    /// Takes the element of a waiting insertion, if there is one.
    // Java (JDK 25.0.1): java.base java/util/concurrent/SynchronousQueue.java:351 SynchronousQueue.poll
    fn poll(&self) -> Option<E> {
        match self.transfer(None, Wait::No) {
            Transfer::Matched(got) => got,
            Transfer::Failed(_) | Transfer::Interrupted(_) => None,
        }
    }

    // Java (JDK 25.0.1): java.base java/util/concurrent/SynchronousQueue.java:335 SynchronousQueue.poll
    fn poll_timeout(&self, timeout: Duration) -> Result<Option<E>, InterruptedException> {
        // A zero timeout does not wait (:337, and `xferLifo` with no time left, :186).
        let wait = match Instant::now().checked_add(timeout) {
            _ if timeout.is_zero() => Wait::No,
            Some(deadline) => Wait::Until(deadline),
            None => Wait::Untimed,
        };
        match self.transfer(None, wait) {
            Transfer::Matched(got) => Ok(got),
            Transfer::Interrupted(_) => Err(InterruptedException),
            // No element: the call fails if the thread is interrupted, clearing the flag
            // (:338-340).
            Transfer::Failed(_) => {
                if thread_interrupt::interrupted() {
                    Err(InterruptedException)
                } else {
                    Ok(None)
                }
            }
        }
    }

    /// Always 0 (:371).
    fn size(&self) -> usize {
        0
    }

    /// Always 0 (:381).
    fn remaining_capacity(&self) -> usize {
        0
    }

    /// The elements of the waiting insertions, taken one `poll` at a time (:514-521).
    // Java (JDK 25.0.1): java.base java/util/concurrent/SynchronousQueue.java:514 SynchronousQueue.drainTo
    fn drain_to(&self, c: &mut Vec<E>) -> usize {
        let mut n = 0;
        while let Some(e) = self.poll() {
            c.push(e);
            n += 1;
        }
        n
    }
}

// The expectations below are the JDK 25.0.1 lines each test cites (src.zip,
// java/util/concurrent/SynchronousQueue.java and LinkedTransferQueue.java). Bazel's tree has no
// test of this JDK class, hence the `blaze_only_` names. Not oracle-checked, except the tests
// that cite the record ~/.cache/blaze/work/i3/java-concurrent-record/record.txt (sha256
// 9315013a…), made by scripts/java-concurrent-record on the oracle's embedded JDK 25.0.2.
#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Instant;

    use super::*;
    use crate::concurrent::executor::{Executor, ExecutorService};
    use crate::concurrent::named_fork_join_pool::new_named_pool;
    use crate::thread_interrupt::ThreadInterrupt;

    /// Waits until `f` holds, failing after thirty seconds.
    fn eventually(f: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !f() {
            assert!(Instant::now() < deadline, "condition not reached");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Starts a thread that takes from `queue`, and waits until it waits.
    fn waiting_taker(
        queue: &Arc<SynchronousQueue<i32>>,
    ) -> std::thread::JoinHandle<Result<i32, InterruptedException>> {
        let before = queue.waiting_for_testing();
        let taker = {
            let queue = Arc::clone(queue);
            std::thread::spawn(move || queue.take())
        };
        eventually(|| queue.waiting_for_testing() == before + 1);
        taker
    }

    // :302-305, :351-353 with :186: with no partner, offer fails and poll finds nothing, at once
    // (the record, line 6); the queue reports no element and no room (:361-383), and drainTo
    // moves nothing (:514-521).
    #[test]
    fn blaze_only_offer_and_poll_without_a_partner_fail_at_once() {
        let queue = SynchronousQueue::new();
        assert!(!queue.offer(1));
        assert_eq!(queue.offer_or_return(2), Err(2));
        assert_eq!(queue.poll(), None);
        assert_eq!(queue.poll_timeout(Duration::ZERO), Ok(None));
        assert_eq!(queue.size(), 0);
        assert!(queue.is_empty());
        assert_eq!(queue.remaining_capacity(), 0);
        let mut drained = Vec::new();
        assert_eq!(queue.drain_to(&mut drained), 0);
        assert_eq!(queue.waiting_for_testing(), 0);
    }

    // :263-271 and :315-323: put waits for a take and hands it its element.
    #[test]
    fn blaze_only_put_hands_its_element_to_a_take() {
        let queue = Arc::new(SynchronousQueue::new());
        let taker = waiting_taker(&queue);
        assert_eq!(queue.put(5), Ok(()));
        assert_eq!(taker.join().unwrap(), Ok(5));
        let putter = {
            let queue = Arc::clone(&queue);
            std::thread::spawn(move || queue.put(6))
        };
        eventually(|| queue.waiting_for_testing() == 1);
        assert_eq!(queue.take(), Ok(6));
        assert_eq!(putter.join().unwrap(), Ok(()));
    }

    // :167-185 (`xferLifo`): the waiting take that came last is matched first (the record, line
    // 7).
    #[test]
    fn blaze_only_the_latest_waiting_take_is_matched_first() {
        let queue = Arc::new(SynchronousQueue::new());
        let first = waiting_taker(&queue);
        let second = waiting_taker(&queue);
        assert!(queue.offer(1));
        assert_eq!(second.join().unwrap(), Ok(1));
        assert!(queue.offer(2));
        assert_eq!(first.join().unwrap(), Ok(2));
        assert!(!queue.offer(3));
    }

    // :167-185 with :514-521: poll, and drainTo through it, take from the waiting put that came
    // last first (the record, line 8).
    #[test]
    fn blaze_only_drain_to_takes_the_latest_waiting_put_first() {
        let queue = Arc::new(SynchronousQueue::new());
        let mut putters = Vec::new();
        for (i, e) in ['a', 'b', 'c'].into_iter().enumerate() {
            let q = Arc::clone(&queue);
            putters.push(std::thread::spawn(move || q.put(e)));
            eventually(|| queue.waiting_for_testing() == i + 1);
        }
        assert_eq!(queue.poll(), Some('c'));
        let mut drained = Vec::new();
        assert_eq!(queue.drain_to(&mut drained), 2);
        assert_eq!(drained, vec!['b', 'a']);
        for putter in putters {
            assert_eq!(putter.join().unwrap(), Ok(()));
        }
    }

    // :265 and :317: put and take with the interrupt set fail at once, clearing it, and leave
    // nothing waiting.
    #[test]
    fn blaze_only_put_and_take_fail_at_once_when_the_flag_is_set() {
        let queue = SynchronousQueue::new();
        thread_interrupt::interrupt_current();
        assert_eq!(queue.put(1), Err(InterruptedException));
        assert!(!thread_interrupt::is_current_interrupted());
        thread_interrupt::interrupt_current();
        assert_eq!(queue.take(), Err(InterruptedException));
        assert!(!thread_interrupt::is_current_interrupted());
        assert_eq!(queue.waiting_for_testing(), 0);
    }

    // LinkedTransferQueue.java:443-446 with SynchronousQueue.java:318-322: an interrupt ends a
    // waiting take, which leaves the waiting calls; a later offer finds no partner.
    #[test]
    fn blaze_only_an_interrupt_ends_a_waiting_take() {
        let queue = Arc::new(SynchronousQueue::<i32>::new());
        let (tx, rx) = mpsc::channel();
        let taker = {
            let queue = Arc::clone(&queue);
            std::thread::spawn(move || {
                tx.send(ThreadInterrupt::current()).unwrap();
                let taken = queue.take();
                (taken, thread_interrupt::is_current_interrupted())
            })
        };
        let interrupt = rx.recv().unwrap();
        eventually(|| queue.waiting_for_testing() == 1);
        interrupt.interrupt();
        assert_eq!(taker.join().unwrap(), (Err(InterruptedException), false));
        assert_eq!(queue.waiting_for_testing(), 0);
        assert!(!queue.offer(1));
    }

    // :335-341 with LinkedTransferQueue.java:443-446: a poll with a timeout and no partner waits,
    // then finds nothing and leaves the waiting calls.
    #[test]
    fn blaze_only_poll_with_a_timeout_and_no_partner_times_out() {
        let queue = SynchronousQueue::<i32>::new();
        let start = Instant::now();
        assert_eq!(queue.poll_timeout(Duration::from_millis(50)), Ok(None));
        assert!(start.elapsed() >= Duration::from_millis(50));
        assert_eq!(queue.waiting_for_testing(), 0);
    }

    // :337-340 with :186: a poll with a zero timeout does not wait, and with the interrupt set it
    // fails, clearing it; a poll with a timeout takes a waiting put's element even then, leaving
    // the interrupt set.
    #[test]
    fn blaze_only_poll_with_a_timeout_and_the_flag_set() {
        let queue = Arc::new(SynchronousQueue::new());
        thread_interrupt::interrupt_current();
        assert_eq!(
            queue.poll_timeout(Duration::ZERO),
            Err(InterruptedException)
        );
        assert!(!thread_interrupt::is_current_interrupted());
        let putter = {
            let queue = Arc::clone(&queue);
            std::thread::spawn(move || queue.put(4))
        };
        eventually(|| queue.waiting_for_testing() == 1);
        thread_interrupt::interrupt_current();
        assert_eq!(queue.poll_timeout(Duration::from_secs(1)), Ok(Some(4)));
        assert!(thread_interrupt::interrupted(), "the interrupt stays set");
        assert_eq!(putter.join().unwrap(), Ok(()));
    }

    // LinkedTransferQueue.java:453-456: an untimed take on a worker of a pool blocks through
    // `managedBlock`, so a task queued behind it on a one-thread pool runs and hands it an
    // element.
    #[test]
    fn blaze_only_take_on_a_pool_worker_is_a_managed_block() {
        let queue = Arc::new(SynchronousQueue::new());
        let pool = new_named_pool("synchronous-queue-test", 1);
        let (tx, rx) = mpsc::channel();
        {
            let queue = Arc::clone(&queue);
            pool.execute(Box::new(move || tx.send(queue.take()).unwrap()));
        }
        eventually(|| queue.waiting_for_testing() == 1);
        {
            let queue = Arc::clone(&queue);
            pool.execute(Box::new(move || queue.put(8).unwrap()));
        }
        assert_eq!(rx.recv_timeout(Duration::from_secs(30)).unwrap(), Ok(8));
        pool.shutdown();
        assert!(
            pool.await_termination(Some(Duration::from_secs(30)))
                .expect("not interrupted")
        );
    }
}
