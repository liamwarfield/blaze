//! Tests of the fork-join pool's blocking support ([`managed_block`], [`WorkerSlot`],
//! [`SpareThreadBudget`], [`managed_block_parked`], [`managed_block_parked_with`],
//! [`ResumeTicket`]).
//!
//! PORT: no Java counterpart (blocking engine, deleted in stage 7): Bazel never blocks a pool
//! thread, and these pieces exist for Blaze's blocking Skyframe engine. Each test names the
//! invariant of `fork_join_pool.rs` it checks.
//!
//! Also the tests of `submit`, `invoke_all` and `InterruptibleTask` (the `blaze_only_` tests at
//! the end), which follow the JDK lines they cite.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use super::executor::{Executor, ExecutorService, RejectedExecutionException, Runnable};
use super::fork_join_pool::{
    Callable, ExecutionCause, ExecutionException, ForkJoinPool, GetError, PoolMeasurements,
    ResumeTicket, SpareThreadBudget, WorkerSlot, managed_block, managed_block_parked,
    managed_block_parked_with,
};
use super::named_fork_join_pool::{new_named_pool, new_named_pool_with_stack_size};
use super::throwable::JavaError;
use crate::thread_interrupt::{InterruptedException, ThreadInterrupt};

/// A budget that counts reservations, with a cap.
struct CountingBudget {
    reserved: AtomicUsize,
    peak: AtomicUsize,
    cap: usize,
}

impl CountingBudget {
    fn new(cap: usize) -> Arc<CountingBudget> {
        Arc::new(CountingBudget {
            reserved: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
            cap,
        })
    }
}

impl SpareThreadBudget for CountingBudget {
    fn try_reserve(&self) -> bool {
        let mut cur = self.reserved.load(Ordering::SeqCst);
        loop {
            if cur >= self.cap {
                return false;
            }
            match self
                .reserved
                .compare_exchange(cur, cur + 1, Ordering::SeqCst, Ordering::SeqCst)
            {
                Ok(_) => {
                    self.peak.fetch_max(cur + 1, Ordering::SeqCst);
                    return true;
                }
                Err(actual) => cur = actual,
            }
        }
    }
    fn force_reserve(&self) {
        let now = self.reserved.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
    }
    fn release(&self) {
        self.reserved.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A flag a test thread waits on, with a deadline.
#[derive(Default)]
struct Flag {
    set: Mutex<bool>,
    cv: Condvar,
}

impl Flag {
    fn set(&self) {
        *self.set.lock() = true;
        self.cv.notify_all();
    }
    /// Waits until the flag is set or `timeout` passes; returns whether it was set.
    fn wait(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut set = self.set.lock();
        while !*set {
            if self.cv.wait_until(&mut set, deadline).timed_out() {
                break;
            }
        }
        *set
    }
}

/// Waits until every reservation of `budget` is given back (workers give theirs back as they
/// end, just after the pool is terminated).
fn await_released(budget: &CountingBudget) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while budget.reserved.load(Ordering::SeqCst) > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(budget.reserved.load(Ordering::SeqCst), 0, "all given back");
}

fn await_terminated(pool: &dyn ExecutorService) {
    pool.shutdown();
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted"),
        "the pool terminates"
    );
}

/// Invariant (3) of `managed_block`: a block gives its slot back first, so a task queued behind
/// the only worker runs while that worker blocks (without a budget the pool has no cap).
#[test]
fn a_task_queued_behind_a_blocked_worker_runs_on_a_spare() {
    let pool = new_named_pool("block-test", 1);
    let ran = Arc::new(Flag::default());
    let done = Arc::new(Flag::default());
    let spare_ran = Arc::new(AtomicBool::new(false));
    {
        let pool2 = Arc::clone(&pool);
        let ran = Arc::clone(&ran);
        let done = Arc::clone(&done);
        let spare_ran = Arc::clone(&spare_ran);
        pool.execute(Box::new(move || {
            let ran2 = Arc::clone(&ran);
            pool2.execute(Box::new(move || ran2.set()));
            let seen = managed_block(false, || ran.wait(Duration::from_secs(30)));
            spare_ran.store(seen, Ordering::SeqCst);
            done.set();
        }));
    }
    assert!(
        done.wait(Duration::from_secs(60)),
        "the blocked task returns"
    );
    assert!(
        spare_ran.load(Ordering::SeqCst),
        "the queued task ran while the worker blocked"
    );
    await_terminated(&*pool);
}

/// A worker started in place of a blocked thread ends when that thread returns; its thread stays
/// dormant and runs the worker of the next block, with the counts of a new worker.
#[test]
fn blocks_one_after_the_other_reuse_the_thread_of_the_spare() {
    const BLOCKS: usize = 50;
    let pool = new_named_pool("reuse-test", 1);
    let budget = CountingBudget::new(2);
    pool.set_spare_thread_budget(budget.clone());
    let spares = Arc::new(Mutex::new(std::collections::HashSet::new()));
    let done = Arc::new(Flag::default());
    {
        let (pool2, spares, done) = (Arc::clone(&pool), Arc::clone(&spares), Arc::clone(&done));
        pool.execute(Box::new(move || {
            for _ in 0..BLOCKS {
                let ran = Arc::new(Flag::default());
                let (ran2, spares) = (Arc::clone(&ran), Arc::clone(&spares));
                pool2.execute(Box::new(move || {
                    spares.lock().insert(std::thread::current().id());
                    ran2.set();
                }));
                assert!(managed_block(false, || ran.wait(Duration::from_secs(30))));
                // The spare's worker has ended: this thread is the pool's only one again.
                let deadline = Instant::now() + Duration::from_secs(30);
                while pool2.thread_counts_for_testing().0 > 1 && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(1));
                }
                assert_eq!(pool2.thread_counts_for_testing(), (1, 1, 0));
            }
            done.set();
        }));
    }
    assert!(done.wait(Duration::from_secs(60)), "every block returns");
    let threads = spares.lock().len();
    assert!(
        threads < BLOCKS / 2,
        "{BLOCKS} blocks started {threads} threads"
    );
    await_terminated(&*pool);
    await_released(&budget);
}

/// Invariant (1) of `managed_block`: at most `parallelism` threads run a task and are not
/// blocked; a thread whose block ends waits for the slot of the spare that took its place.
#[test]
fn a_returning_thread_waits_for_a_slot() {
    let pool = new_named_pool("slot-test", 1);
    let outside_blocks = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let spare_started = Arc::new(Flag::default());
    let done = Arc::new(Flag::default());
    let enter = {
        let outside_blocks = Arc::clone(&outside_blocks);
        let peak = Arc::clone(&peak);
        move || {
            let now = outside_blocks.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(now, Ordering::SeqCst);
        }
    };
    let leave = {
        let outside_blocks = Arc::clone(&outside_blocks);
        move || {
            outside_blocks.fetch_sub(1, Ordering::SeqCst);
        }
    };
    {
        let pool2 = Arc::clone(&pool);
        let spare_started = Arc::clone(&spare_started);
        let done = Arc::clone(&done);
        let enter = enter.clone();
        let leave = leave.clone();
        pool.execute(Box::new(move || {
            enter();
            let spare_started2 = Arc::clone(&spare_started);
            let enter2 = enter.clone();
            let leave2 = leave.clone();
            pool2.execute(Box::new(move || {
                enter2();
                spare_started2.set();
                // Runs on while the first task's block has ended.
                std::thread::sleep(Duration::from_millis(200));
                leave2();
            }));
            leave();
            managed_block(false, || spare_started.wait(Duration::from_secs(30)));
            enter();
            leave();
            done.set();
        }));
    }
    assert!(done.wait(Duration::from_secs(60)));
    assert_eq!(
        peak.load(Ordering::SeqCst),
        1,
        "two threads of a pool of one ran outside a block at once"
    );
    await_terminated(&*pool);
}

/// The budget's invariant: a block's spare is reserved under the cap, unless the block is
/// forced; the pool's first worker is always reserved.
#[test]
fn the_budget_caps_spares_unless_the_block_is_forced() {
    for force in [false, true] {
        let pool = new_named_pool("budget-test", 1);
        let budget = CountingBudget::new(1);
        pool.set_spare_thread_budget(budget.clone());
        let ran = Arc::new(Flag::default());
        let result = Arc::new(Mutex::new(None));
        let done = Arc::new(Flag::default());
        {
            let pool2 = Arc::clone(&pool);
            let ran = Arc::clone(&ran);
            let result = Arc::clone(&result);
            let done = Arc::clone(&done);
            pool.execute(Box::new(move || {
                let ran2 = Arc::clone(&ran);
                pool2.execute(Box::new(move || ran2.set()));
                let seen = managed_block(force, || ran.wait(Duration::from_millis(500)));
                *result.lock() = Some(seen);
                done.set();
            }));
        }
        assert!(done.wait(Duration::from_secs(60)));
        assert_eq!(
            *result.lock(),
            Some(force),
            "force {force}: the queued task ran during the block only if forced"
        );
        // After the block the queued task runs on the worker in any case.
        assert!(ran.wait(Duration::from_secs(30)));
        await_terminated(&*pool);
        await_released(&budget);
        assert_eq!(
            budget.peak.load(Ordering::SeqCst),
            if force { 2 } else { 1 }
        );
    }
}

