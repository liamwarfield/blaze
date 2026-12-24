//! Tests of `MoreExecutors.newDirectExecutorService()` (direct_executor_service.rs). Bazel's tree
//! has no test of this Guava class, hence the `blaze_only_` names. Expected values and texts come
//! from the record ~/.cache/blaze/work/i3/java-concurrent-record/record-direct.txt (sha256
//! ff644027…, scripts/java-concurrent-record, Guava from the install base's A-server.jar), by
//! line.

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::direct_executor_service::new_direct_executor_service;
use super::executor::{Executor, ExecutorService, RejectedExecutionException};

fn rejection(f: impl FnOnce()) -> RejectedExecutionException {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .expect_err("rejected")
        .downcast_ref::<RejectedExecutionException>()
        .expect("a RejectedExecutionException")
        .clone()
}

/// DirectExecutorService.java:49-57, :112-119, :76-80: `execute` after `shutdown`, and after
/// `shutdownNow` (which returns an empty list), throws a `RejectedExecutionException` with
/// Guava's message (record lines 14-16).
#[test]
fn blaze_only_execute_after_shutdown_or_shutdown_now_is_rejected() {
    let shut = new_direct_executor_service();
    shut.shutdown();
    assert_eq!(
        rejection(|| shut.execute(Box::new(|| ()))).message,
        "Executor already shutdown"
    );
    let now = new_direct_executor_service();
    assert!(now.shutdown_now().is_empty());
    assert_eq!(
        rejection(|| now.execute(Box::new(|| ()))).message,
        "Executor already shutdown"
    );
}

/// DirectExecutorService.java:49-57, :83-87: a task runs in the caller; what it throws reaches the
/// caller, and the executor is terminated after `shutdown` (record line 17).
#[test]
fn blaze_only_a_task_runs_in_the_caller_and_its_throw_reaches_the_caller() {
    let e = new_direct_executor_service();
    let ran_on = Arc::new(Mutex::new(None));
    {
        let ran_on = Arc::clone(&ran_on);
        e.execute(Box::new(move || {
            *ran_on.lock().unwrap() = Some(std::thread::current().id());
        }));
    }
    assert_eq!(*ran_on.lock().unwrap(), Some(std::thread::current().id()));
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        e.execute(Box::new(|| {
            crate::check_state!(false, "from the task");
        }))
    }))
    .expect_err("the task's throw reaches the caller");
    assert_eq!(
        crate::uncaught_exception::panic_message(&*payload),
        "IllegalStateException: from the task"
    );
    e.shutdown();
    assert!(e.is_terminated());
}

/// DirectExecutorService.java:66-74, :83-107: after `shutdown` with a task running on another
/// thread the executor is not terminated and `awaitTermination(100 ms)` is false; once the task
/// has ended it is terminated (record line 18).
#[test]
fn blaze_only_shutdown_with_a_task_running_terminates_when_it_ends() {
    let e = Arc::new(new_direct_executor_service());
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let runner = {
        let e = Arc::clone(&e);
        std::thread::spawn(move || {
            e.execute(Box::new(move || {
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
            }))
        })
    };
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    e.shutdown();
    assert!(!e.is_terminated());
    assert!(
        !e.await_termination(Some(Duration::from_millis(100)))
            .expect("not interrupted")
    );
    release_tx.send(()).unwrap();
    runner.join().unwrap();
    assert!(e.is_terminated());
}

/// DirectExecutorService.java:90-103: with a time limit of zero an executor that is not
/// terminated answers false before any wait, so an interrupt status set on the caller is not
/// seen and stays set. Not oracle-checked.
#[test]
fn blaze_only_await_termination_with_a_zero_limit_and_the_interrupt_set_answers_false() {
    let executor = new_direct_executor_service();
    let (answer, still_set) = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                crate::thread_interrupt::interrupt_current();
                let answer = executor.await_termination(Some(Duration::ZERO));
                (answer, crate::thread_interrupt::interrupted())
            })
            .join()
            .expect("the waiting thread did not panic")
    });
    assert_eq!(answer.ok(), Some(false));
    assert!(still_set);
    executor.shutdown();
}
