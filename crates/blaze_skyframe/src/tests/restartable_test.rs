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
//!
//! A blocking node's function runs once: where Java runs it again from the start after its
//! deps are done (a restart), the blocking frame goes on after its requests, which the tests
//! log as `name+` (`Spec::log_after_requests`). So a blocking node that Java's order names twice
//! appears once by name and once as `name+`; one that is logged only by name runs once in Java
//! too (all its deps were done) or its continuation is not logged (review A-9 of 2026-12-22).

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

/// A non-hermetic restartable key, which may be marked changed (`Evaluator::invalidate`). Its
/// value is change-pruned when it is equal to the last build's.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct NonHermeticRNode(&'static str);
impl Key for NonHermeticRNode {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("RESTARTABLE_TEST_NONHERMETIC_R");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Nonhermetic;
    fn values_equal(old: &String, new: &String) -> bool {
        old == new
    }
}

#[derive(Clone, Copy)]
enum Dep {
    R(&'static str),
    B(&'static str),
    /// A [`NonHermeticRNode`], computed by [`incremental_evaluator`]'s leaf function.
    N(&'static str),
}

impl Dep {
    fn key(self) -> SkyKey {
        match self {
            Dep::R(n) => SkyKey::new(RNode(n)),
            Dep::B(n) => SkyKey::new(BNode(n)),
            Dep::N(n) => SkyKey::new(NonHermeticRNode(n)),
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
    /// The nodes that panic when they start.
    panics: HashSet<&'static str>,
    /// The nodes that throw once none of their deps is missing.
    throws_when_complete: HashSet<&'static str>,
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
    if spec.panics.contains(name) {
        panic!("{name} panics");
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
    if spec.throws_when_complete.contains(name) {
        return Err(SkyFunctionException::persistent(SomeErrorException(name.into())).into());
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

/// The leaves of [`incremental_evaluator`]: each [`NonHermeticRNode`]'s value (its name if
/// none is set) or error, changed between builds.
#[derive(Default)]
struct Leaves {
    values: HashMap<&'static str, String>,
    persistent_errors: HashSet<&'static str>,
    transient_errors: HashSet<&'static str>,
}

/// [`evaluator`] with the restartable leaf function of [`NonHermeticRNode`]: it logs its run and
/// returns the leaf's current value, or throws its error.
fn incremental_evaluator(spec: Spec, log: &Log, leaves: &Arc<Mutex<Leaves>>) -> Evaluator {
    incremental_evaluator_with(spec, log, leaves, None)
}

/// [`incremental_evaluator`] with a progress receiver.
fn incremental_evaluator_with(
    spec: Spec,
    log: &Log,
    leaves: &Arc<Mutex<Leaves>>,
    receiver: Option<Arc<dyn EvaluationProgressReceiver>>,
) -> Evaluator {
    let spec = Arc::new(spec);
    let builder = EvaluatorBuilder::new();
    let builder = match receiver {
        Some(r) => builder.progress_receiver(r),
        None => builder,
    };
    builder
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
        .typed_function::<NonHermeticRNode, _>({
            let log = log.clone();
            let leaves = leaves.clone();
            move |k, _env| {
                log.lock().push(k.0);
                let leaves = leaves.lock();
                if leaves.transient_errors.contains(k.0) {
                    return Err(
                        SkyFunctionException::transient(SomeErrorException(k.0.into())).into(),
                    );
                }
                if leaves.persistent_errors.contains(k.0) {
                    return Err(
                        SkyFunctionException::persistent(SomeErrorException(k.0.into())).into(),
                    );
                }
                Ok(Some(
                    leaves
                        .values
                        .get(k.0)
                        .cloned()
                        .unwrap_or_else(|| k.0.to_string()),
                ))
            }
        })
        .restartable(RNode::FUNCTION)
        .restartable(NonHermeticRNode::FUNCTION)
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
/// evaluation becomes quiescent with the park, the cycle release ends the park, and the
/// detector reports the cycle from the root. Expected as Java's `simpleCycle`
/// (ParallelEvaluatorTest.java:1371-1382: a -> b -> a evaluated from a, without keep_going: one
/// CycleInfo, cycle [a, b], empty path), every function being restartable in Java.
#[test]
fn cycle_through_a_parked_blocking_frame_is_found_at_quiescence() {
    let error = within(60, || {
        let log: Log = Arc::default();
        let spec = Spec::default()
            .one_by_one("b1", vec![Dep::R("r")])
            .one_by_one("r", vec![Dep::B("b1")]);
        let ev = evaluator(spec, &log);
        let root = SkyKey::new(BNode("b1"));
        let r = ev.evaluate(&[root.clone()], &context(false, 1)).unwrap();
        r.get_error(&root).cloned()
    });
    let error = error.expect("b1 is in error");
    let cycles = error.get_cycle_info();
    assert_eq!(cycles.len(), 1, "{error:?}");
    assert_eq!(cycles[0].get_path_to_cycle(), &[] as &[SkyKey]);
    assert_eq!(
        cycles[0].get_cycle(),
        &[SkyKey::new(BNode("b1")), SkyKey::new(RNode("r"))]
    );
}

// Stage 0b-1d: an inline parent's continuation is a resume (N-29, erratum 10 E3), today's wait
// for a key another thread owns returns by a resume (N-31), and a fresh thread past the inline
// depth stands for the worker whose slot it holds (N-28).

/// The reviewer's N-29 graph (restart plan r9 :1084-1086): `P` asks for `[u1, u2, A, R']`; `R'`
/// asks for `u2`, then `B`; the blocking `A` computes the blocking `B` inline; `B` asks for the
/// restartable `c`; `c` asks for `u1`. `B`'s commit pushes `A` and then `R'`, registered after
/// it, and `R'` runs first. Java at one thread: P R' A B c u2 R' u1 c B R' A P.
#[test]
fn inline_parent_continuation_runs_after_a_restartable_parent_registered_later_at_one_thread() {
    let log: Log = Arc::default();
    let (value, log) = within(60, {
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
                .one_by_one("c", vec![Dep::R("u1")])
                .log_after_requests("A", "A+", &log)
                .log_after_requests("B", "B+", &log);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(RNode("P"))], &context(false, 1))
                .unwrap();
            (value_of(&r, &RNode("P")), log.lock().clone())
        }
    });
    assert_eq!(
        value.as_deref(),
        Some("P(u1(),u2(),A(B(c(u1()))),R'(u2(),B(c(u1()))))")
    );
    assert_eq!(
        log,
        vec![
            "P", "R'", "A", "B", "c", "u2", "R'", "u1", "c", "B+", "R'", "A+", "P"
        ]
    );
}

/// Erratum 10's E3 variant (r10 :95-99): the blocking `A` computes `B` inline, `B` waits for
/// the restartable `c`, and the blocking `Z` asks for `B` meanwhile. `B`'s commit pushes `A` and
/// then `Z` (ParallelEvaluatorContext.java:120-127), and `Z` runs first. Java at one thread:
/// P A B c Z u c B Z A P.
#[test]
fn inline_parent_continuation_runs_after_a_blocking_waiter_registered_later_at_one_thread() {
    let log: Log = Arc::default();
    let (value, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .batch("P", vec![Dep::R("u"), Dep::B("Z"), Dep::B("A")])
                .one_by_one("A", vec![Dep::B("B")])
                .one_by_one("B", vec![Dep::R("c")])
                .one_by_one("c", vec![Dep::R("u")])
                .one_by_one("Z", vec![Dep::B("B")])
                .log_after_requests("A", "A+", &log)
                .log_after_requests("B", "B+", &log)
                .log_after_requests("Z", "Z+", &log);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(RNode("P"))], &context(false, 1))
                .unwrap();
            (value_of(&r, &RNode("P")), log.lock().clone())
        }
    });
    assert_eq!(value.as_deref(), Some("P(u(),Z(B(c(u()))),A(B(c(u()))))"));
    assert_eq!(
        log,
        vec!["P", "A", "B", "c", "Z", "u", "c", "B+", "Z+", "A+", "P"]
    );
}

/// N-31 (r9 :1092-1093): the blocking `Z`, run by the continuer, asks for `B` while `B` waits
/// for `c`, with a task (`w`) under it. `B`'s commit pushes `Z`'s continuation, which runs
/// before `w`. Java at one thread: P B c Z t c B Z w P.
#[test]
fn waiter_for_a_parked_frame_continues_before_the_task_under_it_at_one_thread() {
    let log: Log = Arc::default();
    let (value, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .batch(
                    "P",
                    vec![Dep::R("w"), Dep::R("t"), Dep::B("Z"), Dep::B("B")],
                )
                .one_by_one("B", vec![Dep::R("c")])
                .one_by_one("c", vec![Dep::R("t")])
                .one_by_one("Z", vec![Dep::B("B")])
                .log_after_requests("B", "B+", &log)
                .log_after_requests("Z", "Z+", &log);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(RNode("P"))], &context(false, 1))
                .unwrap();
            (value_of(&r, &RNode("P")), log.lock().clone())
        }
    });
    assert_eq!(value.as_deref(), Some("P(w(),t(),Z(B(c(t()))),B(c(t())))"));
    assert_eq!(
        log,
        vec!["P", "B", "c", "Z", "t", "c", "B+", "Z+", "w", "P"]
    );
}

