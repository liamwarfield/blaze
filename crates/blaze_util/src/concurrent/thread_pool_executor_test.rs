//! Tests of `ThreadPoolExecutor` (thread_pool_executor.rs). Bazel's tree has no test of these
//! JDK methods, hence the `blaze_only_` names; each follows the JDK 25.0.1 lines it cites
//! (src.zip, java/util/concurrent/ThreadPoolExecutor.java). Not oracle-checked.
//! The tests of the fixed pool and `invokeAll` at the end follow JDK 25.0.2 lines and a record
//! of the JDK's behaviour, cited by line in each: record
//! ~/.cache/blaze/work/i3/java-concurrent-record/r25-2026-12-24/record-r25.txt, sha256 34b505e6….

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use parking_lot::Mutex;

use super::blocking_queue::{BlockingQueue, LinkedBlockingQueue};
use super::count_down_latch::CountDownLatch;
use super::executor::{Executor, ExecutorService, RejectedExecutionException};
use super::future_task::{FutureGetError, FutureTask};
use super::synchronous_queue::SynchronousQueue;
use super::thread_pool_executor::{NameFormatThreadFactory, ThreadFactory, ThreadPoolExecutor};
use crate::thread_interrupt::InterruptedException;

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

/// A linked queue whose first two `take` calls each send on `entered`, then wait for `gate`
/// before they take: two threads of a pool are held in `take` while the queue still holds one
/// task.
struct GatedQueue {
    inner: LinkedBlockingQueue<super::executor::Runnable>,
    takes: AtomicUsize,
    entered: mpsc::Sender<()>,
    gate: Arc<CountDownLatch>,
}

impl BlockingQueue<super::executor::Runnable> for GatedQueue {
    fn offer_or_return(
        &self,
        e: super::executor::Runnable,
    ) -> Result<(), super::executor::Runnable> {
        self.inner.offer_or_return(e)
    }

    fn put(&self, e: super::executor::Runnable) -> Result<(), InterruptedException> {
        self.inner.put(e)
    }

    fn take(&self) -> Result<super::executor::Runnable, InterruptedException> {
        if self.takes.fetch_add(1, Ordering::SeqCst) < 2 {
            self.entered.send(()).unwrap();
            self.gate.await_()?;
        }
        self.inner.take()
    }

    fn poll(&self) -> Option<super::executor::Runnable> {
        self.inner.poll()
    }

    fn poll_timeout(
        &self,
        timeout: Duration,
    ) -> Result<Option<super::executor::Runnable>, InterruptedException> {
        self.inner.poll_timeout(timeout)
    }

    fn size(&self) -> usize {
        self.inner.size()
    }

    fn remaining_capacity(&self) -> usize {
        self.inner.remaining_capacity()
    }

    fn drain_to(&self, c: &mut Vec<super::executor::Runnable>) -> usize {
        self.inner.drain_to(c)
    }
}

/// ThreadPoolExecutor.java:684-711 (`tryTerminate`, the call at :692), :746-766 and :943-956:
/// after `shutdown` both threads of a two-thread pool finish their tasks and wait in `take`
/// while one task is queued; one takes it, the other keeps waiting on the empty queue. When the
/// first one ends, its exit wakes one idle thread (the one left waiting), which sees the pool shut
/// down with nothing queued and ends too, so the pool terminates.
#[test]
fn blaze_only_shutdown_wakes_a_thread_left_waiting_in_take_after_another_took_the_last_task() {
    let (entered_tx, entered_rx) = mpsc::channel();
    let gate = Arc::new(CountDownLatch::new(1));
    let pool = ThreadPoolExecutor::new(
        2,
        2,
        Duration::ZERO,
        Box::new(GatedQueue {
            inner: LinkedBlockingQueue::new(),
            takes: AtomicUsize::new(0),
            entered: entered_tx,
            gate: Arc::clone(&gate),
        }),
    );
    let (started_tx, started_rx) = mpsc::channel();
    let (release1_tx, release1_rx) = mpsc::channel::<()>();
    let (release2_tx, release2_rx) = mpsc::channel::<()>();
    pool.execute(blocker(started_tx.clone(), release1_rx));
    pool.execute(blocker(started_tx, release2_rx));
    for _ in 0..2 {
        started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    }
    let ran = Arc::new(AtomicBool::new(false));
    {
        let ran = Arc::clone(&ran);
        pool.execute(Box::new(move || ran.store(true, Ordering::SeqCst)));
    }
    // Both threads run a task, so `shutdown` interrupts neither.
    pool.shutdown();
    drop(release1_tx);
    drop(release2_tx);
    for _ in 0..2 {
        entered_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    }
    gate.count_down();
    let terminated = pool
        .await_termination(Some(Duration::from_secs(10)))
        .expect("not interrupted");
    let ran = ran.load(Ordering::SeqCst);
    let is_terminated = pool.is_terminated();
    // Frees a thread still waiting, so that a failure leaves no thread behind.
    pool.shutdown_now();
    assert!(ran, "the queued task ran");
    assert!(
        terminated,
        "the pool did not terminate within 10 s after its last task: the thread left waiting in \
         take was never woken"
    );
    assert!(is_terminated);
}

