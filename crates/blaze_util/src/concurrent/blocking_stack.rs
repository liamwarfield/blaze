//! `BlockingStack`: a `BlockingQueue` with last-in, first-out order.
// Java: com/google/devtools/build/lib/concurrent/BlockingStack.java:26 BlockingStack

use std::time::Duration;

use super::blocking_queue::{BlockingQueue, Elements};
use crate::thread_interrupt::{self, InterruptedException};

/// A [`BlockingQueue`] with LIFO (last-in-first-out) ordering.
///
/// PORT: Java keeps a `LinkedBlockingDeque` and uses only its `*First` methods ("turning it into
/// a stack"); here the elements are a deque used at its front ([`Elements`], which is unbounded,
/// as `new LinkedBlockingDeque<>()` is).
// Java: com/google/devtools/build/lib/concurrent/BlockingStack.java:26 BlockingStack
pub struct BlockingStack<E> {
    deque: Elements<E>,
}

impl<E: Send + 'static> BlockingStack<E> {
    // Java: com/google/devtools/build/lib/concurrent/BlockingStack.java:30 BlockingStack.<init>
    pub fn new() -> BlockingStack<E> {
        BlockingStack {
            deque: Elements::new(),
        }
    }

    /// `iterator()`: the elements from the top of the stack down. PORT: a snapshot, where Java's
    /// iterator is weakly consistent.
    // Java: com/google/devtools/build/lib/concurrent/BlockingStack.java:35 BlockingStack.iterator
    pub fn iterator(&self) -> std::vec::IntoIter<E>
    where
        E: Clone,
    {
        self.deque.snapshot().into_iter()
    }

    /// `peek()`: the top of the stack, if any.
    // Java: com/google/devtools/build/lib/concurrent/BlockingStack.java:92 BlockingStack.peek
    pub fn peek(&self) -> Option<E>
    where
        E: Clone,
    {
        self.deque.with_front(|e| e.cloned())
    }

    /// `drainTo(c, maxElements)`.
    // Java: com/google/devtools/build/lib/concurrent/BlockingStack.java:86 BlockingStack.drainTo
    pub fn drain_to_max(&self, c: &mut Vec<E>, max_elements: usize) -> usize {
        let mut n = 0;
        while n < max_elements {
            match self.deque.poll_front() {
                Some(e) => {
                    c.push(e);
                    n += 1;
                }
                None => break,
            }
        }
        n
    }
}

impl<E: Send + 'static> Default for BlockingStack<E> {
    fn default() -> Self {
        BlockingStack::new()
    }
}