/// `WorkerSlot::hold`: a thread that continues a worker's stack holds its slot, and its block
/// gives that slot back to the pool.
#[test]
fn a_thread_holding_a_workers_slot_gives_it_back_when_it_blocks() {
    let pool = new_named_pool_with_stack_size("hold-test", 1, 4 << 20);
    let ran = Arc::new(Flag::default());
    let done = Arc::new(Flag::default());
    let seen = Arc::new(AtomicBool::new(false));
    {
        let pool2 = Arc::clone(&pool);
        let ran = Arc::clone(&ran);
        let done = Arc::clone(&done);
        let seen = Arc::clone(&seen);
        pool.execute(Box::new(move || {
            let slot = WorkerSlot::current().expect("a worker has a slot");
            let ran2 = Arc::clone(&ran);
            pool2.execute(Box::new(move || ran2.set()));
            // The worker waits for the thread that continues its stack, keeping its slot.
            let ok = std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        slot.hold(|| managed_block(false, || ran.wait(Duration::from_secs(30))))
                    })
                    .join()
                    .expect("no panic")
            });
            seen.store(ok, Ordering::SeqCst);
            done.set();
        }));
    }
    assert!(done.wait(Duration::from_secs(60)));
    assert!(
        seen.load(Ordering::SeqCst),
        "the queued task ran while the holder blocked"
    );
    await_terminated(&*pool);
}

/// `ensure_worker_for_queued_tasks`: a forced request starts a worker for queued tasks although
/// the budget's cap is reached.
#[test]
fn a_forced_request_starts_a_worker_beyond_the_cap() {
    let pool = new_named_pool("ensure-test", 1);
    let budget = CountingBudget::new(1);
    pool.set_spare_thread_budget(budget.clone());
    let ran = Arc::new(Flag::default());
    let done = Arc::new(Flag::default());
    let seen = Arc::new(AtomicBool::new(false));
    {
        let pool2 = Arc::clone(&pool);
        let ran = Arc::clone(&ran);
        let done = Arc::clone(&done);
        let seen = Arc::clone(&seen);
        pool.execute(Box::new(move || {
            let ran2 = Arc::clone(&ran);
            pool2.execute(Box::new(move || ran2.set()));
            let ok = managed_block(false, || {
                pool2.ensure_worker_for_queued_tasks();
                ran.wait(Duration::from_secs(30))
            });
            seen.store(ok, Ordering::SeqCst);
            done.set();
        }));
    }
    assert!(done.wait(Duration::from_secs(60)));
    assert!(seen.load(Ordering::SeqCst), "the queued task got a worker");
    await_terminated(&*pool);
    await_released(&budget);
}

/// A task is never lost to a worker's end: a spare that ends beyond the pool's limit (the
/// thread it replaced returned from its block) hands the tasks on its deque to the other workers.
/// Here the spare queues a task on its own deque and finishes while the blocked worker returns.
#[test]
fn a_spare_that_ends_beyond_the_limit_hands_on_the_tasks_of_its_deque() {
    let pool = new_named_pool("handoff-test", 1);
    let unblock = Arc::new(Flag::default());
    let last_ran = Arc::new(Flag::default());
    {
        let pool2 = Arc::clone(&pool);
        let unblock = Arc::clone(&unblock);
        let last_ran = Arc::clone(&last_ran);
        pool.execute(Box::new(move || {
            let pool3 = Arc::clone(&pool2);
            let unblock2 = Arc::clone(&unblock);
            // Queued on this worker's deque; the spare started by the block below takes it.
            pool2.execute(Box::new(move || {
                // On the spare: onto the spare's own deque.
                pool3.execute(Box::new(move || last_ran.set()));
                unblock2.set();
                // The blocked worker returns meanwhile and waits for this spare to end.
                std::thread::sleep(Duration::from_millis(300));
            }));
            managed_block(false, || unblock.wait(Duration::from_secs(30)));
        }));
    }
    assert!(
        last_ran.wait(Duration::from_secs(60)),
        "the task left on the ended spare's deque ran"
    );
    await_terminated(&*pool);
}

/// A burst of tasks gets up to `parallelism` threads although the running tasks wait without a
/// block: a task forks eight tasks onto its own deque and waits for them, each of which waits
/// until all eight have started (the JDK's pool signals on from a worker that takes a task while
/// more are queued).
#[test]
fn a_burst_of_tasks_that_wait_without_a_block_gets_parallelism_threads() {
    const N: usize = 8;
    let pool = new_named_pool("burst-test", N + 1);
    let arrived = Arc::new((Mutex::new(0usize), Condvar::new()));
    let all_met = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(Flag::default());
    {
        let pool2 = Arc::clone(&pool);
        let arrived = Arc::clone(&arrived);
        let all_met = Arc::clone(&all_met);
        let done = Arc::clone(&done);
        pool.execute(Box::new(move || {
            for _ in 0..N {
                let arrived = Arc::clone(&arrived);
                let all_met = Arc::clone(&all_met);
                // On this worker: onto its own deque.
                pool2.execute(Box::new(move || {
                    let deadline = Instant::now() + Duration::from_secs(30);
                    let (count, cv) = &*arrived;
                    let mut count = count.lock();
                    *count += 1;
                    cv.notify_all();
                    while *count < N {
                        if cv.wait_until(&mut count, deadline).timed_out() {
                            break;
                        }
                    }
                    if *count >= N {
                        all_met.fetch_add(1, Ordering::SeqCst);
                    }
                }));
            }
            // Waits without a block, holding its slot.
            let deadline = Instant::now() + Duration::from_secs(60);
            while all_met.load(Ordering::SeqCst) < N && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            done.set();
        }));
    }
    assert!(
        done.wait(Duration::from_secs(90)),
        "the forking task returns"
    );
    assert_eq!(
        all_met.load(Ordering::SeqCst),
        N,
        "all the forked tasks ran at once"
    );
    await_terminated(&*pool);
}

/// A worker that fails outside the tasks it runs ends through the pool's exit (the JDK's
/// `ForkJoinWorkerThread.run` calls `deregisterWorker`): the slot it held for the task it took
/// is given back and it no longer counts as live, so the next task gets a worker. The task it
/// had taken is cancelled with it, as the JDK cancels a dying worker's tasks.
#[test]
fn a_worker_that_fails_after_a_take_gives_back_its_slot_and_is_replaced() {
    // The failure reaches the process's uncaught-exception handler.
    let _serial = crate::uncaught_exception::HANDLER_TEST_LOCK.lock();
    let pool = new_named_pool("fail-after-take-test", 1);
    pool.test_hooks()
        .panic_after_take
        .store(true, Ordering::SeqCst);
    let lost_ran = Arc::new(AtomicBool::new(false));
    {
        let lost_ran = Arc::clone(&lost_ran);
        pool.execute(Box::new(move || lost_ran.store(true, Ordering::SeqCst)));
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    while pool.thread_counts_for_testing() != (0, 0, 0) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        pool.thread_counts_for_testing(),
        (0, 0, 0),
        "no worker and no slot left counted"
    );
    let ran = Arc::new(Flag::default());
    {
        let ran = Arc::clone(&ran);
        pool.execute(Box::new(move || ran.set()));
    }
    assert!(ran.wait(Duration::from_secs(30)), "the next task ran");
    assert!(
        !lost_ran.load(Ordering::SeqCst),
        "the task the failed worker had taken was cancelled"
    );
    await_terminated(&*pool);
}

/// A task queued while the only worker leaves is not left without a worker: the worker had
/// found nothing queued and its keep-alive ended, and the task's signal still saw it live and
/// started no worker; the leaving worker signals once it no longer counts (the JDK's
/// `deregisterWorker` ends with `signalWork`).
#[test]
fn a_task_queued_while_the_last_worker_leaves_gets_a_worker() {
    let pool = new_named_pool("leave-race-test", 1);
    *pool.test_hooks().keep_alive.lock() = Some(Duration::from_millis(50));
    let ran = Arc::new(Flag::default());
    {
        let pool2 = Arc::downgrade(&pool);
        let ran = Arc::clone(&ran);
        *pool.test_hooks().before_deregister.lock() = Some(Box::new(move || {
            let pool2 = pool2.upgrade().expect("the pool is alive");
            // From the leaving worker, which is no longer the pool's: a submission.
            pool2.execute(Box::new(move || ran.set()));
        }));
    }
    let first_ran = Arc::new(Flag::default());
    {
        let first_ran = Arc::clone(&first_ran);
        pool.execute(Box::new(move || first_ran.set()));
    }
    assert!(
        first_ran.wait(Duration::from_secs(30)),
        "the first task ran"
    );
    assert!(
        ran.wait(Duration::from_secs(30)),
        "the task queued while the worker left ran"
    );
    await_terminated(&*pool);
}

