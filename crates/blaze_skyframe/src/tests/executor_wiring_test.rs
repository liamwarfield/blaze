//! The engine on its executor (stage 0a): the invariants of the blocking engine's use of the
//! executor's pools, one test each (no Java test exercises them; they are the PORT notes at
//! `Run::wait_for`, `Run::eval_batch`, `Run::wake_if_stuck` and `fork_join_pool`'s
//! `managed_block`).

use super::*;
use crate::stall_gate::StallGate;
use blaze_util::concurrent::abstract_queue_visitor::{AbstractQueueVisitor, ExceptionHandlingMode};
use blaze_util::concurrent::fork_join_pool::ForkJoinPool;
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
