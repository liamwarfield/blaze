//! The engine on its executor (stage 0a): the invariants of the blocking engine's use of the
//! executor's pools, one test each (no Java test exercises them; they are the PORT notes at
//! `Run::wait_for`, `Run::eval_batch`, `Run::wake_if_stuck`, `Run::compute_in_pool` and
//! `fork_join_pool`'s `managed_block`).

use super::*;
use crate::stall_gate::StallGate;
use blaze_util::concurrent::abstract_queue_visitor::{AbstractQueueVisitor, ExceptionHandlingMode};
use blaze_util::concurrent::fork_join_pool::ForkJoinPool;
use blaze_util::concurrent::multi_executor_queue_visitor::MultiExecutorQueueVisitor;
use blaze_util::concurrent::named_fork_join_pool::new_named_pool;
use blaze_util::concurrent::quiescing_executor::QuiescingExecutor;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Top(u32);
impl Key for Top {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("WIRING_TEST_TOP");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Mid(u32);
impl Key for Mid {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("WIRING_TEST_MID");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Leaf(u32);
impl Key for Leaf {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("WIRING_TEST_LEAF");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Act(u32);
impl Key for Act {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("WIRING_TEST_ACT");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    const EXECUTION_PHASE: bool = true;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Stalled(u32);
impl Key for Stalled {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("WIRING_TEST_STALLED");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    const STALLABLE: bool = true;
}

/// Runs `f` on a thread and fails the test if it has not returned after `seconds`.
fn within<T: Send + 'static>(seconds: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_secs(seconds))
        .expect("the evaluation hung")
}

/// I1: with one pool slot and a thread cap of one, the batch's tasks cannot start while the
/// requester runs; the requester evaluates every key of the batch itself (last to first)
/// instead of waiting for a task that has not started, and the tasks, which start once it is
/// done, find their keys taken and evaluate nothing.
#[test]
fn a_requester_never_waits_for_a_task_that_has_not_started() {
    let runs: Arc<Mutex<Vec<(u32, std::thread::ThreadId)>>> = Arc::default();
    let top_thread: Arc<Mutex<Option<std::thread::ThreadId>>> = Arc::default();
    let (values, runs, top_thread) = within(60, {
        let runs = runs.clone();
        let top_thread = top_thread.clone();
        move || {
            let ev = EvaluatorBuilder::new()
                .typed_function::<Top, _>({
                    let top_thread = top_thread.clone();
                    move |_, env| {
                        *top_thread.lock() = Some(std::thread::current().id());
                        let leaves: Vec<Leaf> = (0..5).map(Leaf).collect();
                        let values = env.get_values_typed(&leaves)?;
                        if env.values_missing() {
                            return Ok(None);
                        }
                        Ok(Some(
                            values
                                .into_iter()
                                .map(|v| (*v.expect("a value")).clone())
                                .collect::<Vec<_>>()
                                .join(","),
                        ))
                    }
                })
                .typed_function::<Leaf, _>({
                    let runs = runs.clone();
                    move |k, _| {
                        runs.lock().push((k.0, std::thread::current().id()));
                        Ok(Some(format!("leaf{}", k.0)))
                    }
                })
                .build();
            let ctx = EvaluationContext {
                keep_going: true,
                parallelism: 1,
                max_threads: 1,
                ..EvaluationContext::default()
            };
            let r = ev.evaluate(&[SkyKey::new(Top(0))], &ctx).unwrap();
            let value = r.get(&Top(0)).map(|v| (*v).clone());
            (value, runs.lock().clone(), *top_thread.lock())
        }
    });
    assert_eq!(values.as_deref(), Some("leaf0,leaf1,leaf2,leaf3,leaf4"));
    let mut computed: Vec<u32> = runs.iter().map(|(k, _)| *k).collect();
    // Last to first: the requesting worker pops its own queue last-in-first-out
    // (NamedForkJoinPool.java:35-39 `asyncMode= false`; JDK 25.0.1 src.zip:
    // ForkJoinPool.java:2920-2925), as the oracle analyzes //top:leaf5 before //top:leaf1 at
    // --loading_phase_threads=1 (scripts/skyframe/fork-order-probe, fork-order-analysis).
    assert_eq!(computed, [4, 3, 2, 1, 0]);
    computed.sort();
    assert_eq!(computed, [0, 1, 2, 3, 4], "each key evaluated once");
    let top_thread = top_thread.expect("Top ran");
    assert!(
        runs.iter().all(|(_, thread)| *thread == top_thread),
        "a leaf ran on another thread: {runs:?}"
    );
}

/// The bound: the evaluation's pool runs at most `parallelism` tasks at once, has at most
/// `parallelism` plus its blocked threads as workers, and the evaluator's live threads stay at
/// most the cap, while threads block (the roots wait for a shared key whose batch is spread).
#[test]
fn live_threads_stay_within_the_pool_and_the_cap_while_threads_block() {
    const PARALLELISM: usize = 2;
    const CAP: usize = 3;
    let pool = new_named_pool("wiring-bound", PARALLELISM);
    let executor: Arc<dyn QuiescingExecutor> =
        Arc::new(AbstractQueueVisitor::create_with_executor_service(
            pool.clone(),
            ExceptionHandlingMode::KeepGoing,
            Arc::new(ParallelEvaluatorErrorClassifier::instance()),
        ));
    let violations: Arc<Mutex<Vec<String>>> = Arc::default();
    let sample = {
        let pool: Arc<ForkJoinPool> = pool.clone();
        let violations = violations.clone();
        move |at: &str| {
            let (live, running, blocked) = pool.thread_counts_for_testing();
            if running > PARALLELISM || live > PARALLELISM + blocked {
                violations.lock().push(format!(
                    "{at}: live {live}, running {running}, blocked {blocked}"
                ));
            }
        }
    };
    let (ok, peak, live_after) = within(60, {
        let sample = sample.clone();
        move || {
            let ev = EvaluatorBuilder::new()
                .typed_function::<Top, _>({
                    let sample = sample.clone();
                    move |_, env| {
                        sample("top");
                        let Some(v) = env.get_value(Mid(0))? else {
                            return Ok(None);
                        };
                        Ok(Some((*v).clone()))
                    }
                })
                .typed_function::<Mid, _>({
                    let sample = sample.clone();
                    move |_, env| {
                        // Long enough for the other root to wait for this key.
                        std::thread::sleep(Duration::from_millis(200));
                        sample("mid");
                        let leaves: Vec<Leaf> = (0..8).map(Leaf).collect();
                        env.get_values_typed(&leaves)?;
                        if env.values_missing() {
                            return Ok(None);
                        }
                        Ok(Some("mid".to_owned()))
                    }
                })
                .typed_function::<Leaf, _>({
                    let sample = sample.clone();
                    move |_, _| {
                        sample("leaf");
                        std::thread::sleep(Duration::from_millis(20));
                        Ok(Some("leaf".to_owned()))
                    }
                })
                .build();
            let ctx = EvaluationContext {
                keep_going: true,
                parallelism: PARALLELISM,
                max_threads: CAP,
                executor: Some(executor),
                ..EvaluationContext::default()
            };
            let roots: Vec<SkyKey> = (0..6).map(|i| SkyKey::new(Top(i))).collect();
            let r = ev.evaluate(&roots, &ctx).unwrap();
            let ok = (0..6).all(|i| r.get(&Top(i)).map(|v| (*v).clone()).as_deref() == Some("mid"));
            (ok, ev.peak_threads(), ev.live_threads())
        }
    });
    assert!(ok, "every root has the value");
    assert!(violations.lock().is_empty(), "{:?}", violations.lock());
    assert!(peak <= CAP, "peak {peak}");
    assert_eq!(live_after, 0);
}

/// No starvation at a pool of one with a chain of waits, under a thread cap of one: `Top(0)`
/// waits at the closed stall gate for `Stalled(0)`; `Top(1)` waits for `Stalled(0)`, claimed by
/// `Top(0)`'s thread; only `Top(2)`, which no thread has taken, gives the go-ahead. Each wait
/// gives back the one slot, and the evaluation, with every thread parked and a root left, starts
/// a worker for it whatever the cap.
#[test]
fn a_chain_of_waits_does_not_starve_a_pool_of_one() {
    let values = within(60, || {
        let gate = StallGate::new();
        let ev = EvaluatorBuilder::new()
            .typed_function::<Top, _>({
                let gate = gate.clone();
                move |k, env| {
                    if k.0 == 2 {
                        gate.go_ahead();
                        return Ok(Some("go-ahead".to_owned()));
                    }
                    let Some(v) = env.get_value(Stalled(0))? else {
                        return Ok(None);
                    };
                    Ok(Some((*v).clone()))
                }
            })
            .typed_function::<Stalled, _>(|_, _| Ok(Some("stalled".to_owned())))
            .build();
        let ctx = EvaluationContext {
            keep_going: true,
            parallelism: 1,
            max_threads: 1,
            stall_gate: Some(gate),
            ..EvaluationContext::default()
        };
        let roots: Vec<SkyKey> = (0..3).map(|i| SkyKey::new(Top(i))).collect();
        let r = ev.evaluate(&roots, &ctx).unwrap();
        (0..3)
            .map(|i| r.get(&Top(i)).map(|v| (*v).clone()))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        values,
        [
            Some("stalled".to_owned()),
            Some("stalled".to_owned()),
            Some("go-ahead".to_owned())
        ]
    );
}

/// A rendezvous of `n` threads that waits without a block (no `managed_block`): it holds its
/// pool slot, as a Skyframe function that waits for a spawn or a helper thread does. Returns
/// whether all `n` arrived within the timeout.
struct Rendezvous {
    arrived: Mutex<usize>,
    all: parking_lot::Condvar,
    n: usize,
}

impl Rendezvous {
    fn new(n: usize) -> Arc<Rendezvous> {
        Arc::new(Rendezvous {
            arrived: Mutex::new(0),
            all: parking_lot::Condvar::new(),
            n,
        })
    }
    fn arrive_and_wait(&self, timeout: Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        let mut arrived = self.arrived.lock();
        *arrived += 1;
        self.all.notify_all();
        while *arrived < self.n {
            if self.all.wait_until(&mut arrived, deadline).timed_out() {
                break;
            }
        }
        *arrived >= self.n
    }
}

/// The pool runs a burst of tasks on up to `parallelism` threads although the running tasks wait
/// without a block: `parallelism` keys of one batch, each of which waits until all of them have
/// started. Java's RewindingTestsHelper.runActionTemplateExpansionRewound_siblingActionsReExecute-
/// Concurrently needs `--jobs` sibling actions at once on the evaluator's pool of `--jobs`
/// threads. The requester computes one key of its batch itself.
#[test]
fn a_batch_of_tasks_that_wait_without_a_block_runs_on_parallelism_threads() {
    const N: u32 = 8;
    let met = within(120, || {
        let rendezvous = Rendezvous::new(N as usize);
        let ev = EvaluatorBuilder::new()
            .typed_function::<Top, _>(|_, env| {
                let leaves: Vec<Leaf> = (0..N).map(Leaf).collect();
                let values = env.get_values_typed(&leaves)?;
                if env.values_missing() {
                    return Ok(None);
                }
                Ok(Some(
                    values
                        .into_iter()
                        .map(|v| (*v.expect("a value")).clone())
                        .collect::<Vec<_>>()
                        .join(","),
                ))
            })
            .typed_function::<Leaf, _>(move |_, _| {
                let met = rendezvous.arrive_and_wait(Duration::from_secs(30));
                Ok(Some(if met { "met" } else { "alone" }.to_owned()))
            })
            .build();
        let ctx = EvaluationContext {
            keep_going: true,
            parallelism: N as usize,
            ..EvaluationContext::default()
        };
        let r = ev.evaluate(&[SkyKey::new(Top(0))], &ctx).unwrap();
        r.get(&Top(0)).map(|v| (*v).clone())
    });
    assert_eq!(
        met.as_deref(),
        Some(vec!["met"; N as usize].join(",").as_str()),
        "every key ran while the others waited"
    );
}

/// Evaluations started at once, each on its own cold pool (the default executor of an
/// evaluation without one, sized by its parallelism), all finish: eight evaluators (as eight
/// tests at once) evaluate a wide graph at parallelism 200 (`DEFAULT_THREAD_COUNT`), five times.
#[test]
fn evaluations_started_at_once_on_cold_pools_all_finish() {
    within(300, || {
        for round in 0..5 {
            let threads: Vec<_> = (0..8)
                .map(|_| {
                    std::thread::spawn(|| {
                        let ev = fan_evaluator();
                        let r = ev
                            .evaluate(&[SkyKey::new(Fan(4, 0))], &ctx(true, 200))
                            .unwrap();
                        assert_eq!(*r.get(&Fan(4, 0)).unwrap(), 6u64.pow(4));
                        assert_eq!(ev.live_threads(), 0, "every thread ended");
                    })
                })
                .collect();
            for t in threads {
                t.join()
                    .unwrap_or_else(|_| panic!("round {round}: an evaluation failed"));
            }
        }
    });
}

/// The bound of a merged build's actions: Java runs each key on the pool
/// `NodeEntryVisitor.innerEnqueueEvaluation` chooses (NodeEntryVisitor.java:243-260), and
/// `QuiescingExecutorsImpl.getMergedAnalysisAndExecutionExecutor` gives the execution-phase keys
/// a pool of `--jobs` threads (QuiescingExecutorsImpl.java:148-165). Keys of the regular pool
/// (twice the execution pool's size) ask for execution-phase keys that block, one at a time and
/// in batches: no more than the execution pool's parallelism run at once, and each runs on a
/// thread of that pool.
#[test]
fn execution_phase_keys_run_at_most_the_execution_pools_parallelism_at_once() {
    const REGULAR: usize = 4;
    const JOBS: usize = 2;
    const ROOTS: u32 = 8;
    let executor: Arc<dyn QuiescingExecutor> = Arc::new(
        MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
            new_named_pool("wiring-regular", REGULAR),
            new_named_pool("wiring-cpu-heavy", 1),
            Some(new_named_pool("wiring-execution", JOBS)),
            ExceptionHandlingMode::FailFast,
            Arc::new(ParallelEvaluatorErrorClassifier::instance()),
        ),
    );
    let running = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let peak = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let act_threads: Arc<Mutex<Vec<String>>> = Arc::default();
    let (ok, peak, act_threads) = within(120, {
        let running = running.clone();
        let peak = peak.clone();
        let act_threads = act_threads.clone();
        move || {
            let ev = EvaluatorBuilder::new()
                .typed_function::<Top, _>(move |k, env| {
                    // One at a time, then a batch of two.
                    let Some(single) = env.get_value(Act(k.0))? else {
                        return Ok(None);
                    };
                    let batch = [Act(100 + 2 * k.0), Act(101 + 2 * k.0)];
                    let values = env.get_values_typed(&batch)?;
                    if env.values_missing() {
                        return Ok(None);
                    }
                    let mut all = vec![(*single).clone()];
                    all.extend(values.into_iter().map(|v| (*v.expect("a value")).clone()));
                    Ok(Some(all.join(",")))
                })
                .typed_function::<Act, _>({
                    let running = running.clone();
                    let peak = peak.clone();
                    let act_threads = act_threads.clone();
                    move |k, _| {
                        let now = running.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                        peak.fetch_max(now, std::sync::atomic::Ordering::SeqCst);
                        act_threads.lock().push(
                            std::thread::current()
                                .name()
                                .unwrap_or("<unnamed>")
                                .to_owned(),
                        );
                        // A spawn that holds its thread.
                        std::thread::sleep(Duration::from_millis(50));
                        running.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                        Ok(Some(format!("act{}", k.0)))
                    }
                })
                .build();
            let ctx = EvaluationContext {
                keep_going: true,
                parallelism: REGULAR,
                executor: Some(executor),
                ..EvaluationContext::default()
            };
            let roots: Vec<SkyKey> = (0..ROOTS).map(|i| SkyKey::new(Top(i))).collect();
            let r = ev.evaluate(&roots, &ctx).unwrap();
            let ok = (0..ROOTS).all(|i| {
                r.get(&Top(i)).map(|v| (*v).clone())
                    == Some(format!("act{},act{},act{}", i, 100 + 2 * i, 101 + 2 * i))
            });
            (
                ok,
                peak.load(std::sync::atomic::Ordering::SeqCst),
                act_threads.lock().clone(),
            )
        }
    });
    assert!(ok, "every root has the value");
    assert_eq!(act_threads.len(), 3 * ROOTS as usize, "each key ran once");
    assert!(
        act_threads
            .iter()
            .all(|name| name.starts_with("wiring-execution")),
        "an execution-phase key ran outside the execution pool: {act_threads:?}"
    );
    assert!(
        peak <= JOBS,
        "{peak} execution-phase keys ran at once, more than {JOBS}"
    );
}

/// Engine re-check of 57j, N2: at one execution thread the order of execution-phase keys is
/// Java's. Java sends every execution-phase key to the execution pool
/// (NodeEntryVisitor.java:243-259), so a key of the regular pool that asks for one does not
/// compute it: the pool's one worker does, and the batch that key asks for is forked onto that
/// worker's own queue, which it pops last in, first out (NamedForkJoinPool.java:35-39
/// `asyncMode= false`; JDK 25.0.1 src.zip: ForkJoinPool.java:2920-2925). So the four keys of the
/// batch run from the last to the first, all on the execution pool's thread.
#[test]
fn execution_phase_keys_below_a_regular_key_run_in_the_execution_pools_order() {
    let executor: Arc<dyn QuiescingExecutor> = Arc::new(
        MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
            new_named_pool("wiring-regular", 1),
            new_named_pool("wiring-cpu-heavy", 1),
            Some(new_named_pool("wiring-execution", 1)),
            ExceptionHandlingMode::FailFast,
            Arc::new(ParallelEvaluatorErrorClassifier::instance()),
        ),
    );
    let ran: Arc<Mutex<Vec<(u32, String)>>> = Arc::default();
    let (value, ran) = within(120, {
        let ran = ran.clone();
        move || {
            let ev = EvaluatorBuilder::new()
                .typed_function::<Top, _>(|k, env| {
                    // The completion key of BuildDriverFunction: one execution-phase key alone.
                    let Some(v) = env.get_value(Act(k.0))? else {
                        return Ok(None);
                    };
                    Ok(Some((*v).clone()))
                })
                .typed_function::<Act, _>({
                    let ran = ran.clone();
                    move |k, env| {
                        ran.lock().push((
                            k.0,
                            std::thread::current()
                                .name()
                                .unwrap_or("<unnamed>")
                                .to_owned(),
                        ));
                        if k.0 != 0 {
                            return Ok(Some(format!("act{}", k.0)));
                        }
                        let batch = [Act(1), Act(2), Act(3), Act(4)];
                        let values = env.get_values_typed(&batch)?;
                        if env.values_missing() {
                            return Ok(None);
                        }
                        Ok(Some(
                            values
                                .into_iter()
                                .map(|v| (*v.expect("a value")).clone())
                                .collect::<Vec<_>>()
                                .join(","),
                        ))
                    }
                })
                .build();
            let ctx = EvaluationContext {
                keep_going: true,
                parallelism: 1,
                executor: Some(executor),
                ..EvaluationContext::default()
            };
            let r = ev.evaluate(&[SkyKey::new(Top(0))], &ctx).unwrap();
            (r.get(&Top(0)).map(|v| (*v).clone()), ran.lock().clone())
        }
    });
    assert_eq!(value.as_deref(), Some("act1,act2,act3,act4"));
    assert!(
        ran.iter()
            .all(|(_, name)| name.starts_with("wiring-execution")),
        "an execution-phase key ran outside the execution pool: {ran:?}"
    );
    let order: Vec<u32> = ran.iter().map(|(k, _)| *k).collect();
    assert_eq!(order, vec![0, 4, 3, 2, 1], "{ran:?}");
}

/// Review N-11 of the plan's revision 5, for the hand-off of fix5: execution-phase keys that a
/// key of the regular pool asks for together run on the execution pool first to last at one
/// thread. Java enqueues each of them from the regular pool's thread (AbstractParallelEvaluator
/// .java:763 `enqueueChild`, in request order), which is not a worker of the execution pool: the
/// task goes to a submission queue (JDK 25.0.1 src.zip: ForkJoinPool.java:2614-2626
/// `poolSubmit`), from which the execution worker takes the oldest first (:1990-2011, `q.base`).
#[test]
fn execution_phase_keys_asked_for_together_by_a_regular_key_run_first_to_last() {
    let executor: Arc<dyn QuiescingExecutor> = Arc::new(
        MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
            new_named_pool("wiring-regular", 1),
            new_named_pool("wiring-cpu-heavy", 1),
            Some(new_named_pool("wiring-execution", 1)),
            ExceptionHandlingMode::FailFast,
            Arc::new(ParallelEvaluatorErrorClassifier::instance()),
        ),
    );
    let ran: Arc<Mutex<Vec<(u32, String)>>> = Arc::default();
    let (value, ran) = within(120, {
        let ran = ran.clone();
        move || {
            let ev = EvaluatorBuilder::new()
                .typed_function::<Top, _>(|_, env| {
                    let batch = [Act(1), Act(2), Act(3), Act(4)];
                    let values = env.get_values_typed(&batch)?;
                    if env.values_missing() {
                        return Ok(None);
                    }
                    Ok(Some(
                        values
                            .into_iter()
                            .map(|v| (*v.expect("a value")).clone())
                            .collect::<Vec<_>>()
                            .join(","),
                    ))
                })
                .typed_function::<Act, _>({
                    let ran = ran.clone();
                    move |k, _| {
                        ran.lock().push((
                            k.0,
                            std::thread::current()
                                .name()
                                .unwrap_or("<unnamed>")
                                .to_owned(),
                        ));
                        Ok(Some(format!("act{}", k.0)))
                    }
                })
                .build();
            let ctx = EvaluationContext {
                keep_going: true,
                parallelism: 1,
                executor: Some(executor),
                ..EvaluationContext::default()
            };
            let r = ev.evaluate(&[SkyKey::new(Top(0))], &ctx).unwrap();
            (r.get(&Top(0)).map(|v| (*v).clone()), ran.lock().clone())
        }
    });
    assert_eq!(value.as_deref(), Some("act1,act2,act3,act4"));
    assert!(
        ran.iter()
            .all(|(_, name)| name.starts_with("wiring-execution")),
        "an execution-phase key ran outside the execution pool: {ran:?}"
    );
    let order: Vec<u32> = ran.iter().map(|(k, _)| *k).collect();
    assert_eq!(order, vec![1, 2, 3, 4], "{ran:?}");
}

/// Review N-11 of the plan's revision 5, the other half: execution-phase keys whose functions ask
/// for a key of the regular pool keep the execution pool's order at one thread (Java's worker
/// pops its own queue last in, first out; NamedForkJoinPool.java:35-39 `asyncMode= false`; JDK
/// 25.0.1 src.zip: ForkJoinPool.java:2920-2925). The regular key is computed by its requester
/// (`Run::foreign_pool`): a hand-off would park the execution thread, and the worker the pool
/// starts in its place would take the oldest key of the batch first.
#[test]
fn execution_phase_keys_that_ask_for_regular_keys_keep_the_execution_pools_order() {
    let executor: Arc<dyn QuiescingExecutor> = Arc::new(
        MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
            new_named_pool("wiring-regular", 1),
            new_named_pool("wiring-cpu-heavy", 1),
            Some(new_named_pool("wiring-execution", 1)),
            ExceptionHandlingMode::FailFast,
            Arc::new(ParallelEvaluatorErrorClassifier::instance()),
        ),
    );
    let ran: Arc<Mutex<Vec<(u32, String)>>> = Arc::default();
    let (value, ran) = within(120, {
        let ran = ran.clone();
        move || {
            let ev = EvaluatorBuilder::new()
                .typed_function::<Top, _>(|k, env| {
                    let Some(v) = env.get_value(Act(k.0))? else {
                        return Ok(None);
                    };
                    Ok(Some((*v).clone()))
                })
                .typed_function::<Leaf, _>(|k, _| Ok(Some(format!("leaf{}", k.0))))
                .typed_function::<Act, _>({
                    let ran = ran.clone();
                    move |k, env| {
                        ran.lock().push((
                            k.0,
                            std::thread::current()
                                .name()
                                .unwrap_or("<unnamed>")
                                .to_owned(),
                        ));
                        if k.0 != 0 {
                            // The source file of an action's input.
                            let Some(leaf) = env.get_value(Leaf(k.0))? else {
                                return Ok(None);
                            };
                            return Ok(Some(format!("act{}:{}", k.0, leaf)));
                        }
                        let batch = [Act(1), Act(2), Act(3), Act(4)];
                        let values = env.get_values_typed(&batch)?;
                        if env.values_missing() {
                            return Ok(None);
                        }
                        Ok(Some(
                            values
                                .into_iter()
                                .map(|v| (*v.expect("a value")).clone())
                                .collect::<Vec<_>>()
                                .join(","),
                        ))
                    }
                })
                .build();
            let ctx = EvaluationContext {
                keep_going: true,
                parallelism: 1,
                executor: Some(executor),
                ..EvaluationContext::default()
            };
            let r = ev.evaluate(&[SkyKey::new(Top(0))], &ctx).unwrap();
            (r.get(&Top(0)).map(|v| (*v).clone()), ran.lock().clone())
        }
    });
    assert_eq!(
        value.as_deref(),
        Some("act1:leaf1,act2:leaf2,act3:leaf3,act4:leaf4")
    );
    assert!(
        ran.iter()
            .all(|(_, name)| name.starts_with("wiring-execution")),
        "an execution-phase key ran outside the execution pool: {ran:?}"
    );
    let order: Vec<u32> = ran.iter().map(|(k, _)| *k).collect();
    assert_eq!(order, vec![0, 4, 3, 2, 1], "{ran:?}");
}