/// A task given to `execute` that throws calls the thread's uncaught exception handler on its
/// worker, and the worker goes on: the task it had queued on its deque runs afterwards, on the
/// same worker (JDK 25.0.1 src.zip: ForkJoinTask.java:1742-1763; the auditor's probe on the
/// oracle's 25.0.2 with a handler that only records).
#[test]
fn a_throwing_execute_task_calls_the_handler_on_its_worker_which_goes_on() {
    use crate::uncaught_exception::{
        CrashContextKind, HANDLER_TEST_LOCK, get_default_uncaught_exception_handler,
        set_default_uncaught_exception_handler,
    };
    let _serial = HANDLER_TEST_LOCK.lock();
    let before = get_default_uncaught_exception_handler();
    let seen: Arc<Mutex<Vec<(String, CrashContextKind, Option<String>)>>> = Arc::default();
    {
        let seen = Arc::clone(&seen);
        set_default_uncaught_exception_handler(Arc::new(move |message, kind| {
            let thread = std::thread::current().name().map(str::to_owned);
            seen.lock().push((message.to_owned(), kind, thread));
        }));
    }
    let pool = new_named_pool("throw-goes-on-test", 1);
    let thrower_thread: Arc<Mutex<Option<String>>> = Arc::default();
    let child_thread: Arc<Mutex<Option<String>>> = Arc::default();
    let child_ran = Arc::new(Flag::default());
    {
        let pool2 = Arc::clone(&pool);
        let thrower_thread = Arc::clone(&thrower_thread);
        let child_thread = Arc::clone(&child_thread);
        let child_ran = Arc::clone(&child_ran);
        pool.execute(Box::new(move || {
            *thrower_thread.lock() = std::thread::current().name().map(str::to_owned);
            // On this worker's deque.
            pool2.execute(Box::new(move || {
                *child_thread.lock() = std::thread::current().name().map(str::to_owned);
                child_ran.set();
            }));
            panic!("thrown by an execute task");
        }));
    }
    let ran = child_ran.wait(Duration::from_secs(30));
    if let Some(handler) = before {
        set_default_uncaught_exception_handler(handler);
    }
    assert!(ran, "the task queued by the throwing task ran");
    let thrower = thrower_thread.lock().clone();
    assert!(thrower.is_some());
    assert_eq!(*child_thread.lock(), thrower, "on the same worker");
    let seen = seen.lock().clone();
    assert!(
        seen.iter().any(
            |(message, kind, thread)| message == "thrown by an execute task"
                && *kind == CrashContextKind::Halt
                && *thread == thrower
        ),
        "the handler ran on the worker: {seen:?}"
    );
    assert_eq!(pool.thread_counts_for_testing().0, 1, "the worker lives on");
    await_terminated(&*pool);
}

/// The worker clears its interrupt status at the start of a task given to `execute`, not between
/// forked tasks: a forked task that interrupts its own thread leaves the next forked task on
/// that worker interrupted, and a later `execute` task starts clear (JDK 25.0.1 src.zip:
/// ForkJoinTask.java:1650; the auditor's probe on the oracle's 25.0.2; the record
/// ~/.cache/blaze/work/i3/java-concurrent-record/record-interrupt.txt, sha256 207a82d3…, rows
/// `leftoverInterrupt namedForkJoinPool(2)` `forked-by-task-1` (true) and
/// `submitted-by-task-1` (false)).
#[test]
fn an_interrupt_a_forked_task_leaves_reaches_the_next_forked_task_but_not_an_execute_task() {
    use super::fork_join_pool::fork;
    use crate::thread_interrupt::{interrupt_current, interrupted, is_current_interrupted};
    let pool = new_named_pool("fork-interrupt-test", 1);
    let next_forked_saw = Arc::new(AtomicBool::new(false));
    let execute_saw = Arc::new(AtomicBool::new(true));
    let done = Arc::new(Flag::default());
    {
        let pool2 = Arc::clone(&pool);
        let next_forked_saw = Arc::clone(&next_forked_saw);
        let execute_saw = Arc::clone(&execute_saw);
        let done = Arc::clone(&done);
        pool.execute(Box::new(move || {
            // Last in, first out on this worker's deque: the forked task that interrupts runs
            // first, then the one that looks, then the execute task.
            pool2.execute(Box::new(move || {
                execute_saw.store(is_current_interrupted(), Ordering::SeqCst);
                interrupted();
                done.set();
            }));
            fork(Box::new(move || {
                next_forked_saw.store(is_current_interrupted(), Ordering::SeqCst);
            }));
            fork(Box::new(interrupt_current));
        }));
    }
    assert!(done.wait(Duration::from_secs(30)), "the tasks ran");
    assert!(
        next_forked_saw.load(Ordering::SeqCst),
        "the next forked task saw the interrupt"
    );
    assert!(
        !execute_saw.load(Ordering::SeqCst),
        "the execute task started clear"
    );
    await_terminated(&*pool);
}

/// `ForkJoinPool::measurements`: a non-forced block at the budget's cap, with a task queued, is
/// a refused start; the peaks count the one worker and the one blocked thread.
#[test]
fn the_pool_measures_its_peaks_and_the_starts_its_budget_refused() {
    let pool = new_named_pool("measure-test", 1);
    let budget = CountingBudget::new(1);
    pool.set_spare_thread_budget(budget.clone());
    let ran = Arc::new(Flag::default());
    let done = Arc::new(Flag::default());
    {
        let pool2 = Arc::clone(&pool);
        let ran = Arc::clone(&ran);
        let done = Arc::clone(&done);
        pool.execute(Box::new(move || {
            let ran2 = Arc::clone(&ran);
            pool2.execute(Box::new(move || ran2.set()));
            managed_block(false, || ran.wait(Duration::from_millis(200)));
            done.set();
        }));
    }
    assert!(done.wait(Duration::from_secs(60)));
    assert!(ran.wait(Duration::from_secs(30)));
    let m: PoolMeasurements = pool.measurements();
    await_terminated(&*pool);
    await_released(&budget);
    assert_eq!(m.parallelism, 1);
    assert_eq!(m.peak_live, 1);
    assert_eq!(m.peak_blocked, 1);
    assert!(m.refused_starts >= 1, "{m:?}");
}

// ---------------------------------------------------------------------------------------------
// Parks with the continue flag and resume tasks (restart plan r9 section 6, state 1, steps 2 to
// 4; errata 10 and 11). Invariants (4) to (6) of `fork_join_pool.rs`.
// ---------------------------------------------------------------------------------------------

type Log = Arc<Mutex<Vec<String>>>;

fn new_log() -> Log {
    Arc::new(Mutex::new(Vec::new()))
}

fn thread_name() -> String {
    std::thread::current().name().unwrap_or("?").to_string()
}

/// A task that logs `name`.
fn logging(log: &Log, name: &'static str) -> Runnable {
    let log = Arc::clone(log);
    Box::new(move || log.lock().push(name.to_string()))
}