/// N-28 (r9 :1082-1083, erratum 10 E4): with `max_inline_depth` 2, the chain b1 .. b5 of
/// blocking nodes under the restartable root `P` runs on the worker and two fresh threads
/// (b3 and b5 start one each); b5 asks for the restartable `c`; b2, after b3 returns, asks for
/// the restartable `d`. The fresh threads stand for the worker whose slot they hold, so `c`
/// and `d` go on that worker's deque (or its taker's) and run before the second root `Q`, a
/// submission. Java at one thread: P b1 b2 b3 b4 b5 c b5 b4 b3 b2 d b2 b1 P Q.
#[test]
fn fresh_threads_past_the_inline_depth_push_on_the_worker_deque_at_one_thread() {
    let log: Log = Arc::default();
    let (values, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .batch("P", vec![Dep::B("b1")])
                .one_by_one("b1", vec![Dep::B("b2")])
                .one_by_one("b2", vec![Dep::B("b3"), Dep::R("d")])
                .one_by_one("b3", vec![Dep::B("b4")])
                .one_by_one("b4", vec![Dep::B("b5")])
                .one_by_one("b5", vec![Dep::R("c")])
                .log_after_requests("b1", "b1+", &log)
                .log_after_requests("b2", "b2+", &log)
                .log_after_requests("b3", "b3+", &log)
                .log_after_requests("b4", "b4+", &log)
                .log_after_requests("b5", "b5+", &log);
            let ev = evaluator(spec, &log);
            let ctx = EvaluationContext {
                max_inline_depth: 2,
                ..context(false, 1)
            };
            let r = ev
                .evaluate(&[SkyKey::new(RNode("P")), SkyKey::new(RNode("Q"))], &ctx)
                .unwrap();
            let fresh = ev.fresh_threads_started();
            (
                (value_of(&r, &RNode("P")), value_of(&r, &RNode("Q")), fresh),
                log.lock().clone(),
            )
        }
    });
    assert_eq!(
        values,
        (
            Some("P(b1(b2(b3(b4(b5(c()))),d())))".to_string()),
            Some("Q()".to_string()),
            2
        )
    );
    assert_eq!(
        log,
        vec![
            "P", "b1", "b2", "b3", "b4", "b5", "c", "b5+", "b4+", "b3+", "d", "b2+", "b1+", "P",
            "Q"
        ]
    );
}

/// Restart plan r9 :1088-1089 (N-30): `c`'s commit pushes `B`'s resume and then enqueues `X`,
/// registered after `B`; `X` runs first and fails without keep_going. Java at one thread:
/// P B c X u c X, then the evaluation ends: `B`'s re-run, pushed before the failure, returns
/// unrun (AbstractQueueVisitor.java:429-433), and no commit after the failure enqueues `P`.
/// Error bubbling then runs the root `P` once more (`bubbleErrorUp`, ParallelEvaluator.java:290,
/// calls the parent's function at :425): P B c X u c X P.
///
/// PORT: the blocking engine (deleted in stage 7) differs after the failure in one way: `B`'s
/// frame, woken by `c`'s outcome before `X` failed, takes its resume and goes on to its end
/// (`B+`), as every blocking frame woken after an abort does today; its commit enqueues nothing.
#[test]
fn a_resume_pushed_before_a_failure_without_keep_going_ends_the_evaluation_at_one_thread() {
    let log: Log = Arc::default();
    let (error_keys, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .batch("P", vec![Dep::R("u"), Dep::R("X"), Dep::B("B")])
                .one_by_one("B", vec![Dep::R("c")])
                .one_by_one("c", vec![Dep::R("u")])
                .one_by_one("X", vec![Dep::R("c")])
                .log_after_requests("B", "B+", &log);
            let spec = Spec {
                throws_when_complete: ["X"].into_iter().collect(),
                ..spec
            };
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(RNode("P"))], &context(false, 1))
                .unwrap();
            let error_keys: Vec<SkyKey> = r.error_map().iter().map(|(k, _)| k.clone()).collect();
            (error_keys, log.lock().clone())
        }
    });
    assert_eq!(error_keys, vec![SkyKey::new(RNode("P"))]);
    let without_continuation: Vec<&str> = log.iter().copied().filter(|l| *l != "B+").collect();
    assert_eq!(
        without_continuation,
        ["P", "B", "c", "X", "u", "c", "X", "P"],
        "{log:?}"
    );
    assert!(
        log.iter().position(|l| *l == "B+").is_none_or(|i| i > 6),
        "{log:?}"
    );
}

/// Erratum 10 E2 (r10 :67-73): at one thread a function panics in a dep that a resumed frame
/// computes inline (`B` resumed on the slot its taker lent, `d` computed inline under it). The
/// crash is reported as today, and the evaluation ends.
#[test]
fn a_panic_in_a_resumed_inline_frame_is_reported_as_a_crash_at_one_thread() {
    let message = panic_under_a_resumed_frame(32);
    assert!(message.contains("d panics"), "{message}");
}

/// Erratum 10 E2 (r10 :75): the same with the panicking frame on a fresh thread past
/// `max_inline_depth` (N-28), which stands for the worker whose slot it holds.
#[test]
fn a_panic_on_a_fresh_thread_under_a_resumed_frame_is_reported_as_a_crash_at_one_thread() {
    let message = panic_under_a_resumed_frame(1);
    assert!(message.contains("d panics"), "{message}");
}