/// Engine re-check 2 of 2026-12-13, N3: `Top` asks for `keys`, execution-phase keys whose pool
/// was shut down, so the visitor refuses their tasks. Returns whether the evaluation ended by
/// throwing the refusal, and how many times `Act`'s function ran.
///
/// Java: nobody evaluates the key of a refused task. The refusal is the visitor's error
/// (AbstractQueueVisitor.java:332-339 `executeWithExecutorService`, :382-396 `recordError`); from
/// then on a fail-fast visitor blocks new actions (:489-492) and a task started returns unrun
/// (:429-433); the parent, never signalled, is not run again; the evaluating thread's wait
/// throws the refusal (:586, `awaitQuiescence`). Blaze's requester is a blocked frame that must
/// neither wait for the dropped task nor compute its key itself.
fn evaluate_with_a_refused_execution_pool(keys: Vec<Act>) -> (Option<bool>, usize) {
    use blaze_util::concurrent::executor::{ExecutorService, RejectedExecutionException};
    let execution = new_named_pool("wiring-execution", 1);
    execution.shutdown();
    let executor: Arc<dyn QuiescingExecutor> = Arc::new(
        MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
            new_named_pool("wiring-regular", 1),
            new_named_pool("wiring-cpu-heavy", 1),
            Some(execution),
            ExceptionHandlingMode::FailFast,
            Arc::new(ParallelEvaluatorErrorClassifier::instance()),
        ),
    );
    let act_runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let refused = within(120, {
        let act_runs = act_runs.clone();
        move || {
            let ev = EvaluatorBuilder::new()
                .typed_function::<Top, _>(move |_, env| {
                    let values = if keys.len() == 1 {
                        vec![env.get_value(keys[0].clone())?]
                    } else {
                        env.get_values_typed(&keys)?
                    };
                    if env.values_missing() {
                        return Ok(None);
                    }
                    Ok(Some(
                        values
                            .into_iter()
                            .map(|v| (*v.expect("a value")).clone())
                            .collect::<Vec<_>>()
                            .join(","),
                    ))
                })
                .typed_function::<Act, _>(move |k, _| {
                    act_runs.fetch_add(1, Ordering::SeqCst);
                    Ok(Some(format!("act{}", k.0)))
                })
                .build();
            let ctx = EvaluationContext {
                keep_going: true,
                parallelism: 1,
                executor: Some(executor),
                ..EvaluationContext::default()
            };
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = ev.evaluate(&[SkyKey::new(Top(0))], &ctx);
            }))
            .err()
            .map(|payload| {
                payload
                    .downcast_ref::<RejectedExecutionException>()
                    .is_some()
            })
        }
    });
    (refused, act_runs.load(Ordering::SeqCst))
}

