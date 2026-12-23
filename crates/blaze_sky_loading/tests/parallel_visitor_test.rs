//! Port of `src/test/java/com/google/devtools/build/lib/cmdline/ParallelVisitorTest.java`.
//!
//! PORT: Blaze's visitor runs its tasks on the calling thread (see the module note of
//! blaze_sky_loading `parallel_visitor.rs`), so the visitors below take no executor and the
//! scheduling knobs (`minPendingTasks`, `batchCallbackSize`) are not passed. In `testInterrupt`
//! the interrupt therefore reaches the wait inside `getVisitResult` directly, where Java's
//! reaches the calling thread waiting for its pool.

use std::collections::HashSet;
use std::convert::Infallible;
use std::sync::Arc;
use std::sync::mpsc;

use blaze_sky_loading::parallel_visitor::{ParallelVisitor, Visit, visit_and_wait_for_completion};
use blaze_util::concurrent::count_down_latch::CountDownLatch;
use blaze_util::thread_interrupt::{InterruptedException, ThreadInterrupt};
use parking_lot::Mutex;

/// A dummy visitor that waits for a signal from a latch when `getVisitResult` is invoked, so
/// that the visitation can be interrupted.
// Java: src/test/java/com/google/devtools/build/lib/cmdline/ParallelVisitorTest.java:50 ParallelVisitorTest.DelayGettingVisitResultParallelVisitor
struct DelayGettingVisitResultParallelVisitor {
    invocation_latch: Arc<CountDownLatch>,
    delay_latch: Arc<CountDownLatch>,
}

impl ParallelVisitor for DelayGettingVisitResultParallelVisitor {
    type Input = String;
    type VisitKey = String;
    type OutputKey = String;
    type OutputResult = String;
    type Error = InterruptedException;

    fn visit_batch_size(&self) -> usize {
        1
    }

    fn process_results_batch_size(&self) -> usize {
        1
    }

    fn get_visit_result(
        &self,
        values: Vec<String>,
    ) -> Result<Visit<String, String>, InterruptedException> {
        self.invocation_latch.count_down();
        self.delay_latch.await_()?;
        Ok(Visit {
            keys_to_use_for_result: Vec::new(),
            keys_to_visit: values,
        })
    }

    fn preprocess_initial_visit(&self, visitation_keys: Vec<String>) -> Vec<String> {
        visitation_keys
    }

    fn output_keys_to_output_values(
        &self,
        _target_keys: Vec<String>,
    ) -> Result<Vec<String>, InterruptedException> {
        Ok(Vec::new())
    }

    fn note_and_return_unique_visitation_keys(
        &self,
        prospective_visitation_keys: Vec<String>,
    ) -> Result<Vec<String>, InterruptedException> {
        Ok(prospective_visitation_keys)
    }

    // The callback `targets -> {}`.
    fn process(&self, _partial_result: Vec<String>) -> Result<(), InterruptedException> {
        Ok(())
    }
}

// Java: src/test/java/com/google/devtools/build/lib/cmdline/ParallelVisitorTest.java:101 ParallelVisitorTest.testInterrupt
#[test]
fn test_interrupt() {
    // Checks that a visitation can be interrupted (also a regression test of b/62221332).
    let invocation_latch = Arc::new(CountDownLatch::new(1));
    let delay_latch = Arc::new(CountDownLatch::new(1));
    let visitor = DelayGettingVisitResultParallelVisitor {
        invocation_latch: invocation_latch.clone(),
        delay_latch,
    };
    let keys_to_visit = vec!["for_testing".to_owned()];

    let (handle_sender, handle_receiver) = mpsc::channel();
    let test_thread = std::thread::spawn(move || {
        handle_sender
            .send(ThreadInterrupt::current())
            .expect("the test thread's handle");
        // Java's TestThread keeps what the body throws; the test only joins the thread.
        let _ = visit_and_wait_for_completion(&visitor, keys_to_visit);
    });
    let test_thread_interrupt = handle_receiver.recv().expect("the test thread's handle");

    // Interrupt the visitor once visitAndWaitForCompletion is running.
    invocation_latch.await_().expect("not interrupted");
    test_thread_interrupt.interrupt();

    // The thread must be interruptible (the test hangs if it is not).
    test_thread.join().expect("the test thread ended");
}

