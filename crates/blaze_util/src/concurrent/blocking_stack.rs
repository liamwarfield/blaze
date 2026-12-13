//! `BlockingStack`: a `BlockingQueue` with last-in, first-out order.
// Java: com/google/devtools/build/lib/concurrent/BlockingStack.java:26 BlockingStack

use std::time::Duration;

use super::blocking_queue::{BlockingQueue, Elements};
use crate::thread_interrupt::InterruptedException;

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
    fn offer(&self, e: E) -> bool {
        self.deque.insert(e, true);
        true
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
    use super::*;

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
}
