//! Tests for `AbstractQueueVisitor`.
// Java: src/test/java/com/google/devtools/build/lib/concurrent/AbstractQueueVisitorTest.java

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use parking_lot::Mutex;

use super::abstract_queue_visitor::{
    AbstractQueueVisitor, ExceptionHandlingMode, ExecutorOwnership, with_refusal_hook,
};
use super::blocking_queue::LinkedBlockingQueue;
use super::count_down_latch::CountDownLatch;
use super::error_classifier::{DEFAULT, ErrorClassification, ErrorClassifier};
use super::executor::{Executor, ExecutorService, Runnable};
use super::interruptible_wait::sleep;
use super::listenable_future::{ListenableFuture, SettableFuture};
use super::quiescing_executor::QuiescingExecutor;
use super::thread_pool_executor::ThreadPoolExecutor;
use super::throwable::{JavaError, Throwable};
use crate::thread_interrupt::{self, InterruptedException, ThreadInterrupt};

/// Java's `TestUtils.WAIT_TIMEOUT_MILLISECONDS` is `Long.MAX_VALUE`: a wait that does not end is
/// the test runner's to kill. PORT: a long bound instead, so that a hang fails.
const WAIT_TIMEOUT: Duration = Duration::from_secs(60);

/// `private static final RuntimeException THROWABLE`: the payload thrown by a task, compared by
/// value (Java compares the instance).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TestThrowable;

/// Runs `f`; a panic in it is the throwable Java's `assertThrows` would catch.
fn catching<R>(f: impl FnOnce() -> R) -> Result<R, Throwable> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(Throwable::from_panic)
}

fn default_classifier() -> Arc<dyn ErrorClassifier> {
    Arc::new(DEFAULT)
}

fn thread_pool(threads: usize) -> Arc<ThreadPoolExecutor> {
    Arc::new(ThreadPoolExecutor::new(
        threads,
        threads,
        Duration::ZERO,
        Box::new(LinkedBlockingQueue::new()),
    ))
}

#[derive(Clone)]
struct CountingQueueVisitor {
    visitor: AbstractQueueVisitor,
    the_int: Arc<Mutex<i32>>,
}

impl CountingQueueVisitor {
    const THREAD_NAME: &'static str = "BlazeTest CountingQueueVisitor";

    fn new() -> CountingQueueVisitor {
        CountingQueueVisitor {
            visitor: AbstractQueueVisitor::new(
                5,
                Duration::from_secs(3),
                ExceptionHandlingMode::KeepGoing,
                Self::THREAD_NAME,
                default_classifier(),
            ),
            the_int: Arc::new(Mutex::new(0)),
        }
    }

    fn with_executor(executor: Arc<dyn ExecutorService>) -> CountingQueueVisitor {
        CountingQueueVisitor {
            visitor: AbstractQueueVisitor::with_executor_service(
                executor,
                ExecutorOwnership::Shared,
                ExceptionHandlingMode::FailFast,
                default_classifier(),
            ),
            the_int: Arc::new(Mutex::new(0)),
        }
    }

    fn enqueue(&self) {
        let this = self.clone();
        self.visitor.execute(Box::new(move || {
            let mut the_int = this.the_int.lock();
            if *the_int < 10 {
                *the_int += 1;
                this.enqueue();
            }
        }));
    }

    fn get_count(&self) -> i32 {
        *self.the_int.lock()
    }
}

const CONCRETE_THREAD_NAME: &str = "BlazeTest ConcreteQueueVisitor";

fn concrete_queue_visitor() -> AbstractQueueVisitor {
    concrete_queue_visitor_with_mode(ExceptionHandlingMode::KeepGoing)
}

fn concrete_queue_visitor_with_mode(mode: ExceptionHandlingMode) -> AbstractQueueVisitor {
    AbstractQueueVisitor::new(
        5,
        Duration::from_secs(3),
        mode,
        CONCRETE_THREAD_NAME,
        default_classifier(),
    )
}

fn concrete_queue_visitor_on(
    executor: Arc<dyn ExecutorService>,
    mode: ExceptionHandlingMode,
) -> AbstractQueueVisitor {
    AbstractQueueVisitor::with_executor_service(
        executor,
        ExecutorOwnership::Shared,
        mode,
        default_classifier(),
    )
}

struct ConstantClassifier(ErrorClassification);

impl ErrorClassifier for ConstantClassifier {
    fn classify_exception(&self, _e: &Throwable) -> ErrorClassification {
        self.0
    }
}