/// Waits until `cond` holds, for at most 30 seconds.
fn wait_until(what: &str, cond: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !cond() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The ticket of a park, handed from the parked frame to the task that pushes its resume.
#[derive(Default)]
struct TicketBox {
    ticket: Mutex<Option<ResumeTicket>>,
    ready: Flag,
}

impl TicketBox {
    fn put(&self, ticket: &ResumeTicket) {
        *self.ticket.lock() = Some(ticket.clone());
        self.ready.set();
    }
    fn get(&self) -> ResumeTicket {
        assert!(self.ready.wait(Duration::from_secs(30)), "the frame parked");
        self.ticket.lock().clone().expect("a ticket")
    }
}

/// Runs `body` as a task of `pool` and waits for it to end.
fn run_on(pool: &Arc<ForkJoinPool>, body: impl FnOnce(Arc<ForkJoinPool>) + Send + 'static) {
    let done = Arc::new(Flag::default());
    {
        let pool2 = Arc::clone(pool);
        let done = Arc::clone(&done);
        pool.execute(Box::new(move || {
            body(pool2);
            done.set();
        }));
    }
    assert!(done.wait(Duration::from_secs(60)), "the task ends");
}

/// Pushes `names` from the calling worker; the last one sets `all_ran` once all have run.
fn push_counted(pool: &ForkJoinPool, log: &Log, names: &[&'static str], all_ran: &Arc<Flag>) {
    let left = Arc::new(AtomicUsize::new(names.len()));
    for &name in names {
        let (log, left, all_ran) = (Arc::clone(log), Arc::clone(&left), Arc::clone(all_ran));
        pool.execute(Box::new(move || {
            log.lock().push(name.to_string());
            if left.fetch_sub(1, Ordering::SeqCst) == 1 {
                all_ran.set();
            }
        }));
    }
}

/// Invariant (4): a worker forks `t1..t3` and parks with the flag; at parallelism 1 the worker
/// in its place continues the parked deque from its newest end, as Java's one worker (which did
/// not wait) pops its own deque: `t3, t2, t1`.
#[test]
fn parked_deque_is_continued_newest_first_at_one_thread() {
    let pool = new_named_pool("park-order", 1);
    let log = new_log();
    {
        let log = Arc::clone(&log);
        run_on(&pool, move |pool| {
            let all_ran = Arc::new(Flag::default());
            push_counted(&pool, &log, &["t1", "t2", "t3"], &all_ran);
            managed_block_parked(true, |_| all_ran.wait(Duration::from_secs(30)));
            log.lock().push("parent".to_string());
        });
    }
    assert_eq!(*log.lock(), ["t3", "t2", "t1", "parent"]);
    assert_eq!(pool.lent_and_parked_for_testing(), (0, 0));
    await_terminated(&*pool);
}

/// Without the flag the take order is the one before: the worker in the parked worker's place
/// steals the oldest task first.
#[test]
fn without_the_flag_the_oldest_task_is_stolen_first() {
    let pool = new_named_pool("park-noflag", 1);
    let log = new_log();
    {
        let log = Arc::clone(&log);
        run_on(&pool, move |pool| {
            let all_ran = Arc::new(Flag::default());
            push_counted(&pool, &log, &["t1", "t2", "t3"], &all_ran);
            managed_block(true, || all_ran.wait(Duration::from_secs(30)));
            log.lock().push("parent".to_string());
        });
    }
    assert_eq!(*log.lock(), ["t1", "t2", "t3", "parent"]);
    await_terminated(&*pool);
}

/// Invariant (4) at two threads: the continuer takes the parked deque's newest task, the other
/// worker its oldest, as Java's thief would.
#[test]
fn at_two_threads_the_continuer_takes_the_newest_and_the_other_worker_the_oldest() {
    let pool = new_named_pool("park-two", 2);
    let started: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let gate = Arc::new(Flag::default());
    let all_ran = Arc::new(Flag::default());
    {
        let main = {
            let (started, gate, all_ran) = (
                Arc::clone(&started),
                Arc::clone(&gate),
                Arc::clone(&all_ran),
            );
            let pool_for_main = Arc::clone(&pool);
            std::thread::spawn(move || {
                run_on(&pool_for_main, move |pool| {
                    let left = Arc::new(AtomicUsize::new(3));
                    for name in ["t1", "t2", "t3"] {
                        let (started, gate, all_ran, left) = (
                            Arc::clone(&started),
                            Arc::clone(&gate),
                            Arc::clone(&all_ran),
                            Arc::clone(&left),
                        );
                        pool.execute(Box::new(move || {
                            started.lock().push((name.to_string(), thread_name()));
                            if name != "t2" {
                                assert!(gate.wait(Duration::from_secs(30)), "the gate opens");
                            }
                            if left.fetch_sub(1, Ordering::SeqCst) == 1 {
                                all_ran.set();
                            }
                        }));
                    }
                    managed_block_parked(true, |_| all_ran.wait(Duration::from_secs(30)));
                });
            })
        };
        wait_until("t1 and t3 started", || started.lock().len() >= 2);
        {
            let started = started.lock();
            let names: Vec<&str> = started.iter().map(|(n, _)| n.as_str()).collect();
            assert!(
                names.contains(&"t1") && names.contains(&"t3"),
                "the oldest and the newest are taken first: {names:?}"
            );
            assert_ne!(started[0].1, started[1].1, "by two threads");
        }
        gate.set();
        main.join().expect("the test thread");
    }
    assert_eq!(started.lock()[2].0, "t2");
    await_terminated(&*pool);
}

/// Invariant (4), nested parks: a continuer that parks passes the deque it continues, below its
/// own, to its own continuer, which takes the latest parked deque first. Each park ends by the
/// resume its last child pushes, as the engine's commit does. Java's order at one thread:
/// `a2, b2, b1, a2 again, a1, the parent again`.
#[test]
fn nested_parks_take_the_latest_parked_deque_first() {
    let pool = new_named_pool("park-nested", 1);
    let log = new_log();
    {
        let log = Arc::clone(&log);
        run_on(&pool, move |pool| {
            let a_park = Arc::new(TicketBox::default());
            let a_done = Arc::new(Flag::default());
            let a_left = Arc::new(AtomicUsize::new(2));
            for name in ["a1", "a2"] {
                let (pool2, log, a_park, a_done, a_left) = (
                    Arc::clone(&pool),
                    Arc::clone(&log),
                    Arc::clone(&a_park),
                    Arc::clone(&a_done),
                    Arc::clone(&a_left),
                );
                pool.execute(Box::new(move || {
                    log.lock().push(name.to_string());
                    if name == "a2" {
                        let b_park = Arc::new(TicketBox::default());
                        let b_done = Arc::new(Flag::default());
                        let b_left = Arc::new(AtomicUsize::new(2));
                        for b in ["b1", "b2"] {
                            let (log, b_park, b_done, b_left) = (
                                Arc::clone(&log),
                                Arc::clone(&b_park),
                                Arc::clone(&b_done),
                                Arc::clone(&b_left),
                            );
                            pool2.execute(Box::new(move || {
                                log.lock().push(b.to_string());
                                if b_left.fetch_sub(1, Ordering::SeqCst) == 1 {
                                    assert!(b_park.get().push_resume(), "a2's resume");
                                    b_done.set();
                                }
                            }));
                        }
                        managed_block_parked(true, |ticket| {
                            b_park.put(ticket);
                            b_done.wait(Duration::from_secs(30))
                        });
                        log.lock().push("a2 again".to_string());
                    }
                    if a_left.fetch_sub(1, Ordering::SeqCst) == 1 {
                        assert!(a_park.get().push_resume(), "the parent's resume");
                        a_done.set();
                    }
                }));
            }
            managed_block_parked(true, |ticket| {
                a_park.put(ticket);
                a_done.wait(Duration::from_secs(30))
            });
            log.lock().push("parent again".to_string());
        });
    }
    assert_eq!(
        *log.lock(),
        ["a2", "b2", "b1", "a2 again", "a1", "parent again"]
    );
    wait_until("no record left", || {
        pool.lent_and_parked_for_testing() == (0, 0)
    });
    await_terminated(&*pool);
}

/// Invariant (5), the return at one thread: the resume is pushed by a worker with another task
/// queued under it (`u`, on the parked deque it continues); the frame's continuation runs before
/// that task, nothing starts while the woken frame is held before it takes the lent slot, and
/// the frame's pushes land on the taker's deque (`x` runs next, on the taker's thread).
#[test]
fn the_resume_runs_the_frame_before_the_task_queued_under_it() {
    let pool = new_named_pool("park-return", 1);
    let log = new_log();
    let tickets = Arc::new(TicketBox::default());
    {
        let log2 = Arc::clone(&log);
        *pool.test_hooks().before_take_lent.lock() = Some(Box::new(move || {
            log2.lock().push("hook".to_string());
            std::thread::sleep(Duration::from_millis(100));
        }));
    }
    {
        let (log, tickets) = (Arc::clone(&log), Arc::clone(&tickets));
        run_on(&pool, move |pool| {
            let c_done = Arc::new(Flag::default());
            pool.execute(logging(&log, "u"));
            {
                let (log, tickets, c_done) =
                    (Arc::clone(&log), Arc::clone(&tickets), Arc::clone(&c_done));
                pool.execute(Box::new(move || {
                    log.lock().push(format!("c on {}", thread_name()));
                    assert!(tickets.get().push_resume(), "the resume is pushed");
                    c_done.set();
                }));
            }
            managed_block_parked(true, |ticket| {
                tickets.put(ticket);
                c_done.wait(Duration::from_secs(30))
            });
            log.lock().push("parent again".to_string());
            let log2 = Arc::clone(&log);
            pool.execute(Box::new(move || {
                log2.lock().push(format!("x on {}", thread_name()))
            }));
        });
    }
    wait_until("u ran", || log.lock().iter().any(|l| l == "u"));
    let log = log.lock().clone();
    assert_eq!(log.len(), 5, "{log:?}");
    let taker = log[0].strip_prefix("c on ").expect("c first").to_string();
    assert_eq!(log[1..3], ["hook", "parent again"]);
    assert_eq!(
        log[3],
        format!("x on {taker}"),
        "the frame pushed onto the taker's deque"
    );
    assert_eq!(log[4], "u");
    wait_until("the lent slot back", || {
        pool.lent_and_parked_for_testing() == (0, 0)
    });
    await_terminated(&*pool);
}

/// Invariant (5) at two threads: a thief steals the resume from the deque of the worker that
/// pushed it, which is still busy, and the frame goes on on the thief's slot.
#[test]
fn a_resume_stolen_by_a_thief_runs_the_frame() {
    let pool = new_named_pool("park-thief", 2);
    let tickets = Arc::new(TicketBox::default());
    let gate = Arc::new(Flag::default());
    let continued = Arc::new(Flag::default());
    let names: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
    let main = {
        let (pool, tickets, gate, continued, names) = (
            Arc::clone(&pool),
            Arc::clone(&tickets),
            Arc::clone(&gate),
            Arc::clone(&continued),
            Arc::clone(&names),
        );
        std::thread::spawn(move || {
            run_on(&pool, move |pool| {
                let c_done = Arc::new(Flag::default());
                {
                    let (tickets, gate, c_done, names) = (
                        Arc::clone(&tickets),
                        Arc::clone(&gate),
                        Arc::clone(&c_done),
                        Arc::clone(&names),
                    );
                    pool.execute(Box::new(move || {
                        names.lock().push(("c".to_string(), thread_name()));
                        assert!(tickets.get().push_resume(), "the resume is pushed");
                        c_done.set();
                        assert!(gate.wait(Duration::from_secs(30)), "the gate opens");
                    }));
                }
                managed_block_parked(true, |ticket| {
                    tickets.put(ticket);
                    c_done.wait(Duration::from_secs(30))
                });
                let names2 = Arc::clone(&names);
                pool.execute(Box::new(move || {
                    names2.lock().push(("x".to_string(), thread_name()))
                }));
                continued.set();
            })
        })
    };
    assert!(
        continued.wait(Duration::from_secs(30)),
        "the frame goes on while the pusher is still busy"
    );
    // The gate opens once x ran: x is on the thief's deque, and the pusher, still busy, cannot
    // steal it.
    wait_until("x ran", || names.lock().len() == 2);
    gate.set();
    main.join().expect("the test thread");
    let names = names.lock();
    assert_ne!(
        names[0].1, names[1].1,
        "x ran on the thief's deque, not on c's thread"
    );
    drop(names);
    wait_until("the lent slot back", || {
        pool.lent_and_parked_for_testing() == (0, 0)
    });
    await_terminated(&*pool);
}

/// Invariant (6): a resume dropped unrun (the deque of a worker that died is cancelled) ends the
/// park, and the frame returns by the wait for a slot.
#[test]
fn a_resume_dropped_unrun_returns_the_frame_by_the_wait_for_a_slot() {
    let pool = new_named_pool("park-drop", 1);
    let log = new_log();
    let tickets = Arc::new(TicketBox::default());
    {
        let (log, tickets) = (Arc::clone(&log), Arc::clone(&tickets));
        run_on(&pool, move |pool| {
            let c_done = Arc::new(Flag::default());
            {
                let (pool2, log, tickets, c_done) = (
                    Arc::clone(&pool),
                    Arc::clone(&log),
                    Arc::clone(&tickets),
                    Arc::clone(&c_done),
                );
                pool.execute(Box::new(move || {
                    assert!(tickets.get().push_resume(), "the resume is pushed");
                    pool2.execute(logging(&log, "y"));
                    pool2
                        .test_hooks()
                        .panic_after_take
                        .store(true, Ordering::SeqCst);
                    c_done.set();
                }));
            }
            managed_block_parked(true, |ticket| {
                tickets.put(ticket);
                c_done.wait(Duration::from_secs(30))
            });
            log.lock().push("parent again".to_string());
        });
    }
    assert_eq!(*log.lock(), ["parent again"], "y died with its worker");
    assert_eq!(pool.lent_and_parked_for_testing(), (0, 0));
    await_terminated(&*pool);
}

/// Invariant (6): a park that ended another way first refuses a resume pushed later.
#[test]
fn a_resume_after_the_park_ended_is_not_pushed() {
    let pool = new_named_pool("park-stale", 1);
    let pushed = Arc::new(AtomicBool::new(true));
    {
        let pushed = Arc::clone(&pushed);
        run_on(&pool, move |_pool| {
            let ticket = managed_block_parked(true, |ticket| ticket.clone());
            assert!(!ticket.is_inert());
            pushed.store(ticket.push_resume(), Ordering::SeqCst);
        });
    }
    assert!(!pushed.load(Ordering::SeqCst));
    assert_eq!(pool.lent_and_parked_for_testing(), (0, 0));
    await_terminated(&*pool);
}

/// A park on a thread without a worker's stack records nothing: its ticket is inert.
#[test]
fn a_park_outside_the_pool_has_an_inert_ticket() {
    let inert = managed_block_parked(true, |ticket| ticket.is_inert());
    assert!(inert);
}

/// Invariant (4): a continuer that parks, with both orders of return (its own frame first, and
/// the first frame first); every task runs and the pool's records are gone at the end.
#[test]
fn a_continuer_that_parks_returns_in_either_order() {
    for own_first in [true, false] {
        let pool = new_named_pool("park-continuer", 1);
        let log = new_log();
        {
            let log = Arc::clone(&log);
            run_on(&pool, move |pool| {
                let flag_a = Arc::new(Flag::default());
                let flag_b = Arc::new(Flag::default());
                {
                    let (pool2, log, flag_a, flag_b) = (
                        Arc::clone(&pool),
                        Arc::clone(&log),
                        Arc::clone(&flag_a),
                        Arc::clone(&flag_b),
                    );
                    pool.execute(Box::new(move || {
                        log.lock().push("a1".to_string());
                        {
                            let (log, flag_a, flag_b) =
                                (Arc::clone(&log), Arc::clone(&flag_a), Arc::clone(&flag_b));
                            pool2.execute(Box::new(move || {
                                log.lock().push("b".to_string());
                                if own_first {
                                    flag_b.set();
                                }
                                flag_a.set();
                            }));
                        }
                        managed_block_parked(true, |_| flag_b.wait(Duration::from_secs(30)));
                        log.lock().push("a1 again".to_string());
                    }));
                }
                managed_block_parked(true, |_| flag_a.wait(Duration::from_secs(30)));
                log.lock().push("parent again".to_string());
                flag_b.set();
            });
        }
        wait_until("a1 again", || log.lock().iter().any(|l| l == "a1 again"));
        let log = log.lock().clone();
        assert_eq!(log[..2], ["a1", "b"], "{log:?}");
        assert!(log.contains(&"parent again".to_string()), "{log:?}");
        wait_until("no record left", || {
            pool.lent_and_parked_for_testing() == (0, 0)
        });
        await_terminated(&*pool);
    }
}

/// Invariant (4): a continuer that dies cancels its own deque only; the parked deque it
/// continued keeps its tasks and gets a new continuer.
#[test]
fn a_continuer_that_dies_leaves_the_parked_deque_its_tasks() {
    let pool = new_named_pool("park-dies", 1);
    let log = new_log();
    {
        let log = Arc::clone(&log);
        run_on(&pool, move |pool| {
            let a1_ran = Arc::new(Flag::default());
            {
                let (log, a1_ran) = (Arc::clone(&log), Arc::clone(&a1_ran));
                pool.execute(Box::new(move || {
                    log.lock().push("a1".to_string());
                    a1_ran.set();
                }));
            }
            {
                let (pool2, log) = (Arc::clone(&pool), Arc::clone(&log));
                pool.execute(Box::new(move || {
                    log.lock().push("a2".to_string());
                    pool2.execute(logging(&log, "y"));
                    pool2
                        .test_hooks()
                        .panic_after_take
                        .store(true, Ordering::SeqCst);
                }));
            }
            managed_block_parked(true, |_| a1_ran.wait(Duration::from_secs(30)));
            log.lock().push("parent again".to_string());
        });
    }
    assert_eq!(*log.lock(), ["a2", "a1", "parent again"]);
    assert_eq!(pool.lent_and_parked_for_testing(), (0, 0));
    await_terminated(&*pool);
}

/// The hand-on: a worker beyond the limit after a return by the wait for a slot ends with tasks
/// on its deque; they go on top of the parked deque it continues, oldest first, so the newest
/// stays newest: the returned frame's worker then takes `y2` before `y1`.
#[test]
fn a_worker_ending_after_a_return_hands_its_tasks_onto_the_deque_it_continues() {
    let pool = new_named_pool("park-handon", 1);
    let log = new_log();
    {
        let log = Arc::clone(&log);
        run_on(&pool, move |pool| {
            let flag_a = Arc::new(Flag::default());
            {
                let (pool2, log, flag_a) =
                    (Arc::clone(&pool), Arc::clone(&log), Arc::clone(&flag_a));
                pool.execute(Box::new(move || {
                    log.lock().push("a1".to_string());
                    pool2.execute(logging(&log, "y1"));
                    pool2.execute(logging(&log, "y2"));
                    flag_a.set();
                    wait_until("the frame returning", || pool2.returning_for_testing() == 1);
                }));
            }
            managed_block_parked(true, |_| flag_a.wait(Duration::from_secs(30)));
            log.lock().push("parent again".to_string());
        });
    }
    wait_until("y1 ran", || log.lock().len() == 4);
    assert_eq!(*log.lock(), ["a1", "parent again", "y2", "y1"]);
    await_terminated(&*pool);
}

/// The park is forced (restart plan r9 N-27): with the budget's cap at the pool's size, a chain
/// of parks each over a queued task completes, and the peak of live workers is the pool size
/// plus the chain's parked frames.
#[test]
fn forced_parks_start_continuers_whatever_the_cap() {
    let budget = CountingBudget::new(1);
    let pool = new_named_pool("park-cap", 1);
    pool.set_spare_thread_budget(budget.clone());
    let log = new_log();
    fn chain(pool: Arc<ForkJoinPool>, log: Log, depth: usize, done: Arc<Flag>) {
        if depth == 0 {
            log.lock().push("leaf".to_string());
            done.set();
            return;
        }
        let below = Arc::new(Flag::default());
        {
            let (pool2, log, below) = (Arc::clone(&pool), Arc::clone(&log), Arc::clone(&below));
            pool.execute(Box::new(move || chain(pool2, log, depth - 1, below)));
        }
        managed_block_parked(true, |_| below.wait(Duration::from_secs(30)));
        log.lock().push(format!("frame {depth}"));
        done.set();
    }
    {
        let log = Arc::clone(&log);
        run_on(&pool, move |pool| {
            chain(pool, log, 3, Arc::new(Flag::default()))
        });
    }
    assert_eq!(*log.lock(), ["leaf", "frame 1", "frame 2", "frame 3"]);
    assert_eq!(
        pool.measurements().peak_live,
        4,
        "the pool size plus three parked frames"
    );
    await_terminated(&*pool);
    await_released(&budget);
}

/// Erratum 10 E2: a task that panics on a lent slot gives the slot back once, at the task's end;
/// the taker goes on and the pool's counts are as before the park.
#[test]
fn a_panic_on_a_lent_slot_gives_the_slot_back_once() {
    let pool = new_named_pool("park-panic", 1);
    let log = new_log();
    let tickets = Arc::new(TicketBox::default());
    {
        let (pool2, log, tickets) = (Arc::clone(&pool), Arc::clone(&log), Arc::clone(&tickets));
        pool.execute(Box::new(move || {
            let c_done = Arc::new(Flag::default());
            {
                let (tickets, c_done) = (Arc::clone(&tickets), Arc::clone(&c_done));
                pool2.execute(Box::new(move || {
                    assert!(tickets.get().push_resume(), "the resume is pushed");
                    c_done.set();
                }));
            }
            managed_block_parked(true, |ticket| {
                tickets.put(ticket);
                c_done.wait(Duration::from_secs(30))
            });
            pool2.execute(logging(&log, "x"));
            panic!("a function's panic on the lent slot");
        }));
    }
    wait_until("x ran", || log.lock().len() == 1);
    wait_until("the counts back", || {
        pool.lent_and_parked_for_testing() == (0, 0) && {
            let (_, running, blocked) = pool.thread_counts_for_testing();
            running == 0 && blocked == 0
        }
    });
    await_terminated(&*pool);
}

/// Restart plan r9 N-32: at two threads, a worker that was busy at the park becomes the
/// continuer (no worker is started for it); after the return on the lent slot the frame's thread
/// is within the limit, takes a new deque and goes on; every task runs once.
#[test]
fn after_a_return_on_a_lent_slot_a_thread_within_the_limit_takes_a_new_deque() {
    let budget = CountingBudget::new(2);
    let pool = new_named_pool("park-newdeque", 2);
    pool.set_spare_thread_budget(budget.clone());
    let log = new_log();
    let tickets = Arc::new(TicketBox::default());
    let gate = Arc::new(Flag::default());
    let busy = Arc::new(Flag::default());
    {
        let (gate, busy) = (Arc::clone(&gate), Arc::clone(&busy));
        pool.execute(Box::new(move || {
            busy.set();
            assert!(gate.wait(Duration::from_secs(30)), "the gate opens");
        }));
    }
    assert!(busy.wait(Duration::from_secs(30)), "one worker is busy");
    let finished = Arc::new(Flag::default());
    {
        let (log, tickets, gate, finished) = (
            Arc::clone(&log),
            Arc::clone(&tickets),
            Arc::clone(&gate),
            Arc::clone(&finished),
        );
        let pool2 = Arc::clone(&pool);
        pool.execute(Box::new(move || {
            let u2_done = Arc::new(Flag::default());
            pool2.execute(logging(&log, "u1"));
            {
                let (log, tickets, u2_done) =
                    (Arc::clone(&log), Arc::clone(&tickets), Arc::clone(&u2_done));
                pool2.execute(Box::new(move || {
                    log.lock().push("u2".to_string());
                    assert!(tickets.get().push_resume(), "the resume is pushed");
                    u2_done.set();
                }));
            }
            // An unforced park at the budget's cap starts no worker: the busy worker becomes the
            // continuer once the gate opens.
            managed_block_parked(false, |ticket| {
                tickets.put(ticket);
                gate.set();
                u2_done.wait(Duration::from_secs(30))
            });
            log.lock().push("parent again".to_string());
            pool2.execute(logging(&log, "x"));
            finished.set();
        }));
    }
    assert!(finished.wait(Duration::from_secs(30)), "the frame ends");
    wait_until("every task ran", || log.lock().len() == 4);
    let mut ran = log.lock().clone();
    ran.sort();
    assert_eq!(ran, ["parent again", "u1", "u2", "x"]);
    assert_eq!(
        pool.measurements().peak_live,
        2,
        "no worker started for the park"
    );
    wait_until("no record left", || {
        pool.lent_and_parked_for_testing() == (0, 0)
    });
    await_terminated(&*pool);
    await_released(&budget);
}

/// Restart plan r9 N-33 (erratum 10 E4): a thread that cannot start at a block leaves the
/// pool's counts as they were before the block, and the failure is the crash of a failed thread
/// start.
#[test]
fn a_thread_that_cannot_start_at_a_park_leaves_the_counts_as_they_were() {
    for flagged in [false, true] {
        let pool = new_named_pool("park-nostart", 1);
        let outcome: Arc<Mutex<Option<(String, (usize, usize, usize), (usize, usize))>>> =
            Arc::new(Mutex::new(None));
        {
            let outcome = Arc::clone(&outcome);
            run_on(&pool, move |pool| {
                pool.execute(Box::new(|| {}));
                let before = pool.thread_counts_for_testing();
                pool.fail_next_worker_spawn_for_testing();
                let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if flagged {
                        managed_block_parked(true, |_| ());
                    } else {
                        managed_block(true, || ());
                    }
                }))
                .expect_err("the start fails");
                let error = failed
                    .downcast_ref::<JavaError>()
                    .expect("a Java error")
                    .class_name
                    .clone();
                assert_eq!(pool.thread_counts_for_testing(), before);
                *outcome.lock() = Some((
                    error,
                    pool.thread_counts_for_testing(),
                    pool.lent_and_parked_for_testing(),
                ));
            });
        }
        let (error, _, lent_and_parked) = outcome.lock().clone().expect("ran");
        assert_eq!(error, "java.lang.OutOfMemoryError");
        assert_eq!(lent_and_parked, (0, 0));
        await_terminated(&*pool);
    }
}

