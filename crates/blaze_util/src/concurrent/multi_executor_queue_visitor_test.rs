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
