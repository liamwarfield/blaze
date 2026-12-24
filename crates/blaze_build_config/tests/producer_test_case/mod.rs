//! Port of `src/test/java/com/google/devtools/build/lib/analysis/producers/ProducerTestCase.java`:
//! the base of the producer tests, shared by the test targets that include it
//! (`mod producer_test_case;`).

// Each test target uses a part of the module.
#![allow(dead_code)]

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use blaze_sky_loading::package_manager::default_thread_count;
use blaze_sky_top::testing::BuildViewTestCase;
use blaze_skyframe::EvaluationContext;
use blaze_skyframe::state::{StateMachine, run_for_testing};
use blaze_vfs::{ModifiedFileSet, Root};

/// A `ProducerTestCase`: a `BuildViewTestCase` whose `useConfiguration` does nothing ("some of
/// the producers under test are used in standard configuration creation").
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/ProducerTestCase.java:25 ProducerTestCase
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/ProducerTestCase.java:27 ProducerTestCase.useConfiguration
pub fn new_producer_test_case() -> BuildViewTestCase {
    BuildViewTestCase::new_with_no_op_use_configuration()
}

/// `executeProducer`: drives the producer with `StateMachineEvaluatorForTesting` in a keep-going
/// evaluation with analysis enabled until it finishes; `true` on success. Results are read from
/// the producer's sink.
// Java: src/test/java/com/google/devtools/build/lib/analysis/producers/ProducerTestCase.java:38 ProducerTestCase.executeProducer
pub fn execute_producer<'a>(
    t: &mut BuildViewTestCase,
    producer: Box<dyn StateMachine<'a> + 'a>,
) -> bool {
    let context = EvaluationContext {
        keep_going: true,
        parallelism: default_thread_count(),
        event_handler: t.event_handler(),
        ..EvaluationContext::default()
    };
    let services = t
        .skyframe_executor()
        .get_analysis_services()
        .cloned()
        .expect("analysis services");
    let evaluator = t.get_evaluator();
    services.enable_analysis(true);
    let result = catch_unwind(AssertUnwindSafe(|| {
        run_for_testing(producer, &evaluator, &context)
    }));
    services.enable_analysis(false);
    let result = result
        .unwrap_or_else(|e| resume_unwind(e))
        .unwrap_or_else(|_| panic!("InterruptedException"));
    // Java's fail-fast handler throws on an error event during the evaluation.
    t.check_fail_fast();
    match result {
        Some(result) => !result.has_error(),
        None => true,
    }
}

/// `invalidatePackages(/* alsoConfigs= */ false)`: only the files under the root directory.
// Java: src/test/java/com/google/devtools/build/lib/analysis/util/BuildViewTestCase.java:603 BuildViewTestCase.invalidatePackages
pub fn invalidate_packages_without_configs(t: &mut BuildViewTestCase) {
    let root = Root::from_path(t.root_directory.clone());
    t.invalidate_files_under_path_for_testing(ModifiedFileSet::EVERYTHING_MODIFIED, &root);
}
