//! Tests of the fork-join pool's blocking support ([`managed_block`], [`WorkerSlot`],
//! [`SpareThreadBudget`]).
//!
//! PORT: no Java counterpart (blocking engine, deleted in stage 7): Bazel never blocks a pool
//! thread, and these pieces exist for Blaze's blocking Skyframe engine. Each test names the
//! invariant of `fork_join_pool.rs` it checks.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};

use super::executor::{Executor, ExecutorService};
use super::fork_join_pool::{PoolMeasurements, SpareThreadBudget, WorkerSlot, managed_block};
use super::named_fork_join_pool::{new_named_pool, new_named_pool_with_stack_size};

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
/// ForkJoinTask.java:1650; the auditor's probe on the oracle's 25.0.2).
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