/// `P` asks for the blocking `B`, which asks for the restartable `c` (a state-1 park) and then
/// for the blocking `d`, which panics; returns the crash's message.
fn panic_under_a_resumed_frame(max_inline_depth: usize) -> String {
    let log: Log = Arc::default();
    within(60, move || {
        let spec = Spec::default()
            .batch("P", vec![Dep::B("B")])
            .one_by_one("B", vec![Dep::R("c"), Dep::B("d")]);
        let spec = Spec {
            panics: ["d"].into_iter().collect(),
            ..spec
        };
        let ev = evaluator(spec, &log);
        let ctx = EvaluationContext {
            max_inline_depth,
            ..context(false, 1)
        };
        let payload = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ev.evaluate(&[SkyKey::new(RNode("P"))], &ctx)
        }))
        .expect_err("the crash is rethrown");
        payload
            .downcast_ref::<String>()
            .cloned()
            .unwrap_or_default()
    })
}

/// The reviewer's graph of review A-1 (2026-12-22): `P` asks for `[u, Z, A]`; the blocking `A`
/// computes the blocking `B` inline; `B` asks for the restartable `c`; `c` asks for `u`; the
/// blocking `Z` asks for `[r, B]` while `B` is parked. `B`'s commit pushes `A` and then `Z`, and
/// `Z` runs first. Java at one thread: P A B c Z r u c B Z A P.
#[test]
fn waiter_in_a_batch_for_a_parked_inline_frame_continues_before_the_inline_parent_at_one_thread() {
    let log: Log = Arc::default();
    let (value, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .batch("P", vec![Dep::R("u"), Dep::B("Z"), Dep::B("A")])
                .one_by_one("A", vec![Dep::B("B")])
                .one_by_one("B", vec![Dep::R("c")])
                .one_by_one("c", vec![Dep::R("u")])
                .batch("Z", vec![Dep::R("r"), Dep::B("B")])
                .log_after_requests("A", "A+", &log)
                .log_after_requests("B", "B+", &log)
                .log_after_requests("Z", "Z+", &log);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(RNode("P"))], &context(false, 1))
                .unwrap();
            (value_of(&r, &RNode("P")), log.lock().clone())
        }
    });
    assert_eq!(
        value.as_deref(),
        Some("P(u(),Z(r(),B(c(u()))),A(B(c(u()))))")
    );
    assert_eq!(
        log,
        vec![
            "P", "A", "B", "c", "Z", "r", "u", "c", "B+", "Z+", "A+", "P"
        ]
    );
}

/// Review A-2 (2026-12-22): the cycle B1 -> R -> B2 -> B1, where `B2` waits for `B1`, a frame
/// parked on the restartable `R`. The wait is a parked thread of the activity account, so the
/// evaluation becomes quiescent with both, the cycle release ends them, and the detector
/// reports the cycle from the root. Expected as Java's `longCycle` (ParallelEvaluatorTest.java
/// :1508-1523: top -> a -> b -> c -> top evaluated from top: one CycleInfo, the cycle from the
/// root in order, empty path); Java tests that shape with keep_going, and without it the
/// detector returns the first cycle of the same walk (SimpleCycleDetector.java:84-89, :276-285).
#[test]
fn cycle_through_a_wait_for_a_parked_frame_is_found_at_quiescence() {
    let error = within(60, || {
        let log: Log = Arc::default();
        let spec = Spec::default()
            .one_by_one("B1", vec![Dep::R("R")])
            .one_by_one("R", vec![Dep::B("B2")])
            .one_by_one("B2", vec![Dep::B("B1")]);
        let ev = evaluator(spec, &log);
        let root = SkyKey::new(BNode("B1"));
        let r = ev.evaluate(&[root.clone()], &context(false, 1)).unwrap();
        r.get_error(&root).cloned()
    });
    let error = error.expect("B1 is in error");
    let cycles = error.get_cycle_info();
    assert_eq!(cycles.len(), 1, "{error:?}");
    assert_eq!(cycles[0].get_path_to_cycle(), &[] as &[SkyKey]);
    assert_eq!(
        cycles[0].get_cycle(),
        &[
            SkyKey::new(BNode("B1")),
            SkyKey::new(RNode("R")),
            SkyKey::new(BNode("B2"))
        ]
    );
}

/// Review (b) (2026-12-22): a blocking function's deferring lookup of a restartable and a
/// blocking dep in one call. Java's function gets null for both and returns; the evaluator
/// enqueues `c` and then `b`, and `b` runs first: P b c P.
#[test]
fn deferring_lookup_of_restartable_and_blocking_deps_hands_both_out_in_order_at_one_thread() {
    let log: Log = Arc::default();
    let (value, log) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .deferring_batch("P", vec![Dep::R("c"), Dep::B("b")])
                .log_after_requests("P", "P+", &log);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(BNode("P"))], &context(false, 1))
                .unwrap();
            (blocking_value_of(&r, &BNode("P")), log.lock().clone())
        }
    });
    assert_eq!(value.as_deref(), Some("P(c(),b())"));
    assert_eq!(log, vec!["P", "b", "c", "P+"]);
}

// Stage 0b-2: the dirty life cycle of a restartable node (AbstractParallelEvaluator.java
// :233-412, `maybeHandleDirtyNode` and `handleKnownChildrenForDirtyNode`) and the split of its new
// deps by the deps of its last build (:725-771).

fn n_key(name: &'static str) -> SkyKey {
    SkyKey::new(NonHermeticRNode(name))
}

/// A dirty restartable node whose only dep is change-pruned: `P` enqueues `x` while it checks
/// its deps and returns; `x`'s signal enqueues `P`, which is verified clean and not run. Java at
/// one thread, second build: x.
#[test]
fn dirty_restartable_node_over_a_change_pruned_dep_is_verified_clean_at_one_thread() {
    let log: Log = Arc::default();
    let leaves: Arc<Mutex<Leaves>> = Arc::default();
    let (values, logs) = within(60, {
        let (log, leaves) = (log.clone(), leaves.clone());
        move || {
            let spec = Spec::default().one_by_one("P", vec![Dep::N("x")]);
            let ev = incremental_evaluator(spec, &log, &leaves);
            let root = [SkyKey::new(RNode("P"))];
            let first = ev.evaluate(&root, &context(false, 1)).unwrap();
            let first_log = std::mem::take(&mut *log.lock());
            ev.invalidate([n_key("x")]);
            let second = ev.evaluate(&root, &context(false, 1)).unwrap();
            (
                (
                    value_of(&first, &RNode("P")),
                    value_of(&second, &RNode("P")),
                ),
                (first_log, log.lock().clone()),
            )
        }
    });
    assert_eq!(values, (Some("P(x)".into()), Some("P(x)".into())));
    assert_eq!(logs.0, vec!["P", "x", "P"]);
    assert_eq!(logs.1, vec!["x"]);
}

/// The same with `x` changed: `x`'s signal makes `P` need rebuilding, and `P` runs once with
/// `x` done. Java at one thread, second build: x P.
#[test]
fn dirty_restartable_node_over_a_changed_dep_is_rebuilt_at_one_thread() {
    let log: Log = Arc::default();
    let leaves: Arc<Mutex<Leaves>> = Arc::default();
    let (value, second_log) = within(60, {
        let (log, leaves) = (log.clone(), leaves.clone());
        move || {
            let spec = Spec::default().one_by_one("P", vec![Dep::N("x")]);
            let ev = incremental_evaluator(spec, &log, &leaves);
            let root = [SkyKey::new(RNode("P"))];
            ev.evaluate(&root, &context(false, 1)).unwrap();
            log.lock().clear();
            leaves.lock().values.insert("x", "x2".into());
            ev.invalidate([n_key("x")]);
            let second = ev.evaluate(&root, &context(false, 1)).unwrap();
            (value_of(&second, &RNode("P")), log.lock().clone())
        }
    });
    assert_eq!(value.as_deref(), Some("P(x2)"));
    assert_eq!(second_log, vec!["x", "P"]);
}

