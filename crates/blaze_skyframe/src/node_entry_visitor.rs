//! `NodeEntryVisitor`, as far as the blocking evaluator hands work to the evaluation's executor:
//! the choice of pool for a key (`innerEnqueueEvaluation`'s second half) and the wait for the
//! executor's quiescence.
//!
//! The rest of Java's class stays with the evaluator: the progress bookkeeping of
//! `innerEnqueueEvaluation` is `Run::enqueue_evaluation` (evaluator.rs), and
//! `preventNewEvaluations` is `Run::prevent_new_evaluations`. Partial reevaluation, external
//! deps and the crash set are skipped (the PORT lines in evaluator.rs).
// Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:42 NodeEntryVisitor

use std::sync::Arc;

use blaze_util::concurrent::executor::Runnable;
use blaze_util::concurrent::multi_thread_pools_quiescing_executor::ThreadPoolType;
use blaze_util::concurrent::quiescing_executor::QuiescingExecutor;
use blaze_util::thread_interrupt::InterruptedException;

use crate::SkyKey;

/// Where a key's task goes: the executor's one pool, or a pool of a
/// `MultiThreadPoolsQuiescingExecutor` and whether it waits for the go-ahead.
///
/// PORT: no Java counterpart: `NodeEntryVisitor.innerEnqueueEvaluation` makes this choice
/// inline (NodeEntryVisitor.java:243-260); the blocking engine keeps it to group roots per
/// pool and to keep stalled tasks out of its count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Route {
    /// `quiescingExecutor.execute(runnable)`.
    Executor,
    /// `multiThreadPoolsQuiescingExecutor.execute(runnable, threadPoolType,
    /// shouldStallAwaitingSignal)`.
    Pool {
        thread_pool_type: ThreadPoolType,
        should_stall_awaiting_signal: bool,
    },
}

/// The evaluation's executor, with Java's choice of pool per key.
// Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:42 NodeEntryVisitor
pub(crate) struct NodeEntryVisitor {
    quiescing_executor: Arc<dyn QuiescingExecutor>,
}

impl NodeEntryVisitor {
    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:117 NodeEntryVisitor.<init>
    pub(crate) fn new(quiescing_executor: Arc<dyn QuiescingExecutor>) -> NodeEntryVisitor {
        NodeEntryVisitor { quiescing_executor }
    }

    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:129 NodeEntryVisitor.waitForCompletion
    pub(crate) fn wait_for_completion(&self) -> Result<(), InterruptedException> {
        self.quiescing_executor
            .await_quiescence(/* interrupt_workers= */ true)
    }

