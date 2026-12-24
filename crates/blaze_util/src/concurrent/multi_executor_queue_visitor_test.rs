//! Port of `MultiExecutorQueueVisitorTest`
//! (src/test/java/com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitorTest.java).
//!
//! PORT: Java's `mock(ExecutorService.class)` is [`MockExecutorService`]: it records `shutdown`
//! and answers the other calls as a Mockito mock does (nothing, `false`).

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::abstract_queue_visitor::ExceptionHandlingMode;
use super::error_classifier::{self, ErrorClassifier};
use super::executor::{Executor, ExecutorService, Runnable};
use super::multi_executor_queue_visitor::MultiExecutorQueueVisitor;
use super::multi_thread_pools_quiescing_executor::ThreadPoolType;
use super::throwable::Throwable;
use crate::thread_interrupt::InterruptedException;

#[derive(Default)]
struct MockExecutorService {
    shutdown_called: AtomicBool,
}

impl Executor for MockExecutorService {
    fn execute(&self, _command: Runnable) {}
}

impl ExecutorService for MockExecutorService {
    fn shutdown(&self) {
        self.shutdown_called.store(true, Ordering::SeqCst);
    }

    /// Mockito's default answer for a method that returns a `List`: an empty list.
    fn shutdown_now(&self) -> Vec<Runnable> {
        Vec::new()
    }

    fn is_shutdown(&self) -> bool {
        false
    }

    fn is_terminated(&self) -> bool {
        false
    }