/// Two old groups, [x] and [y], both marked changed, `x` with a new value: `P` checks [x] only;
/// `x`'s signal makes `P` need rebuilding before [y] is checked. `P`'s run reads `x` done and
/// `y` not done, and returns; `y` is a dep of the last build, so it is re-registered
/// (`handleKnownChildrenForDirtyNode`) and enqueued, and its signal runs `P` again. Java at one
/// thread: first build P y x P; second build x P y P.
#[test]
fn dirty_restartable_node_checks_its_second_group_only_after_the_first_at_one_thread() {
    let log: Log = Arc::default();
    let leaves: Arc<Mutex<Leaves>> = Arc::default();
    let (value, logs) = within(60, {
        let (log, leaves) = (log.clone(), leaves.clone());
        move || {
            let spec = Spec::default().one_by_one("P", vec![Dep::N("x"), Dep::N("y")]);
            let ev = incremental_evaluator(spec, &log, &leaves);
            let root = [SkyKey::new(RNode("P"))];
            ev.evaluate(&root, &context(false, 1)).unwrap();
            let first_log = std::mem::take(&mut *log.lock());
            leaves.lock().values.insert("x", "x2".into());
            ev.invalidate([n_key("x"), n_key("y")]);
            let second = ev.evaluate(&root, &context(false, 1)).unwrap();
            (
                value_of(&second, &RNode("P")),
                (first_log, log.lock().clone()),
            )
        }
    });
    assert_eq!(value.as_deref(), Some("P(x2,y)"));
    assert_eq!(logs.0, vec!["P", "y", "x", "P"]);
    assert_eq!(logs.1, vec!["x", "P", "y", "P"]);
}

/// A restartable node whose transient error made it depend on the error transience value is
/// rebuilt after `invalidate_transient_errors`, without checking that dep
/// (`invalidatedByErrorTransience`, AbstractParallelEvaluator.java:254-262).
#[test]
fn restartable_node_with_a_transient_error_is_rebuilt_after_the_transient_errors_are_invalidated() {
    let log: Log = Arc::default();
    let leaves: Arc<Mutex<Leaves>> = Arc::default();
    let (first_error, value, logs) = within(60, {
        let (log, leaves) = (log.clone(), leaves.clone());
        move || {
            leaves.lock().transient_errors.insert("e");
            let ev = incremental_evaluator(Spec::default(), &log, &leaves);
            let root = [n_key("e")];
            let first = ev.evaluate(&root, &context(true, 1)).unwrap();
            let first_error = first.has_error();
            let first_log = std::mem::take(&mut *log.lock());
            leaves.lock().transient_errors.clear();
            ev.invalidate_transient_errors();
            let second = ev.evaluate(&root, &context(true, 1)).unwrap();
            (
                first_error,
                second.get(&NonHermeticRNode("e")).map(|v| (*v).clone()),
                (first_log, log.lock().clone()),
            )
        }
    });
    assert!(first_error);
    assert_eq!(value.as_deref(), Some("e"));
    assert_eq!(logs.0, vec!["e"]);
    assert_eq!(logs.1, vec!["e"]);
}

/// Without keep_going, a dirty restartable node that finds a dep of its first old group done
/// with an error stops there (AbstractParallelEvaluator.java:264-298): the second group's `z`,
/// marked changed, is not evaluated, and error bubbling runs `P` once. Java at one thread:
/// first build (keep_going) P z y P; second build P.
#[test]
fn dirty_restartable_node_without_keep_going_stops_at_a_dep_done_in_error_at_one_thread() {
    let log: Log = Arc::default();
    let leaves: Arc<Mutex<Leaves>> = Arc::default();
    let (errors, logs) = within(60, {
        let (log, leaves) = (log.clone(), leaves.clone());
        move || {
            leaves.lock().persistent_errors.insert("y");
            let spec = Spec::default().one_by_one("P", vec![Dep::N("y"), Dep::N("z")]);
            let ev = incremental_evaluator(spec, &log, &leaves);
            let root = [SkyKey::new(RNode("P"))];
            let first = ev.evaluate(&root, &context(true, 1)).unwrap();
            let first_errors: Vec<SkyKey> =
                first.error_map().iter().map(|(k, _)| k.clone()).collect();
            let first_log = std::mem::take(&mut *log.lock());
            ev.invalidate([n_key("z")]);
            let second = ev.evaluate(&root, &context(false, 1)).unwrap();
            let second_errors: Vec<SkyKey> =
                second.error_map().iter().map(|(k, _)| k.clone()).collect();
            (
                (first_errors, second_errors),
                (first_log, log.lock().clone()),
            )
        }
    });
    assert_eq!(errors.0, vec![SkyKey::new(RNode("P"))]);
    assert_eq!(errors.1, vec![SkyKey::new(RNode("P"))]);
    assert_eq!(logs.0, vec!["P", "z", "y", "P"]);
    assert_eq!(logs.1, vec!["P"]);
}

/// Review A-5 (2026-12-22), ported in 0b-2: a restartable node marked changed runs with the
/// deps of its last build as old deps. Its second build asks for `c`, a dep of its last build
/// (re-registered with `checkIfDoneForDirtyReverseDep`), and then for the new `d` (registered
/// with `addReverseDepAndCheckIfDone` and enqueued); `d`'s signal runs it again.
#[test]
fn changed_restartable_node_splits_its_new_deps_by_the_deps_of_its_last_build() {
    let log: Log = Arc::default();
    let value = within(60, {
        let log = log.clone();
        move || {
            let spec = Arc::new(Spec::default());
            let second_build = Arc::new(AtomicBool::new(false));
            let ev = EvaluatorBuilder::new()
                .typed_function::<RNode, _>({
                    let spec = spec.clone();
                    let log = log.clone();
                    move |k, env| compute(k.0, env, &spec, &log)
                })
                .typed_function::<NonHermeticRNode, _>({
                    let second_build = second_build.clone();
                    move |_, env| {
                        let c = env.get_value(RNode("c"))?;
                        if !second_build.load(Ordering::SeqCst) {
                            return Ok(c.map(|c| format!("r({c})")));
                        }
                        let d = env.get_value(RNode("d"))?;
                        Ok(c.zip(d).map(|(c, d)| format!("r({c},{d})")))
                    }
                })
                .restartable(RNode::FUNCTION)
                .restartable(NonHermeticRNode::FUNCTION)
                .build();
            let key = NonHermeticRNode("r");
            let r = ev
                .evaluate(&[SkyKey::new(key.clone())], &context(false, 1))
                .unwrap();
            assert_eq!(r.get(&key).map(|v| (*v).clone()).as_deref(), Some("r(c())"));
            ev.invalidate([SkyKey::new(key.clone())]);
            second_build.store(true, Ordering::SeqCst);
            let r = ev
                .evaluate(&[SkyKey::new(key.clone())], &context(false, 1))
                .unwrap();
            r.get(&key).map(|v| (*v).clone())
        }
    });
    assert_eq!(value.as_deref(), Some("r(c(),d())"));
}

/// Logs the start and the end of the dirtiness check of the node named `P` (either key type).
struct CheckLog(Log);
impl EvaluationProgressReceiver for CheckLog {
    fn state_starting(&self, sky_key: &SkyKey, node_state: NodeState) {
        if node_state == NodeState::CheckDirty && is_p(sky_key) {
            self.0.lock().push("check(");
        }
    }
    fn state_ending(&self, sky_key: &SkyKey, node_state: NodeState) {
        if node_state == NodeState::CheckDirty && is_p(sky_key) {
            self.0.lock().push(")check");
        }
    }
}

