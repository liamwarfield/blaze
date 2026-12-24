//! Tests of `ThreadPoolExecutor` (thread_pool_executor.rs). Bazel's tree has no test of these
//! JDK methods, hence the `blaze_only_` names; each follows the JDK 25.0.1 lines it cites
//! (src.zip, java/util/concurrent/ThreadPoolExecutor.java). Not oracle-checked.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use parking_lot::Mutex;

use super::blocking_queue::LinkedBlockingQueue;
use super::executor::{Executor, ExecutorService, RejectedExecutionException};
use super::synchronous_queue::SynchronousQueue;
use super::thread_pool_executor::{NameFormatThreadFactory, ThreadPoolExecutor};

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

/// Waits until `f` holds, failing after thirty seconds.
fn eventually(f: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !f() {
        assert!(
            std::time::Instant::now() < deadline,
            "condition not reached"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A task that reports its start and runs until `release` is sent (or dropped).
fn blocker(started: mpsc::Sender<()>, release: mpsc::Receiver<()>) -> super::executor::Runnable {
    Box::new(move || {
        started.send(()).unwrap();
        let _ = release.recv();
    })
}

/// A pool on a `SynchronousQueue` whose handler runs a refused task in the caller, as
/// `newSlackPool` and the include pool make it (ExecutorUtil.java:108-115,
/// IncludeScanningModule.java:337-344).
fn caller_runs_pool(threads: usize, keep_alive: Duration) -> ThreadPoolExecutor {
    ThreadPoolExecutor::with_handler(
        threads,
        threads,
        keep_alive,
        Box::new(SynchronousQueue::new()),
        Box::new(NameFormatThreadFactory::new("caller-runs %d")),
        Box::new(|r: super::executor::Runnable, _: &ThreadPoolExecutor| r()),
    )
}

/// ThreadPoolExecutor.java:1310-1322: with its one thread busy, a pool on a `SynchronousQueue`
/// at its maximum cannot hand the task over or start a thread, so the handler runs it, here in
/// the calling thread.
#[test]
fn blaze_only_a_full_synchronous_queue_pool_hands_the_task_to_the_handler() {
    let pool = caller_runs_pool(1, Duration::ZERO);
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    pool.execute(blocker(started_tx, release_rx));
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    let ran_on = Arc::new(Mutex::new(None));
    {
        let ran_on = Arc::clone(&ran_on);
        pool.execute(Box::new(move || {
            *ran_on.lock() = Some(std::thread::current().id());
        }));
    }
    assert_eq!(*ran_on.lock(), Some(std::thread::current().id()));
    assert_eq!(pool.get_pool_size(), 1);
    release_tx.send(()).unwrap();
    pool.shutdown();
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
}

/// ThreadPoolExecutor.java:847-855 with :1321-1322: after `shutdown` no thread starts for a
/// task, and a handler written as a function runs it all the same (it does not look at the
/// state, unlike the JDK's `CallerRunsPolicy`).
#[test]
fn blaze_only_a_caller_runs_handler_runs_the_task_after_shutdown_too() {
    let pool = caller_runs_pool(1, Duration::ZERO);
    pool.shutdown();
    assert!(pool.is_terminated());
    let ran = Arc::new(AtomicBool::new(false));
    {
        let ran = Arc::clone(&ran);
        pool.execute(Box::new(move || ran.store(true, Ordering::SeqCst)));
    }
    assert!(ran.load(Ordering::SeqCst));
    assert_eq!(pool.get_pool_size(), 0);
}

/// ThreadPoolExecutor.java:1310-1322 with :847-860 and :988-1022: on a `SynchronousQueue`, a
/// second task while the core thread is busy starts a thread above the core size; a third, at
/// the maximum, is rejected (`AbortPolicy`); the thread above the core size ends after the
/// keep-alive time without a task, the core thread stays.
#[test]
fn blaze_only_a_thread_above_the_core_size_starts_when_the_queue_refuses_and_times_out() {
    let pool = ThreadPoolExecutor::new(
        1,
        2,
        Duration::from_millis(50),
        Box::new(SynchronousQueue::new()),
    );
    let (started_tx, started_rx) = mpsc::channel();
    let (release_a_tx, release_a_rx) = mpsc::channel();
    let (release_b_tx, release_b_rx) = mpsc::channel();
    pool.execute(blocker(started_tx.clone(), release_a_rx));
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    pool.execute(blocker(started_tx, release_b_rx));
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    assert_eq!(pool.get_pool_size(), 2);
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        pool.execute(Box::new(|| ()));
    }))
    .expect_err("rejected");
    assert!(
        payload
            .downcast_ref::<RejectedExecutionException>()
            .is_some()
    );
    release_a_tx.send(()).unwrap();
    release_b_tx.send(()).unwrap();
    eventually(|| pool.get_pool_size() == 1);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(pool.get_pool_size(), 1, "the core thread does not time out");
    pool.shutdown();
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
}