/// FutureTask.java:318-321: `run` on a future another thread already runs returns at once; here
/// the task runs its own future again, and its value is still the outcome.
#[test]
fn blaze_only_run_on_a_future_already_running_returns_at_once() {
    let cell = Arc::new(std::sync::OnceLock::<Arc<FutureTask<bool>>>::new());
    let inner = Arc::clone(&cell);
    let future = FutureTask::new(Box::new(move || {
        inner.get().expect("set before run").run();
        true
    }));
    assert!(cell.set(Arc::clone(&future)).is_ok());
    future.run();
    assert_eq!(future.get().ok(), Some(true));
}

/// FutureTask.java:166-184 with :345-346 and :392-397: a task that cancels its own future with
/// an interrupt gets the interrupt; `run` returns once the cancel has delivered it (no wait on
/// itself), the future is cancelled, and the thread's interrupt status is still set.
#[test]
fn blaze_only_a_task_cancelling_its_own_future_leaves_the_interrupt_set_after_run() {
    let cell = Arc::new(std::sync::OnceLock::<Arc<FutureTask<()>>>::new());
    let inner = Arc::clone(&cell);
    let future = FutureTask::new(Box::new(move || {
        assert!(inner.get().expect("set before run").cancel(true));
    }));
    assert!(cell.set(Arc::clone(&future)).is_ok());
    let runner_future = Arc::clone(&future);
    let still_interrupted = std::thread::spawn(move || {
        runner_future.run();
        crate::thread_interrupt::interrupted()
    })
    .join()
    .expect("the runner thread did not panic");
    assert!(future.is_cancelled());
    assert!(still_interrupted);
}

/// Guava's ThreadFactoryBuilder.setNameFormat: a format with no conversion names every thread
/// with its text, and one with a single `%d` counts from 0 (record
/// ~/.cache/blaze/work/i3/java-concurrent-record/names-2026-12-24/record-names.txt, sha256
/// 8c07264b…, lines 36 and 37; AsynchronousTreeDeleter.java:63 passes "tree-deleter").
#[test]
fn blaze_only_name_formats_with_no_conversion_and_with_one_d() {
    let plain = NameFormatThreadFactory::new("tree-deleter");
    let names: Vec<String> = (0..3).map(|_| plain.new_thread_name()).collect();
    assert_eq!(names, ["tree-deleter", "tree-deleter", "tree-deleter"]);
    let counted = NameFormatThreadFactory::new("x %d");
    let names: Vec<String> = (0..3).map(|_| counted.new_thread_name()).collect();
    assert_eq!(names, ["x 0", "x 1", "x 2"]);
}

/// ThreadPoolExecutor.java:1254-1262: the constructor refuses a maximum below the core size and
/// a maximum of 0 with the JDK's messages (record
/// ~/.cache/blaze/work/i3/java-concurrent-record/record-misc.txt, sha256 05dee4da…, lines 23 and
/// 24).
#[test]
fn blaze_only_pool_constructor_refuses_bad_sizes_with_the_jdks_messages() {
    let make = |core: usize, max: usize| {
        let _ = ThreadPoolExecutor::new(
            core,
            max,
            Duration::from_secs(1),
            Box::new(LinkedBlockingQueue::new()),
        );
    };
    assert_eq!(
        panic_text(|| make(2, 1)),
        "IllegalArgumentException: maximumPoolSize must be greater than or equal to corePoolSize"
    );
    assert_eq!(
        panic_text(|| make(0, 0)),
        "IllegalArgumentException: maximumPoolSize must be positive"
    );
}

