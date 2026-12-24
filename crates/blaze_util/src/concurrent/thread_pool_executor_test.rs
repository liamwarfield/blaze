//! Tests of `ThreadPoolExecutor.shutdownNow` (thread_pool_executor.rs). Bazel's tree has no test
//! of this JDK method, hence the `blaze_only_` names; each follows the JDK 25.0.1 lines it cites
//! (src.zip, java/util/concurrent/ThreadPoolExecutor.java). Not oracle-checked.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use parking_lot::Mutex;

use super::blocking_queue::LinkedBlockingQueue;
use super::executor::{Executor, ExecutorService, RejectedExecutionException};
use super::thread_pool_executor::ThreadPoolExecutor;

fn one_thread_pool() -> ThreadPoolExecutor {
    ThreadPoolExecutor::new(1, 1, Duration::ZERO, Box::new(LinkedBlockingQueue::new()))
}

/// A task that reports its start, sleeps until interrupted (at most a minute), and records
/// whether the sleep was interrupted.
fn sleeper(started: mpsc::Sender<()>, interrupted: &Arc<AtomicBool>) -> super::executor::Runnable {
    let interrupted = Arc::clone(interrupted);
    Box::new(move || {
        started.send(()).unwrap();
        let slept = super::interruptible_wait::sleep(Duration::from_secs(60));
        interrupted.store(slept.is_err(), Ordering::SeqCst);
    })
}

/// ThreadPoolExecutor.java:1368-1381 with :723 and :804: the running task's thread is
/// interrupted, the queued tasks come back in queue order without having run, and the pool
/// terminates (:687-691).
#[test]
fn blaze_only_shutdown_now_returns_the_queued_tasks_and_interrupts_the_running_one() {
    let pool = one_thread_pool();
    let (started_tx, started_rx) = mpsc::channel();
    let interrupted = Arc::new(AtomicBool::new(false));
    pool.execute(sleeper(started_tx, &interrupted));
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    let log = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    for name in ["b", "c"] {
        let log = Arc::clone(&log);
        pool.execute(Box::new(move || log.lock().push(name)));
    }
    let tasks = pool.shutdown_now();
    assert_eq!(tasks.len(), 2);
    assert!(pool.is_shutdown());
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
    assert!(interrupted.load(Ordering::SeqCst));
    assert!(log.lock().is_empty(), "no queued task ran");
    for task in tasks {
        task();
    }
    assert_eq!(*log.lock(), ["b", "c"]);
}

/// ThreadPoolExecutor.java:1368-1381 with :687-691: with no thread started the pool terminates
/// at once, and a later `execute` is rejected.
#[test]
fn blaze_only_execute_after_shutdown_now_is_rejected() {
    let pool = one_thread_pool();
    assert!(pool.shutdown_now().is_empty());
    assert!(pool.is_terminated());
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        pool.execute(Box::new(|| ()));
    }))
    .expect_err("rejected");
    assert!(
        payload
            .downcast_ref::<RejectedExecutionException>()
            .is_some()
    );
}

/// ThreadPoolExecutor.java:664 and :1373-1374: after `shutdown`, `shutdownNow` still moves the
/// pool to the stop and interrupts the task that `shutdown` let run.
#[test]
fn blaze_only_shutdown_now_after_shutdown_interrupts_the_running_task() {
    let pool = one_thread_pool();
    let (started_tx, started_rx) = mpsc::channel();
    let interrupted = Arc::new(AtomicBool::new(false));
    pool.execute(sleeper(started_tx, &interrupted));
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    pool.shutdown();
    assert!(!pool.is_terminated());
    assert!(pool.shutdown_now().is_empty());
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
    assert!(interrupted.load(Ordering::SeqCst));
}
