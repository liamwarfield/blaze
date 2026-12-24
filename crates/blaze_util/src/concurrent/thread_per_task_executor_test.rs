//! Tests of `Executors.newThreadPerTaskExecutor` (thread_per_task_executor.rs). Bazel's tree has
//! no test of this JDK class, hence the `blaze_only_` names. The expected values of the first
//! four come from the record ~/.cache/blaze/work/remote-9/jdk-thread-per-task/record.txt
//! (sha256 74dcfa7e…, scripts/jdk-thread-per-task-probe, the oracle's embedded JDK 25.0.2), its
//! `plain` rows (the executor without Guava's decorator), by line; the last two follow the JDK
//! 25.0.1 lines they cite and are Not oracle-checked.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use parking_lot::Mutex;

use super::count_down_latch::CountDownLatch;
use super::executor::{Executor, ExecutorService, RejectedExecutionException};
use super::future_task::FutureGetError;
use super::thread_per_task_executor::{
    ThreadPerTaskExecutor, VirtualThreadFactory, new_thread_per_task_executor,
};
use super::thread_pool_executor::{DefaultThreadFactory, ThreadFactory};
use crate::thread_interrupt::{InterruptedException, is_current_interrupted};

fn executor(factory: VirtualThreadFactory) -> ThreadPerTaskExecutor {
    new_thread_per_task_executor(Box::new(factory))
}

fn rejection(f: impl FnOnce()) -> RejectedExecutionException {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .expect_err("rejected")
        .downcast_ref::<RejectedExecutionException>()
        .expect("a RejectedExecutionException")
        .clone()
}

/// ThreadPerTaskExecutor.java:84-88, :259-270: `submit` and `execute` after `shutdown` and after
/// `shutdownNow` throw a `RejectedExecutionException` with a null message (record lines 1-4; the
/// probe's `e.submit(() -> {})` is `submit(Runnable)`, :269).
#[test]
fn blaze_only_execute_and_submit_are_rejected_after_shutdown_and_shutdown_now() {
    for now in [false, true] {
        let e = executor(VirtualThreadFactory::with_counter("probe-", 0));
        if now {
            assert!(e.shutdown_now().is_empty());
        } else {
            e.shutdown();
        }
        let submitted = rejection(|| {
            e.submit_runnable(Box::new(|| ()));
        });
        assert_eq!(submitted.message, "", "null message");
        let executed = rejection(|| e.execute(Box::new(|| ())));
        assert_eq!(executed.message, "", "null message");
        assert!(e.is_terminated());
    }
}

/// ThreadBuilders.java:310-315: a factory named (prefix, 0) names its threads prefix0, prefix1,
/// prefix2; one named (prefix) names every thread prefix (record lines 9-10).
#[test]
fn blaze_only_threads_are_named_from_the_factory() {
    for (factory, expected) in [
        (
            VirtualThreadFactory::with_counter("probe-", 0),
            ["probe-0", "probe-1", "probe-2"],
        ),
        (
            VirtualThreadFactory::named("probe-"),
            ["probe-", "probe-", "probe-"],
        ),
    ] {
        let e = executor(factory);
        let mut names = Vec::new();
        for _ in 0..3 {
            // The task runs as the virtual thread the factory names.
            let future = e.submit(Box::new(|| {
                assert!(crate::profiler::virtual_thread::is_virtual());
                crate::profiler::virtual_thread::current_name()
            }));
            names.push(
                future
                    .get()
                    .expect("the task ran")
                    .expect("a virtual thread"),
            );
        }
        assert_eq!(names, expected);
        e.close();
    }
}