/// Restart plan r9 N-28: a thread that holds a worker's slot as that worker pushes onto the
/// worker's deque (with one thread, its tasks run newest first after the worker's task) and
/// counts as a worker of the pool; with `hold`, its tasks are submissions, as before.
#[test]
fn a_thread_holding_a_slot_as_the_worker_pushes_onto_the_workers_deque() {
    for as_worker in [true, false] {
        let pool = new_named_pool("park-hold", 1);
        let log = new_log();
        let is_worker = Arc::new(AtomicBool::new(false));
        {
            let (log, is_worker) = (Arc::clone(&log), Arc::clone(&is_worker));
            run_on(&pool, move |pool| {
                let slot = WorkerSlot::current().expect("a worker's slot");
                let (pool2, log2, is_worker) =
                    (Arc::clone(&pool), Arc::clone(&log), Arc::clone(&is_worker));
                std::thread::spawn(move || {
                    let body = || {
                        is_worker.store(pool2.is_current_worker_pool(), Ordering::SeqCst);
                        pool2.execute(logging(&log2, "t1"));
                        pool2.execute(logging(&log2, "t2"));
                    };
                    if as_worker {
                        slot.hold_as_worker(body);
                    } else {
                        slot.hold(body);
                    }
                })
                .join()
                .expect("the holding thread");
                log.lock().push("task".to_string());
            });
        }
        wait_until("t1 and t2 ran", || log.lock().len() == 3);
        if as_worker {
            assert_eq!(*log.lock(), ["task", "t2", "t1"]);
            assert!(is_worker.load(Ordering::SeqCst));
        } else {
            assert_eq!(*log.lock(), ["task", "t1", "t2"]);
            assert!(!is_worker.load(Ordering::SeqCst));
        }
        await_terminated(&*pool);
    }
}

