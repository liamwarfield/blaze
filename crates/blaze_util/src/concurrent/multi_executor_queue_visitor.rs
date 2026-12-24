//! Port of `MultiExecutorQueueVisitor`: an `AbstractQueueVisitor` with separate thread pools for
//! regular, CPU-heavy and (optionally) execution-phase tasks.

use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;

use super::abstract_queue_visitor::{
    AbstractQueueVisitor, ExceptionHandlingMode, ExecutorOwnership, QueueVisitorHooks, RefusalHook,
    take_refusal_hook, with_refusal_hook,
};
use super::count_down_latch::CountDownLatch;
use super::error_classifier::ErrorClassifier;
use super::executor::{Executor, ExecutorService, Runnable};
use super::listenable_future::ListenableFuture;
use super::multi_thread_pools_quiescing_executor::{
    MultiThreadPoolsQuiescingExecutor, ThreadPoolType,
};
use super::quiescing_executor::QuiescingExecutor;
use crate::thread_interrupt::InterruptedException;

/// An `AbstractQueueVisitor` with separate thread pools for regular, CPU-heavy and (optionally)
/// execution-phase tasks.
///
/// PORT: Java's subclass of `AbstractQueueVisitor`; it holds the visitor ([`Deref`]), with its
/// override of `shutdownExecutorService` as [`QueueVisitorHooks`].
// Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:38 MultiExecutorQueueVisitor
pub struct MultiExecutorQueueVisitor {
    visitor: AbstractQueueVisitor,
    pools: Arc<Pools>,
}

struct Pools {
    regular_pool_executor_service: Arc<dyn ExecutorService>,
    cpu_heavy_pool_executor_service: Arc<dyn ExecutorService>,
    execution_phase_executor_service: Option<Arc<dyn ExecutorService>>,
    /// `executionPhaseTasksGoAhead`, read without the lock first as in Java.
    execution_phase_tasks_go_ahead: AtomicBool,
    /// `queuedPendingGoAhead`, under Java's `synchronized (this)`.
    ///
    /// PORT: each runnable keeps the refusal hook of its hand-off, if it had one, for its launch
    /// ([`with_refusal_hook`]; no Java counterpart, blocking engine, deleted in stage 7).
    queued_pending_go_ahead: Mutex<Option<Vec<(Runnable, Option<RefusalHook>)>>>,
}

impl MultiExecutorQueueVisitor {
    // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:51 MultiExecutorQueueVisitor.<init>
    fn new(
        regular_pool_executor_service: Arc<dyn ExecutorService>,
        cpu_heavy_pool_executor_service: Arc<dyn ExecutorService>,
        execution_phase_executor_service: Option<Arc<dyn ExecutorService>>,
        exception_handling_mode: ExceptionHandlingMode,
        error_classifier: Arc<dyn ErrorClassifier>,
    ) -> MultiExecutorQueueVisitor {
        let has_execution_phase_pool = execution_phase_executor_service.is_some();
        let pools = Arc::new(Pools {
            regular_pool_executor_service: Arc::clone(&regular_pool_executor_service),
            // Java: Preconditions.checkNotNull(cpuHeavyPoolExecutorService); an `Arc` is never
            // null.
            cpu_heavy_pool_executor_service,
            execution_phase_executor_service,
            execution_phase_tasks_go_ahead: AtomicBool::new(!has_execution_phase_pool),
            queued_pending_go_ahead: Mutex::new(has_execution_phase_pool.then(Vec::new)),
        });
        let visitor = AbstractQueueVisitor::with_hooks(
            regular_pool_executor_service,
            ExecutorOwnership::Private,
            exception_handling_mode,
            error_classifier,
            Box::new(MultiExecutorHooks {
                pools: Arc::clone(&pools),
            }),
        );
        MultiExecutorQueueVisitor { visitor, pools }
    }