fn is_p(key: &SkyKey) -> bool {
    *key == SkyKey::new(RNode("P")) || *key == SkyKey::new(BNode("P"))
}

/// The branch of `maybe_handle_dirty_node` for a restartable node is not taken by a blocking
/// one (root's condition for 0b-2): the blocking `P` evaluates its old dep `x` within its
/// dirtiness check (the blocking engine's form, until stage 7), while the restartable `P`'s check
/// enqueues `x` and ends before `x` runs, and a second check follows `x`'s signal (Java's form,
/// AbstractParallelEvaluator.java:337-363).
#[test]
fn dirty_check_of_a_blocking_node_keeps_the_blocking_form_and_a_restartable_one_returns() {
    let second_build_log = |p: Dep| {
        let log: Log = Arc::default();
        let leaves: Arc<Mutex<Leaves>> = Arc::default();
        within(60, move || {
            let (name, root) = match p {
                Dep::R(n) => (n, SkyKey::new(RNode(n))),
                Dep::B(n) => (n, SkyKey::new(BNode(n))),
                Dep::N(_) => unreachable!("P is an RNode or a BNode"),
            };
            let spec = Spec::default().one_by_one(name, vec![Dep::N("x")]);
            let receiver: Arc<dyn EvaluationProgressReceiver> = Arc::new(CheckLog(log.clone()));
            let ev = incremental_evaluator_with(spec, &log, &leaves, Some(receiver));
            ev.evaluate(std::slice::from_ref(&root), &context(false, 1))
                .unwrap();
            log.lock().clear();
            ev.invalidate([n_key("x")]);
            let r = ev
                .evaluate(std::slice::from_ref(&root), &context(false, 1))
                .unwrap();
            assert!(!r.has_error(), "{r:?}");
            log.lock().clone()
        })
    };
    assert_eq!(second_build_log(Dep::B("P")), vec!["check(", "x", ")check"]);
    assert_eq!(
        second_build_log(Dep::R("P")),
        vec!["check(", ")check", "x", "check(", ")check"]
    );
}

// Stage 0b-4: the cycle release (restart plan r9 section 6, state 4; erratum 13,
// docs/skyframe-restart-r13.md). At a quiescence with threads parked, the gate's waiters are
// released first; otherwise the waits of the parked threads end, the frames return with their
// nodes undone, and the cycle detector reports the cycle as at the end of any evaluation.

/// A Java cycle test's graph, evaluated from one root, and the one CycleInfo Java expects of
/// the root's error.
struct CycleCase {
    /// The Java test and its lines, where the graph and the expected CycleInfo come from.
    java: &'static str,
    /// Each node's deps, requested one by one, in order.
    deps: &'static [(&'static str, &'static [&'static str])],
    root: &'static str,
    path: &'static [&'static str],
    cycle: &'static [&'static str],
}

/// Cycles of length 1 to 4, each under a head or from the root.
const CYCLE_CASES: &[CycleCase] = &[
    CycleCase {
        // A cycle of length 1 under a head of two.
        java: "ParallelEvaluatorTest.selfEdgeWithHead, ParallelEvaluatorTest.java:1398-1410",
        deps: &[("top", &["mid"]), ("mid", &["a"]), ("a", &["a"])],
        root: "top",
        path: &["top", "mid"],
        cycle: &["a"],
    },
    CycleCase {
        // A cycle of length 2 under a head of two; the same with keep_going is
        // ParallelEvaluatorTest.cycleWithKeepGoing, ParallelEvaluatorTest.java:1419-1439.
        java: "ParallelEvaluatorTest.cycleWithHead, ParallelEvaluatorTest.java:1385-1396",
        deps: &[
            ("top", &["mid"]),
            ("mid", &["a"]),
            ("a", &["b"]),
            ("b", &["a"]),
        ],
        root: "top",
        path: &["top", "mid"],
        cycle: &["a", "b"],
    },
    CycleCase {
        // A cycle of length 3 through the root, with a second path to its last node.
        java: "ParallelEvaluatorTest.triangleBelowHeadCycle, ParallelEvaluatorTest.java:1490-1505",
        deps: &[
            ("top", &["a"]),
            ("a", &["b", "c"]),
            ("b", &["c"]),
            ("c", &["top"]),
        ],
        root: "top",
        path: &[],
        cycle: &["top", "a", "c"],
    },
    CycleCase {
        // A cycle of length 4 through the root.
        java: "ParallelEvaluatorTest.longCycle, ParallelEvaluatorTest.java:1508-1523",
        deps: &[
            ("top", &["a"]),
            ("a", &["b"]),
            ("b", &["c"]),
            ("c", &["top"]),
        ],
        root: "top",
        path: &[],
        cycle: &["top", "a", "b", "c"],
    },
];

/// The node `name` as a restartable or a blocking key, by the mix.
fn mixed_key(name: &'static str, restartable: &HashSet<&'static str>) -> Dep {
    if restartable.contains(name) {
        Dep::R(name)
    } else {
        Dep::B(name)
    }
}

/// Runs every case in every mix of restartable and blocking nodes (all blocking included: the
/// wait graph's answer) with `keep_going` at `threads`, and checks the root's error against
/// the one CycleInfo Java expects of the case. The expectation is the same in every mix (Java's
/// functions are all restartable). Without keep_going the detector returns the first cycle of
/// the walk that keep_going reports (SimpleCycleDetector.java:84-89, :276-285), so the Java tests run
/// with either value expect the same CycleInfo. Every mismatch is collected, then reported.
fn check_cycle_matrix(keep_going: bool, threads: usize) {
    let mismatches = within(240, move || {
        let mut mismatches: Vec<String> = vec![];
        for case in CYCLE_CASES {
            let names: Vec<&'static str> = case.deps.iter().map(|(n, _)| *n).collect();
            for mask in 0..(1u32 << names.len()) {
                let restartable: HashSet<&'static str> = names
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| mask & (1 << i) != 0)
                    .map(|(_, n)| *n)
                    .collect();
                let mut spec = Spec::default();
                for (node, deps) in case.deps {
                    spec = spec.one_by_one(
                        node,
                        deps.iter().map(|d| mixed_key(d, &restartable)).collect(),
                    );
                }
                let log: Log = Arc::default();
                let ev = evaluator(spec, &log);
                let root = mixed_key(case.root, &restartable).key();
                let r = ev
                    .evaluate(&[root.clone()], &context(keep_going, threads))
                    .unwrap();
                let expected_path: Vec<SkyKey> = case
                    .path
                    .iter()
                    .map(|n| mixed_key(n, &restartable).key())
                    .collect();
                let expected_cycle: Vec<SkyKey> = case
                    .cycle
                    .iter()
                    .map(|n| mixed_key(n, &restartable).key())
                    .collect();
                let ok = r.get_error(&root).is_some_and(|e| {
                    let cycles = e.get_cycle_info();
                    e.get_exception().is_none()
                        && cycles.len() == 1
                        && cycles[0].get_path_to_cycle() == expected_path.as_slice()
                        && cycles[0].get_cycle() == expected_cycle.as_slice()
                });
                if !ok {
                    let mut restartable: Vec<_> = restartable.into_iter().collect();
                    restartable.sort();
                    mismatches.push(format!(
                        "{} with restartable {restartable:?}: expected path {expected_path:?}, \
                         cycle {expected_cycle:?}; got {:?}",
                        case.java,
                        r.get_error(&root)
                    ));
                }
            }
        }
        mismatches
    });
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[test]
fn cycle_matrix_without_keep_going_at_one_thread() {
    check_cycle_matrix(false, 1);
}