    /// The executor (its pools get the evaluation's thread budget).
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7): the engine starts
    /// workers for queued tasks through it (`Run::apply`).
    pub(crate) fn executor(&self) -> &Arc<dyn QuiescingExecutor> {
        &self.quiescing_executor
    }

    /// The pool `innerEnqueueEvaluation` hands `key`'s runnable to.
    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:243 NodeEntryVisitor.innerEnqueueEvaluation
    pub(crate) fn route(&self, key: &SkyKey) -> Route {
        let Some(multi_thread_pools_quiescing_executor) =
            self.quiescing_executor.as_multi_thread_pools()
        else {
            return Route::Executor;
        };
        let thread_pool_type = if key.is_cpu_heavy() {
            ThreadPoolType::CpuHeavy
        } else if multi_thread_pools_quiescing_executor.has_separate_pool_for_execution_tasks()
            && key.is_execution_phase()
        {
            // Only possible with --experimental_merged_skyframe_analysis_execution.
            ThreadPoolType::ExecutionPhase
        } else {
            ThreadPoolType::Regular
        };
        Route::Pool {
            thread_pool_type,
            should_stall_awaiting_signal: key.is_stallable(),
        }
    }

    /// Hands `runnable` to the pool `route` names.
    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:255 NodeEntryVisitor.innerEnqueueEvaluation
    pub(crate) fn execute(&self, route: Route, runnable: Runnable) {
        self.execute_noting_stall(route, runnable, &mut || {});
    }

    /// [`NodeEntryVisitor::execute`], calling `on_stall` if the executor holds `runnable` until
    /// the go-ahead, before the runnable can be launched or taken
    /// (`MultiThreadPoolsQuiescingExecutor::execute_in_pool_noting_stall`).
    ///
    /// PORT: no Java counterpart (blocking engine, deleted in stage 7; review of 58a, P14-3): the
    /// engine counts a task as stalled by what the executor did with it.
    // Java: com/google/devtools/build/skyframe/NodeEntryVisitor.java:255 NodeEntryVisitor.innerEnqueueEvaluation
    pub(crate) fn execute_noting_stall(
        &self,
        route: Route,
        runnable: Runnable,
        on_stall: &mut dyn FnMut(),
    ) {
        match route {
            Route::Executor => self.quiescing_executor.execute(runnable),
            Route::Pool {
                thread_pool_type,
                should_stall_awaiting_signal,
            } => {
                let multi_thread_pools_quiescing_executor = self
                    .quiescing_executor
                    .as_multi_thread_pools()
                    .expect("a pool route comes from a MultiThreadPoolsQuiescingExecutor");
                multi_thread_pools_quiescing_executor.execute_in_pool_noting_stall(
                    runnable,
                    thread_pool_type,
                    should_stall_awaiting_signal,
                    on_stall,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    // Java: src/test/java/com/google/devtools/build/skyframe/NodeEntryVisitorTest.java
    use super::*;
    use crate::{FunctionHermeticity, Key, SkyFunctionName};
    use blaze_util::concurrent::abstract_queue_visitor::{
        AbstractQueueVisitor, ExceptionHandlingMode,
    };
    use blaze_util::concurrent::error_classifier::DefaultErrorClassifier;
    use blaze_util::concurrent::multi_executor_queue_visitor::MultiExecutorQueueVisitor;
    use blaze_util::concurrent::named_fork_join_pool::new_named_pool;

    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct Plain;
    impl Key for Plain {
        type Value = ();
        const FUNCTION: SkyFunctionName = SkyFunctionName("NEV_PLAIN");
        const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    }
    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct Heavy;
    impl Key for Heavy {
        type Value = ();
        const FUNCTION: SkyFunctionName = SkyFunctionName("NEV_HEAVY");
        const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
        const CPU_HEAVY: bool = true;
    }
    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct Exec;
    impl Key for Exec {
        type Value = ();
        const FUNCTION: SkyFunctionName = SkyFunctionName("NEV_EXEC");
        const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
        const EXECUTION_PHASE: bool = true;
    }
    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct Completion;
    impl Key for Completion {
        type Value = ();
        const FUNCTION: SkyFunctionName = SkyFunctionName("NEV_COMPLETION");
        const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
        const EXECUTION_PHASE: bool = true;
        const STALLABLE: bool = true;
    }

    fn meqv(with_execution_pool: bool) -> Arc<dyn QuiescingExecutor> {
        let regular = new_named_pool("nev-regular", 1);
        let cpu_heavy = new_named_pool("nev-cpu-heavy", 1);
        if with_execution_pool {
            Arc::new(
                MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
                    regular,
                    cpu_heavy,
                    Some(new_named_pool("nev-execution", 1)),
                    ExceptionHandlingMode::FailFast,
                    Arc::new(DefaultErrorClassifier),
                ),
            )
        } else {
            Arc::new(MultiExecutorQueueVisitor::create_with_executor_services(
                regular,
                cpu_heavy,
                ExceptionHandlingMode::FailFast,
                Arc::new(DefaultErrorClassifier),
            ))
        }
    }

    fn pool(t: ThreadPoolType, stall: bool) -> Route {
        Route::Pool {
            thread_pool_type: t,
            should_stall_awaiting_signal: stall,
        }
    }

    /// Java's mock `MultiThreadPoolsQuiescingExecutor`: records the pool of each `execute`.
    #[derive(Default)]
    struct RecordingExecutor {
        calls: parking_lot::Mutex<Vec<(ThreadPoolType, bool)>>,
    }
    impl blaze_util::concurrent::executor::Executor for RecordingExecutor {
        fn execute(&self, _runnable: Runnable) {
            unreachable!("the visitor calls execute with a pool")
        }
    }
    impl QuiescingExecutor for RecordingExecutor {
        fn await_quiescence(&self, _interrupt_workers: bool) -> Result<(), InterruptedException> {
            Ok(())
        }
        fn await_quiescence_without_shutdown(
            &self,
            _interrupt_workers: bool,
        ) -> Result<(), InterruptedException> {
            Ok(())
        }
        fn depend_on_future(
            &self,
            _future: Arc<dyn blaze_util::concurrent::listenable_future::ListenableFuture>,
        ) -> Result<(), InterruptedException> {
            unreachable!()
        }
        fn get_exception_latch_for_testing_only(
            &self,
        ) -> Arc<blaze_util::concurrent::count_down_latch::CountDownLatch> {
            unreachable!()
        }
        fn get_interruption_latch_for_testing_only(
            &self,
        ) -> Arc<blaze_util::concurrent::count_down_latch::CountDownLatch> {
            unreachable!()
        }
        fn block_new_actions(&self) -> bool {
            unreachable!()
        }
        fn has_catastrophe(&self) -> bool {
            unreachable!()
        }
        fn as_multi_thread_pools(
            &self,
        ) -> Option<&dyn blaze_util::concurrent::multi_thread_pools_quiescing_executor::MultiThreadPoolsQuiescingExecutor>
        {
            Some(self)
        }
    }
    impl blaze_util::concurrent::multi_thread_pools_quiescing_executor::MultiThreadPoolsQuiescingExecutor
        for RecordingExecutor
    {
        fn execute_in_pool(
            &self,
            _runnable: Runnable,
            thread_pool_type: ThreadPoolType,
            should_stall_awaiting_signal: bool,
        ) {
            self.calls
                .lock()
                .push((thread_pool_type, should_stall_awaiting_signal));
        }
        fn launch_queued_up_execution_phase_tasks(&self) {
            unreachable!()
        }
        fn has_separate_pool_for_execution_tasks(&self) -> bool {
            false
        }
    }

    /// The visitor's hand-off of a key's runnable (`enqueueEvaluation`'s executor call).
    fn enqueue_evaluation(visitor: &NodeEntryVisitor, key: &SkyKey) {
        visitor.execute(visitor.route(key), Box::new(|| {}));
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/NodeEntryVisitorTest.java:46 NodeEntryVisitorTest.enqueueEvaluation_multiThreadPoolsQuiescingExecutor_nonCPUHeavyKey
    #[test]
    fn enqueue_evaluation_multi_thread_pools_quiescing_executor_non_cpu_heavy_key() {
        let executor = Arc::new(RecordingExecutor::default());
        let node_entry_visitor = NodeEntryVisitor::new(executor.clone());
        enqueue_evaluation(&node_entry_visitor, &SkyKey::new(Plain));
        assert_eq!(
            executor
                .calls
                .lock()
                .iter()
                .map(|c| c.0)
                .collect::<Vec<_>>(),
            [ThreadPoolType::Regular]
        );
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/NodeEntryVisitorTest.java:57 NodeEntryVisitorTest.enqueueEvaluation_multiThreadPoolsQuiescingExecutor_cpuHeavyKey
    #[test]
    fn enqueue_evaluation_multi_thread_pools_quiescing_executor_cpu_heavy_key() {
        let executor = Arc::new(RecordingExecutor::default());
        let node_entry_visitor = NodeEntryVisitor::new(executor.clone());
        enqueue_evaluation(&node_entry_visitor, &SkyKey::new(Heavy));
        assert_eq!(
            executor
                .calls
                .lock()
                .iter()
                .map(|c| c.0)
                .collect::<Vec<_>>(),
            [ThreadPoolType::CpuHeavy]
        );
    }

    /// NodeEntryVisitor.java:243-260: the pool of each kind of key, by executor.
    #[test]
    fn each_kind_of_key_goes_to_javas_pool() {
        let single = NodeEntryVisitor::new(Arc::new(AbstractQueueVisitor::create(
            "nev-single",
            1,
            Arc::new(DefaultErrorClassifier),
        )));
        for key in [
            SkyKey::new(Plain),
            SkyKey::new(Heavy),
            SkyKey::new(Exec),
            SkyKey::new(Completion),
        ] {
            assert_eq!(single.route(&key), Route::Executor, "{key:?}");
        }

        let analysis = NodeEntryVisitor::new(meqv(false));
        assert_eq!(
            analysis.route(&SkyKey::new(Plain)),
            pool(ThreadPoolType::Regular, false)
        );
        assert_eq!(
            analysis.route(&SkyKey::new(Heavy)),
            pool(ThreadPoolType::CpuHeavy, false)
        );
        // No separate pool for execution tasks: an execution-phase key is a regular one.
        assert_eq!(
            analysis.route(&SkyKey::new(Exec)),
            pool(ThreadPoolType::Regular, false)
        );
        assert_eq!(
            analysis.route(&SkyKey::new(Completion)),
            pool(ThreadPoolType::Regular, true)
        );

        let merged = NodeEntryVisitor::new(meqv(true));
        assert_eq!(
            merged.route(&SkyKey::new(Exec)),
            pool(ThreadPoolType::ExecutionPhase, false)
        );
        assert_eq!(
            merged.route(&SkyKey::new(Completion)),
            pool(ThreadPoolType::ExecutionPhase, true)
        );
        assert_eq!(
            merged.route(&SkyKey::new(Heavy)),
            pool(ThreadPoolType::CpuHeavy, false)
        );
        for visitor in [single, analysis, merged] {
            visitor.wait_for_completion().expect("not interrupted");
        }
    }
}