    /// A visitor on a regular and a CPU-heavy pool, without an execution-phase pool.
    // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:72 MultiExecutorQueueVisitor.createWithExecutorServices
    pub fn create_with_executor_services(
        regular_pool_executor_service: Arc<dyn ExecutorService>,
        cpu_heavy_pool_executor_service: Arc<dyn ExecutorService>,
        exception_handling_mode: ExceptionHandlingMode,
        error_classifier: Arc<dyn ErrorClassifier>,
    ) -> MultiExecutorQueueVisitor {
        MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
            regular_pool_executor_service,
            cpu_heavy_pool_executor_service,
            /* execution_phase_executor_service= */ None,
            exception_handling_mode,
            error_classifier,
        )
    }

    /// The five-argument `createWithExecutorServices`. PORT: Java overloads the name.
    // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:85 MultiExecutorQueueVisitor.createWithExecutorServices
    pub fn create_with_execution_phase_executor_service(
        regular_pool_executor_service: Arc<dyn ExecutorService>,
        cpu_heavy_pool_executor_service: Arc<dyn ExecutorService>,
        execution_phase_executor_service: Option<Arc<dyn ExecutorService>>,
        exception_handling_mode: ExceptionHandlingMode,
        error_classifier: Arc<dyn ErrorClassifier>,
    ) -> MultiExecutorQueueVisitor {
        MultiExecutorQueueVisitor::new(
            regular_pool_executor_service,
            cpu_heavy_pool_executor_service,
            execution_phase_executor_service,
            exception_handling_mode,
            error_classifier,
        )
    }

    /// `@VisibleForTesting`: the pools' own lookup serves `execute`.
    // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:114 MultiExecutorQueueVisitor.getExecutorServiceByThreadPoolType
    #[cfg(test)]
    pub(crate) fn get_executor_service_by_thread_pool_type(
        &self,
        thread_pool_type: ThreadPoolType,
    ) -> &Arc<dyn ExecutorService> {
        self.pools
            .get_executor_service_by_thread_pool_type(thread_pool_type)
    }

    /// `shutdownExecutorService(catastrophe)` called with a catastrophe of the caller's (the
    /// visitor calls it through its hooks with its own).
    // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:126 MultiExecutorQueueVisitor.shutdownExecutorService
    #[cfg(test)]
    pub(crate) fn shutdown_executor_service(
        &self,
        catastrophe: Option<super::throwable::Throwable>,
    ) {
        if let Some(catastrophe) = catastrophe {
            // Throwables.throwIfUnchecked(catastrophe): every throwable here is unchecked.
            catastrophe.rethrow();
        }
        self.pools.shutdown_all(&self.visitor);
    }
}

impl Pools {
    // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:114 MultiExecutorQueueVisitor.getExecutorServiceByThreadPoolType
    fn get_executor_service_by_thread_pool_type(
        &self,
        thread_pool_type: ThreadPoolType,
    ) -> &Arc<dyn ExecutorService> {
        match thread_pool_type {
            ThreadPoolType::Regular => &self.regular_pool_executor_service,
            ThreadPoolType::CpuHeavy => &self.cpu_heavy_pool_executor_service,
            // Preconditions.checkNotNull(executionPhaseExecutorService)
            ThreadPoolType::ExecutionPhase => match &self.execution_phase_executor_service {
                Some(service) => service,
                None => panic!("NullPointerException"),
            },
        }
    }

    /// The pools' part of `shutdownExecutorService`, after the catastrophe.
    fn shutdown_all(&self, visitor: &AbstractQueueVisitor) {
        internal_shutdown_executor_service(visitor, &self.regular_pool_executor_service);
        internal_shutdown_executor_service(visitor, &self.cpu_heavy_pool_executor_service);
        if let Some(execution_phase) = &self.execution_phase_executor_service {
            internal_shutdown_executor_service(visitor, execution_phase);
        }
    }
}

// Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:137 MultiExecutorQueueVisitor.internalShutdownExecutorService
fn internal_shutdown_executor_service(
    visitor: &AbstractQueueVisitor,
    executor_service: &Arc<dyn ExecutorService>,
) {
    executor_service.shutdown();
    loop {
        // awaitTermination(Integer.MAX_VALUE, SECONDS): about 68 years, no deadline here.
        match executor_service.await_termination(None) {
            Ok(_) => break,
            Err(InterruptedException) => visitor.set_interrupted(),
        }
    }
}

/// The method `MultiExecutorQueueVisitor` overrides.
struct MultiExecutorHooks {
    pools: Arc<Pools>,
}

impl QueueVisitorHooks for MultiExecutorHooks {
    // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:126 MultiExecutorQueueVisitor.shutdownExecutorService
    fn shutdown_executor_service(&self, visitor: &AbstractQueueVisitor) {
        // if (catastrophe != null) Throwables.throwIfUnchecked(catastrophe);
        visitor.rethrow_catastrophe_if_any();
        self.pools.shutdown_all(visitor);
    }
}

impl Deref for MultiExecutorQueueVisitor {
    type Target = AbstractQueueVisitor;
    fn deref(&self) -> &AbstractQueueVisitor {
        &self.visitor
    }
}

impl Executor for MultiExecutorQueueVisitor {
    fn execute(&self, runnable: Runnable) {
        self.visitor.execute(runnable);
    }
}

impl QuiescingExecutor for MultiExecutorQueueVisitor {
    fn await_quiescence(&self, interrupt_workers: bool) -> Result<(), InterruptedException> {
        self.visitor.await_quiescence(interrupt_workers)
    }

    fn await_quiescence_without_shutdown(
        &self,
        interrupt_workers: bool,
    ) -> Result<(), InterruptedException> {
        self.visitor
            .await_quiescence_without_shutdown(interrupt_workers)
    }

    fn depend_on_future(
        &self,
        future: Arc<dyn ListenableFuture>,
    ) -> Result<(), InterruptedException> {
        self.visitor.depend_on_future(future)
    }

    fn get_exception_latch_for_testing_only(&self) -> Arc<CountDownLatch> {
        self.visitor.get_exception_latch_for_testing_only()
    }

    fn get_interruption_latch_for_testing_only(&self) -> Arc<CountDownLatch> {
        self.visitor.get_interruption_latch_for_testing_only()
    }

    // PORT: readable through the trait (see the trait).
    // Java: com/google/devtools/build/lib/concurrent/AbstractQueueVisitor.java:489 AbstractQueueVisitor.blockNewActions
    fn block_new_actions(&self) -> bool {
        self.visitor.block_new_actions()
    }

    // PORT: readable through the trait (see the trait): the visitor's field of
    // AbstractQueueVisitor.java:71, read at :264, :289 and :611.
    fn has_catastrophe(&self) -> bool {
        self.visitor.has_catastrophe()
    }

    // PORT: Java's `instanceof MultiThreadPoolsQuiescingExecutor` (see the trait).
    fn as_multi_thread_pools(&self) -> Option<&dyn MultiThreadPoolsQuiescingExecutor> {
        Some(self)
    }

    // PORT: no Java counterpart (blocking engine, deleted in stage 7; see the trait).
    fn executor_services(&self) -> Vec<Arc<dyn ExecutorService>> {
        let pools = &self.pools;
        let mut services = vec![
            Arc::clone(&pools.regular_pool_executor_service),
            Arc::clone(&pools.cpu_heavy_pool_executor_service),
        ];
        if let Some(execution) = &pools.execution_phase_executor_service {
            services.push(Arc::clone(execution));
        }
        services
    }
}

impl MultiThreadPoolsQuiescingExecutor for MultiExecutorQueueVisitor {
    // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:100 MultiExecutorQueueVisitor.execute
    fn execute_in_pool(
        &self,
        runnable: Runnable,
        thread_pool_type: ThreadPoolType,
        should_stall_awaiting_signal: bool,
    ) {
        self.execute_in_pool_noting_stall(
            runnable,
            thread_pool_type,
            should_stall_awaiting_signal,
            &mut || {},
        );
    }