fn create_queue_visitor_with_constant_error_classification(
    executor: Arc<dyn ExecutorService>,
    classification: ErrorClassification,
) -> AbstractQueueVisitor {
    AbstractQueueVisitor::with_executor_service(
        executor,
        ExecutorOwnership::Private,
        ExceptionHandlingMode::KeepGoing,
        Arc::new(ConstantClassifier(classification)),
    )
}

/// Java's `TestThread`: runs a body that may fail; `join_and_assert_state` waits for it at most
/// `timeout` and fails if it is still running or failed.
struct TestThread {
    done: std::sync::mpsc::Receiver<Result<(), String>>,
}

impl TestThread {
    fn start(body: impl FnOnce() + Send + 'static) -> TestThread {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let r = catching(body).map_err(|t| t.message());
            let _ = tx.send(r);
        });
        TestThread { done: rx }
    }

    fn join_and_assert_state(self, timeout: Duration) {
        match self.done.recv_timeout(timeout) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => panic!("Test thread failed to execute: {e}"),
            Err(_) => panic!("Test thread is still alive"),
        }
    }
}

// Java: AbstractQueueVisitorTest.simpleCounter
#[test]
fn simple_counter() {
    let counter = CountingQueueVisitor::new();
    counter.enqueue();
    counter.visitor.await_quiescence(false).unwrap();
    assert_eq!(counter.get_count(), 10);
}

// Java: AbstractQueueVisitorTest.externalDep
#[test]
fn external_dep() {
    let future = SettableFuture::create();
    let counter = AbstractQueueVisitor::new(
        2,
        Duration::from_secs(3),
        ExceptionHandlingMode::FailFast,
        "FOO-BAR",
        default_classifier(),
    );
    counter
        .depend_on_future(future.clone() as Arc<dyn ListenableFuture>)
        .unwrap();
    std::thread::spawn(move || {
        sleep(Duration::from_millis(5)).expect("not interrupted");
        future.set();
    });
    counter.await_quiescence(false).unwrap();
}

// Java: AbstractQueueVisitorTest.externalDepWithInterrupt
#[test]
fn external_dep_with_interrupt() {
    let future = SettableFuture::create();
    let counter = AbstractQueueVisitor::new(
        2,
        Duration::from_secs(3),
        ExceptionHandlingMode::FailFast,
        "FOO-BAR",
        default_classifier(),
    );
    counter
        .depend_on_future(future.clone() as Arc<dyn ListenableFuture>)
        .unwrap();
    thread_interrupt::interrupt_current();
    assert_eq!(counter.await_quiescence(true), Err(InterruptedException));
    assert!(future.is_cancelled());
}

// Java: AbstractQueueVisitorTest.callerOwnedPool
#[test]
fn caller_owned_pool() {
    let executor = thread_pool(5);
    assert_eq!(executor.get_active_count(), 0);

    let counter = CountingQueueVisitor::with_executor(executor.clone());
    counter.enqueue();
    counter.visitor.await_quiescence(false).unwrap();
    assert_eq!(counter.get_count(), 10);

    executor.shutdown();
    assert!(executor.await_termination(Some(WAIT_TIMEOUT)).unwrap());
}

// Java: AbstractQueueVisitorTest.doubleCounter
#[test]
fn double_counter() {
    let counter = CountingQueueVisitor::new();
    counter.enqueue();
    counter.enqueue();
    counter.visitor.await_quiescence(false).unwrap();
    assert_eq!(counter.get_count(), 10);
}

// PORT: no Java test. Java keeps the catastrophe and throws it again at every later wait
// (AbstractQueueVisitor.java:288-290, :264-265): the port throws a copy each time.
#[test]
fn a_catastrophe_is_thrown_again_at_every_later_wait() {
    let executor: Arc<dyn ExecutorService> = Arc::new(SometimesThrowingExecutor {
        inner: ThreadPoolExecutor::new(3, 3, Duration::ZERO, Box::new(LinkedBlockingQueue::new())),
        count: AtomicU64::new(0),
    });
    let visitor = concrete_queue_visitor_on(executor.clone(), ExceptionHandlingMode::KeepGoing);
    // The sixth `execute` of the executor fails: the visitor records a catastrophe.
    for _ in 0..6 {
        visitor.execute(Box::new(|| {}));
    }
    let expected = Some(&JavaError::new("Could not create thread (fakeout)"));
    for _ in 0..3 {
        let e = catching(|| visitor.await_quiescence_without_shutdown(false))
            .expect_err("the catastrophe is thrown");
        assert_eq!(e.downcast_ref::<JavaError>(), expected);
    }
    let e = catching(|| visitor.await_quiescence(false)).expect_err("the catastrophe is thrown");
    assert_eq!(e.downcast_ref::<JavaError>(), expected);
    executor.shutdown();
}

