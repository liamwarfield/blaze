//! Tests of `ExecutorUtil.uninterruptibleShutdownNow` (executor_util.rs). Bazel's tree has no
//! test of `ExecutorUtil`, hence the `blaze_only_` names; each follows the Java lines it cites.
//! Not oracle-checked.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use super::blocking_queue::LinkedBlockingQueue;
use super::executor::{Executor, ExecutorService};
use super::executor_util::uninterruptible_shutdown_now;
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
