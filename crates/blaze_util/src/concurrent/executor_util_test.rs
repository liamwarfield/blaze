//! Tests of `ExecutorUtil` (executor_util.rs). Bazel's tree has no test of `ExecutorUtil`, hence
//! the `blaze_only_` names; each follows the Java lines it cites. Not oracle-checked.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use super::blocking_queue::LinkedBlockingQueue;
use super::executor::{Executor, ExecutorService};
use super::executor_util::{
    interruptible_shutdown, new_slack_pool, uninterruptible_shutdown, uninterruptible_shutdown_now,
};
use super::thread_pool_executor::ThreadPoolExecutor;
use crate::thread_interrupt::ThreadInterrupt;

fn one_thread_pool() -> Arc<ThreadPoolExecutor> {
    Arc::new(ThreadPoolExecutor::new(
        1,
        1,
        Duration::ZERO,
        Box::new(LinkedBlockingQueue::new()),
    ))
}

/// ExecutorUtil.java:39-41, :69-93: the running task is interrupted by `shutdownNow`, and the
/// call returns once the pool is terminated, false with no interrupt of the caller.
#[test]
fn blaze_only_uninterruptible_shutdown_now_interrupts_and_waits_for_termination() {
    let pool = one_thread_pool();
    let (started_tx, started_rx) = mpsc::channel();
    let interrupted = Arc::new(AtomicBool::new(false));
    {
        let interrupted = Arc::clone(&interrupted);
        pool.execute(Box::new(move || {
            started_tx.send(()).unwrap();
            let slept = super::interruptible_wait::sleep(Duration::from_secs(60));
            interrupted.store(slept.is_err(), Ordering::SeqCst);
        }));
    }
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(!uninterruptible_shutdown_now(&*pool));
    assert!(pool.is_terminated());
    assert!(interrupted.load(Ordering::SeqCst));
}

/// ExecutorUtil.java:81-92: an interrupt of the waiting caller does not end the wait; the call
/// returns true once the pool is terminated.
#[test]
fn blaze_only_uninterruptible_shutdown_now_goes_on_waiting_after_an_interrupt() {
    let pool = one_thread_pool();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    // A task that ignores interrupts: it ends only when released.
    pool.execute(Box::new(move || {
        started_tx.send(()).unwrap();
        release_rx.recv().unwrap();
    }));
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    let (caller_tx, caller_rx) = mpsc::channel();
    let caller = {
        let pool = Arc::clone(&pool);
        std::thread::spawn(move || {
            caller_tx.send(ThreadInterrupt::current()).unwrap();
            uninterruptible_shutdown_now(&*pool)
        })
    };
    let caller_interrupt = caller_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !pool.is_shutdown() {
        assert!(
            std::time::Instant::now() < deadline,
            "the caller stops the pool"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    caller_interrupt.interrupt();
    // The interrupt reaches the caller's wait before the pool can terminate.
    std::thread::sleep(Duration::from_millis(200));
    assert!(!caller.is_finished(), "the interrupt does not end the wait");
    release_tx.send(()).unwrap();
    assert!(caller.join().unwrap(), "the wait was interrupted");
    assert!(pool.is_terminated());
}

/// ExecutorUtil.java:71: an executor already shut down fails `Preconditions.checkState`.
#[test]
fn blaze_only_uninterruptible_shutdown_now_of_a_shut_down_executor_fails() {
    let pool = one_thread_pool();
    pool.shutdown();
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        uninterruptible_shutdown_now(&*pool);
    }))
    .expect_err("fails");
    assert_eq!(
        payload.downcast_ref::<&str>().copied(),
        Some("IllegalStateException")
    );
}

/// Starts a task on `pool` that reports its start and sleeps for at most a minute; the flag
/// tells whether the sleep was interrupted.
fn sleeping_task(pool: &ThreadPoolExecutor) -> Arc<AtomicBool> {
    let (started_tx, started_rx) = mpsc::channel();
    let interrupted = Arc::new(AtomicBool::new(false));
    {
        let interrupted = Arc::clone(&interrupted);
        pool.execute(Box::new(move || {
            started_tx.send(()).unwrap();
            let slept = super::interruptible_wait::sleep(Duration::from_millis(300));
            interrupted.store(slept.is_err(), Ordering::SeqCst);
        }));
    }
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    interrupted
}

