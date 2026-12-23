//! The restartable mode (restart plan, revision 9, stage 0b-1b): restartable chains, a
//! restartable node over blocking deps, and the roots of an evaluation with a restartable root
//! (N-19). The expected one-thread orders are Java's, derived by hand from
//! `AbstractParallelEvaluator.Evaluate.run` (the registration loop at :762-771 forks each child
//! that needs scheduling onto the worker's own queue), `ParallelEvaluatorContext
//! .signalParentsAndEnqueueIfReady` (:120-127, the parent is enqueued by its last signal),
//! `ParallelEvaluator.doMutatingEvaluation` (:141-163, the roots are submitted from outside the
//! pool, first in, first out) and the pool's order (`NamedForkJoinPool` with `asyncMode` false,
//! NamedForkJoinPool.java:34-40: a worker pops its own queue newest first, and takes a
//! submission only when its own queue is empty).

use super::*;
use parking_lot::Condvar;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct RNode(&'static str);
impl Key for RNode {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("RESTARTABLE_TEST_R");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct BNode(&'static str);
impl Key for BNode {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("RESTARTABLE_TEST_B");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

#[derive(Clone, Copy)]
enum Dep {
    R(&'static str),
    B(&'static str),
}

impl Dep {
    fn key(self) -> SkyKey {
        match self {
            Dep::R(n) => SkyKey::new(RNode(n)),
            Dep::B(n) => SkyKey::new(BNode(n)),
        }
    }
}

/// A test graph: each node's deps, requested as one batch or one at a time, and the nodes
/// whose function throws (after its requests).
#[derive(Default)]
struct Spec {
    deps: HashMap<&'static str, (bool, Vec<Dep>)>,
    throws: HashSet<&'static str>,
    /// Called at the start of each run of the node, before its requests.
    on_start: HashMap<&'static str, Arc<dyn Fn() + Send + Sync>>,
    /// Called after the node's requests, before it returns.
    after_requests: HashMap<&'static str, Arc<dyn Fn() + Send + Sync>>,
    /// The nodes whose batch is requested with `Environment::lookup_deferring`.
    deferring: HashSet<&'static str>,
    /// The nodes that request their deps one by one and return at the first missing one.
    sequential: HashSet<&'static str>,
}

impl Spec {
    fn one_by_one(mut self, node: &'static str, deps: Vec<Dep>) -> Self {
        self.deps.insert(node, (false, deps));
        self
    }
    fn batch(mut self, node: &'static str, deps: Vec<Dep>) -> Self {
        self.deps.insert(node, (true, deps));
        self
    }
    fn sequential(mut self, node: &'static str, deps: Vec<Dep>) -> Self {
        self.sequential.insert(node);
        self.one_by_one(node, deps)
    }
    fn deferring_batch(mut self, node: &'static str, deps: Vec<Dep>) -> Self {
        self.deferring.insert(node);
        self.batch(node, deps)
    }
    /// Logs `entry` when `node`'s requests have returned: a blocking frame's continuation.
    fn log_after_requests(mut self, node: &'static str, entry: &'static str, log: &Log) -> Self {
        let log = log.clone();
        self.after_requests
            .insert(node, Arc::new(move || log.lock().push(entry)));
        self
    }
}

type Log = Arc<Mutex<Vec<&'static str>>>;

/// The function of both key types: logs the run, requests the deps, then throws, returns
/// `None` if a dep is missing, or builds `name(dep values)`.
fn compute(
    name: &'static str,
    env: &mut Environment<'_>,
    spec: &Spec,
    log: &Log,
) -> Result<Option<String>, ComputeError> {
    log.lock().push(name);
    if let Some(f) = spec.on_start.get(name) {
        f();
    }
    let (batch, deps) = spec.deps.get(name).cloned().unwrap_or((false, vec![]));
    let keys: Vec<SkyKey> = deps.iter().map(|d| d.key()).collect();
    let values: Vec<Option<SkyValue>> = if batch {
        let r = if spec.deferring.contains(name) {
            env.lookup_deferring(&keys)?
        } else {
            env.get_values_and_exceptions(&keys)?
        };
        keys.iter().map(|k| r.get(k)).collect()
    } else {
        let mut values = vec![];
        for k in &keys {
            let value = env.get_value_dyn(k)?;
            let missing = value.is_none();
            values.push(value);
            if missing && spec.sequential.contains(name) {
                break;
            }
        }
        values
    };
    if let Some(f) = spec.after_requests.get(name) {
        f();
    }
    if spec.throws.contains(name) {
        return Err(SkyFunctionException::persistent(SomeErrorException(name.into())).into());
    }
    if env.values_missing() || values.iter().any(Option::is_none) {
        return Ok(None);
    }
    let parts: Vec<String> = values
        .into_iter()
        .map(|v| {
            v.expect("checked")
                .downcast_ref::<String>()
                .expect("a string")
                .clone()
        })
        .collect();
    Ok(Some(format!("{name}({})", parts.join(","))))
}

fn evaluator(spec: Spec, log: &Log) -> Evaluator {
    let spec = Arc::new(spec);
    EvaluatorBuilder::new()
        .typed_function::<RNode, _>({
            let spec = spec.clone();
            let log = log.clone();
            move |k, env| compute(k.0, env, &spec, &log)
        })
        .typed_function::<BNode, _>({
            let spec = spec.clone();
            let log = log.clone();
            move |k, env| compute(k.0, env, &spec, &log)
        })
        .restartable(RNode::FUNCTION)
        .build()
}

fn context(keep_going: bool, parallelism: usize) -> EvaluationContext {
    EvaluationContext {
        keep_going,
        parallelism,
        ..EvaluationContext::default()
    }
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

fn value_of(r: &EvaluationResult, key: &RNode) -> Option<String> {
    r.get(key).map(|v| (*v).clone())
}

fn blocking_value_of(r: &EvaluationResult, key: &BNode) -> Option<String> {
    r.get(key).map(|v| (*v).clone())
}

/// A chain of restartable nodes at one thread: each run reads its dep missing and returns,
/// the registration enqueues the dep, and each commit enqueues the parent again.
#[test]
fn restartable_chain_runs_each_parent_again_after_its_dep_at_one_thread() {
    let log: Log = Arc::default();
    let (value, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .one_by_one("a", vec![Dep::R("b")])
                .one_by_one("b", vec![Dep::R("c")]);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(RNode("a"))], &context(false, 1))
                .unwrap();
            (value_of(&r, &RNode("a")), log.lock().clone())
        }
    });
    assert_eq!(value.as_deref(), Some("a(b(c()))"));
    assert_eq!(log, vec!["a", "b", "c", "b", "a"]);
}

/// A restartable node's batch of restartable deps at one thread: the registration forks
/// `c1, c2, c3` in order, the worker pops them newest first, and the last signal (`c1`'s)
/// enqueues the parent.
#[test]
fn restartable_batch_children_run_newest_first_at_one_thread() {
    let log: Log = Arc::default();
    let (value, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default().batch("p", vec![Dep::R("c1"), Dep::R("c2"), Dep::R("c3")]);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(RNode("p"))], &context(false, 1))
                .unwrap();
            (value_of(&r, &RNode("p")), log.lock().clone())
        }
    });
    assert_eq!(value.as_deref(), Some("p(c1(),c2(),c3())"));
    assert_eq!(log, vec!["p", "c3", "c2", "c1", "p"]);
}