/// ThreadPoolExecutor.java:1412-1425: with a time limit of zero a pool that is not terminated
/// answers false before any wait, so an interrupt status set on the caller is not seen and stays
/// set. Not oracle-checked.
#[test]
fn blaze_only_await_termination_with_a_zero_limit_and_the_interrupt_set_answers_false() {
    let pool = one_thread_pool();
    let (answer, still_set) = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                crate::thread_interrupt::interrupt_current();
                let answer = pool.await_termination(Some(Duration::ZERO));
                (answer, crate::thread_interrupt::interrupted())
            })
            .join()
            .expect("the waiting thread did not panic")
    });
    assert_eq!(answer.ok(), Some(false));
    assert!(still_set);
    pool.shutdown();
}

/// ThreadPoolExecutor.java:2029-2033 with :1873-1901: after `shutdown`, with its one thread
/// still running a task, `execute` is rejected and the message names the state "Shutting down"
/// and the counts (record ~/.cache/blaze/work/i3/java-concurrent-record/record.txt, sha256
/// 9315013a…, line 4; the task and the pool written without Java's identities, see
/// `AbortPolicy`).
#[test]
fn blaze_only_abort_policy_message_while_shutting_down_with_a_task_running() {
    let pool = one_thread_pool();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    pool.execute(blocker(started_tx, release_rx));
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    pool.shutdown();
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        pool.execute(Box::new(|| ()));
    }))
    .expect_err("rejected");
    let message = payload
        .downcast_ref::<RejectedExecutionException>()
        .expect("a RejectedExecutionException")
        .message
        .clone();
    release_tx.send(()).unwrap();
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
    assert_eq!(
        message,
        "Task java.lang.Runnable rejected from java.util.concurrent.ThreadPoolExecutor[Shutting \
         down, pool size = 1, active threads = 1, queued tasks = 0, completed tasks = 0]"
    );
}

/// On a one-thread pool (core = maximum = 1 over a LinkedBlockingQueue, as
/// `Executors.newSingleThreadExecutor` builds it), task 1 sets its own interrupt status and
/// returns; task 2 runs on the same thread with its status clear, both when task 1 submitted it
/// and when it was submitted after task 1 had ended (ThreadPoolExecutor.java:1082-1086; record
/// ~/.cache/blaze/work/i3/java-concurrent-record/record-interrupt.txt, sha256 207a82d3…, lines 12
/// and 13).
#[test]
fn blaze_only_a_single_thread_pool_starts_the_next_task_with_the_interrupt_clear() {
    for submitted_by_task_1 in [true, false] {
        let pool = Arc::new(one_thread_pool());
        let (thread1_tx, thread1_rx) = mpsc::channel::<String>();
        let (task2_tx, task2_rx) = mpsc::channel::<(String, bool)>();
        let task2: super::executor::Runnable = Box::new(move || {
            let name = std::thread::current()
                .name()
                .unwrap_or_default()
                .to_string();
            task2_tx
                .send((name, crate::thread_interrupt::is_current_interrupted()))
                .unwrap();
        });
        let mut task2 = Some(task2);
        if submitted_by_task_1 {
            let inner_pool = Arc::clone(&pool);
            let task2 = task2.take();
            pool.execute(Box::new(move || {
                inner_pool.execute(task2.expect("task 2"));
                crate::thread_interrupt::interrupt_current();
                let name = std::thread::current()
                    .name()
                    .unwrap_or_default()
                    .to_string();
                thread1_tx.send(name).unwrap();
            }));
        } else {
            pool.execute(Box::new(move || {
                crate::thread_interrupt::interrupt_current();
                let name = std::thread::current()
                    .name()
                    .unwrap_or_default()
                    .to_string();
                thread1_tx.send(name).unwrap();
            }));
        }
        let thread1 = thread1_rx.recv_timeout(Duration::from_secs(30)).unwrap();
        if let Some(task2) = task2.take() {
            pool.execute(task2);
        }
        let (thread2, interrupted2) = task2_rx.recv_timeout(Duration::from_secs(30)).unwrap();
        pool.shutdown();
        assert!(
            pool.await_termination(Some(Duration::from_secs(30)))
                .expect("not interrupted")
        );
        assert_eq!(
            thread1, thread2,
            "submitted_by_task_1={submitted_by_task_1}"
        );
        assert!(!interrupted2, "submitted_by_task_1={submitted_by_task_1}");
    }
}