    fn await_termination(&self, _timeout: Option<Duration>) -> Result<bool, InterruptedException> {
        Ok(false)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn mock() -> Arc<MockExecutorService> {
    Arc::new(MockExecutorService::default())
}

fn default_classifier() -> Arc<dyn ErrorClassifier> {
    Arc::new(error_classifier::DEFAULT)
}

/// `assertThat(actual).isEqualTo(expected)` for the identity of an executor service.
fn assert_same(actual: &Arc<dyn ExecutorService>, expected: &Arc<MockExecutorService>) {
    assert!(std::ptr::addr_eq(
        Arc::as_ptr(actual),
        Arc::as_ptr(expected)
    ));
}

fn visitor(
    regular: &Arc<MockExecutorService>,
    cpu_heavy: &Arc<MockExecutorService>,
) -> MultiExecutorQueueVisitor {
    MultiExecutorQueueVisitor::create_with_executor_services(
        Arc::clone(regular) as Arc<dyn ExecutorService>,
        Arc::clone(cpu_heavy) as Arc<dyn ExecutorService>,
        ExceptionHandlingMode::KeepGoing,
        default_classifier(),
    )
}

// Java: src/test/java/com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitorTest.java:32 MultiExecutorQueueVisitorTest.testGetExecutorServiceByThreadPoolType_regular
#[test]
fn test_get_executor_service_by_thread_pool_type_regular() {
    let regular = mock();
    let cpu_heavy = mock();

    let queue_visitor = visitor(&regular, &cpu_heavy);

    assert_same(
        queue_visitor.get_executor_service_by_thread_pool_type(ThreadPoolType::Regular),
        &regular,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitorTest.java:45 MultiExecutorQueueVisitorTest.testGetExecutorServiceByThreadPoolType_cpuHeavy
#[test]
fn test_get_executor_service_by_thread_pool_type_cpu_heavy() {
    let regular = mock();
    let cpu_heavy = mock();

    let queue_visitor = visitor(&regular, &cpu_heavy);

    assert_same(
        queue_visitor.get_executor_service_by_thread_pool_type(ThreadPoolType::CpuHeavy),
        &cpu_heavy,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitorTest.java:58 MultiExecutorQueueVisitorTest.testShutDownExecutorService_noThrowables
#[test]
fn test_shut_down_executor_service_no_throwables() {
    let regular = mock();
    let cpu_heavy = mock();

    let queue_visitor = visitor(&regular, &cpu_heavy);
    queue_visitor.shutdown_executor_service(/* catastrophe= */ None);

    assert!(regular.shutdown_called.load(Ordering::SeqCst));
    assert!(cpu_heavy.shutdown_called.load(Ordering::SeqCst));
}

/// Java's `new RuntimeException()`: an exception payload of its own type, compared by identity.
struct ToBeThrown;

// Java: src/test/java/com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitorTest.java:72 MultiExecutorQueueVisitorTest.testShutDownExecutorService_withThrowable
#[test]
fn test_shut_down_executor_service_with_throwable() {
    let regular = mock();
    let cpu_heavy = mock();

    let queue_visitor = visitor(&regular, &cpu_heavy);
    let to_be_thrown = Box::new(ToBeThrown);
    let to_be_thrown_address: *const ToBeThrown = &*to_be_thrown;

    let thrown = catch_unwind(AssertUnwindSafe(|| {
        queue_visitor.shutdown_executor_service(
            /* catastrophe= */ Some(Throwable::from_panic(to_be_thrown)),
        )
    }))
    .expect_err("the catastrophe is thrown");
    let thrown = thrown
        .downcast_ref::<ToBeThrown>()
        .expect("the same throwable");
    assert!(std::ptr::eq(thrown, to_be_thrown_address));
}

// Java: src/test/java/com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitorTest.java:89 MultiExecutorQueueVisitorTest.testGetExecutorServiceByThreadPoolType_executionPhase
#[test]
fn test_get_executor_service_by_thread_pool_type_execution_phase() {
    let regular = mock();
    let cpu_heavy = mock();
    let execution_phase = mock();

    let queue_visitor = MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
        Arc::clone(&regular) as Arc<dyn ExecutorService>,
        Arc::clone(&cpu_heavy) as Arc<dyn ExecutorService>,
        Some(Arc::clone(&execution_phase) as Arc<dyn ExecutorService>),
        ExceptionHandlingMode::KeepGoing,
        default_classifier(),
    );

    assert_same(
        queue_visitor.get_executor_service_by_thread_pool_type(ThreadPoolType::ExecutionPhase),
        &execution_phase,
    );
}

// Java: src/test/java/com/google/devtools/build/lib/concurrent/MultiExecutorQueueVisitorTest.java:107 MultiExecutorQueueVisitorTest.testGetExecutorServiceByThreadPoolType_executionPhaseWithoutExecutor_throwsNPE
#[test]
fn test_get_executor_service_by_thread_pool_type_execution_phase_without_executor_throws_npe() {
    let regular = mock();
    let cpu_heavy = mock();

    let queue_visitor_without_execution_phase_pool = visitor(&regular, &cpu_heavy);

    let thrown = catch_unwind(AssertUnwindSafe(|| {
        queue_visitor_without_execution_phase_pool
            .get_executor_service_by_thread_pool_type(ThreadPoolType::ExecutionPhase);
    }))
    .expect_err("a NullPointerException");
    let message = thrown
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| thrown.downcast_ref::<String>().cloned())
        .expect("a panic message");
    assert!(message.starts_with("NullPointerException"), "{message}");
}

/// Not from Java: on real pools, a task runs on the pool of its type, and an execution-phase
/// task given with `should_stall_awaiting_signal` waits for
/// `launch_queued_up_execution_phase_tasks` (MultiExecutorQueueVisitor.java:100-112, :150-158).
#[test]
fn tasks_run_on_their_pools_and_stalled_tasks_wait_for_the_go_ahead() {
    use super::multi_thread_pools_quiescing_executor::MultiThreadPoolsQuiescingExecutor;
    use super::named_fork_join_pool::new_named_pool;
    use super::quiescing_executor::QuiescingExecutor;
    use parking_lot::Mutex;

    let queue_visitor = Arc::new(
        MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
            new_named_pool("regular", 1),
            new_named_pool("cpu-heavy", 1),
            Some(new_named_pool("execution", 1)),
            ExceptionHandlingMode::FailFast,
            default_classifier(),
        ),
    );
    assert!(queue_visitor.has_separate_pool_for_execution_tasks());
    let ran = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let task = |label: &'static str| -> Runnable {
        let ran = Arc::clone(&ran);
        Box::new(move || {
            let thread = std::thread::current().name().unwrap().to_string();
            ran.lock().push((label.to_string(), thread));
        })
    };
    queue_visitor.execute_in_pool(task("stalled"), ThreadPoolType::ExecutionPhase, true);
    queue_visitor.execute_in(task("regular"), ThreadPoolType::Regular);
    queue_visitor.execute_in(task("cpu"), ThreadPoolType::CpuHeavy);
    queue_visitor
        .await_quiescence_without_shutdown(false)
        .unwrap();
    {
        let mut ran = ran.lock().clone();
        ran.sort();
        assert_eq!(
            ran,
            [
                ("cpu".to_string(), "cpu-heavy-0".to_string()),
                ("regular".to_string(), "regular-0".to_string()),
            ]
        );
    }
    queue_visitor.launch_queued_up_execution_phase_tasks();
    queue_visitor.await_quiescence(false).unwrap();
    assert!(
        ran.lock()
            .contains(&("stalled".to_string(), "execution-0".to_string()))
    );
}

/// Not from Java (restart plan erratum 14): the stalled runnables taken for a drop are dropped
/// unrun; a runnable stalled after the take is held again and runs on the go-ahead; after the
/// go-ahead nothing is left to take.
#[test]
fn stalled_runnables_taken_for_a_drop_never_run_and_later_ones_still_stall() {
    use super::multi_thread_pools_quiescing_executor::MultiThreadPoolsQuiescingExecutor;
    use super::named_fork_join_pool::new_named_pool;
    use super::quiescing_executor::QuiescingExecutor;
    use parking_lot::Mutex;

    let queue_visitor = Arc::new(
        MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
            new_named_pool("regular", 1),
            new_named_pool("cpu-heavy", 1),
            Some(new_named_pool("execution", 1)),
            ExceptionHandlingMode::FailFast,
            default_classifier(),
        ),
    );
    let ran = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let dropped = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    struct OnDrop(&'static str, Arc<Mutex<Vec<&'static str>>>);
    impl Drop for OnDrop {
        fn drop(&mut self) {
            self.1.lock().push(self.0);
        }
    }
    let task = |label: &'static str| -> Runnable {
        let ran = Arc::clone(&ran);
        let on_drop = OnDrop(label, Arc::clone(&dropped));
        Box::new(move || {
            let _on_drop = on_drop;
            ran.lock().push(label);
        })
    };
    queue_visitor.execute_in_pool(task("first"), ThreadPoolType::ExecutionPhase, true);
    queue_visitor.execute_in_pool(task("second"), ThreadPoolType::ExecutionPhase, true);
    let taken = queue_visitor.take_stalled_runnables_for_drop();
    assert_eq!(taken.len(), 2);
    drop(taken);
    assert_eq!(*dropped.lock(), ["first", "second"]);
    queue_visitor.execute_in_pool(task("later"), ThreadPoolType::ExecutionPhase, true);
    queue_visitor.launch_queued_up_execution_phase_tasks();
    assert!(queue_visitor.take_stalled_runnables_for_drop().is_empty());
    queue_visitor.await_quiescence(false).unwrap();
    assert_eq!(*ran.lock(), ["later"]);
}