/// A restartable node over blocking deps (restart plan state 3): the registration enqueues
/// each blocking dep, whose task computes it as today (its own blocking dep inline), and the
/// last commit enqueues the restartable parent.
#[test]
fn restartable_node_over_blocking_deps_at_one_thread() {
    let log: Log = Arc::default();
    let (value, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .batch("p", vec![Dep::B("b1"), Dep::B("b2")])
                .one_by_one("b1", vec![Dep::B("b3")]);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(RNode("p"))], &context(false, 1))
                .unwrap();
            (value_of(&r, &RNode("p")), log.lock().clone())
        }
    });
    assert_eq!(value.as_deref(), Some("p(b1(b3()),b2())"));
    assert_eq!(log, vec!["p", "b2", "b1", "b3", "p"]);
}

/// A restartable node over a blocking dep another thread owns (restart plan state 2): its run
/// reads the dep missing; the registration answers ALREADY_EVALUATING, or DONE if the owner
/// committed first, and either way the node runs once more.
#[test]
fn restartable_node_over_a_blocking_dep_another_thread_owns() {
    let log: Log = Arc::default();
    let (value, log) = within(60, {
        let log = log.clone();
        move || {
            let gate: Arc<(Mutex<bool>, Condvar)> = Arc::default();
            let mut spec = Spec::default().one_by_one("p", vec![Dep::B("slow")]);
            spec.on_start.insert("slow", {
                let gate = gate.clone();
                Arc::new(move || {
                    let (open, cv) = &*gate;
                    let mut open = open.lock();
                    while !*open {
                        cv.wait(&mut open);
                    }
                })
            });
            // `p` has read `slow` (missing) before `slow` may commit.
            spec.after_requests.insert("p", {
                let gate = gate.clone();
                Arc::new(move || {
                    let (open, cv) = &*gate;
                    *open.lock() = true;
                    cv.notify_all();
                })
            });
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(
                    &[SkyKey::new(BNode("slow")), SkyKey::new(RNode("p"))],
                    &context(false, 2),
                )
                .unwrap();
            (value_of(&r, &RNode("p")), log.lock().clone())
        }
    });
    assert_eq!(value.as_deref(), Some("p(slow())"));
    assert_eq!(log.iter().filter(|n| **n == "p").count(), 2, "{log:?}");
    assert_eq!(log.iter().filter(|n| **n == "slow").count(), 1, "{log:?}");
}