// Java: AbstractQueueVisitorTest.exceptionFromWorkerThread
/// `blockNewActions()` read through the trait (AbstractQueueVisitor.java:489-492): false before
/// any error; after a task's throwable, true in fail-fast mode and false in keep-going mode.
///
/// PORT: no JUnit counterpart; the accessor is Blaze's (root's ruling of 2026-12-13, N3).
#[test]
fn block_new_actions_after_a_task_throws_follows_the_exception_handling_mode() {
    for (mode, blocked) in [
        (ExceptionHandlingMode::FailFast, true),
        (ExceptionHandlingMode::KeepGoing, false),
    ] {
        let visitor = concrete_queue_visitor_with_mode(mode);
        assert!(!QuiescingExecutor::block_new_actions(&visitor), "{mode:?}");
        visitor.execute(Box::new(|| std::panic::panic_any(TestThrowable)));
        assert!(
            visitor
                .get_exception_latch_for_testing_only()
                .await_timeout(WAIT_TIMEOUT)
                .expect("not interrupted"),
            "{mode:?}: the task's throwable was not seen"
        );
        assert_eq!(
            QuiescingExecutor::block_new_actions(&visitor),
            blocked,
            "{mode:?}"
        );
        let e = catching(|| visitor.await_quiescence(false)).expect_err("throws");
        assert_eq!(e.downcast_ref::<TestThrowable>(), Some(&TestThrowable));
    }
}

#[test]
fn exception_from_worker_thread() {
    #[derive(Debug, PartialEq)]
    struct IllegalStateException(u32);
    let visitor = concrete_queue_visitor();
    visitor.execute(Box::new(|| {
        std::panic::panic_any(IllegalStateException(7));
    }));

    // The exception from the worker thread should be re-thrown from the main thread.
    let e = catching(|| visitor.await_quiescence(false)).expect_err("throws");
    assert_eq!(
        e.downcast_ref::<IllegalStateException>(),
        Some(&IllegalStateException(7))
    );
}

/// An executor that fails to start its sixth task (Java's anonymous `ThreadPoolExecutor`
/// subclass of `threadPoolThrowsSometimes`).
struct SometimesThrowingExecutor {
    inner: ThreadPoolExecutor,
    count: AtomicU64,
}

impl Executor for SometimesThrowingExecutor {
    fn execute(&self, command: Runnable) {
        let count = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        if count == 6 {
            std::panic::panic_any(JavaError::new("Could not create thread (fakeout)"));
        }
        self.inner.execute(command);
    }
}

impl ExecutorService for SometimesThrowingExecutor {
    fn shutdown(&self) {
        self.inner.shutdown();
    }

    fn shutdown_now(&self) -> Vec<Runnable> {
        self.inner.shutdown_now()
    }

    fn is_shutdown(&self) -> bool {
        self.inner.is_shutdown()
    }

    fn is_terminated(&self) -> bool {
        self.inner.is_terminated()
    }

