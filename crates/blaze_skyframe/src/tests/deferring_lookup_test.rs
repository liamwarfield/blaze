//! `Environment::lookup_deferring` and `Environment::complete_deferred`: Java's request of a dep
//! that is not done (null, the dep registered in the request's group and enqueued) and the
//! function's restart, in the blocking engine. Not a Java test class: Java's evaluator has no
//! such pair. The cases are the ones the design asks for (docs: ~/.cache/blaze/work/i3/
//! restart-model.md, option B, and the configuration thread's doneness.md): a deferred dep that
//! another thread evaluates first, a deferred dep in error with and without keep_going (the
//! released claims), a deferred dep rewound before the restart, a cycle through a deferred dep,
//! an interrupt between the two calls, a deferred stallable dep, the parallel completion, and the
//! informees around a request that blocks.

use super::*;
use crate::graph_inconsistency_receiver::{GraphInconsistencyReceiver, Inconsistency};
use crate::node_entry::NodeEntry as _;
use crate::stall_gate::{StallGate, StallGateState};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Clone, PartialEq, Eq, Hash)]
struct D(&'static str);

impl fmt::Debug for D {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl Key for D {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("DEFER_TEST");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct S(&'static str);

impl fmt::Debug for S {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl Key for S {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("DEFER_TEST_STALLABLE");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Hermetic;
    const STALLABLE: bool = true;
}

fn d(name: &'static str) -> SkyKey {
    SkyKey::new(D(name))
}

/// A non-hermetic key (it may be invalidated as changed), with the same builders as `D`.
#[derive(Clone, PartialEq, Eq, Hash)]
struct N(&'static str);

impl fmt::Debug for N {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl Key for N {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("DEFER_TEST_NONHERMETIC");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Nonhermetic;
}

fn n(name: &'static str) -> SkyKey {
    SkyKey::new(N(name))
}

/// A non-hermetic key whose values compare (`Key::values_equal`), with the same builders as `D`:
/// a re-run that returns an equal value is change-pruned, so its parents are verified clean.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Nc(&'static str);

impl fmt::Debug for Nc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl Key for Nc {
    type Value = String;
    const FUNCTION: SkyFunctionName = SkyFunctionName("DEFER_TEST_NONHERMETIC_COMPARABLE");
    const HERMETICITY: FunctionHermeticity = FunctionHermeticity::Nonhermetic;

    fn values_equal(old: &String, new: &String) -> bool {
        old == new
    }
}

fn nc(name: &'static str) -> SkyKey {
    SkyKey::new(Nc(name))
}

fn val(s: &str) -> ComputeResult {
    Ok(Some(Arc::new(s.to_string()) as SkyValue))
}

fn string_of(v: &SkyValue) -> String {
    v.downcast_ref::<String>().expect("a String").clone()
}

fn fail(msg: &str) -> ComputeResult {
    Err(SkyFunctionException::persistent(SomeErrorException(msg.to_string())).into())
}

type Builder = Arc<dyn Fn(&mut Environment<'_>) -> ComputeResult + Send + Sync>;

/// The functions of the test keys, by name, and how often each ran.
#[derive(Default)]
struct Builders {
    fns: Mutex<HashMap<&'static str, Builder>>,
    runs: Mutex<HashMap<&'static str, usize>>,
}

impl Builders {
    fn set(
        &self,
        name: &'static str,
        f: impl Fn(&mut Environment<'_>) -> ComputeResult + Send + Sync + 'static,
    ) {
        self.fns.lock().insert(name, Arc::new(f));
    }

    fn constant(&self, name: &'static str, value: &'static str) {
        self.set(name, move |_| val(value));
    }

    fn runs(&self, name: &'static str) -> usize {
        self.runs.lock().get(name).copied().unwrap_or(0)
    }
}

/// Records inconsistencies instead of throwing (a rewound dep is one).
#[derive(Default)]
struct Recording(Mutex<Vec<Inconsistency>>);

impl GraphInconsistencyReceiver for Recording {
    fn note_inconsistency_and_maybe_throw(
        &self,
        _key: &SkyKey,
        _other_keys: Option<&[SkyKey]>,
        inconsistency: Inconsistency,
    ) {
        self.0.lock().push(inconsistency);
    }
}

fn evaluator_with(builders: Arc<Builders>, stallable: Option<Builder>) -> Evaluator {
    evaluator_with_edges(builders, stallable, true)
}

fn evaluator_with_edges(
    builders: Arc<Builders>,
    stallable: Option<Builder>,
    keep_edges: bool,
) -> Evaluator {
    let mut b = EvaluatorBuilder::new()
        .keep_edges(keep_edges)
        .graph_inconsistency_receiver(Arc::new(Recording::default()))
        .function(D::FUNCTION, {
            let builders = builders.clone();
            move |key: &SkyKey, env: &mut Environment<'_>| {
                let name = key.downcast::<D>().expect("a D key").0;
                *builders.runs.lock().entry(name).or_default() += 1;
                let f = builders.fns.lock().get(name).cloned().expect("a builder");
                f(env)
            }
        })
        .function(N::FUNCTION, {
            let builders = builders.clone();
            move |key: &SkyKey, env: &mut Environment<'_>| {
                let name = key.downcast::<N>().expect("an N key").0;
                *builders.runs.lock().entry(name).or_default() += 1;
                let f = builders.fns.lock().get(name).cloned().expect("a builder");
                f(env)
            }
        })
        .function(Nc::FUNCTION, {
            let builders = builders.clone();
            move |key: &SkyKey, env: &mut Environment<'_>| {
                let name = key.downcast::<Nc>().expect("an Nc key").0;
                *builders.runs.lock().entry(name).or_default() += 1;
                let f = builders.fns.lock().get(name).cloned().expect("a builder");
                f(env)
            }
        });
    if let Some(f) = stallable {
        b = b.function(
            S::FUNCTION,
            move |_key: &SkyKey, env: &mut Environment<'_>| f(env),
        );
    }
    b.build()
}

fn evaluator(builders: Arc<Builders>) -> Evaluator {
    evaluator_with(builders, None)
}

fn context(keep_going: bool, parallelism: usize) -> EvaluationContext {
    EvaluationContext {
        keep_going,
        parallelism,
        thread_stack_size: 16 << 20,
        ..EvaluationContext::default()
    }
}

/// The dep groups of a done node.
fn groups(ev: &Evaluator, key: &SkyKey) -> Vec<Vec<String>> {
    let node = ev.graph.get_if_present(key).expect("a node");
    let state = node.lock();
    state
        .entry
        .get_compressed_direct_deps_for_done_entry()
        .groups()
        .iter()
        .map(|g| g.iter().map(|k| format!("{k:?}")).collect())
        .collect()
}

fn rdeps(ev: &Evaluator, key: &SkyKey) -> Vec<String> {
    use crate::walkable_graph::WalkableGraph;
    let mut names: Vec<String> = ev
        .get_reverse_deps(std::slice::from_ref(key))
        .into_iter()
        .flat_map(|(_, r)| r)
        .map(|k| format!("{k:?}"))
        .collect();
    names.sort();
    names
}

/// Runs `f` on its own thread and fails the test if it has not returned after `seconds` (a
/// deferred dep that nothing evaluates, or a serial completion of deps that wait for each other,
/// hangs).
fn within<T: Send + 'static>(seconds: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    match rx.recv_timeout(Duration::from_secs(seconds)) {
        Ok(v) => v,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            panic!("the evaluation did not end within {seconds} s")
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            panic!("the evaluation panicked (see above)")
        }
    }
}

/// Blocks until `cond` holds, failing after 30 s.
fn await_condition(what: &str, cond: impl Fn() -> bool) {
    let start = std::time::Instant::now();
    while !cond() {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "{what}: not reached"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The evaluator of a case, reachable from the functions.
type EvSlot = Arc<std::sync::OnceLock<std::sync::Weak<Evaluator>>>;

fn ev_of(slot: &EvSlot) -> Arc<Evaluator> {
    slot.get()
        .and_then(std::sync::Weak::upgrade)
        .expect("the evaluator")
}

/// A dep that is not done reads as missing and is registered in the request's group; after the
/// restart its value is there, it was computed once, and the group was not recorded twice.
#[test]
fn deferred_dep_is_missing_until_completed_and_keeps_its_group() {
    for parallelism in [1, 4] {
        let builders = Arc::new(Builders::default());
        builders.constant("a", "A");
        builders.constant("b", "B");
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        builders.set("p", {
            let seen = seen.clone();
            move |env| {
                let r = env.lookup_deferring(&[d("a"), d("b")])?;
                seen.lock().push(format!(
                    "a={:?} b={:?} missing={} deferred={}",
                    r.get(&d("a")).map(|v| string_of(&v)),
                    r.get(&d("b")).map(|v| string_of(&v)),
                    env.values_missing(),
                    env.has_deferred()
                ));
                env.complete_deferred()?;
                // Earlier results and later requests read the completed value.
                let b_from_result = r.get(&d("b")).map(|v| string_of(&v));
                let b = env.get_value(D("b"))?.map(|v| (*v).clone());
                seen.lock().push(format!(
                    "b={b_from_result:?}/{b:?} missing={} deferred={}",
                    env.values_missing(),
                    env.has_deferred()
                ));
                val("P")
            }
        });
        let ev = evaluator(builders.clone());
        // `a` is done before `p` asks for it.
        ev.evaluate(&[d("a")], &context(true, parallelism)).unwrap();
        let r = ev.evaluate(&[d("p")], &context(true, parallelism)).unwrap();
        assert_eq!(r.get(&D("p")).as_deref().map(String::as_str), Some("P"));
        assert_eq!(
            *seen.lock(),
            vec![
                "a=Some(\"A\") b=None missing=true deferred=true".to_string(),
                "b=Some(\"B\")/Some(\"B\") missing=false deferred=false".to_string(),
            ],
            "parallelism {parallelism}"
        );
        assert_eq!(groups(&ev, &d("p")), vec![vec!["a", "b"]]);
        assert_eq!(builders.runs("b"), 1);
        assert_eq!(builders.runs("p"), 1);
    }
}

/// A deferred dep that another thread needs before the restart is evaluated by that thread (it
/// takes the unstarted claim); the restart then reads its value. It runs once.
#[test]
fn deferred_dep_evaluated_by_another_thread_before_completion() {
    within(60, || {
        let builders = Arc::new(Builders::default());
        let deferred = Arc::new(AtomicBool::new(false));
        let q_done = Arc::new(AtomicBool::new(false));
        builders.constant("c", "C");
        builders.set("p", {
            let deferred = deferred.clone();
            let q_done = q_done.clone();
            move |env| {
                env.lookup_deferring(&[d("c")])?;
                deferred.store(true, Ordering::SeqCst);
                await_condition("q has c", || q_done.load(Ordering::SeqCst));
                env.complete_deferred()?;
                let c = env.get_value(D("c"))?.expect("c done");
                val(&format!("p({c})"))
            }
        });
        builders.set("q", {
            let deferred = deferred.clone();
            let q_done = q_done.clone();
            move |env| {
                await_condition("p deferred c", || deferred.load(Ordering::SeqCst));
                let c = env.get_value(D("c"))?;
                q_done.store(true, Ordering::SeqCst);
                let Some(c) = c else { return Ok(None) };
                val(&format!("q({c})"))
            }
        });
        let ev = evaluator(builders.clone());
        let r = ev.evaluate(&[d("p"), d("q")], &context(true, 2)).unwrap();
        assert_eq!(r.get(&D("p")).as_deref().map(String::as_str), Some("p(C)"));
        assert_eq!(r.get(&D("q")).as_deref().map(String::as_str), Some("q(C)"));
        assert_eq!(builders.runs("c"), 1);
        assert_eq!(rdeps(&ev, &d("c")), vec!["p", "q"]);
    });
}

/// The deferred deps are completed in parallel: four deps that each wait for the other three
/// end only if they run at the same time.
#[test]
fn deferred_deps_are_completed_in_parallel() {
    within(60, || {
        let builders = Arc::new(Builders::default());
        let barrier = Arc::new(std::sync::Barrier::new(4));
        let names = ["w0", "w1", "w2", "w3"];
        for name in names {
            let barrier = barrier.clone();
            builders.set(name, move |_| {
                barrier.wait();
                val(name)
            });
        }
        builders.set("p", move |env| {
            let keys: Vec<SkyKey> = names.iter().map(|n| d(n)).collect();
            env.lookup_deferring(&keys)?;
            env.complete_deferred()?;
            assert!(!env.values_missing());
            val("P")
        });
        let ev = evaluator(builders);
        let r = ev.evaluate(&[d("p")], &context(true, 4)).unwrap();
        assert_eq!(r.get(&D("p")).as_deref().map(String::as_str), Some("P"));
        assert_eq!(groups(&ev, &d("p")), vec![vec!["w0", "w1", "w2", "w3"]]);
    });
}

/// Without keep_going, a dep done in error read in the same batch as a dep that is not done
/// (review P1-2): the function returns null without completing; the evaluation fails with the
/// child's error, the deferred dep is never computed, its registration is taken back and its
/// claim released, and a later evaluation computes it.
#[test]
fn null_with_a_dep_error_and_deps_deferred_releases_the_claims() {
    within(60, || {
        let builders = Arc::new(Builders::default());
        builders.set("err", |_| fail("bad"));
        builders.constant("x", "X");
        let dep_error_seen = Arc::new(Mutex::new(None));
        builders.set("p", {
            let dep_error_seen = dep_error_seen.clone();
            move |env| {
                env.lookup_deferring(&[d("err"), d("x")])?;
                if env.in_error_bubbling() {
                    // The re-run of error bubbling: nothing is deferred or computed.
                    assert!(!env.has_deferred());
                    return Ok(None);
                }
                *dep_error_seen.lock() = Some((env.has_dep_error_key(), env.has_deferred()));
                if env.has_dep_error_key() {
                    return Ok(None);
                }
                env.complete_deferred()?;
                val("P")
            }
        });
        let ev = evaluator(builders.clone());
        // `err` is done (in error) before `p` asks for it.
        let r = ev.evaluate(&[d("err")], &context(true, 2)).unwrap();
        assert!(r.has_error());
        let r = ev.evaluate(&[d("p")], &context(false, 2)).unwrap();
        assert!(r.has_error());
        assert_eq!(
            exception_message(r.get_error(&d("p")).expect("p's error")),
            "bad"
        );
        assert_eq!(*dep_error_seen.lock(), Some((true, true)));
        assert_eq!(builders.runs("x"), 0, "the deferred dep never runs");
        assert!(rdeps(&ev, &d("x")).is_empty(), "{:?}", rdeps(&ev, &d("x")));
        let r = ev.evaluate(&[d("x")], &context(false, 2)).unwrap();
        assert_eq!(r.get(&D("x")).as_deref().map(String::as_str), Some("X"));
        assert_eq!(builders.runs("x"), 1);
    });
}

/// With keep_going the same batch reads the error as an exception the function may see; values
/// are missing only because of the deferred dep, and `has_dep_error_key` is false.
#[test]
fn keep_going_has_no_dep_error_key() {
    let builders = Arc::new(Builders::default());
    builders.set("err", |_| fail("bad"));
    builders.constant("x", "X");
    let seen = Arc::new(Mutex::new(None));
    builders.set("p", {
        let seen = seen.clone();
        move |env| {
            env.lookup_deferring(&[d("err"), d("x")])?;
            *seen.lock() = Some(env.has_dep_error_key());
            env.complete_deferred()?;
            val("P")
        }
    });
    let ev = evaluator(builders);
    ev.evaluate(&[d("err")], &context(true, 2)).unwrap();
    let r = ev.evaluate(&[d("p")], &context(true, 2)).unwrap();
    assert_eq!(r.get(&D("p")).as_deref().map(String::as_str), Some("P"));
    assert_eq!(*seen.lock(), Some(false));
}

/// Without keep_going a function may throw with deps deferred (Java's error with lookups
/// pending): the deferred dep is never computed and its claim is released.
#[test]
fn error_without_keep_going_with_deps_deferred_releases_the_claims() {
    within(60, || {
        let builders = Arc::new(Builders::default());
        builders.constant("x", "X");
        builders.set("p", |env| {
            env.lookup_deferring(&[d("x")])?;
            fail("p failed")
        });
        let ev = evaluator(builders.clone());
        let r = ev.evaluate(&[d("p")], &context(false, 2)).unwrap();
        assert!(r.has_error());
        assert_eq!(builders.runs("x"), 0);
        assert!(rdeps(&ev, &d("x")).is_empty(), "{:?}", rdeps(&ev, &d("x")));
        let r = ev.evaluate(&[d("x")], &context(false, 2)).unwrap();
        assert_eq!(r.get(&D("x")).as_deref().map(String::as_str), Some("X"));
    });
}

/// With keep_going the caller completes the deferred deps before it throws (Java restarts the
/// function and throws then): the dep is done and the error stands.
#[test]
fn keep_going_caller_completes_before_throwing() {
    let builders = Arc::new(Builders::default());
    builders.constant("x", "X");
    builders.set("p", |env| {
        env.lookup_deferring(&[d("x")])?;
        if env.keep_going() && env.has_deferred() {
            env.complete_deferred()?;
        }
        fail("p failed")
    });
    let ev = evaluator(builders.clone());
    let r = ev.evaluate(&[d("p")], &context(true, 2)).unwrap();
    assert!(r.get_error(&d("p")).is_some());
    assert_eq!(builders.runs("x"), 1);
    assert_eq!(
        ev.get_existing_value(&d("x")).map(|v| string_of(&v)),
        Some("X".to_string())
    );
}

#[test]
#[should_panic(expected = "threw with keep_going while the deps it deferred were not completed")]
fn keep_going_error_with_deps_deferred_is_a_bug() {
    let builders = Arc::new(Builders::default());
    builders.constant("x", "X");
    builders.set("p", |env| {
        env.lookup_deferring(&[d("x")])?;
        fail("p failed")
    });
    let ev = evaluator(builders);
    let _ = ev.evaluate(&[d("p")], &context(true, 1));
}

#[test]
#[should_panic(expected = "returned null while the deps it deferred were not completed")]
fn null_with_deps_deferred_and_no_dep_error_is_a_bug() {
    let builders = Arc::new(Builders::default());
    builders.constant("x", "X");
    builders.set("p", |env| {
        env.lookup_deferring(&[d("x")])?;
        Ok(None)
    });
    let ev = evaluator(builders);
    let _ = ev.evaluate(&[d("p")], &context(false, 1));
}

#[test]
#[should_panic(expected = "returned a value while the deps it deferred were not completed")]
fn value_with_deps_deferred_is_a_bug() {
    let builders = Arc::new(Builders::default());
    builders.constant("x", "X");
    builders.set("p", |env| {
        env.lookup_deferring(&[d("x")])?;
        val("P")
    });
    let ev = evaluator(builders);
    let _ = ev.evaluate(&[d("p")], &context(true, 1));
}

/// A cycle through a deferred dep (p defers c, c asks for p) is found when the restart
/// evaluates c, with and without keep_going.
#[test]
fn cycle_through_a_deferred_dep() {
    for keep_going in [true, false] {
        within(60, move || {
            let builders = Arc::new(Builders::default());
            builders.set("p", |env| {
                env.lookup_deferring(&[d("c")])?;
                env.complete_deferred()?;
                if env.values_missing() {
                    return Ok(None);
                }
                val("P")
            });
            builders.set("c", |env| {
                let Some(p) = env.get_value(D("p"))? else {
                    return Ok(None);
                };
                val(&format!("c({p})"))
            });
            let ev = evaluator(builders);
            let r = ev.evaluate(&[d("p")], &context(keep_going, 2)).unwrap();
            let error = r.get_error(&d("p")).expect("p's error");
            assert!(
                !error.get_cycle_info().is_empty(),
                "keep_going {keep_going}: {error:?}"
            );
        });
    }
}

/// An interrupt between the two calls: the restart is interrupted, the deferred dep never runs,
/// its claim is released, and a later evaluation computes everything.
#[test]
fn interrupt_between_the_two_calls() {
    within(60, || {
        let builders = Arc::new(Builders::default());
        let slot: EvSlot = Arc::default();
        builders.constant("x", "X");
        let interrupt_once = Arc::new(AtomicBool::new(true));
        builders.set("p", {
            let slot = slot.clone();
            let interrupt_once = interrupt_once.clone();
            move |env| {
                env.lookup_deferring(&[d("x")])?;
                if interrupt_once.swap(false, Ordering::SeqCst) {
                    ev_of(&slot).interrupt();
                }
                env.complete_deferred()?;
                let x = env.get_value(D("x"))?.expect("x done");
                val(&format!("p({x})"))
            }
        });
        let ev = Arc::new(evaluator(builders.clone()));
        slot.set(Arc::downgrade(&ev)).ok();
        assert!(ev.evaluate(&[d("p")], &context(true, 2)).is_err());
        assert_eq!(builders.runs("x"), 0);
        ev.clear_interrupt();
        let r = ev.evaluate(&[d("p")], &context(true, 2)).unwrap();
        assert_eq!(r.get(&D("p")).as_deref().map(String::as_str), Some("p(X)"));
        assert_eq!(builders.runs("x"), 1);
    });
}

/// A deferred dep that another thread evaluated and that was rewound before the restart has
/// nothing evaluating it: the function sees it missing and runs again (Java: the dep's signal
/// re-enqueues the node, whose previously requested dep is not done), and then reads its
/// fresh value.
#[test]
fn deferred_dep_rewound_before_completion_restarts_the_function() {
    within(60, || {
        let builders = Arc::new(Builders::default());
        let slot: EvSlot = Arc::default();
        let x_runs = Arc::new(AtomicUsize::new(0));
        builders.set("x", {
            let x_runs = x_runs.clone();
            move |_| {
                let n = x_runs.fetch_add(1, Ordering::SeqCst) + 1;
                val(if n == 1 { "stale" } else { "fresh" })
            }
        });
        let first = Arc::new(AtomicBool::new(true));
        let q_has_x = Arc::new(AtomicBool::new(false));
        let deferred = Arc::new(AtomicBool::new(false));
        builders.set("p", {
            let slot = slot.clone();
            let first = first.clone();
            let q_has_x = q_has_x.clone();
            let deferred = deferred.clone();
            move |env| {
                env.lookup_deferring(&[d("x")])?;
                if first.swap(false, Ordering::SeqCst) {
                    deferred.store(true, Ordering::SeqCst);
                    // q evaluates x (taking the claim); then x is rewound.
                    await_condition("q has x", || q_has_x.load(Ordering::SeqCst));
                    let ev = ev_of(&slot);
                    let node = ev.graph.get_if_present(&d("x")).expect("x");
                    let mut state = node.lock();
                    assert!(
                        state
                            .entry
                            .mark_dirty(crate::node_entry::DirtyType::Rewind)
                            .is_some()
                    );
                    state.refresh_snapshot();
                }
                env.complete_deferred()?;
                let Some(x) = env.get_value(D("x"))? else {
                    return Ok(None);
                };
                val(&format!("p({x})"))
            }
        });
        builders.set("q", {
            let deferred = deferred.clone();
            let q_has_x = q_has_x.clone();
            move |env| {
                await_condition("p deferred x", || deferred.load(Ordering::SeqCst));
                let x = env.get_value(D("x"))?;
                q_has_x.store(true, Ordering::SeqCst);
                let Some(x) = x else { return Ok(None) };
                val(&format!("q({x})"))
            }
        });
        let ev = Arc::new(evaluator(builders.clone()));
        slot.set(Arc::downgrade(&ev)).ok();
        let r = ev.evaluate(&[d("p"), d("q")], &context(true, 2)).unwrap();
        assert_eq!(
            r.get(&D("q")).as_deref().map(String::as_str),
            Some("q(stale)")
        );
        assert_eq!(
            r.get(&D("p")).as_deref().map(String::as_str),
            Some("p(fresh)")
        );
        assert!(
            builders.runs("p") >= 2,
            "p ran {} times",
            builders.runs("p")
        );
        assert_eq!(x_runs.load(Ordering::SeqCst), 2);
    });
}

/// A deferred stallable dep is not claimed by a thread that parks: it waits for the go-ahead
/// only when the restart evaluates it, and the other root, which gives the go-ahead, runs
/// meanwhile, also with one thread.
#[test]
fn deferred_stallable_dep_waits_for_the_go_ahead_at_the_restart() {
    within(60, || {
        let gate = StallGate::new();
        let state_seen = Arc::new(Mutex::new(None));
        let builders = Arc::new(Builders::default());
        builders.set("p", |env| {
            let r = env.lookup_deferring(&[SkyKey::new(S("s"))])?;
            assert!(r.get(&SkyKey::new(S("s"))).is_none());
            env.complete_deferred()?;
            let Some(s) = env.get_value(S("s"))? else {
                return Ok(None);
            };
            val(&format!("p({s})"))
        });
        builders.set("q", {
            let gate = gate.clone();
            move |_| {
                gate.go_ahead();
                val("opened")
            }
        });
        let stallable: Builder = {
            let gate = gate.clone();
            let state_seen = state_seen.clone();
            Arc::new(move |_env: &mut Environment<'_>| {
                *state_seen.lock() = Some(gate.state());
                val("stalled")
            })
        };
        let ev = evaluator_with(builders, Some(stallable));
        let ctx = EvaluationContext {
            parallelism: 1,
            stall_gate: Some(gate.clone()),
            ..context(true, 1)
        };
        let r = ev.evaluate(&[d("p"), d("q")], &ctx).unwrap();
        assert_eq!(
            r.get(&D("p")).as_deref().map(String::as_str),
            Some("p(stalled)")
        );
        assert_eq!(*state_seen.lock(), Some(StallGateState::Open));
    });
}

/// Without keep_going an error stops the evaluation; a deferred stallable dep is released
/// without running.
#[test]
fn deferred_stallable_dep_is_released_when_the_evaluation_fails() {
    within(60, || {
        let gate = StallGate::new();
        let stalled_runs = Arc::new(AtomicUsize::new(0));
        let builders = Arc::new(Builders::default());
        builders.set("p", |env| {
            env.lookup_deferring(&[SkyKey::new(S("s"))])?;
            fail("p failed")
        });
        let stallable: Builder = {
            let stalled_runs = stalled_runs.clone();
            Arc::new(move |_env: &mut Environment<'_>| {
                stalled_runs.fetch_add(1, Ordering::SeqCst);
                val("ran")
            })
        };
        let ev = evaluator_with(builders, Some(stallable));
        let ctx = EvaluationContext {
            stall_gate: Some(gate.clone()),
            ..context(false, 1)
        };
        let r = ev.evaluate(&[d("p")], &ctx).unwrap();
        assert!(r.has_error());
        assert_eq!(stalled_runs.load(Ordering::SeqCst), 0);
    });
}

/// The informees run around a request that blocks and only then: not for a dep that is done,
/// once for a `get_value` that evaluates its dep, once for a restart that evaluates deferred
/// deps (`StateInformingSkyFunctionEnvironment`'s preFetch/postFetch where Blaze blocks).
#[test]
fn fetch_informees_run_only_around_a_request_that_blocks() {
    let builders = Arc::new(Builders::default());
    builders.constant("done", "D");
    builders.constant("y", "Y");
    builders.constant("z", "Z");
    let calls = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    builders.set("p", {
        let calls = calls.clone();
        move |env| {
            let pre = calls.clone();
            let post = calls.clone();
            env.set_fetch_informees(
                Box::new(move || {
                    pre.lock().push("pre");
                    Ok(())
                }),
                Box::new(move || {
                    post.lock().push("post");
                    Ok(())
                }),
            );
            env.get_value(D("done"))?;
            calls.lock().push("done read");
            env.get_value(D("y"))?;
            calls.lock().push("y read");
            env.lookup_deferring(&[d("z")])?;
            calls.lock().push("z deferred");
            env.complete_deferred()?;
            calls.lock().push("z read");
            val("P")
        }
    });
    let ev = evaluator(builders);
    ev.evaluate(&[d("done")], &context(true, 2)).unwrap();
    let r = ev.evaluate(&[d("p")], &context(true, 2)).unwrap();
    assert_eq!(r.get(&D("p")).as_deref().map(String::as_str), Some("P"));
    assert_eq!(
        *calls.lock(),
        vec![
            "done read",
            "pre",
            "post",
            "y read",
            "z deferred",
            "pre",
            "post",
            "z read"
        ]
    );
}

/// A deferred dep that another thread evaluates is visible as done (its snapshot) before it has
/// signalled the requester: the restart must not end until the signal arrived, or the requester
/// commits with a signal outstanding (checkpoint 55's crash at
/// `maybe_handle_registering_newly_discovered_deps_for_done_entry`, review of 2026-12-04; Java's
/// node runs again only after all its deps signalled it). The graph listener holds the signal of
/// `x` to `p` while `p` completes its deferred deps.
#[test]
fn restart_waits_for_the_signal_of_a_dep_another_thread_committed() {
    use crate::graph_listener::{Context as ListenerContext, EventType, Order};
    within(60, || {
        let builders = Arc::new(Builders::default());
        let deferred = Arc::new(AtomicBool::new(false));
        let signal_held = Arc::new(AtomicBool::new(false));
        builders.constant("a", "A");
        builders.constant("x", "X");
        builders.set("p", {
            let deferred = deferred.clone();
            let signal_held = signal_held.clone();
            move |env| {
                env.lookup_deferring(&[d("x")])?;
                deferred.store(true, Ordering::SeqCst);
                await_condition("x committed, its signal to p held", || {
                    signal_held.load(Ordering::SeqCst)
                });
                env.complete_deferred()?;
                let x = env.get_value(D("x"))?.expect("x done");
                // A dep done at its request: registered when p commits.
                let a = env.get_value(D("a"))?.expect("a done");
                val(&format!("p({x},{a})"))
            }
        });
        builders.set("q", {
            let deferred = deferred.clone();
            move |env| {
                await_condition("p deferred x", || deferred.load(Ordering::SeqCst));
                let Some(x) = env.get_value(D("x"))? else {
                    return Ok(None);
                };
                val(&format!("q({x})"))
            }
        });
        let ev = evaluator(builders.clone());
        ev.evaluate(&[d("a")], &context(true, 2)).unwrap();
        ev.graph.listeners_for_testing.inject(Arc::new({
            let signal_held = signal_held.clone();
            move |key: &SkyKey, event_type: EventType, order: Order, context: &ListenerContext| {
                if *key == d("p")
                    && event_type == EventType::Signal
                    && order == Order::Before
                    && matches!(context, ListenerContext::Key(k) if *k == d("x"))
                {
                    signal_held.store(true, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(300));
                }
            }
        }));
        let r = ev.evaluate(&[d("p"), d("q")], &context(true, 2)).unwrap();
        assert_eq!(
            r.get(&D("p")).as_deref().map(String::as_str),
            Some("p(X,A)")
        );
        assert_eq!(r.get(&D("q")).as_deref().map(String::as_str), Some("q(X)"));
        assert_eq!(builders.runs("x"), 1);
    });
}

/// A deferred dep is enqueued (in flight) before another thread can take its claim: otherwise a
/// thread that takes and finishes it first leaves a done node in flight, and the next
/// evaluation deletes it with everything above it (checkpoint 55's `ClassCastException` at
/// skyframe_build_view.rs:2088: the top-level configured target deleted by the coverage
/// evaluation after the main one). Many deferred deps taken by other roots; after each
/// evaluation no done node is in flight, and another evaluation keeps them.
#[test]
fn no_done_deferred_dep_stays_in_flight() {
    use crate::progress::InflightTrackingProgressReceiver as _;
    const NAMES: [&str; 16] = [
        "y0", "y1", "y2", "y3", "y4", "y5", "y6", "y7", "y8", "y9", "y10", "y11", "y12", "y13",
        "y14", "y15",
    ];
    within(120, || {
        for round in 0..20 {
            let builders = Arc::new(Builders::default());
            for name in NAMES {
                builders.constant(name, name);
            }
            builders.set("p", |env| {
                let keys: Vec<SkyKey> = NAMES.iter().map(|n| d(n)).collect();
                env.lookup_deferring(&keys)?;
                env.complete_deferred()?;
                if env.values_missing() {
                    return Ok(None);
                }
                val("P")
            });
            for (i, q) in ["q0", "q1", "q2", "q3"].into_iter().enumerate() {
                builders.set(q, move |env| {
                    // Each takes the deps in another order, racing for p's unstarted claims.
                    let mut names: Vec<&'static str> = NAMES.to_vec();
                    names.rotate_left(i * 4);
                    for n in names {
                        if env.get_value(D(n))?.is_none() {
                            return Ok(None);
                        }
                    }
                    val("Q")
                });
            }
            let ev = evaluator(builders);
            let roots = [d("p"), d("q0"), d("q1"), d("q2"), d("q3")];
            let r = ev.evaluate(&roots, &context(true, 8)).unwrap();
            assert!(!r.has_error(), "round {round}");
            for name in NAMES {
                let key = d(name);
                assert!(
                    !(ev.get_existing_value(&key).is_some()
                        && ev.progress_receiver.is_inflight(&key)),
                    "round {round}: {name} is done and in flight"
                );
            }
            // The next evaluation deletes what is in flight; every dep stays.
            ev.evaluate(&[d("p")], &context(true, 8)).unwrap();
            for name in NAMES {
                assert!(
                    ev.get_existing_value(&d(name)).is_some(),
                    "round {round}: {name} was deleted"
                );
            }
        }
    });
}

/// Review D-1 (checkpoint 56): a function that throws without keep_going while a dep it deferred
/// is done (committed by another thread). Java removes every dep that was missing when it was
/// requested, done by now or not (`removeUndoneNewlyRequestedDeps`); the node commits its error
/// without the dep. Two windows: the dep committed with its signal to the node still held (the
/// listener holds it), and the signal delivered before the throw.
#[test]
fn throw_without_keep_going_takes_back_a_deferred_dep_another_thread_finished() {
    use crate::graph_listener::{Context as ListenerContext, EventType, Order};
    // Review F-1 of 2026-12-04: also on a graph without edges, whose done nodes keep no reverse
    // deps.
    for (hold_signal, keep_edges) in [(true, true), (false, true), (true, false), (false, false)] {
        within(60, move || {
            let builders = Arc::new(Builders::default());
            let slot: EvSlot = Arc::default();
            let deferred = Arc::new(AtomicBool::new(false));
            let signal_held = Arc::new(AtomicBool::new(false));
            builders.constant("x", "X");
            builders.set("p", {
                let deferred = deferred.clone();
                let signal_held = signal_held.clone();
                let slot = slot.clone();
                move |env| {
                    if env.in_error_bubbling() {
                        return Ok(None);
                    }
                    env.lookup_deferring(&[d("x")])?;
                    deferred.store(true, Ordering::SeqCst);
                    if hold_signal {
                        await_condition("x committed, its signal to p held", || {
                            signal_held.load(Ordering::SeqCst)
                        });
                    } else {
                        await_condition("x done and published", || {
                            ev_of(&slot)
                                .graph
                                .get_if_present(&d("x"))
                                .is_some_and(|n| n.lock().has_outcome())
                        });
                    }
                    fail("p failed")
                }
            });
            builders.set("q", {
                let deferred = deferred.clone();
                move |env| {
                    await_condition("p deferred x", || deferred.load(Ordering::SeqCst));
                    let Some(x) = env.get_value(D("x"))? else {
                        return Ok(None);
                    };
                    val(&format!("q({x})"))
                }
            });
            let ev = Arc::new(evaluator_with_edges(builders.clone(), None, keep_edges));
            slot.set(Arc::downgrade(&ev)).ok();
            if hold_signal {
                ev.graph.listeners_for_testing.inject(Arc::new({
                    let signal_held = signal_held.clone();
                    move |key: &SkyKey,
                          event_type: EventType,
                          order: Order,
                          context: &ListenerContext| {
                        if *key == d("p")
                            && event_type == EventType::Signal
                            && order == Order::Before
                            && matches!(context, ListenerContext::Key(k) if *k == d("x"))
                        {
                            signal_held.store(true, Ordering::SeqCst);
                            std::thread::sleep(Duration::from_millis(300));
                        }
                    }
                }));
            }
            let r = ev.evaluate(&[d("p"), d("q")], &context(false, 2)).unwrap();
            assert!(r.has_error(), "hold_signal {hold_signal}");
            assert_eq!(
                exception_message(r.get_error(&d("p")).expect("p's error")),
                "p failed"
            );
            assert_eq!(builders.runs("x"), 1);
            if !keep_edges {
                return;
            }
            // p is committed in error without x: neither a dep of p nor p a reverse dep of x.
            assert!(
                groups(&ev, &d("p"))
                    .iter()
                    .all(|g| !g.contains(&"x".to_string()))
            );
            assert!(!rdeps(&ev, &d("x")).contains(&"p".to_string()));
        });
    }
}

/// Review D-3: a function that returns `Reset` with a dep still deferred. Java drops the newly
/// requested deps of a function that returns `Reset` (AbstractParallelEvaluator.java:569-579); here
/// the re-run's previously requested deps hold the deferred group, the re-run's request takes the
/// claim, and the deferred dep runs once. Run with one thread (the claim is still unstarted at the
/// reset) and with two (a helper may have started it).
#[test]
fn reset_with_a_dep_deferred_reruns_and_evaluates_the_dep_once() {
    for parallelism in [1, 2, 1, 2, 2, 2, 2, 2] {
        within(60, move || {
            let builders = Arc::new(Builders::default());
            builders.constant("s", "S");
            let x_runs = Arc::new(AtomicUsize::new(0));
            builders.set("x", {
                let x_runs = x_runs.clone();
                move |_| {
                    let n = x_runs.fetch_add(1, Ordering::SeqCst) + 1;
                    val(if n == 1 { "stale" } else { "fresh" })
                }
            });
            builders.set("p", |env| {
                env.lookup_deferring(&[d("s")])?;
                let Some(x) = env.get_value(D("x"))? else {
                    return Ok(None);
                };
                if x.as_str() == "stale" {
                    // `s` is still deferred (or done, if a helper thread evaluated it).
                    let mut rewind_graph = crate::reset::Reset::new_rewind_graph_for(d("p"));
                    rewind_graph.put_edge(d("p"), d("x"));
                    return Ok(Some(
                        Arc::new(crate::reset::Reset::of(rewind_graph)) as SkyValue
                    ));
                }
                env.complete_deferred()?;
                let Some(s) = env.get_value(D("s"))? else {
                    return Ok(None);
                };
                val(&format!("p({s},{x})"))
            });
            let ev = evaluator(builders.clone());
            let r = ev
                .evaluate(&[d("p")], &context(false, parallelism))
                .unwrap();
            assert_eq!(
                r.get(&D("p")).as_deref().map(String::as_str),
                Some("p(S,fresh)"),
                "parallelism {parallelism}"
            );
            assert_eq!(builders.runs("s"), 1, "parallelism {parallelism}");
            assert_eq!(x_runs.load(Ordering::SeqCst), 2);
            assert_eq!(builders.runs("p"), 2);
            assert_eq!(rdeps(&ev, &d("s")), vec!["p".to_string()]);
            assert_eq!(rdeps(&ev, &d("x")), vec!["p".to_string()]);
            assert_eq!(
                groups(&ev, &d("p")),
                vec![vec!["s".to_string()], vec!["x".to_string()]]
            );
        });
    }
}

/// Review D-3: as above, but the re-run does not request the deferred dep again. Its claim stays
/// unstarted, the dep in flight with no reverse dep (Java never created it), and a later
/// evaluation that requests it evaluates it.
#[test]
fn reset_with_a_dep_deferred_that_the_rerun_does_not_request() {
    for parallelism in [1, 2, 1, 2, 2, 2] {
        within(60, move || {
            let builders = Arc::new(Builders::default());
            builders.constant("s", "S");
            let x_runs = Arc::new(AtomicUsize::new(0));
            builders.set("x", {
                let x_runs = x_runs.clone();
                move |_| {
                    let n = x_runs.fetch_add(1, Ordering::SeqCst) + 1;
                    val(if n == 1 { "stale" } else { "fresh" })
                }
            });
            builders.set("p", |env| {
                let Some(x) = env.get_value(D("x"))? else {
                    return Ok(None);
                };
                if x.as_str() == "stale" {
                    env.lookup_deferring(&[d("s")])?;
                    let mut rewind_graph = crate::reset::Reset::new_rewind_graph_for(d("p"));
                    rewind_graph.put_edge(d("p"), d("x"));
                    return Ok(Some(
                        Arc::new(crate::reset::Reset::of(rewind_graph)) as SkyValue
                    ));
                }
                val(&format!("p({x})"))
            });
            let ev = evaluator(builders.clone());
            let r = ev
                .evaluate(&[d("p")], &context(false, parallelism))
                .unwrap();
            assert_eq!(
                r.get(&D("p")).as_deref().map(String::as_str),
                Some("p(fresh)"),
                "parallelism {parallelism}"
            );
            assert_eq!(groups(&ev, &d("p")), vec![vec!["x".to_string()]]);
            assert!(rdeps(&ev, &d("s")).is_empty());
            assert_eq!(builders.runs("s"), 0);

            let r = ev
                .evaluate(&[d("s")], &context(false, parallelism))
                .unwrap();
            assert_eq!(r.get(&D("s")).as_deref().map(String::as_str), Some("S"));
            assert_eq!(builders.runs("s"), 1);
        });
    }
}

/// Review F-3 of 2026-12-04: a function returns `Reset` while a dep of its last build is still
/// deferred, an unstarted claim. The deferred request added a `CHECK` of the node to the dep; the
/// take-back removes it, so the re-run's request adds the only one, and the dep's commit finds no
/// duplicate (`consolidateDataAndReturnNewElements`).
#[test]
fn reset_with_a_deferred_dep_of_the_last_build() {
    within(60, || {
        let builders = Arc::new(Builders::default());
        let leaf = Arc::new(Mutex::new("l1"));
        builders.set("l", {
            let leaf = leaf.clone();
            move |_| val(*leaf.lock())
        });
        builders.set("s", |env| {
            let Some(l) = env.get_value(N("l"))? else {
                return Ok(None);
            };
            val(&format!("s({l})"))
        });
        let x_runs = Arc::new(AtomicUsize::new(0));
        builders.set("x", {
            let x_runs = x_runs.clone();
            move |_| {
                let n = x_runs.fetch_add(1, Ordering::SeqCst) + 1;
                val(match n {
                    1 => "x1",
                    2 => "stale",
                    _ => "fresh",
                })
            }
        });
        builders.set("p", |env| {
            let Some(x) = env.get_value(N("x"))? else {
                return Ok(None);
            };
            env.lookup_deferring(&[d("s")])?;
            if x.as_str() == "stale" {
                let mut rewind_graph = crate::reset::Reset::new_rewind_graph_for(d("p"));
                rewind_graph.put_edge(d("p"), n("x"));
                return Ok(Some(
                    Arc::new(crate::reset::Reset::of(rewind_graph)) as SkyValue
                ));
            }
            env.complete_deferred()?;
            let Some(s) = env.get_value(D("s"))? else {
                return Ok(None);
            };
            val(&format!("p({x},{s})"))
        });
        let ev = evaluator(builders.clone());
        let r = ev.evaluate(&[d("p")], &context(false, 1)).unwrap();
        assert_eq!(
            r.get(&D("p")).as_deref().map(String::as_str),
            Some("p(x1,s(l1))")
        );
        assert_eq!(
            groups(&ev, &d("p")),
            vec![vec!["x".to_string()], vec!["s".to_string()]]
        );
        // The next build: x changes first (so p runs again with s unchecked), and s is dirty.
        *leaf.lock() = "l2";
        ev.invalidate([n("x"), n("l")]);
        let r = ev.evaluate(&[d("p")], &context(false, 1)).unwrap();
        assert_eq!(
            r.get(&D("p")).as_deref().map(String::as_str),
            Some("p(fresh,s(l2))")
        );
        assert_eq!(builders.runs("s"), 2);
        assert_eq!(x_runs.load(Ordering::SeqCst), 3);
        assert_eq!(rdeps(&ev, &d("s")), vec!["p".to_string()]);
        assert_eq!(rdeps(&ev, &n("x")), vec!["p".to_string()]);
    });
}

/// Review F-4 of 2026-12-04: a function runs again because a dep it read was rewound before it
/// was registered (`restart_requested`), while another dep is still deferred, an unstarted
/// claim. Java runs the node again only when every dep it registered with has signalled it: the
/// deferred dep is evaluated first, and the next run's previously requested deps are all done.
#[test]
fn restart_requested_with_a_dep_deferred() {
    within(60, || {
        let builders = Arc::new(Builders::default());
        let slot: EvSlot = Arc::default();
        builders.constant("z", "Z");
        let y_runs = Arc::new(AtomicUsize::new(0));
        builders.set("y", {
            let y_runs = y_runs.clone();
            move |_| {
                let n = y_runs.fetch_add(1, Ordering::SeqCst) + 1;
                val(&format!("y{n}"))
            }
        });
        builders.set("a", |env| {
            let Some(y) = env.get_value(D("y"))? else {
                return Ok(None);
            };
            val(&format!("a({y})"))
        });
        let first = Arc::new(AtomicBool::new(true));
        builders.set("p", {
            let slot = slot.clone();
            let first = first.clone();
            move |env| {
                // `a` evaluates `y`; then `y` is done when p reads it, and waits in the pending
                // deps until the next request that blocks registers it.
                let a = env.get_value(D("a"))?;
                let y = env.get_value(D("y"))?;
                if first.swap(false, Ordering::SeqCst) {
                    let ev = ev_of(&slot);
                    let node = ev.graph.get_if_present(&d("y")).expect("y");
                    let mut state = node.lock();
                    assert!(
                        state
                            .entry
                            .mark_dirty(crate::node_entry::DirtyType::Rewind)
                            .is_some()
                    );
                    state.refresh_snapshot();
                }
                // Registers the pending `y` (found rewound: the node runs again) and defers `z`.
                env.lookup_deferring(&[d("z")])?;
                if env.values_missing() {
                    return Ok(None);
                }
                let (Some(a), Some(y)) = (a, y) else {
                    return Ok(None);
                };
                env.complete_deferred()?;
                let Some(z) = env.get_value(D("z"))? else {
                    return Ok(None);
                };
                val(&format!("p({a},{y},{z})"))
            }
        });
        let ev = Arc::new(evaluator(builders.clone()));
        slot.set(Arc::downgrade(&ev)).ok();
        let r = ev.evaluate(&[d("p")], &context(true, 1)).unwrap();
        assert_eq!(
            r.get(&D("p")).as_deref().map(String::as_str),
            Some("p(a(y1),y2,Z)")
        );
        assert_eq!(builders.runs("z"), 1);
        assert_eq!(y_runs.load(Ordering::SeqCst), 2);
        // The run that finds `y` rewound and the run after `z` is done (review S4 of 2026-12-12).
        assert_eq!(builders.runs("p"), 2);
    });
}

/// Review F-2 of 2026-12-04: without keep_going, a function throws with a dep deferred (an
/// unstarted claim) and a dep it read done (pending) that was rewound since. The registration at
/// the commit finds the rewound dep and the node runs again; the deferred dep's claim must still
/// be there for that run, not released with an aborted outcome while the evaluation goes on.
#[test]
fn throw_with_a_dep_deferred_and_a_rewound_dep_runs_again() {
    within(60, || {
        let builders = Arc::new(Builders::default());
        let slot: EvSlot = Arc::default();
        builders.constant("z", "Z");
        let y_runs = Arc::new(AtomicUsize::new(0));
        builders.set("y", {
            let y_runs = y_runs.clone();
            move |_| {
                let n = y_runs.fetch_add(1, Ordering::SeqCst) + 1;
                val(&format!("y{n}"))
            }
        });
        builders.set("a", |env| {
            let Some(y) = env.get_value(D("y"))? else {
                return Ok(None);
            };
            val(&format!("a({y})"))
        });
        let first = Arc::new(AtomicBool::new(true));
        builders.set("p", {
            let slot = slot.clone();
            let first = first.clone();
            move |env| {
                env.lookup_deferring(&[d("z")])?;
                if first.swap(false, Ordering::SeqCst) {
                    // `a` evaluates `y`; `y` is then done when p reads it (pending until the
                    // commit registers it), and is rewound before p throws.
                    env.get_value(D("a"))?;
                    env.get_value(D("y"))?;
                    let ev = ev_of(&slot);
                    let node = ev.graph.get_if_present(&d("y")).expect("y");
                    let mut state = node.lock();
                    assert!(
                        state
                            .entry
                            .mark_dirty(crate::node_entry::DirtyType::Rewind)
                            .is_some()
                    );
                    state.refresh_snapshot();
                    drop(state);
                    return fail("p failed");
                }
                env.complete_deferred()?;
                let a = env.get_value(D("a"))?;
                let y = env.get_value(D("y"))?;
                let z = env.get_value(D("z"))?;
                let (Some(a), Some(y), Some(z)) = (a, y, z) else {
                    return Ok(None);
                };
                val(&format!("p({a},{y},{z})"))
            }
        });
        let ev = Arc::new(evaluator(builders.clone()));
        slot.set(Arc::downgrade(&ev)).ok();
        let r = ev.evaluate(&[d("p")], &context(false, 1)).unwrap();
        assert!(!r.has_error(), "{:?}", r.get_error(&d("p")));
        assert_eq!(
            r.get(&D("p")).as_deref().map(String::as_str),
            Some("p(a(y1),y2,Z)")
        );
        assert_eq!(builders.runs("z"), 1);
        assert_eq!(builders.runs("p"), 2);
    });
}

/// Review F-7 of 2026-12-04: without keep_going, a function defers a dep of its last build that
/// another thread is evaluating, and throws. Java never registers that dep and fails at once; the
/// take-back here removes the registration's `CHECK` from the in-flight dep instead of waiting for
/// the dep's end. The dep waits (up to 5 s) for the node's error to be committed: a node that
/// waits for the dep would only commit after that.
#[test]
fn throw_with_a_deferred_dep_of_the_last_build_another_thread_evaluates() {
    within(60, || {
        let builders = Arc::new(Builders::default());
        let slot: EvSlot = Arc::default();
        let leaf = Arc::new(Mutex::new("l1"));
        builders.set("l", {
            let leaf = leaf.clone();
            move |_| val(*leaf.lock())
        });
        builders.set("x", {
            let leaf = leaf.clone();
            move |_| val(if *leaf.lock() == "l1" { "x1" } else { "x2" })
        });
        let s_started = Arc::new(AtomicBool::new(false));
        let p_committed_first = Arc::new(AtomicBool::new(false));
        builders.set("s", {
            let slot = slot.clone();
            let s_started = s_started.clone();
            let p_committed_first = p_committed_first.clone();
            move |env| {
                let Some(l) = env.get_value(N("l"))? else {
                    return Ok(None);
                };
                if *l == "l2" {
                    s_started.store(true, Ordering::SeqCst);
                    let start = std::time::Instant::now();
                    while start.elapsed() < Duration::from_secs(5) {
                        let ev = ev_of(&slot);
                        if ev
                            .graph
                            .get_if_present(&d("p"))
                            .is_some_and(|n| n.is_done())
                        {
                            p_committed_first.store(true, Ordering::SeqCst);
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
                val(&format!("s({l})"))
            }
        });
        builders.set("q", |env| {
            let Some(s) = env.get_value(D("s"))? else {
                return Ok(None);
            };
            val(&format!("q({s})"))
        });
        builders.set("p", {
            let s_started = s_started.clone();
            move |env| {
                if env.in_error_bubbling() {
                    return Ok(None);
                }
                let Some(x) = env.get_value(N("x"))? else {
                    return Ok(None);
                };
                if x.as_str() == "x2" {
                    await_condition("q evaluates s", || s_started.load(Ordering::SeqCst));
                    env.lookup_deferring(&[d("s")])?;
                    return fail("p failed");
                }
                env.lookup_deferring(&[d("s")])?;
                env.complete_deferred()?;
                let Some(s) = env.get_value(D("s"))? else {
                    return Ok(None);
                };
                val(&format!("p({x},{s})"))
            }
        });
        let ev = Arc::new(evaluator(builders.clone()));
        slot.set(Arc::downgrade(&ev)).ok();
        let r = ev.evaluate(&[d("p"), d("q")], &context(false, 2)).unwrap();
        assert_eq!(
            r.get(&D("p")).as_deref().map(String::as_str),
            Some("p(x1,s(l1))")
        );
        assert_eq!(
            groups(&ev, &d("p")),
            vec![vec!["x".to_string()], vec!["s".to_string()]]
        );
        *leaf.lock() = "l2";
        ev.invalidate([n("x"), n("l")]);
        let r = ev.evaluate(&[d("p"), d("q")], &context(false, 2)).unwrap();
        assert!(r.has_error());
        assert_eq!(
            exception_message(r.get_error(&d("p")).expect("p's error")),
            "p failed"
        );
        assert!(
            p_committed_first.load(Ordering::SeqCst),
            "p's error was committed only after s ended"
        );
    });
}

/// Review NEW-1 of 2026-12-12 (docs/reviews/2026-12-12-engine-diff-57b.md, section 3): a dep that
/// is marked clean with an error in a build without keep_going becomes done and signals no
/// parent (AbstractParallelEvaluator.java:347-372: lines 365-368 return or throw before the
/// signal at 370). A node that deferred it and then throws takes its registration back; it must
/// not take back a signal the dep never sent. Java never registered the dep (its function threw
/// before `addTemporaryDirectDepsTo`, SkyFunctionEnvironment.java:854,
/// AbstractParallelEvaluator.java:966-975).
///
/// `with_done_deps`: the second effect the report names. `n` also holds a signal of a done dep
/// of an earlier group (`c`, registered when the deferring request registered), and a done dep
/// of a later group waits for registration (`c2`); a count one low leaves the node not ready
/// when `c2` registers.
///
/// Graph with edges only: without edges nothing is dirty-checked, so no dep is verified clean.
#[test]
fn deferred_dep_verified_clean_with_an_error_without_keep_going_is_taken_back_without_a_signal() {
    use crate::graph_listener::{Context as ListenerContext, EventType, Order};
    for with_done_deps in [false, true] {
        within(60, move || {
            let builders = Arc::new(Builders::default());
            let d_in_flight = Arc::new(AtomicBool::new(false));
            let n_registered = Arc::new(AtomicBool::new(false));
            let d_marked = Arc::new(AtomicBool::new(false));
            let l_runs = Arc::new(AtomicUsize::new(0));
            builders.constant("c", "C");
            builders.constant("c2", "C2");
            builders.set("l", {
                let d_in_flight = d_in_flight.clone();
                let n_registered = n_registered.clone();
                let l_runs = l_runs.clone();
                move |_| {
                    if l_runs.fetch_add(1, Ordering::SeqCst) > 0 {
                        // The second build: d is in its dirty check on this thread.
                        d_in_flight.store(true, Ordering::SeqCst);
                        await_condition("n registered with d", || {
                            n_registered.load(Ordering::SeqCst)
                        });
                    }
                    // Equal in both builds (`Nc` compares values): d is verified clean.
                    val("L")
                }
            });
            builders.set("d", |env| {
                if env.get_value(Nc("l"))?.is_none() {
                    return Ok(None);
                }
                fail("d failed")
            });
            builders.set("w", |env| {
                if env.in_error_bubbling() {
                    return Ok(None);
                }
                let Some(v) = env.get_value(D("d"))? else {
                    return Ok(None);
                };
                val(&format!("w({v})"))
            });
            builders.set("n", {
                let d_in_flight = d_in_flight.clone();
                let n_registered = n_registered.clone();
                let d_marked = d_marked.clone();
                move |env| {
                    if env.in_error_bubbling() {
                        return Ok(None);
                    }
                    await_condition("d in its dirty check", || {
                        d_in_flight.load(Ordering::SeqCst)
                    });
                    if with_done_deps {
                        assert!(env.get_value(D("c"))?.is_some(), "c is done");
                    }
                    env.lookup_deferring(&[d("d")])?;
                    n_registered.store(true, Ordering::SeqCst);
                    if with_done_deps {
                        assert!(env.get_value(D("c2"))?.is_some(), "c2 is done");
                    }
                    await_condition("d marked clean", || d_marked.load(Ordering::SeqCst));
                    fail("n failed")
                }
            });
            let ev = Arc::new(evaluator(builders.clone()));
            // The first build, with keep_going: d's error is committed.
            let r = ev
                .evaluate(&[d("d"), d("c"), d("c2")], &context(true, 3))
                .unwrap();
            assert_eq!(
                exception_message(r.get_error(&d("d")).expect("d's error")),
                "d failed"
            );
            ev.graph.listeners_for_testing.inject(Arc::new({
                let d_marked = d_marked.clone();
                move |key: &SkyKey,
                      event_type: EventType,
                      order: Order,
                      _context: &ListenerContext| {
                    if *key == d("d") && event_type == EventType::MarkClean && order == Order::After
                    {
                        d_marked.store(true, Ordering::SeqCst);
                        // The window of the report's schedule A: d is done and has not signalled,
                        // and the first error has not stopped the evaluation yet. The take-back
                        // cannot be awaited here: it waits for d's outcome, which this thread
                        // publishes.
                        std::thread::sleep(Duration::from_millis(300));
                    }
                }
            }));
            // The second build, without keep_going: d is verified clean while n, which deferred
            // it, throws.
            ev.invalidate([nc("l")]);
            let r = ev.evaluate(&[d("w"), d("n")], &context(false, 3)).unwrap();
            assert!(r.has_error(), "with_done_deps {with_done_deps}");
            assert_eq!(l_runs.load(Ordering::SeqCst), 2);
            assert_eq!(builders.runs("d"), 1, "d is verified clean, not run again");
            assert_eq!(builders.runs("n"), 1);
        });
    }
}

/// The evaluation of the OPEN-1 tests: "n" defers "d" while "w"'s thread computes it; "d"
/// commits (signalling "n") and publishes; "p" reads it and rewinds it (`Reset`), and "n" ends
/// its run with `end_of_n_run` once "d" is rewound.
///
/// Without `p_claims_d_again`, nobody claims "d" again before "n" ends its run, and "p" does not
/// read "d" again. With it (review R-1 of 2026-12-12), "p"'s second run requests "d" and claims
/// it again, and "n" ends its run while that claim computes "d", which ends only after "n"'s run
/// (and its take-back) is over.
fn deferred_dep_signalled_then_rewound(
    keep_going: bool,
    p_claims_d_again: bool,
    end_of_n_run: impl Fn(&mut Environment<'_>, usize) -> ComputeResult + Send + Sync + 'static,
) -> (EvaluationResult, Arc<Builders>) {
    use crate::graph_listener::{Context as ListenerContext, EventType, Order};
    let builders = Arc::new(Builders::default());
    let slot: EvSlot = Arc::default();
    let n_deferred = Arc::new(AtomicBool::new(false));
    let d_rewound = Arc::new(AtomicBool::new(false));
    let d_claimed_again = Arc::new(AtomicBool::new(false));
    let n_runs = Arc::new(AtomicUsize::new(0));
    let d_runs = Arc::new(AtomicUsize::new(0));
    builders.set("d", {
        let (n_deferred, d_claimed_again, n_runs, d_runs, slot) = (
            n_deferred.clone(),
            d_claimed_again.clone(),
            n_runs.clone(),
            d_runs.clone(),
            slot.clone(),
        );
        move |_| {
            if d_runs.fetch_add(1, Ordering::SeqCst) == 0 {
                await_condition("n deferred d", || n_deferred.load(Ordering::SeqCst));
            } else if p_claims_d_again {
                d_claimed_again.store(true, Ordering::SeqCst);
                // "n"'s first run and its take-back are over: it committed (the throw route),
                // or it runs again (the `Reset` route).
                await_condition("n's first run over", || {
                    n_runs.load(Ordering::SeqCst) >= 2
                        || ev_of(&slot)
                            .graph
                            .get_if_present(&d("n"))
                            .is_some_and(|n| n.is_done())
                });
            }
            val("D")
        }
    });
    builders.set("w", |env| {
        let Some(v) = env.get_value(D("d"))? else {
            return Ok(None);
        };
        val(&format!("w({v})"))
    });
    builders.set("n", {
        let (n_deferred, d_rewound, d_claimed_again, slot, n_runs) = (
            n_deferred.clone(),
            d_rewound.clone(),
            d_claimed_again.clone(),
            slot.clone(),
            n_runs.clone(),
        );
        move |env| {
            if env.in_error_bubbling() {
                return Ok(None);
            }
            let run = n_runs.fetch_add(1, Ordering::SeqCst) + 1;
            if run == 1 {
                await_condition("d in flight", || {
                    ev_of(&slot)
                        .graph
                        .get_if_present(&d("d"))
                        .is_some_and(|n| n.lock().owner().is_some())
                });
                env.lookup_deferring(&[d("d")])?;
                n_deferred.store(true, Ordering::SeqCst);
                await_condition("d rewound", || d_rewound.load(Ordering::SeqCst));
                if p_claims_d_again {
                    await_condition("d claimed again", || d_claimed_again.load(Ordering::SeqCst));
                }
            }
            end_of_n_run(env, run)
        }
    });
    let p_runs = Arc::new(AtomicUsize::new(0));
    builders.set("p", {
        let (slot, p_runs) = (slot.clone(), p_runs.clone());
        move |env| {
            if p_runs.fetch_add(1, Ordering::SeqCst) > 0 {
                if !p_claims_d_again {
                    return val("P");
                }
                let Some(v) = env.get_value(D("d"))? else {
                    return Ok(None);
                };
                return val(&format!("P({v})"));
            }
            await_condition("d published", || {
                ev_of(&slot)
                    .graph
                    .get_if_present(&d("d"))
                    .is_some_and(|n| n.lock().has_outcome())
            });
            let Some(v) = env.get_value(D("d"))? else {
                return Ok(None);
            };
            assert_eq!(v.as_str(), "D");
            let mut rewind_graph = crate::reset::Reset::new_rewind_graph_for(d("p"));
            rewind_graph.put_edge(d("p"), d("d"));
            Ok(Some(
                Arc::new(crate::reset::Reset::of(rewind_graph)) as SkyValue
            ))
        }
    });
    let ev = Arc::new(evaluator(builders.clone()));
    slot.set(Arc::downgrade(&ev)).ok();
    ev.graph.listeners_for_testing.inject(Arc::new({
        let d_rewound = d_rewound.clone();
        move |key: &SkyKey, event_type: EventType, order: Order, _context: &ListenerContext| {
            if *key == d("d") && event_type == EventType::MarkDirty && order == Order::After {
                d_rewound.store(true, Ordering::SeqCst);
            }
        }
    }));
    let r = ev
        .evaluate(&[d("w"), d("n"), d("p")], &context(keep_going, 3))
        .unwrap();
    (r, builders)
}

/// Review OPEN-1 of 2026-12-12, the throw route: "n" throws without keep_going while the dep it
/// deferred is not done, but signalled it before it was rewound. The take-back takes that
/// signal back; Java never registered the dep (SkyFunctionEnvironment.java:854). Before the
/// repair the node kept a signal more than its deps and its commit failed.
#[test]
fn throw_takes_back_the_signal_of_a_deferred_dep_rewound_after_it_signalled() {
    within(60, || {
        let (r, builders) =
            deferred_dep_signalled_then_rewound(false, false, |_env, _run| fail("n failed"));
        assert!(r.has_error());
        assert_eq!(
            exception_message(r.get_error(&d("n")).expect("n's error")),
            "n failed"
        );
        assert_eq!(builders.runs("d"), 1);
    });
}

/// Review OPEN-1 of 2026-12-12, the `Reset` route: "n" returns a `Reset` while the dep it
/// deferred is not done, but signalled it before it was rewound. The take-back takes that
/// signal back, the node is reset (AbstractParallelEvaluator.java:569-580), and its next run
/// requests the dep again, which is evaluated again. Before the repair `has_unsignaled_deps`
/// failed (the node held a signal more than its deps).
#[test]
fn reset_takes_back_the_signal_of_a_deferred_dep_rewound_after_it_signalled() {
    for keep_going in [false, true] {
        within(60, move || {
            let (r, builders) =
                deferred_dep_signalled_then_rewound(keep_going, false, |env, run| {
                    if run == 1 {
                        let rewind_graph = crate::reset::Reset::new_rewind_graph_for(d("n"));
                        return Ok(Some(
                            Arc::new(crate::reset::Reset::of(rewind_graph)) as SkyValue
                        ));
                    }
                    env.lookup_deferring(&[d("d")])?;
                    env.complete_deferred()?;
                    let Some(v) = env.get_value(D("d"))? else {
                        return Ok(None);
                    };
                    val(&format!("n({v})"))
                });
            assert!(
                !r.has_error(),
                "keep_going {keep_going}: {:?}",
                r.get_error(&d("n")).map(exception_message)
            );
            assert_eq!(
                r.get(&D("n")).as_deref().map(String::as_str),
                Some("n(D)"),
                "keep_going {keep_going}"
            );
            assert_eq!(builders.runs("d"), 2, "keep_going {keep_going}");
            assert_eq!(builders.runs("n"), 2, "keep_going {keep_going}");
        });
    }
}

/// Review R-1 of 2026-12-12: as the two OPEN-1 tests, but "p" claims "d" again (and its claim
/// is still computing) before "n" ends its run. The claim "n" registered under published, which
/// freed the dep's in-flight state, so the take-back must still tell the new claim from the one
/// that signalled "n": it takes that signal back on both routes. Before the repair the new claim
/// counted from 1 again, the take-back read it as the claim "n" registered under, and "n" kept a
/// signal more than its deps (its commit, or `has_unsignaled_deps`, failed).
#[test]
fn take_back_tells_a_new_claim_of_a_rewound_deferred_dep_from_the_one_that_signalled() {
    within(60, || {
        let (r, builders) =
            deferred_dep_signalled_then_rewound(false, true, |_env, _run| fail("n failed"));
        assert!(r.has_error());
        assert_eq!(
            exception_message(r.get_error(&d("n")).expect("n's error")),
            "n failed"
        );
        assert_eq!(builders.runs("d"), 2);
    });
    for keep_going in [false, true] {
        within(60, move || {
            let (r, builders) =
                deferred_dep_signalled_then_rewound(keep_going, true, |env, run| {
                    if run == 1 {
                        let rewind_graph = crate::reset::Reset::new_rewind_graph_for(d("n"));
                        return Ok(Some(
                            Arc::new(crate::reset::Reset::of(rewind_graph)) as SkyValue
                        ));
                    }
                    env.lookup_deferring(&[d("d")])?;
                    env.complete_deferred()?;
                    let Some(v) = env.get_value(D("d"))? else {
                        return Ok(None);
                    };
                    val(&format!("n({v})"))
                });
            assert!(
                !r.has_error(),
                "keep_going {keep_going}: {:?}",
                r.get_error(&d("n")).map(exception_message)
            );
            assert_eq!(
                r.get(&D("n")).as_deref().map(String::as_str),
                Some("n(D)"),
                "keep_going {keep_going}"
            );
            assert_eq!(
                r.get(&D("p")).as_deref().map(String::as_str),
                Some("P(D)"),
                "keep_going {keep_going}"
            );
            assert_eq!(builders.runs("d"), 2, "keep_going {keep_going}");
            assert_eq!(builders.runs("n"), 2, "keep_going {keep_going}");
        });
    }
}

/// The post-fetch step of a function whose CPU-bound permit is acquired again after a blocking
/// request, as ConfiguredTargetFunction's (configured_target_function.rs, `install_fetch_informees`):
/// an interruptible acquisition, which reads and clears the thread's interrupt status.
fn informees_reading_the_interrupt(env: &mut Environment<'_>) {
    env.set_fetch_informees(
        Box::new(|| Ok(())),
        Box::new(|| {
            if blaze_shell::thread_interrupt::interrupted() {
                Err(Interrupted)
            } else {
                Ok(())
            }
        }),
    );
}

/// Without keep_going, `r` defers `e` and `p` in one batch and blocks in `complete_deferred`;
/// `p` blocks on `e`; `e` (a root of its own, running before `r` asks, so that no thread takes it
/// over inline) fails once both wait. Java: `r`'s run returned null after the batch
/// (registered with both), so the stop finds it not running, it counts as a parent, and being
/// registered with `e` first it is the parent error bubbling goes to (ParallelEvaluator.java:342;
/// AbstractParallelEvaluator.java:537-542; ConfiguredAspectProducer.java:74-83 makes such a
/// batch). Before the fix the stop interrupted `r`'s thread in its wait, `r`'s post-fetch step
/// saw the interrupt, `r` ended abandoned and was skipped, and bubbling went to `p` (which ran
/// again). Not oracle-checked.
#[test]
fn blaze_only_a_parent_blocked_in_its_deferred_request_at_the_stop_is_the_first_bubbling_parent() {
    within(60, || {
        let builders = Arc::new(Builders::default());
        let slot: EvSlot = Arc::default();
        let e_runs = Arc::new(AtomicBool::new(false));
        builders.set("e", {
            let slot = slot.clone();
            let e_runs = e_runs.clone();
            move |_| {
                e_runs.store(true, Ordering::SeqCst);
                await_condition("r and p wait", || {
                    let ev = ev_of(&slot);
                    ev.blocked_in_dep_wait_for_testing(&d("r"))
                        && ev.blocked_in_dep_wait_for_testing(&d("p"))
                });
                fail("bad")
            }
        });
        builders.set("p", |env| {
            let _ = env.get_value(D("e"))?;
            if env.values_missing() {
                return Ok(None);
            }
            val("P")
        });
        let bubbled = Arc::new(AtomicBool::new(false));
        builders.set("r", {
            let bubbled = bubbled.clone();
            let e_runs = e_runs.clone();
            move |env| {
                if env.in_error_bubbling() {
                    bubbled.store(true, Ordering::SeqCst);
                    return Ok(None);
                }
                await_condition("e runs", || e_runs.load(Ordering::SeqCst));
                informees_reading_the_interrupt(env);
                env.lookup_deferring(&[d("e"), d("p")])?;
                env.complete_deferred()?;
                if env.values_missing() {
                    return Ok(None);
                }
                val("R")
            }
        });
        let ev = Arc::new(evaluator(builders.clone()));
        slot.set(Arc::downgrade(&ev)).ok();
        let r = ev.evaluate(&[d("e"), d("r")], &context(false, 4)).unwrap();
        assert!(r.has_error());
        assert_eq!(
            exception_message(r.get_error(&d("r")).expect("r's error")),
            "bad"
        );
        assert!(bubbled.load(Ordering::SeqCst), "bubbling re-ran r");
        assert_eq!(builders.runs("r"), 2, "r: its run and its bubbling run");
        assert_eq!(builders.runs("p"), 1, "bubbling did not go through p");
    });
}

/// The case of
/// `blaze_only_a_parent_blocked_in_its_deferred_request_at_the_stop_is_the_first_bubbling_parent`
/// with a blocking request in `r` (`get_values_and_exceptions` of `e` and `p`, which waits;
/// environment.rs gives the CPU permit back for the wait and acquires it again after, as the
/// deferred request does). Java: `r`'s run returned null after the request, so the stop finds it
/// not running and it is the first parent error bubbling goes to (ParallelEvaluator.java:342;
/// AbstractParallelEvaluator.java:537-542). `r` is registered with `e` before `p` can start:
/// Java registers the requester with each dep in request order, enqueuing a new dep right after
/// its own registration (AbstractParallelEvaluator.java:761-771, `enqueueChild` :172), so `e`'s
/// parents are `r`, then `p`. The evaluation runs at two threads (`e` holds one, `r` the other),
/// so no idle worker can start `p` before `r`'s own request does, and the order of `e`'s
/// parents comes from the registration alone. Not oracle-checked.
#[test]
fn blaze_only_a_parent_blocked_in_its_blocking_request_at_the_stop_is_the_first_bubbling_parent() {
    within(60, || {
        let builders = Arc::new(Builders::default());
        let slot: EvSlot = Arc::default();
        let e_runs = Arc::new(AtomicBool::new(false));
        builders.set("e", {
            let slot = slot.clone();
            let e_runs = e_runs.clone();
            move |_| {
                e_runs.store(true, Ordering::SeqCst);
                await_condition("r and p wait", || {
                    let ev = ev_of(&slot);
                    ev.blocked_in_dep_wait_for_testing(&d("r"))
                        && ev.blocked_in_dep_wait_for_testing(&d("p"))
                });
                fail("bad")
            }
        });
        builders.set("p", |env| {
            let _ = env.get_value(D("e"))?;
            if env.values_missing() {
                return Ok(None);
            }
            val("P")
        });
        let bubbled = Arc::new(AtomicBool::new(false));
        builders.set("r", {
            let bubbled = bubbled.clone();
            let e_runs = e_runs.clone();
            move |env| {
                if env.in_error_bubbling() {
                    bubbled.store(true, Ordering::SeqCst);
                    return Ok(None);
                }
                await_condition("e runs", || e_runs.load(Ordering::SeqCst));
                informees_reading_the_interrupt(env);
                env.get_values_and_exceptions(&[d("e"), d("p")])?;
                if env.values_missing() {
                    return Ok(None);
                }
                val("R")
            }
        });
        let ev = Arc::new(evaluator(builders.clone()));
        slot.set(Arc::downgrade(&ev)).ok();
        let r = ev.evaluate(&[d("e"), d("r")], &context(false, 2)).unwrap();
        assert!(r.has_error());
        assert_eq!(
            exception_message(r.get_error(&d("r")).expect("r's error")),
            "bad"
        );
        assert!(bubbled.load(Ordering::SeqCst), "bubbling re-ran r");
        assert_eq!(builders.runs("r"), 2, "r: its run and its bubbling run");
        assert_eq!(builders.runs("p"), 1, "bubbling did not go through p");
    });
}

/// An external interrupt while a function waits in its deferred request still reaches its
/// thread: the post-fetch step sees it, `complete_deferred` ends with `Interrupted`, and the
/// evaluation ends interrupted (the stop of a failed evaluation leaves such a thread alone, an
/// interrupt does not, `Evaluator::interrupt`). Not oracle-checked.
#[test]
fn blaze_only_an_external_interrupt_during_a_deferred_wait_still_ends_the_run_interrupted() {
    within(60, || {
        let builders = Arc::new(Builders::default());
        let slot: EvSlot = Arc::default();
        let e_runs = Arc::new(AtomicBool::new(false));
        builders.set("e", {
            let slot = slot.clone();
            let e_runs = e_runs.clone();
            move |_| {
                e_runs.store(true, Ordering::SeqCst);
                await_condition("r waits", || {
                    ev_of(&slot).blocked_in_dep_wait_for_testing(&d("r"))
                });
                ev_of(&slot).interrupt();
                val("E")
            }
        });
        let completed = Arc::new(Mutex::new(None));
        builders.set("r", {
            let completed = completed.clone();
            let e_runs = e_runs.clone();
            move |env| {
                await_condition("e runs", || e_runs.load(Ordering::SeqCst));
                informees_reading_the_interrupt(env);
                env.lookup_deferring(&[d("e")])?;
                let result = env.complete_deferred();
                *completed.lock() = Some(result.is_err());
                result?;
                val("R")
            }
        });
        let ev = Arc::new(evaluator(builders.clone()));
        slot.set(Arc::downgrade(&ev)).ok();
        assert!(ev.evaluate(&[d("e"), d("r")], &context(false, 4)).is_err());
        assert_eq!(
            *completed.lock(),
            Some(true),
            "complete_deferred ended Interrupted"
        );
        ev.clear_interrupt();
    });
}

/// Java registers a node with its deps after its run: first the deps it had in its last build
/// (`handleKnownChildrenForDirtyNode`, AbstractParallelEvaluator.java:754-759, a CheckIfDone
/// each), then the new ones in the order they were requested (:761-771, an AddReverseDep each).
/// A deferring request of a new dep `w` and then a dep `o` of the last build that is dirty (its
/// own dep changed, and `p` runs again before its dirty check reaches `o`'s group) registers `o`
/// first. Not oracle-checked.
#[test]
fn blaze_only_a_deferring_request_registers_a_dep_of_the_last_build_before_a_new_dep() {
    use crate::graph_listener::{Context as ListenerContext, EventType, Order};
    within(60, || {
        let builders = Arc::new(Builders::default());
        let leaf = Arc::new(Mutex::new("l1"));
        builders.set("l", {
            let leaf = leaf.clone();
            move |_| val(*leaf.lock())
        });
        builders.set("o", |env| {
            let Some(l) = env.get_value(N("l"))? else {
                return Ok(None);
            };
            val(&format!("o({l})"))
        });
        builders.constant("w", "W");
        let x_runs = Arc::new(AtomicUsize::new(0));
        builders.set("x", {
            let x_runs = x_runs.clone();
            move |_| {
                let n = x_runs.fetch_add(1, Ordering::SeqCst) + 1;
                val(&format!("x{n}"))
            }
        });
        builders.set("p", |env| {
            let Some(x) = env.get_value(N("x"))? else {
                return Ok(None);
            };
            // The first build asks for `o` alone; the next one for `w`, then `o`.
            let first = [d("o")];
            let next = [d("w"), d("o")];
            let wanted: &[SkyKey] = if x.as_str() == "x1" { &first } else { &next };
            env.lookup_deferring(wanted)?;
            env.complete_deferred()?;
            if env.values_missing() {
                return Ok(None);
            }
            val(&format!("p({x})"))
        });
        let ev = evaluator(builders.clone());
        let r = ev.evaluate(&[d("p")], &context(false, 1)).unwrap();
        assert_eq!(r.get(&D("p")).as_deref().map(String::as_str), Some("p(x1)"));
        assert_eq!(
            groups(&ev, &d("p")),
            vec![vec!["x".to_string()], vec!["o".to_string()]]
        );
        let events = Arc::new(Mutex::new(Vec::<String>::new()));
        ev.graph.listeners_for_testing.inject(Arc::new({
            let events = events.clone();
            move |key: &SkyKey, event_type: EventType, order: Order, context: &ListenerContext| {
                if order == Order::After
                    && matches!(context, ListenerContext::Key(k) if *k == d("p"))
                    && (*key == d("o") || *key == d("w"))
                    && matches!(
                        event_type,
                        EventType::AddReverseDep | EventType::CheckIfDone
                    )
                {
                    events.lock().push(format!("{key:?} {event_type:?}"));
                }
            }
        }));
        // The next build: `x` changes (so `p` runs again with `o`'s group unchecked), and `o` is
        // dirty.
        *leaf.lock() = "l2";
        ev.invalidate([n("x"), n("l")]);
        let r = ev.evaluate(&[d("p")], &context(false, 1)).unwrap();
        assert_eq!(r.get(&D("p")).as_deref().map(String::as_str), Some("p(x2)"));
        let events = events.lock().clone();
        assert_eq!(
            events.get(..2),
            Some(&["o CheckIfDone".to_string(), "w AddReverseDep".to_string()][..]),
            "{events:?}"
        );
    });
}

/// Java signals the node right after registering it with a dep that is done (`enqueueChild`,
/// AbstractParallelEvaluator.java:192-196, inside the loop of :761-771), before the next dep is
/// registered. A deferring request of `x`, `y`, `z` in which `y` finishes between the request
/// and the registration: the node's Signal from `y` comes after `y`'s AddReverseDep and before
/// `z`'s. Not oracle-checked.
#[test]
fn blaze_only_a_dep_done_at_its_registration_signals_before_the_next_dep_is_registered() {
    use crate::graph_listener::{Context as ListenerContext, EventType, Order};
    within(60, || {
        let builders = Arc::new(Builders::default());
        let slot: EvSlot = Arc::default();
        let p_registering = Arc::new(AtomicBool::new(false));
        builders.constant("x", "X");
        builders.constant("z", "Z");
        builders.set("y", {
            let p_registering = p_registering.clone();
            move |_| {
                await_condition("p registers its deps", || {
                    p_registering.load(Ordering::SeqCst)
                });
                val("Y")
            }
        });
        builders.set("p", |env| {
            env.lookup_deferring(&[d("x"), d("y"), d("z")])?;
            env.complete_deferred()?;
            if env.values_missing() {
                return Ok(None);
            }
            val("P")
        });
        let ev = Arc::new(evaluator(builders.clone()));
        slot.set(Arc::downgrade(&ev)).ok();
        let events = Arc::new(Mutex::new(Vec::<String>::new()));
        ev.graph.listeners_for_testing.inject(Arc::new({
            let (slot, p_registering, events) =
                (slot.clone(), p_registering.clone(), events.clone());
            move |key: &SkyKey, event_type: EventType, order: Order, context: &ListenerContext| {
                let from_p = matches!(context, ListenerContext::Key(k) if *k == d("p"));
                if *key == d("x")
                    && event_type == EventType::AddReverseDep
                    && order == Order::Before
                    && from_p
                    && !p_registering.swap(true, Ordering::SeqCst)
                {
                    // `p` read `y` as not done; `y` finishes now, and `p` goes on once it has.
                    await_condition("y done", || {
                        ev_of(&slot)
                            .graph
                            .get_if_present(&d("y"))
                            .is_some_and(|node| node.snapshot().is_some())
                    });
                }
                if order != Order::After {
                    return;
                }
                if event_type == EventType::AddReverseDep
                    && from_p
                    && (*key == d("x") || *key == d("y") || *key == d("z"))
                {
                    events.lock().push(format!("{key:?} {event_type:?}"));
                }
                if *key == d("p")
                    && event_type == EventType::Signal
                    && matches!(context, ListenerContext::Key(k) if *k == d("y"))
                {
                    events.lock().push("p Signal from y".to_string());
                }
            }
        }));
        let r = ev.evaluate(&[d("y"), d("p")], &context(true, 4)).unwrap();
        assert_eq!(r.get(&D("p")).as_deref().map(String::as_str), Some("P"));
        assert_eq!(r.get(&D("y")).as_deref().map(String::as_str), Some("Y"));
        let events = events.lock().clone();
        assert_eq!(
            events,
            [
                "x AddReverseDep",
                "y AddReverseDep",
                "p Signal from y",
                "z AddReverseDep"
            ],
            "{events:?}"
        );
    });
}

/// Java registers the deps of a run that returns a value with the deps the node already had first
/// (`previouslyRegisteredNewDeps`, AbstractParallelEvaluator.java:986-1004, in the loop of
/// :1020-1040), then the others (`newlyAddedNewDeps`, the loop of :1042-1056), each in the order
/// of the request. `p` asks for `o` in its first build; in the next one `x` changes, and `p` asks
/// for `w` (done since the first build) and `o` in one request, finds both done and returns a
/// value: `o` is registered before `w`. Not oracle-checked.
#[test]
fn blaze_only_a_value_return_registers_a_dep_the_node_had_before_a_new_dep() {
    use crate::graph_listener::{Context as ListenerContext, EventType, Order};
    within(60, || {
        let builders = Arc::new(Builders::default());
        builders.constant("o", "O");
        builders.constant("w", "W");
        let x_runs = Arc::new(AtomicUsize::new(0));
        builders.set("x", {
            let x_runs = x_runs.clone();
            move |_| {
                let n = x_runs.fetch_add(1, Ordering::SeqCst) + 1;
                val(&format!("x{n}"))
            }
        });
        builders.set("p", |env| {
            let Some(x) = env.get_value(N("x"))? else {
                return Ok(None);
            };
            // The first build asks for `o` alone; the next one for `w` and `o` in one request.
            let first = [d("o")];
            let next = [d("w"), d("o")];
            let wanted: &[SkyKey] = if x.as_str() == "x1" { &first } else { &next };
            env.get_values(wanted)?;
            if env.values_missing() {
                return Ok(None);
            }
            val(&format!("p({x})"))
        });
        let ev = evaluator(builders.clone());
        let r = ev.evaluate(&[d("w"), d("p")], &context(false, 1)).unwrap();
        assert_eq!(r.get(&D("p")).as_deref().map(String::as_str), Some("p(x1)"));
        let events = Arc::new(Mutex::new(Vec::<String>::new()));
        ev.graph.listeners_for_testing.inject(Arc::new({
            let events = events.clone();
            move |key: &SkyKey, event_type: EventType, order: Order, context: &ListenerContext| {
                if order == Order::Before
                    && matches!(context, ListenerContext::Key(k) if *k == d("p"))
                    && (*key == d("o") || *key == d("w"))
                    && matches!(
                        event_type,
                        EventType::AddReverseDep | EventType::CheckIfDone
                    )
                {
                    events.lock().push(format!("{key:?} {event_type:?}"));
                }
            }
        }));
        ev.invalidate([n("x")]);
        let r = ev.evaluate(&[d("p")], &context(false, 1)).unwrap();
        assert_eq!(r.get(&D("p")).as_deref().map(String::as_str), Some("p(x2)"));
        let events = events.lock().clone();
        assert_eq!(events, ["o CheckIfDone", "w AddReverseDep"], "{events:?}");
    });
}

/// Java signals a node right after it registers the node with a dep that is done, before it
/// registers the next (`maybeHandleUndoneDepForDoneEntry`, AbstractParallelEvaluator.java:1117-1120,
/// in the loop of :1042-1056). `p` asks for `a` and `b` in one request, both done by an earlier
/// evaluation, and returns a value. Not oracle-checked.
#[test]
fn blaze_only_a_value_return_signals_each_done_dep_right_after_its_registration() {
    use crate::graph_listener::{Context as ListenerContext, EventType, Order};
    within(60, || {
        let builders = Arc::new(Builders::default());
        builders.constant("a", "A");
        builders.constant("b", "B");
        builders.set("p", |env| {
            env.get_values(&[d("a"), d("b")])?;
            if env.values_missing() {
                return Ok(None);
            }
            val("P")
        });
        let ev = evaluator(builders.clone());
        let r = ev.evaluate(&[d("a"), d("b")], &context(false, 1)).unwrap();
        assert_eq!(r.get(&D("b")).as_deref().map(String::as_str), Some("B"));
        let events = Arc::new(Mutex::new(Vec::<String>::new()));
        ev.graph.listeners_for_testing.inject(Arc::new({
            let events = events.clone();
            move |key: &SkyKey, event_type: EventType, order: Order, context: &ListenerContext| {
                if order != Order::Before {
                    return;
                }
                let ListenerContext::Key(k) = context else {
                    return;
                };
                if event_type == EventType::AddReverseDep
                    && *k == d("p")
                    && (*key == d("a") || *key == d("b"))
                {
                    events.lock().push(format!("{key:?} {event_type:?}"));
                }
                if event_type == EventType::Signal
                    && *key == d("p")
                    && (*k == d("a") || *k == d("b"))
                {
                    events.lock().push(format!("p Signal from {k:?}"));
                }
            }
        }));
        let r = ev.evaluate(&[d("p")], &context(false, 1)).unwrap();
        assert_eq!(r.get(&D("p")).as_deref().map(String::as_str), Some("P"));
        let events = events.lock().clone();
        assert_eq!(
            events,
            [
                "a AddReverseDep",
                "p Signal from a",
                "b AddReverseDep",
                "p Signal from b"
            ],
            "{events:?}"
        );
    });
}

/// Java registers the deps of a run that returns null with the node's deps of the last build
/// first (`handleKnownChildrenForDirtyNode`, AbstractParallelEvaluator.java:754-759, `oldDeps`
/// from :436 split at :731-741), then the new ones (`enqueueChild`, the loop of :761-771), each in
/// the order of the requests. `p` asks for `o` in its first build; in the next one `x` changes,
/// and `p` asks for `w` (done since the first build), then `o`, then `u` (never built), one at a
/// time: `o` is registered before `w`, and `u` after both. Not oracle-checked.
#[test]
fn blaze_only_a_null_return_registers_a_dep_of_the_last_build_before_earlier_new_deps() {
    use crate::graph_listener::{Context as ListenerContext, EventType, Order};
    within(60, || {
        let builders = Arc::new(Builders::default());
        builders.constant("o", "O");
        builders.constant("w", "W");
        builders.constant("u", "U");
        let x_runs = Arc::new(AtomicUsize::new(0));
        builders.set("x", {
            let x_runs = x_runs.clone();
            move |_| {
                let n = x_runs.fetch_add(1, Ordering::SeqCst) + 1;
                val(&format!("x{n}"))
            }
        });
        builders.set("p", |env| {
            let Some(x) = env.get_value(N("x"))? else {
                return Ok(None);
            };
            if x.as_str() == "x1" {
                env.get_value(D("o"))?;
            } else {
                env.get_value(D("w"))?;
                env.get_value(D("o"))?;
                env.get_value(D("u"))?;
            }
            if env.values_missing() {
                return Ok(None);
            }
            val(&format!("p({x})"))
        });
        let ev = evaluator(builders.clone());
        let r = ev.evaluate(&[d("w"), d("p")], &context(false, 1)).unwrap();
        assert_eq!(r.get(&D("p")).as_deref().map(String::as_str), Some("p(x1)"));
        let events = Arc::new(Mutex::new(Vec::<String>::new()));
        ev.graph.listeners_for_testing.inject(Arc::new({
            let events = events.clone();
            move |key: &SkyKey, event_type: EventType, order: Order, context: &ListenerContext| {
                if order == Order::Before
                    && matches!(context, ListenerContext::Key(k) if *k == d("p"))
                    && (*key == d("o") || *key == d("w") || *key == d("u"))
                    && matches!(
                        event_type,
                        EventType::AddReverseDep | EventType::CheckIfDone
                    )
                {
                    events.lock().push(format!("{key:?} {event_type:?}"));
                }
            }
        }));
        ev.invalidate([n("x")]);
        let r = ev.evaluate(&[d("p")], &context(false, 1)).unwrap();
        assert_eq!(r.get(&D("p")).as_deref().map(String::as_str), Some("p(x2)"));
        let events = events.lock().clone();
        assert_eq!(
            events.get(..3),
            Some(
                &[
                    "o CheckIfDone".to_string(),
                    "w AddReverseDep".to_string(),
                    "u AddReverseDep".to_string()
                ][..]
            ),
            "{events:?}"
        );
    });
}