/// N-19: restartable roots are submitted by the evaluating thread in root order; at one thread
/// each root and its subtree finish before the next root starts (the worker's own queue comes
/// before the submissions).
#[test]
fn restartable_roots_are_taken_in_root_order_at_one_thread() {
    let log: Log = Arc::default();
    let (values, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .one_by_one("r1", vec![Dep::R("c1")])
                .one_by_one("r2", vec![Dep::R("c2")])
                .one_by_one("r3", vec![Dep::R("c3")]);
            let ev = evaluator(spec, &log);
            let roots = [RNode("r1"), RNode("r2"), RNode("r3")];
            let keys: Vec<SkyKey> = roots.iter().cloned().map(SkyKey::new).collect();
            let r = ev.evaluate(&keys, &context(false, 1)).unwrap();
            let values: Vec<Option<String>> = roots.iter().map(|k| value_of(&r, k)).collect();
            (values, log.lock().clone())
        }
    });
    assert_eq!(
        values,
        vec![
            Some("r1(c1())".to_owned()),
            Some("r2(c2())".to_owned()),
            Some("r3(c3())".to_owned())
        ]
    );
    assert_eq!(
        log,
        vec!["r1", "c1", "r1", "r2", "c2", "r2", "r3", "c3", "r3"]
    );
}

/// N-19: blocking and restartable roots alternate; each root is one task, all submitted in root
/// order, so at one thread the roots run in that order.
#[test]
fn alternating_blocking_and_restartable_roots_run_in_root_order_at_one_thread() {
    let log: Log = Arc::default();
    let (values, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .one_by_one("x1", vec![Dep::B("y1")])
                .one_by_one("x2", vec![Dep::R("y2")])
                .one_by_one("x3", vec![Dep::B("y3")])
                .one_by_one("x4", vec![Dep::R("y4")]);
            let ev = evaluator(spec, &log);
            let keys = vec![
                SkyKey::new(BNode("x1")),
                SkyKey::new(RNode("x2")),
                SkyKey::new(BNode("x3")),
                SkyKey::new(RNode("x4")),
            ];
            let r = ev.evaluate(&keys, &context(false, 1)).unwrap();
            let values = vec![
                r.get(&BNode("x1")).map(|v| (*v).clone()),
                value_of(&r, &RNode("x2")),
                r.get(&BNode("x3")).map(|v| (*v).clone()),
                value_of(&r, &RNode("x4")),
            ];
            (values, log.lock().clone())
        }
    });
    assert_eq!(
        values,
        vec![
            Some("x1(y1())".to_owned()),
            Some("x2(y2())".to_owned()),
            Some("x3(y3())".to_owned()),
            Some("x4(y4())".to_owned())
        ]
    );
    assert_eq!(
        log,
        vec!["x1", "y1", "x2", "y2", "x2", "x3", "y3", "x4", "y4", "x4"]
    );
}