/// Executors.java:88-91 (record-r25.txt, line 40): core size and maximum are the size, and each of
/// three tasks given to `invoke_all` starts its own core thread, from none before. The keep-alive
/// time and the queue are read from the function's arguments: the pool has no getter for either
/// (the JDK's `getKeepAliveTime` and `getQueue` are left out, with no caller at the pin).
#[test]
fn blaze_only_a_fixed_thread_pool_has_its_size_as_core_and_maximum_and_a_thread_per_task() {
    let pool = super::thread_pool_executor::new_fixed_thread_pool(3);
    assert_eq!(pool.get_core_pool_size(), 3);
    assert_eq!(pool.get_maximum_pool_size(), 3);
    assert_eq!(pool.get_pool_size(), 0);
    let tasks: Vec<super::fork_join_pool::Callable<u8>> =
        vec![Box::new(|| 0), Box::new(|| 1), Box::new(|| 2)];
    pool.invoke_all(tasks).expect("not interrupted");
    assert_eq!(pool.get_pool_size(), 3);
    pool.shutdown();
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
}

/// AbstractExecutorService.java:263-280 (record-r25.txt, line 41): the futures come back in the
/// tasks' order, each done, with the tasks' values.
#[test]
fn blaze_only_invoke_all_returns_the_futures_in_order_all_done() {
    let pool = super::thread_pool_executor::new_fixed_thread_pool(3);
    let tasks: Vec<super::fork_join_pool::Callable<String>> = ["a", "b", "c"]
        .into_iter()
        .map(|v| -> super::fork_join_pool::Callable<String> { Box::new(move || v.to_string()) })
        .collect();
    let futures = pool.invoke_all(tasks).expect("not interrupted");
    assert_eq!(futures.len(), 3);
    assert!(futures.iter().all(|f| f.is_done()));
    let values: Vec<String> = futures.iter().map(|f| f.get().expect("a value")).collect();
    assert_eq!(values, ["a", "b", "c"]);
    pool.shutdown();
}

/// AbstractExecutorService.java:273-279 (record-r25.txt, lines 42-44): a task that throws does not
/// end the wait; its future holds an ExecutionException over what it threw, and the others hold
/// their values; none is cancelled. The cause is checked by the crate's text of the panic (the
/// JDK's class name without its package).
#[test]
fn blaze_only_invoke_all_waits_past_a_throwing_task() {
    let pool = super::thread_pool_executor::new_fixed_thread_pool(3);
    let tasks: Vec<super::fork_join_pool::Callable<String>> = vec![
        Box::new(|| "a".to_string()),
        Box::new(|| -> String {
            crate::check_state!(false, "x");
            String::new()
        }),
        Box::new(|| "c".to_string()),
    ];
    let futures = pool.invoke_all(tasks).expect("not interrupted");
    assert!(futures.iter().all(|f| f.is_done() && !f.is_cancelled()));
    assert_eq!(futures[0].get().ok().as_deref(), Some("a"));
    match futures[1].get() {
        Err(FutureGetError::Execution(t)) => {
            assert_eq!(t.lock().message(), "IllegalStateException: x")
        }
        other => panic!("expected an ExecutionException, got {other:?}"),
    }
    assert_eq!(futures[2].get().ok().as_deref(), Some("c"));
    pool.shutdown();
}

/// AbstractExecutorService.java:281-284 with :336 and :341 (record-r25.txt, line 45): on a pool of
/// one thread, the first task waits and the second stays queued; an interrupt of the thread in
/// `invoke_all` ends it with InterruptedException, the flag cleared, and every future is
/// cancelled with an interrupt of its runner: the first task's wait sees the interrupt and the
/// second task never runs. The futures' own states (the record's `isCancelled` and `isDone`) are
/// not read here: this path returns no futures, and the port has no `newTaskFor` to override;
/// their cancellation is checked through its effects.
#[test]
fn blaze_only_an_interrupted_invoke_all_cancels_every_future() {
    let pool = Arc::new(super::thread_pool_executor::new_fixed_thread_pool(1));
    let (started_tx, started_rx) = mpsc::channel();
    let release = Arc::new(CountDownLatch::new(1));
    let first_wait_interrupted = Arc::new(AtomicBool::new(false));
    let second_ran = Arc::new(AtomicBool::new(false));
    let tasks: Vec<super::fork_join_pool::Callable<()>> = {
        let release = Arc::clone(&release);
        let first_wait_interrupted = Arc::clone(&first_wait_interrupted);
        let second_ran = Arc::clone(&second_ran);
        vec![
            Box::new(move || {
                started_tx.send(()).unwrap();
                let waited = release.await_();
                first_wait_interrupted.store(waited.is_err(), Ordering::SeqCst);
            }),
            Box::new(move || second_ran.store(true, Ordering::SeqCst)),
        ]
    };
    let (interrupt_tx, interrupt_rx) = mpsc::channel();
    let caller = {
        let pool = Arc::clone(&pool);
        std::thread::spawn(move || {
            interrupt_tx
                .send(crate::thread_interrupt::ThreadInterrupt::current())
                .unwrap();
            let result = pool.invoke_all(tasks).map(|futures| futures.len());
            (result, crate::thread_interrupt::is_current_interrupted())
        })
    };
    let caller_interrupt = interrupt_rx.recv().unwrap();
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    caller_interrupt.interrupt();
    let (result, flag_after) = caller.join().unwrap();
    assert_eq!(result, Err(InterruptedException));
    assert!(!flag_after, "the flag is cleared");
    eventually(|| first_wait_interrupted.load(Ordering::SeqCst));
    pool.shutdown();
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
    assert!(
        !second_ran.load(Ordering::SeqCst),
        "the queued task never ran"
    );
}

