//! Port of `ForkJoinQuiescingExecutor`: a [`QuiescingExecutor`] implementation that wraps a
//! [`ForkJoinPool`].
//!
//! [`QuiescingExecutor`]: super::quiescing_executor::QuiescingExecutor

use std::ops::Deref;
use std::sync::Arc;

use super::abstract_queue_visitor::{
    AbstractQueueVisitor, ExceptionHandlingMode, ExecutorOwnership, QueueVisitorHooks,
    WrappedRunnable,
};
use super::error_classifier::{self, ErrorClassifier};
use super::executor::ExecutorService;
use super::fork_join_pool::{self, ForkJoinPool};

/// A visitor on a fork-join pool it owns; a task submitted from a worker of that pool is forked
/// onto the worker's own queue.
///
/// TODO(bazel-team) of the Java: this extends `AbstractQueueVisitor` to ensure that they share
/// the same semantics for interrupt handling, error propagation, and task completion.
///
/// PORT: Java's subclass of `AbstractQueueVisitor`; it is the visitor ([`Deref`], [`From`]) with
/// its override as [`QueueVisitorHooks`].
// Java: com/google/devtools/build/lib/concurrent/ForkJoinQuiescingExecutor.java:28 ForkJoinQuiescingExecutor
pub struct ForkJoinQuiescingExecutor {
    visitor: AbstractQueueVisitor,
}

impl ForkJoinQuiescingExecutor {
    // Java: com/google/devtools/build/lib/concurrent/ForkJoinQuiescingExecutor.java:30 ForkJoinQuiescingExecutor.<init>
    fn new(
        fork_join_pool: Arc<dyn ExecutorService>,
        error_classifier: Arc<dyn ErrorClassifier>,
    ) -> ForkJoinQuiescingExecutor {
        ForkJoinQuiescingExecutor {
            visitor: AbstractQueueVisitor::with_hooks(
                fork_join_pool,
                ExecutorOwnership::Private,
                ExceptionHandlingMode::FailFast,
                error_classifier,
                Box::new(ForkJoinHooks),
            ),
        }
    }

    /// Returns a fresh [`Builder`].
    // Java: com/google/devtools/build/lib/concurrent/ForkJoinQuiescingExecutor.java:75 ForkJoinQuiescingExecutor.newBuilder
    pub fn new_builder() -> Builder {
        Builder::new()
    }
}

impl Deref for ForkJoinQuiescingExecutor {
    type Target = AbstractQueueVisitor;
    fn deref(&self) -> &AbstractQueueVisitor {
        &self.visitor
    }
}

impl From<ForkJoinQuiescingExecutor> for AbstractQueueVisitor {
    fn from(executor: ForkJoinQuiescingExecutor) -> AbstractQueueVisitor {
        executor.visitor
    }
}

/// Builder for [`ForkJoinQuiescingExecutor`].
// Java: com/google/devtools/build/lib/concurrent/ForkJoinQuiescingExecutor.java:36 ForkJoinQuiescingExecutor.Builder
pub struct Builder {
    /// PORT: held as the executor service it is given to; [`Builder::with_ownership_of`] takes
    /// only a [`ForkJoinPool`], and `AbstractQueueVisitor.createWithExecutorService` checks that
    /// its executor service is one ([`ExecutorService::is_fork_join_pool`]).
    fork_join_pool: Option<Arc<dyn ExecutorService>>,
    error_classifier: Arc<dyn ErrorClassifier>,
}

impl Builder {
    // Java: com/google/devtools/build/lib/concurrent/ForkJoinQuiescingExecutor.java:40 ForkJoinQuiescingExecutor.Builder.<init>
    fn new() -> Builder {
        Builder {
            fork_join_pool: None,
            error_classifier: Arc::new(error_classifier::DEFAULT),
        }
    }

    /// Sets the [`ForkJoinPool`] that will be used by the to-be-built
    /// [`ForkJoinQuiescingExecutor`]. The given pool will be shut down on completion of the
    /// executor.
    // Java: com/google/devtools/build/lib/concurrent/ForkJoinQuiescingExecutor.java:49 ForkJoinQuiescingExecutor.Builder.withOwnershipOf
    pub fn with_ownership_of(self, fork_join_pool: Arc<ForkJoinPool>) -> Builder {
        self.with_ownership_of_service(fork_join_pool)
    }

    /// [`Builder::with_ownership_of`] for a pool held as an executor service that
    /// [`ExecutorService::is_fork_join_pool`] (`(ForkJoinPool) executorService`).
    pub(crate) fn with_ownership_of_service(
        mut self,
        fork_join_pool: Arc<dyn ExecutorService>,
    ) -> Builder {
        crate::check_state!(self.fork_join_pool.is_none());
        crate::check_state!(fork_join_pool.is_fork_join_pool());
        self.fork_join_pool = Some(fork_join_pool);
        self
    }

    /// Sets the [`ErrorClassifier`] that will be used by the to-be-built
    /// [`ForkJoinQuiescingExecutor`].
    // Java: com/google/devtools/build/lib/concurrent/ForkJoinQuiescingExecutor.java:60 ForkJoinQuiescingExecutor.Builder.setErrorClassifier
    pub fn set_error_classifier(mut self, error_classifier: Arc<dyn ErrorClassifier>) -> Builder {
        self.error_classifier = error_classifier;
        self
    }

    /// Returns a fresh [`ForkJoinQuiescingExecutor`] using the previously given options.
    // Java: com/google/devtools/build/lib/concurrent/ForkJoinQuiescingExecutor.java:68 ForkJoinQuiescingExecutor.Builder.build
    pub fn build(self) -> ForkJoinQuiescingExecutor {
        // Preconditions.checkNotNull(forkJoinPool, "fork join pool must be supplied")
        let Some(fork_join_pool) = self.fork_join_pool else {
            panic!("NullPointerException: fork join pool must be supplied");
        };
        ForkJoinQuiescingExecutor::new(fork_join_pool, self.error_classifier)
    }
}

/// The method `ForkJoinQuiescingExecutor` overrides.
struct ForkJoinHooks;

impl QueueVisitorHooks for ForkJoinHooks {
    // Java: com/google/devtools/build/lib/concurrent/ForkJoinQuiescingExecutor.java:80 ForkJoinQuiescingExecutor.executeWrappedRunnable
    fn execute_wrapped_runnable(
        &self,
        runnable: WrappedRunnable,
        executor_service: &Arc<dyn ExecutorService>,
    ) {
        let in_pool = executor_service
            .as_any()
            .downcast_ref::<ForkJoinPool>()
            .is_some_and(ForkJoinPool::is_current_worker_pool);
        if in_pool {
            // ForkJoinTask.adapt(runnable).fork(); the future is ignored.
            fork_join_pool::fork(Box::new(move || runnable.run()));
        } else {
            // super.executeWrappedRunnable(runnable, executorService)
            executor_service.execute(Box::new(move || runnable.run()));
        }
    }
}