#[test]
fn cycle_matrix_with_keep_going_at_one_thread() {
    check_cycle_matrix(true, 1);
}

#[test]
fn cycle_matrix_without_keep_going_at_four_threads() {
    check_cycle_matrix(false, 4);
}

#[test]
fn cycle_matrix_with_keep_going_at_four_threads() {
    check_cycle_matrix(true, 4);
}

/// A cycle of blocking frames only, a -> b -> a: the wait graph answers it at the request
/// (`Run::wait_for`), and no release is made. Expected as Java's `simpleCycle`
/// (ParallelEvaluatorTest.java:1371-1382).
#[test]
fn blocking_only_cycle_gets_the_wait_graphs_answer_without_a_release() {
    let (error, releases) = within(60, || {
        let log: Log = Arc::default();
        let spec = Spec::default()
            .one_by_one("a", vec![Dep::B("b")])
            .one_by_one("b", vec![Dep::B("a")]);
        let ev = evaluator(spec, &log);
        let root = SkyKey::new(BNode("a"));
        let r = ev.evaluate(&[root.clone()], &context(false, 4)).unwrap();
        let releases = ev.releases_for_testing.lock().clone();
        (r.get_error(&root).cloned(), releases)
    });
    let error = error.expect("a is in error");
    let cycles = error.get_cycle_info();
    assert_eq!(cycles.len(), 1, "{error:?}");
    assert_eq!(cycles[0].get_path_to_cycle(), &[] as &[SkyKey]);
    assert_eq!(
        cycles[0].get_cycle(),
        &[SkyKey::new(BNode("a")), SkyKey::new(BNode("b"))]
    );
    assert!(releases.is_empty(), "{releases:?}");
}

/// Erratum 13, D-2: `P` asks for the batch [B1, B2]; a task of the batch takes `B1` on another
/// thread, and `B1` parks on the restartable `R`, which asks for `B1` (a cycle); `B2` is slow, so
/// that the other thread takes `B1`, and ends. `P` waits in the batch's join. The data check of
/// 0b-1d counted one park against two tasks and never saw the quiescence (the evaluation hung);
/// the activity account sees it. Expected as Java's `cycleWithKeepGoing`
/// (ParallelEvaluatorTest.java:1419-1439: the cycle under the head, which is the path).
#[test]
fn cycle_through_a_batch_slot_on_another_thread_is_found_at_quiescence() {
    let error = within(30, || {
        let log: Log = Arc::default();
        let mut spec = Spec::default()
            .batch("P", vec![Dep::B("B1"), Dep::B("B2")])
            .one_by_one("B1", vec![Dep::R("R")])
            .one_by_one("R", vec![Dep::B("B1")]);
        spec.on_start.insert(
            "B2",
            Arc::new(|| std::thread::sleep(Duration::from_millis(200))),
        );
        let ev = evaluator(spec, &log);
        let root = SkyKey::new(BNode("P"));
        let r = ev.evaluate(&[root.clone()], &context(true, 4)).unwrap();
        r.get_error(&root).cloned()
    });
    let error = error.expect("P is in error");
    let cycles = error.get_cycle_info();
    assert_eq!(cycles.len(), 1, "{error:?}");
    assert_eq!(cycles[0].get_path_to_cycle(), &[SkyKey::new(BNode("P"))]);
    assert_eq!(
        cycles[0].get_cycle(),
        &[SkyKey::new(BNode("B1")), SkyKey::new(RNode("R"))]
    );
}

/// An execution-phase blocking key, handed to a task of the execution pool when a thread of
/// another pool asks for it (`Run::compute_in_pool`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ExecNode(&'static str);
impl Key for ExecNode {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("RESTARTABLE_TEST_EXEC");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    const EXECUTION_PHASE: bool = true;
}

/// Erratum 13, D-1: the blocking `Top` of the regular pool asks for the execution-phase `E`,
/// which is handed to a task of the execution pool; `E` parks on the restartable `R`, which asks
/// for `E` (a cycle). `Top` waits for the hand-off. The data check of 0b-1d counted one park
/// against two tasks and never saw the quiescence (the evaluation hung); the activity account
/// sees it. Expected as Java's `cycleWithKeepGoing` (ParallelEvaluatorTest.java:1419-1439).
#[test]
fn cycle_through_a_hand_off_to_the_execution_pool_is_found_at_quiescence() {
    use blaze_util::concurrent::abstract_queue_visitor::ExceptionHandlingMode;
    use blaze_util::concurrent::multi_executor_queue_visitor::MultiExecutorQueueVisitor;
    use blaze_util::concurrent::named_fork_join_pool::new_named_pool;
    use blaze_util::concurrent::quiescing_executor::QuiescingExecutor;
    let error = within(30, || {
        let executor: Arc<dyn QuiescingExecutor> = Arc::new(
            MultiExecutorQueueVisitor::create_with_execution_phase_executor_service(
                new_named_pool("state4-regular", 2),
                new_named_pool("state4-cpu-heavy", 1),
                Some(new_named_pool("state4-execution", 2)),
                ExceptionHandlingMode::KeepGoing,
                Arc::new(ParallelEvaluatorErrorClassifier::instance()),
            ),
        );
        let ev = EvaluatorBuilder::new()
            .typed_function::<BNode, _>(|_, env| {
                let Some(v) = env.get_value(ExecNode("E"))? else {
                    return Ok(None);
                };
                Ok(Some(format!("Top({v})")))
            })
            .typed_function::<ExecNode, _>(|_, env| {
                let Some(v) = env.get_value(RNode("R"))? else {
                    return Ok(None);
                };
                Ok(Some(format!("E({v})")))
            })
            .typed_function::<RNode, _>(|_, env| {
                let Some(v) = env.get_value(ExecNode("E"))? else {
                    return Ok(None);
                };
                Ok(Some(format!("R({v})")))
            })
            .restartable(RNode::FUNCTION)
            .build();
        let ctx = EvaluationContext {
            keep_going: true,
            parallelism: 2,
            executor: Some(executor),
            ..EvaluationContext::default()
        };
        let root = SkyKey::new(BNode("Top"));
        let r = ev.evaluate(&[root.clone()], &ctx).unwrap();
        r.get_error(&root).cloned()
    });
    let error = error.expect("Top is in error");
    let cycles = error.get_cycle_info();
    assert_eq!(cycles.len(), 1, "{error:?}");
    assert_eq!(cycles[0].get_path_to_cycle(), &[SkyKey::new(BNode("Top"))]);
    assert_eq!(
        cycles[0].get_cycle(),
        &[SkyKey::new(ExecNode("E")), SkyKey::new(RNode("R"))]
    );
}

/// The panic message of `f`, which must panic.
fn panic_message(f: impl FnOnce() + std::panic::UnwindSafe) -> String {
    let payload = std::panic::catch_unwind(f).expect_err("the evaluation fails loudly");
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_default()
}

/// A false quiescence, forced by a test hook (erratum 13 section 5): `P` parks on the
/// restartable `r`, which is slow but no cycle, and the cycle release is made at once. `P`'s
/// wait answers that `r` is in a cycle, `P` returns with its node undone, and `r` then ends.
fn forced_release_without_a_cycle(keep_going: bool) -> String {
    within(60, move || {
        let log: Log = Arc::default();
        let mut spec = Spec::default().one_by_one("P", vec![Dep::R("r")]);
        spec.on_start.insert(
            "r",
            Arc::new(|| std::thread::sleep(Duration::from_millis(100))),
        );
        let ev = evaluator(spec, &log);
        *ev.force_cycle_release_for_testing.lock() = Some(SkyKey::new(BNode("P")));
        panic_message(std::panic::AssertUnwindSafe(|| {
            let _ = ev.evaluate(
                &[SkyKey::new(BNode("P")), SkyKey::new(BNode("done"))],
                &context(keep_going, 2),
            );
        }))
    })
}