    fn await_termination(&self, timeout: Option<Duration>) -> Result<bool, InterruptedException> {
        self.inner.await_termination(timeout)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

// Regression test for "AbstractQueueVisitor loses track of jobs if thread allocation fails".
// Java: AbstractQueueVisitorTest.threadPoolThrowsSometimes
#[test]
fn thread_pool_throws_sometimes() {
    // In certain cases (for example, if the address space is almost entirely consumed by a huge
    // JVM heap), thread allocation can fail with an OutOfMemoryError. If the queue visitor does
    // not handle this gracefully, we lose track of tasks and hang the visitor indefinitely.
    let executor = Arc::new(SometimesThrowingExecutor {
        inner: ThreadPoolExecutor::new(3, 3, Duration::ZERO, Box::new(LinkedBlockingQueue::new())),
        count: AtomicU64::new(0),
    });

    let counter = CountingQueueVisitor::with_executor(executor.clone());
    counter.enqueue();
    let expected = catching(|| counter.visitor.await_quiescence(false)).expect_err("throws");
    assert!(expected.is_error());
    assert_eq!(
        expected
            .downcast_ref::<JavaError>()
            .and_then(|e| e.message.as_deref()),
        Some("Could not create thread (fakeout)")
    );
    assert_eq!(counter.get_count(), 5);

    executor.shutdown();
    assert!(
        executor
            .await_termination(Some(Duration::from_secs(10)))
            .unwrap()
    );
}

// Regression test to make sure that AbstractQueueVisitor doesn't swallow unchecked exceptions if
// it is interrupted concurrently with the unchecked exception being thrown.
// Java: AbstractQueueVisitorTest.interruptAndThrownIsInterruptedAndThrown
#[test]
fn interrupt_and_thrown_is_interrupted_and_thrown() {
    let visitor = concrete_queue_visitor();
    // Use a latch to make sure the thread gets a chance to start.
    let thread_started = Arc::new(CountDownLatch::new(1));
    {
        let visitor_latch = visitor.get_interruption_latch_for_testing_only();
        let thread_started = thread_started.clone();
        visitor.execute(Box::new(move || {
            thread_started.count_down();
            assert!(visitor_latch.await_uninterruptibly(Duration::from_secs(2)));
            std::panic::panic_any(TestThrowable);
        }));
    }
    assert!(thread_started.await_timeout(WAIT_TIMEOUT).unwrap());
    // Interrupt will not be processed until work starts.
    thread_interrupt::interrupt_current();
    let e = catching(|| visitor.await_quiescence(true)).expect_err("throws");
    assert_eq!(e.downcast_ref::<TestThrowable>(), Some(&TestThrowable));
    assert!(thread_interrupt::interrupted());
}

// Java: AbstractQueueVisitorTest.interruptionWithoutInterruptingWorkers
#[test]
fn interruption_without_interrupting_workers() {
    let main_thread = ThreadInterrupt::current();
    let latch1 = Arc::new(CountDownLatch::new(1));
    let latch2 = Arc::new(CountDownLatch::new(1));
    let worker_thread_completed = Arc::new(AtomicBool::new(false));
    let visitor = concrete_queue_visitor();

    {
        let (latch1, latch2, completed) = (
            latch1.clone(),
            latch2.clone(),
            worker_thread_completed.clone(),
        );
        visitor.execute(Box::new(move || {
            latch1.count_down();
            if latch2.await_().is_ok() {
                completed.store(true, Ordering::SeqCst);
            }
            // Interrupted: do not set workerThreadCompleted to true.
        }));
    }

    let interrupter_thread = {
        let visitor_latch = visitor.get_interruption_latch_for_testing_only();
        let (latch1, latch2) = (latch1.clone(), latch2.clone());
        TestThread::start(move || {
            latch1.await_().unwrap();
            main_thread.interrupt();
            assert!(visitor_latch.await_timeout(WAIT_TIMEOUT).unwrap());
            latch2.count_down();
        })
    };

    assert_eq!(visitor.await_quiescence(false), Err(InterruptedException));

    interrupter_thread.join_and_assert_state(Duration::from_millis(400));
    assert!(worker_thread_completed.load(Ordering::SeqCst));
}

// Java: AbstractQueueVisitorTest.interruptionWithInterruptingWorkers
#[test]
fn interruption_with_interrupting_workers() {
    assert_interrupt_workers(None);

    let executor = thread_pool(3);
    assert_interrupt_workers(Some(executor.clone()));
    executor.shutdown();
    executor.await_termination(Some(WAIT_TIMEOUT)).unwrap();
}

fn assert_interrupt_workers(executor: Option<Arc<ThreadPoolExecutor>>) {
    let latch1 = Arc::new(CountDownLatch::new(1));
    let latch2 = Arc::new(CountDownLatch::new(1));
    let worker_thread_interrupted = Arc::new(AtomicBool::new(false));
    let visitor = match executor {
        None => concrete_queue_visitor(),
        Some(executor) => concrete_queue_visitor_on(executor, ExceptionHandlingMode::FailFast),
    };

    {
        let (latch1, latch2, interrupted) = (
            latch1.clone(),
            latch2.clone(),
            worker_thread_interrupted.clone(),
        );
        visitor.execute(Box::new(move || {
            latch1.count_down();
            if latch2.await_().is_err() {
                interrupted.store(true, Ordering::SeqCst);
            }
        }));
    }

    latch1.await_().unwrap();
    thread_interrupt::interrupt_current();

    assert_eq!(visitor.await_quiescence(true), Err(InterruptedException));

    assert!(worker_thread_interrupted.load(Ordering::SeqCst));
}

// Java: AbstractQueueVisitorTest.failFast
#[test]
fn fail_fast() {
    // In failFast mode, we only run actions queued before the exception.
    assert_fail_fast(None, ExceptionHandlingMode::FailFast, false, &["a", "b"]);

    // In !failFast mode, we complete all queued actions.
    assert_fail_fast(
        None,
        ExceptionHandlingMode::KeepGoing,
        false,
        &["a", "b", "1", "2"],
    );

    // Now check fail-fast on interrupt:
    assert_fail_fast(None, ExceptionHandlingMode::KeepGoing, true, &["a", "b"]);
}

// Java: AbstractQueueVisitorTest.failFastNoShutdown
#[test]
fn fail_fast_no_shutdown() {
    let executor = thread_pool(5);
    // In failFast mode, we only run actions queued before the exception.
    assert_fail_fast(
        Some(executor.clone()),
        ExceptionHandlingMode::FailFast,
        false,
        &["a", "b"],
    );

    // In !failFast mode, we complete all queued actions.
    assert_fail_fast(
        Some(executor.clone()),
        ExceptionHandlingMode::KeepGoing,
        false,
        &["a", "b", "1", "2"],
    );

    // Now check fail-fast on interrupt:
    assert_fail_fast(
        Some(executor.clone()),
        ExceptionHandlingMode::KeepGoing,
        true,
        &["a", "b"],
    );

    executor.shutdown();
    assert!(executor.await_termination(Some(WAIT_TIMEOUT)).unwrap());
}

fn assert_fail_fast(
    executor: Option<Arc<ThreadPoolExecutor>>,
    exception_handling_mode: ExceptionHandlingMode,
    interrupt: bool,
    expected_visited: &[&str],
) {
    assert!(executor.as_ref().is_none_or(|e| !e.is_shutdown()));
    let visitor = match &executor {
        None => concrete_queue_visitor_with_mode(exception_handling_mode),
        Some(executor) => concrete_queue_visitor_on(executor.clone(), exception_handling_mode),
    };

    let visited_list = Arc::new(Mutex::new(Vec::<String>::new()));

    // Runnable "ra" will await the uncaught exception from "throwingRunnable", then add "a" to
    // the list and enqueue "r1". Runnable "r1" should be executed iff !failFast.

    let latch_a = Arc::new(CountDownLatch::new(1));
    let latch_b = Arc::new(CountDownLatch::new(1));

    let r1 = await_add_and_enqueue_runnable(interrupt, &visitor, None, &visited_list, "1", None);
    let r2 = await_add_and_enqueue_runnable(interrupt, &visitor, None, &visited_list, "2", None);
    let ra = await_add_and_enqueue_runnable(
        interrupt,
        &visitor,
        Some(latch_a.clone()),
        &visited_list,
        "a",
        Some(r1),
    );
    let rb = await_add_and_enqueue_runnable(
        interrupt,
        &visitor,
        Some(latch_b.clone()),
        &visited_list,
        "b",
        Some(r2),
    );

    visitor.execute(ra);
    visitor.execute(rb);
    latch_a.await_().unwrap();
    latch_b.await_().unwrap();
    visitor.execute(if interrupt {
        interrupting_runnable(ThreadInterrupt::current())
    } else {
        throwing_runnable()
    });

    let result = catching(|| visitor.await_quiescence(false));
    if interrupt {
        assert_eq!(
            result.expect("no throwable"),
            Err(InterruptedException),
            "an InterruptedException"
        );
    } else {
        let e = result.expect_err("throws");
        assert_eq!(e.downcast_ref::<TestThrowable>(), Some(&TestThrowable));
    }
    let got: HashSet<String> = visited_list.lock().iter().cloned().collect();
    let want: HashSet<String> = expected_visited.iter().map(|s| s.to_string()).collect();
    assert_eq!(
        got,
        want,
        "got: {:?}\nwant: {:?}",
        visited_list.lock(),
        expected_visited
    );

    if let Some(executor) = executor {
        assert!(!executor.is_shutdown());
        assert_eq!(visitor.get_task_count(), 0);
    }
}

// Java: AbstractQueueVisitorTest.jobIsInterruptedWhenOtherFails
#[test]
fn job_is_interrupted_when_other_fails() {
    let executor = thread_pool(3);

    let visitor = create_queue_visitor_with_constant_error_classification(
        executor.clone(),
        ErrorClassification::Critical,
    );
    let latch1 = Arc::new(CountDownLatch::new(1));
    let was_interrupted = Arc::new(AtomicBool::new(false));

    let r1: Runnable = {
        let (latch1, was_interrupted) = (latch1.clone(), was_interrupted.clone());
        Box::new(move || {
            latch1.count_down();
            // Interruption is expected during a sleep. There is no sense in fail or assert call
            // because exception is going to be swallowed inside AbstractQueueVisitor. We are
            // using wasInterrupted flag to assert in the end of test.
            if sleep(Duration::from_millis(1000)).is_err() {
                was_interrupted.store(true, Ordering::SeqCst);
            }
        })
    };

    visitor.execute(r1);
    latch1.await_().unwrap();
    visitor.execute(throwing_runnable());
    let exn_latch = visitor.get_exception_latch_for_testing_only();

    let e = catching(|| visitor.await_quiescence(true)).expect_err("throws");
    assert_eq!(e.downcast_ref::<TestThrowable>(), Some(&TestThrowable));

    assert!(was_interrupted.load(Ordering::SeqCst));
    assert!(executor.is_shutdown());
    assert!(exn_latch.await_timeout(Duration::ZERO).unwrap());
}

// Java: AbstractQueueVisitorTest.javaErrorConsideredCriticalNoMatterWhat
#[test]
fn java_error_considered_critical_no_matter_what() {
    let executor = thread_pool(2);
    let error = JavaError::new("bad!");
    let visitor = create_queue_visitor_with_constant_error_classification(
        executor,
        ErrorClassification::NotCritical,
    );
    let latch = Arc::new(CountDownLatch::new(1));
    let sleep_finished = Arc::new(AtomicBool::new(false));
    let sleep_interrupted = Arc::new(AtomicBool::new(false));
    let error_runnable: Runnable = {
        let (latch, error) = (latch.clone(), error.clone());
        Box::new(move || {
            // Interrupted: should only happen if the test itself is interrupted.
            let _ = latch.await_timeout(WAIT_TIMEOUT);
            std::panic::panic_any(error);
        })
    };
    let sleep_runnable: Runnable = {
        let (latch, sleep_finished, sleep_interrupted) = (
            latch.clone(),
            sleep_finished.clone(),
            sleep_interrupted.clone(),
        );
        Box::new(move || {
            latch.count_down();
            if sleep(WAIT_TIMEOUT).is_ok() {
                sleep_finished.store(true, Ordering::SeqCst);
            } else {
                sleep_interrupted.store(true, Ordering::SeqCst);
            }
        })
    };
    let exn_latch = visitor.get_exception_latch_for_testing_only();
    visitor.execute(error_runnable);
    visitor.execute(sleep_runnable);
    // Interrupt workers on a critical error. That way we can test that visitor.work doesn't wait
    // for all workers to finish if one of them already had a critical error.
    let thrown_error = catching(|| visitor.await_quiescence(true)).err();
    assert!(sleep_interrupted.load(Ordering::SeqCst));
    assert!(!sleep_finished.load(Ordering::SeqCst));
    assert_eq!(
        thrown_error
            .as_ref()
            .and_then(|e| e.downcast_ref::<JavaError>()),
        Some(&error)
    );
    assert!(exn_latch.await_timeout(Duration::ZERO).unwrap());
}

/// `ClassifiedException`: a runtime exception that carries its classification.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ClassifiedException(ErrorClassification);

// Java: AbstractQueueVisitorTest.mostSevereErrorPropagated
#[test]
fn most_severe_error_propagated() {
    struct Classifier;
    impl ErrorClassifier for Classifier {
        fn classify_exception(&self, e: &Throwable) -> ErrorClassification {
            e.downcast_ref::<ClassifiedException>()
                .map_or(ErrorClassification::NotCritical, |c| c.0)
        }
    }
    let executor = thread_pool(2);
    let critical_exception = ClassifiedException(ErrorClassification::Critical);
    let critical_and_log_exception = ClassifiedException(ErrorClassification::CriticalAndLog);
    let visitor = AbstractQueueVisitor::with_executor_service(
        executor,
        ExecutorOwnership::Private,
        ExceptionHandlingMode::KeepGoing,
        Arc::new(Classifier),
    );
    let exn_latch = visitor.get_exception_latch_for_testing_only();
    let critical_exception_runnable: Runnable = {
        let e = critical_exception.clone();
        Box::new(move || std::panic::panic_any(e))
    };
    let critical_and_log_exception_runnable: Runnable = {
        let (e, exn_latch) = (critical_and_log_exception.clone(), exn_latch.clone());
        Box::new(move || {
            // Wait for the critical exception to be thrown. There's a benign race between our
            // 'await' call completing because the exception latch was counted down, and our
            // thread being interrupted by AbstractQueueVisitor because the critical error was
            // encountered. This is completely fine; all that matters is that we have a chance to
            // throw our error _after_ the previous one was thrown by the other Runnable.
            let _ = exn_latch.await_();
            std::panic::panic_any(e);
        })
    };
    visitor.execute(critical_exception_runnable);
    visitor.execute(critical_and_log_exception_runnable);
    let exn = catching(|| visitor.await_quiescence(true)).err();
    assert_eq!(
        exn.as_ref()
            .and_then(|e| e.downcast_ref::<ClassifiedException>()),
        Some(&critical_and_log_exception)
    );
}

fn throwing_runnable() -> Runnable {
    Box::new(|| std::panic::panic_any(TestThrowable))
}

fn interrupting_runnable(thread: ThreadInterrupt) -> Runnable {
    Box::new(move || thread.interrupt())
}

fn await_add_and_enqueue_runnable(
    interrupt: bool,
    visitor: &AbstractQueueVisitor,
    started: Option<Arc<CountDownLatch>>,
    list: &Arc<Mutex<Vec<String>>>,
    to_add: &'static str,
    to_enqueue: Option<Runnable>,
) -> Runnable {
    let visitor = visitor.clone();
    let list = list.clone();
    Box::new(move || {
        if let Some(started) = started {
            started.count_down();
        }

        let latch = if interrupt {
            visitor.get_interruption_latch_for_testing_only()
        } else {
            visitor.get_exception_latch_for_testing_only()
        };
        match latch.await_timeout(Duration::from_secs(60)) {
            Ok(released) => assert!(released),
            // Unexpected.
            Err(InterruptedException) => panic!("RuntimeException: InterruptedException"),
        }
        list.lock().push(to_add.to_string());
        if let Some(to_enqueue) = to_enqueue {
            visitor.execute(to_enqueue);
        }
    })
}

/// An executor that runs a task on the calling thread (a caller-runs policy), or refuses it as a
/// failed thread start does while `refuse` is set.
struct InlineOrRefusing {
    refuse: AtomicBool,
}

impl Executor for InlineOrRefusing {
    fn execute(&self, command: Runnable) {
        if self.refuse.load(Ordering::SeqCst) {
            std::panic::panic_any(JavaError::new("Could not create thread (fakeout)"));
        }
        command();
    }
}

impl ExecutorService for InlineOrRefusing {
    fn shutdown(&self) {}

    /// It runs every task it accepts at once, so none is ever queued.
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
        Ok(true)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// A refusal hook that counts its calls and notes whether the visitor had recorded the
/// catastrophe when it was called.
fn counting_hook(
    visitor: &AbstractQueueVisitor,
    calls: &Arc<AtomicUsize>,
    saw_catastrophe: &Arc<AtomicBool>,
) -> super::abstract_queue_visitor::RefusalHook {
    let (visitor, calls, saw_catastrophe) = (
        visitor.clone(),
        Arc::clone(calls),
        Arc::clone(saw_catastrophe),
    );
    Box::new(move || {
        saw_catastrophe.store(visitor.has_catastrophe(), Ordering::SeqCst);
        calls.fetch_add(1, Ordering::SeqCst);
    })
}

// PORT test (no Java counterpart): the refusal hook of a hand-off (`with_refusal_hook`) is called
// once when the executor refuses the runnable, after the visitor recorded the catastrophe
// (AbstractQueueVisitor.java:332-337, :390), and not when the hand-off succeeds; a hook no
// hand-off took is gone once `with_refusal_hook` returns.
#[test]
fn blaze_only_a_refusal_hook_is_called_for_a_refused_hand_off_only() {
    let inline = Arc::new(InlineOrRefusing {
        refuse: AtomicBool::new(false),
    });
    let executor: Arc<dyn ExecutorService> = inline.clone();
    let visitor = concrete_queue_visitor_on(executor.clone(), ExceptionHandlingMode::KeepGoing);
    let (calls, saw_catastrophe) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicBool::new(false)),
    );

    let ran = Arc::new(AtomicBool::new(false));
    let ran_in_task = Arc::clone(&ran);
    with_refusal_hook(counting_hook(&visitor, &calls, &saw_catastrophe), || {
        visitor.execute_with_executor_service(
            Box::new(move || ran_in_task.store(true, Ordering::SeqCst)),
            &executor,
        )
    });
    assert!(ran.load(Ordering::SeqCst), "the hand-off succeeded");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "no call for a hand-off that succeeded"
    );