/// N-19: more restartable roots than threads, each over a restartable and a blocking dep:
/// every root is evaluated.
#[test]
fn more_restartable_roots_than_threads_are_all_evaluated() {
    let log: Log = Arc::default();
    const ROOTS: [&str; 6] = ["q0", "q1", "q2", "q3", "q4", "q5"];
    const RDEPS: [&str; 6] = ["s0", "s1", "s2", "s3", "s4", "s5"];
    const BDEPS: [&str; 6] = ["t0", "t1", "t2", "t3", "t4", "t5"];
    let values = within(60, {
        let log = log.clone();
        move || {
            let mut spec = Spec::default();
            for i in 0..ROOTS.len() {
                spec = spec.batch(ROOTS[i], vec![Dep::R(RDEPS[i]), Dep::B(BDEPS[i])]);
            }
            let ev = evaluator(spec, &log);
            let keys: Vec<SkyKey> = ROOTS.iter().map(|n| SkyKey::new(RNode(n))).collect();
            let r = ev.evaluate(&keys, &context(false, 2)).unwrap();
            ROOTS
                .iter()
                .map(|n| value_of(&r, &RNode(n)))
                .collect::<Vec<_>>()
        }
    });
    for i in 0..ROOTS.len() {
        assert_eq!(
            values[i],
            Some(format!("{}({}(),{}())", ROOTS[i], RDEPS[i], BDEPS[i]))
        );
    }
}

/// Without keep_going, a restartable dep throws: its error is committed and the evaluation
/// stops; the restartable parent, registered with it after its run, is the parent error
/// bubbling re-runs (it finds no better error), and the root's error is the dep's.
#[test]
fn restartable_dep_error_bubbles_to_restartable_root_without_keep_going() {
    let log: Log = Arc::default();
    let (exception, log) = within(60, {
        let log = log.clone();
        move || {
            let mut spec = Spec::default().one_by_one("p", vec![Dep::R("c")]);
            spec.throws.insert("c");
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(RNode("p"))], &context(false, 1))
                .unwrap();
            let error = r.get_error(&SkyKey::new(RNode("p"))).cloned();
            (
                error.and_then(|e| e.get_exception().map(|x| x.to_string())),
                log.lock().clone(),
            )
        }
    });
    assert_eq!(exception.as_deref(), Some("c"));
    assert_eq!(log, vec!["p", "c", "p"]);
}

/// With keep_going, a restartable function that throws while a dep is missing has its
/// exception ignored: its deps are registered, and it runs again once they are done, when its
/// exception is committed (AbstractParallelEvaluator.java:482-487).
#[test]
fn restartable_throw_with_values_missing_runs_again_with_keep_going() {
    let log: Log = Arc::default();
    let (exception, log) = within(60, {
        let log = log.clone();
        move || {
            let mut spec = Spec::default().one_by_one("p", vec![Dep::R("c")]);
            spec.throws.insert("p");
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(RNode("p"))], &context(true, 1))
                .unwrap();
            let error = r.get_error(&SkyKey::new(RNode("p"))).cloned();
            (
                error.and_then(|e| e.get_exception().map(|x| x.to_string())),
                log.lock().clone(),
            )
        }
    });
    assert_eq!(exception.as_deref(), Some("p"));
    assert_eq!(log, vec!["p", "c", "p"]);
}