/// Runs `shutdown` on a new thread, interrupts that thread once the pool is shut down, and
/// returns what `shutdown` returned.
fn interrupted_during(
    pool: &Arc<ThreadPoolExecutor>,
    shutdown: fn(&dyn ExecutorService) -> bool,
) -> bool {
    let (caller_tx, caller_rx) = mpsc::channel();
    let caller = {
        let pool = Arc::clone(pool);
        std::thread::spawn(move || {
            caller_tx.send(ThreadInterrupt::current()).unwrap();
            shutdown(&*pool)
        })
    };
    let caller_interrupt = caller_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !pool.is_shutdown() {
        assert!(
            std::time::Instant::now() < deadline,
            "the caller shuts the pool down"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    caller_interrupt.interrupt();
    caller.join().unwrap()
}

/// ExecutorUtil.java:50-55, :69-93: `shutdown` lets the running task end uninterrupted; the
/// call returns false once the pool is terminated.
#[test]
fn blaze_only_interruptible_shutdown_lets_the_running_task_end() {
    let pool = one_thread_pool();
    let interrupted = sleeping_task(&pool);
    assert!(!interruptible_shutdown(&*pool));
    assert!(pool.is_terminated());
    assert!(!interrupted.load(Ordering::SeqCst));
}

/// ExecutorUtil.java:81-92 with :50-55: an interrupt of the waiting caller stops the pool with
/// `shutdownNow`, which interrupts the running task; the call returns true once the pool is
/// terminated.
#[test]
fn blaze_only_interruptible_shutdown_stops_the_pool_on_an_interrupt() {
    let pool = one_thread_pool();
    let (started_tx, started_rx) = mpsc::channel();
    let interrupted = Arc::new(AtomicBool::new(false));
    {
        let interrupted = Arc::clone(&interrupted);
        pool.execute(Box::new(move || {
            started_tx.send(()).unwrap();
            let slept = super::interruptible_wait::sleep(Duration::from_secs(60));
            interrupted.store(slept.is_err(), Ordering::SeqCst);
        }));
    }
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(interrupted_during(&pool, interruptible_shutdown));
    assert!(pool.is_terminated());
    assert!(interrupted.load(Ordering::SeqCst));
}

/// ExecutorUtil.java:65-67, :81-92: an interrupt of the waiting caller does not reach the
/// running task, which ends normally; the call returns true once the pool is terminated.
#[test]
fn blaze_only_uninterruptible_shutdown_lets_the_task_end_after_an_interrupt() {
    let pool = one_thread_pool();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let (flag_tx, flag_rx) = mpsc::channel();
    // A task that ends only when released, and reports its interrupt status then.
    pool.execute(Box::new(move || {
        started_tx.send(()).unwrap();
        release_rx.recv().unwrap();
        flag_tx
            .send(crate::thread_interrupt::is_current_interrupted())
            .unwrap();
    }));
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    let (caller_tx, caller_rx) = mpsc::channel();
    let caller = {
        let pool = Arc::clone(&pool);
        std::thread::spawn(move || {
            caller_tx.send(ThreadInterrupt::current()).unwrap();
            uninterruptible_shutdown(&*pool)
        })
    };
    let caller_interrupt = caller_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !pool.is_shutdown() {
        assert!(
            std::time::Instant::now() < deadline,
            "the caller shuts the pool down"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    caller_interrupt.interrupt();
    // The interrupt reaches the caller's wait before the task is released.
    std::thread::sleep(Duration::from_millis(200));
    assert!(!caller.is_finished(), "the interrupt does not end the wait");
    release_tx.send(()).unwrap();
    assert!(
        !flag_rx.recv_timeout(Duration::from_secs(30)).unwrap(),
        "the task is not interrupted"
    );
    assert!(caller.join().unwrap(), "the wait was interrupted");
    assert!(pool.is_terminated());
}

/// ExecutorUtil.java:104-118: the slack pool names its threads `name 0`, ...; with its one
/// thread busy, a task runs in the caller (the handler), and its idle thread ends after the
/// keep-alive time of three seconds.
#[test]
fn blaze_only_new_slack_pool_runs_a_task_in_the_caller_when_its_threads_are_busy() {
    let pool = new_slack_pool(1, "slack");
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    pool.execute(Box::new(move || {
        started_tx
            .send(std::thread::current().name().map(str::to_string))
            .unwrap();
        let _ = release_rx.recv();
    }));
    assert_eq!(
        started_rx.recv_timeout(Duration::from_secs(30)).unwrap(),
        Some("slack 0".to_string())
    );
    let ran_on = Arc::new(parking_lot::Mutex::new(None));
    {
        let ran_on = Arc::clone(&ran_on);
        pool.execute(Box::new(move || {
            *ran_on.lock() = Some(std::thread::current().id());
        }));
    }
    assert_eq!(*ran_on.lock(), Some(std::thread::current().id()));
    release_tx.send(()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while pool.get_pool_size() != 0 {
        assert!(std::time::Instant::now() < deadline, "the idle thread ends");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!pool.is_shutdown());
    pool.shutdown();
    assert!(pool.is_terminated());
}