impl<E: Send + 'static> BlockingQueue<E> for BlockingStack<E> {
    // Java: com/google/devtools/build/lib/concurrent/BlockingStack.java:55 BlockingStack.offer
    fn offer_or_return(&self, e: E) -> Result<(), E> {
        self.deque.insert(e, true);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/concurrent/BlockingStack.java:45 BlockingStack.put
    fn put(&self, e: E) -> Result<(), InterruptedException> {
        self.deque.insert(e, true);
        Ok(())
    }

    // Java: com/google/devtools/build/lib/concurrent/BlockingStack.java:60 BlockingStack.take
    fn take(&self) -> Result<E, InterruptedException> {
        self.deque.take_front()
    }

    // Java: com/google/devtools/build/lib/concurrent/BlockingStack.java:71 BlockingStack.poll
    fn poll(&self) -> Option<E> {
        self.deque.poll_front()
    }

    // Java: com/google/devtools/build/lib/concurrent/BlockingStack.java:65 BlockingStack.poll
    fn poll_timeout(&self, timeout: Duration) -> Result<Option<E>, InterruptedException> {
        // `pollFirst` with a timeout takes the deque's lock interruptibly (JDK 25.0.1 java.base
        // java/util/concurrent/LinkedBlockingDeque.java:510): an interrupt already set ends the
        // call and is cleared, even when an element is there. `takeFirst` (:482) and `putFirst`
        // (:370) take the lock plainly, so `take` and `put` have no such check.
        if thread_interrupt::interrupted() {
            return Err(InterruptedException);
        }
        self.deque.poll_front_timeout(timeout)
    }

    // Java: com/google/devtools/build/lib/concurrent/BlockingStack.java:40 BlockingStack.size
    fn size(&self) -> usize {
        self.deque.size()
    }

    // Java: com/google/devtools/build/lib/concurrent/BlockingStack.java:76 BlockingStack.remainingCapacity
    fn remaining_capacity(&self) -> usize {
        i32::MAX as usize
    }

    // Java: com/google/devtools/build/lib/concurrent/BlockingStack.java:81 BlockingStack.drainTo
    fn drain_to(&self, c: &mut Vec<E>) -> usize {
        self.deque.drain_front(c)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::concurrent::executor::{Executor, ExecutorService};
    use crate::concurrent::named_fork_join_pool::new_named_pool;

    /// Not a Java test (BlockingStack has none at the pin): last in, first out.
    #[test]
    fn take_returns_the_last_element_put() {
        let s = BlockingStack::new();
        s.put(1).unwrap();
        s.offer(2);
        s.put(3).unwrap();
        assert_eq!(s.peek(), Some(3));
        assert_eq!(s.iterator().collect::<Vec<_>>(), vec![3, 2, 1]);
        assert_eq!(s.take().unwrap(), 3);
        assert_eq!(s.poll(), Some(2));
        let mut rest = Vec::new();
        assert_eq!(s.drain_to(&mut rest), 1);
        assert_eq!(rest, vec![1]);
        assert_eq!(s.poll(), None);
    }

    /// Not a Java test. LinkedBlockingDeque.java:510 (JDK 25.0.1): `pollFirst` with a timeout
    /// takes its lock interruptibly, so an interrupt already set ends it although an element is
    /// there; the flag is cleared and the element stays.
    #[test]
    fn blaze_only_timed_poll_fails_at_once_when_the_flag_is_set() {
        let s = BlockingStack::new();
        s.put(1).unwrap();
        thread_interrupt::interrupt_current();
        assert_eq!(
            s.poll_timeout(Duration::from_secs(10)),
            Err(InterruptedException)
        );
        assert!(!thread_interrupt::is_current_interrupted());
        assert_eq!(s.poll(), Some(1));
    }

    /// Not a Java test. LinkedBlockingDeque.java:482 and :370 (JDK 25.0.1): `takeFirst` and
    /// `putFirst` take their lock plainly, so with an element there `take` returns it and `put`
    /// inserts, and the interrupt stays set.
    #[test]
    fn blaze_only_take_and_put_ignore_a_set_flag_while_they_need_not_wait() {
        let s = BlockingStack::new();
        s.put(1).unwrap();
        thread_interrupt::interrupt_current();
        assert_eq!(s.take(), Ok(1));
        assert_eq!(s.put(2), Ok(()));
        assert!(thread_interrupt::is_current_interrupted());
        assert!(thread_interrupt::interrupted());
        assert_eq!(s.poll(), Some(2));
    }

    /// Not a Java test. JDK 25.0.1: a pool worker that waits in `takeFirst`
    /// (LinkedBlockingDeque.java:485-486) blocks through the pool's managed block
    /// (locks/AbstractQueuedSynchronizer.java:1747-1752), so a task queued behind it on a pool of
    /// one slot runs.
    #[test]
    fn blaze_only_a_pool_worker_waiting_in_take_lets_a_queued_task_run() {
        let pool = new_named_pool("stack-take-test", 1);
        let stack = Arc::new(BlockingStack::new());
        let (tx, rx) = std::sync::mpsc::channel();
        let started = Arc::new(AtomicBool::new(false));
        {
            let stack = stack.clone();
            let started = started.clone();
            pool.execute(Box::new(move || {
                started.store(true, Ordering::SeqCst);
                let _ = tx.send(stack.take());
            }));
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !started.load(Ordering::SeqCst) {
            assert!(
                std::time::Instant::now() < deadline,
                "the task did not start"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        {
            let stack = stack.clone();
            pool.execute(Box::new(move || stack.put(7).unwrap()));
        }
        let got = rx.recv_timeout(Duration::from_secs(10));
        if got.is_err() {
            // Frees the waiting task, so that the pool can end.
            stack.put(0).unwrap();
        }
        assert_eq!(got, Ok(Ok(7)), "the task queued behind the waiting one ran");
        pool.shutdown();
        assert!(
            pool.await_termination(Some(Duration::from_secs(30)))
                .expect("not interrupted"),
            "the pool terminates"
        );
    }
}