/// With keep_going Java's detector fails on the root with no cycle beneath it: its node was not
/// evaluated and its dep is done without an error, so no child of it has a cycle
/// (SimpleCycleDetector.java:155 calling :402-404, before the check at :156-160). Only Java's own
/// words of that message are compared: the node entry it prints is rendered by Blaze's `Debug`,
/// not by Java's `toString`, so that part of the text is not Java's.
#[test]
fn a_release_without_a_cycle_fails_loudly_with_keep_going() {
    let message = forced_release_without_a_cycle(true);
    assert!(message.contains("had no cycle beneath it"), "{message}");
}

/// Without keep_going Java's detector passes over the root (SimpleCycleDetector.java:63-65) and
/// the other root is done, so Java's own checks pass; the engine's check after the detector
/// fails (Blaze's own message, erratum 13 section 5).
#[test]
fn a_release_without_a_cycle_fails_loudly_without_keep_going() {
    let message = forced_release_without_a_cycle(false);
    assert!(
        message.contains("a quiescence release (restart plan state 4) found no cycle"),
        "{message}"
    );
}

/// A stallable blocking key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct StalledNode(&'static str);
impl Key for StalledNode {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("RESTARTABLE_TEST_STALLED");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    const STALLABLE: bool = true;
}

/// Stalled work and a cycle together (restart plan r9 section 6, state 4, the order of the
/// steps): `s` waits at the closed stall gate for a stallable key, and `b1` parks on the
/// restartable `r` in the cycle b1 -> r -> b1. At the first quiescence the gate is released
/// (step 1), and the cycle release comes only at the next one (step 2). The cycle is Java's
/// `simpleCycle` (ParallelEvaluatorTest.java:1371-1382); `s` ends not done, as a stalled key's
/// parent does when the gate is released (`stall_gate_test`).
#[test]
fn the_gate_is_released_before_the_cycle_at_the_next_quiescence() {
    let (releases, error, s_value, stalled_runs) = within(60, || {
        let stalled_runs = Arc::new(AtomicUsize::new(0));
        let ev = EvaluatorBuilder::new()
            .typed_function::<BNode, _>(|k, env| {
                let v = match k.0 {
                    "s" => env.get_value(StalledNode("x"))?,
                    _ => env.get_value(RNode("r"))?,
                };
                Ok(v.map(|v| format!("{}({v})", k.0)))
            })
            .typed_function::<RNode, _>(|_, env| {
                Ok(env.get_value(BNode("b1"))?.map(|v| format!("r({v})")))
            })
            .typed_function::<StalledNode, _>({
                let stalled_runs = stalled_runs.clone();
                move |_, _| {
                    stalled_runs.fetch_add(1, Ordering::SeqCst);
                    Ok(Some("x".to_owned()))
                }
            })
            .restartable(RNode::FUNCTION)
            .build();
        let gate = crate::stall_gate::StallGate::new();
        let ctx = EvaluationContext {
            keep_going: false,
            parallelism: 2,
            stall_gate: Some(gate),
            ..EvaluationContext::default()
        };
        let roots = [SkyKey::new(BNode("s")), SkyKey::new(BNode("b1"))];
        let r = ev.evaluate(&roots, &ctx).unwrap();
        let releases = ev.releases_for_testing.lock().clone();
        (
            releases,
            r.get_error(&roots[1]).cloned(),
            blocking_value_of(&r, &BNode("s")),
            stalled_runs.load(Ordering::SeqCst),
        )
    });
    assert_eq!(releases, vec!["gate", "cycle"]);
    assert_eq!(s_value, None);
    assert_eq!(stalled_runs, 0, "a released stallable key does not run");
    let error = error.expect("b1 is in error");
    let cycles = error.get_cycle_info();
    assert_eq!(cycles.len(), 1, "{error:?}");
    assert_eq!(cycles[0].get_path_to_cycle(), &[] as &[SkyKey]);
    assert_eq!(
        cycles[0].get_cycle(),
        &[SkyKey::new(BNode("b1")), SkyKey::new(RNode("r"))]
    );
}

/// Java's `changeCycle` (MemoizingEvaluatorTest.java:1068-1093) with the blocking `top`, `mid`
/// and `a` over the restartable non-hermetic `b`: top -> mid -> a -> b -> a. The first
/// evaluation ends with the cycle under the head (found by the cycle release, `a` being parked
/// on `b`); then `b` loses its dep on `a` and gets the value "bValue", and the second evaluation
/// on the same graph gets it through the copies. The release belongs to the first evaluation:
/// the second makes none, and no wait of it is ended.
fn change_cycle_through_a_parked_frame(keep_going: bool) {
    let (first, second, releases) = within(60, move || {
        let cyclic = Arc::new(AtomicBool::new(true));
        let copy = |dep: SkyKey| {
            move |_: &BNode, env: &mut Environment<'_>| -> Result<Option<String>, ComputeError> {
                Ok(env
                    .get_value_dyn(&dep)?
                    .map(|v| v.downcast_ref::<String>().expect("a string").clone()))
            }
        };
        let top = copy(SkyKey::new(BNode("mid")));
        let mid = copy(SkyKey::new(BNode("a")));
        let a = copy(SkyKey::new(NonHermeticRNode("b")));
        let ev = EvaluatorBuilder::new()
            .typed_function::<BNode, _>(move |k, env| match k.0 {
                "top" => top(k, env),
                "mid" => mid(k, env),
                _ => a(k, env),
            })
            .typed_function::<NonHermeticRNode, _>({
                let cyclic = cyclic.clone();
                move |_, env| {
                    if cyclic.load(Ordering::SeqCst) {
                        return Ok(env.get_value(BNode("a"))?.map(|v| (*v).clone()));
                    }
                    Ok(Some("bValue".to_owned()))
                }
            })
            .restartable(NonHermeticRNode::FUNCTION)
            .build();
        let root = SkyKey::new(BNode("top"));
        let first = ev
            .evaluate(&[root.clone()], &context(keep_going, 2))
            .unwrap();
        let first = (
            blocking_value_of(&first, &BNode("top")),
            first.get_error(&root).cloned(),
        );
        let after_first = ev.releases_for_testing.lock().clone();
        cyclic.store(false, Ordering::SeqCst);
        ev.invalidate([SkyKey::new(NonHermeticRNode("b"))]);
        let second = ev
            .evaluate(&[root.clone()], &context(keep_going, 2))
            .unwrap();
        let second = (
            blocking_value_of(&second, &BNode("top")),
            second.get_error(&root).cloned(),
        );
        let after_second = ev.releases_for_testing.lock().clone();
        (first, second, (after_first, after_second))
    });
    assert_eq!(first.0, None);
    let error = first.1.expect("top is in error");
    let cycles = error.get_cycle_info();
    assert_eq!(cycles.len(), 1, "{error:?}");
    assert_eq!(
        cycles[0].get_cycle(),
        &[SkyKey::new(BNode("a")), SkyKey::new(NonHermeticRNode("b"))]
    );
    assert_eq!(
        cycles[0].get_path_to_cycle(),
        &[SkyKey::new(BNode("top")), SkyKey::new(BNode("mid"))]
    );
    assert_eq!(second.0.as_deref(), Some("bValue"));
    assert!(second.1.is_none(), "{:?}", second.1);
    assert_eq!(releases.0, vec!["cycle"]);
    assert_eq!(
        releases.1,
        vec!["cycle"],
        "the second evaluation made a release"
    );
}

