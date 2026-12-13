//! `QuiescingExecutorsImpl`: the thread pool options of parallel evaluation, read from the
//! command's options.
// Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:41 QuiescingExecutorsImpl

use std::sync::Arc;

use blaze_optdefs::command::analysis_options::AnalysisOptions;
use blaze_optdefs::command::build_request_options::{BuildRequestOptions, MAX_JOBS};
use blaze_optdefs::command::loading_phase_threads_option::LoadingPhaseThreadsOption;
use blaze_optdefs::command::package_options::PackageOptions;
use blaze_skyframe::ParallelEvaluatorErrorClassifier;
use blaze_util::concurrent::abstract_queue_visitor::{AbstractQueueVisitor, ExceptionHandlingMode};
use blaze_util::concurrent::executor::ExecutorService;
use blaze_util::concurrent::multi_executor_queue_visitor::MultiExecutorQueueVisitor;
use blaze_util::concurrent::named_fork_join_pool::new_named_pool_with_stack_size;
use blaze_util::concurrent::quiescing_executor::QuiescingExecutor;
use blaze_util::concurrent::quiescing_executors::QuiescingExecutors;

use crate::options_result::OptionsParsingResult;

// Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:42 QuiescingExecutorsImpl.SKYFRAME_EVALUATOR
const SKYFRAME_EVALUATOR: &str = "skyframe-evaluator";
// Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:43 QuiescingExecutorsImpl.SKYFRAME_EVALUATOR_CPU_HEAVY
const SKYFRAME_EVALUATOR_CPU_HEAVY: &str = "skyframe-evaluator-cpu-heavy";
// Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:44 QuiescingExecutorsImpl.SKYFRAME_EVALUATOR_EXECUTION
const SKYFRAME_EVALUATOR_EXECUTION: &str = "skyframe-evaluator-execution";

/// The stack of the evaluation pools' workers.
///
/// PORT: no Java counterpart (blocking engine, deleted in stage 7). Java's pools have the JVM's
/// default stack; the blocking evaluator computes a key's deps on the thread that asked for
/// them, and rule implementations and `.bzl` files are evaluated on its threads, so they get the
/// analysis' stack ([`blaze_starlark::eval::EVAL_STACK_SIZE`]).
const EVALUATOR_STACK_SIZE: usize = blaze_starlark::eval::EVAL_STACK_SIZE;

/// A fork-join pool for the evaluation: Java's `newNamedPool(name, parallelism)` and
/// `AbstractQueueVisitor.createExecutorService(parallelism, name)`, with
/// [`EVALUATOR_STACK_SIZE`].
fn new_evaluator_pool(name: &str, parallelism: i32) -> Arc<dyn ExecutorService> {
    new_named_pool_with_stack_size(name, parallelism as usize, EVALUATOR_STACK_SIZE)
}

/// The parameters `resetParameters` sets.
#[derive(Clone, Copy, Debug, Default)]
struct Parameters {
    analysis_parallelism: i32,
    execution_parallelism: i32,
    globbing_parallelism: i32,
    use_async_execution: bool,
    async_execution_max_concurrent_actions: i32,
    /// The size of the thread pool for CPU-heavy tasks set by
    /// -experimental_skyframe_cpu_heavy_skykeys_thread_pool_size.
    ///
    /// --experimental_skyframe_cpu_heavy_skykeys_thread_pool_size is not used in the execution
    /// phase.
    cpu_heavy_sky_keys_thread_pool_size: i32,
}

/// Encapsulates thread pool options used by parallel evaluation.
///
/// This object has a server-scoped lifetime, but has its parameters refreshed by a call to
/// [`QuiescingExecutorsImpl::reset_parameters`] per-command.
///
/// PORT: Java's object lives in `BlazeWorkspace` and each command resets every parameter;
/// here each command environment makes its own (`CommandEnvironment::new`), which holds the
/// same values.
// Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:41 QuiescingExecutorsImpl
pub struct QuiescingExecutorsImpl {
    parameters: parking_lot::Mutex<Parameters>,
}