/// Restart plan r9 N-29 and erratum 10 E3 (`managed_block_parked_with`): a worker pushes `u`, its
/// own resume, then `x1` and `x2`, all before its park begins, and parks. At one thread the
/// worker in its place continues the parked deque from its newest end: `x2`, `x1`, then the
/// resume, which runs the frame on its slot; the frame's task ends and the taker goes on with
/// `u` and `a`, as Java's one worker pops its deque with the parent pushed at its place.
#[test]
fn a_resume_pushed_before_the_park_runs_after_the_tasks_pushed_above_it_at_one_thread() {
    let pool = new_named_pool("park-before", 1);
    let log = new_log();
    {
        let log = Arc::clone(&log);
        run_on(&pool, move |pool| {
            pool.execute(logging(&log, "a"));
            managed_block_parked_with(
                true,
                |ticket| {
                    pool.execute(logging(&log, "u"));
                    assert!(ticket.push_resume(), "the resume is pushed before the park");
                    pool.execute(logging(&log, "x1"));
                    pool.execute(logging(&log, "x2"));
                },
                |_, ()| (),
            );
            log.lock().push("frame".to_string());
        });
    }
    wait_until("a ran", || log.lock().iter().any(|l| l == "a"));
    assert_eq!(*log.lock(), ["x2", "x1", "frame", "u", "a"]);
    wait_until("the counts back", || {
        pool.lent_and_parked_for_testing() == (0, 0)
    });
    await_terminated(&*pool);
}

