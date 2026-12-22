//! The Java tests of this package that are not ported, one ignored stub each, under the Java
//! name. Running one (`--ignored`) fails with the reason: none of them passes silently. A test
//! ruled not applicable keeps its stub, the ruling in its reason (docs/not-ported.md:73-75).
//!
//! Generated from the `@Test` methods of `ParallelEvaluatorTest` and `MemoizingEvaluatorTest`
//! at the pin that have no `// Java: <Class>.<method>` port in this directory or in `tests.rs`.

mod parallel_evaluator_test {
    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:238 ParallelEvaluatorTest.enqueueDoneFuture
    #[test]
    #[ignore = "Environment.dependOnFuture (external deps) is not ported"]
    fn enqueue_done_future() {
        unimplemented!("not ported: ParallelEvaluatorTest.enqueueDoneFuture")
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:262 ParallelEvaluatorTest.enqueueBadFuture
    #[test]
    #[ignore = "Environment.dependOnFuture (external deps) is not ported"]
    fn enqueue_bad_future() {
        unimplemented!("not ported: ParallelEvaluatorTest.enqueueBadFuture")
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:310 ParallelEvaluatorTest.dependsOnKeyAndFuture
    #[test]
    #[ignore = "Environment.dependOnFuture (external deps) is not ported"]
    fn depends_on_key_and_future() {
        unimplemented!("not ported: ParallelEvaluatorTest.dependsOnKeyAndFuture")
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:2488 ParallelEvaluatorTest.validateExceptionTypeInDifferentPosition
    #[test]
    #[ignore = "not applicable (root, 2026-12-04, jvm): SkyFunctionException.validateExceptionType checks the Java exception classes given to \
                getValueOrThrow (a supertype of RuntimeException is an IllegalStateException); \
                get_value_or_throw takes one concrete Rust error type, there is no class to check"]
    fn validate_exception_type_in_different_position() {
        unimplemented!("not ported: ParallelEvaluatorTest.validateExceptionTypeInDifferentPosition")
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:2527 ParallelEvaluatorTest.validateExceptionTypeWithDifferentException
    #[test]
    #[ignore = "not applicable (root, 2026-12-04, jvm): SkyFunctionException.validateExceptionType checks the Java exception classes given to \
                getValueOrThrow (Exception, NullPointerException, InterruptedException); \
                get_value_or_throw takes one concrete Rust error type, there is no class to check"]
    fn validate_exception_type_with_different_exception() {
        unimplemented!(
            "not ported: ParallelEvaluatorTest.validateExceptionTypeWithDifferentException"
        )
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3014 ParallelEvaluatorTest.skyKeyComputeState
    #[test]
    #[ignore = "SkyKeyComputeState (Environment.getState) is not ported"]
    fn sky_key_compute_state() {
        unimplemented!("not ported: ParallelEvaluatorTest.skyKeyComputeState")
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3110 ParallelEvaluatorTest.skyKeyComputeState_noKeepGoingWithAnError
    #[test]
    #[ignore = "SkyKeyComputeState (Environment.getState) is not ported"]
    fn sky_key_compute_state_no_keep_going_with_an_error() {
        unimplemented!(
            "not ported: ParallelEvaluatorTest.skyKeyComputeState_noKeepGoingWithAnError"
        )
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3186 ParallelEvaluatorTest.skyKeyComputeState_unnecessaryTemporaryStateDropperReceiver
    #[test]
    #[ignore = "SkyKeyComputeState (Environment.getState) is not ported"]
    fn sky_key_compute_state_unnecessary_temporary_state_dropper_receiver() {
        unimplemented!(
            "not ported: ParallelEvaluatorTest.skyKeyComputeState_unnecessaryTemporaryStateDropperReceiver"
        )
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3302 ParallelEvaluatorTest.classToInstanceMapSkyKeyComputeState
    #[test]
    #[ignore = "SkyKeyComputeState (Environment.getState) is not ported"]
    fn class_to_instance_map_sky_key_compute_state() {
        unimplemented!("not ported: ParallelEvaluatorTest.classToInstanceMapSkyKeyComputeState")
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3442 ParallelEvaluatorTest.partialReevaluationOneButNotAllDeps
    #[test]
    #[ignore = "partial reevaluation (SkyKey.supportsPartialReevaluation) is not ported"]
    fn partial_reevaluation_one_but_not_all_deps() {
        unimplemented!("not ported: ParallelEvaluatorTest.partialReevaluationOneButNotAllDeps")
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3517 ParallelEvaluatorTest.partialReevaluationOneDuringAReevaluation
    #[test]
    #[ignore = "partial reevaluation (SkyKey.supportsPartialReevaluation) is not ported"]
    fn partial_reevaluation_one_during_a_reevaluation() {
        unimplemented!(
            "not ported: ParallelEvaluatorTest.partialReevaluationOneDuringAReevaluation"
        )
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3676 ParallelEvaluatorTest.partialReevaluationErrorDuringReevaluation
    #[test]
    #[ignore = "partial reevaluation (SkyKey.supportsPartialReevaluation) is not ported"]
    fn partial_reevaluation_error_during_reevaluation() {
        unimplemented!(
            "not ported: ParallelEvaluatorTest.partialReevaluationErrorDuringReevaluation"
        )
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3829 ParallelEvaluatorTest.partialReevaluationOneErrorButNotAllDeps
    #[test]
    #[ignore = "partial reevaluation (SkyKey.supportsPartialReevaluation) is not ported"]
    fn partial_reevaluation_one_error_but_not_all_deps() {
        unimplemented!("not ported: ParallelEvaluatorTest.partialReevaluationOneErrorButNotAllDeps")
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:3949 ParallelEvaluatorTest.partialReevaluationErrorObservedDuringReevaluation
    #[test]
    #[ignore = "partial reevaluation (SkyKey.supportsPartialReevaluation) is not ported"]
    fn partial_reevaluation_error_observed_during_reevaluation() {
        unimplemented!(
            "not ported: ParallelEvaluatorTest.partialReevaluationErrorObservedDuringReevaluation"
        )
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:4151 ParallelEvaluatorTest.testParallelSkyFunctionComputation_runnablesOnBothCurrentAndExternalThreads
    #[test]
    #[ignore = "Environment.getParallelEvaluationExecutor is not ported (stage 0b): the \
                evaluation has its executor (EvaluationContext::executor), but a function cannot \
                reach it"]
    fn test_parallel_sky_function_computation_runnables_on_both_current_and_external_threads() {
        unimplemented!(
            "not ported: ParallelEvaluatorTest.testParallelSkyFunctionComputation_runnablesOnBothCurrentAndExternalThreads"
        )
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:4206 ParallelEvaluatorTest.testParallelSkyFunctionComputation_runnablesOnExternalThreadsOnly
    #[test]
    #[ignore = "Environment.getParallelEvaluationExecutor is not ported (stage 0b): the \
                evaluation has its executor (EvaluationContext::executor), but a function cannot \
                reach it"]
    fn test_parallel_sky_function_computation_runnables_on_external_threads_only() {
        unimplemented!(
            "not ported: ParallelEvaluatorTest.testParallelSkyFunctionComputation_runnablesOnExternalThreadsOnly"
        )
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/ParallelEvaluatorTest.java:4283 ParallelEvaluatorTest.customKeepGoingPredicate_differentPerKey
    #[test]
    #[ignore = "the per-key keep_going predicate (ParallelEvaluatorContext.keepGoing(SkyKey)) is not \
                ported (lib.rs `Not ported`): keep_going is one flag per evaluation"]
    fn custom_keep_going_predicate_different_per_key() {
        unimplemented!("not ported: ParallelEvaluatorTest.customKeepGoingPredicate_differentPerKey")
    }
}

mod memoizing_evaluator_test {
    // Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:186 MemoizingEvaluatorTest.injectGraphTransformer_transformedGraphUsedForInMemoryGraph
    #[test]
    #[ignore = "not applicable (root, 2026-12-04, jvm): the graph is the concrete InMemoryGraphImpl; injectGraphTransformerForTesting is \
                ported as a listener hook on it (graph_listener.rs), so getInMemoryGraph cannot \
                return a substituted (mock) graph"]
    fn inject_graph_transformer_transformed_graph_used_for_in_memory_graph() {
        unimplemented!(
            "not ported: MemoizingEvaluatorTest.injectGraphTransformer_transformedGraphUsedForInMemoryGraph"
        )
    }

    // Java: src/test/java/com/google/devtools/build/skyframe/MemoizingEvaluatorTest.java:5702 MemoizingEvaluatorTest.externalDep
    #[test]
    #[ignore = "Environment.dependOnFuture (external deps) is not ported"]
    fn external_dep() {
        unimplemented!("not ported: MemoizingEvaluatorTest.externalDep")
    }
}