impl QuiescingExecutorsImpl {
    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:62 QuiescingExecutorsImpl.forTesting
    pub fn for_testing() -> Arc<dyn QuiescingExecutors> {
        Arc::new(QuiescingExecutorsImpl::new(
            /* analysis_parallelism= */ 6, /* execution_parallelism= */ 6,
            /* globbing_parallelism= */ 6, /* cpu_heavy_sky_keys_thread_pool_size= */ 4,
        ))
    }

    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:70 QuiescingExecutorsImpl.createDefault
    pub(crate) fn create_default() -> QuiescingExecutorsImpl {
        QuiescingExecutorsImpl::new(
            /* analysis_parallelism= */ 0, /* execution_parallelism= */ 0,
            /* globbing_parallelism= */ 0, /* cpu_heavy_sky_keys_thread_pool_size= */ 0,
        )
    }

    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:78 QuiescingExecutorsImpl.<init>
    fn new(
        analysis_parallelism: i32,
        execution_parallelism: i32,
        globbing_parallelism: i32,
        cpu_heavy_sky_keys_thread_pool_size: i32,
    ) -> QuiescingExecutorsImpl {
        QuiescingExecutorsImpl {
            parameters: parking_lot::Mutex::new(Parameters {
                analysis_parallelism,
                execution_parallelism,
                globbing_parallelism,
                cpu_heavy_sky_keys_thread_pool_size,
                ..Parameters::default()
            }),
        }
    }

    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:89 QuiescingExecutorsImpl.resetParameters
    pub(crate) fn reset_parameters(&self, options: &OptionsParsingResult) {
        // When options are missing, it is because the current command does not provide those
        // options. In that case, the values are undefined and callers should not be accessing the
        // associated executors. Having the values set to 0 causes check failures with the
        // intention to catch such errors early in tests or canary processes.
        let mut p = self.parameters.lock();
        let loading_phase_threads_option = options.get_options::<LoadingPhaseThreadsOption>();
        p.analysis_parallelism = loading_phase_threads_option
            .as_ref()
            .map_or(0, |o| o.threads);
        let build_request_options = options.get_options::<BuildRequestOptions>();
        p.execution_parallelism = build_request_options.as_ref().map_or(0, |o| o.jobs);
        p.use_async_execution = build_request_options
            .as_ref()
            .is_some_and(|o| o.use_async_execution);
        p.async_execution_max_concurrent_actions = build_request_options
            .as_ref()
            .map_or(0, |o| {
                MAX_JOBS.min(o.async_execution_max_concurrent_actions)
            })
            .max(p.execution_parallelism);
        let package_options = options.get_options::<PackageOptions>();
        p.globbing_parallelism = package_options.as_ref().map_or(0, |o| o.globbing_threads);
        let analysis_options = options.get_options::<AnalysisOptions>();
        p.cpu_heavy_sky_keys_thread_pool_size = analysis_options
            .as_ref()
            .map_or(0, |o| o.cpu_heavy_sky_keys_thread_pool_size);
    }
}

/// Java's `Object.toString()` (the class does not override it), which its `checkState` messages
/// print: the class name, `@` and the identity hash code in hex.
///
/// PORT: java-identity-hash. The class name is Java's; the hash is
/// `blaze_util::java_class::identity_hash_code` of this object, as for the other identity texts
/// (review of 2026-12-02 small ports, C-2).
// Java (JDK): java/lang/Object.java Object.toString
impl std::fmt::Display for QuiescingExecutorsImpl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&blaze_util::java_class::object_to_string(
            "com.google.devtools.build.lib.runtime.QuiescingExecutorsImpl",
            blaze_util::java_class::identity_hash_code(self),
        ))
    }
}

impl QuiescingExecutors for QuiescingExecutorsImpl {
    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:117 QuiescingExecutorsImpl.analysisParallelism
    fn analysis_parallelism(&self) -> i32 {
        self.parameters.lock().analysis_parallelism
    }

    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:122 QuiescingExecutorsImpl.executionParallelism
    fn execution_parallelism(&self) -> i32 {
        self.parameters.lock().execution_parallelism
    }

    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:127 QuiescingExecutorsImpl.globbingParallelism
    fn globbing_parallelism(&self) -> i32 {
        self.parameters.lock().globbing_parallelism
    }

    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:132 QuiescingExecutorsImpl.getAnalysisExecutor
    fn get_analysis_executor(&self) -> Arc<dyn QuiescingExecutor> {
        let p = *self.parameters.lock();
        blaze_util::check_state!(
            p.analysis_parallelism > 0,
            "expected analysisParallelism > 0 : {}",
            self
        );
        if p.cpu_heavy_sky_keys_thread_pool_size > 0 {
            return Arc::new(MultiExecutorQueueVisitor::create_with_executor_services(
                new_evaluator_pool(SKYFRAME_EVALUATOR, p.analysis_parallelism),
                new_evaluator_pool(
                    SKYFRAME_EVALUATOR_CPU_HEAVY,
                    /* parallelism= */ p.cpu_heavy_sky_keys_thread_pool_size,
                ),
                ExceptionHandlingMode::FailFast,
                Arc::new(ParallelEvaluatorErrorClassifier::instance()),
            ));
        }
        // Java: AbstractQueueVisitor.create(SKYFRAME_EVALUATOR, analysisParallelism(), ...).
        Arc::new(AbstractQueueVisitor::create_with_executor_service(
            new_evaluator_pool(SKYFRAME_EVALUATOR, p.analysis_parallelism),
            ExceptionHandlingMode::KeepGoing, // Not actually used (AbstractQueueVisitor.create).
            Arc::new(ParallelEvaluatorErrorClassifier::instance()),
        ))
    }

    // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:148 QuiescingExecutorsImpl.getMergedAnalysisAndExecutionExecutor
    fn get_merged_analysis_and_execution_executor(&self) -> Arc<dyn QuiescingExecutor> {
        let p = *self.parameters.lock();
        blaze_util::check_state!(
            p.analysis_parallelism > 0,
            "expected analysisParallelism > 0 : {}",
            self
        );
        blaze_util::check_state!(
            p.execution_parallelism > 0,
            "expected executionParallelism > 0 : {}",
            self
        );
        blaze_util::check_state!(
            p.cpu_heavy_sky_keys_thread_pool_size > 0,
            "expected cpuHeavySkyKeysThreadPoolSize > 0 : {}",
            self
        );
        let execution_phase_executor_service = if p.use_async_execution {
            // new WorkStealingThreadPoolExecutor(asyncExecutionMaxConcurrentActions, virtual
            // threads named SKYFRAME_EVALUATOR_EXECUTION + "-"): --experimental_async_execution
            // is an option error in the dispatcher (crates/blaze_runtime/src/dispatcher.rs, the
            // check beside the use_action_cache read; docs/not-ported.md, 2026-12-12), so no
            // command with the flag set gets here (class A, root 2026-12-13).
            // Java: com/google/devtools/build/lib/runtime/QuiescingExecutorsImpl.java:158 QuiescingExecutorsImpl.getMergedAnalysisAndExecutionExecutor
            unreachable!(
                "--experimental_async_execution reached QuiescingExecutorsImpl (asyncExecutionMaxConcurrentActions {}): the dispatcher refuses it",
                p.async_execution_max_concurrent_actions
            )
        } else {
            new_evaluator_pool(
                SKYFRAME_EVALUATOR_EXECUTION,
                /* parallelism= */ p.execution_parallelism,
            )
        };
        Arc::new(
            MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
                new_evaluator_pool(SKYFRAME_EVALUATOR, p.analysis_parallelism),
                new_evaluator_pool(
                    SKYFRAME_EVALUATOR_CPU_HEAVY,
                    /* parallelism= */ p.cpu_heavy_sky_keys_thread_pool_size,
                ),
                Some(execution_phase_executor_service),
                ExceptionHandlingMode::FailFast,
                Arc::new(ParallelEvaluatorErrorClassifier::instance()),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    // No Java test exists for QuiescingExecutorsImpl at the pin; these check the executors'
    // shapes (the stage 0a wiring note, condition 2: the CPU-heavy size 0 branch).
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn analysis_executor_with_cpu_heavy_size_zero_is_one_forking_pool() {
        let executors = QuiescingExecutorsImpl::new(3, 2, 1, 0);
        let executor = executors.get_analysis_executor();
        assert!(executor.as_multi_thread_pools().is_none());
        assert_eq!(executor.executor_services().len(), 1);
        executor.await_quiescence(true).unwrap();
    }

    #[test]
    fn analysis_executor_with_a_cpu_heavy_pool_has_no_execution_pool() {
        let executors = QuiescingExecutorsImpl::for_testing();
        let executor = executors.get_analysis_executor();
        let multi = executor
            .as_multi_thread_pools()
            .expect("a multi-pool executor");
        assert!(!multi.has_separate_pool_for_execution_tasks());
        assert_eq!(executor.executor_services().len(), 2);
        executor.await_quiescence(true).unwrap();
    }

    #[test]
    fn merged_executor_has_an_execution_pool() {
        let executors = QuiescingExecutorsImpl::for_testing();
        let executor = executors.get_merged_analysis_and_execution_executor();
        let multi = executor
            .as_multi_thread_pools()
            .expect("a multi-pool executor");
        assert!(multi.has_separate_pool_for_execution_tasks());
        assert_eq!(executor.executor_services().len(), 3);
        executor.await_quiescence(true).unwrap();
    }

    #[test]
    fn executors_of_a_command_without_the_options_fail_their_checks() {
        let executors = QuiescingExecutorsImpl::create_default();
        let analysis = catch_unwind(AssertUnwindSafe(|| executors.get_analysis_executor()));
        let message = analysis.err().expect("a check failure");
        let message = message
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default();
        assert!(
            message.contains("expected analysisParallelism > 0 : com.google.devtools.build.lib.runtime.QuiescingExecutorsImpl@"),
            "{message}"
        );
        let merged = catch_unwind(AssertUnwindSafe(|| {
            QuiescingExecutorsImpl::new(6, 0, 6, 4).get_merged_analysis_and_execution_executor()
        }));
        assert!(merged.is_err());
        let merged = catch_unwind(AssertUnwindSafe(|| {
            QuiescingExecutorsImpl::new(6, 6, 6, 0).get_merged_analysis_and_execution_executor()
        }));
        assert!(merged.is_err());
    }
}