    // A refused hand-off with no hook set: the hook of the call above is gone.
    inline.refuse.store(true, Ordering::SeqCst);
    visitor.execute_with_executor_service(Box::new(|| {}), &executor);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "the earlier hook is not called"
    );

    // A refused hand-off with its hook: called once, after the catastrophe was recorded.
    let visitor = concrete_queue_visitor_on(executor.clone(), ExceptionHandlingMode::KeepGoing);
    with_refusal_hook(counting_hook(&visitor, &calls, &saw_catastrophe), || {
        visitor.execute_with_executor_service(Box::new(|| {}), &executor)
    });
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(
        saw_catastrophe.load(Ordering::SeqCst),
        "the catastrophe came first"
    );
    let thrown = catching(|| visitor.await_quiescence(false)).expect_err("the catastrophe");
    assert_eq!(
        thrown
            .downcast_ref::<JavaError>()
            .and_then(|e| e.message.as_deref()),
        Some("Could not create thread (fakeout)")
    );
}

// PORT test (no Java counterpart): the hand-off takes its hook on entry, so a hand-off that its
// runnable makes while it runs on the calling thread (a caller-runs policy) does not see the outer
// hook: the nested refusal calls only the nested hook, and the outer hand-off, which succeeded,
// none.
#[test]
fn blaze_only_a_hand_off_nested_in_the_runnable_does_not_see_the_outer_refusal_hook() {
    let inline = Arc::new(InlineOrRefusing {
        refuse: AtomicBool::new(false),
    });
    let executor: Arc<dyn ExecutorService> = inline.clone();
    let visitor = concrete_queue_visitor_on(executor.clone(), ExceptionHandlingMode::KeepGoing);
    let (outer_calls, outer_saw) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicBool::new(false)),
    );
    let (nested_calls, nested_saw) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicBool::new(false)),
    );

    // The outer runnable runs inline, sets the executor to refuse, and hands on twice: once
    // with no hook of its own, once with one.
    let outer = {
        let (visitor, executor, inline) = (visitor.clone(), executor.clone(), inline.clone());
        let nested_hook = counting_hook(&visitor, &nested_calls, &nested_saw);
        Box::new(move || {
            inline.refuse.store(true, Ordering::SeqCst);
            visitor.execute_with_executor_service(Box::new(|| {}), &executor);
            with_refusal_hook(nested_hook, || {
                visitor.execute_with_executor_service(Box::new(|| {}), &executor)
            });
        })
    };
    with_refusal_hook(counting_hook(&visitor, &outer_calls, &outer_saw), || {
        visitor.execute_with_executor_service(outer, &executor)
    });
    assert_eq!(
        outer_calls.load(Ordering::SeqCst),
        0,
        "the outer hook is not called"
    );
    assert_eq!(
        nested_calls.load(Ordering::SeqCst),
        1,
        "the nested hook is called once"
    );
    assert!(nested_saw.load(Ordering::SeqCst));
}