/// N3: a batch's tasks that the executor refuses do not leave their requester waiting, and
/// nobody evaluates their keys.
#[test]
fn a_batch_task_the_executor_refuses_does_not_leave_its_requester_waiting() {
    let (refused, act_runs) = evaluate_with_a_refused_execution_pool(vec![Act(1), Act(2)]);
    assert_eq!(
        refused,
        Some(true),
        "the evaluation must end with the executor's refusal"
    );
    assert_eq!(act_runs, 0, "a refused key was evaluated");
}

/// N3, the one-key hand-off (`Run::compute_in_pool`): before N3 its requester computed the
/// refused key itself.
#[test]
fn a_hand_off_the_executor_refuses_is_not_computed_by_its_requester() {
    let (refused, act_runs) = evaluate_with_a_refused_execution_pool(vec![Act(1)]);
    assert_eq!(
        refused,
        Some(true),
        "the evaluation must end with the executor's refusal"
    );
    assert_eq!(act_runs, 0, "a refused key was evaluated");
}

/// The parallelism regression of 57k (skymeld_parallelism_test at overlap 0): with the
/// evaluation's thread cap spent, the keys of a batch in the requester's own pool still run on
/// the pool's `parallelism` threads at once, as Java's pools run their `parallelism` threads
/// (QuiescingExecutorsImpl.java:148-163; the execution pool is a fixed pool of `--jobs` threads,
/// AbstractQueueVisitor.createExecutorService), not one after another on the requester. The cap
/// (one thread) is spent by the requester itself, the pool's first worker; each key waits up to
/// two seconds for all the batch's keys to run with it.
///
/// PORT: no Java counterpart (the thread cap and the requester's own run of its batch are the
/// blocking engine's; restart plan erratum 11).
#[test]
#[ignore = "stage 7 (the blocking engine's thread cap goes): with the thread cap spent, a requester's batch runs one key after another, not on the pool's parallelism threads"]
fn batch_slots_run_in_parallel_when_the_thread_cap_is_spent() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    const PARALLELISM: usize = 4;
    let running = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let arrived = Arc::new(AtomicUsize::new(0));
    let (value, peak) = within(60, {
        let (running, peak, arrived) = (running.clone(), peak.clone(), arrived.clone());
        move || {
            let ev = EvaluatorBuilder::new()
                .typed_function::<Top, _>(|_, env| {
                    let leaves: Vec<Leaf> = (0..PARALLELISM as u32).map(Leaf).collect();
                    env.get_values_typed(&leaves)?;
                    if env.values_missing() {
                        return Ok(None);
                    }
                    Ok(Some("top".to_owned()))
                })
                .typed_function::<Leaf, _>({
                    let peak = peak.clone();
                    move |k, _| {
                        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(now, Ordering::SeqCst);
                        arrived.fetch_add(1, Ordering::SeqCst);
                        let deadline = std::time::Instant::now() + Duration::from_secs(2);
                        while arrived.load(Ordering::SeqCst) < PARALLELISM
                            && std::time::Instant::now() < deadline
                        {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        running.fetch_sub(1, Ordering::SeqCst);
                        Ok(Some(format!("leaf{}", k.0)))
                    }
                })
                .build();
            let ctx = EvaluationContext {
                keep_going: true,
                parallelism: PARALLELISM,
                max_threads: 1,
                ..EvaluationContext::default()
            };
            let r = ev.evaluate(&[SkyKey::new(Top(0))], &ctx).unwrap();
            (
                r.get(&Top(0)).map(|v| (*v).clone()),
                peak.load(Ordering::SeqCst),
            )
        }
    });
    assert_eq!(value.as_deref(), Some("top"));
    assert_eq!(peak, PARALLELISM, "the batch's keys ran {peak} at once");
}

