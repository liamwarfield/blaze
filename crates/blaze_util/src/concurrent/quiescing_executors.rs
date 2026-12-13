//! `QuiescingExecutors`: the thread pool options used by parallel evaluation.
// Java: com/google/devtools/build/lib/concurrent/QuiescingExecutors.java:17 QuiescingExecutors

use std::sync::Arc;

use crate::concurrent::quiescing_executor::QuiescingExecutor;

/// Encapsulates thread pool options used by parallel evaluation.
// Java: com/google/devtools/build/lib/concurrent/QuiescingExecutors.java:17 QuiescingExecutors
pub trait QuiescingExecutors: Send + Sync {
    // Java: com/google/devtools/build/lib/concurrent/QuiescingExecutors.java:18 QuiescingExecutors.analysisParallelism
    fn analysis_parallelism(&self) -> i32;

    // Java: com/google/devtools/build/lib/concurrent/QuiescingExecutors.java:20 QuiescingExecutors.executionParallelism
    fn execution_parallelism(&self) -> i32;

    // Java: com/google/devtools/build/lib/concurrent/QuiescingExecutors.java:22 QuiescingExecutors.globbingParallelism
    fn globbing_parallelism(&self) -> i32;

    // Java: com/google/devtools/build/lib/concurrent/QuiescingExecutors.java:24 QuiescingExecutors.getAnalysisExecutor
    fn get_analysis_executor(&self) -> Arc<dyn QuiescingExecutor>;

    // Java: com/google/devtools/build/lib/concurrent/QuiescingExecutors.java:26 QuiescingExecutors.getMergedAnalysisAndExecutionExecutor
    fn get_merged_analysis_and_execution_executor(&self) -> Arc<dyn QuiescingExecutor>;
}
