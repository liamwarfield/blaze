//! Port of `ForkJoinQuiescingExecutorTest`
//! (src/test/java/com/google/devtools/build/lib/concurrent/ForkJoinQuiescingExecutorTest.java),
//! and tests of the pool's order and names that have no Java test.
//!
//! Java's `finally { forkJoinPool.shutdownNow(); }` is a guard ([`ShutdownNowOnDrop`]) that
//! calls `shutdown_now` when the test's scope ends, on success or failure.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;

use super::executor::{Executor, ExecutorService};
use super::fork_join_pool::ForkJoinPool;
use super::fork_join_quiescing_executor::ForkJoinQuiescingExecutor;
use super::named_fork_join_pool::new_named_pool;
use super::quiescing_executor::QuiescingExecutor;

/// Java's `finally { pool.shutdownNow(); }`: stops the pool when the test's scope ends.
struct ShutdownNowOnDrop(Arc<ForkJoinPool>);

impl Drop for ShutdownNowOnDrop {
    fn drop(&mut self) {
        // Avoid leaving dangling threads.
        self.0.shutdown_now();
    }
}

// Java: src/test/java/com/google/devtools/build/lib/concurrent/ForkJoinQuiescingExecutorTest.java:34 ForkJoinQuiescingExecutorTest.testExecuteFromTaskForksInSamePool
///
/// PORT: Java spies on the pool (Mockito) to count its `execute` calls; the pool here counts
/// them itself in tests (`execute_calls_for_testing`).
#[test]
fn test_execute_from_task_forks_in_same_pool() {
    let fork_join_pool = Arc::new(ForkJoinPool::new());
    let _finally = ShutdownNowOnDrop(Arc::clone(&fork_join_pool));
    let under_test = Arc::new(
        ForkJoinQuiescingExecutor::new_builder()
            .with_ownership_of(Arc::clone(&fork_join_pool))
            .build(),
    );

    let subtask_ran_in_pool = Arc::new(AtomicBool::new(false));
    let task_ran_in_pool = Arc::new(AtomicBool::new(false));
    {
        let pool = Arc::clone(&fork_join_pool);
        let executor = Arc::clone(&under_test);
        let subtask_ran_in_pool = Arc::clone(&subtask_ran_in_pool);
        let task_ran_in_pool = Arc::clone(&task_ran_in_pool);
        under_test.execute(Box::new(move || {
            task_ran_in_pool.store(pool.is_current_worker_pool(), Ordering::SeqCst);
            let pool = Arc::clone(&pool);
            executor.execute(Box::new(move || {
                subtask_ran_in_pool.store(pool.is_current_worker_pool(), Ordering::SeqCst);
            }));
        }));
    }
    under_test
        .await_quiescence(/* interrupt_workers= */ false)
        .unwrap();

    assert!(task_ran_in_pool.load(Ordering::SeqCst));
    assert!(subtask_ran_in_pool.load(Ordering::SeqCst));

    // Confirm only one thing (the first task) was submitted via execute, the other should have
    // gone through the ForkJoinTask#fork() machinery.
    assert_eq!(fork_join_pool.execute_calls_for_testing(), 1);
}

/// Confirm our fork-new-work-if-in-forkjoinpool logic works as expected.
// Java: src/test/java/com/google/devtools/build/lib/concurrent/ForkJoinQuiescingExecutorTest.java:66 ForkJoinQuiescingExecutorTest.testExecuteFromTaskInDifferentPoolRunsInRightPool
#[test]
fn test_execute_from_task_in_different_pool_runs_in_right_pool() {
    let fork_join_pool = Arc::new(ForkJoinPool::new());
    let other_fork_join_pool = Arc::new(ForkJoinPool::new());
    // Dropped in reverse order: `fork_join_pool` stops first, as in Java's `finally`.
    let _finally_other = ShutdownNowOnDrop(Arc::clone(&other_fork_join_pool));
    let _finally = ShutdownNowOnDrop(Arc::clone(&fork_join_pool));
    let original_executor = ForkJoinQuiescingExecutor::new_builder()
        .with_ownership_of(Arc::clone(&fork_join_pool))
        .build();
    let other_executor = Arc::new(
        ForkJoinQuiescingExecutor::new_builder()
            .with_ownership_of(Arc::clone(&other_fork_join_pool))
            .build(),
    );

    let subtask_ran_in_other_pool = Arc::new(AtomicBool::new(false));
    let subtask_ran_in_first_pool = Arc::new(AtomicBool::new(true));
    let task_ran_in_pool = Arc::new(AtomicBool::new(false));
    {
        let pool = Arc::clone(&fork_join_pool);
        let other_pool = Arc::clone(&other_fork_join_pool);
        let other_executor = Arc::clone(&other_executor);
        let subtask_ran_in_other_pool = Arc::clone(&subtask_ran_in_other_pool);
        let subtask_ran_in_first_pool = Arc::clone(&subtask_ran_in_first_pool);
        let task_ran_in_pool = Arc::clone(&task_ran_in_pool);
        original_executor.execute(Box::new(move || {
            task_ran_in_pool.store(pool.is_current_worker_pool(), Ordering::SeqCst);
            other_executor.execute(Box::new(move || {
                subtask_ran_in_other_pool
                    .store(other_pool.is_current_worker_pool(), Ordering::SeqCst);
                subtask_ran_in_first_pool.store(pool.is_current_worker_pool(), Ordering::SeqCst);
            }));
        }));
    }

    original_executor
        .await_quiescence(/* interrupt_workers= */ false)
        .unwrap();
    other_executor
        .await_quiescence(/* interrupt_workers= */ false)
        .unwrap();

    assert!(task_ran_in_pool.load(Ordering::SeqCst));
    assert!(subtask_ran_in_other_pool.load(Ordering::SeqCst));
    assert!(!subtask_ran_in_first_pool.load(Ordering::SeqCst));
}