/// Not from Java (review of 58a, P14-3): `on_stall` is called for a runnable held until the
/// go-ahead, and only for one: not for a runnable without the stall flag, not after the go-ahead,
/// and never by a visitor without an execution pool, whose go-ahead is given from the start
/// (MultiExecutorQueueVisitor.java:65).
#[test]
fn on_stall_is_called_only_for_a_runnable_held_until_the_go_ahead() {
    use super::multi_thread_pools_quiescing_executor::MultiThreadPoolsQuiescingExecutor;
    use super::named_fork_join_pool::new_named_pool;
    use super::quiescing_executor::QuiescingExecutor;
    use std::sync::atomic::AtomicUsize;

    let ran = Arc::new(AtomicUsize::new(0));
    let task = || -> Runnable {
        let ran = Arc::clone(&ran);
        Box::new(move || {
            ran.fetch_add(1, Ordering::SeqCst);
        })
    };
    let held = |visitor: &MultiExecutorQueueVisitor,
                runnable: Runnable,
                thread_pool_type: ThreadPoolType,
                stall: bool| {
        let mut called = false;
        visitor
            .execute_in_pool_noting_stall(runnable, thread_pool_type, stall, &mut || called = true);
        called
    };

    let three_pools = MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
        new_named_pool("regular", 1),
        new_named_pool("cpu-heavy", 1),
        Some(new_named_pool("execution", 1)),
        ExceptionHandlingMode::FailFast,
        default_classifier(),
    );
    assert!(held(
        &three_pools,
        task(),
        ThreadPoolType::ExecutionPhase,
        true
    ));
    assert!(held(&three_pools, task(), ThreadPoolType::Regular, true));
    assert!(!held(
        &three_pools,
        task(),
        ThreadPoolType::ExecutionPhase,
        false
    ));
    three_pools.launch_queued_up_execution_phase_tasks();
    assert!(!held(
        &three_pools,
        task(),
        ThreadPoolType::ExecutionPhase,
        true
    ));
    three_pools.await_quiescence(false).unwrap();
    assert_eq!(ran.load(Ordering::SeqCst), 4);

    let two_pools = MultiExecutorQueueVisitor::create_with_executor_services(
        new_named_pool("regular", 1),
        new_named_pool("cpu-heavy", 1),
        ExceptionHandlingMode::FailFast,
        default_classifier(),
    );
    assert!(!held(&two_pools, task(), ThreadPoolType::Regular, true));
    assert!(!held(&two_pools, task(), ThreadPoolType::CpuHeavy, true));
    two_pools.await_quiescence(false).unwrap();
    assert_eq!(ran.load(Ordering::SeqCst), 6);
}