/// AbstractExecutorService.java:269-271 and :281-284 (record-r25.txt, line 46): after `shutdown`,
/// the first `execute` is rejected, the rejection leaves `invoke_all` as the handler threw it,
/// and the task never runs. Asserted from the record: the exception type, the message's start
/// `Task `, its ` rejected from java.util.concurrent.ThreadPoolExecutor`, and its end, the pool's
/// state and counts. Not asserted: the task part (the record has the `FutureTask`'s identity
/// and state) and the pool's identity hash, which `AbortPolicy`'s PORT note covers.
#[test]
fn blaze_only_invoke_all_after_shutdown_is_rejected_and_runs_nothing() {
    let pool = super::thread_pool_executor::new_fixed_thread_pool(1);
    pool.shutdown();
    let ran = Arc::new(AtomicBool::new(false));
    let tasks: Vec<super::fork_join_pool::Callable<()>> = {
        let ran = Arc::clone(&ran);
        vec![Box::new(move || ran.store(true, Ordering::SeqCst))]
    };
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = pool.invoke_all(tasks);
    }))
    .expect_err("rejected");
    let message = &payload
        .downcast_ref::<RejectedExecutionException>()
        .expect("a RejectedExecutionException")
        .message;
    assert!(message.starts_with("Task "), "{message}");
    assert!(
        message.contains(" rejected from java.util.concurrent.ThreadPoolExecutor"),
        "{message}"
    );
    assert!(
        message.ends_with(
            "[Terminated, pool size = 0, active threads = 0, queued tasks = 0, completed tasks = 0]"
        ),
        "{message}"
    );
    assert!(!ran.load(Ordering::SeqCst));
}

/// Executors.java:88-91 with ThreadPoolExecutor.java:1254-1262 (record-r25.txt, line 47): a size of
/// 0 fails in the constructor with the JDK's message.
#[test]
fn blaze_only_a_fixed_thread_pool_of_zero_threads_fails_with_the_jdks_message() {
    assert_eq!(
        panic_text(|| {
            let _ = super::thread_pool_executor::new_fixed_thread_pool(0);
        }),
        "IllegalArgumentException: maximumPoolSize must be positive"
    );
}

/// Executors.java:151-156 (record-r25.txt, line 48): the factory names the pool's threads; two
/// tasks that each wait until both run are on threads "x 0" and "x 1".
#[test]
fn blaze_only_a_fixed_thread_pool_with_a_factory_names_its_threads() {
    let pool = super::thread_pool_executor::new_fixed_thread_pool_with_factory(
        2,
        Box::new(NameFormatThreadFactory::new("x %d")),
    );
    let both = Arc::new(CountDownLatch::new(2));
    let (names_tx, names_rx) = mpsc::channel();
    for _ in 0..2 {
        let both = Arc::clone(&both);
        let names_tx = names_tx.clone();
        pool.execute(Box::new(move || {
            names_tx
                .send(std::thread::current().name().map(str::to_string))
                .unwrap();
            both.count_down();
            assert!(
                both.await_timeout(Duration::from_secs(30))
                    .expect("not interrupted")
            );
        }));
    }
    let mut names: Vec<Option<String>> = (0..2)
        .map(|_| names_rx.recv_timeout(Duration::from_secs(30)).unwrap())
        .collect();
    names.sort();
    assert_eq!(names, [Some("x 0".to_string()), Some("x 1".to_string())]);
    pool.shutdown();
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted")
    );
}