// Java: src/test/java/com/google/devtools/build/lib/concurrent/ForkJoinQuiescingExecutorTest.java:98 ForkJoinQuiescingExecutorTest.testAwaitTerminationShutsDownPool
#[test]
fn test_await_termination_shuts_down_pool() {
    let fork_join_pool = Arc::new(ForkJoinPool::new());
    let _finally = ShutdownNowOnDrop(Arc::clone(&fork_join_pool));
    let under_test = ForkJoinQuiescingExecutor::new_builder()
        .with_ownership_of(Arc::clone(&fork_join_pool))
        .build();

    under_test
        .await_termination(/* interrupt_workers= */ false)
        .unwrap();

    assert!(fork_join_pool.is_terminated());
}

/// Not from Java: the order the oracle shows at one thread (probes `fork-order-default` and
/// `fork-order-analysis` of 2026-12-13, ~/.cache/blaze/work/i3/0a/fork-order-report.md). Tasks
/// submitted by a worker of the pool, forked by the visitor or given to the pool's `execute`,
/// run last in, first out; tasks submitted from outside run in submission order.
#[test]
fn one_thread_runs_own_tasks_last_in_first_out_and_submissions_in_order() {
    let order = Arc::new(Mutex::new(Vec::<String>::new()));
    let record = |order: &Arc<Mutex<Vec<String>>>, name: String| order.lock().push(name);

    // Forked by the visitor (ForkJoinQuiescingExecutor) from a worker.
    let pool = new_named_pool("one", 1);
    let executor = Arc::new(
        ForkJoinQuiescingExecutor::new_builder()
            .with_ownership_of(Arc::clone(&pool))
            .build(),
    );
    {
        let order = Arc::clone(&order);
        let inner = Arc::clone(&executor);
        executor.execute(Box::new(move || {
            for child in ["a", "b", "c"] {
                let order = Arc::clone(&order);
                inner.execute(Box::new(move || record(&order, format!("fork {child}"))));
            }
        }));
    }
    executor.await_quiescence(false).unwrap();
    assert_eq!(*order.lock(), ["fork c", "fork b", "fork a"]);
    order.lock().clear();

    // Given to the pool's `execute` from one of its workers (as MultiExecutorQueueVisitor does),
    // and from outside the pool.
    let pool = new_named_pool("two", 1);
    let gate = Arc::new(std::sync::Barrier::new(2));
    let done = Arc::new(std::sync::Barrier::new(2));
    {
        let order = Arc::clone(&order);
        let inner_pool = Arc::clone(&pool);
        let gate = Arc::clone(&gate);
        pool.execute(Box::new(move || {
            // The outside submissions below are queued while this task runs.
            gate.wait();
            gate.wait();
            for child in ["a", "b", "c"] {
                let order = Arc::clone(&order);
                inner_pool.execute(Box::new(move || record(&order, format!("own {child}"))));
            }
        }));
    }
    gate.wait();
    for name in ["x", "y", "z"] {
        let order = Arc::clone(&order);
        pool.execute(Box::new(move || {
            record(&order, format!("submitted {name}"))
        }));
    }
    gate.wait();
    {
        let done = Arc::clone(&done);
        let order = Arc::clone(&order);
        // Runs after everything above: the last submission.
        let pool_for_last = Arc::clone(&pool);
        std::thread::spawn(move || {
            let order = Arc::clone(&order);
            let done = Arc::clone(&done);
            pool_for_last.execute(Box::new(move || {
                record(&order, "last".to_string());
                done.wait();
            }));
        })
        .join()
        .unwrap();
    }
    done.wait();
    assert_eq!(
        *order.lock(),
        [
            "own c",
            "own b",
            "own a",
            "submitted x",
            "submitted y",
            "submitted z",
            "last"
        ]
    );
    pool.shutdown();
    assert!(
        pool.await_termination(Some(std::time::Duration::from_secs(60)))
            .unwrap()
    );
}

/// Not from Java: `NamedForkJoinPool` names its threads `<name>-<n>` from 0, in the order they
/// start, and starts no more than its size.
#[test]
fn named_pool_names_threads_from_zero() {
    let pool = new_named_pool("skyframe-evaluator", 2);
    let names = Arc::new(Mutex::new(Vec::<String>::new()));
    let barrier = Arc::new(std::sync::Barrier::new(3));
    for _ in 0..2 {
        let names = Arc::clone(&names);
        let barrier = Arc::clone(&barrier);
        pool.execute(Box::new(move || {
            names
                .lock()
                .push(std::thread::current().name().unwrap().to_string());
            // Both tasks run at once, on two threads.
            barrier.wait();
        }));
    }
    barrier.wait();
    let mut names = names.lock().clone();
    names.sort();
    assert_eq!(names, ["skyframe-evaluator-0", "skyframe-evaluator-1"]);
    pool.shutdown();
    assert!(
        pool.await_termination(Some(std::time::Duration::from_secs(60)))
            .unwrap()
    );
}