#[test]
fn change_cycle_through_a_parked_frame_no_keep_going() {
    change_cycle_through_a_parked_frame(false);
}

#[test]
fn change_cycle_through_a_parked_frame_keep_going() {
    change_cycle_through_a_parked_frame(true);
}

/// Erratum 13, K-5: after the cycle release other work goes on. `top` asks for `a`, then for the
/// unrelated `u`; `a` parks on the restartable `r` in the cycle a -> r -> a. The release ends
/// `top`'s request of `a` (in a cycle), and `top` then asks for `u`, which is evaluated as Java
/// evaluates it (Java's `top` asks for both in its one run before it returns null). With
/// keep_going the detector finds `u` done and reports the cycle under `top`, as Java's
/// `cycleWithKeepGoing` (ParallelEvaluatorTest.java:1419-1439) has it, with no failure of
/// SimpleCycleDetector.java:402-404 (an undone dep with no cycle beneath it).
#[test]
fn a_dep_requested_after_the_release_is_evaluated() {
    let log: Log = Arc::default();
    let (error, releases) = within(60, {
        let log = log.clone();
        move || {
            let spec = Spec::default()
                .one_by_one("top", vec![Dep::B("a"), Dep::B("u")])
                .one_by_one("a", vec![Dep::R("r")])
                .one_by_one("r", vec![Dep::B("a")]);
            let ev = evaluator(spec, &log);
            let root = SkyKey::new(BNode("top"));
            let r = ev.evaluate(&[root.clone()], &context(true, 1)).unwrap();
            let releases = ev.releases_for_testing.lock().clone();
            (r.get_error(&root).cloned(), releases)
        }
    });
    assert_eq!(releases, vec!["cycle"]);
    assert!(
        log.lock().contains(&"u"),
        "u was not evaluated: {:?}",
        log.lock()
    );
    let error = error.expect("top is in error");
    let cycles = error.get_cycle_info();
    assert_eq!(cycles.len(), 1, "{error:?}");
    assert_eq!(cycles[0].get_path_to_cycle(), &[SkyKey::new(BNode("top"))]);
    assert_eq!(
        cycles[0].get_cycle(),
        &[SkyKey::new(BNode("a")), SkyKey::new(RNode("r"))]
    );
}

// F-1 (b) of review engine-itemB (2026-12-24): the stop of a failed evaluation leaves a stack
// parked as a frame alone, as it does a thread in a dependency wait. In Java no function runs
// for such a stack: its top frame's function returned null for the dep, or its node was
// committed before its parent's re-run was enqueued (ParallelEvaluatorContext.java:120-127), and
// the stop interrupts only the threads that run a function (AbstractQueueVisitor.java:643-650).

/// The interrupt status the calling thread has when `node`'s requests have returned, recorded
/// into `seen`, with `entry` logged as `Spec::log_after_requests` does.
fn record_interrupt_after_requests(
    spec: &mut Spec,
    node: &'static str,
    entry: &'static str,
    log: &Log,
    seen: &Arc<Mutex<Option<bool>>>,
) {
    let log = log.clone();
    let seen = seen.clone();
    spec.after_requests.insert(
        node,
        Arc::new(move || {
            log.lock().push(entry);
            *seen.lock() = Some(blaze_shell::thread_interrupt::is_current_interrupted());
        }),
    );
}

/// Erratum 10's E3 graph (as in
/// `inline_parent_continuation_runs_after_a_blocking_waiter_registered_later_at_one_thread`),
/// with `Z` failing once its request for `B` is complete, without keep_going. `B`'s commit pushes
/// `A` and then `Z`, so the stack that computes `B` inline under `A` parks for its return to `A`
/// (`return_to_inline_parent_by_resume`), and `Z` runs first and fails: the stop finds that stack
/// parked. `A`'s frame goes on after the stop (as in
/// `a_resume_pushed_before_a_failure_without_keep_going_ends_the_evaluation_at_one_thread`) and
/// finds its thread not interrupted. Not oracle-checked.
#[test]
fn blaze_only_a_stack_parked_for_its_return_to_an_inline_parent_at_the_stop_is_not_interrupted_at_one_thread()
 {
    let log: Log = Arc::default();
    let seen: Arc<Mutex<Option<bool>>> = Arc::default();
    let (error, log) = within(60, {
        let log = log.clone();
        let seen = seen.clone();
        move || {
            let spec = Spec::default()
                .batch("P", vec![Dep::R("u"), Dep::B("Z"), Dep::B("A")])
                .one_by_one("A", vec![Dep::B("B")])
                .one_by_one("B", vec![Dep::R("c")])
                .one_by_one("c", vec![Dep::R("u")])
                .one_by_one("Z", vec![Dep::B("B")])
                .log_after_requests("B", "B+", &log)
                .log_after_requests("Z", "Z+", &log);
            let mut spec = Spec {
                throws_when_complete: ["Z"].into_iter().collect(),
                ..spec
            };
            record_interrupt_after_requests(&mut spec, "A", "A+", &log, &seen);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(RNode("P"))], &context(false, 1))
                .unwrap();
            (r.has_error(), log.lock().clone())
        }
    });
    assert!(error, "{log:?}");
    assert_eq!(
        log.iter().take(9).copied().collect::<Vec<_>>(),
        ["P", "A", "B", "c", "Z", "u", "c", "B+", "Z+"],
        "B's commit parks the stack and Z fails first: {log:?}"
    );
    assert_eq!(
        *seen.lock(),
        Some(false),
        "A's frame went on after the stop with its thread not interrupted: {log:?}"
    );
}

/// The same graph with `u` failing, without keep_going: `B`'s single request of the restartable
/// `c` parks its stack (the state-1 park, `park_for_outcomes` from `eval_dep`), and `u` fails on
/// the continuer meanwhile, so the stop finds that stack parked. `B`'s frame goes on after the
/// stop (its park ends with the abort) and finds its thread not interrupted. Not oracle-checked.
#[test]
fn blaze_only_a_stack_parked_on_a_single_restartable_request_at_the_stop_is_not_interrupted_at_one_thread()
 {
    let log: Log = Arc::default();
    let seen: Arc<Mutex<Option<bool>>> = Arc::default();
    let (error, log) = within(60, {
        let log = log.clone();
        let seen = seen.clone();
        move || {
            let spec = Spec::default()
                .batch("P", vec![Dep::R("u"), Dep::B("Z"), Dep::B("A")])
                .one_by_one("A", vec![Dep::B("B")])
                .one_by_one("B", vec![Dep::R("c")])
                .one_by_one("c", vec![Dep::R("u")])
                .one_by_one("Z", vec![Dep::B("B")]);
            let mut spec = Spec {
                throws: ["u"].into_iter().collect(),
                ..spec
            };
            record_interrupt_after_requests(&mut spec, "B", "B+", &log, &seen);
            let ev = evaluator(spec, &log);
            let r = ev
                .evaluate(&[SkyKey::new(RNode("P"))], &context(false, 1))
                .unwrap();
            (r.has_error(), log.lock().clone())
        }
    });
    assert!(error, "{log:?}");
    assert_eq!(
        log.iter().take(6).copied().collect::<Vec<_>>(),
        ["P", "A", "B", "c", "Z", "u"],
        "B parks on c and u fails on the continuer: {log:?}"
    );
    assert_eq!(
        *seen.lock(),
        Some(false),
        "B's frame went on after the stop with its thread not interrupted: {log:?}"
    );
}