/// A cycle of restartable nodes: the evaluation quiesces with the root undone, and the cycle
/// detector reports the cycle from the root (ParallelEvaluator.java:553-566).
#[test]
fn restartable_cycle_is_found_at_quiescence() {
    let log: Log = Arc::default();
    let error = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .one_by_one("a", vec![Dep::R("b")])
                .one_by_one("b", vec![Dep::R("a")]);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(RNode("a"))], &context(true, 1))
                .unwrap();
            r.get_error(&SkyKey::new(RNode("a"))).cloned()
        }
    });
    let error = error.expect("a is in error");
    let cycles = error.get_cycle_info();
    assert_eq!(cycles.len(), 1, "{error:?}");
    assert_eq!(cycles[0].get_path_to_cycle(), &[] as &[SkyKey]);
    assert_eq!(
        cycles[0].get_cycle(),
        &[SkyKey::new(RNode("a")), SkyKey::new(RNode("b"))]
    );
    assert_eq!(*log.lock(), vec!["a", "b"]);
}

// Stage 0b-1c: a blocking function waits for a restartable node (restart plan r9 section 6,
// states 1 and 8). The blocking frame parks where Java's function returns null; the commit that
// makes its node ready pushes its resume where Java enqueues the parent again, so at one thread
// the frame's continuation (logged as `name+`) comes where Java runs the parent again.

/// A blocking root over a chain of restartable nodes at one thread (state 1): the request
/// pushes `c` on the worker's own deque and parks; the worker in its place continues that deque,
/// and `c`'s commit pushes the root's resume. Java (every function restartable): p c s c p.
#[test]
fn blocking_frame_over_restartable_chain_resumes_where_java_reruns_it_at_one_thread() {
    let log: Log = Arc::default();
    let (value, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .one_by_one("p", vec![Dep::R("c")])
                .one_by_one("c", vec![Dep::R("s")])
                .log_after_requests("p", "p+", &log);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(BNode("p"))], &context(false, 1))
                .unwrap();
            (blocking_value_of(&r, &BNode("p")), log.lock().clone())
        }
    });
    assert_eq!(value.as_deref(), Some("p(c(s()))"));
    assert_eq!(log, vec!["p", "c", "s", "c", "p+"]);
}

/// Case (b) of the plan (state 1, revision 7): a restartable parent pushes `s1, s2, b`; the
/// blocking `b` asks for a restartable `c`. Java at one thread: p b c b s2 s1 p; the frame's
/// continuation comes before `s2` and `s1`, the tasks under it.
#[test]
fn case_b_blocking_continuation_runs_before_the_tasks_under_it_at_one_thread() {
    let log: Log = Arc::default();
    let (value, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .batch("p", vec![Dep::R("s1"), Dep::R("s2"), Dep::B("b")])
                .one_by_one("b", vec![Dep::R("c")])
                .log_after_requests("b", "b+", &log);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(RNode("p"))], &context(false, 1))
                .unwrap();
            (value_of(&r, &RNode("p")), log.lock().clone())
        }
    });
    assert_eq!(value.as_deref(), Some("p(s1(),s2(),b(c()))"));
    assert_eq!(log, vec!["p", "b", "c", "b+", "s2", "s1", "p"]);
}

/// A blocking batch over restartable keys at one thread (state 1, a blocking batch): the keys
/// are pushed in batch order and run newest first; the last commit (`c1`'s) resumes the frame.
/// Java: p c3 c2 c1 p.
#[test]
fn blocking_batch_over_restartable_keys_runs_newest_first_at_one_thread() {
    let log: Log = Arc::default();
    let (value, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .batch("p", vec![Dep::R("c1"), Dep::R("c2"), Dep::R("c3")])
                .log_after_requests("p", "p+", &log);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(BNode("p"))], &context(false, 1))
                .unwrap();
            (blocking_value_of(&r, &BNode("p")), log.lock().clone())
        }
    });
    assert_eq!(value.as_deref(), Some("p(c1(),c2(),c3())"));
    assert_eq!(log, vec!["p", "c3", "c2", "c1", "p+"]);
}