/// ThreadPoolExecutor.java:1609-1617 with :1004 and :958-968: once core threads may time out,
/// the idle core threads end after the keep-alive time, and none replaces them; a later task
/// starts a thread again.
#[test]
fn blaze_only_core_threads_end_after_the_keep_alive_time_when_allowed() {
    let pool = ThreadPoolExecutor::new(
        2,
        2,
        Duration::from_millis(50),
        Box::new(LinkedBlockingQueue::new()),
    );
    let (done_tx, done_rx) = mpsc::channel();
    for _ in 0..2 {
        let done_tx = done_tx.clone();
        pool.execute(Box::new(move || done_tx.send(()).unwrap()));
    }
    for _ in 0..2 {
        done_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    }
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(pool.get_pool_size(), 2, "core threads stay by default");
    pool.allow_core_thread_time_out(true);
    eventually(|| pool.get_pool_size() == 0);
    assert!(!pool.is_terminated());
    pool.execute(Box::new(move || done_tx.send(()).unwrap()));
    done_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    pool.shutdown();
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
}

/// ThreadPoolExecutor.java:1609-1611: with a zero keep-alive time, core threads may not time
/// out. Message from the record ~/.cache/blaze/work/i3/java-concurrent-record/record.txt
/// (sha256 9315013a…), line 2.
#[test]
fn blaze_only_allow_core_thread_time_out_with_a_zero_keep_alive_fails() {
    let pool = one_thread_pool();
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        pool.allow_core_thread_time_out(true);
    }))
    .expect_err("refused");
    assert_eq!(
        crate::uncaught_exception::panic_message(&*payload),
        "IllegalArgumentException: Core threads must have nonzero keep alive times"
    );
    pool.allow_core_thread_time_out(false);
    assert!(pool.shutdown_now().is_empty());
}

/// ThreadPoolExecutor.java:2029-2033 with :1873-1901: AbortPolicy's message names the pool's
/// run state and counts at the rejection; shape from the record
/// ~/.cache/blaze/work/i3/java-concurrent-record/record.txt (sha256 9315013a…), lines 3 and 5.
/// The task and the pool are written without Java's identities (text only, see `AbortPolicy`).
#[test]
fn blaze_only_abort_policy_message_names_the_state_and_counts() {
    let message = |pool: &ThreadPoolExecutor| {
        let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pool.execute(Box::new(|| ()));
        }))
        .expect_err("rejected");
        payload
            .downcast_ref::<RejectedExecutionException>()
            .expect("a RejectedExecutionException")
            .message
            .clone()
    };
    // Running at its maximum, its one thread busy, on a `SynchronousQueue` (line 5).
    let full = ThreadPoolExecutor::new(1, 1, Duration::ZERO, Box::new(SynchronousQueue::new()));
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    full.execute(blocker(started_tx, release_rx));
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    assert_eq!(
        message(&full),
        "Task java.lang.Runnable rejected from java.util.concurrent.ThreadPoolExecutor[Running, \
         pool size = 1, active threads = 1, queued tasks = 0, completed tasks = 0]"
    );
    release_tx.send(()).unwrap();
    full.shutdown();
    assert!(
        full.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
    // Terminated after three tasks (line 3's shape, with the completed tasks counted).
    let pool = one_thread_pool();
    for _ in 0..3 {
        pool.execute(Box::new(|| ()));
    }
    pool.shutdown();
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
    assert_eq!(pool.get_completed_task_count(), 3);
    assert_eq!(
        message(&pool),
        "Task java.lang.Runnable rejected from java.util.concurrent.ThreadPoolExecutor[Terminated, \
         pool size = 0, active threads = 0, queued tasks = 0, completed tasks = 3]"
    );
}