/// `managed_block_parked_with` at two threads: an idle worker steals the resume before the park
/// has begun; it waits for the park, then lends its slot, and the frame goes on on it. The
/// counts are as before afterwards.
#[test]
fn a_resume_taken_before_its_park_began_waits_for_the_park() {
    let pool = new_named_pool("park-before-thief", 2);
    let stolen = Arc::new(Flag::default());
    {
        let stolen = Arc::clone(&stolen);
        *pool.test_hooks().resume_before_park.lock() = Some(Box::new(move || stolen.set()));
    }
    let log = new_log();
    {
        let (log, stolen) = (Arc::clone(&log), Arc::clone(&stolen));
        run_on(&pool, move |_pool| {
            // The push starts the second worker, which finds the resume and steals it.
            managed_block_parked_with(
                true,
                |ticket| {
                    assert!(ticket.push_resume(), "the resume is pushed before the park");
                    assert!(
                        stolen.wait(Duration::from_secs(30)),
                        "a thief took the resume before the park began"
                    );
                },
                |_, ()| (),
            );
            log.lock().push(format!("frame on {}", thread_name()));
        });
    }
    assert_eq!(log.lock().len(), 1);
    wait_until("the counts back", || {
        pool.lent_and_parked_for_testing() == (0, 0) && {
            let (_, running, blocked) = pool.thread_counts_for_testing();
            running == 0 && blocked == 0
        }
    });
    await_terminated(&*pool);
}

/// `managed_block_parked_with`: a panic in `before` after the resume was pushed ends the ticket
/// and begins no park; the queued resume does nothing, and the pool's counts are as before.
#[test]
fn a_panic_before_the_park_ends_the_ticket() {
    let pool = new_named_pool("park-before-panic", 1);
    let log = new_log();
    {
        let (pool2, log) = (Arc::clone(&pool), Arc::clone(&log));
        pool.execute(Box::new(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                managed_block_parked_with(
                    true,
                    |ticket| {
                        assert!(ticket.push_resume(), "the resume is pushed");
                        panic!("a panic before the park");
                    },
                    |_, ()| (),
                )
            }));
            assert!(r.is_err());
            pool2.execute(logging(&log, "after"));
        }));
    }
    wait_until("after ran", || log.lock().len() == 1);
    wait_until("the counts back", || {
        pool.lent_and_parked_for_testing() == (0, 0) && {
            let (_, running, blocked) = pool.thread_counts_for_testing();
            running == 0 && blocked == 0
        }
    });
    await_terminated(&*pool);
}

// The tests below check `submit`, `invoke_all` and `InterruptibleTask` against the JDK lines
// they port (JDK 25.0.2 ForkJoinPool.java and ForkJoinTask.java); Bazel's tree has no test of
// these JDK methods, hence the `blaze_only_` names.

/// Waits until `f` holds, failing after thirty seconds.
fn eventually(f: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !f() {
        assert!(Instant::now() < deadline, "condition not reached");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// ForkJoinPool.java:3365-3378: every task is done when invokeAll returns, and the futures come
/// in the order of the callables.
#[test]
fn blaze_only_invoke_all_returns_the_tasks_in_order_all_done() {
    let pool = new_named_pool("invoke-all-test", 2);
    let tasks: Vec<Callable<usize>> = (0..8)
        .map(|i| -> Callable<usize> { Box::new(move || i * 10) })
        .collect();
    let futures = pool.invoke_all(tasks).expect("not interrupted");
    assert!(futures.iter().all(|f| f.is_done()));
    let values: Vec<usize> = futures
        .iter()
        .map(|f| f.get().expect("completed normally"))
        .collect();
    assert_eq!(values, (0..8).map(|i| i * 10).collect::<Vec<_>>());
    await_terminated(&*pool);
}

/// ForkJoinTask.java:1011-1021 and :537-567: get reports a thrown exception, and a cancellation,
/// as an ExecutionException (an InterruptibleTask wraps the CancellationException too); cancel
/// of a cancelled task answers true, of a completed one false (:1684-1689).
#[test]
fn blaze_only_get_reports_a_panic_and_a_cancellation() {
    let pool = new_named_pool("get-test", 1);
    let thrown = pool.submit::<()>(Box::new(|| {
        std::panic::panic_any(JavaError::new("boom"));
    }));
    match thrown.get() {
        Err(GetError::Execution(ExecutionException {
            cause: ExecutionCause::Thrown(t),
        })) => assert_eq!(t.lock().message(), "java.lang.Error: boom"),
        other => panic!("expected the thrown error, got {other:?}"),
    }
    assert!(!thrown.cancel(true));

    let release = Arc::new(Flag::default());
    let blocker = {
        let release = Arc::clone(&release);
        pool.submit(Box::new(move || {
            release.wait(Duration::from_secs(30));
        }))
    };
    let queued = pool.submit(Box::new(|| 7));
    assert!(queued.cancel(false));
    assert!(queued.cancel(false));
    assert!(queued.is_cancelled());
    match queued.get() {
        Err(GetError::Execution(ExecutionException {
            cause: ExecutionCause::Cancellation,
        })) => {}
        other => panic!("expected a cancellation, got {other:?}"),
    }
    release.set();
    assert_eq!(blocker.get().map_err(|e| format!("{e:?}")), Ok(()));
    await_terminated(&*pool);
}

/// ForkJoinPool.java:3375-3383 with ForkJoinTask.java:1122-1133 and :1672-1689: an interrupt of
/// the thread in invokeAll ends its join with InterruptedException, and every task is cancelled
/// with an interrupt of its runner: the running task sees the interrupt, the queued one never
/// runs.
#[test]
fn blaze_only_interrupted_invoke_all_cancels_pending_and_interrupts_running() {
    let pool = new_named_pool("invoke-all-interrupt-test", 1);
    let started = Arc::new(Flag::default());
    let running_was_interrupted = Arc::new(AtomicBool::new(false));
    let queued_ran = Arc::new(AtomicBool::new(false));
    let tasks: Vec<Callable<()>> = {
        let started = Arc::clone(&started);
        let running_was_interrupted = Arc::clone(&running_was_interrupted);
        let queued_ran = Arc::clone(&queued_ran);
        vec![
            Box::new(move || {
                started.set();
                let slept = super::interruptible_wait::sleep(Duration::from_secs(60));
                running_was_interrupted.store(slept.is_err(), Ordering::SeqCst);
            }),
            Box::new(move || queued_ran.store(true, Ordering::SeqCst)),
        ]
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let caller = {
        let pool = Arc::clone(&pool);
        std::thread::spawn(move || {
            tx.send(ThreadInterrupt::current()).unwrap();
            pool.invoke_all(tasks).map(|futures| futures.len())
        })
    };
    let caller_interrupt = rx.recv().unwrap();
    assert!(started.wait(Duration::from_secs(30)), "the first task runs");
    caller_interrupt.interrupt();
    assert_eq!(caller.join().unwrap(), Err(InterruptedException));
    eventually(|| running_was_interrupted.load(Ordering::SeqCst));
    await_terminated(&*pool);
    assert!(
        !queued_ran.load(Ordering::SeqCst),
        "the cancelled task never ran"
    );
}

/// ForkJoinPool.java:3208-3214: after shutdown, a submission from outside the pool is rejected
/// as `execute` rejects one.
#[test]
fn blaze_only_submit_after_shutdown_is_rejected() {
    let pool = new_named_pool("submit-shutdown-test", 1);
    pool.shutdown();
    let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        pool.submit(Box::new(|| ()));
    }))
    .expect_err("rejected");
    assert!(
        payload
            .downcast_ref::<RejectedExecutionException>()
            .is_some()
    );
    await_terminated(&*pool);
}

/// The guard of `submit`'s dead-at-pin branch: a worker of the pool that submits to it gets an
/// IllegalStateException, which its own task records as thrown.
#[test]
fn blaze_only_submit_from_a_worker_of_the_pool_is_refused() {
    let pool = new_named_pool("submit-worker-test", 1);
    let outer = {
        let pool2 = Arc::clone(&pool);
        pool.submit(Box::new(move || {
            let _ = pool2.submit(Box::new(|| ()));
        }))
    };
    match outer.get() {
        Err(GetError::Execution(ExecutionException {
            cause: ExecutionCause::Thrown(t),
        })) => assert_eq!(
            t.lock().message(),
            "IllegalStateException: ForkJoinPool.submit called from a worker of a pool"
        ),
        other => panic!("expected the guard's exception, got {other:?}"),
    }
    await_terminated(&*pool);
}