/// A blocking batch of one restartable and one blocking key at one thread: both are pushed in
/// batch order, the blocking one as its task, and the requester parks once. Java: p b1 r1 p.
#[test]
fn blocking_batch_of_restartable_and_blocking_keys_parks_once_at_one_thread() {
    let log: Log = Arc::default();
    let (value, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .batch("p", vec![Dep::R("r1"), Dep::B("b1")])
                .log_after_requests("p", "p+", &log);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(BNode("p"))], &context(false, 1))
                .unwrap();
            (blocking_value_of(&r, &BNode("p")), log.lock().clone())
        }
    });
    assert_eq!(value.as_deref(), Some("p(r1(),b1())"));
    assert_eq!(log, vec!["p", "b1", "r1", "p+"]);
}

/// A blocking function's deferring lookup of restartable deps (state 8): they are not deferred
/// but waited for as a state-1 batch, so the function sees their values in the same run.
#[test]
fn deferring_lookup_of_restartable_deps_waits_as_a_batch_at_one_thread() {
    let log: Log = Arc::default();
    let (value, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .deferring_batch("p", vec![Dep::R("c1"), Dep::R("c2")])
                .log_after_requests("p", "p+", &log);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(BNode("p"))], &context(false, 1))
                .unwrap();
            (blocking_value_of(&r, &BNode("p")), log.lock().clone())
        }
    });
    assert_eq!(value.as_deref(), Some("p(c1(),c2())"));
    assert_eq!(log, vec!["p", "c2", "c1", "p+"]);
}

/// A cycle through a blocking frame parked on a restartable node, b1 -> r -> b1: the
/// evaluation becomes quiescent with the park, and fails loudly (the plan's state 4 release is
/// not ported; the state 4 step turns this test over to Java's cycle error).
#[test]
fn cycle_through_a_parked_blocking_frame_fails_loudly_until_state_4() {
    let log: Log = Arc::default();
    let message = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .one_by_one("b1", vec![Dep::R("r")])
                .one_by_one("r", vec![Dep::B("b1")]);
            let ev = evaluator(spec, &log);
            let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                ev.evaluate(&[SkyKey::new(BNode("b1"))], &context(false, 1))
            }))
            .expect_err("the evaluation fails loudly");
            payload
                .downcast_ref::<String>()
                .cloned()
                .unwrap_or_default()
        }
    });
    assert!(
        message.contains("blaze: not ported yet: ParallelEvaluator.doMutatingEvaluation")
            && message.contains("the quiescence release"),
        "{message}"
    );
}

/// The reviewer's N-29 graph (restart plan r9 :1084-1086): `P` asks for `[u1, u2, A, R']`; `R'`
/// asks for `u2`, then `B`; the blocking `A` computes the blocking `B` inline; `B` asks for the
/// restartable `c`; `c` asks for `u1`. `B`'s commit enqueues `R'` behind `A`, its inline parent;
/// Java runs `B, R', A` at one thread. Until stage 0b-1d ports the inline parent's resume, the
/// commit fails loudly instead of returning into `A` first.
#[test]
fn inline_commit_enqueueing_a_restartable_parent_behind_its_inline_parent_fails_loudly_until_0b_1d()
{
    let log: Log = Arc::default();
    let message = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .batch(
                    "P",
                    vec![Dep::R("u1"), Dep::R("u2"), Dep::B("A"), Dep::R("R'")],
                )
                .sequential("R'", vec![Dep::R("u2"), Dep::B("B")])
                .one_by_one("A", vec![Dep::B("B")])
                .one_by_one("B", vec![Dep::R("c")])
                .one_by_one("c", vec![Dep::R("u1")]);
            let ev = evaluator(spec, &log);
            let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                ev.evaluate(&[SkyKey::new(RNode("P"))], &context(false, 1))
            }))
            .expect_err("the evaluation fails loudly");
            payload
                .downcast_ref::<String>()
                .cloned()
                .unwrap_or_default()
        }
    });
    assert!(
        message.contains("ParallelEvaluatorContext.signalParentsAndEnqueueIfReady")
            && message.contains("restart plan N-29"),
        "{message}"
    );
}