/// ThreadPerTaskExecutor.java:95-106, :131-135, :154-163, :207-214: `awaitTermination(200 ms)`
/// is false with a task running, before and after `shutdown`, and true once the task has
/// ended; `isShutdown` and `isTerminated` with it (record lines 11-13).
#[test]
fn blaze_only_await_termination_waits_for_the_running_task() {
    let e = executor(VirtualThreadFactory::with_counter("probe-", 0));
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    e.execute(Box::new(move || {
        started_tx.send(()).unwrap();
        let _ = release_rx.recv();
    }));
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    let wait = Some(Duration::from_millis(200));
    assert!(!e.await_termination(wait).expect("not interrupted"));
    assert!(!e.is_shutdown());
    assert!(!e.is_terminated());
    e.shutdown();
    assert!(!e.await_termination(wait).expect("not interrupted"));
    assert!(e.is_shutdown());
    assert!(!e.is_terminated());
    release_tx.send(()).unwrap();
    assert!(
        e.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
    assert!(e.is_shutdown());
    assert!(e.is_terminated());
}

/// ThreadPerTaskExecutor.java:112-119, :137-141: `shutdownNow` interrupts a task that sleeps;
/// the task's sleep throws `InterruptedException` with the flag clear afterwards, and the
/// submitter's `get` throws an `ExecutionException` over it (record line 14).
#[test]
fn blaze_only_shutdown_now_interrupts_a_sleeping_task() {
    let e = executor(VirtualThreadFactory::with_counter("probe-", 0));
    let (started_tx, started_rx) = mpsc::channel();
    let flag_after = Arc::new(AtomicBool::new(true));
    let future = {
        let flag_after = Arc::clone(&flag_after);
        e.submit(Box::new(move || {
            started_tx.send(()).unwrap();
            let slept = super::interruptible_wait::sleep(Duration::from_secs(60));
            flag_after.store(is_current_interrupted(), Ordering::SeqCst);
            if let Err(interrupted) = slept {
                std::panic::panic_any(interrupted);
            }
        }))
    };
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(e.shutdown_now().is_empty());
    match future.get() {
        Err(FutureGetError::Execution(cause)) => {
            assert_eq!(
                cause.lock().downcast_ref::<InterruptedException>(),
                Some(&InterruptedException)
            );
        }
        _ => panic!("expected an ExecutionException over an InterruptedException"),
    }
    assert!(!flag_after.load(Ordering::SeqCst), "interruptedAfter=false");
    assert!(
        e.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
}

/// FutureTask.java:166-184 with ThreadPerTaskExecutor.java:304-328: `cancel(true)` on the future
/// of a running task interrupts the task's thread; `get` then throws a
/// `CancellationException`, and a second `cancel` answers false. Not oracle-checked.
#[test]
fn blaze_only_cancel_true_interrupts_the_tasks_thread() {
    let e = executor(VirtualThreadFactory::with_counter("probe-", 0));
    let (started_tx, started_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel();
    let future = e.submit(Box::new(move || {
        started_tx.send(()).unwrap();
        let slept = super::interruptible_wait::sleep(Duration::from_secs(60));
        done_tx.send(slept.is_err()).unwrap();
    }));
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(future.cancel(true));
    assert!(done_rx.recv_timeout(Duration::from_secs(30)).unwrap());
    assert!(future.is_cancelled());
    assert!(matches!(future.get(), Err(FutureGetError::Cancellation)));
    assert!(!future.cancel(true));
    e.close();
    assert!(e.is_terminated());
}

/// ThreadPerTaskExecutor.java:166-191: `close` shuts down and waits for the running task; an
/// interrupt of the closing thread interrupts the task once, the wait goes on, and the closing
/// thread's interrupt is set again at the end. Not oracle-checked.
#[test]
fn blaze_only_close_waits_and_passes_an_interrupt_to_the_tasks() {
    let e = Arc::new(executor(VirtualThreadFactory::with_counter("probe-", 0)));
    let (started_tx, started_rx) = mpsc::channel();
    let task_interrupted = Arc::new(AtomicBool::new(false));
    {
        let task_interrupted = Arc::clone(&task_interrupted);
        e.execute(Box::new(move || {
            started_tx.send(()).unwrap();
            let slept = super::interruptible_wait::sleep(Duration::from_secs(60));
            task_interrupted.store(slept.is_err(), Ordering::SeqCst);
        }));
    }
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    let closer_interrupt = Arc::new(Mutex::new(None));
    let closer = {
        let e = Arc::clone(&e);
        let closer_interrupt = Arc::clone(&closer_interrupt);
        std::thread::spawn(move || {
            *closer_interrupt.lock() = Some(crate::thread_interrupt::ThreadInterrupt::current());
            e.close();
            is_current_interrupted()
        })
    };
    // The closing thread waits for the sleeping task; its interrupt reaches the task.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !e.is_shutdown() || closer_interrupt.lock().is_none() {
        assert!(std::time::Instant::now() < deadline, "close did not start");
        std::thread::sleep(Duration::from_millis(5));
    }
    closer_interrupt.lock().as_ref().unwrap().interrupt();
    assert!(closer.join().unwrap(), "the interrupt is set again");
    assert!(task_interrupted.load(Ordering::SeqCst));
    assert!(e.is_terminated());
}

/// ThreadPerTaskExecutor.java:269 with Executors.java:447, :537-547: `submit` of a `Runnable`
/// runs it as the virtual thread the factory names, and its future's value is Java's `null`.
/// Not oracle-checked.
#[test]
fn blaze_only_submit_of_a_runnable_gives_a_future_with_no_value() {
    let e = executor(VirtualThreadFactory::with_counter("probe-", 0));
    let ran_on = Arc::new(Mutex::new(None));
    let future = {
        let ran_on = Arc::clone(&ran_on);
        e.submit_runnable(Box::new(move || {
            *ran_on.lock() = crate::profiler::virtual_thread::current_name();
        }))
    };
    assert!(future.get().is_ok());
    assert_eq!(ran_on.lock().as_deref(), Some("probe-0"));
    e.close();
    assert!(e.is_terminated());
}

/// ThreadPerTaskExecutor.java:325-332 with :207-213 and :95-105: after `cancel(true)` and
/// `shutdown`, while the cancelled task's body still runs (it goes on waiting when interrupted),
/// the future is done but the executor is not terminated; once the body has ended it is. With
/// platform threads and with virtual threads (record
/// ~/.cache/blaze/work/i3/java-concurrent-record/names-2026-12-24/record-names.txt, sha256
/// 8c07264b…, lines 38 and 39).
#[test]
fn blaze_only_a_cancelled_tasks_thread_keeps_the_executor_from_terminating_until_its_body_ends() {
    let factories: [(&str, Box<dyn ThreadFactory>); 2] = [
        ("platform", Box::new(DefaultThreadFactory::new())),
        (
            "virtual",
            Box::new(VirtualThreadFactory::with_counter("probe-", 0)),
        ),
    ];
    for (label, factory) in factories {
        let e = new_thread_per_task_executor(factory);
        let (started_tx, started_rx) = mpsc::channel();
        let (ended_tx, ended_rx) = mpsc::channel();
        let release = Arc::new(CountDownLatch::new(1));
        let future = {
            let release = Arc::clone(&release);
            e.submit_runnable(Box::new(move || {
                started_tx.send(()).unwrap();
                // Goes on waiting when interrupted: the body ignores the cancellation.
                while release.await_().is_err() {}
                ended_tx.send(()).unwrap();
            }))
        };
        started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
        assert!(future.cancel(true), "{label}: cancel(true)=true");
        e.shutdown();
        assert!(future.is_done(), "{label}: isDone=true");
        assert!(
            !e.is_terminated(),
            "{label}: body-running:isTerminated=false"
        );
        assert_eq!(
            e.await_termination(Some(Duration::ZERO)).ok(),
            Some(false),
            "{label}: awaitTermination(0)=false"
        );
        assert_eq!(
            e.await_termination(Some(Duration::from_millis(100))).ok(),
            Some(false),
            "{label}: awaitTermination(100ms)=false"
        );
        release.count_down();
        ended_rx.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_eq!(
            e.await_termination(Some(Duration::from_secs(30))).ok(),
            Some(true),
            "{label}: body-ended:awaitTermination(30s)=true"
        );
    }
}