    // PORT: `on_stall` has no Java counterpart (see the trait); the rest is `execute`.
    // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:100 MultiExecutorQueueVisitor.execute
    fn execute_in_pool_noting_stall(
        &self,
        runnable: Runnable,
        thread_pool_type: ThreadPoolType,
        should_stall_awaiting_signal: bool,
        on_stall: &mut dyn FnMut(),
    ) {
        let pools = &self.pools;
        if should_stall_awaiting_signal
            && !pools.execution_phase_tasks_go_ahead.load(Ordering::SeqCst)
        {
            let mut queued = pools.queued_pending_go_ahead.lock();
            if !pools.execution_phase_tasks_go_ahead.load(Ordering::SeqCst) {
                // Preconditions.checkNotNull(queuedPendingGoAhead).add(runnable)
                match queued.as_mut() {
                    Some(queued) => {
                        on_stall();
                        queued.push((runnable, take_refusal_hook()));
                    }
                    None => panic!("NullPointerException"),
                }
                return;
            }
        }
        let executor_service =
            Arc::clone(pools.get_executor_service_by_thread_pool_type(thread_pool_type));
        self.visitor
            .execute_with_executor_service(runnable, &executor_service);
    }

    // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:150 MultiExecutorQueueVisitor.launchQueuedUpExecutionPhaseTasks
    fn launch_queued_up_execution_phase_tasks(&self) {
        let pools = &self.pools;
        let mut queued = pools.queued_pending_go_ahead.lock();
        pools
            .execution_phase_tasks_go_ahead
            .store(true, Ordering::SeqCst);
        // Preconditions.checkNotNull(queuedPendingGoAhead)
        let Some(runnables) = queued.take() else {
            panic!("NullPointerException");
        };
        // Java holds the monitor while it executes them (`synchronized (this)` is reentrant); the
        // lock here is not, and `execute_in_pool` does not take it once the go-ahead is set.
        // PORT: a refusal of the launch reaches the hook of the runnable's hand-off, called once
        // the lock is released: the caller's hook may take the held runnables
        // (`take_stalled_runnables_for_drop` takes the lock).
        let refused: Arc<Mutex<Vec<RefusalHook>>> = Arc::new(Mutex::new(Vec::new()));
        for (runnable, refusal_hook) in runnables {
            let launch = || {
                self.execute_in_pool(
                    runnable,
                    ThreadPoolType::ExecutionPhase,
                    /* should_stall_awaiting_signal= */ false,
                )
            };
            match refusal_hook {
                Some(hook) => {
                    let refused = Arc::clone(&refused);
                    with_refusal_hook(Box::new(move || refused.lock().push(hook)), launch)
                }
                None => launch(),
            }
        }
        drop(queued);
        let refused = std::mem::take(&mut *refused.lock());
        for hook in refused {
            hook();
        }
    }

    // Java: com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitor.java:161 MultiExecutorQueueVisitor.hasSeparatePoolForExecutionTasks
    fn has_separate_pool_for_execution_tasks(&self) -> bool {
        self.pools.execution_phase_executor_service.is_some()
    }

    // PORT: no Java counterpart (blocking engine, deleted in stage 7; see the trait). Under the
    // list's lock, so a launch (`launch_queued_up_execution_phase_tasks`) comes wholly before
    // (nothing is left to take) or after (the list kept for later runnables is empty).
    fn take_stalled_runnables_for_drop(&self) -> Vec<Runnable> {
        let mut queued = self.pools.queued_pending_go_ahead.lock();
        // The hooks go with their hand-offs: a dropped runnable is not a refused one.
        match queued.as_mut() {
            Some(queued) => std::mem::take(queued)
                .into_iter()
                .map(|(runnable, _)| runnable)
                .collect(),
            None => Vec::new(),
        }
    }
}