/// The same regression, on the path of skymeld_parallelism_test: a key of the regular pool asks
/// for a batch of execution-phase keys, which run on the execution pool (`Run::foreign_pool`).
/// With the thread cap spent, they still run on the execution pool's `parallelism` threads at
/// once (Java: a fixed pool of `--jobs` threads, QuiescingExecutorsImpl.java:161), not one after
/// another on the one worker a forced request starts.
///
/// PORT: no Java counterpart (the thread cap is the blocking engine's; restart plan erratum 11).
#[test]
#[ignore = "stage 7 (the blocking engine's thread cap goes): with the thread cap spent, a requester's batch runs one key after another, not on the pool's parallelism threads"]
fn execution_phase_keys_of_a_batch_run_in_parallel_when_the_thread_cap_is_spent() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    const PARALLELISM: usize = 4;
    let executor: Arc<dyn QuiescingExecutor> = Arc::new(
        MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
            new_named_pool("wiring-regular", PARALLELISM),
            new_named_pool("wiring-cpu-heavy", 1),
            Some(new_named_pool("wiring-execution", PARALLELISM)),
            ExceptionHandlingMode::FailFast,
            Arc::new(ParallelEvaluatorErrorClassifier::instance()),
        ),
    );
    let running = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let arrived = Arc::new(AtomicUsize::new(0));
    let (value, peak) = within(60, {
        let (running, peak, arrived) = (running.clone(), peak.clone(), arrived.clone());
        move || {
            let ev = EvaluatorBuilder::new()
                .typed_function::<Top, _>(|_, env| {
                    let acts: Vec<Act> = (0..PARALLELISM as u32).map(Act).collect();
                    env.get_values_typed(&acts)?;
                    if env.values_missing() {
                        return Ok(None);
                    }
                    Ok(Some("top".to_owned()))
                })
                .typed_function::<Act, _>({
                    let peak = peak.clone();
                    move |k, _| {
                        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(now, Ordering::SeqCst);
                        arrived.fetch_add(1, Ordering::SeqCst);
                        let deadline = std::time::Instant::now() + Duration::from_secs(2);
                        while arrived.load(Ordering::SeqCst) < PARALLELISM
                            && std::time::Instant::now() < deadline
                        {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        running.fetch_sub(1, Ordering::SeqCst);
                        Ok(Some(format!("act{}", k.0)))
                    }
                })
                .build();
            let ctx = EvaluationContext {
                keep_going: true,
                parallelism: PARALLELISM,
                max_threads: 1,
                executor: Some(executor),
                ..EvaluationContext::default()
            };
            let r = ev.evaluate(&[SkyKey::new(Top(0))], &ctx).unwrap();
            (
                r.get(&Top(0)).map(|v| (*v).clone()),
                peak.load(Ordering::SeqCst),
            )
        }
    });
    assert_eq!(value.as_deref(), Some("top"));
    assert_eq!(
        peak, PARALLELISM,
        "the execution-phase keys ran {peak} at once"
    );
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Comp(u32);
impl Key for Comp {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("WIRING_TEST_COMP");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    const EXECUTION_PHASE: bool = true;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Shared(u32);
impl Key for Shared {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("WIRING_TEST_SHARED");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    const EXECUTION_PHASE: bool = true;
}

/// The regression as the merged build meets it (30 top-level targets reading one shared output
/// at `--jobs=8`): each root of the regular pool hands an execution-phase key to the execution
/// pool (`Run::foreign_pool`); those keys all wait for one shared key, whose batch of
/// execution-phase keys is queued on the deque of the thread that computes it, behind the roots'
/// hand-offs, which were submitted first. With the thread cap spent by the roots and the
/// waiters, the batch still runs on the execution pool's `parallelism` threads at once (Java: a
/// fixed pool of `--jobs` threads, QuiescingExecutorsImpl.java:161, none of which blocks). Here
/// the hand-offs hold the pool's threads while they wait for the shared key; in Java they hold
/// none, because they restart (the product's completion keys become restartable in stage 5).
///
/// PORT: no Java counterpart (the thread cap and the hand-off are the blocking engine's; restart
/// plan erratum 11).
#[test]
#[ignore = "stage 5 (completion keys restartable): the handed-off keys hold the execution pool's threads while they wait"]
fn a_shared_keys_batch_runs_in_parallel_behind_handed_off_keys_that_wait_for_it() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    const PARALLELISM: usize = 4;
    const ROOTS: usize = 4;
    let executor: Arc<dyn QuiescingExecutor> = Arc::new(
        MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
            new_named_pool("wiring-regular", ROOTS),
            new_named_pool("wiring-cpu-heavy", 1),
            Some(new_named_pool("wiring-execution", PARALLELISM)),
            ExceptionHandlingMode::FailFast,
            Arc::new(ParallelEvaluatorErrorClassifier::instance()),
        ),
    );
    let roots_started = Arc::new(AtomicUsize::new(0));
    let running = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let arrived = Arc::new(AtomicUsize::new(0));
    let (values, peak) = within(60, {
        let roots_started = roots_started.clone();
        let (running, peak, arrived) = (running.clone(), peak.clone(), arrived.clone());
        move || {
            let ev = EvaluatorBuilder::new()
                .typed_function::<Top, _>({
                    let roots_started = roots_started.clone();
                    move |k, env| {
                        roots_started.fetch_add(1, Ordering::SeqCst);
                        let Some(v) = env.get_value(Comp(k.0))? else {
                            return Ok(None);
                        };
                        Ok(Some(format!("top{}:{v}", k.0)))
                    }
                })
                .typed_function::<Comp, _>(|_, env| {
                    let Some(v) = env.get_value(Shared(0))? else {
                        return Ok(None);
                    };
                    Ok(Some(v.to_string()))
                })
                .typed_function::<Shared, _>(move |_, env| {
                    // The roots' hand-offs are queued before the batch.
                    let deadline = std::time::Instant::now() + Duration::from_secs(2);
                    while roots_started.load(Ordering::SeqCst) < ROOTS
                        && std::time::Instant::now() < deadline
                    {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    std::thread::sleep(Duration::from_millis(100));
                    let acts: Vec<Act> = (0..PARALLELISM as u32).map(Act).collect();
                    env.get_values_typed(&acts)?;
                    if env.values_missing() {
                        return Ok(None);
                    }
                    Ok(Some("shared".to_owned()))
                })
                .typed_function::<Act, _>({
                    let peak = peak.clone();
                    move |k, _| {
                        let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                        peak.fetch_max(now, Ordering::SeqCst);
                        arrived.fetch_add(1, Ordering::SeqCst);
                        let deadline = std::time::Instant::now() + Duration::from_secs(2);
                        while arrived.load(Ordering::SeqCst) < PARALLELISM
                            && std::time::Instant::now() < deadline
                        {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        running.fetch_sub(1, Ordering::SeqCst);
                        Ok(Some(format!("act{}", k.0)))
                    }
                })
                .build();
            let ctx = EvaluationContext {
                keep_going: true,
                parallelism: PARALLELISM,
                // The roots, one thread each, and the execution pool's first worker.
                max_threads: ROOTS + 1,
                executor: Some(executor),
                ..EvaluationContext::default()
            };
            let roots: Vec<SkyKey> = (0..ROOTS as u32).map(|i| SkyKey::new(Top(i))).collect();
            let r = ev.evaluate(&roots, &ctx).unwrap();
            (
                (0..ROOTS as u32)
                    .map(|i| r.get(&Top(i)).map(|v| (*v).clone()))
                    .collect::<Vec<_>>(),
                peak.load(Ordering::SeqCst),
            )
        }
    });
    for (i, v) in values.iter().enumerate() {
        assert_eq!(v.as_deref(), Some(format!("top{i}:shared").as_str()));
    }
    assert_eq!(
        peak, PARALLELISM,
        "the shared key's batch ran {peak} at once"
    );
}