/// Executors.java:227-231 with ThreadPoolExecutor.java:1292-1322: the cached pool starts a thread
/// for each task while none is idle, named by the factory in creation order, rejects none, and
/// hands a later task to a thread that waits idle. The 60-second keep-alive is read from the
/// constructor's arguments; its effect is tested above
/// (`blaze_only_a_thread_above_the_core_size_starts_when_the_queue_refuses_and_times_out`).
/// Not oracle-checked.
#[test]
fn blaze_only_a_cached_pool_starts_threads_in_order_and_reuses_an_idle_one() {
    let pool = super::thread_pool_executor::new_cached_thread_pool(Box::new(
        NameFormatThreadFactory::new("t-%d"),
    ));
    let (started_tx, started_rx) = mpsc::channel();
    let mut releases = Vec::new();
    let mut names = Vec::new();
    for _ in 0..3 {
        let (release_tx, release_rx) = mpsc::channel::<()>();
        releases.push(release_tx);
        let started_tx = started_tx.clone();
        pool.execute(Box::new(move || {
            started_tx
                .send(std::thread::current().name().map(str::to_string))
                .unwrap();
            let _ = release_rx.recv();
        }));
        names.push(started_rx.recv_timeout(Duration::from_secs(30)).unwrap());
    }
    assert_eq!(
        names,
        [Some("t-0"), Some("t-1"), Some("t-2")].map(|n| n.map(str::to_string))
    );
    drop(releases);
    eventually(|| pool.get_active_count() == 0);
    // An idle thread takes the next task once it waits in the queue; until then a task may start
    // a new thread, which also becomes idle.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        std::thread::sleep(Duration::from_millis(100));
        let threads_before = pool.get_pool_size();
        let (ran_tx, ran_rx) = mpsc::channel();
        pool.execute(Box::new(move || {
            ran_tx
                .send(std::thread::current().name().map(str::to_string))
                .unwrap();
        }));
        let ran_on = ran_rx.recv_timeout(Duration::from_secs(30)).unwrap();
        if pool.get_pool_size() == threads_before {
            let n: usize = ran_on.unwrap()["t-".len()..].parse().unwrap();
            assert!(n < threads_before, "ran on an existing thread");
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no idle thread took a task"
        );
    }
    assert!(!pool.is_terminated());
    assert!(pool.shutdown_now().is_empty());
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
}

fn panic_text(f: impl FnOnce()) -> String {
    let payload =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).expect_err("the call throws");
    crate::uncaught_exception::panic_message(&*payload)
}

/// ThreadPoolExecutor.java:1503-1508, :1631-1636: on a pool of core size 2 and maximum 4, the
/// size setters refuse a maximum below the core size, a maximum of 0, a core size above the
/// maximum and a negative core size, with the JDK's messages, and the sizes stay as they were
/// (record ~/.cache/blaze/work/i3/java-concurrent-record/record-direct.txt, sha256 ff644027…,
/// lines 19-22).
#[test]
fn blaze_only_pool_size_setters_refuse_bad_sizes_with_the_jdks_messages() {
    let pool = ThreadPoolExecutor::new(
        2,
        4,
        Duration::from_secs(1),
        Box::new(LinkedBlockingQueue::new()),
    );
    assert_eq!(
        panic_text(|| pool.set_maximum_pool_size(1)),
        "IllegalArgumentException: maximumPoolSize must be greater than or equal to corePoolSize"
    );
    assert_eq!(
        panic_text(|| pool.set_maximum_pool_size(0)),
        "IllegalArgumentException: maximumPoolSize must be positive"
    );
    assert_eq!(
        panic_text(|| pool.set_core_pool_size(5)),
        "IllegalArgumentException: corePoolSize must be less than or equal to maximumPoolSize"
    );
    assert_eq!(
        panic_text(|| pool.set_core_pool_size(-1)),
        "IllegalArgumentException: corePoolSize must be non-negative"
    );
    assert_eq!(pool.get_core_pool_size(), 2);
    assert_eq!(pool.get_maximum_pool_size(), 4);
    pool.shutdown();
}

