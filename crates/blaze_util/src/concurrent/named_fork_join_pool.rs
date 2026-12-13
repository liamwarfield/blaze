//! Port of `NamedForkJoinPool`: a [`ForkJoinPool`] with support for thread naming.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::fork_join_pool::{ForkJoinPool, ForkJoinWorkerThreadFactory};

/// Creates a new `NamedForkJoinPool`: a pool of at most `num_threads` threads (see
/// [`ForkJoinPool`]) named `<name>-<n>`, `n` counting from 0, with `asyncMode` false and no
/// uncaught exception handler of its own.
///
/// `name`: a string identifying the pool. It must not contain any formatting parameters.
///
/// PORT: Java's `NamedForkJoinPool` is a subclass of `ForkJoinPool` that adds only its
/// constructor; this returns the pool.
// Java: com/google/devtools/build/lib/concurrent/NamedForkJoinPool.java:30 NamedForkJoinPool.newNamedPool
pub fn new_named_pool(name: &str, num_threads: usize) -> Arc<ForkJoinPool> {
    Arc::new(new_pool(name, num_threads))
}

/// [`new_named_pool`] whose workers have a stack of `stack_size` bytes.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7): see
/// [`ForkJoinWorkerThreadFactory::stack_size`].
pub fn new_named_pool_with_stack_size(
    name: &str,
    num_threads: usize,
    stack_size: usize,
) -> Arc<ForkJoinPool> {
    let mut factory = NamedForkJoinWorkerThreadFactory::new(format!("{name}-%s"));
    factory.stack_size = Some(stack_size);
    Arc::new(ForkJoinPool::with_factory(
        num_threads,
        Box::new(factory),
        /* async_mode= */ false,
    ))
}

// Java: com/google/devtools/build/lib/concurrent/NamedForkJoinPool.java:34 NamedForkJoinPool.<init>
fn new_pool(name: &str, pool_size: usize) -> ForkJoinPool {
    ForkJoinPool::with_factory(
        pool_size,
        Box::new(NamedForkJoinWorkerThreadFactory::new(format!("{name}-%s"))),
        /* async_mode= */ false,
    )
}

// PORT: skipped, the worker thread is named when it is started (the factory gives the name): NamedForkJoinPool.NamedForkJoinWorkerThread.<init>

/// A factory for named worker threads that names those threads using a client-provided name
/// format that consumes a thread index.
// Java: com/google/devtools/build/lib/concurrent/NamedForkJoinPool.java:55 NamedForkJoinPool.NamedForkJoinWorkerThreadFactory
struct NamedForkJoinWorkerThreadFactory {
    name_format: String,
    next_unused_thread_index: AtomicU64,
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7).
    stack_size: Option<usize>,
}

impl NamedForkJoinWorkerThreadFactory {
    // Java: com/google/devtools/build/lib/concurrent/NamedForkJoinPool.java:60 NamedForkJoinPool.NamedForkJoinWorkerThreadFactory.<init>
    fn new(name_format: String) -> NamedForkJoinWorkerThreadFactory {
        // `String.format(nameFormat, index)` with the one `%s` the constructor appends
        // (NamedForkJoinPool.java:37). Every caller passes a constant pool name, and none has a
        // `%` of its own.
        if name_format.matches('%').count() != 1 {
            unreachable!(
                "NamedForkJoinPool.newNamedPool: a pool name with formatting parameters \
                 (NamedForkJoinPool.java:37 appends the only one): {name_format:?}"
            );
        }
        NamedForkJoinWorkerThreadFactory {
            name_format,
            next_unused_thread_index: AtomicU64::new(0),
            stack_size: None,
        }
    }
}

impl ForkJoinWorkerThreadFactory for NamedForkJoinWorkerThreadFactory {
    // Java: com/google/devtools/build/lib/concurrent/NamedForkJoinPool.java:65 NamedForkJoinPool.NamedForkJoinWorkerThreadFactory.newThread
    fn new_thread_name(&self) -> String {
        let index = self.next_unused_thread_index.fetch_add(1, Ordering::SeqCst);
        self.name_format.replacen("%s", &index.to_string(), 1)
    }

    // PORT: no Java counterpart (blocking engine, deleted in stage 7).
    fn stack_size(&self) -> Option<usize> {
        self.stack_size
    }
}