// Java: src/test/java/com/google/devtools/build/lib/cmdline/ParallelVisitorTest.java:184 ParallelVisitorTest.InputKey
#[derive(Clone, PartialEq, Eq, Hash)]
struct InputKey {
    str: String,
}

impl InputKey {
    fn new(str: &str) -> InputKey {
        InputKey {
            str: str.to_owned(),
        }
    }

    fn extract(key: InputKey) -> String {
        key.str
    }
}

// Java: src/test/java/com/google/devtools/build/lib/cmdline/ParallelVisitorTest.java:121 ParallelVisitorTest.RecordingParallelVisitor
struct RecordingParallelVisitor {
    visits: Mutex<Vec<Vec<String>>>,
    successor_map: Vec<(String, Vec<String>)>,
    visited: Mutex<HashSet<String>>,
    // The RecordingCallback.
    results: Mutex<Vec<Vec<String>>>,
    visit_batch_size: usize,
    process_results_batch_size: usize,
}

impl RecordingParallelVisitor {
    fn new(
        successors: Vec<(String, Vec<String>)>,
        visit_batch_size: usize,
        process_results_batch_size: usize,
    ) -> RecordingParallelVisitor {
        RecordingParallelVisitor {
            visits: Mutex::new(Vec::new()),
            successor_map: successors,
            visited: Mutex::new(HashSet::new()),
            results: Mutex::new(Vec::new()),
            visit_batch_size,
            process_results_batch_size,
        }
    }

    /// `ImmutableMultimap.get`: the successors of `key`, empty when it has none.
    fn successors(&self, key: &str) -> Vec<String> {
        self.successor_map
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }
}

impl ParallelVisitor for RecordingParallelVisitor {
    type Input = InputKey;
    type VisitKey = String;
    type OutputKey = String;
    type OutputResult = String;
    type Error = Infallible;

    fn visit_batch_size(&self) -> usize {
        self.visit_batch_size
    }

    fn process_results_batch_size(&self) -> usize {
        self.process_results_batch_size
    }

    fn get_visit_result(&self, values: Vec<String>) -> Result<Visit<String, String>, Infallible> {
        self.visits.lock().push(values.clone());
        let keys_to_visit = values.iter().flat_map(|v| self.successors(v)).collect();
        Ok(Visit {
            keys_to_use_for_result: values,
            keys_to_visit,
        })
    }

    fn note_and_return_unique_visitation_keys(
        &self,
        prospective_visitation_keys: Vec<String>,
    ) -> Result<Vec<String>, Infallible> {
        let mut visited = self.visited.lock();
        Ok(prospective_visitation_keys
            .into_iter()
            .filter(|k| visited.insert(k.clone()))
            .collect())
    }

    fn output_keys_to_output_values(
        &self,
        target_keys: Vec<String>,
    ) -> Result<Vec<String>, Infallible> {
        Ok(target_keys)
    }

    fn preprocess_initial_visit(&self, visitation_keys: Vec<InputKey>) -> Vec<String> {
        visitation_keys.into_iter().map(InputKey::extract).collect()
    }

    // Java: src/test/java/com/google/devtools/build/lib/cmdline/ParallelVisitorTest.java:179 ParallelVisitorTest.RecordingCallback.process
    fn process(&self, partial_result: Vec<String>) -> Result<(), Infallible> {
        self.results.lock().push(partial_result);
        Ok(())
    }
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| v.to_string()).collect()
}

// Java: src/test/java/com/google/devtools/build/lib/cmdline/ParallelVisitorTest.java:210 ParallelVisitorTest.testRespectsBatchSizes
#[test]
fn test_respects_batch_sizes() {
    let visit_batch_size = 2;
    let process_results_batch_size = 1;
    let visitor = RecordingParallelVisitor::new(
        vec![
            ("k1".to_owned(), strings(&["k2", "k3", "k4", "k5"])),
            ("k2".to_owned(), strings(&["k6", "k7", "k8", "k9"])),
            (
                "k3".to_owned(),
                strings(&["k4", "k5", "k6", "k7", "k8", "k9"]),
            ),
        ],
        visit_batch_size,
        process_results_batch_size,
    );
    visit_and_wait_for_completion(&visitor, vec![InputKey::new("k1")]).expect("no error");

    for visit_batch in visitor.visits.lock().iter() {
        assert!(visit_batch.len() <= visit_batch_size);
    }
    for result_batch in visitor.results.lock().iter() {
        assert!(result_batch.len() <= process_results_batch_size);
    }
}