/// ThreadPoolExecutor.java:1509-1521: with its one thread busy and two tasks queued, raising the
/// core size to 3 starts two threads, one per queued task, and both tasks run while the first
/// is still busy. Not oracle-checked.
#[test]
fn blaze_only_a_larger_core_size_starts_threads_for_the_queued_tasks() {
    let pool = one_thread_pool();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    pool.execute(blocker(started_tx, release_rx));
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    let (ran_tx, ran_rx) = mpsc::channel();
    for i in 0..2 {
        let ran_tx = ran_tx.clone();
        pool.execute(Box::new(move || ran_tx.send(i).unwrap()));
    }
    assert_eq!(pool.get_pool_size(), 1);
    pool.set_maximum_pool_size(3);
    pool.set_core_pool_size(3);
    assert_eq!(
        (pool.get_core_pool_size(), pool.get_maximum_pool_size()),
        (3, 3)
    );
    let mut ran = [
        ran_rx.recv_timeout(Duration::from_secs(30)).unwrap(),
        ran_rx.recv_timeout(Duration::from_secs(30)).unwrap(),
    ];
    ran.sort();
    assert_eq!(ran, [0, 1]);
    assert_eq!(pool.get_pool_size(), 3);
    drop(release_tx);
    pool.shutdown();
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
}

/// Starts `n` threads on `pool` and waits until each has run its task and waits for the next.
fn start_idle_threads(pool: &ThreadPoolExecutor, n: usize) {
    let (started_tx, started_rx) = mpsc::channel();
    let mut releases = Vec::new();
    for _ in 0..n {
        let (release_tx, release_rx) = mpsc::channel::<()>();
        releases.push(release_tx);
        pool.execute(blocker(started_tx.clone(), release_rx));
    }
    for _ in 0..n {
        started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    }
    drop(releases);
    eventually(|| pool.get_active_count() == 0);
    assert_eq!(pool.get_pool_size(), n);
}

/// ThreadPoolExecutor.java:1511-1512 with :1004-1011: lowering the core size below the threads
/// that count interrupts the idle ones; those above the new size wait with the keep-alive time
/// (zero here) and end, down to the new size. Not oracle-checked.
#[test]
fn blaze_only_a_smaller_core_size_lets_the_idle_threads_above_it_end() {
    let pool = ThreadPoolExecutor::new(3, 3, Duration::ZERO, Box::new(LinkedBlockingQueue::new()));
    start_idle_threads(&pool, 3);
    pool.set_core_pool_size(1);
    eventually(|| pool.get_pool_size() == 1);
    assert_eq!(pool.get_core_pool_size(), 1);
    pool.shutdown();
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
}

/// ThreadPoolExecutor.java:1637-1639 with :1006-1011: lowering the maximum below the threads
/// that count interrupts the idle ones, and those above it end at once, even with no keep-alive
/// time out. Not oracle-checked.
#[test]
fn blaze_only_a_smaller_maximum_lets_the_idle_threads_above_it_end() {
    let pool = ThreadPoolExecutor::new(
        2,
        2,
        Duration::from_secs(60),
        Box::new(LinkedBlockingQueue::new()),
    );
    start_idle_threads(&pool, 2);
    pool.set_core_pool_size(1);
    pool.set_maximum_pool_size(1);
    eventually(|| pool.get_pool_size() == 1);
    assert_eq!(pool.get_maximum_pool_size(), 1);
    pool.shutdown();
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
}

/// AbstractExecutorService.java:122-127, :146-151 with FutureTask.java:318: `submit` runs the
/// task through `execute` and its future gives the value, the task's throw as an
/// `ExecutionException`, or nothing for a `Runnable`; after `shutdown` the rejection reaches
/// the caller of `submit`. Not oracle-checked.
#[test]
fn blaze_only_submit_runs_the_task_as_a_future_task() {
    let pool = one_thread_pool();
    assert_eq!(pool.submit(Box::new(|| 7)).get().ok(), Some(7));
    let thrown = pool.submit(Box::new(|| -> i32 {
        crate::check_state!(false, "from the task");
        0
    }));
    match thrown.get() {
        Err(super::future_task::FutureGetError::Execution(_)) => {}
        _ => panic!("expected an ExecutionException"),
    }
    let ran = Arc::new(AtomicBool::new(false));
    {
        let ran = Arc::clone(&ran);
        let future = pool.submit_runnable(Box::new(move || ran.store(true, Ordering::SeqCst)));
        assert!(future.get().is_ok());
        assert!(future.is_done());
    }
    assert!(ran.load(Ordering::SeqCst));
    pool.shutdown();
    let rejected = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        pool.submit_runnable(Box::new(|| ()));
    }))
    .expect_err("rejected");
    assert!(
        rejected
            .downcast_ref::<RejectedExecutionException>()
            .is_some()
    );
}