/// A capture of a task that records the visitor's task count when it is dropped.
struct RecordTaskCountOnDrop {
    name: &'static str,
    visitor: AbstractQueueVisitor,
    seen: Arc<Mutex<Vec<(&'static str, i64)>>>,
}

impl Drop for RecordTaskCountOnDrop {
    fn drop(&mut self) {
        let count = self.visitor.get_task_count();
        self.seen.lock().push((self.name, count));
    }
}

// PORT test (no Java counterpart): the count protocol `await_no_remaining_tasks` relies on. A
// task's captures are dropped while the task still counts, whether the task ran, was blocked by
// a fail-fast error (`WrappedRunnable.run` returns before calling it), panicked, or was refused
// by the executor (`record_error` takes it off the count after the refusal dropped it); then the
// count is zero. On a direct executor every step finishes before `execute` returns.
#[test]
fn blaze_only_a_task_is_dropped_before_it_stops_counting() {
    let executor = Arc::new(super::direct_executor_service::new_direct_executor_service());
    let visitor = concrete_queue_visitor_on(executor.clone(), ExceptionHandlingMode::FailFast);
    let seen: Arc<Mutex<Vec<(&'static str, i64)>>> = Arc::new(Mutex::new(Vec::new()));
    let capture = |name| RecordTaskCountOnDrop {
        name,
        visitor: visitor.clone(),
        seen: seen.clone(),
    };

    let ran = capture("ran");
    visitor.execute(Box::new(move || {
        std::hint::black_box(&ran);
    }));

    let panicked = capture("panicked");
    visitor.execute(Box::new(move || {
        std::hint::black_box(&panicked);
        std::panic::panic_any(TestThrowable);
    }));
    assert!(QuiescingExecutor::block_new_actions(&visitor));

    let blocked_ran = Arc::new(AtomicBool::new(false));
    let blocked = capture("blocked");
    {
        let blocked_ran = blocked_ran.clone();
        visitor.execute(Box::new(move || {
            std::hint::black_box(&blocked);
            blocked_ran.store(true, Ordering::SeqCst);
        }));
    }
    assert!(
        !blocked_ran.load(Ordering::SeqCst),
        "a blocked task does not run"
    );

    executor.shutdown();
    let refused = capture("refused");
    visitor.execute(Box::new(move || {
        std::hint::black_box(&refused);
    }));

    assert_eq!(
        *seen.lock(),
        vec![("ran", 1), ("panicked", 1), ("blocked", 1), ("refused", 1)]
    );
    assert_eq!(visitor.get_task_count(), 0);
}
