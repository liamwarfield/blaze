//! The executors of the analysis tests: Java's `QuiescingExecutorsImpl.forTesting()`.
//!
//! PORT: Java's tests use the runtime's class (lib/runtime); blaze_sky_top cannot depend on
//! blaze_runtime (which depends on it), so this stand-in builds the same executors with the
//! same numbers. If the runtime's `QuiescingExecutorsImpl` moves below blaze_sky_top, this file
//! goes.
// Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:62 QuiescingExecutorsImpl.forTesting

use std::sync::Arc;

use blaze_skyframe::ParallelEvaluatorErrorClassifier;
use blaze_util::concurrent::abstract_queue_visitor::ExceptionHandlingMode;
use blaze_util::concurrent::executor::ExecutorService;
use blaze_util::concurrent::multi_executor_queue_visitor::MultiExecutorQueueVisitor;
use blaze_util::concurrent::named_fork_join_pool::new_named_pool_with_stack_size;
use blaze_util::concurrent::quiescing_executor::QuiescingExecutor;
use blaze_util::concurrent::quiescing_executors::QuiescingExecutors;

// Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:62 QuiescingExecutorsImpl.forTesting
const ANALYSIS_PARALLELISM: i32 = 6;
const EXECUTION_PARALLELISM: i32 = 6;
const GLOBBING_PARALLELISM: i32 = 6;
const CPU_HEAVY_SKY_KEYS_THREAD_POOL_SIZE: i32 = 4;

/// A pool of the runtime's executors (`QuiescingExecutorsImpl`: Java's pool names, the analysis'
/// stack).
fn pool(name: &str, parallelism: i32) -> Arc<dyn ExecutorService> {
    new_named_pool_with_stack_size(
        name,
        parallelism as usize,
        blaze_starlark::eval::EVAL_STACK_SIZE,
    )
}

/// `QuiescingExecutorsImpl.forTesting()`.
pub struct QuiescingExecutorsForTesting;

/// `QuiescingExecutorsImpl.forTesting()`.
// Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:62 QuiescingExecutorsImpl.forTesting
pub fn for_testing() -> Arc<dyn QuiescingExecutors> {
    Arc::new(QuiescingExecutorsForTesting)
}

impl QuiescingExecutors for QuiescingExecutorsForTesting {
    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:117 QuiescingExecutorsImpl.analysisParallelism
    fn analysis_parallelism(&self) -> i32 {
        ANALYSIS_PARALLELISM
    }

    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:122 QuiescingExecutorsImpl.executionParallelism
    fn execution_parallelism(&self) -> i32 {
        EXECUTION_PARALLELISM
    }

    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:127 QuiescingExecutorsImpl.globbingParallelism
    fn globbing_parallelism(&self) -> i32 {
        GLOBBING_PARALLELISM
    }

    /// The CPU-heavy pool size is 4, so the analysis executor is a MEQV
    /// (QuiescingExecutorsImpl.java:134-141).
    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:132 QuiescingExecutorsImpl.getAnalysisExecutor
    fn get_analysis_executor(&self) -> Arc<dyn QuiescingExecutor> {
        Arc::new(MultiExecutorQueueVisitor::create_with_executor_services(
            pool("skyframe-evaluator", ANALYSIS_PARALLELISM),
            pool(
                "skyframe-evaluator-cpu-heavy",
                CPU_HEAVY_SKY_KEYS_THREAD_POOL_SIZE,
            ),
            ExceptionHandlingMode::FailFast,
            Arc::new(ParallelEvaluatorErrorClassifier::instance()),
        ))
    }

    /// Without async execution (the flag's default).
    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:148 QuiescingExecutorsImpl.getMergedAnalysisAndExecutionExecutor
    fn get_merged_analysis_and_execution_executor(&self) -> Arc<dyn QuiescingExecutor> {
        Arc::new(
            MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
                pool("skyframe-evaluator", ANALYSIS_PARALLELISM),
                pool(
                    "skyframe-evaluator-cpu-heavy",
                    CPU_HEAVY_SKY_KEYS_THREAD_POOL_SIZE,
                ),
                Some(pool("skyframe-evaluator-execution", EXECUTION_PARALLELISM)),
                ExceptionHandlingMode::FailFast,
                Arc::new(ParallelEvaluatorErrorClassifier::instance()),
            ),
        )
    }
}