/// The same guard for a worker of another pool: Java's adapter choice tests only that the
/// thread is a worker thread (ForkJoinPool.java:3211), so a worker of any pool is refused, and
/// so is `invokeAll` from one.
#[test]
fn blaze_only_submit_and_invoke_all_from_a_worker_of_another_pool_are_refused() {
    let pool = new_named_pool("submit-other-worker-test", 1);
    let other = new_named_pool("submit-other-pool", 1);
    let outer = {
        let other2 = Arc::clone(&other);
        pool.submit(Box::new(move || {
            let submitted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = other2.submit(Box::new(|| ()));
            }));
            let invoked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = other2.invoke_all::<()>(vec![Box::new(|| ())]);
            }));
            (submitted.is_err(), invoked.is_err())
        }))
    };
    match outer.get() {
        Ok(refused) => assert_eq!(refused, (true, true)),
        other => panic!("expected both calls refused, got {other:?}"),
    }
    await_terminated(&*pool);
    await_terminated(&*other);
}

/// The guard of `get`'s dead-at-pin branch: a worker of a pool that waits on another pool's
/// task gets an IllegalStateException, which its own task records as thrown.
#[test]
fn blaze_only_get_from_a_worker_of_another_pool_is_refused() {
    let pool = new_named_pool("get-worker-test", 1);
    let other = new_named_pool("get-other-pool", 1);
    let inner = other.submit(Box::new(|| 7));
    let outer = {
        let inner = Arc::clone(&inner);
        pool.submit(Box::new(move || {
            let _ = inner.get();
        }))
    };
    match outer.get() {
        Err(GetError::Execution(ExecutionException {
            cause: ExecutionCause::Thrown(t),
        })) => assert_eq!(
            t.lock().message(),
            "IllegalStateException: ForkJoinTask.get called from a worker of a pool"
        ),
        other => panic!("expected the guard's exception, got {other:?}"),
    }
    assert_eq!(inner.get().expect("the inner task's value"), 7);
    await_terminated(&*pool);
    await_terminated(&*other);
}

// The tests below check `shutdown_now` against the JDK 25.0.1 lines it ports (ForkJoinPool.java
// and ForkJoinTask.java); Bazel's tree has no test of `shutdownNow` itself, hence the
// `blaze_only_` names.

/// ForkJoinPool.java:4075, :2746-2780: the running task's worker is interrupted, a queued
/// future is cancelled and a queued task given to `execute` never runs; the list is empty, and
/// the pool terminates.
#[test]
fn blaze_only_shutdown_now_cancels_queued_tasks_and_interrupts_the_running_one() {
    let pool = new_named_pool("shutdown-now-test", 1);
    let started = Arc::new(Flag::default());
    let running_was_interrupted = Arc::new(AtomicBool::new(false));
    let running = {
        let started = Arc::clone(&started);
        let running_was_interrupted = Arc::clone(&running_was_interrupted);
        pool.submit(Box::new(move || {
            started.set();
            let slept = super::interruptible_wait::sleep(Duration::from_secs(60));
            running_was_interrupted.store(slept.is_err(), Ordering::SeqCst);
        }))
    };
    assert!(started.wait(Duration::from_secs(30)), "the first task runs");
    let queued = pool.submit(Box::new(|| 7));
    let executed_ran = Arc::new(AtomicBool::new(false));
    {
        let executed_ran = Arc::clone(&executed_ran);
        pool.execute(Box::new(move || executed_ran.store(true, Ordering::SeqCst)));
    }
    assert!(pool.shutdown_now().is_empty());
    assert!(pool.is_shutdown());
    match queued.get() {
        Err(GetError::Execution(ExecutionException {
            cause: ExecutionCause::Cancellation,
        })) => {}
        other => panic!("expected a cancellation, got {other:?}"),
    }
    assert_eq!(running.get().map_err(|e| format!("{e:?}")), Ok(()));
    assert!(running_was_interrupted.load(Ordering::SeqCst));
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted"),
        "the pool terminates"
    );
    assert!(
        !executed_ran.load(Ordering::SeqCst),
        "the queued task never ran"
    );
}

/// ForkJoinPool.java:2746-2758 with :3208-3214: after `shutdownNow`, a submission from outside
/// the pool is rejected; a pool with no worker terminates at once.
#[test]
fn blaze_only_execute_after_shutdown_now_is_rejected() {
    let pool = new_named_pool("shutdown-now-reject-test", 1);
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

/// ForkJoinPool.java:2848-2860: `interruptAll` skips the calling thread: a worker that stops its
/// own pool is not interrupted, the other worker is.
#[test]
fn blaze_only_shutdown_now_from_a_worker_interrupts_the_other_workers_only() {
    let pool = new_named_pool("shutdown-now-worker-test", 2);
    let other_started = Arc::new(Flag::default());
    let other_was_interrupted = Arc::new(AtomicBool::new(false));
    let caller_was_interrupted = Arc::new(AtomicBool::new(true));
    let caller_done = Arc::new(Flag::default());
    {
        let other_started = Arc::clone(&other_started);
        let other_was_interrupted = Arc::clone(&other_was_interrupted);
        pool.execute(Box::new(move || {
            other_started.set();
            let slept = super::interruptible_wait::sleep(Duration::from_secs(60));
            other_was_interrupted.store(slept.is_err(), Ordering::SeqCst);
        }));
    }
    {
        let pool2 = Arc::clone(&pool);
        let other_started = Arc::clone(&other_started);
        let caller_was_interrupted = Arc::clone(&caller_was_interrupted);
        let caller_done = Arc::clone(&caller_done);
        pool.execute(Box::new(move || {
            assert!(other_started.wait(Duration::from_secs(30)));
            pool2.shutdown_now();
            caller_was_interrupted.store(crate::thread_interrupt::interrupted(), Ordering::SeqCst);
            caller_done.set();
        }));
    }
    assert!(
        caller_done.wait(Duration::from_secs(30)),
        "the caller's task ends"
    );
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted"),
        "the pool terminates"
    );
    assert!(!caller_was_interrupted.load(Ordering::SeqCst));
    assert!(other_was_interrupted.load(Ordering::SeqCst));
}

/// ForkJoinPool.java:2748-2749: on a terminated pool `shutdownNow` has no effect.
#[test]
fn blaze_only_shutdown_now_after_termination_does_nothing() {
    let pool = new_named_pool("shutdown-now-terminated-test", 1);
    pool.execute(Box::new(|| ()));
    await_terminated(&*pool);
    assert!(pool.shutdown_now().is_empty());
    assert!(pool.is_terminated());
}

/// ForkJoinPool.java:2614-2625 and :1281-1302 with :1859 and :2776-2780: a worker of the pool
/// still pushes after the stop, and the task is taken out when the worker leaves; it never runs,
/// and the pool terminates.
#[test]
fn blaze_only_a_task_pushed_by_a_worker_after_shutdown_now_never_runs() {
    let pool = new_named_pool("shutdown-now-push-test", 1);
    let child_ran = Arc::new(AtomicBool::new(false));
    let parent_done = Arc::new(Flag::default());
    {
        let pool2 = Arc::clone(&pool);
        let child_ran = Arc::clone(&child_ran);
        let parent_done = Arc::clone(&parent_done);
        pool.execute(Box::new(move || {
            pool2.shutdown_now();
            pool2.execute(Box::new(move || child_ran.store(true, Ordering::SeqCst)));
            parent_done.set();
        }));
    }
    assert!(parent_done.wait(Duration::from_secs(30)), "the parent ends");
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted"),
        "the pool terminates"
    );
    assert!(!child_ran.load(Ordering::SeqCst), "the child never ran");
}

/// ForkJoinTask.java:1649-1656 with :1672-1689: an interruptible task run by a worker whose pool
/// is stopping is cancelled, with an interrupt of that worker as its runner, and not run. The
/// task is queued on another pool whose only worker is busy, and run by hand on the stopped
/// pool's worker, as a task taken before the stop.
#[test]
fn blaze_only_an_interruptible_task_on_a_stopping_pools_worker_is_cancelled_not_run() {
    let pool = new_named_pool("shutdown-now-exec-test", 1);
    let other = new_named_pool("shutdown-now-exec-other", 1);
    let release = Arc::new(Flag::default());
    let busy_started = Arc::new(Flag::default());
    {
        let release = Arc::clone(&release);
        let busy_started = Arc::clone(&busy_started);
        other.execute(Box::new(move || {
            busy_started.set();
            release.wait(Duration::from_secs(30));
        }));
    }
    assert!(busy_started.wait(Duration::from_secs(30)));
    let callable_ran = Arc::new(AtomicBool::new(false));
    let task = {
        let callable_ran = Arc::clone(&callable_ran);
        other.submit(Box::new(move || callable_ran.store(true, Ordering::SeqCst)))
    };
    let (tx, rx) = std::sync::mpsc::channel();
    {
        let pool2 = Arc::clone(&pool);
        let task = Arc::clone(&task);
        pool.execute(Box::new(move || {
            pool2.shutdown_now();
            task.run_for_testing();
            tx.send((crate::thread_interrupt::interrupted(), task.is_cancelled()))
                .unwrap();
        }));
    }
    let (interrupted, cancelled) = rx.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(interrupted, "the runner was interrupted");
    assert!(cancelled, "the task is cancelled");
    release.set();
    await_terminated(&*other);
    assert!(
        pool.await_termination(Some(Duration::from_secs(30)))
            .expect("not interrupted"),
        "the pool terminates"
    );
    assert!(
        !callable_ran.load(Ordering::SeqCst),
        "the callable never ran"
    );
}
